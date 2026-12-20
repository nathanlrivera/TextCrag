//! Side-by-side two-way diff viewer UI (`DiffTabState::show_in_tab`), toolbar controls,
//! and center hunk-connector channel.

use super::cached_syntax_snapshot;
use super::paint::{
    paint_apply_arrow, paint_hunk_connector, paint_minus_icon, paint_plus_icon, HunkConnectorSpec,
};
use super::two_way_model::{map_scroll_across_diff_map, DiffTabOutput, DiffTabState};
use super::unified_ui::UnifiedViewerCtx;
use crate::theme::{compact_button, font_ui_medium, ThemePalette};
use crate::widgets::editor_viewport::{show_editor_viewport, EditorViewportContext};
use crate::widgets::icons::{icon_button, paint_icon, UiIcon};
use crate::widgets::menu_and_bars::{menu_row, menu_separator};
use crag_core::{ActionId, AppConfig, KeymapRegistry};
use crag_vcs::{DiffHighlightMode, DiffIgnoreMode, HunkKind};
use egui::{Color32, CornerRadius, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2};

fn diff_toolbar_dropdown(
    ui: &mut egui::Ui,
    label: &str,
    tooltip: &str,
    active_tint: bool,
    height: f32,
    pal: &ThemePalette,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> bool {
    let font = FontId::proportional(pal.m.font_sm);
    let g_sz = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), pal.text_primary)
        .size();
    let chev_sz = (pal.m.icon_sz * 0.62).max(10.0);
    let w = (g_sz.x + chev_sz + 18.0).round();
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(font.clone())
            .color(Color32::TRANSPARENT),
    )
    .min_size(Vec2::new(w, height))
    .fill(Color32::TRANSPARENT)
    .stroke(Stroke::NONE)
    .frame(false);
    let modal_open = crate::theme::background_blocked_by_modal(ui);
    let mut menu_open = false;
    let (raw_resp, inner) = egui::containers::menu::MenuButton::from_button(btn)
        .config(
            egui::containers::menu::MenuConfig::new()
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
        )
        .ui(ui, |ui| {
            if modal_open {
                ui.close();
                return;
            }
            menu_open = true;
            ui.spacing_mut().item_spacing.y = 0.0;
            add_contents(ui);
        });
    let resp = raw_resp.on_hover_text(tooltip);
    let is_open = !modal_open && (menu_open || inner.is_some());

    let (bg, border, text_col) = if is_open {
        (pal.header_focused, pal.tab_underline, pal.header_fg(true))
    } else if resp.hovered() {
        (pal.stripe_hover, pal.border_control, pal.text_bright)
    } else if active_tint {
        (pal.accent_soft, pal.accent_border, pal.text_accent)
    } else {
        (pal.surface_raised, pal.border_control, pal.text_primary)
    };
    let rad = CornerRadius::same(pal.control_radius);
    ui.painter().rect_filled(resp.rect, rad, bg);
    ui.painter().rect_stroke(
        resp.rect,
        rad,
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        Pos2::new(resp.rect.min.x + 8.0, resp.rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        text_col,
    );
    paint_icon(
        ui.painter(),
        Pos2::new(resp.rect.max.x - 7.0 - chev_sz * 0.5, resp.rect.center().y),
        chev_sz,
        UiIcon::ChevronDown,
        text_col,
    );
    is_open
}

fn diff_toolbar_icon_dropdown(
    ui: &mut egui::Ui,
    icon: UiIcon,
    tooltip: &str,
    active_tint: bool,
    size: f32,
    pal: &ThemePalette,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> bool {
    let btn = egui::Button::new("")
        .min_size(Vec2::splat(size))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .frame(false);
    let modal_open = crate::theme::background_blocked_by_modal(ui);
    let mut menu_open = false;
    let (raw_resp, inner) = egui::containers::menu::MenuButton::from_button(btn)
        .config(
            egui::containers::menu::MenuConfig::new()
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
        )
        .ui(ui, |ui| {
            if modal_open {
                ui.close();
                return;
            }
            menu_open = true;
            ui.spacing_mut().item_spacing.y = 0.0;
            add_contents(ui);
        });
    let resp = raw_resp.on_hover_text(tooltip);
    let is_open = !modal_open && (menu_open || inner.is_some());
    let rad = CornerRadius::same(pal.control_radius);
    if is_open {
        ui.painter().rect_filled(resp.rect, rad, pal.header_focused);
    } else if resp.hovered() {
        ui.painter().rect_filled(resp.rect, rad, pal.stripe_hover);
    } else if active_tint {
        ui.painter().rect_filled(resp.rect, rad, pal.accent_soft);
        ui.painter().rect_stroke(
            resp.rect,
            rad,
            Stroke::new(1.0_f32, pal.accent_border),
            egui::StrokeKind::Inside,
        );
    }
    let ic_col = if is_open {
        pal.header_fg(true)
    } else if active_tint {
        pal.text_accent
    } else if resp.hovered() {
        pal.text_bright
    } else {
        pal.text_primary
    };
    paint_icon(
        ui.painter(),
        resp.rect.center(),
        (pal.m.icon_sz - 1.0).max(14.0),
        icon,
        ic_col,
    );
    is_open
}

fn diff_toolbar_toggle_icon(
    ui: &mut egui::Ui,
    icon: UiIcon,
    active: bool,
    tooltip: &str,
    size: f32,
    pal: &ThemePalette,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let resp = resp.on_hover_text(tooltip);
    let rad = CornerRadius::same(pal.control_radius);
    if active {
        ui.painter().rect_filled(rect, rad, pal.accent_soft);
        ui.painter().rect_stroke(
            rect,
            rad,
            Stroke::new(1.0_f32, pal.accent_border),
            egui::StrokeKind::Inside,
        );
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, rad, pal.stripe_hover);
    }
    let col = if active {
        if pal.is_high_contrast {
            Color32::WHITE
        } else {
            pal.text_accent
        }
    } else if resp.hovered() {
        pal.text_bright
    } else {
        pal.text_primary
    };
    paint_icon(
        ui.painter(),
        rect.center(),
        (pal.m.icon_sz - 1.0).max(14.0),
        icon,
        col,
    );
    resp.clicked()
}

fn paint_toolbar_separator(ui: &mut egui::Ui, toolbar_h: f32, pal: &ThemePalette) {
    let (sr, _) = ui.allocate_exact_size(Vec2::new(8.0, toolbar_h - 14.0), Sense::hover());
    let x = sr.center().x.round() + 0.5;
    ui.painter().line_segment(
        [Pos2::new(x, sr.min.y), Pos2::new(x, sr.max.y)],
        Stroke::new(1.0_f32, pal.border_light),
    );
}

struct DiffToolbarCtx<'a> {
    toolbar_rect: Rect,
    line_height: f32,
    cfg: &'a AppConfig,
    keymap: &'a KeymapRegistry,
    pal: &'a ThemePalette,
}

pub(super) fn format_diff_save_tooltip(keymap: &KeymapRegistry) -> String {
    let sc = keymap.shortcut_label(ActionId::Save);
    if sc.is_empty() {
        "Save edits in diff panes to disk".to_owned()
    } else {
        format!("Save edits in diff panes to disk ({sc})")
    }
}

pub(super) fn format_series_step_tooltip(next: bool, is_macos: bool) -> &'static str {
    match (next, is_macos) {
        (false, true) => "Compare Previous File (Option+Shift+Left)",
        (false, false) => "Compare Previous File (Alt+Shift+Left)",
        (true, true) => "Compare Next File (Option+Shift+Right)",
        (true, false) => "Compare Next File (Alt+Shift+Right)",
    }
}

impl DiffTabState {
    fn handle_keyboard_shortcuts(
        &mut self,
        ui: &egui::Ui,
        line_height: f32,
        out: &mut DiffTabOutput,
    ) {
        let mut jump_delta: Option<isize> = None;
        let mut jump_src = false;
        let mut step_file: Option<isize> = None;
        ui.ctx().input(|i| {
            if i.key_pressed(Key::F7)
                && !i.modifiers.ctrl
                && !i.modifiers.alt
                && !i.modifiers.mac_cmd
                && !self.cached_diff.changed_indices.is_empty()
            {
                jump_delta = Some(if i.modifiers.shift { -1 } else { 1 });
            }
            if i.key_pressed(Key::F4)
                && !i.modifiers.shift
                && !i.modifiers.ctrl
                && !i.modifiers.alt
                && !i.modifiers.mac_cmd
            {
                jump_src = true;
            }
            if i.modifiers.alt && i.modifiers.shift && !i.modifiers.ctrl && !i.modifiers.mac_cmd {
                if i.key_pressed(Key::ArrowLeft) {
                    step_file = Some(-1);
                } else if i.key_pressed(Key::ArrowRight) {
                    step_file = Some(1);
                }
            }
        });
        if let Some(delta) = jump_delta {
            if self.clear_same_frame_inline_commit() {
                ui.ctx().request_repaint();
            }
            self.step_diff_hunk(delta, line_height);
        }
        if jump_src {
            if self.clear_same_frame_inline_commit() {
                ui.ctx().request_repaint();
            }
            if let Some(target) = self.source_jump_target() {
                out.jump_to_source = Some(target);
            }
        }
        if let Some(step) = step_file {
            if self.clear_same_frame_inline_commit() {
                ui.ctx().request_repaint();
            }
            if self
                .nav_series
                .as_ref()
                .is_some_and(|s| !s.is_empty() && s.len() > 1)
            {
                out.step_series = Some(step);
            }
        }
    }

    fn show_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        tb_ctx: &DiffToolbarCtx<'_>,
        out: &mut DiffTabOutput,
    ) -> bool {
        let DiffToolbarCtx {
            toolbar_rect,
            line_height,
            cfg,
            keymap,
            pal,
        } = *tb_ctx;
        let toolbar_h = toolbar_rect.height();
        ui.painter().rect_filled(toolbar_rect, 0.0, pal.editor_bg);
        ui.painter().line_segment(
            [
                Pos2::new(toolbar_rect.min.x, toolbar_rect.max.y - 0.5),
                Pos2::new(toolbar_rect.max.x, toolbar_rect.max.y - 0.5),
            ],
            Stroke::new(1.0_f32, pal.border_hairline),
        );

        let compact_tb = toolbar_rect.width() < 1040.0;
        let tb_pad_x = (12.0 * pal.m.scale).round();
        let tb_inner = Rect::from_min_max(
            Pos2::new(toolbar_rect.min.x + tb_pad_x, toolbar_rect.min.y),
            Pos2::new(toolbar_rect.max.x - tb_pad_x, toolbar_rect.max.y - 1.0),
        );
        let mut tb_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(tb_inner)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        tb_ui.set_clip_rect(
            tb_inner
                .expand2(Vec2::new(2.0, 0.0))
                .intersect(ui.clip_rect()),
        );
        let ui = &mut tb_ui;
        let modal_open = crate::theme::background_blocked_by_modal(ui);
        ui.spacing_mut().item_spacing.x = if compact_tb { 6.0 } else { 8.0 };

        if let Some(ref mut im) = self.image_diff {
            if im.is_svg {
                let seg_h = (toolbar_h - 10.0).max(20.0);
                if crate::widgets::image_viewer::toolbar_segment_button(
                    ui,
                    "Visual",
                    im.visual_mode,
                    "Switch to side-by-side visual SVG diff",
                    seg_h,
                    pal,
                ) && !modal_open
                {
                    im.visual_mode = true;
                    out.clicked_focus = true;
                }
                if crate::widgets::image_viewer::toolbar_segment_button(
                    ui,
                    "XML Diff",
                    !im.visual_mode,
                    "Side-by-side / Unified XML text diff",
                    seg_h,
                    pal,
                ) && !modal_open
                {
                    im.visual_mode = false;
                    out.clicked_focus = true;
                }
            }
        }

        let count = self.cached_diff.changed_indices.len();
        let (ic_r, _) =
            ui.allocate_exact_size(Vec2::splat((pal.m.icon_sz - 1.0).max(14.0)), Sense::hover());
        paint_icon(
            ui.painter(),
            ic_r.center(),
            (pal.m.icon_sz - 1.0).max(14.0),
            UiIcon::DiffArrows,
            pal.text_accent,
        );
        let summary_txt = if count == 0 {
            if compact_tb {
                "No diffs".to_string()
            } else {
                "No differences".to_string()
            }
        } else if count == 1 {
            if compact_tb {
                "1 diff".to_string()
            } else {
                "1 difference".to_string()
            }
        } else if compact_tb {
            format!("{count} diffs")
        } else {
            format!("{count} differences")
        };
        let summary_col = if count == 0 {
            pal.ok_green
        } else {
            pal.text_primary
        };
        ui.label(
            egui::RichText::new(summary_txt)
                .size(pal.m.font_sm)
                .strong()
                .color(summary_col),
        );

        paint_toolbar_separator(ui, toolbar_h, pal);

        let nav_col = if count > 0 {
            pal.text_primary
        } else {
            pal.text_muted
        };
        if icon_button(
            ui,
            UiIcon::PushUp,
            nav_col,
            if compact_tb { None } else { Some("Prev") },
            "Previous Difference (Shift+F7)",
            pal,
        ) && !modal_open
            && count > 0
        {
            if self.clear_same_frame_inline_commit() {
                ui.ctx().request_repaint();
            }
            if self.commit_unified_inline_edit() {
                self.recompute_diff_and_folds();
                ui.ctx().request_repaint();
            }
            out.clicked_focus = true;
            self.step_diff_hunk(-1, line_height);
        }
        if icon_button(
            ui,
            UiIcon::PullDown,
            nav_col,
            if compact_tb { None } else { Some("Next") },
            "Next Difference (F7)",
            pal,
        ) && !modal_open
            && count > 0
        {
            if self.clear_same_frame_inline_commit() {
                ui.ctx().request_repaint();
            }
            if self.commit_unified_inline_edit() {
                self.recompute_diff_and_folds();
                ui.ctx().request_repaint();
            }
            out.clicked_focus = true;
            self.step_diff_hunk(1, line_height);
        }

        // Optional Previous / Next File series stepper (`◀ 1/N ▶`)
        let series_info = self
            .nav_series
            .as_ref()
            .and_then(|s| (!s.is_empty() && s.len() > 1).then_some((s.index(), s.len())));
        if let Some((series_idx, series_len)) = series_info {
            paint_toolbar_separator(ui, toolbar_h, pal);
            if icon_button(
                ui,
                UiIcon::Back,
                pal.text_primary,
                None,
                format_series_step_tooltip(false, cfg!(target_os = "macos")),
                pal,
            ) && !modal_open
            {
                let _ = self.clear_same_frame_inline_commit();
                self.commit_unified_inline_edit();
                out.step_series = Some(-1);
                out.clicked_focus = true;
                ui.ctx().request_repaint();
            }
            ui.label(
                egui::RichText::new(format!("{}/{}", series_idx + 1, series_len))
                    .size(pal.m.font_xs)
                    .color(pal.text_muted),
            );
            if icon_button(
                ui,
                UiIcon::Forward,
                pal.text_primary,
                None,
                format_series_step_tooltip(true, cfg!(target_os = "macos")),
                pal,
            ) && !modal_open
            {
                let _ = self.clear_same_frame_inline_commit();
                self.commit_unified_inline_edit();
                out.step_series = Some(1);
                out.clicked_focus = true;
                ui.ctx().request_repaint();
            }
        }

        paint_toolbar_separator(ui, toolbar_h, pal);

        // Segmented mode pills (`Side-by-Side` | `Unified`)
        let pill_h = (toolbar_h - 10.0).max(22.0);
        let pill_rad = CornerRadius::same(pal.control_radius);
        for (unified_val, label) in [(false, "Side-by-Side"), (true, "Unified")] {
            let active = self.unified_mode == unified_val;
            let font = if active {
                font_ui_medium(pal.m.font_sm)
            } else {
                FontId::proportional(pal.m.font_sm)
            };
            let g = ui
                .painter()
                .layout_no_wrap(label.to_string(), font.clone(), pal.text_primary);
            let w = (g.size().x + if compact_tb { 12.0 } else { 16.0 }).round();
            let (r, resp) = ui.allocate_exact_size(Vec2::new(w, pill_h), Sense::click());
            if active {
                ui.painter().rect_filled(r, pill_rad, pal.accent_soft);
                ui.painter().rect_stroke(
                    r,
                    pill_rad,
                    Stroke::new(1.0_f32, pal.accent_border),
                    egui::StrokeKind::Inside,
                );
            } else if resp.hovered() {
                ui.painter().rect_filled(r, pill_rad, pal.stripe_hover);
            }
            let col = if active {
                if pal.is_high_contrast {
                    Color32::WHITE
                } else {
                    pal.text_accent
                }
            } else if resp.hovered() {
                pal.text_bright
            } else {
                pal.text_muted
            };
            ui.painter()
                .text(r.center(), egui::Align2::CENTER_CENTER, label, font, col);
            if !modal_open && resp.clicked() {
                let mode_changed =
                    self.unified_mode != unified_val || self.editing_unified_line.is_some();
                let cleared = self.clear_same_frame_inline_commit();
                self.commit_unified_inline_edit();
                self.unified_mode = unified_val;
                if mode_changed || cleared {
                    ui.ctx().request_repaint();
                }
                out.clicked_focus = true;
            }
        }

        paint_toolbar_separator(ui, toolbar_h, pal);

        // Ignore / Whitespace policy dropdown
        let ignore_lbl = if compact_tb {
            self.diff_opts.ignore.short_label().to_string()
        } else {
            format!("Ignore: {}", self.diff_opts.ignore.short_label())
        };
        diff_toolbar_dropdown(
            ui,
            &ignore_lbl,
            "Whitespace & Ignore Policy",
            self.diff_opts.ignore != DiffIgnoreMode::DoNotIgnore,
            pill_h,
            pal,
            |ui| {
                for &mode in DiffIgnoreMode::all() {
                    let sel = self.diff_opts.ignore == mode;
                    if menu_row(ui, Some(sel), mode.label(), "", pal) {
                        let _ = self.clear_same_frame_inline_commit();
                        self.commit_unified_inline_edit();
                        self.diff_opts.ignore = mode;
                        ui.ctx().request_repaint();
                        out.clicked_focus = true;
                        ui.close();
                    }
                }
            },
        );

        // Highlighting granularity dropdown
        let hl_lbl = if compact_tb {
            self.diff_opts.highlight.short_label().to_string()
        } else {
            format!("Highlight: {}", self.diff_opts.highlight.short_label())
        };
        diff_toolbar_dropdown(
            ui,
            &hl_lbl,
            "Highlighting Granularity",
            self.diff_opts.highlight != DiffHighlightMode::HighlightWords,
            pill_h,
            pal,
            |ui| {
                for &mode in DiffHighlightMode::all() {
                    let sel = self.diff_opts.highlight == mode;
                    if menu_row(ui, Some(sel), mode.label(), "", pal) {
                        let _ = self.clear_same_frame_inline_commit();
                        self.commit_unified_inline_edit();
                        self.diff_opts.highlight = mode;
                        ui.ctx().request_repaint();
                        out.clicked_focus = true;
                        ui.close();
                    }
                }
            },
        );

        paint_toolbar_separator(ui, toolbar_h, pal);

        // Collapse Unchanged Fragments toggle
        if diff_toolbar_toggle_icon(
            ui,
            UiIcon::CollapseFold,
            self.collapse_unchanged,
            "Collapse Unchanged Fragments",
            pill_h,
            pal,
        ) && !modal_open
        {
            if self.clear_same_frame_inline_commit() {
                ui.ctx().request_repaint();
            }
            self.commit_unified_inline_edit();
            self.collapse_unchanged = !self.collapse_unchanged;
            out.clicked_focus = true;
        }

        // Swap Sides button
        let mut trigger_swap = false;
        if diff_toolbar_toggle_icon(ui, UiIcon::DiffArrows, false, "Swap Sides", pill_h, pal)
            && !modal_open
        {
            trigger_swap = true;
            out.clicked_focus = true;
        }

        // Open in Editor (`F4`) button
        if let Some(target) = self.source_jump_target() {
            if diff_toolbar_toggle_icon(
                ui,
                UiIcon::JumpToSource,
                false,
                "Open in Editor (F4)",
                pill_h,
                pal,
            ) && !modal_open
            {
                let _ = self.clear_same_frame_inline_commit();
                self.commit_unified_inline_edit();
                out.jump_to_source = Some(target);
                out.clicked_focus = true;
                ui.ctx().request_repaint();
            }
        }

        // Per-Diff Viewer Settings (`⚙`) dropdown
        let settings_modified =
            !self.sync_scroll || self.disable_editing || self.view_overrides.has_any_override();
        diff_toolbar_icon_dropdown(
            ui,
            UiIcon::SettingsGear,
            "Diff Viewer Settings",
            settings_modified,
            pill_h,
            pal,
            |ui| {
                if menu_row(ui, Some(self.sync_scroll), "Synchronize Scrolling", "", pal) {
                    let _ = self.clear_same_frame_inline_commit();
                    self.commit_unified_inline_edit();
                    self.sync_scroll = !self.sync_scroll;
                    ui.ctx().request_repaint();
                    out.clicked_focus = true;
                    ui.close();
                }
                if menu_row(
                    ui,
                    Some(self.collapse_unchanged),
                    "Collapse Unchanged Fragments",
                    "",
                    pal,
                ) {
                    let _ = self.clear_same_frame_inline_commit();
                    self.commit_unified_inline_edit();
                    self.collapse_unchanged = !self.collapse_unchanged;
                    ui.ctx().request_repaint();
                    out.clicked_focus = true;
                    ui.close();
                }
                if menu_row(ui, Some(self.disable_editing), "Disable Editing", "", pal) {
                    let _ = self.clear_same_frame_inline_commit();
                    if !self.disable_editing {
                        self.commit_unified_inline_edit();
                    }
                    self.disable_editing = !self.disable_editing;
                    ui.ctx().request_repaint();
                    out.clicked_focus = true;
                    ui.close();
                }
                menu_separator(ui, pal);
                let ws = self.view_overrides.effective_show_whitespaces(cfg);
                if menu_row(ui, Some(ws), "Show Whitespaces", "", pal) {
                    let _ = self.clear_same_frame_inline_commit();
                    self.commit_unified_inline_edit();
                    self.view_overrides.show_whitespaces = Some(!ws);
                    ui.ctx().request_repaint();
                    out.clicked_focus = true;
                    ui.close();
                }
                let ln = self.view_overrides.effective_show_line_numbers(cfg);
                if menu_row(ui, Some(ln), "Show Line Numbers", "", pal) {
                    let _ = self.clear_same_frame_inline_commit();
                    self.commit_unified_inline_edit();
                    self.view_overrides.show_line_numbers = Some(!ln);
                    ui.ctx().request_repaint();
                    out.clicked_focus = true;
                    ui.close();
                }
                let ig = self.view_overrides.effective_show_indent_guides(cfg);
                if menu_row(ui, Some(ig), "Show Indent Guides", "", pal) {
                    let _ = self.clear_same_frame_inline_commit();
                    self.commit_unified_inline_edit();
                    self.view_overrides.show_indent_guides = Some(!ig);
                    ui.ctx().request_repaint();
                    out.clicked_focus = true;
                    ui.close();
                }
                let sw = self.view_overrides.effective_soft_wrap(cfg);
                if menu_row(ui, Some(sw), "Soft Wrap", "", pal) {
                    let _ = self.clear_same_frame_inline_commit();
                    self.commit_unified_inline_edit();
                    self.view_overrides.soft_wrap = Some(!sw);
                    ui.ctx().request_repaint();
                    out.clicked_focus = true;
                    ui.close();
                }
            },
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if self.has_editable_target() {
                let dirty = self.is_dirty();
                let btn_lbl = if toolbar_rect.width() < 860.0 {
                    "Apply"
                } else {
                    "Apply Changes"
                };
                if compact_button(ui, btn_lbl, dirty, pal)
                    .on_hover_text(format_diff_save_tooltip(keymap))
                    .clicked()
                    && !modal_open
                {
                    let _ = self.clear_same_frame_inline_commit();
                    self.commit_unified_inline_edit();
                    out.apply_changes = self.collect_all_editable_saves();
                    out.clicked_focus = true;
                    ui.ctx().request_repaint();
                }
            }
            let same_frame_snap = self.same_frame_inline_commit;
            if self.is_working_tree_git_diff && (count > 0 || same_frame_snap.is_some()) {
                if let Some(target_path) = self.target_right_path.clone() {
                    let cur_idx = self.current_diff_idx.min(count.saturating_sub(1));
                    let btn_meta = if let Some(snap) = same_frame_snap {
                        Some((snap.orig_range, snap.orig_was_staged))
                    } else {
                        self.cached_diff
                            .changed_indices
                            .get(cur_idx)
                            .and_then(|&h_idx| self.cached_diff.hunks.get(h_idx))
                            .map(|h| {
                                (
                                    (h.left_start, h.left_end, h.right_start, h.right_end),
                                    self.staged_hunk_ids.contains(&h.id),
                                )
                            })
                    };
                    if let Some(((l0, l1, r0, r1), is_staged)) = btn_meta {
                        let clicked_revert = compact_button(
                            ui,
                            if compact_tb { "Revert" } else { "Revert Hunk" },
                            false,
                            pal,
                        )
                        .on_hover_text("Revert current hunk to HEAD")
                        .clicked();
                        let (clicked_unstage, clicked_stage) = if is_staged {
                            (
                                compact_button(
                                    ui,
                                    if compact_tb {
                                        "Unstage"
                                    } else {
                                        "Unstage Hunk"
                                    },
                                    false,
                                    pal,
                                )
                                .on_hover_text("Unstage current hunk from Git index")
                                .clicked(),
                                false,
                            )
                        } else {
                            (
                                false,
                                compact_button(
                                    ui,
                                    if compact_tb { "Stage" } else { "Stage Hunk" },
                                    true,
                                    pal,
                                )
                                .on_hover_text("Stage current hunk into Git index")
                                .clicked(),
                            )
                        };
                        if !modal_open && (clicked_revert || clicked_unstage || clicked_stage) {
                            let (match_exact, edited_line) =
                                if let Some(snap) = self.same_frame_inline_commit.take() {
                                    ui.ctx().request_repaint();
                                    (true, Some(snap.edited_line))
                                } else {
                                    let el = self.editing_unified_line.as_ref().map(|(l, _)| *l);
                                    let committed = self.commit_unified_inline_edit();
                                    if committed {
                                        self.recompute_diff_and_folds();
                                        ui.ctx().request_repaint();
                                    }
                                    (committed, el)
                                };
                            let target_h_idx = if match_exact {
                                // Match the exact clicked hunk range after recomputation so newly
                                // introduced/removed hunks never silently shift Stage/Unstage/Revert
                                // onto an unrelated hunk.
                                let found = self
                                    .cached_diff
                                    .changed_indices
                                    .iter()
                                    .enumerate()
                                    .find_map(|(pos, &h_idx)| {
                                        let h = self.cached_diff.hunks.get(h_idx)?;
                                        ((h.left_start, h.left_end, h.right_start, h.right_end)
                                            == (l0, l1, r0, r1))
                                            .then_some((pos, h_idx))
                                    });
                                if let Some((pos, h_idx)) = found {
                                    self.current_diff_idx = pos;
                                    let edited_inside_hunk =
                                        edited_line.is_some_and(|line| line >= r0 && line < r1);
                                    if clicked_unstage && edited_inside_hunk {
                                        None
                                    } else {
                                        Some(h_idx)
                                    }
                                } else {
                                    None
                                }
                            } else {
                                self.cached_diff.changed_indices.get(cur_idx).copied()
                            };
                            if let Some(h_idx) = target_h_idx {
                                if let Some(h) = self.cached_diff.hunks.get(h_idx) {
                                    let sel = crag_vcs::HunkSelection::from_diff_hunk(
                                        &self.left_buf.text(),
                                        &self.right_buf.text(),
                                        h,
                                    );
                                    if clicked_revert {
                                        out.rollback_hunk = Some((target_path, sel));
                                    } else if clicked_unstage {
                                        out.unstage_hunk = Some((target_path, sel));
                                    } else if clicked_stage {
                                        out.stage_hunk = Some((target_path, sel));
                                    }
                                }
                            }
                            ui.ctx().request_repaint();
                            out.clicked_focus = true;
                        }
                    }
                }
            }
        });

        trigger_swap
    }

    /// Renders this Diff viewer edge-to-edge inside an editor document tab.
    pub(crate) fn show_in_tab(
        &mut self,
        ui: &mut egui::Ui,
        render_ctx: &super::DiffTabRenderCtx<'_>,
    ) -> DiffTabOutput {
        let super::DiffTabRenderCtx {
            tab_id,
            group_id,
            is_focused,
            cfg,
            keymap,
            pal,
        } = *render_ctx;
        let mut out = DiffTabOutput::default();
        if self.is_visual_image_diff_active() {
            self.show_visual_image_diff_in_tab(ui, render_ctx, &mut out);
            return out;
        }
        let modal_open = crate::theme::background_blocked_by_modal(ui);
        let cur_frame_nr = ui.ctx().cumulative_pass_nr();
        let pointer_gesture_active = ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
        if self
            .same_frame_inline_commit
            .is_some_and(|s| s.frame_nr != cur_frame_nr && !pointer_gesture_active)
        {
            self.same_frame_inline_commit = None;
        }
        if self.last_versions != (self.left_buf.version, self.right_buf.version)
            || self.last_diff_opts != self.diff_opts
            || self.last_collapse_unchanged != self.collapse_unchanged
        {
            self.recompute_diff_and_folds();
        }

        let line_height = crate::theme::editor_line_height(cfg);

        if self.pending_scroll_to_first_hunk {
            self.pending_scroll_to_first_hunk = false;
            if let Some(&first_hunk) = self.cached_diff.changed_indices.first() {
                self.current_diff_idx = 0;
                self.scroll_to_hunk(first_hunk, line_height);
            }
        }

        if is_focused
            && !modal_open
            && !crate::theme::any_overlay_menu_or_popup_open(ui.ctx())
            && self.editing_unified_line.is_none()
            && !ui.ctx().egui_wants_keyboard_input()
        {
            self.handle_keyboard_shortcuts(ui, line_height, &mut out);
        }

        let full_rect = ui.available_rect_before_wrap();
        if full_rect.width() < 40.0 || full_rect.height() < 40.0 {
            return out;
        }
        let _ = ui.allocate_space(full_rect.size());

        let toolbar_h = (pal.m.row_h + 14.0).round();
        let toolbar_rect =
            Rect::from_min_size(full_rect.min, Vec2::new(full_rect.width(), toolbar_h));
        let body_rect = Rect::from_min_max(
            Pos2::new(full_rect.min.x, toolbar_rect.max.y),
            full_rect.max,
        );

        let trigger_swap = self.show_toolbar(
            ui,
            &DiffToolbarCtx {
                toolbar_rect,
                line_height,
                cfg,
                keymap,
                pal,
            },
            &mut out,
        );

        if trigger_swap {
            self.swap_sides();
            ui.ctx().request_repaint();
            return out;
        }

        // Re-sync if a toolbar control changed diff_opts or collapse_unchanged this frame
        if self.last_diff_opts != self.diff_opts
            || self.last_collapse_unchanged != self.collapse_unchanged
            || self.last_versions != (self.left_buf.version, self.right_buf.version)
        {
            self.recompute_diff_and_folds();
            ui.ctx().request_repaint();
        }

        let eff_left_edit = self.left_editable && !self.disable_editing;
        let eff_right_edit = self.right_editable && !self.disable_editing;
        self.left_buf.read_only = !eff_left_edit;
        self.right_buf.read_only = !eff_right_edit;

        let show_highlights = self.diff_opts.highlight != DiffHighlightMode::DoNotHighlight;
        self.ensure_overlays(pal);

        let lang = self.detect_language();
        let l_snap = cached_syntax_snapshot(&mut self.left_syntax_cache, lang, &self.left_buf);
        let r_snap = cached_syntax_snapshot(&mut self.right_syntax_cache, lang, &self.right_buf);

        if self.unified_mode {
            let pane_cfg = self.view_overrides.resolve(cfg);
            let view = UnifiedViewerCtx {
                body_rect,
                tab_id,
                group_id,
                is_focused,
                pane_cfg: &pane_cfg,
                l_snap: &l_snap,
                r_snap: &r_snap,
                eff_left_edit,
                eff_right_edit,
                show_highlights,
                line_height,
                pal,
            };
            self.show_unified_viewer(ui, &view, &mut out);
        } else {
            let pane_cfg = self.view_overrides.resolve(cfg);

            // Side-by-Side 2-Pane Editor + Center Straight-Edged Hunk Connector Channel (edge-to-edge)
            let avail = body_rect;
            let header_h = (30.0 * pal.m.scale).round();
            let btn_sz = (18.0 * pal.m.scale).round().clamp(16.0, 24.0);
            let channel_w = (btn_sz * 2.0 + 10.0)
                .round()
                .max((46.0 * pal.m.scale).round());
            let pane_w = ((avail.width() - channel_w) * 0.5).max(80.0).floor();
            let right_w = (avail.width() - pane_w - channel_w).max(80.0);
            let pane_h = (avail.height() - header_h).max(60.0);

            let left_rect = Rect::from_min_size(
                Pos2::new(avail.min.x, avail.min.y + header_h),
                Vec2::new(pane_w, pane_h),
            );
            let channel_rect = Rect::from_min_size(
                Pos2::new(left_rect.max.x, avail.min.y + header_h),
                Vec2::new(channel_w, pane_h),
            );
            let right_rect = Rect::from_min_size(
                Pos2::new(channel_rect.max.x, avail.min.y + header_h),
                Vec2::new(right_w, pane_h),
            );

            // Seamless edge-to-edge pane headers
            let left_hdr_rect = Rect::from_min_size(avail.min, Vec2::new(pane_w, header_h));
            let ch_hdr_rect = Rect::from_min_size(
                Pos2::new(left_rect.max.x, avail.min.y),
                Vec2::new(channel_w, header_h),
            );
            let right_hdr_rect = Rect::from_min_size(
                Pos2::new(right_rect.min.x, avail.min.y),
                Vec2::new(right_w, header_h),
            );
            ui.painter().rect_filled(ch_hdr_rect, 0.0, pal.chrome_bg);
            for (hr, lbl, editable) in [
                (left_hdr_rect, self.left_label.as_str(), eff_left_edit),
                (right_hdr_rect, self.right_label.as_str(), eff_right_edit),
            ] {
                ui.painter().rect_filled(hr, 0.0, pal.panel_bg);
                let mut title_text = lbl.to_string();
                if !editable {
                    title_text.push_str("  (Read-Only)");
                }
                ui.painter()
                    .with_clip_rect(hr.intersect(ui.clip_rect()))
                    .text(
                        Pos2::new(hr.min.x + 14.0, hr.center().y),
                        egui::Align2::LEFT_CENTER,
                        title_text,
                        FontId::proportional(pal.m.font_sm),
                        if editable {
                            pal.text_accent
                        } else {
                            pal.text_muted
                        },
                    );
            }
            // Continuous bottom border across headers + crisp channel side borders
            ui.painter().line_segment(
                [
                    Pos2::new(avail.min.x, avail.min.y + header_h - 0.5),
                    Pos2::new(avail.max.x, avail.min.y + header_h - 0.5),
                ],
                Stroke::new(1.0_f32, pal.border_dark),
            );
            ui.painter().line_segment(
                [
                    Pos2::new(channel_rect.min.x + 0.5, avail.min.y),
                    Pos2::new(channel_rect.min.x + 0.5, avail.max.y),
                ],
                Stroke::new(1.0_f32, pal.border_dark),
            );
            ui.painter().line_segment(
                [
                    Pos2::new(channel_rect.max.x - 0.5, avail.min.y),
                    Pos2::new(channel_rect.max.x - 0.5, avail.max.y),
                ],
                Stroke::new(1.0_f32, pal.border_dark),
            );

            self.snapshot_paired_fold_states();

            let prev_active_pane_right = self.active_pane_right;
            let left_focused =
                is_focused && eff_left_edit && (!eff_right_edit || !self.active_pane_right);

            let mut l_ui = ui.new_child(egui::UiBuilder::new().max_rect(left_rect));
            l_ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
            let l_ev = {
                let vp = EditorViewportContext {
                    cfg: &pane_cfg,
                    keymap,
                    pal,
                    snap: &l_snap,
                    gutter_hunks: &[],
                    blame_lines: &[],
                    diff_overlay: if show_highlights {
                        Some(&self.overlay_cache.left)
                    } else {
                        None
                    },
                    is_focused: left_focused,
                    allow_input: left_focused,
                    compact_embed: true,
                    can_show_git_history: false,
                };
                show_editor_viewport(
                    &mut l_ui,
                    ("diff_left", group_id, tab_id),
                    &mut self.left_buf,
                    &mut self.left_view,
                    &vp,
                )
            };
            if l_ev.clicked_focus {
                self.active_pane_right = false;
                out.clicked_focus = true;
            }

            let right_focused =
                is_focused && eff_right_edit && (!eff_left_edit || self.active_pane_right);

            let mut r_ui = ui.new_child(egui::UiBuilder::new().max_rect(right_rect));
            r_ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
            let r_ev = {
                let vp = EditorViewportContext {
                    cfg: &pane_cfg,
                    keymap,
                    pal,
                    snap: &r_snap,
                    gutter_hunks: &[],
                    blame_lines: &[],
                    diff_overlay: if show_highlights {
                        Some(&self.overlay_cache.right)
                    } else {
                        None
                    },
                    is_focused: right_focused,
                    allow_input: right_focused,
                    compact_embed: true,
                    can_show_git_history: false,
                };
                show_editor_viewport(
                    &mut r_ui,
                    ("diff_right", group_id, tab_id),
                    &mut self.right_buf,
                    &mut self.right_view,
                    &vp,
                )
            };
            if r_ev.clicked_focus {
                self.active_pane_right = true;
                out.clicked_focus = true;
            }
            if l_ev.edited {
                self.active_pane_right = false;
            }
            if r_ev.edited {
                self.active_pane_right = true;
            }
            if l_ev.edited || r_ev.edited || self.active_pane_right != prev_active_pane_right {
                ui.ctx().request_repaint();
            }

            // Sync paired unchanged fold expand/collapse toggles across both panes (zero per-frame HashSet clones)
            if self.sync_paired_unchanged_folds_from_snapshot() {
                ui.ctx().request_repaint();
            }

            let append_mod =
                ui.input(|i| i.modifiers.command || i.modifiers.ctrl || i.modifiers.mac_cmd);
            let append_mod_lbl = if cfg!(target_os = "macos") {
                "Cmd"
            } else {
                "Ctrl"
            };
            let mut apply_action: Option<(usize, bool)> = None;
            let mut cur_ly = self.left_view.scroll_y;
            let mut cur_ry = self.right_view.scroll_y;

            // Borrow visible line maps without cloning fold vectors or soft-wrap row tables
            {
                let left_visible = self.left_visible_cache.resolve(
                    pane_cfg.soft_wrap,
                    self.left_buf.version,
                    self.left_buf.len_lines(),
                    &self.left_view,
                    &l_snap.folds,
                );
                let right_visible = self.right_visible_cache.resolve(
                    pane_cfg.soft_wrap,
                    self.right_buf.version,
                    self.right_buf.len_lines(),
                    &self.right_view,
                    &r_snap.folds,
                );

                // Hunk-aligned proportional synchronized scroll (when enabled)
                if self.sync_scroll {
                    if (cur_ly - l_ev.pre_input_scroll_y).abs() > 0.1 {
                        let mapped = map_scroll_across_diff_map(
                            &self.cached_diff,
                            cur_ly,
                            line_height,
                            left_visible,
                            right_visible,
                            true,
                        )
                        .clamp(0.0, r_ev.max_scroll_y);
                        if (mapped - cur_ry).abs() > 0.1 {
                            cur_ry = mapped;
                            ui.ctx().request_repaint();
                        }
                    } else if (cur_ry - r_ev.pre_input_scroll_y).abs() > 0.1 {
                        let mapped = map_scroll_across_diff_map(
                            &self.cached_diff,
                            cur_ry,
                            line_height,
                            right_visible,
                            left_visible,
                            false,
                        )
                        .clamp(0.0, l_ev.max_scroll_y);
                        if (mapped - cur_ly).abs() > 0.1 {
                            cur_ly = mapped;
                            ui.ctx().request_repaint();
                        }
                    }
                }

                // Paint Center Channel Straight-Edged Hunk Connectors + crisp vector `⇥` / `⇤` apply buttons
                let ch_inner = Rect::from_min_max(
                    Pos2::new(channel_rect.min.x + 1.0, channel_rect.min.y),
                    Pos2::new(channel_rect.max.x - 1.0, channel_rect.max.y),
                );
                let ch_painter = ui.painter_at(ch_inner);
                ch_painter.rect_filled(ch_inner, 0.0, pal.chrome_bg);

                let both_editable = eff_left_edit && eff_right_edit;
                let show_git_stage_btn = self.is_working_tree_git_diff
                    && !eff_left_edit
                    && eff_right_edit
                    && self.target_right_path.is_some();

                for &h_idx in &self.cached_diff.changed_indices {
                    let h = &self.cached_diff.hunks[h_idx];
                    let l_row0 = left_visible.line_to_vis_row(h.left_start);
                    let l_row1 = left_visible.line_to_vis_row(h.left_end.max(h.left_start));
                    let r_row0 = right_visible.line_to_vis_row(h.right_start);
                    let r_row1 = right_visible.line_to_vis_row(h.right_end.max(h.right_start));

                    let ly0 = channel_rect.min.y + l_row0 as f32 * line_height - cur_ly;
                    let ly1 = channel_rect.min.y + l_row1 as f32 * line_height - cur_ly;
                    let ry0 = channel_rect.min.y + r_row0 as f32 * line_height - cur_ry;
                    let ry1 = channel_rect.min.y + r_row1 as f32 * line_height - cur_ry;

                    if ly1.max(ry1) < channel_rect.min.y - 20.0
                        || ly0.min(ry0) > channel_rect.max.y + 20.0
                    {
                        continue;
                    }
                    if show_highlights {
                        let (fill, stroke_col) = match h.kind {
                            HunkKind::Added => {
                                (pal.diff_add_bg, pal.vcs_added.gamma_multiply(0.75))
                            }
                            HunkKind::Modified => {
                                (pal.diff_mod_bg, pal.vcs_modified.gamma_multiply(0.75))
                            }
                            HunkKind::Removed => {
                                (pal.diff_del_bg, pal.error_color.gamma_multiply(0.75))
                            }
                            HunkKind::Unchanged => (Color32::TRANSPARENT, pal.border_light),
                        };
                        paint_hunk_connector(
                            &ch_painter,
                            &HunkConnectorSpec {
                                x0: ch_inner.min.x,
                                x1: ch_inner.max.x,
                                ly0,
                                ly1: ly1.max(ly0 + 3.0),
                                ry0,
                                ry1: ry1.max(ry0 + 3.0),
                                fill,
                                stroke_col,
                            },
                        );
                    }

                    let btn_y = f32::midpoint(ly0, ry0)
                        .clamp(channel_rect.min.y + 2.0, channel_rect.max.y - btn_sz - 2.0);
                    if eff_right_edit {
                        let bx = if both_editable || show_git_stage_btn {
                            ch_inner.min.x + 2.0
                        } else {
                            (ch_inner.center().x - btn_sz * 0.5).round()
                        };
                        let br = Rect::from_min_size(Pos2::new(bx, btn_y), Vec2::splat(btn_sz));
                        let tip = if show_git_stage_btn {
                            "Revert Hunk to HEAD (Apply Left -> Right)".to_string()
                        } else {
                            format!("Apply Left -> Right ({append_mod_lbl}+Click to append)")
                        };
                        let resp = ui
                            .interact(
                                br,
                                ui.scope_id().with(("diff_l2r", group_id, tab_id, h.id)),
                                Sense::click(),
                            )
                            .on_hover_text(tip);
                        let bg = if resp.hovered() {
                            pal.button_primary_hover_bg()
                        } else {
                            pal.button_primary_bg
                        };
                        ch_painter.rect_filled(br, 2.0, bg);
                        paint_apply_arrow(
                            &ch_painter,
                            br.center(),
                            btn_sz * 0.85,
                            true,
                            ThemePalette::contrast_fg_on(bg),
                        );
                        if !modal_open && resp.clicked() {
                            apply_action = Some((h_idx, true));
                            out.clicked_focus = true;
                        }
                    }
                    if show_git_stage_btn {
                        if let Some(ref target_path) = self.target_right_path {
                            let is_staged = self.staged_hunk_ids.contains(&h.id);
                            let bx = ch_inner.max.x - btn_sz - 2.0;
                            let br = Rect::from_min_size(Pos2::new(bx, btn_y), Vec2::splat(btn_sz));
                            let resp = ui
                                .interact(
                                    br,
                                    ui.scope_id().with(("diff_stage", group_id, tab_id, h.id)),
                                    Sense::click(),
                                )
                                .on_hover_text(if is_staged {
                                    "Unstage Hunk"
                                } else {
                                    "Stage Hunk"
                                });
                            let bg = if is_staged {
                                if resp.hovered() {
                                    pal.error_color
                                } else {
                                    pal.ok_green
                                }
                            } else if resp.hovered() {
                                pal.ok_green
                            } else {
                                pal.vcs_added
                            };
                            ch_painter.rect_filled(br, 2.0, bg);
                            let stage_fg = ThemePalette::contrast_fg_on(bg);
                            if is_staged {
                                paint_minus_icon(&ch_painter, br.center(), btn_sz, stage_fg);
                            } else {
                                paint_plus_icon(&ch_painter, br.center(), btn_sz, stage_fg);
                            }
                            if !modal_open && resp.clicked() {
                                let sel = crag_vcs::HunkSelection::from_diff_hunk(
                                    &self.left_buf.text(),
                                    &self.right_buf.text(),
                                    h,
                                );
                                if is_staged {
                                    out.unstage_hunk = Some((target_path.clone(), sel));
                                } else {
                                    out.stage_hunk = Some((target_path.clone(), sel));
                                }
                                ui.ctx().request_repaint();
                                out.clicked_focus = true;
                            }
                        }
                    }
                    if eff_left_edit {
                        let bx = if both_editable {
                            ch_inner.max.x - btn_sz - 2.0
                        } else {
                            (ch_inner.center().x - btn_sz * 0.5).round()
                        };
                        let br = Rect::from_min_size(Pos2::new(bx, btn_y), Vec2::splat(btn_sz));
                        let resp = ui
                            .interact(
                                br,
                                ui.scope_id().with(("diff_r2l", group_id, tab_id, h.id)),
                                Sense::click(),
                            )
                            .on_hover_text(format!(
                                "Apply Right -> Left ({append_mod_lbl}+Click to append)"
                            ));
                        let bg = if resp.hovered() {
                            pal.button_primary_hover_bg()
                        } else {
                            pal.button_primary_bg
                        };
                        ch_painter.rect_filled(br, 2.0, bg);
                        paint_apply_arrow(
                            &ch_painter,
                            br.center(),
                            btn_sz * 0.85,
                            false,
                            ThemePalette::contrast_fg_on(bg),
                        );
                        if !modal_open && resp.clicked() {
                            apply_action = Some((h_idx, false));
                            out.clicked_focus = true;
                        }
                    }
                }
            }

            self.left_view.scroll_y = cur_ly;
            self.right_view.scroll_y = cur_ry;

            if let Some((h_idx, left_to_right)) = apply_action {
                if self.apply_hunk(h_idx, left_to_right, append_mod) {
                    ui.ctx().request_repaint();
                }
            }
        }

        if self
            .same_frame_inline_commit
            .is_some_and(|s| s.frame_nr != cur_frame_nr && ui.input(|i| i.pointer.any_released()))
        {
            ui.ctx().request_repaint();
        }
        out
    }
}
