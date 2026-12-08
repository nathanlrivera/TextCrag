use super::*;
use std::collections::HashSet;

#[test]
fn diff_mode_labels_short_labels_and_all_variants() {
    let ignore_all = DiffIgnoreMode::all();
    assert_eq!(ignore_all.len(), 4);
    let ignore_labels: Vec<&str> = ignore_all
        .iter()
        .copied()
        .map(DiffIgnoreMode::label)
        .collect();
    assert_eq!(
        ignore_labels,
        vec![
            "Do not ignore",
            "Trim whitespaces",
            "Ignore whitespaces",
            "Ignore whitespaces and empty lines",
        ]
    );
    let ignore_short: Vec<&str> = ignore_all
        .iter()
        .copied()
        .map(DiffIgnoreMode::short_label)
        .collect();
    assert_eq!(
        ignore_short,
        vec!["None", "Trim WS", "All WS", "WS & Empty"]
    );

    let hl_all = DiffHighlightMode::all();
    assert_eq!(hl_all.len(), 5);
    let hl_labels: Vec<&str> = hl_all
        .iter()
        .copied()
        .map(DiffHighlightMode::label)
        .collect();
    assert_eq!(
        hl_labels,
        vec![
            "Highlight words",
            "Highlight characters",
            "Highlight lines",
            "Highlight split changes",
            "Do not highlight",
        ]
    );
    let hl_short: Vec<&str> = hl_all
        .iter()
        .copied()
        .map(DiffHighlightMode::short_label)
        .collect();
    assert_eq!(hl_short, vec!["Words", "Chars", "Lines", "Split", "Off"]);
}

#[test]
fn empty_identical_all_added_and_all_deleted_diffs() {
    let both_empty = compute_diff("", "");
    assert!(both_empty.hunks.is_empty());
    assert!(both_empty.changed_indices.is_empty());

    let identical = compute_diff("a\nb\n", "a\nb\n");
    assert_eq!(identical.hunks.len(), 1);
    assert_eq!(identical.hunks[0].kind, HunkKind::Unchanged);
    assert!(identical.changed_indices.is_empty());

    let all_added = compute_diff("", "alpha\nbeta\n");
    assert_eq!(all_added.changed_indices, vec![0]);
    assert_eq!(all_added.hunks[0].kind, HunkKind::Added);
    assert_eq!(
        (all_added.hunks[0].left_start, all_added.hunks[0].left_end),
        (0, 0)
    );
    assert_eq!(
        (all_added.hunks[0].right_start, all_added.hunks[0].right_end),
        (0, 2)
    );

    let all_deleted = compute_diff("alpha\nbeta\n", "");
    assert_eq!(all_deleted.changed_indices, vec![0]);
    assert_eq!(all_deleted.hunks[0].kind, HunkKind::Removed);
    assert_eq!(
        (
            all_deleted.hunks[0].left_start,
            all_deleted.hunks[0].left_end
        ),
        (0, 2)
    );
    assert_eq!(
        (
            all_deleted.hunks[0].right_start,
            all_deleted.hunks[0].right_end
        ),
        (0, 0)
    );
}

#[test]
fn ignore_whitespaces_and_empty_lines_maps_real_edits_accurately() {
    let opts = DiffOptions {
        ignore: DiffIgnoreMode::IgnoreWhitespacesAndEmptyLines,
        highlight: DiffHighlightMode::HighlightWords,
    };

    // Insertion at end + deletion in middle + modification surrounded by blank lines
    let left = "\n\nalpha\nremoved_line\n\nanchor1\nbeta = 1\nanchor2\n\n";
    let right = "alpha\n\nanchor1\n  beta=2  \nanchor2\n\nadded_tail\n";
    let diff = compute_diff_with_options(left, right, opts);

    let kinds: Vec<HunkKind> = diff
        .changed_indices
        .iter()
        .map(|&i| diff.hunks[i].kind)
        .collect();
    assert!(kinds.contains(&HunkKind::Removed));
    assert!(kinds.contains(&HunkKind::Modified));
    assert!(kinds.contains(&HunkKind::Added));

    // Verify full line range coverage of left and right without gaps
    let left_lines = split_lines_preserve_empty(left);
    let right_lines = split_lines_preserve_empty(right);
    assert_eq!(diff.hunks.first().unwrap().left_start, 0);
    assert_eq!(diff.hunks.first().unwrap().right_start, 0);
    assert_eq!(diff.hunks.last().unwrap().left_end, left_lines.len());
    assert_eq!(diff.hunks.last().unwrap().right_end, right_lines.len());

    // Deletion at the very end when right has no trailing non-empty lines
    let del_end = compute_diff_with_options("keep\n\ngone\n", "keep\n\n", opts);
    assert_eq!(del_end.changed_indices.len(), 1);
    assert_eq!(
        del_end.hunks[del_end.changed_indices[0]].kind,
        HunkKind::Removed
    );

    // Insertion at the very end when left has trailing blank lines
    let ins_end = compute_diff_with_options("keep\n\n", "keep\nnew_line\n", opts);
    assert_eq!(ins_end.changed_indices.len(), 1);
    assert_eq!(
        ins_end.hunks[ins_end.changed_indices[0]].kind,
        HunkKind::Added
    );
}

#[test]
fn split_changes_and_do_not_highlight_modes() {
    // 2 -> 1 replace splits into Modified + Removed
    let left = "old_1\nold_2\nkeep\n";
    let right = "new_1\nkeep\n";
    let split_rem = compute_diff_with_options(
        left,
        right,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::SplitChanges,
        },
    );
    assert_eq!(split_rem.changed_indices.len(), 2);
    assert_eq!(
        split_rem.hunks[split_rem.changed_indices[0]].kind,
        HunkKind::Modified
    );
    assert_eq!(
        split_rem.hunks[split_rem.changed_indices[1]].kind,
        HunkKind::Removed
    );

    // 2 -> 2 equal-length replace stays a single Modified hunk
    let split_eq = compute_diff_with_options(
        "a1\na2\n",
        "b1\nb2\n",
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::SplitChanges,
        },
    );
    assert_eq!(split_eq.changed_indices.len(), 1);
    assert_eq!(
        split_eq.hunks[split_eq.changed_indices[0]].kind,
        HunkKind::Modified
    );

    // Pure Added / Removed stay untouched under SplitChanges
    let split_pure = compute_diff_with_options(
        "a\nb\n",
        "a\nc\nb\n",
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::SplitChanges,
        },
    );
    assert_eq!(split_pure.changed_indices.len(), 1);
    assert_eq!(
        split_pure.hunks[split_pure.changed_indices[0]].kind,
        HunkKind::Added
    );

    // DoNotHighlight produces no inline spans
    let off = compute_diff_with_options(
        "hello world\n",
        "hello rust\n",
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::DoNotHighlight,
        },
    );
    let h = &off.hunks[off.changed_indices[0]];
    assert!(h.left_inline.is_empty());
    assert!(h.right_inline.is_empty());
}

#[test]
fn inline_utf8_char_and_word_spans_and_ws_span_filtering() {
    // Multi-byte UTF-8: accented, CJK, and emoji
    let left = "café 🚀 日本語\n";
    let right = "café 🔥 日本語\n";

    let char_diff = compute_diff_with_options(
        left,
        right,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::HighlightCharacters,
        },
    );
    let h = &char_diff.hunks[char_diff.changed_indices[0]];
    assert_eq!(h.left_inline.len(), 1);
    assert_eq!(h.right_inline.len(), 1);
    // "café " is 5 chars (indices 0..5), rocket/fire is char index 5..6
    assert_eq!(
        h.left_inline[0].1,
        vec![InlineSpan {
            start_char: 5,
            end_char: 6
        }]
    );
    assert_eq!(
        h.right_inline[0].1,
        vec![InlineSpan {
            start_char: 5,
            end_char: 6
        }]
    );

    // TrimWhitespaces filters pure whitespace inline spans when real text also changed
    let ws_diff = compute_diff_with_options(
        "   let x = 1;\n",
        "      let x = 2;\n",
        DiffOptions {
            ignore: DiffIgnoreMode::TrimWhitespaces,
            highlight: DiffHighlightMode::HighlightWords,
        },
    );
    let hw = &ws_diff.hunks[ws_diff.changed_indices[0]];
    assert_eq!(hw.left_inline.len(), 1);
    assert_eq!(hw.right_inline.len(), 1);
    // Leading indentation change is filtered out; only `1` vs `2` remains highlighted
    for sp in &hw.right_inline[0].1 {
        let slice: String = "      let x = 2;"
            .chars()
            .skip(sp.start_char)
            .take(sp.end_char - sp.start_char)
            .collect();
        assert!(!slice.trim().is_empty());
    }
}

#[test]
fn gutter_hunks_and_rollback_start_middle_end_and_full_delete() {
    let head = "line0\nline1\nline2\nline3\nline4\n";
    // Added at start, Modified in middle, Removed at end
    let curr = "prepended\nline0\nline1\nLINE2_MOD\nline3\n";

    let gutter = compute_gutter_hunks(head, curr);
    assert_eq!(gutter.len(), 3);
    assert_eq!(gutter[0].kind, HunkKind::Added);
    assert_eq!((gutter[0].start_line, gutter[0].end_line), (0, 1));
    assert_eq!(gutter[1].kind, HunkKind::Modified);
    assert_eq!(gutter[1].original_lines, vec!["line2"]);
    assert_eq!(gutter[2].kind, HunkKind::Removed);
    assert_eq!(gutter[2].original_lines, vec!["line4"]);

    // Rollback Added at start
    let r0 = rollback_gutter_hunk(head, curr, gutter[0].id).unwrap();
    assert!(!r0.contains("prepended"));
    assert!(r0.contains("LINE2_MOD"));

    // Rollback Modified in middle
    let r1 = rollback_gutter_hunk(head, curr, gutter[1].id).unwrap();
    assert!(r1.contains("prepended"));
    assert!(r1.contains("line2"));

    // Rollback Removed at end
    let r2 = rollback_gutter_hunk(head, curr, gutter[2].id).unwrap();
    assert!(r2.ends_with("line4\n"));

    // Invalid hunk id returns None
    assert!(rollback_gutter_hunk(head, curr, 9999).is_none());

    // Regression: rolling back a completely cleared file preserves HEAD's trailing newline
    let full_del_gutter = compute_gutter_hunks(head, "");
    assert_eq!(full_del_gutter.len(), 1);
    let restored = rollback_gutter_hunk(head, "", full_del_gutter[0].id).unwrap();
    assert_eq!(restored, head);
}

#[test]
fn apply_hunk_both_directions_replace_append_and_stale_bounds() {
    let left = "a\nb_left\nc\n";
    let right = "a\nb_right\nc\n";
    let diff = compute_diff(left, right);
    let h = &diff.hunks[diff.changed_indices[0]];

    // Replace left -> right and right -> left
    assert_eq!(apply_hunk_left_to_right(left, right, h, false), left);
    assert_eq!(apply_hunk_right_to_left(left, right, h, false), right);

    // Append left -> right and right -> left
    assert_eq!(
        apply_hunk_left_to_right(left, right, h, true),
        "a\nb_right\nb_left\nc\n"
    );
    assert_eq!(
        apply_hunk_right_to_left(left, right, h, true),
        "a\nb_left\nb_right\nc\n"
    );

    // Apply right -> empty left preserves trailing newline from right
    let add_diff = compute_diff("", "x\ny\n");
    let add_h = &add_diff.hunks[add_diff.changed_indices[0]];
    assert_eq!(
        apply_hunk_right_to_left("", "x\ny\n", add_h, false),
        "x\ny\n"
    );

    // Stale out-of-bounds hunk does not panic
    let stale = DiffHunk {
        id: 0,
        kind: HunkKind::Modified,
        left_start: 50,
        left_end: 100,
        right_start: 50,
        right_end: 100,
        left_inline: Vec::new(),
        right_inline: Vec::new(),
    };
    assert_eq!(apply_hunk_left_to_right(left, right, &stale, false), right);
    assert_eq!(apply_hunk_right_to_left(left, right, &stale, false), left);
}

#[test]
fn apply_selected_hunks_partial_none_all_and_empty_working() {
    let base = "a\nb\nc\nd\n";
    let work = "A\nb\nc\nD\n";
    let diff = compute_diff(base, work);
    assert_eq!(diff.changed_indices.len(), 2);

    // Select none -> equals base
    assert_eq!(apply_selected_hunks(base, work, &HashSet::new()), base);

    // Select all -> equals work
    let all: HashSet<usize> = diff.changed_indices.iter().copied().collect();
    assert_eq!(apply_selected_hunks(base, work, &all), work);

    // Select second only
    let mut second = HashSet::new();
    second.insert(diff.changed_indices[1]);
    assert_eq!(apply_selected_hunks(base, work, &second), "a\nb\nc\nD\n");

    // Regression: empty working_text with unselected deletion preserves base trailing newline
    assert_eq!(apply_selected_hunks(base, "", &HashSet::new()), base);
    let del_diff = compute_diff(base, "");
    let del_all: HashSet<usize> = del_diff.changed_indices.iter().copied().collect();
    assert_eq!(apply_selected_hunks(base, "", &del_all), "");
}

#[test]
fn split_and_join_lines_roundtrip() {
    assert!(split_lines_preserve_empty("").is_empty());
    assert_eq!(split_lines_preserve_empty("\n"), vec![""]);
    assert_eq!(split_lines_preserve_empty("a\nb"), vec!["a", "b"]);
    assert_eq!(split_lines_preserve_empty("a\nb\n"), vec!["a", "b"]);
    let empty: &[&str] = &[];
    assert_eq!(join_lines_like("x\n", empty), "");
    assert_eq!(join_lines_like("no_nl", &["a", "b"]), "a\nb");
    assert_eq!(join_lines_like("with_nl\n", &["a", "b"]), "a\nb\n");
}

#[test]
fn inline_diff_skips_oversized_lines_without_hanging() {
    let left = format!("{}a{}\n", "x".repeat(10_000), "y".repeat(7_000));
    let right = format!("{}b{}\n", "x".repeat(10_000), "y".repeat(7_000));
    let diff = compute_diff_with_options(
        &left,
        &right,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::HighlightCharacters,
        },
    );
    assert_eq!(diff.changed_indices.len(), 1);
    let hunk = &diff.hunks[diff.changed_indices[0]];
    assert_eq!(hunk.kind, HunkKind::Modified);
    assert!(hunk.left_inline.is_empty());
    assert!(hunk.right_inline.is_empty());
}
