//! Crisp 16x16 grid-aligned vector UI icons (`egui::epaint::PathShape`),
//! delivering clean mitered corners, filled arrowheads, folded-corner file icons,
//! and square un-squished icon buttons across toolbars, headers, tabs, trees, and stripes.

use crate::theme::ThemePalette;
use crate::widgets::image_viewer::detect_image_format_from_path;
use crag_core::{ActionId, KeymapRegistry};
use crag_syntax::LanguageId;
use egui::{
    epaint::PathShape, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2,
};
use std::path::Path;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UiIcon {
    Folder,
    FolderOpen,
    FolderPlus,
    FilePlus,
    GitBranch,
    CommitCheck,
    PushUp,
    PullDown,
    FetchDown,
    Rollback,
    Refresh,
    Search,
    SettingsGear,
    LockClosed,
    LockOpen,
    Close,
    DiffArrows,
    ChevronRight,
    ChevronDown,
    Back,
    Forward,
    MinimizeDash,
    WarningTriangle,
    CollapseFold,
    JumpToSource,
    Play,
    Pause,
}

/// Paints a 1:1 square vector UI icon centered at `center` on a 16×16 grid.
pub(crate) fn paint_icon(painter: &Painter, center: Pos2, size: f32, icon: UiIcon, color: Color32) {
    let sz = size.round().max(12.0);
    let c = Pos2::new(center.x.round(), center.y.round());
    let u = sz / 16.0;
    let p = |dx: f32, dy: f32| Pos2::new(c.x + dx * u, c.y + dy * u);

    let stroke_w = (1.25 * u).clamp(1.1, 2.0);
    let thin_w = (1.15 * u).clamp(1.0, 1.75);
    let s = Stroke::new(stroke_w, color);
    let thin = Stroke::new(thin_w, color);

    match icon {
        UiIcon::Folder | UiIcon::FolderPlus => {
            // Crisp uniform 1.25px outline-only folder contour (no heavy filled blocks)
            let outline = vec![
                p(-6.4, -4.8),
                p(-1.8, -4.8),
                p(-0.2, -3.1),
                p(6.4, -3.1),
                p(6.4, 5.0),
                p(-6.4, 5.0),
            ];
            painter.add(PathShape::closed_line(outline, s));

            if icon == UiIcon::FolderPlus {
                let cx = 1.4_f32;
                let cy = 1.2_f32;
                painter.line_segment([p(cx - 2.3, cy), p(cx + 2.3, cy)], s);
                painter.line_segment([p(cx, cy - 2.3), p(cx, cy + 2.3)], s);
            }
        }
        UiIcon::FolderOpen => {
            // Back folder silhouette stops cleanly at the top edge of the slanted front flap
            // so interior edges never cross.
            let back = vec![
                p(-6.2, 5.0),
                p(-6.2, -4.8),
                p(-1.8, -4.8),
                p(-0.2, -3.1),
                p(5.2, -3.1),
                p(5.2, -0.8),
            ];
            painter.add(PathShape::line(back, s));
            let front_flap = vec![p(-6.2, 5.0), p(-4.2, -0.8), p(6.6, -0.8), p(4.8, 5.0)];
            painter.add(PathShape::closed_line(front_flap, thin));
        }
        UiIcon::FilePlus => {
            let page = vec![
                p(-5.0, -6.5),
                p(1.6, -6.5),
                p(5.0, -3.1),
                p(5.0, 6.5),
                p(-5.0, 6.5),
            ];
            painter.add(PathShape::closed_line(page, thin));
            painter.add(PathShape::line(
                vec![p(1.6, -6.5), p(1.6, -3.1), p(5.0, -3.1)],
                thin,
            ));
            painter.line_segment([p(-2.2, 1.4), p(2.2, 1.4)], s);
            painter.line_segment([p(0.0, -0.8), p(0.0, 3.6)], s);
        }
        UiIcon::GitBranch => {
            let dot_r = (1.9 * u).max(1.8);
            // Main left trunk
            painter.line_segment([p(-3.4, -4.6), p(-3.4, 4.6)], s);
            // Smooth right fork curving into bottom trunk
            let curve = vec![
                p(3.4, -4.4),
                p(3.4, -0.8),
                p(2.2, 1.2),
                p(-1.2, 2.2),
                p(-3.4, 4.0),
            ];
            painter.add(PathShape::line(curve, s));
            // Solid crisp commit nodes
            painter.circle_filled(p(-3.4, -4.8), dot_r, color);
            painter.circle_filled(p(-3.4, 4.8), dot_r, color);
            painter.circle_filled(p(3.4, -4.8), dot_r, color);
        }
        UiIcon::CommitCheck => {
            let pts = vec![p(-5.4, 0.4), p(-1.5, 4.4), p(5.6, -4.0)];
            painter.add(PathShape::line(
                pts,
                Stroke::new((1.7 * u).clamp(1.4, 2.5), color),
            ));
        }
        UiIcon::PushUp => {
            painter.line_segment([p(0.0, 5.8), p(0.0, -2.5)], s);
            let head = vec![p(0.0, -6.2), p(4.4, -1.2), p(-4.4, -1.2)];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
        }
        UiIcon::PullDown => {
            painter.line_segment([p(0.0, -5.8), p(0.0, 2.5)], s);
            let head = vec![p(0.0, 6.2), p(-4.4, 1.2), p(4.4, 1.2)];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
        }
        UiIcon::FetchDown => {
            // Downward arrow into an open horizontal tray (distinct from PullDown & Refresh).
            painter.line_segment([p(0.0, -5.8), p(0.0, 0.2)], s);
            let head = vec![p(0.0, 3.2), p(-3.6, -1.0), p(3.6, -1.0)];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
            let tray = vec![p(-5.6, 2.2), p(-5.6, 5.6), p(5.6, 5.6), p(5.6, 2.2)];
            painter.add(PathShape::line(tray, thin));
        }
        UiIcon::Rollback => {
            // Smooth curved arc + crisp filled left-pointing triangle head
            let arc = vec![
                p(-3.2, -2.6),
                p(1.6, -2.6),
                p(4.0, -1.6),
                p(5.0, 0.6),
                p(4.2, 3.0),
                p(2.0, 4.2),
                p(-3.4, 4.2),
            ];
            painter.add(PathShape::line(arc, s));
            let head = vec![p(-6.2, -2.6), p(-2.2, -5.6), p(-2.2, 0.4)];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
        }
        UiIcon::Refresh => {
            let rad = 5.0 * u;
            // Top clockwise arc + filled tip
            let top_arc: Vec<Pos2> = (0..=8)
                .map(|k| {
                    let a = -std::f32::consts::PI * 0.85
                        + (k as f32 / 8.0) * std::f32::consts::PI * 0.72;
                    Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin())
                })
                .collect();
            painter.add(PathShape::line(top_arc, s));
            painter.add(Shape::convex_polygon(
                vec![p(5.6, -1.2), p(2.2, -2.2), p(5.4, -4.8)],
                color,
                Stroke::NONE,
            ));
            // Bottom clockwise arc + filled tip
            let bot_arc: Vec<Pos2> = (0..=8)
                .map(|k| {
                    let a = std::f32::consts::PI * 0.15
                        + (k as f32 / 8.0) * std::f32::consts::PI * 0.72;
                    Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin())
                })
                .collect();
            painter.add(PathShape::line(bot_arc, s));
            painter.add(Shape::convex_polygon(
                vec![p(-5.6, 1.2), p(-2.2, 2.2), p(-5.4, 4.8)],
                color,
                Stroke::NONE,
            ));
        }
        UiIcon::Search => {
            let lens_c = p(-1.2, -1.2);
            let rad = 4.2 * u;
            painter.circle_stroke(lens_c, rad, s);
            painter.line_segment(
                [p(1.9, 1.9), p(5.9, 5.9)],
                Stroke::new((1.7 * u).clamp(1.4, 2.4), color),
            );
        }
        UiIcon::SettingsGear => {
            // Authentic 8-tooth machined cogwheel silhouette (32-point closed gear contour + center bore)
            let teeth = 8usize;
            let r_out = 6.4 * u;
            let r_in = 4.6 * u;
            let mut pts = Vec::with_capacity(teeth * 4);
            for k in 0..teeth {
                let base = (k as f32 / teeth as f32) * std::f32::consts::TAU;
                let step = std::f32::consts::TAU / teeth as f32;
                let angles = [
                    (base + step * 0.08, r_in),
                    (base + step * 0.22, r_out),
                    (base + step * 0.46, r_out),
                    (base + step * 0.60, r_in),
                ];
                for (a, rad) in angles {
                    pts.push(Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin()));
                }
            }
            painter.add(PathShape::closed_line(pts, thin));
            painter.circle_stroke(c, 2.2 * u, thin);
        }
        UiIcon::LockClosed | UiIcon::LockOpen => {
            let body = Rect::from_min_max(p(-4.8, -0.6), p(4.8, 5.8));
            painter.rect_filled(body, 1.5, color.gamma_multiply(0.28));
            painter.rect_stroke(body, 1.5, thin, egui::StrokeKind::Inside);
            let shackle = if icon == UiIcon::LockClosed {
                vec![
                    p(-2.8, -0.6),
                    p(-2.8, -3.6),
                    p(-1.4, -5.2),
                    p(1.4, -5.2),
                    p(2.8, -3.6),
                    p(2.8, -0.6),
                ]
            } else {
                vec![
                    p(-2.8, -0.6),
                    p(-2.8, -3.6),
                    p(-1.4, -5.2),
                    p(1.4, -5.2),
                    p(2.8, -3.6),
                    p(2.8, -2.2),
                ]
            };
            painter.add(PathShape::line(shackle, thin));
        }
        UiIcon::Close => {
            let d = 3.8_f32;
            painter.line_segment([p(-d, -d), p(d, d)], s);
            painter.line_segment([p(d, -d), p(-d, d)], s);
        }
        UiIcon::DiffArrows => {
            painter.line_segment([p(-5.6, -2.8), p(3.2, -2.8)], s);
            painter.add(Shape::convex_polygon(
                vec![p(6.0, -2.8), p(2.4, -5.4), p(2.4, -0.2)],
                color,
                Stroke::NONE,
            ));
            painter.line_segment([p(5.6, 2.8), p(-3.2, 2.8)], s);
            painter.add(Shape::convex_polygon(
                vec![p(-6.0, 2.8), p(-2.4, 0.2), p(-2.4, 5.4)],
                color,
                Stroke::NONE,
            ));
        }
        UiIcon::ChevronRight => {
            painter.add(PathShape::line(
                vec![p(-2.0, -4.0), p(2.4, 0.0), p(-2.0, 4.0)],
                s,
            ));
        }
        UiIcon::ChevronDown => {
            painter.add(PathShape::line(
                vec![p(-4.0, -2.0), p(0.0, 2.4), p(4.0, -2.0)],
                s,
            ));
        }
        UiIcon::Back => {
            painter.line_segment([p(5.6, 0.0), p(-3.0, 0.0)], s);
            painter.add(PathShape::line(
                vec![p(-0.4, -4.2), p(-4.8, 0.0), p(-0.4, 4.2)],
                s,
            ));
        }
        UiIcon::Forward => {
            painter.line_segment([p(-5.6, 0.0), p(3.0, 0.0)], s);
            painter.add(PathShape::line(
                vec![p(0.4, -4.2), p(4.8, 0.0), p(0.4, 4.2)],
                s,
            ));
        }
        UiIcon::MinimizeDash => {
            painter.line_segment(
                [p(-5.2, 0.0), p(5.2, 0.0)],
                Stroke::new((1.6 * u).clamp(1.3, 2.2), color),
            );
        }
        UiIcon::WarningTriangle => {
            let tri = vec![p(0.0, -5.8), p(6.0, 5.2), p(-6.0, 5.2)];
            painter.add(Shape::convex_polygon(
                tri.clone(),
                color.gamma_multiply(0.24),
                Stroke::NONE,
            ));
            painter.add(PathShape::closed_line(tri, thin));
            painter.line_segment([p(0.0, -1.8), p(0.0, 1.4)], s);
            painter.circle_filled(p(0.0, 3.4), (1.0 * u).max(1.0), color);
        }
        UiIcon::CollapseFold => {
            // Top inward chevron pointing down + subtle fold line + bottom inward chevron pointing up
            painter.add(PathShape::line(
                vec![p(-3.6, -5.4), p(0.0, -2.0), p(3.6, -5.4)],
                s,
            ));
            painter.line_segment([p(-5.4, 0.0), p(5.4, 0.0)], thin);
            painter.add(PathShape::line(
                vec![p(-3.6, 5.4), p(0.0, 2.0), p(3.6, 5.4)],
                s,
            ));
        }
        UiIcon::JumpToSource => {
            // Crisp open box with diagonal top-right jump arrow (`↗`)
            let frame = vec![
                p(-0.4, -4.8),
                p(-5.2, -4.8),
                p(-5.2, 5.2),
                p(4.8, 5.2),
                p(4.8, 0.4),
            ];
            painter.add(PathShape::line(frame, thin));
            painter.line_segment([p(-0.4, 0.4), p(5.2, -5.2)], s);
            painter.add(PathShape::line(
                vec![p(1.4, -5.2), p(5.2, -5.2), p(5.2, -1.4)],
                s,
            ));
        }
        UiIcon::Play => {
            let tri = vec![p(-3.8, -5.0), p(5.2, 0.0), p(-3.8, 5.0)];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        UiIcon::Pause => {
            let left_bar = Rect::from_min_max(p(-4.2, -4.8), p(-1.2, 4.8));
            let right_bar = Rect::from_min_max(p(1.2, -4.8), p(4.2, 4.8));
            painter.rect_filled(left_bar, 0.8, color);
            painter.rect_filled(right_bar, 0.8, color);
        }
    }
}

/// Paints a 16×16 crisp landscape image-file icon with a subtle accent mountain silhouette.
pub(crate) fn paint_image_file_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    is_svg: bool,
    pal: &ThemePalette,
) {
    let sz = size.round().max(13.0);
    let c = Pos2::new(center.x.round(), center.y.round());
    let u = sz / 16.0;
    let p = |dx: f32, dy: f32| Pos2::new(c.x + dx * u, c.y + dy * u);

    let accent = if is_svg {
        Color32::from_rgb(232, 168, 72)
    } else {
        Color32::from_rgb(98, 186, 178)
    };
    let edge = pal.text_muted;
    let thin = Stroke::new((1.15 * u).clamp(1.0, 1.6), edge);
    let accent_stroke = Stroke::new((1.2 * u).clamp(1.0, 1.6), accent);

    let frame = Rect::from_min_max(p(-5.8, -5.0), p(5.8, 5.0));
    painter.rect_filled(frame, 1.2, accent.gamma_multiply(0.14));
    painter.circle_filled(p(-2.4, -1.8), (1.3 * u).max(1.2), accent);
    let mtn = vec![
        p(-4.8, 3.8),
        p(-1.2, 0.2),
        p(1.0, 2.3),
        p(3.0, -0.3),
        p(4.8, 3.8),
    ];
    painter.add(PathShape::line(mtn, accent_stroke));
    painter.rect_stroke(frame, 1.2, thin, egui::StrokeKind::Inside);
}

/// Paints an image-file icon when `path` has a recognized image extension, otherwise falls back
/// to the standard language folded-page document icon.
pub(crate) fn paint_file_or_image_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    path: Option<&Path>,
    lang: LanguageId,
    pal: &ThemePalette,
) {
    if let Some(fmt) = path.and_then(detect_image_format_from_path) {
        paint_image_file_icon(painter, center, size, fmt.is_svg(), pal);
    } else {
        paint_file_icon(painter, center, size, lang, pal);
    }
}

/// Paints a 16×16 folded-corner document icon with a crisp
/// language-colored accent band (replaces squished `[RS]` / `[MD]` / `[TX]` text boxes!).
pub(crate) fn paint_file_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    lang: LanguageId,
    pal: &ThemePalette,
) {
    let sz = size.round().max(13.0);
    let c = Pos2::new(center.x.round(), center.y.round());
    let u = sz / 16.0;
    let p = |dx: f32, dy: f32| Pos2::new(c.x + dx * u, c.y + dy * u);

    let badge = lang.badge();
    let accent = Color32::from_rgb(badge.rgb[0], badge.rgb[1], badge.rgb[2]);
    let edge = pal.text_muted;
    let thin = Stroke::new((1.15 * u).clamp(1.0, 1.6), edge);

    // Minimalist outline folded-corner page silhouette
    let page = vec![
        p(-4.8, -6.3),
        p(1.6, -6.3),
        p(4.8, -3.1),
        p(4.8, 6.3),
        p(-4.8, 6.3),
    ];

    // Subtle muted language-tinted bar inside lower portion of the page
    let bar = Rect::from_min_max(p(-2.6, 2.0), p(2.6, 3.8));
    painter.rect_filled(bar, 1.0, accent.gamma_multiply(0.82));

    // Top subtle code line indicator
    painter.line_segment(
        [p(-2.6, -1.6), p(1.2, -1.6)],
        Stroke::new((1.0 * u).max(1.0), edge.gamma_multiply(0.65)),
    );

    // Crisp outer page stroke + dog-ear fold
    painter.add(PathShape::closed_line(page, thin));
    painter.add(PathShape::line(
        vec![p(1.6, -6.3), p(1.6, -3.1), p(4.8, -3.1)],
        thin,
    ));
}

/// Visual sizing metrics for [`toolbar_icon_button`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct ToolbarButtonMetrics {
    pub(crate) icon_sz: f32,
    pub(crate) min_width: f32,
    pub(crate) height: f32,
    pub(crate) pad_left: f32,
    pub(crate) pad_right: f32,
    pub(crate) label_gap: f32,
    pub(crate) font_size: f32,
}

impl ToolbarButtonMetrics {
    pub(crate) fn standard(pal: &ThemePalette) -> Self {
        let icon_sz = pal.m.icon_sz;
        let height = pal.m.row_h.max((icon_sz + 12.0).round());
        Self {
            icon_sz,
            min_width: height,
            height,
            pad_left: 7.0,
            pad_right: 7.0,
            label_gap: 6.0,
            font_size: pal.m.font_sm,
        }
    }
}

/// Parameters for [`toolbar_icon_button`].
pub(crate) struct ToolbarButtonSpec<'a> {
    pub(crate) icon: UiIcon,
    pub(crate) icon_color: Color32,
    pub(crate) label: Option<&'a str>,
    pub(crate) tooltip: &'a str,
    pub(crate) metrics: ToolbarButtonMetrics,
    pub(crate) enabled: bool,
}

/// Renders a flat toolbar / header icon button with explicit density metrics and enabled state.
pub(crate) fn toolbar_icon_button(
    ui: &mut Ui,
    spec: &ToolbarButtonSpec<'_>,
    pal: &ThemePalette,
) -> bool {
    let ToolbarButtonSpec {
        icon,
        icon_color,
        label,
        tooltip,
        metrics,
        enabled,
    } = *spec;
    let icon_sz = metrics.icon_sz;
    let h = metrics.height;
    let effective_icon_color = if enabled {
        icon_color
    } else {
        icon_color.gamma_multiply(0.42)
    };
    let effective_text_color = if enabled {
        pal.text_primary
    } else {
        pal.text_primary.gamma_multiply(0.42)
    };
    let font = FontId::proportional(metrics.font_size);
    let galley = label.map(|l| {
        ui.painter()
            .layout_no_wrap(l.to_string(), font, effective_text_color)
    });
    let w = match &galley {
        Some(g) => {
            (metrics.pad_left + icon_sz + metrics.label_gap + g.size().x + metrics.pad_right)
                .max(metrics.min_width)
        }
        None => metrics.min_width,
    };
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), sense);
    let highlighted = enabled && (resp.hovered() || resp.has_focus());
    if highlighted {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(pal.control_radius),
            pal.stripe_hover,
        );
    }
    if enabled && resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(pal.control_radius),
            Stroke::new(1.0_f32, pal.text_accent),
            egui::StrokeKind::Inside,
        );
    }
    let ic_center = match &galley {
        Some(_) => Pos2::new(
            rect.min.x + metrics.pad_left + icon_sz * 0.5,
            rect.center().y,
        ),
        None => rect.center(),
    };
    paint_icon(ui.painter(), ic_center, icon_sz, icon, effective_icon_color);
    if let Some(g) = galley {
        ui.painter().galley(
            Pos2::new(
                rect.min.x + metrics.pad_left + icon_sz + metrics.label_gap,
                rect.center().y - g.size().y * 0.5,
            ),
            g,
            effective_text_color,
        );
    }
    let resp = if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    };
    enabled && resp.clicked()
}

/// Renders a crisp flat toolbar / header icon button that suppresses hover fill and clicks when
/// disabled while keeping hover tooltips readable.
pub(crate) fn icon_button_enabled(
    ui: &mut Ui,
    icon: UiIcon,
    icon_color: Color32,
    label: Option<&str>,
    tooltip: &str,
    enabled: bool,
    pal: &ThemePalette,
) -> bool {
    toolbar_icon_button(
        ui,
        &ToolbarButtonSpec {
            icon,
            icon_color,
            label,
            tooltip,
            metrics: ToolbarButtonMetrics::standard(pal),
            enabled,
        },
        pal,
    )
}

/// Renders a crisp flat toolbar / header icon button (1:1 square when icon-only).
pub(crate) fn icon_button(
    ui: &mut Ui,
    icon: UiIcon,
    icon_color: Color32,
    label: Option<&str>,
    tooltip: &str,
    pal: &ThemePalette,
) -> bool {
    icon_button_enabled(ui, icon, icon_color, label, tooltip, true, pal)
}

/// Formats a Git remote-sync button tooltip with its active shortcut (when bound)
/// and an optional in-flight busy note while a Git network operation is running.
pub(crate) fn format_git_sync_tooltip_with_note(
    base: &str,
    action: ActionId,
    keymap: &KeymapRegistry,
    busy_note: Option<&str>,
) -> String {
    let sc = keymap.shortcut_label(action);
    let mut tip = if sc.is_empty() {
        base.to_string()
    } else {
        format!("{base} ({sc})")
    };
    if let Some(note) = busy_note {
        if !note.is_empty() {
            tip.push_str(" — ");
            tip.push_str(note);
        }
    }
    tip
}

/// Formats a Git remote-sync button tooltip with its active shortcut (when bound)
/// and an in-flight indicator while a Git network operation is running.
#[cfg(test)]
pub(crate) fn format_git_sync_tooltip(
    base: &str,
    action: ActionId,
    keymap: &KeymapRegistry,
    git_network_in_flight: bool,
) -> String {
    format_git_sync_tooltip_with_note(
        base,
        action,
        keymap,
        git_network_in_flight.then_some("Git network operation in progress"),
    )
}

/// Truncates `text` with a trailing ellipsis (`…`) so its single-line rendered width in `font_id`
/// fits within `max_w`. Returns `(rendered, was_truncated)`.
pub(crate) fn ellipsize_text_to_width(
    painter: &Painter,
    text: &str,
    font_id: FontId,
    max_w: f32,
) -> (String, bool) {
    let limit = max_w.max(0.0);
    if text.is_empty() || limit <= 0.0 {
        return (String::new(), !text.is_empty());
    }
    let full_w = painter
        .layout_no_wrap(text.to_string(), font_id.clone(), Color32::TRANSPARENT)
        .size()
        .x;
    if full_w <= limit {
        return (text.to_string(), false);
    }
    let ellipsis = '…';
    let ellipsis_w = painter
        .layout_no_wrap(ellipsis.to_string(), font_id.clone(), Color32::TRANSPARENT)
        .size()
        .x;
    if ellipsis_w > limit {
        return (String::new(), true);
    }
    let char_ends: Vec<usize> = text
        .char_indices()
        .map(|(idx, ch)| idx + ch.len_utf8())
        .collect();
    let mut lo = 0usize;
    let mut hi = char_ends.len();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let end = char_ends[mid - 1];
        let mut candidate = String::with_capacity(end + ellipsis.len_utf8());
        candidate.push_str(&text[..end]);
        candidate.push(ellipsis);
        let w = painter
            .layout_no_wrap(candidate, font_id.clone(), Color32::TRANSPARENT)
            .size()
            .x;
        if w <= limit {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        return (ellipsis.to_string(), true);
    }
    let end = char_ends[lo - 1];
    let mut out = String::with_capacity(end + ellipsis.len_utf8());
    out.push_str(text[..end].trim_end());
    out.push(ellipsis);
    (out, true)
}
