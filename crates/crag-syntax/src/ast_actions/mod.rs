//! Structural AST actions: Expand/Shrink Selection and Smart Join.

use crag_core::{word_range_at, CaretSet, TextBuffer, TextEdit, UndoGroupKind};
use crag_lang::{AstRange, LanguageId, SyntaxSnapshot};

/// `Ctrl+W` (Win/Linux) / `Opt+Up` (macOS) — Progressive AST-aware Expand Selection.
pub fn extend_selection(buf: &TextBuffer, carets: &mut CaretSet, snap: &SyntaxSnapshot) -> bool {
    extend_selection_with_ast(buf, carets, snap, |_, _| Vec::new())
}

/// Progressive AST-aware Expand Selection with an optional on-demand enclosing AST range
/// provider (such as `IncrementalTreeCache::enclosing_ast_ranges`) used when `snap.ast_ranges`
/// is not eagerly populated.
pub fn extend_selection_with_ast<F>(
    buf: &TextBuffer,
    carets: &mut CaretSet,
    snap: &SyntaxSnapshot,
    mut extra_ast_ranges: F,
) -> bool
where
    F: FnMut(usize, usize) -> Vec<AstRange>,
{
    let total_chars = buf.rope.len_chars();
    let mut changed = false;

    for c in carets.as_mut_slice() {
        let cur_range = c.range();
        let mut candidates: Vec<(usize, usize)> = Vec::new();

        // 1. Subword inside identifier
        if let Some(r) = word_range_at(&buf.rope, c.head, true) {
            candidates.push(r);
        }
        // 2. Full identifier word
        if let Some(r) = word_range_at(&buf.rope, c.head, false) {
            candidates.push(r);
        }
        // 3. Inner string literal / enclosing quotes on same line
        if let Some((inner, outer)) = quote_ranges_around(buf, c.head) {
            candidates.push(inner);
            candidates.push(outer);
        }
        // 4. All enclosing AST node spans from SyntaxSnapshot or on-demand CST lookup
        if snap.is_valid_for_version(buf.version) {
            let cur_start_byte = buf.rope.char_to_byte(cur_range.0);
            let cur_end_byte = buf.rope.char_to_byte(cur_range.1);
            let push_ast = |ast: AstRange, candidates: &mut Vec<(usize, usize)>| {
                let ast_start = ast.start_byte as usize;
                let ast_end = ast.end_byte as usize;
                if ast_start <= cur_start_byte && ast_end >= cur_end_byte {
                    let cs = buf.rope.byte_to_char(ast_start.min(buf.rope.len_bytes()));
                    let ce = buf.rope.byte_to_char(ast_end.min(buf.rope.len_bytes()));
                    if ce > cs {
                        candidates.push((cs, ce));
                    }
                }
            };
            if !snap.ast_ranges.is_empty() {
                for &ast in &snap.ast_ranges {
                    push_ast(ast, &mut candidates);
                }
            } else {
                for ast in extra_ast_ranges(cur_start_byte, cur_end_byte) {
                    push_ast(ast, &mut candidates);
                }
            }
        }
        // 5. Current line (trimmed, then full)
        let (line, _) = buf.char_to_line_col(c.start());
        let l_start = buf.rope.line_to_char(line);
        let l_end = l_start + buf.line_len_chars_no_nl(line);
        if l_end > l_start {
            let line_txt = buf.line_text_no_nl(line);
            let lead = line_txt.chars().take_while(|ch| ch.is_whitespace()).count();
            if l_start + lead < l_end {
                candidates.push((l_start + lead, l_end));
            }
            candidates.push((l_start, l_end));
        }
        // 6. Full file
        if total_chars > 0 {
            candidates.push((0, total_chars));
        }

        // Pick the smallest candidate that strictly contains `cur_range`
        let best = candidates
            .into_iter()
            .filter(|&(s, e)| {
                s <= cur_range.0 && e >= cur_range.1 && (s < cur_range.0 || e > cur_range.1)
            })
            .min_by_key(|&(s, e)| e - s);

        if let Some((ns, ne)) = best {
            c.expand_stack.push((c.anchor, c.head));
            c.anchor = ns;
            c.head = ne;
            changed = true;
        }
    }
    if changed {
        carets.normalize();
    }
    changed
}

/// `Ctrl+Shift+W` (Win/Linux) / `Opt+Down` (macOS) — Shrink Selection back through exact prior stack.
pub fn shrink_selection(carets: &mut CaretSet) -> bool {
    let mut changed = false;
    for c in carets.as_mut_slice() {
        if let Some((prev_anchor, prev_head)) = c.expand_stack.pop() {
            c.anchor = prev_anchor;
            c.head = prev_head;
            changed = true;
        }
    }
    if changed {
        carets.normalize();
    }
    changed
}

fn quote_ranges_around(
    buf: &TextBuffer,
    char_idx: usize,
) -> Option<((usize, usize), (usize, usize))> {
    let (open_q, close_q, _) = enclosing_string_on_line(buf, char_idx)?;
    Some(((open_q + 1, close_q), (open_q, close_q + 1)))
}

/// `Ctrl+Shift+J` — Smart Join Lines (merges string literals across `+`, strips duplicate `//` or `#`).
pub fn smart_join_lines(buf: &mut TextBuffer, carets: &mut CaretSet, lang: LanguageId) -> bool {
    if buf.read_only {
        return false;
    }
    let primary = carets.primary();
    let (s_line, _) = buf.char_to_line_col(primary.start());
    let (mut e_line, ec) = buf.char_to_line_col(primary.end());
    if !primary.is_empty() && ec == 0 && e_line > s_line {
        e_line -= 1;
    }
    if s_line == e_line {
        e_line = (s_line + 1).min(buf.rope.len_lines().saturating_sub(1));
    }
    if e_line <= s_line {
        return false;
    }

    let comment_prefix = lang.comments().line;
    let is_true_line_comment =
        !comment_prefix.is_empty() && !matches!(comment_prefix, "/*" | "<!--");
    let mut acc = buf.line_text_no_nl(s_line).trim_end().to_string();
    for l in (s_line + 1)..=e_line {
        let next = buf.line_text_no_nl(l);
        let mut next_trim = next.trim();
        if next_trim.is_empty() {
            continue;
        }
        // Merge consecutive true line comments (`// foo \n // bar` -> `// foo bar`),
        // without stripping block-comment openers (`/*`, `<!--`) that require closing delimiters.
        if is_true_line_comment
            && acc.trim_start().starts_with(comment_prefix)
            && next_trim.starts_with(comment_prefix)
        {
            next_trim = next_trim[comment_prefix.len()..].trim_start();
            if !acc.ends_with(' ') && !next_trim.is_empty() {
                acc.push(' ');
            }
            acc.push_str(next_trim);
            continue;
        }
        // Merge split string literals (`"hello " + \n "world"` -> `"hello world"`)
        if let Some(stripped_plus) = acc.strip_suffix('+').map(str::trim_end) {
            if stripped_plus.ends_with('"') && next_trim.starts_with('"') {
                acc = stripped_plus[..stripped_plus.len() - 1].to_string();
                acc.push_str(&next_trim[1..]);
                continue;
            }
        }
        if !acc.is_empty()
            && !acc.ends_with('(')
            && !acc.ends_with('[')
            && !next_trim.starts_with(')')
            && !next_trim.starts_with(']')
        {
            acc.push(' ');
        }
        acc.push_str(next_trim);
    }

    let start_char = buf.rope.line_to_char(s_line);
    let end_char = buf.rope.line_to_char(e_line) + buf.line_len_chars_no_nl(e_line);
    let removed = buf.rope.slice(start_char..end_char).to_string();
    let new_pos = start_char + acc.chars().count();
    let before = carets.clone();
    let after = CaretSet::single(new_pos);
    let edit = TextEdit {
        start: start_char,
        removed,
        inserted: acc,
    };
    let ok = buf.apply_transaction(vec![edit], before, after.clone(), UndoGroupKind::Atomic);
    if ok {
        *carets = after;
    }
    ok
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

#[cfg(test)]
mod tests;
