use super::harness::*;
use crate::app::split_canvas::SplitUiAction;
use crate::app::*;
use crate::tool_windows::git_log_pane::GitPaneTab;
use crag_core::ActionId;
use crag_vcs::{GitWorkspace, HistoryTargetKind};
use egui::{Event, Modifiers, PointerButton, Pos2};
use std::path::Path;
use std::time::Duration;

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = git_cmd()
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git command executes");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_configured_repo(dir: &Path) -> GitWorkspace {
    let ws = GitWorkspace::init_repo(dir).unwrap();
    let cfg_path = dir.join(".git").join("config");
    let mut cfg = std::fs::read_to_string(&cfg_path).unwrap();
    cfg.push_str(
        "\n[user]\n\tname = Crag Tester\n\temail = tester@textcrag.local\n[commit]\n\tgpgsign = false\n[core]\n\tautocrlf = false\n",
    );
    std::fs::write(&cfg_path, cfg).unwrap();
    ws
}

fn commit_all(dir: &Path, msg: &str) -> String {
    let _ = run_git(dir, &["add", "-A"]);
    let _ = run_git(dir, &["commit", "-m", msg]);
    run_git(dir, &["rev-parse", "HEAD"])
}

fn drain_async_history(ctx: &egui::Context, app: &mut TextCragApp) -> egui::FullOutput {
    let _ = run_frame(ctx, app, make_raw(1400.0, 900.0));
    assert!(
        app.workers.wait_until_idle(Duration::from_secs(20)),
        "background workers must finish path history jobs"
    );
    let _ = run_frame(ctx, app, make_raw(1400.0, 900.0));
    assert!(
        app.workers.wait_until_idle(Duration::from_secs(20)),
        "background workers must finish follow-up commit-files jobs"
    );
    run_frame(ctx, app, make_raw(1400.0, 900.0))
}

fn active_history_tab_id(app: &TextCragApp) -> u64 {
    match app.panels.git_log_pane.active_tab {
        GitPaneTab::History(id) => id,
        GitPaneTab::Log => panic!("expected an active History sub-tab, got GitPaneTab::Log"),
    }
}

#[test]
fn file_history_across_rename_diffs_compare_and_ephemeral_revision_end_to_end() {
    let dir = TestTempDir::new();
    let root = dir.path();
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let old_rs = src.join("old.rs");
    let new_rs = src.join("new.rs");
    let notes_md = root.join("notes.md");

    let v1_body = "fn base_1() {}\nfn base_2() {}\nfn base_3() {}\nfn base_4() {}\nfn base_5() {}\nfn version() -> i32 { 1 }\n";
    let v2_body = "fn base_1() {}\nfn base_2() {}\nfn base_3() {}\nfn base_4() {}\nfn base_5() {}\nfn version() -> i32 { 2 }\n";
    let v3_body = "fn base_1() {}\nfn base_2() {}\nfn base_3() {}\nfn base_4() {}\nfn base_5() {}\nfn version() -> i32 { 3 }\n";

    let _ws = init_configured_repo(root);
    std::fs::write(&old_rs, v1_body).unwrap();
    std::fs::write(&notes_md, "initial notes\n").unwrap();
    let c1_oid = commit_all(root, "c1: create old.rs");

    let _ = run_git(root, &["mv", "src/old.rs", "src/new.rs"]);
    std::fs::write(&new_rs, v2_body).unwrap();
    let c2_oid = commit_all(root, "c2: rename to new.rs");

    std::fs::write(&new_rs, v3_body).unwrap();
    std::fs::write(&notes_md, "updated notes\n").unwrap();
    let c3_oid = commit_all(root, "c3: edit new.rs");

    let ctx = make_ctx();
    let cfg = AppConfig {
        auto_save_on_focus_loss: false,
        auto_save_idle_enabled: false,
        confirm_exit: false,
        ensure_final_newline: false,
        keymap_onboarded: true,
        ..AppConfig::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.workers.set_sync_mode(false);
    app.open_project_folder(root.to_path_buf(), true);
    app.open_file_at(&new_rs, Some(0), Some(0));
    let new_bid = app.active_buffer_id().unwrap();
    let _ = drain_async_history(&ctx, &mut app);

    // 1. Trigger ActionId::GitShowHistory -> opens GitLog bottom dock + loads rename-aware history.
    app.execute_action(&ctx, ActionId::GitShowHistory);
    assert_eq!(app.panels.open_bottom_tw, Some(ToolWindowId::GitLog));
    let out_hist = drain_async_history(&ctx, &mut app);
    let tab_id = active_history_tab_id(&app);
    {
        let tab = app.panels.git_log_pane.history_tab(tab_id).unwrap();
        assert_eq!(tab.target_kind, HistoryTargetKind::File);
        assert_eq!(tab.rel_path, "src/new.rs");
        assert_eq!(tab.entries.len(), 3);
        assert_eq!(tab.entries[0].commit.oid, c3_oid);
        assert_eq!(tab.entries[1].commit.oid, c2_oid);
        assert_eq!(tab.entries[1].renamed_from.as_deref(), Some("src/old.rs"));
        assert_eq!(tab.entries[2].commit.oid, c1_oid);
        assert_eq!(tab.entries[2].path_at_commit, "src/old.rs");
    }

    // 2. Double-click pre-rename commit `c1` -> opens Diff vs Parent with `v1_body`.
    let c1_rect = find_text_rect_where(&out_hist, "c1: create old.rs", |r| {
        r.min.y > 420.0 && r.max.x < 850.0
    })
    .expect("c1 row visible in bottom Git History list");
    send_double_click(&ctx, &mut app, c1_rect.center(), 1400.0, 900.0);
    let _ = drain_async_history(&ctx, &mut app);
    let did1 = app
        .active_diff_tab_id()
        .expect("double-click pre-rename commit opens Diff tab");
    {
        let diff = app.diff_merge.diff_tabs.get(&did1).unwrap();
        assert_eq!(diff.left_buf.text(), "");
        assert_eq!(diff.right_buf.text(), v1_body);
    }
    app.execute_action(&ctx, ActionId::CloseTab);

    // 3. Compare with Local includes live unsaved editor edits in new.rs.
    app.open_buffer_in_active_group(new_bid);
    buf_prepend(
        app.workspace.vfs.get_mut(new_bid).unwrap(),
        "// live local edit\n",
    );
    assert!(app.workspace.vfs.get(new_bid).unwrap().is_dirty());

    let out_cmp_prep = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let c1_rect2 = find_text_rect_where(&out_cmp_prep, "c1: create old.rs", |r| {
        r.min.y > 420.0 && r.max.x < 850.0
    })
    .expect("c1 row visible");
    let out_menu1 = send_right_click(&ctx, &mut app, c1_rect2.center(), 1400.0, 900.0);
    assert!(click_in(
        &ctx,
        &mut app,
        &out_menu1,
        "Compare with Local",
        1400.0,
        900.0
    )
    .is_some());
    let did_local = app
        .active_diff_tab_id()
        .expect("Compare with Local opens Diff tab");
    {
        let diff = app.diff_merge.diff_tabs.get(&did_local).unwrap();
        assert_eq!(diff.left_buf.text(), v1_body);
        assert_eq!(
            diff.right_buf.text(),
            format!("// live local edit\n{v3_body}")
        );
        assert_eq!(
            diff.target_right_path.as_deref(),
            Some(crag_core::canonicalize_loose(&new_rs).as_path())
        );
    }
    app.execute_action(&ctx, ActionId::CloseTab);

    // 4. Compare Selected Commits across rename (`c1` older on left vs `c3` newer on right).
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::GitLog);
    let out_pair0 = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let c3_rect = find_text_rect_where(&out_pair0, "c3: edit new.rs", |r| {
        r.min.y > 420.0 && r.max.x < 850.0
    })
    .expect("c3 row visible");
    let c1_rect3 = find_text_rect_where(&out_pair0, "c1: create old.rs", |r| {
        r.min.y > 420.0 && r.max.x < 850.0
    })
    .expect("c1 row visible");
    let _ = send_click(&ctx, &mut app, c3_rect.center(), 1400.0, 900.0);
    // Ctrl-click c1 row to form 2-commit selection pair.
    let mut r_ctrl = make_raw(1400.0, 900.0);
    r_ctrl.events = vec![
        Event::ModifiersChanged(Modifiers::CTRL),
        Event::PointerMoved(c1_rect3.center()),
        Event::PointerButton {
            pos: c1_rect3.center(),
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::CTRL,
        },
        Event::PointerButton {
            pos: c1_rect3.center(),
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::CTRL,
        },
    ];
    let _ = run_frame(&ctx, &mut app, r_ctrl);

    let out_menu_pair = send_right_click(&ctx, &mut app, c3_rect.center(), 1400.0, 900.0);
    assert!(click_in(
        &ctx,
        &mut app,
        &out_menu_pair,
        "Compare Selected Commits",
        1400.0,
        900.0
    )
    .is_some());
    let did_pair = app
        .active_diff_tab_id()
        .expect("Compare Selected Commits opens Diff tab");
    {
        let diff = app.diff_merge.diff_tabs.get(&did_pair).unwrap();
        assert_eq!(diff.left_buf.text(), v1_body);
        assert_eq!(diff.right_buf.text(), v3_body);
    }
    app.execute_action(&ctx, ActionId::CloseTab);

    // 5. Open Revision opens an ephemeral read-only buffer and dedups on reopen.
    let out_rev_prep = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let c1_rect4 = find_text_rect_where(&out_rev_prep, "c1: create old.rs", |r| {
        r.min.y > 420.0 && r.max.x < 850.0
    })
    .expect("c1 row visible");
    let out_rev_menu = send_right_click(&ctx, &mut app, c1_rect4.center(), 1400.0, 900.0);
    assert!(click_in(
        &ctx,
        &mut app,
        &out_rev_menu,
        "Open Revision",
        1400.0,
        900.0
    )
    .is_some());
    let rev_bid = app
        .active_buffer_id()
        .expect("Open Revision focuses new revision buffer");
    assert_ne!(rev_bid, new_bid);
    let short_c1 = &c1_oid[..7];
    {
        let rbuf = app.workspace.vfs.get(rev_bid).unwrap();
        assert_eq!(rbuf.title, format!("old.rs ({short_c1})"));
        assert_eq!(rbuf.text(), v1_body);
        assert!(rbuf.read_only);
    }
    assert!(app.workspace.ephemeral_buffers.contains(&rev_bid));
    assert_eq!(
        app.vcs
            .revision_buffers
            .get(&(c1_oid.clone(), "src/old.rs".to_string())),
        Some(&rev_bid)
    );

    // Focus another buffer and reopen the same revision -> dedups to the existing buffer.
    app.open_buffer_in_active_group(new_bid);
    let out_dedup_prep = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let c1_rect5 = find_text_rect_where(&out_dedup_prep, "c1: create old.rs", |r| {
        r.min.y > 420.0 && r.max.x < 850.0
    })
    .unwrap();
    let out_dedup_menu = send_right_click(&ctx, &mut app, c1_rect5.center(), 1400.0, 900.0);
    assert!(click_in(
        &ctx,
        &mut app,
        &out_dedup_menu,
        "Open Revision",
        1400.0,
        900.0
    )
    .is_some());
    assert_eq!(app.active_buffer_id(), Some(rev_bid));
    assert_eq!(app.vcs.revision_buffers.len(), 1);

    // 6. Ephemeral revision buffer refuses ToggleActiveFileReadOnly & status bar lock toggle.
    app.execute_action(&ctx, ActionId::ToggleActiveFileReadOnly);
    assert!(
        app.workspace.vfs.get(rev_bid).unwrap().read_only,
        "ActionId::ToggleActiveFileReadOnly must not unlock a revision buffer"
    );
    let out_sb = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    if let Some(sp_r) = find_text_rect_where(&out_sb, "spaces", |r| r.min.y > 850.0) {
        let _ = send_click(
            &ctx,
            &mut app,
            Pos2::new(1386.0, sp_r.center().y),
            1400.0,
            900.0,
        );
    }
    assert!(
        app.workspace.vfs.get(rev_bid).unwrap().read_only,
        "Status bar read-only toggle must not unlock a revision buffer"
    );

    // 7. Hot-Exit excludes ephemeral buffers from capture_session & session_fingerprint.
    let session = app.capture_session();
    assert!(
        session
            .buffers
            .iter()
            .any(|b| b.path.as_deref() == Some(crag_core::canonicalize_loose(&new_rs).as_path())),
        "live modified file must still be captured in Hot-Exit session"
    );
    assert!(
        !session.buffers.iter().any(|b| b.title.contains(short_c1)),
        "ephemeral revision buffer must be excluded from Hot-Exit session"
    );
    let fp_with_rev = app.session_fingerprint();
    assert_eq!(app.active_buffer_id(), Some(rev_bid));
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_none());
    let fp_without_rev = app.session_fingerprint();
    assert_eq!(
        fp_with_rev, fp_without_rev,
        "opening or closing an ephemeral revision buffer must not affect session_fingerprint"
    );

    // Reopen revision tab after saving `new.rs` cleanly -> exit guard skips ephemeral buffer cleanly.
    app.save_buffer_by_id(new_bid);
    let out_exit_prep = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let c1_rect6 = find_text_rect_where(&out_exit_prep, "c1: create old.rs", |r| {
        r.min.y > 420.0 && r.max.x < 850.0
    })
    .unwrap();
    let out_exit_menu = send_right_click(&ctx, &mut app, c1_rect6.center(), 1400.0, 900.0);
    assert!(click_in(
        &ctx,
        &mut app,
        &out_exit_menu,
        "Open Revision",
        1400.0,
        900.0
    )
    .is_some());

    let mut close_raw = make_raw(1400.0, 900.0);
    close_raw
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    let out_close = run_frame(&ctx, &mut app, close_raw);
    assert!(
        app.modals.pending_close.is_none(),
        "ephemeral revision buffer must never trigger exit unsaved-changes prompt"
    );
    assert!(
        app.dirty_buffers_for_exit().is_empty(),
        "ephemeral revision buffer must not count as a dirty exit buffer"
    );
    let cancel_issued = out_close
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .is_some_and(|vo| {
            vo.commands
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::CancelClose))
        });
    assert!(
        !cancel_issued,
        "window close must not be cancelled when only clean/ephemeral revision buffers are open"
    );
}

#[test]
fn directory_history_scoping_refresh_jump_log_and_close_project_cleanup() {
    let dir = TestTempDir::new();
    let root = dir.path();
    let canon_root = crag_core::canonicalize_loose(root);
    let alpha_dir = root.join("src").join("alpha");
    let docs_dir = root.join("docs");
    std::fs::create_dir_all(&alpha_dir).unwrap();
    std::fs::create_dir_all(&docs_dir).unwrap();
    let alpha_a = alpha_dir.join("a.rs");
    let guide_md = docs_dir.join("guide.md");

    let _ws = init_configured_repo(root);
    std::fs::write(&guide_md, "guide 1\n").unwrap();
    let c1_oid = commit_all(root, "c1: docs only");

    std::fs::write(&alpha_a, "pub fn a() {}\n").unwrap();
    std::fs::write(&guide_md, "guide 2\n").unwrap();
    let c2_oid = commit_all(root, "c2: alpha and docs");

    std::fs::write(&guide_md, "guide 3\n").unwrap();
    let _c3_oid = commit_all(root, "c3: docs only again");

    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(root.to_path_buf(), true);
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.project_tree.reveal_file(&canon_root, &alpha_a);
    let out_tree = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Right-click `alpha` directory in Project Tree -> Git -> Show History
    let alpha_rect = find_text_rect_where(&out_tree, "alpha", |r| r.max.x < 350.0)
        .expect("alpha folder visible in Project Tree");
    let out_pt_menu = send_right_click(&ctx, &mut app, alpha_rect.center(), 1400.0, 900.0);
    let git_pos = find_text_rect(&out_pt_menu, "Git")
        .expect("Git submenu in Project Tree")
        .center();
    let mut r_hover = make_raw(1400.0, 900.0);
    r_hover.events.push(Event::PointerMoved(git_pos));
    let out_sub1 = run_frame(&ctx, &mut app, r_hover);
    let out_sub = if find_text_rect(&out_sub1, "Show History").is_some() {
        out_sub1
    } else {
        run_frame(&ctx, &mut app, make_raw(1400.0, 900.0))
    };
    assert!(click_in(&ctx, &mut app, &out_sub, "Show History", 1400.0, 900.0).is_some());

    // Directory History strictly scoped to `[c2]` and sorts target-matching files first.
    let tab_id = active_history_tab_id(&app);
    {
        let tab = app.panels.git_log_pane.history_tab_mut(tab_id).unwrap();
        assert_eq!(tab.target_kind, HistoryTargetKind::Directory);
        assert_eq!(tab.rel_path, "src/alpha");
        assert_eq!(tab.entries.len(), 1);
        assert_eq!(tab.entries[0].commit.oid, c2_oid);
        let display = tab.ensure_display_files();
        assert_eq!(display.len(), 2);
        assert_eq!(display[0].rel_path, "src/alpha/a.rs");
        assert!(display[0].matches_target);
        assert_eq!(display[1].rel_path, "docs/guide.md");
        assert!(!display[1].matches_target);
    }

    // Create a new commit touching src/alpha/a.rs and run refresh_git_state -> updates open tab.
    std::fs::write(&alpha_a, "pub fn a() -> i32 { 2 }\n").unwrap();
    let c4_oid = commit_all(root, "c4: update alpha/a.rs");
    app.refresh_git_state();
    {
        let tab = app.panels.git_log_pane.history_tab(tab_id).unwrap();
        assert_eq!(tab.entries.len(), 2);
        assert_eq!(tab.entries[0].commit.oid, c4_oid);
        assert_eq!(tab.entries[1].commit.oid, c2_oid);
    }

    // Trigger JumpCommitOid -> switches active Git sub-tab back to `Log` & selects `c1`.
    let mut dispatched = Vec::new();
    app.apply_split_ui_action(
        SplitUiAction::JumpCommitOid(c1_oid.clone()),
        &mut dispatched,
    );
    assert_eq!(app.panels.git_log_pane.active_tab, GitPaneTab::Log);
    assert_eq!(
        app.panels.git_log_pane.selected_oid.as_deref(),
        Some(c1_oid.as_str())
    );

    // Open a file revision buffer, then CloseProject -> clears history tabs and revision_buffers.
    app.open_path_history(&alpha_a, false);
    let out_file_hist = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let c4_rect = find_text_rect_where(&out_file_hist, "c4: update alpha/a.rs", |r| {
        r.min.y > 420.0 && r.max.x < 850.0
    })
    .unwrap();
    let out_fmenu = send_right_click(&ctx, &mut app, c4_rect.center(), 1400.0, 900.0);
    assert!(click_in(&ctx, &mut app, &out_fmenu, "Open Revision", 1400.0, 900.0).is_some());
    assert!(!app.vcs.revision_buffers.is_empty());

    app.execute_action(&ctx, ActionId::CloseProject);
    assert!(app.panels.git_log_pane.history_tabs.is_empty());
    assert_eq!(app.panels.git_log_pane.active_tab, GitPaneTab::Log);
    assert!(app.vcs.revision_buffers.is_empty());
}

#[test]
fn untracked_in_repo_outside_repo_untitled_and_top_menu_show_history() {
    let dir = TestTempDir::new();
    let root = dir.path();
    let tracked = root.join("tracked.rs");
    let untracked = root.join("untracked.txt");
    let ext_dir = TestTempDir::new();
    let external = ext_dir.path().join("outside.txt");

    let _ws = init_configured_repo(root);
    std::fs::write(&tracked, "fn t() {}\n").unwrap();
    let _c1 = commit_all(root, "initial tracked");
    std::fs::write(&untracked, "never committed\n").unwrap();
    std::fs::write(&external, "outside repo\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(root.to_path_buf(), true);

    // 1. Untracked in-repo file opens History tab with clean empty state.
    app.open_file_at(&untracked, None, None);
    app.execute_action(&ctx, ActionId::GitShowHistory);
    let untrack_id = active_history_tab_id(&app);
    {
        let tab = app.panels.git_log_pane.history_tab(untrack_id).unwrap();
        assert_eq!(tab.rel_path, "untracked.txt");
        assert!(tab.entries.is_empty());
        assert!(tab.error.is_none());
    }
    let out_empty = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(find_text_rect(&out_empty, "No Git commits found for 'untracked.txt'.").is_some());

    // 2. Untitled buffer sets clean status message without adding a History tab.
    let count_before = app.panels.git_log_pane.history_tabs.len();
    app.execute_action(&ctx, ActionId::NewFile);
    app.execute_action(&ctx, ActionId::GitShowHistory);
    assert_eq!(
        app.runtime.status_msg,
        "Save the file inside a Git repository to view its history"
    );
    assert_eq!(app.panels.git_log_pane.history_tabs.len(), count_before);

    // 3. Outside-repo file sets clean status message without adding a History tab.
    app.open_file_at(&external, None, None);
    app.execute_action(&ctx, ActionId::GitShowHistory);
    assert_eq!(
        app.runtime.status_msg,
        "Path is outside the active Git repository"
    );
    assert_eq!(app.panels.git_log_pane.history_tabs.len(), count_before);

    // 4. Top Menu: Git -> Current File -> Show History on `tracked.rs`.
    app.open_file_at(&tracked, None, None);
    let out_bar = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let git_top =
        find_text_rect_where(&out_bar, "Git", |r| r.max.y < 40.0).expect("Top menu bar Git item");
    let out_git_menu = send_click(&ctx, &mut app, git_top.center(), 1400.0, 900.0);
    let cur_file_pos = find_text_rect(&out_git_menu, "Current File")
        .expect("Current File submenu inside Git menu")
        .center();
    let mut r_hover = make_raw(1400.0, 900.0);
    r_hover.events.push(Event::PointerMoved(cur_file_pos));
    let out_sub1 = run_frame(&ctx, &mut app, r_hover);
    let out_sub = if find_text_rect(&out_sub1, "Show History").is_some() {
        out_sub1
    } else {
        run_frame(&ctx, &mut app, make_raw(1400.0, 900.0))
    };
    assert!(click_in(&ctx, &mut app, &out_sub, "Show History", 1400.0, 900.0).is_some());

    let tracked_id = active_history_tab_id(&app);
    assert_ne!(tracked_id, untrack_id);
    let tab = app.panels.git_log_pane.history_tab(tracked_id).unwrap();
    assert_eq!(tab.rel_path, "tracked.rs");
    assert_eq!(tab.entries.len(), 1);
}
