//! Compact 36px upright Left Icon Rail featuring crisp centered vector icons,
//! outer-edge 3px active accent bar with accent-tinted icon, optional sequential mnemonic digit (`1`..`4`),
//! optional bottom-right badge pill, and rich hover tooltips.

use crate::theme::ThemePalette;
use crate::widgets::icons::{paint_icon, UiIcon};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Ui, Vec2};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ToolWindowId {
    Project, // Alt+1 (Left dock)
    Commit,  // Alt+2 (Left dock)
    GitLog,  // Alt+3 (Bottom dock)
    Find,    // Alt+4 (Bottom dock)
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

    /// Returns the sequential mnemonic digit assigned to this panel (`1`..`4`).
    pub(crate) fn mnemonic_digit(self) -> char {
        match self {
            ToolWindowId::Project => '1',
            ToolWindowId::Commit => '2',
            ToolWindowId::GitLog => '3',
            ToolWindowId::Find => '4',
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

/// Paints a 36×36 upright tool-window icon rail button with active accent bar,
/// optional bottom-right count badge, and hover tooltip.
pub(crate) fn vertical_stripe_button(
    ui: &mut Ui,
    tw: ToolWindowId,
    active: bool,
    left_side: bool,
    badge: Option<&str>,
    pal: &ThemePalette,
) -> bool {
    let side = (pal.m.stripe_w - 1.0).max(30.0);
    let btn_size = Vec2::splat(side);
    let (rect, resp) = ui.allocate_exact_size(btn_size, Sense::click());

    // Active state is shown by a 3px accent bar on the rail's outer edge and an accent-tinted
    // icon (no filled tile highlight).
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

    let icon_col = if active {
        pal.tab_underline
    } else if resp.hovered() {
        pal.text_bright
    } else {
        pal.text_muted
    };
    let ic_sz = (pal.m.icon_sz + 2.0).clamp(16.0, 24.0);
    paint_icon(ui.painter(), rect.center(), ic_sz, tw.icon(), icon_col);

    if let Some(raw_badge) = badge.filter(|b| !b.is_empty()) {
        let badge_text =
            if raw_badge.parse::<usize>().is_ok_and(|n| n > 99) || raw_badge.chars().count() > 3 {
                "99+"
            } else {
                raw_badge
            };
        let b_font = FontId::proportional((pal.m.font_xs - 2.0).max(8.5));
        let galley = ui
            .painter()
            .layout_no_wrap(badge_text.to_string(), b_font, Color32::WHITE);
        let pill_w = (galley.size().x + 6.0).max(13.0).min(rect.width() - 4.0);
        let pill_h = (galley.size().y + 2.0).max(11.0);
        let pill_rect = Rect::from_min_size(
            Pos2::new(rect.max.x - pill_w - 2.0, rect.max.y - pill_h - 2.0),
            Vec2::new(pill_w, pill_h),
        );
        ui.painter()
            .rect_filled(pill_rect, CornerRadius::same(6), pal.button_primary_bg);
        ui.painter().galley(
            Pos2::new(
                (pill_rect.center().x - galley.size().x * 0.5).round(),
                (pill_rect.center().y - galley.size().y * 0.5).round(),
            ),
            galley,
            Color32::TRANSPARENT,
        );
    }

    let tip = match badge.filter(|b| !b.is_empty()) {
        Some(b) => format!("{} ({b}) — Alt+{}", tw.title(), tw.mnemonic_digit()),
        None => format!("{} (Alt+{})", tw.title(), tw.mnemonic_digit()),
    };
    resp.on_hover_text(tip).clicked()
}
