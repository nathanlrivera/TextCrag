//! Reusable GPU-painted `EditorViewport`:
//! powers main editor splits, `Find in Files` live editable preview,
//! Side-by-Side Diff panes, and 3-Way Merge panes!

mod find_bar;
mod gutters_and_overlays;
mod keyboard_and_menus;
mod layout;
mod log_filter_state;
mod paint;

#[cfg(test)]
mod tests;

pub(crate) use self::find_bar::InFileFindState;
pub(crate) use self::layout::build_visible_lines;
pub(crate) use self::log_filter_state::LiveLogFilterState;
pub(crate) use self::paint::{paint_highlighted_line_segment, LinePaintStyle};

use self::find_bar::{render_find_replace_overlay, syntax_snapshot_cache_key, SyntaxCacheKey};
use self::gutters_and_overlays::{
    paint_right_gutter, paint_vcs_popup, OverlayPopupCtx, RightGutterCtx,
};
use self::keyboard_and_menus::{
    handle_editor_keyboard, show_editor_context_menu, EditorKeyboardCtx,
};
use self::layout::{
    build_visible_lines_compact, build_visible_lines_from_log_filter, hash_collapsed_folds,
    hash_fold_regions, max_scroll_y, pos_to_line_col_and_vcol, unfold_enclosing_folds,
    visible_row_for_line, FoldedLinesCacheKey, GutterMetrics, GutterMetricsInput,
    PointerHitMetrics, SoftWrapCacheKey, SoftWrapLayout, VisibleLines,
};
use self::log_filter_state::{render_binary_file_banner, render_large_or_log_banner};
use self::paint::{paint_editor_canvas, CachedLargeSlice, EditorRowsPaintCtx};
use crate::theme::ThemePalette;
use crate::widgets::image_viewer::{ImageTextureCache, ImageViewState};
use crate::widgets::markdown_preview::MarkdownViewState;
use crag_core::edit_ops::rectangular_select;
use crag_core::{word_range_at, ActionId, AppConfig, Caret, CaretSet, KeymapRegistry, TextBuffer};
use crag_syntax::{FoldRegion, LanguageId, SyntaxSnapshot};
use crag_vcs::{BlameLine, GutterHunk, InlineSpan};
use egui::{Color32, FontId, Key, PointerButton, Pos2, Rect, Sense, Ui};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Canonical editor line height shared between `EditorViewport` rendering and `scroll_to_line` jumps.
pub(crate) fn editor_line_height(cfg: &AppConfig) -> f32 {
    crate::theme::editor_line_height(cfg)
}

/// Pixel-snapped horizontal cell width matching `epaint`'s per-glyph `round_to_pixel`
/// advance in `painter.text(...)`, preventing drift between syntax runs, carets,
/// selections, and diff highlights at any font size or DPI scale.
pub(crate) fn editor_char_width(ui: &Ui, font_id: &FontId) -> f32 {
    ui.fonts_mut(|f| f.glyph_width(font_id, 'M')).max(6.0)
}

/// Vertical offset from row top `y` to `Align2::LEFT_TOP` text origin so glyphs are
/// vertically centered inside `[y .. y + line_height]` using the font's actual `row_height`
/// (matching `Align2::RIGHT_CENTER` gutter line numbers).
pub(crate) fn editor_text_y_offset(ui: &Ui, font_id: &FontId, line_height: f32) -> f32 {
    let font_row_h = ui.fonts_mut(|f| f.row_height(font_id));
    let ppp = ui.ctx().pixels_per_point().max(1.0);
    (((line_height - font_row_h) * 0.5) * ppp).round() / ppp
}

#[derive(Debug, Clone)]
pub(crate) struct EditorViewState {
    pub(crate) carets: CaretSet,
    pub(crate) scroll_y: f32,
    pub(crate) scroll_x: f32,
    pub(crate) collapsed_folds: HashSet<usize>,
    pub(crate) custom_folds: Vec<FoldRegion>,
    pub(crate) find_bar: InFileFindState,
    pub(crate) log_filter: LiveLogFilterState,
    pub(crate) show_blame: bool,
    pub(crate) active_vcs_popup_hunk: Option<usize>,
    pub(crate) staged_hunk_ids: Arc<HashSet<usize>>,
    pub(crate) image_view: ImageViewState,
    pub(crate) image_textures: ImageTextureCache,
    pub(crate) markdown_view: MarkdownViewState,
    drag_anchor_line_col: Option<(usize, usize)>,
    rect_dragging: bool,
    /// Active OS IME composition preedit text painted inline at the primary caret.
    ime_preedit: Option<String>,
    large_slice_cache: Option<Arc<CachedLargeSlice>>,
    folded_lines_cache: Option<(FoldedLinesCacheKey, Arc<Vec<usize>>)>,
    soft_wrap_cache: Option<Arc<SoftWrapLayout>>,
    cached_snap_folds_key: Option<SyntaxCacheKey>,
    cached_snap_folds: Arc<[FoldRegion]>,
}

impl Default for EditorViewState {
    fn default() -> Self {
        Self {
            carets: CaretSet::single(0),
            scroll_y: 0.0,
            scroll_x: 0.0,
            collapsed_folds: HashSet::new(),
            custom_folds: Vec::new(),
            find_bar: InFileFindState::default(),
            log_filter: LiveLogFilterState::default(),
            show_blame: false,
            active_vcs_popup_hunk: None,
            staged_hunk_ids: Arc::new(HashSet::new()),
            image_view: ImageViewState::default(),
            image_textures: ImageTextureCache::default(),
            markdown_view: MarkdownViewState::default(),
            drag_anchor_line_col: None,
            rect_dragging: false,
            ime_preedit: None,
            large_slice_cache: None,
            folded_lines_cache: None,
            soft_wrap_cache: None,
            cached_snap_folds_key: None,
            cached_snap_folds: Arc::from([]),
        }
    }
}

impl EditorViewState {
    /// Returns the buffer line index for every visual display row when Soft-Wrap is active
    /// (repeating wrapped line indices once per wrapped row so diff hunk connectors align).
    pub(crate) fn display_line_indices(&self) -> Option<&[usize]> {
        self.soft_wrap_cache
            .as_ref()
            .map(|c| c.row_lines.as_slice())
    }

    pub(crate) fn snap_folds_arc(&self) -> Arc<[FoldRegion]> {
        Arc::clone(&self.cached_snap_folds)
    }

    pub(super) fn sync_snap_folds(&mut self, snap: &SyntaxSnapshot) {
        let key = syntax_snapshot_cache_key(Some(snap));
        if self.cached_snap_folds_key != key {
            self.cached_snap_folds_key = key;
            self.cached_snap_folds = Arc::from(snap.folds.as_slice());
        }
    }

    pub(super) fn display_row_for_line(&self, line: usize, visible_lines: &VisibleLines) -> usize {
        if let Some(ref wrap) = self.soft_wrap_cache {
            return wrap.row_for_line(line);
        }
        visible_lines
            .line_to_row(line)
            .unwrap_or_else(|| visible_lines.line_to_row_or_insert(line))
    }

    #[cfg(test)]
    pub(crate) fn ensure_caret_visible(
        &mut self,
        buf: &TextBuffer,
        viewport_height: f32,
        line_height: f32,
    ) {
        let all = VisibleLines::Unfolded(buf.len_lines());
        self.ensure_caret_visible_in_view(buf, &all, viewport_height, line_height);
    }

    pub(super) fn ensure_caret_visible_in_view(
        &mut self,
        buf: &TextBuffer,
        visible_lines: &VisibleLines,
        viewport_height: f32,
        line_height: f32,
    ) {
        let (line, col) = buf.char_to_line_col(self.carets.primary().head);
        let display_row = if let Some(ref wrap) = self.soft_wrap_cache {
            wrap.row_for_line_col(line, col)
        } else {
            visible_lines
                .line_to_row(line)
                .unwrap_or_else(|| visible_lines.line_to_row_or_insert(line))
        };
        let y = display_row as f32 * line_height;
        let margin = (line_height * 2.0).min(((viewport_height - line_height) * 0.5).max(0.0));
        if y < self.scroll_y + margin {
            self.scroll_y = (y - margin).max(0.0);
        } else if y + line_height > self.scroll_y + viewport_height - margin {
            self.scroll_y = (y + line_height - viewport_height + margin).max(0.0);
        }
    }

    fn scroll_to_line_impl(
        &mut self,
        line: usize,
        line_height: f32,
        snap_folds_override: Option<&[FoldRegion]>,
    ) {
        let snap_folds: Arc<[FoldRegion]> = match snap_folds_override {
            Some(folds) => Arc::from(folds),
            None => Arc::clone(&self.cached_snap_folds),
        };
        let mut unfolded = false;
        if self.log_filter.visible_lines.is_none() && !self.collapsed_folds.is_empty() {
            unfolded = unfold_enclosing_folds(
                line,
                &snap_folds,
                &self.custom_folds,
                &mut self.collapsed_folds,
            );
            if unfolded {
                self.soft_wrap_cache = None;
            }
        }

        let row = if !unfolded {
            if let Some(ref wrap) = self.soft_wrap_cache {
                wrap.row_for_line(line)
            } else if let Some(ref vis) = self.log_filter.visible_lines {
                vis.binary_search(&line)
                    .unwrap_or_else(|ins| ins.min(vis.len().saturating_sub(1)))
            } else {
                visible_row_for_line(line, &snap_folds, &self.custom_folds, &self.collapsed_folds)
            }
        } else {
            visible_row_for_line(line, &snap_folds, &self.custom_folds, &self.collapsed_folds)
        };
        self.scroll_y = (row.saturating_sub(4) as f32 * line_height).max(0.0);
    }

    /// Scrolls the viewport so `line` is near the top, unfolding any enclosing collapsed fold
    /// and mapping through active folds, live log filter rows, or soft-wrap rows.
    pub(crate) fn scroll_to_line(&mut self, line: usize, line_height: f32) {
        self.scroll_to_line_impl(line, line_height, None);
    }

    /// Variant of [`Self::scroll_to_line`] that uses an explicit `snap_folds` slice when called
    /// before a viewport frame has synced `SyntaxSnapshot::folds`.
    #[cfg(test)]
    pub(super) fn scroll_to_line_with_folds(
        &mut self,
        line: usize,
        line_height: f32,
        snap_folds: &[FoldRegion],
    ) {
        self.scroll_to_line_impl(line, line_height, Some(snap_folds));
    }

    fn folded_cache_matches(&self, total_lines: usize) -> Option<&[usize]> {
        let (key, cached) = self.folded_lines_cache.as_ref()?;
        if key.total_lines == total_lines
            && key.collapsed_len == self.collapsed_folds.len()
            && key.collapsed_hash == hash_collapsed_folds(&self.collapsed_folds)
            && key.custom_folds_len == self.custom_folds.len()
            && key.custom_folds_hash == hash_fold_regions(&self.custom_folds)
            && key.snap_folds_len == self.cached_snap_folds.len()
            && key.snap_folds_hash == hash_fold_regions(&self.cached_snap_folds)
        {
            Some(cached.as_slice())
        } else {
            None
        }
    }

    /// Maps the current `scroll_y` to a continuous 0-based source buffer line in
    /// `0.0..=total_lines.saturating_sub(1) as f32`, accounting for soft-wrap,
    /// live log filtering, and collapsed fold regions.
    pub(crate) fn top_source_line_f32(&self, total_lines: usize, line_height: f32) -> f32 {
        if total_lines <= 1 || !line_height.is_finite() || line_height <= 0.0 {
            return 0.0;
        }
        let max_line = total_lines.saturating_sub(1) as f32;
        if self.scroll_y.is_nan() {
            return 0.0;
        }
        let row_f = if self.scroll_y.is_infinite() {
            if self.scroll_y.is_sign_positive() {
                f32::INFINITY
            } else {
                0.0
            }
        } else {
            (self.scroll_y / line_height).max(0.0)
        };

        if let Some(ref wrap) = self.soft_wrap_cache {
            let valid_end = wrap.row_lines.partition_point(|&l| l < total_lines);
            return display_row_to_source_line(row_f, &wrap.row_lines[..valid_end], total_lines);
        }
        if let Some(ref vis) = self.log_filter.visible_lines {
            let valid_end = vis.partition_point(|&l| l < total_lines);
            return display_row_to_source_line(row_f, &vis[..valid_end], total_lines);
        }
        if !self.collapsed_folds.is_empty() {
            if let Some(cached) = self.folded_cache_matches(total_lines) {
                return display_row_to_source_line(row_f, cached, total_lines);
            }
            if let VisibleLines::Folded(rows) = build_visible_lines_compact(
                total_lines,
                &self.cached_snap_folds,
                &self.custom_folds,
                &self.collapsed_folds,
            ) {
                return display_row_to_source_line(row_f, &rows, total_lines);
            }
        }
        if row_f.is_infinite() {
            max_line
        } else {
            row_f.clamp(0.0, max_line)
        }
    }

    /// Maps a continuous 0-based `source_line` to a clamped vertical `scroll_y` offset in
    /// `0.0..=max_scroll_y`, accounting for soft-wrap, live log filtering, collapsed folds,
    /// and the viewport's scroll-past-end fraction.
    pub(crate) fn scroll_y_for_source_line_f32(
        &self,
        source_line: f32,
        total_lines: usize,
        line_height: f32,
        viewport_height: f32,
    ) -> f32 {
        if total_lines == 0 || !line_height.is_finite() || line_height <= 0.0 {
            return 0.0;
        }
        let vh = if viewport_height.is_nan() || viewport_height < 0.0 {
            0.0
        } else if viewport_height.is_infinite() {
            return 0.0;
        } else {
            viewport_height
        };
        let max_line = total_lines.saturating_sub(1) as f32;
        let src_clamped = if source_line.is_nan() || source_line <= 0.0 {
            0.0
        } else if source_line.is_infinite() {
            max_line
        } else {
            source_line.clamp(0.0, max_line)
        };

        let (row_f, total_display_rows) = if let Some(ref wrap) = self.soft_wrap_cache {
            let valid_end = wrap.row_lines.partition_point(|&l| l < total_lines);
            let rows = &wrap.row_lines[..valid_end];
            (
                source_line_to_display_row(src_clamped, rows, total_lines),
                rows.len(),
            )
        } else if let Some(ref vis) = self.log_filter.visible_lines {
            let valid_end = vis.partition_point(|&l| l < total_lines);
            let rows = &vis[..valid_end];
            (
                source_line_to_display_row(src_clamped, rows, total_lines),
                rows.len(),
            )
        } else if !self.collapsed_folds.is_empty() {
            if let Some(cached) = self.folded_cache_matches(total_lines) {
                (
                    source_line_to_display_row(src_clamped, cached, total_lines),
                    cached.len(),
                )
            } else if let VisibleLines::Folded(rows) = build_visible_lines_compact(
                total_lines,
                &self.cached_snap_folds,
                &self.custom_folds,
                &self.collapsed_folds,
            ) {
                (
                    source_line_to_display_row(src_clamped, &rows, total_lines),
                    rows.len(),
                )
            } else {
                (src_clamped, total_lines)
            }
        } else {
            (src_clamped, total_lines)
        };

        let raw_limit = max_scroll_y(total_display_rows, line_height, vh);
        let limit = if raw_limit.is_finite() {
            raw_limit.max(0.0)
        } else {
            0.0
        };
        let y = row_f * line_height;
        if y.is_finite() {
            y.clamp(0.0, limit)
        } else {
            limit
        }
    }
}

fn display_row_to_source_line(row_f: f32, rows: &[usize], total_lines: usize) -> f32 {
    if total_lines <= 1 || rows.is_empty() || row_f.is_nan() {
        return 0.0;
    }
    let max_line = total_lines.saturating_sub(1) as f32;
    if row_f <= 0.0 {
        return (rows[0] as f32).clamp(0.0, max_line);
    }
    if row_f.is_infinite() || row_f >= rows.len() as f32 {
        return max_line;
    }
    let row_idx = (row_f.floor() as usize).min(rows.len() - 1);
    let line = rows[row_idx];
    let r_start = rows.partition_point(|&l| l < line);
    let r_end = rows.partition_point(|&l| l <= line);
    let run_len = r_end.saturating_sub(r_start).max(1) as f32;
    let next_line = if r_end < rows.len() {
        rows[r_end] as f32
    } else {
        max_line
    };
    let frac = ((row_f - r_start as f32) / run_len).clamp(0.0, 1.0);
    let line_f = line as f32;
    (line_f + frac * (next_line - line_f).max(0.0)).clamp(0.0, max_line)
}

fn source_line_to_display_row(src_clamped: f32, rows: &[usize], total_lines: usize) -> f32 {
    if total_lines <= 1 || rows.is_empty() || src_clamped.is_nan() || src_clamped <= 0.0 {
        return 0.0;
    }
    let first_line = rows[0] as f32;
    if src_clamped <= first_line {
        return 0.0;
    }
    let max_line = total_lines.saturating_sub(1) as f32;
    let target_floor = src_clamped.floor() as usize;
    let r_end = rows.partition_point(|&l| l <= target_floor);
    if r_end == 0 {
        return 0.0;
    }
    let line = rows[r_end - 1];
    let r_start = rows.partition_point(|&l| l < line);
    let run_len = r_end.saturating_sub(r_start).max(1) as f32;
    let line_f = line as f32;
    if r_end < rows.len() {
        let next_line = rows[r_end] as f32;
        let span = (next_line - line_f).max(1.0);
        let frac = ((src_clamped - line_f) / span).clamp(0.0, 1.0);
        r_start as f32 + frac * run_len
    } else if max_line > line_f {
        let frac = ((src_clamped - line_f) / (max_line - line_f)).clamp(0.0, 1.0);
        r_start as f32 + frac * run_len
    } else {
        r_start as f32
    }
}

/// Optional per-line overlay styling passed by Diff Viewer & 3-Way Merge panes.
#[derive(Default)]
pub(crate) struct DiffLineOverlay {
    pub(crate) line_bgs: HashMap<usize, Color32>,
    pub(crate) inline_spans: HashMap<usize, (Color32, Vec<InlineSpan>)>,
    /// Zero-height horizontal seam markers at a line boundary (e.g. pure deletion on right pane
    /// or pure addition on left pane). Key `total_lines` paints at the bottom of the final line.
    pub(crate) boundary_lines: HashMap<usize, Color32>,
    /// Right-scrollbar overview ticks `(start_line, end_line, color)` for diff hunks.
    pub(crate) overview_markers: Vec<(usize, usize, Color32)>,
}

pub(crate) struct EditorViewportContext<'a> {
    pub(crate) cfg: &'a AppConfig,
    pub(crate) keymap: &'a KeymapRegistry,
    pub(crate) pal: &'a ThemePalette,
    pub(crate) snap: &'a SyntaxSnapshot,
    pub(crate) gutter_hunks: &'a [GutterHunk],
    pub(crate) blame_lines: &'a [BlameLine],
    pub(crate) diff_overlay: Option<&'a DiffLineOverlay>,
    pub(crate) is_focused: bool,
    pub(crate) allow_input: bool,
    pub(crate) compact_embed: bool,
    pub(crate) can_show_git_history: bool,
}

#[derive(Default)]
pub(crate) struct EditorViewportOutcome {
    pub(crate) clicked_focus: bool,
    pub(crate) edited: bool,
    pub(crate) caret_moved: bool,
    pub(crate) pre_input_scroll_y: f32,
    pub(crate) max_scroll_y: f32,
    pub(crate) rollback_hunk: Option<crag_vcs::HunkSelection>,
    pub(crate) stage_hunk: Option<crag_vcs::HunkSelection>,
    pub(crate) unstage_hunk: Option<crag_vcs::HunkSelection>,
    pub(crate) stage_file_requested: bool,
    pub(crate) copy_old_text: Option<String>,
    pub(crate) jump_to_commit_oid: Option<String>,
    pub(crate) select_all_find_matches: bool,
    pub(crate) toggle_follow_tail: bool,
    pub(crate) export_filtered_to_tab: bool,
    pub(crate) toggle_bookmark_line: Option<usize>,
    pub(crate) copy_path_with_line: Option<usize>,
    pub(crate) copy_text_with_status: Option<(String, String)>,
    pub(crate) dispatched_actions: Vec<ActionId>,
}

pub(super) fn build_visible_lines_for_viewport(
    buf: &TextBuffer,
    view: &mut EditorViewState,
    ctx_data: &EditorViewportContext<'_>,
) -> VisibleLines {
    let total_lines = buf.len_lines();
    if let Some(ref vis) = view.log_filter.visible_lines {
        build_visible_lines_from_log_filter(vis, total_lines)
    } else if view.collapsed_folds.is_empty() {
        view.folded_lines_cache = None;
        VisibleLines::Unfolded(total_lines)
    } else {
        let key = FoldedLinesCacheKey {
            buf_version: buf.version,
            total_lines,
            snap_folds_len: ctx_data.snap.folds.len(),
            snap_folds_hash: hash_fold_regions(&ctx_data.snap.folds),
            custom_folds_len: view.custom_folds.len(),
            custom_folds_hash: hash_fold_regions(&view.custom_folds),
            collapsed_len: view.collapsed_folds.len(),
            collapsed_hash: hash_collapsed_folds(&view.collapsed_folds),
        };
        if let Some((cached_key, ref cached_arc)) = view.folded_lines_cache {
            if cached_key == key {
                return VisibleLines::Folded(Arc::clone(cached_arc));
            }
        }
        let built = build_visible_lines_compact(
            total_lines,
            &ctx_data.snap.folds,
            &view.custom_folds,
            &view.collapsed_folds,
        );
        if let VisibleLines::Folded(ref arc) = built {
            view.folded_lines_cache = Some((key, Arc::clone(arc)));
        }
        built
    }
}

struct WrapSyncParams<'a> {
    visible_lines: &'a VisibleLines,
    snap_folds: &'a [FoldRegion],
    cfg: &'a AppConfig,
    text_rect_w: f32,
    code_pad_x: f32,
    char_width: f32,
    tab_width: usize,
}

fn sync_wrap_layout(
    buf: &TextBuffer,
    view: &mut EditorViewState,
    params: &WrapSyncParams<'_>,
) -> Option<Arc<SoftWrapLayout>> {
    let total_lines = buf.len_lines();
    if params.cfg.soft_wrap && !buf.is_large_file {
        let wrap_cols = ((params.text_rect_w - params.code_pad_x * 2.0) / params.char_width)
            .floor()
            .max(12.0) as usize;
        let key = SoftWrapCacheKey {
            buf_version: buf.version,
            wrap_cols,
            tab_width: params.tab_width,
            total_lines,
            collapsed_count: view.collapsed_folds.len(),
            collapsed_hash: hash_collapsed_folds(&view.collapsed_folds),
            custom_folds_count: view.custom_folds.len(),
            custom_folds_hash: hash_fold_regions(&view.custom_folds),
            snap_folds_count: params.snap_folds.len(),
            snap_folds_hash: hash_fold_regions(params.snap_folds),
            filter_gen: view.log_filter.filter_gen,
        };
        let cache_hit = view
            .soft_wrap_cache
            .as_ref()
            .is_some_and(|c| c.matches_key(key));
        if !cache_hit {
            view.soft_wrap_cache = Some(Arc::new(SoftWrapLayout::build(
                buf,
                params.visible_lines,
                key,
            )));
        }
        view.scroll_x = 0.0;
        view.soft_wrap_cache.clone()
    } else {
        view.soft_wrap_cache = None;
        None
    }
}

pub(crate) fn show_editor_viewport(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    buf: &mut TextBuffer,
    view: &mut EditorViewState,
    ctx_data: &EditorViewportContext<'_>,
) -> EditorViewportOutcome {
    let mut outcome = EditorViewportOutcome::default();
    let pal = ctx_data.pal;
    let cfg = ctx_data.cfg;
    let modal_open = crate::theme::background_blocked_by_modal(ui);
    view.sync_snap_folds(ctx_data.snap);
    if view.find_bar.open {
        view.find_bar.sync_if_stale(buf, Some(ctx_data.snap));
    }

    // 1a. Optional Binary File Read-Only Hex Preview / Image Fallback Banner
    if !ctx_data.compact_embed && (buf.is_binary || view.image_view.show_hex_fallback) {
        render_binary_file_banner(
            ui,
            buf,
            view,
            !modal_open && (ctx_data.allow_input || ctx_data.is_focused),
            pal,
        );
    }

    // 1b. Optional Large File / Live Log Viewer & Regex Filter Banner
    let filter_updated = view.log_filter.sync_with_ctx(buf, Some(ui.ctx()));
    let is_log_file = buf.title.to_ascii_lowercase().ends_with(".log")
        || (ctx_data.snap.language == LanguageId::PlainLog && buf.follow_tail);
    if !ctx_data.compact_embed
        && (buf.is_large_file || is_log_file || !view.log_filter.opts.query.is_empty())
    {
        render_large_or_log_banner(
            ui,
            &id_salt,
            buf,
            view,
            !modal_open && (ctx_data.allow_input || ctx_data.is_focused),
            pal,
            &mut outcome,
        );
    }

    let font_size = cfg.font_size.clamp(9.0, 32.0);
    let font_id = FontId::monospace(font_size);
    let line_height = editor_line_height(cfg);
    let ppp = ui.ctx().pixels_per_point().max(1.0);
    let char_width = editor_char_width(ui, &font_id);
    let text_y_off = editor_text_y_offset(ui, &font_id, line_height);
    let tab_width = buf.indent_style.width();

    let mut total_lines = buf.len_lines();
    let mut visible_lines = build_visible_lines_for_viewport(buf, view, ctx_data);

    let avail = ui.available_rect_before_wrap();
    let (full_rect, resp) = ui
        .push_id(&id_salt, |ui| {
            ui.allocate_exact_size(
                avail.size().max(egui::vec2(80.0, 60.0)),
                Sense::CLICK | Sense::DRAG,
            )
        })
        .inner;
    if !modal_open && (resp.clicked() || resp.drag_started() || resp.secondary_clicked()) {
        outcome.clicked_focus = true;
    }

    let gutter = GutterMetrics::compute(GutterMetricsInput {
        full_rect,
        total_lines,
        char_width,
        scale: pal.m.scale,
        show_line_numbers: cfg.show_line_numbers,
        show_blame: view.show_blame,
        has_blame_lines: !ctx_data.blame_lines.is_empty(),
        compact_embed: ctx_data.compact_embed,
        has_custom_folds: !view.custom_folds.is_empty(),
    });
    let text_rect = gutter.text_rect;
    let code_pad_x = gutter.code_pad_x;

    // Optional Soft-Wrap layout cache (disabled automatically on large files > 2 MB)
    let mut wrap_layout = sync_wrap_layout(
        buf,
        view,
        &WrapSyncParams {
            visible_lines: &visible_lines,
            snap_folds: &ctx_data.snap.folds,
            cfg,
            text_rect_w: text_rect.width(),
            code_pad_x,
            char_width,
            tab_width,
        },
    );

    let mut total_display_rows = wrap_layout
        .as_ref()
        .map_or(visible_lines.len(), |w| w.rows.len());

    let mut scroll_limit = max_scroll_y(total_display_rows, line_height, text_rect.height());
    if filter_updated && buf.follow_tail {
        view.scroll_y = scroll_limit;
    }
    outcome.pre_input_scroll_y = view.scroll_y.clamp(0.0, scroll_limit);

    // Handle mouse wheel scrolling
    if !modal_open && (resp.hovered() || ui.rect_contains_pointer(full_rect)) {
        let (scroll_delta, shift_down) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers.shift));
        if scroll_delta.y != 0.0 {
            if shift_down {
                if wrap_layout.is_none() {
                    view.scroll_x = (view.scroll_x - scroll_delta.y).max(0.0);
                }
            } else {
                view.scroll_y = (view.scroll_y - scroll_delta.y).clamp(0.0, scroll_limit);
            }
        }
        if scroll_delta.x != 0.0 && wrap_layout.is_none() {
            view.scroll_x = (view.scroll_x - scroll_delta.x).max(0.0);
        }
    }

    // Clamp scroll_y
    view.scroll_y = view.scroll_y.clamp(0.0, scroll_limit);
    let rows_in_view = (text_rect.height() / line_height).ceil() as usize + 2;

    // Close FindBar first when Escape is pressed while its query/replace input held focus
    // (`egui` Focus::begin_pass clears focus on Escape before widgets render, so checking
    // `view.find_bar.input_had_focus` here prevents handle_editor_keyboard from collapsing
    // multi-carets or dismissing VCS popups instead, and also works in unfocused splits).
    let overlay_open = crate::theme::any_overlay_menu_or_popup_open(ui.ctx());
    let find_bar_consumed_escape = !modal_open
        && !overlay_open
        && !ctx_data.compact_embed
        && view.find_bar.open
        && view.find_bar.input_had_focus
        && ui.ctx().input(|i| {
            i.key_pressed(Key::Escape)
                && !i.modifiers.shift
                && !i.modifiers.ctrl
                && !i.modifiers.alt
                && !i.modifiers.mac_cmd
        });
    if find_bar_consumed_escape {
        view.find_bar.open = false;
        view.find_bar.input_had_focus = false;
    }

    // Handle keyboard editing input when focused (never underneath an open popup or menu)
    let pre_input_version = buf.version;
    let mut editor_consumed_tab = false;
    if !modal_open
        && !overlay_open
        && ctx_data.is_focused
        && ctx_data.allow_input
        && !ui.ctx().egui_wants_keyboard_input()
    {
        editor_consumed_tab = ui.ctx().input(|i| i.key_pressed(Key::Tab));
        handle_editor_keyboard(
            ui.ctx(),
            &EditorKeyboardCtx {
                cfg,
                keymap: ctx_data.keymap,
                viewport_h: text_rect.height(),
                line_height,
                visible_lines: &visible_lines,
                wrap_layout: wrap_layout.as_deref(),
                tab_width,
                skip_escape: find_bar_consumed_escape,
            },
            buf,
            view,
            &mut outcome,
        );
    }

    // Recompute viewport line/wrap layout immediately if keyboard input mutated the buffer
    // (e.g. typing over a multiline selection shrinking the line count in the same frame).
    if buf.version != pre_input_version || outcome.edited {
        let _ = view.log_filter.sync_with_ctx(buf, Some(ui.ctx()));
        total_lines = buf.len_lines();
        visible_lines = build_visible_lines_for_viewport(buf, view, ctx_data);
        wrap_layout = sync_wrap_layout(
            buf,
            view,
            &WrapSyncParams {
                visible_lines: &visible_lines,
                snap_folds: &ctx_data.snap.folds,
                cfg,
                text_rect_w: text_rect.width(),
                code_pad_x,
                char_width,
                tab_width,
            },
        );
        total_display_rows = wrap_layout
            .as_ref()
            .map_or(visible_lines.len(), |w| w.rows.len());
        scroll_limit = max_scroll_y(total_display_rows, line_height, text_rect.height());
        outcome.pre_input_scroll_y = outcome.pre_input_scroll_y.min(scroll_limit);
    }
    view.scroll_y = view.scroll_y.clamp(0.0, scroll_limit);
    let first_row = (view.scroll_y / line_height).floor().max(0.0) as usize;
    let last_row = (first_row + rows_in_view).min(total_display_rows);

    // Handle pointer clicks & drags inside text area (visual-column & Soft-Wrap aware)
    let hit_metrics = PointerHitMetrics {
        text_min: text_rect.min,
        code_pad_x,
        scroll_x: view.scroll_x,
        scroll_y: view.scroll_y,
        line_height,
        char_width,
        tab_width,
    };
    let hit_test = |pos: Pos2| {
        pos_to_line_col_and_vcol(
            buf,
            &visible_lines,
            wrap_layout.as_deref(),
            hit_metrics,
            pos,
        )
    };

    // Track right-click target zone (LineGutter vs TextArea) and move caret only in TextArea
    let ctx_zone_key = resp.id.with("editor_ctx_zone");
    if !modal_open && resp.secondary_clicked() {
        let clicked_zone = match resp.interact_pointer_pos() {
            Some(pos) if pos.x < text_rect.min.x => {
                let (line_idx, _, _) = hit_test(pos);
                keyboard_and_menus::EditorContextZone::LineGutter(line_idx)
            }
            Some(pos) => {
                if view.carets.primary().is_empty()
                    && pos.x <= text_rect.max.x
                    && pos.y >= text_rect.min.y
                {
                    let (line_idx, col, _) = hit_test(pos);
                    let char_pos = buf.line_col_to_char(line_idx, col);
                    let col_mode = view.carets.column_mode;
                    view.carets = CaretSet::from_carets(vec![Caret::point(char_pos)], 0, col_mode);
                    outcome.caret_moved = true;
                }
                keyboard_and_menus::EditorContextZone::TextArea
            }
            None => keyboard_and_menus::EditorContextZone::TextArea,
        };
        ui.ctx()
            .data_mut(|d| d.insert_temp(ctx_zone_key, clicked_zone));
    }

    // Editor Right-Click Context Menu
    if !ctx_data.compact_embed {
        let zone = ui
            .ctx()
            .data(|d| d.get_temp::<keyboard_and_menus::EditorContextZone>(ctx_zone_key))
            .unwrap_or(keyboard_and_menus::EditorContextZone::TextArea);
        show_editor_context_menu(
            &resp,
            view,
            buf.path.is_some(),
            zone,
            ctx_data,
            &mut outcome,
        );
    }

    if !modal_open {
        let (mods, middle_down) =
            ui.input(|i| (i.modifiers, i.pointer.button_down(PointerButton::Middle)));
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                if pos.x >= text_rect.min.x && pos.x <= text_rect.max.x && pos.y >= text_rect.min.y
                {
                    let (line_idx, col, _) = hit_test(pos);
                    let char_pos = buf.line_col_to_char(line_idx, col);
                    if mods.alt && mods.shift {
                        // `Alt+Shift+Click` -> Add/Remove caret
                        view.carets.toggle_caret_at(char_pos);
                    } else if mods.shift {
                        view.carets.primary_mut().set_head(char_pos, true);
                        view.carets.normalize();
                    } else {
                        let col_mode = view.carets.column_mode;
                        view.carets =
                            CaretSet::from_carets(vec![Caret::point(char_pos)], 0, col_mode);
                    }
                    outcome.caret_moved = true;
                }
            }
        }
        if resp.double_clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                if pos.x >= text_rect.min.x && pos.x <= text_rect.max.x && pos.y >= text_rect.min.y
                {
                    let (line_idx, col, _) = hit_test(pos);
                    let char_pos = buf.line_col_to_char(line_idx, col);
                    if let Some((ws, we)) = word_range_at(&buf.rope, char_pos) {
                        let col_mode = view.carets.column_mode;
                        view.carets =
                            CaretSet::from_carets(vec![Caret::selection(ws, we)], 0, col_mode);
                        outcome.caret_moved = true;
                    }
                }
            }
        }
        if resp.triple_clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                if pos.x >= text_rect.min.x && pos.x <= text_rect.max.x && pos.y >= text_rect.min.y
                {
                    let (line_idx, _, _) = hit_test(pos);
                    let line_idx = line_idx.min(buf.rope.len_lines().saturating_sub(1));
                    let s = buf.rope.line_to_char(line_idx);
                    let e = (s + buf.line_len_chars_no_nl(line_idx) + 1).min(buf.rope.len_chars());
                    let col_mode = view.carets.column_mode;
                    view.carets = CaretSet::from_carets(vec![Caret::selection(s, e)], 0, col_mode);
                    outcome.caret_moved = true;
                }
            }
        }
        if resp.drag_started() {
            if let Some(pos) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| resp.interact_pointer_pos())
            {
                if pos.x >= text_rect.min.x && pos.x <= text_rect.max.x && pos.y >= text_rect.min.y
                {
                    let (line_idx, col, vcol) = hit_test(pos);
                    view.rect_dragging = mods.alt || middle_down || view.carets.column_mode;
                    if view.rect_dragging {
                        view.drag_anchor_line_col = Some((line_idx, vcol));
                    } else {
                        view.drag_anchor_line_col = Some((line_idx, col));
                        let cp = buf.line_col_to_char(line_idx, col);
                        let col_mode = view.carets.column_mode;
                        view.carets = CaretSet::from_carets(vec![Caret::point(cp)], 0, col_mode);
                    }
                }
            }
        }
        if resp.dragged() {
            if let (Some(anchor_lc), Some(pos)) =
                (view.drag_anchor_line_col, resp.interact_pointer_pos())
            {
                let (cur_line, cur_col, cur_vcol) = hit_test(pos);
                if view.rect_dragging {
                    rectangular_select(buf, &mut view.carets, anchor_lc, (cur_line, cur_vcol));
                } else {
                    let a = buf.line_col_to_char(anchor_lc.0, anchor_lc.1);
                    let h = buf.line_col_to_char(cur_line, cur_col);
                    let col_mode = view.carets.column_mode;
                    view.carets = CaretSet::from_carets(vec![Caret::selection(a, h)], 0, col_mode);
                }
                outcome.caret_moved = true;
            }
        }
        if resp.drag_stopped() {
            view.drag_anchor_line_col = None;
            view.rect_dragging = false;
        }
    } else {
        view.drag_anchor_line_col = None;
        view.rect_dragging = false;
    }

    // === PAINTING ===
    let (primary_line, primary_caret_screen_rect) = paint_editor_canvas(
        ui,
        &id_salt,
        buf,
        view,
        &EditorRowsPaintCtx {
            full_rect,
            gutter,
            font_size,
            font_id: &font_id,
            line_height,
            char_width,
            text_y_off,
            ppp,
            tab_width,
            total_lines,
            first_row,
            last_row,
            visible_lines: &visible_lines,
            wrap_layout: wrap_layout.as_deref(),
            ctx_data,
        },
        &mut outcome,
    );

    if !modal_open && !ctx_data.compact_embed {
        if let Some(bm_line) = outcome.toggle_bookmark_line {
            buf.toggle_bookmark(bm_line);
        }
    }

    // Publish IME candidate-window anchor rectangle when editor is focused and editable
    if !modal_open
        && !overlay_open
        && ctx_data.is_focused
        && ctx_data.allow_input
        && !buf.read_only
        && !ui.ctx().egui_wants_keyboard_input()
    {
        let cursor_rect = primary_caret_screen_rect.unwrap_or_else(|| {
            Rect::from_min_size(
                Pos2::new(text_rect.min.x + code_pad_x, text_rect.min.y),
                egui::vec2(2.0, line_height),
            )
        });
        ui.ctx().output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Normal,
                rect: text_rect,
                cursor_rect,
                should_interrupt_composition: false,
            });
        });
    }

    // === RIGHT GUTTER: OVERVIEW STRIPES + SCROLLBAR ===
    let pre_sb_scroll = view.scroll_y;
    paint_right_gutter(
        ui,
        &id_salt,
        &RightGutterCtx {
            rect: gutter.right_gutter_rect,
            total_lines,
            viewport_h: text_rect.height(),
            max_scroll_y: scroll_limit,
            primary_line,
            bookmarks: &buf.bookmarks,
            ctx_data,
        },
        view,
    );
    view.scroll_y = view.scroll_y.clamp(0.0, scroll_limit);
    if (view.scroll_y - pre_sb_scroll).abs() > 0.1 {
        ui.ctx().request_repaint();
    }
    outcome.max_scroll_y = scroll_limit;

    let popup_ctx = OverlayPopupCtx {
        text_rect,
        visible_lines: &visible_lines,
        line_height,
        ctx_data,
    };

    // === INLINE VCS MINI-DIFF & 1-CLICK ROLLBACK POPUP ===
    paint_vcs_popup(ui, &id_salt, &popup_ctx, view, &mut outcome);

    // === FLOATING TOP-RIGHT FIND / REPLACE OVERLAY CARD (`Ctrl+F` / `Ctrl+R`) ===
    if !ctx_data.compact_embed && view.find_bar.open {
        render_find_replace_overlay(ui, &id_salt, text_rect, buf, view, ctx_data, &mut outcome);
    } else {
        view.find_bar.input_had_focus = false;
    }

    if editor_consumed_tab {
        ui.ctx().memory_mut(|m| {
            if let Some(focused_id) = m.focused() {
                m.surrender_focus(focused_id);
            }
        });
    }

    outcome
}

pub(crate) fn jump_find_match(
    buf: &TextBuffer,
    view: &mut EditorViewState,
    forward: bool,
    line_height: f32,
) {
    if view.find_bar.matches.is_empty() {
        return;
    }
    let len = view.find_bar.matches.len();
    if forward {
        view.find_bar.current_match = (view.find_bar.current_match + 1) % len;
    } else {
        view.find_bar.current_match = (view.find_bar.current_match + len - 1) % len;
    }
    let (start_char, end_char, start_line, end_line) = {
        let m = &view.find_bar.matches[view.find_bar.current_match];
        (m.start_char, m.end_char, m.line, m.end_line)
    };
    let col_mode = view.carets.column_mode;
    view.carets = CaretSet::from_carets(vec![Caret::selection(start_char, end_char)], 0, col_mode);
    if end_line > start_line
        && view.log_filter.visible_lines.is_none()
        && !view.collapsed_folds.is_empty()
    {
        let snap_folds = Arc::clone(&view.cached_snap_folds);
        if unfold_enclosing_folds(
            end_line,
            &snap_folds,
            &view.custom_folds,
            &mut view.collapsed_folds,
        ) {
            view.soft_wrap_cache = None;
        }
    }
    view.scroll_to_line(start_line, line_height);
    let _ = buf;
}

#[cfg(test)]
mod scroll_mapping_tests {
    use super::*;
    use crag_core::BufferId;
    use crag_syntax::FoldKind;

    #[test]
    fn unfolded_unwrapped_round_trips_and_honors_scroll_past_end_limit() {
        let mut view = EditorViewState::default();
        let total_lines = 40;
        let lh = 20.0;
        let vh = 300.0;
        let expected_limit = max_scroll_y(total_lines, lh, vh);

        for line in [0.0_f32, 3.5, 12.25, 25.0] {
            let y = view.scroll_y_for_source_line_f32(line, total_lines, lh, vh);
            assert!(
                (y - line * lh).abs() < 1e-4,
                "expected {y} == {}",
                line * lh
            );
            view.scroll_y = y;
            let back = view.top_source_line_f32(total_lines, lh);
            assert!(
                (back - line).abs() < 1e-4,
                "expected round-trip {line} -> {y} -> {back}"
            );
        }

        // Bottom of document clamps to scroll-past-end limit (not naive total_lines*lh - vh)
        let y_end = view.scroll_y_for_source_line_f32(39.0, total_lines, lh, vh);
        assert!((y_end - expected_limit).abs() < 1e-4);
        assert!(y_end > total_lines as f32 * lh - vh);
    }

    #[test]
    fn folded_regions_map_monotonically_and_round_trip() {
        let mut view = EditorViewState::default();
        view.custom_folds.push(FoldRegion {
            start_line: 2,
            end_line: 6,
            kind: FoldKind::Block,
            placeholder: "{...}".into(),
        });
        view.collapsed_folds.insert(2);

        let total_lines = 10;
        let lh = 20.0;
        let vh = 40.0;
        // Visible lines: [0, 1, 2, 7, 8, 9] (6 display rows)
        let expected_limit = max_scroll_y(6, lh, vh);

        // Source line 7 sits at display row 3 -> scroll_y = 60.0
        let y7 = view.scroll_y_for_source_line_f32(7.0, total_lines, lh, vh);
        assert!(
            (y7 - 60.0).abs() < 1e-4,
            "line 7 should map to y=60, got {y7}"
        );
        view.scroll_y = y7;
        assert!((view.top_source_line_f32(total_lines, lh) - 7.0).abs() < 1e-4);

        // Midpoint inside folded region (line 4.5 halfway between 2 and 7) maps to row 2.5 -> y=50
        let y_mid = view.scroll_y_for_source_line_f32(4.5, total_lines, lh, vh);
        assert!(
            (y_mid - 50.0).abs() < 1e-4,
            "line 4.5 should map to y=50, got {y_mid}"
        );
        view.scroll_y = y_mid;
        assert!((view.top_source_line_f32(total_lines, lh) - 4.5).abs() < 1e-4);

        // Monotonicity across every fractional step
        let mut prev_y = -1.0_f32;
        for step in 0..=90 {
            let src = step as f32 * 0.1;
            let y = view.scroll_y_for_source_line_f32(src, total_lines, lh, vh);
            assert!(y.is_finite() && y >= 0.0 && y <= expected_limit + 1e-4);
            assert!(
                y >= prev_y - 1e-5,
                "non-monotonic at src={src}: {y} < {prev_y}"
            );
            prev_y = y;
        }

        // Populating folded_lines_cache gives identical results on the cached hot path
        let built = build_visible_lines_compact(
            total_lines,
            &view.cached_snap_folds,
            &view.custom_folds,
            &view.collapsed_folds,
        );
        if let VisibleLines::Folded(arc) = built {
            view.folded_lines_cache = Some((
                FoldedLinesCacheKey {
                    buf_version: 1,
                    total_lines,
                    snap_folds_len: 0,
                    snap_folds_hash: hash_fold_regions(&[]),
                    custom_folds_len: view.custom_folds.len(),
                    custom_folds_hash: hash_fold_regions(&view.custom_folds),
                    collapsed_len: view.collapsed_folds.len(),
                    collapsed_hash: hash_collapsed_folds(&view.collapsed_folds),
                },
                arc,
            ));
        }
        assert!((view.scroll_y_for_source_line_f32(7.0, total_lines, lh, vh) - 60.0).abs() < 1e-4);
        view.scroll_y = 50.0;
        assert!((view.top_source_line_f32(total_lines, lh) - 4.5).abs() < 1e-4);
    }

    #[test]
    fn soft_wrap_and_combined_fold_map_smoothly_and_round_trip() {
        // Line 0 short, line 1 wraps into 4 visual rows at wrap_cols = 12, lines 2..=4 folded
        let long_line = "a".repeat(44);
        let text = format!("head\n{long_line}\nfold_head\nhidden1\nhidden2\ntail\n");
        let buf = TextBuffer::from_str(BufferId(1), "wrap.md", &text);
        let total_lines = buf.len_lines();

        let mut view = EditorViewState::default();
        view.custom_folds.push(FoldRegion {
            start_line: 2,
            end_line: 4,
            kind: FoldKind::Block,
            placeholder: "{...}".into(),
        });
        view.collapsed_folds.insert(2);

        let visible = build_visible_lines_compact(
            total_lines,
            &view.cached_snap_folds,
            &view.custom_folds,
            &view.collapsed_folds,
        );
        let wrap_key = SoftWrapCacheKey {
            buf_version: buf.version,
            wrap_cols: 12,
            tab_width: 4,
            total_lines,
            collapsed_count: view.collapsed_folds.len(),
            collapsed_hash: hash_collapsed_folds(&view.collapsed_folds),
            custom_folds_count: view.custom_folds.len(),
            custom_folds_hash: hash_fold_regions(&view.custom_folds),
            snap_folds_count: 0,
            snap_folds_hash: 0,
            filter_gen: 0,
        };
        let wrap = SoftWrapLayout::build(&buf, &visible, wrap_key);
        let line1_rows = wrap.row_lines.iter().filter(|&&l| l == 1).count();
        assert_eq!(line1_rows, 4, "44-char line at 12 cols should take 4 rows");
        let line2_first_row = wrap.row_for_line(2);
        assert_eq!(line2_first_row, 5);
        view.soft_wrap_cache = Some(Arc::new(wrap));

        let lh = 20.0;
        let vh = 20.0;
        // Halfway through wrapped line 1 (source_line = 1.5) sits at visual row 1 + 2 = 3 -> y = 60
        let y_mid_wrap = view.scroll_y_for_source_line_f32(1.5, total_lines, lh, vh);
        assert!((y_mid_wrap - 60.0).abs() < 1e-4, "got {y_mid_wrap}");
        view.scroll_y = y_mid_wrap;
        assert!((view.top_source_line_f32(total_lines, lh) - 1.5).abs() < 1e-4);

        // Source line 2 sits at visual row 5 -> y = 100
        let y_line2 = view.scroll_y_for_source_line_f32(2.0, total_lines, lh, vh);
        assert!((y_line2 - 100.0).abs() < 1e-4, "got {y_line2}");
        view.scroll_y = y_line2;
        assert!((view.top_source_line_f32(total_lines, lh) - 2.0).abs() < 1e-4);

        // Source line 5 (first line after fold 2..=4) sits at visual row 6 -> y = 120
        let y_line5 = view.scroll_y_for_source_line_f32(5.0, total_lines, lh, vh);
        assert!((y_line5 - 120.0).abs() < 1e-4, "got {y_line5}");
        view.scroll_y = y_line5;
        assert!((view.top_source_line_f32(total_lines, lh) - 5.0).abs() < 1e-4);
    }

    #[test]
    fn edge_cases_zero_lines_non_positive_lh_and_non_finite_inputs() {
        // 0 lines and 1 line
        let mut view = EditorViewState {
            scroll_y: 100.0,
            ..Default::default()
        };
        assert_eq!(view.top_source_line_f32(0, 20.0), 0.0);
        assert_eq!(view.top_source_line_f32(1, 20.0), 0.0);
        assert_eq!(view.scroll_y_for_source_line_f32(5.0, 0, 20.0, 200.0), 0.0);
        assert_eq!(view.scroll_y_for_source_line_f32(5.0, 1, 20.0, 200.0), 0.0);

        // Invalid line heights
        for bad_lh in [0.0_f32, -10.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(view.top_source_line_f32(50, bad_lh), 0.0);
            assert_eq!(
                view.scroll_y_for_source_line_f32(10.0, 50, bad_lh, 200.0),
                0.0
            );
        }

        // Non-finite / negative scroll_y and source_line
        for bad_scroll in [-50.0_f32, f32::NAN, f32::NEG_INFINITY] {
            view.scroll_y = bad_scroll;
            assert_eq!(view.top_source_line_f32(50, 20.0), 0.0);
        }
        view.scroll_y = f32::INFINITY;
        assert_eq!(view.top_source_line_f32(50, 20.0), 49.0);

        assert_eq!(
            view.scroll_y_for_source_line_f32(f32::NAN, 50, 20.0, 200.0),
            0.0
        );
        assert_eq!(
            view.scroll_y_for_source_line_f32(-5.0, 50, 20.0, 200.0),
            0.0
        );
        let max_y = max_scroll_y(50, 20.0, 200.0);
        assert!(
            (view.scroll_y_for_source_line_f32(f32::INFINITY, 50, 20.0, 200.0) - max_y).abs()
                < 1e-4
        );
        assert_eq!(
            view.scroll_y_for_source_line_f32(10.0, 50, 20.0, f32::INFINITY),
            0.0
        );

        // Live log filter where line 0 is filtered out stays continuous at scroll_y = 0
        view.log_filter.visible_lines = Some(Arc::new(vec![5, 10, 15]));
        view.scroll_y = 0.0;
        assert_eq!(view.top_source_line_f32(20, 20.0), 5.0);
        assert_eq!(view.scroll_y_for_source_line_f32(5.0, 20, 20.0, 40.0), 0.0);
        assert!((view.scroll_y_for_source_line_f32(10.0, 20, 20.0, 40.0) - 20.0).abs() < 1e-4);
    }
}
