use super::*;

fn sample_log() -> Rope {
    Rope::from_str(
        "\
2026-01-01 INFO boot ok
2026-01-01 WARN cache miss
2026-01-01 ERROR db timeout
2026-01-01 INFO retry 1
2026-01-01 error minor glitch
2026-01-01 INFO recovered
2026-01-01 FATAL crash
2026-01-01 INFO shutdown",
    )
}

#[test]
fn literal_case_insensitive_and_case_sensitive_filtering() {
    let rope = sample_log();
    let res_ci = filter_rope_lines(
        &rope,
        &LogFilterOptions {
            query: "error".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(res_ci.match_count, 2);
    assert_eq!(res_ci.matched_lines, vec![2, 4]);
    assert_eq!(res_ci.visible_lines, vec![2, 4]);

    let res_cs = filter_rope_lines(
        &rope,
        &LogFilterOptions {
            query: "ERROR".into(),
            case_sensitive: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(res_cs.match_count, 1);
    assert_eq!(res_cs.matched_lines, vec![2]);
    assert_eq!(res_cs.visible_lines, vec![2]);
}

#[test]
fn regex_anchors_invert_and_invalid_regex_error() {
    let rope = sample_log();
    let res = filter_rope_lines(
        &rope,
        &LogFilterOptions {
            query: r"(ERROR|FATAL).*".into(),
            regex: true,
            case_sensitive: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(res.matched_lines, vec![2, 6]);

    // Anchor `$` must match line end cleanly (trailing `\n` stripped)
    let anchored = filter_rope_lines(
        &rope,
        &LogFilterOptions {
            query: r"crash$".into(),
            regex: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(anchored.matched_lines, vec![6]);

    // Inverted filter excludes INFO lines
    let inv = filter_rope_lines(
        &rope,
        &LogFilterOptions {
            query: "INFO".into(),
            invert: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(inv.matched_lines, vec![1, 2, 4, 6]);
    assert_eq!(inv.match_count, 4);

    // Invalid regex returns Err
    let err = filter_rope_lines(
        &rope,
        &LogFilterOptions {
            query: "[unclosed".into(),
            regex: true,
            ..Default::default()
        },
    );
    assert!(err.is_err());
}

#[test]
fn context_lines_merge_overlaps_and_clamp_bounds() {
    let rope = sample_log();
    // Matches at lines 2 and 4 with ±1 context -> [1,2,3] U [3,4,5] = [1,2,3,4,5]
    let res = filter_rope_lines(
        &rope,
        &LogFilterOptions {
            query: "error".into(),
            context_lines: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(res.match_count, 2);
    assert_eq!(res.matched_lines, vec![2, 4]);
    assert_eq!(res.visible_lines, vec![1, 2, 3, 4, 5]);

    // Context at file start/end clamps cleanly without panicking
    let res_edges = filter_rope_lines(
        &rope,
        &LogFilterOptions {
            query: "boot|shutdown".into(),
            regex: true,
            context_lines: 2,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(res_edges.matched_lines, vec![0, 7]);
    assert_eq!(res_edges.visible_lines, vec![0, 1, 2, 5, 6, 7]);
}

#[test]
fn empty_matches_empty_query_and_multi_chunk_parallel_order() {
    let rope = sample_log();
    let none = filter_rope_lines(
        &rope,
        &LogFilterOptions {
            query: "NO_SUCH_TOKEN".into(),
            context_lines: 2,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(none.match_count, 0);
    assert!(none.visible_lines.is_empty());

    let all = filter_rope_lines(&rope, &LogFilterOptions::default()).unwrap();
    assert_eq!(all.visible_lines.len(), rope.len_lines());

    // > 2 chunks (10,000 lines) to exercise Rayon parallel ordering with lines_at iterator
    use std::fmt::Write as _;
    let mut big = String::new();
    for i in 0..10_000 {
        if i % 1000 == 0 {
            let _ = writeln!(big, "ERR line {i}");
        } else {
            big.push_str("ok\n");
        }
    }
    let big_rope = Rope::from_str(&big);
    let res = filter_rope_lines(
        &big_rope,
        &LogFilterOptions {
            query: "ERR".into(),
            case_sensitive: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        res.matched_lines,
        vec![0, 1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000, 9000]
    );
}

#[test]
fn cancellable_filter_respects_cancel_flag_and_matches_sync() {
    let rope = sample_log();
    let opts = LogFilterOptions {
        query: "error".into(),
        regex: true,
        case_sensitive: false,
        invert: false,
        context_lines: 1,
    };

    let cancelled = AtomicBool::new(true);
    assert_eq!(
        filter_rope_lines_cancellable(&rope, &opts, &cancelled).unwrap(),
        None
    );

    let active = AtomicBool::new(false);
    let async_res = filter_rope_lines_cancellable(&rope, &opts, &active)
        .unwrap()
        .unwrap();
    let sync_res = filter_rope_lines(&rope, &opts).unwrap();
    assert_eq!(async_res, sync_res);
}
