use super::*;
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};

#[test]
fn diff_opens_as_document_tab_and_supports_switching_splitting_and_closing() {
    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut app = TextCragApp::new(None, None, None, true);
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 760.0),
        )),
        focused: true,
        ..Default::default()
    };

    let doc_bid = app.workspace.vfs.new_untitled("main.rs", "fn main() {}\n");
    app.open_buffer_in_active_group(doc_bid);
    let tabs_before_diff = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .map_or(0, |g| g.tabs.len());
    assert_eq!(app.active_buffer_id(), Some(doc_bid));
    assert_eq!(app.active_diff_tab_id(), None);

    // Open a Diff tab: becomes active tab in active group without opening any modal
    let d1 = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("test:main.rs".into()),
        tab_title: "Diff: main.rs".into(),
        tooltip: "Git Diff — main.rs".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "fn main() {\n    println!(\"old\");\n}\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "main.rs".into(),
            text: "fn main() {\n    println!(\"new\");\n}\n",
            editable: true,
        },
        target_right_path: None,
    });
    assert_eq!(app.active_diff_tab_id(), Some(d1));
    assert_eq!(app.active_buffer_id(), None);
    assert_eq!(app.diff_merge.diff_tabs.len(), 1);
    assert_eq!(
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .map(|g| g.tabs.len()),
        Some(tabs_before_diff + 1)
    );

    // Re-opening same dedup_key focuses existing tab rather than creating a duplicate
    let d1_again = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("test:main.rs".into()),
        tab_title: "Diff: main.rs".into(),
        tooltip: "Git Diff — main.rs".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "fn main() {\n    println!(\"old\");\n}\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "main.rs".into(),
            text: "fn main() {\n    println!(\"new2\");\n}\n",
            editable: true,
        },
        target_right_path: None,
    });
    assert_eq!(d1_again, d1);
    assert_eq!(app.diff_merge.diff_tabs.len(), 1);
    assert_eq!(
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .map(|g| g.tabs.len()),
        Some(tabs_before_diff + 1)
    );

    // Open a second distinct diff tab without a dedup key
    let d2 = app.open_diff_tab(DiffTabSpec {
        dedup_key: None,
        tab_title: "Diff: other.rs".into(),
        tooltip: "Custom Diff".into(),
        left: DiffPaneSpec {
            label: "Left".into(),
            text: "a\n",
            editable: true,
        },
        right: DiffPaneSpec {
            label: "Right".into(),
            text: "b\n",
            editable: true,
        },
        target_right_path: None,
    });
    assert_eq!(app.active_diff_tab_id(), Some(d2));
    assert_ne!(d2, d1);
    assert_eq!(app.diff_merge.diff_tabs.len(), 2);

    // Render both side-by-side and unified modes cleanly inside the tab strip
    let out_sbs =
        test_support::discard_textures(ctx.run_ui(raw_input.clone(), |ui| app.render_frame(ui)));
    assert!(out_sbs.shapes.len() > 50);
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&d2) {
        d.unified_mode = true;
    }
    let out_uni =
        test_support::discard_textures(ctx.run_ui(raw_input.clone(), |ui| app.render_frame(ui)));
    assert!(out_uni.shapes.len() > 50);

    // Switching tabs (PrevTab -> d1) works seamlessly
    app.execute_action(&ctx, crag_core::ActionId::PrevTab);
    assert_eq!(app.active_diff_tab_id(), Some(d1));

    // Splitting right keeps the diff tab alive when closed in one split until closed in both
    app.execute_action(&ctx, crag_core::ActionId::SplitRight);
    assert_eq!(app.active_diff_tab_id(), Some(d1));
    app.execute_action(&ctx, crag_core::ActionId::CloseTab);
    assert!(
        app.diff_merge.diff_tabs.contains_key(&d1),
        "Diff tab still open in left split should not be evicted"
    );
    app.execute_action(&ctx, crag_core::ActionId::Unsplit);
    assert_eq!(app.active_diff_tab_id(), Some(d1));
    app.execute_action(&ctx, crag_core::ActionId::CloseTab);
    assert!(
        !app.diff_merge.diff_tabs.contains_key(&d1),
        "Closed diff tab should be garbage-collected from diff_tabs"
    );
}

#[test]
fn commit_pane_select_all_tri_state_and_amend_autofill() {
    use crate::tool_windows::commit_pane::{CommitPaneState, TriState};

    let mut pane = CommitPaneState::default();
    let tracked = crag_vcs::ChangedFileEntry {
        rel_path: "src/lib.rs".into(),
        abs_path: PathBuf::from("src/lib.rs"),
        status: crag_vcs::FileVcsStatus::Modified,
        is_staged: false,
        has_unstaged: true,
        head_text: "a\nb\nc\nd\ne\n".into(),
        working_text: "A\nb\nc\nd\nE\n".into(),
        hunks: crag_vcs::compute_diff("a\nb\nc\nd\ne\n", "A\nb\nc\nd\nE\n")
            .hunks
            .into_iter()
            .filter(|h| h.kind != crag_vcs::HunkKind::Unchanged)
            .collect(),
    };
    let untracked = crag_vcs::ChangedFileEntry {
        rel_path: "notes.txt".into(),
        abs_path: PathBuf::from("notes.txt"),
        status: crag_vcs::FileVcsStatus::Untracked,
        is_staged: false,
        has_unstaged: true,
        head_text: String::new(),
        working_text: "hello\n".into(),
        hunks: Vec::new(),
    };
    assert_eq!(tracked.hunks.len(), 2);

    pane.sync_files(vec![tracked.clone(), untracked.clone()]);
    // Initial: tracked is checked, untracked is unchecked -> Indeterminate
    assert_eq!(pane.all_tri_state(), TriState::Indeterminate);

    // Select All -> Checked (both files and all hunks)
    pane.set_all_checked(true);
    assert_eq!(pane.all_tri_state(), TriState::Checked);
    assert_eq!(pane.build_commit_selections().len(), 2);

    // Uncheck All -> Unchecked, AND stays Unchecked after a refresh (`sync_files`)
    pane.set_all_checked(false);
    assert_eq!(pane.all_tri_state(), TriState::Unchecked);
    assert!(pane.build_commit_selections().is_empty());
    pane.sync_files(vec![tracked.clone(), untracked.clone()]);
    assert_eq!(
        pane.all_tri_state(),
        TriState::Unchecked,
        "sync_files must not re-check intentionally unchecked files"
    );

    // Single file checked -> Indeterminate Select All
    pane.checked_files.insert(tracked.rel_path.clone());
    assert_eq!(pane.all_tri_state(), TriState::Indeterminate);

    // Amend auto-fill & can_commit even with 0 selected files
    pane.set_all_checked(false);
    pane.head_commit = Some(("abc1234".into(), "Previous commit message".into()));
    assert!(!pane.can_commit());
    pane.set_amend(true);
    assert!(pane.amend);
    assert_eq!(pane.message, "Previous commit message");
    assert!(
        pane.can_commit(),
        "Amend with auto-filled HEAD message must immediately enable commit even with 0 files checked"
    );

    // Unchecking Amend without editing restores empty draft
    pane.set_amend(false);
    assert!(!pane.amend);
    assert!(pane.message.is_empty());

    // Checking Amend, editing the message, then unchecking preserves the user's edits
    pane.set_amend(true);
    pane.message = "Custom edited message".into();
    pane.set_amend(false);
    assert_eq!(pane.message, "Custom edited message");
}

#[test]
fn diff_viewer_core_features_work_end_to_end() {
    // 1. CLI diff & utility flag parsing
    assert_eq!(
        parse_cli_invocation(&["diff".into(), "a.rs".into(), "b.rs".into()]),
        CliInvocation::DiffFiles(PathBuf::from("a.rs"), PathBuf::from("b.rs"))
    );
    assert_eq!(
        parse_cli_invocation(&["--diff".into(), "a.rs".into(), "b.rs".into()]),
        CliInvocation::DiffFiles(PathBuf::from("a.rs"), PathBuf::from("b.rs"))
    );
    assert_eq!(
        parse_cli_invocation(&["-d".into(), "a.rs".into(), "b.rs".into()]),
        CliInvocation::DiffFiles(PathBuf::from("a.rs"), PathBuf::from("b.rs"))
    );
    assert_eq!(
        parse_cli_invocation(&["--self-test".into()]),
        CliInvocation::SelfTest
    );
    assert_eq!(
        parse_cli_invocation(&["--version".into()]),
        CliInvocation::PrintVersion
    );
    assert_eq!(
        parse_cli_invocation(&["-V".into()]),
        CliInvocation::PrintVersion
    );
    assert_eq!(
        parse_cli_invocation(&["src/main.rs:12:4".into()]),
        CliInvocation::OpenTargets(vec![CliTarget {
            path: PathBuf::from("src/main.rs"),
            line: Some(11),
            col: Some(3),
        }])
    );

    // 2. End-to-end DiffTabState features
    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let dir = std::env::temp_dir().join(format!("textcrag_diff_e2e_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let p1 = dir.join("left.rs");
    let p2 = dir.join("right.rs");
    let mut left_src = String::from("fn alpha() { let x = 1; }\n");
    let mut right_src = String::from("fn alpha() {   let x = 1;   }\n");
    use std::fmt::Write as _;
    for i in 1..=14 {
        let _ = writeln!(left_src, "// same line {i:02}");
        let _ = writeln!(right_src, "// same line {i:02}");
    }
    left_src.push_str("fn beta() { return 10; }\n");
    right_src.push_str("fn beta() { return 20; }\n");
    std::fs::write(&p1, &left_src).unwrap();
    std::fs::write(&p2, &right_src).unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    let did = app.open_compare_files(&p1, &p2);

    {
        let diff = app
            .diff_merge
            .diff_tabs
            .get_mut(&did)
            .expect("diff tab exists");
        assert_eq!(diff.target_left_path.as_deref(), Some(p1.as_path()));
        assert_eq!(diff.target_right_path.as_deref(), Some(p2.as_path()));
        // Default DoNotIgnore sees 2 changed hunks (whitespace line + beta line)
        assert_eq!(diff.cached_diff.changed_indices.len(), 2);

        // Ignore whitespaces collapses the whitespace-only first line diff down to 1 change
        diff.diff_opts.ignore = crag_vcs::DiffIgnoreMode::IgnoreWhitespaces;
        diff.diff_opts.highlight = crag_vcs::DiffHighlightMode::HighlightCharacters;
        diff.recompute_diff_and_folds();
        assert_eq!(diff.cached_diff.changed_indices.len(), 1);

        // Collapse unchanged fragments creates paired folds on both panes
        diff.collapse_unchanged = true;
        diff.recompute_diff_and_folds();
        assert!(
            !diff.left_view.custom_folds.is_empty() && !diff.right_view.custom_folds.is_empty(),
            "Collapse unchanged should populate paired custom folds"
        );
        assert_eq!(
            diff.left_view.collapsed_folds.len(),
            diff.right_view.collapsed_folds.len()
        );
        assert!(!diff.unchanged_fold_pairs.is_empty());

        // Swap sides swaps labels, paths, and buffers
        diff.swap_sides();
        assert_eq!(diff.left_label, "right.rs");
        assert_eq!(diff.right_label, "left.rs");
        assert_eq!(diff.target_left_path.as_deref(), Some(p2.as_path()));
        assert_eq!(diff.target_right_path.as_deref(), Some(p1.as_path()));

        // Jump to source target uses active pane path + caret line/col
        diff.active_pane_right = true;
        let caret_ch = diff.right_buf.line_col_to_char(3, 4);
        diff.right_view.carets = crag_core::CaretSet::single(caret_ch);
        let jump = diff.source_jump_target();
        assert_eq!(jump, Some((p1.clone(), 3, 4)));
    }

    // Open jump target in main editor
    app.open_file_at(&p1, Some(3), Some(4));
    assert!(app.workspace.vfs.id_for_path(&p1).is_some());

    // Step DiffFileSeries forward and backward
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.nav_series = Some(popups::diff_and_merge::DiffFileSeries::WorkingTree {
            paths: vec![p1.clone(), p2.clone()],
            index: 0,
        });
    }
    app.step_diff_series(did, 1);
    assert_eq!(
        app.diff_merge.diff_tabs.get(&did).and_then(|d| d
            .nav_series
            .as_ref()
            .map(popups::diff_and_merge::DiffFileSeries::index)),
        Some(1)
    );
    assert_eq!(
        app.diff_merge
            .diff_tabs
            .get(&did)
            .and_then(|d| d.target_right_path.as_deref()),
        Some(p2.as_path())
    );
    app.step_diff_series(did, -1);
    assert_eq!(
        app.diff_merge.diff_tabs.get(&did).and_then(|d| d
            .nav_series
            .as_ref()
            .map(popups::diff_and_merge::DiffFileSeries::index)),
        Some(0)
    );

    // Render both Side-by-Side and Unified frames cleanly without panicking
    let raw_inp = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 760.0),
        )),
        focused: true,
        ..Default::default()
    };
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        if let Some(idx) = g
            .tabs
            .iter()
            .position(|t| t.kind == widgets::tabs_and_splits::TabKind::Diff(did))
        {
            g.active_index = idx;
        }
    }
    let _ = test_support::discard_textures(ctx.run_ui(raw_inp.clone(), |ui| app.render_frame(ui)));
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.unified_mode = true;
    }
    let _ = test_support::discard_textures(ctx.run_ui(raw_inp, |ui| app.render_frame(ui)));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn menu_submenus_open_to_the_right_on_hover() {
    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut app = TextCragApp::new(None, None, None, true);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 760.0));
    let base_inp = egui::RawInput {
        screen_rect: Some(screen),
        focused: true,
        ..Default::default()
    };

    // 1. Warm up layout, then click `File` top-level menu button and hover the `New` submenu row
    let file_pos = egui::pos2(26.0, 16.0);
    let new_row_pos = egui::pos2(90.0, 48.0);
    let steps = [
        vec![],
        vec![],
        vec![
            egui::Event::PointerMoved(file_pos),
            egui::Event::PointerButton {
                pos: file_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        vec![
            egui::Event::PointerMoved(file_pos),
            egui::Event::PointerButton {
                pos: file_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        vec![egui::Event::PointerMoved(new_row_pos)],
        vec![egui::Event::PointerMoved(new_row_pos)],
        vec![egui::Event::PointerMoved(new_row_pos)],
    ];
    let mut t = 0.0_f64;
    for evs in steps {
        t += 0.1;
        let mut inp = base_inp.clone();
        inp.time = Some(t);
        inp.events = evs;
        let _ = test_support::discard_textures(ctx.run_ui(inp, |ui| app.render_frame(ui)));
    }

    // Collect all visible foreground menu popup rects (parent `File` menu + child `New` submenu)
    let mut menu_rects: Vec<egui::Rect> = ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|lid| lid.order == egui::Order::Foreground)
            .filter_map(|lid| m.area_rect(lid.id))
            .filter(|r| r.width() > 100.0 && r.height() > 20.0)
            .collect()
    });
    menu_rects.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    assert!(
        menu_rects.len() >= 2,
        "Expected parent File menu and child New submenu to both be visible, got {menu_rects:?}"
    );
    let parent_rect = menu_rects[0];
    let child_rect = menu_rects[1];
    assert!(
        child_rect.min.x >= parent_rect.max.x - 2.0,
        "Submenu should open to the right of parent menu (parent={parent_rect:?}, child={child_rect:?})"
    );
    assert!(
        (child_rect.min.y - parent_rect.min.y).abs() < 40.0,
        "Submenu should align beside its parent row rather than below it (parent={parent_rect:?}, child={child_rect:?})"
    );
}

#[test]
fn project_tree_single_click_opens_file_in_main_pane_and_focuses_editor() {
    let dir = tempfile::tempdir().expect("tempdir");
    let first = dir.path().join("alpha.rs");
    let second = dir.path().join("beta.rs");
    std::fs::write(&first, "fn alpha() {}\n").unwrap();
    std::fs::write(&second, "fn beta() {}\n").unwrap();

    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = Some(widgets::stripe::ToolWindowId::Project);
    app.panels.focus = app::FocusTarget::ToolWindow(widgets::stripe::ToolWindowId::Project);

    let out = test_support::discard_textures(
        ctx.run_ui(test_support::raw_input(vec![]), |ui| app.render_frame(ui)),
    );
    let alpha_pos = test_support::find_text_pos(&out, "alpha.rs").expect("alpha.rs row");
    let beta_pos = test_support::find_text_pos(&out, "beta.rs").expect("beta.rs row");

    let click_at = |pos: egui::Pos2, modifiers: egui::Modifiers| -> egui::RawInput {
        test_support::raw_input(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            },
        ])
    };

    // Plain single-click opens alpha.rs in the main pane and focuses the editor immediately
    let _ = test_support::discard_textures(ctx.run_ui(
        click_at(alpha_pos, egui::Modifiers::NONE),
        |ui| {
            app.render_frame(ui);
        },
    ));
    let active_path = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .and_then(|b| b.path.as_ref())
        .map(|p| crag_core::canonicalize_loose(p));
    assert_eq!(active_path, Some(crag_core::canonicalize_loose(&first)));
    assert_eq!(app.panels.focus, app::FocusTarget::Editor);

    // Modifier+click multi-selects beta.rs without switching the active editor tab
    let _ = test_support::discard_textures(ctx.run_ui(
        click_at(beta_pos, egui::Modifiers::CTRL),
        |ui| {
            app.render_frame(ui);
        },
    ));
    let still_active = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .and_then(|b| b.path.as_ref())
        .map(|p| crag_core::canonicalize_loose(p));
    assert_eq!(still_active, Some(crag_core::canonicalize_loose(&first)));
    assert_eq!(app.panels.project_tree.selected.len(), 2);

    // Plain single-click on beta.rs opens beta.rs as a normal tab in the main pane
    let _ = test_support::discard_textures(ctx.run_ui(
        click_at(beta_pos, egui::Modifiers::NONE),
        |ui| {
            app.render_frame(ui);
        },
    ));
    let switched_path = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .and_then(|b| b.path.as_ref())
        .map(|p| crag_core::canonicalize_loose(p));
    assert_eq!(switched_path, Some(crag_core::canonicalize_loose(&second)));
    assert_eq!(app.panels.focus, app::FocusTarget::Editor);
}

#[test]
fn project_tree_click_a_modifier_click_b_then_compare_shortcut_opens_diff() {
    let dir = tempfile::tempdir().expect("tempdir");
    let first = dir.path().join("alpha.rs");
    let second = dir.path().join("beta.rs");
    std::fs::write(&first, "fn alpha() { let v = 1; }\n").unwrap();
    std::fs::write(&second, "fn alpha() { let v = 2; }\n").unwrap();

    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = Some(widgets::stripe::ToolWindowId::Project);
    app.panels.focus = app::FocusTarget::ToolWindow(widgets::stripe::ToolWindowId::Project);

    let out = test_support::discard_textures(
        ctx.run_ui(test_support::raw_input(vec![]), |ui| app.render_frame(ui)),
    );
    let alpha_pos = test_support::find_text_pos(&out, "alpha.rs").expect("alpha.rs row");
    let beta_pos = test_support::find_text_pos(&out, "beta.rs").expect("beta.rs row");

    let primary_mod = if cfg!(target_os = "macos") {
        egui::Modifiers::MAC_CMD
    } else {
        egui::Modifiers::CTRL
    };
    let click_at = |pos: egui::Pos2, modifiers: egui::Modifiers| -> egui::RawInput {
        test_support::raw_input(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            },
        ])
    };

    // 1. Plain single-click A opens A and focuses Editor
    let _ = test_support::discard_textures(ctx.run_ui(
        click_at(alpha_pos, egui::Modifiers::NONE),
        |ui| {
            app.render_frame(ui);
        },
    ));
    assert_eq!(app.panels.focus, app::FocusTarget::Editor);
    assert_eq!(app.panels.project_tree.selected.len(), 1);

    // 2. Cmd/Ctrl+Click B adds B to selection, keeps A open in editor, AND focuses Project tree
    let _ = test_support::discard_textures(ctx.run_ui(click_at(beta_pos, primary_mod), |ui| {
        app.render_frame(ui);
    }));
    assert_eq!(app.panels.project_tree.selected.len(), 2);
    assert_eq!(
        app.panels.focus,
        app::FocusTarget::ToolWindow(widgets::stripe::ToolWindowId::Project),
        "modifier+click in Project tree must focus the Project tree so Cmd/Ctrl+D compares selected files"
    );
    assert!(app.active_diff_tab_id().is_none());

    // 3. Press Cmd/Ctrl+D (CompareFiles) -> opens 2-way Diff tab comparing alpha.rs and beta.rs!
    let compare_raw = test_support::raw_input(vec![egui::Event::Key {
        key: egui::Key::D,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: primary_mod,
    }]);
    let _ = test_support::discard_textures(ctx.run_ui(compare_raw, |ui| app.render_frame(ui)));

    let did = app
        .active_diff_tab_id()
        .expect("Cmd/Ctrl+D with 2 selected files in focused Project tree must open a Diff tab");
    let diff = app
        .diff_merge
        .diff_tabs
        .get(&did)
        .expect("diff tab state exists");
    assert_eq!(diff.left_label, "alpha.rs");
    assert_eq!(diff.right_label, "beta.rs");
}

#[test]
fn project_tree_modifier_click_toggles_selection_without_opening_and_right_click_focuses() {
    let dir = tempfile::tempdir().expect("tempdir");
    let first = dir.path().join("alpha.rs");
    let second = dir.path().join("beta.rs");
    let sub = dir.path().join("subdir");
    std::fs::write(&first, "fn alpha() {}\n").unwrap();
    std::fs::write(&second, "fn beta() {}\n").unwrap();
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("nested.rs"), "fn nested() {}\n").unwrap();

    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = Some(widgets::stripe::ToolWindowId::Project);
    app.panels.focus = app::FocusTarget::Editor;

    let out = test_support::discard_textures(
        ctx.run_ui(test_support::raw_input(vec![]), |ui| app.render_frame(ui)),
    );
    let alpha_pos = test_support::find_text_pos(&out, "alpha.rs").expect("alpha.rs row");
    let beta_pos = test_support::find_text_pos(&out, "beta.rs").expect("beta.rs row");
    let sub_pos = test_support::find_text_pos(&out, "subdir").expect("subdir row");

    let primary_mod = if cfg!(target_os = "macos") {
        egui::Modifiers::MAC_CMD
    } else {
        egui::Modifiers::CTRL
    };
    let click_btn = |pos: egui::Pos2, button: egui::PointerButton, modifiers: egui::Modifiers| {
        test_support::raw_input(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button,
                pressed: true,
                modifiers,
            },
            egui::Event::PointerButton {
                pos,
                button,
                pressed: false,
                modifiers,
            },
        ])
    };

    // Click A -> opens A, selected=[A]
    let _ = test_support::discard_textures(ctx.run_ui(
        click_btn(
            alpha_pos,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        ),
        |ui| app.render_frame(ui),
    ));
    assert_eq!(app.panels.project_tree.selected.len(), 1);
    assert_eq!(app.panels.focus, app::FocusTarget::Editor);

    // Cmd/Ctrl+Click B -> selected=[A, B], focus=Project
    let _ = test_support::discard_textures(ctx.run_ui(
        click_btn(beta_pos, egui::PointerButton::Primary, primary_mod),
        |ui| app.render_frame(ui),
    ));
    assert_eq!(app.panels.project_tree.selected.len(), 2);
    assert_eq!(
        app.panels.focus,
        app::FocusTarget::ToolWindow(widgets::stripe::ToolWindowId::Project)
    );

    // Cmd/Ctrl+Click B again -> toggles B OFF -> selected=[A]
    let _ = test_support::discard_textures(ctx.run_ui(
        click_btn(beta_pos, egui::PointerButton::Primary, primary_mod),
        |ui| app.render_frame(ui),
    ));
    assert_eq!(
        app.panels.project_tree.selected,
        vec![crag_core::canonicalize_loose(&first)]
    );

    // Cmd/Ctrl+Click A -> toggles A OFF -> selected=[]
    let _ = test_support::discard_textures(ctx.run_ui(
        click_btn(alpha_pos, egui::PointerButton::Primary, primary_mod),
        |ui| app.render_frame(ui),
    ));
    assert!(app.panels.project_tree.selected.is_empty());

    // Cmd/Ctrl+Click B -> selects B alone WITHOUT opening B (active tab remains alpha.rs)
    let _ = test_support::discard_textures(ctx.run_ui(
        click_btn(beta_pos, egui::PointerButton::Primary, primary_mod),
        |ui| app.render_frame(ui),
    ));
    assert_eq!(
        app.panels.project_tree.selected,
        vec![crag_core::canonicalize_loose(&second)]
    );
    let active_path = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .and_then(|b| b.path.as_ref())
        .map(|p| crag_core::canonicalize_loose(p));
    assert_eq!(active_path, Some(crag_core::canonicalize_loose(&first)));

    // Cmd/Ctrl+Click subdir -> adds subdir to selection WITHOUT expanding it
    let canon_sub = crag_core::canonicalize_loose(&sub);
    assert!(!app.panels.project_tree.expanded.contains(&canon_sub));
    let _ = test_support::discard_textures(ctx.run_ui(
        click_btn(sub_pos, egui::PointerButton::Primary, primary_mod),
        |ui| app.render_frame(ui),
    ));
    assert!(!app.panels.project_tree.expanded.contains(&canon_sub));
    assert!(app.panels.project_tree.selected.contains(&canon_sub));

    // Right-click alpha.rs while focus is Editor -> selects alpha.rs and focuses Project tree
    app.panels.focus = app::FocusTarget::Editor;
    let _ = test_support::discard_textures(ctx.run_ui(
        click_btn(
            alpha_pos,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
        ),
        |ui| app.render_frame(ui),
    ));
    assert_eq!(
        app.panels.project_tree.selected,
        vec![crag_core::canonicalize_loose(&first)]
    );
    assert_eq!(
        app.panels.focus,
        app::FocusTarget::ToolWindow(widgets::stripe::ToolWindowId::Project)
    );
}
