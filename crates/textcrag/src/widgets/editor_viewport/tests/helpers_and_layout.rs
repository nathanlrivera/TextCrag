use super::*;
use crate::widgets::editor_viewport::layout::{
    bucket_scrollbar_match_ys, bucket_scrollbar_sorted_lines, build_visible_lines_compact,
    decimal_digit_count, find_fold_at, find_gutter_hunk_for_line, max_scroll_y, GutterMetrics,
    GutterMetricsInput, VisibleLines,
};
use crate::widgets::editor_viewport::paint::paint_highlighted_line;
use crag_core::{BufferId, ResolvedTheme};
use crag_search::{find_all_in_buffer, SearchOptions};
use crag_syntax::{analyze_document, FoldKind, HighlightSpan, TokenKind};
use crag_vcs::{GutterHunk, HunkKind, HunkSelection};
use egui::{Event, FontId, Modifiers, PointerButton, Pos2, Rect, Vec2};
use std::collections::HashSet;
use std::fmt::Write;
use std::sync::Arc;

#[test]
fn helpers_visible_lines_scroll_find_state_and_empty_word_guard() {
    let cfg = AppConfig::default();
    let lh = editor_line_height(&cfg);
    assert!(lh >= cfg.font_size + 2.0);

    // build_visible_lines
    let folds = vec![FoldRegion {
        start_line: 1,
        end_line: 4,
        kind: FoldKind::Block,
        placeholder: "{...}".into(),
    }];
    let mut collapsed = HashSet::new();
    assert_eq!(
        build_visible_lines(6, &folds, &collapsed),
        vec![0, 1, 2, 3, 4, 5]
    );
    collapsed.insert(1);
    collapsed.insert(5); // collapsed without matching fold still emits line 5
    assert_eq!(build_visible_lines(6, &folds, &collapsed), vec![0, 1, 5]);

    // ensure_caret_visible above and below viewport
    let mut buf = TextBuffer::from_str(
        BufferId(1),
        "big.rs",
        &(0..100).map(|i| format!("line {i}\n")).collect::<String>(),
    );
    let mut view = EditorViewState {
        carets: CaretSet::single(buf.line_col_to_char(80, 0)),
        ..Default::default()
    };
    view.ensure_caret_visible(&buf, 200.0, 20.0);
    assert!(view.scroll_y > 1000.0);
    view.carets = CaretSet::single(0);
    view.ensure_caret_visible(&buf, 200.0, 20.0);
    assert_eq!(view.scroll_y, 0.0);

    // InFileFindState::recompute + jump_find_match
    view.find_bar.open = false;
    view.find_bar.opts.query = "line".into();
    view.find_bar.recompute(&buf, None);
    assert!(view.find_bar.matches.is_empty());
    jump_find_match(&buf, &mut view, true, 20.0); // empty no-op

    view.find_bar.open = true;
    view.find_bar.current_match = 9999;
    view.find_bar.recompute(&buf, None);
    assert_eq!(view.find_bar.matches.len(), 100);
    assert_eq!(view.find_bar.current_match, 0);
    jump_find_match(&buf, &mut view, true, 20.0);
    assert_eq!(view.find_bar.current_match, 1);
    jump_find_match(&buf, &mut view, false, 20.0);
    assert_eq!(view.find_bar.current_match, 0);

    view.find_bar.opts.use_regex = true;
    view.find_bar.opts.query = "[bad".into();
    view.find_bar.recompute(&buf, None);
    assert!(view.find_bar.regex_error.is_some());
    assert!(view.find_bar.matches.is_empty());

    // Render with find_bar closed
    view.find_bar.open = false;
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal(false);
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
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
            let _ = show_editor_viewport(ui, "empty_pin", &mut buf, &mut view, &vp);
        });
    }));
}

#[test]
fn visible_lines_compact_fold_lookup_unicode_paint_and_caches() {
    // 1. VisibleLines Unfolded (zero-alloc) & Folded mapping
    let snap_folds = vec![
        FoldRegion {
            start_line: 1,
            end_line: 3,
            kind: FoldKind::Block,
            placeholder: "{...}".into(),
        },
        FoldRegion {
            start_line: 6,
            end_line: 8,
            kind: FoldKind::Block,
            placeholder: "{...}".into(),
        },
    ];
    let custom_folds = vec![FoldRegion {
        start_line: 4,
        end_line: 5,
        kind: FoldKind::Block,
        placeholder: "...".into(),
    }];
    let mut collapsed = HashSet::new();
    let unfolded = build_visible_lines_compact(10, &snap_folds, &custom_folds, &collapsed);
    assert_eq!(unfolded, VisibleLines::Unfolded(10));
    assert_eq!(unfolded.len(), 10);
    assert!(!unfolded.is_empty());
    assert_eq!(unfolded.row_to_line(5), Some(5));
    assert_eq!(unfolded.row_to_line(10), None);
    assert_eq!(unfolded.line_to_row(7), Some(7));
    assert_eq!(unfolded.line_to_row(10), None);
    assert!(VisibleLines::Unfolded(0).is_empty());

    collapsed.insert(1);
    collapsed.insert(4);
    let folded = build_visible_lines_compact(10, &snap_folds, &custom_folds, &collapsed);
    assert_eq!(
        folded,
        VisibleLines::Folded(Arc::new(vec![0, 1, 4, 6, 7, 8, 9]))
    );
    assert_eq!(folded.len(), 7);
    assert_eq!(folded.row_to_line(2), Some(4));
    assert_eq!(folded.line_to_row(6), Some(3));
    assert_eq!(folded.line_to_row(2), None); // hidden inside fold
    assert_eq!(folded.line_to_row_or_insert(2), 2);

    assert_eq!(
        find_fold_at(&snap_folds, &custom_folds, 6).map(|f| f.end_line),
        Some(8)
    );
    assert_eq!(
        find_fold_at(&snap_folds, &custom_folds, 4).map(|f| f.end_line),
        Some(5)
    );
    assert!(find_fold_at(&snap_folds, &custom_folds, 2).is_none());

    // 2. Unicode rendering + large-file viewport slice cache reuse
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        show_whitespaces: true,
        ..Default::default()
    };
    let pal = test_pal(false);
    let mut buf = TextBuffer::from_str(
        BufferId(99),
        "cache_test.rs",
        "// hello world café 🚀\nlet αβγ = \"tab\there\";\n",
    );
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let mut view = EditorViewState::default();

    let render_once =
        |cfg: &AppConfig, buf: &mut TextBuffer, view: &mut EditorViewState, t: f64| {
            crate::test_support::discard_textures(ctx.run_ui(raw(vec![], t), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let vp = EditorViewportContext {
                        cfg,
                        keymap: test_keymap(),
                        pal: &pal,
                        snap: &snap,
                        gutter_hunks: &[],
                        blame_lines: &[],
                        diff_overlay: None,
                        can_show_git_history: false,
                        is_focused: true,
                        allow_input: false,
                        compact_embed: false,
                    };
                    let _ = show_editor_viewport(ui, "cache_vp", buf, view, &vp);
                });
            }))
        };

    let out1 = render_once(&cfg, &mut buf, &mut view, 1.0);
    assert!(find_text(&out1, "caf").is_some() && find_text(&out1, "é").is_some());

    // 3. Large-file viewport slice cache hits across identical frames and refreshes on scroll
    buf.is_large_file = true;
    let _ = render_once(&cfg, &mut buf, &mut view, 1.4);
    let ls1 = view.large_slice_cache.clone().expect("large slice cached");
    let _ = render_once(&cfg, &mut buf, &mut view, 1.5);
    let ls2 = view.large_slice_cache.clone().expect("large slice cached");
    assert!(Arc::ptr_eq(&ls1, &ls2), "large slice cache should hit");
}

#[test]
fn editor_viewport_visual_cols_soft_wrap_ime_and_binary_banner() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal(false);
    let mut cfg = AppConfig {
        soft_wrap: true,
        show_line_numbers: true,
        ..Default::default()
    };

    // 1. Soft-Wrap creates multiple wrapped rows in display_line_indices() and supports continuation clicks
    let long_line = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega\n\t日本語🚀end";
    let mut buf = TextBuffer::from_str(BufferId(201), "wrap.txt", long_line);
    let snap = analyze_document(LanguageId::PlainLog, &buf.text(), buf.version);
    let mut view = EditorViewState::default();

    let render = |cfg: &AppConfig,
                  buf: &mut TextBuffer,
                  view: &mut EditorViewState,
                  events: Vec<Event>,
                  t: f64| {
        let mut out = EditorViewportOutcome::default();
        let mut raw_inp = raw(events, t);
        // Narrow viewport so long_line definitely wraps onto multiple rows
        raw_inp.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(320.0, 300.0)));
        let full = crate::test_support::discard_textures(ctx.run_ui(raw_inp, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp = EditorViewportContext {
                    cfg,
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
                out = show_editor_viewport(ui, "p2_vp", buf, view, &vp);
            });
        }));
        (out, full)
    };

    let (_, f0) = render(&cfg, &mut buf, &mut view, vec![], 1.0);
    let dlines = view
        .display_line_indices()
        .expect("soft wrap layout should populate display_line_indices");
    let line0_rows = dlines.iter().filter(|&&l| l == 0).count();
    assert!(
        line0_rows >= 2,
        "expected line 0 to wrap onto >= 2 display rows, got {line0_rows}"
    );
    // Platform IMEOutput published when focused & editable
    assert!(f0.platform_output.ime.is_some());

    // Click on continuation row 1 -> places caret on line 0 with col > 0
    let lh = editor_line_height(&cfg);
    let click_pos = Pos2::new(140.0, lh * 1.5);
    let (click_out, _) = render(
        &cfg,
        &mut buf,
        &mut view,
        vec![
            Event::PointerMoved(click_pos),
            Event::PointerButton {
                pos: click_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            Event::PointerButton {
                pos: click_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
        1.1,
    );
    assert!(click_out.caret_moved);
    let (cl, cc) = buf.char_to_line_col(view.carets.primary().head);
    assert_eq!(cl, 0);
    assert!(
        cc > 5,
        "clicking wrapped continuation row should land past row 0, got col={cc}"
    );

    // 2. IME Preedit -> Commit -> Disabled lifecycle
    view.carets = CaretSet::single(0);
    let (_, f_pre) = render(
        &cfg,
        &mut buf,
        &mut view,
        vec![Event::Ime(egui::ImeEvent::Preedit {
            text: "nihon".into(),
            active_range_chars: None,
        })],
        1.2,
    );
    assert_eq!(view.ime_preedit.as_deref(), Some("nihon"));
    assert!(find_text(&f_pre, "nihon").is_some());

    let (commit_out, _) = render(
        &cfg,
        &mut buf,
        &mut view,
        vec![Event::Ime(egui::ImeEvent::Commit("日本".into()))],
        1.3,
    );
    assert!(commit_out.edited);
    assert!(view.ime_preedit.is_none());
    assert!(buf.text().starts_with("日本"));

    // 3. Binary file banner renders when buf.is_binary is true
    cfg.soft_wrap = false;
    let mut bin_buf =
        TextBuffer::from_str(BufferId(202), "blob.bin", "00000000: 89 50 4E 47 |....|\n");
    bin_buf.is_binary = true;
    bin_buf.read_only = true;
    bin_buf.disk_len = 16;
    let mut bin_view = EditorViewState::default();
    let (_, f_bin) = render(&cfg, &mut bin_buf, &mut bin_view, vec![], 1.4);
    assert!(
        find_text(&f_bin, "Binary file").is_some(),
        "expected Binary file banner to render"
    );
    assert!(bin_view.display_line_indices().is_none());
}

#[test]
fn editor_viewport_soft_wrap_syntax_segments_boundary_lines_and_navigation() {
    // 1. VisibleLines::Filtered & Unfolded::line_to_row_or_insert coverage
    let filtered = VisibleLines::Filtered(Arc::new(vec![2, 5, 9]));
    assert_eq!(filtered.len(), 3);
    assert!(!filtered.is_empty());
    assert_eq!(filtered.row_to_line(1), Some(5));
    assert_eq!(filtered.row_to_line(9), None);
    assert_eq!(filtered.line_to_row(5), Some(1));
    assert_eq!(filtered.line_to_row(4), None);
    assert_eq!(filtered.line_to_row_or_insert(4), 1);
    assert_eq!(VisibleLines::Unfolded(10).line_to_row_or_insert(15), 10);

    // 2. Soft-wrapped Rust document with long highlighted + non-ASCII continuation segments,
    //    collapsed fold, DiffLineOverlay boundary_lines + overview_markers, fold pill hover,
    //    and offscreen caret IME fallback
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal(false);
    let cfg = AppConfig {
        soft_wrap: true,
        show_whitespaces: true,
        show_line_numbers: true,
        ..Default::default()
    };
    let src = concat!(
        "fn fold_block() {\n",
        "    let hidden_inside_fold = 1;\n",
        "}\n",
        "let long_identifier_alpha = \"hello world café 🚀 日本語 token_mid and trailing_alpha_omega_identifier\"; // comment_tail\n",
        "let last_line = 42;\n",
    );
    let mut buf = TextBuffer::from_str(BufferId(402), "wrap_syntax.rs", src);
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let mut view = EditorViewState::default();
    view.collapsed_folds.insert(0);
    // Multi-line selection spanning across wrapped segments of line 3 into line 4
    let sel_start = buf.line_col_to_char(3, 4);
    let sel_end = buf.line_col_to_char(4, 10);
    view.carets = CaretSet::from_carets(vec![Caret::selection(sel_start, sel_end)], 0, false);

    // Open find bar matching tokens across wrapped segments on line 3
    view.find_bar.open = true;
    view.find_bar.opts.query = "alpha".into();
    view.find_bar.recompute(&buf, Some(&snap));
    assert!(view.find_bar.matches.len() >= 2);

    let mut diff_ov = DiffLineOverlay::default();
    diff_ov.boundary_lines.insert(0, pal.vcs_deleted);
    diff_ov.boundary_lines.insert(3, pal.vcs_added);
    diff_ov
        .boundary_lines
        .insert(buf.len_lines(), pal.vcs_modified);
    diff_ov.overview_markers.push((3, 4, pal.vcs_added));

    let mut t = 1.0;
    let mut render = |events: Vec<Event>,
                      buf: &mut TextBuffer,
                      view: &mut EditorViewState|
     -> egui::FullOutput {
        t += 0.08;
        let mut raw_inp = raw(events, t);
        raw_inp.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(300.0, 260.0)));
        crate::test_support::discard_textures(ctx.run_ui(raw_inp, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp = EditorViewportContext {
                    cfg: &cfg,
                    keymap: test_keymap(),
                    pal: &pal,
                    snap: &snap,
                    gutter_hunks: &[],
                    blame_lines: &[],
                    diff_overlay: Some(&diff_ov),
                    can_show_git_history: false,
                    is_focused: true,
                    allow_input: true,
                    compact_embed: false,
                };
                let _ = show_editor_viewport(ui, "wrap_syn_vp", buf, view, &vp);
            });
        }))
    };

    let f1 = render(vec![], &mut buf, &mut view);
    let dlines = view
        .display_line_indices()
        .expect("soft_wrap_cache populated");
    assert!(
        dlines.iter().filter(|&&l| l == 3).count() >= 3,
        "expected line 3 to wrap into >= 3 segments"
    );

    // Hover collapsed fold pill `{...}` to hit hovered stroke/fill/text branches
    let pill_pos = find_text(&f1, "...").expect("collapsed fold pill");
    let _ = render(vec![Event::PointerMoved(pill_pos)], &mut buf, &mut view);

    // Exercise soft-wrap display_row_for_line, ensure_caret_visible, and scroll_to_line
    let vis = build_visible_lines_compact(
        buf.len_lines(),
        &snap.folds,
        &view.custom_folds,
        &view.collapsed_folds,
    );
    let row_visible = view.display_row_for_line(3, &vis);
    let row_hidden = view.display_row_for_line(1, &vis); // folded away -> partition_point fallback
    assert!(row_visible >= row_hidden);

    // Caret deep into a continuation segment of line 3
    let lh = editor_line_height(&cfg);
    view.carets = CaretSet::single(buf.line_col_to_char(3, 75));
    view.scroll_y = 0.0;
    view.ensure_caret_visible(&buf, lh * 2.0, lh);
    assert!(view.scroll_y > 0.0);

    // Caret on a hidden folded line -> partition_point fallback in ensure_caret_visible
    view.carets = CaretSet::single(buf.line_col_to_char(1, 2));
    view.ensure_caret_visible(&buf, lh * 4.0, lh);

    // scroll_to_line with soft_wrap_cache active
    view.scroll_to_line(4, lh);

    // Scroll primary caret offscreen while focused & editable -> hits IME cursor_rect fallback
    let mut tall_text = String::new();
    for i in 0..80 {
        let _ = writeln!(tall_text, "let row_{i} = {i};");
    }
    let mut tall_buf = TextBuffer::from_str(BufferId(403), "tall.rs", &tall_text);
    let tall_snap = analyze_document(LanguageId::Rust, &tall_buf.text(), tall_buf.version);
    let mut tall_view = EditorViewState {
        carets: CaretSet::single(0), // line 0
        scroll_y: lh * 30.0,         // line 0 is scrolled offscreen
        ..Default::default()
    };
    t += 0.1;
    let f_off = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], t), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let vp = EditorViewportContext {
                cfg: &cfg,
                keymap: test_keymap(),
                pal: &pal,
                snap: &tall_snap,
                gutter_hunks: &[],
                blame_lines: &[],
                diff_overlay: None,
                can_show_git_history: false,
                is_focused: true,
                allow_input: true,
                compact_embed: false,
            };
            let _ =
                show_editor_viewport(ui, "offscreen_ime_vp", &mut tall_buf, &mut tall_view, &vp);
        });
    }));
    assert!(f_off.platform_output.ime.is_some());
}

#[test]
fn pure_layout_digit_count_scroll_clamp_and_gutter_metrics() {
    assert_eq!(decimal_digit_count(0), 1);
    assert_eq!(decimal_digit_count(1), 1);
    assert_eq!(decimal_digit_count(9), 1);
    assert_eq!(decimal_digit_count(10), 2);
    assert_eq!(decimal_digit_count(999), 3);
    assert_eq!(decimal_digit_count(1_000), 4);
    assert_eq!(decimal_digit_count(1_000_000), 7);

    // Unified 0.4 scroll clamp
    assert_eq!(max_scroll_y(10, 20.0, 600.0), 0.0);
    assert!((max_scroll_y(100, 20.0, 500.0) - (2000.0 - 200.0)).abs() < 1e-3);

    // GutterMetrics pure geometry
    let full = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 600.0));
    let m = GutterMetrics::compute(GutterMetricsInput {
        full_rect: full,
        total_lines: 12_345,
        char_width: 9.0,
        scale: 1.0,
        show_line_numbers: true,
        show_blame: true,
        has_blame_lines: true,
        compact_embed: false,
        has_custom_folds: false,
    });
    assert_eq!(m.blame_width, 185.0);
    assert_eq!(m.line_num_w, 5.0 * 9.0 + 22.0);
    assert_eq!(m.gutter_rect.max.x, m.text_rect.min.x);
    assert_eq!(m.text_rect.max.x, m.right_gutter_rect.min.x);
    assert_eq!(m.right_gutter_rect.max.x, full.max.x);
}

#[test]
fn pure_layout_gutter_hunk_binary_search_matches_all_kinds_and_eof_removed() {
    let mk_hunk = |id: usize, kind: HunkKind, start_line: usize, end_line: usize| GutterHunk {
        id,
        kind,
        start_line,
        end_line,
        original_lines: Vec::new(),
        selection: HunkSelection {
            left_start: 0,
            left_end: 0,
            right_start: start_line,
            right_end: end_line,
            left_lines: Vec::new(),
            right_lines: Vec::new(),
            left_snapshot_hash: 0,
            right_snapshot_hash: 0,
        },
    };
    let hunks = vec![
        mk_hunk(1, HunkKind::Added, 2, 5),
        mk_hunk(2, HunkKind::Removed, 6, 6),
        mk_hunk(3, HunkKind::Modified, 8, 10),
        mk_hunk(4, HunkKind::Removed, 12, 12), // EOF deletion past last line index 11
    ];
    let total_lines = 12;

    assert!(find_gutter_hunk_for_line(&[], 0, total_lines, false).is_none());
    assert!(find_gutter_hunk_for_line(&hunks, 1, total_lines, false).is_none());
    assert_eq!(
        find_gutter_hunk_for_line(&hunks, 2, total_lines, false).map(|h| h.id),
        Some(1)
    );
    assert_eq!(
        find_gutter_hunk_for_line(&hunks, 4, total_lines, true).map(|h| h.id),
        Some(1)
    );
    assert!(find_gutter_hunk_for_line(&hunks, 5, total_lines, false).is_none());
    assert_eq!(
        find_gutter_hunk_for_line(&hunks, 6, total_lines, false).map(|h| h.id),
        Some(2)
    );
    // Removed markers do not repeat on wrapped continuation rows
    assert!(find_gutter_hunk_for_line(&hunks, 6, total_lines, true).is_none());
    assert_eq!(
        find_gutter_hunk_for_line(&hunks, 9, total_lines, false).map(|h| h.id),
        Some(3)
    );
    // EOF removed hunk at start_line=12 clamps to last line index 11
    assert_eq!(
        find_gutter_hunk_for_line(&hunks, 11, total_lines, false).map(|h| h.id),
        Some(4)
    );
    assert!(find_gutter_hunk_for_line(&hunks, 11, total_lines, true).is_none());
}

#[test]
fn pure_layout_scrollbar_match_bucketing_caps_dense_match_counts() {
    // 100,000 matches across 100,000 lines on an 800px scrollbar with 2px buckets => <= 400 shapes
    let ys = bucket_scrollbar_sorted_lines(100_000, |i| i, 100_000, 10.0, 800.0, 2.0);
    assert!(
        !ys.is_empty() && ys.len() <= 400,
        "dense matches must pixel-bucket to <= 400 markers, got {}",
        ys.len()
    );
    assert!(ys.windows(2).all(|w| w[1] > w[0]));

    // Real MatchSpan slice via find_all_in_buffer
    let mut text = String::new();
    for i in 0..100 {
        if i == 0 || i == 50 || i == 99 {
            let _ = writeln!(text, "needle line {i}");
        } else {
            let _ = writeln!(text, "other line {i}");
        }
    }
    let buf = TextBuffer::from_str(BufferId(902), "bucket.txt", &text);
    let opts = SearchOptions {
        query: "needle".into(),
        ..SearchOptions::default()
    };
    let sparse = find_all_in_buffer(&buf, &opts, None).unwrap();
    assert_eq!(sparse.len(), 3);
    let sparse_ys = bucket_scrollbar_match_ys(&sparse, 100, 0.0, 400.0, 2.0);
    assert_eq!(sparse_ys.len(), 3);

    // Empty / degenerate track height returns empty
    assert!(bucket_scrollbar_match_ys(&[], 100, 0.0, 400.0, 2.0).is_empty());
    assert!(bucket_scrollbar_match_ys(&sparse, 100, 0.0, 0.0, 2.0).is_empty());
}

#[test]
fn regression_build_visible_lines_guards_malformed_and_max_folds() {
    let malformed = vec![
        // Inverted fold: end_line < start_line (would infinite-loop without `.max(line + 1)`)
        FoldRegion {
            start_line: 3,
            end_line: 1,
            kind: FoldKind::Block,
            placeholder: "{...}".into(),
        },
        // Overflowing fold: end_line == usize::MAX (would overflow `+ 1` without `saturating_add`)
        FoldRegion {
            start_line: 5,
            end_line: usize::MAX,
            kind: FoldKind::Block,
            placeholder: "{...}".into(),
        },
    ];
    let mut collapsed = HashSet::new();
    collapsed.insert(3);
    collapsed.insert(5);

    let vis = build_visible_lines(8, &malformed, &collapsed);
    assert_eq!(vis, vec![0, 1, 2, 3, 4, 5]);

    let compact = build_visible_lines_compact(8, &malformed, &[], &collapsed);
    assert_eq!(
        compact,
        VisibleLines::Folded(Arc::new(vec![0, 1, 2, 3, 4, 5]))
    );
}

#[test]
fn regression_paint_highlighted_line_guards_malformed_syntax_spans() {
    let ctx = crate::test_support::make_ctx();
    let pal = test_pal(false);
    let font = FontId::monospace(14.0);
    let style = LinePaintStyle {
        theme: ResolvedTheme::BasaltMonolith,
        font: &font,
        char_w: 8.0,
        tab_width: 4,
        show_whitespaces: false,
        pal: &pal,
    };
    let bad_spans = vec![
        HighlightSpan {
            start_col: 0,
            end_col: 0, // zero-width at start
            kind: TokenKind::Keyword,
        },
        HighlightSpan {
            start_col: 5,
            end_col: 2, // inverted span
            kind: TokenKind::String,
        },
        HighlightSpan {
            start_col: 2,
            end_col: 2, // zero-width mid-line
            kind: TokenKind::Number,
        },
        HighlightSpan {
            start_col: 4,
            end_col: 9999, // past end of line
            kind: TokenKind::Comment,
        },
    ];

    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let painter = ui.painter();
            paint_highlighted_line(painter, "let x = 42;", &bad_spans, Pos2::ZERO, &style);
            paint_highlighted_line(
                painter,
                "let 日本 = \"🚀\";",
                &bad_spans,
                Pos2::new(0.0, 20.0),
                &style,
            );
            paint_highlighted_line_segment(
                painter,
                "x = 42;",
                4,
                &bad_spans,
                Pos2::new(0.0, 40.0),
                &style,
            );
        });
    }));
}

#[test]
fn regression_soft_wrap_cache_invalidates_when_custom_folds_change() {
    let ctx = crate::test_support::make_ctx();
    let cfg = AppConfig {
        soft_wrap: true,
        ..AppConfig::default()
    };
    let pal = test_pal(false);
    let mut buf = TextBuffer::from_str(
        BufferId(901),
        "folded.json",
        "{\n  \"a\": 1,\n  \"b\": 2,\n  \"c\": 3,\n  \"d\": 4\n}\n",
    );
    let snap = analyze_document(LanguageId::Json, &buf.text(), buf.version);
    let mut view = EditorViewState::default();
    view.collapsed_folds.insert(1);

    let run_vp = |buf: &mut TextBuffer, view: &mut EditorViewState, t: f64| {
        let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], t), |ui| {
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
                let _ = show_editor_viewport(ui, "wrap_custom_fold_cache", buf, view, &vp);
            });
        }));
    };

    // Frame 1: collapsed_folds = {1}, custom_folds = [] -> all 7 lines visible
    run_vp(&mut buf, &mut view, 1.0);
    let rows_before = view
        .display_line_indices()
        .expect("soft wrap cache active")
        .to_vec();
    assert!(rows_before.contains(&2) && rows_before.contains(&3));

    // Frame 2: add custom fold 1..=3 with SAME buf.version and SAME collapsed_folds = {1}
    view.custom_folds.push(FoldRegion {
        start_line: 1,
        end_line: 3,
        kind: FoldKind::Block,
        placeholder: "{...}".into(),
    });
    run_vp(&mut buf, &mut view, 1.1);
    let rows_after_add = view
        .display_line_indices()
        .expect("soft wrap cache active")
        .to_vec();
    assert!(
        !rows_after_add.contains(&2) && !rows_after_add.contains(&3),
        "SoftWrapLayout cache must invalidate when custom_folds is added: {rows_after_add:?}"
    );
    assert!(rows_after_add.contains(&4));

    // Frame 3: expand custom fold range to 1..=4 (same count, same collapsed_folds)
    view.custom_folds[0].end_line = 4;
    run_vp(&mut buf, &mut view, 1.2);
    let rows_after_grow = view
        .display_line_indices()
        .expect("soft wrap cache active")
        .to_vec();
    assert!(
        !rows_after_grow.contains(&4),
        "SoftWrapLayout cache must invalidate when custom_folds end_line changes: {rows_after_grow:?}"
    );
}

#[test]
fn paint_line_run_places_non_ascii_width_1_glyphs_on_exact_grid() {
    let ctx = crate::test_support::make_ctx();
    let pal = test_pal(false);
    let font = FontId::monospace(14.0);
    let char_w = 8.0;
    let style = LinePaintStyle {
        theme: ResolvedTheme::BasaltMonolith,
        font: &font,
        char_w,
        tab_width: 4,
        show_whitespaces: false,
        pal: &pal,
    };

    let out = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], 1.0), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            paint_highlighted_line(ui.painter(), "abécdΩef", &[], Pos2::ZERO, &style);
        });
    }));

    let mut texts = Vec::new();
    collect_texts(&out.shapes, &mut texts);
    let expected = [
        ("ab", 0.0),
        ("é", 2.0 * char_w),
        ("cd", 3.0 * char_w),
        ("Ω", 5.0 * char_w),
        ("ef", 6.0 * char_w),
    ];
    for (glyphs, expected_x) in expected {
        assert!(
            texts
                .iter()
                .any(|(t, rect)| t == glyphs && (rect.min.x - expected_x).abs() < 0.01),
            "expected {glyphs:?} at x={expected_x}, got texts={texts:?}"
        );
    }
}

#[test]
fn folded_visible_lines_cache_reuses_arc_and_narrow_blame_gutter_does_not_invert() {
    let text = (0..12).map(|i| format!("line_{i}\n")).collect::<String>();
    let buf = TextBuffer::from_str(BufferId(943), "fold_cache.rs", &text);
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let snap = analyze_document(LanguageId::Rust, &text, buf.version);
    let mut view = EditorViewState::default();
    view.custom_folds.push(FoldRegion {
        start_line: 2,
        end_line: 6,
        kind: FoldKind::Block,
        placeholder: "{...}".into(),
    });
    view.collapsed_folds.insert(2);

    let ctx_data = EditorViewportContext {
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
    let v1 = build_visible_lines_for_viewport(&buf, &mut view, &ctx_data);
    let v2 = build_visible_lines_for_viewport(&buf, &mut view, &ctx_data);
    match (&v1, &v2) {
        (VisibleLines::Folded(a1), VisibleLines::Folded(a2)) => {
            assert!(
                Arc::ptr_eq(a1, a2),
                "unchanged collapsed fold state must reuse cached Arc<Vec<usize>>"
            );
        }
        other => panic!("expected VisibleLines::Folded pair, got {other:?}"),
    }

    // Adding a custom fold invalidates cache and produces a fresh Arc.
    view.collapsed_folds.insert(8);
    view.custom_folds.push(FoldRegion {
        start_line: 8,
        end_line: 10,
        kind: FoldKind::Block,
        placeholder: "{...}".into(),
    });
    let v3 = build_visible_lines_for_viewport(&buf, &mut view, &ctx_data);
    match (&v1, &v3) {
        (VisibleLines::Folded(a1), VisibleLines::Folded(a3)) => {
            assert!(!Arc::ptr_eq(a1, a3));
            assert!(a3.len() < a1.len());
        }
        other => panic!("expected VisibleLines::Folded after key change, got {other:?}"),
    }

    // Narrow 140px split with show_blame=true must not invert right_gutter_rect.
    let geom = GutterMetrics::compute(GutterMetricsInput {
        full_rect: Rect::from_min_size(Pos2::ZERO, egui::vec2(140.0, 400.0)),
        total_lines: 100,
        char_width: 8.0,
        scale: 1.0,
        show_line_numbers: true,
        show_blame: true,
        has_blame_lines: true,
        compact_embed: false,
        has_custom_folds: false,
    });
    assert!(
        geom.right_gutter_rect.min.x <= geom.right_gutter_rect.max.x,
        "right_gutter_rect must not invert on narrow split: {:?}",
        geom.right_gutter_rect
    );
    assert!(geom.text_rect.max.x <= geom.right_gutter_rect.min.x);
}
