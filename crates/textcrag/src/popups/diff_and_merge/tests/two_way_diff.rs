use super::{
    click_evs, collect_small_square_rects_with_fill, collect_texts, ctrl_click_evs, find_exact,
    find_text, has_rect_fill, key_ev, make_ctx, raw, render_ctx, test_keymap, test_pal,
};
use crate::popups::diff_and_merge::two_way_model::{
    DiffFileSeries, DiffPaneSpec, DiffTabOutput, DiffTabSpec, DiffTabState, DiffViewOverrides,
};
use crate::theme::ThemePalette;
use crag_core::{AppConfig, ThemeKind};
use crag_syntax::LanguageId;
use crag_vcs::{DiffHighlightMode, DiffIgnoreMode};
use egui::{Event, Key, Modifiers, Pos2, Rect, Vec2};
use std::fmt::Write as _;
use std::path::PathBuf;

#[test]
fn diff_tab_state_side_by_side_toolbar_shortcuts_and_hunk_apply() {
    let mut left = String::from("fn alpha() { let a = 1; }\nremoved_line\n");
    let mut right = String::from("fn alpha() {   let a = 1;   }\n");
    for i in 1..=14 {
        let _ = writeln!(left, "// same {i:02}");
        let _ = writeln!(right, "// same {i:02}");
    }
    left.push_str("fn beta() { 10 }\n");
    right.push_str("fn beta() { 20 }\nadded_line\n");

    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: Some("k".into()),
        tab_title: "a.rs vs b.rs".into(),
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
    st.nav_series = Some(DiffFileSeries::WorkingTree {
        paths: vec![PathBuf::from("a.rs"), PathBuf::from("b.rs")],
        index: 0,
    });

    assert!(!st.is_dirty());
    assert!(st.has_editable_target());
    assert_eq!(st.collect_all_editable_saves().len(), 2);

    // Source jump target in both pane directions
    st.active_pane_right = true;
    assert_eq!(
        st.source_jump_target().map(|t| t.0),
        Some(PathBuf::from("right.rs"))
    );
    st.active_pane_right = false;
    assert_eq!(
        st.source_jump_target().map(|t| t.0),
        Some(PathBuf::from("left.rs"))
    );

    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();

    // Tiny rect early return
    let mut out = DiffTabOutput::default();
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 30.0, 30.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
        });
    }));

    // Wide render + F7, Shift+F7, F4, Alt+Shift+ArrowRight/Left
    let f_wide =
        crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        }));

    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(vec![key_ev(Key::F7, Modifiers::NONE)], 1280.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert_eq!(st.current_diff_idx, 1);

    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(vec![key_ev(Key::F7, Modifiers::SHIFT)], 1280.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert_eq!(st.current_diff_idx, 0);

    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(vec![key_ev(Key::F4, Modifiers::NONE)], 1280.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(out.jump_to_source.is_some());

    let alt_shift = Modifiers {
        alt: true,
        shift: true,
        ..Modifiers::NONE
    };
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(vec![key_ev(Key::ArrowRight, alt_shift)], 1280.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert_eq!(out.step_series, Some(1));

    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(vec![key_ev(Key::ArrowLeft, alt_shift)], 1280.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert_eq!(out.step_series, Some(-1));

    // Click Prev & Next diff buttons + Apply Changes button
    for lbl in ["Next", "Prev", "Apply Changes"] {
        if let Some(p) = find_exact(&f_wide, lbl) {
            let _ = crate::test_support::discard_textures(ctx.run_ui(
                raw(click_evs(p), 1280.0, 800.0),
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        out =
                            st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
                    });
                },
            ));
        }
    }
    assert!(!out.apply_changes.is_empty());

    // Open Ignore dropdown and select Ignore Whitespaces
    if let Some(ig_pos) = find_text(&f_wide, "Ignore:") {
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw(click_evs(ig_pos), 1280.0, 800.0),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
                });
            },
        ));
        let f_dd =
            crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
                });
            }));
        if let Some(opt) = find_exact(&f_dd, DiffIgnoreMode::IgnoreWhitespaces.label()) {
            let _ = crate::test_support::discard_textures(ctx.run_ui(
                raw(click_evs(opt), 1280.0, 800.0),
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        out =
                            st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
                    });
                },
            ));
        }
    }
    assert_eq!(st.diff_opts.ignore, DiffIgnoreMode::IgnoreWhitespaces);

    // Open Highlight dropdown and select Do Not Highlight, then back to Highlight Words
    let f_hl0 =
        crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        }));
    if let Some(hl_pos) = find_text(&f_hl0, "Highlight:") {
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw(click_evs(hl_pos), 1280.0, 800.0),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
                });
            },
        ));
        let f_dd =
            crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
                });
            }));
        if let Some(opt) = find_exact(&f_dd, DiffHighlightMode::DoNotHighlight.label()) {
            let _ = crate::test_support::discard_textures(ctx.run_ui(
                raw(click_evs(opt), 1280.0, 800.0),
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        out =
                            st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
                    });
                },
            ));
        }
    }
    assert_eq!(st.diff_opts.highlight, DiffHighlightMode::DoNotHighlight);
    // Render frame with show_highlights == false + compact toolbar (< 860px)
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 800.0, 600.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
    st.diff_opts.highlight = DiffHighlightMode::HighlightWords;
    st.diff_opts.ignore = DiffIgnoreMode::DoNotIgnore;
    st.collapse_unchanged = true;
    st.recompute_diff_and_folds();

    // Sync paired unchanged folds in both directions
    if let Some(&(ls, rs)) = st.unchanged_fold_pairs.first() {
        let prev_l = st.left_view.collapsed_folds.clone();
        let prev_r = st.right_view.collapsed_folds.clone();
        st.left_view.collapsed_folds.remove(&ls);
        st.sync_paired_unchanged_folds(&prev_l, &prev_r);
        assert!(!st.right_view.collapsed_folds.contains(&rs));

        let prev_l2 = st.left_view.collapsed_folds.clone();
        let prev_r2 = st.right_view.collapsed_folds.clone();
        st.right_view.collapsed_folds.insert(rs);
        st.sync_paired_unchanged_folds(&prev_l2, &prev_r2);
        assert!(st.left_view.collapsed_folds.contains(&ls));
    }

    // Click center channel Left->Right (>>) and Right->Left (<<) buttons
    st.collapse_unchanged = false;
    st.recompute_diff_and_folds();
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
    // Channel is centered horizontally around x = 640, first hunk is near top of pane (~y = 65..85)
    let l2r_btn = Pos2::new(627.0, 74.0);
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(click_evs(l2r_btn), 1280.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    // Ctrl+click Right->Left (<<) append on another hunk
    let r2l_btn = Pos2::new(652.0, 74.0);
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(ctrl_click_evs(r2l_btn), 1280.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));

    // Dirty check, mark_saved, refresh_from_spec
    let dirty_before = st.is_dirty();
    if dirty_before {
        st.refresh_if_clean(DiffTabSpec {
            dedup_key: None,
            tab_title: "ignored".into(),
            tooltip: "tip".into(),
            left: DiffPaneSpec {
                label: "L".into(),
                text: "x",
                editable: false,
            },
            right: DiffPaneSpec {
                label: "R".into(),
                text: "y",
                editable: true,
            },
            target_right_path: None,
        });
        assert_ne!(st.tab_title, "ignored");
    }
    st.mark_saved();
    assert!(!st.is_dirty());
    st.refresh_if_clean(DiffTabSpec {
        dedup_key: None,
        tab_title: "fresh".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "same\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "same\n",
            editable: false,
        },
        target_right_path: None,
    });
    assert_eq!(st.tab_title, "fresh");
    // Render "No differences" / "No diffs" with read-only panes
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 800.0, 600.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            out = st.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
}

#[test]
fn diff_tab_state_unified_mode_collapse_expand_inline_edit_and_apply() {
    let mut left = String::from("old_removed\n");
    let mut right = String::new();
    for i in 1..=14 {
        let _ = writeln!(left, "unchanged_{i:02}");
        let _ = writeln!(right, "unchanged_{i:02}");
    }
    left.push_str("mod_before\n");
    right.push_str("mod_after\nbrand_new\n");

    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "Unified Diff".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: &left,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "Working".into(),
            text: &right,
            editable: true,
        },
        target_right_path: Some(PathBuf::from("work.rs")),
    });
    st.unified_mode = true;
    st.collapse_unchanged = true;
    st.recompute_diff_and_folds();

    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();
    let mut out = DiffTabOutput::default();

    // Render unified mode with collapsed unchanged banner
    let f1 = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1200.0, 800.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            out = st.show_in_tab(ui, &render_ctx(2, 1, true, &cfg, test_keymap(), &pal));
        });
    }));

    // F7 in unified mode sets unified_scroll_to_hunk and scrolls
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(vec![key_ev(Key::F7, Modifiers::NONE)], 1200.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(2, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));

    // Hover & click collapsed banner to expand
    let banner_pos = find_text(&f1, "click to expand").expect("collapsed banner");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(vec![Event::PointerMoved(banner_pos)], 1200.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(2, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(click_evs(banner_pos), 1200.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(2, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(!st.expanded_unified_hunks.is_empty());

    // Inline edit a right-side line: click -> Escape cancels; click -> edit + Enter commits
    let f_exp =
        crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1200.0, 800.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(2, 1, true, &cfg, test_keymap(), &pal));
            });
        }));
    let line_pos = find_text(&f_exp, "unchanged_01").expect("unchanged_01 line");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(click_evs(line_pos), 1200.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(2, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(st.editing_unified_line.is_some());

    // Render editing state then Escape cancels
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(vec![key_ev(Key::Escape, Modifiers::NONE)], 1200.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(2, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(st.editing_unified_line.is_none());

    // Start edit again, mutate text, press Enter to commit
    st.editing_unified_line = Some((0, "unchanged_01_edited".into()));
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(vec![key_ev(Key::Enter, Modifiers::NONE)], 1200.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(2, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(st.editing_unified_line.is_none());
    assert!(st.right_buf.text().contains("unchanged_01_edited"));

    // Click "Side-by-Side" pill to switch back
    let sbs_pos = find_exact(&f_exp, "Side-by-Side").expect("Side-by-Side pill");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(click_evs(sbs_pos), 1200.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = st.show_in_tab(ui, &render_ctx(2, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(!st.unified_mode);

    // Also test read-only unified mode with show_line_numbers = false & show_highlights = false
    st.unified_mode = true;
    st.disable_editing = true;
    st.view_overrides.show_line_numbers = Some(false);
    st.diff_opts.highlight = DiffHighlightMode::DoNotHighlight;
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1200.0, 800.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            out = st.show_in_tab(ui, &render_ctx(2, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
}

#[test]
fn diff_tab_settings_dropdown_swap_jump_scroll_sync_and_exact_channel_applies() {
    let mut left = String::from("line_a_old\n");
    let mut right = String::from("line_a_new\n");
    for i in 1..=30 {
        let _ = writeln!(left, "body_{i:02}");
        let _ = writeln!(right, "body_{i:02}");
    }

    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "Full Diff".into(),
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
    st.nav_series = Some(DiffFileSeries::WorkingTree {
        paths: vec![PathBuf::from("a.rs"), PathBuf::from("b.rs")],
        index: 0,
    });

    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();

    let run_tab = |events: Vec<Event>,
                   st: &mut DiffTabState|
     -> (egui::FullOutput, DiffTabOutput) {
        let mut o = DiffTabOutput::default();
        let f =
            crate::test_support::discard_textures(ctx.run_ui(raw(events, 1280.0, 800.0), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    o = st.show_in_tab(ui, &render_ctx(77, 1, true, &cfg, test_keymap(), &pal));
                });
            }));
        (f, o)
    };

    // 1. Settle and find the `Highlight:` dropdown to locate the icon buttons to its right
    let _ = run_tab(vec![], &mut st);
    let (f0, _) = run_tab(vec![], &mut st);
    let hl_text_rect = {
        let mut list = Vec::new();
        collect_texts(&f0.shapes, &mut list);
        list.into_iter()
            .find(|(t, _)| t.contains("Highlight:"))
            .map(|(_, r)| r)
            .expect("Highlight dropdown")
    };
    let tb_y = hl_text_rect.center().y;
    // Scan X positions to the right of Highlight dropdown to click Collapse, Swap, Jump, and Settings gear
    let mut clicked_collapse = false;
    let mut clicked_jump = false;
    let mut opened_settings = false;
    let mut x = hl_text_rect.max.x + 18.0;
    while x < hl_text_rect.max.x + 220.0 {
        let pos = Pos2::new(x, tb_y);
        let prev_col = st.collapse_unchanged;
        let (f_click, o_click) = run_tab(click_evs(pos), &mut st);
        if st.collapse_unchanged != prev_col {
            clicked_collapse = true;
        }
        if o_click.jump_to_source.is_some() {
            clicked_jump = true;
        }
        // Check if Settings Gear menu opened
        let (f_menu, _) = run_tab(vec![], &mut st);
        if find_exact(&f_menu, "Synchronize Scrolling").is_some()
            || find_exact(&f_click, "Synchronize Scrolling").is_some()
        {
            opened_settings = true;
            // Click every single menu item in Settings Gear dropdown
            for item in [
                "Synchronize Scrolling",
                "Collapse Unchanged Fragments",
                "Disable Editing",
                "Show Whitespaces",
                "Show Line Numbers",
                "Show Indent Guides",
                "Soft Wrap",
            ] {
                // Reopen settings gear menu and click item
                let _ = run_tab(click_evs(pos), &mut st);
                let (fm, _) = run_tab(vec![], &mut st);
                if let Some(ip) = find_exact(&fm, item) {
                    let _ = run_tab(click_evs(ip), &mut st);
                }
            }
            break;
        }
        x += 12.0;
    }
    assert!(clicked_collapse, "should click Collapse Unchanged icon");
    assert!(clicked_jump, "should click Open in Editor icon");
    assert!(opened_settings, "should open Settings Gear dropdown");

    // Re-enable editing & sync_scroll, restore clean left/right buffers (Swap Sides ran during toolbar scan)
    st.disable_editing = false;
    st.sync_scroll = true;
    st.collapse_unchanged = false;
    st.left_editable = true;
    st.right_editable = true;
    st.left_buf.read_only = false;
    st.right_buf.read_only = false;
    st.left_buf
        .replace_all_text(&left, &mut st.left_view.carets);
    st.right_buf
        .replace_all_text(&right, &mut st.right_view.carets);
    st.view_overrides = DiffViewOverrides::default();
    st.recompute_diff_and_folds();

    // 2. Test side-by-side mouse wheel scroll sync in BOTH directions (left->right and right->left)
    let _ = run_tab(vec![], &mut st);
    let _ = run_tab(
        vec![
            Event::PointerMoved(Pos2::new(200.0, 300.0)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -80.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            },
        ],
        &mut st,
    );
    assert!(st.left_view.scroll_y > 0.0);
    assert!(st.right_view.scroll_y > 0.0);

    let _ = run_tab(
        vec![
            Event::PointerMoved(Pos2::new(1000.0, 300.0)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, 40.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            },
        ],
        &mut st,
    );

    // 3. Test exact channel Left->Right (>>) and Right->Left (<<) hunk apply using square button discovery
    st.left_view.scroll_y = 0.0;
    st.right_view.scroll_y = 0.0;
    let (f_ch, _) = run_tab(vec![], &mut st);
    let mut ch_btns: Vec<Rect> =
        collect_small_square_rects_with_fill(&f_ch.shapes, pal.button_primary_bg)
            .into_iter()
            .filter(|r| r.center().x > 580.0 && r.center().x < 700.0 && r.center().y > 50.0)
            .collect();
    ch_btns.sort_by(|a, b| a.min.x.partial_cmp(&b.min.x).unwrap());
    assert!(
        ch_btns.len() >= 2,
        "expected both >> and << channel buttons"
    );
    // Click >> (Left -> Right) so right_buf gets "line_a_old"
    let _ = run_tab(click_evs(ch_btns[0].center()), &mut st);
    assert!(st.right_buf.text().starts_with("line_a_old"));

    // Now modify right_buf and click << (Right -> Left) so left_buf gets updated
    st.right_buf
        .replace_all_text(&right, &mut st.right_view.carets);
    let _ = run_tab(vec![Event::PointerMoved(Pos2::ZERO)], &mut st);
    let (f_ch2, _) = run_tab(vec![], &mut st);
    let mut ch_btns2: Vec<Rect> =
        collect_small_square_rects_with_fill(&f_ch2.shapes, pal.button_primary_bg)
            .into_iter()
            .filter(|r| r.center().x > 580.0 && r.center().x < 700.0 && r.center().y > 50.0)
            .collect();
    ch_btns2.sort_by(|a, b| a.min.x.partial_cmp(&b.min.x).unwrap());
    let _ = run_tab(click_evs(ch_btns2[1].center()), &mut st);
    assert!(st.left_buf.text().starts_with("line_a_new"));

    // 4. Single-editable pane channel layouts + Unified mode apply button (both L->R and R->L)
    st.left_buf
        .replace_all_text(&left, &mut st.left_view.carets);
    st.right_buf
        .replace_all_text(&right, &mut st.right_view.carets);
    st.left_editable = false;
    st.right_editable = true;
    let _ = run_tab(vec![], &mut st); // right-only editable side-by-side

    st.unified_mode = true;
    let (f_uni, _) = run_tab(vec![], &mut st);
    let uni_btns: Vec<Rect> =
        collect_small_square_rects_with_fill(&f_uni.shapes, pal.button_primary_bg)
            .into_iter()
            .filter(|r| r.center().y > 60.0 && r.center().x < 250.0)
            .collect();
    if let Some(b) = uni_btns.first() {
        let _ = run_tab(click_evs(b.center()), &mut st);
        assert!(st.right_buf.text().starts_with("line_a_old"));
    }

    // Unified R->L apply (left_editable = true, right_editable = false)
    st.right_buf.read_only = false;
    st.right_buf
        .replace_all_text(&right, &mut st.right_view.carets);
    st.left_editable = true;
    st.right_editable = false;
    st.left_buf.read_only = false;
    let (f_uni2, _) = run_tab(vec![], &mut st);
    let uni_btns2: Vec<Rect> =
        collect_small_square_rects_with_fill(&f_uni2.shapes, pal.button_primary_bg)
            .into_iter()
            .filter(|r| r.center().y > 60.0 && r.center().x < 250.0)
            .collect();
    if let Some(b) = uni_btns2.first() {
        let _ = run_tab(click_evs(b.center()), &mut st);
        assert!(st.left_buf.text().starts_with("line_a_new"));
    }
}

#[test]
fn working_tree_diff_tab_emits_stage_unstage_and_rollback_hunk_actions() {
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();
    let target = PathBuf::from("/repo/src/lib.rs");
    let mut tab = DiffTabState::new(DiffTabSpec {
        dedup_key: Some("git_head:/repo/src/lib.rs".into()),
        tab_title: "Diff: lib.rs".into(),
        tooltip: "HEAD vs Working".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "a\nb\nc\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "src/lib.rs".into(),
            text: "a\nB\nc\n",
            editable: true,
        },
        target_right_path: Some(target.clone()),
    });
    tab.is_working_tree_git_diff = true;
    let first_hunk_id = tab.cached_diff.hunks[tab.cached_diff.changed_indices[0]].id;

    let run = |events: Vec<Event>, t: &mut DiffTabState| -> (egui::FullOutput, DiffTabOutput) {
        let mut out = DiffTabOutput::default();
        let full =
            crate::test_support::discard_textures(ctx.run_ui(raw(events, 1280.0, 800.0), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    out = t.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
                });
            }));
        (full, out)
    };

    let expected_sel = {
        let h_idx = tab.cached_diff.changed_indices[0];
        crag_vcs::HunkSelection::from_diff_hunk(
            &tab.left_buf.text(),
            &tab.right_buf.text(),
            &tab.cached_diff.hunks[h_idx],
        )
    };
    let _ = run(vec![], &mut tab);
    let (f1, _) = run(vec![], &mut tab);
    let stage_btn = find_exact(&f1, "Stage Hunk").expect("Stage Hunk btn");
    let (_, out_stage) = run(click_evs(stage_btn), &mut tab);
    assert_eq!(
        out_stage.stage_hunk,
        Some((target.clone(), expected_sel.clone()))
    );

    // Mark hunk staged -> toolbar flips to "Unstage Hunk"
    tab.staged_hunk_ids.insert(first_hunk_id);
    let _ = run(vec![], &mut tab);
    let (f2, _) = run(vec![], &mut tab);
    let unstage_btn = find_exact(&f2, "Unstage Hunk").expect("Unstage Hunk btn");
    let (_, out_unstage) = run(click_evs(unstage_btn), &mut tab);
    assert_eq!(
        out_unstage.unstage_hunk,
        Some((target.clone(), expected_sel.clone()))
    );

    let rollback_btn = find_exact(&f2, "Revert Hunk").expect("Revert Hunk btn");
    let (_, out_rb) = run(click_evs(rollback_btn), &mut tab);
    assert_eq!(out_rb.rollback_hunk, Some((target, expected_sel)));
}

#[test]
fn cargo_lock_pure_deletion_diff_auto_scrolls_paints_red_and_highlights_commit_toml() {
    // 1. All 4 built-in themes must use a clearly red-tinted deletion background
    for &theme in ThemeKind::all() {
        let p = ThemePalette::for_theme(theme, 15.0);
        assert!(
            p.diff_del_bg.r() > p.diff_del_bg.g() && p.diff_del_bg.r() > p.diff_del_bg.b(),
            "Theme {theme:?} diff_del_bg {:?} should be visibly red-tinted",
            p.diff_del_bg
        );
    }

    // 2. Large Cargo.lock-shaped file (~700 lines) with pure deletions starting past line 600
    let mut head_lock =
        String::from("# This file is automatically @generated by Cargo.\nversion = 4\n\n");
    let mut wt_lock = head_lock.clone();
    for i in 0..120 {
        let block = format!(
            "[[package]]\nname = \"dep_{i:03}\"\nversion = \"1.0.0\"\ndependencies = [\n \"core_{i:03}\",\n]\n\n"
        );
        head_lock.push_str(&block);
        wt_lock.push_str(&block);
    }
    let _ = write!(
        head_lock,
        "[[package]]\nname = \"crag-syntax\"\nversion = \"0.1.0\"\ndependencies = [\n \"crag-core\",\n \"rayon\",\n \"regex\",\n \"serde\",\n]\n"
    );
    let _ = write!(
        wt_lock,
        "[[package]]\nname = \"crag-syntax\"\nversion = \"0.1.0\"\ndependencies = [\n \"crag-core\",\n \"serde\",\n]\n"
    );

    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);

    // Simulate a Git Log commit diff (`target_right_path: None`) with `syntax_path_hint`
    let mut tab = DiffTabState::new(DiffTabSpec {
        dedup_key: Some("commit:abc1234:Cargo.lock".into()),
        tab_title: "Diff: Cargo.lock (abc1234)".into(),
        tooltip: "Commit abc1234 — Cargo.lock".into(),
        left: DiffPaneSpec {
            label: "Parent".into(),
            text: &head_lock,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "abc1234".into(),
            text: &wt_lock,
            editable: false,
        },
        target_right_path: None,
    });
    tab.syntax_path_hint = Some(PathBuf::from("Cargo.lock"));

    assert_eq!(tab.cached_diff.changed_indices.len(), 1);
    let first_left_start = {
        let h = &tab.cached_diff.hunks[tab.cached_diff.changed_indices[0]];
        assert_eq!(h.kind, crag_vcs::HunkKind::Removed);
        assert!(h.left_start > 600);
        h.left_start
    };

    let full =
        crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = tab.show_in_tab(ui, &render_ctx(99, 1, true, &cfg, test_keymap(), &pal));
            });
        }));

    // Auto-scrolled straight to the first deletion hunk (~line 600+)
    assert!(
        tab.left_view.scroll_y > 5000.0 && tab.right_view.scroll_y > 5000.0,
        "Expected auto-scroll to deep first diff hunk, got left={} right={}",
        tab.left_view.scroll_y,
        tab.right_view.scroll_y
    );

    // Syntax cache resolved Cargo.lock via syntax_path_hint as TOML with String spans on `"rayon",`
    let (l_lang, _, l_snap) = tab.left_syntax_cache.as_ref().expect("left syntax cache");
    assert_eq!(*l_lang, LanguageId::Toml);
    assert!(
        l_snap.lines[first_left_start]
            .iter()
            .any(|s| s.kind == crag_syntax::TokenKind::String),
        "Deleted Cargo.lock dependency line should have TOML String syntax highlight"
    );

    // Painted shapes include red deletion row fills AND red seam/overview markers (`pal.error_color`)
    assert!(
        has_rect_fill(&full.shapes, pal.diff_del_bg),
        "Expected painted red diff_del_bg highlight for deleted lines"
    );
    assert!(
        has_rect_fill(&full.shapes, pal.error_color),
        "Expected painted red seam & scrollbar overview markers for pure deletions"
    );
}

#[test]
fn diff_tab_unified_soft_wrap_rendering_hover_apply_and_inline_edit() {
    let long_unchanged = "const UNCHANGED_HEADER: &str = \"a sufficiently long unchanged header line that wraps cleanly across multiple display segments in unified soft-wrap mode\";";
    let long_mod_left = "let payload_alpha = compute_value_before_refactor(first_argument_name, second_argument_name, third_argument_old_variant, fourth_argument_tail);";
    let long_mod_right = "let payload_beta = compute_value_after_refactor(first_argument_name, second_argument_name, third_argument_new_variant, fourth_argument_tail);";
    let long_removed = "// removed comment line that is intentionally quite long so that it also wraps onto a continuation segment without an editable right line";
    let long_added = "// added comment line that is intentionally quite long so that it also wraps onto a continuation segment with an editable right line";

    let left = format!("{long_unchanged}\n{long_mod_left}\n{long_removed}\nfooter_same\n");
    let right = format!("{long_unchanged}\n{long_mod_right}\n{long_added}\nfooter_same\n");

    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "Wrapped Unified".into(),
        tooltip: "tip".into(),
        left: DiffPaneSpec {
            label: "Old".into(),
            text: &left,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "New".into(),
            text: &right,
            editable: true,
        },
        target_right_path: Some(PathBuf::from("wrap.rs")),
    });
    st.unified_mode = true;
    st.view_overrides.soft_wrap = Some(true);
    st.view_overrides.show_line_numbers = Some(true);
    st.view_overrides.show_whitespaces = Some(true);
    assert!(
        st.cached_diff
            .hunks
            .iter()
            .any(|h| !h.left_inline.is_empty() && !h.right_inline.is_empty()),
        "expected inline word spans on wrapped modified lines"
    );

    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();

    let run = |events: Vec<Event>, s: &mut DiffTabState| -> (egui::FullOutput, DiffTabOutput) {
        let mut out = DiffTabOutput::default();
        let full =
            crate::test_support::discard_textures(ctx.run_ui(raw(events, 720.0, 700.0), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    out = s.show_in_tab(ui, &render_ctx(301, 1, true, &cfg, test_keymap(), &pal));
                });
            }));
        (full, out)
    };

    // Frame 1 triggers pending_scroll_to_first_hunk -> unified_scroll_to_hunk = Some(..),
    // and Frame 2 renders soft-wrapped rows.
    let _ = run(vec![], &mut st);
    let (f_wrap, _) = run(vec![], &mut st);

    // Explicit F7 in unified soft-wrap mode scrolls to hunk
    let _ = run(vec![key_ev(Key::F7, Modifiers::NONE)], &mut st);
    let (f_after_f7, _) = run(vec![], &mut st);

    // Hover an unchanged editable row in unified soft-wrap mode
    let unchanged_pos = find_text(&f_wrap, "UNCHANGED_HEADER").expect("unchanged wrapped line");
    let _ = run(vec![Event::PointerMoved(unchanged_pos)], &mut st);

    // Locate the soft-wrap unified hunk apply button (`>>`, left_to_right = true), hover then click
    let wrap_btns: Vec<Rect> =
        collect_small_square_rects_with_fill(&f_after_f7.shapes, pal.button_primary_bg)
            .into_iter()
            .filter(|r| r.center().y > 60.0 && r.center().x < 240.0)
            .collect();
    assert!(
        !wrap_btns.is_empty(),
        "expected unified soft-wrap apply button"
    );
    let btn_center = wrap_btns[0].center();
    let _ = run(vec![Event::PointerMoved(btn_center)], &mut st);
    let (_, out_apply_l2r) = run(click_evs(btn_center), &mut st);
    assert!(out_apply_l2r.clicked_focus);
    assert!(st.right_buf.text().contains("payload_alpha"));

    // Also render soft-wrap unified mode with left_editable = true, right_editable = false (R->L)
    st.right_buf.read_only = false;
    st.right_buf
        .replace_all_text(&right, &mut st.right_view.carets);
    st.left_editable = true;
    st.right_editable = false;
    st.left_buf.read_only = false;
    let _ = run(vec![Event::PointerMoved(Pos2::ZERO)], &mut st);
    let (f_r2l, _) = run(vec![], &mut st);
    let r2l_btns: Vec<Rect> =
        collect_small_square_rects_with_fill(&f_r2l.shapes, pal.button_primary_bg)
            .into_iter()
            .filter(|r| r.center().y > 60.0 && r.center().x < 240.0)
            .collect();
    assert!(!r2l_btns.is_empty(), "expected R->L soft-wrap apply button");
    let _ = run(vec![Event::PointerMoved(r2l_btns[0].center())], &mut st);
    let (_, out_apply_r2l) = run(click_evs(r2l_btns[0].center()), &mut st);
    assert!(out_apply_r2l.clicked_focus);
    assert!(st.left_buf.text().contains("payload_beta"));

    // Also render unified soft-wrap with line numbers hidden and highlights off
    st.view_overrides.show_line_numbers = Some(false);
    st.diff_opts.highlight = DiffHighlightMode::DoNotHighlight;
    let _ = run(vec![], &mut st);

    // Restore editable right pane and click an editable wrapped line to enter inline edit
    st.view_overrides.show_line_numbers = Some(true);
    st.diff_opts.highlight = DiffHighlightMode::HighlightWords;
    st.right_editable = true;
    st.left_editable = false;
    let (f_ready, _) = run(vec![Event::PointerMoved(Pos2::ZERO)], &mut st);
    let edit_pos = find_text(&f_ready, "UNCHANGED_HEADER").expect("editable wrapped line");
    let (_, out_start) = run(click_evs(edit_pos), &mut st);
    assert!(out_start.clicked_focus);
    assert!(st.editing_unified_line.is_some());

    // Render an idle editing frame (no Escape, no Enter, focus retained)
    let _ = run(vec![], &mut st);
    assert!(st.editing_unified_line.is_some());

    // Commit with unchanged text (Enter) -> closes editor without mutating right_buf version
    let ver_before = st.right_buf.version;
    let _ = run(vec![key_ev(Key::Enter, Modifiers::NONE)], &mut st);
    assert!(st.editing_unified_line.is_none());
    assert_eq!(st.right_buf.version, ver_before);
}
