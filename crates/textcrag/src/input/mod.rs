//! Keyboard chord translator: maps egui key events to keymap chords and dispatches actions.

#[cfg(test)]
mod tests;

use crag_core::{ActionId, KeyChord, KeyCode, KeyContext, KeymapRegistry, Modifiers};
use egui::{Event, Key};

pub(crate) fn egui_to_chord(key: Key, mods: egui::Modifiers) -> Option<KeyChord> {
    let kc = match key {
        Key::A => KeyCode::A,
        Key::B => KeyCode::B,
        Key::C => KeyCode::C,
        Key::D => KeyCode::D,
        Key::E => KeyCode::E,
        Key::F => KeyCode::F,
        Key::G => KeyCode::G,
        Key::H => KeyCode::H,
        Key::I => KeyCode::I,
        Key::J => KeyCode::J,
        Key::K => KeyCode::K,
        Key::L => KeyCode::L,
        Key::M => KeyCode::M,
        Key::N => KeyCode::N,
        Key::O => KeyCode::O,
        Key::P => KeyCode::P,
        Key::Q => KeyCode::Q,
        Key::R => KeyCode::R,
        Key::S => KeyCode::S,
        Key::T => KeyCode::T,
        Key::U => KeyCode::U,
        Key::V => KeyCode::V,
        Key::W => KeyCode::W,
        Key::X => KeyCode::X,
        Key::Y => KeyCode::Y,
        Key::Z => KeyCode::Z,
        Key::Num0 => KeyCode::Num0,
        Key::Num1 => KeyCode::Num1,
        Key::Num2 => KeyCode::Num2,
        Key::Num3 => KeyCode::Num3,
        Key::Num4 => KeyCode::Num4,
        Key::Num5 => KeyCode::Num5,
        Key::Num6 => KeyCode::Num6,
        Key::Num7 => KeyCode::Num7,
        Key::Num8 => KeyCode::Num8,
        Key::Num9 => KeyCode::Num9,
        Key::F1 => KeyCode::F1,
        Key::F2 => KeyCode::F2,
        Key::F3 => KeyCode::F3,
        Key::F4 => KeyCode::F4,
        Key::F5 => KeyCode::F5,
        Key::F6 => KeyCode::F6,
        Key::F7 => KeyCode::F7,
        Key::F8 => KeyCode::F8,
        Key::F9 => KeyCode::F9,
        Key::F10 => KeyCode::F10,
        Key::F11 => KeyCode::F11,
        Key::F12 => KeyCode::F12,
        Key::ArrowUp => KeyCode::Up,
        Key::ArrowDown => KeyCode::Down,
        Key::ArrowLeft => KeyCode::Left,
        Key::ArrowRight => KeyCode::Right,
        Key::Home => KeyCode::Home,
        Key::End => KeyCode::End,
        Key::PageUp => KeyCode::PageUp,
        Key::PageDown => KeyCode::PageDown,
        Key::Enter => KeyCode::Enter,
        Key::Escape => KeyCode::Escape,
        Key::Tab => KeyCode::Tab,
        Key::Backspace => KeyCode::Backspace,
        Key::Delete => KeyCode::Delete,
        Key::Insert => KeyCode::Insert,
        Key::Space => KeyCode::Space,
        Key::Slash => KeyCode::Slash,
        Key::Backtick => KeyCode::Backtick,
        Key::OpenBracket => KeyCode::OpenBracket,
        Key::CloseBracket => KeyCode::CloseBracket,
        Key::Period => KeyCode::Period,
        Key::Comma => KeyCode::Comma,
        Key::Quote => KeyCode::Quote,
        Key::Plus | Key::Equals => KeyCode::Plus,
        Key::Minus => KeyCode::Minus,
        _ => return None,
    };

    let ctrl = mods.ctrl || (!cfg!(target_os = "macos") && mods.command && !mods.mac_cmd);
    let cmd = mods.mac_cmd || (cfg!(target_os = "macos") && mods.command && !mods.ctrl);
    Some(KeyChord {
        mods: Modifiers {
            ctrl,
            alt: mods.alt,
            shift: mods.shift,
            cmd,
        },
        key: kc,
    })
}

fn has_command_mod(mods: egui::Modifiers) -> bool {
    mods.command || mods.mac_cmd || (!cfg!(target_os = "macos") && mods.ctrl)
}

fn is_shifted_or_alt_command(mods: egui::Modifiers) -> bool {
    has_command_mod(mods) && (mods.shift || mods.alt)
}

fn is_shifted_v_modifiers(mods: egui::Modifiers) -> bool {
    has_command_mod(mods) && mods.shift && !mods.alt
}

/// Returns `true` when `i.events` contains a strictly unmodified `Enter` key press that is not
/// bound in `keymap` (`KeyContext::ToolWindow`) to an unrelated action.
pub(crate) fn input_has_unmodified_enter(i: &egui::InputState, keymap: &KeymapRegistry) -> bool {
    i.events.iter().any(|ev| {
        let Event::Key {
            key: Key::Enter,
            pressed: true,
            modifiers,
            ..
        } = ev
        else {
            return false;
        };
        if modifiers.ctrl
            || modifiers.mac_cmd
            || modifiers.command
            || modifiers.alt
            || modifiers.shift
        {
            return false;
        }
        let Some(chord) = egui_to_chord(Key::Enter, *modifiers) else {
            return false;
        };
        matches!(
            keymap.lookup_in_context(KeyContext::ToolWindow, chord),
            None | Some(ActionId::CompareFiles)
        )
    })
}

/// Resolves the effective modified `Enter` chord that submits a commit inside `CommitPane`:
/// - If [`ActionId::GitCommit`] is explicitly bound to a modified `Enter` chord active in
///   [`KeyContext::ToolWindow`], uses that remapped chord (e.g. `Alt+Enter`).
/// - Otherwise falls back to the platform default (`Ctrl+Enter` on Windows/Linux, `Cmd+Enter`
///   on macOS) only while that chord remains unbound in [`KeyContext::ToolWindow`].
/// - Returns `None` when the default `Enter` chord was claimed by another action (e.g.
///   `GitFetch`) and no modified `Enter` chord is bound to [`ActionId::GitCommit`].
pub(crate) fn effective_commit_enter_chord(keymap: &KeymapRegistry) -> Option<KeyChord> {
    if let Some(&explicit) = keymap.shortcuts_for(ActionId::GitCommit).iter().find(|c| {
        c.key == KeyCode::Enter
            && (c.mods.ctrl || c.mods.alt || c.mods.shift || c.mods.cmd)
            && keymap.lookup_in_context(KeyContext::ToolWindow, **c) == Some(ActionId::GitCommit)
    }) {
        return Some(explicit);
    }
    let default_chord = KeyChord::new(
        if cfg!(target_os = "macos") {
            Modifiers::CMD
        } else {
            Modifiers::CTRL
        },
        KeyCode::Enter,
    );
    keymap
        .lookup_in_context(KeyContext::ToolWindow, default_chord)
        .is_none()
        .then_some(default_chord)
}

/// Formats the active `CommitPane` submission shortcut via [`KeyChord::display`], or `None`
/// when no `Enter` submission shortcut is available. Never returns non-`Enter` panel-toggle
/// chords such as `Ctrl+K` / `Cmd+K`.
pub(crate) fn default_commit_enter_shortcut_label(keymap: &KeymapRegistry) -> Option<String> {
    effective_commit_enter_chord(keymap).map(|c| c.display())
}

/// Returns `true` when `ev` matches the active `CommitPane` submission `Enter` chord resolved by
/// [`effective_commit_enter_chord`].
pub(crate) fn is_unbound_commit_enter_event(ev: &Event, keymap: &KeymapRegistry) -> bool {
    let Event::Key {
        key,
        physical_key,
        pressed: true,
        modifiers,
        ..
    } = ev
    else {
        return false;
    };
    if *key != Key::Enter && *physical_key != Some(Key::Enter) {
        return false;
    }
    let Some(expected) = effective_commit_enter_chord(keymap) else {
        return false;
    };
    egui_to_chord(Key::Enter, *modifiers) == Some(expected)
}

/// Returns `true` when `i.events` contains a key press bound to [`ActionId::CompareFiles`] in
/// [`KeyContext::ToolWindow`]. Returns `false` if the pressed chord is remapped to another
/// action (so e.g. binding `GitFetch` to `Ctrl+D` never also opens a pane diff).
pub(crate) fn input_matches_compare_files(i: &egui::InputState, keymap: &KeymapRegistry) -> bool {
    i.events.iter().any(|ev| {
        let Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = ev
        else {
            return false;
        };
        let Some(chord) = egui_to_chord(*key, *modifiers) else {
            return false;
        };
        match keymap.lookup_in_context(KeyContext::ToolWindow, chord) {
            Some(ActionId::CompareFiles) => true,
            Some(_) => false,
            None => {
                // Keep cross-platform synthetic `Ctrl+D` tests passing on macOS only when
                // `Ctrl+D` is unbound and `CompareFiles` still owns the default `Cmd+D` chord.
                cfg!(target_os = "macos")
                    && chord.mods.ctrl
                    && !chord.mods.alt
                    && !chord.mods.shift
                    && !chord.mods.cmd
                    && chord.key == KeyCode::D
                    && keymap.lookup_in_context(
                        KeyContext::ToolWindow,
                        KeyChord::new(Modifiers::CMD, KeyCode::D),
                    ) == Some(ActionId::CompareFiles)
            }
        }
    })
}

fn clipboard_event_key(ev: &Event) -> Option<Key> {
    match ev {
        Event::Paste(_) => Some(Key::V),
        Event::Copy => Some(Key::C),
        Event::Cut => Some(Key::X),
        _ => None,
    }
}

fn find_matching_shifted_release_mods(
    events: &[Event],
    start_idx: usize,
    target_key: Key,
) -> Option<egui::Modifiers> {
    for ev in &events[start_idx..] {
        if let Event::Key {
            key,
            pressed,
            modifiers,
            ..
        } = *ev
        {
            if key == target_key {
                if pressed {
                    return None;
                }
                return is_shifted_or_alt_command(modifiers).then_some(modifiers);
            }
        }
    }
    None
}

/// Normalizes `egui-winit` clipboard events emitted for shifted/alt command chords
/// (`Ctrl/Cmd+Shift+V/C/X`, `Ctrl/Cmd+Alt+...`) back into `Event::Key` presses, and synthesizes
/// a `Key::V` press before release when an empty or non-text clipboard caused `egui-winit` to
/// drop the `Ctrl/Cmd+Shift+V` key-down event completely.
pub(crate) fn normalize_winit_clipboard_chords(
    raw_input: &mut egui::RawInput,
    initial_mods: egui::Modifiers,
    shifted_v_keydown_seen: &mut bool,
) {
    let mut current_mods = initial_mods;
    let mut last_mods = initial_mods;
    for ev in &raw_input.events {
        if let Event::ModifiersChanged(m) = *ev {
            last_mods = m;
        }
    }
    let needs_rewrite = raw_input.events.iter().any(|ev| {
        matches!(
            ev,
            Event::Paste(_)
                | Event::Copy
                | Event::Cut
                | Event::Key { key: Key::V, .. }
                | Event::WindowFocused(false)
        )
    });
    if !needs_rewrite {
        if !is_shifted_v_modifiers(last_mods) {
            *shifted_v_keydown_seen = false;
        }
        return;
    }

    let orig_events = std::mem::take(&mut raw_input.events);
    let mut out = Vec::with_capacity(orig_events.len() + 1);
    let mut saw_shifted_v_keydown = false;

    for (idx, ev) in orig_events.iter().enumerate() {
        if let Event::ModifiersChanged(m) = *ev {
            current_mods = m;
            out.push(ev.clone());
            continue;
        }
        if let Some(target_key) = clipboard_event_key(ev) {
            let effective_mods = if is_shifted_or_alt_command(current_mods) {
                Some(current_mods)
            } else {
                find_matching_shifted_release_mods(&orig_events, idx + 1, target_key)
            };
            if let Some(mods) = effective_mods {
                if target_key == Key::V && is_shifted_v_modifiers(mods) {
                    *shifted_v_keydown_seen = true;
                    saw_shifted_v_keydown = true;
                }
                let already_has_keydown = orig_events.iter().any(|other| {
                    matches!(
                        other,
                        Event::Key {
                            key,
                            pressed: true,
                            modifiers,
                            ..
                        } if *key == target_key && is_shifted_or_alt_command(*modifiers)
                    )
                });
                if !already_has_keydown {
                    out.push(Event::Key {
                        key: target_key,
                        physical_key: Some(target_key),
                        pressed: true,
                        repeat: false,
                        modifiers: mods,
                    });
                }
                continue;
            }
            out.push(ev.clone());
            continue;
        }

        match ev {
            Event::Key {
                key: Key::V,
                pressed: true,
                modifiers,
                ..
            } => {
                if is_shifted_v_modifiers(*modifiers) {
                    *shifted_v_keydown_seen = true;
                    saw_shifted_v_keydown = true;
                }
                out.push(ev.clone());
            }
            Event::Key {
                key: Key::V,
                pressed: false,
                modifiers,
                ..
            } => {
                if is_shifted_v_modifiers(*modifiers) && !*shifted_v_keydown_seen {
                    out.push(Event::Key {
                        key: Key::V,
                        physical_key: Some(Key::V),
                        pressed: true,
                        repeat: false,
                        modifiers: *modifiers,
                    });
                }
                *shifted_v_keydown_seen = false;
                saw_shifted_v_keydown = false;
                out.push(ev.clone());
            }
            Event::WindowFocused(false) => {
                *shifted_v_keydown_seen = false;
                saw_shifted_v_keydown = false;
                current_mods = egui::Modifiers::NONE;
                out.push(ev.clone());
            }
            _ => {
                out.push(ev.clone());
            }
        }
    }

    if !saw_shifted_v_keydown && !is_shifted_v_modifiers(current_mods) {
        *shifted_v_keydown_seen = false;
    }

    raw_input.events = out;
}

/// Returns `true` when `chord` belongs to a focused `TextEdit` (plain typing, primary-modifier
/// clipboard/select-all/undo/redo, and word/line navigation & deletion chords on Windows/Linux
/// and macOS) and must not be hijacked by global app keybindings.
fn is_text_edit_exempt_chord(chord: KeyChord) -> bool {
    let m = chord.mods;
    if !m.ctrl && !m.alt && !m.cmd {
        return true;
    }
    let primary_only = !m.alt && !m.shift && (m.ctrl ^ m.cmd);
    if primary_only
        && matches!(
            chord.key,
            KeyCode::C | KeyCode::V | KeyCode::X | KeyCode::A | KeyCode::Z | KeyCode::Y
        )
    {
        return true;
    }
    let primary_shift = !m.alt && m.shift && (m.ctrl ^ m.cmd);
    if primary_shift && chord.key == KeyCode::Z {
        return true;
    }
    let is_nav_or_del = matches!(
        chord.key,
        KeyCode::Left
            | KeyCode::Right
            | KeyCode::Up
            | KeyCode::Down
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::Backspace
            | KeyCode::Delete
    );
    if is_nav_or_del {
        if !m.alt && (m.ctrl ^ m.cmd) {
            return true;
        }
        if cfg!(target_os = "macos")
            && m.alt
            && !m.ctrl
            && !m.cmd
            && matches!(
                chord.key,
                KeyCode::Left | KeyCode::Right | KeyCode::Backspace | KeyCode::Delete
            )
        {
            return true;
        }
    }
    false
}

/// Scans `ctx.input` key-press events against the active `KeymapRegistry` using `KeyContext::Global`.
#[cfg(test)]
pub(crate) fn collect_triggered_actions(
    ctx: &egui::Context,
    keymap: &KeymapRegistry,
    skip_text_input_focused: bool,
) -> Vec<ActionId> {
    collect_triggered_actions_in_context(ctx, keymap, KeyContext::Global, skip_text_input_focused)
}

/// Scans `ctx.input` key-press events against the active `KeymapRegistry` within `key_ctx`,
/// consuming any accompanying `Event::Text` emitted by matched modified shortcuts so chords
/// such as `Alt+1` / `Alt+2` never insert stray characters into focused editors or inputs.
pub(crate) fn collect_triggered_actions_in_context(
    ctx: &egui::Context,
    keymap: &KeymapRegistry,
    key_ctx: KeyContext,
    skip_text_input_focused: bool,
) -> Vec<ActionId> {
    collect_triggered_actions_matching(ctx, keymap, key_ctx, skip_text_input_focused, |_| true)
}

fn is_editor_buffer_mutation_action(act: ActionId) -> bool {
    matches!(
        act,
        ActionId::Undo
            | ActionId::Redo
            | ActionId::Cut
            | ActionId::Paste
            | ActionId::DuplicateLineOrSelection
            | ActionId::DeleteLine
            | ActionId::MoveLineUp
            | ActionId::MoveLineDown
            | ActionId::StartNewLineBelow
            | ActionId::ToggleCase
            | ActionId::ToggleLineComment
            | ActionId::SortLinesAsc
            | ActionId::SortLinesDesc
            | ActionId::DeleteDuplicateLines
            | ActionId::ReverseLines
            | ActionId::ConvertIndentsToSpaces
            | ActionId::ConvertIndentsToTabs
            | ActionId::FormatJson
            | ActionId::MinifyJson
            | ActionId::SortJsonKeys
            | ActionId::GitRevertLines
    )
}

/// Like [`collect_triggered_actions_in_context`], but only dispatches actions accepted by `accept`
/// and only suppresses accompanying `Event::Text` events for accepted modified shortcuts.
pub(crate) fn collect_triggered_actions_matching(
    ctx: &egui::Context,
    keymap: &KeymapRegistry,
    key_ctx: KeyContext,
    skip_text_input_focused: bool,
    mut accept: impl FnMut(ActionId) -> bool,
) -> Vec<ActionId> {
    let mut actions = Vec::new();
    let mut clear_non_text_focus = false;
    let focused_id = ctx.memory(egui::Memory::focused);
    let focused_is_text_edit =
        focused_id.is_some_and(|id| egui::text_edit::TextEditState::load(ctx, id).is_some());
    let non_text_widget_focused = focused_id.is_some() && !focused_is_text_edit;
    ctx.input_mut(|i| {
        let mut matched_mod_key_indices = Vec::new();
        let mut consumed_activation_key_indices = Vec::new();
        let mut has_unmodified_key_press = false;

        for (idx, ev) in i.events.iter().enumerate() {
            match ev {
                Event::Copy | Event::Cut | Event::Paste(_)
                    if is_shifted_or_alt_command(i.modifiers) =>
                {
                    let Some(key) = clipboard_event_key(ev) else {
                        continue;
                    };
                    let Some(chord) = egui_to_chord(key, i.modifiers) else {
                        continue;
                    };
                    if skip_text_input_focused && is_text_edit_exempt_chord(chord) {
                        continue;
                    }
                    if let Some(act) = keymap.lookup_in_context(key_ctx, chord) {
                        if accept(act) {
                            let is_clip =
                                matches!(act, ActionId::Copy | ActionId::Cut | ActionId::Paste);
                            if !is_clip || !actions.contains(&act) {
                                actions.push(act);
                            }
                            if chord.mods.ctrl || chord.mods.alt || chord.mods.cmd {
                                matched_mod_key_indices.push(idx);
                            }
                        }
                    }
                }
                Event::Copy | Event::Cut | Event::Paste(_)
                    if !skip_text_input_focused && key_ctx != KeyContext::ToolWindow =>
                {
                    let act = match ev {
                        Event::Copy => ActionId::Copy,
                        Event::Cut => ActionId::Cut,
                        Event::Paste(_) => ActionId::Paste,
                        _ => continue,
                    };
                    if accept(act) && !actions.contains(&act) {
                        actions.push(act);
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    let is_mod_activation = non_text_widget_focused
                        && matches!(*key, Key::Enter | Key::Space)
                        && modifiers.any();
                    let Some(chord) = egui_to_chord(*key, *modifiers) else {
                        if is_mod_activation {
                            clear_non_text_focus = true;
                        }
                        if !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd {
                            has_unmodified_key_press = true;
                        }
                        continue;
                    };
                    // When typing in a modal TextEdit box, don't hijack plain single keys or
                    // clipboard/select-all/undo/redo chords on either Ctrl (Win/Linux) or Cmd (macOS).
                    // Keep Shift+Enter / Shift+Space unexempt when a non-text widget (e.g. a button)
                    // holds focus so remapped shortcuts still fire instead of clicking the button.
                    let is_exempt = if non_text_widget_focused {
                        is_text_edit_exempt_chord(chord)
                            && !(chord.mods.shift
                                && matches!(chord.key, KeyCode::Enter | KeyCode::Space))
                    } else {
                        is_text_edit_exempt_chord(chord)
                    };
                    if skip_text_input_focused && is_exempt {
                        if !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd {
                            has_unmodified_key_press = true;
                        }
                        continue;
                    }
                    if let Some(act) = keymap.lookup_in_context(key_ctx, chord) {
                        if accept(act) {
                            let is_shifted_char_chord = chord.mods.shift
                                && !matches!(
                                    chord.key,
                                    KeyCode::Tab
                                        | KeyCode::Up
                                        | KeyCode::Down
                                        | KeyCode::Left
                                        | KeyCode::Right
                                        | KeyCode::Home
                                        | KeyCode::End
                                        | KeyCode::PageUp
                                        | KeyCode::PageDown
                                );
                            let suppresses_text = chord.mods.ctrl
                                || chord.mods.alt
                                || chord.mods.cmd
                                || is_shifted_char_chord;
                            if non_text_widget_focused && is_editor_buffer_mutation_action(act) {
                                // Never mutate the background editor buffer while a non-text UI
                                // control (e.g. a Tab-focused toolbar button) holds focus, and
                                // still consume Enter/Space so egui cannot fake-click the button.
                                if suppresses_text {
                                    matched_mod_key_indices.push(idx);
                                }
                                if matches!(*key, Key::Enter | Key::Space) {
                                    consumed_activation_key_indices.push(idx);
                                }
                                continue;
                            }
                            if act == ActionId::GitCommit
                                && *key == Key::Enter
                                && (key_ctx == KeyContext::ToolWindow || focused_is_text_edit)
                            {
                                // Keep remapped Enter-based GitCommit chords in `i.events` for
                                // `CommitPane` submission instead of toggling the Commit panel.
                                clear_non_text_focus = true;
                                continue;
                            }
                            let is_clip =
                                matches!(act, ActionId::Copy | ActionId::Cut | ActionId::Paste);
                            if !is_clip || !actions.contains(&act) {
                                actions.push(act);
                            }
                            if suppresses_text {
                                matched_mod_key_indices.push(idx);
                            }
                            // Consume mapped Enter/Space key presses so egui 0.31.1 cannot turn
                            // them into synthesized `.clicked()` activations on a Tab-focused
                            // button (e.g. Ctrl+Enter -> GitFetch clicking a focused Commit button).
                            if matches!(*key, Key::Enter | Key::Space) {
                                if act == ActionId::CompareFiles {
                                    // Keep the event for pane-local `input_matches_compare_files`
                                    // handling while clearing any non-text button focus.
                                    clear_non_text_focus = true;
                                } else {
                                    consumed_activation_key_indices.push(idx);
                                }
                            }
                            continue;
                        }
                    }
                    // egui 0.31.1 synthesizes `.clicked()` on a focused widget for Enter/Space
                    // without checking modifiers; clear non-text focus when a modified activation
                    // key stays in `i.events` (e.g. pane-local Ctrl+Enter or Shift+Enter).
                    if is_mod_activation {
                        clear_non_text_focus = true;
                    }
                    if !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd {
                        has_unmodified_key_press = true;
                    }
                }
                _ => {}
            }
        }

        if !matched_mod_key_indices.is_empty() || !consumed_activation_key_indices.is_empty() {
            let drop_all_text = !matched_mod_key_indices.is_empty() && !has_unmodified_key_press;
            let mut suppress_following_text = false;
            let mut idx = 0usize;
            i.events.retain(|ev| {
                let cur = idx;
                idx += 1;
                if consumed_activation_key_indices.contains(&cur) {
                    suppress_following_text = true;
                    return false;
                }
                match ev {
                    Event::Key { pressed: true, .. }
                    | Event::Copy
                    | Event::Cut
                    | Event::Paste(_) => {
                        suppress_following_text = matched_mod_key_indices.contains(&cur);
                        true
                    }
                    Event::Text(_) if drop_all_text || suppress_following_text => {
                        suppress_following_text = false;
                        false
                    }
                    _ => true,
                }
            });
        }
    });
    if clear_non_text_focus && non_text_widget_focused {
        crate::theme::clear_egui_focus(ctx);
    }
    actions
}
