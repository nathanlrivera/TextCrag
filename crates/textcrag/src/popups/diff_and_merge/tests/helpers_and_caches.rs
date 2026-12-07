use super::{make_ctx, raw, test_keymap, test_pal};
use crate::popups::diff_and_merge::three_way_model::{
    MergeOverlayCache, MergeOverlayColors, MergeTabState,
};
use crate::popups::diff_and_merge::two_way_model::{
    line_f_to_vis_row_f, line_to_vis_row, map_scroll_across_diff, map_scroll_across_diff_map,
    replace_single_line_in_buf, vis_row_to_line_f, DiffFileSeries, DiffOverlayCache,
    DiffOverlayColors, DiffOverlayKey, DiffPaneSpec, DiffTabSpec, DiffTabState, DiffViewOverrides,
    PaneVisibleLinesCache, UnifiedRowCache, UnifiedRowKind, UnifiedWrapCache, VisibleLineMap,
};
use crate::theme::ThemePalette;
use crate::widgets::editor_viewport::EditorViewState;
use crag_core::{AppConfig, BufferId, TextBuffer, ThemeKind};
use crag_syntax::{FoldKind, FoldRegion};
use crag_vcs::{compute_diff, DiffHighlightMode, MergeResolution, ThreeWayDocument};
use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

#[test]
fn diff_helpers_series_overrides_scroll_mapping_and_line_replace() {
    let wt = DiffFileSeries::WorkingTree {
        paths: vec![PathBuf::from("a.rs"), PathBuf::from("b.rs")],
        index: 1,
    };
    assert_eq!(wt.len(), 2);
    assert!(!wt.is_empty());
    assert_eq!(wt.index(), 1);

    let cm = DiffFileSeries::Commit {
        oid: "abc".into(),
        rel_paths: vec![],
        index: 0,
    };
    assert_eq!(cm.len(), 0);
    assert!(cm.is_empty());
    assert_eq!(cm.index(), 0);

    let cfg = AppConfig::default();
    let ov = DiffViewOverrides {
        show_whitespaces: Some(true),
        show_line_numbers: Some(false),
        show_indent_guides: Some(false),
        soft_wrap: Some(true),
    };
    let applied = ov.apply_to(&cfg);
    assert!(applied.show_whitespaces);
    assert!(!applied.show_line_numbers);
    assert!(!applied.show_indent_guides);
    assert!(applied.soft_wrap);

    // Visible row mapping helpers
    assert_eq!(vis_row_to_line_f(&[], 1.0), 0.0);
    assert_eq!(line_f_to_vis_row_f(&[], 1.0), 0.0);
    let vis = vec![0usize, 1, 5, 6];
    assert_eq!(line_to_vis_row(&vis, 5), 2);
    assert_eq!(line_to_vis_row(&vis, 3), 2);
    assert!((vis_row_to_line_f(&vis, 1.5) - 3.0).abs() < 0.01);
    assert_eq!(line_f_to_vis_row_f(&vis, 0.0), 0.0);
    assert!((line_f_to_vis_row_f(&vis, 3.0) - 1.5).abs() < 0.01);
    assert_eq!(line_f_to_vis_row_f(&vis, 20.0), 4.0);
    assert_eq!(line_f_to_vis_row_f(&[5, 6], 2.0), 0.0);

    // map_scroll_across_diff (both directions + empty/zero line height)
    let diff = compute_diff("a\nb\nc\nd\n", "a\nb1\nb2\nb3\nc\nd\n");
    let lvis: Vec<usize> = (0..4).collect();
    let rvis: Vec<usize> = (0..6).collect();
    assert_eq!(
        map_scroll_across_diff(&diff, 20.0, 0.0, &lvis, &rvis, true),
        20.0
    );
    let mapped_r = map_scroll_across_diff(&diff, 30.0, 20.0, &lvis, &rvis, true);
    assert!(mapped_r >= 20.0);
    let mapped_l = map_scroll_across_diff(&diff, 50.0, 20.0, &rvis, &lvis, false);
    assert!(mapped_l >= 0.0);
    let mapped_past = map_scroll_across_diff(&diff, 400.0, 20.0, &lvis, &rvis, true);
    assert!(mapped_past >= 0.0);

    // replace_single_line_in_buf
    let mut buf = TextBuffer::from_str(BufferId(1), "t.rs", "one\ntwo\n");
    let mut view = EditorViewState::default();
    replace_single_line_in_buf(&mut buf, &mut view, 1, "TWO");
    assert_eq!(buf.text(), "one\nTWO\n");
    let mut empty = TextBuffer::from_str(BufferId(2), "e.rs", "");
    replace_single_line_in_buf(&mut empty, &mut view, 0, "hello");
    assert_eq!(empty.text(), "hello");
}

#[test]
fn syntax_and_diff_caches_reuse_and_invalidate_properly() {
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();

    // 1. DiffTabState per-pane syntax caches
    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "cache.rs".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "left.rs".into(),
            text: "fn left() -> i32 { 1 }\n",
            editable: true,
        },
        right: DiffPaneSpec {
            label: "right.rs".into(),
            text: "fn right() -> i32 { 2 }\n",
            editable: true,
        },
        target_right_path: Some(PathBuf::from("right.rs")),
    });
    assert!(st.left_syntax_cache.is_none());
    assert!(st.right_syntax_cache.is_none());

    let _ = ctx.run(raw(vec![], 1200.0, 700.0), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let _ = st.show_in_tab(ui, 10, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let l_arc1 = Arc::clone(&st.left_syntax_cache.as_ref().unwrap().2);
    let r_arc1 = Arc::clone(&st.right_syntax_cache.as_ref().unwrap().2);

    // Second frame with unchanged buffers reuses exact same Arc allocations
    let _ = ctx.run(raw(vec![], 1200.0, 700.0), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let _ = st.show_in_tab(ui, 10, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    assert!(Arc::ptr_eq(
        &l_arc1,
        &st.left_syntax_cache.as_ref().unwrap().2
    ));
    assert!(Arc::ptr_eq(
        &r_arc1,
        &st.right_syntax_cache.as_ref().unwrap().2
    ));

    // swap_sides swaps cached Arcs without discarding them
    st.swap_sides();
    assert!(Arc::ptr_eq(
        &r_arc1,
        &st.left_syntax_cache.as_ref().unwrap().2
    ));
    assert!(Arc::ptr_eq(
        &l_arc1,
        &st.right_syntax_cache.as_ref().unwrap().2
    ));

    // Editing only right buffer invalidates only right cache
    let prev_left_arc = Arc::clone(&st.left_syntax_cache.as_ref().unwrap().2);
    let prev_right_arc = Arc::clone(&st.right_syntax_cache.as_ref().unwrap().2);
    st.right_buf
        .replace_all_text("fn updated() -> i32 { 3 }\n", &mut st.right_view.carets);
    let _ = ctx.run(raw(vec![], 1200.0, 700.0), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let _ = st.show_in_tab(ui, 10, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    assert!(Arc::ptr_eq(
        &prev_left_arc,
        &st.left_syntax_cache.as_ref().unwrap().2
    ));
    assert!(!Arc::ptr_eq(
        &prev_right_arc,
        &st.right_syntax_cache.as_ref().unwrap().2
    ));

    // refresh_if_clean clears both syntax caches
    st.mark_saved();
    st.refresh_if_clean(DiffTabSpec {
        dedup_key: None,
        tab_title: "fresh.rs".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "l".into(),
            text: "fn a() {}\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "r".into(),
            text: "fn b() {}\n",
            editable: false,
        },
        target_right_path: None,
    });
    assert!(st.left_syntax_cache.is_none());
    assert!(st.right_syntax_cache.is_none());

    // 2. MergeTabState per-pane syntax caches
    let doc = ThreeWayDocument::from_three_blobs("fn a() {}\n", "fn b() {}\n", "fn c() {}\n");
    let mut m3 = MergeTabState::new("src/lib.rs".into(), doc, None);
    assert!(m3.left_syntax_cache.is_none());
    let _ = ctx.run(raw(vec![], 1280.0, 800.0), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let _ = m3.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let m3_l = Arc::clone(&m3.left_syntax_cache.as_ref().unwrap().2);
    let m3_c = Arc::clone(&m3.center_syntax_cache.as_ref().unwrap().2);
    let m3_r = Arc::clone(&m3.right_syntax_cache.as_ref().unwrap().2);
    let _ = ctx.run(raw(vec![], 1280.0, 800.0), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let _ = m3.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    assert!(Arc::ptr_eq(
        &m3_l,
        &m3.left_syntax_cache.as_ref().unwrap().2
    ));
    assert!(Arc::ptr_eq(
        &m3_c,
        &m3.center_syntax_cache.as_ref().unwrap().2
    ));
    assert!(Arc::ptr_eq(
        &m3_r,
        &m3.right_syntax_cache.as_ref().unwrap().2
    ));
    let doc2 = ThreeWayDocument::from_three_blobs("x\n", "y\n", "z\n");
    let m3_other = MergeTabState::new("src/other.rs".into(), doc2, None);
    assert!(m3_other.left_syntax_cache.is_none());
    assert!(m3_other.center_syntax_cache.is_none());
    assert!(m3_other.right_syntax_cache.is_none());
}

#[test]
fn diff_view_overrides_resolve_borrows_when_unchanged_and_applies_when_overridden() {
    let cfg = AppConfig::default();

    // Default overrides borrow cfg with zero clone
    let empty = DiffViewOverrides::default();
    assert!(matches!(empty.resolve(&cfg), Cow::Borrowed(_)));

    // Overrides that match cfg's current values also borrow without cloning
    let matching = DiffViewOverrides {
        show_whitespaces: Some(cfg.show_whitespaces),
        show_line_numbers: Some(cfg.show_line_numbers),
        show_indent_guides: Some(cfg.show_indent_guides),
        soft_wrap: Some(cfg.soft_wrap),
    };
    assert!(matches!(matching.resolve(&cfg), Cow::Borrowed(_)));

    // Differing override clones and updates only the overridden field
    let diff_ov = DiffViewOverrides {
        soft_wrap: Some(!cfg.soft_wrap),
        ..Default::default()
    };
    let resolved = diff_ov.resolve(&cfg);
    assert!(matches!(resolved, Cow::Owned(_)));
    assert_eq!(resolved.soft_wrap, !cfg.soft_wrap);
    assert_eq!(resolved.show_line_numbers, cfg.show_line_numbers);
}

#[test]
fn diff_overlay_cache_reuses_and_invalidates_on_diff_highlight_and_theme_change() {
    let diff = compute_diff("alpha\nbeta\n", "alpha\ngamma\ndelta\n");
    let dark_pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let light_pal = ThemePalette::for_theme(ThemeKind::LimestoneLight, 15.0);

    let mut cache = DiffOverlayCache::default();
    let key1 = DiffOverlayKey {
        diff_version: 1,
        hunks_len: diff.hunks.len(),
        changed_len: diff.changed_indices.len(),
        highlight: DiffHighlightMode::HighlightWords,
        colors: DiffOverlayColors::from_palette(&dark_pal),
    };
    assert!(cache.ensure(&diff, key1), "first ensure must build");
    assert!(!cache.left.line_bgs.is_empty());
    assert!(!cache.right.line_bgs.is_empty());
    assert!(
        !cache.ensure(&diff, key1),
        "second ensure with identical key must hit cache"
    );

    // Changing highlight mode to DoNotHighlight invalidates and clears overlays
    let key_off = DiffOverlayKey {
        highlight: DiffHighlightMode::DoNotHighlight,
        ..key1
    };
    assert!(cache.ensure(&diff, key_off));
    assert!(cache.left.line_bgs.is_empty());
    assert!(cache.right.line_bgs.is_empty());
    assert!(!cache.ensure(&diff, key_off));

    // Changing theme palette invalidates and repopulates with new theme colors
    let key_light = DiffOverlayKey {
        highlight: DiffHighlightMode::HighlightWords,
        colors: DiffOverlayColors::from_palette(&light_pal),
        ..key1
    };
    assert!(cache.ensure(&diff, key_light));
    assert_eq!(cache.left.line_bgs.get(&1), Some(&light_pal.diff_mod_bg));

    // Changing diff_version invalidates cache
    let key_v2 = DiffOverlayKey {
        diff_version: 2,
        ..key_light
    };
    assert!(cache.ensure(&diff, key_v2));
}

#[test]
fn merge_overlay_cache_reuses_and_invalidates_on_resolution_and_theme_change() {
    let mut doc = ThreeWayDocument::from_three_blobs("a\nb\nc\n", "a\nB_L\nc\n", "a\nB_R\nc\n");
    let dark_pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let light_pal = ThemePalette::for_theme(ThemeKind::LimestoneLight, 15.0);
    let dark_cols = MergeOverlayColors::from_palette(&dark_pal);
    let light_cols = MergeOverlayColors::from_palette(&light_pal);

    let mut cache = MergeOverlayCache::default();
    assert!(cache.ensure(&doc.regions, dark_cols));
    assert_eq!(
        cache.center.line_bgs.get(&1),
        Some(&dark_pal.diff_conflict_bg)
    );
    assert!(
        !cache.ensure(&doc.regions, dark_cols),
        "unchanged regions and palette must hit cache"
    );

    // Theme change rebuilds overlays with new colors
    assert!(cache.ensure(&doc.regions, light_cols));
    assert_eq!(
        cache.center.line_bgs.get(&1),
        Some(&light_pal.diff_conflict_bg)
    );

    // Resolving the conflict directly on doc automatically invalidates cache via fingerprint
    let cid = doc
        .regions
        .iter()
        .find(|r| r.kind == crag_vcs::MergeRegionKind::Conflict)
        .unwrap()
        .id;
    assert!(doc.resolve_region(cid, MergeResolution::AcceptedLeft));
    assert!(cache.ensure(&doc.regions, light_cols));
    assert!(cache.center.line_bgs.is_empty());
    assert!(!cache.ensure(&doc.regions, light_cols));
}

#[test]
fn visible_line_map_identity_and_cached_folds_match_row_mapping() {
    let mut view = EditorViewState::default();
    let mut cache = PaneVisibleLinesCache::default();

    // Unfolded pane resolves to zero-allocation Identity map
    let map = cache.resolve(false, 1, 20, &view, &[]);
    assert!(matches!(map, VisibleLineMap::Identity(20)));
    assert_eq!(map.len(), 20);
    assert!(!map.is_empty());
    assert_eq!(map.line_to_vis_row(7), 7);
    assert_eq!(map.line_to_vis_row(99), 20);
    assert!((map.vis_row_to_line_f(4.5) - 4.5).abs() < 0.001);
    assert!((map.line_f_to_vis_row_f(4.5) - 4.5).abs() < 0.001);

    // Empty identity map stays safe
    let empty_id = VisibleLineMap::Identity(0);
    assert!(empty_id.is_empty());
    assert_eq!(empty_id.vis_row_to_line_f(2.0), 0.0);
    assert_eq!(empty_id.line_f_to_vis_row_f(2.0), 0.0);

    // Collapsed fold resolves to Indexed cached map hiding lines 3..=7
    view.custom_folds.push(FoldRegion {
        start_line: 2,
        end_line: 7,
        placeholder: "... 5 lines ...".into(),
        kind: FoldKind::CustomSelection,
    });
    view.collapsed_folds.insert(2);
    let folded = cache.resolve(false, 1, 10, &view, &[]);
    assert_eq!(folded.len(), 5); // 0, 1, 2, 8, 9
    assert_eq!(folded.line_to_vis_row(2), 2);
    assert_eq!(folded.line_to_vis_row(8), 3);

    // Scroll mapping with Identity maps matches slice-based mapping
    let diff = compute_diff("a\nb\nc\n", "a\nb1\nb2\nc\n");
    let s1 = map_scroll_across_diff_map(
        &diff,
        24.0,
        20.0,
        VisibleLineMap::Identity(3),
        VisibleLineMap::Identity(4),
        true,
    );
    let s2 = map_scroll_across_diff(&diff, 24.0, 20.0, &[0, 1, 2], &[0, 1, 2, 3], true);
    assert!((s1 - s2).abs() < 0.01);
}

#[test]
fn unified_row_cache_builds_collapses_expands_and_maps_hunks() {
    let mut left = String::from("old_head\n");
    let mut right = String::from("new_head\n");
    for i in 0..20 {
        let _ = writeln!(left, "same_{i:02}");
        let _ = writeln!(right, "same_{i:02}");
    }
    left.push_str("old_tail\n");
    right.push_str("new_tail\n");

    let diff = compute_diff(&left, &right);
    let mut cache = UnifiedRowCache::default();
    let mut expanded = HashSet::new();

    // Collapsed mode emits a CollapsedBanner for the middle unchanged hunk
    assert!(cache.ensure(&diff, 1, true, &expanded));
    assert!(!cache.ensure(&diff, 1, true, &expanded), "should hit cache");
    let banner = cache
        .rows
        .iter()
        .find_map(|r| match *r {
            UnifiedRowKind::CollapsedBanner {
                hunk_idx,
                hidden_count,
            } => Some((hunk_idx, hidden_count)),
            _ => None,
        })
        .expect("expected collapsed banner");
    assert_eq!(banner.1, 20 - 3 - 3);
    assert_eq!(
        cache.first_row_for_hunk(diff.changed_indices[0]),
        Some(0),
        "first hunk starts at row 0"
    );
    assert!(cache.first_row_for_hunk(diff.changed_indices[1]).is_some());

    // Expanding that hunk invalidates cache and replaces banner with all 20 unchanged rows
    expanded.insert(banner.0);
    assert!(cache.ensure(&diff, 1, true, &expanded));
    assert!(
        !cache
            .rows
            .iter()
            .any(|r| matches!(r, UnifiedRowKind::CollapsedBanner { .. })),
        "expanded hunk should no longer have a banner"
    );
}

#[test]
fn unified_wrap_cache_splits_long_lines_and_preserves_hunk_anchors() {
    let long_a = "a".repeat(60);
    let long_b = "b".repeat(60);
    let left = format!("hdr\n{long_a}\ntail\n");
    let right = format!("hdr\n{long_b}\ntail\n");
    let diff = compute_diff(&left, &right);
    let l_buf = TextBuffer::from_str(BufferId(1), "L", &left);
    let r_buf = TextBuffer::from_str(BufferId(2), "R", &right);

    let mut rows_cache = UnifiedRowCache::default();
    let expanded = HashSet::new();
    rows_cache.ensure(&diff, 1, false, &expanded);

    let mut wrap_cache = UnifiedWrapCache::default();
    assert!(wrap_cache.ensure(&rows_cache, &l_buf, &r_buf, 20, 4, None));
    assert!(
        !wrap_cache.ensure(&rows_cache, &l_buf, &r_buf, 20, 4, None),
        "identical wrap inputs must hit cache"
    );
    // hdr (1) + long_a (3) + long_b (3) + tail (1) = 8 visual rows
    assert_eq!(wrap_cache.visual_rows.len(), 8);
    let mod_logical = rows_cache
        .first_row_for_hunk(diff.changed_indices[0])
        .unwrap();
    assert_eq!(
        wrap_cache.first_visual_row_for_logical(mod_logical),
        Some(1)
    );

    // Entering inline edit on right line 1 collapses that line to 1 visual row
    assert!(wrap_cache.ensure(&rows_cache, &l_buf, &r_buf, 20, 4, Some(1)));
    assert_eq!(wrap_cache.visual_rows.len(), 6);
}

#[test]
fn two_way_apply_hunk_replaces_appends_and_ignores_out_of_bounds() {
    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "apply.rs".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "alpha\nleft_mid\nomega\n",
            editable: true,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "alpha\nright_mid\nomega\n",
            editable: true,
        },
        target_right_path: None,
    });
    let h_idx = st.cached_diff.changed_indices[0];
    assert!(!st.apply_hunk(999, true, false));

    // Append Left -> Right
    assert!(st.apply_hunk(h_idx, true, true));
    let after_append = st.right_buf.text();
    assert!(after_append.contains("right_mid"));
    assert!(after_append.contains("left_mid"));

    // Recompute and replace Right -> Left
    st.recompute_diff_and_folds();
    let h_idx2 = st.cached_diff.changed_indices[0];
    assert!(st.apply_hunk(h_idx2, false, false));
    assert_eq!(st.left_buf.text(), st.right_buf.text());
}

#[test]
fn diff_toolbar_tooltips_and_mac_cmd_shortcut_guards() {
    use crate::popups::diff_and_merge::two_way_ui::{
        format_diff_save_tooltip, format_series_step_tooltip,
    };
    use crag_core::{KeymapPreset, KeymapRegistry};
    use egui::{Key, Modifiers};
    use std::collections::HashMap;

    // Save tooltip queries KeymapRegistry dynamically (macOS, non-macOS, custom, unbound)
    let mac_km =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());
    assert_eq!(
        format_diff_save_tooltip(&mac_km),
        "Save edits in diff panes to disk (Cmd+S)"
    );
    let win_km =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, false, &HashMap::new());
    assert_eq!(
        format_diff_save_tooltip(&win_km),
        "Save edits in diff panes to disk (Ctrl+S)"
    );
    let mut custom_ov = HashMap::new();
    custom_ov.insert("Save".to_owned(), "Alt+W".to_owned());
    let custom_km =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &custom_ov);
    assert_eq!(
        format_diff_save_tooltip(&custom_km),
        "Save edits in diff panes to disk (Alt+W)"
    );
    let mut unbound_ov = HashMap::new();
    unbound_ov.insert("Save".to_owned(), String::new());
    let unbound_km =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &unbound_ov);
    assert_eq!(
        format_diff_save_tooltip(&unbound_km),
        "Save edits in diff panes to disk"
    );

    // Platform-aware previous/next file tooltips
    assert_eq!(
        format_series_step_tooltip(false, true),
        "Compare Previous File (Option+Shift+Left)"
    );
    assert_eq!(
        format_series_step_tooltip(true, true),
        "Compare Next File (Option+Shift+Right)"
    );
    assert_eq!(
        format_series_step_tooltip(false, false),
        "Compare Previous File (Alt+Shift+Left)"
    );
    assert_eq!(
        format_series_step_tooltip(true, false),
        "Compare Next File (Alt+Shift+Right)"
    );

    // `mac_cmd` modifier must block F4 and Alt+Shift+Arrow in two-way diff
    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "mac_guard.rs".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "a\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "b\n",
            editable: true,
        },
        target_right_path: Some(PathBuf::from("right.rs")),
    });
    st.nav_series = Some(DiffFileSeries::WorkingTree {
        paths: vec![PathBuf::from("a.rs"), PathBuf::from("b.rs")],
        index: 0,
    });
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();
    let mut out = crate::popups::diff_and_merge::two_way_model::DiffTabOutput::default();
    let _ = ctx.run(
        raw(
            vec![super::key_ev(
                Key::F4,
                Modifiers {
                    mac_cmd: true,
                    ..Modifiers::NONE
                },
            )],
            1280.0,
            800.0,
        ),
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                out = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(
        out.jump_to_source.is_none(),
        "Cmd+F4 (mac_cmd) must not trigger plain F4 jump_to_source"
    );

    let _ = ctx.run(
        raw(
            vec![super::key_ev(
                Key::ArrowRight,
                Modifiers {
                    alt: true,
                    shift: true,
                    mac_cmd: true,
                    ..Modifiers::NONE
                },
            )],
            1280.0,
            800.0,
        ),
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                out = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(
        out.step_series.is_none(),
        "Cmd+Option+Shift+Right (mac_cmd) must not step diff file series"
    );

    // Shift+F4 must not trigger plain F4 jump_to_source
    let _ = ctx.run(
        raw(
            vec![super::key_ev(
                Key::F4,
                Modifiers {
                    shift: true,
                    ..Modifiers::NONE
                },
            )],
            1280.0,
            800.0,
        ),
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                out = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(
        out.jump_to_source.is_none(),
        "Shift+F4 must not trigger plain F4 jump_to_source"
    );

    // Ctrl/Alt/Cmd+F7 must not jump hunks in two-way diff
    let mut multi_st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "f7_guard.rs".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "a\n1\n2\n3\nb\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "A\n1\n2\n3\nB\n",
            editable: true,
        },
        target_right_path: Some(PathBuf::from("right.rs")),
    });
    assert!(multi_st.cached_diff.changed_indices.len() >= 2);
    multi_st.current_diff_idx = 0;
    for mods in [
        Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        },
        Modifiers {
            alt: true,
            ..Modifiers::NONE
        },
        Modifiers {
            mac_cmd: true,
            ..Modifiers::NONE
        },
    ] {
        let _ = ctx.run(
            raw(vec![super::key_ev(Key::F7, mods)], 1280.0, 800.0),
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = multi_st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
                });
            },
        );
        assert_eq!(
            multi_st.current_diff_idx, 0,
            "modified F7 ({mods:?}) must not step diff hunks"
        );
    }

    // Active Unified inline edit must mark tab dirty when draft diverges AND block diff shortcuts
    // (Option/Alt+Shift+Arrow, F4, F7) so uncommitted inline edits are never silently discarded.
    multi_st.unified_mode = true;
    multi_st.nav_series = Some(DiffFileSeries::WorkingTree {
        paths: vec![PathBuf::from("a.rs"), PathBuf::from("b.rs")],
        index: 0,
    });
    assert!(!multi_st.is_dirty());
    multi_st.editing_unified_line = Some((0, "A".to_string()));
    assert!(
        !multi_st.is_dirty(),
        "unchanged inline draft must not mark diff tab dirty"
    );
    multi_st.editing_unified_line = Some((0, "A edited inline".to_string()));
    assert!(
        multi_st.is_dirty(),
        "modified uncommitted Unified inline edit must mark diff tab dirty"
    );
    let alt_shift = Modifiers {
        alt: true,
        shift: true,
        ..Modifiers::NONE
    };
    for ev in [
        super::key_ev(Key::ArrowRight, alt_shift),
        super::key_ev(Key::F4, Modifiers::NONE),
        super::key_ev(Key::F7, Modifiers::NONE),
    ] {
        let mut inline_out = crate::popups::diff_and_merge::two_way_model::DiffTabOutput::default();
        let _ = ctx.run(raw(vec![ev], 1280.0, 800.0), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                inline_out = multi_st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        });
        assert!(
            inline_out.step_series.is_none(),
            "Alt/Option+Shift+Arrow must not step diff file while inline Unified TextEdit is open"
        );
        assert!(
            inline_out.jump_to_source.is_none(),
            "F4 must not jump to source while inline Unified TextEdit is open"
        );
        assert_eq!(
            multi_st.current_diff_idx, 0,
            "F7 must not jump hunks while inline Unified TextEdit is open"
        );
    }

    // collect_pending_saves & collect_all_editable_saves must include active inline Unified draft
    // even before commit_unified_inline_edit() is called (preventing Save / Exit->Save data loss).
    let pending_inline = multi_st.collect_pending_saves();
    assert_eq!(pending_inline.len(), 1);
    assert!(
        pending_inline[0].1.starts_with("A edited inline\n"),
        "collect_pending_saves must include uncommitted Unified inline edit, got {:?}",
        pending_inline[0].1
    );
    let all_inline = multi_st.collect_all_editable_saves();
    assert_eq!(all_inline, pending_inline);

    // When unfocused (e.g. a foreground modal is open), Unified inline edit must NOT steal focus
    // and pressing Escape to dismiss the modal must NOT cancel/destroy the live draft.
    let modal_id = egui::Id::new("foreground_modal_input");
    let _ = ctx.run(
        raw(
            vec![super::key_ev(Key::Escape, Modifiers::NONE)],
            1280.0,
            800.0,
        ),
        |ctx| {
            ctx.memory_mut(|m| m.request_focus(modal_id));
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = multi_st.show_in_tab(ui, 1, 1, false, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert_eq!(
        multi_st.editing_unified_line,
        Some((0, "A edited inline".to_string())),
        "Escape while diff tab is unfocused (modal open) must not destroy Unified inline edit"
    );
    assert_eq!(
        ctx.memory(egui::Memory::focused),
        Some(modal_id),
        "unfocused Unified inline edit must not steal keyboard focus from foreground modals"
    );

    // Out-of-bounds AND trailing-newline phantom-line editing_unified_line must not mark tab dirty
    let mut oob_st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "oob.rs".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "a\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "b\n",
            editable: true,
        },
        target_right_path: Some(PathBuf::from("oob.rs")),
    });
    assert_eq!(oob_st.right_buf.len_lines(), 2); // ropey phantom line 1 after '\n'
    oob_st.editing_unified_line = Some((1, "phantom_draft".into()));
    assert!(
        !oob_st.is_dirty(),
        "trailing-newline phantom line index must not mark tab dirty"
    );
    assert!(oob_st.collect_pending_saves().is_empty());
    assert!(
        !oob_st.commit_unified_inline_edit(),
        "committing trailing-newline phantom line must report false (no modification)"
    );
    oob_st.editing_unified_line = Some((999, "orphan".into()));
    assert!(!oob_st.is_dirty());
    assert!(oob_st.collect_pending_saves().is_empty());

    // apply_hunk on an unrelated hunk must commit active Unified inline edit instead of dropping it
    let mut hunk_st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "hunk_commit.rs".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "same\nold_second\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "same\nnew_second\n",
            editable: true,
        },
        target_right_path: Some(PathBuf::from("hunk_commit.rs")),
    });
    hunk_st.unified_mode = true;
    hunk_st.editing_unified_line = Some((0, "same_edited_inline".into()));
    let changed_hunk_idx = hunk_st.cached_diff.changed_indices[0];
    assert!(hunk_st.apply_hunk(changed_hunk_idx, true, false));
    assert!(hunk_st.editing_unified_line.is_none());
    assert_eq!(hunk_st.right_buf.text(), "same_edited_inline\nold_second\n");

    // Clicking another editable line while active inline draft is scrolled out / unfocused must
    // commit the previous draft instead of overwriting and discarding it.
    let mut click_st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "click_commit.rs".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "line_zero\nline_one\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "line_zero\nline_one\n",
            editable: true,
        },
        target_right_path: Some(PathBuf::from("click_commit.rs")),
    });
    click_st.unified_mode = true;
    click_st.editing_unified_line = Some((0, "line_zero_draft".into()));
    let click_ctx = make_ctx();
    let _ = click_ctx.run(raw(vec![], 1280.0, 800.0), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let _ = click_st.show_in_tab(ui, 1, 1, false, &cfg, test_keymap(), &pal);
        });
    });
    let first_out = click_ctx.run(raw(vec![], 1280.0, 800.0), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let _ = click_st.show_in_tab(ui, 1, 1, false, &cfg, test_keymap(), &pal);
        });
    });
    let line_one_pos =
        crate::test_support::find_text_pos(&first_out, "line_one").expect("line_one row");
    let _ = click_ctx.run(
        raw(crate::test_support::click_at(line_one_pos), 1280.0, 800.0),
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = click_st.show_in_tab(ui, 1, 1, false, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(
        click_st.right_buf.text().starts_with("line_zero_draft\n"),
        "clicking line_one while unfocused must commit line_zero_draft first, got {:?}",
        click_st.right_buf.text()
    );
    assert_eq!(click_st.editing_unified_line, Some((1, "line_one".into())));

    // swap_sides must commit active Unified inline edit before swapping so draft is preserved
    multi_st.swap_sides();
    assert!(multi_st.editing_unified_line.is_none());
    assert!(
        multi_st.left_buf.text().starts_with("A edited inline\n"),
        "swap_sides must commit Unified inline edit before swapping buffers"
    );
}

#[test]
fn working_tree_stage_unstage_hunk_targets_exact_clicked_hunk_after_inline_commit() {
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);

    let click_toolbar_label = |st: &mut DiffTabState, label: &str| {
        let out0 = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        });
        let pos = crate::test_support::find_text_pos(&out0, label)
            .unwrap_or_else(|| panic!("expected toolbar button {label:?}"));
        let mut tab_out = None;
        let _ = ctx.run(
            raw(crate::test_support::click_at(pos), 1280.0, 800.0),
            |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    tab_out = Some(st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal));
                });
            },
        );
        tab_out.unwrap()
    };

    // Case A: Inline edit above current_diff_idx inserts a new hunk at index 0.
    // Clicking Stage Hunk on selected hunk 1 (d->D) must still stage d->D, NOT shift to b->B.
    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "stage_shift.txt".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "a\nx\nb\nc\nd\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "stage_shift.txt".into(),
            text: "a\nx\nB\nc\nD\n",
            editable: true,
        },
        target_right_path: Some(PathBuf::from("stage_shift.txt")),
    });
    st.is_working_tree_git_diff = true;
    st.unified_mode = true;
    st.pending_scroll_to_first_hunk = false;
    st.current_diff_idx = 1; // selects hunk d->D (line 4)
    st.editing_unified_line = Some((0, "A".into())); // creates new hunk a->A at line 0

    let out_a = click_toolbar_label(&mut st, "Stage Hunk");
    let (_, sel_a) = out_a
        .stage_hunk
        .expect("clicking Stage Hunk on d->D must still emit stage_hunk for d->D");
    assert_eq!(sel_a.left_lines, vec!["d"]);
    assert_eq!(sel_a.right_lines, vec!["D"]);
    assert_eq!(st.current_diff_idx, 2, "current_diff_idx must track d->D");
    assert!(st.editing_unified_line.is_none());
    assert_eq!(st.right_buf.text(), "A\nx\nB\nc\nD\n");

    // Case B: Editing the selected hunk (b->B) back to HEAD ("b") eliminates it.
    // Clicking Stage Hunk must commit the edit and NOT silently shift onto d->D.
    st.current_diff_idx = 1; // now points to b->B (line 2)
    st.editing_unified_line = Some((2, "b".into()));
    let out_b = click_toolbar_label(&mut st, "Stage Hunk");
    assert!(
        out_b.stage_hunk.is_none(),
        "eliminating the clicked hunk must not silently stage an unrelated shifted hunk"
    );
    assert!(st.editing_unified_line.is_none());
    assert_eq!(st.right_buf.text(), "A\nx\nb\nc\nD\n");

    // Case C: Editing inside a staged hunk (d->D -> DD) and clicking Unstage Hunk must commit
    // the edit and NOT blindly unstage stale content.
    let d_hunk_idx = *st.cached_diff.changed_indices.last().unwrap();
    let d_hunk_id = st.cached_diff.hunks[d_hunk_idx].id;
    st.staged_hunk_ids.insert(d_hunk_id);
    st.current_diff_idx = st.cached_diff.changed_indices.len() - 1;
    st.editing_unified_line = Some((4, "DD".into()));
    let out_c = click_toolbar_label(&mut st, "Unstage Hunk");
    assert!(
        out_c.unstage_hunk.is_none(),
        "modifying the staged hunk inline must not emit stale unstage_hunk"
    );
    assert!(st.editing_unified_line.is_none());
    assert_eq!(st.right_buf.text(), "A\nx\nb\nc\nDD\n");
    assert!(
        st.staged_hunk_ids.is_empty(),
        "editing inside a staged hunk must drop its stale staged_hunk_id so the button flips to Stage Hunk"
    );
}

#[test]
fn unified_toolbar_controls_commit_active_inline_edit() {
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);

    let click_at_pos = |st: &mut DiffTabState, pos: egui::Pos2| {
        let mut tab_out = None;
        let _ = ctx.run(
            raw(crate::test_support::click_at(pos), 1280.0, 800.0),
            |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    tab_out = Some(st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal));
                });
            },
        );
        tab_out.unwrap()
    };

    use std::fmt::Write as _;
    let mut left_txt = String::new();
    let mut right_txt = String::new();
    for i in 0..20 {
        let _ = writeln!(left_txt, "same_{i}");
        let _ = writeln!(right_txt, "same_{i}");
    }
    left_txt.push_str("tail_old\n");
    right_txt.push_str("tail_new\n");

    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "toolbar_commit.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: &left_txt,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "toolbar_commit.rs".into(),
            text: &right_txt,
            editable: true,
        },
        target_right_path: Some(PathBuf::from("toolbar_commit.rs")),
    });
    st.unified_mode = true;
    st.nav_series = Some(DiffFileSeries::WorkingTree {
        paths: vec![PathBuf::from("a.rs"), PathBuf::from("b.rs")],
        index: 0,
    });

    // 1. Clicking Next Diff commits active inline edit before stepping.
    st.editing_unified_line = Some((0, "same_0_next_edit".into()));
    let out0 = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let next_pos = crate::test_support::find_text_pos(&out0, "Next").expect("Next button");
    let _ = click_at_pos(&mut st, next_pos);
    assert!(st.editing_unified_line.is_none());
    assert!(st.right_buf.text().starts_with("same_0_next_edit\n"));

    // 2. Clicking Next File series stepper commits active inline edit.
    st.editing_unified_line = Some((1, "same_1_series_edit".into()));
    let out1 = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let counter_rect =
        crate::test_support::find_text_rect(&out1, "1/2").expect("series 1/2 counter");
    let fwd_pos = egui::Pos2::new(counter_rect.max.x + 14.0, counter_rect.center().y);
    let series_out = click_at_pos(&mut st, fwd_pos);
    assert_eq!(series_out.step_series, Some(1));
    assert!(st.editing_unified_line.is_none());
    assert!(st.right_buf.text().contains("same_1_series_edit\n"));

    // 3. Clicking Ignore dropdown item commits active inline edit.
    st.editing_unified_line = Some((2, "same_2_ignore_edit".into()));
    let out2 = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let ignore_pos = crate::test_support::find_text_pos(&out2, "Ignore:").expect("Ignore dropdown");
    let _ = ctx.run(
        raw(crate::test_support::click_at(ignore_pos), 1280.0, 800.0),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    let out_menu = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let item_pos = crate::test_support::find_text_pos(&out_menu, "Ignore whitespaces")
        .expect("Ignore whitespaces menu item");
    let _ = click_at_pos(&mut st, item_pos);
    assert!(st.editing_unified_line.is_none());
    assert!(st.right_buf.text().contains("same_2_ignore_edit\n"));

    // 4. Clicking Collapse Unchanged icon commits active inline edit BEFORE collapsing, so line 10
    //    becomes a visible Modified hunk instead of vanishing inside a CollapsedBanner.
    st.editing_unified_line = Some((10, "same_10_collapse_edit".into()));
    let out3 = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let hl_rect =
        crate::test_support::find_text_rect(&out3, "Highlight:").expect("Highlight dropdown");
    let mut collapse_x = None;
    for dx in [36.0_f32, 46.0, 56.0, 66.0] {
        let probe = egui::Pos2::new(hl_rect.max.x + dx, hl_rect.center().y);
        let _ = click_at_pos(&mut st, probe);
        if st.collapse_unchanged {
            collapse_x = Some(probe.x);
            break;
        }
    }
    let collapse_x = collapse_x.expect("expected to click Collapse Unchanged icon");
    assert_eq!(st.left_label, "HEAD", "must not have clicked Swap Sides");
    assert!(
        st.editing_unified_line.is_none(),
        "Collapse Unchanged must commit active inline edit"
    );
    assert!(st.right_buf.text().contains("same_10_collapse_edit\n"));

    // 5. Clicking Open in Editor (F4) toolbar icon (two icon slots right of Collapse Unchanged,
    //    past Swap Sides) commits active inline edit.
    st.editing_unified_line = Some((3, "same_3_f4_edit".into()));
    let _ = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let icon_stride = ((pal.m.row_h + 14.0).round() - 10.0).max(22.0) + 8.0;
    let f4_pos = egui::Pos2::new(collapse_x + 2.0 * icon_stride, hl_rect.center().y);
    let out_f4 = click_at_pos(&mut st, f4_pos);
    assert_eq!(st.left_label, "HEAD", "must not have clicked Swap Sides");
    assert!(
        out_f4.jump_to_source.is_some(),
        "expected to click Open in Editor (F4) icon at x={}",
        f4_pos.x
    );
    assert!(
        st.editing_unified_line.is_none(),
        "Open in Editor (F4) must commit active inline edit"
    );
    assert!(st.right_buf.text().contains("same_3_f4_edit\n"));
}

#[test]
fn collapse_unchanged_keeps_newly_clicked_inline_edit_expanded_after_adjacent_commit() {
    use std::fmt::Write as _;

    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);

    let mut left_txt = String::from("top_old\n");
    let mut right_txt = String::from("top_new\n");
    for i in 1..=20 {
        let _ = writeln!(left_txt, "same_{i}");
        let _ = writeln!(right_txt, "same_{i}");
    }
    left_txt.push_str("bot_old\n");
    right_txt.push_str("bot_new\n");

    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "collapse_inline.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: &left_txt,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "collapse_inline.rs".into(),
            text: &right_txt,
            editable: true,
        },
        target_right_path: Some(PathBuf::from("collapse_inline.rs")),
    });
    st.unified_mode = true;
    st.collapse_unchanged = true;
    st.pending_scroll_to_first_hunk = false;
    st.recompute_diff_and_folds();

    // Expand the collapsed unchanged block (lines 1..=20), edit line 5, then click line 12.
    let unchanged_h_idx = st
        .cached_diff
        .hunks
        .iter()
        .position(|h| h.kind == crag_vcs::HunkKind::Unchanged)
        .expect("unchanged hunk");
    st.expanded_unified_hunks.insert(unchanged_h_idx);
    st.editing_unified_line = Some((5, "same_5_edited".into()));

    let out_expanded = ctx.run(raw(vec![], 1280.0, 900.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let line12_pos =
        crate::test_support::find_text_pos(&out_expanded, "same_12").expect("same_12 visible");
    let _ = ctx.run(
        raw(crate::test_support::click_at(line12_pos), 1280.0, 900.0),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(st.right_buf.text().contains("same_5_edited\n"));
    assert_eq!(st.editing_unified_line, Some((12, "same_12".into())));

    // Next frame runs recompute_diff_and_folds(); line 12 MUST remain expanded (not collapsed
    // behind a CollapsedBanner) and Escape must cancel it + request an immediate repaint.
    let out_after = ctx.run(raw(vec![], 1280.0, 900.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    assert!(
        crate::test_support::find_text_pos(&out_after, "same_12").is_some(),
        "newly clicked inline-edit line 12 must stay expanded after adjacent commit recomputes folds"
    );

    let out_esc = ctx.run(
        raw(
            vec![super::key_ev(egui::Key::Escape, egui::Modifiers::NONE)],
            1280.0,
            900.0,
        ),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(
        st.editing_unified_line.is_none(),
        "Escape must cancel active inline edit when line 12 stays expanded"
    );
    assert_eq!(
        out_esc.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "Escape cancel must request an immediate repaint to clear the edit box"
    );
}
