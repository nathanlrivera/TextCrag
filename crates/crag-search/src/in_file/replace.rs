//! In-file replacement expansion (`$1`, `${name}`, `\u`/`\l`/`\U...\E`/`\L...\E`),
//! Preserve Case, and single/bulk atomic buffer replacement.

use super::{
    build_regex, find_all_with_regex, lexical_filter_syntax_ready, MatchSpan, SearchOptions,
};
use crag_core::{CaretSet, TextBuffer, TextEdit, UndoGroupKind};
use crag_lang::SyntaxSnapshot;
use regex::Captures;

fn push_styled_char(dst: &mut String, ch: char, mode: i8, next_one: &mut i8) {
    if *next_one == 1 {
        *next_one = 0;
        dst.extend(ch.to_uppercase());
    } else if *next_one == -1 {
        *next_one = 0;
        dst.extend(ch.to_lowercase());
    } else if mode == 1 {
        dst.extend(ch.to_uppercase());
    } else if mode == -1 {
        dst.extend(ch.to_lowercase());
    } else {
        dst.push(ch);
    }
}

fn push_styled(dst: &mut String, s: &str, mode: i8, next_one: &mut i8) {
    if mode == 0 && *next_one == 0 {
        dst.push_str(s);
        return;
    }
    for ch in s.chars() {
        push_styled_char(dst, ch, mode, next_one);
    }
}

/// Expands regex replacement syntax: `$$`, `$0`, `$1..$99`, `${10}`, `${name}`, `\n`, `\t`, `\u`, `\l`, `\U...\E`, `\L...\E`,
/// and applies Preserve Case (`foo` -> `bar`, `Foo` -> `Bar`, `FOO` -> `BAR`).
pub(crate) fn expand_replacement(
    matched: &str,
    caps: Option<&Captures>,
    template: &str,
    use_regex: bool,
    preserve_case: bool,
) -> String {
    let raw = if use_regex {
        let mut out = String::with_capacity(template.len());
        let chars: Vec<char> = template.chars().collect();
        let mut i = 0;
        let mut mode: i8 = 0; // 0 = normal, 1 = upper (\U), -1 = lower (\L)
        let mut next_one: i8 = 0; // 1 = \u, -1 = \l

        while i < chars.len() {
            if chars[i] == '\\' && i + 1 < chars.len() {
                match chars[i + 1] {
                    'n' => {
                        out.push('\n');
                        i += 2;
                        continue;
                    }
                    't' => {
                        out.push('\t');
                        i += 2;
                        continue;
                    }
                    'r' => {
                        out.push('\r');
                        i += 2;
                        continue;
                    }
                    'u' => {
                        next_one = 1;
                        i += 2;
                        continue;
                    }
                    'l' => {
                        next_one = -1;
                        i += 2;
                        continue;
                    }
                    'U' => {
                        mode = 1;
                        i += 2;
                        continue;
                    }
                    'L' => {
                        mode = -1;
                        i += 2;
                        continue;
                    }
                    'E' => {
                        mode = 0;
                        next_one = 0;
                        i += 2;
                        continue;
                    }
                    '\\' => {
                        out.push('\\');
                        i += 2;
                        continue;
                    }
                    '$' => {
                        out.push('$');
                        i += 2;
                        continue;
                    }
                    _ => {}
                }
            }
            if chars[i] == '$' && i + 1 < chars.len() {
                if chars[i + 1] == '$' {
                    out.push('$');
                    i += 2;
                    continue;
                }
                if chars[i + 1] == '{' {
                    if let Some(rel_close) = chars[i + 2..].iter().position(|&c| c == '}') {
                        let close_idx = i + 2 + rel_close;
                        let token: String = chars[i + 2..close_idx].iter().collect();
                        if !token.is_empty() {
                            if let Some(c) = caps {
                                let matched_group = if token.chars().all(|ch| ch.is_ascii_digit()) {
                                    token.parse::<usize>().ok().and_then(|g| c.get(g))
                                } else {
                                    c.name(&token)
                                };
                                if let Some(m) = matched_group {
                                    push_styled(&mut out, m.as_str(), mode, &mut next_one);
                                }
                            }
                            i = close_idx + 1;
                            continue;
                        }
                    }
                }
                if chars[i + 1].is_ascii_digit() {
                    let mut j = i + 1;
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        j += 1;
                    }
                    let num_str: String = chars[i + 1..j].iter().collect();
                    if let Ok(g) = num_str.parse::<usize>() {
                        if let Some(c) = caps {
                            if let Some(m) = c.get(g) {
                                push_styled(&mut out, m.as_str(), mode, &mut next_one);
                            }
                        }
                    }
                    i = j;
                    continue;
                }
            }
            push_styled_char(&mut out, chars[i], mode, &mut next_one);
            i += 1;
        }
        out
    } else {
        template.to_string()
    };

    if preserve_case {
        apply_preserve_case(matched, &raw)
    } else {
        raw
    }
}

pub(crate) fn apply_preserve_case(matched: &str, replacement: &str) -> String {
    let alpha: Vec<char> = matched.chars().filter(|c| c.is_alphabetic()).collect();
    if alpha.is_empty() {
        return replacement.to_string();
    }
    if alpha.iter().all(|c| c.is_uppercase()) {
        return replacement.to_uppercase();
    }
    if alpha.iter().all(|c| c.is_lowercase()) {
        return replacement.to_lowercase();
    }
    if alpha[0].is_uppercase() && alpha[1..].iter().all(|c| c.is_lowercase()) {
        let mut chars = replacement.chars();
        return match chars.next() {
            Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str().to_lowercase()),
            None => String::new(),
        };
    }
    replacement.to_string()
}

fn selection_haystacks<'a>(
    buf: &TextBuffer,
    full: &'a str,
    opts: &SearchOptions,
) -> (&'a str, &'a str) {
    let Some((_, sel_e)) = opts.in_selection else {
        return (full, full);
    };
    let sel_end_byte = buf.rope.char_to_byte(sel_e.min(buf.rope.len_chars()));
    let scan_end = if sel_end_byte < full.len() {
        let next_len = full[sel_end_byte..]
            .chars()
            .next()
            .map_or(0, char::len_utf8);
        sel_end_byte + next_len
    } else {
        full.len()
    };
    (&full[..scan_end], &full[..sel_end_byte])
}

fn match_captures<'t>(
    re: &regex::Regex,
    use_regex: bool,
    scan_haystack: &'t str,
    cap_haystack: &'t str,
    start_byte: usize,
    end_byte: usize,
) -> Option<Captures<'t>> {
    if !use_regex {
        return None;
    }
    re.captures_at(scan_haystack, start_byte)
        .filter(|c| {
            c.get(0)
                .is_some_and(|g| g.start() == start_byte && g.end() == end_byte)
        })
        .or_else(|| re.captures_at(cap_haystack, start_byte))
}

pub fn replace_single_in_buffer(
    buf: &mut TextBuffer,
    carets: &mut CaretSet,
    opts: &SearchOptions,
    m: &MatchSpan,
    replacement: &str,
    snap: Option<&SyntaxSnapshot>,
) -> Result<bool, regex::Error> {
    if buf.read_only
        || opts.query.is_empty()
        || !lexical_filter_syntax_ready(buf, opts, snap)
        || m.start_char > m.end_char
        || m.end_char > buf.rope.len_chars()
    {
        return Ok(false);
    }
    let re = build_regex(opts)?;
    let full = buf.text();
    let current_hits = find_all_with_regex(buf, &full, &re, opts, snap);
    let Some(verified) = current_hits
        .iter()
        .find(|hit| hit.start_char == m.start_char && hit.end_char == m.end_char)
    else {
        return Ok(false);
    };
    let (scan_haystack, cap_haystack) = selection_haystacks(buf, &full, opts);
    let removed = full[verified.start_byte..verified.end_byte].to_string();
    let caps = match_captures(
        &re,
        opts.use_regex,
        scan_haystack,
        cap_haystack,
        verified.start_byte,
        verified.end_byte,
    );
    let inserted = crag_core::normalize_to_lf(&expand_replacement(
        &removed,
        caps.as_ref(),
        replacement,
        opts.use_regex,
        opts.preserve_case,
    ))
    .into_owned();
    let new_end = verified.start_char + inserted.chars().count();
    let before = carets.clone();
    let after = CaretSet::single(new_end);
    let edit = TextEdit {
        start: verified.start_char,
        removed,
        inserted,
    };
    let ok = buf.apply_transaction(vec![edit], before, after.clone(), UndoGroupKind::Atomic);
    if ok {
        *carets = after;
    }
    Ok(ok)
}

pub fn replace_all_in_buffer(
    buf: &mut TextBuffer,
    carets: &mut CaretSet,
    opts: &SearchOptions,
    replacement: &str,
    snap: Option<&SyntaxSnapshot>,
) -> Result<usize, regex::Error> {
    if buf.read_only || opts.query.is_empty() || !lexical_filter_syntax_ready(buf, opts, snap) {
        return Ok(0);
    }
    let re = build_regex(opts)?;
    let full = buf.text();
    let matches = find_all_with_regex(buf, &full, &re, opts, snap);
    if matches.is_empty() {
        return Ok(0);
    }
    let (scan_haystack, cap_haystack) = selection_haystacks(buf, &full, opts);
    let count = matches.len();
    let before = carets.clone();
    let mut edits = Vec::with_capacity(count);

    for m in matches.iter().rev() {
        let removed = full[m.start_byte..m.end_byte].to_string();
        let caps = match_captures(
            &re,
            opts.use_regex,
            scan_haystack,
            cap_haystack,
            m.start_byte,
            m.end_byte,
        );
        let inserted = crag_core::normalize_to_lf(&expand_replacement(
            &removed,
            caps.as_ref(),
            replacement,
            opts.use_regex,
            opts.preserve_case,
        ))
        .into_owned();
        edits.push(TextEdit {
            start: m.start_char,
            removed,
            inserted,
        });
    }

    let mut after = carets.clone();
    let ok = buf.apply_transaction(edits, before, after.clone(), UndoGroupKind::Atomic);
    if ok {
        after.clamp(buf.rope.len_chars());
        *carets = after;
        Ok(count)
    } else {
        Ok(0)
    }
}
