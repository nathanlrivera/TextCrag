//! `TextCragApp` — top-level UI coordinator wiring `crag-core`, `crag-lang`, `crag-syntax`,
//! `crag-search`, and `crag-vcs` into the native Rust desktop editor.

mod actions;
mod context_actions;
mod diff_ops;
mod frame;
mod panels_and_popups;
mod session_io;
mod split_canvas;
mod state;
mod window_guard;
mod workers;

pub(crate) use state::{
    BufferImageEntry, BufferImageKey, DeferredTailAutoSave, DiffMergeRegistry, FocusTarget,
    ImageCacheState, InMemoryImageMeta, ModalState, PanelDockState, PendingCloseAction,
    PendingEncodingAction, PendingGitConfirm, RuntimeHostState, SyntaxCacheState, VcsState,
    WorkspaceState,
};
pub(crate) use workers::{BackgroundWorkers, CachedBufferLanguage, ImageDecodeTarget};

#[cfg(test)]
mod tests;

use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec, DiffTabState, MergeTabState};
use crate::theme::{install_app_fonts, ThemePalette};
use crate::widgets::editor_viewport::editor_line_height;
use crate::widgets::stripe::{StripeSide, ToolWindowId};
use crate::widgets::tabs_and_splits::{DiffTabId, MergeTabId, TabKind};

use crag_core::{
    AppConfig, BufferId, Caret, CaretSet, ClipboardPayload, EditorConfigProps, FileEncoding,
    KeymapRegistry, SaveBatchResult, TextBuffer,
};
use crag_syntax::{LanguageId, SyntaxSnapshot};
use crag_vcs::{CommitGraphRow, FileVcsStatus, GitWorkspace, HistoryTargetKind};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use workers::{
    execute_git_job, CommitOutcome, GitJob, GitResult, GitSubmitOutcome, ImageDecodeJob,
    ImageDecodeResult, ImageDecodeSource, SyntaxInputKey, SyntaxJob, SyntaxResult,
};

fn absolutize_cli_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    }
}

fn existing_ancestor_dir(path: &Path) -> Option<PathBuf> {
    let abs = absolutize_cli_path(path);
    let mut cur = abs.parent();
    while let Some(dir) = cur {
        if dir.is_dir() {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

/// Root application state for the `TextCrag` desktop editor.
pub(crate) struct TextCragApp {
    /// Persisted user configuration and active keymap.
    pub(crate) cfg: AppConfig,
    pub(crate) keymap: KeymapRegistry,
    pub(crate) workers: BackgroundWorkers,

    /// Cohesive domain sub-states.
    pub(crate) workspace: WorkspaceState,
    pub(crate) syntax: SyntaxCacheState,
    pub(crate) vcs: VcsState,
    pub(crate) diff_merge: DiffMergeRegistry,
    pub(crate) panels: PanelDockState,
    pub(crate) modals: ModalState,
    pub(crate) runtime: RuntimeHostState,
}

impl TextCragApp {
    pub(crate) fn new(
        initial_target: Option<PathBuf>,
        initial_line: Option<usize>,
        initial_col: Option<usize>,
        in_memory_mode: bool,
    ) -> Self {
        let cfg = if in_memory_mode {
            AppConfig::default()
        } else {
            AppConfig::load()
        };
        Self::new_with_config(
            cfg,
            initial_target,
            initial_line,
            initial_col,
            in_memory_mode,
        )
    }

    pub(crate) fn new_with_config(
        cfg: AppConfig,
        initial_target: Option<PathBuf>,
        initial_line: Option<usize>,
        initial_col: Option<usize>,
        in_memory_mode: bool,
    ) -> Self {
        let keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
        let startup_window_settle_frames = if cfg.window_maximized { 5 } else { 0 };

        let system_clipboard = if in_memory_mode {
            None
        } else {
            arboard::Clipboard::new().ok()
        };

        let show_keymap_picker = !in_memory_mode && !cfg.keymap_onboarded;
        let modals = ModalState {
            show_keymap_picker,
            ..ModalState::default()
        };

        let mut app = Self {
            cfg,
            keymap,
            workers: BackgroundWorkers::new(in_memory_mode),
            workspace: WorkspaceState::default(),
            syntax: SyntaxCacheState::default(),
            vcs: VcsState::default(),
            diff_merge: DiffMergeRegistry::default(),
            panels: PanelDockState::default(),
            modals,
            runtime: RuntimeHostState::new(
                in_memory_mode,
                system_clipboard,
                startup_window_settle_frames,
            ),
        };

        if let Some(target) = initial_target {
            if target.is_dir() {
                app.open_project_folder(target, false);
            } else if !target.as_os_str().is_empty() {
                // Standalone single-file mode (existing or not-yet-created file path)
                app.panels.open_left_tw = None;
                if let Some(ancestor) = existing_ancestor_dir(&target) {
                    if let Some(gw) = GitWorkspace::discover(&ancestor) {
                        app.vcs.git = Some(gw);
                        app.workers.bump_git_repo_gen();
                        app.refresh_git_state();
                    }
                }
                app.open_cli_file_at(&target, initial_line, initial_col);
            }
        } else if !in_memory_mode
            && !app.cfg.last_project_closed
            && app.try_restore_default_session()
        {
            // Restored previous Hot-Exit workspace session
        } else if let Some(reopen_dir) = app.cfg.startup_project_to_reopen() {
            app.open_project_folder(reopen_dir, false);
        } else if !in_memory_mode && !app.cfg.last_project_closed {
            if let Ok(cwd) = std::env::current_dir() {
                if cwd.join("Cargo.toml").is_file() || cwd.join(".git").exists() {
                    app.open_project_folder(cwd, false);
                }
            }
        }

        app
    }

    /// Opens an additional CLI positional target (file or directory) in the existing app instance.
    pub(crate) fn open_additional_cli_target(
        &mut self,
        target: &Path,
        line: Option<usize>,
        col: Option<usize>,
    ) {
        if target.is_dir() {
            if self.workspace.project_root.is_none() {
                self.open_project_folder(target.to_path_buf(), false);
            }
        } else if !target.as_os_str().is_empty() {
            if self.workspace.project_root.is_none() {
                self.panels.open_left_tw = None;
                if self.vcs.git.is_none() {
                    if let Some(ancestor) = existing_ancestor_dir(target) {
                        if let Some(gw) = GitWorkspace::discover(&ancestor) {
                            self.vcs.git = Some(gw);
                            self.workers.bump_git_repo_gen();
                            self.refresh_git_state();
                        }
                    }
                }
            }
            self.open_cli_file_at(target, line, col);
        }
    }

    pub(crate) fn set_ephemeral_cli_mode(&mut self, ephemeral: bool) {
        self.runtime.ephemeral_cli_mode = ephemeral;
    }

    pub(crate) fn set_restore_saved_size_on_unmaximize(&mut self, restore: bool) {
        self.runtime.restore_saved_size_on_unmaximize = restore;
    }

    pub(crate) fn set_native_hwnd(&mut self, hwnd: Option<isize>) {
        self.runtime.native_hwnd = hwnd;
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn enable_macos_native_chrome(
        &mut self,
        egui_ctx: egui::Context,
        ns_window: Option<crate::macos_native::MacWindowHandle>,
    ) {
        self.runtime.native_macos_window = ns_window;
        self.runtime.native_menu_bar_active = self.runtime.macos_menu.activate(egui_ctx);
    }

    pub(crate) fn set_cli_merge_resolved(&mut self, flag: Arc<AtomicBool>) {
        self.diff_merge.cli_merge_resolved = Some(flag);
    }

    pub(crate) fn configure_cli_merge_session(&mut self) {
        self.diff_merge.cli_merge_mode = true;
        self.diff_merge.cli_merge_resolved = Some(Arc::new(AtomicBool::new(false)));
    }

    pub(crate) fn hide_left_tool_window(&mut self) {
        self.panels.open_left_tw = None;
    }

    pub(crate) fn attach_discovered_git(&mut self, gw: GitWorkspace) {
        let st = gw.head_branch_status();
        if st.valid_worktree {
            self.vcs.cached_branch = Some(st.branch);
            self.vcs.cached_ahead_behind = st.ahead_behind;
            self.vcs.git = Some(gw);
        } else {
            self.detach_missing_git_repo();
        }
    }

    fn detach_missing_git_repo(&mut self) {
        self.vcs.clear_for_project_close();
        self.workers.bump_git_repo_gen();
        self.diff_merge.clear_staged_hunk_caches();
        self.panels.clear_git_ui_state_preserving_draft();
        self.modals.clear_git_dialogs_for_project_close();
    }

    pub(crate) fn auto_save_enabled(&self) -> bool {
        self.cfg.auto_save_on_focus_loss || self.cfg.auto_save_idle_enabled
    }

    pub(super) fn save_config(&self) {
        if self.runtime.in_memory_mode || self.runtime.ephemeral_cli_mode {
            return;
        }
        #[cfg(test)]
        if let Some(ref dir) = self.runtime.test_persistence_dir {
            let _ = self.cfg.save_to_path(&dir.join("settings.toml"));
            return;
        }
        let _ = self.cfg.save();
    }

    pub(super) fn pick_save_file_dialog(
        &mut self,
        start_dir: Option<&Path>,
        default_name: Option<&str>,
    ) -> Option<PathBuf> {
        if self.runtime.in_memory_mode {
            return self.runtime.dialog_path_queue.pop_front();
        }
        let mut dlg = rfd::FileDialog::new();
        if let Some(dir) = start_dir {
            dlg = dlg.set_directory(dir);
        }
        if let Some(name) = default_name {
            dlg = dlg.set_file_name(name);
        }
        dlg.save_file()
    }

    pub(super) fn pick_file_dialog(&mut self, start_dir: Option<&Path>) -> Option<PathBuf> {
        if self.runtime.in_memory_mode {
            return self.runtime.dialog_path_queue.pop_front();
        }
        let mut dlg = rfd::FileDialog::new();
        if let Some(dir) = start_dir {
            dlg = dlg.set_directory(dir);
        }
        dlg.pick_file()
    }

    pub(super) fn pick_folder_dialog(&mut self) -> Option<PathBuf> {
        if self.runtime.in_memory_mode {
            return self.runtime.dialog_path_queue.pop_front();
        }
        rfd::FileDialog::new().pick_folder()
    }

    pub(crate) fn open_project_folder(&mut self, root: PathBuf, sync_index: bool) {
        let canon = crag_core::canonicalize_loose(&root);
        self.workspace.project_root = Some(canon.clone());
        self.cfg.last_project = Some(canon.clone());
        self.cfg.last_project_closed = false;
        self.cfg.add_recent_project(canon.clone());
        self.save_config();
        self.workspace.vfs.watch_root(&canon);

        if sync_index {
            self.workspace.workspace_index.rebuild_sync(&canon);
        } else {
            self.workspace.workspace_index.rebuild_async(canon.clone());
        }

        self.vcs.clear_for_project_close();
        self.diff_merge.clear_staged_hunk_caches();
        self.syntax.markdown_cache.clear();
        self.clear_markdown_image_cache();
        self.panels.clear_project_ui_state();
        self.panels.open_left_tw = Some(ToolWindowId::Project);
        self.panels.project_tree.expanded.insert(canon.clone());
        self.panels.project_tree.invalidate_dir_cache();
        self.modals.clear_git_dialogs_for_project_close();
        self.vcs.git = GitWorkspace::discover(&canon);
        self.workers.bump_git_repo_gen();
        self.refresh_git_state();
        self.runtime.status_msg = format!("Opened workspace: {}", canon.display());
    }

    pub(super) fn clear_deferred_focus_loss_autosaves(&mut self) {
        self.runtime.deferred_tail_autosave.retain(|_, pending| {
            pending.focus_loss = false;
            pending.idle
        });
    }

    pub(crate) fn resolved_theme(&self) -> crag_core::ResolvedTheme {
        self.cfg.theme.resolve(self.runtime.system_color_scheme)
    }

    pub(crate) fn set_system_color_scheme(&mut self, scheme: Option<crag_core::SystemColorScheme>) {
        self.runtime.system_color_scheme = scheme;
    }

    pub(crate) fn start_system_theme_watcher(&mut self, ctx: egui::Context) {
        if self.runtime.in_memory_mode {
            return;
        }
        self.runtime.system_theme_watcher = crate::system_theme::SystemThemeWatcher::start(ctx);
    }

    pub(super) fn poll_background_workers(&mut self, ctx: &egui::Context) {
        self.workers.register_repaint_ctx(ctx);
        if let Some(watcher) = &self.runtime.system_theme_watcher {
            if let Some(latest) = watcher.poll_latest() {
                self.runtime.system_color_scheme = latest;
            }
        }
        if !self.runtime.fs_wake_registered {
            self.runtime.fs_wake_registered = true;
            let wake_ctx = ctx.clone();
            self.workspace
                .vfs
                .set_fs_wake_callback(Arc::new(move || wake_ctx.request_repaint()));
        }
        // Refresh current focus before draining tail results so a focus-loss autosave
        // never fires on the same frame the window regains focus.
        let focused_now = ctx.input(|i| i.focused);
        self.runtime.currently_focused = focused_now;
        if focused_now {
            self.clear_deferred_focus_loss_autosaves();
        }
        self.drain_background_results();
    }

    /// Drains all completed background syntax, Git, Follow Tail, and image decode results into UI caches.
    pub(crate) fn drain_background_results(&mut self) {
        for res in self.workers.drain_syntax_results() {
            self.apply_syntax_result(res);
        }
        for res in self.workers.drain_git_results() {
            self.apply_git_result(res);
        }
        for res in self.workers.drain_tail_results() {
            self.apply_tail_result(res);
        }
        for res in self.workers.drain_image_results() {
            self.apply_image_result(res);
        }
    }

    fn apply_image_result(&mut self, res: ImageDecodeResult) {
        if !self
            .workers
            .is_latest_image_result(res.target, res.request_gen)
        {
            return;
        }
        match res.target {
            ImageDecodeTarget::Buffer(bid) => {
                let Some(mut key) = res.buffer_key else {
                    return;
                };
                let matches_buf = self.workspace.vfs.get(bid).is_some_and(|b| {
                    b.path == key.path
                        && b.disk_len == key.disk_len
                        && b.version == key.buffer_version
                });
                if !matches_buf {
                    return;
                }
                let state = match res.outcome {
                    Ok(asset) => {
                        if key.svg_raster_max_side == 0 && asset.raster_max_side > 0 {
                            key.svg_raster_max_side = asset.raster_max_side;
                        }
                        crate::widgets::image_viewer::ImageLoadState::Ready(asset)
                    }
                    Err(err) => crate::widgets::image_viewer::ImageLoadState::Error(err),
                };
                self.workspace
                    .image_cache
                    .entries
                    .insert(bid, BufferImageEntry { key, state });
            }
            ImageDecodeTarget::DiffSide { did, is_right } => {
                if let Some(diff) = self.diff_merge.diff_tabs.get_mut(&did) {
                    if let Some(ref mut im) = diff.image_diff {
                        im.apply_decoded_side(is_right, res.diff_generation, res.outcome);
                    }
                }
            }
            ImageDecodeTarget::MarkdownAsset(slot) => {
                if let Some(path) = self
                    .workspace
                    .image_cache
                    .markdown_slot_to_path
                    .get(&slot)
                    .cloned()
                {
                    let state = match res.outcome {
                        Ok(asset) => crate::widgets::image_viewer::ImageLoadState::Ready(asset),
                        Err(err) => crate::widgets::image_viewer::ImageLoadState::Error(err),
                    };
                    self.workspace
                        .image_cache
                        .markdown_images
                        .insert(path.clone(), state);
                    self.workspace.image_cache.touch_markdown_image(&path);
                }
            }
        }
    }

    /// Invalidates any cached Markdown local image matching or nested underneath `path`,
    /// retiring worker targets and clearing tab GPU texture caches if anything was evicted.
    pub(crate) fn invalidate_markdown_image_path(&mut self, path: &Path) {
        let retired = self
            .workspace
            .image_cache
            .invalidate_markdown_image_path(path);
        if !retired.is_empty() {
            for slot in retired {
                self.workers
                    .retire_image_target(ImageDecodeTarget::MarkdownAsset(slot));
            }
            self.workspace.clear_all_markdown_view_textures();
        }
    }

    /// Clears all cached Markdown local images, retires every worker slot target, and drops
    /// uploaded inline preview GPU textures across all open tabs.
    pub(crate) fn clear_markdown_image_cache(&mut self) {
        let retired = self.workspace.image_cache.clear_markdown_images();
        for slot in retired {
            self.workers
                .retire_image_target(ImageDecodeTarget::MarkdownAsset(slot));
        }
        self.workspace.clear_all_markdown_view_textures();
    }

    /// Returns the base directory used to resolve relative Markdown links and local images for
    /// `bid`: the file's parent for disk-backed buffers, `<repo_root>/<rel_path>`'s parent for
    /// Git history revision buffers, or `None` for untitled buffers (never process CWD).
    pub(crate) fn effective_markdown_base_dir(&self, bid: BufferId) -> Option<PathBuf> {
        if let Some(parent) = self
            .workspace
            .vfs
            .get(bid)
            .and_then(|b| b.path.as_deref())
            .and_then(Path::parent)
        {
            return Some(parent.to_path_buf());
        }
        if let Some(rel_path) = self.vcs.revision_rel_path_for_buffer(bid) {
            let repo_root = self
                .vcs
                .git
                .as_ref()
                .map(GitWorkspace::workdir)
                .or(self.workspace.project_root.as_deref());
            if let Some(root) = repo_root {
                return root.join(rel_path).parent().map(Path::to_path_buf);
            }
        }
        None
    }

    /// Parses and caches the [`MarkdownDocument`] for `bid` when needed and dispatches off-thread
    /// decodes for any uncached local raster/SVG images referenced in the document.
    pub(super) fn ensure_markdown_preview_ready(&mut self, bid: BufferId, ppp: f32) {
        let base_dir = self.effective_markdown_base_dir(bid);
        {
            let Some(buf) = self.workspace.vfs.get(bid) else {
                return;
            };
            let key = crate::widgets::markdown_preview::MarkdownDocCacheKey {
                buffer_version: buf.version,
                base_dir: base_dir.clone(),
                project_root: self.workspace.project_root.clone(),
            };
            let hit = self
                .syntax
                .markdown_cache
                .get(&bid)
                .is_some_and(|(k, _)| *k == key);
            if !hit {
                let doc = Arc::new(crate::widgets::markdown_preview::parse_markdown_rope(
                    &buf.rope,
                    base_dir.as_deref(),
                    self.workspace.project_root.as_deref(),
                ));
                self.syntax.markdown_cache.insert(bid, (key, doc));
            }
        }

        let mut missing_reqs = Vec::new();
        if let Some((_, doc)) = self.syntax.markdown_cache.get(&bid) {
            for req in &doc.local_images {
                if self
                    .workspace
                    .image_cache
                    .markdown_images
                    .contains_key(&req.path)
                {
                    self.workspace.image_cache.touch_markdown_image(&req.path);
                } else {
                    missing_reqs.push(req.clone());
                }
            }
        }

        for req in missing_reqs {
            if self
                .workspace
                .image_cache
                .markdown_images
                .contains_key(&req.path)
            {
                self.workspace.image_cache.touch_markdown_image(&req.path);
                continue;
            }
            let (slot_opt, retired) = self
                .workspace
                .image_cache
                .alloc_markdown_image_slot(&req.path);
            for retired_slot in retired {
                self.workers
                    .retire_image_target(ImageDecodeTarget::MarkdownAsset(retired_slot));
            }
            let Some(slot) = slot_opt else {
                break;
            };
            self.workspace.image_cache.markdown_images.insert(
                req.path.clone(),
                crate::widgets::image_viewer::ImageLoadState::Loading,
            );
            let job = ImageDecodeJob {
                target: ImageDecodeTarget::MarkdownAsset(slot),
                request_gen: 0,
                buffer_key: None,
                diff_generation: 0,
                source: ImageDecodeSource::ContainedDiskPath {
                    path: req.path,
                    allowed_roots: req.allowed_roots,
                    svg_raster_max_side: 1024,
                    initial_ppp: ppp,
                },
                load_system_fonts: !self.runtime.in_memory_mode,
            };
            if let Some(res) = self.workers.submit_image_decode(job) {
                self.apply_image_result(res);
            }
        }
    }

    pub(super) fn request_diff_image_refreshes(&mut self, did: DiffTabId, ppp: f32) {
        let mut jobs = Vec::new();
        if let Some(diff) = self.diff_merge.diff_tabs.get_mut(&did) {
            let left_ver = diff.left_buf.version;
            let right_ver = diff.right_buf.version;
            let Some(ref mut im) = diff.image_diff else {
                return;
            };
            if !im.visual_mode {
                return;
            }
            let diff_gen = im.generation;
            let zoom = im.shared_view.last_effective_zoom;

            for is_right in [false, true] {
                let target = ImageDecodeTarget::DiffSide { did, is_right };
                let (side, buf_ref, buf_ver) = if is_right {
                    (&mut im.right, &diff.right_buf, right_ver)
                } else {
                    (&mut im.left, &diff.left_buf, left_ver)
                };
                match &side.source {
                    crate::popups::diff_and_merge::ImageDiffSideSource::Missing => {}
                    crate::popups::diff_and_merge::ImageDiffSideSource::LiveSvgBuffer {
                        path_hint,
                        allow_disk_resources,
                    } => {
                        let max_side = side.ready_asset().map_or(0, |a| {
                            crate::widgets::image_viewer::quantize_svg_raster_max_side(
                                a.natural_width.max(1) as f32,
                                a.natural_height.max(1) as f32,
                                zoom,
                                ppp,
                            )
                        });
                        if side.last_svg_version == buf_ver
                            && (max_side == 0 || side.last_svg_max_side == max_side)
                            && !matches!(
                                side.state,
                                crate::widgets::image_viewer::ImageLoadState::Loading
                            )
                        {
                            continue;
                        }
                        if self.workers.is_image_pending(target)
                            && side.last_svg_version == buf_ver
                            && side.last_svg_max_side == max_side
                        {
                            continue;
                        }
                        side.last_svg_version = buf_ver;
                        side.last_svg_max_side = max_side;
                        let byte_len = buf_ref.rope.len_bytes() as u64;
                        if byte_len > crate::widgets::image_viewer::MAX_SVG_SOURCE_BYTES {
                            side.texture.clear();
                            side.state =
                                crate::widgets::image_viewer::ImageLoadState::Error(format!(
                                    "SVG exceeds maximum supported preview size ({} > {})",
                                    crate::widgets::image_viewer::format_byte_size(byte_len),
                                    crate::widgets::image_viewer::format_byte_size(
                                        crate::widgets::image_viewer::MAX_SVG_SOURCE_BYTES
                                    )
                                ));
                            continue;
                        }
                        let resources_dir = (*allow_disk_resources)
                            .then(|| path_hint.as_deref().and_then(Path::parent))
                            .flatten()
                            .filter(|p| p.is_absolute())
                            .map(Path::to_path_buf);
                        jobs.push(ImageDecodeJob {
                            target,
                            request_gen: 0,
                            buffer_key: None,
                            diff_generation: diff_gen,
                            source: ImageDecodeSource::SvgText {
                                text: Arc::from(buf_ref.text()),
                                resources_dir,
                                raster_max_side: max_side,
                                initial_ppp: ppp,
                            },
                            load_system_fonts: !self.runtime.in_memory_mode,
                        });
                    }
                    crate::popups::diff_and_merge::ImageDiffSideSource::DiskPath {
                        path, ..
                    } => {
                        let is_svg =
                            crate::widgets::image_viewer::detect_image_format_from_path(path)
                                .is_some_and(crate::widgets::image_viewer::ImageFormatKind::is_svg);
                        let max_side = if is_svg {
                            side.ready_asset().map_or(0, |a| {
                                crate::widgets::image_viewer::quantize_svg_raster_max_side(
                                    a.natural_width.max(1) as f32,
                                    a.natural_height.max(1) as f32,
                                    zoom,
                                    ppp,
                                )
                            })
                        } else {
                            0
                        };
                        let already_done =
                            !matches!(
                                side.state,
                                crate::widgets::image_viewer::ImageLoadState::Loading
                            ) && (!is_svg || max_side == 0 || side.last_svg_max_side == max_side);
                        if already_done || self.workers.is_image_pending(target) {
                            continue;
                        }
                        if is_svg {
                            side.last_svg_max_side = max_side;
                        }
                        jobs.push(ImageDecodeJob {
                            target,
                            request_gen: 0,
                            buffer_key: None,
                            diff_generation: diff_gen,
                            source: ImageDecodeSource::DiskPath {
                                path: path.clone(),
                                svg_raster_max_side: max_side,
                                initial_ppp: ppp,
                            },
                            load_system_fonts: !self.runtime.in_memory_mode,
                        });
                    }
                    crate::popups::diff_and_merge::ImageDiffSideSource::RawBytes {
                        bytes,
                        path_hint,
                        format_hint,
                    } => {
                        let is_svg = side.ready_asset().is_some_and(|a| a.format.is_svg())
                            || format_hint
                                .is_some_and(crate::widgets::image_viewer::ImageFormatKind::is_svg)
                            || path_hint.as_deref().is_some_and(|p| {
                                crate::widgets::image_viewer::detect_image_format_from_path(p)
                                    .is_some_and(
                                        crate::widgets::image_viewer::ImageFormatKind::is_svg,
                                    )
                            });
                        let max_side = if is_svg {
                            side.ready_asset().map_or(0, |a| {
                                crate::widgets::image_viewer::quantize_svg_raster_max_side(
                                    a.natural_width.max(1) as f32,
                                    a.natural_height.max(1) as f32,
                                    zoom,
                                    ppp,
                                )
                            })
                        } else {
                            0
                        };
                        let already_done =
                            !matches!(
                                side.state,
                                crate::widgets::image_viewer::ImageLoadState::Loading
                            ) && (!is_svg || max_side == 0 || side.last_svg_max_side == max_side);
                        if already_done || self.workers.is_image_pending(target) {
                            continue;
                        }
                        if is_svg {
                            side.last_svg_max_side = max_side;
                        }
                        jobs.push(ImageDecodeJob {
                            target,
                            request_gen: 0,
                            buffer_key: None,
                            diff_generation: diff_gen,
                            source: ImageDecodeSource::RawBytes {
                                bytes: Arc::clone(bytes),
                                path_hint: path_hint.clone(),
                                format_hint: *format_hint,
                                svg_raster_max_side: max_side,
                                initial_ppp: ppp,
                                allow_disk_resources: false,
                            },
                            load_system_fonts: !self.runtime.in_memory_mode,
                        });
                    }
                }
            }
        }
        for job in jobs {
            if let Some(res) = self.workers.submit_image_decode(job) {
                self.apply_image_result(res);
            }
        }
    }

    pub(super) fn request_buffer_image_refresh(
        &mut self,
        bid: BufferId,
        svg_raster_max_side: u32,
        ppp: f32,
    ) -> Option<std::time::Duration> {
        let buf = self.workspace.vfs.get(bid)?;
        let fmt = self
            .workspace
            .image_cache
            .detect_buffer_image_format(bid, buf)?;
        let target_max_side = if fmt.is_svg() {
            if svg_raster_max_side == 0 {
                0
            } else {
                svg_raster_max_side.clamp(64, 4096)
            }
        } else {
            0
        };
        let key = BufferImageKey {
            path: buf.path.clone(),
            disk_len: buf.disk_len,
            buffer_version: buf.version,
            svg_raster_max_side: target_max_side,
        };
        if self
            .workspace
            .image_cache
            .entries
            .get(&bid)
            .is_some_and(|e| {
                !matches!(
                    e.state,
                    crate::widgets::image_viewer::ImageLoadState::Loading
                ) && e.key.path == key.path
                    && e.key.disk_len == key.disk_len
                    && e.key.buffer_version == key.buffer_version
                    && (target_max_side == 0 || e.key.svg_raster_max_side == target_max_side)
            })
        {
            self.workspace.image_cache.svg_edit_debounce.remove(&bid);
            return None;
        }
        let target = ImageDecodeTarget::Buffer(bid);
        if self.workers.is_image_pending_with_key(target, &key) {
            return None;
        }

        // Keep an existing Ready or Error SVG state visible across live XML edits and zoom bucket
        // changes so typing in Split mode (even mid-tag) or zooming never flashes a loading screen.
        let keep_prev_while_rerastering = fmt.is_svg()
            && self
                .workspace
                .image_cache
                .entries
                .get(&bid)
                .is_some_and(|e| {
                    e.key.path == key.path
                        && !matches!(
                            e.state,
                            crate::widgets::image_viewer::ImageLoadState::Loading
                        )
                });

        // Debounce rapid live XML edits (~80ms) in async mode while keeping sync tests instant.
        let is_live_svg_edit = keep_prev_while_rerastering
            && self
                .workspace
                .image_cache
                .entries
                .get(&bid)
                .is_some_and(|e| e.key.buffer_version != key.buffer_version);
        if is_live_svg_edit && !self.workers.is_sync_mode() {
            let now = std::time::Instant::now();
            let entry = self
                .workspace
                .image_cache
                .svg_edit_debounce
                .entry(bid)
                .or_insert_with(|| {
                    (
                        key.buffer_version,
                        now + std::time::Duration::from_millis(80),
                    )
                });
            if entry.0 != key.buffer_version {
                *entry = (
                    key.buffer_version,
                    now + std::time::Duration::from_millis(80),
                );
            }
            if now < entry.1 {
                return Some(entry.1.saturating_duration_since(now));
            }
            self.workspace.image_cache.svg_edit_debounce.remove(&bid);
        }

        let is_svg_revision = matches!(
            self.workspace.image_cache.in_memory_meta.get(&bid),
            Some(InMemoryImageMeta::SvgRevision)
        );
        let source = if fmt.is_svg() {
            let byte_len = buf.rope.len_bytes() as u64;
            if byte_len > crate::widgets::image_viewer::MAX_SVG_SOURCE_BYTES {
                self.workspace.image_cache.svg_edit_debounce.remove(&bid);
                self.workers.clear_image_pending_for_buffer(bid);
                self.workspace.image_cache.entries.insert(
                    bid,
                    BufferImageEntry {
                        key,
                        state: crate::widgets::image_viewer::ImageLoadState::Error(format!(
                            "SVG exceeds maximum supported preview size ({} > {})",
                            crate::widgets::image_viewer::format_byte_size(byte_len),
                            crate::widgets::image_viewer::format_byte_size(
                                crate::widgets::image_viewer::MAX_SVG_SOURCE_BYTES
                            )
                        )),
                    },
                );
                return None;
            }
            let resources_dir = (!is_svg_revision)
                .then(|| buf.path.as_deref().and_then(Path::parent))
                .flatten()
                .filter(|p| p.is_absolute())
                .map(Path::to_path_buf);
            ImageDecodeSource::SvgText {
                text: Arc::from(buf.text()),
                resources_dir,
                raster_max_side: target_max_side,
                initial_ppp: ppp,
            }
        } else if let Some(InMemoryImageMeta::RasterBytes { format, bytes }) =
            self.workspace.image_cache.in_memory_meta.get(&bid)
        {
            ImageDecodeSource::RawBytes {
                bytes: Arc::clone(bytes),
                path_hint: buf.path.clone(),
                format_hint: Some(*format),
                svg_raster_max_side: target_max_side,
                initial_ppp: ppp,
                allow_disk_resources: false,
            }
        } else {
            let path = buf.path.clone()?;
            ImageDecodeSource::DiskPath {
                path,
                svg_raster_max_side: target_max_side,
                initial_ppp: ppp,
            }
        };

        if !keep_prev_while_rerastering {
            self.workspace.image_cache.entries.insert(
                bid,
                BufferImageEntry {
                    key: key.clone(),
                    state: crate::widgets::image_viewer::ImageLoadState::Loading,
                },
            );
        }

        let job = ImageDecodeJob {
            target,
            request_gen: 0,
            buffer_key: Some(key),
            diff_generation: 0,
            source,
            load_system_fonts: !self.runtime.in_memory_mode,
        };
        if let Some(res) = self.workers.submit_image_decode(job) {
            self.apply_image_result(res);
        }
        None
    }

    pub(super) fn copy_color_image_to_clipboard(&mut self, img: &egui::ColorImage) {
        let [width, height] = img.resolution();
        if let Some(ref mut cb) = self.runtime.system_clipboard {
            let rgba = crate::widgets::image_viewer::color_image_to_unmultiplied_rgba(img);
            let data = arboard::ImageData {
                width,
                height,
                bytes: std::borrow::Cow::Owned(rgba),
            };
            if let Err(err) = cb.set_image(data) {
                self.runtime.status_msg = format!("Failed to copy image: {err}");
                return;
            }
        } else {
            #[cfg(not(test))]
            {
                self.runtime.status_msg =
                    "Failed to copy image: system clipboard unavailable".into();
                return;
            }
        }
        #[cfg(test)]
        {
            self.runtime.last_copied_image_dims = Some((width, height));
        }
        self.runtime.status_msg = format!("Copied image ({width} x {height}) to clipboard");
    }

    pub(super) fn toggle_follow_tail_for_buffer(&mut self, bid: BufferId) {
        let Some(new_state) = self.workspace.vfs.get_mut(bid).map(|buf| {
            buf.follow_tail = !buf.follow_tail;
            if !buf.follow_tail {
                buf.reset_tail_state();
            }
            buf.follow_tail
        }) else {
            return;
        };
        if !new_state {
            self.runtime.deferred_tail_autosave.remove(&bid);
        }
        // Always invalidate any in-flight tail job on toggle (OFF or ON) so a result captured
        // prior to toggling OFF and back ON is rejected.
        self.workers.clear_tail_pending(bid);
        self.runtime.status_msg =
            format!("Follow Log Tail: {}", if new_state { "ON" } else { "OFF" });
    }

    pub(super) fn request_tail_poll(&mut self, bid: BufferId, req: crag_core::TailPollRequest) {
        if let Some(res) = self.workers.submit_tail(bid, req) {
            self.apply_tail_result(res);
        }
    }

    fn apply_tail_result(&mut self, res: workers::TailPollResult) {
        enum DirtyTailConflict {
            Bytes(PathBuf, Vec<u8>, crag_core::DiskSnapshot),
            Text(PathBuf, String, crag_core::DiskSnapshot),
        }

        if !self.workers.is_latest_tail_result(res.bid, res.request_gen) {
            return;
        }
        let bid = res.bid;
        let Some(is_dirty) = self
            .workspace
            .vfs
            .get(bid)
            .filter(|b| b.tail_poll_request_matches(&res.request))
            .map(TextBuffer::is_dirty)
        else {
            return;
        };

        let dirty_conflict = match &res.outcome {
            crag_core::TailPollOutcome::DirtyPrefixChanged {
                path,
                disk_bytes: Some(bytes),
                disk_snapshot: Some(snap),
            } => Some(DirtyTailConflict::Bytes(
                path.clone(),
                bytes.clone(),
                snap.clone(),
            )),
            crag_core::TailPollOutcome::RotatedReload { loaded, .. } if is_dirty => loaded
                .conflict_text_and_snapshot()
                .map(|(text, snap)| DirtyTailConflict::Text(res.request.path.clone(), text, snap)),
            _ => None,
        };
        let disk_issue_outcome = match &res.outcome {
            crag_core::TailPollOutcome::FileMissing { path } => {
                Some((path.clone(), crag_core::TailDiskIssue::Missing))
            }
            crag_core::TailPollOutcome::FileUnreadable { path, error } => Some((
                path.clone(),
                crag_core::TailDiskIssue::Unreadable(error.clone()),
            )),
            _ => None,
        };
        let refreshed_dismissed_mtime = match &res.outcome {
            crag_core::TailPollOutcome::NoChange {
                refreshed_dismissed_mtime,
                ..
            } => *refreshed_dismissed_mtime,
            _ => None,
        };
        let rotated = matches!(
            res.outcome,
            crag_core::TailPollOutcome::RotatedReload { .. }
        );
        let changed = self
            .workspace
            .vfs
            .get_mut(bid)
            .is_some_and(|b| b.apply_tail_poll_outcome(&res.request, res.outcome));

        if let Some(mtime) = refreshed_dismissed_mtime {
            if let Some(ref dismissed) = res.request.dismissed_conflict {
                self.workspace
                    .vfs
                    .refresh_dismissed_conflict_mtime(bid, dismissed, mtime);
            }
        }
        if is_dirty {
            match dirty_conflict {
                Some(DirtyTailConflict::Bytes(path, bytes, snap)) => {
                    self.workspace
                        .vfs
                        .queue_conflict_from_disk_bytes(bid, path, &bytes, snap);
                }
                Some(DirtyTailConflict::Text(path, text, snap)) => {
                    self.workspace
                        .vfs
                        .queue_conflict_from_disk_text(bid, path, text, snap);
                    if let Some(buf) = self.workspace.vfs.get_mut(bid) {
                        buf.acknowledge_tail_verify_epoch(res.request.verify_epoch);
                    }
                }
                None => {}
            }
        }

        if let Some((path, issue)) = disk_issue_outcome {
            let had_deferred = self.runtime.deferred_tail_autosave.remove(&bid).is_some();
            if is_dirty {
                let already_reported = self
                    .workspace
                    .vfs
                    .get(bid)
                    .is_some_and(TextBuffer::tail_disk_issue_reported);
                if had_deferred || !already_reported {
                    if let Some(buf) = self.workspace.vfs.get_mut(bid) {
                        buf.mark_tail_disk_issue_reported();
                    }
                    self.record_saved_batch(SaveBatchResult {
                        saved: Vec::new(),
                        errors: vec![(path, issue.save_error_message())],
                        deferred_tail: Vec::new(),
                    });
                }
            }
            return;
        }

        if changed {
            if self.workspace.vfs.get(bid).is_some_and(|b| !b.is_dirty()) {
                self.workspace.vfs.clear_conflict(bid);
            }
            if rotated {
                self.workers.remove_syntax_tree(bid);
            }
            self.syntax.invalidate_buffer(bid);
            self.workspace.image_cache.invalidate_decoded_only(bid);
            self.workers.clear_syntax_pending(bid);
            self.workers.clear_image_pending_for_buffer(bid);
            self.invalidate_find_bars_for_buffer(bid);
            self.request_syntax_refresh(bid);
            if let Some((total_l, max_ch)) = self
                .workspace
                .vfs
                .get(bid)
                .map(|b| (b.len_lines(), b.len_chars()))
            {
                let lh = editor_line_height(&self.cfg);
                let mut gids = Vec::new();
                self.workspace.splits.group_ids(&mut gids);
                for gid in gids {
                    if let Some(group) = self.workspace.splits.find_group_mut(gid) {
                        for tab in &mut group.tabs {
                            if tab.buffer_id() == Some(bid) {
                                tab.view.carets.clamp(max_ch);
                                tab.view.scroll_to_line(total_l.saturating_sub(1), lh);
                            }
                        }
                    }
                }
            }
        }

        // Complete any idle or focus-loss autosave that was deferred awaiting off-thread
        // Follow Tail verification, rechecking the original trigger policy before writing.
        if let Some(pending) = self.runtime.deferred_tail_autosave.remove(&bid) {
            if self.workspace.vfs.has_conflict(bid)
                || self.workspace.vfs.has_dismissed_conflict(bid)
            {
                return;
            }
            let Some((is_dirty, has_incomplete, needs_verify, last_edit_time)) =
                self.workspace.vfs.get(bid).map(|b| {
                    (
                        b.is_dirty(),
                        b.has_pending_tail_bytes(),
                        b.needs_tail_verify(),
                        b.last_edit_time,
                    )
                })
            else {
                return;
            };
            if !is_dirty {
                return;
            }
            let still_focus_loss = pending.focus_loss
                && self.cfg.auto_save_on_focus_loss
                && !self.runtime.currently_focused
                && !self.runtime.was_focused;
            let still_idle_enabled = pending.idle && self.cfg.auto_save_idle_enabled;
            if has_incomplete || needs_verify {
                if still_focus_loss || still_idle_enabled {
                    self.runtime.deferred_tail_autosave.insert(
                        bid,
                        DeferredTailAutoSave {
                            idle: still_idle_enabled,
                            focus_loss: still_focus_loss,
                        },
                    );
                }
                return;
            }
            let idle_window = std::time::Duration::from_secs(self.cfg.auto_save_idle_secs.max(1));
            let idle_ready = still_idle_enabled
                && last_edit_time.is_some_and(|t| {
                    std::time::Instant::now().saturating_duration_since(t) >= idle_window
                });
            let label = if still_focus_loss {
                "Auto-Save (Focus Loss)"
            } else if idle_ready {
                "Auto-Save"
            } else {
                return;
            };
            let mut map = self.collect_carets_map();
            let batch = self
                .workspace
                .vfs
                .save_buffers_auto(&[bid], &self.cfg, &mut map, label);
            if !batch.deferred_tail.is_empty() {
                self.runtime.deferred_tail_autosave.insert(
                    bid,
                    DeferredTailAutoSave {
                        idle: still_idle_enabled,
                        focus_loss: still_focus_loss,
                    },
                );
            }
            self.apply_carets_map(&map);
            self.record_saved_batch(batch);
        }
    }

    pub(super) fn invalidate_find_bars_for_buffer(&mut self, bid: BufferId) {
        self.workspace.invalidate_find_bars_for_buffer(bid);
    }

    pub(super) fn reload_all_buffers_from_disk_and_invalidate(&mut self) -> usize {
        let mut map = self.workspace.collect_carets_map();
        let n = self.workspace.vfs.reload_all_from_disk(&mut map);
        self.workspace.apply_carets_map(&map);
        self.syntax.clear_all();
        self.workers.clear_all_syntax_pending();
        self.workers.clear_syntax_trees();
        self.clear_markdown_image_cache();
        self.workspace.image_cache.clear_decoded();
        self.workers.clear_all_image_pending();
        self.workspace.invalidate_all_find_bars();
        n
    }

    fn apply_syntax_result(&mut self, res: SyntaxResult) {
        let Some(buf) = self.workspace.vfs.get(res.bid) else {
            return;
        };
        if !res.input_key.matches_buffer(buf) {
            return;
        }
        if !self
            .workers
            .is_latest_syntax_result(res.bid, res.request_gen)
        {
            return;
        }
        self.syntax.syntax_lang_cache.insert(
            res.bid,
            CachedBufferLanguage {
                input: res.input_key,
                language: res.snapshot.language,
            },
        );
        self.syntax.syntax_cache.insert(res.bid, res.snapshot);
        self.invalidate_find_bars_for_buffer(res.bid);
    }

    fn desired_git_log_oid(&self) -> Option<String> {
        self.panels.git_log_pane.selected_oid.clone().or_else(|| {
            (self.panels.git_log_pane.selected_idx > 0)
                .then(|| {
                    self.panels
                        .git_log_pane
                        .rows
                        .get(self.panels.git_log_pane.selected_idx)
                        .map(|r| r.oid.clone())
                })
                .flatten()
        })
    }

    fn apply_commit_graph_rows(
        &mut self,
        rows: Vec<CommitGraphRow>,
        selected_commit_oid: Option<String>,
        selected_commit_files: Option<Vec<(String, FileVcsStatus)>>,
        clear_if_missing_files: bool,
    ) {
        let had_explicit_oid = self.panels.git_log_pane.selected_oid.is_some();
        let desired_oid = self.desired_git_log_oid();
        self.panels.git_log_pane.rows = rows;
        if self.panels.git_log_pane.rows.is_empty() {
            self.panels.git_log_pane.selected_idx = 0;
            self.panels.git_log_pane.selected_oid = None;
            self.panels.git_log_pane.selected_commit_files.clear();
            return;
        }

        if let Some(pos) = desired_oid.as_deref().and_then(|oid| {
            self.panels
                .git_log_pane
                .rows
                .iter()
                .position(|r| r.oid == oid)
        }) {
            self.panels.git_log_pane.selected_idx = pos;
            if had_explicit_oid {
                self.panels.git_log_pane.selected_oid = desired_oid;
            }
        } else {
            if self.panels.git_log_pane.selected_idx >= self.panels.git_log_pane.rows.len() {
                self.panels.git_log_pane.selected_idx =
                    self.panels.git_log_pane.rows.len().saturating_sub(1);
            }
            self.panels.git_log_pane.selected_oid = None;
        }

        let active_oid = self.panels.git_log_pane.rows[self.panels.git_log_pane.selected_idx]
            .oid
            .clone();
        if selected_commit_oid.as_deref() == Some(active_oid.as_str()) {
            if let Some(files) = selected_commit_files {
                self.panels.git_log_pane.selected_commit_files = files;
            } else if clear_if_missing_files {
                self.panels.git_log_pane.selected_commit_files.clear();
            }
        } else {
            self.request_commit_files(active_oid);
        }
    }

    fn apply_git_result(&mut self, res: GitResult) {
        match res {
            GitResult::StateRefreshed(snap) => {
                if snap.refresh_gen != self.workers.git_refresh_gen()
                    || snap.repo_gen != self.workers.git_repo_gen()
                {
                    return;
                }
                self.runtime.last_branch_poll = std::time::Instant::now();
                if !snap.repo_valid {
                    self.detach_missing_git_repo();
                    return;
                }
                if !snap.status_ok {
                    return;
                }
                self.vcs.cached_branch = Some(snap.current_branch);
                self.vcs.cached_ahead_behind = snap.ahead_behind;
                self.vcs.vcs_statuses = snap.vcs_statuses;
                self.panels
                    .commit_pane
                    .latch_amend_target_before_refresh(snap.head_oid.as_deref());
                if snap.head_commit_ok {
                    self.panels.commit_pane.head_oid = snap.head_oid;
                    self.panels.commit_pane.head_commit = snap.head_commit;
                    self.panels.commit_pane.head_commit_unverified = false;
                } else {
                    let same_head = match (
                        self.panels.commit_pane.head_oid.as_deref(),
                        snap.head_oid.as_deref(),
                    ) {
                        (Some(prev), Some(cur)) => prev == cur,
                        (None, Some(cur)) => self
                            .panels
                            .commit_pane
                            .head_commit
                            .as_ref()
                            .is_some_and(|(short, _)| cur.starts_with(short.as_str())),
                        _ => false,
                    };
                    if !same_head {
                        self.panels.commit_pane.head_commit = None;
                    }
                    self.panels.commit_pane.head_oid = snap.head_oid;
                    self.panels.commit_pane.head_commit_unverified = true;
                }
                self.panels.commit_pane.is_merging = snap.is_merging;
                self.panels.commit_pane.is_cherry_picking = snap.is_cherry_picking;
                self.panels.commit_pane.is_reverting = snap.is_reverting;
                self.panels.commit_pane.has_unresolved_conflicts = snap.has_unresolved_conflicts;
                self.panels.commit_pane.sync_files(snap.changed_files);

                // Refresh any still-clean open `HEAD vs Working` diff tabs so they reflect the latest commit/amend
                if !snap.head_diff_updates.is_empty() {
                    let updates: HashMap<PathBuf, (String, String)> = snap
                        .head_diff_updates
                        .into_iter()
                        .map(|(p, head, working)| (p, (head, working)))
                        .collect();

                    for diff in self.diff_merge.diff_tabs.values_mut() {
                        if !diff.is_dirty()
                            && diff
                                .dedup_key
                                .as_deref()
                                .is_some_and(|k| k.starts_with("git_head:"))
                        {
                            if let Some(p) = diff.target_right_path.clone() {
                                if let Some((head, working)) = updates.get(&p) {
                                    let dedup_key = diff.dedup_key.clone();
                                    let tab_title = diff.tab_title.clone();
                                    let tooltip = diff.tooltip.clone();
                                    let left_label = diff.left_label.clone();
                                    let right_label = diff.right_label.clone();
                                    let left_ed = diff.left_editable;
                                    let right_ed = diff.right_editable;
                                    diff.refresh_if_clean(DiffTabSpec {
                                        dedup_key,
                                        tab_title,
                                        tooltip,
                                        left: DiffPaneSpec {
                                            label: left_label,
                                            text: head,
                                            editable: left_ed,
                                        },
                                        right: DiffPaneSpec {
                                            label: right_label,
                                            text: working,
                                            editable: right_ed,
                                        },
                                        target_right_path: Some(p.clone()),
                                    });
                                    if let Some(ref mut im) = diff.image_diff {
                                        if im.is_svg {
                                            let left_src = if head.is_empty() {
                                                crate::popups::diff_and_merge::ImageDiffSideSource::Missing
                                            } else {
                                                crate::popups::diff_and_merge::ImageDiffSideSource::LiveSvgBuffer {
                                                    path_hint: Some(p.clone()),
                                                    allow_disk_resources: false,
                                                }
                                            };
                                            let right_src = if !working.is_empty() || p.is_file() {
                                                crate::popups::diff_and_merge::ImageDiffSideSource::LiveSvgBuffer {
                                                    path_hint: Some(p),
                                                    allow_disk_resources: true,
                                                }
                                            } else {
                                                crate::popups::diff_and_merge::ImageDiffSideSource::Missing
                                            };
                                            let _ = im.update_sources_if_changed(
                                                true, left_src, right_src,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // Refresh clean open `HEAD vs Working` raster image diff tabs from off-thread
                // payloads only when HEAD bytes or working-tree disk metadata actually changed.
                if !snap.head_image_diff_updates.is_empty() {
                    for upd in snap.head_image_diff_updates {
                        let matching_dids: Vec<DiffTabId> = self
                            .diff_merge
                            .diff_tabs
                            .iter()
                            .filter(|(_, diff)| {
                                !diff.is_dirty()
                                    && diff
                                        .dedup_key
                                        .as_deref()
                                        .is_some_and(|k| k.starts_with("git_head:"))
                                    && diff.target_right_path.as_ref() == Some(&upd.path)
                            })
                            .map(|(&did, _)| did)
                            .collect();
                        let left_src = match upd.head_bytes {
                            Some(bytes) => {
                                crate::popups::diff_and_merge::ImageDiffSideSource::RawBytes {
                                    bytes,
                                    path_hint: upd.head_rel.map(PathBuf::from),
                                    format_hint: None,
                                }
                            }
                            None => crate::popups::diff_and_merge::ImageDiffSideSource::Missing,
                        };
                        let right_src = if upd.working_exists {
                            crate::popups::diff_and_merge::ImageDiffSideSource::DiskPath {
                                path: upd.path.clone(),
                                disk_len: upd.working_len,
                                disk_mtime: upd.working_mtime,
                            }
                        } else {
                            crate::popups::diff_and_merge::ImageDiffSideSource::Missing
                        };
                        for did in matching_dids {
                            let changed = if let Some(diff) =
                                self.diff_merge.diff_tabs.get_mut(&did)
                            {
                                if let Some(ref mut im) = diff.image_diff {
                                    im.update_sources_if_changed(
                                        false,
                                        left_src.clone(),
                                        right_src.clone(),
                                    )
                                } else {
                                    diff.image_diff =
                                        Some(crate::popups::diff_and_merge::DiffImageState::new(
                                            false,
                                            left_src.clone(),
                                            right_src.clone(),
                                        ));
                                    true
                                }
                            } else {
                                false
                            };
                            if changed {
                                self.workers.clear_image_pending_for_diff(did);
                            }
                        }
                    }
                }

                for diff in self.diff_merge.diff_tabs.values_mut() {
                    diff.clear_stashed_staged_hunk_ids();
                    if !diff.is_working_tree_git_diff {
                        continue;
                    }
                    if diff.is_dirty() {
                        diff.staged_hunk_ids_key = None;
                        continue;
                    }
                    if let Some(ref p) = diff.target_right_path {
                        if let Some((_, _, staged)) = snap
                            .head_diff_staged
                            .iter()
                            .find(|(hp, ho, _)| hp == p && *ho == diff.diff_opts)
                        {
                            diff.set_staged_hunk_ids(staged.clone());
                        } else {
                            if snap.head_diff_staged.iter().any(|(hp, _, _)| hp == p) {
                                diff.staged_hunk_ids.clear();
                            }
                            diff.staged_hunk_ids_key = None;
                        }
                    }
                }

                if let Some(branches) = snap.branches {
                    self.panels.git_log_pane.branch_list =
                        branches.iter().map(|b| b.name.clone()).collect();
                    self.modals.branches_popup.branches = branches;
                }
                if let Some(rows) = snap.commit_graph_rows {
                    self.apply_commit_graph_rows(
                        rows,
                        snap.selected_commit_oid,
                        snap.selected_commit_files,
                        false,
                    );
                }
            }
            GitResult::BranchPolled {
                refresh_gen,
                repo_gen,
                branch,
                ahead_behind,
                repo_valid,
                status_ok,
            } => {
                if repo_gen == self.workers.git_repo_gen()
                    && refresh_gen == self.workers.git_refresh_gen()
                {
                    if !repo_valid {
                        self.detach_missing_git_repo();
                    } else if status_ok {
                        self.vcs.cached_branch = Some(branch);
                        self.vcs.cached_ahead_behind = ahead_behind;
                    }
                }
            }
            GitResult::GutterHunks {
                refresh_gen,
                repo_gen,
                bid,
                version,
                path,
                fetched_head,
                hunks,
                staged_hunk_ids,
            } => {
                if refresh_gen != self.workers.git_refresh_gen()
                    || repo_gen != self.workers.git_repo_gen()
                {
                    return;
                }
                if let Some(head_opt) = fetched_head {
                    self.vcs.head_blob_cache.insert(path, head_opt);
                }
                if self
                    .workspace
                    .vfs
                    .get(bid)
                    .is_some_and(|b| b.version == version)
                {
                    self.vcs.gutter_hunk_cache.insert(bid, (version, hunks));
                    self.vcs
                        .staged_hunks_cache
                        .insert(bid, Arc::new(staged_hunk_ids));
                }
            }
            GitResult::DiffTabStagedHunks {
                refresh_gen,
                repo_gen,
                did,
                key,
                staged_hunk_ids,
            } => {
                if refresh_gen != self.workers.git_refresh_gen()
                    || repo_gen != self.workers.git_repo_gen()
                {
                    return;
                }
                if let Some(diff) = self.diff_merge.diff_tabs.get_mut(&did) {
                    if diff.is_working_tree_git_diff && diff.current_staged_hunk_key() == key {
                        diff.set_staged_hunk_ids(staged_hunk_ids);
                    }
                }
            }
            GitResult::BlameLoaded {
                refresh_gen,
                repo_gen,
                buf_version,
                path,
                lines,
            } => {
                if repo_gen == self.workers.git_repo_gen()
                    && refresh_gen == self.workers.git_refresh_gen()
                {
                    let version_ok = self
                        .workspace
                        .vfs
                        .id_for_path(&path)
                        .and_then(|bid| self.workspace.vfs.get(bid))
                        .is_none_or(|b| b.version == buf_version);
                    if version_ok {
                        self.vcs
                            .blame_versions
                            .insert(path.clone(), (refresh_gen, buf_version));
                        if let Some(lines) = lines {
                            self.vcs.blame_cache.insert(path, lines);
                        } else {
                            self.vcs.blame_cache.remove(&path);
                        }
                    }
                }
            }
            GitResult::CommitFilesLoaded {
                repo_gen,
                oid,
                files,
            } => {
                if repo_gen == self.workers.git_repo_gen()
                    && self
                        .panels
                        .git_log_pane
                        .rows
                        .get(self.panels.git_log_pane.selected_idx)
                        .is_none_or(|r| r.oid == oid)
                {
                    self.panels.git_log_pane.selected_commit_files = files;
                }
            }
            GitResult::PushPreviewLoaded {
                repo_gen,
                preview_gen,
                result,
            } => {
                if repo_gen == self.workers.git_repo_gen()
                    && preview_gen == self.modals.push_dialog.preview_gen
                {
                    match result {
                        Ok(data) => {
                            self.modals.push_dialog.branch = data.branch;
                            self.modals.push_dialog.head_oid = Some(data.head_oid);
                            self.modals.push_dialog.destination = data.destination;
                            self.modals.push_dialog.publish_destination = data.publish_destination;
                            self.modals.push_dialog.has_upstream = data.has_upstream;
                            self.modals.push_dialog.set_upstream = !data.has_upstream;
                            self.modals.push_dialog.outgoing = data.outgoing;
                            self.modals.push_dialog.preview_failed = false;
                            self.modals.push_dialog.preview_error = None;
                        }
                        Err(err) => {
                            self.modals.push_dialog.head_oid = None;
                            self.modals.push_dialog.destination = None;
                            self.modals.push_dialog.publish_destination = None;
                            self.modals.push_dialog.has_upstream = false;
                            self.modals.push_dialog.set_upstream = false;
                            self.modals.push_dialog.outgoing.clear();
                            self.modals.push_dialog.preview_failed = true;
                            self.modals.push_dialog.preview_error = Some(err);
                        }
                    }
                    self.modals.push_dialog.loading = false;
                }
            }
            GitResult::StashListLoaded { repo_gen, entries } => {
                if repo_gen == self.workers.git_repo_gen() {
                    self.modals.stash_dialog.entries = entries;
                }
            }
            GitResult::CommitFinished {
                repo_gen,
                amend,
                also_push,
                outcome,
            } => {
                if repo_gen != self.workers.git_repo_gen() {
                    return;
                }
                match outcome {
                    CommitOutcome::Committed(oid) => {
                        self.panels.commit_pane.message.clear();
                        self.panels.commit_pane.amend = false;
                        self.panels.commit_pane.amend_target_oid = None;
                        self.panels.commit_pane.pre_amend_draft = None;
                        self.refresh_git_state();
                        let verb = if amend { "Amended commit" } else { "Committed" };
                        self.runtime.status_msg = format!("{verb} {}", &oid[..7.min(oid.len())]);
                        if also_push {
                            if self.any_modal_open() || self.workers.is_git_network_in_flight() {
                                self.modals.pending_push_dialog_after_commit = true;
                            } else {
                                self.open_push_dialog();
                            }
                        }
                    }
                    CommitOutcome::IndexSyncFailed {
                        commit_oid,
                        recovery,
                        detail,
                    } => {
                        self.panels.commit_pane.message.clear();
                        self.panels.commit_pane.amend = false;
                        self.panels.commit_pane.amend_target_oid = None;
                        self.panels.commit_pane.pre_amend_draft = None;
                        self.refresh_git_state();
                        let short_oid = &commit_oid[..7.min(commit_oid.len())];
                        self.runtime.status_msg = format!(
                            "Commit {short_oid} created (HEAD advanced), but index sync failed ({detail}). Do not retry commit; {recovery}"
                        );
                    }
                    CommitOutcome::Failed(e) => {
                        self.runtime.status_msg = format!("Commit error: {e}");
                    }
                }
            }
            GitResult::NetworkFinished {
                repo_gen,
                op,
                result,
            } => {
                if repo_gen != self.workers.git_repo_gen() {
                    return;
                }
                match result {
                    Ok(msg) => {
                        let summary = msg.trim();
                        self.runtime.status_msg = if summary.is_empty() {
                            format!("{op} completed")
                        } else {
                            summary.lines().next().unwrap_or(summary).to_string()
                        };
                        if op == "Pull" {
                            let _ = self.reload_all_buffers_from_disk_and_invalidate();
                        }
                        self.refresh_git_state();
                    }
                    Err(e) => {
                        let first_line = e
                            .trim()
                            .lines()
                            .map(str::trim)
                            .find(|l| !l.is_empty())
                            .unwrap_or("Git command failed");
                        self.runtime.status_msg = format!("{op} error: {first_line}");
                        self.modals.git_error_dialog.show_error(op, e);
                        self.refresh_git_state();
                    }
                }
            }
            GitResult::GraphFiltered {
                repo_gen,
                filter_gen,
                rows,
                selected_commit_oid,
                selected_commit_files,
            } => {
                if repo_gen != self.workers.git_repo_gen()
                    || filter_gen != self.workers.git_filter_gen()
                {
                    return;
                }
                self.apply_commit_graph_rows(
                    rows,
                    selected_commit_oid,
                    selected_commit_files,
                    true,
                );
            }
            GitResult::PathHistoryLoaded {
                repo_gen,
                tab_id,
                history_gen,
                page,
                selected_commit_oid,
                selected_commit_files,
                error,
            } => {
                if repo_gen != self.workers.git_repo_gen() {
                    return;
                }
                let mut open_pending_diff: Option<(String, String)> = None;
                let missing_oid = {
                    let Some(tab) = self.panels.git_log_pane.history_tab_mut(tab_id) else {
                        return;
                    };
                    if tab.history_gen != history_gen {
                        return;
                    }
                    let missing = tab.apply_loaded_page(
                        page,
                        selected_commit_oid,
                        selected_commit_files,
                        error,
                    );
                    if missing.is_none() {
                        if let Some(pending_oid) = tab.pending_open_diff_oid.clone() {
                            if tab.selected_oid.as_deref() == Some(pending_oid.as_str())
                                && !tab.selected_commit_files.is_empty()
                            {
                                tab.pending_open_diff_oid = None;
                                if let Some(first) = tab.ensure_display_files().first() {
                                    open_pending_diff = Some((pending_oid, first.rel_path.clone()));
                                }
                            }
                        }
                    }
                    missing
                };
                if let Some(oid) = missing_oid {
                    self.request_history_commit_files(tab_id, oid);
                } else if let Some((oid, rel)) = open_pending_diff {
                    self.open_history_commit_file_diff_tab(tab_id, &oid, &rel);
                }
            }
            GitResult::HistoryCommitFilesLoaded {
                repo_gen,
                tab_id,
                history_gen,
                oid,
                files,
            } => {
                if repo_gen != self.workers.git_repo_gen() {
                    return;
                }
                let mut open_pending_diff: Option<(String, String)> = None;
                {
                    let Some(tab) = self.panels.git_log_pane.history_tab_mut(tab_id) else {
                        return;
                    };
                    if tab.history_gen != history_gen
                        || tab.selected_oid.as_deref() != Some(oid.as_str())
                    {
                        return;
                    }
                    tab.set_selected_commit_files(files);
                    if tab.pending_open_diff_oid.as_deref() == Some(oid.as_str()) {
                        tab.pending_open_diff_oid = None;
                        if let Some(first) = tab.ensure_display_files().first() {
                            open_pending_diff = Some((oid, first.rel_path.clone()));
                        }
                    }
                }
                if let Some((oid, rel)) = open_pending_diff {
                    self.open_history_commit_file_diff_tab(tab_id, &oid, &rel);
                }
            }
            GitResult::WorkerDisconnected {
                repo_gen,
                had_network,
                had_commit,
            } => {
                if repo_gen == self.workers.git_repo_gen() {
                    if self.modals.push_dialog.open && self.modals.push_dialog.loading {
                        self.modals.push_dialog.loading = false;
                        self.modals.push_dialog.head_oid = None;
                        self.modals.push_dialog.destination = None;
                        self.modals.push_dialog.publish_destination = None;
                        self.modals.push_dialog.has_upstream = false;
                        self.modals.push_dialog.set_upstream = false;
                        self.modals.push_dialog.outgoing.clear();
                        self.modals.push_dialog.preview_failed = true;
                        self.modals.push_dialog.preview_error =
                            Some("Background Git worker terminated unexpectedly.".into());
                    }
                    for tab in &mut self.panels.git_log_pane.history_tabs {
                        if tab.loading {
                            tab.loading = false;
                            tab.error =
                                Some("Background Git worker terminated unexpectedly.".into());
                        }
                    }
                }
                if had_network || had_commit {
                    self.runtime.status_msg =
                        "Git error: background Git worker terminated unexpectedly".into();
                }
            }
        }
    }

    pub(crate) fn refresh_git_state(&mut self) {
        self.runtime.last_branch_poll = std::time::Instant::now();
        let refresh_gen = self.workers.bump_git_refresh_gen();
        self.vcs.invalidate_for_repo_change();
        self.clear_markdown_image_cache();
        self.panels.project_tree.invalidate_dir_cache();
        let Some(git) = self.vcs.git.clone() else {
            self.vcs.cached_branch = None;
            self.vcs.cached_ahead_behind = (0, 0);
            self.vcs.vcs_statuses.clear();
            self.diff_merge.clear_staged_hunk_caches();
            self.panels.commit_pane.head_commit = None;
            self.panels.commit_pane.is_merging = false;
            self.panels.commit_pane.is_cherry_picking = false;
            self.panels.commit_pane.is_reverting = false;
            self.panels.commit_pane.has_unresolved_conflicts = false;
            return;
        };
        for diff in self.diff_merge.diff_tabs.values_mut() {
            diff.clear_stashed_staged_hunk_ids();
            if diff.is_working_tree_git_diff
                && (diff.is_dirty()
                    || !diff
                        .dedup_key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("git_head:")))
            {
                diff.staged_hunk_ids_key = None;
            }
        }
        let mut head_diff_paths: Vec<(PathBuf, crag_vcs::DiffOptions)> = Vec::new();
        let mut head_image_diff_paths: Vec<PathBuf> = Vec::new();
        for diff in self.diff_merge.diff_tabs.values() {
            if !diff.is_dirty()
                && diff
                    .dedup_key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("git_head:"))
            {
                if let Some(p) = diff.target_right_path.clone() {
                    if crate::widgets::image_viewer::is_raster_image_path(&p) {
                        head_image_diff_paths.push(p);
                    } else {
                        head_diff_paths.push((p, diff.diff_opts));
                    }
                }
            }
        }
        let selected_oid = self.desired_git_log_oid();
        let job = GitJob::RefreshState {
            refresh_gen,
            repo_gen: self.workers.git_repo_gen(),
            git,
            filter: self.panels.git_log_pane.filter.clone(),
            selected_idx: self.panels.git_log_pane.selected_idx,
            selected_oid,
            head_diff_paths,
            head_image_diff_paths,
        };
        if let Some(res) = self.workers.submit_git(job) {
            self.apply_git_result(res);
        }
        let history_tab_ids: Vec<u64> = self
            .panels
            .git_log_pane
            .history_tabs
            .iter()
            .map(|t| t.id)
            .collect();
        for tab_id in history_tab_ids {
            self.request_history_tab_load(tab_id);
        }
    }

    pub(super) fn request_git_branch_poll(&mut self) {
        if self.workers.is_branch_poll_in_flight() || self.workers.is_git_refresh_in_flight() {
            return;
        }
        self.runtime.last_branch_poll = std::time::Instant::now();
        let Some(git) = self.vcs.git.clone() else {
            self.vcs.cached_branch = None;
            self.vcs.cached_ahead_behind = (0, 0);
            return;
        };
        let job = GitJob::PollBranch {
            refresh_gen: self.workers.git_refresh_gen(),
            repo_gen: self.workers.git_repo_gen(),
            git,
        };
        if let Some(res) = self.workers.submit_git(job) {
            self.apply_git_result(res);
        }
    }

    pub(super) fn request_blame_file(&mut self, path: PathBuf) {
        let Some(git) = self.vcs.git.clone() else {
            return;
        };
        let refresh_gen = self.workers.git_refresh_gen();
        let (bid_opt, canon_path) =
            if let Some(bid) = self.workspace.vfs.id_for_canonical_path(&path) {
                (Some(bid), path)
            } else {
                let canon = crag_core::canonicalize_loose(&path);
                (self.workspace.vfs.id_for_canonical_path(&canon), canon)
            };
        let buf_opt = bid_opt.and_then(|bid| self.workspace.vfs.get(bid));
        let buf_version = buf_opt.map_or(0, |b| b.version);
        if self.vcs.blame_versions.get(&canon_path) == Some(&(refresh_gen, buf_version))
            || self
                .workers
                .is_blame_pending(&canon_path, refresh_gen, buf_version)
        {
            return;
        }
        let working_text = buf_opt.map(TextBuffer::text);
        let job = GitJob::BlameFile {
            refresh_gen,
            repo_gen: self.workers.git_repo_gen(),
            buf_version,
            git,
            path: canon_path,
            working_text,
        };
        if let Some(res) = self.workers.submit_git(job) {
            self.apply_git_result(res);
        }
    }

    pub(super) fn request_commit_files(&mut self, oid: String) {
        let Some(git) = self.vcs.git.clone() else {
            return;
        };
        let job = GitJob::CommitFiles {
            repo_gen: self.workers.git_repo_gen(),
            git,
            oid,
        };
        if let Some(res) = self.workers.submit_git(job) {
            self.apply_git_result(res);
        }
    }

    pub(super) fn open_push_dialog(&mut self) {
        if self.vcs.git.is_none() {
            return;
        }
        if self.workers.is_git_network_in_flight() {
            self.runtime.status_msg = "Git network operation already in progress...".into();
            return;
        }
        self.close_transient_popups();
        self.modals.next_push_preview_gen =
            self.modals.next_push_preview_gen.wrapping_add(1).max(1);
        let preview_gen = self.modals.next_push_preview_gen;
        let branch_hint = self.vcs.cached_branch.clone().unwrap_or_default();
        self.modals
            .push_dialog
            .begin_loading(branch_hint, preview_gen);
        self.request_push_preview_for(preview_gen);
    }

    fn request_push_preview_for(&mut self, preview_gen: u64) {
        let Some(git) = self.vcs.git.clone() else {
            self.modals.push_dialog.loading = false;
            self.modals.push_dialog.head_oid = None;
            self.modals.push_dialog.destination = None;
            self.modals.push_dialog.publish_destination = None;
            self.modals.push_dialog.has_upstream = false;
            self.modals.push_dialog.set_upstream = false;
            self.modals.push_dialog.preview_failed = true;
            self.modals.push_dialog.preview_error = Some("No active Git repository.".into());
            return;
        };
        if let Some(ref branch) = self.vcs.cached_branch {
            self.modals.push_dialog.branch = branch.clone();
        }
        let job = GitJob::PushPreview {
            repo_gen: self.workers.git_repo_gen(),
            preview_gen,
            git,
        };
        match self.workers.submit_git_checked(job) {
            GitSubmitOutcome::Sync(res) => self.apply_git_result(*res),
            GitSubmitOutcome::Queued | GitSubmitOutcome::Busy => {}
            GitSubmitOutcome::Disconnected => {
                self.modals.push_dialog.loading = false;
                self.modals.push_dialog.head_oid = None;
                self.modals.push_dialog.destination = None;
                self.modals.push_dialog.publish_destination = None;
                self.modals.push_dialog.has_upstream = false;
                self.modals.push_dialog.set_upstream = false;
                self.modals.push_dialog.preview_failed = true;
                self.modals.push_dialog.preview_error = Some(
                    "Unable to load outgoing commits: background Git worker unavailable.".into(),
                );
                self.runtime.status_msg =
                    "Push preview error: background Git worker unavailable".into();
            }
        }
    }

    pub(super) fn request_stash_list(&mut self) {
        let Some(git) = self.vcs.git.clone() else {
            return;
        };
        let job = GitJob::StashList {
            repo_gen: self.workers.git_repo_gen(),
            git,
        };
        if let Some(res) = self.workers.submit_git(job) {
            self.apply_git_result(res);
        }
    }

    pub(super) fn request_git_commit(
        &mut self,
        selections: Vec<crag_vcs::PartialCommitFile>,
        preserve_partial_paths: HashSet<String>,
        message: String,
        amend: bool,
        also_push: bool,
    ) {
        if self.workers.is_commit_in_flight() {
            self.runtime.status_msg = "Commit already in progress...".into();
            return;
        }
        let Some(git) = self.vcs.git.clone() else {
            return;
        };
        let expected_amend_head_oid = if amend {
            if self.panels.commit_pane.is_amend_target_stale() {
                self.runtime.status_msg = "Amend blocked: HEAD changed since Amend was enabled — uncheck and re-enable Amend to review the new HEAD commit"
                    .into();
                return;
            }
            if self.panels.commit_pane.head_commit_unverified
                || self.panels.commit_pane.head_commit.is_none()
            {
                self.runtime.status_msg =
                    "Amend blocked: HEAD commit metadata is unverified — refresh Git state first"
                        .into();
                return;
            }
            let Some(oid) = self
                .panels
                .commit_pane
                .amend_target_oid
                .clone()
                .or_else(|| self.panels.commit_pane.head_oid.clone())
                .or_else(|| {
                    self.panels
                        .commit_pane
                        .head_commit
                        .as_ref()
                        .map(|(short, _)| short.clone())
                })
            else {
                self.runtime.status_msg =
                    "Amend blocked: HEAD commit metadata is unverified — refresh Git state first"
                        .into();
                return;
            };
            Some(oid)
        } else {
            None
        };
        self.runtime.status_msg = if amend {
            "Amending commit...".into()
        } else {
            "Committing...".into()
        };
        let job = GitJob::Commit {
            repo_gen: self.workers.git_repo_gen(),
            git,
            selections,
            preserve_partial_paths,
            message,
            amend,
            expected_amend_head_oid,
            also_push,
        };
        if let Some(res) = self.workers.submit_git(job) {
            self.apply_git_result(res);
        }
    }

    pub(super) fn request_git_fetch(&mut self) {
        let Some(git) = self.vcs.git.clone() else {
            return;
        };
        if self.workers.is_git_network_in_flight() {
            self.runtime.status_msg = "Git network operation already in progress...".into();
            return;
        }
        self.runtime.status_msg = "Fetching from remotes...".into();
        let job = GitJob::Fetch {
            repo_gen: self.workers.git_repo_gen(),
            git,
        };
        self.dispatch_git_network_job("Fetch", job);
    }

    pub(super) fn request_git_pull(&mut self, rebase: bool) {
        let Some(git) = self.vcs.git.clone() else {
            return;
        };
        if self.workers.is_git_network_in_flight() {
            self.runtime.status_msg = "Git network operation already in progress...".into();
            return;
        }
        self.runtime.status_msg = if rebase {
            "Pulling (rebase)...".into()
        } else {
            "Pulling...".into()
        };
        let job = GitJob::Pull {
            repo_gen: self.workers.git_repo_gen(),
            git,
            rebase,
        };
        self.dispatch_git_network_job("Pull", job);
    }

    #[cfg(test)]
    pub(super) fn request_git_push(&mut self) {
        self.request_git_push_checked(None, None, None, crag_vcs::PushOptions::default());
    }

    pub(super) fn request_git_push_checked(
        &mut self,
        expected_branch: Option<String>,
        expected_head_oid: Option<String>,
        expected_destination: Option<crag_vcs::PushDestination>,
        options: crag_vcs::PushOptions,
    ) {
        let Some(git) = self.vcs.git.clone() else {
            return;
        };
        if self.workers.is_git_network_in_flight() {
            self.runtime.status_msg = "Git network operation already in progress...".into();
            return;
        }
        self.runtime.status_msg = "Pushing...".into();
        let job = GitJob::Push {
            repo_gen: self.workers.git_repo_gen(),
            git,
            expected_branch,
            expected_head_oid,
            expected_destination,
            options,
        };
        self.dispatch_git_network_job("Push", job);
    }

    fn dispatch_git_network_job(&mut self, op: &'static str, job: GitJob) {
        match self.workers.submit_git_checked(job) {
            GitSubmitOutcome::Sync(res) => self.apply_git_result(*res),
            GitSubmitOutcome::Queued => {}
            GitSubmitOutcome::Busy => {
                self.runtime.status_msg = "Git network operation already in progress...".into();
            }
            GitSubmitOutcome::Disconnected => {
                self.runtime.status_msg = format!("{op} error: background Git worker unavailable");
            }
        }
    }

    pub(super) fn request_git_log_filter(&mut self) {
        let Some(git) = self.vcs.git.clone() else {
            return;
        };
        let filter_gen = self.workers.bump_git_filter_gen();
        let selected_oid = self.desired_git_log_oid();
        let job = GitJob::FilterGraph {
            repo_gen: self.workers.git_repo_gen(),
            filter_gen,
            git,
            filter: self.panels.git_log_pane.filter.clone(),
            selected_idx: self.panels.git_log_pane.selected_idx,
            selected_oid,
        };
        if let Some(res) = self.workers.submit_git(job) {
            self.apply_git_result(res);
        }
    }

    pub(super) fn open_path_history(&mut self, abs_path: &Path, is_dir: bool) {
        let Some(git) = self.vcs.git.clone() else {
            self.runtime.status_msg = "Not inside a Git repository".into();
            return;
        };
        let Some(rel_path) = git.repo_rel_path(abs_path) else {
            self.runtime.status_msg = "Path is outside the active Git repository".into();
            return;
        };
        let canon_abs = crag_core::canonicalize_loose(abs_path);
        let kind = if is_dir {
            HistoryTargetKind::Directory
        } else {
            HistoryTargetKind::File
        };
        let tab_id = self
            .panels
            .git_log_pane
            .open_or_focus_history_tab(canon_abs, rel_path, kind);
        self.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
        self.panels.focus = FocusTarget::ToolWindow(ToolWindowId::GitLog);
        self.request_history_tab_load(tab_id);
    }

    pub(super) fn request_history_tab_load(&mut self, tab_id: u64) {
        let Some(git) = self.vcs.git.clone() else {
            return;
        };
        let Some((history_gen, query, selected_oid)) =
            self.panels.git_log_pane.history_tab_mut(tab_id).map(|tab| {
                let history_gen = tab.bump_gen_and_mark_loading();
                let query = tab.build_query();
                let selected_oid = tab.selected_oid.clone();
                (history_gen, query, selected_oid)
            })
        else {
            return;
        };
        let job = GitJob::LoadPathHistory {
            repo_gen: self.workers.git_repo_gen(),
            tab_id,
            history_gen,
            git,
            query,
            selected_oid,
        };
        if let Some(res) = self.workers.submit_git(job) {
            self.apply_git_result(res);
        }
    }

    pub(super) fn request_history_commit_files(&mut self, tab_id: u64, oid: String) {
        let Some(git) = self.vcs.git.clone() else {
            return;
        };
        let Some(history_gen) = self
            .panels
            .git_log_pane
            .history_tab(tab_id)
            .map(|tab| tab.history_gen)
        else {
            return;
        };
        let job = GitJob::HistoryCommitFiles {
            repo_gen: self.workers.git_repo_gen(),
            tab_id,
            history_gen,
            git,
            oid,
        };
        if let Some(res) = self.workers.submit_git(job) {
            self.apply_git_result(res);
        }
    }

    pub(crate) fn active_buffer_id(&self) -> Option<BufferId> {
        self.workspace.active_buffer_id()
    }

    pub(crate) fn active_diff_tab_id(&self) -> Option<DiffTabId> {
        self.workspace.active_diff_tab_id()
    }

    pub(crate) fn active_merge_tab_id(&self) -> Option<MergeTabId> {
        self.workspace.active_merge_tab_id()
    }

    pub(crate) fn open_buffer_in_active_group(&mut self, bid: BufferId) {
        self.workspace.tab_tick += 1;
        let tick = self.workspace.tab_tick;
        let limit = self.cfg.tab_limit;
        if let Some(g) = self
            .workspace
            .splits
            .find_group_mut(self.workspace.active_group_id)
        {
            g.open_or_focus(
                bid,
                tick,
                limit,
                &self.workspace.vfs,
                &self.diff_merge.diff_tabs,
                &self.diff_merge.merge_tabs,
            );
        }
        self.request_syntax_refresh(bid);
        self.gc_unused_diff_tabs();
        self.gc_unused_merge_tabs();
        self.gc_unused_buffers();
        self.panels.focus = FocusTarget::Editor;
    }

    pub(super) fn open_editor_buffer_ids(&self) -> HashSet<BufferId> {
        self.workspace.open_editor_buffer_ids()
    }

    pub(super) fn evict_buffer_and_caches(&mut self, bid: BufferId) {
        self.workspace.vfs.remove_buffer(bid);
        self.workspace.ephemeral_buffers.remove(&bid);
        self.workspace.image_cache.invalidate_buffer(bid);
        self.syntax.invalidate_buffer(bid);
        self.vcs.invalidate_buffer(bid);
        self.workers.clear_syntax_pending(bid);
        self.workers.remove_syntax_tree(bid);
        self.workers.clear_gutter_pending(bid);
        self.workers.remove_tail_buffer(bid);
        self.workers.clear_image_pending_for_buffer(bid);
        self.runtime.deferred_tail_autosave.remove(&bid);
    }

    /// Removes clean or binary preview buffers from `WorkspaceVfs` once no tab references them.
    /// Dirty text buffers are never evicted passively; they stay alive until saved or explicitly discarded.
    pub(super) fn gc_unused_buffers(&mut self) {
        let all_ids = self.workspace.vfs.all_ids();
        for bid in all_ids {
            if !self.workspace.splits.contains_buffer(bid)
                && self
                    .workspace
                    .vfs
                    .get(bid)
                    .is_some_and(|b| !b.is_dirty() || b.is_binary)
            {
                self.evict_buffer_and_caches(bid);
            }
        }
    }

    pub(super) fn discard_unreferenced_buffer(&mut self, bid: BufferId) {
        if !self.workspace.splits.contains_buffer(bid) {
            self.evict_buffer_and_caches(bid);
        }
    }

    pub(super) fn record_closed_tab_kind(&mut self, kind: TabKind, caret_head: Option<usize>) {
        if let TabKind::Buffer(bid) = kind {
            if let Some(b) = self.workspace.vfs.get(bid) {
                if let Some(p) = b.path.clone() {
                    if let Some(head) = caret_head {
                        let lc = b.char_to_line_col(head);
                        self.workspace
                            .closed_tab_carets
                            .insert(crag_core::canonicalize_loose(&p), lc);
                    }
                    self.workspace.vfs.record_closed_path(p);
                }
            }
        }
    }

    pub(super) fn rename_closed_tab_carets(&mut self, old_path: &Path, new_path: &Path) {
        if self.workspace.closed_tab_carets.is_empty() {
            return;
        }
        let old_c = crag_core::canonicalize_loose(old_path);
        let new_c = crag_core::canonicalize_loose(new_path);
        let prev = std::mem::take(&mut self.workspace.closed_tab_carets);
        for (p, lc) in prev {
            let mapped = diff_ops::helpers::remap_path_with_prefix(&p, &old_c, &new_c).unwrap_or(p);
            self.workspace.closed_tab_carets.insert(mapped, lc);
        }
    }

    pub(super) fn clamp_open_carets_and_invalidate(&mut self, bid: BufferId) {
        self.syntax.invalidate_buffer(bid);
        self.workspace.image_cache.invalidate_decoded_only(bid);
        self.workers.clear_syntax_pending(bid);
        self.workers.remove_syntax_tree(bid);
        self.workers.clear_image_pending_for_buffer(bid);
        self.workspace.invalidate_find_bars_for_buffer(bid);
        let Some(max_ch) = self.workspace.vfs.get(bid).map(TextBuffer::len_chars) else {
            return;
        };
        let mut gids = Vec::new();
        self.workspace.splits.group_ids(&mut gids);
        for gid in gids {
            if let Some(g) = self.workspace.splits.find_group_mut(gid) {
                for t in &mut g.tabs {
                    if t.buffer_id() == Some(bid) {
                        t.view.carets.clamp(max_ch);
                    }
                }
            }
        }
    }

    pub(crate) fn open_file_at(&mut self, path: &Path, line: Option<usize>, col: Option<usize>) {
        let _ = self.open_file_at_inner(path, line, col, true, false);
    }

    pub(crate) fn open_cli_file_at(
        &mut self,
        path: &Path,
        line: Option<usize>,
        col: Option<usize>,
    ) {
        let _ = self.open_file_at_inner(path, line, col, true, true);
    }

    pub(super) fn open_file_at_inner(
        &mut self,
        path: &Path,
        line: Option<usize>,
        col: Option<usize>,
        record_nav: bool,
        allow_missing: bool,
    ) -> Option<BufferId> {
        let target_canon = if allow_missing {
            crag_core::canonicalize_loose(&absolutize_cli_path(path))
        } else {
            crag_core::canonicalize_loose(path)
        };
        if record_nav {
            let prev_loc = self
                .workspace
                .splits
                .find_group(self.workspace.active_group_id)
                .and_then(|g| g.active_tab())
                .and_then(|tab| {
                    let bid = tab.buffer_id()?;
                    let buf = self.workspace.vfs.get(bid)?;
                    let p = buf.path.as_ref()?;
                    let p_canon = crag_core::canonicalize_loose(p);
                    if p_canon == target_canon {
                        return None;
                    }
                    let (l, c) = buf.char_to_line_col(tab.view.carets.primary().head);
                    Some((p_canon, l, c))
                });
            if let Some((prev_p, prev_l, prev_c)) = prev_loc {
                self.workspace
                    .nav_history
                    .record_visit(prev_p, prev_l, prev_c);
            }
        }
        let open_res = if allow_missing {
            self.workspace.vfs.open_or_new_file(path)
        } else {
            self.workspace.vfs.open_file(path)
        };
        match open_res {
            Ok(bid) => {
                self.open_buffer_in_active_group(bid);
                if let Some(l) = line {
                    let c = col.unwrap_or(0);
                    let is_svg_buf = self.workspace.vfs.get(bid).is_some_and(|b| {
                        self.workspace
                            .image_cache
                            .detect_buffer_image_format(bid, b)
                            .is_some_and(crate::widgets::image_viewer::ImageFormatKind::is_svg)
                    });
                    if let Some(buf) = self.workspace.vfs.get(bid) {
                        let ch = buf.line_col_to_char(l, c);
                        let lh = editor_line_height(&self.cfg);
                        if let Some(tab) = self
                            .workspace
                            .splits
                            .find_group_mut(self.workspace.active_group_id)
                            .and_then(|g| g.active_tab_mut())
                        {
                            if is_svg_buf
                                && tab.view.image_view.svg_mode
                                    == crate::widgets::image_viewer::SvgViewMode::Preview
                            {
                                tab.view.image_view.svg_mode =
                                    crate::widgets::image_viewer::SvgViewMode::Code;
                            }
                            let col_mode = tab.view.carets.column_mode;
                            tab.view.carets =
                                CaretSet::from_carets(vec![Caret::point(ch)], 0, col_mode);
                            tab.view.scroll_to_line(l, lh);
                        }
                        if record_nav {
                            self.workspace.nav_history.record_visit(target_canon, l, c);
                        }
                    }
                } else if record_nav {
                    let lc = self
                        .workspace
                        .splits
                        .find_group(self.workspace.active_group_id)
                        .and_then(|g| g.active_tab())
                        .zip(self.workspace.vfs.get(bid))
                        .map_or((0, 0), |(tab, buf)| {
                            buf.char_to_line_col(tab.view.carets.primary().head)
                        });
                    self.workspace
                        .nav_history
                        .record_visit(target_canon, lc.0, lc.1);
                }
                if self.cfg.always_select_open_file {
                    if let Some(root) = self.workspace.project_root.clone() {
                        self.panels.project_tree.reveal_file(&root, path);
                    }
                }
                Some(bid)
            }
            Err(e) => {
                self.runtime.status_msg = format!("Failed to open {}: {e}", path.display());
                None
            }
        }
    }

    pub(super) fn cached_buffer_language(&self, bid: BufferId) -> Option<LanguageId> {
        let buf = self.workspace.vfs.get(bid)?;
        self.syntax.cached_buffer_language(bid, buf)
    }

    fn record_buffer_language(&mut self, bid: BufferId, lang: LanguageId) {
        if let Some(buf) = self.workspace.vfs.get(bid) {
            self.syntax.record_buffer_language(bid, buf, lang);
        }
    }

    pub(super) fn detect_buffer_language(&self, bid: BufferId) -> LanguageId {
        self.syntax
            .detect_buffer_language(self.workspace.vfs.get(bid))
    }

    fn refresh_syntax(&mut self, bid: BufferId, sync: bool) {
        if sync {
            for res in self.workers.drain_syntax_results() {
                self.apply_syntax_result(res);
            }
        }
        let Some((version, is_large_file, lines, cached_lang, metadata_matches, is_pending)) =
            self.workspace.vfs.get(bid).map(|b| {
                let cached = self.syntax.syntax_lang_cache.get(&bid);
                let cached_lang = cached.filter(|c| c.matches(b)).map(|c| c.language);
                let metadata_matches = cached.is_some_and(|c| c.matches_metadata(b));
                let is_pending = self.workers.is_syntax_pending_for(bid, b);
                (
                    b.version,
                    b.is_large_file,
                    b.len_lines(),
                    cached_lang,
                    metadata_matches,
                    is_pending,
                )
            })
        else {
            return;
        };
        if let Some(lang) = cached_lang {
            let is_fresh = self
                .syntax
                .syntax_cache
                .get(&bid)
                .is_some_and(|s| s.buffer_version == version && s.language == lang);
            if is_fresh || (!sync && is_pending) {
                return;
            }
        }
        if !sync && !metadata_matches {
            self.workers.clear_syntax_pending(bid);
        }
        let lang = cached_lang.unwrap_or_else(|| self.detect_buffer_language(bid));
        self.record_buffer_language(bid, lang);
        if is_large_file {
            // Huge files (> 2 MB) are highlighted viewport-only via `analyze_lines_slice` in
            // `editor_viewport`; store an empty snapshot carrying `lang` and `version`.
            if let Some(b) = self.workspace.vfs.get_mut(bid) {
                let _ = b.take_pending_syntax_edits();
            }
            self.workers.clear_syntax_pending(bid);
            self.syntax
                .syntax_cache
                .insert(bid, Arc::new(SyntaxSnapshot::empty(lang, version, lines)));
            self.invalidate_find_bars_for_buffer(bid);
            return;
        }
        let Some((rope, base_version, edits, reset_tree, input_key)) =
            self.workspace.vfs.get_mut(bid).map(|b| {
                let (base, edits, reset) = b.take_pending_syntax_edits();
                (
                    b.rope.clone(),
                    base,
                    edits,
                    reset,
                    SyntaxInputKey::from_buffer(b),
                )
            })
        else {
            return;
        };
        let job = SyntaxJob {
            bid,
            version,
            base_version,
            lang,
            input_key,
            request_gen: 0,
            rope,
            edits,
            reset_tree,
        };
        if sync {
            let res = self.workers.execute_syntax_job_sync(job);
            self.apply_syntax_result(res);
        } else if let Some(res) = self.workers.submit_syntax(job) {
            self.apply_syntax_result(res);
        }
    }

    /// Schedules a non-blocking background Tree-sitter parse if `bid` is missing or stale.
    /// Existing cached highlighting remains visible until the fresh snapshot arrives.
    pub(super) fn request_syntax_refresh(&mut self, bid: BufferId) {
        self.refresh_syntax(bid, false);
    }

    /// Ensures `syntax_cache` holds the exact snapshot for `bid`'s current version before executing
    /// a user command that depends on AST ranges, folds, or diagnostics.
    pub(crate) fn ensure_syntax_fresh(&mut self, bid: BufferId) {
        self.refresh_syntax(bid, true);
    }

    fn refresh_gutter_hunks(&mut self, bid: BufferId, sync: bool) {
        if sync {
            for res in self.workers.drain_git_results() {
                self.apply_git_result(res);
            }
        }
        let Some(buf) = self.workspace.vfs.get(bid) else {
            return;
        };
        let version = buf.version;
        let is_fresh = self
            .vcs
            .gutter_hunk_cache
            .get(&bid)
            .is_some_and(|(v, _)| *v == version);
        if is_fresh || (!sync && self.workers.is_gutter_pending(bid, version)) {
            return;
        }
        if buf.is_large_file {
            self.vcs
                .gutter_hunk_cache
                .insert(bid, (version, Arc::from([])));
            self.vcs.staged_hunks_cache.remove(&bid);
            self.workers.clear_gutter_pending(bid);
            return;
        }
        let path_opt = buf.path.clone();
        let (Some(git), Some(path)) = (self.vcs.git.clone(), path_opt) else {
            self.vcs
                .gutter_hunk_cache
                .insert(bid, (version, Arc::from([])));
            return;
        };
        let cached_head = self.vcs.head_blob_cache.get(&path).cloned();
        let job = GitJob::GutterHunks {
            refresh_gen: self.workers.git_refresh_gen(),
            repo_gen: self.workers.git_repo_gen(),
            bid,
            version,
            git,
            path,
            cached_head,
            current_text: buf.text(),
        };
        if sync {
            let res = execute_git_job(job);
            self.workers.clear_gutter_pending(bid);
            self.apply_git_result(res);
        } else if let Some(res) = self.workers.submit_git(job) {
            self.apply_git_result(res);
        }
    }

    /// Schedules a non-blocking background gutter hunk diff if `bid` is missing or stale.
    pub(super) fn request_gutter_hunks_refresh(&mut self, bid: BufferId) {
        self.refresh_gutter_hunks(bid, false);
    }

    /// Ensures `gutter_hunk_cache` holds exact hunks for `bid`'s current version before executing
    /// hunk navigation or inline rollback.
    pub(super) fn ensure_gutter_hunks_fresh(&mut self, bid: BufferId) {
        self.refresh_gutter_hunks(bid, true);
    }

    pub(super) fn collect_carets_map(&self) -> HashMap<BufferId, CaretSet> {
        self.workspace.collect_carets_map()
    }

    pub(super) fn apply_carets_map(&mut self, map: &HashMap<BufferId, CaretSet>) {
        self.workspace.apply_carets_map(map);
    }

    pub(super) fn record_saved_batch(&mut self, batch: SaveBatchResult) {
        self.record_saved_batch_with_refresh(batch, true);
    }

    fn record_saved_batch_with_refresh(&mut self, batch: SaveBatchResult, refresh_git: bool) {
        let saved_count = batch.saved.len();
        for ev in batch.saved {
            self.workspace.workspace_index.update_file(&ev.path);
            self.invalidate_markdown_image_path(&ev.path);
        }
        if saved_count > 0 && refresh_git {
            self.refresh_git_state();
        }
        if !batch.errors.is_empty() {
            let (first_path, first_err) = &batch.errors[0];
            let name = first_path.file_name().map_or_else(
                || first_path.display().to_string(),
                |s| s.to_string_lossy().into_owned(),
            );
            if batch.errors.len() == 1 {
                self.runtime.status_msg = format!("Save failed for {name}: {first_err}");
            } else {
                self.runtime.status_msg = format!(
                    "Save failed for {name} (+{} more): {first_err}",
                    batch.errors.len() - 1
                );
            }
        } else if saved_count > 0 {
            self.runtime.status_msg = format!("Saved {saved_count} file(s)");
        }
    }

    fn preflight_buffer_save(&mut self, bid: BufferId) -> Result<(bool, String), bool> {
        let Some((has_path, is_binary, is_ro, title, follow_tail)) =
            self.workspace.vfs.get(bid).map(|b| {
                (
                    b.path.is_some(),
                    b.is_binary,
                    b.read_only,
                    b.title.clone(),
                    b.follow_tail,
                )
            })
        else {
            return Err(true);
        };
        if is_binary {
            self.runtime.status_msg = format!("{title} is a read-only binary preview");
            return Err(false);
        }
        if is_ro {
            self.runtime.status_msg = format!("{title} is read-only");
            return Err(false);
        }
        if !has_path {
            return Err(self.save_buffer_as_by_id(bid));
        }
        if let Some(b) = self.workspace.vfs.get(bid) {
            let loss = b.unrepresentable_chars_for(b.encoding, 5);
            if !loss.is_lossless() {
                let enc = b.encoding;
                self.modals.pending_encoding_action = Some(PendingEncodingAction::SaveLossy {
                    buffer_id: bid,
                    save_as_path: None,
                    encoding: enc,
                    loss,
                    after_save_close: None,
                });
                self.runtime.status_msg = format!(
                    "Cannot save {title} as {}: unrepresentable characters found",
                    enc.label()
                );
                return Err(false);
            }
        }
        Ok((follow_tail, title))
    }

    fn finish_buffer_save_result(
        &mut self,
        bid: BufferId,
        is_follow_tail: bool,
        title: &str,
        res: std::io::Result<Option<crag_core::SavedEvent>>,
    ) -> bool {
        match res {
            Ok(Some(ev)) => {
                self.runtime.deferred_tail_autosave.remove(&bid);
                if is_follow_tail {
                    self.workers.clear_tail_pending(bid);
                    self.clamp_open_carets_and_invalidate(bid);
                }
                self.record_saved_batch(SaveBatchResult {
                    saved: vec![ev],
                    errors: Vec::new(),
                    deferred_tail: Vec::new(),
                });
                true
            }
            Ok(None) => true,
            Err(err) => {
                if crag_core::is_disk_conflict_error(&err) {
                    self.runtime.status_msg =
                        format!("External file change conflict for {title}: {err}");
                } else if crag_core::is_pending_tail_bytes_error(&err) {
                    self.runtime.status_msg = format!("{title}: {err}");
                } else {
                    self.runtime.status_msg = format!("Save failed for {title}: {err}");
                }
                false
            }
        }
    }

    /// Saves a single buffer by ID (prompting Save As if the buffer is untitled).
    /// Returns `true` if saved cleanly (or already clean/read-only), `false` if cancelled or failed.
    pub(crate) fn save_buffer_by_id(&mut self, bid: BufferId) -> bool {
        let (is_follow_tail, title) = match self.preflight_buffer_save(bid) {
            Ok(info) => info,
            Err(done) => return done,
        };
        let mut map = self.collect_carets_map();
        let mut dummy = CaretSet::single(0);
        let carets = map.get_mut(&bid).unwrap_or(&mut dummy);
        let res = self
            .workspace
            .vfs
            .save_buffer(bid, &self.cfg, carets, "Save", false);
        self.apply_carets_map(&map);
        self.finish_buffer_save_result(bid, is_follow_tail, &title, res)
    }

    /// Explicitly overwrites disk changes with the in-memory draft when resolving a queued
    /// external-change conflict, validating that disk still matches `expected_disk`.
    pub(crate) fn resolve_conflict_overwrite(
        &mut self,
        bid: BufferId,
        expected_disk: &crag_core::DiskSnapshot,
    ) -> bool {
        let (is_follow_tail, title) = match self.preflight_buffer_save(bid) {
            Ok(info) => info,
            Err(done) => return done,
        };
        let mut map = self.collect_carets_map();
        let mut dummy = CaretSet::single(0);
        let carets = map.get_mut(&bid).unwrap_or(&mut dummy);
        let res = self.workspace.vfs.save_buffer_resolving_conflict(
            bid,
            expected_disk,
            &self.cfg,
            carets,
            "Overwrite Disk",
        );
        self.apply_carets_map(&map);
        self.finish_buffer_save_result(bid, is_follow_tail, &title, res)
    }

    /// Prompts for a destination path and saves `bid` to the chosen path (`Save As...`).
    pub(crate) fn save_buffer_as_by_id(&mut self, bid: BufferId) -> bool {
        let Some((cur_path, is_binary, title)) = self
            .workspace
            .vfs
            .get(bid)
            .map(|b| (b.path.clone(), b.is_binary, b.title.clone()))
        else {
            return false;
        };
        if is_binary {
            self.runtime.status_msg = format!("{title} is a read-only binary preview");
            return false;
        }
        let start_dir =
            actions::resolve_start_dir(cur_path.as_deref(), self.workspace.project_root.as_deref());
        let Some(dest) = self.pick_save_file_dialog(start_dir.as_deref(), Some(&title)) else {
            return false;
        };
        if let Some(b) = self.workspace.vfs.get(bid) {
            let same_lossy_orig = b.had_decode_errors
                && b.path
                    .as_deref()
                    .is_some_and(|orig| crag_core::paths_resolve_to_same_file(orig, &dest));
            if !same_lossy_orig {
                let effective_enc = EditorConfigProps::resolve_for_file(&dest)
                    .and_then(|p| p.charset)
                    .unwrap_or(b.encoding);
                let loss = b.unrepresentable_chars_for(effective_enc, 5);
                if !loss.is_lossless() {
                    self.modals.pending_encoding_action = Some(PendingEncodingAction::SaveLossy {
                        buffer_id: bid,
                        save_as_path: Some(dest),
                        encoding: effective_enc,
                        loss,
                        after_save_close: None,
                    });
                    self.runtime.status_msg = format!(
                        "Cannot save {title} as {}: unrepresentable characters found",
                        effective_enc.label()
                    );
                    return false;
                }
            }
        }
        self.save_buffer_to_path(bid, dest, true)
    }

    pub(super) fn save_buffer_to_path(
        &mut self,
        bid: BufferId,
        dest: PathBuf,
        apply_ec_charset: bool,
    ) -> bool {
        let old_path = self.workspace.vfs.get(bid).and_then(|b| b.path.clone());
        let mut map = self.collect_carets_map();
        let mut dummy = CaretSet::single(0);
        let carets = map.get_mut(&bid).unwrap_or(&mut dummy);
        let res = if apply_ec_charset {
            self.workspace
                .vfs
                .save_buffer_as(bid, dest.clone(), &self.cfg, carets)
        } else {
            self.workspace
                .vfs
                .save_buffer_as_keep_encoding(bid, dest.clone(), &self.cfg, carets)
        };
        self.apply_carets_map(&map);
        match res {
            Ok(ev) => {
                self.runtime.deferred_tail_autosave.remove(&bid);
                if self.workspace.vfs.get(bid).is_some_and(|b| b.follow_tail) {
                    self.workers.clear_tail_pending(bid);
                }
                self.syntax.invalidate_buffer(bid);
                self.vcs.invalidate_buffer(bid);
                self.workspace.image_cache.invalidate_buffer(bid);
                self.workspace.clear_markdown_view_textures_for_buffer(bid);
                if let Some(ref prev_path) = old_path {
                    self.invalidate_markdown_image_path(prev_path);
                }
                self.workspace.ephemeral_buffers.remove(&bid);
                self.workers.clear_syntax_pending(bid);
                self.workers.clear_gutter_pending(bid);
                self.workers.clear_image_pending_for_buffer(bid);
                self.request_syntax_refresh(bid);
                self.record_saved_batch(SaveBatchResult {
                    saved: vec![ev],
                    errors: Vec::new(),
                    deferred_tail: Vec::new(),
                });
                true
            }
            Err(err) => {
                self.runtime.status_msg = format!("Save As failed for {}: {err}", dest.display());
                false
            }
        }
    }

    /// Converts `bid` to `target`, prompting if any characters cannot be represented losslessly.
    pub(crate) fn request_convert_encoding(&mut self, bid: BufferId, target: FileEncoding) {
        let Some((is_binary, read_only, title, cur_enc, loss)) =
            self.workspace.vfs.get(bid).map(|b| {
                (
                    b.is_binary,
                    b.read_only,
                    b.title.clone(),
                    b.encoding,
                    b.unrepresentable_chars_for(target, 5),
                )
            })
        else {
            return;
        };
        if is_binary {
            self.runtime.status_msg = "Cannot change encoding of a binary preview".into();
            return;
        }
        if read_only {
            self.runtime.status_msg = format!("{title} is read-only");
            return;
        }
        if cur_enc == target {
            self.runtime.status_msg = format!("File encoding is already {}", target.label());
            return;
        }
        if loss.is_lossless() {
            if let Some(b) = self.workspace.vfs.get_mut(bid) {
                b.convert_encoding(target);
            }
            self.runtime.status_msg = format!("Converted file encoding to {}", target.label());
        } else {
            self.modals.pending_encoding_action = Some(PendingEncodingAction::ConvertLossy {
                buffer_id: bid,
                target_encoding: target,
                loss,
            });
            self.runtime.status_msg = format!(
                "Cannot convert to {} without losing unsupported characters",
                target.label()
            );
        }
    }

    /// Changes the line separator of `bid`, refusing when the buffer is read-only or binary.
    pub(crate) fn request_set_line_ending(&mut self, bid: BufferId, le: crag_core::LineEnding) {
        let Some((is_binary, read_only, title)) = self
            .workspace
            .vfs
            .get(bid)
            .map(|b| (b.is_binary, b.read_only, b.title.clone()))
        else {
            return;
        };
        if is_binary {
            self.runtime.status_msg = format!("{title} is a read-only binary preview");
            return;
        }
        if read_only {
            self.runtime.status_msg = format!("{title} is read-only");
            return;
        }
        if let Some(b) = self.workspace.vfs.get_mut(bid) {
            b.set_line_ending(le);
        }
        self.runtime.status_msg = format!("Set line separator to {}", le.label());
    }

    /// Reloads `bid` from disk using `enc`, prompting first if the buffer has unsaved edits.
    pub(crate) fn request_reload_with_encoding(&mut self, bid: BufferId, enc: FileEncoding) {
        let Some((has_path, is_dirty)) = self
            .workspace
            .vfs
            .get(bid)
            .map(|b| (b.path.is_some(), b.is_dirty()))
        else {
            return;
        };
        if !has_path {
            self.runtime.status_msg = "Cannot reload untitled buffer from disk".into();
            return;
        }
        if is_dirty {
            self.modals.pending_encoding_action = Some(PendingEncodingAction::ReloadDirty {
                buffer_id: bid,
                encoding: enc,
            });
            return;
        }
        self.apply_reload_with_encoding(bid, enc);
    }

    pub(super) fn apply_reload_with_encoding(&mut self, bid: BufferId, enc: FileEncoding) {
        let mut map = self.collect_carets_map();
        let mut dummy = CaretSet::single(0);
        let carets = map.get_mut(&bid).unwrap_or(&mut dummy);
        let res = self
            .workspace
            .vfs
            .get_mut(bid)
            .map(|b| b.reload_with_encoding(enc, carets));
        self.apply_carets_map(&map);
        self.clamp_open_carets_and_invalidate(bid);
        match res {
            Some(Ok(())) => {
                self.runtime.status_msg = format!("Reloaded file as {}", enc.label());
            }
            Some(Err(err)) => {
                self.runtime.status_msg = format!("Reload as {} failed: {err}", enc.label());
            }
            None => {}
        }
    }

    pub(super) fn tab_needs_close_confirm(&self, kind: TabKind) -> bool {
        match kind {
            TabKind::Buffer(bid) => {
                !self.workspace.ephemeral_buffers.contains(&bid)
                    && window_guard::is_last_dirty_buffer_reference(
                        self.workspace.splits.count_tabs_for_buffer(bid),
                        1,
                        self.workspace.vfs.get(bid),
                    )
            }
            TabKind::Diff(did) => self
                .diff_merge
                .diff_tabs
                .get(&did)
                .is_some_and(DiffTabState::is_dirty),
            TabKind::Merge(mid) => self
                .diff_merge
                .merge_tabs
                .get(&mid)
                .is_some_and(MergeTabState::is_dirty),
        }
    }

    pub(super) fn try_auto_save_buffer_for_close(&mut self, bid: BufferId) -> bool {
        if !self.auto_save_enabled() {
            return self
                .workspace
                .vfs
                .get(bid)
                .is_none_or(|b| !window_guard::buffer_is_dirty_for_close(b));
        }
        let has_conflict = self.workspace.vfs.has_conflict(bid);
        let can_try = self
            .workspace
            .vfs
            .get(bid)
            .is_some_and(|b| window_guard::buffer_eligible_for_close_autosave(b, has_conflict));
        if !can_try {
            return self
                .workspace
                .vfs
                .get(bid)
                .is_none_or(|b| !window_guard::buffer_is_dirty_for_close(b));
        }
        let _ = self.save_buffer_by_id(bid);
        self.workspace
            .vfs
            .get(bid)
            .is_none_or(|b| !window_guard::buffer_is_dirty_for_close(b))
    }

    pub(super) fn attach_lossy_close_continuation(
        &mut self,
        bid: BufferId,
        continuation: PendingCloseAction,
    ) -> bool {
        if let Some(PendingEncodingAction::SaveLossy {
            buffer_id,
            ref mut after_save_close,
            ..
        }) = self.modals.pending_encoding_action
        {
            if buffer_id == bid {
                *after_save_close = Some(continuation);
                return true;
            }
        }
        false
    }

    pub(super) fn close_multiple_needs_confirm(
        &self,
        group_id: u64,
        tab_indices: &[usize],
    ) -> bool {
        let Some(g) = self.workspace.splits.find_group(group_id) else {
            return false;
        };
        for &idx in tab_indices {
            if let Some(tab) = g.tabs.get(idx) {
                match tab.kind {
                    TabKind::Buffer(_) => {}
                    TabKind::Diff(did) => {
                        if self
                            .diff_merge
                            .diff_tabs
                            .get(&did)
                            .is_some_and(DiffTabState::is_dirty)
                        {
                            return true;
                        }
                    }
                    TabKind::Merge(mid) => {
                        if self
                            .diff_merge
                            .merge_tabs
                            .get(&mid)
                            .is_some_and(MergeTabState::is_dirty)
                        {
                            return true;
                        }
                    }
                }
            }
        }
        let buf_close_counts = window_guard::collect_closing_buffer_counts(&g.tabs, tab_indices);
        buf_close_counts.into_iter().any(|(bid, close_cnt)| {
            !self.workspace.ephemeral_buffers.contains(&bid)
                && window_guard::is_last_dirty_buffer_reference(
                    self.workspace.splits.count_tabs_for_buffer(bid),
                    close_cnt,
                    self.workspace.vfs.get(bid),
                )
        })
    }

    pub(super) fn request_close_tab(&mut self, group_id: u64, tab_idx: usize) {
        let kind_opt = self
            .workspace
            .splits
            .find_group(group_id)
            .and_then(|g| g.tabs.get(tab_idx))
            .map(|t| t.kind);
        let Some(kind) = kind_opt else {
            return;
        };
        if let TabKind::Buffer(bid) = kind {
            if self.auto_save_enabled() && self.workspace.splits.count_tabs_for_buffer(bid) <= 1 {
                let _ = self.try_auto_save_buffer_for_close(bid);
                if self.attach_lossy_close_continuation(
                    bid,
                    PendingCloseAction::CloseTab { group_id, tab_idx },
                ) {
                    return;
                }
            }
        }
        if self.tab_needs_close_confirm(kind) {
            self.modals.pending_close = Some(PendingCloseAction::CloseTab { group_id, tab_idx });
        } else {
            self.force_close_tab(group_id, tab_idx);
        }
    }

    pub(super) fn request_close_multiple(&mut self, group_id: u64, tab_indices: Vec<usize>) {
        if tab_indices.is_empty() {
            return;
        }
        if self.auto_save_enabled() {
            let counts = self
                .workspace
                .splits
                .find_group(group_id)
                .map_or_default(|g| {
                    window_guard::collect_closing_buffer_counts(&g.tabs, &tab_indices)
                });
            for (bid, close_cnt) in counts {
                if self.workspace.splits.count_tabs_for_buffer(bid) <= close_cnt {
                    let _ = self.try_auto_save_buffer_for_close(bid);
                    if self.attach_lossy_close_continuation(
                        bid,
                        PendingCloseAction::CloseMultiple {
                            group_id,
                            tab_indices: tab_indices.clone(),
                        },
                    ) {
                        return;
                    }
                }
            }
        }
        let needs_confirm = self.close_multiple_needs_confirm(group_id, &tab_indices);
        if needs_confirm {
            self.modals.pending_close = Some(PendingCloseAction::CloseMultiple {
                group_id,
                tab_indices,
            });
        } else {
            self.force_close_multiple(group_id, &tab_indices);
        }
    }

    pub(super) fn force_close_tab(&mut self, group_id: u64, tab_idx: usize) {
        let head = self
            .workspace
            .splits
            .find_group(group_id)
            .and_then(|g| g.tabs.get(tab_idx))
            .map(|t| t.view.carets.primary().head);
        let closed = self
            .workspace
            .splits
            .find_group_mut(group_id)
            .and_then(|g| g.close_index(tab_idx));
        if let Some(kind) = closed {
            self.record_closed_tab_kind(kind, head);
            self.gc_unused_diff_tabs();
            self.gc_unused_merge_tabs();
            self.gc_unused_buffers();
        }
    }

    pub(super) fn force_close_tab_discarding(&mut self, group_id: u64, tab_idx: usize) {
        let kind_opt = self
            .workspace
            .splits
            .find_group(group_id)
            .and_then(|g| g.tabs.get(tab_idx))
            .map(|t| t.kind);
        self.force_close_tab(group_id, tab_idx);
        if let Some(TabKind::Buffer(bid)) = kind_opt {
            self.discard_unreferenced_buffer(bid);
        }
    }

    pub(super) fn force_close_multiple(&mut self, group_id: u64, tab_indices: &[usize]) {
        let mut sorted: Vec<usize> = tab_indices.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let mut closed = Vec::new();
        if let Some(g) = self.workspace.splits.find_group_mut(group_id) {
            for idx in sorted.into_iter().rev() {
                let head = g.tabs.get(idx).map(|t| t.view.carets.primary().head);
                if let Some(kind) = g.close_index(idx) {
                    closed.push((kind, head));
                }
            }
        }
        for (kind, head) in closed {
            self.record_closed_tab_kind(kind, head);
        }
        self.gc_unused_diff_tabs();
        self.gc_unused_merge_tabs();
        self.gc_unused_buffers();
    }

    pub(super) fn force_close_multiple_discarding(&mut self, group_id: u64, tab_indices: &[usize]) {
        let closed_bids: Vec<BufferId> =
            self.workspace
                .splits
                .find_group(group_id)
                .map_or_default(|g| {
                    tab_indices
                        .iter()
                        .filter_map(|&idx| match g.tabs.get(idx).map(|t| t.kind) {
                            Some(TabKind::Buffer(bid)) => Some(bid),
                            _ => None,
                        })
                        .collect()
                });
        self.force_close_multiple(group_id, tab_indices);
        for bid in closed_bids {
            self.discard_unreferenced_buffer(bid);
        }
    }

    #[cfg(any(target_os = "macos", test))]
    pub(super) fn has_dirty_buffers_for_exit(&self) -> bool {
        self.workspace.vfs.iter().any(|(&bid, b)| {
            !self.workspace.ephemeral_buffers.contains(&bid)
                && window_guard::buffer_is_dirty_for_close(b)
                && self.workspace.splits.contains_buffer(bid)
        })
    }

    pub(super) fn dirty_buffers_for_exit(&self) -> Vec<BufferId> {
        self.workspace
            .vfs
            .iter()
            .filter(|(&bid, b)| {
                !self.workspace.ephemeral_buffers.contains(&bid)
                    && window_guard::buffer_is_dirty_for_close(b)
                    && self.workspace.splits.contains_buffer(bid)
            })
            .map(|(&bid, _)| bid)
            .collect()
    }

    pub(super) fn has_dirty_diff_or_merge_for_exit(&self) -> bool {
        self.diff_merge
            .diff_tabs
            .iter()
            .any(|(&did, d)| self.workspace.splits.contains_diff_tab(did) && d.is_dirty())
            || self
                .diff_merge
                .merge_tabs
                .iter()
                .any(|(&mid, m)| self.workspace.splits.contains_merge_tab(mid) && m.is_dirty())
    }

    pub(super) fn sync_clipboard_push(&mut self, payload: ClipboardPayload) {
        if let Some(ref mut cb) = self.runtime.system_clipboard {
            let _ = cb.set_text(payload.text.clone());
        }
        self.runtime.last_clipboard = Some(payload);
    }

    pub(super) fn current_clipboard_payload(&mut self) -> Option<ClipboardPayload> {
        if let Some(ref mut cb) = self.runtime.system_clipboard {
            if let Ok(sys_txt) = cb.get_text() {
                if !sys_txt.is_empty() {
                    if let Some(ref latest) = self.runtime.last_clipboard {
                        if latest.text == sys_txt {
                            return Some(latest.clone());
                        }
                    }
                    let p = ClipboardPayload::plain(sys_txt);
                    self.runtime.last_clipboard = Some(p.clone());
                    return Some(p);
                }
            }
        }
        self.runtime.last_clipboard.clone()
    }

    pub(crate) fn toggle_tool_window(&mut self, tw: ToolWindowId) {
        match tw.side() {
            StripeSide::Left => {
                if self.panels.open_left_tw == Some(tw)
                    && self.panels.focus == FocusTarget::ToolWindow(tw)
                {
                    self.panels.open_left_tw = None;
                    self.panels.focus = FocusTarget::Editor;
                } else {
                    self.panels.open_left_tw = Some(tw);
                    self.panels.focus = FocusTarget::ToolWindow(tw);
                }
            }
            StripeSide::Bottom => {
                if self.panels.open_bottom_tw == Some(tw)
                    && self.panels.focus == FocusTarget::ToolWindow(tw)
                {
                    self.panels.open_bottom_tw = None;
                    self.panels.focus = FocusTarget::Editor;
                } else {
                    self.panels.open_bottom_tw = Some(tw);
                    self.panels.focus = FocusTarget::ToolWindow(tw);
                }
            }
        }
        if matches!(tw, ToolWindowId::GitLog | ToolWindowId::Commit) {
            if tw == ToolWindowId::Commit && self.auto_save_enabled() {
                let mut map = self.collect_carets_map();
                let batch = self
                    .workspace
                    .vfs
                    .save_all_auto(&self.cfg, &mut map, "Auto-Save");
                self.apply_carets_map(&map);
                self.record_saved_batch(batch);
            }
            self.refresh_git_state();
        }
    }

    /// Dismisses all transient popups/dialogs so at most one modal surface is open at a time.
    pub(super) fn close_transient_popups(&mut self) {
        self.modals.close_transient_popups();
    }

    /// Normalizes raw `egui-winit` events before `egui` consumes them (used by
    /// `eframe::App::raw_input_hook` on all platforms and callable directly by headless tests).
    pub(crate) fn preprocess_raw_input(
        &mut self,
        ctx: &egui::Context,
        raw_input: &mut egui::RawInput,
    ) {
        let frame_mods = ctx.input(|i| i.modifiers);
        crate::input::normalize_winit_clipboard_chords(
            raw_input,
            frame_mods,
            &mut self.runtime.shifted_v_keydown_seen,
        );
        self.runtime.raw_input_normalized_this_frame = true;
    }

    pub(super) fn any_modal_open(&self) -> bool {
        self.modals.any_modal_open(&self.panels)
    }
}

impl eframe::App for TextCragApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.preprocess_raw_input(ctx, raw_input);
        #[cfg(target_os = "macos")]
        if self.runtime.pending_macos_drag_release {
            let primary_down = crate::macos_native::is_primary_mouse_button_down();
            self.reconcile_pending_macos_drag_release(ctx, raw_input, primary_down);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render_frame(ui);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = ThemePalette::for_resolved(self.resolved_theme(), self.cfg.ui_font_size).chrome_bg;
        let [r, g, b, _] = c.to_normalized_gamma_f32();
        [r, g, b, 1.0]
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if !self.runtime.discard_dirty_on_exit && self.auto_save_enabled() {
            let mut map = self.collect_carets_map();
            let batch = self
                .workspace
                .vfs
                .save_all_auto(&self.cfg, &mut map, "Auto-Save (Exit)");
            self.apply_carets_map(&map);
            self.record_saved_batch_with_refresh(batch, false);
        }
        let _ = self.save_session();
        self.save_config();
        self.runtime.system_theme_watcher = None;
        #[cfg(target_os = "macos")]
        {
            self.runtime.native_macos_window = None;
        }
    }
}

/// Initializes bundled and system fonts on the provided `egui::Context`.
pub(crate) fn init_app_context(ctx: &egui::Context) {
    ctx.options_mut(|o| {
        o.input_options.surrender_focus_on = egui::SurrenderFocusOn::Presses;
    });
    install_app_fonts(ctx);
}
