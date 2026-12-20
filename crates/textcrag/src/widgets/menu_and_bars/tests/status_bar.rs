use super::super::bars::{GOTO_LINE_TOOLTIP, PULL_BUTTON_TOOLTIP};
use super::*;
use crag_core::{
    AppConfig, BufferId, Caret, CaretSet, FileEncoding, IndentStyle, LineEnding, TextBuffer,
    ThemeKind,
};
use egui::{Event, Modifiers, PointerButton, RawInput, Rect};

#[test]
fn status_bar_all_widgets_menus_and_caret_modes() {
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 400.0));
    let mut cfg = AppConfig::default();
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, cfg.ui_font_size);

    let mut buf = TextBuffer::from_str(BufferId(1), "demo.rs", "hello world\nsecond line\nthird\n");
    buf.editorconfig_active = true;
    buf.read_only = false;

    let run_sb = |ctx: &egui::Context,
                  events: Vec<Event>,
                  b: Option<&TextBuffer>,
                  cs: Option<&CaretSet>,
                  branch: Option<&str>,
                  indexing: bool,
                  c: &AppConfig|
     -> (StatusBarAction, egui::FullOutput) {
        let mut act = StatusBarAction::default();
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::Panel::bottom("status")
                    .exact_size(pal.m.status_bar_h)
                    .show(ui, |ui| {
                        act = show_status_bar(
                            ui,
                            &StatusBarContext {
                                status_msg: "Ready",
                                active_buf: b,
                                active_lang: b.map(|_| LanguageId::Rust),
                                active_image_info: None,
                                carets: cs,
                                git_branch: branch,
                                git_ahead_behind: (0, 0),
                                git_network_in_flight: false,
                                git_busy_note: None,
                                modal_open: false,
                                indexing,
                                cfg: c,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        (act, out)
    };

    // 1. Caret formatting variants: single-line selection, multi-line selection, multi-caret, read_only=true, auto_save OFF, indexing=true
    let ctx_var = crate::theme::test_egui_ctx();
    cfg.auto_save_on_focus_loss = false;
    cfg.auto_save_idle_enabled = false;
    buf.read_only = true;
    let mut cs_single = CaretSet::default();
    cs_single.primary_mut().anchor = 0;
    cs_single.primary_mut().head = 5; // 5 chars same line
    let (_, out_s) = run_sb(
        &ctx_var,
        vec![],
        Some(&buf),
        Some(&cs_single),
        Some("main"),
        true,
        &cfg,
    );
    assert!(collect_all_texts(&out_s.shapes)
        .iter()
        .any(|t| t.contains("5 chars")));

    let mut cs_multi_line = CaretSet::default();
    cs_multi_line.primary_mut().anchor = 0;
    cs_multi_line.primary_mut().head = 15; // crosses line break
    let (_, out_ml) = run_sb(
        &ctx_var,
        vec![],
        Some(&buf),
        Some(&cs_multi_line),
        None,
        false,
        &cfg,
    );
    assert!(collect_all_texts(&out_ml.shapes)
        .iter()
        .any(|t| t.contains("line breaks")));

    let cs_multi_caret = CaretSet::from_carets(vec![Caret::point(0), Caret::point(12)], 0, false);
    let (_, out_mc) = run_sb(
        &ctx_var,
        vec![],
        Some(&buf),
        Some(&cs_multi_caret),
        None,
        false,
        &cfg,
    );
    assert!(collect_all_texts(&out_mc.shapes)
        .iter()
        .any(|t| t.contains("2 carets")));

    // None buffer
    let _ = run_sb(&ctx_var, vec![], None, None, None, false, &cfg);

    // 2. Interactive clicks on every status bar widget
    cfg.auto_save_on_focus_loss = true;
    buf.read_only = false;
    buf.editorconfig_active = false;
    let cs = CaretSet::default();

    // Click Auto-Save
    let ctx = crate::theme::test_egui_ctx();
    let (_, out0) = run_sb(
        &ctx,
        vec![],
        Some(&buf),
        Some(&cs),
        Some("main"),
        false,
        &cfg,
    );
    let auto_pos = find_text_center(&out0.shapes, "Auto-Save: ON").unwrap();
    let _ = run_sb(
        &ctx,
        vec![Event::PointerMoved(auto_pos)],
        Some(&buf),
        Some(&cs),
        Some("main"),
        false,
        &cfg,
    );
    let (act, _) = run_sb(
        &ctx,
        click_at(auto_pos),
        Some(&buf),
        Some(&cs),
        Some("main"),
        false,
        &cfg,
    );
    assert!(act.toggle_auto_save);

    // Click Git Branch
    let git_pos = find_text_center(&out0.shapes, "Git: main").unwrap();
    let _ = run_sb(
        &ctx,
        vec![Event::PointerMoved(git_pos)],
        Some(&buf),
        Some(&cs),
        Some("main"),
        false,
        &cfg,
    );
    let (act, _) = run_sb(
        &ctx,
        click_at(git_pos),
        Some(&buf),
        Some(&cs),
        Some("main"),
        false,
        &cfg,
    );
    assert!(act.open_branches);

    // Click Line:Col -> goto_line
    let pos_pill = find_text_center(&out0.shapes, "1:1").unwrap();
    let (act, _) = run_sb(
        &ctx,
        click_at(pos_pill),
        Some(&buf),
        Some(&cs),
        Some("main"),
        false,
        &cfg,
    );
    assert!(act.goto_line);

    // Click Read-Only lock icon (located between Indent pill and Git pill)
    let indent_pos = find_text_center(&out0.shapes, &buf.indent_style.label()).unwrap();
    let mut lock_clicked = false;
    let mut lx = indent_pos.x + 20.0;
    while lx < git_pos.x - 10.0 {
        let _ = run_sb(
            &ctx,
            vec![Event::PointerMoved(Pos2::new(lx, git_pos.y))],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let (a, _) = run_sb(
            &ctx,
            click_at(Pos2::new(lx, git_pos.y)),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        if a.toggle_read_only {
            lock_clicked = true;
            break;
        }
        lx += 6.0;
    }
    assert!(lock_clicked, "Status bar lock icon should toggle read-only");

    // Open Indent menu & click all 3 options
    for (label, expected) in [
        ("2 spaces", IndentStyle::Spaces(2)),
        ("4 spaces", IndentStyle::Spaces(4)),
        ("Tab (4)", IndentStyle::Tabs(4)),
    ] {
        let ctx_m = crate::theme::test_egui_ctx();
        let (_, o) = run_sb(
            &ctx_m,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let ip = find_text_center(&o.shapes, &buf.indent_style.label()).unwrap();
        let _ = run_sb(
            &ctx_m,
            click_at(ip),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let (_, mo) = run_sb(
            &ctx_m,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let item = find_text_center(&mo.shapes, label).unwrap();
        let (a, _) = run_sb(
            &ctx_m,
            click_at(item),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        assert_eq!(a.set_indent, Some(expected));
    }

    // Open Encoding menu -> Convert & Reload
    {
        let ctx_m = crate::theme::test_egui_ctx();
        let (_, o) = run_sb(
            &ctx_m,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let ep = find_text_center(&o.shapes, buf.encoding.label()).unwrap();
        let _ = run_sb(
            &ctx_m,
            click_at(ep),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let (_, mo) = run_sb(
            &ctx_m,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let conv = find_text_center(&mo.shapes, "Convert to UTF-8").unwrap();
        let (a, _) = run_sb(
            &ctx_m,
            click_at(conv),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        assert_eq!(a.convert_encoding, Some(FileEncoding::Utf8));
    }
    {
        let ctx_m = crate::theme::test_egui_ctx();
        let (_, o) = run_sb(
            &ctx_m,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let ep = find_text_center(&o.shapes, buf.encoding.label()).unwrap();
        let _ = run_sb(
            &ctx_m,
            click_at(ep),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let (_, mo) = run_sb(
            &ctx_m,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let rel = find_text_center(&mo.shapes, "Reload as UTF-8").unwrap();
        let (a, _) = run_sb(
            &ctx_m,
            click_at(rel),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        assert_eq!(a.reload_encoding, Some(FileEncoding::Utf8));
    }

    // Open Line Separator menu -> click CRLF
    {
        let ctx_m = crate::theme::test_egui_ctx();
        let (_, o) = run_sb(
            &ctx_m,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let lp = find_text_center(&o.shapes, buf.line_ending.label()).unwrap();
        let _ = run_sb(
            &ctx_m,
            click_at(lp),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let (_, mo) = run_sb(
            &ctx_m,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let crlf = find_text_center(&mo.shapes, "CRLF").unwrap();
        let (a, _) = run_sb(
            &ctx_m,
            click_at(crlf),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        assert_eq!(a.set_line_ending, Some(LineEnding::CrLf));
    }

    // Regression: toggling `indexing` true -> false between pointer press and release must not drop clicks
    {
        let ctx_i = crate::theme::test_egui_ctx();
        let (_, o) = run_sb(
            &ctx_i,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            true,
            &cfg,
        );
        let ap = find_text_center(&o.shapes, "Auto-Save: ON").unwrap();
        let press = vec![
            Event::PointerMoved(ap),
            Event::PointerButton {
                pos: ap,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ];
        let release = vec![
            Event::PointerMoved(ap),
            Event::PointerButton {
                pos: ap,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ];
        let _ = run_sb(
            &ctx_i,
            press,
            Some(&buf),
            Some(&cs),
            Some("main"),
            true,
            &cfg,
        );
        let (a, _) = run_sb(
            &ctx_i,
            release,
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        assert!(
            a.toggle_auto_save,
            "indexing transition mid-click must not shift right status-bar IDs"
        );
    }

    // Language selector pill: click "Rust" -> click "Python" -> sets set_language = Some(Some(Python));
    // then open again -> click "Auto-Detect" -> sets set_language = Some(None)
    {
        let ctx_l = crate::theme::test_egui_ctx();
        let (_, o) = run_sb(
            &ctx_l,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let lang_pos = find_text_center(&o.shapes, "Rust").expect("Rust language pill");
        let _ = run_sb(
            &ctx_l,
            click_at(lang_pos),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let (_, mo) = run_sb(
            &ctx_l,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let py_pos = find_text_center(&mo.shapes, "Python").expect("Python in language menu");
        let (a, _) = run_sb(
            &ctx_l,
            click_at(py_pos),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        assert_eq!(a.set_language, Some(Some(LanguageId::Python)));
        let _ = run_sb(
            &ctx_l,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );

        let _ = run_sb(
            &ctx_l,
            click_at(lang_pos),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let (_, mo2) = run_sb(
            &ctx_l,
            vec![],
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        let auto_pos =
            find_text_center(&mo2.shapes, "Auto-Detect").expect("Auto-Detect in language menu");
        let (a2, _) = run_sb(
            &ctx_l,
            click_at(auto_pos),
            Some(&buf),
            Some(&cs),
            Some("main"),
            false,
            &cfg,
        );
        assert_eq!(a2.set_language, Some(None));
    }
}

#[test]
fn status_bar_tooltips_fix_pull_typo_and_omit_hardcoded_shortcuts() {
    assert_eq!(PULL_BUTTON_TOOLTIP, "Pull changes");
    assert!(!PULL_BUTTON_TOOLTIP.contains("(Pull)"));
    assert_eq!(GOTO_LINE_TOOLTIP, "Go to Line : Column");
    assert!(!GOTO_LINE_TOOLTIP.contains("Ctrl+G"));

    // Hover the caret line:col pill and verify rendered tooltip contains no hardcoded "(Ctrl+G)"
    let ctx = crate::test_support::make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let cfg = AppConfig::default();
    let buf = TextBuffer::from_str(BufferId(1), "a.rs", "hello\nworld\n");
    let carets = CaretSet::single(0);
    let run = |events: Vec<Event>| {
        crate::test_support::run_frame_ui(&ctx, crate::test_support::raw_input(events), |ui| {
            egui::Panel::bottom("sb_tooltip_reg").show(ui, |ui| {
                let _ = show_status_bar(
                    ui,
                    &StatusBarContext {
                        status_msg: "Ready",
                        active_buf: Some(&buf),
                        active_lang: Some(LanguageId::Rust),
                        active_image_info: None,
                        carets: Some(&carets),
                        git_branch: Some("main"),
                        git_ahead_behind: (0, 0),
                        git_network_in_flight: false,
                        git_busy_note: None,
                        modal_open: false,
                        indexing: false,
                        cfg: &cfg,
                        pal: &pal,
                    },
                );
            });
        })
        .0
    };
    let f0 = run(vec![]);
    let pos_pill = find_text_center(&f0.shapes, "1:1").expect("1:1 pill");
    let _ = run(vec![Event::PointerMoved(pos_pill)]);
    let f_hover = run(vec![Event::PointerMoved(pos_pill)]);
    let texts = collect_all_texts(&f_hover.shapes);
    assert!(
        !texts
            .iter()
            .any(|t| t.contains("Pull (Pull)") || t.contains("(Ctrl+G)")),
        "status bar tooltips must not contain stale Pull (Pull) or (Ctrl+G), saw {texts:?}"
    );
}

#[test]
fn status_bar_git_ahead_behind_badges_dispatch_and_disable_when_in_flight() {
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 400.0));
    let cfg = AppConfig::default();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, cfg.ui_font_size);

    let run = |ctx: &egui::Context,
               ahead_behind: (usize, usize),
               in_flight: bool,
               modal_open: bool,
               busy_note: Option<&str>,
               events: Vec<Event>|
     -> (StatusBarAction, egui::FullOutput) {
        let mut act = StatusBarAction::default();
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::Panel::bottom("sb_ab")
                    .exact_size(pal.m.status_bar_h)
                    .show(ui, |ui| {
                        act = show_status_bar(
                            ui,
                            &StatusBarContext {
                                status_msg: "Ready",
                                active_buf: None,
                                active_lang: None,
                                active_image_info: None,
                                carets: None,
                                git_branch: Some("main"),
                                git_ahead_behind: ahead_behind,
                                git_network_in_flight: in_flight,
                                git_busy_note: busy_note,
                                modal_open,
                                indexing: false,
                                cfg: &cfg,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        (act, out)
    };

    let click = |pos: Pos2| {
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
        ]
    };

    // (0, 0): neither numeric badge nor Unicode arrow glyph is rendered, and no Fetch appears.
    let ctx = crate::theme::test_egui_ctx();
    let (_, out0) = run(&ctx, (0, 0), false, false, None, vec![]);
    let texts0 = collect_all_texts(&out0.shapes);
    assert!(texts0.iter().any(|t| t == "Git: main"));
    assert!(!texts0.iter().any(|t| t.contains('↓') || t.contains('↑')));
    assert!(!texts0.iter().any(|t| t.contains("Fetch")));

    // (0, 4): only "4" rendered (vector PullDown icon supplies the single arrow — no duplicate glyph).
    let (_, out_b) = run(&ctx, (0, 4), false, false, None, vec![]);
    let texts_b = collect_all_texts(&out_b.shapes);
    assert!(texts_b.iter().any(|t| t == "4"), "saw {texts_b:?}");
    assert!(!texts_b.iter().any(|t| t.contains('↓') || t.contains('↑')));

    // (5, 0): only "5" rendered.
    let (_, out_a) = run(&ctx, (5, 0), false, false, None, vec![]);
    let texts_a = collect_all_texts(&out_a.shapes);
    assert!(texts_a.iter().any(|t| t == "5"), "saw {texts_a:?}");
    assert!(!texts_a.iter().any(|t| t.contains('↓') || t.contains('↑')));

    // (3, 2): both rendered in order Git: main -> 2 -> 3 (left to right), zero duplicate arrows, clickable.
    let (_, out_both) = run(&ctx, (3, 2), false, false, None, vec![]);
    let texts_both = collect_all_texts(&out_both.shapes);
    assert!(!texts_both
        .iter()
        .any(|t| t.contains('↓') || t.contains('↑')));
    let br_pos = find_text_center(&out_both.shapes, "Git: main").expect("Git: main");
    let behind_pos = find_text_center(&out_both.shapes, "2").expect("behind badge 2");
    let ahead_pos = find_text_center(&out_both.shapes, "3").expect("ahead badge 3");
    assert!(
        br_pos.x < behind_pos.x && behind_pos.x < ahead_pos.x,
        "Expected Git: main ({}) < 2 ({}) < 3 ({})",
        br_pos.x,
        behind_pos.x,
        ahead_pos.x
    );

    // Clicking 2 dispatches git_pull; clicking 3 dispatches git_push.
    let (act_pull, _) = run(&ctx, (3, 2), false, false, None, click(behind_pos));
    assert!(act_pull.git_pull && !act_pull.git_push);
    let (act_push, _) = run(&ctx, (3, 2), false, false, None, click(ahead_pos));
    assert!(act_push.git_push && !act_push.git_pull);

    // While modal_open is true, Pull/Push pills are disabled directly in the status bar widget.
    let _ = run(&ctx, (3, 2), false, true, None, vec![]);
    let (m_pull, _) = run(&ctx, (3, 2), false, true, None, click(behind_pos));
    assert!(!m_pull.git_pull);
    let (m_push, _) = run(&ctx, (3, 2), false, true, None, click(ahead_pos));
    assert!(!m_push.git_push);

    // While git_network_in_flight is true, clicking either badge is suppressed and tooltip notes busy (including cross-repo note).
    let _ = run(&ctx, (3, 2), true, false, None, vec![]);
    let (busy_pull, _) = run(&ctx, (3, 2), true, false, None, click(behind_pos));
    assert!(!busy_pull.git_pull);
    let (busy_push, _) = run(&ctx, (3, 2), true, false, None, click(ahead_pos));
    assert!(!busy_push.git_push);

    let ctx_tip = crate::theme::test_egui_ctx();
    let mut out_tip = None;
    for (step, ev) in [
        vec![Event::PointerMoved(Pos2::new(1.0, 1.0))],
        vec![Event::PointerMoved(ahead_pos)],
        vec![],
        vec![],
    ]
    .into_iter()
    .enumerate()
    {
        out_tip = Some(crate::test_support::discard_textures(ctx_tip.run_ui(
            RawInput {
                screen_rect: Some(screen),
                time: Some((step + 1) as f64),
                events: ev,
                ..Default::default()
            },
            |ui| {
                egui::Panel::bottom("sb_ab_tip")
                    .exact_size(pal.m.status_bar_h)
                    .show(ui, |ui| {
                        let _ = show_status_bar(
                            ui,
                            &StatusBarContext {
                                status_msg: "Ready",
                                active_buf: None,
                                active_lang: None,
                                active_image_info: None,
                                carets: None,
                                git_branch: Some("main"),
                                git_ahead_behind: (3, 2),
                                git_network_in_flight: true,
                                git_busy_note: Some(
                                    "Git network operation in progress (OtherRepo)",
                                ),
                                modal_open: false,
                                indexing: false,
                                cfg: &cfg,
                                pal: &pal,
                            },
                        );
                    });
            },
        )));
    }
    let tip_texts = collect_all_texts(&out_tip.unwrap().shapes);
    assert!(
        tip_texts
            .iter()
            .any(|t| t.contains("Push commits (3 ahead)")
                && t.contains("Git network operation in progress (OtherRepo)")),
        "Expected busy Push tooltip with repo label, saw {tip_texts:?}"
    );

    // Narrow viewports (760px, 800px, 1000px) with active buffer, long branch, large counts, and
    // multiline status error: left status text must stay single-line and strictly left of right-hand
    // pills (never overlapping `1:1`), and the branch pill must remain bounded.
    let buf = TextBuffer::from_str(BufferId(7), "main.rs", "fn main() {}\n");
    let carets = CaretSet::single(0);
    let long_branch = "feature/customer-onboarding/implement-enterprise-configuration-validation";
    let multiline_msg =
        "Fetch error: fatal: could not read from remote repository\nPlease check network access and repository URL https://example.com/very/long/path";
    for (w, expect_msg_visible) in [(760.0_f32, false), (800.0, false), (1000.0, true)] {
        let narrow_screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, 400.0));
        let ctx_n = crate::theme::test_egui_ctx();
        let out_n = crate::test_support::discard_textures(ctx_n.run_ui(
            RawInput {
                screen_rect: Some(narrow_screen),
                ..Default::default()
            },
            |ui| {
                egui::Panel::bottom("sb_narrow")
                    .frame(egui::Frame::NONE)
                    .exact_size(pal.m.status_bar_h)
                    .show(ui, |ui| {
                        let _ = show_status_bar(
                            ui,
                            &StatusBarContext {
                                status_msg: multiline_msg,
                                active_buf: Some(&buf),
                                active_lang: Some(LanguageId::Rust),
                                active_image_info: None,
                                carets: Some(&carets),
                                git_branch: Some(long_branch),
                                git_ahead_behind: (128, 64),
                                git_network_in_flight: false,
                                git_busy_note: None,
                                modal_open: false,
                                indexing: false,
                                cfg: &cfg,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        let caret_r = crate::test_support::find_text_rect(&out_n, "1:1")
            .unwrap_or_else(|| panic!("w={w}: missing 1:1 pill"));
        assert!(
            caret_r.min.x >= 0.0,
            "w={w}: 1:1 pill overflowed left viewport edge ({caret_r:?})"
        );
        let err_r = crate::test_support::find_text_rect(&out_n, "Fetch");
        if expect_msg_visible {
            let er = err_r.unwrap_or_else(|| panic!("w={w}: expected truncated Fetch error"));
            assert!(
                er.max.x < caret_r.min.x,
                "w={w}: left status message ({er:?}) collided with right controls ({caret_r:?})"
            );
            assert!(
                er.height() <= pal.m.status_bar_h,
                "w={w}: multiline status message must stay single-line (height={})",
                er.height()
            );
        } else if let Some(er) = err_r {
            assert!(
                er.max.x < caret_r.min.x,
                "w={w}: left status message ({er:?}) collided with right controls ({caret_r:?})"
            );
            assert!(
                er.height() <= pal.m.status_bar_h,
                "w={w}: multiline status message must stay single-line (height={})",
                er.height()
            );
        }
        assert!(
            crate::test_support::find_text_rect(&out_n, "Please check").is_none(),
            "w={w}: second line of multiline status error must be truncated away"
        );
        let git_r = crate::test_support::find_text_rect(&out_n, "Git:")
            .unwrap_or_else(|| panic!("w={w}: missing Git: pill"));
        assert!(
            git_r.width() <= (200.0 * pal.m.scale) + 4.0,
            "w={w}: long branch pill must be bounded, got {git_r:?}"
        );
    }

    // Keyboard Tab focus specifically reaches the footer Push (ahead) pill, paints an accent ring
    // around it, and Space activates `act.git_push`.
    fn has_accent_stroke_containing(shape: &egui::Shape, accent: Color32, pt: Pos2) -> bool {
        match shape {
            egui::Shape::Rect(rs) => {
                rs.stroke.color == accent && rs.stroke.width >= 0.9 && rs.rect.contains(pt)
            }
            egui::Shape::Vec(v) => v
                .iter()
                .any(|s| has_accent_stroke_containing(s, accent, pt)),
            _ => false,
        }
    }
    let ctx_kb = crate::theme::test_egui_ctx();
    let mut focused_push_pill = false;
    let mut activated_push_pill = false;
    for _ in 0..8 {
        let out_tab = crate::test_support::discard_textures(ctx_kb.run_ui(
            RawInput {
                screen_rect: Some(screen),
                focused: true,
                events: vec![Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                egui::Panel::bottom("sb_ab_kb")
                    .exact_size(pal.m.status_bar_h)
                    .show(ui, |ui| {
                        let _ = show_status_bar(
                            ui,
                            &StatusBarContext {
                                status_msg: "Ready",
                                active_buf: None,
                                active_lang: None,
                                active_image_info: None,
                                carets: None,
                                git_branch: Some("main"),
                                git_ahead_behind: (3, 2),
                                git_network_in_flight: false,
                                git_busy_note: None,
                                modal_open: false,
                                indexing: false,
                                cfg: &cfg,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        if out_tab
            .shapes
            .iter()
            .any(|cs| has_accent_stroke_containing(&cs.shape, pal.text_accent, ahead_pos))
        {
            focused_push_pill = true;
            let mut sp_act = StatusBarAction::default();
            let _ = crate::test_support::discard_textures(ctx_kb.run_ui(
                RawInput {
                    screen_rect: Some(screen),
                    focused: true,
                    events: vec![Event::Key {
                        key: egui::Key::Space,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| {
                    egui::Panel::bottom("sb_ab_kb")
                        .exact_size(pal.m.status_bar_h)
                        .show(ui, |ui| {
                            sp_act = show_status_bar(
                                ui,
                                &StatusBarContext {
                                    status_msg: "Ready",
                                    active_buf: None,
                                    active_lang: None,
                                    active_image_info: None,
                                    carets: None,
                                    git_branch: Some("main"),
                                    git_ahead_behind: (3, 2),
                                    git_network_in_flight: false,
                                    git_busy_note: None,
                                    modal_open: false,
                                    indexing: false,
                                    cfg: &cfg,
                                    pal: &pal,
                                },
                            );
                        });
                },
            ));
            activated_push_pill = sp_act.git_push;
            break;
        }
    }
    assert!(
        focused_push_pill,
        "Tabbing must place the accent focus ring specifically around the footer Push pill at {ahead_pos:?}"
    );
    assert!(
        activated_push_pill,
        "Pressing Space on the focused footer Push pill must trigger git_push"
    );
}
