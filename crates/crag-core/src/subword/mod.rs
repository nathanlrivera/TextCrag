//! Subword (`camelCase` / `snake_case`) and word-boundary caret navigation.

use ropey::Rope;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Whitespace,
    Identifier,
    Punctuation,
}

fn char_class(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Whitespace
    } else if c.is_alphanumeric() || c == '_' {
        CharClass::Identifier
    } else {
        CharClass::Punctuation
    }
}

/// Returns the next word or subword boundary after `char_idx`.
pub(crate) fn next_word_boundary(rope: &Rope, char_idx: usize, subword: bool) -> usize {
    let len = rope.len_chars();
    if char_idx >= len {
        return len;
    }

    let mut idx = char_idx;
    let first = rope.char(idx);
    if first == '\n' {
        return (idx + 1).min(len);
    }

    let cls = char_class(first);
    if cls == CharClass::Whitespace {
        while idx < len {
            let c = rope.char(idx);
            if c == '\n' || char_class(c) != CharClass::Whitespace {
                break;
            }
            idx += 1;
        }
        return idx;
    }

    if cls == CharClass::Punctuation {
        while idx < len {
            let c = rope.char(idx);
            if c == '\n' || char_class(c) != CharClass::Punctuation {
                break;
            }
            idx += 1;
        }
        return idx;
    }

    // Identifier
    if !subword {
        while idx < len && char_class(rope.char(idx)) == CharClass::Identifier {
            idx += 1;
        }
        return idx;
    }

    // Subword mode inside identifier:
    // Handles snake_case, camelCase, PascalCase, ACRONYMWord, digit runs.
    if first == '_' {
        while idx < len && rope.char(idx) == '_' {
            idx += 1;
        }
        return idx;
    }

    idx += 1;
    let mut prev = first;
    while idx < len {
        let cur = rope.char(idx);
        if char_class(cur) != CharClass::Identifier || cur == '_' {
            break;
        }
        // Lowercase -> Uppercase transition: camel|Case
        if prev.is_lowercase() && cur.is_uppercase() {
            break;
        }
        // Digit <-> Letter transition: item|2 or 2|Items
        if prev.is_ascii_digit() != cur.is_ascii_digit() {
            break;
        }
        // ACRONYMWord transition: HTTP|Server (prev upper, cur upper, next lower)
        if prev.is_uppercase() && cur.is_uppercase() && idx + 1 < len {
            let next = rope.char(idx + 1);
            if next.is_lowercase() {
                break;
            }
        }
        prev = cur;
        idx += 1;
    }
    idx
}

/// Returns the previous word or subword boundary before `char_idx`.
pub(crate) fn prev_word_boundary(rope: &Rope, char_idx: usize, subword: bool) -> usize {
    let len = rope.len_chars();
    if char_idx == 0 || len == 0 {
        return 0;
    }

    let mut idx = char_idx.min(len) - 1;
    let first = rope.char(idx);
    if first == '\n' {
        return idx;
    }

    let cls = char_class(first);
    if cls == CharClass::Whitespace {
        while idx > 0 {
            let prev = rope.char(idx - 1);
            if prev == '\n' || char_class(prev) != CharClass::Whitespace {
                break;
            }
            idx -= 1;
        }
        return idx;
    }

    if cls == CharClass::Punctuation {
        while idx > 0 {
            let prev = rope.char(idx - 1);
            if prev == '\n' || char_class(prev) != CharClass::Punctuation {
                break;
            }
            idx -= 1;
        }
        return idx;
    }

    if !subword {
        while idx > 0 && char_class(rope.char(idx - 1)) == CharClass::Identifier {
            idx -= 1;
        }
        return idx;
    }

    if first == '_' {
        while idx > 0 && rope.char(idx - 1) == '_' {
            idx -= 1;
        }
        return idx;
    }

    while idx > 0 {
        let cur = rope.char(idx);
        let prev = rope.char(idx - 1);
        if char_class(prev) != CharClass::Identifier || prev == '_' {
            break;
        }
        if prev.is_lowercase() && cur.is_uppercase() {
            break;
        }
        if prev.is_ascii_digit() != cur.is_ascii_digit() {
            break;
        }
        // Moving left inside HTTPServer from 'S': stop at 'S' (cur upper, prev upper, next lower)
        if prev.is_uppercase() && cur.is_uppercase() && idx + 1 < len {
            let next = rope.char(idx + 1);
            if next.is_lowercase() {
                break;
            }
        }
        idx -= 1;
    }
    idx
}

/// Returns `(start, end)` char range of the identifier word or subword at `char_idx`.
pub fn word_range_at(rope: &Rope, char_idx: usize, subword: bool) -> Option<(usize, usize)> {
    let len = rope.len_chars();
    if len == 0 {
        return None;
    }
    let probe = if char_idx < len && char_class(rope.char(char_idx)) == CharClass::Identifier {
        char_idx
    } else if char_idx > 0
        && char_idx <= len
        && char_class(rope.char(char_idx - 1)) == CharClass::Identifier
    {
        char_idx - 1
    } else {
        return None;
    };

    const MAX_WORD_SCAN_CHARS: usize = 4_096;
    if !subword {
        let mut start = probe;
        let mut back = rope.chars_at(probe);
        let mut back_steps = 0usize;
        while back_steps < MAX_WORD_SCAN_CHARS {
            let Some(ch) = back.prev() else {
                break;
            };
            if char_class(ch) != CharClass::Identifier {
                break;
            }
            start -= 1;
            back_steps += 1;
        }
        let mut end = probe + 1;
        for ch in rope.chars_at(probe + 1).take(MAX_WORD_SCAN_CHARS) {
            if char_class(ch) != CharClass::Identifier {
                break;
            }
            end += 1;
        }
        return Some((start, end));
    }

    // In subword mode, scan forward from the start of the identifier to locate the exact subword
    let mut id_start = probe;
    let mut back = rope.chars_at(probe);
    let mut back_steps = 0usize;
    while back_steps < MAX_WORD_SCAN_CHARS {
        let Some(ch) = back.prev() else {
            break;
        };
        if char_class(ch) != CharClass::Identifier {
            break;
        }
        id_start -= 1;
        back_steps += 1;
    }
    let mut pos = id_start;
    let scan_limit = (probe + MAX_WORD_SCAN_CHARS).min(len);
    while pos < scan_limit && char_class(rope.char(pos)) == CharClass::Identifier {
        let next = next_word_boundary(rope, pos, true);
        if next <= pos {
            break;
        }
        if probe >= pos && probe < next {
            return Some((pos, next));
        }
        pos = next;
    }
    None
}
