use super::*;
use crag_core::BufferId;
use crag_syntax::{analyze_document, FoldKind};
use crag_vcs::HunkKind;
use egui::{Color32, Event, Modifiers, PointerButton, Pos2, Rect};
use std::fmt::Write;

#[test]
fn editor_viewport_gutters_folds_vcs_blame_and_log() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        show_whitespaces: true,
        show_indent_guides: true,
        show_hard_wrap_guide: true,
        soft_wrap: true,
        ..Default::default()
    };
    let pal = test_pal(true);

    let mut src = String::from("fn outer() {\n\tlet color = \"#FF5500\";\n");
    for i in 0..40 {
        let _ = writeln!(src, "    let v{i} = ({i});");
    }
    src.push_str("}\n");

    let mut buf = TextBuffer::from_str(BufferId(12), "app.log", &src);
    buf.is_large_file = true;
    buf.disk_len = 5 * 1024 * 1024;
    buf.follow_tail = true;

    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);

    let dummy_sel = |ls: usize, le: usize| crag_vcs::HunkSelection {
        left_start: ls,
        left_end: le,
        right_start: ls,
        right_end: le,
        left_lines: Vec::new(),
        right_lines: Vec::new(),
        left_snapshot_hash: 0,
        right_snapshot_hash: 0,
    };
    let gutter_hunks = vec![
        GutterHunk {
            id: 1,
            kind: HunkKind::Added,
            start_line: 1,
            end_line: 2,
            original_lines: vec!["// old line".into()],
            selection: dummy_sel(1, 2),
        },
        GutterHunk {
            id: 2,
            kind: HunkKind::Modified,
            start_line: 2,
            end_line: 3,
            original_lines: vec!["let old = 0;".into()],
            selection: dummy_sel(2, 3),
        },
        GutterHunk {
            id: 3,
            kind: HunkKind::Removed,
            start_line: 3,
            end_line: 3,
            original_lines: vec!["// deleted".into()],
            selection: dummy_sel(3, 3),
        },
    ];
    let blame_lines: Vec<BlameLine> = (0..buf.len_lines())
        .map(|i| BlameLine {
            line_1based: i + 1,
            short_oid: "abc1234".into(),
            oid: "abc1234567890".into(),
            author: "Dev".into(),
            date_str: "2026-01-01".into(),
            summary: "Init".into(),
        })
        .collect();

    let mut diff_ov = DiffLineOverlay::default();
    diff_ov.line_bgs.insert(1, pal.diff_add_bg);
    diff_ov.inline_spans.insert(
        1,
        (
            pal.diff_inline_add,
            vec![InlineSpan {
                start_char: 0,
                end_char: 4,
            }],
        ),
    );

    let mut view = EditorViewState {
        show_blame: true,
        carets: CaretSet::single(buf.line_col_to_char(2, 13)), // on '(' for matching brace!
        active_vcs_popup_hunk: Some(2),
        ..Default::default()
    };

    let mut t = 1.0;
    let mut out = EditorViewportOutcome::default();

    // Render with all overlays, blame, large file banner, and VCS popup
    let f1 = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], t), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let vp = EditorViewportContext {
                cfg: &cfg,
                keymap: test_keymap(),
                pal: &pal,
                snap: &snap,
                gutter_hunks: &gutter_hunks,
                blame_lines: &blame_lines,
                diff_overlay: Some(&diff_ov),
                can_show_git_history: false,
                is_focused: true,
                allow_input: false,
                compact_embed: false,
            };
            out = show_editor_viewport(ui, "full_vp", &mut buf, &mut view, &vp);
        });
    }));

    // Click "Follow Tail: ON" banner button
    let tail_btn = find_exact(&f1, "Follow Tail: ON").expect("Follow Tail btn");
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(
            click_evs(tail_btn, PointerButton::Primary, Modifiers::NONE),
            t,
        ),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp = EditorViewportContext {
                    cfg: &cfg,
                    keymap: test_keymap(),
                    pal: &pal,
                    snap: &snap,
                    gutter_hunks: &gutter_hunks,
                    blame_lines: &blame_lines,
                    diff_overlay: None,
                    can_show_git_history: false,
                    is_focused: true,
                    allow_input: false,
                    compact_embed: false,
                };
                out = show_editor_viewport(ui, "full_vp", &mut buf, &mut view, &vp);
            });
        },
    ));
    assert!(out.toggle_follow_tail);

    // Click VCS popup buttons: Copy Old, Stage File, Rollback
    if let Some(copy_old) = find_exact(&f1, "Copy Old") {
        t += 0.1;
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw(
                click_evs(copy_old, PointerButton::Primary, Modifiers::NONE),
                t,
            ),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let vp = EditorViewportContext {
                        cfg: &cfg,
                        keymap: test_keymap(),
                        pal: &pal,
                        snap: &snap,
                        gutter_hunks: &gutter_hunks,
                        blame_lines: &blame_lines,
                        diff_overlay: None,
                        can_show_git_history: false,
                        is_focused: true,
                        allow_input: false,
                        compact_embed: false,
                    };
                    out = show_editor_viewport(ui, "full_vp", &mut buf, &mut view, &vp);
                });
            },
        ));
        assert_eq!(out.copy_old_text.as_deref(), Some("let old = 0;"));
    }
    if let Some(rb) = find_exact(&f1, "Revert") {
        t += 0.1;
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw(click_evs(rb, PointerButton::Primary, Modifiers::NONE), t),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let vp = EditorViewportContext {
                        cfg: &cfg,
                        keymap: test_keymap(),
                        pal: &pal,
                        snap: &snap,
                        gutter_hunks: &gutter_hunks,
                        blame_lines: &blame_lines,
                        diff_overlay: None,
                        can_show_git_history: false,
                        is_focused: true,
                        allow_input: false,
                        compact_embed: false,
                    };
                    out = show_editor_viewport(ui, "full_vp", &mut buf, &mut view, &vp);
                });
            },
        ));
        assert_eq!(out.rollback_hunk.as_ref().map(|s| s.left_start), Some(2));
    }

    // Click a blame gutter row -> jump_to_commit_oid
    if let Some(blame_pos) = find_text(&f1, "2026-01-01  Dev") {
        t += 0.1;
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw(
                click_evs(blame_pos, PointerButton::Primary, Modifiers::NONE),
                t,
            ),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let vp = EditorViewportContext {
                        cfg: &cfg,
                        keymap: test_keymap(),
                        pal: &pal,
                        snap: &snap,
                        gutter_hunks: &gutter_hunks,
                        blame_lines: &blame_lines,
                        diff_overlay: None,
                        can_show_git_history: false,
                        is_focused: true,
                        allow_input: false,
                        compact_embed: false,
                    };
                    out = show_editor_viewport(ui, "full_vp", &mut buf, &mut view, &vp);
                });
            },
        ));
        assert_eq!(out.jump_to_commit_oid.as_deref(), Some("abc1234567890"));
    }

    // Test collapsed fold pill click + right gutter inspection square click
    buf.is_large_file = false;
    buf.follow_tail = false;
    view.show_blame = false;
    view.active_vcs_popup_hunk = None;
    view.collapsed_folds.insert(0);
    t += 0.1;
    let f_fold = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], t), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let vp = EditorViewportContext {
                cfg: &cfg,
                keymap: test_keymap(),
                pal: &pal,
                snap: &snap,
                gutter_hunks: &gutter_hunks,
                blame_lines: &[],
                diff_overlay: None,
                can_show_git_history: false,
                is_focused: true,
                allow_input: false,
                compact_embed: false,
            };
            out = show_editor_viewport(ui, "full_vp", &mut buf, &mut view, &vp);
        });
    }));
    if let Some(pill_pos) = find_text(&f_fold, "...") {
        t += 0.1;
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw(
                click_evs(pill_pos, PointerButton::Primary, Modifiers::NONE),
                t,
            ),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let vp = EditorViewportContext {
                        cfg: &cfg,
                        keymap: test_keymap(),
                        pal: &pal,
                        snap: &snap,
                        gutter_hunks: &gutter_hunks,
                        blame_lines: &[],
                        diff_overlay: None,
                        can_show_git_history: false,
                        is_focused: true,
                        allow_input: false,
                        compact_embed: false,
                    };
                    out = show_editor_viewport(ui, "full_vp", &mut buf, &mut view, &vp);
                });
            },
        ));
        assert!(!view.collapsed_folds.contains(&0));
    }

    // Click right-gutter scrollbar track
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw(
            click_evs(
                Pos2::new(1264.0, 400.0),
                PointerButton::Primary,
                Modifiers::NONE,
            ),
            t,
        ),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp = EditorViewportContext {
                    cfg: &cfg,
                    keymap: test_keymap(),
                    pal: &pal,
                    snap: &snap,
                    gutter_hunks: &gutter_hunks,
                    blame_lines: &[],
                    diff_overlay: None,
                    can_show_git_history: false,
                    is_focused: true,
                    allow_input: false,
                    compact_embed: false,
                };
                out = show_editor_viewport(ui, "full_vp", &mut buf, &mut view, &vp);
            });
        },
    ));
}

fn collect_small_rects(
    shapes: &[egui::epaint::ClippedShape],
    min_sz: f32,
    max_sz: f32,
) -> Vec<(Rect, Color32)> {
    fn visit(s: &egui::Shape, min_sz: f32, max_sz: f32, out: &mut Vec<(Rect, Color32)>) {
        match s {
            egui::Shape::Rect(rs) => {
                let sz = rs.rect.size();
                if sz.x >= min_sz && sz.x <= max_sz && sz.y >= min_sz && sz.y <= max_sz {
                    out.push((rs.rect, rs.fill));
                }
            }
            egui::Shape::Vec(v) => {
                for x in v {
                    visit(x, min_sz, max_sz, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for cs in shapes {
        visit(&cs.shape, min_sz, max_sz, &mut out);
    }
    out
}

#[test]
fn editor_viewport_gutter_clicks_fold_vcs_and_find_bar_icons() {
    let ctx = crate::theme::test_egui_ctx();
    let mut cfg = AppConfig::default();
    let pal = test_pal(false);
    let mut buf = TextBuffer::from_str(
        BufferId(20),
        "gutter.rs",
        "fn alpha() {\n    let col = \"#112233\";\n    // note\n    let z = 1;\n}\n",
    );
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let hunks = vec![GutterHunk {
        id: 7,
        kind: HunkKind::Modified,
        start_line: 1,
        end_line: 2,
        original_lines: vec!["old".into()],
        selection: crag_vcs::HunkSelection {
            left_start: 1,
            left_end: 2,
            right_start: 1,
            right_end: 2,
            left_lines: vec!["old".into()],
            right_lines: vec![],
            left_snapshot_hash: 0,
            right_snapshot_hash: 0,
        },
    }];
    let mut view = EditorViewState::default();
    let mut t = 1.0;

    let run_vp = |events: Vec<Event>,
                  cfg: &AppConfig,
                  snap: &SyntaxSnapshot,
                  hunks: &[GutterHunk],
                  compact: bool,
                  buf: &mut TextBuffer,
                  view: &mut EditorViewState,
                  t: &mut f64|
     -> (egui::FullOutput, EditorViewportOutcome) {
        *t += 0.1;
        let mut out = EditorViewportOutcome::default();
        let full = crate::test_support::discard_textures(ctx.run_ui(raw(events, *t), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp = EditorViewportContext {
                    cfg,
                    keymap: test_keymap(),
                    pal: &pal,
                    snap,
                    gutter_hunks: hunks,
                    blame_lines: &[],
                    diff_overlay: None,
                    can_show_git_history: false,
                    is_focused: true,
                    allow_input: true,
                    compact_embed: compact,
                };
                out = show_editor_viewport(ui, "gut_clicks", buf, view, &vp);
            });
        }));
        (full, out)
    };

    // 1. Render initial frame to find gutter fold box and VCS bar
    let (f0, _) = run_vp(
        vec![],
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );
    let small = collect_small_rects(&f0.shapes, 9.0, 22.0);

    // Click fold square on line 0 -> collapses, click again -> expands
    let fold_rect = small
        .iter()
        .find(|(r, c)| *c == pal.gutter_bg && r.min.x < 120.0 && r.min.y < 35.0)
        .map(|(r, _)| *r)
        .expect("fold square rect");
    let _ = run_vp(
        click_evs(fold_rect.center(), PointerButton::Primary, Modifiers::NONE),
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(view.collapsed_folds.contains(&0));
    let _ = run_vp(
        click_evs(fold_rect.center(), PointerButton::Primary, Modifiers::NONE),
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(!view.collapsed_folds.contains(&0));

    // Let line 1 re-render after expanding fold so VCS marker registers its hit rect
    let _ = run_vp(
        vec![],
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );

    // Click VCS gutter marker bar (fill == pal.vcs_modified) -> opens VCS popup -> click Stage File
    let vcs_rects = collect_small_rects(&f0.shapes, 3.0, 24.0);
    let vcs_bar = vcs_rects
        .iter()
        .find(|(r, c)| *c == pal.vcs_modified && r.min.x < 120.0)
        .map(|(r, _)| *r)
        .expect("vcs gutter bar");
    let _ = run_vp(
        click_evs(vcs_bar.center(), PointerButton::Primary, Modifiers::NONE),
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.active_vcs_popup_hunk, Some(7));
    let (f_vcs, _) = run_vp(
        vec![],
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(
        find_exact(&f_vcs, "Git Change (Modified)").is_some(),
        "gutter diff popup header must say 'Git Change (Modified)'"
    );
    assert!(
        find_exact(&f_vcs, "VCS Change (Modified)").is_none(),
        "gutter diff popup header must not say 'VCS Change'"
    );
    let stage_btn = find_exact(&f_vcs, "Stage File").expect("Stage File btn");
    let (_, o_stage) = run_vp(
        click_evs(stage_btn, PointerButton::Primary, Modifiers::NONE),
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o_stage.stage_file_requested);
    assert!(view.active_vcs_popup_hunk.is_none());

    // Find bar: 0 results, regex error, Enter in focused query, chevron toggle, prev/next & close icons
    view.find_bar.open = true;
    view.find_bar.replace_mode = false;
    view.find_bar.opts.query = "no_such_match".into();
    view.find_bar.recompute(&buf, Some(&snap));
    let _ = run_vp(
        vec![],
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );
    let (f_fb0, _) = run_vp(
        vec![],
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(find_text(&f_fb0, "0 results").is_some());

    view.find_bar.opts.use_regex = true;
    view.find_bar.opts.query = "[bad".into();
    view.find_bar.recompute(&buf, Some(&snap));
    let (f_fberr, _) = run_vp(
        vec![],
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(find_text(&f_fberr, "Regex err:").is_some());

    // Enter in focused query box jumps to match
    view.find_bar.opts.use_regex = false;
    view.find_bar.opts.query = "let".into();
    view.find_bar.request_focus_query = true;
    view.find_bar.recompute(&buf, Some(&snap));
    let _ = run_vp(
        vec![],
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );
    let (_, o_ent) = run_vp(
        vec![key_ev(Key::Enter, Modifiers::NONE)],
        &cfg,
        &snap,
        &hunks,
        false,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o_ent.caret_moved);

    // Test show_line_numbers = false and compact_embed = true with/without custom_folds
    cfg.show_line_numbers = false;
    view.custom_folds.push(FoldRegion {
        start_line: 0,
        end_line: 2,
        kind: FoldKind::CustomSelection,
        placeholder: "...".into(),
    });
    let _ = run_vp(
        vec![],
        &cfg,
        &snap,
        &hunks,
        true,
        &mut buf,
        &mut view,
        &mut t,
    );
    view.custom_folds.clear();
    let _ = run_vp(
        vec![],
        &cfg,
        &snap,
        &hunks,
        true,
        &mut buf,
        &mut view,
        &mut t,
    );
}

#[test]
fn editor_viewport_submenus_spelling_fix_color_edit_vcs_rect_drag_and_find_icons() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal(false);
    let mut t = 1.0;

    let run_vp = |events: Vec<Event>,
                  cfg: &AppConfig,
                  snap: &SyntaxSnapshot,
                  hunks: &[GutterHunk],
                  buf: &mut TextBuffer,
                  view: &mut EditorViewState,
                  t: &mut f64|
     -> (egui::FullOutput, EditorViewportOutcome) {
        *t += 0.08;
        let mut out = EditorViewportOutcome::default();
        let full = crate::test_support::discard_textures(ctx.run_ui(raw(events, *t), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp = EditorViewportContext {
                    cfg,
                    keymap: test_keymap(),
                    pal: &pal,
                    snap,
                    gutter_hunks: hunks,
                    blame_lines: &[],
                    diff_overlay: None,
                    can_show_git_history: false,
                    is_focused: true,
                    allow_input: true,
                    compact_embed: false,
                };
                out = show_editor_viewport(ui, "wave2_vp", buf, view, &vp);
            });
        }));
        (full, out)
    };

    // 1. All 4 context submenus!
    let mut cfg = AppConfig {
        show_whitespaces: false,
        highlight_identifier_under_caret: false,
        ..Default::default()
    };
    let mut buf = TextBuffer::from_str(
        BufferId(30),
        "wave2.rs",
        "// note\n\tlet color = \"#112233\";\nfn alpha() {\n    let foo = 1;\n    let foo = 2;\n}\n",
    );
    let mut view = EditorViewState::default();

    // Render frame with `\t` + `show_whitespaces = false` & `highlight_identifier_under_caret = false`
    let snap1 = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let (f0, _) = run_vp(vec![], &cfg, &snap1, &[], &mut buf, &mut view, &mut t);
    let note_pos = find_text(&f0, "// note").expect("// note comment");
    let _ = run_vp(
        click_evs(note_pos, PointerButton::Secondary, Modifiers::NONE),
        &cfg,
        &snap1,
        &[],
        &mut buf,
        &mut view,
        &mut t,
    );
    let (f_cm, _) = run_vp(vec![], &cfg, &snap1, &[], &mut buf, &mut view, &mut t);
    for (sub_lbl, expected_child) in [
        ("Folding", "Collapse Region"),
        ("Go To", "Line:Column..."),
        ("Git", "Show Diff"),
    ] {
        let p = find_exact(&f_cm, sub_lbl).expect(sub_lbl);
        let _ = run_vp(
            vec![Event::PointerMoved(p)],
            &cfg,
            &snap1,
            &[],
            &mut buf,
            &mut view,
            &mut t,
        );
        let _ = run_vp(vec![], &cfg, &snap1, &[], &mut buf, &mut view, &mut t);
        let (f_sub, _) = run_vp(vec![], &cfg, &snap1, &[], &mut buf, &mut view, &mut t);
        assert!(
            find_exact(&f_sub, expected_child).is_some(),
            "expected '{expected_child}' inside '{sub_lbl}' submenu"
        );
    }
    // Close context menu by clicking an open editor spot, then settle
    let _ = run_vp(
        click_evs(
            Pos2::new(600.0, 500.0),
            PointerButton::Primary,
            Modifiers::NONE,
        ),
        &cfg,
        &snap1,
        &[],
        &mut buf,
        &mut view,
        &mut t,
    );
    let (f_drag, _) = run_vp(vec![], &cfg, &snap1, &[], &mut buf, &mut view, &mut t);
    let mut all_txts = Vec::new();
    collect_texts(&f_drag.shapes, &mut all_txts);
    let mut foo_pts: Vec<Pos2> = all_txts
        .into_iter()
        .filter(|(s, _)| s.contains("foo"))
        .map(|(_, r)| r.center())
        .collect();
    foo_pts.sort_by(|a, b| a.y.total_cmp(&b.y));
    let p_start = foo_pts[0];
    let p_mid = foo_pts[1];
    let p_end = Pos2::new(p_mid.x + 24.0, p_mid.y);
    // Hover p_start first, then Alt+press, Alt+drag to p_end, release (keeping Modifiers::ALT held during drag!)
    let _ = run_vp(
        vec![Event::PointerMoved(p_start)],
        &cfg,
        &snap1,
        &[],
        &mut buf,
        &mut view,
        &mut t,
    );
    let run_vp_mod = |events: Vec<Event>,
                      modifiers: Modifiers,
                      buf: &mut TextBuffer,
                      view: &mut EditorViewState,
                      t: &mut f64| {
        *t += 0.08;
        let mut r = raw(events, *t);
        r.events
            .retain(|ev| !matches!(ev, Event::ModifiersChanged(_)));
        r.events.insert(0, Event::ModifiersChanged(modifiers));
        let _ = crate::test_support::discard_textures(ctx.run_ui(r, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp = EditorViewportContext {
                    cfg: &cfg,
                    keymap: test_keymap(),
                    pal: &pal,
                    snap: &snap1,
                    gutter_hunks: &[],
                    blame_lines: &[],
                    diff_overlay: None,
                    can_show_git_history: false,
                    is_focused: true,
                    allow_input: true,
                    compact_embed: false,
                };
                let _ = show_editor_viewport(ui, "wave2_vp", buf, view, &vp);
            });
        }));
    };
    run_vp_mod(
        vec![Event::PointerButton {
            pos: p_start,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::ALT,
        }],
        Modifiers::ALT,
        &mut buf,
        &mut view,
        &mut t,
    );
    run_vp_mod(
        vec![Event::PointerMoved(p_mid)],
        Modifiers::ALT,
        &mut buf,
        &mut view,
        &mut t,
    );
    run_vp_mod(
        vec![Event::PointerMoved(p_end)],
        Modifiers::ALT,
        &mut buf,
        &mut view,
        &mut t,
    );
    run_vp_mod(
        vec![Event::PointerButton {
            pos: p_end,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::ALT,
        }],
        Modifiers::ALT,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(
        view.carets.is_multi(),
        "Alt+drag should produce multi-caret rectangular selection"
    );

    // 3. Read-only keyboard false branches (Enter, Tab, Backspace, Delete)
    buf.read_only = true;
    for k in [Key::Enter, Key::Tab, Key::Backspace, Key::Delete] {
        let (_, o) = run_vp(
            vec![key_ev(k, Modifiers::NONE)],
            &cfg,
            &snap1,
            &[],
            &mut buf,
            &mut view,
            &mut t,
        );
        assert!(!o.edited);
    }
    buf.read_only = false;

    // 4. VCS gutter hunks including Added, Modified, Removed, Unchanged + toggle off + popup buttons (Copy Old, Rollback, Close)
    let test_sel = |ls: usize, le: usize| crag_vcs::HunkSelection {
        left_start: ls,
        left_end: le,
        right_start: ls,
        right_end: le,
        left_lines: Vec::new(),
        right_lines: Vec::new(),
        left_snapshot_hash: 0,
        right_snapshot_hash: 0,
    };
    let hunks = vec![
        GutterHunk {
            id: 10,
            kind: HunkKind::Added,
            start_line: 0,
            end_line: 1,
            original_lines: vec!["old0".into()],
            selection: test_sel(0, 1),
        },
        GutterHunk {
            id: 11,
            kind: HunkKind::Modified,
            start_line: 1,
            end_line: 2,
            original_lines: vec!["old1".into()],
            selection: test_sel(1, 2),
        },
        GutterHunk {
            id: 12,
            kind: HunkKind::Removed,
            start_line: 2,
            end_line: 2,
            original_lines: vec!["old2".into()],
            selection: test_sel(2, 2),
        },
        GutterHunk {
            id: 13,
            kind: HunkKind::Unchanged,
            start_line: 3,
            end_line: 4,
            original_lines: vec![],
            selection: test_sel(3, 4),
        },
    ];
    for hid in [10, 12, 13] {
        view.active_vcs_popup_hunk = Some(hid);
        let _ = run_vp(vec![], &cfg, &snap1, &hunks, &mut buf, &mut view, &mut t);
    }
    // Toggle Modified VCS gutter bar ON then OFF
    view.active_vcs_popup_hunk = None;
    let (f_v0, _) = run_vp(vec![], &cfg, &snap1, &hunks, &mut buf, &mut view, &mut t);
    let mod_bar = collect_small_rects(&f_v0.shapes, 3.0, 24.0)
        .into_iter()
        .find(|(r, c)| *c == pal.vcs_modified && r.min.x < 120.0)
        .map(|(r, _)| r)
        .expect("modified gutter bar");
    let _ = run_vp(
        click_evs(mod_bar.center(), PointerButton::Primary, Modifiers::NONE),
        &cfg,
        &snap1,
        &hunks,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.active_vcs_popup_hunk, Some(11));
    let _ = run_vp(
        click_evs(mod_bar.center(), PointerButton::Primary, Modifiers::NONE),
        &cfg,
        &snap1,
        &hunks,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.active_vcs_popup_hunk, None);

    // Open VCS popup, settle 2 frames, then click Copy Old, Rollback, and Close icon
    view.active_vcs_popup_hunk = Some(11);
    let _ = run_vp(vec![], &cfg, &snap1, &hunks, &mut buf, &mut view, &mut t);
    let (f_vp, _) = run_vp(vec![], &cfg, &snap1, &hunks, &mut buf, &mut view, &mut t);
    let copy_old = find_exact(&f_vp, "Copy Old").expect("Copy Old");
    let (_, o_co) = run_vp(
        click_evs(copy_old, PointerButton::Primary, Modifiers::NONE),
        &cfg,
        &snap1,
        &hunks,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(o_co.copy_old_text.as_deref(), Some("old1"));

    let rb_pos = find_exact(&f_vp, "Revert").expect("Revert");
    let (_, o_rb) = run_vp(
        click_evs(rb_pos, PointerButton::Primary, Modifiers::NONE),
        &cfg,
        &snap1,
        &hunks,
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(o_rb.rollback_hunk.as_ref().map(|s| s.left_start), Some(1));
    assert!(view.active_vcs_popup_hunk.is_none());

    // Reopen VCS popup and click Close icon (`×` to the right of "Stage File")
    view.active_vcs_popup_hunk = Some(11);
    let _ = run_vp(vec![], &cfg, &snap1, &hunks, &mut buf, &mut view, &mut t);
    let (f_vp2, _) = run_vp(vec![], &cfg, &snap1, &hunks, &mut buf, &mut view, &mut t);
    let stage_p = find_exact(&f_vp2, "Stage File").expect("Stage File");
    let mut x = stage_p.x + 36.0;
    while x < stage_p.x + 260.0 && view.active_vcs_popup_hunk.is_some() {
        let _ = run_vp(
            click_evs(
                Pos2::new(x, stage_p.y),
                PointerButton::Primary,
                Modifiers::NONE,
            ),
            &cfg,
            &snap1,
            &hunks,
            &mut buf,
            &mut view,
            &mut t,
        );
        x += 12.0;
    }
    assert!(
        view.active_vcs_popup_hunk.is_none(),
        "Close icon should close VCS popup"
    );

    // 5. Inline Find/Replace bar: chevron toggle, typing in query, Sel ON & OFF,
    //    Prev/Next match icons, Close icon, read-only Replace/Replace All false branches
    let snap2 = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    view.find_bar.open = true;
    view.find_bar.replace_mode = false;
    view.find_bar.opts.query = "fo".into();
    view.find_bar.request_focus_query = true;
    let _ = run_vp(vec![], &cfg, &snap2, &[], &mut buf, &mut view, &mut t);
    // Type 'o' into focused query TextEdit -> hits q_resp.changed()
    let _ = run_vp(
        vec![Event::Text("o".into())],
        &cfg,
        &snap2,
        &[],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.find_bar.opts.query, "foo");
    assert_eq!(view.find_bar.matches.len(), 2);

    let (f_fb, _) = run_vp(vec![], &cfg, &snap2, &[], &mut buf, &mut view, &mut t);
    let sel_btn = find_exact(&f_fb, "Sel").expect("Sel btn");
    let select_all_btn = find_exact(&f_fb, "Select All").expect("Select All btn");

    // Click Sel ON (with active selection) then OFF
    view.carets = CaretSet::from_carets(vec![Caret::selection(0, buf.len_chars())], 0, false);
    let _ = run_vp(
        click_evs(sel_btn, PointerButton::Primary, Modifiers::NONE),
        &cfg,
        &snap2,
        &[],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(view.find_bar.opts.in_selection.is_some());
    let _ = run_vp(
        click_evs(sel_btn, PointerButton::Primary, Modifiers::NONE),
        &cfg,
        &snap2,
        &[],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(view.find_bar.opts.in_selection.is_none());

    // Click left chevron icon on the floating Find overlay card to toggle replace_mode ON
    let cc_btn = find_exact(&f_fb, "Cc").expect("Cc btn");
    let mut chev_x = (cc_btn.x - 210.0).max(8.0);
    while chev_x < cc_btn.x - 140.0 && !view.find_bar.replace_mode {
        let _ = run_vp(
            click_evs(
                Pos2::new(chev_x, cc_btn.y),
                PointerButton::Primary,
                Modifiers::NONE,
            ),
            &cfg,
            &snap2,
            &[],
            &mut buf,
            &mut view,
            &mut t,
        );
        chev_x += 6.0;
    }
    assert!(view.find_bar.replace_mode);

    // Read-only Replace & Replace All clicks cover false branches
    buf.read_only = true;
    let (f_ro, _) = run_vp(vec![], &cfg, &snap2, &[], &mut buf, &mut view, &mut t);
    if let Some(rp) = find_exact(&f_ro, "Replace") {
        let _ = run_vp(
            click_evs(rp, PointerButton::Primary, Modifiers::NONE),
            &cfg,
            &snap2,
            &[],
            &mut buf,
            &mut view,
            &mut t,
        );
    }
    if let Some(ra) = find_exact(&f_ro, "Replace All") {
        let _ = run_vp(
            click_evs(ra, PointerButton::Primary, Modifiers::NONE),
            &cfg,
            &snap2,
            &[],
            &mut buf,
            &mut view,
            &mut t,
        );
    }
    buf.read_only = false;

    // Click Previous Match & Next Match icons immediately right of the match counter (`1/2`)
    let count_pos = find_text(&f_fb, "/2").expect("match counter");
    let mut saw_caret_move = 0usize;
    let mut nx = count_pos.x + 12.0;
    while nx < count_pos.x + 110.0 {
        let (_, o_nav) = run_vp(
            click_evs(
                Pos2::new(nx, count_pos.y),
                PointerButton::Primary,
                Modifiers::NONE,
            ),
            &cfg,
            &snap2,
            &[],
            &mut buf,
            &mut view,
            &mut t,
        );
        if o_nav.caret_moved {
            saw_caret_move += 1;
        }
        nx += 10.0;
    }
    assert!(
        saw_caret_move >= 2,
        "expected both Prev and Next match icon clicks"
    );

    // Click Close icon at right end of the floating Find card
    let mut rx = (select_all_btn.x + 80.0).min(1270.0);
    while rx > count_pos.x + 40.0 && view.find_bar.open {
        let _ = run_vp(
            click_evs(
                Pos2::new(rx, count_pos.y),
                PointerButton::Primary,
                Modifiers::NONE,
            ),
            &cfg,
            &snap2,
            &[],
            &mut buf,
            &mut view,
            &mut t,
        );
        rx -= 8.0;
    }
    assert!(!view.find_bar.open, "Close icon should close Find bar");

    // Verify cfg mutability isn't warned
    cfg.show_whitespaces = true;
    let _ = run_vp(vec![], &cfg, &snap2, &[], &mut buf, &mut view, &mut t);
}

#[test]
fn bookmark_left_gutter_paints_and_toggles_on_click() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(true);
    let mut buf = TextBuffer::from_str(BufferId(306), "bm.rs", "line0\nline1\nline2\nline3\n");
    assert!(buf.toggle_bookmark(0));
    assert!(buf.toggle_bookmark(2));
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let mut view = EditorViewState::default();
    let mut t = 1.0;

    let mut run_vp = |events: Vec<Event>,
                      buf: &mut TextBuffer,
                      view: &mut EditorViewState|
     -> (egui::FullOutput, EditorViewportOutcome, f32) {
        t += 0.1;
        let mut out = EditorViewportOutcome::default();
        let mut vp_min_x = 0.0_f32;
        let full = crate::test_support::discard_textures(ctx.run_ui(raw(events, t), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                vp_min_x = ui.available_rect_before_wrap().min.x;
                let vp = EditorViewportContext {
                    cfg: &cfg,
                    keymap: test_keymap(),
                    pal: &pal,
                    snap: &snap,
                    gutter_hunks: &[],
                    blame_lines: &[],
                    diff_overlay: None,
                    can_show_git_history: false,
                    is_focused: true,
                    allow_input: true,
                    compact_embed: false,
                };
                out = show_editor_viewport(ui, "bm_vp", buf, view, &vp);
            });
        }));
        (full, out, vp_min_x)
    };

    // Initial paint renders both bookmark ribbons and right-scrollbar ticks without panic
    let (f1, _, vp_min_x) = run_vp(vec![], &mut buf, &mut view);
    // Find line number "1" (0-based line 0) and click on the left-gutter bookmark ribbon strip
    let l1_pos = find_exact(&f1, "1").expect("line 1 gutter number");
    let bm_click = Pos2::new(vp_min_x + 5.0, l1_pos.y);
    let (_, out, _) = run_vp(
        click_evs(bm_click, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
    );
    assert_eq!(out.toggle_bookmark_line, Some(0));
    assert!(!buf.bookmarks.contains(&0));
    assert!(buf.bookmarks.contains(&2));
}

#[test]
fn vcs_popup_uses_middle_order_and_sits_below_modal_scrim() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let mut buf = TextBuffer::from_str(BufferId(307), "vcs.rs", "fn main() {\n    let x = 2;\n}\n");
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let hunks = crag_vcs::compute_gutter_hunks("fn main() {\n    let x = 1;\n}\n", &buf.text());
    assert!(!hunks.is_empty());
    let mut view = EditorViewState {
        active_vcs_popup_hunk: Some(hunks[0].id),
        ..Default::default()
    };

    let mut run_with_scrim = |t: f64| -> egui::FullOutput {
        crate::test_support::discard_textures(ctx.run_ui(raw(vec![], t), |ui| {
            let ctx = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                let vp = EditorViewportContext {
                    cfg: &cfg,
                    keymap: test_keymap(),
                    pal: &pal,
                    snap: &snap,
                    gutter_hunks: &hunks,
                    blame_lines: &[],
                    diff_overlay: None,
                    can_show_git_history: false,
                    is_focused: true,
                    allow_input: true,
                    compact_embed: false,
                };
                let _ = show_editor_viewport(ui, "vcs_z_vp", &mut buf, &mut view, &vp);
            });
            crate::theme::paint_modal_scrim(&ctx, "vcs_z_test_scrim", &pal);
        }))
    };

    let _ = run_with_scrim(1.0);
    let out = run_with_scrim(1.1);

    // Zero Foreground layers should exist (vcs_popup moved off Order::Foreground to Order::Middle)
    let fg_count = ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|lid| lid.order == egui::Order::Foreground)
            .count()
    });
    assert_eq!(
        fg_count, 0,
        "vcs_popup must render on Order::Middle, not Order::Foreground"
    );

    // Find paint indices of VCS popup text vs modal scrim full-screen fill
    let vcs_idx = out
        .shapes
        .iter()
        .position(|cs| {
            fn has_vcs(shape: &egui::Shape) -> bool {
                match shape {
                    egui::Shape::Text(ts) => ts.galley.text().contains("Git Change"),
                    egui::Shape::Vec(v) => v.iter().any(has_vcs),
                    _ => false,
                }
            }
            has_vcs(&cs.shape)
        })
        .expect("VCS popup should render");
    let scrim_idx = out
        .shapes
        .iter()
        .position(|cs| {
            fn has_scrim(shape: &egui::Shape, scrim_bg: Color32) -> bool {
                match shape {
                    egui::Shape::Rect(r) => r.fill == scrim_bg && r.rect.width() > 1200.0,
                    egui::Shape::Vec(v) => v.iter().any(|s| has_scrim(s, scrim_bg)),
                    _ => false,
                }
            }
            has_scrim(&cs.shape, pal.scrim_bg)
        })
        .expect("Modal scrim should render");
    assert!(
        vcs_idx < scrim_idx,
        "vcs_popup ({vcs_idx}) must paint strictly below paint_modal_scrim ({scrim_idx})"
    );
    let vcs_pos = find_text(&out, "Git Change").expect("Git Change text pos");
    let top_layer = ctx
        .layer_id_at(vcs_pos)
        .expect("top layer at vcs_popup position");
    assert_eq!(
        top_layer,
        egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::unique(("textcrag_scrim", "vcs_z_test_scrim"))
        ),
        "modal scrim must sit on top of vcs_popup for hit-testing"
    );
}

#[test]
fn bookmark_tooltip_reflects_platform_keymap_custom_binding_and_unbound() {
    use crate::widgets::editor_viewport::gutters_and_overlays::format_bookmark_tooltip;

    let mac_km =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());
    assert_eq!(
        format_bookmark_tooltip(true, &mac_km),
        "Remove bookmark (Cmd+F2)"
    );
    assert_eq!(
        format_bookmark_tooltip(false, &mac_km),
        "Toggle bookmark (Cmd+F2)"
    );

    let win_km =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, false, &HashMap::new());
    assert_eq!(
        format_bookmark_tooltip(true, &win_km),
        "Remove bookmark (Ctrl+F2)"
    );
    assert_eq!(
        format_bookmark_tooltip(false, &win_km),
        "Toggle bookmark (Ctrl+F2)"
    );

    let mut custom_ov = HashMap::new();
    custom_ov.insert("ToggleBookmark".to_owned(), "Alt+B".to_owned());
    let custom_km =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &custom_ov);
    assert_eq!(
        format_bookmark_tooltip(true, &custom_km),
        "Remove bookmark (Alt+B)"
    );
    assert_eq!(
        format_bookmark_tooltip(false, &custom_km),
        "Toggle bookmark (Alt+B)"
    );

    let mut unbound_ov = HashMap::new();
    unbound_ov.insert("ToggleBookmark".to_owned(), String::new());
    let unbound_km =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &unbound_ov);
    assert_eq!(
        format_bookmark_tooltip(true, &unbound_km),
        "Remove bookmark"
    );
    assert_eq!(
        format_bookmark_tooltip(false, &unbound_km),
        "Toggle bookmark"
    );
}
