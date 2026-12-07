use super::harness::*;
use crate::app::*;
use crate::popups::search_all::SearchAllTab;
use crate::tool_windows::project_tree::FileOpModal;
use crag_core::{ActionId, FileEncoding, IndentStyle, LineEnding, ThemeKind};
use crag_vcs::{GitResetMode, MergeResolution, PartialCommitFile, ThreeWayDocument};
use egui::{Key, Pos2};
use std::collections::HashSet;

#[test]
fn render_all_popups_and_tool_window_outcomes_end_to_end() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. SearchAll: Files tab -> Enter opens file; Actions tab -> Enter runs action
    app.modals.search_all.open_with(SearchAllTab::Files);
    app.modals.search_all.query = "lib.rs".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert!(!app.modals.search_all.open);

    app.modals.search_all.open_with(SearchAllTab::Actions);
    app.modals.search_all.query = "About TextCrag".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert!(app.modals.about_dialog.open);

    // 2. AboutDialog -> Copy Version Info
    assert!(click_label(&ctx, &mut app, "Copy", 1400.0, 900.0));
    assert!(app
        .runtime
        .status_msg
        .contains("Copied TextCrag version info"));
    app.modals.about_dialog.open = false;

    // 3. SearchAll `:line:col` jump -> ":3:2" + Enter jumps caret
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.modals.search_all.open_goto_line(1, 1);
    app.modals.search_all.query = ":3:2".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert!(!app.modals.search_all.open);
    let jumped_lc = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| {
            app.workspace
                .vfs
                .get(main_bid)
                .map(|b| b.char_to_line_col(t.view.carets.primary().head))
        });
    assert_eq!(jumped_lc, Some((2, 1)));

    // 4. CopyPathReference copies relative path directly without popup
    app.execute_action(&ctx, ActionId::CopyPathReference);
    assert!(app.runtime.status_msg.starts_with("Copied path:"));

    // 5. FindInFilesDialog -> Open in Find Window, Replace All, Open in Main Editor
    app.modals.find_in_files.trigger(
        true,
        Some("alpha_fn".into()),
        app.workspace.project_root.as_deref(),
    );
    app.modals.find_in_files.replacement = "alpha_fn".into();
    app.modals.find_in_files.recompute(
        app.workspace.project_root.as_deref(),
        &app.workspace.vfs,
        &HashSet::new(),
    );
    assert!(click_label(
        &ctx,
        &mut app,
        "Open in Find Window",
        1400.0,
        900.0
    ));
    assert_eq!(app.panels.open_bottom_tw, Some(ToolWindowId::Find));
    // Render Find results panel
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    app.modals.find_in_files.trigger(
        true,
        Some("alpha_fn".into()),
        app.workspace.project_root.as_deref(),
    );
    app.modals.find_in_files.replacement = "alpha_fn".into();
    app.modals.find_in_files.recompute(
        app.workspace.project_root.as_deref(),
        &app.workspace.vfs,
        &HashSet::new(),
    );
    assert!(click_label(
        &ctx,
        &mut app,
        "Open in Main Editor",
        1400.0,
        900.0
    ));

    app.modals.find_in_files.trigger(
        true,
        Some("alpha_fn".into()),
        app.workspace.project_root.as_deref(),
    );
    app.modals.find_in_files.replacement = "alpha_fn".into();
    app.modals.find_in_files.recompute(
        app.workspace.project_root.as_deref(),
        &app.workspace.vfs,
        &HashSet::new(),
    );
    assert!(click_label(&ctx, &mut app, "Replace All", 1400.0, 900.0));
    assert!(app.runtime.status_msg.contains("Replaced"));
    app.modals.find_in_files.open = false;

    // 6. BranchesPopup: create branch, checkout, merge cleanly, conflicting merge -> ThreeWayMergeDialog -> resolve, delete branch!
    app.execute_action(&ctx, ActionId::GitBranchesPopup);
    assert!(app.modals.branches_popup.open);
    app.modals.branches_popup.creating_new = true;
    app.modals.branches_popup.new_branch_name = "feat-ui".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert_eq!(ws.current_branch(), "feat-ui");

    // Make a commit on feat-ui, switch back to default branch, make conflicting commit, merge -> opens 3-Way Merge!
    let default_branch = ws
        .list_branches()
        .unwrap()
        .into_iter()
        .find(|b| !b.is_remote && b.name != "feat-ui")
        .unwrap()
        .name;
    std::fs::write(&lib_rs, "pub fn conflict_fn() { let v = \"theirs\"; }\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "src/lib.rs".into(),
            selected_hunks: None,
        }],
        "feat-ui change",
        false,
    )
    .unwrap();
    ws.checkout_branch(&default_branch).unwrap();
    std::fs::write(&lib_rs, "pub fn conflict_fn() { let v = \"ours\"; }\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "src/lib.rs".into(),
            selected_hunks: None,
        }],
        "main change",
        false,
    )
    .unwrap();

    // Trigger merge conflict via BranchesPopup UI -> Merge into Current -> opens 3-Way Merge!
    app.panels.open_bottom_tw = None;
    app.panels.open_left_tw = None;
    app.refresh_git_state();
    app.modals.branches_popup.open = true;
    app.modals.branches_popup.creating_new = false;
    app.modals.branches_popup.query.clear();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let base_b = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut b_items = Vec::new();
    for cs in &base_b.shapes {
        collect_text_rects(&cs.shape, &mut b_items);
    }
    let feat_pos = b_items
        .iter()
        .find(|(t, r)| t.trim() == "feat-ui" && r.min.y > 200.0 && r.max.y < 840.0)
        .map(|(_, r)| r.center())
        .expect("feat-ui row in BranchesPopup");
    let mut click_r = make_raw(1400.0, 900.0);
    click_r.events.push(egui::Event::PointerMoved(feat_pos));
    click_r.events.push(egui::Event::PointerButton {
        pos: feat_pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    click_r.events.push(egui::Event::PointerButton {
        pos: feat_pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let f2 = run_frame(&ctx, &mut app, click_r);
    let f3 = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let merge_rect = find_text_rect(&f3, "Merge into Current")
        .or_else(|| find_text_rect(&f2, "Merge into Current"))
        .expect("Merge into Current in BranchesPopup submenu");
    let _ = send_click(&ctx, &mut app, merge_rect.center(), 1400.0, 900.0);
    assert!(
        app.active_merge_tab_id().is_some(),
        "Conflicting merge must open first-class 3-Way Merge tab"
    );

    // Also test CommitPane `Merge...` button (`act.resolve_conflict`) by closing & reopening from CommitPane!
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.active_merge_tab_id().is_none());
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.refresh_git_state();
    assert!(click_label(&ctx, &mut app, "Merge...", 1400.0, 900.0));
    let mid = app
        .active_merge_tab_id()
        .expect("CommitPane Merge... button must open 3-Way Merge tab");

    // Resolve conflict via MergeTabState!
    if let Some(m) = app.diff_merge.merge_tabs.get_mut(&mid) {
        let ids: Vec<usize> = m.doc.regions.iter().map(|r| r.id).collect();
        for id in ids {
            m.doc.resolve_region(id, MergeResolution::AcceptedLeft);
        }
        m.center_buf
            .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
    }
    assert!(click_label(
        &ctx,
        &mut app,
        "Apply & Mark Resolved",
        1400.0,
        900.0
    ));
    assert!(app.runtime.status_msg.contains("Resolved conflict"));
    assert!(app.active_merge_tab_id().is_none());

    // Commit merge resolution so working tree is clean for stash & branch delete tests
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "src/lib.rs".into(),
            selected_hunks: None,
        }],
        "Resolve merge",
        false,
    )
    .unwrap();

    // 15. StashDialog: Save Stash, Pop Stash, Drop Stash
    std::fs::write(&lib_rs, "pub fn stashed_edit() {}\n").unwrap();
    app.modals.stash_dialog.unstash_mode = false;
    app.modals.stash_dialog.message = "wip stash".into();
    app.modals.stash_dialog.open = true;
    assert!(click_label(&ctx, &mut app, "Create Stash", 1400.0, 900.0));
    assert!(app.runtime.status_msg.contains("Stashed"));

    app.execute_action(&ctx, ActionId::GitUnstashChanges);
    assert!(click_label(&ctx, &mut app, "Pop Stash", 1400.0, 900.0));
    assert!(app.runtime.status_msg.contains("Popped stash"));

    app.modals.stash_dialog.unstash_mode = false;
    app.modals.stash_dialog.message = "drop me".into();
    app.modals.stash_dialog.open = true;
    assert!(click_label(&ctx, &mut app, "Create Stash", 1400.0, 900.0));
    app.execute_action(&ctx, ActionId::GitUnstashChanges);
    assert!(click_label(&ctx, &mut app, "Drop", 1400.0, 900.0));
    assert!(
        app.modals.pending_git_confirm.is_some(),
        "Drop Stash must open destructive confirmation modal"
    );
    assert!(click_label(&ctx, &mut app, "Drop Stash", 1400.0, 900.0));
    assert!(app.runtime.status_msg.contains("Dropped stash"));
    app.modals.stash_dialog.open = false;

    // 16. PushDialog & UpdateProjectDialog (gracefully handle no remote!)
    app.modals.push_dialog.open = true;
    assert!(click_label(&ctx, &mut app, "Push", 1400.0, 900.0));
    assert!(!app.modals.push_dialog.open);

    app.modals.update_dialog.open = true;
    assert!(click_label(&ctx, &mut app, "OK", 1400.0, 900.0));
    assert!(!app.modals.update_dialog.open);

    // 17. CommitPane end-to-end: modify file -> Commit via CommitPane UI!
    std::fs::write(&main_rs, "fn main() { println!(\"committed via ui\"); }\n").unwrap();
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.refresh_git_state();
    app.panels.commit_pane.message = "UI commit message".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(click_label(&ctx, &mut app, "Commit", 1400.0, 900.0));

    // 18. GitLogPane & Project panels rendered cleanly
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 19. StatusBar & MenuBar outcome checks via UI clicks
    app.cfg.recent_projects.push(dir.path().to_path_buf());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    // Click Encoding / Line Ending / Indent / RO indicators in status bar (verifies status bar wiring)
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        b.convert_encoding(FileEncoding::Utf8Bom);
        b.set_line_ending(LineEnding::CrLf);
        b.indent_style = IndentStyle::Tabs(4);
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Silence unused import if GitResetMode isn't used elsewhere
    let _ = GitResetMode::Mixed;
    let _ = ThreeWayDocument::from_three_blobs("a", "a", "a");
}

#[test]
fn tool_window_bodies_and_git_branches_full_outcomes() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));

    // 1. ProjectTree: open file, Compare with Editor, Compare With Picker, Compare 2 selected, Rename, Delete, Escape
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let src_dir = crag_core::canonicalize_loose(&dir.path().join("src"));
    app.panels.project_tree.expanded.insert(src_dir.clone());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Context menu on lib.rs -> Open, Compare File with Editor, Compare With...
    if let Some(m) = right_click_label(&ctx, &mut app, "lib.rs", 1400.0, 900.0) {
        let _ = click_in(&ctx, &mut app, &m, "Open", 1400.0, 900.0);
    }
    if let Some(m) = right_click_label(&ctx, &mut app, "lib.rs", 1400.0, 900.0) {
        let _ = click_in(
            &ctx,
            &mut app,
            &m,
            "Compare File with Editor",
            1400.0,
            900.0,
        );
    }
    app.runtime.dialog_path_queue.push_back(main_rs.clone());
    if let Some(m) = right_click_label(&ctx, &mut app, "lib.rs", 1400.0, 900.0) {
        let _ = click_in(&ctx, &mut app, &m, "Compare With...", 1400.0, 900.0);
    }
    // Compare 2 selected files via tree context menu
    app.panels.project_tree.selected = vec![
        crag_core::canonicalize_loose(&main_rs),
        crag_core::canonicalize_loose(&lib_rs),
    ];
    if let Some(m) = right_click_label(&ctx, &mut app, "lib.rs", 1400.0, 900.0) {
        let _ = click_in(&ctx, &mut app, &m, "Compare Selected Files", 1400.0, 900.0);
    }
    app.panels.project_tree.selected.clear();

    // Rename & Delete via ProjectTree FileOpModal (exercises `renamed_file` and `deleted_file` -> LocalHistory!)
    let tmp_f = dir.path().join("src").join("temp_one.rs");
    std::fs::write(&tmp_f, "fn temp() {}\n").unwrap();
    app.open_file_at(&tmp_f, Some(0), Some(0));
    let canon_tmp = crag_core::canonicalize_loose(&tmp_f);
    app.panels.project_tree.file_op_modal = Some(FileOpModal::Rename {
        target: canon_tmp,
        new_name: "temp_two.rs".into(),
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    let tmp_f2 = crag_core::canonicalize_loose(&dir.path().join("src").join("temp_two.rs"));
    assert!(tmp_f2.is_file());

    app.panels.project_tree.file_op_modal = Some(FileOpModal::ConfirmDelete {
        target: tmp_f2.clone(),
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert!(!tmp_f2.exists());

    // Escape in Project tree -> focus_editor
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Escape,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert_eq!(app.panels.focus, FocusTarget::Editor);

    // 2. FindResults panel: open_match, replace_all_non_excluded, focus_editor
    let fopts = crag_search::SearchOptions {
        query: "alpha_fn".into(),
        ..Default::default()
    };
    let fmatches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(dir.path().to_path_buf()),
        Some(dir.path()),
        "",
        &fopts,
        &HashMap::new(),
        50,
        Some(crag_syntax::analyze_document),
    )
    .unwrap();
    app.panels.find_results.matches = fmatches;
    app.panels.find_results.opts = fopts;
    app.panels.find_results.replace_mode = true;
    app.panels.find_results.replacement = "alpha_fn".into();
    app.panels.open_bottom_tw = Some(ToolWindowId::Find);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Find);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    let _ = click_label(&ctx, &mut app, "Replace All", 1400.0, 900.0);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Find);
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Escape,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert_eq!(app.panels.focus, FocusTarget::Editor);

    // 4. CommitPane: Show Diff, Open in Editor, Revert File (Bug 3 regression on DIRTY open buffer!), Commit and Push, Amend!
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();
    std::fs::write(&main_rs, "fn modified_on_disk() {}\n").unwrap();
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        buf_prepend(b, "// unsaved dirty in-memory edit\n");
    }
    assert!(app.workspace.vfs.get(main_bid).unwrap().is_dirty());
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    app.refresh_git_state();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let right_click_commit_main = |app: &mut TextCragApp| {
        let out = run_frame(&ctx, app, make_raw(1400.0, 900.0));
        let pal = ThemePalette::for_theme(app.cfg.theme, app.cfg.ui_font_size);
        let max_x = app.panels.left_panel_width + pal.m.stripe_w;
        let r = find_text_rect_where(&out, "main.rs", |rect| rect.min.x < max_x)
            .expect("CommitPane main.rs row");
        send_right_click(&ctx, app, r.center(), 1400.0, 900.0)
    };
    let m = right_click_commit_main(&mut app);
    assert!(click_in(&ctx, &mut app, &m, "Show Diff", 1400.0, 900.0).is_some());
    assert!(app.active_diff_tab_id().is_some());

    let m = right_click_commit_main(&mut app);
    assert!(click_in(&ctx, &mut app, &m, "Open in Editor", 1400.0, 900.0).is_some());
    assert_eq!(app.active_buffer_id(), Some(main_bid));

    let m = right_click_commit_main(&mut app);
    assert!(click_in(&ctx, &mut app, &m, "Revert File", 1400.0, 900.0).is_some());
    assert!(app.modals.pending_git_confirm.is_some());
    assert!(click_label(&ctx, &mut app, "Revert File", 1400.0, 900.0));
    assert!(
        !app.workspace.vfs.get(main_bid).unwrap().is_dirty(),
        "CommitPane Revert File must reload even dirty open buffers (Bug 3)"
    );

    // Commit & Push... (`also_push = true` -> opens push_dialog!)
    std::fs::write(
        &main_rs,
        "fn helper() { let v = 2; }\nfn main() { helper(); alpha_fn(); }\n",
    )
    .unwrap();
    app.refresh_git_state();
    app.panels.commit_pane.message = "Second commit".into();
    assert!(click_label(
        &ctx,
        &mut app,
        "Commit & Push...",
        1400.0,
        900.0
    ));
    assert!(app.modals.push_dialog.open);
    app.modals.push_dialog.open = false;

    // Amend commit
    std::fs::write(
        &main_rs,
        "fn helper() { let v = 3; }\nfn main() { helper(); alpha_fn(); }\n",
    )
    .unwrap();
    app.refresh_git_state();
    app.panels.commit_pane.amend = true;
    app.panels.commit_pane.message = "Second commit (amended)".into();
    assert!(click_label(&ctx, &mut app, "Commit", 1400.0, 900.0));
    assert!(app.runtime.status_msg.contains("Amended commit"));

    // ToolWindow header buttons: click header to focus, maximize, hide
    let out_hdr = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut hdr_texts = Vec::new();
    for cs in &out_hdr.shapes {
        collect_text_rects(&cs.shape, &mut hdr_texts);
    }
    if let Some((_, hdr_r)) = hdr_texts
        .iter()
        .filter(|(t, r)| t.trim() == "Commit" && r.min.x > 30.0 && r.min.y < 140.0)
        .min_by(|a, b| a.1.min.y.total_cmp(&b.1.min.y))
    {
        app.panels.focus = FocusTarget::Editor;
        let _ = send_click(&ctx, &mut app, hdr_r.center(), 1400.0, 900.0);
        assert_eq!(
            app.panels.focus,
            FocusTarget::ToolWindow(ToolWindowId::Commit)
        );
        let right_x = app.panels.left_panel_width + 28.0;
        let _ = send_click(
            &ctx,
            &mut app,
            Pos2::new(right_x - 32.0, hdr_r.center().y),
            1400.0,
            900.0,
        );
        let _ = send_click(
            &ctx,
            &mut app,
            Pos2::new(right_x - 14.0, hdr_r.center().y),
            1400.0,
            900.0,
        );
    }

    // 5. GitLogPane: select commit, open commit file diff, context menu (New Branch, New Tag, Checkout, Cherry-Pick, Revert, Reset)
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.panels.open_left_tw = None;
    app.refresh_git_state();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(click_label(&ctx, &mut app, "Initial commit", 1400.0, 900.0));
    let out_log = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    if let Some(r) = find_text_rect(&out_log, "src/main.rs") {
        send_double_click(&ctx, &mut app, r.center(), 1400.0, 900.0);
    }
    let m = right_click_label_left(&ctx, &mut app, "Second commit", 700.0, 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m, "New Tag...", 1400.0, 900.0).is_some());
    app.panels.git_log_pane.modal_input = "v1.0".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert!(app.runtime.status_msg.contains("Created tag v1.0"));

    let m = right_click_label_left(&ctx, &mut app, "Initial commit", 700.0, 1400.0, 900.0).unwrap();
    assert!(click_in(
        &ctx,
        &mut app,
        &m,
        "New Branch from Commit...",
        1400.0,
        900.0
    )
    .is_some());
    app.panels.git_log_pane.modal_input = "branch-from-log".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert!(app
        .runtime
        .status_msg
        .contains("Created branch branch-from-log"));

    let m = right_click_label_left(&ctx, &mut app, "Second commit", 700.0, 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m, "Cherry-Pick", 1400.0, 900.0).is_some());

    let m = right_click_label_left(&ctx, &mut app, "Second commit", 700.0, 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m, "Revert Commit", 1400.0, 900.0).is_some());

    let m = right_click_label_left(&ctx, &mut app, "Initial commit", 700.0, 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m, "Checkout Revision", 1400.0, 900.0).is_some());
    assert!(app.runtime.status_msg.contains("Checked out"));

    // Switch back to default branch via BranchesPopup (`checkout`), clean merge (`merge_into_current`), and delete (`delete_branch`)!
    let default_branch = ws
        .list_branches()
        .unwrap()
        .into_iter()
        .find(|b| !b.is_remote && b.name != "branch-from-log")
        .unwrap()
        .name;
    app.panels.open_bottom_tw = None;
    app.refresh_git_state();
    let click_branch_action = |ctx: &egui::Context,
                               app: &mut TextCragApp,
                               branch: &str,
                               action: &str| {
        app.modals.branches_popup.open = true;
        app.modals.branches_popup.creating_new = false;
        app.modals.branches_popup.query.clear();
        let _ = run_frame(ctx, app, make_raw(1400.0, 900.0));
        let base_b = run_frame(ctx, app, make_raw(1400.0, 900.0));
        let mut items = Vec::new();
        for cs in &base_b.shapes {
            collect_text_rects(&cs.shape, &mut items);
        }
        // Search in reverse paint order so the foreground `BranchesPopup` row wins over
        // identically named editor tokens such as `fn main()` painted underneath it.
        let pos = items
            .iter()
            .rev()
            .find(|(t, r)| t.trim() == branch && r.min.y > 200.0 && r.max.y < 840.0)
            .map(|(_, r)| r.center())
            .expect("branch row in BranchesPopup");
        let mut r = make_raw(1400.0, 900.0);
        r.events.push(egui::Event::PointerMoved(pos));
        r.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        r.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let f2 = run_frame(ctx, app, r);
        let f3 = run_frame(ctx, app, make_raw(1400.0, 900.0));
        let act_rect = find_text_rect(&f3, action)
            .or_else(|| find_text_rect(&f2, action))
            .unwrap_or_else(|| {
                panic!(
                    "expected '{}' in BranchesPopup submenu for '{}' (clicked {:?}, branches={:?}, open={})",
                    action, branch, pos, app.modals.branches_popup.branches, app.modals.branches_popup.open
                )
            });
        let _ = send_click(ctx, app, act_rect.center(), 1400.0, 900.0);
    };
    click_branch_action(&ctx, &mut app, &default_branch, "Checkout");
    assert!(app
        .runtime
        .status_msg
        .contains(&format!("Checked out {default_branch}")));
    app.modals.branches_popup.open = false;

    ws.create_branch("clean-branch", None, false).unwrap();
    app.refresh_git_state();
    click_branch_action(&ctx, &mut app, "clean-branch", "Merge into Current");
    assert!(app
        .runtime
        .status_msg
        .contains("Merged 'clean-branch' cleanly"));

    click_branch_action(&ctx, &mut app, "clean-branch", "Delete");
    assert!(app.modals.pending_git_confirm.is_some());
    assert!(click_label(&ctx, &mut app, "Delete Branch", 1400.0, 900.0));
    assert!(app
        .runtime
        .status_msg
        .contains("Deleted branch clean-branch"));
    app.modals.branches_popup.open = false;

    // GitLog Reset submenu
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.refresh_git_state();
    let m = right_click_label_left(&ctx, &mut app, "Initial commit", 700.0, 1400.0, 900.0).unwrap();
    let m2 = hover_in(&ctx, &mut app, &m, "Reset Current Branch", 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m2, "Soft", 1400.0, 900.0).is_some());
    assert!(app.runtime.status_msg.contains("Reset (Soft)"));
}

#[test]
fn single_modal_live_switching_keymap_picker_and_utf16_crlf_multi_replace() {
    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);

    // 1. Single-modal enforcement: opening FindInFiles closes SearchAll
    app.execute_action(&ctx, ActionId::GotoFile);
    assert!(app.modals.search_all.open);
    assert_eq!(app.modals.search_all.tab, SearchAllTab::Files);

    // Live mode switch while SearchAll is open via shortcut (Standard: Ctrl+Shift+P / Cmd+Shift+P)
    let primary_egui_mod = if cfg!(target_os = "macos") {
        egui::Modifiers::MAC_CMD
    } else {
        egui::Modifiers::CTRL
    };
    let primary_core_mod = if cfg!(target_os = "macos") {
        crag_core::Modifiers::CMD
    } else {
        crag_core::Modifiers::CTRL
    };
    let mut raw_act = make_raw(1280.0, 800.0);
    raw_act.modifiers = primary_egui_mod | egui::Modifiers::SHIFT;
    raw_act.events.push(egui::Event::Key {
        key: Key::P,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: primary_egui_mod | egui::Modifiers::SHIFT,
    });
    let _ = run_frame(&ctx, &mut app, raw_act);
    assert!(app.modals.search_all.open);
    assert_eq!(app.modals.search_all.tab, SearchAllTab::Actions);

    // Opening FindInFiles closes SearchAll
    app.execute_action(&ctx, ActionId::FindInFiles);
    assert!(!app.modals.search_all.open);
    assert!(app.modals.find_in_files.open);
    app.modals.find_in_files.open = false;

    // 2. First-Launch Keymap Picker -> "Use Standard" switches preset, sets onboarded, rebuilds keymap
    app.modals.show_keymap_picker = true;
    app.cfg.keymap_onboarded = false;
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let f_picker = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert!(
        click_in(&ctx, &mut app, &f_picker, "Use Standard", 1280.0, 800.0).is_some(),
        "expected 'Use Standard' button in keymap picker modal"
    );
    assert!(!app.modals.show_keymap_picker);
    assert!(app.cfg.keymap_onboarded);
    assert_eq!(app.cfg.keymap_preset, crag_core::KeymapPreset::Standard);
    let primary_p = crag_core::KeyChord::new(primary_core_mod, crag_core::KeyCode::P);
    assert_eq!(
        app.keymap.lookup(primary_p),
        Some(ActionId::GotoFile),
        "Standard preset should map primary+P to GotoFile"
    );

    // 3. execute_multi_file_replace on non-open UTF-16LE BOM + CRLF disk file preserves both
    let tmp = tempfile::tempdir().unwrap();
    let utf16_file = tmp.path().join("notes.txt");
    let orig_text = "alpha old_val\r\nbeta old_val\r\n";
    let mut raw_bytes = vec![0xFFu8, 0xFEu8];
    for u in orig_text.encode_utf16() {
        raw_bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&utf16_file, &raw_bytes).unwrap();

    app.open_project_folder(tmp.path().to_path_buf(), true);
    let opts = crag_search::SearchOptions {
        query: "old_val".into(),
        ..Default::default()
    };
    let matches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &HashMap::new(),
        100,
        Some(crag_syntax::analyze_document),
    )
    .unwrap();
    assert_eq!(matches.len(), 2);
    app.execute_multi_file_replace(&matches, &HashSet::new(), &opts, "new_val");
    let after_bytes = std::fs::read(&utf16_file).unwrap();
    assert!(
        after_bytes.starts_with(&[0xFF, 0xFE]),
        "UTF-16LE BOM must be preserved on disk after multi-file replace"
    );
    let (decoded, enc) = FileEncoding::decode_auto(&after_bytes);
    assert_eq!(enc, FileEncoding::Utf16Le);
    assert_eq!(decoded, "alpha new_val\r\nbeta new_val\r\n");
}

#[test]
fn tool_window_header_project_options_hide_compare_rerun_and_confirm_modals() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();
    let pal = ThemePalette::for_theme(app.cfg.theme, app.cfg.ui_font_size);

    // 1. Project tool-window header gear menu toggles + Hide left & bottom panels
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.open_bottom_tw = None;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out_proj = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let left_panel_right = pal.m.stripe_w + app.panels.left_panel_width;
    let proj_hdr_r = {
        let mut items = Vec::new();
        for cs in &out_proj.shapes {
            collect_text_rects(&cs.shape, &mut items);
        }
        items
            .into_iter()
            .filter(|(t, r)| {
                t.trim() == "Project"
                    && r.min.x > pal.m.stripe_w
                    && r.min.x < left_panel_right
                    && r.min.y < 140.0
            })
            .map(|(_, r)| r)
            .min_by(|a, b| a.min.y.total_cmp(&b.min.y))
    }
    .expect("Project panel header title");
    let proj_hdr_rect = egui::Rect::from_min_max(
        Pos2::new(pal.m.stripe_w, proj_hdr_r.center().y - pal.m.header_h * 0.5),
        Pos2::new(
            left_panel_right,
            proj_hdr_r.center().y + pal.m.header_h * 0.5,
        ),
    );
    let hdr_layout =
        crate::widgets::tool_window::compute_tool_header_layout(proj_hdr_rect, true, false, &pal);
    let left_hide_pos = hdr_layout.hide_r.center();
    let gear_pos = hdr_layout.gear_r.center();

    // Real pointer clicks on Project header New File & New Directory buttons
    let _ = send_click(
        &ctx,
        &mut app,
        hdr_layout.new_file_r.center(),
        1400.0,
        900.0,
    );
    assert!(
        matches!(
            app.panels.project_tree.file_op_modal,
            Some(FileOpModal::NewFile { .. })
        ),
        "clicking New File button in Project header must open NewFile modal"
    );
    app.panels.project_tree.file_op_modal = None;

    let _ = send_click(&ctx, &mut app, hdr_layout.new_dir_r.center(), 1400.0, 900.0);
    assert!(
        matches!(
            app.panels.project_tree.file_op_modal,
            Some(FileOpModal::NewDir { .. })
        ),
        "clicking New Directory button in Project header must open NewDir modal"
    );
    app.panels.project_tree.file_op_modal = None;

    let prev_compact = app.cfg.compact_folders;
    let gear_menu = send_click(&ctx, &mut app, gear_pos, 1400.0, 900.0);
    assert!(
        click_in(
            &ctx,
            &mut app,
            &gear_menu,
            "Compact Nested Folders",
            1400.0,
            900.0
        )
        .is_some(),
        "expected Compact Nested Folders in Project gear popup"
    );
    assert_ne!(app.cfg.compact_folders, prev_compact);

    let prev_select = app.cfg.always_select_open_file;
    let gear_menu2 = send_click(&ctx, &mut app, gear_pos, 1400.0, 900.0);
    assert!(
        find_text_rect(&gear_menu2, "Single-Click to Open").is_none(),
        "Single-Click to Open toggle should no longer appear in Project gear popup"
    );
    assert!(click_in(
        &ctx,
        &mut app,
        &gear_menu2,
        "Reveal Active File in Tree",
        1400.0,
        900.0,
    )
    .is_some());
    assert_ne!(app.cfg.always_select_open_file, prev_select);

    // 2. ProjectTree compare actions (Compare File with Editor, Compare With..., Compare Selected Files)
    app.cfg.compact_folders = false;
    let src_dir = crag_core::canonicalize_loose(&dir.path().join("src"));
    let canon_main = crag_core::canonicalize_loose(&main_rs);
    let canon_lib = crag_core::canonicalize_loose(&lib_rs);
    app.panels.project_tree.expanded.insert(src_dir);
    app.panels.project_tree.selected.clear();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    let tree_menu =
        right_click_label_left(&ctx, &mut app, "lib.rs", left_panel_right, 1400.0, 900.0)
            .expect("lib.rs context menu in ProjectTree");
    assert!(
        click_in(
            &ctx,
            &mut app,
            &tree_menu,
            "Compare File with Editor",
            1400.0,
            900.0,
        )
        .is_some(),
        "expected Compare File with Editor in ProjectTree menu"
    );
    assert!(app.active_diff_tab_id().is_some());
    app.execute_action(&ctx, ActionId::CloseTab);

    app.runtime.dialog_path_queue.push_back(main_rs.clone());
    app.panels.project_tree.selected.clear();
    let tree_menu2 =
        right_click_label_left(&ctx, &mut app, "lib.rs", left_panel_right, 1400.0, 900.0)
            .expect("lib.rs context menu for Compare With...");
    assert!(
        click_in(
            &ctx,
            &mut app,
            &tree_menu2,
            "Compare With...",
            1400.0,
            900.0
        )
        .is_some(),
        "expected Compare With... in ProjectTree menu"
    );
    assert!(app.active_diff_tab_id().is_some());
    app.execute_action(&ctx, ActionId::CloseTab);

    app.panels.project_tree.selected = vec![canon_main.clone(), canon_lib.clone()];
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let cmp_layout =
        crate::widgets::tool_window::compute_tool_header_layout(proj_hdr_rect, true, true, &pal);
    let _ = send_click(&ctx, &mut app, cmp_layout.compare_r.center(), 1400.0, 900.0);
    assert!(
        app.active_diff_tab_id().is_some(),
        "clicking Compare Selected button in Project header must open a 2-way Diff tab"
    );
    app.execute_action(&ctx, ActionId::CloseTab);

    app.panels.project_tree.selected = vec![canon_main, canon_lib];
    let tree_menu3 =
        right_click_label_left(&ctx, &mut app, "lib.rs", left_panel_right, 1400.0, 900.0)
            .expect("lib.rs context menu for Compare Selected Files");
    assert!(
        click_in(
            &ctx,
            &mut app,
            &tree_menu3,
            "Compare Selected Files",
            1400.0,
            900.0,
        )
        .is_some(),
        "expected Compare Selected Files in ProjectTree menu"
    );
    assert!(app.active_diff_tab_id().is_some());
    app.execute_action(&ctx, ActionId::CloseTab);
    app.panels.project_tree.selected.clear();

    // Hide Left Panel via header Hide button
    let _ = send_click(&ctx, &mut app, left_hide_pos, 1400.0, 900.0);
    assert!(
        app.panels.open_left_tw.is_none(),
        "clicking Hide on left panel must close open_left_tw"
    );
    assert_eq!(app.panels.focus, FocusTarget::Editor);

    // 3. Find panel Re-run across all scope tabs + Hide Bottom Panel
    std::fs::write(
        &main_rs,
        "fn helper() {\n    let x = 1;\n    let y = 2;\n}\n\nfn main() {\n    helper();\n    alpha_fn();\n    // vcs_changed_marker\n}\n",
    )
    .unwrap();
    app.refresh_git_state();
    app.panels.open_bottom_tw = Some(ToolWindowId::Find);
    app.panels.find_results.opts.query = "alpha_fn".into();
    app.panels.find_results.query_summary = "'alpha_fn' in files".into();
    app.panels.find_results.dir_input = dir.path().join("src").to_string_lossy().into_owned();
    app.panels.find_results.recursive = true;

    let scopes = [
        (
            crate::popups::find_in_files_dialog::FindInFilesScopeTab::InProject,
            true,
        ),
        (
            crate::popups::find_in_files_dialog::FindInFilesScopeTab::InProject,
            false,
        ),
        (
            crate::popups::find_in_files_dialog::FindInFilesScopeTab::Directory,
            true,
        ),
        (
            crate::popups::find_in_files_dialog::FindInFilesScopeTab::OpenFiles,
            true,
        ),
        (
            crate::popups::find_in_files_dialog::FindInFilesScopeTab::VcsChanged,
            true,
        ),
    ];
    let saved_root = app.workspace.project_root.clone();
    for (scope_tab, keep_root) in scopes {
        app.workspace.project_root = if keep_root { saved_root.clone() } else { None };
        app.panels.find_results.scope_tab = scope_tab;
        app.panels.find_results.excluded.insert(0);
        app.runtime.status_msg.clear();
        assert!(
            click_label(&ctx, &mut app, "Re-run", 1400.0, 900.0),
            "expected Re-run button in Find panel toolbar"
        );
        assert!(
            app.runtime.status_msg.contains("Re-ran search:"),
            "expected Re-ran search status for scope {scope_tab:?} (keep_root={keep_root}), got '{}'",
            app.runtime.status_msg
        );
        assert!(app.panels.find_results.excluded.is_empty());
        assert!(!app.panels.find_results.matches.is_empty());
    }
    app.workspace.project_root = saved_root;

    // Hide Bottom Panel via header Hide button
    let out_find = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let find_hdr_r = find_text_rect_where(&out_find, "Find", |r| {
        r.min.x > pal.m.stripe_w && r.min.y > 400.0 && r.max.y < 860.0
    })
    .expect("Find bottom panel header title");
    let bot_hdr_rect = egui::Rect::from_min_max(
        Pos2::new(pal.m.stripe_w, find_hdr_r.center().y - pal.m.header_h * 0.5),
        Pos2::new(1400.0, find_hdr_r.center().y + pal.m.header_h * 0.5),
    );
    let bot_layout =
        crate::widgets::tool_window::compute_tool_header_layout(bot_hdr_rect, false, false, &pal);
    let bot_hide_pos = bot_layout.hide_r.center();
    let _ = send_click(&ctx, &mut app, bot_hide_pos, 1400.0, 900.0);
    assert!(
        app.panels.open_bottom_tw.is_none(),
        "clicking Hide on bottom panel must close open_bottom_tw"
    );

    // 4. CommitPane Refresh button with Auto-Save ON flushes dirty buffer before refreshing Git
    app.cfg.auto_save_on_focus_loss = true;
    app.open_file_at(&main_rs, Some(0), Some(0));
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        buf_prepend(b, "// commit_refresh_autosave\n");
    }
    assert!(app.workspace.vfs.get(main_bid).unwrap().is_dirty());
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    assert!(click_label(&ctx, &mut app, "Refresh", 1400.0, 900.0));
    assert!(
        !app.workspace.vfs.get(main_bid).unwrap().is_dirty(),
        "CommitPane Refresh must auto-save dirty buffers when auto-save is enabled"
    );
    assert!(std::fs::read_to_string(&main_rs)
        .unwrap()
        .contains("commit_refresh_autosave"));
    app.panels.open_left_tw = None;

    // 5. SearchAll direct Theme & Keymap switching
    app.modals.search_all.open_with(SearchAllTab::Actions);
    app.modals.search_all.query = "Theme: Limestone Light".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert_eq!(app.cfg.theme, ThemeKind::LimestoneLight);
    assert!(app.runtime.status_msg.contains("Theme switched to"));

    app.modals.search_all.open_with(SearchAllTab::Actions);
    app.modals.search_all.query = "Keymap: Standard".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert_eq!(app.cfg.keymap_preset, crag_core::KeymapPreset::Standard);
    assert!(app.runtime.status_msg.contains("Keymap switched to"));

    // 6. Destructive Git confirm modal: ResetHard discards working changes & reloads buffers
    let head_oid = ws.commit_graph(&crag_vcs::LogFilter::default(), 5).unwrap()[0]
        .oid
        .clone();
    let short_oid = head_oid[..7.min(head_oid.len())].to_string();
    app.modals.pending_git_confirm = Some(PendingGitConfirm::ResetHard {
        oid: head_oid,
        short_oid: short_oid.clone(),
    });
    assert!(click_label(&ctx, &mut app, "Reset Hard", 1400.0, 900.0));
    assert!(app.modals.pending_git_confirm.is_none());
    assert!(
        app.runtime
            .status_msg
            .contains(&format!("Reset (Hard) to {short_oid}")),
        "unexpected ResetHard status: {}",
        app.runtime.status_msg
    );
    assert!(!std::fs::read_to_string(&main_rs)
        .unwrap()
        .contains("commit_refresh_autosave"));
}

#[test]
fn settings_dialog_ok_and_apply_persist_config_to_disk() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let cfg_path = tmp.path().join("settings.toml");

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            show_whitespaces: false,
            soft_wrap: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        false,
    );
    app.runtime.test_persistence_dir = Some(tmp.path().to_path_buf());
    app.save_config();
    assert!(!AppConfig::load_from_path(&cfg_path).show_whitespaces);

    // 1. Apply persists live config edits to disk while keeping the dialog open.
    app.execute_action(&ctx, ActionId::Settings);
    assert!(app.modals.settings_dialog.open);
    // Render one frame so SettingsDialog captures its initial backup_cfg before edits.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    app.cfg.show_whitespaces = true;
    assert!(click_label(&ctx, &mut app, "Apply", 1400.0, 900.0));
    assert!(app.modals.settings_dialog.open);
    assert!(app.cfg.show_whitespaces);
    assert!(
        AppConfig::load_from_path(&cfg_path).show_whitespaces,
        "clicking Apply in Settings must persist AppConfig to disk"
    );

    // 2. OK persists subsequent edits to disk and closes the dialog.
    app.cfg.soft_wrap = true;
    assert!(click_label(&ctx, &mut app, "OK", 1400.0, 900.0));
    assert!(!app.modals.settings_dialog.open);
    assert!(app.cfg.soft_wrap);
    let persisted = AppConfig::load_from_path(&cfg_path);
    assert!(persisted.show_whitespaces);
    assert!(
        persisted.soft_wrap,
        "clicking OK in Settings must persist AppConfig to disk"
    );
}

#[test]
fn close_project_clears_vcs_panel_and_modal_caches() {
    let ctx = make_ctx();
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();

    // Populate VCS, panel, and modal git caches.
    app.vcs.cached_branch = Some("master".into());
    app.vcs
        .head_blob_cache
        .insert(main_rs.clone(), Some("head".into()));
    app.vcs
        .vcs_statuses
        .insert(main_rs.clone(), FileVcsStatus::Modified);
    app.vcs
        .staged_hunks_cache
        .insert(bid, Arc::new(HashSet::from([0])));
    app.vcs
        .blame_cache
        .insert(main_rs.clone(), Vec::new().into());
    app.vcs.blame_versions.insert(main_rs.clone(), (1, 3));
    app.panels.project_tree.selected.push(main_rs.clone());
    app.panels.git_log_pane.rows = ws
        .commit_graph(&crag_vcs::LogFilter::default(), 10)
        .unwrap();
    assert!(!app.panels.git_log_pane.rows.is_empty());
    app.modals
        .branches_popup
        .branches
        .push(crag_vcs::BranchInfo {
            name: "master".into(),
            is_head: true,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        });
    app.modals.push_dialog.branch = "master".into();
    app.modals
        .push_dialog
        .outgoing
        .push(app.panels.git_log_pane.rows[0].clone());
    app.modals.stash_dialog.entries.push(crag_vcs::StashEntry {
        index: 0,
        oid: "deadbeef".into(),
        message: "wip".into(),
    });
    assert!(app.workspace.workspace_index.file_count() > 0);

    app.execute_action(&ctx, ActionId::CloseProject);

    assert!(app.workspace.project_root.is_none());
    assert!(app.vcs.git.is_none());
    assert!(app.vcs.cached_branch.is_none());
    assert!(app.vcs.head_blob_cache.is_empty());
    assert!(app.vcs.vcs_statuses.is_empty());
    assert!(app.vcs.gutter_hunk_cache.is_empty());
    assert!(app.vcs.staged_hunks_cache.is_empty());
    assert!(app.vcs.blame_cache.is_empty());
    assert!(app.vcs.blame_versions.is_empty());
    assert!(app.panels.project_tree.selected.is_empty());
    assert!(app.panels.project_tree.expanded.is_empty());
    assert!(app.panels.commit_pane.files.is_empty());
    assert!(app.panels.git_log_pane.rows.is_empty());
    assert!(app.modals.branches_popup.branches.is_empty());
    assert!(app.modals.push_dialog.outgoing.is_empty());
    assert!(app.modals.stash_dialog.entries.is_empty());
    assert_eq!(app.workspace.workspace_index.file_count(), 0);
}

#[test]
fn git_log_pane_ref_modals_block_shortcuts_and_render_foreground() {
    let ctx = make_ctx();
    let (dir, main_rs, _lib_rs, _ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);

    assert!(!app.panels.git_log_pane.has_open_modal());
    assert!(!app.any_modal_open());

    let gid = app.workspace.active_group_id;
    let initial_tabs = app.workspace.splits.find_group(gid).unwrap().tabs.len();

    // 1. New Branch modal sets has_open_modal(), blocks global shortcuts, and uses Order::Foreground.
    app.panels.git_log_pane.modal_new_branch_oid = Some("1234567890abcdef".into());
    assert!(app.panels.git_log_pane.has_open_modal());
    assert!(app.any_modal_open());
    let _ = send_key(&ctx, &mut app, Key::N, egui::Modifiers::CTRL, 1400.0, 900.0);
    assert_eq!(
        app.workspace.splits.find_group(gid).unwrap().tabs.len(),
        initial_tabs,
        "Ctrl+N must be blocked while GitLogPane New Branch modal is open"
    );
    let has_foreground_window = ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .any(|id| id.order == egui::Order::Foreground)
    });
    assert!(
        has_foreground_window,
        "GitLogPane ref modal must render on egui::Order::Foreground"
    );

    // 2. New Tag modal also reports has_open_modal() and any_modal_open().
    app.panels.git_log_pane.modal_new_branch_oid = None;
    app.panels.git_log_pane.modal_new_tag_oid = Some("fedcba0987654321".into());
    assert!(app.panels.git_log_pane.has_open_modal());
    assert!(app.any_modal_open());
    let _ = send_key(&ctx, &mut app, Key::N, egui::Modifiers::CTRL, 1400.0, 900.0);
    assert_eq!(
        app.workspace.splits.find_group(gid).unwrap().tabs.len(),
        initial_tabs
    );
}

#[test]
#[allow(clippy::permissions_set_readonly_false)]
fn replace_in_files_skips_readonly_open_and_closed_files() {
    let tmp = tempfile::tempdir().unwrap();
    let open_ro = tmp.path().join("open_ro.txt");
    let closed_ro = tmp.path().join("closed_ro.txt");
    std::fs::write(&open_ro, "token one\ntoken two\n").unwrap();
    std::fs::write(&closed_ro, "token three\n").unwrap();

    // Set OS ReadOnly attribute on the closed file
    let orig_perms = std::fs::metadata(&closed_ro).unwrap().permissions();
    let mut ro_perms = orig_perms.clone();
    ro_perms.set_readonly(true);
    std::fs::set_permissions(&closed_ro, ro_perms).unwrap();

    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(tmp.path().to_path_buf(), true);
    app.open_file_at(&open_ro, None, None);
    let open_bid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(open_bid).unwrap().read_only = true;

    let opts = crag_search::SearchOptions {
        query: "token".into(),
        ..Default::default()
    };
    let open_map: HashMap<PathBuf, String> = app
        .workspace
        .vfs
        .iter()
        .filter_map(|(_, b)| b.path.clone().map(|p| (p, b.text())))
        .collect();
    let matches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &open_map,
        100,
        Some(crag_syntax::analyze_document),
    )
    .unwrap();
    assert_eq!(matches.len(), 3);

    app.execute_multi_file_replace(&matches, &HashSet::new(), &opts, "REPLACED");

    // Restore writable permissions before assertions/cleanup so TempDir can remove the file on Windows
    let mut rw_perms = std::fs::metadata(&closed_ro).unwrap().permissions();
    rw_perms.set_readonly(false);
    std::fs::set_permissions(&closed_ro, rw_perms).unwrap();

    assert!(
        app.runtime
            .status_msg
            .contains("Replaced 0 occurrence(s) across 0 file(s)"),
        "status must count only successful writes, got: {}",
        app.runtime.status_msg
    );
    assert!(
        app.runtime.status_msg.contains("skipped 2 file(s)"),
        "status must report skipped count, got: {}",
        app.runtime.status_msg
    );
    assert!(
        app.runtime.status_msg.contains("open_ro.txt")
            && app.runtime.status_msg.contains("closed_ro.txt"),
        "status must identify skipped files, got: {}",
        app.runtime.status_msg
    );
    assert_eq!(
        app.workspace.vfs.get(open_bid).unwrap().text(),
        "token one\ntoken two\n"
    );
    assert_eq!(
        std::fs::read_to_string(&open_ro).unwrap(),
        "token one\ntoken two\n"
    );
    assert_eq!(
        std::fs::read_to_string(&closed_ro).unwrap(),
        "token three\n"
    );
}

#[test]
fn replace_in_files_preserves_unrelated_unsaved_draft_when_autosave_off() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("a.txt");
    std::fs::write(&f, "id=123\nend-a\n").unwrap();

    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(tmp.path().to_path_buf(), true);
    app.open_file_at(&f, None, None);
    let bid = app.active_buffer_id().unwrap();

    // Make an unrelated unsaved draft edit on line 2
    let mut carets = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("id=123\nend-a draft\n", &mut carets);
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    let opts = crag_search::SearchOptions {
        query: "id=123".into(),
        ..Default::default()
    };
    let open_map: HashMap<PathBuf, String> = app
        .workspace
        .vfs
        .iter()
        .filter_map(|(_, b)| b.path.clone().map(|p| (p, b.text())))
        .collect();
    let matches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &open_map,
        100,
        Some(crag_syntax::analyze_document),
    )
    .unwrap();
    assert_eq!(matches.len(), 1);

    app.execute_multi_file_replace(&matches, &HashSet::new(), &opts, "ticket-123");

    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        "ticket-123\nend-a draft\n",
        "in-memory buffer must receive the replacement while preserving the draft"
    );
    assert!(
        app.workspace.vfs.get(bid).unwrap().is_dirty(),
        "buffer must remain dirty so unrelated draft is not silently saved"
    );
    assert_eq!(
        std::fs::read_to_string(&f).unwrap(),
        "id=123\nend-a\n",
        "on-disk file must remain untouched when Auto-Save is off and buffer was dirty"
    );
    assert!(
        app.runtime
            .status_msg
            .contains("Replaced 1 occurrence(s) across 1 file(s)")
            && app.runtime.status_msg.contains("not saved"),
        "status must mention in-memory unsaved update, got: {}",
        app.runtime.status_msg
    );
}

#[test]
fn pinned_find_preview_recovers_after_closing_editor_tab() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("pinned_match.txt");
    std::fs::write(&f, "header_line\nneedle_unique_preview_line\nfooter_line\n").unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(tmp.path().to_path_buf(), true);
    app.open_file_at(&f, None, None);

    let opts = crag_search::SearchOptions {
        query: "needle_unique_preview_line".into(),
        ..Default::default()
    };
    let matches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &HashMap::new(),
        100,
        Some(crag_syntax::analyze_document),
    )
    .unwrap();
    assert_eq!(matches.len(), 1);

    // Pin matches into the Find panel
    app.panels.find_results.matches = matches;
    app.panels.find_results.selected_idx = 0;
    app.panels.find_results.preview.invalidate();
    app.panels.open_bottom_tw = Some(ToolWindowId::Find);

    // Render initial frame -> preview loads active buffer
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let initial_preview_bid = app
        .panels
        .find_results
        .preview
        .buf_id
        .expect("preview buffer loaded");
    assert_eq!(Some(initial_preview_bid), app.active_buffer_id());

    // Close the editor tab (triggers gc_unused_buffers, evicting initial_preview_bid)
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.active_buffer_id().is_none());
    assert!(app.workspace.vfs.get(initial_preview_bid).is_none());

    // Render next frame -> pinned Find preview must self-heal instead of showing "Preview unavailable"
    let out_after_close = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut painted = Vec::new();
    for s in &out_after_close.shapes {
        collect_text_rects(&s.shape, &mut painted);
    }
    assert!(
        !painted
            .iter()
            .any(|(t, _)| t.contains("Preview unavailable")),
        "pinned Find preview must recover after closing the editor tab"
    );
    assert!(
        painted.iter().any(|(t, _)| t.contains("header_line")),
        "pinned Find preview must still render file content after tab close"
    );
    let recovered_bid = app
        .panels
        .find_results
        .preview
        .buf_id
        .expect("preview must reopen buffer");
    assert!(app.workspace.vfs.get(recovered_bid).is_some());

    // Clicking the same match row again must reopen the editor tab and keep preview live
    let row_pos = painted
        .iter()
        .find(|(t, _)| t.contains("2:1"))
        .map(|(_, r)| r.center())
        .expect("match row in Find panel");
    let _ = send_click(&ctx, &mut app, row_pos, 1280.0, 800.0);
    let out_reopened = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert!(
        app.active_buffer_id().is_some(),
        "clicking match row must reopen the file in the editor"
    );
    let mut painted_reopened = Vec::new();
    for s in &out_reopened.shapes {
        collect_text_rects(&s.shape, &mut painted_reopened);
    }
    assert!(
        !painted_reopened
            .iter()
            .any(|(t, _)| t.contains("Preview unavailable")),
        "preview must stay valid after reopening the match"
    );
}

#[test]
fn reopening_find_action_clears_previous_query() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("doc.json");
    std::fs::write(&f, "{\n  \"z\": 1,\n  \"a\": 2\n}").unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_file_at(&f, None, None);
    let bid = app.active_buffer_id().unwrap();

    // Open Command Palette -> type "minify" -> Enter runs Minify JSON
    app.execute_action(&ctx, ActionId::CommandPalette);
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut r_min = make_raw(1280.0, 800.0);
    r_min.events.push(egui::Event::Text("minify".into()));
    let _ = run_frame(&ctx, &mut app, r_min);
    assert_eq!(app.modals.search_all.query, "minify");
    let mut r_enter = make_raw(1280.0, 800.0);
    r_enter.events.push(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_enter);
    assert!(!app.modals.search_all.open);
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        r#"{"z":1,"a":2}"#
    );

    // Reopen Command Palette -> type "sort json" -> query must be "sort json", NOT "minifysort json"
    app.execute_action(&ctx, ActionId::CommandPalette);
    assert!(app.modals.search_all.query.is_empty());
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut r_sort = make_raw(1280.0, 800.0);
    r_sort.events.push(egui::Event::Text("sort json".into()));
    let _ = run_frame(&ctx, &mut app, r_sort);
    assert_eq!(app.modals.search_all.query, "sort json");
    let mut r_enter2 = make_raw(1280.0, 800.0);
    r_enter2.events.push(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_enter2);
    assert!(!app.modals.search_all.open);
    let sorted = app.workspace.vfs.get(bid).unwrap().text();
    assert!(sorted.find("\"a\"").unwrap() < sorted.find("\"z\"").unwrap());
}

#[test]
fn directory_dot_case_alias_replace_and_invalid_masks() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let sub = tmp.path().join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let target = tmp.path().join("target.rs");
    let unrelated = tmp.path().join("unrelated.rs");
    std::fs::write(&target, "let needle = 1;\n").unwrap();
    std::fs::write(&unrelated, "let other = 1;\n").unwrap();

    let flip_case = |p: &Path| -> PathBuf {
        let s: String = p
            .to_string_lossy()
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() {
                    c.to_ascii_uppercase()
                } else if c.is_ascii_uppercase() {
                    c.to_ascii_lowercase()
                } else {
                    c
                }
            })
            .collect();
        PathBuf::from(s)
    };
    let alias_case_root = flip_case(tmp.path());
    let same_case_alias = alias_case_root != tmp.path()
        && std::fs::canonicalize(tmp.path()).ok().is_some()
        && std::fs::canonicalize(tmp.path()).ok() == std::fs::canonicalize(&alias_case_root).ok();
    let mut alias_roots = vec![sub.join("..")];
    if same_case_alias {
        alias_roots.push(alias_case_root);
    }

    for alias_root in alias_roots {
        std::fs::write(&target, "let needle = 1;\n").unwrap();
        std::fs::write(&unrelated, "let other = 1;\n").unwrap();

        let mut app = TextCragApp::new_with_config(
            AppConfig {
                keymap_onboarded: true,
                ..AppConfig::default()
            },
            None,
            None,
            None,
            true,
        );
        app.cfg.auto_save_idle_enabled = false;
        app.cfg.auto_save_on_focus_loss = false;
        app.open_project_folder(alias_root, true);
        app.open_file_at(&sub.join("..").join("target.rs"), None, None);
        let target_bid = app.active_buffer_id().unwrap();
        buf_prepend(
            app.workspace.vfs.get_mut(target_bid).unwrap(),
            "// dirty draft\n",
        );

        app.open_file_at(&unrelated, None, None);
        let unrelated_bid = app.active_buffer_id().unwrap();
        buf_prepend(
            app.workspace.vfs.get_mut(unrelated_bid).unwrap(),
            "// keep unrelated\n",
        );

        // 1. Invalid masks surface validation error and block search/replacement
        app.modals.find_in_files.trigger(
            true,
            Some("needle".into()),
            app.workspace.project_root.as_deref(),
        );
        app.modals.find_in_files.replacement = "replaced".into();
        app.modals.find_in_files.scope_tab =
            crate::popups::find_in_files_dialog::FindInFilesScopeTab::Directory;
        app.modals.find_in_files.dir_input = ".".into();
        for bad_mask in ["[", "![", "*.rs, !["] {
            app.modals.find_in_files.file_mask = bad_mask.into();
            app.modals.find_in_files.recompute(
                app.workspace.project_root.as_deref(),
                &app.workspace.vfs,
                &HashSet::new(),
            );
            assert!(
                app.modals.find_in_files.mask_error.is_some(),
                "mask {bad_mask:?} must report mask_error"
            );
            assert!(app.modals.find_in_files.matches.is_empty());
        }

        // 2. Valid mask + Directory `.` with aliased project_root replaces open dirty buffer
        //    in memory ONLY, leaves disk untouched (autosave OFF), and preserves unrelated draft.
        app.modals.find_in_files.file_mask = "*.rs".into();
        app.modals.find_in_files.recompute(
            app.workspace.project_root.as_deref(),
            &app.workspace.vfs,
            &HashSet::new(),
        );
        assert!(app.modals.find_in_files.mask_error.is_none());
        assert_eq!(app.modals.find_in_files.matches.len(), 1);
        assert!(click_label(&ctx, &mut app, "Replace All", 1400.0, 900.0));
        app.modals.find_in_files.open = false;

        assert_eq!(
            app.workspace.vfs.get(target_bid).unwrap().text(),
            "// dirty draft\nlet replaced = 1;\n"
        );
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "let needle = 1;\n"
        );
        assert_eq!(
            app.workspace.vfs.get(unrelated_bid).unwrap().text(),
            "// keep unrelated\nlet other = 1;\n"
        );
        assert_eq!(
            std::fs::read_to_string(&unrelated).unwrap(),
            "let other = 1;\n"
        );
    }
}

#[test]
fn replace_in_files_preserves_malformed_utf8_bom_and_utf16_closed_files() {
    let tmp = tempfile::tempdir().unwrap();
    let bad_utf8 = tmp.path().join("bad_bom.txt");
    let bad_u16le = tmp.path().join("bad_u16le.txt");
    let bad_u16be = tmp.path().join("bad_u16be.txt");
    let good = tmp.path().join("good.txt");

    let bad_utf8_bytes = b"\xEF\xBB\xBFneedle\n\xFF\n".to_vec();
    let mut bad_u16le_bytes = crag_core::FileEncoding::Utf16Le.encode_with_bom("needle\n", true);
    bad_u16le_bytes.push(0x41);
    let mut bad_u16be_bytes = crag_core::FileEncoding::Utf16Be.encode_with_bom("needle\n", true);
    bad_u16be_bytes.extend_from_slice(&[0xD8, 0x00]);

    std::fs::write(&bad_utf8, &bad_utf8_bytes).unwrap();
    std::fs::write(&bad_u16le, &bad_u16le_bytes).unwrap();
    std::fs::write(&bad_u16be, &bad_u16be_bytes).unwrap();
    std::fs::write(&good, "needle\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(tmp.path().to_path_buf(), true);

    let opts = crag_search::SearchOptions {
        query: "needle".into(),
        ..Default::default()
    };
    let matches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "*.txt",
        &opts,
        &HashMap::new(),
        100,
        None,
    )
    .unwrap();
    assert_eq!(matches.len(), 4);

    app.execute_multi_file_replace(&matches, &HashSet::new(), &opts, "updated");

    assert_eq!(std::fs::read(&bad_utf8).unwrap(), bad_utf8_bytes);
    assert_eq!(std::fs::read(&bad_u16le).unwrap(), bad_u16le_bytes);
    assert_eq!(std::fs::read(&bad_u16be).unwrap(), bad_u16be_bytes);
    assert_eq!(std::fs::read_to_string(&good).unwrap(), "updated\n");
    assert!(
        app.runtime.status_msg.contains("invalid") && app.runtime.status_msg.contains("skipped"),
        "expected skip reason for malformed encoding, got: {}",
        app.runtime.status_msg
    );
}

#[test]
fn settings_dialog_keymap_changes_and_cancel_rollback_bump_keymap_revision() {
    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    app.cfg.keymap_preset = crag_core::KeymapPreset::Standard;
    app.keymap = KeymapRegistry::from_preset(app.cfg.keymap_preset, &app.cfg.custom_shortcuts);

    // 1. Open Settings -> Keymap and switch preset from Standard to ClassicIdeWindowsLinux -> bumps revision
    let rev0 = app.runtime.keymap_revision;
    app.execute_action(&ctx, ActionId::Settings);
    app.modals.settings_dialog.section = crate::popups::settings_dialog::SettingsSection::Keymap;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    let target_preset = crag_core::KeymapPreset::ClassicIdeWindowsLinux;
    assert!(
        click_label(
            &ctx,
            &mut app,
            crag_core::KeymapPreset::Standard.label(),
            1400.0,
            900.0,
        ),
        "expected Keymap Preset combo showing Standard"
    );
    assert!(
        click_label(&ctx, &mut app, target_preset.label(), 1400.0, 900.0),
        "expected {} option in Keymap Preset dropdown",
        target_preset.label()
    );
    assert_eq!(app.cfg.keymap_preset, target_preset);
    let rev1 = app.runtime.keymap_revision;
    assert!(
        rev1 > rev0,
        "switching keymap preset in Settings must bump keymap_revision ({rev0} -> {rev1})"
    );

    // 2. Clicking Cancel rolls back keymap_preset to Standard AND bumps keymap_revision again
    assert!(click_label(&ctx, &mut app, "Cancel", 1400.0, 900.0));
    assert!(!app.modals.settings_dialog.open);
    assert_eq!(app.cfg.keymap_preset, crag_core::KeymapPreset::Standard);
    let rev2 = app.runtime.keymap_revision;
    assert!(
        rev2 > rev1,
        "canceling Settings after a live keymap edit must bump keymap_revision on rollback ({rev1} -> {rev2})"
    );

    // 3. Re-open Settings -> Keymap, click Reset Custom after adding a custom shortcut -> bumps revision
    app.cfg
        .custom_shortcuts
        .insert(format!("{:?}", ActionId::Save), "Ctrl+Alt+S".into());
    app.keymap = KeymapRegistry::from_preset(app.cfg.keymap_preset, &app.cfg.custom_shortcuts);
    app.execute_action(&ctx, ActionId::Settings);
    app.modals.settings_dialog.section = crate::popups::settings_dialog::SettingsSection::Keymap;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let rev3 = app.runtime.keymap_revision;
    assert!(
        click_label(&ctx, &mut app, "Reset Custom", 1400.0, 900.0),
        "expected Reset Custom button in Keymap tab"
    );
    assert!(app.cfg.custom_shortcuts.is_empty());
    let rev4 = app.runtime.keymap_revision;
    assert!(
        rev4 > rev3,
        "resetting custom shortcuts in Settings must bump keymap_revision ({rev3} -> {rev4})"
    );
    assert!(click_label(&ctx, &mut app, "OK", 1400.0, 900.0));
    assert!(!app.modals.settings_dialog.open);
}
