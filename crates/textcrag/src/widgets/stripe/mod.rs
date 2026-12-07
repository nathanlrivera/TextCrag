//! Upright Left Icon Rail featuring crisp centered vector icons, rounded-square
//! active/hover pill tiles (with a 3px outer-edge accent bar in High Contrast),
//! optional bottom-right count badge pills, and live keymap-aware hover tooltips.

use crate::theme::ThemePalette;
use crate::widgets::icons::{paint_icon, UiIcon};
use crag_core::ActionId;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Ui, Vec2};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ToolWindowId {
    Project, // Left dock
    Commit,  // Left dock
    GitLog,  // Bottom dock
    Find,    // Bottom dock
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StripeSide {
    Left,
    Bottom,
}

impl ToolWindowId {
    pub(crate) fn title(self) -> &'static str {
        match self {
            ToolWindowId::Project => "Project",
            ToolWindowId::Commit => "Commit",
            ToolWindowId::GitLog => "Git Log",
            ToolWindowId::Find => "Find",
        }
    }

    /// Returns the keymap [`ActionId`] that toggles this tool window.
    pub(crate) fn toggle_action(self) -> ActionId {
        match self {
            ToolWindowId::Project => ActionId::ToggleProjectPanel,
            ToolWindowId::Commit => ActionId::ToggleCommitPanel,
            ToolWindowId::GitLog => ActionId::ToggleGitPanel,
            ToolWindowId::Find => ActionId::ToggleFindPanel,
        }
    }

    pub(crate) fn icon(self) -> UiIcon {
        match self {
            ToolWindowId::Project => UiIcon::Folder,
            ToolWindowId::Commit => UiIcon::CommitCheck,
            ToolWindowId::GitLog => UiIcon::GitBranch,
            ToolWindowId::Find => UiIcon::Search,
        }
    }

    pub(crate) fn side(self) -> StripeSide {
        match self {
            ToolWindowId::Project | ToolWindowId::Commit => StripeSide::Left,
            ToolWindowId::GitLog | ToolWindowId::Find => StripeSide::Bottom,
        }
    }
}

/// Formats a rail button tooltip using the live keymap shortcut label (never hardcoded).
pub(super) fn format_stripe_tooltip(title: &str, badge: Option<&str>, shortcut: &str) -> String {
    let badge = badge.filter(|b| !b.is_empty());
    let shortcut = shortcut.trim();
    match (badge, shortcut.is_empty()) {
        (Some(b), false) => format!("{title} ({b}) — {shortcut}"),
        (Some(b), true) => format!("{title} ({b})"),
        (None, false) => format!("{title} ({shortcut})"),
        (None, true) => title.to_owned(),
    }
}

/// Paints a compact upright tool-window icon rail button with a centered
/// rounded-square active/hover pill tile, optional quiet count badge, and hover tooltip.
pub(crate) fn vertical_stripe_button(
    ui: &mut Ui,
    tw: ToolWindowId,
    active: bool,
    left_side: bool,
    badge: Option<&str>,
    shortcut: &str,
    pal: &ThemePalette,
) -> bool {
    let side = (pal.m.stripe_w - 1.0).max(36.0);
    let btn_size = Vec2::splat(side);
    let (rect, resp) = ui.allocate_exact_size(btn_size, Sense::click());

    let tile_sz = (side - 10.0).clamp(26.0, 34.0);
    let tile_rect = Rect::from_center_size(rect.center(), Vec2::splat(tile_sz));
    let tile_rad = CornerRadius::same(pal.control_radius);

    if pal.is_high_contrast {
        let bg = if resp.hovered() {
            pal.stripe_hover
        } else {
            pal.stripe_bg
        };
        ui.painter().rect_filled(rect, 0.0, bg);
        if active {
            let bar_w = 3.0;
            let accent_rect = if left_side {
                Rect::from_min_size(rect.min, Vec2::new(bar_w, rect.height()))
            } else {
                Rect::from_min_size(
                    Pos2::new(rect.max.x - bar_w, rect.min.y),
                    Vec2::new(bar_w, rect.height()),
                )
            };
            ui.painter()
                .rect_filled(accent_rect, 0.0, pal.tab_underline);
        }
    } else if active {
        ui.painter()
            .rect_filled(tile_rect, tile_rad, pal.rail_pill_active);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(tile_rect, tile_rad, pal.stripe_hover);
    }

    let icon_col = if active {
        if pal.is_high_contrast {
            pal.tab_underline
        } else {
            pal.text_bright
        }
    } else if resp.hovered() {
        pal.text_bright
    } else {
        pal.text_muted
    };
    let ic_sz = (pal.m.icon_sz + 1.0).clamp(15.0, 22.0);
    paint_icon(ui.painter(), rect.center(), ic_sz, tw.icon(), icon_col);

    if let Some(raw_badge) = badge.filter(|b| !b.is_empty()) {
        let badge_text =
            if raw_badge.parse::<usize>().is_ok_and(|n| n > 99) || raw_badge.chars().count() > 3 {
                "99+"
            } else {
                raw_badge
            };
        let b_font = FontId::proportional((pal.m.font_xs - 1.5).max(9.0));
        let galley = ui
            .painter()
            .layout_no_wrap(badge_text.to_string(), b_font, pal.rail_badge_fg);
        let pill_w = (galley.size().x + 6.0).max(14.0).min(rect.width() - 4.0);
        let pill_h = (galley.size().y + 2.0).max(12.0);
        let pill_rect = Rect::from_min_size(
            Pos2::new(rect.max.x - pill_w - 3.0, rect.max.y - pill_h - 3.0),
            Vec2::new(pill_w, pill_h),
        );
        ui.painter()
            .rect_filled(pill_rect, CornerRadius::same(4), pal.rail_badge_bg);
        ui.painter().rect_stroke(
            pill_rect,
            CornerRadius::same(4),
            egui::Stroke::new(1.0_f32, pal.border_hairline),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(
            Pos2::new(
                (pill_rect.center().x - galley.size().x * 0.5).round(),
                (pill_rect.center().y - galley.size().y * 0.5).round(),
            ),
            galley,
            Color32::TRANSPARENT,
        );
    }

    let tip = format_stripe_tooltip(tw.title(), badge, shortcut);
    resp.on_hover_text(tip).clicked()
}
