use super::*;

#[test]
fn fuzzy_match_empty_exact_prefix_boundary_and_longer_query() {
    let empty = fuzzy_match("   ", "anything").unwrap();
    assert_eq!(empty.score, 0);
    assert!(empty.indices.is_empty());

    assert!(fuzzy_match("longer_than_cand", "short").is_none());

    let exact = fuzzy_match("main", "main").unwrap();
    let prefix = fuzzy_match("main", "main.rs").unwrap();
    let boundary = fuzzy_match("main", "src/main.rs").unwrap();
    let middle = fuzzy_match("main", "xmain.rs").unwrap();
    assert!(exact.score > prefix.score);
    assert!(prefix.score > boundary.score);
    assert!(boundary.score > middle.score);
    assert_eq!(boundary.indices, vec![4, 5, 6, 7]);
}

#[test]
fn fuzzy_match_subword_initials_path_segments_and_backtracking_regression() {
    let m = fuzzy_match("UCR", "UserController.rb").unwrap();
    assert_eq!(m.indices, vec![0, 4, 15]);

    let path_m = fuzzy_match("s/c/u", "src/controllers/user.ts").unwrap();
    assert_eq!(path_m.indices.len(), 5);

    // Consecutive chars in subsequence get consecutive bonus
    let consec = fuzzy_match("usco", "user_controller").unwrap();
    assert!(consec.score > 0);

    // Non-matching subsequence returns None
    assert!(fuzzy_match("xyz", "abcdef").is_none());

    // Regression test: boundary occurrence of `'a'` at end must not prevent matching `'c'`
    let reg = fuzzy_match("ac", "xabc_a").unwrap();
    assert_eq!(reg.indices, vec![1, 3]);
}

#[test]
fn fuzzy_match_ascii_matches_unicode_path_and_long_queries() {
    let cases = [
        ("main", "main"),
        ("main", "main.rs"),
        ("main", "src/main.rs"),
        ("main", "xmain.rs"),
        ("UCR", "UserController.rb"),
        ("s/c/u", "src/controllers/user.ts"),
        ("usco", "user_controller"),
        ("ac", "xabc_a"),
        ("xyz", "abcdef"),
    ];
    for (q, c) in cases {
        assert_eq!(
            fuzzy_match_ascii(q.as_bytes(), c.as_bytes()),
            fuzzy_match_unicode(q, c),
            "mismatch for query={q:?} candidate={c:?}"
        );
    }

    // >64-byte query exercises heap fallback in ASCII fast path
    let long_q = "a".repeat(70);
    let long_c = format!("x{}y", "a".repeat(70));
    assert_eq!(
        fuzzy_match_ascii(long_q.as_bytes(), long_c.as_bytes()),
        fuzzy_match_unicode(&long_q, &long_c)
    );
    let long_subseq_q = "ab".repeat(36);
    let long_subseq_c = "axb_".repeat(36);
    assert_eq!(
        fuzzy_match_ascii(long_subseq_q.as_bytes(), long_subseq_c.as_bytes()),
        fuzzy_match_unicode(&long_subseq_q, &long_subseq_c)
    );

    // Non-ASCII candidate still works via Unicode path
    let uni = fuzzy_match("日本", "src/日本語.rs").unwrap();
    assert_eq!(uni.indices, vec![4, 5]);
}

#[test]
fn fuzzy_match_unicode_is_case_insensitive_for_non_ascii_letters() {
    let sub = fuzzy_match("É", "café.txt").unwrap();
    assert_eq!(sub.indices, vec![3]);

    let rev = fuzzy_match("éclair", "ÉCLAIR").unwrap();
    assert_eq!(rev.indices, vec![0, 1, 2, 3, 4, 5]);

    // Subsequence match with Unicode case folding
    let seq = fuzzy_match("ér", "ÉcoleRunner.rs").unwrap();
    assert_eq!(seq.indices, vec![0, 5]);
}

#[test]
fn parse_goto_suffix_unix_windows_and_edge_cases() {
    assert_eq!(parse_goto_suffix("main.rs"), ("main.rs", None, None));
    assert_eq!(parse_goto_suffix("main.rs:42"), ("main.rs", Some(42), None));
    assert_eq!(
        parse_goto_suffix("main.rs:42:10"),
        ("main.rs", Some(42), Some(10))
    );
    assert_eq!(
        parse_goto_suffix("  main.rs:7:2  "),
        ("main.rs", Some(7), Some(2))
    );

    // Windows drive-letter paths (regression: `:line` previously failed due to `C:`!)
    assert_eq!(
        parse_goto_suffix(r"C:\foo\bar.rs"),
        (r"C:\foo\bar.rs", None, None)
    );
    assert_eq!(
        parse_goto_suffix(r"C:\foo\bar.rs:12"),
        (r"C:\foo\bar.rs", Some(12), None)
    );
    assert_eq!(
        parse_goto_suffix(r"C:\foo\bar.rs:12:3"),
        (r"C:\foo\bar.rs", Some(12), Some(3))
    );

    // Qualified symbol with colons
    assert_eq!(
        parse_goto_suffix("std::vec::Vec:99"),
        ("std::vec::Vec", Some(99), None)
    );
    assert_eq!(
        parse_goto_suffix("std::vec::Vec:99:4"),
        ("std::vec::Vec", Some(99), Some(4))
    );

    // Non-numeric suffixes stay intact
    assert_eq!(parse_goto_suffix("foo:bar"), ("foo:bar", None, None));
    assert_eq!(parse_goto_suffix("foo:12:bar"), ("foo:12:bar", None, None));
    assert_eq!(parse_goto_suffix("foo:"), ("foo:", None, None));
}
