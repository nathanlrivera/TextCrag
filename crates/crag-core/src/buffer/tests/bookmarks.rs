use super::super::*;

#[test]
fn bookmarks_toggle_navigate_clear_and_shift_across_edits() {
    let mut buf = TextBuffer::from_str(
        BufferId(88),
        "notes.txt",
        "line0\nline1\nline2\nline3\nline4\n",
    );
    assert!(buf.bookmarks.is_empty());
    assert_eq!(buf.next_bookmark(0), None);
    assert_eq!(buf.prev_bookmark(0), None);

    // Out-of-bounds line is ignored
    assert!(!buf.toggle_bookmark(999));
    assert!(buf.bookmarks.is_empty());

    // Toggle on/off and wrap-around navigation
    assert!(buf.toggle_bookmark(1));
    assert!(buf.toggle_bookmark(4));
    assert_eq!(buf.next_bookmark(0), Some(1));
    assert_eq!(buf.next_bookmark(1), Some(4));
    assert_eq!(buf.next_bookmark(4), Some(1)); // wraps
    assert_eq!(buf.prev_bookmark(4), Some(1));
    assert_eq!(buf.prev_bookmark(1), Some(4)); // wraps
    assert_eq!(buf.prev_bookmark(0), Some(4)); // wraps
    assert!(!buf.toggle_bookmark(1));
    assert_eq!(buf.bookmarks.len(), 1);
    assert!(buf.toggle_bookmark(2));

    // Insert 2 lines above line 2 (at start of line 1): bookmarks 2 and 4 shift to 4 and 6
    let mut carets = CaretSet::single(buf.line_col_to_char(1, 0));
    let start_c = buf.line_col_to_char(1, 0);
    buf.apply_transaction(
        vec![TextEdit {
            start: start_c,
            removed: String::new(),
            inserted: "insA\ninsB\n".into(),
        }],
        carets.clone(),
        CaretSet::single(start_c + 10),
        UndoGroupKind::Atomic,
    );
    assert_eq!(
        buf.bookmarks.iter().copied().collect::<Vec<_>>(),
        vec![4, 6]
    );

    // Undo shifts them right back to 2 and 4
    assert!(buf.undo(&mut carets));
    assert_eq!(
        buf.bookmarks.iter().copied().collect::<Vec<_>>(),
        vec![2, 4]
    );

    // Redo shifts them back to 4 and 6
    assert!(buf.redo(&mut carets));
    assert_eq!(
        buf.bookmarks.iter().copied().collect::<Vec<_>>(),
        vec![4, 6]
    );
    assert!(buf.undo(&mut carets));

    // Insert newline at col 0 of bookmarked line 2 -> shifts line 2 down to 3 and line 4 to 5
    let l2_start = buf.line_col_to_char(2, 0);
    buf.apply_transaction(
        vec![TextEdit {
            start: l2_start,
            removed: String::new(),
            inserted: "prefix\n".into(),
        }],
        carets.clone(),
        CaretSet::single(l2_start + 7),
        UndoGroupKind::Atomic,
    );
    assert_eq!(
        buf.bookmarks.iter().copied().collect::<Vec<_>>(),
        vec![3, 5]
    );

    // Delete full line 2 ("prefix\n", start_col=0, old_end_col=0 on line 3):
    // line 3's bookmark MUST survive and shift up to line 2; line 5 shifts to 4!
    let l2_s = buf.line_col_to_char(2, 0);
    let l3_s = buf.line_col_to_char(3, 0);
    buf.apply_transaction(
        vec![TextEdit {
            start: l2_s,
            removed: buf.rope.slice(l2_s..l3_s).to_string(),
            inserted: String::new(),
        }],
        carets.clone(),
        CaretSet::single(l2_s),
        UndoGroupKind::Atomic,
    );
    assert_eq!(
        buf.bookmarks.iter().copied().collect::<Vec<_>>(),
        vec![2, 4]
    );

    // Delete lines 1..3 (spans interior bookmarked line 2): line 2 dropped, line 4 shifts to 2
    let l1_s = buf.line_col_to_char(1, 0);
    let l3_s = buf.line_col_to_char(3, 0);
    buf.apply_transaction(
        vec![TextEdit {
            start: l1_s,
            removed: buf.rope.slice(l1_s..l3_s).to_string(),
            inserted: String::new(),
        }],
        carets.clone(),
        CaretSet::single(l1_s),
        UndoGroupKind::Atomic,
    );
    assert_eq!(buf.bookmarks.iter().copied().collect::<Vec<_>>(), vec![2]);

    assert_eq!(buf.clear_bookmarks(), 1);
    assert!(buf.bookmarks.is_empty());
    assert_eq!(buf.clear_bookmarks(), 0);
}

#[test]
fn bookmark_shifting_above_midline_partial_end_and_oob_prune() {
    let mut buf = TextBuffer::from_str(BufferId(31), "bm.txt", "line0\nline1\nline2\nline3\n");
    assert!(buf.toggle_bookmark(0));
    assert!(buf.toggle_bookmark(1));
    assert!(buf.toggle_bookmark(2));
    // Simulate a stale out-of-bounds entry in public bookmarks set
    buf.bookmarks.insert(99);

    // Split line 1 in the middle (col 2, not col 0):
    // - line 0 (< start_row) stays 0
    // - line 1 (== start_row, start_col_byte != 0) stays 1
    // - line 2 (> old_end_row) shifts to 3
    // - stale bookmark 99 (>= max_line) is pruned
    let split_pos = buf.line_col_to_char(1, 2);
    let carets = CaretSet::single(split_pos);
    buf.apply_transaction(
        vec![TextEdit {
            start: split_pos,
            removed: String::new(),
            inserted: "\n".to_string(),
        }],
        carets.clone(),
        CaretSet::single(split_pos + 1),
        UndoGroupKind::Atomic,
    );
    assert_eq!(
        buf.bookmarks.iter().copied().collect::<Vec<_>>(),
        vec![0, 1, 3]
    );

    // Delete from line 1 col 2 through line 3 col 2 (partial deletion into bookmarked line 3):
    // line 3 has b == old_end_row and old_end_col_byte != 0 -> dropped!
    let del_start = buf.line_col_to_char(1, 2);
    let del_end = buf.line_col_to_char(3, 2);
    buf.apply_transaction(
        vec![TextEdit {
            start: del_start,
            removed: buf.rope.slice(del_start..del_end).to_string(),
            inserted: String::new(),
        }],
        carets,
        CaretSet::single(del_start),
        UndoGroupKind::Atomic,
    );
    assert_eq!(
        buf.bookmarks.iter().copied().collect::<Vec<_>>(),
        vec![0, 1]
    );
}
