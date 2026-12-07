use super::super::*;
use crate::caret::Caret;

#[test]
fn buffer_coords_multibyte_and_empty_buffer_safety() {
    let empty = TextBuffer::from_str(BufferId(1), "empty.txt", "");
    assert_eq!(empty.len_lines(), 1);
    assert_eq!(empty.len_chars(), 0);
    assert_eq!(empty.line_text_no_nl(0), "");
    assert_eq!(empty.line_text_no_nl(5), "");
    assert_eq!(empty.line_len_chars_no_nl(0), 0);
    assert_eq!(empty.line_len_chars_no_nl(5), 0);
    assert_eq!(empty.line_col_to_char(0, 0), 0);
    assert_eq!(empty.line_col_to_char(99, 99), 0);
    assert_eq!(empty.char_to_line_col(0), (0, 0));
    assert_eq!(empty.char_to_line_col(99), (0, 0));

    let mb = TextBuffer::from_str(BufferId(2), "uni.txt", "héllo🦀\n世界");
    assert_eq!(mb.len_lines(), 2);
    assert_eq!(mb.line_text_no_nl(0), "héllo🦀");
    assert_eq!(mb.line_text_no_nl(1), "世界");
    assert_eq!(mb.line_len_chars_no_nl(0), 6);
    assert_eq!(mb.line_len_chars_no_nl(1), 2);
    assert_eq!(mb.line_col_to_char(0, 6), 6);
    assert_eq!(mb.line_col_to_char(0, 99), 6);
    assert_eq!(mb.line_col_to_char(1, 1), 8);
    assert_eq!(mb.line_col_to_char(50, 50), 9);
    assert_eq!(mb.char_to_line_col(6), (0, 6));
    assert_eq!(mb.char_to_line_col(7), (1, 0));
    assert_eq!(mb.char_to_line_col(9), (1, 2));
    assert_eq!(mb.char_to_line_col(999), (1, 2));
}

#[test]
fn read_only_guards_and_empty_transaction_noops() {
    let mut buf = TextBuffer::from_str(BufferId(1), "ro.txt", "hello   ");
    let mut carets = CaretSet::single(0);

    // Empty edits return false even when writable
    assert!(!buf.apply_transaction(
        vec![],
        carets.clone(),
        carets.clone(),
        UndoGroupKind::Atomic
    ));
    // Empty undo/redo stack returns false
    assert!(!buf.undo(&mut carets));
    assert!(!buf.redo(&mut carets));
    // replace_all_text with identical text returns false
    assert!(!buf.replace_all_text("hello   ", &mut carets));

    buf.read_only = true;
    assert!(!buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "x".to_string(),
        }],
        carets.clone(),
        carets.clone(),
        UndoGroupKind::Atomic
    ));
    assert!(!buf.undo(&mut carets));
    assert!(!buf.redo(&mut carets));
    assert!(!buf.replace_all_text("changed", &mut carets));
    assert!(!buf.trim_trailing_whitespace(TrimWhitespaceMode::All, &mut carets));
    assert!(!buf.ensure_final_newline(&mut carets));
    let err = buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
}

#[test]
fn trim_trailing_whitespace_modes_and_multi_caret_normalization() {
    let mut buf = TextBuffer::from_str(BufferId(1), "t.txt", "ab   \ncd\t \nef  ");
    let mut carets = CaretSet::single(0);

    // Mode::None is a no-op
    assert!(!buf.trim_trailing_whitespace(TrimWhitespaceMode::None, &mut carets));

    // Mode::ModifiedLines only trims lines recorded in modified_lines
    buf.modified_lines.insert(1);
    assert!(buf.trim_trailing_whitespace(TrimWhitespaceMode::ModifiedLines, &mut carets));
    assert_eq!(buf.text(), "ab   \ncd\nef  ");

    // Second ModifiedLines with no remaining modified trailing whitespace -> false
    buf.modified_lines.clear();
    assert!(!buf.trim_trailing_whitespace(TrimWhitespaceMode::ModifiedLines, &mut carets));

    // Mode::All trims remaining lines and normalizes collapsing multi-carets
    // Line 0: "ab   \n" (chars 0..6, trim starts at 2), Line 2: "ef  " (chars 9..13, trim starts at 11)
    let mut multi = CaretSet::from_carets(
        vec![
            Caret::point(3),          // inside line 0 trailing spaces -> moves to 2
            Caret::point(4), // inside line 0 trailing spaces -> also moves to 2 (must dedup!)
            Caret::selection(10, 13), // line 2 selection into trailing spaces -> shifts by -3 (line 0) and head clamped
        ],
        2,
        false,
    );
    assert!(buf.trim_trailing_whitespace(TrimWhitespaceMode::All, &mut multi));
    assert_eq!(buf.text(), "ab\ncd\nef");
    // Two carets at offset 2 must have merged into one, leaving 2 total carets
    assert_eq!(multi.len(), 2);
    assert_eq!(multi.as_slice()[0].range(), (2, 2));
    assert_eq!(multi.as_slice()[1].range(), (7, 8));

    // Already trimmed -> returns false
    assert!(!buf.trim_trailing_whitespace(TrimWhitespaceMode::All, &mut multi));
}

#[test]
fn ensure_final_newline_and_line_ending_conversion() {
    let mut empty = TextBuffer::from_str(BufferId(1), "e.txt", "");
    let mut carets = CaretSet::single(0);
    assert!(!empty.ensure_final_newline(&mut carets));

    let mut buf = TextBuffer::from_str(BufferId(2), "a.txt", "line1\nline2");
    assert!(buf.ensure_final_newline(&mut carets));
    assert_eq!(buf.text(), "line1\nline2\n");
    assert!(!buf.ensure_final_newline(&mut carets));

    // Line ending & encoding setters bump version only on actual change
    let v0 = buf.version;
    buf.set_line_ending(buf.line_ending);
    assert_eq!(buf.version, v0);
    buf.set_line_ending(LineEnding::Cr);
    assert_eq!(buf.version, v0 + 1);
    assert_eq!(buf.serialize_bytes(), b"line1\rline2\r");

    buf.set_line_ending(LineEnding::CrLf);
    assert_eq!(buf.serialize_bytes(), b"line1\r\nline2\r\n");

    buf.set_line_ending(LineEnding::Lf);
    assert_eq!(buf.serialize_bytes(), b"line1\nline2\n");

    let v1 = buf.version;
    buf.convert_encoding(FileEncoding::Utf8);
    assert_eq!(buf.version, v1);
    buf.convert_encoding(FileEncoding::Utf8Bom);
    assert_eq!(buf.version, v1 + 1);
    assert!(buf.serialize_bytes().starts_with(&[0xEF, 0xBB, 0xBF]));
}

#[test]
fn byte_edit_tracking_records_transactions_undo_and_redo() {
    let mut buf = TextBuffer::from_str(BufferId(77), "demo.rs", "fn main() {}\n");
    let (base0, edits0, reset0) = buf.take_pending_syntax_edits();
    assert_eq!(base0, 0);
    assert!(edits0.is_empty());
    assert!(reset0);

    let mut carets = CaretSet::single(11);
    buf.apply_transaction(
        vec![TextEdit {
            start: 11,
            removed: String::new(),
            inserted: "\n    let x = 1;\n".into(),
        }],
        carets.clone(),
        CaretSet::single(27),
        UndoGroupKind::Atomic,
    );
    let (base1, edits1, reset1) = buf.take_pending_syntax_edits();
    assert_eq!(base1, 0);
    assert!(!reset1);
    assert_eq!(edits1.len(), 1);
    assert_eq!(edits1[0].start_byte, 11);
    assert_eq!(edits1[0].old_end_byte, 11);
    assert_eq!(edits1[0].new_end_byte, 27);
    assert_eq!(edits1[0].new_end_row, 2);

    assert!(buf.undo(&mut carets));
    let (base2, edits2, reset2) = buf.take_pending_syntax_edits();
    assert_eq!(base2, 1);
    assert!(!reset2);
    assert_eq!(edits2.len(), 1);
    assert_eq!(edits2[0].old_end_byte, 27);
    assert_eq!(edits2[0].new_end_byte, 11);

    assert!(buf.redo(&mut carets));
    let (_, edits3, reset3) = buf.take_pending_syntax_edits();
    assert!(!reset3);
    assert_eq!(edits3.len(), 1);
    assert_eq!(edits3[0].new_end_byte, 27);
}

#[test]
fn pending_syntax_edits_overflow_triggers_full_tree_reset() {
    let mut buf = TextBuffer::from_str(BufferId(30), "many.rs", "");
    let (_, _, initial_reset) = buf.take_pending_syntax_edits();
    assert!(initial_reset);

    let mut carets = CaretSet::single(0);
    for i in 0..=MAX_PENDING_SYNTAX_EDITS {
        let next = CaretSet::single(i + 1);
        buf.apply_transaction(
            vec![TextEdit {
                start: i,
                removed: String::new(),
                inserted: "a".to_string(),
            }],
            carets.clone(),
            next.clone(),
            UndoGroupKind::Atomic,
        );
        carets = next;
    }

    let (base_ver, edits, reset) = buf.take_pending_syntax_edits();
    assert_eq!(base_ver, 0);
    assert!(edits.is_empty());
    assert!(
        reset,
        "exceeding MAX_PENDING_SYNTAX_EDITS must collapse queued edits into a full tree reset"
    );
}

#[test]
fn edit_after_save_and_undo_remains_dirty_with_monotonic_versions() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("undo_dirty.txt");
    fs::write(&path, "").unwrap();

    let mut buf = TextBuffer::from_file(BufferId(43), &path).unwrap();
    let mut carets = CaretSet::single(0);
    assert!(!buf.is_dirty());

    // Type 'x'
    let ok = buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "x".to_string(),
        }],
        carets.clone(),
        CaretSet::single(1),
        UndoGroupKind::Typing,
    );
    assert!(ok);
    carets = CaretSet::single(1);
    assert!(buf.is_dirty());
    assert_eq!(buf.text(), "x");

    // Save -> clean
    buf.save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert!(!buf.is_dirty());

    // Undo -> back to empty, dirty relative to saved "x"
    assert!(buf.undo(&mut carets));
    assert_eq!(buf.text(), "");
    assert!(buf.is_dirty());

    // Type 'y' -> must NOT collide with saved_version of "x"
    let ok = buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "y".to_string(),
        }],
        carets.clone(),
        CaretSet::single(1),
        UndoGroupKind::Typing,
    );
    assert!(ok);
    assert_eq!(buf.text(), "y");
    assert!(
        buf.is_dirty(),
        "new edit after save+undo must remain dirty because content differs from saved state"
    );

    // Also verify undo to saved state followed by typing does not coalesce over the saved version
    buf.save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert!(!buf.is_dirty());
    buf.apply_transaction(
        vec![TextEdit {
            start: 1,
            removed: String::new(),
            inserted: "1".to_string(),
        }],
        CaretSet::single(1),
        CaretSet::single(2),
        UndoGroupKind::Typing,
    );
    assert!(buf.is_dirty());
    assert!(buf.undo(&mut carets));
    assert!(!buf.is_dirty(), "undo back to saved state must be clean");
    buf.apply_transaction(
        vec![TextEdit {
            start: 1,
            removed: String::new(),
            inserted: "2".to_string(),
        }],
        CaretSet::single(1),
        CaretSet::single(2),
        UndoGroupKind::Typing,
    );
    assert_eq!(buf.text(), "y2");
    assert!(buf.is_dirty());
    assert!(buf.undo(&mut carets));
    assert_eq!(buf.text(), "y");
    assert!(
        !buf.is_dirty(),
        "undoing post-undo edit must still return cleanly to the saved version"
    );
}

#[test]
fn undo_preserves_dirty_state_for_pending_line_ending_and_encoding_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("wide.txt");
    fs::write(&p, "hello\r\nworld\r\n").unwrap();

    let mut buf = TextBuffer::from_file(BufferId(45), &p).unwrap();
    assert_eq!(buf.line_ending, LineEnding::CrLf);
    assert!(!buf.is_dirty());

    let mut carets = CaretSet::single(0);
    buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "Z".to_string(),
        }],
        carets.clone(),
        CaretSet::single(1),
        UndoGroupKind::Typing,
    );
    assert!(buf.is_dirty());

    // Change CRLF -> LF, then undo the character edit
    buf.set_line_ending(LineEnding::Lf);
    assert!(buf.undo(&mut carets));
    assert_eq!(buf.text(), "hello\nworld\n");
    assert_eq!(buf.line_ending, LineEnding::Lf);
    assert!(
        buf.is_dirty(),
        "undoing text edit must NOT clear dirty while line-ending conversion is pending"
    );

    // Saving writes LF and marks buffer clean
    buf.save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap();
    assert!(!buf.is_dirty());
    assert_eq!(fs::read(&p).unwrap(), b"hello\nworld\n");

    // Same for encoding conversion: type -> convert to UTF-8 BOM -> undo -> still dirty!
    buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "A".to_string(),
        }],
        carets.clone(),
        CaretSet::single(1),
        UndoGroupKind::Typing,
    );
    buf.convert_encoding(FileEncoding::Utf8Bom);
    assert!(buf.undo(&mut carets));
    assert_eq!(buf.encoding, FileEncoding::Utf8Bom);
    assert!(
        buf.is_dirty(),
        "undoing text edit must NOT clear dirty while encoding conversion is pending"
    );
    // Reverting encoding back to saved encoding restores clean state
    buf.convert_encoding(FileEncoding::Utf8);
    assert!(!buf.is_dirty());

    // Typing and undoing after reverting metadata also returns cleanly to saved state
    buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "B".to_string(),
        }],
        carets.clone(),
        CaretSet::single(1),
        UndoGroupKind::Typing,
    );
    assert!(buf.is_dirty());
    assert!(buf.undo(&mut carets));
    assert!(!buf.is_dirty());
}

#[test]
fn modified_lines_shift_on_line_insert_and_delete_for_trim_mode() {
    let mut buf = TextBuffer::from_str(
        BufferId(410),
        "shift.txt",
        "line0   \nline1   \nline2   \nline3   \n",
    );
    // Edit line 2 only (append "x  ")
    let line2_end = buf.rope.line_to_char(2) + buf.line_len_chars_no_nl(2);
    assert!(buf.apply_transaction(
        vec![TextEdit {
            start: line2_end,
            removed: String::new(),
            inserted: "x  ".to_string(),
        }],
        CaretSet::single(line2_end),
        CaretSet::single(line2_end + 3),
        UndoGroupKind::Atomic,
    ));

    // Insert 2 lines at the top of the file (shifts original line 2 -> line 4)
    assert!(buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: String::new(),
            inserted: "newA\nnewB\n".to_string(),
        }],
        CaretSet::single(0),
        CaretSet::single(10),
        UndoGroupKind::Atomic,
    ));

    let mut carets = CaretSet::single(0);
    assert!(buf.trim_trailing_whitespace(TrimWhitespaceMode::ModifiedLines, &mut carets));
    assert_eq!(
        buf.text(),
        "newA\nnewB\nline0   \nline1   \nline2   x\nline3   \n"
    );

    // Now edit line 5 ("line3   ") and delete line 0 ("newA\n") -> shifted to line 4
    let line5_end = buf.rope.line_to_char(5) + buf.line_len_chars_no_nl(5);
    assert!(buf.apply_transaction(
        vec![TextEdit {
            start: line5_end,
            removed: String::new(),
            inserted: "y  ".to_string(),
        }],
        CaretSet::single(line5_end),
        CaretSet::single(line5_end + 3),
        UndoGroupKind::Atomic,
    ));
    let line1_start = buf.rope.line_to_char(1);
    assert!(buf.apply_transaction(
        vec![TextEdit {
            start: 0,
            removed: buf.rope.slice(0..line1_start).to_string(),
            inserted: String::new(),
        }],
        CaretSet::single(0),
        CaretSet::single(0),
        UndoGroupKind::Atomic,
    ));
    assert!(buf.trim_trailing_whitespace(TrimWhitespaceMode::ModifiedLines, &mut carets));
    assert_eq!(
        buf.text(),
        "newB\nline0   \nline1   \nline2   x\nline3   y\n"
    );
}
