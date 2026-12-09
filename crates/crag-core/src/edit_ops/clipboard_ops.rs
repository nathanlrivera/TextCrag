//! Copy, cut, paste, smart paste (string escaping and multi-line reindentation), and JSON string escaping.

use super::lines::delete_line;
use super::typing::{delete_forward, insert_text};
use crate::buffer::{normalize_to_lf, TextBuffer};
use crate::caret::{Caret, CaretSet};
use crate::clipboard::ClipboardPayload;
use crate::undo::{TextEdit, UndoGroupKind};
use std::fmt::Write as _;

/// Copies selection, or full line (with `is_whole_line = true`) when selection is empty.
pub fn copy_payload(buf: &TextBuffer, carets: &CaretSet) -> ClipboardPayload {
    if carets.len() == 1 {
        let c = carets.primary();
        if c.is_empty() {
            let (line, _) = buf.char_to_line_col(c.head);
            let text = format!("{}\n", buf.line_text_no_nl(line));
            return ClipboardPayload::whole_line(text);
        }
        let (s, e) = c.range();
        return ClipboardPayload::plain(buf.rope.slice(s..e).to_string());
    }

    let mut parts = Vec::with_capacity(carets.len());
    let mut all_empty = true;
    for c in carets.as_slice() {
        if !c.is_empty() {
            all_empty = false;
            let (s, e) = c.range();
            parts.push(buf.rope.slice(s..e).to_string());
        } else {
            let (line, _) = buf.char_to_line_col(c.head);
            parts.push(buf.line_text_no_nl(line));
        }
    }
    let joined = parts.join("\n");
    ClipboardPayload {
        text: joined,
        per_caret_lines: parts,
        is_whole_line: all_empty,
    }
}

/// Cuts selection, or full line (with `is_whole_line = true`) when selection is empty.
pub fn cut_payload(buf: &mut TextBuffer, carets: &mut CaretSet) -> Option<ClipboardPayload> {
    if buf.read_only {
        return None;
    }
    let payload = copy_payload(buf, carets);
    if carets.as_slice().iter().all(Caret::is_empty) {
        delete_line(buf, carets);
    } else if carets.as_slice().iter().all(|c| !c.is_empty()) {
        delete_forward(buf, carets);
    } else {
        let before = carets.clone();
        let total_lines = buf.len_lines().max(1);
        let mut raw_ranges: Vec<(usize, usize)> = Vec::with_capacity(carets.len());
        for c in carets.as_slice() {
            if !c.is_empty() {
                raw_ranges.push(c.range());
            } else {
                let (line, _) = buf.char_to_line_col(c.head);
                let start_char = buf.rope.line_to_char(line);
                let end_char = if line + 1 < total_lines {
                    buf.rope.line_to_char(line + 1)
                } else {
                    buf.rope.len_chars()
                };
                let deleted_ends_with_nl =
                    end_char > start_char && buf.rope.char(end_char - 1) == '\n';
                let (rm_start, rm_end) = if end_char == buf.rope.len_chars()
                    && start_char > 0
                    && !deleted_ends_with_nl
                {
                    (start_char - 1, end_char)
                } else {
                    (start_char, end_char)
                };
                if rm_start < rm_end {
                    raw_ranges.push((rm_start, rm_end));
                }
            }
        }
        raw_ranges.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(raw_ranges.len());
        for (s, e) in raw_ranges {
            if let Some(last) = merged.last_mut() {
                if s <= last.1 {
                    last.1 = last.1.max(e);
                    continue;
                }
            }
            merged.push((s, e));
        }
        let mut edits = Vec::with_capacity(merged.len());
        for &(s, e) in merged.iter().rev() {
            edits.push(TextEdit {
                start: s,
                removed: buf.rope.slice(s..e).to_string(),
                inserted: String::new(),
            });
        }
        if !edits.is_empty()
            && buf.apply_transaction(edits, before.clone(), before, UndoGroupKind::Atomic)
        {
            let mut shift = 0usize;
            let mut new_carets = Vec::with_capacity(merged.len());
            let max_ch = buf.len_chars();
            for (s, e) in merged {
                let pos = s.saturating_sub(shift).min(max_ch);
                new_carets.push(Caret::point(pos));
                shift += e - s;
            }
            *carets = CaretSet::from_carets(new_carets, 0, false);
            buf.undo_stack.set_last_after_carets(carets.clone());
        }
    }
    Some(payload)
}

/// Pastes clipboard payload: handles whole-line paste (inserts above current line)
/// and 1:1 per-caret multi-line distribution.
pub(crate) fn paste_payload(
    buf: &mut TextBuffer,
    carets: &mut CaretSet,
    payload: &ClipboardPayload,
    simple_raw: bool,
) -> bool {
    if buf.read_only || payload.text.is_empty() {
        return false;
    }
    let normalized = normalize_to_lf(&payload.text);

    // 1. Whole-line paste when single caret has empty selection
    if !simple_raw && payload.is_whole_line && carets.len() == 1 && carets.primary().is_empty() {
        let before = carets.clone();
        let (line, col) = buf.char_to_line_col(carets.primary().head);
        let line_start = buf.rope.line_to_char(line);
        let to_insert = if normalized.ends_with('\n') {
            normalized.into_owned()
        } else {
            format!("{normalized}\n")
        };
        let insert_len = to_insert.chars().count();
        let edit = TextEdit {
            start: line_start,
            removed: String::new(),
            inserted: to_insert,
        };
        let mut after = carets.clone();
        let new_pos = line_start + insert_len + col;
        after.primary_mut().collapse_to(new_pos);
        let ok = buf.apply_transaction(vec![edit], before, after.clone(), UndoGroupKind::Atomic);
        if ok {
            after.clamp(buf.rope.len_chars());
            *carets = after;
        }
        return ok;
    }

    // 2. Multi-caret 1:1 distribution
    if carets.len() > 1 {
        let lines: Vec<String> = if payload.per_caret_lines.len() == carets.len() {
            payload
                .per_caret_lines
                .iter()
                .map(|s| normalize_to_lf(s).into_owned())
                .collect()
        } else {
            let split: Vec<String> = normalized.split('\n').map(str::to_string).collect();
            if split.len() == carets.len() {
                split
            } else {
                vec![normalized.into_owned(); carets.len()]
            }
        };

        let before = carets.clone();
        let mut edits = Vec::new();
        let mut new_carets = carets.as_slice().to_vec();
        let mut deltas: Vec<(isize, usize)> = Vec::with_capacity(new_carets.len());

        for i in (0..new_carets.len()).rev() {
            let (s, e) = new_carets[i].range();
            let removed = buf.rope.slice(s..e).to_string();
            let ins = lines[i].clone();
            let ins_len = ins.chars().count();
            let delta = ins_len as isize - removed.chars().count() as isize;
            edits.push(TextEdit {
                start: s,
                removed,
                inserted: ins,
            });
            deltas.push((delta, s + ins_len));
        }

        deltas.reverse();
        let mut shift: isize = 0;
        for (idx, (delta, rel)) in deltas.into_iter().enumerate() {
            let p = (rel as isize + shift).max(0) as usize;
            new_carets[idx].collapse_to(p);
            shift += delta;
        }
        let after = CaretSet::from_carets(new_carets, carets.primary_index(), carets.column_mode);
        let ok = buf.apply_transaction(edits, before, after.clone(), UndoGroupKind::Atomic);
        if ok {
            *carets = after;
        }
        return ok;
    }

    insert_text(buf, carets, &normalized, false)
}

pub(super) fn json_escape_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Smart Paste (`Ctrl+V`): escapes string literals when pasting inside `"..."` and auto-reindents
/// multi-line pasted blocks to match target indentation. Bypassed when `simple_raw == true` (`Ctrl+Alt+Shift+V`).
pub fn paste_payload_smart(
    buf: &mut TextBuffer,
    carets: &mut CaretSet,
    payload: &ClipboardPayload,
    simple_raw: bool,
    inside_double_quoted_string: bool,
) -> bool {
    if simple_raw || buf.read_only || payload.text.is_empty() {
        return paste_payload(buf, carets, payload, simple_raw);
    }

    if inside_double_quoted_string {
        let normalized = normalize_to_lf(&payload.text);
        let escaped = json_escape_string(&normalized);
        let escaped_payload = ClipboardPayload::plain(escaped);
        return paste_payload(buf, carets, &escaped_payload, true);
    }

    // Auto-reindent multi-line paste when pasting with a single caret outside strings
    if !payload.is_whole_line && carets.len() == 1 && payload.text.contains(['\n', '\r']) {
        let normalized = normalize_to_lf(&payload.text);
        let lines: Vec<&str> = normalized.split('\n').collect();
        if lines.len() > 1 {
            let (line_idx, col) = buf.char_to_line_col(carets.primary().start());
            let target_line = buf.line_text_no_nl(line_idx);
            let before_caret: String = target_line.chars().take(col).collect();
            let at_indent_prefix = before_caret.chars().all(|c| c == ' ' || c == '\t');

            if at_indent_prefix && before_caret.is_empty() {
                // Pasting at column 1 of a line: preserve the pasted block's relative/original indentation.
                let adjusted = ClipboardPayload::plain(normalized.into_owned());
                return paste_payload(buf, carets, &adjusted, true);
            }

            let target_indent: String = target_line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();

            if at_indent_prefix {
                // Pasting at an indented prefix (e.g. `    |`): compute common indent across ALL non-empty lines
                // including line 0 so Python/indented blocks preserve exact relative indentation.
                let min_indent = lines
                    .iter()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').count())
                    .min()
                    .unwrap_or(0);

                let mut out =
                    String::with_capacity(normalized.len() + lines.len() * target_indent.len());
                let first_trimmed: String = lines[0].chars().skip(min_indent).collect();
                out.push_str(&first_trimmed);
                for l in lines.iter().skip(1) {
                    out.push('\n');
                    if !l.trim().is_empty() {
                        out.push_str(&target_indent);
                        let trimmed_prefix: String = l.chars().skip(min_indent).collect();
                        out.push_str(&trimmed_prefix);
                    }
                }
                let adjusted = ClipboardPayload::plain(out);
                return paste_payload(buf, carets, &adjusted, true);
            }

            // Mid-line paste (after non-whitespace code on the target line): align subsequent lines to target_indent.
            let min_indent = lines
                .iter()
                .skip(1)
                .filter(|l| !l.trim().is_empty())
                .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').count())
                .min()
                .unwrap_or(0);

            let mut out =
                String::with_capacity(normalized.len() + lines.len() * target_indent.len());
            out.push_str(lines[0]);
            for l in lines.iter().skip(1) {
                out.push('\n');
                if !l.trim().is_empty() {
                    out.push_str(&target_indent);
                    let trimmed_prefix: String = l.chars().skip(min_indent).collect();
                    out.push_str(&trimmed_prefix);
                }
            }
            let adjusted = ClipboardPayload::plain(out);
            return paste_payload(buf, carets, &adjusted, true);
        }
    }

    paste_payload(buf, carets, payload, false)
}

/// Finds the enclosing quoted string literal on the caret's line: `(open_quote_char_idx, close_quote_char_idx, quote_char)`.
pub fn enclosing_string_on_line(
    buf: &TextBuffer,
    caret_pos: usize,
) -> Option<(usize, usize, char)> {
    let (line_idx, col) = buf.char_to_line_col(caret_pos);
    let line = buf.line_text_no_nl(line_idx);
    let chars: Vec<char> = line.chars().collect();
    let line_start = buf.rope.line_to_char(line_idx);

    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if matches!(ch, '"' | '\'' | '`') {
            let start = i;
            let quote = ch;
            i += 1;
            let mut escaped = false;
            while i < chars.len() {
                if escaped {
                    escaped = false;
                } else if chars[i] == '\\' && quote != '`' {
                    escaped = true;
                } else if chars[i] == quote {
                    if col >= start && col <= i {
                        return Some((line_start + start, line_start + i, quote));
                    }
                    break;
                }
                i += 1;
            }
        }
        i += 1;
    }
    None
}
