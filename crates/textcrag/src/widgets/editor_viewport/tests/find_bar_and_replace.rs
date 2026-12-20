use super::*;
use crag_core::BufferId;
use crag_search::{LexicalContextFilter, SearchOptions};
use crag_syntax::analyze_document;
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use std::fmt::Write;

#[test]
fn editor_viewport_context_menu_and_inline_find_replace() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let mut buf = TextBuffer::from_str(
        BufferId(13),
        "ctx_find.rs",
        "// sample comment\nfn foo() {\n    let foo = 1;\n}\n",
    );
    let mut view = EditorViewState::default();
    let mut t = 1.0;

    let run_frame = |events: Vec<Event>,
                     buf: &mut TextBuffer,
                     view: &mut EditorViewState,
                     t: &mut f64|
     -> (egui::FullOutput, EditorViewportOutcome) {
        *t += 0.1;
        let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
        let mut out = EditorViewportOutcome::default();
        let full = crate::test_support::discard_textures(ctx.run_ui(raw(events, *t), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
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
                out = show_editor_viewport(ui, "ctx_vp", buf, view, &vp);
            });
        }));
        (full, out)
    };

    // 1. Right-click to open context menu and click "Copy" to verify dispatched_actions
    let (f0, _) = run_frame(vec![], &mut buf, &mut view, &mut t);
    let comment_pos = find_text(&f0, "sample").expect("comment text");
    let (f_m1, _) = run_frame(
        click_evs(comment_pos, PointerButton::Secondary, Modifiers::NONE),
        &mut buf,
        &mut view,
        &mut t,
    );
    let (f_m2, _) = run_frame(vec![], &mut buf, &mut view, &mut t);
    if let Some(copy_pos) = find_exact(&f_m2, "Copy").or_else(|| find_exact(&f_m1, "Copy")) {
        let (_, o_act) = run_frame(
            click_evs(copy_pos, PointerButton::Primary, Modifiers::NONE),
            &mut buf,
            &mut view,
            &mut t,
        );
        assert!(o_act.dispatched_actions.contains(&ActionId::Copy));
    }

    // 2. Inline Find & Replace bar
    view.find_bar.open = true;
    view.find_bar.replace_mode = true;
    view.find_bar.opts.query = "foo".into();
    view.find_bar.replacement = "bar".into();
    view.find_bar.request_focus_query = true;
    let snap_init = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    view.find_bar.recompute(&buf, Some(&snap_init));
    assert_eq!(view.find_bar.matches.len(), 2);

    let (f_bar, _) = run_frame(vec![], &mut buf, &mut view, &mut t);

    // Toggle Cc, W, .*, Sel, AB, Select All
    view.carets = CaretSet::from_carets(vec![Caret::selection(0, 40)], 0, false);
    for lbl in ["Cc", "W", ".*", "Sel", "AB", "Select All"] {
        if let Some(p) = find_exact(&f_bar, lbl) {
            let (_, o) = run_frame(
                click_evs(p, PointerButton::Primary, Modifiers::NONE),
                &mut buf,
                &mut view,
                &mut t,
            );
            if lbl == "Select All" {
                assert!(o.select_all_find_matches);
            }
        }
    }
    // Reset options and test Replace + Replace All
    view.find_bar.opts = SearchOptions {
        query: "foo".into(),
        ..SearchOptions::default()
    };
    let snap2 = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    view.find_bar.recompute(&buf, Some(&snap2));
    let (f_rep, _) = run_frame(vec![], &mut buf, &mut view, &mut t);
    let rep_btn = find_exact(&f_rep, "Replace").expect("Replace button");
    let (_, o_r1) = run_frame(
        click_evs(rep_btn, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o_r1.edited);
    assert!(buf.text().contains("fn bar()"));

    let (f_rep2, _) = run_frame(vec![], &mut buf, &mut view, &mut t);
    let rep_all_btn = find_exact(&f_rep2, "Replace All").expect("Replace All button");
    let (_, o_ra) = run_frame(
        click_evs(rep_all_btn, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o_ra.edited);
    assert!(!buf.text().contains("foo"));

    // Context filter combo box
    if let Some(combo_p) = find_exact(&f_rep2, "Anywhere") {
        let _ = run_frame(
            click_evs(combo_p, PointerButton::Primary, Modifiers::NONE),
            &mut buf,
            &mut view,
            &mut t,
        );
        let (f_c, _) = run_frame(vec![], &mut buf, &mut view, &mut t);
        if let Some(cm) = find_exact(&f_c, "In Comments") {
            let _ = run_frame(
                click_evs(cm, PointerButton::Primary, Modifiers::NONE),
                &mut buf,
                &mut view,
                &mut t,
            );
            assert_eq!(
                view.find_bar.opts.context_filter,
                LexicalContextFilter::InComments
            );
        }
    }
}

#[test]
fn editor_viewport_floating_find_bar_does_not_shift_editor_lines() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal(false);
    let cfg = AppConfig::default();
    let mut buf = TextBuffer::from_str(
        BufferId(303),
        "main.rs",
        "FIRST_UNIQUE_LINE_TOKEN\nsecond line\nthird line\n",
    );
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let mut view = EditorViewState::default();
    let mut t = 1.0;

    let run_once = |buf: &mut TextBuffer, view: &mut EditorViewState, t: &mut f64| {
        *t += 0.1;
        crate::test_support::discard_textures(ctx.run_ui(raw(vec![], *t), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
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
                let _ = show_editor_viewport(ui, "float_find_shift", buf, view, &vp);
            });
        }))
    };

    // Measure Y of line 0 with find bar closed
    let f_closed = run_once(&mut buf, &mut view, &mut t);
    let y_closed = find_text(&f_closed, "FIRST_UNIQUE_LINE_TOKEN")
        .expect("line 0 token with find closed")
        .y;

    // Open floating Ctrl+F overlay (warm up 1 frame for egui::Area sizing pass, then measure)
    view.find_bar.open = true;
    view.find_bar.opts.query = "second".into();
    view.find_bar.recompute(&buf, Some(&snap));
    let _ = run_once(&mut buf, &mut view, &mut t);
    let f_open = run_once(&mut buf, &mut view, &mut t);
    assert!(
        find_text(&f_open, "1/1").is_some(),
        "floating find card should paint match count"
    );
    let y_open = find_text(&f_open, "FIRST_UNIQUE_LINE_TOKEN")
        .expect("line 0 token with find open")
        .y;

    assert!(
        (y_open - y_closed).abs() < 0.01,
        "floating Ctrl+F must not shift editor line 0 vertically: closed={y_closed}, open={y_open}"
    );
}

#[test]
fn find_bar_all_toggles_filter_popup_escape_and_empty_replace_paths() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let mut buf = TextBuffer::from_str(
        BufferId(401),
        "find_bar_full.rs",
        "// alpha comment\nlet alpha = \"alpha string\";\nlet ALPHA = 2;\n",
    );
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let mut view = EditorViewState::default();
    let mut t = 1.0;

    let mut run_vp = |events: Vec<Event>,
                      buf: &mut TextBuffer,
                      view: &mut EditorViewState|
     -> (egui::FullOutput, EditorViewportOutcome) {
        t += 0.08;
        let mut out = EditorViewportOutcome::default();
        let full = crate::test_support::discard_textures(ctx.run_ui(raw(events, t), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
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
                out = show_editor_viewport(ui, "fb_cov_vp", buf, view, &vp);
            });
        }));
        (full, out)
    };

    // Open Find bar in Find-only mode and settle 2 frames for egui::Area geometry
    view.find_bar.open = true;
    view.find_bar.replace_mode = false;
    view.find_bar.opts.query = "alpha".into();
    view.find_bar.recompute(&buf, Some(&snap));
    let _ = run_vp(vec![], &mut buf, &mut view);
    let (f_bar, _) = run_vp(vec![], &mut buf, &mut view);

    // 1. Toggle Cc, W, .* and assert state flips
    let cc_pos = find_exact(&f_bar, "Cc").expect("Cc toggle button");
    let _ = run_vp(
        click_evs(cc_pos, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
    );
    assert!(view.find_bar.opts.case_sensitive);

    let w_pos = find_exact(&f_bar, "W").expect("W toggle button");
    let _ = run_vp(
        click_evs(w_pos, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
    );
    assert!(view.find_bar.opts.whole_word);

    let rx_pos = find_exact(&f_bar, ".*").expect(".* regex toggle button");
    let _ = run_vp(
        click_evs(rx_pos, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
    );
    assert!(view.find_bar.opts.use_regex);

    // Reset toggles
    view.find_bar.opts.case_sensitive = false;
    view.find_bar.opts.whole_word = false;
    view.find_bar.opts.use_regex = false;

    // 2. Click Sel with empty caret -> in_selection stays None
    view.carets = CaretSet::single(0);
    let sel_pos = find_exact(&f_bar, "Sel").expect("Sel toggle button");
    let _ = run_vp(
        click_evs(sel_pos, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
    );
    assert!(view.find_bar.opts.in_selection.is_none());

    // 3. Click Select All in Find-only mode (top row)
    let (f_top, _) = run_vp(vec![], &mut buf, &mut view);
    let sa_top = find_exact(&f_top, "Select All").expect("Find-only Select All");
    let (_, o_sa_top) = run_vp(
        click_evs(sa_top, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
    );
    assert!(o_sa_top.select_all_find_matches);

    // 4. LexicalContextFilter popup: cycle through every filter variant and verify short_filter_label
    let steps = [
        (
            "Filter",
            "In Comments",
            LexicalContextFilter::InComments,
            "Comments",
        ),
        (
            "Comments",
            "In String Literals",
            LexicalContextFilter::InStrings,
            "Strings",
        ),
        (
            "Strings",
            "Except Comments",
            LexicalContextFilter::ExceptComments,
            "!Comments",
        ),
        (
            "!Comments",
            "Except String Literals",
            LexicalContextFilter::ExceptStrings,
            "!Strings",
        ),
        (
            "!Strings",
            "Anywhere",
            LexicalContextFilter::Anywhere,
            "Filter",
        ),
    ];
    for (cur_btn, menu_label, expected_cf, next_btn) in steps {
        let (f_cur, _) = run_vp(vec![], &mut buf, &mut view);
        let btn_pos = find_exact(&f_cur, cur_btn)
            .unwrap_or_else(|| panic!("filter button '{cur_btn}' not found"));
        let _ = run_vp(
            click_evs(btn_pos, PointerButton::Primary, Modifiers::NONE),
            &mut buf,
            &mut view,
        );
        let (f_pop, _) = run_vp(vec![], &mut buf, &mut view);
        let item_pos = find_exact(&f_pop, menu_label)
            .unwrap_or_else(|| panic!("filter menu row '{menu_label}' not found"));
        let _ = run_vp(
            click_evs(item_pos, PointerButton::Primary, Modifiers::NONE),
            &mut buf,
            &mut view,
        );
        assert_eq!(view.find_bar.opts.context_filter, expected_cf);
        let (f_next, _) = run_vp(vec![], &mut buf, &mut view);
        assert!(
            find_exact(&f_next, next_btn).is_some(),
            "expected short filter label '{next_btn}'"
        );
    }

    // 5. Escape while query TextEdit has focus closes Find bar
    view.find_bar.request_focus_query = true;
    let _ = run_vp(vec![], &mut buf, &mut view);
    let _ = run_vp(
        vec![key_ev(Key::Escape, Modifiers::NONE)],
        &mut buf,
        &mut view,
    );
    assert!(
        !view.find_bar.open,
        "Escape inside focused query box must close find bar"
    );

    // 6. Replace mode: AB Preserve Case toggle, Select All (bottom row), Replace with 0 matches,
    //    and Escape inside focused Replacement TextEdit
    view.find_bar.open = true;
    view.find_bar.replace_mode = true;
    view.find_bar.opts.query = "no_match_anywhere_zzz".into();
    view.find_bar.replacement.clear();
    view.find_bar.recompute(&buf, Some(&snap));
    let _ = run_vp(vec![], &mut buf, &mut view);
    let (f_rep, _) = run_vp(vec![], &mut buf, &mut view);

    let ab_pos = find_exact(&f_rep, "AB").expect("AB preserve case button");
    let _ = run_vp(
        click_evs(ab_pos, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
    );
    assert!(view.find_bar.opts.preserve_case);

    let sa_rep = find_exact(&f_rep, "Select All").expect("Replace-row Select All");
    let (_, o_sa_rep) = run_vp(
        click_evs(sa_rep, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
    );
    assert!(o_sa_rep.select_all_find_matches);

    let rep_btn = find_exact(&f_rep, "Replace").expect("Replace button");
    let (_, o_empty_rep) = run_vp(
        click_evs(rep_btn, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
    );
    assert!(!o_empty_rep.edited);

    let rep_input_pos = find_text(&f_rep, "Replace with").expect("Replace hint text");
    let _ = run_vp(
        click_evs(rep_input_pos, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
    );
    let _ = run_vp(
        vec![key_ev(Key::Escape, Modifiers::NONE)],
        &mut buf,
        &mut view,
    );
    assert!(
        !view.find_bar.open,
        "Escape inside focused replacement input must close find bar"
    );
}

#[test]
fn lexical_replace_blocks_stale_snapshot_and_large_rust_except_comments() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);

    // 1. Stale SyntaxSnapshot version blocks lexical replacement and explains why
    let mut small_buf = TextBuffer::from_str(
        BufferId(901),
        "test.rs",
        "// comment needle\nlet keep = needle;\n",
    );
    small_buf.version = 5;
    let mut small_snap = analyze_document(LanguageId::Rust, &small_buf.text(), 4);
    small_snap.buffer_version = 4; // stale relative to small_buf.version == 5
    let mut view = EditorViewState::default();
    view.find_bar.open = true;
    view.find_bar.replace_mode = true;
    view.find_bar.opts.query = "needle".into();
    view.find_bar.replacement = "CHANGED".into();
    view.find_bar.opts.context_filter = LexicalContextFilter::ExceptComments;
    view.find_bar.recompute(&small_buf, Some(&small_snap));
    assert!(view.find_bar.lexical_unavailable_reason.is_some());
    assert!(view.find_bar.matches.is_empty());
    assert_eq!(
        crag_search::replace_all_in_buffer(
            &mut small_buf,
            &mut view.carets,
            &view.find_bar.opts,
            &view.find_bar.replacement,
            Some(&small_snap),
        ),
        Ok(0)
    );
    assert!(small_buf.text().contains("let keep = needle;"));

    // 2. Rust file >= 2 MiB with ExceptComments disables Replace / Replace All / Select All with explanation
    let unit = "// comment needle\nlet keep = needle;\n";
    let mut big_text = String::with_capacity(crag_core::LARGE_FILE_THRESHOLD_BYTES as usize + 128);
    while big_text.len() < crag_core::LARGE_FILE_THRESHOLD_BYTES as usize + 64 {
        big_text.push_str(unit);
    }
    let mut big_buf = TextBuffer::from_str(BufferId(902), "large.rs", &big_text);
    big_buf.is_large_file = true;
    big_buf.version = 1;
    let empty_snap = SyntaxSnapshot::empty(LanguageId::Rust, big_buf.version, big_buf.len_lines());

    let mut big_view = EditorViewState::default();
    big_view.find_bar.open = true;
    big_view.find_bar.replace_mode = true;
    big_view.find_bar.opts.query = "needle".into();
    big_view.find_bar.replacement = "CHANGED".into();
    big_view.find_bar.opts.context_filter = LexicalContextFilter::ExceptComments;
    big_view.find_bar.recompute(&big_buf, Some(&empty_snap));

    let reason =
        big_view.find_bar.lexical_unavailable_reason.clone().expect(
            "large Rust file with ExceptComments must explain why syntax filter is disabled",
        );
    assert!(
        reason.contains("unavailable") && reason.contains("2 MiB"),
        "unexpected explanation: {reason}"
    );
    assert!(big_view.find_bar.matches.is_empty());

    let mut t = 1.0_f64;
    let out = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], t), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let vp = EditorViewportContext {
                cfg: &cfg,
                keymap: test_keymap(),
                pal: &pal,
                snap: &empty_snap,
                gutter_hunks: &[],
                blame_lines: &[],
                diff_overlay: None,
                can_show_git_history: false,
                is_focused: true,
                allow_input: true,
                compact_embed: false,
            };
            let _ = show_editor_viewport(ui, "large_lex_vp", &mut big_buf, &mut big_view, &vp);
        });
    }));

    fn find_label_center(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<Pos2> {
        fn walk(shape: &egui::Shape, label: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(ts) if ts.galley.text().trim() == label => {
                    Some(ts.pos + ts.galley.size() * 0.5)
                }
                egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, label)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| walk(&cs.shape, label))
    }

    // Clicking disabled Replace All must perform 0 replacements and keep buffer untouched
    if let Some(pos) = find_label_center(&out.shapes, "Replace All") {
        t += 0.1;
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw(
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    },
                ],
                t,
            ),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let vp = EditorViewportContext {
                        cfg: &cfg,
                        keymap: test_keymap(),
                        pal: &pal,
                        snap: &empty_snap,
                        gutter_hunks: &[],
                        blame_lines: &[],
                        diff_overlay: None,
                        can_show_git_history: false,
                        is_focused: true,
                        allow_input: true,
                        compact_embed: false,
                    };
                    let o =
                        show_editor_viewport(ui, "large_lex_vp", &mut big_buf, &mut big_view, &vp);
                    assert!(!o.edited);
                    assert!(!o.select_all_find_matches);
                });
            },
        ));
    }
    assert!(big_buf.text().starts_with(unit));
}

#[test]
fn repeated_single_replace_refreshes_matches_as_fresh_syntax_arrives() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);

    let mut buf = TextBuffer::from_str(
        BufferId(903),
        "repeat.rs",
        "let a = needle;\n// comment needle\nlet b = needle;\n",
    );
    let mut view = EditorViewState::default();
    view.find_bar.open = true;
    view.find_bar.replace_mode = true;
    view.find_bar.opts.query = "needle".into();
    view.find_bar.replacement = "FIXED".into();
    view.find_bar.opts.context_filter = LexicalContextFilter::ExceptComments;

    fn find_exact_label(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<Pos2> {
        fn walk(shape: &egui::Shape, label: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(ts) if ts.galley.text().trim() == label => {
                    Some(ts.pos + ts.galley.size() * 0.5)
                }
                egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, label)),
                _ => None,
            }
        }
        shapes.iter().rev().find_map(|cs| walk(&cs.shape, label))
    }

    let mut t = 1.0_f64;
    let render = |t: &mut f64,
                  events: Vec<Event>,
                  buf: &mut TextBuffer,
                  view: &mut EditorViewState,
                  snap: &SyntaxSnapshot| {
        *t += 0.08;
        crate::test_support::discard_textures(ctx.run_ui(raw(events, *t), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp = EditorViewportContext {
                    cfg: &cfg,
                    keymap: test_keymap(),
                    pal: &pal,
                    snap,
                    gutter_hunks: &[],
                    blame_lines: &[],
                    diff_overlay: None,
                    can_show_git_history: false,
                    is_focused: true,
                    allow_input: true,
                    compact_embed: false,
                };
                let _ = show_editor_viewport(ui, "repeat_single_rep", buf, view, &vp);
            });
        }))
    };

    // Frame 1: syntax for v0 arrives -> 2 non-comment matches; click Replace -> replaces first match
    let snap0 = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let _ = render(&mut t, vec![], &mut buf, &mut view, &snap0);
    let out1 = render(&mut t, vec![], &mut buf, &mut view, &snap0);
    assert_eq!(view.find_bar.matches.len(), 2);
    let rep_pos = find_exact_label(&out1.shapes, "Replace").expect("Replace button");
    let _ = render(
        &mut t,
        vec![Event::PointerMoved(rep_pos)],
        &mut buf,
        &mut view,
        &snap0,
    );
    let _ = render(
        &mut t,
        vec![
            Event::PointerMoved(rep_pos),
            Event::PointerButton {
                pos: rep_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            Event::PointerButton {
                pos: rep_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
        &mut buf,
        &mut view,
        &snap0,
    );
    assert_eq!(
        buf.text(),
        "let a = FIXED;\n// comment needle\nlet b = needle;\n"
    );

    // Next frame BEFORE fresh syntax arrives: stale snap0 must NOT allow replacing again!
    let _ = render(
        &mut t,
        vec![
            Event::PointerMoved(rep_pos),
            Event::PointerButton {
                pos: rep_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            Event::PointerButton {
                pos: rep_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
        &mut buf,
        &mut view,
        &snap0,
    );
    assert_eq!(
        buf.text(),
        "let a = FIXED;\n// comment needle\nlet b = needle;\n"
    );

    // Frame 2: fresh syntax for new buf.version arrives -> sync_if_stale refreshes to 1 remaining match -> click Replace!
    let snap1 = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let out2 = render(&mut t, vec![], &mut buf, &mut view, &snap1);
    assert_eq!(view.find_bar.matches.len(), 1);
    let rep_pos2 = find_exact_label(&out2.shapes, "Replace").expect("Replace button");
    let _ = render(
        &mut t,
        vec![Event::PointerMoved(rep_pos2)],
        &mut buf,
        &mut view,
        &snap1,
    );
    let _ = render(
        &mut t,
        vec![
            Event::PointerMoved(rep_pos2),
            Event::PointerButton {
                pos: rep_pos2,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            Event::PointerButton {
                pos: rep_pos2,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
        &mut buf,
        &mut view,
        &snap1,
    );
    assert_eq!(
        buf.text(),
        "let a = FIXED;\n// comment needle\nlet b = FIXED;\n"
    );

    // Frame 3: fresh syntax for final version shows 0 matches remaining, comment untouched
    let snap2 = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let _ = render(&mut t, vec![], &mut buf, &mut view, &snap2);
    assert!(view.find_bar.matches.is_empty());
    assert!(view.find_bar.lexical_unavailable_reason.is_none());
}

#[test]
fn regression_jump_find_match_unfolds_enclosing_folds_and_maps_visible_row() {
    let ctx = crate::test_support::make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let lh = editor_line_height(&cfg);

    let mut src = String::new();
    src.push_str("fn above_block() {\n"); // 0
    for i in 1..=19 {
        let _ = writeln!(src, "    let pad_{i} = {i};");
    }
    src.push_str("}\n"); // 20
    src.push_str("fn target_block() {\n"); // 21
    for i in 0..8 {
        let _ = writeln!(src, "    let spacer_{i} = {i};");
    }
    src.push_str("    let needle_hit = 1;\n"); // 30
    src.push_str("    let needle_hit_two = 2;\n"); // 31
    src.push_str("}\n"); // 32

    let mut buf = TextBuffer::from_str(BufferId(920), "fold_find.rs", &src);
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    assert!(
        snap.folds
            .iter()
            .any(|f| f.start_line == 0 && f.end_line == 20)
            && snap
                .folds
                .iter()
                .any(|f| f.start_line == 21 && f.end_line == 32),
        "expected syntax folds at lines 0..=20 and 21..=32, got {:?}",
        snap.folds
    );

    let mut view = EditorViewState::default();
    view.collapsed_folds.insert(0);
    view.collapsed_folds.insert(21);
    view.find_bar.open = true;
    view.find_bar.opts.query = "needle_hit".into();
    view.find_bar.recompute(&buf, Some(&snap));
    assert_eq!(view.find_bar.matches.len(), 2);

    // Sync snap folds via one viewport frame
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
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
            let _ = show_editor_viewport(ui, "jump_fold_sync", &mut buf, &mut view, &vp);
        });
    }));

    // Jump to match index 1 (on line 31, inside collapsed fold 21..=32)
    jump_find_match(&buf, &mut view, true, lh);
    assert_eq!(view.find_bar.current_match, 1);
    // Enclosing fold 21..=32 must be unfolded while non-enclosing fold 0..=20 stays collapsed!
    assert!(
        !view.collapsed_folds.contains(&21),
        "jump_find_match must unfold enclosing collapsed fold at line 21"
    );
    assert!(
        view.collapsed_folds.contains(&0),
        "non-enclosing collapsed fold at line 0 must remain collapsed"
    );
    // Lines 1..=20 (20 lines) are hidden by fold 0..=20, so raw line 31 is at visible row 11!
    let expected_row: usize = 31 - 20;
    let expected_y = (expected_row.saturating_sub(4) as f32 * lh).max(0.0);
    assert!(
        (view.scroll_y - expected_y).abs() < 1e-3,
        "expected visible-row scroll_y={expected_y}, got {} (raw line 31 would be {})",
        view.scroll_y,
        (31 - 4) as f32 * lh
    );
}

#[test]
fn regression_jump_find_match_maps_through_active_live_log_filter() {
    let lh = 20.0;
    let mut src = String::new();
    for i in 0..200 {
        if i % 10 == 0 {
            let _ = writeln!(src, "ERROR line {i} TARGET_TOKEN");
        } else {
            let _ = writeln!(src, "INFO noise {i}");
        }
    }
    let buf = TextBuffer::from_str(BufferId(921), "server.log", &src);
    let mut view = EditorViewState::default();
    view.log_filter.opts.query = "ERROR".into();
    view.log_filter.sync_if_dirty(&buf);
    // Filtered rows are [0, 10, 20, ..., 190] (20 visible rows total)
    assert_eq!(
        view.log_filter.visible_lines.as_ref().map(|v| v.len()),
        Some(20)
    );

    view.find_bar.open = true;
    view.find_bar.opts.query = "TARGET_TOKEN".into();
    view.find_bar.recompute(&buf, None);
    view.find_bar.current_match = 14; // jumping forward goes to match 15 on raw line 150 (filtered row 15)

    jump_find_match(&buf, &mut view, true, lh);
    assert_eq!(view.find_bar.current_match, 15);
    let expected_y = (15usize.saturating_sub(4) as f32 * lh).max(0.0);
    assert!(
        (view.scroll_y - expected_y).abs() < 1e-3,
        "expected filtered-row scroll_y={expected_y}, got {} (raw line 150 would be {})",
        view.scroll_y,
        (150 - 4) as f32 * lh
    );
}
