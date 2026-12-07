//! Docked Panel Header with focused highlight bar, muted context chip (project / branch),
//! Project view options gear menu, Hide button, and single 1px bottom hairline.

use crate::theme::ThemePalette;
use crate::widgets::icons::{paint_icon, UiIcon};
use crate::widgets::menu_and_bars::{menu_header, menu_row};
use crate::widgets::stripe::ToolWindowId;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};

#[cfg(test)]
mod tests;

/// Project-specific view toggles surfaced inside the `Project` tool-window Gear menu.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ProjectViewOptions {
    pub(crate) compact_folders: bool,
    pub(crate) open_files_single_click: bool,
    pub(crate) always_select_open_file: bool,
}

#[derive(Default)]
pub(crate) struct ToolHeaderAction {
    pub(crate) clicked_focus: bool,
    pub(crate) clicked_hide: bool,
    pub(crate) toggle_compact_folders: bool,
    pub(crate) toggle_single_click_open: bool,
    pub(crate) toggle_always_select_open: bool,
}

/// Renders the docked panel header bar (highlighted when focused).
pub(crate) fn paint_tool_window_header(
    ui: &mut Ui,
    tw: ToolWindowId,
    focused: bool,
    extra_subtitle: Option<&str>,
    project_opts: Option<ProjectViewOptions>,
    pal: &ThemePalette,
) -> ToolHeaderAction {
    let mut act = ToolHeaderAction::default();

    let avail_w = ui.available_width().max(80.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, pal.m.header_h), Sense::click());
    if resp.clicked() {
        act.clicked_focus = true;
    }

    let bg = if focused {
        pal.header_focused
    } else {
        pal.header_unfocused
    };
    ui.painter().rect_filled(rect, 0.0, bg);
    ui.painter().line_segment(
        [
            Pos2::new(rect.min.x, rect.max.y - 0.5),
            Pos2::new(rect.max.x, rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );

    let title_col = pal.header_fg(focused);
    let icon_col = pal.header_icon_fg(focused, false);

    // Crisp tool-window icon + title on the left
    let ic_sz = (pal.m.icon_sz - 2.0).max(13.0);
    let act_ic_sz = (pal.m.icon_sz - 1.0).max(14.0);
    let left_pad = (10.0 * pal.m.scale).round();
    let ic_center = Pos2::new(rect.min.x + left_pad + ic_sz * 0.5, rect.center().y);
    paint_icon(ui.painter(), ic_center, ic_sz, tw.icon(), icon_col);

    // Right-aligned square vector action buttons: optional Project Options Gear, Hide (`—`)
    let btn_sz = (pal.m.header_h - 6.0).clamp(22.0, 28.0);
    let right_pad = (8.0 * pal.m.scale).round();
    let gap = (4.0 * pal.m.scale).round();
    let hide_r = Rect::from_center_size(
        Pos2::new(rect.max.x - right_pad - btn_sz * 0.5, rect.center().y),
        Vec2::splat(btn_sz),
    );
    let gear_r = Rect::from_center_size(
        Pos2::new(hide_r.min.x - gap - btn_sz * 0.5, rect.center().y),
        Vec2::splat(btn_sz),
    );
    let title_right_edge = if project_opts.is_some() {
        gear_r.min.x
    } else {
        hide_r.min.x
    };

    let title_str = tw.title().to_string();
    let title_clip = Rect::from_min_max(
        Pos2::new(rect.min.x, rect.min.y),
        Pos2::new((title_right_edge - 8.0).max(rect.min.x + 40.0), rect.max.y),
    );
    let clip_painter = ui
        .painter()
        .with_clip_rect(title_clip.intersect(ui.clip_rect()));
    let title_galley =
        clip_painter.layout_no_wrap(title_str, FontId::proportional(pal.m.font_md), title_col);
    let title_pos = Pos2::new(
        ic_center.x + ic_sz * 0.5 + 7.0,
        (rect.center().y - title_galley.size().y * 0.5).round(),
    );
    let title_w = title_galley.size().x;
    clip_painter.galley(title_pos, title_galley, title_col);

    // Context (project name / branch) rendered as a muted secondary chip after the title.
    if let Some(sub) = extra_subtitle.filter(|s| !s.is_empty()) {
        let chip_font = FontId::proportional(pal.m.font_sm);
        let chip_text_col = pal.text_muted;
        let chip_galley = clip_painter.layout_no_wrap(sub.to_string(), chip_font, chip_text_col);
        let pad_x = (6.0 * pal.m.scale).round();
        let chip_h = (chip_galley.size().y + 4.0).round();
        let chip_rect = Rect::from_min_size(
            Pos2::new(
                (title_pos.x + title_w + 8.0).round(),
                (rect.center().y - chip_h * 0.5).round(),
            ),
            Vec2::new(chip_galley.size().x + pad_x * 2.0, chip_h),
        );
        clip_painter.rect_filled(chip_rect, CornerRadius::same(4), pal.stripe_hover);
        clip_painter.rect_stroke(
            chip_rect,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, pal.border_light),
            egui::StrokeKind::Inside,
        );
        let chip_text_pos = Pos2::new(
            chip_rect.min.x + pad_x,
            (chip_rect.center().y - chip_galley.size().y * 0.5).round(),
        );
        clip_painter.galley(chip_text_pos, chip_galley, chip_text_col);
    }

    let hover_bg = if focused && !pal.is_light {
        Color32::from_rgba_unmultiplied(255, 255, 255, 28)
    } else {
        pal.stripe_hover
    };

    // Hide button
    let hide_resp = ui
        .interact(
            hide_r,
            ui.id().with(("tw_hide", tw.title())),
            Sense::click(),
        )
        .on_hover_text("Hide Panel");
    if hide_resp.hovered() {
        ui.painter().rect_filled(hide_r, 4.0, hover_bg);
    }
    paint_icon(
        ui.painter(),
        hide_r.center(),
        act_ic_sz,
        UiIcon::MinimizeDash,
        pal.header_icon_fg(focused, hide_resp.hovered()),
    );
    if hide_resp.clicked() {
        act.clicked_hide = true;
    }

    // Project Panel Options Gear button (only on Project panel)
    if let Some(po) = project_opts {
        let gear_popup_id = ui.id().with(("tw_gear_popup", tw.title()));
        let gear_resp = ui
            .interact(
                gear_r,
                ui.id().with(("tw_gear", tw.title())),
                Sense::click(),
            )
            .on_hover_text("Project Panel Options");
        if gear_resp.hovered() || ui.memory(|m| m.is_popup_open(gear_popup_id)) {
            ui.painter().rect_filled(gear_r, 4.0, hover_bg);
        }
        paint_icon(
            ui.painter(),
            gear_r.center(),
            act_ic_sz,
            UiIcon::SettingsGear,
            pal.header_icon_fg(focused, gear_resp.hovered()),
        );
        if gear_resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(gear_popup_id));
        }
        egui::popup_below_widget(
            ui,
            gear_popup_id,
            &gear_resp,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(180.0 * pal.m.scale);
                menu_header(ui, "Project Panel", pal);
                if menu_row(
                    ui,
                    Some(po.compact_folders),
                    "Compact Nested Folders",
                    "",
                    pal,
                ) {
                    act.toggle_compact_folders = true;
                    ui.memory_mut(egui::Memory::close_popup);
                }
                if menu_row(
                    ui,
                    Some(po.open_files_single_click),
                    "Single-Click to Open",
                    "",
                    pal,
                ) {
                    act.toggle_single_click_open = true;
                    ui.memory_mut(egui::Memory::close_popup);
                }
                if menu_row(
                    ui,
                    Some(po.always_select_open_file),
                    "Reveal Active File in Tree",
                    "",
                    pal,
                ) {
                    act.toggle_always_select_open = true;
                    ui.memory_mut(egui::Memory::close_popup);
                }
            },
        );
    }

    act
}
