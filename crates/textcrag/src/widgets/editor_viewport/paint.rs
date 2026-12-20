//! Syntax-highlighted text painting, viewport-only large-file slice cache, and visible row painting.

use super::gutters_and_overlays::{
    paint_left_gutter_row, paint_word_occurrences, LeftGutterLayout, LeftGutterMut,
    LeftGutterRowCtx, LeftGutterRowPos, WordOccurrenceCtx,
};
use super::layout::{find_fold_at, DisplayRow, GutterMetrics, SoftWrapLayout, VisibleLines};
use super::{EditorViewState, EditorViewportContext, EditorViewportOutcome};
use crate::theme::ThemePalette;
use crag_core::edit_ops::matching_brace_pos_filtered;
use crag_core::{
    char_col_to_visual_col, for_each_grapheme_cell, tab_advance, visual_line_width, word_range_at,
    TextBuffer,
};
use crag_syntax::{analyze_lines_slice, HighlightSpan, LanguageId, SyntaxSnapshot, TokenKind};
use egui::{Color32, FontId, Pos2, Rect, Sense, Stroke, Ui};
use std::sync::Arc;

#[derive(Debug)]
pub(super) struct CachedLargeSlice {
    version: u64,
    lang: LanguageId,
    pub(super) rows: Vec<usize>,
    snap: SyntaxSnapshot,
}

/// Visual styling and cell metrics for [`paint_highlighted_line`].
pub(crate) struct LinePaintStyle<'a> {
    pub(crate) theme: crag_core::ResolvedTheme,
    pub(crate) font: &'a FontId,
    pub(crate) char_w: f32,
    pub(crate) tab_width: usize,
    pub(crate) show_whitespaces: bool,
    pub(crate) pal: &'a ThemePalette,
}

fn paint_line_run(
    painter: &egui::Painter,
    raw: &str,
    start_vcol: usize,
    rgb: [u8; 3],
    origin: Pos2,
    style: &LinePaintStyle<'_>,
) -> usize {
    if raw.is_empty() {
        return start_vcol;
    }

    let base_color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    let has_tab = raw.as_bytes().contains(&b'\t');
    let has_space = raw.as_bytes().contains(&b' ');

    // Fast path: pure ASCII without tabs (and without visible space markers) paints in 1 call.
    if raw.is_ascii() && !has_tab && (!style.show_whitespaces || !has_space) {
        let pos = Pos2::new(origin.x + start_vcol as f32 * style.char_w, origin.y);
        painter.text(
            pos,
            egui::Align2::LEFT_TOP,
            raw,
            style.font.clone(),
            base_color,
        );
        return start_vcol + raw.len();
    }

    // Pure ASCII with spaces (no tabs) when show_whitespaces is on: render runs of spaces vs text.
    if raw.is_ascii() && !has_tab {
        let mut vcol = start_vcol;
        let bytes = raw.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let is_sp = bytes[i] == b' ';
            let seg_start = i;
            while i < bytes.len() && (bytes[i] == b' ') == is_sp {
                i += 1;
            }
            let pos = Pos2::new(origin.x + vcol as f32 * style.char_w, origin.y);
            if is_sp {
                let dots: String = "·".repeat(i - seg_start);
                painter.text(
                    pos,
                    egui::Align2::LEFT_TOP,
                    dots,
                    style.font.clone(),
                    style.pal.indent_guide_active,
                );
            } else {
                painter.text(
                    pos,
                    egui::Align2::LEFT_TOP,
                    &raw[seg_start..i],
                    style.font.clone(),
                    base_color,
                );
            }
            vcol += i - seg_start;
        }
        return vcol;
    }

    // General Unicode + tab-stop path: batch contiguous plain ASCII graphemes; place tabs and
    // wide/combining graphemes on the exact visual-column grid.
    let mut ascii_buf = String::new();
    let mut ascii_start_vcol = start_vcol;
    let flush_ascii = |buf: &mut String, buf_vcol: usize| {
        if !buf.is_empty() {
            let pos = Pos2::new(origin.x + buf_vcol as f32 * style.char_w, origin.y);
            painter.text(
                pos,
                egui::Align2::LEFT_TOP,
                buf.as_str(),
                style.font.clone(),
                base_color,
            );
            buf.clear();
        }
    };

    let end_vcol = for_each_grapheme_cell(raw, start_vcol, style.tab_width, |g, g_vcol, w| {
        if g == "\t" {
            flush_ascii(&mut ascii_buf, ascii_start_vcol);
            if style.show_whitespaces {
                let pos = Pos2::new(origin.x + g_vcol as f32 * style.char_w, origin.y);
                painter.text(
                    pos,
                    egui::Align2::LEFT_TOP,
                    "→",
                    style.font.clone(),
                    style.pal.indent_guide_active,
                );
            }
        } else if g == " " && style.show_whitespaces {
            flush_ascii(&mut ascii_buf, ascii_start_vcol);
            let pos = Pos2::new(origin.x + g_vcol as f32 * style.char_w, origin.y);
            painter.text(
                pos,
                egui::Align2::LEFT_TOP,
                "·",
                style.font.clone(),
                style.pal.indent_guide_active,
            );
        } else if w == 1 && g.is_ascii() && g.len() == 1 {
            if ascii_buf.is_empty() {
                ascii_start_vcol = g_vcol;
            }
            ascii_buf.push_str(g);
        } else {
            flush_ascii(&mut ascii_buf, ascii_start_vcol);
            let pos = Pos2::new(origin.x + g_vcol as f32 * style.char_w, origin.y);
            painter.text(
                pos,
                egui::Align2::LEFT_TOP,
                g,
                style.font.clone(),
                base_color,
            );
        }
    });
    flush_ascii(&mut ascii_buf, ascii_start_vcol);
    end_vcol
}

pub(crate) fn paint_highlighted_line(
    painter: &egui::Painter,
    line: &str,
    spans: &[HighlightSpan],
    origin: Pos2,
    style: &LinePaintStyle<'_>,
) {
    if line.is_empty() {
        return;
    }

    // Build contiguous same-color runs so we make minimal `painter.text` calls per line
    let default_rgb = TokenKind::Normal.rgb(style.theme);
    let mut col = 0usize;
    let mut vcol = 0usize;
    let mut span_idx = 0usize;

    if line.is_ascii() {
        let total_cols = line.len();
        while col < total_cols {
            while span_idx < spans.len()
                && (spans[span_idx].end_col <= col
                    || spans[span_idx].end_col <= spans[span_idx].start_col)
            {
                span_idx += 1;
            }
            let (raw_end, rgb) = if span_idx < spans.len() && spans[span_idx].start_col <= col {
                let sp = spans[span_idx];
                (sp.end_col.min(total_cols), sp.kind.rgb(style.theme))
            } else {
                let next_start = spans
                    .get(span_idx)
                    .map_or(total_cols, |s| s.start_col.min(total_cols));
                (next_start, default_rgb)
            };
            let run_end = raw_end.min(total_cols).max(col + 1);

            vcol = paint_line_run(painter, &line[col..run_end], vcol, rgb, origin, style);
            col = run_end;
        }
        return;
    }

    let mut char_byte_offsets: Vec<usize> = line.char_indices().map(|(b, _)| b).collect();
    char_byte_offsets.push(line.len());
    let total_cols = char_byte_offsets.len() - 1;

    while col < total_cols {
        while span_idx < spans.len()
            && (spans[span_idx].end_col <= col
                || spans[span_idx].end_col <= spans[span_idx].start_col)
        {
            span_idx += 1;
        }
        let (raw_end, rgb) = if span_idx < spans.len() && spans[span_idx].start_col <= col {
            let sp = spans[span_idx];
            (sp.end_col.min(total_cols), sp.kind.rgb(style.theme))
        } else {
            let next_start = spans
                .get(span_idx)
                .map_or(total_cols, |s| s.start_col.min(total_cols));
            (next_start, default_rgb)
        };
        let run_end = raw_end.min(total_cols).max(col + 1);

        let raw = &line[char_byte_offsets[col]..char_byte_offsets[run_end]];
        vcol = paint_line_run(painter, raw, vcol, rgb, origin, style);
        col = run_end;
    }
}

/// Paints a soft-wrapped segment (`seg_str`, starting at `seg_start_char` in its logical line)
/// by shifting and clipping `full_line_spans` to the segment's local character coordinates.
pub(crate) fn paint_highlighted_line_segment(
    painter: &egui::Painter,
    seg_str: &str,
    seg_start_char: usize,
    full_line_spans: &[HighlightSpan],
    origin: Pos2,
    style: &LinePaintStyle<'_>,
) {
    if seg_str.is_empty() {
        return;
    }
    if seg_start_char == 0 {
        paint_highlighted_line(painter, seg_str, full_line_spans, origin, style);
        return;
    }
    let seg_char_len = if seg_str.is_ascii() {
        seg_str.len()
    } else {
        seg_str.chars().count()
    };
    let seg_end_char = seg_start_char + seg_char_len;
    let mut shifted = Vec::new();
    for &sp in full_line_spans {
        if sp.end_col <= sp.start_col || sp.end_col <= seg_start_char {
            continue;
        }
        if sp.start_col >= seg_end_char {
            break;
        }
        let start_col = sp.start_col.saturating_sub(seg_start_char);
        let end_col = sp.end_col.min(seg_end_char).saturating_sub(seg_start_char);
        if end_col > start_col {
            shifted.push(HighlightSpan {
                start_col,
                end_col,
                kind: sp.kind,
            });
        }
    }
    paint_highlighted_line(painter, seg_str, &shifted, origin, style);
}

fn sync_large_slice_cache(
    buf: &TextBuffer,
    view: &mut EditorViewState,
    visible_lines: &VisibleLines,
    wrap_layout: Option<&SoftWrapLayout>,
    lang: LanguageId,
    first_row: usize,
    last_row: usize,
) -> Option<Arc<CachedLargeSlice>> {
    if !buf.is_large_file || last_row <= first_row {
        return None;
    }
    let mut vis_rows = Vec::with_capacity(last_row - first_row);
    for row in first_row..last_row {
        let line_opt = if let Some(w) = wrap_layout {
            w.rows.get(row).map(|r| r.line_idx)
        } else {
            visible_lines.row_to_line(row)
        };
        if let Some(l) = line_opt {
            if vis_rows.last() != Some(&l) {
                vis_rows.push(l);
            }
        }
    }
    let cache_hit = view
        .large_slice_cache
        .as_ref()
        .is_some_and(|c| c.version == buf.version && c.lang == lang && c.rows == vis_rows);
    if !cache_hit {
        let mut slice_text = String::new();
        for (i, &l) in vis_rows.iter().enumerate() {
            if i > 0 {
                slice_text.push('\n');
            }
            let line_cow = buf.line_cow_no_nl(l);
            slice_text.push_str(&line_cow);
        }
        let snap = analyze_lines_slice(lang, &slice_text, 0, buf.version);
        view.large_slice_cache = Some(Arc::new(CachedLargeSlice {
            version: buf.version,
            lang,
            rows: vis_rows,
            snap,
        }));
    }
    view.large_slice_cache.clone()
}

pub(super) struct EditorRowsPaintCtx<'a> {
    pub(super) full_rect: Rect,
    pub(super) gutter: GutterMetrics,
    pub(super) font_size: f32,
    pub(super) font_id: &'a FontId,
    pub(super) line_height: f32,
    pub(super) char_width: f32,
    pub(super) text_y_off: f32,
    pub(super) ppp: f32,
    pub(super) tab_width: usize,
    pub(super) total_lines: usize,
    pub(super) first_row: usize,
    pub(super) last_row: usize,
    pub(super) visible_lines: &'a VisibleLines,
    pub(super) wrap_layout: Option<&'a SoftWrapLayout>,
    pub(super) ctx_data: &'a EditorViewportContext<'a>,
}

/// Paints the editor background, chrome, hard-wrap guide, visible display rows, left gutter items,
/// and returns `(primary_line, primary_caret_screen_rect)`.
pub(super) fn paint_editor_canvas(
    ui: &mut Ui,
    id_salt: &(impl std::hash::Hash + std::fmt::Debug),
    buf: &TextBuffer,
    view: &mut EditorViewState,
    pctx: &EditorRowsPaintCtx<'_>,
    outcome: &mut EditorViewportOutcome,
) -> (usize, Option<Rect>) {
    let ctx_data = pctx.ctx_data;
    let pal = ctx_data.pal;
    let cfg = ctx_data.cfg;
    let full_rect = pctx.full_rect;
    let text_rect = pctx.gutter.text_rect;
    let gutter_rect = pctx.gutter.gutter_rect;
    let code_pad_x = pctx.gutter.code_pad_x;
    let line_height = pctx.line_height;
    let char_width = pctx.char_width;
    let text_y_off = pctx.text_y_off;
    let font_size = pctx.font_size;
    let font_id = pctx.font_id;
    let tab_width = pctx.tab_width;
    let total_lines = pctx.total_lines;

    let painter = ui.painter_at(full_rect);

    // Background & Gutter Chrome
    painter.rect_filled(full_rect, 0.0, pal.editor_bg);
    painter.rect_filled(gutter_rect, 0.0, pal.gutter_bg);
    painter.line_segment(
        [
            Pos2::new(text_rect.min.x - 0.5, full_rect.min.y),
            Pos2::new(text_rect.min.x - 0.5, full_rect.max.y),
        ],
        Stroke::new(1.0_f32, pal.gutter_border),
    );

    // Hard-wrap vertical guide (`120` cols)
    if cfg.show_hard_wrap_guide && !ctx_data.compact_embed {
        let guide_x =
            text_rect.min.x + code_pad_x + cfg.hard_wrap_column as f32 * char_width - view.scroll_x;
        if guide_x > text_rect.min.x && guide_x < text_rect.max.x {
            painter.line_segment(
                [
                    Pos2::new(guide_x, text_rect.min.y),
                    Pos2::new(guide_x, text_rect.max.y),
                ],
                Stroke::new(1.0_f32, pal.indent_guide),
            );
        }
    }

    let primary_char = view.carets.primary().head;
    let (primary_line, primary_col) = buf.char_to_line_col(primary_char);
    let snap_ready = ctx_data.snap.buffer_version == buf.version && !ctx_data.snap.lines.is_empty();
    let matching_brace = matching_brace_pos_filtered(buf, primary_char, |pos| {
        if !snap_ready {
            return true;
        }
        let (l, c) = buf.char_to_line_col(pos);
        let tok = ctx_data.snap.token_at(l, c);
        !tok.is_comment() && !tok.is_string()
    })
    .map(|p| buf.char_to_line_col(p));

    // Identifier under caret for automatic occurrence highlighting
    let ident_under_caret: Option<String> = if cfg.highlight_identifier_under_caret {
        word_range_at(&buf.rope, primary_char).and_then(|(s, e)| {
            let w = buf.rope.slice(s..e).to_string();
            if w.len() >= 2 {
                Some(w)
            } else {
                None
            }
        })
    } else {
        None
    };

    let text_painter = ui.painter_at(text_rect);
    let indent_w = buf.indent_style.width();

    // Large-file viewport-only highlighting slice (> 2 MB, cached on EditorViewState).
    let large_slice = sync_large_slice_cache(
        buf,
        view,
        pctx.visible_lines,
        pctx.wrap_layout,
        ctx_data.snap.language,
        pctx.first_row,
        pctx.last_row,
    );

    let left_gutter_layout = LeftGutterLayout {
        full_rect,
        gutter_rect,
        text_rect,
        blame_width: pctx.gutter.blame_width,
        line_num_w: pctx.gutter.line_num_w,
        line_num_right_pad: pctx.gutter.line_num_right_pad,
        line_height,
        font_size,
        total_lines,
        primary_line,
    };
    let left_row_ctx = LeftGutterRowCtx {
        layout: &left_gutter_layout,
        painter: &painter,
        custom_folds: &view.custom_folds,
        bookmarks: &buf.bookmarks,
        ctx_data,
    };

    let mut primary_caret_screen_rect: Option<Rect> = None;

    // Paint visible display rows (unwrapped or soft-wrapped)
    for row in pctx.first_row..pctx.last_row {
        let drow_opt = if let Some(w) = pctx.wrap_layout {
            w.rows.get(row).copied()
        } else {
            pctx.visible_lines
                .row_to_line(row)
                .map(|line_idx| DisplayRow {
                    line_idx,
                    seg_index: 0,
                    start_char: 0,
                    end_char: usize::MAX,
                    start_byte: 0,
                    end_byte: usize::MAX,
                    visual_width: 0,
                    is_last_seg: true,
                })
        };
        let Some(drow) = drow_opt else {
            break;
        };
        let line_idx = drow.line_idx;
        if line_idx >= buf.rope.len_lines() {
            continue;
        }
        let is_continuation = drow.seg_index > 0;
        let y = text_rect.min.y + (row as f32 * line_height) - view.scroll_y;
        let row_rect = Rect::from_min_size(
            Pos2::new(text_rect.min.x, y),
            egui::vec2(text_rect.width(), line_height),
        );

        // 1. Diff overlay bg, Caret row highlight, or Live Log Filter direct-match tint (when ±N context is active)
        if let Some(bg) = ctx_data
            .diff_overlay
            .and_then(|o| o.line_bgs.get(&line_idx))
        {
            text_painter.rect_filled(row_rect, 0.0, *bg);
        } else if line_idx == primary_line && ctx_data.is_focused {
            text_painter.rect_filled(row_rect, 0.0, pal.caret_row_bg);
        } else if view.log_filter.opts.context_lines > 0
            && view
                .log_filter
                .matched_lines
                .as_ref()
                .is_some_and(|m| m.binary_search(&line_idx).is_ok())
        {
            text_painter.rect_filled(row_rect, 0.0, pal.search_match_bg.gamma_multiply(0.30));
        }
        if let Some(ov) = ctx_data.diff_overlay {
            if !is_continuation {
                if let Some(&col) = ov.boundary_lines.get(&line_idx) {
                    text_painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(text_rect.min.x, y),
                            Pos2::new(text_rect.max.x, y + 2.0),
                        ),
                        0.0,
                        col,
                    );
                }
            }
            if drow.is_last_seg && line_idx + 1 == total_lines {
                if let Some(&col) = ov.boundary_lines.get(&total_lines) {
                    text_painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(text_rect.min.x, row_rect.max.y - 2.0),
                            Pos2::new(text_rect.max.x, row_rect.max.y),
                        ),
                        0.0,
                        col,
                    );
                }
            }
        }

        let line_cow = buf.line_cow_no_nl(line_idx);
        let line_str: &str = &line_cow;
        let line_char_len = if line_str.is_ascii() {
            line_str.len()
        } else {
            line_str.chars().count()
        };
        let seg_start_char = drow.start_char.min(line_char_len);
        let seg_end_char = drow.end_char.min(line_char_len);
        let seg_start_byte = drow.start_byte.min(line_str.len());
        let seg_end_byte = drow.end_byte.min(line_str.len());
        let seg_str = &line_str[seg_start_byte..seg_end_byte];
        let x_base = ((text_rect.min.x + code_pad_x - view.scroll_x) * pctx.ppp).round() / pctx.ppp;
        let seg_col_to_x = |local_char_col: usize| -> f32 {
            x_base + char_col_to_visual_col(seg_str, local_char_col, tab_width) as f32 * char_width
        };

        // Intra-line diff word highlights
        if let Some((col, spans)) = ctx_data
            .diff_overlay
            .and_then(|o| o.inline_spans.get(&line_idx))
        {
            for sp in spans {
                let a = sp.start_char.max(seg_start_char);
                let b = sp.end_char.min(seg_end_char);
                if a < b {
                    let x0 = seg_col_to_x(a - seg_start_char);
                    let x1 = seg_col_to_x(b - seg_start_char);
                    text_painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(x0, y),
                            Pos2::new(x1.max(x0 + 2.0), y + line_height),
                        ),
                        1.0,
                        *col,
                    );
                }
            }
        }

        let line_start_char = buf.rope.line_to_char(line_idx);
        let line_end_char = line_start_char + line_char_len;

        // 2. Multi-caret selection rectangles on this display row
        for c in view.carets.as_slice() {
            if c.is_empty() {
                continue;
            }
            let (s, e) = c.range();
            if e <= line_start_char || s > line_end_char {
                continue;
            }
            let line_c0 = s.saturating_sub(line_start_char);
            let line_c1 = e.min(line_end_char).saturating_sub(line_start_char);
            if line_c1 < seg_start_char || line_c0 > seg_end_char {
                continue;
            }
            let a = line_c0.clamp(seg_start_char, seg_end_char) - seg_start_char;
            let b = line_c1.clamp(seg_start_char, seg_end_char) - seg_start_char;
            let x0 = seg_col_to_x(a);
            let mut x1 = seg_col_to_x(b);
            if drow.is_last_seg && e > line_end_char {
                x1 += char_width * 0.6;
            }
            if x1 > x0 {
                text_painter.rect_filled(
                    Rect::from_min_max(Pos2::new(x0, y), Pos2::new(x1, y + line_height)),
                    0.0,
                    pal.selection_bg,
                );
            }
        }

        // 3. Identifier-under-caret highlights
        let word_ctx = WordOccurrenceCtx {
            painter: &text_painter,
            line: line_str,
            seg_start_byte,
            seg_end_byte,
            tab_width,
            x_origin: x_base,
            y,
            char_w: char_width,
            line_h: line_height,
        };
        if let Some(ref ident) = ident_under_caret {
            paint_word_occurrences(&word_ctx, ident, pal.ident_usage_bg);
        }

        // 4. In-file Find matches on this line (O(log N) binary search, multiline & zero-width aware)
        if view.find_bar.open && !view.find_bar.matches.is_empty() {
            let m_start = view
                .find_bar
                .matches
                .partition_point(|m| m.end_line < line_idx);
            for (offset, m) in view.find_bar.matches[m_start..].iter().enumerate() {
                if m.line > line_idx {
                    break;
                }
                if m.end_line < line_idx {
                    continue;
                }
                let m_idx = m_start + offset;
                let (x0, x1) = if m.start_char == m.end_char {
                    if m.line != line_idx {
                        continue;
                    }
                    let on_seg = m.start_col >= seg_start_char
                        && (m.start_col < seg_end_char
                            || (drow.is_last_seg && m.start_col == seg_end_char));
                    if !on_seg {
                        continue;
                    }
                    let x0 = seg_col_to_x(m.start_col - seg_start_char);
                    (x0, x0 + (char_width * 0.35).max(3.0))
                } else {
                    let m_start_col = if line_idx == m.line { m.start_col } else { 0 };
                    let m_end_col = if line_idx == m.end_line {
                        m.end_col
                    } else {
                        line_char_len
                    };
                    let a = m_start_col.clamp(seg_start_char, seg_end_char);
                    let b = m_end_col.clamp(seg_start_char, seg_end_char);
                    let extends_past_eol =
                        drow.is_last_seg && line_idx < m.end_line && m_start_col <= seg_end_char;
                    if a >= b && !extends_past_eol {
                        continue;
                    }
                    let x0 = seg_col_to_x(a - seg_start_char);
                    let mut x1 = seg_col_to_x(b - seg_start_char);
                    if extends_past_eol {
                        x1 += char_width * 0.6;
                    }
                    if x1 <= x0 {
                        continue;
                    }
                    (x0, x1)
                };
                let r = Rect::from_min_max(Pos2::new(x0, y), Pos2::new(x1, y + line_height));
                let fill = if m_idx == view.find_bar.current_match {
                    pal.search_active_bg
                } else {
                    pal.search_match_bg
                };
                text_painter.rect_filled(r, 1.0, fill);
                if m_idx == view.find_bar.current_match {
                    text_painter.rect_stroke(
                        r,
                        1.0,
                        Stroke::new(1.0_f32, pal.ok_green),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }

        // 5. Matching brace highlight box
        if let Some((bl, bc)) = matching_brace {
            let on_this_seg = |col: usize| -> bool {
                (col >= seg_start_char && col < seg_end_char)
                    || (drow.is_last_seg && col == seg_end_char)
            };
            if bl == line_idx && on_this_seg(bc) {
                let x = seg_col_to_x(bc - seg_start_char);
                let br = Rect::from_min_size(Pos2::new(x, y), egui::vec2(char_width, line_height));
                text_painter.rect_filled(br, 0.0, pal.match_brace_bg);
                text_painter.rect_stroke(
                    br,
                    0.0,
                    Stroke::new(1.0_f32, pal.text_muted),
                    egui::StrokeKind::Inside,
                );
            }
            if primary_line == line_idx && primary_col <= line_char_len && on_this_seg(primary_col)
            {
                let x = seg_col_to_x(primary_col - seg_start_char);
                if matches!(
                    buf.rope.get_char(primary_char),
                    Some('(' | ')' | '[' | ']' | '{' | '}')
                ) {
                    let br =
                        Rect::from_min_size(Pos2::new(x, y), egui::vec2(char_width, line_height));
                    text_painter.rect_filled(br, 0.0, pal.match_brace_bg);
                }
            }
        }

        // 6. Vertical indentation guides (first wrapped segment only, tab-stop aware)
        if cfg.show_indent_guides && !is_continuation {
            let mut leading_vcol = 0usize;
            for ch in line_str.chars() {
                if ch == ' ' {
                    leading_vcol += 1;
                } else if ch == '\t' {
                    leading_vcol += tab_advance(leading_vcol, indent_w);
                } else {
                    break;
                }
            }
            let mut col_g = indent_w;
            while col_g <= leading_vcol {
                let gx = x_base + col_g as f32 * char_width;
                if gx >= text_rect.min.x && gx <= text_rect.max.x {
                    text_painter.line_segment(
                        [Pos2::new(gx, y), Pos2::new(gx, y + line_height)],
                        Stroke::new(1.0_f32, pal.indent_guide),
                    );
                }
                col_g += indent_w;
            }
        }

        // 7. Syntax-highlighted text runs
        let spans: &[HighlightSpan] = if let Some(ref cached) = large_slice {
            cached
                .rows
                .binary_search(&line_idx)
                .ok()
                .and_then(|pos| cached.snap.lines.get(pos))
                .map_or(&[], |s| s.as_slice())
        } else {
            ctx_data
                .snap
                .lines
                .get(line_idx)
                .map_or(&[], |s| s.as_slice())
        };
        let line_style = LinePaintStyle {
            theme: pal.resolved_theme,
            font: font_id,
            char_w: char_width,
            tab_width,
            show_whitespaces: cfg.show_whitespaces,
            pal,
        };
        paint_highlighted_line_segment(
            &text_painter,
            seg_str,
            seg_start_char,
            spans,
            Pos2::new(x_base, y + text_y_off),
            &line_style,
        );

        // 8. Clickable Inline Fold Placeholder pill `{...}` (last segment of collapsed line)
        if drow.is_last_seg && view.collapsed_folds.contains(&line_idx) {
            if let Some(fold) = find_fold_at(&ctx_data.snap.folds, &view.custom_folds, line_idx) {
                let seg_vcols = visual_line_width(seg_str, tab_width);
                let pill_x = x_base + 4.0 + seg_vcols as f32 * char_width;
                let pill_text = format!(" {} ", fold.placeholder);
                let pill_w = pill_text.chars().count() as f32 * char_width + 4.0;
                let pill_rect = Rect::from_min_size(
                    Pos2::new(pill_x, y + 1.0),
                    egui::vec2(pill_w, line_height - 2.0),
                );
                let pill_resp = ui
                    .interact(
                        pill_rect,
                        ui.scope_id().with((id_salt, "fold_pill", line_idx)),
                        Sense::CLICK,
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Click to expand folded region");
                let stroke_col = if pill_resp.hovered() {
                    pal.tab_underline
                } else {
                    pal.border_light
                };
                let fill_col = if pill_resp.hovered() {
                    pal.stripe_hover
                } else {
                    pal.gutter_bg
                };
                text_painter.rect_filled(pill_rect, 2.0, fill_col);
                text_painter.rect_stroke(
                    pill_rect,
                    2.0,
                    Stroke::new(1.0_f32, stroke_col),
                    egui::StrokeKind::Inside,
                );
                text_painter.text(
                    pill_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    pill_text,
                    FontId::monospace((font_size - 1.0).max(9.0)),
                    if pill_resp.hovered() {
                        pal.text_primary
                    } else {
                        pal.text_muted
                    },
                );
                if pill_resp.clicked() {
                    view.collapsed_folds.remove(&line_idx);
                }
            }
        }

        // 9. Caret bars & inline IME composition preedit
        if ctx_data.is_focused {
            for (c_idx, c) in view.carets.as_slice().iter().enumerate() {
                let (cl, cc) = buf.char_to_line_col(c.head);
                let in_seg = cl == line_idx
                    && ((cc >= seg_start_char && cc < seg_end_char)
                        || (drow.is_last_seg && cc == seg_end_char));
                if in_seg {
                    let cx = seg_col_to_x(cc - seg_start_char);
                    text_painter.line_segment(
                        [Pos2::new(cx, y + 1.0), Pos2::new(cx, y + line_height - 1.0)],
                        Stroke::new(1.8_f32, pal.caret_color),
                    );
                    if c_idx == view.carets.primary_index() {
                        let caret_rect =
                            Rect::from_min_size(Pos2::new(cx, y), egui::vec2(2.0, line_height));
                        primary_caret_screen_rect = Some(caret_rect);
                        if let Some(ref preedit) = view.ime_preedit {
                            if !preedit.is_empty() {
                                let pw = visual_line_width(preedit, tab_width).max(1) as f32
                                    * char_width;
                                let pre_rect = Rect::from_min_size(
                                    Pos2::new(cx, y),
                                    egui::vec2(pw + 4.0, line_height),
                                );
                                text_painter.rect_filled(pre_rect, 1.0, pal.chrome_bg);
                                text_painter.text(
                                    Pos2::new(cx + 2.0, y + text_y_off),
                                    egui::Align2::LEFT_TOP,
                                    preedit,
                                    font_id.clone(),
                                    pal.text_bright,
                                );
                                text_painter.line_segment(
                                    [
                                        Pos2::new(cx + 1.0, y + line_height - 2.0),
                                        Pos2::new(cx + pw + 3.0, y + line_height - 2.0),
                                    ],
                                    Stroke::new(1.5_f32, pal.tab_underline),
                                );
                            }
                        }
                    }
                }
            }
        }

        // 10. Left gutter items (blame, bookmarks, line numbers, folds, VCS markers)
        paint_left_gutter_row(
            ui,
            id_salt,
            LeftGutterRowPos {
                line_idx,
                seg_index: drow.seg_index,
                is_continuation,
                y,
            },
            &left_row_ctx,
            &mut LeftGutterMut {
                collapsed_folds: &mut view.collapsed_folds,
                active_vcs_popup_hunk: &mut view.active_vcs_popup_hunk,
            },
            outcome,
        );
    }

    if view
        .log_filter
        .visible_lines
        .as_ref()
        .is_some_and(|v| v.is_empty())
        && view.log_filter.regex_error.is_none()
    {
        text_painter.text(
            text_rect.center(),
            egui::Align2::CENTER_CENTER,
            "No lines match filter",
            FontId::proportional(pal.m.font_md),
            pal.text_muted,
        );
    }

    (primary_line, primary_caret_screen_rect)
}
