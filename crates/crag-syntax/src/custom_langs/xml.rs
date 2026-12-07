//! XML / SVG / `.csproj` / `.config` structural analyzer with CDATA, tag matching,
//! accurate byte-range AST tracking, and folding.

use super::scanner::{push_span, LineScanner};
use crate::treesitter_engine::compute_line_starts;
use crag_lang::{AstRange, FoldKind, FoldRegion, LanguageId, SyntaxSnapshot, TokenKind};

pub(super) fn analyze_xml(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let line_starts = compute_line_starts(text);
    let mut snap = SyntaxSnapshot::empty(LanguageId::Xml, version, lines_vec.len());

    #[derive(Clone)]
    struct OpenTag {
        name: String,
        line: usize,
        start_byte: usize,
    }
    let mut tag_stack: Vec<OpenTag> = Vec::new();
    let mut in_comment = false;
    let mut in_cdata = false;

    for (line_idx, &line) in lines_vec.iter().enumerate() {
        let mut sc = LineScanner::new(line);
        let line_b = line_starts[line_idx];

        while !sc.is_eof() {
            if in_comment {
                let (s, e, closed) = sc.eat_until_delimiter("-->");
                if closed {
                    in_comment = false;
                }
                push_span(&mut snap.lines[line_idx], s, e, TokenKind::Comment);
                continue;
            }
            if in_cdata {
                let (s, e, closed) = sc.eat_until_delimiter("]]>");
                if closed {
                    in_cdata = false;
                }
                push_span(&mut snap.lines[line_idx], s, e, TokenKind::String);
                continue;
            }

            if sc.peek() == Some('<') {
                // Comment `<!-- ... -->`
                if sc.starts_with("<!--") {
                    let s = sc.col();
                    sc.advance_str("<!--");
                    in_comment = true;
                    let (_, e, closed) = sc.eat_until_delimiter("-->");
                    if closed {
                        in_comment = false;
                    }
                    push_span(&mut snap.lines[line_idx], s, e, TokenKind::Comment);
                    continue;
                }

                // CDATA `<![CDATA[ ... ]]>`
                if sc.starts_with("<![CDATA[") {
                    let s = sc.col();
                    sc.advance_str("<![CDATA[");
                    in_cdata = true;
                    let (_, e, closed) = sc.eat_until_delimiter("]]>");
                    if closed {
                        in_cdata = false;
                    }
                    push_span(&mut snap.lines[line_idx], s, e, TokenKind::String);
                    continue;
                }

                // Processing instruction `<?xml ... ?>` or `<!DOCTYPE ...>`
                if matches!(sc.peek2(), Some('?' | '!')) {
                    let s = sc.col();
                    let (_, e, _) = sc.eat_until_delimiter(">");
                    push_span(&mut snap.lines[line_idx], s, e, TokenKind::Annotation);
                    continue;
                }

                // Regular opening or closing tag
                let tag_start_col = sc.col();
                let tag_start_byte = line_b + sc.byte_pos();
                let _ = sc.bump(); // '<'
                let is_closing = sc.peek() == Some('/');
                if is_closing {
                    let _ = sc.bump();
                }
                let (_, name_end_col, tag_name) =
                    sc.eat_while(|c| !c.is_whitespace() && c != '>' && c != '/');
                push_span(
                    &mut snap.lines[line_idx],
                    tag_start_col,
                    name_end_col,
                    TokenKind::Tag,
                );

                // Parse attributes until `>`
                let mut self_closing = false;
                while let Some(ch) = sc.peek() {
                    if ch == '>' {
                        break;
                    }
                    if sc.starts_with("/>") {
                        self_closing = true;
                        let s = sc.col();
                        sc.advance_str("/>");
                        push_span(&mut snap.lines[line_idx], s, sc.col(), TokenKind::Tag);
                        break;
                    }
                    if ch == '"' || ch == '\'' {
                        let (s, e) = sc.eat_quoted(ch, None, false);
                        push_span(&mut snap.lines[line_idx], s, e, TokenKind::String);
                    } else if ch.is_alphabetic() || ch == '_' || ch == ':' {
                        let (s, e, _) = sc.eat_while(|c| {
                            c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.')
                        });
                        push_span(&mut snap.lines[line_idx], s, e, TokenKind::Attribute);
                    } else {
                        let _ = sc.bump();
                    }
                }
                if !self_closing && sc.peek() == Some('>') {
                    let s = sc.col();
                    let _ = sc.bump();
                    push_span(&mut snap.lines[line_idx], s, sc.col(), TokenKind::Tag);
                }

                if !tag_name.is_empty() && !self_closing {
                    if is_closing {
                        // Match nearest open tag of the same name without orphaning outer tags
                        // on a stray/mismatched close tag.
                        if let Some(match_idx) = tag_stack.iter().rposition(|o| o.name == tag_name)
                        {
                            let open = tag_stack.remove(match_idx);
                            tag_stack.truncate(match_idx);
                            if line_idx > open.line {
                                snap.folds.push(FoldRegion {
                                    start_line: open.line,
                                    end_line: line_idx,
                                    kind: FoldKind::Block,
                                    placeholder: format!("<{}...>", open.name),
                                });
                            }
                            let end_b = (line_b + sc.byte_pos()).min(text.len());
                            snap.ast_ranges.push(AstRange {
                                start_byte: u32::try_from(open.start_byte).unwrap_or(u32::MAX),
                                end_byte: u32::try_from(end_b).unwrap_or(u32::MAX),
                            });
                        }
                    } else {
                        tag_stack.push(OpenTag {
                            name: tag_name.to_string(),
                            line: line_idx,
                            start_byte: tag_start_byte,
                        });
                    }
                }
                continue;
            }
            let _ = sc.bump();
        }
    }

    snap
}
