use super::*;
use crate::widgets::editor_viewport::layout::build_visible_lines_from_log_filter;
use crag_core::BufferId;
use crag_syntax::FoldKind;
use egui::{Color32, Event, Key, Modifiers, PointerButton, Pos2, Rect};
use std::fmt::Write;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[test]
fn editor_viewport_live_log_filter_toggles_context_invalid_empty_and_sparse_large_slice() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);

    // Build a 1,000-line log buffer marked `is_large_file = true` with two widely separated ERROR lines
    let mut text = String::new();
    for i in 0..1000 {
        if i == 5 {
            text.push_str("2026-04-01 ERROR alpha_hit\n");
        } else if i == 990 {
            text.push_str("2026-04-01 error beta_hit\n");
        } else {
            let _ = writeln!(text, "2026-04-01 INFO line_{i}");
        }
    }
    let mut buf = TextBuffer::from_str(BufferId(304), "service.log", &text);
    buf.is_large_file = true;
    buf.disk_len = 5 * 1024 * 1024;
    let snap = SyntaxSnapshot::empty(LanguageId::PlainLog, buf.version, buf.len_lines());
    let mut view = EditorViewState::default();
    let mut t = 1.0;

    let run_vp = |events: Vec<Event>,
                  buf: &mut TextBuffer,
                  view: &mut EditorViewState,
                  t: &mut f64|
     -> egui::FullOutput {
        *t += 0.1;
        crate::test_support::discard_textures(ctx.run_ui(raw(events, *t), |ui| {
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
                let _ = show_editor_viewport(ui, "log_filter_vp", buf, view, &vp);
            });
        }))
    };

    // 1. Literal case-insensitive filter matches both lines 5 and 990 -> sparse large slice only parses 2 rows!
    view.log_filter.opts.query = "error".into();
    let f1 = run_vp(vec![], &mut buf, &mut view, &mut t);
    assert_eq!(view.log_filter.match_count, 2);
    assert_eq!(
        view.log_filter.visible_lines.as_deref(),
        Some(&vec![5, 990])
    );
    assert!(find_text(&f1, "2 / 1001 lines").is_some());
    assert!(find_text(&f1, "alpha_hit").is_some());
    assert!(find_text(&f1, "beta_hit").is_some());
    let slice = view
        .large_slice_cache
        .as_ref()
        .expect("sparse large slice cache should be populated");
    assert_eq!(slice.rows, vec![5, 990]);

    // 2. Click `Aa` (Case Sensitive) -> only uppercase ERROR (line 5) matches when query is "ERROR"
    view.log_filter.opts.query = "ERROR".into();
    let f2 = run_vp(vec![], &mut buf, &mut view, &mut t);
    let aa_btn = find_exact(&f2, "Aa").expect("Aa toggle button");
    let _ = run_vp(
        click_evs(aa_btn, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(view.log_filter.opts.case_sensitive);
    assert_eq!(view.log_filter.visible_lines.as_deref(), Some(&vec![5]));

    // 3. Click `+` context stepper -> ±1 includes lines [4, 5, 6]
    let f3 = run_vp(vec![], &mut buf, &mut view, &mut t);
    let plus_btn = find_exact(&f3, "+").expect("+ context stepper");
    let _ = run_vp(
        click_evs(plus_btn, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.log_filter.opts.context_lines, 1);
    assert_eq!(
        view.log_filter.visible_lines.as_deref(),
        Some(&vec![4, 5, 6])
    );
    let f3_after = run_vp(vec![], &mut buf, &mut view, &mut t);
    assert!(find_text(&f3_after, "±1").is_some());

    // 4. Click `!` invert toggle -> excludes line 5
    let inv_btn = find_exact(&f3_after, "!").expect("! invert toggle");
    let _ = run_vp(
        click_evs(inv_btn, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(view.log_filter.opts.invert);
    assert_eq!(view.log_filter.match_count, buf.len_lines() - 1);

    // 5. Invalid regex displays "Invalid regex" error state
    view.log_filter.opts.invert = false;
    view.log_filter.opts.context_lines = 0;
    view.log_filter.opts.regex = true;
    view.log_filter.opts.query = "[unclosed".into();
    let f_err = run_vp(vec![], &mut buf, &mut view, &mut t);
    assert!(view.log_filter.regex_error.is_some());
    assert!(find_text(&f_err, "Invalid regex").is_some());

    // 6. Zero matches paints empty state "No lines match filter"
    view.log_filter.opts.regex = false;
    view.log_filter.opts.query = "DOES_NOT_EXIST_ANYWHERE".into();
    let f_empty = run_vp(vec![], &mut buf, &mut view, &mut t);
    assert_eq!(view.log_filter.match_count, 0);
    assert!(find_text(&f_empty, "No lines match filter").is_some());

    // 7. Click `×` clear button resets filter
    let clear_btn = find_exact(&f_empty, "×").expect("clear filter button");
    let _ = run_vp(
        click_evs(clear_btn, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(view.log_filter.opts.query.is_empty());
    assert!(view.log_filter.visible_lines.is_none());
}

#[test]
fn async_live_log_filter_runs_in_background_cancels_and_exports_to_new_tab() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(true);

    let mut text = String::new();
    for i in 0..2000 {
        if i == 10 {
            text.push_str("ERROR first_hit\n");
        } else if i == 1500 {
            text.push_str("ERROR second_hit\n");
        } else {
            let _ = writeln!(text, "INFO heartbeat {i}");
        }
    }
    let mut buf = TextBuffer::from_str(BufferId(305), "worker.log", &text);
    let snap = SyntaxSnapshot::empty(LanguageId::PlainLog, buf.version, buf.len_lines());
    let mut view = EditorViewState::default();
    view.log_filter.async_mode = true;
    view.log_filter.opts.query = "ERROR".into();
    view.log_filter.opts.case_sensitive = true;

    let mut t = 1.0;
    let mut run_vp = |events: Vec<Event>,
                      buf: &mut TextBuffer,
                      view: &mut EditorViewState|
     -> (egui::FullOutput, EditorViewportOutcome) {
        t += 0.1;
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
                out = show_editor_viewport(ui, "async_log_vp", buf, view, &vp);
            });
        }));
        (full, out)
    };

    // Frame 1 spawns background worker thread
    let _ = run_vp(vec![], &mut buf, &mut view);

    // Poll until background worker completes (bounded timeout)
    let start = std::time::Instant::now();
    let mut last_frame = None;
    while view.log_filter.visible_lines.is_none()
        && start.elapsed() < std::time::Duration::from_secs(2)
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
        let (f, _) = run_vp(vec![], &mut buf, &mut view);
        last_frame = Some(f);
    }
    assert!(!view.log_filter.is_filtering);
    assert_eq!(view.log_filter.match_count, 2);
    assert_eq!(
        view.log_filter.visible_lines.as_deref(),
        Some(&vec![10, 1500])
    );

    // Render ready frame and click "Open in New Tab"
    let ready_frame = match last_frame {
        Some(f) if find_exact(&f, "Open in New Tab").is_some() => f,
        _ => run_vp(vec![], &mut buf, &mut view).0,
    };
    let export_btn = find_exact(&ready_frame, "Open in New Tab").expect("Open in New Tab button");
    let (_, export_out) = run_vp(
        click_evs(export_btn, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
    );
    assert!(export_out.export_filtered_to_tab);

    // Rapid query change cancels previous in-flight job and clear() cleanly resets state
    view.log_filter.opts.query = "heartbeat 999".into();
    let _ = run_vp(vec![], &mut buf, &mut view);
    view.log_filter.clear();
    assert!(!view.log_filter.is_filtering);
    assert!(view.log_filter.visible_lines.is_none());
}

#[test]
fn editor_viewport_live_log_filter_banner_controls_and_async_error_paths() {
    // 1. LiveLogFilterState::sync_if_dirty, clearing query without clear(), async invalid regex,
    //    duplicate pending sync guard, and stale-query payload discard in poll_async
    let mut small_buf = TextBuffer::from_str(
        BufferId(404),
        "sync_test.log",
        "INFO a\nERROR boom\nINFO b\n",
    );
    let mut lf = LiveLogFilterState::default();
    lf.opts.query = "ERROR".into();
    lf.sync_if_dirty(&small_buf);
    assert_eq!(lf.match_count, 1);

    // Clearing opts.query directly (as TextEdit does) resets filter on next sync_if_dirty
    lf.opts.query.clear();
    lf.sync_if_dirty(&small_buf);
    assert!(lf.visible_lines.is_none());
    assert_eq!(lf.match_count, 0);

    // Async invalid regex exercises background Err(err) send path
    lf.async_mode = true;
    lf.opts.regex = true;
    lf.opts.query = "[unclosed".into();
    lf.sync_if_dirty(&small_buf);
    let start = std::time::Instant::now();
    while lf.regex_error.is_none() && start.elapsed() < std::time::Duration::from_secs(2) {
        std::thread::sleep(std::time::Duration::from_millis(5));
        lf.poll_async();
    }
    assert!(lf.regex_error.is_some());

    // Async stale payload discard: spawn valid query, let worker enqueue result, then clear query before poll_async
    lf.opts.regex = false;
    lf.opts.query = "ERROR".into();
    lf.sync_if_dirty(&small_buf);
    std::thread::sleep(std::time::Duration::from_millis(40));
    lf.opts.query.clear();
    assert!(!lf.poll_async());

    // 2. Log banner interactive controls: typing in Filter TextEdit, `.*` regex button,
    //    `+` and `−` context buttons, click in empty filtered viewport, and `"Filtering..."` label
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let snap = SyntaxSnapshot::empty(
        LanguageId::PlainLog,
        small_buf.version,
        small_buf.len_lines(),
    );
    let mut view = EditorViewState::default();
    let mut t = 1.0;

    let mut run_vp = |events: Vec<Event>,
                      buf: &mut TextBuffer,
                      view: &mut EditorViewState|
     -> egui::FullOutput {
        t += 0.08;
        crate::test_support::discard_textures(ctx.run_ui(raw(events, t), |ui| {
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
                let _ = show_editor_viewport(ui, "log_ctrl_vp", buf, view, &vp);
            });
        }))
    };

    // Click Filter TextEdit and type "ERROR" -> triggers resp.changed()
    let f0 = run_vp(vec![], &mut small_buf, &mut view);
    let filter_box = find_text(&f0, "Filter lines").expect("Filter lines hint");
    let _ = run_vp(
        click_evs(filter_box, PointerButton::Primary, Modifiers::NONE),
        &mut small_buf,
        &mut view,
    );
    let _ = run_vp(vec![Event::Text("ERROR".into())], &mut small_buf, &mut view);
    assert_eq!(view.log_filter.opts.query, "ERROR");
    assert_eq!(view.log_filter.match_count, 1);

    // Click `.*` regex toggle button in log banner
    let f1 = run_vp(vec![], &mut small_buf, &mut view);
    let rx_btn = find_exact(&f1, ".*").expect("log banner .* button");
    let _ = run_vp(
        click_evs(rx_btn, PointerButton::Primary, Modifiers::NONE),
        &mut small_buf,
        &mut view,
    );
    assert!(view.log_filter.opts.regex);

    // Click `+` then `−` context buttons
    let plus_btn = find_exact(&f1, "+").expect("+ button");
    let _ = run_vp(
        click_evs(plus_btn, PointerButton::Primary, Modifiers::NONE),
        &mut small_buf,
        &mut view,
    );
    assert_eq!(view.log_filter.opts.context_lines, 1);

    let f2 = run_vp(vec![], &mut small_buf, &mut view);
    let minus_btn = find_exact(&f2, "−").expect("− button");
    let _ = run_vp(
        click_evs(minus_btn, PointerButton::Primary, Modifiers::NONE),
        &mut small_buf,
        &mut view,
    );
    assert_eq!(view.log_filter.opts.context_lines, 0);

    // Click inside editor text area when 0 filtered lines are visible (hits visible_lines.is_empty())
    view.log_filter.opts.regex = false;
    view.log_filter.opts.query = "NO_SUCH_LOG_ENTRY".into();
    let f_zero = run_vp(vec![], &mut small_buf, &mut view);
    let empty_msg = find_text(&f_zero, "No lines match filter").expect("empty filter text");
    let _ = run_vp(
        click_evs(empty_msg, PointerButton::Primary, Modifiers::NONE),
        &mut small_buf,
        &mut view,
    );

    // Render `"Filtering..."` indicator, duplicate-in-flight guard, and cancelled-worker disconnect
    let mut big_text = String::with_capacity(400_000);
    for i in 0..20_000 {
        let _ = writeln!(big_text, "2026-04-01 INFO payload line number {i}");
    }
    let mut big_buf = TextBuffer::from_str(BufferId(405), "big_async.log", &big_text);
    let big_snap =
        SyntaxSnapshot::empty(LanguageId::PlainLog, big_buf.version, big_buf.len_lines());
    let mut big_view = EditorViewState::default();
    big_view.log_filter.async_mode = true;
    big_view.log_filter.opts.regex = true;
    big_view.log_filter.opts.query = "line.*19999".into();

    // Spawning inside show_editor_viewport renders `"Filtering..."` before the background thread returns
    t += 0.1;
    let f_filt = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], t), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let vp = EditorViewportContext {
                cfg: &cfg,
                keymap: test_keymap(),
                pal: &pal,
                snap: &big_snap,
                gutter_hunks: &[],
                blame_lines: &[],
                diff_overlay: None,
                can_show_git_history: false,
                is_focused: true,
                allow_input: true,
                compact_embed: false,
            };
            let _ = show_editor_viewport(ui, "big_async_vp", &mut big_buf, &mut big_view, &vp);
        });
    }));
    assert!(find_text(&f_filt, "Filtering...").is_some());

    // Duplicate sync while job is still pending hits pending-dedup early return
    big_view.log_filter.sync_if_dirty(&big_buf);

    // Cancel the in-flight job's atomic flag directly so the worker exits with Ok(None) & drops tx,
    // exercising `TryRecvError::Disconnected` inside `poll_async`.
    if let Some(job) = big_view.log_filter.in_flight.clone() {
        job.cancel.store(true, Ordering::Relaxed);
    }
    let disc_start = std::time::Instant::now();
    while big_view.log_filter.in_flight.is_some()
        && disc_start.elapsed() < std::time::Duration::from_secs(2)
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
        let _ = big_view.log_filter.poll_async();
    }
    assert!(!big_view.log_filter.is_filtering);
}

#[test]
fn typing_over_multiline_selection_recomputes_layout_without_panic() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal(false);
    let snap = SyntaxSnapshot::empty(LanguageId::PlainLog, 0, 6);
    let mut t = 0.0;

    for soft_wrap in [false, true] {
        let cfg = AppConfig {
            soft_wrap,
            ..Default::default()
        };

        // 1. Full-document multiline selection (6 lines -> 1 line)
        let mut buf =
            TextBuffer::from_str(BufferId(901), "lines.txt", "red\nred\nblue\nKEEP\nTAIL\n");
        let mut view = EditorViewState {
            carets: CaretSet::from_carets(vec![Caret::selection(0, buf.len_chars())], 0, false),
            ..Default::default()
        };

        t += 0.1;
        let raw_x = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 500.0))),
            focused: true,
            time: Some(t),
            events: vec![Event::Text("x".into())],
            ..Default::default()
        };
        let mut out = EditorViewportOutcome::default();
        let _ = crate::test_support::discard_textures(ctx.run_ui(raw_x, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp_ctx = EditorViewportContext {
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
                out = show_editor_viewport(ui, "bug1_all", &mut buf, &mut view, &vp_ctx);
            });
        }));
        assert!(out.edited);
        assert_eq!(buf.text(), "x");
        assert!(buf.is_dirty());
        assert!(buf.undo(&mut view.carets));
        assert_eq!(buf.text(), "red\nred\nblue\nKEEP\nTAIL\n");

        // 2. Partial multiline selection (5 lines -> 3 lines)
        let mut partial =
            TextBuffer::from_str(BufferId(902), "partial.txt", "red\nblue\nKEEP\nTAIL\n");
        let mut pview = EditorViewState {
            carets: CaretSet::from_carets(vec![Caret::selection(0, 9)], 0, false),
            ..Default::default()
        }; // "red\nblue\n"

        t += 0.1;
        let raw_p = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 500.0))),
            focused: true,
            time: Some(t),
            events: vec![Event::Text("x".into())],
            ..Default::default()
        };
        let mut pout = EditorViewportOutcome::default();
        let _ = crate::test_support::discard_textures(ctx.run_ui(raw_p, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp_ctx = EditorViewportContext {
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
                pout = show_editor_viewport(ui, "bug1_part", &mut partial, &mut pview, &vp_ctx);
            });
        }));
        assert!(pout.edited);
        assert_eq!(partial.text(), "xKEEP\nTAIL\n");
        assert!(partial.undo(&mut pview.carets));
        assert_eq!(partial.text(), "red\nblue\nKEEP\nTAIL\n");
    }
}

#[test]
fn replace_in_selection_multiline_highlight_and_column_mode() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = crate::theme::apply_app_theme(&ctx, &cfg, None);
    let snap = SyntaxSnapshot::empty(LanguageId::PlainLog, 0, 8);
    let mut t = 1.0f64;

    let mut run_vp = |events: Vec<Event>,
                      buf: &mut TextBuffer,
                      view: &mut EditorViewState|
     -> (egui::FullOutput, EditorViewportOutcome) {
        t += 0.1;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(960.0, 520.0))),
            focused: true,
            time: Some(t),
            events,
            ..Default::default()
        };
        let mut out = EditorViewportOutcome::default();
        let full = crate::test_support::discard_textures(ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp_ctx = EditorViewportContext {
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
                out = show_editor_viewport(ui, "h4_vp", buf, view, &vp_ctx);
            });
        }));
        (full, out)
    };

    // Bug 04: Replace in Selection shrinks in_selection and never touches line 3
    let mut sel_buf = TextBuffer::from_str(BufferId(940), "sel.txt", "cat\ncat\ncat\nSAFE cat\n");
    let mut sel_view = EditorViewState::default();
    sel_view.find_bar.open = true;
    sel_view.find_bar.replace_mode = true;
    sel_view.find_bar.opts.query = "cat".into();
    sel_view.find_bar.opts.in_selection = Some((0, 8)); // first two complete lines "cat\ncat\n"
    sel_view.find_bar.replacement.clear();
    sel_view.find_bar.recompute(&sel_buf, Some(&snap));
    assert_eq!(sel_view.find_bar.matches.len(), 2);

    let _ = run_vp(vec![], &mut sel_buf, &mut sel_view);
    let (f0, _) = run_vp(vec![], &mut sel_buf, &mut sel_view);
    let rep_pos = find_exact(&f0, "Replace").expect("Replace button");
    let (_, o1) = run_vp(
        click_evs(rep_pos, PointerButton::Primary, Modifiers::NONE),
        &mut sel_buf,
        &mut sel_view,
    );
    assert!(o1.edited);
    assert_eq!(
        sel_view.find_bar.matches.len(),
        1,
        "after first replacement in selection, exactly 1 match must remain"
    );
    assert_eq!(sel_view.find_bar.opts.in_selection, Some((0, 5)));

    let (f1, _) = run_vp(vec![], &mut sel_buf, &mut sel_view);
    let rep_all_pos = find_exact(&f1, "Replace All").expect("Replace All button");
    let (_, o2) = run_vp(
        click_evs(rep_all_pos, PointerButton::Primary, Modifiers::NONE),
        &mut sel_buf,
        &mut sel_view,
    );
    assert!(o2.edited);
    assert_eq!(
        sel_buf.text(),
        "\n\ncat\nSAFE cat\n",
        "line 3 must retain 'cat' after Replace All in selection"
    );

    // Bug 12: Multiline regex match paints search_active_bg rectangles on BOTH line 0 and line 1
    let mut ml_buf = TextBuffer::from_str(BufferId(941), "ml.txt", "external café\nsecond line");
    let mut ml_view = EditorViewState::default();
    ml_view.find_bar.open = true;
    ml_view.find_bar.opts.use_regex = true;
    ml_view.find_bar.opts.query = r"external.*\nsecond".into();
    ml_view.find_bar.recompute(&ml_buf, Some(&snap));
    assert_eq!(ml_view.find_bar.matches.len(), 1);
    let (f_ml, _) = run_vp(vec![], &mut ml_buf, &mut ml_view);
    let mut active_rects: Vec<Rect> = Vec::new();
    fn collect_rects(shapes: &[egui::epaint::ClippedShape], col: Color32, dst: &mut Vec<Rect>) {
        for cs in shapes {
            match &cs.shape {
                egui::Shape::Rect(r) if r.fill == col => dst.push(r.rect),
                egui::Shape::Vec(v) => {
                    for s in v {
                        if let egui::Shape::Rect(r) = s {
                            if r.fill == col {
                                dst.push(r.rect);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    collect_rects(&f_ml.shapes, pal.search_active_bg, &mut active_rects);
    assert!(
        active_rects.len() >= 2,
        "multiline match must highlight spans on both lines, got {active_rects:?}"
    );
    let min_y = active_rects
        .iter()
        .map(|r| r.min.y)
        .fold(f32::INFINITY, f32::min);
    let max_y = active_rects
        .iter()
        .map(|r| r.min.y)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_y - min_y >= 10.0,
        "highlight rects must span two distinct visual lines: {active_rects:?}"
    );

    // Bug 16: Plain editor click preserves explicitly enabled Column Selection Mode
    let mut cm_buf = TextBuffer::from_str(BufferId(942), "cm.txt", "alpha beta\ngamma delta\n");
    let mut cm_view = EditorViewState::default();
    cm_view.carets.column_mode = true;
    let _ = run_vp(vec![], &mut cm_buf, &mut cm_view);
    let click_pos = Pos2::new(140.0, 24.0);
    let (_, o_click) = run_vp(
        click_evs(click_pos, PointerButton::Primary, Modifiers::NONE),
        &mut cm_buf,
        &mut cm_view,
    );
    assert!(o_click.caret_moved);
    assert!(
        cm_view.carets.column_mode,
        "plain editor click must preserve Column Selection Mode"
    );
}

#[test]
fn filtered_log_navigation_and_soft_wrap_vertical_movement() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let snap = SyntaxSnapshot::empty(LanguageId::detect(None, ""), 0, 10);
    let mut t = 1.0_f64;

    // Bug 12: Down in a filtered log skips hidden lines so typing edits the next visible line
    let cfg_nowrap = AppConfig {
        soft_wrap: false,
        ..AppConfig::default()
    };
    let mut log_buf = TextBuffer::from_str(
        BufferId(950),
        "app.log",
        "ERROR one\nINFO hidden_secret\nERROR two\n",
    );
    let mut log_view = EditorViewState::default();
    log_view.log_filter.async_mode = false;
    log_view.log_filter.opts.query = "ERROR".into();
    let _ = log_view.log_filter.sync_with_ctx(&log_buf, None);
    log_view.carets = CaretSet::single(0);

    let mut run_log = |events: Vec<Event>, b: &mut TextBuffer, v: &mut EditorViewState| {
        t += 0.05;
        let mut out = EditorViewportOutcome::default();
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 320.0))),
                focused: true,
                time: Some(t),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    out = show_editor_viewport(
                        ui,
                        "bug12_log",
                        b,
                        v,
                        &EditorViewportContext {
                            cfg: &cfg_nowrap,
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
                        },
                    );
                });
            },
        ));
        out
    };

    let _ = run_log(vec![], &mut log_buf, &mut log_view);
    let _ = run_log(
        vec![Event::Key {
            key: Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        &mut log_buf,
        &mut log_view,
    );
    let (line_after_down, _) = log_buf.char_to_line_col(log_view.carets.primary().head);
    assert_eq!(
        line_after_down, 2,
        "ArrowDown in filtered log must skip hidden line 1 and land on visible line 2"
    );
    let _ = run_log(vec![Event::Text("!".into())], &mut log_buf, &mut log_view);
    assert_eq!(
        log_buf.text(),
        "ERROR one\nINFO hidden_secret\n!ERROR two\n",
        "hidden line 1 must remain completely untouched"
    );

    // Bug 36: Soft-wrap ArrowDown steps through wrapped visual rows instead of skipping to line 1
    let cfg_wrap = AppConfig {
        soft_wrap: true,
        ..AppConfig::default()
    };
    let long_line = "0123456789".repeat(12); // 120 chars -> wraps into multiple rows in 260px viewport
    let mut wrap_buf =
        TextBuffer::from_str(BufferId(951), "wrap.txt", &format!("{long_line}\nsecond\n"));
    let mut wrap_view = EditorViewState {
        carets: CaretSet::single(2), // line 0, col 2
        ..Default::default()
    };

    let mut run_wrap = |events: Vec<Event>, b: &mut TextBuffer, v: &mut EditorViewState| {
        t += 0.05;
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(260.0, 320.0))),
                focused: true,
                time: Some(t),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = show_editor_viewport(
                        ui,
                        "bug36_wrap",
                        b,
                        v,
                        &EditorViewportContext {
                            cfg: &cfg_wrap,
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
                        },
                    );
                });
            },
        ));
    };

    run_wrap(vec![], &mut wrap_buf, &mut wrap_view);
    run_wrap(
        vec![Event::Key {
            key: Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        &mut wrap_buf,
        &mut wrap_view,
    );
    let (l1, c1) = wrap_buf.char_to_line_col(wrap_view.carets.primary().head);
    assert_eq!(
        l1, 0,
        "ArrowDown on a wrapped line must stay on logical line 0 (second visual row)"
    );
    assert!(
        c1 > 10 && c1 < long_line.len(),
        "caret must land on second wrapped segment, got col {c1}"
    );
    // ArrowUp returns to the first wrapped row at col 2
    run_wrap(
        vec![Event::Key {
            key: Key::ArrowUp,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        &mut wrap_buf,
        &mut wrap_view,
    );
    assert_eq!(
        wrap_buf.char_to_line_col(wrap_view.carets.primary().head),
        (0, 2)
    );
}

#[test]
fn regression_scroll_to_line_unfolds_nested_folds_and_honors_above_folds() {
    let lh = 20.0;
    // Fold A: 2..=11 (hides 9 lines: 3..=11) — above target, must stay collapsed
    // Fold B: 15..=40 (outer enclosing target line 28) — must unfold
    // Fold C: 20..=35 (inner enclosing target line 28) — must unfold
    // Fold D: 21..=24 (nested inside C, but does NOT enclose 28) — stays collapsed (hides 3 lines: 22..=24)
    let mut view = EditorViewState {
        custom_folds: vec![
            FoldRegion {
                start_line: 2,
                end_line: 11,
                kind: FoldKind::Block,
                placeholder: "{...}".into(),
            },
            FoldRegion {
                start_line: 15,
                end_line: 40,
                kind: FoldKind::Block,
                placeholder: "{...}".into(),
            },
            FoldRegion {
                start_line: 20,
                end_line: 35,
                kind: FoldKind::Block,
                placeholder: "{...}".into(),
            },
            FoldRegion {
                start_line: 21,
                end_line: 24,
                kind: FoldKind::Block,
                placeholder: "{...}".into(),
            },
        ],
        ..EditorViewState::default()
    };
    view.collapsed_folds.extend([2, 15, 20, 21]);

    view.scroll_to_line(28, lh);

    // Outer & inner enclosing folds (15 and 20) unfolded; non-enclosing folds (2 and 21) preserved
    assert!(!view.collapsed_folds.contains(&15));
    assert!(!view.collapsed_folds.contains(&20));
    assert!(view.collapsed_folds.contains(&2));
    assert!(view.collapsed_folds.contains(&21));

    // Hidden lines before 28: (3..=11) = 9 lines + (22..=24) = 3 lines => 12 hidden lines
    // Visible row for line 28 is 28 - 12 = 16 -> scroll_y = (16 - 4) * 20 = 240.0
    assert!(
        (view.scroll_y - 240.0).abs() < 1e-3,
        "got {}",
        view.scroll_y
    );

    // Also test scroll_to_line_with_folds with syntax folds
    let snap_folds = vec![FoldRegion {
        start_line: 50,
        end_line: 80,
        kind: FoldKind::Block,
        placeholder: "{...}".into(),
    }];
    view.collapsed_folds.insert(50);
    view.scroll_to_line_with_folds(65, lh, &snap_folds);
    assert!(!view.collapsed_folds.contains(&50));
    // Visible row for line 65: 65 - 12 = 53 -> (53 - 4) * 20 = 980.0
    assert!(
        (view.scroll_y - 980.0).abs() < 1e-3,
        "got {}",
        view.scroll_y
    );
}

#[test]
fn regression_scroll_to_line_maps_through_live_log_filter_and_o1_bounds_check() {
    let lh = 20.0;
    let mut view = EditorViewState::default();
    let vis = Arc::new((0..30).map(|i| i * 10).collect::<Vec<usize>>()); // 0, 10, ..., 290
    view.log_filter.visible_lines = Some(Arc::clone(&vis));

    // Exact match: raw line 200 is at filtered row 20 -> scroll_y = (20 - 4) * 20 = 320.0
    view.scroll_to_line(200, lh);
    assert!(
        (view.scroll_y - 320.0).abs() < 1e-3,
        "got {}",
        view.scroll_y
    );

    // Line filtered out (between 200 and 210): maps to insertion point row 21 -> (21 - 4) * 20 = 340.0
    view.scroll_to_line(205, lh);
    assert!(
        (view.scroll_y - 340.0).abs() < 1e-3,
        "got {}",
        view.scroll_y
    );

    // Line past end of filtered rows: clamps to last row 29 -> (29 - 4) * 20 = 500.0
    view.scroll_to_line(9999, lh);
    assert!(
        (view.scroll_y - 500.0).abs() < 1e-3,
        "got {}",
        view.scroll_y
    );

    // O(1) bounds check on sorted visible_lines: reuses Arc when last < total_lines, clamps via partition_point when buffer shrank
    let in_bounds = build_visible_lines_from_log_filter(&vis, 300);
    assert_eq!(in_bounds.len(), 30);
    if let VisibleLines::Filtered(ref arc) = in_bounds {
        assert!(
            Arc::ptr_eq(arc, &vis),
            "in-bounds filter must reuse Arc in O(1)"
        );
    } else {
        panic!("expected VisibleLines::Filtered");
    }

    let shrunk = build_visible_lines_from_log_filter(&vis, 105);
    assert_eq!(shrunk.len(), 11); // 0, 10, ..., 100
    assert_eq!(shrunk.row_to_line(10), Some(100));
    assert_eq!(shrunk.row_to_line(11), None);
}
