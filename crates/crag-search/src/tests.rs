use super::*;
use crag_core::{BufferId, CaretSet, TextBuffer};
use crag_lang::{HighlightSpan, LanguageId, SyntaxSnapshot, TokenKind};
use std::collections::{HashMap, HashSet};

/// Lightweight Rust-like lexical scanner (`//`, `/* */`, `"..."`) for unit testing
/// `crag-search` lexical context filters without pulling in Tree-sitter / `crag-syntax`.
pub(crate) fn mock_analyze_document(lang: LanguageId, text: &str, version: u64) -> SyntaxSnapshot {
    let mut snap = SyntaxSnapshot {
        language: lang,
        buffer_version: version,
        snapshot_id: SyntaxSnapshot::next_snapshot_id(),
        is_analyzed: true,
        lines: Vec::new(),
        folds: Vec::new(),
        ast_ranges: Vec::new(),
    };
    let mut in_block_comment = false;
    let mut in_string = false;
    for line in text.split('\n') {
        let chars: Vec<char> = line.chars().collect();
        let mut spans = Vec::new();
        let mut i = 0usize;
        while i < chars.len() {
            if in_block_comment {
                let start = i;
                while i < chars.len() {
                    if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                        i += 2;
                        in_block_comment = false;
                        break;
                    }
                    i += 1;
                }
                spans.push(HighlightSpan {
                    start_col: start,
                    end_col: i,
                    kind: TokenKind::Comment,
                });
                continue;
            }
            if in_string {
                let start = i;
                while i < chars.len() {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 2;
                        continue;
                    }
                    if chars[i] == '"' {
                        i += 1;
                        in_string = false;
                        break;
                    }
                    i += 1;
                }
                spans.push(HighlightSpan {
                    start_col: start,
                    end_col: i,
                    kind: TokenKind::String,
                });
                continue;
            }
            if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
                spans.push(HighlightSpan {
                    start_col: i,
                    end_col: chars.len(),
                    kind: TokenKind::Comment,
                });
                break;
            }
            if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                let start = i;
                i += 2;
                in_block_comment = true;
                while i < chars.len() {
                    if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                        i += 2;
                        in_block_comment = false;
                        break;
                    }
                    i += 1;
                }
                spans.push(HighlightSpan {
                    start_col: start,
                    end_col: i,
                    kind: TokenKind::Comment,
                });
                continue;
            }
            if chars[i] == '"' {
                let start = i;
                i += 1;
                in_string = true;
                while i < chars.len() {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 2;
                        continue;
                    }
                    if chars[i] == '"' {
                        i += 1;
                        in_string = false;
                        break;
                    }
                    i += 1;
                }
                spans.push(HighlightSpan {
                    start_col: start,
                    end_col: i,
                    kind: TokenKind::String,
                });
                continue;
            }
            i += 1;
        }
        snap.lines.push(std::sync::Arc::new(spans));
    }
    snap
}

#[test]
fn regex_capture_case_transforms_and_preserve_case() {
    let mut buf = TextBuffer::from_str(BufferId(1), "a.txt", "foo Foo FOO");
    let mut carets = CaretSet::single(0);
    let opts = SearchOptions {
        query: "foo".into(),
        case_sensitive: false,
        whole_word: true,
        use_regex: false,
        preserve_case: true,
        ..Default::default()
    };
    let n = replace_all_in_buffer(&mut buf, &mut carets, &opts, "bar", None).unwrap();
    assert_eq!(n, 3);
    assert_eq!(buf.text(), "bar Bar BAR");

    // Regex capture group + `\u` uppercase first letter
    let mut buf2 = TextBuffer::from_str(BufferId(2), "b.txt", "user_name order_id");
    let mut c2 = CaretSet::single(0);
    let opts2 = SearchOptions {
        query: r"([a-z]+)_([a-z]+)".into(),
        use_regex: true,
        ..Default::default()
    };
    replace_all_in_buffer(&mut buf2, &mut c2, &opts2, r"$1\u$2", None).unwrap();
    assert_eq!(buf2.text(), "userName orderId");
}

#[test]
fn lexical_context_filter_comments_and_strings() {
    let code = "let target = \"target\"; // target\n";
    let buf = TextBuffer::from_str(BufferId(1), "x.rs", code);
    let snap = mock_analyze_document(LanguageId::Rust, code, 0);

    let mut opts = SearchOptions {
        query: "target".into(),
        context_filter: LexicalContextFilter::InComments,
        ..Default::default()
    };
    let m_comm = find_all_in_buffer(&buf, &opts, Some(&snap)).unwrap();
    assert_eq!(m_comm.len(), 1);
    assert!(m_comm[0].start_col > 20);

    opts.context_filter = LexicalContextFilter::InStrings;
    let m_str = find_all_in_buffer(&buf, &opts, Some(&snap)).unwrap();
    assert_eq!(m_str.len(), 1);
    assert!(m_str[0].start_col >= 13 && m_str[0].start_col <= 16);
}

#[test]
fn parallel_find_and_replace_in_files_with_negative_mask() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("app.js");
    let b = tmp.path().join("app.min.js");
    std::fs::write(&a, "const oldApi = 1;\n").unwrap();
    std::fs::write(&b, "const oldApi = 1;\n").unwrap();

    let opts = SearchOptions {
        query: "oldApi".into(),
        ..Default::default()
    };
    let open = HashMap::new();
    let hits = search_in_files(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "*.js, !*.min.js",
        &opts,
        &open,
        1000,
        Some(mock_analyze_document),
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, crag_core::canonicalize_loose(&a));

    let outcomes =
        compute_replace_in_files(&hits, &HashSet::new(), &opts, "newApi", &open).unwrap();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].after_text, "const newApi = 1;\n");
}
