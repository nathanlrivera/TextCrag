use super::*;
use crate::analyze_document;
use crag_core::BufferId;

#[test]
fn extend_and_shrink_selection_full_progression_and_strings() {
    let code = "fn demo() {\n    let msg = \"hello \\\"world\\\" \\\\\";\n}\n";
    let buf = TextBuffer::from_str(BufferId(1), "a.rs", code);
    let snap = analyze_document(LanguageId::Rust, code, 0);

    let pos = code.find("world").unwrap();
    let mut carets = CaretSet::single(pos);

    let mut ranges = Vec::new();
    while extend_selection(&buf, &mut carets, &snap) {
        ranges.push(carets.primary().range());
        if ranges.len() > 20 {
            panic!("extend_selection did not terminate");
        }
    }
    // Final selection should be the full buffer
    assert_eq!(*ranges.last().unwrap(), (0, buf.rope.len_chars()));
    // Should include inner string and outer string with escaped backslash before closing quote
    let inner_start = code.find("hello").unwrap();
    let outer_start = inner_start - 1;
    let outer_end = code.find(";\n").unwrap();
    let inner_end = outer_end - 1;
    assert!(ranges.contains(&(inner_start, inner_end)));
    assert!(ranges.contains(&(outer_start, outer_end)));

    // Shrink all the way back to empty caret
    for _ in 0..ranges.len() {
        assert!(shrink_selection(&mut carets));
    }
    assert!(!shrink_selection(&mut carets));
    assert_eq!(carets.primary().range(), (pos, pos));
}

#[test]
fn extend_selection_between_two_strings_does_not_falsely_bridge_quotes() {
    // Regression test: caret between `"foo"` and `"bar"` must NOT treat `"; let b = "` as a string
    let code = "let a = \"foo\"; let b = \"bar\";";
    let buf = TextBuffer::from_str(BufferId(1), "a.rs", code);
    let snap = SyntaxSnapshot::empty(LanguageId::Rust, 0, 1);
    let pos = code.find("let b").unwrap() + 4; // on `b`
    let mut carets = CaretSet::single(pos);

    assert!(extend_selection(&buf, &mut carets, &snap));
    let (s1, e1) = carets.primary().range();
    assert_eq!(&code[s1..e1], "b");

    assert!(extend_selection(&buf, &mut carets, &snap));
    let (s2, e2) = carets.primary().range();
    assert_eq!(&code[s2..e2], code);
}

#[test]
fn smart_join_lines_comments_strings_delimiters_empty_and_readonly() {
    // Read-only buffer returns false
    let mut ro = TextBuffer::from_str(BufferId(1), "ro.rs", "a\nb");
    ro.read_only = true;
    let mut c = CaretSet::single(0);
    assert!(!smart_join_lines(&mut ro, &mut c, LanguageId::Rust));

    // Single-line buffer returns false
    let mut one = TextBuffer::from_str(BufferId(2), "one.rs", "only one line");
    assert!(!smart_join_lines(&mut one, &mut c, LanguageId::Rust));

    // Consecutive line comments merge stripping duplicate `//`
    let mut comm = TextBuffer::from_str(BufferId(3), "c.rs", "  // hello\n  // world\n  // ");
    let mut cc = CaretSet::single(0);
    cc.primary_mut().anchor = 0;
    cc.primary_mut().head = comm.rope.len_chars();
    assert!(smart_join_lines(&mut comm, &mut cc, LanguageId::Rust));
    assert_eq!(comm.text(), "  // hello world");

    // Selection ending at column 0 of next line does not pull in that trailing line
    let mut sel_buf = TextBuffer::from_str(BufferId(4), "s.rs", "foo(\n    bar\n)\nbaz");
    let mut sc = CaretSet::single(0);
    sc.primary_mut().anchor = 0;
    sc.primary_mut().head = sel_buf.rope.line_to_char(3); // col 0 of "baz"
    assert!(smart_join_lines(&mut sel_buf, &mut sc, LanguageId::Rust));
    assert_eq!(sel_buf.text(), "foo(bar)\nbaz");

    // Empty intermediate line skipped and empty first line has no leading space (regression)
    let mut emp = TextBuffer::from_str(BufferId(5), "e.rs", "\n\n    hello");
    let mut ec = CaretSet::single(0);
    ec.primary_mut().anchor = 0;
    ec.primary_mut().head = emp.rope.len_chars();
    assert!(smart_join_lines(&mut emp, &mut ec, LanguageId::Rust));
    assert_eq!(emp.text(), "hello");
}

#[test]
fn enclosing_string_on_line_handles_quotes_escapes_and_backticks() {
    let code = "let a = \"hi \\\"there\\\"\"; let b = 'x'; let c = `raw\\`;";
    let buf = TextBuffer::from_str(BufferId(1), "s.js", code);

    let p_a = code.find("there").unwrap();
    let (oa, ca, qa) = enclosing_string_on_line(&buf, p_a).unwrap();
    assert_eq!(qa, '"');
    assert_eq!(&code[oa..=ca], "\"hi \\\"there\\\"\"");

    let p_b = code.find("'x'").unwrap() + 1;
    let (ob, cb, qb) = enclosing_string_on_line(&buf, p_b).unwrap();
    assert_eq!(qb, '\'');
    assert_eq!(&code[ob..=cb], "'x'");

    // Backtick strings do not treat `\` as an escape
    let p_c = code.find("raw").unwrap();
    let (oc, cc, qc) = enclosing_string_on_line(&buf, p_c).unwrap();
    assert_eq!(qc, '`');
    assert_eq!(&code[oc..=cc], "`raw\\`");

    // Outside any string -> None
    assert!(enclosing_string_on_line(&buf, 0).is_none());
}

#[test]
fn extend_selection_ignores_stale_snapshot_ast_ranges() {
    let mut buf = TextBuffer::from_str(BufferId(1), "a.rs", "let alpha = 1;\n");
    // Build a snapshot stamped with stale version 0 containing a tight AST range around `let a`
    let mut stale = analyze_document(LanguageId::Rust, &buf.text(), 0);
    stale.ast_ranges = vec![AstRange {
        start_byte: 0,
        end_byte: 6,
    }];
    // Mutate buffer so buf.version advances to 1 while `stale` remains at version 0
    buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: " ".to_string(),
        }],
        CaretSet::single(0),
        CaretSet::single(1),
        UndoGroupKind::Atomic,
    );
    assert_eq!(buf.version, 1);

    let pos = buf.text().find("alpha").unwrap();
    let mut carets = CaretSet::single(pos);
    // First extend picks `alpha` (word), second must skip stale `(0, 6)` and expand to trimmed line
    assert!(extend_selection(&buf, &mut carets, &stale));
    let (s1, e1) = carets.primary().range();
    assert_eq!(&buf.text()[s1..e1], "alpha");

    assert!(extend_selection(&buf, &mut carets, &stale));
    let (s2, e2) = carets.primary().range();
    assert_eq!(&buf.text()[s2..e2], "let alpha = 1;");
}

#[test]
fn smart_join_lines_does_not_corrupt_css_or_html_block_comments() {
    let mut css = TextBuffer::from_str(BufferId(10), "a.css", "/* first */\n/* second */");
    let mut c = CaretSet::single(0);
    assert!(smart_join_lines(&mut css, &mut c, LanguageId::Css));
    assert_eq!(css.text(), "/* first */ /* second */");

    let mut html = TextBuffer::from_str(BufferId(11), "a.html", "<!-- one -->\n<!-- two -->");
    let mut h = CaretSet::single(0);
    assert!(smart_join_lines(&mut html, &mut h, LanguageId::Html));
    assert_eq!(html.text(), "<!-- one --> <!-- two -->");

    let mut xml = TextBuffer::from_str(BufferId(12), "a.xml", "<!-- a -->\n<!-- b -->");
    let mut x = CaretSet::single(0);
    assert!(smart_join_lines(&mut xml, &mut x, LanguageId::Xml));
    assert_eq!(xml.text(), "<!-- a --> <!-- b -->");
}

#[test]
fn extend_selection_works_past_20000_cst_nodes() {
    use std::fmt::Write as _;

    // Each `{"a":1,"b":2}` object contributes multiple named CST nodes; 4000 objects > 20,000 nodes.
    let mut json = String::from("[\n");
    for i in 0..4000 {
        if i > 0 {
            json.push_str(",\n");
        }
        let _ = write!(json, "  {{\"a\": {i}, \"b\": \"tail_val_{i}\"}}");
    }
    json.push_str("\n]\n");

    let buf = TextBuffer::from_str(BufferId(99), "big.json", &json);
    let snap = analyze_document(LanguageId::Json, &json, buf.version);
    assert!(
        snap.ast_ranges.len() > 20_000,
        "expected > 20,000 AST ranges, got {}",
        snap.ast_ranges.len()
    );

    // Place caret inside the final object's string value near EOF
    let needle = "tail_val_3999";
    let byte_pos = json.rfind(needle).unwrap() + 2;
    let char_pos = buf.rope.byte_to_char(byte_pos);
    let mut carets = CaretSet::single(char_pos);

    let mut selections = Vec::new();
    while extend_selection(&buf, &mut carets, &snap) {
        let (s, e) = carets.primary().range();
        selections.push(buf.rope.slice(s..e).to_string());
        if selections.len() > 20 {
            panic!("extend_selection did not terminate");
        }
    }

    assert!(
        selections
            .iter()
            .any(|s| s == "{\"a\": 3999, \"b\": \"tail_val_3999\"}"),
        "expected AST object selection near EOF, got {selections:?}"
    );
    assert_eq!(selections.last().map(String::as_str), Some(json.as_str()));
}
