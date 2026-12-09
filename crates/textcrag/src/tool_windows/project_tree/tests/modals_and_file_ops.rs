use super::*;
use crate::test_support::{make_ctx, text_ev};
use crag_core::ThemeKind;
use std::fs;

#[test]
fn file_op_modals_confirm_and_cancel_all_variants() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let tmp = TestTempDir::new("modals");
    let root = tmp.path();
    let vcs = HashMap::new();
    let mut st = ProjectTreeState::default();

    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: true,
        keymap: test_keymap(),
        pal: &pal,
    };

    // Helper: egui::Window runs a sizing frame on first open, so settle 2 frames before reading shapes
    let settle_modal = |st: &mut ProjectTreeState| {
        let _ = run_tree_frame(&ctx, raw_with(vec![]), st, &tctx);
        run_tree_frame(&ctx, raw_with(vec![]), st, &tctx).0
    };

    // 1. NewFile: Cancel button, then confirm via Enter
    st.file_op_modal = Some(FileOpModal::NewFile {
        parent_dir: root.to_path_buf(),
        name: "sub/created.txt".into(),
    });
    let out = settle_modal(&mut st);
    let cancel_p = find_text_pos(&out, "Cancel").expect("Cancel");
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            cancel_p,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    assert!(st.file_op_modal.is_none());
    assert!(!root.join("sub/created.txt").exists());

    st.file_op_modal = Some(FileOpModal::NewFile {
        parent_dir: root.to_path_buf(),
        name: "sub/created.txt".into(),
    });
    let (_, act) = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    let created = root.join("sub/created.txt");
    assert!(created.is_file());
    assert_eq!(act.created_file, Some(created.clone()));
    assert!(act.refresh_git);

    // 2. NewDir: Cancel via Escape, then confirm via Enter
    st.file_op_modal = Some(FileOpModal::NewDir {
        parent_dir: root.to_path_buf(),
        name: "mydir".into(),
    });
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Escape, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(st.file_op_modal.is_none());
    assert!(!root.join("mydir").exists());

    st.file_op_modal = Some(FileOpModal::NewDir {
        parent_dir: root.to_path_buf(),
        name: "mydir".into(),
    });
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(root.join("mydir").is_dir());
    assert!(
        st.expanded
            .contains(&crag_core::canonicalize_loose(&root.join("mydir")))
            || st.expanded.contains(&root.join("mydir"))
    );

    // 3. Rename: Cancel, then confirm via Enter
    st.file_op_modal = Some(FileOpModal::Rename {
        target: created.clone(),
        new_name: "renamed.txt".into(),
    });
    let out = settle_modal(&mut st);
    let cancel_p = find_text_pos(&out, "Cancel").expect("Cancel");
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            cancel_p,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    assert!(created.is_file());

    st.file_op_modal = Some(FileOpModal::Rename {
        target: created.clone(),
        new_name: "renamed.txt".into(),
    });
    let (_, act) = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    let renamed = root.join("sub/renamed.txt");
    assert!(renamed.is_file());
    assert_eq!(act.renamed_file, Some((created, renamed.clone())));

    // 4. Copy: Cancel, then confirm via Enter
    fs::write(&renamed, "hello copy").unwrap();
    st.file_op_modal = Some(FileOpModal::Copy {
        target: renamed.clone(),
        dest_name: "copied.txt".into(),
    });
    let out = settle_modal(&mut st);
    let cancel_p = find_text_pos(&out, "Cancel").expect("Cancel");
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            cancel_p,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    assert!(!root.join("sub/copied.txt").exists());

    st.file_op_modal = Some(FileOpModal::Copy {
        target: renamed.clone(),
        dest_name: "copied.txt".into(),
    });
    let (_, act) = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    let copied = root.join("sub/copied.txt");
    assert!(copied.is_file());
    assert_eq!(act.open_file, Some(copied.clone()));

    // 5. Move: Cancel, then confirm via Enter
    let moved = root.join("moved_dir/moved.txt");
    st.file_op_modal = Some(FileOpModal::Move {
        target: copied.clone(),
        dest_path: moved.to_string_lossy().into_owned(),
    });
    let out = settle_modal(&mut st);
    let cancel_p = find_text_pos(&out, "Cancel").expect("Cancel");
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            cancel_p,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    assert!(copied.is_file());

    st.file_op_modal = Some(FileOpModal::Move {
        target: copied.clone(),
        dest_path: moved.to_string_lossy().into_owned(),
    });
    let (_, act) = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(moved.is_file());
    assert_eq!(act.renamed_file, Some((copied, moved.clone())));

    // 6. ConfirmDelete on file (Cancel then Enter) AND on directory (Enter)
    st.selected = vec![moved.clone()];
    st.file_op_modal = Some(FileOpModal::ConfirmDelete {
        target: moved.clone(),
    });
    let out = settle_modal(&mut st);
    let cancel_p = find_text_pos(&out, "Cancel").expect("Cancel");
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            cancel_p,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    assert!(moved.is_file());

    st.file_op_modal = Some(FileOpModal::ConfirmDelete {
        target: moved.clone(),
    });
    let (_, act) = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(!moved.exists());
    assert!(!st.selected.contains(&moved));
    assert_eq!(act.deleted_file, Some((moved, String::new())));

    // Delete directory
    let del_dir = root.join("mydir");
    st.file_op_modal = Some(FileOpModal::ConfirmDelete {
        target: del_dir.clone(),
    });
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(!del_dir.exists());
    assert!(!st.expanded.contains(&del_dir));
}

#[test]
fn project_tree_file_op_refuses_overwrite_and_keyboard_navigation() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let tmp = TestTempDir::new("phase3_nav");
    let root = tmp.path();
    let f_a = root.join("a.rs");
    let f_b = root.join("b.rs");
    fs::write(&f_a, "original_a").unwrap();
    fs::write(&f_b, "original_b").unwrap();

    let vcs = HashMap::new();
    let mut st = ProjectTreeState::default();
    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: true,
        keymap: test_keymap(),
        pal: &pal,
    };

    // Overwrite refusal on NewFile
    st.file_op_modal = Some(FileOpModal::NewFile {
        parent_dir: root.to_path_buf(),
        name: "a.rs".into(),
    });
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(
        st.file_op_modal.is_some(),
        "modal must stay open when destination already exists"
    );
    assert!(
        st.file_op_error
            .as_deref()
            .is_some_and(|e| e.contains("already exists")),
        "expected overwrite error, got {:?}",
        st.file_op_error
    );
    assert_eq!(fs::read_to_string(&f_a).unwrap(), "original_a");

    // Overwrite refusal on Rename
    st.file_op_error = None;
    st.file_op_modal = Some(FileOpModal::Rename {
        target: f_a.clone(),
        new_name: "b.rs".into(),
    });
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(st.file_op_modal.is_some());
    assert!(st
        .file_op_error
        .as_deref()
        .is_some_and(|e| e.contains("already exists")));
    assert_eq!(fs::read_to_string(&f_b).unwrap(), "original_b");

    // Clear modal and exercise keyboard navigation: ArrowDown (root -> a.rs), Enter to open, Ctrl+D to compare
    st.file_op_modal = None;
    st.file_op_error = None;
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    // First ArrowDown selects project root, second ArrowDown selects first file (`a.rs`)
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowDown, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowDown, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert_eq!(st.selected.len(), 1);
    let first_sel = st.selected[0].clone();
    assert!(
        first_sel.ends_with("a.rs") || first_sel.ends_with("b.rs"),
        "expected a.rs or b.rs, got {first_sel:?}"
    );

    // Enter opens selected file
    let (_, act_open) = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert_eq!(act_open.open_file, Some(first_sel.clone()));

    // Ctrl+D on selected file requests compare_with_editor (or compare_files if 2 selected)
    let ctrl_d = raw_with(key_event(Key::D, egui::Modifiers::CTRL));
    let (_, act_diff) = run_tree_frame(&ctx, ctrl_d, &mut st, &tctx);
    assert_eq!(act_diff.compare_with_editor, Some(first_sel));
}

#[test]
fn project_tree_modals_error_display_clear_noop_and_fs_failure_paths() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let existing_file = root.join("existing.txt");
    let other_file = root.join("other.txt");
    let existing_dir = root.join("existing_dir");
    fs::write(&existing_file, "alpha").unwrap();
    fs::write(&other_file, "beta").unwrap();
    fs::create_dir_all(&existing_dir).unwrap();

    let vcs = HashMap::new();
    let mut st = ProjectTreeState::default();
    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: false,
        keymap: test_keymap(),
        pal: &pal,
    };

    let enter_key = || raw_with(key_event(Key::Enter, egui::Modifiers::NONE));

    // 1. NewFile overwrite -> renders inline error label on next frame -> typing clears error
    st.file_op_modal = Some(FileOpModal::NewFile {
        parent_dir: root.to_path_buf(),
        name: "existing.txt".into(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st.file_op_error.is_some());
    // Settle modal frame so error label is painted and TextEdit acquires focus
    let (out_err, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert!(find_text_pos(&out_err, "already exists").is_some());
    let _ = run_tree_frame(&ctx, raw_with(vec![text_ev("2")]), &mut st, &tctx);
    assert!(
        st.file_op_error.is_none(),
        "editing text in modal must clear inline error"
    );

    // 2. NewFile fs failure (parent_dir is a regular file, not a directory)
    st.file_op_modal = Some(FileOpModal::NewFile {
        parent_dir: existing_file.clone(),
        name: "nested.txt".into(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st
        .file_op_error
        .as_deref()
        .is_some_and(|e| e.contains("Create failed:")));

    // 3. NewDir: already exists, fs failure, and Cancel button click
    st.file_op_error = None;
    st.file_op_modal = Some(FileOpModal::NewDir {
        parent_dir: root.to_path_buf(),
        name: "existing_dir".into(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st
        .file_op_error
        .as_deref()
        .is_some_and(|e| e.contains("Target already exists")));

    st.file_op_error = None;
    st.file_op_modal = Some(FileOpModal::NewDir {
        parent_dir: existing_file.clone(),
        name: "child_dir".into(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st
        .file_op_error
        .as_deref()
        .is_some_and(|e| e.contains("Create dir failed:")));

    st.file_op_error = None;
    st.file_op_modal = Some(FileOpModal::NewDir {
        parent_dir: root.to_path_buf(),
        name: "cancelled_dir".into(),
    });
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let (out_nd, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let cancel_pos = find_text_pos(&out_nd, "Cancel").expect("NewDir Cancel");
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            cancel_pos,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    assert!(st.file_op_modal.is_none());
    assert!(!root.join("cancelled_dir").exists());

    // 4. Rename: same-name no-op, fs failure on missing source, and target without parent
    st.file_op_modal = Some(FileOpModal::Rename {
        target: existing_file.clone(),
        new_name: "existing.txt".into(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st.file_op_modal.is_none());

    st.file_op_modal = Some(FileOpModal::Rename {
        target: root.join("missing_src.txt"),
        new_name: "renamed_missing.txt".into(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st
        .file_op_error
        .as_deref()
        .is_some_and(|e| e.contains("Rename failed:")));

    st.file_op_error = None;
    st.file_op_modal = Some(FileOpModal::Rename {
        target: PathBuf::new(),
        new_name: "orphan.txt".into(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st.file_op_modal.is_none());

    // 5. Copy: overwrite refusal, fs failure on missing source, and target without parent
    st.file_op_modal = Some(FileOpModal::Copy {
        target: existing_file.clone(),
        dest_name: "other.txt".into(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st
        .file_op_error
        .as_deref()
        .is_some_and(|e| e.contains("Target already exists")));

    st.file_op_error = None;
    st.file_op_modal = Some(FileOpModal::Copy {
        target: root.join("missing_copy_src.txt"),
        dest_name: "copy_dest.txt".into(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st
        .file_op_error
        .as_deref()
        .is_some_and(|e| e.contains("Copy failed:")));

    st.file_op_error = None;
    st.file_op_modal = Some(FileOpModal::Copy {
        target: PathBuf::new(),
        dest_name: "copy_dest.txt".into(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st.file_op_modal.is_none());

    // 6. Move: same-path no-op, overwrite refusal, and fs failure on missing source
    st.file_op_modal = Some(FileOpModal::Move {
        target: existing_file.clone(),
        dest_path: existing_file.to_string_lossy().into_owned(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st.file_op_modal.is_none());

    st.file_op_modal = Some(FileOpModal::Move {
        target: existing_file.clone(),
        dest_path: other_file.to_string_lossy().into_owned(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st
        .file_op_error
        .as_deref()
        .is_some_and(|e| e.contains("Target already exists")));

    st.file_op_error = None;
    st.file_op_modal = Some(FileOpModal::Move {
        target: root.join("missing_move_src.txt"),
        dest_path: root.join("moved_dest.txt").to_string_lossy().into_owned(),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st
        .file_op_error
        .as_deref()
        .is_some_and(|e| e.contains("Move failed:")));

    // 7. ConfirmDelete: fs failure on missing path + render inline error label in dialog
    st.file_op_error = None;
    st.file_op_modal = Some(FileOpModal::ConfirmDelete {
        target: root.join("missing_del.txt"),
    });
    let _ = run_tree_frame(&ctx, enter_key(), &mut st, &tctx);
    assert!(st
        .file_op_error
        .as_deref()
        .is_some_and(|e| e.contains("Delete failed:")));
    let (out_del_err, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert!(find_text_pos(&out_del_err, "Delete failed:").is_some());
}

#[test]
fn rename_and_move_update_selection_for_f5_copy() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let tmp = TestTempDir::new("rename_move_selection");
    let root = tmp.path();
    let sub_dir = root.join("sub");
    fs::create_dir_all(&sub_dir).unwrap();
    let orig = root.join("alpha.txt");
    fs::write(&orig, "payload").unwrap();

    let vcs = HashMap::new();
    let mut st = ProjectTreeState::default();
    st.expanded.insert(root.to_path_buf());
    st.selected = vec![orig.clone()];

    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: false,
        keymap: test_keymap(),
        pal: &pal,
    };

    // Rename alpha.txt -> beta.txt
    st.file_op_modal = Some(FileOpModal::Rename {
        target: orig.clone(),
        new_name: "beta.txt".into(),
    });
    let (_, act_ren) = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    let renamed = root.join("beta.txt");
    assert_eq!(act_ren.renamed_file, Some((orig.clone(), renamed.clone())));
    assert_eq!(
        st.selected,
        vec![renamed.clone()],
        "Rename must update Project selection to the new path"
    );

    // Immediately press F5 without reselecting -> Copy dialog must target beta.txt and succeed!
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::F5, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    match &st.file_op_modal {
        Some(FileOpModal::Copy { target, dest_name }) => {
            assert_eq!(target, &renamed);
            assert_eq!(dest_name, "copy_beta.txt");
        }
        other => panic!("expected Copy modal targeting beta.txt, got {other:?}"),
    }
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(st.file_op_modal.is_none());
    assert!(st.file_op_error.is_none());
    assert_eq!(
        fs::read_to_string(root.join("copy_beta.txt")).unwrap(),
        "payload"
    );

    // Move beta.txt -> sub/gamma.txt
    let moved = sub_dir.join("gamma.txt");
    st.file_op_modal = Some(FileOpModal::Move {
        target: renamed.clone(),
        dest_path: moved.to_string_lossy().into_owned(),
    });
    let (_, act_mov) = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert_eq!(act_mov.renamed_file, Some((renamed, moved.clone())));
    assert_eq!(
        st.selected,
        vec![moved.clone()],
        "Move must update Project selection to the destination path"
    );
    assert!(
        st.expanded.contains(&sub_dir),
        "Move must expand the destination parent folder"
    );

    // Press F5 without reselecting -> Copy dialog must target sub/gamma.txt and succeed!
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::F5, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    match &st.file_op_modal {
        Some(FileOpModal::Copy { target, dest_name }) => {
            assert_eq!(target, &moved);
            assert_eq!(dest_name, "copy_gamma.txt");
        }
        other => panic!("expected Copy modal targeting sub/gamma.txt, got {other:?}"),
    }
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(st.file_op_modal.is_none());
    assert!(st.file_op_error.is_none());
    assert_eq!(
        fs::read_to_string(sub_dir.join("copy_gamma.txt")).unwrap(),
        "payload"
    );
}

#[test]
fn confirm_delete_skips_file_read_and_prunes_deleted_subtree_and_toolbar_clears_stale_error() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let tmp = TestTempDir::new("confirm_delete_no_read");
    let root = tmp.path();
    let big_file = root.join("large_payload.bin");
    fs::write(&big_file, "should_never_be_loaded_into_memory").unwrap();

    let dir_tree = root.join("parent_dir");
    let nested_dir = dir_tree.join("nested");
    let nested_file = nested_dir.join("leaf.rs");
    fs::create_dir_all(&nested_dir).unwrap();
    fs::write(&nested_file, "fn leaf() {}").unwrap();

    let vcs = HashMap::new();
    let mut st = ProjectTreeState::default();
    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: false,
        keymap: test_keymap(),
        pal: &pal,
    };

    // Regression: ConfirmDelete must delete without reading the file's contents into `deleted_file`.
    st.selected = vec![big_file.clone()];
    st.file_op_modal = Some(FileOpModal::ConfirmDelete {
        target: big_file.clone(),
    });
    let (_, act) = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(!big_file.exists());
    assert_eq!(
        act.deleted_file,
        Some((big_file, String::new())),
        "ConfirmDelete must not read file contents into memory before deleting"
    );

    // Regression: Deleting a parent directory prunes deleted descendant paths from selected & expanded.
    let canon_nested_dir = crag_core::canonicalize_loose(&nested_dir);
    let canon_nested_file = crag_core::canonicalize_loose(&nested_file);
    st.expanded.insert(canon_nested_dir.clone());
    st.selected = vec![canon_nested_file.clone()];
    st.file_op_modal = Some(FileOpModal::ConfirmDelete {
        target: dir_tree.clone(),
    });
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(!dir_tree.exists());
    assert!(!st.expanded.contains(&canon_nested_dir));
    assert!(!st.selected.contains(&canon_nested_file));

    // Regression: Opening a new file-op modal from the merged Project header clears any stale `file_op_error`.
    st.file_op_error = Some("stale error".into());
    st.trigger_new_dir(Some(root));
    assert!(matches!(st.file_op_modal, Some(FileOpModal::NewDir { .. })));
    assert!(st.file_op_error.is_none());
}

#[cfg(unix)]
#[test]
fn confirm_delete_directory_symlink_removes_only_symlink_preserving_target() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let tmp = TestTempDir::new("symlink_delete");
    let root = tmp.path();
    let real_dir = root.join("real_dir");
    fs::create_dir_all(&real_dir).unwrap();
    let precious = real_dir.join("precious.txt");
    fs::write(&precious, "keep me").unwrap();
    let link_dir = root.join("link_dir");
    std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();

    let vcs = HashMap::new();
    let mut st = ProjectTreeState::default();
    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: false,
        keymap: test_keymap(),
        pal: &pal,
    };

    st.file_op_modal = Some(FileOpModal::ConfirmDelete {
        target: link_dir.clone(),
    });
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );

    assert!(
        fs::symlink_metadata(&link_dir).is_err(),
        "directory symlink itself must be unlinked"
    );
    assert_eq!(
        fs::read_to_string(&precious).unwrap(),
        "keep me",
        "deleting a directory symlink must preserve the target directory contents"
    );
}

#[cfg(unix)]
#[test]
fn project_tree_read_dir_preserves_symlink_path_on_delete_and_blocks_dangling_clobber() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let tmp = TestTempDir::new("tree_symlink_e2e");
    let root = tmp.path().join("proj");
    let ext_dir = tmp.path().join("external");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&ext_dir).unwrap();
    let secret = ext_dir.join("external_secret.txt");
    fs::write(&secret, "do not touch").unwrap();

    let link_to_ext = root.join("link_to_ext");
    std::os::unix::fs::symlink(&ext_dir, &link_to_ext).unwrap();

    // Dangling symlink must still be detected by `validate_non_existing_target`.
    let dangling = root.join("dangling_link");
    std::os::unix::fs::symlink(tmp.path().join("missing_target"), &dangling).unwrap();
    assert!(model::validate_non_existing_target(&dangling).is_err());

    let vcs = HashMap::new();
    let mut st = ProjectTreeState::default();
    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(&root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: false,
        keymap: test_keymap(),
        pal: &pal,
    };

    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let link_row_path = st
        .model
        .visible_rows()
        .iter()
        .find(|r| r.label == "link_to_ext")
        .map(|r| r.path.clone())
        .expect("link_to_ext row must be listed");
    assert!(
        link_row_path.ends_with("link_to_ext"),
        "TreeModel::read_dir_cached must preserve symlink path, got {}",
        link_row_path.display()
    );

    st.file_op_modal = Some(FileOpModal::ConfirmDelete {
        target: link_row_path,
    });
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );

    assert!(fs::symlink_metadata(&link_to_ext).is_err());
    assert_eq!(fs::read_to_string(&secret).unwrap(), "do not touch");
}
