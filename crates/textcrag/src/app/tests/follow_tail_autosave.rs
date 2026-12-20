use super::harness::*;
use crate::app::*;
use crag_core::{ActionId, LineEnding};
use crag_vcs::PartialCommitFile;
use std::time::{Duration, Instant};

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

    // Disable follow-tail on Part 1's buffer and discard any leftover held jobs so periodic
    // polling cannot bleed into Part 2's watcher-triggered job count on slow CI runners.
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    assert!(!app.workspace.vfs.get(bid).unwrap().follow_tail);
    let _ = app.workers.take_held_tail_jobs();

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
    let held_clean: Vec<_> = app
        .workers
        .take_held_tail_jobs()
        .into_iter()
        .filter(|j| j.bid == clean_bid)
        .collect();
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
    git_cmd()
        .args(["config", "--local", "user.name", "Test"])
        .current_dir(repo_dir.path())
        .output()
        .unwrap();
    git_cmd()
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
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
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
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert_eq!(app.workers.branch_poll_submissions(), baseline_polls + 1);

    // Regaining focus triggers a PollBranch even before the interval expires
    let mut unfocused = make_raw(1200.0, 800.0);
    unfocused.focused = false;
    let _ = run_frame(&ctx, &mut app, unfocused);
    let before_focus_gain = app.workers.branch_poll_submissions();
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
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
