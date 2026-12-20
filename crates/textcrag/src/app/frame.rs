//! Per-frame UI orchestration for [`TextCragApp`]: window/DPI sync, auto-save & FS polling,
//! global shortcut capture, top/bottom bars, perimeter stripes, docked panels,
//! and central editor split canvas.

use super::split_canvas::{
    collect_active_buffer_tabs, collect_active_diff_tabs, collect_active_image_tabs,
    collect_active_markdown_tabs, render_split_node, SplitCanvasDeps, SplitRenderCtx,
};
use super::window_guard::{
    evaluate_focus_loss_autosave, should_prompt_on_exit, should_sync_window_geometry,
    step_dpi_transition, update_window_geometry_state, FocusLossAutoSaveAction,
};
use super::{FocusTarget, PendingCloseAction, TextCragApp};
use crate::input::{collect_triggered_actions_in_context, collect_triggered_actions_matching};
use crate::macos_native::format_macos_window_title;
#[cfg(any(target_os = "macos", test))]
use crate::macos_native::{
    macos_window_title_matches, should_dispatch_macos_menu_command, MacMenuCommand, MacMenuSyncView,
};
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crate::theme::{apply_app_theme, compact_button, ThemePalette};
use crate::widgets::icons::{paint_icon, UiIcon};
use crate::widgets::menu_and_bars::{
    macos_titlebar_height, show_macos_titlebar, show_menu_bar, show_navigation_bar,
    show_status_bar, MacTitlebarContext, MacTitlebarOutput, MenuBarContext, MenuBarOutput,
    StatusBarAction, StatusBarContext, StatusBarImageInfo,
};
use crate::widgets::stripe::{vertical_stripe_button, ToolWindowId};
use crate::widgets::tabs_and_splits::TabKind;

use crag_core::{ActionId, BufferId, CaretSet, KeyContext, TextBuffer};
use egui::{Pos2, Rect, Stroke};
use std::time::{Duration, Instant};

pub(super) const GIT_BRANCH_POLL_INTERVAL: Duration = Duration::from_secs(5);

impl TextCragApp {
    /// Main per-frame UI layout & update pass (called by both `eframe::App::ui` and `--self-test`).
    pub(crate) fn render_frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if !std::mem::take(&mut self.runtime.raw_input_normalized_this_frame) {
            ctx.input_mut(|i| {
                let frame_mods = i.modifiers;
                let mut tmp = egui::RawInput {
                    events: std::mem::take(&mut i.events),
                    ..Default::default()
                };
                crate::input::normalize_winit_clipboard_chords(
                    &mut tmp,
                    frame_mods,
                    &mut self.runtime.shifted_v_keydown_seen,
                );
                i.events = tmp.events;
            });
        }
        self.poll_background_workers(&ctx);
        let pal = apply_app_theme(&ctx, &self.cfg, self.runtime.system_color_scheme);
        if let Some(hwnd) = self.runtime.native_hwnd {
            if self.runtime.last_dwm_theme != Some(pal.resolved_theme) {
                crate::win_dwm::sync_dwm_window_colors(
                    hwnd,
                    pal.dwm_caption_rgb,
                    pal.dwm_border_rgb,
                    !pal.is_light,
                );
                self.runtime.last_dwm_theme = Some(pal.resolved_theme);
            }
        }
        #[cfg(target_os = "macos")]
        if let Some(ref ns_win) = self.runtime.native_macos_window {
            if self.runtime.last_macos_theme != Some(pal.resolved_theme) {
                ns_win.sync_appearance(
                    [pal.chrome_bg.r(), pal.chrome_bg.g(), pal.chrome_bg.b()],
                    !pal.is_light,
                );
                self.runtime.last_macos_theme = Some(pal.resolved_theme);
            }
        }
        let in_dpi_transition = self.sync_window_and_dpi(&ctx);
        let idle_poll_wait = self.poll_autosave_and_fs(&ctx, in_dpi_transition);

        // Guard OS window close when dirty buffers/tabs remain (attempting Auto-Save first if enabled)
        if ctx.input(|i| i.viewport().close_requested()) && !self.runtime.allow_immediate_close {
            self.handle_window_close_request(&ctx);
        }

        let modal_open_at_start = self.any_modal_open();
        crate::theme::begin_app_modal_layer_frame(&ctx, modal_open_at_start);
        if modal_open_at_start && ctx.memory(|m| m.top_modal_layer().is_none()) {
            crate::theme::clear_egui_focus(&ctx);
            crate::theme::close_open_context_and_dropdown_menus(&ctx);
        }

        let mut dispatched = Vec::new();
        self.collect_frame_shortcuts(&ctx, &mut dispatched);
        self.render_top_bars(ui, &pal, modal_open_at_start, &mut dispatched);
        self.render_status_and_stripes(ui, &pal, modal_open_at_start, &mut dispatched);
        self.render_docked_and_floating_panels(
            ui,
            &pal,
            in_dpi_transition,
            modal_open_at_start,
            &mut dispatched,
        );
        self.render_central_canvas(ui, &pal, modal_open_at_start, &mut dispatched);
        self.render_all_popups(&ctx, &pal, &mut dispatched);

        if !dispatched.is_empty() {
            for act in dispatched {
                self.execute_action(&ctx, act);
            }
            ctx.request_repaint();
        }
        if self.modals.pending_push_dialog_after_commit {
            if self.vcs.git.is_none() {
                self.modals.pending_push_dialog_after_commit = false;
            } else if !self.any_modal_open() && !self.workers.is_git_network_in_flight() {
                self.modals.pending_push_dialog_after_commit = false;
                self.open_push_dialog();
                ctx.request_repaint();
            }
        }
        crate::theme::finish_app_modal_layer_frame(
            &ctx,
            modal_open_at_start,
            self.any_modal_open(),
        );
        self.commit_unfocused_diff_inline_edits(&ctx);
        self.request_diff_tab_staged_hunks_refresh();

        #[cfg(any(target_os = "macos", test))]
        self.sync_macos_native_chrome(&ctx);

        if self.diff_merge.pending_cli_close {
            self.diff_merge.pending_cli_close = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        // Schedule reactive repaints while idle so external disk reloads, conflict banners,
        // Follow Tail log updates, and idle Auto-Save run without waiting for keyboard input.
        // Scheduling at the end of `render_frame` with a 50ms floor ensures slow frames never
        // expire the timer before `ctx.run_ui` finishes (preserving `repaint_delay > 0`).
        if let Some(wait) = idle_poll_wait {
            ctx.request_repaint_after(wait);
        }
    }

    fn active_macos_title_parts(&self) -> (Option<&std::path::Path>, Option<&str>) {
        let active_tab_kind = self
            .workspace
            .splits
            .find_group(self.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .map(|t| t.kind);
        let active_title: Option<&str> = match active_tab_kind {
            Some(TabKind::Buffer(bid)) => self.workspace.vfs.get(bid).map(|b| b.title.as_str()),
            Some(TabKind::Diff(did)) => self
                .diff_merge
                .diff_tabs
                .get(&did)
                .map(|d| d.tab_title.as_str()),
            Some(TabKind::Merge(mid)) => self
                .diff_merge
                .merge_tabs
                .get(&mid)
                .map(|m| m.tab_title.as_str()),
            None => None,
        };
        (self.workspace.project_root.as_deref(), active_title)
    }

    /// Reconciles an omitted macOS `mouseUp:` after `performWindowDragWithEvent:` by injecting a
    /// synthetic primary-button release before the next event when the button is no longer held
    /// (or when a fresh primary press arrives without an intervening release).
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn reconcile_pending_macos_drag_release(
        &mut self,
        ctx: &egui::Context,
        raw_input: &mut egui::RawInput,
        primary_button_still_down: bool,
    ) {
        if !self.runtime.pending_macos_drag_release {
            return;
        }
        let saw_release = raw_input.events.iter().any(|ev| {
            matches!(
                ev,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                }
            )
        });
        if saw_release {
            self.runtime.pending_macos_drag_release = false;
            return;
        }
        let saw_new_press = raw_input.events.iter().any(|ev| {
            matches!(
                ev,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                }
            )
        });
        if !primary_button_still_down || saw_new_press {
            self.runtime.pending_macos_drag_release = false;
            if ctx.input(|i| i.pointer.primary_down()) {
                let pos = raw_input
                    .events
                    .iter()
                    .find_map(|ev| match ev {
                        egui::Event::PointerMoved(p)
                        | egui::Event::PointerButton { pos: p, .. } => Some(*p),
                        _ => None,
                    })
                    .or_else(|| ctx.input(|i| i.pointer.latest_pos()))
                    .unwrap_or(Pos2::ZERO);
                let release_mods = raw_input
                    .events
                    .iter()
                    .rev()
                    .find_map(|ev| match ev {
                        egui::Event::ModifiersChanged(m) => Some(*m),
                        _ => None,
                    })
                    .unwrap_or_else(|| ctx.input(|i| i.modifiers));
                raw_input.events.insert(
                    0,
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: release_mods,
                    },
                );
            }
        }
    }

    #[cfg(any(target_os = "macos", test))]
    fn sync_macos_native_chrome(&mut self, ctx: &egui::Context) {
        let mut needs_repaint = false;
        if self.runtime.native_menu_bar_active {
            let active_bid = self.active_buffer_id();
            let active_buf = active_bid.and_then(|id| self.workspace.vfs.get(id));
            let column_mode = self
                .workspace
                .splits
                .find_group(self.workspace.active_group_id)
                .and_then(|g| g.active_tab())
                .is_some_and(|t| t.view.carets.column_mode);
            let is_fullscreen = ctx.input(|i| i.viewport().fullscreen == Some(true));
            let markdown_preview_active = self.is_active_tab_markdown_preview_visible();
            let sync_view = MacMenuSyncView::capture(
                self.runtime.keymap_revision,
                &self.cfg,
                self.vcs.git.is_some(),
                active_buf,
                column_mode,
                markdown_preview_active,
                is_fullscreen,
            );
            self.runtime
                .macos_menu
                .sync_if_changed(sync_view, &self.keymap);

            let (project_root, active_title) = self.active_macos_title_parts();
            let title_matches = self
                .runtime
                .last_macos_title
                .as_deref()
                .is_some_and(|cached| {
                    macos_window_title_matches(cached, project_root, active_title)
                });
            if !title_matches {
                let title_text = format_macos_window_title(project_root, active_title);
                #[cfg(target_os = "macos")]
                if let Some(ref ns_win) = self.runtime.native_macos_window {
                    ns_win.set_title(&title_text);
                }
                self.runtime.last_macos_title = Some(title_text);
                needs_repaint = true;
            }
        }

        #[cfg(target_os = "macos")]
        let track_dirty =
            self.runtime.native_macos_window.is_some() || self.runtime.native_menu_bar_active;
        #[cfg(not(target_os = "macos"))]
        let track_dirty = self.runtime.native_menu_bar_active;
        if track_dirty {
            let any_dirty =
                self.has_dirty_buffers_for_exit() || self.has_dirty_diff_or_merge_for_exit();
            if self.runtime.last_macos_document_edited != Some(any_dirty) {
                #[cfg(target_os = "macos")]
                if let Some(ref ns_win) = self.runtime.native_macos_window {
                    ns_win.sync_document_edited(any_dirty);
                }
                self.runtime.last_macos_document_edited = Some(any_dirty);
                needs_repaint = true;
            }
        }

        let recording_shortcut = self.modals.settings_dialog.open
            && (self.modals.settings_dialog.listening_find_shortcut
                || self.modals.settings_dialog.rebinding_action.is_some());
        self.runtime
            .macos_menu
            .set_shortcut_recording(recording_shortcut);

        if needs_repaint {
            ctx.request_repaint();
        }
    }

    pub(super) fn handle_window_close_request(&mut self, ctx: &egui::Context) {
        if self.modals.blocking_confirm_modal_open() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            return;
        }
        if self.auto_save_enabled() {
            for bid in self.dirty_buffers_for_exit() {
                let _ = self.try_auto_save_buffer_for_close(bid);
                let remaining = self.dirty_buffers_for_exit();
                if self.attach_lossy_close_continuation(
                    bid,
                    PendingCloseAction::ExitApp {
                        dirty_buffers: remaining,
                    },
                ) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    return;
                }
            }
        }
        let dirty_buffers = self.dirty_buffers_for_exit();
        let has_dirty_diff = self.has_dirty_diff_or_merge_for_exit();
        if should_prompt_on_exit(
            !dirty_buffers.is_empty(),
            has_dirty_diff,
            self.cfg.confirm_exit,
        ) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.modals.pending_close = Some(PendingCloseAction::ExitApp { dirty_buffers });
        }
    }

    fn sync_window_and_dpi(&mut self, ctx: &egui::Context) -> bool {
        // Track cross-monitor DPI transitions (`ScaleFactorChanged` <-> `Resized` can land 1-2 frames apart
        // on Windows). Protect panel sizes & re-center modals cleanly once the new monitor settles!
        let dpi_step = step_dpi_transition(
            &mut self.runtime.last_ppp,
            &mut self.runtime.dpi_settle_frames,
            &mut self.runtime.dpi_epoch,
            ctx.pixels_per_point(),
        );
        if dpi_step.request_repaint {
            ctx.request_repaint();
        }
        if dpi_step.settled_now {
            let epoch = self.runtime.dpi_epoch;
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("crag_dpi_epoch"), epoch));
            self.modals.settings_dialog.was_open = false;
            self.modals.find_in_files.was_open = false;
        }
        let in_dpi_transition = dpi_step.in_transition;
        let in_size_move = self
            .runtime
            .native_hwnd
            .is_some_and(crate::win_dwm::is_window_in_size_move);

        // Track OS window maximized state & normal unmaximized size (ignoring startup settle,
        // minimized taskbar state, cross-monitor DPI transition frames, and active OS drag/resize).
        if self.runtime.startup_window_settle_frames > 0 {
            self.runtime.startup_window_settle_frames -= 1;
            if self.cfg.window_maximized {
                // Only re-assert `Maximized(true)` if the platform reported `maximized == Some(false)`
                // during startup settle; avoids redundant `ShowWindow(SW_MAXIMIZE)` calls on Windows
                // when the window is already maximized.
                #[cfg(target_os = "macos")]
                let reported_unmaximized =
                    if let Some(ref ns_win) = self.runtime.native_macos_window {
                        !ns_win.is_zoomed()
                    } else {
                        ctx.input(|i| i.viewport().maximized == Some(false))
                    };
                #[cfg(not(target_os = "macos"))]
                let reported_unmaximized = ctx.input(|i| i.viewport().maximized == Some(false));
                if reported_unmaximized {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                }
            }
            if self.runtime.startup_window_settle_frames == 0 {
                if let Some(hwnd) = self.runtime.native_hwnd {
                    crate::win_dwm::set_dwm_transitions_disabled(hwnd, false);
                }
            } else {
                ctx.request_repaint();
            }
        } else if !in_dpi_transition && !in_size_move {
            let (vp_minimized, vp_maximized, fullscreen, inner_size) = ctx.input(|i| {
                let vp = i.viewport();
                (
                    vp.minimized.unwrap_or(false),
                    vp.maximized,
                    vp.fullscreen.unwrap_or(false),
                    vp.inner_rect.map(|r| (r.width(), r.height())),
                )
            });
            #[cfg(target_os = "macos")]
            let (minimized, maximized) = if let Some(ref ns_win) = self.runtime.native_macos_window
            {
                (ns_win.is_miniaturized(), Some(ns_win.is_zoomed()))
            } else {
                (vp_minimized, vp_maximized)
            };
            #[cfg(not(target_os = "macos"))]
            let (minimized, maximized) = (vp_minimized, vp_maximized);
            if should_sync_window_geometry(in_dpi_transition, in_size_move, fullscreen) {
                let geom = update_window_geometry_state(
                    &mut self.cfg,
                    &mut self.runtime.restore_saved_size_on_unmaximize,
                    minimized,
                    maximized,
                    inner_size,
                );
                if geom.save_config {
                    self.save_config();
                }
                if let Some((w, h)) = geom.restore_inner_size {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
                }
            }
        }

        in_dpi_transition
    }

    fn poll_autosave_and_fs(
        &mut self,
        ctx: &egui::Context,
        in_dpi_transition: bool,
    ) -> Option<Duration> {
        // Auto-Save on focus loss (debounced 250ms so OS drag/snap focus flickers don't stall UI)
        let focused_now = ctx.input(|i| i.focused);
        let regained_focus = focused_now && !self.runtime.was_focused;
        self.runtime.currently_focused = focused_now;
        if focused_now {
            self.clear_deferred_focus_loss_autosaves();
            if regained_focus && self.vcs.git.is_some() {
                self.request_git_branch_poll();
            }
        }
        match evaluate_focus_loss_autosave(
            &mut self.runtime.was_focused,
            &mut self.runtime.focus_lost_since,
            focused_now,
            in_dpi_transition,
            self.cfg.auto_save_on_focus_loss,
            Instant::now(),
        ) {
            FocusLossAutoSaveAction::SaveNow => {
                let mut map = self.collect_carets_map();
                let batch =
                    self.workspace
                        .vfs
                        .save_all_auto(&self.cfg, &mut map, "Auto-Save (Focus Loss)");
                for bid in &batch.deferred_tail {
                    self.runtime
                        .deferred_tail_autosave
                        .entry(*bid)
                        .or_default()
                        .focus_loss = true;
                }
                self.apply_carets_map(&map);
                self.record_saved_batch(batch);
            }
            FocusLossAutoSaveAction::WaitRepaint(delay) => {
                ctx.request_repaint_after(delay);
            }
            FocusLossAutoSaveAction::None => {}
        }

        if self.cfg.auto_save_idle_enabled
            && self.runtime.last_auto_save_check.elapsed() >= Duration::from_secs(2)
        {
            self.runtime.last_auto_save_check = Instant::now();
            let mut map = self.collect_carets_map();
            let batch = self.workspace.vfs.auto_save_tick(&self.cfg, &mut map);
            for bid in &batch.deferred_tail {
                self.runtime
                    .deferred_tail_autosave
                    .entry(*bid)
                    .or_default()
                    .idle = true;
            }
            self.apply_carets_map(&map);
            self.record_saved_batch(batch);
        }

        if !self.runtime.in_memory_mode
            && !self.runtime.ephemeral_cli_mode
            && self.runtime.last_session_save.elapsed() >= Duration::from_secs(10)
        {
            self.runtime.last_session_save = Instant::now();
            let _ = self.save_session();
        }

        let mut has_follow_tail = false;
        let mut has_tail_verify_needed = false;
        let mut has_disk_buffer = false;
        for (&id, b) in self.workspace.vfs.iter() {
            if b.path.is_some() {
                has_disk_buffer = true;
                if b.follow_tail {
                    has_follow_tail = true;
                    if !b.is_binary && b.needs_tail_verify() && self.workers.can_submit_tail(id) {
                        has_tail_verify_needed = true;
                    }
                }
            }
        }

        let poll_interval = if has_follow_tail {
            Duration::from_millis(250)
        } else {
            Duration::from_millis(500)
        };
        let timer_due = self.runtime.last_fs_poll.elapsed() >= poll_interval;
        let has_pending_fs = self.workspace.vfs.has_pending_fs_events();

        let git_poll_due = self.vcs.git.is_some()
            && self.runtime.last_branch_poll.elapsed() >= GIT_BRANCH_POLL_INTERVAL;
        if timer_due || has_pending_fs || has_tail_verify_needed {
            if timer_due {
                self.runtime.last_fs_poll = Instant::now();
            }
            let mut tail_ids: Vec<BufferId> = self
                .workspace
                .vfs
                .iter()
                .filter(|(_, b)| b.follow_tail && !b.is_binary && b.path.is_some())
                .map(|(&id, _)| id)
                .collect();
            tail_ids.sort_by_key(|id| id.0);
            let skip_external_ids: std::collections::HashSet<BufferId> =
                tail_ids.iter().copied().collect();

            // Drain watcher notifications BEFORE scheduling Follow Tail jobs so watcher events
            // for tailed files carry `force_verify = true` into background verification without
            // doing synchronous reads/hashes on the UI thread.
            let mut map = self.collect_carets_map();
            let reloaded = self
                .workspace
                .vfs
                .poll_external_changes_skipping(&mut map, &skip_external_ids);
            self.apply_carets_map(&map);

            // Schedule live log tail streaming (`follow_tail`) off the render thread, prioritizing
            // buffers with pending watcher/autosave verification requests first.
            if !tail_ids.is_empty() {
                let mut submitted_priority: std::collections::HashSet<BufferId> =
                    std::collections::HashSet::new();
                for &tid in &tail_ids {
                    let needs_verify = self
                        .workspace
                        .vfs
                        .get(tid)
                        .is_some_and(TextBuffer::needs_tail_verify);
                    if !needs_verify || !self.workers.can_submit_tail(tid) {
                        continue;
                    }
                    let req_opt = self.workspace.vfs.prepare_tail_poll(tid);
                    if let Some(req) = req_opt {
                        submitted_priority.insert(tid);
                        self.request_tail_poll(tid, req);
                    }
                }
                if timer_due {
                    let len = tail_ids.len();
                    let start = self.runtime.tail_poll_cursor % len;
                    let mut next_cursor = start;
                    for offset in 0..len {
                        let idx = (start + offset) % len;
                        let tid = tail_ids[idx];
                        if submitted_priority.contains(&tid) || !self.workers.can_submit_tail(tid) {
                            continue;
                        }
                        let req_opt = self.workspace.vfs.prepare_tail_poll(tid);
                        if let Some(req) = req_opt {
                            self.request_tail_poll(tid, req);
                            next_cursor = (idx + 1) % len;
                        }
                    }
                    self.runtime.tail_poll_cursor = next_cursor;
                }
            }

            if has_pending_fs && !self.workspace.image_cache.markdown_images.is_empty() {
                self.clear_markdown_image_cache();
            }

            if !reloaded.is_empty() {
                for bid in reloaded {
                    let reloaded_path = self.workspace.vfs.get(bid).and_then(|b| b.path.clone());
                    self.syntax.invalidate_buffer(bid);
                    self.workspace.image_cache.invalidate_decoded_only(bid);
                    if let Some(ref p) = reloaded_path {
                        self.invalidate_markdown_image_path(p);
                    }
                    self.workers.clear_syntax_pending(bid);
                    self.workers.clear_image_pending_for_buffer(bid);
                    self.invalidate_find_bars_for_buffer(bid);
                    self.request_syntax_refresh(bid);
                }
                if self.modals.find_in_files.open
                    && !self.modals.find_in_files.opts.query.is_empty()
                {
                    let vcs_set: std::collections::HashSet<std::path::PathBuf> =
                        self.vcs.vcs_statuses.keys().cloned().collect();
                    let open_ids = self.open_editor_buffer_ids();
                    self.modals.find_in_files.recompute_with_open_ids(
                        self.workspace.project_root.as_deref(),
                        &self.workspace.vfs,
                        &vcs_set,
                        Some(&open_ids),
                    );
                }
                self.refresh_git_state();
            } else if timer_due && git_poll_due {
                self.request_git_branch_poll();
            }
        } else if git_poll_due {
            self.request_git_branch_poll();
        }

        let fs_wait = (has_follow_tail || has_disk_buffer).then(|| {
            poll_interval
                .saturating_sub(self.runtime.last_fs_poll.elapsed())
                .max(Duration::from_millis(50))
        });
        let git_wait = (self.vcs.git.is_some()
            && !self.workers.is_branch_poll_in_flight()
            && !self.workers.is_git_refresh_in_flight())
        .then(|| {
            GIT_BRANCH_POLL_INTERVAL
                .saturating_sub(self.runtime.last_branch_poll.elapsed())
                .max(Duration::from_millis(50))
        });
        match (fs_wait, git_wait) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    fn collect_frame_shortcuts(&mut self, ctx: &egui::Context, dispatched: &mut Vec<ActionId>) {
        if self.modals.settings_dialog.open || self.modals.show_keymap_picker {
            return;
        }
        let modal_open = self.any_modal_open();
        if !modal_open {
            if crate::theme::any_overlay_menu_or_popup_open(ctx) {
                return;
            }
            let text_focused = ctx.egui_wants_keyboard_input();
            if !text_focused && self.panels.focus == FocusTarget::Editor {
                let pasted = ctx.input(|i| {
                    i.events.iter().find_map(|ev| {
                        if let egui::Event::Paste(s) = ev {
                            if !s.is_empty() {
                                return Some(s.clone());
                            }
                        }
                        None
                    })
                });
                if let Some(s) = pasted {
                    if self
                        .runtime
                        .last_clipboard
                        .as_ref()
                        .map(|p| p.text.as_str())
                        != Some(s.as_str())
                    {
                        self.runtime.last_clipboard = Some(crag_core::ClipboardPayload::plain(s));
                    }
                }
            }
            let key_ctx = match self.panels.focus {
                FocusTarget::Editor => KeyContext::Editor,
                FocusTarget::ToolWindow(_) => KeyContext::ToolWindow,
            };
            dispatched.extend(collect_triggered_actions_in_context(
                ctx,
                &self.keymap,
                key_ctx,
                text_focused,
            ));
        } else if self.modals.search_all.open && !self.modals.blocking_confirm_modal_open() {
            // Allow live palette mode switching (Files / Actions / All / GotoLine) while palette is open
            dispatched.extend(collect_triggered_actions_matching(
                ctx,
                &self.keymap,
                KeyContext::Global,
                true,
                |act| {
                    matches!(
                        act,
                        ActionId::SearchAll
                            | ActionId::GotoFile
                            | ActionId::CommandPalette
                            | ActionId::GotoLine
                    )
                },
            ));
        }
    }

    fn render_top_bars(
        &mut self,
        root_ui: &mut egui::Ui,
        pal: &ThemePalette,
        modal_open_at_start: bool,
        dispatched: &mut Vec<ActionId>,
    ) {
        let ctx = root_ui.ctx().clone();
        let any_modal_open = modal_open_at_start || self.any_modal_open();
        let active_bid = self.active_buffer_id();
        let column_mode = self
            .workspace
            .splits
            .find_group(self.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .is_some_and(|t| t.view.carets.column_mode);
        let mut menu_out = MenuBarOutput::default();
        if self.runtime.native_menu_bar_active {
            let is_fullscreen = ctx.input(|i| i.viewport().fullscreen == Some(true));

            #[cfg(any(target_os = "macos", test))]
            {
                let blocking_confirm_open = self.modals.blocking_confirm_modal_open();
                let text_input_focused = ctx.egui_wants_keyboard_input();
                let mut mac_cmds = Vec::new();
                self.runtime.macos_menu.drain_commands(&mut mac_cmds);
                for cmd in mac_cmds {
                    if !should_dispatch_macos_menu_command(
                        &cmd,
                        any_modal_open,
                        blocking_confirm_open,
                        text_input_focused,
                    ) {
                        continue;
                    }
                    match cmd {
                        MacMenuCommand::Action(act) => menu_out.dispatched.push(act),
                        MacMenuCommand::OpenRecentProject(p) => {
                            menu_out.open_recent_project = Some(p);
                        }
                        MacMenuCommand::ClearRecentProjects => {
                            menu_out.clear_recent_projects = true;
                        }
                        MacMenuCommand::SetEncoding(enc) => menu_out.set_encoding = Some(enc),
                        MacMenuCommand::SetLineEnding(le) => menu_out.set_line_ending = Some(le),
                    }
                }
            }

            #[cfg(any(target_os = "macos", test))]
            let title_text: std::borrow::Cow<'_, str> = {
                let (project_root, active_title) = self.active_macos_title_parts();
                if let Some(cached) = self
                    .runtime
                    .last_macos_title
                    .as_deref()
                    .filter(|c| macos_window_title_matches(c, project_root, active_title))
                {
                    std::borrow::Cow::Borrowed(cached)
                } else {
                    std::borrow::Cow::Owned(format_macos_window_title(project_root, active_title))
                }
            };
            #[cfg(not(any(target_os = "macos", test)))]
            let title_text = {
                let (project_root, active_title) = self.active_macos_title_parts();
                format_macos_window_title(project_root, active_title)
            };
            let window_focused = self.runtime.currently_focused;

            let mut title_out = MacTitlebarOutput::default();
            egui::Panel::top("macos_titlebar")
                .exact_size(macos_titlebar_height(pal))
                .frame(egui::Frame::NONE.fill(pal.chrome_bg))
                .show(root_ui, |ui| {
                    title_out = show_macos_titlebar(
                        ui,
                        &MacTitlebarContext {
                            title: &title_text,
                            keymap: &self.keymap,
                            window_focused,
                            is_fullscreen,
                            pal,
                        },
                    );
                });
            if title_out.open_search_all && !any_modal_open {
                menu_out.dispatched.push(ActionId::SearchAll);
            }
            if title_out.start_drag && !any_modal_open {
                #[cfg(target_os = "macos")]
                {
                    let drag_started = if let Some(ref ns_win) = self.runtime.native_macos_window {
                        ns_win.start_window_drag()
                    } else {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        true
                    };
                    if drag_started {
                        ctx.stop_dragging();
                        self.runtime.pending_macos_drag_release = true;
                    } else if let Some(latch_id) = title_out.drag_init_id {
                        ctx.data_mut(|d| d.insert_temp(latch_id, false));
                    }
                }
                #[cfg(not(target_os = "macos"))]
                {
                    let _ = title_out.drag_init_id;
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    ctx.stop_dragging();
                    #[cfg(test)]
                    {
                        self.runtime.pending_macos_drag_release = true;
                    }
                }
            }
            #[cfg(target_os = "macos")]
            if title_out.double_clicked && !any_modal_open {
                if let Some(ref ns_win) = self.runtime.native_macos_window {
                    ns_win.perform_titlebar_double_click();
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = title_out.double_clicked;
        } else {
            egui::Panel::top("menu_bar")
                .exact_size(pal.m.menu_bar_h)
                .frame(egui::Frame::NONE.fill(pal.chrome_bg))
                .show(root_ui, |ui| {
                    let active_buf = active_bid.and_then(|id| self.workspace.vfs.get(id));
                    let markdown_preview_active = self.is_active_tab_markdown_preview_visible();
                    let bar_out = show_menu_bar(
                        ui,
                        &MenuBarContext {
                            keymap: &self.keymap,
                            cfg: &self.cfg,
                            git_active: self.vcs.git.is_some(),
                            active_buf,
                            column_mode,
                            markdown_preview_active,
                            pal,
                        },
                    );
                    if !any_modal_open {
                        menu_out = bar_out;
                    }
                });
        }
        dispatched.extend(menu_out.dispatched);
        if let Some(p) = menu_out.open_recent_project {
            self.open_project_folder(p, false);
        }
        if menu_out.clear_recent_projects {
            self.cfg.recent_projects.clear();
            self.save_config();
            self.runtime.status_msg = "Cleared recent projects".into();
        }
        if let Some(bid) = active_bid {
            if let Some(enc) = menu_out.set_encoding {
                self.request_convert_encoding(bid, enc);
            }
            if let Some(le) = menu_out.set_line_ending {
                self.request_set_line_ending(bid, le);
            }
        }

        if self.cfg.show_navigation_bar {
            let active_diff_id = self.active_diff_tab_id();
            let mut nav_act = crate::widgets::menu_and_bars::NavBarAction::default();
            egui::Panel::top("nav_bar")
                .exact_size(pal.m.nav_bar_h)
                .frame(egui::Frame::NONE.fill(pal.chrome_bg))
                .show(root_ui, |ui| {
                    let active_path = active_bid
                        .and_then(|id| self.workspace.vfs.get(id))
                        .and_then(|b| b.path.as_deref())
                        .or_else(|| {
                            active_diff_id
                                .and_then(|did| self.diff_merge.diff_tabs.get(&did))
                                .and_then(|d| d.target_right_path.as_deref())
                        });
                    nav_act = show_navigation_bar(
                        ui,
                        self.workspace.project_root.as_deref(),
                        active_path,
                        pal,
                    );
                });
            if !any_modal_open {
                if let Some(p) = nav_act.open_file {
                    self.open_file_at(&p, None, None);
                }
                if let Some((p, kind)) = nav_act.copy_path {
                    self.copy_path_to_clipboard(&p, kind);
                }
                if let Some(p) = nav_act.reveal_in_project {
                    self.reveal_path_in_project_tree(&p);
                }
                if let Some(p) = nav_act.reveal_in_os {
                    self.reveal_path_in_file_manager(&p);
                }
                if let Some(p) = nav_act.open_in_terminal {
                    self.open_path_in_terminal(&p);
                }
                if let Some(dir) = nav_act.find_in_folder {
                    self.open_find_in_directory(&dir, false);
                }
                if let Some(parent_dir) = nav_act.new_file_in_dir {
                    self.panels.open_left_tw = Some(ToolWindowId::Project);
                    self.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
                    self.panels.project_tree.file_op_error = None;
                    self.panels.project_tree.file_op_modal =
                        Some(crate::tool_windows::project_tree::FileOpModal::NewFile {
                            parent_dir,
                            name: String::new(),
                        });
                }
                if let Some(parent_dir) = nav_act.new_dir_in_dir {
                    self.panels.open_left_tw = Some(ToolWindowId::Project);
                    self.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
                    self.panels.project_tree.file_op_error = None;
                    self.panels.project_tree.file_op_modal =
                        Some(crate::tool_windows::project_tree::FileOpModal::NewDir {
                            parent_dir,
                            name: String::new(),
                        });
                }
            }
        }
    }

    fn render_status_and_stripes(
        &mut self,
        root_ui: &mut egui::Ui,
        pal: &ThemePalette,
        modal_open_at_start: bool,
        dispatched: &mut Vec<ActionId>,
    ) {
        let any_modal_open = modal_open_at_start || self.any_modal_open();
        // Bottom Status Bar
        if self.cfg.show_status_bar {
            let active_bid = self.active_buffer_id();
            let indexing = self.workspace.workspace_index.is_indexing();

            let mut sb_act = StatusBarAction::default();
            let active_lang = active_bid.map(|id| {
                self.cached_buffer_language(id)
                    .unwrap_or_else(|| self.detect_buffer_language(id))
            });
            egui::Panel::bottom("status_bar")
                .exact_size(pal.m.status_bar_h)
                .frame(egui::Frame::NONE.fill(pal.chrome_bg))
                .show(root_ui, |ui| {
                    let active_buf = active_bid.and_then(|id| self.workspace.vfs.get(id));
                    let active_tab = self
                        .workspace
                        .splits
                        .find_group(self.workspace.active_group_id)
                        .and_then(|g| g.active_tab());
                    let active_carets = active_tab.map(|t| &t.view.carets);
                    let active_image_info =
                        active_bid
                            .zip(active_buf)
                            .zip(active_tab)
                            .and_then(|((bid, buf), tab)| {
                                let fmt = self
                                    .workspace
                                    .image_cache
                                    .detect_buffer_image_format(bid, buf)?;
                                let pure_preview = if fmt.is_svg() {
                                    tab.view.image_view.svg_mode
                                        == crate::widgets::image_viewer::SvgViewMode::Preview
                                } else {
                                    !tab.view.image_view.show_hex_fallback
                                };
                                if !pure_preview {
                                    return None;
                                }
                                let (dimensions, frame_count, file_size_bytes) = self
                                    .workspace
                                    .image_cache
                                    .entries
                                    .get(&bid)
                                    .and_then(|e| match &e.state {
                                        crate::widgets::image_viewer::ImageLoadState::Ready(
                                            asset,
                                        ) => Some((
                                            Some((asset.natural_width, asset.natural_height)),
                                            asset.frames.len(),
                                            Some(asset.file_size_bytes),
                                        )),
                                        _ => None,
                                    })
                                    .unwrap_or((
                                        None,
                                        1,
                                        (buf.disk_len > 0).then_some(buf.disk_len),
                                    ));
                                Some(StatusBarImageInfo {
                                    format_label: fmt.badge_label(),
                                    dimensions,
                                    frame_count,
                                    file_size_bytes,
                                    zoom_pct: (tab.view.image_view.last_effective_zoom * 100.0)
                                        .round()
                                        as u32,
                                })
                            });
                    let git_busy_note = self.workers.git_network_busy_note();
                    sb_act = show_status_bar(
                        ui,
                        &StatusBarContext {
                            status_msg: &self.runtime.status_msg,
                            active_buf,
                            active_lang,
                            active_image_info,
                            carets: active_carets,
                            git_branch: self.vcs.cached_branch.as_deref(),
                            git_ahead_behind: self.vcs.cached_ahead_behind,
                            git_network_in_flight: self.workers.is_git_network_in_flight(),
                            git_busy_note: git_busy_note.as_deref(),
                            modal_open: any_modal_open,
                            indexing,
                            cfg: &self.cfg,
                            pal,
                        },
                    );
                });

            if !any_modal_open {
                if sb_act.goto_line {
                    dispatched.push(ActionId::GotoLine);
                }
                if sb_act.toggle_auto_save {
                    dispatched.push(ActionId::ToggleAutoSave);
                }
                if sb_act.open_branches {
                    dispatched.push(ActionId::GitBranchesPopup);
                }
                if sb_act.git_pull && !self.workers.is_git_network_in_flight() {
                    dispatched.push(ActionId::GitPull);
                }
                if sb_act.git_push && !self.workers.is_git_network_in_flight() {
                    dispatched.push(ActionId::GitPush);
                }
                if let Some(bid) = active_bid {
                    if let Some(lang_override) = sb_act.set_language {
                        if let Some(b) = self.workspace.vfs.get_mut(bid) {
                            b.language_override =
                                lang_override.map(|l| l.display_name().to_string());
                        }
                        self.syntax.invalidate_buffer(bid);
                        self.workspace.clear_markdown_view_textures_for_buffer(bid);
                        self.workers.clear_syntax_pending(bid);
                        self.invalidate_find_bars_for_buffer(bid);
                        self.request_syntax_refresh(bid);
                        self.runtime.status_msg = match lang_override {
                            Some(l) => format!("Syntax language set to {}", l.display_name()),
                            None => "Syntax language set to Auto-Detect".into(),
                        };
                    }
                    if let Some(le) = sb_act.set_line_ending {
                        self.request_set_line_ending(bid, le);
                    }
                    if let Some(enc) = sb_act.convert_encoding {
                        self.request_convert_encoding(bid, enc);
                    }
                    if let Some(enc) = sb_act.reload_encoding {
                        self.request_reload_with_encoding(bid, enc);
                    }
                    if let Some(ind) = sb_act.set_indent {
                        if let Some(b) = self.workspace.vfs.get_mut(bid) {
                            b.indent_style = ind;
                        }
                    }
                    if sb_act.toggle_read_only {
                        if self.workspace.ephemeral_buffers.contains(&bid) {
                            self.runtime.status_msg = "Git revision buffers are read-only".into();
                        } else if let Some(b) = self.workspace.vfs.get_mut(bid) {
                            b.read_only = !b.read_only;
                        }
                    }
                }
            }
        }

        // Left Panel Icon Rail (Project & Commit top-anchored, Git & Find bottom-anchored)
        let commit_str = if self.panels.commit_pane.files.is_empty() {
            None
        } else {
            Some(self.panels.commit_pane.files.len().to_string())
        };
        let find_str = if self.panels.find_results.matches.is_empty() {
            None
        } else {
            Some(self.panels.find_results.matches.len().to_string())
        };

        egui::Panel::left("left_stripe")
            .exact_size(pal.m.stripe_w)
            .resizable(false)
            .frame(egui::Frame::NONE.fill(pal.stripe_bg))
            .show(root_ui, |ui| {
                let r = ui.max_rect();
                ui.painter().line_segment(
                    [
                        Pos2::new(r.max.x - 0.5, r.min.y),
                        Pos2::new(r.max.x - 0.5, r.max.y),
                    ],
                    Stroke::new(1.0_f32, pal.border_dark),
                );
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add_space(8.0);
                let project_sc = self
                    .keymap
                    .shortcut_label(ToolWindowId::Project.toggle_action());
                if vertical_stripe_button(
                    ui,
                    ToolWindowId::Project,
                    self.panels.open_left_tw == Some(ToolWindowId::Project),
                    true,
                    None,
                    &project_sc,
                    pal,
                ) && !any_modal_open
                {
                    self.toggle_tool_window(ToolWindowId::Project);
                }
                let commit_sc = self
                    .keymap
                    .shortcut_label(ToolWindowId::Commit.toggle_action());
                if vertical_stripe_button(
                    ui,
                    ToolWindowId::Commit,
                    self.panels.open_left_tw == Some(ToolWindowId::Commit),
                    true,
                    commit_str.as_deref(),
                    &commit_sc,
                    pal,
                ) && !any_modal_open
                {
                    self.toggle_tool_window(ToolWindowId::Commit);
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.add_space(8.0);
                    let find_sc = self
                        .keymap
                        .shortcut_label(ToolWindowId::Find.toggle_action());
                    if vertical_stripe_button(
                        ui,
                        ToolWindowId::Find,
                        self.panels.open_bottom_tw == Some(ToolWindowId::Find),
                        true,
                        find_str.as_deref(),
                        &find_sc,
                        pal,
                    ) && !any_modal_open
                    {
                        self.toggle_tool_window(ToolWindowId::Find);
                    }
                    let git_sc = self
                        .keymap
                        .shortcut_label(ToolWindowId::GitLog.toggle_action());
                    if vertical_stripe_button(
                        ui,
                        ToolWindowId::GitLog,
                        self.panels.open_bottom_tw == Some(ToolWindowId::GitLog),
                        true,
                        None,
                        &git_sc,
                        pal,
                    ) && !any_modal_open
                    {
                        self.toggle_tool_window(ToolWindowId::GitLog);
                    }
                });
            });
    }

    fn render_docked_and_floating_panels(
        &mut self,
        root_ui: &mut egui::Ui,
        pal: &ThemePalette,
        in_dpi_transition: bool,
        modal_open_at_start: bool,
        dispatched: &mut Vec<ActionId>,
    ) {
        let screen_rect = root_ui.ctx().content_rect();

        // Open Left Panel (`Project` / `Commit`) — sits on outer Inverted-L shell
        if let Some(tw) = self.panels.open_left_tw {
            let min_left_w = (160.0 * pal.m.scale).round();
            let max_left_w = (screen_rect.width() * 0.65).max(min_left_w + 20.0);
            let width = self.panels.left_panel_width.clamp(min_left_w, max_left_w);
            let panel_resp =
                egui::Panel::left(egui::Id::unique(("left_tw_panel", self.runtime.dpi_epoch)))
                    .default_size(width)
                    .size_range(min_left_w..=max_left_w)
                    .resizable(true)
                    .show_separator_line(false)
                    .frame(egui::Frame::NONE.fill(pal.panel_bg))
                    .show(root_ui, |ui| {
                        self.render_tool_window_body(ui, tw, pal, modal_open_at_start, dispatched);
                        if pal.inset_gap <= 0.0 {
                            let pr = ui.max_rect();
                            ui.painter().line_segment(
                                [
                                    Pos2::new(pr.max.x - 0.5, pr.min.y),
                                    Pos2::new(pr.max.x - 0.5, pr.max.y),
                                ],
                                Stroke::new(1.0_f32, pal.border_hairline),
                            );
                        }
                    });
            if !in_dpi_transition && screen_rect.width() >= 640.0 {
                self.panels.left_panel_width = panel_resp.response.rect.width();
            }
        }

        // Open Bottom Panel (`Git Log` / `Find`) — sibling Inverted-L rounded inset card
        if let Some(tw) = self.panels.open_bottom_tw {
            let min_bot_h = (110.0 * pal.m.scale).round();
            let max_bot_h = (screen_rect.height() * 0.65).max(min_bot_h + 20.0);
            let height = self.panels.bottom_panel_height.clamp(min_bot_h, max_bot_h);
            let gap = pal.inset_gap;
            let rad = pal.inset_radius;
            let panel_resp = egui::Panel::bottom(egui::Id::unique((
                "bottom_tw_panel",
                self.runtime.dpi_epoch,
            )))
            .default_size(height)
            .size_range(min_bot_h..=max_bot_h)
            .resizable(true)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(pal.shell_bg))
            .show(root_ui, |ui| {
                let (_, outer) = ui.allocate_space(ui.available_size());
                if gap > 0.0 {
                    let card_rect = Rect::from_min_max(
                        Pos2::new(outer.min.x + gap, outer.min.y),
                        Pos2::new(
                            (outer.max.x - gap).max(outer.min.x + gap + 20.0),
                            (outer.max.y - gap).max(outer.min.y + 20.0),
                        ),
                    );
                    ui.painter().rect_filled(card_rect, rad, pal.editor_bg);
                    let inner_rect = card_rect.shrink(1.0);
                    let mut card_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(inner_rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    card_ui.set_clip_rect(inner_rect.intersect(ui.clip_rect()));
                    self.render_tool_window_body(
                        &mut card_ui,
                        tw,
                        pal,
                        modal_open_at_start,
                        dispatched,
                    );
                    ui.painter().rect_stroke(
                        card_rect,
                        rad,
                        Stroke::new(1.0_f32, pal.border_hairline),
                        egui::StrokeKind::Inside,
                    );
                } else {
                    self.render_tool_window_body(ui, tw, pal, modal_open_at_start, dispatched);
                    ui.painter().line_segment(
                        [
                            Pos2::new(outer.min.x, outer.min.y + 0.5),
                            Pos2::new(outer.max.x, outer.min.y + 0.5),
                        ],
                        Stroke::new(1.0_f32, pal.border_hairline),
                    );
                }
            });
            if !in_dpi_transition && screen_rect.height() >= 420.0 {
                self.panels.bottom_panel_height = panel_resp.response.rect.height();
            }
        }
    }

    fn render_central_canvas(
        &mut self,
        root_ui: &mut egui::Ui,
        pal: &ThemePalette,
        modal_open_at_start: bool,
        dispatched: &mut Vec<ActionId>,
    ) {
        let gap = pal.inset_gap;
        let rad = pal.inset_radius;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(pal.shell_bg))
            .show(root_ui, |ui| {
                let (_, outer) = ui.allocate_space(ui.available_size());
                let card_rect = if gap > 0.0 {
                    Rect::from_min_max(
                        Pos2::new(outer.min.x + gap, outer.min.y + gap),
                        Pos2::new(
                            (outer.max.x - gap).max(outer.min.x + gap + 20.0),
                            (outer.max.y - gap).max(outer.min.y + gap + 20.0),
                        ),
                    )
                } else {
                    outer
                };
                ui.painter().rect_filled(card_rect, rad, pal.editor_bg);
                let inner_rect = if gap > 0.0 {
                    card_rect.shrink(1.0)
                } else {
                    card_rect
                };
                let mut canvas_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(inner_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                canvas_ui.set_clip_rect(inner_rect.intersect(ui.clip_rect()));
                canvas_ui.spacing_mut().item_spacing.y = 0.0;
                {
                    let ui = &mut canvas_ui;
                    let any_modal_open = modal_open_at_start || self.any_modal_open();
                    // External disk conflict banner (theme-safe contrast + right-aligned action buttons)
                    let mut has_conflict_banner = false;
                    if let Some(conflict) = self.workspace.vfs.conflicts().first().cloned() {
                        has_conflict_banner = true;
                        let top_rad = if gap > 0.0 {
                            (pal.inset_radius as u8).saturating_sub(1)
                        } else {
                            0
                        };
                        let conf_resp = egui::Frame::NONE
                            .fill(pal.diff_conflict_bg)
                            .corner_radius(egui::CornerRadius {
                                nw: top_rad,
                                ne: top_rad,
                                sw: 0,
                                se: 0,
                            })
                            .inner_margin(egui::Margin::symmetric(14, 8))
                            .show(ui, |ui| {
                                let avail_w = ui.available_width().max(120.0);
                                let row_h = pal.m.row_h.max(28.0);
                                let (_, row_rect) = ui.allocate_space(egui::vec2(avail_w, row_h));
                                let mut btns_left_x = row_rect.max.x;

                                // Lay out right-aligned action buttons first so long file paths
                                // never push buttons outside the panel's right clip boundary.
                                let mut btn_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(row_rect)
                                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                                );
                                btn_ui.set_clip_rect(row_rect.intersect(ui.clip_rect()));
                                btn_ui.spacing_mut().item_spacing.x = 8.0;
                                let diff_btn = compact_button(&mut btn_ui, "View Diff", false, pal);
                                btns_left_x = btns_left_x.min(diff_btn.rect.min.x);
                                if !any_modal_open && diff_btn.clicked() {
                                    let mem = self
                                        .workspace
                                        .vfs
                                        .get(conflict.buffer_id)
                                        .map_or_default(TextBuffer::text);
                                    let fname = conflict.path.file_name().map_or_else(
                                        || conflict.path.display().to_string(),
                                        |s| s.to_string_lossy().into_owned(),
                                    );
                                    let dedup_key =
                                        format!("disk_conflict:{}", conflict.path.display());
                                    let existing_dirty =
                                        self.diff_merge.diff_tabs.values().any(|d| {
                                            d.dedup_key.as_deref() == Some(dedup_key.as_str())
                                                && d.is_dirty()
                                        });
                                    let did = self.open_diff_tab(DiffTabSpec {
                                        dedup_key: Some(dedup_key),
                                        tab_title: format!("Disk Diff: {fname}"),
                                        tooltip: format!(
                                            "Disk Conflict Diff — {}",
                                            conflict.path.display()
                                        ),
                                        left: DiffPaneSpec {
                                            label: "On Disk".to_string(),
                                            text: &conflict.disk_text,
                                            editable: false,
                                        },
                                        right: DiffPaneSpec {
                                            label: "In Memory".to_string(),
                                            text: &mem,
                                            editable: true,
                                        },
                                        target_right_path: Some(conflict.path.clone()),
                                    });
                                    if existing_dirty {
                                        self.runtime.status_msg = format!(
                                            "Diff tab for {fname} has unsaved edits; \
                                             still comparing against earlier disk version"
                                        );
                                    } else if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did)
                                    {
                                        d.target_right_disk_snapshot =
                                            Some(conflict.disk_snapshot.clone());
                                    }
                                }
                                let overwrite_btn =
                                    compact_button(&mut btn_ui, "Overwrite Disk", false, pal);
                                btns_left_x = btns_left_x.min(overwrite_btn.rect.min.x);
                                if !any_modal_open && overwrite_btn.clicked() {
                                    self.resolve_conflict_overwrite(
                                        conflict.buffer_id,
                                        &conflict.disk_snapshot,
                                    );
                                }
                                let keep_btn =
                                    compact_button(&mut btn_ui, "Keep Memory", false, pal);
                                btns_left_x = btns_left_x.min(keep_btn.rect.min.x);
                                if !any_modal_open && keep_btn.clicked() {
                                    self.workspace.vfs.dismiss_conflict(conflict.buffer_id);
                                }
                                let load_btn =
                                    compact_button(&mut btn_ui, "Load Disk Changes", true, pal);
                                btns_left_x = btns_left_x.min(load_btn.rect.min.x);
                                if !any_modal_open && load_btn.clicked() {
                                    let mut map = self.collect_carets_map();
                                    let mut dummy = CaretSet::single(0);
                                    let carets =
                                        map.get_mut(&conflict.buffer_id).unwrap_or(&mut dummy);
                                    let reload_res = self
                                        .workspace
                                        .vfs
                                        .get_mut(conflict.buffer_id)
                                        .map(|b| b.reload_from_disk(carets));
                                    self.apply_carets_map(&map);
                                    match reload_res {
                                        Some(Ok(())) => {
                                            self.workspace.vfs.clear_conflict(conflict.buffer_id);
                                            self.clamp_open_carets_and_invalidate(
                                                conflict.buffer_id,
                                            );
                                            self.runtime.status_msg = format!(
                                                "Loaded disk changes for {}",
                                                conflict.path.display()
                                            );
                                        }
                                        Some(Err(err)) => {
                                            self.runtime.status_msg = format!(
                                                "Failed to load disk changes for {}: {err}",
                                                conflict.path.display()
                                            );
                                        }
                                        None => {}
                                    }
                                }

                                let left_rect = Rect::from_min_max(
                                    row_rect.min,
                                    Pos2::new(
                                        (btns_left_x - 8.0).max(row_rect.min.x + 40.0),
                                        row_rect.max.y,
                                    ),
                                );
                                let mut left_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(left_rect)
                                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                );
                                left_ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                                left_ui.spacing_mut().item_spacing.x = 6.0;
                                let (ic_r, _) = left_ui.allocate_exact_size(
                                    egui::vec2(pal.m.icon_sz, pal.m.icon_sz),
                                    egui::Sense::hover(),
                                );
                                paint_icon(
                                    left_ui.painter(),
                                    ic_r.center(),
                                    (pal.m.icon_sz - 2.0).max(13.0),
                                    UiIcon::WarningTriangle,
                                    pal.error_color,
                                );
                                let full_path = conflict.path.display().to_string();
                                left_ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(format!(
                                                "File changed on disk: {full_path}"
                                            ))
                                            .size(pal.m.font_sm)
                                            .strong()
                                            .color(pal.text_primary),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(full_path);
                            });
                        let br = conf_resp.response.rect;
                        ui.painter().line_segment(
                            [
                                Pos2::new(br.min.x, br.max.y - 0.5),
                                Pos2::new(br.max.x, br.max.y - 0.5),
                            ],
                            Stroke::new(1.0_f32, pal.border_dark),
                        );
                    }

                    // Pre-pass: schedule syntax, gutter hunks, and blame refreshes for active
                    // buffer tabs before mutably borrowing `workspace.splits` (eliminates
                    // per-frame SplitNode/view clones).
                    let mut active_buf_tabs = Vec::new();
                    collect_active_buffer_tabs(&self.workspace.splits, &mut active_buf_tabs);
                    for (bid, needs_fresh_syntax, show_blame) in active_buf_tabs {
                        self.request_syntax_refresh(bid);
                        if needs_fresh_syntax
                            && self
                                .workspace
                                .vfs
                                .get(bid)
                                .is_some_and(|b| !b.is_large_file)
                        {
                            self.ensure_syntax_fresh(bid);
                        }
                        self.request_gutter_hunks_refresh(bid);
                        if show_blame {
                            if let Some(p) =
                                self.workspace.vfs.get(bid).and_then(|b| b.path.clone())
                            {
                                self.request_blame_file(p);
                            }
                        }
                    }

                    let mut active_img_tabs = Vec::new();
                    collect_active_image_tabs(&self.workspace.splits, &mut active_img_tabs);
                    let ctx = ui.ctx().clone();
                    let ppp = ctx.pixels_per_point().max(1.0);
                    // Aggregate active image tabs by `BufferId` (taking the max desired SVG
                    // raster bucket across splits) so opening the same SVG in multiple splits at
                    // different zoom levels never thrashes in an infinite re-rasterization loop.
                    let mut aggregated_img_reqs: std::collections::HashMap<BufferId, u32> =
                        std::collections::HashMap::new();
                    let mut img_req_order: Vec<BufferId> = Vec::new();
                    for (bid, svg_mode, show_hex_fallback, last_zoom) in active_img_tabs {
                        let fmt_opt = self.workspace.vfs.get(bid).and_then(|b| {
                            self.workspace
                                .image_cache
                                .detect_buffer_image_format(bid, b)
                        });
                        if let Some(fmt) = fmt_opt {
                            let wants_image = if fmt.is_svg() {
                                svg_mode != crate::widgets::image_viewer::SvgViewMode::Code
                            } else {
                                !show_hex_fallback
                            };
                            if wants_image {
                                let svg_max_side = if fmt.is_svg() {
                                    self.workspace
                                        .image_cache
                                        .entries
                                        .get(&bid)
                                        .and_then(|e| match &e.state {
                                            crate::widgets::image_viewer::ImageLoadState::Ready(
                                                a,
                                            ) => Some(
                                                crate::widgets::image_viewer::quantize_svg_raster_max_side(
                                                    a.natural_width.max(1) as f32,
                                                    a.natural_height.max(1) as f32,
                                                    last_zoom,
                                                    ppp,
                                                ),
                                            ),
                                            _ => None,
                                        })
                                        .unwrap_or(0)
                                } else {
                                    0
                                };
                                aggregated_img_reqs
                                    .entry(bid)
                                    .and_modify(|cur| *cur = (*cur).max(svg_max_side))
                                    .or_insert_with(|| {
                                        img_req_order.push(bid);
                                        svg_max_side
                                    });
                            }
                        }
                    }
                    for bid in img_req_order {
                        if let Some(&svg_max_side) = aggregated_img_reqs.get(&bid) {
                            if let Some(debounce_wait) =
                                self.request_buffer_image_refresh(bid, svg_max_side, ppp)
                            {
                                ctx.request_repaint_after(debounce_wait);
                            }
                        }
                    }
                    let mut active_diff_tabs = Vec::new();
                    collect_active_diff_tabs(&self.workspace.splits, &mut active_diff_tabs);
                    for did in active_diff_tabs {
                        self.request_diff_image_refreshes(did, ppp);
                    }

                    let mut active_md_tabs = Vec::new();
                    collect_active_markdown_tabs(&self.workspace.splits, &mut active_md_tabs);
                    for (bid, md_mode) in active_md_tabs {
                        if md_mode == crate::widgets::markdown_preview::MarkdownViewMode::Code {
                            continue;
                        }
                        if self.is_buffer_markdown_preview_eligible(bid) {
                            self.ensure_markdown_preview_ready(bid, ppp);
                        }
                    }

                    let avail = ui.available_rect_before_wrap();
                    self.commit_unfocused_diff_inline_edits(&ctx);
                    self.request_diff_tab_staged_hunks_refresh();
                    let any_modal_open = any_modal_open || self.any_modal_open();
                    let mut sctx = SplitRenderCtx {
                        branch_path: Vec::new(),
                        pal,
                        actions: Vec::new(),
                    };
                    {
                        let has_splits = !matches!(
                            self.workspace.splits,
                            crate::widgets::tabs_and_splits::SplitNode::Leaf(_)
                        );
                        let can_reopen_closed_tab = self.workspace.vfs.has_closed_tabs();
                        let mut deps = SplitCanvasDeps {
                            cfg: &self.cfg,
                            keymap: &self.keymap,
                            vfs: &mut self.workspace.vfs,
                            image_cache: &mut self.workspace.image_cache,
                            active_group_id: self.workspace.active_group_id,
                            nav_history: &mut self.workspace.nav_history,
                            syntax: &self.syntax,
                            vcs: &self.vcs,
                            diff_merge: &mut self.diff_merge,
                            project_root: self.workspace.project_root.as_deref(),
                            has_splits,
                            can_reopen_closed_tab,
                            focus: self.panels.focus,
                            any_modal_open,
                            window_focused: self.runtime.currently_focused,
                            in_memory_mode: self.runtime.in_memory_mode,
                        };
                        render_split_node(
                            ui,
                            avail,
                            &mut self.workspace.splits,
                            &mut deps,
                            &mut sctx,
                            !has_conflict_banner,
                        );
                    }
                    let mut any_split_action = false;
                    for act in sctx.actions {
                        any_split_action |= self.apply_split_ui_action(act, dispatched);
                    }
                    if any_split_action {
                        ctx.request_repaint();
                    }
                }
                if gap > 0.0 {
                    ui.painter().rect_stroke(
                        card_rect,
                        rad,
                        Stroke::new(1.0_f32, pal.border_hairline),
                        egui::StrokeKind::Inside,
                    );
                }
            });
    }

    /// Commits active Unified inline edits on every diff tab that is not currently the focused
    /// editor tab, while preserving live drafts whenever a modal dialog is open.
    fn commit_unfocused_diff_inline_edits(&mut self, ctx: &egui::Context) {
        if self.any_modal_open() {
            return;
        }
        let focused_diff_id = if self.panels.focus == FocusTarget::Editor {
            self.active_diff_tab_id()
        } else {
            None
        };
        for (&did, diff) in &mut self.diff_merge.diff_tabs {
            if Some(did) != focused_diff_id && diff.editing_unified_line.is_some() {
                diff.commit_unified_inline_edit();
                ctx.request_repaint();
            }
        }
    }

    /// Triggers a one-shot background `staged_hunk_ids_for_diff` refresh for any working-tree
    /// Git diff tab whose buffer versions, refresh epoch, or `diff_opts` changed since its last
    /// delivered sync.
    fn request_diff_tab_staged_hunks_refresh(&mut self) {
        if self.diff_merge.diff_tabs.is_empty() {
            return;
        }
        let Some(git) = self.vcs.git.as_ref() else {
            return;
        };
        let refresh_gen = self.workers.git_refresh_gen();
        let repo_gen = self.workers.git_repo_gen();
        let mut jobs = Vec::new();
        for (&did, diff) in &self.diff_merge.diff_tabs {
            if !diff.is_working_tree_git_diff {
                continue;
            }
            let Some(path) = diff.target_right_path.as_deref() else {
                continue;
            };
            let key = diff.current_staged_hunk_key();
            if diff.staged_hunk_ids_key != Some(key)
                && !self.workers.is_diff_staged_pending(did, key)
            {
                jobs.push(super::workers::GitJob::DiffTabStagedHunks {
                    refresh_gen,
                    repo_gen,
                    did,
                    key,
                    git: git.clone(),
                    path: path.to_path_buf(),
                    working_text: diff.right_buf.text(),
                });
            }
        }
        for job in jobs {
            if let Some(res) = self.workers.submit_git(job) {
                self.apply_git_result(res);
            }
        }
    }
}
