use super::*;
use crate::test_support::make_ctx;
use crag_core::ThemeKind;
use std::fs;

#[test]
fn project_tree_empty_state_when_no_folder_open() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let vcs: HashMap<PathBuf, FileVcsStatus> = HashMap::new();
    let mut st = ProjectTreeState::default();

    let (out, _) = run_tree_frame(
        &ctx,
        raw_with(vec![]),
        &mut st,
        &ProjectTreeContext {
            focused: false,
            project_root: None,
            git_workdir: None,
            vcs_statuses: &vcs,
            compact_dirs: true,
            keymap: test_keymap(),
            pal: &pal,
        },
    );
    assert!(find_text_pos(&out, "No folder open").is_some());
}

#[test]
fn project_tree_compact_dirs_reveal_selection_compare_context_menus_and_shortcuts() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::LimestoneLight, 15.0);
    let tmp = TestTempDir::new("tree");
    let root = tmp.path();
    let deep = root.join("src").join("main").join("java");
    fs::create_dir_all(&deep).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::create_dir_all(root.join("target")).unwrap();
    let f1 = deep.join("App.java");
    let f2 = root.join("README.md");
    let f3 = root.join("Cargo.toml");
    fs::write(&f1, "class App {}").unwrap();
    fs::write(&f2, "# readme").unwrap();
    fs::write(&f3, "[package]").unwrap();

    let mut vcs = HashMap::new();
    vcs.insert(crag_core::canonicalize_loose(&f1), FileVcsStatus::Added);

    let mut st = ProjectTreeState::default();
    st.reveal_file(root, &f1);
    let canon_deep = crag_core::canonicalize_loose(&deep);
    let canon_root = crag_core::canonicalize_loose(root);
    assert!(st.expanded.contains(&canon_deep));
    assert!(st.expanded.contains(&canon_root));

    let compact_ctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: true,
        keymap: test_keymap(),
        pal: &pal,
    };

    // Compact single-child folders collapses `src/main/java`
    let (out_compact, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
    assert!(find_text_pos(&out_compact, "src/main/java").is_some());
    assert!(find_text_pos(&out_compact, "App.java").is_some());

    // Non-compact + sort_by_type + unfocused selection
    st.sort_by_type = true;
    let _ = run_tree_frame(
        &ctx,
        raw_with(vec![]),
        &mut st,
        &ProjectTreeContext {
            focused: false,
            compact_dirs: false,
            ..compact_ctx
        },
    );
    st.sort_by_type = false;

    // Hover dir row & click directory to collapse & Ctrl+click directory deduplication regression test
    let dir_pos = find_text_pos(&out_compact, "src/main/java").expect("compact dir");
    let _ = run_tree_frame(
        &ctx,
        raw_with(vec![egui::Event::PointerMoved(dir_pos)]),
        &mut st,
        &compact_ctx,
    );
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            dir_pos,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &compact_ctx,
    );
    assert!(!st.expanded.contains(&canon_deep));

    // Ctrl+click already-selected directory toggles it OFF without expanding,
    // and Ctrl+click again selects it back without expanding or duplicating.
    let ctrl_dir = raw_with(click_at(
        dir_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::CTRL,
    ));
    let (_, act_desel) = run_tree_frame(&ctx, ctrl_dir, &mut st, &compact_ctx);
    assert!(act_desel.focus_tree);
    assert!(st.selected.is_empty());
    assert!(!st.expanded.contains(&canon_deep));

    let ctrl_dir_again = raw_with(click_at(
        dir_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::CTRL,
    ));
    let (_, act_resel) = run_tree_frame(&ctx, ctrl_dir_again, &mut st, &compact_ctx);
    assert!(act_resel.focus_tree);
    assert_eq!(st.selected.len(), 1);
    assert!(!st.expanded.contains(&canon_deep));

    // Plain click on collapsed directory expands it and focuses tree.
    let (_, act_exp) = run_tree_frame(
        &ctx,
        raw_with(click_at(
            dir_pos,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &compact_ctx,
    );
    assert!(act_exp.focus_tree);
    assert_eq!(st.selected.len(), 1);
    assert!(st.expanded.contains(&canon_deep));

    // Directory right-click context menu: New File, New Directory, Rename, Delete
    for (menu_lbl, check_variant) in [
        ("New File...", "new_file"),
        ("New Directory...", "new_dir"),
        ("Rename...", "rename"),
        ("Delete...", "delete"),
    ] {
        let _ = run_tree_frame(
            &ctx,
            raw_with(click_at(
                dir_pos,
                egui::PointerButton::Secondary,
                egui::Modifiers::NONE,
            )),
            &mut st,
            &compact_ctx,
        );
        let (out_cm, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
        let item_pos = find_text_pos(&out_cm, menu_lbl).expect(menu_lbl);
        let _ = run_tree_frame(
            &ctx,
            raw_with(click_at(
                item_pos,
                egui::PointerButton::Primary,
                egui::Modifiers::NONE,
            )),
            &mut st,
            &compact_ctx,
        );
        match check_variant {
            "new_file" => assert!(matches!(
                st.file_op_modal,
                Some(FileOpModal::NewFile { .. })
            )),
            "new_dir" => assert!(matches!(st.file_op_modal, Some(FileOpModal::NewDir { .. }))),
            "rename" => assert!(matches!(st.file_op_modal, Some(FileOpModal::Rename { .. }))),
            "delete" => assert!(matches!(
                st.file_op_modal,
                Some(FileOpModal::ConfirmDelete { .. })
            )),
            _ => unreachable!(),
        }
        st.file_op_modal = None;
        let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
    }

    // Single-click always opens file + Ctrl/Cmd+click multi-selection & Ctrl+D Compare
    let (out_files, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
    let f2_pos = find_text_pos(&out_files, "README.md").expect("README.md");
    let f3_pos = find_text_pos(&out_files, "Cargo.toml").expect("Cargo.toml");

    // Plain single click opens file and selects it
    let (_, act) = run_tree_frame(
        &ctx,
        raw_with(click_at(
            f2_pos,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &compact_ctx,
    );
    assert_eq!(act.open_file, Some(crag_core::canonicalize_loose(&f2)));
    assert_eq!(st.selected, vec![crag_core::canonicalize_loose(&f2)]);

    // Hover over Cargo.toml, then Cmd+click Cargo.toml -> 2 selected without opening
    let _ = run_tree_frame(
        &ctx,
        raw_with(vec![egui::Event::PointerMoved(f3_pos)]),
        &mut st,
        &compact_ctx,
    );
    let cmd_f3 = raw_with(click_at(
        f3_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::MAC_CMD,
    ));
    let (_, act_cmd) = run_tree_frame(&ctx, cmd_f3, &mut st, &compact_ctx);
    assert!(act_cmd.open_file.is_none());
    assert_eq!(st.selected.len(), 2);

    // Reset selection with single-click README.md, then Ctrl+click Cargo.toml -> 2 selected without opening
    let (_, act_f2) = run_tree_frame(
        &ctx,
        raw_with(click_at(
            f2_pos,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &compact_ctx,
    );
    assert_eq!(act_f2.open_file, Some(crag_core::canonicalize_loose(&f2)));
    let ctrl_f3 = raw_with(click_at(
        f3_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::CTRL,
    ));
    let (_, act_ctrl) = run_tree_frame(&ctx, ctrl_f3, &mut st, &compact_ctx);
    assert!(act_ctrl.open_file.is_none());
    assert_eq!(st.selected.len(), 2);

    // Ctrl+D compares the 2 selected files
    let ctrl_d = raw_with(key_event(Key::D, egui::Modifiers::CTRL));
    let (_, act) = run_tree_frame(&ctx, ctrl_d, &mut st, &compact_ctx);
    assert!(act.compare_files.is_some());

    // File context menu with 2 selected -> Compare Selected Files
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            f2_pos,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &compact_ctx,
    );
    let (out_cm2, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
    let cmp_pos = find_text_pos(&out_cm2, "Compare Selected Files").expect("Compare Selected");
    let (_, act) = run_tree_frame(
        &ctx,
        raw_with(click_at(
            cmp_pos,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &compact_ctx,
    );
    assert!(act.compare_files.is_some());

    // Select single file -> test file context menu items (Open, Compare File with Editor, Compare With..., Rename, Copy, Move, Delete)
    st.selected = vec![crag_core::canonicalize_loose(&f2)];
    for lbl in [
        "Open",
        "Compare File with Editor",
        "Compare With...",
        "Rename...",
        "Copy...",
        "Move...",
        "Delete...",
    ] {
        let _ = run_tree_frame(
            &ctx,
            raw_with(click_at(
                f2_pos,
                egui::PointerButton::Secondary,
                egui::Modifiers::NONE,
            )),
            &mut st,
            &compact_ctx,
        );
        let (out_cm, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
        let p = find_text_pos(&out_cm, lbl).expect(lbl);
        let _ = run_tree_frame(
            &ctx,
            raw_with(click_at(
                p,
                egui::PointerButton::Primary,
                egui::Modifiers::NONE,
            )),
            &mut st,
            &compact_ctx,
        );
        st.file_op_modal = None;
        let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
    }

    // Keyboard CRUD shortcuts: Alt+Insert, Shift+F6, F5, F6, Delete, Escape
    for (key, mods) in [
        (Key::Insert, egui::Modifiers::ALT),
        (Key::F6, egui::Modifiers::SHIFT),
        (Key::F5, egui::Modifiers::NONE),
        (Key::F6, egui::Modifiers::NONE),
        (Key::Delete, egui::Modifiers::NONE),
    ] {
        st.file_op_modal = None;
        let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
        let rk = raw_with(key_event(key, mods));
        let _ = run_tree_frame(&ctx, rk, &mut st, &compact_ctx);
        assert!(st.file_op_modal.is_some(), "expected modal for {key:?}");
    }
    st.file_op_modal = None;
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);

    // Escape with empty speed search focuses editor
    let (_, act) = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Escape, egui::Modifiers::NONE)),
        &mut st,
        &compact_ctx,
    );
    assert!(act.focus_editor);

    // Speed search in Project scope matches deep file & filters out non-matching dirs
    st.quick_filter.query = "App".into();
    let (out_ss, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
    assert!(find_text_pos(&out_ss, "App.java").is_some());
    assert!(find_text_pos(&out_ss, "README.md").is_none());

    // Speed search matching a directory name itself
    st.quick_filter.query = "java".into();
    let (out_ss_dir, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
    assert!(find_text_pos(&out_ss_dir, "src/main/java").is_some());

    // Speed search with no match prunes subdirectories
    st.quick_filter.query = "zzznomatch".into();
    let (out_ss_none, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
    assert!(find_text_pos(&out_ss_none, "src/main/java").is_none());
}

#[test]
fn toolbar_icon_buttons_and_active_target_dir_paths() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let tmp = TestTempDir::new("toolbar");
    let root = tmp.path();
    let f1 = root.join("one.rs");
    let f2 = root.join("two.rs");
    let sub = root.join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::write(&f1, "").unwrap();
    fs::write(&f2, "").unwrap();

    let vcs = HashMap::new();
    let mut st = ProjectTreeState::default();

    // active_target_dir: None -> root, dir -> dir, file -> file.parent()
    let canon_root = crag_core::canonicalize_loose(root);
    let canon_sub = crag_core::canonicalize_loose(&sub);
    assert_eq!(st.active_target_dir(Some(root)), Some(canon_root.clone()));
    st.selected = vec![sub.clone()];
    assert_eq!(st.active_target_dir(Some(root)), Some(canon_sub));
    st.selected = vec![f1.clone(), f2.clone()];
    assert_eq!(st.active_target_dir(Some(root)), Some(canon_root));

    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: true,
        keymap: test_keymap(),
        pal: &pal,
    };

    // Merged Project tool-window header actions: New Directory, New File, and Compare Selected
    assert_eq!(st.selected_compare_pair(), Some((f1.clone(), f2.clone())));
    st.trigger_new_dir(Some(root));
    assert!(matches!(st.file_op_modal, Some(FileOpModal::NewDir { .. })));
    st.file_op_modal = None;

    st.trigger_new_file(Some(root));
    assert!(matches!(
        st.file_op_modal,
        Some(FileOpModal::NewFile { .. })
    ));
    st.file_op_modal = None;

    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert_eq!(st.selected_compare_pair(), Some((f1, f2)));
}

#[test]
fn project_tree_keyboard_navigation_arrows_enter_and_empty_selection_guards() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let vcs = HashMap::new();
    let mut st = ProjectTreeState::default();

    // 1. With no project_root and no selection: header triggers and keyboard shortcuts are safe no-ops
    let no_root_ctx = ProjectTreeContext {
        focused: true,
        project_root: None,
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: false,
        keymap: test_keymap(),
        pal: &pal,
    };
    let (out_empty, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &no_root_ctx);
    assert!(
        find_text_pos(&out_empty, "No folder open.").is_some(),
        "Empty project tree should render empty-state hint"
    );
    st.trigger_new_dir(None);
    st.trigger_new_file(None);
    assert!(st.file_op_modal.is_none());
    assert!(st.selected_compare_pair().is_none());
    for (key, mods) in [
        (Key::Insert, egui::Modifiers::ALT),
        (Key::F6, egui::Modifiers::SHIFT),
        (Key::F5, egui::Modifiers::NONE),
        (Key::F6, egui::Modifiers::NONE),
        (Key::Delete, egui::Modifiers::NONE),
        (Key::D, egui::Modifiers::CTRL),
        (Key::Enter, egui::Modifiers::NONE),
    ] {
        let rk = raw_with(key_event(key, mods));
        let (_, act) = run_tree_frame(&ctx, rk, &mut st, &no_root_ctx);
        assert!(st.file_op_modal.is_none());
        assert!(act.compare_files.is_none());
        assert!(act.compare_with_editor.is_none());
        assert!(act.open_file.is_none());
    }

    // 2. Hermetic tree with non-empty dir, empty dir, and root file for ArrowUp/Right/Left/Enter nav
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let dir_a = root.join("dir_a");
    let dir_empty = root.join("dir_empty");
    fs::create_dir_all(&dir_a).unwrap();
    fs::create_dir_all(&dir_empty).unwrap();
    let alpha = dir_a.join("alpha.rs");
    let z_file = root.join("z_file.rs");
    fs::write(&alpha, "fn alpha() {}").unwrap();
    fs::write(&z_file, "fn z() {}").unwrap();

    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: false,
        keymap: test_keymap(),
        pal: &pal,
    };

    // Prime visible_rows: [root, dir_a, dir_empty, z_file.rs]
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);

    // ArrowRight & ArrowLeft with empty selection are safe no-ops
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowRight, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowLeft, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(st.selected.is_empty());

    // ArrowUp with empty selection selects the last visible row (`z_file.rs`)
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowUp, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert_eq!(st.selected, vec![crag_core::canonicalize_loose(&z_file)]);

    let canon_root = crag_core::canonicalize_loose(root);
    let canon_dir_a = crag_core::canonicalize_loose(&dir_a);
    let canon_dir_empty = crag_core::canonicalize_loose(&dir_empty);

    // ArrowUp moves to `dir_empty`, then to `dir_a`
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowUp, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert_eq!(st.selected, vec![canon_dir_empty.clone()]);
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowUp, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert_eq!(st.selected, vec![canon_dir_a.clone()]);

    // ArrowRight on collapsed `dir_a` expands it
    assert!(!st.expanded.contains(&canon_dir_a));
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowRight, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(st.expanded.contains(&canon_dir_a));

    // Next frame populates `alpha.rs` in visible_rows; ArrowRight on expanded `dir_a` descends into child
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowRight, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert_eq!(st.selected, vec![crag_core::canonicalize_loose(&alpha)]);

    // ArrowRight on a file row is a no-op
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowRight, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert_eq!(st.selected, vec![crag_core::canonicalize_loose(&alpha)]);

    // ArrowLeft on a file jumps to parent directory (`dir_a`)
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowLeft, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert_eq!(st.selected, vec![canon_dir_a.clone()]);

    // ArrowLeft on expanded non-root `dir_a` collapses it
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowLeft, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(!st.expanded.contains(&canon_dir_a));

    // ArrowLeft on collapsed `dir_a` jumps to `root`
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowLeft, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert_eq!(st.selected, vec![canon_root.clone()]);

    // ArrowLeft on expanded `root` keeps root expanded (cannot collapse project root)
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowLeft, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(st.expanded.contains(&canon_root));

    // Ctrl+D on a single directory does not trigger compare_with_editor
    let ctrl_d = raw_with(key_event(Key::D, egui::Modifiers::CTRL));
    let (_, act_dir_d) = run_tree_frame(&ctx, ctrl_d, &mut st, &tctx);
    assert!(act_dir_d.compare_with_editor.is_none());

    // Enter toggles directory expansion (expand then collapse)
    st.selected = vec![canon_dir_a.clone()];
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(st.expanded.contains(&canon_dir_a));
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(!st.expanded.contains(&canon_dir_a));

    // ArrowRight on an expanded empty directory keeps selection on `dir_empty`
    st.selected = vec![canon_dir_empty.clone()];
    st.expanded.insert(canon_dir_empty.clone());
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::ArrowRight, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert_eq!(st.selected, vec![canon_dir_empty]);
}

#[test]
fn large_tree_virtualizes_rows_and_scrolls_selected_into_view() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let tmp = TestTempDir::new("virtual_tree");
    let root = tmp.path();
    for i in 0..220 {
        fs::write(root.join(format!("f_{i:03}.txt")), "x").unwrap();
    }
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

    let (out, _) = run_tree_frame(
        &ctx,
        test_support::raw_input_sized(320.0, 360.0, vec![]),
        &mut st,
        &tctx,
    );
    let mut texts = Vec::new();
    test_support::collect_text_rects(&out.shapes, &mut texts);
    let painted_files = texts
        .into_iter()
        .filter(|(t, _)| {
            t.starts_with("f_") && Path::new(t).extension().is_some_and(|ext| ext == "txt")
        })
        .count();
    assert!(
        painted_files > 0 && painted_files < 60,
        "expected virtualized tree viewport (<60 of 220 files painted), got {painted_files}"
    );
    assert!(find_text_pos(&out, "f_215.txt").is_none());

    let target = crag_core::canonicalize_loose(&root.join("f_215.txt"));
    st.selected = vec![target];
    st.nav_scroll_needed = true;
    let mut revealed = false;
    for _ in 0..20 {
        let (step_out, _) = run_tree_frame(
            &ctx,
            test_support::raw_input_sized(320.0, 360.0, vec![]),
            &mut st,
            &tctx,
        );
        if find_text_pos(&step_out, "f_215.txt").is_some() {
            revealed = true;
            break;
        }
    }
    assert!(
        revealed,
        "selecting off-screen row via nav_scroll_needed must scroll f_215.txt into view"
    );
}

#[test]
fn project_tree_context_menu_git_show_history_for_file_dir_root_and_non_repo() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);
    let tmp = TestTempDir::new("pt_history");
    let root = crag_core::canonicalize_loose(tmp.path());
    let src = root.join("src");
    fs::create_dir_all(&src).unwrap();
    let main_rs = src.join("main.rs");
    fs::write(&main_rs, "fn main() {}\n").unwrap();
    let vcs: HashMap<PathBuf, FileVcsStatus> = HashMap::new();

    let mut st = ProjectTreeState::default();
    st.reveal_file(&root, &main_rs);
    let root_name = root
        .file_name()
        .map_or_default(|s| s.to_string_lossy().to_string());

    let repo_ctx = ProjectTreeContext {
        focused: true,
        project_root: Some(&root),
        git_workdir: Some(&root),
        vcs_statuses: &vcs,
        compact_dirs: false,
        keymap: test_keymap(),
        pal: &pal,
    };

    let trigger_show_history =
        |label: &str, st: &mut ProjectTreeState| -> Option<(PathBuf, bool)> {
            let (out0, _) = run_tree_frame(&ctx, raw_with(vec![]), st, &repo_ctx);
            let target_pos = find_text_pos(&out0, label).expect("target tree row visible");
            let _ = run_tree_frame(
                &ctx,
                raw_with(click_at(
                    target_pos,
                    egui::PointerButton::Secondary,
                    egui::Modifiers::NONE,
                )),
                st,
                &repo_ctx,
            );
            let (out_menu, _) = run_tree_frame(&ctx, raw_with(vec![]), st, &repo_ctx);
            let git_pos = find_text_pos(&out_menu, "Git")?;
            let (out_sub1, _) = run_tree_frame(
                &ctx,
                raw_with(vec![egui::Event::PointerMoved(git_pos)]),
                st,
                &repo_ctx,
            );
            let (out_sub, _) = if find_text_pos(&out_sub1, "Show History").is_some() {
                (out_sub1, ProjectTreeOutcome::default())
            } else {
                run_tree_frame(&ctx, raw_with(vec![]), st, &repo_ctx)
            };
            let hist_pos = find_text_pos(&out_sub, "Show History")
                .expect("Show History item inside Git submenu");
            let (_, outcome) = run_tree_frame(
                &ctx,
                raw_with(click_at(
                    hist_pos,
                    egui::PointerButton::Primary,
                    egui::Modifiers::NONE,
                )),
                st,
                &repo_ctx,
            );
            outcome.show_git_history
        };

    // File row
    assert_eq!(
        trigger_show_history("main.rs", &mut st),
        Some((crag_core::canonicalize_loose(&main_rs), false))
    );
    // Nested directory row
    assert_eq!(
        trigger_show_history("src", &mut st),
        Some((crag_core::canonicalize_loose(&src), true))
    );
    // Root directory row (depth == 0)
    assert_eq!(
        trigger_show_history(&root_name, &mut st),
        Some((crag_core::canonicalize_loose(&root), true))
    );

    // Outside a Git repo (`git_workdir: None`) -> Git submenu is completely hidden.
    let no_repo_ctx = ProjectTreeContext {
        git_workdir: None,
        ..repo_ctx
    };
    let (out0, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &no_repo_ctx);
    let file_pos = find_text_pos(&out0, "main.rs").unwrap();
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            file_pos,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &no_repo_ctx,
    );
    let (out_no_repo, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &no_repo_ctx);
    assert!(
        find_text_pos(&out_no_repo, "Show History").is_none(),
        "Show History must not appear outside a Git repository"
    );
    assert!(
        find_text_pos(&out_no_repo, "Git").is_none(),
        "Git submenu must not appear when git_workdir is None"
    );
}

#[test]
fn tree_model_expand_collapse_subtree_and_copy_dir_recursive() {
    let tmp = TestTempDir::new("subtree_copy");
    let root = tmp.path();
    let sub_a = root.join("alpha");
    let sub_a_nested = sub_a.join("nested");
    let sub_b = root.join("beta");
    fs::create_dir_all(&sub_a_nested).unwrap();
    fs::create_dir_all(&sub_b).unwrap();
    fs::write(sub_a_nested.join("deep.rs"), "fn deep() {}\n").unwrap();
    fs::write(sub_b.join("b.txt"), "hi\n").unwrap();

    let mut model = TreeModel::default();
    let canon_root = model.sync_cache(Some(root), false).unwrap();
    let mut expanded = HashSet::new();

    model.expand_subtree(&canon_root, &mut expanded, false, 64);
    assert!(expanded.contains(&canon_root));
    assert!(expanded.contains(&crag_core::canonicalize_loose(&sub_a)));
    assert!(expanded.contains(&crag_core::canonicalize_loose(&sub_a_nested)));
    assert!(expanded.contains(&crag_core::canonicalize_loose(&sub_b)));

    // Collapsing root collapses descendants but keeps root itself expanded.
    model.collapse_subtree(&canon_root, Some(&canon_root), &mut expanded);
    assert!(expanded.contains(&canon_root));
    assert!(!expanded.contains(&crag_core::canonicalize_loose(&sub_a)));
    assert!(!expanded.contains(&crag_core::canonicalize_loose(&sub_a_nested)));
    assert!(!expanded.contains(&crag_core::canonicalize_loose(&sub_b)));

    // Collapsing a non-root subtree removes it and its descendants.
    model.expand_subtree(&sub_a, &mut expanded, false, 64);
    assert!(expanded.contains(&crag_core::canonicalize_loose(&sub_a_nested)));
    model.collapse_subtree(&sub_a, Some(&canon_root), &mut expanded);
    assert!(expanded.contains(&canon_root));
    assert!(!expanded.contains(&crag_core::canonicalize_loose(&sub_a)));
    assert!(!expanded.contains(&crag_core::canonicalize_loose(&sub_a_nested)));

    // Recursive directory copy succeeds for sibling destination and rejects self-nesting.
    let copy_dest = root.join("alpha_copy");
    model::copy_dir_recursive(&sub_a, &copy_dest).unwrap();
    assert!(copy_dest.join("nested").join("deep.rs").is_file());
    assert!(
        model::copy_dir_recursive(&sub_a, &sub_a.join("into_self")).is_err(),
        "copy_dir_recursive must reject copying a directory into itself"
    );
}
