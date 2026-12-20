//! History operations (cherry-pick, revert, reset), stashes, blame projection,
//! outgoing commits preview, and Git CLI network transport for [`GitWorkspace`].

use super::plumbing::{decode_blob_text, read_head_blob, verify_non_merge_commit};
use super::{BlameLine, GitResetMode, GitWorkspace, StashEntry};
use crate::diff_engine::{
    compute_diff_with_options, normalize_lf, DiffHighlightMode, DiffIgnoreMode, DiffOptions,
    HunkKind,
};
use crate::error::{VcsError, VcsResult};
use crate::git_cli::{extract_cli_error, run_git_raw, run_git_stdout, run_git_text};
use crate::git_graph::{parse_log_records, CommitGraphRow};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use time::OffsetDateTime;

/// Options controlling optional flags passed to `git push`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PushOptions {
    pub set_upstream: bool,
    pub push_tags: bool,
    pub force_with_lease: bool,
}

/// Resolved push preview state distinguishing an already-configured destination from a
/// fallback `origin/<branch>` publish target for untracked branches.
#[derive(Debug, Clone, Default)]
pub struct PushPreviewInfo {
    pub configured_destination: Option<PushDestination>,
    pub publish_destination: Option<PushDestination>,
    pub has_upstream: bool,
    pub outgoing: Vec<CommitGraphRow>,
}

pub(super) struct PushTarget<'a> {
    pub(super) remote: &'a str,
    pub(super) refspec: String,
}

pub(super) fn build_push_args(opts: PushOptions, target: Option<&PushTarget<'_>>) -> Vec<String> {
    let mut args = vec!["push".to_string()];
    if opts.set_upstream {
        args.push("-u".to_string());
    }
    if opts.push_tags {
        args.push("--tags".to_string());
    }
    if opts.force_with_lease {
        args.push("--force-with-lease".to_string());
    }
    if let Some(t) = target {
        args.push("--".to_string());
        args.push(t.remote.to_string());
        args.push(t.refspec.clone());
    }
    args
}

/// Resolved target remote, full destination branch ref (`refs/heads/...`), and exact raw
/// effective push URL bytes (`git remote get-url --push --all`) for a branch push.
#[derive(Clone, PartialEq, Eq)]
pub struct PushDestination {
    pub remote: String,
    pub remote_ref: String,
    pub push_urls: Vec<Vec<u8>>,
}

impl std::fmt::Debug for PushDestination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushDestination")
            .field("remote", &self.remote)
            .field("remote_ref", &self.remote_ref)
            .field("push_url_count", &self.push_urls.len())
            .finish()
    }
}

impl PushDestination {
    pub fn short_branch(&self) -> &str {
        self.remote_ref
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.remote_ref)
    }
}

fn redact_remote_label(remote: &str) -> &str {
    if remote.contains("://") || remote.contains('@') {
        "<redacted>"
    } else {
        remote
    }
}

#[derive(Default)]
struct NullPushUrlConfig {
    raw_pushurls: Vec<Vec<u8>>,
    raw_urls: Vec<Vec<u8>>,
    push_instead_of: Vec<(Vec<u8>, Vec<u8>)>,
    instead_of: Vec<(Vec<u8>, Vec<u8>)>,
}

fn parse_null_push_url_config(null_stdout: &[u8], remote: &str) -> VcsResult<NullPushUrlConfig> {
    let mut cfg = NullPushUrlConfig::default();
    let remote_bytes = remote.as_bytes();
    for rec in null_stdout.split(|&b| b == 0) {
        if rec.is_empty() {
            continue;
        }
        let (key, val_opt) = match rec.iter().position(|&b| b == b'\n') {
            Some(nl) => (&rec[..nl], Some(&rec[nl + 1..])),
            None => (rec, None),
        };
        if let Some(rest) = key.strip_prefix(b"remote.") {
            if let Some(subsec) = rest.strip_suffix(b".pushurl") {
                if subsec == remote_bytes {
                    let Some(val) = val_opt else {
                        return Err(VcsError::Message(format!(
                            "Push aborted: missing value for pushurl on remote '{}'",
                            redact_remote_label(remote)
                        )));
                    };
                    if val.is_empty() {
                        cfg.raw_pushurls.clear();
                    } else {
                        cfg.raw_pushurls.push(val.to_vec());
                    }
                }
            } else if let Some(subsec) = rest.strip_suffix(b".url") {
                if subsec == remote_bytes {
                    let Some(val) = val_opt else {
                        return Err(VcsError::Message(format!(
                            "Push aborted: missing value for url on remote '{}'",
                            redact_remote_label(remote)
                        )));
                    };
                    if val.is_empty() {
                        cfg.raw_urls.clear();
                    } else {
                        cfg.raw_urls.push(val.to_vec());
                    }
                }
            }
        } else if let Some(rest) = key.strip_prefix(b"url.") {
            if let Some(base) = rest.strip_suffix(b".pushinsteadof") {
                let Some(val) = val_opt else {
                    return Err(VcsError::Message(
                        "Push aborted: missing value in Git url.*.pushInsteadOf configuration"
                            .to_string(),
                    ));
                };
                cfg.push_instead_of.push((val.to_vec(), base.to_vec()));
            } else if let Some(base) = rest.strip_suffix(b".insteadof") {
                let Some(val) = val_opt else {
                    return Err(VcsError::Message(
                        "Push aborted: missing value in Git url.*.insteadOf configuration"
                            .to_string(),
                    ));
                };
                cfg.instead_of.push((val.to_vec(), base.to_vec()));
            }
        }
    }
    Ok(cfg)
}

fn apply_longest_prefix_rewrite(url: &[u8], rules: &[(Vec<u8>, Vec<u8>)]) -> Option<Vec<u8>> {
    let mut best: Option<(usize, &[u8])> = None;
    for (prefix, base) in rules {
        if url.starts_with(prefix) && best.is_none_or(|(best_len, _)| prefix.len() > best_len) {
            best = Some((prefix.len(), base.as_slice()));
        }
    }
    best.map(|(len, base)| {
        let mut out = Vec::with_capacity(base.len() + (url.len() - len));
        out.extend_from_slice(base);
        out.extend_from_slice(&url[len..]);
        out
    })
}

fn rewrite_push_url(url: &[u8], cfg: &NullPushUrlConfig, is_explicit_pushurl: bool) -> Vec<u8> {
    if is_explicit_pushurl {
        apply_longest_prefix_rewrite(url, &cfg.instead_of).unwrap_or_else(|| url.to_vec())
    } else {
        apply_longest_prefix_rewrite(url, &cfg.push_instead_of)
            .or_else(|| apply_longest_prefix_rewrite(url, &cfg.instead_of))
            .unwrap_or_else(|| url.to_vec())
    }
}

fn rev_parse_commit_opt(workdir: &Path, spec: &str) -> Option<String> {
    run_git_text(workdir, ["rev-parse", "--verify", "-q", spec])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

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

    /// Resolves the configured push destination `(remote, remote_ref)` for `branch_name` along
    /// with whether the branch currently has an upstream tracking branch configured
    /// (`branch.<name>.remote` + `branch.<name>.merge`).
    pub fn resolve_push_destination_with_upstream(
        &self,
        branch_name: &str,
    ) -> VcsResult<(Option<PushDestination>, bool)> {
        self.ensure_valid_worktree()?;
        if branch_name.trim().is_empty() {
            return Err(VcsError::Message(
                "Push aborted: unable to determine current branch".to_string(),
            ));
        }
        let get_cfg = |key: &str| -> VcsResult<String> {
            let out = run_git_raw(&self.workdir, ["config", "--get", key], None)?;
            if out.status.success() {
                let raw = out.stdout.strip_suffix(b"\n").unwrap_or(&out.stdout);
                std::str::from_utf8(raw).map(str::to_string).map_err(|_| {
                    VcsError::Message(
                        "Push aborted: non-UTF-8 Git push remote configuration".to_string(),
                    )
                })
            } else if out.status.code() == Some(1) && out.stderr.is_empty() {
                Ok(String::new())
            } else {
                Err(VcsError::Git(extract_cli_error(&out)))
            }
        };
        let branch_push_remote = get_cfg(&format!("branch.{branch_name}.pushRemote"))?;
        let push_default_remote = get_cfg("remote.pushDefault")?;
        let track_remote = get_cfg(&format!("branch.{branch_name}.remote"))?;
        let merge_ref = get_cfg(&format!("branch.{branch_name}.merge"))?;
        let has_upstream = !track_remote.is_empty() && merge_ref.starts_with("refs/heads/");
        let remote = if !branch_push_remote.is_empty() {
            branch_push_remote.as_str()
        } else if !push_default_remote.is_empty() {
            push_default_remote.as_str()
        } else {
            track_remote.as_str()
        };
        if !remote.is_empty() && remote == track_remote && merge_ref.starts_with("refs/heads/") {
            let push_urls = self.resolve_effective_push_urls(remote)?;
            return Ok((
                Some(PushDestination {
                    remote: remote.to_string(),
                    remote_ref: merge_ref,
                    push_urls,
                }),
                has_upstream,
            ));
        }
        if !branch_push_remote.is_empty() || !push_default_remote.is_empty() {
            let push_urls = self.resolve_effective_push_urls(remote)?;
            return Ok((
                Some(PushDestination {
                    remote: remote.to_string(),
                    remote_ref: format!("refs/heads/{branch_name}"),
                    push_urls,
                }),
                has_upstream,
            ));
        }
        Ok((None, has_upstream))
    }

    /// Resolves the configured push destination `(remote, remote_ref)` for `branch_name` using
    /// `branch.<name>.pushRemote`, then `remote.pushDefault`, then `branch.<name>.remote` +
    /// `branch.<name>.merge`. Returns `Ok(None)` when no upstream tracking branch or push remote
    /// is configured, and propagates real `git config` errors.
    pub fn resolve_push_destination(
        &self,
        branch_name: &str,
    ) -> VcsResult<Option<PushDestination>> {
        self.resolve_push_destination_with_upstream(branch_name)
            .map(|(dest, _)| dest)
    }

    /// Resolves the fallback `origin/<branch>` destination for publishing an untracked local
    /// branch. Returns `Ok(None)` when no `origin` remote URL is configured.
    pub fn resolve_origin_publish_destination(
        &self,
        branch_name: &str,
    ) -> VcsResult<Option<PushDestination>> {
        self.ensure_valid_worktree()?;
        if branch_name.trim().is_empty() {
            return Err(VcsError::Message(
                "Push aborted: unable to determine current branch".to_string(),
            ));
        }
        let cfg_out = run_git_raw(&self.workdir, ["config", "--null", "--list"], None)?;
        if !cfg_out.status.success() {
            return Err(VcsError::Git(extract_cli_error(&cfg_out)));
        }
        let parsed = parse_null_push_url_config(&cfg_out.stdout, "origin")?;
        if parsed.raw_pushurls.is_empty() && parsed.raw_urls.is_empty() {
            return Ok(None);
        }
        let push_urls = self.resolve_effective_push_urls("origin")?;
        Ok(Some(PushDestination {
            remote: "origin".to_string(),
            remote_ref: format!("refs/heads/{branch_name}"),
            push_urls,
        }))
    }

    fn resolve_effective_push_urls(&self, remote: &str) -> VcsResult<Vec<Vec<u8>>> {
        let cfg_out = run_git_raw(&self.workdir, ["config", "--null", "--list"], None)?;
        if !cfg_out.status.success() {
            return Err(VcsError::Git(extract_cli_error(&cfg_out)));
        }
        let parsed = parse_null_push_url_config(&cfg_out.stdout, remote)?;
        let out = run_git_raw(
            &self.workdir,
            ["remote", "get-url", "--push", "--all", "--", remote],
            None,
        )?;
        if parsed.raw_pushurls.is_empty() && parsed.raw_urls.is_empty() {
            if remote == "." && out.status.code() == Some(2) {
                let effective_dot = rewrite_push_url(b".", &parsed, false);
                if effective_dot.as_slice() != b"." {
                    return Err(VcsError::Message(
                        "Push aborted: push destination for local remote '.' is rewritten by Git URL configuration — configure an explicit named remote instead"
                            .to_string(),
                    ));
                }
                return Ok(vec![b".".to_vec()]);
            }
            if out.status.code() == Some(2) || out.status.success() {
                let label = redact_remote_label(remote);
                return Err(VcsError::Message(format!(
                    "Push aborted: remote '{label}' is not configured"
                )));
            }
            return Err(VcsError::Git(extract_cli_error(&out)));
        }

        let computed: Vec<Vec<u8>> = if !parsed.raw_pushurls.is_empty() {
            parsed
                .raw_pushurls
                .iter()
                .map(|u| rewrite_push_url(u, &parsed, true))
                .collect()
        } else {
            parsed
                .raw_urls
                .iter()
                .map(|u| rewrite_push_url(u, &parsed, false))
                .collect()
        };
        if remote == "." && (computed.len() != 1 || computed[0].as_slice() != b".") {
            return Err(VcsError::Message(
                "Push aborted: push destination for local remote '.' is rewritten by Git URL configuration — configure an explicit named remote instead"
                    .to_string(),
            ));
        }
        if computed.is_empty()
            || computed
                .iter()
                .any(|u| u.is_empty() || u.contains(&b'\n') || u.contains(&b'\0'))
        {
            let label = redact_remote_label(remote);
            return Err(VcsError::Message(format!(
                "Push aborted: remote '{label}' has an invalid or ambiguous effective push URL"
            )));
        }
        if !out.status.success() {
            return Err(VcsError::Git(extract_cli_error(&out)));
        }
        let mut expected_stdout = Vec::new();
        for u in &computed {
            expected_stdout.extend_from_slice(u);
            expected_stdout.push(b'\n');
        }
        if out.stdout != expected_stdout {
            let label = redact_remote_label(remote);
            return Err(VcsError::Message(format!(
                "Push aborted: effective push URL for remote '{label}' could not be verified unambiguously"
            )));
        }
        Ok(computed)
    }

    fn resolve_destination_base_oid(&self, dest: &PushDestination) -> Option<String> {
        if dest.remote == "." {
            return rev_parse_commit_opt(&self.workdir, &format!("{}^{{commit}}", dest.remote_ref));
        }
        if let Ok(out) = run_git_raw(
            &self.workdir,
            [
                "config",
                "--get-all",
                &format!("remote.{}.fetch", dest.remote),
            ],
            None,
        ) {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() || trimmed.starts_with('^') {
                        continue;
                    }
                    let spec = trimmed.strip_prefix('+').unwrap_or(trimmed);
                    let Some((src, dst)) = spec.split_once(':') else {
                        continue;
                    };
                    if dst.is_empty() {
                        continue;
                    }
                    if src == dest.remote_ref {
                        if let Some(oid) =
                            rev_parse_commit_opt(&self.workdir, &format!("{dst}^{{commit}}"))
                        {
                            return Some(oid);
                        }
                    } else if src.ends_with("/*") && dst.ends_with("/*") {
                        if let Some(rest) = dest.remote_ref.strip_prefix(&src[..src.len() - 1]) {
                            let mapped = format!("{}{rest}", &dst[..dst.len() - 1]);
                            if let Some(oid) =
                                rev_parse_commit_opt(&self.workdir, &format!("{mapped}^{{commit}}"))
                            {
                                return Some(oid);
                            }
                        }
                    }
                }
            }
        }
        dest.remote_ref
            .strip_prefix("refs/heads/")
            .and_then(|short| {
                rev_parse_commit_opt(
                    &self.workdir,
                    &format!("refs/remotes/{}/{short}^{{commit}}", dest.remote),
                )
            })
    }

    fn outgoing_commits_for_destination(
        &self,
        dest: Option<&PushDestination>,
    ) -> VcsResult<Vec<CommitGraphRow>> {
        let base_oid = dest.and_then(|d| self.resolve_destination_base_oid(d));
        let range = base_oid.map_or_else(|| "HEAD".to_string(), |u| format!("{u}..HEAD"));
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

        Ok(parse_log_records(&raw_log)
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
            .collect())
    }

    fn current_push_branch(&self) -> VcsResult<String> {
        self.ensure_valid_worktree()?;
        run_git_text(&self.workdir, ["rev-parse", "--verify", "HEAD"])?;
        let branch_raw = run_git_text(&self.workdir, ["symbolic-ref", "--short", "-q", "HEAD"])
            .map_err(|_| VcsError::from("Detached HEAD has no local branch"))?;
        let branch_name = branch_raw.trim();
        if branch_name.is_empty() {
            return Err(VcsError::from("Detached HEAD has no local branch"));
        }
        Ok(branch_name.to_string())
    }

    /// Loads full Push dialog preview information, including any configured destination,
    /// whether the branch tracks an upstream, and a fallback `origin/<branch>` publish target.
    pub fn push_preview_info(&self) -> VcsResult<PushPreviewInfo> {
        let branch_name = self.current_push_branch()?;
        let (configured_destination, has_upstream) =
            self.resolve_push_destination_with_upstream(&branch_name)?;
        let publish_destination = if configured_destination.is_none() {
            self.resolve_origin_publish_destination(&branch_name)?
        } else {
            None
        };
        let outgoing = self.outgoing_commits_for_destination(
            configured_destination
                .as_ref()
                .or(publish_destination.as_ref()),
        )?;
        Ok(PushPreviewInfo {
            configured_destination,
            publish_destination,
            has_upstream,
            outgoing,
        })
    }

    /// Outgoing commits ahead of the resolved push destination, paired with that destination
    /// (for the Push Preview dialog). When no upstream or push remote is configured yet, returns
    /// `(None, commits)` listing up to 100 commits reachable from `HEAD`.
    pub fn outgoing_commits_with_destination(
        &self,
    ) -> VcsResult<(Option<PushDestination>, Vec<CommitGraphRow>)> {
        let branch_name = self.current_push_branch()?;
        let dest = self.resolve_push_destination(&branch_name)?;
        let out = self.outgoing_commits_for_destination(dest.as_ref())?;
        Ok((dest, out))
    }

    /// Outgoing commits ahead of the resolved push destination (for the Push Preview dialog).
    pub fn outgoing_commits(&self) -> VcsResult<Vec<CommitGraphRow>> {
        self.outgoing_commits_with_destination()
            .map(|(_, rows)| rows)
    }

    pub fn fetch(&self) -> VcsResult<String> {
        self.ensure_valid_worktree()?;
        run_git_network(&self.workdir, ["fetch", "--all", "--prune"])
    }

    pub fn pull(&self, rebase: bool) -> VcsResult<String> {
        self.ensure_valid_worktree()?;
        if rebase {
            run_git_network(&self.workdir, ["pull", "--rebase"])
        } else {
            run_git_network(&self.workdir, ["pull", "--no-rebase"])
        }
    }

    /// Pushes the current branch with optional `-u`, `--tags`, and `--force-with-lease` flags
    /// after verifying the worktree is still valid. When any of `expected_branch`,
    /// `expected_head_oid`, or `expected_destination` is supplied, validates `HEAD`, the named
    /// local branch tip, and the resolved push destination (allowing `origin/<branch>` when
    /// `options.set_upstream` is `true` and no destination is configured yet).
    ///
    /// When `options.set_upstream` is `true`, uses `refs/heads/<branch>:<dest_ref>` because
    /// `git push -u` only configures upstream tracking when the source ref starts with
    /// `refs/heads/`. Otherwise pins the exact `<oid>:<dest_ref>` refspec.
    pub fn push_checked_to_with_options(
        &self,
        expected_branch: Option<&str>,
        expected_head_oid: Option<&str>,
        expected_destination: Option<&PushDestination>,
        options: PushOptions,
    ) -> VcsResult<String> {
        self.ensure_valid_worktree()?;
        if expected_branch.is_some()
            || expected_head_oid.is_some()
            || expected_destination.is_some()
        {
            let cur = self.head_branch_status_checked()?;
            if cur.detached {
                return Err(VcsError::Message(
                    "Push aborted: repository is on a detached HEAD — switch to a local branch first"
                        .to_string(),
                ));
            }
            if let Some(exp_br) = expected_branch {
                if cur.branch != exp_br {
                    return Err(VcsError::Message(format!(
                        "Push aborted: current branch changed from '{exp_br}' to '{}' — reopen Push to review outgoing commits",
                        cur.branch
                    )));
                }
            }
            if let Some(exp_oid) = expected_head_oid {
                if cur.head_oid.as_deref() != Some(exp_oid) {
                    return Err(VcsError::Message(
                        "Push aborted: HEAD changed since the Push preview loaded — reopen Push to review outgoing commits"
                            .to_string(),
                    ));
                }
            }
            let branch_name = expected_branch.unwrap_or(cur.branch.as_str());
            if branch_name.is_empty() {
                return Err(VcsError::Message(
                    "Push aborted: unable to determine current branch".to_string(),
                ));
            }
            let Some(oid) = expected_head_oid.or(cur.head_oid.as_deref()) else {
                return Err(VcsError::Message(
                    "Push aborted: cannot push an unborn branch with no commits".to_string(),
                ));
            };
            if oid.is_empty() {
                return Err(VcsError::Message(
                    "Push aborted: empty HEAD commit OID".to_string(),
                ));
            }
            let branch_spec = format!("refs/heads/{branch_name}^{{commit}}");
            let branch_oid = run_git_text(&self.workdir, ["rev-parse", "--verify", &branch_spec])?;
            if branch_oid.trim() != oid {
                return Err(VcsError::Message(
                    "Push aborted: branch tip changed since the Push preview loaded — reopen Push to review outgoing commits"
                        .to_string(),
                ));
            }
            let cur_dest = match self.resolve_push_destination(branch_name)? {
                Some(dest) => dest,
                None if options.set_upstream => self
                    .resolve_origin_publish_destination(branch_name)?
                    .ok_or_else(|| {
                        VcsError::Message(
                            "Push aborted: remote 'origin' is not configured".to_string(),
                        )
                    })?,
                None => {
                    return Err(VcsError::Message(format!(
                        "Push aborted: branch '{branch_name}' has no configured upstream tracking branch or push remote"
                    )));
                }
            };
            if let Some(exp_dest) = expected_destination {
                if exp_dest.remote.is_empty()
                    || !exp_dest.remote_ref.starts_with("refs/heads/")
                    || exp_dest.push_urls.is_empty()
                    || exp_dest
                        .push_urls
                        .iter()
                        .any(|u| u.is_empty() || u.contains(&b'\n') || u.contains(&b'\0'))
                    || (exp_dest.remote == "."
                        && (exp_dest.push_urls.len() != 1
                            || exp_dest.push_urls[0].as_slice() != b"."))
                {
                    return Err(VcsError::Message(
                        "Push aborted: invalid expected push destination".to_string(),
                    ));
                }
                if cur_dest != *exp_dest {
                    let msg = if cur_dest.remote == exp_dest.remote
                        && cur_dest.remote_ref == exp_dest.remote_ref
                    {
                        format!(
                            "Push aborted: push destination changed (effective push URL modified for remote '{}' ref '{}') since the Push preview loaded — reopen Push to review outgoing commits",
                            cur_dest.remote, cur_dest.remote_ref
                        )
                    } else {
                        format!(
                            "Push aborted: push destination changed from '{}:{}' to '{}:{}' since the Push preview loaded — reopen Push to review outgoing commits",
                            exp_dest.remote,
                            exp_dest.remote_ref,
                            cur_dest.remote,
                            cur_dest.remote_ref
                        )
                    };
                    return Err(VcsError::Message(msg));
                }
            }
            let refspec = if options.set_upstream {
                format!("refs/heads/{branch_name}:{}", cur_dest.remote_ref)
            } else {
                format!("{oid}:{}", cur_dest.remote_ref)
            };
            let args = build_push_args(
                options,
                Some(&PushTarget {
                    remote: &cur_dest.remote,
                    refspec,
                }),
            );
            return run_git_network(&self.workdir, &args);
        }
        if options.set_upstream {
            let cur = self.head_branch_status_checked()?;
            if cur.detached {
                return Err(VcsError::Message(
                    "Push aborted: repository is on a detached HEAD — switch to a local branch first"
                        .to_string(),
                ));
            }
            if cur.head_oid.is_none() || cur.branch.is_empty() {
                return Err(VcsError::Message(
                    "Push aborted: cannot push an unborn branch with no commits".to_string(),
                ));
            }
            let (remote, remote_ref) = match self.resolve_push_destination(&cur.branch)? {
                Some(dest) => (dest.remote, dest.remote_ref),
                None => ("origin".to_string(), format!("refs/heads/{}", cur.branch)),
            };
            let refspec = format!("refs/heads/{}:{remote_ref}", cur.branch);
            let args = build_push_args(
                options,
                Some(&PushTarget {
                    remote: &remote,
                    refspec,
                }),
            );
            return run_git_network(&self.workdir, &args);
        }
        let args = build_push_args(options, None);
        run_git_network(&self.workdir, &args)
    }

    /// Convenience wrapper around [`Self::push_checked_to_with_options`] with default options.
    pub fn push_checked_to(
        &self,
        expected_branch: Option<&str>,
        expected_head_oid: Option<&str>,
        expected_destination: Option<&PushDestination>,
    ) -> VcsResult<String> {
        self.push_checked_to_with_options(
            expected_branch,
            expected_head_oid,
            expected_destination,
            PushOptions::default(),
        )
    }

    /// Convenience wrapper around [`Self::push_checked_to`] without an expected destination.
    pub fn push_checked(
        &self,
        expected_branch: Option<&str>,
        expected_head_oid: Option<&str>,
    ) -> VcsResult<String> {
        self.push_checked_to(expected_branch, expected_head_oid, None)
    }

    pub fn push_with_options(&self, options: PushOptions) -> VcsResult<String> {
        self.push_checked_to_with_options(None, None, None, options)
    }

    pub fn push(&self) -> VcsResult<String> {
        self.push_with_options(PushOptions::default())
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

pub(super) fn format_network_error(
    status: std::process::ExitStatus,
    stdout: &[u8],
    stderr: &[u8],
) -> String {
    let stdout_str = String::from_utf8_lossy(stdout);
    let stderr_str = String::from_utf8_lossy(stderr);
    let err_trimmed = stderr_str.trim();
    let out_trimmed = stdout_str.trim();
    match (err_trimmed.is_empty(), out_trimmed.is_empty()) {
        (false, false) => format!("{err_trimmed}\n{out_trimmed}"),
        (false, true) => err_trimmed.to_string(),
        (true, false) => out_trimmed.to_string(),
        (true, true) => format!("git exited with status {status}"),
    }
}

pub(super) fn run_git_network<I, S>(workdir: &Path, args: I) -> VcsResult<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = run_git_raw(workdir, args, None)?;
    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        Ok(if stdout.trim().is_empty() {
            stderr
        } else {
            stdout
        })
    } else {
        Err(VcsError::Message(format_network_error(
            output.status,
            &output.stdout,
            &output.stderr,
        )))
    }
}
