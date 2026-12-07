use super::model::{
    build_macos_menu_bar_spec, chord_to_macos_key_equivalent, format_macos_window_title,
    parse_macos_double_click_action, resolve_macos_system_chord_key,
    should_dispatch_macos_menu_command, MacKeyEquivalent, MacMenuCommand, MacMenuItemSpec,
    MacMenuRole, MacMenuSpec, MacMenuSyncKey, MacMenuSyncView, MacTitlebarDoubleClickAction,
    NativeSystemSelector,
};
use super::MacMenuHost;
use crate::app::{init_app_context, PendingEncodingAction, PendingGitConfirm, TextCragApp};
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crate::test_support::{click_at, find_text_pos, raw_input_sized, run_frame};
use crate::widgets::menu_and_bars::{
    MenuEntry, EDIT_BOTTOM_ENTRIES, EDIT_TOP_ENTRIES, GIT_ACTIVE_MENU, NAVIGATE_MENU,
    PANELS_SUBMENU, VIEW_COMPARE_ENTRIES, WINDOW_EDITOR_TABS_SUBMENU,
};
use crag_core::{
    ActionId, AppConfig, BufferId, EncodingLossReport, FileEncoding, KeyChord, KeyCode,
    KeymapPreset, KeymapRegistry, LineEnding, Modifiers, TextBuffer, UnrepresentableChar,
};
use crag_vcs::ThreeWayDocument;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn collect_menu_actions(spec: &MacMenuSpec, out: &mut Vec<(String, ActionId)>) {
    for item in &spec.items {
        match item {
            MacMenuItemSpec::Command {
                title,
                command: MacMenuCommand::Action(act),
                ..
            } => out.push((title.clone(), *act)),
            MacMenuItemSpec::Submenu(sub) => collect_menu_actions(sub, out),
            MacMenuItemSpec::Separator
            | MacMenuItemSpec::DisabledLabel(_)
            | MacMenuItemSpec::Command { .. }
            | MacMenuItemSpec::SystemAction { .. } => {}
        }
    }
}

fn collect_static_actions(entries: &[MenuEntry], out: &mut Vec<(String, ActionId)>) {
    for entry in entries {
        match entry {
            MenuEntry::Action(label, act) => out.push(((*label).to_owned(), *act)),
            MenuEntry::Submenu(_, children) => collect_static_actions(children, out),
            MenuEntry::Separator => {}
        }
    }
}

#[test]
fn macos_menu_bar_follows_apple_hig_structure_and_dynamic_state() {
    let cfg = AppConfig {
        recent_projects: vec![PathBuf::from("/Users/dev/TextCrag")],
        soft_wrap: true,
        auto_save_idle_enabled: true,
        ..AppConfig::default()
    };

    let mut buf = TextBuffer::from_str(BufferId(1), "main.rs", "fn main() {}\n");
    buf.encoding = FileEncoding::Utf8Bom;
    buf.line_ending = LineEnding::CrLf;
    buf.read_only = true;
    buf.follow_tail = true;

    let keymap =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());

    let key_git = MacMenuSyncKey::capture(1, &cfg, true, Some(&buf), true, false);
    let menus = build_macos_menu_bar_spec(&key_git, &keymap);

    let titles: Vec<&str> = menus.iter().map(|m| m.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["TextCrag", "File", "Edit", "View", "Navigate", "Git", "Window", "Help"]
    );

    // App menu contains About, Settings (Cmd+,), Services, Hide/Hide Others/Show All, Quit (Cmd+Q)
    let app_menu = &menus[0];
    assert_eq!(app_menu.role, MacMenuRole::AppMenu);
    assert!(app_menu.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            title,
            command: MacMenuCommand::Action(ActionId::AboutTextCrag),
            ..
        } if title == "About TextCrag"
    )));
    assert!(app_menu.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(ActionId::Settings),
            key_equivalent: Some(MacKeyEquivalent { key, cmd: true, .. }),
            ..
        } if key == ","
    )));
    assert!(app_menu.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Submenu(MacMenuSpec {
            title,
            role: MacMenuRole::ServicesMenu,
            ..
        }) if title == "Services"
    )));
    for expected_sel in [
        NativeSystemSelector::Hide,
        NativeSystemSelector::HideOthers,
        NativeSystemSelector::ShowAll,
    ] {
        assert!(app_menu.items.iter().any(|i| matches!(
            i,
            MacMenuItemSpec::SystemAction {
                selector,
                enabled: true,
                ..
            } if *selector == expected_sel
        )));
    }
    assert!(app_menu.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(ActionId::ExitApp),
            key_equivalent: Some(MacKeyEquivalent { key, cmd: true, .. }),
            ..
        } if key == "q"
    )));

    // Custom ExitApp override is reflected on Quit TextCrag
    let mut custom_exit = HashMap::new();
    custom_exit.insert("ExitApp".to_owned(), "Cmd+Shift+Q".to_owned());
    let custom_km =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &custom_exit);
    let custom_menus = build_macos_menu_bar_spec(&key_git, &custom_km);
    assert!(custom_menus[0].items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(ActionId::ExitApp),
            key_equivalent: Some(MacKeyEquivalent {
                key,
                cmd: true,
                shift: true,
                ..
            }),
            ..
        } if key == "q"
    )));

    // File menu does NOT duplicate Settings or Exit (moved to TextCrag app menu per Apple HIG)
    let file_menu = &menus[1];
    assert_eq!(file_menu.role, MacMenuRole::Standard);
    assert!(!file_menu.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(ActionId::Settings | ActionId::ExitApp),
            ..
        }
    )));
    // Recent projects submenu reflects cfg.recent_projects + Clear Menu
    let recent = file_menu
        .items
        .iter()
        .find_map(|i| match i {
            MacMenuItemSpec::Submenu(s) if s.title == "Open Recent" => Some(s),
            _ => None,
        })
        .expect("Open Recent submenu");
    assert!(recent.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::OpenRecentProject(p),
            ..
        } if p == Path::new("/Users/dev/TextCrag")
    )));
    assert!(recent.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::ClearRecentProjects,
            ..
        }
    )));

    // Empty recent projects shows DisabledLabel("No Recent Projects")
    let cfg_empty_recent = AppConfig {
        recent_projects: Vec::new(),
        ..AppConfig::default()
    };
    let key_empty_recent =
        MacMenuSyncKey::capture(1, &cfg_empty_recent, true, Some(&buf), false, false);
    let menus_empty_recent = build_macos_menu_bar_spec(&key_empty_recent, &keymap);
    let empty_recent = menus_empty_recent[1]
        .items
        .iter()
        .find_map(|i| match i {
            MacMenuItemSpec::Submenu(s) if s.title == "Open Recent" => Some(s),
            _ => None,
        })
        .expect("Open Recent submenu");
    assert!(empty_recent
        .items
        .iter()
        .any(|i| matches!(i, MacMenuItemSpec::DisabledLabel(lbl) if lbl == "No Recent Projects")));

    // File Properties reflects active buffer encoding, line ending, and read-only checkmarks
    let props = file_menu
        .items
        .iter()
        .find_map(|i| match i {
            MacMenuItemSpec::Submenu(s) if s.title == "File Properties" => Some(s),
            _ => None,
        })
        .expect("File Properties submenu");
    let enc_sub = props
        .items
        .iter()
        .find_map(|i| match i {
            MacMenuItemSpec::Submenu(s) if s.title == "File Encoding" => Some(s),
            _ => None,
        })
        .expect("File Encoding submenu");
    assert!(enc_sub.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::SetEncoding(FileEncoding::Utf8Bom),
            checked: true,
            ..
        }
    )));
    let le_sub = props
        .items
        .iter()
        .find_map(|i| match i {
            MacMenuItemSpec::Submenu(s) if s.title == "Line Separators" => Some(s),
            _ => None,
        })
        .expect("Line Separators submenu");
    assert!(le_sub.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::SetLineEnding(LineEnding::CrLf),
            checked: true,
            ..
        }
    )));
    assert!(props.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(ActionId::ToggleActiveFileReadOnly),
            checked: true,
            ..
        }
    )));

    // CompareFiles scoped shortcut (Cmd+D in ToolWindow) appears in View menu
    let view_menu = &menus[3];
    assert!(view_menu.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(ActionId::CompareFiles),
            key_equivalent: Some(MacKeyEquivalent { key, cmd: true, .. }),
            ..
        } if key == "d"
    )));
    // Windowed mode shows "Enter Full Screen" and enables Minimize/Zoom
    assert!(view_menu.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::SystemAction {
            title,
            selector: NativeSystemSelector::ToggleFullScreen,
            key_equivalent: Some(MacKeyEquivalent {
                key,
                cmd: true,
                control: true,
                ..
            }),
            enabled: true,
        } if title == "Enter Full Screen" && key == "f"
    )));

    // Window & Help roles are registered properly, and Help does not duplicate About
    assert_eq!(menus[6].role, MacMenuRole::WindowsMenu);
    for expected_sel in [
        NativeSystemSelector::Minimize,
        NativeSystemSelector::Zoom,
        NativeSystemSelector::BringAllToFront,
    ] {
        assert!(menus[6].items.iter().any(|i| matches!(
            i,
            MacMenuItemSpec::SystemAction {
                selector,
                enabled: true,
                ..
            } if *selector == expected_sel
        )));
    }
    assert_eq!(menus[7].role, MacMenuRole::HelpMenu);
    assert!(!menus[7].items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(ActionId::AboutTextCrag),
            ..
        }
    )));

    // Fullscreen flips "Enter Full Screen" -> "Exit Full Screen" and disables Minimize/Zoom
    let key_fs = MacMenuSyncKey::capture(1, &cfg, true, Some(&buf), true, true);
    let menus_fs = build_macos_menu_bar_spec(&key_fs, &keymap);
    assert!(menus_fs[3].items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::SystemAction {
            title,
            selector: NativeSystemSelector::ToggleFullScreen,
            enabled: true,
            ..
        } if title == "Exit Full Screen"
    )));
    assert!(menus_fs[6].items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::SystemAction {
            selector: NativeSystemSelector::Minimize,
            enabled: false,
            ..
        }
    )));
    assert!(menus_fs[6].items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::SystemAction {
            selector: NativeSystemSelector::Zoom,
            enabled: false,
            ..
        }
    )));

    // Non-Git state swaps Git menu to GitInitRepo
    let key_no_git = MacMenuSyncKey::capture(1, &cfg, false, None, false, false);
    assert_ne!(key_git, key_no_git);
    let menus_no_git = build_macos_menu_bar_spec(&key_no_git, &keymap);
    assert_eq!(menus_no_git[5].items.len(), 1);
    assert!(matches!(
        menus_no_git[5].items[0],
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(ActionId::GitInitRepo),
            ..
        }
    ));
}

#[test]
fn macos_menu_bar_maintains_parity_with_shared_menu_bar_entries() {
    let cfg = AppConfig::default();
    let keymap =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());
    let key = MacMenuSyncKey::capture(0, &cfg, true, None, false, false);
    let menus = build_macos_menu_bar_spec(&key, &keymap);

    let checks: &[(usize, &[MenuEntry])] = &[
        (2, EDIT_TOP_ENTRIES),
        (2, EDIT_BOTTOM_ENTRIES),
        (3, PANELS_SUBMENU),
        (3, VIEW_COMPARE_ENTRIES),
        (4, NAVIGATE_MENU),
        (5, GIT_ACTIVE_MENU),
        (6, WINDOW_EDITOR_TABS_SUBMENU),
    ];
    for &(menu_idx, entries) in checks {
        let mut expected = Vec::new();
        collect_static_actions(entries, &mut expected);
        let mut actual = Vec::new();
        collect_menu_actions(&menus[menu_idx], &mut actual);
        for item in &expected {
            assert!(
                actual.contains(item),
                "macOS menu '{}' missing shared menu_bar item {item:?}",
                menus[menu_idx].title
            );
        }
    }
}

#[test]
fn macos_menu_host_deduplicates_and_invalidates_on_state_changes() {
    let mut cfg = AppConfig {
        recent_projects: vec![PathBuf::from("/Users/dev/Alpha")],
        ..AppConfig::default()
    };
    let mut buf = TextBuffer::from_str(BufferId(1), "lib.rs", "pub fn f() {}\n");
    let keymap =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());
    let mut host = MacMenuHost::default();

    let view = MacMenuSyncView::capture(1, &cfg, true, Some(&buf), false, false);
    assert!(host.sync_if_changed(view, &keymap));
    assert_eq!(host.sync_apply_count(), 1);

    // Repeating with identical borrowed state is a zero-rebuild cache hit
    assert!(!host.sync_if_changed(view, &keymap));
    assert_eq!(host.sync_apply_count(), 1);

    // Keymap revision bump triggers rebuild
    let view_km = MacMenuSyncView::capture(2, &cfg, true, Some(&buf), false, false);
    assert!(host.sync_if_changed(view_km, &keymap));
    assert_eq!(host.sync_apply_count(), 2);

    // Recent projects mutation triggers rebuild
    cfg.recent_projects.push(PathBuf::from("/Users/dev/Beta"));
    let view_recent = MacMenuSyncView::capture(2, &cfg, true, Some(&buf), false, false);
    assert!(host.sync_if_changed(view_recent, &keymap));
    assert_eq!(host.sync_apply_count(), 3);

    // Fullscreen transition triggers rebuild
    let view_fs = MacMenuSyncView::capture(2, &cfg, true, Some(&buf), false, true);
    assert!(host.sync_if_changed(view_fs, &keymap));
    assert_eq!(host.sync_apply_count(), 4);

    // Active buffer follow_tail toggle triggers rebuild
    buf.follow_tail = true;
    let view_tail = MacMenuSyncView::capture(2, &cfg, true, Some(&buf), false, true);
    assert!(host.sync_if_changed(view_tail, &keymap));
    assert_eq!(host.sync_apply_count(), 5);

    // Manual invalidation forces rebuild even when view is unchanged
    host.invalidate();
    assert!(host.sync_if_changed(view_tail, &keymap));
    assert_eq!(host.sync_apply_count(), 6);
}

#[test]
fn chord_to_macos_key_equivalent_maps_modifiers_and_special_keys() {
    let save =
        chord_to_macos_key_equivalent(KeyChord::new(Modifiers::CMD, KeyCode::S)).expect("Cmd+S");
    assert_eq!(
        save,
        MacKeyEquivalent {
            key: "s".to_owned(),
            cmd: true,
            shift: false,
            option: false,
            control: false,
        }
    );

    let all_mods = Modifiers {
        ctrl: true,
        alt: true,
        shift: true,
        cmd: true,
    };
    let complex = chord_to_macos_key_equivalent(KeyChord::new(all_mods, KeyCode::Plus))
        .expect("Ctrl+Alt+Shift+Cmd++");
    assert_eq!(
        complex,
        MacKeyEquivalent {
            key: "=".to_owned(),
            cmd: true,
            shift: true,
            option: true,
            control: true,
        }
    );

    let special_cases = [
        (KeyCode::F1, "\u{F704}"),
        (KeyCode::F3, "\u{F706}"),
        (KeyCode::F12, "\u{F70F}"),
        (KeyCode::Up, "\u{F700}"),
        (KeyCode::Down, "\u{F701}"),
        (KeyCode::Left, "\u{F702}"),
        (KeyCode::Right, "\u{F703}"),
        (KeyCode::Home, "\u{F729}"),
        (KeyCode::End, "\u{F72B}"),
        (KeyCode::PageUp, "\u{F72C}"),
        (KeyCode::PageDown, "\u{F72D}"),
        (KeyCode::Enter, "\r"),
        (KeyCode::Escape, "\u{001B}"),
        (KeyCode::Tab, "\t"),
        (KeyCode::Backspace, "\u{0008}"),
        (KeyCode::Delete, "\u{F728}"),
        (KeyCode::Space, " "),
        (KeyCode::Slash, "/"),
        (KeyCode::Backtick, "`"),
        (KeyCode::OpenBracket, "["),
        (KeyCode::CloseBracket, "]"),
        (KeyCode::Period, "."),
        (KeyCode::Comma, ","),
        (KeyCode::Quote, "'"),
        (KeyCode::Minus, "-"),
    ];
    for (kc, expected) in special_cases {
        let eq =
            chord_to_macos_key_equivalent(KeyChord::new(Modifiers::NONE, kc)).expect("mapped key");
        assert_eq!(eq.key, expected, "mismatch for {kc:?}");
    }

    assert!(
        chord_to_macos_key_equivalent(KeyChord::new(Modifiers::NONE, KeyCode::Insert)).is_none()
    );
}

#[test]
fn resolve_macos_system_chord_key_handles_latin_and_non_latin_layouts() {
    // Latin layouts honor logical character (preserving Dvorak/AZERTY/Colemak)
    assert_eq!(resolve_macos_system_chord_key(Some("q"), 39), Some('q'));
    assert_eq!(resolve_macos_system_chord_key(Some("H"), 4), Some('h'));
    assert_eq!(resolve_macos_system_chord_key(Some("m"), 46), Some('m'));
    assert_eq!(resolve_macos_system_chord_key(Some("f"), 3), Some('f'));

    // Non-Latin layouts (Russian, Greek, Hebrew, Arabic) fall back to hardware keyCode
    assert_eq!(resolve_macos_system_chord_key(Some("й"), 12), Some('q'));
    assert_eq!(resolve_macos_system_chord_key(Some("р"), 4), Some('h'));
    assert_eq!(resolve_macos_system_chord_key(Some("μ"), 46), Some('m'));
    assert_eq!(resolve_macos_system_chord_key(Some("א"), 3), Some('f'));
    assert_eq!(resolve_macos_system_chord_key(Some("ض"), 12), Some('q'));
    assert_eq!(resolve_macos_system_chord_key(None, 12), Some('q'));
    assert_eq!(resolve_macos_system_chord_key(Some("й"), 99), None);
}

#[test]
fn parse_macos_double_click_action_covers_all_user_defaults() {
    assert_eq!(
        parse_macos_double_click_action(None),
        MacTitlebarDoubleClickAction::Zoom
    );
    assert_eq!(
        parse_macos_double_click_action(Some("Maximize")),
        MacTitlebarDoubleClickAction::Zoom
    );
    assert_eq!(
        parse_macos_double_click_action(Some("Minimize")),
        MacTitlebarDoubleClickAction::Minimize
    );
    assert_eq!(
        parse_macos_double_click_action(Some(" minimize ")),
        MacTitlebarDoubleClickAction::Minimize
    );
    assert_eq!(
        parse_macos_double_click_action(Some("None")),
        MacTitlebarDoubleClickAction::None
    );
    assert_eq!(
        parse_macos_double_click_action(Some("none")),
        MacTitlebarDoubleClickAction::None
    );
    assert_eq!(
        parse_macos_double_click_action(Some("UnknownValue")),
        MacTitlebarDoubleClickAction::Zoom
    );
}

#[test]
fn format_macos_window_title_covers_all_combinations() {
    assert_eq!(format_macos_window_title(None, None), "TextCrag");
    assert_eq!(
        format_macos_window_title(Some(Path::new("/Users/dev/TextCrag")), None),
        "TextCrag"
    );
    assert_eq!(
        format_macos_window_title(Some(Path::new("/Users/dev/TextCrag")), Some("main.rs")),
        "main.rs — TextCrag"
    );
    assert_eq!(
        format_macos_window_title(None, Some("scratch.txt")),
        "scratch.txt"
    );
    assert_eq!(
        format_macos_window_title(
            Some(Path::new("/Users/dev/TextCrag")),
            Some("  Diff: a.rs ↔ b.rs  ")
        ),
        "Diff: a.rs ↔ b.rs — TextCrag"
    );
    assert_eq!(
        format_macos_window_title(Some(Path::new("/Users/dev/TextCrag")), Some("   ")),
        "TextCrag"
    );
}

#[test]
fn macos_menu_modal_and_text_edit_gating_unit_rules() {
    let open_cmd = MacMenuCommand::Action(ActionId::OpenFile);
    let exit_cmd = MacMenuCommand::Action(ActionId::ExitApp);
    let copy_cmd = MacMenuCommand::Action(ActionId::Copy);
    let cut_cmd = MacMenuCommand::Action(ActionId::Cut);
    let paste_cmd = MacMenuCommand::Action(ActionId::Paste);
    let sel_all_cmd = MacMenuCommand::Action(ActionId::SelectAll);
    let undo_cmd = MacMenuCommand::Action(ActionId::Undo);
    let redo_cmd = MacMenuCommand::Action(ActionId::Redo);
    let save_cmd = MacMenuCommand::Action(ActionId::Save);
    let recent_cmd = MacMenuCommand::OpenRecentProject(PathBuf::from("/Users/dev/P"));

    // Any modal open (non-blocking like Settings): blocks non-exit, allows ExitApp
    assert!(!should_dispatch_macos_menu_command(
        &open_cmd, true, false, false
    ));
    assert!(!should_dispatch_macos_menu_command(
        &recent_cmd,
        true,
        false,
        false
    ));
    assert!(should_dispatch_macos_menu_command(
        &exit_cmd, true, false, false
    ));

    // Blocking confirmation modal open: blocks even ExitApp
    assert!(!should_dispatch_macos_menu_command(
        &exit_cmd, true, true, false
    ));

    // TextEdit focused (no modal): blocks Copy/Cut/Paste/SelectAll/Undo/Redo, allows Save/Exit
    for local_cmd in [
        &copy_cmd,
        &cut_cmd,
        &paste_cmd,
        &sel_all_cmd,
        &undo_cmd,
        &redo_cmd,
    ] {
        assert!(
            !should_dispatch_macos_menu_command(local_cmd, false, false, true),
            "Expected TextEdit focus to block {local_cmd:?}"
        );
    }
    assert!(should_dispatch_macos_menu_command(
        &save_cmd, false, false, true
    ));
    assert!(should_dispatch_macos_menu_command(
        &exit_cmd, false, false, true
    ));

    // Normal editor focus: allows everything
    assert!(should_dispatch_macos_menu_command(
        &copy_cmd, false, false, false
    ));
    assert!(should_dispatch_macos_menu_command(
        &recent_cmd,
        false,
        false,
        false
    ));
}

#[test]
fn macos_native_chrome_gates_modals_text_edit_close_requests_titles_and_fullscreen_geometry() {
    let ctx = egui::Context::default();
    init_app_context(&ctx);

    let cfg = AppConfig {
        window_width: 1280.0,
        window_height: 760.0,
        window_maximized: false,
        keymap_onboarded: true,
        ..AppConfig::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.runtime.native_menu_bar_active = true;

    let bid = app
        .workspace
        .vfs
        .new_untitled("notes.rs", "let alpha = 1;\n");
    app.open_buffer_in_active_group(bid);

    // 1. Settings modal open: non-exit menu commands & titlebar Search All click are ignored,
    //    preserving unapplied SettingsDialog state.
    app.modals.settings_dialog.open = true;
    app.runtime
        .macos_menu
        .push_test_command(MacMenuCommand::Action(ActionId::AboutTextCrag));
    let (out_settings, ()) = run_frame(&ctx, raw_input_sized(1200.0, 760.0, vec![]), |ctx| {
        app.render_frame(ctx);
    });
    assert!(app.modals.settings_dialog.open);
    assert!(!app.modals.about_dialog.open);
    if let Some(search_pos) = find_text_pos(&out_settings, "Search All...") {
        let _ = run_frame(
            &ctx,
            raw_input_sized(1200.0, 760.0, click_at(search_pos)),
            |ctx| {
                app.render_frame(ctx);
            },
        );
        assert!(
            !app.modals.search_all.open,
            "Titlebar Search All click must be ignored while Settings modal is open"
        );
    }
    app.modals.settings_dialog.open = false;

    // 2. Blocking confirmation modal (pending_encoding_action / pending_git_confirm):
    //    OS close_requested and ExitApp menu command must NEVER stack pending_close.
    app.modals.pending_encoding_action = Some(PendingEncodingAction::ConvertLossy {
        buffer_id: bid,
        target_encoding: FileEncoding::Windows1252,
        loss: EncodingLossReport {
            count: 1,
            samples: vec![UnrepresentableChar {
                ch: '🚀',
                line: 1,
                col: 1,
            }],
        },
    });
    app.runtime
        .macos_menu
        .push_test_command(MacMenuCommand::Action(ActionId::ExitApp));
    let mut close_inp = raw_input_sized(1200.0, 760.0, vec![]);
    close_inp
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    let (out_close, ()) = run_frame(&ctx, close_inp, |ctx| {
        app.render_frame(ctx);
    });
    assert!(
        app.modals.pending_close.is_none(),
        "must never stack pending_close on top of pending_encoding_action"
    );
    let root_cmds = &out_close
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("root viewport")
        .commands;
    assert!(root_cmds.contains(&egui::ViewportCommand::CancelClose));
    assert!(!root_cmds.contains(&egui::ViewportCommand::Close));
    app.modals.pending_encoding_action = None;

    app.modals.pending_git_confirm = Some(PendingGitConfirm::DeleteBranch {
        name: "feature".into(),
    });
    app.runtime
        .macos_menu
        .push_test_command(MacMenuCommand::Action(ActionId::ExitApp));
    let (out_git_confirm, ()) = run_frame(&ctx, raw_input_sized(1200.0, 760.0, vec![]), |ctx| {
        app.render_frame(ctx);
    });
    let git_cmds = &out_git_confirm
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("root viewport")
        .commands;
    assert!(!git_cmds.contains(&egui::ViewportCommand::Close));
    app.modals.pending_git_confirm = None;

    // 3. Focused TextEdit (Find bar): macOS Edit -> Select All / Cut must NOT touch the
    //    background code buffer, while ToggleSoftWrap still dispatches cleanly.
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.find_bar.open = true;
        tab.view.find_bar.request_focus_query = true;
    }
    let _ = run_frame(&ctx, raw_input_sized(1200.0, 760.0, vec![]), |ctx| {
        app.render_frame(ctx);
    });
    assert!(
        ctx.wants_keyboard_input(),
        "Find bar TextEdit should hold keyboard focus"
    );
    let before_text = app.workspace.vfs.get(bid).map_or_default(TextBuffer::text);
    let before_wrap = app.cfg.soft_wrap;
    app.runtime
        .macos_menu
        .push_test_command(MacMenuCommand::Action(ActionId::SelectAll));
    app.runtime
        .macos_menu
        .push_test_command(MacMenuCommand::Action(ActionId::Cut));
    app.runtime
        .macos_menu
        .push_test_command(MacMenuCommand::Action(ActionId::ToggleSoftWrap));
    let _ = run_frame(&ctx, raw_input_sized(1200.0, 760.0, vec![]), |ctx| {
        app.render_frame(ctx);
    });
    assert_eq!(
        app.workspace.vfs.get(bid).map_or_default(TextBuffer::text),
        before_text,
        "Edit -> Select All / Cut from macOS menu must not mutate background editor while TextEdit is focused"
    );
    assert_ne!(app.cfg.soft_wrap, before_wrap);
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.find_bar.open = false;
    }

    // 4. Diff and Merge tab titles render in the macOS unified titlebar
    let _did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("mac_title_diff".into()),
        tab_title: "Diff: left.rs ↔ right.rs".into(),
        tooltip: "Diff tooltip".into(),
        left: DiffPaneSpec {
            label: "Left".into(),
            text: "a\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "Right".into(),
            text: "b\n",
            editable: true,
        },
        target_right_path: None,
    });
    let (out_diff, ()) = run_frame(&ctx, raw_input_sized(1200.0, 760.0, vec![]), |ctx| {
        app.render_frame(ctx);
    });
    assert!(
        find_text_pos(&out_diff, "Diff: left.rs ↔ right.rs").is_some(),
        "macOS titlebar should show active Diff tab title"
    );

    let merge_doc = ThreeWayDocument::from_three_blobs("a\n", "ours\n", "theirs\n");
    let _mid = app.open_merge_tab("conflict.rs".into(), merge_doc, None);
    let (out_merge, ()) = run_frame(&ctx, raw_input_sized(1200.0, 760.0, vec![]), |ctx| {
        app.render_frame(ctx);
    });
    assert!(
        find_text_pos(&out_merge, "Merge: conflict.rs").is_some(),
        "macOS titlebar should show active Merge tab title"
    );

    // 5. Dirty indicator predicate ignores unreferenced/binary buffers and matches dirty_buffers_for_exit
    let hidden_bid = app.workspace.vfs.new_untitled("hidden_preview.txt", "x");
    if let Some(b) = app.workspace.vfs.get_mut(hidden_bid) {
        b.version += 1;
    }
    assert!(
        !app.has_dirty_buffers_for_exit(),
        "unreferenced VFS buffer must not light up macOS documentEdited dot"
    );
    assert!(app.dirty_buffers_for_exit().is_empty());

    // 6. Fullscreen frames must NOT overwrite saved normal window_width/window_height
    let mut fs_inp = raw_input_sized(2560.0, 1440.0, vec![]);
    let vp = fs_inp.viewports.entry(egui::ViewportId::ROOT).or_default();
    vp.fullscreen = Some(true);
    vp.maximized = Some(false);
    vp.minimized = Some(false);
    vp.inner_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(2560.0, 1440.0),
    ));
    let (out_fs, ()) = run_frame(&ctx, fs_inp, |ctx| {
        app.render_frame(ctx);
    });
    assert_eq!(app.cfg.window_width, 1280.0);
    assert_eq!(app.cfg.window_height, 760.0);

    // 7. Central editor card 1px hairline border is painted on the outer unclipped canvas
    //    (clip_rect contains the full stroked card_rect rather than shrinking it by 1px).
    let pal = crate::theme::ThemePalette::for_theme(app.cfg.theme, app.cfg.ui_font_size);
    let has_unclipped_card_border = out_fs.shapes.iter().any(|cs| {
        if let egui::Shape::Rect(rs) = &cs.shape {
            rs.stroke.color == pal.border_hairline
                && rs.stroke.width >= 1.0
                && rs.rect.width() > 300.0
                && rs.rect.height() > 200.0
                && cs.clip_rect.contains_rect(rs.rect)
        } else {
            false
        }
    });
    assert!(
        has_unclipped_card_border,
        "Expected central editor card 1px hairline border to sit inside its unclipped clip_rect"
    );
}
