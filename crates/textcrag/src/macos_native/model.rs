//! Pure, cross-platform macOS native menu bar and titlebar specification model.
//!
//! Separated from `AppKit` FFI so every menu layout, key equivalent, sync-key transition,
//! modal/focus gate, non-Latin chord fallback, double-click preference parser, and window
//! title formatting invariant is unit-tested on all platforms without an `NSApplication`.

use crate::brand;
#[cfg(any(target_os = "macos", test))]
use crate::widgets::menu_and_bars::{
    MenuEntry, EDIT_BOTTOM_ENTRIES, EDIT_TOP_ENTRIES, GIT_ACTIVE_MENU, NAVIGATE_MENU,
    PANELS_SUBMENU, VIEW_COMPARE_ENTRIES, WINDOW_EDITOR_TABS_SUBMENU,
};
#[cfg(any(target_os = "macos", test))]
use crag_core::{
    ActionId, AppConfig, FileEncoding, KeyChord, KeyCode, KeymapRegistry, LineEnding, Modifiers,
    TextBuffer,
};
use std::path::Path;
#[cfg(any(target_os = "macos", test))]
use std::path::PathBuf;

/// User-triggered command originating from the native macOS global menu bar.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MacMenuCommand {
    Action(ActionId),
    OpenRecentProject(PathBuf),
    ClearRecentProjects,
    SetEncoding(FileEncoding),
    SetLineEnding(LineEnding),
}

/// Platform-independent key equivalent descriptor mapped onto `NSMenuItem` key equivalents.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MacKeyEquivalent {
    pub(crate) key: String,
    pub(crate) cmd: bool,
    pub(crate) shift: bool,
    pub(crate) option: bool,
    pub(crate) control: bool,
}

/// Standard `AppKit` responder selector bound to a macOS system menu item.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NativeSystemSelector {
    Hide,
    HideOthers,
    ShowAll,
    Minimize,
    Zoom,
    BringAllToFront,
    ToggleFullScreen,
}

/// Special macOS menu roles registered on `NSApplication` (`Services`, `Window`, `Help`).
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MacMenuRole {
    Standard,
    AppMenu,
    ServicesMenu,
    WindowsMenu,
    HelpMenu,
}

/// A single item inside a native macOS `NSMenu`.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MacMenuItemSpec {
    Separator,
    DisabledLabel(String),
    Command {
        title: String,
        command: MacMenuCommand,
        key_equivalent: Option<MacKeyEquivalent>,
        checked: bool,
    },
    SystemAction {
        title: String,
        selector: NativeSystemSelector,
        key_equivalent: Option<MacKeyEquivalent>,
        enabled: bool,
    },
    Submenu(MacMenuSpec),
}

/// Declarative descriptor of an `NSMenu` and its children.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MacMenuSpec {
    pub(crate) title: String,
    pub(crate) role: MacMenuRole,
    pub(crate) items: Vec<MacMenuItemSpec>,
}

/// Borrowed per-frame view of all inputs affecting the native macOS menu bar.
///
/// Compared against [`MacMenuSyncKey`] before allocating or cloning `recent_projects`.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MacMenuSyncView<'a> {
    pub(crate) keymap_revision: u64,
    pub(crate) recent_projects: &'a [PathBuf],
    pub(crate) git_active: bool,
    pub(crate) active_encoding: Option<FileEncoding>,
    pub(crate) active_line_ending: Option<LineEnding>,
    pub(crate) active_read_only: bool,
    pub(crate) auto_save_enabled: bool,
    pub(crate) column_mode: bool,
    pub(crate) show_navigation_bar: bool,
    pub(crate) show_status_bar: bool,
    pub(crate) soft_wrap: bool,
    pub(crate) show_whitespaces: bool,
    pub(crate) show_line_numbers: bool,
    pub(crate) show_indent_guides: bool,
    pub(crate) follow_tail: bool,
    pub(crate) markdown_preview_active: bool,
    pub(crate) is_fullscreen: bool,
    pub(crate) exit_app_unbound: bool,
}

#[cfg(any(target_os = "macos", test))]
impl<'a> MacMenuSyncView<'a> {
    pub(crate) fn capture(
        keymap_revision: u64,
        cfg: &'a AppConfig,
        git_active: bool,
        active_buf: Option<&TextBuffer>,
        column_mode: bool,
        markdown_preview_active: bool,
        is_fullscreen: bool,
    ) -> Self {
        Self {
            keymap_revision,
            recent_projects: &cfg.recent_projects,
            git_active,
            active_encoding: active_buf.map(|b| b.encoding),
            active_line_ending: active_buf.map(|b| b.line_ending),
            active_read_only: active_buf.is_some_and(|b| b.read_only),
            auto_save_enabled: cfg.auto_save_on_focus_loss || cfg.auto_save_idle_enabled,
            column_mode,
            show_navigation_bar: cfg.show_navigation_bar,
            show_status_bar: cfg.show_status_bar,
            soft_wrap: cfg.soft_wrap,
            show_whitespaces: cfg.show_whitespaces,
            show_line_numbers: cfg.show_line_numbers,
            show_indent_guides: cfg.show_indent_guides,
            follow_tail: active_buf.is_some_and(|b| b.follow_tail),
            markdown_preview_active,
            is_fullscreen,
            exit_app_unbound: is_exit_app_explicitly_unbound(cfg),
        }
    }
}

/// Owned cache key capturing every input that affects the native macOS menu bar.
///
/// The `AppKit` bridge only rebuilds changed submenus when [`MacMenuSyncView`] differs from this key.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MacMenuSyncKey {
    pub(crate) keymap_revision: u64,
    pub(crate) recent_projects: Vec<PathBuf>,
    pub(crate) git_active: bool,
    pub(crate) active_encoding: Option<FileEncoding>,
    pub(crate) active_line_ending: Option<LineEnding>,
    pub(crate) active_read_only: bool,
    pub(crate) auto_save_enabled: bool,
    pub(crate) column_mode: bool,
    pub(crate) show_navigation_bar: bool,
    pub(crate) show_status_bar: bool,
    pub(crate) soft_wrap: bool,
    pub(crate) show_whitespaces: bool,
    pub(crate) show_line_numbers: bool,
    pub(crate) show_indent_guides: bool,
    pub(crate) follow_tail: bool,
    pub(crate) markdown_preview_active: bool,
    pub(crate) is_fullscreen: bool,
    pub(crate) exit_app_unbound: bool,
}

#[cfg(any(target_os = "macos", test))]
impl MacMenuSyncKey {
    pub(crate) fn matches_view(&self, view: &MacMenuSyncView<'_>) -> bool {
        self.keymap_revision == view.keymap_revision
            && self.git_active == view.git_active
            && self.active_encoding == view.active_encoding
            && self.active_line_ending == view.active_line_ending
            && self.active_read_only == view.active_read_only
            && self.auto_save_enabled == view.auto_save_enabled
            && self.column_mode == view.column_mode
            && self.show_navigation_bar == view.show_navigation_bar
            && self.show_status_bar == view.show_status_bar
            && self.soft_wrap == view.soft_wrap
            && self.show_whitespaces == view.show_whitespaces
            && self.show_line_numbers == view.show_line_numbers
            && self.show_indent_guides == view.show_indent_guides
            && self.follow_tail == view.follow_tail
            && self.markdown_preview_active == view.markdown_preview_active
            && self.is_fullscreen == view.is_fullscreen
            && self.exit_app_unbound == view.exit_app_unbound
            && self.recent_projects.as_slice() == view.recent_projects
    }

    pub(crate) fn from_view(view: MacMenuSyncView<'_>) -> Self {
        Self {
            keymap_revision: view.keymap_revision,
            recent_projects: view.recent_projects.to_vec(),
            git_active: view.git_active,
            active_encoding: view.active_encoding,
            active_line_ending: view.active_line_ending,
            active_read_only: view.active_read_only,
            auto_save_enabled: view.auto_save_enabled,
            column_mode: view.column_mode,
            show_navigation_bar: view.show_navigation_bar,
            show_status_bar: view.show_status_bar,
            soft_wrap: view.soft_wrap,
            show_whitespaces: view.show_whitespaces,
            show_line_numbers: view.show_line_numbers,
            show_indent_guides: view.show_indent_guides,
            follow_tail: view.follow_tail,
            markdown_preview_active: view.markdown_preview_active,
            is_fullscreen: view.is_fullscreen,
            exit_app_unbound: view.exit_app_unbound,
        }
    }

    #[cfg(test)]
    pub(crate) fn capture(
        keymap_revision: u64,
        cfg: &AppConfig,
        git_active: bool,
        active_buf: Option<&TextBuffer>,
        column_mode: bool,
        markdown_preview_active: bool,
        is_fullscreen: bool,
    ) -> Self {
        Self::from_view(MacMenuSyncView::capture(
            keymap_revision,
            cfg,
            git_active,
            active_buf,
            column_mode,
            markdown_preview_active,
            is_fullscreen,
        ))
    }
}

/// Decides whether a command drained from the native macOS menu bar should be dispatched
/// given current modal and `TextEdit` keyboard-focus state.
///
/// - While any modal is open, non-exit commands are dropped (preventing stacked modals or
///   silently discarding unapplied `SettingsDialog` edits); `ExitApp` is allowed only when no
///   blocking confirmation modal (`pending_close`, `pending_encoding_action`, `pending_git_confirm`)
///   is active.
/// - While a `TextEdit` (e.g. Find bar or Commit message) owns keyboard input, local editing
///   commands (`Copy`, `Cut`, `Paste`, `SelectAll`, `Undo`, `Redo`) are dropped so they never
///   mutate the background code editor buffer.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn should_dispatch_macos_menu_command(
    cmd: &MacMenuCommand,
    any_modal_open: bool,
    blocking_confirm_open: bool,
    text_input_focused: bool,
) -> bool {
    if any_modal_open {
        return matches!(cmd, MacMenuCommand::Action(ActionId::ExitApp)) && !blocking_confirm_open;
    }
    if text_input_focused {
        if let MacMenuCommand::Action(act) = cmd {
            if matches!(
                act,
                ActionId::Copy
                    | ActionId::Cut
                    | ActionId::Paste
                    | ActionId::SelectAll
                    | ActionId::Undo
                    | ActionId::Redo
            ) {
                return false;
            }
        }
    }
    true
}

/// Action triggered by double-clicking the macOS unified titlebar per `AppleActionOnDoubleClick`.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MacTitlebarDoubleClickAction {
    Zoom,
    Minimize,
    None,
}

/// Maps the macOS `AppleActionOnDoubleClick` user default string to a window action.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn parse_macos_double_click_action(pref: Option<&str>) -> MacTitlebarDoubleClickAction {
    match pref.map(str::trim) {
        Some(s) if s.eq_ignore_ascii_case("Minimize") => MacTitlebarDoubleClickAction::Minimize,
        Some(s) if s.eq_ignore_ascii_case("None") => MacTitlebarDoubleClickAction::None,
        _ => MacTitlebarDoubleClickAction::Zoom,
    }
}

/// Resolves the lowercase ASCII key letter for reserved macOS system menu chords
/// (`Cmd+Q`, `Cmd+H`, `Opt+Cmd+H`, `Cmd+M`, `Ctrl+Cmd+F`).
///
/// Prefers ASCII alphabetic characters from `charactersIgnoringModifiers` (preserving Dvorak,
/// Colemak, AZERTY, and QWERTZ layouts), falling back to macOS hardware virtual `keyCode`s
/// (`kVK_ANSI_Q = 12`, `kVK_ANSI_H = 4`, `kVK_ANSI_M = 46`, `kVK_ANSI_F = 3`) on non-Latin
/// layouts such as Russian, Greek, Hebrew, or Arabic.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn resolve_macos_system_chord_key(
    chars_ignoring_mods: Option<&str>,
    hardware_key_code: u16,
) -> Option<char> {
    if let Some(s) = chars_ignoring_mods {
        let mut iter = s.chars();
        if let (Some(ch), None) = (iter.next(), iter.next()) {
            if ch.is_ascii_alphabetic() {
                return Some(ch.to_ascii_lowercase());
            }
        }
    }
    match hardware_key_code {
        12 => Some('q'),
        4 => Some('h'),
        46 => Some('m'),
        3 => Some('f'),
        _ => None,
    }
}

#[cfg(any(target_os = "macos", test))]
fn normalize_macos_event_char(ch: char) -> char {
    match ch {
        '\u{007F}' => '\u{0008}', // NSDeleteCharacter (macOS Backspace key) -> NSBackspaceCharacter (ASCII BS)
        '\u{0003}' => '\r',       // NSEnterCharacter (Numpad Enter) -> CR
        '\u{0019}' => '\t',       // NSBackTabCharacter (Shift+Tab) -> Tab
        _ => ch.to_ascii_lowercase(),
    }
}

/// Resolves the character for a macOS `NSEvent` key-equivalent match.
///
/// Accepts any single ASCII or `AppKit` function-key scalar from `charactersIgnoringModifiers`
/// first (preserving Dvorak/AZERTY/Colemak letters as well as digits, punctuation, and function
/// keys for remapped `ExitApp` shortcuts), and falls back to [`resolve_macos_system_chord_key`]
/// for non-Latin layouts such as Russian, Greek, Hebrew, or Arabic.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn resolve_macos_menu_event_key(
    chars_ignoring_mods: Option<&str>,
    hardware_key_code: u16,
) -> Option<char> {
    if let Some(s) = chars_ignoring_mods {
        let mut iter = s.chars();
        if let (Some(ch), None) = (iter.next(), iter.next()) {
            if ch.is_ascii() || ('\u{F700}'..='\u{F747}').contains(&ch) {
                return Some(normalize_macos_event_char(ch));
            }
        }
    }
    resolve_macos_system_chord_key(chars_ignoring_mods, hardware_key_code)
}

/// Returns `true` when an `NSEvent` key + modifier combination matches `ke`.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn matches_macos_key_equivalent(
    ke: &MacKeyEquivalent,
    key: char,
    cmd: bool,
    shift: bool,
    option: bool,
    control: bool,
) -> bool {
    if ke.cmd != cmd || ke.shift != shift || ke.option != option || ke.control != control {
        return false;
    }
    let mut chars = ke.key.chars();
    let (Some(expected), None) = (chars.next(), chars.next()) else {
        return false;
    };
    let expected_norm = normalize_macos_event_char(expected);
    let actual_norm = normalize_macos_event_char(key);
    if expected_norm == actual_norm {
        return true;
    }
    // AppKit's `charactersIgnoringModifiers` still applies Shift to digits and punctuation
    // (e.g., Shift+'=' -> '+', Shift+'1' -> '!', Shift+'/' -> '?').
    if shift {
        let unshifted = match actual_norm {
            '!' => Some('1'),
            '@' => Some('2'),
            '#' => Some('3'),
            '$' => Some('4'),
            '%' => Some('5'),
            '^' => Some('6'),
            '&' => Some('7'),
            '*' => Some('8'),
            '(' => Some('9'),
            ')' => Some('0'),
            '+' => Some('='),
            '_' => Some('-'),
            '{' => Some('['),
            '}' => Some(']'),
            '<' => Some(','),
            '>' => Some('.'),
            '?' => Some('/'),
            '"' => Some('\''),
            '~' => Some('`'),
            _ => None,
        };
        if unshifted == Some(expected_norm) {
            return true;
        }
    }
    false
}

/// Returns `true` when `cfg.custom_shortcuts` explicitly unbinds `ActionId::ExitApp`
/// (empty override or `"none"`).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn is_exit_app_explicitly_unbound(cfg: &AppConfig) -> bool {
    cfg.custom_shortcuts.get("ExitApp").is_some_and(|raw| {
        let trimmed = raw.trim();
        trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none")
    })
}

/// Resolves the macOS key equivalent for `Quit TextCrag` (`ActionId::ExitApp`).
///
/// - Uses the active binding in `keymap` when `ExitApp` is bound (including custom remaps).
/// - Returns `None` when `ExitApp` was explicitly unbound in config, or when another action
///   has claimed `Cmd+Q`.
/// - Otherwise defaults to the standard macOS `Cmd+Q` quit chord (since `crag-core` presets
///   leave `ExitApp` unbound across platforms).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn resolve_exit_app_key_equivalent(
    keymap: &KeymapRegistry,
    explicitly_unbound: bool,
) -> Option<MacKeyEquivalent> {
    if let Some(chord) = primary_chord_for_action(keymap, ActionId::ExitApp) {
        return chord_to_macos_key_equivalent(chord);
    }
    if explicitly_unbound {
        return None;
    }
    let default_cmd_q = KeyChord::new(Modifiers::CMD, KeyCode::Q);
    if !keymap.find_by_chord(default_cmd_q).is_empty() {
        return None;
    }
    Some(MacKeyEquivalent {
        key: "q".to_owned(),
        cmd: true,
        shift: false,
        option: false,
        control: false,
    })
}

/// Maximum number of `Open Recent` menu entries rendered in the native macOS menu bar so
/// malformed configs cannot bloat `NSMenu` or overflow menu-item tag indices.
#[cfg(any(target_os = "macos", test))]
pub(crate) const MAX_RECENT_PROJECT_MENU_ITEMS: usize = 64;

/// Maximum top-level menu index encodable in an `NSMenuItem` tag (`15`-bit unsigned).
#[cfg(any(target_os = "macos", test))]
pub(crate) const MAX_MENU_TAG_MENU_IDX: usize = 0x7FFF;

/// Maximum per-menu command index encodable in an `NSMenuItem` tag (`16`-bit unsigned).
#[cfg(any(target_os = "macos", test))]
pub(crate) const MAX_MENU_TAG_CMD_IDX: usize = 0xFFFF;

/// Encodes `(menu_idx, cmd_idx)` into a non-negative `NSMenuItem` tag, returning `None`
/// if either index exceeds its bit field instead of corrupting `menu_idx`.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn encode_menu_tag(menu_idx: usize, cmd_idx: usize) -> Option<isize> {
    if menu_idx > MAX_MENU_TAG_MENU_IDX || cmd_idx > MAX_MENU_TAG_CMD_IDX {
        return None;
    }
    let m = isize::try_from(menu_idx).ok()?;
    let c = isize::try_from(cmd_idx).ok()?;
    Some((m << 16) | c)
}

/// Decodes a tag produced by [`encode_menu_tag`] back into `(menu_idx, cmd_idx)`.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn decode_menu_tag(tag: isize) -> Option<(usize, usize)> {
    if tag < 0 {
        return None;
    }
    let menu_idx = usize::try_from(tag >> 16).ok()?;
    let cmd_idx = usize::try_from(tag & 0xFFFF).ok()?;
    if menu_idx > MAX_MENU_TAG_MENU_IDX {
        return None;
    }
    Some((menu_idx, cmd_idx))
}

/// Maps a [`KeyChord`] into a macOS `NSMenuItem` key equivalent string and modifier mask.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn chord_to_macos_key_equivalent(chord: KeyChord) -> Option<MacKeyEquivalent> {
    let key = match chord.key {
        KeyCode::A => "a",
        KeyCode::B => "b",
        KeyCode::C => "c",
        KeyCode::D => "d",
        KeyCode::E => "e",
        KeyCode::F => "f",
        KeyCode::G => "g",
        KeyCode::H => "h",
        KeyCode::I => "i",
        KeyCode::J => "j",
        KeyCode::K => "k",
        KeyCode::L => "l",
        KeyCode::M => "m",
        KeyCode::N => "n",
        KeyCode::O => "o",
        KeyCode::P => "p",
        KeyCode::Q => "q",
        KeyCode::R => "r",
        KeyCode::S => "s",
        KeyCode::T => "t",
        KeyCode::U => "u",
        KeyCode::V => "v",
        KeyCode::W => "w",
        KeyCode::X => "x",
        KeyCode::Y => "y",
        KeyCode::Z => "z",
        KeyCode::Num0 => "0",
        KeyCode::Num1 => "1",
        KeyCode::Num2 => "2",
        KeyCode::Num3 => "3",
        KeyCode::Num4 => "4",
        KeyCode::Num5 => "5",
        KeyCode::Num6 => "6",
        KeyCode::Num7 => "7",
        KeyCode::Num8 => "8",
        KeyCode::Num9 => "9",
        KeyCode::F1 => "\u{F704}",
        KeyCode::F2 => "\u{F705}",
        KeyCode::F3 => "\u{F706}",
        KeyCode::F4 => "\u{F707}",
        KeyCode::F5 => "\u{F708}",
        KeyCode::F6 => "\u{F709}",
        KeyCode::F7 => "\u{F70A}",
        KeyCode::F8 => "\u{F70B}",
        KeyCode::F9 => "\u{F70C}",
        KeyCode::F10 => "\u{F70D}",
        KeyCode::F11 => "\u{F70E}",
        KeyCode::F12 => "\u{F70F}",
        KeyCode::Up => "\u{F700}",
        KeyCode::Down => "\u{F701}",
        KeyCode::Left => "\u{F702}",
        KeyCode::Right => "\u{F703}",
        KeyCode::Home => "\u{F729}",
        KeyCode::End => "\u{F72B}",
        KeyCode::PageUp => "\u{F72C}",
        KeyCode::PageDown => "\u{F72D}",
        KeyCode::Enter => "\r",
        KeyCode::Escape => "\u{001B}",
        KeyCode::Tab => "\t",
        KeyCode::Backspace => "\u{0008}",
        KeyCode::Delete => "\u{F728}",
        KeyCode::Insert => return None,
        KeyCode::Space => " ",
        KeyCode::Slash => "/",
        KeyCode::Backtick => "`",
        KeyCode::OpenBracket => "[",
        KeyCode::CloseBracket => "]",
        KeyCode::Period => ".",
        KeyCode::Comma => ",",
        KeyCode::Quote => "'",
        KeyCode::Plus => "=",
        KeyCode::Minus => "-",
    };

    Some(MacKeyEquivalent {
        key: key.to_owned(),
        cmd: chord.mods.cmd,
        shift: chord.mods.shift,
        option: chord.mods.alt,
        control: chord.mods.ctrl,
    })
}

/// Resolves the primary key chord for `act`, falling back to context-scoped bindings
/// (such as `CompareFiles` -> `Cmd+D` in `KeyContext::ToolWindow`) when no global chord exists.
#[cfg(any(target_os = "macos", test))]
fn primary_chord_for_action(keymap: &KeymapRegistry, act: ActionId) -> Option<KeyChord> {
    keymap.shortcut_for(act).or_else(|| {
        let label = keymap.shortcut_label(act);
        label
            .split(';')
            .find_map(|part| KeyChord::parse(part.trim()))
    })
}

#[cfg(any(target_os = "macos", test))]
fn action_item(
    title: impl Into<String>,
    act: ActionId,
    keymap: &KeymapRegistry,
    checked: bool,
) -> MacMenuItemSpec {
    let key_equivalent =
        primary_chord_for_action(keymap, act).and_then(chord_to_macos_key_equivalent);
    MacMenuItemSpec::Command {
        title: title.into(),
        command: MacMenuCommand::Action(act),
        key_equivalent,
        checked,
    }
}

#[cfg(any(target_os = "macos", test))]
fn convert_static_entries(entries: &[MenuEntry], keymap: &KeymapRegistry) -> Vec<MacMenuItemSpec> {
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            MenuEntry::Action(label, act) => {
                out.push(action_item(*label, *act, keymap, false));
            }
            MenuEntry::Separator => out.push(MacMenuItemSpec::Separator),
            MenuEntry::Submenu(title, children) => {
                out.push(MacMenuItemSpec::Submenu(MacMenuSpec {
                    title: (*title).to_owned(),
                    role: MacMenuRole::Standard,
                    items: convert_static_entries(children, keymap),
                }));
            }
        }
    }
    out
}

/// Builds the full Apple HIG macOS menu bar specification:
/// `TextCrag | File | Edit | View | Navigate | Git | Window | Help`.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn build_macos_menu_bar_spec(
    key: &MacMenuSyncKey,
    keymap: &KeymapRegistry,
) -> Vec<MacMenuSpec> {
    let quit_key_equivalent = resolve_exit_app_key_equivalent(keymap, key.exit_app_unbound);

    let app_menu = MacMenuSpec {
        title: brand::APP_NAME.to_owned(),
        role: MacMenuRole::AppMenu,
        items: vec![
            action_item("About TextCrag", ActionId::AboutTextCrag, keymap, false),
            MacMenuItemSpec::Separator,
            action_item("Settings...", ActionId::Settings, keymap, false),
            MacMenuItemSpec::Separator,
            MacMenuItemSpec::Submenu(MacMenuSpec {
                title: "Services".to_owned(),
                role: MacMenuRole::ServicesMenu,
                items: Vec::new(),
            }),
            MacMenuItemSpec::Separator,
            MacMenuItemSpec::SystemAction {
                title: format!("Hide {}", brand::APP_NAME),
                selector: NativeSystemSelector::Hide,
                key_equivalent: Some(MacKeyEquivalent {
                    key: "h".to_owned(),
                    cmd: true,
                    shift: false,
                    option: false,
                    control: false,
                }),
                enabled: true,
            },
            MacMenuItemSpec::SystemAction {
                title: "Hide Others".to_owned(),
                selector: NativeSystemSelector::HideOthers,
                key_equivalent: Some(MacKeyEquivalent {
                    key: "h".to_owned(),
                    cmd: true,
                    shift: false,
                    option: true,
                    control: false,
                }),
                enabled: true,
            },
            MacMenuItemSpec::SystemAction {
                title: "Show All".to_owned(),
                selector: NativeSystemSelector::ShowAll,
                key_equivalent: None,
                enabled: true,
            },
            MacMenuItemSpec::Separator,
            MacMenuItemSpec::Command {
                title: format!("Quit {}", brand::APP_NAME),
                command: MacMenuCommand::Action(ActionId::ExitApp),
                key_equivalent: quit_key_equivalent,
                checked: false,
            },
        ],
    };

    let mut recent_items = Vec::new();
    if key.recent_projects.is_empty() {
        recent_items.push(MacMenuItemSpec::DisabledLabel(
            "No Recent Projects".to_owned(),
        ));
    } else {
        for path in key
            .recent_projects
            .iter()
            .take(MAX_RECENT_PROJECT_MENU_ITEMS)
        {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |s| s.to_string_lossy().into_owned(),
            );
            recent_items.push(MacMenuItemSpec::Command {
                title: format!("{name} — {}", path.display()),
                command: MacMenuCommand::OpenRecentProject(path.clone()),
                key_equivalent: None,
                checked: false,
            });
        }
        recent_items.push(MacMenuItemSpec::Separator);
        recent_items.push(MacMenuItemSpec::Command {
            title: "Clear Menu".to_owned(),
            command: MacMenuCommand::ClearRecentProjects,
            key_equivalent: None,
            checked: false,
        });
    }

    let encoding_items: Vec<MacMenuItemSpec> = FileEncoding::all()
        .iter()
        .map(|&enc| MacMenuItemSpec::Command {
            title: enc.label().to_owned(),
            command: MacMenuCommand::SetEncoding(enc),
            key_equivalent: None,
            checked: key.active_encoding == Some(enc),
        })
        .collect();

    let line_ending_items: Vec<MacMenuItemSpec> =
        [LineEnding::Lf, LineEnding::CrLf, LineEnding::Cr]
            .into_iter()
            .map(|le| MacMenuItemSpec::Command {
                title: le.label().to_owned(),
                command: MacMenuCommand::SetLineEnding(le),
                key_equivalent: None,
                checked: key.active_line_ending == Some(le),
            })
            .collect();

    let file_menu = MacMenuSpec {
        title: "File".to_owned(),
        role: MacMenuRole::Standard,
        items: vec![
            MacMenuItemSpec::Submenu(MacMenuSpec {
                title: "New".to_owned(),
                role: MacMenuRole::Standard,
                items: vec![
                    action_item("File...", ActionId::NewFile, keymap, false),
                    action_item("Directory...", ActionId::NewDirectory, keymap, false),
                ],
            }),
            action_item("Open File...", ActionId::OpenFile, keymap, false),
            action_item(
                "Open Folder / Project...",
                ActionId::OpenFolder,
                keymap,
                false,
            ),
            MacMenuItemSpec::Submenu(MacMenuSpec {
                title: "Open Recent".to_owned(),
                role: MacMenuRole::Standard,
                items: recent_items,
            }),
            action_item("Close Project", ActionId::CloseProject, keymap, false),
            MacMenuItemSpec::Separator,
            MacMenuItemSpec::Submenu(MacMenuSpec {
                title: "File Properties".to_owned(),
                role: MacMenuRole::Standard,
                items: vec![
                    MacMenuItemSpec::Submenu(MacMenuSpec {
                        title: "File Encoding".to_owned(),
                        role: MacMenuRole::Standard,
                        items: encoding_items,
                    }),
                    MacMenuItemSpec::Submenu(MacMenuSpec {
                        title: "Line Separators".to_owned(),
                        role: MacMenuRole::Standard,
                        items: line_ending_items,
                    }),
                    MacMenuItemSpec::Separator,
                    action_item(
                        "Toggle Read-Only",
                        ActionId::ToggleActiveFileReadOnly,
                        keymap,
                        key.active_read_only,
                    ),
                ],
            }),
            MacMenuItemSpec::Separator,
            action_item("Save", ActionId::Save, keymap, false),
            action_item("Save As...", ActionId::SaveAs, keymap, false),
            action_item("Save All", ActionId::SaveAll, keymap, false),
            action_item(
                "Reload Files from Disk",
                ActionId::ReloadAllFromDisk,
                keymap,
                false,
            ),
            action_item(
                "Save Files Automatically",
                ActionId::ToggleAutoSave,
                keymap,
                key.auto_save_enabled,
            ),
        ],
    };

    let mut edit_items = convert_static_entries(EDIT_TOP_ENTRIES, keymap);
    edit_items.push(action_item(
        "Column Selection Mode",
        ActionId::ToggleColumnSelectionMode,
        keymap,
        key.column_mode,
    ));
    edit_items.extend(convert_static_entries(EDIT_BOTTOM_ENTRIES, keymap));
    let edit_menu = MacMenuSpec {
        title: "Edit".to_owned(),
        role: MacMenuRole::Standard,
        items: edit_items,
    };

    let fullscreen_title = if key.is_fullscreen {
        "Exit Full Screen"
    } else {
        "Enter Full Screen"
    };
    let mut view_items = vec![
        MacMenuItemSpec::Submenu(MacMenuSpec {
            title: "Panels".to_owned(),
            role: MacMenuRole::Standard,
            items: convert_static_entries(PANELS_SUBMENU, keymap),
        }),
        MacMenuItemSpec::Submenu(MacMenuSpec {
            title: "Appearance".to_owned(),
            role: MacMenuRole::Standard,
            items: vec![
                action_item(
                    "Navigation Bar",
                    ActionId::ToggleNavigationBar,
                    keymap,
                    key.show_navigation_bar,
                ),
                action_item(
                    "Status Bar",
                    ActionId::ToggleStatusBar,
                    keymap,
                    key.show_status_bar,
                ),
                MacMenuItemSpec::Separator,
                action_item("Zoom In UI", ActionId::ZoomInUi, keymap, false),
                action_item("Zoom Out UI", ActionId::ZoomOutUi, keymap, false),
                action_item("Reset UI Scale", ActionId::ResetUiZoom, keymap, false),
            ],
        }),
    ];
    view_items.extend(convert_static_entries(VIEW_COMPARE_ENTRIES, keymap));
    view_items.push(MacMenuItemSpec::Submenu(MacMenuSpec {
        title: "Active Editor".to_owned(),
        role: MacMenuRole::Standard,
        items: vec![
            action_item("Soft-Wrap", ActionId::ToggleSoftWrap, keymap, key.soft_wrap),
            action_item(
                "Show Whitespaces",
                ActionId::ToggleShowWhitespaces,
                keymap,
                key.show_whitespaces,
            ),
            action_item(
                "Show Line Numbers",
                ActionId::ToggleLineNumbers,
                keymap,
                key.show_line_numbers,
            ),
            action_item(
                "Show Indent Guides",
                ActionId::ToggleIndentGuides,
                keymap,
                key.show_indent_guides,
            ),
            MacMenuItemSpec::Separator,
            action_item(
                "Follow Log Tail (Live Stream)",
                ActionId::ToggleFollowTail,
                keymap,
                key.follow_tail,
            ),
            action_item(
                "Markdown Preview",
                ActionId::ToggleMarkdownPreview,
                keymap,
                key.markdown_preview_active,
            ),
        ],
    }));
    view_items.push(MacMenuItemSpec::Separator);
    view_items.push(MacMenuItemSpec::SystemAction {
        title: fullscreen_title.to_owned(),
        selector: NativeSystemSelector::ToggleFullScreen,
        key_equivalent: Some(MacKeyEquivalent {
            key: "f".to_owned(),
            cmd: true,
            shift: false,
            option: false,
            control: true,
        }),
        enabled: true,
    });
    let view_menu = MacMenuSpec {
        title: "View".to_owned(),
        role: MacMenuRole::Standard,
        items: view_items,
    };

    let navigate_menu = MacMenuSpec {
        title: "Navigate".to_owned(),
        role: MacMenuRole::Standard,
        items: convert_static_entries(NAVIGATE_MENU, keymap),
    };

    let git_items = if key.git_active {
        convert_static_entries(GIT_ACTIVE_MENU, keymap)
    } else {
        vec![action_item(
            "Initialize Git Repository (git init)...",
            ActionId::GitInitRepo,
            keymap,
            false,
        )]
    };
    let git_menu = MacMenuSpec {
        title: "Git".to_owned(),
        role: MacMenuRole::Standard,
        items: git_items,
    };

    let window_menu = MacMenuSpec {
        title: "Window".to_owned(),
        role: MacMenuRole::WindowsMenu,
        items: vec![
            MacMenuItemSpec::SystemAction {
                title: "Minimize".to_owned(),
                selector: NativeSystemSelector::Minimize,
                key_equivalent: Some(MacKeyEquivalent {
                    key: "m".to_owned(),
                    cmd: true,
                    shift: false,
                    option: false,
                    control: false,
                }),
                // AppKit validates `performMiniaturize:` under `autoenablesItems = true`
                // (automatically disabling it in fullscreen without rebuilding `Window`).
                enabled: true,
            },
            MacMenuItemSpec::SystemAction {
                title: "Zoom".to_owned(),
                selector: NativeSystemSelector::Zoom,
                key_equivalent: None,
                enabled: true,
            },
            MacMenuItemSpec::Separator,
            MacMenuItemSpec::Submenu(MacMenuSpec {
                title: "Editor Tabs".to_owned(),
                role: MacMenuRole::Standard,
                items: convert_static_entries(WINDOW_EDITOR_TABS_SUBMENU, keymap),
            }),
            MacMenuItemSpec::Separator,
            MacMenuItemSpec::SystemAction {
                title: "Bring All to Front".to_owned(),
                selector: NativeSystemSelector::BringAllToFront,
                key_equivalent: None,
                enabled: true,
            },
        ],
    };

    let help_menu = MacMenuSpec {
        title: "Help".to_owned(),
        role: MacMenuRole::HelpMenu,
        items: vec![
            action_item(
                "Command Palette...",
                ActionId::CommandPalette,
                keymap,
                false,
            ),
            action_item(
                "Keymap Reference...",
                ActionId::OpenKeymapReference,
                keymap,
                false,
            ),
        ],
    };

    vec![
        app_menu,
        file_menu,
        edit_menu,
        view_menu,
        navigate_menu,
        git_menu,
        window_menu,
        help_menu,
    ]
}

/// Formats the centered macOS unified titlebar and native `NSWindow` title
/// (`active_title — project_name`, `active_title`, `project_name`, or `TextCrag`).
///
/// Dirty status is communicated natively by the `NSWindow` `documentEdited` close-button dot
/// and the tab modified indicator, keeping the titlebar free of redundant `— Edited` suffixes.
pub(crate) fn format_macos_window_title(
    project_root: Option<&Path>,
    active_title: Option<&str>,
) -> String {
    let project_name = project_root
        .and_then(Path::file_name)
        .map(std::ffi::OsStr::to_string_lossy)
        .filter(|s| !s.is_empty());
    let file_part = active_title.map(str::trim).filter(|s| !s.is_empty());

    match (file_part, project_name) {
        (Some(file), Some(proj)) => format!("{file} — {proj}"),
        (Some(file), None) => file.to_owned(),
        (None, Some(proj)) => proj.into_owned(),
        (None, None) => brand::APP_WINDOW_TITLE.to_owned(),
    }
}

/// Compares a cached macOS window title against `(project_root, active_title)` with zero
/// heap allocations on steady-state frames (for UTF-8 project directory names).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn macos_window_title_matches(
    cached: &str,
    project_root: Option<&Path>,
    active_title: Option<&str>,
) -> bool {
    let project_name = project_root
        .and_then(Path::file_name)
        .map(std::ffi::OsStr::to_string_lossy)
        .filter(|s| !s.is_empty());
    let file_part = active_title.map(str::trim).filter(|s| !s.is_empty());

    match (file_part, project_name) {
        (Some(file), Some(proj)) => cached
            .strip_prefix(file)
            .and_then(|rest| rest.strip_prefix(" — "))
            .is_some_and(|rest| rest == proj.as_ref()),
        (Some(file), None) => cached == file,
        (None, Some(proj)) => cached == proj.as_ref(),
        (None, None) => cached == brand::APP_WINDOW_TITLE,
    }
}
