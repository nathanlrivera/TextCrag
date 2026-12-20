use super::*;
use crag_core::KeymapPreset;
use egui::{Pos2, RawInput, Rect, Vec2};

fn run_frame(ctx: &egui::Context, modifiers: egui::Modifiers, mut events: Vec<Event>) {
    events.insert(0, Event::ModifiersChanged(modifiers));
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
        events,
        ..Default::default()
    };
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw, |_| {}));
}

fn key_event(key: Key, pressed: bool, modifiers: egui::Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

#[test]
fn egui_to_chord_maps_every_supported_key_and_modifiers() {
    let pairs: &[(Key, KeyCode)] = &[
        (Key::A, KeyCode::A),
        (Key::B, KeyCode::B),
        (Key::C, KeyCode::C),
        (Key::D, KeyCode::D),
        (Key::E, KeyCode::E),
        (Key::F, KeyCode::F),
        (Key::G, KeyCode::G),
        (Key::H, KeyCode::H),
        (Key::I, KeyCode::I),
        (Key::J, KeyCode::J),
        (Key::K, KeyCode::K),
        (Key::L, KeyCode::L),
        (Key::M, KeyCode::M),
        (Key::N, KeyCode::N),
        (Key::O, KeyCode::O),
        (Key::P, KeyCode::P),
        (Key::Q, KeyCode::Q),
        (Key::R, KeyCode::R),
        (Key::S, KeyCode::S),
        (Key::T, KeyCode::T),
        (Key::U, KeyCode::U),
        (Key::V, KeyCode::V),
        (Key::W, KeyCode::W),
        (Key::X, KeyCode::X),
        (Key::Y, KeyCode::Y),
        (Key::Z, KeyCode::Z),
        (Key::Num0, KeyCode::Num0),
        (Key::Num1, KeyCode::Num1),
        (Key::Num2, KeyCode::Num2),
        (Key::Num3, KeyCode::Num3),
        (Key::Num4, KeyCode::Num4),
        (Key::Num5, KeyCode::Num5),
        (Key::Num6, KeyCode::Num6),
        (Key::Num7, KeyCode::Num7),
        (Key::Num8, KeyCode::Num8),
        (Key::Num9, KeyCode::Num9),
        (Key::F1, KeyCode::F1),
        (Key::F2, KeyCode::F2),
        (Key::F3, KeyCode::F3),
        (Key::F4, KeyCode::F4),
        (Key::F5, KeyCode::F5),
        (Key::F6, KeyCode::F6),
        (Key::F7, KeyCode::F7),
        (Key::F8, KeyCode::F8),
        (Key::F9, KeyCode::F9),
        (Key::F10, KeyCode::F10),
        (Key::F11, KeyCode::F11),
        (Key::F12, KeyCode::F12),
        (Key::ArrowUp, KeyCode::Up),
        (Key::ArrowDown, KeyCode::Down),
        (Key::ArrowLeft, KeyCode::Left),
        (Key::ArrowRight, KeyCode::Right),
        (Key::Home, KeyCode::Home),
        (Key::End, KeyCode::End),
        (Key::PageUp, KeyCode::PageUp),
        (Key::PageDown, KeyCode::PageDown),
        (Key::Enter, KeyCode::Enter),
        (Key::Escape, KeyCode::Escape),
        (Key::Tab, KeyCode::Tab),
        (Key::Backspace, KeyCode::Backspace),
        (Key::Delete, KeyCode::Delete),
        (Key::Insert, KeyCode::Insert),
        (Key::Space, KeyCode::Space),
        (Key::Slash, KeyCode::Slash),
        (Key::Backtick, KeyCode::Backtick),
        (Key::OpenBracket, KeyCode::OpenBracket),
        (Key::CloseBracket, KeyCode::CloseBracket),
        (Key::Period, KeyCode::Period),
        (Key::Comma, KeyCode::Comma),
        (Key::Quote, KeyCode::Quote),
        (Key::Plus, KeyCode::Plus),
        (Key::Equals, KeyCode::Plus),
        (Key::Minus, KeyCode::Minus),
    ];

    let all_mods = egui::Modifiers {
        alt: true,
        ctrl: true,
        shift: true,
        mac_cmd: true,
        command: true,
    };
    for &(ek, kc) in pairs {
        let chord = egui_to_chord(ek, all_mods).expect("key should map");
        assert_eq!(chord.key, kc);
        assert!(chord.mods.ctrl && chord.mods.alt && chord.mods.shift && chord.mods.cmd);
    }

    // Unmapped key returns None
    assert!(egui_to_chord(Key::Semicolon, egui::Modifiers::NONE).is_none());
}

#[test]
fn collect_triggered_actions_respects_text_focus_and_keymap() {
    let ctx = crate::theme::test_egui_ctx();
    let keymap =
        KeymapRegistry::from_preset(KeymapPreset::default(), &std::collections::HashMap::new());
    let primary = if cfg!(target_os = "macos") {
        egui::Modifiers {
            mac_cmd: true,
            command: true,
            ..Default::default()
        }
    } else {
        egui::Modifiers::CTRL
    };

    // When text input is NOT focused: Ctrl/Cmd+C, Ctrl/Cmd+S trigger
    run_frame(
        &ctx,
        primary,
        vec![
            key_event(Key::C, true, primary),
            key_event(Key::S, true, primary),
            key_event(Key::S, false, primary),    // release ignored
            key_event(Key::Comma, true, primary), // unmapped/settings
        ],
    );
    let acts = collect_triggered_actions(&ctx, &keymap, false);
    assert!(acts.contains(&ActionId::Copy));
    assert!(acts.contains(&ActionId::Save));

    // Primary+Shift+S -> SaveAs, Primary+Alt+Shift+S -> SaveAll
    let primary_shift = egui::Modifiers {
        shift: true,
        ..primary
    };
    run_frame(
        &ctx,
        primary_shift,
        vec![key_event(Key::S, true, primary_shift)],
    );
    assert!(collect_triggered_actions(&ctx, &keymap, false).contains(&ActionId::SaveAs));

    let primary_alt_shift = egui::Modifiers {
        alt: true,
        shift: true,
        ..primary
    };
    run_frame(
        &ctx,
        primary_alt_shift,
        vec![key_event(Key::S, true, primary_alt_shift)],
    );
    assert!(collect_triggered_actions(&ctx, &keymap, false).contains(&ActionId::SaveAll));

    // When text input IS focused: plain keys & Primary+C/V/X/A/Z are skipped, but Primary+S still fires
    run_frame(
        &ctx,
        primary,
        vec![
            key_event(Key::C, true, primary),
            key_event(Key::V, true, primary),
            key_event(Key::X, true, primary),
            key_event(Key::A, true, primary),
            key_event(Key::Z, true, primary),
            key_event(Key::F3, true, egui::Modifiers::NONE),
            key_event(Key::S, true, primary),
        ],
    );
    let acts_focused = collect_triggered_actions(&ctx, &keymap, true);
    assert!(!acts_focused.contains(&ActionId::Copy));
    assert!(!acts_focused.contains(&ActionId::Undo));
    assert!(acts_focused.contains(&ActionId::Save));
}

#[test]
fn alt_tool_window_shortcuts_consume_text_without_blocking_plain_digits() {
    let ctx = crate::theme::test_egui_ctx();
    let keymap = KeymapRegistry::from_preset_for_platform(
        KeymapPreset::Standard,
        false,
        &std::collections::HashMap::new(),
    );

    // Simulate Windows winit/egui-winit delivering both Key(Num1, ALT) and Text("1")
    run_frame(
        &ctx,
        egui::Modifiers::ALT,
        vec![
            key_event(Key::Num1, true, egui::Modifiers::ALT),
            Event::Text("1".into()),
        ],
    );
    let acts1 = collect_triggered_actions_in_context(&ctx, &keymap, KeyContext::Editor, false);
    assert_eq!(acts1, vec![ActionId::ToggleProjectPanel]);
    assert!(
        ctx.input(|i| !i.events.iter().any(|ev| matches!(ev, Event::Text(_)))),
        "Alt+1 shortcut must strip accompanying Event::Text(\"1\")"
    );

    // Same for Alt+2 -> ToggleCommitPanel
    run_frame(
        &ctx,
        egui::Modifiers::ALT,
        vec![
            key_event(Key::Num2, true, egui::Modifiers::ALT),
            Event::Text("2".into()),
        ],
    );
    let acts2 = collect_triggered_actions_in_context(&ctx, &keymap, KeyContext::Editor, false);
    assert_eq!(acts2, vec![ActionId::ToggleCommitPanel]);
    assert!(
        ctx.input(|i| !i.events.iter().any(|ev| matches!(ev, Event::Text(_)))),
        "Alt+2 shortcut must strip accompanying Event::Text(\"2\")"
    );

    // Plain unmodified digits must NOT trigger shortcuts and must keep Event::Text intact
    run_frame(
        &ctx,
        egui::Modifiers::NONE,
        vec![
            key_event(Key::Num1, true, egui::Modifiers::NONE),
            Event::Text("1".into()),
            key_event(Key::Num2, true, egui::Modifiers::NONE),
            Event::Text("2".into()),
        ],
    );
    let plain_acts = collect_triggered_actions_in_context(&ctx, &keymap, KeyContext::Editor, false);
    assert!(plain_acts.is_empty());
    let remaining_text: String = ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|ev| match ev {
                Event::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    });
    assert_eq!(remaining_text, "12");
}

#[test]
fn egui_clipboard_events_dispatch_copy_cut_paste() {
    let ctx = egui::Context::default();
    let keymap = KeymapRegistry::from_preset(
        KeymapPreset::ClassicIdeWindowsLinux,
        &std::collections::HashMap::new(),
    );

    // Event::Copy, Event::Cut, Event::Paste dispatch editor actions when not in a TextEdit
    run_frame(&ctx, egui::Modifiers::NONE, vec![Event::Copy]);
    assert_eq!(
        collect_triggered_actions_in_context(&ctx, &keymap, KeyContext::Editor, false),
        vec![ActionId::Copy]
    );

    run_frame(&ctx, egui::Modifiers::NONE, vec![Event::Cut]);
    assert_eq!(
        collect_triggered_actions_in_context(&ctx, &keymap, KeyContext::Editor, false),
        vec![ActionId::Cut]
    );

    run_frame(
        &ctx,
        egui::Modifiers::NONE,
        vec![Event::Paste("hello".into())],
    );
    assert_eq!(
        collect_triggered_actions_in_context(&ctx, &keymap, KeyContext::Editor, false),
        vec![ActionId::Paste]
    );

    // Deduplicates if both Event::Key(Ctrl+V) and Event::Paste arrive in the same frame
    run_frame(
        &ctx,
        egui::Modifiers::CTRL,
        vec![
            key_event(Key::V, true, egui::Modifiers::CTRL),
            Event::Paste("hello".into()),
        ],
    );
    assert_eq!(
        collect_triggered_actions_in_context(&ctx, &keymap, KeyContext::Editor, false),
        vec![ActionId::Paste]
    );

    // Must NOT hijack clipboard events while a TextEdit box has focus
    run_frame(
        &ctx,
        egui::Modifiers::NONE,
        vec![Event::Copy, Event::Cut, Event::Paste("modal".into())],
    );
    assert!(
        collect_triggered_actions_in_context(&ctx, &keymap, KeyContext::Editor, true).is_empty()
    );
}

#[test]
fn text_edit_exempts_macos_cmd_clipboard_undo_and_redo_shortcuts() {
    let ctx = crate::theme::test_egui_ctx();

    let cmd = egui::Modifiers {
        mac_cmd: true,
        command: true,
        ..Default::default()
    };
    let cmd_shift = egui::Modifiers {
        mac_cmd: true,
        command: true,
        shift: true,
        ..Default::default()
    };
    let ctrl_shift = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..Default::default()
    };

    // macOS preset: Cmd+C/V/X/A/Z/Y and Cmd+Shift+Z must NOT be hijacked from a focused TextEdit,
    // while Cmd+S (Save) still dispatches.
    let mac_keymap = KeymapRegistry::from_preset(
        KeymapPreset::ClassicIdeMacOS,
        &std::collections::HashMap::new(),
    );
    run_frame(
        &ctx,
        cmd,
        vec![
            key_event(Key::C, true, cmd),
            key_event(Key::V, true, cmd),
            key_event(Key::X, true, cmd),
            key_event(Key::A, true, cmd),
            key_event(Key::Z, true, cmd),
            key_event(Key::Y, true, cmd),
            key_event(Key::Z, true, cmd_shift),
            key_event(Key::S, true, cmd),
        ],
    );
    let mac_acts = collect_triggered_actions(&ctx, &mac_keymap, true);
    assert_eq!(
        mac_acts,
        vec![ActionId::Save],
        "macOS Cmd+C/V/X/A/Z/Y and Cmd+Shift+Z must remain exempt in focused TextEdit"
    );

    // Standard preset (Ctrl+Y and Ctrl+Shift+Z on Win/Linux; Cmd+Y and Cmd+Shift+Z on macOS):
    // neither should hijack a focused TextEdit.
    let std_win_keymap = KeymapRegistry::from_preset_for_platform(
        KeymapPreset::Standard,
        false,
        &std::collections::HashMap::new(),
    );
    run_frame(
        &ctx,
        egui::Modifiers::CTRL,
        vec![
            key_event(Key::Y, true, egui::Modifiers::CTRL),
            key_event(Key::Z, true, ctrl_shift),
            key_event(Key::S, true, egui::Modifiers::CTRL),
        ],
    );
    let std_acts = collect_triggered_actions(&ctx, &std_win_keymap, true);
    assert_eq!(
        std_acts,
        vec![ActionId::Save],
        "Ctrl+Y and Ctrl+Shift+Z redo must remain exempt in focused TextEdit"
    );

    let std_mac_keymap = KeymapRegistry::from_preset_for_platform(
        KeymapPreset::Standard,
        true,
        &std::collections::HashMap::new(),
    );
    run_frame(
        &ctx,
        cmd,
        vec![
            key_event(Key::Y, true, cmd),
            key_event(Key::Z, true, cmd_shift),
            key_event(Key::S, true, cmd),
        ],
    );
    assert_eq!(
        collect_triggered_actions(&ctx, &std_mac_keymap, true),
        vec![ActionId::Save],
        "macOS Standard Cmd+Y and Cmd+Shift+Z redo must remain exempt in focused TextEdit"
    );

    // Classic Windows/Linux preset: Ctrl+Shift+Z Redo must also remain exempt in focused TextEdit.
    let classic_keymap = KeymapRegistry::from_preset(
        KeymapPreset::ClassicIdeWindowsLinux,
        &std::collections::HashMap::new(),
    );
    run_frame(&ctx, ctrl_shift, vec![key_event(Key::Z, true, ctrl_shift)]);
    assert!(
        collect_triggered_actions(&ctx, &classic_keymap, true).is_empty(),
        "Ctrl+Shift+Z must not hijack focused TextEdit in Classic Windows/Linux keymap"
    );

    // Pure chord predicate sanity: non-exempt modified chords (e.g. Ctrl+S, Cmd+S, Ctrl+Shift+S)
    assert!(is_text_edit_exempt_chord(
        egui_to_chord(Key::Z, cmd_shift).unwrap()
    ));
    assert!(is_text_edit_exempt_chord(
        egui_to_chord(Key::Y, egui::Modifiers::CTRL).unwrap()
    ));
    assert!(!is_text_edit_exempt_chord(
        egui_to_chord(Key::S, cmd).unwrap()
    ));
    assert!(!is_text_edit_exempt_chord(
        egui_to_chord(Key::S, ctrl_shift).unwrap()
    ));
}

#[test]
fn word_nav_and_delete_chords_are_exempt_in_focused_text_edit() {
    let mac_cmd = egui::Modifiers {
        mac_cmd: true,
        command: true,
        ..Default::default()
    };
    let ctrl_shift = egui::Modifiers {
        ctrl: true,
        shift: true,
        ..Default::default()
    };

    for (k, m) in [
        (Key::ArrowLeft, egui::Modifiers::CTRL),
        (Key::ArrowRight, ctrl_shift),
        (Key::Backspace, egui::Modifiers::CTRL),
        (Key::Delete, egui::Modifiers::CTRL),
        (Key::ArrowLeft, mac_cmd),
        (Key::Backspace, mac_cmd),
    ] {
        assert!(
            is_text_edit_exempt_chord(egui_to_chord(k, m).unwrap()),
            "expected {k:?} with {m:?} to be exempt in focused TextEdit"
        );
    }

    if cfg!(target_os = "macos") {
        assert!(is_text_edit_exempt_chord(
            egui_to_chord(Key::ArrowLeft, egui::Modifiers::ALT).unwrap()
        ));
        assert!(is_text_edit_exempt_chord(
            egui_to_chord(Key::Backspace, egui::Modifiers::ALT).unwrap()
        ));
    }
}

#[test]
fn normalize_winit_ctrl_shift_v_with_paste_rewrites_to_key_and_dispatches_preview() {
    let ctrl_shift = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..Default::default()
    };
    let mut raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
        events: vec![Event::Paste("hello".into())],
        ..Default::default()
    };
    let mut seen = false;
    normalize_winit_clipboard_chords(&mut raw, ctrl_shift, &mut seen);

    assert!(seen, "rewritten Ctrl+Shift+V paste must record keydown");
    assert!(
        !raw.events.iter().any(|ev| matches!(ev, Event::Paste(_))),
        "Event::Paste must not survive Ctrl+Shift+V normalization"
    );
    assert_eq!(
        raw.events,
        vec![Event::Key {
            key: Key::V,
            physical_key: Some(Key::V),
            pressed: true,
            repeat: false,
            modifiers: ctrl_shift,
        }]
    );

    // Dispatch through egui + keymap -> ToggleMarkdownPreview (never Paste)
    let ctx = crate::theme::test_egui_ctx();
    let keymap = KeymapRegistry::from_preset_for_platform(
        KeymapPreset::Standard,
        false,
        &std::collections::HashMap::new(),
    );
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw, |_| {}));
    let acts = collect_triggered_actions_in_context(&ctx, &keymap, KeyContext::Editor, false);
    assert_eq!(acts, vec![ActionId::ToggleMarkdownPreview]);

    // Subsequent Key::V release must NOT synthesize a duplicate key-down
    let mut release_raw = RawInput {
        events: vec![key_event(Key::V, false, ctrl_shift)],
        ..Default::default()
    };
    normalize_winit_clipboard_chords(&mut release_raw, ctrl_shift, &mut seen);
    assert!(!seen, "release must clear shifted_v_keydown_seen");
    assert_eq!(
        release_raw.events,
        vec![key_event(Key::V, false, ctrl_shift)]
    );
}

#[test]
fn normalize_winit_ctrl_shift_v_empty_clipboard_synthesizes_press_on_release_without_double_fire() {
    let ctrl_shift = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..Default::default()
    };
    let mut seen = false;

    // Frame 1: egui-winit drops key-down completely when clipboard is empty/image
    let mut down_raw = RawInput {
        events: vec![],
        ..Default::default()
    };
    normalize_winit_clipboard_chords(&mut down_raw, ctrl_shift, &mut seen);
    assert!(!seen);
    assert!(down_raw.events.is_empty());

    // Frame 2: only release arrives -> must inject pressed: true right before release
    let mut up_raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
        events: vec![key_event(Key::V, false, ctrl_shift)],
        ..Default::default()
    };
    normalize_winit_clipboard_chords(&mut up_raw, ctrl_shift, &mut seen);
    assert!(!seen);
    assert_eq!(
        up_raw.events,
        vec![
            Event::Key {
                key: Key::V,
                physical_key: Some(Key::V),
                pressed: true,
                repeat: false,
                modifiers: ctrl_shift,
            },
            key_event(Key::V, false, ctrl_shift),
        ]
    );

    let ctx = crate::theme::test_egui_ctx();
    let keymap = KeymapRegistry::from_preset_for_platform(
        KeymapPreset::Standard,
        false,
        &std::collections::HashMap::new(),
    );
    let _ = crate::test_support::discard_textures(ctx.run_pass(up_raw, |_| {}));
    let acts = collect_triggered_actions_in_context(&ctx, &keymap, KeyContext::Editor, false);
    assert_eq!(acts, vec![ActionId::ToggleMarkdownPreview]);

    // When a real Key::V pressed: true WAS delivered, release must NOT double-fire
    let mut native_down_up = RawInput {
        events: vec![
            key_event(Key::V, true, ctrl_shift),
            key_event(Key::V, false, ctrl_shift),
        ],
        ..Default::default()
    };
    normalize_winit_clipboard_chords(&mut native_down_up, ctrl_shift, &mut seen);
    assert!(!seen);
    assert_eq!(
        native_down_up
            .events
            .iter()
            .filter(|ev| matches!(
                ev,
                Event::Key {
                    key: Key::V,
                    pressed: true,
                    ..
                }
            ))
            .count(),
        1
    );

    // Stale flag resets if modifiers drop before release (e.g. focus loss / Shift released early)
    seen = true;
    let mut mod_drop_raw = RawInput {
        events: vec![],
        ..Default::default()
    };
    normalize_winit_clipboard_chords(&mut mod_drop_raw, egui::Modifiers::NONE, &mut seen);
    assert!(
        !seen,
        "stale shifted_v_keydown_seen must reset when modifiers drop"
    );
}

#[test]
fn normalize_winit_preserves_plain_and_non_command_clipboard_chords() {
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let shift = egui::Modifiers::SHIFT;
    let mut seen = false;

    // Plain Ctrl+V / Ctrl+C / Ctrl+X remain untouched
    for ev in [Event::Paste("clip".into()), Event::Copy, Event::Cut] {
        let mut raw = RawInput {
            events: vec![ev.clone()],
            ..Default::default()
        };
        normalize_winit_clipboard_chords(&mut raw, ctrl, &mut seen);
        assert_eq!(raw.events, vec![ev]);
        assert!(!seen);
    }

    // Non-command Shift+Insert (Event::Paste) and Shift+Delete (Event::Cut) remain untouched
    for ev in [Event::Paste("shift-ins".into()), Event::Cut] {
        let mut raw = RawInput {
            events: vec![ev.clone()],
            ..Default::default()
        };
        normalize_winit_clipboard_chords(&mut raw, shift, &mut seen);
        assert_eq!(raw.events, vec![ev]);
        assert!(!seen);
    }

    // Programmatic/menu paste with Modifiers::NONE remains untouched
    let mut menu_raw = RawInput {
        events: vec![Event::Paste("menu".into()), Event::Copy, Event::Cut],
        ..Default::default()
    };
    normalize_winit_clipboard_chords(&mut menu_raw, egui::Modifiers::NONE, &mut seen);
    assert_eq!(
        menu_raw.events,
        vec![Event::Paste("menu".into()), Event::Copy, Event::Cut]
    );
}

#[test]
fn normalize_winit_cmd_shift_v_and_shifted_copy_cut_chords() {
    // macOS Cmd+Shift+V (both with clipboard text and empty clipboard)
    let cmd_shift = egui::Modifiers {
        mac_cmd: true,
        command: true,
        shift: true,
        ..Default::default()
    };
    let mac_keymap = KeymapRegistry::from_preset_for_platform(
        KeymapPreset::Standard,
        true,
        &std::collections::HashMap::new(),
    );
    let ctx = crate::theme::test_egui_ctx();

    let mut seen = false;
    let mut paste_raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
        events: vec![Event::Paste("mac-clip".into())],
        ..Default::default()
    };
    normalize_winit_clipboard_chords(&mut paste_raw, cmd_shift, &mut seen);
    assert!(seen);
    let _ = crate::test_support::discard_textures(ctx.run_pass(paste_raw, |_| {}));
    assert_eq!(
        collect_triggered_actions_in_context(&ctx, &mac_keymap, KeyContext::Editor, false),
        vec![ActionId::ToggleMarkdownPreview]
    );

    // Empty clipboard on macOS Cmd+Shift+V release
    seen = false;
    let mut mac_empty = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
        events: vec![key_event(Key::V, false, cmd_shift)],
        ..Default::default()
    };
    normalize_winit_clipboard_chords(&mut mac_empty, cmd_shift, &mut seen);
    let _ = crate::test_support::discard_textures(ctx.run_pass(mac_empty, |_| {}));
    assert_eq!(
        collect_triggered_actions_in_context(&ctx, &mac_keymap, KeyContext::Editor, false),
        vec![ActionId::ToggleMarkdownPreview]
    );

    // Ctrl+Shift+C / Ctrl+Shift+X / Ctrl+Alt+Shift+C rewrite cleanly to Key::C / Key::X
    let ctrl_shift = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..Default::default()
    };
    let mut copy_cut_raw = RawInput {
        events: vec![Event::Copy, Event::Cut],
        ..Default::default()
    };
    normalize_winit_clipboard_chords(&mut copy_cut_raw, ctrl_shift, &mut seen);
    assert_eq!(
        copy_cut_raw.events,
        vec![
            Event::Key {
                key: Key::C,
                physical_key: Some(Key::C),
                pressed: true,
                repeat: false,
                modifiers: ctrl_shift,
            },
            Event::Key {
                key: Key::X,
                physical_key: Some(Key::X),
                pressed: true,
                repeat: false,
                modifiers: ctrl_shift,
            },
        ]
    );

    let ctrl_alt_shift = egui::Modifiers {
        ctrl: true,
        command: true,
        alt: true,
        shift: true,
        ..Default::default()
    };
    let mut copy_ref_raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
        events: vec![Event::Copy],
        ..Default::default()
    };
    normalize_winit_clipboard_chords(&mut copy_ref_raw, ctrl_alt_shift, &mut seen);
    let win_keymap = KeymapRegistry::from_preset_for_platform(
        KeymapPreset::Standard,
        false,
        &std::collections::HashMap::new(),
    );
    let _ = crate::test_support::discard_textures(ctx.run_pass(copy_ref_raw, |_| {}));
    assert_eq!(
        collect_triggered_actions_in_context(&ctx, &win_keymap, KeyContext::Editor, false),
        vec![ActionId::CopyPathReference]
    );

    // Fast tap in a single frame where Shift was released before frame end
    seen = false;
    let mut fast_tap_raw = RawInput {
        events: vec![
            Event::Paste("fast".into()),
            key_event(Key::V, false, ctrl_shift),
        ],
        ..Default::default()
    };
    normalize_winit_clipboard_chords(&mut fast_tap_raw, egui::Modifiers::NONE, &mut seen);
    assert!(!seen);
    assert_eq!(
        fast_tap_raw.events,
        vec![
            Event::Key {
                key: Key::V,
                physical_key: Some(Key::V),
                pressed: true,
                repeat: false,
                modifiers: ctrl_shift,
            },
            key_event(Key::V, false, ctrl_shift),
        ]
    );
}
