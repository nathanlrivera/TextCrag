//! Unified macOS window titlebar (`38px` flush behind the native traffic lights),
//! replacing the in-window Windows/Linux menu bar when `NSApp.mainMenu` is active.

use crate::theme::{
    font_ui_medium, measure_shortcut_keycaps_width, paint_shortcut_keycaps, ThemePalette,
};
use crate::widgets::icons::{paint_icon, UiIcon};
use crag_core::{ActionId, KeymapRegistry};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};

/// Standard macOS unified titlebar height (`38px` centers the red/yellow/green traffic lights).
pub(crate) const MACOS_TITLEBAR_HEIGHT: f32 = 38.0;

/// Horizontal inset reserved on the left for macOS traffic light buttons when windowed.
const TRAFFIC_LIGHT_INSET_X: f32 = 78.0;

/// Borrowed inputs for rendering the unified macOS titlebar.
pub(crate) struct MacTitlebarContext<'a> {
    pub(crate) title: &'a str,
    pub(crate) keymap: &'a KeymapRegistry,
    pub(crate) window_focused: bool,
    pub(crate) is_fullscreen: bool,
    pub(crate) pal: &'a ThemePalette,
}

/// Interactive outcomes emitted by the unified macOS titlebar.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MacTitlebarOutput {
    pub(crate) open_search_all: bool,
    pub(crate) double_clicked: bool,
}

/// Renders the unified macOS titlebar with traffic-light clearance on the left,
/// centered window title, right-aligned `Search All...` quick-trigger pill, and
/// native drag-to-move / double-click-to-zoom interaction.
pub(crate) fn show_macos_titlebar(ui: &mut Ui, ctx: &MacTitlebarContext<'_>) -> MacTitlebarOutput {
    let mut out = MacTitlebarOutput::default();
    let pal = ctx.pal;
    let bar_rect = ui.max_rect();

    // Subtle 1px bottom hairline separating titlebar chrome from content
    ui.painter().line_segment(
        [
            Pos2::new(bar_rect.min.x, bar_rect.max.y - 0.5),
            Pos2::new(bar_rect.max.x, bar_rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );

    let left_inset = if ctx.is_fullscreen {
        14.0
    } else {
        TRAFFIC_LIGHT_INSET_X
    };
    let right_inset = (12.0 * pal.m.scale).round();

    // Compute right-aligned Search All quick-trigger chip bounds first so the drag region
    // and centered title never overlap the interactive chip.
    let sc = ctx.keymap.shortcut_label(ActionId::SearchAll);
    let chip_h = (MACOS_TITLEBAR_HEIGHT - 12.0).max(24.0);
    let lbl_font = FontId::proportional(pal.m.font_xs);
    let lbl_g =
        ui.painter()
            .layout_no_wrap("Search All...".to_string(), lbl_font, Color32::PLACEHOLDER);
    let sc_w = measure_shortcut_keycaps_width(ui.painter(), &sc, pal);
    let sc_gap = if sc_w > 0.0 { 10.0 } else { 0.0 };
    let ic_sz = (pal.m.icon_sz - 3.0).max(11.0);
    let chip_w = (10.0 + ic_sz + 7.0 + lbl_g.size().x + sc_gap + sc_w + 8.0).round();

    let show_chip = bar_rect.width() > left_inset + chip_w + 180.0;
    let chip_rect = if show_chip {
        let min_x = (bar_rect.max.x - right_inset - chip_w).round();
        let min_y = (bar_rect.center().y - chip_h * 0.5).round();
        Some(Rect::from_min_size(
            Pos2::new(min_x, min_y),
            Vec2::new(chip_w, chip_h),
        ))
    } else {
        None
    };

    // Interactive drag / double-click background spanning the titlebar excluding the chip
    let drag_max_x = chip_rect.map_or(bar_rect.max.x - right_inset, |r| r.min.x - 8.0);
    if drag_max_x > bar_rect.min.x + left_inset {
        let drag_rect = Rect::from_min_max(
            Pos2::new(bar_rect.min.x + left_inset, bar_rect.min.y),
            Pos2::new(drag_max_x, bar_rect.max.y - 1.0),
        );
        let drag_resp = ui.interact(
            drag_rect,
            ui.id().with("macos_titlebar_drag"),
            Sense::click_and_drag(),
        );
        if drag_resp.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag_resp.double_clicked_by(egui::PointerButton::Primary) {
            out.double_clicked = true;
        }
    }

    // Centered native macOS window title (clamped inside the safe zone between traffic lights & chip)
    let safe_left = bar_rect.min.x + left_inset + 8.0;
    let safe_right = drag_max_x - 8.0;
    let max_title_w = (safe_right - safe_left).max(0.0);
    if max_title_w > 24.0 && !ctx.title.is_empty() {
        let title_col = if ctx.window_focused {
            pal.text_primary
        } else {
            pal.text_muted
        };
        let title_font = font_ui_medium(pal.m.font_sm);
        let title_g = ui
            .painter()
            .layout_no_wrap(ctx.title.to_owned(), title_font, title_col);
        let ideal_x = (bar_rect.center().x - title_g.size().x * 0.5).round();
        let clamped_x = ideal_x.min(safe_right - title_g.size().x).max(safe_left);
        let title_y = (bar_rect.center().y - title_g.size().y * 0.5).round();
        let clip = Rect::from_min_max(
            Pos2::new(safe_left, bar_rect.min.y),
            Pos2::new(safe_right, bar_rect.max.y - 1.0),
        );
        ui.painter()
            .with_clip_rect(clip)
            .galley(Pos2::new(clamped_x, title_y), title_g, title_col);
    }

    // Right-aligned Search All quick-trigger chip
    if let Some(rect) = chip_rect {
        let resp = ui
            .interact(
                rect,
                ui.id().with("macos_titlebar_search_all"),
                Sense::click(),
            )
            .on_hover_text("Search All Files & Actions");
        let fill = if resp.hovered() {
            pal.stripe_hover
        } else {
            pal.chip_bg
        };
        let stroke = if resp.hovered() {
            Stroke::new(1.0_f32, pal.border_control)
        } else {
            Stroke::new(1.0_f32, pal.chip_border)
        };
        let rad = CornerRadius::same(pal.control_radius);
        ui.painter().rect_filled(rect, rad, fill);
        ui.painter()
            .rect_stroke(rect, rad, stroke, egui::StrokeKind::Inside);
        let fg = if resp.hovered() {
            pal.text_primary
        } else {
            pal.text_muted
        };
        let ic_center = Pos2::new(rect.min.x + 10.0 + ic_sz * 0.5, rect.center().y);
        paint_icon(ui.painter(), ic_center, ic_sz, UiIcon::Search, fg);
        ui.painter().galley(
            Pos2::new(
                ic_center.x + ic_sz * 0.5 + 7.0,
                (rect.center().y - lbl_g.size().y * 0.5).round(),
            ),
            lbl_g,
            fg,
        );
        if !sc.is_empty() {
            let _ =
                paint_shortcut_keycaps(ui.painter(), rect.max.x - 6.0, rect.center().y, &sc, pal);
        }
        if resp.clicked() {
            out.open_search_all = true;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{click_at, find_text_pos, make_ctx, raw_input_sized, run_frame};
    use crag_core::{KeymapPreset, ThemeKind};
    use std::collections::HashMap;

    #[test]
    fn macos_titlebar_renders_title_and_triggers_search_all_click() {
        let ctx = make_ctx();
        let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
        let keymap =
            KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());

        let (out1, res1) = run_frame(&ctx, raw_input_sized(1200.0, 600.0, vec![]), |ctx| {
            let mut res = MacTitlebarOutput::default();
            egui::TopBottomPanel::top("macos_titlebar")
                .exact_height(MACOS_TITLEBAR_HEIGHT)
                .frame(egui::Frame::NONE.fill(pal.chrome_bg))
                .show(ctx, |ui| {
                    res = show_macos_titlebar(
                        ui,
                        &MacTitlebarContext {
                            title: "main.rs  —  TextCrag",
                            keymap: &keymap,
                            window_focused: true,
                            is_fullscreen: false,
                            pal: &pal,
                        },
                    );
                });
            res
        });
        assert!(!res1.open_search_all);
        assert!(find_text_pos(&out1, "main.rs  —  TextCrag").is_some());
        let search_pos = find_text_pos(&out1, "Search All...").expect("Search All chip");

        let (_out2, res2) = run_frame(
            &ctx,
            raw_input_sized(1200.0, 600.0, click_at(search_pos)),
            |ctx| {
                let mut res = MacTitlebarOutput::default();
                egui::TopBottomPanel::top("macos_titlebar")
                    .exact_height(MACOS_TITLEBAR_HEIGHT)
                    .frame(egui::Frame::NONE.fill(pal.chrome_bg))
                    .show(ctx, |ui| {
                        res = show_macos_titlebar(
                            ui,
                            &MacTitlebarContext {
                                title: "main.rs  —  TextCrag",
                                keymap: &keymap,
                                window_focused: true,
                                is_fullscreen: false,
                                pal: &pal,
                            },
                        );
                    });
                res
            },
        );
        assert!(res2.open_search_all);
    }
}
