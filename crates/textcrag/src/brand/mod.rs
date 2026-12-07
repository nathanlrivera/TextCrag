//! **`TextCrag` — Basalt Monolith** visual brand identity:
//! HiDPI-crisp `egui` vector emblem (`Mesh` Gouraud-shaded basalt crag + Caret Ice I-beam),
//! theme-adaptive Empty Editor watermark, `Text|Crag` typographic wordmark lockup,
//! and runtime `egui::IconData` window icon generator.

mod icon_gen;

#[cfg(test)]
mod tests;

#[cfg(any(not(target_os = "macos"), test))]
pub(crate) use icon_gen::rasterize_brand_icon_rgba;
pub(crate) use icon_gen::{encode_brand_ico, rasterize_icon_rgba};

use crate::theme::ThemePalette;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use std::sync::Arc;

pub(crate) const APP_NAME: &str = "TextCrag";
pub(crate) const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const APP_TAGLINE: &str = "Rock-solid text editing.";
pub(crate) const APP_SUBTITLE: &str = "Project navigation · Structural editing · Integrated Git";
pub(crate) const APP_WINDOW_TITLE: &str = "TextCrag";
pub(crate) const APP_LICENSE: &str = "MIT";
pub(crate) const APP_COPYRIGHT: &str = "Copyright 2026 Nathan Rivera";
pub(crate) const APP_REPOSITORY_URL: &str = "https://github.com/nathanlrivera/TextCrag";

// Canonical Basalt Monolith palette tokens
pub(crate) const OBSIDIAN_BG: Color32 = Color32::from_rgb(0x1E, 0x21, 0x24);
pub(crate) const TILE_STROKE: Color32 = Color32::from_rgb(0x4D, 0x58, 0x66);
pub(crate) const GLACIER_TOP: [u8; 3] = [0x74, 0xBA, 0xFF];
pub(crate) const COBALT_BOT: [u8; 3] = [0x4A, 0x88, 0xC7];
pub(crate) const SLATE_TOP: [u8; 3] = [0x43, 0x6F, 0x9E];
pub(crate) const SLATE_BOT: [u8; 3] = [0x27, 0x41, 0x5E];
pub(crate) const CARET_ICE: Color32 = Color32::from_rgb(0xE6, 0xF1, 0xFF);

/// Per-facet Gouraud gradient endpoints and caret color for [`paint_crag_facets`].
struct CragFacetPalette {
    left_top: [u8; 3],
    left_bot: [u8; 3],
    right_top: [u8; 3],
    right_bot: [u8; 3],
    caret: Color32,
}

fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let r = (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8;
    let g = (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8;
    let bl = (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8;
    Color32::from_rgb(r, g, bl)
}

/// Blends an opaque foreground color onto an opaque background color at `alpha`,
/// producing an exact opaque `Color32` immune to premultiplied-alpha drift across themes.
pub(crate) fn blend_onto(bg: Color32, fg: Color32, alpha: f32) -> Color32 {
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    let r = (bg.r() as f32 * inv + fg.r() as f32 * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    let g = (bg.g() as f32 * inv + fg.g() as f32 * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    let b = (bg.b() as f32 * inv + fg.b() as f32 * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    Color32::from_rgb(r, g, b)
}

/// Generates the crisp 128×128 supersampled **Basalt Monolith** icon for `ViewportBuilder::with_icon`
/// so Windows `WM_SETICON(ICON_BIG)` stays razor-sharp across 100%–225% 4K taskbars and Alt-Tab.
#[cfg(any(not(target_os = "macos"), test))]
pub(crate) fn app_window_icon() -> Arc<egui::IconData> {
    let size = 128u32;
    let rgba = rasterize_brand_icon_rgba(size);
    Arc::new(egui::IconData {
        rgba,
        width: size,
        height: size,
    })
}

/// Generates a 256×256 macOS HIG-padded **Basalt Monolith** Dock icon for unbundled
/// `cargo run` launches on macOS (bundled `.app` launches use `Contents/Resources/TextCrag.icns`
/// natively without overriding `NSApplication.applicationIconImage`).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn app_macos_dock_icon() -> Arc<egui::IconData> {
    let size = 256u32;
    let rgba = rasterize_icon_rgba(size, true);
    Arc::new(egui::IconData {
        rgba,
        width: size,
        height: size,
    })
}

/// Helper pushing the hero-scaled left and right faceted crag meshes into `painter` using exact
/// non-overlapping convex triangles with per-vertex Gouraud color gradients.
fn paint_crag_facets(
    painter: &Painter,
    pt: impl Fn(f32, f32) -> Pos2,
    palette: &CragFacetPalette,
    u: f32,
) {
    let mut mesh = Mesh::default();

    // Left sunlit crag: L0..L4 partitioned cleanly into [0,1,2], [0,2,4], [2,3,4]
    let left_pts: [(f32, f32); 5] = [
        (14.0, 107.0), // 0
        (29.5, 61.0),  // 1
        (40.5, 66.0),  // 2
        (58.0, 19.0),  // 3
        (58.0, 107.0), // 4
    ];
    for &(x, y) in &left_pts {
        let t = ((y - 19.0) / 88.0).clamp(0.0, 1.0);
        mesh.vertices.push(Vertex {
            pos: pt(x, y),
            uv: WHITE_UV,
            color: lerp_rgb(palette.left_top, palette.left_bot, t),
        });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 4, 2, 3, 4]);

    // Right shadowed crag: R0..R4 partitioned cleanly into [5,6,9], [9,6,8], [6,7,8]
    let right_pts: [(f32, f32); 5] = [
        (70.0, 31.0),   // 5
        (90.0, 55.0),   // 6
        (99.5, 50.0),   // 7
        (114.0, 107.0), // 8
        (70.0, 107.0),  // 9
    ];
    for &(x, y) in &right_pts {
        let t = ((y - 31.0) / 76.0).clamp(0.0, 1.0);
        mesh.vertices.push(Vertex {
            pos: pt(x, y),
            uv: WHITE_UV,
            color: lerp_rgb(palette.right_top, palette.right_bot, t),
        });
    }
    mesh.indices.extend_from_slice(&[5, 6, 9, 9, 6, 8, 6, 7, 8]);

    painter.add(Shape::mesh(mesh));

    // Central luminous I-beam Caret
    let serif_r = (2.0 * u).clamp(0.5, 4.0);
    let top_bar = Rect::from_min_max(pt(50.0, 14.0), pt(78.0, 20.0));
    let bot_bar = Rect::from_min_max(pt(50.0, 108.0), pt(78.0, 114.0));
    let stem_w = (5.2 * u).max(1.6);
    let stem_cx = pt(64.0, 64.0).x;
    let stem = Rect::from_min_max(
        Pos2::new(stem_cx - stem_w * 0.5, pt(64.0, 17.0).y),
        Pos2::new(stem_cx + stem_w * 0.5, pt(64.0, 111.0).y),
    );
    painter.rect_filled(top_bar, serif_r, palette.caret);
    painter.rect_filled(stem, 0.0, palette.caret);
    painter.rect_filled(bot_bar, serif_r, palette.caret);
}

/// Paints the full **Basalt Monolith** app icon (Windows 11 full-keyline Obsidian plate +
/// faceted crag + Caret Ice I-beam) centered cleanly inside `rect`.
pub(crate) fn paint_brand_emblem(painter: &Painter, rect: Rect) {
    let sz = rect.width().min(rect.height()).max(12.0);
    let origin = Pos2::new(rect.center().x - sz * 0.5, rect.center().y - sz * 0.5);
    let u = sz / 128.0;
    let pt = |x: f32, y: f32| Pos2::new(origin.x + x * u, origin.y + y * u);

    let tile_r = Rect::from_min_max(pt(2.0, 2.0), pt(126.0, 126.0));
    let corner_r = (26.0 * u).clamp(2.0, 52.0);
    painter.rect_filled(tile_r, corner_r, OBSIDIAN_BG);
    // Subtle top sheen band inside the tile matching the top-lit Obsidian plate
    let sheen_r = Rect::from_min_max(pt(4.0, 4.0), pt(124.0, 58.0));
    painter.rect_filled(
        sheen_r,
        (24.0 * u).clamp(2.0, 48.0),
        Color32::from_rgba_unmultiplied(0x52, 0x62, 0x75, 22),
    );
    painter.rect_stroke(
        tile_r,
        corner_r,
        Stroke::new((2.2 * u).clamp(1.0, 2.5), TILE_STROKE),
        egui::StrokeKind::Inside,
    );

    let facets = CragFacetPalette {
        left_top: GLACIER_TOP,
        left_bot: COBALT_BOT,
        right_top: SLATE_TOP,
        right_bot: SLATE_BOT,
        caret: CARET_ICE,
    };
    paint_crag_facets(painter, pt, &facets, u);
}

/// Paints the tileless etched **Basalt Monolith** watermark centered at `center`,
/// calibrated for refined contrast across Basalt Monolith, Graphite Slate, Limestone Light, and High Contrast.
pub(crate) fn paint_brand_watermark(
    painter: &Painter,
    center: Pos2,
    size: f32,
    pal: &ThemePalette,
) {
    let sz = size.max(20.0);
    let u = sz / 108.0;
    let pt = |x: f32, y: f32| Pos2::new(center.x + (x - 64.0) * u, center.y + (y - 64.0) * u);

    let bg = pal.editor_bg;
    let is_hc = !pal.is_light && bg == Color32::BLACK;

    let (left_top_c, left_bot_c, right_top_c, right_bot_c, caret_c) = if pal.is_light {
        (
            blend_onto(bg, Color32::from_rgb(0x4A, 0x88, 0xC7), 0.24),
            blend_onto(bg, Color32::from_rgb(0x6C, 0xB2, 0xF7), 0.17),
            blend_onto(bg, Color32::from_rgb(0x6E, 0x7B, 0x8B), 0.20),
            blend_onto(bg, Color32::from_rgb(0x88, 0x94, 0xA2), 0.14),
            blend_onto(bg, pal.tab_underline, 0.72),
        )
    } else if is_hc {
        (
            Color32::from_rgb(0x32, 0x56, 0x78),
            Color32::from_rgb(0x22, 0x3C, 0x56),
            Color32::from_rgb(0x20, 0x2E, 0x3D),
            Color32::from_rgb(0x16, 0x20, 0x2B),
            blend_onto(bg, pal.tab_underline, 0.70),
        )
    } else if bg.r() < 0x20 {
        // Deep Obsidian (Basalt Monolith) — boosted facet contrast over #16181B
        (
            blend_onto(bg, Color32::from_rgb(0x6C, 0xB2, 0xF7), 0.32),
            blend_onto(bg, Color32::from_rgb(0x4A, 0x88, 0xC7), 0.23),
            blend_onto(bg, Color32::from_rgb(0x5A, 0x6A, 0x7D), 0.42),
            blend_onto(bg, Color32::from_rgb(0x3D, 0x4A, 0x59), 0.30),
            blend_onto(bg, pal.text_accent, 0.72),
        )
    } else {
        (
            blend_onto(bg, Color32::from_rgb(0x6C, 0xB2, 0xF7), 0.28),
            blend_onto(bg, Color32::from_rgb(0x4A, 0x88, 0xC7), 0.20),
            blend_onto(bg, Color32::from_rgb(0x5A, 0x66, 0x73), 0.36),
            blend_onto(bg, Color32::from_rgb(0x43, 0x4B, 0x54), 0.26),
            blend_onto(bg, pal.text_accent, 0.66),
        )
    };

    let facets = CragFacetPalette {
        left_top: [left_top_c.r(), left_top_c.g(), left_top_c.b()],
        left_bot: [left_bot_c.r(), left_bot_c.g(), left_bot_c.b()],
        right_top: [right_top_c.r(), right_top_c.g(), right_top_c.b()],
        right_bot: [right_bot_c.r(), right_bot_c.g(), right_bot_c.b()],
        caret: caret_c,
    };
    paint_crag_facets(painter, pt, &facets, u);
}

/// Measures the bounding size `(width, height)` of the `Text|Crag` typographic wordmark lockup.
pub(crate) fn measure_brand_wordmark(painter: &Painter, font_size: f32) -> Vec2 {
    let font = FontId::proportional(font_size);
    let g_text = painter.layout_no_wrap("Text".to_owned(), font.clone(), Color32::WHITE);
    let g_crag = painter.layout_no_wrap("Crag".to_owned(), font, Color32::WHITE);
    let bar_w = (font_size / 9.0).round().clamp(2.0, 3.0);
    let gap = (font_size * 0.19).round().clamp(3.0, 5.0);
    let total_w = g_text.size().x + gap + bar_w + gap + g_crag.size().x + 0.6;
    let total_h = g_text.size().y.max(g_crag.size().y);
    Vec2::new(total_w, total_h)
}

/// Paints the `Text|Crag` wordmark lockup centered at `center`, returning its painted rect.
pub(crate) fn paint_brand_wordmark(
    painter: &Painter,
    center: Pos2,
    font_size: f32,
    watermark_mode: bool,
    pal: &ThemePalette,
) -> Rect {
    let size = measure_brand_wordmark(painter, font_size);
    let left_center = Pos2::new((center.x - size.x * 0.5).round(), center.y.round());
    paint_brand_wordmark_left(painter, left_center, font_size, watermark_mode, pal)
}

/// Paints the `Text|Crag` wordmark lockup left-aligned at `left_center`, returning its painted rect.
pub(crate) fn paint_brand_wordmark_left(
    painter: &Painter,
    left_center: Pos2,
    font_size: f32,
    watermark_mode: bool,
    pal: &ThemePalette,
) -> Rect {
    let font = FontId::proportional(font_size);
    let (text_col, bar_col, crag_col) = if watermark_mode {
        (
            blend_onto(pal.editor_bg, pal.text_muted, 0.90),
            blend_onto(pal.editor_bg, pal.tab_underline, 0.88),
            blend_onto(pal.editor_bg, pal.text_primary, 0.95),
        )
    } else {
        (pal.text_primary, pal.tab_underline, pal.text_bright)
    };

    let g_text = painter.layout_no_wrap("Text".to_owned(), font.clone(), text_col);
    let g_crag = painter.layout_no_wrap("Crag".to_owned(), font, crag_col);
    let text_w = g_text.size().x;
    let crag_w = g_crag.size().x;
    let h = g_text.size().y.max(g_crag.size().y);

    let bar_w = (font_size / 9.0).round().clamp(2.0, 3.0);
    let gap = (font_size * 0.19).round().clamp(3.0, 5.0);
    let bar_h = (font_size * 0.86).round().max(12.0);

    let x0 = left_center.x;
    let cy = left_center.y;

    painter.galley(
        Pos2::new(x0, cy - g_text.size().y * 0.5),
        g_text,
        Color32::TRANSPARENT,
    );

    let bar_x = (x0 + text_w + gap).round();
    let bar_r = Rect::from_min_size(
        Pos2::new(bar_x, (cy - bar_h * 0.5).round()),
        Vec2::new(bar_w, bar_h),
    );
    painter.rect_filled(bar_r, 1.0, bar_col);

    let crag_x = bar_x + bar_w + gap;
    let crag_y = cy - g_crag.size().y * 0.5;
    // Crisp optical semi-bold reinforcement on "Crag" to balance regular "Text"
    painter.galley(
        Pos2::new(crag_x + 0.55, crag_y),
        g_crag.clone(),
        Color32::TRANSPARENT,
    );
    painter.galley(Pos2::new(crag_x, crag_y), g_crag, Color32::TRANSPARENT);

    let total_w = (crag_x + crag_w + 0.6) - x0;
    Rect::from_min_size(Pos2::new(x0, cy - h * 0.5), Vec2::new(total_w, h))
}
