//! Shared popup chrome helpers and `Help -> About TextCrag` dialog.

mod about;

pub(crate) use about::AboutDialog;

use crate::theme::{font_ui_medium, keep_popups_above_modal, paint_modal_scrim, ThemePalette};
use crate::widgets::icons::{paint_icon, UiIcon};
use egui::{Color32, CornerRadius, FontId, Margin, Pos2, Rect, Sense, Stroke, Ui, Vec2};

pub(crate) fn clicked_outside_window(
    ctx: &egui::Context,
    win_rect: Rect,
    just_opened: bool,
) -> bool {
    if just_opened || egui::Popup::is_any_open(ctx) {
        return false;
    }
    ctx.input(|i| i.pointer.any_pressed())
        && ctx
            .pointer_interact_pos()
            .is_some_and(|p| !win_rect.contains(p))
}

/// Paints a quiet popup header bar with Medium title, shortcut hint,
/// and a right-aligned `×` close button. Returns `true` if the close button was clicked.
pub(crate) fn paint_popup_header(ui: &mut Ui, title: &str, hint: &str, pal: &ThemePalette) -> bool {
    let w = ui.available_width().max(200.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, pal.m.header_h), Sense::hover());
    if pal.is_high_contrast {
        ui.painter().rect_filled(rect, 0.0, pal.header_focused);
    }
    ui.painter().line_segment(
        [
            Pos2::new(rect.min.x, rect.max.y - 0.5),
            Pos2::new(rect.max.x, rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_hairline),
    );

    // Right-aligned close (`×`) button
    let btn_sz = (pal.m.header_h - 8.0).clamp(18.0, 26.0);
    let close_r = Rect::from_center_size(
        Pos2::new(rect.max.x - 10.0 - btn_sz * 0.5, rect.center().y),
        Vec2::splat(btn_sz),
    );
    let close_resp = ui
        .interact(
            close_r,
            ui.scope_id().with(("popup_hdr_close", title)),
            Sense::click(),
        )
        .on_hover_text("Close (Esc)");
    if close_resp.hovered() {
        ui.painter().rect_filled(
            close_r,
            CornerRadius::same(pal.control_radius),
            pal.stripe_hover,
        );
    }
    paint_icon(
        ui.painter(),
        close_r.center(),
        (pal.m.icon_sz - 3.0).max(11.0),
        UiIcon::Close,
        pal.header_icon_fg(true, close_resp.hovered()),
    );

    let hint_col = if pal.is_high_contrast {
        pal.row_muted_fg(true, true)
    } else {
        pal.text_muted
    };
    let hint_font = FontId::monospace(pal.m.font_xs);
    let hint_right = close_r.min.x - 8.0;
    let hint_left = if hint.is_empty() {
        hint_right
    } else {
        let g = ui
            .painter()
            .layout_no_wrap(hint.to_string(), hint_font, hint_col);
        let hw = g.size().x;
        let x = (hint_right - hw).max(rect.min.x + 24.0);
        ui.painter().galley(
            Pos2::new(x, rect.center().y - g.size().y * 0.5),
            g,
            Color32::TRANSPARENT,
        );
        x - 10.0
    };

    let title_max_x = hint_left.max(rect.min.x + 24.0);
    let title_clip = Rect::from_min_max(rect.min, Pos2::new(title_max_x, rect.max.y));
    ui.painter()
        .with_clip_rect(title_clip.intersect(ui.clip_rect()))
        .text(
            Pos2::new(rect.min.x + 16.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            font_ui_medium(pal.m.font_md),
            pal.header_fg(true),
        );

    close_resp.clicked()
}

pub(crate) fn popup_frame(ctx: &egui::Context, pal: &ThemePalette) -> egui::Frame {
    egui::Frame::window(ctx.global_style().as_ref())
        .fill(pal.popup_bg)
        .stroke(Stroke::new(1.0_f32, pal.border_control))
        .corner_radius(CornerRadius::same(pal.popup_radius))
        .shadow(pal.popup_shadow())
        .inner_margin(Margin::same(0))
}

pub(crate) fn dialog_frame(ctx: &egui::Context, pal: &ThemePalette) -> egui::Frame {
    egui::Frame::window(ctx.global_style().as_ref())
        .fill(pal.popup_bg)
        .stroke(Stroke::new(1.0_f32, pal.border_control))
        .corner_radius(CornerRadius::same(pal.popup_radius))
        .shadow(pal.popup_shadow())
        .inner_margin(Margin::same(16))
}

/// Outcome returned by a single frame of [`ModalDialog::show`].
pub(crate) struct ModalOutcome<R> {
    /// `true` when the user pressed `Escape` or clicked the title-bar `×` close button.
    pub(crate) dismissed: bool,
    /// Outer window rectangle reported by `egui` for this frame.
    pub(crate) window_rect: Option<Rect>,
    /// Value produced by the modal content closure when the window rendered.
    pub(crate) inner: Option<R>,
}

/// Centered `Order::Foreground` modal dialog chrome with a focused header bar (including a
/// working `×` close button), screen-constrained width, padded body, and `Escape`-to-cancel.
pub(crate) struct ModalDialog<'a> {
    id: egui::Id,
    title: &'a str,
    base_width: f32,
}

impl<'a> ModalDialog<'a> {
    pub(crate) fn new(
        id_salt: impl std::hash::Hash + std::fmt::Debug,
        title: &'a str,
        base_width: f32,
    ) -> Self {
        Self {
            id: egui::Id::unique(id_salt),
            title,
            base_width,
        }
    }

    /// Renders the modal window and its themed title bar, invoking `content` inside the padded
    /// dialog body. Combine with [`paint_modal_footer`] for standard right-aligned action buttons.
    pub(crate) fn show<R>(
        self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        content: impl FnOnce(&mut Ui) -> R,
    ) -> ModalOutcome<R> {
        paint_modal_scrim(ctx, self.title, pal);
        let mut dismissed =
            !egui::Popup::is_any_open(ctx) && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let safe_screen = ctx.content_rect().shrink(12.0);
        let max_w = (safe_screen.width() - 4.0).max(260.0);
        let target_w = (self.base_width * pal.m.scale).round().min(max_w);
        let mut inner = None;

        let win_resp = egui::Window::new(self.title)
            .id(self.id)
            .order(egui::Order::Foreground)
            .title_bar(false)
            .fade_in(false)
            .collapsible(false)
            .resizable(false)
            .constrain_to(safe_screen)
            .min_width(target_w)
            .max_width(target_w)
            .default_width(target_w)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(popup_frame(ctx, pal))
            .show(ctx, |ui| {
                if paint_popup_header(ui, self.title, "", pal) {
                    dismissed = true;
                }
                egui::Frame::NONE
                    .inner_margin(Margin::symmetric(20, 18))
                    .show(ui, |ui| {
                        ui.set_width((target_w - 40.0).max(180.0));
                        inner = Some(content(ui));
                    });
            });

        if let Some(ref wr) = win_resp {
            keep_popups_above_modal(ctx, wr.response.layer_id, None);
        }
        ModalOutcome {
            dismissed,
            window_rect: win_resp.map(|ir| ir.response.rect),
            inner,
        }
    }
}

/// Renders a modal footer separator above a right-aligned row of action buttons.
pub(crate) fn paint_modal_footer<R>(ui: &mut Ui, add_buttons: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(16.0);
    ui.separator();
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            add_buttons(ui)
        })
        .inner
    })
    .inner
}

/// Renders a unified bordered `editor_bg` search input with integrated search icon
/// and focus-driven accent border without layout shifts.
pub(crate) fn popup_search_box(
    ui: &mut Ui,
    query: &mut String,
    hint: &str,
    request_focus: &mut bool,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    pal: &ThemePalette,
) -> egui::Response {
    let edit_id = ui.make_persistent_id(id_salt);
    let focused = ui.ctx().memory(|m| m.has_focus(edit_id));
    let stroke_col = if focused {
        pal.tab_underline
    } else {
        pal.border_control
    };
    egui::Frame::NONE
        .fill(pal.surface_raised)
        .corner_radius(CornerRadius::same(pal.control_radius))
        .inner_margin(Margin::symmetric(10, 7))
        .stroke(Stroke::new(1.0_f32, stroke_col))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let ic_sz = (pal.m.icon_sz - 1.0).max(13.0);
                let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(ic_sz + 2.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ic_r.center(),
                    ic_sz,
                    UiIcon::Search,
                    pal.text_muted,
                );
                let resp = ui.add(
                    egui::TextEdit::singleline(query)
                        .id(edit_id)
                        .frame(egui::Frame::NONE)
                        .font(FontId::proportional(pal.m.font_md))
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                );
                if *request_focus {
                    resp.request_focus();
                    *request_focus = false;
                }
                resp
            })
            .inner
        })
        .inner
}

#[cfg(test)]
mod tests;
