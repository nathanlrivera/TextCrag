use super::harness::*;
use crate::app::*;
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crate::tool_windows::project_tree::FileOpModal;
use crate::widgets::tabs_and_splits::SplitNode;
use crag_core::{
    ActionId, FileEncoding, IndentStyle, LineEnding, SessionBuffer, SessionSplitNode, SessionState,
    SessionTab, SessionTabGroup, SESSION_SCHEMA_VERSION,
};
use crag_vcs::MergeResolution;
use egui::Key;
use std::collections::HashSet;
use std::time::{Duration, Instant};

#[test]
fn save_save_as_language_override_buffer_gc_close_guard_and_hot_exit() {
    let tmp = tempfile::tempdir().unwrap();
    let file_a = tmp.path().join("alpha.txt");
    let file_b = tmp.path().join("beta_saved.rs");
    let file_c = tmp.path().join("untitled_saved.py");
    std::fs::write(&file_a, "hello\n").unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let mut cfg = AppConfig {
        auto_save_on_focus_loss: false,
        auto_save_idle_enabled: false,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg.clone(), None, None, None, true);
    app.open_file_at(&file_a, None, None);
    let bid_a = app.active_buffer_id().unwrap();

    // 1. ActionId::Save writes only the active disk-backed buffer
    buf_prepend(app.workspace.vfs.get_mut(bid_a).unwrap(), "edited ");
    app.execute_action(&ctx, ActionId::Save);
    assert!(!app.workspace.vfs.get(bid_a).unwrap().is_dirty());
    assert_eq!(std::fs::read_to_string(&file_a).unwrap(), "edited hello\n");

    // 2. ActionId::SaveAs writes to new path & re-resolves syntax language
    app.runtime.dialog_path_queue.push_back(file_b.clone());
    app.execute_action(&ctx, ActionId::SaveAs);
    assert_eq!(
        app.workspace.vfs.get(bid_a).unwrap().path.as_deref(),
        Some(crag_core::canonicalize_loose(&file_b).as_path())
    );
    assert_eq!(app.detect_buffer_language(bid_a), LanguageId::Rust);

    // 3. Language override changes detect_buffer_language and ToggleLineComment prefix
    app.workspace.vfs.get_mut(bid_a).unwrap().language_override = Some("Python".into());
    assert_eq!(app.detect_buffer_language(bid_a), LanguageId::Python);
    app.execute_action(&ctx, ActionId::ToggleLineComment);
    assert!(
        app.workspace
            .vfs
            .get(bid_a)
            .unwrap()
            .line_text_no_nl(0)
            .starts_with('#'),
        "ToggleLineComment should respect manual Python language override"
    );

    // 4. Untitled buffer ActionId::Save triggers Save As dialog via dialog_path_queue
    app.execute_action(&ctx, ActionId::NewFile);
    let bid_u = app.active_buffer_id().unwrap();
    buf_prepend(app.workspace.vfs.get_mut(bid_u).unwrap(), "print(42)");
    app.runtime.dialog_path_queue.push_back(file_c.clone());
    app.execute_action(&ctx, ActionId::Save);
    assert_eq!(std::fs::read_to_string(&file_c).unwrap(), "print(42)");
    assert!(!app.workspace.vfs.get(bid_u).unwrap().is_dirty());

    // 5. Buffer GC removes unreferenced buffers when closed cleanly
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(
        app.workspace.vfs.get(bid_u).is_none(),
        "closed buffer must be garbage-collected from VFS"
    );
    assert!(!app.syntax.syntax_cache.contains_key(&bid_u));

    // 6. Auto-Save OFF dirty tab close guard: opens Unsaved Changes Modal -> Cancel keeps tab,
    //    Don't Save closes without writing, Save saves and closes
    assert!(app.workspace.vfs.get(bid_a).unwrap().is_dirty());
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_some());
    assert!(app.any_modal_open());

    // Render modal (2 frames for egui anchored auto-sized window layout) & click Cancel
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_modal = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_modal, "Cancel", 1200.0, 800.0).is_some());
    assert!(app.modals.pending_close.is_none());
    assert_eq!(app.active_buffer_id(), Some(bid_a));

    // Trigger close again & click Save -> writes to disk and closes tab
    app.execute_action(&ctx, ActionId::CloseTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_modal2 = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_modal2, "Save", 1200.0, 800.0).is_some());
    assert!(app.modals.pending_close.is_none());
    assert!(app.workspace.vfs.get(bid_a).is_none());
    assert!(std::fs::read_to_string(&file_b).unwrap().starts_with('#'));

    // 7. Window close_requested() with dirty buffer when Auto-Save is OFF cancels close & opens modal
    app.open_file_at(&file_b, None, None);
    let bid_b = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_b).unwrap(),
        "// unsaved exit edit\n",
    );
    let mut close_raw = make_raw(1200.0, 800.0);
    close_raw
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    let _ = run_frame(&ctx, &mut app, close_raw);
    assert!(matches!(
        app.modals.pending_close,
        Some(PendingCloseAction::ExitApp { .. })
    ));
    let f_exit = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_exit, "Don't Save", 1200.0, 800.0).is_some());
    assert!(app.runtime.allow_immediate_close);
    assert!(app.modals.pending_close.is_none());

    // 8. Hot-Exit session roundtrip (capture -> save_to_path -> load_from_path -> restore_session)
    app.execute_action(&ctx, ActionId::NewFile);
    let bid_draft = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_draft).unwrap(),
        "unsaved draft content",
    );
    app.workspace
        .vfs
        .get_mut(bid_draft)
        .unwrap()
        .language_override = Some("Markdown".into());
    app.execute_action(&ctx, ActionId::SplitRight);

    let session_path = tmp.path().join("session.json");
    let captured = app.capture_session();
    captured.save_to_path(&session_path).unwrap();
    let loaded = SessionState::load_from_path(&session_path).unwrap();

    cfg.auto_save_on_focus_loss = false;
    let mut restored_app = TextCragApp::new_with_config(cfg, None, None, None, true);
    restored_app.restore_session(loaded);

    let mut gids = Vec::new();
    restored_app.workspace.splits.group_ids(&mut gids);
    assert_eq!(
        gids.len(),
        2,
        "Hot-Exit should restore split tree with 2 groups"
    );
    let restored_draft = restored_app
        .workspace
        .vfs
        .iter()
        .find(|(_, b)| b.path.is_none())
        .map(|(_, b)| b)
        .expect("Hot-Exit should restore dirty untitled draft");
    assert_eq!(restored_draft.text(), "unsaved draft content");
    assert_eq!(
        restored_draft.language_override.as_deref(),
        Some("Markdown")
    );
    let restored_disk = restored_app
        .workspace
        .vfs
        .id_for_path(&file_b)
        .and_then(|id| restored_app.workspace.vfs.get(id))
        .expect("Hot-Exit should restore dirty disk-backed buffer");
    assert!(restored_disk.text().starts_with("// unsaved exit edit\n"));
}

#[test]
fn pending_close_modal_save_discard_cancel_across_buffers_diff_merge_and_exit() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let file_a = tmp.path().join("a.rs");
    let file_b = tmp.path().join("b.rs");
    let merged_out = tmp.path().join("merged.rs");
    std::fs::write(&file_a, "fn a() {}\n").unwrap();
    std::fs::write(&file_b, "fn b() {}\n").unwrap();

    let cfg = AppConfig {
        auto_save_on_focus_loss: false,
        auto_save_idle_enabled: false,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);

    // 1. CloseTab on dirty DiffTab -> Save persists right pane & closes tab
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("close_modal_diff".into()),
        tab_title: "Diff: a.rs".into(),
        tooltip: "Diff: a.rs".into(),
        left: DiffPaneSpec {
            label: "Old".into(),
            text: "fn a() {}\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "New".into(),
            text: "fn a() {}\n",
            editable: true,
        },
        target_right_path: Some(file_a.clone()),
    });
    buf_prepend(
        &mut app.diff_merge.diff_tabs.get_mut(&did).unwrap().right_buf,
        "// diff saved\n",
    );
    assert!(app.tab_needs_close_confirm(TabKind::Diff(did)));
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(matches!(
        app.modals.pending_close,
        Some(PendingCloseAction::CloseTab { .. })
    ));
    // Escape cancels the close modal without closing
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Escape,
        egui::Modifiers::NONE,
        1200.0,
        800.0,
    );
    assert!(app.modals.pending_close.is_none());
    assert_eq!(app.active_diff_tab_id(), Some(did));

    // Re-trigger close & click Save -> writes diff to disk and closes tab
    app.execute_action(&ctx, ActionId::CloseTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_diff = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_diff, "Save", 1200.0, 800.0).is_some());
    assert!(app.active_diff_tab_id().is_none());
    assert!(std::fs::read_to_string(&file_a)
        .unwrap()
        .contains("diff saved"));

    // 2. CloseTab on dirty MergeTab: unresolved blocks Save; resolved saves & closes
    let mid = app.open_merge_tab(
        "merged.rs".into(),
        make_conflict_three_way_doc(),
        Some(merged_out.clone()),
    );
    buf_prepend(
        &mut app.diff_merge.merge_tabs.get_mut(&mid).unwrap().center_buf,
        "// manual edit\n",
    );
    assert!(app.tab_needs_close_confirm(TabKind::Merge(mid)));
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(matches!(
        app.modals.pending_close,
        Some(PendingCloseAction::CloseTab { .. })
    ));
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_m1 = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_m1, "Save", 1200.0, 800.0).is_some());
    assert!(
        app.runtime.status_msg.contains("remaining conflict"),
        "unresolved merge must block Save, got '{}'",
        app.runtime.status_msg
    );
    assert_eq!(app.active_merge_tab_id(), Some(mid));

    // Resolve conflicts in MergeTab, then CloseTab -> Save writes merged_out & closes
    if let Some(m) = app.diff_merge.merge_tabs.get_mut(&mid) {
        let ids: Vec<usize> = m.doc.regions.iter().map(|r| r.id).collect();
        for id in ids {
            m.doc.resolve_region(id, MergeResolution::AcceptedLeft);
        }
        m.center_buf
            .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
    }
    app.execute_action(&ctx, ActionId::CloseTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_m2 = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_m2, "Save", 1200.0, 800.0).is_some());
    assert!(app.active_merge_tab_id().is_none());
    assert!(std::fs::read_to_string(&merged_out)
        .unwrap()
        .contains("ours_change"));

    // 3. CloseMultiple with >8 dirty tabs (buffers + diff + merge) renders "... and N more",
    //    and tests Save failure (cancelled Save As), Save success, and Don't Save!
    let mut disk_files = Vec::new();
    for i in 0..9 {
        let p = tmp.path().join(format!("multi_{i}.txt"));
        std::fs::write(&p, format!("initial {i}\n")).unwrap();
        app.open_file_at(&p, None, None);
        let bid = app.active_buffer_id().unwrap();
        buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "dirty ");
        disk_files.push(p);
    }
    let did2 = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("multi_diff".into()),
        tab_title: "Diff: b.rs".into(),
        tooltip: "Diff: b.rs".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "fn b() {}\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "fn b() {}\n",
            editable: true,
        },
        target_right_path: Some(file_b.clone()),
    });
    buf_prepend(
        &mut app.diff_merge.diff_tabs.get_mut(&did2).unwrap().right_buf,
        "// multi diff\n",
    );
    let mid2 = app.open_merge_tab(
        "m2.rs".into(),
        make_conflict_three_way_doc(),
        Some(tmp.path().join("m2_out.rs")),
    );
    buf_prepend(
        &mut app.diff_merge.merge_tabs.get_mut(&mid2).unwrap().center_buf,
        "// m2\n",
    );

    app.execute_action(&ctx, ActionId::CloseAllTabs);
    assert!(matches!(
        app.modals.pending_close,
        Some(PendingCloseAction::CloseMultiple { .. })
    ));
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_multi = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(
        find_text_rect(&f_multi, "more").is_some(),
        "expected '... and N more' overflow indicator when >8 dirty tabs"
    );
    // Click Save -> fails on unresolved merge tab `mid2` (`all_saved = false; break;`)
    assert!(click_in(&ctx, &mut app, &f_multi, "Save", 1200.0, 800.0).is_some());
    assert!(app.diff_merge.merge_tabs.contains_key(&mid2));

    // Close the merge tab via Don't Save in CloseMultiple, then Save all remaining dirty tabs
    let gid = app.workspace.active_group_id;
    let m2_idx = app
        .workspace
        .splits
        .find_group(gid)
        .unwrap()
        .tabs
        .iter()
        .position(|t| t.kind == TabKind::Merge(mid2))
        .unwrap();
    app.request_close_multiple(gid, vec![m2_idx]);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_disc = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_disc, "Don't Save", 1200.0, 800.0).is_some());
    assert!(!app.diff_merge.merge_tabs.contains_key(&mid2));

    // Now CloseAllTabs -> Save saves remaining disk buffers + dirty diff tab & closes all!
    app.execute_action(&ctx, ActionId::CloseAllTabs);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_save_all = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_save_all, "Save", 1200.0, 800.0).is_some());
    assert!(app
        .workspace
        .splits
        .find_group(gid)
        .unwrap()
        .tabs
        .is_empty());
    assert!(std::fs::read_to_string(&file_b)
        .unwrap()
        .contains("multi diff"));

    // 4. ExitApp modal: (a) clean confirm_exit -> "Confirm Exit" / "Exit";
    //    (b) dirty buffer + diff + merge -> Save failure on untitled; (c) Save success on disk + diff!
    app.cfg.confirm_exit = true;
    app.runtime.allow_immediate_close = false;
    let mut close_raw = make_raw(1200.0, 800.0);
    close_raw
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    let _ = run_frame(&ctx, &mut app, close_raw);
    assert!(matches!(
        app.modals.pending_close,
        Some(PendingCloseAction::ExitApp { .. })
    ));
    let f_confirm_exit = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(find_text_rect(&f_confirm_exit, "Are you sure you want to exit").is_some());
    assert!(click_in(&ctx, &mut app, &f_confirm_exit, "Exit", 1200.0, 800.0).is_some());
    assert!(app.runtime.allow_immediate_close);

    // ExitApp with untitled dirty buffer + dirty diff + dirty merge -> Save aborts on untitled
    app.runtime.allow_immediate_close = false;
    app.execute_action(&ctx, ActionId::NewFile);
    let untitled_bid = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(untitled_bid).unwrap(),
        "unsaved draft",
    );
    let did3 = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("exit_diff".into()),
        tab_title: "Diff: a.rs".into(),
        tooltip: "Diff: a.rs".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "old\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "new\n",
            editable: true,
        },
        target_right_path: Some(file_a.clone()),
    });
    buf_prepend(
        &mut app.diff_merge.diff_tabs.get_mut(&did3).unwrap().right_buf,
        "// exit diff\n",
    );
    let mid3 = app.open_merge_tab("exit_merge.rs".into(), make_conflict_three_way_doc(), None);
    buf_prepend(
        &mut app.diff_merge.merge_tabs.get_mut(&mid3).unwrap().center_buf,
        "// exit merge\n",
    );

    app.modals.pending_close = Some(PendingCloseAction::ExitApp {
        dirty_buffers: vec![untitled_bid],
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_exit_fail = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_exit_fail, "Save", 1200.0, 800.0).is_some());
    assert!(
        !app.runtime.allow_immediate_close,
        "cancelling Save As on untitled buffer during ExitApp must abort exit"
    );

    // ExitApp Save with an unresolved dirty merge tab still open must abort exit
    app.force_close_tab(gid, 0); // close untitled
    app.open_file_at(&file_b, None, None);
    let bid_b = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_b).unwrap(),
        "// exit save b\n",
    );
    app.modals.pending_close = Some(PendingCloseAction::ExitApp {
        dirty_buffers: vec![bid_b],
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_exit_merge_block = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_exit_merge_block, "Save", 1200.0, 800.0).is_some());
    assert!(
        !app.runtime.allow_immediate_close,
        "unresolved dirty merge tab must abort ExitApp Save"
    );

    // Close the unresolved merge tab, then ExitApp Save succeeds for dirty buffer + dirty diff tab
    let merge_tab_idx = app
        .workspace
        .splits
        .find_group(gid)
        .unwrap()
        .tabs
        .iter()
        .position(|t| t.kind == TabKind::Merge(mid3))
        .unwrap();
    app.force_close_tab(gid, merge_tab_idx);
    app.modals.pending_close = Some(PendingCloseAction::ExitApp {
        dirty_buffers: vec![bid_b],
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_exit_ok = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_exit_ok, "Save", 1200.0, 800.0).is_some());
    assert!(app.runtime.allow_immediate_close);
    assert!(std::fs::read_to_string(&file_a)
        .unwrap()
        .contains("exit diff"));
    assert!(std::fs::read_to_string(&file_b)
        .unwrap()
        .contains("exit save b"));
}

#[test]
fn app_mod_startup_large_file_save_errors_and_session_restore_edge_cases() {
    let (dir, main_rs, _lib_rs, _ws) = make_git_project();

    // 1. Standalone single-file startup inside a Git repository discovers Git & opens at line/col
    let app_single = TextCragApp::new_with_config(
        AppConfig::default(),
        Some(main_rs.clone()),
        Some(2),
        Some(4),
        true,
    );
    assert!(app_single.panels.open_left_tw.is_none());
    assert!(
        app_single.vcs.git.is_some(),
        "standalone file inside git repo must discover GitWorkspace"
    );
    assert!(app_single.vcs.cached_branch.is_some());
    assert_eq!(
        app_single.active_buffer_id(),
        app_single.workspace.vfs.id_for_path(&main_rs)
    );

    // 2. Startup reopen_last_project via AppConfig when initial_target is None
    let cfg_reopen = AppConfig {
        last_project: Some(dir.path().to_path_buf()),
        last_project_closed: false,
        reopen_last_project: true,
        ..Default::default()
    };
    let app_reopen = TextCragApp::new_with_config(cfg_reopen, None, None, None, true);
    assert_eq!(
        app_reopen.workspace.project_root.as_deref(),
        Some(crag_core::canonicalize_loose(dir.path()).as_path())
    );

    // 3. Large-file guards in request_syntax_refresh and request_gutter_hunks_refresh
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();
    if let Some(b) = app.workspace.vfs.get_mut(bid) {
        buf_prepend(b, "// big edit\n");
        b.is_large_file = true;
    }
    app.syntax.syntax_cache.remove(&bid);
    app.vcs.gutter_hunk_cache.remove(&bid);
    app.vcs
        .staged_hunks_cache
        .insert(bid, Arc::new(HashSet::from([0])));
    app.request_syntax_refresh(bid);
    app.request_gutter_hunks_refresh(bid);
    assert!(app
        .syntax
        .syntax_cache
        .get(&bid)
        .unwrap()
        .ast_ranges
        .is_empty());
    assert!(app.vcs.gutter_hunk_cache.get(&bid).unwrap().1.is_empty());
    assert!(!app.vcs.staged_hunks_cache.contains_key(&bid));

    // 4. record_saved_batch single & multi error formatting
    app.record_saved_batch(SaveBatchResult {
        saved: Vec::new(),
        errors: vec![(PathBuf::from("one.rs"), "permission denied".into())],
        deferred_tail: Vec::new(),
    });
    assert_eq!(
        app.runtime.status_msg,
        "Save failed for one.rs: permission denied"
    );
    app.record_saved_batch(SaveBatchResult {
        saved: Vec::new(),
        errors: vec![
            (PathBuf::from("one.rs"), "disk full".into()),
            (PathBuf::from("two.rs"), "read-only fs".into()),
        ],
        deferred_tail: Vec::new(),
    });
    assert_eq!(
        app.runtime.status_msg,
        "Save failed for one.rs (+1 more): disk full"
    );

    // 5. save_buffer_by_id & save_buffer_as_by_id edge cases: nonexistent, binary, read-only, write error
    assert!(app.save_buffer_by_id(BufferId(999_999)));
    assert!(!app.save_buffer_as_by_id(BufferId(999_999)));

    let bin_bid = app.workspace.vfs.new_untitled("blob.bin", "00 01 02");
    app.workspace.vfs.get_mut(bin_bid).unwrap().is_binary = true;
    assert!(!app.save_buffer_by_id(bin_bid));
    assert!(app.runtime.status_msg.contains("read-only binary preview"));
    assert!(!app.save_buffer_as_by_id(bin_bid));
    assert!(app.runtime.status_msg.contains("read-only binary preview"));

    let ro_bid = app.workspace.vfs.new_untitled("locked.txt", "locked");
    app.workspace.vfs.get_mut(ro_bid).unwrap().read_only = true;
    assert!(!app.save_buffer_by_id(ro_bid));
    assert!(app.runtime.status_msg.contains("is read-only"));

    // Writing to an existing directory deterministically triggers an I/O error
    let fail_dir = tempfile::tempdir().unwrap();
    let fail_bid = app.workspace.vfs.new_untitled("fail.txt", "content");
    app.runtime
        .dialog_path_queue
        .push_back(fail_dir.path().to_path_buf());
    assert!(!app.save_buffer_as_by_id(fail_bid));
    assert!(app.runtime.status_msg.contains("Save As failed for"));

    app.workspace.vfs.get_mut(fail_bid).unwrap().path = Some(fail_dir.path().to_path_buf());
    buf_prepend(app.workspace.vfs.get_mut(fail_bid).unwrap(), "more ");
    assert!(!app.save_buffer_by_id(fail_bid));
    assert!(app.runtime.status_msg.contains("Save failed for"));

    // 6. restore_session edge cases: missing file with dirty_text -> untitled recovery,
    //    missing file without dirty_text -> skipped, invalid active_group_id -> falls back to first group
    let missing_dirty = fail_dir.path().join("deleted_dirty.rs");
    let missing_clean = fail_dir.path().join("deleted_clean.rs");
    let session = SessionState {
        version: SESSION_SCHEMA_VERSION,
        project_root: None,
        active_group_id: 9999,
        splits: SessionSplitNode::Leaf(SessionTabGroup {
            id: 42,
            active_index: 0,
            tabs: vec![
                SessionTab {
                    session_buf_id: 1,
                    carets: vec![],
                    primary_caret: 0,
                    scroll_y: 0.0,
                    scroll_x: 0.0,
                    collapsed_folds: vec![],
                },
                SessionTab {
                    session_buf_id: 2,
                    carets: vec![(0, 3)],
                    primary_caret: 0,
                    scroll_y: 10.0,
                    scroll_x: 0.0,
                    collapsed_folds: vec![],
                },
            ],
        }),
        buffers: vec![
            SessionBuffer {
                session_buf_id: 1,
                path: Some(missing_dirty),
                title: "deleted_dirty.rs".into(),
                dirty_text: Some("fn recovered() {}\n".into()),
                disk_baseline: None,
                encoding: FileEncoding::Utf8Bom,
                line_ending: LineEnding::CrLf,
                indent_style: IndentStyle::Tabs(4),
                language_override: Some("Rust".into()),
                read_only: true,
            },
            SessionBuffer {
                session_buf_id: 2,
                path: Some(missing_clean),
                title: "deleted_clean.rs".into(),
                dirty_text: None,
                disk_baseline: None,
                encoding: FileEncoding::Utf8,
                line_ending: LineEnding::Lf,
                indent_style: IndentStyle::Spaces(4),
                language_override: None,
                read_only: false,
            },
        ],
    };
    let mut restored = TextCragApp::new(None, None, None, true);
    restored.restore_session(session);
    assert_eq!(restored.workspace.active_group_id, 42);
    let grp = restored.workspace.splits.find_group(42).unwrap();
    assert_eq!(grp.tabs.len(), 1, "missing clean buffer must be skipped");
    let rec_bid = grp.tabs[0].buffer_id().unwrap();
    let rec_buf = restored.workspace.vfs.get(rec_bid).unwrap();
    assert!(rec_buf.path.is_none());
    assert_eq!(rec_buf.text(), "fn recovered() {}\n");
    assert_eq!(rec_buf.encoding, FileEncoding::Utf8Bom);
    assert_eq!(rec_buf.line_ending, LineEnding::CrLf);
    assert_eq!(rec_buf.indent_style, IndentStyle::Tabs(4));
    assert_eq!(rec_buf.language_override.as_deref(), Some("Rust"));
    assert!(rec_buf.read_only);
}

#[test]
fn autosave_close_lossy_encoding_does_not_stack_pending_close_and_resumes_close() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("latin1.txt");
    // Valid ISO-8859-1 with non-UTF-8 byte 0xE9 ('é') so it decodes as Windows1252/Iso8859_1.
    std::fs::write(&file, b"caf\xe9\n").unwrap();

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            auto_save_idle_enabled: true,
            auto_save_on_focus_loss: true,
            ensure_final_newline: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app.open_file_at(&file, None, None);
    let bid = app.active_buffer_id().unwrap();
    {
        let b = app.workspace.vfs.get_mut(bid).unwrap();
        b.encoding = FileEncoding::Iso8859_1;
        let mut cs = CaretSet::single(0);
        let next = format!("{} 🚀", b.text());
        b.replace_all_text(&next, &mut cs);
        assert!(b.is_dirty());
    }

    let gid = app.workspace.active_group_id;
    app.request_close_tab(gid, 0);

    // Must open ONLY the lossy-encoding modal (with close continuation), NOT stack pending_close!
    assert!(
        app.modals.pending_close.is_none(),
        "must not stack pending_close on top of pending_encoding_action"
    );
    assert!(matches!(
        app.modals.pending_encoding_action,
        Some(PendingEncodingAction::SaveLossy {
            buffer_id,
            after_save_close: Some(PendingCloseAction::CloseTab { group_id, tab_idx: 0 }),
            ..
        }) if buffer_id == bid && group_id == gid
    ));

    // Clicking Cancel dismisses the encoding prompt and keeps the dirty tab open.
    assert!(click_label(&ctx, &mut app, "Cancel", 1400.0, 900.0));
    assert!(app.modals.pending_encoding_action.is_none());
    assert!(app.modals.pending_close.is_none());
    assert_eq!(app.active_buffer_id(), Some(bid));
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Closing again and choosing "Save as UTF-8" saves cleanly and resumes closing the tab.
    app.request_close_tab(gid, 0);
    assert!(app.modals.pending_close.is_none());
    assert!(click_label(&ctx, &mut app, "Save as UTF-8", 1400.0, 900.0));
    assert!(app.modals.pending_encoding_action.is_none());
    assert!(app.modals.pending_close.is_none());
    assert!(
        app.active_buffer_id().is_none(),
        "tab must close automatically after resolving the lossy-encoding prompt"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "café\n 🚀");
}

#[test]
fn pure_session_io_split_tree_roundtrip_and_clamping() {
    use crate::app::session_io::{
        apply_restored_buffer_metadata, deserialize_split_tree, resolve_restored_active_group,
        serialize_split_tree, session_has_restorable_state,
    };
    use crate::widgets::tabs_and_splits::{EditorTab, TabGroup, TabKind};
    use crag_core::{BufferId, Caret, CaretSet, TextBuffer, WorkspaceVfs};
    use std::collections::HashMap;

    let mut vfs = WorkspaceVfs::new();
    let bid = vfs.new_untitled("Scratch.rs", "hello\nworld");

    let mut left_group = TabGroup::new(1);
    let mut tab = EditorTab {
        kind: TabKind::Buffer(bid),
        last_used_tick: 1,
        view: crate::widgets::editor_viewport::EditorViewState::default(),
    };
    tab.view.carets = CaretSet::from_carets(vec![Caret::selection(1, 5)], 0, false);
    tab.view.scroll_y = 42.0;
    tab.view.collapsed_folds.insert(3);
    tab.view.collapsed_folds.insert(1);
    left_group.tabs.push(tab);

    let tree = SplitNode::Branch {
        horizontal: true,
        ratio: 0.95, // intentionally extreme to verify deserialize clamping
        left: Box::new(SplitNode::Leaf(left_group)),
        right: Box::new(SplitNode::Leaf(TabGroup::new(7))),
    };

    let (ser_splits, ser_bufs) = serialize_split_tree(&tree, &vfs);
    assert_eq!(ser_bufs.len(), 1);
    assert_eq!(ser_bufs[0].dirty_text.as_deref(), Some("hello\nworld"));

    // Verify metadata copy helper.
    let mut meta_buf = TextBuffer::from_str(BufferId(99), "meta", "abc");
    let mut sb = ser_bufs[0].clone();
    sb.encoding = FileEncoding::Utf16Le;
    sb.line_ending = LineEnding::CrLf;
    sb.indent_style = IndentStyle::Tabs(2);
    sb.language_override = Some("Rust".into());
    sb.read_only = true;
    apply_restored_buffer_metadata(&mut meta_buf, &sb);
    assert_eq!(meta_buf.encoding, FileEncoding::Utf16Le);
    assert_eq!(meta_buf.line_ending, LineEnding::CrLf);
    assert_eq!(meta_buf.indent_style, IndentStyle::Tabs(2));
    assert_eq!(meta_buf.language_override.as_deref(), Some("Rust"));
    assert!(meta_buf.read_only);

    // Deserialize and verify split ratio clamp, max_gid, active group fallback, and folds.
    let mut map = HashMap::new();
    map.insert(ser_bufs[0].session_buf_id, bid);
    let (restored, max_gid, next_tick) = deserialize_split_tree(ser_splits, &vfs, &map, 10);
    assert_eq!(max_gid, 7);
    assert_eq!(next_tick, 11);
    if let SplitNode::Branch { ratio, .. } = restored {
        assert!((ratio - 0.85).abs() < 1e-6);
    } else {
        panic!("expected restored split branch");
    }
    assert_eq!(resolve_restored_active_group(&restored, 7), Some(7));
    assert_eq!(resolve_restored_active_group(&restored, 999), Some(1));

    let empty_session = SessionState {
        version: SESSION_SCHEMA_VERSION,
        project_root: None,
        active_group_id: 1,
        splits: SessionSplitNode::Leaf(SessionTabGroup {
            id: 1,
            active_index: 0,
            tabs: Vec::new(),
        }),
        buffers: Vec::new(),
    };
    assert!(!session_has_restorable_state(&empty_session));
    let mut non_empty = empty_session;
    non_empty.buffers = ser_bufs;
    assert!(session_has_restorable_state(&non_empty));

    // Confirm restored tab kind and sorted folds round-tripped.
    let g1 = restored.find_group(1).unwrap();
    assert_eq!(g1.tabs[0].kind, TabKind::Buffer(bid));
    assert!(g1.tabs[0].view.collapsed_folds.contains(&1));
    assert!(g1.tabs[0].view.collapsed_folds.contains(&3));
}

#[test]
fn pure_window_guard_close_predicates() {
    use crate::app::window_guard::{
        buffer_eligible_for_close_autosave, buffer_is_dirty_for_close,
        collect_closing_buffer_counts, is_last_dirty_buffer_reference, should_prompt_on_exit,
    };
    use crate::widgets::tabs_and_splits::EditorTab;
    use crag_core::{BufferId, CaretSet, TextBuffer};

    assert!(!should_prompt_on_exit(false, false, false));
    assert!(should_prompt_on_exit(true, false, false));
    assert!(should_prompt_on_exit(false, true, false));
    assert!(should_prompt_on_exit(false, false, true));

    let mut buf = TextBuffer::from_str(BufferId(1), "a.rs", "hello");
    buf.path = Some(PathBuf::from("a.rs"));
    assert!(!buffer_is_dirty_for_close(&buf));
    assert!(!buffer_eligible_for_close_autosave(&buf, false));

    let mut cs = CaretSet::single(0);
    buf.replace_all_text("xhello", &mut cs);
    assert!(buffer_is_dirty_for_close(&buf));
    assert!(buffer_eligible_for_close_autosave(&buf, false));
    assert!(!buffer_eligible_for_close_autosave(&buf, true));

    buf.read_only = true;
    assert!(!buffer_eligible_for_close_autosave(&buf, false));
    buf.read_only = false;
    buf.is_binary = true;
    assert!(!buffer_is_dirty_for_close(&buf));
    assert!(!buffer_eligible_for_close_autosave(&buf, false));
    buf.is_binary = false;

    let make_tab = |bid: BufferId, tick: u64| EditorTab {
        kind: TabKind::Buffer(bid),
        last_used_tick: tick,
        view: crate::widgets::editor_viewport::EditorViewState::default(),
    };
    let tabs = vec![
        make_tab(BufferId(1), 1),
        make_tab(BufferId(2), 2),
        make_tab(BufferId(1), 3),
    ];
    let counts = collect_closing_buffer_counts(&tabs, &[0, 2, 99]);
    assert_eq!(counts.get(&BufferId(1)), Some(&2));
    assert_eq!(counts.get(&BufferId(2)), None);
    assert!(!is_last_dirty_buffer_reference(2, 1, Some(&buf)));
    assert!(is_last_dirty_buffer_reference(2, 2, Some(&buf)));
}

#[test]
fn edit_after_save_and_undo_prompts_on_close() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("undo_repro.txt");
    std::fs::write(&f, "").unwrap();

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

    // Type 'x', save, undo, type 'y'
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut r_x = make_raw(1280.0, 800.0);
    r_x.events.push(egui::Event::Text("x".into()));
    let _ = run_frame(&ctx, &mut app, r_x);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "x");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    app.execute_action(&ctx, ActionId::Save);
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "x");

    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    let mut r_y = make_raw(1280.0, 800.0);
    r_y.events.push(egui::Event::Text("y".into()));
    let _ = run_frame(&ctx, &mut app, r_y);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "y");
    assert!(
        app.workspace.vfs.get(bid).unwrap().is_dirty(),
        "typing 'y' after save+undo must stay dirty"
    );

    // Attempting to close the tab must prompt for unsaved changes instead of silently discarding 'y'
    let gid = app.workspace.active_group_id;
    let tab_idx = app.workspace.splits.find_group(gid).unwrap().active_index;
    app.request_close_tab(gid, tab_idx);
    assert!(
        app.modals.pending_close.is_some(),
        "closing tab with post-undo edit must show unsaved-changes prompt"
    );
    assert!(
        app.workspace
            .splits
            .find_group(gid)
            .unwrap()
            .active_tab()
            .is_some(),
        "tab must stay open while prompt is active"
    );
}

#[test]
fn renaming_folder_remaps_open_descendant_and_saves_to_new_path() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dest_dir = root.join("dest");
    std::fs::create_dir_all(&dest_dir).unwrap();
    let file_old = dest_dir.join("relocated.txt");
    std::fs::write(&file_old, "initial\n").unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(root.to_path_buf(), true);
    app.open_file_at(&file_old, None, None);
    let bid = app.active_buffer_id().unwrap();

    // Make an unsaved edit
    let mut carets = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("edited_after_folder_rename\n", &mut carets);
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Open Project panel and rename `dest` -> `renamed-dest`
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    app.panels.project_tree.selected = vec![dest_dir.clone()];
    app.panels.project_tree.file_op_modal = Some(FileOpModal::Rename {
        target: dest_dir.clone(),
        new_name: "renamed-dest".into(),
    });
    let mut r_enter = make_raw(1280.0, 800.0);
    r_enter.events.push(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_enter);

    let renamed_dir = root.join("renamed-dest");
    let file_new = crag_core::canonicalize_loose(&renamed_dir.join("relocated.txt"));
    assert!(!dest_dir.exists(), "old folder must no longer exist");
    assert!(renamed_dir.exists(), "renamed folder must exist");
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().path.as_deref(),
        Some(file_new.as_path()),
        "open descendant buffer must point to renamed-dest/relocated.txt"
    );
    assert!(
        app.workspace.vfs.get(bid).unwrap().is_dirty(),
        "unsaved edit must be preserved across folder rename"
    );

    // Press Ctrl+S -> must write to renamed-dest/relocated.txt and NOT recreate dest/
    app.execute_action(&ctx, ActionId::Save);
    assert!(
        !dest_dir.exists(),
        "saving after folder rename must NOT recreate the old folder"
    );
    assert_eq!(
        std::fs::read_to_string(renamed_dir.join("relocated.txt")).unwrap(),
        "edited_after_folder_rename\n"
    );
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
}

#[test]
fn lossy_encoding_convert_and_save_prompt_and_sync_editor() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("currency.txt");
    std::fs::write(&f, "café €").unwrap();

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
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Utf8
    );

    // 1. Convert to ISO-8859-1 must detect unrepresentable '€' and prompt
    app.request_convert_encoding(bid, FileEncoding::Iso8859_1);
    assert!(matches!(
        app.modals.pending_encoding_action,
        Some(PendingEncodingAction::ConvertLossy {
            target_encoding: FileEncoding::Iso8859_1,
            ..
        })
    ));
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Utf8
    );

    // Cancel keeps UTF-8 and original text
    assert!(click_label(&ctx, &mut app, "Cancel", 1280.0, 800.0));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Utf8
    );
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café €");

    // Confirm "Convert & Replace with '?'" updates editor text to match disk representation
    app.request_convert_encoding(bid, FileEncoding::Iso8859_1);
    assert!(click_label(
        &ctx,
        &mut app,
        "Convert & Replace with '?'",
        1280.0,
        800.0
    ));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Iso8859_1
    );
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café ?");

    // Save writes ISO-8859-1 bytes matching the editor, and reopening matches
    app.execute_action(&ctx, ActionId::Save);
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(std::fs::read(&f).unwrap(), b"caf\xe9 ?");

    // 2. SaveLossy path: editing '€' into an ISO-8859-1 buffer prompts on Save
    let mut carets = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("café €", &mut carets);
    app.execute_action(&ctx, ActionId::Save);
    assert!(matches!(
        app.modals.pending_encoding_action,
        Some(PendingEncodingAction::SaveLossy {
            encoding: FileEncoding::Iso8859_1,
            ..
        })
    ));
    // Disk still untouched until user decides
    assert_eq!(std::fs::read(&f).unwrap(), b"caf\xe9 ?");

    // Cancel leaves disk and buffer unchanged
    assert!(click_label(&ctx, &mut app, "Cancel", 1280.0, 800.0));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café €");

    // "Replace with '?' & Save" syncs editor to "café ?" and saves ISO-8859-1
    app.execute_action(&ctx, ActionId::Save);
    assert!(click_label(
        &ctx,
        &mut app,
        "Replace with '?' & Save",
        1280.0,
        800.0
    ));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café ?");
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(std::fs::read(&f).unwrap(), b"caf\xe9 ?");

    // "Save as UTF-8" switches encoding to UTF-8 and preserves '€' losslessly
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("café €", &mut carets);
    app.execute_action(&ctx, ActionId::Save);
    assert!(click_label(&ctx, &mut app, "Save as UTF-8", 1280.0, 800.0));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Utf8
    );
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café €");
    assert_eq!(std::fs::read(&f).unwrap(), "café €".as_bytes());
}

#[test]
fn dirty_reload_with_encoding_prompts_before_discarding() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("win1252.txt");
    std::fs::write(&f, b"caf\xe9 \x80").unwrap();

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
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café €");

    // Make an unsaved edit
    let mut carets = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("unsaved draft", &mut carets);
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Reload as Windows-1252 on a dirty buffer must prompt instead of immediately replacing
    app.request_reload_with_encoding(bid, FileEncoding::Windows1252);
    assert!(matches!(
        app.modals.pending_encoding_action,
        Some(PendingEncodingAction::ReloadDirty {
            encoding: FileEncoding::Windows1252,
            ..
        })
    ));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "unsaved draft");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Cancel preserves the draft
    assert!(click_label(&ctx, &mut app, "Cancel", 1280.0, 800.0));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "unsaved draft");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Confirming "Reload & Discard" reloads from disk and clears dirty state
    app.request_reload_with_encoding(bid, FileEncoding::Windows1252);
    assert!(click_label(
        &ctx,
        &mut app,
        "Reload & Discard",
        1280.0,
        800.0
    ));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café €");
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
}

#[test]
fn undo_keeps_dirty_while_line_ending_conversion_pending() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("wide.txt");
    std::fs::write(&f, "alpha\r\nbeta\r\n").unwrap();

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
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().line_ending,
        LineEnding::CrLf
    );

    // Type one character, convert CRLF -> LF, then Ctrl+Z
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut raw_t = make_raw(1280.0, 800.0);
    raw_t.events.push(egui::Event::Text("Q".into()));
    let _ = run_frame(&ctx, &mut app, raw_t);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .set_line_ending(LineEnding::Lf);
    app.execute_action(&ctx, ActionId::Undo);

    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "alpha\nbeta\n");
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().line_ending,
        LineEnding::Lf
    );
    assert!(
        app.workspace.vfs.get(bid).unwrap().is_dirty(),
        "tab must stay dirty when LF conversion is still pending after Undo"
    );

    // Closing tab must prompt instead of silently dropping the LF conversion
    let gid = app.workspace.active_group_id;
    let tab_idx = app.workspace.splits.find_group(gid).unwrap().active_index;
    app.request_close_tab(gid, tab_idx);
    assert!(app.modals.pending_close.is_some());
    app.modals.pending_close = None;

    // Saving writes LF to disk and clears dirty state
    app.execute_action(&ctx, ActionId::Save);
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(std::fs::read(&f).unwrap(), b"alpha\nbeta\n");
}

#[test]
fn save_as_applies_destination_editorconfig_on_first_write() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("start.txt");
    let dest_dir = tmp.path().join("destination");
    std::fs::create_dir_all(&dest_dir).unwrap();
    std::fs::write(&src, "x").unwrap();
    std::fs::write(
        dest_dir.join(".editorconfig"),
        "root = true\n[*.txt]\ncharset = utf-8-bom\nend_of_line = crlf\ninsert_final_newline = true\n",
    )
    .unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_file_at(&src, None, None);
    let bid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(bid).unwrap().line_ending = LineEnding::Lf;
    app.workspace.vfs.get_mut(bid).unwrap().encoding = FileEncoding::Utf8;

    let dest = dest_dir.join("saved.txt");
    app.runtime.dialog_path_queue.push_back(dest.clone());
    app.execute_action(&ctx, ActionId::SaveAs);

    assert_eq!(
        std::fs::read(&dest).unwrap(),
        b"\xEF\xBB\xBFx\r\n",
        "first Save As write must apply destination .editorconfig charset, CRLF, and final newline"
    );
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Utf8Bom
    );
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().line_ending,
        LineEnding::CrLf
    );
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Second save produces identical bytes
    app.execute_action(&ctx, ActionId::Save);
    assert_eq!(std::fs::read(&dest).unwrap(), b"\xEF\xBB\xBFx\r\n");
}

#[test]
fn followed_log_close_save_and_bomless_utf16_save() {
    use std::io::Write as _;

    let ctx = crate::theme::test_egui_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ..AppConfig::default()
    };

    // 1. Bug #11 full UI flow: Follow Tail ON, Auto-Save OFF, edit line 1, append externally,
    // poll frame -> NO "File changed on disk" conflict banner, both edits visible, tab dirty,
    // Ctrl+F4 -> Save writes BOTH line 1 local draft AND externally appended line to disk!
    let log_path = tmp.path().join("app.log");
    std::fs::write(&log_path, "first\r\nsecond\r\n").unwrap();

    let mut app = TextCragApp::new_with_config(cfg.clone(), None, None, None, true);
    app.open_file_at(&log_path, Some(0), Some(5));
    let log_bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    assert!(app.workspace.vfs.get(log_bid).unwrap().follow_tail);

    // Edit line 1 in the editor ("first" -> "first manualdraft")
    if let Some(b) = app.workspace.vfs.get_mut(log_bid) {
        let mut cs = CaretSet::single(5);
        let _ = crag_core::edit_ops::insert_text(b, &mut cs, " manualdraft", false);
    }
    assert!(app.workspace.vfs.get(log_bid).unwrap().is_dirty());

    // External process appends a line
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        f.write_all(b"third_external\r\n").unwrap();
    }

    // Trigger FS poll frame (like idle 250ms Follow Tail tick)
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(1);
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));

    assert!(
        app.workspace.vfs.conflicts().is_empty(),
        "pure tail append on dirty followed log must not raise a disk conflict"
    );
    assert_eq!(
        app.workspace.vfs.get(log_bid).unwrap().text(),
        "first manualdraft\nsecond\nthird_external\n"
    );
    assert!(app.workspace.vfs.get(log_bid).unwrap().is_dirty());

    // Press Ctrl+F4 (CloseTab) -> Unsaved Changes modal -> click Save
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(
        app.modals.pending_close.is_some(),
        "closing dirty followed log must prompt to save"
    );
    assert!(
        click_label(&ctx, &mut app, "Save", 1280.0, 800.0),
        "must click Save in unsaved-changes dialog"
    );
    assert!(app.modals.pending_close.is_none());
    assert_eq!(
        std::fs::read(&log_path).unwrap(),
        b"first manualdraft\r\nsecond\r\nthird_external\r\n",
        "Save on close must preserve both the local line-1 edit and externally appended line"
    );

    // 1b. Immediate Ctrl+F4 -> Save BEFORE any poll frame runs after external append
    let log2 = tmp.path().join("immediate.log");
    std::fs::write(&log2, "alpha\r\n").unwrap();
    app.open_file_at(&log2, Some(0), Some(5));
    let log2_bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    if let Some(b) = app.workspace.vfs.get_mut(log2_bid) {
        let mut cs = CaretSet::single(5);
        let _ = crag_core::edit_ops::insert_text(b, &mut cs, " draft", false);
    }
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&log2)
            .unwrap();
        f.write_all(b"beta_fast\r\n").unwrap();
    }
    // Keep last_fs_poll recent so run_frame does NOT poll before clicking Save
    app.runtime.last_fs_poll = Instant::now();
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_some());
    assert!(click_label(&ctx, &mut app, "Save", 1280.0, 800.0));
    assert_eq!(
        std::fs::read(&log2).unwrap(),
        b"alpha draft\r\nbeta_fast\r\n",
        "Save must flush pending follow-tail appends even before the periodic poll tick"
    );

    // 2. Untouched 32-byte BOM-less UTF-16 LE file Ctrl+S must NOT add FF FE BOM
    let u16_dir = tmp.path().join("utf16_nobom_ui");
    std::fs::create_dir_all(&u16_dir).unwrap();
    std::fs::write(
        u16_dir.join(".editorconfig"),
        "root = true\n[*.txt]\ncharset = utf-16le\n",
    )
    .unwrap();
    let u16_path = u16_dir.join("note.txt");
    let orig_32 = FileEncoding::Utf16Le.encode_with_bom("hello world 123\n", false);
    assert_eq!(orig_32.len(), 32);
    assert!(!orig_32.starts_with(&[0xFF, 0xFE]));
    std::fs::write(&u16_path, &orig_32).unwrap();

    let mut app2 = TextCragApp::new_with_config(cfg, None, None, None, true);
    app2.open_file_at(&u16_path, Some(0), Some(0));
    let u16_bid = app2.active_buffer_id().unwrap();
    assert_eq!(
        app2.workspace.vfs.get(u16_bid).unwrap().encoding,
        FileEncoding::Utf16Le
    );
    assert!(!app2.workspace.vfs.get(u16_bid).unwrap().utf16_bom);

    // Press Ctrl+S untouched -> file must remain exact 32 bytes with NO FF FE BOM
    app2.execute_action(&ctx, ActionId::Save);
    let after_untouched = std::fs::read(&u16_path).unwrap();
    assert_eq!(
        after_untouched.len(),
        32,
        "Ctrl+S on untouched 32-byte BOM-less UTF-16 LE must not grow to 34 bytes"
    );
    assert!(!after_untouched.starts_with(&[0xFF, 0xFE]));
    assert_eq!(after_untouched, orig_32);

    // Edit and press Ctrl+S -> still BOM-less UTF-16 LE
    if let Some(b) = app2.workspace.vfs.get_mut(u16_bid) {
        let mut cs = CaretSet::single(0);
        let _ = crag_core::edit_ops::insert_text(b, &mut cs, "!", false);
    }
    app2.execute_action(&ctx, ActionId::Save);
    let after_edited = std::fs::read(&u16_path).unwrap();
    assert_eq!(after_edited.len(), 34);
    assert!(!after_edited.starts_with(&[0xFF, 0xFE]));
    assert_eq!(
        after_edited,
        FileEncoding::Utf16Le.encode_with_bom("!hello world 123\n", false)
    );
}

#[test]
fn dirty_tab_close_guards_with_autosave_on() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let file_auto = tmp.path().join("auto_close.rs");
    let file_fail = tmp.path().join("conflict_close.rs");
    let file_split = tmp.path().join("split_close.rs");
    std::fs::write(&file_auto, "initial_auto\n").unwrap();
    std::fs::write(&file_fail, "initial_fail\n").unwrap();
    std::fs::write(&file_split, "initial_split\n").unwrap();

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
    app.cfg.auto_save_idle_enabled = true;
    app.cfg.auto_save_on_focus_loss = true;
    app.cfg.ensure_final_newline = false;

    // (a) Edit followed immediately by closing last tab with autosave ON -> saves to disk & closes
    app.open_file_at(&file_auto, None, None);
    let bid_auto = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_auto).unwrap(),
        "// saved_on_close\n",
    );
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_none());
    assert!(app.workspace.vfs.get(bid_auto).is_none());
    assert_eq!(
        std::fs::read_to_string(&file_auto).unwrap(),
        "// saved_on_close\ninitial_auto\n"
    );

    // (b) Untitled draft closed with autosave ON -> keeps buffer alive in VFS until explicit Don't Save
    app.execute_action(&ctx, ActionId::NewFile);
    let bid_untitled = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_untitled).unwrap(),
        "untitled draft data",
    );
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_some());
    assert!(app.workspace.vfs.get(bid_untitled).is_some());
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_u = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_u, "Don't Save", 1200.0, 800.0).is_some());
    assert!(app.modals.pending_close.is_none());
    assert!(app.workspace.vfs.get(bid_untitled).is_none());

    // (c) Failed save on close (external disk change before close) -> keeps tab & dirty buffer alive!
    app.open_file_at(&file_fail, None, None);
    let bid_fail = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_fail).unwrap(),
        "// unsaved local\n",
    );
    std::fs::write(&file_fail, "external_disk_v1\n").unwrap();
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_some());
    assert_eq!(app.active_buffer_id(), Some(bid_fail));
    assert!(app.workspace.vfs.get(bid_fail).unwrap().is_dirty());
    assert_eq!(
        std::fs::read_to_string(&file_fail).unwrap(),
        "external_disk_v1\n"
    );

    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_c = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_c, "Cancel", 1200.0, 800.0).is_some());
    assert!(app.modals.pending_close.is_none());
    assert!(app.workspace.vfs.get(bid_fail).is_some());
    app.execute_action(&ctx, ActionId::CloseTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_d = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_d, "Don't Save", 1200.0, 800.0).is_some());
    assert!(app.workspace.vfs.get(bid_fail).is_none());

    // (d) Closing one split when dirty buffer remains visible in another split keeps buffer alive and dirty
    app.cfg.auto_save_idle_enabled = false;
    app.cfg.auto_save_on_focus_loss = false;
    app.open_file_at(&file_split, None, None);
    let bid_split = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_split).unwrap(),
        "// in two splits\n",
    );
    app.execute_action(&ctx, ActionId::SplitRight);
    assert_eq!(app.workspace.splits.count_tabs_for_buffer(bid_split), 2);
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_none());
    assert_eq!(app.workspace.splits.count_tabs_for_buffer(bid_split), 1);
    assert!(app
        .workspace
        .vfs
        .get(bid_split)
        .is_some_and(TextBuffer::is_dirty));
}
