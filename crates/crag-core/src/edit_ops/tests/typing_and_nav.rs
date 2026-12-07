use super::super::*;
use super::buf;
use crate::buffer::IndentStyle;
use crate::caret::{Caret, CaretSet};

#[test]
fn insert_text_smart_keys_pairs_surround_overtype_and_multicaret() {
    let mut b = buf("hello");
    b.read_only = true;
    let mut c = CaretSet::single(0);
    assert!(!insert_text(&mut b, &mut c, "x", true));
    b.read_only = false;
    assert!(!insert_text(&mut b, &mut c, "", true));

    // Auto-pair all delimiters at EOF
    for (open, pair) in [
        ("(", "()"),
        ("[", "[]"),
        ("{", "{}"),
        ("\"", "\"\""),
        ("'", "''"),
        ("`", "``"),
    ] {
        let mut tb = buf("");
        let mut tc = CaretSet::single(0);
        assert!(insert_text(&mut tb, &mut tc, open, true));
        assert_eq!(tb.text(), pair);
        assert_eq!(tc.primary().head, 1);
        // Overtype closing delimiter advances caret without duplicating
        let close = &pair[1..];
        assert!(insert_text(&mut tb, &mut tc, close, true));
        assert_eq!(tb.text(), pair);
        assert_eq!(tc.primary().head, 2);
    }

    // Escaped quote does NOT overtype
    let mut eb = buf("\\\"");
    let mut ec = CaretSet::single(1);
    assert!(insert_text(&mut eb, &mut ec, "\"", true));
    assert_eq!(eb.text(), "\\\"\"");

    // Auto-pair suppressed before word char and quotes suppressed after alphanumeric
    let mut qb = buf("don");
    let mut qc = CaretSet::single(3);
    assert!(insert_text(&mut qb, &mut qc, "'", true));
    assert_eq!(qb.text(), "don'");
    let mut wb = buf("abc");
    let mut wc = CaretSet::single(0);
    assert!(insert_text(&mut wb, &mut wc, "(", true));
    assert_eq!(wb.text(), "(abc");

    // Auto-pair allowed before closing delim / comma / whitespace
    let mut sb = buf("a,)");
    let mut sc = CaretSet::single(1);
    assert!(insert_text(&mut sb, &mut sc, "(", true));
    assert_eq!(sb.text(), "a(),)");

    // Surround selection keeps inner text selected
    let mut sur = buf("hello 🚀");
    let mut sur_c = CaretSet::from_carets(vec![Caret::selection(0, 7)], 0, false);
    assert!(insert_text(&mut sur, &mut sur_c, "\"", true));
    assert_eq!(sur.text(), "\"hello 🚀\"");
    assert_eq!(sur_c.primary().range(), (1, 8));

    // Multi-caret mixed insert + overtype + multi-char insert with smart_keys=false
    let mut mb = buf("a) b)");
    let mut mc = CaretSet::from_carets(vec![Caret::point(0), Caret::point(4)], 0, false);
    assert!(insert_text(&mut mb, &mut mc, ")", true));
    assert_eq!(mb.text(), ")a) b)");
    assert_eq!(mc.as_slice()[0].head, 1);
    assert_eq!(mc.as_slice()[1].head, 6);

    // Multi-char insert (Atomic undo group)
    b = buf("日本語");
    c = CaretSet::single(1);
    assert!(insert_text(&mut b, &mut c, "🌟\nテスト", false));
    assert_eq!(b.text(), "日🌟\nテスト本語");
    assert_eq!(c.primary().head, 6);
}

#[test]
fn insert_newline_smart_blocks_indents_and_selections() {
    let mut ro = buf("fn a() {}");
    ro.read_only = true;
    let mut rc = CaretSet::single(8);
    assert!(!insert_newline_smart(&mut ro, &mut rc));

    // Expand `{|}` into indented block
    let mut b = buf("  fn a() {}");
    b.indent_style = IndentStyle::Spaces(4);
    let mut c = CaretSet::single(10); // between { and }
    assert!(insert_newline_smart(&mut b, &mut c));
    assert_eq!(b.text(), "  fn a() {\n      \n  }");
    assert_eq!(c.primary().head, 17);

    // Expand `[|]` and `(|)`
    let mut b2 = buf("[\n]");
    let mut c2 = CaretSet::single(1);
    assert!(insert_newline_smart(&mut b2, &mut c2));
    assert_eq!(b2.text(), "[\n    \n]");

    let mut b3 = buf("call()");
    let mut c3 = CaretSet::single(5);
    assert!(insert_newline_smart(&mut b3, &mut c3));
    assert_eq!(b3.text(), "call(\n    \n)");

    // Opens block with ':', '{', '[', '(' (not immediately closed) and multi-caret
    let mut py = buf("  if ok:");
    py.indent_style = IndentStyle::Spaces(2);
    let mut pyc = CaretSet::single(8);
    assert!(insert_newline_smart(&mut py, &mut pyc));
    assert_eq!(py.text(), "  if ok:\n    ");

    let mut ob = buf("let a = [\nlet b = (");
    ob.indent_style = IndentStyle::Spaces(2);
    let mut obc = CaretSet::from_carets(vec![Caret::point(9), Caret::point(19)], 0, false);
    assert!(insert_newline_smart(&mut ob, &mut obc));
    assert_eq!(ob.text(), "let a = [\n  \nlet b = (\n  ");

    // Plain indented line preserves base indent
    let mut pl = buf("    let x = 1;");
    let mut plc = CaretSet::single(14);
    assert!(insert_newline_smart(&mut pl, &mut plc));
    assert_eq!(pl.text(), "    let x = 1;\n    ");

    // Regression: replacing selection inside `{ hello }` detects closing `}`
    let mut selb = buf("  { hello }");
    selb.indent_style = IndentStyle::Spaces(2);
    let mut selc = CaretSet::from_carets(vec![Caret::selection(3, 10)], 0, false);
    assert!(insert_newline_smart(&mut selb, &mut selc));
    assert_eq!(selb.text(), "  {\n    \n  }");

    // Regression: multi-line selection ending before `}` on next line
    let mut msb = buf("{\n  foo\n}");
    msb.indent_style = IndentStyle::Spaces(2);
    let mut msc = CaretSet::from_carets(vec![Caret::selection(1, 8)], 0, false);
    assert!(insert_newline_smart(&mut msb, &mut msc));
    assert_eq!(msb.text(), "{\n  \n}");

    // Regression: splitting inside leading whitespace does not duplicate indent
    let mut wsb = buf("    hello");
    let mut wsc = CaretSet::single(2);
    assert!(insert_newline_smart(&mut wsb, &mut wsc));
    assert_eq!(wsb.text(), "  \n    hello");
}

#[test]
fn backspace_delete_forward_and_word_deletes() {
    // Read-only checks
    let mut ro = buf("hello");
    ro.read_only = true;
    let mut c = CaretSet::single(2);
    assert!(!backspace(&mut ro, &mut c, true));
    assert!(!delete_forward(&mut ro, &mut c));
    assert!(!delete_word_backward(&mut ro, &mut c, false));
    assert!(!delete_word_forward(&mut ro, &mut c, false));

    // Backspace at 0 -> false
    let mut b = buf("abc");
    let mut c = CaretSet::single(0);
    assert!(!backspace(&mut b, &mut c, true));

    // Smart unindent at exact tab-stop (4 spaces) and partial tab-stop (6 spaces -> 4)
    let mut b = buf("      x");
    b.indent_style = IndentStyle::Spaces(4);
    let mut c = CaretSet::single(6);
    assert!(backspace(&mut b, &mut c, true));
    assert_eq!(b.text(), "    x");
    assert_eq!(c.primary().head, 4);
    assert!(backspace(&mut b, &mut c, true));
    assert_eq!(b.text(), "x");
    assert_eq!(c.primary().head, 0);

    // Non-space prefix deletes 1 char
    let mut b = buf("a x");
    let mut c = CaretSet::single(2);
    assert!(backspace(&mut b, &mut c, true));
    assert_eq!(b.text(), "ax");

    // smart_keys = false deletes 1 char even inside ()
    let mut b = buf("()");
    let mut c = CaretSet::single(1);
    assert!(backspace(&mut b, &mut c, false));
    assert_eq!(b.text(), ")");

    // Regression: adjacent carets on `(|)|` must not panic
    let mut b = buf("()");
    let mut c = CaretSet::from_carets(vec![Caret::point(1), Caret::point(2)], 0, false);
    assert!(backspace(&mut b, &mut c, true));
    assert_eq!(b.text(), "");
    assert_eq!(c.len(), 1);
    assert_eq!(c.primary().head, 0);

    // Regression: two carets in leading whitespace must not panic or corrupt
    let mut b = buf("    ");
    b.indent_style = IndentStyle::Spaces(4);
    let mut c = CaretSet::from_carets(vec![Caret::point(2), Caret::point(4)], 0, false);
    assert!(backspace(&mut b, &mut c, true));
    assert_eq!(b.text(), "");

    // delete_forward at EOF -> false; multi-caret with one at EOF
    let mut b = buf("ab");
    let mut c = CaretSet::single(2);
    assert!(!delete_forward(&mut b, &mut c));
    c = CaretSet::from_carets(vec![Caret::point(0), Caret::point(2)], 0, false);
    assert!(delete_forward(&mut b, &mut c));
    assert_eq!(b.text(), "b");

    // delete_word_backward & delete_word_forward (subword true/false)
    let mut b = buf("camelCaseWord");
    let mut c = CaretSet::single(13);
    assert!(delete_word_backward(&mut b, &mut c, true));
    assert_eq!(b.text(), "camelCase");
    c = CaretSet::single(0);
    assert!(delete_word_forward(&mut b, &mut c, true));
    assert_eq!(b.text(), "Case");

    // Regression: multiple carets inside same word must normalize and not panic
    let mut b = buf("hello");
    let mut c = CaretSet::from_carets(vec![Caret::point(2), Caret::point(4)], 0, false);
    assert!(delete_word_backward(&mut b, &mut c, false));
    assert_eq!(b.text(), "o");

    let mut b = buf("hello");
    let mut c = CaretSet::from_carets(vec![Caret::point(1), Caret::point(3)], 0, false);
    assert!(delete_word_forward(&mut b, &mut c, false));
    assert_eq!(b.text(), "h");

    // delete_to_line_start: mid-line, col 0 no-op, selection, multi-caret with col 0, and undo
    let mut b = buf("alpha\nbeta gamma");
    let mut c = CaretSet::single(10); // "alpha\nbeta| gamma"
    assert!(delete_to_line_start(&mut b, &mut c));
    assert_eq!(b.text(), "alpha\n gamma");
    assert_eq!(c.primary().head, 6);
    assert!(b.undo(&mut c));
    assert_eq!(b.text(), "alpha\nbeta gamma");

    // At col 0 of a line -> returns false
    let mut c_col0 = CaretSet::single(6);
    assert!(!delete_to_line_start(&mut b, &mut c_col0));

    // Multi-caret: one at col 0 of line 1, one mid-line 0
    let mut b = buf("hello world\nsecond");
    let mut c = CaretSet::from_carets(vec![Caret::point(5), Caret::point(12)], 0, false);
    assert!(delete_to_line_start(&mut b, &mut c));
    assert_eq!(b.text(), " world\nsecond");
}

#[test]
fn move_carets_all_directions_extend_subword_and_smart_home() {
    let b = buf("  helloWorld\nshort\n    🚀日本語 line\nend");
    let mut c = CaretSet::single(0);

    // Smart Home toggles between first non-ws (col 2) and col 0
    move_carets(&b, &mut c, MoveDir::LineStart, false, false);
    assert_eq!(c.primary().head, 2);
    move_carets(&b, &mut c, MoveDir::LineStart, false, false);
    assert_eq!(c.primary().head, 0);

    // WordRight with subword=true and extend=true
    move_carets(&b, &mut c, MoveDir::WordRight, false, true); // skips "  " -> 2
    assert_eq!(c.primary().head, 2);
    move_carets(&b, &mut c, MoveDir::WordRight, true, true); // selects "hello" -> 2..7
    assert_eq!(c.primary().range(), (2, 7));

    // Left without extend collapses selection to start; Right without extend collapses to end
    move_carets(&b, &mut c, MoveDir::Right, false, false);
    assert_eq!(c.primary().range(), (7, 7));
    move_carets(&b, &mut c, MoveDir::WordLeft, true, true);
    assert_eq!(c.primary().range(), (2, 7));
    move_carets(&b, &mut c, MoveDir::Left, false, false);
    assert_eq!(c.primary().range(), (2, 2));

    // Left / Right char stepping
    move_carets(&b, &mut c, MoveDir::Left, false, false);
    assert_eq!(c.primary().head, 1);
    move_carets(&b, &mut c, MoveDir::Right, false, false);
    assert_eq!(c.primary().head, 2);

    // LineEnd & preferred_col preserved across shorter line on Down/Up
    move_carets(&b, &mut c, MoveDir::LineEnd, false, false);
    assert_eq!(b.char_to_line_col(c.primary().head), (0, 12));
    move_carets(&b, &mut c, MoveDir::Down, false, false);
    assert_eq!(b.char_to_line_col(c.primary().head), (1, 5)); // clamped to "short"
    move_carets(&b, &mut c, MoveDir::Down, false, false);
    assert_eq!(b.char_to_line_col(c.primary().head), (2, 8)); // preferred visual col 12 -> char 8 across 🚀日本語!
    move_carets(&b, &mut c, MoveDir::Up, false, false);
    assert_eq!(b.char_to_line_col(c.primary().head), (1, 5));
    move_carets(&b, &mut c, MoveDir::Up, false, false);
    assert_eq!(b.char_to_line_col(c.primary().head), (0, 12));
    // Up on line 0 goes to 0
    move_carets(&b, &mut c, MoveDir::Up, false, false);
    assert_eq!(c.primary().head, 0);

    // PageDown / PageUp / DocEnd / DocStart / Down on last line
    move_carets(&b, &mut c, MoveDir::PageDown(2), false, false);
    assert_eq!(b.char_to_line_col(c.primary().head).0, 2);
    move_carets(&b, &mut c, MoveDir::PageUp(0), false, false); // n.max(1)
    assert_eq!(b.char_to_line_col(c.primary().head).0, 1);
    move_carets(&b, &mut c, MoveDir::DocEnd, false, false);
    assert_eq!(c.primary().head, b.len_chars());
    move_carets(&b, &mut c, MoveDir::Down, false, false);
    assert_eq!(c.primary().head, b.len_chars());
    move_carets(&b, &mut c, MoveDir::DocStart, false, false);
    assert_eq!(c.primary().head, 0);
}

#[test]
fn grapheme_stepping_deletion_and_tabbed_rectangular_select() {
    // ZWJ family emoji + combining acute accent
    let mut b = buf("a👨\u{200D}👩\u{200D}👧\u{200D}👦e\u{0301}z");
    let mut c = CaretSet::single(0);
    move_carets(&b, &mut c, MoveDir::Right, false, false);
    assert_eq!(c.primary().head, 1);
    move_carets(&b, &mut c, MoveDir::Right, false, false);
    assert_eq!(c.primary().head, 8); // jumped entire ZWJ family
    move_carets(&b, &mut c, MoveDir::Right, false, false);
    assert_eq!(c.primary().head, 10); // jumped e + combining acute
    move_carets(&b, &mut c, MoveDir::Left, false, false);
    assert_eq!(c.primary().head, 8);

    // Delete forward removes full combining grapheme cluster `e\u{0301}`
    assert!(delete_forward(&mut b, &mut c));
    assert_eq!(b.text(), "a👨\u{200D}👩\u{200D}👧\u{200D}👦z");
    // Backspace removes full ZWJ family cluster
    assert!(backspace(&mut b, &mut c, false));
    assert_eq!(b.text(), "az");

    // Rectangular select aligns visually across tabbed & spaced lines
    let tb = buf("\tabcd\n    efgh\n");
    let mut rc = CaretSet::single(0);
    rectangular_select(&tb, &mut rc, (0, 4), (1, 6));
    assert_eq!(rc.len(), 2);
    let r0 = rc.as_slice()[0].range();
    let r1 = rc.as_slice()[1].range();
    assert_eq!(tb.rope.slice(r0.0..r0.1).to_string(), "ab");
    assert_eq!(tb.rope.slice(r1.0..r1.1).to_string(), "ef");
}

#[test]
fn delete_word_backward_and_forward_undo_restores_point_caret() {
    let mut b = buf("alpha beta gamma");
    let mut c = CaretSet::single(10); // right after "beta"
    assert!(delete_word_backward(&mut b, &mut c, false));
    assert_eq!(b.text(), "alpha  gamma");
    assert!(b.undo(&mut c));
    assert_eq!(b.text(), "alpha beta gamma");
    assert!(c.primary().is_empty());
    assert_eq!(c.primary().head, 10);

    let mut c2 = CaretSet::single(6); // right before "beta"
    assert!(delete_word_forward(&mut b, &mut c2, false));
    assert_eq!(b.text(), "alpha  gamma");
    assert!(b.undo(&mut c2));
    assert_eq!(b.text(), "alpha beta gamma");
    assert!(c2.primary().is_empty());
    assert_eq!(c2.primary().head, 6);
}
