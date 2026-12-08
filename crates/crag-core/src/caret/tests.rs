use super::*;

#[test]
fn caret_point_selection_and_mutations() {
    let mut p = Caret::point(5);
    assert_eq!(p.start(), 5);
    assert_eq!(p.end(), 5);
    assert!(p.is_empty());
    assert_eq!(p.range(), (5, 5));

    p.expand_stack.push((2, 8));
    p.set_head(10, true);
    assert_eq!(p.anchor, 5);
    assert_eq!(p.head, 10);
    assert!(!p.is_empty());
    assert_eq!(p.range(), (5, 10));
    assert!(p.expand_stack.is_empty());

    p.expand_stack.push((0, 10));
    p.set_head(3, false);
    assert_eq!(p.anchor, 3);
    assert_eq!(p.head, 3);
    assert!(p.is_empty());
    assert!(p.expand_stack.is_empty());

    let mut back = Caret::selection(12, 4);
    assert_eq!(back.start(), 4);
    assert_eq!(back.end(), 12);
    assert_eq!(back.range(), (4, 12));
    back.expand_stack.push((4, 12));
    back.collapse_to(7);
    assert_eq!(back.range(), (7, 7));
    assert!(back.expand_stack.is_empty());
}

#[test]
fn caret_set_defaults_and_empty_construction() {
    let def = CaretSet::default();
    assert_eq!(def.len(), 1);
    assert!(!def.is_empty());
    assert!(!def.is_multi());
    assert_eq!(def.primary_index(), 0);
    assert_eq!(def.primary(), &Caret::point(0));
    assert!(!def.column_mode);

    let from_empty = CaretSet::from_carets(vec![], 5, true);
    assert_eq!(from_empty.len(), 1);
    assert_eq!(from_empty.primary(), &Caret::point(0));
    assert!(!from_empty.column_mode);

    // Manually empty internal vec then normalize recovers safely
    let mut manual = CaretSet::single(3);
    manual.carets.clear();
    assert!(manual.is_empty());
    manual.normalize();
    assert_eq!(manual.len(), 1);
    assert_eq!(manual.primary(), &Caret::point(0));
}

#[test]
fn caret_set_add_collapse_remove_and_clamp() {
    let mut set = CaretSet::single(10);
    assert!(!set.remove_last_added());

    set.add_caret(Caret::point(2), false);
    assert!(set.is_multi());
    assert_eq!(set.len(), 2);
    assert_eq!(set.as_slice(), &[Caret::point(2), Caret::point(10)]);
    // Primary stays at 10 (now index 1 after sorting)
    assert_eq!(set.primary_index(), 1);
    assert_eq!(set.primary().head, 10);

    set.add_caret(Caret::point(6), true);
    assert_eq!(set.primary_index(), 1);
    assert_eq!(set.primary().head, 6);

    // Mutate primary via primary_mut
    set.primary_mut().preferred_col = Some(4);
    assert_eq!(set.as_slice()[1].preferred_col, Some(4));

    // Mutate slice directly and clamp
    set.as_mut_slice()[2].head = 100;
    set.as_mut_slice()[2].anchor = 80;
    set.clamp(12);
    assert_eq!(set.as_slice()[2].range(), (12, 12));

    // remove_last_added removes primary
    assert!(set.remove_last_added());
    assert_eq!(set.len(), 2);
    assert_eq!(set.primary_index(), 1);

    // collapse_to_primary keeps only primary
    set.collapse_to_primary();
    assert_eq!(set.len(), 1);
    assert_eq!(set.primary_index(), 0);
    assert_eq!(set.primary().head, 12);
}

#[test]
fn caret_set_toggle_preserves_primary_index_shift() {
    let mut set = CaretSet::from_carets(
        vec![Caret::point(0), Caret::point(5), Caret::point(10)],
        1, // primary is at pos 5
        false,
    );
    // Removing caret before primary (pos 0) must keep primary on pos 5
    set.toggle_caret_at(0);
    assert_eq!(set.len(), 2);
    assert_eq!(set.primary().head, 5);
    assert_eq!(set.primary_index(), 0);

    // Toggle new pos 20 adds it and makes it primary
    set.toggle_caret_at(20);
    assert_eq!(set.len(), 3);
    assert_eq!(set.primary().head, 20);
    assert_eq!(set.primary_index(), 2);

    // Toggle primary at last index removes it and clamps primary to new last
    set.toggle_caret_at(20);
    assert_eq!(set.len(), 2);
    assert_eq!(set.primary_index(), 1);
    assert_eq!(set.primary().head, 10);

    // Toggle when only 1 caret exists cannot remove the last caret; deduplicates instead
    let mut single = CaretSet::single(5);
    single.toggle_caret_at(5);
    assert_eq!(single.len(), 1);
    assert_eq!(single.primary().head, 5);
}

#[test]
fn caret_set_normalize_merges_overlaps_and_preserves_direction() {
    // Duplicate points merge and retain primary flag
    let set = CaretSet::from_carets(
        vec![Caret::point(4), Caret::point(4), Caret::point(9)],
        1,
        false,
    );
    assert_eq!(set.len(), 2);
    assert_eq!(set.primary_index(), 0);

    // Point inside forward selection merges
    let set = CaretSet::from_carets(
        vec![Caret::point(2), Caret::selection(2, 8), Caret::point(5)],
        0,
        true,
    );
    assert_eq!(set.len(), 1);
    assert_eq!(set.primary().anchor, 2);
    assert_eq!(set.primary().head, 8);
    assert!(set.column_mode);

    // Regression: point inside backward selection preserves backward direction
    let set = CaretSet::from_carets(vec![Caret::selection(10, 2), Caret::point(6)], 1, false);
    assert_eq!(set.len(), 1);
    assert_eq!(set.primary().anchor, 10);
    assert_eq!(set.primary().head, 2);

    // Overlapping non-empty selections merge; adjacent non-overlapping selections stay separate
    let set = CaretSet::from_carets(
        vec![
            Caret::selection(0, 5),
            Caret::selection(3, 8),
            Caret::selection(8, 12),
        ],
        1,
        false,
    );
    assert_eq!(set.len(), 2);
    assert_eq!(set.as_slice()[0].range(), (0, 8));
    assert_eq!(set.as_slice()[1].range(), (8, 12));
    assert_eq!(set.primary_index(), 0);

    // Backward overlapping selection merges cleanly
    let set = CaretSet::from_carets(
        vec![Caret::selection(0, 5), Caret::selection(9, 4)],
        1,
        false,
    );
    assert_eq!(set.len(), 1);
    assert_eq!(set.primary().anchor, 9);
    assert_eq!(set.primary().head, 0);
}

#[test]
fn deserializing_empty_caret_set_enforces_non_empty_invariant() {
    let parsed: CaretSet =
        serde_json::from_str(r#"{"carets":[],"primary":9,"column_mode":true}"#).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed.primary(), &Caret::point(0));
    assert!(!parsed.column_mode);
}

#[test]
fn adjust_carets_for_reverse_edits_handles_touching_and_duplicate_start_edits() {
    use crate::undo::TextEdit;

    // 5 touching edits in descending start order + 5 empty carets exercises fast path.
    let edits = vec![
        TextEdit {
            start: 4,
            removed: "a".into(),
            inserted: "bb".into(),
        },
        TextEdit {
            start: 3,
            removed: "a".into(),
            inserted: "bb".into(),
        },
        TextEdit {
            start: 2,
            removed: "a".into(),
            inserted: "bb".into(),
        },
        TextEdit {
            start: 1,
            removed: "a".into(),
            inserted: "bb".into(),
        },
        TextEdit {
            start: 0,
            removed: "a".into(),
            inserted: "bb".into(),
        },
    ];
    let mut carets = CaretSet::from_carets((0..5).map(Caret::point).collect(), 0, false);
    adjust_carets_for_reverse_edits(&mut carets, &edits);
    let shifted: Vec<usize> = carets.as_slice().iter().map(|c| c.head).collect();
    assert_eq!(shifted, vec![1, 3, 5, 7, 9]);

    // Duplicate-start zero-length insertions + extra touching edits (len > 4) match naive order.
    let dup_edits = vec![
        TextEdit {
            start: 4,
            removed: String::new(),
            inserted: "z".into(),
        },
        TextEdit {
            start: 3,
            removed: String::new(),
            inserted: "y".into(),
        },
        TextEdit {
            start: 2,
            removed: String::new(),
            inserted: "x".into(),
        },
        TextEdit {
            start: 1,
            removed: String::new(),
            inserted: "aa".into(),
        },
        TextEdit {
            start: 1,
            removed: String::new(),
            inserted: "bbb".into(),
        },
    ];
    let mut dup_carets = CaretSet::from_carets((0..5).map(Caret::point).collect(), 0, false);
    adjust_carets_for_reverse_edits(&mut dup_carets, &dup_edits);
    let dup_shifted: Vec<usize> = dup_carets.as_slice().iter().map(|c| c.head).collect();
    assert_eq!(dup_shifted, vec![0, 6, 8, 10, 12]);
}
