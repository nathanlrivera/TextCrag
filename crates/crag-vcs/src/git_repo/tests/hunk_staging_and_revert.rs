use super::{commit_whole, init_configured_repo};
use crate::diff_engine::{
    apply_hunk_selection_to_working_bytes, apply_hunk_selection_to_working_bytes_with_encoding,
    compute_diff, compute_diff_with_options, DiffHighlightMode, DiffIgnoreMode, DiffOptions,
    HunkKind, HunkSelection,
};
use crate::git_cli::{run_git_stdout, run_git_text};
use crate::git_repo::hunk_staging::{
    apply_hunk_selection_to_index_bytes, build_selected_hunks_raw_bytes,
};
use crate::git_repo::plumbing::{
    decode_blob_text, read_raw_head_blob, read_raw_index_blob, write_raw_blob_to_index,
};
use crate::git_repo::{FileVcsStatus, GitWorkspace, PartialCommitFile};
use std::collections::HashSet;
use std::fs;

#[test]
fn index_safe_commit_hunk_staging_and_unstage() {
    let (dir, ws) = init_configured_repo();
    let f_a = dir.path().join("a.rs");
    let f_b = dir.path().join("b.rs");
    let f_c = dir.path().join("c.rs");
    fs::write(&f_a, "a0\n").unwrap();
    fs::write(&f_b, "b0\n").unwrap();
    fs::write(
        &f_c,
        "top0\nkeep1\nkeep2\nkeep3\nkeep4\nkeep5\nkeep6\nbot0\n",
    )
    .unwrap();
    commit_whole(&ws, &["a.rs", "b.rs", "c.rs"], "initial");

    // Modify a.rs, b.rs, and 2 distant hunks in c.rs
    fs::write(&f_a, "a1\n").unwrap();
    fs::write(&f_b, "b1\n").unwrap();
    let c_wt = "top1\nkeep1\nkeep2\nkeep3\nkeep4\nkeep5\nkeep6\nbot1\n";
    fs::write(&f_c, c_wt).unwrap();

    // Stage b.rs fully in .git/index
    ws.stage_file(&f_b).unwrap();

    // Stage ONLY hunk 0 of c.rs via stage_hunk
    let changed_before = ws.changed_files();
    let c_entry = changed_before
        .iter()
        .find(|e| e.rel_path == "c.rs")
        .unwrap();
    assert_eq!(c_entry.hunks.len(), 2);
    let h0 = c_entry.hunks[0].id;
    let h1 = c_entry.hunks[1].id;
    ws.stage_hunk(&f_c, c_wt, h0).unwrap();

    let staged_ids = ws.staged_hunk_ids(&f_c, c_wt);
    assert!(staged_ids.contains(&h0));
    assert!(!staged_ids.contains(&h1));

    let changed_mid = ws.changed_files();
    let c_mid = changed_mid.iter().find(|e| e.rel_path == "c.rs").unwrap();
    assert!(c_mid.is_staged && c_mid.has_unstaged);

    // Commit a.rs + partially staged c.rs (preserving partial index), leaving pre-staged b.rs UNCHECKED!
    let mut preserve = HashSet::new();
    preserve.insert("c.rs".to_string());
    ws.commit_selected(
        &[
            PartialCommitFile {
                rel_path: "a.rs".into(),
                selected_hunks: None,
            },
            PartialCommitFile {
                rel_path: "c.rs".into(),
                selected_hunks: None,
            },
        ],
        &preserve,
        "commit a and top hunk of c",
        false,
    )
    .unwrap();

    // a.rs is committed, c.rs committed ONLY top1 while bot1 stays unstaged, AND b.rs is STILL staged!
    assert_eq!(ws.head_file_content(&f_a).as_deref(), Some("a1\n"));
    let c_head = ws.head_file_content(&f_c).unwrap();
    assert!(c_head.contains("top1"));
    assert!(
        c_head.contains("bot0"),
        "unstaged bot1 must not have been committed"
    );
    assert_eq!(ws.head_file_content(&f_b).as_deref(), Some("b0\n"));

    let changed_after = ws.changed_files();
    let b_after = changed_after.iter().find(|e| e.rel_path == "b.rs").unwrap();
    assert!(
        b_after.is_staged && !b_after.has_unstaged,
        "pre-staged unchecked b.rs must remain staged in .git/index after committing other files"
    );

    // Test unstage_hunk & unstage_file
    let c_after = changed_after.iter().find(|e| e.rel_path == "c.rs").unwrap();
    let rem_hunk = c_after.hunks[0].id;
    ws.stage_hunk(&f_c, c_wt, rem_hunk).unwrap();
    assert!(ws.staged_hunk_ids(&f_c, c_wt).contains(&rem_hunk));
    ws.unstage_hunk(&f_c, c_wt, rem_hunk).unwrap();
    assert!(ws.staged_hunk_ids(&f_c, c_wt).is_empty());

    ws.unstage_file(&f_b).unwrap();
    let b_unstaged = ws
        .changed_files()
        .into_iter()
        .find(|e| e.rel_path == "b.rs")
        .unwrap();
    assert!(!b_unstaged.is_staged && b_unstaged.has_unstaged);
}

#[test]
fn index_file_content_staged_deletion_preserve_and_unstage_edge_cases() {
    let (dir, ws) = init_configured_repo();
    let sub = dir.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    let f_a = dir.path().join("a.rs");
    let f_del = dir.path().join("del_me.rs");
    let f_nested = sub.join("nested.rs");
    fs::write(&f_a, "a0\n").unwrap();
    fs::write(&f_del, "delete me\n").unwrap();
    fs::write(&f_nested, "nested\n").unwrap();
    commit_whole(&ws, &["a.rs", "del_me.rs", "sub/nested.rs"], "initial");

    // index_file_content returns staged blob content, and None for untracked / outside / broken
    fs::write(&f_a, "a1_staged\n").unwrap();
    ws.stage_file(&f_a).unwrap();
    assert_eq!(ws.index_file_content(&f_a).as_deref(), Some("a1_staged\n"));

    let untracked = dir.path().join("untracked.rs");
    fs::write(&untracked, "u\n").unwrap();
    assert_eq!(ws.index_file_content(&untracked), None);

    let outside = tempfile::tempdir().unwrap();
    let out_file = outside.path().join("out.rs");
    fs::write(&out_file, "out\n").unwrap();
    assert_eq!(ws.index_file_content(&out_file), None);

    let broken_dir = tempfile::tempdir().unwrap();
    let broken_ws = GitWorkspace::init_repo(broken_dir.path()).unwrap();
    fs::remove_dir_all(broken_dir.path().join(".git")).unwrap();
    assert_eq!(
        broken_ws.index_file_content(&broken_dir.path().join("a.rs")),
        None
    );

    // Stage deletion of del_me.rs (removes path from index)
    fs::remove_file(&f_del).unwrap();
    ws.stage_file(&f_del).unwrap();
    assert_eq!(ws.index_file_content(&f_del), None);

    let changed = ws.changed_files();
    let del_entry = changed.iter().find(|e| e.rel_path == "del_me.rs").unwrap();
    assert_eq!(del_entry.status, FileVcsStatus::Deleted);
    assert!(del_entry.is_staged);

    // Commit ONLY a.rs while del_me.rs deletion is staged & unchecked:
    // del_me.rs must remain in HEAD and its staged deletion must be restored in .git/index!
    commit_whole(&ws, &["a.rs"], "commit only a.rs");
    assert_eq!(ws.head_file_content(&f_a).as_deref(), Some("a1_staged\n"));
    assert_eq!(
        ws.head_file_content(&f_del).as_deref(),
        Some("delete me\n"),
        "unchecked staged deletion must not be committed"
    );
    assert_eq!(
        ws.index_file_content(&f_del),
        None,
        "unchecked staged deletion must remain staged in .git/index"
    );
    let del_after = ws
        .changed_files()
        .into_iter()
        .find(|e| e.rel_path == "del_me.rs")
        .unwrap();
    assert_eq!(del_after.status, FileVcsStatus::Deleted);
    assert!(del_after.is_staged);

    // unstage_file edge cases:
    // 1. unstaging a newly staged untracked file removes it from index when HEAD exists
    ws.stage_file(&untracked).unwrap();
    assert!(ws.index_file_content(&untracked).is_some());
    ws.unstage_file(&untracked).unwrap();
    assert_eq!(ws.index_file_content(&untracked), None);

    // 2. unstaging a directory entry present in HEAD tree (Tree object, not Blob) falls through cleanly
    ws.unstage_file(&sub).unwrap();

    // 3. unstaging outside path and bare repo return Err
    assert!(ws.unstage_file(&out_file).is_err());

    let bare_dir = tempfile::tempdir().unwrap();
    run_git_stdout(bare_dir.path(), ["init", "--bare"]).unwrap();
    let bare_ws = GitWorkspace {
        workdir: crag_core::canonicalize_loose(bare_dir.path()),
    };
    assert!(bare_ws.unstage_file(&bare_dir.path().join("a.rs")).is_err());
    assert!(bare_ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "a.rs".into(),
                selected_hunks: None,
            }],
            "bare commit fails",
            false,
        )
        .is_err());
}

#[test]
fn staged_hunk_ids_pure_deletion_partial_unstage_and_error_paths() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("dels.rs");
    fs::write(&f, "del_top\nk1\nk2\nk3\nk4\nk5\ndel_bot\n").unwrap();
    commit_whole(&ws, &["dels.rs"], "initial");

    // Error / early-return branches for staged_hunk_ids, stage_hunk, and unstage_hunk
    let broken_dir = tempfile::tempdir().unwrap();
    let broken_ws = GitWorkspace::init_repo(broken_dir.path()).unwrap();
    fs::remove_dir_all(broken_dir.path().join(".git")).unwrap();
    assert!(broken_ws
        .staged_hunk_ids(&broken_dir.path().join("x.rs"), "x\n")
        .is_empty());

    let outside = tempfile::tempdir().unwrap();
    let out_file = outside.path().join("out.rs");
    fs::write(&out_file, "x\n").unwrap();
    assert!(ws.staged_hunk_ids(&out_file, "x\n").is_empty());
    assert!(ws.stage_hunk(&out_file, "x\n", 0).is_err());
    assert!(ws.unstage_hunk(&out_file, "x\n", 0).is_err());

    let untracked = dir.path().join("new_only.rs");
    fs::write(&untracked, "hello\n").unwrap();
    assert!(ws.staged_hunk_ids(&untracked, "hello\n").is_empty());

    // Illegal index path inside repo causes stage_hunk write_staged_text_to_index to error
    assert!(ws
        .stage_hunk(&dir.path().join(".git").join("HEAD"), "x\n", 0)
        .is_err());

    // Two distant pure-deletion hunks: stage hunk 0 only, check staged_hunk_ids handles pure deletions
    let wt = "k1\nk2\nk3\nk4\nk5\n";
    fs::write(&f, wt).unwrap();
    let changed = ws.changed_files();
    let entry = changed.iter().find(|e| e.rel_path == "dels.rs").unwrap();
    assert_eq!(entry.hunks.len(), 2);
    let h0 = entry.hunks[0].id;
    let h1 = entry.hunks[1].id;

    ws.stage_hunk(&f, wt, h0).unwrap();
    let staged_one = ws.staged_hunk_ids(&f, wt);
    assert!(staged_one.contains(&h0));
    assert!(!staged_one.contains(&h1));

    // Stage second hunk as well, then unstage ONLY hunk 1 so staged_set remains non-empty
    ws.stage_hunk(&f, wt, h1).unwrap();
    let staged_both = ws.staged_hunk_ids(&f, wt);
    assert!(staged_both.contains(&h0) && staged_both.contains(&h1));

    ws.unstage_hunk(&f, wt, h1).unwrap();
    let staged_after_partial_unstage = ws.staged_hunk_ids(&f, wt);
    assert!(staged_after_partial_unstage.contains(&h0));
    assert!(!staged_after_partial_unstage.contains(&h1));
    assert_eq!(
        ws.index_file_content(&f).as_deref(),
        Some("k1\nk2\nk3\nk4\nk5\ndel_bot\n")
    );
}

#[test]
fn staged_hunk_ids_reports_staged_pure_deletion_above_unstaged_modified_line() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("adj.txt");
    fs::write(&f, "del_me\nkeep_line\ntail\n").unwrap();
    commit_whole(&ws, &["adj.txt"], "base");

    // 1. Working tree deletes `del_me` (pure deletion at right_start=0);
    //    index has `del_me` deleted (staged!) AND an index-only edit on `keep_line` right below it.
    let wt = "keep_line\ntail\n";
    fs::write(&f, wt).unwrap();
    let diff = compute_diff("del_me\nkeep_line\ntail\n", wt);
    let del_hunk_id = diff.hunks[diff.changed_indices[0]].id;

    write_raw_blob_to_index(dir.path(), None, "adj.txt", b"keep_line_staged\ntail\n").unwrap();
    assert!(
        ws.staged_hunk_ids(&f, wt).contains(&del_hunk_id),
        "staged pure deletion immediately above an unstaged modified line must be reported as staged"
    );

    // If `del_me` is still present in the index above the modified line, it must remain unstaged.
    write_raw_blob_to_index(
        dir.path(),
        None,
        "adj.txt",
        b"del_me\nkeep_line_staged\ntail\n",
    )
    .unwrap();
    assert!(
        !ws.staged_hunk_ids(&f, wt).contains(&del_hunk_id),
        "unstaged pure deletion above a modified line must not be reported as staged"
    );

    // 2. Under SplitChanges: a 2->1 replace splits into Modified (line 0) + Removed (line 1).
    //    Staging only the Removed hunk must report it as staged even though Modified touches its anchor.
    let f2 = dir.path().join("split.txt");
    fs::write(&f2, "a\nb\nc\n").unwrap();
    commit_whole(&ws, &["split.txt"], "base split");
    let wt2 = "A\nc\n";
    fs::write(&f2, wt2).unwrap();
    let split_opts = DiffOptions {
        ignore: DiffIgnoreMode::DoNotIgnore,
        highlight: DiffHighlightMode::SplitChanges,
    };
    let split_diff = compute_diff_with_options("a\nb\nc\n", wt2, split_opts);
    assert_eq!(split_diff.changed_indices.len(), 2);
    let mod_id = split_diff.hunks[split_diff.changed_indices[0]].id;
    let rem_id = split_diff.hunks[split_diff.changed_indices[1]].id;

    write_raw_blob_to_index(dir.path(), None, "split.txt", b"a\nc\n").unwrap();
    let staged_split = ws.staged_hunk_ids_for_diff(&f2, wt2, split_opts);
    assert!(staged_split.contains(&rem_id));
    assert!(!staged_split.contains(&mod_id));
}

#[test]
fn utf8_bom_stage_unstage_and_partial_commit_line0_insert_and_delete() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("bom.txt");
    let head_bytes = b"\xEF\xBB\xBFline0\nline1\nline2\n".to_vec();
    fs::write(&f, &head_bytes).unwrap();
    commit_whole(&ws, &["bom.txt"], "bom base");

    // 1. Line-0 insertion + distant line-2 edit: stage, unstage, and partial-commit line-0 insert
    let work_ins = b"\xEF\xBB\xBFinserted0\nline0\nline1\nLINE2\n".to_vec();
    fs::write(&f, &work_ins).unwrap();
    let head_txt = decode_blob_text(&head_bytes);
    let work_ins_txt = decode_blob_text(&work_ins);
    let ins_diff = compute_diff(&head_txt, &work_ins_txt);
    assert_eq!(ins_diff.changed_indices.len(), 2);
    let ins_hunk = &ins_diff.hunks[ins_diff.changed_indices[0]];
    assert_eq!(ins_hunk.kind, HunkKind::Added);
    assert_eq!((ins_hunk.left_start, ins_hunk.left_end), (0, 0));
    let ins_sel = HunkSelection::from_diff_hunk(&head_txt, &work_ins_txt, ins_hunk);

    ws.stage_hunk_selection(&f, None, &ins_sel).unwrap();
    assert_eq!(
        read_raw_index_blob(dir.path(), "bom.txt").as_deref(),
        Some(b"\xEF\xBB\xBFinserted0\nline0\nline1\nline2\n".as_slice()),
        "staging line-0 insert on UTF-8 BOM file must keep a single BOM at byte 0"
    );

    ws.unstage_hunk_selection(&f, None, &ins_sel).unwrap();
    assert_eq!(
        read_raw_index_blob(dir.path(), "bom.txt").as_deref(),
        Some(head_bytes.as_slice()),
        "unstaging line-0 insert on UTF-8 BOM file must restore exact HEAD bytes"
    );

    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "bom.txt".into(),
            selected_hunks: Some(HashSet::from([ins_hunk.id])),
        }],
        "partial commit line-0 insert on UTF-8 BOM",
        false,
    )
    .unwrap();
    let head_after_ins = read_raw_head_blob(dir.path(), "bom.txt").unwrap();
    assert_eq!(
        head_after_ins, b"\xEF\xBB\xBFinserted0\nline0\nline1\nline2\n",
        "partial commit line-0 insert on UTF-8 BOM file must not duplicate BOM"
    );

    // 2. Line-0 deletion + distant line-3 edit: stage, unstage, and partial-commit line-0 delete
    let work_del = b"\xEF\xBB\xBFline0\nline1\nLINE2_FINAL\n".to_vec();
    fs::write(&f, &work_del).unwrap();
    let head2_txt = decode_blob_text(&head_after_ins);
    let work_del_txt = decode_blob_text(&work_del);
    let del_diff = compute_diff(&head2_txt, &work_del_txt);
    assert_eq!(del_diff.changed_indices.len(), 2);
    let del_hunk = &del_diff.hunks[del_diff.changed_indices[0]];
    assert_eq!(del_hunk.kind, HunkKind::Removed);
    assert_eq!((del_hunk.left_start, del_hunk.left_end), (0, 1));
    let del_sel = HunkSelection::from_diff_hunk(&head2_txt, &work_del_txt, del_hunk);

    ws.stage_hunk_selection(&f, None, &del_sel).unwrap();
    assert_eq!(
        read_raw_index_blob(dir.path(), "bom.txt").as_deref(),
        Some(b"\xEF\xBB\xBFline0\nline1\nline2\n".as_slice()),
        "staging line-0 delete on UTF-8 BOM file must preserve the leading BOM"
    );

    ws.unstage_hunk_selection(&f, None, &del_sel).unwrap();
    assert_eq!(
        read_raw_index_blob(dir.path(), "bom.txt").as_deref(),
        Some(head_after_ins.as_slice()),
        "unstaging line-0 delete on UTF-8 BOM file must restore exact HEAD bytes"
    );

    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "bom.txt".into(),
            selected_hunks: Some(HashSet::from([del_hunk.id])),
        }],
        "partial commit line-0 delete on UTF-8 BOM",
        false,
    )
    .unwrap();
    assert_eq!(
        read_raw_head_blob(dir.path(), "bom.txt").as_deref(),
        Some(b"\xEF\xBB\xBFline0\nline1\nline2\n".as_slice()),
        "partial commit line-0 delete on UTF-8 BOM file must preserve leading BOM"
    );
}

#[test]
fn hunk_selection_whitespace_filter_stale_rejection_and_byte_preservation() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("bytes1252.txt");
    // Line 0: leading indent; Line 1: untouched Win1252 0x80 euro sign with CRLF;
    // Line 2: code line; Line 3: final line with trailing LF.
    let head_bytes = b"  ws_header\r\nprice \x80 10\r\nold_code\r\nlast_line\n".to_vec();
    fs::write(&f, &head_bytes).unwrap();
    commit_whole(&ws, &["bytes1252.txt"], "base Win1252 + mixed EOL");

    // Working tree:
    // - Line 0: hidden whitespace change (`  ws_header` -> `    ws_header`)
    // - Line 1: untouched `price \x80 10\r\n`
    // - Line 2: real visible hunk (`old_code\r\n` -> `new_code\r\n`)
    // - Line 3: unrelated removed final newline (`last_line\n` -> `last_line`)
    let work_bytes = b"    ws_header\r\nprice \x80 10\r\nnew_code\r\nlast_line".to_vec();
    fs::write(&f, &work_bytes).unwrap();

    let head_text = decode_blob_text(&head_bytes);
    let work_text = decode_blob_text(&work_bytes);
    let ws_opts = DiffOptions {
        ignore: DiffIgnoreMode::IgnoreWhitespaces,
        highlight: DiffHighlightMode::DoNotHighlight,
    };
    let filtered_diff = compute_diff_with_options(&head_text, &work_text, ws_opts);
    assert_eq!(
        filtered_diff.changed_indices.len(),
        1,
        "only the non-whitespace hunk on line 2 should be visible"
    );
    let visible_hunk = &filtered_diff.hunks[filtered_diff.changed_indices[0]];
    assert_eq!(visible_hunk.kind, HunkKind::Modified);
    assert_eq!(visible_hunk.left_start, 2);
    let sel = HunkSelection::from_diff_hunk(&head_text, &work_text, visible_hunk);

    // 1. Stage visible hunk -> ONLY line 2 changes in index; line 0 whitespace, 0x80, CRLF, and
    //    HEAD's final LF on line 3 are preserved verbatim!
    ws.stage_hunk_selection(&f, None, &sel).unwrap();
    let idx_after_stage = read_raw_index_blob(dir.path(), "bytes1252.txt").unwrap();
    assert_eq!(
        idx_after_stage,
        b"  ws_header\r\nprice \x80 10\r\nnew_code\r\nlast_line\n"
    );
    assert_eq!(
        ws.staged_hunk_ids_for_diff(&f, &work_text, ws_opts),
        HashSet::from([visible_hunk.id])
    );

    // 2. Stale HunkSelection (e.g., disk changed externally) must be rejected without mutating index
    let mut stale_sel = sel.clone();
    stale_sel.right_snapshot_hash ^= 1;
    assert!(ws.stage_hunk_selection(&f, None, &stale_sel).is_err());
    assert!(ws.unstage_hunk_selection(&f, None, &stale_sel).is_err());
    assert_eq!(
        read_raw_index_blob(dir.path(), "bytes1252.txt").unwrap(),
        idx_after_stage
    );

    // 3. Conflicting index edit overlaps visible hunk -> returns Err and preserves index bytes!
    let conflicting_idx = b"  ws_header\r\nprice \x80 10\r\nconflict_in_index\r\nlast_line\n";
    let err =
        apply_hunk_selection_to_index_bytes(&head_bytes, conflicting_idx, &work_bytes, &sel, false);
    assert!(err.is_err());
    assert_eq!(
        read_raw_index_blob(dir.path(), "bytes1252.txt").unwrap(),
        idx_after_stage
    );

    // 4. Unstage visible hunk restores exact HEAD bytes verbatim
    ws.unstage_hunk_selection(&f, None, &sel).unwrap();
    assert_eq!(
        read_raw_index_blob(dir.path(), "bytes1252.txt").unwrap(),
        head_bytes.as_slice()
    );

    // 5. Revert visible hunk to working bytes preserves line 0 ws, 0x80, CRLF, and removed final NL
    let reverted = apply_hunk_selection_to_working_bytes(&head_bytes, &work_bytes, &sel).unwrap();
    assert_eq!(
        reverted,
        b"    ws_header\r\nprice \x80 10\r\nold_code\r\nlast_line"
    );
}

#[test]
fn hunk_staging_rejects_win1252_to_utf8_and_honors_autocrlf_crlf_to_lf() {
    let (dir, ws) = init_configured_repo();

    // 1. Windows-1252 baseline converted to UTF-8 on disk -> partial hunk staging rejected & index preserved
    let f_enc = dir.path().join("win_to_utf8.txt");
    let head_win1252 = b"price \x80 10\nold_line\n".to_vec();
    fs::write(&f_enc, &head_win1252).unwrap();
    commit_whole(&ws, &["win_to_utf8.txt"], "win1252 baseline");

    let work_utf8 = "price € 10\nnew_line\n".as_bytes().to_vec();
    fs::write(&f_enc, &work_utf8).unwrap();
    let head_txt = decode_blob_text(&head_win1252);
    let work_txt = decode_blob_text(&work_utf8);
    let enc_diff = compute_diff_with_options(&head_txt, &work_txt, DiffOptions::default());
    let hunk = &enc_diff.hunks[enc_diff.changed_indices[0]];
    let sel = HunkSelection::from_diff_hunk(&head_txt, &work_txt, hunk);

    let err = ws.stage_hunk_selection(&f_enc, None, &sel).unwrap_err();
    assert!(
        err.to_string().contains("encoding"),
        "expected clear encoding error, got: {err}"
    );
    assert_eq!(
        read_raw_index_blob(dir.path(), "win_to_utf8.txt").as_deref(),
        Some(head_win1252.as_slice())
    );
    assert!(ws
        .commit_selected(
            &[PartialCommitFile {
                rel_path: "win_to_utf8.txt".into(),
                selected_hunks: Some(HashSet::from([hunk.id])),
            }],
            &HashSet::new(),
            "must reject ambiguous encoding change",
            false,
        )
        .is_err());
    assert_eq!(
        read_raw_index_blob(dir.path(), "win_to_utf8.txt").as_deref(),
        Some(head_win1252.as_slice())
    );

    // 2. CRLF working checkout with `core.autocrlf=true` whose index/HEAD uses LF ->
    //    partial hunk stage honors Git conversion and writes exact LF blob bytes!
    let f_auto = dir.path().join("autocrlf.txt");
    let head_lf = b"line1\nold1\nmid\nold2\n".to_vec();
    fs::write(&f_auto, &head_lf).unwrap();
    commit_whole(&ws, &["autocrlf.txt"], "lf baseline");

    run_git_stdout(dir.path(), ["config", "--local", "core.autocrlf", "true"]).unwrap();
    let work_crlf = b"line1\r\nnew1\r\nmid\r\nnew2\r\n".to_vec();
    fs::write(&f_auto, &work_crlf).unwrap();

    let auto_head_txt = decode_blob_text(&head_lf);
    let auto_work_txt = decode_blob_text(&work_crlf);
    let auto_diff =
        compute_diff_with_options(&auto_head_txt, &auto_work_txt, DiffOptions::default());
    assert_eq!(auto_diff.changed_indices.len(), 2);
    let first_hunk = &auto_diff.hunks[auto_diff.changed_indices[0]];
    let sel_first = HunkSelection::from_diff_hunk(&auto_head_txt, &auto_work_txt, first_hunk);

    ws.stage_hunk_selection(&f_auto, None, &sel_first).unwrap();
    let idx_bytes = read_raw_index_blob(dir.path(), "autocrlf.txt").unwrap();
    assert_eq!(idx_bytes, b"line1\nnew1\nmid\nold2\n");
    assert!(!idx_bytes.contains(&b'\r'));

    ws.unstage_hunk_selection(&f_auto, None, &sel_first)
        .unwrap();
    assert_eq!(
        read_raw_index_blob(dir.path(), "autocrlf.txt").as_deref(),
        Some(head_lf.as_slice())
    );
}

#[test]
fn revert_file_to_head_preserves_win1252_crlf_and_unstages_removed_additions() {
    let (dir, ws) = init_configured_repo();

    // 1. Committed Windows-1252 + CRLF file: modify and stage, then revert_file_to_head
    let f_win = dir.path().join("win1252.txt");
    let orig_bytes = b"caf\xE9\r\nprice \x80 10\r\n";
    fs::write(&f_win, orig_bytes).unwrap();
    commit_whole(&ws, &["win1252.txt"], "commit win1252 crlf");

    fs::write(&f_win, b"modified utf8\n").unwrap();
    ws.stage_file(&f_win).unwrap();
    assert!(ws.revert_file_to_head("win1252.txt").unwrap());
    assert_eq!(
        fs::read(&f_win).unwrap(),
        orig_bytes,
        "revert_file_to_head must preserve raw Windows-1252 and CRLF bytes"
    );
    assert!(
        run_git_text(dir.path(), ["status", "--porcelain"])
            .unwrap()
            .trim()
            .is_empty(),
        "reverted tracked file must leave status clean"
    );

    // 2. Staged addition (not in HEAD): must unstage AND remove from disk (never leave empty staged file)
    let f_add = dir.path().join("staged_addition.txt");
    fs::write(&f_add, b"new staged file\n").unwrap();
    ws.stage_file(&f_add).unwrap();
    assert!(!ws.revert_file_to_head("staged_addition.txt").unwrap());
    assert!(
        !f_add.exists(),
        "reverting a staged addition must remove the added file instead of writing an empty file"
    );
    assert!(
        run_git_text(dir.path(), ["status", "--porcelain"])
            .unwrap()
            .trim()
            .is_empty(),
        "reverting a staged addition must unstage it completely"
    );

    // 3. Staged rename: reverting destination unstages & removes new path and restores original path
    let f_renamed = dir.path().join("win1252_renamed.txt");
    run_git_stdout(dir.path(), ["mv", "win1252.txt", "win1252_renamed.txt"]).unwrap();
    assert!(!f_win.exists());
    assert!(f_renamed.exists());
    assert!(!ws.revert_file_to_head("win1252_renamed.txt").unwrap());
    assert!(!f_renamed.exists());
    assert_eq!(fs::read(&f_win).unwrap(), orig_bytes);
    assert!(run_git_text(dir.path(), ["status", "--porcelain"])
        .unwrap()
        .trim()
        .is_empty());
}

#[test]
fn head_file_working_bytes_and_revert_hunk_preserve_crlf_under_autocrlf() {
    let (dir, ws) = init_configured_repo();
    run_git_stdout(dir.path(), ["config", "--local", "core.autocrlf", "true"]).unwrap();

    let f = dir.path().join("crlf_win1252.txt");
    let head_crlf = b"caf\xE9\r\nold_mid\r\nprice \x80 10\r\n";
    fs::write(&f, head_crlf).unwrap();
    commit_whole(&ws, &["crlf_win1252.txt"], "crlf file under autocrlf");

    // Verify HEAD blob in Git object DB is normalized to LF while working-tree checkout bytes are CRLF
    assert_eq!(
        ws.head_file_bytes(&f).unwrap(),
        b"caf\xE9\nold_mid\nprice \x80 10\n"
    );
    let head_working = ws.head_file_working_bytes(&f).unwrap();
    assert_eq!(head_working, head_crlf);

    let work_crlf = b"caf\xE9\r\nnew_mid\r\nprice \x80 10\r\n";
    fs::write(&f, work_crlf).unwrap();

    let head_text = decode_blob_text(&head_working);
    let work_text = decode_blob_text(work_crlf);
    let diff = compute_diff(&head_text, &work_text);
    let hunk = diff
        .hunks
        .iter()
        .find(|h| h.kind != HunkKind::Unchanged)
        .expect("modified hunk");
    let sel = HunkSelection::from_diff_hunk(&head_text, &work_text, hunk);

    let reverted = apply_hunk_selection_to_working_bytes(&head_working, work_crlf, &sel).unwrap();
    assert_eq!(reverted, head_crlf);

    // Even if raw LF HEAD bytes are passed directly against a pure-CRLF working file,
    // no bare LF may be introduced.
    let raw_lf_head = ws.head_file_bytes(&f).unwrap();
    let reverted_from_lf =
        apply_hunk_selection_to_working_bytes(&raw_lf_head, work_crlf, &sel).unwrap();
    assert_eq!(reverted_from_lf, head_crlf);
}

#[test]
fn revert_file_to_head_aborts_staged_rename_when_orig_exists_and_reverts_when_absent() {
    let (dir, ws) = init_configured_repo();
    let f_old = dir.path().join("old.txt");
    let f_new = dir.path().join("new.txt");
    let orig_bytes = b"committed old content\n";
    fs::write(&f_old, orig_bytes).unwrap();
    commit_whole(&ws, &["old.txt"], "commit old.txt");

    // 1. Stage old.txt -> new.txt, then create an unrelated untracked draft at old.txt
    run_git_stdout(dir.path(), ["mv", "old.txt", "new.txt"]).unwrap();
    let draft_bytes = b"unrelated untracked draft at old.txt\n";
    fs::write(&f_old, draft_bytes).unwrap();

    let status_before = run_git_stdout(
        dir.path(),
        [
            "-c",
            "core.quotepath=false",
            "status",
            "--porcelain=v1",
            "-z",
            "-uall",
        ],
    )
    .unwrap();

    let err = ws.revert_file_to_head("new.txt").unwrap_err();
    assert!(
        err.to_string().contains("already exists"),
        "unexpected error: {err}"
    );
    assert_eq!(fs::read(&f_old).unwrap(), draft_bytes);
    assert_eq!(fs::read(&f_new).unwrap(), orig_bytes);
    let status_after = run_git_stdout(
        dir.path(),
        [
            "-c",
            "core.quotepath=false",
            "status",
            "--porcelain=v1",
            "-z",
            "-uall",
        ],
    )
    .unwrap();
    assert_eq!(
        status_after, status_before,
        "staged rename and untracked draft must remain untouched on abort"
    );

    // 2. Removing the untracked draft allows reverting the staged rename cleanly
    fs::remove_file(&f_old).unwrap();
    assert!(!ws.revert_file_to_head("new.txt").unwrap());
    assert!(!f_new.exists());
    assert_eq!(fs::read(&f_old).unwrap(), orig_bytes);
    assert!(run_git_text(dir.path(), ["status", "--porcelain"])
        .unwrap()
        .trim()
        .is_empty());

    // 3. Staged rename from nested sub/old.txt -> moved.txt when `sub` is replaced by a file:
    //    must abort before unstaging or removing moved.txt.
    let sub_dir = dir.path().join("sub");
    fs::create_dir_all(&sub_dir).unwrap();
    let f_sub_old = sub_dir.join("old.txt");
    let f_moved = dir.path().join("moved.txt");
    fs::write(&f_sub_old, orig_bytes).unwrap();
    commit_whole(&ws, &["sub/old.txt"], "commit sub/old.txt");

    run_git_stdout(dir.path(), ["mv", "sub/old.txt", "moved.txt"]).unwrap();
    let _ = fs::remove_dir(&sub_dir);
    let blocking_file = dir.path().join("sub");
    fs::write(&blocking_file, draft_bytes).unwrap();
    assert!(ws.revert_file_to_head("moved.txt").is_err());
    assert_eq!(fs::read(&blocking_file).unwrap(), draft_bytes);
    assert_eq!(fs::read(&f_moved).unwrap(), orig_bytes);

    fs::remove_file(&blocking_file).unwrap();
    assert!(!ws.revert_file_to_head("moved.txt").unwrap());
    assert!(!f_moved.exists());
    assert_eq!(fs::read(&f_sub_old).unwrap(), orig_bytes);
    assert!(run_git_text(dir.path(), ["status", "--porcelain"])
        .unwrap()
        .trim()
        .is_empty());
}

#[test]
fn revert_hunk_after_encoding_conversion_transcodes_faithfully_and_rejects_unrepresentable() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("euro_win1252.txt");
    // Windows-1252: 0xE9 = 'é', 0x80 = '€'
    let head_win1252 = b"caf\xE9\r\nprice \x80 10\r\nuntouched \xE9nd\r\n";
    fs::write(&f, head_win1252).unwrap();
    commit_whole(&ws, &["euro_win1252.txt"], "win1252 with euro sign");

    // 1. Convert worktree to UTF-8 and edit the euro-sign line
    let work_utf8 = "café\r\nprice € 20\r\nuntouched énd\r\n".as_bytes();
    fs::write(&f, work_utf8).unwrap();

    let head_bytes = ws.head_file_working_bytes(&f).unwrap();
    assert_eq!(head_bytes, head_win1252);
    let head_text = decode_blob_text(&head_bytes);
    let work_text = decode_blob_text(work_utf8);
    let diff = compute_diff(&head_text, &work_text);
    let hunk = diff
        .hunks
        .iter()
        .find(|h| h.kind != HunkKind::Unchanged)
        .expect("euro hunk");
    let sel = HunkSelection::from_diff_hunk(&head_text, &work_text, hunk);

    let reverted = apply_hunk_selection_to_working_bytes(&head_bytes, work_utf8, &sel).unwrap();
    let expected_utf8 = "café\r\nprice € 10\r\nuntouched énd\r\n".as_bytes();
    assert_eq!(reverted, expected_utf8);
    assert!(
        !reverted.contains(&0x80),
        "must not splice raw Windows-1252 0x80 byte into UTF-8 file"
    );

    // UTF-8 BOM worktree also preserves BOM + UTF-8 transcoding
    let mut work_utf8_bom = vec![0xEF, 0xBB, 0xBF];
    work_utf8_bom.extend_from_slice(work_utf8);
    let reverted_bom =
        apply_hunk_selection_to_working_bytes(&head_bytes, &work_utf8_bom, &sel).unwrap();
    let mut expected_utf8_bom = vec![0xEF, 0xBB, 0xBF];
    expected_utf8_bom.extend_from_slice(expected_utf8);
    assert_eq!(reverted_bom, expected_utf8_bom);

    // 2. Unrepresentable character in HEAD when worktree encoding is narrower must reject before write
    let utf8_head = "keep\nemoji 🚀\nend\n".as_bytes();
    let win_work = b"keep\nemoji edited\nend\n";
    let uh_text = decode_blob_text(utf8_head);
    let ww_text = decode_blob_text(win_work);
    let udiff = compute_diff(&uh_text, &ww_text);
    let uhunk = udiff
        .hunks
        .iter()
        .find(|h| h.kind != HunkKind::Unchanged)
        .unwrap();
    let usel = HunkSelection::from_diff_hunk(&uh_text, &ww_text, uhunk);
    let reject_err = apply_hunk_selection_to_working_bytes_with_encoding(
        utf8_head,
        win_work,
        Some(crag_core::FileEncoding::Windows1252),
        &usel,
    )
    .unwrap_err();
    assert!(reject_err.contains("Windows-1252"));

    // ISO-8859-1 worktree rejects Windows-1252 '€' (0x80)
    let iso_work = b"caf\xE9\r\nprice EUR 20\r\nuntouched \xE9nd\r\n";
    let iso_work_text = crag_core::FileEncoding::Iso8859_1
        .decode_with(iso_work)
        .replace("\r\n", "\n");
    let iso_diff = compute_diff(&head_text, &iso_work_text);
    let iso_hunk = iso_diff
        .hunks
        .iter()
        .find(|h| h.kind != HunkKind::Unchanged)
        .unwrap();
    let iso_sel = HunkSelection::from_diff_hunk(&head_text, &iso_work_text, iso_hunk);
    let iso_err = apply_hunk_selection_to_working_bytes_with_encoding(
        head_win1252,
        iso_work,
        Some(crag_core::FileEncoding::Iso8859_1),
        &iso_sel,
    )
    .unwrap_err();
    assert!(
        iso_err.contains("ISO-8859-1"),
        "unexpected iso_err: {iso_err}"
    );
}

#[test]
fn eof_append_partial_hunk_preserves_eol_and_unstage_restores_no_trailing_eol_and_rejects_binary() {
    let head_bytes = b"a\nb";
    let work_bytes = b"a\nb\nc";
    let diff = compute_diff("a\nb", "a\nb\nc");
    let eof_hunk = diff
        .hunks
        .iter()
        .find(|h| h.kind == HunkKind::Added)
        .expect("expected EOF Added hunk");

    let selected = HashSet::from([eof_hunk.id]);
    let built = build_selected_hunks_raw_bytes(head_bytes, work_bytes, &selected).unwrap();
    assert_eq!(built, b"a\nb\nc");

    let sel = HunkSelection::from_diff_hunk("a\nb", "a\nb\nc", eof_hunk);
    let unstaged =
        apply_hunk_selection_to_index_bytes(head_bytes, &built, work_bytes, &sel, false).unwrap();
    assert_eq!(unstaged, head_bytes);

    let bin_err = apply_hunk_selection_to_index_bytes(
        b"\x00\x01\x02",
        b"\x00\x01\x02",
        b"\x00\x01\x03",
        &sel,
        true,
    )
    .unwrap_err();
    assert!(bin_err.contains("binary"));
}

#[test]
fn dirty_buffer_hunk_staging_preserves_utf8_bom() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("bom.txt");
    let mut head_bytes = Vec::from(&[0xEF, 0xBB, 0xBF][..]);
    head_bytes.extend_from_slice(b"alpha\nbeta\n");
    fs::write(&f, &head_bytes).unwrap();
    commit_whole(&ws, &["bom.txt"], "bom init");

    // In-memory dirty buffer (disk still has HEAD bytes, working_text does not include BOM char)
    let dirty_text = "alpha edited\nbeta\n";
    let head_text = ws.head_file_content(&f).unwrap();
    let diff = compute_diff(&head_text, dirty_text);
    let hunk_id = diff
        .hunks
        .iter()
        .find(|h| h.kind != HunkKind::Unchanged)
        .unwrap()
        .id;

    ws.stage_hunk(&f, dirty_text, hunk_id).unwrap();
    let staged_raw = read_raw_index_blob(dir.path(), "bom.txt").unwrap();
    assert!(
        staged_raw.starts_with(&[0xEF, 0xBB, 0xBF]),
        "dirty buffer hunk staging must preserve UTF-8 BOM, got: {staged_raw:?}"
    );
    assert_eq!(&staged_raw[3..], b"alpha edited\nbeta\n");
}
