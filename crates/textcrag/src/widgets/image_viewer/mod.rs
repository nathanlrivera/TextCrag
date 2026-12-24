//! Native image viewer widget (`PNG`, `JPEG`, `GIF`, `WebP`, `BMP`, `ICO`, `TIFF`, `SVG`):
//! checkerboard transparency backdrop, shrink-to-fit sizing, cursor-anchored wheel zoom,
//! drag pan, crisp nearest-neighbor zoom above 100%, animated GIF/WebP playback controls,
//! SVG `Preview | Split | Code` switcher, and `Copy Image` action.

mod decode;
mod model;

#[cfg(test)]
mod tests;

pub(crate) use decode::{
    color_image_to_unmultiplied_rgba, decode_contained_image_from_path, decode_image_bytes,
    decode_image_from_path, decode_svg_bytes, DecodedImageAsset, MAX_SVG_SOURCE_BYTES,
};
pub(crate) use model::{
    detect_diff_side_image_format, detect_image_format, detect_image_format_from_path,
    format_actual_size_tooltip, format_byte_delta, format_byte_size, format_dims_delta,
    is_raster_image_path, quantize_svg_raster_max_side, zoom_around_point, ImageFitMode,
    ImageFormatKind, ImageViewState, SvgViewMode, MAX_IMAGE_ZOOM, MIN_IMAGE_ZOOM,
};

use crate::platform_shell::{reveal_in_os_label, CopyPathKind};
use crate::theme::{compact_button, font_ui_medium, ThemePalette};
use crate::widgets::icons::{paint_icon, UiIcon};
use crate::widgets::menu_and_bars::{menu_row, menu_separator};
use egui::{
    Color32, ColorImage, CornerRadius, FontId, Id, Key, PointerButton, Pos2, Rect, Sense, Stroke,
    TextureHandle, TextureOptions, Ui, Vec2,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

const MAX_GPU_ANIM_CACHE_BYTES: usize = 64 * 1024 * 1024;
const MAX_GPU_ANIM_CACHE_FRAMES: usize = 64;

/// Current decode status for an image buffer or diff side.
#[derive(Debug, Clone)]
pub(crate) enum ImageLoadState {
    Loading,
    Ready(Arc<DecodedImageAsset>),
    Error(String),
}

/// Per-view bounded GPU texture cache keyed by monotonic [`DecodedImageAsset::asset_id`],
/// sampling filter (`use_nearest`), and animation frame index (immune to allocator pointer ABA).
#[derive(Default, Clone)]
pub(crate) struct ImageTextureCache {
    asset_id: u64,
    use_nearest: bool,
    frames: HashMap<usize, TextureHandle>,
    total_bytes: usize,
}

impl std::fmt::Debug for ImageTextureCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageTextureCache")
            .field("asset_id", &self.asset_id)
            .field("use_nearest", &self.use_nearest)
            .field("cached_frames", &self.frames.len())
            .field("total_bytes", &self.total_bytes)
            .finish()
    }
}

impl ImageTextureCache {
    /// Drops all uploaded GPU textures immediately.
    pub(crate) fn clear(&mut self) {
        self.frames.clear();
        self.asset_id = 0;
        self.total_bytes = 0;
    }

    #[cfg(test)]
    pub(crate) fn cached_frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Returns a GPU texture handle for `(asset.asset_id, frame_idx, use_nearest)`, uploading only
    /// on cache miss and caching animation frames within strict VRAM bounds.
    pub(crate) fn ensure_for_frame(
        &mut self,
        ctx: &egui::Context,
        asset: &DecodedImageAsset,
        frame_idx: usize,
        use_nearest: bool,
    ) -> Option<TextureHandle> {
        let count = asset.frames.len();
        if count == 0 {
            return None;
        }
        let idx = frame_idx % count;
        if self.asset_id != asset.asset_id || self.use_nearest != use_nearest {
            self.clear();
            self.asset_id = asset.asset_id;
            self.use_nearest = use_nearest;
        }
        if let Some(handle) = self.frames.get(&idx) {
            return Some(handle.clone());
        }
        let color_img = asset.frame_image(idx)?;
        let frame_bytes = color_img.pixels().len().saturating_mul(4);
        if self.frames.len() >= MAX_GPU_ANIM_CACHE_FRAMES
            || (!self.frames.is_empty()
                && self.total_bytes.saturating_add(frame_bytes) > MAX_GPU_ANIM_CACHE_BYTES)
        {
            self.frames.clear();
            self.total_bytes = 0;
        }
        let opts = if use_nearest {
            TextureOptions::NEAREST
        } else {
            TextureOptions::LINEAR
        };
        let handle = ctx.load_texture(
            format!("img_{}_{}", asset.asset_id, idx),
            (**color_img).clone(),
            opts,
        );
        self.total_bytes = self.total_bytes.saturating_add(frame_bytes);
        self.frames.insert(idx, handle.clone());
        Some(handle)
    }
}

/// Shared 2×2 repeating checkerboard texture cached per `(light_col, dark_col)` in `egui::Context`.
#[derive(Clone)]
struct CachedCheckerTexture {
    light: Color32,
    dark: Color32,
    handle: TextureHandle,
}

fn ensure_checkerboard_texture(ctx: &egui::Context, pal: &ThemePalette) -> TextureHandle {
    let (light, dark) = if pal.is_light {
        (
            Color32::from_rgb(0xEC, 0xEE, 0xF2),
            Color32::from_rgb(0xD5, 0xD9, 0xE0),
        )
    } else {
        (
            Color32::from_rgb(0x32, 0x36, 0x3C),
            Color32::from_rgb(0x25, 0x28, 0x2D),
        )
    };
    let cache_id = Id::unique("textcrag_img_checker_tex");
    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedCheckerTexture>(cache_id)) {
        if cached.light == light && cached.dark == dark {
            return cached.handle;
        }
    }
    let img = ColorImage::new([2, 2], vec![light, dark, dark, light]);
    let handle = ctx.load_texture("textcrag_checkerboard", img, TextureOptions::NEAREST_REPEAT);
    ctx.data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedCheckerTexture {
                light,
                dark,
                handle: handle.clone(),
            },
        );
    });
    handle
}

/// Paints a repeating screen-space checkerboard inside `visible_rect` anchored to `origin` in 1 quad.
pub(crate) fn paint_checkerboard_backdrop(
    ui: &Ui,
    visible_rect: Rect,
    origin: Pos2,
    pal: &ThemePalette,
) {
    if visible_rect.width() <= 0.0 || visible_rect.height() <= 0.0 {
        return;
    }
    let checker = ensure_checkerboard_texture(ui.ctx(), pal);
    let tile_px = (8.0 * pal.m.scale).round().max(6.0);
    let period = tile_px * 2.0;
    let u0 = (visible_rect.min.x - origin.x) / period;
    let v0 = (visible_rect.min.y - origin.y) / period;
    let u1 = (visible_rect.max.x - origin.x) / period;
    let v1 = (visible_rect.max.y - origin.y) / period;
    ui.painter().image(
        checker.id(),
        visible_rect,
        Rect::from_min_max(Pos2::new(u0, v0), Pos2::new(u1, v1)),
        Color32::WHITE,
    );
}

/// Outcome returned by rendering [`show_image_viewer`].
#[derive(Default)]
pub(crate) struct ImageViewerOutcome {
    pub(crate) clicked_focus: bool,
    pub(crate) copy_image: Option<Arc<ColorImage>>,
    pub(crate) copy_path: Option<CopyPathKind>,
    pub(crate) reveal_in_project: bool,
    pub(crate) reveal_in_os: bool,
    pub(crate) switch_to_hex: bool,
}

/// Borrowed inputs for [`show_image_viewer`].
pub(crate) struct ImageViewerCtx<'a> {
    pub(crate) id_salt: Id,
    pub(crate) format_hint: ImageFormatKind,
    pub(crate) is_svg: bool,
    pub(crate) has_file_path: bool,
    pub(crate) in_project: bool,
    pub(crate) fallback_button_label: Option<&'static str>,
    pub(crate) is_focused: bool,
    pub(crate) allow_input: bool,
    pub(crate) allow_animate: bool,
    pub(crate) pal: &'a ThemePalette,
}

/// Renders a compact segmented button (`Preview`, `Split`, `Code`) for SVG or Diff mode switching.
pub(crate) fn toolbar_segment_button(
    ui: &mut Ui,
    label: &str,
    active: bool,
    tooltip: &str,
    height: f32,
    pal: &ThemePalette,
) -> bool {
    let font = if active {
        font_ui_medium(pal.m.font_sm)
    } else {
        FontId::proportional(pal.m.font_sm)
    };
    let text_col = if active {
        pal.text_accent
    } else {
        pal.text_primary
    };
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_col);
    let w = (g.size().x + 14.0).round();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::click());
    let bg = if active {
        pal.accent_soft
    } else if resp.hovered() {
        pal.stripe_hover
    } else {
        pal.surface_raised
    };
    let border = if active {
        pal.accent_border
    } else {
        pal.border_control
    };
    let rad = CornerRadius::same(pal.control_radius);
    ui.painter().rect_filled(rect, rad, bg);
    ui.painter().rect_stroke(
        rect,
        rad,
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(
        Pos2::new(
            rect.center().x - g.size().x * 0.5,
            rect.center().y - g.size().y * 0.5,
        ),
        g,
        text_col,
    );
    let resp = if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    };
    resp.clicked()
}

/// Renders a square toolbar icon button matching `TextCrag`'s diff/editor header style.
pub(crate) fn toolbar_icon_btn(
    ui: &mut Ui,
    icon: UiIcon,
    tooltip: &str,
    size: f32,
    pal: &ThemePalette,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let rad = CornerRadius::same(pal.control_radius);
    if resp.hovered() {
        ui.painter().rect_filled(rect, rad, pal.stripe_hover);
    }
    let col = if resp.hovered() {
        pal.text_bright
    } else {
        pal.text_primary
    };
    paint_icon(
        ui.painter(),
        rect.center(),
        (pal.m.icon_sz - 2.0).max(12.0),
        icon,
        col,
    );
    let resp = if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    };
    resp.clicked()
}

/// Computes the image viewer / SVG header toolbar height so both left segment/icon buttons and
/// right-aligned `compact_button` controls (`pal.m.row_h.max(26.0)`) fit inside `inner_bar`
/// (`shrink2(8, 3)`) with vertical breathing room across all UI font sizes (11–24pt).
fn image_toolbar_height(pal: &ThemePalette) -> f32 {
    (pal.m.row_h.max(26.0) + 8.0).round()
}

/// Renders a slim SVG header bar (`Preview | Split | Code`) above the XML editor when in `Code` mode.
pub(crate) fn show_svg_code_header(
    ui: &mut Ui,
    view: &mut ImageViewState,
    allow_input: bool,
    pal: &ThemePalette,
) -> bool {
    let mut clicked_focus = false;
    let bar_h = image_toolbar_height(pal);
    let (bar_rect, bar_resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(1.0), bar_h),
        Sense::click(),
    );
    if allow_input && bar_resp.clicked() {
        clicked_focus = true;
    }
    ui.painter().rect_filled(bar_rect, 0.0, pal.chrome_bg);
    ui.painter().line_segment(
        [
            Pos2::new(bar_rect.min.x, bar_rect.max.y - 0.5),
            Pos2::new(bar_rect.max.x, bar_rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );

    let inner = bar_rect.shrink2(Vec2::new(8.0, 3.0));
    let btn_h = (bar_h - 8.0).max(20.0);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.set_clip_rect(inner.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing.x = 4.0;
    if toolbar_segment_button(
        &mut child,
        "Preview",
        view.svg_mode == SvgViewMode::Preview,
        "Show rendered SVG preview",
        btn_h,
        pal,
    ) && allow_input
    {
        view.svg_mode = SvgViewMode::Preview;
        clicked_focus = true;
    }
    if toolbar_segment_button(
        &mut child,
        "Split",
        view.svg_mode == SvgViewMode::Split,
        "Show XML source alongside live SVG preview",
        btn_h,
        pal,
    ) && allow_input
    {
        view.svg_mode = SvgViewMode::Split;
        clicked_focus = true;
    }
    if toolbar_segment_button(
        &mut child,
        "Code",
        view.svg_mode == SvgViewMode::Code,
        "Show SVG XML source editor",
        btn_h,
        pal,
    ) && allow_input
    {
        view.svg_mode = SvgViewMode::Code;
        clicked_focus = true;
    }
    child.add_space(6.0);
    child.label(
        egui::RichText::new("SVG XML Source")
            .font(FontId::proportional(pal.m.font_sm))
            .color(pal.text_muted),
    );
    clicked_focus
}

/// Borrowed layout and input parameters for [`paint_image_canvas_pane`].
pub(crate) struct ImageCanvasPaneCtx<'a> {
    pub(crate) canvas_rect: Rect,
    pub(crate) id: Id,
    pub(crate) allow_input: bool,
    pub(crate) pal: &'a ThemePalette,
}

/// Renders an interactive checkerboard + image canvas inside `pane.canvas_rect` with
/// zoom-around-cursor wheel input and click-drag panning. Returns `true` if clicked to focus.
pub(crate) fn paint_image_canvas_pane(
    ui: &mut Ui,
    pane: &ImageCanvasPaneCtx<'_>,
    asset: &DecodedImageAsset,
    tex_cache: &mut ImageTextureCache,
    view: &mut ImageViewState,
) -> bool {
    paint_image_canvas_pane_with_resp(ui, pane, asset, tex_cache, view).0
}

fn paint_image_canvas_pane_with_resp(
    ui: &mut Ui,
    pane: &ImageCanvasPaneCtx<'_>,
    asset: &DecodedImageAsset,
    tex_cache: &mut ImageTextureCache,
    view: &mut ImageViewState,
) -> (bool, egui::Response) {
    let ImageCanvasPaneCtx {
        canvas_rect,
        id,
        allow_input,
        pal,
    } = *pane;
    let mut clicked_focus = false;
    ui.painter().rect_filled(canvas_rect, 0.0, pal.editor_bg);

    let resp = ui.interact(canvas_rect, id, Sense::click_and_drag());
    if allow_input && (resp.clicked() || resp.drag_started()) {
        clicked_focus = true;
    }

    let nat_w = asset.natural_width.max(1) as f32;
    let nat_h = asset.natural_height.max(1) as f32;
    let canvas_sz = canvas_rect.size();
    let mut cur_zoom = view.effective_zoom(nat_w, nat_h, canvas_sz);

    if allow_input {
        // Click-and-drag pan (primary or middle mouse button).
        if resp.dragged_by(PointerButton::Primary) || resp.dragged_by(PointerButton::Middle) {
            view.pan_offset += resp.drag_delta();
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }

        // Mouse-wheel / trackpad zoom & pan when hovering canvas.
        if resp.hovered() {
            let (raw_scroll, zoom_delta, modifiers, hover_pos) = ui.ctx().input(|i| {
                let raw_wheel = i.events.iter().fold(Vec2::ZERO, |acc, ev| match ev {
                    egui::Event::MouseWheel { unit, delta, .. } => {
                        let scale = match unit {
                            egui::MouseWheelUnit::Point => 1.0,
                            egui::MouseWheelUnit::Line => 40.0,
                            egui::MouseWheelUnit::Page => canvas_rect.height().max(1.0),
                        };
                        acc + *delta * scale
                    }
                    _ => acc,
                });
                (
                    raw_wheel,
                    i.zoom_delta(),
                    i.modifiers,
                    i.pointer.hover_pos(),
                )
            });
            let cursor_off = hover_pos.map_or(Vec2::ZERO, |p| p - canvas_rect.center());
            if (zoom_delta - 1.0).abs() > 0.001 {
                let next_zoom = (cur_zoom * zoom_delta).clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM);
                view.pan_offset =
                    zoom_around_point(cur_zoom, next_zoom, cursor_off, view.pan_offset);
                view.fit_mode = ImageFitMode::Custom(next_zoom);
                cur_zoom = next_zoom;
            } else if raw_scroll != Vec2::ZERO {
                if modifiers.shift || modifiers.alt {
                    // Shift/Alt + wheel pans.
                    let pan_delta = if modifiers.shift && raw_scroll.x.abs() < 0.01 {
                        Vec2::new(raw_scroll.y, 0.0)
                    } else {
                        raw_scroll
                    };
                    view.pan_offset += pan_delta;
                } else if raw_scroll.y.abs() > 0.01 {
                    // Plain mouse wheel zooms smoothly toward the cursor.
                    let factor = (raw_scroll.y * 0.0025).exp().clamp(0.5, 2.0);
                    let next_zoom = (cur_zoom * factor).clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM);
                    view.pan_offset =
                        zoom_around_point(cur_zoom, next_zoom, cursor_off, view.pan_offset);
                    view.fit_mode = ImageFitMode::Custom(next_zoom);
                    cur_zoom = next_zoom;
                }
            }
        }
    }

    view.last_effective_zoom = cur_zoom;

    let disp_w = (nat_w * cur_zoom).max(1.0);
    let disp_h = (nat_h * cur_zoom).max(1.0);
    let center = canvas_rect.center() + view.pan_offset;
    let img_rect = Rect::from_center_size(center, Vec2::new(disp_w, disp_h));
    let clipped_img_rect = img_rect.intersect(canvas_rect);

    // Nearest-neighbor magnification when zoomed past 100% for crisp pixels (raster);
    // SVGs re-rasterize crisply via quantized buckets so linear sampling avoids aliasing.
    let use_nearest = asset.format.is_raster() && cur_zoom > 1.001;
    let frame_idx = if asset.frames.is_empty() {
        0
    } else {
        view.current_frame % asset.frames.len()
    };

    let clipped_canvas = canvas_rect.intersect(ui.clip_rect());
    let painter = ui.painter_at(clipped_canvas);
    let visible_img_rect = clipped_img_rect.intersect(clipped_canvas);
    if visible_img_rect.is_positive() {
        paint_checkerboard_backdrop(ui, visible_img_rect, img_rect.min, pal);
        if let Some(tex) = tex_cache.ensure_for_frame(ui.ctx(), asset, frame_idx, use_nearest) {
            painter.image(
                tex.id(),
                img_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        painter.rect_stroke(
            img_rect,
            0.0,
            Stroke::new(1.0_f32, pal.border_light.gamma_multiply(0.55)),
            egui::StrokeKind::Outside,
        );
    }

    (clicked_focus, resp)
}

/// Renders the full native Image Viewer (compact header toolbar + interactive canvas).
pub(crate) fn show_image_viewer(
    ui: &mut Ui,
    load_state: &ImageLoadState,
    tex_cache: &mut ImageTextureCache,
    view: &mut ImageViewState,
    ctx_data: &ImageViewerCtx<'_>,
) -> ImageViewerOutcome {
    let mut out = ImageViewerOutcome::default();
    let pal = ctx_data.pal;
    let total_rect = ui.available_rect_before_wrap();
    if total_rect.width() < 20.0 || total_rect.height() < 20.0 {
        let _ = ui.allocate_rect(total_rect, Sense::hover());
        return out;
    }
    let bar_h = image_toolbar_height(pal);
    let bar_rect = Rect::from_min_size(total_rect.min, Vec2::new(total_rect.width(), bar_h));
    let canvas_rect = Rect::from_min_max(
        Pos2::new(
            total_rect.min.x,
            (total_rect.min.y + bar_h).min(total_rect.max.y),
        ),
        total_rect.max,
    );

    // Advance animation clock if ready & visible & focused.
    let ready_asset = match load_state {
        ImageLoadState::Ready(asset) => Some(asset),
        ImageLoadState::Loading | ImageLoadState::Error(_) => {
            tex_cache.clear();
            None
        }
    };
    if let Some(asset) = ready_asset {
        let frame_count = asset.frames.len();
        if frame_count > 1 {
            if let Some(wait) =
                view.advance_animation(Instant::now(), asset.frame_delays(), ctx_data.allow_animate)
            {
                ui.ctx().request_repaint_after(wait);
            }
        }
    }

    // Keyboard zoom/reset shortcuts when this image viewer has focus and no text input is active.
    if ctx_data.is_focused && ctx_data.allow_input && !ui.ctx().egui_wants_keyboard_input() {
        if let Some(asset) = ready_asset {
            let nat_w = asset.natural_width.max(1) as f32;
            let nat_h = asset.natural_height.max(1) as f32;
            let canvas_sz = canvas_rect.size();
            let (zoom_in, zoom_out, reset_one, fit_win, toggle_play) = ui.ctx().input(|i| {
                let cmd = i.modifiers.command || i.modifiers.ctrl;
                let alt = i.modifiers.alt;
                let zi = !alt && (i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals));
                let zo = !alt && i.key_pressed(Key::Minus);
                let r1 = cmd && !alt && !i.modifiers.shift && i.key_pressed(Key::Num0);
                let fit = !cmd && !alt && i.key_pressed(Key::F);
                let sp = !cmd && !alt && i.key_pressed(Key::Space);
                (zi, zo, r1, fit, sp)
            });
            if zoom_in {
                view.step_zoom(nat_w, nat_h, canvas_sz, 1.25);
            } else if zoom_out {
                view.step_zoom(nat_w, nat_h, canvas_sz, 0.8);
            } else if reset_one {
                view.reset_actual_size();
            } else if fit_win {
                view.reset_fit();
            } else if toggle_play && asset.frames.len() > 1 {
                view.playing = !view.playing;
                view.last_frame_instant = Some(Instant::now());
            }
        }
    }

    // Header toolbar background & bottom border
    ui.painter().rect_filled(bar_rect, 0.0, pal.chrome_bg);
    ui.painter().line_segment(
        [
            Pos2::new(bar_rect.min.x, bar_rect.max.y - 0.5),
            Pos2::new(bar_rect.max.x, bar_rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );

    let btn_h = (bar_h - 8.0).max(20.0);
    let inner_bar = bar_rect.shrink2(Vec2::new(8.0, 3.0));
    let mut bar_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(ctx_data.id_salt.with("hdr"))
            .max_rect(inner_bar)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    bar_ui.set_clip_rect(inner_bar.intersect(ui.clip_rect()));
    bar_ui.spacing_mut().item_spacing.x = 4.0;

    // Left controls: SVG mode switcher (when SVG) + format & metadata readout + animation controls
    if ctx_data.is_svg {
        if toolbar_segment_button(
            &mut bar_ui,
            "Preview",
            view.svg_mode == SvgViewMode::Preview,
            "Show rendered SVG preview",
            btn_h,
            pal,
        ) && ctx_data.allow_input
        {
            view.svg_mode = SvgViewMode::Preview;
            out.clicked_focus = true;
        }
        if toolbar_segment_button(
            &mut bar_ui,
            "Split",
            view.svg_mode == SvgViewMode::Split,
            "Show XML source alongside live SVG preview",
            btn_h,
            pal,
        ) && ctx_data.allow_input
        {
            view.svg_mode = SvgViewMode::Split;
            out.clicked_focus = true;
        }
        if toolbar_segment_button(
            &mut bar_ui,
            "Code",
            view.svg_mode == SvgViewMode::Code,
            "Show SVG XML source editor",
            btn_h,
            pal,
        ) && ctx_data.allow_input
        {
            view.svg_mode = SvgViewMode::Code;
            out.clicked_focus = true;
        }
        bar_ui.add_space(6.0);
    }

    let badge = ready_asset
        .map_or(ctx_data.format_hint, |a| a.format)
        .badge_label();
    bar_ui.label(
        egui::RichText::new(badge)
            .font(font_ui_medium(pal.m.font_sm))
            .color(pal.text_accent),
    );
    if let Some(asset) = ready_asset {
        bar_ui.label(
            egui::RichText::new(format!(
                "{} x {}  |  {}",
                asset.natural_width,
                asset.natural_height,
                format_byte_size(asset.file_size_bytes)
            ))
            .font(FontId::proportional(pal.m.font_sm))
            .color(pal.text_muted),
        );

        let frame_count = asset.frames.len();
        if frame_count > 1 {
            bar_ui.add_space(6.0);
            if toolbar_icon_btn(&mut bar_ui, UiIcon::Back, "Previous frame", btn_h, pal)
                && ctx_data.allow_input
            {
                view.playing = false;
                view.step_frame(-1, frame_count);
                out.clicked_focus = true;
            }
            let (play_ic, play_tip) = if view.playing {
                (UiIcon::Pause, "Pause animation (Space)")
            } else {
                (UiIcon::Play, "Play animation (Space)")
            };
            if toolbar_icon_btn(&mut bar_ui, play_ic, play_tip, btn_h, pal) && ctx_data.allow_input
            {
                view.playing = !view.playing;
                view.last_frame_instant = Some(Instant::now());
                out.clicked_focus = true;
            }
            if toolbar_icon_btn(&mut bar_ui, UiIcon::Forward, "Next frame", btn_h, pal)
                && ctx_data.allow_input
            {
                view.playing = false;
                view.step_frame(1, frame_count);
                out.clicked_focus = true;
            }
            let cur_1 = (view.current_frame % frame_count) + 1;
            let trunc = if asset.animation_truncated { "+" } else { "" };
            bar_ui.label(
                egui::RichText::new(format!("{cur_1}/{frame_count}{trunc}"))
                    .font(FontId::proportional(pal.m.font_sm))
                    .color(pal.text_muted),
            );
        }
    }

    // Right-aligned zoom controls & Copy Image button
    bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if let Some(asset) = ready_asset {
            let nat_w = asset.natural_width.max(1) as f32;
            let nat_h = asset.natural_height.max(1) as f32;
            let canvas_sz = canvas_rect.size();

            if compact_button(ui, "Copy Image", false, pal)
                .on_hover_text("Copy image to clipboard")
                .clicked()
                && ctx_data.allow_input
            {
                if let Some(img) = asset.frame_image(view.current_frame) {
                    out.copy_image = Some(Arc::clone(img));
                }
                out.clicked_focus = true;
            }
            if compact_button(
                ui,
                "Fit",
                matches!(view.fit_mode, ImageFitMode::FitToWindow),
                pal,
            )
            .on_hover_text("Fit image to viewport (F)")
            .clicked()
                && ctx_data.allow_input
            {
                view.reset_fit();
                out.clicked_focus = true;
            }
            let eff_z = view.effective_zoom(nat_w, nat_h, canvas_sz);
            if compact_button(ui, "1:1", (eff_z - 1.0).abs() < 0.01, pal)
                .on_hover_text(format_actual_size_tooltip(cfg!(target_os = "macos")))
                .clicked()
                && ctx_data.allow_input
            {
                view.reset_actual_size();
                out.clicked_focus = true;
            }
            if compact_button(ui, "+", false, pal)
                .on_hover_text("Zoom in (+)")
                .clicked()
                && ctx_data.allow_input
            {
                view.step_zoom(nat_w, nat_h, canvas_sz, 1.25);
                out.clicked_focus = true;
            }
            let pct = (eff_z * 100.0).round() as u32;
            ui.label(
                egui::RichText::new(format!("{pct}%"))
                    .font(FontId::proportional(pal.m.font_sm))
                    .color(pal.text_primary),
            );
            if compact_button(ui, "-", false, pal)
                .on_hover_text("Zoom out (-)")
                .clicked()
                && ctx_data.allow_input
            {
                view.step_zoom(nat_w, nat_h, canvas_sz, 0.8);
                out.clicked_focus = true;
            }
        }
    });

    // Main canvas body
    match load_state {
        ImageLoadState::Ready(asset) => {
            let mut canvas_ui = ui.new_child(egui::UiBuilder::new().max_rect(canvas_rect));
            canvas_ui.set_clip_rect(canvas_rect.intersect(ui.clip_rect()));
            let (clicked_focus, resp) = paint_image_canvas_pane_with_resp(
                &mut canvas_ui,
                &ImageCanvasPaneCtx {
                    canvas_rect,
                    id: ctx_data.id_salt.with("canvas"),
                    allow_input: ctx_data.allow_input,
                    pal,
                },
                asset,
                tex_cache,
                view,
            );
            if clicked_focus {
                out.clicked_focus = true;
            }
            let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());
            let nat_w = asset.natural_width.max(1) as f32;
            let nat_h = asset.natural_height.max(1) as f32;
            let canvas_sz = canvas_rect.size();
            resp.context_menu(|mui| {
                if modal_open || !ctx_data.allow_input {
                    mui.close();
                    return;
                }
                if menu_row(mui, None, "Copy Image", "", pal) {
                    if let Some(img) = asset.frame_image(view.current_frame) {
                        out.copy_image = Some(Arc::clone(img));
                    }
                    mui.close();
                }
                if ctx_data.has_file_path {
                    if menu_row(mui, None, "Copy Path", "", pal) {
                        out.copy_path = Some(CopyPathKind::Absolute);
                        mui.close();
                    }
                    if menu_row(mui, None, "Copy Relative Path", "", pal) {
                        out.copy_path = Some(CopyPathKind::Relative);
                        mui.close();
                    }
                }
                menu_separator(mui, pal);
                if menu_row(mui, None, "Zoom In", "+", pal) {
                    view.step_zoom(nat_w, nat_h, canvas_sz, 1.25);
                    mui.close();
                }
                if menu_row(mui, None, "Zoom Out", "-", pal) {
                    view.step_zoom(nat_w, nat_h, canvas_sz, 0.8);
                    mui.close();
                }
                let eff_z = view.effective_zoom(nat_w, nat_h, canvas_sz);
                if menu_row(
                    mui,
                    Some((eff_z - 1.0).abs() < 0.01),
                    "Actual Size (1:1)",
                    "",
                    pal,
                ) {
                    view.reset_actual_size();
                    mui.close();
                }
                if menu_row(
                    mui,
                    Some(matches!(view.fit_mode, ImageFitMode::FitToWindow)),
                    "Fit to Window",
                    "F",
                    pal,
                ) {
                    view.reset_fit();
                    mui.close();
                }
                if ctx_data.has_file_path {
                    menu_separator(mui, pal);
                    if ctx_data.in_project
                        && menu_row(mui, None, "Reveal in Project Panel", "", pal)
                    {
                        out.reveal_in_project = true;
                        mui.close();
                    }
                    if menu_row(mui, None, reveal_in_os_label(), "", pal) {
                        out.reveal_in_os = true;
                        mui.close();
                    }
                }
                if ctx_data.is_svg {
                    menu_separator(mui, pal);
                    if menu_row(
                        mui,
                        Some(view.svg_mode == SvgViewMode::Preview),
                        "Preview",
                        "",
                        pal,
                    ) {
                        view.svg_mode = SvgViewMode::Preview;
                        mui.close();
                    }
                    if menu_row(
                        mui,
                        Some(view.svg_mode == SvgViewMode::Split),
                        "Split",
                        "",
                        pal,
                    ) {
                        view.svg_mode = SvgViewMode::Split;
                        mui.close();
                    }
                    if menu_row(
                        mui,
                        Some(view.svg_mode == SvgViewMode::Code),
                        "Code",
                        "",
                        pal,
                    ) {
                        view.svg_mode = SvgViewMode::Code;
                        mui.close();
                    }
                }
            });
        }
        ImageLoadState::Loading => {
            let canvas_painter = ui.painter_at(canvas_rect.intersect(ui.clip_rect()));
            canvas_painter.rect_filled(canvas_rect, 0.0, pal.editor_bg);
            let resp = ui.interact(
                canvas_rect,
                ctx_data.id_salt.with("loading_bg"),
                Sense::click(),
            );
            if ctx_data.allow_input && resp.clicked() {
                out.clicked_focus = true;
            }
            canvas_painter.text(
                canvas_rect.center(),
                egui::Align2::CENTER_CENTER,
                "Decoding image...",
                FontId::proportional(pal.m.font_md),
                pal.text_muted,
            );
        }
        ImageLoadState::Error(err_msg) => {
            let clipped_canvas = canvas_rect.intersect(ui.clip_rect());
            let canvas_painter = ui.painter_at(clipped_canvas);
            canvas_painter.rect_filled(canvas_rect, 0.0, pal.editor_bg);
            let bg_resp = ui.interact(canvas_rect, ctx_data.id_salt.with("err_bg"), Sense::click());
            if ctx_data.allow_input && bg_resp.clicked() {
                out.clicked_focus = true;
            }
            let card_w = (canvas_rect.width() - 16.0).clamp(80.0, 540.0);
            let inner_w = (card_w - 28.0).max(48.0);
            let title_text = format!(
                "Unable to display {} image",
                ctx_data.format_hint.badge_label()
            );
            let title_h = canvas_painter
                .layout(
                    title_text.clone(),
                    font_ui_medium(pal.m.font_md),
                    pal.warn_color,
                    inner_w,
                )
                .size()
                .y;
            let body_h = canvas_painter
                .layout(
                    err_msg.clone(),
                    FontId::proportional(pal.m.font_sm),
                    pal.text_muted,
                    inner_w,
                )
                .size()
                .y;
            let btn_space = if ctx_data.fallback_button_label.is_some() {
                (pal.m.row_h + 12.0).max(32.0)
            } else {
                0.0
            };
            let card_h = (28.0 + title_h + 8.0 + body_h + btn_space + 6.0)
                .clamp(92.0, (canvas_rect.height() - 16.0).max(92.0));
            let card_rect = Rect::from_center_size(canvas_rect.center(), Vec2::new(card_w, card_h));
            let rad = CornerRadius::same(pal.control_radius);
            canvas_painter.rect_filled(card_rect, rad, pal.chrome_bg);
            canvas_painter.rect_stroke(
                card_rect,
                rad,
                Stroke::new(1.0_f32, pal.border_light),
                egui::StrokeKind::Inside,
            );
            let mut err_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(card_rect.shrink(14.0))
                    .layout(egui::Layout::top_down(egui::Align::Center)),
            );
            err_ui.set_clip_rect(card_rect.intersect(clipped_canvas));
            err_ui.spacing_mut().item_spacing.y = 8.0;
            err_ui.label(
                egui::RichText::new(title_text)
                    .font(font_ui_medium(pal.m.font_md))
                    .color(pal.warn_color),
            );
            err_ui.label(
                egui::RichText::new(err_msg)
                    .font(FontId::proportional(pal.m.font_sm))
                    .color(pal.text_muted),
            );
            if let Some(btn_label) = ctx_data.fallback_button_label {
                if compact_button(&mut err_ui, btn_label, false, pal).clicked()
                    && ctx_data.allow_input
                {
                    out.switch_to_hex = true;
                    out.clicked_focus = true;
                }
            }
        }
    }

    // Reserve full allocated rect in parent UI
    let _ = ui.allocate_rect(total_rect, Sense::hover());
    out
}
