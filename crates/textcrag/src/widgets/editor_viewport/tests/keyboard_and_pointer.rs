use super::*;
use crag_core::{BufferId, KeymapPreset};
use crag_syntax::analyze_document;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};

#[test]
fn editor_viewport_keyboard_editing_navigation_escape_and_readonly() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let mut buf = TextBuffer::from_str(
        BufferId(10),
        "edit.rs",
        "fn alpha_beta() {\n    let x = 1;\n    let y = 2;\n}\n",
    );
    let mut view = EditorViewState::default();
    let mut t = 1.0;

    let run_evs = |events: Vec<Event>,
                   buf: &mut TextBuffer,
                   view: &mut EditorViewState,
                   t: &mut f64|
     -> EditorViewportOutcome {
        *t += 0.1;
        let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
        let mut out = EditorViewportOutcome::default();
        let _ = crate::test_support::discard_textures(ctx.run_ui(raw(events, *t), |ui| {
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
                out = show_editor_viewport(ui, "kbd_vp", buf, view, &vp);
            });
        }));
        out
    };

    // Text insertion & control-only text ignored
    let o = run_evs(
        vec![Event::Text("\x01".into())],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(!o.edited);
    let o = run_evs(
        vec![Event::Text("// hi".into())],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o.edited);
    assert!(buf.text().starts_with("// hi"));

    // Enter, Tab, Shift+Tab, Backspace, Ctrl+Backspace, Delete, Ctrl+Delete
    let o = run_evs(
        vec![key_ev(Key::Enter, Modifiers::NONE)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o.edited);
    let o = run_evs(
        vec![key_ev(Key::Tab, Modifiers::NONE)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o.edited);
    let focused_after_tab = ctx.memory(egui::Memory::focused);
    let wants_kb_after_tab = ctx.egui_wants_keyboard_input();
    let o = run_evs(
        vec![key_ev(Key::Tab, Modifiers::SHIFT)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(
        o.edited,
        "Shift+Tab failed: focused_after_tab={focused_after_tab:?}, wants_kb_after_tab={wants_kb_after_tab}, buf={:?}",
        buf.text()
    );
    let o = run_evs(
        vec![key_ev(Key::Backspace, Modifiers::NONE)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o.edited);
    let word_mod = if cfg!(target_os = "macos") {
        Modifiers::ALT
    } else {
        Modifiers::CTRL
    };
    let o = run_evs(
        vec![key_ev(Key::Backspace, word_mod)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o.edited);
    let o = run_evs(
        vec![key_ev(Key::Delete, Modifiers::NONE)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o.edited);
    let o = run_evs(
        vec![key_ev(Key::Delete, word_mod)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o.edited);

    // Navigation keys with/without word-nav modifier & Shift
    for (k, m) in [
        (Key::ArrowRight, Modifiers::NONE),
        (Key::ArrowRight, word_mod),
        (Key::ArrowLeft, Modifiers::NONE),
        (Key::ArrowLeft, word_mod),
        (Key::ArrowDown, Modifiers::NONE),
        (Key::ArrowUp, Modifiers::NONE),
        (Key::End, Modifiers::NONE),
        (Key::Home, Modifiers::NONE),
        (Key::End, Modifiers::CTRL),
        (Key::Home, Modifiers::CTRL),
        (Key::PageDown, Modifiers::SHIFT),
        (Key::PageUp, Modifiers::SHIFT),
    ] {
        let o = run_evs(vec![key_ev(k, m)], &mut buf, &mut view, &mut t);
        assert!(o.caret_moved);
    }

    // Escape precedence chain: vcs_popup -> multi-caret -> find_bar
    view.active_vcs_popup_hunk = Some(99);
    view.carets = CaretSet::from_carets(vec![Caret::point(0), Caret::point(5)], 0, false);
    view.find_bar.open = true;

    run_evs(
        vec![key_ev(Key::Escape, Modifiers::NONE)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(view.active_vcs_popup_hunk.is_none());
    run_evs(
        vec![key_ev(Key::Escape, Modifiers::NONE)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(!view.carets.is_multi());
    run_evs(
        vec![key_ev(Key::Escape, Modifiers::NONE)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(!view.find_bar.open);

    // Read-only buffer blocks typing
    buf.read_only = true;
    let snap_before = buf.text();
    let o = run_evs(
        vec![Event::Text("nope".into())],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(!o.edited);
    assert_eq!(buf.text(), snap_before);
}

#[test]
fn editor_viewport_pointer_clicks_drags_rect_select_and_scroll() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let mut buf = TextBuffer::from_str(
        BufferId(11),
        "mouse.rs",
        "fn hello_world() {\n    let alpha = 10;\n    let beta = 20;\n    let gamma = 30;\n}\n",
    );
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let mut view = EditorViewState::default();
    let mut t = 1.0;

    let run_step = |events: Vec<Event>,
                    buf: &mut TextBuffer,
                    view: &mut EditorViewState,
                    t: &mut f64|
     -> (egui::FullOutput, EditorViewportOutcome) {
        *t += 0.05;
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
                out = show_editor_viewport(ui, "mouse_vp", buf, view, &vp);
            });
        }));
        (full, out)
    };

    let (f0, _) = run_step(vec![], &mut buf, &mut view, &mut t);
    let word_pos = find_text(&f0, "hello_world").expect("hello_world text");

    // Plain click
    let (_, o) = run_step(
        click_evs(word_pos, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o.clicked_focus);
    assert!(o.caret_moved);

    // Alt+Shift+Click -> adds second caret
    t += 0.6;
    let alpha_pos = find_text(&f0, "alpha").expect("alpha");
    let alt_shift = Modifiers {
        alt: true,
        shift: true,
        ..Modifiers::NONE
    };
    let (_, _) = run_step(
        click_evs(alpha_pos, PointerButton::Primary, alt_shift),
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(view.carets.is_multi());

    // Shift+Click -> extends selection
    t += 0.6;
    let (_, _) = run_step(
        click_evs(alpha_pos, PointerButton::Primary, Modifiers::SHIFT),
        &mut buf,
        &mut view,
        &mut t,
    );

    // Double-click selects word, Triple-click selects line
    t += 0.6;
    let (_, _) = run_step(
        click_evs(alpha_pos, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
        &mut t,
    );
    let (_, o_dbl) = run_step(
        click_evs(alpha_pos, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o_dbl.caret_moved);
    let (_, o_tri) = run_step(
        click_evs(alpha_pos, PointerButton::Primary, Modifiers::NONE),
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o_tri.caret_moved);

    // Normal drag selection
    t += 0.6;
    let beta_pos = find_text(&f0, "beta").expect("beta");
    let _ = run_step(
        vec![
            Event::PointerMoved(alpha_pos),
            Event::PointerButton {
                pos: alpha_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
        &mut buf,
        &mut view,
        &mut t,
    );
    let _ = run_step(
        vec![Event::PointerMoved(beta_pos)],
        &mut buf,
        &mut view,
        &mut t,
    );
    let _ = run_step(
        vec![Event::PointerButton {
            pos: beta_pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
        &mut buf,
        &mut view,
        &mut t,
    );

    // Alt+Drag rectangular selection
    t += 0.6;
    let gamma_pos = find_text(&f0, "gamma").expect("gamma");
    let _ = run_step(
        vec![
            Event::PointerMoved(alpha_pos),
            Event::PointerButton {
                pos: alpha_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::ALT,
            },
        ],
        &mut buf,
        &mut view,
        &mut t,
    );
    let _ = run_step(
        vec![Event::PointerMoved(gamma_pos)],
        &mut buf,
        &mut view,
        &mut t,
    );
    let _ = run_step(
        vec![Event::PointerButton {
            pos: gamma_pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::ALT,
        }],
        &mut buf,
        &mut view,
        &mut t,
    );

    // Mouse wheel vertical, Shift+wheel horizontal, and direct horizontal scroll
    let _ = run_step(
        vec![
            Event::PointerMoved(alpha_pos),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(-15.0, -40.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            },
        ],
        &mut buf,
        &mut view,
        &mut t,
    );
    let _ = run_step(
        vec![
            Event::PointerMoved(alpha_pos),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -25.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::SHIFT,
            },
        ],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(view.scroll_x > 0.0);
}

#[test]
fn editor_viewport_blocks_alt_and_ctrl_stray_text_but_preserves_altgr_and_plain_digits() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let mut buf = TextBuffer::from_str(BufferId(991), "test.txt", "abc");
    let mut view = EditorViewState::default();
    let mut t = 1.0_f64;

    let run_evs = |mods: Modifiers,
                   events: Vec<Event>,
                   buf: &mut TextBuffer,
                   view: &mut EditorViewState,
                   t: &mut f64|
     -> EditorViewportOutcome {
        *t += 0.2;
        let snap = analyze_document(LanguageId::PlainLog, &buf.text(), buf.version);
        let mut out = EditorViewportOutcome::default();
        let mut r = raw(events, *t);
        r.events
            .retain(|ev| !matches!(ev, Event::ModifiersChanged(_)));
        r.events.insert(0, Event::ModifiersChanged(mods));
        let _ = crate::test_support::discard_textures(ctx.run_ui(r, |ui| {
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
                out = show_editor_viewport(ui, "alt_guard_vp", buf, view, &vp);
            });
        }));
        out
    };

    // Unbound Alt+5 (non-macOS) and Ctrl+1 must NOT insert stray digits
    #[cfg(not(target_os = "macos"))]
    {
        let o_alt = run_evs(
            Modifiers::ALT,
            vec![key_ev(Key::Num5, Modifiers::ALT), Event::Text("5".into())],
            &mut buf,
            &mut view,
            &mut t,
        );
        assert!(!o_alt.edited);
        assert_eq!(buf.text(), "abc");
    }

    let o_ctrl = run_evs(
        Modifiers::CTRL,
        vec![key_ev(Key::Num1, Modifiers::CTRL), Event::Text("1".into())],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(!o_ctrl.edited);
    assert_eq!(buf.text(), "abc");

    // Windows/Linux AltGr (ctrl && alt) must still insert composed characters like '@'
    let altgr = Modifiers {
        ctrl: true,
        alt: true,
        ..Default::default()
    };
    let o_altgr = run_evs(
        altgr,
        vec![key_ev(Key::Q, altgr), Event::Text("@".into())],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o_altgr.edited);
    assert_eq!(buf.text(), "@abc");

    // Unmodified digits type normally
    let o_plain = run_evs(
        Modifiers::NONE,
        vec![
            key_ev(Key::Num1, Modifiers::NONE),
            Event::Text("1".into()),
            key_ev(Key::Num2, Modifiers::NONE),
            Event::Text("2".into()),
        ],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o_plain.edited);
    assert_eq!(buf.text(), "@12abc");
}

#[test]
fn regression_context_menu_uses_active_keymap_registry_shortcuts() {
    let ctx = crate::test_support::make_ctx();
    let mut cfg = AppConfig {
        keymap_preset: KeymapPreset::Standard,
        ..AppConfig::default()
    };
    cfg.custom_shortcuts
        .insert("FormatJson".into(), "Ctrl+Shift+J".into());
    let pal = test_pal(false);
    let keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut buf = TextBuffer::from_str(BufferId(910), "ctx.json", "{\"a\": 1}\n");
    let snap = analyze_document(LanguageId::Json, &buf.text(), buf.version);
    let mut view = EditorViewState::default();

    let run_vp = |events: Vec<Event>, t: f64, buf: &mut TextBuffer, view: &mut EditorViewState| {
        crate::test_support::discard_textures(ctx.run_ui(raw(events, t), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp = EditorViewportContext {
                    cfg: &cfg,
                    keymap: &keymap,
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
                let _ = show_editor_viewport(ui, "ctx_keymap_labels", buf, view, &vp);
            });
        }))
    };

    let _ = run_vp(vec![], 1.0, &mut buf, &mut view);
    let _ = run_vp(
        click_evs(
            Pos2::new(260.0, 60.0),
            PointerButton::Secondary,
            Modifiers::NONE,
        ),
        1.1,
        &mut buf,
        &mut view,
    );
    let out = run_vp(vec![], 1.2, &mut buf, &mut view);
    let mut texts = Vec::new();
    collect_texts(&out.shapes, &mut texts);
    assert!(
        texts.iter().any(|(t, _)| t.contains("Ctrl+Shift+J")),
        "context menu must display custom shortcut from active KeymapRegistry; texts={texts:?}"
    );
}

#[test]
fn regression_mouse_wheel_scroll_clamp_matches_frame_clamp_0_4() {
    let ctx = crate::test_support::make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let text: String = (0..120).map(|i| format!("line {i}\n")).collect();
    let mut buf = TextBuffer::from_str(BufferId(911), "wheel.rs", &text);
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let mut view = EditorViewState::default();

    let run_vp = |events: Vec<Event>, t: f64, buf: &mut TextBuffer, view: &mut EditorViewState| {
        let _ = crate::test_support::discard_textures(ctx.run_ui(raw(events, t), |ui| {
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
                let _ = show_editor_viewport(ui, "wheel_clamp", buf, view, &vp);
            });
        }));
    };

    run_vp(vec![], 1.0, &mut buf, &mut view);
    // Scroll massively past EOF using mouse wheel
    run_vp(
        vec![
            Event::PointerMoved(Pos2::new(300.0, 200.0)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -50_000.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            },
        ],
        1.1,
        &mut buf,
        &mut view,
    );
    let wheel_clamped = view.scroll_y;
    assert!(wheel_clamped > 0.0);

    // Setting scroll_y way past EOF on the next frame without wheel must clamp to the EXACT same limit
    view.scroll_y = 999_999.0;
    run_vp(vec![], 1.2, &mut buf, &mut view);
    assert!(
        (view.scroll_y - wheel_clamped).abs() < 1e-3,
        "wheel clamp ({wheel_clamped}) and frame clamp ({}) must match (0.4)",
        view.scroll_y
    );
}

#[test]
fn macos_editor_navigation_and_deletion_shortcuts() {
    use crate::widgets::editor_viewport::keyboard_and_menus::{
        handle_editor_keyboard_for_platform, EditorKeyboardCtx,
    };
    use crate::widgets::editor_viewport::layout::VisibleLines;

    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        smart_keys: false,
        ..AppConfig::default()
    };
    let mut buf = TextBuffer::from_str(
        BufferId(920),
        "mac_nav.rs",
        "alpha beta gamma\nsecond line here\nthird line",
    );
    let mut view = EditorViewState::default();
    let mut t = 1.0;

    let cmd = Modifiers {
        mac_cmd: true,
        command: true,
        ..Default::default()
    };
    let cmd_shift = Modifiers { shift: true, ..cmd };
    let opt = Modifiers {
        alt: true,
        ..Default::default()
    };
    let opt_shift = Modifiers { shift: true, ..opt };

    let mac_keymap = KeymapRegistry::from_preset_for_platform(
        KeymapPreset::Standard,
        true,
        &cfg.custom_shortcuts,
    );
    let run_mac =
        |events: Vec<Event>, buf: &mut TextBuffer, view: &mut EditorViewState, t: &mut f64| {
            *t += 0.1;
            let visible = VisibleLines::Unfolded(buf.rope.len_lines());
            let kctx = EditorKeyboardCtx {
                cfg: &cfg,
                keymap: &mac_keymap,
                viewport_h: 400.0,
                line_height: 20.0,
                visible_lines: &visible,
                wrap_layout: None,
                tab_width: 4,
                skip_escape: false,
            };
            let mut outcome = EditorViewportOutcome::default();
            let _ = crate::test_support::discard_textures(ctx.run_pass(raw(events, *t), |ctx| {
                handle_editor_keyboard_for_platform(ctx, &kctx, buf, view, &mut outcome, true);
            }));
            outcome
        };

    // Option+Right / Option+Left word navigation and Option+Shift+Right word selection
    run_mac(
        vec![key_ev(Key::ArrowRight, opt)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.carets.primary().head, 5); // end of "alpha"
    run_mac(
        vec![key_ev(Key::ArrowRight, opt_shift)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.carets.primary().range(), (5, 6)); // whitespace boundary before "beta"
    run_mac(
        vec![key_ev(Key::ArrowRight, opt_shift)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.carets.primary().range(), (5, 10)); // " beta"
    run_mac(
        vec![key_ev(Key::ArrowLeft, opt)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.carets.primary().head, 6); // start of "beta"

    // Cmd+Right / Cmd+Left line end / start, Cmd+Shift+Left select to line start
    run_mac(
        vec![key_ev(Key::ArrowRight, cmd)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.carets.primary().head, 16); // end of line 0
    run_mac(
        vec![key_ev(Key::ArrowLeft, cmd)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.carets.primary().head, 0);
    run_mac(
        vec![key_ev(Key::ArrowRight, cmd)],
        &mut buf,
        &mut view,
        &mut t,
    );
    run_mac(
        vec![key_ev(Key::ArrowLeft, cmd_shift)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.carets.primary().range(), (0, 16));

    // Cmd+Down / Cmd+Up doc end / start and Cmd+Shift+Down select to doc end
    run_mac(
        vec![key_ev(Key::ArrowDown, cmd)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.carets.primary().head, buf.len_chars());
    run_mac(vec![key_ev(Key::ArrowUp, cmd)], &mut buf, &mut view, &mut t);
    assert_eq!(view.carets.primary().head, 0);
    run_mac(
        vec![key_ev(Key::ArrowDown, cmd_shift)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert_eq!(view.carets.primary().range(), (0, buf.len_chars()));

    // Option+Backspace (word delete backward), Option+Delete (word delete forward), Cmd+Backspace (delete to line start)
    view.carets = CaretSet::single(16); // end of "alpha beta gamma"
    let o1 = run_mac(
        vec![key_ev(Key::Backspace, opt)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o1.edited);
    assert_eq!(buf.line_text_no_nl(0), "alpha beta ");

    view.carets = CaretSet::single(0);
    let o2 = run_mac(vec![key_ev(Key::Delete, opt)], &mut buf, &mut view, &mut t);
    assert!(o2.edited);
    assert_eq!(buf.line_text_no_nl(0), " beta ");

    // Move to end of line 1 ("second line here") and press Cmd+Backspace
    let line1_end = buf.rope.line_to_char(1) + buf.line_len_chars_no_nl(1);
    view.carets = CaretSet::single(line1_end);
    let o3 = run_mac(
        vec![key_ev(Key::Backspace, cmd)],
        &mut buf,
        &mut view,
        &mut t,
    );
    assert!(o3.edited);
    assert_eq!(buf.line_text_no_nl(1), "");
    assert_eq!(buf.line_text_no_nl(0), " beta ");

    // Under ClassicIdeMacOS (where Cmd+Backspace is bound to ActionId::DeleteLine),
    // handle_editor_keyboard_for_platform must not also run delete_to_line_start.
    let classic_cfg = AppConfig {
        keymap_preset: KeymapPreset::ClassicIdeMacOS,
        ..AppConfig::default()
    };
    let classic_keymap = KeymapRegistry::from_preset_for_platform(
        KeymapPreset::ClassicIdeMacOS,
        true,
        &classic_cfg.custom_shortcuts,
    );
    let mut classic_buf = TextBuffer::from_str(BufferId(921), "c.rs", "first line\nsecond");
    let mut classic_view = EditorViewState {
        carets: CaretSet::single(5),
        ..EditorViewState::default()
    };
    t += 0.1;
    let visible = VisibleLines::Unfolded(classic_buf.rope.len_lines());
    let kctx = EditorKeyboardCtx {
        cfg: &classic_cfg,
        keymap: &classic_keymap,
        viewport_h: 400.0,
        line_height: 20.0,
        visible_lines: &visible,
        wrap_layout: None,
        tab_width: 4,
        skip_escape: false,
    };
    let mut o4 = EditorViewportOutcome::default();
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Backspace, cmd)], t),
        |ctx| {
            handle_editor_keyboard_for_platform(
                ctx,
                &kctx,
                &mut classic_buf,
                &mut classic_view,
                &mut o4,
                true,
            );
        },
    ));
    assert!(!o4.edited);
    assert_eq!(classic_buf.text(), "first line\nsecond");

    // Under Standard macOS with a custom Cmd+Backspace override, handle_editor_keyboard_for_platform
    // must likewise defer to the threaded KeymapRegistry instead of running delete_to_line_start.
    let mut custom_cfg = AppConfig {
        keymap_preset: KeymapPreset::Standard,
        ..AppConfig::default()
    };
    custom_cfg
        .custom_shortcuts
        .insert("DeleteLine".into(), "Cmd+Backspace".into());
    let custom_keymap = KeymapRegistry::from_preset_for_platform(
        KeymapPreset::Standard,
        true,
        &custom_cfg.custom_shortcuts,
    );
    let mut custom_buf = TextBuffer::from_str(BufferId(922), "u.rs", "first line\nsecond");
    let mut custom_view = EditorViewState {
        carets: CaretSet::single(5),
        ..EditorViewState::default()
    };
    t += 0.1;
    let visible_custom = VisibleLines::Unfolded(custom_buf.rope.len_lines());
    let custom_kctx = EditorKeyboardCtx {
        cfg: &custom_cfg,
        keymap: &custom_keymap,
        viewport_h: 400.0,
        line_height: 20.0,
        visible_lines: &visible_custom,
        wrap_layout: None,
        tab_width: 4,
        skip_escape: false,
    };
    let mut o5 = EditorViewportOutcome::default();
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Backspace, cmd)], t),
        |ctx| {
            handle_editor_keyboard_for_platform(
                ctx,
                &custom_kctx,
                &mut custom_buf,
                &mut custom_view,
                &mut o5,
                true,
            );
        },
    ));
    assert!(!o5.edited);
    assert_eq!(custom_buf.text(), "first line\nsecond");
}

#[test]
fn regression_right_gutter_scrollbar_matches_max_scroll_y_without_snap_back() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let snap = SyntaxSnapshot::empty(LanguageId::Rust, 0, 100);

    let run_vp = |events: Vec<Event>,
                  t: f64,
                  buf: &mut TextBuffer,
                  view: &mut EditorViewState|
     -> EditorViewportOutcome {
        let mut out = EditorViewportOutcome::default();
        let _ = crate::test_support::discard_textures(ctx.run_ui(raw(events, t), |ui| {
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
                out = show_editor_viewport(ui, "sb_parity", buf, view, &vp);
            });
        }));
        out
    };

    // 1. Long file (100 lines) scrolled to EOF: clicking the bottom of the right-gutter scrollbar
    //    must keep scroll_y at max_scroll_y instead of snapping upward by 0.6 * viewport_h.
    let long_text = (0..100).map(|i| format!("line_{i}\n")).collect::<String>();
    let mut long_buf = TextBuffer::from_str(BufferId(930), "long.txt", &long_text);
    let mut long_view = EditorViewState::default();
    let o0 = run_vp(vec![], 1.0, &mut long_buf, &mut long_view);
    assert!(o0.max_scroll_y > 1000.0);
    long_view.scroll_y = o0.max_scroll_y;
    let _ = run_vp(vec![], 1.1, &mut long_buf, &mut long_view);
    let sb_bottom = Pos2::new(1192.0, 785.0);
    let _ = run_vp(
        crate::test_support::click_at(sb_bottom),
        1.2,
        &mut long_buf,
        &mut long_view,
    );
    assert!(
        (long_view.scroll_y - o0.max_scroll_y).abs() < 1.0,
        "clicking scrollbar bottom at EOF must not snap upward: scroll_y={} vs max_scroll_y={}",
        long_view.scroll_y,
        o0.max_scroll_y
    );

    // 2. Short file (25 lines in ~780px viewport: 0.4 * vh < content <= vh) scrolled to max_scroll_y:
    //    clicking the scrollbar bottom must NOT snap back to 0..1px.
    let short_text = (0..25).map(|i| format!("short_{i}\n")).collect::<String>();
    let mut short_buf = TextBuffer::from_str(BufferId(931), "short.txt", &short_text);
    let mut short_view = EditorViewState::default();
    let os0 = run_vp(vec![], 1.3, &mut short_buf, &mut short_view);
    assert!(
        os0.max_scroll_y > 50.0,
        "expected scrollable short file with scroll-past-end, got max_scroll_y={}",
        os0.max_scroll_y
    );
    short_view.scroll_y = os0.max_scroll_y;
    let _ = run_vp(vec![], 1.4, &mut short_buf, &mut short_view);
    let _ = run_vp(
        crate::test_support::click_at(sb_bottom),
        1.5,
        &mut short_buf,
        &mut short_view,
    );
    assert!(
        (short_view.scroll_y - os0.max_scroll_y).abs() < 1.0,
        "clicking scrollbar bottom on short scrollable file must not snap back: scroll_y={} vs max_scroll_y={}",
        short_view.scroll_y,
        os0.max_scroll_y
    );
}

#[test]
fn ensure_caret_visible_in_view_does_not_oscillate_in_short_viewport() {
    let text = (0..10).map(|i| format!("line_{i}\n")).collect::<String>();
    let buf = TextBuffer::from_str(BufferId(941), "short_vp.txt", &text);
    let mut view = EditorViewState::default();
    let line5 = buf.line_col_to_char(5, 0);
    view.carets.as_mut_slice()[0].head = line5;
    view.carets.as_mut_slice()[0].anchor = line5;

    let vis = VisibleLines::Unfolded(buf.len_lines());
    let line_height = 18.0;
    let short_vh = 1.5 * line_height; // 27px < 2 * margin previously (36px)

    view.ensure_caret_visible_in_view(&buf, &vis, short_vh, line_height);
    let s1 = view.scroll_y;
    view.ensure_caret_visible_in_view(&buf, &vis, short_vh, line_height);
    let s2 = view.scroll_y;
    assert!(
        (s2 - s1).abs() < 0.01,
        "ensure_caret_visible_in_view must not oscillate in a short viewport: s1={s1}, s2={s2}"
    );
}

#[test]
fn context_menu_git_submenu_shows_history_only_when_allowed() {
    let ctx = crate::test_support::make_ctx();
    let cfg = AppConfig::default();
    let pal = test_pal(false);
    let keymap = test_keymap();
    let mut buf = TextBuffer::from_str(BufferId(942), "hist.rs", "fn main() {}\n");
    let snap = analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    let mut view = EditorViewState::default();

    let run_vp = |events: Vec<Event>,
                  t: f64,
                  can_show_git_history: bool,
                  buf: &mut TextBuffer,
                  view: &mut EditorViewState| {
        let mut outcome = EditorViewportOutcome::default();
        let out = crate::test_support::discard_textures(ctx.run_ui(raw(events, t), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let vp = EditorViewportContext {
                    cfg: &cfg,
                    keymap,
                    pal: &pal,
                    snap: &snap,
                    gutter_hunks: &[],
                    blame_lines: &[],
                    diff_overlay: None,
                    can_show_git_history,
                    is_focused: true,
                    allow_input: true,
                    compact_embed: false,
                };
                outcome = show_editor_viewport(ui, "ctx_git_history", buf, view, &vp);
            });
        }));
        (out, outcome)
    };

    // When can_show_git_history == true: right click -> hover `Git` -> click `Show History`
    let _ = run_vp(vec![], 1.0, true, &mut buf, &mut view);
    let _ = run_vp(
        click_evs(
            Pos2::new(260.0, 60.0),
            PointerButton::Secondary,
            Modifiers::NONE,
        ),
        1.1,
        true,
        &mut buf,
        &mut view,
    );
    let (out_menu, _) = run_vp(vec![], 1.2, true, &mut buf, &mut view);
    let mut texts = Vec::new();
    collect_texts(&out_menu.shapes, &mut texts);
    let git_pos = crate::test_support::find_exact_pos(&out_menu, "Git")
        .expect("Editor context menu should have Git submenu");
    let (out_sub1, _) = run_vp(
        vec![Event::PointerMoved(git_pos)],
        1.3,
        true,
        &mut buf,
        &mut view,
    );
    let out_sub = if crate::test_support::find_text_pos(&out_sub1, "Show History").is_some() {
        out_sub1
    } else {
        run_vp(vec![], 1.35, true, &mut buf, &mut view).0
    };
    let hist_pos = crate::test_support::find_text_pos(&out_sub, "Show History")
        .expect("Git submenu should include Show History when can_show_git_history is true");
    let (_, click_out) = run_vp(
        click_evs(hist_pos, PointerButton::Primary, Modifiers::NONE),
        1.4,
        true,
        &mut buf,
        &mut view,
    );
    assert!(
        click_out
            .dispatched_actions
            .contains(&ActionId::GitShowHistory),
        "Clicking Show History in editor context menu must dispatch ActionId::GitShowHistory"
    );

    // When can_show_git_history == false: opening Git submenu hides Show History.
    let _ = run_vp(vec![], 2.0, false, &mut buf, &mut view);
    let _ = run_vp(
        click_evs(
            Pos2::new(260.0, 60.0),
            PointerButton::Secondary,
            Modifiers::NONE,
        ),
        2.1,
        false,
        &mut buf,
        &mut view,
    );
    let (out_menu2, _) = run_vp(vec![], 2.2, false, &mut buf, &mut view);
    if let Some(git_pos2) = crate::test_support::find_exact_pos(&out_menu2, "Git") {
        let (out_sub2a, _) = run_vp(
            vec![Event::PointerMoved(git_pos2)],
            2.3,
            false,
            &mut buf,
            &mut view,
        );
        let out_sub2 = if crate::test_support::find_text_pos(&out_sub2a, "Blame").is_some() {
            out_sub2a
        } else {
            run_vp(vec![], 2.35, false, &mut buf, &mut view).0
        };
        assert!(
            crate::test_support::find_text_pos(&out_sub2, "Show History").is_none(),
            "Show History must be hidden when can_show_git_history is false"
        );
    }
}
