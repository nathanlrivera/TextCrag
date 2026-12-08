use super::{make_ctx, raw, test_keymap};
use crate::popups::diff_and_merge::two_way_model::{
    DiffFileSeries, DiffPaneSpec, DiffTabSpec, DiffTabState,
};
use crate::theme::ThemePalette;
use crag_core::AppConfig;
use std::path::PathBuf;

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

    // Real 2-frame desktop click (PointerDown on Frame 1 blurs TextEdit and commits line 6,
    // PointerUp on Frame 2 arrives after recompute_diff_and_folds): the expanded unchanged
    // block must stay expanded across recompute so PointerUp still opens line 12!
    st.editing_unified_line = Some((6, "same_6_twoframe_edit".into()));
    let out_pre_2f = ctx.run(raw(vec![], 1280.0, 900.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let line12_pos2 =
        crate::test_support::find_text_pos(&out_pre_2f, "same_12").expect("same_12 visible");
    let _ = ctx.run(
        raw(
            vec![
                egui::Event::PointerMoved(line12_pos2),
                egui::Event::PointerButton {
                    pos: line12_pos2,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            1280.0,
            900.0,
        ),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(st.right_buf.text().contains("same_6_twoframe_edit\n"));
    assert!(st.editing_unified_line.is_none());
    let _ = ctx.run(
        raw(
            vec![egui::Event::PointerButton {
                pos: line12_pos2,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            1280.0,
            900.0,
        ),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert_eq!(
        st.editing_unified_line,
        Some((12, "same_12".into())),
        "real 2-frame desktop click inside an expanded unchanged block must not snap the block shut before PointerUp"
    );

    // Toggling collapse_unchanged off and back on collapses all unchanged blocks again.
    st.editing_unified_line = None;
    st.collapse_unchanged = false;
    st.recompute_diff_and_folds();
    st.collapse_unchanged = true;
    st.recompute_diff_and_folds();
    assert!(st.expanded_unified_hunks.is_empty());
}

#[test]
fn unified_cancelled_release_repaints_prev_clears_snapshot_and_swap_checks_diff_opts() {
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);

    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "snap_release.txt".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "a\nx\nb\nc\nd\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "snap_release.txt".into(),
            text: "a\nx\nB\nc\nD\n",
            editable: true,
        },
        target_right_path: Some(PathBuf::from("snap_release.txt")),
    });
    st.is_working_tree_git_diff = true;
    st.unified_mode = true;
    st.pending_scroll_to_first_hunk = false;
    let d_hunk_id = st
        .cached_diff
        .hunks
        .iter()
        .find(|h| h.left_start == 4 && h.left_end == 5)
        .expect("d->D")
        .id;
    st.set_staged_hunk_ids([d_hunk_id].into_iter().collect());
    st.current_diff_idx = 1; // d->D (staged)

    // 1. Cancelled 2-frame release in Unified mode must schedule an immediate repaint
    //    (not bypassed by an early return) so stale Unstage Hunk clears on the next frame.
    st.editing_unified_line = Some((4, "DD".into()));
    let _ = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let empty_pos = egui::Pos2::new(1000.0, 28.0);
    let _ = ctx.run(
        raw(
            vec![
                egui::Event::PointerMoved(empty_pos),
                egui::Event::PointerButton {
                    pos: empty_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            1280.0,
            800.0,
        ),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(st.same_frame_inline_commit.is_some());
    let out_release = ctx.run(
        raw(
            vec![egui::Event::PointerButton {
                pos: empty_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            1280.0,
            800.0,
        ),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert_eq!(
        out_release.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "Unified mode release frame with stale same_frame_inline_commit must request immediate repaint"
    );
    let out_settled = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    assert!(st.same_frame_inline_commit.is_none());
    assert!(crate::test_support::find_text_pos(&out_settled, "Stage Hunk").is_some());

    // 2. 2-frame click on Prev while editing line 0 clears same_frame_inline_commit immediately
    //    so Prev switching from staged d->D to unstaged b->B renders Stage Hunk, not Unstage Hunk.
    st.right_buf
        .replace_all_text("a\nx\nB\nc\nD\n", &mut st.right_view.carets);
    st.recompute_diff_and_folds();
    st.set_staged_hunk_ids([d_hunk_id].into_iter().collect());
    st.current_diff_idx = 1; // d->D (staged)
    st.editing_unified_line = Some((0, "A".into()));
    let out_before_prev = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let prev_pos = crate::test_support::find_text_pos(&out_before_prev, "Prev").expect("Prev btn");
    let _ = ctx.run(
        raw(
            vec![
                egui::Event::PointerMoved(prev_pos),
                egui::Event::PointerButton {
                    pos: prev_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            1280.0,
            800.0,
        ),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    let out_prev_up = ctx.run(
        raw(
            vec![egui::Event::PointerButton {
                pos: prev_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            1280.0,
            800.0,
        ),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(st.same_frame_inline_commit.is_none());
    assert!(
        crate::test_support::find_text_pos(&out_prev_up, "Stage Hunk").is_some(),
        "clicking Prev onto unstaged b->B must clear same_frame_inline_commit and render Stage Hunk"
    );

    // 3. swap_sides drops stashed staged_hunk_ids when diff_opts changed while swapped.
    let staged_d = st
        .cached_diff
        .hunks
        .iter()
        .find(|h| h.left_start == 4 && h.left_end == 5)
        .expect("d->D")
        .id;
    st.set_staged_hunk_ids([staged_d].into_iter().collect());
    st.swap_sides();
    st.diff_opts.ignore = crag_vcs::DiffIgnoreMode::IgnoreWhitespaces;
    st.swap_sides();
    assert!(
        st.staged_hunk_ids.is_empty(),
        "swap_sides must not restore stashed staged_hunk_ids when diff_opts changed while swapped"
    );
}

#[test]
fn refresh_if_clean_resets_expanded_and_staged_keyboard_clears_snapshot_and_anchor_survives_multiline_apply(
) {
    use std::fmt::Write as _;

    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);

    // 1. MEDIUM #3: refresh_if_clean() clears expanded_unified_hunks and staged_hunk_ids even
    //    when clean buffer versions stay (0, 0), and bumps refresh_epoch.
    let mut left_a = String::from("top_old\n");
    let mut right_a = String::from("top_new\n");
    for i in 1..=20 {
        let _ = writeln!(left_a, "blk_{i}");
        let _ = writeln!(right_a, "blk_{i}");
    }
    let mut st = DiffTabState::new(DiffTabSpec {
        dedup_key: Some("git_head:a.rs".into()),
        tab_title: "a.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: &left_a,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "a.rs".into(),
            text: &right_a,
            editable: true,
        },
        target_right_path: Some(PathBuf::from("a.rs")),
    });
    st.is_working_tree_git_diff = true;
    st.unified_mode = true;
    st.collapse_unchanged = true;
    st.recompute_diff_and_folds();
    let unch_idx = st
        .cached_diff
        .hunks
        .iter()
        .position(|h| h.kind == crag_vcs::HunkKind::Unchanged)
        .expect("unchanged hunk");
    st.expanded_unified_hunks.insert(unch_idx);
    st.set_staged_hunk_ids([0].into_iter().collect());
    let prev_epoch = st.refresh_epoch;

    st.refresh_if_clean(DiffTabSpec {
        dedup_key: Some("git_head:b.rs".into()),
        tab_title: "b.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: &left_a,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "b.rs".into(),
            text: &right_a,
            editable: true,
        },
        target_right_path: Some(PathBuf::from("b.rs")),
    });
    assert_eq!(st.refresh_epoch, prev_epoch + 1);
    assert!(
        st.expanded_unified_hunks.is_empty(),
        "refresh_if_clean must not leak expanded_unified_hunks into the newly loaded file"
    );
    assert!(
        st.staged_hunk_ids.is_empty(),
        "refresh_if_clean must clear stale staged_hunk_ids even when buffer versions reset to (0, 0)"
    );

    // 2. LOW #6 (Unified CollapsedBanner click): clicking banner clears same_frame_inline_commit
    //    and schedules an immediate repaint.
    let out_banner = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let banner_pos =
        crate::test_support::find_text_pos(&out_banner, "unchanged").expect("collapsed banner");
    let out_exp = ctx.run(
        raw(crate::test_support::click_at(banner_pos), 1280.0, 800.0),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = st.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(!st.expanded_unified_hunks.is_empty());
    assert_eq!(
        out_exp.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "clicking Unified CollapsedBanner must request immediate repaint"
    );

    // 3. LOW #5: F7 / F4 / Alt+Shift+Right clear same_frame_inline_commit and request repaint.
    let mut kst = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "kbd_snap.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "a\nx\nb\nc\nd\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "kbd_snap.rs".into(),
            text: "a\nx\nB\nc\nD\n",
            editable: true,
        },
        target_right_path: Some(PathBuf::from("kbd_snap.rs")),
    });
    kst.is_working_tree_git_diff = true;
    kst.unified_mode = true;
    kst.pending_scroll_to_first_hunk = false;
    kst.nav_series = Some(DiffFileSeries::WorkingTree {
        paths: vec![PathBuf::from("a.rs"), PathBuf::from("b.rs")],
        index: 0,
    });
    for (key, mods) in [
        (egui::Key::F7, egui::Modifiers::NONE),
        (egui::Key::F4, egui::Modifiers::NONE),
        (
            egui::Key::ArrowRight,
            egui::Modifiers {
                alt: true,
                shift: true,
                ..egui::Modifiers::NONE
            },
        ),
    ] {
        // Seed same_frame_inline_commit via an active inline edit committed on blur/enter first.
        kst.editing_unified_line = Some((0, format!("A_{key:?}")));
        let _ = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = kst.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        });
        let _ = ctx.run(
            raw(
                vec![
                    egui::Event::PointerMoved(egui::Pos2::new(1000.0, 28.0)),
                    egui::Event::PointerButton {
                        pos: egui::Pos2::new(1000.0, 28.0),
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                1280.0,
                800.0,
            ),
            |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    let _ = kst.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
                });
            },
        );
        assert!(kst.same_frame_inline_commit.is_some());
        let out_k = ctx.run(raw(vec![super::key_ev(key, mods)], 1280.0, 800.0), |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = kst.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        });
        assert!(
            kst.same_frame_inline_commit.is_none(),
            "shortcut {key:?} must clear same_frame_inline_commit"
        );
        assert_eq!(
            out_k.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            std::time::Duration::ZERO,
            "shortcut {key:?} clearing same_frame_inline_commit must request immediate repaint"
        );
    }

    // 4. LOW #7: Multi-line Added hunk removed via apply_hunk (left_to_right) shifts right line
    //    numbers up while left stays fixed; anchoring expanded blocks on left_start..left_end
    //    keeps block B expanded and block A collapsed!
    let mut left_m = String::new();
    let mut right_m = String::from("added_1\nadded_2\nadded_3\nadded_4\nadded_5\nadded_6\nadded_7\nadded_8\nadded_9\nadded_10\nadded_11\nadded_12\nadded_13\nadded_14\nadded_15\nadded_16\nadded_17\nadded_18\n");
    for i in 0..16 {
        let _ = writeln!(left_m, "block_a_{i}");
        let _ = writeln!(right_m, "block_a_{i}");
    }
    left_m.push_str("mid_old\n");
    right_m.push_str("mid_new\n");
    for i in 0..16 {
        let _ = writeln!(left_m, "block_b_{i}");
        let _ = writeln!(right_m, "block_b_{i}");
    }
    let mut mst = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "anchor.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: &left_m,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "anchor.rs".into(),
            text: &right_m,
            editable: true,
        },
        target_right_path: Some(PathBuf::from("anchor.rs")),
    });
    mst.unified_mode = true;
    mst.collapse_unchanged = true;
    mst.recompute_diff_and_folds();
    let unchanged_indices: Vec<usize> = mst
        .cached_diff
        .hunks
        .iter()
        .enumerate()
        .filter_map(|(i, h)| (h.kind == crag_vcs::HunkKind::Unchanged).then_some(i))
        .collect();
    assert_eq!(unchanged_indices.len(), 2);
    let block_b_old = unchanged_indices[1];
    mst.expanded_unified_hunks.insert(block_b_old); // expand ONLY block B, keep block A collapsed

    // Remove the 18-line Added hunk above block A -> shifts right lines up by 18!
    let added_hunk_idx = mst.cached_diff.changed_indices[0];
    assert!(mst.apply_hunk(added_hunk_idx, true, false));
    mst.recompute_diff_and_folds();
    let new_unchanged: Vec<usize> = mst
        .cached_diff
        .hunks
        .iter()
        .enumerate()
        .filter_map(|(i, h)| (h.kind == crag_vcs::HunkKind::Unchanged).then_some(i))
        .collect();
    assert_eq!(new_unchanged.len(), 2);
    assert!(
        !mst.expanded_unified_hunks.contains(&new_unchanged[0]),
        "block A must stay collapsed after multi-line Added hunk above it is removed"
    );
    assert!(
        mst.expanded_unified_hunks.contains(&new_unchanged[1]),
        "block B must stay expanded (anchored on left line range) after right lines shift up by 18"
    );

    // 5. MEDIUM #2 + LOW #3 (Side-by-Side direct pane edit & paired fold toggle request repaint):
    let mut sbs = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: "sbs_repaint.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: &left_a,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "sbs_repaint.rs".into(),
            text: &right_a,
            editable: true,
        },
        target_right_path: Some(PathBuf::from("sbs_repaint.rs")),
    });
    sbs.unified_mode = false;
    sbs.active_pane_right = true;
    sbs.collapse_unchanged = true;
    sbs.pending_scroll_to_first_hunk = false;
    sbs.recompute_diff_and_folds();
    let out_sbs0 = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = sbs.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });

    // Direct typing in right pane must request an immediate repaint so overlays/toolbar sync.
    let out_edit = ctx.run(
        raw(vec![egui::Event::Text("Z".into())], 1280.0, 800.0),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = sbs.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(sbs.right_buf.text().starts_with('Z'));
    assert_eq!(
        out_edit.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "Side-by-Side direct pane edit must request an immediate repaint"
    );

    // Clicking a paired unchanged fold pill in Side-by-Side mode mirrors into the sibling pane
    // AND requests an immediate repaint.
    let pill_pos = crate::test_support::find_text_pos(&out_sbs0, "unchanged lines")
        .expect("Side-by-Side unchanged fold pill");
    let _ = ctx.run(raw(vec![], 1280.0, 800.0), |c| {
        egui::CentralPanel::default().show(c, |ui| {
            let _ = sbs.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
        });
    });
    let out_fold = ctx.run(
        raw(crate::test_support::click_at(pill_pos), 1280.0, 800.0),
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let _ = sbs.show_in_tab(ui, 1, 1, true, &cfg, test_keymap(), &pal);
            });
        },
    );
    assert!(
        sbs.left_view.collapsed_folds.is_empty() && sbs.right_view.collapsed_folds.is_empty(),
        "clicking Side-by-Side unchanged fold pill must mirror expand to both panes"
    );
    assert_eq!(
        out_fold.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "Side-by-Side paired unchanged fold toggle must request an immediate repaint"
    );
}
