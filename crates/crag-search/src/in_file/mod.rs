//! In-file Find (`Ctrl+F`) & Replace (`Ctrl+R`) with regex capture groups, `\u`/`\l`/`\U`/`\L`,
//! Preserve Case (`Alt+P`), In Selection, and AST Lexical Context Filters (Comments / Strings).

mod replace;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use replace::apply_preserve_case;
pub(crate) use replace::expand_replacement;
pub use replace::{replace_all_in_buffer, replace_single_in_buffer};

use crag_core::TextBuffer;
use crag_lang::{HighlightSpan, SyntaxSnapshot, TokenKind};
use regex::{Match, Regex, RegexBuilder};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LexicalContextFilter {
    #[default]
    Anywhere,
    InComments,
    InStrings,
    ExceptComments,
    ExceptStrings,
}

impl LexicalContextFilter {
    pub fn label(self) -> &'static str {
        match self {
            LexicalContextFilter::Anywhere => "Anywhere",
            LexicalContextFilter::InComments => "In Comments",
            LexicalContextFilter::InStrings => "In String Literals",
            LexicalContextFilter::ExceptComments => "Except Comments",
            LexicalContextFilter::ExceptStrings => "Except String Literals",
        }
    }

    pub fn all() -> &'static [LexicalContextFilter] {
        use LexicalContextFilter::*;
        &[
            Anywhere,
            InComments,
            InStrings,
            ExceptComments,
            ExceptStrings,
        ]
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub query: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub use_regex: bool,
    pub preserve_case: bool,
    pub in_selection: Option<(usize, usize)>,
    pub context_filter: LexicalContextFilter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchSpan {
    pub start_char: usize,
    pub end_char: usize,
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
    pub line: usize,
    pub end_line: usize,
    pub start_col: usize,
    pub end_col: usize,
}

pub(crate) fn build_regex(opts: &SearchOptions) -> Result<Regex, regex::Error> {
    let mut pat = if opts.use_regex {
        opts.query.clone()
    } else {
        regex::escape(&opts.query)
    };
    if opts.whole_word {
        pat = format!(r"\b(?:{pat})\b");
    }
    RegexBuilder::new(&pat)
        .case_insensitive(!opts.case_sensitive)
        .multi_line(true)
        .build()
}

pub(crate) fn advance_cursor(
    s: &str,
    from_byte: usize,
    to_byte: usize,
    cur_char: &mut usize,
    cur_line: &mut usize,
    line_start_char: &mut usize,
) {
    if from_byte >= to_byte {
        return;
    }
    let slice = &s[from_byte..to_byte];
    if slice.is_ascii() {
        let bytes = slice.as_bytes();
        if let Some(last_nl) = bytes.iter().rposition(|&b| b == b'\n') {
            let nl_count = bytes[..=last_nl].iter().filter(|&&b| b == b'\n').count();
            *cur_line += nl_count;
            *line_start_char = *cur_char + last_nl + 1;
        }
        *cur_char += bytes.len();
    } else {
        for ch in slice.chars() {
            *cur_char += 1;
            if ch == '\n' {
                *cur_line += 1;
                *line_start_char = *cur_char;
            }
        }
    }
}

fn line_slice_at_end(full: &str, line_end_byte: usize) -> &str {
    let start = full[..line_end_byte].rfind('\n').map_or(0, |idx| idx + 1);
    &full[start..line_end_byte]
}

fn line_slice_at_start(full: &str, line_start_byte: usize) -> &str {
    let end = full[line_start_byte..]
        .find('\n')
        .map_or(full.len(), |off| line_start_byte + off);
    &full[line_start_byte..end]
}

fn span_covering(sn: &SyntaxSnapshot, line: usize, col: usize) -> Option<&HighlightSpan> {
    let spans = sn.lines.get(line)?;
    let idx = spans.partition_point(|s| s.end_col <= col);
    spans
        .get(idx)
        .filter(|s| col >= s.start_col && col < s.end_col)
}

fn slice_cols(line_str: &str, start_col: usize, end_col: usize) -> &str {
    let mut start_byte = line_str.len();
    let mut end_byte = line_str.len();
    for (col, (byte_idx, _)) in line_str.char_indices().enumerate() {
        if col == start_col {
            start_byte = byte_idx;
        }
        if col == end_col {
            end_byte = byte_idx;
            break;
        }
    }
    if start_byte > end_byte {
        ""
    } else {
        &line_str[start_byte..end_byte]
    }
}

fn ends_with_unescaped_quote(s: &str) -> bool {
    let Some(before_quote) = s.strip_suffix('"') else {
        return false;
    };
    let trailing_backslashes = before_quote
        .chars()
        .rev()
        .take_while(|&c| c == '\\')
        .count();
    trailing_backslashes % 2 == 0
}

fn blank_line_is_inside(
    full: &str,
    blank_start_byte: usize,
    blank_line: usize,
    sn: &SyntaxSnapshot,
    target_comment: bool,
) -> bool {
    let bytes = full.as_bytes();

    // 1. Locate the first non-empty line after `blank_line`.
    let mut fwd_byte = blank_start_byte;
    let mut next_line = blank_line;
    while fwd_byte < bytes.len() && bytes[fwd_byte] == b'\n' {
        fwd_byte += 1;
        next_line += 1;
    }
    if fwd_byte >= bytes.len() {
        return false;
    }
    let next_tok = sn.token_at(next_line, 0);
    let next_matches = if target_comment {
        next_tok.is_comment()
    } else {
        next_tok.is_string()
    };
    if !next_matches {
        return false;
    }

    // 2. Locate the nearest non-empty line before `blank_line`.
    if blank_line == 0 || blank_start_byte == 0 {
        return false;
    }
    let mut prev_end = blank_start_byte - 1;
    let mut prev_line = blank_line - 1;
    while prev_end > 0 && bytes[prev_end - 1] == b'\n' {
        if prev_line == 0 {
            return false;
        }
        prev_end -= 1;
        prev_line -= 1;
    }
    let prev_str = line_slice_at_end(full, prev_end);
    let prev_len = prev_str.chars().count();
    if prev_len == 0 {
        return false;
    }
    let last_col = prev_len - 1;
    let prev_tok = sn.token_at(prev_line, last_col);
    let prev_matches = if target_comment {
        prev_tok.is_comment()
    } else {
        prev_tok.is_string()
    };
    if !prev_matches {
        return false;
    }

    // 3. Ensure the preceding token did not close on `prev_line` (e.g. `// a\n\n// b`,
    //    `/* a */\n\n/* b */`, or `"a"\n\n"b"`).
    if let Some(span) = span_covering(sn, prev_line, last_col) {
        let span_text = slice_cols(prev_str, span.start_col, span.end_col);
        let next_str = line_slice_at_start(full, fwd_byte);
        if target_comment {
            let trimmed = span_text.trim_end();
            if trimmed.ends_with("*/") && trimmed != "/*/" {
                return false;
            }
            if span_text.starts_with("//")
                && (span.start_col > 0 || prev_line == 0 || next_str.trim_start().starts_with("//"))
            {
                return false;
            }
        } else if span_text.len() >= 2
            && span_text.starts_with('"')
            && ends_with_unescaped_quote(span_text)
            && (span.start_col > 0 || prev_line == 0 || next_str.trim_start().starts_with('"'))
        {
            return false;
        }
    }

    true
}

pub(crate) fn match_satisfies_context_filter(
    full: &str,
    start_byte: usize,
    end_byte: usize,
    start_line: usize,
    start_col: usize,
    sn: &SyntaxSnapshot,
    filter: LexicalContextFilter,
) -> bool {
    if filter == LexicalContextFilter::Anywhere {
        return true;
    }
    let tok_ok = |tok: TokenKind| match filter {
        LexicalContextFilter::Anywhere => true,
        LexicalContextFilter::InComments => tok.is_comment(),
        LexicalContextFilter::InStrings => tok.is_string(),
        LexicalContextFilter::ExceptComments => !tok.is_comment(),
        LexicalContextFilter::ExceptStrings => !tok.is_string(),
    };
    let blank_line_ok = |blank_start_byte: usize, blank_line: usize| match filter {
        LexicalContextFilter::Anywhere => true,
        LexicalContextFilter::InComments => {
            blank_line_is_inside(full, blank_start_byte, blank_line, sn, true)
        }
        LexicalContextFilter::InStrings => {
            blank_line_is_inside(full, blank_start_byte, blank_line, sn, false)
        }
        LexicalContextFilter::ExceptComments => {
            !blank_line_is_inside(full, blank_start_byte, blank_line, sn, true)
        }
        LexicalContextFilter::ExceptStrings => {
            !blank_line_is_inside(full, blank_start_byte, blank_line, sn, false)
        }
    };

    let bytes = full.as_bytes();
    if start_byte >= end_byte {
        if start_col == 0 && (start_byte == bytes.len() || bytes[start_byte] == b'\n') {
            return blank_line_ok(start_byte, start_line);
        }
        return tok_ok(sn.token_at(start_line, start_col));
    }

    let mut l = start_line;
    let mut c = start_col;
    for (rel_byte, ch) in full[start_byte..end_byte].char_indices() {
        let abs_byte = start_byte + rel_byte;
        if ch == '\n' {
            if c == 0 && !blank_line_ok(abs_byte, l) {
                return false;
            }
            l += 1;
            c = 0;
            let next_line_start = abs_byte + 1;
            let next_is_blank = next_line_start == bytes.len() || bytes[next_line_start] == b'\n';
            if next_is_blank {
                if !blank_line_ok(next_line_start, l) {
                    return false;
                }
            } else {
                match filter {
                    LexicalContextFilter::InComments if !sn.token_at(l, 0).is_comment() => {
                        return false;
                    }
                    LexicalContextFilter::InStrings if !sn.token_at(l, 0).is_string() => {
                        return false;
                    }
                    _ => {}
                }
            }
        } else {
            if !tok_ok(sn.token_at(l, c)) {
                return false;
            }
            c += 1;
        }
    }
    true
}

pub fn lexical_filter_syntax_ready(
    buf: &TextBuffer,
    opts: &SearchOptions,
    snap: Option<&SyntaxSnapshot>,
) -> bool {
    if opts.context_filter == LexicalContextFilter::Anywhere {
        return true;
    }
    !buf.is_large_file && snap.is_some_and(|s| s.is_valid_for_version(buf.version))
}

struct CursorState {
    byte: usize,
    char_idx: usize,
    line: usize,
    line_start_char: usize,
}

fn push_filtered_match(
    full: &str,
    m: Match<'_>,
    opts: &SearchOptions,
    snap: Option<&SyntaxSnapshot>,
    cursor: &mut CursorState,
    results: &mut Vec<MatchSpan>,
) {
    if m.start() == m.end()
        && (!opts.use_regex || (m.start() == full.len() && full.ends_with('\n')))
    {
        return;
    }
    advance_cursor(
        full,
        cursor.byte,
        m.start(),
        &mut cursor.char_idx,
        &mut cursor.line,
        &mut cursor.line_start_char,
    );
    cursor.byte = m.start();
    let start_char = cursor.char_idx;
    let line = cursor.line;
    let start_col = start_char - cursor.line_start_char;

    advance_cursor(
        full,
        cursor.byte,
        m.end(),
        &mut cursor.char_idx,
        &mut cursor.line,
        &mut cursor.line_start_char,
    );
    cursor.byte = m.end();
    let end_char = cursor.char_idx;
    let end_line = cursor.line;
    let end_col = end_char - cursor.line_start_char;

    if let Some((sel_s, sel_e)) = opts.in_selection {
        if start_char < sel_s || end_char > sel_e {
            return;
        }
        if start_char == end_char
            && sel_s < sel_e
            && start_char == sel_e
            && full[..m.start()].ends_with('\n')
        {
            return;
        }
    }

    if opts.context_filter != LexicalContextFilter::Anywhere {
        if let Some(sn) = snap {
            if !match_satisfies_context_filter(
                full,
                m.start(),
                m.end(),
                line,
                start_col,
                sn,
                opts.context_filter,
            ) {
                return;
            }
        }
    }

    results.push(MatchSpan {
        start_char,
        end_char,
        start_byte: m.start(),
        end_byte: m.end(),
        line,
        end_line,
        start_col,
        end_col,
    });
}

fn query_has_boundary_or_end_anchor(query: &str) -> bool {
    let mut escaped = false;
    for ch in query.chars() {
        if escaped {
            if matches!(ch, 'b' | 'B' | 'z' | 'Z') {
                return true;
            }
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '$' => return true,
            _ => {}
        }
    }
    false
}

pub(super) fn find_all_with_regex(
    buf: &TextBuffer,
    full: &str,
    re: &Regex,
    opts: &SearchOptions,
    snap: Option<&SyntaxSnapshot>,
) -> Vec<MatchSpan> {
    let mut results = Vec::new();

    if let Some((sel_s, sel_e)) = opts.in_selection {
        let total_chars = buf.rope.len_chars();
        if sel_s > sel_e || sel_s > total_chars {
            return results;
        }
        let clamped_e = sel_e.min(total_chars);
        let sel_start_byte = buf.rope.char_to_byte(sel_s);
        let sel_end_byte = buf.rope.char_to_byte(clamped_e);
        // Include at most one trailing character past `sel_end_byte` so regex assertions
        // (`\b`, `\B`, `$`, `\z`) at `sel_end_byte` evaluate against the real following character
        // while avoiding scanning the remainder of the buffer.
        let scan_end = if sel_end_byte < full.len() {
            let next_len = full[sel_end_byte..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
            sel_end_byte + next_len
        } else {
            full.len()
        };
        let scan_haystack = &full[..scan_end];

        let sel_haystack = &full[..sel_end_byte];
        let forbid_end_fallback = sel_end_byte < full.len()
            && (opts.whole_word || query_has_boundary_or_end_anchor(&opts.query));

        let init_line = buf.rope.char_to_line(sel_s);
        let mut cursor = CursorState {
            byte: sel_start_byte,
            char_idx: sel_s,
            line: init_line,
            line_start_char: buf.rope.line_to_char(init_line),
        };

        let mut pos = sel_start_byte;
        let mut last_match_end: Option<usize> = None;
        while pos <= sel_end_byte {
            let Some(m) = re.find_at(scan_haystack, pos) else {
                break;
            };
            if m.start() > sel_end_byte {
                break;
            }
            let matched = if m.end() > sel_end_byte {
                if !opts.use_regex {
                    break;
                }
                let raw_fallback = re.find_at(sel_haystack, pos);
                let fallback = raw_fallback.filter(|m2| {
                    m2.start() <= sel_end_byte && (m2.end() < sel_end_byte || !forbid_end_fallback)
                });
                if let Some(m2) = fallback {
                    m2
                } else {
                    if !forbid_end_fallback || raw_fallback.is_none() {
                        break;
                    }
                    let next_from = m.start().max(pos);
                    if next_from >= sel_end_byte {
                        break;
                    }
                    let ch_len = scan_haystack[next_from..]
                        .chars()
                        .next()
                        .map_or(1, char::len_utf8);
                    pos = next_from + ch_len;
                    continue;
                }
            } else {
                m
            };
            if matched.start() == matched.end() && last_match_end == Some(matched.start()) {
                if pos >= sel_end_byte {
                    break;
                }
                let ch_len = scan_haystack[pos..]
                    .chars()
                    .next()
                    .map_or(1, char::len_utf8);
                pos += ch_len;
                continue;
            }
            last_match_end = Some(matched.end());
            push_filtered_match(full, matched, opts, snap, &mut cursor, &mut results);
            if matched.start() == matched.end() {
                if matched.end() >= sel_end_byte {
                    break;
                }
                let ch_len = scan_haystack[matched.end()..]
                    .chars()
                    .next()
                    .map_or(1, char::len_utf8);
                pos = matched.end() + ch_len;
            } else {
                pos = matched.end();
            }
        }
        return results;
    }

    let mut cursor = CursorState {
        byte: 0,
        char_idx: 0,
        line: 0,
        line_start_char: 0,
    };
    for m in re.find_iter(full) {
        push_filtered_match(full, m, opts, snap, &mut cursor, &mut results);
    }
    results
}

pub fn find_all_in_buffer(
    buf: &TextBuffer,
    opts: &SearchOptions,
    snap: Option<&SyntaxSnapshot>,
) -> Result<Vec<MatchSpan>, regex::Error> {
    if opts.query.is_empty() || !lexical_filter_syntax_ready(buf, opts, snap) {
        return Ok(Vec::new());
    }
    let re = build_regex(opts)?;
    let full = buf.text();
    Ok(find_all_with_regex(buf, &full, &re, opts, snap))
}
