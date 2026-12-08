use super::*;
use crate::tests::mock_analyze_document as analyze_document;
use crag_core::{BufferId, CaretSet};
use crag_lang::LanguageId;

#[test]
fn lexical_context_filter_labels_and_all() {
    let all = LexicalContextFilter::all();
    assert_eq!(all.len(), 5);
    assert_eq!(LexicalContextFilter::Anywhere.label(), "Anywhere");
    assert_eq!(LexicalContextFilter::InComments.label(), "In Comments");
    assert_eq!(
        LexicalContextFilter::InStrings.label(),
        "In String Literals"
    );
    assert_eq!(
        LexicalContextFilter::ExceptComments.label(),
        "Except Comments"
    );
    assert_eq!(
        LexicalContextFilter::ExceptStrings.label(),
        "Except String Literals"
    );
}

#[test]
fn find_all_empty_query_and_invalid_regex() {
    let buf = TextBuffer::from_str(BufferId(1), "a.rs", "hello world");
    let empty = SearchOptions::default();
    assert!(find_all_in_buffer(&buf, &empty, None).unwrap().is_empty());

    let bad_re = SearchOptions {
        query: "[unclosed".into(),
        use_regex: true,
        ..Default::default()
    };
    assert!(find_all_in_buffer(&buf, &bad_re, None).is_err());
}

#[test]
fn find_all_case_sensitivity_whole_word_and_selection() {
    let buf = TextBuffer::from_str(BufferId(1), "a.txt", "Foo foo foobar FOO");
    let opts_ci = SearchOptions {
        query: "foo".into(),
        case_sensitive: false,
        whole_word: false,
        ..Default::default()
    };
    assert_eq!(find_all_in_buffer(&buf, &opts_ci, None).unwrap().len(), 4);

    let opts_cs_ww = SearchOptions {
        query: "foo".into(),
        case_sensitive: true,
        whole_word: true,
        ..Default::default()
    };
    let hits = find_all_in_buffer(&buf, &opts_cs_ww, None).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].start_char, 4);
    assert_eq!(hits[0].end_char, 7);

    let opts_sel = SearchOptions {
        query: "foo".into(),
        case_sensitive: false,
        in_selection: Some((3, 10)),
        ..Default::default()
    };
    let sel_hits = find_all_in_buffer(&buf, &opts_sel, None).unwrap();
    assert_eq!(sel_hits.len(), 1);
    assert_eq!(sel_hits[0].start_char, 4);
}

#[test]
fn find_all_zero_length_regex_never_loops_and_matches_anchors() {
    let buf = TextBuffer::from_str(BufferId(1), "a.txt", "abc\ndef");
    for pat in ["^", "$", "a*"] {
        let opts = SearchOptions {
            query: pat.into(),
            use_regex: true,
            ..Default::default()
        };
        let hits = find_all_in_buffer(&buf, &opts, None).unwrap();
        match pat {
            "^" => {
                assert_eq!(hits.len(), 2);
                assert_eq!(
                    (hits[0].line, hits[0].start_col, hits[0].end_col),
                    (0, 0, 0)
                );
                assert_eq!(
                    (hits[1].line, hits[1].start_col, hits[1].end_col),
                    (1, 0, 0)
                );
            }
            "$" => {
                assert_eq!(hits.len(), 2);
                assert_eq!(
                    (hits[0].line, hits[0].start_col, hits[0].end_col),
                    (0, 3, 3)
                );
                assert_eq!(
                    (hits[1].line, hits[1].start_col, hits[1].end_col),
                    (1, 3, 3)
                );
            }
            _ => {
                assert!(!hits.is_empty());
                assert_eq!(hits[0].start_char, 0);
                assert_eq!(hits[0].end_char, 1);
            }
        }
    }
}

#[test]
fn find_all_multibyte_utf8_offsets() {
    let text = "héllo 世界 foo 🦀 foo\n";
    let buf = TextBuffer::from_str(BufferId(1), "u.txt", text);
    let opts = SearchOptions {
        query: "foo".into(),
        ..Default::default()
    };
    let hits = find_all_in_buffer(&buf, &opts, None).unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(buf.rope.slice(hits[0].start_char..hits[0].end_char), "foo");
    assert_eq!(buf.rope.slice(hits[1].start_char..hits[1].end_char), "foo");
    assert_eq!(hits[0].line, 0);
    assert!(hits[1].start_col > hits[0].end_col);

    // Multi-line + mixed ASCII/UTF-8 cursor matches rope.byte_to_char & char_to_line_col identically
    let multi = "ascii foo\nhéllo 世界\nfoo\n🦀foo\nbar\nfoo";
    let mbuf = TextBuffer::from_str(BufferId(2), "m.txt", multi);
    for pat in ["foo", r"foo\n", r"(?:foo|🦀foo)", r"世界\nfoo"] {
        let mopts = SearchOptions {
            query: pat.into(),
            use_regex: true,
            ..Default::default()
        };
        let mhits = find_all_in_buffer(&mbuf, &mopts, None).unwrap();
        assert!(!mhits.is_empty(), "pattern={pat}");
        for h in mhits {
            let exp_sc = mbuf.rope.byte_to_char(h.start_byte);
            let exp_ec = mbuf.rope.byte_to_char(h.end_byte);
            let (exp_line, exp_scol) = mbuf.char_to_line_col(exp_sc);
            let (_, exp_ecol) = mbuf.char_to_line_col(exp_ec);
            assert_eq!(h.start_char, exp_sc, "pattern={pat}");
            assert_eq!(h.end_char, exp_ec, "pattern={pat}");
            assert_eq!(h.line, exp_line, "pattern={pat}");
            assert_eq!(h.start_col, exp_scol, "pattern={pat}");
            assert_eq!(h.end_col, exp_ecol, "pattern={pat}");
        }
    }
}

#[test]
fn find_all_all_lexical_context_filters() {
    let code = "let item = \"item\"; // item\n";
    let buf = TextBuffer::from_str(BufferId(1), "x.rs", code);
    let snap = analyze_document(LanguageId::Rust, code, 0);

    let run = |filter| {
        let opts = SearchOptions {
            query: "item".into(),
            context_filter: filter,
            ..Default::default()
        };
        find_all_in_buffer(&buf, &opts, Some(&snap)).unwrap().len()
    };

    assert_eq!(run(LexicalContextFilter::Anywhere), 3);
    assert_eq!(run(LexicalContextFilter::InComments), 1);
    assert_eq!(run(LexicalContextFilter::InStrings), 1);
    assert_eq!(run(LexicalContextFilter::ExceptComments), 2);
    assert_eq!(run(LexicalContextFilter::ExceptStrings), 2);
}

#[test]
fn expand_replacement_escapes_and_case_transforms() {
    let re = Regex::new(r"([a-z]+)_([A-Z]+)").unwrap();
    let caps = re.captures("foo_BAR").unwrap();

    // \n, \t, \r, \\, \$, unknown escape \x
    let esc = expand_replacement("foo_BAR", Some(&caps), r"\n\t\r\\\$\x", true, false);
    assert_eq!(esc, "\n\t\r\\$\\x");

    // \u, \l, \U...\E, \L...\E with capture groups and literals
    let up = expand_replacement(
        "foo_BAR",
        Some(&caps),
        r"\U$1\E-\L$2\E-\l$2-\u$1",
        true,
        false,
    );
    assert_eq!(up, "FOO-bar-bAR-Foo");

    // Out-of-range capture group $9 produces empty string
    let missing = expand_replacement("foo_BAR", Some(&caps), "a$9b", true, false);
    assert_eq!(missing, "ab");

    // Literal mode ignores escapes and $1
    let lit = expand_replacement("foo", None, r"$1\n\Uabc", false, false);
    assert_eq!(lit, r"$1\n\Uabc");

    // $$, ${name}, ${10}, and multi-digit $10 capture groups
    let re10 = Regex::new(r"(a)(b)(c)(d)(e)(f)(g)(h)(i)(?P<tenth>J)(k)").unwrap();
    let caps10 = re10.captures("abcdefghiJk").unwrap();
    assert_eq!(
        expand_replacement(
            "abcdefghij",
            Some(&caps10),
            "$$-$10-${10}-${tenth}-${1}0",
            true,
            false
        ),
        "$-J-J-J-a0"
    );
    assert_eq!(
        expand_replacement("abcdefghij", Some(&caps10), r"\L${tenth}\E", true, false),
        "j"
    );
}

#[test]
fn apply_preserve_case_all_variants() {
    assert_eq!(apply_preserve_case("1234", "Bar"), "Bar");
    assert_eq!(apply_preserve_case("FOO", "bar"), "BAR");
    assert_eq!(apply_preserve_case("foo", "BAR"), "bar");
    assert_eq!(apply_preserve_case("Foo", "bAR"), "Bar");
    assert_eq!(apply_preserve_case("Foo", ""), "");
    // Mixed camelCase falls through preserving replacement casing
    assert_eq!(apply_preserve_case("fooBar", "BazQux"), "BazQux");
}

#[test]
fn replace_single_and_all_including_readonly_and_context_assertions() {
    // Read-only buffer refuses replacement
    let mut ro = TextBuffer::from_str(BufferId(1), "ro.txt", "hello world");
    ro.read_only = true;
    let mut carets = CaretSet::single(0);
    let opts = SearchOptions {
        query: "hello".into(),
        ..Default::default()
    };
    let hits = find_all_in_buffer(&ro, &opts, None).unwrap();
    assert!(!replace_single_in_buffer(&mut ro, &mut carets, &opts, &hits[0], "hi", None).unwrap());
    assert_eq!(
        replace_all_in_buffer(&mut ro, &mut carets, &opts, "hi", None).unwrap(),
        0
    );
    assert_eq!(ro.text(), "hello world");

    // Single replacement updates buffer and caret
    let mut buf = TextBuffer::from_str(BufferId(2), "a.txt", "foo foo");
    let mut c = CaretSet::single(0);
    let opts_foo = SearchOptions {
        query: "foo".into(),
        ..Default::default()
    };
    let hits = find_all_in_buffer(&buf, &opts_foo, None).unwrap();
    assert!(
        replace_single_in_buffer(&mut buf, &mut c, &opts_foo, &hits[0], "longer", None).unwrap()
    );
    assert_eq!(buf.text(), "longer foo");
    assert_eq!(c.primary().head, 6);

    // Out-of-bounds MatchSpan returns false safely
    let bad_span = MatchSpan {
        start_char: 0,
        end_char: 999,
        start_byte: 0,
        end_byte: 999,
        line: 0,
        end_line: 0,
        start_col: 0,
        end_col: 999,
    };
    assert!(!replace_single_in_buffer(&mut buf, &mut c, &opts_foo, &bad_span, "x", None).unwrap());

    // Regression test: regex with \B context assertions preserves capture groups
    let mut buf_b = TextBuffer::from_str(BufferId(3), "b.txt", "foobar");
    let mut cb = CaretSet::single(0);
    let opts_b = SearchOptions {
        query: r"\B(oo)\B".into(),
        use_regex: true,
        ..Default::default()
    };
    assert_eq!(
        replace_all_in_buffer(&mut buf_b, &mut cb, &opts_b, "[$1]", None).unwrap(),
        1
    );
    assert_eq!(buf_b.text(), "f[oo]bar");

    // Replace all with no matches or empty query returns 0
    let opts_miss = SearchOptions {
        query: "zzzz".into(),
        ..Default::default()
    };
    assert_eq!(
        replace_all_in_buffer(&mut buf_b, &mut cb, &opts_miss, "x", None).unwrap(),
        0
    );
    assert_eq!(
        replace_all_in_buffer(&mut buf_b, &mut cb, &SearchOptions::default(), "x", None).unwrap(),
        0
    );
}

#[test]
fn lexical_context_multiline_and_zero_width_regex_search_regressions() {
    // Bug 05: Comments-only regex match spanning out of comment into executable code is rejected
    let rs_src = "fn f() {\n    // cat\n    let dog = cat;\n}\n";
    let mut rs_buf = TextBuffer::from_str(BufferId(10), "scope.rs", rs_src);
    let snap = analyze_document(LanguageId::Rust, rs_src, 0);
    let opts_cmt = SearchOptions {
        query: r"cat\n    let dog".into(),
        use_regex: true,
        context_filter: LexicalContextFilter::InComments,
        ..Default::default()
    };
    assert!(
        find_all_in_buffer(&rs_buf, &opts_cmt, Some(&snap))
            .unwrap()
            .is_empty(),
        "InComments must reject a match extending into executable code"
    );
    let mut rc = CaretSet::single(0);
    assert_eq!(
        replace_all_in_buffer(&mut rs_buf, &mut rc, &opts_cmt, "", Some(&snap)).unwrap(),
        0
    );
    assert_eq!(rs_buf.text(), rs_src);

    // ExceptComments must also reject a match whose tail enters a comment
    let opts_exc = SearchOptions {
        query: r"let dog = cat;".into(),
        context_filter: LexicalContextFilter::ExceptComments,
        ..Default::default()
    };
    assert_eq!(
        find_all_in_buffer(&rs_buf, &opts_exc, Some(&snap))
            .unwrap()
            .len(),
        1
    );
    let opts_cross_exc = SearchOptions {
        query: r"\{\n    // cat".into(),
        use_regex: true,
        context_filter: LexicalContextFilter::ExceptComments,
        ..Default::default()
    };
    assert!(
        find_all_in_buffer(&rs_buf, &opts_cross_exc, Some(&snap))
            .unwrap()
            .is_empty(),
        "ExceptComments must reject a match whose later characters are in a comment"
    );

    // Bug 12: Multiline regex match records accurate start line/col and end line/col
    let ml_buf = TextBuffer::from_str(BufferId(11), "ml.txt", "external café\nsecond line");
    let ml_opts = SearchOptions {
        query: r"external.*\nsecond".into(),
        use_regex: true,
        ..Default::default()
    };
    let ml_hits = find_all_in_buffer(&ml_buf, &ml_opts, None).unwrap();
    assert_eq!(ml_hits.len(), 1);
    assert_eq!(ml_hits[0].line, 0);
    assert_eq!(ml_hits[0].start_col, 0);
    assert_eq!(ml_hits[0].end_line, 1);
    assert_eq!(ml_hits[0].end_col, 6);

    // Bug 13: Zero-width `^` matches both nonempty lines (with or without trailing \n) and allows prefix replace
    let mut zw_buf = TextBuffer::from_str(BufferId(12), "zw.txt", "first\nsecond\n");
    let zw_opts = SearchOptions {
        query: "^".into(),
        use_regex: true,
        ..Default::default()
    };
    let zw_hits = find_all_in_buffer(&zw_buf, &zw_opts, None).unwrap();
    assert_eq!(zw_hits.len(), 2);
    assert_eq!((zw_hits[0].line, zw_hits[0].start_col), (0, 0));
    assert_eq!((zw_hits[1].line, zw_hits[1].start_col), (1, 0));
    let mut zw_c = CaretSet::single(0);
    assert_eq!(
        replace_all_in_buffer(&mut zw_buf, &mut zw_c, &zw_opts, ">> ", None).unwrap(),
        2
    );
    assert_eq!(zw_buf.text(), ">> first\n>> second\n");
}

#[test]
fn replace_single_rejects_stale_span_when_edited_or_moved_into_comment() {
    use crag_core::edit_ops::insert_text;

    let mut buf = TextBuffer::from_str(BufferId(21), "main.rs", "let needle = 1;\n");
    let snap0 = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let opts = SearchOptions {
        query: "needle".into(),
        context_filter: LexicalContextFilter::ExceptComments,
        ..Default::default()
    };
    let hits = find_all_in_buffer(&buf, &opts, Some(&snap0)).unwrap();
    assert_eq!(hits.len(), 1);
    let stale_hit = hits[0].clone();

    // Another view inserts `// ` before the match so it now lives inside a comment.
    let mut c_other = CaretSet::single(0);
    assert!(insert_text(&mut buf, &mut c_other, "// ", false));
    let snap1 = analyze_document(LanguageId::Rust, &buf.text(), buf.version);

    // Both stale snap0 and updated snap1 must refuse replacing the old span or comment text.
    let mut c_replace = CaretSet::single(0);
    assert!(!replace_single_in_buffer(
        &mut buf,
        &mut c_replace,
        &opts,
        &stale_hit,
        "X",
        Some(&snap0)
    )
    .unwrap());
    assert!(!replace_single_in_buffer(
        &mut buf,
        &mut c_replace,
        &opts,
        &stale_hit,
        "X",
        Some(&snap1)
    )
    .unwrap());

    // Even if a fresh char span covering `needle` inside the comment is passed, ExceptComments blocks it.
    let comment_opts = SearchOptions {
        query: "needle".into(),
        ..Default::default()
    };
    let raw_hits = find_all_in_buffer(&buf, &comment_opts, None).unwrap();
    assert!(!replace_single_in_buffer(
        &mut buf,
        &mut c_replace,
        &opts,
        &raw_hits[0],
        "X",
        Some(&snap1)
    )
    .unwrap());
    assert_eq!(buf.text(), "// let needle = 1;\n");
}

#[test]
fn multiline_lexical_context_filter_blank_interior_lines() {
    // 1. Multi-line block comment with a blank interior line: InComments accepts
    let block_cmt = "/*\na\n\nb\n*/\n";
    let buf_cmt = TextBuffer::from_str(BufferId(30), "c.rs", block_cmt);
    let snap_cmt = analyze_document(LanguageId::Rust, block_cmt, 0);
    assert!(
        snap_cmt.lines[2].is_empty(),
        "blank interior line should have no spans"
    );
    let opts_in_cmt = SearchOptions {
        query: r"a\n\nb".into(),
        use_regex: true,
        context_filter: LexicalContextFilter::InComments,
        ..Default::default()
    };
    let cmt_hits = find_all_in_buffer(&buf_cmt, &opts_in_cmt, Some(&snap_cmt)).unwrap();
    assert_eq!(cmt_hits.len(), 1);
    assert_eq!(cmt_hits[0].line, 1);
    assert_eq!(cmt_hits[0].end_line, 3);

    // 2. Multi-line string literal with a blank interior line: InStrings accepts
    let multi_str = "let s = \"a\n\nb\";\n";
    let buf_str = TextBuffer::from_str(BufferId(31), "s.rs", multi_str);
    let snap_str = analyze_document(LanguageId::Rust, multi_str, 0);
    assert!(
        snap_str.lines[1].is_empty(),
        "blank interior string line should have no spans"
    );
    let opts_in_str = SearchOptions {
        query: r"a\n\nb".into(),
        use_regex: true,
        context_filter: LexicalContextFilter::InStrings,
        ..Default::default()
    };
    let str_hits = find_all_in_buffer(&buf_str, &opts_in_str, Some(&snap_str)).unwrap();
    assert_eq!(str_hits.len(), 1);
    assert_eq!(str_hits[0].line, 0);
    assert_eq!(str_hits[0].end_line, 2);

    // 3. Single-line comment followed by a blank line and code: InComments rejects
    let line_cmt = "// a\n\nlet b = 1;\n";
    let buf_line = TextBuffer::from_str(BufferId(32), "l.rs", line_cmt);
    let snap_line = analyze_document(LanguageId::Rust, line_cmt, 0);
    for pat in [r"a\n\nlet b", r"a\n\n", r"a\n"] {
        let opts = SearchOptions {
            query: pat.into(),
            use_regex: true,
            context_filter: LexicalContextFilter::InComments,
            ..Default::default()
        };
        assert!(
            find_all_in_buffer(&buf_line, &opts, Some(&snap_line))
                .unwrap()
                .is_empty(),
            "InComments must reject pattern `{pat}` crossing out of single-line comment"
        );
    }

    // 4. Two separate single-line comments separated by a blank line: InComments rejects crossing the blank line
    let split_cmts = "// a\n\n// b\n";
    let buf_split = TextBuffer::from_str(BufferId(33), "sp.rs", split_cmts);
    let snap_split = analyze_document(LanguageId::Rust, split_cmts, 0);
    let opts_split = SearchOptions {
        query: r"a\n\n// b".into(),
        use_regex: true,
        context_filter: LexicalContextFilter::InComments,
        ..Default::default()
    };
    assert!(
        find_all_in_buffer(&buf_split, &opts_split, Some(&snap_split))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn expand_replacement_end_escape_clears_next_one() {
    assert_eq!(
        expand_replacement("foo", None, r"\u\Efoo", true, false),
        "foo"
    );
    assert_eq!(
        expand_replacement("FOO", None, r"\l\EFOO", true, false),
        "FOO"
    );
    assert_eq!(
        expand_replacement("foo", None, r"\U\l\Efoo", true, false),
        "foo"
    );
    assert_eq!(
        expand_replacement("foo", None, r"\Ufoo\Ebar", true, false),
        "FOObar"
    );
}

#[test]
fn in_selection_bounded_scan_preserves_boundary_assertions() {
    // Whole-word `foo` must NOT match `"foo"` inside `"foobar"` even when selection ends after `"foo"`
    let buf = TextBuffer::from_str(BufferId(40), "sel.txt", "foobar foo\nbar baz");
    let opts_ww = SearchOptions {
        query: "foo".into(),
        whole_word: true,
        in_selection: Some((0, 3)),
        ..Default::default()
    };
    assert!(find_all_in_buffer(&buf, &opts_ww, None).unwrap().is_empty());

    // `\Boo` inside selection `(1, 4)` (`"oob"`) sees preceding `'f'` for `\B`
    let opts_non_boundary = SearchOptions {
        query: r"\Boo".into(),
        use_regex: true,
        in_selection: Some((1, 4)),
        ..Default::default()
    };
    let hits = find_all_in_buffer(&buf, &opts_non_boundary, None).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].start_char, hits[0].end_char), (1, 3));

    // `$` must NOT match mid-line at selection end, and MUST match before `\n`
    let opts_eol_mid = SearchOptions {
        query: "$".into(),
        use_regex: true,
        in_selection: Some((0, 3)),
        ..Default::default()
    };
    assert!(find_all_in_buffer(&buf, &opts_eol_mid, None)
        .unwrap()
        .is_empty());

    let opts_eol_line = SearchOptions {
        query: "$".into(),
        use_regex: true,
        in_selection: Some((0, 10)),
        ..Default::default()
    };
    let eol_hits = find_all_in_buffer(&buf, &opts_eol_line, None).unwrap();
    assert_eq!(eol_hits.len(), 1);
    assert_eq!((eol_hits[0].line, eol_hits[0].start_col), (0, 10));

    // `^` at start of second line inside selection
    let opts_bol = SearchOptions {
        query: "^".into(),
        use_regex: true,
        in_selection: Some((11, 14)),
        ..Default::default()
    };
    let bol_hits = find_all_in_buffer(&buf, &opts_bol, None).unwrap();
    assert_eq!(bol_hits.len(), 1);
    assert_eq!((bol_hits[0].line, bol_hits[0].start_col), (1, 0));
}

#[test]
fn in_selection_greedy_regex_and_bounded_captures_and_lf_replace_regressions() {
    // 1. Greedy `.+` and `.*` must match inside selection instead of breaking on extra scan char
    let mut buf = TextBuffer::from_str(BufferId(41), "sel2.txt", "hello world");
    let opts_plus = SearchOptions {
        query: ".+".into(),
        use_regex: true,
        in_selection: Some((0, 5)),
        ..Default::default()
    };
    let hits = find_all_in_buffer(&buf, &opts_plus, None).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].start_char, hits[0].end_char), (0, 5));

    // Alternation crossing boundary (`ob.|b` on `"foob"` in `"foobar"`) still finds `"b"`
    let buf_alt = TextBuffer::from_str(BufferId(42), "alt.txt", "foobar");
    let opts_alt = SearchOptions {
        query: "ob.|b".into(),
        use_regex: true,
        in_selection: Some((0, 4)),
        ..Default::default()
    };
    let alt_hits = find_all_in_buffer(&buf_alt, &opts_alt, None).unwrap();
    assert_eq!(alt_hits.len(), 1);
    assert_eq!((alt_hits[0].start_char, alt_hits[0].end_char), (3, 4));

    // 2. Replace in Selection must not capture groups from outside selection
    let mut cap_buf = TextBuffer::from_str(BufferId(43), "cap.txt", "foo\nbar");
    let cap_opts = SearchOptions {
        query: r"foo(\nbar)?".into(),
        use_regex: true,
        in_selection: Some((0, 3)),
        ..Default::default()
    };
    let mut carets = CaretSet::single(0);
    assert_eq!(
        replace_all_in_buffer(&mut cap_buf, &mut carets, &cap_opts, "[$0]", None).unwrap(),
        1
    );
    assert_eq!(cap_buf.text(), "[foo]\nbar");

    // 3. Regex `\r\n` replacement normalizes to LF inside TextBuffer
    let crlf_opts = SearchOptions {
        query: "hello".into(),
        use_regex: true,
        ..Default::default()
    };
    assert_eq!(
        replace_all_in_buffer(&mut buf, &mut carets, &crlf_opts, r"hi\r\nthere", None).unwrap(),
        1
    );
    assert_eq!(buf.text(), "hi\nthere world");
    assert!(!buf.text().contains('\r'));
}

#[test]
fn find_in_selection_large_overlap_completes_linearly_and_boundary_captures_expand() {
    // 1. Large prefix ending in partial match `fo` before trailing `o` outside selection must not
    //    rescan O(N^2).
    let mut big = "x".repeat(100_000);
    big.push_str("foo");
    let big_buf = TextBuffer::from_str(BufferId(44), "big_sel.txt", &big);
    let lit_opts = SearchOptions {
        query: "foo".into(),
        use_regex: false,
        in_selection: Some((0, 100_002)),
        ..Default::default()
    };
    let hits = find_all_in_buffer(&big_buf, &lit_opts, None).unwrap();
    assert!(hits.is_empty());

    // 2. `\B` assertion at selection end expands capture group cleanly in single & all replace.
    let mut b_buf = TextBuffer::from_str(BufferId(45), "b_cap.txt", "foobar");
    let b_opts = SearchOptions {
        query: r"(foo)\B".into(),
        use_regex: true,
        in_selection: Some((0, 3)),
        ..Default::default()
    };
    let b_hits = find_all_in_buffer(&b_buf, &b_opts, None).unwrap();
    assert_eq!(b_hits.len(), 1);
    let mut carets = CaretSet::single(0);
    assert!(
        replace_single_in_buffer(&mut b_buf, &mut carets, &b_opts, &b_hits[0], "[$1]", None)
            .unwrap()
    );
    assert_eq!(b_buf.text(), "[foo]bar");

    let mut b_buf2 = TextBuffer::from_str(BufferId(46), "b_cap2.txt", "foobar");
    let mut c2 = CaretSet::single(0);
    assert_eq!(
        replace_all_in_buffer(&mut b_buf2, &mut c2, &b_opts, "[$1]", None).unwrap(),
        1
    );
    assert_eq!(b_buf2.text(), "[foo]bar");
}
