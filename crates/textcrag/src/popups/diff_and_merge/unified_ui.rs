//! Viewport-virtualized Unified Diff viewer UI.
//!
//! Uses [`UnifiedRowCache`] + [`UnifiedWrapCache`] with `egui::ScrollArea::show_rows` so only the
//! visible rows in the viewport are read and painted each frame (zero per-frame full-file
//! `Vec<String>` allocations and zero `cached_diff.hunks.clone()`).

use super::paint::paint_apply_arrow;
use super::two_way_model::{
    safe_line_cow_no_nl, unified_unchanged_line_cow, DiffTabOutput, DiffTabState, UnifiedRowKind,
};
use crate::theme::ThemePalette;
use crate::widgets::editor_viewport::{
    editor_char_width, editor_text_y_offset, paint_highlighted_line_segment, LinePaintStyle,
};
use crag_core::{char_col_to_visual_col, visual_line_width, AppConfig};
use crag_syntax::SyntaxSnapshot;
use crag_vcs::InlineSpan;
use egui::{Color32, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2};

const TAB_WIDTH: usize = 4;

pub(super) struct UnifiedViewerCtx<'a> {
    pub(super) body_rect: Rect,
    pub(super) tab_id: u64,
    pub(super) group_id: u64,
    pub(super) is_focused: bool,
    pub(super) pane_cfg: &'a AppConfig,
    pub(super) l_snap: &'a SyntaxSnapshot,
    pub(super) r_snap: &'a SyntaxSnapshot,
    pub(super) eff_left_edit: bool,
    pub(super) eff_right_edit: bool,
    pub(super) show_highlights: bool,
    pub(super) line_height: f32,
    pub(super) pal: &'a ThemePalette,
}

struct UnifiedRowLayout<'a> {
    group_id: u64,
    tab_id: u64,
    is_focused: bool,
    pane_cfg: &'a AppConfig,
    pal: &'a ThemePalette,
    font_id: &'a FontId,
    num_font: &'a FontId,
    char_w: f32,
    num_col_w: f32,
    action_col_w: f32,
    sign_col_w: f32,
    gutter_w: f32,
    min_row_w: f32,
    line_height: f32,
    text_y_off: f32,
}

struct UnifiedVisualRowData<'a> {
    old_ln: Option<usize>,
    new_ln: Option<usize>,
    sign: char,
    sign_col: Color32,
    row_bg: Option<Color32>,
    inline_hl: Option<(Color32, &'a [InlineSpan])>,
    full_text: &'a str,
    seg_text: &'a str,
    seg_start_char: usize,
    seg_end_char: usize,
    is_continuation: bool,
    syntax_spans: &'a [crag_syntax::HighlightSpan],
    hunk_apply_btn: Option<(usize, bool)>,
    editable_right_line: Option<usize>,
}

struct UnifiedRowEvents<'a> {
    editing_state: &'a mut Option<(usize, String)>,
    clicked_focus: &'a mut bool,
    apply_action: &'a mut Option<(usize, bool)>,
    start_edit: &'a mut Option<(usize, String)>,
    commit_edit: &'a mut Option<(usize, String)>,
    cancel_edit: &'a mut bool,
}

/// Paints a single uniform-height visual row in Unified mode (handles both unwrapped lines and
/// soft-wrapped segments through one consolidated code path).
fn paint_unified_visual_row(
    ui: &mut egui::Ui,
    layout: &UnifiedRowLayout<'_>,
    row: &UnifiedVisualRowData<'_>,
    ev: &mut UnifiedRowEvents<'_>,
) {
    let pal = layout.pal;
    let pane_cfg = layout.pane_cfg;
    let modal_open = crate::theme::background_blocked_by_modal(ui);
    let is_editing_this = !row.is_continuation
        && row
            .editable_right_line
            .zip(ev.editing_state.as_ref().map(|(l, _)| *l))
            .is_some_and(|(a, b)| a == b);

    let row_w = if pane_cfg.soft_wrap && !is_editing_this {
        layout.min_row_w
    } else {
        let text_w = (visual_line_width(row.seg_text, TAB_WIDTH) as f32 + 4.0) * layout.char_w;
        (layout.gutter_w + 10.0 + text_w).max(layout.min_row_w)
    };

    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(row_w, layout.line_height),
        if row.editable_right_line.is_some() && !is_editing_this {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let painter = ui.painter();

    // Gutter background
    let g_rect = Rect::from_min_size(rect.min, Vec2::new(layout.gutter_w, layout.line_height));
    painter.rect_filled(g_rect, 0.0, pal.gutter_bg);

    // Code area background
    let code_rect = Rect::from_min_max(Pos2::new(g_rect.max.x, rect.min.y), rect.max);
    if let Some(bg) = row.row_bg {
        painter.rect_filled(code_rect, 0.0, bg);
    } else if row.editable_right_line.is_some() && resp.hovered() && !is_editing_this {
        painter.rect_filled(code_rect, 0.0, pal.caret_row_bg);
    }

    // Dual line numbers (`old | new`)
    if pane_cfg.show_line_numbers {
        if !row.is_continuation {
            if let Some(ol) = row.old_ln {
                painter.text(
                    Pos2::new(rect.min.x + layout.num_col_w - 6.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    format!("{}", ol + 1),
                    layout.num_font.clone(),
                    pal.line_num,
                );
            }
            if let Some(nl) = row.new_ln {
                painter.text(
                    Pos2::new(rect.min.x + layout.num_col_w * 2.0 - 6.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    format!("{}", nl + 1),
                    layout.num_font.clone(),
                    pal.line_num,
                );
            }
        }
        painter.line_segment(
            [
                Pos2::new(rect.min.x + layout.num_col_w - 0.5, rect.min.y),
                Pos2::new(rect.min.x + layout.num_col_w - 0.5, rect.max.y),
            ],
            Stroke::new(1.0_f32, pal.gutter_border.gamma_multiply(0.45)),
        );
    }

    // Optional hunk apply arrow (`⇥` / `⇤`) + sign column (`+` / `-` / ` `)
    let action_x = rect.min.x + layout.num_col_w * 2.0;
    if !row.is_continuation {
        if let Some((h_idx, left_to_right)) = row.hunk_apply_btn {
            let b_sz = (layout.line_height - 3.0).clamp(14.0, 18.0);
            let br = Rect::from_min_size(
                Pos2::new(
                    action_x + (layout.action_col_w - b_sz) * 0.5,
                    rect.center().y - b_sz * 0.5,
                ),
                Vec2::splat(b_sz),
            );
            let append_mod_lbl = if cfg!(target_os = "macos") {
                "Cmd"
            } else {
                "Ctrl"
            };
            let tip = if left_to_right {
                format!("Apply Left -> Right ({append_mod_lbl}+Click to append)")
            } else {
                format!("Apply Right -> Left ({append_mod_lbl}+Click to append)")
            };
            let b_resp = ui
                .interact(
                    br,
                    ui.scope_id().with((
                        "uni_apply",
                        layout.group_id,
                        layout.tab_id,
                        h_idx,
                        left_to_right,
                    )),
                    Sense::click(),
                )
                .on_hover_text(tip);
            let b_bg = if b_resp.hovered() {
                pal.button_primary_hover_bg()
            } else {
                pal.button_primary_bg
            };
            painter.rect_filled(br, 2.0, b_bg);
            paint_apply_arrow(
                painter,
                br.center(),
                b_sz * 0.85,
                left_to_right,
                ThemePalette::contrast_fg_on(b_bg),
            );
            if !modal_open && b_resp.clicked() {
                *ev.apply_action = Some((h_idx, left_to_right));
                *ev.clicked_focus = true;
            }
        }
        let sign_x = action_x + layout.action_col_w;
        if row.sign != ' ' {
            painter.text(
                Pos2::new(sign_x + layout.sign_col_w * 0.5, rect.center().y),
                egui::Align2::CENTER_CENTER,
                row.sign.to_string(),
                layout.font_id.clone(),
                row.sign_col,
            );
        }
    }

    // Gutter right hairline
    painter.line_segment(
        [
            Pos2::new(g_rect.max.x - 0.5, rect.min.y),
            Pos2::new(g_rect.max.x - 0.5, rect.max.y),
        ],
        Stroke::new(1.0_f32, pal.gutter_border),
    );

    let ppp = ui.ctx().pixels_per_point().max(1.0);
    let code_x = ((g_rect.max.x + 8.0) * ppp).round() / ppp;

    if is_editing_this {
        if let Some((edit_r, ref mut edit_buf)) = ev.editing_state {
            let edit_rect = Rect::from_min_max(
                Pos2::new(code_x - 2.0, rect.min.y),
                Pos2::new((rect.max.x - 6.0).max(code_x + 120.0), rect.max.y),
            );
            if layout.is_focused && !modal_open {
                let rad = f32::from(pal.control_radius).min(4.0);
                let te_id =
                    ui.scope_id()
                        .with(("uni_edit", layout.group_id, layout.tab_id, *edit_r));
                let focused = ui.ctx().memory(|m| m.has_focus(te_id));
                let stroke_col = if focused {
                    pal.tab_underline
                } else {
                    pal.border_control
                };
                painter.rect_filled(edit_rect, rad, pal.surface_raised);
                painter.rect_stroke(
                    edit_rect,
                    rad,
                    Stroke::new(1.0_f32, stroke_col),
                    egui::StrokeKind::Inside,
                );
                let text_rect = edit_rect.shrink2(Vec2::new(4.0, 0.0));
                let font_row_h = ui.fonts_mut(|f| f.row_height(layout.font_id));
                let v_slack = ((font_row_h - text_rect.height()) * 0.5).max(0.0).ceil();
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(text_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                child.set_clip_rect(
                    edit_rect
                        .expand2(Vec2::new(0.0, v_slack))
                        .intersect(ui.clip_rect()),
                );
                child.spacing_mut().interact_size.y = text_rect.height();
                let te_resp = child.add_sized(
                    text_rect.size(),
                    egui::TextEdit::singleline(edit_buf)
                        .id(te_id)
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::ZERO)
                        .align(egui::Align2::LEFT_CENTER)
                        .font(layout.font_id.clone())
                        .desired_width(text_rect.width()),
                );
                if !te_resp.has_focus() && !te_resp.lost_focus() {
                    te_resp.request_focus();
                }
                let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
                let esc_pressed = ui.input(|i| i.key_pressed(Key::Escape));
                if esc_pressed {
                    *ev.cancel_edit = true;
                } else if enter_pressed || te_resp.lost_focus() {
                    *ev.commit_edit = Some((*edit_r, edit_buf.clone()));
                }
            } else {
                // Keep the live inline draft visible without stealing focus from foreground
                // modals or reacting to modal Escape/Enter key presses.
                let rad = f32::from(pal.control_radius).min(4.0);
                painter.rect_filled(edit_rect, rad, pal.surface_raised);
                painter.rect_stroke(
                    edit_rect,
                    rad,
                    Stroke::new(1.0_f32, pal.border_control),
                    egui::StrokeKind::Inside,
                );
                let font_row_h = ui.fonts_mut(|f| f.row_height(layout.font_id));
                let v_slack = ((font_row_h - edit_rect.height()) * 0.5).max(0.0).ceil();
                let text_clip = edit_rect
                    .shrink2(Vec2::new(4.0, 0.0))
                    .expand2(Vec2::new(0.0, v_slack))
                    .intersect(ui.clip_rect());
                painter.with_clip_rect(text_clip).text(
                    Pos2::new(edit_rect.min.x + 4.0, edit_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    edit_buf.as_str(),
                    layout.font_id.clone(),
                    pal.text_primary,
                );
            }
        }
        return;
    }

    // Intra-line word/char highlight spans (segment-clipped & visual-column aware)
    if let Some((hl_col, spans)) = row.inline_hl {
        for sp in spans {
            let a = sp.start_char.max(row.seg_start_char);
            let b = sp.end_char.max(sp.start_char + 1).min(row.seg_end_char);
            if a < b {
                let x0 = code_x
                    + char_col_to_visual_col(row.seg_text, a - row.seg_start_char, TAB_WIDTH)
                        as f32
                        * layout.char_w;
                let x1 = code_x
                    + char_col_to_visual_col(row.seg_text, b - row.seg_start_char, TAB_WIDTH)
                        as f32
                        * layout.char_w;
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(x0, rect.min.y),
                        Pos2::new(x1.max(x0 + 2.0), rect.max.y),
                    ),
                    1.0,
                    hl_col,
                );
            }
        }
    }

    let line_style = LinePaintStyle {
        theme: pal.resolved_theme,
        font: layout.font_id,
        char_w: layout.char_w,
        tab_width: TAB_WIDTH,
        show_whitespaces: pane_cfg.show_whitespaces,
        pal,
    };
    paint_highlighted_line_segment(
        painter,
        row.seg_text,
        row.seg_start_char,
        row.syntax_spans,
        Pos2::new(code_x, rect.min.y + layout.text_y_off),
        &line_style,
    );

    if let Some(r_idx) = row.editable_right_line {
        if !modal_open && resp.clicked() {
            *ev.start_edit = Some((r_idx, row.full_text.to_string()));
            *ev.clicked_focus = true;
        }
    }
}

fn paint_collapsed_banner(
    ui: &mut egui::Ui,
    layout: &UnifiedRowLayout<'_>,
    hidden_count: usize,
) -> bool {
    let pal = layout.pal;
    let (br, b_resp) = ui.allocate_exact_size(
        Vec2::new(layout.min_row_w, layout.line_height),
        Sense::click(),
    );
    let b_resp = b_resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Click to expand unchanged lines");
    let fill = if b_resp.hovered() {
        pal.stripe_hover
    } else {
        pal.chrome_bg
    };
    ui.painter().rect_filled(br, 0.0, fill);
    ui.painter().line_segment(
        [
            Pos2::new(br.min.x, br.min.y + 0.5),
            Pos2::new(br.max.x, br.min.y + 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );
    ui.painter().line_segment(
        [
            Pos2::new(br.min.x, br.max.y - 0.5),
            Pos2::new(br.max.x, br.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );
    ui.painter().text(
        Pos2::new(br.min.x + layout.gutter_w + 12.0, br.center().y),
        egui::Align2::LEFT_CENTER,
        format!("... {hidden_count} unchanged lines (click to expand) ..."),
        FontId::proportional(pal.m.font_xs),
        if b_resp.hovered() {
            pal.text_bright
        } else {
            pal.text_accent
        },
    );
    !crate::theme::background_blocked_by_modal(ui) && b_resp.clicked()
}

struct SegmentSlice {
    seg_index: usize,
    start_char: usize,
    end_char: usize,
    start_byte: usize,
    end_byte: usize,
}

impl DiffTabState {
    pub(super) fn show_unified_viewer(
        &mut self,
        ui: &mut egui::Ui,
        view: &UnifiedViewerCtx<'_>,
        out: &mut DiffTabOutput,
    ) {
        let pal = view.pal;
        let pane_cfg = view.pane_cfg;
        let header_h = (25.0 * pal.m.scale).round();
        let hdr_rect = Rect::from_min_size(
            view.body_rect.min,
            Vec2::new(view.body_rect.width(), header_h),
        );
        let scroll_rect = Rect::from_min_max(
            Pos2::new(view.body_rect.min.x, hdr_rect.max.y),
            view.body_rect.max,
        );

        // Unified header bar
        ui.painter().rect_filled(hdr_rect, 0.0, pal.panel_bg);
        let mode_note = if view.eff_right_edit {
            "  •  Click any working line to edit inline"
        } else {
            "  (Read-Only)"
        };
        let hdr_text = format!("{}  →  {}{mode_note}", self.left_label, self.right_label);
        ui.painter()
            .with_clip_rect(hdr_rect.intersect(ui.clip_rect()))
            .text(
                Pos2::new(hdr_rect.min.x + 10.0, hdr_rect.center().y),
                egui::Align2::LEFT_CENTER,
                hdr_text,
                FontId::proportional(pal.m.font_sm),
                if view.eff_right_edit {
                    pal.text_accent
                } else {
                    pal.text_muted
                },
            );
        ui.painter().line_segment(
            [
                Pos2::new(hdr_rect.min.x, hdr_rect.max.y - 0.5),
                Pos2::new(hdr_rect.max.x, hdr_rect.max.y - 0.5),
            ],
            Stroke::new(1.0_f32, pal.border_dark),
        );

        ui.painter().rect_filled(scroll_rect, 0.0, pal.editor_bg);
        let mut uni_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(scroll_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        uni_ui.set_clip_rect(scroll_rect.intersect(ui.clip_rect()));
        // Must be set before ScrollArea::show_rows so row stride equals view.line_height exactly.
        uni_ui.spacing_mut().item_spacing.y = 0.0;

        let font_id = FontId::monospace(pane_cfg.font_size);
        let char_w = editor_char_width(&uni_ui, &font_id);
        let text_y_off = editor_text_y_offset(&uni_ui, &font_id, view.line_height);
        let num_font = FontId::monospace((pane_cfg.font_size - 1.0).max(9.0));
        let num_col_w = if pane_cfg.show_line_numbers {
            (4.6 * char_w + 10.0).round()
        } else {
            0.0
        };
        let action_col_w = (22.0 * pal.m.scale).round().max(20.0);
        let sign_col_w = (16.0 * pal.m.scale).round().max(14.0);
        let gutter_w = num_col_w * 2.0 + action_col_w + sign_col_w;
        let min_row_w = (scroll_rect.width() - 4.0).max(gutter_w + 180.0);

        let row_layout = UnifiedRowLayout {
            group_id: view.group_id,
            tab_id: view.tab_id,
            is_focused: view.is_focused,
            pane_cfg,
            pal,
            font_id: &font_id,
            num_font: &num_font,
            char_w,
            num_col_w,
            action_col_w,
            sign_col_w,
            gutter_w,
            min_row_w,
            line_height: view.line_height,
            text_y_off,
        };

        // Ensure cached logical unified rows (and wrapped visual rows when soft_wrap is enabled)
        self.unified_rows_cache.ensure(
            &self.cached_diff,
            self.diff_version,
            self.collapse_unchanged,
            &self.expanded_unified_hunks,
        );
        let editing_right_line = self.editing_unified_line.as_ref().map(|(l, _)| *l);
        if pane_cfg.soft_wrap {
            let code_avail_w = (min_row_w - gutter_w - 16.0).max(char_w * 12.0);
            let wrap_cols = (code_avail_w / char_w).floor().max(12.0) as usize;
            self.unified_wrap_cache.ensure(
                &self.unified_rows_cache,
                &self.left_buf,
                &self.right_buf,
                wrap_cols,
                TAB_WIDTH,
                editing_right_line,
            );
        }

        let total_visual_rows = if pane_cfg.soft_wrap {
            self.unified_wrap_cache.visual_rows.len()
        } else {
            self.unified_rows_cache.rows.len()
        };

        let scroll_target_hunk = self.unified_scroll_to_hunk.take();
        let target_scroll_y = scroll_target_hunk.and_then(|h_idx| {
            let logical_row = self.unified_rows_cache.first_row_for_hunk(h_idx)?;
            let vis_row = if pane_cfg.soft_wrap {
                self.unified_wrap_cache
                    .first_visual_row_for_logical(logical_row)?
            } else {
                logical_row
            };
            Some((vis_row as f32 * view.line_height - scroll_rect.height() * 0.4).max(0.0))
        });

        let append_mod =
            ui.input(|i| i.modifiers.command || i.modifiers.ctrl || i.modifiers.mac_cmd);
        let mut apply_action: Option<(usize, bool)> = None;
        let mut expand_hunk: Option<usize> = None;
        let mut start_edit_line: Option<(usize, String)> = None;
        let mut commit_edit_line: Option<(usize, String)> = None;
        let mut cancel_edit = false;

        let mut scroll_area = egui::ScrollArea::both()
            .id_salt(("unified_diff_scroll", view.group_id, view.tab_id))
            .auto_shrink([false, false])
            .max_height(scroll_rect.height().max(40.0));
        if let Some(y) = target_scroll_y {
            scroll_area = scroll_area.vertical_scroll_offset(y);
        }

        let left_buf = &self.left_buf;
        let right_buf = &self.right_buf;
        let left_inline_map = &self.overlay_cache.left.inline_spans;
        let right_inline_map = &self.overlay_cache.right.inline_spans;
        let logical_rows = &self.unified_rows_cache.rows;
        let wrapped_rows = &self.unified_wrap_cache.visual_rows;

        let scroll_resp = scroll_area.show_rows(
            &mut uni_ui,
            view.line_height,
            total_visual_rows,
            |ui, row_range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut row_events = UnifiedRowEvents {
                    editing_state: &mut self.editing_unified_line,
                    clicked_focus: &mut out.clicked_focus,
                    apply_action: &mut apply_action,
                    start_edit: &mut start_edit_line,
                    commit_edit: &mut commit_edit_line,
                    cancel_edit: &mut cancel_edit,
                };

                for vis_idx in row_range {
                    let (logical_idx, seg_opt) = if pane_cfg.soft_wrap {
                        let Some(wr) = wrapped_rows.get(vis_idx) else {
                            continue;
                        };
                        (
                            wr.logical_idx,
                            Some(SegmentSlice {
                                seg_index: wr.seg_index,
                                start_char: wr.start_char,
                                end_char: wr.end_char,
                                start_byte: wr.start_byte,
                                end_byte: wr.end_byte,
                            }),
                        )
                    } else {
                        (vis_idx, None)
                    };

                    let Some(&kind) = logical_rows.get(logical_idx) else {
                        continue;
                    };

                    match kind {
                        UnifiedRowKind::CollapsedBanner {
                            hunk_idx,
                            hidden_count,
                        } => {
                            if paint_collapsed_banner(ui, &row_layout, hidden_count) {
                                expand_hunk = Some(hunk_idx);
                            }
                        }
                        UnifiedRowKind::Unchanged {
                            left_line,
                            right_line,
                        } => {
                            let full = unified_unchanged_line_cow(
                                left_buf, right_buf, left_line, right_line,
                            );
                            let spans = view
                                .r_snap
                                .lines
                                .get(right_line)
                                .map_or(&[][..], |s| s.as_slice());
                            paint_logical_code_row(
                                ui,
                                &row_layout,
                                &full,
                                seg_opt.as_ref(),
                                CodeRowMeta {
                                    old_ln: Some(left_line),
                                    new_ln: Some(right_line),
                                    sign: ' ',
                                    sign_col: pal.text_muted,
                                    row_bg: None,
                                    inline_hl: None,
                                    syntax_spans: spans,
                                    hunk_apply_btn: None,
                                    editable_right_line: view.eff_right_edit.then_some(right_line),
                                },
                                &mut row_events,
                            );
                        }
                        UnifiedRowKind::Removed {
                            hunk_idx,
                            left_line,
                            is_first_in_hunk,
                        } => {
                            let full = safe_line_cow_no_nl(left_buf, left_line);
                            let spans = view
                                .l_snap
                                .lines
                                .get(left_line)
                                .map_or(&[][..], |s| s.as_slice());
                            let inline_hl = if view.show_highlights {
                                left_inline_map
                                    .get(&left_line)
                                    .map(|(c, s)| (*c, s.as_slice()))
                            } else {
                                None
                            };
                            let btn = hunk_apply_button_for_row(
                                hunk_idx,
                                is_first_in_hunk,
                                view.eff_left_edit,
                                view.eff_right_edit,
                            );
                            paint_logical_code_row(
                                ui,
                                &row_layout,
                                &full,
                                seg_opt.as_ref(),
                                CodeRowMeta {
                                    old_ln: Some(left_line),
                                    new_ln: None,
                                    sign: '-',
                                    sign_col: pal.error_color,
                                    row_bg: view.show_highlights.then_some(pal.diff_del_bg),
                                    inline_hl,
                                    syntax_spans: spans,
                                    hunk_apply_btn: btn,
                                    editable_right_line: None,
                                },
                                &mut row_events,
                            );
                        }
                        UnifiedRowKind::Added {
                            hunk_idx,
                            right_line,
                            is_first_in_hunk,
                        } => {
                            let full = safe_line_cow_no_nl(right_buf, right_line);
                            let spans = view
                                .r_snap
                                .lines
                                .get(right_line)
                                .map_or(&[][..], |s| s.as_slice());
                            let inline_hl = if view.show_highlights {
                                right_inline_map
                                    .get(&right_line)
                                    .map(|(c, s)| (*c, s.as_slice()))
                            } else {
                                None
                            };
                            let btn = hunk_apply_button_for_row(
                                hunk_idx,
                                is_first_in_hunk,
                                view.eff_left_edit,
                                view.eff_right_edit,
                            );
                            paint_logical_code_row(
                                ui,
                                &row_layout,
                                &full,
                                seg_opt.as_ref(),
                                CodeRowMeta {
                                    old_ln: None,
                                    new_ln: Some(right_line),
                                    sign: '+',
                                    sign_col: pal.vcs_added,
                                    row_bg: view.show_highlights.then_some(pal.diff_add_bg),
                                    inline_hl,
                                    syntax_spans: spans,
                                    hunk_apply_btn: btn,
                                    editable_right_line: view.eff_right_edit.then_some(right_line),
                                },
                                &mut row_events,
                            );
                        }
                    }
                }
            },
        );

        if let Some(h_idx) = expand_hunk {
            self.clear_same_frame_inline_commit();
            self.expanded_unified_hunks.insert(h_idx);
            out.clicked_focus = true;
            ui.ctx().request_repaint();
        }
        let cur_frame_nr = ui.ctx().cumulative_pass_nr();
        if cancel_edit {
            self.editing_unified_line = None;
            ui.ctx().request_repaint();
        } else if let Some((r_idx, new_txt)) = commit_edit_line {
            self.active_pane_right = true;
            self.editing_unified_line = Some((r_idx, new_txt));
            self.commit_unified_inline_edit_with_frame(Some(cur_frame_nr));
            ui.ctx().request_repaint();
            if let Some((next_idx, next_txt)) = start_edit_line {
                self.editing_unified_line = Some((next_idx, next_txt));
                out.clicked_focus = true;
            }
        } else if let Some((r_idx, txt)) = start_edit_line {
            self.active_pane_right = true;
            self.commit_unified_inline_edit_with_frame(Some(cur_frame_nr));
            self.editing_unified_line = Some((r_idx, txt));
            out.clicked_focus = true;
            ui.ctx().request_repaint();
        }

        if let Some((h_idx, left_to_right)) = apply_action {
            out.clicked_focus = true;
            if self.apply_hunk(h_idx, left_to_right, append_mod) {
                ui.ctx().request_repaint();
            }
        }

        if !crate::theme::background_blocked_by_modal(ui) {
            let press_pos = ui.input(|i| {
                i.pointer
                    .any_pressed()
                    .then(|| i.pointer.interact_pos())
                    .flatten()
            });
            if press_pos.is_some_and(|pos| {
                scroll_resp.inner_rect.contains(pos)
                    && ui
                        .ctx()
                        .layer_id_at(pos)
                        .is_none_or(|layer| layer == ui.layer_id())
            }) {
                out.clicked_focus = true;
            }
        }
    }
}

struct CodeRowMeta<'a> {
    old_ln: Option<usize>,
    new_ln: Option<usize>,
    sign: char,
    sign_col: Color32,
    row_bg: Option<Color32>,
    inline_hl: Option<(Color32, &'a [InlineSpan])>,
    syntax_spans: &'a [crag_syntax::HighlightSpan],
    hunk_apply_btn: Option<(usize, bool)>,
    editable_right_line: Option<usize>,
}

fn hunk_apply_button_for_row(
    hunk_idx: usize,
    is_first_in_hunk: bool,
    eff_left_edit: bool,
    eff_right_edit: bool,
) -> Option<(usize, bool)> {
    if !is_first_in_hunk {
        return None;
    }
    if eff_right_edit {
        Some((hunk_idx, true))
    } else if eff_left_edit {
        Some((hunk_idx, false))
    } else {
        None
    }
}

fn paint_logical_code_row(
    ui: &mut egui::Ui,
    layout: &UnifiedRowLayout<'_>,
    full_text: &str,
    seg_opt: Option<&SegmentSlice>,
    meta: CodeRowMeta<'_>,
    ev: &mut UnifiedRowEvents<'_>,
) {
    let (seg_text, seg_start_char, seg_end_char, is_continuation) = match seg_opt {
        Some(seg) => {
            let sb = seg.start_byte.min(full_text.len());
            let eb = seg.end_byte.min(full_text.len()).max(sb);
            (
                &full_text[sb..eb],
                seg.start_char,
                seg.end_char,
                seg.seg_index > 0,
            )
        }
        None => (full_text, 0, usize::MAX, false),
    };
    paint_unified_visual_row(
        ui,
        layout,
        &UnifiedVisualRowData {
            old_ln: meta.old_ln,
            new_ln: meta.new_ln,
            sign: meta.sign,
            sign_col: meta.sign_col,
            row_bg: meta.row_bg,
            inline_hl: meta.inline_hl,
            full_text,
            seg_text,
            seg_start_char,
            seg_end_char,
            is_continuation,
            syntax_spans: meta.syntax_spans,
            hunk_apply_btn: meta.hunk_apply_btn,
            editable_right_line: meta.editable_right_line,
        },
        ev,
    );
}
