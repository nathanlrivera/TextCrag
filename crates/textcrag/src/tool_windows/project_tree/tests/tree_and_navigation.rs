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
            vcs_statuses: &vcs,
            compact_dirs: true,
            single_click_open: false,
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
        vcs_statuses: &vcs,
        compact_dirs: true,
        single_click_open: false,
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

    // Ctrl+click same directory must NOT duplicate it in `selected`
    let ctrl_dir = raw_with(click_at(
        dir_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::CTRL,
    ));
    let _ = run_tree_frame(&ctx, ctrl_dir, &mut st, &compact_ctx);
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

    // Single-click open & double-click open + Ctrl+click multi-selection & Ctrl+D Compare
    let (out_files, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &compact_ctx);
    let f2_pos = find_text_pos(&out_files, "README.md").expect("README.md");
    let f3_pos = find_text_pos(&out_files, "Cargo.toml").expect("Cargo.toml");

    // Single click with single_click_open=true opens file
    let (_, act) = run_tree_frame(
        &ctx,
        raw_with(click_at(
            f2_pos,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &ProjectTreeContext {
            single_click_open: true,
            ..compact_ctx
        },
    );
    assert_eq!(act.open_file, Some(crag_core::canonicalize_loose(&f2)));

    // Hover over Cargo.toml, then normal click README, Ctrl+click Cargo.toml -> 2 selected
    let _ = run_tree_frame(
        &ctx,
        raw_with(vec![egui::Event::PointerMoved(f3_pos)]),
        &mut st,
        &compact_ctx,
    );
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            f2_pos,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &compact_ctx,
    );
    let ctrl_f3 = raw_with(click_at(
        f3_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::CTRL,
    ));
    let _ = run_tree_frame(&ctx, ctrl_f3, &mut st, &compact_ctx);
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
        vcs_statuses: &vcs,
        compact_dirs: true,
        single_click_open: false,
        pal: &pal,
    };

    // Render toolbar with 2 selected files so all 3 right-aligned icon buttons appear:
    // right-to-left order: New Directory (rightmost), New File, Compare Selected Files
    let (out, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let combo_p = find_text_pos(&out, "Project").expect("Project combo");
    let bar_y = combo_p.y;
    // CentralPanel width is 500, frame margin 10 -> right edge ~482; buttons ~24px wide + 4px spacing
    let btn_new_dir = Pos2::new(470.0, bar_y);
    let btn_new_file = Pos2::new(442.0, bar_y);
    let btn_compare = Pos2::new(414.0, bar_y);

    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            btn_new_dir,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    assert!(matches!(st.file_op_modal, Some(FileOpModal::NewDir { .. })));
    st.file_op_modal = None;

    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            btn_new_file,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    assert!(matches!(
        st.file_op_modal,
        Some(FileOpModal::NewFile { .. })
    ));
    st.file_op_modal = None;

    let (_, act) = run_tree_frame(
        &ctx,
        raw_with(click_at(
            btn_compare,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    assert_eq!(act.compare_files, Some((f1, f2)));
}

#[test]
fn project_tree_keyboard_navigation_arrows_enter_and_empty_selection_guards() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let vcs = HashMap::new();
    let mut st = ProjectTreeState::default();

    // 1. With no project_root and no selection: toolbar buttons and keyboard shortcuts are safe no-ops
    let no_root_ctx = ProjectTreeContext {
        focused: true,
        project_root: None,
        vcs_statuses: &vcs,
        compact_dirs: false,
        single_click_open: false,
        pal: &pal,
    };
    let (out_empty, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &no_root_ctx);
    let bar_y = find_text_pos(&out_empty, "Project")
        .expect("Project header")
        .y;
    for btn_x in [470.0_f32, 442.0_f32] {
        let _ = run_tree_frame(
            &ctx,
            raw_with(click_at(
                Pos2::new(btn_x, bar_y),
                egui::PointerButton::Primary,
                egui::Modifiers::NONE,
            )),
            &mut st,
            &no_root_ctx,
        );
        assert!(st.file_op_modal.is_none());
    }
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
        vcs_statuses: &vcs,
        compact_dirs: false,
        single_click_open: false,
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
