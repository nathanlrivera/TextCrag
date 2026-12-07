//! `Help -> About TextCrag` dialog.

use super::{paint_modal_footer, ModalDialog};
use crate::theme::{dialog_button, ThemePalette};
use egui::{FontId, Pos2, Rect, Sense, Vec2};

/// `Help -> About TextCrag` dialog.
#[derive(Debug, Default)]
pub(crate) struct AboutDialog {
    pub(crate) open: bool,
    pub(crate) last_window_rect: Option<Rect>,
}

impl AboutDialog {
    pub(crate) fn show(&mut self, ctx: &egui::Context, pal: &ThemePalette) -> Option<String> {
        if !self.open {
            return None;
        }

        let summary = format!(
            "TextCrag {}\n\"{}\"\nTextCrag is a native Rust editor with project navigation, structural editing and an integrated Git workflow.\n{} · License: {}\nRepository: {}\nOS: {} ({})",
            crate::brand::APP_VERSION,
            crate::brand::APP_TAGLINE,
            crate::brand::APP_COPYRIGHT,
            crate::brand::APP_LICENSE,
            crate::brand::APP_REPOSITORY_URL,
            std::env::consts::OS,
            std::env::consts::ARCH
        );

        let outcome =
            ModalDialog::new("about_textcrag_dialog", "About TextCrag", 540.0).show(ctx, pal, |ui| {
                ui.horizontal(|ui| {
                    // Sculpted Basalt Monolith vector emblem (HiDPI-crisp across all themes)
                    let emblem_sz = (56.0 * pal.m.scale).round();
                    let (emblem_r, _) =
                        ui.allocate_exact_size(Vec2::splat(emblem_sz), Sense::hover());
                    crate::brand::paint_brand_emblem(ui.painter(), emblem_r);

                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let wm_font = (pal.m.font_lg + 3.0).round();
                            let wm_sz = crate::brand::measure_brand_wordmark(ui.painter(), wm_font);
                            let (wm_r, _) = ui.allocate_exact_size(wm_sz, Sense::hover());
                            crate::brand::paint_brand_wordmark_left(
                                ui.painter(),
                                Pos2::new(wm_r.min.x, wm_r.center().y),
                                wm_font,
                                false,
                                pal,
                            );
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(crate::brand::APP_VERSION)
                                    .font(FontId::proportional(pal.m.font_sm))
                                    .color(pal.text_muted),
                            );
                        });
                        ui.label(
                            egui::RichText::new(crate::brand::APP_TAGLINE)
                                .size(pal.m.font_md)
                                .color(pal.text_accent),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(crate::brand::APP_SUBTITLE)
                                .size(pal.m.font_sm)
                                .color(pal.text_primary),
                        );
                        ui.add_space(3.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "Runtime: Native Rust ({}/{})",
                                std::env::consts::OS,
                                std::env::consts::ARCH
                            ))
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{} · {} License",
                                crate::brand::APP_COPYRIGHT,
                                crate::brand::APP_LICENSE,
                            ))
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                        );
                        ui.add_space(2.0);
                        ui.hyperlink_to(
                            egui::RichText::new("github.com/nathanlrivera/TextCrag")
                                .size(pal.m.font_sm)
                                .color(pal.text_accent),
                            crate::brand::APP_REPOSITORY_URL,
                        );
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(
                                "Third-party licenses & notices: see THIRD-PARTY-NOTICES.md and licenses/ (including THIRD-PARTY-LICENSES.html and rust/COPYRIGHT-library.html) in the release package.",
                            )
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                        );
                    });
                });

                paint_modal_footer(ui, |ui| {
                    let mut clicked_close = false;
                    let mut copy_info = None;
                    if dialog_button(ui, "Close", true, pal).clicked() {
                        clicked_close = true;
                    }
                    if dialog_button(ui, "Copy", false, pal).clicked() {
                        copy_info = Some(summary.clone());
                    }
                    (clicked_close, copy_info)
                })
            });

        if let Some(rect) = outcome.window_rect {
            self.last_window_rect = Some(rect);
        }

        let (clicked_close, copy_info) = outcome.inner.unwrap_or((false, None));
        if outcome.dismissed || clicked_close {
            self.open = false;
        }
        copy_info
    }
}
