//! Text, comment, indentation, sorting, deduplication, and line-order transforms.

use super::typing::insert_text;
use crate::buffer::{IndentStyle, TextBuffer};
use crate::caret::{Caret, CaretSet};
use crate::subword::word_range_at;
use crate::undo::{TextEdit, UndoGroupKind};
use crate::unicode_layout::tab_advance;
use std::collections::HashSet;

fn collect_spanned_lines(buf: &TextBuffer, carets: &CaretSet) -> Vec<usize> {
    let mut lines: Vec<usize> = Vec::new();
    for c in carets.as_slice() {
        let (s, _) = buf.char_to_line_col(c.start());
        let (mut e, ec) = buf.char_to_line_col(c.end());
        if !c.is_empty() && ec == 0 && e > s {
            e -= 1;
        }
        for l in s..=e {
            lines.push(l);
        }
    }
    lines.sort_unstable();
    lines.dedup();
    lines
}

/// Adjusts every caret in `carets` for a list of non-overlapping edits ordered from largest
/// `start` to smallest `start`.
fn adjust_carets_for_reverse_edits(carets: &mut CaretSet, edits: &[TextEdit]) {
    for e in edits {
        let ins = e.inserted.chars().count();
        let rm = e.removed.chars().count();
        for c in carets.as_mut_slice() {
            if ins >= rm {
                let d = ins - rm;
                let empty = c.is_empty();
                if c.head > e.start || (empty && c.head == e.start) {
                    c.head += d;
                }
                if c.anchor > e.start || (empty && c.anchor == e.start) {
                    c.anchor += d;
                }
            } else {
                let d = rm - ins;
                if c.head > e.start {
                    c.head = c.head.saturating_sub(d.min(c.head - e.start));
                }
                if c.anchor > e.start {
                    c.anchor = c.anchor.saturating_sub(d.min(c.anchor - e.start));
                }
            }
        }
    }
    carets.normalize();
}

/// `Ctrl+Shift+U` — Toggle UPPERCASE / lowercase on selection (or word at caret).
pub fn toggle_case(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    if buf.read_only {
        return false;
    }
    let before = carets.clone();
    let mut edits = Vec::new();
    let mut new_carets = carets.as_slice().to_vec();
    let mut deltas: Vec<(isize, usize, usize)> = Vec::with_capacity(new_carets.len());
    let mut last_edit_start = usize::MAX;

    for i in (0..new_carets.len()).rev() {
        let (start, end) = if new_carets[i].is_empty() {
            match word_range_at(&buf.rope, new_carets[i].head, false) {
                Some(r) => r,
                None => {
                    deltas.push((0, new_carets[i].anchor, new_carets[i].head));
                    continue;
                }
            }
        } else {
            new_carets[i].range()
        };
        if end > last_edit_start {
            deltas.push((0, new_carets[i].anchor, new_carets[i].head));
            continue;
        }
        let removed = buf.rope.slice(start..end).to_string();
        let has_lower = removed.chars().any(char::is_lowercase);
        let inserted = if has_lower {
            removed.to_uppercase()
        } else {
            removed.to_lowercase()
        };
        if inserted != removed {
            let ins_len = inserted.chars().count();
            let rem_len = removed.chars().count();
            let delta = ins_len as isize - rem_len as isize;
            last_edit_start = start;
            edits.push(TextEdit {
                start,
                removed,
                inserted,
            });
            deltas.push((delta, start, start + ins_len));
        } else {
            deltas.push((0, new_carets[i].anchor, new_carets[i].head));
        }
    }
    if edits.is_empty() {
        return false;
    }
    deltas.reverse();
    let mut shift: isize = 0;
    for (idx, (delta, rel_a, rel_h)) in deltas.into_iter().enumerate() {
        new_carets[idx].anchor = (rel_a as isize + shift).max(0) as usize;
        new_carets[idx].head = (rel_h as isize + shift).max(0) as usize;
        new_carets[idx].expand_stack.clear();
        shift += delta;
    }
    let after = CaretSet::from_carets(new_carets, carets.primary_index(), carets.column_mode);
    let ok = buf.apply_transaction(edits, before, after.clone(), UndoGroupKind::Atomic);
    if ok {
        *carets = after;
    }
    ok
}

/// `Ctrl+/` — Toggle line comment across spanned lines (and advance caret down 1 line on single-line toggle).
pub fn toggle_line_comment(buf: &mut TextBuffer, carets: &mut CaretSet, prefix: &str) -> bool {
    if buf.read_only || prefix.is_empty() {
        return false;
    }
    let before = carets.clone();
    let orig_single_line_col = if carets.len() == 1 && carets.primary().is_empty() {
        Some(buf.char_to_line_col(carets.primary().head))
    } else {
        None
    };
    let line_indices = collect_spanned_lines(buf, carets);

    let block_wrap = match prefix {
        "<!--" => Some(("<!--", "-->")),
        "/*" => Some(("/*", "*/")),
        _ => None,
    };
    let has_any_commented = line_indices.iter().any(|&l| {
        let t = buf.line_cow_no_nl(l);
        t.trim_start().starts_with(prefix)
    });
    let all_commented = has_any_commented
        && line_indices.iter().all(|&l| {
            let t = buf.line_cow_no_nl(l);
            let tr = t.trim_start();
            tr.is_empty() || tr.starts_with(prefix)
        });

    let mut edits = Vec::new();
    for &l in line_indices.iter().rev() {
        let text = buf.line_text_no_nl(l);
        let leading_ws = text.chars().take_while(|c| *c == ' ' || *c == '\t').count();
        let line_start = buf.rope.line_to_char(l);
        let rest: String = text.chars().skip(leading_ws).collect();

        if let Some((open, close)) = block_wrap {
            if all_commented {
                if rest.starts_with(open) {
                    let open_sp = format!("{open} ");
                    let close_sp = format!(" {close}");
                    let open_removed = if rest.starts_with(&open_sp) {
                        open_sp.as_str()
                    } else {
                        open
                    };
                    let after_open = &rest[open_removed.len()..];
                    let trimmed_end = after_open.trim_end_matches([' ', '\t']);
                    let close_removed = if trimmed_end.ends_with(&close_sp) {
                        Some(close_sp.as_str())
                    } else if trimmed_end.ends_with(close) {
                        Some(close)
                    } else {
                        None
                    };
                    // Emit suffix removal first, then prefix removal, keeping descending start order.
                    if let Some(close_rm) = close_removed {
                        let open_chars = open_removed.chars().count();
                        let inner_chars = trimmed_end[..trimmed_end.len() - close_rm.len()]
                            .chars()
                            .count();
                        edits.push(TextEdit {
                            start: line_start + leading_ws + open_chars + inner_chars,
                            removed: close_rm.to_string(),
                            inserted: String::new(),
                        });
                    }
                    edits.push(TextEdit {
                        start: line_start + leading_ws,
                        removed: open_removed.to_string(),
                        inserted: String::new(),
                    });
                }
            } else if !text.trim().is_empty() || line_indices.len() == 1 {
                if rest.trim().is_empty() {
                    edits.push(TextEdit {
                        start: line_start + leading_ws,
                        removed: rest,
                        inserted: format!("{open} {close}"),
                    });
                } else {
                    let trimmed_end = rest.trim_end_matches([' ', '\t']);
                    let trimmed_end_chars = trimmed_end.chars().count();
                    edits.push(TextEdit {
                        start: line_start + leading_ws + trimmed_end_chars,
                        removed: String::new(),
                        inserted: format!(" {close}"),
                    });
                    edits.push(TextEdit {
                        start: line_start + leading_ws,
                        removed: String::new(),
                        inserted: format!("{open} "),
                    });
                }
            }
        } else if all_commented {
            if rest.starts_with(prefix) {
                let prefix_chars = prefix.chars().count();
                let extra_space = usize::from(rest.chars().nth(prefix_chars) == Some(' '));
                let rm_len = prefix_chars + extra_space;
                let removed: String = rest.chars().take(rm_len).collect();
                edits.push(TextEdit {
                    start: line_start + leading_ws,
                    removed,
                    inserted: String::new(),
                });
            }
        } else {
            edits.push(TextEdit {
                start: line_start + leading_ws,
                removed: String::new(),
                inserted: format!("{prefix} "),
            });
        }
    }

    if edits.is_empty() {
        return false;
    }

    let mut adjusted_after = carets.clone();
    if orig_single_line_col.is_none() {
        adjust_carets_for_reverse_edits(&mut adjusted_after, &edits);
    }

    let ok = buf.apply_transaction(edits, before, adjusted_after.clone(), UndoGroupKind::Atomic);
    if !ok {
        return false;
    }

    // When toggling a single line with empty selection, move caret down 1 line
    if let Some((line, col)) = orig_single_line_col {
        let next_line = (line + 1).min(buf.rope.len_lines().saturating_sub(1));
        let pos = buf.line_col_to_char(next_line, col);
        *carets = CaretSet::single(pos);
        buf.undo_stack.set_last_after_carets(carets.clone());
    } else {
        adjusted_after.clamp(buf.rope.len_chars());
        *carets = adjusted_after;
        buf.undo_stack.set_last_after_carets(carets.clone());
    }
    true
}

/// Indents (`Tab`) or unindents (`Shift+Tab`) selected lines across all carets.
pub fn indent_or_unindent(buf: &mut TextBuffer, carets: &mut CaretSet, unindent: bool) -> bool {
    if buf.read_only {
        return false;
    }
    if !unindent && carets.as_slice().iter().all(Caret::is_empty) {
        let unit = buf.indent_style.unit_str();
        return insert_text(buf, carets, &unit, false);
    }

    let before = carets.clone();
    let unit = buf.indent_style.unit_str();
    let width = buf.indent_style.width();
    let lines = collect_spanned_lines(buf, carets);

    let mut edits = Vec::new();
    for &l in lines.iter().rev() {
        let line_start = buf.rope.line_to_char(l);
        if unindent {
            let txt = buf.line_text_no_nl(l);
            if txt.starts_with('\t') {
                edits.push(TextEdit {
                    start: line_start,
                    removed: "\t".to_string(),
                    inserted: String::new(),
                });
            } else {
                let spaces = txt.chars().take(width).take_while(|c| *c == ' ').count();
                if spaces > 0 {
                    edits.push(TextEdit {
                        start: line_start,
                        removed: " ".repeat(spaces),
                        inserted: String::new(),
                    });
                }
            }
        } else {
            edits.push(TextEdit {
                start: line_start,
                removed: String::new(),
                inserted: unit.clone(),
            });
        }
    }
    if edits.is_empty() {
        return false;
    }
    let mut after = carets.clone();
    adjust_carets_for_reverse_edits(&mut after, &edits);
    let ok = buf.apply_transaction(edits, before, after.clone(), UndoGroupKind::Atomic);
    if ok {
        after.clamp(buf.rope.len_chars());
        *carets = after;
    }
    ok
}

/// Line transformation helper backing Sort, Unique, Reverse, and Indent Conversion.
fn transform_lines<F>(buf: &mut TextBuffer, carets: &mut CaretSet, f: F) -> bool
where
    F: FnOnce(&mut Vec<String>),
{
    if buf.read_only {
        return false;
    }
    let primary = carets.primary();
    let (s_line, e_line) = if primary.is_empty() {
        let total_lines = buf.rope.len_lines();
        let had_trailing_nl =
            buf.rope.len_chars() > 0 && buf.rope.char(buf.rope.len_chars() - 1) == '\n';
        let last = if had_trailing_nl && total_lines >= 2 {
            total_lines - 2
        } else {
            total_lines.saturating_sub(1)
        };
        (0, last)
    } else {
        let (s, _) = buf.char_to_line_col(primary.start());
        let (mut e, ec) = buf.char_to_line_col(primary.end());
        if ec == 0 && e > s {
            e -= 1;
        }
        (s, e)
    };

    let mut lines: Vec<String> = (s_line..=e_line).map(|l| buf.line_text_no_nl(l)).collect();
    let original_joined = lines.join("\n");
    f(&mut lines);
    let updated_joined = lines.join("\n");
    if original_joined == updated_joined {
        return false;
    }

    let start_char = buf.rope.line_to_char(s_line);
    let orig_len = original_joined.chars().count();
    let new_len = updated_joined.chars().count();
    let new_rope_len = buf
        .rope
        .len_chars()
        .saturating_sub(orig_len)
        .saturating_add(new_len);
    let before = carets.clone();
    let after = if primary.is_empty() {
        let mut a = carets.clone();
        a.clamp(new_rope_len);
        a
    } else {
        let was_reversed = primary.head < primary.anchor;
        let new_end = if primary.end() > start_char + orig_len {
            (start_char + new_len + 1).min(new_rope_len)
        } else {
            (start_char + new_len).min(new_rope_len)
        };
        let new_start = if primary.start() == start_char {
            start_char
        } else {
            primary.start().min(new_end)
        };
        let sel = if was_reversed {
            Caret::selection(new_end, new_start)
        } else {
            Caret::selection(new_start, new_end)
        };
        CaretSet::from_carets(vec![sel], 0, false)
    };
    let edit = TextEdit {
        start: start_char,
        removed: original_joined,
        inserted: updated_joined,
    };
    let ok = buf.apply_transaction(vec![edit], before, after.clone(), UndoGroupKind::Atomic);
    if ok {
        *carets = after;
    }
    ok
}

pub fn sort_lines_asc(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    transform_lines(buf, carets, |lines| {
        lines.sort_by_key(|l| l.to_lowercase());
    })
}

pub fn sort_lines_desc(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    transform_lines(buf, carets, |lines| {
        lines.sort_by_key(|a| std::cmp::Reverse(a.to_lowercase()));
    })
}

pub fn delete_duplicate_lines(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    transform_lines(buf, carets, |lines| {
        let mut seen = HashSet::new();
        lines.retain(|l| seen.insert(l.clone()));
    })
}

pub fn reverse_lines(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    transform_lines(buf, carets, |lines| {
        lines.reverse();
    })
}

pub fn convert_indents_to_spaces(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    if buf.read_only {
        return false;
    }
    let w = buf.indent_style.width();
    let ok = transform_lines(buf, carets, |lines| {
        for line in lines.iter_mut() {
            let leading: String = line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            let rest = &line[leading.len()..];
            let mut col = 0usize;
            for ch in leading.chars() {
                if ch == '\t' {
                    col += tab_advance(col, w);
                } else {
                    col += 1;
                }
            }
            *line = format!("{}{rest}", " ".repeat(col));
        }
    });
    buf.indent_style = IndentStyle::Spaces(w as u8);
    ok
}

pub fn convert_indents_to_tabs(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    if buf.read_only {
        return false;
    }
    let w = buf.indent_style.width();
    let ok = transform_lines(buf, carets, |lines| {
        for line in lines.iter_mut() {
            let leading: String = line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            let rest = &line[leading.len()..];
            let mut col = 0usize;
            for ch in leading.chars() {
                if ch == '\t' {
                    col += tab_advance(col, w);
                } else {
                    col += 1;
                }
            }
            let tabs = "\t".repeat(col / w);
            let rem = " ".repeat(col % w);
            *line = format!("{tabs}{rem}{rest}");
        }
    });
    buf.indent_style = IndentStyle::Tabs(w as u8);
    ok
}
