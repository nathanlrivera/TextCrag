use super::super::*;
use super::make_dirty;
use crate::config::AppConfig;
use std::fs;
use std::time::{Duration, Instant};

#[test]
fn save_all_and_auto_save_tick_respect_dirty_readonly_untitled_and_idle_window() {
    let tmp = tempfile::tempdir().unwrap();
    let writable = tmp.path().join("w.txt");
    let clean = tmp.path().join("c.txt");
    let ro = tmp.path().join("r.txt");
    fs::write(&writable, "one").unwrap();
    fs::write(&clean, "two").unwrap();
    fs::write(&ro, "three").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let w_id = vfs.open_file(&writable).unwrap();
    let c_id = vfs.open_file(&clean).unwrap();
    let r_id = vfs.open_file(&ro).unwrap();
    let u_id = vfs.new_untitled("Untitled", "draft");

    make_dirty(vfs.get_mut(w_id).unwrap(), "!");
    make_dirty(vfs.get_mut(r_id).unwrap(), "!");
    vfs.get_mut(r_id).unwrap().read_only = true;
    make_dirty(vfs.get_mut(u_id).unwrap(), "!");

    let mut cfg = AppConfig {
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut carets = HashMap::new();
    carets.insert(w_id, CaretSet::single(4));

    // auto_save_tick disabled -> saves nothing
    cfg.auto_save_idle_enabled = false;
    let res = vfs.auto_save_tick(&cfg, &mut carets);
    assert!(res.saved.is_empty());
    assert!(res.errors.is_empty());

    // auto_save_tick enabled, but edit just happened -> not idle yet
    cfg.auto_save_idle_enabled = true;
    cfg.auto_save_idle_secs = 5;
    let res = vfs.auto_save_tick(&cfg, &mut carets);
    assert!(res.saved.is_empty());
    assert!(res.errors.is_empty());

    // Backdate last_edit_time beyond idle window -> saves only writable dirty file
    vfs.get_mut(w_id).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(10));
    let auto_batch = vfs.auto_save_tick(&cfg, &mut carets);
    assert!(auto_batch.errors.is_empty());
    let auto_events = auto_batch.saved;
    assert_eq!(auto_events.len(), 1);
    assert_eq!(auto_events[0].buffer_id, w_id);
    assert_eq!(auto_events[0].label, "Auto-Save");
    assert_eq!(fs::read_to_string(&writable).unwrap(), "one!");
    assert!(!vfs.get(w_id).unwrap().is_dirty());
    assert!(!vfs.get(c_id).unwrap().is_dirty());

    // Dirty again and test save_all
    make_dirty(vfs.get_mut(w_id).unwrap(), "?");
    let save_batch = vfs.save_all(&cfg, &mut carets, "Save All");
    assert!(save_batch.errors.is_empty());
    let events = save_batch.saved;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].label, "Save All");
    assert_eq!(vfs.get(events[0].buffer_id).unwrap().text(), "one!?");
    assert_eq!(fs::read_to_string(&writable).unwrap(), "one!?");
}

#[test]
fn save_all_auto_save_poll_and_reload_handle_io_errors_gracefully() {
    let tmp = tempfile::tempdir().unwrap();
    let dir_target = tmp.path().join("is_a_directory");
    fs::create_dir_all(&dir_target).unwrap();
    let clean_del = tmp.path().join("clean_del.txt");
    let dirty_del = tmp.path().join("dirty_del.txt");
    let fail_save = tmp.path().join("fail_save.txt");
    fs::write(&clean_del, "clean").unwrap();
    fs::write(&dirty_del, "dirty").unwrap();
    fs::write(&fail_save, "orig").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let clean_id = vfs.open_file(&clean_del).unwrap();
    let dirty_id = vfs.open_file(&dirty_del).unwrap();
    let fail_id = vfs.open_file(&fail_save).unwrap();

    // Point fail_save buffer at an existing directory so buf.save() returns Err
    make_dirty(vfs.get_mut(fail_id).unwrap(), "!");
    vfs.get_mut(fail_id).unwrap().path = Some(dir_target);
    vfs.get_mut(fail_id).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(30));

    let cfg = AppConfig {
        auto_save_idle_enabled: true,
        auto_save_idle_secs: 1,
        ..Default::default()
    };
    let mut carets = HashMap::new();
    // save_all and auto_save_tick surface save errors in SaveBatchResult without emitting SavedEvent
    let save_res = vfs.save_all(&cfg, &mut carets, "Save All");
    assert!(save_res.saved.is_empty());
    assert_eq!(save_res.errors.len(), 1);
    vfs.get_mut(fail_id).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(30));
    let auto_res = vfs.auto_save_tick(&cfg, &mut carets);
    assert!(auto_res.saved.is_empty());
    assert_eq!(auto_res.errors.len(), 1);

    // Delete clean_del and dirty_del from disk and trigger poll_external_changes + reload_all
    make_dirty(vfs.get_mut(dirty_id).unwrap(), "_edit");
    fs::remove_file(&clean_del).unwrap();
    fs::remove_file(&dirty_del).unwrap();

    vfs.fs_tx.send(clean_del).unwrap();
    vfs.fs_tx.send(dirty_del).unwrap();
    // Also simulate a stale path_to_id pointing to a missing buffer id
    let stale = tmp.path().join("stale.txt");
    vfs.path_to_id
        .insert(canonicalize_loose(&stale), BufferId(9999));
    vfs.fs_tx.send(stale).unwrap();

    let reloaded = vfs.poll_external_changes(&mut carets);
    assert!(reloaded.is_empty());
    assert!(vfs.conflicts().is_empty());

    // reload_all_from_disk skips clean buffer whose file was deleted on disk
    assert_eq!(vfs.get(clean_id).unwrap().text(), "clean");
    assert_eq!(vfs.reload_all_from_disk(&mut carets), 0);
}

#[test]
fn save_buffers_only_saves_requested_subset_and_wake_callback_fires_on_watch_events() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a.txt");
    let b = tmp.path().join("b.txt");
    fs::write(&a, "a_disk\n").unwrap();
    fs::write(&b, "b_disk\n").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let wake_hits = Arc::new(AtomicUsize::new(0));
    let wake_hits_cb = Arc::clone(&wake_hits);
    vfs.watch_root(tmp.path());
    // Registering the wake callback AFTER watch_root must still wake on live watcher events
    vfs.set_fs_wake_callback(Arc::new(move || {
        wake_hits_cb.fetch_add(1, Ordering::Release);
    }));

    let id_a = vfs.open_file(&a).unwrap();
    let id_b = vfs.open_file(&b).unwrap();
    make_dirty(vfs.get_mut(id_a).unwrap(), "a_draft");
    make_dirty(vfs.get_mut(id_b).unwrap(), "b_commit");

    let cfg = AppConfig {
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut carets = HashMap::new();
    let batch = vfs.save_buffers(&[id_b], &cfg, &mut carets, "Pre-Commit Save");
    assert_eq!(batch.saved.len(), 1);
    assert_eq!(batch.saved[0].buffer_id, id_b);
    // Unchecked draft `a` remains dirty in memory and unchanged on disk
    assert!(vfs.get(id_a).unwrap().is_dirty());
    assert_eq!(fs::read_to_string(&a).unwrap(), "a_disk\n");
    assert!(!vfs.get(id_b).unwrap().is_dirty());
    assert_eq!(fs::read_to_string(&b).unwrap(), "b_disk\nb_commit");

    // External change triggers fs wake callback and conflict dismissal prevents re-looping
    fs::write(&a, "a_external_change\n").unwrap();
    let deadline = Instant::now() + Duration::from_millis(1500);
    while wake_hits.load(Ordering::Acquire) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        wake_hits.load(Ordering::Acquire) > 0,
        "watcher must invoke registered fs wake callback when workspace file changes"
    );

    let reloaded = vfs.poll_external_changes(&mut carets);
    assert!(reloaded.is_empty());
    assert_eq!(vfs.conflicts().len(), 1);
    assert_eq!(vfs.conflicts()[0].buffer_id, id_a);

    // Dismissing conflict ("Keep Memory") syncs disk metadata so idle polling does not re-alert
    vfs.dismiss_conflict(id_a);
    assert!(vfs.conflicts().is_empty());
    let _ = vfs.poll_external_changes(&mut carets);
    assert!(
        vfs.conflicts().is_empty(),
        "dismissed conflict should not immediately re-trigger without another external edit"
    );
}

#[test]
fn untouched_and_lossy_decoded_files_preserve_disk_bytes_on_save() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join(".editorconfig"),
        "root = true\n[*.utf8]\ncharset = utf-8\n",
    )
    .unwrap();

    // 1. Invalid UTF-8 byte under .editorconfig charset=utf-8: manual Save fails and keeps bytes
    let bad_path = tmp.path().join("invalid.utf8");
    let bad_raw = b"alpha \x80 omega\n";
    fs::write(&bad_path, bad_raw).unwrap();

    let mut vfs = WorkspaceVfs::new();
    let bid_bad = vfs.open_file(&bad_path).unwrap();
    assert!(vfs.get(bid_bad).unwrap().had_decode_errors);
    assert!(!vfs.get(bid_bad).unwrap().is_dirty());

    let cfg = AppConfig {
        ensure_final_newline: true,
        trim_trailing_whitespace: crate::TrimWhitespaceMode::All,
        ..Default::default()
    };
    let mut carets = CaretSet::single(0);
    let err = vfs
        .save_buffer(bid_bad, &cfg, &mut carets, "Save", false)
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    assert_eq!(fs::read(&bad_path).unwrap(), bad_raw);

    // 2. Untouched valid file with mixed EOLs and trailing spaces: manual Save is a no-op
    let mixed_path = tmp.path().join("mixed.txt");
    let mixed_raw = b"one  \r\ntwo\nthree\r\nno_nl";
    fs::write(&mixed_path, mixed_raw).unwrap();
    let bid_mixed = vfs.open_file(&mixed_path).unwrap();
    assert!(!vfs.get(bid_mixed).unwrap().had_decode_errors);
    assert!(!vfs.get(bid_mixed).unwrap().is_dirty());
    assert!(vfs
        .save_buffer(bid_mixed, &cfg, &mut carets, "Save", false)
        .unwrap()
        .is_none());
    assert_eq!(fs::read(&mixed_path).unwrap(), mixed_raw);
}

#[test]
fn save_buffer_as_rejects_collision_with_another_open_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let fa = tmp.path().join("a.txt");
    let fb = tmp.path().join("b.txt");
    fs::write(&fa, "from_a").unwrap();
    fs::write(&fb, "from_b").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let id_a = vfs.open_file(&fa).unwrap();
    let id_b = vfs.open_file(&fb).unwrap();

    let cfg = AppConfig::default();
    let mut carets = CaretSet::single(0);
    let err = vfs
        .save_buffer_as(id_a, fb.clone(), &cfg, &mut carets)
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(&fb).unwrap(), "from_b");
    assert_eq!(vfs.id_for_path(&fa), Some(id_a));
    assert_eq!(vfs.id_for_path(&fb), Some(id_b));
}
