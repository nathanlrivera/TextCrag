use super::*;

fn mk_tx(
    edits: Vec<TextEdit>,
    before_pos: usize,
    after_pos: usize,
    timestamp: Instant,
    group_kind: UndoGroupKind,
    before_version: u64,
    after_version: u64,
) -> UndoTransaction {
    UndoTransaction {
        edits,
        before_carets: CaretSet::single(before_pos),
        after_carets: CaretSet::single(after_pos),
        timestamp,
        group_kind,
        before_version,
        after_version,
        bookmark_line_move: None,
        bookmark_snapshot: None,
    }
}

#[test]
fn default_undo_stack_retains_transactions_regression() {
    let mut stack = UndoStack::default();
    let mut rope = Rope::from_str("");
    let edit = TextEdit {
        start: 0,
        removed: String::new(),
        inserted: "hello".to_string(),
    };
    edit.apply(&mut rope);
    stack.push(mk_tx(
        vec![edit],
        0,
        5,
        Instant::now(),
        UndoGroupKind::Atomic,
        0,
        1,
    ));
    assert!(stack.can_undo());
    assert!(!stack.can_redo());

    let (carets, ver) = stack.undo(&mut rope).expect("default stack must undo");
    assert_eq!(rope.to_string(), "");
    assert_eq!(carets.primary().head, 0);
    assert_eq!(ver, 0);
    assert!(stack.can_redo());
}

#[test]
fn text_edit_apply_and_revert_with_multibyte_and_out_of_bounds_start() {
    let mut rope = Rope::from_str("αβγ🦀");
    let edit = TextEdit {
        start: 1,
        removed: "βγ".to_string(),
        inserted: "🚀✨".to_string(),
    };
    edit.apply(&mut rope);
    assert_eq!(rope.to_string(), "α🚀✨🦀");
    edit.revert(&mut rope);
    assert_eq!(rope.to_string(), "αβγ🦀");

    // Out-of-bounds start and huge start must clamp safely without panicking
    let oob = TextEdit {
        start: usize::MAX,
        removed: "abc".to_string(),
        inserted: "!".to_string(),
    };
    oob.apply(&mut rope);
    assert_eq!(rope.to_string(), "αβγ🦀!");
    let oob_revert = TextEdit {
        start: usize::MAX,
        removed: String::new(),
        inserted: "!".to_string(),
    };
    oob_revert.revert(&mut rope);
    assert_eq!(rope.to_string(), "αβγ🦀!");
}

#[test]
fn empty_tx_ignored_and_branching_clears_redo() {
    let mut stack = UndoStack::new(10); // clamps to min 32
    let mut rope = Rope::from_str("abc");
    let now = Instant::now();

    // Empty edits are ignored
    stack.push(mk_tx(vec![], 0, 0, now, UndoGroupKind::Atomic, 0, 1));
    assert!(!stack.can_undo());
    assert!(stack.undo(&mut rope).is_none());
    assert!(stack.redo(&mut rope).is_none());

    let e1 = TextEdit {
        start: 3,
        removed: String::new(),
        inserted: "d".to_string(),
    };
    e1.apply(&mut rope);
    stack.push(mk_tx(vec![e1], 3, 4, now, UndoGroupKind::Atomic, 0, 1));

    let (_, ver) = stack.undo(&mut rope).unwrap();
    assert_eq!(ver, 0);
    assert_eq!(rope.to_string(), "abc");
    assert!(stack.can_redo());

    // New edit clears redo stack (branching)
    let e2 = TextEdit {
        start: 3,
        removed: String::new(),
        inserted: "X".to_string(),
    };
    e2.apply(&mut rope);
    stack.push(mk_tx(vec![e2], 3, 4, now, UndoGroupKind::Atomic, 0, 2));
    assert!(!stack.can_redo());
    assert_eq!(rope.to_string(), "abcX");

    stack.clear();
    assert!(!stack.can_undo());
    assert!(!stack.can_redo());
}

#[test]
fn coalescing_rules_time_window_newline_kind_limit_and_break_coalesce() {
    let mut stack = UndoStack::new(64);
    let mut rope = Rope::from_str("");
    let t0 = Instant::now();

    // Rapid Typing within 400ms coalesces into one transaction
    for (i, ch) in ['a', 'b', 'c'].into_iter().enumerate() {
        let e = TextEdit {
            start: i,
            removed: String::new(),
            inserted: ch.to_string(),
        };
        e.apply(&mut rope);
        stack.push(mk_tx(
            vec![e],
            i,
            i + 1,
            t0 + Duration::from_millis(50 * i as u64),
            UndoGroupKind::Typing,
            i as u64,
            (i + 1) as u64,
        ));
    }
    assert_eq!(rope.to_string(), "abc");

    // break_coalesce forces a new transaction even within 400ms
    stack.break_coalesce();
    let e_d = TextEdit {
        start: 3,
        removed: String::new(),
        inserted: "d".to_string(),
    };
    e_d.apply(&mut rope);
    stack.push(mk_tx(
        vec![e_d],
        3,
        4,
        t0 + Duration::from_millis(120),
        UndoGroupKind::Typing,
        3,
        4,
    ));

    // Newline breaks coalescing
    let e_nl = TextEdit {
        start: 4,
        removed: String::new(),
        inserted: "\n".to_string(),
    };
    e_nl.apply(&mut rope);
    stack.push(mk_tx(
        vec![e_nl],
        4,
        5,
        t0 + Duration::from_millis(130),
        UndoGroupKind::Typing,
        4,
        5,
    ));

    // After > 400ms does not coalesce
    let e_e = TextEdit {
        start: 5,
        removed: String::new(),
        inserted: "e".to_string(),
    };
    e_e.apply(&mut rope);
    stack.push(mk_tx(
        vec![e_e],
        5,
        6,
        t0 + Duration::from_millis(700),
        UndoGroupKind::Typing,
        5,
        6,
    ));

    // Different group kind (Backspace) does not coalesce with Typing
    let e_bs = TextEdit {
        start: 5,
        removed: "e".to_string(),
        inserted: String::new(),
    };
    e_bs.apply(&mut rope);
    stack.push(mk_tx(
        vec![e_bs],
        6,
        5,
        t0 + Duration::from_millis(720),
        UndoGroupKind::Backspace,
        6,
        7,
    ));

    assert_eq!(rope.to_string(), "abcd\n");
    // Undo Backspace
    assert_eq!(stack.undo(&mut rope).unwrap().1, 6);
    assert_eq!(rope.to_string(), "abcd\ne");
    // Undo "e"
    assert_eq!(stack.undo(&mut rope).unwrap().1, 5);
    assert_eq!(rope.to_string(), "abcd\n");
    // Undo "\n"
    assert_eq!(stack.undo(&mut rope).unwrap().1, 4);
    assert_eq!(rope.to_string(), "abcd");
    // Undo "d" (separate from "abc" due to break_coalesce!)
    assert_eq!(stack.undo(&mut rope).unwrap().1, 3);
    assert_eq!(rope.to_string(), "abc");
    // Undo coalesced "abc" in one step
    assert_eq!(stack.undo(&mut rope).unwrap().1, 0);
    assert_eq!(rope.to_string(), "");
    assert!(!stack.can_undo());

    // Redo all the way back to "abcd\n"
    while stack.can_redo() {
        stack.redo(&mut rope);
    }
    assert_eq!(rope.to_string(), "abcd\n");
}

#[test]
fn max_entries_eviction_and_coalesce_128_edit_cap() {
    // Test max_entries eviction (minimum floor is 32)
    let mut stack = UndoStack::new(5);
    let mut rope = Rope::from_str("");
    let t0 = Instant::now();
    for i in 0..40 {
        let e = TextEdit {
            start: i,
            removed: String::new(),
            inserted: "x".to_string(),
        };
        e.apply(&mut rope);
        stack.push(mk_tx(
            vec![e],
            i,
            i + 1,
            t0,
            UndoGroupKind::Atomic,
            i as u64,
            (i + 1) as u64,
        ));
    }
    let mut undo_count = 0;
    while stack.undo(&mut rope).is_some() {
        undo_count += 1;
    }
    assert_eq!(undo_count, 32);

    // Test 128-edit coalescing cap
    let mut stack2 = UndoStack::new(64);
    let mut rope2 = Rope::from_str("");
    for i in 0..130 {
        let e = TextEdit {
            start: i,
            removed: String::new(),
            inserted: "a".to_string(),
        };
        e.apply(&mut rope2);
        stack2.push(mk_tx(
            vec![e],
            i,
            i + 1,
            t0,
            UndoGroupKind::Typing,
            i as u64,
            (i + 1) as u64,
        ));
    }
    // First 128 coalesced into 1 tx, next 2 into a 2nd tx
    assert_eq!(stack2.undo(&mut rope2).unwrap().1, 128);
    assert_eq!(rope2.len_chars(), 128);
    assert_eq!(stack2.undo(&mut rope2).unwrap().1, 0);
    assert_eq!(rope2.len_chars(), 0);
}

#[test]
fn coalescing_does_not_merge_across_caret_jump_within_window() {
    let mut stack = UndoStack::new(64);
    let mut rope = Rope::from_str("0123456789");
    let t0 = Instant::now();

    // Insert 'a' at offset 0 (after_carets = 1)
    let e1 = TextEdit {
        start: 0,
        removed: String::new(),
        inserted: "a".to_string(),
    };
    e1.apply(&mut rope);
    stack.push(mk_tx(vec![e1], 0, 1, t0, UndoGroupKind::Typing, 0, 1));

    // Within 20ms, jump caret to offset 10 and insert 'b' (before_carets = 10 != last.after_carets 1)
    let e2 = TextEdit {
        start: 10,
        removed: String::new(),
        inserted: "b".to_string(),
    };
    e2.apply(&mut rope);
    stack.push(mk_tx(
        vec![e2],
        10,
        11,
        t0 + Duration::from_millis(20),
        UndoGroupKind::Typing,
        1,
        2,
    ));

    assert_eq!(rope.to_string(), "a012345678b9");
    // First undo must revert ONLY 'b' at the jumped location, preserving 'a'
    assert_eq!(stack.undo(&mut rope).unwrap().1, 1);
    assert_eq!(rope.to_string(), "a0123456789");
    // Second undo reverts 'a'
    assert_eq!(stack.undo(&mut rope).unwrap().1, 0);
    assert_eq!(rope.to_string(), "0123456789");
}

#[test]
fn line_move_bookmark_op_inverse_saturates_at_zero() {
    let op = LineMoveBookmarkOp {
        start_line: 0,
        end_line: 0,
        moved_up: true,
    };
    let inv = op.inverse();
    assert_eq!(inv.start_line, 0);
    assert_eq!(inv.end_line, 0);
    assert!(!inv.moved_up);
}
