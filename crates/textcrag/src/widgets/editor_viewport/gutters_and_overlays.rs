//! Editor viewport gutters, word-occurrence highlights,
//! right-gutter overview/scrollbar stripes, and inline VCS popup.

use super::layout::{
    bucket_scrollbar_match_ys, find_fold_at, find_gutter_hunk_for_line, VisibleLines,
};
use super::{EditorViewState, EditorViewportContext, EditorViewportOutcome};
use crate::theme::compact_button;
use crate::widgets::icons::{icon_button, UiIcon};
use crate::widgets::menu_and_bars::{menu_row, menu_separator};
use crag_core::{byte_offset_to_visual_col, ActionId, KeymapRegistry};
use crag_syntax::FoldRegion;
use crag_vcs::HunkKind;
use egui::{Color32, FontId, Pos2, Rect, Sense, Stroke, Ui};
use std::collections::{BTreeSet, HashSet};

pub(super) struct WordOccurrenceCtx<'a> {
    pub(super) painter: &'a egui::Painter,
    pub(super) line: &'a str,
    pub(super) seg_start_byte: usize,
    pub(super) seg_end_byte: usize,
    pub(super) tab_width: usize,
    pub(super) x_origin: f32,
    pub(super) y: f32,
    pub(super) char_w: f32,
    pub(super) line_h: f32,
}

pub(super) fn paint_word_occurrences(ctx: &WordOccurrenceCtx<'_>, word: &str, fill: Color32) {
    if word.is_empty() {
        return;
    }
    let line = ctx.line;
    let seg_start = ctx.seg_start_byte.min(line.len());
    let seg_end = ctx.seg_end_byte.min(line.len());
    if seg_start >= seg_end {
        return;
    }
    let seg = &line[seg_start..seg_end];
    let mut offset = 0usize;
    while let Some(pos) = line[offset..].find(word) {
        let abs = offset + pos;
        let before_ok = abs == 0
            || !line[..abs]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        let after_idx = abs + word.len();
        let after_ok = after_idx >= line.len()
            || !line[after_idx..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if before_ok && after_ok {
            let clip_s = abs.max(seg_start);
            let clip_e = after_idx.min(seg_end);
            if clip_e > clip_s {
                let v0 = byte_offset_to_visual_col(seg, clip_s - seg_start, ctx.tab_width);
                let v1 = byte_offset_to_visual_col(seg, clip_e - seg_start, ctx.tab_width);
                let x0 = ctx.x_origin + v0 as f32 * ctx.char_w;
                let w = v1.saturating_sub(v0).max(1) as f32 * ctx.char_w;
                ctx.painter.rect_filled(
                    Rect::from_min_size(Pos2::new(x0, ctx.y), egui::vec2(w, ctx.line_h)),
                    1.0,
                    fill,
                );
            }
        }
        offset = abs + word.len();
    }
}

pub(super) struct LeftGutterLayout {
    pub(super) full_rect: Rect,
    pub(super) gutter_rect: Rect,
    pub(super) text_rect: Rect,
    pub(super) blame_width: f32,
    pub(super) line_num_w: f32,
    pub(super) line_num_right_pad: f32,
    pub(super) line_height: f32,
    pub(super) font_size: f32,
    pub(super) total_lines: usize,
    pub(super) primary_line: usize,
}

pub(super) struct LeftGutterRowCtx<'a> {
    pub(super) layout: &'a LeftGutterLayout,
    pub(super) painter: &'a egui::Painter,
    pub(super) custom_folds: &'a [FoldRegion],
    pub(super) bookmarks: &'a BTreeSet<usize>,
    pub(super) ctx_data: &'a EditorViewportContext<'a>,
}

pub(super) struct LeftGutterMut<'a> {
    pub(super) collapsed_folds: &'a mut HashSet<usize>,
    pub(super) active_vcs_popup_hunk: &'a mut Option<usize>,
}

pub(super) struct LeftGutterRowPos {
    pub(super) line_idx: usize,
    pub(super) seg_index: usize,
    pub(super) is_continuation: bool,
    pub(super) y: f32,
}

pub(super) fn format_bookmark_tooltip(is_bookmarked: bool, keymap: &KeymapRegistry) -> String {
    let base = if is_bookmarked {
        "Remove bookmark"
    } else {
        "Toggle bookmark"
    };
    let sc = keymap.shortcut_label(ActionId::ToggleBookmark);
    if sc.is_empty() {
        base.to_owned()
    } else {
        format!("{base} ({sc})")
    }
}

pub(super) fn paint_left_gutter_row(
    ui: &mut Ui,
    id_salt: &(impl std::hash::Hash + std::fmt::Debug),
    pos: LeftGutterRowPos,
    row_ctx: &LeftGutterRowCtx<'_>,
    view: &mut LeftGutterMut<'_>,
    outcome: &mut EditorViewportOutcome,
) {
    let line_idx = pos.line_idx;
    let y = pos.y;
    let layout = row_ctx.layout;
    let painter = row_ctx.painter;
    let ctx_data = row_ctx.ctx_data;
    let pal = ctx_data.pal;
    let cfg = ctx_data.cfg;
    let full_rect = layout.full_rect;
    let gutter_rect = layout.gutter_rect;
    let text_rect = layout.text_rect;
    let blame_width = layout.blame_width;
    let line_num_w = layout.line_num_w;
    let line_num_right_pad = layout.line_num_right_pad;
    let line_height = layout.line_height;
    let font_size = layout.font_size;
    let total_lines = layout.total_lines;
    let primary_line = layout.primary_line;

    // a) Optional Git Blame column (first wrapped row only)
    if !pos.is_continuation && blame_width > 0.0 {
        if let Some(bl) = ctx_data.blame_lines.get(line_idx) {
            let blame_rect = Rect::from_min_size(
                Pos2::new(full_rect.min.x + 2.0, y),
                egui::vec2(blame_width - 4.0, line_height),
            );
            let is_committed = !bl.oid.is_empty();
            let mut b_resp = ui.interact(
                blame_rect,
                ui.scope_id().with((id_salt, "blame", line_idx)),
                Sense::CLICK,
            );
            if is_committed {
                b_resp = b_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
            if b_resp.hovered() {
                painter.rect_filled(blame_rect, 0.0, pal.stripe_hover);
            }
            let blame_label = if bl.date_str.is_empty() {
                bl.author.clone()
            } else {
                format!("{}  {}", bl.date_str, bl.author)
            };
            painter
                .with_clip_rect(blame_rect.intersect(gutter_rect))
                .text(
                    Pos2::new(blame_rect.min.x + 4.0, y + line_height * 0.5),
                    egui::Align2::LEFT_CENTER,
                    blame_label,
                    FontId::proportional(pal.m.font_xs),
                    if b_resp.hovered() {
                        pal.text_primary
                    } else {
                        pal.text_muted
                    },
                );
            painter.line_segment(
                [
                    Pos2::new(full_rect.min.x + blame_width - 0.5, y),
                    Pos2::new(full_rect.min.x + blame_width - 0.5, y + line_height),
                ],
                Stroke::new(1.0_f32, pal.gutter_border.gamma_multiply(0.5)),
            );
            let modal_open = crate::theme::background_blocked_by_modal(ui);
            if !modal_open && is_committed && b_resp.clicked() {
                outcome.jump_to_commit_oid = Some(bl.oid.clone());
            }
            let hover_text = if is_committed {
                format!(
                    "{} — {} ({})\n{}",
                    bl.short_oid, bl.author, bl.date_str, bl.summary
                )
            } else {
                format!("{}\nUncommitted working-tree line", bl.author)
            };
            let b_resp = b_resp.on_hover_text(hover_text);
            b_resp.context_menu(|ui| {
                if modal_open {
                    ui.close();
                    return;
                }
                if is_committed {
                    if menu_row(ui, None, "Show Commit in Git Log", "", pal) {
                        outcome.jump_to_commit_oid = Some(bl.oid.clone());
                        ui.close();
                    }
                    menu_separator(ui, pal);
                    if menu_row(ui, None, "Copy Commit Hash", "", pal) {
                        outcome.copy_text_with_status = Some((
                            bl.oid.clone(),
                            format!("Copied commit hash {}", bl.short_oid),
                        ));
                        ui.close();
                    }
                    if menu_row(ui, None, "Copy Short Hash", "", pal) {
                        outcome.copy_text_with_status = Some((
                            bl.short_oid.clone(),
                            format!("Copied short hash {}", bl.short_oid),
                        ));
                        ui.close();
                    }
                    if menu_row(ui, None, "Copy Commit Summary", "", pal) {
                        outcome.copy_text_with_status =
                            Some((bl.summary.clone(), "Copied commit summary".to_string()));
                        ui.close();
                    }
                    menu_separator(ui, pal);
                }
                let blame_sc = ctx_data.keymap.shortcut_label(ActionId::GitShowBlame);
                if menu_row(ui, None, "Hide Blame", &blame_sc, pal) {
                    outcome.dispatched_actions.push(ActionId::GitShowBlame);
                    ui.close();
                }
            });
        }
    } else if pos.is_continuation && blame_width > 0.0 {
        painter.line_segment(
            [
                Pos2::new(full_rect.min.x + blame_width - 0.5, y),
                Pos2::new(full_rect.min.x + blame_width - 0.5, y + line_height),
            ],
            Stroke::new(1.0_f32, pal.gutter_border.gamma_multiply(0.5)),
        );
    }

    // b) Bookmark ribbon pennant (left edge of line-number column) & Line number
    let is_bookmarked =
        !pos.is_continuation && !ctx_data.compact_embed && row_ctx.bookmarks.contains(&line_idx);
    if !pos.is_continuation && !ctx_data.compact_embed {
        let bm_w = (10.0 * pal.m.scale).round().max(9.0);
        let bm_rect = Rect::from_min_size(
            Pos2::new(full_rect.min.x + blame_width + 1.0, y),
            egui::vec2(bm_w, line_height),
        );
        let bm_resp = ui
            .interact(
                bm_rect,
                ui.scope_id().with((id_salt, "bookmark", line_idx)),
                Sense::CLICK,
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if !crate::theme::background_blocked_by_modal(ui) && bm_resp.clicked() {
            outcome.toggle_bookmark_line = Some(line_idx);
        }
        if is_bookmarked || bm_resp.hovered() {
            let rib_w = (7.0 * pal.m.scale).round().max(6.0);
            let rib_h = (10.0 * pal.m.scale).round().min(line_height - 4.0).max(8.0);
            let x0 = (full_rect.min.x + blame_width + 2.0).round();
            let x1 = x0 + rib_w;
            let cx = f32::midpoint(x0, x1);
            let y0 = (y + (line_height - rib_h) * 0.5).round();
            let y1 = y0 + rib_h;
            let y_mid = (y0 + rib_h * 0.65).round();
            let col = if is_bookmarked {
                pal.tab_underline
            } else {
                pal.tab_underline.gamma_multiply(0.35)
            };
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y_mid)),
                0.5,
                col,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(x0, y_mid),
                    Pos2::new(cx, y_mid),
                    Pos2::new(x0, y1),
                ],
                col,
                Stroke::NONE,
            ));
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(cx, y_mid),
                    Pos2::new(x1, y_mid),
                    Pos2::new(x1, y1),
                ],
                col,
                Stroke::NONE,
            ));
        }
        if bm_resp.hovered() {
            bm_resp.on_hover_text(format_bookmark_tooltip(is_bookmarked, ctx_data.keymap));
        }
    }

    if !pos.is_continuation && cfg.show_line_numbers {
        let num_str = format!("{}", line_idx + 1);
        let num_col = if is_bookmarked {
            pal.tab_underline
        } else if line_idx == primary_line {
            pal.line_num_active
        } else {
            pal.line_num
        };
        painter.text(
            Pos2::new(
                full_rect.min.x + blame_width + line_num_w - line_num_right_pad,
                y + line_height * 0.5,
            ),
            egui::Align2::RIGHT_CENTER,
            num_str,
            FontId::monospace((font_size - 1.0).max(9.0)),
            num_col,
        );
    }

    // c) Fold `+`/`-` Square Toggle (first wrapped row only)
    if !pos.is_continuation
        && (!ctx_data.compact_embed || !row_ctx.custom_folds.is_empty())
        && find_fold_at(&ctx_data.snap.folds, row_ctx.custom_folds, line_idx).is_some()
    {
        let box_sz = (((11.0 * pal.m.scale).round() as i32 | 1) as f32).clamp(11.0, 15.0);
        let right_margin = if ctx_data.compact_embed {
            (3.0 * pal.m.scale).round()
        } else {
            (10.0 * pal.m.scale).round()
        };
        let fold_x = (text_rect.min.x - right_margin - box_sz).round();
        let f_rect = Rect::from_min_size(
            Pos2::new(fold_x, (y + (line_height - box_sz) * 0.5).round()),
            egui::vec2(box_sz, box_sz),
        );
        let is_collapsed = view.collapsed_folds.contains(&line_idx);
        let f_resp = ui
            .interact(
                f_rect,
                ui.scope_id().with((id_salt, "fold", line_idx)),
                Sense::CLICK,
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let fill = if f_resp.hovered() {
            pal.stripe_hover
        } else {
            pal.gutter_bg
        };
        let border = if f_resp.hovered() {
            pal.line_num_active
        } else {
            pal.line_num
        };
        painter.rect_filled(f_rect, 1.0, fill);
        painter.rect_stroke(
            f_rect,
            1.0,
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );
        let c = f_rect.center();
        let arm = (box_sz * 0.26).round().max(2.5);
        let st = Stroke::new(1.2_f32, pal.line_num_active);
        painter.line_segment([Pos2::new(c.x - arm, c.y), Pos2::new(c.x + arm, c.y)], st);
        if is_collapsed {
            painter.line_segment([Pos2::new(c.x, c.y - arm), Pos2::new(c.x, c.y + arm)], st);
        }
        if !crate::theme::background_blocked_by_modal(ui) && f_resp.clicked() {
            if is_collapsed {
                view.collapsed_folds.remove(&line_idx);
            } else {
                view.collapsed_folds.insert(line_idx);
            }
        }
    }

    // e) Gutter VCS Change Markers (O(log H) binary search, continuous bar on wrapped continuation rows)
    if !ctx_data.compact_embed {
        if let Some(hunk) = find_gutter_hunk_for_line(
            ctx_data.gutter_hunks,
            line_idx,
            total_lines,
            pos.is_continuation,
        ) {
            let hit_rect = Rect::from_min_size(
                Pos2::new(text_rect.min.x - 9.0, y),
                egui::vec2(9.0, line_height),
            );
            let v_resp = ui
                .interact(
                    hit_rect,
                    ui.scope_id()
                        .with((id_salt, "vcs", hunk.id, line_idx, pos.seg_index)),
                    Sense::CLICK,
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let bw = (4.0 * pal.m.scale).round().clamp(4.0, 5.0)
                + if v_resp.hovered() { 1.0 } else { 0.0 };
            let bar_rect = Rect::from_min_size(
                Pos2::new(text_rect.min.x - bw - 1.0, y),
                egui::vec2(bw, line_height),
            );
            let color = match hunk.kind {
                HunkKind::Added => pal.vcs_added,
                HunkKind::Modified => pal.vcs_modified,
                HunkKind::Removed => pal.vcs_deleted,
                HunkKind::Unchanged => Color32::TRANSPARENT,
            };
            if hunk.kind == HunkKind::Removed {
                let th = (4.5 * pal.m.scale).round();
                let cy = y + line_height * 0.5;
                let tri = vec![
                    Pos2::new(text_rect.min.x - th - 1.0, cy - th),
                    Pos2::new(text_rect.min.x - 1.0, cy),
                    Pos2::new(text_rect.min.x - th - 1.0, cy + th),
                ];
                painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
            } else {
                painter.rect_filled(bar_rect, 0.0, color);
            }
            if !crate::theme::background_blocked_by_modal(ui) && v_resp.clicked() {
                *view.active_vcs_popup_hunk = if *view.active_vcs_popup_hunk == Some(hunk.id) {
                    None
                } else {
                    Some(hunk.id)
                };
            }
            v_resp.on_hover_text("Git change (click to preview / revert)");
        }
    }
}

pub(super) struct RightGutterCtx<'a> {
    pub(super) rect: Rect,
    pub(super) total_lines: usize,
    pub(super) viewport_h: f32,
    pub(super) max_scroll_y: f32,
    pub(super) primary_line: usize,
    pub(super) bookmarks: &'a BTreeSet<usize>,
    pub(super) ctx_data: &'a EditorViewportContext<'a>,
}

pub(super) fn paint_right_gutter(
    ui: &mut Ui,
    id_salt: &(impl std::hash::Hash + std::fmt::Debug),
    rctx: &RightGutterCtx<'_>,
    view: &mut EditorViewState,
) {
    let rect = rctx.rect;
    let ctx_data = rctx.ctx_data;
    let pal = ctx_data.pal;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, pal.editor_bg);
    painter.line_segment(
        [
            Pos2::new(rect.min.x + 0.5, rect.min.y),
            Pos2::new(rect.min.x + 0.5, rect.max.y),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );

    let track_rect = Rect::from_min_max(Pos2::new(rect.min.x + 1.0, rect.min.y), rect.max);
    let denom = rctx.total_lines.max(1) as f32;

    let stripe_y =
        |line: usize| -> f32 { track_rect.min.y + (line as f32 / denom) * track_rect.height() };

    // Paint Overview Stripes (Diff Hunks, VCS, Search Matches, Caret)
    if let Some(ov) = ctx_data.diff_overlay {
        let marker_w = (track_rect.width() - 2.0).max(3.0);
        for &(start, end, col) in &ov.overview_markers {
            let y0 = stripe_y(start);
            let y1 = stripe_y(end.max(start + 1));
            let h = (y1 - y0).max(3.0);
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(track_rect.min.x + 1.0, y0),
                    egui::vec2(marker_w, h),
                ),
                0.0,
                col,
            );
        }
    }
    for h in ctx_data.gutter_hunks {
        let col = match h.kind {
            HunkKind::Added => pal.vcs_added,
            HunkKind::Modified => pal.vcs_modified,
            HunkKind::Removed => pal.vcs_deleted,
            HunkKind::Unchanged => continue,
        };
        let y = stripe_y(h.start_line);
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(track_rect.min.x, y), egui::vec2(4.0, 3.0)),
            0.0,
            col,
        );
    }
    if view.find_bar.open && !view.find_bar.matches.is_empty() {
        let marker_w = track_rect.width() - 4.0;
        let match_ys = bucket_scrollbar_match_ys(
            &view.find_bar.matches,
            rctx.total_lines,
            track_rect.min.y,
            track_rect.height(),
            2.0,
        );
        for y in match_ys {
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(track_rect.min.x + 3.0, y),
                    egui::vec2(marker_w, 2.0),
                ),
                0.0,
                Color32::from_rgb(0xD9, 0x8F, 0x36),
            );
        }
    }
    for &bm_line in rctx.bookmarks {
        let y = stripe_y(bm_line);
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(track_rect.min.x + 1.0, y),
                egui::vec2((track_rect.width() - 2.0).max(3.0), 3.0),
            ),
            0.0,
            pal.tab_underline,
        );
    }
    let cy = stripe_y(rctx.primary_line);
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(track_rect.min.x, cy),
            egui::vec2(track_rect.width(), 2.0),
        ),
        0.0,
        pal.text_accent,
    );

    // Translucent scrollbar thumb + centered click/drag to jump
    let max_scroll = rctx.max_scroll_y.max(0.0);
    let scrollable_h = (rctx.viewport_h + max_scroll).max(1.0);
    let thumb_h =
        ((rctx.viewport_h / scrollable_h) * track_rect.height()).clamp(20.0, track_rect.height());
    let frac = if max_scroll > 0.0 {
        (view.scroll_y / max_scroll).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let thumb_y = track_rect.min.y + frac * (track_rect.height() - thumb_h);
    let thumb_rect = Rect::from_min_size(
        Pos2::new(track_rect.min.x + 1.0, thumb_y),
        egui::vec2(track_rect.width() - 2.0, thumb_h),
    );

    let sb_resp = ui.interact(
        track_rect,
        ui.scope_id().with((id_salt, "scrollbar")),
        Sense::CLICK | Sense::DRAG,
    );
    let thumb_alpha = if sb_resp.hovered() || sb_resp.dragged() {
        145
    } else {
        80
    };
    let thumb_gray = if pal.is_light { 110 } else { 155 };
    painter.rect_filled(
        thumb_rect,
        1.5,
        Color32::from_rgba_unmultiplied(thumb_gray, thumb_gray, thumb_gray, thumb_alpha),
    );
    if !crate::theme::background_blocked_by_modal(ui)
        && max_scroll > 0.0
        && (sb_resp.clicked() || sb_resp.dragged())
    {
        if let Some(pos) = sb_resp.interact_pointer_pos() {
            let usable = (track_rect.height() - thumb_h).max(1.0);
            let f = ((pos.y - track_rect.min.y - thumb_h * 0.5) / usable).clamp(0.0, 1.0);
            view.scroll_y = f * max_scroll;
        }
    }
}

pub(super) struct OverlayPopupCtx<'a> {
    pub(super) text_rect: Rect,
    pub(super) visible_lines: &'a VisibleLines,
    pub(super) line_height: f32,
    pub(super) ctx_data: &'a EditorViewportContext<'a>,
}

pub(super) fn paint_vcs_popup(
    ui: &mut Ui,
    id_salt: &(impl std::hash::Hash + std::fmt::Debug),
    pctx: &OverlayPopupCtx<'_>,
    view: &mut EditorViewState,
    outcome: &mut EditorViewportOutcome,
) {
    let Some(hunk_id) = view.active_vcs_popup_hunk else {
        return;
    };
    let pal = pctx.ctx_data.pal;
    let allow_input = !crate::theme::background_blocked_by_modal(ui)
        && (pctx.ctx_data.allow_input || pctx.ctx_data.is_focused);
    let text_rect = pctx.text_rect;
    let line_height = pctx.line_height;
    if let Some(hunk) = pctx.ctx_data.gutter_hunks.iter().find(|h| h.id == hunk_id) {
        let vis_row = view.display_row_for_line(hunk.start_line, pctx.visible_lines);
        let popup_pos = Pos2::new(
            text_rect.min.x + 8.0,
            (text_rect.min.y + vis_row as f32 * line_height - view.scroll_y + line_height).clamp(
                text_rect.min.y + 4.0,
                (text_rect.max.y - 120.0).max(text_rect.min.y + 4.0),
            ),
        );
        egui::Area::new(ui.scope_id().with((id_salt, "vcs_popup")))
            .order(egui::Order::Middle)
            .fade_in(false)
            .fixed_pos(popup_pos)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(pal.chrome_bg)
                    .stroke(Stroke::new(1.0_f32, pal.border_light))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_max_width(500.0 * pal.m.scale);
                        ui.horizontal(|ui| {
                            let kind_lbl = match hunk.kind {
                                HunkKind::Added => "Added",
                                HunkKind::Modified => "Modified",
                                HunkKind::Removed => "Deleted",
                                HunkKind::Unchanged => "Unchanged",
                            };
                            ui.label(
                                egui::RichText::new(format!("Git Change ({kind_lbl})"))
                                    .size(pal.m.font_sm)
                                    .strong(),
                            );
                            ui.separator();
                            let revert_sc = pctx
                                .ctx_data
                                .keymap
                                .shortcut_label(ActionId::GitRevertLines);
                            let revert_tip = if revert_sc.is_empty() {
                                "Revert Lines".to_string()
                            } else {
                                format!("Revert Lines ({revert_sc})")
                            };
                            if icon_button(
                                ui,
                                UiIcon::Rollback,
                                pal.text_primary,
                                Some("Revert"),
                                &revert_tip,
                                pal,
                            ) && allow_input
                            {
                                outcome.rollback_hunk = Some(hunk.selection.clone());
                                view.active_vcs_popup_hunk = None;
                            }
                            let is_staged = view.staged_hunk_ids.contains(&hunk.id);
                            if is_staged {
                                if compact_button(ui, "Unstage Hunk", false, pal).clicked()
                                    && allow_input
                                {
                                    outcome.unstage_hunk = Some(hunk.selection.clone());
                                    view.active_vcs_popup_hunk = None;
                                }
                            } else if compact_button(ui, "Stage Hunk", true, pal).clicked()
                                && allow_input
                            {
                                outcome.stage_hunk = Some(hunk.selection.clone());
                                view.active_vcs_popup_hunk = None;
                            }
                            if compact_button(ui, "Copy Old", false, pal).clicked() && allow_input {
                                outcome.copy_old_text = Some(hunk.original_lines.join("\n"));
                            }
                            if compact_button(ui, "Stage File", false, pal).clicked() && allow_input
                            {
                                outcome.stage_file_requested = true;
                                view.active_vcs_popup_hunk = None;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if icon_button(
                                        ui,
                                        UiIcon::Close,
                                        pal.text_muted,
                                        None,
                                        "Close (Esc)",
                                        pal,
                                    ) && allow_input
                                    {
                                        view.active_vcs_popup_hunk = None;
                                    }
                                },
                            );
                        });
                        if !hunk.original_lines.is_empty() {
                            ui.add_space(4.0);
                            egui::Frame::NONE
                                .fill(pal.editor_bg)
                                .stroke(Stroke::new(1.0_f32, pal.border_dark))
                                .inner_margin(egui::Margin::same(6))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    for l in hunk.original_lines.iter().take(10) {
                                        ui.monospace(
                                            egui::RichText::new(l)
                                                .color(pal.text_primary)
                                                .size((pal.m.font_md - 1.0).max(12.0)),
                                        );
                                    }
                                });
                        }
                    });
            });
    } else {
        view.active_vcs_popup_hunk = None;
    }
}
