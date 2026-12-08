//! Caret movement, Smart Home, matching-brace lookup, and enclosing code-block bounds.

use super::MoveDir;
use crate::buffer::TextBuffer;
use crate::caret::CaretSet;
use crate::subword::{next_word_boundary, prev_word_boundary};
use crate::unicode_layout::{
    char_col_to_visual_col, next_grapheme_char_idx, prev_grapheme_char_idx, visual_col_to_char_col,
};

/// Moves all carets in `dir`, optionally extending selections and honoring subword boundaries.
pub fn move_carets(
    buf: &TextBuffer,
    carets: &mut CaretSet,
    dir: MoveDir,
    extend: bool,
    subword: bool,
) {
    let max_char = buf.rope.len_chars();
    let total_lines = buf.rope.len_lines();
    let tab_w = buf.indent_style.width();
    for c in carets.as_mut_slice() {
        if !extend && !c.is_empty() && matches!(dir, MoveDir::Left | MoveDir::Right) {
            let pos = if dir == MoveDir::Left {
                c.start()
            } else {
                c.end()
            };
            c.collapse_to(pos);
            c.preferred_col = None;
            continue;
        }
        let (line, col) = buf.char_to_line_col(c.head);
        let cur_vcol = || {
            let line_cow = buf.line_cow_no_nl(line);
            char_col_to_visual_col(&line_cow, col, tab_w)
        };
        let target_at_vcol = |target_line: usize, vcol: usize| {
            let target_cow = buf.line_cow_no_nl(target_line);
            let target_col = visual_col_to_char_col(&target_cow, vcol, tab_w);
            buf.line_col_to_char(target_line, target_col)
        };
        let target = match dir {
            MoveDir::Left => {
                c.preferred_col = None;
                prev_grapheme_char_idx(&buf.rope, c.head)
            }
            MoveDir::Right => {
                c.preferred_col = None;
                next_grapheme_char_idx(&buf.rope, c.head)
            }
            MoveDir::WordLeft => {
                c.preferred_col = None;
                prev_word_boundary(&buf.rope, c.head, subword)
            }
            MoveDir::WordRight => {
                c.preferred_col = None;
                next_word_boundary(&buf.rope, c.head, subword)
            }
            MoveDir::Up => {
                let pcol = *c.preferred_col.get_or_insert_with(cur_vcol);
                if line == 0 {
                    0
                } else {
                    target_at_vcol(line - 1, pcol)
                }
            }
            MoveDir::Down => {
                let pcol = *c.preferred_col.get_or_insert_with(cur_vcol);
                if line + 1 >= total_lines {
                    max_char
                } else {
                    target_at_vcol(line + 1, pcol)
                }
            }
            MoveDir::PageUp(n) => {
                let pcol = *c.preferred_col.get_or_insert_with(cur_vcol);
                let target_line = line.saturating_sub(n.max(1));
                target_at_vcol(target_line, pcol)
            }
            MoveDir::PageDown(n) => {
                let pcol = *c.preferred_col.get_or_insert_with(cur_vcol);
                let target_line = (line + n.max(1)).min(total_lines.saturating_sub(1));
                target_at_vcol(target_line, pcol)
            }
            MoveDir::LineStart => {
                // Smart Home: toggles between first non-whitespace char and col 0
                c.preferred_col = None;
                let line_str = buf.line_text_no_nl(line);
                let first_non_ws = line_str
                    .chars()
                    .take_while(|ch| *ch == ' ' || *ch == '\t')
                    .count();
                let line_start = buf.rope.line_to_char(line);
                if col == first_non_ws {
                    line_start
                } else {
                    line_start + first_non_ws
                }
            }
            MoveDir::LineEnd => {
                c.preferred_col = None;
                buf.rope.line_to_char(line) + buf.line_len_chars_no_nl(line)
            }
            MoveDir::DocStart => {
                c.preferred_col = None;
                0
            }
            MoveDir::DocEnd => {
                c.preferred_col = None;
                max_char
            }
        };
        c.set_head(target, extend);
    }
    carets.normalize();
}

/// Finds the char index of the matching bracket `()`, `[]`, `{}` at or adjacent to `char_idx`.
pub fn matching_brace_pos(buf: &TextBuffer, char_idx: usize) -> Option<usize> {
    matching_brace_pos_filtered(buf, char_idx, |_| true)
}

/// Finds the char index of the matching bracket `()`, `[]`, `{}` at or adjacent to `char_idx`,
/// considering only character positions for which `is_code_char` returns `true` (e.g. skipping
/// string literals and comments).
pub fn matching_brace_pos_filtered<F>(
    buf: &TextBuffer,
    char_idx: usize,
    mut is_code_char: F,
) -> Option<usize>
where
    F: FnMut(usize) -> bool,
{
    let len = buf.rope.len_chars();
    if len == 0 {
        return None;
    }
    let is_brace = |idx: usize| matches!(buf.rope.char(idx), '(' | ')' | '[' | ']' | '{' | '}');
    let probe = if char_idx < len && is_brace(char_idx) && is_code_char(char_idx) {
        char_idx
    } else if char_idx > 0
        && char_idx <= len
        && is_brace(char_idx - 1)
        && is_code_char(char_idx - 1)
    {
        char_idx - 1
    } else {
        return None;
    };

    let ch = buf.rope.char(probe);
    let (target, forward) = match ch {
        '(' => (')', true),
        '[' => (']', true),
        '{' => ('}', true),
        ')' => ('(', false),
        ']' => ('[', false),
        '}' => ('{', false),
        _ => return None,
    };

    const MAX_BRACE_SCAN_CHARS: usize = 65_536;
    let mut depth = 0i32;
    if forward {
        for (offset, c) in buf
            .rope
            .chars_at(probe)
            .take(MAX_BRACE_SCAN_CHARS)
            .enumerate()
        {
            let i = probe + offset;
            if (c == ch || c == target) && is_code_char(i) {
                if c == ch {
                    depth += 1;
                } else {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
            }
        }
    } else {
        let mut chars = buf.rope.chars_at(probe + 1);
        let mut i = probe;
        let mut scanned = 0usize;
        while let Some(c) = chars.prev() {
            if (c == ch || c == target) && is_code_char(i) {
                if c == ch {
                    depth += 1;
                } else {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
            }
            if i == 0 {
                break;
            }
            i -= 1;
            scanned += 1;
            if scanned >= MAX_BRACE_SCAN_CHARS {
                break;
            }
        }
    }
    None
}

/// `Ctrl+[` / `Ctrl+]` — Returns `(open_brace_idx, close_brace_idx)` of the innermost enclosing `{...}` block.
pub fn enclosing_block_bounds(buf: &TextBuffer, char_idx: usize) -> Option<(usize, usize)> {
    enclosing_block_bounds_filtered(buf, char_idx, |_| true)
}

/// Returns `(open_brace_idx, close_brace_idx)` of the innermost enclosing `{...}` code block,
/// considering only braces for which `is_code_char` returns `true`.
pub fn enclosing_block_bounds_filtered<F>(
    buf: &TextBuffer,
    char_idx: usize,
    mut is_code_char: F,
) -> Option<(usize, usize)>
where
    F: FnMut(usize) -> bool,
{
    let len = buf.rope.len_chars();
    let mut depth = 0i32;
    let mut open_pos = None;
    for i in (0..char_idx.min(len)).rev() {
        match buf.rope.char(i) {
            '}' if is_code_char(i) => depth += 1,
            '{' if is_code_char(i) => {
                if depth == 0 {
                    open_pos = Some(i);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    let open = open_pos?;
    let close = matching_brace_pos_filtered(buf, open, &mut is_code_char)?;
    Some((open, close))
}
