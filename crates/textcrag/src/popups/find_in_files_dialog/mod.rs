//! Floating `Find in Files` (`Ctrl+Shift+F`) & `Replace in Files` (`Ctrl+Shift+R`) dialog
//! featuring Scopes, File Masks (`*.rs, !*test*`), Context Filters, async cancellable search,
//! match list in top half, and a read-only syntax-highlighted `EditorViewport` preview in the bottom half.

mod model;

use self::model::{FindInFilesModel, SEARCH_FETCH_LIMIT};
use crate::popups::code_popups::dialog_frame;
use crate::theme::{
    compact_button, dialog_button, keep_popups_above_modal, paint_list_row_bg, paint_modal_scrim,
    ThemePalette,
};
pub(crate) use crate::widgets::find_preview::FindInFilesScopeTab;
use crate::widgets::find_preview::{
    build_search_scope, collect_open_map, render_find_preview, FindPreviewContext, FindPreviewState,
};
use crate::widgets::icons::{icon_button, paint_file_icon, UiIcon};
use crate::widgets::menu_and_bars::menu_row;
use crag_core::{AppConfig, BufferId, KeymapRegistry, WorkspaceVfs};
use crag_search::{
    search_in_files_cancellable_report, search_in_files_report, FileSearchMatch,
    LexicalContextFilter, SearchInFilesError, SearchInFilesReport, SearchOptions,
    SearchRunControls, SearchScope,
};
use crag_syntax::{analyze_document, LanguageId};
use egui::{Color32, FontId, Key, Margin, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

type AsyncSearchPayload = (u64, Result<SearchInFilesReport, SearchInFilesError>);

/// Borrowed workspace and styling inputs required to render [`FindInFilesDialog`].
pub(crate) struct FindInFilesContext<'a> {
    pub(crate) project_root: Option<&'a Path>,
    pub(crate) vcs_changed: &'a HashSet<PathBuf>,
    pub(crate) open_buffer_ids: Option<&'a HashSet<BufferId>>,
    pub(crate) cfg: &'a AppConfig,
    pub(crate) keymap: &'a KeymapRegistry,
    pub(crate) pal: &'a ThemePalette,
    /// When `true`, queries execute on a cancellable background thread (`false` for deterministic sync tests).
    pub(crate) async_search: bool,
}

#[derive(Debug)]
pub(crate) struct FindInFilesDialog {
    pub(crate) open: bool,
    pub(crate) was_open: bool,
    pub(crate) last_window_rect: Option<Rect>,
    pub(crate) replace_mode: bool,
    pub(crate) scope_tab: FindInFilesScopeTab,
    pub(crate) dir_input: String,
    pub(crate) recursive: bool,
    pub(crate) file_mask: String,
    pub(crate) opts: SearchOptions,
    pub(crate) replacement: String,
    pub(crate) matches: Vec<FileSearchMatch>,
    pub(crate) skipped_oversized_files: Vec<String>,
    pub(crate) truncated: bool,
    pub(crate) selected: usize,
    pub(crate) regex_error: Option<String>,
    pub(crate) mask_error: Option<String>,
    pub(crate) focus_query: bool,
    pub(crate) is_searching: bool,
    pub(crate) preview: FindPreviewState,
    search_gen: u64,
    cancel_token: Option<Arc<AtomicBool>>,
    result_rx: Option<crossbeam_channel::Receiver<AsyncSearchPayload>>,
}

impl Default for FindInFilesDialog {
    fn default() -> Self {
        Self {
            open: false,
            was_open: false,
            last_window_rect: None,
            replace_mode: false,
            scope_tab: FindInFilesScopeTab::InProject,
            dir_input: String::new(),
            recursive: true,
            file_mask: String::new(),
            opts: SearchOptions::default(),
            replacement: String::new(),
            matches: Vec::new(),
            skipped_oversized_files: Vec::new(),
            truncated: false,
            selected: 0,
            regex_error: None,
            mask_error: None,
            focus_query: false,
            is_searching: false,
            preview: FindPreviewState::default(),
            search_gen: 0,
            cancel_token: None,
            result_rx: None,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct FindInFilesOutcome {
    pub(crate) open_in_editor: Option<(PathBuf, usize, usize)>,
    pub(crate) pin_to_find_window: bool,
    pub(crate) replace_all_requested: bool,
}

impl FindInFilesDialog {
    pub(crate) fn clear_preview(&mut self) {
        self.preview.clear_preview_buffer();
    }

    pub(crate) fn cancel_in_flight(&mut self) {
        if let Some(tok) = self.cancel_token.take() {
            tok.store(true, Ordering::Relaxed);
        }
        self.result_rx = None;
        self.is_searching = false;
    }

    pub(crate) fn trigger(
        &mut self,
        replace_mode: bool,
        initial_query: Option<String>,
        project_root: Option<&Path>,
    ) {
        self.open = true;
        self.replace_mode = replace_mode;
        if let Some(q) = initial_query {
            if FindInFilesModel::should_accept_initial_query(&q) {
                self.opts.query = q;
            }
        }
        if self.dir_input.is_empty() {
            if let Some(r) = project_root {
                self.dir_input = r.to_string_lossy().into_owned();
            }
        }
        self.focus_query = true;
        self.validate_file_mask();
    }

    /// Opens the dialog pre-scoped to `dir` (`Directory` scope tab, recursive enabled).
    pub(crate) fn trigger_in_directory(
        &mut self,
        dir: &Path,
        replace_mode: bool,
        initial_query: Option<String>,
    ) {
        self.open = true;
        self.replace_mode = replace_mode;
        self.scope_tab = FindInFilesScopeTab::Directory;
        self.dir_input = crag_core::format_copy_absolute_path(dir);
        self.recursive = true;
        if let Some(q) = initial_query {
            if FindInFilesModel::should_accept_initial_query(&q) {
                self.opts.query = q;
            }
        }
        self.focus_query = true;
        self.validate_file_mask();
    }

    pub(crate) fn validate_file_mask(&mut self) -> bool {
        match FindInFilesModel::validate_file_mask(&self.file_mask) {
            Ok(()) => {
                self.mask_error = None;
                true
            }
            Err(err) => {
                self.mask_error = Some(err);
                false
            }
        }
    }

    fn apply_search_result(&mut self, res: Result<SearchInFilesReport, SearchInFilesError>) {
        let update = FindInFilesModel::apply_search_result(res);
        self.matches = update.matches;
        self.skipped_oversized_files = update.skipped_oversized_files;
        self.truncated = update.truncated;
        self.regex_error = update.regex_error;
        self.mask_error = update.mask_error;
        if update.invalidate_preview {
            self.selected = 0;
            self.preview.invalidate();
        }
    }

    fn build_scope(
        &self,
        project_root: Option<&Path>,
        vcs_changed: &HashSet<PathBuf>,
    ) -> SearchScope {
        build_search_scope(
            self.scope_tab,
            project_root,
            &self.dir_input,
            self.recursive,
            vcs_changed,
        )
    }

    pub(crate) fn build_scope_for_replace(
        &self,
        project_root: Option<&Path>,
        vcs_changed: &HashSet<PathBuf>,
    ) -> SearchScope {
        self.build_scope(project_root, vcs_changed)
    }

    pub(crate) fn recompute(
        &mut self,
        project_root: Option<&Path>,
        vfs: &WorkspaceVfs,
        vcs_changed: &HashSet<PathBuf>,
    ) {
        self.recompute_with_open_ids(project_root, vfs, vcs_changed, None);
    }

    pub(crate) fn recompute_with_open_ids(
        &mut self,
        project_root: Option<&Path>,
        vfs: &WorkspaceVfs,
        vcs_changed: &HashSet<PathBuf>,
        open_buffer_ids: Option<&HashSet<BufferId>>,
    ) {
        self.cancel_in_flight();
        if !self.validate_file_mask() {
            self.matches.clear();
            self.skipped_oversized_files.clear();
            self.truncated = false;
            self.regex_error = None;
            return;
        }
        if self.opts.query.is_empty() {
            self.matches.clear();
            self.skipped_oversized_files.clear();
            self.truncated = false;
            self.regex_error = None;
            return;
        }
        let scope = self.build_scope(project_root, vcs_changed);
        let open_map = collect_open_map(vfs, open_buffer_ids);

        let res = search_in_files_report(
            &scope,
            project_root,
            &self.file_mask,
            &self.opts,
            &open_map,
            SEARCH_FETCH_LIMIT,
            Some(analyze_document),
        );
        self.apply_search_result(res);
    }

    fn spawn_async_search(
        &mut self,
        ctx: &egui::Context,
        project_root: Option<&Path>,
        vfs: &WorkspaceVfs,
        vcs_changed: &HashSet<PathBuf>,
        open_buffer_ids: Option<&HashSet<BufferId>>,
    ) {
        self.cancel_in_flight();
        if !self.validate_file_mask() {
            self.matches.clear();
            self.skipped_oversized_files.clear();
            self.truncated = false;
            self.regex_error = None;
            return;
        }
        if self.opts.query.is_empty() {
            self.matches.clear();
            self.skipped_oversized_files.clear();
            self.truncated = false;
            self.regex_error = None;
            return;
        }
        self.search_gen = self.search_gen.wrapping_add(1);
        let gen = self.search_gen;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let (tx, rx) = crossbeam_channel::bounded::<AsyncSearchPayload>(1);

        let scope = self.build_scope(project_root, vcs_changed);
        let root_owned = project_root.map(Path::to_path_buf);
        let file_mask = self.file_mask.clone();
        let opts = self.opts.clone();
        let open_map = collect_open_map(vfs, open_buffer_ids);
        let repaint_ctx = ctx.clone();

        self.cancel_token = Some(cancel);
        self.result_rx = Some(rx);
        self.is_searching = true;

        std::thread::spawn(move || {
            let res = search_in_files_cancellable_report(
                &scope,
                root_owned.as_deref(),
                &file_mask,
                &opts,
                &open_map,
                &SearchRunControls {
                    max_matches: SEARCH_FETCH_LIMIT,
                    cancel: &cancel_bg,
                    analyze_doc: Some(analyze_document),
                },
            );
            if !cancel_bg.load(Ordering::Relaxed) {
                let _ = tx.send((gen, res));
                repaint_ctx.request_repaint();
            }
        });
    }

    fn poll_async_results(&mut self) {
        let Some(ref rx) = self.result_rx else {
            return;
        };
        match rx.try_recv() {
            Ok((gen, res)) => {
                if gen == self.search_gen {
                    self.apply_search_result(res);
                    self.is_searching = false;
                    self.result_rx = None;
                    self.cancel_token = None;
                }
            }
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                self.is_searching = false;
                self.result_rx = None;
                self.cancel_token = None;
            }
            Err(crossbeam_channel::TryRecvError::Empty) => {}
        }
    }

    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        vfs: &mut WorkspaceVfs,
        view: &FindInFilesContext<'_>,
    ) -> FindInFilesOutcome {
        let project_root = view.project_root;
        let vcs_changed = view.vcs_changed;
        let cfg = view.cfg;
        let keymap = view.keymap;
        let pal = view.pal;

        let mut out = FindInFilesOutcome::default();
        if !self.open {
            self.was_open = false;
            self.cancel_in_flight();
            return out;
        }
        self.poll_async_results();
        let just_opened = !self.was_open;
        self.was_open = true;

        let mut close = false;
        let mut dirty_query = false;
        let mut nav_scroll = false;
        let mut plain_enter_pressed = false;
        let mut input_had_enter = false;
        let mut action_button_clicked = false;

        self.selected = FindInFilesModel::clamp_selection(self.selected, self.matches.len());

        if !egui::Popup::is_any_open(ctx) {
            ctx.input(|i| {
                if i.key_pressed(Key::Escape) {
                    close = true;
                } else if (i.modifiers.command || i.modifiers.ctrl || i.modifiers.mac_cmd)
                    && i.key_pressed(Key::Enter)
                    && !self.matches.is_empty()
                {
                    out.pin_to_find_window = true;
                    close = true;
                } else if i.key_pressed(Key::Enter) && !self.matches.is_empty() {
                    plain_enter_pressed = true;
                } else if !self.matches.is_empty() && i.key_pressed(Key::ArrowDown) {
                    self.selected =
                        FindInFilesModel::step_selection_down(self.selected, self.matches.len());
                    self.preview.invalidate();
                    nav_scroll = true;
                } else if !self.matches.is_empty() && i.key_pressed(Key::ArrowUp) {
                    self.selected =
                        FindInFilesModel::step_selection_up(self.selected, self.matches.len());
                    self.preview.invalidate();
                    nav_scroll = true;
                }
            });
        }

        let title = if self.replace_mode {
            "Replace in Files"
        } else {
            "Find in Files"
        };

        paint_modal_scrim(ctx, "find_in_files", pal);
        let safe_screen = ctx.content_rect().shrink(16.0);
        let max_inner_w = (safe_screen.width() - 40.0).max(360.0);
        let max_inner_h = (safe_screen.height() - 104.0).max(240.0);
        let min_inner_w = (540.0 * pal.m.scale.min(1.1)).min(max_inner_w);
        let min_inner_h = (360.0 * pal.m.scale.min(1.1)).min(max_inner_h);
        let def_inner_w = (840.0 * pal.m.scale.min(1.2))
            .round()
            .clamp(min_inner_w, max_inner_w);
        let def_inner_h = (560.0 * pal.m.scale.min(1.2))
            .round()
            .clamp(min_inner_h, max_inner_h);

        let dpi_epoch = ctx.data(|d| {
            d.get_temp::<u32>(egui::Id::unique("crag_dpi_epoch"))
                .unwrap_or(0)
        });
        let mut win = egui::Window::new(title)
            .id(egui::Id::unique(("find_in_files_v2", dpi_epoch)))
            .order(egui::Order::Foreground)
            .frame(dialog_frame(ctx, pal))
            .fade_in(false)
            .collapsible(false)
            .resizable(true)
            .scroll([false, false])
            .constrain_to(safe_screen)
            .min_size(Vec2::new(min_inner_w, min_inner_h))
            .max_size(Vec2::new(max_inner_w, max_inner_h))
            .default_size(Vec2::new(def_inner_w, def_inner_h));
        if just_opened {
            let init_outer = Vec2::new(def_inner_w + 34.0, def_inner_h + 76.0);
            win = win.current_pos((safe_screen.center() - init_outer * 0.5).max(safe_screen.min));
        }

        let win_resp = win.show(ctx, |ui| {
            let body_w = ui.available_width().clamp(min_inner_w, max_inner_w);
            let body_h = ui.available_height().clamp(min_inner_h, max_inner_h);
            let (_, full_rect) = ui.allocate_space(Vec2::new(body_w, body_h));

            let mut content_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(full_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            content_ui.set_clip_rect(full_rect.expand(2.0).intersect(ui.clip_rect()));
            let ui = &mut content_ui;

            // Header: Scopes + File Mask
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let scopes = [
                    (FindInFilesScopeTab::InProject, "In Project"),
                    (FindInFilesScopeTab::Directory, "Directory"),
                    (FindInFilesScopeTab::OpenFiles, "Open Files"),
                    (FindInFilesScopeTab::VcsChanged, "Git Changed"),
                ];
                for (tab, lbl) in scopes {
                    if compact_button(ui, lbl, self.scope_tab == tab, pal).clicked() {
                        action_button_clicked = true;
                        if self.scope_tab != tab {
                            self.scope_tab = tab;
                            dirty_query = true;
                        }
                    }
                }
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label("File mask:");
                let mask_w = (ui.available_width() - 38.0).clamp(90.0, 200.0 * pal.m.scale);
                let mask_resp = ui.add(
                    egui::TextEdit::singleline(&mut self.file_mask)
                        .margin(Margin::symmetric(8, 5))
                        .desired_width(mask_w)
                        .hint_text("*.rs, !*test*"),
                );
                if mask_resp.has_focus() || mask_resp.lost_focus() {
                    input_had_enter = true;
                }
                if mask_resp.changed() {
                    dirty_query = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(
                        ui,
                        UiIcon::Close,
                        pal.text_muted,
                        None,
                        "Close (Esc)",
                        pal,
                    ) {
                        action_button_clicked = true;
                        close = true;
                    }
                });
            });
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);

            let label_col_w = (78.0 * pal.m.scale).round();
            let input_w = (body_w * 0.42).clamp(180.0, 360.0 * pal.m.scale);

            if self.scope_tab == FindInFilesScopeTab::Directory {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(label_col_w, pal.m.row_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label("Directory:");
                        },
                    );
                    let dir_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.dir_input)
                            .margin(Margin::symmetric(6, 4))
                            .desired_width(
                                (body_w - label_col_w - 150.0 * pal.m.scale).max(160.0),
                            ),
                    );
                    if dir_resp.has_focus() || dir_resp.lost_focus() {
                        input_had_enter = true;
                    }
                    if dir_resp.changed() {
                        dirty_query = true;
                    }
                    let rec_resp = ui.checkbox(&mut self.recursive, "Recursively");
                    if rec_resp.clicked() || rec_resp.changed() {
                        action_button_clicked = true;
                    }
                    if rec_resp.changed() {
                        dirty_query = true;
                    }
                });
                ui.add_space(4.0);
            }

            // Search query + options (vertically aligned with Directory & Replace rows)
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(label_col_w, pal.m.row_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.label("Find:");
                    },
                );
                let qr = ui.add(
                    egui::TextEdit::singleline(&mut self.opts.query)
                        .margin(Margin::symmetric(8, 5))
                        .desired_width(input_w)
                        .hint_text("Search across files..."),
                );
                if self.focus_query {
                    qr.request_focus();
                    self.focus_query = false;
                    dirty_query = true;
                    input_had_enter = true;
                }
                if qr.has_focus() || qr.lost_focus() {
                    input_had_enter = true;
                }
                if qr.changed() {
                    dirty_query = true;
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if compact_button(ui, "Cc", self.opts.case_sensitive, pal)
                        .on_hover_text("Match Case")
                        .clicked()
                    {
                        action_button_clicked = true;
                        self.opts.case_sensitive = !self.opts.case_sensitive;
                        dirty_query = true;
                    }
                    if compact_button(ui, "W", self.opts.whole_word, pal)
                        .on_hover_text("Whole Words")
                        .clicked()
                    {
                        action_button_clicked = true;
                        self.opts.whole_word = !self.opts.whole_word;
                        dirty_query = true;
                    }
                    if compact_button(ui, ".*", self.opts.use_regex, pal)
                        .on_hover_text("Regular Expression")
                        .clicked()
                    {
                        action_button_clicked = true;
                        self.opts.use_regex = !self.opts.use_regex;
                        dirty_query = true;
                    }
                    if compact_button(ui, "AB", self.opts.preserve_case, pal)
                        .on_hover_text("Preserve Case")
                        .clicked()
                    {
                        action_button_clicked = true;
                        self.opts.preserve_case = !self.opts.preserve_case;
                    }
                });
                egui::ComboBox::from_id_salt("fif_ctx")
                    .selected_text(self.opts.context_filter.label())
                    .width(155.0 * pal.m.scale)
                    .show_ui(ui, |ui| {
                        for cf in LexicalContextFilter::all() {
                            if menu_row(
                                ui,
                                Some(self.opts.context_filter == *cf),
                                cf.label(),
                                "",
                                pal,
                            ) {
                                self.opts.context_filter = *cf;
                                dirty_query = true;
                            }
                        }
                    });
            });

            if self.replace_mode {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(label_col_w, pal.m.row_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label("Replace:");
                        },
                    );
                    let rep_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.replacement)
                            .margin(Margin::symmetric(6, 4))
                            .desired_width(input_w)
                            .hint_text("Replacement text..."),
                    );
                    if rep_resp.has_focus() || rep_resp.lost_focus() {
                        input_had_enter = true;
                    }
                    ui.add_enabled_ui(
                        FindInFilesModel::can_replace_all(
                            self.is_searching,
                            self.matches.len(),
                            self.mask_error.as_deref(),
                            self.regex_error.as_deref(),
                        ),
                        |ui| {
                            if dialog_button(ui, "Replace All", true, pal).clicked() {
                                action_button_clicked = true;
                                out.replace_all_requested = true;
                                close = true;
                            }
                        },
                    );
                });
            }

            if dirty_query {
                if view.async_search {
                    self.spawn_async_search(
                        ctx,
                        project_root,
                        vfs,
                        vcs_changed,
                        view.open_buffer_ids,
                    );
                } else {
                    self.recompute_with_open_ids(
                        project_root,
                        vfs,
                        vcs_changed,
                        view.open_buffer_ids,
                    );
                }
            }

            // Status bar row
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if let Some(ref err) = self.mask_error {
                    ui.label(
                        egui::RichText::new(err)
                            .size(pal.m.font_sm)
                            .color(pal.error_color),
                    );
                } else if let Some(ref err) = self.regex_error {
                    ui.label(
                        egui::RichText::new(format!("Regex error: {err}"))
                            .size(pal.m.font_sm)
                            .color(pal.error_color),
                    );
                } else if self.is_searching {
                    ui.label(
                        egui::RichText::new("Searching...")
                            .size(pal.m.font_sm)
                            .color(pal.text_accent),
                    );
                } else {
                    let count_text =
                        FindInFilesModel::match_count_label(self.truncated, self.matches.len());
                    ui.label(
                        egui::RichText::new(count_text)
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                    );
                    if let Some((warn_lbl, warn_tip)) =
                        FindInFilesModel::skipped_oversized_summary(&self.skipped_oversized_files)
                    {
                        ui.label(
                            egui::RichText::new(format!("· {warn_lbl}"))
                                .size(pal.m.font_sm)
                                .color(pal.warn_color),
                        )
                        .on_hover_text(warn_tip);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if dialog_button(ui, "Close", false, pal).clicked() {
                        action_button_clicked = true;
                        close = true;
                    }
                    let pin_shortcut = if cfg!(target_os = "macos") {
                        "Cmd+Enter"
                    } else {
                        "Ctrl+Enter"
                    };
                    ui.add_enabled_ui(!self.matches.is_empty(), |ui| {
                        if dialog_button(ui, "Open in Find Window", false, pal)
                            .on_hover_text(format!("Pin results to Find panel ({pin_shortcut})"))
                            .clicked()
                        {
                            action_button_clicked = true;
                            out.pin_to_find_window = true;
                            close = true;
                        }
                    });
                });
            });
            ui.add_space(8.0);

            let remaining_h = ui.available_height().max(120.0);
            let list_h = (remaining_h * 0.42).clamp(80.0, 220.0 * pal.m.scale);

            // Top Half: Match List (bordered `editor_bg` with `paint_file_icon` + `show_rows` virtualization)
            egui::Frame::NONE
                .fill(pal.editor_bg)
                .stroke(Stroke::new(1.0_f32, pal.border_dark))
                .show(ui, |ui| {
                    let row_h = (pal.m.row_h + 2.0).round();
                    let scroll_salt = "fif_matches";
                    let mut scroll_area = egui::ScrollArea::vertical()
                        .id_salt(scroll_salt)
                        .max_height(list_h)
                        .min_scrolled_height(list_h)
                        .auto_shrink([false, false]);
                    if nav_scroll && !self.matches.is_empty() {
                        let scroll_id = ui.make_persistent_id(scroll_salt);
                        let cur_offset = egui::scroll_area::State::load(ui.ctx(), scroll_id)
                            .map_or(0.0, |s| s.clamped_offset().y);
                        let target_offset = FindInFilesModel::scroll_offset_for_row(
                            self.selected,
                            row_h,
                            cur_offset,
                            list_h,
                            self.matches.len(),
                        );
                        scroll_area = scroll_area.vertical_scroll_offset(target_offset);
                    }
                    if self.matches.is_empty() {
                        scroll_area.show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(ui.available_width(), list_h),
                                egui::Layout::centered_and_justified(egui::Direction::TopDown),
                                |ui| {
                                    if let Some((warn_lbl, warn_tip)) =
                                        FindInFilesModel::skipped_oversized_summary(
                                            &self.skipped_oversized_files,
                                        )
                                    {
                                        ui.vertical_centered(|ui| {
                                            ui.label(
                                                egui::RichText::new(
                                                    "No matches in searched files",
                                                )
                                                .size(pal.m.font_md)
                                                .color(pal.text_muted),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{warn_lbl} (open a file to search its contents)"
                                                ))
                                                .size(pal.m.font_sm)
                                                .color(pal.warn_color),
                                            )
                                            .on_hover_text(warn_tip);
                                        });
                                    } else {
                                        ui.label(
                                            egui::RichText::new("No matches")
                                                .size(pal.m.font_md)
                                                .color(pal.text_muted),
                                        );
                                    }
                                },
                            );
                        });
                    } else {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        scroll_area.show_rows(ui, row_h, self.matches.len(), |ui, row_range| {
                            for idx in row_range {
                                let m = &self.matches[idx];
                                let is_sel = idx == self.selected;
                                let (rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width().max(260.0), row_h),
                                    Sense::click(),
                                );
                                paint_list_row_bg(
                                    ui.painter(),
                                    rect,
                                    Vec2::new(6.0, 0.5),
                                    is_sel,
                                    true,
                                    resp.hovered(),
                                    pal,
                                );

                                let lang = LanguageId::detect(Some(m.path.as_path()), "");
                                paint_file_icon(
                                    ui.painter(),
                                    Pos2::new(rect.min.x + 16.0, rect.center().y),
                                    (pal.m.icon_sz - 2.0).max(13.0),
                                    lang,
                                    pal,
                                );

                                let loc = format!("{}:{}", m.rel_path, m.line + 1);
                                let loc_col = pal.row_muted_fg(is_sel, true);
                                let loc_g = ui.painter().layout_no_wrap(
                                    loc,
                                    FontId::proportional(pal.m.font_sm),
                                    loc_col,
                                );
                                let loc_w = loc_g.size().x.min(rect.width() * 0.45);
                                let left_x = rect.min.x + 32.0;
                                let left_max_x = (rect.max.x - loc_w - 24.0).max(left_x + 30.0);
                                let left_clip = Rect::from_min_max(
                                    Pos2::new(left_x, rect.min.y),
                                    Pos2::new(left_max_x, rect.max.y),
                                )
                                .intersect(ui.clip_rect());
                                ui.painter().with_clip_rect(left_clip).text(
                                    Pos2::new(left_x, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    &m.line_preview,
                                    FontId::monospace(pal.m.font_sm),
                                    pal.row_fg(is_sel, true, pal.text_primary),
                                );

                                let right_clip = Rect::from_min_max(
                                    Pos2::new(left_max_x + 6.0, rect.min.y),
                                    Pos2::new(rect.max.x - 12.0, rect.max.y),
                                )
                                .intersect(ui.clip_rect());
                                ui.painter().with_clip_rect(right_clip).galley(
                                    Pos2::new(
                                        rect.max.x - 14.0 - loc_g.size().x,
                                        rect.center().y - loc_g.size().y * 0.5,
                                    ),
                                    loc_g,
                                    Color32::TRANSPARENT,
                                );

                                if resp.clicked() {
                                    self.selected = idx;
                                    self.preview.invalidate();
                                }
                                if resp.double_clicked() {
                                    out.open_in_editor =
                                        Some((m.path.clone(), m.line, m.col_start));
                                    close = true;
                                }
                            }
                        });
                    }
                });

            ui.add_space(6.0);

            // Bottom Half: Read-Only `EditorViewport` preview of selected match (bordered)
            if let Some(sel_m) = self.matches.get(self.selected).cloned() {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "Preview — {}:{}",
                            sel_m.rel_path,
                            sel_m.line + 1
                        ))
                        .strong()
                        .color(pal.text_accent)
                        .size(pal.m.font_sm),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if compact_button(ui, "Open in Main Editor", false, pal).clicked() {
                            out.open_in_editor =
                                Some((sel_m.path.clone(), sel_m.line, sel_m.col_start));
                            close = true;
                        }
                    });
                });
                ui.add_space(4.0);
                egui::Frame::NONE
                    .fill(pal.editor_bg)
                    .stroke(Stroke::new(1.0_f32, pal.border_dark))
                    .show(ui, |ui| {
                        let pctx = FindPreviewContext { cfg, keymap, pal };
                        let _ = render_find_preview(
                            ui,
                            "fif_live_preview",
                            &sel_m,
                            &mut self.preview,
                            vfs,
                            &pctx,
                        );
                    });
            } else {
                egui::Frame::NONE
                    .fill(pal.editor_bg)
                    .stroke(Stroke::new(1.0_f32, pal.border_dark))
                    .show(ui, |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                egui::RichText::new(
                                    "Type a search query above to preview matches and press Enter to jump",
                                )
                                .size(pal.m.font_md)
                                .color(pal.text_muted),
                            );
                        });
                    });
            }
        });

        if plain_enter_pressed
            && !close
            && !action_button_clicked
            && out.open_in_editor.is_none()
            && !self.matches.is_empty()
            && (input_had_enter || !ctx.egui_wants_keyboard_input())
        {
            if let Some(m) = self.matches.get(self.selected) {
                out.open_in_editor = Some((m.path.clone(), m.line, m.col_start));
                close = true;
            }
        }

        if let Some(ref wr) = win_resp {
            keep_popups_above_modal(ctx, wr.response.layer_id, None);
        }
        self.last_window_rect = win_resp.map(|r| r.response.rect);

        if close {
            self.open = false;
            self.was_open = false;
            self.cancel_in_flight();
            crate::theme::clear_egui_focus(ctx);
            ctx.request_repaint();
        }
        out
    }
}

#[cfg(test)]
mod tests;
