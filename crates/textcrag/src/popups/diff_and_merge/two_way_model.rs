//! Pure domain model, caching, line/scroll mapping, and hunk transforms for the two-way diff viewer.
//!
//! Everything in this module is independent of `egui::Context` / `egui::Ui` and directly unit-testable.

use super::image_diff::DiffImageState;
use super::SyntaxCacheEntry;
use crate::theme::ThemePalette;
use crate::widgets::editor_viewport::{build_visible_lines, DiffLineOverlay, EditorViewState};
use crag_core::{wrap_line_segments, AppConfig, BufferId, TextBuffer};
use crag_syntax::{FoldKind, FoldRegion, LanguageId};
use crag_vcs::{
    apply_hunk_left_to_right, apply_hunk_right_to_left, compute_diff_with_options,
    DiffHighlightMode, DiffOptions, DocumentDiff, HunkKind,
};
use egui::Color32;
use std::borrow::Cow;
use std::collections::HashSet;
use std::path::PathBuf;

/// Number of unchanged context lines kept above and below collapsed fragments.
pub(super) const COLLAPSE_CONTEXT_LINES: usize = 3;

/// Specification for one side (left or right) of a two-way diff tab.
pub(crate) struct DiffPaneSpec<'a> {
    pub(crate) label: String,
    pub(crate) text: &'a str,
    pub(crate) editable: bool,
}

/// Construction / refresh specification for [`DiffTabState`].
pub(crate) struct DiffTabSpec<'a> {
    pub(crate) dedup_key: Option<String>,
    pub(crate) tab_title: String,
    pub(crate) tooltip: String,
    pub(crate) left: DiffPaneSpec<'a>,
    pub(crate) right: DiffPaneSpec<'a>,
    pub(crate) target_right_path: Option<PathBuf>,
}

/// Series of files navigated via Previous/Next File (`Alt+Shift+Left`/`Right`) in a diff tab.
#[derive(Debug, Clone)]
pub(crate) enum DiffFileSeries {
    WorkingTree {
        paths: Vec<PathBuf>,
        index: usize,
    },
    Commit {
        oid: String,
        rel_paths: Vec<String>,
        index: usize,
    },
}

impl DiffFileSeries {
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::WorkingTree { paths, .. } => paths.len(),
            Self::Commit { rel_paths, .. } => rel_paths.len(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn index(&self) -> usize {
        match self {
            Self::WorkingTree { index, .. } | Self::Commit { index, .. } => *index,
        }
    }
}

/// Per-diff-tab display overrides applied on top of the global [`AppConfig`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DiffViewOverrides {
    pub(crate) show_whitespaces: Option<bool>,
    pub(crate) show_line_numbers: Option<bool>,
    pub(crate) show_indent_guides: Option<bool>,
    pub(crate) soft_wrap: Option<bool>,
}

impl DiffViewOverrides {
    /// Returns `true` when at least one override differs from `cfg`.
    pub(super) fn differs_from(&self, cfg: &AppConfig) -> bool {
        self.show_whitespaces
            .is_some_and(|v| v != cfg.show_whitespaces)
            || self
                .show_line_numbers
                .is_some_and(|v| v != cfg.show_line_numbers)
            || self
                .show_indent_guides
                .is_some_and(|v| v != cfg.show_indent_guides)
            || self.soft_wrap.is_some_and(|v| v != cfg.soft_wrap)
    }

    /// Returns `true` when any explicit override field is set.
    pub(super) fn has_any_override(&self) -> bool {
        self.show_whitespaces.is_some()
            || self.show_line_numbers.is_some()
            || self.show_indent_guides.is_some()
            || self.soft_wrap.is_some()
    }

    /// Resolves the effective [`AppConfig`] without cloning when no override differs from `cfg`.
    pub(crate) fn resolve<'a>(&self, cfg: &'a AppConfig) -> Cow<'a, AppConfig> {
        if !self.differs_from(cfg) {
            return Cow::Borrowed(cfg);
        }
        Cow::Owned(self.apply_to(cfg))
    }

    /// Clones `cfg` and applies any active overrides.
    pub(crate) fn apply_to(&self, cfg: &AppConfig) -> AppConfig {
        let mut out = cfg.clone();
        if let Some(v) = self.show_whitespaces {
            out.show_whitespaces = v;
        }
        if let Some(v) = self.show_line_numbers {
            out.show_line_numbers = v;
        }
        if let Some(v) = self.show_indent_guides {
            out.show_indent_guides = v;
        }
        if let Some(v) = self.soft_wrap {
            out.soft_wrap = v;
        }
        out
    }

    pub(super) fn effective_show_whitespaces(&self, cfg: &AppConfig) -> bool {
        self.show_whitespaces.unwrap_or(cfg.show_whitespaces)
    }

    pub(super) fn effective_show_line_numbers(&self, cfg: &AppConfig) -> bool {
        self.show_line_numbers.unwrap_or(cfg.show_line_numbers)
    }

    pub(super) fn effective_show_indent_guides(&self, cfg: &AppConfig) -> bool {
        self.show_indent_guides.unwrap_or(cfg.show_indent_guides)
    }

    pub(super) fn effective_soft_wrap(&self, cfg: &AppConfig) -> bool {
        self.soft_wrap.unwrap_or(cfg.soft_wrap)
    }
}

/// Outcome actions emitted by rendering a [`DiffTabState`] inside an editor split leaf.
#[derive(Default)]
pub(crate) struct DiffTabOutput {
    pub(crate) clicked_focus: bool,
    pub(crate) apply_changes: Vec<(PathBuf, String)>,
    pub(crate) jump_to_source: Option<(PathBuf, usize, usize)>,
    pub(crate) step_series: Option<isize>,
    pub(crate) stage_hunk: Option<(PathBuf, crag_vcs::HunkSelection)>,
    pub(crate) unstage_hunk: Option<(PathBuf, crag_vcs::HunkSelection)>,
    pub(crate) rollback_hunk: Option<(PathBuf, crag_vcs::HunkSelection)>,
}

/// Palette colors that affect cached two-way diff line overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DiffOverlayColors {
    pub(super) add_bg: Color32,
    pub(super) del_bg: Color32,
    pub(super) mod_bg: Color32,
    pub(super) vcs_added: Color32,
    pub(super) error_color: Color32,
    pub(super) vcs_modified: Color32,
    pub(super) inline_mod: Color32,
    pub(super) inline_add: Color32,
}

impl DiffOverlayColors {
    pub(super) fn from_palette(pal: &ThemePalette) -> Self {
        Self {
            add_bg: pal.diff_add_bg,
            del_bg: pal.diff_del_bg,
            mod_bg: pal.diff_mod_bg,
            vcs_added: pal.vcs_added,
            error_color: pal.error_color,
            vcs_modified: pal.vcs_modified,
            inline_mod: pal.diff_inline_mod,
            inline_add: pal.diff_inline_add,
        }
    }
}

/// Cache key for [`DiffOverlayCache`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DiffOverlayKey {
    pub(super) diff_version: u64,
    pub(super) hunks_len: usize,
    pub(super) changed_len: usize,
    pub(super) highlight: DiffHighlightMode,
    pub(super) colors: DiffOverlayColors,
}

/// Cached left/right [`DiffLineOverlay`] tables keyed by diff revision, highlight mode, and palette.
#[derive(Default)]
pub(super) struct DiffOverlayCache {
    key: Option<DiffOverlayKey>,
    pub(super) left: DiffLineOverlay,
    pub(super) right: DiffLineOverlay,
}

impl DiffOverlayCache {
    /// Ensures cached overlays match `key`; returns `true` when rebuilt and `false` on a cache hit.
    pub(super) fn ensure(&mut self, diff: &DocumentDiff, key: DiffOverlayKey) -> bool {
        if self.key == Some(key) {
            return false;
        }
        self.left.line_bgs.clear();
        self.left.inline_spans.clear();
        self.left.boundary_lines.clear();
        self.left.overview_markers.clear();
        self.right.line_bgs.clear();
        self.right.inline_spans.clear();
        self.right.boundary_lines.clear();
        self.right.overview_markers.clear();

        if key.highlight != DiffHighlightMode::DoNotHighlight {
            let c = key.colors;
            for h in &diff.hunks {
                let (bg, marker_col) = match h.kind {
                    HunkKind::Unchanged => continue,
                    HunkKind::Added => (c.add_bg, c.vcs_added),
                    HunkKind::Removed => (c.del_bg, c.error_color),
                    HunkKind::Modified => (c.mod_bg, c.vcs_modified),
                };
                self.left
                    .overview_markers
                    .push((h.left_start, h.left_end, marker_col));
                self.right
                    .overview_markers
                    .push((h.right_start, h.right_end, marker_col));
                for l in h.left_start..h.left_end {
                    self.left.line_bgs.insert(l, bg);
                }
                for r in h.right_start..h.right_end {
                    self.right.line_bgs.insert(r, bg);
                }
                if h.kind == HunkKind::Removed && h.right_start == h.right_end {
                    self.right
                        .boundary_lines
                        .insert(h.right_start, c.error_color);
                } else if h.kind == HunkKind::Added && h.left_start == h.left_end {
                    self.left.boundary_lines.insert(h.left_start, c.vcs_added);
                }
                for (l, spans) in &h.left_inline {
                    self.left
                        .inline_spans
                        .insert(*l, (c.inline_mod, spans.clone()));
                }
                for (r, spans) in &h.right_inline {
                    self.right
                        .inline_spans
                        .insert(*r, (c.inline_add, spans.clone()));
                }
            }
        }
        self.key = Some(key);
        true
    }

    pub(super) fn invalidate(&mut self) {
        self.key = None;
    }
}

/// Deterministic order-independent hash of a `HashSet<usize>`.
pub(super) fn hash_usize_set(set: &HashSet<usize>) -> u64 {
    let mut acc = 0u64;
    for &item in set {
        acc = acc.wrapping_add((item as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    }
    acc
}

fn hash_fold_ranges(folds: &[FoldRegion]) -> u64 {
    let mut acc = 0xcbf2_9ce4_8422_2325_u64;
    for f in folds {
        acc ^= f.start_line as u64;
        acc = acc.wrapping_mul(0x100_0000_01b3);
        acc ^= f.end_line as u64;
        acc = acc.wrapping_mul(0x100_0000_01b3);
    }
    acc
}

/// Zero-allocation representation of visible buffer line indices per visual row.
#[derive(Debug, Clone, Copy)]
pub(super) enum VisibleLineMap<'a> {
    /// Every line `0..len` maps 1:1 to visual row `0..len`.
    Identity(usize),
    /// Sorted buffer line indices (possibly repeated for soft-wrapped segments).
    Indexed(&'a [usize]),
}

impl VisibleLineMap<'_> {
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Identity(n) => *n,
            Self::Indexed(slice) => slice.len(),
        }
    }

    pub(super) fn line_to_vis_row(&self, line: usize) -> usize {
        match self {
            Self::Identity(n) => line.min(*n),
            Self::Indexed(slice) => line_to_vis_row(slice, line),
        }
    }

    pub(super) fn vis_row_to_line_f(&self, vis_row_f: f32) -> f32 {
        match self {
            Self::Identity(n) => {
                if *n == 0 {
                    0.0
                } else {
                    vis_row_f.clamp(0.0, *n as f32)
                }
            }
            Self::Indexed(slice) => vis_row_to_line_f(slice, vis_row_f),
        }
    }

    pub(super) fn line_f_to_vis_row_f(&self, line_f: f32) -> f32 {
        match self {
            Self::Identity(n) => {
                if *n == 0 {
                    0.0
                } else {
                    line_f.clamp(0.0, *n as f32)
                }
            }
            Self::Indexed(slice) => line_f_to_vis_row_f(slice, line_f),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VisibleLinesCacheKey {
    buf_version: u64,
    total_lines: usize,
    snap_folds_len: usize,
    snap_folds_hash: u64,
    custom_folds_len: usize,
    custom_folds_hash: u64,
    collapsed_len: usize,
    collapsed_hash: u64,
}

/// Per-pane cache of visible buffer line indices when folds are collapsed.
#[derive(Default)]
pub(super) struct PaneVisibleLinesCache {
    key: Option<VisibleLinesCacheKey>,
    visible: Vec<usize>,
}

impl PaneVisibleLinesCache {
    /// Resolves a [`VisibleLineMap`] without cloning fold vectors or reallocating on cache hits.
    pub(super) fn resolve<'a>(
        &'a mut self,
        soft_wrap: bool,
        buf_version: u64,
        total_lines: usize,
        view: &'a EditorViewState,
        snap_folds: &[FoldRegion],
    ) -> VisibleLineMap<'a> {
        if soft_wrap {
            if let Some(rows) = view.display_line_indices() {
                return VisibleLineMap::Indexed(rows);
            }
        }
        if view.collapsed_folds.is_empty() {
            return VisibleLineMap::Identity(total_lines);
        }
        let key = VisibleLinesCacheKey {
            buf_version,
            total_lines,
            snap_folds_len: snap_folds.len(),
            snap_folds_hash: hash_fold_ranges(snap_folds),
            custom_folds_len: view.custom_folds.len(),
            custom_folds_hash: hash_fold_ranges(&view.custom_folds),
            collapsed_len: view.collapsed_folds.len(),
            collapsed_hash: hash_usize_set(&view.collapsed_folds),
        };
        if self.key != Some(key) {
            self.visible = if snap_folds.is_empty() {
                build_visible_lines(total_lines, &view.custom_folds, &view.collapsed_folds)
            } else if view.custom_folds.is_empty() {
                build_visible_lines(total_lines, snap_folds, &view.collapsed_folds)
            } else {
                let mut all_folds = Vec::with_capacity(snap_folds.len() + view.custom_folds.len());
                all_folds.extend_from_slice(snap_folds);
                all_folds.extend_from_slice(&view.custom_folds);
                build_visible_lines(total_lines, &all_folds, &view.collapsed_folds)
            };
            self.key = Some(key);
        }
        VisibleLineMap::Indexed(&self.visible)
    }

    pub(super) fn invalidate(&mut self) {
        self.key = None;
    }
}

/// Logical row entry in the Unified Diff viewer (zero heap allocations per row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnifiedRowKind {
    Unchanged {
        left_line: usize,
        right_line: usize,
    },
    CollapsedBanner {
        hunk_idx: usize,
        hidden_count: usize,
    },
    Removed {
        hunk_idx: usize,
        left_line: usize,
        is_first_in_hunk: bool,
    },
    Added {
        hunk_idx: usize,
        right_line: usize,
        is_first_in_hunk: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct UnifiedRowCacheKey {
    pub(super) diff_version: u64,
    pub(super) collapse_unchanged: bool,
    pub(super) expanded_len: usize,
    pub(super) expanded_hash: u64,
}

/// Cached flat list of logical Unified Diff rows + per-hunk row anchors.
#[derive(Default)]
pub(super) struct UnifiedRowCache {
    key: Option<UnifiedRowCacheKey>,
    pub(super) rows: Vec<UnifiedRowKind>,
    /// Sorted `(hunk_idx, first_logical_row_idx)` entries for changed hunks.
    hunk_first_row: Vec<(usize, usize)>,
}

impl UnifiedRowCache {
    /// Ensures cached unified rows match `key`; returns `true` when rebuilt.
    pub(super) fn ensure(
        &mut self,
        diff: &DocumentDiff,
        diff_version: u64,
        collapse_unchanged: bool,
        expanded_hunks: &HashSet<usize>,
    ) -> bool {
        let key = UnifiedRowCacheKey {
            diff_version,
            collapse_unchanged,
            expanded_len: expanded_hunks.len(),
            expanded_hash: hash_usize_set(expanded_hunks),
        };
        if self.key == Some(key) {
            return false;
        }
        self.rows.clear();
        self.hunk_first_row.clear();

        let hunks_len = diff.hunks.len();
        for (h_idx, h) in diff.hunks.iter().enumerate() {
            match h.kind {
                HunkKind::Unchanged => {
                    let len = (h.left_end.saturating_sub(h.left_start))
                        .min(h.right_end.saturating_sub(h.right_start));
                    let top_ctx = if h_idx == 0 {
                        0
                    } else {
                        COLLAPSE_CONTEXT_LINES
                    };
                    let bot_ctx = if h_idx + 1 == hunks_len {
                        0
                    } else {
                        COLLAPSE_CONTEXT_LINES
                    };
                    let should_collapse = collapse_unchanged
                        && !expanded_hunks.contains(&h_idx)
                        && len > top_ctx + bot_ctx + 3;

                    if should_collapse {
                        for off in 0..top_ctx {
                            self.rows.push(UnifiedRowKind::Unchanged {
                                left_line: h.left_start + off,
                                right_line: h.right_start + off,
                            });
                        }
                        self.rows.push(UnifiedRowKind::CollapsedBanner {
                            hunk_idx: h_idx,
                            hidden_count: len - top_ctx - bot_ctx,
                        });
                        for off in (len - bot_ctx)..len {
                            self.rows.push(UnifiedRowKind::Unchanged {
                                left_line: h.left_start + off,
                                right_line: h.right_start + off,
                            });
                        }
                    } else {
                        for off in 0..len {
                            self.rows.push(UnifiedRowKind::Unchanged {
                                left_line: h.left_start + off,
                                right_line: h.right_start + off,
                            });
                        }
                    }
                }
                HunkKind::Removed | HunkKind::Modified | HunkKind::Added => {
                    let first_row = self.rows.len();
                    let mut emitted_first = false;
                    if h.kind == HunkKind::Removed || h.kind == HunkKind::Modified {
                        for l in h.left_start..h.left_end {
                            let is_first = !emitted_first;
                            emitted_first = true;
                            self.rows.push(UnifiedRowKind::Removed {
                                hunk_idx: h_idx,
                                left_line: l,
                                is_first_in_hunk: is_first,
                            });
                        }
                    }
                    if h.kind == HunkKind::Added || h.kind == HunkKind::Modified {
                        for r in h.right_start..h.right_end {
                            let is_first = !emitted_first;
                            emitted_first = true;
                            self.rows.push(UnifiedRowKind::Added {
                                hunk_idx: h_idx,
                                right_line: r,
                                is_first_in_hunk: is_first,
                            });
                        }
                    }
                    if emitted_first {
                        self.hunk_first_row.push((h_idx, first_row));
                    }
                }
            }
        }
        self.key = Some(key);
        true
    }

    pub(super) fn key(&self) -> Option<UnifiedRowCacheKey> {
        self.key
    }

    /// Returns the first logical row index belonging to `hunk_idx`, if any.
    pub(super) fn first_row_for_hunk(&self, hunk_idx: usize) -> Option<usize> {
        self.hunk_first_row
            .binary_search_by_key(&hunk_idx, |&(h, _)| h)
            .ok()
            .map(|idx| self.hunk_first_row[idx].1)
    }

    pub(super) fn invalidate(&mut self) {
        self.key = None;
    }
}

/// One uniform-height visual display row produced by soft-wrapping a logical [`UnifiedRowKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct UnifiedWrappedRow {
    pub(super) logical_idx: usize,
    pub(super) seg_index: usize,
    pub(super) start_char: usize,
    pub(super) end_char: usize,
    pub(super) start_byte: usize,
    pub(super) end_byte: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UnifiedWrapCacheKey {
    rows_key: UnifiedRowCacheKey,
    left_version: u64,
    right_version: u64,
    wrap_cols: usize,
    tab_width: usize,
    editing_right_line: Option<usize>,
}

/// Cached soft-wrapped display rows for virtualized Unified mode rendering.
#[derive(Default)]
pub(super) struct UnifiedWrapCache {
    key: Option<UnifiedWrapCacheKey>,
    pub(super) visual_rows: Vec<UnifiedWrappedRow>,
    logical_first_visual: Vec<usize>,
}

impl UnifiedWrapCache {
    /// Ensures wrapped rows match the current logical rows, buffer versions, wrap width, and edit line.
    pub(super) fn ensure(
        &mut self,
        rows_cache: &UnifiedRowCache,
        left_buf: &TextBuffer,
        right_buf: &TextBuffer,
        wrap_cols: usize,
        tab_width: usize,
        editing_right_line: Option<usize>,
    ) -> bool {
        let Some(rows_key) = rows_cache.key() else {
            return false;
        };
        let key = UnifiedWrapCacheKey {
            rows_key,
            left_version: left_buf.version,
            right_version: right_buf.version,
            wrap_cols,
            tab_width,
            editing_right_line,
        };
        if self.key == Some(key) {
            return false;
        }
        self.visual_rows.clear();
        self.logical_first_visual.clear();
        self.logical_first_visual.reserve(rows_cache.rows.len());

        for (logical_idx, &row) in rows_cache.rows.iter().enumerate() {
            self.logical_first_visual.push(self.visual_rows.len());
            match row {
                UnifiedRowKind::CollapsedBanner { .. } => {
                    self.visual_rows.push(UnifiedWrappedRow {
                        logical_idx,
                        seg_index: 0,
                        start_char: 0,
                        end_char: 0,
                        start_byte: 0,
                        end_byte: 0,
                    });
                }
                UnifiedRowKind::Unchanged {
                    left_line,
                    right_line,
                } => {
                    if editing_right_line == Some(right_line) {
                        self.visual_rows.push(UnifiedWrappedRow {
                            logical_idx,
                            seg_index: 0,
                            start_char: 0,
                            end_char: 0,
                            start_byte: 0,
                            end_byte: 0,
                        });
                        continue;
                    }
                    let txt =
                        unified_unchanged_line_cow(left_buf, right_buf, left_line, right_line);
                    push_wrapped_segments(
                        &mut self.visual_rows,
                        logical_idx,
                        &txt,
                        wrap_cols,
                        tab_width,
                    );
                }
                UnifiedRowKind::Removed { left_line, .. } => {
                    let txt = safe_line_cow_no_nl(left_buf, left_line);
                    push_wrapped_segments(
                        &mut self.visual_rows,
                        logical_idx,
                        &txt,
                        wrap_cols,
                        tab_width,
                    );
                }
                UnifiedRowKind::Added { right_line, .. } => {
                    if editing_right_line == Some(right_line) {
                        self.visual_rows.push(UnifiedWrappedRow {
                            logical_idx,
                            seg_index: 0,
                            start_char: 0,
                            end_char: 0,
                            start_byte: 0,
                            end_byte: 0,
                        });
                        continue;
                    }
                    let txt = safe_line_cow_no_nl(right_buf, right_line);
                    push_wrapped_segments(
                        &mut self.visual_rows,
                        logical_idx,
                        &txt,
                        wrap_cols,
                        tab_width,
                    );
                }
            }
        }
        self.key = Some(key);
        true
    }

    pub(super) fn first_visual_row_for_logical(&self, logical_idx: usize) -> Option<usize> {
        self.logical_first_visual.get(logical_idx).copied()
    }

    pub(super) fn invalidate(&mut self) {
        self.key = None;
    }
}

fn push_wrapped_segments(
    out: &mut Vec<UnifiedWrappedRow>,
    logical_idx: usize,
    text: &str,
    wrap_cols: usize,
    tab_width: usize,
) {
    let segs = wrap_line_segments(text, wrap_cols, tab_width);
    for (seg_index, seg) in segs.into_iter().enumerate() {
        out.push(UnifiedWrappedRow {
            logical_idx,
            seg_index,
            start_char: seg.start_char,
            end_char: seg.end_char,
            start_byte: seg.start_byte,
            end_byte: seg.end_byte,
        });
    }
}

/// Safely reads `line_idx` without trailing newline from `buf`, returning `""` when out of bounds.
pub(super) fn safe_line_cow_no_nl(buf: &TextBuffer, line_idx: usize) -> Cow<'_, str> {
    if line_idx < buf.len_lines() {
        buf.line_cow_no_nl(line_idx)
    } else {
        Cow::Borrowed("")
    }
}

/// Reads an unchanged unified row preferring `right_buf` and falling back to `left_buf`.
pub(super) fn unified_unchanged_line_cow<'a>(
    left_buf: &'a TextBuffer,
    right_buf: &'a TextBuffer,
    left_line: usize,
    right_line: usize,
) -> Cow<'a, str> {
    if right_line < right_buf.len_lines() {
        right_buf.line_cow_no_nl(right_line)
    } else {
        safe_line_cow_no_nl(left_buf, left_line)
    }
}

/// Saved working-tree Git diff metadata stashed when sides are swapped (`Working` | `HEAD`)
/// so swapping back restores Git staging state cleanly when buffers and diff options were not changed.
#[derive(Debug, Clone)]
pub(super) struct StashedWorkingTreeGitDiff {
    pub(super) staged_hunk_ids: HashSet<usize>,
    /// `(left_buf.version, right_buf.version)` recorded immediately after swapping to the reversed view.
    pub(super) swapped_versions: (u64, u64),
    pub(super) diff_opts: DiffOptions,
}

/// Transient per-frame snapshot of the selected working-tree hunk immediately before an inline
/// edit mutated `right_buf`, so a second split pane sharing this [`DiffTabState`] on the same
/// frame preserves exact-hunk matching and the `Unstage` edit guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PreCommitHunkSnapshot {
    pub(super) frame_nr: u64,
    pub(super) orig_range: (usize, usize, usize, usize),
    pub(super) orig_was_staged: bool,
    pub(super) edited_line: usize,
}

/// Cache key uniquely identifying the exact diff snapshot a `staged_hunk_ids` set applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StagedHunkKey {
    pub(crate) refresh_epoch: u64,
    pub(crate) left_version: u64,
    pub(crate) right_version: u64,
    pub(crate) diff_opts: DiffOptions,
}

enum ExpandedRangeAnchor {
    Left(Vec<(usize, usize)>),
    Right(Vec<(usize, usize)>),
    None,
}

/// First-class two-way Diff viewer tab state (Side-by-Side & Unified modes).
pub(crate) struct DiffTabState {
    pub(crate) dedup_key: Option<String>,
    pub(crate) tab_title: String,
    pub(crate) tooltip: String,
    pub(crate) left_label: String,
    pub(crate) right_label: String,
    pub(crate) left_buf: TextBuffer,
    pub(crate) right_buf: TextBuffer,
    pub(crate) left_view: EditorViewState,
    pub(crate) right_view: EditorViewState,
    pub(crate) left_editable: bool,
    pub(crate) right_editable: bool,
    pub(crate) active_pane_right: bool,
    pub(crate) target_left_path: Option<PathBuf>,
    pub(crate) target_right_path: Option<PathBuf>,
    pub(crate) target_left_disk_snapshot: Option<crag_core::DiskSnapshot>,
    pub(crate) target_right_disk_snapshot: Option<crag_core::DiskSnapshot>,
    pub(crate) is_working_tree_git_diff: bool,
    pub(crate) staged_hunk_ids: HashSet<usize>,
    pub(crate) staged_hunk_ids_key: Option<StagedHunkKey>,
    pub(crate) refresh_epoch: u64,
    pub(crate) saved_left_version: u64,
    pub(crate) saved_right_version: u64,
    pub(crate) base_left_text: String,
    pub(crate) base_right_text: String,
    pub(crate) target_left_baseline: Option<String>,
    pub(crate) target_right_baseline: Option<String>,
    pub(crate) unified_mode: bool,
    pub(super) current_diff_idx: usize,
    pub(crate) cached_diff: DocumentDiff,
    pub(super) last_versions: (u64, u64),
    pub(crate) diff_opts: DiffOptions,
    pub(super) last_diff_opts: DiffOptions,
    pub(crate) collapse_unchanged: bool,
    pub(super) last_collapse_unchanged: bool,
    pub(super) sync_scroll: bool,
    pub(super) disable_editing: bool,
    pub(super) view_overrides: DiffViewOverrides,
    pub(crate) nav_series: Option<DiffFileSeries>,
    pub(super) expanded_unified_hunks: HashSet<usize>,
    pub(crate) editing_unified_line: Option<(usize, String)>,
    pub(super) last_inline_edit: Option<(u64, usize)>,
    pub(super) same_frame_inline_commit: Option<PreCommitHunkSnapshot>,
    pub(crate) unchanged_fold_pairs: Vec<(usize, usize)>,
    pub(super) unified_scroll_to_hunk: Option<usize>,
    pub(crate) pending_scroll_to_first_hunk: bool,
    pub(crate) syntax_path_hint: Option<PathBuf>,
    pub(super) left_syntax_cache: Option<SyntaxCacheEntry>,
    pub(super) right_syntax_cache: Option<SyntaxCacheEntry>,
    pub(super) diff_version: u64,
    pub(super) stashed_working_tree_git_diff: Option<StashedWorkingTreeGitDiff>,
    pub(super) overlay_cache: DiffOverlayCache,
    pub(super) left_visible_cache: PaneVisibleLinesCache,
    pub(super) right_visible_cache: PaneVisibleLinesCache,
    pub(super) fold_sync_scratch: Vec<(bool, bool)>,
    pub(super) unified_rows_cache: UnifiedRowCache,
    pub(super) unified_wrap_cache: UnifiedWrapCache,
    pub(crate) image_diff: Option<DiffImageState>,
}

impl DiffTabState {
    /// Creates a new two-way diff tab from a structured [`DiffTabSpec`].
    pub(crate) fn new(spec: DiffTabSpec<'_>) -> Self {
        let mut left_buf =
            TextBuffer::from_str(BufferId(900_001), &spec.left.label, spec.left.text);
        let mut right_buf =
            TextBuffer::from_str(BufferId(900_002), &spec.right.label, spec.right.text);
        if let Some(ref p) = spec.target_right_path {
            left_buf.path = Some(p.clone());
            right_buf.path = Some(p.clone());
        }
        left_buf.read_only = !spec.left.editable;
        right_buf.read_only = !spec.right.editable;
        let saved_left_version = left_buf.version;
        let saved_right_version = right_buf.version;
        let base_left_text = left_buf.text();
        let base_right_text = right_buf.text();
        let diff_opts = DiffOptions::default();
        let cached_diff = compute_diff_with_options(&base_left_text, &base_right_text, diff_opts);
        let last_versions = (left_buf.version, right_buf.version);
        let target_right_disk_snapshot = spec
            .target_right_path
            .as_deref()
            .and_then(|p| crag_core::DiskSnapshot::capture_from_path(p).ok().flatten());
        Self {
            dedup_key: spec.dedup_key,
            tab_title: spec.tab_title,
            tooltip: spec.tooltip,
            left_label: spec.left.label,
            right_label: spec.right.label,
            left_buf,
            right_buf,
            left_view: EditorViewState::default(),
            right_view: EditorViewState::default(),
            left_editable: spec.left.editable,
            right_editable: spec.right.editable,
            active_pane_right: spec.right.editable,
            target_left_path: None,
            target_right_path: spec.target_right_path,
            target_left_disk_snapshot: None,
            target_right_disk_snapshot,
            is_working_tree_git_diff: false,
            staged_hunk_ids: HashSet::new(),
            staged_hunk_ids_key: None,
            refresh_epoch: 0,
            saved_left_version,
            saved_right_version,
            base_left_text,
            base_right_text,
            target_left_baseline: None,
            target_right_baseline: None,
            unified_mode: false,
            current_diff_idx: 0,
            cached_diff,
            last_versions,
            diff_opts,
            last_diff_opts: diff_opts,
            collapse_unchanged: false,
            last_collapse_unchanged: false,
            sync_scroll: true,
            disable_editing: false,
            view_overrides: DiffViewOverrides::default(),
            nav_series: None,
            expanded_unified_hunks: HashSet::new(),
            editing_unified_line: None,
            last_inline_edit: None,
            same_frame_inline_commit: None,
            unchanged_fold_pairs: Vec::new(),
            unified_scroll_to_hunk: None,
            pending_scroll_to_first_hunk: true,
            syntax_path_hint: None,
            left_syntax_cache: None,
            right_syntax_cache: None,
            diff_version: 1,
            stashed_working_tree_git_diff: None,
            overlay_cache: DiffOverlayCache::default(),
            left_visible_cache: PaneVisibleLinesCache::default(),
            right_visible_cache: PaneVisibleLinesCache::default(),
            fold_sync_scratch: Vec::new(),
            unified_rows_cache: UnifiedRowCache::default(),
            unified_wrap_cache: UnifiedWrapCache::default(),
            image_diff: None,
        }
    }

    /// Number of editable logical lines matching [`replace_single_line_in_text`] (excludes
    /// `ropey`'s trailing phantom empty line after a final `\n`).
    pub(super) fn editable_right_line_count(&self) -> usize {
        let total = self.right_buf.len_lines();
        let chars = self.right_buf.len_chars();
        if chars > 0 && self.right_buf.rope.char(chars - 1) == '\n' {
            total.saturating_sub(1)
        } else {
            total
        }
    }

    fn has_dirty_unified_inline_edit(&self) -> bool {
        let editable_lines = self.editable_right_line_count();
        self.right_editable
            && !self.disable_editing
            && self
                .editing_unified_line
                .as_ref()
                .is_some_and(|(line, draft)| {
                    *line < editable_lines && self.right_buf.line_cow_no_nl(*line) != draft.as_str()
                })
    }

    fn right_text_for_save(&self) -> String {
        let base = self.right_buf.text();
        let editable_lines = self.editable_right_line_count();
        if let Some((line, ref draft)) = self.editing_unified_line {
            if self.right_editable
                && !self.disable_editing
                && line < editable_lines
                && self.right_buf.line_cow_no_nl(line) != draft.as_str()
            {
                return replace_single_line_in_text(&base, line, draft);
            }
        }
        base
    }

    /// Commits any active Unified inline edit into `right_buf` and clears `editing_unified_line`.
    /// Returns `true` when `right_buf` was modified.
    pub(crate) fn commit_unified_inline_edit(&mut self) -> bool {
        self.commit_unified_inline_edit_with_frame(None)
    }

    /// Commits any active Unified inline edit and, when `frame_nr` is `Some`, records a transient
    /// [`PreCommitHunkSnapshot`] so sibling split panes rendering on the same frame preserve exact
    /// working-tree hunk matching and the `Unstage` edit guard.
    pub(super) fn commit_unified_inline_edit_with_frame(&mut self, frame_nr: Option<u64>) -> bool {
        let Some((line, draft)) = self.editing_unified_line.take() else {
            return false;
        };
        if !self.right_editable || self.disable_editing || line >= self.editable_right_line_count()
        {
            return false;
        }
        let before_ver = self.right_buf.version;
        let orig_hunk =
            if self.is_working_tree_git_diff && !self.cached_diff.changed_indices.is_empty() {
                let cur_idx = self
                    .current_diff_idx
                    .min(self.cached_diff.changed_indices.len() - 1);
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
            } else {
                None
            };
        if self.right_buf.line_cow_no_nl(line) != draft.as_str() {
            replace_single_line_in_buf(&mut self.right_buf, &mut self.right_view, line, &draft);
        }
        let modified = self.right_buf.version != before_ver;
        if modified {
            self.active_pane_right = true;
            if !draft.contains('\n') {
                self.last_inline_edit = Some((self.right_buf.version, line));
            }
            if let (Some(frame_nr), Some((orig_range, orig_was_staged))) = (frame_nr, orig_hunk) {
                self.same_frame_inline_commit = Some(PreCommitHunkSnapshot {
                    frame_nr,
                    orig_range,
                    orig_was_staged,
                    edited_line: line,
                });
            }
        }
        modified
    }

    /// Returns the [`StagedHunkKey`] identifying the current diff snapshot.
    pub(crate) fn current_staged_hunk_key(&self) -> StagedHunkKey {
        StagedHunkKey {
            refresh_epoch: self.refresh_epoch,
            left_version: self.left_buf.version,
            right_version: self.right_buf.version,
            diff_opts: self.diff_opts,
        }
    }

    /// Updates `staged_hunk_ids` and records the [`StagedHunkKey`] they correspond to.
    pub(crate) fn set_staged_hunk_ids(&mut self, ids: HashSet<usize>) {
        self.staged_hunk_ids = ids;
        self.staged_hunk_ids_key = Some(self.current_staged_hunk_key());
    }

    /// Clears repository-scoped staged hunk state (active and stashed) and its cache key.
    pub(crate) fn clear_staged_hunk_cache(&mut self) {
        self.staged_hunk_ids.clear();
        self.staged_hunk_ids_key = None;
        self.clear_stashed_staged_hunk_ids();
    }

    /// Clears any stashed staged hunk IDs held while sides are swapped (`Working` | `HEAD`).
    pub(crate) fn clear_stashed_staged_hunk_ids(&mut self) {
        if let Some(ref mut stashed) = self.stashed_working_tree_git_diff {
            stashed.staged_hunk_ids.clear();
        }
    }

    /// Clears any transient same-frame inline-commit snapshot; returns `true` if one was present.
    pub(super) fn clear_same_frame_inline_commit(&mut self) -> bool {
        self.same_frame_inline_commit.take().is_some()
    }

    pub(crate) fn is_dirty(&self) -> bool {
        let unified_inline_dirty =
            self.target_right_path.is_some() && self.has_dirty_unified_inline_edit();
        let right_dirty = self.target_right_path.is_some()
            && self.right_editable
            && self.right_buf.version != self.saved_right_version;
        let left_dirty = self.target_left_path.is_some()
            && self.left_editable
            && self.left_buf.version != self.saved_left_version;
        right_dirty || left_dirty || unified_inline_dirty
    }

    pub(crate) fn has_editable_target(&self) -> bool {
        !self.disable_editing
            && ((self.target_right_path.is_some() && self.right_editable)
                || (self.target_left_path.is_some() && self.left_editable))
    }

    pub(crate) fn collect_pending_saves(&self) -> Vec<(PathBuf, String)> {
        let mut out = Vec::new();
        if let Some(ref p) = self.target_left_path {
            if self.left_editable && self.left_buf.version != self.saved_left_version {
                out.push((p.clone(), self.left_buf.text()));
            }
        }
        if let Some(ref p) = self.target_right_path {
            if self.right_editable
                && (self.right_buf.version != self.saved_right_version
                    || self.has_dirty_unified_inline_edit())
            {
                out.push((p.clone(), self.right_text_for_save()));
            }
        }
        out
    }

    pub(crate) fn collect_all_editable_saves(&self) -> Vec<(PathBuf, String)> {
        let pending = self.collect_pending_saves();
        if !pending.is_empty() {
            return pending;
        }
        let mut out = Vec::new();
        if let Some(ref p) = self.target_left_path {
            if self.left_editable {
                out.push((p.clone(), self.left_buf.text()));
            }
        }
        if let Some(ref p) = self.target_right_path {
            if self.right_editable {
                out.push((p.clone(), self.right_text_for_save()));
            }
        }
        out
    }

    pub(crate) fn clear_syntax_caches(&mut self) {
        self.left_syntax_cache = None;
        self.right_syntax_cache = None;
    }

    pub(crate) fn mark_saved(&mut self) {
        self.mark_side_saved(true);
        self.mark_side_saved(false);
    }

    pub(crate) fn mark_side_saved(&mut self, is_left: bool) {
        if is_left {
            self.saved_left_version = self.left_buf.version;
            self.base_left_text = self.left_buf.text();
            if self.target_left_path.is_some() {
                self.target_left_baseline = Some(self.base_left_text.clone());
            }
        } else {
            self.saved_right_version = self.right_buf.version;
            self.base_right_text = self.right_buf.text();
            if self.target_right_path.is_some() {
                self.target_right_baseline = Some(self.base_right_text.clone());
            }
        }
    }

    /// Detects the syntax language for this diff tab, preferring path hints and falling back
    /// to the first non-empty line across right/left buffers for shebang detection.
    pub(super) fn detect_language(&self) -> LanguageId {
        let first_line = {
            let r = self.right_buf.line_cow_no_nl(0);
            if r.is_empty() {
                self.left_buf.line_cow_no_nl(0)
            } else {
                r
            }
        };
        LanguageId::detect(
            self.right_buf
                .path
                .as_deref()
                .or(self.left_buf.path.as_deref())
                .or(self.syntax_path_hint.as_deref()),
            &first_line,
        )
    }

    /// Swaps left and right documents, labels, views, editability, and save targets.
    ///
    /// When swapping a working-tree Git diff (`HEAD` vs `Working`), clears
    /// `is_working_tree_git_diff` and `staged_hunk_ids` while stashing them so swapping back
    /// restores the Git staging orientation cleanly (dropping stale `staged_hunk_ids` if either
    /// buffer was edited while swapped).
    pub(crate) fn swap_sides(&mut self) {
        if self.commit_unified_inline_edit() {
            self.recompute_diff_and_folds();
        }
        self.same_frame_inline_commit = None;
        self.last_inline_edit = None;
        std::mem::swap(&mut self.left_label, &mut self.right_label);
        std::mem::swap(&mut self.left_buf, &mut self.right_buf);
        std::mem::swap(&mut self.left_view, &mut self.right_view);
        std::mem::swap(&mut self.left_editable, &mut self.right_editable);
        std::mem::swap(&mut self.target_left_path, &mut self.target_right_path);
        std::mem::swap(
            &mut self.target_left_disk_snapshot,
            &mut self.target_right_disk_snapshot,
        );
        std::mem::swap(&mut self.saved_left_version, &mut self.saved_right_version);
        std::mem::swap(&mut self.base_left_text, &mut self.base_right_text);
        std::mem::swap(
            &mut self.target_left_baseline,
            &mut self.target_right_baseline,
        );
        std::mem::swap(&mut self.left_syntax_cache, &mut self.right_syntax_cache);
        std::mem::swap(&mut self.left_visible_cache, &mut self.right_visible_cache);
        self.active_pane_right = !self.active_pane_right;
        self.editing_unified_line = None;
        self.expanded_unified_hunks.clear();
        self.refresh_epoch = self.refresh_epoch.wrapping_add(1);

        if self.is_working_tree_git_diff {
            self.is_working_tree_git_diff = false;
            let staged = std::mem::take(&mut self.staged_hunk_ids);
            self.staged_hunk_ids_key = None;
            self.stashed_working_tree_git_diff = Some(StashedWorkingTreeGitDiff {
                staged_hunk_ids: staged,
                swapped_versions: (self.left_buf.version, self.right_buf.version),
                diff_opts: self.diff_opts,
            });
        } else if let Some(stashed) = self.stashed_working_tree_git_diff.take() {
            self.is_working_tree_git_diff = true;
            // After swapping back, right_buf is what was left_buf while swapped and vice versa.
            if (self.right_buf.version, self.left_buf.version) == stashed.swapped_versions
                && self.diff_opts == stashed.diff_opts
            {
                self.staged_hunk_ids = stashed.staged_hunk_ids;
            } else {
                self.staged_hunk_ids.clear();
            }
            self.staged_hunk_ids_key = None;
        }

        self.last_versions = (u64::MAX, u64::MAX);
        self.recompute_diff_and_folds();
    }

    /// Resolves whether a text-view command targets the right pane (`true`) or left pane (`false`).
    ///
    /// Mirrors `two_way_ui`'s focus rule: read-only commands (`Copy`, `SelectAll`) always honor
    /// `active_pane_right`, while mutating commands (`Undo`, `Redo`, `Paste`, `Cut`, line edits)
    /// route to the sole editable pane whenever `active_pane_right` points at a read-only pane.
    pub(crate) fn effective_target_is_right(&self, mutates_buffer: bool) -> bool {
        if !mutates_buffer {
            return self.active_pane_right;
        }
        let eff_left = self.left_editable && !self.disable_editing;
        let eff_right = self.right_editable && !self.disable_editing;
        if self.active_pane_right {
            eff_right || !eff_left
        } else {
            !eff_left && eff_right
        }
    }

    /// Returns `(path, line, col)` for `F4` Open in Editor from the active pane (falling back to the other pane).
    pub(crate) fn source_jump_target(&self) -> Option<(PathBuf, usize, usize)> {
        let pane_target = |path: &Option<PathBuf>, buf: &TextBuffer, view: &EditorViewState| {
            path.as_ref().map(|p| {
                let (line, col) = buf.char_to_line_col(view.carets.primary().head);
                (p.clone(), line, col)
            })
        };
        if self.active_pane_right {
            pane_target(&self.target_right_path, &self.right_buf, &self.right_view)
                .or_else(|| pane_target(&self.target_left_path, &self.left_buf, &self.left_view))
        } else {
            pane_target(&self.target_left_path, &self.left_buf, &self.left_view)
                .or_else(|| pane_target(&self.target_right_path, &self.right_buf, &self.right_view))
        }
    }

    /// Applies hunk `h_idx` from Left -> Right (`left_to_right = true`) or Right -> Left (`false`),
    /// optionally appending (`append = true`, `Ctrl+Click`) instead of replacing.
    pub(super) fn apply_hunk(&mut self, h_idx: usize, left_to_right: bool, append: bool) -> bool {
        let Some(h) = self.cached_diff.hunks.get(h_idx).cloned() else {
            return false;
        };
        self.commit_unified_inline_edit();
        self.last_inline_edit = None;
        self.same_frame_inline_commit = None;
        if left_to_right {
            let updated =
                apply_hunk_left_to_right(&self.left_buf.text(), &self.right_buf.text(), &h, append);
            self.right_buf
                .replace_all_text(&updated, &mut self.right_view.carets);
            self.active_pane_right = true;
        } else {
            let updated =
                apply_hunk_right_to_left(&self.left_buf.text(), &self.right_buf.text(), &h, append);
            self.left_buf
                .replace_all_text(&updated, &mut self.left_view.carets);
            self.active_pane_right = false;
        }
        true
    }

    /// Recomputes `cached_diff` with `self.diff_opts` and rebuilds paired unchanged folds when `collapse_unchanged` is enabled.
    pub(crate) fn recompute_diff_and_folds(&mut self) {
        let prev_selected_range = self
            .cached_diff
            .changed_indices
            .get(self.current_diff_idx)
            .and_then(|&idx| self.cached_diff.hunks.get(idx))
            .map(|h| (h.left_start, h.left_end, h.right_start, h.right_end));
        let inline_edited_line = self
            .last_inline_edit
            .take()
            .and_then(|(ver, line)| (ver == self.right_buf.version).then_some(line));
        let left_changed = self.left_buf.version != self.last_versions.0;
        let right_changed = self.right_buf.version != self.last_versions.1;
        let opts_changed = self.diff_opts != self.last_diff_opts;

        let new_diff = compute_diff_with_options(
            &self.left_buf.text(),
            &self.right_buf.text(),
            self.diff_opts,
        );

        // Remap or clear sequential `staged_hunk_ids` whenever buffers or diff options changed
        // (skipping the `u64::MAX` sentinel used by `swap_sides()` to force a clean recompute,
        // and skipping when `staged_hunk_ids` was already delivered for the new snapshot).
        let is_swap_sentinel = self.last_versions == (u64::MAX, u64::MAX);
        let already_fresh_for_new_state =
            self.staged_hunk_ids_key == Some(self.current_staged_hunk_key());
        // Preserve previously expanded unchanged blocks across in-place diff recomputes so
        // committing an edit on PointerDown or Enter does not snap the block shut mid-click.
        // Anchor on the unchanged side so multi-line edits on the other side do not shift
        // expansion onto an unrelated block.
        let expanded_anchor = if self.collapse_unchanged
            && self.last_collapse_unchanged
            && !is_swap_sentinel
            && !self.expanded_unified_hunks.is_empty()
        {
            if !left_changed {
                ExpandedRangeAnchor::Left(
                    self.expanded_unified_hunks
                        .iter()
                        .filter_map(|&h_idx| self.cached_diff.hunks.get(h_idx))
                        .filter(|h| h.kind == HunkKind::Unchanged && h.left_end > h.left_start)
                        .map(|h| (h.left_start, h.left_end))
                        .collect(),
                )
            } else if !right_changed {
                ExpandedRangeAnchor::Right(
                    self.expanded_unified_hunks
                        .iter()
                        .filter_map(|&h_idx| self.cached_diff.hunks.get(h_idx))
                        .filter(|h| h.kind == HunkKind::Unchanged && h.right_end > h.right_start)
                        .map(|h| (h.right_start, h.right_end))
                        .collect(),
                )
            } else {
                ExpandedRangeAnchor::None
            }
        } else {
            ExpandedRangeAnchor::None
        };
        if self.is_working_tree_git_diff
            && !is_swap_sentinel
            && !already_fresh_for_new_state
            && (left_changed || right_changed || opts_changed)
        {
            self.staged_hunk_ids_key = None;
            if !self.staged_hunk_ids.is_empty() {
                if opts_changed || left_changed {
                    self.staged_hunk_ids.clear();
                } else if let Some(edited_line) = inline_edited_line {
                    let mut remapped = HashSet::new();
                    for old_h in &self.cached_diff.hunks {
                        if !self.staged_hunk_ids.contains(&old_h.id) {
                            continue;
                        }
                        if edited_line >= old_h.right_start && edited_line < old_h.right_end {
                            continue;
                        }
                        if let Some(new_h) = new_diff.hunks.iter().find(|nh| {
                            nh.kind == old_h.kind
                                && (nh.left_start, nh.left_end, nh.right_start, nh.right_end)
                                    == (
                                        old_h.left_start,
                                        old_h.left_end,
                                        old_h.right_start,
                                        old_h.right_end,
                                    )
                        }) {
                            remapped.insert(new_h.id);
                        }
                    }
                    self.staged_hunk_ids = remapped;
                } else {
                    // Multi-line or Side-by-Side edit: clear stale sequential IDs immediately;
                    // the background GitWorker refresh restores exact staged hunk IDs.
                    self.staged_hunk_ids.clear();
                }
            }
        }

        self.cached_diff = new_diff;
        self.diff_version = self.diff_version.wrapping_add(1);
        self.last_versions = (self.left_buf.version, self.right_buf.version);
        self.last_diff_opts = self.diff_opts;
        self.last_collapse_unchanged = self.collapse_unchanged;
        self.overlay_cache.invalidate();
        self.left_visible_cache.invalidate();
        self.right_visible_cache.invalidate();
        self.unified_rows_cache.invalidate();
        self.unified_wrap_cache.invalidate();
        if let Some(prev_range) = prev_selected_range {
            if let Some(pos) = self.cached_diff.changed_indices.iter().position(|&idx| {
                self.cached_diff.hunks.get(idx).is_some_and(|h| {
                    (h.left_start, h.left_end, h.right_start, h.right_end) == prev_range
                })
            }) {
                self.current_diff_idx = pos;
            } else if !self.cached_diff.changed_indices.is_empty() {
                self.current_diff_idx = self
                    .current_diff_idx
                    .min(self.cached_diff.changed_indices.len() - 1);
            } else {
                self.current_diff_idx = 0;
            }
        } else if !self.cached_diff.changed_indices.is_empty() {
            self.current_diff_idx = self
                .current_diff_idx
                .min(self.cached_diff.changed_indices.len() - 1);
        } else {
            self.current_diff_idx = 0;
        }
        self.rebuild_unchanged_folds(&expanded_anchor);
    }

    fn rebuild_unchanged_folds(&mut self, expanded_anchor: &ExpandedRangeAnchor) {
        self.left_view.custom_folds.clear();
        self.right_view.custom_folds.clear();
        self.left_view.collapsed_folds.clear();
        self.right_view.collapsed_folds.clear();
        self.unchanged_fold_pairs.clear();
        self.expanded_unified_hunks.clear();

        if !self.collapse_unchanged {
            return;
        }
        let hunks_len = self.cached_diff.hunks.len();
        for (h_idx, h) in self.cached_diff.hunks.iter().enumerate() {
            if h.kind != HunkKind::Unchanged {
                continue;
            }
            let len = (h.left_end.saturating_sub(h.left_start))
                .min(h.right_end.saturating_sub(h.right_start));
            let top_ctx = if h_idx == 0 {
                0
            } else {
                COLLAPSE_CONTEXT_LINES
            };
            let bot_ctx = if h_idx + 1 == hunks_len {
                0
            } else {
                COLLAPSE_CONTEXT_LINES
            };
            // Fold starts at `start_off` (keeping that line visible with the pill) and hides `start_off+1..=end_off`.
            let start_off = if top_ctx == 0 { 0 } else { top_ctx - 1 };
            let end_limit = len.saturating_sub(bot_ctx);
            if end_limit <= start_off + 4 {
                continue;
            }
            let end_off = end_limit - 1;
            let hidden = end_off - start_off;
            let ls = h.left_start + start_off;
            let le = h.left_start + end_off;
            let rs = h.right_start + start_off;
            let re = h.right_start + end_off;
            let placeholder = format!("... {hidden} unchanged lines ...");
            self.left_view.custom_folds.push(FoldRegion {
                start_line: ls,
                end_line: le,
                placeholder: placeholder.clone(),
                kind: FoldKind::CustomSelection,
            });
            self.right_view.custom_folds.push(FoldRegion {
                start_line: rs,
                end_line: re,
                placeholder,
                kind: FoldKind::CustomSelection,
            });
            self.left_view.collapsed_folds.insert(ls);
            self.right_view.collapsed_folds.insert(rs);
            self.unchanged_fold_pairs.push((ls, rs));
        }
        // Keep previously expanded unchanged blocks and any active Unified inline-edit line
        // expanded so committing an edit never snaps an expanded block shut mid-click or strands
        // a newly focused inline `TextEdit` behind a `CollapsedBanner`.
        let edit_line_opt = self.editing_unified_line.as_ref().map(|(l, _)| *l);
        let has_anchor = match expanded_anchor {
            ExpandedRangeAnchor::Left(v) | ExpandedRangeAnchor::Right(v) => !v.is_empty(),
            ExpandedRangeAnchor::None => false,
        };
        if has_anchor || edit_line_opt.is_some() {
            for (h_idx, h) in self.cached_diff.hunks.iter().enumerate() {
                if h.kind != HunkKind::Unchanged {
                    continue;
                }
                let overlaps_prev = match expanded_anchor {
                    ExpandedRangeAnchor::Left(ranges) => ranges
                        .iter()
                        .any(|&(l0, l1)| h.left_start < l1 && h.left_end > l0),
                    ExpandedRangeAnchor::Right(ranges) => ranges
                        .iter()
                        .any(|&(r0, r1)| h.right_start < r1 && h.right_end > r0),
                    ExpandedRangeAnchor::None => false,
                };
                let contains_edit =
                    edit_line_opt.is_some_and(|line| line >= h.right_start && line < h.right_end);
                if overlaps_prev || contains_edit {
                    self.expanded_unified_hunks.insert(h_idx);
                }
            }
        }
    }

    /// Captures the pre-viewport collapsed state for each paired unchanged fold into a reusable
    /// scratch buffer (zero per-frame allocations).
    pub(super) fn snapshot_paired_fold_states(&mut self) {
        self.fold_sync_scratch.clear();
        if self.unchanged_fold_pairs.is_empty() {
            return;
        }
        for &(ls, rs) in &self.unchanged_fold_pairs {
            self.fold_sync_scratch.push((
                self.left_view.collapsed_folds.contains(&ls),
                self.right_view.collapsed_folds.contains(&rs),
            ));
        }
    }

    /// Mirrors any paired unchanged fold toggle detected since [`Self::snapshot_paired_fold_states`].
    /// Returns `true` when either pane's collapsed fold set was updated.
    pub(super) fn sync_paired_unchanged_folds_from_snapshot(&mut self) -> bool {
        if self.unchanged_fold_pairs.is_empty() {
            return false;
        }
        let mut changed = false;
        for (&(ls, rs), &(l_was, r_was)) in self
            .unchanged_fold_pairs
            .iter()
            .zip(self.fold_sync_scratch.iter())
        {
            let l_now = self.left_view.collapsed_folds.contains(&ls);
            let r_now = self.right_view.collapsed_folds.contains(&rs);
            if l_now != l_was {
                changed = true;
                if l_now {
                    self.right_view.collapsed_folds.insert(rs);
                } else {
                    self.right_view.collapsed_folds.remove(&rs);
                }
            } else if r_now != r_was {
                changed = true;
                if r_now {
                    self.left_view.collapsed_folds.insert(ls);
                } else {
                    self.left_view.collapsed_folds.remove(&ls);
                }
            }
        }
        changed
    }

    #[cfg(test)]
    pub(super) fn sync_paired_unchanged_folds(
        &mut self,
        prev_left: &HashSet<usize>,
        prev_right: &HashSet<usize>,
    ) {
        self.fold_sync_scratch.clear();
        for &(ls, rs) in &self.unchanged_fold_pairs {
            self.fold_sync_scratch
                .push((prev_left.contains(&ls), prev_right.contains(&rs)));
        }
        let _ = self.sync_paired_unchanged_folds_from_snapshot();
    }

    /// Steps `current_diff_idx` by `delta` (`+1` next, `-1` prev) and scrolls to that hunk.
    pub(super) fn step_diff_hunk(&mut self, delta: isize, line_height: f32) {
        self.same_frame_inline_commit = None;
        let count = self.cached_diff.changed_indices.len();
        if count == 0 {
            return;
        }
        self.current_diff_idx = if delta < 0 {
            (self.current_diff_idx + count - 1) % count
        } else {
            (self.current_diff_idx + 1) % count
        };
        let h_idx = self.cached_diff.changed_indices[self.current_diff_idx];
        self.scroll_to_hunk(h_idx, line_height);
    }

    pub(super) fn scroll_to_hunk(&mut self, h_idx: usize, line_height: f32) {
        if self.unified_mode {
            self.unified_scroll_to_hunk = Some(h_idx);
            return;
        }
        let Some(h) = self.cached_diff.hunks.get(h_idx) else {
            return;
        };
        let left_start = h.left_start;
        let right_start = h.right_start;
        let left_snap_folds = self.left_view.snap_folds_arc();
        let right_snap_folds = self.right_view.snap_folds_arc();
        let left_vis = self.left_visible_cache.resolve(
            self.left_view.display_line_indices().is_some(),
            self.left_buf.version,
            self.left_buf.len_lines(),
            &self.left_view,
            &left_snap_folds,
        );
        let right_vis = self.right_visible_cache.resolve(
            self.right_view.display_line_indices().is_some(),
            self.right_buf.version,
            self.right_buf.len_lines(),
            &self.right_view,
            &right_snap_folds,
        );
        let l_row = left_vis.line_to_vis_row(left_start);
        let r_row = right_vis.line_to_vis_row(right_start);
        self.left_view.scroll_y = (l_row.saturating_sub(3) as f32 * line_height).max(0.0);
        self.right_view.scroll_y = (r_row.saturating_sub(3) as f32 * line_height).max(0.0);
    }

    /// Ensures the cached diff line overlays are up to date for `pal` and current `diff_opts`.
    pub(super) fn ensure_overlays(&mut self, pal: &ThemePalette) -> bool {
        let key = DiffOverlayKey {
            diff_version: self.diff_version,
            hunks_len: self.cached_diff.hunks.len(),
            changed_len: self.cached_diff.changed_indices.len(),
            highlight: self.diff_opts.highlight,
            colors: DiffOverlayColors::from_palette(pal),
        };
        self.overlay_cache.ensure(&self.cached_diff, key)
    }

    /// Refreshes left/right snapshots from a [`DiffTabSpec`] when re-opening an already-open diff
    /// tab if the user has no unsaved edits in either pane.
    pub(crate) fn refresh_if_clean(&mut self, spec: DiffTabSpec<'_>) {
        if self.is_dirty() {
            return;
        }
        self.tab_title = spec.tab_title;
        self.tooltip = spec.tooltip;
        self.left_label = spec.left.label;
        self.right_label = spec.right.label;
        self.left_buf = TextBuffer::from_str(BufferId(900_001), &self.left_label, spec.left.text);
        self.right_buf =
            TextBuffer::from_str(BufferId(900_002), &self.right_label, spec.right.text);
        if let Some(ref p) = spec.target_right_path {
            self.left_buf.path = Some(p.clone());
            self.right_buf.path = Some(p.clone());
        }
        self.left_buf.read_only = !spec.left.editable || self.disable_editing;
        self.right_buf.read_only = !spec.right.editable || self.disable_editing;
        self.left_editable = spec.left.editable;
        self.right_editable = spec.right.editable;
        self.target_left_path = None;
        self.target_left_disk_snapshot = None;
        self.target_right_disk_snapshot = spec
            .target_right_path
            .as_deref()
            .and_then(|p| crag_core::DiskSnapshot::capture_from_path(p).ok().flatten());
        self.target_right_path = spec.target_right_path;
        let left_text_changed = self.base_left_text != spec.left.text;
        let right_text_changed = self.base_right_text != spec.right.text;
        if self.dedup_key != spec.dedup_key {
            self.image_diff = None;
        } else if let Some(ref mut im) = self.image_diff {
            if left_text_changed || right_text_changed {
                im.generation = im.generation.wrapping_add(1).max(1);
            }
            if left_text_changed {
                im.left.last_svg_version = u64::MAX;
            } else if !matches!(
                im.left.state,
                crate::widgets::image_viewer::ImageLoadState::Loading
            ) {
                im.left.last_svg_version = self.left_buf.version;
            }
            if right_text_changed {
                im.right.last_svg_version = u64::MAX;
            } else if !matches!(
                im.right.state,
                crate::widgets::image_viewer::ImageLoadState::Loading
            ) {
                im.right.last_svg_version = self.right_buf.version;
            }
        }
        self.saved_left_version = self.left_buf.version;
        self.saved_right_version = self.right_buf.version;
        self.base_left_text = self.left_buf.text();
        self.base_right_text = self.right_buf.text();
        self.target_left_baseline = None;
        self.target_right_baseline = self
            .target_right_path
            .as_ref()
            .map(|_| self.base_right_text.clone());
        self.current_diff_idx = 0;
        self.refresh_epoch = self.refresh_epoch.wrapping_add(1);
        self.expanded_unified_hunks.clear();
        self.editing_unified_line = None;
        self.last_inline_edit = None;
        self.same_frame_inline_commit = None;
        self.staged_hunk_ids.clear();
        self.staged_hunk_ids_key = None;
        self.stashed_working_tree_git_diff = None;
        self.left_syntax_cache = None;
        self.right_syntax_cache = None;
        if self.left_view.scroll_y == 0.0 && self.right_view.scroll_y == 0.0 {
            self.pending_scroll_to_first_hunk = true;
        }
        self.recompute_diff_and_folds();
    }
}

pub(super) fn line_to_vis_row(visible: &[usize], line: usize) -> usize {
    visible.partition_point(|&l| l < line)
}

pub(super) fn vis_row_to_line_f(visible: &[usize], vis_row_f: f32) -> f32 {
    if visible.is_empty() {
        return 0.0;
    }
    let idx = (vis_row_f.floor().max(0.0) as usize).min(visible.len() - 1);
    let line = visible[idx];
    let first = visible.partition_point(|&l| l < line);
    let end = visible.partition_point(|&l| l <= line);
    let run_len = (end - first).max(1) as f32;
    let next_line = visible.get(end).copied().unwrap_or(line + 1) as f32;
    let t = ((vis_row_f - first as f32) / run_len).clamp(0.0, 1.0);
    line as f32 + t * (next_line - line as f32)
}

pub(super) fn line_f_to_vis_row_f(visible: &[usize], line_f: f32) -> f32 {
    if visible.is_empty() {
        return 0.0;
    }
    let base = line_f.floor().max(0.0) as usize;
    let first = visible.partition_point(|&l| l < base);
    let end = visible.partition_point(|&l| l <= base);
    if first < end {
        let run_len = (end - first) as f32;
        let next_line = visible.get(end).copied().unwrap_or(base + 1) as f32;
        let span = (next_line - base as f32).max(1.0);
        let t = ((line_f - base as f32) / span).clamp(0.0, 1.0);
        first as f32 + t * run_len
    } else if first == 0 {
        0.0
    } else if first >= visible.len() {
        visible.len() as f32
    } else {
        let prev_line = visible[first - 1];
        let prev_first = visible.partition_point(|&l| l < prev_line);
        let run_len = (first - prev_first).max(1) as f32;
        let prev = prev_line as f32;
        let next = visible[first] as f32;
        let span = (next - prev).max(1.0);
        prev_first as f32 + ((line_f - prev) / span).clamp(0.0, 1.0) * run_len
    }
}

pub(super) fn map_scroll_across_diff_map(
    diff: &DocumentDiff,
    src_scroll_y: f32,
    line_height: f32,
    src_visible: VisibleLineMap<'_>,
    dst_visible: VisibleLineMap<'_>,
    left_to_right: bool,
) -> f32 {
    if line_height <= 0.1 || diff.hunks.is_empty() {
        return src_scroll_y.max(0.0);
    }
    let src_vis_row_f = (src_scroll_y / line_height).max(0.0);
    let src_line_f = src_visible.vis_row_to_line_f(src_vis_row_f);

    let mut mapped_dst_line_f = src_line_f;
    let mut found = false;
    for h in &diff.hunks {
        let (s0, s1, d0, d1) = if left_to_right {
            (
                h.left_start as f32,
                h.left_end as f32,
                h.right_start as f32,
                h.right_end as f32,
            )
        } else {
            (
                h.right_start as f32,
                h.right_end as f32,
                h.left_start as f32,
                h.left_end as f32,
            )
        };
        if src_line_f >= s0 && src_line_f < s1 {
            let t = if s1 > s0 {
                (src_line_f - s0) / (s1 - s0)
            } else {
                0.0
            };
            mapped_dst_line_f = d0 + t * (d1 - d0);
            found = true;
            break;
        }
        if src_line_f < s0 {
            mapped_dst_line_f = d0;
            found = true;
            break;
        }
        mapped_dst_line_f = d1;
    }
    if !found && src_line_f <= 0.0 {
        mapped_dst_line_f = 0.0;
    }

    (dst_visible.line_f_to_vis_row_f(mapped_dst_line_f) * line_height).max(0.0)
}

#[cfg(test)]
pub(super) fn map_scroll_across_diff(
    diff: &DocumentDiff,
    src_scroll_y: f32,
    line_height: f32,
    src_visible: &[usize],
    dst_visible: &[usize],
    left_to_right: bool,
) -> f32 {
    map_scroll_across_diff_map(
        diff,
        src_scroll_y,
        line_height,
        VisibleLineMap::Indexed(src_visible),
        VisibleLineMap::Indexed(dst_visible),
        left_to_right,
    )
}

fn replace_single_line_in_text(text: &str, line_idx: usize, new_line: &str) -> String {
    let ends_nl = text.ends_with('\n');
    let mut lines: Vec<String> = if text.is_empty() {
        vec![String::new()]
    } else {
        text.split('\n').map(str::to_string).collect()
    };
    if ends_nl && lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    if line_idx < lines.len() {
        lines[line_idx] = new_line.to_string();
        let mut updated = lines.join("\n");
        if ends_nl {
            updated.push('\n');
        }
        updated
    } else {
        text.to_string()
    }
}

pub(super) fn replace_single_line_in_buf(
    buf: &mut TextBuffer,
    view: &mut EditorViewState,
    line_idx: usize,
    new_line: &str,
) {
    let text = buf.text();
    let updated = replace_single_line_in_text(&text, line_idx, new_line);
    if updated != text {
        buf.replace_all_text(&updated, &mut view.carets);
    }
}
