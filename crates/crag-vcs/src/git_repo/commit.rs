//! Commit execution (partial & index-safe), commit graph queries, commit diffs, and file revert.

use super::hunk_staging::build_selected_hunks_raw_bytes;
use super::plumbing::{
    clean_working_bytes_for_git, create_isolated_amend_gitdir_guard,
    create_replacement_index_guard, create_temp_index_guard, decode_blob_text,
    ensure_git_author_identity, has_head_commit, index_env_for, index_has_unresolved_conflicts,
    is_bare_repo, is_same_case_only_rename, normalize_rel, path_in_head, path_in_index,
    read_blob_by_oid, read_consistent_head_target, read_index_stage0_entry, read_porcelain_entries,
    read_porcelain_entries_checked, read_raw_commit_blob, restore_path_to_treeish_in_index_in,
    symbolic_ref_head, validate_absent_rename_source, validate_repo_rel_path,
    write_raw_blob_to_index, LiveIndexLockGuard, TempIndexGuard,
};
#[cfg(test)]
use super::plumbing::{invoke_before_amend_cas_publish_hook, invoke_before_amend_spawn_hook};
use super::{FileVcsStatus, GitWorkspace, PartialCommitFile};
use crate::error::{VcsError, VcsResult};
use crate::git_cli::{
    extract_cli_error, git_path, resolve_git_dir, run_git_raw, run_git_raw_with_env,
    run_git_raw_with_git_dir, run_git_stdout, run_git_stdout_with_env, run_git_text,
};
use crate::git_graph::{build_commit_graph, CommitGraphRow, LogFilter};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct CommitFileDiff {
    pub old_path: Option<String>,
    pub old_text: String,
    pub new_text: String,
    pub status: FileVcsStatus,
    pub is_merge_first_parent: bool,
}

#[derive(Debug, Clone)]
pub struct CommitFileRawDiff {
    pub old_path: Option<String>,
    pub old_bytes: Option<Vec<u8>>,
    pub new_bytes: Option<Vec<u8>>,
    pub status: FileVcsStatus,
    pub is_merge_first_parent: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WholeIndexOp {
    Merge,
    CherryPick,
    Revert,
}

impl WholeIndexOp {
    fn label(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }
}

struct DiffTreeEntry {
    old_path: String,
    new_path: String,
    old_oid: String,
    new_oid: String,
    status: FileVcsStatus,
}

impl GitWorkspace {
    /// Commits selected files and (optionally) only specific checked diff hunks per file,
    /// leaving unchecked hunks and unchecked pre-staged index entries intact.
    pub fn commit_partial(
        &self,
        selections: &[PartialCommitFile],
        message: &str,
        amend: bool,
    ) -> VcsResult<String> {
        self.commit_selected(selections, &HashSet::new(), message, amend)
    }

    /// Index-safe commit:
    /// - Preserves any pre-staged entries in `.git/index` for files NOT in `selections` (temporarily
    ///   unstaging them only for the commit, then restoring them afterward — both on success and failure).
    /// - For files in `preserve_partial_index_paths` whose `selected_hunks` is `None`, keeps their
    ///   existing `.git/index` blob untouched so partially staged hunks aren't overwritten by unstaged edits.
    /// - Invokes host `git commit --file=-` (with `--amend` when requested) so hooks, GPG/SSH signing,
    ///   and `MERGE_HEAD`/`CHERRY_PICK_HEAD`/`REVERT_HEAD` state cleanup run natively.
    pub fn commit_selected(
        &self,
        selections: &[PartialCommitFile],
        preserve_partial_index_paths: &HashSet<String>,
        message: &str,
        amend: bool,
    ) -> VcsResult<String> {
        self.commit_selected_checked(
            selections,
            preserve_partial_index_paths,
            message,
            amend,
            None,
        )
    }

    /// Like [`Self::commit_selected`], but when `amend` is `true` and `expected_amend_head_oid`
    /// is supplied, verifies `HEAD` still matches before touching the index or amending.
    pub fn commit_selected_checked(
        &self,
        selections: &[PartialCommitFile],
        preserve_partial_index_paths: &HashSet<String>,
        message: &str,
        amend: bool,
        expected_amend_head_oid: Option<&str>,
    ) -> VcsResult<String> {
        if !self.is_valid_worktree() || is_bare_repo(&self.workdir) {
            return Err(VcsError::from(
                "Cannot commit in an invalid or bare repository",
            ));
        }

        let clean_msg = message.replace("\r\n", "\n");
        if clean_msg.trim().is_empty() {
            return Err(VcsError::from("Commit message cannot be empty"));
        }

        let is_merging = self.is_merging();
        let whole_index_op = if is_merging {
            Some(WholeIndexOp::Merge)
        } else if self.is_cherry_picking() {
            Some(WholeIndexOp::CherryPick)
        } else if self.is_reverting() {
            Some(WholeIndexOp::Revert)
        } else {
            None
        };
        if is_merging && amend {
            return Err(VcsError::from("Cannot amend while a merge is in progress"));
        }
        if index_has_unresolved_conflicts(&self.workdir, None)? {
            return Err(VcsError::from(if is_merging {
                "Resolve all merge conflicts before committing"
            } else {
                "Resolve all conflicts before committing"
            }));
        }
        if let Some(op) = whole_index_op {
            let label = op.label();
            if amend {
                return Err(VcsError::from(format!(
                    "Cannot amend while a {label} is in progress"
                )));
            }
            if !preserve_partial_index_paths.is_empty()
                || selections.iter().any(|s| s.selected_hunks.is_some())
            {
                return Err(VcsError::from(format!(
                    "Partial file or hunk selection is not allowed during a {label}; commit the full resolved index instead"
                )));
            }
            if !selections.is_empty() {
                let selected_set: HashSet<String> = selections
                    .iter()
                    .map(|s| {
                        s.rel_path
                            .replace('\\', "/")
                            .trim_end_matches('/')
                            .to_string()
                    })
                    .collect();
                let porcelain = read_porcelain_entries_checked(&self.workdir)?;
                for entry in porcelain {
                    if entry.is_staged {
                        if !selected_set.contains(&entry.rel_path) {
                            return Err(VcsError::from(format!(
                                "Partial file selection is not allowed during a {label}; all resolved index changes must be committed together"
                            )));
                        }
                    } else if selected_set.contains(&entry.rel_path) {
                        return Err(VcsError::from(format!(
                            "Partial file selection is not allowed during a {label}; '{}' is not staged in the resolved index",
                            entry.rel_path
                        )));
                    }
                }
            }
        }
        let use_native_whole_index = whole_index_op.is_some();
        if selections.is_empty() && !amend && !use_native_whole_index {
            return Err(VcsError::from("No files selected to commit"));
        }
        let (orig_sym_ref, old_head_oid) = read_consistent_head_target(&self.workdir)?;
        let pinned_amend_oid = if amend {
            let Some(ref cur_head) = old_head_oid else {
                return Err(VcsError::from("No previous commit to amend"));
            };
            if let Some(exp_raw) = expected_amend_head_oid {
                let exp = exp_raw.trim();
                let matches = exp.is_ascii()
                    && if exp.len() >= 40 {
                        cur_head.eq_ignore_ascii_case(exp)
                    } else {
                        exp.len() >= 7
                            && cur_head.len() >= exp.len()
                            && cur_head[..exp.len()].eq_ignore_ascii_case(exp)
                    };
                if !matches {
                    return Err(VcsError::Message(
                        "Amend aborted: HEAD changed since the amended commit was loaded — refresh and review HEAD before amending"
                            .to_string(),
                    ));
                }
            }
            Some(cur_head.clone())
        } else {
            None
        };

        // For ordinary partial commits (`!use_native_whole_index`), reserve the live `.git/index`
        // via Git's `.lock` file before advancing `HEAD`, prepare both the commit index and a
        // replacement live index in isolation, and atomically publish the replacement live index
        // afterward. Merge, cherry-pick, and revert commits use the live index natively.
        let mut commit_index_guard: Option<TempIndexGuard> = None;
        let mut live_index_lock: Option<LiveIndexLockGuard> = None;
        let mut replacement_index_guard: Option<TempIndexGuard> = None;
        let mut selected_paths: HashSet<String> = HashSet::new();

        if !use_native_whole_index {
            for sel in selections {
                validate_repo_rel_path(sel.rel_path.trim_end_matches(['/', '\\']))?;
            }
            for p in preserve_partial_index_paths {
                validate_repo_rel_path(p.trim_end_matches(['/', '\\']))?;
            }
            let live_index = git_path(&self.workdir, "index")?;
            if let Some(parent) = live_index.parent() {
                fs::create_dir_all(parent)?;
            }
            let lock_guard = LiveIndexLockGuard::acquire(&live_index)?;
            let repl_guard = create_replacement_index_guard(&self.workdir, &live_index)?;
            if index_has_unresolved_conflicts(&self.workdir, Some(repl_guard.path()))? {
                return Err(VcsError::from("Resolve all conflicts before committing"));
            }

            let preserve_partial_set: HashSet<String> = preserve_partial_index_paths
                .iter()
                .map(|p| normalize_rel(p))
                .collect();
            let selected_set: HashSet<String> = selections
                .iter()
                .map(|s| normalize_rel(&s.rel_path))
                .collect();
            let porcelain = read_porcelain_entries(&self.workdir);
            let mut renamed_orig_by_rel: HashMap<String, String> = HashMap::new();
            for entry in porcelain {
                if entry.is_staged {
                    if let Some(orig) = entry.orig_path {
                        renamed_orig_by_rel
                            .insert(normalize_rel(&entry.rel_path), normalize_rel(&orig));
                    }
                }
            }

            let guard = create_temp_index_guard(&self.workdir, old_head_oid.as_deref())?;
            let index_env = [("GIT_INDEX_FILE", guard.path().as_os_str())];

            for sel in selections {
                let rel_norm = validate_repo_rel_path(sel.rel_path.trim_end_matches(['/', '\\']))?;
                selected_paths.insert(rel_norm.clone());
                let abs = self.workdir.join(&rel_norm);

                if let Some(orig_rel) = renamed_orig_by_rel.get(&rel_norm) {
                    if !selected_set.contains(orig_rel) && !self.workdir.join(orig_rel).exists() {
                        selected_paths.insert(orig_rel.clone());
                        run_git_stdout_with_env(
                            &self.workdir,
                            [
                                "--literal-pathspecs",
                                "update-index",
                                "--force-remove",
                                "--",
                                orig_rel,
                            ],
                            &index_env,
                        )?;
                    }
                }

                if sel.selected_hunks.is_none() && preserve_partial_set.contains(&rel_norm) {
                    if let Some((mode, oid)) =
                        read_index_stage0_entry(&self.workdir, Some(repl_guard.path()), &rel_norm)
                    {
                        let cacheinfo = format!("{mode},{oid},{rel_norm}");
                        run_git_stdout_with_env(
                            &self.workdir,
                            ["update-index", "--add", "--cacheinfo", &cacheinfo],
                            &index_env,
                        )?;
                    } else {
                        run_git_stdout_with_env(
                            &self.workdir,
                            [
                                "--literal-pathspecs",
                                "update-index",
                                "--force-remove",
                                "--",
                                &rel_norm,
                            ],
                            &index_env,
                        )?;
                    }
                    continue;
                }

                if !abs.exists() {
                    if sel.selected_hunks.as_ref().is_none_or(|s| !s.is_empty()) {
                        run_git_stdout_with_env(
                            &self.workdir,
                            [
                                "--literal-pathspecs",
                                "update-index",
                                "--force-remove",
                                "--",
                                &rel_norm,
                            ],
                            &index_env,
                        )?;
                    }
                    continue;
                }

                let Some(hunk_ids) = &sel.selected_hunks else {
                    run_git_stdout_with_env(
                        &self.workdir,
                        ["--literal-pathspecs", "add", "--", &rel_norm],
                        &index_env,
                    )
                    .map_err(|e| VcsError::Message(format!("Failed staging {rel_norm}: {e}")))?;
                    continue;
                };

                let raw_working_bytes = fs::read(&abs)
                    .map_err(|e| VcsError::Message(format!("Failed reading {rel_norm}: {e}")))?;
                let work_blob_bytes =
                    clean_working_bytes_for_git(&self.workdir, &rel_norm, &raw_working_bytes)?;
                let raw_head = old_head_oid.as_deref().and_then(|oid| {
                    renamed_orig_by_rel.get(&rel_norm).map_or_else(
                        || read_raw_commit_blob(&self.workdir, oid, &rel_norm),
                        |orig_rel| read_raw_commit_blob(&self.workdir, oid, orig_rel),
                    )
                });
                let head_bytes = raw_head.as_deref().unwrap_or(&[]);
                let staged_bytes =
                    build_selected_hunks_raw_bytes(head_bytes, &work_blob_bytes, hunk_ids)?;
                write_raw_blob_to_index(
                    &self.workdir,
                    Some(guard.path()),
                    &rel_norm,
                    &staged_bytes,
                )?;
            }

            commit_index_guard = Some(guard);
            live_index_lock = Some(lock_guard);
            replacement_index_guard = Some(repl_guard);
        }

        ensure_git_author_identity(&self.workdir)?;
        let index_override = commit_index_guard.as_ref().map(TempIndexGuard::path);
        let new_head_oid = if let Some(ref pinned_oid) = pinned_amend_oid {
            #[cfg(test)]
            invoke_before_amend_spawn_hook(&self.workdir)?;
            let (cur_sym, cur_oid) = read_consistent_head_target(&self.workdir)?;
            if cur_sym != orig_sym_ref || cur_oid.as_deref() != Some(pinned_oid.as_str()) {
                return Err(VcsError::Message(
                    "Amend aborted: HEAD changed while preparing the amended commit — refresh and review HEAD before amending"
                        .to_string(),
                ));
            }
            let amend_gitdir = create_isolated_amend_gitdir_guard(&self.workdir, pinned_oid)?;
            run_git_commit_cli(
                &self.workdir,
                Some(&amend_gitdir.0),
                index_override,
                &clean_msg,
                true,
            )?;
            let amended_out = run_git_raw_with_git_dir(
                &self.workdir,
                &amend_gitdir.0,
                ["rev-parse", "--verify", "HEAD^{commit}"],
                None,
                &[],
            )?;
            if !amended_out.status.success() {
                return Err(VcsError::Git(extract_cli_error(&amended_out)));
            }
            let amended_oid = String::from_utf8_lossy(&amended_out.stdout)
                .trim()
                .to_string();
            #[cfg(test)]
            invoke_before_amend_cas_publish_hook(&self.workdir)?;
            let sym_matches = symbolic_ref_head(&self.workdir)? == orig_sym_ref
                && (orig_sym_ref.is_some()
                    || !resolve_git_dir(&self.workdir)
                        .and_then(|d| fs::read(d.join("HEAD")).ok())
                        .is_some_and(|b| b.starts_with(b"ref:")));
            if !sym_matches {
                return Err(VcsError::Message(
                    "Amend aborted: HEAD changed while amending — refresh and review HEAD before amending"
                        .to_string(),
                ));
            }
            let subject = clean_msg
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim();
            let reflog_msg = format!("commit (amend): {subject}");
            let cas_out = if let Some(ref branch_ref) = orig_sym_ref {
                run_git_raw(
                    &self.workdir,
                    [
                        "update-ref",
                        "-m",
                        &reflog_msg,
                        branch_ref,
                        &amended_oid,
                        pinned_oid,
                    ],
                    None,
                )?
            } else {
                run_git_raw(
                    &self.workdir,
                    [
                        "update-ref",
                        "--no-deref",
                        "-m",
                        &reflog_msg,
                        "HEAD",
                        &amended_oid,
                        pinned_oid,
                    ],
                    None,
                )?
            };
            if !cas_out.status.success() {
                return Err(VcsError::Message(
                    "Amend aborted: HEAD changed while amending — refresh and review HEAD before amending"
                        .to_string(),
                ));
            }
            amended_oid
        } else {
            run_git_commit_cli(&self.workdir, None, index_override, &clean_msg, false)?;
            run_git_text(&self.workdir, ["rev-parse", "HEAD"])?
                .trim()
                .to_string()
        };

        if !use_native_whole_index {
            let sync_result: VcsResult<()> = (|| {
                let mut lock = live_index_lock
                    .take()
                    .ok_or_else(|| VcsError::from("Missing live index lock"))?;
                let repl = replacement_index_guard
                    .as_ref()
                    .ok_or_else(|| VcsError::from("Missing replacement index"))?;
                let mut sync_paths = selected_paths;
                let tree_bytes = if let Some(ref old_oid) = old_head_oid {
                    run_git_stdout(
                        &self.workdir,
                        [
                            "-c",
                            "core.quotepath=false",
                            "diff-tree",
                            "--no-commit-id",
                            "--name-only",
                            "-r",
                            "-z",
                            old_oid,
                            &new_head_oid,
                        ],
                    )?
                } else {
                    run_git_stdout(
                        &self.workdir,
                        [
                            "-c",
                            "core.quotepath=false",
                            "ls-tree",
                            "-r",
                            "--name-only",
                            "-z",
                            &new_head_oid,
                        ],
                    )?
                };
                for part in tree_bytes.split(|&b| b == 0) {
                    if !part.is_empty() {
                        sync_paths.insert(
                            String::from_utf8_lossy(part)
                                .replace('\\', "/")
                                .trim_end_matches('/')
                                .to_string(),
                        );
                    }
                }
                for rel_norm in sync_paths {
                    restore_path_to_treeish_in_index_in(
                        &self.workdir,
                        Some(repl.path()),
                        Some(&new_head_oid),
                        &rel_norm,
                    )?;
                }
                lock.publish_from_index_file(repl.path())
            })();
            if let Err(err) = sync_result {
                return Err(VcsError::CommitIndexSyncFailed {
                    commit_oid: new_head_oid,
                    recovery: "inspect `git status` and reconcile the index (for example, run `git reset --mixed HEAD` if no other staged entries must be preserved)".to_string(),
                    detail: err.to_string(),
                });
            }
        }

        Ok(new_head_oid)
    }

    pub fn commit_graph(&self, filter: &LogFilter, limit: usize) -> VcsResult<Vec<CommitGraphRow>> {
        build_commit_graph(&self.workdir, filter, limit)
    }

    pub fn commit_changed_files(&self, oid_hex: &str) -> VcsResult<Vec<(String, FileVcsStatus)>> {
        let (_, _, entries) = read_commit_diff_tree_entries(&self.workdir, oid_hex)?;
        Ok(entries
            .into_iter()
            .map(|e| (e.new_path, e.status))
            .collect())
    }

    pub fn commit_file_diff_details(
        &self,
        oid_hex: &str,
        rel_path: &str,
    ) -> VcsResult<CommitFileDiff> {
        let raw = self.commit_file_raw_diff_details(oid_hex, rel_path)?;
        Ok(CommitFileDiff {
            old_path: raw.old_path,
            old_text: raw
                .old_bytes
                .as_deref()
                .map_or_else(String::new, decode_blob_text),
            new_text: raw
                .new_bytes
                .as_deref()
                .map_or_else(String::new, decode_blob_text),
            status: raw.status,
            is_merge_first_parent: raw.is_merge_first_parent,
        })
    }

    /// Reads the raw binary blobs for `rel_path` in `oid_hex` vs its first parent, returning
    /// `None` for the absent side on additions/deletions.
    pub fn commit_file_raw_diff_details(
        &self,
        oid_hex: &str,
        rel_path: &str,
    ) -> VcsResult<CommitFileRawDiff> {
        let (full_oid, is_merge_first_parent, entries) =
            read_commit_diff_tree_entries(&self.workdir, oid_hex)?;
        let rel_norm = rel_path.replace('\\', "/");

        let mut matched: Option<DiffTreeEntry> = None;
        let mut deleted_fallback: Option<DiffTreeEntry> = None;
        for entry in entries {
            if entry.status != FileVcsStatus::Deleted && entry.new_path == rel_norm {
                matched = Some(entry);
                break;
            }
            if entry.status == FileVcsStatus::Deleted && entry.old_path == rel_norm {
                deleted_fallback = Some(entry);
            }
        }

        if let Some(entry) = matched.or(deleted_fallback) {
            let old_bytes = if entry.status == FileVcsStatus::Added {
                None
            } else {
                read_blob_by_oid(&self.workdir, &entry.old_oid)
            };
            let new_bytes = if entry.status == FileVcsStatus::Deleted {
                None
            } else {
                read_blob_by_oid(&self.workdir, &entry.new_oid)
            };
            return Ok(CommitFileRawDiff {
                old_path: if entry.status == FileVcsStatus::Added {
                    None
                } else {
                    Some(entry.old_path)
                },
                old_bytes,
                new_bytes,
                status: entry.status,
                is_merge_first_parent,
            });
        }

        let parent_rev = format!("{full_oid}^1");
        let old_bytes = read_raw_commit_blob(&self.workdir, &parent_rev, &rel_norm);
        let new_bytes = read_raw_commit_blob(&self.workdir, &full_oid, &rel_norm);
        Ok(CommitFileRawDiff {
            old_path: Some(rel_norm),
            old_bytes,
            new_bytes,
            status: FileVcsStatus::Modified,
            is_merge_first_parent,
        })
    }

    pub fn commit_file_diff(&self, oid_hex: &str, rel_path: &str) -> VcsResult<(String, String)> {
        let d = self.commit_file_diff_details(oid_hex, rel_path)?;
        Ok((d.old_text, d.new_text))
    }

    /// Reads the raw binary content of `rel_path` at commit `oid_hex`, or `Ok(None)`
    /// if the file did not exist in that commit's tree.
    pub fn read_raw_file_at_commit(
        &self,
        oid_hex: &str,
        rel_path: &str,
    ) -> VcsResult<Option<Vec<u8>>> {
        let spec = format!("{oid_hex}^{{commit}}");
        let full_oid = run_git_text(&self.workdir, ["rev-parse", "--verify", &spec])?
            .trim()
            .to_string();
        let rel_norm = validate_repo_rel_path(rel_path)?;
        Ok(read_raw_commit_blob(&self.workdir, &full_oid, &rel_norm))
    }

    /// Reads the UTF-8/auto-decoded text content of `rel_path` at commit `oid_hex`, or `Ok(None)`
    /// if the file did not exist in that commit's tree.
    pub fn read_file_at_commit(&self, oid_hex: &str, rel_path: &str) -> VcsResult<Option<String>> {
        Ok(self
            .read_raw_file_at_commit(oid_hex, rel_path)?
            .map(|b| decode_blob_text(&b)))
    }

    /// Reverts `rel_path` in both the Git index and working tree to match `HEAD` using Git's
    /// native checkout/index rules (preserving raw encodings, CRLF/LF filters, and file modes).
    ///
    /// For files not present in `HEAD` (such as staged additions), unstages the entry and removes
    /// the working-tree file, restoring any rename source path if applicable. Validates both rename
    /// endpoints before mutating the index or worktree so an unexpected file at the rename source
    /// aborts cleanly without overwriting it.
    /// Returns `Ok(true)` if `rel_path` was restored on disk from `HEAD`, or `Ok(false)` if it
    /// did not exist in `HEAD` and was removed.
    pub fn revert_file_to_head(&self, rel_path: &str) -> VcsResult<bool> {
        if !self.is_valid_worktree() || is_bare_repo(&self.workdir) {
            return Err(VcsError::from(
                "Cannot revert file in an invalid or bare repository",
            ));
        }
        let rel_norm = validate_repo_rel_path(rel_path)?;

        let porcelain_orig: Option<String> = read_porcelain_entries_checked(&self.workdir)?
            .into_iter()
            .find(|e| e.rel_path == rel_norm && e.is_rename)
            .and_then(|e| e.orig_path);

        let has_head = has_head_commit(&self.workdir);
        let in_head = has_head && path_in_head(&self.workdir, &rel_norm)?;

        let rel_abs = self.workdir.join(&rel_norm);
        match fs::symlink_metadata(&rel_abs) {
            Ok(meta) => {
                if !in_head && !(meta.is_file() || meta.file_type().is_symlink()) {
                    return Err(VcsError::from(format!(
                        "Cannot revert '{rel_norm}': unexpected non-file entry at destination"
                    )));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(VcsError::from(format!(
                    "Cannot inspect '{rel_norm}' before revert: {e}"
                )));
            }
        }

        let validated_orig = if let Some(orig_raw) = porcelain_orig {
            let orig_norm = validate_repo_rel_path(&orig_raw)?;
            if orig_norm == rel_norm {
                None
            } else {
                if !has_head || !path_in_head(&self.workdir, &orig_norm)? {
                    return Err(VcsError::from(format!(
                        "Cannot revert rename '{orig_norm}' -> '{rel_norm}': original path is missing from HEAD"
                    )));
                }
                if path_in_index(&self.workdir, &orig_norm)? {
                    return Err(VcsError::from(format!(
                        "Cannot revert rename '{orig_norm}' -> '{rel_norm}': original path already has an index entry"
                    )));
                }
                let orig_abs = self.workdir.join(&orig_norm);
                if !is_same_case_only_rename(&rel_abs, &orig_abs, &rel_norm, &orig_norm) {
                    validate_absent_rename_source(&self.workdir, &orig_norm)?;
                }
                Some(orig_norm)
            }
        } else {
            None
        };

        if in_head {
            run_git_stdout(
                &self.workdir,
                ["--literal-pathspecs", "checkout", "HEAD", "--", &rel_norm],
            )?;
            if let Some(ref orig) = validated_orig {
                run_git_stdout(
                    &self.workdir,
                    ["--literal-pathspecs", "checkout", "HEAD", "--", orig],
                )?;
            }
            return Ok(true);
        }

        run_git_stdout(
            &self.workdir,
            [
                "--literal-pathspecs",
                "rm",
                "--cached",
                "--force",
                "--ignore-unmatch",
                "--",
                &rel_norm,
            ],
        )?;
        if let Ok(meta) = fs::symlink_metadata(&rel_abs) {
            if meta.is_file() || meta.file_type().is_symlink() {
                fs::remove_file(&rel_abs).map_err(|e| {
                    VcsError::from(format!("Failed to remove {}: {e}", rel_abs.display()))
                })?;
            }
        }
        if let Some(ref orig) = validated_orig {
            run_git_stdout(
                &self.workdir,
                ["--literal-pathspecs", "checkout", "HEAD", "--", orig],
            )?;
        }
        Ok(false)
    }
}

fn read_commit_diff_tree_entries(
    workdir: &Path,
    oid_hex: &str,
) -> VcsResult<(String, bool, Vec<DiffTreeEntry>)> {
    let spec = format!("{oid_hex}^{{commit}}");
    let full_oid = run_git_text(workdir, ["rev-parse", "--verify", &spec])?
        .trim()
        .to_string();
    let parents_line = run_git_text(workdir, ["rev-list", "--parents", "-n", "1", &full_oid])?;
    let parent_oids: Vec<&str> = parents_line.split_whitespace().skip(1).collect();
    let (is_merge_first_parent, bytes) = if parent_oids.len() > 1 {
        let out = run_git_stdout(
            workdir,
            [
                "-c",
                "core.quotepath=false",
                "diff-tree",
                "--no-commit-id",
                "-r",
                "-M",
                "--raw",
                "--no-abbrev",
                "-z",
                parent_oids[0],
                &full_oid,
            ],
        )?;
        (true, out)
    } else {
        let out = run_git_stdout(
            workdir,
            [
                "-c",
                "core.quotepath=false",
                "diff-tree",
                "--no-commit-id",
                "-r",
                "-M",
                "--raw",
                "--root",
                "--no-abbrev",
                "-z",
                &full_oid,
            ],
        )?;
        (false, out)
    };

    let tokens: Vec<&[u8]> = bytes.split(|&b| b == 0).collect();
    let mut entries = Vec::new();
    let mut i = 0;

    while i < tokens.len() {
        let header_tok = tokens[i];
        i += 1;
        if header_tok.is_empty() || !header_tok.starts_with(b":") {
            continue;
        }
        let header_str = String::from_utf8_lossy(&header_tok[1..]);
        let parts: Vec<&str> = header_str.split_whitespace().collect();
        if parts.len() < 5 {
            continue;
        }
        let old_oid = parts[2].to_string();
        let new_oid = parts[3].to_string();
        let status_code = parts[4];

        let Some(path1_tok) = tokens.get(i) else {
            break;
        };
        i += 1;
        let p1 = String::from_utf8_lossy(path1_tok).replace('\\', "/");

        let is_rename_or_copy = status_code.starts_with('R') || status_code.starts_with('C');
        let (old_path, new_path) = if is_rename_or_copy {
            let Some(path2_tok) = tokens.get(i) else {
                break;
            };
            i += 1;
            let p2 = String::from_utf8_lossy(path2_tok).replace('\\', "/");
            (p1, p2)
        } else {
            (p1.clone(), p1)
        };

        let status = match status_code.chars().next() {
            Some('A') => FileVcsStatus::Added,
            Some('D') => FileVcsStatus::Deleted,
            Some('R') => FileVcsStatus::Renamed,
            Some('U') => FileVcsStatus::Conflicted,
            _ => FileVcsStatus::Modified,
        };

        entries.push(DiffTreeEntry {
            old_path,
            new_path,
            old_oid,
            new_oid,
            status,
        });
    }

    Ok((full_oid, is_merge_first_parent, entries))
}

/// Invokes system `git commit --file=-` (plus `--amend` when requested), optionally using an isolated index.
fn run_git_commit_cli(
    workdir: &Path,
    git_dir_override: Option<&Path>,
    index_file: Option<&Path>,
    message: &str,
    amend: bool,
) -> VcsResult<()> {
    let mut args = vec!["commit", "--file=-"];
    if amend {
        args.push("--amend");
    }
    let envs_buf = index_env_for(index_file);
    let output = match git_dir_override {
        Some(git_dir) => {
            run_git_raw_with_git_dir(workdir, git_dir, args, Some(message.as_bytes()), &envs_buf)?
        }
        None => run_git_raw_with_env(workdir, args, Some(message.as_bytes()), &envs_buf)?,
    };
    if output.status.success() {
        Ok(())
    } else {
        Err(VcsError::Git(extract_cli_error(&output)))
    }
}
