//! Build and container script analyzers: `CMake`, Makefile, Dockerfile, and Windows Batch/CMD.

use super::scanner::{char_len, push_span, strip_cr, LineScanner};
use crag_lang::{FoldKind, FoldRegion, LanguageId, SyntaxSnapshot, TokenKind};

/// Extracts the leading command name of a `CMake` invocation line (allowing optional spaces
/// before `(`, e.g. `if (COND)` or `endif()`).
fn cmake_leading_command(trimmed: &str) -> Option<&str> {
    let cmd_end = trimmed
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(trimmed.len());
    if cmd_end == 0 {
        return None;
    }
    let after = trimmed[cmd_end..].trim_start_matches([' ', '\t']);
    after.starts_with('(').then_some(&trimmed[..cmd_end])
}

/// `CMake` (`CMakeLists.txt`, `.cmake`) structural analyzer with block folds, `${VAR}` expansion & outline.
pub(super) fn analyze_cmake(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::CMake, version, lines_vec.len());
    let mut block_stack: Vec<usize> = Vec::new();

    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let line = strip_cr(raw_line);
        let trimmed = line.trim();

        if let Some(cmd) = cmake_leading_command(trimmed) {
            if cmd.eq_ignore_ascii_case("if")
                || cmd.eq_ignore_ascii_case("foreach")
                || cmd.eq_ignore_ascii_case("while")
                || cmd.eq_ignore_ascii_case("function")
                || cmd.eq_ignore_ascii_case("macro")
            {
                block_stack.push(idx);
            } else if cmd.eq_ignore_ascii_case("endif")
                || cmd.eq_ignore_ascii_case("endforeach")
                || cmd.eq_ignore_ascii_case("endwhile")
                || cmd.eq_ignore_ascii_case("endfunction")
                || cmd.eq_ignore_ascii_case("endmacro")
            {
                if let Some(start_l) = block_stack.pop() {
                    if idx > start_l {
                        snap.folds.push(FoldRegion {
                            start_line: start_l,
                            end_line: idx,
                            kind: FoldKind::Block,
                            placeholder: "...".into(),
                        });
                    }
                }
            }
        }

        let mut sc = LineScanner::new(line);
        while let Some(ch) = sc.peek() {
            if ch == '#' {
                let s = sc.col();
                let e = sc.advance_to_end();
                push_span(&mut snap.lines[idx], s, e, TokenKind::Comment);
                break;
            }
            if ch == '"' {
                let (s, e) = sc.eat_quoted('"', Some('\\'), false);
                push_span(&mut snap.lines[idx], s, e, TokenKind::String);
                continue;
            }
            if sc.starts_with("${") {
                let s = sc.col();
                sc.advance_str("${");
                let (_, e, _) = sc.eat_until_delimiter("}");
                push_span(&mut snap.lines[idx], s, e, TokenKind::Field);
                continue;
            }
            if ch.is_alphabetic() || ch == '_' {
                let (s, e, word) = sc.eat_while(|c| c.is_alphanumeric() || c == '_');
                let followed_by_paren = sc.rest().trim_start_matches([' ', '\t']).starts_with('(');
                let kind = if followed_by_paren {
                    TokenKind::Keyword
                } else if matches!(
                    word,
                    "PUBLIC"
                        | "PRIVATE"
                        | "INTERFACE"
                        | "REQUIRED"
                        | "STATIC"
                        | "SHARED"
                        | "OBJECT"
                        | "IMPORTED"
                        | "CACHE"
                        | "FORCE"
                        | "PARENT_SCOPE"
                        | "AND"
                        | "OR"
                        | "NOT"
                        | "STREQUAL"
                        | "MATCHES"
                        | "TARGET"
                        | "ON"
                        | "OFF"
                        | "TRUE"
                        | "FALSE"
                ) {
                    TokenKind::Constant
                } else if word.eq_ignore_ascii_case("if")
                    || word.eq_ignore_ascii_case("else")
                    || word.eq_ignore_ascii_case("elseif")
                    || word.eq_ignore_ascii_case("endif")
                {
                    TokenKind::Keyword
                } else {
                    TokenKind::Normal
                };
                if kind != TokenKind::Normal {
                    push_span(&mut snap.lines[idx], s, e, kind);
                }
                continue;
            }
            let _ = sc.bump();
        }
    }
    snap
}

/// Finds the first unquoted `:` and `=` before any `#` comment on a Makefile line.
fn find_makefile_lhs_ops(line: &str) -> (Option<usize>, Option<usize>) {
    let bytes = line.as_bytes();
    let mut colon = None;
    let mut eq = None;
    let mut i = 0;
    let mut quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'#' => break,
            b'"' | b'\'' => quote = Some(b),
            b':' if colon.is_none() => colon = Some(i),
            b'=' if eq.is_none() => eq = Some(i),
            _ => {}
        }
        i += 1;
    }
    (colon, eq)
}

/// Makefile / Justfile analyzer with target outline, variable assignments & `$(VAR)` highlighting.
pub(super) fn analyze_makefile(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::Makefile, version, lines_vec.len());

    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let line = strip_cr(raw_line);
        let trimmed = line.trim();
        let line_len = char_len(line);
        let lead = line.chars().take_while(|c| c.is_whitespace()).count();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') {
            push_span(&mut snap.lines[idx], lead, line_len, TokenKind::Comment);
            continue;
        }

        let mut sc = LineScanner::new(line);
        let is_recipe = line.starts_with('\t') || line.starts_with("    ");
        if !is_recipe {
            let (colon, eq) = find_makefile_lhs_ops(line);
            let is_var_assign = match (colon, eq) {
                (None, Some(_)) => true,
                (Some(c), Some(e)) => {
                    e < c || c + 1 == e || (c + 2 == e && line.as_bytes()[c + 1] == b':')
                }
                _ => false,
            };

            if is_var_assign {
                if let Some(eq_b) = eq {
                    let lhs = line[..eq_b].trim_end_matches(['?', '+', ':', '!']);
                    let lhs_end_col = char_len(lhs);
                    push_span(&mut snap.lines[idx], lead, lhs_end_col, TokenKind::Field);
                    sc.advance_to_byte(eq_b + 1);
                }
            } else if let Some(colon_b) = colon {
                let target = line[..colon_b].trim();
                let col_end = char_len(&line[..colon_b]);
                if !target.is_empty() {
                    let tok = if target.starts_with('.') {
                        TokenKind::Annotation
                    } else {
                        TokenKind::FunctionDecl
                    };
                    push_span(&mut snap.lines[idx], lead, col_end, tok);
                    sc.advance_to_byte(colon_b + 1);
                }
            }
        }

        while let Some(ch) = sc.peek() {
            if ch == '#' {
                let s = sc.col();
                let e = sc.advance_to_end();
                push_span(&mut snap.lines[idx], s, e, TokenKind::Comment);
                break;
            }
            if ch == '"' || ch == '\'' {
                let (s, e) = sc.eat_quoted(ch, None, false);
                push_span(&mut snap.lines[idx], s, e, TokenKind::String);
                continue;
            }
            if ch == '$' && sc.peek2().is_some() {
                let s = sc.col();
                let _ = sc.bump(); // '$'
                match sc.peek() {
                    Some('(') => {
                        let _ = sc.bump();
                        let _ = sc.eat_until_delimiter(")");
                    }
                    Some('{') => {
                        let _ = sc.bump();
                        let _ = sc.eat_until_delimiter("}");
                    }
                    _ => {
                        let _ = sc.bump();
                    }
                }
                push_span(&mut snap.lines[idx], s, sc.col(), TokenKind::Constant);
                continue;
            }
            let _ = sc.bump();
        }
    }
    snap
}

fn is_dockerfile_instruction(word: &str) -> bool {
    const INSTRUCTIONS: &[&str] = &[
        "FROM",
        "RUN",
        "CMD",
        "LABEL",
        "MAINTAINER",
        "EXPOSE",
        "ENV",
        "ADD",
        "COPY",
        "ENTRYPOINT",
        "VOLUME",
        "USER",
        "WORKDIR",
        "ARG",
        "ONBUILD",
        "STOPSIGNAL",
        "HEALTHCHECK",
        "SHELL",
    ];
    INSTRUCTIONS.iter().any(|kw| word.eq_ignore_ascii_case(kw))
}

/// Dockerfile / Containerfile analyzer with instruction keywords, stage outline, flags & `$VAR`.
pub(super) fn analyze_dockerfile(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::Dockerfile, version, lines_vec.len());

    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let line = strip_cr(raw_line);
        let trimmed = line.trim();
        let line_len = char_len(line);
        let lead = line.chars().take_while(|c| c.is_whitespace()).count();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') {
            push_span(&mut snap.lines[idx], lead, line_len, TokenKind::Comment);
            continue;
        }

        let mut sc = LineScanner::new(line);
        let _ = sc.eat_while(char::is_whitespace);
        let (kw_start, kw_end, first_word) = sc.eat_while(|c| !c.is_whitespace());
        if is_dockerfile_instruction(first_word) {
            push_span(&mut snap.lines[idx], kw_start, kw_end, TokenKind::Keyword);
        }

        while let Some(ch) = sc.peek() {
            if ch == '"' || ch == '\'' {
                let (s, e) = sc.eat_quoted(ch, Some('\\'), false);
                push_span(&mut snap.lines[idx], s, e, TokenKind::String);
                continue;
            }
            if ch == '$' && sc.peek2().is_some() {
                let s = sc.col();
                let _ = sc.bump(); // '$'
                if sc.peek() == Some('{') {
                    let _ = sc.bump();
                    let _ = sc.eat_until_delimiter("}");
                } else {
                    let _ = sc.eat_while(|c| c.is_alphanumeric() || c == '_');
                }
                push_span(&mut snap.lines[idx], s, sc.col(), TokenKind::Field);
                continue;
            }
            if sc.starts_with("--") {
                let (s, e, _) = sc.eat_while(|c| !c.is_whitespace() && c != '=');
                push_span(&mut snap.lines[idx], s, e, TokenKind::Annotation);
                continue;
            }
            if ch.is_alphabetic() {
                let (s, e, word) = sc.eat_while(|c| c.is_alphanumeric() || c == '_');
                if word.eq_ignore_ascii_case("AS") {
                    push_span(&mut snap.lines[idx], s, e, TokenKind::Keyword);
                }
                continue;
            }
            let _ = sc.bump();
        }
    }
    snap
}

fn is_batch_keyword(word: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "ECHO",
        "OFF",
        "ON",
        "SET",
        "SETLOCAL",
        "ENDLOCAL",
        "IF",
        "ELSE",
        "FOR",
        "IN",
        "DO",
        "CALL",
        "GOTO",
        "EXIT",
        "EXIST",
        "NOT",
        "DEFINED",
        "ERRORLEVEL",
        "EQU",
        "NEQ",
        "LSS",
        "LEQ",
        "GTR",
        "GEQ",
        "CD",
        "PUSHD",
        "POPD",
        "MKDIR",
        "RMDIR",
        "COPY",
        "MOVE",
        "DEL",
        "START",
        "PAUSE",
        "TITLE",
        "SHIFT",
    ];
    KEYWORDS.iter().any(|kw| word.eq_ignore_ascii_case(kw))
}

/// Windows Batch / CMD (`.bat`, `.cmd`) analyzer with `REM`/`::` comments, `:labels`, `%VAR%` & keywords.
pub(super) fn analyze_batch(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::Batch, version, lines_vec.len());

    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let line = strip_cr(raw_line);
        let trimmed = line.trim();
        let line_len = char_len(line);
        let lead = line.chars().take_while(|c| c.is_whitespace()).count();
        if trimmed.is_empty() {
            continue;
        }
        let is_rem = trimmed.len() >= 3
            && trimmed.is_char_boundary(3)
            && trimmed[..3].eq_ignore_ascii_case("REM")
            && (trimmed.len() == 3
                || trimmed.as_bytes()[3] == b' '
                || trimmed.as_bytes()[3] == b'\t');
        if trimmed.starts_with("::") || is_rem {
            push_span(&mut snap.lines[idx], lead, line_len, TokenKind::Comment);
            continue;
        }
        if trimmed.starts_with(':') {
            push_span(
                &mut snap.lines[idx],
                lead,
                line_len,
                TokenKind::FunctionDecl,
            );
            continue;
        }

        let mut sc = LineScanner::new(line);
        while let Some(ch) = sc.peek() {
            if ch == '"' {
                let (s, e) = sc.eat_quoted('"', None, false);
                push_span(&mut snap.lines[idx], s, e, TokenKind::String);
                continue;
            }
            if ch == '%' || ch == '!' {
                let delim = ch;
                let s = sc.col();
                let _ = sc.bump();
                if delim == '%'
                    && sc
                        .peek()
                        .is_some_and(|n| n == '~' || n.is_ascii_digit() || n == '%')
                {
                    let _ = sc.eat_while(|c| !c.is_whitespace() && c != '"');
                } else {
                    let _ = sc.eat_while(|c| c != delim && !c.is_whitespace());
                    if sc.peek() == Some(delim) {
                        let _ = sc.bump();
                    }
                }
                if sc.col() > s + 1 {
                    push_span(&mut snap.lines[idx], s, sc.col(), TokenKind::Field);
                }
                continue;
            }
            if ch.is_alphabetic() || ch == '@' {
                let s = sc.col();
                if ch == '@' {
                    let _ = sc.bump();
                }
                let (_, e, word) = sc.eat_while(|c| c.is_alphanumeric() || c == '_');
                if is_batch_keyword(word) {
                    push_span(&mut snap.lines[idx], s, e, TokenKind::Keyword);
                }
                continue;
            }
            let _ = sc.bump();
        }
    }
    snap
}
