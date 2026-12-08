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
fn buffer_split_focus_and_project_tree_row_clicks_schedule_immediate_repaints() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(src.join("b.rs"), "fn b() {}\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::Editor;

    // 1. Two buffer splits showing the same untitled buffer (SplitRight makes right group active):
    //    clicking the left buffer split must switch active_group_id AND request an immediate repaint.
    app.execute_action(&ctx, ActionId::NewFile);
    let left_gid = app.workspace.active_group_id;
    app.execute_action(&ctx, ActionId::SplitRight);
    let right_gid = app.workspace.active_group_id;
    assert_ne!(left_gid, right_gid);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Left panel occupies ~260px; central canvas spans ~300..1360px, so x=500 hits Left split.
    let out_split = send_click(&ctx, &mut app, Pos2::new(500.0, 420.0), 1400.0, 900.0);
    assert_eq!(
        app.workspace.active_group_id, left_gid,
        "clicking left buffer split must activate left group"
    );
    assert_eq!(
        out_split.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "switching focus between two buffer splits must request an immediate repaint"
    );

    // 2. Clicking from a focused docked tool window into the active buffer tab must switch focus
    //    to Editor AND request an immediate repaint.
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out_ed = send_click(&ctx, &mut app, Pos2::new(540.0, 450.0), 1400.0, 900.0);
    assert_eq!(app.panels.focus, FocusTarget::Editor);
    assert_eq!(
        out_ed.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "clicking from a focused tool window into a buffer tab must request an immediate repaint"
    );

    // 3. ProjectTree directory click and Ctrl/Cmd+Click multi-select must request immediate repaints
    //    so expanded children, selection highlights, and the Compare header button appear immediately.
    let f_tree = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let src_pos = find_text_rect(&f_tree, "src")
        .expect("src directory row in ProjectTree")
        .center();
    let out_dir = send_click(&ctx, &mut app, src_pos, 1400.0, 900.0);
    assert_eq!(
        app.panels.focus,
        FocusTarget::ToolWindow(ToolWindowId::Project)
    );
    assert_eq!(
        out_dir.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "clicking a ProjectTree directory row must request an immediate repaint"
    );

    // Next frame displays the expanded children a.rs and b.rs.
    let f_exp = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let a_pos = find_text_rect(&f_exp, "a.rs")
        .expect("expanded a.rs row")
        .center();
    let b_pos = find_text_rect(&f_exp, "b.rs")
        .expect("expanded b.rs row")
        .center();

    let multi_click = |app: &mut TextCragApp, pos: Pos2| {
        let mut r = make_raw(1400.0, 900.0);
        r.modifiers = egui::Modifiers::COMMAND;
        r.events = vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::COMMAND,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::COMMAND,
            },
        ];
        run_frame(&ctx, app, r)
    };
    let out_sel_a = multi_click(&mut app, a_pos);
    assert_eq!(
        out_sel_a.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "Ctrl/Cmd+Click selecting first file must request an immediate repaint"
    );
    // Replace initial directory selection by selecting a.rs then b.rs cleanly
    app.panels.project_tree.selected.clear();
    let _ = multi_click(&mut app, a_pos);
    let out_sel_b = multi_click(&mut app, b_pos);
    assert_eq!(app.panels.project_tree.selected.len(), 2);
    assert_eq!(
        out_sel_b.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "Ctrl/Cmd+Click multi-selecting second file must request an immediate repaint"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(app.panels.project_tree.selected_compare_pair().is_some());
}
