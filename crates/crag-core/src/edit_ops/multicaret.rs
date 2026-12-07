//! Multi-caret selection expansion, occurrence matching, vertical caret cloning, and column selection.

use crate::buffer::TextBuffer;
use crate::caret::{Caret, CaretSet};
use crate::subword::word_range_at;
use crate::unicode_layout::visual_col_to_char_col;
use ropey::Rope;
use std::collections::HashSet;
use std::ops::ControlFlow;

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Streams non-overlapping UTF-8 matches of `needle` inside `rope.byte_slice(start_byte..end_byte)`
/// directly from rope chunks without allocating a full-file `String`.
fn for_each_match_in_rope_range(
    rope: &Rope,
    needle: &str,
    start_byte: usize,
    end_byte: usize,
    mut on_match: impl FnMut(usize) -> ControlFlow<()>,
) -> ControlFlow<()> {
    let n = needle.len();
    if n == 0 || start_byte >= end_byte || end_byte - start_byte < n {
        return ControlFlow::Continue(());
    }
    let needle_bytes = needle.as_bytes();
    let mut abs_byte = start_byte;
    let mut next_allowed = start_byte;
    let mut overlap: Vec<u8> = Vec::with_capacity(n.saturating_sub(1));
    let mut boundary_buf: Vec<u8> = Vec::new();

    for chunk in rope.byte_slice(start_byte..end_byte).chunks() {
        let cb = chunk.as_bytes();
        if !overlap.is_empty() && n > 1 {
            let overlap_start = abs_byte - overlap.len();
            let take = (n - 1).min(cb.len());
            boundary_buf.clear();
            boundary_buf.extend_from_slice(&overlap);
            boundary_buf.extend_from_slice(&cb[..take]);

            let mut off = next_allowed.saturating_sub(overlap_start);
            while off + n <= boundary_buf.len() {
                if let Some(rel) = find_bytes(&boundary_buf[off..], needle_bytes) {
                    let hit_abs = overlap_start + off + rel;
                    if hit_abs >= next_allowed {
                        on_match(hit_abs)?;
                        next_allowed = hit_abs + n;
                        off = next_allowed - overlap_start;
                    } else {
                        off += rel + 1;
                    }
                } else {
                    break;
                }
            }
        }

        let mut pos = next_allowed.saturating_sub(abs_byte);
        while pos + n <= cb.len() {
            if let Some(rel) = chunk[pos..].find(needle) {
                let hit_abs = abs_byte + pos + rel;
                on_match(hit_abs)?;
                next_allowed = hit_abs + n;
                pos = next_allowed - abs_byte;
            } else {
                break;
            }
        }

        if n > 1 {
            let keep = n - 1;
            if cb.len() >= keep {
                overlap.clear();
                overlap.extend_from_slice(&cb[cb.len() - keep..]);
            } else {
                overlap.extend_from_slice(cb);
                if overlap.len() > keep {
                    let drop_n = overlap.len() - keep;
                    overlap.drain(..drop_n);
                }
            }
        }
        abs_byte += cb.len();
    }
    ControlFlow::Continue(())
}

/// `Alt+J` / `Ctrl+G` — Add Next Match to Selection.
pub fn add_next_occurrence(buf: &TextBuffer, carets: &mut CaretSet) -> bool {
    let primary = carets.primary();
    if primary.is_empty() {
        if let Some((s, e)) = word_range_at(&buf.rope, primary.head, false) {
            carets.primary_mut().anchor = s;
            carets.primary_mut().head = e;
            return true;
        }
        return false;
    }

    let (ps, pe) = primary.range();
    let needle = buf.rope.slice(ps..pe).to_string();
    if needle.is_empty() {
        return false;
    }
    let existing: HashSet<(usize, usize)> = carets.as_slice().iter().map(Caret::range).collect();

    // Search forward from primary end, wrapping around to start, skipping already-selected matches
    let needle_chars = needle.chars().count();
    let start_byte = buf.rope.char_to_byte(pe);
    let total_bytes = buf.rope.len_bytes();
    let mut found: Option<(usize, usize)> = None;

    let _ = for_each_match_in_rope_range(&buf.rope, &needle, start_byte, total_bytes, |byte_idx| {
        let cs = buf.rope.byte_to_char(byte_idx);
        let ce = cs + needle_chars;
        if !existing.contains(&(cs, ce)) {
            found = Some((cs, ce));
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    });

    if found.is_none() {
        let _ = for_each_match_in_rope_range(&buf.rope, &needle, 0, start_byte, |byte_idx| {
            let cs = buf.rope.byte_to_char(byte_idx);
            let ce = cs + needle_chars;
            if !existing.contains(&(cs, ce)) {
                found = Some((cs, ce));
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(())
        });
    }

    if let Some((cs, ce)) = found {
        carets.add_caret(Caret::selection(cs, ce), true);
        true
    } else {
        false
    }
}

/// `Alt+Shift+J` — Unselect last added occurrence.
pub fn unselect_occurrence(carets: &mut CaretSet) -> bool {
    carets.remove_last_added()
}

/// `Ctrl+Alt+Shift+J` — Select All Matches in file.
pub fn select_all_occurrences(buf: &TextBuffer, carets: &mut CaretSet) -> bool {
    if carets.primary().is_empty() && !add_next_occurrence(buf, carets) {
        return false;
    }
    let (ps, pe) = carets.primary().range();
    let needle = buf.rope.slice(ps..pe).to_string();
    if needle.is_empty() {
        return false;
    }
    let needle_chars = needle.chars().count();
    let mut found = Vec::new();
    let _ = for_each_match_in_rope_range(&buf.rope, &needle, 0, buf.rope.len_bytes(), |abs_byte| {
        let cs = buf.rope.byte_to_char(abs_byte);
        found.push(Caret::selection(cs, cs + needle_chars));
        ControlFlow::Continue(())
    });
    if found.is_empty() {
        return false;
    }
    let primary_idx = found.iter().position(|c| c.start() == ps).unwrap_or(0);
    *carets = CaretSet::from_carets(found, primary_idx, false);
    true
}

/// Creates a rectangular column selection between two `(line, visual_col)` coordinates (`Alt+Drag` / Column Mode).
pub fn rectangular_select(
    buf: &TextBuffer,
    carets: &mut CaretSet,
    start_line_col: (usize, usize),
    end_line_col: (usize, usize),
) {
    let max_line = buf.rope.len_lines().saturating_sub(1);
    let top = start_line_col.0.min(end_line_col.0).min(max_line);
    let bottom = start_line_col.0.max(end_line_col.0).min(max_line);
    let left_vcol = start_line_col.1.min(end_line_col.1);
    let right_vcol = start_line_col.1.max(end_line_col.1);
    let tab_w = buf.indent_style.width();

    let mut list = Vec::with_capacity(bottom - top + 1);
    for line in top..=bottom {
        let line_cow = buf.line_cow_no_nl(line);
        let left_col = visual_col_to_char_col(&line_cow, left_vcol, tab_w);
        let right_col = visual_col_to_char_col(&line_cow, right_vcol, tab_w);
        let a = buf.line_col_to_char(line, left_col);
        let h = buf.line_col_to_char(line, right_col);
        list.push(Caret::selection(a, h));
    }
    let primary = if end_line_col.0 >= start_line_col.0 {
        list.len().saturating_sub(1)
    } else {
        0
    };
    *carets = CaretSet::from_carets(list, primary, true);
}
