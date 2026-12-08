use super::harness::*;
use crate::app::split_canvas::SplitUiAction;
use crate::app::*;
use crag_core::{ActionId, FileEncoding, SessionState};
use crag_vcs::PartialCommitFile;
use std::time::{Duration, Instant};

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
        let did = app.open_diff_tab(DiffTabSpec {
            dedup_key: Some("git_diff:win.txt".into()),
            tab_title: "Diff: win.txt".into(),
            tooltip: "Diff: win.txt".into(),
            left: DiffPaneSpec {
                label: "HEAD".into(),
                text: &head_str,
                editable: false,
            },
            right: DiffPaneSpec {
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
        let did = app.open_diff_tab(DiffTabSpec {
            dedup_key: Some("git_diff:euro.txt".into()),
            tab_title: "Diff: euro.txt".into(),
            tooltip: "Diff: euro.txt".into(),
            left: DiffPaneSpec {
                label: "HEAD".into(),
                text: &head_str,
                editable: false,
            },
            right: DiffPaneSpec {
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

#[test]
fn close_project_unwatches_open_project_clears_ui_and_checkout_branch_reloads_buffers() {
    let ctx = make_ctx();
    let (dir_a, main_a, _lib_a, ws_a) = make_git_project();
    let dir_b = tempfile::tempdir().unwrap();
    let main_b = dir_b.path().join("b.txt");
    std::fs::write(&main_b, "b\n").unwrap();

    // Create a branch `feat` in dir_a where src/main.rs differs, then switch back to `main`.
    let base_branch = ws_a.current_branch();
    ws_a.create_branch("feat", None, true).unwrap();
    std::fs::write(&main_a, "fn main() { /* feat */ }\n").unwrap();
    ws_a.commit_selected(
        &[PartialCommitFile {
            rel_path: "src/main.rs".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "feat commit",
        false,
    )
    .unwrap();
    ws_a.checkout_branch(&base_branch).unwrap();

    let mut app = TextCragApp::new(Some(dir_a.path().to_path_buf()), None, None, true);
    app.open_file_at(&main_a, None, None);
    let bid_a = app.active_buffer_id().unwrap();
    let canon_a = crag_core::canonicalize_loose(dir_a.path());
    assert_eq!(app.workspace.vfs.watched_root(), Some(canon_a.as_path()));

    // Checkout `feat` via BranchesPopup UI -> clean open buffer must reload immediately!
    app.modals.branches_popup.open = true;
    app.modals.branches_popup.branches = ws_a.list_branches().unwrap();
    let feat_idx = app
        .modals
        .branches_popup
        .branches
        .iter()
        .position(|b| !b.is_remote && b.name == "feat")
        .expect("feat branch");
    app.modals.branches_popup.selected_idx = feat_idx;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(click_label(&ctx, &mut app, "feat", 1400.0, 900.0));
    assert!(click_label(&ctx, &mut app, "Checkout", 1400.0, 900.0));
    assert_eq!(
        app.workspace.vfs.get(bid_a).unwrap().text(),
        "fn main() { /* feat */ }\n",
        "checking out branch via BranchesPopup must reload clean open buffers"
    );

    // Switching projects clears prior project's selection and find_results matches.
    app.panels.project_tree.selected = vec![crag_core::canonicalize_loose(&main_a)];
    app.panels.find_results.opts.query = "feat".into();
    app.panels.find_results.matches = crag_search::search_in_files_report(
        &crag_search::SearchScope::InProject(dir_a.path().to_path_buf()),
        Some(dir_a.path()),
        "",
        &app.panels.find_results.opts,
        &HashMap::new(),
        100,
        None,
    )
    .unwrap()
    .matches;
    assert!(!app.panels.find_results.matches.is_empty());
    app.open_project_folder(dir_b.path().to_path_buf(), true);
    assert!(app.panels.project_tree.selected.is_empty());
    assert!(app.panels.find_results.matches.is_empty());

    // CloseProject un-watches directory root.
    app.execute_action(&ctx, ActionId::CloseProject);
    assert!(app.workspace.vfs.watched_root().is_none());
}
