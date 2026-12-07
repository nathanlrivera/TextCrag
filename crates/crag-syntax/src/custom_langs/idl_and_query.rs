//! Schema, IDL, and query language analyzers: Protocol Buffers, `GraphQL`, and SQL.

use super::scanner::{push_span, LineScanner};
use crate::treesitter_engine::compute_line_starts;
use crag_lang::{AstRange, FoldKind, FoldRegion, LanguageId, SyntaxSnapshot, TokenKind};

/// Protocol Buffers (`.proto`) analyzer with `message`/`service`/`rpc`/`enum` outline & brace folds.
pub(super) fn analyze_protobuf(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let line_starts = compute_line_starts(text);
    let mut snap = SyntaxSnapshot::empty(LanguageId::Protobuf, version, lines_vec.len());
    let mut in_block_comment = false;
    let mut brace_stack: Vec<(usize, usize)> = Vec::new();

    for (idx, &line) in lines_vec.iter().enumerate() {
        let mut sc = LineScanner::new(line);
        while let Some(ch) = sc.peek() {
            if in_block_comment {
                let (s, e) = sc.advance_c_block_comment(&mut in_block_comment);
                push_span(&mut snap.lines[idx], s, e, TokenKind::Comment);
                continue;
            }
            if sc.starts_with("//") {
                let s = sc.col();
                let e = sc.advance_to_end();
                push_span(&mut snap.lines[idx], s, e, TokenKind::Comment);
                break;
            }
            if sc.starts_with("/*") {
                let s = sc.col();
                sc.advance_str("/*");
                in_block_comment = true;
                let (_, e) = sc.advance_c_block_comment(&mut in_block_comment);
                push_span(&mut snap.lines[idx], s, e, TokenKind::Comment);
                continue;
            }
            if ch == '"' || ch == '\'' {
                let (s, e) = sc.eat_quoted(ch, Some('\\'), false);
                push_span(&mut snap.lines[idx], s, e, TokenKind::String);
                continue;
            }
            if ch == '{' {
                brace_stack.push((idx, *line_starts.get(idx).unwrap_or(&0)));
                let _ = sc.bump();
                continue;
            }
            if ch == '}' {
                if let Some((start_l, start_b)) = brace_stack.pop() {
                    if idx > start_l {
                        snap.folds.push(FoldRegion {
                            start_line: start_l,
                            end_line: idx,
                            kind: FoldKind::Block,
                            placeholder: "{...}".into(),
                        });
                        snap.ast_ranges.push(AstRange {
                            start_byte: u32::try_from(start_b).unwrap_or(u32::MAX),
                            end_byte: u32::try_from(
                                *line_starts.get(idx + 1).unwrap_or(&text.len()),
                            )
                            .unwrap_or(u32::MAX),
                        });
                    }
                }
                let _ = sc.bump();
                continue;
            }
            if ch.is_ascii_digit() {
                let (s, e, _) = sc.eat_while(|c| c.is_ascii_digit() || c == '.');
                push_span(&mut snap.lines[idx], s, e, TokenKind::Number);
                continue;
            }
            if ch.is_alphabetic() || ch == '_' {
                let (s, e, word) = sc.eat_while(|c| c.is_alphanumeric() || c == '_');
                let kind = match word {
                    "true" | "false" => TokenKind::Boolean,
                    "syntax" | "edition" | "package" | "import" | "public" | "weak" | "option"
                    | "message" | "service" | "rpc" | "returns" | "stream" | "enum" | "oneof"
                    | "repeated" | "optional" | "required" | "reserved" | "extensions"
                    | "extend" | "to" | "max" | "map" => TokenKind::Keyword,
                    "double" | "float" | "int32" | "int64" | "uint32" | "uint64" | "sint32"
                    | "sint64" | "fixed32" | "fixed64" | "sfixed32" | "sfixed64" | "bool"
                    | "string" | "bytes" => TokenKind::Type,
                    _ if word.chars().next().is_some_and(char::is_uppercase) => TokenKind::Class,
                    _ => TokenKind::Normal,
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

/// `GraphQL` (`.graphql`, `.gql`) analyzer with schema/operation outline, `@directives`, `$vars` & brace folds.
pub(super) fn analyze_graphql(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::GraphQl, version, lines_vec.len());
    let mut brace_stack: Vec<usize> = Vec::new();

    for (idx, &line) in lines_vec.iter().enumerate() {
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
            if ch == '@' || ch == '$' {
                let kind = if ch == '@' {
                    TokenKind::Annotation
                } else {
                    TokenKind::Field
                };
                let s = sc.col();
                let _ = sc.bump();
                let (_, e, _) = sc.eat_while(|c| c.is_alphanumeric() || c == '_');
                push_span(&mut snap.lines[idx], s, e, kind);
                continue;
            }
            if ch == '{' {
                brace_stack.push(idx);
                let _ = sc.bump();
                continue;
            }
            if ch == '}' {
                if let Some(start_l) = brace_stack.pop() {
                    if idx > start_l {
                        snap.folds.push(FoldRegion {
                            start_line: start_l,
                            end_line: idx,
                            kind: FoldKind::Block,
                            placeholder: "{...}".into(),
                        });
                    }
                }
                let _ = sc.bump();
                continue;
            }
            if ch.is_ascii_digit() {
                let (s, e, _) = sc.eat_while(|c| c.is_ascii_digit() || c == '.');
                push_span(&mut snap.lines[idx], s, e, TokenKind::Number);
                continue;
            }
            if ch.is_alphabetic() || ch == '_' {
                let (s, e, word) = sc.eat_while(|c| c.is_alphanumeric() || c == '_');
                let kind = match word {
                    "true" | "false" | "null" => TokenKind::Boolean,
                    "schema" | "type" | "interface" | "union" | "enum" | "input" | "scalar"
                    | "extend" | "implements" | "directive" | "repeatable" | "on" | "query"
                    | "mutation" | "subscription" | "fragment" => TokenKind::Keyword,
                    "ID" | "String" | "Int" | "Float" | "Boolean" => TokenKind::Type,
                    _ if word.chars().next().is_some_and(char::is_uppercase) => TokenKind::Class,
                    _ => TokenKind::Normal,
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

/// Dialect-tolerant SQL highlighter, statement outline & block folder (Postgres, T-SQL, `MySQL`, `SQLite`).
pub(super) fn analyze_sql(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let mut snap = SyntaxSnapshot::empty(LanguageId::Sql, version, lines_vec.len());
    let mut in_block_comment = false;
    let mut block_stack: Vec<usize> = Vec::new();
    let mut upper_buf = [0u8; 16];

    for (line_idx, &line) in lines_vec.iter().enumerate() {
        let mut sc = LineScanner::new(line);
        while let Some(ch) = sc.peek() {
            if in_block_comment {
                let (s, e) = sc.advance_c_block_comment(&mut in_block_comment);
                push_span(&mut snap.lines[line_idx], s, e, TokenKind::Comment);
                continue;
            }
            if sc.starts_with("--") {
                let s = sc.col();
                let e = sc.advance_to_end();
                push_span(&mut snap.lines[line_idx], s, e, TokenKind::Comment);
                break;
            }
            if sc.starts_with("/*") {
                let s = sc.col();
                sc.advance_str("/*");
                in_block_comment = true;
                let (_, e) = sc.advance_c_block_comment(&mut in_block_comment);
                push_span(&mut snap.lines[line_idx], s, e, TokenKind::Comment);
                continue;
            }
            if ch == '\'' || ch == '"' {
                let (s, e) = sc.eat_quoted(ch, None, true);
                let kind = if ch == '\'' {
                    TokenKind::String
                } else {
                    TokenKind::Field
                };
                push_span(&mut snap.lines[line_idx], s, e, kind);
                continue;
            }
            if ch.is_ascii_digit() {
                let (s, e, _) = sc.eat_while(|c| c.is_ascii_digit() || c == '.');
                push_span(&mut snap.lines[line_idx], s, e, TokenKind::Number);
                continue;
            }
            if ch.is_alphabetic() || ch == '_' {
                let (s, e, word) = sc.eat_while(|c| c.is_alphanumeric() || c == '_');
                if word.is_ascii() && word.len() <= upper_buf.len() {
                    for (dst, &src) in upper_buf.iter_mut().zip(word.as_bytes()) {
                        *dst = src.to_ascii_uppercase();
                    }
                    let up = std::str::from_utf8(&upper_buf[..word.len()]).unwrap_or("");
                    if up == "BEGIN" || up == "CASE" {
                        block_stack.push(line_idx);
                    } else if up == "END" {
                        if let Some(sl) = block_stack.pop() {
                            if line_idx > sl {
                                snap.folds.push(FoldRegion {
                                    start_line: sl,
                                    end_line: line_idx,
                                    kind: FoldKind::Block,
                                    placeholder: "... END".into(),
                                });
                            }
                        }
                    }
                    if is_sql_keyword(up) {
                        push_span(&mut snap.lines[line_idx], s, e, TokenKind::Keyword);
                    } else if is_sql_function(up) {
                        push_span(&mut snap.lines[line_idx], s, e, TokenKind::FunctionDecl);
                    }
                }
                continue;
            }
            let _ = sc.bump();
        }
    }
    snap
}

fn is_sql_keyword(w: &str) -> bool {
    matches!(
        w,
        "SELECT"
            | "FROM"
            | "WHERE"
            | "JOIN"
            | "INNER"
            | "LEFT"
            | "RIGHT"
            | "FULL"
            | "OUTER"
            | "CROSS"
            | "ON"
            | "AS"
            | "AND"
            | "OR"
            | "NOT"
            | "IN"
            | "IS"
            | "NULL"
            | "TRUE"
            | "FALSE"
            | "GROUP"
            | "BY"
            | "HAVING"
            | "ORDER"
            | "ASC"
            | "DESC"
            | "LIMIT"
            | "OFFSET"
            | "INSERT"
            | "INTO"
            | "VALUES"
            | "UPDATE"
            | "SET"
            | "DELETE"
            | "CREATE"
            | "TABLE"
            | "VIEW"
            | "INDEX"
            | "DROP"
            | "ALTER"
            | "ADD"
            | "COLUMN"
            | "PRIMARY"
            | "KEY"
            | "FOREIGN"
            | "REFERENCES"
            | "UNIQUE"
            | "DEFAULT"
            | "CONSTRAINT"
            | "WITH"
            | "UNION"
            | "ALL"
            | "DISTINCT"
            | "CASE"
            | "WHEN"
            | "THEN"
            | "ELSE"
            | "END"
            | "BEGIN"
            | "COMMIT"
            | "ROLLBACK"
            | "TRANSACTION"
            | "EXISTS"
            | "BETWEEN"
            | "LIKE"
            | "ILIKE"
            | "CAST"
            | "INT"
            | "INTEGER"
            | "BIGINT"
            | "VARCHAR"
            | "TEXT"
            | "BOOLEAN"
            | "TIMESTAMP"
            | "DATE"
            | "NUMERIC"
            | "DECIMAL"
            | "FLOAT"
            | "JSON"
            | "JSONB"
            | "UUID"
    )
}

fn is_sql_function(w: &str) -> bool {
    matches!(
        w,
        "COUNT"
            | "SUM"
            | "AVG"
            | "MIN"
            | "MAX"
            | "COALESCE"
            | "NULLIF"
            | "NOW"
            | "LOWER"
            | "UPPER"
            | "SUBSTRING"
            | "CONCAT"
            | "TRIM"
            | "ROW_NUMBER"
            | "RANK"
            | "DENSE_RANK"
    )
}
