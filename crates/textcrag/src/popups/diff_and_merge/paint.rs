//! Shared vector glyph and hunk-connector painting primitives for two-way diff and 3-way merge tabs.

use egui::{epaint::PathShape, Color32, Pos2, Stroke};

/// Geometry and styling for a straight-edged hunk connector between two diff or merge panes.
pub(super) struct HunkConnectorSpec {
    pub(super) x0: f32,
    pub(super) x1: f32,
    pub(super) ly0: f32,
    pub(super) ly1: f32,
    pub(super) ry0: f32,
    pub(super) ry1: f32,
    pub(super) fill: Color32,
    pub(super) stroke_col: Color32,
}

/// Paints a crisp vector arrow-into-bar apply glyph (`⇥` or `⇤`) centered in `center`.
pub(super) fn paint_apply_arrow(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    right_pointing: bool,
    color: Color32,
) {
    let u = (size / 14.0).clamp(0.85, 1.6);
    let s = Stroke::new((1.45 * u).clamp(1.2, 2.0), color);
    let dir = if right_pointing { 1.0_f32 } else { -1.0_f32 };
    let c = Pos2::new(center.x.round(), center.y.round());
    // Horizontal shaft
    painter.line_segment(
        [
            Pos2::new(c.x - 4.2 * dir * u, c.y),
            Pos2::new(c.x + 2.4 * dir * u, c.y),
        ],
        s,
    );
    // Open arrowhead
    painter.add(PathShape::line(
        vec![
            Pos2::new(c.x - 0.4 * dir * u, c.y - 3.0 * u),
            Pos2::new(c.x + 2.6 * dir * u, c.y),
            Pos2::new(c.x - 0.4 * dir * u, c.y + 3.0 * u),
        ],
        s,
    ));
    // Terminal bar the arrow lands on
    painter.line_segment(
        [
            Pos2::new(c.x + 4.4 * dir * u, c.y - 4.0 * u),
            Pos2::new(c.x + 4.4 * dir * u, c.y + 4.0 * u),
        ],
        s,
    );
}

/// Paints a crisp vector `+` symbol centered in `center`.
pub(super) fn paint_plus_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let half = (size * 0.28).clamp(3.0, 5.5);
    let stroke = Stroke::new((size * 0.11).clamp(1.3, 2.0), color);
    let c = Pos2::new(center.x.round(), center.y.round());
    painter.line_segment(
        [Pos2::new(c.x - half, c.y), Pos2::new(c.x + half, c.y)],
        stroke,
    );
    painter.line_segment(
        [Pos2::new(c.x, c.y - half), Pos2::new(c.x, c.y + half)],
        stroke,
    );
}

/// Paints a crisp vector `−` symbol centered in `center`.
pub(super) fn paint_minus_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let half = (size * 0.28).clamp(3.0, 5.5);
    let stroke = Stroke::new((size * 0.11).clamp(1.3, 2.0), color);
    let c = Pos2::new(center.x.round(), center.y.round());
    painter.line_segment(
        [Pos2::new(c.x - half, c.y), Pos2::new(c.x + half, c.y)],
        stroke,
    );
}

/// Paints a straight-edged trapezoid hunk connector between two panes.
pub(super) fn paint_hunk_connector(painter: &egui::Painter, spec: &HunkConnectorSpec) {
    let quad = vec![
        Pos2::new(spec.x0, spec.ly0),
        Pos2::new(spec.x1, spec.ry0),
        Pos2::new(spec.x1, spec.ry1),
        Pos2::new(spec.x0, spec.ly1),
    ];
    painter.add(egui::Shape::convex_polygon(quad, spec.fill, Stroke::NONE));
    let edge_stroke = Stroke::new(1.0_f32, spec.stroke_col);
    painter.line_segment(
        [Pos2::new(spec.x0, spec.ly0), Pos2::new(spec.x1, spec.ry0)],
        edge_stroke,
    );
    painter.line_segment(
        [Pos2::new(spec.x0, spec.ly1), Pos2::new(spec.x1, spec.ry1)],
        edge_stroke,
    );
}
