//! Git workspace orchestration backed by the host `git` CLI, covering status,
//! HEAD diff, partial hunk staging/commit, amend, branches, checkout, merge + 3-way conflicts,
//! cherry-pick, revert, reset, tag, stash, blame, outgoing commits preview, and fetch/pull/push.

mod branches;
mod commit;
mod history_and_remote;
mod hunk_staging;
mod plumbing;

pub use commit::{CommitFileDiff, CommitFileRawDiff};
pub use history_and_remote::{PushDestination, PushOptions, PushPreviewInfo};
pub(crate) use plumbing::validate_repo_rel_path;

use crate::diff_engine::{
    compute_diff_with_options, DiffHighlightMode, DiffHunk, DiffIgnoreMode, DiffOptions, HunkKind,
};
use crate::error::{VcsError, VcsResult};
use crate::git_cli::{
    git_path, resolve_git_dir, run_git_stdout, run_git_text, run_git_unscoped_stdout,
    run_git_unscoped_text,
};
use plumbing::{
    read_head_blob, read_head_blobs_batched, read_index_blob, read_porcelain_entries,
    read_raw_head_blob, read_raw_head_blob_resolving_rename, read_working_file_bounded,
    read_working_head_blob, BatchHeadBlob, BoundedFileContent,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Maximum file size (in bytes) decoded and diffed eagerly by [`GitWorkspace::changed_files`].
/// Larger or binary files are still reported with accurate VCS status and an empty diff payload.
pub const MAX_CHANGED_FILE_DIFF_BYTES: u64 = crag_core::LARGE_FILE_THRESHOLD_BYTES;

/// Atomic snapshot of `HEAD` branch label, full commit OID (when born), and `(ahead, behind)`
/// counts read from a single `git status --porcelain=v2 --branch --untracked-files=no` query.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeadBranchStatus {
    pub branch: String,
    pub head_oid: Option<String>,
    pub ahead_behind: (usize, usize),
    pub detached: bool,
    pub valid_worktree: bool,
}

#[derive(Debug, Clone, Default)]
pub struct WorkingTreeSnapshot {
    pub current_branch: String,
    pub file_statuses: HashMap<PathBuf, FileVcsStatus>,
    pub changed_files: Vec<ChangedFileEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileVcsStatus {
    Clean,
    Modified,
    Added,
    Untracked,
    Deleted,
    Conflicted,
    Renamed,
    Ignored,
}

#[derive(Debug, Clone)]
pub struct ChangedFileEntry {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub status: FileVcsStatus,
    pub is_staged: bool,
    pub has_unstaged: bool,
    pub head_text: String,
    pub working_text: String,
    pub hunks: Vec<DiffHunk>,
}

#[derive(Debug, Clone)]
pub struct BranchInfo {
    pub name: String,
    pub is_remote: bool,
    pub is_head: bool,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Debug, Clone)]
pub struct BlameLine {
    pub line_1based: usize,
    pub short_oid: String,
    pub oid: String,
    pub author: String,
    pub date_str: String,
    pub summary: String,
}

#[derive(Debug, Clone)]
pub struct StashEntry {
    pub index: usize,
    pub message: String,
    pub oid: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitResetMode {
    Soft,
    Mixed,
    Hard,
}

#[derive(Debug, Clone)]
pub struct PartialCommitFile {
    pub rel_path: String,
    /// `None` means commit the entire working file (or deletion); `Some(set)` commits only checked diff hunks.
    pub selected_hunks: Option<HashSet<usize>>,
}

#[derive(Debug, Clone)]
pub(super) struct PorcelainEntry {
    pub rel_path: String,
    pub orig_path: Option<String>,
    pub status: FileVcsStatus,
    pub is_staged: bool,
    pub has_unstaged: bool,
    pub is_rename: bool,
}

#[derive(Debug, Clone)]
pub struct GitWorkspace {
    pub(super) workdir: PathBuf,
}

impl GitWorkspace {
    pub fn discover(path: &Path) -> Option<Self> {
        let mut probe = if path.is_file() {
            path.parent()?.to_path_buf()
        } else {
            path.to_path_buf()
        };
        while !probe.is_dir() {
            probe = probe.parent()?.to_path_buf();
        }
        let inside = run_git_unscoped_text(&probe, ["rev-parse", "--is-inside-work-tree"]).ok()?;
        if inside.trim() != "true" {
            return None;
        }
        let toplevel = run_git_unscoped_text(&probe, ["rev-parse", "--show-toplevel"]).ok()?;
        let top_path = Path::new(toplevel.trim());
        if top_path.as_os_str().is_empty() {
            return None;
        }
        Some(Self {
            workdir: crag_core::canonicalize_loose(top_path),
        })
    }

    /// Initializes a brand-new Git repository at `workdir` (`Git -> Initialize Git Repository`).
    pub fn init_repo(workdir: &Path) -> VcsResult<Self> {
        let base_dir = workdir
            .parent()
            .filter(|p| p.is_dir())
            .map_or_else(std::env::temp_dir, Path::to_path_buf);
        let target_str = workdir.to_string_lossy().into_owned();
        run_git_unscoped_stdout(&base_dir, ["init", "--", &target_str])?;
        Ok(Self {
            workdir: crag_core::canonicalize_loose(workdir),
        })
    }

    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    pub(super) fn is_valid_worktree(&self) -> bool {
        resolve_git_dir(&self.workdir).is_some()
    }

    /// Returns `true` when `self.workdir` still contains a resolvable `.git` directory or gitfile.
    pub fn has_valid_worktree(&self) -> bool {
        self.is_valid_worktree()
    }

    /// Returns `false` only when `self.workdir`'s `.git` metadata is genuinely absent/invalid on
    /// disk or `rev-parse --show-toplevel` succeeds and points to a different directory. Transient
    /// `git` process failures (e.g. spawn contention) while `.git` remains intact return `true` so
    /// periodic polling does not detach the workspace and discard user drafts.
    pub fn is_repo_present(&self) -> bool {
        use std::io::ErrorKind;
        let dot_git = self.workdir.join(".git");
        match fs::symlink_metadata(&dot_git) {
            Err(e) if e.kind() == ErrorKind::NotFound => return false,
            Ok(meta) if meta.is_dir() => {
                let head_missing = fs::symlink_metadata(dot_git.join("HEAD"))
                    .is_err_and(|e| e.kind() == ErrorKind::NotFound);
                let common_missing = fs::symlink_metadata(dot_git.join("commondir"))
                    .is_err_and(|e| e.kind() == ErrorKind::NotFound);
                if head_missing && common_missing {
                    return false;
                }
            }
            Ok(meta) if meta.is_file() => {
                if let Ok(content) = fs::read_to_string(&dot_git) {
                    let Some(raw) = content
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .and_then(|l| l.trim().strip_prefix("gitdir:"))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        return false;
                    };
                    let path = PathBuf::from(raw);
                    let resolved = if path.is_absolute() {
                        path
                    } else {
                        self.workdir.join(path)
                    };
                    if fs::symlink_metadata(&resolved)
                        .is_err_and(|e| e.kind() == ErrorKind::NotFound)
                    {
                        return false;
                    }
                }
            }
            Err(_) | Ok(_) => {}
        }
        match run_git_text(&self.workdir, ["rev-parse", "--show-toplevel"]) {
            Ok(top) => {
                let top_path = Path::new(top.trim());
                !top_path.as_os_str().is_empty()
                    && crag_core::paths_resolve_to_same_file(top_path, &self.workdir)
            }
            Err(_) => true,
        }
    }

    /// Verifies that `self.workdir` still owns its Git repository root and has not fallen through
    /// to an ancestor repository after its `.git` entry was removed or moved.
    pub fn ensure_valid_worktree(&self) -> VcsResult<()> {
        if !self.is_valid_worktree() {
            return Err(VcsError::Message(format!(
                "Git repository is no longer present at {}",
                self.workdir.display()
            )));
        }
        let top = run_git_text(&self.workdir, ["rev-parse", "--show-toplevel"]).map_err(|_| {
            VcsError::Message(format!(
                "Git repository is no longer valid at {}",
                self.workdir.display()
            ))
        })?;
        let top_path = Path::new(top.trim());
        if top_path.as_os_str().is_empty()
            || !crag_core::paths_resolve_to_same_file(top_path, &self.workdir)
        {
            return Err(VcsError::Message(format!(
                "Git repository is no longer valid at {}",
                self.workdir.display()
            )));
        }
        Ok(())
    }

    /// Reads the current branch label, full `HEAD` OID, and `(ahead, behind)` counts atomically
    /// from a single `git status --porcelain=v2 --branch --untracked-files=no` invocation,
    /// returning `Err` if worktree validation or `git status` fails.
    pub fn head_branch_status_checked(&self) -> VcsResult<HeadBranchStatus> {
        self.ensure_valid_worktree()?;
        let out = run_git_text(
            &self.workdir,
            [
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=no",
            ],
        )?;
        let mut oid = "";
        let mut head = "";
        let mut ahead_behind = (0usize, 0usize);
        for line in out.lines() {
            if let Some(rest) = line.strip_prefix("# branch.oid ") {
                oid = rest.trim();
            } else if let Some(rest) = line.strip_prefix("# branch.head ") {
                head = rest.trim();
            } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
                let mut parts = rest.split_whitespace();
                let a = parts
                    .next()
                    .and_then(|s| s.strip_prefix('+'))
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                let b = parts
                    .next()
                    .and_then(|s| s.strip_prefix('-'))
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                ahead_behind = (a, b);
            } else if !line.starts_with('#') {
                break;
            }
        }
        if oid == "(initial)" || oid.is_empty() {
            let branch = if head.is_empty() || head == "(detached)" {
                "main"
            } else {
                head
            };
            return Ok(HeadBranchStatus {
                branch: format!("{branch} (unborn)"),
                head_oid: None,
                ahead_behind: (0, 0),
                detached: false,
                valid_worktree: true,
            });
        }
        if head == "(detached)" || head.is_empty() {
            let branch = if oid.len() >= 7 {
                format!("HEAD@{}", &oid[..7])
            } else {
                "HEAD".to_string()
            };
            return Ok(HeadBranchStatus {
                branch,
                head_oid: Some(oid.to_string()),
                ahead_behind: (0, 0),
                detached: true,
                valid_worktree: true,
            });
        }
        Ok(HeadBranchStatus {
            branch: head.to_string(),
            head_oid: Some(oid.to_string()),
            ahead_behind,
            detached: false,
            valid_worktree: true,
        })
    }

    /// Reads the current branch label, full `HEAD` OID, and `(ahead, behind)` counts atomically
    /// from a single `git status --porcelain=v2 --branch --untracked-files=no` invocation.
    pub fn head_branch_status(&self) -> HeadBranchStatus {
        self.head_branch_status_checked()
            .unwrap_or_else(|_| HeadBranchStatus {
                valid_worktree: self.is_repo_present(),
                ..HeadBranchStatus::default()
            })
    }

    pub fn current_branch(&self) -> String {
        if !self.is_valid_worktree() {
            return String::new();
        }
        if let Some(branch) = resolve_branch_from_git_dir(&self.workdir) {
            return branch;
        }
        self.head_branch_status().branch
    }

    pub fn file_statuses(&self) -> HashMap<PathBuf, FileVcsStatus> {
        if !self.is_valid_worktree() {
            return HashMap::new();
        }
        let entries = read_porcelain_entries(&self.workdir);
        self.file_statuses_from_entries(&entries)
    }

    fn file_statuses_from_entries(
        &self,
        entries: &[PorcelainEntry],
    ) -> HashMap<PathBuf, FileVcsStatus> {
        let mut map = HashMap::new();
        for entry in entries {
            if entry.status != FileVcsStatus::Clean {
                let abs = crag_core::canonicalize_loose(&self.workdir.join(&entry.rel_path));
                map.insert(abs, entry.status);
            }
        }
        map
    }

    pub fn head_file_content(&self, abs_path: &Path) -> Option<String> {
        if !self.is_valid_worktree() {
            return None;
        }
        let rel = self.to_rel_path(abs_path)?;
        read_head_blob(&self.workdir, &rel)
    }

    /// Returns raw `HEAD:<rel>` bytes for `abs_path` directly, without staged-rename resolution.
    pub fn head_file_bytes(&self, abs_path: &Path) -> Option<Vec<u8>> {
        if !self.is_valid_worktree() {
            return None;
        }
        let rel = self.to_rel_path(abs_path)?;
        read_raw_head_blob(&self.workdir, &rel)
    }

    /// Returns `(head_rel_path, raw_bytes)` for `abs_path` in `HEAD`, resolving staged renames
    /// back to their original `HEAD` path in a single `git cat-file` read for non-renames.
    pub fn head_file_raw_bytes_with_path(&self, abs_path: &Path) -> Option<(String, Vec<u8>)> {
        if !self.is_valid_worktree() {
            return None;
        }
        let rel = self.to_rel_path(abs_path)?;
        read_raw_head_blob_resolving_rename(&self.workdir, &rel)
    }

    /// Returns raw `HEAD` bytes for `abs_path`, resolving staged renames back to their original `HEAD` path.
    pub fn head_file_raw_bytes(&self, abs_path: &Path) -> Option<Vec<u8>> {
        self.head_file_raw_bytes_with_path(abs_path)
            .map(|(_, bytes)| bytes)
    }

    /// Returns the `HEAD` blob for `abs_path` converted to working-tree representation via
    /// Git's checkout filters (`core.autocrlf`, `core.eol`, `.gitattributes`, smudge filters),
    /// falling back to raw object bytes if filter evaluation is unavailable.
    pub fn head_file_working_bytes(&self, abs_path: &Path) -> Option<Vec<u8>> {
        if !self.is_valid_worktree() {
            return None;
        }
        let rel = self.to_rel_path(abs_path)?;
        read_working_head_blob(&self.workdir, &rel)
    }

    pub fn index_file_content(&self, abs_path: &Path) -> Option<String> {
        if !self.is_valid_worktree() {
            return None;
        }
        let rel = self.to_rel_path(abs_path)?;
        read_index_blob(&self.workdir, &rel)
    }

    /// Configures a local repository identity and disables GPG signing/autocrlf for deterministic tests.
    #[cfg(test)]
    pub(crate) fn set_local_test_identity(&self, name: &str, email: &str) -> VcsResult<()> {
        run_git_stdout(&self.workdir, ["config", "--local", "user.name", name])?;
        run_git_stdout(&self.workdir, ["config", "--local", "user.email", email])?;
        run_git_stdout(
            &self.workdir,
            ["config", "--local", "commit.gpgsign", "false"],
        )?;
        run_git_stdout(
            &self.workdir,
            ["config", "--local", "core.autocrlf", "false"],
        )?;
        Ok(())
    }

    fn has_git_state_file(&self, name: &str) -> bool {
        if let Some(git_dir) = resolve_git_dir(&self.workdir) {
            return git_dir.join(name).is_file();
        }
        self.workdir.join(".git").exists()
            && git_path(&self.workdir, name).is_ok_and(|p| p.is_file())
    }

    /// Returns `true` when the repository is currently in a merge state (`MERGE_HEAD` present).
    pub fn is_merging(&self) -> bool {
        self.has_git_state_file("MERGE_HEAD")
    }

    /// Returns `true` when the repository is currently in a cherry-pick state (`CHERRY_PICK_HEAD` present).
    pub fn is_cherry_picking(&self) -> bool {
        self.has_git_state_file("CHERRY_PICK_HEAD")
    }

    /// Returns `true` when the repository is currently in a revert state (`REVERT_HEAD` present).
    pub fn is_reverting(&self) -> bool {
        self.has_git_state_file("REVERT_HEAD")
    }

    /// Returns `true` when `.git/index` still contains unresolved merge conflict entries.
    pub fn has_unresolved_conflicts(&self) -> bool {
        self.is_valid_worktree()
            && run_git_stdout(
                &self.workdir,
                ["-c", "core.quotepath=false", "ls-files", "-u", "-z"],
            )
            .is_ok_and(|out| !out.is_empty())
    }

    /// Returns `(short_oid, full_message)` for `commit_oid`, propagating any Git CLI error.
    pub fn head_commit_info_for_oid(&self, commit_oid: &str) -> VcsResult<(String, String)> {
        self.ensure_valid_worktree()?;
        if commit_oid.trim().is_empty() {
            return Err(VcsError::Message("empty commit OID for HEAD lookup".into()));
        }
        let out = run_git_text(
            &self.workdir,
            ["log", "-1", "--format=%H%x00%B", commit_oid],
        )?;
        let Some((oid, body)) = out.split_once('\0') else {
            return Err(VcsError::Message(
                "malformed git log output for HEAD".into(),
            ));
        };
        let short_oid: String = oid.trim().chars().take(7).collect();
        if short_oid.is_empty() {
            return Err(VcsError::Message(
                "empty OID in git log output for HEAD".into(),
            ));
        }
        let message = body.trim_end_matches(['\r', '\n']).to_string();
        Ok((short_oid, message))
    }

    /// Returns `Ok(None)` only for a confirmed unborn branch, `Ok(Some(..))` for a born `HEAD`,
    /// and `Err` when checking `HEAD` status or running `git log` fails transiently.
    pub fn head_commit_info_checked(&self) -> VcsResult<Option<(String, String)>> {
        let st = self.head_branch_status_checked()?;
        match st.head_oid {
            None => Ok(None),
            Some(oid) => self.head_commit_info_for_oid(&oid).map(Some),
        }
    }

    /// Returns `(short_oid, full_message)` for the current `HEAD` commit, or `None` on an unborn branch.
    pub fn head_commit_info(&self) -> Option<(String, String)> {
        self.head_commit_info_checked().ok().flatten()
    }

    /// Computes `current_branch`, `file_statuses`, and `changed_files` from a single porcelain pass.
    pub fn working_tree_snapshot(&self) -> WorkingTreeSnapshot {
        if !self.is_valid_worktree() {
            return WorkingTreeSnapshot::default();
        }
        let current_branch = self.current_branch();
        let entries = read_porcelain_entries(&self.workdir);
        let file_statuses = self.file_statuses_from_entries(&entries);
        let changed_files = self.changed_files_from_entries(entries);
        WorkingTreeSnapshot {
            current_branch,
            file_statuses,
            changed_files,
        }
    }

    pub fn changed_files(&self) -> Vec<ChangedFileEntry> {
        if !self.is_valid_worktree() {
            return Vec::new();
        }
        let entries = read_porcelain_entries(&self.workdir);
        self.changed_files_from_entries(entries)
    }

    fn changed_files_from_entries(&self, entries: Vec<PorcelainEntry>) -> Vec<ChangedFileEntry> {
        let diff_opts = DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::DoNotHighlight,
        };
        let active: Vec<PorcelainEntry> = entries
            .into_iter()
            .filter(|e| e.status != FileVcsStatus::Clean && e.status != FileVcsStatus::Ignored)
            .collect();

        let mut working_contents: Vec<BoundedFileContent> = Vec::with_capacity(active.len());
        let mut need_head_rels: Vec<String> = Vec::new();
        for entry in &active {
            let abs = self.workdir.join(&entry.rel_path);
            let work = read_working_file_bounded(&abs, MAX_CHANGED_FILE_DIFF_BYTES);
            if entry.status != FileVcsStatus::Untracked
                && !matches!(work, BoundedFileContent::SkippedLargeOrBinary)
            {
                let head_key = entry.orig_path.as_deref().unwrap_or(&entry.rel_path);
                need_head_rels.push(head_key.to_string());
            }
            working_contents.push(work);
        }

        let head_blobs =
            read_head_blobs_batched(&self.workdir, &need_head_rels, MAX_CHANGED_FILE_DIFF_BYTES);

        let mut out = Vec::with_capacity(active.len());
        for (entry, work) in active.into_iter().zip(working_contents) {
            let abs = self.workdir.join(&entry.rel_path);
            let head = if entry.status == FileVcsStatus::Untracked {
                BatchHeadBlob::Missing
            } else {
                let head_key = entry.orig_path.as_deref().unwrap_or(&entry.rel_path);
                head_blobs
                    .get(head_key)
                    .cloned()
                    .unwrap_or(BatchHeadBlob::Missing)
            };

            let (head_text, working_text, hunks) = match (head, work) {
                (BatchHeadBlob::SkippedLargeOrBinary, _)
                | (_, BoundedFileContent::SkippedLargeOrBinary) => {
                    (String::new(), String::new(), Vec::new())
                }
                (head_val, work_val) => {
                    let h_txt = match head_val {
                        BatchHeadBlob::Text(t) => t,
                        BatchHeadBlob::Missing | BatchHeadBlob::SkippedLargeOrBinary => {
                            String::new()
                        }
                    };
                    let w_txt = match work_val {
                        BoundedFileContent::Text(t) => t,
                        BoundedFileContent::Missing | BoundedFileContent::SkippedLargeOrBinary => {
                            String::new()
                        }
                    };
                    let doc_diff = compute_diff_with_options(&h_txt, &w_txt, diff_opts);
                    let hunks: Vec<DiffHunk> = doc_diff
                        .hunks
                        .into_iter()
                        .filter(|h| h.kind != HunkKind::Unchanged)
                        .collect();
                    (h_txt, w_txt, hunks)
                }
            };

            out.push(ChangedFileEntry {
                rel_path: entry.rel_path,
                abs_path: crag_core::canonicalize_loose(&abs),
                status: entry.status,
                is_staged: entry.is_staged,
                has_unstaged: entry.has_unstaged,
                head_text,
                working_text,
                hunks,
            });
        }
        out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
        out
    }

    pub fn repo_rel_path(&self, abs_path: &Path) -> Option<String> {
        self.to_rel_path(abs_path)
    }

    pub fn path_history(
        &self,
        query: &crate::git_graph::PathHistoryQuery,
    ) -> VcsResult<crate::git_graph::PathHistoryPage> {
        crate::git_graph::query_path_history(&self.workdir, query)
    }

    pub(super) fn to_rel_path(&self, abs_path: &Path) -> Option<String> {
        let canon = crag_core::canonicalize_loose(abs_path);
        canon
            .strip_prefix(&self.workdir)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
    }
}

fn resolve_common_git_dir(git_dir: &Path) -> PathBuf {
    let commondir = git_dir.join("commondir");
    if commondir.is_file() {
        if let Ok(raw) = fs::read_to_string(&commondir) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                let path = PathBuf::from(trimmed);
                let resolved = if path.is_absolute() {
                    path
                } else {
                    git_dir.join(path)
                };
                if resolved.is_dir() {
                    return resolved;
                }
            }
        }
    }
    git_dir.to_path_buf()
}

fn git_ref_exists(git_dir: &Path, common_dir: &Path, ref_name: &str) -> Option<bool> {
    if git_dir.join("reftable").is_dir() || common_dir.join("reftable").is_dir() {
        return None;
    }
    if git_dir.join(ref_name).is_file() || common_dir.join(ref_name).is_file() {
        return Some(true);
    }
    let packed_refs = common_dir.join("packed-refs");
    if packed_refs.is_file() {
        let text = fs::read_to_string(&packed_refs).ok()?;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('^') {
                continue;
            }
            if let Some((oid, name)) = trimmed.split_once(' ') {
                if !oid.is_empty() && name.trim() == ref_name {
                    return Some(true);
                }
            }
        }
    }
    Some(false)
}

fn resolve_branch_from_git_dir(workdir: &Path) -> Option<String> {
    let git_dir = resolve_git_dir(workdir)?;
    let raw = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = raw.trim();
    if let Some(ref_raw) = head.strip_prefix("ref:") {
        let ref_name = ref_raw.trim();
        if ref_name.is_empty() {
            return None;
        }
        let common_dir = resolve_common_git_dir(&git_dir);
        let born = git_ref_exists(&git_dir, &common_dir, ref_name)?;
        let short = ref_name.strip_prefix("refs/heads/").unwrap_or(ref_name);
        return Some(if born {
            short.to_string()
        } else {
            format!("{short} (unborn)")
        });
    }
    if head.len() >= 7 && head.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(format!("HEAD@{}", &head[..7]));
    }
    None
}

#[cfg(test)]
mod tests;
