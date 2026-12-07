use super::model::{
    build_macos_menu_bar_spec, chord_to_macos_key_equivalent, format_macos_window_title,
    MacKeyEquivalent, MacMenuCommand, MacMenuItemSpec, MacMenuRole, MacMenuSyncKey,
    NativeSystemSelector,
};
use crag_core::{
    ActionId, AppConfig, BufferId, FileEncoding, KeyChord, KeyCode, KeymapPreset, KeymapRegistry,
    LineEnding, Modifiers, TextBuffer,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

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

    let key_git = MacMenuSyncKey::capture(1, &cfg, true, Some(&buf), true);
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
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(ActionId::ExitApp),
            key_equivalent: Some(MacKeyEquivalent { key, cmd: true, .. }),
            ..
        } if key == "q"
    )));

    // File menu does NOT duplicate Settings or Exit (moved to TextCrag app menu per Apple HIG)
    let file_menu = &menus[1];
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
    assert!(props.items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(ActionId::ToggleActiveFileReadOnly),
            checked: true,
            ..
        }
    )));

    // Window & Help roles are registered properly, and Help does not duplicate About
    assert_eq!(menus[6].role, MacMenuRole::WindowsMenu);
    assert!(menus[6].items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::SystemAction {
            selector: NativeSystemSelector::Minimize,
            ..
        }
    )));
    assert_eq!(menus[7].role, MacMenuRole::HelpMenu);
    assert!(!menus[7].items.iter().any(|i| matches!(
        i,
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(ActionId::AboutTextCrag),
            ..
        }
    )));

    // Non-Git state swaps Git menu to GitInitRepo
    let key_no_git = MacMenuSyncKey::capture(1, &cfg, false, None, false);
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

    let palette = chord_to_macos_key_equivalent(KeyChord::new(Modifiers::CMD_SHIFT, KeyCode::P))
        .expect("Cmd+Shift+P");
    assert_eq!(palette.key, "p");
    assert!(palette.cmd && palette.shift && !palette.option && !palette.control);

    let f3 =
        chord_to_macos_key_equivalent(KeyChord::new(Modifiers::NONE, KeyCode::F3)).expect("F3");
    assert_eq!(f3.key, "\u{F706}");

    assert!(
        chord_to_macos_key_equivalent(KeyChord::new(Modifiers::NONE, KeyCode::Insert)).is_none()
    );
}

#[test]
fn format_macos_window_title_covers_all_combinations() {
    assert_eq!(format_macos_window_title(None, None, false), "TextCrag");
    assert_eq!(
        format_macos_window_title(Some(Path::new("/Users/dev/TextCrag")), None, false),
        "TextCrag"
    );
    assert_eq!(
        format_macos_window_title(
            Some(Path::new("/Users/dev/TextCrag")),
            Some("main.rs"),
            false
        ),
        "main.rs  —  TextCrag"
    );
    assert_eq!(
        format_macos_window_title(
            Some(Path::new("/Users/dev/TextCrag")),
            Some("main.rs"),
            true
        ),
        "main.rs — Edited  —  TextCrag"
    );
    assert_eq!(
        format_macos_window_title(None, Some("scratch.txt"), false),
        "scratch.txt"
    );
}
