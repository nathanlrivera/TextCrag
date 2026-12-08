//! 2-Way Intra-Line Diff engine (`similar`), Gutter VCS hunks, Rollback (`Ctrl+Alt+Z`),
//! and Partial Hunk Application for partial line/hunk Git commits.

mod patch;

pub use patch::{
    apply_hunk_left_to_right, apply_hunk_right_to_left,
    apply_hunk_selection_to_working_bytes_with_encoding, rollback_hunk_selection_text,
};
#[cfg(test)]
pub(crate) use patch::{apply_hunk_selection_to_working_bytes, rollback_gutter_hunk};
pub(crate) use patch::{
    apply_selected_hunks, decode_normalized_blob_for_hunk, dominant_raw_eol, join_lines_like,
    line_has_raw_eol, normalize_lf, splice_raw_lines, split_lines_preserve_empty,
    split_raw_line_eol, split_raw_lines,
};

use serde::{Deserialize, Serialize};
use similar::{Algorithm, ChangeTag, DiffOp, TextDiff};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DiffIgnoreMode {
    #[default]
    DoNotIgnore,
    TrimWhitespaces,
    IgnoreWhitespaces,
    IgnoreWhitespacesAndEmptyLines,
}

impl DiffIgnoreMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::DoNotIgnore => "Do not ignore",
            Self::TrimWhitespaces => "Trim whitespaces",
            Self::IgnoreWhitespaces => "Ignore whitespaces",
            Self::IgnoreWhitespacesAndEmptyLines => "Ignore whitespaces and empty lines",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::DoNotIgnore => "None",
            Self::TrimWhitespaces => "Trim WS",
            Self::IgnoreWhitespaces => "All WS",
            Self::IgnoreWhitespacesAndEmptyLines => "WS & Empty",
        }
    }

    pub fn all() -> &'static [Self] {
        &[
            Self::DoNotIgnore,
            Self::TrimWhitespaces,
            Self::IgnoreWhitespaces,
            Self::IgnoreWhitespacesAndEmptyLines,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DiffHighlightMode {
    #[default]
    HighlightWords,
    HighlightCharacters,
    HighlightLines,
    SplitChanges,
    DoNotHighlight,
}

impl DiffHighlightMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::HighlightWords => "Highlight words",
            Self::HighlightCharacters => "Highlight characters",
            Self::HighlightLines => "Highlight lines",
            Self::SplitChanges => "Highlight split changes",
            Self::DoNotHighlight => "Do not highlight",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::HighlightWords => "Words",
            Self::HighlightCharacters => "Chars",
            Self::HighlightLines => "Lines",
            Self::SplitChanges => "Split",
            Self::DoNotHighlight => "Off",
        }
    }

    pub fn all() -> &'static [Self] {
        &[
            Self::HighlightWords,
            Self::HighlightCharacters,
            Self::HighlightLines,
            Self::SplitChanges,
            Self::DoNotHighlight,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DiffOptions {
    pub ignore: DiffIgnoreMode,
    pub highlight: DiffHighlightMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HunkKind {
    Unchanged,
    Added,
    Removed,
    Modified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineSpan {
    pub start_char: usize,
    pub end_char: usize,
}

#[derive(Debug, Clone)]
pub struct DiffHunk {
    pub id: usize,
    pub kind: HunkKind,
    /// 0-based line range `[left_start..left_end)` in left document.
    pub left_start: usize,
    pub left_end: usize,
    /// 0-based line range `[right_start..right_end)` in right document.
    pub right_start: usize,
    pub right_end: usize,
    /// Intra-line highlighted spans keyed by 0-based line index in left pane.
    pub left_inline: Vec<(usize, Vec<InlineSpan>)>,
    /// Intra-line highlighted spans keyed by 0-based line index in right pane.
    pub right_inline: Vec<(usize, Vec<InlineSpan>)>,
}

#[derive(Debug, Clone, Default)]
pub struct DocumentDiff {
    pub hunks: Vec<DiffHunk>,
    pub changed_indices: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HunkSelection {
    pub left_start: usize,
    pub left_end: usize,
    pub right_start: usize,
    pub right_end: usize,
    pub left_lines: Vec<String>,
    pub right_lines: Vec<String>,
    pub left_snapshot_hash: u128,
    pub right_snapshot_hash: u128,
}

impl HunkSelection {
    pub fn from_diff_hunk(left_text: &str, right_text: &str, hunk: &DiffHunk) -> Self {
        let left_lines_all = split_lines_preserve_empty(left_text);
        let right_lines_all = split_lines_preserve_empty(right_text);
        Self::from_diff_hunk_precomputed(
            &left_lines_all,
            &right_lines_all,
            snapshot_text_hash(left_text),
            snapshot_text_hash(right_text),
            hunk,
        )
    }

    fn from_diff_hunk_precomputed(
        left_lines_all: &[&str],
        right_lines_all: &[&str],
        left_snapshot_hash: u128,
        right_snapshot_hash: u128,
        hunk: &DiffHunk,
    ) -> Self {
        let ls = hunk.left_start.min(left_lines_all.len());
        let le = hunk.left_end.min(left_lines_all.len()).max(ls);
        let rs = hunk.right_start.min(right_lines_all.len());
        let re = hunk.right_end.min(right_lines_all.len()).max(rs);
        Self {
            left_start: ls,
            left_end: le,
            right_start: rs,
            right_end: re,
            left_lines: left_lines_all[ls..le]
                .iter()
                .copied()
                .map(str::to_string)
                .collect(),
            right_lines: right_lines_all[rs..re]
                .iter()
                .copied()
                .map(str::to_string)
                .collect(),
            left_snapshot_hash,
            right_snapshot_hash,
        }
    }

    pub fn validate_against_texts(&self, left_text: &str, right_text: &str) -> Result<(), String> {
        if snapshot_text_hash(left_text) != self.left_snapshot_hash {
            return Err("Stale hunk selection: baseline snapshot changed".to_string());
        }
        if snapshot_text_hash(right_text) != self.right_snapshot_hash {
            return Err("Stale hunk selection: target text changed".to_string());
        }
        let left_lines_all = split_lines_preserve_empty(left_text);
        let right_lines_all = split_lines_preserve_empty(right_text);
        if self.left_end > left_lines_all.len() || self.left_start > self.left_end {
            return Err("Stale hunk selection: baseline line range out of bounds".to_string());
        }
        if self.right_end > right_lines_all.len() || self.right_start > self.right_end {
            return Err("Stale hunk selection: target line range out of bounds".to_string());
        }
        let left_ok = left_lines_all[self.left_start..self.left_end]
            .iter()
            .zip(self.left_lines.iter())
            .all(|(a, b)| *a == b.as_str())
            && (self.left_end - self.left_start) == self.left_lines.len();
        if !left_ok {
            return Err("Stale hunk selection: baseline lines do not match".to_string());
        }
        let right_ok = right_lines_all[self.right_start..self.right_end]
            .iter()
            .zip(self.right_lines.iter())
            .all(|(a, b)| *a == b.as_str())
            && (self.right_end - self.right_start) == self.right_lines.len();
        if !right_ok {
            return Err("Stale hunk selection: target lines do not match".to_string());
        }
        Ok(())
    }
}

pub(crate) fn snapshot_text_hash(text: &str) -> u128 {
    let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for &b in text.as_bytes() {
        h ^= u128::from(b);
        h = h.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    h
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GutterHunk {
    pub id: usize,
    pub kind: HunkKind,
    /// 0-based line range in the current working buffer (`start == end` for pure deletions).
    pub start_line: usize,
    pub end_line: usize,
    /// Original lines from HEAD/index (for inline mini-diff popup & 1-click Rollback).
    pub original_lines: Vec<String>,
    /// Snapshot-bound identity for staging/unstaging/reverting this exact hunk.
    pub selection: HunkSelection,
}

pub fn compute_diff(left: &str, right: &str) -> DocumentDiff {
    compute_diff_with_options(left, right, DiffOptions::default())
}

pub fn compute_diff_with_options(left: &str, right: &str, opts: DiffOptions) -> DocumentDiff {
    let left_lines: Vec<&str> = split_lines_preserve_empty(left);
    let right_lines: Vec<&str> = split_lines_preserve_empty(right);

    // Build raw changed & unchanged line ranges `(kind, ls, le, rs, re)` mapped back to true 0-based line indices.
    let mut raw_segments: Vec<(HunkKind, usize, usize, usize, usize)> = Vec::new();
    match opts.ignore {
        DiffIgnoreMode::DoNotIgnore => {
            let diff = TextDiff::configure()
                .algorithm(Algorithm::Patience)
                .diff_slices(&left_lines, &right_lines);
            for op in diff.ops() {
                raw_segments.push(diff_op_to_segment(*op));
            }
        }
        DiffIgnoreMode::TrimWhitespaces => {
            let l_refs: Vec<&str> = left_lines.iter().copied().map(str::trim).collect();
            let r_refs: Vec<&str> = right_lines.iter().copied().map(str::trim).collect();
            let diff = TextDiff::configure()
                .algorithm(Algorithm::Patience)
                .diff_slices(&l_refs, &r_refs);
            for op in diff.ops() {
                raw_segments.push(diff_op_to_segment(*op));
            }
        }
        DiffIgnoreMode::IgnoreWhitespaces => {
            let l_keys: Vec<String> = left_lines
                .iter()
                .map(|s| s.chars().filter(|c| !c.is_whitespace()).collect())
                .collect();
            let r_keys: Vec<String> = right_lines
                .iter()
                .map(|s| s.chars().filter(|c| !c.is_whitespace()).collect())
                .collect();
            let l_refs: Vec<&str> = l_keys.iter().map(String::as_str).collect();
            let r_refs: Vec<&str> = r_keys.iter().map(String::as_str).collect();
            let diff = TextDiff::configure()
                .algorithm(Algorithm::Patience)
                .diff_slices(&l_refs, &r_refs);
            for op in diff.ops() {
                raw_segments.push(diff_op_to_segment(*op));
            }
        }
        DiffIgnoreMode::IgnoreWhitespacesAndEmptyLines => {
            let mut l_orig: Vec<usize> = Vec::new();
            let mut l_keys: Vec<String> = Vec::new();
            for (idx, line) in left_lines.iter().enumerate() {
                if !line.trim().is_empty() {
                    l_orig.push(idx);
                    l_keys.push(line.chars().filter(|c| !c.is_whitespace()).collect());
                }
            }
            let mut r_orig: Vec<usize> = Vec::new();
            let mut r_keys: Vec<String> = Vec::new();
            for (idx, line) in right_lines.iter().enumerate() {
                if !line.trim().is_empty() {
                    r_orig.push(idx);
                    r_keys.push(line.chars().filter(|c| !c.is_whitespace()).collect());
                }
            }
            let l_refs: Vec<&str> = l_keys.iter().map(String::as_str).collect();
            let r_refs: Vec<&str> = r_keys.iter().map(String::as_str).collect();
            let diff = TextDiff::configure()
                .algorithm(Algorithm::Patience)
                .diff_slices(&l_refs, &r_refs);

            let mut cur_l = 0usize;
            let mut cur_r = 0usize;
            for op in diff.ops() {
                let (kind, ks, ke, rks, rke) = diff_op_to_segment(*op);
                if kind == HunkKind::Unchanged {
                    continue;
                }
                let ls = if ke > ks {
                    l_orig[ks]
                } else {
                    l_orig.get(ks).copied().unwrap_or(left_lines.len())
                }
                .max(cur_l);
                let le = if ke > ks {
                    (l_orig[ke - 1] + 1).max(ls)
                } else {
                    ls
                };
                let rs = if rke > rks {
                    r_orig[rks]
                } else {
                    r_orig.get(rks).copied().unwrap_or(right_lines.len())
                }
                .max(cur_r);
                let re = if rke > rks {
                    (r_orig[rke - 1] + 1).max(rs)
                } else {
                    rs
                };

                if ls > cur_l || rs > cur_r {
                    raw_segments.push((HunkKind::Unchanged, cur_l, ls, cur_r, rs));
                }
                raw_segments.push((kind, ls, le, rs, re));
                cur_l = le;
                cur_r = re;
            }
            if cur_l < left_lines.len() || cur_r < right_lines.len() {
                raw_segments.push((
                    HunkKind::Unchanged,
                    cur_l,
                    left_lines.len(),
                    cur_r,
                    right_lines.len(),
                ));
            }
        }
    }

    // Optional `SplitChanges`: break uneven Replace blocks into paired Modified + trailing Added/Removed hunks.
    let segments: Vec<(HunkKind, usize, usize, usize, usize)> = if opts.highlight
        == DiffHighlightMode::SplitChanges
    {
        let mut expanded = Vec::with_capacity(raw_segments.len());
        for seg in raw_segments {
            let (kind, ls, le, rs, re) = seg;
            if kind == HunkKind::Modified {
                let l_len = le - ls;
                let r_len = re - rs;
                let common = l_len.min(r_len);
                if common > 0 && l_len != r_len {
                    expanded.push((HunkKind::Modified, ls, ls + common, rs, rs + common));
                    if r_len > common {
                        expanded.push((HunkKind::Added, ls + common, ls + common, rs + common, re));
                    } else {
                        expanded.push((
                            HunkKind::Removed,
                            ls + common,
                            le,
                            rs + common,
                            rs + common,
                        ));
                    }
                    continue;
                }
            }
            expanded.push(seg);
        }
        expanded
    } else {
        raw_segments
    };

    let filter_ws_spans = opts.ignore != DiffIgnoreMode::DoNotIgnore;
    let mut hunks = Vec::with_capacity(segments.len());
    let mut changed_indices = Vec::new();

    for (idx, (kind, ls, le, rs, re)) in segments.into_iter().enumerate() {
        let mut left_inline = Vec::new();
        let mut right_inline = Vec::new();
        if kind == HunkKind::Modified
            && matches!(
                opts.highlight,
                DiffHighlightMode::HighlightWords
                    | DiffHighlightMode::HighlightCharacters
                    | DiffHighlightMode::SplitChanges
            )
        {
            let pairs = (le - ls).min(re - rs);
            let char_level = opts.highlight == DiffHighlightMode::HighlightCharacters;
            for offset in 0..pairs {
                let l_line = left_lines[ls + offset];
                let r_line = right_lines[rs + offset];
                if l_line.len() > MAX_INLINE_DIFF_LINE_BYTES
                    || r_line.len() > MAX_INLINE_DIFF_LINE_BYTES
                {
                    continue;
                }
                let (li, ri) = compute_inline_diff(l_line, r_line, char_level, filter_ws_spans);
                if !li.is_empty() {
                    left_inline.push((ls + offset, li));
                }
                if !ri.is_empty() {
                    right_inline.push((rs + offset, ri));
                }
            }
        }

        if kind != HunkKind::Unchanged {
            changed_indices.push(idx);
        }
        hunks.push(DiffHunk {
            id: idx,
            kind,
            left_start: ls,
            left_end: le,
            right_start: rs,
            right_end: re,
            left_inline,
            right_inline,
        });
    }

    DocumentDiff {
        hunks,
        changed_indices,
    }
}

fn diff_op_to_segment(op: DiffOp) -> (HunkKind, usize, usize, usize, usize) {
    match op {
        DiffOp::Equal {
            old_index,
            new_index,
            len,
        } => (
            HunkKind::Unchanged,
            old_index,
            old_index + len,
            new_index,
            new_index + len,
        ),
        DiffOp::Insert {
            old_index,
            new_index,
            new_len,
        } => (
            HunkKind::Added,
            old_index,
            old_index,
            new_index,
            new_index + new_len,
        ),
        DiffOp::Delete {
            old_index,
            old_len,
            new_index,
        } => (
            HunkKind::Removed,
            old_index,
            old_index + old_len,
            new_index,
            new_index,
        ),
        DiffOp::Replace {
            old_index,
            old_len,
            new_index,
            new_len,
        } => (
            HunkKind::Modified,
            old_index,
            old_index + old_len,
            new_index,
            new_index + new_len,
        ),
    }
}

const MAX_INLINE_DIFF_LINE_BYTES: usize = 16_384;
const INLINE_DIFF_DEADLINE_MS: u64 = 50;

fn compute_inline_diff(
    left: &str,
    right: &str,
    char_level: bool,
    filter_ws: bool,
) -> (Vec<InlineSpan>, Vec<InlineSpan>) {
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_millis(INLINE_DIFF_DEADLINE_MS);
    let mut cfg = TextDiff::configure();
    cfg.deadline(deadline);
    let diff = if char_level {
        cfg.diff_chars(left, right)
    } else {
        cfg.diff_words(left, right)
    };
    let mut l_spans = Vec::new();
    let mut r_spans = Vec::new();
    let mut l_col = 0usize;
    let mut r_col = 0usize;

    for change in diff.iter_all_changes() {
        let val = change.value();
        let len = val.chars().count();
        let skip = filter_ws && val.trim().is_empty();
        match change.tag() {
            ChangeTag::Equal => {
                l_col += len;
                r_col += len;
            }
            ChangeTag::Delete => {
                if len > 0 && !skip {
                    l_spans.push(InlineSpan {
                        start_char: l_col,
                        end_char: l_col + len,
                    });
                }
                l_col += len;
            }
            ChangeTag::Insert => {
                if len > 0 && !skip {
                    r_spans.push(InlineSpan {
                        start_char: r_col,
                        end_char: r_col + len,
                    });
                }
                r_col += len;
            }
        }
    }
    (l_spans, r_spans)
}

/// Computes gutter VCS markers comparing `head_text` (left/base) vs `current_text` (right/working).
pub fn compute_gutter_hunks(head_text: &str, current_text: &str) -> Vec<GutterHunk> {
    let left_lines = split_lines_preserve_empty(head_text);
    let right_lines = split_lines_preserve_empty(current_text);
    let left_hash = snapshot_text_hash(head_text);
    let right_hash = snapshot_text_hash(current_text);
    let doc_diff = compute_diff_with_options(
        head_text,
        current_text,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::DoNotHighlight,
        },
    );

    doc_diff
        .hunks
        .into_iter()
        .filter(|h| h.kind != HunkKind::Unchanged)
        .map(|h| {
            let selection = HunkSelection::from_diff_hunk_precomputed(
                &left_lines,
                &right_lines,
                left_hash,
                right_hash,
                &h,
            );
            let original_lines = selection.left_lines.clone();
            GutterHunk {
                id: h.id,
                kind: h.kind,
                start_line: h.right_start,
                end_line: h.right_end,
                original_lines,
                selection,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
