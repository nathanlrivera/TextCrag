use super::*;

fn loc(file: &str, line: usize, col: usize) -> NavLocation {
    NavLocation {
        path: PathBuf::from(file),
        line,
        col,
    }
}

#[test]
fn empty_history_returns_none() {
    let mut h = NavHistory::default();
    assert_eq!(h.back(), None);
    assert_eq!(h.forward(), None);
    assert_eq!(h.last_edit_location(), None);
}

#[test]
fn record_visit_coalesces_nearby_lines_and_navigates_back_forward() {
    let mut h = NavHistory::default();
    h.record_visit(PathBuf::from("a.rs"), 10, 0);
    // Within 3 lines in same file -> coalesced in place
    h.record_visit(PathBuf::from("a.rs"), 13, 5);
    assert_eq!(h.back(), None);
    assert_eq!(h.forward(), None);

    // Beyond 3 lines -> new entry
    h.record_visit(PathBuf::from("a.rs"), 17, 2);
    // Different file even on same line -> new entry
    h.record_visit(PathBuf::from("b.rs"), 17, 0);

    assert_eq!(h.back(), Some(loc("a.rs", 17, 2)));
    assert_eq!(h.back(), Some(loc("a.rs", 13, 5)));
    assert_eq!(h.back(), None);

    assert_eq!(h.forward(), Some(loc("a.rs", 17, 2)));
    assert_eq!(h.forward(), Some(loc("b.rs", 17, 0)));
    assert_eq!(h.forward(), None);
}

#[test]
fn record_visit_truncates_forward_branch() {
    let mut h = NavHistory::default();
    h.record_visit(PathBuf::from("a.rs"), 1, 0);
    h.record_visit(PathBuf::from("b.rs"), 1, 0);
    h.record_visit(PathBuf::from("c.rs"), 1, 0);

    assert_eq!(h.back(), Some(loc("b.rs", 1, 0)));
    // New distant visit drops "c.rs" from forward stack
    h.record_visit(PathBuf::from("d.rs"), 5, 1);
    assert_eq!(h.forward(), None);
    assert_eq!(h.back(), Some(loc("b.rs", 1, 0)));
    assert_eq!(h.forward(), Some(loc("d.rs", 5, 1)));
}

#[test]
fn record_visit_enforces_200_entry_cap() {
    let mut h = NavHistory::default();
    for i in 0..250 {
        h.record_visit(PathBuf::from(format!("f{i}.rs")), i * 10, 0);
    }
    // Can walk back 199 times (200 entries total, oldest 50 evicted)
    let mut steps = 0;
    let mut oldest = None;
    while let Some(l) = h.back() {
        steps += 1;
        oldest = Some(l);
    }
    assert_eq!(steps, 199);
    assert_eq!(oldest, Some(loc("f50.rs", 500, 0)));
}

#[test]
fn record_edit_coalesces_cycles_and_enforces_100_cap() {
    let mut h = NavHistory::default();
    h.record_edit(PathBuf::from("a.rs"), 10, 1);
    // Within 2 lines in same file -> coalesced
    h.record_edit(PathBuf::from("a.rs"), 12, 4);
    // Beyond 2 lines -> distinct edit location
    h.record_edit(PathBuf::from("a.rs"), 15, 0);
    h.record_edit(PathBuf::from("b.rs"), 2, 3);

    // Cycles backwards through edit locations and wraps around
    assert_eq!(h.last_edit_location(), Some(loc("b.rs", 2, 3)));
    assert_eq!(h.last_edit_location(), Some(loc("a.rs", 15, 0)));
    assert_eq!(h.last_edit_location(), Some(loc("a.rs", 12, 4)));
    // Wrap back to most recent
    assert_eq!(h.last_edit_location(), Some(loc("b.rs", 2, 3)));

    // Cap at 100 edit locations
    let mut capped = NavHistory::default();
    for i in 0..130 {
        capped.record_edit(PathBuf::from(format!("e{i}.rs")), i * 5, 0);
    }
    let mut seen = Vec::new();
    for _ in 0..100 {
        seen.push(capped.last_edit_location().unwrap());
    }
    assert_eq!(seen.first().unwrap(), &loc("e129.rs", 645, 0));
    assert_eq!(seen.last().unwrap(), &loc("e30.rs", 150, 0));
    // Next call wraps around to newest again
    assert_eq!(capped.last_edit_location(), Some(loc("e129.rs", 645, 0)));
}
