use super::harness::*;
use crate::app::split_canvas::SplitUiAction;
use crate::app::*;
use crate::popups::diff_and_merge::{DiffFileSeries, DiffPaneSpec, DiffTabSpec};
use crate::tool_windows::project_tree::FileOpModal;
use crag_core::{ActionId, FileEncoding, LineEnding, SessionState};
use crag_vcs::{MergeResolution, PartialCommitFile, ThreeWayDocument};
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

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
fn pending_merges_rejected_until_resolved_for_cli_and_git() {
    let ctx = crate::theme::test_egui_ctx();

    // 1. Standalone CLI merge scenario: conflict on `color` + independent incoming edit on `footer`
    let base = "top\ncolor=blue\ncontext one\ncontext two\nfooter=old\n";
    let local = "top\ncolor=green\ncontext one\ncontext two\nfooter=old\n";
    let remote = "top\ncolor=red\ncontext one\ncontext two\nfooter=new\n";

    let tmp = tempfile::tempdir().unwrap();
    let merged_out = tmp.path().join("merged.txt");
    let sentinel = "ORIGINAL_MERGED_CONTENT\n";
    std::fs::write(&merged_out, sentinel).unwrap();

    let mut cli_app = TextCragApp::new(None, None, None, true);
    let cli_flag = Arc::new(AtomicBool::new(false));
    cli_app.diff_merge.cli_merge_mode = true;
    cli_app.diff_merge.cli_merge_resolved = Some(Arc::clone(&cli_flag));
    let cli_doc = ThreeWayDocument::from_three_blobs(base, local, remote);
    let cli_mid = cli_app.open_merge_tab("merged.txt".into(), cli_doc, Some(merged_out.clone()));

    // With conflict and incoming edit pending, clicking "Save Resolved" must be rejected
    let _ = click_label(&ctx, &mut cli_app, "Save Resolved", 1400.0, 900.0);
    assert_eq!(std::fs::read_to_string(&merged_out).unwrap(), sentinel);
    assert!(!cli_flag.load(Ordering::Acquire));
    assert!(!cli_app.diff_merge.pending_cli_close);
    assert_eq!(cli_app.active_merge_tab_id(), Some(cli_mid));

    // Choosing only local color while incoming edit is still pending must still reject saving
    if let Some(m) = cli_app.diff_merge.merge_tabs.get_mut(&cli_mid) {
        let cid = m
            .doc
            .regions
            .iter()
            .find(|r| r.kind == crag_vcs::MergeRegionKind::Conflict)
            .unwrap()
            .id;
        m.doc.resolve_region(cid, MergeResolution::AcceptedLeft);
        m.center_buf
            .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
    }
    let _ = click_label(&ctx, &mut cli_app, "Save Resolved", 1400.0, 900.0);
    assert_eq!(std::fs::read_to_string(&merged_out).unwrap(), sentinel);
    assert!(!cli_flag.load(Ordering::Acquire));
    assert_eq!(cli_app.active_merge_tab_id(), Some(cli_mid));

    // Apply the independent incoming edit, then Save Resolved succeeds with color=green & footer=new
    assert!(click_label(
        &ctx,
        &mut cli_app,
        "Apply Non-Conflicting Changes",
        1400.0,
        900.0,
    ));
    assert!(click_label(
        &ctx,
        &mut cli_app,
        "Save Resolved",
        1400.0,
        900.0
    ));
    assert!(cli_flag.load(Ordering::Acquire));
    assert!(cli_app.runtime.allow_immediate_close);
    assert!(cli_app.active_merge_tab_id().is_none());
    let cli_saved = std::fs::read_to_string(&merged_out).unwrap();
    assert!(cli_saved.contains("color=green"));
    assert!(cli_saved.contains("footer=new"));
    assert!(!cli_saved.contains("color=blue"));
    assert!(!cli_saved.contains("footer=old"));

    // 2. Git resolver scenario: unmerged index entries and working file remain intact on rejection
    let (dir, _, _, ws) = make_git_project();
    let cfg_path = dir.path().join("settings.ini");
    std::fs::write(&cfg_path, base).unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "settings.ini".into(),
            selected_hunks: None,
        }],
        "base settings",
        false,
    )
    .unwrap();
    let main_branch = ws.current_branch();
    ws.create_branch("incoming", None, true).unwrap();
    std::fs::write(&cfg_path, remote).unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "settings.ini".into(),
            selected_hunks: None,
        }],
        "incoming edits",
        false,
    )
    .unwrap();
    ws.checkout_branch(&main_branch).unwrap();
    std::fs::write(&cfg_path, local).unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "settings.ini".into(),
            selected_hunks: None,
        }],
        "local edits",
        false,
    )
    .unwrap();
    let conflicts = ws.merge_branch("incoming").unwrap();
    assert!(conflicts.iter().any(|c| c == "settings.ini"));
    let conflict_before = std::fs::read_to_string(&cfg_path).unwrap();

    let mut git_app = TextCragApp::new(None, None, None, true);
    git_app.open_project_folder(dir.path().to_path_buf(), true);
    let git_doc = ws.load_three_way_conflict("settings.ini").unwrap();
    let git_mid = git_app.open_merge_tab("settings.ini".into(), git_doc, None);

    // Attempt to resolve while pending -> working file and Git unmerged index remain intact
    let _ = click_label(&ctx, &mut git_app, "Apply & Mark Resolved", 1400.0, 900.0);
    assert_eq!(std::fs::read_to_string(&cfg_path).unwrap(), conflict_before);
    assert_eq!(git_app.active_merge_tab_id(), Some(git_mid));
    assert!(
        ws.changed_files()
            .iter()
            .any(|f| f.rel_path == "settings.ini" && f.status == FileVcsStatus::Conflicted),
        "Git index must keep unmerged conflict entries intact after rejected resolve"
    );

    // Choose local color and apply incoming edit -> Apply & Mark Resolved stages color=green & footer=new
    if let Some(m) = git_app.diff_merge.merge_tabs.get_mut(&git_mid) {
        let cid = m
            .doc
            .regions
            .iter()
            .find(|r| r.kind == crag_vcs::MergeRegionKind::Conflict)
            .unwrap()
            .id;
        m.doc.resolve_region(cid, MergeResolution::AcceptedLeft);
        m.center_buf
            .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
    }
    assert!(click_label(
        &ctx,
        &mut git_app,
        "Apply Non-Conflicting Changes",
        1400.0,
        900.0,
    ));
    assert!(click_label(
        &ctx,
        &mut git_app,
        "Apply & Mark Resolved",
        1400.0,
        900.0,
    ));
    assert!(git_app.active_merge_tab_id().is_none());
    let git_saved = std::fs::read_to_string(&cfg_path).unwrap();
    assert!(git_saved.contains("color=green"));
    assert!(git_saved.contains("footer=new"));
    assert!(
        !ws.changed_files()
            .iter()
            .any(|f| f.rel_path == "settings.ini" && f.status == FileVcsStatus::Conflicted),
        "resolved file should no longer have unmerged index entries"
    );
}

#[test]
fn committing_one_file_leaves_unchecked_draft_dirty() {
    let ctx = crate::theme::test_egui_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();

    let cfg = AppConfig {
        auto_save_on_focus_loss: false,
        auto_save_idle_enabled: false,
        keymap_onboarded: true,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);

    // Open both files; modify main.rs on disk (will be committed) and make an unsaved draft in lib.rs
    let lib_disk_before = std::fs::read_to_string(&lib_rs).unwrap();
    app.open_file_at(&lib_rs, Some(0), Some(0));
    let lib_bid = app.active_buffer_id().unwrap();
    app.open_file_at(&main_rs, Some(0), Some(0));
    std::fs::write(&main_rs, "fn main() { println!(\"committed\"); }\n").unwrap();

    // Unsaved edit in lib.rs in memory (with Auto-Save OFF)
    if let Some(b) = app.workspace.vfs.get_mut(lib_bid) {
        let mut cs = CaretSet::single(0);
        let _ = crag_core::edit_ops::insert_text(b, &mut cs, "// UNSAVED DRAFT\n", false);
    }
    assert!(app.workspace.vfs.get(lib_bid).unwrap().is_dirty());

    // Open Commit panel, refresh Git state, leave lib.rs unchecked, check only src/main.rs
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.refresh_git_state();
    app.panels.commit_pane.set_all_checked(false);
    let main_entry = app
        .panels
        .commit_pane
        .files
        .iter()
        .find(|f| f.rel_path == "src/main.rs")
        .cloned()
        .expect("src/main.rs should be listed in Commit pane");
    app.panels.commit_pane.set_entry_checked(&main_entry, true);
    app.panels.commit_pane.message = "Commit main only".into();

    assert!(click_label(&ctx, &mut app, "Commit", 1400.0, 900.0));

    // Unchecked draft lib.rs MUST stay dirty in memory and untouched on disk!
    assert!(
        app.workspace.vfs.get(lib_bid).unwrap().is_dirty(),
        "unchecked draft must stay dirty when Auto-Save is off"
    );
    assert_eq!(
        std::fs::read_to_string(&lib_rs).unwrap(),
        lib_disk_before,
        "unchecked draft must not be flushed to disk when committing another file"
    );
    assert!(ws
        .head_commit_info()
        .is_some_and(|(_, m)| m.contains("Commit main only")));
}

#[test]
fn split_unsplit_stale_diff_apply_and_compare_clipboard_regressions() {
    let ctx = crate::theme::test_egui_ctx();
    let make_app = || {
        let cfg = AppConfig {
            auto_save_idle_enabled: false,
            auto_save_on_focus_loss: false,
            keymap_onboarded: true,
            ensure_final_newline: false,
            ..Default::default()
        };
        TextCragApp::new_with_config(cfg, None, None, None, true)
    };

    // Bug 01: Unsplit preserves exclusive dirty tab in surviving pane
    let tmp = tempfile::tempdir().unwrap();
    let left_file = tmp.path().join("left.txt");
    let right_file = tmp.path().join("right.txt");
    std::fs::write(&left_file, "left\n").unwrap();
    std::fs::write(&right_file, "orig\n").unwrap();
    let mut app = make_app();
    app.open_file_at(&left_file, None, None);
    app.execute_action(&ctx, ActionId::SplitRight);
    app.open_file_at(&right_file, None, None);
    // Close the cloned left_file tab in the right pane so right_file is exclusively in right pane
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        g.tabs
            .retain(|t| t.buffer_id() == app.workspace.vfs.id_for_path(&right_file));
        g.active_index = 0;
    }
    let right_bid = app.active_buffer_id().unwrap();
    buf_prepend(app.workspace.vfs.get_mut(right_bid).unwrap(), "draft ");
    assert!(app.workspace.vfs.get(right_bid).unwrap().is_dirty());
    app.execute_action(&ctx, ActionId::Unsplit);
    assert!(
        app.workspace.splits.contains_buffer(right_bid),
        "Unsplit must keep exclusive dirty buffer open in surviving pane"
    );
    assert!(app.workspace.vfs.get(right_bid).unwrap().is_dirty());
    assert_eq!(
        app.workspace.vfs.get(right_bid).unwrap().text(),
        "draft orig\n"
    );

    // Bug 02: Applying stale diff preserves non-overlapping regular-editor save AND opens 3-way merge on overlap
    let stale_f = tmp.path().join("two_lines.txt");
    std::fs::write(&stale_f, "line1\nline2\n").unwrap();
    app.open_file_at(&stale_f, None, None);
    let stale_bid = app.active_buffer_id().unwrap();
    app.sync_clipboard_push(ClipboardPayload::plain("clip\n".into()));
    app.execute_action(&ctx, ActionId::CompareWithClipboard);
    let stale_did = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| match t.kind {
            TabKind::Diff(id) => Some(id),
            _ => None,
        })
        .unwrap();
    // Edit line 1 on the diff file side
    {
        let d = app.diff_merge.diff_tabs.get_mut(&stale_did).unwrap();
        let mut cs = CaretSet::single(0);
        d.right_buf.replace_all_text("line1 diff\nline2\n", &mut cs);
    }
    // Switch to regular tab, edit line 2, and save
    app.open_file_at(&stale_f, None, None);
    {
        let b = app.workspace.vfs.get_mut(stale_bid).unwrap();
        let mut cs = CaretSet::single(0);
        b.replace_all_text("line1\nline2 editor\n", &mut cs);
    }
    app.execute_action(&ctx, ActionId::Save);
    assert!(!app.workspace.vfs.get(stale_bid).unwrap().is_dirty());
    // Apply diff changes -> both edits preserved & regular tab stays clean
    let new_diff_txt = app
        .diff_merge
        .diff_tabs
        .get(&stale_did)
        .unwrap()
        .right_buf
        .text();
    app.apply_diff_changes(stale_did, stale_f.clone(), new_diff_txt);
    assert_eq!(
        std::fs::read_to_string(&stale_f).unwrap(),
        "line1 diff\nline2 editor\n"
    );
    assert_eq!(
        app.workspace.vfs.get(stale_bid).unwrap().text(),
        "line1 diff\nline2 editor\n"
    );
    assert!(!app.workspace.vfs.get(stale_bid).unwrap().is_dirty());

    // Overlapping edit on line 1 opens 3-way merge instead of silently overwriting
    {
        let d = app.diff_merge.diff_tabs.get_mut(&stale_did).unwrap();
        let mut cs = CaretSet::single(0);
        d.right_buf
            .replace_all_text("line1 from_diff\nline2 editor\n", &mut cs);
    }
    {
        let b = app.workspace.vfs.get_mut(stale_bid).unwrap();
        let mut cs = CaretSet::single(0);
        b.replace_all_text("line1 from_editor\nline2 editor\n", &mut cs);
    }
    app.execute_action(&ctx, ActionId::Save);
    let conflict_txt = app
        .diff_merge
        .diff_tabs
        .get(&stale_did)
        .unwrap()
        .right_buf
        .text();
    app.apply_diff_changes(stale_did, stale_f.clone(), conflict_txt);
    assert_eq!(
        std::fs::read_to_string(&stale_f).unwrap(),
        "line1 from_editor\nline2 editor\n",
        "conflicting stale diff apply must not overwrite disk"
    );
    assert!(
        !app.diff_merge.merge_tabs.is_empty(),
        "conflicting stale diff apply must surface a 3-way merge tab"
    );

    // Bug 03: Same-named files in different directories get distinct Compare with Clipboard tabs
    let nested_dir = tmp.path().join("nested");
    std::fs::create_dir_all(&nested_dir).unwrap();
    let u1 = tmp.path().join("unique.txt");
    let u2 = nested_dir.join("unique.txt");
    std::fs::write(&u1, "root unique\n").unwrap();
    std::fs::write(&u2, "nested unique\n").unwrap();
    let mut app3 = make_app();
    app3.open_file_at(&u1, None, None);
    app3.execute_action(&ctx, ActionId::CompareWithClipboard);
    let did_u1 = app3
        .workspace
        .splits
        .find_group(app3.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| match t.kind {
            TabKind::Diff(id) => Some(id),
            _ => None,
        })
        .unwrap();
    {
        let d = app3.diff_merge.diff_tabs.get_mut(&did_u1).unwrap();
        let mut cs = CaretSet::single(0);
        d.right_buf.replace_all_text("root pending edit\n", &mut cs);
    }
    app3.open_file_at(&u2, None, None);
    app3.execute_action(&ctx, ActionId::CompareWithClipboard);
    let did_u2 = app3
        .workspace
        .splits
        .find_group(app3.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| match t.kind {
            TabKind::Diff(id) => Some(id),
            _ => None,
        })
        .unwrap();
    assert_ne!(
        did_u1, did_u2,
        "nested/unique.txt must open a separate diff tab"
    );
    assert_eq!(
        app3.diff_merge
            .diff_tabs
            .get(&did_u2)
            .unwrap()
            .right_buf
            .text(),
        "nested unique\n"
    );
    assert_eq!(
        app3.diff_merge
            .diff_tabs
            .get(&did_u1)
            .unwrap()
            .right_buf
            .text(),
        "root pending edit\n"
    );
    {
        let d = app3.diff_merge.diff_tabs.get_mut(&did_u2).unwrap();
        let mut cs = CaretSet::single(0);
        d.right_buf.replace_all_text("nested applied\n", &mut cs);
    }
    let u2_new = app3
        .diff_merge
        .diff_tabs
        .get(&did_u2)
        .unwrap()
        .right_buf
        .text();
    app3.apply_diff_changes(did_u2, u2.clone(), u2_new);
    assert_eq!(std::fs::read_to_string(&u2).unwrap(), "nested applied\n");
    assert_eq!(std::fs::read_to_string(&u1).unwrap(), "root unique\n");

    // Bug 06 & Bug 21: UTF-16 BE with BOM + CRLF stays byte-identical on untouched Apply Changes,
    // preserves UTF-16 BE + CRLF on edited Apply Changes, and leaves regular tab clean!
    let utf16_f = tmp.path().join("utf16be.txt");
    let orig_bytes = crag_core::FileEncoding::Utf16Be.encode("alpha\r\nbeta\r\n");
    std::fs::write(&utf16_f, &orig_bytes).unwrap();
    let mut app6 = make_app();
    app6.open_file_at(&utf16_f, None, None);
    let u16_bid = app6.active_buffer_id().unwrap();
    assert_eq!(
        app6.workspace.vfs.get(u16_bid).unwrap().encoding,
        crag_core::FileEncoding::Utf16Be
    );
    assert_eq!(
        app6.workspace.vfs.get(u16_bid).unwrap().line_ending,
        LineEnding::CrLf
    );
    app6.execute_action(&ctx, ActionId::CompareWithClipboard);
    let did_u16 = app6
        .workspace
        .splits
        .find_group(app6.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| match t.kind {
            TabKind::Diff(id) => Some(id),
            _ => None,
        })
        .unwrap();
    let untouched = app6
        .diff_merge
        .diff_tabs
        .get(&did_u16)
        .unwrap()
        .right_buf
        .text();
    app6.apply_diff_changes(did_u16, utf16_f.clone(), untouched);
    assert_eq!(
        std::fs::read(&utf16_f).unwrap(),
        orig_bytes,
        "untouched Apply Changes must leave UTF-16 BE + BOM + CRLF file byte-for-byte identical"
    );

    // Now edit in diff and Apply Changes -> preserves UTF-16 BE + BOM + CRLF AND regular tab is clean (Bug 21)
    {
        let d = app6.diff_merge.diff_tabs.get_mut(&did_u16).unwrap();
        let mut cs = CaretSet::single(0);
        d.right_buf.replace_all_text("alpha2\nbeta\n", &mut cs);
    }
    let edited_u16 = app6
        .diff_merge
        .diff_tabs
        .get(&did_u16)
        .unwrap()
        .right_buf
        .text();
    app6.apply_diff_changes(did_u16, utf16_f.clone(), edited_u16);
    assert_eq!(
        std::fs::read(&utf16_f).unwrap(),
        crag_core::FileEncoding::Utf16Be.encode("alpha2\r\nbeta\r\n")
    );
    assert!(
        !app6.workspace.vfs.get(u16_bid).unwrap().is_dirty(),
        "regular editor tab must be clean after successful diff apply"
    );
    // Closing the regular tab must NOT trigger PendingCloseAction
    app6.open_file_at(&utf16_f, None, None);
    app6.execute_action(&ctx, ActionId::CloseTab);
    assert!(app6.modals.pending_close.is_none());

    // Bug 07: Session restore preserves current disk UTF-16 BE + CRLF for a previously clean UTF-8/LF tab
    let sess_f = tmp.path().join("keys.txt");
    std::fs::write(&sess_f, "old utf8\n").unwrap();
    let mut app7 = make_app();
    app7.open_file_at(&sess_f, None, None);
    assert!(!app7
        .workspace
        .vfs
        .get(app7.active_buffer_id().unwrap())
        .unwrap()
        .is_dirty());
    let session = app7.capture_session();
    // Externally replace with UTF-16 BE + CRLF while closed
    let ext_u16 = crag_core::FileEncoding::Utf16Be.encode("new utf16\r\nline2\r\n");
    std::fs::write(&sess_f, &ext_u16).unwrap();
    let mut app7_re = make_app();
    app7_re.restore_session(session);
    let r_bid = app7_re.active_buffer_id().unwrap();
    let r_buf = app7_re.workspace.vfs.get(r_bid).unwrap();
    assert!(
        !r_buf.is_dirty(),
        "clean tab must reopen clean with disk format"
    );
    assert_eq!(r_buf.encoding, crag_core::FileEncoding::Utf16Be);
    assert_eq!(r_buf.line_ending, LineEnding::CrLf);
    app7_re.execute_action(&ctx, ActionId::Save);
    assert_eq!(std::fs::read(&sess_f).unwrap(), ext_u16);
}

#[test]
fn merge_draft_safety_two_file_diff_and_save_all_diff_regressions() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);

    // Bug 05: resolve_merge_tab refuses to overwrite unsaved draft in ordinary open editor
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(main_bid).unwrap(),
        "// unsaved draft\n",
    );
    assert!(app.workspace.vfs.get(main_bid).unwrap().is_dirty());
    let mut clean_doc = ThreeWayDocument::from_three_blobs("a\n", "b\n", "c\n");
    let cid = clean_doc
        .regions
        .iter()
        .find(|r| r.kind == crag_vcs::MergeRegionKind::Conflict)
        .unwrap()
        .id;
    clean_doc.resolve_region(cid, MergeResolution::AcceptedLeft);
    let mid_guard = app.open_merge_tab("src/main.rs".into(), clean_doc, Some(main_rs.clone()));
    assert!(
        !app.resolve_merge_tab(
            mid_guard,
            "src/main.rs".into(),
            Some(main_rs.clone()),
            "b\n".into()
        ),
        "resolve_merge_tab must block when open ordinary editor has unsaved edits"
    );
    assert!(app.diff_merge.merge_tabs.contains_key(&mid_guard));
    assert!(app
        .workspace
        .vfs
        .get(main_bid)
        .unwrap()
        .text()
        .starts_with("// unsaved draft"));
    app.close_merge_tab_without_prompt(mid_guard);

    // Bug 29: ActionId::Undo and ActionId::Redo work inside editable 3-way merge center pane
    let merge_doc = ThreeWayDocument::from_three_blobs("base\n", "ours\n", "theirs\n");
    let mid_undo = app.open_merge_tab("undo_merge.rs".into(), merge_doc, None);
    {
        let m = app.diff_merge.merge_tabs.get_mut(&mid_undo).unwrap();
        m.center_buf.apply_transaction(
            vec![crag_core::TextEdit {
                start: 0,
                removed: String::new(),
                inserted: "EDITED ".into(),
            }],
            CaretSet::single(0),
            CaretSet::single(7),
            crag_core::UndoGroupKind::Typing,
        );
        assert_eq!(m.center_buf.text(), "EDITED base\n");
    }
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(
        app.diff_merge.merge_tabs[&mid_undo].center_buf.text(),
        "base\n"
    );
    app.execute_action(&ctx, ActionId::Redo);
    assert_eq!(
        app.diff_merge.merge_tabs[&mid_undo].center_buf.text(),
        "EDITED base\n"
    );
    app.close_merge_tab_without_prompt(mid_undo);

    // Bug 07: open_compare_file_with_editor loads live unsaved buffer (not stale disk)
    let other_f = dir.path().join("other.txt");
    std::fs::write(&other_f, "disk_other\n").unwrap();
    app.open_file_at(&other_f, Some(0), Some(0));
    let other_bid = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(other_bid).unwrap(),
        "DRAFT_OTHER\n",
    );
    app.open_file_at(&lib_rs, Some(0), Some(0));
    app.open_compare_file_with_editor(&other_f);
    let cmp_did = app.active_diff_tab_id().unwrap();
    assert!(
        app.diff_merge.diff_tabs[&cmp_did]
            .left_buf
            .text()
            .starts_with("DRAFT_OTHER\n"),
        "Compare File with Editor must load live unsaved buffer content"
    );

    // Bug 08: Editing BOTH sides of a two-file comparison saves BOTH files cleanly
    let f_left = dir.path().join("both_left.txt");
    let f_right = dir.path().join("both_right.txt");
    std::fs::write(&f_left, "left_orig\n").unwrap();
    std::fs::write(&f_right, "right_orig\n").unwrap();
    let both_did = app.open_compare_files(&f_left, &f_right);
    buf_prepend(
        &mut app
            .diff_merge
            .diff_tabs
            .get_mut(&both_did)
            .unwrap()
            .left_buf,
        "L_",
    );
    buf_prepend(
        &mut app
            .diff_merge
            .diff_tabs
            .get_mut(&both_did)
            .unwrap()
            .right_buf,
        "R_",
    );
    let pending = app.diff_merge.diff_tabs[&both_did].collect_pending_saves();
    assert_eq!(pending.len(), 2);
    for (p, txt) in pending {
        assert!(app.apply_diff_changes(both_did, p, txt));
    }
    assert_eq!(std::fs::read_to_string(&f_left).unwrap(), "L_left_orig\n");
    assert_eq!(std::fs::read_to_string(&f_right).unwrap(), "R_right_orig\n");
    assert!(!app.diff_merge.diff_tabs[&both_did].is_dirty());

    // Bug 16: Renaming a file remaps open diff targets so Apply writes to new path, not old path
    let f_old = dir.path().join("before_rename.txt");
    let f_new = dir.path().join("after_rename.txt");
    std::fs::write(&f_old, "orig_body\n").unwrap();
    let ren_did = app.open_compare_files(&f_old, &f_right);
    buf_prepend(
        &mut app.diff_merge.diff_tabs.get_mut(&ren_did).unwrap().left_buf,
        "REN_",
    );
    std::fs::rename(&f_old, &f_new).unwrap();
    app.rename_diff_and_merge_paths(&f_old, &f_new);
    let ren_pending = app.diff_merge.diff_tabs[&ren_did].collect_pending_saves();
    assert_eq!(ren_pending.len(), 1);
    assert_eq!(
        crag_core::canonicalize_loose(&ren_pending[0].0),
        crag_core::canonicalize_loose(&f_new)
    );
    assert!(app.apply_diff_changes(ren_did, ren_pending[0].0.clone(), ren_pending[0].1.clone()));
    assert!(
        !f_old.exists(),
        "Apply after rename must NOT recreate old path"
    );
    assert_eq!(std::fs::read_to_string(&f_new).unwrap(), "REN_orig_body\n");

    // Bug 22: ActionId::SaveAll saves edits in an INACTIVE diff tab
    buf_prepend(
        &mut app.diff_merge.diff_tabs.get_mut(&ren_did).unwrap().left_buf,
        "INACTIVE_",
    );
    assert!(app.diff_merge.diff_tabs[&ren_did].is_dirty());
    app.open_file_at(&lib_rs, Some(0), Some(0)); // make ren_did INACTIVE
    assert!(app.active_diff_tab_id().is_none());
    app.execute_action(&ctx, ActionId::SaveAll);
    assert!(!app.diff_merge.diff_tabs[&ren_did].is_dirty());
    assert_eq!(
        std::fs::read_to_string(&f_new).unwrap(),
        "INACTIVE_REN_orig_body\n"
    );

    // Bug 09: Auto-Save enabled still guards normal OS exit when a diff tab is dirty
    buf_prepend(
        &mut app.diff_merge.diff_tabs.get_mut(&ren_did).unwrap().left_buf,
        "EXIT_",
    );
    app.cfg.auto_save_idle_enabled = true;
    app.runtime.allow_immediate_close = false;
    app.modals.pending_close = None;
    let mut close_raw = make_raw(1200.0, 800.0);
    close_raw
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    let _ = run_frame(&ctx, &mut app, close_raw);
    assert!(
        matches!(
            app.modals.pending_close,
            Some(PendingCloseAction::ExitApp { .. })
        ),
        "Auto-Save must NOT allow normal exit to discard a dirty comparison"
    );
    app.modals.pending_close = None;
    app.cfg.auto_save_idle_enabled = false;

    // Bug 17 & Bug 19: Previewing a closed mixed-EOL file in FindInFiles does NOT count it as an
    // open editor in OpenFiles scope AND closed-file Replace preserves its mixed CRLF/LF!
    let closed_mixed = dir.path().join("closed_mixed.txt");
    std::fs::write(&closed_mixed, "a\r\nb target\r\nc\nd\n").unwrap();
    // Simulate FindInFiles preview loading the closed file into VFS without an editor tab
    let preview_bid = app.workspace.vfs.open_file(&closed_mixed).unwrap();
    assert!(!app.workspace.splits.contains_buffer(preview_bid));
    let open_ids = app.open_editor_buffer_ids();
    assert!(!open_ids.contains(&preview_bid));
    app.modals.find_in_files.scope_tab =
        crate::popups::find_in_files_dialog::FindInFilesScopeTab::OpenFiles;
    app.modals.find_in_files.opts.query = "target".into();
    app.modals.find_in_files.recompute_with_open_ids(
        app.workspace.project_root.as_deref(),
        &app.workspace.vfs,
        &HashSet::new(),
        Some(&open_ids),
    );
    assert!(
        app.modals.find_in_files.matches.is_empty(),
        "preview-only buffer must NOT appear in Open Files search scope"
    );
    app.modals.find_in_files.scope_tab =
        crate::popups::find_in_files_dialog::FindInFilesScopeTab::InProject;
    app.modals.find_in_files.recompute_with_open_ids(
        app.workspace.project_root.as_deref(),
        &app.workspace.vfs,
        &HashSet::new(),
        Some(&open_ids),
    );
    let matches_clone = app.modals.find_in_files.matches.clone();
    let opts_clone = app.modals.find_in_files.opts.clone();
    app.execute_multi_file_replace(&matches_clone, &HashSet::new(), &opts_clone, "DONE");
    assert_eq!(
        std::fs::read(&closed_mixed).unwrap(),
        b"a\r\nb DONE\r\nc\nd\n",
        "closed-file replace must preserve mixed CRLF/LF even if previewed in VFS"
    );

    // Bug 27: Explicitly selecting an older commit in Git Log survives refresh after a new commit
    app.refresh_git_state();
    assert!(!app.panels.git_log_pane.rows.is_empty());
    let first_oid = app.panels.git_log_pane.rows[0].oid.clone();
    app.panels.git_log_pane.selected_idx = 0;
    app.panels.git_log_pane.selected_oid = Some(first_oid.clone());
    std::fs::write(&lib_rs, "pub fn alpha_fn() -> i32 { 777 }\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "src/lib.rs".into(),
            selected_hunks: None,
        }],
        "New commit on top",
        false,
    )
    .unwrap();
    app.refresh_git_state();
    assert_eq!(
        app.panels.git_log_pane.rows[app.panels.git_log_pane.selected_idx].oid, first_oid,
        "refreshing Git Log must keep explicitly selected commit OID active"
    );

    // Bug 33 & Bug 34: Read-only JSON blocks line-ending change, encoding conversion, and JSON format
    let ro_json = dir.path().join("locked.json");
    std::fs::write(&ro_json, "{\"b\":1,\"a\":2}\r\n").unwrap();
    app.open_file_at(&ro_json, Some(0), Some(0));
    let jbid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(jbid).unwrap().read_only = true;
    app.request_set_line_ending(jbid, LineEnding::Lf);
    assert_eq!(
        app.workspace.vfs.get(jbid).unwrap().line_ending,
        LineEnding::CrLf
    );
    app.request_convert_encoding(jbid, crag_core::FileEncoding::Utf8Bom);
    assert_eq!(
        app.workspace.vfs.get(jbid).unwrap().encoding,
        crag_core::FileEncoding::Utf8
    );
    app.execute_action(&ctx, ActionId::FormatJson);
    assert!(
        app.runtime.status_msg.contains("read-only"),
        "FormatJson on read-only file must report read-only, got: {}",
        app.runtime.status_msg
    );
    app.execute_action(&ctx, ActionId::MinifyJson);
    assert!(app.runtime.status_msg.contains("read-only"));
    app.execute_action(&ctx, ActionId::SortJsonKeys);
    assert!(app.runtime.status_msg.contains("read-only"));
}

#[test]
fn conflict_overwrite_and_rollback_hunk_guards() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let ws = GitWorkspace::init_repo(tmp.path()).unwrap();
    for (k, v) in [
        ("user.name", "Crag Tester"),
        ("user.email", "tester@textcrag.local"),
    ] {
        assert!(git_cmd()
            .args(["config", k, v])
            .current_dir(tmp.path())
            .output()
            .unwrap()
            .status
            .success());
    }
    let f = tmp.path().join("a.txt");
    std::fs::write(&f, "line1\nold\nline3\n").unwrap();
    ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "a.txt".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "base",
        false,
    )
    .unwrap();

    // 1. Overwrite Disk detects post-conflict V2 edits, preserves V2 + local draft, then succeeds with V2 snapshot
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
    app.open_project_folder(tmp.path().to_path_buf(), true);
    app.open_file_at(&f, None, None);
    let bid = app.active_buffer_id().unwrap();
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "// local draft\n");

    std::fs::write(&f, "external_v1\n").unwrap();
    let mut carets = app.collect_carets_map();
    let _ = app.workspace.vfs.poll_external_changes(&mut carets);
    assert!(app.workspace.vfs.has_conflict(bid));
    let v1_snap = app
        .workspace
        .vfs
        .conflict_for(bid)
        .unwrap()
        .disk_snapshot
        .clone();

    std::fs::write(&f, "external_v2_newer\n").unwrap();
    app.resolve_conflict_overwrite(bid, &v1_snap);
    assert!(app.workspace.vfs.has_conflict(bid));
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "external_v2_newer\n");
    assert!(app
        .workspace
        .vfs
        .get(bid)
        .unwrap()
        .text()
        .starts_with("// local draft\n"));

    let v2_snap = app
        .workspace
        .vfs
        .conflict_for(bid)
        .unwrap()
        .disk_snapshot
        .clone();
    app.resolve_conflict_overwrite(bid, &v2_snap);
    assert!(!app.workspace.vfs.has_conflict(bid));
    assert_eq!(
        std::fs::read_to_string(&f).unwrap(),
        "// local draft\nline1\nold\nline3\n"
    );

    // Reset clean file to working modification `old` -> `new` for RollbackDiffHunk checks
    std::fs::write(&f, "line1\nnew\nline3\n").unwrap();
    let mut cs = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .reload_from_disk(&mut cs)
        .unwrap();

    let head_txt = "line1\nold\nline3\n";
    let work_txt = "line1\nnew\nline3\n";
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some(format!("git_head:{}", f.display())),
        tab_title: "Diff: a.txt".into(),
        tooltip: "Git Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: head_txt,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "a.txt".into(),
            text: work_txt,
            editable: true,
        },
        target_right_path: Some(f.clone()),
    });
    let diff =
        crag_vcs::compute_diff_with_options(head_txt, work_txt, crag_vcs::DiffOptions::default());
    let sel = crag_vcs::HunkSelection::from_diff_hunk(
        head_txt,
        work_txt,
        &diff.hunks[diff.changed_indices[0]],
    );
    let mut disp = Vec::new();

    // (a) Dirty editor buffer prevents RollbackDiffHunk and preserves draft + disk
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "// unsaved edit\n");
    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did, f.clone(), sel.clone()),
        &mut disp,
    );
    assert!(app.runtime.status_msg.contains("unsaved changes"));
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "line1\nnew\nline3\n");
    assert!(app
        .workspace
        .vfs
        .get(bid)
        .unwrap()
        .text()
        .starts_with("// unsaved edit\n"));

    // Reload clean buffer so next guard checks stale diff snapshot
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .reload_from_disk(&mut cs)
        .unwrap();

    // (b) Stale diff snapshot vs external disk edit V2 fails and preserves V2
    std::fs::write(&f, "line1\nexternal_v2\nline3\n").unwrap();
    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did, f.clone(), sel.clone()),
        &mut disp,
    );
    assert!(app.runtime.status_msg.contains("Revert hunk failed"));
    assert_eq!(
        std::fs::read_to_string(&f).unwrap(),
        "line1\nexternal_v2\nline3\n"
    );

    // (c) Failed write (read-only file) preserves buffer/diff state and reports failure
    app.workspace.vfs.clear_conflict(bid);
    std::fs::write(&f, "line1\nnew\nline3\n").unwrap();
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .reload_from_disk(&mut cs)
        .unwrap();
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.right_buf
            .replace_all_text("line1\nnew\nline3\n", &mut d.right_view.carets);
        d.target_right_disk_snapshot = crag_core::DiskSnapshot::capture_from_path(&f)
            .ok()
            .flatten();
        d.mark_saved();
    }
    let orig_perms = std::fs::metadata(&f).unwrap().permissions();
    let mut perms = orig_perms.clone();
    perms.set_readonly(true);
    std::fs::set_permissions(&f, perms).unwrap();

    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did, f.clone(), sel),
        &mut disp,
    );
    let _ = std::fs::set_permissions(&f, orig_perms);

    assert!(app.runtime.status_msg.contains("Revert hunk failed"));
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "line1\nnew\nline3\n");
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        "line1\nnew\nline3\n"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
}

#[test]
fn merge_locked_and_deleted_destination_require_review_and_preserve_external_changes() {
    use crate::popups::diff_and_merge::{MergeDestinationWarningKind, MergeTabState};
    use crag_core::ExpectedDiskState;

    let tmp = tempfile::tempdir().unwrap();

    // 1. Locked standalone destination (capture fails at merge open) -> unlock + external edit
    //    -> Save refuses, keeps resolution open -> review -> second external edit -> approve still rejects
    //    -> re-review + approve writes resolved text cleanly.
    let locked_dest = tmp.path().join("locked_merge.txt");
    std::fs::write(&locked_dest, "initial_locked\n").unwrap();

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

    let unlock = lock_path_unreadable(&locked_dest);
    let mid_locked = app.open_merge_tab(
        "locked_merge.txt".into(),
        ThreeWayDocument::from_three_blobs(
            "resolved_locked\n",
            "resolved_locked\n",
            "resolved_locked\n",
        ),
        Some(locked_dest.clone()),
    );
    unlock();

    {
        let m = app.diff_merge.merge_tabs.get(&mid_locked).unwrap();
        assert!(m.can_resolve());
        assert!(
            matches!(
                m.expected_output_disk_state,
                Some(ExpectedDiskState::CaptureFailed(_))
            ),
            "locked destination must record CaptureFailed, got: {:?}",
            m.expected_output_disk_state
        );
        assert!(matches!(
            m.destination_warning.as_ref().map(|w| &w.kind),
            Some(MergeDestinationWarningKind::CaptureFailed(_))
        ));
    }

    std::fs::write(&locked_dest, "external_edit_after_unlock\n").unwrap();
    assert!(!app.resolve_merge_tab(
        mid_locked,
        "locked_merge.txt".into(),
        Some(locked_dest.clone()),
        "resolved_locked\n".into(),
    ));
    assert!(app.runtime.status_msg.contains("Merge save failed:"));
    assert_eq!(
        std::fs::read_to_string(&locked_dest).unwrap(),
        "external_edit_after_unlock\n"
    );
    assert!(app.diff_merge.merge_tabs.contains_key(&mid_locked));
    assert_eq!(
        app.diff_merge
            .merge_tabs
            .get(&mid_locked)
            .unwrap()
            .center_buf
            .text(),
        "resolved_locked\n"
    );

    // Explicitly review the now-readable destination -> ExternalChange warning presented
    assert!(app.review_merge_destination(mid_locked));
    assert!(matches!(
        app.diff_merge
            .merge_tabs
            .get(&mid_locked)
            .unwrap()
            .destination_warning
            .as_ref()
            .map(|w| &w.kind),
        Some(MergeDestinationWarningKind::ExternalChange {
            observed: ExpectedDiskState::Snapshot(_),
            ..
        })
    ));

    // A second external edit arriving after review must STILL be rejected on explicit approve
    std::fs::write(&locked_dest, "second_external_edit\n").unwrap();
    assert!(!app.approve_merge_destination_and_resolve(
        mid_locked,
        "locked_merge.txt".into(),
        Some(locked_dest.clone()),
        "resolved_locked\n".into(),
    ));
    assert_eq!(
        std::fs::read_to_string(&locked_dest).unwrap(),
        "second_external_edit\n"
    );
    assert!(app.diff_merge.merge_tabs.contains_key(&mid_locked));

    // Re-review and approve writes the resolution and closes the merge tab
    assert!(app.review_merge_destination(mid_locked));
    assert!(app.approve_merge_destination_and_resolve(
        mid_locked,
        "locked_merge.txt".into(),
        Some(locked_dest.clone()),
        "resolved_locked\n".into(),
    ));
    assert!(!app.diff_merge.merge_tabs.contains_key(&mid_locked));
    assert_eq!(
        std::fs::read_to_string(&locked_dest).unwrap(),
        "resolved_locked\n"
    );

    // 2. Existing destination deleted while merge is open -> Save refuses (not recreated),
    //    keeps merge resolution available, and explicit approve recreates it.
    let deleted_dest = tmp.path().join("deleted_while_open.txt");
    std::fs::write(&deleted_dest, "pre_delete\n").unwrap();
    let mid_del = app.open_merge_tab(
        "deleted_while_open.txt".into(),
        ThreeWayDocument::from_three_blobs(
            "recreated_resolution\n",
            "recreated_resolution\n",
            "recreated_resolution\n",
        ),
        Some(deleted_dest.clone()),
    );
    assert!(matches!(
        app.diff_merge
            .merge_tabs
            .get(&mid_del)
            .unwrap()
            .expected_output_disk_state,
        Some(ExpectedDiskState::Snapshot(_))
    ));
    std::fs::remove_file(&deleted_dest).unwrap();

    assert!(!app.resolve_merge_tab(
        mid_del,
        "deleted_while_open.txt".into(),
        Some(deleted_dest.clone()),
        "recreated_resolution\n".into(),
    ));
    assert!(
        !deleted_dest.exists(),
        "deleted destination must not be silently recreated"
    );
    assert!(app.diff_merge.merge_tabs.contains_key(&mid_del));
    assert!(matches!(
        app.diff_merge
            .merge_tabs
            .get(&mid_del)
            .unwrap()
            .destination_warning
            .as_ref()
            .map(|w| &w.kind),
        Some(MergeDestinationWarningKind::ExternalChange {
            observed: ExpectedDiskState::Missing,
            ..
        })
    ));

    assert!(app.approve_merge_destination_and_resolve(
        mid_del,
        "deleted_while_open.txt".into(),
        Some(deleted_dest.clone()),
        "recreated_resolution\n".into(),
    ));
    assert_eq!(
        std::fs::read_to_string(&deleted_dest).unwrap(),
        "recreated_resolution\n"
    );
    assert!(!app.diff_merge.merge_tabs.contains_key(&mid_del));

    // 3. Repository conflict resolution with locked destination at merge open
    let repo_dir = tmp.path().join("locked_merge_repo");
    std::fs::create_dir_all(&repo_dir).unwrap();
    let ws = GitWorkspace::init_repo(&repo_dir).unwrap();
    for (k, v) in [
        ("user.name", "Crag Tester"),
        ("user.email", "tester@textcrag.local"),
    ] {
        assert!(git_cmd()
            .args(["config", k, v])
            .current_dir(&repo_dir)
            .output()
            .unwrap()
            .status
            .success());
    }
    let conf_file = repo_dir.join("conf.txt");
    std::fs::write(&conf_file, "base\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        "base",
        false,
    )
    .unwrap();
    let main_br = ws.current_branch();
    ws.create_branch("side", None, true).unwrap();
    std::fs::write(&conf_file, "theirs\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        "theirs",
        false,
    )
    .unwrap();
    ws.checkout_branch(&main_br).unwrap();
    std::fs::write(&conf_file, "ours\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        "ours",
        false,
    )
    .unwrap();
    assert_eq!(
        ws.merge_branch("side").unwrap(),
        vec!["conf.txt".to_string()]
    );

    let mut git_app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    git_app.open_project_folder(repo_dir, true);
    let unlock_repo = lock_path_unreadable(&conf_file);
    let mid_repo_locked = git_app.open_merge_tab(
        "conf.txt".into(),
        ThreeWayDocument::from_three_blobs("merged_repo\n", "merged_repo\n", "merged_repo\n"),
        None,
    );
    unlock_repo();
    assert!(matches!(
        git_app
            .diff_merge
            .merge_tabs
            .get(&mid_repo_locked)
            .unwrap()
            .expected_output_disk_state,
        Some(ExpectedDiskState::CaptureFailed(_))
    ));
    std::fs::write(&conf_file, "repo_external_edit\n").unwrap();
    assert!(!git_app.resolve_merge_tab(
        mid_repo_locked,
        "conf.txt".into(),
        None,
        "merged_repo\n".into(),
    ));
    assert_eq!(
        std::fs::read_to_string(&conf_file).unwrap(),
        "repo_external_edit\n"
    );
    assert!(git_app.diff_merge.merge_tabs.contains_key(&mid_repo_locked));
    // Verify MergeTabState warning fields compile cleanly
    let _check_type: Option<&MergeTabState> = git_app.diff_merge.merge_tabs.get(&mid_repo_locked);
}

#[test]
fn conflict_diff_baseline_hot_exit_and_git_safety_regressions() {
    let ctx = make_ctx();

    // -------------------------------------------------------------------------
    // Blocker 1: Reopening a dirty conflict diff after a second external edit
    //            must keep the baseline pinned to the version shown in left pane.
    // -------------------------------------------------------------------------
    {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("conflict.txt");
        std::fs::write(&file, "base\n").unwrap();

        let mut app = TextCragApp::new_with_config(
            AppConfig {
                keymap_onboarded: true,
                auto_save_idle_enabled: false,
                auto_save_on_focus_loss: false,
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
        buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "local ");
        assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

        // External edit #1 -> conflict queued -> open Conflict Diff via banner
        std::fs::write(&file, "external_v1\n").unwrap();
        app.workspace.vfs.queue_conflict_from_disk(bid).unwrap();
        let snap_v1 = app
            .workspace
            .vfs
            .conflict_for(bid)
            .unwrap()
            .disk_snapshot
            .clone();
        assert!(click_label(&ctx, &mut app, "View Diff", 1400.0, 900.0));
        let did = app.active_diff_tab_id().expect("conflict diff tab open");
        assert_eq!(
            app.diff_merge.diff_tabs.get(&did).unwrap().left_buf.text(),
            "external_v1\n"
        );
        assert_eq!(
            app.diff_merge
                .diff_tabs
                .get(&did)
                .unwrap()
                .target_right_disk_snapshot,
            Some(snap_v1.clone())
        );

        // Make an unsaved edit inside the Conflict Diff tab so it becomes dirty
        if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
            let mut cs = CaretSet::single(0);
            d.right_buf.replace_all_text("diff_draft\n", &mut cs);
            d.recompute_diff_and_folds();
            assert!(d.is_dirty());
        }

        // External edit #2 arrives -> conflict updates to v2 -> reopen Conflict Diff via banner
        std::fs::write(&file, "external_v2\n").unwrap();
        app.workspace.vfs.queue_conflict_from_disk(bid).unwrap();
        let snap_v2 = app
            .workspace
            .vfs
            .conflict_for(bid)
            .unwrap()
            .disk_snapshot
            .clone();
        assert_ne!(snap_v1, snap_v2);
        assert!(click_label(&ctx, &mut app, "View Diff", 1400.0, 900.0));

        // Left pane still shows v1, and target_right_disk_snapshot must STAY pinned to v1 (not v2)
        let d = app.diff_merge.diff_tabs.get(&did).unwrap();
        assert_eq!(d.left_buf.text(), "external_v1\n");
        assert_eq!(d.right_buf.text(), "diff_draft\n");
        assert_eq!(d.target_right_disk_snapshot, Some(snap_v1));

        // Pressing Save on the diff tab must refuse to overwrite unseen external_v2 and keep conflict
        assert!(!app.apply_diff_changes(did, file.clone(), "diff_draft\n".into()));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "external_v2\n");
        assert!(app.workspace.vfs.has_conflict(bid));
    }

    // -------------------------------------------------------------------------
    // Blocker 2: Hot Exit recovery must detect edits made while closed and
    //            refuse to overwrite them on Save.
    // -------------------------------------------------------------------------
    {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("hot_exit.txt");
        let sess_path = tmp.path().join("session.json");
        std::fs::write(&file, "orig_v0\n").unwrap();

        let make_app = || {
            TextCragApp::new_with_config(
                AppConfig {
                    keymap_onboarded: true,
                    auto_save_idle_enabled: false,
                    auto_save_on_focus_loss: false,
                    ensure_final_newline: false,
                    ..AppConfig::default()
                },
                None,
                None,
                None,
                true,
            )
        };
        let mut app1 = make_app();
        app1.open_file_at(&file, None, None);
        let bid1 = app1.active_buffer_id().unwrap();
        buf_prepend(app1.workspace.vfs.get_mut(bid1).unwrap(), "stale_draft ");
        assert!(app1.workspace.vfs.get(bid1).unwrap().is_dirty());

        let captured = app1.capture_session();
        assert!(captured.buffers[0].disk_baseline.is_some());
        captured.save_to_path(&sess_path).unwrap();

        // External edit while TextCrag is closed
        std::fs::write(&file, "external_while_closed\n").unwrap();

        let loaded = SessionState::load_from_path(&sess_path).unwrap();
        let mut app2 = make_app();
        app2.restore_session(loaded);
        let bid2 = app2.active_buffer_id().unwrap();
        assert!(app2.workspace.vfs.get(bid2).unwrap().is_dirty());
        assert_eq!(
            app2.workspace.vfs.get(bid2).unwrap().text(),
            "stale_draft orig_v0\n"
        );
        assert!(
            app2.workspace.vfs.has_conflict(bid2),
            "Hot Exit restore must surface conflict when disk changed while closed"
        );

        // Pressing Save must NOT overwrite the external edit
        assert!(!app2.save_buffer_by_id(bid2));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "external_while_closed\n"
        );
        assert!(app2.workspace.vfs.get(bid2).unwrap().is_dirty());
        assert!(app2.workspace.vfs.has_conflict(bid2));

        // Legacy session without disk_baseline must also refuse silent overwrite
        let mut legacy = SessionState::load_from_path(&sess_path).unwrap();
        legacy.buffers[0].disk_baseline = None;
        let mut app3 = make_app();
        app3.restore_session(legacy);
        let bid3 = app3.active_buffer_id().unwrap();
        assert!(app3.workspace.vfs.has_conflict(bid3));
        assert!(!app3.save_buffer_by_id(bid3));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "external_while_closed\n"
        );
    }

    // -------------------------------------------------------------------------
    // Blocker 3: Large file (>2 MiB) external reload must clear Undo stack so
    //            Undo cannot corrupt the reloaded file.
    // -------------------------------------------------------------------------
    {
        let tmp = tempfile::tempdir().unwrap();
        let big = tmp.path().join("large.log");
        let size = (crag_core::LARGE_FILE_THRESHOLD_BYTES as usize) + 1024;
        std::fs::write(&big, "A".repeat(size)).unwrap();

        let mut app = TextCragApp::new_with_config(
            AppConfig {
                keymap_onboarded: true,
                auto_save_idle_enabled: false,
                auto_save_on_focus_loss: false,
                ensure_final_newline: false,
                ..AppConfig::default()
            },
            None,
            None,
            None,
            true,
        );
        app.open_file_at(&big, Some(0), Some(0));
        let bid = app.active_buffer_id().unwrap();
        buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "X");
        assert!(app.save_buffer_by_id(bid));
        assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());

        let replacement = "B".repeat(size);
        std::fs::write(&big, &replacement).unwrap();
        let mut cmap = app.collect_carets_map();
        let reloaded = app.workspace.vfs.poll_external_changes(&mut cmap);
        app.apply_carets_map(&cmap);
        assert!(reloaded.contains(&bid));

        app.execute_action(&ctx, ActionId::Undo);
        assert!(
            app.workspace
                .vfs
                .get(bid)
                .unwrap()
                .text()
                .starts_with("BBBB"),
            "Undo after large-file external reload must not replay old edit against new content"
        );
        assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
        app.execute_action(&ctx, ActionId::Save);
        assert_eq!(std::fs::read_to_string(&big).unwrap(), replacement);
    }

    // -------------------------------------------------------------------------
    // Blocker 4: Git Revert File (Windows-1252 + CRLF, staged addition) and
    //            Git Revert Hunk (CRLF checkout under core.autocrlf=true).
    // -------------------------------------------------------------------------
    {
        let tmp = tempfile::tempdir().unwrap();
        let ws = GitWorkspace::init_repo(tmp.path()).unwrap();
        let run_git = |args: &[&str]| {
            let out = git_cmd()
                .current_dir(tmp.path())
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run_git(&["config", "--local", "user.name", "Test"]);
        run_git(&["config", "--local", "user.email", "t@example.com"]);
        run_git(&["config", "--local", "commit.gpgsign", "false"]);
        run_git(&["config", "--local", "core.autocrlf", "true"]);

        let win_file = tmp.path().join("win.txt");
        let orig_win = b"caf\xE9\r\nold_line\r\nprice \x80 10\r\n";
        std::fs::write(&win_file, orig_win).unwrap();
        run_git(&["add", "win.txt"]);
        run_git(&["commit", "-m", "init win crlf"]);

        let mut app = TextCragApp::new_with_config(
            AppConfig {
                keymap_onboarded: true,
                auto_save_idle_enabled: false,
                auto_save_on_focus_loss: false,
                ensure_final_newline: false,
                ..AppConfig::default()
            },
            None,
            None,
            None,
            true,
        );
        app.open_project_folder(tmp.path().to_path_buf(), true);

        // 4A. Revert Hunk on CRLF checkout must NOT introduce bare LF
        let mod_win = b"caf\xE9\r\nnew_line\r\nprice \x80 10\r\n";
        std::fs::write(&win_file, mod_win).unwrap();
        app.refresh_git_state();
        let head_str = ws.head_file_content(&win_file).unwrap();
        let work_str = "café\nnew_line\nprice € 10\n";
        let did = app.open_diff_tab(crate::popups::diff_and_merge::DiffTabSpec {
            dedup_key: Some("git_diff:win.txt".into()),
            tab_title: "Diff: win.txt".into(),
            tooltip: "Diff: win.txt".into(),
            left: crate::popups::diff_and_merge::DiffPaneSpec {
                label: "HEAD".into(),
                text: &head_str,
                editable: false,
            },
            right: crate::popups::diff_and_merge::DiffPaneSpec {
                label: "Working".into(),
                text: work_str,
                editable: true,
            },
            target_right_path: Some(win_file.clone()),
        });
        let diff_doc = crag_vcs::compute_diff(&head_str, work_str);
        let hunk = diff_doc
            .hunks
            .iter()
            .find(|h| h.kind != crag_vcs::HunkKind::Unchanged)
            .unwrap();
        let sel = crag_vcs::HunkSelection::from_diff_hunk(&head_str, work_str, hunk);
        let mut dispatched = Vec::new();
        app.apply_split_ui_action(
            SplitUiAction::RollbackDiffHunk(did, win_file.clone(), sel),
            &mut dispatched,
        );
        let after_hunk = std::fs::read(&win_file).unwrap();
        assert_eq!(
            after_hunk, orig_win,
            "Revert Hunk must preserve Windows-1252 and CRLF without introducing bare LF"
        );

        // 4B. Revert File on Windows-1252 + CRLF preserves exact bytes (not UTF-8/LF)
        std::fs::write(&win_file, b"changed_lf\n").unwrap();
        run_git(&["add", "win.txt"]);
        app.refresh_git_state();
        let win_entry = app
            .panels
            .commit_pane
            .files
            .iter()
            .find(|f| f.rel_path == "win.txt")
            .cloned()
            .expect("modified win.txt");
        app.modals.pending_git_confirm = Some(PendingGitConfirm::RollbackFile { entry: win_entry });
        assert!(click_label(&ctx, &mut app, "Revert File", 1400.0, 900.0));
        assert_eq!(std::fs::read(&win_file).unwrap(), orig_win);

        // 4C. Revert File on staged addition unstages, removes file, and closes open tab
        let added = tmp.path().join("staged_added.txt");
        std::fs::write(&added, "brand new staged\n").unwrap();
        run_git(&["add", "staged_added.txt"]);
        app.open_file_at(&added, None, None);
        assert!(app.workspace.vfs.id_for_path(&added).is_some());
        app.refresh_git_state();
        let add_entry = app
            .panels
            .commit_pane
            .files
            .iter()
            .find(|f| f.rel_path == "staged_added.txt")
            .cloned()
            .expect("staged_added.txt");
        app.modals.pending_git_confirm = Some(PendingGitConfirm::RollbackFile { entry: add_entry });
        assert!(click_label(&ctx, &mut app, "Revert File", 1400.0, 900.0));
        assert!(!added.exists(), "staged addition must be removed from disk");
        assert!(
            app.workspace.vfs.id_for_path(&added).is_none(),
            "open tab for reverted staged addition must be closed"
        );
        assert!(
            ws.changed_files().is_empty(),
            "staged addition must no longer be staged"
        );
    }

    // -------------------------------------------------------------------------
    // Blocker 5: Drop Stash modal must drop the confirmed stash by OID even if
    //            another process pushes a new stash before confirmation.
    // -------------------------------------------------------------------------
    {
        let (dir, main_rs, _lib_rs, ws) = make_git_project();
        let mut app = TextCragApp::new(None, None, None, true);
        app.open_project_folder(dir.path().to_path_buf(), true);

        std::fs::write(&main_rs, "fn main() { /* stash A */ }\n").unwrap();
        let oid_a = ws.stash_save("stash-A").unwrap();
        app.modals.pending_git_confirm = Some(PendingGitConfirm::DropStash {
            oid: oid_a.clone(),
            label: "stash@{0}: On main: stash-A".into(),
        });

        // External process pushes stash B while confirmation modal is open
        std::fs::write(&main_rs, "fn main() { /* stash B */ }\n").unwrap();
        let oid_b = ws.stash_save("stash-B").unwrap();
        assert_eq!(ws.stash_list().unwrap()[0].oid, oid_b);
        assert_eq!(ws.stash_list().unwrap()[1].oid, oid_a);

        assert!(click_label(&ctx, &mut app, "Drop Stash", 1400.0, 900.0));
        let remaining = ws.stash_list().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(
            remaining[0].oid, oid_b,
            "Drop Stash must remove confirmed stash-A and leave newer stash-B intact"
        );
    }

    // -------------------------------------------------------------------------
    // Blocker 6: Pressing Save on an untouched file with invalid UTF-8 under
    //            .editorconfig charset=utf-8 must fail and keep exact disk bytes.
    // -------------------------------------------------------------------------
    {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join(".editorconfig"),
            "root = true\n[*]\ncharset = utf-8\n",
        )
        .unwrap();
        let f = tmp.path().join("bad_utf8.txt");
        let orig = b"hello \x80 world\n";
        std::fs::write(&f, orig).unwrap();

        let mut app = TextCragApp::new_with_config(
            AppConfig {
                keymap_onboarded: true,
                auto_save_idle_enabled: false,
                auto_save_on_focus_loss: false,
                ensure_final_newline: true,
                ..AppConfig::default()
            },
            None,
            None,
            None,
            true,
        );
        app.open_file_at(&f, None, None);
        let bid = app.active_buffer_id().unwrap();
        assert!(app.workspace.vfs.get(bid).unwrap().had_decode_errors);
        assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());

        assert!(
            !app.save_buffer_by_id(bid),
            "Save on untouched file with decode errors must fail instead of reporting success"
        );
        assert!(
            app.runtime.status_msg.contains("Save failed"),
            "unexpected status_msg: {}",
            app.runtime.status_msg
        );
        assert_eq!(
            std::fs::read(&f).unwrap(),
            orig,
            "Save on untouched file must never replace invalid byte with U+FFFD"
        );
    }
}

#[test]
fn hot_exit_keep_memory_and_git_revert_data_safety_regressions() {
    let ctx = egui::Context::default();
    init_app_context(&ctx);

    // -------------------------------------------------------------------------
    // 1. Legacy Hot Exit restore -> Keep Memory -> Save / Save All / Autosave +
    //    approval invalidation when external edit arrives after presentation.
    // -------------------------------------------------------------------------
    {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("legacy_hot_exit.txt");
        std::fs::write(&file, "v0_orig\n").unwrap();

        let make_app = || {
            TextCragApp::new_with_config(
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
            )
        };
        let mut app1 = make_app();
        app1.open_file_at(&file, None, None);
        let bid1 = app1.active_buffer_id().unwrap();
        buf_prepend(app1.workspace.vfs.get_mut(bid1).unwrap(), "dirty_draft ");
        let mut legacy_session = app1.capture_session();
        legacy_session.buffers[0].disk_baseline = None;

        // External tool changes the file while closed
        std::fs::write(&file, "external_v1\n").unwrap();

        let mut app2 = make_app();
        app2.restore_session(legacy_session);
        let bid2 = app2.active_buffer_id().unwrap();
        assert!(app2.workspace.vfs.has_conflict(bid2));
        assert!(app2
            .workspace
            .vfs
            .get(bid2)
            .unwrap()
            .disk_snapshot
            .is_none());

        // Click "Keep Memory" in banner
        assert!(click_label(&ctx, &mut app2, "Keep Memory", 1400.0, 900.0));
        assert!(!app2.workspace.vfs.has_conflict(bid2));
        assert_eq!(
            app2.workspace.vfs.get(bid2).unwrap().text(),
            "dirty_draft v0_orig\n"
        );

        // Idle autosave and focus-loss autosave must preserve external_v1 and dirty draft
        if let Some(b) = app2.workspace.vfs.get_mut(bid2) {
            b.last_edit_time = Some(Instant::now() - Duration::from_secs(10));
        }
        let mut cmap = app2.collect_carets_map();
        let auto_res = app2.workspace.vfs.auto_save_tick(&app2.cfg, &mut cmap);
        assert!(auto_res.saved.is_empty());
        let focus_res = app2
            .workspace
            .vfs
            .save_all_auto(&app2.cfg, &mut cmap, "Focus Loss");
        assert!(focus_res.saved.is_empty());
        assert_eq!(std::fs::read(&file).unwrap(), b"external_v1\n");

        // Ordinary Save after Keep Memory must refuse and allow reviewing conflict again
        assert!(!app2.save_buffer_by_id(bid2));
        assert_eq!(std::fs::read(&file).unwrap(), b"external_v1\n");
        assert!(app2.workspace.vfs.get(bid2).unwrap().is_dirty());
        assert_eq!(
            app2.workspace.vfs.get(bid2).unwrap().text(),
            "dirty_draft v0_orig\n"
        );
        assert!(app2.workspace.vfs.has_conflict(bid2));
        assert_eq!(
            app2.workspace.vfs.conflict_for(bid2).unwrap().disk_text,
            "external_v1\n"
        );

        // Save All after Keep Memory also refuses and surfaces conflict
        assert!(click_label(&ctx, &mut app2, "Keep Memory", 1400.0, 900.0));
        assert!(!app2.workspace.vfs.has_conflict(bid2));
        app2.execute_action(&ctx, ActionId::SaveAll);
        assert_eq!(std::fs::read(&file).unwrap(), b"external_v1\n");
        assert!(app2.workspace.vfs.has_conflict(bid2));

        // External edit after presentation invalidates approval tied to v1
        let v1_snap = app2
            .workspace
            .vfs
            .conflict_for(bid2)
            .unwrap()
            .disk_snapshot
            .clone();
        std::fs::write(&file, "external_v2\n").unwrap();
        assert!(!app2.resolve_conflict_overwrite(bid2, &v1_snap));
        assert_eq!(std::fs::read(&file).unwrap(), b"external_v2\n");
        assert!(app2.workspace.vfs.has_conflict(bid2));
        assert_eq!(
            app2.workspace.vfs.conflict_for(bid2).unwrap().disk_text,
            "external_v2\n"
        );

        // Approving current v2 via UI Overwrite Disk succeeds, then v3 invalidates it
        assert!(click_label(
            &ctx,
            &mut app2,
            "Overwrite Disk",
            1400.0,
            900.0
        ));
        assert!(!app2.workspace.vfs.has_conflict(bid2));
        assert!(!app2.workspace.vfs.get(bid2).unwrap().is_dirty());
        assert_eq!(std::fs::read(&file).unwrap(), b"dirty_draft v0_orig\n");

        buf_prepend(app2.workspace.vfs.get_mut(bid2).unwrap(), "after_approve ");
        std::fs::write(&file, "external_v3\n").unwrap();
        assert!(!app2.save_buffer_by_id(bid2));
        assert_eq!(std::fs::read(&file).unwrap(), b"external_v3\n");
        assert!(app2.workspace.vfs.has_conflict(bid2));
    }

    // -------------------------------------------------------------------------
    // 2. Git Revert File on staged rename with untracked old.txt +
    //    Git Revert Hunk after Windows-1252 -> UTF-8 encoding conversion.
    // -------------------------------------------------------------------------
    {
        let tmp = tempfile::tempdir().unwrap();
        let ws = GitWorkspace::init_repo(tmp.path()).unwrap();
        let run_git = |args: &[&str]| {
            let out = git_cmd()
                .current_dir(tmp.path())
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run_git(&["config", "--local", "user.name", "Test"]);
        run_git(&["config", "--local", "user.email", "t@example.com"]);
        run_git(&["config", "--local", "commit.gpgsign", "false"]);
        run_git(&["config", "--local", "core.autocrlf", "false"]);

        let f_old = tmp.path().join("old.txt");
        let f_new = tmp.path().join("new.txt");
        let f_euro = tmp.path().join("euro.txt");
        let orig_old = b"old body\n";
        let head_euro = b"caf\xE9\r\nprice \x80 10\r\nkeep \xE9nd\r\n";
        std::fs::write(&f_old, orig_old).unwrap();
        std::fs::write(&f_euro, head_euro).unwrap();
        run_git(&["add", "old.txt", "euro.txt"]);
        run_git(&["commit", "-m", "base"]);

        // 2A. Staged rename old.txt -> new.txt with untracked draft at old.txt
        run_git(&["mv", "old.txt", "new.txt"]);
        let draft_old = b"my untracked draft\n";
        std::fs::write(&f_old, draft_old).unwrap();

        let mut app = TextCragApp::new_with_config(
            AppConfig {
                keymap_onboarded: true,
                auto_save_idle_enabled: false,
                auto_save_on_focus_loss: false,
                ensure_final_newline: false,
                ..AppConfig::default()
            },
            None,
            None,
            None,
            true,
        );
        app.open_project_folder(tmp.path().to_path_buf(), true);
        app.refresh_git_state();
        let rename_entry = app
            .panels
            .commit_pane
            .files
            .iter()
            .find(|f| f.rel_path == "new.txt")
            .cloned()
            .expect("staged rename entry");
        app.modals.pending_git_confirm = Some(PendingGitConfirm::RollbackFile {
            entry: rename_entry.clone(),
        });
        assert!(click_label(&ctx, &mut app, "Revert File", 1400.0, 900.0));
        assert!(
            app.runtime.status_msg.contains("Rollback failed"),
            "unexpected status_msg: {}",
            app.runtime.status_msg
        );
        assert_eq!(std::fs::read(&f_old).unwrap(), draft_old);
        assert_eq!(std::fs::read(&f_new).unwrap(), orig_old);

        // Removing the untracked draft allows Revert File to succeed cleanly
        std::fs::remove_file(&f_old).unwrap();
        app.modals.pending_git_confirm = Some(PendingGitConfirm::RollbackFile {
            entry: rename_entry,
        });
        assert!(click_label(&ctx, &mut app, "Revert File", 1400.0, 900.0));
        assert!(!f_new.exists());
        assert_eq!(std::fs::read(&f_old).unwrap(), orig_old);

        // 2B. Revert Hunk after Windows-1252 -> UTF-8 conversion
        let work_utf8 = "café\r\nprice € 99\r\nkeep énd\r\n".as_bytes();
        std::fs::write(&f_euro, work_utf8).unwrap();
        app.open_file_at(&f_euro, None, None);
        let euro_bid = app.active_buffer_id().unwrap();
        assert_eq!(
            app.workspace.vfs.get(euro_bid).unwrap().encoding,
            FileEncoding::Utf8
        );

        let head_str = ws.head_file_content(&f_euro).unwrap();
        let work_str = "café\nprice € 99\nkeep énd\n";
        let did = app.open_diff_tab(crate::popups::diff_and_merge::DiffTabSpec {
            dedup_key: Some("git_diff:euro.txt".into()),
            tab_title: "Diff: euro.txt".into(),
            tooltip: "Diff: euro.txt".into(),
            left: crate::popups::diff_and_merge::DiffPaneSpec {
                label: "HEAD".into(),
                text: &head_str,
                editable: false,
            },
            right: crate::popups::diff_and_merge::DiffPaneSpec {
                label: "Working".into(),
                text: work_str,
                editable: true,
            },
            target_right_path: Some(f_euro.clone()),
        });
        let diff_doc = crag_vcs::compute_diff(&head_str, work_str);
        let hunk = diff_doc
            .hunks
            .iter()
            .find(|h| h.kind != crag_vcs::HunkKind::Unchanged)
            .unwrap();
        let sel = crag_vcs::HunkSelection::from_diff_hunk(&head_str, work_str, hunk);
        let mut dispatched = Vec::new();
        app.apply_split_ui_action(
            SplitUiAction::RollbackDiffHunk(did, f_euro.clone(), sel),
            &mut dispatched,
        );
        let after_euro = std::fs::read(&f_euro).unwrap();
        assert_eq!(after_euro, "café\r\nprice € 10\r\nkeep énd\r\n".as_bytes());
        assert!(!after_euro.contains(&0x80));
    }

    // -------------------------------------------------------------------------
    // 3. Save As to original file protects lossy-decoded file while Save As
    //    to a distinct destination succeeds.
    // -------------------------------------------------------------------------
    {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join(".editorconfig"),
            "root = true\n[*]\ncharset = utf-8\n",
        )
        .unwrap();
        let orig_file = tmp.path().join("bad_utf8.txt");
        let orig_bytes = b"hello \x80 world\n";
        std::fs::write(&orig_file, orig_bytes).unwrap();

        let mut app = TextCragApp::new_with_config(
            AppConfig {
                keymap_onboarded: true,
                auto_save_idle_enabled: false,
                auto_save_on_focus_loss: false,
                ensure_final_newline: false,
                ..AppConfig::default()
            },
            None,
            None,
            None,
            true,
        );
        app.open_file_at(&orig_file, None, None);
        let bid = app.active_buffer_id().unwrap();
        assert!(app.workspace.vfs.get(bid).unwrap().had_decode_errors);

        let equiv = tmp.path().join(".").join("bad_utf8.txt");
        app.runtime.dialog_path_queue.push_back(equiv);
        assert!(!app.save_buffer_as_by_id(bid));
        assert!(
            app.modals.pending_encoding_action.is_none(),
            "same-file Save As on lossy decode must not bypass via SaveLossy modal"
        );
        assert!(app.runtime.status_msg.contains("Save As failed"));
        assert_eq!(std::fs::read(&orig_file).unwrap(), orig_bytes);

        let copy_file = tmp.path().join("copy_utf8.txt");
        app.runtime.dialog_path_queue.push_back(copy_file.clone());
        assert!(app.save_buffer_as_by_id(bid));
        assert_eq!(std::fs::read(&orig_file).unwrap(), orig_bytes);
        assert_eq!(
            std::fs::read(&copy_file).unwrap(),
            "hello \u{FFFD} world\n".as_bytes()
        );
    }
}

#[test]
fn commit_and_commit_push_abort_on_pre_commit_save_conflict_and_preserve_staged_hunks() {
    let ctx = make_ctx();
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    let git_out = |args: &[&str]| -> String {
        let out = git_cmd()
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?} failed");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    let cfg = AppConfig {
        keymap_onboarded: true,
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        ensure_final_newline: false,
        ..AppConfig::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();

    // Dirty the open buffer, then modify the file externally on disk so pre-commit save conflicts.
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        let mut cs = CaretSet::single(0);
        assert!(b.replace_all_text(
            "fn helper() {}\nfn main() { helper(); /* dirty */ }\n",
            &mut cs
        ));
    }
    std::fs::write(
        &main_rs,
        "fn helper() {}\nfn main() { helper(); /* external */ }\n",
    )
    .unwrap();
    app.refresh_git_state();
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.commit_pane.set_rel_checked("src/main.rs", true);
    app.panels.commit_pane.message = "Should abort on save conflict".into();

    let head_before = git_out(&["rev-parse", "HEAD"]);
    let index_before = git_out(&["ls-files", "--stage"]);

    // 1. Clicking Commit must abort when Pre-Commit Save hits the external-change conflict.
    assert!(click_label(&ctx, &mut app, "Commit", 1400.0, 900.0));
    assert!(
        app.runtime.status_msg.contains("Save failed"),
        "expected visible save error, got: {}",
        app.runtime.status_msg
    );
    assert_eq!(git_out(&["rev-parse", "HEAD"]), head_before);
    assert_eq!(git_out(&["ls-files", "--stage"]), index_before);
    assert!(app.workspace.vfs.has_conflict(main_bid));
    assert_eq!(
        app.panels.commit_pane.message,
        "Should abort on save conflict"
    );

    // 2. Clicking Commit & Push... must also abort and must not open the Push dialog.
    assert!(click_label(
        &ctx,
        &mut app,
        "Commit & Push...",
        1400.0,
        900.0
    ));
    assert!(
        app.runtime.status_msg.contains("Save failed"),
        "expected visible save error on Commit & Push, got: {}",
        app.runtime.status_msg
    );
    assert!(!app.modals.push_dialog.open);
    assert_eq!(git_out(&["rev-parse", "HEAD"]), head_before);
    assert_eq!(git_out(&["ls-files", "--stage"]), index_before);

    // 3. Intentionally staged hunks (`preserve_partial`) still commit without saving unstaged edits.
    app.workspace.vfs.clear_conflict(main_bid);
    let mut cs = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(main_bid)
        .unwrap()
        .reload_from_disk(&mut cs)
        .unwrap();
    let multi_hunk_disk = "fn helper() {\n    let x = 100;\n    let y = 2;\n}\n\nfn main() {\n    helper();\n    alpha_fn();\n    let z = 300;\n}\n";
    std::fs::write(&main_rs, multi_hunk_disk).unwrap();
    app.workspace
        .vfs
        .get_mut(main_bid)
        .unwrap()
        .reload_from_disk(&mut cs)
        .unwrap();
    let hunks = ws.changed_files()[0].hunks.clone();
    assert_eq!(hunks.len(), 2, "expected 2 distinct hunks");
    ws.stage_hunk(&main_rs, multi_hunk_disk, hunks[0].id)
        .unwrap();
    // Make an additional unsaved in-memory edit (dirty buffer) on the partially staged file.
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        buf_prepend(b, "// unsaved local edit\n");
    }
    app.refresh_git_state();
    app.panels.commit_pane.set_rel_checked("src/main.rs", true);
    app.panels.commit_pane.message = "Commit staged hunk only".into();
    assert!(click_label(&ctx, &mut app, "Commit", 1400.0, 900.0));
    assert!(
        app.runtime.status_msg.contains("Committed"),
        "expected partial-index commit to succeed, got: {}",
        app.runtime.status_msg
    );
    assert_ne!(git_out(&["rev-parse", "HEAD"]), head_before);
    assert!(app.workspace.vfs.get(main_bid).unwrap().is_dirty());
    assert!(app
        .workspace
        .vfs
        .get(main_bid)
        .unwrap()
        .text()
        .starts_with("// unsaved local edit\n"));
}

#[test]
fn git_log_shows_added_file_for_merge_commit_and_labels_first_parent_diff() {
    let ctx = make_ctx();
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    let run_git = |args: &[&str]| {
        let out = git_cmd()
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    let main_branch = ws.current_branch();
    ws.create_branch("feature-merge-diff", None, true).unwrap();
    let added = dir.path().join("merged_added.rs");
    std::fs::write(&added, "pub fn from_branch() -> bool {\n    true\n}\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "merged_added.rs".into(),
            selected_hunks: None,
        }],
        "Add merged_added.rs on branch",
        false,
    )
    .unwrap();

    ws.checkout_branch(&main_branch).unwrap();
    std::fs::write(
        &main_rs,
        "fn helper() {}\nfn main() { /* main advance */ }\n",
    )
    .unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "src/main.rs".into(),
            selected_hunks: None,
        }],
        "Advance main",
        false,
    )
    .unwrap();

    run_git(&["merge", "--no-ff", "--no-edit", "feature-merge-diff"]);
    let merge_oid = run_git(&["rev-parse", "HEAD"]);
    let short_oid = &merge_oid[..7.min(merge_oid.len())];

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    assert_eq!(app.panels.git_log_pane.rows[0].oid, merge_oid);
    assert_eq!(app.panels.git_log_pane.rows[0].parents.len(), 2);
    assert_eq!(
        app.panels.git_log_pane.selected_commit_files,
        vec![("merged_added.rs".to_string(), FileVcsStatus::Added)]
    );

    // Render Git Log pane and verify first-parent header + opening the file diff via UI.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        find_text_rect(&out, "Changed Files vs 1st parent (1)").is_some(),
        "Git Log must label Changed Files vs 1st parent for merge commits"
    );
    let file_rect = find_text_rect(&out, "merged_added.rs").expect("added file row");
    let _ = send_click(&ctx, &mut app, file_rect.center(), 1400.0, 900.0);

    let (_, diff) = app
        .diff_merge
        .diff_tabs
        .iter()
        .next()
        .expect("merge commit diff tab opened");
    assert_eq!(diff.left_label, "First Parent");
    assert_eq!(diff.right_label, short_oid);
    assert!(diff.tooltip.contains("vs 1st parent"));
    assert_eq!(diff.left_buf.text(), "");
    assert_eq!(
        diff.right_buf.text(),
        "pub fn from_branch() -> bool {\n    true\n}\n"
    );

    // Verify fixed label helper protects First Parent labels on rename.
    use crate::app::diff_ops::helpers::is_fixed_diff_pane_label;
    assert!(is_fixed_diff_pane_label("First Parent"));
    assert!(is_fixed_diff_pane_label("First Parent (old.rs)"));
}

#[test]
fn commit_and_commit_push_block_locked_dirty_buffer_and_preserve_staged_hunks() {
    let ctx = make_ctx();
    let dir = tempfile::tempdir().unwrap();
    let ws = GitWorkspace::init_repo(dir.path()).unwrap();
    let git_cfg_path = dir.path().join(".git").join("config");
    let mut git_cfg = std::fs::read_to_string(&git_cfg_path).unwrap();
    git_cfg.push_str(
        "\n[user]\n\tname = Crag Tester\n\temail = tester@textcrag.local\n[commit]\n\tgpgsign = false\n[core]\n\tautocrlf = false\n",
    );
    std::fs::write(&git_cfg_path, git_cfg).unwrap();

    let locked_f = dir.path().join("locked.txt");
    let staged_f = dir.path().join("staged.txt");
    std::fs::write(&locked_f, "locked_base\n").unwrap();
    std::fs::write(&staged_f, "s1\ns2\ns3\ns4\ns5\ns6\ns7\n").unwrap();
    ws.commit_partial(
        &[
            PartialCommitFile {
                rel_path: "locked.txt".into(),
                selected_hunks: None,
            },
            PartialCommitFile {
                rel_path: "staged.txt".into(),
                selected_hunks: None,
            },
        ],
        "initial commit",
        false,
    )
    .unwrap();

    // Older disk edit on locked.txt so Git sees it as modified and checked in the Commit panel.
    std::fs::write(&locked_f, "older_disk_edit\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&locked_f, None, None);
    let locked_bid = app.active_buffer_id().unwrap();

    // Create a newer in-memory editor draft and lock the buffer Read-Only.
    buf_prepend(
        app.workspace.vfs.get_mut(locked_bid).unwrap(),
        "newer_locked_draft\n",
    );
    app.workspace.vfs.get_mut(locked_bid).unwrap().read_only = true;
    assert!(app.workspace.vfs.get(locked_bid).unwrap().is_dirty());

    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.refresh_git_state();
    app.panels.commit_pane.message = "Should be blocked by locked draft".into();

    let head_before = ws.head_commit_info().unwrap().0;
    let index_before = ws.index_file_content(&locked_f);
    assert_eq!(index_before.as_deref(), Some("locked_base\n"));

    // 1. Click "Commit": must block with an actionable error, leave HEAD/index/disk unchanged, no push dialog.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let commit_rect =
        find_text_rect_where(&out, "Commit", |r| r.min.y > 400.0).expect("Commit button");
    let _ = send_click(&ctx, &mut app, commit_rect.center(), 1400.0, 900.0);

    assert!(
        app.runtime.status_msg.contains("locked.txt")
            && app.runtime.status_msg.to_lowercase().contains("read-only"),
        "Commit must report actionable read-only error, got: {}",
        app.runtime.status_msg
    );
    assert_eq!(ws.head_commit_info().unwrap().0, head_before);
    assert_eq!(ws.index_file_content(&locked_f), index_before);
    assert_eq!(
        std::fs::read_to_string(&locked_f).unwrap(),
        "older_disk_edit\n"
    );
    assert!(!app.modals.push_dialog.open);

    // 2. Click "Commit & Push...": must also block with actionable error, unchanged HEAD/index, and no push dialog.
    app.runtime.status_msg.clear();
    let out2 = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let push_rect = find_text_rect_where(&out2, "Commit & Push...", |r| r.min.y > 400.0)
        .expect("Commit & Push button");
    let _ = send_click(&ctx, &mut app, push_rect.center(), 1400.0, 900.0);

    assert!(
        app.runtime.status_msg.contains("locked.txt")
            && app.runtime.status_msg.to_lowercase().contains("read-only"),
        "Commit & Push must report actionable read-only error, got: {}",
        app.runtime.status_msg
    );
    assert_eq!(ws.head_commit_info().unwrap().0, head_before);
    assert_eq!(ws.index_file_content(&locked_f), index_before);
    assert_eq!(
        std::fs::read_to_string(&locked_f).unwrap(),
        "older_disk_edit\n"
    );
    assert!(!app.modals.push_dialog.open);

    // 3. Preserve intentionally staged hunks: stage only hunk 0 of staged.txt while keeping
    // an unstaged edit AND a locked dirty editor draft on staged.txt.
    std::fs::write(&staged_f, "S1_STAGED\ns2\ns3\ns4\ns5\ns6\nS7_UNSTAGED\n").unwrap();
    let working_staged = std::fs::read_to_string(&staged_f).unwrap();
    let head_staged = ws.head_file_content(&staged_f).unwrap();
    let hunks = crag_vcs::compute_gutter_hunks(&head_staged, &working_staged);
    assert!(
        hunks.len() >= 2,
        "expected two distinct hunks in staged.txt"
    );
    ws.stage_hunk_selection(&staged_f, None, &hunks[0].selection)
        .unwrap();

    app.open_file_at(&staged_f, None, None);
    let staged_bid = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(staged_bid).unwrap(),
        "LOCKED_DRAFT_NOT_STAGED\n",
    );
    app.workspace.vfs.get_mut(staged_bid).unwrap().read_only = true;

    app.refresh_git_state();
    app.panels.commit_pane.set_rel_checked("locked.txt", false);
    app.panels.commit_pane.set_rel_checked("staged.txt", true);
    assert!(
        app.panels
            .commit_pane
            .partial_index_paths()
            .contains("staged.txt"),
        "staged.txt must be recognized as having intentionally staged partial hunks"
    );
    app.panels.commit_pane.message = "Commit intentionally staged hunk".into();

    let out3 = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let commit_rect3 =
        find_text_rect_where(&out3, "Commit", |r| r.min.y > 400.0).expect("Commit button");
    let _ = send_click(&ctx, &mut app, commit_rect3.center(), 1400.0, 900.0);

    let head_after = ws.head_commit_info().unwrap().0;
    assert_ne!(
        head_after, head_before,
        "partially staged hunk commit must succeed"
    );
    assert_eq!(
        ws.head_file_content(&staged_f).as_deref(),
        Some("S1_STAGED\ns2\ns3\ns4\ns5\ns6\ns7\n"),
        "commit must preserve only the intentionally staged hunk"
    );
    assert!(app.workspace.vfs.get(staged_bid).unwrap().is_dirty());
    assert!(app
        .workspace
        .vfs
        .get(staged_bid)
        .unwrap()
        .text()
        .starts_with("LOCKED_DRAFT_NOT_STAGED\n"));
}
