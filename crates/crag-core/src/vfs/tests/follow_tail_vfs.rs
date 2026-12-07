use super::super::*;
use crate::buffer::{is_disk_conflict_error, is_pending_tail_bytes_error, FileEncoding};
use crate::config::AppConfig;
use crate::undo::{TextEdit, UndoGroupKind};
use std::fs;
use std::time::{Duration, Instant};

#[test]
fn follow_tail_external_middle_edit_and_append_preserves_disk_draft_and_surfaces_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    let head = "H".repeat(700);
    let tail = "T".repeat(700);
    let orig_body = format!("{head}\nMIDDLE_OLD_12345\n{tail}\n");
    let modified_and_appended = format!("{head}\nMIDDLE_NEW_99999\n{tail}\nAPPENDED_LINE\n");
    assert_eq!(
        format!("{head}\nMIDDLE_OLD_12345\n{tail}\n").len(),
        format!("{head}\nMIDDLE_NEW_99999\n{tail}\n").len(),
        "middle edit must be same byte length outside 512-byte head/tail samples"
    );

    let cfg = AppConfig {
        auto_save_idle_enabled: true,
        auto_save_idle_secs: 1,
        auto_save_on_focus_loss: true,
        ensure_final_newline: false,
        ..Default::default()
    };

    // 1. Normal Save with Follow Tail enabled after external middle edit + append
    let log_manual = tmp.path().join("manual_tail.log");
    fs::write(&log_manual, &orig_body).unwrap();
    let mut vfs = WorkspaceVfs::new();
    let bid_manual = vfs.open_file(&log_manual).unwrap();
    vfs.get_mut(bid_manual).unwrap().follow_tail = true;
    let mut carets = HashMap::new();
    let mut c_manual = CaretSet::single(0);
    assert!(vfs.get_mut(bid_manual).unwrap().apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "LOCAL_DRAFT\n".to_string(),
        }],
        c_manual.clone(),
        CaretSet::single(12),
        UndoGroupKind::Typing,
    ));
    c_manual = CaretSet::single(12);
    carets.insert(bid_manual, c_manual);

    fs::write(&log_manual, &modified_and_appended).unwrap();
    let err = vfs
        .save_buffer(
            bid_manual,
            &cfg,
            carets.get_mut(&bid_manual).unwrap(),
            "Save",
            false,
        )
        .unwrap_err();
    assert!(is_disk_conflict_error(&err));
    assert_eq!(
        fs::read(&log_manual).unwrap(),
        modified_and_appended.as_bytes()
    );
    let buf_manual = vfs.get(bid_manual).unwrap();
    assert!(buf_manual.is_dirty());
    assert!(buf_manual.text().starts_with("LOCAL_DRAFT\n"));
    assert!(buf_manual.text().contains("MIDDLE_OLD_12345"));
    assert!(!buf_manual.text().contains("APPENDED_LINE"));
    assert!(vfs.has_conflict(bid_manual));
    assert!(vfs
        .conflict_for(bid_manual)
        .unwrap()
        .disk_text
        .contains("MIDDLE_NEW_99999"));

    // 2. Idle & focus-loss autosave with Follow Tail enabled after external middle edit + append
    let log_auto = tmp.path().join("auto_tail.log");
    fs::write(&log_auto, &orig_body).unwrap();
    let bid_auto = vfs.open_file(&log_auto).unwrap();
    vfs.get_mut(bid_auto).unwrap().follow_tail = true;
    let mut c_auto = CaretSet::single(0);
    assert!(vfs.get_mut(bid_auto).unwrap().apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "AUTO_DRAFT\n".to_string(),
        }],
        c_auto.clone(),
        CaretSet::single(11),
        UndoGroupKind::Typing,
    ));
    c_auto = CaretSet::single(11);
    vfs.get_mut(bid_auto).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(10));
    carets.insert(bid_auto, c_auto);

    fs::write(&log_auto, &modified_and_appended).unwrap();
    let auto_batch = vfs.auto_save_tick(&cfg, &mut carets);
    assert!(auto_batch.saved.is_empty());
    assert!(auto_batch.errors.is_empty());
    assert_eq!(auto_batch.deferred_tail, vec![bid_auto]);
    assert!(vfs.get(bid_auto).unwrap().needs_tail_verify());
    assert_eq!(
        fs::read(&log_auto).unwrap(),
        modified_and_appended.as_bytes()
    );
    assert!(vfs.get(bid_auto).unwrap().is_dirty());
    assert!(vfs
        .get(bid_auto)
        .unwrap()
        .text()
        .starts_with("AUTO_DRAFT\n"));

    let focus_batch = vfs.save_all_auto(&cfg, &mut carets, "Auto-Save (Focus Loss)");
    assert!(focus_batch.saved.is_empty());
    assert!(focus_batch.errors.is_empty());
    assert_eq!(focus_batch.deferred_tail, vec![bid_auto]);
    assert_eq!(
        fs::read(&log_auto).unwrap(),
        modified_and_appended.as_bytes()
    );

    // Background verification detects the middle edit without running on the autosave UI path
    let req = vfs
        .get_mut(bid_auto)
        .unwrap()
        .prepare_tail_poll()
        .expect("tail poll request");
    assert!(req.force_verify);
    let outcome = crate::execute_tail_poll(&req);
    match outcome {
        crate::TailPollOutcome::DirtyPrefixChanged {
            path,
            disk_bytes: Some(bytes),
            disk_snapshot: Some(snap),
        } => {
            vfs.queue_conflict_from_disk_bytes(bid_auto, path, &bytes, snap);
        }
        other => panic!("expected DirtyPrefixChanged, got: {other:?}"),
    }
    assert!(vfs.has_conflict(bid_auto));
    let post_conflict_auto = vfs.auto_save_tick(&cfg, &mut carets);
    assert!(post_conflict_auto.saved.is_empty());
    let post_conflict_focus = vfs.save_all_auto(&cfg, &mut carets, "Auto-Save (Focus Loss)");
    assert!(post_conflict_focus.saved.is_empty());
    assert_eq!(
        fs::read(&log_auto).unwrap(),
        modified_and_appended.as_bytes()
    );

    // 3. Genuine append (unchanged prefix) on a dirty Follow Tail buffer still absorbs and saves cleanly
    let log_genuine = tmp.path().join("genuine_append.log");
    fs::write(&log_genuine, &orig_body).unwrap();
    let bid_genuine = vfs.open_file(&log_genuine).unwrap();
    vfs.get_mut(bid_genuine).unwrap().follow_tail = true;
    let mut c_gen = CaretSet::single(0);
    assert!(vfs.get_mut(bid_genuine).unwrap().apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "GENUINE_DRAFT\n".to_string(),
        }],
        c_gen.clone(),
        CaretSet::single(14),
        UndoGroupKind::Typing,
    ));
    c_gen = CaretSet::single(14);
    carets.insert(bid_genuine, c_gen);

    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .append(true)
            .open(&log_genuine)
            .unwrap();
        f.write_all(b"GENUINE_TAIL\n").unwrap();
    }
    let saved = vfs
        .save_buffer(
            bid_genuine,
            &cfg,
            carets.get_mut(&bid_genuine).unwrap(),
            "Save",
            false,
        )
        .unwrap();
    assert!(saved.is_some());
    assert!(!vfs.has_conflict(bid_genuine));
    assert!(!vfs.get(bid_genuine).unwrap().is_dirty());
    let expected_genuine = format!("GENUINE_DRAFT\n{orig_body}GENUINE_TAIL\n");
    assert_eq!(fs::read_to_string(&log_genuine).unwrap(), expected_genuine);

    // 4. Clean Follow Tail buffer reloads full content when external middle edit + append arrives
    let log_clean = tmp.path().join("clean_middle.log");
    fs::write(&log_clean, &orig_body).unwrap();
    let bid_clean = vfs.open_file(&log_clean).unwrap();
    vfs.get_mut(bid_clean).unwrap().follow_tail = true;
    fs::write(&log_clean, &modified_and_appended).unwrap();
    assert!(vfs.get_mut(bid_clean).unwrap().poll_tail_append());
    assert_eq!(vfs.get(bid_clean).unwrap().text(), modified_and_appended);
    assert!(!vfs.get(bid_clean).unwrap().is_dirty());
}

#[test]
fn follow_tail_incomplete_utf8_and_utf16_bytes_defer_save_and_autosave_until_complete() {
    use std::io::Write;

    let tmp = tempfile::tempdir().unwrap();
    let cfg = AppConfig {
        auto_save_idle_enabled: true,
        auto_save_idle_secs: 1,
        auto_save_on_focus_loss: true,
        ensure_final_newline: false,
        ..Default::default()
    };

    // 1. UTF-8 log: dirty edit + incomplete € prefix (`E2 82`) defers manual Save and autosave
    let log_utf8 = tmp.path().join("split_euro.log");
    fs::write(&log_utf8, "cost: ").unwrap();
    let mut vfs = WorkspaceVfs::new();
    let bid = vfs.open_file(&log_utf8).unwrap();
    vfs.get_mut(bid).unwrap().follow_tail = true;
    let mut carets = HashMap::new();
    let mut c = CaretSet::single(0);
    assert!(vfs.get_mut(bid).unwrap().apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "LOCAL ".into(),
        }],
        c.clone(),
        CaretSet::single(6),
        UndoGroupKind::Typing,
    ));
    c = CaretSet::single(6);
    vfs.get_mut(bid).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(10));
    carets.insert(bid, c);

    // External writer appends first two bytes of '€' (U+20AC = E2 82 AC)
    {
        let mut f = fs::OpenOptions::new().append(true).open(&log_utf8).unwrap();
        f.write_all(&[0xE2, 0x82]).unwrap();
    }

    // Manual Save defers with a clear PendingTailBytesError and preserves disk & dirty draft
    let save_err = vfs
        .save_buffer(bid, &cfg, carets.get_mut(&bid).unwrap(), "Save", false)
        .unwrap_err();
    assert!(
        is_pending_tail_bytes_error(&save_err),
        "expected PendingTailBytesError, got: {save_err}"
    );
    assert!(save_err.to_string().contains("Save deferred"));
    assert_eq!(fs::read(&log_utf8).unwrap(), b"cost: \xE2\x82");
    assert!(vfs.get(bid).unwrap().is_dirty());
    assert_eq!(vfs.get(bid).unwrap().text(), "LOCAL cost: ");
    assert!(!vfs.has_conflict(bid));

    // Idle autosave, focus-loss autosave, and direct auto-save defer cleanly without dropping bytes
    let auto_batch = vfs.auto_save_tick(&cfg, &mut carets);
    assert!(auto_batch.saved.is_empty());
    assert!(auto_batch.errors.is_empty());
    let focus_batch = vfs.save_all_auto(&cfg, &mut carets, "Auto-Save (Focus Loss)");
    assert!(focus_batch.saved.is_empty());
    assert!(focus_batch.errors.is_empty());
    assert!(vfs
        .save_buffer(bid, &cfg, carets.get_mut(&bid).unwrap(), "Auto-Save", true)
        .unwrap()
        .is_none());
    assert_eq!(fs::read(&log_utf8).unwrap(), b"cost: \xE2\x82");
    assert!(vfs.get(bid).unwrap().is_dirty());
    assert!(!vfs.has_conflict(bid));

    // External-change polling does not raise a bogus conflict while incomplete bytes sit on disk
    let reloaded = vfs.poll_external_changes(&mut carets);
    assert!(reloaded.is_empty());
    assert!(!vfs.has_conflict(bid));

    // Append final byte `AC` -> poll completes '€' -> Save preserves both local draft and '€'
    {
        let mut f = fs::OpenOptions::new().append(true).open(&log_utf8).unwrap();
        f.write_all(&[0xAC]).unwrap();
    }
    assert!(vfs.get_mut(bid).unwrap().poll_tail_append());
    assert!(!vfs.get(bid).unwrap().has_pending_tail_bytes());
    assert_eq!(vfs.get(bid).unwrap().text(), "LOCAL cost: €");
    assert!(vfs.get(bid).unwrap().is_dirty());

    let saved = vfs
        .save_buffer(bid, &cfg, carets.get_mut(&bid).unwrap(), "Save", false)
        .unwrap();
    assert!(saved.is_some());
    assert!(!vfs.get(bid).unwrap().is_dirty());
    assert_eq!(fs::read_to_string(&log_utf8).unwrap(), "LOCAL cost: €");

    // 2. UTF-16 LE split code unit (`AC` of `AC 20` for '€') also defers Save until second byte arrives
    let log_u16 = tmp.path().join("split_utf16le.log");
    let u16_init = FileEncoding::Utf16Le.encode_with_bom("hi ", true);
    fs::write(&log_u16, &u16_init).unwrap();
    let bid_u16 = vfs.open_file(&log_u16).unwrap();
    assert_eq!(vfs.get(bid_u16).unwrap().encoding, FileEncoding::Utf16Le);
    vfs.get_mut(bid_u16).unwrap().follow_tail = true;
    let mut c_u16 = CaretSet::single(0);
    assert!(vfs.get_mut(bid_u16).unwrap().apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "X ".into(),
        }],
        c_u16.clone(),
        CaretSet::single(2),
        UndoGroupKind::Typing,
    ));
    c_u16 = CaretSet::single(2);
    carets.insert(bid_u16, c_u16);

    {
        let mut f = fs::OpenOptions::new().append(true).open(&log_u16).unwrap();
        f.write_all(&[0xAC]).unwrap(); // First byte of U+20AC in UTF-16 LE
    }
    let u16_err = vfs
        .save_buffer(
            bid_u16,
            &cfg,
            carets.get_mut(&bid_u16).unwrap(),
            "Save",
            false,
        )
        .unwrap_err();
    assert!(is_pending_tail_bytes_error(&u16_err));
    let mut expected_partial_u16 = u16_init;
    expected_partial_u16.push(0xAC);
    assert_eq!(fs::read(&log_u16).unwrap(), expected_partial_u16);
    assert!(vfs.get(bid_u16).unwrap().is_dirty());

    {
        let mut f = fs::OpenOptions::new().append(true).open(&log_u16).unwrap();
        f.write_all(&[0x20]).unwrap(); // Second byte of U+20AC in UTF-16 LE
    }
    assert!(vfs.get_mut(bid_u16).unwrap().poll_tail_append());
    assert_eq!(vfs.get(bid_u16).unwrap().text(), "X hi €");
    assert!(vfs
        .save_buffer(
            bid_u16,
            &cfg,
            carets.get_mut(&bid_u16).unwrap(),
            "Save",
            false,
        )
        .unwrap()
        .is_some());
    assert_eq!(
        fs::read(&log_u16).unwrap(),
        FileEncoding::Utf16Le.encode_with_bom("X hi €", true)
    );
}

#[test]
fn follow_tail_malformed_bytes_propagate_loss_and_block_save_and_autosave() {
    use std::io::Write;

    let tmp = tempfile::tempdir().unwrap();
    let log_path = tmp.path().join("malformed_tail.log");
    fs::write(&log_path, "line0\n").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let bid = vfs.open_file(&log_path).unwrap();
    vfs.get_mut(bid).unwrap().follow_tail = true;
    let mut carets = HashMap::new();
    let mut c = CaretSet::single(0);
    assert!(vfs.get_mut(bid).unwrap().apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "DRAFT ".into(),
        }],
        c.clone(),
        CaretSet::single(6),
        UndoGroupKind::Typing,
    ));
    c = CaretSet::single(6);
    vfs.get_mut(bid).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(10));
    carets.insert(bid, c);

    // Externally append `41 FF 42 0A` (invalid UTF-8 byte `0xFF` in the middle)
    {
        let mut f = fs::OpenOptions::new().append(true).open(&log_path).unwrap();
        f.write_all(&[0x41, 0xFF, 0x42, 0x0A]).unwrap();
    }

    let cfg = AppConfig {
        auto_save_idle_enabled: true,
        auto_save_idle_secs: 1,
        auto_save_on_focus_loss: true,
        ensure_final_newline: false,
        ..Default::default()
    };

    // Manual Save refuses with InvalidData and preserves disk bytes + dirty draft
    let save_err = vfs
        .save_buffer(bid, &cfg, carets.get_mut(&bid).unwrap(), "Save", false)
        .unwrap_err();
    assert_eq!(save_err.kind(), io::ErrorKind::InvalidData);
    assert!(vfs.get(bid).unwrap().had_decode_errors);
    assert!(vfs.get(bid).unwrap().is_dirty());
    assert_eq!(vfs.get(bid).unwrap().text(), "DRAFT line0\nA\u{FFFD}B\n");
    assert_eq!(fs::read(&log_path).unwrap(), b"line0\nA\xFFB\n");

    // Idle autosave, focus-loss autosave, direct autosave, and Save All must also refuse
    vfs.get_mut(bid).unwrap().last_edit_time = Some(Instant::now() - Duration::from_secs(10));
    let auto_batch = vfs.auto_save_tick(&cfg, &mut carets);
    assert!(auto_batch.saved.is_empty());
    assert!(!auto_batch.errors.is_empty());

    let focus_batch = vfs.save_all_auto(&cfg, &mut carets, "Auto-Save (Focus Loss)");
    assert!(focus_batch.saved.is_empty());
    assert!(!focus_batch.errors.is_empty());

    let direct_auto_err = vfs
        .save_buffer(bid, &cfg, carets.get_mut(&bid).unwrap(), "Auto-Save", true)
        .unwrap_err();
    assert_eq!(direct_auto_err.kind(), io::ErrorKind::InvalidData);

    let all_batch = vfs.save_all(&cfg, &mut carets, "Save All");
    assert!(all_batch.saved.is_empty());
    assert!(!all_batch.errors.is_empty());

    assert_eq!(fs::read(&log_path).unwrap(), b"line0\nA\xFFB\n");
    assert!(vfs.get(bid).unwrap().is_dirty());
    assert_eq!(vfs.get(bid).unwrap().text(), "DRAFT line0\nA\u{FFFD}B\n");

    // A subsequent valid append must NOT clear the sticky decode-loss flag
    {
        let mut f = fs::OpenOptions::new().append(true).open(&log_path).unwrap();
        f.write_all(b"valid_next\n").unwrap();
    }
    assert!(vfs.get_mut(bid).unwrap().poll_tail_append());
    assert!(vfs.get(bid).unwrap().had_decode_errors);
    let after_valid_err = vfs
        .save_buffer(bid, &cfg, carets.get_mut(&bid).unwrap(), "Save", false)
        .unwrap_err();
    assert_eq!(after_valid_err.kind(), io::ErrorKind::InvalidData);
    assert_eq!(fs::read(&log_path).unwrap(), b"line0\nA\xFFB\nvalid_next\n");
}
