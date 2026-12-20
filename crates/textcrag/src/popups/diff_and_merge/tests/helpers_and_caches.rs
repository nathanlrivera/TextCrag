use super::{make_ctx, raw, render_ctx, test_keymap, test_pal};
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

    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1200.0, 700.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = st.show_in_tab(ui, &render_ctx(10, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
    let l_arc1 = Arc::clone(&st.left_syntax_cache.as_ref().unwrap().2);
    let r_arc1 = Arc::clone(&st.right_syntax_cache.as_ref().unwrap().2);

    // Second frame with unchanged buffers reuses exact same Arc allocations
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1200.0, 700.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = st.show_in_tab(ui, &render_ctx(10, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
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
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1200.0, 700.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = st.show_in_tab(ui, &render_ctx(10, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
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
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = m3.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
    let m3_l = Arc::clone(&m3.left_syntax_cache.as_ref().unwrap().2);
    let m3_c = Arc::clone(&m3.center_syntax_cache.as_ref().unwrap().2);
    let m3_r = Arc::clone(&m3.right_syntax_cache.as_ref().unwrap().2);
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = m3.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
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
    let _ = crate::test_support::discard_textures(ctx.run_ui(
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
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(
        out.jump_to_source.is_none(),
        "Cmd+F4 (mac_cmd) must not trigger plain F4 jump_to_source"
    );

    let _ = crate::test_support::discard_textures(ctx.run_ui(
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
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(
        out.step_series.is_none(),
        "Cmd+Option+Shift+Right (mac_cmd) must not step diff file series"
    );

    // Shift+F4 must not trigger plain F4 jump_to_source
    let _ = crate::test_support::discard_textures(ctx.run_ui(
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
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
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
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw(vec![super::key_ev(Key::F7, mods)], 1280.0, 800.0),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = multi_st
                        .show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
                });
            },
        ));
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
        let _ =
            crate::test_support::discard_textures(ctx.run_ui(raw(vec![ev], 1280.0, 800.0), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    inline_out = multi_st
                        .show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
                });
            }));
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
    let modal_id = egui::Id::unique("foreground_modal_input");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(
            vec![super::key_ev(Key::Escape, Modifiers::NONE)],
            1280.0,
            800.0,
        ),
        |ui| {
            let ctx = ui.ctx();
            ctx.memory_mut(|m| m.request_focus(modal_id));
            egui::CentralPanel::default().show(ui, |ui| {
                let _ =
                    multi_st.show_in_tab(ui, &render_ctx(1, 1, false, &cfg, test_keymap(), &pal));
            });
        },
    ));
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
    let _ =
        crate::test_support::discard_textures(click_ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ =
                    click_st.show_in_tab(ui, &render_ctx(1, 1, false, &cfg, test_keymap(), &pal));
            });
        }));
    let first_out =
        crate::test_support::discard_textures(click_ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ =
                    click_st.show_in_tab(ui, &render_ctx(1, 1, false, &cfg, test_keymap(), &pal));
            });
        }));
    let line_one_pos =
        crate::test_support::find_text_pos(&first_out, "line_one").expect("line_one row");
    let _ = crate::test_support::discard_textures(click_ctx.run_ui(
        raw(crate::test_support::click_at(line_one_pos), 1280.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ =
                    click_st.show_in_tab(ui, &render_ctx(1, 1, false, &cfg, test_keymap(), &pal));
            });
        },
    ));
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
fn soft_wrap_visible_line_mapping_is_monotonic_bijective_and_deterministic() {
    // Line 1 wraps into 3 rows (indices 1..4), line 5 wraps into 2 rows (5..7),
    // and line 99 wraps into 12 rows (7..19).
    let mut wrapped = vec![0, 1, 1, 1, 2, 5, 5];
    wrapped.extend(std::iter::repeat_n(99, 12));

    // line_to_vis_row must always return the FIRST wrapped display row of each line.
    assert_eq!(line_to_vis_row(&wrapped, 0), 0);
    assert_eq!(line_to_vis_row(&wrapped, 1), 1);
    assert_eq!(line_to_vis_row(&wrapped, 2), 4);
    assert_eq!(line_to_vis_row(&wrapped, 5), 5);
    assert_eq!(line_to_vis_row(&wrapped, 99), 7);
    assert_eq!(line_to_vis_row(&wrapped, 100), wrapped.len());

    // Exact round-trip bijection across wrapped line runs and folded gaps.
    for row_x4 in 0..=(wrapped.len() * 4) {
        let row = row_x4 as f32 * 0.25;
        let line_f = vis_row_to_line_f(&wrapped, row);
        let back = line_f_to_vis_row_f(&wrapped, line_f);
        assert!(
            (back - row).abs() < 1e-4,
            "row={row} -> line_f={line_f} -> back={back} (expected exact round-trip)"
        );
    }

    // Wrapped line immediately followed by a folded gap ([0, 1, 1, 5, 6]):
    let wrapped_then_folded = [0, 1, 1, 5, 6];
    for row_x4 in 0..=(wrapped_then_folded.len() * 4) {
        let row = row_x4 as f32 * 0.25;
        let line_f = vis_row_to_line_f(&wrapped_then_folded, row);
        let back = line_f_to_vis_row_f(&wrapped_then_folded, line_f);
        assert!(
            (back - row).abs() < 1e-4,
            "wrapped+folded row={row} -> line_f={line_f} -> back={back}"
        );
    }
    assert!((vis_row_to_line_f(&wrapped_then_folded, 2.0) - 3.0).abs() < 1e-4);
    assert!((line_f_to_vis_row_f(&wrapped_then_folded, 3.0) - 2.0).abs() < 1e-4);
}

#[test]
fn pane_visible_lines_cache_invalidates_on_equal_length_mutated_folds_and_scroll_to_hunk_uses_folds(
) {
    let text = (0..14).map(|i| format!("line_{i}\n")).collect::<String>();
    let buf = TextBuffer::from_str(BufferId(942), "folds.rs", &text);
    let mut view = EditorViewState::default();
    view.collapsed_folds.insert(4);

    let mut folds = Vec::with_capacity(4);
    folds.push(FoldRegion {
        start_line: 1,
        end_line: 3,
        kind: FoldKind::Block,
        placeholder: "{...}".into(),
    });
    folds.push(FoldRegion {
        start_line: 4,
        end_line: 7,
        kind: FoldKind::Block,
        placeholder: "{...}".into(),
    });

    let mut cache = PaneVisibleLinesCache::default();
    assert_eq!(
        cache
            .resolve(false, buf.version, buf.len_lines(), &view, &folds)
            .len(),
        12
    );

    // Mutate fold bounds in place with identical slice pointer, length, buffer version, and collapsed set.
    folds[1].end_line = 10;
    assert_eq!(
        cache
            .resolve(false, buf.version, buf.len_lines(), &view, &folds)
            .len(),
        9
    );

    // DiffTabState::scroll_to_hunk must use snap_folds when folded without soft-wrap cache.
    let mut body = String::from("fn blk() {\n");
    for i in 0..20 {
        let _ = writeln!(body, "    let v{i} = {i};");
    }
    body.push_str("}\n");
    let left_src = format!("{body}tail_before\n");
    let right_src = format!("{body}tail_after\n");
    let mut tab = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "t.rs".into(),
        tooltip: "t.rs".into(),
        left: DiffPaneSpec {
            label: "Left".into(),
            text: &left_src,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "Right".into(),
            text: &right_src,
            editable: true,
        },
        target_right_path: Some(PathBuf::from("t.rs")),
    });
    let cfg = AppConfig {
        soft_wrap: false,
        ..AppConfig::default()
    };
    let pal = test_pal();
    let ctx = make_ctx();
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1200.0, 600.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = tab.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
    assert!(
        !tab.left_view.snap_folds_arc().is_empty(),
        "precondition: Rust diff pane must populate syntax snap_folds"
    );
    tab.left_view.collapsed_folds.insert(0);
    tab.scroll_to_hunk(0, 18.0);
    assert!(
        tab.left_view.scroll_y < 180.0,
        "scroll_to_hunk must land on folded display row near top rather than unfolded line ~22 ({})",
        tab.left_view.scroll_y
    );
}
