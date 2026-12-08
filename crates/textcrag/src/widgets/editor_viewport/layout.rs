//! Pure geometry, visibility, folding, soft-wrap layout, gutter metrics, and scrollbar math
//! for `EditorViewport` (unit-testable without `egui::Context`).

use crag_core::{char_col_to_visual_col, visual_col_to_char_col, wrap_line_segments, TextBuffer};
use crag_search::MatchSpan;
use crag_syntax::FoldRegion;
use crag_vcs::{GutterHunk, HunkKind};
use egui::{Pos2, Rect};
use std::collections::HashSet;
use std::sync::Arc;

/// Fraction of viewport height kept scrollable past the final display row.
pub(super) const SCROLL_PAST_END_VIEWPORT_FRAC: f32 = 0.4;

/// Maximum vertical scroll offset for `total_display_rows` inside `viewport_height`.
#[inline]
pub(super) fn max_scroll_y(
    total_display_rows: usize,
    line_height: f32,
    viewport_height: f32,
) -> f32 {
    ((total_display_rows as f32 * line_height) - viewport_height * SCROLL_PAST_END_VIEWPORT_FRAC)
        .max(0.0)
}

/// Returns the base-10 digit count of `n` (with `0` having 1 digit), without heap allocation.
#[inline]
pub(super) fn decimal_digit_count(n: usize) -> usize {
    if n == 0 {
        1
    } else {
        (n.ilog10() as usize) + 1
    }
}

/// A single visual display row (either a whole unwrapped line or one soft-wrapped segment).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DisplayRow {
    pub(crate) line_idx: usize,
    pub(crate) seg_index: usize,
    pub(crate) start_char: usize,
    pub(crate) end_char: usize,
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
    pub(crate) visual_width: usize,
    pub(crate) is_last_seg: bool,
}

/// Compact mapping between visible display rows and buffer line indices.
///
/// Unfolded buffers require zero heap allocations; folded buffers store the
/// sorted list of visible buffer line indices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VisibleLines {
    /// All lines `0..total_lines` are visible in 1:1 order (zero heap allocation).
    Unfolded(usize),
    /// Sorted list of visible buffer line indices when one or more folds are collapsed.
    Folded(Arc<Vec<usize>>),
    /// Shared sorted list of visible buffer line indices when Live Log Filter is active (zero per-frame clone).
    Filtered(Arc<Vec<usize>>),
}

impl VisibleLines {
    /// Total number of visible display rows.
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Unfolded(n) => *n,
            Self::Folded(v) | Self::Filtered(v) => v.len(),
        }
    }

    /// Returns `true` when there are no visible rows.
    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Maps a display row index to its 0-based buffer line index.
    pub(crate) fn row_to_line(&self, row: usize) -> Option<usize> {
        match self {
            Self::Unfolded(n) => (row < *n).then_some(row),
            Self::Folded(v) | Self::Filtered(v) => v.get(row).copied(),
        }
    }

    /// Maps a 0-based buffer line index to its display row index, if visible.
    pub(crate) fn line_to_row(&self, line: usize) -> Option<usize> {
        match self {
            Self::Unfolded(n) => (line < *n).then_some(line),
            Self::Folded(v) | Self::Filtered(v) => v.binary_search(&line).ok(),
        }
    }

    /// Maps a 0-based buffer line index to its display row or insertion position.
    pub(super) fn line_to_row_or_insert(&self, line: usize) -> usize {
        match self {
            Self::Unfolded(n) => line.min(*n),
            Self::Folded(v) | Self::Filtered(v) => v.binary_search(&line).unwrap_or_else(|i| i),
        }
    }
}

/// Finds a fold region starting at `start_line` in `O(log F)` over `snap_folds`
/// with fallback to `custom_folds`.
pub(super) fn find_fold_at<'a>(
    snap_folds: &'a [FoldRegion],
    custom_folds: &'a [FoldRegion],
    start_line: usize,
) -> Option<&'a FoldRegion> {
    if let Ok(idx) = snap_folds.binary_search_by_key(&start_line, |f| f.start_line) {
        return Some(&snap_folds[idx]);
    }
    custom_folds.iter().find(|f| f.start_line == start_line)
}

/// Unfolds every collapsed fold region in `snap_folds` or `custom_folds` that hides `target_line`
/// (i.e. `start_line < target_line <= end_line`). Returns `true` if any fold was removed.
pub(super) fn unfold_enclosing_folds(
    target_line: usize,
    snap_folds: &[FoldRegion],
    custom_folds: &[FoldRegion],
    collapsed: &mut HashSet<usize>,
) -> bool {
    if collapsed.is_empty() {
        return false;
    }
    let before = collapsed.len();
    collapsed.retain(|&start_line| {
        if start_line >= target_line {
            return true;
        }
        let hides_target = find_fold_at(snap_folds, custom_folds, start_line)
            .is_some_and(|f| target_line <= f.end_line);
        !hides_target
    });
    collapsed.len() != before
}

/// Computes the 0-based visible row index for `line` under the active collapsed folds,
/// matching [`build_visible_lines_compact`] in `O(F log F)` time where `F = collapsed.len()`.
pub(super) fn visible_row_for_line(
    line: usize,
    snap_folds: &[FoldRegion],
    custom_folds: &[FoldRegion],
    collapsed: &HashSet<usize>,
) -> usize {
    if collapsed.is_empty() || line == 0 {
        return line;
    }
    let mut active: Vec<(usize, usize)> = collapsed
        .iter()
        .copied()
        .filter(|&start| start < line)
        .filter_map(|start| {
            find_fold_at(snap_folds, custom_folds, start).map(|f| (start, f.end_line))
        })
        .collect();
    if active.is_empty() {
        return line;
    }
    active.sort_unstable_by_key(|&(start, _)| start);
    let mut hidden = 0usize;
    let mut covered_until = 0usize;
    let last_preceding = line - 1;
    for (start, end) in active {
        if start < covered_until {
            continue;
        }
        let hide_start = start.saturating_add(1);
        let hide_end = end.min(last_preceding);
        if hide_end >= hide_start {
            hidden += hide_end - hide_start + 1;
        }
        covered_until = end.saturating_add(1).max(hide_start);
    }
    line.saturating_sub(hidden)
}

/// Computes the list of visible buffer line indices honoring collapsed fold regions.
pub(crate) fn build_visible_lines(
    total_lines: usize,
    all_folds: &[FoldRegion],
    collapsed: &HashSet<usize>,
) -> Vec<usize> {
    if collapsed.is_empty() {
        return (0..total_lines).collect();
    }
    let mut visible = Vec::with_capacity(total_lines);
    let mut line = 0;
    while line < total_lines {
        visible.push(line);
        if collapsed.contains(&line) {
            if let Some(f) = all_folds.iter().find(|f| f.start_line == line) {
                line = f.end_line.saturating_add(1).max(line + 1);
                continue;
            }
        }
        line += 1;
    }
    visible
}

/// Cache key for compact [`VisibleLines::Folded`] indices on `EditorViewState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FoldedLinesCacheKey {
    pub(super) buf_version: u64,
    pub(super) total_lines: usize,
    pub(super) snap_folds_len: usize,
    pub(super) snap_folds_hash: u64,
    pub(super) custom_folds_len: usize,
    pub(super) custom_folds_hash: u64,
    pub(super) collapsed_len: usize,
    pub(super) collapsed_hash: u64,
}

/// Computes a compact [`VisibleLines`] mapping, allocating zero bytes when `collapsed` is empty.
pub(crate) fn build_visible_lines_compact(
    total_lines: usize,
    snap_folds: &[FoldRegion],
    custom_folds: &[FoldRegion],
    collapsed: &HashSet<usize>,
) -> VisibleLines {
    if collapsed.is_empty() {
        return VisibleLines::Unfolded(total_lines);
    }
    let mut visible = Vec::with_capacity(total_lines);
    let mut line = 0;
    while line < total_lines {
        visible.push(line);
        if collapsed.contains(&line) {
            if let Some(f) = find_fold_at(snap_folds, custom_folds, line) {
                line = f.end_line.saturating_add(1).max(line + 1);
                continue;
            }
        }
        line += 1;
    }
    VisibleLines::Folded(Arc::new(visible))
}

/// Wraps a sorted live-log-filter visible-line list in `O(1)` when all entries are in-bounds,
/// or slices via `O(log N)` binary search if the buffer shrank since the last filter pass.
pub(super) fn build_visible_lines_from_log_filter(
    vis: &Arc<Vec<usize>>,
    total_lines: usize,
) -> VisibleLines {
    if vis.last().is_none_or(|&l| l < total_lines) {
        VisibleLines::Filtered(Arc::clone(vis))
    } else {
        let valid_end = vis.partition_point(|&l| l < total_lines);
        VisibleLines::Filtered(Arc::from(vis[..valid_end].to_vec()))
    }
}

pub(super) fn hash_collapsed_folds(collapsed: &HashSet<usize>) -> u64 {
    let mut acc = 0u64;
    for &line in collapsed {
        acc = acc.wrapping_add((line as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    }
    acc
}

pub(super) fn hash_fold_regions(folds: &[FoldRegion]) -> u64 {
    let mut acc = 0u64;
    for (i, f) in folds.iter().enumerate() {
        let mix = (f.start_line as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (f.end_line as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
            ^ (i as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
        acc = acc.rotate_left(13).wrapping_add(mix);
    }
    acc
}

/// Complete cache key for [`SoftWrapLayout`], including custom and syntax fold regions so
/// toggling diff/JSON folds never leaves stale wrapped rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SoftWrapCacheKey {
    pub(super) buf_version: u64,
    pub(super) wrap_cols: usize,
    pub(super) tab_width: usize,
    pub(super) total_lines: usize,
    pub(super) collapsed_count: usize,
    pub(super) collapsed_hash: u64,
    pub(super) custom_folds_count: usize,
    pub(super) custom_folds_hash: u64,
    pub(super) snap_folds_count: usize,
    pub(super) snap_folds_hash: u64,
    pub(super) filter_gen: u64,
}

#[derive(Debug)]
pub(super) struct SoftWrapLayout {
    key: SoftWrapCacheKey,
    pub(super) rows: Vec<DisplayRow>,
    pub(super) line_first_row: Vec<usize>,
    pub(super) row_lines: Vec<usize>,
}

impl SoftWrapLayout {
    pub(super) fn matches_key(&self, key: SoftWrapCacheKey) -> bool {
        self.key == key
    }

    pub(super) fn build(
        buf: &TextBuffer,
        visible_lines: &VisibleLines,
        key: SoftWrapCacheKey,
    ) -> Self {
        let total_lines = buf.len_lines();
        let vis_count = visible_lines.len();
        let mut rows = Vec::with_capacity(vis_count);
        let mut row_lines = Vec::with_capacity(vis_count);
        let mut line_first_row = vec![usize::MAX; total_lines];

        for i in 0..vis_count {
            let Some(line_idx) = visible_lines.row_to_line(i) else {
                break;
            };
            if line_idx < total_lines {
                line_first_row[line_idx] = rows.len();
            }
            let line_cow = buf.line_cow_no_nl(line_idx);
            let segs = wrap_line_segments(&line_cow, key.wrap_cols, key.tab_width);
            let last_idx = segs.len().saturating_sub(1);
            for (seg_index, seg) in segs.into_iter().enumerate() {
                rows.push(DisplayRow {
                    line_idx,
                    seg_index,
                    start_char: seg.start_char,
                    end_char: seg.end_char,
                    start_byte: seg.start_byte,
                    end_byte: seg.end_byte,
                    visual_width: seg.visual_width,
                    is_last_seg: seg_index == last_idx,
                });
                row_lines.push(line_idx);
            }
        }

        Self {
            key,
            rows,
            line_first_row,
            row_lines,
        }
    }

    pub(super) fn row_for_line(&self, line: usize) -> usize {
        self.line_first_row
            .get(line)
            .copied()
            .filter(|&r| r != usize::MAX)
            .unwrap_or_else(|| self.row_lines.partition_point(|&l| l < line))
    }

    pub(super) fn row_for_line_col(&self, line: usize, col: usize) -> usize {
        let mut r = self.row_for_line(line);
        while let Some(drow) = self.rows.get(r) {
            if drow.line_idx != line || drow.is_last_seg || col < drow.end_char {
                break;
            }
            r += 1;
        }
        r
    }
}

/// Geometry inputs required to compute viewport gutter and text rectangles.
#[derive(Debug, Clone, Copy)]
pub(super) struct GutterMetricsInput {
    pub(super) full_rect: Rect,
    pub(super) total_lines: usize,
    pub(super) char_width: f32,
    pub(super) scale: f32,
    pub(super) show_line_numbers: bool,
    pub(super) show_blame: bool,
    pub(super) has_blame_lines: bool,
    pub(super) compact_embed: bool,
    pub(super) has_custom_folds: bool,
}

/// Computed horizontal zones and screen rectangles for left gutter, text area, and right gutter.
#[derive(Debug, Clone, Copy)]
pub(super) struct GutterMetrics {
    pub(super) blame_width: f32,
    pub(super) line_num_w: f32,
    pub(super) line_num_right_pad: f32,
    pub(super) code_pad_x: f32,
    pub(super) gutter_rect: Rect,
    pub(super) text_rect: Rect,
    pub(super) right_gutter_rect: Rect,
}

impl GutterMetrics {
    pub(super) fn compute(input: GutterMetricsInput) -> Self {
        let mut blame_width = if input.show_blame && input.has_blame_lines && !input.compact_embed {
            (185.0 * input.scale).round()
        } else {
            0.0
        };
        let line_num_digits = decimal_digit_count(input.total_lines).max(3);
        let line_num_right_pad = (10.0 * input.scale).round();
        let line_num_w = if input.show_line_numbers {
            (line_num_digits as f32 * input.char_width) + (22.0 * input.scale).round()
        } else {
            10.0
        };
        let fold_vcs_w = if input.compact_embed {
            if input.has_custom_folds {
                (18.0 * input.scale).round()
            } else {
                10.0
            }
        } else {
            (22.0 * input.scale).round()
        };
        let raw_left_gutter_w = blame_width + line_num_w + fold_vcs_w;
        let right_gutter_w = if input.compact_embed {
            10.0
        } else {
            (16.0 * input.scale).round().max(16.0)
        };
        let max_left_gutter_w = (input.full_rect.width() - right_gutter_w - 20.0).max(0.0);
        let left_gutter_w = raw_left_gutter_w.min(max_left_gutter_w);
        if raw_left_gutter_w > max_left_gutter_w {
            blame_width = blame_width.min((max_left_gutter_w - (line_num_w + fold_vcs_w)).max(0.0));
        }
        let code_pad_x = (14.0 * input.scale).round();

        let text_min_x = (input.full_rect.min.x + left_gutter_w).min(input.full_rect.max.x);
        let text_max_x =
            (input.full_rect.max.x - right_gutter_w).clamp(text_min_x, input.full_rect.max.x);
        let text_rect = Rect::from_min_max(
            Pos2::new(text_min_x, input.full_rect.min.y),
            Pos2::new(text_max_x, input.full_rect.max.y),
        );
        let gutter_rect = Rect::from_min_max(
            input.full_rect.min,
            Pos2::new(text_rect.min.x, input.full_rect.max.y),
        );
        let right_gutter_rect = Rect::from_min_max(
            Pos2::new(text_rect.max.x, input.full_rect.min.y),
            input.full_rect.max,
        );

        Self {
            blame_width,
            line_num_w,
            line_num_right_pad,
            code_pad_x,
            gutter_rect,
            text_rect,
            right_gutter_rect,
        }
    }
}

/// Metrics for translating screen pointer coordinates to `(line_idx, char_col, visual_col)`.
#[derive(Debug, Clone, Copy)]
pub(super) struct PointerHitMetrics {
    pub(super) text_min: Pos2,
    pub(super) code_pad_x: f32,
    pub(super) scroll_x: f32,
    pub(super) scroll_y: f32,
    pub(super) line_height: f32,
    pub(super) char_width: f32,
    pub(super) tab_width: usize,
}

/// Maps a screen pointer position to `(buffer_line, char_col, line_visual_col)`,
/// honoring folds, live log filters, tabs, wide graphemes, and soft-wrap segments.
pub(super) fn pos_to_line_col_and_vcol(
    buf: &TextBuffer,
    visible_lines: &VisibleLines,
    wrap_layout: Option<&SoftWrapLayout>,
    m: PointerHitMetrics,
    pos: Pos2,
) -> (usize, usize, usize) {
    let rel_y = (pos.y - m.text_min.y + m.scroll_y).max(0.0);
    let row = (rel_y / m.line_height).floor() as usize;
    let rel_x = (pos.x - (m.text_min.x + m.code_pad_x) + m.scroll_x).max(0.0);
    let local_vcol = (rel_x / m.char_width).round() as usize;
    if let Some(w) = wrap_layout {
        if let Some(drow) = w.rows.get(row.min(w.rows.len().saturating_sub(1))).copied() {
            let line_cow = buf.line_cow_no_nl(drow.line_idx);
            let sb = drow.start_byte.min(line_cow.len());
            let eb = drow.end_byte.min(line_cow.len());
            let seg_str = &line_cow[sb..eb];
            let local_char = visual_col_to_char_col(seg_str, local_vcol, m.tab_width);
            let char_col = drow.start_char + local_char;
            let line_vcol = char_col_to_visual_col(&line_cow, char_col, m.tab_width);
            return (drow.line_idx, char_col, line_vcol);
        }
        return (0, 0, 0);
    }
    let line_idx = if visible_lines.is_empty() {
        0
    } else {
        visible_lines
            .row_to_line(row.min(visible_lines.len() - 1))
            .unwrap_or(0)
    };
    let line_cow = buf.line_cow_no_nl(line_idx);
    let char_col = visual_col_to_char_col(&line_cow, local_vcol, m.tab_width);
    (line_idx, char_col, local_vcol)
}

/// Finds the first sorted [`GutterHunk`] covering `line_idx` in `O(log H)` time via `partition_point`.
pub(super) fn find_gutter_hunk_for_line(
    gutter_hunks: &[GutterHunk],
    line_idx: usize,
    total_lines: usize,
    is_continuation: bool,
) -> Option<&GutterHunk> {
    if gutter_hunks.is_empty() {
        return None;
    }
    let last_line = total_lines.saturating_sub(1);
    let start_idx = gutter_hunks.partition_point(|h| {
        let eff_end = if h.kind == HunkKind::Removed {
            h.start_line.min(last_line).saturating_add(1)
        } else {
            h.end_line
        };
        eff_end <= line_idx
    });
    for hunk in &gutter_hunks[start_idx..] {
        let eff_start = if hunk.kind == HunkKind::Removed {
            hunk.start_line.min(last_line)
        } else {
            hunk.start_line
        };
        if eff_start > line_idx {
            break;
        }
        let matches = if hunk.kind == HunkKind::Removed {
            !is_continuation && line_idx == eff_start
        } else {
            line_idx >= hunk.start_line && line_idx < hunk.end_line
        };
        if matches {
            return Some(hunk);
        }
    }
    None
}

/// Pixel-buckets `count` sorted line indices (returned by `line_at(idx)`) into at most
/// `ceil(track_height / bucket_px)` distinct `y` coordinates so 100k+ matches never emit
/// redundant overlapping scrollbar ticks.
pub(super) fn bucket_scrollbar_sorted_lines(
    count: usize,
    line_at: impl Fn(usize) -> usize,
    total_lines: usize,
    track_min_y: f32,
    track_height: f32,
    bucket_px: f32,
) -> Vec<f32> {
    if count == 0 || track_height <= 0.0 || bucket_px <= 0.0 {
        return Vec::new();
    }
    let denom = total_lines.max(1) as f32;
    let max_buckets = (track_height / bucket_px).ceil().max(1.0) as usize;
    let mut out = Vec::with_capacity(count.min(max_buckets));
    let mut last_bucket: Option<usize> = None;

    if count <= max_buckets.saturating_mul(4) {
        for i in 0..count {
            let y_rel = (line_at(i) as f32 / denom) * track_height;
            let bucket = (y_rel / bucket_px).floor().max(0.0) as usize;
            if last_bucket != Some(bucket) {
                last_bucket = Some(bucket);
                out.push(track_min_y + y_rel);
            }
        }
        return out;
    }

    let mut idx = 0usize;
    while idx < count {
        let line = line_at(idx);
        let y_rel = (line as f32 / denom) * track_height;
        let bucket = (y_rel / bucket_px).floor().max(0.0) as usize;
        if last_bucket != Some(bucket) {
            last_bucket = Some(bucket);
            out.push(track_min_y + y_rel);
        }
        let next_y_rel = (bucket + 1) as f32 * bucket_px;
        let next_line = ((next_y_rel / track_height) * denom).floor().max(0.0) as usize;
        let target_line = next_line.max(line.saturating_add(1));
        // Binary search in `(idx + 1)..count` for first index with `line_at(i) >= target_line`.
        let mut lo = idx + 1;
        let mut hi = count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if line_at(mid) < target_line {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        idx = lo;
    }
    out
}

/// Pixel-buckets sorted find-match line positions into at most `ceil(track_height / bucket_px)`
/// distinct `y` coordinates so 100k+ matches never emit redundant overlapping scrollbar ticks.
pub(super) fn bucket_scrollbar_match_ys(
    matches: &[MatchSpan],
    total_lines: usize,
    track_min_y: f32,
    track_height: f32,
    bucket_px: f32,
) -> Vec<f32> {
    bucket_scrollbar_sorted_lines(
        matches.len(),
        |i| matches[i].line,
        total_lines,
        track_min_y,
        track_height,
        bucket_px,
    )
}
