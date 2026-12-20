//! Interactive Git Commit Graph lane layout engine (`Alt+4` Git Panel).

mod path_history;

pub(crate) use path_history::query_path_history;
pub use path_history::{
    HistoryBranchScope, HistoryTargetKind, PathHistoryEntry, PathHistoryPage, PathHistoryQuery,
};

use crate::error::{GitCliError, VcsError, VcsResult};
use crate::git_cli::{apply_no_window, repo_pin_args, run_git_text};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    Head,
    LocalBranch,
    RemoteBranch,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefBadge {
    pub name: String,
    pub kind: RefKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphEdge {
    pub from_lane: usize,
    pub to_lane: usize,
    pub color_idx: usize,
    pub is_merge: bool,
}

#[derive(Debug, Clone)]
pub struct CommitGraphRow {
    pub oid: String,
    pub short_oid: String,
    pub summary: String,
    pub message: String,
    pub author: String,
    pub email: String,
    pub timestamp: i64,
    pub parents: Vec<String>,
    pub lane: usize,
    pub color_idx: usize,
    pub max_lanes: usize,
    pub edges: Vec<GraphEdge>,
    pub refs: Vec<RefBadge>,
}

#[derive(Debug, Clone, Default)]
pub struct LogFilter {
    pub text: String,
    pub branch: Option<String>,
    pub author: String,
    pub path: String,
}

pub(crate) struct ParsedCommit {
    pub oid: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub timestamp: i64,
    pub summary: String,
    pub message: String,
    pub changed_paths: Vec<String>,
}

/// Walks repository history and computes multi-branch colored lanes & edges for the `Alt+4` Commit Graph.
pub(crate) fn build_commit_graph(
    workdir: &Path,
    filter: &LogFilter,
    limit: usize,
) -> VcsResult<Vec<CommitGraphRow>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    run_git_text(workdir, ["rev-parse", "--git-dir"])?;
    let (ref_map, has_head, has_refs) = collect_ref_badges(workdir);

    let text_q = filter.text.trim().to_ascii_lowercase();
    let author_q = filter.author.trim().to_ascii_lowercase();
    let path_q = filter.path.trim().replace('\\', "/");
    let has_post_filter = !text_q.is_empty() || !author_q.is_empty() || !path_q.is_empty();

    let mut args: Vec<String> = vec![
        "-c".to_string(),
        "core.quotepath=false".to_string(),
        "log".to_string(),
        "--date-order".to_string(),
    ];

    if !has_post_filter {
        args.push("-n".to_string());
        args.push(limit.to_string());
    }

    if path_q.is_empty() {
        args.push("--format=%x1e%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%B".to_string());
    } else {
        args.push("-m".to_string());
        args.push("--name-only".to_string());
        args.push("-z".to_string());
        args.push("--format=%x1e%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%B%x1f".to_string());
    }

    if let Some(ref b) = filter
        .branch
        .as_deref()
        .filter(|s| !s.is_empty() && *s != "All")
    {
        let target_spec = format!("{b}^{{commit}}");
        let target_oid = run_git_text(workdir, ["rev-parse", "--verify", &target_spec])?;
        args.push(target_oid.trim().to_string());
    } else {
        if !has_head && !has_refs {
            return Ok(Vec::new());
        }
        args.push("--branches".to_string());
        args.push("--remotes".to_string());
        args.push("--tags".to_string());
        if has_head {
            args.push("HEAD".to_string());
        }
    }

    let mut cmd = Command::new("git");
    cmd.current_dir(workdir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_MESSAGES", "C")
        .args(repo_pin_args(workdir))
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| VcsError::Message(format!("Failed invoking git log: {e}")))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| VcsError::from("Failed capturing git log stdout"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| VcsError::from("Failed capturing git log stderr"))?;

    let max_scan_commits = limit.saturating_mul(200).max(50_000);
    let mut state = GraphLaneState::new(&ref_map, &text_q, &author_q, &path_q);
    let mut stopped_early = false;
    let mut scanned_commits = 0usize;
    let mut pending_commit: Option<ParsedCommit> = None;

    let stderr_bytes: Vec<u8> = std::thread::scope(|s| -> VcsResult<Vec<u8>> {
        let stderr_handle = s.spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr.read_to_end(&mut buf);
            buf
        });

        let mut reader = BufReader::new(stdout);
        let mut rec_buf = Vec::with_capacity(1024);
        let read_res: std::io::Result<()> = (|| {
            loop {
                rec_buf.clear();
                let n = reader.read_until(0x1e, &mut rec_buf)?;
                if n == 0 {
                    break;
                }
                if rec_buf.last() == Some(&0x1e) {
                    rec_buf.pop();
                }
                let raw_rec = String::from_utf8_lossy(&rec_buf);
                let Some(commit) = parse_one_log_record(&raw_rec) else {
                    continue;
                };
                if let Some(ref mut pending) = pending_commit {
                    if pending.oid == commit.oid {
                        pending.changed_paths.extend(commit.changed_paths);
                        continue;
                    }
                    let finished = std::mem::replace(pending, commit);
                    scanned_commits += 1;
                    state.push_commit(finished);
                } else {
                    pending_commit = Some(commit);
                }
                if state.rows.len() >= limit
                    || (has_post_filter && scanned_commits >= max_scan_commits)
                {
                    stopped_early = true;
                    break;
                }
            }
            Ok(())
        })();

        if read_res.is_ok() && !stopped_early {
            if let Some(finished) = pending_commit.take() {
                if state.rows.len() < limit {
                    state.push_commit(finished);
                }
            }
        }

        drop(reader);
        if stopped_early || read_res.is_err() {
            let _ = child.kill();
        }
        let status = child
            .wait()
            .map_err(|e| VcsError::Message(format!("Failed waiting for git log: {e}")))?;
        let stderr_buf = stderr_handle.join().unwrap_or_default();
        read_res.map_err(|e| VcsError::Message(format!("Failed reading git log: {e}")))?;

        if !stopped_early && !status.success() && state.rows.is_empty() {
            let stderr_str = String::from_utf8_lossy(&stderr_buf);
            let lower = stderr_str.to_ascii_lowercase();
            if lower.contains("does not have any commits yet")
                || lower.contains("bad default revision")
                || lower.contains("revision walk setup failed")
                || lower.contains("could not read ")
                || lower.contains("bad object")
            {
                return Ok(Vec::new());
            }
            let detail = stderr_str.trim();
            return Err(VcsError::Git(GitCliError(if detail.is_empty() {
                format!("git log exited with status {status}")
            } else {
                detail.to_string()
            })));
        }
        Ok(stderr_buf)
    })?;
    let _ = stderr_bytes;

    Ok(state.rows)
}

pub(super) struct GraphLaneState<'a> {
    active_lanes: Vec<Option<String>>,
    lane_colors: Vec<usize>,
    next_color: usize,
    ref_map: &'a HashMap<String, Vec<RefBadge>>,
    text_q: &'a str,
    author_q: &'a str,
    path_q: &'a str,
    pub(super) rows: Vec<CommitGraphRow>,
}

impl<'a> GraphLaneState<'a> {
    pub(super) fn new(
        ref_map: &'a HashMap<String, Vec<RefBadge>>,
        text_q: &'a str,
        author_q: &'a str,
        path_q: &'a str,
    ) -> Self {
        Self {
            active_lanes: Vec::new(),
            lane_colors: Vec::new(),
            next_color: 0,
            ref_map,
            text_q,
            author_q,
            path_q,
            rows: Vec::new(),
        }
    }

    pub(super) fn push_commit(&mut self, commit: ParsedCommit) {
        let short_oid: String = commit.oid.chars().take(7).collect();

        let matches_filter = (self.text_q.is_empty()
            || commit.summary.to_ascii_lowercase().contains(self.text_q)
            || commit.message.to_ascii_lowercase().contains(self.text_q)
            || commit.oid.starts_with(self.text_q))
            && (self.author_q.is_empty()
                || commit.author.to_ascii_lowercase().contains(self.author_q))
            && (self.path_q.is_empty()
                || commit.changed_paths.iter().any(|p| p.contains(self.path_q)));

        if !matches_filter {
            // Advance any active lanes waiting on this skipped commit so filtered graphs
            // maintain continuous ancestor links and never leak dangling lanes.
            for slot_idx in 0..self.active_lanes.len() {
                if self.active_lanes[slot_idx].as_deref() == Some(commit.oid.as_str()) {
                    let replacement = commit
                        .parents
                        .iter()
                        .find(|p| {
                            !self
                                .active_lanes
                                .iter()
                                .any(|s| s.as_deref() == Some(p.as_str()))
                        })
                        .cloned();
                    self.active_lanes[slot_idx] = replacement;
                }
            }
            while self.active_lanes.last() == Some(&None) {
                self.active_lanes.pop();
                self.lane_colors.pop();
            }
            return;
        }

        // Determine which lane this commit occupies.
        let lane = if let Some(pos) = self
            .active_lanes
            .iter()
            .position(|slot| slot.as_deref() == Some(commit.oid.as_str()))
        {
            pos
        } else if let Some(empty) = self.active_lanes.iter().position(Option::is_none) {
            self.active_lanes[empty] = Some(commit.oid.clone());
            self.lane_colors[empty] = self.next_color;
            self.next_color = (self.next_color + 1) % 8;
            empty
        } else {
            self.active_lanes.push(Some(commit.oid.clone()));
            self.lane_colors.push(self.next_color);
            self.next_color = (self.next_color + 1) % 8;
            self.active_lanes.len() - 1
        };

        let color_idx = self.lane_colors[lane];
        let mut edges = Vec::new();

        // Preserve pass-through edges for other active lanes.
        for (l_idx, slot) in self.active_lanes.iter().enumerate() {
            if l_idx != lane && slot.is_some() {
                edges.push(GraphEdge {
                    from_lane: l_idx,
                    to_lane: l_idx,
                    color_idx: self.lane_colors[l_idx],
                    is_merge: false,
                });
            }
        }

        if commit.parents.is_empty() {
            self.active_lanes[lane] = None;
        } else {
            // First parent continues straight in `lane` (or merges if already active).
            let p0 = &commit.parents[0];
            if let Some(existing) = self
                .active_lanes
                .iter()
                .position(|s| s.as_deref() == Some(p0.as_str()))
            {
                edges.push(GraphEdge {
                    from_lane: lane,
                    to_lane: existing,
                    color_idx,
                    is_merge: existing != lane,
                });
                self.active_lanes[lane] = None;
            } else {
                self.active_lanes[lane] = Some(p0.clone());
                edges.push(GraphEdge {
                    from_lane: lane,
                    to_lane: lane,
                    color_idx,
                    is_merge: false,
                });
            }

            // Secondary merge parents branch out to existing or new lanes.
            for p in &commit.parents[1..] {
                if let Some(existing) = self
                    .active_lanes
                    .iter()
                    .position(|s| s.as_deref() == Some(p.as_str()))
                {
                    edges.push(GraphEdge {
                        from_lane: lane,
                        to_lane: existing,
                        color_idx: self.lane_colors[existing],
                        is_merge: true,
                    });
                } else {
                    let target =
                        if let Some(empty) = self.active_lanes.iter().position(Option::is_none) {
                            self.active_lanes[empty] = Some(p.clone());
                            self.lane_colors[empty] = self.next_color;
                            self.next_color = (self.next_color + 1) % 8;
                            empty
                        } else {
                            self.active_lanes.push(Some(p.clone()));
                            self.lane_colors.push(self.next_color);
                            self.next_color = (self.next_color + 1) % 8;
                            self.active_lanes.len() - 1
                        };
                    edges.push(GraphEdge {
                        from_lane: lane,
                        to_lane: target,
                        color_idx: self.lane_colors[target],
                        is_merge: true,
                    });
                }
            }
        }

        // Trim trailing empty lanes.
        while self.active_lanes.last() == Some(&None) {
            self.active_lanes.pop();
            self.lane_colors.pop();
        }

        let max_lanes = self.active_lanes.len().max(lane + 1);
        let refs = self.ref_map.get(&commit.oid).cloned().unwrap_or_default();
        self.rows.push(CommitGraphRow {
            oid: commit.oid,
            short_oid,
            summary: commit.summary,
            message: commit.message,
            author: commit.author,
            email: commit.email,
            timestamp: commit.timestamp,
            parents: commit.parents,
            lane,
            color_idx,
            max_lanes,
            edges,
            refs,
        });
    }
}

fn parse_one_log_record(rec: &str) -> Option<ParsedCommit> {
    let rec = rec.trim_matches(['\0', '\r', '\n']);
    if rec.is_empty() {
        return None;
    }
    let mut fields = rec.splitn(8, '\x1f');
    let oid = fields.next().map(str::trim).filter(|s| !s.is_empty())?;
    let parents_str = fields.next().unwrap_or("");
    let author = fields.next().unwrap_or("").to_string();
    let email = fields.next().unwrap_or("").to_string();
    let ts_str = fields.next().unwrap_or("0").trim();
    let summary = fields.next().unwrap_or("").to_string();
    let message = fields
        .next()
        .unwrap_or("")
        .trim_end_matches(['\r', '\n'])
        .to_string();
    let changed_paths: Vec<String> = fields.next().map_or_default(|raw_paths| {
        raw_paths
            .trim_start_matches(['\0', '\r', '\n'])
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(|p| p.replace('\\', "/"))
            .collect()
    });

    let parents: Vec<String> = parents_str.split_whitespace().map(str::to_string).collect();
    let timestamp = ts_str.parse::<i64>().unwrap_or(0);
    Some(ParsedCommit {
        oid: oid.to_string(),
        parents,
        author,
        email,
        timestamp,
        summary,
        message,
        changed_paths,
    })
}

pub(crate) fn parse_log_records(raw: &str) -> Vec<ParsedCommit> {
    raw.split('\x1e').filter_map(parse_one_log_record).collect()
}

pub(super) fn collect_ref_badges(workdir: &Path) -> (HashMap<String, Vec<RefBadge>>, bool, bool) {
    let mut map: HashMap<String, Vec<RefBadge>> = HashMap::new();
    let mut has_head = false;
    let mut has_refs = false;

    if let Ok(head_out) = run_git_text(workdir, ["rev-parse", "--verify", "-q", "HEAD"]) {
        let head_oid = head_out.trim().to_string();
        if !head_oid.is_empty() {
            has_head = true;
            let head_name = run_git_text(workdir, ["symbolic-ref", "--short", "-q", "HEAD"])
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "HEAD".to_string());
            map.entry(head_oid).or_default().push(RefBadge {
                name: head_name,
                kind: RefKind::Head,
            });
        }
    }

    if let Ok(refs_out) = run_git_text(
        workdir,
        [
            "for-each-ref",
            "--format=%(refname)%09%(refname:short)%09%(*objectname)%09%(objectname)",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    ) {
        for line in refs_out.lines() {
            if !line.trim().is_empty() {
                has_refs = true;
            }
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 4 {
                continue;
            }
            let full_ref = parts[0];
            let short_name = parts[1];
            let peeled = parts[2].trim();
            let obj_oid = parts[3].trim();
            let target_oid = if !peeled.is_empty() { peeled } else { obj_oid };
            if target_oid.is_empty() || short_name.is_empty() {
                continue;
            }
            let kind = if full_ref.starts_with("refs/heads/") {
                if map.get(target_oid).is_some_and(|v| {
                    v.iter()
                        .any(|b| b.kind == RefKind::Head && b.name == short_name)
                }) {
                    continue;
                }
                RefKind::LocalBranch
            } else if full_ref.starts_with("refs/remotes/") {
                RefKind::RemoteBranch
            } else if full_ref.starts_with("refs/tags/") {
                RefKind::Tag
            } else {
                continue;
            };
            map.entry(target_oid.to_string())
                .or_default()
                .push(RefBadge {
                    name: short_name.to_string(),
                    kind,
                });
        }
    }

    (map, has_head, has_refs)
}

#[cfg(test)]
pub(crate) fn commit_touches_path(workdir: &Path, oid: &str, path_sub: &str) -> bool {
    let Ok(out) = crate::git_cli::run_git_stdout(
        workdir,
        [
            "-c",
            "core.quotepath=false",
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-r",
            "--root",
            "-z",
            oid,
        ],
    ) else {
        return false;
    };
    out.split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .any(|raw_path| {
            String::from_utf8_lossy(raw_path)
                .replace('\\', "/")
                .contains(path_sub)
        })
}

#[cfg(test)]
mod tests;
