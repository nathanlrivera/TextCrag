//! Whole-word boundary caret navigation and identifier word lookup.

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

/// Returns the next whole-word boundary after `char_idx`.
pub(crate) fn next_word_boundary(rope: &Rope, char_idx: usize) -> usize {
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
    while idx < len {
        let c = rope.char(idx);
        if c == '\n' || char_class(c) != cls {
            break;
        }
        idx += 1;
    }
    idx
}

/// Returns the previous whole-word boundary before `char_idx`.
pub(crate) fn prev_word_boundary(rope: &Rope, char_idx: usize) -> usize {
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
    while idx > 0 {
        let prev = rope.char(idx - 1);
        if prev == '\n' || char_class(prev) != cls {
            break;
        }
        idx -= 1;
    }
    idx
}

/// Returns `(start, end)` char range of the identifier word at `char_idx`.
pub fn word_range_at(rope: &Rope, char_idx: usize) -> Option<(usize, usize)> {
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
    Some((start, end))
}
