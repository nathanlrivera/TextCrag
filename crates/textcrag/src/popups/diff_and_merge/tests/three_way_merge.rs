use super::{
    click_evs, collect_small_square_rects_with_fill, find_exact, key_ev, make_ctx, raw, render_ctx,
    settle, test_keymap, test_pal,
};
use crate::popups::diff_and_merge::three_way_model::{MergeTabOutput, MergeTabState};
use crag_core::AppConfig;
use crag_syntax::LanguageId;
use crag_vcs::{MergeRegionKind, MergeResolution, ThreeWayDocument};
use egui::{Color32, Event, Key, Modifiers, Pos2, Rect, Vec2};
use std::path::PathBuf;

#[test]
fn three_way_merge_tab_auto_apply_f7_nav_crlf_and_buttons() {
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();

    // Open real 3-way conflict with CRLF line endings + separated clean ours, clean both same, conflict, and clean theirs
    let pad = "pad\r\n".repeat(60);
    let base = format!("line0\r\nsep1\r\nline1\r\nsep2\r\nline2\r\nsep3\r\nline3\r\n{pad}");
    let ours = format!(
        "line0_ours\r\nsep1\r\nline1_same\r\nsep2\r\nline2_conflict_ours\r\nsep3\r\nline3\r\n{pad}"
    );
    let theirs = format!(
        "line0\r\nsep1\r\nline1_same\r\nsep2\r\nline2_conflict_theirs\r\nsep3\r\nline3_theirs\r\n{pad}"
    );
    let doc = ThreeWayDocument::from_three_stages(Some(&base), Some(&ours), Some(&theirs));
    let mut tab = MergeTabState::new("src/conflict.rs".into(), doc, None);
    assert_eq!(tab.tab_title, "Merge: conflict.rs");
    assert_eq!(tab.unresolved_count(), 1);
    assert!(!tab.is_dirty());

    let run_tab = |events: Vec<Event>,
                   t: &mut MergeTabState|
     -> (egui::FullOutput, MergeTabOutput) {
        let mut out = MergeTabOutput::default();
        let full =
            crate::test_support::discard_textures(ctx.run_ui(raw(events, 1280.0, 800.0), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    out = t.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
                });
            }));
        (full, out)
    };

    let _ = run_tab(vec![], &mut tab);
    let (f1, _) = run_tab(vec![], &mut tab);

    // F7 and Shift+F7 conflict navigation
    let _ = run_tab(vec![key_ev(Key::F7, Modifiers::NONE)], &mut tab);
    let _ = run_tab(vec![key_ev(Key::F7, Modifiers::SHIFT)], &mut tab);

    // Click "Apply Non-Conflicting Changes"
    let auto_btn = find_exact(&f1, "Apply Non-Conflicting Changes").expect("Apply Non-Conflicting");
    let _ = run_tab(click_evs(auto_btn), &mut tab);
    assert!(tab.center_buf.text().contains("line0_ours"));
    assert!(tab.center_buf.text().contains("line3_theirs"));
    assert!(tab.is_dirty());

    // Synchronized scroll check (wheel over left pane syncs center & right panes)
    let _ = run_tab(
        vec![
            Event::PointerMoved(Pos2::new(150.0, 200.0)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -40.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            },
        ],
        &mut tab,
    );
    assert!(tab.left_view.scroll_y > 0.0);
    assert!((tab.center_view.scroll_y - tab.left_view.scroll_y).abs() < 0.5);
    assert!((tab.right_view.scroll_y - tab.left_view.scroll_y).abs() < 0.5);

    // Clicking "Apply & Mark Resolved" while a conflict is still pending MUST be rejected
    let apply_btn = find_exact(&f1, "Apply & Mark Resolved").expect("Apply & Mark Resolved");
    let (_, out_rejected) = run_tab(click_evs(apply_btn), &mut tab);
    assert!(
        out_rejected.apply_resolved.is_none(),
        "Apply & Mark Resolved must remain disabled while conflicts are unresolved"
    );

    // Resolve remaining conflict, then "Apply & Mark Resolved" returns CRLF-preserved resolved text!
    let conflict_ids: Vec<usize> = tab
        .doc
        .regions
        .iter()
        .filter(|r| r.kind == MergeRegionKind::Conflict)
        .map(|r| r.id)
        .collect();
    for cid in conflict_ids {
        tab.doc.resolve_region(cid, MergeResolution::AcceptedLeft);
    }
    tab.center_buf
        .replace_all_text(&tab.doc.center_result, &mut tab.center_view.carets);
    let (f_resolved, _) = run_tab(vec![], &mut tab);
    let apply_btn =
        find_exact(&f_resolved, "Apply & Mark Resolved").expect("Apply & Mark Resolved");
    let (_, out_apply) = run_tab(click_evs(apply_btn), &mut tab);
    let (rel, target, resolved) = out_apply.apply_resolved.expect("apply_resolved");
    assert_eq!(rel, "src/conflict.rs");
    assert!(target.is_none());
    assert!(
        resolved.contains("\r\n"),
        "MergeTabState must preserve original CRLF line endings"
    );

    // Cancel button emits close_tab
    let cancel_btn = find_exact(&f_resolved, "Cancel").expect("Cancel");
    let (_, out_cancel) = run_tab(click_evs(cancel_btn), &mut tab);
    assert!(out_cancel.apply_resolved.is_none());
    assert!(out_cancel.close_tab);

    // CLI output target mode renders "Save Resolved" button (disabled until conflicts resolved)
    let doc2 = ThreeWayDocument::from_three_blobs("a\n", "b\n", "c\n");
    let mut cli_tab = MergeTabState::new(
        "merged.rs".into(),
        doc2,
        Some(PathBuf::from("/tmp/merged.rs")),
    );
    let _ = run_tab(vec![], &mut cli_tab);
    let (f_cli, _) = run_tab(vec![], &mut cli_tab);
    let save_btn = find_exact(&f_cli, "Save Resolved").expect("Save Resolved");
    let (_, out_cli_blocked) = run_tab(click_evs(save_btn), &mut cli_tab);
    assert!(
        out_cli_blocked.apply_resolved.is_none(),
        "Save Resolved must reject pending conflicts"
    );

    let cli_conflict_ids: Vec<usize> = cli_tab
        .doc
        .regions
        .iter()
        .filter(|r| r.kind == MergeRegionKind::Conflict)
        .map(|r| r.id)
        .collect();
    for cid in cli_conflict_ids {
        cli_tab
            .doc
            .resolve_region(cid, MergeResolution::AcceptedLeft);
    }
    cli_tab
        .center_buf
        .replace_all_text(&cli_tab.doc.center_result, &mut cli_tab.center_view.carets);
    let (f_cli_ready, _) = run_tab(vec![], &mut cli_tab);
    let save_btn = find_exact(&f_cli_ready, "Save Resolved").expect("Save Resolved");
    let (_, out_cli) = run_tab(click_evs(save_btn), &mut cli_tab);
    let (_, target_opt, _) = out_cli.apply_resolved.expect("cli apply_resolved");
    assert_eq!(target_opt, Some(PathBuf::from("/tmp/merged.rs")));
}

#[test]
fn three_way_merge_channel_buttons_resolve_all_four_actions_and_scroll_sync() {
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();

    // 4 separate conflicts so we can click each of the 4 channel buttons (Accept Left, Ignore, Accept Right, Accept Both)
    let base = "c0\nsep0\nc1\nsep1\nc2\nsep2\nc3\nsep3\n";
    let ours = "c0_L\nsep0\nc1_L\nsep1\nc2_L\nsep2\nc3_L\nsep3\n";
    let theirs = "c0_R\nsep0\nc1_R\nsep1\nc2_R\nsep2\nc3_R\nsep3\n";

    let mut dlg = MergeTabState::new(
        "merge.rs".into(),
        ThreeWayDocument::from_three_blobs(base, ours, theirs),
        None,
    );

    let show_merge = |ui: &mut egui::Ui, m: &mut MergeTabState| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = m.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &pal));
        });
    };

    let (f0, ()) = settle(&ctx, 1280.0, 800.0, |ui| show_merge(ui, &mut dlg));

    // Each conflict row has 4 square channel buttons ordered left-to-right:
    // [0] Accept Left (ch1 left), [1] Ignore (ch1 right), [2] Accept Right (ch2 left), [3] Accept Both (ch2 right)
    let ign_col = Color32::from_rgb(0x66, 0x6A, 0x6E);
    for btn_col in 0..4 {
        let (f_cur, ()) = settle(&ctx, 1280.0, 800.0, |ui| show_merge(ui, &mut dlg));
        let mut sq: Vec<Rect> = Vec::new();
        fn visit_merge_btns(
            s: &egui::Shape,
            p_bg: Color32,
            ign: Color32,
            add: Color32,
            min_y: f32,
            out: &mut Vec<Rect>,
        ) {
            match s {
                egui::Shape::Rect(rs) => {
                    let sz = rs.rect.size();
                    if sz.x >= 14.0
                        && sz.x <= 24.0
                        && (sz.x - sz.y).abs() <= 1.0
                        && rs.rect.center().y > min_y
                        && (rs.fill == p_bg || rs.fill == ign || rs.fill == add)
                    {
                        out.push(rs.rect);
                    }
                }
                egui::Shape::Vec(v) => {
                    for x in v {
                        visit_merge_btns(x, p_bg, ign, add, min_y, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &f_cur.shapes {
            visit_merge_btns(
                &cs.shape,
                pal.button_primary_bg,
                ign_col,
                pal.vcs_added,
                55.0,
                &mut sq,
            );
        }
        sq.sort_by(|a, b| {
            a.min
                .y
                .partial_cmp(&b.min.y)
                .unwrap()
                .then_with(|| a.min.x.partial_cmp(&b.min.x).unwrap())
        });
        // Take the top pending conflict's 4 buttons (sorted by X)
        let top_y = sq[0].min.y;
        let mut row_btns: Vec<Rect> = sq
            .into_iter()
            .filter(|r| (r.min.y - top_y).abs() < 4.0)
            .collect();
        row_btns.sort_by(|a, b| a.min.x.partial_cmp(&b.min.x).unwrap());
        assert_eq!(
            row_btns.len(),
            4,
            "expected 4 merge buttons on top conflict"
        );
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw(click_evs(row_btns[btn_col].center()), 1280.0, 800.0),
            |ui| show_merge(ui, &mut dlg),
        ));
    }

    assert_eq!(dlg.doc.unresolved_conflict_count(), 0);
    let merged = dlg.center_buf.text();
    assert!(merged.contains("c0_L"));
    assert!(merged.contains("c2_R"));
    assert!(merged.contains("c3_L\nc3_R"));

    // Also exercise scroll sync from center and right panes
    let _ = f0;
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(
            vec![
                Event::PointerMoved(Pos2::new(640.0, 400.0)),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, -30.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: Modifiers::NONE,
                },
            ],
            1280.0,
            800.0,
        ),
        |ui| show_merge(ui, &mut dlg),
    ));
}

#[test]
fn three_way_merge_toolbar_nav_pane_clicks_scroll_sync_mark_saved_and_hover() {
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();

    let pad = "pad\n".repeat(60);
    let base = format!("c0\nsep\nc1\n{pad}");
    let ours = format!("c0_L\nsep\nc1_L\n{pad}");
    let theirs = format!("c0_R\nsep\nc1_R\n{pad}");
    let mut tab = MergeTabState::new(
        "src/m.rs".into(),
        ThreeWayDocument::from_three_blobs(&base, &ours, &theirs),
        None,
    );

    let run = |events: Vec<Event>,
               w: f32,
               h: f32,
               m: &mut MergeTabState|
     -> (egui::FullOutput, MergeTabOutput) {
        let mut out = MergeTabOutput::default();
        let full = crate::test_support::discard_textures(ctx.run_ui(raw(events, w, h), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                out = m.show_in_tab(ui, &render_ctx(401, 1, true, &cfg, test_keymap(), &pal));
            });
        }));
        (full, out)
    };

    // Tiny viewport early return
    let _ = run(vec![], 40.0, 40.0, &mut tab);

    let _ = run(vec![], 1280.0, 800.0, &mut tab);
    let (f0, _) = run(vec![], 1280.0, 800.0, &mut tab);

    // Click Prev and Next toolbar buttons
    let prev_btn = find_exact(&f0, "Prev").expect("Prev toolbar button");
    let (_, o_prev) = run(click_evs(prev_btn), 1280.0, 800.0, &mut tab);
    assert!(o_prev.clicked_focus);
    let next_btn = find_exact(&f0, "Next").expect("Next toolbar button");
    let (_, o_next) = run(click_evs(next_btn), 1280.0, 800.0, &mut tab);
    assert!(o_next.clicked_focus);

    // Click inside Left, Center, and Right panes to trigger clicked_focus on all 3 viewports
    for px in [180.0_f32, 640.0, 1100.0] {
        let (_, oc) = run(click_evs(Pos2::new(px, 320.0)), 1280.0, 800.0, &mut tab);
        assert!(oc.clicked_focus);
    }

    // Scroll sync driven from center pane and from right pane
    let _ = run(
        vec![
            Event::PointerMoved(Pos2::new(640.0, 320.0)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -60.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            },
        ],
        1280.0,
        800.0,
        &mut tab,
    );
    assert!(tab.center_view.scroll_y > 0.0);
    assert!((tab.left_view.scroll_y - tab.center_view.scroll_y).abs() < 0.5);
    assert!((tab.right_view.scroll_y - tab.center_view.scroll_y).abs() < 0.5);

    let prev_sy = tab.right_view.scroll_y;
    let _ = run(
        vec![
            Event::PointerMoved(Pos2::new(1100.0, 320.0)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -40.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            },
        ],
        1280.0,
        800.0,
        &mut tab,
    );
    assert!(tab.right_view.scroll_y > prev_sy);
    assert!((tab.left_view.scroll_y - tab.right_view.scroll_y).abs() < 0.5);
    assert!((tab.center_view.scroll_y - tab.right_view.scroll_y).abs() < 0.5);

    // Scroll back to top and hover all 4 merge channel buttons (Accept Left, Ignore, Accept Right, Accept Both)
    tab.left_view.scroll_y = 0.0;
    tab.center_view.scroll_y = 0.0;
    tab.right_view.scroll_y = 0.0;
    let (f_top, _) = run(
        vec![Event::PointerMoved(Pos2::ZERO)],
        1280.0,
        800.0,
        &mut tab,
    );
    let ign_col = Color32::from_rgb(0x66, 0x6A, 0x6E);
    let mut btns: Vec<Rect> = Vec::new();
    for fill in [pal.button_primary_bg, ign_col, pal.vcs_added] {
        btns.extend(
            collect_small_square_rects_with_fill(&f_top.shapes, fill)
                .into_iter()
                .filter(|r| r.center().y > 55.0),
        );
    }
    btns.sort_by(|a, b| {
        a.min
            .y
            .partial_cmp(&b.min.y)
            .unwrap()
            .then_with(|| a.min.x.partial_cmp(&b.min.x).unwrap())
    });
    let top_y = btns[0].min.y;
    let row_btns: Vec<Rect> = btns
        .into_iter()
        .filter(|r| (r.min.y - top_y).abs() < 4.0)
        .collect();
    assert_eq!(row_btns.len(), 4);
    for r in &row_btns {
        let _ = run(
            vec![Event::PointerMoved(r.center())],
            1280.0,
            800.0,
            &mut tab,
        );
    }

    // mark_saved resets is_dirty after center_buf mutation
    tab.center_buf
        .replace_all_text("edited\n", &mut tab.center_view.carets);
    assert!(tab.is_dirty());
    tab.mark_saved();
    assert!(!tab.is_dirty());

    // Resolve all conflicts, then jump_conflict falls back to all conflict regions
    let conflict_ids: Vec<usize> = tab
        .doc
        .regions
        .iter()
        .filter(|r| r.kind == MergeRegionKind::Conflict)
        .map(|r| r.id)
        .collect();
    for rid in conflict_ids {
        tab.doc.resolve_region(rid, MergeResolution::AcceptedLeft);
    }
    assert_eq!(tab.unresolved_count(), 0);
    assert!(tab.jump_conflict(true, 18.0));

    // Document with zero conflicts -> jump_conflict returns false
    let mut clean_tab = MergeTabState::new(
        "clean.rs".into(),
        ThreeWayDocument::from_three_blobs("same\n", "same\n", "same\n"),
        None,
    );
    assert!(!clean_tab.jump_conflict(true, 18.0));
}

#[test]
fn three_way_merge_detects_shebang_language_for_extensionless_files() {
    // 1. Extensionless Python script with shebang on line 0
    let py_doc = ThreeWayDocument::from_three_blobs(
        "#!/usr/bin/env python3\nprint('base')\n",
        "#!/usr/bin/env python3\nprint('ours')\n",
        "#!/usr/bin/env python3\nprint('theirs')\n",
    );
    let mut py_tab = MergeTabState::new("bin/deploy".into(), py_doc, None);
    assert_eq!(py_tab.detect_language(), LanguageId::Python);

    // Rendering populates syntax caches with Python language instead of PlainText
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 800.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = py_tab.show_in_tab(ui, &render_ctx(801, 1, true, &cfg, test_keymap(), &pal));
        });
    }));
    assert_eq!(
        py_tab.left_syntax_cache.as_ref().unwrap().0,
        LanguageId::Python
    );
    assert_eq!(
        py_tab.center_syntax_cache.as_ref().unwrap().0,
        LanguageId::Python
    );
    assert_eq!(
        py_tab.right_syntax_cache.as_ref().unwrap().0,
        LanguageId::Python
    );

    // 2. Empty base (center starts empty) falls back to left/right shebang (Bash)
    let sh_doc = ThreeWayDocument::from_three_stages(
        None,
        Some("#!/bin/bash\necho ours\n"),
        Some("#!/bin/bash\necho theirs\n"),
    );
    let sh_tab = MergeTabState::new("scripts/run".into(), sh_doc, None);
    assert_eq!(sh_tab.detect_language(), LanguageId::Bash);
}

#[test]
fn three_way_merge_model_resolve_and_auto_apply_sync_center_edits() {
    let base = "a\nsep1\nb\nsep2\nc\n";
    let ours = "a_ours\nsep1\nb_L\nsep2\nc\n";
    let theirs = "a\nsep1\nb_R\nsep2\nc_theirs\n";
    let mut tab = MergeTabState::new(
        "src/m.rs".into(),
        ThreeWayDocument::from_three_blobs(base, ours, theirs),
        None,
    );
    assert!(!tab.can_resolve());
    assert_eq!(tab.unresolved_count(), 1);
    assert!(tab.pending_count() >= 2);

    // Manual edit in center_buf before applying non-conflicting changes is preserved via sync
    let edited = tab.center_buf.text().replace("sep1", "sep1_manual");
    tab.center_buf
        .replace_all_text(&edited, &mut tab.center_view.carets);
    let applied = tab.apply_non_conflicting_changes();
    assert!(applied >= 2);
    assert!(tab.center_buf.text().contains("sep1_manual"));
    assert!(tab.center_buf.text().contains("a_ours"));
    assert!(tab.center_buf.text().contains("c_theirs"));
    assert!(!tab.can_resolve());

    let cid = tab
        .doc
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap()
        .id;
    assert!(tab.resolve_region(cid, MergeResolution::AcceptedRight));
    assert!(tab.can_resolve());
    assert!(tab.center_buf.text().contains("b_R"));
}

#[test]
fn three_way_merge_hc_ignore_button_fill_and_mac_cmd_f7_guard() {
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let hc_pal = crate::theme::ThemePalette::for_theme(crag_core::ThemeKind::HighContrast, 15.0);
    let pad = "line\n".repeat(40);
    let base = format!("c0\n{pad}c1\n");
    let ours = format!("c0_L\n{pad}c1_L\n");
    let theirs = format!("c0_R\n{pad}c1_R\n");
    let mut tab = MergeTabState::new(
        "hc_merge.rs".into(),
        ThreeWayDocument::from_three_blobs(&base, &ours, &theirs),
        None,
    );

    let (full, ()) = settle(&ctx, 1280.0, 800.0, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = tab.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &hc_pal));
        });
    });
    assert!(
        !collect_small_square_rects_with_fill(&full.shapes, hc_pal.surface_raised).is_empty(),
        "High Contrast 3-way Ignore button must use pal.surface_raised fill for AAA contrast"
    );
    assert!(
        collect_small_square_rects_with_fill(&full.shapes, Color32::from_rgb(0x66, 0x6A, 0x6E))
            .is_empty(),
        "High Contrast 3-way Ignore button must not use low-contrast gray #666A6E"
    );

    // Cmd+F7 (`mac_cmd`) must NOT advance conflict scroll
    let scroll_before = tab.center_view.scroll_y;
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(
            vec![key_ev(
                Key::F7,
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
                let _ = tab.show_in_tab(ui, &render_ctx(1, 1, true, &cfg, test_keymap(), &hc_pal));
            });
        },
    ));
    assert!(
        (tab.center_view.scroll_y - scroll_before).abs() < 0.01,
        "Cmd+F7 (mac_cmd) must not jump conflicts in 3-way merge"
    );
}

#[test]
fn three_way_merge_resolution_non_conflicting_cancel_and_unequal_scroll_sync() {
    let ctx = make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal();

    let assert_three_way_repaint_and_settle =
        |tab: &mut MergeTabState, tab_id: u64, label: &str| {
            let mut causes = Vec::new();
            let _ = crate::test_support::discard_textures(ctx.run_ui(
                raw(vec![], 1280.0, 800.0),
                |ui| {
                    let c = ui.ctx();
                    causes = c
                        .repaint_causes()
                        .into_iter()
                        .map(|cause| format!("{cause:?}").replace('\\', "/"))
                        .collect();
                    egui::CentralPanel::default().show(ui, |ui| {
                        let _ = tab.show_in_tab(
                            ui,
                            &render_ctx(tab_id, 1, true, &cfg, test_keymap(), &pal),
                        );
                    });
                },
            ));
            assert!(
                causes.iter().any(|c| c.contains("three_way_ui.rs")),
                "{label}: follow-up frame must cite three_way_ui.rs in repaint_causes, got {causes:?}"
            );
            let idle = crate::test_support::discard_textures(ctx.run_ui(
                raw(vec![], 1280.0, 800.0),
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let _ = tab.show_in_tab(
                            ui,
                            &render_ctx(tab_id, 1, true, &cfg, test_keymap(), &pal),
                        );
                    });
                },
            ));
            assert!(
                idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                    > std::time::Duration::ZERO,
                "{label}: must settle without a repaint loop"
            );
        };

    // 1. Apply Non-Conflicting Changes requests immediate repaint and updates can_resolve same frame.
    let mut tab_nc = MergeTabState::new(
        "src/nc.rs".into(),
        ThreeWayDocument::from_three_blobs("a\nb\n", "a\nB_left\n", "a\nb\n"),
        None,
    );
    assert!(!tab_nc.can_resolve());
    let (f0, _) = settle(&ctx, 1280.0, 800.0, |ui| {
        egui::CentralPanel::default()
            .show(ui, |ui| {
                tab_nc.show_in_tab(ui, &render_ctx(501, 1, true, &cfg, test_keymap(), &pal))
            })
            .inner
    });
    let apply_nc_pos =
        find_exact(&f0, "Apply Non-Conflicting Changes").expect("Apply Non-Conflicting button");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(click_evs(apply_nc_pos), 1280.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ =
                    tab_nc.show_in_tab(ui, &render_ctx(501, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(tab_nc.can_resolve());
    assert_three_way_repaint_and_settle(&mut tab_nc, 501, "Apply Non-Conflicting Changes");

    // 2. Channel resolution button (`Accept Left`) & `Cancel` button both request immediate repaint.
    let mut tab_c = MergeTabState::new(
        "src/conf.rs".into(),
        ThreeWayDocument::from_three_blobs("a\nb\n", "a\nL\n", "a\nR\n"),
        None,
    );
    let (fc0, _) = settle(&ctx, 1280.0, 800.0, |ui| {
        egui::CentralPanel::default()
            .show(ui, |ui| {
                tab_c.show_in_tab(ui, &render_ctx(502, 1, true, &cfg, test_keymap(), &pal))
            })
            .inner
    });
    let acc_l_rects = collect_small_square_rects_with_fill(&fc0.shapes, pal.button_primary_bg);
    let acc_l_pos = acc_l_rects
        .first()
        .expect("channel Accept Left button")
        .center();
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(click_evs(acc_l_pos), 1280.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = tab_c.show_in_tab(ui, &render_ctx(502, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(tab_c.can_resolve());
    assert_three_way_repaint_and_settle(&mut tab_c, 502, "3-way channel Accept Left");

    let cancel_pos = find_exact(&fc0, "Cancel").expect("Cancel button");
    let mut cancel_out = MergeTabOutput::default();
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(click_evs(cancel_pos), 1280.0, 800.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                cancel_out =
                    tab_c.show_in_tab(ui, &render_ctx(502, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    assert!(cancel_out.close_tab);
    assert_three_way_repaint_and_settle(&mut tab_c, 502, "3-way Cancel button");

    // 3. Unequal-height 3-way scroll sync: scrolling long Left past short Center's max_scroll_y
    //    must clamp Center cleanly without snapping Left back or entering a 0ms repaint loop.
    let base_short = (0..15).map(|i| format!("b_{i}\n")).collect::<String>();
    let long_side = (0..100).map(|i| format!("l_{i}\n")).collect::<String>();
    let mut tab_uneq = MergeTabState::new(
        "src/unequal.rs".into(),
        ThreeWayDocument::from_three_blobs(&base_short, &long_side, &long_side),
        None,
    );
    tab_uneq
        .center_buf
        .replace_all_text(&base_short, &mut tab_uneq.center_view.carets);
    let ctx_uneq = make_ctx();
    let _ =
        crate::test_support::discard_textures(ctx_uneq.run_ui(raw(vec![], 1200.0, 560.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ =
                    tab_uneq.show_in_tab(ui, &render_ctx(503, 1, true, &cfg, test_keymap(), &pal));
            });
        }));
    let left_pt = Pos2::new(180.0, 260.0);
    let wheel_down = vec![
        Event::PointerMoved(left_pt),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -700.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        },
    ];
    let _ = crate::test_support::discard_textures(ctx_uneq.run_ui(
        raw(wheel_down, 1200.0, 560.0),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ =
                    tab_uneq.show_in_tab(ui, &render_ctx(503, 1, true, &cfg, test_keymap(), &pal));
            });
        },
    ));
    for _ in 0..25 {
        let _ = crate::test_support::discard_textures(ctx_uneq.run_ui(
            raw(vec![], 1200.0, 560.0),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = tab_uneq
                        .show_in_tab(ui, &render_ctx(503, 1, true, &cfg, test_keymap(), &pal));
                });
            },
        ));
        if ctx_uneq.input(|i| i.smooth_scroll_delta.length() < 0.01) {
            break;
        }
    }
    let mut settled_delay = std::time::Duration::ZERO;
    for _ in 0..3 {
        let out = crate::test_support::discard_textures(ctx_uneq.run_ui(
            raw(vec![], 1200.0, 560.0),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = tab_uneq
                        .show_in_tab(ui, &render_ctx(503, 1, true, &cfg, test_keymap(), &pal));
                });
            },
        ));
        settled_delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    }
    assert!(
        tab_uneq.left_view.scroll_y >= 600.0 && tab_uneq.right_view.scroll_y >= 600.0,
        "long Left and Right panes must stay scrolled past short Center without snap-back: left={} center={} right={}",
        tab_uneq.left_view.scroll_y,
        tab_uneq.center_view.scroll_y,
        tab_uneq.right_view.scroll_y
    );
    assert!(
        tab_uneq.center_view.scroll_y < tab_uneq.left_view.scroll_y,
        "short Center pane must stay clamped below long Left's scroll_y: center={} left={}",
        tab_uneq.center_view.scroll_y,
        tab_uneq.left_view.scroll_y
    );
    assert!(
        settled_delay > std::time::Duration::ZERO,
        "unequal-height 3-way scroll sync must settle without a 0ms repaint loop (got {settled_delay:?})"
    );
}

#[test]
fn three_way_ui_culls_offscreen_conflict_connectors_and_buttons() {
    let pad = "pad\n".repeat(150);
    let base = format!("{pad}base_conflict\n");
    let ours = format!("{pad}ours_conflict\n");
    let theirs = format!("{pad}theirs_conflict\n");
    let doc = ThreeWayDocument::from_three_stages(Some(&base), Some(&ours), Some(&theirs));
    let mut tab = MergeTabState::new("src/conflict_cull.rs".into(), doc, None);
    let cfg = AppConfig::default();
    let pal = test_pal();
    let ctx = make_ctx();

    let out_top =
        crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 400.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = tab.show_in_tab(ui, &render_ctx(504, 1, true, &cfg, test_keymap(), &pal));
            });
        }));
    assert!(
        collect_small_square_rects_with_fill(&out_top.shapes, pal.button_primary_bg).is_empty(),
        "off-screen conflict connectors/buttons at line 150 must be culled when scrolled to line 0"
    );

    let scroll_bottom = 140.0 * 18.0;
    tab.left_view.scroll_y = scroll_bottom;
    tab.center_view.scroll_y = scroll_bottom;
    tab.right_view.scroll_y = scroll_bottom;
    let out_bottom =
        crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1280.0, 400.0), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = tab.show_in_tab(ui, &render_ctx(504, 1, true, &cfg, test_keymap(), &pal));
            });
        }));
    assert!(
        !collect_small_square_rects_with_fill(&out_bottom.shapes, pal.button_primary_bg).is_empty(),
        "conflict accept buttons must paint once scrolled into view"
    );
}

#[test]
fn three_way_center_edit_syncs_conflict_regions_and_jump_conflict_lands_on_shifted_line() {
    let prefix: String = (0..10).map(|i| format!("ctx_{i}\n")).collect();
    let base = format!("{prefix}base_line\n");
    let ours = format!("{prefix}ours_line\n");
    let theirs = format!("{prefix}theirs_line\n");
    let doc = ThreeWayDocument::from_three_stages(Some(&base), Some(&ours), Some(&theirs));
    let mut tab = MergeTabState::new("src/shifted.rs".into(), doc, None);

    // Initially, conflict starts at center line 10.
    let initial_conflict = tab
        .doc
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .expect("conflict region present");
    assert_eq!(initial_conflict.center_range.0, 10);

    // Insert 5 new lines above the conflict in the editable center buffer without resolving.
    let updated = format!("a\nb\nc\nd\ne\n{}", tab.center_buf.text());
    tab.center_buf
        .replace_all_text(&updated, &mut tab.center_view.carets);
    assert!(tab.jump_conflict(true, 18.0));

    let shifted_conflict = tab
        .doc
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .expect("shifted conflict region present");
    assert_eq!(shifted_conflict.center_range.0, 15);
    assert!(
        (tab.center_view.scroll_y - 11.0 * 18.0).abs() < 0.01,
        "jump_conflict should scroll center pane to shifted conflict line 15 ((15-4)*18=198), got {}",
        tab.center_view.scroll_y
    );
}
