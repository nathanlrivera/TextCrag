use super::*;
use std::collections::HashSet;

fn all_key_codes() -> &'static [KeyCode] {
    use KeyCode::*;
    &[
        A,
        B,
        C,
        D,
        E,
        F,
        G,
        H,
        I,
        J,
        K,
        L,
        M,
        N,
        O,
        P,
        Q,
        R,
        S,
        T,
        U,
        V,
        W,
        X,
        Y,
        Z,
        Num0,
        Num1,
        Num2,
        Num3,
        Num4,
        Num5,
        Num6,
        Num7,
        Num8,
        Num9,
        F1,
        F2,
        F3,
        F4,
        F5,
        F6,
        F7,
        F8,
        F9,
        F10,
        F11,
        F12,
        Up,
        Down,
        Left,
        Right,
        Home,
        End,
        PageUp,
        PageDown,
        Enter,
        Escape,
        Tab,
        Backspace,
        Delete,
        Insert,
        Space,
        Slash,
        Backtick,
        OpenBracket,
        CloseBracket,
        Period,
        Comma,
        Quote,
        Plus,
        Minus,
    ]
}

#[test]
fn key_chord_display_and_parse_roundtrip_every_keycode() {
    let mod_combos = [
        Modifiers::NONE,
        Modifiers::CTRL,
        Modifiers::ALT,
        Modifiers::SHIFT,
        Modifiers::CMD,
        Modifiers::CTRL_SHIFT,
        Modifiers::CTRL_ALT,
        Modifiers::CTRL_ALT_SHIFT,
        Modifiers::ALT_SHIFT,
        Modifiers::CMD_SHIFT,
        Modifiers::CMD_ALT,
        Modifiers::CMD_ALT_SHIFT,
        Modifiers::CTRL_CMD,
    ];
    for &key in all_key_codes() {
        for &mods in &mod_combos {
            let chord = KeyChord::new(mods, key);
            let disp = chord.display();
            assert_eq!(
                KeyChord::parse(&disp),
                Some(chord),
                "roundtrip failed for {chord:?} -> {disp:?}"
            );
        }
    }
}

#[test]
fn key_chord_parse_aliases_and_invalid_inputs() {
    assert_eq!(
        KeyChord::parse("control + option + meta + shift + return"),
        Some(KeyChord::new(
            Modifiers {
                ctrl: true,
                alt: true,
                shift: true,
                cmd: true
            },
            KeyCode::Enter
        ))
    );
    assert_eq!(
        KeyChord::parse("opt+del"),
        Some(KeyChord::new(Modifiers::ALT, KeyCode::Delete))
    );
    assert_eq!(
        KeyChord::parse("super+ins"),
        Some(KeyChord::new(Modifiers::CMD, KeyCode::Insert))
    );
    assert_eq!(
        KeyChord::parse("escape"),
        Some(KeyChord::new(Modifiers::NONE, KeyCode::Escape))
    );
    assert_eq!(
        KeyChord::parse("ctrl+~"),
        Some(KeyChord::new(Modifiers::CTRL, KeyCode::Backtick))
    );
    assert_eq!(
        KeyChord::parse("ctrl+="),
        Some(KeyChord::new(Modifiers::CTRL, KeyCode::Plus))
    );
    assert_eq!(
        KeyChord::parse("ctrl+plus"),
        Some(KeyChord::new(Modifiers::CTRL, KeyCode::Plus))
    );
    assert_eq!(
        KeyChord::parse("Ctrl + +"),
        Some(KeyChord::new(Modifiers::CTRL, KeyCode::Plus))
    );
    assert_eq!(
        KeyChord::parse("ctrl+,"),
        Some(KeyChord::new(Modifiers::CTRL, KeyCode::Comma))
    );
    assert_eq!(
        KeyChord::parse("cmd+comma"),
        Some(KeyChord::new(Modifiers::CMD, KeyCode::Comma))
    );
    assert_eq!(
        KeyChord::parse("+"),
        Some(KeyChord::new(Modifiers::NONE, KeyCode::Plus))
    );

    // Invalid inputs
    for bad in [
        "",
        "   ",
        "Ctrl",
        "Ctrl+Shift",
        "Ctrl+",
        "++",
        "Ctrl+++",
        "Ctrl+UnknownKey",
        "A+B",
        "Ctrl+A+B",
    ] {
        assert_eq!(KeyChord::parse(bad), None, "expected None for {bad:?}");
    }
}

#[test]
fn all_actions_unique_and_non_empty_metadata() {
    let actions = all_actions();
    let mut seen = HashSet::new();
    for meta in actions {
        assert!(
            seen.insert(meta.id),
            "duplicate ActionId in all_actions: {:?}",
            meta.id
        );
        assert!(!meta.name.is_empty(), "empty name for {:?}", meta.id);
        assert!(
            !meta.category.is_empty(),
            "empty category for {:?}",
            meta.id
        );
    }
    assert!(actions.len() >= 90);
}

#[test]
fn presets_maintain_bijection_and_expected_labels() {
    let empty = HashMap::new();
    for &preset in KeymapPreset::all() {
        let reg = KeymapRegistry::from_preset(preset, &empty);
        assert_eq!(reg.preset(), preset);

        // Every action->chords entry must roundtrip through lookup with no stale duplicates
        let mut total_chords = 0usize;
        for (&action, chords) in &reg.action_to_chords {
            assert!(!chords.is_empty());
            for &chord in chords {
                total_chords += 1;
                assert_eq!(
                    reg.lookup(chord),
                    Some(action),
                    "preset {preset:?}: mismatch for {action:?}"
                );
                assert!(
                    reg.find_by_chord(chord).contains(&action),
                    "preset {preset:?}: missing {action:?} in find_by_chord({chord:?})"
                );
            }
        }
        assert_eq!(total_chords, reg.chord_to_actions.len());
    }

    let win = KeymapRegistry::from_preset(KeymapPreset::ClassicIdeWindowsLinux, &empty);
    assert_eq!(win.shortcut_label(ActionId::SearchAll), "Ctrl+E");
    assert_eq!(win.shortcut_label(ActionId::ExpandRegion), "Ctrl++");
    assert_eq!(win.shortcut_label(ActionId::AboutTextCrag), "");
    assert_eq!(
        win.lookup(KeyChord::new(Modifiers::CTRL, KeyCode::W)),
        Some(ActionId::CloseTab)
    );
    assert_eq!(
        win.lookup(KeyChord::new(Modifiers::CTRL, KeyCode::F4)),
        None
    );
    assert_eq!(
        win.lookup_in_context(
            KeyContext::Editor,
            KeyChord::new(Modifiers::CTRL, KeyCode::D)
        ),
        Some(ActionId::DuplicateLineOrSelection)
    );
    assert_eq!(
        win.lookup_in_context(
            KeyContext::ToolWindow,
            KeyChord::new(Modifiers::CTRL, KeyCode::D)
        ),
        Some(ActionId::CompareFiles)
    );

    assert_eq!(
        win.lookup(KeyChord::new(Modifiers::CTRL_SHIFT, KeyCode::V)),
        Some(ActionId::ToggleMarkdownPreview)
    );
    assert_eq!(
        win.shortcut_label(ActionId::ToggleMarkdownPreview),
        "Ctrl+Shift+V"
    );

    let mac = KeymapRegistry::from_preset(KeymapPreset::ClassicIdeMacOS, &empty);
    assert_eq!(mac.shortcut_label(ActionId::SearchAll), "Cmd+E");
    assert_eq!(mac.shortcut_label(ActionId::DeleteLine), "Cmd+Backspace");
    assert_eq!(
        mac.lookup(KeyChord::new(Modifiers::CMD_SHIFT, KeyCode::V)),
        Some(ActionId::ToggleMarkdownPreview)
    );
    assert_eq!(
        mac.shortcut_label(ActionId::ToggleMarkdownPreview),
        "Cmd+Shift+V"
    );
    assert_eq!(mac.shortcut_label(ActionId::Settings), "Cmd+,");
    assert_eq!(
        mac.lookup_in_context(
            KeyContext::ToolWindow,
            KeyChord::new(Modifiers::CMD, KeyCode::D)
        ),
        Some(ActionId::CompareFiles)
    );

    let std_win = KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, false, &empty);
    assert_eq!(std_win.shortcut_label(ActionId::SearchAll), "Ctrl+T");
    assert_eq!(std_win.shortcut_label(ActionId::GotoFile), "Ctrl+P");
    assert_eq!(
        std_win.shortcut_label(ActionId::CommandPalette),
        "Ctrl+Shift+P"
    );
    assert_eq!(std_win.shortcut_label(ActionId::Settings), "Ctrl+,");
    assert_eq!(
        std_win.shortcut_label(ActionId::Redo),
        "Ctrl+Y; Ctrl+Shift+Z"
    );
    assert_eq!(
        std_win.shortcut_label(ActionId::ToggleProjectPanel),
        "Ctrl+B; Alt+1"
    );
    assert_eq!(
        std_win.lookup(KeyChord::new(Modifiers::CTRL, KeyCode::Y)),
        Some(ActionId::Redo)
    );
    assert_eq!(
        std_win.lookup(KeyChord::new(Modifiers::CTRL_SHIFT, KeyCode::Z)),
        Some(ActionId::Redo)
    );
    assert_eq!(
        std_win.lookup_in_context(
            KeyContext::Editor,
            KeyChord::new(Modifiers::CTRL, KeyCode::D)
        ),
        Some(ActionId::AddNextOccurrence)
    );
    assert_eq!(
        std_win.lookup_in_context(
            KeyContext::ToolWindow,
            KeyChord::new(Modifiers::CTRL, KeyCode::D)
        ),
        Some(ActionId::CompareFiles)
    );
    // GitPull and GitPush must remain bound on non-conflicting chords in Standard
    assert_eq!(
        std_win.shortcut_for(ActionId::GitPull),
        Some(KeyChord::new(Modifiers::CTRL_ALT, KeyCode::T))
    );
    assert_eq!(
        std_win.shortcut_for(ActionId::GitPush),
        Some(KeyChord::new(Modifiers::CTRL_ALT, KeyCode::K))
    );
    assert_eq!(
        std_win.find_by_chord(KeyChord::new(Modifiers::CTRL, KeyCode::T)),
        vec![ActionId::SearchAll]
    );

    // macOS Standard preset uses Cmd as primary modifier and avoids unintended evictions
    let std_mac = KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &empty);
    assert_eq!(
        std_mac.lookup(KeyChord::new(Modifiers::CMD, KeyCode::S)),
        Some(ActionId::Save)
    );
    assert_eq!(
        std_mac.lookup(KeyChord::new(Modifiers::CMD, KeyCode::W)),
        Some(ActionId::CloseTab)
    );
    assert_eq!(
        std_mac.lookup(KeyChord::new(Modifiers::CMD, KeyCode::P)),
        Some(ActionId::GotoFile)
    );
    assert_eq!(
        std_mac.lookup(KeyChord::new(Modifiers::CMD_SHIFT, KeyCode::P)),
        Some(ActionId::CommandPalette)
    );
    assert_eq!(
        std_mac.lookup(KeyChord::new(Modifiers::CMD, KeyCode::F)),
        Some(ActionId::FindInFile)
    );
    assert_eq!(
        std_mac.lookup(KeyChord::new(Modifiers::CMD, KeyCode::Z)),
        Some(ActionId::Undo)
    );
    assert_eq!(
        std_mac.lookup(KeyChord::new(Modifiers::CMD_SHIFT, KeyCode::Z)),
        Some(ActionId::Redo)
    );
    assert_eq!(
        std_mac.lookup(KeyChord::new(Modifiers::CMD, KeyCode::T)),
        Some(ActionId::SearchAll)
    );
    assert_eq!(
        std_mac.lookup(KeyChord::new(Modifiers::CMD, KeyCode::Comma)),
        Some(ActionId::Settings)
    );
    assert_eq!(
        std_mac.lookup_in_context(
            KeyContext::Editor,
            KeyChord::new(Modifiers::CMD, KeyCode::D)
        ),
        Some(ActionId::AddNextOccurrence)
    );
    assert_eq!(
        std_mac.lookup_in_context(
            KeyContext::ToolWindow,
            KeyChord::new(Modifiers::CMD, KeyCode::D)
        ),
        Some(ActionId::CompareFiles)
    );
    assert_eq!(
        std_mac.shortcut_for(ActionId::GitPull),
        Some(KeyChord::new(Modifiers::CMD_ALT, KeyCode::T))
    );
    assert_eq!(
        std_mac.shortcut_for(ActionId::GitPush),
        Some(KeyChord::new(Modifiers::CMD_ALT, KeyCode::K))
    );

    // Every action bound in ClassicIdeWindowsLinux must remain bound across all presets/platforms
    for &action in win.action_to_chords.keys() {
        assert!(
            !mac.shortcuts_for(action).is_empty(),
            "ClassicIdeMacOS silently evicted {action:?}"
        );
        assert!(
            !std_win.shortcuts_for(action).is_empty(),
            "Standard (non-macOS) silently evicted {action:?}"
        );
        assert!(
            !std_mac.shortcuts_for(action).is_empty(),
            "Standard (macOS) silently evicted {action:?}"
        );
    }
}

#[test]
fn custom_overrides_unbind_multi_chord_and_rebind_conflict_eviction() {
    let mut overrides = HashMap::new();
    // Rebind GotoFile onto Ctrl+S (evicts Save), multi-chord SearchAll, unbind DeleteLine, plus one invalid chord ignored
    overrides.insert("GotoFile".into(), "Ctrl+S".into());
    overrides.insert("SearchAll".into(), "Ctrl+Alt+P; Ctrl+,".into());
    overrides.insert("DeleteLine".into(), String::new());
    overrides.insert("AboutTextCrag".into(), "Invalid+Chord".into());
    for removed in [
        "ExpandSelection",
        "ShrinkSelection",
        "SmartJoinLines",
        "ToggleSubwordNavigation",
    ] {
        overrides.insert(removed.into(), "Ctrl+Q".into());
    }

    let mut reg = KeymapRegistry::from_preset(KeymapPreset::ClassicIdeWindowsLinux, &overrides);
    let ctrl_s = KeyChord::new(Modifiers::CTRL, KeyCode::S);
    assert_eq!(reg.lookup(ctrl_s), Some(ActionId::GotoFile));
    assert_eq!(reg.shortcut_for(ActionId::GotoFile), Some(ctrl_s));
    // Evicted Save no longer claims Ctrl+S; SaveAs and SaveAll keep their chords
    assert_eq!(reg.shortcut_for(ActionId::Save), None);
    assert_eq!(
        reg.shortcut_for(ActionId::SaveAs),
        Some(KeyChord::new(Modifiers::CTRL_SHIFT, KeyCode::S))
    );
    assert_eq!(
        reg.shortcut_for(ActionId::SaveAll),
        Some(KeyChord::new(Modifiers::CTRL_ALT_SHIFT, KeyCode::S))
    );
    assert_eq!(reg.find_by_chord(ctrl_s), vec![ActionId::GotoFile]);
    // Multi-chord custom override works with ';' and preserves literal ','
    assert_eq!(
        reg.shortcut_label(ActionId::SearchAll),
        "Ctrl+Alt+P; Ctrl+,"
    );
    assert_eq!(
        reg.lookup(KeyChord::new(Modifiers::CTRL, KeyCode::Comma)),
        Some(ActionId::SearchAll)
    );
    // Explicitly unbound action has no chord
    assert_eq!(reg.shortcut_for(ActionId::DeleteLine), None);
    assert_eq!(reg.lookup(KeyChord::new(Modifiers::CTRL, KeyCode::Y)), None);
    // Invalid override ignored
    assert_eq!(reg.shortcut_for(ActionId::AboutTextCrag), None);
    // Removed action overrides are ignored cleanly
    assert_eq!(reg.lookup(KeyChord::new(Modifiers::CTRL, KeyCode::Q)), None);

    // Rebinding an action to the exact same chord keeps bijection intact
    reg.bind(ActionId::GotoFile, ctrl_s);
    assert_eq!(reg.lookup(ctrl_s), Some(ActionId::GotoFile));
    assert_eq!(reg.shortcut_for(ActionId::GotoFile), Some(ctrl_s));

    // default_chords_for returns preset defaults regardless of overrides
    let expected_redo = if cfg!(target_os = "macos") {
        vec![
            KeyChord::new(Modifiers::CMD_SHIFT, KeyCode::Z),
            KeyChord::new(Modifiers::CMD, KeyCode::Y),
        ]
    } else {
        vec![
            KeyChord::new(Modifiers::CTRL, KeyCode::Y),
            KeyChord::new(Modifiers::CTRL_SHIFT, KeyCode::Z),
        ]
    };
    assert_eq!(
        KeymapRegistry::default_chords_for(KeymapPreset::Standard, ActionId::Redo),
        expected_redo
    );
}
