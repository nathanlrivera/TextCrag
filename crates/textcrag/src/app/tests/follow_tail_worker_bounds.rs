use super::harness::*;
use crate::app::*;
use crag_core::ActionId;
use std::time::{Duration, Instant};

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
