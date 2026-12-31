//! Quiet Docked Panel Header with Medium title, muted context chip,
//! merged Project panel creation/compare actions + Gear options menu, Hide button,
//! and single 1px translucent bottom hairline.

use crate::theme::{font_ui_medium, ThemePalette};
use crate::widgets::icons::{paint_icon, UiIcon};
use crate::widgets::menu_and_bars::{menu_header, menu_row};
use crate::widgets::stripe::ToolWindowId;
use egui::{CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};

#[cfg(test)]
mod tests;

/// Project-specific view toggles and inline header actions surfaced on the `Project` panel header.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ProjectViewOptions<'a> {
    pub(crate) compact_folders: bool,
    pub(crate) always_select_open_file: bool,
    pub(crate) show_compare: bool,
    pub(crate) new_file_shortcut: &'a str,
    pub(crate) new_dir_shortcut: &'a str,
    pub(crate) compare_shortcut: &'a str,
}

/// Commit-specific view toggles surfaced on the `Commit` panel header gear menu.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CommitViewOptions {
    pub(crate) group_by_directory: bool,
}

/// Per-panel header action/options payload passed to [`paint_tool_window_header`].
#[derive(Debug, Clone, Copy, Default)]
pub(crate) enum ToolWindowHeaderOptions<'a> {
    #[default]
    None,
    Project(ProjectViewOptions<'a>),
    Commit(CommitViewOptions),
}

/// Pure geometry layout for a docked tool-window header bar.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ToolHeaderLayout {
    pub(crate) left_pad: f32,
    pub(crate) ic_sz: f32,
    pub(crate) icon_gap: f32,
    pub(crate) act_ic_sz: f32,
    pub(crate) hide_r: Rect,
    pub(crate) gear_r: Rect,
    pub(crate) new_dir_r: Rect,
    pub(crate) new_file_r: Rect,
    pub(crate) compare_r: Rect,
    pub(crate) title_right_edge: f32,
}

/// Computes non-overlapping header button geometry for any panel width (down to `min_left_w = 160px`).
pub(crate) fn compute_tool_header_layout(
    rect: Rect,
    has_project_opts: bool,
    show_compare: bool,
    pal: &ThemePalette,
) -> ToolHeaderLayout {
    let btn_count = if !has_project_opts {
        1
    } else if show_compare {
        5
    } else {
        4
    };
    compute_tool_header_layout_with_count(rect, btn_count, pal)
}

/// Computes non-overlapping header button geometry for the `Commit` panel header (`Hide` + `Gear`).
pub(crate) fn compute_commit_header_layout(rect: Rect, pal: &ThemePalette) -> ToolHeaderLayout {
    compute_tool_header_layout_with_count(rect, 2, pal)
}

fn compute_tool_header_layout_with_count(
    rect: Rect,
    btn_count_usize: usize,
    pal: &ThemePalette,
) -> ToolHeaderLayout {
    let scale = pal.m.scale;
    let btn_count = btn_count_usize as f32;
    let base_btn_sz = (pal.m.header_h - 10.0).clamp(20.0, 26.0);
    let base_right_pad = (8.0 * scale).round();
    let base_gap = (4.0 * scale).round();
    let min_title_area = (66.0 * scale.min(1.1)).round();
    let normal_btns_w =
        base_right_pad + btn_count * base_btn_sz + (btn_count - 1.0) * base_gap + 4.0;

    let (left_pad, ic_sz, icon_gap, right_pad, gap, btn_sz) = if rect.width() - normal_btns_w
        >= min_title_area
    {
        (
            (12.0 * scale).round(),
            (pal.m.icon_sz - 2.0).max(12.0),
            8.0_f32,
            base_right_pad,
            base_gap,
            base_btn_sz,
        )
    } else {
        let right_pad = 4.0_f32;
        let btns_budget = (rect.width() - min_title_area - right_pad - 2.0).max(btn_count * 14.0);
        let gap = if btn_count >= 5.0 && btns_budget < 92.0 {
            1.0
        } else {
            2.0
        };
        let btn_sz = ((btns_budget - (btn_count - 1.0) * gap) / btn_count)
            .floor()
            .clamp(15.0, base_btn_sz);
        (6.0_f32, 12.0_f32, 4.0_f32, right_pad, gap, btn_sz)
    };

    let act_ic_sz = (pal.m.icon_sz - 2.0).clamp(11.0, (btn_sz - 4.0).max(11.0));
    let cy = rect.center().y;
    let hide_r = Rect::from_center_size(
        Pos2::new(rect.max.x - right_pad - btn_sz * 0.5, cy),
        Vec2::splat(btn_sz),
    );
    let gear_r = Rect::from_center_size(
        Pos2::new(hide_r.min.x - gap - btn_sz * 0.5, cy),
        Vec2::splat(btn_sz),
    );
    let new_dir_r = Rect::from_center_size(
        Pos2::new(gear_r.min.x - gap - btn_sz * 0.5, cy),
        Vec2::splat(btn_sz),
    );
    let new_file_r = Rect::from_center_size(
        Pos2::new(new_dir_r.min.x - gap - btn_sz * 0.5, cy),
        Vec2::splat(btn_sz),
    );
    let compare_r = Rect::from_center_size(
        Pos2::new(new_file_r.min.x - gap - btn_sz * 0.5, cy),
        Vec2::splat(btn_sz),
    );
    let title_right_edge = match btn_count_usize {
        1 => hide_r.min.x,
        2 => gear_r.min.x,
        4 => new_file_r.min.x,
        _ => compare_r.min.x,
    };

    ToolHeaderLayout {
        left_pad,
        ic_sz,
        icon_gap,
        act_ic_sz,
        hide_r,
        gear_r,
        new_dir_r,
        new_file_r,
        compare_r,
        title_right_edge,
    }
}

fn format_shortcut_tooltip(base: &str, shortcut: &str) -> String {
    let trimmed = shortcut.trim();
    if trimmed.is_empty() {
        base.to_owned()
    } else {
        format!("{base} ({trimmed})")
    }
}

fn truncate_galley_to_width(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: egui::Color32,
    max_w: f32,
) -> std::sync::Arc<egui::Galley> {
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= max_w + 0.5 {
        return full;
    }
    let char_indices: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let mut lo = 0usize;
    let mut hi = char_indices.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let end = if mid == char_indices.len() {
            text.len()
        } else {
            char_indices[mid]
        };
        let mut cand = String::with_capacity(end + 3);
        cand.push_str(&text[..end]);
        cand.push('…');
        if painter.layout_no_wrap(cand, font.clone(), color).size().x <= max_w + 0.5 {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let end = if lo == char_indices.len() {
        text.len()
    } else {
        char_indices[lo]
    };
    let mut display = String::with_capacity(end + 3);
    display.push_str(&text[..end]);
    display.push('…');
    painter.layout_no_wrap(display, font, color)
}

#[derive(Default)]
pub(crate) struct ToolHeaderAction {
    pub(crate) clicked_focus: bool,
    pub(crate) clicked_hide: bool,
    pub(crate) clicked_new_file: bool,
    pub(crate) clicked_new_dir: bool,
    pub(crate) clicked_compare_selected: bool,
    pub(crate) toggle_compact_folders: bool,
    pub(crate) toggle_always_select_open: bool,
    pub(crate) toggle_commit_group_by_dir: bool,
}

/// Renders the docked panel header bar (quiet surface; focus shown via title brightness).
pub(crate) fn paint_tool_window_header(
    ui: &mut Ui,
    tw: ToolWindowId,
    focused: bool,
    extra_subtitle: Option<&str>,
    opts: ToolWindowHeaderOptions<'_>,
    pal: &ThemePalette,
) -> ToolHeaderAction {
    let mut act = ToolHeaderAction::default();

    let avail_w = ui.available_width().max(80.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, pal.m.header_h), Sense::click());
    if resp.clicked() {
        act.clicked_focus = true;
    }

    if pal.is_high_contrast {
        let bg = if focused {
            pal.header_focused
        } else {
            pal.header_unfocused
        };
        ui.painter().rect_filled(rect, 0.0, bg);
    }
    ui.painter().line_segment(
        [
            Pos2::new(rect.min.x, rect.max.y - 0.5),
            Pos2::new(rect.max.x, rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_hairline),
    );

    let title_col = pal.header_fg(focused);
    let icon_col = pal.header_icon_fg(focused, false);

    let layout = match opts {
        ToolWindowHeaderOptions::None => compute_tool_header_layout(rect, false, false, pal),
        ToolWindowHeaderOptions::Project(po) => {
            compute_tool_header_layout(rect, true, po.show_compare, pal)
        }
        ToolWindowHeaderOptions::Commit(_) => compute_commit_header_layout(rect, pal),
    };
    let ic_sz = layout.ic_sz;
    let act_ic_sz = layout.act_ic_sz;
    let ic_center = Pos2::new(rect.min.x + layout.left_pad + ic_sz * 0.5, rect.center().y);
    paint_icon(ui.painter(), ic_center, ic_sz, tw.icon(), icon_col);

    let hide_r = layout.hide_r;
    let gear_r = layout.gear_r;
    let new_dir_r = layout.new_dir_r;
    let new_file_r = layout.new_file_r;
    let compare_r = layout.compare_r;
    let title_right_edge = layout.title_right_edge;

    let title_str = tw.title().to_string();
    let title_clip_max_x = (title_right_edge - 4.0).max(rect.min.x);
    let title_clip = Rect::from_min_max(
        Pos2::new(rect.min.x, rect.min.y),
        Pos2::new(title_clip_max_x, rect.max.y),
    );
    let clip_painter = ui
        .painter()
        .with_clip_rect(title_clip.intersect(ui.clip_rect()));
    let title_font = if focused {
        font_ui_medium(pal.m.font_sm)
    } else {
        FontId::proportional(pal.m.font_sm)
    };
    let title_galley = clip_painter.layout_no_wrap(title_str, title_font, title_col);
    let title_pos = Pos2::new(
        ic_center.x + ic_sz * 0.5 + layout.icon_gap,
        (rect.center().y - title_galley.size().y * 0.5).round(),
    );
    let title_w = title_galley.size().x;
    clip_painter.galley(title_pos, title_galley, title_col);

    // Context (project name / branch) rendered as a quiet bordered chip after the title,
    // cleanly truncated inside its own intact border (and hidden when the header is too tight).
    if let Some(sub) = extra_subtitle.filter(|s| !s.is_empty()) {
        let chip_start_x = (title_pos.x + title_w + 8.0).round();
        let max_chip_w = (title_right_edge - 6.0 - chip_start_x).floor();
        if max_chip_w >= 26.0 {
            let chip_font = FontId::proportional(pal.m.font_xs);
            let chip_text_col = pal.text_muted;
            let pad_x = (7.0 * pal.m.scale).round().min((max_chip_w * 0.25).floor());
            let max_text_w = (max_chip_w - pad_x * 2.0).max(8.0);
            let chip_galley =
                truncate_galley_to_width(ui.painter(), sub, chip_font, chip_text_col, max_text_w);
            let chip_h = (chip_galley.size().y + 6.0).round();
            let chip_w = (chip_galley.size().x + pad_x * 2.0).min(max_chip_w);
            let chip_rect = Rect::from_min_size(
                Pos2::new(chip_start_x, (rect.center().y - chip_h * 0.5).round()),
                Vec2::new(chip_w, chip_h),
            );
            clip_painter.rect_filled(chip_rect, CornerRadius::same(4), pal.chip_bg);
            clip_painter.rect_stroke(
                chip_rect,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, pal.chip_border),
                egui::StrokeKind::Inside,
            );
            let chip_inner_clip = chip_rect
                .shrink2(Vec2::new(pad_x.max(2.0), 0.0))
                .intersect(title_clip)
                .intersect(ui.clip_rect());
            let chip_text_pos = Pos2::new(
                chip_rect.min.x + pad_x,
                (chip_rect.center().y - chip_galley.size().y * 0.5).round(),
            );
            ui.painter().with_clip_rect(chip_inner_clip).galley(
                chip_text_pos,
                chip_galley,
                chip_text_col,
            );
        }
    }

    let hover_bg = pal.stripe_hover;
    let btn_rad = CornerRadius::same(pal.control_radius);

    // Hide button
    let hide_resp = ui
        .interact(
            hide_r,
            ui.scope_id().with(("tw_hide", tw.title())),
            Sense::click(),
        )
        .on_hover_text("Hide Panel");
    if hide_resp.hovered() {
        ui.painter().rect_filled(hide_r, btn_rad, hover_bg);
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

    // Project / Commit panel inline actions & Options Gear button
    match opts {
        ToolWindowHeaderOptions::None => {}
        ToolWindowHeaderOptions::Project(po) => {
            let new_dir_tip = format_shortcut_tooltip("New Directory", po.new_dir_shortcut);
            let new_dir_resp = ui
                .interact(
                    new_dir_r,
                    ui.scope_id().with(("tw_new_dir", tw.title())),
                    Sense::click(),
                )
                .on_hover_text(new_dir_tip);
            if new_dir_resp.hovered() {
                ui.painter().rect_filled(new_dir_r, btn_rad, hover_bg);
            }
            paint_icon(
                ui.painter(),
                new_dir_r.center(),
                act_ic_sz,
                UiIcon::FolderPlus,
                pal.header_icon_fg(focused, new_dir_resp.hovered()),
            );
            if new_dir_resp.clicked() {
                act.clicked_new_dir = true;
            }

            let new_file_tip = format_shortcut_tooltip("New File", po.new_file_shortcut);
            let new_file_resp = ui
                .interact(
                    new_file_r,
                    ui.scope_id().with(("tw_new_file", tw.title())),
                    Sense::click(),
                )
                .on_hover_text(new_file_tip);
            if new_file_resp.hovered() {
                ui.painter().rect_filled(new_file_r, btn_rad, hover_bg);
            }
            paint_icon(
                ui.painter(),
                new_file_r.center(),
                act_ic_sz,
                UiIcon::FilePlus,
                pal.header_icon_fg(focused, new_file_resp.hovered()),
            );
            if new_file_resp.clicked() {
                act.clicked_new_file = true;
            }

            if po.show_compare {
                let cmp_tip =
                    format_shortcut_tooltip("Compare Selected Files", po.compare_shortcut);
                let cmp_resp = ui
                    .interact(
                        compare_r,
                        ui.scope_id().with(("tw_compare", tw.title())),
                        Sense::click(),
                    )
                    .on_hover_text(cmp_tip);
                if cmp_resp.hovered() {
                    ui.painter().rect_filled(compare_r, btn_rad, hover_bg);
                }
                paint_icon(
                    ui.painter(),
                    compare_r.center(),
                    act_ic_sz,
                    UiIcon::DiffArrows,
                    pal.text_accent,
                );
                if cmp_resp.clicked() {
                    act.clicked_compare_selected = true;
                }
            }

            let gear_popup_id = ui.scope_id().with(("tw_gear_popup", tw.title()));
            let gear_resp = ui
                .interact(
                    gear_r,
                    ui.scope_id().with(("tw_gear", tw.title())),
                    Sense::click(),
                )
                .on_hover_text("Project Panel Options");
            if gear_resp.hovered() || egui::Popup::is_id_open(ui.ctx(), gear_popup_id) {
                ui.painter().rect_filled(gear_r, btn_rad, hover_bg);
            }
            paint_icon(
                ui.painter(),
                gear_r.center(),
                act_ic_sz,
                UiIcon::SettingsGear,
                pal.header_icon_fg(focused, gear_resp.hovered()),
            );
            let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());
            let gear_toggle_cmd = (gear_resp.clicked() && !modal_open).then(|| {
                egui::SetOpenCommand::Bool(!egui::Popup::is_id_open(ui.ctx(), gear_popup_id))
            });
            egui::Popup::from_response(&gear_resp)
                .id(gear_popup_id)
                .open_memory(gear_toggle_cmd)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    if modal_open {
                        egui::Popup::close_id(ui.ctx(), gear_popup_id);
                        return;
                    }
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
                        egui::Popup::close_id(ui.ctx(), gear_popup_id);
                    }
                    if menu_row(
                        ui,
                        Some(po.always_select_open_file),
                        "Reveal Active File in Tree",
                        "",
                        pal,
                    ) {
                        act.toggle_always_select_open = true;
                        egui::Popup::close_id(ui.ctx(), gear_popup_id);
                    }
                });
        }
        ToolWindowHeaderOptions::Commit(co) => {
            let gear_popup_id = ui.scope_id().with(("tw_gear_popup", tw.title()));
            let gear_resp = ui
                .interact(
                    gear_r,
                    ui.scope_id().with(("tw_gear", tw.title())),
                    Sense::click(),
                )
                .on_hover_text("Commit Panel Options");
            if gear_resp.hovered() || egui::Popup::is_id_open(ui.ctx(), gear_popup_id) {
                ui.painter().rect_filled(gear_r, btn_rad, hover_bg);
            }
            paint_icon(
                ui.painter(),
                gear_r.center(),
                act_ic_sz,
                UiIcon::SettingsGear,
                pal.header_icon_fg(focused, gear_resp.hovered()),
            );
            let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());
            let gear_toggle_cmd = (gear_resp.clicked() && !modal_open).then(|| {
                egui::SetOpenCommand::Bool(!egui::Popup::is_id_open(ui.ctx(), gear_popup_id))
            });
            egui::Popup::from_response(&gear_resp)
                .id(gear_popup_id)
                .open_memory(gear_toggle_cmd)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    if modal_open {
                        egui::Popup::close_id(ui.ctx(), gear_popup_id);
                        return;
                    }
                    ui.set_min_width(180.0 * pal.m.scale);
                    menu_header(ui, "Commit Panel", pal);
                    if menu_row(
                        ui,
                        Some(co.group_by_directory),
                        "Group by Directory",
                        "",
                        pal,
                    ) {
                        act.toggle_commit_group_by_dir = true;
                        egui::Popup::close_id(ui.ctx(), gear_popup_id);
                    }
                });
        }
    }

    act
}
