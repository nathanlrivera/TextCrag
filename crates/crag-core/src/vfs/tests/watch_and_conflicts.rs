use super::super::*;
use super::make_dirty;
use crate::buffer::is_disk_conflict_error;
use crate::config::AppConfig;
use notify::{Event, EventKind};
use std::fs;
use std::time::{Duration, Instant};

#[test]
fn poll_external_changes_reloads_clean_buffers_and_handles_conflicts_and_cr() {
    let tmp = tempfile::tempdir().unwrap();
    let clean_p = tmp.path().join("clean.txt");
    let dirty_p = tmp.path().join("dirty.txt");
    let cr_p = tmp.path().join("mac_cr.txt");
    let untracked_p = tmp.path().join("untracked.txt");
    fs::write(&clean_p, "v1").unwrap();
    fs::write(&dirty_p, "base").unwrap();
    fs::write(&cr_p, "a\rb").unwrap();
    fs::write(&untracked_p, "x").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let clean_id = vfs.open_file(&clean_p).unwrap();
    let dirty_id = vfs.open_file(&dirty_p).unwrap();
    let cr_id = vfs.open_file(&cr_p).unwrap();

    let mut carets = HashMap::new();

    // Duplicate events for unchanged file -> skipped (same mtime and len)
    vfs.fs_tx.send(clean_p.clone()).unwrap();
    vfs.fs_tx.send(clean_p.clone()).unwrap();
    vfs.fs_tx.send(untracked_p).unwrap();
    assert!(vfs.poll_external_changes(&mut carets).is_empty());

    // Modify clean file externally (different length -> detected even in same mtime tick!)
    fs::write(&clean_p, "v2_longer").unwrap();
    vfs.fs_tx.send(clean_p).unwrap();
    let reloaded = vfs.poll_external_changes(&mut carets);
    assert_eq!(reloaded, vec![clean_id]);
    assert_eq!(vfs.get(clean_id).unwrap().text(), "v2_longer");

    // Dirty buffer whose disk content matches after CR normalization -> NO false conflict
    make_dirty(vfs.get_mut(cr_id).unwrap(), "\nc");
    fs::write(&cr_p, "a\rb\rc").unwrap();
    vfs.fs_tx.send(cr_p).unwrap();
    vfs.poll_external_changes(&mut carets);
    assert!(vfs.conflicts().is_empty());

    // Dirty buffer whose disk content differs -> queues conflict once (no duplicates)
    make_dirty(vfs.get_mut(dirty_id).unwrap(), "_local");
    fs::write(&dirty_p, "external_change").unwrap();
    vfs.fs_tx.send(dirty_p.clone()).unwrap();
    vfs.poll_external_changes(&mut carets);
    assert_eq!(vfs.conflicts().len(), 1);
    assert_eq!(vfs.conflicts()[0].buffer_id, dirty_id);
    assert_eq!(vfs.conflicts()[0].disk_text, "external_change");

    // Second external change while conflict is open does not duplicate conflict entry
    fs::write(&dirty_p, "external_change_2").unwrap();
    vfs.fs_tx.send(dirty_p).unwrap();
    vfs.poll_external_changes(&mut carets);
    assert_eq!(vfs.conflicts().len(), 1);
}

#[test]
fn reload_all_from_disk_and_watch_root_and_canonicalize_loose() {
    let tmp = tempfile::tempdir().unwrap();
    let f1 = tmp.path().join("r1.txt");
    let f2 = tmp.path().join("r2.txt");
    fs::write(&f1, "orig1").unwrap();
    fs::write(&f2, "orig2").unwrap();

    let mut vfs = WorkspaceVfs::new();
    // Watch root idempotency + invalid root ignored
    vfs.watch_root(&tmp.path().join("nonexistent_watch_dir"));
    vfs.watch_root(tmp.path());
    vfs.watch_root(tmp.path()); // hits early return

    let id1 = vfs.open_file(&f1).unwrap();
    let id2 = vfs.open_file(&f2).unwrap();
    let _u = vfs.new_untitled("U", "x");
    make_dirty(vfs.get_mut(id2).unwrap(), "_dirty");

    fs::write(&f1, "reloaded1").unwrap();
    fs::write(&f2, "reloaded2").unwrap();

    let mut carets = HashMap::new();
    let count = vfs.reload_all_from_disk(&mut carets);
    assert_eq!(count, 1);
    assert_eq!(vfs.get(id1).unwrap().text(), "reloaded1");
    assert_eq!(vfs.get(id2).unwrap().text(), "orig2_dirty");

    // Trigger a real filesystem modification under watched root to exercise notify callback
    fs::write(&f1, "watched_update").unwrap();
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        if !vfs.poll_external_changes(&mut carets).is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // canonicalize_loose on completely nonexistent ancestor chain falls back cleanly
    let bogus = Path::new("Z:\\nonexistent_dir_abc123\\child_xyz\\file.txt");
    assert_eq!(canonicalize_loose(bogus), bogus.to_path_buf());
    // Bare nonexistent filename (empty parent) and empty path (no parent / no file_name)
    let bare = Path::new("no_such_bare_file_xyz.txt");
    assert_eq!(canonicalize_loose(bare), bare.to_path_buf());
    assert_eq!(canonicalize_loose(Path::new("")), PathBuf::new());
}

#[test]
fn handle_fs_event_filters_non_modify_and_errors() {
    let (tx, rx) = unbounded();
    let p = PathBuf::from("watched.rs");

    // Modify event forwarded
    let ev_mod = Event::new(EventKind::Modify(notify::event::ModifyKind::Any)).add_path(p.clone());
    handle_fs_event(Ok(ev_mod), &tx);
    assert_eq!(rx.try_recv().ok(), Some(p.clone()));

    // Create event forwarded
    let ev_create =
        Event::new(EventKind::Create(notify::event::CreateKind::File)).add_path(p.clone());
    handle_fs_event(Ok(ev_create), &tx);
    assert_eq!(rx.try_recv().ok(), Some(p.clone()));

    // Remove event ignored
    let ev_rm = Event::new(EventKind::Remove(notify::event::RemoveKind::File)).add_path(p);
    handle_fs_event(Ok(ev_rm), &tx);
    assert!(rx.try_recv().is_err());

    // Watcher Err ignored
    handle_fs_event(Err(notify::Error::generic("simulated error")), &tx);
    assert!(rx.try_recv().is_err());
}

#[test]
fn external_conflict_and_prewatcher_edits_protect_idle_focus_save_and_resolve_overwrite() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("protected.txt");
    fs::write(&file, "v0_disk").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let bid = vfs.open_file(&file).unwrap();
    let mut carets = HashMap::new();
    let mut buf_carets = CaretSet::single(0);

    // Local dirty draft
    assert!(vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("local_draft", &mut buf_carets));
    vfs.get_mut(bid).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(5));
    carets.insert(bid, buf_carets);

    let cfg_autosave = AppConfig {
        auto_save_idle_enabled: true,
        auto_save_idle_secs: 1,
        auto_save_on_focus_loss: true,
        ensure_final_newline: false,
        ..Default::default()
    };

    // 1. Pre-watcher external edit V1 (before poll_external_changes runs)
    fs::write(&file, "external_v1").unwrap();

    // Idle autosave with expired idle timer must NOT overwrite V1; must queue conflict & preserve both
    let auto_batch = vfs.auto_save_tick(&cfg_autosave, &mut carets);
    assert!(auto_batch.saved.is_empty());
    assert!(!auto_batch.errors.is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), "external_v1");
    assert_eq!(vfs.get(bid).unwrap().text(), "local_draft");
    assert!(vfs.has_conflict(bid));

    // Focus-loss save_all_auto and explicit save_buffer / save_all must also refuse overwrite
    let focus_batch = vfs.save_all_auto(&cfg_autosave, &mut carets, "Auto-Save (Focus Loss)");
    assert!(focus_batch.saved.is_empty());
    assert!(vfs
        .save_buffer(
            bid,
            &cfg_autosave,
            carets.get_mut(&bid).unwrap(),
            "Save",
            false
        )
        .is_err());
    let all_batch = vfs.save_all(&cfg_autosave, &mut carets, "Save All");
    assert!(all_batch.saved.is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), "external_v1");
    assert_eq!(vfs.get(bid).unwrap().text(), "local_draft");

    // 2. Post-conflict V2 edit arriving after V1 conflict was presented:
    //    Overwrite Disk presented with V1 snapshot must detect V2 and refuse to overwrite V2!
    let presented_v1_snap = vfs.conflict_for(bid).unwrap().disk_snapshot.clone();
    fs::write(&file, "external_v2_newer").unwrap();
    let err = vfs
        .save_buffer_resolving_conflict(
            bid,
            &presented_v1_snap,
            &cfg_autosave,
            carets.get_mut(&bid).unwrap(),
            "Overwrite Disk",
        )
        .unwrap_err();
    assert!(is_disk_conflict_error(&err));
    assert_eq!(fs::read_to_string(&file).unwrap(), "external_v2_newer");
    assert_eq!(vfs.get(bid).unwrap().text(), "local_draft");
    assert_eq!(
        vfs.conflict_for(bid).unwrap().disk_text,
        "external_v2_newer"
    );

    // 3. Explicit Overwrite Disk with current V2 snapshot succeeds and clears conflict
    let current_v2_snap = vfs.conflict_for(bid).unwrap().disk_snapshot.clone();
    vfs.save_buffer_resolving_conflict(
        bid,
        &current_v2_snap,
        &cfg_autosave,
        carets.get_mut(&bid).unwrap(),
        "Overwrite Disk",
    )
    .unwrap();
    assert!(!vfs.has_conflict(bid));
    assert!(!vfs.get(bid).unwrap().is_dirty());
    assert_eq!(fs::read_to_string(&file).unwrap(), "local_draft");

    // 4. Pre-watcher external edit on explicit save_buffer (without any prior autosave/poll)
    assert!(vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("draft_2", carets.get_mut(&bid).unwrap()));
    fs::write(&file, "pre_watcher_v3").unwrap();
    let save_err = vfs
        .save_buffer(
            bid,
            &cfg_autosave,
            carets.get_mut(&bid).unwrap(),
            "Save",
            false,
        )
        .unwrap_err();
    assert!(is_disk_conflict_error(&save_err));
    assert_eq!(fs::read_to_string(&file).unwrap(), "pre_watcher_v3");
    assert_eq!(vfs.get(bid).unwrap().text(), "draft_2");
    assert!(vfs.has_conflict(bid));
}

#[test]
fn keep_memory_still_blocks_autosave_and_requires_explicit_overwrite_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("keep_mem.txt");
    fs::write(&file, "v0_initial\n").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let bid = vfs.open_file(&file).unwrap();
    let mut carets = HashMap::new();
    let mut cs = CaretSet::single(0);
    assert!(vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("local_draft\n", &mut cs));
    vfs.get_mut(bid).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(10));
    carets.insert(bid, cs);

    let cfg = AppConfig {
        auto_save_idle_enabled: true,
        auto_save_idle_secs: 1,
        auto_save_on_focus_loss: true,
        ensure_final_newline: false,
        ..Default::default()
    };

    // External V1 triggers conflict
    fs::write(&file, "external_v1\n").unwrap();
    vfs.queue_conflict_from_disk(bid).unwrap();
    assert!(vfs.has_conflict(bid));

    // User clicks "Keep Memory": hides banner, keeps local draft, does NOT promote V1 to baseline
    vfs.dismiss_conflict(bid);
    assert!(!vfs.has_conflict(bid));

    // Next idle autosave & focus-loss autosave must NOT overwrite external V1
    vfs.get_mut(bid).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(10));
    let auto_batch = vfs.auto_save_tick(&cfg, &mut carets);
    assert!(auto_batch.saved.is_empty());
    let focus_batch = vfs.save_all_auto(&cfg, &mut carets, "Auto-Save (Focus Loss)");
    assert!(focus_batch.saved.is_empty());
    assert_eq!(fs::read(&file).unwrap(), b"external_v1\n");
    assert_eq!(vfs.get(bid).unwrap().text(), "local_draft\n");

    // Ordinary manual Save must reject & re-present conflict for explicit overwrite approval
    let err = vfs
        .save_buffer(bid, &cfg, carets.get_mut(&bid).unwrap(), "Save", false)
        .unwrap_err();
    assert!(is_disk_conflict_error(&err));
    assert!(vfs.has_conflict(bid));
    assert_eq!(fs::read(&file).unwrap(), b"external_v1\n");

    // Explicit Overwrite Disk with V1 snapshot succeeds
    let v1_snap = vfs.conflict_for(bid).unwrap().disk_snapshot.clone();
    vfs.save_buffer_resolving_conflict(
        bid,
        &v1_snap,
        &cfg,
        carets.get_mut(&bid).unwrap(),
        "Overwrite Disk",
    )
    .unwrap();
    assert!(!vfs.has_conflict(bid));
    assert!(!vfs.get(bid).unwrap().is_dirty());
    assert_eq!(fs::read(&file).unwrap(), b"local_draft\n");

    // Second external edit V2 after overwrite approval is detected and protected
    assert!(vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("draft_after_approve\n", carets.get_mut(&bid).unwrap()));
    vfs.get_mut(bid).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(10));
    fs::write(&file, "external_v2_after_approve\n").unwrap();
    let auto_v2 = vfs.auto_save_tick(&cfg, &mut carets);
    assert!(auto_v2.saved.is_empty());
    assert!(!auto_v2.errors.is_empty());
    assert!(vfs.has_conflict(bid));
    assert_eq!(fs::read(&file).unwrap(), b"external_v2_after_approve\n");
    assert_eq!(vfs.get(bid).unwrap().text(), "draft_after_approve\n");
}

#[test]
fn legacy_session_keep_memory_blocks_autosave_save_all_and_requires_valid_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("legacy_restore.txt");
    fs::write(&file, "external_v1\n").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let bid = vfs.open_file(&file).unwrap();
    let mut carets = HashMap::new();
    let mut cs = CaretSet::single(0);
    assert!(vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("recovered_draft\n", &mut cs));
    // Simulate legacy Hot Exit session restore without a disk baseline
    vfs.get_mut(bid).unwrap().set_disk_snapshot(None);
    vfs.get_mut(bid).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(10));
    carets.insert(bid, cs);
    vfs.queue_conflict_from_disk(bid).unwrap();
    assert!(vfs.has_conflict(bid));

    let cfg = AppConfig {
        auto_save_idle_enabled: true,
        auto_save_idle_secs: 1,
        auto_save_on_focus_loss: true,
        ensure_final_newline: false,
        ..Default::default()
    };

    // Click "Keep Memory": hides banner while keeping draft and unknown baseline protected
    vfs.dismiss_conflict(bid);
    assert!(!vfs.has_conflict(bid));
    assert!(vfs.get(bid).unwrap().disk_snapshot.is_none());

    // Idle autosave, focus-loss autosave, direct autosave, save_all, save_buffers, and manual Save
    // must ALL refuse to overwrite external_v1.
    let auto_tick = vfs.auto_save_tick(&cfg, &mut carets);
    assert!(auto_tick.saved.is_empty());
    let focus_auto = vfs.save_all_auto(&cfg, &mut carets, "Auto-Save (Focus Loss)");
    assert!(focus_auto.saved.is_empty());
    assert!(vfs
        .save_buffer(bid, &cfg, carets.get_mut(&bid).unwrap(), "Auto-Save", true)
        .unwrap()
        .is_none());

    let save_all_res = vfs.save_all(&cfg, &mut carets, "Save All");
    assert!(save_all_res.saved.is_empty());
    assert!(!save_all_res.errors.is_empty());
    assert!(vfs.has_conflict(bid));
    assert_eq!(fs::read(&file).unwrap(), b"external_v1\n");
    assert_eq!(vfs.get(bid).unwrap().text(), "recovered_draft\n");

    // Dismiss again, then test save_buffers and ordinary manual Save
    vfs.dismiss_conflict(bid);
    assert!(!vfs.has_conflict(bid));
    let save_bufs = vfs.save_buffers(&[bid], &cfg, &mut carets, "Save Selected");
    assert!(save_bufs.saved.is_empty());
    assert!(!save_bufs.errors.is_empty());
    assert!(vfs.has_conflict(bid));

    vfs.dismiss_conflict(bid);
    assert!(!vfs.has_conflict(bid));
    let manual_err = vfs
        .save_buffer(bid, &cfg, carets.get_mut(&bid).unwrap(), "Save", false)
        .unwrap_err();
    assert!(is_disk_conflict_error(&manual_err));
    assert!(vfs.has_conflict(bid));
    assert_eq!(fs::read(&file).unwrap(), b"external_v1\n");
    assert_eq!(vfs.get(bid).unwrap().text(), "recovered_draft\n");
    assert_eq!(vfs.conflict_for(bid).unwrap().disk_text, "external_v1\n");

    // External V2 arrives after V1 was presented: approval tied to V1 must be rejected
    let v1_snap = vfs.conflict_for(bid).unwrap().disk_snapshot.clone();
    fs::write(&file, "external_v2\n").unwrap();
    let stale_err = vfs
        .save_buffer_resolving_conflict(
            bid,
            &v1_snap,
            &cfg,
            carets.get_mut(&bid).unwrap(),
            "Overwrite Disk",
        )
        .unwrap_err();
    assert!(is_disk_conflict_error(&stale_err));
    assert!(vfs.has_conflict(bid));
    assert_eq!(fs::read(&file).unwrap(), b"external_v2\n");
    assert_eq!(vfs.get(bid).unwrap().text(), "recovered_draft\n");
    assert_eq!(vfs.conflict_for(bid).unwrap().disk_text, "external_v2\n");

    // Approval tied to current V2 succeeds, then external V3 invalidates it
    let v2_snap = vfs.conflict_for(bid).unwrap().disk_snapshot.clone();
    vfs.save_buffer_resolving_conflict(
        bid,
        &v2_snap,
        &cfg,
        carets.get_mut(&bid).unwrap(),
        "Overwrite Disk",
    )
    .unwrap();
    assert!(!vfs.has_conflict(bid));
    assert!(!vfs.get(bid).unwrap().is_dirty());
    assert_eq!(fs::read(&file).unwrap(), b"recovered_draft\n");

    assert!(vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("draft_after_v2\n", carets.get_mut(&bid).unwrap()));
    fs::write(&file, "external_v3\n").unwrap();
    let v3_err = vfs
        .save_buffer(bid, &cfg, carets.get_mut(&bid).unwrap(), "Save", false)
        .unwrap_err();
    assert!(is_disk_conflict_error(&v3_err));
    assert!(vfs.has_conflict(bid));
    assert_eq!(fs::read(&file).unwrap(), b"external_v3\n");
}

#[test]
fn reload_all_clears_conflicts_and_poll_detects_eol_only_disk_change() {
    let tmp = tempfile::tempdir().unwrap();
    let f1 = tmp.path().join("conflict_reload.txt");
    let f2 = tmp.path().join("eol_only.txt");
    fs::write(&f1, "v1\n").unwrap();
    fs::write(&f2, "a\nb\n").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let id1 = vfs.open_file(&f1).unwrap();
    let id2 = vfs.open_file(&f2).unwrap();
    let mut carets = HashMap::new();

    // (a) Queue a conflict and dismissed conflict, then undo back to clean and reload_all_from_disk
    let mut c1 = CaretSet::single(3);
    make_dirty(vfs.get_mut(id1).unwrap(), "local");
    fs::write(&f1, "external_v2\n").unwrap();
    vfs.queue_conflict_from_disk(id1);
    assert!(vfs.has_conflict(id1));
    assert!(vfs.get_mut(id1).unwrap().undo(&mut c1));
    assert!(!vfs.get(id1).unwrap().is_dirty());
    vfs.dismiss_conflict(id1);
    assert!(vfs.dismissed_conflicts.contains_key(&id1));
    // Re-queue conflict too on clean buffer? Verify reload_all clears both conflicts & dismissed_conflicts
    vfs.queue_conflict_from_disk(id1);
    assert!(vfs.has_conflict(id1));
    // Reload both clean buffers and verify conflicts & dismissed_conflicts are cleared
    assert_eq!(vfs.reload_all_from_disk(&mut carets), 2);
    assert!(!vfs.has_conflict(id1));
    assert!(!vfs.dismissed_conflicts.contains_key(&id1));
    assert_eq!(vfs.get(id1).unwrap().text(), "external_v2\n");

    // (b) Dirty LF buffer whose disk file is rewritten externally with CRLF (same normalized text,
    //     different raw bytes) must surface a conflict during poll_external_changes.
    make_dirty(vfs.get_mut(id2).unwrap(), "c");
    assert_eq!(vfs.get(id2).unwrap().text(), "a\nb\nc");
    fs::write(&f2, "a\r\nb\r\nc").unwrap();
    vfs.fs_tx.send(f2).unwrap();
    vfs.poll_external_changes(&mut carets);
    assert!(vfs.has_conflict(id2));
}

#[test]
fn watch_ignore_strips_canonical_alias_under_target_parent() {
    use super::super::watch::is_ignored_watch_path_with_roots;

    let raw_root = Path::new("/var/tmp/target/ws");
    let canon_root = Path::new("/private/var/tmp/target/ws");
    assert!(!is_ignored_watch_path_with_roots(
        Some((raw_root, canon_root)),
        Path::new("/private/var/tmp/target/ws/src/main.rs")
    ));
    assert!(is_ignored_watch_path_with_roots(
        Some((raw_root, canon_root)),
        Path::new("/private/var/tmp/target/ws/target/debug/app")
    ));
}
