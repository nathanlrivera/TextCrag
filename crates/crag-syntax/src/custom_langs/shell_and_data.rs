//! Shell, diff, tabular, and log analyzers: `PowerShell`, Diff/Patch, CSV/TSV, and `PlainLog`.

use super::scanner::{char_len, push_span, strip_cr, LineScanner};
use crag_lang::{FoldKind, FoldRegion, LanguageId, SyntaxSnapshot, TokenKind};

fn is_powershell_keyword(word: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "function", "param", "if", "elseif", "else", "foreach", "for", "while", "switch", "try",
        "catch", "finally", "return", "throw", "class", "begin", "process", "end",
    ];
    KEYWORDS.iter().any(|kw| word.eq_ignore_ascii_case(kw))
}

pub(super) fn analyze_powershell(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::PowerShell, version, lines_vec.len());

    for (idx, &line) in lines_vec.iter().enumerate() {
        let mut sc = LineScanner::new(line);
        while let Some(ch) = sc.peek() {
            if ch == '#' {
                let s = sc.col();
                let e = sc.advance_to_end();
                push_span(&mut snap.lines[idx], s, e, TokenKind::Comment);
                break;
            }
            if ch == '$' {
                let s = sc.col();
                let _ = sc.bump();
                let (_, e, _) = sc.eat_while(|c| c.is_alphanumeric() || c == '_' || c == ':');
                push_span(&mut snap.lines[idx], s, e, TokenKind::Field);
                continue;
            }
            if ch == '"' || ch == '\'' {
                let (s, e) = sc.eat_quoted(ch, Some('`'), false);
                push_span(&mut snap.lines[idx], s, e, TokenKind::String);
                continue;
            }
            if ch.is_alphabetic() {
                let (s, e, word) = sc.eat_while(|c| c.is_alphanumeric() || c == '-' || c == '_');
                if is_powershell_keyword(word) {
                    push_span(&mut snap.lines[idx], s, e, TokenKind::Keyword);
                } else if word.contains('-') {
                    push_span(&mut snap.lines[idx], s, e, TokenKind::FunctionDecl);
                }
                continue;
            }
            let _ = sc.bump();
        }
    }
    snap
}

/// Unified Diff / Patch (`.diff`, `.patch`) analyzer with per-file outline, foldable sections & hunk highlights.
pub(super) fn analyze_diff_patch(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::DiffPatch, version, lines_vec.len());
    let mut cur_file_start: Option<usize> = None;

    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let line = strip_cr(raw_line);
        let len = char_len(line);
        if len == 0 {
            continue;
        }
        if line.starts_with("diff --git ") || line.starts_with("Index: ") {
            if let Some(prev) = cur_file_start {
                if idx > prev + 1 {
                    snap.folds.push(FoldRegion {
                        start_line: prev,
                        end_line: idx - 1,
                        kind: FoldKind::Block,
                        placeholder: "...".into(),
                    });
                }
            }
            cur_file_start = Some(idx);
            push_span(&mut snap.lines[idx], 0, len, TokenKind::Heading);
        } else if line.starts_with("@@") {
            push_span(&mut snap.lines[idx], 0, len, TokenKind::Annotation);
        } else if line.starts_with("+++") || line.starts_with("---") || line.starts_with("index ") {
            push_span(&mut snap.lines[idx], 0, len, TokenKind::Keyword);
        } else if line.starts_with('+') {
            push_span(&mut snap.lines[idx], 0, len, TokenKind::String);
        } else if line.starts_with('-') {
            push_span(&mut snap.lines[idx], 0, len, TokenKind::Error);
        }
    }
    if let Some(prev) = cur_file_start {
        let last = lines_vec.len().saturating_sub(1);
        if last > prev {
            snap.folds.push(FoldRegion {
                start_line: prev,
                end_line: last,
                kind: FoldKind::Block,
                placeholder: "...".into(),
            });
        }
    }
    snap
}

pub(super) fn analyze_csv(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::Csv, version, lines_vec.len());
    let first = strip_cr(lines_vec.first().copied().unwrap_or(""));
    let delim = if first.matches('\t').count() > first.matches(',').count() {
        '\t'
    } else if first.matches('|').count() > first.matches(',').count() {
        '|'
    } else {
        ','
    };
    let palette = [
        TokenKind::CsvCol0,
        TokenKind::CsvCol1,
        TokenKind::CsvCol2,
        TokenKind::CsvCol3,
        TokenKind::CsvCol4,
        TokenKind::CsvCol5,
    ];

    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let mut sc = LineScanner::new(raw_line);
        let mut col_num = 0usize;
        let mut in_quotes = false;
        let mut start = 0usize;

        while let Some(ch) = sc.peek() {
            let cur_col = sc.col();
            let _ = sc.bump();
            if ch == '"' {
                in_quotes = !in_quotes;
            } else if ch == delim && !in_quotes {
                push_span(
                    &mut snap.lines[idx],
                    start,
                    cur_col,
                    palette[col_num % palette.len()],
                );
                col_num += 1;
                start = cur_col + 1;
            }
        }
        let end_col = sc.col();
        push_span(
            &mut snap.lines[idx],
            start,
            end_col,
            palette[col_num % palette.len()],
        );
    }
    snap
}

fn contains_ascii_icase(haystack: &str, needle_upper: &[u8]) -> bool {
    haystack
        .as_bytes()
        .windows(needle_upper.len())
        .any(|w| w.eq_ignore_ascii_case(needle_upper))
}

pub(super) fn analyze_log(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::PlainLog, version, lines_vec.len());
    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let line = strip_cr(raw_line);
        let len = char_len(line);
        if len == 0 {
            continue;
        }
        if contains_ascii_icase(line, b"ERROR")
            || contains_ascii_icase(line, b"FATAL")
            || contains_ascii_icase(line, b"PANIC")
            || contains_ascii_icase(line, b"CRITICAL")
        {
            push_span(&mut snap.lines[idx], 0, len, TokenKind::Error);
        } else if contains_ascii_icase(line, b"WARN") {
            push_span(&mut snap.lines[idx], 0, len, TokenKind::LogWarn);
        } else if contains_ascii_icase(line, b"INFO") {
            push_span(&mut snap.lines[idx], 0, len, TokenKind::LogInfo);
        }
    }
    snap
}
