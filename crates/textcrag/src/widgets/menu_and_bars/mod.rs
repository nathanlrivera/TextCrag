//! Top Menu Bar (`File  Edit  View  Navigate  Git  Window  Help`),
//! Breadcrumb Navigation Bar, and Interactive Footer Status Bar.

mod bars;
mod breadcrumbs;
mod menu_bar;
mod titlebar;

#[cfg(test)]
mod tests;

pub(crate) use bars::{show_navigation_bar, show_status_bar, StatusBarAction, StatusBarContext};
pub(crate) use menu_bar::{
    show_menu_bar, MenuBarContext, MenuBarOutput, MenuEntry, CONVERT_INDENTS_SUBMENU, FIND_SUBMENU,
    FOLDING_SUBMENU, GIT_ACTIVE_MENU, JSON_SUBMENU, NAVIGATE_MENU, PANELS_SUBMENU,
    SORT_LINES_SUBMENU, WINDOW_EDITOR_TABS_SUBMENU,
};
pub(crate) use titlebar::{
    show_macos_titlebar, MacTitlebarContext, MacTitlebarOutput, MACOS_TITLEBAR_HEIGHT,
};

use crate::theme::ThemePalette;
use crate::widgets::icons::{paint_file_icon, paint_icon, UiIcon};
use crag_syntax::LanguageId;
use egui::{Color32, CornerRadius, FontId, Pos2, Sense, Stroke, Ui, Vec2};

/// Renders a crisp horizontal menu group divider with generous vertical air (`4px` above & below)
/// and horizontal inset so divider lines never graze adjacent menu item text.
pub(crate) fn menu_separator(ui: &mut Ui, pal: &ThemePalette) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let min_w = (276.0 * pal.m.scale).max(256.0);
    let row_w = ui.available_width().max(min_w);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, 11.0), Sense::hover());
    let y = rect.center().y.round() + 0.5;
    ui.painter().line_segment(
        [
            Pos2::new(rect.min.x + 10.0, y),
            Pos2::new(rect.max.x - 10.0, y),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );
}

/// Renders a crisp dropdown menu row with left checkmark gutter,
/// readable `pal.m.font_md` label, right-aligned muted shortcut, and rounded blue hover pill.
pub(crate) fn menu_row(
    ui: &mut Ui,
    checked: Option<bool>,
    label: &str,
    shortcut: &str,
    pal: &ThemePalette,
) -> bool {
    ui.spacing_mut().item_spacing.y = 0.0;
    let min_w = (276.0 * pal.m.scale).max(256.0);
    let h = pal.m.row_h.round();
    let gutter_w = (30.0 * pal.m.scale).round();
    let right_pad = (16.0 * pal.m.scale).round();

    let lbl_font = FontId::proportional(pal.m.font_md);
    let sc_font = FontId::proportional(pal.m.font_sm);
    let lbl_g = ui
        .painter()
        .layout_no_wrap(label.to_string(), lbl_font, Color32::PLACEHOLDER);
    let sc_g = (!shortcut.is_empty()).then(|| {
        ui.painter()
            .layout_no_wrap(shortcut.to_string(), sc_font, Color32::PLACEHOLDER)
    });
    let sc_w = sc_g.as_ref().map_or(0.0, |g| g.size().x + 28.0);
    let row_w = ui
        .available_width()
        .max(min_w)
        .max(gutter_w + lbl_g.size().x + sc_w + right_pad + 10.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, h), Sense::click());

    let hovered = resp.hovered();
    if hovered {
        let pill = rect.shrink2(Vec2::new(6.0, 1.0));
        ui.painter().rect_filled(
            pill,
            CornerRadius::same(pal.control_radius),
            pal.tree_sel_focused,
        );
    }

    let text_col = pal.row_fg(hovered, true, pal.text_primary);
    let sc_col = pal.row_muted_fg(hovered, true);

    if checked == Some(true) {
        paint_icon(
            ui.painter(),
            Pos2::new(rect.min.x + 4.0 + (gutter_w - 4.0) * 0.5, rect.center().y),
            pal.m.icon_sz * 0.85,
            UiIcon::CommitCheck,
            text_col,
        );
    }

    ui.painter().galley(
        Pos2::new(
            rect.min.x + gutter_w,
            rect.center().y - lbl_g.size().y * 0.5,
        ),
        lbl_g,
        text_col,
    );

    if let Some(g) = sc_g {
        ui.painter().galley(
            Pos2::new(
                rect.max.x - right_pad - g.size().x,
                rect.center().y - g.size().y * 0.5,
            ),
            g,
            sc_col,
        );
    }

    resp.clicked()
}

/// Renders a muted section header inside a dropdown/context menu aligned to `gutter_w`.
pub(crate) fn menu_header(ui: &mut Ui, title: &str, pal: &ThemePalette) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let min_w = (276.0 * pal.m.scale).max(256.0);
    let h = (pal.m.row_h - 2.0).max(24.0);
    let gutter_w = (30.0 * pal.m.scale).round();
    let row_w = ui.available_width().max(min_w);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, h), Sense::hover());
    ui.painter().text(
        Pos2::new(rect.min.x + gutter_w, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(pal.m.font_xs),
        pal.text_muted,
    );
}

/// Renders a menu row with a crisp left vector icon or language file icon inside `gutter_w`.
pub(crate) fn menu_icon_row(
    ui: &mut Ui,
    icon: Option<(UiIcon, Color32)>,
    file_lang: Option<LanguageId>,
    label: &str,
    shortcut: &str,
    pal: &ThemePalette,
) -> bool {
    ui.spacing_mut().item_spacing.y = 0.0;
    let min_w = (276.0 * pal.m.scale).max(256.0);
    let h = pal.m.row_h.round();
    let gutter_w = (30.0 * pal.m.scale).round();
    let right_pad = (16.0 * pal.m.scale).round();

    let lbl_font = FontId::proportional(pal.m.font_md);
    let sc_font = FontId::proportional(pal.m.font_sm);
    let lbl_g = ui
        .painter()
        .layout_no_wrap(label.to_string(), lbl_font, Color32::PLACEHOLDER);
    let sc_g = (!shortcut.is_empty()).then(|| {
        ui.painter()
            .layout_no_wrap(shortcut.to_string(), sc_font, Color32::PLACEHOLDER)
    });
    let sc_w = sc_g.as_ref().map_or(0.0, |g| g.size().x + 28.0);
    let row_w = ui
        .available_width()
        .max(min_w)
        .max(gutter_w + lbl_g.size().x + sc_w + right_pad + 10.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, h), Sense::click());

    let hovered = resp.hovered();
    if hovered {
        let pill = rect.shrink2(Vec2::new(6.0, 1.0));
        ui.painter().rect_filled(
            pill,
            CornerRadius::same(pal.control_radius),
            pal.tree_sel_focused,
        );
    }

    let text_col = pal.row_fg(hovered, true, pal.text_primary);
    let sc_col = pal.row_muted_fg(hovered, true);
    let ic_center = Pos2::new(rect.min.x + 4.0 + (gutter_w - 4.0) * 0.5, rect.center().y);
    if let Some((ic, col)) = icon {
        paint_icon(
            ui.painter(),
            ic_center,
            (pal.m.icon_sz - 2.0).max(13.0),
            ic,
            if hovered && col != pal.folder_color {
                text_col
            } else {
                col
            },
        );
    } else if let Some(lang) = file_lang {
        paint_file_icon(
            ui.painter(),
            ic_center,
            (pal.m.icon_sz - 2.0).max(13.0),
            lang,
            pal,
        );
    }

    ui.painter().galley(
        Pos2::new(
            rect.min.x + gutter_w,
            rect.center().y - lbl_g.size().y * 0.5,
        ),
        lbl_g,
        text_col,
    );

    if let Some(g) = sc_g {
        ui.painter().galley(
            Pos2::new(
                rect.max.x - right_pad - g.size().x,
                rect.center().y - g.size().y * 0.5,
            ),
            g,
            sc_col,
        );
    }

    resp.clicked()
}

/// Renders a submenu row with exact `0px` identical left whitespace (`gutter_w`),
/// height (`pal.m.row_h + 2`), rounded inset hover/open highlight, and crisp `ChevronRight` as `menu_row`.
pub(crate) fn menu_submenu(
    ui: &mut Ui,
    title: &str,
    pal: &ThemePalette,
    add_contents: impl FnOnce(&mut Ui),
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let min_w = (276.0 * pal.m.scale).max(256.0);
    let h = pal.m.row_h.round();
    let gutter_w = (30.0 * pal.m.scale).round();
    let right_pad = (16.0 * pal.m.scale).round();
    let lbl_font = FontId::proportional(pal.m.font_md);
    let lbl_g =
        ui.painter()
            .layout_no_wrap(title.to_string(), lbl_font.clone(), Color32::PLACEHOLDER);
    let row_w = ui
        .available_width()
        .max(min_w)
        .max(gutter_w + lbl_g.size().x + right_pad + 28.0);

    ui.set_min_width(row_w);
    let prev_style = (**ui.style()).clone();
    {
        let style = ui.style_mut();
        style.spacing.item_spacing.y = 0.0;
        style.spacing.button_padding = Vec2::ZERO;
        style.spacing.interact_size = Vec2::new(row_w, h);
        style.visuals.button_frame = false;
        style.visuals.override_text_color = Some(Color32::TRANSPARENT);
        style.visuals.widgets.inactive.fg_stroke.color = Color32::TRANSPARENT;
        style.visuals.widgets.hovered.fg_stroke.color = Color32::TRANSPARENT;
        style.visuals.widgets.active.fg_stroke.color = Color32::TRANSPARENT;
        style.visuals.widgets.open.fg_stroke.color = Color32::TRANSPARENT;
    }
    let mut submenu_open = false;
    let inner_resp = ui.menu_button(
        egui::RichText::new(title)
            .font(lbl_font)
            .color(Color32::TRANSPARENT),
        |sub_ui| {
            submenu_open = true;
            if sub_ui.visuals().override_text_color == Some(Color32::TRANSPARENT)
                || sub_ui.visuals().widgets.inactive.fg_stroke.color == Color32::TRANSPARENT
            {
                *sub_ui.style_mut() = prev_style.clone();
            }
            sub_ui.spacing_mut().item_spacing.y = 0.0;
            add_contents(sub_ui);
        },
    );
    *ui.style_mut() = prev_style;
    ui.spacing_mut().item_spacing.y = 0.0;
    let resp = inner_resp.response;
    let is_open = submenu_open || inner_resp.inner.is_some();

    let highlighted = resp.hovered() || is_open;
    if highlighted {
        let pill = resp.rect.shrink2(Vec2::new(6.0, 1.0));
        ui.painter().rect_filled(
            pill,
            CornerRadius::same(pal.control_radius),
            pal.tree_sel_focused,
        );
    }
    let text_col = pal.row_fg(highlighted, true, pal.text_primary);
    let chev_col = pal.row_muted_fg(highlighted, true);

    ui.painter().galley(
        Pos2::new(
            resp.rect.min.x + gutter_w,
            resp.rect.center().y - lbl_g.size().y * 0.5,
        ),
        lbl_g,
        text_col,
    );
    paint_icon(
        ui.painter(),
        Pos2::new(resp.rect.max.x - right_pad, resp.rect.center().y),
        (pal.m.icon_sz - 4.0).max(11.0),
        UiIcon::ChevronRight,
        chev_col,
    );
}

pub(crate) fn compact_pill_menu_button(
    ui: &mut Ui,
    label: &str,
    h: f32,
    pad_x: f32,
    pal: &ThemePalette,
    add_contents: impl FnOnce(&mut Ui),
) {
    let font = FontId::proportional(pal.m.font_sm);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), Color32::PLACEHOLDER);
    let btn_w = (galley.size().x + pad_x * 2.0).round();

    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(font)
            .color(Color32::TRANSPARENT),
    )
    .min_size(Vec2::new(btn_w, h))
    .fill(Color32::TRANSPARENT)
    .stroke(Stroke::NONE)
    .frame(false);
    let mut menu_open = false;
    let inner_resp = egui::menu::menu_custom_button(ui, btn, |ui| {
        menu_open = true;
        ui.spacing_mut().item_spacing.y = 0.0;
        add_contents(ui);
    });
    let resp = inner_resp.response;
    let is_open = menu_open || inner_resp.inner.is_some();

    let text_col = if is_open {
        ui.painter().rect_filled(
            resp.rect,
            CornerRadius::same(pal.control_radius),
            pal.header_focused,
        );
        pal.header_fg(true)
    } else if resp.hovered() {
        ui.painter().rect_filled(
            resp.rect,
            CornerRadius::same(pal.control_radius),
            pal.stripe_hover,
        );
        pal.text_bright
    } else {
        pal.text_muted
    };
    ui.painter().galley(
        Pos2::new(
            (resp.rect.center().x - galley.size().x * 0.5).round(),
            (resp.rect.center().y - galley.size().y * 0.5).round(),
        ),
        galley,
        text_col,
    );
}

pub(crate) fn status_bar_pill_button(
    ui: &mut Ui,
    label: &str,
    tooltip: &str,
    pal: &ThemePalette,
) -> bool {
    let font = FontId::proportional(pal.m.font_sm);
    let h = (pal.m.status_bar_h - 6.0).max(22.0);
    let pad_x = (8.0 * pal.m.scale).round();
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new((galley.size().x + pad_x * 2.0).round(), h),
        Sense::click(),
    );
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(pal.control_radius),
            pal.stripe_hover,
        );
    }
    let col = if resp.hovered() {
        pal.text_bright
    } else {
        pal.text_muted
    };
    ui.painter().galley(
        Pos2::new(
            (rect.center().x - galley.size().x * 0.5).round(),
            (rect.center().y - galley.size().y * 0.5).round(),
        ),
        galley,
        col,
    );
    let resp = if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    };
    resp.clicked()
}
