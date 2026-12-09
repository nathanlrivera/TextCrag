use super::harness::*;
use crate::app::*;
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crag_core::{ActionId, FileEncoding, IndentStyle, LineEnding};
use crag_vcs::PartialCommitFile;
use egui::Pos2;
use std::time::{Duration, Instant};

#[test]
fn background_workers_async_syntax_and_git_end_to_end() {
    let ctx = make_ctx();
    let (dir, main_rs, _lib_rs, _ws) = make_git_project();

    let mut app = TextCragApp::new(None, None, None, true);
    assert!(app.workers.is_sync_mode());
    app.workers.set_sync_mode(false);
    assert!(!app.workers.is_sync_mode());

    // Open project in async mode — refresh_git_state runs off the UI thread.
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();

    // First frame registers egui::Context for repaint wakeups and schedules async syntax + gutter hunks.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        app.workers.wait_until_idle(Duration::from_secs(20)),
        "background workers should complete initial jobs within timeout"
    );

    // Next frame drains results into syntax_cache, vcs_statuses, commit_pane, git_log_pane, etc.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let expected_ver = app.workspace.vfs.get(main_bid).unwrap().version;
    let snap = app
        .syntax
        .syntax_cache
        .get(&main_bid)
        .expect("async syntax worker should populate syntax_cache");
    assert_eq!(snap.buffer_version, expected_ver);
    assert_eq!(snap.language, LanguageId::Rust);
    assert!(
        !snap.folds.is_empty(),
        "parsed Rust buffer should include fold ranges"
    );
    assert!(
        app.vcs.cached_branch.is_some(),
        "async Git refresh should populate cached_branch"
    );
    assert!(
        !app.panels.git_log_pane.rows.is_empty(),
        "async Git refresh should populate commit graph rows"
    );
    assert!(
        !app.modals.branches_popup.branches.is_empty(),
        "async Git refresh should populate branches list"
    );

    // Rapid consecutive buffer edits should coalesce and leave only the latest version in syntax_cache
    // and compute updated gutter hunks off-thread.
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        buf_prepend(b, "// edit 1\n");
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        buf_prepend(b, "// edit 2\n");
    }
    let final_ver = app.workspace.vfs.get(main_bid).unwrap().version;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    let latest_snap = app.syntax.syntax_cache.get(&main_bid).unwrap();
    assert_eq!(latest_snap.buffer_version, final_ver);
    let (hunk_ver, hunks) = app
        .vcs
        .gutter_hunk_cache
        .get(&main_bid)
        .expect("async gutter hunk job should populate gutter_hunk_cache");
    assert_eq!(*hunk_ver, final_ver);
    assert!(
        !hunks.is_empty(),
        "prepended edits against HEAD should produce gutter hunks"
    );

    // Async Git blame, push preview, stash list, commit files, and branch poll
    app.execute_action(&ctx, ActionId::GitShowBlame);
    app.execute_action(&ctx, ActionId::GitPush);
    app.execute_action(&ctx, ActionId::GitUnstashChanges);
    app.request_git_branch_poll();
    if let Some(oid) = app.panels.git_log_pane.rows.first().map(|r| r.oid.clone()) {
        app.request_commit_files(oid);
    }
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    assert!(
        !app.vcs.blame_cache.is_empty(),
        "async blame worker should populate blame_cache"
    );
    assert!(
        !app.modals.push_dialog.branch.is_empty(),
        "async push preview should populate branch"
    );
    assert!(
        !app.panels.git_log_pane.selected_commit_files.is_empty(),
        "async commit files job should populate selected_commit_files"
    );

    // Generation guard: closing the project bumps git_repo_gen and prevents any stale
    // Git refresh from repopulating cached_branch or vcs_statuses.
    app.refresh_git_state();
    app.execute_action(&ctx, ActionId::CloseProject);
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(
        app.vcs.cached_branch.is_none(),
        "stale Git refresh from closed project must be discarded"
    );
    assert!(app.vcs.vcs_statuses.is_empty());
    assert!(app.vcs.blame_cache.is_empty());
}

#[test]
fn large_file_guards_and_incremental_treesitter_worker_edits_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let ws = GitWorkspace::init_repo(dir.path()).unwrap();
    let git_cfg_path = dir.path().join(".git").join("config");
    let mut git_cfg = std::fs::read_to_string(&git_cfg_path).unwrap();
    git_cfg.push_str(
        "\n[user]\n\tname = Crag Tester\n\temail = tester@textcrag.local\n[commit]\n\tgpgsign = false\n[core]\n\tautocrlf = false\n",
    );
    std::fs::write(&git_cfg_path, git_cfg).unwrap();
    let big_rs = dir.path().join("big.rs");
    std::fs::write(&big_rs, "fn original() {\n    let x = 1;\n}\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "big.rs".into(),
            selected_hunks: None,
        }],
        "init big.rs",
        false,
    )
    .unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&big_rs, Some(0), Some(0));
    let big_bid = app.active_buffer_id().unwrap();

    // 1. Large-file guards: when `is_large_file == true`, both `ensure_syntax_fresh` and
    //    `ensure_gutter_hunks_fresh` skip full-file parsing & Git diffing.
    if let Some(b) = app.workspace.vfs.get_mut(big_bid) {
        let mut cs = CaretSet::single(0);
        b.replace_all_text("fn modified() {\n    let y = 99;\n}\n", &mut cs);
        b.is_large_file = true;
    }
    app.syntax.syntax_cache.remove(&big_bid);
    app.vcs.gutter_hunk_cache.remove(&big_bid);
    app.ensure_syntax_fresh(big_bid);
    app.ensure_gutter_hunks_fresh(big_bid);

    let big_snap = app
        .syntax
        .syntax_cache
        .get(&big_bid)
        .expect("large-file empty snap");
    assert!(
        big_snap.ast_ranges.is_empty() && big_snap.lines.iter().all(|s| s.is_empty()),
        "ensure_syntax_fresh must store empty snapshot on large files"
    );
    let (_, big_hunks) = app
        .vcs
        .gutter_hunk_cache
        .get(&big_bid)
        .expect("large-file empty hunks");
    assert!(
        big_hunks.is_empty(),
        "ensure_gutter_hunks_fresh must skip Git diff on large files"
    );

    // 2. Incremental Tree-sitter through `BackgroundWorkers` across edit + undo + redo
    let inc_bid = app
        .workspace
        .vfs
        .new_untitled("inc.rs", "fn compute(v: i32) -> i32 {\n    v + 1\n}\n");
    app.open_buffer_in_active_group(inc_bid);
    app.ensure_syntax_fresh(inc_bid);
    let initial_lines = app.syntax.syntax_cache.get(&inc_bid).unwrap().lines.clone();

    let insert_at = app.workspace.vfs.get(inc_bid).unwrap().rope.byte_to_char(
        app.workspace
            .vfs
            .get(inc_bid)
            .unwrap()
            .text()
            .find("v + 1")
            .unwrap(),
    );
    let mut carets = CaretSet::single(insert_at);
    app.workspace
        .vfs
        .get_mut(inc_bid)
        .unwrap()
        .apply_transaction(
            vec![crag_core::TextEdit {
                start: insert_at,
                removed: String::new(),
                inserted: "let bonus = 10;\n    ".into(),
            }],
            carets.clone(),
            carets.clone(),
            crag_core::UndoGroupKind::Atomic,
        );
    app.ensure_syntax_fresh(inc_bid);
    let after_edit = app.syntax.syntax_cache.get(&inc_bid).unwrap().clone();
    let fresh_edit = crag_syntax::analyze_document(
        LanguageId::Rust,
        &app.workspace.vfs.get(inc_bid).unwrap().text(),
        app.workspace.vfs.get(inc_bid).unwrap().version,
    );
    assert_eq!(after_edit.lines, fresh_edit.lines);
    assert_eq!(after_edit.folds, fresh_edit.folds);
    assert!(
        after_edit.ast_ranges.is_empty(),
        "incremental Tree-sitter snapshots should serve AST ranges on demand instead of eagerly flattening all nodes"
    );
    let buf_text = app.workspace.vfs.get(inc_bid).unwrap().text();
    let bonus_byte = buf_text.find("bonus").unwrap();
    let on_demand = app
        .workers
        .tree_cache_arc()
        .lock()
        .enclosing_ast_ranges(
            inc_bid,
            LanguageId::Rust,
            app.workspace.vfs.get(inc_bid).unwrap().version,
            bonus_byte..(bonus_byte + 5),
        )
        .unwrap();
    assert!(!on_demand.is_empty());

    // Undo restores identical syntax spans
    assert!(app
        .workspace
        .vfs
        .get_mut(inc_bid)
        .unwrap()
        .undo(&mut carets));
    app.ensure_syntax_fresh(inc_bid);
    assert_eq!(
        app.syntax.syntax_cache.get(&inc_bid).unwrap().lines,
        initial_lines
    );

    // Redo reapplies identical syntax spans
    assert!(app
        .workspace
        .vfs
        .get_mut(inc_bid)
        .unwrap()
        .redo(&mut carets));
    app.ensure_syntax_fresh(inc_bid);
    assert_eq!(
        app.syntax.syntax_cache.get(&inc_bid).unwrap().lines,
        fresh_edit.lines
    );
}

#[test]
fn frame_status_bar_all_controls_and_async_workers_full_job_coalescing() {
    let ctx = make_ctx();
    let (dir, main_rs, _lib_rs, _ws) = make_git_project();
    let cfg = AppConfig {
        window_maximized: true,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.panels.open_left_tw = None;
    app.panels.open_bottom_tw = None;
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();

    // 1. Startup settle frame when OS reports maximized == Some(false) emits Maximized(true)
    let mut raw_unmax = make_raw(1400.0, 900.0);
    raw_unmax
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .maximized = Some(false);
    let out_unmax = run_frame(&ctx, &mut app, raw_unmax);
    assert!(out_unmax.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&egui::ViewportCommand::Maximized(true)));
    app.runtime.startup_window_settle_frames = 0;

    // 2. Status bar interactive controls (`frame.rs:417-466`)
    let w = 1400.0;
    let h = 900.0;
    let click_sb = |ctx: &egui::Context, app: &mut TextCragApp, label: &str| -> egui::FullOutput {
        let _ = run_frame(ctx, app, make_raw(w, h));
        let out = run_frame(ctx, app, make_raw(w, h));
        let r = find_text_rect_where(&out, label, |rect| rect.min.y > h - 38.0)
            .unwrap_or_else(|| panic!("expected '{label}' in status bar"));
        send_click(ctx, app, r.center(), w, h)
    };

    // Language override -> Python, then back to Auto-Detect
    let lang_menu = click_sb(&ctx, &mut app, "Rust");
    assert!(click_in(&ctx, &mut app, &lang_menu, "Python", w, h).is_some());
    assert_eq!(
        app.workspace
            .vfs
            .get(main_bid)
            .unwrap()
            .language_override
            .as_deref(),
        Some("Python")
    );
    assert_eq!(app.runtime.status_msg, "Syntax language set to Python");

    let lang_menu2 = click_sb(&ctx, &mut app, "Python");
    assert!(click_in(&ctx, &mut app, &lang_menu2, "Auto-Detect", w, h).is_some());
    assert!(app
        .workspace
        .vfs
        .get(main_bid)
        .unwrap()
        .language_override
        .is_none());
    assert_eq!(app.runtime.status_msg, "Syntax language set to Auto-Detect");

    // Line Ending pill -> CRLF
    let le_menu = click_sb(&ctx, &mut app, "LF");
    assert!(click_in(&ctx, &mut app, &le_menu, "CRLF", w, h).is_some());
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().line_ending,
        LineEnding::CrLf
    );

    // Encoding pill -> Convert to UTF-8 BOM, then Reload as UTF-8
    let enc_menu = click_sb(&ctx, &mut app, "UTF-8");
    assert!(click_in(&ctx, &mut app, &enc_menu, "Convert to UTF-8 BOM", w, h).is_some());
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().encoding,
        FileEncoding::Utf8Bom
    );

    let enc_menu2 = click_sb(&ctx, &mut app, "UTF-8 BOM");
    assert!(click_in(&ctx, &mut app, &enc_menu2, "Reload as UTF-8", w, h).is_some());
    assert!(
        matches!(
            app.modals.pending_encoding_action,
            Some(PendingEncodingAction::ReloadDirty {
                encoding: FileEncoding::Utf8,
                ..
            })
        ),
        "reloading dirty buffer after encoding conversion must prompt before discarding"
    );
    assert!(click_label(&ctx, &mut app, "Reload & Discard", w, h));
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().encoding,
        FileEncoding::Utf8
    );

    // Indentation pill -> 2 spaces
    let ind_menu = click_sb(&ctx, &mut app, "4 spaces");
    assert!(click_in(&ctx, &mut app, &ind_menu, "2 spaces", w, h).is_some());
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().indent_style,
        IndentStyle::Spaces(2)
    );

    // Status bar icon buttons: Pull, Push, and Read-Only Lock
    let pal = ThemePalette::for_theme(app.cfg.theme, app.cfg.ui_font_size);
    let _ = run_frame(&ctx, &mut app, make_raw(w, h));
    let sb_out = run_frame(&ctx, &mut app, make_raw(w, h));
    let git_r = find_text_rect_where(&sb_out, "Git:", |rect| rect.min.y > h - 38.0)
        .expect("Git branch pill in status bar");
    let pill_h = (pal.m.status_bar_h - 6.0).max(20.0);
    let pill_pad = (6.0 * pal.m.scale).round();
    let sep_w = (10.0 * pal.m.scale).round();
    let ic_btn_w = pill_h + 2.0;
    let git_ic_sz = (pal.m.icon_sz - 2.0).max(13.0);

    let pull_pos = Pos2::new(
        git_r.max.x + pill_pad + 2.0 + ic_btn_w * 0.5,
        git_r.center().y,
    );
    let push_pos = Pos2::new(pull_pos.x + ic_btn_w + 2.0, git_r.center().y);
    let git_pill_left = git_r.min.x - 5.0 - git_ic_sz - pill_pad;
    let lock_pos = Pos2::new(
        git_pill_left - 2.0 - sep_w - 2.0 - ic_btn_w * 0.5,
        git_r.center().y,
    );

    let _ = send_click(&ctx, &mut app, pull_pos, w, h);
    assert!(
        app.modals.update_dialog.open,
        "Pull button must open UpdateProjectDialog"
    );
    app.modals.update_dialog.open = false;

    let _ = send_click(&ctx, &mut app, push_pos, w, h);
    assert!(
        app.modals.push_dialog.open,
        "Push button must open PushDialog"
    );
    app.modals.push_dialog.open = false;

    assert!(!app.workspace.vfs.get(main_bid).unwrap().read_only);
    let _ = send_click(&ctx, &mut app, lock_pos, w, h);
    assert!(
        app.workspace.vfs.get(main_bid).unwrap().read_only,
        "Lock icon must toggle buffer read_only"
    );
    app.workspace.vfs.get_mut(main_bid).unwrap().read_only = false;

    // 3. Top File menu: Clear List, File Encoding, Line Separators (`frame.rs:322-340`)
    app.cfg.add_recent_project(dir.path().to_path_buf());
    let base_f1 = run_frame(&ctx, &mut app, make_raw(w, h));
    let f_menu = click_in(&ctx, &mut app, &base_f1, "File", w, h).expect("File menu");
    if let Some(rec_sub) = hover_in(&ctx, &mut app, &f_menu, "Open Recent", w, h) {
        let _ = click_in(&ctx, &mut app, &rec_sub, "Clear List", w, h);
    }
    assert!(app.cfg.recent_projects.is_empty());

    let base_f2 = run_frame(&ctx, &mut app, make_raw(w, h));
    let f_menu2 =
        click_in(&ctx, &mut app, &base_f2, "File", w, h).expect("File menu for Line Separators");
    if let Some(fp_sub) = hover_in(&ctx, &mut app, &f_menu2, "File Properties", w, h) {
        if let Some(le_sub) = hover_in(&ctx, &mut app, &fp_sub, "Line Separators", w, h) {
            let _ = click_in(&ctx, &mut app, &le_sub, "CR", w, h);
        }
    }
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().line_ending,
        LineEnding::Cr
    );

    let base_f3 = run_frame(&ctx, &mut app, make_raw(w, h));
    let f_menu3 =
        click_in(&ctx, &mut app, &base_f3, "File", w, h).expect("File menu for File Encoding");
    if let Some(fp_sub) = hover_in(&ctx, &mut app, &f_menu3, "File Properties", w, h) {
        if let Some(enc_sub) = hover_in(&ctx, &mut app, &fp_sub, "File Encoding", w, h) {
            let _ = click_in(&ctx, &mut app, &enc_sub, "UTF-16 LE", w, h);
        }
    }
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().encoding,
        FileEncoding::Utf16Le
    );

    // 4. Async BackgroundWorkers: all job kinds coalesced + head_diff_paths refresh + set_sync_mode(true)
    app.workers.set_sync_mode(false);
    // Open a working-tree git_head diff tab so RefreshState populates head_diff_paths & staged_map
    let head_main = app
        .vcs
        .git
        .as_ref()
        .unwrap()
        .head_file_content(&main_rs)
        .unwrap();
    let did_wt = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some(format!("git_head:{}", main_rs.display())),
        tab_title: "Diff: main.rs".into(),
        tooltip: "Git Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: &head_main,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "src/main.rs".into(),
            text: &head_main,
            editable: true,
        },
        target_right_path: Some(main_rs.clone()),
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did_wt) {
        d.is_working_tree_git_diff = true;
    }

    // Queue same-version language override change to exercise coalesce_syntax_batch same-version reset
    app.syntax.syntax_cache.remove(&main_bid);
    app.request_syntax_refresh(main_bid);
    app.workspace
        .vfs
        .get_mut(main_bid)
        .unwrap()
        .language_override = Some("Python".into());
    app.workers.clear_syntax_pending(main_bid);
    app.request_syntax_refresh(main_bid);

    // Queue PollBranch alone first, then wait, then queue FilterGraph, CommitFiles, PushPreview, StashList, Fetch, Pull, Push
    app.request_git_branch_poll();
    assert!(app.workers.is_branch_poll_in_flight() || !app.workers.is_busy());
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    app.refresh_git_state();
    app.request_git_log_filter();
    app.request_git_fetch();
    app.request_git_pull(false);
    app.request_git_push();
    app.request_stash_list();
    app.request_gutter_hunks_refresh(main_bid);
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    // Cached HEAD hit on subsequent gutter hunk refresh in async mode
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        buf_prepend(b, "// second async edit\n");
    }
    app.request_gutter_hunks_refresh(main_bid);
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(!app
        .vcs
        .gutter_hunk_cache
        .get(&main_bid)
        .unwrap()
        .1
        .is_empty());

    // Transition back to sync mode (`workers.rs:699-706`) drops worker handles & clears pending sets
    app.workers.set_sync_mode(true);
    assert!(app.workers.is_sync_mode());
    assert!(!app.workers.is_busy());
    assert!(!app.workers.is_git_refresh_in_flight());
    assert!(!app.workers.is_branch_poll_in_flight());
    assert!(!app
        .workers
        .is_blame_pending(&main_rs, app.workers.git_refresh_gen(), 0));
}

#[test]
fn idle_external_changes_and_filtered_follow_tail_schedule_repaints() {
    let ctx = crate::theme::test_egui_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let clean_f = tmp.path().join("clean.txt");
    let dirty_f = tmp.path().join("dirty.txt");
    let log_f = tmp.path().join("app.log");
    std::fs::write(&clean_f, "clean_v1\n").unwrap();
    std::fs::write(&dirty_f, "dirty_base\n").unwrap();
    std::fs::write(&log_f, "INFO boot\nERROR initial\n").unwrap();

    let cfg = AppConfig {
        auto_save_on_focus_loss: false,
        auto_save_idle_enabled: false,
        keymap_onboarded: true,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(tmp.path().to_path_buf(), true);

    app.open_file_at(&clean_f, None, None);
    let clean_bid = app.active_buffer_id().unwrap();
    app.open_file_at(&dirty_f, None, None);
    let dirty_bid = app.active_buffer_id().unwrap();
    if let Some(b) = app.workspace.vfs.get_mut(dirty_bid) {
        let mut cs = CaretSet::single(0);
        let _ = crag_core::edit_ops::insert_text(b, &mut cs, "local_", false);
    }
    app.open_file_at(&log_f, None, None);
    let log_bid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(log_bid).unwrap().follow_tail = true;
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.log_filter.opts.query = "ERROR".into();
    }

    // Idle frame with Follow Tail active must schedule a timely repaint (<= 300ms)
    let out_idle = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let delay = out_idle
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map_or(Duration::MAX, |v| v.repaint_delay);
    assert!(
        delay <= Duration::from_millis(300),
        "Follow Tail active frame must schedule an idle repaint, got {delay:?}"
    );

    // Simulate external process edits while TextCrag is idle (zero keyboard/pointer events)
    std::fs::write(&clean_f, "clean_v2_reloaded\n").unwrap();
    std::fs::write(&dirty_f, "dirty_external_disk\n").unwrap();
    std::fs::write(
        &log_f,
        "INFO boot\nERROR initial\nINFO noise\nERROR appended_while_idle\n",
    )
    .unwrap();

    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(1);
    let out_after = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut painted_texts = Vec::new();
    for s in &out_after.shapes {
        collect_text_rects(&s.shape, &mut painted_texts);
    }

    assert_eq!(
        app.workspace.vfs.get(clean_bid).unwrap().text(),
        "clean_v2_reloaded\n"
    );
    assert_eq!(app.workspace.vfs.conflicts().len(), 1);
    assert_eq!(app.workspace.vfs.conflicts()[0].buffer_id, dirty_bid);
    assert!(
        painted_texts
            .iter()
            .any(|(t, _)| t.contains("File changed on disk:")),
        "conflict banner must render on idle tick for dirty externally modified file"
    );
    let log_tab = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap();
    assert_eq!(log_tab.view.log_filter.match_count, 2);
    assert_eq!(
        log_tab.view.log_filter.visible_lines.as_deref(),
        Some(&vec![1usize, 3usize])
    );
    assert!(
        painted_texts
            .iter()
            .any(|(t, _)| t.contains("ERROR appended_while_idle")),
        "matching appended log line must appear in filtered Follow Tail view while idle"
    );
}

#[test]
fn unchanged_repaint_skips_language_detection_on_long_multichunk_first_line() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    // Extensionless file with a >32 KiB first line that spans multiple rope chunks so any
    // unnecessary language detection on repaint would copy the entire first line.
    let file = tmp.path().join("extensionless_long_first_line");
    let mut body = String::with_capacity(40 * 1024);
    body.push_str("#!/usr/bin/env python3 # ");
    body.push_str(&"x".repeat(32 * 1024));
    body.push('\n');
    {
        use std::fmt::Write as _;
        for i in 0..120 {
            let _ = writeln!(body, "value_{i} = {i}");
        }
    }
    std::fs::write(&file, &body).unwrap();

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
    app.open_file_at(&file, None, None);
    let bid = app.active_buffer_id().unwrap();
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .rope
            .line(0)
            .as_str()
            .is_none(),
        "test fixture first line must span multiple rope chunks"
    );

    // Scroll first line far off-screen and open lexical Find so both request_syntax_refresh
    // and ensure_syntax_fresh execute on every repaint.
    let lh = editor_line_height(&app.cfg);
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.scroll_to_line(90, lh);
        tab.view.find_bar.open = true;
        tab.view.find_bar.opts.query = "value_95".into();
        tab.view.find_bar.opts.context_filter = crag_search::LexicalContextFilter::ExceptComments;
    }

    // Warm frame populates syntax_cache + syntax_lang_cache
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(
        app.syntax.syntax_cache.get(&bid).unwrap().language,
        LanguageId::Python
    );

    // Repeated repaints of the unchanged buffer must not invoke language detection or read line 0
    let detect_after_warm = app.syntax.detect_buffer_language_calls.get();
    let tab_line0_after_warm = crate::widgets::tabs_and_splits::tab_bar_line0_detect_calls();
    for _ in 0..10 {
        let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    }
    assert_eq!(
        app.syntax.detect_buffer_language_calls.get(),
        detect_after_warm,
        "unchanged repaints must skip detect_buffer_language completely"
    );
    assert_eq!(
        crate::widgets::tabs_and_splits::tab_bar_line0_detect_calls(),
        tab_line0_after_warm,
        "unchanged repaints must skip tab-bar first-line detection completely"
    );

    // 1. Explicit language switch still invalidates and refreshes syntax (same buffer version)
    let ver_before_switch = app.workspace.vfs.get(bid).unwrap().version;
    app.workspace.vfs.get_mut(bid).unwrap().language_override =
        Some(LanguageId::Rust.display_name().into());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().version,
        ver_before_switch
    );
    assert_eq!(
        app.syntax.syntax_cache.get(&bid).unwrap().language,
        LanguageId::Rust
    );
    let detect_after_override = app.syntax.detect_buffer_language_calls.get();
    assert!(detect_after_override > detect_after_warm);
    for _ in 0..5 {
        let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    }
    assert_eq!(
        app.syntax.detect_buffer_language_calls.get(),
        detect_after_override
    );

    // Switching back to Auto-Detect restores Python detection
    app.workspace.vfs.get_mut(bid).unwrap().language_override = None;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(
        app.syntax.syntax_cache.get(&bid).unwrap().language,
        LanguageId::Python
    );

    // 2. Text change affecting shebang detection invalidates and updates language
    {
        let buf = app.workspace.vfs.get_mut(bid).unwrap();
        assert!(buf.apply_transaction(
            vec![crag_core::TextEdit {
                start: 15,
                removed: "python3".into(),
                inserted: "bash".into(),
            }],
            CaretSet::single(15),
            CaretSet::single(19),
            crag_core::UndoGroupKind::Typing,
        ));
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(
        app.syntax.syntax_cache.get(&bid).unwrap().language,
        LanguageId::Bash
    );

    // 3. Path change affecting extension detection invalidates and updates language (same version)
    let ver_before_rename = app.workspace.vfs.get(bid).unwrap().version;
    app.workspace.vfs.get_mut(bid).unwrap().path = Some(tmp.path().join("renamed_script.rs"));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().version,
        ver_before_rename
    );
    assert_eq!(
        app.syntax.syntax_cache.get(&bid).unwrap().language,
        LanguageId::Rust
    );

    // 4. Held pending parse across repeated full frames (tab bar + status bar + editor):
    //    zero additional first-line detection calls after the initial detection on open.
    app.workers.set_hold_syntax_jobs(true);
    let pending_path = tmp.path().join("extensionless_pending_check");
    std::fs::write(&pending_path, &body).unwrap();
    let detect_before_open = app.syntax.detect_buffer_language_calls.get();
    let tab_line0_before_open = crate::widgets::tabs_and_splits::tab_bar_line0_detect_calls();
    app.open_file_at(&pending_path, None, None);
    let pending_bid = app.active_buffer_id().unwrap();
    assert!(
        app.workspace
            .vfs
            .get(pending_bid)
            .unwrap()
            .rope
            .line(0)
            .as_str()
            .is_none(),
        "pending fixture first line must span multiple rope chunks"
    );
    assert!(
        !app.syntax.syntax_cache.contains_key(&pending_bid),
        "syntax snapshot must still be pending while held"
    );
    assert!(app
        .workers
        .is_syntax_pending_for(pending_bid, app.workspace.vfs.get(pending_bid).unwrap()));
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.scroll_to_line(90, lh);
    }
    let detect_after_open = app.syntax.detect_buffer_language_calls.get();
    assert_eq!(
        detect_after_open,
        detect_before_open + 1,
        "opening extensionless buffer must run exactly one initial detection"
    );
    assert_eq!(
        crate::widgets::tabs_and_splits::tab_bar_line0_detect_calls(),
        tab_line0_before_open
    );

    // Render 10 full frames while the parse stays held pending
    for _ in 0..10 {
        let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    }
    assert!(!app.syntax.syntax_cache.contains_key(&pending_bid));
    assert_eq!(
        app.syntax.detect_buffer_language_calls.get(),
        detect_after_open,
        "repeated full frames during a pending parse must not re-run detect_buffer_language"
    );
    assert_eq!(
        crate::widgets::tabs_and_splits::tab_bar_line0_detect_calls(),
        tab_line0_before_open,
        "tab bar must reuse cached language during a pending parse without reading line 0"
    );
    app.workers.set_hold_syntax_jobs(false);
}

#[test]
fn stale_syntax_result_rejected_after_inactive_tab_rename_and_preserves_newer_pending() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let py_path = tmp.path().join("module.py");
    let rs_path = tmp.path().join("module.rs");
    let other_path = tmp.path().join("other.txt");
    std::fs::write(&py_path, "// needle\nlet x = needle;\n").unwrap();
    std::fs::write(&other_path, "other buffer\n").unwrap();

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
    app.workers.set_hold_syntax_jobs(true);

    // Open `module.py` -> holds a Python syntax job pending
    app.open_file_at(&py_path, None, None);
    let mod_bid = app.active_buffer_id().unwrap();
    let initial_version = app.workspace.vfs.get(mod_bid).unwrap().version;
    let held_jobs = app.workers.take_held_syntax_jobs();
    assert_eq!(held_jobs.len(), 1);
    let py_job = held_jobs.into_iter().next().unwrap();
    assert_eq!(py_job.bid, mod_bid);
    assert_eq!(py_job.lang, LanguageId::Python);
    let old_py_res_1 = app.workers.execute_held_syntax_job(&py_job);
    let old_py_res_2 = app.workers.execute_held_syntax_job(&py_job);

    // Open a second tab so `module.py` is inactive
    app.open_file_at(&other_path, None, None);
    let other_bid = app.active_buffer_id().unwrap();
    assert_ne!(other_bid, mod_bid);
    let _ = app.workers.take_held_syntax_jobs();

    // Rename inactive `module.py` -> `module.rs` without editing buffer text or version
    std::fs::rename(&py_path, &rs_path).unwrap();
    app.workspace.vfs.rename_path(&py_path, &rs_path);
    assert_eq!(
        app.workspace.vfs.get(mod_bid).unwrap().version,
        initial_version
    );
    assert_eq!(
        app.workspace.vfs.get(mod_bid).unwrap().title,
        "module.rs",
        "VFS rename_path must update inactive tab metadata"
    );

    // Deliver the delayed pre-rename Python result -> must be rejected and NOT cached
    app.workers.enqueue_syntax_result_for_test(old_py_res_1);
    app.drain_background_results();
    assert!(
        !app.syntax.syntax_cache.contains_key(&mod_bid),
        "stale pre-rename Python result must be rejected before updating syntax_cache"
    );

    // Activate renamed `module.rs` tab while jobs stay held -> submits a newer Rust request
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        g.active_index = g
            .tabs
            .iter()
            .position(|t| t.buffer_id() == Some(mod_bid))
            .unwrap();
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let rs_jobs = app.workers.take_held_syntax_jobs();
    assert_eq!(rs_jobs.len(), 1);
    let rs_job = rs_jobs.into_iter().next().unwrap();
    assert_eq!(rs_job.bid, mod_bid);
    assert_eq!(rs_job.lang, LanguageId::Rust);
    assert!(rs_job.request_gen > py_job.request_gen);

    // Another late pre-rename Python result must be rejected AND keep the newer Rust job pending
    app.workers.enqueue_syntax_result_for_test(old_py_res_2);
    app.drain_background_results();
    assert!(!app.syntax.syntax_cache.contains_key(&mod_bid));
    assert!(
        app.workers
            .is_syntax_pending_for(mod_bid, app.workspace.vfs.get(mod_bid).unwrap()),
        "stale result must not clear a newer pending syntax request"
    );

    // Deliver the newer Rust result -> tab uses Rust with zero text edits
    let rs_res = app.workers.execute_held_syntax_job(&rs_job);
    app.workers.enqueue_syntax_result_for_test(rs_res);
    app.workers.set_hold_syntax_jobs(false);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(
        app.workspace.vfs.get(mod_bid).unwrap().version,
        initial_version
    );
    assert_eq!(
        app.syntax.syntax_cache.get(&mod_bid).unwrap().language,
        LanguageId::Rust
    );
}

#[test]
fn untracked_file_blame_none_is_cached_without_reforking() {
    let ctx = make_ctx();
    let (dir, _main_rs, _lib_rs, _ws) = make_git_project();
    let extra = dir.path().join("src").join("untracked_extra.rs");
    std::fs::write(&extra, "fn untracked() {}\n").unwrap();
    let canon_extra = crag_core::canonicalize_loose(&extra);

    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&extra, None, None);
    let bid = app.active_buffer_id().unwrap();
    let ver = app.workspace.vfs.get(bid).unwrap().version;
    app.workers.set_sync_mode(false);
    app.execute_action(&ctx, ActionId::GitShowBlame);

    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    // Wait for initial frame's async syntax/gutter jobs for extra.rs to settle as well.
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    let refresh_gen = app.workers.git_refresh_gen();
    assert_eq!(
        app.vcs.blame_versions.get(&canon_extra),
        Some(&(refresh_gen, ver))
    );
    assert!(!app.vcs.blame_cache.contains_key(&canon_extra));

    // Subsequent frames & direct blame requests must hit negative cache without spawning a job.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    app.request_blame_file(extra);
    assert!(!app.workers.is_blame_pending(&canon_extra, refresh_gen, ver));
    assert!(!app.workers.is_busy());
}
