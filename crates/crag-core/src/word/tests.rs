use super::*;

fn walk_forward(text: &str) -> Vec<String> {
    let r = Rope::from_str(text);
    let mut out = Vec::new();
    let mut p = 0;
    while p < r.len_chars() {
        let n = next_word_boundary(&r, p);
        assert!(n > p, "stuck at {p} in {text:?}");
        out.push(r.slice(p..n).to_string());
        p = n;
    }
    out
}

fn walk_backward(text: &str) -> Vec<String> {
    let r = Rope::from_str(text);
    let mut out = Vec::new();
    let mut p = r.len_chars();
    while p > 0 {
        let prev = prev_word_boundary(&r, p);
        assert!(prev < p, "stuck at {p} in {text:?}");
        out.push(r.slice(prev..p).to_string());
        p = prev;
    }
    out.reverse();
    out
}

#[test]
fn whole_word_forward_and_backward_cases() {
    let cases = [
        ("camelCaseWord", vec!["camelCaseWord"]),
        ("HTTPServer", vec!["HTTPServer"]),
        ("snake__case_name", vec!["snake__case_name"]),
        ("kebab-case-id", vec!["kebab", "-", "case", "-", "id"]),
        (
            "  foo_bar2  ++\nHTTPServer",
            vec!["  ", "foo_bar2", "  ", "++", "\n", "HTTPServer"],
        ),
        (
            "  foo   ::bar\nbaz",
            vec!["  ", "foo", "   ", "::", "bar", "\n", "baz"],
        ),
        ("  \n::\n", vec!["  ", "\n", "::", "\n"]),
    ];
    for (input, expected) in cases {
        assert_eq!(walk_forward(input), expected, "forward: {input}");
        assert_eq!(walk_backward(input), expected, "backward: {input}");
    }
}

#[test]
fn unicode_and_emoji_boundaries() {
    let text = "caféNaïve 🚀✨ 日本語_test";
    let fwd = walk_forward(text);
    assert_eq!(fwd, vec!["caféNaïve", " ", "🚀✨", " ", "日本語_test"]);
    assert_eq!(walk_backward(text), fwd);
}

#[test]
fn boundary_edge_cases_and_oob_safety() {
    let empty = Rope::from_str("");
    assert_eq!(next_word_boundary(&empty, 0), 0);
    assert_eq!(next_word_boundary(&empty, 5), 0);
    assert_eq!(prev_word_boundary(&empty, 0), 0);
    // Regression: empty rope with non-zero char_idx must not underflow
    assert_eq!(prev_word_boundary(&empty, 5), 0);
    assert_eq!(word_range_at(&empty, 0), None);

    // Regression: OOB char_idx on uppercase rope must not panic
    let upper = Rope::from_str("AB");
    assert_eq!(prev_word_boundary(&upper, 10), 0);
    assert_eq!(next_word_boundary(&upper, 10), 2);
    assert_eq!(word_range_at(&upper, 10), None);
}

#[test]
fn word_range_at_identifier_boundaries() {
    let r = Rope::from_str("  HTTPServer_id2 + ");
    assert_eq!(word_range_at(&r, 0), None);
    assert_eq!(word_range_at(&r, 1), None);
    assert_eq!(word_range_at(&r, 2), Some((2, 16)));
    assert_eq!(word_range_at(&r, 10), Some((2, 16)));
    assert_eq!(word_range_at(&r, 16), Some((2, 16))); // end boundary probes char_idx - 1
    assert_eq!(word_range_at(&r, 17), None); // '+' punctuation
}
