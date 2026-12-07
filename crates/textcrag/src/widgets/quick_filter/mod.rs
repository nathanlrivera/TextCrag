//! Universal Quick Filter (type-to-filter) attachable to any focused tree or list:
//! just start typing to filter/highlight subword matches; 1st `Esc` clears query, 2nd `Esc` focuses editor.

use crate::theme::ThemePalette;
use crag_syntax::fuzzy_match;
use egui::{Event, FontId, Key, Rect, Stroke, Ui};

#[cfg(test)]
mod tests;

#[derive(Debug, Default, Clone)]
pub(crate) struct QuickFilterState {
    pub(crate) query: String,
    pub(crate) match_cursor: usize,
}

impl QuickFilterState {
    pub(crate) fn is_active(&self) -> bool {
        !self.query.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.query.clear();
        self.match_cursor = 0;
    }

    /// Consumes printable text / Backspace / Escape when the owning panel holds focus.
    /// Returns `true` if `Esc` was pressed while query was ALREADY empty (caller should focus Editor!).
    pub(crate) fn handle_input(&mut self, ctx: &egui::Context) -> bool {
        let mut focus_editor = false;
        ctx.input(|i| {
            let no_ctrl_alt = !i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.mac_cmd;
            for ev in &i.events {
                match ev {
                    Event::Text(t) if no_ctrl_alt => {
                        for ch in t.chars() {
                            if !ch.is_control() {
                                self.query.push(ch);
                                self.match_cursor = 0;
                            }
                        }
                    }
                    Event::Key {
                        key: Key::Backspace,
                        pressed: true,
                        ..
                    } => {
                        self.query.pop();
                        self.match_cursor = 0;
                    }
                    Event::Key {
                        key: Key::Escape,
                        pressed: true,
                        ..
                    } => {
                        if self.query.is_empty() {
                            focus_editor = true;
                        } else {
                            self.clear();
                        }
                    }
                    _ => {}
                }
            }
        });
        focus_editor
    }

    pub(crate) fn matches_item(&self, label: &str) -> bool {
        if self.query.is_empty() {
            return true;
        }
        fuzzy_match(&self.query, label).is_some()
    }

    /// Renders the top-left floating Quick Filter chip over the list rect.
    pub(crate) fn paint_chip(
        &self,
        ui: &Ui,
        container_rect: Rect,
        has_matches: bool,
        pal: &ThemePalette,
    ) {
        if self.query.is_empty() {
            return;
        }
        let text = format!("Search for: {}", self.query);
        let font = FontId::proportional(pal.m.font_sm);
        let text_col = if has_matches {
            pal.header_fg(true)
        } else {
            pal.error_color
        };
        let galley = ui.painter().layout_no_wrap(text, font, text_col);
        let pad = egui::vec2(8.0, 3.0);
        let chip_rect = Rect::from_min_size(
            container_rect.min + egui::vec2(6.0, 4.0),
            galley.size() + pad * 2.0,
        );
        let (chip_bg, chip_border) = if !has_matches && pal.is_high_contrast {
            (pal.popup_bg, pal.error_color)
        } else {
            (pal.header_focused, pal.tab_underline)
        };
        ui.painter().rect_filled(chip_rect, 2.0, chip_bg);
        ui.painter().rect_stroke(
            chip_rect,
            2.0,
            Stroke::new(1.0_f32, chip_border),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(chip_rect.min + pad, galley, text_col);
    }
}
