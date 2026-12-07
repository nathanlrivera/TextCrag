//! Interactive Git Commit Graph lane layout engine (`Alt+4` Git Panel).

use crate::error::VcsResult;
use crate::git_cli::{run_git_raw, run_git_text};
use std::collections::HashMap;
use std::path::Path;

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

    let output = run_git_raw(workdir, &args, None)?;
    if !output.status.success() && output.stdout.is_empty() {
        return Ok(Vec::new());
    }
    let raw_log = String::from_utf8_lossy(&output.stdout);
    let parsed_commits = parse_log_records(&raw_log);

    let mut active_lanes: Vec<Option<String>> = Vec::new();
    let mut lane_colors: Vec<usize> = Vec::new();
    let mut next_color = 0usize;
    let mut rows = Vec::new();

    for commit in parsed_commits {
        if rows.len() >= limit {
            break;
        }
        let short_oid: String = commit.oid.chars().take(7).collect();

        let matches_filter = (text_q.is_empty()
            || commit.summary.to_ascii_lowercase().contains(&text_q)
            || commit.message.to_ascii_lowercase().contains(&text_q)
            || commit.oid.starts_with(&text_q))
            && (author_q.is_empty() || commit.author.to_ascii_lowercase().contains(&author_q))
            && (path_q.is_empty() || commit.changed_paths.iter().any(|p| p.contains(&path_q)));

        if !matches_filter {
            // Advance any active lanes waiting on this skipped commit so filtered graphs
            // maintain continuous ancestor links and never leak dangling lanes.
            for slot_idx in 0..active_lanes.len() {
                if active_lanes[slot_idx].as_deref() == Some(commit.oid.as_str()) {
                    let replacement = commit
                        .parents
                        .iter()
                        .find(|p| {
                            !active_lanes
                                .iter()
                                .any(|s| s.as_deref() == Some(p.as_str()))
                        })
                        .cloned();
                    active_lanes[slot_idx] = replacement;
                }
            }
            while active_lanes.last() == Some(&None) {
                active_lanes.pop();
                lane_colors.pop();
            }
            continue;
        }

        // Determine which lane this commit occupies.
        let lane = if let Some(pos) = active_lanes
            .iter()
            .position(|slot| slot.as_deref() == Some(commit.oid.as_str()))
        {
            pos
        } else if let Some(empty) = active_lanes.iter().position(Option::is_none) {
            active_lanes[empty] = Some(commit.oid.clone());
            lane_colors[empty] = next_color;
            next_color = (next_color + 1) % 8;
            empty
        } else {
            active_lanes.push(Some(commit.oid.clone()));
            lane_colors.push(next_color);
            next_color = (next_color + 1) % 8;
            active_lanes.len() - 1
        };

        let color_idx = lane_colors[lane];
        let mut edges = Vec::new();

        // Preserve pass-through edges for other active lanes.
        for (l_idx, slot) in active_lanes.iter().enumerate() {
            if l_idx != lane && slot.is_some() {
                edges.push(GraphEdge {
                    from_lane: l_idx,
                    to_lane: l_idx,
                    color_idx: lane_colors[l_idx],
                    is_merge: false,
                });
            }
        }

        if commit.parents.is_empty() {
            active_lanes[lane] = None;
        } else {
            // First parent continues straight in `lane` (or merges if already active).
            let p0 = &commit.parents[0];
            if let Some(existing) = active_lanes
                .iter()
                .position(|s| s.as_deref() == Some(p0.as_str()))
            {
                edges.push(GraphEdge {
                    from_lane: lane,
                    to_lane: existing,
                    color_idx,
                    is_merge: existing != lane,
                });
                active_lanes[lane] = None;
            } else {
                active_lanes[lane] = Some(p0.clone());
                edges.push(GraphEdge {
                    from_lane: lane,
                    to_lane: lane,
                    color_idx,
                    is_merge: false,
                });
            }

            // Secondary merge parents branch out to existing or new lanes.
            for p in &commit.parents[1..] {
                if let Some(existing) = active_lanes
                    .iter()
                    .position(|s| s.as_deref() == Some(p.as_str()))
                {
                    edges.push(GraphEdge {
                        from_lane: lane,
                        to_lane: existing,
                        color_idx: lane_colors[existing],
                        is_merge: true,
                    });
                } else {
                    let target = if let Some(empty) = active_lanes.iter().position(Option::is_none)
                    {
                        active_lanes[empty] = Some(p.clone());
                        lane_colors[empty] = next_color;
                        next_color = (next_color + 1) % 8;
                        empty
                    } else {
                        active_lanes.push(Some(p.clone()));
                        lane_colors.push(next_color);
                        next_color = (next_color + 1) % 8;
                        active_lanes.len() - 1
                    };
                    edges.push(GraphEdge {
                        from_lane: lane,
                        to_lane: target,
                        color_idx: lane_colors[target],
                        is_merge: true,
                    });
                }
            }
        }

        // Trim trailing empty lanes.
        while active_lanes.last() == Some(&None) {
            active_lanes.pop();
            lane_colors.pop();
        }

        let max_lanes = active_lanes.len().max(lane + 1);
        let refs = ref_map.get(&commit.oid).cloned().unwrap_or_default();
        rows.push(CommitGraphRow {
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

    Ok(rows)
}

pub(crate) fn parse_log_records(raw: &str) -> Vec<ParsedCommit> {
    let mut commits = Vec::new();
    for rec in raw.split('\x1e') {
        let rec = rec.trim_matches(['\0', '\r', '\n']);
        if rec.is_empty() {
            continue;
        }
        let mut fields = rec.splitn(8, '\x1f');
        let Some(oid) = fields.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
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
        commits.push(ParsedCommit {
            oid: oid.to_string(),
            parents,
            author,
            email,
            timestamp,
            summary,
            message,
            changed_paths,
        });
    }
    commits
}

fn collect_ref_badges(workdir: &Path) -> (HashMap<String, Vec<RefBadge>>, bool, bool) {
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
