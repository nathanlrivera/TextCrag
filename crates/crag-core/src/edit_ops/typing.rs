//! Character typing, Smart Keys auto-pairing, smart newline indentation, and deletion operations.

use crate::buffer::TextBuffer;
use crate::caret::CaretSet;
use crate::subword::{next_word_boundary, prev_word_boundary};
use crate::undo::{TextEdit, UndoGroupKind};
use crate::unicode_layout::{next_grapheme_char_idx, prev_grapheme_char_idx};

fn auto_close_pair(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' => Some('"'),
        '\'' => Some('\''),
        '`' => Some('`'),
        _ => None,
    }
}

fn is_closing_delim(c: char) -> bool {
    matches!(c, ')' | ']' | '}' | '"' | '\'' | '`')
}

/// Inserts text at all carets with Smart Keys (auto-pair, surround selection, overtype closing delim).
pub fn insert_text(
    buf: &mut TextBuffer,
    carets: &mut CaretSet,
    text: &str,
    smart_keys: bool,
) -> bool {
    if buf.read_only || text.is_empty() {
        return false;
    }
    let before = carets.clone();
    let single_char = {
        let mut it = text.chars();
        match (it.next(), it.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    };

    let mut edits = Vec::new();
    let mut new_carets = carets.as_slice().to_vec();

    // Apply edits from end to start so offsets stay exact, then compute adjusted caret offsets
    let mut deltas: Vec<(usize, isize, usize, usize)> = Vec::with_capacity(new_carets.len());
    // Store (orig_start, delta, new_anchor_rel, new_head_rel)

    for i in (0..new_carets.len()).rev() {
        let c = &new_carets[i];
        let (start, end) = c.range();
        let removed = buf.rope.slice(start..end).to_string();

        // 1. Surround selection on typing opening bracket or quote
        if smart_keys {
            if let Some(ch) = single_char {
                if !c.is_empty() {
                    if let Some(close) = auto_close_pair(ch) {
                        let inserted = format!("{ch}{removed}{close}");
                        let delta =
                            inserted.chars().count() as isize - removed.chars().count() as isize;
                        edits.push(TextEdit {
                            start,
                            removed,
                            inserted,
                        });
                        // Keep inner selection highlighted after surrounding with pair
                        deltas.push((start, delta, start + 1, end + 1));
                        continue;
                    }
                } else {
                    // 2. Overtype closing delimiter if next char already matches
                    if is_closing_delim(ch)
                        && start < buf.rope.len_chars()
                        && buf.rope.char(start) == ch
                    {
                        let skip_overtype = (ch == '"' || ch == '\'' || ch == '`')
                            && start > 0
                            && buf.rope.char(start - 1) == '\\';
                        if !skip_overtype {
                            // Just advance caret by 1 without inserting duplicate
                            deltas.push((start, 0, start + 1, start + 1));
                            continue;
                        }
                    }

                    // 3. Auto-pair opening delimiter when followed by whitespace/EOF/closing bracket
                    if let Some(close) = auto_close_pair(ch) {
                        let next_ok = if start >= buf.rope.len_chars() {
                            true
                        } else {
                            let nc = buf.rope.char(start);
                            nc.is_whitespace() || matches!(nc, ')' | ']' | '}' | ',' | ';' | ':')
                        };
                        let prev_quote_ok = if matches!(ch, '"' | '\'' | '`') {
                            start == 0 || !buf.rope.char(start - 1).is_alphanumeric()
                        } else {
                            true
                        };
                        if next_ok && prev_quote_ok {
                            let inserted = format!("{ch}{close}");
                            edits.push(TextEdit {
                                start,
                                removed: String::new(),
                                inserted,
                            });
                            deltas.push((start, 2, start + 1, start + 1));
                            continue;
                        }
                    }
                }
            }
        }

        let ins_len = text.chars().count();
        let rem_len = removed.chars().count();
        let delta = ins_len as isize - rem_len as isize;
        edits.push(TextEdit {
            start,
            removed,
            inserted: text.to_string(),
        });
        deltas.push((start, delta, start + ins_len, start + ins_len));
    }

    // `deltas` is in reverse caret order; reverse it to ascending caret order
    deltas.reverse();
    let mut cumulative_shift: isize = 0;
    for (idx, (_orig_start, delta, rel_anchor, rel_head)) in deltas.into_iter().enumerate() {
        let a = (rel_anchor as isize + cumulative_shift).max(0) as usize;
        let h = (rel_head as isize + cumulative_shift).max(0) as usize;
        new_carets[idx].anchor = a;
        new_carets[idx].head = h;
        new_carets[idx].preferred_col = None;
        new_carets[idx].expand_stack.clear();
        cumulative_shift += delta;
    }

    let after = CaretSet::from_carets(new_carets, carets.primary_index(), carets.column_mode);
    if edits.is_empty() {
        // Pure overtype movement
        *carets = after;
        return true;
    }
    let kind = if single_char.is_some() && !text.contains('\n') {
        UndoGroupKind::Typing
    } else {
        UndoGroupKind::Atomic
    };
    let ok = buf.apply_transaction(edits, before, after.clone(), kind);
    if ok {
        *carets = after;
    }
    ok
}

/// Inserts a newline with smart auto-indentation (and expands `{|}` into indented block!).
pub fn insert_newline_smart(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    if buf.read_only {
        return false;
    }
    let before = carets.clone();
    let indent_unit = buf.indent_style.unit_str();
    let mut edits = Vec::new();
    let mut new_carets = carets.as_slice().to_vec();
    let mut deltas: Vec<(isize, usize)> = Vec::with_capacity(new_carets.len());

    for i in (0..new_carets.len()).rev() {
        let (start, end) = new_carets[i].range();
        let removed = buf.rope.slice(start..end).to_string();
        let line_idx = buf.rope.char_to_line(start);
        let line_str = buf.line_text_no_nl(line_idx);
        let line_start = buf.rope.line_to_char(line_idx);
        let col = start - line_start;
        let before_caret = line_str.chars().take(col).collect::<String>();
        let base_indent: String = before_caret
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let trimmed_before = before_caret.trim_end();
        let (end_line, end_col) = buf.char_to_line_col(end);
        let end_line_str = if end_line == line_idx {
            line_str
        } else {
            buf.line_text_no_nl(end_line)
        };
        let after_caret = end_line_str.chars().skip(end_col).collect::<String>();
        let trimmed_after = after_caret.trim_start();

        let opens_block = trimmed_before.ends_with('{')
            || trimmed_before.ends_with('[')
            || trimmed_before.ends_with('(')
            || trimmed_before.ends_with(':');
        let closes_immediately = (trimmed_before.ends_with('{') && trimmed_after.starts_with('}'))
            || (trimmed_before.ends_with('[') && trimmed_after.starts_with(']'))
            || (trimmed_before.ends_with('(') && trimmed_after.starts_with(')'));

        let (inserted, caret_offset) = if closes_immediately {
            let inner = format!("\n{base_indent}{indent_unit}\n{base_indent}");
            let pos = 1 + base_indent.chars().count() + indent_unit.chars().count();
            (inner, pos)
        } else if opens_block {
            let inner = format!("\n{base_indent}{indent_unit}");
            let pos = inner.chars().count();
            (inner, pos)
        } else {
            let inner = format!("\n{base_indent}");
            let pos = inner.chars().count();
            (inner, pos)
        };

        let delta = inserted.chars().count() as isize - removed.chars().count() as isize;
        edits.push(TextEdit {
            start,
            removed,
            inserted,
        });
        deltas.push((delta, start + caret_offset));
    }

    deltas.reverse();
    let mut shift: isize = 0;
    for (idx, (delta, rel_pos)) in deltas.into_iter().enumerate() {
        let p = (rel_pos as isize + shift).max(0) as usize;
        new_carets[idx].collapse_to(p);
        new_carets[idx].preferred_col = None;
        shift += delta;
    }

    let after = CaretSet::from_carets(new_carets, carets.primary_index(), carets.column_mode);
    let ok = buf.apply_transaction(edits, before, after.clone(), UndoGroupKind::Atomic);
    if ok {
        *carets = after;
    }
    ok
}

/// Smart Backspace: deletes active selection, deletes empty auto-pair `(|)`, or unindents whitespace tab-stop.
pub fn backspace(buf: &mut TextBuffer, carets: &mut CaretSet, smart_keys: bool) -> bool {
    if buf.read_only {
        return false;
    }
    let before = carets.clone();
    let indent_w = buf.indent_style.width();
    let mut edits = Vec::new();
    let mut new_carets = carets.as_slice().to_vec();
    let mut deltas: Vec<(isize, usize)> = Vec::with_capacity(new_carets.len());

    let mut last_edit_start = usize::MAX;
    for i in (0..new_carets.len()).rev() {
        let c = &new_carets[i];
        let (mut start, mut end) = c.range();
        if start == end {
            if start == 0 {
                deltas.push((0, 0));
                continue;
            }
            // Check empty auto-pair `(|)` without overlapping a later caret's edit
            if smart_keys && start < buf.rope.len_chars() && end < last_edit_start {
                let prev = buf.rope.char(start - 1);
                let next = buf.rope.char(start);
                if auto_close_pair(prev) == Some(next) {
                    start -= 1;
                    end += 1;
                }
            }
            if start == end {
                // Smart unindent if only spaces precede caret on current line
                let line_idx = buf.rope.char_to_line(start);
                let line_start = buf.rope.line_to_char(line_idx);
                let col = start - line_start;
                let prev_end = if i > 0 { new_carets[i - 1].end() } else { 0 };
                let max_del = start.saturating_sub(prev_end);
                if smart_keys && col > 0 {
                    let prefix: String = buf.rope.slice(line_start..start).to_string();
                    if prefix.chars().all(|ch| ch == ' ') {
                        let rem = if col.is_multiple_of(indent_w) {
                            indent_w
                        } else {
                            col % indent_w
                        };
                        start -= rem.min(col).min(max_del);
                    } else {
                        start = prev_grapheme_char_idx(&buf.rope, start).max(prev_end);
                    }
                } else {
                    start = prev_grapheme_char_idx(&buf.rope, start).max(prev_end);
                }
            }
        }
        if start == end {
            deltas.push((0, start));
            continue;
        }
        last_edit_start = start;
        let removed = buf.rope.slice(start..end).to_string();
        let delta = -(removed.chars().count() as isize);
        edits.push(TextEdit {
            start,
            removed,
            inserted: String::new(),
        });
        deltas.push((delta, start));
    }

    if edits.is_empty() {
        return false;
    }
    deltas.reverse();
    let mut shift: isize = 0;
    for (idx, (delta, rel_pos)) in deltas.into_iter().enumerate() {
        let p = (rel_pos as isize + shift).max(0) as usize;
        new_carets[idx].collapse_to(p);
        new_carets[idx].preferred_col = None;
        shift += delta;
    }
    let after = CaretSet::from_carets(new_carets, carets.primary_index(), carets.column_mode);
    let ok = buf.apply_transaction(edits, before, after.clone(), UndoGroupKind::Backspace);
    if ok {
        *carets = after;
    }
    ok
}

pub fn delete_forward(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    if buf.read_only {
        return false;
    }
    let before = carets.clone();
    let mut edits = Vec::new();
    let mut new_carets = carets.as_slice().to_vec();
    let mut deltas: Vec<(isize, usize)> = Vec::with_capacity(new_carets.len());

    let mut last_edit_start = usize::MAX;
    for i in (0..new_carets.len()).rev() {
        let (start, mut end) = new_carets[i].range();
        if start == end {
            if end >= buf.rope.len_chars() {
                deltas.push((0, start));
                continue;
            }
            end = next_grapheme_char_idx(&buf.rope, end).min(last_edit_start);
        }
        if start == end {
            deltas.push((0, start));
            continue;
        }
        last_edit_start = start;
        let removed = buf.rope.slice(start..end).to_string();
        let delta = -(removed.chars().count() as isize);
        edits.push(TextEdit {
            start,
            removed,
            inserted: String::new(),
        });
        deltas.push((delta, start));
    }
    if edits.is_empty() {
        return false;
    }
    deltas.reverse();
    let mut shift: isize = 0;
    for (idx, (delta, rel_pos)) in deltas.into_iter().enumerate() {
        let p = (rel_pos as isize + shift).max(0) as usize;
        new_carets[idx].collapse_to(p);
        new_carets[idx].preferred_col = None;
        shift += delta;
    }
    let after = CaretSet::from_carets(new_carets, carets.primary_index(), carets.column_mode);
    let ok = buf.apply_transaction(edits, before, after.clone(), UndoGroupKind::Delete);
    if ok {
        *carets = after;
    }
    ok
}

pub fn delete_word_backward(buf: &mut TextBuffer, carets: &mut CaretSet, subword: bool) -> bool {
    if buf.read_only {
        return false;
    }
    let before = carets.clone();
    for c in carets.as_mut_slice() {
        if c.is_empty() {
            let target = prev_word_boundary(&buf.rope, c.head, subword);
            c.anchor = c.head;
            c.head = target;
        }
    }
    carets.normalize();
    buf.undo_stack.break_coalesce();
    let ok = backspace(buf, carets, false);
    if ok {
        buf.undo_stack.set_last_before_carets(before);
    } else {
        *carets = before;
    }
    ok
}

pub fn delete_word_forward(buf: &mut TextBuffer, carets: &mut CaretSet, subword: bool) -> bool {
    if buf.read_only {
        return false;
    }
    let before = carets.clone();
    for c in carets.as_mut_slice() {
        if c.is_empty() {
            let target = next_word_boundary(&buf.rope, c.head, subword);
            c.anchor = c.head;
            c.head = target;
        }
    }
    carets.normalize();
    buf.undo_stack.break_coalesce();
    let ok = delete_forward(buf, carets);
    if ok {
        buf.undo_stack.set_last_before_carets(before);
    } else {
        *carets = before;
    }
    ok
}

/// `Cmd+Backspace` (macOS) — Deletes from each caret back to the start of its current line.
pub fn delete_to_line_start(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    if buf.read_only {
        return false;
    }
    let before = carets.clone();
    let mut edits = Vec::new();
    let mut new_carets = carets.as_slice().to_vec();
    let mut deltas: Vec<(isize, usize)> = Vec::with_capacity(new_carets.len());

    for i in (0..new_carets.len()).rev() {
        let (mut start, end) = new_carets[i].range();
        if start == end {
            let line_idx = buf.rope.char_to_line(start);
            let line_start = buf.rope.line_to_char(line_idx);
            let prev_end = if i > 0 { new_carets[i - 1].end() } else { 0 };
            start = line_start.max(prev_end);
        }
        if start == end {
            deltas.push((0, start));
            continue;
        }
        let removed = buf.rope.slice(start..end).to_string();
        let delta = -(removed.chars().count() as isize);
        edits.push(TextEdit {
            start,
            removed,
            inserted: String::new(),
        });
        deltas.push((delta, start));
    }
    if edits.is_empty() {
        return false;
    }
    deltas.reverse();
    let mut shift: isize = 0;
    for (idx, (delta, rel_pos)) in deltas.into_iter().enumerate() {
        let p = (rel_pos as isize + shift).max(0) as usize;
        new_carets[idx].collapse_to(p);
        new_carets[idx].preferred_col = None;
        shift += delta;
    }
    buf.undo_stack.break_coalesce();
    let after = CaretSet::from_carets(new_carets, carets.primary_index(), carets.column_mode);
    let ok = buf.apply_transaction(edits, before, after.clone(), UndoGroupKind::Backspace);
    if ok {
        *carets = after;
    }
    ok
}
