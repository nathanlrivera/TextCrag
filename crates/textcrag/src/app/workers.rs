//! Background worker threads for non-blocking Tree-sitter syntax parsing and `crag-vcs`
//! repository refreshes (via host `git` CLI), gutter hunk diffs, blame, and commit-log inspection.
//!
//! Both workers coalesce superseded queued jobs (e.g., rapid keystrokes or bursts of Git
//! refreshes) and wake the `egui` event loop via [`egui::Context::request_repaint`] whenever
//! results arrive. In deterministic headless tests (`in_memory_mode`), jobs can run
//! synchronously through the exact same execution and result-application pipeline, or tests
//! can opt into real async threads via `BackgroundWorkers::set_sync_mode`.

use super::state::BufferImageKey;
use crate::popups::diff_and_merge::StagedHunkKey;
use crate::widgets::image_viewer::{
    decode_contained_image_from_path, decode_image_bytes, decode_image_from_path, decode_svg_bytes,
    DecodedImageAsset, ImageFormatKind,
};
use crate::widgets::tabs_and_splits::DiffTabId;
use crag_core::ropey::Rope;
use crag_core::{
    execute_tail_poll, BufferId, ByteEdit, TailPollOutcome, TailPollRequest, TextBuffer,
};
use crag_syntax::{IncrementalTreeCache, LanguageId, SyntaxSnapshot};
use crag_vcs::{
    compute_gutter_hunks, BlameLine, BranchInfo, ChangedFileEntry, CommitGraphRow, DiffOptions,
    FileVcsStatus, GitWorkspace, GutterHunk, LogFilter, PartialCommitFile, PathHistoryPage,
    PathHistoryQuery, StashEntry, VcsError,
};
use crossbeam_channel::{unbounded, Receiver, Sender, TryRecvError};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
#[cfg(test)]
use std::time::{Duration, Instant};

/// Snapshot of the buffer metadata inputs that determine syntax analysis and language detection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyntaxInputKey {
    pub(super) version: u64,
    pub(super) path: Option<PathBuf>,
    pub(super) title: String,
    pub(super) language_override: Option<String>,
}

impl SyntaxInputKey {
    pub(super) fn from_buffer(buf: &TextBuffer) -> Self {
        Self {
            version: buf.version,
            path: buf.path.clone(),
            title: buf.title.clone(),
            language_override: buf.language_override.clone(),
        }
    }

    pub(super) fn matches_buffer(&self, buf: &TextBuffer) -> bool {
        self.version == buf.version
            && self.path == buf.path
            && self.title == buf.title
            && self.language_override == buf.language_override
    }

    pub(super) fn matches_metadata(&self, buf: &TextBuffer) -> bool {
        self.path == buf.path
            && self.title == buf.title
            && self.language_override == buf.language_override
    }
}

/// Cached language-detection result validated against the buffer's current version and metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CachedBufferLanguage {
    pub(super) input: SyntaxInputKey,
    pub(crate) language: LanguageId,
}

impl CachedBufferLanguage {
    pub(crate) fn matches(&self, buf: &TextBuffer) -> bool {
        self.input.matches_buffer(buf)
    }

    pub(super) fn matches_metadata(&self, buf: &TextBuffer) -> bool {
        self.input.matches_metadata(buf)
    }
}

/// Background syntax analysis request for a single buffer snapshot.
#[derive(Debug, Clone)]
pub(super) struct SyntaxJob {
    pub(super) bid: BufferId,
    pub(super) version: u64,
    pub(super) base_version: u64,
    pub(super) lang: LanguageId,
    pub(super) input_key: SyntaxInputKey,
    pub(super) request_gen: u64,
    pub(super) rope: Rope,
    pub(super) edits: Vec<ByteEdit>,
    pub(super) reset_tree: bool,
}

/// Completed syntax analysis result delivered back to the UI thread.
#[derive(Debug)]
pub(super) struct SyntaxResult {
    pub(super) bid: BufferId,
    pub(super) input_key: SyntaxInputKey,
    pub(super) request_gen: u64,
    pub(super) snapshot: Arc<SyntaxSnapshot>,
}

/// Off-thread working-tree raster image diff payload fetched during a Git state refresh.
#[derive(Debug, Clone)]
pub(super) struct HeadImageDiffUpdate {
    pub(super) path: PathBuf,
    pub(super) head_rel: Option<String>,
    pub(super) head_bytes: Option<Arc<[u8]>>,
    pub(super) working_exists: bool,
    pub(super) working_len: Option<u64>,
    pub(super) working_mtime: Option<std::time::SystemTime>,
}

/// Aggregated Git repository state computed off the UI thread during a refresh.
#[derive(Debug)]
pub(super) struct GitStateSnapshot {
    pub(super) refresh_gen: u64,
    pub(super) repo_gen: u64,
    pub(super) repo_valid: bool,
    pub(super) status_ok: bool,
    pub(super) current_branch: String,
    pub(super) ahead_behind: (usize, usize),
    pub(super) vcs_statuses: HashMap<PathBuf, FileVcsStatus>,
    pub(super) head_oid: Option<String>,
    pub(super) head_commit: Option<(String, String)>,
    pub(super) head_commit_ok: bool,
    pub(super) is_merging: bool,
    pub(super) is_cherry_picking: bool,
    pub(super) is_reverting: bool,
    pub(super) has_unresolved_conflicts: bool,
    pub(super) changed_files: Vec<ChangedFileEntry>,
    pub(super) head_diff_updates: Vec<(PathBuf, String, String)>,
    pub(super) head_image_diff_updates: Vec<HeadImageDiffUpdate>,
    pub(super) head_diff_staged: Vec<(PathBuf, DiffOptions, HashSet<usize>)>,
    pub(super) branches: Option<Vec<BranchInfo>>,
    pub(super) commit_graph_rows: Option<Vec<CommitGraphRow>>,
    pub(super) selected_commit_oid: Option<String>,
    pub(super) selected_commit_files: Option<Vec<(String, FileVcsStatus)>>,
}

/// Background Git job executed on the dedicated `crag-vcs` worker thread.
#[derive(Debug, Clone)]
pub(super) enum GitJob {
    RefreshState {
        refresh_gen: u64,
        repo_gen: u64,
        git: GitWorkspace,
        filter: LogFilter,
        selected_idx: usize,
        selected_oid: Option<String>,
        head_diff_paths: Vec<(PathBuf, DiffOptions)>,
        head_image_diff_paths: Vec<PathBuf>,
    },
    PollBranch {
        refresh_gen: u64,
        repo_gen: u64,
        git: GitWorkspace,
    },
    GutterHunks {
        refresh_gen: u64,
        repo_gen: u64,
        bid: BufferId,
        version: u64,
        git: GitWorkspace,
        path: PathBuf,
        /// `None` means `HEAD` blob is not cached yet; `Some(inner)` reuses the cached blob lookup.
        cached_head: Option<Option<Arc<str>>>,
        current_text: String,
    },
    DiffTabStagedHunks {
        refresh_gen: u64,
        repo_gen: u64,
        did: DiffTabId,
        key: StagedHunkKey,
        git: GitWorkspace,
        path: PathBuf,
        working_text: String,
    },
    BlameFile {
        refresh_gen: u64,
        repo_gen: u64,
        buf_version: u64,
        git: GitWorkspace,
        path: PathBuf,
        working_text: Option<String>,
    },
    CommitFiles {
        repo_gen: u64,
        git: GitWorkspace,
        oid: String,
    },
    PushPreview {
        repo_gen: u64,
        preview_gen: u64,
        git: GitWorkspace,
    },
    StashList {
        repo_gen: u64,
        git: GitWorkspace,
    },
    Commit {
        repo_gen: u64,
        git: GitWorkspace,
        selections: Vec<PartialCommitFile>,
        preserve_partial_paths: HashSet<String>,
        message: String,
        amend: bool,
        expected_amend_head_oid: Option<String>,
        also_push: bool,
    },
    Fetch {
        repo_gen: u64,
        git: GitWorkspace,
    },
    Pull {
        repo_gen: u64,
        git: GitWorkspace,
        rebase: bool,
    },
    Push {
        repo_gen: u64,
        git: GitWorkspace,
        expected_branch: Option<String>,
        expected_head_oid: Option<String>,
        expected_destination: Option<crag_vcs::PushDestination>,
        options: crag_vcs::PushOptions,
    },
    FilterGraph {
        repo_gen: u64,
        filter_gen: u64,
        git: GitWorkspace,
        filter: LogFilter,
        selected_idx: usize,
        selected_oid: Option<String>,
    },
    LoadPathHistory {
        repo_gen: u64,
        tab_id: u64,
        history_gen: u64,
        git: GitWorkspace,
        query: PathHistoryQuery,
        selected_oid: Option<String>,
    },
    HistoryCommitFiles {
        repo_gen: u64,
        tab_id: u64,
        history_gen: u64,
        git: GitWorkspace,
        oid: String,
    },
}

/// Verified branch identity and outgoing commit list loaded for the Push dialog preview.
#[derive(Debug, Clone)]
pub(super) struct PushPreviewData {
    pub(super) branch: String,
    pub(super) head_oid: String,
    pub(super) destination: Option<crag_vcs::PushDestination>,
    pub(super) publish_destination: Option<crag_vcs::PushDestination>,
    pub(super) has_upstream: bool,
    pub(super) outgoing: Vec<CommitGraphRow>,
}

/// Completed Git worker result delivered back to the UI thread.
#[derive(Debug)]
pub(super) enum GitResult {
    StateRefreshed(Box<GitStateSnapshot>),
    BranchPolled {
        refresh_gen: u64,
        repo_gen: u64,
        branch: String,
        ahead_behind: (usize, usize),
        repo_valid: bool,
        status_ok: bool,
    },
    GutterHunks {
        refresh_gen: u64,
        repo_gen: u64,
        bid: BufferId,
        version: u64,
        path: PathBuf,
        /// Present when the worker queried `HEAD` via `crag-vcs` so the UI thread can cache it.
        fetched_head: Option<Option<Arc<str>>>,
        hunks: Arc<[GutterHunk]>,
        staged_hunk_ids: HashSet<usize>,
    },
    DiffTabStagedHunks {
        refresh_gen: u64,
        repo_gen: u64,
        did: DiffTabId,
        key: StagedHunkKey,
        staged_hunk_ids: HashSet<usize>,
    },
    BlameLoaded {
        refresh_gen: u64,
        repo_gen: u64,
        buf_version: u64,
        path: PathBuf,
        lines: Option<Arc<[BlameLine]>>,
    },
    CommitFilesLoaded {
        repo_gen: u64,
        oid: String,
        files: Vec<(String, FileVcsStatus)>,
    },
    PushPreviewLoaded {
        repo_gen: u64,
        preview_gen: u64,
        result: Result<PushPreviewData, String>,
    },
    StashListLoaded {
        repo_gen: u64,
        entries: Vec<StashEntry>,
    },
    CommitFinished {
        repo_gen: u64,
        amend: bool,
        also_push: bool,
        outcome: CommitOutcome,
    },
    NetworkFinished {
        repo_gen: u64,
        op: &'static str,
        result: Result<String, String>,
    },
    GraphFiltered {
        repo_gen: u64,
        filter_gen: u64,
        rows: Vec<CommitGraphRow>,
        selected_commit_oid: Option<String>,
        selected_commit_files: Option<Vec<(String, FileVcsStatus)>>,
    },
    PathHistoryLoaded {
        repo_gen: u64,
        tab_id: u64,
        history_gen: u64,
        page: PathHistoryPage,
        selected_commit_oid: Option<String>,
        selected_commit_files: Option<Vec<(String, FileVcsStatus)>>,
        error: Option<String>,
    },
    HistoryCommitFilesLoaded {
        repo_gen: u64,
        tab_id: u64,
        history_gen: u64,
        oid: String,
        files: Vec<(String, FileVcsStatus)>,
    },
    WorkerDisconnected {
        repo_gen: u64,
        had_network: bool,
        had_commit: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CommitOutcome {
    Committed(String),
    IndexSyncFailed {
        commit_oid: String,
        recovery: String,
        detail: String,
    },
    Failed(String),
}

/// Outcome of submitting a [`GitJob`] to [`BackgroundWorkers`].
#[derive(Debug)]
pub(super) enum GitSubmitOutcome {
    Sync(Box<GitResult>),
    Queued,
    Busy,
    Disconnected,
}

pub(super) const MAX_IN_FLIGHT_TAIL_JOBS: usize = 8;

/// Background Follow Tail poll job (full-prefix hash, suffix decode, or rotation reload).
#[derive(Debug, Clone)]
pub(super) struct TailPollJob {
    pub(super) bid: BufferId,
    pub(super) request_gen: u64,
    pub(super) request: TailPollRequest,
}

/// Completed Follow Tail poll result delivered back to the UI thread.
#[derive(Debug)]
pub(super) struct TailPollResult {
    pub(super) bid: BufferId,
    pub(super) request_gen: u64,
    pub(super) request: TailPollRequest,
    pub(super) outcome: TailPollOutcome,
}

fn execute_tail_job(job: TailPollJob) -> TailPollResult {
    let outcome = execute_tail_poll(&job.request);
    TailPollResult {
        bid: job.bid,
        request_gen: job.request_gen,
        request: job.request,
        outcome,
    }
}

fn is_tail_job_current(
    latest_tail_gen: &Mutex<HashMap<BufferId, u64>>,
    bid: BufferId,
    request_gen: u64,
) -> bool {
    latest_tail_gen.lock().get(&bid) == Some(&request_gen)
}

fn coalesce_tail_batch(
    first: TailPollJob,
    rx: &Receiver<TailPollJob>,
    latest_tail_gen: &Mutex<HashMap<BufferId, u64>>,
) -> (Vec<TailPollJob>, usize) {
    let mut order: Vec<BufferId> = Vec::new();
    let mut by_bid: HashMap<BufferId, TailPollJob> = HashMap::new();
    let mut dropped = 0usize;

    let consider = |job: TailPollJob,
                    order: &mut Vec<BufferId>,
                    by_bid: &mut HashMap<BufferId, TailPollJob>,
                    dropped: &mut usize| {
        if !is_tail_job_current(latest_tail_gen, job.bid, job.request_gen) {
            *dropped += 1;
            return;
        }
        if let Some(existing) = by_bid.get_mut(&job.bid) {
            let keep_force = existing.request.force_verify || job.request.force_verify;
            let keep_epoch = existing.request.verify_epoch.max(job.request.verify_epoch);
            if job.request_gen >= existing.request_gen {
                *existing = job;
            }
            existing.request.force_verify = keep_force;
            existing.request.verify_epoch = keep_epoch;
            *dropped += 1;
        } else {
            order.push(job.bid);
            by_bid.insert(job.bid, job);
        }
    };

    consider(first, &mut order, &mut by_bid, &mut dropped);
    while let Ok(job) = rx.try_recv() {
        consider(job, &mut order, &mut by_bid, &mut dropped);
    }

    let mut out = Vec::with_capacity(order.len());
    for bid in order {
        if let Some(job) = by_bid.remove(&bid) {
            out.push(job);
        }
    }
    (out, dropped)
}

fn execute_syntax_job(tree_cache: &Mutex<IncrementalTreeCache>, job: &SyntaxJob) -> SyntaxResult {
    let snap = tree_cache
        .lock()
        .analyze_rope(crag_syntax::RopeAnalyzeParams {
            bid: job.bid,
            lang: job.lang,
            rope: &job.rope,
            version: job.version,
            base_version: job.base_version,
            edits: &job.edits,
            reset_tree: job.reset_tree,
        });
    SyntaxResult {
        bid: job.bid,
        input_key: job.input_key.clone(),
        request_gen: job.request_gen,
        snapshot: Arc::new(snap),
    }
}

fn validate_pushable_head(st: &crag_vcs::HeadBranchStatus) -> Result<String, String> {
    let Some(ref oid) = st.head_oid else {
        return Err("Cannot push an unborn branch with no commits.".to_string());
    };
    if st.branch.is_empty() || oid.is_empty() {
        return Err("Unable to determine current branch and HEAD commit.".to_string());
    }
    if st.detached {
        return Err(
            "Cannot push from a detached HEAD — switch to a local branch first.".to_string(),
        );
    }
    Ok(oid.clone())
}

pub(super) fn load_consistent_push_preview_with<FStatus, FOut>(
    mut read_status: FStatus,
    mut read_outgoing: FOut,
) -> Result<PushPreviewData, String>
where
    FStatus: FnMut() -> Result<crag_vcs::HeadBranchStatus, String>,
    FOut: FnMut() -> Result<crag_vcs::PushPreviewInfo, String>,
{
    let st1 = read_status()?;
    let oid1 = validate_pushable_head(&st1)?;
    let info1 = read_outgoing()?;
    let st2 = read_status()?;
    if st2.branch == st1.branch && st2.head_oid == st1.head_oid {
        return Ok(PushPreviewData {
            branch: st1.branch,
            head_oid: oid1,
            destination: info1.configured_destination,
            publish_destination: info1.publish_destination,
            has_upstream: info1.has_upstream,
            outgoing: info1.outgoing,
        });
    }
    let oid2 = validate_pushable_head(&st2)?;
    let info2 = read_outgoing()?;
    let st3 = read_status()?;
    if st3.branch == st2.branch && st3.head_oid == st2.head_oid {
        return Ok(PushPreviewData {
            branch: st2.branch,
            head_oid: oid2,
            destination: info2.configured_destination,
            publish_destination: info2.publish_destination,
            has_upstream: info2.has_upstream,
            outgoing: info2.outgoing,
        });
    }
    Err("HEAD changed while loading outgoing commits — reopen Push to retry.".to_string())
}

fn load_consistent_push_preview(git: &GitWorkspace) -> Result<PushPreviewData, String> {
    let data = load_consistent_push_preview_with(
        || git.head_branch_status_checked().map_err(|e| e.to_string()),
        || git.push_preview_info().map_err(|e| e.to_string()),
    )?;
    let (current_dest, current_has_upstream) = git
        .resolve_push_destination_with_upstream(&data.branch)
        .map_err(|e| e.to_string())?;
    let current_publish = if current_dest.is_none() {
        git.resolve_origin_publish_destination(&data.branch)
            .map_err(|e| e.to_string())?
    } else {
        None
    };
    if current_dest != data.destination
        || current_has_upstream != data.has_upstream
        || current_publish != data.publish_destination
    {
        return Err(
            "Push destination changed while loading outgoing commits — reopen Push to retry."
                .to_string(),
        );
    }
    Ok(data)
}

pub(super) fn execute_git_job(job: GitJob) -> GitResult {
    match job {
        GitJob::RefreshState {
            refresh_gen,
            repo_gen,
            git,
            filter,
            selected_idx,
            selected_oid,
            head_diff_paths,
            head_image_diff_paths,
        } => {
            let empty_snap = |repo_valid: bool| {
                GitResult::StateRefreshed(Box::new(GitStateSnapshot {
                    refresh_gen,
                    repo_gen,
                    repo_valid,
                    status_ok: false,
                    current_branch: String::new(),
                    ahead_behind: (0, 0),
                    vcs_statuses: HashMap::new(),
                    head_oid: None,
                    head_commit: None,
                    head_commit_ok: false,
                    is_merging: false,
                    is_cherry_picking: false,
                    is_reverting: false,
                    has_unresolved_conflicts: false,
                    changed_files: Vec::new(),
                    head_diff_updates: Vec::new(),
                    head_image_diff_updates: Vec::new(),
                    head_diff_staged: Vec::new(),
                    branches: None,
                    commit_graph_rows: None,
                    selected_commit_oid: None,
                    selected_commit_files: None,
                }))
            };
            if !git.is_repo_present() {
                return empty_snap(false);
            }
            let Ok(head_status) = git.head_branch_status_checked() else {
                return empty_snap(git.is_repo_present());
            };
            let wt = git.working_tree_snapshot();
            let vcs_statuses = wt.file_statuses;
            let (head_commit, head_commit_ok) = match head_status.head_oid.as_deref() {
                None => (None, true),
                Some(oid) => match git.head_commit_info_for_oid(oid) {
                    Ok(info) => (Some(info), true),
                    Err(_) => (None, false),
                },
            };
            let is_merging = git.is_merging();
            let is_cherry_picking = git.is_cherry_picking();
            let is_reverting = git.is_reverting();
            let has_unresolved_conflicts = git.has_unresolved_conflicts();
            let changed_files = wt.changed_files;
            let mut head_diff_updates = Vec::with_capacity(head_diff_paths.len());
            let mut head_diff_staged = Vec::with_capacity(head_diff_paths.len());
            for (path, diff_opts) in head_diff_paths {
                let head = git.head_file_content(&path).unwrap_or_default();
                let working = std::fs::read(&path).map_or_default(|raw| {
                    let (decoded, _) = crag_core::FileEncoding::decode_auto(&raw);
                    decoded.replace("\r\n", "\n").replace('\r', "\n")
                });
                let staged = git.staged_hunk_ids_for_diff(&path, &working, diff_opts);
                head_diff_staged.push((path.clone(), diff_opts, staged));
                head_diff_updates.push((path, head, working));
            }
            let mut head_image_diff_updates = Vec::with_capacity(head_image_diff_paths.len());
            for path in head_image_diff_paths {
                let (head_rel, head_bytes) = match git.head_file_raw_bytes_with_path(&path) {
                    Some((rel, bytes)) => (Some(rel), Some(Arc::from(bytes))),
                    None => (None, None),
                };
                let meta = std::fs::metadata(&path).ok();
                let working_exists = meta.as_ref().is_some_and(std::fs::Metadata::is_file);
                let working_len = meta.as_ref().map(std::fs::Metadata::len);
                let working_mtime = meta.as_ref().and_then(|m| m.modified().ok());
                head_image_diff_updates.push(HeadImageDiffUpdate {
                    path,
                    head_rel,
                    head_bytes,
                    working_exists,
                    working_len,
                    working_mtime,
                });
            }
            let branches = git.list_branches().ok();
            let current_branch = head_status.branch;
            let ahead_behind = head_status.ahead_behind;
            let commit_graph_rows = git.commit_graph(&filter, 250).ok();
            let target_row = commit_graph_rows.as_ref().and_then(|rows| {
                selected_oid
                    .as_deref()
                    .and_then(|oid| rows.iter().find(|r| r.oid == oid))
                    .or_else(|| rows.get(selected_idx))
                    .or_else(|| rows.first())
            });
            let selected_commit_oid = target_row.map(|r| r.oid.clone());
            let selected_commit_files =
                target_row.and_then(|row| git.commit_changed_files(&row.oid).ok());
            GitResult::StateRefreshed(Box::new(GitStateSnapshot {
                refresh_gen,
                repo_gen,
                repo_valid: true,
                status_ok: true,
                current_branch,
                ahead_behind,
                vcs_statuses,
                head_oid: head_status.head_oid,
                head_commit,
                head_commit_ok,
                is_merging,
                is_cherry_picking,
                is_reverting,
                has_unresolved_conflicts,
                changed_files,
                head_diff_updates,
                head_image_diff_updates,
                head_diff_staged,
                branches,
                commit_graph_rows,
                selected_commit_oid,
                selected_commit_files,
            }))
        }
        GitJob::PollBranch {
            refresh_gen,
            repo_gen,
            git,
        } => match git.head_branch_status_checked() {
            Ok(st) => GitResult::BranchPolled {
                refresh_gen,
                repo_gen,
                branch: st.branch,
                ahead_behind: st.ahead_behind,
                repo_valid: true,
                status_ok: true,
            },
            Err(_) => GitResult::BranchPolled {
                refresh_gen,
                repo_gen,
                branch: String::new(),
                ahead_behind: (0, 0),
                repo_valid: git.is_repo_present(),
                status_ok: false,
            },
        },
        GitJob::GutterHunks {
            refresh_gen,
            repo_gen,
            bid,
            version,
            git,
            path,
            cached_head,
            current_text,
        } => {
            let (fetched_head, head_opt) = match cached_head {
                Some(cached) => (None, cached),
                None => {
                    let fetched = git.head_file_content(&path).map(Arc::<str>::from);
                    (Some(fetched.clone()), fetched)
                }
            };
            let hunks =
                head_opt.map_or_else(Vec::new, |head| compute_gutter_hunks(&head, &current_text));
            let staged_hunk_ids = if hunks.is_empty() {
                HashSet::new()
            } else {
                git.staged_hunk_ids(&path, &current_text)
            };
            GitResult::GutterHunks {
                refresh_gen,
                repo_gen,
                bid,
                version,
                path,
                fetched_head,
                hunks: Arc::from(hunks),
                staged_hunk_ids,
            }
        }
        GitJob::DiffTabStagedHunks {
            refresh_gen,
            repo_gen,
            did,
            key,
            git,
            path,
            working_text,
        } => {
            let staged_hunk_ids = git.staged_hunk_ids_for_diff(&path, &working_text, key.diff_opts);
            GitResult::DiffTabStagedHunks {
                refresh_gen,
                repo_gen,
                did,
                key,
                staged_hunk_ids,
            }
        }
        GitJob::BlameFile {
            refresh_gen,
            repo_gen,
            buf_version,
            git,
            path,
            working_text,
        } => {
            let lines = match working_text.as_deref() {
                Some(wt) => git.blame_file_with_text(&path, wt).ok().map(Arc::from),
                None => git.blame_file(&path).ok().map(Arc::from),
            };
            GitResult::BlameLoaded {
                refresh_gen,
                repo_gen,
                buf_version,
                path,
                lines,
            }
        }
        GitJob::CommitFiles { repo_gen, git, oid } => {
            let files = git.commit_changed_files(&oid).unwrap_or_default();
            GitResult::CommitFilesLoaded {
                repo_gen,
                oid,
                files,
            }
        }
        GitJob::PushPreview {
            repo_gen,
            preview_gen,
            git,
        } => GitResult::PushPreviewLoaded {
            repo_gen,
            preview_gen,
            result: load_consistent_push_preview(&git),
        },
        GitJob::StashList { repo_gen, git } => GitResult::StashListLoaded {
            repo_gen,
            entries: git.stash_list().unwrap_or_default(),
        },
        GitJob::Commit {
            repo_gen,
            git,
            selections,
            preserve_partial_paths,
            message,
            amend,
            expected_amend_head_oid,
            also_push,
        } => GitResult::CommitFinished {
            repo_gen,
            amend,
            also_push,
            outcome: match git.commit_selected_checked(
                &selections,
                &preserve_partial_paths,
                &message,
                amend,
                expected_amend_head_oid.as_deref(),
            ) {
                Ok(oid) => CommitOutcome::Committed(oid),
                Err(VcsError::CommitIndexSyncFailed {
                    commit_oid,
                    recovery,
                    detail,
                }) => CommitOutcome::IndexSyncFailed {
                    commit_oid,
                    recovery,
                    detail,
                },
                Err(err) => CommitOutcome::Failed(err.to_string()),
            },
        },
        GitJob::Fetch { repo_gen, git } => GitResult::NetworkFinished {
            repo_gen,
            op: "Fetch",
            result: git.fetch().map_err(|e| e.to_string()),
        },
        GitJob::Pull {
            repo_gen,
            git,
            rebase,
        } => GitResult::NetworkFinished {
            repo_gen,
            op: "Pull",
            result: git.pull(rebase).map_err(|e| e.to_string()),
        },
        GitJob::Push {
            repo_gen,
            git,
            expected_branch,
            expected_head_oid,
            expected_destination,
            options,
        } => GitResult::NetworkFinished {
            repo_gen,
            op: "Push",
            result: git
                .push_checked_to_with_options(
                    expected_branch.as_deref(),
                    expected_head_oid.as_deref(),
                    expected_destination.as_ref(),
                    options,
                )
                .map_err(|e| e.to_string()),
        },
        GitJob::FilterGraph {
            repo_gen,
            filter_gen,
            git,
            filter,
            selected_idx,
            selected_oid,
        } => {
            let rows = git.commit_graph(&filter, 250).unwrap_or_default();
            let target_row = selected_oid
                .as_deref()
                .and_then(|oid| rows.iter().find(|r| r.oid == oid))
                .or_else(|| rows.get(selected_idx))
                .or_else(|| rows.first());
            let selected_commit_oid = target_row.map(|r| r.oid.clone());
            let selected_commit_files =
                target_row.and_then(|row| git.commit_changed_files(&row.oid).ok());
            GitResult::GraphFiltered {
                repo_gen,
                filter_gen,
                rows,
                selected_commit_oid,
                selected_commit_files,
            }
        }
        GitJob::LoadPathHistory {
            repo_gen,
            tab_id,
            history_gen,
            git,
            query,
            selected_oid,
        } => match git.path_history(&query) {
            Ok(page) => {
                let target_row = selected_oid
                    .as_deref()
                    .and_then(|oid| page.entries.iter().find(|e| e.commit.oid == oid))
                    .or_else(|| page.entries.first());
                let selected_commit_oid = target_row.map(|e| e.commit.oid.clone());
                let selected_commit_files =
                    target_row.and_then(|e| git.commit_changed_files(&e.commit.oid).ok());
                GitResult::PathHistoryLoaded {
                    repo_gen,
                    tab_id,
                    history_gen,
                    page,
                    selected_commit_oid,
                    selected_commit_files,
                    error: None,
                }
            }
            Err(err) => GitResult::PathHistoryLoaded {
                repo_gen,
                tab_id,
                history_gen,
                page: PathHistoryPage::default(),
                selected_commit_oid: None,
                selected_commit_files: None,
                error: Some(err.to_string()),
            },
        },
        GitJob::HistoryCommitFiles {
            repo_gen,
            tab_id,
            history_gen,
            git,
            oid,
        } => {
            let files = git.commit_changed_files(&oid).unwrap_or_default();
            GitResult::HistoryCommitFilesLoaded {
                repo_gen,
                tab_id,
                history_gen,
                oid,
                files,
            }
        }
    }
}

fn wake_ui(repaint_ctx: &Mutex<Option<egui::Context>>) {
    if let Some(ctx) = repaint_ctx.lock().as_ref() {
        ctx.request_repaint();
    }
}

/// Coalesces a batch of queued syntax jobs, keeping only the latest version per [`BufferId`]
/// while preserving first-seen buffer order and chaining contiguous incremental [`ByteEdit`]s.
fn coalesce_syntax_batch(first: SyntaxJob, rx: &Receiver<SyntaxJob>) -> (Vec<SyntaxJob>, usize) {
    let mut order: Vec<BufferId> = vec![first.bid];
    let mut by_bid: HashMap<BufferId, SyntaxJob> = HashMap::new();
    by_bid.insert(first.bid, first);
    let mut dropped = 0usize;

    while let Ok(job) = rx.try_recv() {
        if let Some(existing) = by_bid.get_mut(&job.bid) {
            if job.version > existing.version {
                if !existing.reset_tree
                    && !job.reset_tree
                    && existing.lang == job.lang
                    && existing.input_key.path == job.input_key.path
                    && existing.input_key.title == job.input_key.title
                    && existing.input_key.language_override == job.input_key.language_override
                    && job.base_version == existing.version
                {
                    existing.edits.extend(job.edits);
                    existing.version = job.version;
                    existing.rope = job.rope;
                    existing.input_key = job.input_key;
                    existing.request_gen = job.request_gen;
                } else {
                    *existing = job;
                    existing.reset_tree = true;
                    existing.edits.clear();
                }
            } else if job.version == existing.version
                && (job.request_gen > existing.request_gen
                    || job.reset_tree
                    || job.lang != existing.lang
                    || job.input_key != existing.input_key)
            {
                *existing = job;
                existing.reset_tree = true;
                existing.edits.clear();
            }
            dropped += 1;
        } else {
            order.push(job.bid);
            by_bid.insert(job.bid, job);
        }
    }

    let mut out = Vec::with_capacity(order.len());
    for bid in order {
        if let Some(job) = by_bid.remove(&bid) {
            out.push(job);
        }
    }
    (out, dropped)
}

/// Coalesces a batch of queued Git jobs so superseded refreshes, branch polls, and older
/// buffer gutter diffs are skipped without doing redundant `git` CLI work.
fn coalesce_git_batch(first: GitJob, rx: &Receiver<GitJob>) -> (Vec<GitJob>, usize) {
    let mut raw = vec![first];
    while let Ok(job) = rx.try_recv() {
        raw.push(job);
    }

    let total_in = raw.len();
    let mut latest_refresh: Option<GitJob> = None;
    let mut latest_branch_poll: Option<GitJob> = None;
    let mut gutter_order: Vec<BufferId> = Vec::new();
    let mut gutters: HashMap<BufferId, GitJob> = HashMap::new();
    let mut diff_staged_order: Vec<DiffTabId> = Vec::new();
    let mut diff_staged: HashMap<DiffTabId, GitJob> = HashMap::new();
    let mut blame_order: Vec<PathBuf> = Vec::new();
    let mut blames: HashMap<PathBuf, GitJob> = HashMap::new();
    let mut latest_commit_files: Option<GitJob> = None;
    let mut latest_push_preview: Option<GitJob> = None;
    let mut latest_stash_list: Option<GitJob> = None;
    let mut latest_filter_graph: Option<GitJob> = None;
    let mut history_order: Vec<u64> = Vec::new();
    let mut histories: HashMap<u64, GitJob> = HashMap::new();
    let mut history_files_order: Vec<u64> = Vec::new();
    let mut history_files: HashMap<u64, GitJob> = HashMap::new();
    let mut ordered_mutations: Vec<GitJob> = Vec::new();

    for job in raw {
        match job {
            GitJob::RefreshState { .. } => latest_refresh = Some(job),
            GitJob::PollBranch { .. } => latest_branch_poll = Some(job),
            GitJob::GutterHunks { bid, version, .. } => {
                if let Some(existing) = gutters.get_mut(&bid) {
                    let prev_ver = match existing {
                        GitJob::GutterHunks { version: v, .. } => *v,
                        _ => 0,
                    };
                    if version >= prev_ver {
                        *existing = job;
                    }
                } else {
                    gutter_order.push(bid);
                    gutters.insert(bid, job);
                }
            }
            GitJob::DiffTabStagedHunks { did, .. } => {
                if let Some(existing) = diff_staged.get_mut(&did) {
                    *existing = job;
                } else {
                    diff_staged_order.push(did);
                    diff_staged.insert(did, job);
                }
            }
            GitJob::BlameFile { ref path, .. } => {
                if let Some(existing) = blames.get_mut(path) {
                    *existing = job;
                } else {
                    blame_order.push(path.clone());
                    blames.insert(path.clone(), job);
                }
            }
            GitJob::CommitFiles { .. } => latest_commit_files = Some(job),
            GitJob::PushPreview { .. } => latest_push_preview = Some(job),
            GitJob::StashList { .. } => latest_stash_list = Some(job),
            GitJob::FilterGraph { .. } => latest_filter_graph = Some(job),
            GitJob::LoadPathHistory {
                tab_id,
                history_gen,
                ..
            } => {
                if let Some(existing) = histories.get_mut(&tab_id) {
                    let prev_gen = match existing {
                        GitJob::LoadPathHistory { history_gen: g, .. } => *g,
                        _ => 0,
                    };
                    if history_gen >= prev_gen {
                        *existing = job;
                    }
                } else {
                    history_order.push(tab_id);
                    histories.insert(tab_id, job);
                }
            }
            GitJob::HistoryCommitFiles {
                tab_id,
                history_gen,
                ..
            } => {
                if let Some(existing) = history_files.get_mut(&tab_id) {
                    let prev_gen = match existing {
                        GitJob::HistoryCommitFiles { history_gen: g, .. } => *g,
                        _ => 0,
                    };
                    if history_gen >= prev_gen {
                        *existing = job;
                    }
                } else {
                    history_files_order.push(tab_id);
                    history_files.insert(tab_id, job);
                }
            }
            GitJob::Commit { .. }
            | GitJob::Fetch { .. }
            | GitJob::Pull { .. }
            | GitJob::Push { .. } => ordered_mutations.push(job),
        }
    }

    let mut out = Vec::new();
    out.extend(ordered_mutations);
    if let Some(refresh) = latest_refresh {
        // A full RefreshState already computes the current branch, so drop any redundant PollBranch.
        out.push(refresh);
    } else if let Some(poll) = latest_branch_poll {
        out.push(poll);
    }
    if let Some(filter_job) = latest_filter_graph {
        out.push(filter_job);
    }
    for tab_id in history_order {
        if let Some(job) = histories.remove(&tab_id) {
            out.push(job);
        }
    }
    for tab_id in history_files_order {
        if let Some(job) = history_files.remove(&tab_id) {
            out.push(job);
        }
    }
    for bid in gutter_order {
        if let Some(job) = gutters.remove(&bid) {
            out.push(job);
        }
    }
    for did in diff_staged_order {
        if let Some(job) = diff_staged.remove(&did) {
            out.push(job);
        }
    }
    for path in blame_order {
        if let Some(job) = blames.remove(&path) {
            out.push(job);
        }
    }
    if let Some(job) = latest_commit_files {
        out.push(job);
    }
    if let Some(job) = latest_push_preview {
        out.push(job);
    }
    if let Some(job) = latest_stash_list {
        out.push(job);
    }

    let dropped = total_in.saturating_sub(out.len());
    (out, dropped)
}

struct SyntaxWorkerHandle {
    tx: Option<Sender<SyntaxJob>>,
    rx: Receiver<SyntaxResult>,
    in_flight: Arc<AtomicUsize>,
    join: Option<JoinHandle<()>>,
}

impl SyntaxWorkerHandle {
    fn spawn(
        repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
        tree_cache: Arc<Mutex<IncrementalTreeCache>>,
    ) -> Self {
        let (job_tx, job_rx) = unbounded::<SyntaxJob>();
        let (res_tx, res_rx) = unbounded::<SyntaxResult>();
        let in_flight = Arc::new(AtomicUsize::new(0));
        let in_flight_bg = Arc::clone(&in_flight);

        let join = thread::Builder::new()
            .name("textcrag-syntax-worker".into())
            .spawn(move || {
                while let Ok(first) = job_rx.recv() {
                    let (batch, dropped) = coalesce_syntax_batch(first, &job_rx);
                    if dropped > 0 {
                        in_flight_bg.fetch_sub(dropped, Ordering::AcqRel);
                    }
                    for job in batch {
                        let res = execute_syntax_job(&tree_cache, &job);
                        let _ = res_tx.send(res);
                        in_flight_bg.fetch_sub(1, Ordering::AcqRel);
                        wake_ui(&repaint_ctx);
                    }
                }
            })
            .ok();

        Self {
            tx: Some(job_tx),
            rx: res_rx,
            in_flight,
            join,
        }
    }

    fn send(&self, job: SyntaxJob) {
        if let Some(ref tx) = self.tx {
            self.in_flight.fetch_add(1, Ordering::AcqRel);
            if tx.send(job).is_err() {
                self.in_flight.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }
}

impl Drop for SyntaxWorkerHandle {
    fn drop(&mut self) {
        drop(self.tx.take());
        if cfg!(test) {
            if let Some(handle) = self.join.take() {
                let _ = handle.join();
            }
        }
    }
}

struct GitWorkerHandle {
    tx: Option<Sender<GitJob>>,
    rx: Receiver<GitResult>,
    in_flight: Arc<AtomicUsize>,
    commit_in_flight: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl GitWorkerHandle {
    fn spawn(repaint_ctx: Arc<Mutex<Option<egui::Context>>>) -> Self {
        let (job_tx, job_rx) = unbounded::<GitJob>();
        let (res_tx, res_rx) = unbounded::<GitResult>();
        let in_flight = Arc::new(AtomicUsize::new(0));
        let in_flight_bg = Arc::clone(&in_flight);
        let commit_in_flight = Arc::new(AtomicBool::new(false));
        let commit_in_flight_bg = Arc::clone(&commit_in_flight);

        let join = thread::Builder::new()
            .name("textcrag-git-worker".into())
            .spawn(move || {
                while let Ok(first) = job_rx.recv() {
                    let (batch, dropped) = coalesce_git_batch(first, &job_rx);
                    if dropped > 0 {
                        in_flight_bg.fetch_sub(dropped, Ordering::AcqRel);
                    }
                    for job in batch {
                        let is_commit = matches!(job, GitJob::Commit { .. });
                        // Note: root Cargo.toml sets `panic = "abort"` in `[profile.release]`.
                        // `catch_unwind` provides defense-in-depth under unwind profiles
                        // (dev/test), while channel-disconnect recovery handles worker
                        // unavailability/termination across all profiles.
                        let outcome =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                execute_git_job(job)
                            }));
                        match outcome {
                            Ok(res) => {
                                // Publish the result BEFORE reporting the worker idle so
                                // `wait_until_idle()` callers cannot observe an empty channel.
                                let _ = res_tx.send(res);
                                if is_commit {
                                    commit_in_flight_bg.store(false, Ordering::Release);
                                }
                                in_flight_bg.fetch_sub(1, Ordering::AcqRel);
                                wake_ui(&repaint_ctx);
                            }
                            Err(_) => {
                                drop(res_tx);
                                if is_commit {
                                    commit_in_flight_bg.store(false, Ordering::Release);
                                }
                                in_flight_bg.fetch_sub(1, Ordering::AcqRel);
                                wake_ui(&repaint_ctx);
                                return;
                            }
                        }
                    }
                }
            })
            .ok();

        let tx = join.is_some().then_some(job_tx);
        Self {
            tx,
            rx: res_rx,
            in_flight,
            commit_in_flight,
            join,
        }
    }

    fn send(&self, job: GitJob) -> Result<(), Box<GitJob>> {
        if let Some(ref tx) = self.tx {
            let is_commit = matches!(job, GitJob::Commit { .. });
            if is_commit {
                self.commit_in_flight.store(true, Ordering::Release);
            }
            self.in_flight.fetch_add(1, Ordering::AcqRel);
            if let Err(err) = tx.send(job) {
                if is_commit {
                    self.commit_in_flight.store(false, Ordering::Release);
                }
                self.in_flight.fetch_sub(1, Ordering::AcqRel);
                return Err(Box::new(err.0));
            }
            return Ok(());
        }
        Err(Box::new(job))
    }
}

impl Drop for GitWorkerHandle {
    fn drop(&mut self) {
        drop(self.tx.take());
        if cfg!(test) || self.commit_in_flight.load(Ordering::Acquire) {
            if let Some(handle) = self.join.take() {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(test)]
type TailExecHook = Arc<dyn Fn(&TailPollJob) + Send + Sync>;

struct TailWorkerHandle {
    tx: Option<Sender<TailPollJob>>,
    rx: Receiver<TailPollResult>,
    in_flight: Arc<AtomicUsize>,
    join: Option<JoinHandle<()>>,
}

impl TailWorkerHandle {
    fn spawn(
        repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
        latest_tail_gen: Arc<Mutex<HashMap<BufferId, u64>>>,
        #[cfg(test)] exec_hook: Arc<Mutex<Option<TailExecHook>>>,
    ) -> Self {
        let (job_tx, job_rx) = unbounded::<TailPollJob>();
        let (res_tx, res_rx) = unbounded::<TailPollResult>();
        let in_flight = Arc::new(AtomicUsize::new(0));
        let in_flight_bg = Arc::clone(&in_flight);

        let join = thread::Builder::new()
            .name("textcrag-tail-worker".into())
            .spawn(move || {
                while let Ok(first) = job_rx.recv() {
                    let (batch, dropped) = coalesce_tail_batch(first, &job_rx, &latest_tail_gen);
                    if dropped > 0 {
                        in_flight_bg.fetch_sub(dropped, Ordering::AcqRel);
                    }
                    for job in batch {
                        if !is_tail_job_current(&latest_tail_gen, job.bid, job.request_gen) {
                            in_flight_bg.fetch_sub(1, Ordering::AcqRel);
                            continue;
                        }
                        #[cfg(test)]
                        {
                            let hook = exec_hook.lock().clone();
                            if let Some(h) = hook {
                                h(&job);
                            }
                        }
                        let res = execute_tail_job(job);
                        let _ = res_tx.send(res);
                        in_flight_bg.fetch_sub(1, Ordering::AcqRel);
                        wake_ui(&repaint_ctx);
                    }
                }
            })
            .ok();

        Self {
            tx: Some(job_tx),
            rx: res_rx,
            in_flight,
            join,
        }
    }

    fn send(&self, job: TailPollJob) {
        if let Some(ref tx) = self.tx {
            self.in_flight.fetch_add(1, Ordering::AcqRel);
            if tx.send(job).is_err() {
                self.in_flight.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }
}

impl Drop for TailWorkerHandle {
    fn drop(&mut self) {
        drop(self.tx.take());
        if cfg!(test) {
            if let Some(handle) = self.join.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Logical target of an off-thread image decode request (used for coalescing superseded jobs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ImageDecodeTarget {
    Buffer(BufferId),
    DiffSide { did: DiffTabId, is_right: bool },
    MarkdownAsset(u64),
}

/// Input bytes or disk path decoded off the UI thread.
#[derive(Debug, Clone)]
pub(super) enum ImageDecodeSource {
    DiskPath {
        path: PathBuf,
        svg_raster_max_side: u32,
        initial_ppp: f32,
    },
    ContainedDiskPath {
        path: PathBuf,
        allowed_roots: Vec<PathBuf>,
        svg_raster_max_side: u32,
        initial_ppp: f32,
    },
    RawBytes {
        bytes: Arc<[u8]>,
        path_hint: Option<PathBuf>,
        format_hint: Option<ImageFormatKind>,
        svg_raster_max_side: u32,
        initial_ppp: f32,
        allow_disk_resources: bool,
    },
    SvgText {
        text: Arc<str>,
        resources_dir: Option<PathBuf>,
        raster_max_side: u32,
        initial_ppp: f32,
    },
}

/// Background image decode request.
#[derive(Debug, Clone)]
pub(super) struct ImageDecodeJob {
    pub(super) target: ImageDecodeTarget,
    pub(super) request_gen: u64,
    pub(super) buffer_key: Option<BufferImageKey>,
    pub(super) diff_generation: u64,
    pub(super) source: ImageDecodeSource,
    pub(super) load_system_fonts: bool,
}

/// Completed image decode result delivered back to the UI thread.
#[derive(Debug)]
pub(super) struct ImageDecodeResult {
    pub(super) target: ImageDecodeTarget,
    pub(super) request_gen: u64,
    pub(super) buffer_key: Option<BufferImageKey>,
    pub(super) diff_generation: u64,
    pub(super) outcome: Result<Arc<DecodedImageAsset>, String>,
}

fn execute_image_decode_job(job: ImageDecodeJob) -> ImageDecodeResult {
    let decoded = match job.source {
        ImageDecodeSource::DiskPath {
            path,
            svg_raster_max_side,
            initial_ppp,
        } => decode_image_from_path(
            &path,
            svg_raster_max_side,
            initial_ppp,
            job.load_system_fonts,
        ),
        ImageDecodeSource::ContainedDiskPath {
            path,
            allowed_roots,
            svg_raster_max_side,
            initial_ppp,
        } => decode_contained_image_from_path(
            &path,
            &allowed_roots,
            svg_raster_max_side,
            initial_ppp,
            job.load_system_fonts,
        ),
        ImageDecodeSource::RawBytes {
            bytes,
            path_hint,
            format_hint,
            svg_raster_max_side,
            initial_ppp,
            allow_disk_resources,
        } => decode_image_bytes(
            &bytes,
            path_hint.as_deref(),
            format_hint,
            svg_raster_max_side,
            initial_ppp,
            allow_disk_resources,
            job.load_system_fonts,
        ),
        ImageDecodeSource::SvgText {
            text,
            resources_dir,
            raster_max_side,
            initial_ppp,
        } => decode_svg_bytes(
            text.as_bytes(),
            resources_dir.as_deref(),
            raster_max_side,
            initial_ppp,
            job.load_system_fonts,
        ),
    };
    ImageDecodeResult {
        target: job.target,
        request_gen: job.request_gen,
        buffer_key: job.buffer_key,
        diff_generation: job.diff_generation,
        outcome: decoded.map(Arc::new),
    }
}

struct ImageWorkerHandle {
    tx: Option<Sender<ImageDecodeJob>>,
    rx: Receiver<ImageDecodeResult>,
    in_flight: Arc<AtomicUsize>,
    join: Option<JoinHandle<()>>,
}

impl ImageWorkerHandle {
    fn spawn(repaint_ctx: Arc<Mutex<Option<egui::Context>>>) -> Self {
        let (job_tx, job_rx) = unbounded::<ImageDecodeJob>();
        let (res_tx, res_rx) = unbounded::<ImageDecodeResult>();
        let in_flight = Arc::new(AtomicUsize::new(0));
        let in_flight_bg = Arc::clone(&in_flight);

        let join = thread::Builder::new()
            .name("textcrag-image-worker".into())
            .spawn(move || {
                while let Ok(first) = job_rx.recv() {
                    let mut latest_by_target: HashMap<ImageDecodeTarget, ImageDecodeJob> =
                        HashMap::new();
                    let mut order: Vec<ImageDecodeTarget> = Vec::new();
                    let mut dropped = 0usize;
                    let mut push_job = |job: ImageDecodeJob| {
                        let target = job.target;
                        if latest_by_target.insert(target, job).is_some() {
                            dropped += 1;
                        } else {
                            order.push(target);
                        }
                    };
                    push_job(first);
                    while let Ok(next) = job_rx.try_recv() {
                        push_job(next);
                    }
                    if dropped > 0 {
                        in_flight_bg.fetch_sub(dropped, Ordering::AcqRel);
                    }
                    for target in order {
                        if let Some(job) = latest_by_target.remove(&target) {
                            let res = execute_image_decode_job(job);
                            let _ = res_tx.send(res);
                            in_flight_bg.fetch_sub(1, Ordering::AcqRel);
                            wake_ui(&repaint_ctx);
                        }
                    }
                }
            })
            .ok();

        Self {
            tx: Some(job_tx),
            rx: res_rx,
            in_flight,
            join,
        }
    }

    fn send(&self, job: ImageDecodeJob) {
        if let Some(ref tx) = self.tx {
            self.in_flight.fetch_add(1, Ordering::AcqRel);
            if tx.send(job).is_err() {
                self.in_flight.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }
}

impl Drop for ImageWorkerHandle {
    fn drop(&mut self) {
        drop(self.tx.take());
        if cfg!(test) {
            if let Some(handle) = self.join.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Manages background syntax, Git, Follow Tail, and image-decode worker threads,
/// request deduplication, and generation guards for [`super::TextCragApp`].
pub(crate) struct BackgroundWorkers {
    sync_mode: bool,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    tree_cache: Arc<Mutex<IncrementalTreeCache>>,
    syntax: Option<SyntaxWorkerHandle>,
    git: Option<GitWorkerHandle>,
    tail: Option<TailWorkerHandle>,
    image: Option<ImageWorkerHandle>,
    pending_image: HashMap<ImageDecodeTarget, (u64, Option<BufferImageKey>)>,
    latest_image_gen: HashMap<ImageDecodeTarget, u64>,
    next_image_gen: u64,
    pending_syntax: HashMap<BufferId, (u64, SyntaxInputKey)>,
    latest_syntax_gen: HashMap<BufferId, u64>,
    next_syntax_gen: u64,
    #[cfg(test)]
    hold_syntax_jobs: bool,
    #[cfg(test)]
    held_syntax_jobs: Vec<SyntaxJob>,
    #[cfg(test)]
    injected_syntax_results: Vec<SyntaxResult>,
    pending_tail: HashMap<BufferId, u64>,
    latest_tail_gen: Arc<Mutex<HashMap<BufferId, u64>>>,
    next_tail_gen: u64,
    #[cfg(test)]
    hold_tail_jobs: bool,
    #[cfg(test)]
    held_tail_jobs: Vec<TailPollJob>,
    #[cfg(test)]
    held_tail_outstanding: HashSet<(BufferId, u64)>,
    #[cfg(test)]
    injected_tail_results: Vec<TailPollResult>,
    #[cfg(test)]
    tail_exec_hook: Arc<Mutex<Option<TailExecHook>>>,
    pending_gutter: HashMap<BufferId, u64>,
    pending_diff_staged: HashMap<DiffTabId, (u64, StagedHunkKey)>,
    pending_blame: HashMap<PathBuf, (u64, u64)>,
    branch_poll_in_flight: bool,
    #[cfg(test)]
    branch_poll_submissions: usize,
    git_refresh_gen: u64,
    git_repo_gen: u64,
    git_filter_gen: u64,
    git_refresh_in_flight: bool,
    commit_pending: bool,
    network_in_flight_count: usize,
    network_in_flight_meta: Option<(u64, String)>,
    pending_git_results: Vec<GitResult>,
    #[cfg(test)]
    fail_git_respawn_for_test: bool,
}

impl BackgroundWorkers {
    pub(super) fn new(sync_mode: bool) -> Self {
        Self {
            sync_mode,
            repaint_ctx: Arc::new(Mutex::new(None)),
            tree_cache: Arc::new(Mutex::new(IncrementalTreeCache::new())),
            syntax: None,
            git: None,
            tail: None,
            image: None,
            pending_image: HashMap::new(),
            latest_image_gen: HashMap::new(),
            next_image_gen: 1,
            pending_syntax: HashMap::new(),
            latest_syntax_gen: HashMap::new(),
            next_syntax_gen: 1,
            #[cfg(test)]
            hold_syntax_jobs: false,
            #[cfg(test)]
            held_syntax_jobs: Vec::new(),
            #[cfg(test)]
            injected_syntax_results: Vec::new(),
            pending_tail: HashMap::new(),
            latest_tail_gen: Arc::new(Mutex::new(HashMap::new())),
            next_tail_gen: 1,
            #[cfg(test)]
            hold_tail_jobs: false,
            #[cfg(test)]
            held_tail_jobs: Vec::new(),
            #[cfg(test)]
            held_tail_outstanding: HashSet::new(),
            #[cfg(test)]
            injected_tail_results: Vec::new(),
            #[cfg(test)]
            tail_exec_hook: Arc::new(Mutex::new(None)),
            pending_gutter: HashMap::new(),
            pending_diff_staged: HashMap::new(),
            pending_blame: HashMap::new(),
            branch_poll_in_flight: false,
            #[cfg(test)]
            branch_poll_submissions: 0,
            git_refresh_gen: 1,
            git_repo_gen: 1,
            git_filter_gen: 1,
            git_refresh_in_flight: false,
            commit_pending: false,
            network_in_flight_count: 0,
            network_in_flight_meta: None,
            pending_git_results: Vec::new(),
            #[cfg(test)]
            fail_git_respawn_for_test: false,
        }
    }

    pub(super) fn is_sync_mode(&self) -> bool {
        self.sync_mode
    }

    /// Switches between synchronous test execution and live background OS threads.
    #[cfg(test)]
    pub(crate) fn set_sync_mode(&mut self, sync_mode: bool) {
        self.sync_mode = sync_mode;
        if sync_mode {
            self.syntax = None;
            self.git = None;
            self.pending_git_results.clear();
            self.tail = None;
            self.image = None;
            self.pending_image.clear();
            self.latest_image_gen.clear();
            self.pending_syntax.clear();
            self.pending_tail.clear();
            self.held_tail_outstanding.clear();
            self.pending_gutter.clear();
            self.pending_diff_staged.clear();
            self.pending_blame.clear();
            self.branch_poll_in_flight = false;
            self.git_refresh_in_flight = false;
            self.commit_pending = false;
            self.network_in_flight_count = 0;
            self.network_in_flight_meta = None;
            self.fail_git_respawn_for_test = false;
        }
    }

    /// Registers the active `egui::Context` once so background workers can wake idle frames.
    pub(super) fn register_repaint_ctx(&self, ctx: &egui::Context) {
        let mut guard = self.repaint_ctx.lock();
        if guard.is_none() {
            *guard = Some(ctx.clone());
        }
    }

    pub(super) fn git_refresh_gen(&self) -> u64 {
        self.git_refresh_gen
    }

    pub(super) fn git_repo_gen(&self) -> u64 {
        self.git_repo_gen
    }

    pub(super) fn git_filter_gen(&self) -> u64 {
        self.git_filter_gen
    }

    pub(super) fn bump_git_filter_gen(&mut self) -> u64 {
        self.git_filter_gen = self.git_filter_gen.wrapping_add(1);
        self.git_filter_gen
    }

    pub(super) fn bump_git_refresh_gen(&mut self) -> u64 {
        self.git_refresh_gen = self.git_refresh_gen.wrapping_add(1);
        self.pending_gutter.clear();
        self.pending_diff_staged.clear();
        self.pending_blame.clear();
        self.git_refresh_gen
    }

    pub(super) fn bump_git_repo_gen(&mut self) -> u64 {
        self.git_repo_gen = self.git_repo_gen.wrapping_add(1);
        self.git_refresh_gen = self.git_refresh_gen.wrapping_add(1);
        self.pending_gutter.clear();
        self.pending_diff_staged.clear();
        self.pending_blame.clear();
        self.branch_poll_in_flight = false;
        self.git_refresh_in_flight = false;
        self.git_repo_gen
    }

    fn alloc_syntax_gen_for(&mut self, bid: BufferId) -> u64 {
        let gen = self.next_syntax_gen;
        self.next_syntax_gen = self.next_syntax_gen.wrapping_add(1).max(1);
        self.latest_syntax_gen.insert(bid, gen);
        gen
    }

    pub(super) fn is_syntax_pending_for(&self, bid: BufferId, buf: &TextBuffer) -> bool {
        self.pending_syntax
            .get(&bid)
            .is_some_and(|(_, key)| key.matches_buffer(buf))
    }

    pub(super) fn is_latest_syntax_result(&self, bid: BufferId, request_gen: u64) -> bool {
        self.latest_syntax_gen
            .get(&bid)
            .is_none_or(|&latest| latest == request_gen)
            && self
                .pending_syntax
                .get(&bid)
                .is_none_or(|(pending_gen, _)| *pending_gen == request_gen)
    }

    pub(super) fn clear_syntax_pending(&mut self, bid: BufferId) {
        self.pending_syntax.remove(&bid);
        let _ = self.alloc_syntax_gen_for(bid);
    }

    pub(super) fn clear_all_syntax_pending(&mut self) {
        self.pending_syntax.clear();
        let bids: Vec<BufferId> = self.latest_syntax_gen.keys().copied().collect();
        for bid in bids {
            let _ = self.alloc_syntax_gen_for(bid);
        }
    }

    pub(super) fn remove_syntax_tree(&self, bid: BufferId) {
        self.tree_cache.lock().remove(bid);
    }

    pub(super) fn clear_syntax_trees(&self) {
        self.tree_cache.lock().clear();
    }

    pub(super) fn execute_syntax_job_sync(&mut self, mut job: SyntaxJob) -> SyntaxResult {
        let gen = self.alloc_syntax_gen_for(job.bid);
        job.request_gen = gen;
        self.pending_syntax.remove(&job.bid);
        execute_syntax_job(&self.tree_cache, &job)
    }

    #[cfg(test)]
    pub(super) fn set_hold_syntax_jobs(&mut self, hold: bool) {
        self.hold_syntax_jobs = hold;
    }

    #[cfg(test)]
    pub(super) fn take_held_syntax_jobs(&mut self) -> Vec<SyntaxJob> {
        std::mem::take(&mut self.held_syntax_jobs)
    }

    #[cfg(test)]
    pub(super) fn execute_held_syntax_job(&self, job: &SyntaxJob) -> SyntaxResult {
        execute_syntax_job(&self.tree_cache, job)
    }

    #[cfg(test)]
    pub(super) fn enqueue_syntax_result_for_test(&mut self, res: SyntaxResult) {
        self.injected_syntax_results.push(res);
    }

    fn alloc_tail_gen_for(&mut self, bid: BufferId) -> u64 {
        let gen = self.next_tail_gen;
        self.next_tail_gen = self.next_tail_gen.wrapping_add(1).max(1);
        self.latest_tail_gen.lock().insert(bid, gen);
        gen
    }

    pub(super) fn outstanding_tail_jobs(&self) -> usize {
        let worker_in_flight = self
            .tail
            .as_ref()
            .map_or(0, |w| w.in_flight.load(Ordering::Acquire));
        #[cfg(test)]
        let held_in_flight = self.held_tail_outstanding.len();
        #[cfg(not(test))]
        let held_in_flight = 0;
        worker_in_flight
            .saturating_add(held_in_flight)
            .max(self.pending_tail.len())
    }

    pub(super) fn can_submit_tail(&self, bid: BufferId) -> bool {
        if self.sync_mode {
            return true;
        }
        !self.pending_tail.contains_key(&bid)
            && self.outstanding_tail_jobs() < MAX_IN_FLIGHT_TAIL_JOBS
    }

    pub(super) fn is_latest_tail_result(&self, bid: BufferId, request_gen: u64) -> bool {
        self.latest_tail_gen.lock().get(&bid) == Some(&request_gen)
            && self
                .pending_tail
                .get(&bid)
                .is_none_or(|&pending_gen| pending_gen == request_gen)
    }

    pub(super) fn clear_tail_pending(&mut self, bid: BufferId) {
        self.pending_tail.remove(&bid);
        let _ = self.alloc_tail_gen_for(bid);
    }

    pub(super) fn remove_tail_buffer(&mut self, bid: BufferId) {
        self.pending_tail.remove(&bid);
        self.latest_tail_gen.lock().remove(&bid);
    }

    #[cfg(test)]
    pub(super) fn set_hold_tail_jobs(&mut self, hold: bool) {
        self.hold_tail_jobs = hold;
    }

    #[cfg(test)]
    pub(super) fn set_tail_exec_hook(&self, hook: Option<TailExecHook>) {
        *self.tail_exec_hook.lock() = hook;
    }

    #[cfg(test)]
    pub(super) fn take_held_tail_jobs(&mut self) -> Vec<TailPollJob> {
        std::mem::take(&mut self.held_tail_jobs)
    }

    #[cfg(test)]
    pub(super) fn execute_held_tail_job(job: TailPollJob) -> TailPollResult {
        execute_tail_job(job)
    }

    #[cfg(test)]
    pub(super) fn enqueue_tail_result_for_test(&mut self, res: TailPollResult) {
        self.injected_tail_results.push(res);
    }

    #[cfg(test)]
    pub(super) fn pending_tail_count(&self) -> usize {
        self.pending_tail.len()
    }

    pub(super) fn is_gutter_pending(&self, bid: BufferId, version: u64) -> bool {
        self.pending_gutter.get(&bid) == Some(&version)
    }

    pub(super) fn clear_gutter_pending(&mut self, bid: BufferId) {
        self.pending_gutter.remove(&bid);
    }

    pub(super) fn is_diff_staged_pending(&self, did: DiffTabId, key: StagedHunkKey) -> bool {
        self.pending_diff_staged.get(&did) == Some(&(self.git_refresh_gen, key))
    }

    pub(super) fn retain_diff_staged_pending(&mut self, mut keep: impl FnMut(DiffTabId) -> bool) {
        self.pending_diff_staged.retain(|&did, _| keep(did));
    }

    pub(super) fn is_blame_pending(&self, path: &Path, refresh_gen: u64, buf_version: u64) -> bool {
        self.pending_blame.get(path) == Some(&(refresh_gen, buf_version))
    }

    pub(super) fn is_branch_poll_in_flight(&self) -> bool {
        self.branch_poll_in_flight
    }

    #[cfg(test)]
    pub(super) fn branch_poll_submissions(&self) -> usize {
        self.branch_poll_submissions
    }

    pub(super) fn is_git_refresh_in_flight(&self) -> bool {
        self.git_refresh_in_flight
    }

    pub(super) fn is_commit_in_flight(&self) -> bool {
        self.commit_pending
    }

    pub(crate) fn is_git_network_in_flight(&self) -> bool {
        self.network_in_flight_count > 0
    }

    /// Returns the user-facing busy tooltip note when a Git network operation is running,
    /// naming the originating repository when the user has since switched to another repo.
    pub(crate) fn git_network_busy_note(&self) -> Option<String> {
        if !self.is_git_network_in_flight() {
            return None;
        }
        if let Some((origin_gen, ref repo_name)) = self.network_in_flight_meta {
            if origin_gen != self.git_repo_gen && !repo_name.is_empty() {
                return Some(format!("Git network operation in progress ({repo_name})"));
            }
        }
        Some("Git network operation in progress".to_string())
    }

    #[cfg(test)]
    pub(crate) fn set_git_network_in_flight_for_test(&mut self, active: bool) {
        self.network_in_flight_count = usize::from(active);
        if !active {
            self.network_in_flight_meta = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn set_branch_poll_in_flight_for_test(&mut self, active: bool) {
        self.branch_poll_in_flight = active;
    }

    #[cfg(test)]
    pub(crate) fn set_git_network_in_flight_origin_for_test(
        &mut self,
        repo_gen: u64,
        repo_name: impl Into<String>,
    ) {
        self.network_in_flight_count = 1;
        self.network_in_flight_meta = Some((repo_gen, repo_name.into()));
    }

    #[cfg(test)]
    pub(crate) fn break_git_worker_channel_for_test(&mut self, fail_respawn: bool) {
        self.fail_git_respawn_for_test = fail_respawn;
        let (_, rx) = unbounded::<GitResult>();
        self.git = Some(GitWorkerHandle {
            tx: None,
            rx,
            in_flight: Arc::new(AtomicUsize::new(0)),
            commit_in_flight: Arc::new(AtomicBool::new(false)),
            join: None,
        });
    }

    #[cfg(test)]
    pub(crate) fn simulate_post_submit_git_worker_crash_for_test(&mut self) {
        self.fail_git_respawn_for_test = false;
        let (_, rx) = unbounded::<GitResult>();
        self.git = Some(GitWorkerHandle {
            tx: None,
            rx,
            in_flight: Arc::new(AtomicUsize::new(0)),
            commit_in_flight: Arc::new(AtomicBool::new(false)),
            join: None,
        });
    }

    fn spawn_git_worker(&self) -> GitWorkerHandle {
        #[cfg(test)]
        if self.fail_git_respawn_for_test {
            let (_, rx) = unbounded::<GitResult>();
            return GitWorkerHandle {
                tx: None,
                rx,
                in_flight: Arc::new(AtomicUsize::new(0)),
                commit_in_flight: Arc::new(AtomicBool::new(false)),
                join: None,
            };
        }
        GitWorkerHandle::spawn(Arc::clone(&self.repaint_ctx))
    }

    #[cfg(test)]
    pub(super) fn is_busy(&self) -> bool {
        let syn_busy = self
            .syntax
            .as_ref()
            .is_some_and(|w| w.in_flight.load(Ordering::Acquire) > 0);
        let git_busy = self
            .git
            .as_ref()
            .is_some_and(|w| w.in_flight.load(Ordering::Acquire) > 0);
        let tail_busy = self
            .tail
            .as_ref()
            .is_some_and(|w| w.in_flight.load(Ordering::Acquire) > 0);
        let img_busy = self
            .image
            .as_ref()
            .is_some_and(|w| w.in_flight.load(Ordering::Acquire) > 0);
        syn_busy || git_busy || tail_busy || img_busy
    }

    fn alloc_image_gen_for(&mut self, target: ImageDecodeTarget) -> u64 {
        let gen = self.next_image_gen;
        self.next_image_gen = self.next_image_gen.wrapping_add(1).max(1);
        self.latest_image_gen.insert(target, gen);
        gen
    }

    pub(super) fn is_latest_image_result(
        &self,
        target: ImageDecodeTarget,
        request_gen: u64,
    ) -> bool {
        self.latest_image_gen.get(&target) == Some(&request_gen)
    }

    pub(super) fn is_image_pending(&self, target: ImageDecodeTarget) -> bool {
        self.pending_image.contains_key(&target)
    }

    pub(super) fn is_image_pending_with_key(
        &self,
        target: ImageDecodeTarget,
        key: &BufferImageKey,
    ) -> bool {
        self.pending_image
            .get(&target)
            .is_some_and(|(_, k)| k.as_ref() == Some(key))
    }

    #[cfg(test)]
    pub(crate) fn latest_image_gen_len(&self) -> usize {
        self.latest_image_gen.len()
    }

    /// Removes generation and pending tracking for a retired image decode target so evicted
    /// or invalidated slots never leak memory in `latest_image_gen`.
    pub(crate) fn retire_image_target(&mut self, target: ImageDecodeTarget) {
        self.pending_image.remove(&target);
        self.latest_image_gen.remove(&target);
    }

    pub(super) fn clear_image_pending_for_buffer(&mut self, bid: BufferId) {
        self.retire_image_target(ImageDecodeTarget::Buffer(bid));
    }

    pub(super) fn clear_image_pending_for_diff(&mut self, did: DiffTabId) {
        for is_right in [false, true] {
            self.retire_image_target(ImageDecodeTarget::DiffSide { did, is_right });
        }
    }

    pub(super) fn clear_all_image_pending(&mut self) {
        self.pending_image.clear();
        self.latest_image_gen.clear();
    }

    pub(super) fn submit_image_decode(
        &mut self,
        mut job: ImageDecodeJob,
    ) -> Option<ImageDecodeResult> {
        let target = job.target;
        let gen = self.alloc_image_gen_for(target);
        job.request_gen = gen;
        if self.sync_mode {
            self.pending_image.remove(&target);
            return Some(execute_image_decode_job(job));
        }
        self.pending_image
            .insert(target, (gen, job.buffer_key.clone()));
        let repaint = Arc::clone(&self.repaint_ctx);
        let worker = self
            .image
            .get_or_insert_with(|| ImageWorkerHandle::spawn(repaint));
        worker.send(job);
        None
    }

    pub(super) fn drain_image_results(&mut self) -> Vec<ImageDecodeResult> {
        let mut out = Vec::new();
        if let Some(ref worker) = self.image {
            while let Ok(res) = worker.rx.try_recv() {
                if self
                    .pending_image
                    .get(&res.target)
                    .is_some_and(|(gen, _)| *gen == res.request_gen)
                {
                    self.pending_image.remove(&res.target);
                }
                out.push(res);
            }
        }
        out
    }

    pub(super) fn submit_syntax(&mut self, mut job: SyntaxJob) -> Option<SyntaxResult> {
        let gen = self.alloc_syntax_gen_for(job.bid);
        job.request_gen = gen;
        #[cfg(test)]
        if self.hold_syntax_jobs {
            self.pending_syntax
                .insert(job.bid, (gen, job.input_key.clone()));
            self.held_syntax_jobs.push(job);
            return None;
        }
        if self.sync_mode {
            self.pending_syntax.remove(&job.bid);
            return Some(execute_syntax_job(&self.tree_cache, &job));
        }
        self.pending_syntax
            .insert(job.bid, (gen, job.input_key.clone()));
        let repaint = Arc::clone(&self.repaint_ctx);
        let tree_cache = Arc::clone(&self.tree_cache);
        let worker = self
            .syntax
            .get_or_insert_with(|| SyntaxWorkerHandle::spawn(repaint, tree_cache));
        worker.send(job);
        None
    }

    pub(super) fn submit_git(&mut self, job: GitJob) -> Option<GitResult> {
        match self.submit_git_checked(job) {
            GitSubmitOutcome::Sync(res) => Some(*res),
            GitSubmitOutcome::Queued | GitSubmitOutcome::Busy | GitSubmitOutcome::Disconnected => {
                None
            }
        }
    }

    pub(super) fn submit_git_checked(&mut self, job: GitJob) -> GitSubmitOutcome {
        #[cfg(test)]
        if matches!(job, GitJob::PollBranch { .. }) {
            self.branch_poll_submissions += 1;
        }
        if matches!(job, GitJob::Commit { .. }) && self.commit_pending {
            return GitSubmitOutcome::Busy;
        }
        let network_meta: Option<(u64, String)> = match &job {
            GitJob::Fetch { repo_gen, git }
            | GitJob::Pull { repo_gen, git, .. }
            | GitJob::Push { repo_gen, git, .. } => {
                let name = git
                    .workdir()
                    .file_name()
                    .map_or_default(|s| s.to_string_lossy().into_owned());
                Some((*repo_gen, name))
            }
            _ => None,
        };
        if network_meta.is_some() && self.is_git_network_in_flight() {
            return GitSubmitOutcome::Busy;
        }
        if self.sync_mode {
            return GitSubmitOutcome::Sync(Box::new(execute_git_job(job)));
        }
        enum PendingTrack {
            None,
            Refresh,
            BranchPoll,
            Commit,
            Gutter(BufferId, u64),
            DiffStaged(DiffTabId, u64, StagedHunkKey),
            Blame(PathBuf, u64, u64),
        }
        let track = match &job {
            GitJob::RefreshState { .. } => PendingTrack::Refresh,
            GitJob::PollBranch { .. } => PendingTrack::BranchPoll,
            GitJob::Commit { .. } => PendingTrack::Commit,
            GitJob::GutterHunks { bid, version, .. } => PendingTrack::Gutter(*bid, *version),
            GitJob::DiffTabStagedHunks {
                refresh_gen,
                did,
                key,
                ..
            } => PendingTrack::DiffStaged(*did, *refresh_gen, *key),
            GitJob::BlameFile {
                refresh_gen,
                buf_version,
                path,
                ..
            } => PendingTrack::Blame(path.clone(), *refresh_gen, *buf_version),
            GitJob::CommitFiles { .. }
            | GitJob::PushPreview { .. }
            | GitJob::StashList { .. }
            | GitJob::Fetch { .. }
            | GitJob::Pull { .. }
            | GitJob::Push { .. }
            | GitJob::FilterGraph { .. }
            | GitJob::LoadPathHistory { .. }
            | GitJob::HistoryCommitFiles { .. } => PendingTrack::None,
        };
        if self.git.is_none() {
            self.git = Some(self.spawn_git_worker());
        }
        let first_err = match self.git.as_ref() {
            Some(worker) => worker.send(job).err(),
            None => Some(Box::new(job)),
        };
        if let Some(retry_job) = first_err {
            // Drain any buffered results, reconcile in-flight tracking, and evict the dead handle
            // before attempting one respawn so a non-network submit racing ahead of
            // `drain_git_results()` cannot orphan `network_in_flight_count`.
            self.evict_disconnected_git_worker();
            let respawned = self.spawn_git_worker();
            let retry_res = respawned.send(*retry_job);
            if retry_res.is_ok() {
                self.git = Some(respawned);
            } else {
                return GitSubmitOutcome::Disconnected;
            }
        }
        match track {
            PendingTrack::None => {}
            PendingTrack::Refresh => self.git_refresh_in_flight = true,
            PendingTrack::BranchPoll => self.branch_poll_in_flight = true,
            PendingTrack::Commit => self.commit_pending = true,
            PendingTrack::Gutter(bid, version) => {
                self.pending_gutter.insert(bid, version);
            }
            PendingTrack::DiffStaged(did, refresh_gen, key) => {
                self.pending_diff_staged.insert(did, (refresh_gen, key));
            }
            PendingTrack::Blame(path, refresh_gen, buf_version) => {
                self.pending_blame.insert(path, (refresh_gen, buf_version));
            }
        }
        if let Some(meta) = network_meta {
            self.network_in_flight_count = self.network_in_flight_count.saturating_add(1);
            self.network_in_flight_meta = Some(meta);
        }
        GitSubmitOutcome::Queued
    }

    pub(super) fn submit_tail(
        &mut self,
        bid: BufferId,
        request: TailPollRequest,
    ) -> Option<TailPollResult> {
        if !self.sync_mode
            && (self.pending_tail.contains_key(&bid)
                || self.outstanding_tail_jobs() >= MAX_IN_FLIGHT_TAIL_JOBS)
        {
            return None;
        }
        let gen = self.alloc_tail_gen_for(bid);
        let job = TailPollJob {
            bid,
            request_gen: gen,
            request,
        };
        #[cfg(test)]
        if !self.sync_mode && self.hold_tail_jobs {
            self.pending_tail.insert(bid, gen);
            self.held_tail_outstanding.insert((bid, gen));
            self.held_tail_jobs.push(job);
            return None;
        }
        if self.sync_mode {
            self.pending_tail.remove(&bid);
            return Some(execute_tail_job(job));
        }
        self.pending_tail.insert(bid, gen);
        let repaint = Arc::clone(&self.repaint_ctx);
        let latest_gen = Arc::clone(&self.latest_tail_gen);
        #[cfg(test)]
        let exec_hook = Arc::clone(&self.tail_exec_hook);
        let worker = self.tail.get_or_insert_with(|| {
            TailWorkerHandle::spawn(
                repaint,
                latest_gen,
                #[cfg(test)]
                exec_hook,
            )
        });
        worker.send(job);
        None
    }

    pub(super) fn drain_tail_results(&mut self) -> Vec<TailPollResult> {
        let mut out = Vec::new();
        if let Some(ref worker) = self.tail {
            while let Ok(res) = worker.rx.try_recv() {
                if self.pending_tail.get(&res.bid) == Some(&res.request_gen) {
                    self.pending_tail.remove(&res.bid);
                }
                out.push(res);
            }
        }
        #[cfg(test)]
        for res in std::mem::take(&mut self.injected_tail_results) {
            self.held_tail_outstanding
                .remove(&(res.bid, res.request_gen));
            if self.pending_tail.get(&res.bid) == Some(&res.request_gen) {
                self.pending_tail.remove(&res.bid);
            }
            out.push(res);
        }
        out
    }

    pub(super) fn drain_syntax_results(&mut self) -> Vec<SyntaxResult> {
        let mut out = Vec::new();
        if let Some(ref worker) = self.syntax {
            while let Ok(res) = worker.rx.try_recv() {
                if self
                    .pending_syntax
                    .get(&res.bid)
                    .is_some_and(|(gen, _)| *gen == res.request_gen)
                {
                    self.pending_syntax.remove(&res.bid);
                }
                out.push(res);
            }
        }
        #[cfg(test)]
        for res in std::mem::take(&mut self.injected_syntax_results) {
            if self
                .pending_syntax
                .get(&res.bid)
                .is_some_and(|(gen, _)| *gen == res.request_gen)
            {
                self.pending_syntax.remove(&res.bid);
            }
            out.push(res);
        }
        out
    }

    fn apply_drained_git_result_tracking(&mut self, res: &GitResult) {
        match res {
            GitResult::StateRefreshed(snap) => {
                if snap.repo_gen == self.git_repo_gen {
                    if snap.refresh_gen == self.git_refresh_gen {
                        self.git_refresh_in_flight = false;
                    }
                    self.branch_poll_in_flight = false;
                }
            }
            GitResult::BranchPolled { .. } => {
                self.branch_poll_in_flight = false;
            }
            GitResult::GutterHunks { bid, version, .. } => {
                if self.pending_gutter.get(bid) == Some(version) {
                    self.pending_gutter.remove(bid);
                }
            }
            GitResult::DiffTabStagedHunks {
                refresh_gen,
                did,
                key,
                ..
            } => {
                if self.pending_diff_staged.get(did) == Some(&(*refresh_gen, *key)) {
                    self.pending_diff_staged.remove(did);
                }
            }
            GitResult::BlameLoaded {
                refresh_gen,
                buf_version,
                path,
                ..
            } => {
                if self.pending_blame.get(path) == Some(&(*refresh_gen, *buf_version)) {
                    self.pending_blame.remove(path);
                }
            }
            GitResult::CommitFinished { .. } => {
                self.commit_pending = false;
            }
            GitResult::NetworkFinished { .. } => {
                self.network_in_flight_count = self.network_in_flight_count.saturating_sub(1);
                if self.network_in_flight_count == 0 {
                    self.network_in_flight_meta = None;
                }
            }
            GitResult::CommitFilesLoaded { .. }
            | GitResult::PushPreviewLoaded { .. }
            | GitResult::StashListLoaded { .. }
            | GitResult::GraphFiltered { .. }
            | GitResult::PathHistoryLoaded { .. }
            | GitResult::HistoryCommitFilesLoaded { .. }
            | GitResult::WorkerDisconnected { .. } => {}
        }
    }

    fn evict_disconnected_git_worker(&mut self) {
        let mut buffered = Vec::new();
        if let Some(worker) = self.git.take() {
            while let Ok(res) = worker.rx.try_recv() {
                buffered.push(res);
            }
        }
        for res in buffered {
            self.apply_drained_git_result_tracking(&res);
            self.pending_git_results.push(res);
        }
        let had_network = self.network_in_flight_count > 0;
        let had_commit = self.commit_pending;
        self.network_in_flight_count = 0;
        self.network_in_flight_meta = None;
        self.git_refresh_in_flight = false;
        self.branch_poll_in_flight = false;
        self.commit_pending = false;
        self.pending_gutter.clear();
        self.pending_diff_staged.clear();
        self.pending_blame.clear();
        self.pending_git_results
            .push(GitResult::WorkerDisconnected {
                repo_gen: self.git_repo_gen,
                had_network,
                had_commit,
            });
    }

    pub(super) fn drain_git_results(&mut self) -> Vec<GitResult> {
        let mut out = std::mem::take(&mut self.pending_git_results);
        let mut disconnected = false;
        let mut received = Vec::new();
        if let Some(ref worker) = self.git {
            loop {
                match worker.rx.try_recv() {
                    Ok(res) => received.push(res),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        for res in received {
            self.apply_drained_git_result_tracking(&res);
            out.push(res);
        }
        if disconnected {
            self.evict_disconnected_git_worker();
            out.append(&mut self.pending_git_results);
        }
        out
    }

    /// Blocks until all queued background syntax and Git jobs finish, up to `timeout`.
    /// Intended for async integration tests.
    #[cfg(test)]
    pub(super) fn wait_until_idle(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        while self.is_busy() {
            if start.elapsed() >= timeout {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_syntax_job(bid: u64, version: u64, text: &str) -> SyntaxJob {
        SyntaxJob {
            bid: BufferId(bid),
            version,
            base_version: version.saturating_sub(1),
            lang: LanguageId::Rust,
            input_key: SyntaxInputKey {
                version,
                path: None,
                title: format!("buf_{bid}.rs"),
                language_override: None,
            },
            request_gen: 0,
            rope: Rope::from_str(text),
            edits: Vec::new(),
            reset_tree: false,
        }
    }

    #[test]
    fn syntax_batch_coalesces_to_latest_version_preserving_buffer_order() {
        let (tx, rx) = unbounded();
        let mut first = mk_syntax_job(1, 1, "fn a() {}");
        let e1 = ByteEdit {
            start_byte: 0,
            old_end_byte: 0,
            new_end_byte: 1,
            start_row: 0,
            start_col_byte: 0,
            old_end_row: 0,
            old_end_col_byte: 0,
            new_end_row: 0,
            new_end_col_byte: 1,
        };
        let e2 = ByteEdit {
            start_byte: 1,
            old_end_byte: 1,
            new_end_byte: 2,
            start_row: 0,
            start_col_byte: 1,
            old_end_row: 0,
            old_end_col_byte: 1,
            new_end_row: 0,
            new_end_col_byte: 2,
        };
        first.edits.push(e1);
        tx.send(mk_syntax_job(2, 1, "fn b() {}")).unwrap();
        let mut j1_2 = mk_syntax_job(1, 2, "fn a2() {}");
        j1_2.edits.push(e2);
        tx.send(j1_2).unwrap();
        let mut j1_3 = mk_syntax_job(1, 3, "fn a3() {}");
        j1_3.edits.push(e1);
        tx.send(j1_3).unwrap();
        tx.send(mk_syntax_job(2, 2, "fn b2() {}")).unwrap();
        // Out-of-order older version should not downgrade latest queued version
        tx.send(mk_syntax_job(1, 2, "fn stale() {}")).unwrap();

        let (batch, dropped) = coalesce_syntax_batch(first, &rx);
        assert_eq!(dropped, 4);
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].bid, BufferId(1));
        assert_eq!(batch[0].base_version, 0);
        assert_eq!(batch[0].version, 3);
        assert!(!batch[0].reset_tree);
        assert_eq!(batch[0].edits.len(), 3);
        assert_eq!(batch[0].rope.to_string(), "fn a3() {}");
        assert_eq!(batch[1].bid, BufferId(2));
        assert_eq!(batch[1].version, 2);

        // Non-contiguous version jump must force `reset_tree = true` and drop stale edits
        let (tx2, rx2) = unbounded();
        let mut g1 = mk_syntax_job(5, 1, "fn x() {}");
        g1.edits.push(e1);
        let mut g_gap = mk_syntax_job(5, 4, "fn x4() {}");
        g_gap.base_version = 3;
        g_gap.edits.push(e2);
        tx2.send(g_gap).unwrap();
        let (batch2, _) = coalesce_syntax_batch(g1, &rx2);
        assert_eq!(batch2.len(), 1);
        assert_eq!(batch2[0].version, 4);
        assert!(batch2[0].reset_tree);
        assert!(batch2[0].edits.is_empty());
    }

    #[test]
    fn git_batch_coalesces_refreshes_drops_redundant_branch_poll_and_dedups_gutters() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = GitWorkspace::init_repo(tmp.path()).unwrap();
        let (tx, rx) = unbounded();

        let first = GitJob::PollBranch {
            refresh_gen: 1,
            repo_gen: 1,
            git: ws.clone(),
        };
        tx.send(GitJob::RefreshState {
            refresh_gen: 1,
            repo_gen: 1,
            git: ws.clone(),
            filter: LogFilter::default(),
            selected_idx: 0,
            selected_oid: None,
            head_diff_paths: vec![],
            head_image_diff_paths: vec![],
        })
        .unwrap();
        tx.send(GitJob::RefreshState {
            refresh_gen: 2,
            repo_gen: 1,
            git: ws.clone(),
            filter: LogFilter::default(),
            selected_idx: 0,
            selected_oid: None,
            head_diff_paths: vec![],
            head_image_diff_paths: vec![],
        })
        .unwrap();
        tx.send(GitJob::GutterHunks {
            refresh_gen: 2,
            repo_gen: 1,
            bid: BufferId(10),
            version: 1,
            git: ws.clone(),
            path: tmp.path().join("a.rs"),
            cached_head: None,
            current_text: "v1".into(),
        })
        .unwrap();
        tx.send(GitJob::GutterHunks {
            refresh_gen: 2,
            repo_gen: 1,
            bid: BufferId(10),
            version: 4,
            git: ws.clone(),
            path: tmp.path().join("a.rs"),
            cached_head: None,
            current_text: "v4".into(),
        })
        .unwrap();
        tx.send(GitJob::BlameFile {
            refresh_gen: 2,
            repo_gen: 1,
            buf_version: 1,
            git: ws.clone(),
            path: tmp.path().join("a.rs"),
            working_text: None,
        })
        .unwrap();
        tx.send(GitJob::BlameFile {
            refresh_gen: 2,
            repo_gen: 1,
            buf_version: 2,
            git: ws,
            path: tmp.path().join("a.rs"),
            working_text: None,
        })
        .unwrap();

        let (batch, dropped) = coalesce_git_batch(first, &rx);
        // 7 total jobs -> 1 RefreshState (gen 2) + 1 GutterHunks (v4) + 1 BlameFile = 3 kept, 4 dropped
        assert_eq!(dropped, 4);
        assert_eq!(batch.len(), 3);
        assert!(matches!(
            batch[0],
            GitJob::RefreshState { refresh_gen: 2, .. }
        ));
        assert!(matches!(
            batch[1],
            GitJob::GutterHunks {
                bid: BufferId(10),
                version: 4,
                ..
            }
        ));
        assert!(matches!(batch[2], GitJob::BlameFile { .. }));
    }

    #[test]
    fn state_refreshed_clears_coalesced_branch_poll_in_flight() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = GitWorkspace::init_repo(tmp.path()).unwrap();

        let mut workers = BackgroundWorkers::new(false);
        assert!(workers
            .submit_git(GitJob::PollBranch {
                refresh_gen: 1,
                repo_gen: 1,
                git: ws.clone(),
            })
            .is_none());
        assert!(workers.is_branch_poll_in_flight());

        // Immediately queue a RefreshState so coalesce_git_batch drops the PollBranch job.
        assert!(workers
            .submit_git(GitJob::RefreshState {
                refresh_gen: 2,
                repo_gen: 1,
                git: ws,
                filter: LogFilter::default(),
                selected_idx: 0,
                selected_oid: None,
                head_diff_paths: vec![],
                head_image_diff_paths: vec![],
            })
            .is_none());

        assert!(workers.wait_until_idle(Duration::from_secs(20)));
        let results = workers.drain_git_results();
        assert!(
            results
                .iter()
                .any(|r| matches!(r, GitResult::StateRefreshed(_))),
            "expected StateRefreshed result"
        );
        assert!(
            !workers.is_branch_poll_in_flight(),
            "draining StateRefreshed must clear branch_poll_in_flight even when PollBranch was coalesced away"
        );
    }

    #[test]
    fn commit_suppresses_duplicate_in_flight_and_stale_state_refreshed_preserves_branch_poll() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = GitWorkspace::init_repo(tmp.path()).unwrap();
        std::fs::write(tmp.path().join("f.txt"), "v1\n").unwrap();

        let mut workers = BackgroundWorkers::new(false);
        workers.bump_git_repo_gen();
        let cur_repo_gen = workers.git_repo_gen();

        // Stale StateRefreshed from an old repo_gen must NOT clear current branch_poll_in_flight.
        workers.branch_poll_in_flight = true;
        assert!(workers
            .submit_git(GitJob::RefreshState {
                refresh_gen: 1,
                repo_gen: cur_repo_gen.saturating_sub(1),
                git: ws.clone(),
                filter: LogFilter::default(),
                selected_idx: 0,
                selected_oid: None,
                head_diff_paths: vec![],
                head_image_diff_paths: vec![],
            })
            .is_none());
        assert!(workers.wait_until_idle(Duration::from_secs(20)));
        let _ = workers.drain_git_results();
        assert!(
            workers.is_branch_poll_in_flight(),
            "stale StateRefreshed from prior repo_gen must preserve branch_poll_in_flight"
        );
        workers.branch_poll_in_flight = false;

        // Now submit Commit and verify duplicate async commit submission is suppressed while pending.
        let r1 = workers.submit_git(GitJob::Commit {
            repo_gen: cur_repo_gen,
            git: ws.clone(),
            selections: vec![PartialCommitFile {
                rel_path: "f.txt".into(),
                selected_hunks: None,
            }],
            preserve_partial_paths: HashSet::new(),
            message: "commit 1".into(),
            amend: false,
            expected_amend_head_oid: None,
            also_push: false,
        });
        assert!(r1.is_none());
        assert!(workers.is_commit_in_flight());

        let r2 = workers.submit_git(GitJob::Commit {
            repo_gen: cur_repo_gen,
            git: ws,
            selections: vec![PartialCommitFile {
                rel_path: "f.txt".into(),
                selected_hunks: None,
            }],
            preserve_partial_paths: HashSet::new(),
            message: "duplicate".into(),
            amend: false,
            expected_amend_head_oid: None,
            also_push: false,
        });
        assert!(r2.is_none());
        assert!(workers.wait_until_idle(Duration::from_secs(20)));
        let res = workers.drain_git_results();
        let commit_results = res
            .iter()
            .filter(|r| matches!(r, GitResult::CommitFinished { .. }))
            .count();
        assert_eq!(
            commit_results, 1,
            "duplicate in-flight commit must be suppressed"
        );
        assert!(!workers.is_commit_in_flight());
    }

    #[test]
    fn retire_image_target_clears_latest_gen_and_rejects_stale_results() {
        let mut workers = BackgroundWorkers::new(true);
        let target = ImageDecodeTarget::MarkdownAsset(42);
        let gen = workers.alloc_image_gen_for(target);
        assert!(workers.is_latest_image_result(target, gen));
        assert_eq!(workers.latest_image_gen_len(), 1);

        workers.retire_image_target(target);
        assert_eq!(workers.latest_image_gen_len(), 0);
        assert!(!workers.is_latest_image_result(target, gen));
        assert!(!workers.is_image_pending(target));
    }

    #[test]
    fn contained_image_decode_enforces_allowed_roots_and_blocks_unc_or_device_paths() {
        let allowed_dir = tempfile::tempdir().unwrap();
        let outside_dir = tempfile::tempdir().unwrap();
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#4a88c7"/></svg>"##;
        let inside_svg = allowed_dir.path().join("inside.svg");
        let outside_svg = outside_dir.path().join("secret.svg");
        std::fs::write(&inside_svg, svg).unwrap();
        std::fs::write(&outside_svg, svg).unwrap();

        let allowed_roots = vec![allowed_dir.path().to_path_buf()];

        let ok = decode_contained_image_from_path(&inside_svg, &allowed_roots, 256, 1.0, false);
        assert!(
            ok.is_ok(),
            "image inside allowed root should decode: {ok:?}"
        );

        let err_outside =
            decode_contained_image_from_path(&outside_svg, &allowed_roots, 256, 1.0, false);
        assert!(
            err_outside
                .as_ref()
                .is_err_and(|e| e.contains("outside document/workspace root")),
            "image outside allowed root must be blocked: {err_outside:?}"
        );

        let err_empty_roots = decode_contained_image_from_path(&inside_svg, &[], 256, 1.0, false);
        assert!(
            err_empty_roots.is_err(),
            "empty allowed_roots must block local image decode"
        );

        for bad in [
            r"\\server\share\a.png",
            "//server/share/a.png",
            r"\\?\C:\Windows\System32\a.png",
            r"\\.\pipe\evil.png",
        ] {
            let err =
                decode_contained_image_from_path(Path::new(bad), &allowed_roots, 256, 1.0, false);
            assert!(
                err.as_ref().is_err_and(|e| e.contains("network or device")),
                "path '{bad}' must be blocked before filesystem inspection: {err:?}"
            );
        }
    }
}
