use super::*;
use crate::diff_engine::rollback_gutter_hunk;
use std::collections::HashSet;
use std::error::Error as _;

fn init_test_repo() -> (tempfile::TempDir, GitWorkspace) {
    let dir = tempfile::tempdir().unwrap();
    let ws = GitWorkspace::init_repo(dir.path()).unwrap();
    ws.set_local_test_identity("Crag Tester", "crag@example.com")
        .unwrap();
    (dir, ws)
}

#[test]
fn vcs_error_display_source_and_conversions() {
    let from_str: VcsError = "plain error".into();
    assert_eq!(from_str.to_string(), "plain error");
    assert!(from_str.source().is_none());

    let from_string: VcsError = String::from("owned error").into();
    assert_eq!(from_string.to_string(), "owned error");
    assert!(from_string.source().is_none());

    let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "missing file");
    let from_io: VcsError = io_err.into();
    assert!(matches!(from_io, VcsError::Io(_)));
    assert!(from_io.to_string().contains("missing file"));
    assert!(from_io.source().is_some());

    let git_err = GitCliError("bad ref".to_string());
    let from_git: VcsError = git_err.into();
    assert!(matches!(from_git, VcsError::Git(_)));
    assert_eq!(from_git.to_string(), "bad ref");
    assert!(from_git.source().is_some());
}

#[test]
fn two_way_intra_line_diff_and_gutter_rollback() {
    let base = "fn main() {\n    let x = 1;\n    let y = 2;\n}\n";
    let work = "fn main() {\n    let x = 42;\n    let y = 2;\n    let z = 3;\n}\n";

    let diff = compute_diff(base, work);
    assert_eq!(diff.changed_indices.len(), 2);
    let first_hunk = &diff.hunks[diff.changed_indices[0]];
    assert_eq!(first_hunk.kind, HunkKind::Modified);
    assert!(!first_hunk.right_inline.is_empty());

    let gutter = compute_gutter_hunks(base, work);
    assert_eq!(gutter.len(), 2);
    // Rollback only hunk 0 (`let x = 42` -> `let x = 1`), keeping `let z = 3`!
    let rolled = rollback_gutter_hunk(base, work, gutter[0].id).unwrap();
    assert!(rolled.contains("let x = 1;"));
    assert!(rolled.contains("let z = 3;"));
}

#[test]
fn partial_hunk_commit_leaves_unchecked_hunk_in_working_tree() {
    let (dir, ws) = init_test_repo();
    let f = dir.path().join("app.rs");
    let v1 = "line1\nline2\nline3\nline4\nline5\nline6\nline7\n";
    std::fs::write(&f, v1).unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "app.rs".into(),
            selected_hunks: None,
        }],
        "Initial commit",
        false,
    )
    .unwrap();

    // Modify TWO separate hunks (line1 AND line7)
    let v2 = "LINE_ONE_CHANGED\nline2\nline3\nline4\nline5\nline6\nLINE_SEVEN_CHANGED\n";
    std::fs::write(&f, v2).unwrap();

    let changed = ws.changed_files();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].hunks.len(), 2);

    // Commit ONLY the first hunk!
    let mut only_first = HashSet::new();
    only_first.insert(changed[0].hunks[0].id);
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "app.rs".into(),
            selected_hunks: Some(only_first),
        }],
        "Partial commit: hunk 1 only",
        false,
    )
    .unwrap();

    // HEAD must contain LINE_ONE_CHANGED, NOT LINE_SEVEN_CHANGED!
    let head = ws.head_file_content(&f).unwrap();
    assert!(head.contains("LINE_ONE_CHANGED"));
    assert!(head.contains("line7"));
    assert!(!head.contains("LINE_SEVEN_CHANGED"));

    // Working tree STILL has BOTH edits, so remaining diff is exactly 1 hunk (line7)!
    let remaining = ws.changed_files();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].hunks.len(), 1);
}

#[test]
fn three_way_merge_auto_apply_and_conflict_resolution() {
    let base = "a\nb\nc\nd\ne\n";
    let ours = "a_ours\nb\nc_conflict_ours\nd\ne\n";
    let theirs = "a\nb\nc_conflict_theirs\nd\ne_theirs\n";

    let mut doc = ThreeWayDocument::from_three_blobs(base, ours, theirs);
    assert_eq!(doc.unresolved_conflict_count(), 1);
    let auto = doc.apply_non_conflicting_changes();
    assert_eq!(auto, 2); // `a_ours` and `e_theirs` auto-applied!
    assert!(doc.center_result.contains("a_ours"));
    assert!(doc.center_result.contains("e_theirs"));
    assert_eq!(doc.unresolved_conflict_count(), 1);

    let conflict_id = doc
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap()
        .id;
    doc.resolve_region(conflict_id, MergeResolution::AcceptedLeftThenRight);
    assert_eq!(doc.unresolved_conflict_count(), 0);
    assert!(doc
        .center_result
        .contains("c_conflict_ours\nc_conflict_theirs"));
}

#[test]
fn commit_graph_branches_blame_and_stash() {
    let (dir, ws) = init_test_repo();
    let f = dir.path().join("code.rs");
    std::fs::write(&f, "fn main() {}\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "code.rs".into(),
            selected_hunks: None,
        }],
        "c1",
        false,
    )
    .unwrap();

    ws.create_branch("feature", None, true).unwrap();
    std::fs::write(&f, "fn main() {\n    println!(\"feat\");\n}\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "code.rs".into(),
            selected_hunks: None,
        }],
        "feat commit",
        false,
    )
    .unwrap();

    let graph = ws.commit_graph(&LogFilter::default(), 50).unwrap();
    assert_eq!(graph.len(), 2);
    assert!(graph[0].refs.iter().any(|r| r.name == "feature"));

    let blame = ws.blame_file(&f).unwrap();
    assert_eq!(blame.len(), 3);
    assert_eq!(blame[1].author, "Crag Tester");

    // Stash save & pop
    std::fs::write(&f, "fn main() { /* wip */ }\n").unwrap();
    ws.stash_save("wip work").unwrap();
    assert_eq!(ws.stash_list().unwrap().len(), 1);
    ws.stash_pop(0).unwrap();
    assert!(std::fs::read_to_string(&f).unwrap().contains("wip"));
}

#[test]
fn amend_commit_message_only_and_with_additional_changes() {
    let (dir, ws) = init_test_repo();
    assert!(ws.head_commit_info().is_none());

    let fa = dir.path().join("a.rs");
    let fb = dir.path().join("b.rs");
    let fc = dir.path().join("c.rs");
    std::fs::write(&fa, "fn a() { 1 }\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "a.rs".into(),
            selected_hunks: None,
        }],
        "Initial draft",
        false,
    )
    .unwrap();

    let (oid1, msg1) = ws.head_commit_info().expect("HEAD commit should exist");
    assert_eq!(oid1.len(), 7);
    assert_eq!(msg1, "Initial draft");

    // 1. Message-only amend with 0 file selections
    ws.commit_partial(&[], "Initial commit (amended)", true)
        .unwrap();
    let graph1 = ws.commit_graph(&LogFilter::default(), 50).unwrap();
    assert_eq!(
        graph1.len(),
        1,
        "Message-only amend must keep commit count at 1"
    );
    assert_eq!(graph1[0].summary, "Initial commit (amended)");
    assert_eq!(graph1[0].author, "Crag Tester");
    assert_eq!(ws.head_file_content(&fa).as_deref(), Some("fn a() { 1 }\n"));

    // 2. Amend with modified a.rs + new b.rs while leaving c.rs unselected
    std::fs::write(&fa, "fn a() { 2 }\n").unwrap();
    std::fs::write(&fb, "fn b() {}\n").unwrap();
    std::fs::write(&fc, "fn c() {}\n").unwrap();
    ws.commit_partial(
        &[
            PartialCommitFile {
                rel_path: "a.rs".into(),
                selected_hunks: None,
            },
            PartialCommitFile {
                rel_path: "b.rs".into(),
                selected_hunks: None,
            },
        ],
        "Initial commit with a and b",
        true,
    )
    .unwrap();

    let graph2 = ws.commit_graph(&LogFilter::default(), 50).unwrap();
    assert_eq!(
        graph2.len(),
        1,
        "Amend with files must keep commit count at 1"
    );
    let (_, msg2) = ws.head_commit_info().unwrap();
    assert_eq!(msg2, "Initial commit with a and b");
    assert_eq!(ws.head_file_content(&fa).as_deref(), Some("fn a() { 2 }\n"));
    assert_eq!(ws.head_file_content(&fb).as_deref(), Some("fn b() {}\n"));
    assert_eq!(ws.head_file_content(&fc), None);

    let remaining = ws.changed_files();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].rel_path, "c.rs");
    assert_eq!(remaining[0].status, FileVcsStatus::Untracked);
}

#[test]
fn diff_ignore_modes_and_highlight_granularities() {
    let a = "fn main() {\n    let x = 1 + 2;\n}\n";
    let b = "fn main() {\n        let x = 1 + 2;   \n}\n";
    assert_eq!(
        compute_diff_with_options(a, b, DiffOptions::default())
            .changed_indices
            .len(),
        1
    );
    assert_eq!(
        compute_diff_with_options(
            a,
            b,
            DiffOptions {
                ignore: DiffIgnoreMode::TrimWhitespaces,
                highlight: DiffHighlightMode::HighlightWords,
            }
        )
        .changed_indices
        .len(),
        0
    );

    let c = "fn main() {\n    let x=1+2;\n\n}\n";
    assert_eq!(
        compute_diff_with_options(
            a,
            c,
            DiffOptions {
                ignore: DiffIgnoreMode::IgnoreWhitespaces,
                highlight: DiffHighlightMode::HighlightWords,
            }
        )
        .changed_indices
        .len(),
        1,
        "Extra blank line should still show under IgnoreWhitespaces"
    );
    assert_eq!(
        compute_diff_with_options(
            a,
            c,
            DiffOptions {
                ignore: DiffIgnoreMode::IgnoreWhitespacesAndEmptyLines,
                highlight: DiffHighlightMode::HighlightWords,
            }
        )
        .changed_indices
        .len(),
        0,
        "Extra blank line and internal spaces should both be ignored"
    );

    // Character vs Word vs Line vs SplitChanges highlight modes
    let l1 = "let alpha_v1 = 10;\n";
    let r1 = "let alpha_v2 = 10;\nlet extra = 20;\n";
    let chars_diff = compute_diff_with_options(
        l1,
        r1,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::HighlightCharacters,
        },
    );
    let h_char = &chars_diff.hunks[chars_diff.changed_indices[0]];
    assert_eq!(h_char.right_inline.len(), 1);
    // Character diff highlights only `2` (len 1), not whole `alpha_v2` (len 8)
    let span = h_char.right_inline[0].1[0];
    assert_eq!(span.end_char - span.start_char, 1);

    let lines_diff = compute_diff_with_options(
        l1,
        r1,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::HighlightLines,
        },
    );
    assert!(lines_diff.hunks[lines_diff.changed_indices[0]]
        .right_inline
        .is_empty());

    let split_diff = compute_diff_with_options(
        l1,
        r1,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::SplitChanges,
        },
    );
    assert_eq!(
        split_diff.changed_indices.len(),
        2,
        "SplitChanges should split uneven 1->2 replace into Modified + Added hunks"
    );
    assert_eq!(
        split_diff.hunks[split_diff.changed_indices[0]].kind,
        HunkKind::Modified
    );
    assert_eq!(
        split_diff.hunks[split_diff.changed_indices[1]].kind,
        HunkKind::Added
    );
}

#[test]
fn crlf_mixed_eol_and_binary_files_commit_cleanly_with_autocrlf_false() {
    let (dir, ws) = init_test_repo();

    let notices = dir.path().join("THIRD_PARTY_NOTICES.md");
    std::fs::write(&notices, "# Notices\n| crate | ver |\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "THIRD_PARTY_NOTICES.md".into(),
            selected_hunks: None,
        }],
        "Initial notices",
        false,
    )
    .unwrap();
    assert!(ws.changed_files().is_empty());

    // 1. Modify with mixed LF + CRLF lines AND add a non-UTF-8 binary file
    std::fs::write(
        &notices,
        "# Notices\n| crate | ver |\r\n| tree-sitter-go | 0.23.4 |\r\n",
    )
    .unwrap();
    let bin = dir.path().join("icon.bin");
    std::fs::write(&bin, [0x00_u8, 0xFF, 0x89, 0x50, 0x4E, 0x47]).unwrap();

    ws.commit_partial(
        &[
            PartialCommitFile {
                rel_path: "THIRD_PARTY_NOTICES.md".into(),
                selected_hunks: None,
            },
            PartialCommitFile {
                rel_path: "icon.bin".into(),
                selected_hunks: None,
            },
        ],
        "Update notices and binary icon",
        false,
    )
    .unwrap();
    assert!(
        ws.changed_files().is_empty(),
        "Mixed CRLF/LF and binary files must be clean immediately after commit"
    );
    assert!(ws.file_statuses().is_empty());

    // 2. Pure EOL-only change (LF -> CRLF, where normalized text diff has 0 hunks)
    std::fs::write(
        &notices,
        "# Notices\r\n| crate | ver |\r\n| tree-sitter-go | 0.23.4 |\r\n",
    )
    .unwrap();
    let changed = ws.changed_files();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].rel_path, "THIRD_PARTY_NOTICES.md");
    assert!(changed[0].hunks.is_empty());

    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "THIRD_PARTY_NOTICES.md".into(),
            selected_hunks: None,
        }],
        "Normalize EOL",
        false,
    )
    .unwrap();
    assert!(
        ws.changed_files().is_empty(),
        "EOL-only change must commit cleanly and leave working tree clean"
    );
}
