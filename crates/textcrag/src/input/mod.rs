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

    Some(KeyChord {
        mods: Modifiers {
            ctrl: mods.ctrl,
            alt: mods.alt,
            shift: mods.shift,
            cmd: mods.mac_cmd,
        },
        key: kc,
    })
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
                        Event::Key { pressed: true, .. } => {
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
