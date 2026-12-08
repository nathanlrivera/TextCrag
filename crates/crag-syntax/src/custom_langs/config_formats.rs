//! Configuration format analyzers: YAML, TOML, and INI/Conf.

use super::scanner::{char_len, push_span, strip_cr, LineScanner};
use crag_lang::{FoldKind, FoldRegion, HighlightSpan, LanguageId, SyntaxSnapshot, TokenKind};

/// Finds the byte offset of a YAML mapping key separator `:` (which must be followed by
/// whitespace or end-of-line, and must lie outside quotes and `#` comments).
fn find_yaml_key_colon(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if q == b'"' && b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'#' if i == 0 || matches!(bytes[i - 1], b' ' | b'\t') => break,
            b':' => {
                let next = bytes.get(i + 1).copied();
                if next.is_none() || matches!(next, Some(b' ' | b'\t')) {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Finds the byte offset of an inline `#` comment outside quotes (YAML requires preceding
/// whitespace for inline `#` comments).
fn find_inline_hash_comment(s: &str, require_leading_ws: bool) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if q == b'"' && b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'#' if !require_leading_ws || i == 0 || matches!(bytes[i - 1], b' ' | b'\t') => {
                return Some(i);
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn is_yaml_block_scalar_header(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if first != '|' && first != '>' {
        return false;
    }
    let mut saw_chomp = false;
    let mut saw_indent = false;
    for ch in chars {
        if (ch == '-' || ch == '+') && !saw_chomp {
            saw_chomp = true;
        } else if matches!(ch, '1'..='9') && !saw_indent {
            saw_indent = true;
        } else {
            return false;
        }
    }
    true
}

pub(super) fn analyze_yaml(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::Yaml, version, lines_vec.len());
    let mut indent_stack: Vec<(usize, usize)> = Vec::new();
    let mut block_scalar_base_indent: Option<usize> = None;
    let mut last_non_empty = 0usize;

    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let line = strip_cr(raw_line);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line_len = char_len(line);
        let indent = line.chars().take_while(|c| *c == ' ').count();
        if let Some(base_indent) = block_scalar_base_indent {
            if indent > base_indent {
                last_non_empty = idx;
                push_span(&mut snap.lines[idx], indent, line_len, TokenKind::String);
                continue;
            }
            block_scalar_base_indent = None;
        }
        last_non_empty = idx;
        if trimmed.starts_with('#') {
            push_span(&mut snap.lines[idx], indent, line_len, TokenKind::Comment);
            continue;
        }

        // Close deeper indentation folds
        while let Some(&(prev_indent, start_l)) = indent_stack.last() {
            if indent <= prev_indent {
                indent_stack.pop();
                if idx > start_l + 1 {
                    snap.folds.push(FoldRegion {
                        start_line: start_l,
                        end_line: idx - 1,
                        kind: FoldKind::Block,
                        placeholder: "...".into(),
                    });
                }
            } else {
                break;
            }
        }

        if let Some(colon) = find_yaml_key_colon(line) {
            let key_end_col = char_len(&line[..colon]);
            push_span(
                &mut snap.lines[idx],
                indent,
                key_end_col,
                TokenKind::JsonKey,
            );

            let rest = &line[colon + 1..];
            let comment_rel = find_inline_hash_comment(rest, true);
            let val_slice = match comment_rel {
                Some(c_off) => &rest[..c_off],
                None => rest,
            };
            let after = val_slice.trim();
            let val_end_col = match comment_rel {
                Some(c_off) => key_end_col + 1 + char_len(&rest[..c_off]),
                None => line_len,
            };
            let is_block_scalar = is_yaml_block_scalar_header(after);
            if after.is_empty() || is_block_scalar {
                indent_stack.push((indent, idx));
                if is_block_scalar {
                    block_scalar_base_indent = Some(indent);
                    push_span(
                        &mut snap.lines[idx],
                        key_end_col + 1,
                        val_end_col,
                        TokenKind::Keyword,
                    );
                }
            } else {
                let kind = if after == "true" || after == "false" || after == "null" {
                    TokenKind::Boolean
                } else if after.parse::<f64>().is_ok() {
                    TokenKind::Number
                } else {
                    TokenKind::String
                };
                push_span(&mut snap.lines[idx], key_end_col + 1, val_end_col, kind);
            }

            if let Some(c_off) = comment_rel {
                let c_start_col = key_end_col + 1 + char_len(&rest[..c_off]);
                push_span(
                    &mut snap.lines[idx],
                    c_start_col,
                    line_len,
                    TokenKind::Comment,
                );
            }
        } else if trimmed.starts_with("- ") {
            let lead_ws_bytes = line.len() - line.trim_start().len();
            let seq_body_start_byte = lead_ws_bytes + 2;
            let seq_body = &line[seq_body_start_byte..];
            let comment_rel = find_inline_hash_comment(seq_body, true);
            let val_slice = match comment_rel {
                Some(c_off) => &seq_body[..c_off],
                None => seq_body,
            };
            let after = val_slice.trim();
            let seq_body_col = char_len(&line[..seq_body_start_byte]);
            if is_yaml_block_scalar_header(after) {
                indent_stack.push((indent, idx));
                block_scalar_base_indent = Some(indent);
                let val_end_col = match comment_rel {
                    Some(c_off) => seq_body_col + char_len(&seq_body[..c_off]),
                    None => line_len,
                };
                push_span(
                    &mut snap.lines[idx],
                    seq_body_col,
                    val_end_col,
                    TokenKind::Keyword,
                );
            }
            if let Some(c_off) = comment_rel {
                let c_start_col = seq_body_col + char_len(&seq_body[..c_off]);
                push_span(
                    &mut snap.lines[idx],
                    c_start_col,
                    line_len,
                    TokenKind::Comment,
                );
            }
        } else if let Some(c_off) = find_inline_hash_comment(line, true) {
            let c_start_col = char_len(&line[..c_off]);
            push_span(
                &mut snap.lines[idx],
                c_start_col,
                line_len,
                TokenKind::Comment,
            );
        }
    }
    for (_, start_l) in indent_stack {
        if last_non_empty > start_l {
            snap.folds.push(FoldRegion {
                start_line: start_l,
                end_line: last_non_empty,
                kind: FoldKind::Block,
                placeholder: "...".into(),
            });
        }
    }
    snap
}

/// Checks if a TOML line is a `[section]` or `[[array_table]]` header (optionally followed by `# comment`).
/// Returns `Some((header_end_byte, Option<comment_start_byte>))` in `line`.
fn parse_toml_section_header(line: &str) -> Option<(usize, Option<usize>)> {
    let lead_bytes = line.len() - line.trim_start().len();
    let rest = &line[lead_bytes..];
    if !rest.starts_with('[') {
        return None;
    }
    let is_double = rest.starts_with("[[");
    let close_pat = if is_double { "]]" } else { "]" };
    let start_scan = if is_double { 2 } else { 1 };
    let bytes = rest.as_bytes();
    let mut i = start_scan;
    let mut quote: Option<u8> = None;
    let mut header_end_rel = None;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if q == b'"' && b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(close_pat.as_bytes()) {
            header_end_rel = Some(i + close_pat.len());
            break;
        }
        i += 1;
    }

    let end_rel = header_end_rel?;
    let trailing = &rest[end_rel..];
    let trailing_trim = trailing.trim_start();
    if trailing_trim.is_empty() {
        Some((lead_bytes + end_rel, None))
    } else if trailing_trim.starts_with('#') {
        let ws = trailing.len() - trailing_trim.len();
        Some((lead_bytes + end_rel, Some(lead_bytes + end_rel + ws)))
    } else {
        None
    }
}

/// Finds a top-level `=` outside quotes and `#` comments.
fn find_toml_assign_eq(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if q == b'"' && b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'#' => break,
            b'=' => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Updates multiline `[` / `]` nesting depth for TOML outside strings and comments.
fn update_toml_bracket_depth(s: &str, depth: &mut usize) {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if q == b'"' && b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'#' => break,
            b'[' => *depth = depth.saturating_add(1),
            b']' => *depth = depth.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
}

fn is_toml_number(val: &str) -> bool {
    let stripped = val.strip_prefix(['-', '+']).unwrap_or(val);
    stripped.chars().next().is_some_and(|c| c.is_ascii_digit())
}

pub(super) fn analyze_toml(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::Toml, version, lines_vec.len());

    let mut cur_section_start: Option<usize> = None;
    let mut last_non_empty = 0usize;
    let mut bracket_depth = 0usize;

    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let line = strip_cr(raw_line);
        let trimmed = line.trim();
        let line_len = char_len(line);
        let lead = line.chars().take_while(|c| c.is_whitespace()).count();
        if trimmed.is_empty() {
            continue;
        }
        last_non_empty = idx;
        if trimmed.starts_with('#') {
            push_span(&mut snap.lines[idx], lead, line_len, TokenKind::Comment);
            continue;
        }

        if bracket_depth == 0 {
            if let Some((header_end_b, comment_b)) = parse_toml_section_header(line) {
                if let Some(prev) = cur_section_start {
                    if idx > prev + 1 {
                        snap.folds.push(FoldRegion {
                            start_line: prev,
                            end_line: idx - 1,
                            kind: FoldKind::Block,
                            placeholder: "...".into(),
                        });
                    }
                }
                cur_section_start = Some(idx);
                let header_end_col = char_len(&line[..header_end_b]);
                push_span(
                    &mut snap.lines[idx],
                    lead,
                    header_end_col,
                    TokenKind::Heading,
                );
                if let Some(cb) = comment_b {
                    let c_col = char_len(&line[..cb]);
                    push_span(&mut snap.lines[idx], c_col, line_len, TokenKind::Comment);
                }
                continue;
            }

            if let Some(eq) = find_toml_assign_eq(line) {
                let eq_col = char_len(&line[..eq]);
                push_span(&mut snap.lines[idx], lead, eq_col, TokenKind::JsonKey);

                let rhs = &line[eq + 1..];
                let comment_rel = find_inline_hash_comment(rhs, false);
                let val_part = match comment_rel {
                    Some(c_off) => &rhs[..c_off],
                    None => rhs,
                };
                let val = val_part.trim();
                let val_end_col = match comment_rel {
                    Some(c_off) => eq_col + 1 + char_len(&rhs[..c_off]),
                    None => line_len,
                };
                if !val.is_empty() {
                    let vkind = if val.starts_with('"') || val.starts_with('\'') {
                        TokenKind::String
                    } else if val == "true" || val == "false" {
                        TokenKind::Boolean
                    } else if is_toml_number(val) {
                        TokenKind::Number
                    } else {
                        TokenKind::Normal
                    };
                    push_span(&mut snap.lines[idx], eq_col + 1, val_end_col, vkind);
                }
                if let Some(c_off) = comment_rel {
                    let c_col = eq_col + 1 + char_len(&rhs[..c_off]);
                    push_span(&mut snap.lines[idx], c_col, line_len, TokenKind::Comment);
                }
                update_toml_bracket_depth(val_part, &mut bracket_depth);
                continue;
            }
        }

        // Multiline array/value lines (e.g. ` "rayon",` inside `Cargo.lock` `dependencies = [...]`)
        scan_toml_array_line(line, &mut snap.lines[idx]);
        update_toml_bracket_depth(line, &mut bracket_depth);
    }

    if let Some(prev) = cur_section_start {
        if last_non_empty > prev {
            snap.folds.push(FoldRegion {
                start_line: prev,
                end_line: last_non_empty,
                kind: FoldKind::Block,
                placeholder: "...".into(),
            });
        }
    }
    snap
}

fn scan_toml_array_line(line: &str, out: &mut std::sync::Arc<Vec<HighlightSpan>>) {
    let mut sc = LineScanner::new(line);
    let mut prev_ident_char = false;

    while let Some(c) = sc.peek() {
        if c == '#' {
            let s = sc.col();
            let e = sc.advance_to_end();
            push_span(out, s, e, TokenKind::Comment);
            break;
        }
        if c == '"' || c == '\'' {
            let esc = if c == '"' { Some('\\') } else { None };
            let (s, e) = sc.eat_quoted(c, esc, false);
            push_span(out, s, e, TokenKind::String);
            prev_ident_char = false;
            continue;
        }
        if !prev_ident_char
            && (c.is_ascii_digit()
                || (matches!(c, '-' | '+') && sc.peek2().is_some_and(|n| n.is_ascii_digit())))
        {
            let start = sc.col();
            let _ = sc.bump();
            let (_, end, _) = sc.eat_while(|ch| {
                ch.is_ascii_hexdigit() || matches!(ch, '.' | '_' | 'x' | 'X' | 'o' | 'b')
            });
            push_span(out, start, end, TokenKind::Number);
            prev_ident_char = true;
            continue;
        }
        if c.is_ascii_alphabetic() && !prev_ident_char {
            let (start, end, word) = sc.eat_while(|ch| ch.is_ascii_alphanumeric() || ch == '_');
            if word == "true" || word == "false" {
                push_span(out, start, end, TokenKind::Boolean);
            }
            prev_ident_char = true;
            continue;
        }
        prev_ident_char = c.is_ascii_alphanumeric() || c == '_';
        let _ = sc.bump();
    }
}

pub(super) fn analyze_ini(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::IniConf, version, lines_vec.len());
    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let line = strip_cr(raw_line);
        let trimmed = line.trim();
        let line_len = char_len(line);
        let lead = line.chars().take_while(|c| c.is_whitespace()).count();
        if trimmed.starts_with('#') || trimmed.starts_with(';') || trimmed.starts_with("//") {
            push_span(&mut snap.lines[idx], lead, line_len, TokenKind::Comment);
        } else if trimmed.starts_with('[') && trimmed.ends_with(']') {
            push_span(&mut snap.lines[idx], lead, line_len, TokenKind::Heading);
        } else if let Some(eq) = line.find('=') {
            let eq_col = char_len(&line[..eq]);
            push_span(&mut snap.lines[idx], lead, eq_col, TokenKind::JsonKey);
            push_span(
                &mut snap.lines[idx],
                eq_col + 1,
                line_len,
                TokenKind::String,
            );
        }
    }
    snap
}
