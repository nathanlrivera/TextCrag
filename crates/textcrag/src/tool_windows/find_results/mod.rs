//! `Find` Panel (`Alt+4`) housing pinned `Find in Files` results
//! with `Delete` to exclude individual matches, **Re-run** search, conditional *Replace* bar,
//! virtualized grouped match list (`ScrollArea::show_rows`), and a split-pane read-only `EditorViewport` preview.

mod model;
#[cfg(test)]
mod tests;

use self::model::{
    active_match_count, clamp_selection_and_exclusions, step_selection, toggle_excluded,
    FindDisplayRow, FindRowIndex,
};
use crate::platform_shell::{reveal_in_os_label, CopyPathKind};
use crate::theme::{compact_button, paint_list_row_bg, ThemePalette};
use crate::widgets::find_preview::{
    render_find_preview, FindInFilesScopeTab, FindPreviewContext, FindPreviewState,
};
use crate::widgets::icons::{icon_button, paint_file_icon, paint_icon, UiIcon};
use crate::widgets::menu_and_bars::{menu_row, menu_separator};
use crag_core::{ActionId, AppConfig, KeymapRegistry, WorkspaceVfs};
use crag_search::{FileSearchMatch, SearchOptions};
use crag_syntax::LanguageId;
use egui::{Color32, FontId, Key, Pos2, Rect, Sense, Stroke, TextFormat, Ui};
use std::collections::HashSet;
use std::path::PathBuf;

/// Persistent UI state for the `Find` panel.
#[derive(Debug)]
pub(crate) struct FindResultsState {
    pub(crate) query_summary: String,
    pub(crate) scope_tab: FindInFilesScopeTab,
    pub(crate) dir_input: String,
    pub(crate) recursive: bool,
    pub(crate) file_mask: String,
    pub(crate) opts: SearchOptions,
    pub(crate) replacement: String,
    pub(crate) replace_mode: bool,
    pub(crate) matches: Vec<FileSearchMatch>,
    pub(crate) skipped_oversized_files: Vec<String>,
    pub(crate) excluded: HashSet<usize>,
    pub(crate) selected_idx: usize,
    pub(crate) preview: FindPreviewState,
    row_index: FindRowIndex,
    nav_scroll_needed: bool,
}

impl Default for FindResultsState {
    fn default() -> Self {
        Self {
            query_summary: String::new(),
            scope_tab: FindInFilesScopeTab::InProject,
            dir_input: String::new(),
            recursive: true,
            file_mask: String::new(),
            opts: SearchOptions::default(),
            replacement: String::new(),
            replace_mode: false,
            matches: Vec::new(),
            skipped_oversized_files: Vec::new(),
            excluded: HashSet::new(),
            selected_idx: 0,
            preview: FindPreviewState::default(),
            row_index: FindRowIndex::default(),
            nav_scroll_needed: false,
        }
    }
}

/// Actions emitted by a single frame of [`FindResultsState::show`].
#[derive(Debug, Default)]
pub(crate) struct FindResultsAction {
    pub(crate) open_match: Option<(PathBuf, usize, usize)>,
    pub(crate) open_match_to_side: Option<(PathBuf, usize, usize)>,
    pub(crate) copy_text: Option<(String, String)>,
    pub(crate) copy_path: Option<(PathBuf, CopyPathKind)>,
    pub(crate) reveal_in_project: Option<PathBuf>,
    pub(crate) reveal_in_os: Option<PathBuf>,
    pub(crate) replace_all_non_excluded: bool,
    pub(crate) rerun_search: bool,
    pub(crate) focus_editor: bool,
}

/// Read-only inputs required to render one frame of the `Find` panel.
pub(crate) struct FindResultsContext<'a> {
    pub(crate) focused: bool,
    pub(crate) modal_open: bool,
    pub(crate) cfg: &'a AppConfig,
    pub(crate) keymap: &'a KeymapRegistry,
    pub(crate) pal: &'a ThemePalette,
}

/// Visual parameters for painting a single match row inside the virtualized list.
struct MatchRowPaintSpec<'a> {
    rect: Rect,
    hovered: bool,
    matched: &'a FileSearchMatch,
    is_sel: bool,
    is_excl: bool,
    focused: bool,
    pal: &'a ThemePalette,
}

impl FindResultsState {
    /// Clears cached preview buffer state so unreferenced preview buffers can be evicted.
    pub(crate) fn clear_preview(&mut self) {
        self.preview.clear_preview_buffer();
    }

    /// Renders the `Find` panel and returns any triggered actions.
    #[cfg(test)]
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        focused: bool,
        vfs: &mut WorkspaceVfs,
        cfg: &AppConfig,
        keymap: &KeymapRegistry,
        pal: &ThemePalette,
    ) -> FindResultsAction {
        self.show_with_ctx(
            ui,
            vfs,
            &FindResultsContext {
                focused,
                modal_open: false,
                cfg,
                keymap,
                pal,
            },
        )
    }

    /// Renders the `Find` panel, disabling and surrendering Replace `TextEdit` focus while `ctx.modal_open`.
    pub(crate) fn show_with_ctx(
        &mut self,
        ui: &mut Ui,
        vfs: &mut WorkspaceVfs,
        ctx: &FindResultsContext<'_>,
    ) -> FindResultsAction {
        let mut act = FindResultsAction::default();
        let FindResultsContext {
            focused,
            modal_open,
            cfg,
            keymap,
            pal,
        } = *ctx;
        clamp_selection_and_exclusions(
            self.matches.len(),
            &mut self.selected_idx,
            &mut self.excluded,
        );

        if focused
            && !modal_open
            && !crate::theme::background_blocked_by_modal(ui)
            && !ui.ctx().egui_wants_keyboard_input()
            && !crate::theme::any_overlay_menu_or_popup_open(ui.ctx())
        {
            self.handle_keyboard(ui, &mut act);
        }

        self.render_toolbar(ui, modal_open, pal, &mut act);

        if self.matches.is_empty() {
            self.row_index.sync_matches(&self.matches);
            self.clear_preview();
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    if self.skipped_oversized_files.is_empty() {
                        let fif_sc = keymap.shortcut_label(ActionId::FindInFiles);
                        let pin_sc = if cfg!(target_os = "macos") {
                            "Cmd+Enter"
                        } else {
                            "Ctrl+Enter"
                        };
                        let empty_msg = if fif_sc.is_empty() {
                            format!(
                                "No pinned search results.\nUse Find in Files → Open in Find Window ({pin_sc})."
                            )
                        } else {
                            format!(
                                "No pinned search results.\nUse {fif_sc} → Open in Find Window ({pin_sc})."
                            )
                        };
                        ui.label(
                            egui::RichText::new(empty_msg)
                                .size(pal.m.font_md)
                                .color(pal.text_muted),
                        );
                    } else {
                        let limit_mib = crag_search::MAX_SEARCHABLE_FILE_BYTES / (1024 * 1024);
                        ui.label(
                            egui::RichText::new(format!(
                                "No matches in searched files ({} closed file(s) > {limit_mib} MiB skipped — open a file to search its contents).",
                                self.skipped_oversized_files.len()
                            ))
                            .size(pal.m.font_md)
                            .color(pal.warn_color),
                        );
                    }
                });
            return act;
        }

        let total_w = ui.available_width().max(220.0);
        if total_w >= 540.0 {
            let left_w = (total_w * 0.5).floor();
            let right_w = (total_w - left_w - 1.0).max(160.0);
            let split_h = ui.available_height().max(80.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.allocate_ui_with_layout(
                    egui::vec2(left_w, split_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        self.render_match_list(ui, focused, pal, &mut act);
                    },
                );
                let (sep_r, _) = ui.allocate_exact_size(egui::vec2(1.0, split_h), Sense::hover());
                ui.painter().line_segment(
                    [
                        Pos2::new(sep_r.min.x + 0.5, sep_r.min.y),
                        Pos2::new(sep_r.min.x + 0.5, sep_r.max.y),
                    ],
                    Stroke::new(1.0_f32, pal.border_dark),
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(right_w, split_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        self.render_preview_pane(ui, vfs, cfg, keymap, pal);
                    },
                );
            });
        } else {
            self.render_match_list(ui, focused, pal, &mut act);
        }
        self.nav_scroll_needed = false;

        act
    }

    fn handle_keyboard(&mut self, ui: &Ui, act: &mut FindResultsAction) {
        ui.input(|i| {
            if i.key_pressed(Key::Escape) {
                act.focus_editor = true;
            } else if i.key_pressed(Key::Delete) {
                toggle_excluded(self.matches.len(), self.selected_idx, &mut self.excluded);
            } else if i.key_pressed(Key::ArrowDown) {
                if step_selection(self.matches.len(), &mut self.selected_idx, true) {
                    self.nav_scroll_needed = true;
                }
            } else if i.key_pressed(Key::ArrowUp) {
                if step_selection(self.matches.len(), &mut self.selected_idx, false) {
                    self.nav_scroll_needed = true;
                }
            } else if i.key_pressed(Key::Enter) {
                if let Some(m) = self.matches.get(self.selected_idx) {
                    act.open_match = Some((m.path.clone(), m.line, m.col_start));
                    act.focus_editor = true;
                }
            }
        });
    }

    fn render_toolbar(
        &mut self,
        ui: &mut Ui,
        modal_open: bool,
        pal: &ThemePalette,
        act: &mut FindResultsAction,
    ) {
        let tb_resp = egui::Frame::NONE
            .fill(Color32::TRANSPARENT)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (ic_r, _) = ui.allocate_exact_size(
                        egui::vec2(pal.m.icon_sz, (pal.m.icon_sz + 8.0).round()),
                        Sense::hover(),
                    );
                    paint_icon(
                        ui.painter(),
                        ic_r.center(),
                        pal.m.icon_sz,
                        UiIcon::Search,
                        pal.text_accent,
                    );
                    let active_count = active_match_count(self.matches.len(), self.excluded.len());
                    ui.label(
                        egui::RichText::new(format!(
                            "{}  ({active_count} active / {} total)",
                            self.query_summary,
                            self.matches.len()
                        ))
                        .strong()
                        .size(pal.m.font_sm),
                    );
                    if icon_button(
                        ui,
                        UiIcon::Refresh,
                        pal.text_primary,
                        Some("Re-run"),
                        "Re-run search",
                        pal,
                    ) && !modal_open
                    {
                        act.rerun_search = true;
                    }
                    if compact_button(ui, "Replace", self.replace_mode, pal)
                        .on_hover_text("Toggle Replace controls")
                        .clicked()
                        && !modal_open
                    {
                        self.replace_mode = !self.replace_mode;
                    }
                    if self.replace_mode {
                        ui.separator();
                        ui.label(
                            egui::RichText::new("Replace with:")
                                .size(pal.m.font_sm)
                                .color(pal.text_muted),
                        );
                        let rep_id = ui.scope_id().with("find_results_replace_edit");
                        if modal_open {
                            ui.ctx().memory_mut(|m| {
                                if m.has_focus(rep_id) {
                                    m.surrender_focus(rep_id);
                                }
                            });
                        }
                        ui.add(
                            egui::TextEdit::singleline(&mut self.replacement)
                                .id(rep_id)
                                .interactive(!modal_open)
                                .font(FontId::proportional(pal.m.font_sm))
                                .margin(egui::Margin::symmetric(8, 5))
                                .desired_width((168.0 * pal.m.scale).round()),
                        );
                        let mask_valid =
                            crag_search::FileMaskFilter::parse(&self.file_mask).is_ok();
                        ui.add_enabled_ui(mask_valid, |ui| {
                            if compact_button(ui, "Replace All", false, pal)
                                .on_hover_text("Replaces all non-excluded matches")
                                .clicked()
                                && !modal_open
                            {
                                act.replace_all_non_excluded = true;
                            }
                        });
                    }
                    if !self.excluded.is_empty()
                        && compact_button(ui, "Restore Excluded", false, pal).clicked()
                        && !modal_open
                    {
                        self.excluded.clear();
                    }
                    if !self.skipped_oversized_files.is_empty() {
                        let limit_mib = crag_search::MAX_SEARCHABLE_FILE_BYTES / (1024 * 1024);
                        let tip = self
                            .skipped_oversized_files
                            .iter()
                            .take(10)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.label(
                            egui::RichText::new(format!(
                                "({} > {limit_mib} MiB skipped)",
                                self.skipped_oversized_files.len()
                            ))
                            .size(pal.m.font_sm)
                            .color(pal.warn_color),
                        )
                        .on_hover_text(format!(
                            "Skipped closed file(s) larger than {limit_mib} MiB: {tip}"
                        ));
                    }
                });
            });
        let tbr = tb_resp.response.rect;
        ui.painter().line_segment(
            [
                Pos2::new(tbr.min.x, tbr.max.y - 0.5),
                Pos2::new(tbr.max.x, tbr.max.y - 0.5),
            ],
            Stroke::new(1.0_f32, pal.border_dark),
        );
    }

    fn render_preview_pane(
        &mut self,
        ui: &mut Ui,
        vfs: &mut WorkspaceVfs,
        cfg: &AppConfig,
        keymap: &KeymapRegistry,
        pal: &ThemePalette,
    ) {
        let Some(sel_m) = self.matches.get(self.selected_idx) else {
            return;
        };
        let pctx = FindPreviewContext { cfg, keymap, pal };
        if render_find_preview(
            ui,
            "find_results_preview",
            sel_m,
            &mut self.preview,
            vfs,
            &pctx,
        ) {
            return;
        }

        egui::Frame::NONE
            .fill(pal.editor_bg)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(format!("Preview unavailable: {}", sel_m.rel_path))
                        .size(pal.m.font_sm)
                        .color(pal.text_muted),
                );
            });
    }

    fn render_match_list(
        &mut self,
        ui: &mut Ui,
        focused: bool,
        pal: &ThemePalette,
        act: &mut FindResultsAction,
    ) {
        self.row_index.sync_matches(&self.matches);
        let total_rows = self.row_index.len();
        let row_h = pal.m.row_h;
        let nav_scroll_needed = self.nav_scroll_needed;
        let target_display_row = self.row_index.display_row_for_match(self.selected_idx);

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical()
                .id_salt("find_results_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_h, total_rows, |ui, row_range| {
                    let row_w = ui.available_width().max(180.0);

                    if nav_scroll_needed {
                        if let Some(target_row) = target_display_row {
                            if !row_range.contains(&target_row) {
                                let origin_y = ui.cursor().min.y - (row_range.start as f32) * row_h;
                                let target_rect = Rect::from_min_size(
                                    Pos2::new(
                                        ui.cursor().min.x,
                                        origin_y + (target_row as f32) * row_h,
                                    ),
                                    egui::vec2(row_w, row_h),
                                );
                                ui.scroll_to_rect(target_rect, None);
                            }
                        }
                    }

                    let visible = self.row_index.visible_slice(row_range.clone());
                    let mut toggle_file_excl: Option<(PathBuf, bool)> = None;
                    let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());
                    for (offset, &display_row) in visible.iter().enumerate() {
                        let row_idx = row_range.start + offset;
                        match display_row {
                            FindDisplayRow::FileHeader { match_idx } => {
                                let m = &self.matches[match_idx];
                                let hdr_resp =
                                    Self::paint_file_header_row(ui, m, row_w, row_h, pal);
                                if !modal_open && hdr_resp.double_clicked() {
                                    self.selected_idx = match_idx;
                                    self.preview.invalidate();
                                    act.open_match = Some((m.path.clone(), m.line, m.col_start));
                                    act.focus_editor = true;
                                } else if !modal_open && hdr_resp.clicked() {
                                    self.selected_idx = match_idx;
                                    self.preview.invalidate();
                                }
                                hdr_resp.context_menu(|ui| {
                                    if modal_open {
                                        ui.close();
                                        return;
                                    }
                                    let all_in_file_excl = self
                                        .matches
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, other)| other.path == m.path)
                                        .all(|(i, _)| self.excluded.contains(&i));
                                    if menu_row(ui, None, "Open File", "", pal) {
                                        act.open_match =
                                            Some((m.path.clone(), m.line, m.col_start));
                                        ui.close();
                                    }
                                    if menu_row(ui, None, "Open to the Side", "", pal) {
                                        act.open_match_to_side =
                                            Some((m.path.clone(), m.line, m.col_start));
                                        ui.close();
                                    }
                                    menu_separator(ui, pal);
                                    if menu_row(ui, None, "Copy Path", "", pal) {
                                        act.copy_path =
                                            Some((m.path.clone(), CopyPathKind::Absolute));
                                        ui.close();
                                    }
                                    if menu_row(ui, None, "Copy Relative Path", "", pal) {
                                        act.copy_path =
                                            Some((m.path.clone(), CopyPathKind::Relative));
                                        ui.close();
                                    }
                                    if menu_row(ui, None, "Reveal in Project Panel", "", pal) {
                                        act.reveal_in_project = Some(m.path.clone());
                                        ui.close();
                                    }
                                    if menu_row(ui, None, reveal_in_os_label(), "", pal) {
                                        act.reveal_in_os = Some(m.path.clone());
                                        ui.close();
                                    }
                                    menu_separator(ui, pal);
                                    let file_lbl = if all_in_file_excl {
                                        "Include All in File"
                                    } else {
                                        "Exclude All in File"
                                    };
                                    if menu_row(ui, None, file_lbl, "", pal) {
                                        toggle_file_excl =
                                            Some((m.path.clone(), !all_in_file_excl));
                                        ui.close();
                                    }
                                });
                            }
                            FindDisplayRow::MatchRow { match_idx } => {
                                let is_excl = self.excluded.contains(&match_idx);
                                let is_sel = self.selected_idx == match_idx;
                                let m = &self.matches[match_idx];
                                let (rect, resp) = ui
                                    .allocate_exact_size(egui::vec2(row_w, row_h), Sense::click());
                                if is_sel
                                    && nav_scroll_needed
                                    && target_display_row == Some(row_idx)
                                {
                                    resp.scroll_to_me(None);
                                }
                                Self::paint_match_row(
                                    ui,
                                    &MatchRowPaintSpec {
                                        rect,
                                        hovered: resp.hovered(),
                                        matched: m,
                                        is_sel,
                                        is_excl,
                                        focused,
                                        pal,
                                    },
                                );

                                if !modal_open && resp.double_clicked() {
                                    self.selected_idx = match_idx;
                                    self.preview.invalidate();
                                    act.open_match = Some((m.path.clone(), m.line, m.col_start));
                                    act.focus_editor = true;
                                } else if !modal_open && resp.clicked() {
                                    self.selected_idx = match_idx;
                                    self.preview.invalidate();
                                    act.open_match = Some((m.path.clone(), m.line, m.col_start));
                                } else if !modal_open && resp.secondary_clicked() {
                                    self.selected_idx = match_idx;
                                    self.preview.invalidate();
                                }
                                resp.context_menu(|ui| {
                                    if modal_open {
                                        ui.close();
                                        return;
                                    }
                                    let all_in_file_excl = self
                                        .matches
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, other)| other.path == m.path)
                                        .all(|(i, _)| self.excluded.contains(&i));
                                    if menu_row(ui, None, "Open in Editor", "", pal) {
                                        act.open_match =
                                            Some((m.path.clone(), m.line, m.col_start));
                                        act.focus_editor = true;
                                        ui.close();
                                    }
                                    if menu_row(ui, None, "Open to the Side", "", pal) {
                                        act.open_match_to_side =
                                            Some((m.path.clone(), m.line, m.col_start));
                                        ui.close();
                                    }
                                    menu_separator(ui, pal);
                                    if menu_row(ui, None, "Copy Match Line", "", pal) {
                                        act.copy_text = Some((
                                            m.line_preview.trim().to_string(),
                                            "Copied match line".to_string(),
                                        ));
                                        ui.close();
                                    }
                                    if menu_row(ui, None, "Copy Path", "", pal) {
                                        act.copy_path =
                                            Some((m.path.clone(), CopyPathKind::Absolute));
                                        ui.close();
                                    }
                                    if menu_row(ui, None, "Copy Relative Path", "", pal) {
                                        act.copy_path =
                                            Some((m.path.clone(), CopyPathKind::Relative));
                                        ui.close();
                                    }
                                    if menu_row(ui, None, "Copy Path with Line", "", pal) {
                                        act.copy_path = Some((
                                            m.path.clone(),
                                            CopyPathKind::WithLine(m.line + 1),
                                        ));
                                        ui.close();
                                    }
                                    menu_separator(ui, pal);
                                    if menu_row(ui, None, "Reveal in Project Panel", "", pal) {
                                        act.reveal_in_project = Some(m.path.clone());
                                        ui.close();
                                    }
                                    if menu_row(ui, None, reveal_in_os_label(), "", pal) {
                                        act.reveal_in_os = Some(m.path.clone());
                                        ui.close();
                                    }
                                    menu_separator(ui, pal);
                                    let lbl = if is_excl {
                                        "Include Match"
                                    } else {
                                        "Exclude Match"
                                    };
                                    if menu_row(ui, None, lbl, "Delete", pal) {
                                        if is_excl {
                                            self.excluded.remove(&match_idx);
                                        } else {
                                            self.excluded.insert(match_idx);
                                        }
                                        ui.close();
                                    }
                                    let file_lbl = if all_in_file_excl {
                                        "Include All in File"
                                    } else {
                                        "Exclude All in File"
                                    };
                                    if menu_row(ui, None, file_lbl, "", pal) {
                                        toggle_file_excl =
                                            Some((m.path.clone(), !all_in_file_excl));
                                        ui.close();
                                    }
                                });
                            }
                        }
                    }
                    if let Some((target_path, exclude)) = toggle_file_excl {
                        for (i, other) in self.matches.iter().enumerate() {
                            if other.path == target_path {
                                if exclude {
                                    self.excluded.insert(i);
                                } else {
                                    self.excluded.remove(&i);
                                }
                            }
                        }
                    }
                });
        });
    }

    fn paint_file_header_row(
        ui: &mut Ui,
        m: &FileSearchMatch,
        row_w: f32,
        row_h: f32,
        pal: &ThemePalette,
    ) -> egui::Response {
        let (hdr_r, resp) = ui.allocate_exact_size(egui::vec2(row_w, row_h), Sense::click());
        paint_list_row_bg(
            ui.painter(),
            hdr_r,
            egui::vec2(4.0, 0.5),
            false,
            false,
            resp.hovered(),
            pal,
        );
        let lang = LanguageId::detect(Some(&m.path), "");
        let ic_c = Pos2::new(hdr_r.min.x + 8.0 + pal.m.icon_sz * 0.5, hdr_r.center().y);
        paint_file_icon(ui.painter(), ic_c, pal.m.icon_sz, lang, pal);
        let hdr_x = ic_c.x + pal.m.icon_sz * 0.5 + 7.0;
        let hdr_clip = Rect::from_min_max(
            Pos2::new(hdr_x, hdr_r.min.y),
            Pos2::new((hdr_r.max.x - 12.0).max(hdr_x + 16.0), hdr_r.max.y),
        )
        .intersect(ui.clip_rect());
        ui.painter().with_clip_rect(hdr_clip).text(
            Pos2::new(hdr_x, hdr_r.center().y),
            egui::Align2::LEFT_CENTER,
            &m.rel_path,
            FontId::proportional(pal.m.font_md),
            pal.text_accent,
        );
        resp
    }

    fn paint_match_row(ui: &Ui, spec: &MatchRowPaintSpec<'_>) {
        let MatchRowPaintSpec {
            rect,
            hovered,
            matched: m,
            is_sel,
            is_excl,
            focused,
            pal,
        } = *spec;
        paint_list_row_bg(
            ui.painter(),
            rect,
            egui::vec2(6.0, 0.5),
            is_sel,
            focused,
            hovered,
            pal,
        );

        let text_x = rect.min.x + (32.0 * pal.m.scale).round();
        let clip_r = Rect::from_min_max(
            Pos2::new(text_x, rect.min.y),
            Pos2::new((rect.max.x - 12.0).max(text_x + 16.0), rect.max.y),
        )
        .intersect(ui.clip_rect());
        let mono = FontId::monospace(pal.m.font_sm);
        let loc_col = pal.row_muted_fg(is_sel, focused);
        let body_col = if is_excl {
            pal.row_muted_fg(is_sel, focused)
        } else {
            pal.row_fg(is_sel, focused, pal.text_primary)
        };
        let loc_strike = if is_excl {
            Stroke::new(1.0_f32, loc_col)
        } else {
            Stroke::NONE
        };
        let body_strike = if is_excl {
            Stroke::new(1.0_f32, body_col)
        } else {
            Stroke::NONE
        };
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &format!("{}:{}  ", m.line + 1, m.col_start + 1),
            0.0,
            TextFormat {
                font_id: mono.clone(),
                color: loc_col,
                strikethrough: loc_strike,
                ..TextFormat::default()
            },
        );
        job.append(
            &m.line_preview,
            0.0,
            TextFormat {
                font_id: mono,
                color: body_col,
                strikethrough: body_strike,
                ..TextFormat::default()
            },
        );
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().with_clip_rect(clip_r).galley(
            Pos2::new(text_x, rect.center().y - galley.size().y * 0.5),
            galley,
            Color32::TRANSPARENT,
        );
    }
}
