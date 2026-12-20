//! Keymap settings tab: preset selector, live shortcut capture, action filter, and rebinding UI.

use super::model::KeymapConflictChecker;
use super::SettingsDialog;
use crate::input::egui_to_chord;
use crate::theme::{compact_button, ThemePalette};
use crate::widgets::icons::{icon_button, UiIcon};
use crate::widgets::menu_and_bars::menu_row;
use crag_core::{AppConfig, KeymapPreset, KeymapRegistry};
use egui::{Color32, Event, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2};

impl SettingsDialog {
    /// Captures a live key press when "Search by Shortcut" or "Rebind Action" is active.
    /// Returns `true` if `cfg` / `keymap` changed.
    pub(super) fn capture_keymap_shortcut(
        &mut self,
        ctx: &egui::Context,
        cfg: &mut AppConfig,
        keymap: &mut KeymapRegistry,
    ) -> bool {
        let mut changed = false;
        ctx.input(|i| {
            for ev in &i.events {
                if let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = ev
                {
                    if *key == Key::Escape {
                        self.listening_find_shortcut = false;
                        self.rebinding_action = None;
                        return;
                    }
                    if let Some(chord) = egui_to_chord(*key, *modifiers) {
                        if self.listening_find_shortcut {
                            self.found_shortcut_filter = Some(chord);
                            self.listening_find_shortcut = false;
                        } else if let Some(act) = self.rebinding_action.take() {
                            self.conflict_notice =
                                KeymapConflictChecker::rebind_action(cfg, keymap, act, chord);
                            changed = true;
                        }
                    }
                }
            }
        });
        changed
    }

    /// Renders the Keymap tab inside the right pane of [`SettingsDialog`].
    /// Returns `true` if any keymap setting was modified.
    pub(super) fn show_keymap_tab(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        keymap: &mut KeymapRegistry,
        pal: &ThemePalette,
    ) -> bool {
        let mut changed = false;

        // Pinned Keymap Preset & Filter controls above the scrollable action table
        ui.horizontal_wrapped(|ui| {
            ui.label("Keymap Preset:");
            egui::ComboBox::from_id_salt("km_preset")
                .selected_text(cfg.keymap_preset.label())
                .show_ui(ui, |ui| {
                    for &km in KeymapPreset::all() {
                        if menu_row(ui, Some(cfg.keymap_preset == km), km.label(), "", pal) {
                            cfg.keymap_preset = km;
                            *keymap = KeymapRegistry::from_preset(
                                cfg.keymap_preset,
                                &cfg.custom_shortcuts,
                            );
                            changed = true;
                        }
                    }
                });
            if !cfg.custom_shortcuts.is_empty()
                && compact_button(ui, "Reset Custom", false, pal).clicked()
            {
                cfg.custom_shortcuts.clear();
                *keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
                changed = true;
            }
        });
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            let input_w = (ui.available_width() * 0.44).clamp(140.0, 230.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.keymap_filter)
                    .desired_width(input_w)
                    .hint_text("Search action name..."),
            );
            let find_lbl = if self.listening_find_shortcut {
                "Press any shortcut... (Esc cancel)"
            } else {
                "Search by Shortcut"
            };
            if compact_button(ui, find_lbl, self.listening_find_shortcut, pal).clicked() {
                self.listening_find_shortcut = !self.listening_find_shortcut;
                if self.listening_find_shortcut {
                    self.rebinding_action = None;
                }
                self.found_shortcut_filter = None;
            }
            if let Some(ch) = self.found_shortcut_filter {
                ui.label(
                    egui::RichText::new(format!("Filter: {}", ch.display()))
                        .size(pal.m.font_sm)
                        .color(pal.warn_color),
                );
                if icon_button(
                    ui,
                    UiIcon::Close,
                    pal.text_muted,
                    None,
                    "Clear shortcut filter",
                    pal,
                ) {
                    self.found_shortcut_filter = None;
                }
            }
        });

        if let Some(act) = self.rebinding_action {
            ui.label(
                egui::RichText::new(format!(
                    "Press new shortcut for `{act:?}` (Esc to cancel)..."
                ))
                .size(pal.m.font_sm)
                .color(pal.warn_color)
                .strong(),
            );
        } else if let Some(ref notice) = self.conflict_notice {
            ui.label(
                egui::RichText::new(notice)
                    .size(pal.m.font_sm)
                    .color(pal.warn_color),
            );
        }
        ui.add_space(8.0);

        let list_h = ui.available_height().max(80.0);
        let eff_filter =
            KeymapConflictChecker::effective_filter(&self.keymap_filter, &self.search_query);
        let visible_actions = KeymapConflictChecker::filtered_actions(
            keymap,
            self.found_shortcut_filter,
            &eff_filter,
        );
        let row_h = (pal.m.row_h + 2.0).round();
        egui::Frame::NONE
            .fill(pal.editor_bg)
            .stroke(Stroke::new(1.0_f32, pal.border_dark))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical()
                    .id_salt("keymap_actions_scroll")
                    .auto_shrink([false, false])
                    .max_height((list_h - 2.0).max(60.0))
                    .show_rows(ui, row_h, visible_actions.len(), |ui, row_range| {
                        for meta in &visible_actions[row_range] {
                            let is_rebinding = self.rebinding_action == Some(meta.id);
                            let row_w = ui.available_width().max(260.0);
                            let (row_rect, row_resp) =
                                ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                            let ptr_in_row = ui.rect_contains_pointer(row_rect);
                            if is_rebinding {
                                ui.painter().rect_filled(row_rect, 0.0, pal.header_focused);
                            } else if ptr_in_row || row_resp.hovered() {
                                ui.painter().rect_filled(row_rect, 0.0, pal.stripe_hover);
                            }

                            let action_key = format!("{:?}", meta.id);
                            let is_customized = cfg.custom_shortcuts.contains_key(&action_key);
                            let sc = keymap.shortcut_label(meta.id);
                            let btn_h = (pal.m.row_h - 6.0).max(18.0);
                            let mut right_edge = row_rect.max.x - 10.0;

                            // Helper to paint a compact inline action button right-to-left
                            let paint_row_btn = |ui: &mut egui::Ui,
                                                 right_x: &mut f32,
                                                 lbl: &str,
                                                 id_tag: &str,
                                                 highlight: bool|
                             -> bool {
                                let g = ui.painter().layout_no_wrap(
                                    lbl.to_string(),
                                    FontId::proportional(pal.m.font_xs),
                                    if highlight {
                                        ThemePalette::contrast_fg_on(pal.tree_sel_focused)
                                    } else {
                                        pal.text_primary
                                    },
                                );
                                let bw = (g.size().x + 10.0).max(42.0 * pal.m.scale);
                                let br = Rect::from_center_size(
                                    Pos2::new(*right_x - bw * 0.5, row_rect.center().y),
                                    Vec2::new(bw, btn_h),
                                );
                                *right_x = br.min.x - 4.0;
                                let resp = ui.interact(
                                    br,
                                    ui.scope_id().with((id_tag, meta.id)),
                                    Sense::click(),
                                );
                                let fill = if highlight {
                                    pal.tree_sel_focused
                                } else if resp.hovered() {
                                    pal.stripe_hover
                                } else {
                                    pal.button_bg
                                };
                                let stroke = if highlight || resp.hovered() {
                                    Stroke::new(1.0_f32, pal.tab_underline)
                                } else {
                                    Stroke::new(1.0_f32, pal.border_light)
                                };
                                ui.painter().rect_filled(br, 2.0, fill);
                                ui.painter()
                                    .rect_stroke(br, 2.0, stroke, egui::StrokeKind::Inside);
                                ui.painter().galley(
                                    Pos2::new(
                                        br.center().x - g.size().x * 0.5,
                                        br.center().y - g.size().y * 0.5,
                                    ),
                                    g,
                                    Color32::TRANSPARENT,
                                );
                                resp.clicked()
                            };

                            // Right-to-left buttons: Rebind, optional Unbind, optional Reset
                            let rebind_lbl = if is_rebinding {
                                "Listening..."
                            } else {
                                "Rebind"
                            };
                            if paint_row_btn(
                                ui,
                                &mut right_edge,
                                rebind_lbl,
                                "km_rebind",
                                is_rebinding,
                            ) {
                                self.rebinding_action = Some(meta.id);
                                self.listening_find_shortcut = false;
                                self.conflict_notice = None;
                            }
                            if !sc.is_empty()
                                && paint_row_btn(ui, &mut right_edge, "Unbind", "km_unbind", false)
                            {
                                KeymapConflictChecker::unbind_action(cfg, keymap, meta.id);
                                self.conflict_notice = None;
                                changed = true;
                            }
                            if is_customized
                                && paint_row_btn(ui, &mut right_edge, "Reset", "km_reset", false)
                            {
                                KeymapConflictChecker::reset_action(cfg, keymap, meta.id);
                                self.conflict_notice = None;
                                changed = true;
                            }

                            // Styled keycap pill to left of action buttons
                            let pill_right = right_edge - 4.0;
                            let left_limit_x = if sc.is_empty() {
                                let none_g = ui.painter().layout_no_wrap(
                                    "(none)".to_string(),
                                    FontId::proportional(pal.m.font_xs),
                                    pal.row_muted_fg(is_rebinding, true),
                                );
                                let nw = none_g.size().x;
                                ui.painter().galley(
                                    Pos2::new(
                                        pill_right - nw - 2.0,
                                        row_rect.center().y - none_g.size().y * 0.5,
                                    ),
                                    none_g,
                                    Color32::TRANSPARENT,
                                );
                                pill_right - nw - 14.0
                            } else {
                                let sc_g = ui.painter().layout_no_wrap(
                                    sc,
                                    FontId::proportional(pal.m.font_xs),
                                    pal.text_accent,
                                );
                                let pill_w = sc_g.size().x + 12.0;
                                let pill_h = (pal.m.row_h - 6.0).max(18.0);
                                let pill_r = Rect::from_center_size(
                                    Pos2::new(pill_right - pill_w * 0.5, row_rect.center().y),
                                    Vec2::new(pill_w, pill_h),
                                );
                                ui.painter().rect_filled(pill_r, 3.0, pal.chrome_bg);
                                ui.painter().rect_stroke(
                                    pill_r,
                                    3.0,
                                    Stroke::new(1.0_f32, pal.border_light),
                                    egui::StrokeKind::Inside,
                                );
                                ui.painter().galley(
                                    Pos2::new(
                                        pill_r.center().x - sc_g.size().x * 0.5,
                                        pill_r.center().y - sc_g.size().y * 0.5,
                                    ),
                                    sc_g,
                                    Color32::TRANSPARENT,
                                );
                                pill_r.min.x - 10.0
                            };

                            // Clipped [Category] Action Name on the left
                            let text_max_x = left_limit_x.max(row_rect.min.x + 44.0);
                            let text_clip = Rect::from_min_max(
                                Pos2::new(row_rect.min.x + 12.0, row_rect.min.y),
                                Pos2::new(text_max_x, row_rect.max.y),
                            )
                            .intersect(ui.clip_rect());
                            let p = ui.painter().with_clip_rect(text_clip);
                            let cat_txt = format!("[{}]", meta.category);
                            let cat_col = if is_rebinding {
                                pal.header_fg(true)
                            } else {
                                pal.text_muted
                            };
                            let name_col = if is_rebinding {
                                pal.header_fg(true)
                            } else {
                                pal.text_primary
                            };
                            let cat_g = p.layout_no_wrap(
                                cat_txt,
                                FontId::proportional(pal.m.font_sm),
                                cat_col,
                            );
                            let cat_w = cat_g.size().x;
                            p.galley(
                                Pos2::new(
                                    row_rect.min.x + 12.0,
                                    row_rect.center().y - cat_g.size().y * 0.5,
                                ),
                                cat_g,
                                Color32::TRANSPARENT,
                            );
                            p.text(
                                Pos2::new(row_rect.min.x + 18.0 + cat_w, row_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                meta.name,
                                FontId::proportional(pal.m.font_md),
                                name_col,
                            );
                        }
                    });
            });

        changed
    }
}
