use super::harness::*;
use crate::app::*;
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crate::widgets::tabs_and_splits::SplitNode;
use crag_core::{
    ActionId, FileEncoding, IndentStyle, LineEnding, SessionBuffer, SessionSplitNode, SessionState,
    SessionTab, SessionTabGroup, SESSION_SCHEMA_VERSION,
};
use crag_vcs::MergeResolution;
use egui::Key;
use std::collections::HashSet;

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
    let snap = app.syntax.syntax_cache.get(&bid).unwrap();
    assert!(!snap.is_analyzed && snap.folds.is_empty() && snap.lines.iter().all(|s| s.is_empty()));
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
                utf16_bom: true,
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
                utf16_bom: true,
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
fn exit_dont_save_skips_autosave_and_does_not_resurrect_dirty_edits_in_session() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let persist_dir = tmp.path().join("persist");
    std::fs::create_dir_all(&persist_dir).unwrap();
    let file_a = tmp.path().join("saved_a.txt");
    std::fs::write(&file_a, "clean_disk\n").unwrap();

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            reopen_last_project: false,
            last_project_closed: true,
            auto_save_idle_enabled: false,
            auto_save_on_focus_loss: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        false,
    );
    app.runtime.test_persistence_dir = Some(persist_dir.clone());
    app.open_file_at(&file_a, None, None);
    let bid_a = app.active_buffer_id().unwrap();
    let mut cs = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(bid_a)
        .unwrap()
        .replace_all_text("dirty_should_discard\n", &mut cs);

    app.execute_action(&ctx, ActionId::NewFile);
    let untitled_bid = app.active_buffer_id().unwrap();
    let mut ucs = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(untitled_bid)
        .unwrap()
        .replace_all_text("draft_should_discard\n", &mut ucs);

    // Trigger periodic/stale session save BEFORE closing so session.json has dirty drafts.
    app.save_session();
    assert!(persist_dir.join("session.json").is_file());

    // Close window -> ExitApp modal -> click "Don't Save" -> run eframe::App::on_exit.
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
    assert!(app.runtime.discard_dirty_on_exit);
    assert_eq!(std::fs::read_to_string(&file_a).unwrap(), "clean_disk\n");

    // Enable auto-save right before on_exit to verify discard_dirty_on_exit blocks save_all_auto.
    app.cfg.auto_save_idle_enabled = true;
    eframe::App::on_exit(&mut app, None);
    assert_eq!(
        std::fs::read_to_string(&file_a).unwrap(),
        "clean_disk\n",
        "Don't Save on Exit must not auto-save discarded edits to disk"
    );

    let reloaded = SessionState::load_from_path(&persist_dir.join("session.json")).unwrap();
    let mut app2 = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app2.restore_session(reloaded);
    let bid_a2 = app2.workspace.vfs.id_for_path(&file_a).unwrap();
    let buf_a2 = app2.workspace.vfs.get(bid_a2).unwrap();
    assert!(!buf_a2.is_dirty());
    assert_eq!(buf_a2.text(), "clean_disk\n");
    assert_eq!(
        app2.workspace.vfs.all_ids().len(),
        1,
        "discarded untitled draft must not be resurrected from session.json"
    );
}
