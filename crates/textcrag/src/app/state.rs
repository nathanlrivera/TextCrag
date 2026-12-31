//! Cohesive sub-state structs backing [`super::TextCragApp`].
//!
//! Splitting application state into disjoint domains enables borrow-checker-clean
//! per-frame rendering (without cloning split trees or view states) and centralizes
//! cache/panel invalidation invariants.

use super::workers::{CachedBufferLanguage, SyntaxInputKey};
use crate::popups::code_popups::AboutDialog;
use crate::popups::diff_and_merge::{DiffTabState, MergeTabState};
use crate::popups::find_in_files_dialog::FindInFilesDialog;
use crate::popups::git_dialogs::{
    BranchesPopup, GitErrorDialog, PushDialog, StashDialog, UpdateProjectDialog,
};
use crate::popups::search_all::SearchAllState;
use crate::popups::settings_dialog::SettingsDialog;
use crate::tool_windows::commit_pane::CommitPaneState;
use crate::tool_windows::find_results::FindResultsState;
use crate::tool_windows::git_log_pane::GitLogPaneState;
use crate::tool_windows::project_tree::ProjectTreeState;
use crate::widgets::image_viewer::{detect_image_format, ImageFormatKind, ImageLoadState};
use crate::widgets::markdown_preview::{MarkdownDocCacheKey, MarkdownDocument};
use crate::widgets::stripe::ToolWindowId;
use crate::widgets::tabs_and_splits::{DiffTabId, MergeTabId, SplitNode, TabGroup, TabKind};

use crag_core::{
    BufferId, CaretSet, ClipboardPayload, EncodingLossReport, FileEncoding, NavHistory, TextBuffer,
    WorkspaceVfs,
};
use crag_syntax::{LanguageId, SyntaxSnapshot, WorkspaceIndex};
use crag_vcs::{BlameLine, FileVcsStatus, GitWorkspace, GutterHunk};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

/// Identifies which top-level surface currently owns keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FocusTarget {
    Editor,
    ToolWindow(ToolWindowId),
}

/// Deferred close operation awaiting user confirmation when Auto-Save is disabled and unsaved
/// changes would otherwise be lost (or `confirm_exit` is enabled on application exit).
#[derive(Debug, Clone)]
pub(crate) enum PendingCloseAction {
    CloseTab {
        group_id: u64,
        tab_idx: usize,
    },
    CloseMultiple {
        group_id: u64,
        tab_indices: Vec<usize>,
    },
    ExitApp {
        dirty_buffers: Vec<BufferId>,
    },
}

/// Deferred destructive Git action awaiting user confirmation.
#[derive(Debug, Clone)]
pub(crate) enum PendingGitConfirm {
    ResetHard { oid: String, short_oid: String },
    RollbackFile { entry: crag_vcs::ChangedFileEntry },
    DeleteBranch { name: String },
    DropStash { oid: String, label: String },
}

/// Deferred encoding conversion, lossy save, or dirty reload awaiting user confirmation.
#[derive(Debug, Clone)]
pub(crate) enum PendingEncodingAction {
    ReloadDirty {
        buffer_id: BufferId,
        encoding: FileEncoding,
    },
    ConvertLossy {
        buffer_id: BufferId,
        target_encoding: FileEncoding,
        loss: EncodingLossReport,
    },
    SaveLossy {
        buffer_id: BufferId,
        save_as_path: Option<PathBuf>,
        encoding: FileEncoding,
        loss: EncodingLossReport,
        /// Optional close continuation to resume after the user saves via this modal
        /// (prevents stacking `pending_close` on top of `pending_encoding_action`).
        after_save_close: Option<PendingCloseAction>,
    },
}

/// Explicit cache key for a decoded buffer image asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BufferImageKey {
    pub(crate) path: Option<PathBuf>,
    pub(crate) disk_len: u64,
    pub(crate) buffer_version: u64,
    pub(crate) svg_raster_max_side: u32,
}

/// Cached decode state for a single open image/SVG buffer (GPU textures live per-view).
pub(crate) struct BufferImageEntry {
    pub(crate) key: BufferImageKey,
    pub(crate) state: ImageLoadState,
}

/// Metadata for ephemeral/in-memory image buffers (such as Git History revisions) whose titles
/// contain revision suffixes (`logo.svg (abc1234)`) and cannot be detected solely by extension.
#[derive(Debug, Clone)]
pub(crate) enum InMemoryImageMeta {
    RasterBytes {
        format: ImageFormatKind,
        bytes: Arc<[u8]>,
    },
    SvgRevision,
}

/// Maximum cached decoded local images referenced by Markdown preview tabs.
pub(crate) const MAX_MARKDOWN_IMAGE_CACHE_ENTRIES: usize = 128;

#[cfg(windows)]
fn platform_case_fold_path_matches_or_under(cand_canon: &Path, target_canon: &Path) -> bool {
    let cand_low = cand_canon.to_string_lossy().to_lowercase();
    let targ_low = target_canon.to_string_lossy().to_lowercase();
    cand_low == targ_low
        || cand_low
            .strip_prefix(&targ_low)
            .is_some_and(|rest| rest.starts_with('\\') || rest.starts_with('/'))
}

#[cfg(not(windows))]
fn platform_case_fold_path_matches_or_under(_cand_canon: &Path, _target_canon: &Path) -> bool {
    false
}

fn path_matches_or_under(candidate: &Path, target: &Path, target_canon: &Path) -> bool {
    if candidate == target || candidate.starts_with(target) {
        return true;
    }
    let cand_canon = crag_core::canonicalize_loose(candidate);
    cand_canon == target_canon
        || cand_canon.starts_with(target_canon)
        || platform_case_fold_path_matches_or_under(&cand_canon, target_canon)
}

/// Lifecycle-managed cache of decoded buffer images, in-memory revision image payloads,
/// and inline local images referenced by Markdown previews.
#[derive(Default)]
pub(crate) struct ImageCacheState {
    pub(crate) entries: HashMap<BufferId, BufferImageEntry>,
    /// Metadata and raw payloads for ephemeral/in-memory image buffers (e.g. Git History revisions).
    pub(crate) in_memory_meta: HashMap<BufferId, InMemoryImageMeta>,
    /// Debounce deadlines for live SVG edits in Split mode so rapid typing doesn't spam `resvg`.
    pub(crate) svg_edit_debounce: HashMap<BufferId, (u64, Instant)>,
    /// Decoded local raster/SVG images referenced inside Markdown previews.
    pub(crate) markdown_images: HashMap<PathBuf, ImageLoadState>,
    pub(crate) markdown_path_to_slot: HashMap<PathBuf, u64>,
    pub(crate) markdown_slot_to_path: HashMap<u64, PathBuf>,
    pub(crate) markdown_image_last_used: HashMap<PathBuf, u64>,
    pub(crate) markdown_image_lru_tick: u64,
    pub(crate) next_markdown_slot: u64,
}

impl ImageCacheState {
    pub(crate) fn detect_buffer_image_format(
        &self,
        bid: BufferId,
        buf: &TextBuffer,
    ) -> Option<ImageFormatKind> {
        if let Some(meta) = self.in_memory_meta.get(&bid) {
            return Some(match meta {
                InMemoryImageMeta::RasterBytes { format, .. } => *format,
                InMemoryImageMeta::SvgRevision => ImageFormatKind::Svg,
            });
        }
        let path_hint = buf.path.as_deref().unwrap_or_else(|| Path::new(&buf.title));
        detect_image_format(Some(path_hint), None)
    }

    pub(crate) fn invalidate_buffer(&mut self, bid: BufferId) {
        self.entries.remove(&bid);
        self.in_memory_meta.remove(&bid);
        self.svg_edit_debounce.remove(&bid);
    }

    pub(crate) fn invalidate_decoded_only(&mut self, bid: BufferId) {
        self.entries.remove(&bid);
        self.svg_edit_debounce.remove(&bid);
    }

    pub(crate) fn clear_decoded(&mut self) {
        self.entries.clear();
        self.svg_edit_debounce.clear();
        let _ = self.clear_markdown_images();
    }

    /// Updates the LRU access tick for a cached Markdown image path.
    pub(crate) fn touch_markdown_image(&mut self, path: &Path) {
        if self.markdown_images.contains_key(path) {
            self.markdown_image_lru_tick = self.markdown_image_lru_tick.saturating_add(1).max(1);
            if let Some(tick) = self.markdown_image_last_used.get_mut(path) {
                *tick = self.markdown_image_lru_tick;
            } else {
                self.markdown_image_last_used
                    .insert(path.to_path_buf(), self.markdown_image_lru_tick);
            }
        }
    }

    /// Allocates a stable decode slot for `path`, evicting only least-recently-used non-loading
    /// entries when at [`MAX_MARKDOWN_IMAGE_CACHE_ENTRIES`].
    ///
    /// Returns `(Some(slot), retired_slots)` on success, or `(None, retired_slots)` if all slots
    /// are currently in-flight (`ImageLoadState::Loading`) and none can safely be evicted.
    pub(crate) fn alloc_markdown_image_slot(&mut self, path: &Path) -> (Option<u64>, Vec<u64>) {
        if let Some(&slot) = self.markdown_path_to_slot.get(path) {
            self.touch_markdown_image(path);
            return (Some(slot), Vec::new());
        }
        let mut retired = Vec::new();
        while self.markdown_images.len() >= MAX_MARKDOWN_IMAGE_CACHE_ENTRIES {
            let victim = self
                .markdown_images
                .iter()
                .filter(|(_, state)| !matches!(state, ImageLoadState::Loading))
                .min_by_key(|(p, _)| self.markdown_image_last_used.get(*p).copied().unwrap_or(0))
                .map(|(p, _)| p.clone());
            let Some(evict_path) = victim else {
                return (None, retired);
            };
            self.markdown_images.remove(&evict_path);
            self.markdown_image_last_used.remove(&evict_path);
            if let Some(evict_slot) = self.markdown_path_to_slot.remove(&evict_path) {
                self.markdown_slot_to_path.remove(&evict_slot);
                retired.push(evict_slot);
            }
        }
        self.next_markdown_slot = self.next_markdown_slot.saturating_add(1).max(1);
        let slot = self.next_markdown_slot;
        self.markdown_image_lru_tick = self.markdown_image_lru_tick.saturating_add(1).max(1);
        let owned = path.to_path_buf();
        self.markdown_path_to_slot.insert(owned.clone(), slot);
        self.markdown_slot_to_path.insert(slot, owned.clone());
        self.markdown_image_last_used
            .insert(owned, self.markdown_image_lru_tick);
        (Some(slot), retired)
    }

    /// Invalidates cached Markdown image entries matching `path` (or underneath `path` when it is
    /// a directory) and returns all retired worker slot IDs.
    pub(crate) fn invalidate_markdown_image_path(&mut self, path: &Path) -> Vec<u64> {
        if self.markdown_images.is_empty() && self.markdown_path_to_slot.is_empty() {
            return Vec::new();
        }
        let target_canon = crag_core::canonicalize_loose(path);
        let mut matched: Vec<PathBuf> = self
            .markdown_images
            .keys()
            .filter(|p| path_matches_or_under(p, path, &target_canon))
            .cloned()
            .collect();
        for p in self.markdown_path_to_slot.keys() {
            if path_matches_or_under(p, path, &target_canon) && !matched.contains(p) {
                matched.push(p.clone());
            }
        }
        let mut retired = Vec::new();
        for p in matched {
            self.markdown_images.remove(&p);
            self.markdown_image_last_used.remove(&p);
            if let Some(slot) = self.markdown_path_to_slot.remove(&p) {
                self.markdown_slot_to_path.remove(&slot);
                retired.push(slot);
            }
        }
        retired
    }

    /// Clears all cached Markdown image states and returns every retired worker slot ID.
    pub(crate) fn clear_markdown_images(&mut self) -> Vec<u64> {
        let retired: Vec<u64> = self.markdown_slot_to_path.keys().copied().collect();
        self.markdown_images.clear();
        self.markdown_path_to_slot.clear();
        self.markdown_slot_to_path.clear();
        self.markdown_image_last_used.clear();
        retired
    }
}

/// Open buffers, project root, split/tab tree, navigation history, and workspace file index.
pub(crate) struct WorkspaceState {
    pub(crate) vfs: WorkspaceVfs,
    pub(crate) project_root: Option<PathBuf>,
    pub(crate) splits: SplitNode,
    pub(crate) active_group_id: u64,
    pub(crate) next_group_id: u64,
    pub(crate) tab_tick: u64,
    pub(crate) nav_history: NavHistory,
    pub(crate) closed_tab_carets: HashMap<PathBuf, (usize, usize)>,
    pub(crate) ephemeral_buffers: HashSet<BufferId>,
    pub(crate) workspace_index: WorkspaceIndex,
    pub(crate) image_cache: ImageCacheState,
}

impl Default for WorkspaceState {
    fn default() -> Self {
        Self {
            vfs: WorkspaceVfs::new(),
            project_root: None,
            splits: SplitNode::Leaf(TabGroup::new(1)),
            active_group_id: 1,
            next_group_id: 2,
            tab_tick: 1,
            nav_history: NavHistory::default(),
            closed_tab_carets: HashMap::new(),
            ephemeral_buffers: HashSet::new(),
            workspace_index: WorkspaceIndex::new(),
            image_cache: ImageCacheState::default(),
        }
    }
}

impl WorkspaceState {
    pub(crate) fn active_buffer_id(&self) -> Option<BufferId> {
        self.splits
            .find_group(self.active_group_id)
            .and_then(|g| g.active_tab())
            .and_then(crate::widgets::tabs_and_splits::EditorTab::buffer_id)
    }

    pub(crate) fn active_diff_tab_id(&self) -> Option<DiffTabId> {
        self.splits
            .find_group(self.active_group_id)
            .and_then(|g| g.active_tab())
            .and_then(crate::widgets::tabs_and_splits::EditorTab::diff_id)
    }

    pub(crate) fn active_merge_tab_id(&self) -> Option<MergeTabId> {
        self.splits
            .find_group(self.active_group_id)
            .and_then(|g| g.active_tab())
            .and_then(crate::widgets::tabs_and_splits::EditorTab::merge_id)
    }

    /// Returns the set of buffer IDs currently open in at least one editor split tab
    /// (excluding preview-only buffers held temporarily in `WorkspaceVfs`).
    pub(super) fn open_editor_buffer_ids(&self) -> HashSet<BufferId> {
        self.vfs
            .all_ids()
            .into_iter()
            .filter(|&bid| self.splits.contains_buffer(bid))
            .collect()
    }

    pub(super) fn invalidate_find_bars_for_buffer(&mut self, bid: BufferId) {
        let mut gids = Vec::new();
        self.splits.group_ids(&mut gids);
        for gid in gids {
            if let Some(g) = self.splits.find_group_mut(gid) {
                for tab in &mut g.tabs {
                    if tab.kind == TabKind::Buffer(bid) {
                        tab.view.find_bar.invalidate_cache();
                    }
                }
            }
        }
    }

    pub(super) fn invalidate_all_find_bars(&mut self) {
        let mut gids = Vec::new();
        self.splits.group_ids(&mut gids);
        for gid in gids {
            if let Some(g) = self.splits.find_group_mut(gid) {
                for tab in &mut g.tabs {
                    if matches!(tab.kind, TabKind::Buffer(_)) {
                        tab.view.find_bar.invalidate_cache();
                    }
                }
            }
        }
    }

    pub(super) fn collect_carets_map(&self) -> HashMap<BufferId, CaretSet> {
        let mut map = HashMap::new();
        let mut gids = Vec::new();
        self.splits.group_ids(&mut gids);
        for gid in gids {
            if let Some(g) = self.splits.find_group(gid) {
                for t in &g.tabs {
                    if let Some(bid) = t.buffer_id() {
                        map.insert(bid, t.view.carets.clone());
                    }
                }
            }
        }
        map
    }

    pub(super) fn apply_carets_map(&mut self, map: &HashMap<BufferId, CaretSet>) {
        let mut gids = Vec::new();
        self.splits.group_ids(&mut gids);
        for gid in gids {
            if let Some(g) = self.splits.find_group_mut(gid) {
                for t in &mut g.tabs {
                    if let Some(bid) = t.buffer_id() {
                        if let Some(cs) = map.get(&bid) {
                            t.view.carets = cs.clone();
                        }
                    }
                }
            }
        }
    }

    /// Drops uploaded inline Markdown preview GPU textures across all open editor tabs.
    pub(crate) fn clear_all_markdown_view_textures(&mut self) {
        let mut gids = Vec::new();
        self.splits.group_ids(&mut gids);
        for gid in gids {
            if let Some(g) = self.splits.find_group_mut(gid) {
                for t in &mut g.tabs {
                    t.view.markdown_view.clear_textures();
                }
            }
        }
    }

    /// Drops uploaded inline Markdown preview GPU textures for every tab displaying `bid`.
    pub(crate) fn clear_markdown_view_textures_for_buffer(&mut self, bid: BufferId) {
        let mut gids = Vec::new();
        self.splits.group_ids(&mut gids);
        for gid in gids {
            if let Some(g) = self.splits.find_group_mut(gid) {
                for t in &mut g.tabs {
                    if t.buffer_id() == Some(bid) {
                        t.view.markdown_view.clear_textures();
                    }
                }
            }
        }
    }
}

/// Returns `true` when `buf` is eligible for native Markdown preview (non-binary, not an
/// image/SVG buffer, and effective language is [`LanguageId::Markdown`]).
pub(crate) fn is_buffer_markdown_preview_eligible(
    bid: BufferId,
    buf: &TextBuffer,
    image_cache: &ImageCacheState,
    syntax: &SyntaxCacheState,
) -> bool {
    if buf.is_binary || image_cache.detect_buffer_image_format(bid, buf).is_some() {
        return false;
    }
    let lang = syntax
        .cached_buffer_language(bid, buf)
        .unwrap_or_else(|| syntax.detect_buffer_language(Some(buf)));
    lang == LanguageId::Markdown
}

/// Cached Tree-sitter syntax snapshots, resolved language metadata, and parsed Markdown documents.
#[derive(Default)]
pub(crate) struct SyntaxCacheState {
    pub(crate) syntax_cache: HashMap<BufferId, Arc<SyntaxSnapshot>>,
    pub(crate) syntax_lang_cache: HashMap<BufferId, CachedBufferLanguage>,
    pub(crate) markdown_cache: HashMap<BufferId, (MarkdownDocCacheKey, Arc<MarkdownDocument>)>,
    pub(super) detect_buffer_language_calls: std::cell::Cell<usize>,
}

impl SyntaxCacheState {
    pub(super) fn invalidate_buffer(&mut self, bid: BufferId) {
        self.syntax_cache.remove(&bid);
        self.syntax_lang_cache.remove(&bid);
        self.markdown_cache.remove(&bid);
    }

    pub(super) fn clear_all(&mut self) {
        self.syntax_cache.clear();
        self.syntax_lang_cache.clear();
        self.markdown_cache.clear();
    }

    pub(super) fn cached_buffer_language(
        &self,
        bid: BufferId,
        buf: &TextBuffer,
    ) -> Option<LanguageId> {
        self.syntax_lang_cache
            .get(&bid)
            .filter(|cached| cached.matches(buf))
            .map(|cached| cached.language)
    }

    pub(super) fn record_buffer_language(
        &mut self,
        bid: BufferId,
        buf: &TextBuffer,
        lang: LanguageId,
    ) {
        self.syntax_lang_cache.insert(
            bid,
            CachedBufferLanguage {
                input: SyntaxInputKey::from_buffer(buf),
                language: lang,
            },
        );
    }

    pub(super) fn detect_buffer_language(&self, buf: Option<&TextBuffer>) -> LanguageId {
        self.detect_buffer_language_calls
            .set(self.detect_buffer_language_calls.get() + 1);
        let Some(buf) = buf else {
            return LanguageId::PlainLog;
        };
        if let Some(ref ov) = buf.language_override {
            if let Some(lang) = LanguageId::from_display_name(ov) {
                return lang;
            }
        }
        let lang_path = buf.path.as_deref().unwrap_or_else(|| Path::new(&buf.title));
        if let Some(lang) = LanguageId::detect_from_path(lang_path) {
            return lang;
        }
        let first_line = buf.line_cow_no_nl(0);
        LanguageId::detect(None, &first_line)
    }
}

/// Active Git repository handle and derived VCS status, gutter hunk, staged hunk, and blame caches.
#[derive(Default)]
pub(crate) struct VcsState {
    pub(crate) git: Option<GitWorkspace>,
    pub(crate) cached_branch: Option<String>,
    pub(crate) cached_ahead_behind: (usize, usize),
    pub(crate) head_blob_cache: HashMap<PathBuf, Option<Arc<str>>>,
    pub(crate) vcs_statuses: HashMap<PathBuf, FileVcsStatus>,
    pub(crate) gutter_hunk_cache: HashMap<BufferId, (u64, Arc<[GutterHunk]>)>,
    pub(crate) staged_hunks_cache: HashMap<BufferId, Arc<HashSet<usize>>>,
    pub(crate) blame_cache: HashMap<PathBuf, Arc<[BlameLine]>>,
    pub(crate) blame_versions: HashMap<PathBuf, (u64, u64)>,
    pub(crate) revision_buffers: HashMap<(String, String), BufferId>,
}

impl VcsState {
    /// Clears all per-file Git caches invalidated by any repository state transition.
    pub(super) fn invalidate_for_repo_change(&mut self) {
        self.head_blob_cache.clear();
        self.gutter_hunk_cache.clear();
        self.staged_hunks_cache.clear();
        self.blame_cache.clear();
        self.blame_versions.clear();
    }

    /// Clears repository handle, branch, statuses, and all derived VCS caches on project close.
    pub(super) fn clear_for_project_close(&mut self) {
        self.git = None;
        self.cached_branch = None;
        self.cached_ahead_behind = (0, 0);
        self.vcs_statuses.clear();
        self.revision_buffers.clear();
        self.invalidate_for_repo_change();
    }

    /// Drops buffer-keyed VCS caches when a buffer is evicted from the VFS.
    pub(super) fn invalidate_buffer(&mut self, bid: BufferId) {
        self.gutter_hunk_cache.remove(&bid);
        self.staged_hunks_cache.remove(&bid);
        self.revision_buffers.retain(|_, v| *v != bid);
    }

    /// Returns the repository-relative path for a Git history revision buffer, if `bid` is one.
    pub(crate) fn revision_rel_path_for_buffer(&self, bid: BufferId) -> Option<&str> {
        self.revision_buffers
            .iter()
            .find_map(|((_, rel_path), &rev_bid)| (rev_bid == bid).then_some(rel_path.as_str()))
    }
}

/// Registry of open two-way Diff and three-way Merge document tabs plus CLI mergetool coordination.
pub(crate) struct DiffMergeRegistry {
    pub(crate) diff_tabs: HashMap<DiffTabId, DiffTabState>,
    pub(crate) next_diff_tab_id: u64,
    pub(crate) merge_tabs: HashMap<MergeTabId, MergeTabState>,
    pub(crate) next_merge_tab_id: u64,
    pub(crate) cli_merge_mode: bool,
    pub(crate) cli_merge_resolved: Option<Arc<AtomicBool>>,
    pub(crate) pending_cli_close: bool,
}

impl Default for DiffMergeRegistry {
    fn default() -> Self {
        Self {
            diff_tabs: HashMap::new(),
            next_diff_tab_id: 1,
            merge_tabs: HashMap::new(),
            next_merge_tab_id: 1,
            cli_merge_mode: false,
            cli_merge_resolved: None,
            pending_cli_close: false,
        }
    }
}

impl DiffMergeRegistry {
    /// Clears repository-scoped staged hunk caches across all open diff tabs.
    pub(super) fn clear_staged_hunk_caches(&mut self) {
        for diff in self.diff_tabs.values_mut() {
            diff.clear_staged_hunk_cache();
        }
    }
}

/// Focus target, docked tool-window visibility/sizing, and persistent panel widget states.
pub(crate) struct PanelDockState {
    pub(crate) focus: FocusTarget,
    pub(crate) open_left_tw: Option<ToolWindowId>,
    pub(crate) open_bottom_tw: Option<ToolWindowId>,
    pub(crate) left_panel_width: f32,
    pub(crate) bottom_panel_height: f32,
    pub(crate) project_tree: ProjectTreeState,
    pub(crate) find_results: FindResultsState,
    pub(crate) commit_pane: CommitPaneState,
    pub(crate) git_log_pane: GitLogPaneState,
}

impl Default for PanelDockState {
    fn default() -> Self {
        Self {
            focus: FocusTarget::Editor,
            open_left_tw: Some(ToolWindowId::Project),
            open_bottom_tw: None,
            left_panel_width: 280.0,
            bottom_panel_height: 260.0,
            project_tree: ProjectTreeState::default(),
            find_results: FindResultsState::default(),
            commit_pane: CommitPaneState::default(),
            git_log_pane: GitLogPaneState::default(),
        }
    }
}

impl PanelDockState {
    /// Clears repository-derived Git UI state when `.git` disappears while keeping the user's
    /// typed commit message and pre-amend draft intact.
    pub(super) fn clear_git_ui_state_preserving_draft(&mut self) {
        self.commit_pane.head_commit = None;
        self.commit_pane.head_oid = None;
        self.commit_pane.head_commit_unverified = false;
        self.commit_pane.is_merging = false;
        self.commit_pane.is_cherry_picking = false;
        self.commit_pane.is_reverting = false;
        self.commit_pane.has_unresolved_conflicts = false;
        self.commit_pane.sync_files(Vec::new());
        self.commit_pane.selected_rel = None;
        self.commit_pane.clear_directory_tree_state();

        self.git_log_pane.branch_list.clear();
        self.git_log_pane.rows.clear();
        self.git_log_pane.selected_idx = 0;
        self.git_log_pane.selected_oid = None;
        self.git_log_pane.selected_commit_files.clear();
        self.git_log_pane.modal_new_branch_oid = None;
        self.git_log_pane.modal_new_tag_oid = None;
        self.git_log_pane.modal_input.clear();
        self.git_log_pane.clear_history_tabs();
    }

    /// Clears Git tool-window UI caches (`Commit` and `Git Log`) on project close or switch.
    pub(super) fn clear_git_ui_state(&mut self) {
        self.clear_git_ui_state_preserving_draft();
        self.commit_pane.message.clear();
        self.commit_pane.amend = false;
        self.commit_pane.amend_target_oid = None;
        self.commit_pane.pre_amend_draft = None;
    }

    /// Resets project- and repository-scoped UI caches across all docked tool windows.
    pub(super) fn clear_project_ui_state(&mut self) {
        self.project_tree.expanded.clear();
        self.project_tree.selected.clear();
        self.project_tree.quick_filter.clear();
        self.project_tree.file_op_modal = None;
        self.project_tree.file_op_error = None;
        self.project_tree.invalidate_dir_cache();

        self.find_results.clear_preview();
        self.find_results.matches.clear();
        self.find_results.skipped_oversized_files.clear();
        self.find_results.excluded.clear();

        self.clear_git_ui_state();
    }
}

/// Active modal popups, dialogs, and pending confirmation prompts.
#[derive(Default)]
pub(crate) struct ModalState {
    pub(crate) search_all: SearchAllState,
    pub(crate) find_in_files: FindInFilesDialog,
    pub(crate) branches_popup: BranchesPopup,
    pub(crate) push_dialog: PushDialog,
    pub(crate) next_push_preview_gen: u64,
    pub(crate) pending_push_dialog_after_commit: bool,
    pub(crate) update_dialog: UpdateProjectDialog,
    pub(crate) stash_dialog: StashDialog,
    pub(crate) git_error_dialog: GitErrorDialog,
    pub(crate) settings_dialog: SettingsDialog,
    pub(crate) about_dialog: AboutDialog,
    pub(crate) show_keymap_picker: bool,
    pub(crate) pending_close: Option<PendingCloseAction>,
    pub(crate) pending_git_confirm: Option<PendingGitConfirm>,
    pub(crate) pending_encoding_action: Option<PendingEncodingAction>,
    pub(crate) pending_external_url: Option<String>,
}

impl ModalState {
    /// Single source of truth for whether any modal surface (including tool-window modals)
    /// is currently open and should block editor/global shortcuts.
    pub(super) fn any_modal_open(&self, panels: &PanelDockState) -> bool {
        self.search_all.open
            || self.find_in_files.open
            || self.branches_popup.open
            || self.push_dialog.open
            || self.update_dialog.open
            || self.stash_dialog.open
            || self.git_error_dialog.open
            || self.settings_dialog.open
            || self.about_dialog.open
            || self.show_keymap_picker
            || self.pending_close.is_some()
            || self.pending_git_confirm.is_some()
            || self.pending_encoding_action.is_some()
            || self.pending_external_url.is_some()
            || panels.project_tree.file_op_modal.is_some()
            || panels.git_log_pane.has_open_modal()
    }

    /// Returns `true` when a blocking confirmation modal is active and must not be stacked with
    /// another close/exit confirmation prompt.
    pub(super) fn blocking_confirm_modal_open(&self) -> bool {
        self.pending_close.is_some()
            || self.pending_encoding_action.is_some()
            || self.pending_git_confirm.is_some()
            || self.pending_external_url.is_some()
    }

    /// Dismisses all transient popups/dialogs so at most one modal surface is open at a time.
    pub(super) fn close_transient_popups(&mut self) {
        self.search_all.open = false;
        self.find_in_files.open = false;
        self.branches_popup.open = false;
        self.push_dialog.close();
        self.update_dialog.open = false;
        self.stash_dialog.open = false;
        self.git_error_dialog.clear();
        self.settings_dialog.open = false;
        self.about_dialog.open = false;
        self.pending_external_url = None;
    }

    /// Clears cached Git lists and closes Git dialogs when closing a project.
    pub(super) fn clear_git_dialogs_for_project_close(&mut self) {
        self.branches_popup.open = false;
        self.branches_popup.branches.clear();
        self.branches_popup.query.clear();
        self.branches_popup.new_branch_name.clear();
        self.branches_popup.creating_new = false;
        self.branches_popup.selected_idx = 0;

        self.push_dialog.clear_for_project_close();
        self.pending_push_dialog_after_commit = false;

        self.update_dialog.open = false;

        self.stash_dialog.open = false;
        self.stash_dialog.entries.clear();
        self.stash_dialog.selected = 0;

        self.git_error_dialog.clear();
        self.pending_git_confirm = None;
    }
}

/// Deferred autosave triggers awaiting off-thread Follow Tail verification.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DeferredTailAutoSave {
    pub(crate) idle: bool,
    pub(crate) focus_loss: bool,
}

/// Host integration, clipboard, DPI/window settling, status banner, and periodic polling timers.
pub(crate) struct RuntimeHostState {
    pub(crate) last_clipboard: Option<ClipboardPayload>,
    pub(crate) system_clipboard: Option<arboard::Clipboard>,
    pub(crate) in_memory_mode: bool,
    pub(crate) ephemeral_cli_mode: bool,
    pub(crate) dialog_path_queue: VecDeque<PathBuf>,
    pub(crate) status_msg: String,
    pub(crate) allow_immediate_close: bool,
    pub(crate) discard_dirty_on_exit: bool,
    pub(crate) was_focused: bool,
    pub(crate) currently_focused: bool,
    pub(crate) focus_lost_since: Option<Instant>,
    pub(crate) last_ppp: f32,
    pub(crate) dpi_settle_frames: u8,
    pub(crate) dpi_epoch: u32,
    pub(crate) startup_window_settle_frames: u8,
    pub(crate) native_hwnd: Option<isize>,
    #[cfg(target_os = "macos")]
    pub(crate) native_macos_window: Option<crate::macos_native::MacWindowHandle>,
    pub(crate) native_menu_bar_active: bool,
    #[cfg(any(target_os = "macos", test))]
    pub(crate) macos_menu: crate::macos_native::MacMenuHost,
    pub(crate) keymap_revision: u64,
    pub(crate) last_dwm_theme: Option<crag_core::ResolvedTheme>,
    #[cfg(target_os = "macos")]
    pub(crate) last_macos_theme: Option<crag_core::ResolvedTheme>,
    pub(crate) system_color_scheme: Option<crag_core::SystemColorScheme>,
    pub(crate) system_theme_watcher: Option<crate::system_theme::SystemThemeWatcher>,
    #[cfg(any(target_os = "macos", test))]
    pub(crate) last_macos_document_edited: Option<bool>,
    #[cfg(any(target_os = "macos", test))]
    pub(crate) last_macos_title: Option<String>,
    #[cfg(any(target_os = "macos", test))]
    pub(crate) pending_macos_drag_release: bool,
    pub(crate) restore_saved_size_on_unmaximize: bool,
    pub(crate) last_auto_save_check: Instant,
    pub(crate) last_fs_poll: Instant,
    pub(crate) last_branch_poll: Instant,
    pub(crate) last_session_save: Instant,
    pub(crate) last_saved_session_fingerprint: Option<u128>,
    pub(crate) fs_wake_registered: bool,
    pub(crate) tail_poll_cursor: usize,
    pub(crate) deferred_tail_autosave: HashMap<BufferId, DeferredTailAutoSave>,
    pub(crate) shifted_v_keydown_seen: bool,
    pub(crate) raw_input_normalized_this_frame: bool,
    #[cfg(test)]
    pub(crate) test_persistence_dir: Option<PathBuf>,
    #[cfg(test)]
    pub(crate) last_copied_image_dims: Option<(usize, usize)>,
}

impl RuntimeHostState {
    pub(super) fn new(
        in_memory_mode: bool,
        system_clipboard: Option<arboard::Clipboard>,
        startup_window_settle_frames: u8,
    ) -> Self {
        let now = Instant::now();
        Self {
            last_clipboard: None,
            system_clipboard,
            in_memory_mode,
            ephemeral_cli_mode: false,
            dialog_path_queue: VecDeque::new(),
            status_msg: String::new(),
            allow_immediate_close: false,
            discard_dirty_on_exit: false,
            was_focused: true,
            currently_focused: true,
            focus_lost_since: None,
            last_ppp: 0.0,
            dpi_settle_frames: 0,
            dpi_epoch: 0,
            startup_window_settle_frames,
            native_hwnd: None,
            #[cfg(target_os = "macos")]
            native_macos_window: None,
            native_menu_bar_active: false,
            #[cfg(any(target_os = "macos", test))]
            macos_menu: crate::macos_native::MacMenuHost::default(),
            keymap_revision: 0,
            last_dwm_theme: None,
            #[cfg(target_os = "macos")]
            last_macos_theme: None,
            system_color_scheme: None,
            system_theme_watcher: None,
            #[cfg(any(target_os = "macos", test))]
            last_macos_document_edited: None,
            #[cfg(any(target_os = "macos", test))]
            last_macos_title: None,
            #[cfg(any(target_os = "macos", test))]
            pending_macos_drag_release: false,
            restore_saved_size_on_unmaximize: false,
            last_auto_save_check: now,
            last_fs_poll: now,
            last_branch_poll: now,
            last_session_save: now,
            last_saved_session_fingerprint: None,
            fs_wake_registered: false,
            tail_poll_cursor: 0,
            deferred_tail_autosave: HashMap::new(),
            shifted_v_keydown_seen: false,
            raw_input_normalized_this_frame: false,
            #[cfg(test)]
            test_persistence_dir: None,
            #[cfg(test)]
            last_copied_image_dims: None,
        }
    }
}
