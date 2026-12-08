use super::super::*;
use crate::caret::Caret;
use std::sync::atomic::Ordering;

#[test]
fn save_breaks_undo_coalesce_and_respects_editorconfig_and_save_as_rollback() {
    let tmp = tempfile::tempdir().unwrap();
    let nested = tmp.path().join("sub").join("deep").join("file.rs");
    fs::write(
        tmp.path().join(".editorconfig"),
        "root = true\n[*.rs]\nindent_style = tab\nend_of_line = lf\ncharset = utf-8-bom\ntrim_trailing_whitespace = true\ninsert_final_newline = true\n",
    )
    .unwrap();

    // Untitled save fails with InvalidInput
    let mut untitled = TextBuffer::from_str(BufferId(1), "Untitled", "abc   ");
    let mut carets = CaretSet::single(3);
    assert_eq!(
        untitled
            .save(TrimWhitespaceMode::None, false, &mut carets)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(
        untitled.reload_from_disk(&mut carets).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(
        untitled
            .reload_with_encoding(FileEncoding::Utf8, &mut carets)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );

    // save_as creates nested parent directories and writes file
    untitled
        .save_as(nested.clone(), TrimWhitespaceMode::All, true, &mut carets)
        .unwrap();
    assert_eq!(untitled.title, "file.rs");
    assert_eq!(untitled.path.as_deref(), Some(nested.as_path()));
    assert!(!untitled.is_dirty());

    // Reload via from_file picks up .editorconfig settings
    let mut loaded = TextBuffer::from_file(BufferId(2), &nested).unwrap();
    assert!(loaded.editorconfig_active);
    assert_eq!(loaded.indent_style, IndentStyle::Tabs(4));
    assert_eq!(loaded.line_ending, LineEnding::Lf);
    assert_eq!(loaded.encoding, FileEncoding::Utf8Bom);

    // Regression test: rapid typing before and after save must NOT coalesce across save!
    let mut c = CaretSet::single(3);
    loaded.apply_transaction(
        vec![TextEdit {
            start: 3,
            removed: String::new(),
            inserted: "X".to_string(),
        }],
        c.clone(),
        CaretSet::single(4),
        UndoGroupKind::Typing,
    );
    c = CaretSet::single(4);
    loaded
        .save(TrimWhitespaceMode::None, false, &mut c)
        .unwrap();
    assert!(!loaded.is_dirty());
    // EditorConfig trim_trailing_whitespace = true and insert_final_newline = true applied
    let saved_bytes = fs::read(&nested).unwrap();
    assert!(saved_bytes.starts_with(&[0xEF, 0xBB, 0xBF]));

    // Immediately type "Y" within 400ms
    loaded.apply_transaction(
        vec![TextEdit {
            start: 4,
            removed: String::new(),
            inserted: "Y".to_string(),
        }],
        c.clone(),
        CaretSet::single(5),
        UndoGroupKind::Typing,
    );
    c = CaretSet::single(5);
    assert!(loaded.is_dirty());
    // Undo once must return cleanly to the saved version!
    assert!(loaded.undo(&mut c));
    assert!(!loaded.is_dirty());
    assert_eq!(loaded.text(), "abcX\n");

    // EditorConfig trim_trailing_whitespace = false overrides caller TrimWhitespaceMode::All
    let mut keep_ws = TextBuffer::from_file(BufferId(3), &nested).unwrap();
    if let Some(ref mut ec) = keep_ws.editorconfig_props {
        ec.trim_trailing_whitespace = Some(false);
        ec.insert_final_newline = Some(false);
    }
    let mut kc = CaretSet::single(0);
    keep_ws.replace_all_text("keep   ", &mut kc);
    keep_ws
        .save(TrimWhitespaceMode::All, true, &mut kc)
        .unwrap();
    assert_eq!(keep_ws.text(), "keep   ");

    // save_as failure (target path is an existing directory) rolls back path, title, and read_only
    let dir_target = tmp.path().join("existing_dir");
    fs::create_dir_all(&dir_target).unwrap();
    loaded.read_only = true;
    let orig_path = loaded.path.clone();
    let orig_title = loaded.title.clone();
    assert!(loaded
        .save_as(dir_target, TrimWhitespaceMode::None, false, &mut c)
        .is_err());
    assert_eq!(loaded.path, orig_path);
    assert_eq!(loaded.title, orig_title);
    assert!(loaded.read_only);
}

#[test]
fn reload_from_disk_and_reload_with_encoding_work_for_writable_and_readonly() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("doc.txt");
    // Write Windows-1252 "café" (0xE9)
    fs::write(&path, b"caf\xE9\r\n").unwrap();

    let mut buf = TextBuffer::from_file(BufferId(1), &path).unwrap();
    assert_eq!(buf.encoding, FileEncoding::Windows1252);
    assert_eq!(buf.text(), "café\n");

    // Reload with ISO-8859-1 on writable buffer
    let mut carets = CaretSet::single(4);
    buf.reload_with_encoding(FileEncoding::Iso8859_1, &mut carets)
        .unwrap();
    assert_eq!(buf.encoding, FileEncoding::Iso8859_1);
    assert!(!buf.is_dirty());

    // Regression: read-only buffer MUST still reload updated disk content!
    buf.read_only = true;
    fs::write(&path, FileEncoding::Utf16Be.encode("updated\n")).unwrap();
    buf.reload_from_disk(&mut carets).unwrap();
    assert_eq!(buf.encoding, FileEncoding::Utf16Be);
    assert_eq!(buf.text(), "updated\n");
    assert!(!buf.is_dirty());

    // Read-only reload_with_encoding also updates rope & clamps carets
    fs::write(&path, b"hi").unwrap();
    carets = CaretSet::single(50);
    buf.reload_with_encoding(FileEncoding::Utf8, &mut carets)
        .unwrap();
    assert_eq!(buf.text(), "hi");
    assert_eq!(carets.primary().head, 2);
    assert!(!buf.is_dirty());
}

const REL_ATOMIC_CHILD_ENV: &str = "TEXTCRAG_TEST_BUFFER_REL_ATOMIC_CHILD";

#[test]
fn atomic_write_relative_filename_child() {
    if std::env::var_os(REL_ATOMIC_CHILD_ENV).is_none() {
        return;
    }
    let rel = Path::new("relative_only.txt");
    atomic_write_file(rel, b"relative payload").unwrap();
    assert_eq!(fs::read(rel).unwrap(), b"relative payload");
}

#[test]
fn load_file_into_rope_empty_hint_and_atomic_write_edge_cases() {
    let tmp = tempfile::tempdir().unwrap();

    // Calling load_file_into_rope with a large file_len hint on an empty 0-byte file
    // completes cleanly via buffered streaming.
    let empty_path = tmp.path().join("empty.log");
    fs::write(&empty_path, b"").unwrap();
    let loaded = load_file_into_rope(&empty_path, LARGE_FILE_THRESHOLD_BYTES, None).unwrap();
    assert!(!loaded.is_binary);
    assert_eq!(loaded.rope.len_chars(), 0);

    // Exhausting all 32 candidate temp names triggers AlreadyExists retry + allocation error
    let collide_target = tmp.path().join("collide_all.txt");
    let pid = std::process::id();
    let base_seq = ATOMIC_TMP_SEQ.load(Ordering::Relaxed);
    for offset in 0..100 {
        let seq = base_seq.wrapping_add(offset);
        let blocker = tmp
            .path()
            .join(format!(".collide_all.txt.textcrag-tmp-{pid}-{seq}"));
        fs::write(&blocker, b"").unwrap();
    }
    let alloc_err = atomic_write_file(&collide_target, b"blocked").unwrap_err();
    assert_eq!(alloc_err.kind(), io::ErrorKind::AlreadyExists);
    assert!(alloc_err
        .to_string()
        .contains("Failed to allocate unique temporary file"));

    // Non-AlreadyExists open error (overly long filename) returns Err immediately
    let too_long = tmp.path().join("a".repeat(300));
    let open_err = atomic_write_file(&too_long, b"nope").unwrap_err();
    assert_ne!(open_err.kind(), io::ErrorKind::AlreadyExists);

    // Overwriting an existing writable file preserves content atomically
    let rw_path = tmp.path().join("rw.txt");
    fs::write(&rw_path, b"v1").unwrap();
    atomic_write_file(&rw_path, b"v2").unwrap();
    assert_eq!(fs::read(&rw_path).unwrap(), b"v2");

    // Existing read-only target is rejected consistently across platforms (including Unix rename)
    let ro_path = tmp.path().join("readonly_target.txt");
    fs::write(&ro_path, b"orig").unwrap();
    let orig_perms = fs::metadata(&ro_path).unwrap().permissions();
    let mut ro_perms = orig_perms.clone();
    ro_perms.set_readonly(true);
    fs::set_permissions(&ro_path, ro_perms).unwrap();
    let ro_err = atomic_write_file(&ro_path, b"updated").unwrap_err();
    assert_eq!(ro_err.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(fs::read(&ro_path).unwrap(), b"orig");
    // Restore original writable permissions before TempDir cleanup (required on Windows)
    fs::set_permissions(&ro_path, orig_perms).unwrap();

    // Relative path with empty parent exercises fallback to "." inside an isolated child CWD
    let rel_dir = tempfile::tempdir().unwrap();
    let exe = std::env::current_exe().unwrap();
    let mut cmd = std::process::Command::new(&exe);
    crate::apply_no_window(&mut cmd);
    let output = cmd
        .current_dir(rel_dir.path())
        .env(REL_ATOMIC_CHILD_ENV, "1")
        .arg("--exact")
        .arg("buffer::tests::save_and_reload::atomic_write_relative_filename_child")
        .arg("--nocapture")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "relative atomic_write child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read(rel_dir.path().join("relative_only.txt")).unwrap(),
        b"relative payload"
    );
}

#[test]
fn editorconfig_partial_props_multichunk_no_nl_and_non_ascii_trim() {
    let tmp = tempfile::tempdir().unwrap();
    // .editorconfig with ONLY trim_trailing_whitespace (no indent_style, end_of_line, or charset)
    fs::write(
        tmp.path().join(".editorconfig"),
        "root = true\n[*.txt]\ntrim_trailing_whitespace = true\n",
    )
    .unwrap();
    let doc_path = tmp.path().join("partial.txt");
    fs::write(&doc_path, "  first\n  second\n").unwrap();

    let buf = TextBuffer::from_file(BufferId(20), &doc_path).unwrap();
    assert!(buf.editorconfig_active);
    assert_eq!(buf.indent_style, IndentStyle::Spaces(2));
    assert_eq!(buf.line_ending, LineEnding::Lf);
    assert_eq!(buf.encoding, FileEncoding::Utf8);

    // Multi-chunk line WITHOUT trailing '\n' returns Cow::Owned intact
    let long_no_nl = "y".repeat(4096);
    let long_buf = TextBuffer::from_str(BufferId(21), "long.txt", &long_no_nl);
    assert!(matches!(
        long_buf.line_cow_no_nl(0),
        Cow::Owned(ref s) if s == &long_no_nl
    ));

    // Non-ASCII lines trim trailing whitespace using char counts (not byte offsets)
    let mut mb = TextBuffer::from_str(BufferId(22), "uni.txt", "café🦀   \n日本語\t \n");
    let mut carets = CaretSet::from_carets(
        vec![
            Caret::point(8),  // end of "café🦀   "
            Caret::point(14), // end of "日本語\t "
        ],
        0,
        false,
    );
    assert!(mb.trim_trailing_whitespace(TrimWhitespaceMode::All, &mut carets));
    assert_eq!(mb.text(), "café🦀\n日本語\n");
    assert_eq!(carets.as_slice()[0].range(), (5, 5));
    assert_eq!(carets.as_slice()[1].range(), (9, 9));
}

#[test]
fn binary_save_as_dotdot_rollback_reload_binary_and_readonly_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let bin_path = tmp.path().join("blob.bin");
    fs::write(&bin_path, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();

    let mut bin_buf = TextBuffer::from_file(BufferId(40), &bin_path).unwrap();
    let mut carets = CaretSet::single(0);
    let err = bin_buf
        .save_as(
            tmp.path().join("copy.bin"),
            TrimWhitespaceMode::None,
            false,
            &mut carets,
        )
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);

    // save_as to a path ending in `..` (file_name() == None) fails cleanly and rolls back metadata
    let doc_path = tmp.path().join("doc.txt");
    fs::write(&doc_path, "line0\nline1\nline2\nline3\n").unwrap();
    let mut doc = TextBuffer::from_file(BufferId(41), &doc_path).unwrap();
    let sub_dir = tmp.path().join("sub");
    fs::create_dir_all(&sub_dir).unwrap();
    doc.read_only = true;
    let orig_title = doc.title.clone();
    let orig_path = doc.path.clone();
    assert!(doc
        .save_as(
            sub_dir.join(".."),
            TrimWhitespaceMode::None,
            false,
            &mut carets,
        )
        .is_err());
    assert_eq!(doc.title, orig_title);
    assert_eq!(doc.path, orig_path);
    assert!(doc.read_only);

    // Read-only reload_with_encoding when decoded text is identical does not bump version
    let ver_before = doc.version;
    doc.reload_with_encoding(FileEncoding::Utf8, &mut carets)
        .unwrap();
    assert_eq!(doc.version, ver_before);

    // Overwriting a text file on disk with binary content transitions reload_from_disk to binary preview
    doc.read_only = false;
    assert!(doc.toggle_bookmark(0));
    assert!(doc.toggle_bookmark(3));
    doc.modified_lines.insert(1);
    let mut far_carets = CaretSet::single(20);
    fs::write(&doc_path, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
    doc.reload_from_disk(&mut far_carets).unwrap();
    assert!(doc.is_binary);
    assert!(doc.read_only);
    assert_eq!(doc.encoding, FileEncoding::Utf8);
    assert_eq!(doc.line_ending, LineEnding::Lf);
    assert!(!doc.is_large_file);
    assert!(!doc.is_dirty());
    assert!(doc.modified_lines.is_empty());
    assert!(doc.text().contains("00000000: 89 50 4E 47"));
    assert!(doc.bookmarks.iter().all(|&l| l < doc.len_lines()));
}

#[test]
fn save_as_applies_destination_editorconfig_on_first_write() {
    let tmp = tempfile::tempdir().unwrap();
    let dest_dir = tmp.path().join("destination");
    fs::create_dir_all(&dest_dir).unwrap();
    fs::write(
        dest_dir.join(".editorconfig"),
        "root = true\n[*.txt]\ncharset = utf-8-bom\nend_of_line = crlf\ninsert_final_newline = true\n",
    )
    .unwrap();

    let mut buf = TextBuffer::from_str(BufferId(46), "Untitled", "x");
    buf.line_ending = LineEnding::Lf;
    buf.encoding = FileEncoding::Utf8;
    let mut carets = CaretSet::single(1);
    let dest = dest_dir.join("out.txt");

    // First write must already apply destination .editorconfig (UTF-8 BOM + CRLF + final newline)
    buf.save_as(dest.clone(), TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert_eq!(buf.encoding, FileEncoding::Utf8Bom);
    assert_eq!(buf.line_ending, LineEnding::CrLf);
    assert!(buf.editorconfig_active);
    assert!(!buf.is_dirty());
    assert_eq!(fs::read(&dest).unwrap(), b"\xEF\xBB\xBFx\r\n");

    // Second save produces identical bytes
    buf.save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"\xEF\xBB\xBFx\r\n");
}

#[test]
fn checked_write_revalidates_after_temp_file_preparation() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("race.txt");
    fs::write(&path, "v0_initial\n").unwrap();

    let mut buf = TextBuffer::from_file(BufferId(703), &path).unwrap();
    let mut carets = CaretSet::single(0);
    assert!(buf.replace_all_text("local_draft\n", &mut carets));
    assert!(buf.is_dirty());

    let observed_tmp = std::sync::Arc::new(std::sync::Mutex::new(None::<PathBuf>));
    let observed_clone = std::sync::Arc::clone(&observed_tmp);
    set_before_checked_rename_hook(Some(Box::new(move |target_path, tmp_path| {
        assert!(
            tmp_path.exists(),
            "temp file must be prepared before rename"
        );
        assert!(fs::read(tmp_path).unwrap().starts_with(b"local_draft"));
        *observed_clone.lock().unwrap() = Some(tmp_path.to_path_buf());
        // Simulate external writer modifying target during temp-file preparation
        fs::write(target_path, b"external_during_prep\n").unwrap();
    })));

    let err = buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap_err();
    set_before_checked_rename_hook(None);

    assert!(is_disk_conflict_error(&err));
    let tmp_used = observed_tmp
        .lock()
        .unwrap()
        .clone()
        .expect("before-rename hook must have run");
    assert!(
        !tmp_used.exists(),
        "temporary file must be removed when revalidation fails"
    );
    assert_eq!(fs::read(&path).unwrap(), b"external_during_prep\n");
    assert!(buf.is_dirty());
    assert_eq!(buf.text(), "local_draft\n");
}

#[test]
fn checked_write_rejects_deleted_snapshot_and_capture_failed_baseline() {
    let tmp = tempfile::tempdir().unwrap();
    let existing = tmp.path().join("deleted_target.txt");
    fs::write(&existing, b"original\n").unwrap();

    let captured = DiskSnapshot::capture_expected_state_from_path(&existing);
    assert!(matches!(captured, ExpectedDiskState::Snapshot(_)));

    // External deletion while holding a Snapshot baseline must NOT silently recreate the file
    fs::remove_file(&existing).unwrap();
    let err_del =
        atomic_write_checked_state(&existing, Some(&captured), b"recreated?\n").unwrap_err();
    assert!(
        matches!(err_del, CheckedWriteError::ExternalChange { current: None }),
        "expected ExternalChange {{ current: None }} for deleted target, got: {err_del:?}"
    );
    assert!(
        !existing.exists(),
        "deleted target must not be silently recreated"
    );

    // CaptureFailed baseline must refuse before writing without touching disk
    let failed_target = tmp.path().join("failed_target.txt");
    fs::write(&failed_target, b"preserve_me\n").unwrap();
    let failed_state = ExpectedDiskState::CaptureFailed("permission denied".into());
    let err_cap = atomic_write_checked_state(&failed_target, Some(&failed_state), b"overwrite?\n")
        .unwrap_err();
    assert!(
        matches!(err_cap, CheckedWriteError::BaselineUnavailable { .. }),
        "expected BaselineUnavailable, got: {err_cap:?}"
    );
    assert_eq!(fs::read(&failed_target).unwrap(), b"preserve_me\n");
}

#[test]
fn large_file_external_reload_clears_undo_stack_and_preserves_replacement() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("big.log");
    let size = (LARGE_FILE_THRESHOLD_BYTES as usize) + 2048;
    let initial = "A".repeat(size);
    fs::write(&path, &initial).unwrap();

    let mut buf = TextBuffer::from_file(BufferId(70), &path).unwrap();
    assert!(buf.is_large_file);
    let mut carets = CaretSet::single(0);
    assert!(buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "Z".into(),
        }],
        carets.clone(),
        CaretSet::single(1),
        UndoGroupKind::Typing,
    ));
    carets = CaretSet::single(1);
    buf.save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert!(!buf.is_dirty());
    assert!(buf.undo_stack.can_undo());

    // Replace externally with another >2 MiB file and reload from disk
    let replacement = "B".repeat(size);
    fs::write(&path, &replacement).unwrap();
    buf.reload_from_disk(&mut carets).unwrap();
    assert!(buf.is_large_file);
    assert!(!buf.is_dirty());
    assert!(
        !buf.undo_stack.can_undo(),
        "direct rope replacement on large-file reload must clear stale undo history"
    );
    assert!(!buf.undo(&mut carets));
    assert!(buf.text().starts_with("BBBB"));
    assert_eq!(buf.len_chars(), size);

    // Edit and save again, then reload_with_encoding on large file must also clear undo
    assert!(buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "Q".into(),
        }],
        carets.clone(),
        CaretSet::single(1),
        UndoGroupKind::Typing,
    ));
    buf.save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert!(buf.undo_stack.can_undo());
    let replacement2 = "C".repeat(size);
    fs::write(&path, &replacement2).unwrap();
    buf.reload_with_encoding(FileEncoding::Utf8, &mut carets)
        .unwrap();
    assert!(!buf.undo_stack.can_undo());
    assert!(!buf.undo(&mut carets));
    assert!(buf.text().starts_with("CCCC"));
    assert_eq!(fs::read_to_string(&path).unwrap(), replacement2);
}

#[test]
fn lossy_decode_under_editorconfig_utf8_refuses_in_place_save_until_lossless_reload() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join(".editorconfig"),
        "root = true\n[*]\ncharset = utf-8\n",
    )
    .unwrap();
    let path = tmp.path().join("latin.txt");
    let raw_bytes = b"price \x80 10\n";
    fs::write(&path, raw_bytes).unwrap();

    let mut buf = TextBuffer::from_file(BufferId(71), &path).unwrap();
    assert_eq!(buf.encoding, FileEncoding::Utf8);
    assert!(buf.had_decode_errors);
    assert!(!buf.is_dirty());
    assert!(buf.text().contains('\u{FFFD}'));

    // Untouched in-place save must refuse and preserve raw bytes on disk
    let mut carets = CaretSet::single(0);
    let err = buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    assert_eq!(fs::read(&path).unwrap(), raw_bytes);

    // Even after a local edit, in-place save must still refuse while decoded lossily
    assert!(buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "!".into(),
        }],
        carets.clone(),
        CaretSet::single(1),
        UndoGroupKind::Typing,
    ));
    let err2 = buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap_err();
    assert_eq!(err2.kind(), io::ErrorKind::InvalidData);
    assert_eq!(fs::read(&path).unwrap(), raw_bytes);

    // Reloading with the lossless Windows-1252 encoding clears had_decode_errors and allows save
    buf.reload_with_encoding(FileEncoding::Windows1252, &mut carets)
        .unwrap();
    assert!(!buf.had_decode_errors);
    assert_eq!(buf.text(), "price € 10\n");
    assert!(buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "*".into(),
        }],
        carets.clone(),
        CaretSet::single(1),
        UndoGroupKind::Typing,
    ));
    buf.save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"*price \x80 10\n");

    // UTF-8 BOM file containing invalid UTF-8 byte also tracks had_decode_errors and allows Save As
    let bom_path = tmp.path().join("bom_bad.bin.txt");
    let raw_bom = b"\xEF\xBB\xBFhello \xFF\n";
    fs::write(&bom_path, raw_bom).unwrap();
    let mut bom_buf = TextBuffer::from_file(BufferId(72), &bom_path).unwrap();
    assert!(bom_buf.had_decode_errors);
    assert_eq!(
        bom_buf
            .save(TrimWhitespaceMode::None, false, &mut carets)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read(&bom_path).unwrap(), raw_bom);

    let copy_path = tmp.path().join("copy_utf8.txt");
    bom_buf
        .save_as(
            copy_path.clone(),
            TrimWhitespaceMode::None,
            false,
            &mut carets,
        )
        .unwrap();
    assert!(!bom_buf.had_decode_errors);
    assert_eq!(fs::read(&bom_path).unwrap(), raw_bom);
    assert!(copy_path.is_file());
}

#[test]
fn save_as_to_original_file_preserves_lossy_bytes_and_allows_distinct_copy() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join(".editorconfig"),
        "root = true\n[*]\ncharset = utf-8\n",
    )
    .unwrap();
    let sub = tmp.path().join("sub");
    fs::create_dir_all(&sub).unwrap();

    let orig_path = tmp.path().join("lossy.txt");
    let raw_bytes = b"price \x80 10\n";
    fs::write(&orig_path, raw_bytes).unwrap();

    let mut buf = TextBuffer::from_file(BufferId(73), &orig_path).unwrap();
    assert!(buf.had_decode_errors);
    let mut carets = CaretSet::single(0);

    let base_paths = [
        orig_path.clone(),
        tmp.path().join(".").join("lossy.txt"),
        sub.join("..").join("lossy.txt"),
        tmp.path()
            .join("nonexistent_dir")
            .join("..")
            .join("lossy.txt"),
        PathBuf::from(orig_path.to_string_lossy().replace('\\', "/")),
    ];
    #[cfg(windows)]
    let equivalent_paths: Vec<PathBuf> = base_paths
        .into_iter()
        .chain([
            PathBuf::from(orig_path.to_string_lossy().to_uppercase()),
            PathBuf::from(format!(r"\\?\{orig_path}", orig_path = orig_path.display())),
        ])
        .collect();
    #[cfg(not(windows))]
    let equivalent_paths = base_paths;

    for same_dest in equivalent_paths {
        let err = buf
            .save_as(
                same_dest.clone(),
                TrimWhitespaceMode::None,
                false,
                &mut carets,
            )
            .unwrap_err();
        assert_eq!(
            err.kind(),
            io::ErrorKind::InvalidData,
            "save_as to equivalent original path {} must reject lossy overwrite",
            same_dest.display()
        );
        let keep_err = buf
            .save_as_keep_encoding(
                same_dest.clone(),
                TrimWhitespaceMode::None,
                false,
                &mut carets,
            )
            .unwrap_err();
        assert_eq!(
            keep_err.kind(),
            io::ErrorKind::InvalidData,
            "save_as_keep_encoding to equivalent original path {} must reject lossy overwrite",
            same_dest.display()
        );
        assert!(buf.had_decode_errors);
        assert_eq!(buf.path.as_deref(), Some(orig_path.as_path()));
        assert_eq!(fs::read(&orig_path).unwrap(), raw_bytes);
    }

    // Saving a copy to a distinct destination remains available and keeps original bytes intact
    let copy_path = tmp.path().join("lossy_copy.txt");
    buf.save_as(
        copy_path.clone(),
        TrimWhitespaceMode::None,
        false,
        &mut carets,
    )
    .unwrap();
    assert!(!buf.had_decode_errors);
    assert_eq!(fs::read(&orig_path).unwrap(), raw_bytes);
    assert_eq!(
        fs::read(&copy_path).unwrap(),
        "price \u{FFFD} 10\n".as_bytes()
    );
}

#[test]
fn editorconfig_charset_does_not_overwrite_utf16_bom_on_load_reload_and_tail_rotation() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join(".editorconfig"),
        "root = true\n[*]\ncharset = utf-8\n",
    )
    .unwrap();

    let le_path = tmp.path().join("utf16le.txt");
    let le_bytes = FileEncoding::Utf16Le.encode_with_bom("hello\r\n", true);
    fs::write(&le_path, &le_bytes).unwrap();

    let mut buf = TextBuffer::from_file(BufferId(401), &le_path).unwrap();
    assert_eq!(buf.encoding, FileEncoding::Utf16Le);
    assert_eq!(buf.saved_encoding, FileEncoding::Utf16Le);
    assert!(buf.utf16_bom);
    assert!(!buf.is_dirty());
    assert_eq!(buf.text(), "hello\n");
    assert_eq!(buf.serialize_bytes(), le_bytes);

    let be_path = tmp.path().join("utf16be.txt");
    let be_bytes = FileEncoding::Utf16Be.encode_with_bom("world\r\n", true);
    fs::write(&be_path, &be_bytes).unwrap();
    let be_buf = TextBuffer::from_file(BufferId(402), &be_path).unwrap();
    assert_eq!(be_buf.encoding, FileEncoding::Utf16Be);
    assert_eq!(be_buf.saved_encoding, FileEncoding::Utf16Be);
    assert!(be_buf.utf16_bom);
    assert!(!be_buf.is_dirty());

    // Reload from disk preserves UTF-16 LE BOM despite `.editorconfig` `charset = utf-8`
    let le_v2 = FileEncoding::Utf16Le.encode_with_bom("updated line\r\n", true);
    fs::write(&le_path, &le_v2).unwrap();
    let mut carets = CaretSet::single(0);
    buf.reload_from_disk(&mut carets).unwrap();
    assert_eq!(buf.encoding, FileEncoding::Utf16Le);
    assert!(buf.utf16_bom);
    assert!(!buf.is_dirty());
    assert_eq!(buf.text(), "updated line\n");

    // Rotated tail file (shorter) preserves UTF-16 LE BOM too
    buf.follow_tail = true;
    let le_v3 = FileEncoding::Utf16Le.encode_with_bom("hi\r\n", true);
    fs::write(&le_path, &le_v3).unwrap();
    assert!(buf.poll_tail_append());
    assert_eq!(buf.encoding, FileEncoding::Utf16Le);
    assert!(buf.utf16_bom);
    assert!(!buf.is_dirty());
    assert_eq!(buf.text(), "hi\n");
}

#[test]
fn save_as_same_path_rejects_readonly_and_failed_save_does_not_mutate_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("guarded.txt");
    fs::write(&file, "original").unwrap();

    // (a) save_as targeting the same path on a read_only buffer must be rejected
    let mut ro_buf = TextBuffer::from_file(BufferId(403), &file).unwrap();
    ro_buf.read_only = true;
    let mut carets = CaretSet::single(0);
    let same_via_dot = tmp.path().join(".").join("guarded.txt");
    let err = ro_buf
        .save_as(same_via_dot, TrimWhitespaceMode::None, false, &mut carets)
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    assert!(ro_buf.read_only);
    assert_eq!(fs::read_to_string(&file).unwrap(), "original");

    // (b) Failed checked write during save must not mutate rope, carets, or undo history
    let race_file = tmp.path().join("race.txt");
    fs::write(&race_file, "base").unwrap();
    let mut buf = TextBuffer::from_file(BufferId(404), &race_file).unwrap();
    assert!(buf.apply_transaction(
        vec![TextEdit {
            start: 4,
            removed: String::new(),
            inserted: "   ".to_string(),
        }],
        CaretSet::single(4),
        CaretSet::single(7),
        UndoGroupKind::Atomic,
    ));
    let mut c = CaretSet::single(7);
    let ver_before = buf.version;

    // Simulate an external change arriving between temp-file prep and rename
    set_before_checked_rename_hook(Some(Box::new(|target, _tmp| {
        fs::write(target, "external_race_content").unwrap();
    })));
    let save_err = buf.save(TrimWhitespaceMode::All, true, &mut c).unwrap_err();
    set_before_checked_rename_hook(None);

    assert!(is_disk_conflict_error(&save_err));
    assert_eq!(buf.text(), "base   ");
    assert_eq!(buf.version, ver_before);
    assert_eq!(c.primary().head, 7);
    // Undo reverts our single user edit directly (no spurious trim/newline undo entries)
    assert!(buf.undo(&mut c));
    assert_eq!(buf.text(), "base");
    assert!(!buf.undo(&mut c));
}

#[test]
fn atomic_save_preserves_symlinks_private_perms_and_decode_with_respects_requested_encoding() {
    // 1. FileEncoding::decode_with must NOT sniff UTF-16 BOM when legacy encoding is requested
    let win1252_with_ff_fe = [0xFF, 0xFE, b'o', b'k'];
    assert_eq!(
        FileEncoding::Windows1252.decode_with(&win1252_with_ff_fe),
        "ÿþok"
    );
    assert_eq!(
        FileEncoding::Utf8.decode_with(&[0xFF, 0xFE, b'a']),
        "\u{FFFD}\u{FFFD}a"
    );

    // 2. Unix symlink preservation & 0600 secret permissions on atomic save
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real_secret.env");
        let link = tmp.path().join("link.env");
        fs::write(&real, "SECRET=1\n").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let mut buf = TextBuffer::from_file(BufferId(405), &link).unwrap();
        let mut carets = CaretSet::single(buf.len_chars());
        crate::edit_ops::insert_text(&mut buf, &mut carets, "NEW=2\n", false);
        buf.save(TrimWhitespaceMode::None, false, &mut carets)
            .unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "atomic save must preserve symlink instead of replacing with regular file"
        );
        assert_eq!(fs::read_to_string(&real).unwrap(), "SECRET=1\nNEW=2\n");
        let mode = fs::metadata(&real).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}
