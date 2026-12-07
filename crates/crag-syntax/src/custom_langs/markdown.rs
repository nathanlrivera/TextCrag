//! Markdown analyzer with nested heading folding, inline formatting, and fenced code injection.

use super::analyze_custom;
use super::scanner::{char_len, push_span, strip_cr, LineScanner};
use crate::treesitter_engine::analyze_with_tree_sitter;
use crag_lang::{FoldKind, FoldRegion, LanguageId, SyntaxSnapshot, TokenKind};

struct ActiveFence<'a> {
    start_line: usize,
    fence_char: char,
    fence_len: usize,
    lang_tag: &'a str,
    body: Vec<&'a str>,
}

fn parse_opening_fence(trimmed: &str) -> Option<(char, usize, &str)> {
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == ch).count();
    if count < 3 {
        return None;
    }
    let info = trimmed[count..].trim();
    // Backtick fence info strings cannot contain backticks (CommonMark)
    if ch == '`' && info.contains('`') {
        return None;
    }
    let lang_tag = info
        .split([',', ' ', '\t', '{'])
        .next()
        .unwrap_or("")
        .trim();
    Some((ch, count, lang_tag))
}

fn is_closing_fence(trimmed: &str, fence_char: char, min_len: usize) -> bool {
    let count = trimmed.chars().take_while(|&c| c == fence_char).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

pub(super) fn analyze_markdown(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::Markdown, version, lines_vec.len());

    let mut heading_stack: Vec<(usize, usize)> = Vec::new();
    let mut fence: Option<ActiveFence<'_>> = None;

    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let line = strip_cr(raw_line);
        let trimmed = line.trim_start();
        let line_len = char_len(line);

        if let Some(ref mut active) = fence {
            if is_closing_fence(trimmed, active.fence_char, active.fence_len) {
                push_span(&mut snap.lines[idx], 0, line_len, TokenKind::Annotation);
                // Language injection (guard against Markdown self-recursion)
                let inner_lang = LanguageId::from_fence_tag(active.lang_tag)
                    .filter(|&l| l != LanguageId::Markdown);
                if let Some(il) = inner_lang {
                    let inner_text = active.body.join("\n");
                    let inner_snap = analyze_with_tree_sitter(il, &inner_text, version)
                        .unwrap_or_else(|| analyze_custom(il, &inner_text, version));
                    for (off, spans) in inner_snap.lines.into_iter().enumerate() {
                        let target_line = active.start_line + 1 + off;
                        if target_line < idx && target_line < snap.lines.len() {
                            snap.lines[target_line] = spans;
                        }
                    }
                }
                if idx > active.start_line {
                    snap.folds.push(FoldRegion {
                        start_line: active.start_line,
                        end_line: idx,
                        kind: FoldKind::Block,
                        placeholder: format!("```{} ...```", active.lang_tag),
                    });
                }
                fence = None;
            } else {
                active.body.push(line);
                push_span(&mut snap.lines[idx], 0, line_len, TokenKind::String);
            }
            continue;
        }

        if let Some((fence_char, fence_len, lang_tag)) = parse_opening_fence(trimmed) {
            push_span(&mut snap.lines[idx], 0, line_len, TokenKind::Annotation);
            fence = Some(ActiveFence {
                start_line: idx,
                fence_char,
                fence_len,
                lang_tag,
                body: Vec::new(),
            });
            continue;
        }

        // Headings `#`..`######`
        if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|c| *c == '#').count().min(6);
            if trimmed.chars().nth(level) == Some(' ') {
                while let Some(&(prev_lvl, start_l)) = heading_stack.last() {
                    if prev_lvl >= level {
                        heading_stack.pop();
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
                heading_stack.push((level, idx));
                push_span(&mut snap.lines[idx], 0, line_len, TokenKind::Heading);
                continue;
            }
        }

        // Blockquotes
        if trimmed.starts_with('>') {
            push_span(&mut snap.lines[idx], 0, line_len, TokenKind::DocComment);
            continue;
        }

        // Inline code and bold
        let mut sc = LineScanner::new(line);
        while let Some(ch) = sc.peek() {
            if ch == '`' {
                let (s, e) = sc.eat_quoted('`', None, false);
                push_span(&mut snap.lines[idx], s, e, TokenKind::String);
                continue;
            }
            if sc.starts_with("**") {
                let s = sc.col();
                sc.advance_str("**");
                let (_, e, _) = sc.eat_until_delimiter("**");
                push_span(&mut snap.lines[idx], s, e, TokenKind::Keyword);
                continue;
            }
            let _ = sc.bump();
        }
    }

    let last_line = lines_vec.len().saturating_sub(1);
    for (_, start_l) in heading_stack {
        if last_line > start_l {
            snap.folds.push(FoldRegion {
                start_line: start_l,
                end_line: last_line,
                kind: FoldKind::Block,
                placeholder: "...".into(),
            });
        }
    }
    snap
}
