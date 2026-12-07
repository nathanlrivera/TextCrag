use super::*;

fn walk_forward(text: &str, subword: bool) -> Vec<String> {
    let r = Rope::from_str(text);
    let mut out = Vec::new();
    let mut p = 0;
    while p < r.len_chars() {
        let n = next_word_boundary(&r, p, subword);
        assert!(n > p, "stuck at {p} in {text:?}");
        out.push(r.slice(p..n).to_string());
        p = n;
    }
    out
}

fn walk_backward(text: &str, subword: bool) -> Vec<String> {
    let r = Rope::from_str(text);
    let mut out = Vec::new();
    let mut p = r.len_chars();
    while p > 0 {
        let prev = prev_word_boundary(&r, p, subword);
        assert!(prev < p, "stuck at {p} in {text:?}");
        out.push(r.slice(prev..p).to_string());
        p = prev;
    }
    out.reverse();
    out
}

#[test]
fn forward_and_backward_subword_cases() {
    let cases = [
        ("camelCaseWord", vec!["camel", "Case", "Word"]),
        ("PascalCase", vec!["Pascal", "Case"]),
        ("HTTPServer", vec!["HTTP", "Server"]),
        ("snake__case_name", vec!["snake", "__", "case", "_", "name"]),
        ("kebab-case-id", vec!["kebab", "-", "case", "-", "id"]),
        ("item23Value4", vec!["item", "23", "Value", "4"]),
        (
            "  foo   ::bar\nbaz",
            vec!["  ", "foo", "   ", "::", "bar", "\n", "baz"],
        ),
        ("  \n::\n", vec!["  ", "\n", "::", "\n"]),
    ];
    for (input, expected) in cases {
        assert_eq!(walk_forward(input, true), expected, "forward: {input}");
        assert_eq!(walk_backward(input, true), expected, "backward: {input}");
    }
}

#[test]
fn whole_word_mode_forward_and_backward() {
    let text = "  foo_bar2  ++\nHTTPServer";
    let expected = vec!["  ", "foo_bar2", "  ", "++", "\n", "HTTPServer"];
    assert_eq!(walk_forward(text, false), expected);
    assert_eq!(walk_backward(text, false), expected);
}

#[test]
fn unicode_and_emoji_boundaries() {
    let text = "caféNaïve 🚀✨ 日本語_test";
    let fwd = walk_forward(text, true);
    assert_eq!(
        fwd,
        vec!["café", "Naïve", " ", "🚀✨", " ", "日本語", "_", "test"]
    );
    assert_eq!(walk_backward(text, true), fwd);
}

#[test]
fn boundary_edge_cases_and_oob_safety() {
    let empty = Rope::from_str("");
    assert_eq!(next_word_boundary(&empty, 0, true), 0);
    assert_eq!(next_word_boundary(&empty, 5, false), 0);
    assert_eq!(prev_word_boundary(&empty, 0, true), 0);
    // Regression: empty rope with non-zero char_idx must not underflow
    assert_eq!(prev_word_boundary(&empty, 5, true), 0);
    assert_eq!(word_range_at(&empty, 0, true), None);

    // Regression: OOB char_idx on uppercase rope must not panic
    let upper = Rope::from_str("AB");
    assert_eq!(prev_word_boundary(&upper, 10, true), 0);
    assert_eq!(next_word_boundary(&upper, 10, true), 2);
    assert_eq!(word_range_at(&upper, 10, false), None);

    // Regression: prev_word_boundary right after 'S' in HTTPServer stops at 'S'
    let r = Rope::from_str("HTTPServer");
    assert_eq!(prev_word_boundary(&r, 5, true), 4);
    assert_eq!(prev_word_boundary(&r, 4, true), 0);
}

#[test]
fn word_range_at_full_and_subword() {
    let r = Rope::from_str("  HTTPServer_id2 + ");
    assert_eq!(word_range_at(&r, 0, false), None);
    assert_eq!(word_range_at(&r, 1, false), None);
    // Full word mode
    assert_eq!(word_range_at(&r, 2, false), Some((2, 16)));
    assert_eq!(word_range_at(&r, 16, false), Some((2, 16))); // end boundary probes char_idx - 1
    assert_eq!(word_range_at(&r, 17, false), None); // '+' punctuation
                                                    // Subword mode
    assert_eq!(word_range_at(&r, 2, true), Some((2, 6))); // HTTP
    assert_eq!(word_range_at(&r, 6, true), Some((6, 12))); // Server
    assert_eq!(word_range_at(&r, 12, true), Some((12, 13))); // _
    assert_eq!(word_range_at(&r, 13, true), Some((13, 15))); // id
    assert_eq!(word_range_at(&r, 15, true), Some((15, 16))); // 2
    assert_eq!(word_range_at(&r, 16, true), Some((15, 16))); // right after '2'
}
