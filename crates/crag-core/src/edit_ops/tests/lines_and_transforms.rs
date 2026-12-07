use super::super::*;
use super::buf;
use crate::buffer::{BufferId, IndentStyle, TextBuffer};
use crate::caret::{Caret, CaretSet};
use crate::clipboard::ClipboardPayload;

#[test]
fn duplicate_delete_line_and_move_lines_edges() {
    let mut ro = buf("a\nb");
    ro.read_only = true;
    let mut c = CaretSet::single(0);
    assert!(!duplicate_line_or_selection(&mut ro, &mut c));
    assert!(!delete_line(&mut ro, &mut c));
    assert!(!move_lines(&mut ro, &mut c, false));

    // Empty buffer delete_line returns false and stays clean (regression)
    let mut empty = buf("");
    let mut ec = CaretSet::single(0);
    assert!(!delete_line(&mut empty, &mut ec));
    assert!(!empty.is_dirty());

    // delete_line: last line without trailing nl, multi-line selection ending at col 0, multi-caret adjacent & non-adjacent
    let mut b = buf("l0\nl1\nl2\nl3");
    let mut c = CaretSet::from_carets(vec![Caret::selection(0, 3)], 0, false); // "l0\n"
    assert!(delete_line(&mut b, &mut c));
    assert_eq!(b.text(), "l1\nl2\nl3");

    // Adjacent carets merge into single range; last line strips preceding \n
    let mut c = CaretSet::from_carets(vec![Caret::point(3), Caret::point(6)], 0, false); // l2 & l3
    assert!(delete_line(&mut b, &mut c));
    assert_eq!(b.text(), "l1");

    // move_lines with trailing newline (regression: must preserve trailing \n and block moving last line down)
    let mut ml = buf("alpha\nbeta\ngamma\n");
    let mut mc = CaretSet::single(12); // on "gamma"
    assert!(!move_lines(&mut ml, &mut mc, false)); // already last logical line!
    assert_eq!(ml.text(), "alpha\nbeta\ngamma\n");
    assert!(move_lines(&mut ml, &mut mc, true));
    assert_eq!(ml.text(), "alpha\ngamma\nbeta\n");

    // Caret on sentinel EOF line after trailing \n returns false
    mc = CaretSet::single(ml.len_chars());
    assert!(!move_lines(&mut ml, &mut mc, true));

    // Line-wise selection ending at col 0 preserves selection after moving down (regression)
    let mut ml2 = buf("aaa\nbbb\nccc");
    let mut mc2 = CaretSet::from_carets(vec![Caret::selection(0, 4)], 0, false); // "aaa\n"
    assert!(!move_lines(&mut ml2, &mut mc2, true)); // at line 0
    assert!(move_lines(&mut ml2, &mut mc2, false));
    assert_eq!(ml2.text(), "bbb\naaa\nccc");
    assert_eq!(mc2.primary().range(), (4, 8));
    // Move down to last line without trailing \n
    assert!(move_lines(&mut ml2, &mut mc2, false));
    assert_eq!(ml2.text(), "bbb\nccc\naaa");
    assert_eq!(mc2.primary().range(), (8, 11));

    // Multi-line selection (non-col-0 end) moving down and back up
    let mut ml3 = buf("aa\nbb\ncc\ndd");
    let mut mc3 = CaretSet::from_carets(vec![Caret::selection(1, 5)], 0, false); // "a\nbb"
    assert!(move_lines(&mut ml3, &mut mc3, false));
    assert_eq!(ml3.text(), "cc\naa\nbb\ndd");
    assert!(move_lines(&mut ml3, &mut mc3, true));
    assert_eq!(ml3.text(), "aa\nbb\ncc\ndd");

    // Multi-caret duplicate_line_or_selection (both empty and selections)
    let mut dmb = buf("one\ntwo");
    let mut dmc = CaretSet::from_carets(vec![Caret::point(1), Caret::point(5)], 0, false);
    assert!(duplicate_line_or_selection(&mut dmb, &mut dmc));
    assert_eq!(dmb.text(), "one\none\ntwo\ntwo");
    let mut dsb = buf("ab cd");
    let mut dsc = CaretSet::from_carets(
        vec![Caret::selection(0, 2), Caret::selection(3, 5)],
        0,
        false,
    );
    assert!(duplicate_line_or_selection(&mut dsb, &mut dsc));
    assert_eq!(dsb.text(), "abab cdcd");

    // Single-line buffer cannot move lines
    let mut single = buf("only\n");
    let mut sc = CaretSet::single(0);
    assert!(!move_lines(&mut single, &mut sc, false));
}

#[test]
fn start_new_line_split_line_and_toggle_case() {
    let mut ro = buf("  hello");
    ro.read_only = true;
    let mut c = CaretSet::single(4);
    assert!(!start_new_line(&mut ro, &mut c, true));
    assert!(!toggle_case(&mut ro, &mut c));

    // start_new_line above & below (plain, '{', ':')
    let mut b = buf("  fn a() {");
    b.indent_style = IndentStyle::Spaces(2);
    let mut c = CaretSet::single(5);
    assert!(start_new_line(&mut b, &mut c, true));
    assert_eq!(b.text(), "  \n  fn a() {");
    assert_eq!(c.primary().head, 2);

    c = CaretSet::single(8); // on "  fn a() {"
    assert!(start_new_line(&mut b, &mut c, false));
    assert_eq!(b.text(), "  \n  fn a() {\n    ");

    let mut b2 = buf("  plain\n  def f():");
    b2.indent_style = IndentStyle::Spaces(2);
    let mut c2 = CaretSet::single(4);
    assert!(start_new_line(&mut b2, &mut c2, false));
    assert_eq!(b2.text(), "  plain\n  \n  def f():");
    c2 = CaretSet::single(15);
    assert!(start_new_line(&mut b2, &mut c2, false));
    assert_eq!(b2.text(), "  plain\n  \n  def f():\n    ");

    // toggle_case: word at caret, selection, no-word, digits-only, multi-caret same word, Unicode ß -> SS
    let mut tc = buf("hello 123   ");
    let mut tcc = CaretSet::single(2);
    assert!(toggle_case(&mut tc, &mut tcc));
    assert_eq!(tc.text(), "HELLO 123   ");
    assert!(toggle_case(&mut tc, &mut tcc));
    assert_eq!(tc.text(), "hello 123   ");

    // Digits only -> no change -> false
    tcc = CaretSet::single(7);
    assert!(!toggle_case(&mut tc, &mut tcc));
    // Whitespace -> None -> false
    tcc = CaretSet::single(11);
    assert!(!toggle_case(&mut tc, &mut tcc));

    // Regression: two empty carets in same word must not double-edit
    let mut dup = buf("hello");
    let mut dupc = CaretSet::from_carets(vec![Caret::point(1), Caret::point(3)], 0, false);
    assert!(toggle_case(&mut dup, &mut dupc));
    assert_eq!(dup.text(), "HELLO");

    // Regression: Unicode length-changing uppercase (ß -> SS) shifts multi-carets accurately
    let mut uni = buf("ß ß");
    let mut unic = CaretSet::from_carets(
        vec![Caret::selection(0, 1), Caret::selection(2, 3)],
        0,
        false,
    );
    assert!(toggle_case(&mut uni, &mut unic));
    assert_eq!(uni.text(), "SS SS");
    assert_eq!(unic.as_slice()[0].range(), (0, 2));
    assert_eq!(unic.as_slice()[1].range(), (3, 5));
}

#[test]
fn toggle_line_comment_and_indent_unindent() {
    let mut ro = buf("let a = 1;");
    ro.read_only = true;
    let mut c = CaretSet::single(0);
    assert!(!toggle_line_comment(&mut ro, &mut c, "//"));
    assert!(!indent_or_unindent(&mut ro, &mut c, false));
    ro.read_only = false;
    assert!(!toggle_line_comment(&mut ro, &mut c, ""));

    // Regression: uncommenting short line moves down 1 line without skipping line 1
    let mut b = buf("// a\nb\nc");
    let mut c = CaretSet::single(4); // end of "// a"
    assert!(toggle_line_comment(&mut b, &mut c, "//"));
    assert_eq!(b.text(), "a\nb\nc");
    assert_eq!(b.char_to_line_col(c.primary().head).0, 1);

    // Uncomment without trailing space (`#foo`) and multi-line with blank line
    let mut py = buf("#foo\n\n# bar\n");
    let mut pyc = CaretSet::from_carets(vec![Caret::selection(0, 12)], 0, false);
    assert!(toggle_line_comment(&mut py, &mut pyc, "#"));
    assert_eq!(py.text(), "foo\n\nbar\n");

    // Regression: single blank line commenting works for both `//` and `<!--`
    let mut blank = buf("");
    let mut bc = CaretSet::single(0);
    assert!(toggle_line_comment(&mut blank, &mut bc, "//"));
    assert_eq!(blank.text(), "// ");

    let mut blank_html = buf("  ");
    let mut bhc = CaretSet::single(2);
    assert!(toggle_line_comment(&mut blank_html, &mut bhc, "<!--"));
    assert_eq!(blank_html.text(), "  <!-- -->");

    // Mixed commented/uncommented multi-line comments all lines (';' prefix)
    let mut mix = buf("; a\nb\n");
    let mut mixc = CaretSet::from_carets(vec![Caret::selection(0, 6)], 0, false);
    assert!(toggle_line_comment(&mut mix, &mut mixc, ";"));
    assert_eq!(mix.text(), "; ; a\n; b\n");

    // HTML tight comment unwrap (`<!--x-->`), wrap non-empty, & multi-line all-blank HTML returns false
    let mut html = buf("<!--x-->");
    let mut hc = CaretSet::single(0);
    assert!(toggle_line_comment(&mut html, &mut hc, "<!--"));
    assert_eq!(html.text(), "x");
    hc = CaretSet::single(0);
    assert!(toggle_line_comment(&mut html, &mut hc, "<!--"));
    assert_eq!(html.text(), "<!-- x -->");

    let mut blanks_html = buf("\n\n");
    let mut bh2 = CaretSet::from_carets(vec![Caret::selection(0, 2)], 0, false);
    assert!(!toggle_line_comment(&mut blanks_html, &mut bh2, "<!--"));

    // indent_or_unindent: empty caret insert, multi-line selection indent, unindent spaces/tabs/none
    let mut ind = buf("a\nb\nc");
    ind.indent_style = IndentStyle::Spaces(2);
    let mut ic = CaretSet::single(0);
    assert!(indent_or_unindent(&mut ind, &mut ic, false));
    assert_eq!(ind.text(), "  a\nb\nc");

    ic = CaretSet::from_carets(vec![Caret::selection(0, 6)], 0, false); // lines 0..=1 ("  a\nb\n")
    assert!(indent_or_unindent(&mut ind, &mut ic, false));
    assert_eq!(ind.text(), "    a\n  b\nc");
    assert!(indent_or_unindent(&mut ind, &mut ic, true));
    assert_eq!(ind.text(), "  a\nb\nc");

    // Unindent tab and line with no leading whitespace
    let mut tabb = buf("\tfoo\nbar");
    let mut tabc = CaretSet::from_carets(vec![Caret::selection(0, 8)], 0, false);
    assert!(indent_or_unindent(&mut tabb, &mut tabc, true));
    assert_eq!(tabb.text(), "foo\nbar");
    // Second unindent has nothing to remove -> false
    assert!(!indent_or_unindent(&mut tabb, &mut tabc, true));
}

#[test]
fn occurrences_clone_caret_rectangular_braces_and_line_transforms() {
    // add_next_occurrence, unselect_occurrence, select_all_occurrences
    let ws_buf = buf("   foo");
    let mut ws_c = CaretSet::single(1);
    assert!(!add_next_occurrence(&ws_buf, &mut ws_c));
    assert!(!select_all_occurrences(&ws_buf, &mut ws_c));

    let b = buf("foo bar foo baz foo");
    // Select first "foo" then skip already-selected second "foo" to find third "foo" (regression)
    let mut c = CaretSet::from_carets(
        vec![Caret::selection(0, 3), Caret::selection(8, 11)],
        0,
        false,
    );
    assert!(add_next_occurrence(&b, &mut c));
    assert_eq!(c.len(), 3);
    assert_eq!(c.as_slice()[2].range(), (16, 19));
    // All occurrences already selected -> false
    assert!(!add_next_occurrence(&b, &mut c));

    // Wrap-around search skipping an already-selected match at the start
    let mut c_wrap = CaretSet::from_carets(
        vec![Caret::selection(0, 3), Caret::selection(16, 19)],
        1,
        false,
    );
    assert!(add_next_occurrence(&b, &mut c_wrap));
    assert_eq!(c_wrap.len(), 3);
    assert_eq!(c_wrap.as_slice()[1].range(), (8, 11));
    assert!(unselect_occurrence(&mut c_wrap));
    assert_eq!(c_wrap.len(), 2);
    assert!(unselect_occurrence(&mut c_wrap));
    assert!(!unselect_occurrence(&mut c_wrap));

    // select_all_occurrences with UTF-8 multi-byte selection
    let ub = buf("🚀 x 🚀 y 🚀");
    let mut uc = CaretSet::from_carets(vec![Caret::selection(0, 1)], 0, false);
    assert!(select_all_occurrences(&ub, &mut uc));
    assert_eq!(uc.len(), 3);

    // rectangular_select (downward, upward, and OOB below EOF regression)
    let lb = buf("long_line_1\nhi\nlong_line_3");
    let mut rc = CaretSet::single(0);
    rectangular_select(&lb, &mut rc, (0, 2), (2, 0));
    assert!(rc.column_mode);
    assert_eq!(rc.len(), 3);
    assert_eq!(rc.primary_index(), 2);
    rectangular_select(&lb, &mut rc, (2, 0), (0, 2));
    assert_eq!(rc.primary_index(), 0);
    rectangular_select(&lb, &mut rc, (10, 0), (15, 3));
    assert_eq!(rc.len(), 1);

    // matching_brace_pos & enclosing_block_bounds
    let empty = buf("");
    assert_eq!(matching_brace_pos(&empty, 0), None);
    let code = buf("fn f() { let a = [1, (2 + 3)]; { inner } } (unmatched");
    assert_eq!(matching_brace_pos(&code, 4), Some(5)); // ( -> )
    assert_eq!(matching_brace_pos(&code, 6), Some(4)); // adjacent char_idx - 1 is ')'
    assert_eq!(matching_brace_pos(&code, 17), Some(28)); // [ -> ]
    assert_eq!(matching_brace_pos(&code, 28), Some(17)); // ] -> [
    assert_eq!(matching_brace_pos(&code, 7), Some(41)); // { -> }
    assert_eq!(matching_brace_pos(&code, 41), Some(7)); // } -> {
    assert_eq!(matching_brace_pos(&code, 43), None); // unmatched '('
    assert_eq!(matching_brace_pos(&code, 0), None); // non-brace
    assert_eq!(matching_brace_pos(&code, 999), None); // OOB safety regression
                                                      // Enclosing block skips sibling `{ inner }` and finds outer `{ ... }`; unmatched `{` returns None
    assert_eq!(enclosing_block_bounds(&code, 41), Some((7, 41)));
    assert_eq!(enclosing_block_bounds(&code, 2), None);
    let unclosed = buf("{ no close");
    assert_eq!(enclosing_block_bounds(&unclosed, 5), None);

    // Line transforms: sort asc/desc, reverse, dedup, convert indents (preserving trailing \n!)
    let mut tb = buf("cherry\nApple\nbanana\nApple\n");
    let mut tc = CaretSet::single(0);
    assert!(sort_lines_asc(&mut tb, &mut tc));
    assert_eq!(tb.text(), "Apple\nApple\nbanana\ncherry\n");
    assert!(!sort_lines_asc(&mut tb, &mut tc)); // already sorted -> false
    assert!(delete_duplicate_lines(&mut tb, &mut tc));
    assert_eq!(tb.text(), "Apple\nbanana\ncherry\n");
    assert!(sort_lines_desc(&mut tb, &mut tc));
    assert_eq!(tb.text(), "cherry\nbanana\nApple\n");
    assert!(reverse_lines(&mut tb, &mut tc));
    assert_eq!(tb.text(), "Apple\nbanana\ncherry\n");

    // Selection subset transform with e_col == 0
    let mut sub = buf("z\na\nb\n");
    let mut subc = CaretSet::from_carets(vec![Caret::selection(0, 4)], 0, false); // "z\na\n"
    assert!(sort_lines_asc(&mut sub, &mut subc));
    assert_eq!(sub.text(), "a\nz\nb\n");

    // convert_indents_to_spaces & convert_indents_to_tabs + read_only guard
    let mut ib = buf("\tfoo\n\t\t日本語\n");
    ib.indent_style = IndentStyle::Tabs(4);
    let mut ic = CaretSet::single(0);
    ib.read_only = true;
    assert!(!convert_indents_to_spaces(&mut ib, &mut ic));
    assert_eq!(ib.indent_style, IndentStyle::Tabs(4));
    assert!(!convert_indents_to_tabs(&mut ib, &mut ic));
    ib.read_only = false;

    assert!(convert_indents_to_spaces(&mut ib, &mut ic));
    assert_eq!(ib.text(), "    foo\n        日本語\n");
    assert_eq!(ib.indent_style, IndentStyle::Spaces(4));
    assert!(convert_indents_to_tabs(&mut ib, &mut ic));
    assert_eq!(ib.text(), "\tfoo\n\t\t日本語\n");
    assert_eq!(ib.indent_style, IndentStyle::Tabs(4));
}

#[test]
fn toggle_line_comment_supports_css_block_wrap_and_json_noop() {
    let mut css = TextBuffer::from_str(BufferId(1), "style.css", "  color: red;\n");
    let mut carets = CaretSet::single(2);
    assert!(toggle_line_comment(&mut css, &mut carets, "/*"));
    assert_eq!(css.text(), "  /* color: red; */\n");
    carets = CaretSet::single(2);
    assert!(toggle_line_comment(&mut css, &mut carets, "/*"));
    assert_eq!(css.text(), "  color: red;\n");

    let mut json = TextBuffer::from_str(BufferId(2), "data.json", "{\"a\": 1}\n");
    let mut jcarets = CaretSet::single(0);
    assert!(!toggle_line_comment(&mut json, &mut jcarets, ""));
    assert_eq!(json.text(), "{\"a\": 1}\n");
}

#[test]
fn delete_duplicate_lines_keeps_selection_bounded_before_untouched_line() {
    let mut b = buf("red\nred\nblue\nKEEP\nTAIL\n");
    let mut c = CaretSet::single(0);
    // Simulate Shift+Down three times: selects "red\nred\nblue\n", ending right before KEEP
    for _ in 0..3 {
        move_carets(&b, &mut c, MoveDir::Down, true, false);
    }
    assert_eq!(c.primary().range(), (0, 13));
    assert!(delete_duplicate_lines(&mut b, &mut c));
    assert_eq!(b.text(), "red\nblue\nKEEP\nTAIL\n");
    assert_eq!(
        c.primary().range(),
        (0, 9),
        "selection must cover only 'red\\nblue\\n' and stop immediately before 'KEEP'"
    );
    // Typing over selection preserves KEEP
    assert!(insert_text(&mut b, &mut c, "X", false));
    assert_eq!(b.text(), "XKEEP\nTAIL\n");
}

#[test]
fn move_lines_redo_restores_moved_caret_and_bookmarks_follow_through_undo_redo() {
    let mut b = buf("one\ntwo\nthree\nfour\n");
    // Bookmark `two` (line 1) and `four` (line 3)
    assert!(b.toggle_bookmark(1));
    assert!(b.toggle_bookmark(3));
    let mut c = CaretSet::single(b.line_col_to_char(1, 0)); // start of `two`

    // Move `two` down to line 2
    assert!(move_lines(&mut b, &mut c, false));
    assert_eq!(b.text(), "one\nthree\ntwo\nfour\n");
    assert_eq!(b.char_to_line_col(c.primary().head), (2, 0));
    assert_eq!(
        b.bookmarks.iter().copied().collect::<Vec<_>>(),
        vec![2, 3],
        "bookmark on 'two' must follow it to line 2 while 'four' stays on line 3"
    );

    // Undo restores text, caret on line 1, and bookmark back on line 1
    assert!(b.undo(&mut c));
    assert_eq!(b.text(), "one\ntwo\nthree\nfour\n");
    assert_eq!(b.char_to_line_col(c.primary().head), (1, 0));
    assert_eq!(b.bookmarks.iter().copied().collect::<Vec<_>>(), vec![1, 3]);

    // Redo restores text, caret on line 2 (`two`), and bookmark on line 2 (`two`)
    assert!(b.redo(&mut c));
    assert_eq!(b.text(), "one\nthree\ntwo\nfour\n");
    assert_eq!(
        b.char_to_line_col(c.primary().head),
        (2, 0),
        "Redo must restore the post-move caret on 'two' (line 2)"
    );
    assert_eq!(b.bookmarks.iter().copied().collect::<Vec<_>>(), vec![2, 3]);

    // Typing 'x' produces 'xtwo' on line 2
    assert!(insert_text(&mut b, &mut c, "x", false));
    assert_eq!(b.text(), "one\nthree\nxtwo\nfour\n");
}

#[test]
fn convert_indents_preserves_visual_column_for_mixed_space_and_tab() {
    let mut b = buf(" \tfirst\n    second\n\t \tthird\n");
    b.indent_style = IndentStyle::Spaces(4);
    let mut c = CaretSet::single(0);
    assert!(convert_indents_to_spaces(&mut b, &mut c));
    assert_eq!(
        b.text(),
        "    first\n    second\n        third\n",
        "space+tab at width 4 must expand to 4 spaces total, preserving visual alignment"
    );

    // Roundtrip to tabs also respects visual stops
    assert!(convert_indents_to_tabs(&mut b, &mut c));
    assert_eq!(b.text(), "\tfirst\n\tsecond\n\t\tthird\n");
}

#[test]
fn delete_line_at_eof_preserves_preceding_line_newline() {
    let mut b = buf("x\nlast\n");
    let mut c = CaretSet::single(b.line_col_to_char(1, 0)); // on `last`
    assert!(delete_line(&mut b, &mut c));
    assert_eq!(
        b.text(),
        "x\n",
        "deleting 'last\\n' must NOT strip the preceding newline belonging to 'x'"
    );
}

#[test]
fn paste_indent_css_comment_multicaret_and_brace_nav_regressions() {
    // Bug 08: Pasting a top-level Python block at column 1 preserves 4-space body indentation
    let py_block = "if cond:\n    a = 1\n    b = 2";
    let mut py_col1 = buf("\n");
    let mut py_c1 = CaretSet::single(0);
    assert!(paste_payload_smart(
        &mut py_col1,
        &mut py_c1,
        &ClipboardPayload::plain(py_block.into()),
        false,
        false
    ));
    assert_eq!(
        py_col1.text(),
        "if cond:\n    a = 1\n    b = 2\n",
        "pasting top-level Python block at col 1 must keep body indented"
    );

    // Also pasting a top-level Python block at 4-space indent indents body to 8 spaces
    let mut py_ind = buf("def f():\n    ");
    let mut py_c2 = CaretSet::single(py_ind.len_chars());
    assert!(paste_payload_smart(
        &mut py_ind,
        &mut py_c2,
        &ClipboardPayload::plain(py_block.into()),
        false,
        false
    ));
    assert_eq!(
        py_ind.text(),
        "def f():\n    if cond:\n        a = 1\n        b = 2"
    );

    // Bug 09: CSS comment toggle round-trip preserves trailing spaces
    let mut css = buf("  color: red;   \n  margin: 0;  \n");
    let mut css_c = CaretSet::single(2);
    assert!(toggle_line_comment(&mut css, &mut css_c, "/*"));
    assert_eq!(css.text(), "  /* color: red; */   \n  margin: 0;  \n");
    css_c = CaretSet::single(2);
    assert!(toggle_line_comment(&mut css, &mut css_c, "/*"));
    assert_eq!(css.text(), "  color: red;   \n  margin: 0;  \n");

    // Bug 14: Start New Line applies to all carets and retains all carets
    let mut nl_buf = buf("cat\ncat\ncat");
    let mut nl_c = CaretSet::from_carets(
        vec![
            Caret::selection(0, 3),
            Caret::selection(4, 7),
            Caret::selection(8, 11),
        ],
        2,
        false,
    );
    assert!(start_new_line(&mut nl_buf, &mut nl_c, false));
    assert_eq!(nl_buf.text(), "cat\n\ncat\n\ncat\n");
    assert_eq!(nl_c.len(), 3);
    assert_eq!(nl_buf.char_to_line_col(nl_c.as_slice()[0].head), (1, 0));
    assert_eq!(nl_buf.char_to_line_col(nl_c.as_slice()[1].head), (3, 0));
    assert_eq!(nl_buf.char_to_line_col(nl_c.as_slice()[2].head), (5, 0));
    assert!(nl_buf.undo(&mut nl_c));
    assert_eq!(nl_buf.text(), "cat\ncat\ncat");
    assert_eq!(nl_c.len(), 3);

    // Multi-caret start_new_line above
    let mut nl_above = buf("  a\n  b");
    let mut nl_ac = CaretSet::from_carets(vec![Caret::point(2), Caret::point(6)], 0, false);
    assert!(start_new_line(&mut nl_above, &mut nl_ac, true));
    assert_eq!(nl_above.text(), "  \n  a\n  \n  b");
    assert_eq!(nl_ac.len(), 2);

    // Bug 15: Duplicate Line with two empty carets on same line duplicates the line ONCE
    let mut dup_buf = buf("cat cat");
    let mut dup_c = CaretSet::from_carets(vec![Caret::point(3), Caret::point(7)], 1, false);
    assert!(duplicate_line_or_selection(&mut dup_buf, &mut dup_c));
    assert_eq!(dup_buf.text(), "cat cat\ncat cat");
    assert_eq!(dup_c.len(), 2);
    assert_eq!(dup_buf.char_to_line_col(dup_c.as_slice()[0].head), (1, 3));
    assert_eq!(dup_buf.char_to_line_col(dup_c.as_slice()[1].head), (1, 7));

    // Bug 17: Filtered brace & enclosing block navigation ignore non-code braces
    let rust_src = "fn demo() {\n    let s = \"}\";\n    // {\n    let x = 1;\n}\n";
    let rb = buf(rust_src);
    let open_idx = rust_src.find('{').unwrap();
    let str_close_idx = rust_src.find("\"}\"").unwrap() + 1;
    let cmt_open_idx = rust_src.find("// {").unwrap() + 3;
    let real_close_idx = rust_src.rfind('}').unwrap();
    let line4_idx = rb.line_col_to_char(3, 4);
    let is_code = |pos: usize| pos != str_close_idx && pos != cmt_open_idx;
    assert_eq!(
        matching_brace_pos_filtered(&rb, open_idx, is_code),
        Some(real_close_idx)
    );
    assert_eq!(
        enclosing_block_bounds_filtered(&rb, line4_idx, is_code),
        Some((open_idx, real_close_idx))
    );
}

#[test]
fn toggle_line_comment_preserves_selection_span_on_comment_and_uncomment() {
    let mut b = buf("let a = 1;\nlet b = 2;");
    let mut c = CaretSet::from_carets(vec![Caret::selection(0, 21)], 0, false);
    assert!(toggle_line_comment(&mut b, &mut c, "//"));
    assert_eq!(b.text(), "// let a = 1;\n// let b = 2;");
    assert_eq!(c.primary().range(), (0, 27));

    assert!(toggle_line_comment(&mut b, &mut c, "//"));
    assert_eq!(b.text(), "let a = 1;\nlet b = 2;");
    assert_eq!(c.primary().range(), (0, 21));

    // Block wrap keeps inner selection anchored to the selected word
    let mut mb = buf("  hello world\n");
    let mut mc = CaretSet::from_carets(vec![Caret::selection(8, 13)], 0, false);
    assert!(toggle_line_comment(&mut mb, &mut mc, "<!--"));
    assert_eq!(mb.text(), "  <!-- hello world -->\n");
    let (s, e) = mc.primary().range();
    assert_eq!(mb.rope.slice(s..e).to_string(), "world");
    assert!(toggle_line_comment(&mut mb, &mut mc, "<!--"));
    assert_eq!(mb.text(), "  hello world\n");
    let (s2, e2) = mc.primary().range();
    assert_eq!(mb.rope.slice(s2..e2).to_string(), "world");
}

#[test]
fn move_lines_emits_localized_undo_edit_not_whole_file() {
    let mut b = buf("keep0\nkeep1\nalpha\nbeta\nkeep4\nkeep5\n");
    let mut c = CaretSet::single(b.line_col_to_char(3, 1)); // "b|eta"
    assert!(move_lines(&mut b, &mut c, true));
    assert_eq!(b.text(), "keep0\nkeep1\nbeta\nalpha\nkeep4\nkeep5\n");
    // Only the two swapped lines should appear in pending syntax edits (not line 0..5)
    let (_base, byte_edits, reset) = b.take_pending_syntax_edits();
    assert!(!reset || byte_edits.is_empty());
    // Move down again after taking pending edits so syntax_tree_reset is false
    assert!(move_lines(&mut b, &mut c, false));
    assert_eq!(b.text(), "keep0\nkeep1\nalpha\nbeta\nkeep4\nkeep5\n");
    let (_base2, byte_edits2, reset2) = b.take_pending_syntax_edits();
    assert!(!reset2);
    assert_eq!(byte_edits2.len(), 1);
    assert_eq!(byte_edits2[0].start_row, 2);
    assert_eq!(byte_edits2[0].old_end_row, 3);
    assert_eq!(byte_edits2[0].new_end_row, 3);
}
