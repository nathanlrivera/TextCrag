use super::*;

#[test]
fn tab_group_open_lru_eviction_and_close_operations() {
    let mut vfs = WorkspaceVfs::default();
    let b1 = vfs.new_untitled("one.rs", "fn one() {}");
    let b2 = vfs.new_untitled("two.rs", "fn two() {}");
    let b3 = vfs.new_untitled("three.rs", "fn three() {}");
    let b4 = vfs.new_untitled("four.rs", "fn four() {}");
    // Mark b2 dirty
    if let Some(buf) = vfs.get_mut(b2) {
        buf.version += 1;
    }
    let mut diffs = HashMap::new();
    let d1 = DiffTabId(1);
    let d2 = DiffTabId(2);
    diffs.insert(d1, make_diff("Diff 1", false));
    diffs.insert(d2, make_diff("Diff 2", true));
    let mut merges: HashMap<MergeTabId, MergeTabState> = HashMap::new();
    let m1 = MergeTabId(1);
    merges.insert(
        m1,
        MergeTabState::new(
            "conflict.rs".into(),
            crag_vcs::ThreeWayDocument::from_three_blobs("a\n", "ours\n", "theirs\n"),
            None,
        ),
    );

    let mut g = TabGroup::new(1);
    assert!(g.active_tab().is_none());
    assert!(g.active_tab_mut().is_none());

    g.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);
    assert_eq!(g.active_tab().unwrap().buffer_id(), Some(b1));
    assert_eq!(g.active_tab().unwrap().diff_id(), None);
    assert_eq!(g.active_tab().unwrap().merge_id(), None);
    // Refocus updates tick
    g.open_or_focus(b1, 5, 10, &vfs, &diffs, &merges);
    assert_eq!(g.tabs.len(), 1);
    assert_eq!(g.tabs[0].last_used_tick, 5);

    g.open_or_focus(b2, 6, 10, &vfs, &diffs, &merges);
    g.open_or_focus(b3, 7, 10, &vfs, &diffs, &merges);
    g.open_or_focus_diff(d1, 8, 10, &vfs, &diffs, &merges);
    assert_eq!(g.active_tab().unwrap().buffer_id(), None);
    assert_eq!(g.active_tab().unwrap().diff_id(), Some(d1));
    // Refocus existing diff tab
    g.open_or_focus_diff(d1, 9, 10, &vfs, &diffs, &merges);
    assert_eq!(g.active_tab().unwrap().last_used_tick, 9);

    // Enforce tab limit = 2: b2 is dirty, d2 is active dirty -> clean inactive tabs (b1, b3, d1) are evicted!
    g.open_or_focus_diff(d2, 10, 2, &vfs, &diffs, &merges);
    assert_eq!(g.tabs.len(), 2);
    assert!(g.tabs.iter().any(|t| t.kind == TabKind::Buffer(b2)));
    assert!(g.tabs.iter().any(|t| t.kind == TabKind::Diff(d2)));

    // Regression: close_index of a tab BEFORE active_index preserves active tab!
    let mut g2 = TabGroup::new(2);
    g2.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);
    g2.open_or_focus(b2, 2, 10, &vfs, &diffs, &merges);
    g2.open_or_focus(b3, 3, 10, &vfs, &diffs, &merges);
    g2.open_or_focus(b4, 4, 10, &vfs, &diffs, &merges);
    g2.active_index = 2; // b3 is active
    assert_eq!(g2.close_index(99), None);
    assert_eq!(g2.close_index(0), Some(TabKind::Buffer(b1)));
    assert_eq!(g2.active_tab().unwrap().kind, TabKind::Buffer(b3));
    assert_eq!(g2.active_index, 1);

    // Closing last active tab clamps
    g2.active_index = 2; // b4
    assert_eq!(g2.close_index(2), Some(TabKind::Buffer(b4)));
    assert_eq!(g2.active_index, 1);

    // close_unmodified preserves active dirty tab & unresolved merge tab when clean tabs are removed
    let mut g3 = TabGroup::new(3);
    g3.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges); // clean
    g3.open_or_focus(b3, 2, 10, &vfs, &diffs, &merges); // clean
    g3.open_or_focus(b2, 3, 10, &vfs, &diffs, &merges); // dirty
    g3.open_or_focus_diff(d2, 4, 10, &vfs, &diffs, &merges); // dirty diff
    g3.open_or_focus_diff(d1, 5, 10, &vfs, &diffs, &merges); // clean diff
    g3.open_or_focus_merge(m1, 6, 10, &vfs, &diffs, &merges); // unresolved merge
    assert_eq!(g3.active_tab().unwrap().merge_id(), Some(m1));
    g3.active_index = 2; // b2 (dirty)
    let closed_unmod = g3.close_unmodified(&vfs, &diffs, &merges);
    assert_eq!(closed_unmod.len(), 3);
    assert!(g3.tabs.iter().any(|t| t.kind == TabKind::Merge(m1)));
    assert_eq!(g3.active_tab().unwrap().kind, TabKind::Buffer(b2));
    assert_eq!(g3.active_index, 0);

    // close_unmodified when active tab IS closed clamps active_index
    g3.open_or_focus(b4, 7, 10, &vfs, &diffs, &merges); // clean, now active at end
    let _ = g3.close_unmodified(&vfs, &diffs, &merges);
    assert_eq!(g3.active_index, 2);

    // close_others keeps only target tab
    let mut g4 = TabGroup::new(4);
    g4.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);
    g4.open_or_focus(b2, 2, 10, &vfs, &diffs, &merges);
    g4.open_or_focus(b3, 3, 10, &vfs, &diffs, &merges);
    assert!(g4.close_others(99).is_empty());
    let closed_others = g4.close_others(2);
    assert_eq!(
        closed_others,
        vec![TabKind::Buffer(b1), TabKind::Buffer(b2)]
    );
    assert_eq!(g4.tabs.len(), 1);
    assert_eq!(g4.active_tab().unwrap().kind, TabKind::Buffer(b3));

    // move_tab reorders tabs and tracks active tab
    let mut g5 = TabGroup::new(5);
    g5.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);
    g5.open_or_focus(b2, 2, 10, &vfs, &diffs, &merges);
    g5.open_or_focus(b3, 3, 10, &vfs, &diffs, &merges);
    g5.open_or_focus(b4, 4, 10, &vfs, &diffs, &merges); // active at 3
    g5.move_tab(3, 0);
    assert_eq!(g5.tabs[0].kind, TabKind::Buffer(b4));
    assert_eq!(g5.tabs[1].kind, TabKind::Buffer(b1));
    assert_eq!(g5.active_index, 0);
}

#[test]
fn split_node_operations_cover_all_tree_shapes() {
    let mut vfs = WorkspaceVfs::default();
    let b1 = vfs.new_untitled("a.rs", "a");
    let b2 = vfs.new_untitled("b.rs", "b");
    let diffs = HashMap::new();
    let merges = HashMap::new();
    let d1 = DiffTabId(42);
    let m1 = MergeTabId(7);

    let mut g1 = TabGroup::new(1);
    g1.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);
    g1.open_or_focus(b2, 2, 10, &vfs, &diffs, &merges);
    let mut root = SplitNode::Leaf(g1);

    // Leaf no-ops
    assert!(!root.unsplit_group(1));
    root.set_branch_ratio(&[], 0.3);
    assert!(!root.split_group(999, 2, true));
    assert!(root.find_group(999).is_none());
    assert!(root.find_group_mut(999).is_none());

    // Split horizontal (duplicates active b2 into group 2)
    assert!(root.split_group(1, 2, true));
    assert!(root.find_group(1).is_some());
    assert!(root.find_group(2).is_some());
    assert_eq!(root.find_group(1).unwrap().tabs.len(), 2);
    assert_eq!(root.find_group(2).unwrap().tabs.len(), 1);

    // Split group 2 vertically (nested branch on right)
    assert!(root.split_group(2, 3, false));
    let mut ids = Vec::new();
    root.group_ids(&mut ids);
    assert_eq!(ids, vec![1, 2, 3]);

    // Put diff & merge tabs in group 3 and verify lookups
    root.find_group_mut(3)
        .unwrap()
        .open_or_focus_diff(d1, 5, 10, &vfs, &diffs, &merges);
    root.find_group_mut(3)
        .unwrap()
        .open_or_focus_merge(m1, 6, 10, &vfs, &diffs, &merges);
    assert!(root.contains_diff_tab(d1));
    assert_eq!(root.find_group_with_diff(d1), Some(3));
    assert!(!root.contains_diff_tab(DiffTabId(999)));
    assert_eq!(root.find_group_with_diff(DiffTabId(999)), None);
    assert!(root.contains_merge_tab(m1));
    assert_eq!(root.find_group_with_merge(m1), Some(3));
    assert!(!root.contains_merge_tab(MergeTabId(999)));
    assert_eq!(root.find_group_with_merge(MergeTabId(999)), None);
    assert!(root.contains_buffer(b1));
    assert!(root.contains_buffer(b2));
    assert_eq!(root.count_tabs_for_buffer(b1), 1);
    assert_eq!(root.count_tabs_for_buffer(b2), 3); // duplicated into groups 2 and 3
    assert!(!root.contains_buffer(BufferId(999)));

    // set_branch_ratio across root, left, right, and clamping
    root.set_branch_ratio(&[], 0.05); // clamps to 0.15
    root.set_branch_ratio(&[true], 0.99); // clamps to 0.85
    root.set_branch_ratio(&[false], 0.5); // hits Leaf -> no-op
    if let SplitNode::Branch {
        horizontal,
        ratio,
        right,
        ..
    } = &root
    {
        assert!(*horizontal);
        assert!((*ratio - 0.15).abs() < 1e-5);
        if let SplitNode::Branch { ratio: r2, .. } = right.as_ref() {
            assert!((*r2 - 0.85).abs() < 1e-5);
        } else {
            panic!("Expected nested branch on right");
        }
    } else {
        panic!("Expected root branch");
    }

    // Unsplit nested right leaf (group 3), then unsplit left leaf (group 1)
    let mut cloned = root.clone();
    assert!(cloned.unsplit_group(3));
    assert!(cloned.find_group(3).is_none());
    assert!(cloned.unsplit_group(1));
    assert!(matches!(cloned, SplitNode::Leaf(ref g) if g.id == 2));

    // Unsplit right direct leaf (group 2 after unsplitting 3)
    let mut cloned2 = root.clone();
    assert!(cloned2.unsplit_group(3));
    assert!(cloned2.unsplit_group(2));
    assert!(matches!(cloned2, SplitNode::Leaf(ref g) if g.id == 1));
}

#[test]
fn tab_group_merge_refocus_lru_edges_close_unmodified_and_move_tab_guards() {
    let mut vfs = WorkspaceVfs::default();
    let b1 = vfs.new_untitled("clean.rs", "fn clean() {}");
    let b2 = vfs.new_untitled("dirty1.rs", "fn d1() {}");
    let b3 = vfs.new_untitled("dirty2.rs", "fn d2() {}");
    if let Some(buf) = vfs.get_mut(b2) {
        buf.version += 1;
    }
    if let Some(buf) = vfs.get_mut(b3) {
        buf.version += 1;
    }
    let diffs = HashMap::new();
    let mut merges = HashMap::new();
    let m_unresolved = MergeTabId(1);
    let m_clean = MergeTabId(2);
    merges.insert(
        m_unresolved,
        MergeTabState::new(
            "unresolved.rs".into(),
            crag_vcs::ThreeWayDocument::from_three_blobs("a\n", "ours\n", "theirs\n"),
            None,
        ),
    );
    merges.insert(
        m_clean,
        MergeTabState::new(
            "resolved.rs".into(),
            crag_vcs::ThreeWayDocument::from_three_blobs("same\n", "same\n", "same\n"),
            None,
        ),
    );
    assert_eq!(merges[&m_clean].unresolved_count(), 0);
    assert!(!merges[&m_clean].is_dirty());

    // 1. open_or_focus_merge refocuses existing merge tab and updates last_used_tick
    let mut g = TabGroup::new(10);
    g.open_or_focus(b2, 1, 10, &vfs, &diffs, &merges);
    g.open_or_focus_merge(m_unresolved, 2, 10, &vfs, &diffs, &merges);
    g.open_or_focus(b3, 3, 10, &vfs, &diffs, &merges);
    assert_eq!(g.active_index, 2);
    g.open_or_focus_merge(m_unresolved, 9, 10, &vfs, &diffs, &merges);
    assert_eq!(g.active_index, 1);
    assert_eq!(g.tabs[1].last_used_tick, 9);

    // 2. enforce_tab_limit when all tabs are dirty/unresolved breaks without evicting
    g.enforce_tab_limit(1, &vfs, &diffs, &merges);
    assert_eq!(g.tabs.len(), 3);

    // 3. enforce_tab_limit evicts clean resolved merge tab located AFTER active_index
    g.open_or_focus_merge(m_clean, 4, 10, &vfs, &diffs, &merges);
    g.active_index = 0; // active is before m_clean (index 3)
    g.enforce_tab_limit(3, &vfs, &diffs, &merges);
    assert_eq!(g.tabs.len(), 3);
    assert!(!g.tabs.iter().any(|t| t.kind == TabKind::Merge(m_clean)));
    assert_eq!(g.active_index, 0);

    // 4. close_unmodified when active clean tab at index 0 is removed while 2 dirty tabs remain
    let mut g2 = TabGroup::new(11);
    g2.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges); // clean at idx 0
    g2.open_or_focus(b2, 2, 10, &vfs, &diffs, &merges); // dirty at idx 1
    g2.open_or_focus(b3, 3, 10, &vfs, &diffs, &merges); // dirty at idx 2
    g2.active_index = 0;
    let closed = g2.close_unmodified(&vfs, &diffs, &merges);
    assert_eq!(closed, vec![TabKind::Buffer(b1)]);
    assert_eq!(g2.tabs.len(), 2);
    assert_eq!(g2.active_index, 0);

    // 5. move_tab boundary guards: single-tab, out-of-bounds, same index, and out-of-range active_index
    let mut single = TabGroup::new(12);
    single.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);
    single.move_tab(0, 0);
    assert_eq!(single.tabs.len(), 1);

    g2.move_tab(99, 0);
    g2.move_tab(1, 1);
    g2.move_tab(1, 99); // clamped_to == 1 == from
    assert_eq!(g2.tabs[0].kind, TabKind::Buffer(b2));
    assert_eq!(g2.tabs[1].kind, TabKind::Buffer(b3));

    g2.active_index = 99; // active_tab() is None
    g2.move_tab(0, 1);
    assert_eq!(g2.tabs[0].kind, TabKind::Buffer(b3));
    assert_eq!(g2.tabs[1].kind, TabKind::Buffer(b2));
}

#[test]
fn open_or_focus_item_scroll_math_and_close_shortcut_helper() {
    let mut vfs = WorkspaceVfs::default();
    let b1 = vfs.new_untitled("alpha.rs", "fn a() {}");
    let diffs = HashMap::new();
    let merges = HashMap::new();
    let mut g = TabGroup::new(7);

    g.open_or_focus_item(TabKind::Buffer(b1), 1, 10, &vfs, &diffs, &merges);
    assert_eq!(g.tabs.len(), 1);
    assert_eq!(g.active_index, 0);
    g.open_or_focus_item(TabKind::Buffer(b1), 9, 10, &vfs, &diffs, &merges);
    assert_eq!(g.tabs.len(), 1);
    assert_eq!(g.tabs[0].last_used_tick, 9);

    // Tab strip scroll-into-view math
    assert!((compute_tab_strip_scroll_offset(0.0, 120.0, 600.0, 300.0, 0.0) - 0.0).abs() < 0.01);
    assert!(
        (compute_tab_strip_scroll_offset(420.0, 560.0, 600.0, 300.0, 0.0) - 260.0).abs() < 0.01
    );
    assert!(
        (compute_tab_strip_scroll_offset(40.0, 160.0, 600.0, 300.0, 260.0) - 40.0).abs() < 0.01
    );
    assert!((compute_tab_strip_scroll_offset(0.0, 120.0, 200.0, 300.0, 50.0) - 0.0).abs() < 0.01);

    // Keymap-aware CloseTab shortcut helper
    assert_eq!(close_tab_shortcut_label(None), "");
    let std_km =
        crag_core::KeymapRegistry::from_preset(crag_core::KeymapPreset::Standard, &HashMap::new());
    assert_eq!(
        close_tab_shortcut_label(Some(&std_km)),
        std_km.shortcut_label(crag_core::ActionId::CloseTab)
    );
}
