use super::{
    click_evs, collect_small_square_rects_with_fill, collect_texts, find_exact, find_text,
    has_rect_fill, key_ev, make_ctx, raw, render_ctx, test_keymap, test_pal,
};
use crate::popups::diff_and_merge::two_way_model::{
    DiffFileSeries, DiffPaneSpec, DiffTabOutput, DiffTabSpec, DiffTabState,
};
use crag_core::AppConfig;
use crag_syntax::LanguageId;
use crag_vcs::DiffIgnoreMode;
use egui::{Event, Key, Modifiers, Pos2, Rect};
use std::fmt::Write as _;
use std::path::PathBuf;

#[test]
fn diff_tab_save_collectors_folds_refresh_and_shortcut_edge_cases() {
    let mut left = String::from("head_a\n");
    let mut right = String::from("head_b\n");
    for i in 1..=14 {
        let _ = writeln!(left, "same_line_{i:02}");
        let _ = writeln!(right, "same_line_{i:02}");
    }
    left.push_str("tail_a\n");
    right.push_str("tail_b\n");

    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "Collectors".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "left.rs".into(),
            text: &left,
            editable: true,
        },
        right: DiffPaneSpec {
            label: "right.rs".into(),
            text: &right,
            editable: true,
        },
        target_right_path: Some(PathBuf::from("right.rs")),
    });
    st.target_left_path = Some(PathBuf::from("left.rs"));

    // Clean state: no pending saves, all editable saves returns both sides
    assert!(st.collect_pending_saves().is_empty());
    assert_eq!(st.collect_all_editable_saves().len(), 2);

    // Dirty left only -> collect_pending_saves & collect_all_editable_saves return left only
    st.left_buf
        .replace_all_text("left_modified\n", &mut st.left_view.carets);
    let pending_l = st.collect_pending_saves();
    assert_eq!(pending_l.len(), 1);
    assert_eq!(pending_l[0].0, PathBuf::from("left.rs"));
    assert_eq!(st.collect_all_editable_saves().len(), 1);

    // Dirty right too -> collect_pending_saves returns both
    st.right_buf
        .replace_all_text("right_modified\n", &mut st.right_view.carets);
    assert_eq!(st.collect_pending_saves().len(), 2);

    // Mark saved -> test non-editable left / non-editable right / missing paths in collect_all_editable_saves
    st.mark_saved();
    assert!(st.collect_pending_saves().is_empty());
    st.left_editable = false;
    let saves_r_only = st.collect_all_editable_saves();
    assert_eq!(saves_r_only.len(), 1);
    assert_eq!(saves_r_only[0].0, PathBuf::from("right.rs"));

    st.left_editable = true;
    st.right_editable = false;
    let saves_l_only = st.collect_all_editable_saves();
    assert_eq!(saves_l_only.len(), 1);
    assert_eq!(saves_l_only[0].0, PathBuf::from("left.rs"));

    st.target_left_path = None;
    st.target_right_path = None;
    assert!(st.collect_all_editable_saves().is_empty());

    // Sync paired unchanged folds in all 4 transitions (left expand/re-collapse, right expand/re-collapse)
    st.left_buf
        .replace_all_text(&left, &mut st.left_view.carets);
    st.right_buf
        .replace_all_text(&right, &mut st.right_view.carets);
    st.mark_saved();
    st.collapse_unchanged = true;
    st.recompute_diff_and_folds();
    let &(ls, rs) = st
        .unchanged_fold_pairs
        .first()
        .expect("unchanged fold pair");

    // 1) Left expands -> right expands
    let (pl, pr) = (
        st.left_view.collapsed_folds.clone(),
        st.right_view.collapsed_folds.clone(),
    );
    st.left_view.collapsed_folds.remove(&ls);
    st.sync_paired_unchanged_folds(&pl, &pr);
    assert!(!st.right_view.collapsed_folds.contains(&rs));

    // 2) Left re-collapses -> right re-collapses
    let (pl, pr) = (
        st.left_view.collapsed_folds.clone(),
        st.right_view.collapsed_folds.clone(),
    );
    st.left_view.collapsed_folds.insert(ls);
    st.sync_paired_unchanged_folds(&pl, &pr);
    assert!(st.right_view.collapsed_folds.contains(&rs));

    // 3) Right expands -> left expands
    let (pl, pr) = (
        st.left_view.collapsed_folds.clone(),
        st.right_view.collapsed_folds.clone(),
    );
    st.right_view.collapsed_folds.remove(&rs);
    st.sync_paired_unchanged_folds(&pl, &pr);
    assert!(!st.left_view.collapsed_folds.contains(&ls));

    // 4) Right re-collapses -> left re-collapses
    let (pl, pr) = (
        st.left_view.collapsed_folds.clone(),
        st.right_view.collapsed_folds.clone(),
    );
    st.right_view.collapsed_folds.insert(rs);
    st.sync_paired_unchanged_folds(&pl, &pr);
    assert!(st.left_view.collapsed_folds.contains(&ls));

    // refresh_if_clean while scrolled does NOT reset pending_scroll_to_first_hunk to true
    st.left_view.scroll_y = 60.0;
    st.pending_scroll_to_first_hunk = false;
    st.refresh_if_clean(DiffTabSpec {
        dedup_key: None,
        tab_title: "Refreshed Scrolled".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "a\nb\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "a\nc\n",
            editable: false,
        },
        target_right_path: None,
    });
    assert!(!st.pending_scroll_to_first_hunk);

    // Single-file nav_series + no source targets: F4 and Alt+Shift+{ArrowRight,A} stay no-ops
    st.nav_series = Some(DiffFileSeries::Commit {
        oid: "deadbeef".into(),
        rel_paths: vec!["only.rs".into()],
        index: 0,
    });
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();
    let alt_shift = Modifiers {
        alt: true,
        shift: true,
        ..Modifiers::NONE
    };
    let mut out = DiffTabOutput::default();
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(
            vec![
                key_ev(Key::F4, Modifiers::NONE),
                key_ev(Key::ArrowRight, alt_shift),
            ],
            1200.0,
            700.0,
        ),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(302, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(out.jump_to_source.is_none());
    assert!(out.step_series.is_none());

    // Alt+Shift+A exercises non-arrow key branch inside Alt+Shift modifier block
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(vec![key_ev(Key::A, alt_shift)], 1200.0, 700.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(302, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(out.step_series.is_none());
}

#[test]
fn diff_tab_toolbar_hover_series_settings_soft_wrap_and_channel_stage() {
    let mut left = String::from("top_old\n");
    let mut right = String::from("top_new\n");
    for i in 1..=80 {
        let _ = writeln!(left, "padding_line_{i:03}");
        let _ = writeln!(right, "padding_line_{i:03}");
    }
    left.push_str("bottom_old\n");
    right.push_str("bottom_new\n");

    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "Full Coverage Diff".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "left.rs".into(),
            text: &left,
            editable: true,
        },
        right: DiffPaneSpec {
            label: "right.rs".into(),
            text: &right,
            editable: true,
        },
        target_right_path: Some(PathBuf::from("right.rs")),
    });
    st.target_left_path = Some(PathBuf::from("left.rs"));
    st.active_pane_right = false;
    st.nav_series = Some(DiffFileSeries::WorkingTree {
        paths: vec![PathBuf::from("a.rs"), PathBuf::from("b.rs")],
        index: 0,
    });

    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();

    let run = |events: Vec<Event>,
               w: f32,
               h: f32,
               s: &mut DiffTabState|
     -> (egui::FullOutput, DiffTabOutput) {
        let mut out = DiffTabOutput::default();
        let full = crate::test_support::discard_textures(ctx.run_ui(raw(events, w, h), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = s.show_in_tab(ui, &render_ctx(303, 1, true, &cfg, test_keymap(), &pal));
            });
        }));
        (full, out)
    };

    // Settle (hunk 0 visible, hunk 1 at line 81 culled offscreen)
    let _ = run(vec![], 1280.0, 700.0, &mut st);
    let (f0, _) = run(vec![], 1280.0, 700.0, &mut st);

    // Hover "Ignore:" dropdown while closed
    let ig_pos = find_text(&f0, "Ignore:").expect("Ignore dropdown");
    let _ = run(vec![Event::PointerMoved(ig_pos)], 1280.0, 700.0, &mut st);

    // Click Prev/Next file series buttons surrounding the "1/2" counter
    let ratio_rect = {
        let mut list = Vec::new();
        collect_texts(&f0.shapes, &mut list);
        list.into_iter()
            .find(|(t, _)| t == "1/2")
            .map(|(_, r)| r)
            .expect("1/2 series counter")
    };
    let prev_file_pos = Pos2::new(ratio_rect.min.x - 14.0, ratio_rect.center().y);
    let next_file_pos = Pos2::new(ratio_rect.max.x + 14.0, ratio_rect.center().y);
    let (_, out_prev) = run(click_evs(prev_file_pos), 1280.0, 700.0, &mut st);
    assert_eq!(out_prev.step_series, Some(-1));
    let (_, out_next) = run(click_evs(next_file_pos), 1280.0, 700.0, &mut st);
    assert_eq!(out_next.step_series, Some(1));

    // Click inside right pane to focus right pane (`r_ev.clicked_focus`)
    let (_, out_rclick) = run(click_evs(Pos2::new(960.0, 260.0)), 1280.0, 700.0, &mut st);
    assert!(out_rclick.clicked_focus);
    assert!(st.active_pane_right);

    // Open Settings Gear dropdown cleanly and toggle Synchronize Scrolling + Disable Editing (on & off)
    let hl_rect = {
        let mut list = Vec::new();
        collect_texts(&f0.shapes, &mut list);
        list.into_iter()
            .find(|(t, _)| t.contains("Highlight:"))
            .map(|(_, r)| r)
            .expect("Highlight dropdown")
    };
    let mut gear_pos = None;
    let mut x = hl_rect.max.x + 90.0;
    while x < hl_rect.max.x + 220.0 {
        let probe = Pos2::new(x, hl_rect.center().y);
        let _ = run(click_evs(probe), 1280.0, 700.0, &mut st);
        let (fm, _) = run(vec![], 1280.0, 700.0, &mut st);
        if let Some(sync_pos) = find_exact(&fm, "Synchronize Scrolling") {
            gear_pos = Some(probe);
            // Menu is open right now -> click Synchronize Scrolling directly
            let _ = run(click_evs(sync_pos), 1280.0, 700.0, &mut st);
            break;
        }
        x += 10.0;
    }
    let gear_pos = gear_pos.expect("Settings Gear button");
    assert!(!st.sync_scroll, "Synchronize Scrolling should toggle off");

    // Render side-by-side frame with sync_scroll == false
    let _ = run(vec![], 1280.0, 700.0, &mut st);

    // Reopen gear menu -> Disable Editing ON, then reopen -> Disable Editing OFF
    for expected in [true, false] {
        let _ = run(click_evs(gear_pos), 1280.0, 700.0, &mut st);
        let (fm, _) = run(vec![], 1280.0, 700.0, &mut st);
        let dis_pos = find_exact(&fm, "Disable Editing").expect("Disable Editing menu row");
        let _ = run(click_evs(dis_pos), 1280.0, 700.0, &mut st);
        assert_eq!(st.disable_editing, expected);
        let _ = run(vec![], 1280.0, 700.0, &mut st);
    }

    // Side-by-side with soft_wrap == true (normal buffers -> display_line_indices Some,
    // then is_large_file = true -> display_line_indices None fallback closure)
    st.view_overrides.soft_wrap = Some(true);
    let _ = run(vec![], 1280.0, 700.0, &mut st);
    assert!(st.left_view.display_line_indices().is_some());
    assert!(st.right_view.display_line_indices().is_some());
    st.left_buf.is_large_file = true;
    st.right_buf.is_large_file = true;
    let _ = run(vec![], 1280.0, 700.0, &mut st);
    assert!(st.left_view.display_line_indices().is_none());
    assert!(st.right_view.display_line_indices().is_none());
    st.left_buf.is_large_file = false;
    st.right_buf.is_large_file = false;
    st.view_overrides.soft_wrap = None;

    // Left-only editable side-by-side layout centers the `<<` channel button
    st.left_editable = true;
    st.right_editable = false;
    let _ = run(vec![], 1280.0, 700.0, &mut st);

    // Working-tree Git diff: hover & click center-channel `+` (stage) and `-` (unstage),
    // compact toolbar "Unstage" button, and swap_sides() clears working-tree state
    let target = PathBuf::from("/repo/src/mod.rs");
    let mut git_tab = DiffTabState::new(DiffTabSpec {
        dedup_key: Some("git_head:/repo/src/mod.rs".into()),
        tab_title: "Diff: mod.rs".into(),
        tooltip: "HEAD vs Working".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "a\nold_val\nc\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "src/mod.rs".into(),
            text: "a\nnew_val\nc\n",
            editable: true,
        },
        target_right_path: Some(target.clone()),
    });
    git_tab.is_working_tree_git_diff = true;
    let hunk_id = git_tab.cached_diff.hunks[git_tab.cached_diff.changed_indices[0]].id;

    let _ = run(vec![], 1280.0, 700.0, &mut git_tab);
    let (fg1, _) = run(vec![], 1280.0, 700.0, &mut git_tab);
    let stage_sq: Vec<Rect> = collect_small_square_rects_with_fill(&fg1.shapes, pal.vcs_added)
        .into_iter()
        .filter(|r| r.center().x > 580.0 && r.center().x < 700.0 && r.center().y > 50.0)
        .collect();
    assert!(
        !stage_sq.is_empty(),
        "expected center-channel + stage button"
    );
    let stg_pos = stage_sq[0].center();
    let _ = run(
        vec![Event::PointerMoved(stg_pos)],
        1280.0,
        700.0,
        &mut git_tab,
    );
    let ch_expected_sel = {
        let h_idx = git_tab.cached_diff.changed_indices[0];
        crag_vcs::HunkSelection::from_diff_hunk(
            &git_tab.left_buf.text(),
            &git_tab.right_buf.text(),
            &git_tab.cached_diff.hunks[h_idx],
        )
    };
    let (_, out_ch_stage) = run(click_evs(stg_pos), 1280.0, 700.0, &mut git_tab);
    assert_eq!(
        out_ch_stage.stage_hunk,
        Some((target.clone(), ch_expected_sel.clone()))
    );

    // Mark staged -> compact toolbar shows "Unstage", center channel shows `-` (`pal.ok_green`)
    git_tab.staged_hunk_ids.insert(hunk_id);
    let (fg_compact, _) = run(
        vec![Event::PointerMoved(Pos2::ZERO)],
        800.0,
        600.0,
        &mut git_tab,
    );
    assert!(find_exact(&fg_compact, "Unstage").is_some());

    let (fg2, _) = run(
        vec![Event::PointerMoved(Pos2::ZERO)],
        1280.0,
        700.0,
        &mut git_tab,
    );
    let unstage_sq: Vec<Rect> = collect_small_square_rects_with_fill(&fg2.shapes, pal.ok_green)
        .into_iter()
        .filter(|r| r.center().x > 580.0 && r.center().x < 700.0 && r.center().y > 50.0)
        .collect();
    assert!(
        !unstage_sq.is_empty(),
        "expected center-channel - unstage button"
    );
    let unstg_pos = unstage_sq[0].center();
    let _ = run(
        vec![Event::PointerMoved(unstg_pos)],
        1280.0,
        700.0,
        &mut git_tab,
    );
    let (_, out_ch_unstage) = run(click_evs(unstg_pos), 1280.0, 700.0, &mut git_tab);
    assert_eq!(out_ch_unstage.unstage_hunk, Some((target, ch_expected_sel)));

    // Swapping sides clears working-tree git diff flag and staged_hunk_ids cleanly
    git_tab.swap_sides();
    assert!(git_tab.target_right_path.is_none());
    assert!(!git_tab.is_working_tree_git_diff);
    assert!(git_tab.staged_hunk_ids.is_empty());
    let _ = run(vec![], 1280.0, 700.0, &mut git_tab);
}

#[test]
fn swap_sides_clears_working_tree_git_diff_and_restores_cleanly_on_swap_back() {
    let target = PathBuf::from("/repo/src/swap.rs");
    let mut tab = DiffTabState::new(DiffTabSpec {
        dedup_key: Some("git_head:/repo/src/swap.rs".into()),
        tab_title: "Diff: swap.rs".into(),
        tooltip: "HEAD vs Working".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "a\nold_line\nc\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "src/swap.rs".into(),
            text: "a\nnew_line\nc\n",
            editable: true,
        },
        target_right_path: Some(target.clone()),
    });
    tab.is_working_tree_git_diff = true;
    let hunk_id = tab.cached_diff.hunks[tab.cached_diff.changed_indices[0]].id;
    tab.staged_hunk_ids.insert(hunk_id);

    // 1. Swapping sides disables working-tree Git diff and clears stale staged_hunk_ids
    tab.swap_sides();
    assert!(!tab.is_working_tree_git_diff);
    assert!(tab.staged_hunk_ids.is_empty());
    assert!(tab.target_right_path.is_none());
    assert_eq!(tab.target_left_path.as_ref(), Some(&target));

    // Toolbar must NOT show Stage/Unstage/Revert buttons while swapped
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();
    let f_swapped =
        crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 700.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = tab.show_in_tab(ui, &render_ctx(501, 1, true, &cfg, test_keymap(), &pal));
            });
        }));
    assert!(find_exact(&f_swapped, "Stage Hunk").is_none());
    assert!(find_exact(&f_swapped, "Unstage Hunk").is_none());
    assert!(find_exact(&f_swapped, "Revert Hunk").is_none());

    // 2. Swapping back without edits restores is_working_tree_git_diff and staged_hunk_ids
    tab.swap_sides();
    assert!(tab.is_working_tree_git_diff);
    assert!(tab.staged_hunk_ids.contains(&hunk_id));
    assert_eq!(tab.target_right_path.as_ref(), Some(&target));
    let f_restored =
        crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 700.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = tab.show_in_tab(ui, &render_ctx(501, 1, true, &cfg, test_keymap(), &pal));
            });
        }));
    assert!(find_exact(&f_restored, "Unstage Hunk").is_some());

    // 3. Swapping, editing the working buffer (now on the left), and swapping back
    // restores working-tree mode while dropping stale staged_hunk_ids
    tab.swap_sides();
    assert!(!tab.is_working_tree_git_diff);
    tab.left_buf
        .replace_all_text("a\nedited_while_swapped\nc\n", &mut tab.left_view.carets);
    tab.swap_sides();
    assert!(tab.is_working_tree_git_diff);
    assert!(
        tab.staged_hunk_ids.is_empty(),
        "staged_hunk_ids must not retain stale IDs after buffer edits while swapped"
    );

    // 4. refresh_if_clean while swapped clears any stashed working-tree state
    tab.mark_saved();
    tab.swap_sides();
    assert!(tab.stashed_working_tree_git_diff.is_some());
    tab.refresh_if_clean(DiffTabSpec {
        dedup_key: None,
        tab_title: "Non-Git".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "A".into(),
            text: "x\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "B".into(),
            text: "y\n",
            editable: false,
        },
        target_right_path: None,
    });
    assert!(tab.stashed_working_tree_git_diff.is_none());
    tab.swap_sides();
    assert!(!tab.is_working_tree_git_diff);
}

#[test]
fn toolbar_highlight_and_ignore_change_updates_overlays_same_frame() {
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();

    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "Overlay Sync".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "let x = 1;\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "let   x = 1;\n",
            editable: false,
        },
        target_right_path: None,
    });

    // Initial render paints modification background
    let f0 = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 700.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = st.show_in_tab(ui, &render_ctx(601, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
    assert!(has_rect_fill(&f0.shapes, pal.diff_mod_bg));

    // Open Ignore dropdown and select "Ignore whitespaces" -> same frame clears diff_mod_bg!
    let ig_pos = find_text(&f0, "Ignore:").expect("Ignore dropdown");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(click_evs(ig_pos), 1280.0, 700.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = st.show_in_tab(ui, &render_ctx(601, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    let f_dd =
        crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 700.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = st.show_in_tab(ui, &render_ctx(601, 1, true, &cfg, test_keymap(), &pal));
            });
        }));
    let opt = find_exact(&f_dd, DiffIgnoreMode::IgnoreWhitespaces.label())
        .expect("Ignore whitespaces option");
    let f_after = crate::test_support::discard_textures(ctx.run_ui(
        raw(click_evs(opt), 1280.0, 700.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = st.show_in_tab(ui, &render_ctx(601, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert_eq!(st.diff_opts.ignore, DiffIgnoreMode::IgnoreWhitespaces);
    assert!(
        !has_rect_fill(&f_after.shapes, pal.diff_mod_bg),
        "overlays must refresh in the same frame when toolbar changes diff_opts"
    );
}

#[test]
fn unified_mode_virtualizes_large_diff_and_scrolls_to_deep_hunk() {
    let mut left = String::new();
    let mut right = String::new();
    for i in 0..800 {
        let _ = writeln!(left, "line_{i:04}_common_content");
        if i == 650 {
            let _ = writeln!(right, "line_{i:04}_CHANGED_DEEP_HUNK");
        } else {
            let _ = writeln!(right, "line_{i:04}_common_content");
        }
    }

    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "Large Unified".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "Old".into(),
            text: &left,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "New".into(),
            text: &right,
            editable: false,
        },
        target_right_path: None,
    });
    st.unified_mode = true;

    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();

    // Auto-scrolls directly to deep hunk at line 650 and only paints visible rows (virtualized!)
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1200.0, 500.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = st.show_in_tab(ui, &render_ctx(701, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
    let f2 = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1200.0, 500.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = st.show_in_tab(ui, &render_ctx(701, 1, true, &cfg, test_keymap(), &pal));
        });
    }));

    assert!(
        find_text(&f2, "CHANGED_DEEP_HUNK").is_some(),
        "virtualized unified mode must jump to and render deep hunk"
    );
    let mut painted = Vec::new();
    collect_texts(&f2.shapes, &mut painted);
    let code_lines_painted = painted
        .iter()
        .filter(|(t, _)| t.starts_with("line_"))
        .count();
    assert!(
        code_lines_painted < 120,
        "virtualized unified mode should only paint visible viewport rows, painted {code_lines_painted}"
    );
}

#[test]
fn two_way_shebang_detection_falls_back_to_left_when_right_empty() {
    let tab = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "deploy".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "#!/usr/bin/env python3\nprint('deleted')\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "Working".into(),
            text: "",
            editable: true,
        },
        target_right_path: Some(PathBuf::from("bin/deploy")),
    });
    assert_eq!(tab.detect_language(), LanguageId::Python);
}
