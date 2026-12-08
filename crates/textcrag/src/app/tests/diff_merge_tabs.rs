use super::harness::*;
use crate::app::split_canvas::SplitUiAction;
use crate::app::*;
use crate::popups::diff_and_merge::{DiffFileSeries, DiffPaneSpec, DiffTabSpec};
use crate::tool_windows::project_tree::FileOpModal;
use crag_core::{ActionId, FileEncoding, LineEnding};
use crag_vcs::{MergeResolution, PartialCommitFile};
use std::collections::HashSet;
use std::sync::atomic::Ordering;

#[test]
fn git_diff_series_and_startup_modes() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();

    // 1. Startup modes: initial_target = dir, file inside git repo, reopen_last_project, window_maximized
    let app_dir = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    assert!(app_dir.workspace.project_root.is_some());

    let app_file = TextCragApp::new(Some(main_rs.clone()), Some(2), Some(4), true);
    assert!(app_file.panels.open_left_tw.is_none());
    assert!(app_file.vcs.git.is_some());
    assert!(app_file.active_buffer_id().is_some());

    let reopen_cfg = AppConfig {
        reopen_last_project: true,
        last_project: Some(dir.path().to_path_buf()),
        window_maximized: true,
        ..Default::default()
    };
    let app_reopen = TextCragApp::new_with_config(reopen_cfg, None, None, None, true);
    assert!(app_reopen.workspace.project_root.is_some());
    assert_eq!(app_reopen.runtime.startup_window_settle_frames, 5);

    // 2. GitInitRepo (without project root & with non-git temp dir)
    let mut init_app = TextCragApp::new(None, None, None, true);
    init_app.execute_action(&ctx, ActionId::GitInitRepo);
    assert!(init_app.runtime.status_msg.contains("Open a folder"));
    let plain_dir = TestTempDir::new();
    init_app.open_project_folder(plain_dir.path().to_path_buf(), true);
    assert!(init_app.vcs.git.is_none());
    init_app.execute_action(&ctx, ActionId::GitInitRepo);
    assert!(init_app.vcs.git.is_some());
    assert!(init_app.runtime.status_msg.contains("Initialized Git"));

    // 3. Open git project, edit files, test VCS actions, Diff tabs, Series, LocalHistory
    let mut app = TextCragApp::new(None, None, None, true);
    app.cfg.always_select_open_file = true;
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&dir.path().join("does_not_exist.rs"), None, None);
    assert!(app.runtime.status_msg.contains("Failed to open"));

    app.open_file_at(&main_rs, Some(1), Some(0));
    let main_bid = app.active_buffer_id().unwrap();
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        let mut cs = CaretSet::single(0);
        b.replace_all_text(
            "fn helper() {\n    let x = 999;\n    let y = 2;\n}\n\nfn main() {\n    helper();\n    alpha_fn();\n    let extra = 10;\n}\n",
            &mut cs,
        );
    }
    app.execute_action(&ctx, ActionId::SaveAll);

    // Git actions
    app.execute_action(&ctx, ActionId::GitCommit);
    app.execute_action(&ctx, ActionId::GitPush);
    assert!(app.modals.push_dialog.open);
    app.modals.push_dialog.open = false;
    app.execute_action(&ctx, ActionId::GitPull);
    assert!(app.modals.update_dialog.open);
    app.modals.update_dialog.open = false;
    app.execute_action(&ctx, ActionId::GitBranchesPopup);
    assert!(app.modals.branches_popup.open);
    app.modals.branches_popup.open = false;
    app.execute_action(&ctx, ActionId::GitStashChanges);
    assert!(app.modals.stash_dialog.open && !app.modals.stash_dialog.unstash_mode);
    app.modals.stash_dialog.open = false;
    app.execute_action(&ctx, ActionId::GitUnstashChanges);
    assert!(app.modals.stash_dialog.open && app.modals.stash_dialog.unstash_mode);
    app.modals.stash_dialog.open = false;

    // NextVcsChange / PrevVcsChange / GitShowBlame / GitRevertLines
    app.execute_action(&ctx, ActionId::NextVcsChange);
    app.execute_action(&ctx, ActionId::PrevVcsChange);
    app.execute_action(&ctx, ActionId::GitShowBlame);
    assert!(!app.vcs.blame_cache.is_empty());
    app.execute_action(&ctx, ActionId::GitShowBlame);

    // CompareFiles Branch 1: 2 files selected in project_tree
    app.panels.project_tree.selected = vec![main_rs.clone(), lib_rs.clone()];
    app.execute_action(&ctx, ActionId::CompareFiles);
    assert!(app.active_diff_tab_id().is_some());
    // Dedup check: comparing same pair reuses existing tab
    let cmp_did = app.active_diff_tab_id().unwrap();
    assert_eq!(app.open_compare_files(&main_rs, &lib_rs), cmp_did);
    app.panels.project_tree.selected.clear();

    // CompareFiles Branch 2: active tracked buffer -> Git HEAD vs Working + refresh_git_state updates clean tab
    app.open_file_at(&main_rs, Some(1), Some(0));
    app.execute_action(&ctx, ActionId::CompareFiles);
    let head_did = app.active_diff_tab_id().unwrap();
    app.refresh_git_state(); // exercises refresh of clean `git_head:` diff tab!

    // CompareFiles Branch 3: fallback picker on untitled buffer
    let unt = app.workspace.vfs.new_untitled("scratch.txt", "abc\n");
    app.open_buffer_in_active_group(unt);
    app.runtime.dialog_path_queue.push_back(lib_rs.clone());
    app.execute_action(&ctx, ActionId::CompareFiles);
    assert!(app.active_diff_tab_id().is_some());

    // CompareFileWithEditor (with active buffer AND with empty editor -> "vs Scratch")
    app.open_file_at(&main_rs, None, None);
    app.runtime.dialog_path_queue.push_back(lib_rs.clone());
    app.execute_action(&ctx, ActionId::CompareFileWithEditor);
    assert!(app.active_diff_tab_id().is_some());
    app.execute_action(&ctx, ActionId::CloseAllTabs);
    app.runtime.dialog_path_queue.push_back(lib_rs.clone());
    app.execute_action(&ctx, ActionId::CompareFileWithEditor);
    assert!(app.active_diff_tab_id().is_some());

    // CompareWithClipboard
    app.open_file_at(&main_rs, None, None);
    app.sync_clipboard_push(ClipboardPayload::plain("clipboard text\n".into()));
    app.execute_action(&ctx, ActionId::CompareWithClipboard);
    assert!(app.active_diff_tab_id().is_some());

    // apply_diff_changes shrinks buffer & clamps open tab caret (Bug 4 regression!)
    app.open_file_at(&main_rs, Some(5), Some(4));
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(80);
    }
    app.apply_diff_changes(head_did, main_rs.clone(), "short\n".into());
    let clamped_head = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .unwrap()
        .active_tab()
        .unwrap()
        .view
        .carets
        .primary()
        .head;
    assert!(
        clamped_head <= 6,
        "apply_diff_changes must clamp open tab carets"
    );

    // GitRevertLines on modified buffer
    app.execute_action(&ctx, ActionId::GitRevertLines);
    assert_eq!(app.runtime.status_msg, "Rolled back Git hunk");

    // step_diff_series: missing, no series, single-item, dirty guard, WorkingTree, Commit
    app.step_diff_series(DiffTabId(9999), 1);
    let s_did = app.open_diff_tab(DiffTabSpec {
        dedup_key: None,
        tab_title: "S".into(),
        tooltip: "S".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "a",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "b",
            editable: true,
        },
        target_right_path: None,
    });
    app.step_diff_series(s_did, 1); // no nav_series
    app.diff_merge.diff_tabs.get_mut(&s_did).unwrap().nav_series =
        Some(DiffFileSeries::WorkingTree {
            paths: vec![main_rs.clone()],
            index: 0,
        });
    app.step_diff_series(s_did, 1); // len <= 1

    // WorkingTree series with 2 paths
    app.diff_merge.diff_tabs.get_mut(&s_did).unwrap().nav_series =
        Some(DiffFileSeries::WorkingTree {
            paths: vec![main_rs.clone(), lib_rs.clone()],
            index: 0,
        });
    app.step_diff_series(s_did, 1);
    assert_eq!(
        app.diff_merge
            .diff_tabs
            .get(&s_did)
            .unwrap()
            .nav_series
            .as_ref()
            .unwrap()
            .index(),
        1
    );
    app.step_diff_series(s_did, -1);
    assert_eq!(
        app.diff_merge
            .diff_tabs
            .get(&s_did)
            .unwrap()
            .nav_series
            .as_ref()
            .unwrap()
            .index(),
        0
    );

    // Commit series with 2 paths
    let head_oid = ws.commit_graph(&crag_vcs::LogFilter::default(), 5).unwrap()[0]
        .oid
        .clone();
    app.diff_merge.diff_tabs.get_mut(&s_did).unwrap().nav_series = Some(DiffFileSeries::Commit {
        oid: head_oid,
        rel_paths: vec!["src/main.rs".into(), "src/lib.rs".into()],
        index: 0,
    });
    app.step_diff_series(s_did, 1);
    assert_eq!(
        app.diff_merge
            .diff_tabs
            .get(&s_did)
            .unwrap()
            .nav_series
            .as_ref()
            .unwrap()
            .index(),
        1
    );

    // Dirty guard on step_diff_series (switch back to editable WorkingTree diff so edit marks it dirty)
    {
        let d = app.diff_merge.diff_tabs.get_mut(&s_did).unwrap();
        d.right_editable = true;
        d.right_buf.read_only = false;
        d.target_right_path = Some(main_rs.clone());
        buf_prepend(&mut d.right_buf, "dirty");
    }
    app.step_diff_series(s_did, 1);
    assert!(app.runtime.status_msg.contains("unsaved diff edits"));
}

#[test]
fn git_confirm_modals_per_hunk_stage_log_body_and_history_rename() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();

    // 1. Destructive confirmation modal: RollbackFile Cancel leaves edit intact; Confirm rolls back
    std::fs::write(&main_rs, "fn main() { println!(\"changed\"); }\n").unwrap();
    app.refresh_git_state();
    let entry = app
        .panels
        .commit_pane
        .files
        .iter()
        .find(|f| f.rel_path == "src/main.rs")
        .cloned()
        .expect("modified main.rs");
    app.modals.pending_git_confirm = Some(PendingGitConfirm::RollbackFile {
        entry: entry.clone(),
    });
    assert!(click_label(&ctx, &mut app, "Cancel", 1400.0, 900.0));
    assert!(app.modals.pending_git_confirm.is_none());
    assert!(std::fs::read_to_string(&main_rs)
        .unwrap()
        .contains("changed"));

    app.modals.pending_git_confirm = Some(PendingGitConfirm::RollbackFile { entry });
    assert!(click_label(&ctx, &mut app, "Revert File", 1400.0, 900.0));
    assert!(app.runtime.status_msg.contains("Rolled back src/main.rs"));
    assert!(!std::fs::read_to_string(&main_rs)
        .unwrap()
        .contains("changed"));

    // Destructive confirmation modal: DeleteBranch Cancel vs Confirm
    ws.create_branch("temp-del-branch", None, false).unwrap();
    app.modals.pending_git_confirm = Some(PendingGitConfirm::DeleteBranch {
        name: "temp-del-branch".into(),
    });
    assert!(click_label(&ctx, &mut app, "Cancel", 1400.0, 900.0));
    assert!(ws
        .list_branches()
        .unwrap()
        .iter()
        .any(|b| b.name == "temp-del-branch"));
    app.modals.pending_git_confirm = Some(PendingGitConfirm::DeleteBranch {
        name: "temp-del-branch".into(),
    });
    assert!(click_label(&ctx, &mut app, "Delete Branch", 1400.0, 900.0));
    assert!(app
        .runtime
        .status_msg
        .contains("Deleted branch temp-del-branch"));
    assert!(!ws
        .list_branches()
        .unwrap()
        .iter()
        .any(|b| b.name == "temp-del-branch"));

    // 2. Per-hunk StageBufferHunk & UnstageBufferHunk update `.git/index` and `staged_hunks_cache`
    let mod_text = "fn helper() {\n    let x = 999;\n    let y = 2;\n}\n\nfn main() {\n    helper();\n    alpha_fn();\n}\n";
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        let mut cs = CaretSet::single(0);
        b.replace_all_text(mod_text, &mut cs);
    }
    std::fs::write(&main_rs, mod_text).unwrap();
    app.ensure_gutter_hunks_fresh(main_bid);
    let hunk0 = app.vcs.gutter_hunk_cache.get(&main_bid).unwrap().1[0].clone();
    let hid = hunk0.id;
    let mut disp = Vec::new();
    app.apply_split_ui_action(
        SplitUiAction::StageBufferHunk(main_bid, hunk0.selection.clone()),
        &mut disp,
    );
    assert!(
        app.vcs
            .staged_hunks_cache
            .get(&main_bid)
            .is_some_and(|s| s.contains(&hid)),
        "StageBufferHunk should record hunk as staged"
    );
    app.apply_split_ui_action(
        SplitUiAction::UnstageBufferHunk(main_bid, hunk0.selection),
        &mut disp,
    );
    assert!(
        !app.vcs
            .staged_hunks_cache
            .get(&main_bid)
            .is_some_and(|s| s.contains(&hid)),
        "UnstageBufferHunk should clear hunk from staged cache"
    );

    // 3. GitLogPane multi-line commit body rendering + async FilterGraph
    std::fs::write(&lib_rs, "pub fn alpha_fn() -> i32 {\n    99\n}\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "src/lib.rs".into(),
            selected_hunks: None,
        }],
        "Summary subject line\n\nDetailed body line for GitLogPane\nSecond detail line",
        false,
    )
    .unwrap();
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.refresh_git_state();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out_log = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        find_text_rect(&out_log, "Detailed body line for GitLogPane").is_some(),
        "GitLogPane commit details should render multi-line commit message body"
    );
    app.panels.git_log_pane.filter.text = "Summary subject".into();
    app.request_git_log_filter();
    assert_eq!(app.panels.git_log_pane.rows.len(), 1);
    assert!(app.panels.git_log_pane.rows[0]
        .summary
        .contains("Summary subject"));
}

#[test]
fn diff_ops_merge_dedup_all_resolve_paths_and_commit_series_stepping() {
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);

    // 1. open_merge_tab deduplication focuses existing tab instead of duplicating
    let out_file = dir.path().join("dedup_out.rs");
    let mid1 = app.open_merge_tab(
        "dedup.rs".into(),
        make_conflict_three_way_doc(),
        Some(out_file.clone()),
    );
    app.open_file_at(&main_rs, Some(0), Some(0));
    assert!(app.active_merge_tab_id().is_none());
    let mid2 = app.open_merge_tab(
        "dedup.rs".into(),
        make_conflict_three_way_doc(),
        Some(out_file.clone()),
    );
    assert_eq!(mid1, mid2);
    assert_eq!(app.active_merge_tab_id(), Some(mid1));

    let resolve_all_regions = |app: &mut TextCragApp, mid: MergeTabId| {
        if let Some(m) = app.diff_merge.merge_tabs.get_mut(&mid) {
            m.doc.apply_non_conflicting_changes();
            let cids: Vec<usize> = m
                .doc
                .regions
                .iter()
                .filter(|r| r.kind == crag_vcs::MergeRegionKind::Conflict)
                .map(|r| r.id)
                .collect();
            for cid in cids {
                m.doc.resolve_region(cid, MergeResolution::AcceptedLeft);
            }
            m.center_buf
                .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
        }
    };

    // 2. resolve_merge_tab: unresolved conflict is rejected, then succeeds once resolved
    let resolved_flag = Arc::new(AtomicBool::new(false));
    app.diff_merge.cli_merge_resolved = Some(Arc::clone(&resolved_flag));
    app.diff_merge.cli_merge_mode = true;
    assert!(!app.resolve_merge_tab(
        mid1,
        "dedup.rs".into(),
        Some(out_file.clone()),
        "should_not_write\n".into(),
    ));
    assert!(!resolved_flag.load(Ordering::Acquire));
    assert!(!app.diff_merge.pending_cli_close);
    assert!(!out_file.exists());
    assert!(app.runtime.status_msg.contains("remaining conflict"));

    resolve_all_regions(&mut app, mid1);
    assert!(app.resolve_merge_tab(
        mid1,
        "dedup.rs".into(),
        Some(out_file.clone()),
        "resolved_cli\n".into(),
    ));
    assert!(resolved_flag.load(Ordering::Acquire));
    assert!(app.runtime.allow_immediate_close);
    assert!(app.diff_merge.pending_cli_close);
    assert_eq!(
        std::fs::read_to_string(&out_file).unwrap(),
        "resolved_cli\n"
    );

    // 3. resolve_merge_tab: CLI output write error (writing to directory path)
    let mid_err = app.open_merge_tab("err.rs".into(), make_conflict_three_way_doc(), None);
    resolve_all_regions(&mut app, mid_err);
    assert!(!app.resolve_merge_tab(
        mid_err,
        "err.rs".into(),
        Some(dir.path().to_path_buf()),
        "text".into(),
    ));
    assert!(app.runtime.status_msg.contains("Merge save failed:"));

    // 4. resolve_merge_tab: Git conflict resolution reloads open VFS buffer!
    let default_branch = ws.current_branch();
    ws.create_branch("merge-side", None, true).unwrap();
    std::fs::write(&lib_rs, "pub fn alpha_fn() -> i32 { 200 }\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "src/lib.rs".into(),
            selected_hunks: None,
        }],
        "side change",
        false,
    )
    .unwrap();
    ws.checkout_branch(&default_branch).unwrap();
    std::fs::write(&lib_rs, "pub fn alpha_fn() -> i32 { 100 }\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "src/lib.rs".into(),
            selected_hunks: None,
        }],
        "main change",
        false,
    )
    .unwrap();
    let conflicts = ws.merge_branch("merge-side").unwrap();
    assert!(!conflicts.is_empty());
    app.open_file_at(&lib_rs, Some(0), Some(0));
    let lib_bid = app.active_buffer_id().unwrap();
    let doc = ws.load_three_way_conflict("src/lib.rs").unwrap();
    let mid_git = app.open_merge_tab("src/lib.rs".into(), doc, None);
    // Pending conflict must reject Git mark_conflict_resolved too
    assert!(!app.resolve_merge_tab(
        mid_git,
        "src/lib.rs".into(),
        None,
        "should_not_apply\n".into(),
    ));
    resolve_all_regions(&mut app, mid_git);
    assert!(app.resolve_merge_tab(
        mid_git,
        "src/lib.rs".into(),
        None,
        "pub fn alpha_fn() -> i32 { 300 }\n".into(),
    ));
    assert_eq!(app.runtime.status_msg, "Resolved conflict: src/lib.rs");
    assert_eq!(
        app.workspace.vfs.get(lib_bid).unwrap().text(),
        "pub fn alpha_fn() -> i32 { 300 }\n"
    );

    // 5. resolve_merge_tab: Git error branch & no-git/no-target branch
    assert!(!app.resolve_merge_tab(mid_err, "src".into(), None, "bad".into()));
    assert!(app.runtime.status_msg.contains("Resolve failed:"));

    let saved_git = app.vcs.git.take();
    assert!(!app.resolve_merge_tab(mid_err, "x.rs".into(), None, "x".into()));
    assert_eq!(
        app.runtime.status_msg,
        "No Git repository or output file target for merge tab"
    );
    app.vcs.git = saved_git;

    // 6. step_diff_series on DiffFileSeries::Commit (forward, wrap-around, and dirty guard)
    let rows = ws
        .commit_graph(&crag_vcs::LogFilter::default(), 10)
        .unwrap();
    let init_oid = rows
        .iter()
        .find(|r| r.summary == "Initial commit")
        .unwrap()
        .oid
        .clone();
    let (old0, new0) = ws.commit_file_diff(&init_oid, "src/main.rs").unwrap();
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some(format!("commit:{init_oid}:src/main.rs")),
        tab_title: "Diff: main.rs".into(),
        tooltip: "Commit diff".into(),
        left: DiffPaneSpec {
            label: "Parent".into(),
            text: &old0,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "Init".into(),
            text: &new0,
            editable: true,
        },
        target_right_path: None,
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.nav_series = Some(DiffFileSeries::Commit {
            oid: init_oid.clone(),
            rel_paths: vec!["src/main.rs".into(), "src/lib.rs".into()],
            index: 0,
        });
    }
    app.step_diff_series(did, 1);
    assert!(app
        .diff_merge
        .diff_tabs
        .get(&did)
        .unwrap()
        .tab_title
        .contains("lib.rs"));
    app.step_diff_series(did, -1);
    assert!(app
        .diff_merge
        .diff_tabs
        .get(&did)
        .unwrap()
        .tab_title
        .contains("main.rs"));

    // Dirty guard blocks series stepping
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.target_right_path = Some(main_rs.clone());
        d.right_editable = true;
        d.right_buf.read_only = false;
        buf_prepend(&mut d.right_buf, "// dirty\n");
    }
    app.step_diff_series(did, 1);
    assert!(app.runtime.status_msg.contains("unsaved diff edits"));
}

#[test]
fn extra_edge_paths_git_results_export_log_jsonc_and_compare_fallbacks() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let f1 = tmp.path().join("README");
    let f2 = tmp.path().join("other.txt");
    std::fs::write(&f1, "line a\nline b\n").unwrap();
    std::fs::write(&f2, "other content\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(tmp.path().to_path_buf(), true);

    // 1. ToggleLineComment on `.jsonc` uses `//` prefix
    let jsonc_bid = app
        .workspace
        .vfs
        .new_untitled("tsconfig.jsonc", "{ \"strict\": true }\n");
    app.open_buffer_in_active_group(jsonc_bid);
    app.execute_action(&ctx, ActionId::ToggleLineComment);
    assert!(app
        .workspace
        .vfs
        .get(jsonc_bid)
        .unwrap()
        .line_text_no_nl(0)
        .starts_with("//"));

    // 2. export_filtered_lines_to_new_tab edge cases: empty slice, out-of-range lines, extensionless file, and action with no filter
    app.open_file_at(&f1, Some(0), Some(0));
    let f1_bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ExportFilteredLinesToNewTab);
    assert_eq!(app.runtime.status_msg, "No active filter results to export");

    app.export_filtered_lines_to_new_tab(f1_bid, &[]);
    assert_eq!(app.runtime.status_msg, "No active filter results to export");

    app.export_filtered_lines_to_new_tab(f1_bid, &[999]);
    assert_eq!(app.runtime.status_msg, "No active filter results to export");

    app.export_filtered_lines_to_new_tab(f1_bid, &[0, 999]);
    let exp_bid = app.active_buffer_id().unwrap();
    assert_eq!(
        app.workspace.vfs.get(exp_bid).unwrap().title,
        "README (filtered).txt"
    );
    assert_eq!(app.workspace.vfs.get(exp_bid).unwrap().text(), "line a");

    // 3. CompareFiles fallback without git -> file picker dialog; and open_compare_file_with_editor with no active buffer
    app.open_file_at(&f1, Some(0), Some(0));
    app.runtime.dialog_path_queue.push_back(f2.clone());
    app.execute_action(&ctx, ActionId::CompareFiles);
    assert!(app.active_diff_tab_id().is_some());
    app.execute_action(&ctx, ActionId::CloseAllTabs);
    app.open_compare_file_with_editor(&f2);
    assert!(app
        .diff_merge
        .diff_tabs
        .get(&app.active_diff_tab_id().unwrap())
        .unwrap()
        .tab_title
        .contains("vs Scratch"));

    // 4. apply_git_result edge cases: stale generations, CommitFinished error, NetworkFinished Ok (empty & non-empty) + stale, GraphFiltered clamp
    let cur_repo = app.workers.git_repo_gen();
    let cur_filter = app.workers.git_filter_gen();

    app.apply_git_result(GitResult::CommitFinished {
        repo_gen: cur_repo.wrapping_add(1),
        amend: false,
        also_push: false,
        outcome: CommitOutcome::Failed("stale".into()),
    });
    assert!(!app.runtime.status_msg.contains("stale"));

    app.apply_git_result(GitResult::CommitFinished {
        repo_gen: cur_repo,
        amend: false,
        also_push: false,
        outcome: CommitOutcome::Failed("nothing to commit".into()),
    });
    assert_eq!(app.runtime.status_msg, "Commit error: nothing to commit");

    app.panels.commit_pane.message = "partial msg".into();
    app.apply_git_result(GitResult::CommitFinished {
        repo_gen: cur_repo,
        amend: false,
        also_push: false,
        outcome: CommitOutcome::IndexSyncFailed {
            commit_oid: "1234567890abcdef".into(),
            recovery: "run git reset --mixed HEAD".into(),
            detail: "rename failed".into(),
        },
    });
    assert!(app.panels.commit_pane.message.is_empty());
    assert!(app.runtime.status_msg.contains("1234567"));
    assert!(app.runtime.status_msg.contains("HEAD advanced"));
    assert!(app.runtime.status_msg.contains("Do not retry commit"));
    assert!(app
        .runtime
        .status_msg
        .contains("run git reset --mixed HEAD"));

    app.apply_git_result(GitResult::NetworkFinished {
        repo_gen: cur_repo.wrapping_add(1),
        op: "Fetch",
        result: Ok("ignored".into()),
    });
    assert!(!app.runtime.status_msg.contains("ignored"));

    app.apply_git_result(GitResult::NetworkFinished {
        repo_gen: cur_repo,
        op: "Fetch",
        result: Ok(String::new()),
    });
    assert_eq!(app.runtime.status_msg, "Fetch completed");

    app.apply_git_result(GitResult::NetworkFinished {
        repo_gen: cur_repo,
        op: "Pull",
        result: Ok("Fast-forward\nsecond line".into()),
    });
    assert_eq!(app.runtime.status_msg, "Fast-forward");

    app.panels.git_log_pane.selected_idx = 5;
    app.apply_git_result(GitResult::GraphFiltered {
        repo_gen: cur_repo,
        filter_gen: cur_filter.wrapping_add(1),
        rows: Vec::new(),
        selected_commit_oid: None,
        selected_commit_files: None,
    });
    assert_eq!(app.panels.git_log_pane.selected_idx, 5);

    app.apply_git_result(GitResult::GraphFiltered {
        repo_gen: cur_repo,
        filter_gen: cur_filter,
        rows: Vec::new(),
        selected_commit_oid: None,
        selected_commit_files: None,
    });
    assert_eq!(app.panels.git_log_pane.selected_idx, 0);

    app.apply_git_result(GitResult::GutterHunks {
        refresh_gen: app.workers.git_refresh_gen().wrapping_add(1),
        repo_gen: cur_repo,
        bid: f1_bid,
        version: 1,
        path: f1,
        fetched_head: None,
        hunks: Arc::from([]),
        staged_hunk_ids: HashSet::new(),
    });
}

#[test]
fn open_compare_file_with_editor_scratch_captures_left_disk_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("compare_target.txt");
    std::fs::write(&target, "original disk line\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    assert!(app.active_buffer_id().is_none());

    // Open Compare File with Editor when no buffer is active (Scratch branch).
    app.open_compare_file_with_editor(&target);
    let did = app.active_diff_tab_id().expect("diff tab opened");
    let diff = app.diff_merge.diff_tabs.get(&did).unwrap();
    assert!(
        diff.target_left_disk_snapshot.is_some(),
        "Scratch branch of open_compare_file_with_editor must capture target_left_disk_snapshot"
    );
    assert_eq!(diff.target_left_path.as_deref(), Some(target.as_path()));

    // Mutate target on disk externally and edit left pane -> applying left must detect external change!
    std::fs::write(&target, "external disk edit\n").unwrap();
    let did_res = app.apply_diff_changes(did, target.clone(), "stale left edit\n".into());
    assert!(
        !did_res,
        "left apply must reject overwriting externally modified target file"
    );
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "external disk edit\n"
    );
}

#[test]
fn save_all_saves_resolved_merge_tab_and_reports_unresolved_merge_tab() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let out_file = tmp.path().join("merged_save_all.rs");

    let mut app = TextCragApp::new(None, None, None, true);
    let mid = app.open_merge_tab(
        "merged_save_all.rs".into(),
        make_conflict_three_way_doc(),
        Some(out_file.clone()),
    );
    // Make merge tab dirty while still having unresolved conflict.
    if let Some(m) = app.diff_merge.merge_tabs.get_mut(&mid) {
        let next = format!("// draft\n{}", m.center_buf.text());
        m.center_buf
            .replace_all_text(&next, &mut m.center_view.carets);
        assert!(m.is_dirty());
        assert!(m.doc.unresolved_conflict_count() > 0);
    }

    // 1. SaveAll while conflicts remain must NOT write file and must report unresolved status.
    app.execute_action(&ctx, ActionId::SaveAll);
    assert!(!out_file.exists());
    assert!(app.diff_merge.merge_tabs.contains_key(&mid));
    assert!(
        app.runtime.status_msg.contains("remaining conflict"),
        "expected remaining-conflict message, got: {}",
        app.runtime.status_msg
    );

    // 2. Once all conflicts are resolved, SaveAll writes the merged output and closes the merge tab.
    if let Some(m) = app.diff_merge.merge_tabs.get_mut(&mid) {
        m.doc.apply_non_conflicting_changes();
        let cids: Vec<usize> = m
            .doc
            .regions
            .iter()
            .filter(|r| r.kind == crag_vcs::MergeRegionKind::Conflict)
            .map(|r| r.id)
            .collect();
        for cid in cids {
            m.doc.resolve_region(cid, MergeResolution::AcceptedLeft);
        }
        m.center_buf
            .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
        assert!(m.is_dirty());
    }
    app.execute_action(&ctx, ActionId::SaveAll);
    assert!(
        out_file.exists(),
        "SaveAll must save resolved dirty merge tab to its destination file"
    );
    assert!(!app.diff_merge.merge_tabs.contains_key(&mid));
}

#[test]
fn cache_invalidation_on_git_refresh_reload_reset_pull_rollback_and_tree_crud() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();

    // (a) refresh_git_state invalidates staged_hunks_cache, blame_cache, and blame_versions.
    app.vcs
        .staged_hunks_cache
        .insert(bid, Arc::new(HashSet::from([0])));
    app.vcs
        .blame_cache
        .insert(main_rs.clone(), Vec::new().into());
    app.vcs.blame_versions.insert(main_rs.clone(), (1, 42));
    app.refresh_git_state();
    assert!(app.vcs.staged_hunks_cache.is_empty());
    assert!(app.vcs.blame_cache.is_empty());
    assert!(app.vcs.blame_versions.is_empty());

    // Helper to prime a buffer's find bar match cache and syntax caches.
    let prime_find_and_syntax = |app: &mut TextCragApp| {
        app.ensure_syntax_fresh(bid);
        assert!(app.syntax.syntax_cache.contains_key(&bid));
        assert!(app.syntax.syntax_lang_cache.contains_key(&bid));
        if let Some(grp) = app
            .workspace
            .splits
            .find_group_mut(app.workspace.active_group_id)
        {
            if let Some(tab) = grp.active_tab_mut() {
                tab.view.find_bar.open = true;
                tab.view.find_bar.opts.query = "fn".into();
                let buf = app.workspace.vfs.get(bid).unwrap();
                let snap = app.syntax.syntax_cache.get(&bid).map(Arc::as_ref);
                tab.view.find_bar.sync_if_stale(buf, snap);
                assert!(tab.view.find_bar.is_cache_valid());
            }
        }
    };
    let find_cache_invalidated = |app: &TextCragApp| -> bool {
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .is_some_and(|t| !t.view.find_bar.is_cache_valid())
    };

    // (b) ReloadAllFromDisk invalidates find bars for reloaded buffers.
    prime_find_and_syntax(&mut app);
    std::fs::write(&main_rs, "fn reloaded_fn() {}\n").unwrap();
    app.execute_action(&ctx, ActionId::ReloadAllFromDisk);
    assert!(
        find_cache_invalidated(&app),
        "ReloadAllFromDisk must invalidate find bar caches for reloaded buffers"
    );

    // (c) NetworkFinished (Pull) invalidates syntax_cache, syntax_lang_cache, and find bars.
    prime_find_and_syntax(&mut app);
    app.apply_git_result(GitResult::NetworkFinished {
        repo_gen: app.workers.git_repo_gen(),
        op: "Pull",
        result: Ok("Already up to date".into()),
    });
    assert!(!app.syntax.syntax_cache.contains_key(&bid));
    assert!(!app.syntax.syntax_lang_cache.contains_key(&bid));
    assert!(find_cache_invalidated(&app));

    // (d) ResetHard modal confirm invalidates syntax_cache, syntax_lang_cache, and find bars.
    let head_oid = ws.commit_graph(&crag_vcs::LogFilter::default(), 1).unwrap()[0]
        .oid
        .clone();
    std::fs::write(&main_rs, "fn reset_target_marker() {}\n").unwrap();
    app.execute_action(&ctx, ActionId::ReloadAllFromDisk);
    app.ensure_syntax_fresh(bid);
    if let Some(grp) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        if let Some(tab) = grp.active_tab_mut() {
            tab.view.find_bar.open = true;
            tab.view.find_bar.opts.query = "reset_target_marker".into();
            let buf = app.workspace.vfs.get(bid).unwrap();
            let snap = app.syntax.syntax_cache.get(&bid).map(Arc::as_ref);
            tab.view.find_bar.sync_if_stale(buf, snap);
            assert_eq!(tab.view.find_bar.matches.len(), 1);
        }
    }
    app.modals.pending_git_confirm = Some(PendingGitConfirm::ResetHard {
        oid: head_oid.clone(),
        short_oid: head_oid[..7.min(head_oid.len())].to_string(),
    });
    assert!(click_label(&ctx, &mut app, "Reset Hard", 1400.0, 900.0));
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .text()
            .contains("fn helper()"),
        "ResetHard must restore HEAD content"
    );
    assert!(
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .is_some_and(|t| t.view.find_bar.matches.is_empty()),
        "ResetHard must invalidate stale find bar matches"
    );

    // (e) RollbackFile invalidates syntax_lang_cache, find bars, and clamps open carets.
    std::fs::write(&main_rs, "fn rollback_marker() {}\n").unwrap();
    app.execute_action(&ctx, ActionId::ReloadAllFromDisk);
    app.ensure_syntax_fresh(bid);
    if let Some(grp) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        if let Some(tab) = grp.active_tab_mut() {
            tab.view.carets = CaretSet::single(10);
            tab.view.find_bar.open = true;
            tab.view.find_bar.opts.query = "rollback_marker".into();
            let buf = app.workspace.vfs.get(bid).unwrap();
            let snap = app.syntax.syntax_cache.get(&bid).map(Arc::as_ref);
            tab.view.find_bar.sync_if_stale(buf, snap);
            assert_eq!(tab.view.find_bar.matches.len(), 1);
        }
    }
    let entry = crag_vcs::ChangedFileEntry {
        rel_path: "src/main.rs".into(),
        abs_path: main_rs.clone(),
        status: FileVcsStatus::Modified,
        is_staged: false,
        has_unstaged: true,
        head_text: String::new(),
        working_text: String::new(),
        hunks: Vec::new(),
    };
    app.modals.pending_git_confirm = Some(PendingGitConfirm::RollbackFile { entry });
    assert!(click_label(&ctx, &mut app, "Revert File", 1400.0, 900.0));
    assert!(
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .is_some_and(|t| t.view.find_bar.matches.is_empty()),
        "RollbackFile must invalidate stale find bar matches"
    );
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .text()
            .contains("fn helper()"),
        "RollbackFile must restore HEAD content"
    );

    // (f) project_tree created_file / deleted_file updates workspace_index.
    let _ = lib_rs;
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.project_tree.file_op_modal = Some(FileOpModal::NewFile {
        parent_dir: dir.path().join("src"),
        name: "brand_new_indexed.rs".into(),
    });
    assert!(click_label(&ctx, &mut app, "Create", 1400.0, 900.0));
    let created_path = dir.path().join("src").join("brand_new_indexed.rs");
    assert!(created_path.exists());
    assert!(
        !app.workspace
            .workspace_index
            .search_files("brand_new_indexed", 10)
            .is_empty(),
        "creating a file via project_tree must add it to workspace_index"
    );

    app.panels.project_tree.file_op_modal = Some(FileOpModal::ConfirmDelete {
        target: created_path.clone(),
    });
    assert!(click_label(&ctx, &mut app, "Delete", 1400.0, 900.0));
    assert!(!created_path.exists());
    assert!(
        app.workspace
            .workspace_index
            .search_files("brand_new_indexed", 10)
            .is_empty(),
        "deleting a file via project_tree must remove it from workspace_index"
    );
}

#[test]
fn hunk_staging_preserves_bomless_utf16_blocks_lossy_and_stages_dirty_diff_pane() {
    let (dir, _main_rs, _lib_rs, ws) = make_git_project();
    let utf16_path = dir.path().join("utf16_nobom.txt");
    let latin1_path = dir.path().join("latin1_hunk.txt");
    let diff_path = dir.path().join("diff_dirty.txt");

    let utf16_head = FileEncoding::Utf16Le.encode_with_bom("alpha\nbeta\n", false);
    assert_eq!(
        &utf16_head[..2],
        b"a\x00",
        "head fixture must be BOM-less UTF-16LE"
    );
    std::fs::write(
        dir.path().join(".editorconfig"),
        "root = true\n[utf16_nobom.txt]\ncharset = utf-16le\n",
    )
    .unwrap();
    std::fs::write(&utf16_path, &utf16_head).unwrap();
    std::fs::write(&latin1_path, b"caf\xe9\nline2\n").unwrap();
    std::fs::write(&diff_path, "one\ntwo\n").unwrap();

    ws.commit_partial(
        &[
            PartialCommitFile {
                rel_path: "utf16_nobom.txt".into(),
                selected_hunks: None,
            },
            PartialCommitFile {
                rel_path: "latin1_hunk.txt".into(),
                selected_hunks: None,
            },
            PartialCommitFile {
                rel_path: "diff_dirty.txt".into(),
                selected_hunks: None,
            },
        ],
        "Add encoding and diff fixtures",
        false,
    )
    .unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);

    // 1. buffer_hunk_action_info preserves BOM-less UTF-16LE vs BOM UTF-16LE accurately.
    app.open_file_at(&utf16_path, None, None);
    let utf16_bid = app.active_buffer_id().unwrap();
    {
        let b = app.workspace.vfs.get_mut(utf16_bid).unwrap();
        assert_eq!(b.encoding, FileEncoding::Utf16Le);
        assert!(!b.utf16_bom);
        let mut cs = CaretSet::single(0);
        b.replace_all_text("alpha\nbeta_edited\n", &mut cs);
        assert!(b.is_dirty());
        let info_nobom = split_canvas::buffer_hunk_action_info(b).unwrap().unwrap();
        assert_eq!(
            info_nobom.dirty_bytes.as_deref(),
            Some(
                FileEncoding::Utf16Le
                    .encode_with_bom("alpha\nbeta_edited\n", false)
                    .as_slice()
            ),
            "dirty BOM-less UTF-16LE buffer must not gain a spurious BOM in buffer_hunk_action_info"
        );
        b.utf16_bom = true;
        let info_with_bom = split_canvas::buffer_hunk_action_info(b).unwrap().unwrap();
        assert_eq!(
            info_with_bom.dirty_bytes.as_deref(),
            Some(
                FileEncoding::Utf16Le
                    .encode_with_bom("alpha\nbeta_edited\n", true)
                    .as_slice()
            ),
            "dirty BOM UTF-16LE buffer must preserve its BOM in buffer_hunk_action_info"
        );
    }

    // 2. StageBufferHunk on dirty Latin-1 buffer containing unrepresentable emoji is rejected.
    let mut dispatched = Vec::new();
    app.open_file_at(&latin1_path, None, None);
    let latin1_bid = app.active_buffer_id().unwrap();
    {
        let b = app.workspace.vfs.get_mut(latin1_bid).unwrap();
        b.encoding = FileEncoding::Iso8859_1;
        let mut cs = CaretSet::single(0);
        b.replace_all_text("café\nline2 🚀\n", &mut cs);
    }
    let l1_doc = crag_vcs::compute_diff("café\nline2\n", "café\nline2 🚀\n");
    let l1_hunk = l1_doc
        .hunks
        .iter()
        .find(|h| h.kind != crag_vcs::HunkKind::Unchanged)
        .unwrap();
    let l1_sel =
        crag_vcs::HunkSelection::from_diff_hunk("café\nline2\n", "café\nline2 🚀\n", l1_hunk);
    app.apply_split_ui_action(
        SplitUiAction::StageBufferHunk(latin1_bid, l1_sel),
        &mut dispatched,
    );
    assert!(
        app.runtime.status_msg.contains("Cannot stage/unstage hunk"),
        "lossy encoding must block hunk staging: {}",
        app.runtime.status_msg
    );
    let l1_idx = git_cmd()
        .current_dir(dir.path())
        .args(["cat-file", "blob", ":0:latin1_hunk.txt"])
        .output()
        .unwrap();
    assert_eq!(l1_idx.stdout, b"caf\xe9\nline2\n");

    // 3. StageDiffHunk / UnstageDiffHunk on dirty diff right pane stages the edited pane bytes.
    std::fs::write(&diff_path, "one\ntwo_disk\n").unwrap();
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some(format!("git_head:{}", diff_path.display())),
        tab_title: "Diff: diff_dirty.txt".into(),
        tooltip: "Diff: diff_dirty.txt".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "one\ntwo\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "Working".into(),
            text: "one\ntwo_disk\n",
            editable: true,
        },
        target_right_path: Some(diff_path.clone()),
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.is_working_tree_git_diff = true;
        d.right_buf
            .replace_all_text("one\ntwo_unsaved_pane\n", &mut d.right_view.carets);
    }
    let diff_doc = crag_vcs::compute_diff("one\ntwo\n", "one\ntwo_unsaved_pane\n");
    let diff_hunk = diff_doc
        .hunks
        .iter()
        .find(|h| h.kind != crag_vcs::HunkKind::Unchanged)
        .unwrap();
    let diff_sel =
        crag_vcs::HunkSelection::from_diff_hunk("one\ntwo\n", "one\ntwo_unsaved_pane\n", diff_hunk);
    app.apply_split_ui_action(
        SplitUiAction::StageDiffHunk(did, diff_path.clone(), diff_sel.clone()),
        &mut dispatched,
    );
    let staged_idx = git_cmd()
        .current_dir(dir.path())
        .args(["cat-file", "blob", ":0:diff_dirty.txt"])
        .output()
        .unwrap();
    assert_eq!(
        staged_idx.stdout, b"one\ntwo_unsaved_pane\n",
        "StageDiffHunk must stage dirty right-pane bytes rather than stale disk bytes"
    );

    app.apply_split_ui_action(
        SplitUiAction::UnstageDiffHunk(did, diff_path.clone(), diff_sel),
        &mut dispatched,
    );
    let unstaged_idx = git_cmd()
        .current_dir(dir.path())
        .args(["cat-file", "blob", ":0:diff_dirty.txt"])
        .output()
        .unwrap();
    assert_eq!(unstaged_idx.stdout, b"one\ntwo\n");
}

#[test]
fn pure_diff_ops_path_remap_target_side_and_series_stepping() {
    use crate::app::diff_ops::helpers::{
        is_fixed_diff_pane_label, normalize_eol_for_write, remap_dedup_key, remap_diff_pane_label,
        remap_path_with_prefix, select_diff_target_side, step_series_index,
    };
    use std::path::{Path, PathBuf};

    let old_dir = crag_core::canonicalize_loose(Path::new("/proj/old_dir"));
    let new_dir = crag_core::canonicalize_loose(Path::new("/proj/new_dir"));
    assert_eq!(
        remap_path_with_prefix(Path::new("/proj/old_dir/sub/a.rs"), &old_dir, &new_dir),
        Some(new_dir.join("sub").join("a.rs"))
    );
    assert_eq!(
        remap_path_with_prefix(Path::new("/proj/old_dir"), &old_dir, &new_dir),
        Some(new_dir.clone())
    );
    assert_eq!(
        remap_path_with_prefix(Path::new("/proj/other/a.rs"), &old_dir, &new_dir),
        None
    );

    assert!(is_fixed_diff_pane_label("HEAD"));
    assert!(is_fixed_diff_pane_label("Parent (old.rs)"));
    assert!(!is_fixed_diff_pane_label("src/main.rs"));

    assert_eq!(
        remap_diff_pane_label(
            "HEAD",
            Path::new("/proj/a.rs"),
            Path::new("/proj/b.rs"),
            Some(Path::new("/proj"))
        ),
        None
    );
    assert_eq!(
        remap_diff_pane_label(
            "a.rs",
            Path::new("/proj/a.rs"),
            Path::new("/proj/b.rs"),
            Some(Path::new("/proj"))
        ),
        Some("b.rs".into())
    );
    assert_eq!(
        remap_diff_pane_label(
            "old/a.rs",
            Path::new("/proj/old/a.rs"),
            Path::new("/proj/new/a.rs"),
            Some(Path::new("/proj"))
        ),
        Some("new/a.rs".into())
    );

    assert_eq!(
        remap_dedup_key("compare:/a/old:/b", "/a/old", "/a/new", "/a/old", "/a/new"),
        "compare:/a/new:/b"
    );

    assert_eq!(
        select_diff_target_side(true, false, false, false),
        Some(true)
    );
    assert_eq!(
        select_diff_target_side(false, true, false, false),
        Some(false)
    );
    assert_eq!(select_diff_target_side(true, true, true, false), Some(true));
    assert_eq!(
        select_diff_target_side(true, true, false, true),
        Some(false)
    );
    assert_eq!(select_diff_target_side(false, false, true, true), None);

    assert_eq!(step_series_index(0, 0, 1), None);
    assert_eq!(step_series_index(0, 1, 1), None);
    assert_eq!(step_series_index(0, 3, -1), Some(2));
    assert_eq!(step_series_index(2, 3, 1), Some(0));

    assert_eq!(normalize_eol_for_write("a\nb", LineEnding::Lf), "a\nb");
    assert_eq!(normalize_eol_for_write("a\nb", LineEnding::CrLf), "a\r\nb");
    assert_eq!(normalize_eol_for_write("a\nb", LineEnding::Cr), "a\rb");
    let _ = PathBuf::new();
}

#[test]
fn pure_diff_ops_merge_expected_state_and_write_warnings() {
    use crate::app::diff_ops::helpers::{
        build_merge_write_warning, build_repo_merge_write_warning, compute_merge_expected_state,
    };
    use crate::popups::diff_and_merge::MergeDestinationWarningKind;
    use crag_core::{CheckedWriteError, DiskSnapshot, ExpectedDiskState};
    use std::path::Path;

    let tmp = TestTempDir::new();
    let dest = tmp.path().join("merged.txt");
    let other = tmp.path().join("other.txt");
    std::fs::write(&dest, "v1").unwrap();
    let snap = DiskSnapshot::capture_from_path(&dest).unwrap().unwrap();
    let dest_canon = crag_core::canonicalize_loose(&dest);

    assert_eq!(
        compute_merge_expected_state(
            &dest_canon,
            Some((dest.clone(), ExpectedDiskState::Missing)),
            None,
            None,
        ),
        ExpectedDiskState::Missing
    );
    assert!(matches!(
        compute_merge_expected_state(
            &dest_canon,
            Some((other.clone(), ExpectedDiskState::Missing)),
            None,
            None,
        ),
        ExpectedDiskState::CaptureFailed(_)
    ));
    assert_eq!(
        compute_merge_expected_state(
            &dest_canon,
            None,
            Some(&dest),
            Some(ExpectedDiskState::Snapshot(snap.clone())),
        ),
        ExpectedDiskState::Snapshot(snap.clone())
    );
    assert!(matches!(
        compute_merge_expected_state(&dest_canon, None, Some(&other), None),
        ExpectedDiskState::CaptureFailed(_)
    ));

    let w_del = build_merge_write_warning(
        Path::new("merged.txt"),
        &ExpectedDiskState::Snapshot(snap.clone()),
        &CheckedWriteError::ExternalChange { current: None },
    );
    assert!(matches!(
        w_del.kind,
        MergeDestinationWarningKind::ExternalChange {
            observed: ExpectedDiskState::Missing,
            ..
        }
    ));

    let w_app = build_merge_write_warning(
        Path::new("merged.txt"),
        &ExpectedDiskState::Missing,
        &CheckedWriteError::ExternalChange {
            current: Some(snap.clone()),
        },
    );
    match w_app.kind {
        MergeDestinationWarningKind::ExternalChange { summary, .. } => {
            assert!(summary.contains("appeared on disk"));
        }
        other => panic!("unexpected warning kind: {other:?}"),
    }

    let w_repo = build_repo_merge_write_warning(
        Path::new("merged.txt"),
        &ExpectedDiskState::Snapshot(snap),
        ExpectedDiskState::Missing,
        "deleted",
    );
    assert!(matches!(
        w_repo.kind,
        MergeDestinationWarningKind::ExternalChange {
            observed: ExpectedDiskState::Missing,
            ..
        }
    ));
}

#[test]
fn step_diff_series_refreshes_target_right_baseline_without_false_conflict() {
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let head_main = ws.head_file_content(&main_rs).unwrap();
    let mod_main = "fn main() { println!(\"mod_main\"); }\n";
    std::fs::write(&main_rs, mod_main).unwrap();
    std::fs::write(&lib_rs, "pub fn lib_v2() -> i32 { 2 }\n").unwrap();

    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.refresh_git_state();

    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some(format!("git_head:{}", main_rs.display())),
        tab_title: "Diff: main.rs".into(),
        tooltip: "Diff: main.rs".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: &head_main,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "Working".into(),
            text: mod_main,
            editable: true,
        },
        target_right_path: Some(main_rs.clone()),
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.is_working_tree_git_diff = true;
        d.nav_series = Some(DiffFileSeries::WorkingTree {
            paths: vec![main_rs, lib_rs.clone()],
            index: 0,
        });
    }

    // Step from main.rs -> lib.rs, then edit and save lib.rs from the diff tab.
    app.step_diff_series(did, 1);
    let edited_lib = "pub fn lib_v3() -> i32 { 3 }\n".to_string();
    app.apply_diff_changes(did, lib_rs.clone(), edited_lib.clone());

    assert!(
        app.diff_merge.merge_tabs.is_empty(),
        "stepping diff series must update target_right_baseline rather than raising false 3-way conflict"
    );
    assert_eq!(std::fs::read_to_string(&lib_rs).unwrap(), edited_lib);
}
