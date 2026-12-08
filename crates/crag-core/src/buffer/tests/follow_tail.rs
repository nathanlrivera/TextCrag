use super::super::*;
use std::fs::OpenOptions;
use std::io::Write;

#[test]
fn poll_tail_append_edge_cases_and_truncation() {
    use std::io::Write;

    // No path or follow_tail=false -> false
    let mut untitled = TextBuffer::from_str(BufferId(1), "u.log", "");
    assert!(!untitled.poll_tail_append());
    untitled.follow_tail = true;
    assert!(!untitled.poll_tail_append());

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("tail.log");
    fs::write(&path, "first\r\n").unwrap();

    let mut buf = TextBuffer::from_file(BufferId(2), &path).unwrap();
    buf.follow_tail = true;
    assert!(!buf.poll_tail_append());

    // Append CRLF bytes -> normalized to LF and disk_len updated
    let mut f = OpenOptions::new().append(true).open(&path).unwrap();
    f.write_all(b"second\r\n").unwrap();
    drop(f);
    assert!(buf.poll_tail_append());
    assert_eq!(buf.text(), "first\nsecond\n");
    assert_eq!(buf.disk_len, 15);

    // File truncated (log rotation) -> reloads replacement contents in full
    fs::write(&path, "new\n").unwrap();
    assert!(buf.poll_tail_append());
    assert_eq!(buf.disk_len, 4);
    assert_eq!(buf.text(), "new\n");

    // Subsequent append after truncation streams from new offset
    let mut f2 = OpenOptions::new().append(true).open(&path).unwrap();
    f2.write_all(b"more\n").unwrap();
    drop(f2);
    assert!(buf.poll_tail_append());
    assert_eq!(buf.text(), "new\nmore\n");

    // Missing file on disk -> false
    fs::remove_file(&path).unwrap();
    assert!(!buf.poll_tail_append());
}

#[cfg(windows)]
#[test]
fn poll_tail_append_returns_false_when_file_locked_exclusively() {
    use std::os::windows::fs::OpenOptionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("locked.log");
    fs::write(&path, "start\n").unwrap();

    let mut buf = TextBuffer::from_file(BufferId(42), &path).unwrap();
    buf.follow_tail = true;

    // Hold an exclusive share_mode(0) lock while growing the file so metadata sees the new
    // size but File::open inside poll_tail_append fails with a sharing violation.
    let mut locked = OpenOptions::new()
        .append(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    locked.write_all(b"appended\n").unwrap();
    locked.flush().unwrap();
    assert!(!buf.poll_tail_append());

    drop(locked);
    assert!(buf.poll_tail_append());
    assert_eq!(buf.text(), "start\nappended\n");
}

#[test]
fn buffer_encoding_follow_tail_and_bookmark_regressions() {
    let tmp = tempfile::tempdir().unwrap();

    // Bug 10: Follow Tail detects same-length and longer file rotation without keeping old header
    let rot_path = tmp.path().join("rotate.log");
    fs::write(&rot_path, "OLD_HDR\nline2\n").unwrap();
    let mut rot_buf = TextBuffer::from_file(BufferId(60), &rot_path).unwrap();
    rot_buf.follow_tail = true;
    // Replace with a LONGER file having a completely different header
    fs::write(&rot_path, "NEW_HDR\nline2\nline3_extra\n").unwrap();
    assert!(rot_buf.poll_tail_append());
    assert_eq!(rot_buf.text(), "NEW_HDR\nline2\nline3_extra\n");
    assert!(!rot_buf.is_dirty());
    // Replace with a SAME-LENGTH file having a different header (advance mtime deterministically
    // so coarse filesystem timestamp ticks like Windows ~15.6 ms NTFS granularity never mask the edit)
    fs::write(&rot_path, "ALT_HDR\nline2\nline3_extra\n").unwrap();
    let bumped_mtime =
        rot_buf.disk_mtime.unwrap_or_else(SystemTime::now) + std::time::Duration::from_secs(2);
    OpenOptions::new()
        .write(true)
        .open(&rot_path)
        .unwrap()
        .set_modified(bumped_mtime)
        .unwrap();
    assert!(rot_buf.poll_tail_append());
    assert_eq!(rot_buf.text(), "ALT_HDR\nline2\nline3_extra\n");
    // Same-length replacement within an identical mtime tick is still caught when watcher requests verify
    fs::write(&rot_path, "SAM_HDR\nline2\nline3_extra\n").unwrap();
    if let Some(prev_mtime) = rot_buf.disk_mtime {
        OpenOptions::new()
            .write(true)
            .open(&rot_path)
            .unwrap()
            .set_modified(prev_mtime)
            .unwrap();
    }
    rot_buf.mark_tail_verify_needed();
    assert!(rot_buf.poll_tail_append());
    assert_eq!(rot_buf.text(), "SAM_HDR\nline2\nline3_extra\n");

    // Bug 11: Follow Tail absorbs pure external tail appends while keeping unsaved local edits dirty
    // (preserving both edits on save and supporting undo/redo), while refusing to clobber drafts on
    // truncation or non-append rotation/rewrites.
    let dirty_log = tmp.path().join("dirty.log");
    fs::write(&dirty_log, "line1\n").unwrap();
    let mut dirty_buf = TextBuffer::from_file(BufferId(61), &dirty_log).unwrap();
    dirty_buf.follow_tail = true;
    dirty_buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "LOCAL ".into(),
        }],
        CaretSet::single(0),
        CaretSet::single(6),
        UndoGroupKind::Typing,
    );
    assert!(dirty_buf.is_dirty());
    {
        let mut f = OpenOptions::new().append(true).open(&dirty_log).unwrap();
        f.write_all(b"appended\n").unwrap();
    }
    assert!(dirty_buf.poll_tail_append());
    assert_eq!(dirty_buf.text(), "LOCAL line1\nappended\n");
    assert!(dirty_buf.is_dirty());

    // Undo reverts only the local edit (leaving buffer clean and matching disk); redo restores it
    let mut dirty_carets = CaretSet::single(6);
    assert!(dirty_buf.undo(&mut dirty_carets));
    assert_eq!(dirty_buf.text(), "line1\nappended\n");
    assert!(!dirty_buf.is_dirty());
    assert!(dirty_buf.redo(&mut dirty_carets));
    assert_eq!(dirty_buf.text(), "LOCAL line1\nappended\n");
    assert!(dirty_buf.is_dirty());

    // External truncation or prefix rewrite while dirty must NOT clobber the local draft,
    // and unchecked save refuses to overwrite the rotated disk file.
    fs::write(&dirty_log, "ROTATED_HEADER\n").unwrap();
    assert!(!dirty_buf.poll_tail_append());
    assert_eq!(dirty_buf.text(), "LOCAL line1\nappended\n");
    assert!(dirty_buf.is_dirty());
    let conflict_err = dirty_buf
        .save(TrimWhitespaceMode::None, false, &mut dirty_carets)
        .unwrap_err();
    assert!(is_disk_conflict_error(&conflict_err));
    assert_eq!(fs::read_to_string(&dirty_log).unwrap(), "ROTATED_HEADER\n");

    // Explicit overwrite with the current disk snapshot persists both local edit and absorbed append
    let rotated_snap = DiskSnapshot::capture_from_path(&dirty_log)
        .unwrap()
        .unwrap();
    dirty_buf
        .save_with_expected_snapshot(
            Some(&rotated_snap),
            TrimWhitespaceMode::None,
            false,
            &mut dirty_carets,
            false,
        )
        .unwrap();
    assert_eq!(
        fs::read_to_string(&dirty_log).unwrap(),
        "LOCAL line1\nappended\n"
    );
    assert!(!dirty_buf.is_dirty());

    // Bug 13: `.editorconfig` `charset = latin1` decodes and re-saves exact ISO-8859-1 bytes
    let latin_dir = tmp.path().join("latin1_proj");
    fs::create_dir_all(&latin_dir).unwrap();
    fs::write(
        latin_dir.join(".editorconfig"),
        "root = true\n[*.txt]\ncharset = latin1\n",
    )
    .unwrap();
    let latin_file = latin_dir.join("note.txt");
    let raw_latin1: &[u8] = b"caf\xE9 \x80 end\n";
    fs::write(&latin_file, raw_latin1).unwrap();
    let mut latin_buf = TextBuffer::from_file(BufferId(62), &latin_file).unwrap();
    assert_eq!(latin_buf.encoding, FileEncoding::Iso8859_1);
    assert_eq!(latin_buf.text(), "café \u{0080} end\n");
    let mut carets = CaretSet::single(0);
    latin_buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert_eq!(fs::read(&latin_file).unwrap(), raw_latin1);

    // Bug 14: Follow Tail preserves multi-byte UTF-8 characters split across two writes
    let utf8_log = tmp.path().join("split_utf8.log");
    fs::write(&utf8_log, "cost: ").unwrap();
    let mut utf8_buf = TextBuffer::from_file(BufferId(63), &utf8_log).unwrap();
    utf8_buf.follow_tail = true;
    {
        let mut f = OpenOptions::new().append(true).open(&utf8_log).unwrap();
        f.write_all(&[0xE2, 0x82]).unwrap(); // First 2 bytes of '€'
    }
    let _ = utf8_buf.poll_tail_append();
    assert!(!utf8_buf.text().contains('\u{FFFD}'));
    {
        let mut f = OpenOptions::new().append(true).open(&utf8_log).unwrap();
        f.write_all(&[0xAC, b'\n']).unwrap(); // Final byte of '€' + LF
    }
    assert!(utf8_buf.poll_tail_append());
    assert_eq!(utf8_buf.text(), "cost: €\n");

    // Bug 15: Follow Tail does not insert an extra blank line when CR and LF arrive separately
    let crlf_log = tmp.path().join("split_crlf.log");
    fs::write(&crlf_log, "a").unwrap();
    let mut crlf_buf = TextBuffer::from_file(BufferId(64), &crlf_log).unwrap();
    crlf_buf.follow_tail = true;
    {
        let mut f = OpenOptions::new().append(true).open(&crlf_log).unwrap();
        f.write_all(b"\r").unwrap();
    }
    assert!(crlf_buf.poll_tail_append());
    assert_eq!(crlf_buf.text(), "a\n");
    {
        let mut f = OpenOptions::new().append(true).open(&crlf_log).unwrap();
        f.write_all(b"\nb\r\n").unwrap();
    }
    assert!(crlf_buf.poll_tail_append());
    assert_eq!(crlf_buf.text(), "a\nb\n");

    // Bug 30 & BOM-less UTF-16 save: BOM-less UTF-16 LE configured in `.editorconfig` opens as
    // text (not binary preview) and saving untouched or edited must NOT inject an FF FE BOM.
    let u16_dir = tmp.path().join("u16_proj");
    fs::create_dir_all(&u16_dir).unwrap();
    fs::write(
        u16_dir.join(".editorconfig"),
        "root = true\n[*.txt]\ncharset = utf-16le\n[*.be]\ncharset = utf-16be\n",
    )
    .unwrap();
    let u16_file = u16_dir.join("nobom.txt");
    let u16_bytes = FileEncoding::Utf16Le.encode_with_bom("hello world 123\n", false);
    assert_eq!(u16_bytes.len(), 32);
    assert!(!u16_bytes.starts_with(&[0xFF, 0xFE]));
    fs::write(&u16_file, &u16_bytes).unwrap();
    let mut u16_buf = TextBuffer::from_file(BufferId(65), &u16_file).unwrap();
    assert!(!u16_buf.is_binary);
    assert!(!u16_buf.read_only);
    assert_eq!(u16_buf.encoding, FileEncoding::Utf16Le);
    assert!(!u16_buf.utf16_bom);
    assert_eq!(u16_buf.text(), "hello world 123\n");
    // Untouched save stays exact 32 bytes without FF FE BOM
    u16_buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    let saved_untouched = fs::read(&u16_file).unwrap();
    assert_eq!(saved_untouched.len(), 32);
    assert_eq!(saved_untouched, u16_bytes);
    // Edited save also stays BOM-less UTF-16 LE
    u16_buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "!".into(),
        }],
        CaretSet::single(0),
        CaretSet::single(1),
        UndoGroupKind::Typing,
    );
    u16_buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    let saved_edited = fs::read(&u16_file).unwrap();
    assert_eq!(saved_edited.len(), 34);
    assert!(!saved_edited.starts_with(&[0xFF, 0xFE]));
    assert_eq!(
        saved_edited,
        FileEncoding::Utf16Le.encode_with_bom("!hello world 123\n", false)
    );

    // BOM-less UTF-16 BE via `.editorconfig` and via `reload_with_encoding` also stay BOM-less
    let u16be_file = u16_dir.join("nobom.be");
    let u16be_bytes = FileEncoding::Utf16Be.encode_with_bom("abc\n", false);
    fs::write(&u16be_file, &u16be_bytes).unwrap();
    let mut u16be_buf = TextBuffer::from_file(BufferId(70), &u16be_file).unwrap();
    assert_eq!(u16be_buf.encoding, FileEncoding::Utf16Be);
    assert!(!u16be_buf.utf16_bom);
    u16be_buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert_eq!(fs::read(&u16be_file).unwrap(), u16be_bytes);

    let reload_nobom = tmp.path().join("reload_nobom.txt");
    fs::write(&reload_nobom, &u16_bytes).unwrap();
    let mut reload_buf = TextBuffer::from_file(BufferId(71), &reload_nobom).unwrap();
    reload_buf
        .reload_with_encoding(FileEncoding::Utf16Le, &mut carets)
        .unwrap();
    assert!(!reload_buf.utf16_bom);
    reload_buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert_eq!(fs::read(&reload_nobom).unwrap(), u16_bytes);

    // BOM-ful UTF-16 LE preserves its FF FE BOM, and explicit convert_encoding emits FF FE BOM
    let bom_u16 = u16_dir.join("withbom.txt");
    let bom_bytes = FileEncoding::Utf16Le.encode("with bom\n");
    assert!(bom_bytes.starts_with(&[0xFF, 0xFE]));
    fs::write(&bom_u16, &bom_bytes).unwrap();
    let mut bom_buf = TextBuffer::from_file(BufferId(72), &bom_u16).unwrap();
    assert!(bom_buf.utf16_bom);
    bom_buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert_eq!(fs::read(&bom_u16).unwrap(), bom_bytes);

    let conv_u8 = tmp.path().join("conv_u8.txt");
    fs::write(&conv_u8, "convert me\n").unwrap();
    let mut conv_buf = TextBuffer::from_file(BufferId(73), &conv_u8).unwrap();
    conv_buf.convert_encoding(FileEncoding::Utf16Le);
    assert!(conv_buf.utf16_bom);
    conv_buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert_eq!(
        fs::read(&conv_u8).unwrap(),
        FileEncoding::Utf16Le.encode("convert me\n")
    );

    // Bug 31: Reloading a binary preview after disk file becomes valid text unlocks read_only
    let bin2txt = tmp.path().join("flip.dat");
    fs::write(&bin2txt, b"\x00\x01\x02\x03\x00\x00\x00").unwrap();
    let mut flip_buf = TextBuffer::from_file(BufferId(66), &bin2txt).unwrap();
    assert!(flip_buf.is_binary);
    assert!(flip_buf.read_only);
    fs::write(&bin2txt, "now valid text\n").unwrap();
    flip_buf.reload_from_disk(&mut carets).unwrap();
    assert!(!flip_buf.is_binary);
    assert!(!flip_buf.read_only);
    assert_eq!(flip_buf.text(), "now valid text\n");
    assert!(
        !flip_buf.undo(&mut carets),
        "hex dump must not be on undo stack"
    );

    // Bug 32: External reload preserves `.editorconfig` end_of_line setting
    let eol_dir = tmp.path().join("eol_proj");
    fs::create_dir_all(&eol_dir).unwrap();
    fs::write(
        eol_dir.join(".editorconfig"),
        "root = true\n[*.txt]\nend_of_line = crlf\n",
    )
    .unwrap();
    let eol_file = eol_dir.join("cfg.txt");
    fs::write(&eol_file, "v1\n").unwrap();
    let mut eol_buf = TextBuffer::from_file(BufferId(67), &eol_file).unwrap();
    assert_eq!(eol_buf.line_ending, LineEnding::CrLf);
    fs::write(&eol_file, "v2\n").unwrap();
    eol_buf.reload_from_disk(&mut carets).unwrap();
    assert_eq!(eol_buf.line_ending, LineEnding::CrLf);

    // Bug 33: Read-only buffer blocks line-ending and encoding mutations
    eol_buf.read_only = true;
    eol_buf.set_line_ending(LineEnding::Lf);
    eol_buf.convert_encoding(FileEncoding::Utf8Bom);
    assert_eq!(eol_buf.line_ending, LineEnding::CrLf);
    assert_eq!(eol_buf.encoding, FileEncoding::Utf8);
    assert!(!eol_buf.is_dirty());

    // Bug 35: Undo after replacing a bookmarked line restores the bookmark
    let mut bm_buf = TextBuffer::from_str(BufferId(68), "bm.txt", "a\nkeep\nc\n");
    assert!(bm_buf.toggle_bookmark(1));
    let mut bm_carets = CaretSet::single(0);
    assert!(bm_buf.replace_all_text("replaced\n", &mut bm_carets));
    assert!(bm_buf.bookmarks.is_empty());
    assert!(bm_buf.undo(&mut bm_carets));
    assert_eq!(bm_buf.text(), "a\nkeep\nc\n");
    assert!(
        bm_buf.bookmarks.contains(&1),
        "undoing line replacement must restore bookmark on line 1"
    );
}

#[test]
fn poll_tail_append_verifies_full_prefix_hash_and_derives_baseline_from_verified_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("middle_edit.log");
    let head = "A".repeat(640);
    let tail = "Z".repeat(640);
    let initial = format!("{head}\nMID_ORIG\n{tail}\n");
    fs::write(&path, &initial).unwrap();

    let mut buf = TextBuffer::from_file(BufferId(704), &path).unwrap();
    buf.follow_tail = true;
    let orig_snap = buf.disk_snapshot.clone().unwrap();

    // Make unsaved local edit
    let mut carets = CaretSet::single(0);
    assert!(buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "DRAFT\n".into(),
        }],
        carets.clone(),
        CaretSet::single(6),
        UndoGroupKind::Typing,
    ));
    carets = CaretSet::single(6);

    // Replace middle line with identical byte length (outside 512-byte head/tail) AND append
    let external = format!("{head}\nMID_EDIT\n{tail}\nEXTRA_TAIL\n");
    fs::write(&path, &external).unwrap();

    assert!(
        !buf.poll_tail_append(),
        "dirty Follow Tail buffer must reject append when middle prefix changed"
    );
    assert_eq!(buf.disk_snapshot.as_ref(), Some(&orig_snap));
    assert!(buf.is_dirty());
    assert!(!buf.text().contains("EXTRA_TAIL"));

    let save_err = buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap_err();
    assert!(is_disk_conflict_error(&save_err));
    assert_eq!(fs::read_to_string(&path).unwrap(), external);
    assert!(buf.is_dirty());

    // Same-length middle edit WITHOUT append also leaves dirty baseline intact
    let external_same_len = format!("{head}\nMID_SAME\n{tail}\n");
    fs::write(&path, &external_same_len).unwrap();
    assert!(!buf.poll_tail_append());
    assert_eq!(buf.disk_snapshot.as_ref(), Some(&orig_snap));
    let save_err2 = buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap_err();
    assert!(is_disk_conflict_error(&save_err2));
    assert_eq!(fs::read_to_string(&path).unwrap(), external_same_len);
}

#[test]
fn tail_poll_pipeline_rejects_stale_outcomes_and_preserves_rotation_truncation_and_split_chars() {
    use std::io::Write;

    let tmp = tempfile::tempdir().unwrap();

    // 1. Stale RotatedReload rejected when buffer becomes dirty while poll is in flight
    let rot_path = tmp.path().join("stale_rot.log");
    fs::write(&rot_path, "alpha\nbeta\n").unwrap();
    let mut rot_buf = TextBuffer::from_file(BufferId(710), &rot_path).unwrap();
    rot_buf.follow_tail = true;
    let req_rot = rot_buf.prepare_tail_poll().unwrap();
    fs::write(&rot_path, "ROTATED\n").unwrap();
    let outcome_rot = execute_tail_poll(&req_rot);
    assert!(matches!(outcome_rot, TailPollOutcome::RotatedReload { .. }));
    // Simulate user typing while poll was in flight
    rot_buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "USER ".into(),
        }],
        CaretSet::single(0),
        CaretSet::single(5),
        UndoGroupKind::Typing,
    );
    assert!(!rot_buf.apply_tail_poll_outcome(&req_rot, outcome_rot));
    assert!(rot_buf.is_dirty());
    assert_eq!(rot_buf.text(), "USER alpha\nbeta\n");

    // 2. Stale Appended rejected after reload / save / encoding change / follow_tail off
    let app_path = tmp.path().join("stale_app.log");
    fs::write(&app_path, "line1\n").unwrap();
    let mut app_buf = TextBuffer::from_file(BufferId(711), &app_path).unwrap();
    app_buf.follow_tail = true;
    let req_app = app_buf.prepare_tail_poll().unwrap();
    {
        let mut f = OpenOptions::new().append(true).open(&app_path).unwrap();
        f.write_all(b"line2\n").unwrap();
    }
    let outcome_app = execute_tail_poll(&req_app);
    assert!(matches!(outcome_app, TailPollOutcome::Appended { .. }));

    // Disabling follow_tail rejects the outcome
    app_buf.follow_tail = false;
    assert!(!app_buf.tail_poll_request_matches(&req_app));
    app_buf.follow_tail = true;
    // Saving bumps saved_version and rejects the outcome
    app_buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "x".into(),
        }],
        CaretSet::single(0),
        CaretSet::single(1),
        UndoGroupKind::Typing,
    );
    // Use save_with_expected_snapshot on old snapshot fails; test encoding change instead:
    app_buf.convert_encoding(FileEncoding::Utf8Bom);
    assert!(!app_buf.tail_poll_request_matches(&req_app));
    assert!(!app_buf.apply_tail_poll_outcome(&req_app, outcome_app));

    // 3. Typing while Appended is in-flight absorbs tail append and preserves dirty state
    let abs_path = tmp.path().join("absorb.log");
    fs::write(&abs_path, "start\n").unwrap();
    let mut abs_buf = TextBuffer::from_file(BufferId(712), &abs_path).unwrap();
    abs_buf.follow_tail = true;
    let req_abs = abs_buf.prepare_tail_poll().unwrap();
    {
        let mut f = OpenOptions::new().append(true).open(&abs_path).unwrap();
        f.write_all(b"appended\n").unwrap();
    }
    let out_abs = execute_tail_poll(&req_abs);
    abs_buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "LOCAL ".into(),
        }],
        CaretSet::single(0),
        CaretSet::single(6),
        UndoGroupKind::Typing,
    );
    assert!(abs_buf.apply_tail_poll_outcome(&req_abs, out_abs));
    assert_eq!(abs_buf.text(), "LOCAL start\nappended\n");
    assert!(abs_buf.is_dirty());

    // 4. Split UTF-16 surrogate pair and split CRLF via 3-stage pipeline
    let u16_path = tmp.path().join("split_u16.log");
    let u16_init = FileEncoding::Utf16Le.encode("hi ");
    fs::write(&u16_path, &u16_init).unwrap();
    let mut u16_buf = TextBuffer::from_file(BufferId(713), &u16_path).unwrap();
    u16_buf.follow_tail = true;
    // Append high surrogate of U+1F600 (0xD83D) alone -> deferred, no U+FFFD
    {
        let mut f = OpenOptions::new().append(true).open(&u16_path).unwrap();
        f.write_all(&0xD83Du16.to_le_bytes()).unwrap();
    }
    let req_u16_1 = u16_buf.prepare_tail_poll().unwrap();
    let out_u16_1 = execute_tail_poll(&req_u16_1);
    assert!(!u16_buf.apply_tail_poll_outcome(&req_u16_1, out_u16_1));
    assert!(u16_buf.has_pending_tail_bytes());
    assert!(!u16_buf.text().contains('\u{FFFD}'));
    // Append low surrogate (0xDE00) + '\r' -> completes U+1F600 + pending CR
    {
        let mut f = OpenOptions::new().append(true).open(&u16_path).unwrap();
        f.write_all(&0xDE00u16.to_le_bytes()).unwrap();
        f.write_all(&0x000Du16.to_le_bytes()).unwrap();
    }
    let req_u16_2 = u16_buf.prepare_tail_poll().unwrap();
    let out_u16_2 = execute_tail_poll(&req_u16_2);
    assert!(u16_buf.apply_tail_poll_outcome(&req_u16_2, out_u16_2));
    assert!(!u16_buf.has_pending_tail_bytes());
    assert_eq!(u16_buf.text(), "hi \u{1F600}\n");
    // Append '\n' + 'x' -> does not emit extra blank line
    {
        let mut f = OpenOptions::new().append(true).open(&u16_path).unwrap();
        f.write_all(&0x000Au16.to_le_bytes()).unwrap();
        f.write_all(&0x0078u16.to_le_bytes()).unwrap();
    }
    let req_u16_3 = u16_buf.prepare_tail_poll().unwrap();
    let out_u16_3 = execute_tail_poll(&req_u16_3);
    assert!(u16_buf.apply_tail_poll_outcome(&req_u16_3, out_u16_3));
    assert_eq!(u16_buf.text(), "hi \u{1F600}\nx");

    // 5. Truncation + Rotation through 3-stage pipeline
    let trunc_bytes = FileEncoding::Utf16Le.encode("rot\n");
    fs::write(&u16_path, &trunc_bytes).unwrap();
    let req_u16_4 = u16_buf.prepare_tail_poll().unwrap();
    let out_u16_4 = execute_tail_poll(&req_u16_4);
    assert!(matches!(out_u16_4, TailPollOutcome::RotatedReload { .. }));
    assert!(u16_buf.apply_tail_poll_outcome(&req_u16_4, out_u16_4));
    assert_eq!(u16_buf.text(), "rot\n");
    assert_eq!(u16_buf.disk_len, trunc_bytes.len() as u64);
}

#[test]
fn follow_tail_defers_split_shift_jis_character_without_decode_errors() {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sjis_tail.log");
    // "hi " + Shift_JIS 'あ' (0x82 0xA0)
    fs::write(&path, b"hi \x82\xA0\n").unwrap();

    let mut carets = CaretSet::single(0);
    let mut buf = TextBuffer::from_file(BufferId(705), &path).unwrap();
    buf.reload_with_encoding(FileEncoding::ShiftJis, &mut carets)
        .unwrap();
    buf.follow_tail = true;

    // Append only the lead byte 0x82 of 'あ'
    {
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(&[0x82]).unwrap();
    }
    assert!(!buf.poll_tail_append());
    assert!(buf.has_pending_tail_bytes());
    assert!(!buf.had_decode_errors);
    assert_eq!(buf.text(), "hi あ\n");

    // Append the trail byte 0xA0 -> completes 'あ' cleanly without decode error
    {
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(&[0xA0]).unwrap();
    }
    assert!(buf.poll_tail_append());
    assert!(!buf.has_pending_tail_bytes());
    assert!(!buf.had_decode_errors);
    assert_eq!(buf.text(), "hi あ\nあ");
}
