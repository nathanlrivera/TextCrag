//! History operations (cherry-pick, revert, reset), stashes, blame projection,
//! outgoing commits preview, and Git CLI network transport for [`GitWorkspace`].

use super::plumbing::{decode_blob_text, read_head_blob, verify_non_merge_commit};
use super::{BlameLine, GitResetMode, GitWorkspace, StashEntry};
use crate::diff_engine::{
    compute_diff_with_options, normalize_lf, DiffHighlightMode, DiffIgnoreMode, DiffOptions,
    HunkKind,
};
use crate::error::{VcsError, VcsResult};
use crate::git_cli::{run_git_raw, run_git_stdout, run_git_text};
use crate::git_graph::{parse_log_records, CommitGraphRow};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use time::OffsetDateTime;

impl GitWorkspace {
    pub fn cherry_pick_commit(&self, oid_hex: &str) -> VcsResult<()> {
        let full_oid = verify_non_merge_commit(&self.workdir, oid_hex, "cherry-pick")?;
        run_git_stdout(&self.workdir, ["cherry-pick", "--no-commit", &full_oid])?;
        Ok(())
    }

    pub fn revert_commit(&self, oid_hex: &str) -> VcsResult<()> {
        let full_oid = verify_non_merge_commit(&self.workdir, oid_hex, "revert")?;
        run_git_stdout(&self.workdir, ["revert", "--no-commit", &full_oid])?;
        Ok(())
    }

    pub fn reset_to_commit(&self, oid_hex: &str, mode: GitResetMode) -> VcsResult<()> {
        let spec = format!("{oid_hex}^{{commit}}");
        let full_oid = run_git_text(&self.workdir, ["rev-parse", "--verify", &spec])?;
        let flag = match mode {
            GitResetMode::Soft => "--soft",
            GitResetMode::Mixed => "--mixed",
            GitResetMode::Hard => "--hard",
        };
        run_git_stdout(&self.workdir, ["reset", flag, full_oid.trim()])?;
        Ok(())
    }

    pub fn stash_list(&self) -> VcsResult<Vec<StashEntry>> {
        let out = run_git_text(
            &self.workdir,
            ["stash", "list", "--format=%gd%x00%H%x00%gs"],
        )?;
        let mut list = Vec::new();
        for line in out.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let mut parts = line.splitn(3, '\0');
            let (Some(selector), Some(oid), Some(message)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let idx = selector
                .strip_prefix("stash@{")
                .and_then(|s| s.strip_suffix('}'))
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(list.len());
            list.push(StashEntry {
                index: idx,
                message: message.to_string(),
                oid: oid.trim().to_string(),
            });
        }
        Ok(list)
    }

    pub fn stash_save(&self, message: &str) -> VcsResult<String> {
        let tracked_changes = run_git_stdout(
            &self.workdir,
            ["status", "--porcelain=v1", "-z", "--untracked-files=no"],
        )?;
        if tracked_changes.is_empty() {
            return Err(VcsError::from("No local changes to save"));
        }
        run_git_stdout(&self.workdir, ["stash", "push", "-m", message])?;
        let oid = run_git_text(&self.workdir, ["rev-parse", "--verify", "refs/stash"])?;
        Ok(oid.trim().to_string())
    }

    pub fn stash_pop(&self, index: usize) -> VcsResult<()> {
        let selector = format!("stash@{{{index}}}");
        run_git_stdout(&self.workdir, ["stash", "pop", &selector])?;
        Ok(())
    }

    pub fn stash_drop(&self, index: usize) -> VcsResult<()> {
        let selector = format!("stash@{{{index}}}");
        run_git_stdout(&self.workdir, ["stash", "drop", &selector])?;
        Ok(())
    }

    fn resolve_stash_selector_by_oid(&self, expected_oid: &str) -> VcsResult<String> {
        let target_oid = expected_oid.trim();
        if target_oid.is_empty() {
            return Err(VcsError::from("Missing stash commit OID"));
        }
        let entries = self.stash_list()?;
        let matches: Vec<&StashEntry> = entries
            .iter()
            .filter(|e| e.oid.eq_ignore_ascii_case(target_oid))
            .collect();
        match matches.as_slice() {
            [] => {
                let short: String = target_oid.chars().take(7).collect();
                Err(VcsError::from(format!(
                    "Stash {short} no longer exists; nothing was modified"
                )))
            }
            [entry] => {
                let selector = format!("stash@{{{}}}", entry.index);
                let resolved = run_git_text(&self.workdir, ["rev-parse", "--verify", &selector])?;
                if !resolved.trim().eq_ignore_ascii_case(target_oid) {
                    return Err(VcsError::from(
                        "Stash list changed concurrently; aborting so the wrong stash is not affected",
                    ));
                }
                Ok(selector)
            }
            _ => Err(VcsError::from(
                "Multiple stash entries share the same commit OID; aborting",
            )),
        }
    }

    /// Pops the stash entry matching `expected_oid`, refusing to act if it no longer exists
    /// or shifted concurrently so a different stash is never popped by stale index.
    pub fn stash_pop_by_oid(&self, expected_oid: &str) -> VcsResult<()> {
        let selector = self.resolve_stash_selector_by_oid(expected_oid)?;
        run_git_stdout(&self.workdir, ["stash", "pop", &selector])?;
        Ok(())
    }

    /// Drops the stash entry matching `expected_oid`, refusing to act if it no longer exists
    /// or shifted concurrently so a different stash is never deleted by stale index.
    pub fn stash_drop_by_oid(&self, expected_oid: &str) -> VcsResult<()> {
        let selector = self.resolve_stash_selector_by_oid(expected_oid)?;
        run_git_stdout(&self.workdir, ["stash", "drop", &selector])?;
        Ok(())
    }

    pub fn blame_file(&self, abs_path: &Path) -> VcsResult<Vec<BlameLine>> {
        if let Ok(bytes) = fs::read(abs_path) {
            let working_text = decode_blob_text(&bytes);
            return self.blame_file_with_text(abs_path, &working_text);
        }
        let rel = self
            .to_rel_path(abs_path)
            .ok_or_else(|| VcsError::from("Path is outside repository"))?;
        blame_head_lines(&self.workdir, &rel)
    }

    /// Blames `abs_path` and projects committed `HEAD` blame onto `working_text` so
    /// inserted or edited working-tree lines show `"Not Committed Yet"` and shifted
    /// unchanged lines keep their true committed authors.
    pub fn blame_file_with_text(
        &self,
        abs_path: &Path,
        working_text: &str,
    ) -> VcsResult<Vec<BlameLine>> {
        let rel = self
            .to_rel_path(abs_path)
            .ok_or_else(|| VcsError::from("Path is outside repository"))?;
        let head_blame = blame_head_lines(&self.workdir, &rel)?;
        let head_text = read_head_blob(&self.workdir, &rel).unwrap_or_default();
        Ok(project_blame_to_working(
            &head_text,
            &head_blame,
            working_text,
        ))
    }

    /// Outgoing commits ahead of upstream tracking branch (for the `Ctrl+Shift+K` Push Preview dialog).
    pub fn outgoing_commits(&self) -> VcsResult<Vec<CommitGraphRow>> {
        run_git_text(&self.workdir, ["rev-parse", "--verify", "HEAD"])?;
        let branch_name = run_git_text(&self.workdir, ["symbolic-ref", "--short", "-q", "HEAD"])
            .map_err(|_| VcsError::from("Detached HEAD has no local branch"))?;
        if branch_name.trim().is_empty() {
            return Err(VcsError::from("Detached HEAD has no local branch"));
        }

        let upstream_oid = run_git_text(&self.workdir, ["rev-parse", "--verify", "-q", "@{u}"])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let range = upstream_oid.map_or_else(|| "HEAD".to_string(), |u| format!("{u}..HEAD"));
        let raw_log = run_git_text(
            &self.workdir,
            [
                "log",
                "-n",
                "100",
                "--format=%x1e%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%B",
                &range,
            ],
        )?;

        let out = parse_log_records(&raw_log)
            .into_iter()
            .map(|c| CommitGraphRow {
                short_oid: c.oid.chars().take(7).collect(),
                oid: c.oid,
                summary: c.summary,
                message: c.message,
                author: c.author,
                email: c.email,
                timestamp: c.timestamp,
                parents: c.parents,
                lane: 0,
                color_idx: 0,
                max_lanes: 1,
                edges: Vec::new(),
                refs: Vec::new(),
            })
            .collect();
        Ok(out)
    }

    pub fn fetch(&self) -> VcsResult<String> {
        run_git_network(&self.workdir, &["fetch", "--all", "--prune"])
    }

    pub fn pull(&self, rebase: bool) -> VcsResult<String> {
        if rebase {
            run_git_network(&self.workdir, &["pull", "--rebase"])
        } else {
            run_git_network(&self.workdir, &["pull"])
        }
    }

    pub fn push(&self) -> VcsResult<String> {
        run_git_network(&self.workdir, &["push"])
    }
}

#[derive(Default, Clone)]
struct BlameCommitMeta {
    author: String,
    date_str: String,
    summary: String,
}

pub(super) fn format_blame_date_utc(secs: i64) -> String {
    OffsetDateTime::from_unix_timestamp(secs).map_or_else(
        |_| String::new(),
        |dt| {
            let year = dt.year();
            let month = u8::from(dt.month());
            let day = dt.day();
            if year < 0 {
                let abs_year = year.unsigned_abs();
                format!("-{abs_year:04}-{month:02}-{day:02}")
            } else {
                format!("{year:04}-{month:02}-{day:02}")
            }
        },
    )
}

fn blame_head_lines(workdir: &Path, rel: &str) -> VcsResult<Vec<BlameLine>> {
    let rel_norm = rel.replace('\\', "/");
    let raw = run_git_text(
        workdir,
        [
            "-c",
            "core.quotepath=false",
            "blame",
            "--porcelain",
            "HEAD",
            "--",
            &rel_norm,
        ],
    )?;

    let mut lines = Vec::new();
    let mut meta_cache: HashMap<String, BlameCommitMeta> = HashMap::new();
    let mut cur_oid: Option<String> = None;
    let mut cur_line_1based: usize = 0;

    for raw_line in raw.lines() {
        if raw_line.starts_with('\t') {
            if let Some(oid) = cur_oid.take() {
                let meta = meta_cache.get(&oid).cloned().unwrap_or_default();
                let short_oid: String = oid.chars().take(7).collect();
                lines.push(BlameLine {
                    line_1based: cur_line_1based,
                    short_oid,
                    oid,
                    author: meta.author,
                    date_str: meta.date_str,
                    summary: meta.summary,
                });
            }
            continue;
        }

        if cur_oid.is_none() {
            let mut parts = raw_line.split_whitespace();
            if let (Some(oid), Some(_orig), Some(final_ln)) =
                (parts.next(), parts.next(), parts.next())
            {
                if oid.len() >= 40 && oid.chars().all(|c| c.is_ascii_hexdigit()) {
                    if let Ok(ln) = final_ln.parse::<usize>() {
                        cur_oid = Some(oid.to_string());
                        cur_line_1based = ln;
                        meta_cache.entry(oid.to_string()).or_default();
                        continue;
                    }
                }
            }
        }

        if let Some(ref oid) = cur_oid {
            if let Some(meta) = meta_cache.get_mut(oid) {
                if let Some(author) = raw_line.strip_prefix("author ") {
                    meta.author = author.to_string();
                } else if let Some(ts_str) = raw_line.strip_prefix("author-time ") {
                    if let Ok(secs) = ts_str.trim().parse::<i64>() {
                        meta.date_str = format_blame_date_utc(secs);
                    }
                } else if let Some(summary) = raw_line.strip_prefix("summary ") {
                    meta.summary = summary.to_string();
                }
            }
        }
    }

    lines.sort_by_key(|l| l.line_1based);
    Ok(lines)
}

fn uncommitted_blame_line(line_1based: usize) -> BlameLine {
    BlameLine {
        line_1based,
        short_oid: String::new(),
        oid: String::new(),
        author: "Not Committed Yet".to_string(),
        date_str: String::new(),
        summary: String::new(),
    }
}

fn project_blame_to_working(
    head_text: &str,
    head_blame: &[BlameLine],
    working_text: &str,
) -> Vec<BlameLine> {
    let working_lf = normalize_lf(working_text);
    if working_lf.is_empty() {
        return Vec::new();
    }
    let diff = compute_diff_with_options(
        head_text,
        &working_lf,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::DoNotHighlight,
        },
    );
    let mut out = Vec::new();
    for h in &diff.hunks {
        match h.kind {
            HunkKind::Unchanged => {
                let count = h.right_end.saturating_sub(h.right_start);
                for offset in 0..count {
                    let line_1based = h.right_start + offset + 1;
                    if let Some(bl) = head_blame.get(h.left_start + offset) {
                        out.push(BlameLine {
                            line_1based,
                            ..bl.clone()
                        });
                    } else {
                        out.push(uncommitted_blame_line(line_1based));
                    }
                }
            }
            HunkKind::Added | HunkKind::Modified => {
                for r in h.right_start..h.right_end {
                    out.push(uncommitted_blame_line(r + 1));
                }
            }
            HunkKind::Removed => {}
        }
    }
    out
}

pub(super) fn run_git_network(workdir: &Path, args: &[&str]) -> VcsResult<String> {
    let output = run_git_raw(workdir, args, None)?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if output.status.success() {
        Ok(if stdout.trim().is_empty() {
            stderr
        } else {
            stdout
        })
    } else {
        Err(VcsError::Message(if stderr.trim().is_empty() {
            stdout
        } else {
            stderr
        }))
    }
}
