//! Action registry and 3 configurable keymap presets (`Crag Classic (Windows/Linux)`, `Crag Classic (macOS)`, `Standard (VS Code / Sublime Text style)`).

mod actions;
mod chord;
mod presets;

#[cfg(test)]
mod tests;

pub use actions::{all_actions, ActionId, ActionMeta};
pub use chord::{KeyChord, KeyCode, Modifiers};

use crate::config::KeymapPreset;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

/// UI focus scope used to resolve context-sensitive shortcut bindings (e.g. `Ctrl+D` in Panels vs Editor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyContext {
    Global,
    Editor,
    ToolWindow,
}

#[derive(Debug, Clone)]
pub struct KeymapRegistry {
    preset: KeymapPreset,
    chord_to_actions: HashMap<KeyChord, Vec<ActionId>>,
    action_to_chords: HashMap<ActionId, Vec<KeyChord>>,
    scoped_bindings: HashMap<(KeyContext, KeyChord), ActionId>,
}

fn default_preset_registry_for_platform(
    preset: KeymapPreset,
    is_macos: bool,
) -> &'static KeymapRegistry {
    static WIN_LINUX: OnceLock<KeymapRegistry> = OnceLock::new();
    static MACOS: OnceLock<KeymapRegistry> = OnceLock::new();
    static STANDARD_WIN_LINUX: OnceLock<KeymapRegistry> = OnceLock::new();
    static STANDARD_MACOS: OnceLock<KeymapRegistry> = OnceLock::new();

    let cell = match (preset, is_macos) {
        (KeymapPreset::ClassicIdeWindowsLinux, _) => &WIN_LINUX,
        (KeymapPreset::ClassicIdeMacOS, _) => &MACOS,
        (KeymapPreset::Standard, false) => &STANDARD_WIN_LINUX,
        (KeymapPreset::Standard, true) => &STANDARD_MACOS,
    };
    cell.get_or_init(|| {
        let mut reg = KeymapRegistry {
            preset,
            chord_to_actions: HashMap::new(),
            action_to_chords: HashMap::new(),
            scoped_bindings: HashMap::new(),
        };
        presets::populate_preset(&mut reg, preset, is_macos);
        reg
    })
}

impl KeymapRegistry {
    pub fn from_preset(preset: KeymapPreset, overrides: &HashMap<String, String>) -> Self {
        Self::from_preset_for_platform(preset, cfg!(target_os = "macos"), overrides)
    }

    pub fn from_preset_for_platform(
        preset: KeymapPreset,
        is_macos: bool,
        overrides: &HashMap<String, String>,
    ) -> Self {
        let mut reg = default_preset_registry_for_platform(preset, is_macos).clone();
        if overrides.is_empty() {
            return reg;
        }
        for meta in all_actions() {
            let key = format!("{:?}", meta.id);
            if let Some(chord_str) = overrides.get(&key) {
                let trimmed = chord_str.trim();
                if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
                    reg.unbind(meta.id);
                } else {
                    let parsed: Vec<KeyChord> = trimmed
                        .split(';')
                        .filter_map(|part| KeyChord::parse(part.trim()))
                        .collect();
                    if let Some((&first, rest)) = parsed.split_first() {
                        reg.bind(meta.id, first);
                        for &extra in rest {
                            reg.add_bind(meta.id, extra);
                        }
                    }
                }
            }
        }
        reg
    }

    pub fn preset(&self) -> KeymapPreset {
        self.preset
    }

    fn remove_global_bindings(&mut self, action: ActionId) {
        if let Some(old_chords) = self.action_to_chords.remove(&action) {
            for old_chord in old_chords {
                if let Some(actions) = self.chord_to_actions.get_mut(&old_chord) {
                    actions.retain(|&a| a != action);
                    if actions.is_empty() {
                        self.chord_to_actions.remove(&old_chord);
                    }
                }
            }
        }
    }

    /// Removes all global and scoped shortcut bindings for `action`.
    pub fn unbind(&mut self, action: ActionId) {
        self.remove_global_bindings(action);
        self.scoped_bindings.retain(|_, &mut a| a != action);
    }

    /// Replaces any existing global bindings for `action` with `chord`, evicting prior owners of `chord`.
    pub fn bind(&mut self, action: ActionId, chord: KeyChord) {
        self.remove_global_bindings(action);
        self.evict_chord(chord, action);
        self.scoped_bindings
            .retain(|&(_, c), &mut a| a != action && c != chord);
        self.action_to_chords.insert(action, vec![chord]);
        self.chord_to_actions.insert(chord, vec![action]);
    }

    /// Adds an additional global chord for `action` without clearing its existing chords.
    pub fn add_bind(&mut self, action: ActionId, chord: KeyChord) {
        self.evict_chord(chord, action);
        let list = self.action_to_chords.entry(action).or_default();
        if !list.contains(&chord) {
            list.push(chord);
        }
        let rev = self.chord_to_actions.entry(chord).or_default();
        if !rev.contains(&action) {
            rev.push(action);
        }
    }

    /// Binds a context-scoped shortcut that takes precedence over global bindings in `ctx`.
    pub fn bind_in_context(&mut self, ctx: KeyContext, action: ActionId, chord: KeyChord) {
        self.scoped_bindings.insert((ctx, chord), action);
    }

    fn evict_chord(&mut self, chord: KeyChord, keep_action: ActionId) {
        if let Some(prev_actions) = self.chord_to_actions.remove(&chord) {
            for prev_action in prev_actions {
                if prev_action != keep_action {
                    if let Some(chords) = self.action_to_chords.get_mut(&prev_action) {
                        chords.retain(|&c| c != chord);
                        if chords.is_empty() {
                            self.action_to_chords.remove(&prev_action);
                        }
                    }
                }
            }
        }
    }

    pub fn lookup(&self, chord: KeyChord) -> Option<ActionId> {
        self.chord_to_actions
            .get(&chord)
            .and_then(|actions| actions.first().copied())
    }

    pub fn lookup_in_context(&self, ctx: KeyContext, chord: KeyChord) -> Option<ActionId> {
        if let Some(&act) = self.scoped_bindings.get(&(ctx, chord)) {
            return Some(act);
        }
        self.lookup(chord)
    }

    pub fn shortcuts_for(&self, action: ActionId) -> &[KeyChord] {
        self.action_to_chords
            .get(&action)
            .map_or(&[], Vec::as_slice)
    }

    pub fn shortcut_for(&self, action: ActionId) -> Option<KeyChord> {
        self.shortcuts_for(action).first().copied()
    }

    pub fn shortcut_label(&self, action: ActionId) -> String {
        let chords = self.shortcuts_for(action);
        if !chords.is_empty() {
            return chords
                .iter()
                .map(KeyChord::display)
                .collect::<Vec<_>>()
                .join("; ");
        }
        let mut scoped: Vec<String> = self
            .scoped_bindings
            .iter()
            .filter(|&((_, _), &act)| act == action)
            .map(|((_, ch), _)| ch.display())
            .collect();
        scoped.sort();
        scoped.dedup();
        if !scoped.is_empty() {
            return scoped.join("; ");
        }
        String::new()
    }

    /// Reverse lookup for Settings -> Keymap -> "Search by Shortcut" and conflict detection.
    pub fn find_by_chord(&self, chord: KeyChord) -> Vec<ActionId> {
        let mut out = Vec::new();
        if let Some(actions) = self.chord_to_actions.get(&chord) {
            for &act in actions {
                if !out.contains(&act) {
                    out.push(act);
                }
            }
        }
        for (&(_, ch), &act) in &self.scoped_bindings {
            if ch == chord && !out.contains(&act) {
                out.push(act);
            }
        }
        out
    }

    /// Returns the default preset chords for `action` without custom overrides.
    pub fn default_chords_for(preset: KeymapPreset, action: ActionId) -> Vec<KeyChord> {
        default_preset_registry_for_platform(preset, cfg!(target_os = "macos"))
            .shortcuts_for(action)
            .to_vec()
    }
}
