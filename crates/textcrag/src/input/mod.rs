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

/// Normalizes `egui-winit 0.31.1` clipboard events emitted for shifted/alt command chords
/// (`Ctrl/Cmd+Shift+V/C/X`, `Ctrl/Cmd+Alt+...`) back into `Event::Key` presses, and synthesizes
/// a `Key::V` press before release when an empty or non-text clipboard caused `egui-winit` to
/// drop the `Ctrl/Cmd+Shift+V` key-down event completely.
pub(crate) fn normalize_winit_clipboard_chords(
    raw_input: &mut egui::RawInput,
    shifted_v_keydown_seen: &mut bool,
) {
    let frame_mods = raw_input.modifiers;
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
        if !is_shifted_v_modifiers(frame_mods) {
            *shifted_v_keydown_seen = false;
        }
        return;
    }

    let orig_events = std::mem::take(&mut raw_input.events);
    let mut out = Vec::with_capacity(orig_events.len() + 1);
    let mut saw_shifted_v_keydown = false;

    for (idx, ev) in orig_events.iter().enumerate() {
        if let Some(target_key) = clipboard_event_key(ev) {
            let effective_mods = if is_shifted_or_alt_command(frame_mods) {
                Some(frame_mods)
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
                out.push(ev.clone());
            }
            _ => {
                out.push(ev.clone());
            }
        }
    }

    if !saw_shifted_v_keydown && !is_shifted_v_modifiers(frame_mods) {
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
    ctx.input_mut(|i| {
        let mut matched_mod_key_indices = Vec::new();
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
                    let Some(chord) = egui_to_chord(*key, *modifiers) else {
                        if !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd {
                            has_unmodified_key_press = true;
                        }
                        continue;
                    };
                    // When typing in a modal TextEdit box, don't hijack plain single keys or
                    // clipboard/select-all/undo/redo chords on either Ctrl (Win/Linux) or Cmd (macOS).
                    if skip_text_input_focused && is_text_edit_exempt_chord(chord) {
                        if !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd {
                            has_unmodified_key_press = true;
                        }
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
                            continue;
                        }
                    }
                    if !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd {
                        has_unmodified_key_press = true;
                    }
                }
                _ => {}
            }
        }

        if !matched_mod_key_indices.is_empty() {
            if !has_unmodified_key_press {
                i.events.retain(|ev| !matches!(ev, Event::Text(_)));
            } else {
                let mut suppress_following_text = false;
                let mut idx = 0usize;
                i.events.retain(|ev| {
                    let cur = idx;
                    idx += 1;
                    match ev {
                        Event::Key { pressed: true, .. }
                        | Event::Copy
                        | Event::Cut
                        | Event::Paste(_) => {
                            suppress_following_text = matched_mod_key_indices.contains(&cur);
                            true
                        }
                        Event::Text(_) if suppress_following_text => {
                            suppress_following_text = false;
                            false
                        }
                        _ => true,
                    }
                });
            }
        }
    });
    actions
}
