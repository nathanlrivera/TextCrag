mod find_bar_and_replace;
mod gutters_folds_and_vcs;
mod helpers_and_layout;
mod keyboard_and_pointer;
mod live_log_and_regressions;

use super::*;
use crate::test_support::{collect_text_rects as collect_texts, key_ev};
use crag_core::{KeymapPreset, ThemeKind};
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::sync::OnceLock;

fn test_keymap() -> &'static KeymapRegistry {
    static KEYMAP: OnceLock<KeymapRegistry> = OnceLock::new();
    KEYMAP.get_or_init(|| KeymapRegistry::from_preset(KeymapPreset::Standard, &HashMap::new()))
}

fn test_pal(light: bool) -> ThemePalette {
    let th = if light {
        ThemeKind::LimestoneLight
    } else {
        ThemeKind::BasaltMonolith
    };
    ThemePalette::for_theme(th, 15.0)
}

fn raw(mut events: Vec<Event>, time: f64) -> RawInput {
    let has_mods = events
        .iter()
        .any(|ev| matches!(ev, Event::ModifiersChanged(_)));
    if !events.is_empty() && !has_mods {
        let modifiers = events
            .iter()
            .find_map(|ev| match ev {
                Event::Key { modifiers, .. }
                | Event::PointerButton { modifiers, .. }
                | Event::MouseWheel { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or(Modifiers::NONE);
        events.insert(0, Event::ModifiersChanged(modifiers));
    }
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
        focused: true,
        time: Some(time),
        events,
        ..Default::default()
    }
}

fn click_evs(pos: Pos2, button: PointerButton, modifiers: Modifiers) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers,
        },
        Event::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers,
        },
    ]
}

fn find_text(full: &egui::FullOutput, needle: &str) -> Option<Pos2> {
    let mut list = Vec::new();
    collect_texts(&full.shapes, &mut list);
    list.into_iter()
        .find(|(t, _)| t.contains(needle))
        .map(|(_, r)| r.center())
}

fn find_exact(full: &egui::FullOutput, exact: &str) -> Option<Pos2> {
    let mut list = Vec::new();
    collect_texts(&full.shapes, &mut list);
    list.into_iter()
        .find(|(t, _)| t == exact)
        .map(|(_, r)| r.center())
}
