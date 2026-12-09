use super::super::*;
use super::buf;
use crate::caret::{Caret, CaretSet};
use crate::clipboard::ClipboardPayload;

#[test]
fn copy_cut_paste_and_smart_paste_full_coverage() {
    // Multi-caret copy (all empty -> whole_line=true, mixed -> whole_line=false)
    let mut b = buf("one\ntwo\nthree");
    let mut c = CaretSet::from_carets(vec![Caret::point(1), Caret::point(5)], 0, false);
    let p = copy_payload(&b, &c);
    assert!(p.is_whole_line);
    assert_eq!(p.per_caret_lines, vec!["one", "two"]);

    let c_mix = CaretSet::from_carets(vec![Caret::selection(0, 3), Caret::point(5)], 0, false);
    let p_mix = copy_payload(&b, &c_mix);
    assert!(!p_mix.is_whole_line);
    assert_eq!(p_mix.per_caret_lines, vec!["one", "two"]);

    // cut_payload read_only, whole-line, and selection
    b.read_only = true;
    assert!(cut_payload(&mut b, &mut c).is_none());
    b.read_only = false;
    let cut = cut_payload(&mut b, &mut c).unwrap();
    assert!(cut.is_whole_line);
    assert_eq!(b.text(), "three");

    let mut b2 = buf("hello world");
    let mut c2 = CaretSet::from_carets(vec![Caret::selection(0, 5)], 0, false);
    let cut2 = cut_payload(&mut b2, &mut c2).unwrap();
    assert_eq!(cut2.text, "hello");
    assert_eq!(b2.text(), " world");

    // paste_payload empty / read-only
    let empty_p = ClipboardPayload::plain(String::new());
    assert!(!paste_payload(&mut b2, &mut c2, &empty_p, false));
    b2.read_only = true;
    assert!(!paste_payload(&mut b2, &mut c2, &cut2, false));
    b2.read_only = false;

    // Whole-line paste without trailing \n appends \n automatically
    let mut wl = buf("line1\nline2");
    let mut wlc = CaretSet::single(8);
    let wl_pay = ClipboardPayload::whole_line("inserted".to_string());
    assert!(paste_payload(&mut wl, &mut wlc, &wl_pay, false));
    assert_eq!(wl.text(), "line1\ninserted\nline2");

    // Multi-caret paste via newline split & mismatched line count (broadcast)
    let mut mp = buf("x\ny");
    let mut mpc = CaretSet::from_carets(vec![Caret::point(0), Caret::point(2)], 0, false);
    assert!(paste_payload(
        &mut mp,
        &mut mpc,
        &ClipboardPayload::plain("1\r\n2".into()),
        false
    ));
    assert_eq!(mp.text(), "1x\n2y");
    // Mismatched line count repeats full payload at every caret
    assert!(paste_payload(
        &mut mp,
        &mut mpc,
        &ClipboardPayload::plain("!".into()),
        false
    ));
    assert_eq!(mp.text(), "1!x\n2!y");

    // json_escape_string all special chars & control chars
    assert_eq!(
        json_escape_string("\\\"\n\r\t\x08\x0c\x01\x1fok🚀"),
        "\\\\\\\"\\n\\r\\t\\b\\f\\u0001\\u001fok🚀"
    );

    // paste_payload_smart: auto-reindent multi-line paste with blank line & CRLF
    let mut sp = buf("    start()");
    let mut spc = CaretSet::single(11);
    let block = ClipboardPayload::plain("{\r\n      a();\r\n\r\n        b();\r\n      }".into());
    assert!(paste_payload_smart(&mut sp, &mut spc, &block, false, false));
    assert_eq!(sp.text(), "    start(){\n    a();\n\n      b();\n    }");

    // paste_payload_smart: single-line fallback, simple_raw, read_only, empty, and inside string
    let mut sp2 = buf("abc");
    let mut spc2 = CaretSet::single(3);
    assert!(paste_payload_smart(
        &mut sp2,
        &mut spc2,
        &ClipboardPayload::plain("def".into()),
        false,
        false
    ));
    assert_eq!(sp2.text(), "abcdef");
    assert!(!paste_payload_smart(
        &mut sp2,
        &mut spc2,
        &ClipboardPayload::plain(String::new()),
        false,
        false
    ));
    sp2.read_only = true;
    assert!(!paste_payload_smart(
        &mut sp2,
        &mut spc2,
        &ClipboardPayload::plain("x".into()),
        false,
        true
    ));
    sp2.read_only = false;
    assert!(paste_payload_smart(
        &mut sp2,
        &mut spc2,
        &ClipboardPayload::whole_line("raw".into()),
        true,
        false
    ));
    assert_eq!(sp2.text(), "abcdefraw");
    assert!(paste_payload_smart(
        &mut sp2,
        &mut spc2,
        &ClipboardPayload::plain("a\r\n\"b\"".into()),
        false,
        true
    ));
    assert_eq!(sp2.text(), "abcdefrawa\\n\\\"b\\\"");
}

#[test]
fn paste_normalizes_crlf_per_caret_lines_and_smart_pastes_cr_only_multiline() {
    // (a) Multi-caret per_caret_lines with CRLF and CR must be normalized to LF
    let mut b = buf("a\nb");
    let mut c = CaretSet::from_carets(
        vec![Caret::selection(0, 1), Caret::selection(2, 3)],
        0,
        false,
    );
    let payload = ClipboardPayload {
        text: "x\r\ny\np\rq".to_string(),
        per_caret_lines: vec!["x\r\ny".to_string(), "p\rq".to_string()],
        is_whole_line: false,
    };
    assert!(paste_payload(&mut b, &mut c, &payload, false));
    assert_eq!(b.text(), "x\ny\np\nq");
    assert!(!b.text().contains('\r'));

    // (b) Smart paste with CR-only multi-line payload must auto-reindent and normalize to LF
    let mut b2 = buf("    ");
    let mut c2 = CaretSet::single(4);
    let cr_payload = ClipboardPayload::plain("foo\rbar".to_string());
    assert!(paste_payload_smart(
        &mut b2,
        &mut c2,
        &cr_payload,
        false,
        false
    ));
    assert_eq!(b2.text(), "    foo\n    bar");
    assert!(!b2.text().contains('\r'));
}

#[test]
fn enclosing_string_on_line_handles_quotes_escapes_and_backticks() {
    let code = "let a = \"hi \\\"there\\\"\"; let b = 'x'; let c = `raw\\`;";
    let b = buf(code);

    let p_a = code.find("there").unwrap();
    let (oa, ca, qa) = enclosing_string_on_line(&b, p_a).unwrap();
    assert_eq!(qa, '"');
    assert_eq!(&code[oa..=ca], "\"hi \\\"there\\\"\"");

    let p_b = code.find("'x'").unwrap() + 1;
    let (ob, cb, qb) = enclosing_string_on_line(&b, p_b).unwrap();
    assert_eq!(qb, '\'');
    assert_eq!(&code[ob..=cb], "'x'");

    // Backtick strings do not treat `\` as an escape
    let p_c = code.find("raw").unwrap();
    let (oc, cc, qc) = enclosing_string_on_line(&b, p_c).unwrap();
    assert_eq!(qc, '`');
    assert_eq!(&code[oc..=cc], "`raw\\`");

    // Outside any string -> None
    assert!(enclosing_string_on_line(&b, 0).is_none());
}
