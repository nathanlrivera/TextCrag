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
fn manual_save_reports_deferred_status_for_incomplete_follow_tail_bytes() {
    use std::io::Write;

    let tmp = tempfile::tempdir().unwrap();
    let log_path = tmp.path().join("app_tail_split.log");
    std::fs::write(&log_path, "price: ").unwrap();

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            ensure_final_newline: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app.open_file_at(&log_path, None, None);
    let bid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(bid).unwrap().follow_tail = true;
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "DRAFT ");

    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        f.write_all(&[0xE2, 0x82]).unwrap();
    }

    assert!(!app.save_buffer_by_id(bid));
    assert!(
        app.runtime.status_msg.contains("Save deferred"),
        "manual save must explain why it is waiting, got: {}",
        app.runtime.status_msg
    );
    assert_eq!(std::fs::read(&log_path).unwrap(), b"price: \xE2\x82");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert!(!app.workspace.vfs.has_conflict(bid));

    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        f.write_all(&[0xAC]).unwrap();
    }
    assert!(app.save_buffer_by_id(bid));
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(
        std::fs::read_to_string(&log_path).unwrap(),
        "DRAFT price: €"
    );
}

#[test]
fn async_follow_tail_bounds_in_flight_jobs_and_rejects_stale_results() {
    use std::io::Write;

    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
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
    app.workers.set_sync_mode(false);
    app.workers.set_hold_tail_jobs(true);

    let mut bids = Vec::new();
    let mut paths = Vec::new();
    for i in 0..10 {
        let p = tmp.path().join(format!("tail_{i}.log"));
        std::fs::write(&p, format!("init_{i}\n")).unwrap();
        app.open_file_at(&p, None, None);
        let bid = app.active_buffer_id().unwrap();
        app.workspace.vfs.get_mut(bid).unwrap().follow_tail = true;
        bids.push(bid);
        paths.push(p);
    }
    let _ = app.workers.take_held_syntax_jobs();

    // Force FS poll interval elapsed and run multiple frames while jobs are held.
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let held_1 = app.workers.take_held_tail_jobs();
    assert_eq!(
        held_1.len(),
        8,
        "in-flight tail jobs must be bounded to MAX_IN_FLIGHT_TAIL_JOBS (8)"
    );
    assert_eq!(app.workers.pending_tail_count(), 8);

    // Next frame must NOT enqueue duplicates or exceed the cap while all 8 are pending.
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.take_held_tail_jobs().is_empty());
    assert_eq!(app.workers.pending_tail_count(), 8);

    // Complete held batch (NoChange) so pending drops to 0.
    for job in held_1 {
        let res = BackgroundWorkers::execute_held_tail_job(job);
        app.workers.enqueue_tail_result_for_test(res);
    }
    app.drain_background_results();
    assert_eq!(app.workers.pending_tail_count(), 0);

    // Round-robin fairness: next poll advances to cover the remaining buffers (including buffers 8 and 9).
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let held_2 = app.workers.take_held_tail_jobs();
    assert_eq!(held_2.len(), 8);
    let held_2_bids: HashSet<_> = held_2.iter().map(|j| j.bid).collect();
    assert!(held_2_bids.contains(&bids[8]));
    assert!(held_2_bids.contains(&bids[9]));
    for job in held_2 {
        let res = BackgroundWorkers::execute_held_tail_job(job);
        app.workers.enqueue_tail_result_for_test(res);
    }
    app.drain_background_results();

    // Stale result rejection: append to buffer 0, hold its job, then disable follow_tail
    // (or bump generation via clear_tail_pending) before result returns.
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&paths[0])
            .unwrap();
        f.write_all(b"SHOULD_BE_REJECTED\n").unwrap();
    }
    let req = app
        .workspace
        .vfs
        .get_mut(bids[0])
        .unwrap()
        .prepare_tail_poll()
        .unwrap();
    app.request_tail_poll(bids[0], req);
    let held_stale = app.workers.take_held_tail_jobs();
    assert_eq!(held_stale.len(), 1);
    app.workspace.vfs.get_mut(bids[0]).unwrap().follow_tail = false;
    app.workers.clear_tail_pending(bids[0]);
    for job in held_stale {
        let res = BackgroundWorkers::execute_held_tail_job(job);
        app.workers.enqueue_tail_result_for_test(res);
    }
    app.drain_background_results();
    assert_eq!(
        app.workspace.vfs.get(bids[0]).unwrap().text(),
        "init_0\n",
        "stale tail result must not modify buffer after follow_tail/generation changed"
    );

    // Real background TailWorkerHandle end-to-end (no hold, async mode):
    // append, incomplete UTF-8 deferral + completion, truncation, rotation, and dirty prefix conflict.
    app.workers.set_hold_tail_jobs(false);
    for &b in &bids[1..] {
        app.workspace.vfs.get_mut(b).unwrap().follow_tail = false;
    }
    let target_bid = bids[0];
    let target_path = &paths[0];
    app.workspace.vfs.get_mut(target_bid).unwrap().follow_tail = true;

    let run_tail_cycle = |app: &mut TextCragApp| {
        app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
        let _ = run_frame(&ctx, app, make_raw(1200.0, 800.0));
        assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
        app.drain_background_results();
    };

    // (a) Complete the previous append
    run_tail_cycle(&mut app);
    assert_eq!(
        app.workspace.vfs.get(target_bid).unwrap().text(),
        "init_0\nSHOULD_BE_REJECTED\n"
    );

    // (b) Incomplete UTF-8 deferral then completion without synchronous reload conflict
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(target_path)
            .unwrap();
        f.write_all(&[0xE2, 0x82]).unwrap();
    }
    run_tail_cycle(&mut app);
    assert!(app
        .workspace
        .vfs
        .get(target_bid)
        .unwrap()
        .has_pending_tail_bytes());
    assert!(!app.workspace.vfs.has_conflict(target_bid));
    assert!(!app
        .workspace
        .vfs
        .get(target_bid)
        .unwrap()
        .text()
        .contains('\u{FFFD}'));
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(target_path)
            .unwrap();
        f.write_all(&[0xAC, b'\n']).unwrap();
    }
    run_tail_cycle(&mut app);
    assert!(!app
        .workspace
        .vfs
        .get(target_bid)
        .unwrap()
        .has_pending_tail_bytes());
    assert!(app
        .workspace
        .vfs
        .get(target_bid)
        .unwrap()
        .text()
        .ends_with("€\n"));

    // (c) Truncation reloads clean buffer
    std::fs::write(target_path, "truncated\n").unwrap();
    run_tail_cycle(&mut app);
    assert_eq!(
        app.workspace.vfs.get(target_bid).unwrap().text(),
        "truncated\n"
    );

    // (d) Rotation (same length, different content) reloads clean buffer
    std::fs::write(target_path, "rotated_x\n").unwrap();
    run_tail_cycle(&mut app);
    assert_eq!(
        app.workspace.vfs.get(target_bid).unwrap().text(),
        "rotated_x\n"
    );

    // (e) Dirty buffer + external prefix change surfaces conflict via background worker
    buf_prepend(app.workspace.vfs.get_mut(target_bid).unwrap(), "DRAFT ");
    std::fs::write(target_path, "EXTERNAL_!\n").unwrap();
    run_tail_cycle(&mut app);
    assert!(app.workspace.vfs.get(target_bid).unwrap().is_dirty());
    assert!(
        app.workspace.vfs.has_conflict(target_bid),
        "dirty Follow Tail prefix rewrite must surface external conflict"
    );
}

#[test]
fn follow_tail_watcher_notification_verifies_same_length_restored_mtime_rewrite_even_when_busy() {
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    };

    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let log_path = tmp.path().join("same_len_mtime.log");
    let init_content = "ALPHA_0001\n";
    let rewritten_content = "OMEGA_9999\n";
    let rewritten_dirty = "DELTA_7777\n";
    assert_eq!(init_content.len(), rewritten_content.len());
    assert_eq!(init_content.len(), rewritten_dirty.len());
    std::fs::write(&log_path, init_content).unwrap();
    let orig_mtime = std::fs::metadata(&log_path).unwrap().modified().unwrap();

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
    app.workers.set_sync_mode(false);
    app.open_file_at(&log_path, None, None);
    let bid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(bid).unwrap().follow_tail = true;

    let ui_tid = std::thread::current().id();
    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let force_verify_off_thread_hits = Arc::new(AtomicUsize::new(0));
    let block_first = Arc::new(AtomicBool::new(true));

    let gate_bg = Arc::clone(&gate);
    let hits_bg = Arc::clone(&force_verify_off_thread_hits);
    let block_first_bg = Arc::clone(&block_first);
    app.workers.set_tail_exec_hook(Some(Arc::new(move |job| {
        assert_ne!(
            std::thread::current().id(),
            ui_tid,
            "Follow Tail verification must run off the UI thread"
        );
        if job.request.force_verify {
            hits_bg.fetch_add(1, Ordering::AcqRel);
        }
        if block_first_bg.swap(false, Ordering::AcqRel) {
            let (lock, cv) = &*gate_bg;
            let mut st = lock.lock().unwrap();
            st.0 = true; // entered
            cv.notify_all();
            while !st.1 {
                st = cv.wait(st).unwrap();
            }
        }
    })));

    // Start Job #1 (ordinary poll) so the background worker is actively busy.
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !st.0 {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for tail worker to start");
            let (g, _) = cv.wait_timeout(st, rem).unwrap();
            st = g;
        }
    }

    // Rewrite with exact same length and restore exact original mtime, then emit watcher event
    // WHILE the worker is busy in Job #1.
    std::fs::write(&log_path, rewritten_content).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&log_path)
        .unwrap()
        .set_modified(orig_mtime)
        .unwrap();
    let meta = std::fs::metadata(&log_path).unwrap();
    assert_eq!(meta.len(), init_content.len() as u64);
    assert_eq!(meta.modified().unwrap(), orig_mtime);

    app.workspace.vfs.notify_fs_path_changed(log_path.clone());
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));

    // Watcher notification must be retained across the busy worker without reading synchronously on UI thread.
    assert!(app.workspace.vfs.get(bid).unwrap().needs_tail_verify());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), init_content);

    // Unblock Job #1, then run frames so the queued force-verify Job #2 executes off-thread.
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap();
        st.1 = true;
        cv.notify_all();
    }
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    // Frame 1 drains Job #1 and immediately submits Job #2 (force_verify = true).
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    assert!(
        force_verify_off_thread_hits.load(Ordering::Acquire) >= 1,
        "watcher notification must trigger an off-thread force_verify tail job"
    );
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        rewritten_content,
        "same-length rewrite with restored mtime must become visible via watcher notification"
    );
    assert!(!app.workspace.vfs.get(bid).unwrap().needs_tail_verify());

    // Dirty buffer + same-length restored-mtime rewrite + watcher event surfaces conflict off-thread.
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "LOCAL ");
    std::fs::write(&log_path, rewritten_dirty).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&log_path)
        .unwrap()
        .set_modified(orig_mtime)
        .unwrap();
    app.workspace.vfs.notify_fs_path_changed(log_path);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(app.workspace.vfs.has_conflict(bid));
    assert_eq!(
        app.workspace.vfs.conflict_for(bid).unwrap().disk_text,
        rewritten_dirty
    );
    assert!(app
        .workspace
        .vfs
        .get(bid)
        .unwrap()
        .text()
        .starts_with("LOCAL "));
}

#[test]
fn follow_tail_toolbar_toggle_off_and_on_rejects_held_stale_result() {
    use std::io::Write;

    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let log_path = tmp.path().join("toolbar_toggle.log");
    std::fs::write(&log_path, "line0\n").unwrap();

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
    app.workers.set_sync_mode(false);
    app.workers.set_hold_tail_jobs(true);
    app.open_file_at(&log_path, None, None);
    let bid = app.active_buffer_id().unwrap();

    // Enable Follow Tail via View action, append on disk, and hold the worker result.
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    assert!(app.workspace.vfs.get(bid).unwrap().follow_tail);
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        f.write_all(b"STALE_APPEND\n").unwrap();
    }
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let held = app.workers.take_held_tail_jobs();
    assert_eq!(held.len(), 1);
    let old_result = BackgroundWorkers::execute_held_tail_job(held.into_iter().next().unwrap());

    // Turn Follow Tail OFF through the editor log-viewer toolbar button.
    let out_on = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let btn_off_rect =
        find_text_rect(&out_on, "Follow Tail: ON").expect("Follow Tail: ON toolbar button");
    let _ = send_click(&ctx, &mut app, btn_off_rect.center(), 1200.0, 800.0);
    assert!(!app.workspace.vfs.get(bid).unwrap().follow_tail);
    assert_eq!(app.runtime.status_msg, "Follow Log Tail: OFF");

    // Turn Follow Tail BACK ON through the toolbar button.
    let out_off = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let btn_on_rect =
        find_text_rect(&out_off, "Follow Tail: OFF").expect("Follow Tail: OFF toolbar button");
    let _ = send_click(&ctx, &mut app, btn_on_rect.center(), 1200.0, 800.0);
    assert!(app.workspace.vfs.get(bid).unwrap().follow_tail);
    assert_eq!(app.runtime.status_msg, "Follow Log Tail: ON");

    // Deliver the pre-toggle result and verify it is rejected.
    app.workers.enqueue_tail_result_for_test(old_result);
    app.drain_background_results();
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        "line0\n",
        "stale tail result from before toolbar toggle OFF->ON must be rejected"
    );
}

#[test]
fn follow_tail_bounds_actual_outstanding_work_under_repeated_toggle_and_eviction() {
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    };

    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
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
    app.workers.set_sync_mode(false);

    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let block_next = Arc::new(AtomicBool::new(true));
    let executed_count = Arc::new(AtomicUsize::new(0));

    let gate_bg = Arc::clone(&gate);
    let block_next_bg = Arc::clone(&block_next);
    let executed_bg = Arc::clone(&executed_count);
    app.workers.set_tail_exec_hook(Some(Arc::new(move |_| {
        executed_bg.fetch_add(1, Ordering::AcqRel);
        if block_next_bg.swap(false, Ordering::AcqRel) {
            let (lock, cv) = &*gate_bg;
            let mut st = lock.lock().unwrap();
            st.0 = true;
            cv.notify_all();
            while !st.1 {
                st = cv.wait(st).unwrap();
            }
        }
    })));

    // Part A: Repeated toggling while the worker is busy in Job #1 must bound actual outstanding work.
    let toggle_path = tmp.path().join("toggle_busy.log");
    std::fs::write(&toggle_path, "seed\n").unwrap();
    app.open_file_at(&toggle_path, None, None);
    let toggle_bid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(toggle_bid).unwrap().follow_tail = true;

    let req0 = app
        .workspace
        .vfs
        .get_mut(toggle_bid)
        .unwrap()
        .prepare_tail_poll()
        .unwrap();
    app.request_tail_poll(toggle_bid, req0);

    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !st.0 {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for busy tail worker");
            let (g, _) = cv.wait_timeout(st, rem).unwrap();
            st = g;
        }
    }

    let mut max_observed_outstanding = 0usize;
    let mut rejected_submissions = 0usize;
    for _ in 0..20 {
        app.execute_action(&ctx, ActionId::ToggleFollowTail); // OFF (invalidates pending slot)
        app.execute_action(&ctx, ActionId::ToggleFollowTail); // ON
        if app.workers.can_submit_tail(toggle_bid) {
            let req = app
                .workspace
                .vfs
                .get_mut(toggle_bid)
                .unwrap()
                .prepare_tail_poll()
                .unwrap();
            app.request_tail_poll(toggle_bid, req);
        } else {
            rejected_submissions += 1;
        }
        let cur = app.workers.outstanding_tail_jobs();
        max_observed_outstanding = max_observed_outstanding.max(cur);
        assert!(
            cur <= 8,
            "actual queued+running tail work must never exceed MAX_IN_FLIGHT_TAIL_JOBS (8), got {cur}"
        );
    }
    assert_eq!(max_observed_outstanding, 8);
    assert!(
        rejected_submissions >= 12,
        "repeated toggling while busy must stop enqueuing once 8 actual jobs are outstanding"
    );

    // Release Job #1 and wait for worker to drain & skip cancelled intermediate jobs.
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap();
        st.1 = true;
        cv.notify_all();
    }
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert_eq!(app.workers.outstanding_tail_jobs(), 0);
    let executed_after_toggle = executed_count.load(Ordering::Acquire);
    assert!(
        executed_after_toggle <= 2,
        "cancelled queued jobs must be skipped on the worker (executed {executed_after_toggle})"
    );

    // Part B: Repeated buffer eviction while the worker is busy must also bound actual outstanding work.
    {
        let (lock, _) = &*gate;
        let mut st = lock.lock().unwrap();
        st.0 = false;
        st.1 = false;
    }
    block_next.store(true, Ordering::Release);
    executed_count.store(0, Ordering::Release);

    let first_evict = tmp.path().join("evict_0.log");
    std::fs::write(&first_evict, "e0\n").unwrap();
    app.open_file_at(&first_evict, None, None);
    let b0 = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(b0).unwrap().follow_tail = true;
    let req_e0 = app
        .workspace
        .vfs
        .get_mut(b0)
        .unwrap()
        .prepare_tail_poll()
        .unwrap();
    app.request_tail_poll(b0, req_e0);
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !st.0 {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(
                !rem.is_zero(),
                "timed out waiting for busy tail worker (part B)"
            );
            let (g, _) = cv.wait_timeout(st, rem).unwrap();
            st = g;
        }
    }
    app.evict_buffer_and_caches(b0);
    assert_eq!(
        app.workers.outstanding_tail_jobs(),
        1,
        "evicting a buffer with a running job must keep counting that running job"
    );

    let mut evict_rejected = 0usize;
    for i in 1..=15 {
        let p = tmp.path().join(format!("evict_{i}.log"));
        std::fs::write(&p, format!("e{i}\n")).unwrap();
        let bid = app.workspace.vfs.open_file(&p).unwrap();
        app.workspace.vfs.get_mut(bid).unwrap().follow_tail = true;
        if app.workers.can_submit_tail(bid) {
            let req = app
                .workspace
                .vfs
                .get_mut(bid)
                .unwrap()
                .prepare_tail_poll()
                .unwrap();
            app.request_tail_poll(bid, req);
        } else {
            evict_rejected += 1;
        }
        assert!(app.workers.outstanding_tail_jobs() <= 8);
        app.evict_buffer_and_caches(bid);
        assert!(app.workers.outstanding_tail_jobs() <= 8);
    }
    assert!(
        evict_rejected >= 8,
        "eviction churn while busy must stay bounded to 8 actual outstanding jobs"
    );

    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap();
        st.1 = true;
        cv.notify_all();
    }
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert_eq!(app.workers.outstanding_tail_jobs(), 0);
    assert_eq!(
        executed_count.load(Ordering::Acquire),
        1,
        "queued jobs for already-evicted buffers must be cancelled before executing"
    );
}

#[test]
fn follow_tail_idle_and_focus_loss_autosave_defer_and_verify_off_ui_thread() {
    use std::io::Write;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let ui_tid = std::thread::current().id();
    let bg_verify_count = Arc::new(AtomicUsize::new(0));
    let bg_verify_count_hook = Arc::clone(&bg_verify_count);

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            auto_save_idle_enabled: true,
            auto_save_idle_secs: 1,
            auto_save_on_focus_loss: true,
            ensure_final_newline: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app.workers.set_sync_mode(false);
    app.workers.set_tail_exec_hook(Some(Arc::new(move |_| {
        assert_ne!(
            std::thread::current().id(),
            ui_tid,
            "Follow Tail verification for autosave must run off the UI thread"
        );
        bg_verify_count_hook.fetch_add(1, Ordering::AcqRel);
    })));

    // 1. Concurrent append during IDLE autosave: defers on UI thread, verifies off-thread, then saves both.
    let idle_log = tmp.path().join("idle_append.log");
    std::fs::write(&idle_log, "base\n").unwrap();
    app.open_file_at(&idle_log, None, None);
    let idle_bid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(idle_bid).unwrap().follow_tail = true;
    buf_prepend(app.workspace.vfs.get_mut(idle_bid).unwrap(), "IDLE_DRAFT\n");
    app.workspace.vfs.get_mut(idle_bid).unwrap().last_edit_time =
        Some(Instant::now() - Duration::from_secs(10));

    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&idle_log)
            .unwrap();
        f.write_all(b"CONCURRENT_IDLE\n").unwrap();
    }

    // Hold tail jobs briefly on the UI frame to prove idle autosave deferred without synchronous poll_tail_append.
    app.workers.set_hold_tail_jobs(true);
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workspace.vfs.get(idle_bid).unwrap().is_dirty());
    assert_eq!(
        std::fs::read_to_string(&idle_log).unwrap(),
        "base\nCONCURRENT_IDLE\n",
        "idle autosave must defer without overwriting concurrent append"
    );
    assert_eq!(
        app.workspace.vfs.get(idle_bid).unwrap().text(),
        "IDLE_DRAFT\nbase\n",
        "UI autosave path must not synchronously absorb tail append"
    );
    let held_idle = app.workers.take_held_tail_jobs();
    assert_eq!(held_idle.len(), 1);
    for job in held_idle {
        let res = BackgroundWorkers::execute_held_tail_job(job);
        app.workers.enqueue_tail_result_for_test(res);
    }
    app.drain_background_results();
    assert!(!app.workspace.vfs.get(idle_bid).unwrap().is_dirty());
    assert_eq!(
        std::fs::read_to_string(&idle_log).unwrap(),
        "IDLE_DRAFT\nbase\nCONCURRENT_IDLE\n"
    );

    // 2. Concurrent append during FOCUS-LOSS autosave (with real background worker thread).
    app.workers.set_hold_tail_jobs(false);
    app.cfg.auto_save_idle_enabled = false;
    buf_prepend(
        app.workspace.vfs.get_mut(idle_bid).unwrap(),
        "FOCUS_DRAFT\n",
    );
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&idle_log)
            .unwrap();
        f.write_all(b"CONCURRENT_FOCUS\n").unwrap();
    }

    let mut unfocused_raw = make_raw(1200.0, 800.0);
    unfocused_raw.focused = false;
    app.runtime.was_focused = false;
    app.runtime.focus_lost_since = Some(Instant::now() - Duration::from_secs(1));
    let _ = run_frame(&ctx, &mut app, unfocused_raw);
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(bg_verify_count.load(Ordering::Acquire) >= 1);
    assert!(!app.workspace.vfs.get(idle_bid).unwrap().is_dirty());
    assert_eq!(
        std::fs::read_to_string(&idle_log).unwrap(),
        "FOCUS_DRAFT\nIDLE_DRAFT\nbase\nCONCURRENT_IDLE\nCONCURRENT_FOCUS\n"
    );

    // 3. Incomplete multibyte UTF-8 sequence stays deferred across focus-loss/idle autosave until completed.
    app.cfg.auto_save_idle_enabled = true;
    let split_log = tmp.path().join("split_autosave.log");
    std::fs::write(&split_log, "price: ").unwrap();
    app.open_file_at(&split_log, None, None);
    let split_bid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(split_bid).unwrap().follow_tail = true;
    buf_prepend(app.workspace.vfs.get_mut(split_bid).unwrap(), "DRAFT ");
    app.workspace.vfs.get_mut(split_bid).unwrap().last_edit_time =
        Some(Instant::now() - Duration::from_secs(10));

    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&split_log)
            .unwrap();
        f.write_all(&[0xE2, 0x82]).unwrap();
    }
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    assert!(app
        .workspace
        .vfs
        .get(split_bid)
        .unwrap()
        .has_pending_tail_bytes());
    assert!(app.workspace.vfs.get(split_bid).unwrap().is_dirty());
    assert!(!app.workspace.vfs.has_conflict(split_bid));
    assert_eq!(std::fs::read(&split_log).unwrap(), b"price: \xE2\x82");

    // Complete '€' (0xAC) -> next poll finishes the character and completes the deferred autosave.
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&split_log)
            .unwrap();
        f.write_all(&[0xAC]).unwrap();
    }
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    assert!(!app.workspace.vfs.get(split_bid).unwrap().is_dirty());
    assert!(!app
        .workspace
        .vfs
        .get(split_bid)
        .unwrap()
        .has_pending_tail_bytes());
    assert_eq!(
        std::fs::read_to_string(&split_log).unwrap(),
        "DRAFT price: €"
    );

    // 4. External prefix edit + append preserves conflict detection off the UI thread.
    buf_prepend(app.workspace.vfs.get_mut(split_bid).unwrap(), "EDIT2 ");
    app.workspace.vfs.get_mut(split_bid).unwrap().last_edit_time =
        Some(Instant::now() - Duration::from_secs(10));
    std::fs::write(&split_log, "EXTERNAL_PREFIX_REWRITE\nEXTRA\n").unwrap();
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    assert!(app.workspace.vfs.has_conflict(split_bid));
    assert!(app.workspace.vfs.get(split_bid).unwrap().is_dirty());
    assert_eq!(
        std::fs::read_to_string(&split_log).unwrap(),
        "EXTERNAL_PREFIX_REWRITE\nEXTRA\n"
    );
}

#[test]
fn follow_tail_discarded_reload_surfaces_conflict_and_preserves_draft_on_same_size_mtime_rewrite() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let init_content = "ALPHA_0001\n";
    let rewritten_content = "OMEGA_9999\n";
    assert_eq!(init_content.len(), rewritten_content.len());

    // 1. Clean tailed buffer rewritten at same length & mtime -> worker result held ->
    //    user edits buffer -> delivering held RotatedReload preserves draft and surfaces conflict.
    let log_path = tmp.path().join("discarded_reload_dirty.log");
    std::fs::write(&log_path, init_content).unwrap();
    let orig_mtime = std::fs::metadata(&log_path).unwrap().modified().unwrap();

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            auto_save_idle_enabled: false,
            auto_save_on_focus_loss: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app.workers.set_sync_mode(false);
    app.workers.set_hold_tail_jobs(true);
    app.open_file_at(&log_path, None, None);
    let bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    assert!(app.workspace.vfs.get(bid).unwrap().follow_tail);

    std::fs::write(&log_path, rewritten_content).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&log_path)
        .unwrap()
        .set_modified(orig_mtime)
        .unwrap();
    let meta = std::fs::metadata(&log_path).unwrap();
    assert_eq!(meta.len(), init_content.len() as u64);
    assert_eq!(meta.modified().unwrap(), orig_mtime);

    app.workspace.vfs.notify_fs_path_changed(log_path.clone());
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let held = app.workers.take_held_tail_jobs();
    assert_eq!(held.len(), 1);
    assert!(held[0].request.force_verify);
    assert!(!held[0].request.was_dirty);
    let held_result = BackgroundWorkers::execute_held_tail_job(held.into_iter().next().unwrap());
    assert!(matches!(
        held_result.outcome,
        crag_core::TailPollOutcome::RotatedReload { .. }
    ));

    // User edits buffer before the worker result arrives.
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "USER_DRAFT\n");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Deliver the held RotatedReload through the normal frame pipeline.
    app.workers.enqueue_tail_result_for_test(held_result);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));

    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        format!("USER_DRAFT\n{init_content}"),
        "user draft must survive when RotatedReload arrives after editing"
    );
    assert!(
        app.workspace.vfs.has_conflict(bid),
        "external same-size same-mtime rewrite must surface a conflict instead of being lost"
    );
    assert_eq!(
        app.workspace.vfs.conflict_for(bid).unwrap().disk_text,
        rewritten_content
    );
    assert!(
        !app.workspace.vfs.get(bid).unwrap().needs_tail_verify(),
        "conflict surfaced from worker result must not spin verification"
    );

    // 2. Round-trip line ending back to clean before RotatedReload arrives: saved_version
    //    changes so the reload is discarded, keeping watcher verification pending for the next poll.
    let clean_log = tmp.path().join("discarded_reload_clean_version.log");
    std::fs::write(&clean_log, init_content).unwrap();
    let clean_mtime = std::fs::metadata(&clean_log).unwrap().modified().unwrap();
    app.open_file_at(&clean_log, None, None);
    let clean_bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);

    std::fs::write(&clean_log, rewritten_content).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&clean_log)
        .unwrap()
        .set_modified(clean_mtime)
        .unwrap();
    app.workspace.vfs.notify_fs_path_changed(clean_log.clone());
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let held_clean = app.workers.take_held_tail_jobs();
    assert_eq!(held_clean.len(), 1);
    let clean_result =
        BackgroundWorkers::execute_held_tail_job(held_clean.into_iter().next().unwrap());

    {
        let buf = app.workspace.vfs.get_mut(clean_bid).unwrap();
        buf.set_line_ending(LineEnding::CrLf);
        buf.set_line_ending(LineEnding::Lf);
        assert!(!buf.is_dirty());
    }

    app.workers.enqueue_tail_result_for_test(clean_result);
    app.drain_background_results();
    assert_eq!(
        app.workspace.vfs.get(clean_bid).unwrap().text(),
        init_content,
        "stale RotatedReload must be discarded when baseline saved_version changed"
    );
    assert!(
        app.workspace
            .vfs
            .get(clean_bid)
            .unwrap()
            .needs_tail_verify(),
        "discarded reload on clean version-changed buffer must keep watcher verification pending"
    );

    app.workers.set_hold_tail_jobs(false);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert_eq!(
        app.workspace.vfs.get(clean_bid).unwrap().text(),
        rewritten_content
    );
    assert!(!app
        .workspace
        .vfs
        .get(clean_bid)
        .unwrap()
        .needs_tail_verify());

    // 3. Direct buffer-level verification: apply_tail_poll_outcome itself must NOT acknowledge
    //    the watcher epoch when discarding RotatedReload for a dirty buffer.
    let direct_log = tmp.path().join("discarded_reload_direct.log");
    std::fs::write(&direct_log, init_content).unwrap();
    let direct_mtime = std::fs::metadata(&direct_log).unwrap().modified().unwrap();
    let mut direct_buf = TextBuffer::from_file(BufferId(999), &direct_log).unwrap();
    direct_buf.follow_tail = true;
    std::fs::write(&direct_log, rewritten_content).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&direct_log)
        .unwrap()
        .set_modified(direct_mtime)
        .unwrap();
    direct_buf.mark_tail_verify_needed();
    let req = direct_buf.prepare_tail_poll().unwrap();
    let outcome = crag_core::execute_tail_poll(&req);
    assert!(matches!(
        outcome,
        crag_core::TailPollOutcome::RotatedReload { .. }
    ));
    buf_prepend(&mut direct_buf, "DIRECT_DRAFT\n");
    assert!(!direct_buf.apply_tail_poll_outcome(&req, outcome));
    assert_eq!(direct_buf.text(), format!("DIRECT_DRAFT\n{init_content}"));
    assert!(
        direct_buf.needs_tail_verify(),
        "apply_tail_poll_outcome must leave watcher verification pending when discarding a dirty reload"
    );
}

#[test]
fn follow_tail_deleted_dirty_file_stops_autosave_retry_loop_and_recovers_on_reappear() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let ui_tid = std::thread::current().id();
    let bg_jobs = Arc::new(AtomicUsize::new(0));
    let bg_jobs_hook = Arc::clone(&bg_jobs);

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            auto_save_idle_enabled: true,
            auto_save_idle_secs: 1,
            auto_save_on_focus_loss: true,
            ensure_final_newline: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app.workers.set_sync_mode(false);
    app.workers.set_tail_exec_hook(Some(Arc::new(move |_| {
        assert_ne!(std::thread::current().id(), ui_tid);
        bg_jobs_hook.fetch_add(1, Ordering::AcqRel);
    })));

    let log_path = tmp.path().join("ephemeral_tail.log");
    std::fs::write(&log_path, "orig\n").unwrap();
    app.open_file_at(&log_path, None, None);
    let bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "DRAFT\n");
    app.workspace.vfs.get_mut(bid).unwrap().last_edit_time =
        Some(Instant::now() - Duration::from_secs(10));

    // Delete the file while dirty, then trigger idle autosave.
    std::fs::remove_file(&log_path).unwrap();
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    assert!(app.workspace.vfs.get(bid).unwrap().is_tail_disk_missing());
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "DRAFT\norig\n");
    assert!(
        app.runtime.status_msg.contains("ephemeral_tail.log")
            && app.runtime.status_msg.to_lowercase().contains("deleted")
            && app.runtime.status_msg.contains("Save As")
            && !app.runtime.status_msg.contains("Ctrl+S"),
        "missing tailed file must guide recovery to Save As (not Ctrl+S), got: {}",
        app.runtime.status_msg
    );
    assert!(app.runtime.deferred_tail_autosave.is_empty());
    assert!(!app.workspace.vfs.get(bid).unwrap().needs_tail_verify());

    // Checked Save (Ctrl+S) rejects a missing destination and preserves the draft in memory.
    app.execute_action(&ctx, ActionId::Save);
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "DRAFT\norig\n");
    assert!(!log_path.exists());

    // Repeated frames with idle & focus-loss autosave firing must NOT loop or enqueue new jobs.
    let jobs_after_delete = bg_jobs.load(Ordering::Acquire);
    for _ in 0..5 {
        app.runtime.last_fs_poll = Instant::now();
        app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
        let mut raw = make_raw(1200.0, 800.0);
        raw.focused = false;
        app.runtime.was_focused = false;
        app.runtime.focus_lost_since = Some(Instant::now() - Duration::from_secs(1));
        let _ = run_frame(&ctx, &mut app, raw);
        assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
        app.drain_background_results();
    }
    assert_eq!(
        bg_jobs.load(Ordering::Acquire),
        jobs_after_delete,
        "deleted dirty tailed file must stop retrying autosave across repeated frames"
    );
    assert!(app.runtime.deferred_tail_autosave.is_empty());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "DRAFT\norig\n");
    assert!(!log_path.exists());

    // Recovery A: file reappears with original prefix + append -> autosave recovers and writes draft.
    std::fs::write(&log_path, "orig\nREAPPEARED\n").unwrap();
    app.runtime.last_fs_poll = Instant::now();
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    assert!(!app.workspace.vfs.get(bid).unwrap().is_tail_disk_missing());
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(
        std::fs::read_to_string(&log_path).unwrap(),
        "DRAFT\norig\nREAPPEARED\n"
    );

    // Recovery B: delete again while dirty, then reappear with conflicting content -> surfaces conflict.
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "DRAFT2\n");
    app.workspace.vfs.get_mut(bid).unwrap().last_edit_time =
        Some(Instant::now() - Duration::from_secs(10));
    std::fs::remove_file(&log_path).unwrap();
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(app.workspace.vfs.get(bid).unwrap().is_tail_disk_missing());

    std::fs::write(&log_path, "REAPPEARED_CONFLICT\n").unwrap();
    app.runtime.last_fs_poll = Instant::now();
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    assert!(!app.workspace.vfs.get(bid).unwrap().is_tail_disk_missing());
    assert!(app.workspace.vfs.has_conflict(bid));
    assert_eq!(
        app.workspace.vfs.conflict_for(bid).unwrap().disk_text,
        "REAPPEARED_CONFLICT\n"
    );
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert!(app
        .workspace
        .vfs
        .get(bid)
        .unwrap()
        .text()
        .starts_with("DRAFT2\n"));

    // Unreadable file: explicit FileUnreadable stops autosave retry loop and recovers once readable.
    let locked_path = tmp.path().join("locked_tail.log");
    std::fs::write(&locked_path, "lock_base\n").unwrap();
    app.open_file_at(&locked_path, None, None);
    let locked_bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    buf_prepend(
        app.workspace.vfs.get_mut(locked_bid).unwrap(),
        "LOCK_DRAFT\n",
    );
    app.workspace
        .vfs
        .get_mut(locked_bid)
        .unwrap()
        .last_edit_time = Some(Instant::now() - Duration::from_secs(10));

    let unlock = lock_path_unreadable(&locked_path);
    app.workspace
        .vfs
        .notify_fs_path_changed(locked_path.clone());
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    assert!(app
        .workspace
        .vfs
        .get(locked_bid)
        .unwrap()
        .is_tail_disk_unreadable());
    assert!(app.workspace.vfs.get(locked_bid).unwrap().is_dirty());
    assert!(
        app.runtime.status_msg.contains("locked_tail.log"),
        "unreadable tailed file must report error, got: {}",
        app.runtime.status_msg
    );
    assert!(app.runtime.deferred_tail_autosave.is_empty());

    let jobs_after_lock = bg_jobs.load(Ordering::Acquire);
    for _ in 0..3 {
        app.runtime.last_fs_poll = Instant::now();
        app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
        let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
        assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
        app.drain_background_results();
    }
    assert_eq!(bg_jobs.load(Ordering::Acquire), jobs_after_lock);

    unlock();
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(!app
        .workspace
        .vfs
        .get(locked_bid)
        .unwrap()
        .is_tail_disk_unreadable());

    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(!app.workspace.vfs.get(locked_bid).unwrap().is_dirty());
    assert_eq!(
        std::fs::read_to_string(&locked_path).unwrap(),
        "LOCK_DRAFT\nlock_base\n"
    );

    // Recovery C: file deleted while clean -> marked missing without error -> user edits ->
    // idle autosave surfaces vfs/save.rs Save As guidance (not Ctrl+S), checked Save rejects
    // the missing destination, and Save As writes the preserved draft cleanly.
    let save_as_src = tmp.path().join("deleted_save_as_src.log");
    let save_as_dest = tmp.path().join("deleted_save_as_recovered.log");
    std::fs::write(&save_as_src, "recover_base\n").unwrap();
    app.open_file_at(&save_as_src, None, None);
    let sa_bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);

    std::fs::remove_file(&save_as_src).unwrap();
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(app
        .workspace
        .vfs
        .get(sa_bid)
        .unwrap()
        .is_tail_disk_missing());
    assert!(!app
        .workspace
        .vfs
        .get(sa_bid)
        .unwrap()
        .tail_disk_issue_reported());

    buf_prepend(
        app.workspace.vfs.get_mut(sa_bid).unwrap(),
        "RECOVERED_DRAFT\n",
    );
    app.workspace.vfs.get_mut(sa_bid).unwrap().last_edit_time =
        Some(Instant::now() - Duration::from_secs(10));
    app.runtime.status_msg.clear();
    app.runtime.last_fs_poll = Instant::now();
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(
        app.runtime.status_msg.contains("deleted_save_as_src.log")
            && app.runtime.status_msg.to_lowercase().contains("deleted")
            && app.runtime.status_msg.contains("Save As")
            && !app.runtime.status_msg.contains("Ctrl+S"),
        "vfs/save.rs missing-file error must point to Save As (not Ctrl+S), got: {}",
        app.runtime.status_msg
    );
    assert!(app.workspace.vfs.get(sa_bid).unwrap().is_dirty());
    assert!(app.runtime.deferred_tail_autosave.is_empty());

    // Checked Save must reject the missing destination without losing the draft.
    app.execute_action(&ctx, ActionId::Save);
    assert!(app.workspace.vfs.get(sa_bid).unwrap().is_dirty());
    assert!(!save_as_src.exists());
    assert_eq!(
        app.workspace.vfs.get(sa_bid).unwrap().text(),
        "RECOVERED_DRAFT\nrecover_base\n"
    );

    // Save As writes the preserved draft to the new path and clears missing/dirty state.
    app.runtime
        .dialog_path_queue
        .push_back(save_as_dest.clone());
    app.execute_action(&ctx, ActionId::SaveAs);
    assert!(!app.workspace.vfs.get(sa_bid).unwrap().is_dirty());
    assert!(!app
        .workspace
        .vfs
        .get(sa_bid)
        .unwrap()
        .is_tail_disk_missing());
    assert_eq!(
        std::fs::read_to_string(&save_as_dest).unwrap(),
        "RECOVERED_DRAFT\nrecover_base\n"
    );
}

#[test]
fn follow_tail_deferred_autosave_rechecks_policy_focus_and_idle_window_on_completion() {
    use std::io::Write;

    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();

    // Case A: Auto-Save disabled while verification is held -> must NOT write on completion.
    let path_a = tmp.path().join("recheck_disabled.log");
    std::fs::write(&path_a, "base\n").unwrap();
    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            auto_save_idle_enabled: true,
            auto_save_idle_secs: 5,
            auto_save_on_focus_loss: true,
            ensure_final_newline: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app.workers.set_sync_mode(false);
    app.workers.set_hold_tail_jobs(true);
    app.open_file_at(&path_a, None, None);
    let bid_a = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    buf_prepend(app.workspace.vfs.get_mut(bid_a).unwrap(), "DRAFT_A\n");
    app.workspace.vfs.get_mut(bid_a).unwrap().last_edit_time =
        Some(Instant::now() - Duration::from_secs(30));

    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path_a)
            .unwrap();
        f.write_all(b"EXT_A\n").unwrap();
    }
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let held_a = app.workers.take_held_tail_jobs();
    assert_eq!(held_a.len(), 1);
    assert!(app.runtime.deferred_tail_autosave.contains_key(&bid_a));

    // Disable Auto-Save via the normal toggle action before delivering the worker result.
    app.execute_action(&ctx, ActionId::ToggleAutoSave);
    assert!(!app.cfg.auto_save_idle_enabled && !app.cfg.auto_save_on_focus_loss);

    let res_a = BackgroundWorkers::execute_held_tail_job(held_a.into_iter().next().unwrap());
    app.workers.enqueue_tail_result_for_test(res_a);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));

    assert!(app.workspace.vfs.get(bid_a).unwrap().is_dirty());
    assert_eq!(
        app.workspace.vfs.get(bid_a).unwrap().text(),
        "DRAFT_A\nbase\nEXT_A\n"
    );
    assert_eq!(
        std::fs::read_to_string(&path_a).unwrap(),
        "base\nEXT_A\n",
        "deferred autosave must NOT write after Auto-Save is disabled"
    );

    // Case B: Focus returns before/on the frame focus-loss verification arrives -> must NOT write.
    app.cfg.auto_save_on_focus_loss = true;
    app.cfg.auto_save_idle_enabled = false;
    let path_b = tmp.path().join("recheck_focus.log");
    std::fs::write(&path_b, "base\n").unwrap();
    app.open_file_at(&path_b, None, None);
    let bid_b = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    buf_prepend(app.workspace.vfs.get_mut(bid_b).unwrap(), "DRAFT_B\n");
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path_b)
            .unwrap();
        f.write_all(b"EXT_B\n").unwrap();
    }

    let mut unfocused = make_raw(1200.0, 800.0);
    unfocused.focused = false;
    app.runtime.was_focused = false;
    app.runtime.focus_lost_since = Some(Instant::now() - Duration::from_secs(1));
    let _ = run_frame(&ctx, &mut app, unfocused);
    let held_b: Vec<_> = app
        .workers
        .take_held_tail_jobs()
        .into_iter()
        .filter(|j| j.bid == bid_b)
        .collect();
    assert_eq!(held_b.len(), 1);
    assert!(app
        .runtime
        .deferred_tail_autosave
        .get(&bid_b)
        .is_some_and(|p| p.focus_loss));

    // Deliver the result on a focused frame (focus returned!).
    let res_b = BackgroundWorkers::execute_held_tail_job(held_b.into_iter().next().unwrap());
    app.workers.enqueue_tail_result_for_test(res_b);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));

    assert!(app.workspace.vfs.get(bid_b).unwrap().is_dirty());
    assert_eq!(
        app.workspace.vfs.get(bid_b).unwrap().text(),
        "DRAFT_B\nbase\nEXT_B\n"
    );
    assert_eq!(
        std::fs::read_to_string(&path_b).unwrap(),
        "base\nEXT_B\n",
        "deferred focus-loss autosave must NOT write after focus returns"
    );

    // Case C: Newer edit made while idle verification is held -> must NOT write before idle window elapses.
    app.cfg.auto_save_on_focus_loss = false;
    app.cfg.auto_save_idle_enabled = true;
    app.cfg.auto_save_idle_secs = 60;
    let path_c = tmp.path().join("recheck_idle_window.log");
    std::fs::write(&path_c, "base\n").unwrap();
    app.open_file_at(&path_c, None, None);
    let bid_c = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    buf_prepend(app.workspace.vfs.get_mut(bid_c).unwrap(), "DRAFT_C\n");
    app.workspace.vfs.get_mut(bid_c).unwrap().last_edit_time =
        Some(Instant::now() - Duration::from_secs(120));
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path_c)
            .unwrap();
        f.write_all(b"EXT_C\n").unwrap();
    }

    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let held_c: Vec<_> = app
        .workers
        .take_held_tail_jobs()
        .into_iter()
        .filter(|j| j.bid == bid_c)
        .collect();
    assert_eq!(held_c.len(), 1);
    assert!(app
        .runtime
        .deferred_tail_autosave
        .get(&bid_c)
        .is_some_and(|p| p.idle));

    // User makes a newer edit while verification is in flight (resets last_edit_time to now).
    buf_prepend(app.workspace.vfs.get_mut(bid_c).unwrap(), "NEWER_");
    let res_c = BackgroundWorkers::execute_held_tail_job(held_c.into_iter().next().unwrap());
    app.workers.enqueue_tail_result_for_test(res_c);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));

    assert!(app.workspace.vfs.get(bid_c).unwrap().is_dirty());
    assert_eq!(
        app.workspace.vfs.get(bid_c).unwrap().text(),
        "NEWER_DRAFT_C\nbase\nEXT_C\n"
    );
    assert_eq!(
        std::fs::read_to_string(&path_c).unwrap(),
        "base\nEXT_C\n",
        "deferred idle autosave must NOT write before a newer edit has been idle long enough"
    );
}

#[test]
fn follow_tail_dismissed_conflict_verifies_off_render_thread_on_autosave() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let ui_tid = std::thread::current().id();
    let dismissed_bg_checks = Arc::new(AtomicUsize::new(0));
    let dismissed_bg_hook = Arc::clone(&dismissed_bg_checks);

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            auto_save_idle_enabled: true,
            auto_save_idle_secs: 1,
            auto_save_on_focus_loss: true,
            ensure_final_newline: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app.workers.set_sync_mode(false);
    app.workers.set_tail_exec_hook(Some(Arc::new(move |job| {
        assert_ne!(
            std::thread::current().id(),
            ui_tid,
            "dismissed conflict verification must run off the render thread"
        );
        if job.request.dismissed_conflict.is_some() {
            dismissed_bg_hook.fetch_add(1, Ordering::AcqRel);
        }
    })));

    let log_path = tmp.path().join("dismissed_tail.log");
    std::fs::write(&log_path, "base_v0\n").unwrap();
    app.open_file_at(&log_path, None, None);
    let bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "LOCAL_DRAFT\n");
    app.workspace.vfs.get_mut(bid).unwrap().last_edit_time =
        Some(Instant::now() - Duration::from_secs(10));

    // Trigger initial conflict (V1) via background worker and dismiss it via "Keep Memory".
    let orig_mtime = std::fs::metadata(&log_path).unwrap().modified().unwrap();
    std::fs::write(&log_path, "EXT_V1!\n").unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&log_path)
        .unwrap()
        .set_modified(orig_mtime + Duration::from_secs(2))
        .unwrap();
    let v1_mtime = std::fs::metadata(&log_path).unwrap().modified().unwrap();
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(app.workspace.vfs.has_conflict(bid));
    assert_eq!(
        app.workspace.vfs.conflict_for(bid).unwrap().disk_text,
        "EXT_V1!\n"
    );

    assert!(click_label(&ctx, &mut app, "Keep Memory", 1400.0, 900.0));
    assert!(!app.workspace.vfs.has_conflict(bid));
    assert!(app.workspace.vfs.has_dismissed_conflict(bid));

    // 1. Unchanged disk: idle & focus-loss autosave must verify off-thread and keep conflict dismissed.
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    let mut unfocused = make_raw(1400.0, 900.0);
    unfocused.focused = false;
    app.runtime.was_focused = false;
    app.runtime.focus_lost_since = Some(Instant::now() - Duration::from_secs(1));
    let _ = run_frame(&ctx, &mut app, unfocused);
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();

    assert!(
        dismissed_bg_checks.load(Ordering::Acquire) >= 2,
        "idle and focus-loss autosave must route dismissed-conflict checks through the worker"
    );
    assert!(!app.workspace.vfs.has_conflict(bid));
    assert!(app.workspace.vfs.has_dismissed_conflict(bid));
    assert_eq!(std::fs::read_to_string(&log_path).unwrap(), "EXT_V1!\n");
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        "LOCAL_DRAFT\nbase_v0\n"
    );

    // 2. Subsequent disk change (same length & restored mtime!): render thread must NOT hash
    //    synchronously during autosave; background worker detects change and surfaces fresh conflict.
    std::fs::write(&log_path, "EXT_V2!\n").unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&log_path)
        .unwrap()
        .set_modified(v1_mtime)
        .unwrap();

    app.workers.set_hold_tail_jobs(true);
    app.runtime.last_fs_poll = Instant::now();
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    assert!(
        !app.workspace.vfs.has_conflict(bid),
        "idle autosave must not hash dismissed tailed file synchronously on the render thread"
    );
    let held = app.workers.take_held_tail_jobs();
    assert_eq!(held.len(), 1);
    assert!(held[0].request.dismissed_conflict.is_some());
    assert!(held[0].request.force_verify);

    let res = BackgroundWorkers::execute_held_tail_job(held.into_iter().next().unwrap());
    app.workers.enqueue_tail_result_for_test(res);
    app.drain_background_results();

    assert!(
        app.workspace.vfs.has_conflict(bid),
        "subsequent disk change after Keep Memory must surface a fresh conflict via worker"
    );
    assert!(!app.workspace.vfs.has_dismissed_conflict(bid));
    assert_eq!(
        app.workspace.vfs.conflict_for(bid).unwrap().disk_text,
        "EXT_V2!\n"
    );
    assert_eq!(std::fs::read_to_string(&log_path).unwrap(), "EXT_V2!\n");
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        "LOCAL_DRAFT\nbase_v0\n"
    );
}

#[test]
fn follow_tail_stale_disk_issue_after_save_as_preserves_new_focus_loss_autosave() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            auto_save_idle_enabled: false,
            auto_save_on_focus_loss: true,
            ensure_final_newline: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app.workers.set_sync_mode(false);
    app.workers.set_hold_tail_jobs(true);

    // 1. App-level Save As flow: hold an old-path FileMissing failure, Save As to a new path
    //    (same BufferId), queue a new focus-loss autosave, deliver the old result, and verify
    //    the new focus-loss save still completes.
    let old_path = tmp.path().join("old_missing.log");
    let new_path = tmp.path().join("new_after_save_as.log");
    std::fs::write(&old_path, "old_base\n").unwrap();
    app.open_file_at(&old_path, None, None);
    let bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);

    std::fs::remove_file(&old_path).unwrap();
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let held_old = app.workers.take_held_tail_jobs();
    assert_eq!(held_old.len(), 1);
    let old_missing_res =
        BackgroundWorkers::execute_held_tail_job(held_old.into_iter().next().unwrap());
    assert!(matches!(
        old_missing_res.outcome,
        crag_core::TailPollOutcome::FileMissing { .. }
    ));

    // Save As keeps the same BufferId and switches the buffer to `new_path`.
    app.runtime.dialog_path_queue.push_back(new_path.clone());
    app.execute_action(&ctx, ActionId::SaveAs);
    assert_eq!(app.active_buffer_id(), Some(bid));
    assert_eq!(std::fs::read_to_string(&new_path).unwrap(), "old_base\n");

    // Edit the buffer on the new path and append a log line to `new_path` so focus-loss autosave
    // defers awaiting off-thread verification of the new destination.
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "NEW_FOCUS_DRAFT\n");
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&new_path)
            .unwrap();
        f.write_all(b"APPENDED_ON_NEW\n").unwrap();
    }
    app.runtime.status_msg.clear();
    let mut raw_unfocused = make_raw(1200.0, 800.0);
    raw_unfocused.focused = false;
    app.runtime.was_focused = false;
    app.runtime.focus_lost_since = Some(Instant::now() - Duration::from_secs(1));
    let _ = run_frame(&ctx, &mut app, raw_unfocused);
    assert!(
        app.runtime
            .deferred_tail_autosave
            .get(&bid)
            .is_some_and(|p| p.focus_loss),
        "focus-loss autosave for the new Save As path must be deferred"
    );
    let held_new = app.workers.take_held_tail_jobs();
    assert_eq!(held_new.len(), 1);
    assert!(
        crag_core::paths_resolve_to_same_file(&held_new[0].request.path, &new_path),
        "new verification job must target the Save As destination"
    );

    // Deliver the late old-path FileMissing failure; it must NOT cancel the new deferred save.
    app.workers.enqueue_tail_result_for_test(old_missing_res);
    app.drain_background_results();
    assert!(
        app.runtime
            .deferred_tail_autosave
            .get(&bid)
            .is_some_and(|p| p.focus_loss),
        "late old-path FileMissing must preserve deferred focus-loss autosave for the new path"
    );
    assert!(app
        .workspace
        .vfs
        .get(bid)
        .unwrap()
        .tail_disk_issue()
        .is_none());
    assert!(
        !app.runtime.status_msg.contains("old_missing.log"),
        "stale old-path failure must not surface an error after Save As, got: {}",
        app.runtime.status_msg
    );

    // Complete verification for the new path -> focus-loss autosave writes the draft to `new_path`.
    let new_res = BackgroundWorkers::execute_held_tail_job(held_new.into_iter().next().unwrap());
    app.workers.enqueue_tail_result_for_test(new_res);
    app.drain_background_results();
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert!(app.runtime.deferred_tail_autosave.is_empty());
    assert_eq!(
        std::fs::read_to_string(&new_path).unwrap(),
        "NEW_FOCUS_DRAFT\nold_base\nAPPENDED_ON_NEW\n"
    );
    app.execute_action(&ctx, ActionId::CloseTab);

    // 2. Direct buffer-mismatch guard in apply_tail_result (latest request_gen still equals old
    //    job's gen): test both FileMissing and FileUnreadable results arriving for an old path
    //    after Save As switched the same BufferId to a new path and queued a focus-loss autosave.
    for unreadable in [false, true] {
        let old_p = tmp.path().join(if unreadable {
            "old_gen_unreadable.log"
        } else {
            "old_gen_missing.log"
        });
        let new_p = tmp.path().join(if unreadable {
            "new_gen_unreadable.log"
        } else {
            "new_gen_missing.log"
        });
        std::fs::write(&old_p, "base_v0\n").unwrap();
        app.open_file_at(&old_p, None, None);
        let test_bid = app.active_buffer_id().unwrap();
        app.execute_action(&ctx, ActionId::ToggleFollowTail);

        let _unlock = if unreadable {
            let guard = lock_path_unreadable(&old_p);
            app.workspace.vfs.notify_fs_path_changed(old_p.clone());
            Some(guard)
        } else {
            std::fs::remove_file(&old_p).unwrap();
            app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(5);
            None
        };

        let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
        let held = app.workers.take_held_tail_jobs();
        assert_eq!(held.len(), 1);
        let old_job = held.into_iter().next().unwrap();
        let old_gen = old_job.request_gen;
        let old_res = BackgroundWorkers::execute_held_tail_job(old_job);
        if unreadable {
            assert!(matches!(
                old_res.outcome,
                crag_core::TailPollOutcome::FileUnreadable { .. }
            ));
        } else {
            assert!(matches!(
                old_res.outcome,
                crag_core::TailPollOutcome::FileMissing { .. }
            ));
        }

        // Perform VFS Save As without invalidating worker generation so `is_latest_tail_result`
        // remains true when `old_res` arrives, isolating `apply_tail_result`'s buffer validation.
        let mut carets = CaretSet::single(0);
        app.workspace
            .vfs
            .save_buffer_as(test_bid, new_p.clone(), &app.cfg, &mut carets)
            .unwrap();
        buf_prepend(
            app.workspace.vfs.get_mut(test_bid).unwrap(),
            "PRESERVED_FOCUS_SAVE\n",
        );
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&new_p)
                .unwrap();
            f.write_all(b"TAIL_ON_NEW\n").unwrap();
        }

        app.runtime.status_msg.clear();
        let mut raw_lost = make_raw(1200.0, 800.0);
        raw_lost.focused = false;
        app.runtime.was_focused = false;
        app.runtime.focus_lost_since = Some(Instant::now() - Duration::from_secs(1));
        let _ = run_frame(&ctx, &mut app, raw_lost);
        assert!(
            app.runtime
                .deferred_tail_autosave
                .get(&test_bid)
                .is_some_and(|p| p.focus_loss),
            "new focus-loss autosave must be queued for the new path"
        );
        // The old job still owns `pending_tail[test_bid]`, so no newer job superseded `old_gen`.
        assert!(app.workers.take_held_tail_jobs().is_empty());
        assert!(app.workers.is_latest_tail_result(test_bid, old_gen));

        // Deliver the old failure result: `apply_tail_result` must validate against the current
        // buffer and ignore it without clearing `deferred_tail_autosave` or setting disk issues.
        app.workers.enqueue_tail_result_for_test(old_res);
        app.drain_background_results();
        assert!(
            app.runtime
                .deferred_tail_autosave
                .get(&test_bid)
                .is_some_and(|p| p.focus_loss),
            "stale {} result with latest gen must NOT remove newer deferred focus-loss autosave",
            if unreadable {
                "FileUnreadable"
            } else {
                "FileMissing"
            }
        );
        assert!(app
            .workspace
            .vfs
            .get(test_bid)
            .unwrap()
            .tail_disk_issue()
            .is_none());
        assert!(app.workspace.vfs.get(test_bid).unwrap().needs_tail_verify());
        assert!(app.runtime.status_msg.is_empty());

        // Next focus-lost frame schedules verification for `new_p`, and completing it finishes the
        // preserved focus-loss autosave.
        let mut raw_lost2 = make_raw(1200.0, 800.0);
        raw_lost2.focused = false;
        app.runtime.was_focused = false;
        let _ = run_frame(&ctx, &mut app, raw_lost2);
        let new_jobs = app.workers.take_held_tail_jobs();
        assert_eq!(new_jobs.len(), 1);
        assert!(crag_core::paths_resolve_to_same_file(
            &new_jobs[0].request.path,
            &new_p
        ));
        let new_res =
            BackgroundWorkers::execute_held_tail_job(new_jobs.into_iter().next().unwrap());
        app.workers.enqueue_tail_result_for_test(new_res);
        app.drain_background_results();

        assert!(!app.workspace.vfs.get(test_bid).unwrap().is_dirty());
        assert!(app.runtime.deferred_tail_autosave.is_empty());
        assert_eq!(
            std::fs::read_to_string(&new_p).unwrap(),
            "PRESERVED_FOCUS_SAVE\nbase_v0\nTAIL_ON_NEW\n"
        );
        if let Some(unlock) = _unlock {
            unlock();
        }
        app.execute_action(&ctx, ActionId::CloseTab);
    }
}

#[test]
fn idle_frames_throttle_branch_polls_and_skip_unchanged_session_rewrites() {
    let repo_dir = tempfile::tempdir().unwrap();
    let persist_dir = tempfile::tempdir().unwrap();
    let ws = GitWorkspace::init_repo(repo_dir.path()).unwrap();
    std::process::Command::new("git")
        .args(["config", "--local", "user.name", "Test"])
        .current_dir(repo_dir.path())
        .output()
        .unwrap();
    std::process::Command::new("git")
        .args(["config", "--local", "user.email", "test@example.com"])
        .current_dir(repo_dir.path())
        .output()
        .unwrap();
    let file_p = repo_dir.path().join("main.rs");
    std::fs::write(&file_p, "fn main() {}\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "main.rs".into(),
            selected_hunks: None,
        }],
        "init",
        false,
    )
    .unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let mut app = TextCragApp::new(None, None, None, false);
    app.runtime.test_persistence_dir = Some(persist_dir.path().to_path_buf());
    app.open_project_folder(repo_dir.path().to_path_buf(), false);
    app.open_file_at(&file_p, None, None);
    assert!(app.workers.wait_until_idle(Duration::from_secs(10)));
    app.drain_background_results();

    // 1. Branch polling is throttled across 500ms FS ticks while idle
    app.runtime.last_branch_poll = Instant::now();
    let baseline_polls = app.workers.branch_poll_submissions();
    for _ in 0..5 {
        app.runtime.last_fs_poll = Instant::now() - Duration::from_millis(600);
        let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    }
    assert_eq!(
        app.workers.branch_poll_submissions(),
        baseline_polls,
        "500ms idle FS ticks must not spam PollBranch jobs"
    );

    // Once the branch poll interval elapses, exactly one PollBranch is submitted on the tick
    app.runtime.last_fs_poll = Instant::now() - Duration::from_millis(600);
    app.runtime.last_branch_poll = Instant::now() - Duration::from_secs(10);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(10)));
    app.drain_background_results();
    assert_eq!(app.workers.branch_poll_submissions(), baseline_polls + 1);

    // Regaining focus triggers a PollBranch even before the interval expires
    let mut unfocused = make_raw(1200.0, 800.0);
    unfocused.focused = false;
    let _ = run_frame(&ctx, &mut app, unfocused);
    let before_focus_gain = app.workers.branch_poll_submissions();
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(10)));
    app.drain_background_results();
    assert_eq!(app.workers.branch_poll_submissions(), before_focus_gain + 1);

    // 2. Idle 10s session save ticks skip rewriting session.json when nothing changed
    let session_path = persist_dir.path().join("session.json");
    app.runtime.last_session_save = Instant::now() - Duration::from_secs(15);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(session_path.is_file());

    // Remove the file and advance past 10s again while idle: because the session fingerprint
    // matches the last save, save_session() skips rewriting session.json.
    std::fs::remove_file(&session_path).unwrap();
    assert!(!app.save_session());
    app.runtime.last_session_save = Instant::now() - Duration::from_secs(15);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(
        !session_path.exists(),
        "idle 10s tick must not rewrite session.json when state is unchanged"
    );

    // Edit the buffer: next 10s tick detects the new fingerprint and writes session.json
    let bid = app.active_buffer_id().unwrap();
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "// changed\n");
    app.runtime.last_session_save = Instant::now() - Duration::from_secs(15);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(
        session_path.is_file(),
        "editing a buffer must mark session dirty and write session.json on the next 10s tick"
    );
}

#[test]
fn session_fingerprint_ignores_disk_snapshot_mtime_only_changes() {
    let work_dir = tempfile::tempdir().unwrap();
    let persist_dir = tempfile::tempdir().unwrap();
    let file_p = work_dir.path().join("sample.rs");
    std::fs::write(&file_p, "fn original() {}\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, false);
    app.runtime.test_persistence_dir = Some(persist_dir.path().to_path_buf());
    app.open_file_at(&file_p, None, None);

    let bid = app.active_buffer_id().unwrap();
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "// dirty\n");

    let session_path = persist_dir.path().join("session.json");
    assert!(app.save_session());
    assert!(session_path.is_file());

    let fp1 = app.session_fingerprint();
    std::fs::remove_file(&session_path).unwrap();

    // Mutate only disk_snapshot.mtime (not serialized in SessionDiskBaseline).
    {
        let buf = app.workspace.vfs.get_mut(bid).unwrap();
        let snap = buf.disk_snapshot.as_mut().unwrap();
        let bumped = snap
            .mtime
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
            .checked_add(Duration::from_secs(3600))
            .unwrap();
        snap.mtime = Some(bumped);
    }

    assert_eq!(
        app.session_fingerprint(),
        fp1,
        "mtime-only change on disk_snapshot must not change session_fingerprint"
    );
    assert!(
        !app.save_session(),
        "mtime-only change must not trigger a session.json rewrite"
    );
    assert!(!session_path.exists());

    // Mutating a serialized field (disk_snapshot.len) must invalidate the fingerprint and save.
    {
        let buf = app.workspace.vfs.get_mut(bid).unwrap();
        let snap = buf.disk_snapshot.as_mut().unwrap();
        snap.len = snap.len.saturating_add(1);
    }

    assert_ne!(app.session_fingerprint(), fp1);
    assert!(app.save_session());
    assert!(session_path.is_file());
}
