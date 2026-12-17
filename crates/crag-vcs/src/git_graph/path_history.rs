//! Commit history queries scoped to a single file (with optional `--follow` rename tracking)
//! or directory path, supporting branch selection, pagination, and commit-graph lane layout.

use super::{collect_ref_badges, CommitGraphRow, GraphLaneState, ParsedCommit};
use crate::error::{GitCliError, VcsError, VcsResult};
use crate::git_cli::{apply_no_window, repo_pin_args, run_git_text};
use crate::git_repo::{validate_repo_rel_path, FileVcsStatus};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};

/// Whether a path history tab targets an individual file or a directory subtree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryTargetKind {
    File,
    Directory,
}

/// Which revision(s) a path history query walks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum HistoryBranchScope {
    #[default]
    Head,
    All,
    Branch(String),
}

/// Parameters controlling a repository-relative path history query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathHistoryQuery {
    pub rel_path: String,
    pub target_kind: HistoryTargetKind,
    pub branch_scope: HistoryBranchScope,
    pub follow_renames: bool,
    pub limit: usize,
}

/// One commit in a file or directory history list, with historical path/rename metadata.
#[derive(Debug, Clone)]
pub struct PathHistoryEntry {
    pub commit: CommitGraphRow,
    pub path_at_commit: String,
    pub renamed_from: Option<String>,
    pub file_status: Option<FileVcsStatus>,
}

/// Paginated path history result produced by [`GitWorkspace::path_history`].
#[derive(Debug, Clone, Default)]
pub struct PathHistoryPage {
    pub entries: Vec<PathHistoryEntry>,
    pub has_more: bool,
    pub show_graph_lanes: bool,
}

struct ParsedHeader {
    oid: String,
    parents: Vec<String>,
    author: String,
    email: String,
    timestamp: i64,
    summary: String,
    message: String,
    status_bytes: Vec<u8>,
}

struct ParsedStatus {
    next_tracked_path: String,
    path_at_commit: String,
    renamed_from: Option<String>,
    file_status: FileVcsStatus,
}

fn parse_record_bytes(rec: &[u8]) -> Option<ParsedHeader> {
    if rec.is_empty() {
        return None;
    }
    let mut parts = rec.splitn(8, |&b| b == 0x1f);
    let oid = String::from_utf8_lossy(parts.next()?).trim().to_string();
    if oid.is_empty() {
        return None;
    }
    let parents_str = String::from_utf8_lossy(parts.next().unwrap_or(&[]));
    let author = String::from_utf8_lossy(parts.next().unwrap_or(&[])).into_owned();
    let email = String::from_utf8_lossy(parts.next().unwrap_or(&[])).into_owned();
    let ts_str = String::from_utf8_lossy(parts.next().unwrap_or(&[]));
    let timestamp = ts_str.trim().parse::<i64>().unwrap_or(0);
    let summary = String::from_utf8_lossy(parts.next().unwrap_or(&[])).into_owned();
    let message = String::from_utf8_lossy(parts.next().unwrap_or(&[]))
        .trim_end_matches(['\r', '\n'])
        .to_string();
    let status_bytes = parts.next().unwrap_or(&[]).to_vec();
    let parents = parents_str.split_whitespace().map(str::to_string).collect();
    Some(ParsedHeader {
        oid,
        parents,
        author,
        email,
        timestamp,
        summary,
        message,
        status_bytes,
    })
}

fn parse_name_status_z(status_bytes: &[u8]) -> Option<ParsedStatus> {
    let mut tokens = status_bytes
        .split(|&b| b == 0)
        .filter(|tok| !tok.is_empty() && !tok.iter().all(|&b| b == b'\r' || b == b'\n'));
    let status_tok = tokens.next()?;
    let status_raw = String::from_utf8_lossy(status_tok);
    let status_trimmed = status_raw.trim_start_matches(['\r', '\n']);
    let code = status_trimmed.chars().next()?;
    match code {
        'R' | 'C' => {
            let old_p = String::from_utf8_lossy(tokens.next()?).replace('\\', "/");
            let new_p = String::from_utf8_lossy(tokens.next()?).replace('\\', "/");
            let file_status = if code == 'R' {
                FileVcsStatus::Renamed
            } else {
                FileVcsStatus::Added
            };
            Some(ParsedStatus {
                next_tracked_path: old_p.clone(),
                path_at_commit: new_p,
                renamed_from: (code == 'R').then_some(old_p),
                file_status,
            })
        }
        'A' | 'M' | 'D' | 'T' | 'U' => {
            let path = String::from_utf8_lossy(tokens.next()?).replace('\\', "/");
            let file_status = match code {
                'A' => FileVcsStatus::Added,
                'D' => FileVcsStatus::Deleted,
                'U' => FileVcsStatus::Conflicted,
                _ => FileVcsStatus::Modified,
            };
            Some(ParsedStatus {
                next_tracked_path: path.clone(),
                path_at_commit: path,
                renamed_from: None,
                file_status,
            })
        }
        _ => None,
    }
}

fn normalize_query_rel_path(raw: &str, kind: HistoryTargetKind) -> VcsResult<String> {
    let norm = raw.replace('\\', "/");
    let trimmed = norm.trim_end_matches('/');
    if trimmed.is_empty() {
        return match kind {
            HistoryTargetKind::Directory => Ok(String::new()),
            HistoryTargetKind::File => Err(VcsError::from(
                "File history requires a non-empty repository-relative path",
            )),
        };
    }
    validate_repo_rel_path(trimmed)
}

fn is_empty_history_stderr(stderr_str: &str) -> bool {
    let lower = stderr_str.to_ascii_lowercase();
    lower.contains("does not have any commits yet")
        || lower.contains("bad default revision")
        || lower.contains("revision walk setup failed")
        || lower.contains("could not read ")
        || lower.contains("bad object")
}

/// Walks commit history for `query.rel_path` with optional rename tracking and lane graph layout.
pub(crate) fn query_path_history(
    workdir: &Path,
    query: &PathHistoryQuery,
) -> VcsResult<PathHistoryPage> {
    if query.limit == 0 {
        return Ok(PathHistoryPage::default());
    }
    run_git_text(workdir, ["rev-parse", "--git-dir"])?;
    let rel_norm = normalize_query_rel_path(&query.rel_path, query.target_kind)?;
    let (ref_map, has_head, has_refs) = collect_ref_badges(workdir);

    let mut rev_args: Vec<String> = Vec::new();
    match &query.branch_scope {
        HistoryBranchScope::Head => {
            if !has_head {
                return Ok(PathHistoryPage::default());
            }
            rev_args.push("HEAD".to_string());
        }
        HistoryBranchScope::Branch(branch_name) => {
            let trimmed = branch_name.trim();
            if trimmed.is_empty() {
                return Err(VcsError::from("Branch name cannot be empty"));
            }
            let spec = format!("{trimmed}^{{commit}}");
            let target_oid = run_git_text(workdir, ["rev-parse", "--verify", &spec])?;
            rev_args.push(target_oid.trim().to_string());
        }
        HistoryBranchScope::All => {
            if !has_head && !has_refs {
                return Ok(PathHistoryPage::default());
            }
            rev_args.push("--branches".to_string());
            rev_args.push("--remotes".to_string());
            rev_args.push("--tags".to_string());
            if has_head {
                rev_args.push("HEAD".to_string());
            }
        }
    }

    let effective_follow = query.target_kind == HistoryTargetKind::File
        && query.follow_renames
        && query.branch_scope != HistoryBranchScope::All;
    let show_graph_lanes = !effective_follow;
    let fetch_limit = query.limit.saturating_add(1);

    let mut args: Vec<String> = vec![
        "--literal-pathspecs".to_string(),
        "-c".to_string(),
        "core.quotepath=false".to_string(),
        "log".to_string(),
        "-n".to_string(),
        fetch_limit.to_string(),
    ];

    if effective_follow {
        args.push("--follow".to_string());
        args.push("--name-status".to_string());
        args.push("-M".to_string());
        args.push("-z".to_string());
        args.push("--format=%x1e%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%B%x1f".to_string());
    } else {
        args.push("--date-order".to_string());
        args.push("--parents".to_string());
        if query.target_kind == HistoryTargetKind::File {
            args.push("--name-status".to_string());
            args.push("-M".to_string());
            args.push("-z".to_string());
            args.push("--format=%x1e%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%B%x1f".to_string());
        } else {
            args.push("--format=%x1e%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%B".to_string());
        }
    }

    args.extend(rev_args);
    if !rel_norm.is_empty() {
        args.push("--".to_string());
        args.push(rel_norm.clone());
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

    let mut follow_entries: Vec<PathHistoryEntry> = Vec::new();
    let mut lane_state = GraphLaneState::new(&ref_map, "", "", "");
    let mut lane_meta: Vec<(String, Option<String>, Option<FileVcsStatus>)> = Vec::new();
    let mut tracked_path = rel_norm.clone();
    let mut has_more = false;
    let mut stopped_early = false;
    let mut last_oid: Option<String> = None;

    std::thread::scope(|s| -> VcsResult<()> {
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
                let Some(hdr) = parse_record_bytes(&rec_buf) else {
                    continue;
                };
                if last_oid.as_deref() == Some(hdr.oid.as_str()) {
                    continue;
                }
                last_oid = Some(hdr.oid.clone());

                let collected_count = if effective_follow {
                    follow_entries.len()
                } else {
                    lane_state.rows.len()
                };
                if collected_count >= query.limit {
                    has_more = true;
                    stopped_early = true;
                    break;
                }

                if effective_follow {
                    let short_oid: String = hdr.oid.chars().take(7).collect();
                    let refs = ref_map.get(&hdr.oid).cloned().unwrap_or_default();
                    let (path_at_commit, renamed_from, file_status) =
                        if let Some(parsed) = parse_name_status_z(&hdr.status_bytes) {
                            tracked_path = parsed.next_tracked_path;
                            (
                                parsed.path_at_commit,
                                parsed.renamed_from,
                                Some(parsed.file_status),
                            )
                        } else {
                            (tracked_path.clone(), None, Some(FileVcsStatus::Modified))
                        };
                    follow_entries.push(PathHistoryEntry {
                        commit: CommitGraphRow {
                            oid: hdr.oid,
                            short_oid,
                            summary: hdr.summary,
                            message: hdr.message,
                            author: hdr.author,
                            email: hdr.email,
                            timestamp: hdr.timestamp,
                            parents: hdr.parents,
                            lane: 0,
                            color_idx: 0,
                            max_lanes: 1,
                            edges: Vec::new(),
                            refs,
                        },
                        path_at_commit,
                        renamed_from,
                        file_status,
                    });
                } else {
                    let file_status = if query.target_kind == HistoryTargetKind::File {
                        parse_name_status_z(&hdr.status_bytes)
                            .map(|p| p.file_status)
                            .or(Some(FileVcsStatus::Modified))
                    } else {
                        None
                    };
                    lane_meta.push((rel_norm.clone(), None, file_status));
                    lane_state.push_commit(ParsedCommit {
                        oid: hdr.oid,
                        parents: hdr.parents,
                        author: hdr.author,
                        email: hdr.email,
                        timestamp: hdr.timestamp,
                        summary: hdr.summary,
                        message: hdr.message,
                        changed_paths: Vec::new(),
                    });
                }
            }
            Ok(())
        })();

        drop(reader);
        if stopped_early || read_res.is_err() {
            let _ = child.kill();
        }
        let status = child
            .wait()
            .map_err(|e| VcsError::Message(format!("Failed waiting for git log: {e}")))?;
        let stderr_buf = stderr_handle.join().unwrap_or_default();
        read_res.map_err(|e| VcsError::Message(format!("Failed reading git log: {e}")))?;

        let is_empty = if effective_follow {
            follow_entries.is_empty()
        } else {
            lane_state.rows.is_empty()
        };
        if !stopped_early && !status.success() && is_empty {
            let stderr_str = String::from_utf8_lossy(&stderr_buf);
            if is_empty_history_stderr(&stderr_str) {
                return Ok(());
            }
            let detail = stderr_str.trim();
            return Err(VcsError::Git(GitCliError(if detail.is_empty() {
                format!("git log exited with status {status}")
            } else {
                detail.to_string()
            })));
        }
        Ok(())
    })?;

    let entries = if effective_follow {
        follow_entries
    } else {
        lane_state
            .rows
            .into_iter()
            .zip(lane_meta)
            .map(
                |(commit, (path_at_commit, renamed_from, file_status))| PathHistoryEntry {
                    commit,
                    path_at_commit,
                    renamed_from,
                    file_status,
                },
            )
            .collect()
    };

    Ok(PathHistoryPage {
        entries,
        has_more,
        show_graph_lanes,
    })
}
