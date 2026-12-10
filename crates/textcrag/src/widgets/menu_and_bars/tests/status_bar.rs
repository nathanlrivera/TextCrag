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
        let out = ctx.run(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("status")
                    .exact_height(pal.m.status_bar_h)
                    .show(ctx, |ui| {
                        act = show_status_bar(
                            ui,
                            &StatusBarContext {
                                status_msg: "Ready",
                                active_buf: b,
                                active_lang: b.map(|_| LanguageId::Rust),
                                active_image_info: None,
                                carets: cs,
                                git_branch: branch,
                                indexing,
                                cfg: c,
                                pal: &pal,
                            },
                        );
                    });
            },
        );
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
        crate::test_support::run_frame(&ctx, crate::test_support::raw_input(events), |ctx| {
            egui::TopBottomPanel::bottom("sb_tooltip_reg").show(ctx, |ui| {
                let _ = show_status_bar(
                    ui,
                    &StatusBarContext {
                        status_msg: "Ready",
                        active_buf: Some(&buf),
                        active_lang: Some(LanguageId::Rust),
                        active_image_info: None,
                        carets: Some(&carets),
                        git_branch: Some("main"),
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
