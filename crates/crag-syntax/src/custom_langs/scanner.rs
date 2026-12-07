//! Zero-allocation UTF-8 line scanner tracking both byte offset and char column.

use crag_lang::{HighlightSpan, TokenKind};
use std::sync::Arc;

/// Pushes a highlight span only if it covers at least one character (`end_col > start_col`).
#[inline]
pub(super) fn push_span(
    out: &mut Arc<Vec<HighlightSpan>>,
    start_col: usize,
    end_col: usize,
    kind: TokenKind,
) {
    if end_col > start_col {
        Arc::make_mut(out).push(HighlightSpan {
            start_col,
            end_col,
            kind,
        });
    }
}

/// Strips a single trailing `\r` from a `\n`-split line slice.
#[inline]
pub(super) fn strip_cr(line: &str) -> &str {
    line.strip_suffix('\r').unwrap_or(line)
}

/// Counts characters in a slice with an ASCII fast path.
#[inline]
pub(super) fn char_len(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.chars().count()
    }
}

/// Zero-allocation cursor over a single line (`&str`), keeping byte index and char column
/// synchronized so custom analyzers never allocate per-line `Vec<char>` or per-ident `String`.
pub(super) struct LineScanner<'a> {
    src: &'a str,
    byte_pos: usize,
    col: usize,
}

impl<'a> LineScanner<'a> {
    #[inline]
    pub(super) fn new(line: &'a str) -> Self {
        Self {
            src: strip_cr(line),
            byte_pos: 0,
            col: 0,
        }
    }

    #[inline]
    pub(super) fn is_eof(&self) -> bool {
        self.byte_pos >= self.src.len()
    }

    #[inline]
    pub(super) fn col(&self) -> usize {
        self.col
    }

    #[inline]
    pub(super) fn byte_pos(&self) -> usize {
        self.byte_pos
    }

    #[inline]
    pub(super) fn rest(&self) -> &'a str {
        &self.src[self.byte_pos..]
    }

    #[inline]
    pub(super) fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    #[inline]
    pub(super) fn peek2(&self) -> Option<char> {
        let mut chars = self.rest().chars();
        chars.next()?;
        chars.next()
    }

    #[inline]
    pub(super) fn starts_with(&self, pat: &str) -> bool {
        self.rest().starts_with(pat)
    }

    #[inline]
    pub(super) fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.byte_pos += ch.len_utf8();
        self.col += 1;
        Some(ch)
    }

    /// Advances over `prefix`, assuming `self.starts_with(prefix)`.
    #[inline]
    pub(super) fn advance_str(&mut self, prefix: &str) {
        debug_assert!(self.rest().starts_with(prefix));
        self.byte_pos += prefix.len();
        self.col += char_len(prefix);
    }

    /// Advances to byte index `target_byte` (must be >= `self.byte_pos` and on a char boundary).
    pub(super) fn advance_to_byte(&mut self, target_byte: usize) {
        let clamped = target_byte.min(self.src.len());
        if clamped > self.byte_pos && self.src.is_char_boundary(clamped) {
            let delta = &self.src[self.byte_pos..clamped];
            self.col += char_len(delta);
            self.byte_pos = clamped;
        }
    }

    /// Advances to the end of the line and returns the end column.
    #[inline]
    pub(super) fn advance_to_end(&mut self) -> usize {
        let rem = self.rest();
        self.col += char_len(rem);
        self.byte_pos = self.src.len();
        self.col
    }

    /// Consumes characters matching `pred`, returning `(start_col, end_col, borrowed_slice)`.
    #[inline]
    pub(super) fn eat_while(
        &mut self,
        mut pred: impl FnMut(char) -> bool,
    ) -> (usize, usize, &'a str) {
        let start_byte = self.byte_pos;
        let start_col = self.col;
        while let Some(ch) = self.peek() {
            if pred(ch) {
                self.byte_pos += ch.len_utf8();
                self.col += 1;
            } else {
                break;
            }
        }
        (start_col, self.col, &self.src[start_byte..self.byte_pos])
    }

    /// Consumes a quoted literal starting at the opening `quote` char.
    /// Supports an optional single-char escape (e.g. backslash or backtick) and/or
    /// doubled-quote escaping (e.g. SQL `''`).
    pub(super) fn eat_quoted(
        &mut self,
        quote: char,
        escape: Option<char>,
        doubled_escape: bool,
    ) -> (usize, usize) {
        let start_col = self.col;
        let _ = self.bump(); // opening quote
        while let Some(ch) = self.bump() {
            if escape == Some(ch) {
                let _ = self.bump();
                continue;
            }
            if ch == quote {
                if doubled_escape && self.peek() == Some(quote) {
                    let _ = self.bump();
                    continue;
                }
                break;
            }
        }
        (start_col, self.col)
    }

    /// Advances until `delim` is matched (consuming it and returning `found = true`) or EOF.
    pub(super) fn eat_until_delimiter(&mut self, delim: &str) -> (usize, usize, bool) {
        let start_col = self.col;
        if let Some(rel) = self.rest().find(delim) {
            let end_byte = self.byte_pos + rel + delim.len();
            self.advance_to_byte(end_byte);
            (start_col, self.col, true)
        } else {
            let end_col = self.advance_to_end();
            (start_col, end_col, false)
        }
    }

    /// Advances through a C-style `/* ... */` block comment body, updating `in_block_comment`.
    pub(super) fn advance_c_block_comment(
        &mut self,
        in_block_comment: &mut bool,
    ) -> (usize, usize) {
        let (start_col, end_col, found) = self.eat_until_delimiter("*/");
        if found {
            *in_block_comment = false;
        }
        (start_col, end_col)
    }
}
