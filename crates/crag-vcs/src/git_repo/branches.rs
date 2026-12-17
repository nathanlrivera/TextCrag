//! Branch, tag, checkout, merge, and 3-way conflict resolution operations for [`GitWorkspace`].

use super::plumbing::validate_repo_rel_path;
use super::{BranchInfo, GitWorkspace};
use crate::error::{VcsError, VcsResult};
use crate::git_cli::{
    extract_cli_error, run_git_raw, run_git_stdout, run_git_stdout_with_env, run_git_text,
};
use crate::merge3::ThreeWayDocument;
use std::ffi::OsStr;
use std::fs;

impl GitWorkspace {
    pub fn list_branches(&self) -> VcsResult<Vec<BranchInfo>> {
        self.ensure_valid_worktree()?;
        let raw = run_git_stdout_with_env(
            &self.workdir,
            [
                "for-each-ref",
                "--format=%(refname)%09%(refname:short)%09%(HEAD)%09%(upstream:short)%09%(symref)%09%(upstream:track)",
                "refs/heads",
                "refs/remotes",
            ],
            &[("LC_MESSAGES", OsStr::new("C"))],
        )?;
        let out = String::from_utf8_lossy(&raw);

        let mut list = Vec::new();
        for line in out.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 4 {
                continue;
            }
            let full_ref = parts[0];
            let name = parts[1];
            let head_marker = parts[2].trim();
            let upstream = parts[3].trim();
            let symref = parts.get(4).copied().unwrap_or("").trim();
            let track = parts.get(5).copied().unwrap_or("").trim();

            if !symref.is_empty() {
                continue;
            }

            let is_remote = full_ref.starts_with("refs/remotes/");
            let is_head = !is_remote && head_marker == "*";
            let (upstream_name, ahead, behind) = if !is_remote && !upstream.is_empty() {
                let (a, b) = parse_upstream_track(track);
                (Some(upstream.to_string()), a, b)
            } else {
                (None, 0, 0)
            };

            list.push(BranchInfo {
                name: name.to_string(),
                is_remote,
                is_head,
                upstream: upstream_name,
                ahead,
                behind,
            });
        }

        list.sort_by(|a, b| {
            b.is_head
                .cmp(&a.is_head)
                .then_with(|| a.is_remote.cmp(&b.is_remote))
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(list)
    }

    /// Returns `(ahead, behind)` commit counts of `HEAD` relative to `@{upstream}`,
    /// or `(0, 0)` when the worktree is invalid, detached, unborn, or has no upstream.
    pub fn head_ahead_behind(&self) -> (usize, usize) {
        self.head_branch_status().ahead_behind
    }

    pub fn create_branch(
        &self,
        name: &str,
        from_oid: Option<&str>,
        checkout: bool,
    ) -> VcsResult<()> {
        self.ensure_valid_worktree()?;
        if let Some(hex) = from_oid {
            let spec = format!("{hex}^{{commit}}");
            let full = run_git_text(&self.workdir, ["rev-parse", "--verify", &spec])?;
            run_git_stdout(&self.workdir, ["branch", "--", name, full.trim()])?;
        } else {
            run_git_stdout(&self.workdir, ["branch", "--", name])?;
        }
        if checkout {
            self.checkout_branch(name)?;
        }
        Ok(())
    }

    pub fn checkout_branch(&self, name: &str) -> VcsResult<()> {
        self.ensure_valid_worktree()?;
        let local_ref = format!("refs/heads/{name}");
        let is_local = run_git_raw(
            &self.workdir,
            ["show-ref", "--verify", "--quiet", &local_ref],
            None,
        )
        .is_ok_and(|o| o.status.success());
        if is_local {
            run_git_stdout(&self.workdir, ["switch", "--", name])?;
        } else {
            let spec = format!("{name}^{{commit}}");
            let commit_oid = run_git_text(&self.workdir, ["rev-parse", "--verify", &spec])?;
            run_git_stdout(&self.workdir, ["checkout", "--detach", commit_oid.trim()])?;
        }
        Ok(())
    }

    pub fn checkout_revision(&self, oid_hex: &str) -> VcsResult<()> {
        self.ensure_valid_worktree()?;
        let spec = format!("{oid_hex}^{{commit}}");
        let commit_oid = run_git_text(&self.workdir, ["rev-parse", "--verify", &spec])?;
        run_git_stdout(&self.workdir, ["checkout", "--detach", commit_oid.trim()])?;
        Ok(())
    }

    pub fn delete_branch(&self, name: &str) -> VcsResult<()> {
        self.ensure_valid_worktree()?;
        let local_ref = format!("refs/heads/{name}");
        run_git_stdout(
            &self.workdir,
            ["show-ref", "--verify", "--quiet", &local_ref],
        )?;
        run_git_stdout(&self.workdir, ["branch", "-D", "--", name])?;
        Ok(())
    }

    pub fn rename_branch(&self, old_name: &str, new_name: &str) -> VcsResult<()> {
        self.ensure_valid_worktree()?;
        let local_ref = format!("refs/heads/{old_name}");
        run_git_stdout(
            &self.workdir,
            ["show-ref", "--verify", "--quiet", &local_ref],
        )?;
        run_git_stdout(&self.workdir, ["branch", "-m", "--", old_name, new_name])?;
        Ok(())
    }

    pub fn create_tag(&self, tag_name: &str, oid_hex: &str) -> VcsResult<()> {
        self.ensure_valid_worktree()?;
        let spec = format!("{oid_hex}^{{object}}");
        let oid = run_git_text(&self.workdir, ["rev-parse", "--verify", &spec])?;
        run_git_stdout(&self.workdir, ["tag", "--", tag_name, oid.trim()])?;
        Ok(())
    }

    /// Merges `branch_name` into HEAD. Returns `Ok(vec_of_conflicted_rel_paths)` (empty if clean).
    pub fn merge_branch(&self, branch_name: &str) -> VcsResult<Vec<String>> {
        self.ensure_valid_worktree()?;
        let local_spec = format!("refs/heads/{branch_name}^{{commit}}");
        let target = if run_git_raw(
            &self.workdir,
            ["rev-parse", "--verify", "-q", &local_spec],
            None,
        )
        .is_ok_and(|o| o.status.success())
        {
            format!("refs/heads/{branch_name}")
        } else {
            let fallback_spec = format!("{branch_name}^{{commit}}");
            run_git_text(&self.workdir, ["rev-parse", "--verify", &fallback_spec])?;
            branch_name.to_string()
        };

        let output = run_git_raw(&self.workdir, ["merge", "--no-edit", &target], None)?;
        if output.status.success() {
            return Ok(Vec::new());
        }

        if let Ok(unmerged_bytes) = run_git_stdout(
            &self.workdir,
            ["-c", "core.quotepath=false", "ls-files", "-u", "-z"],
        ) {
            let mut conflicts = Vec::new();
            for rec in unmerged_bytes.split(|&b| b == 0) {
                if rec.is_empty() {
                    continue;
                }
                let rec_str = String::from_utf8_lossy(rec);
                if let Some((_, path)) = rec_str.split_once('\t') {
                    let rel = path.replace('\\', "/");
                    if !conflicts.contains(&rel) {
                        conflicts.push(rel);
                    }
                }
            }
            if !conflicts.is_empty() {
                return Ok(conflicts);
            }
        }

        Err(VcsError::Git(extract_cli_error(&output)))
    }

    /// Loads a 3-way conflict document directly from Git index stages (`ancestor`, `ours`, `theirs`),
    /// falling back to conflict markers in the working file if present.
    pub fn load_three_way_conflict(&self, rel_path: &str) -> VcsResult<ThreeWayDocument> {
        let rel_norm = validate_repo_rel_path(rel_path)?;
        let is_unmerged = run_git_stdout(
            &self.workdir,
            [
                "--literal-pathspecs",
                "-c",
                "core.quotepath=false",
                "ls-files",
                "-u",
                "-z",
                "--",
                &rel_norm,
            ],
        )
        .is_ok_and(|b| !b.is_empty());

        if is_unmerged {
            let read_stage = |stage: u8| -> Option<Vec<u8>> {
                let spec = format!(":{stage}:{rel_norm}");
                let out = run_git_raw(&self.workdir, ["cat-file", "blob", &spec], None).ok()?;
                out.status.success().then_some(out.stdout)
            };
            let base = read_stage(1);
            let ours = read_stage(2);
            let theirs = read_stage(3);
            return Ok(ThreeWayDocument::from_three_stage_bytes(
                base.as_deref(),
                ours.as_deref(),
                theirs.as_deref(),
            ));
        }

        let abs = self.workdir.join(&rel_norm);
        let raw_bytes = fs::read(&abs)?;
        Ok(ThreeWayDocument::from_conflict_marker_bytes(&raw_bytes))
    }

    /// Writes resolved merge text atomically to disk and marks the file resolved in the Git index.
    pub fn mark_conflict_resolved(&self, rel_path: &str, resolved_text: &str) -> VcsResult<()> {
        self.mark_conflict_resolved_bytes(rel_path, resolved_text.as_bytes())
    }

    /// Writes raw encoded resolved merge bytes atomically to disk and marks the file resolved in the Git index.
    pub fn mark_conflict_resolved_bytes(&self, rel_path: &str, bytes: &[u8]) -> VcsResult<()> {
        self.mark_conflict_resolved_bytes_checked(rel_path, bytes, None)
    }

    /// Writes raw encoded resolved merge bytes atomically to disk after validating `expected`
    /// disk state, then marks the file resolved in the Git index using a literal pathspec.
    pub fn mark_conflict_resolved_bytes_checked(
        &self,
        rel_path: &str,
        bytes: &[u8],
        expected: Option<&crag_core::ExpectedDiskState>,
    ) -> VcsResult<()> {
        let rel_norm = validate_repo_rel_path(rel_path)?;
        let abs = self.workdir.join(&rel_norm);
        crag_core::atomic_write_checked_state(&abs, expected, bytes).map_err(|err| match err {
            crag_core::CheckedWriteError::ExternalChange { current: None } => VcsError::Message(
                format!("Destination file was deleted externally: {}", abs.display()),
            ),
            crag_core::CheckedWriteError::ExternalChange { current: Some(_) } => {
                VcsError::Message(format!(
                    "Destination file changed on disk externally: {}",
                    abs.display()
                ))
            }
            crag_core::CheckedWriteError::BaselineUnavailable { reason } => {
                VcsError::Message(format!(
                    "Destination baseline unavailable for {}: {reason}",
                    abs.display()
                ))
            }
            crag_core::CheckedWriteError::Io(e) => VcsError::Io(e),
        })?;
        run_git_stdout(
            &self.workdir,
            ["--literal-pathspecs", "add", "--", &rel_norm],
        )?;
        Ok(())
    }
}

fn parse_upstream_track(track: &str) -> (usize, usize) {
    let inner = track
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(track.trim());
    let mut ahead = 0usize;
    let mut behind = 0usize;
    for part in inner.split(',') {
        let p = part.trim();
        if let Some(n) = p.strip_prefix("ahead ") {
            ahead = n.trim().parse::<usize>().unwrap_or(0);
        } else if let Some(n) = p.strip_prefix("behind ") {
            behind = n.trim().parse::<usize>().unwrap_or(0);
        }
    }
    (ahead, behind)
}
