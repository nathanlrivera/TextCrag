//! Pure domain model, format detection, zoom/pan geometry, and animation stepping for the image viewer.
//!
//! Independent of `egui::Ui` so all geometry, formatting, and state transitions unit-test directly.

use egui::Vec2;
use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant};

/// Supported native image formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ImageFormatKind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
    Ico,
    Tiff,
    Svg,
}

impl ImageFormatKind {
    pub(crate) fn badge_label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Gif => "GIF",
            Self::Webp => "WebP",
            Self::Bmp => "BMP",
            Self::Ico => "ICO",
            Self::Tiff => "TIFF",
            Self::Svg => "SVG",
        }
    }

    pub(crate) fn is_svg(self) -> bool {
        matches!(self, Self::Svg)
    }

    pub(crate) fn is_raster(self) -> bool {
        !self.is_svg()
    }
}

/// Detects a supported image format from a file path's extension (case-insensitive).
pub(crate) fn detect_image_format_from_path(path: &Path) -> Option<ImageFormatKind> {
    let ext = path.extension().and_then(OsStr::to_str)?;
    if ext.eq_ignore_ascii_case("png") {
        Some(ImageFormatKind::Png)
    } else if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        Some(ImageFormatKind::Jpeg)
    } else if ext.eq_ignore_ascii_case("gif") {
        Some(ImageFormatKind::Gif)
    } else if ext.eq_ignore_ascii_case("webp") {
        Some(ImageFormatKind::Webp)
    } else if ext.eq_ignore_ascii_case("bmp") {
        Some(ImageFormatKind::Bmp)
    } else if ext.eq_ignore_ascii_case("ico") {
        Some(ImageFormatKind::Ico)
    } else if ext.eq_ignore_ascii_case("tif") || ext.eq_ignore_ascii_case("tiff") {
        Some(ImageFormatKind::Tiff)
    } else if ext.eq_ignore_ascii_case("svg") {
        Some(ImageFormatKind::Svg)
    } else {
        None
    }
}

/// Detects a supported image format from leading magic bytes when no path extension is available.
pub(crate) fn detect_image_format_from_bytes(bytes: &[u8]) -> Option<ImageFormatKind> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(ImageFormatKind::Png);
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(ImageFormatKind::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(ImageFormatKind::Gif);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(ImageFormatKind::Webp);
    }
    if bytes.starts_with(b"BM") && bytes.len() >= 14 {
        return Some(ImageFormatKind::Bmp);
    }
    if bytes.len() >= 4 && bytes[0..4] == [0x00, 0x00, 0x01, 0x00] {
        return Some(ImageFormatKind::Ico);
    }
    if bytes.len() >= 4
        && (bytes[0..4] == [0x49, 0x49, 0x2A, 0x00] || bytes[0..4] == [0x4D, 0x4D, 0x00, 0x2A])
    {
        return Some(ImageFormatKind::Tiff);
    }
    let head_len = bytes.len().min(512);
    if let Ok(head) = std::str::from_utf8(&bytes[..head_len]) {
        let trimmed = head.trim_start_matches('\u{FEFF}').trim_start();
        if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && head.contains("<svg")) {
            return Some(ImageFormatKind::Svg);
        }
    }
    None
}

/// Detects image format from `path` first, falling back to `bytes` magic headers.
pub(crate) fn detect_image_format(
    path: Option<&Path>,
    bytes: Option<&[u8]>,
) -> Option<ImageFormatKind> {
    path.and_then(detect_image_format_from_path)
        .or_else(|| bytes.and_then(detect_image_format_from_bytes))
}

/// Per-tab presentation mode for SVG documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SvgViewMode {
    #[default]
    Preview,
    Split,
    Code,
}

/// Viewport zoom/fit sizing behavior.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ImageFitMode {
    /// Scale down images larger than the viewport, keeping small images at 100% (`1:1`).
    ShrinkToFit,
    /// Scale image (up or down) to fit the available viewport.
    FitToWindow,
    /// Explicit zoom multiplier (`1.0 == 100%`).
    Custom(f32),
}

pub(crate) const MIN_IMAGE_ZOOM: f32 = 0.02;
pub(crate) const MAX_IMAGE_ZOOM: f32 = 64.0;
const FIT_PADDING_PX: f32 = 24.0;

/// Per-tab image viewport state (zoom, pan, animation playback, SVG mode, and hex fallback).
#[derive(Debug, Clone)]
pub(crate) struct ImageViewState {
    pub(crate) fit_mode: ImageFitMode,
    pub(crate) pan_offset: Vec2,
    pub(crate) playing: bool,
    pub(crate) current_frame: usize,
    pub(crate) last_frame_instant: Option<Instant>,
    pub(crate) svg_mode: SvgViewMode,
    pub(crate) svg_split_ratio: f32,
    pub(crate) show_hex_fallback: bool,
    /// Most recently computed effective display zoom (`1.0 == 100%`), used for status bar readout
    /// and quantized SVG re-rasterization requests.
    pub(crate) last_effective_zoom: f32,
}

impl Default for ImageViewState {
    fn default() -> Self {
        Self {
            fit_mode: ImageFitMode::ShrinkToFit,
            pan_offset: Vec2::ZERO,
            playing: true,
            current_frame: 0,
            last_frame_instant: None,
            svg_mode: SvgViewMode::Preview,
            svg_split_ratio: 0.5,
            show_hex_fallback: false,
            last_effective_zoom: 1.0,
        }
    }
}

impl ImageViewState {
    /// Computes the effective display zoom multiplier for `(natural_w, natural_h)` inside `canvas_size`.
    pub(crate) fn effective_zoom(&self, natural_w: f32, natural_h: f32, canvas_size: Vec2) -> f32 {
        match self.fit_mode {
            ImageFitMode::Custom(z) => z.clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM),
            ImageFitMode::ShrinkToFit => {
                let fit = compute_fit_scale(natural_w, natural_h, canvas_size);
                fit.min(1.0).clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM)
            }
            ImageFitMode::FitToWindow => compute_fit_scale(natural_w, natural_h, canvas_size)
                .clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM),
        }
    }

    pub(crate) fn reset_actual_size(&mut self) {
        self.fit_mode = ImageFitMode::Custom(1.0);
        self.pan_offset = Vec2::ZERO;
    }

    pub(crate) fn reset_fit(&mut self) {
        self.fit_mode = ImageFitMode::FitToWindow;
        self.pan_offset = Vec2::ZERO;
    }

    pub(crate) fn step_zoom(
        &mut self,
        natural_w: f32,
        natural_h: f32,
        canvas_size: Vec2,
        factor: f32,
    ) {
        let cur = self.effective_zoom(natural_w, natural_h, canvas_size);
        let next = (cur * factor).clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM);
        self.pan_offset = zoom_around_point(cur, next, Vec2::ZERO, self.pan_offset);
        self.fit_mode = ImageFitMode::Custom(next);
    }

    pub(crate) fn step_frame(&mut self, delta: isize, frame_count: usize) {
        if frame_count <= 1 {
            self.current_frame = 0;
            return;
        }
        let len = frame_count as isize;
        let cur = (self.current_frame % frame_count) as isize;
        self.current_frame = (cur + delta).rem_euclid(len) as usize;
        self.last_frame_instant = Some(Instant::now());
    }

    /// Advances animation timing when playing and returns the remaining delay until the next frame.
    pub(crate) fn advance_animation(
        &mut self,
        now: Instant,
        frame_delays: &[Duration],
        allow_animate: bool,
    ) -> Option<Duration> {
        let count = frame_delays.len();
        if count <= 1 {
            self.current_frame = 0;
            self.last_frame_instant = None;
            return None;
        }
        if self.current_frame >= count {
            self.current_frame %= count;
        }
        if !self.playing || !allow_animate {
            self.last_frame_instant = None;
            return None;
        }
        let Some(last) = self.last_frame_instant else {
            self.last_frame_instant = Some(now);
            return Some(frame_delays[self.current_frame].max(Duration::from_millis(20)));
        };
        let mut elapsed = now.saturating_duration_since(last);
        let mut cur_delay = frame_delays[self.current_frame].max(Duration::from_millis(20));
        if elapsed >= cur_delay {
            // Bound catch-up steps so waking from a long sleep never loops thousands of times.
            let mut steps = 0usize;
            while elapsed >= cur_delay && steps < count {
                elapsed = elapsed.saturating_sub(cur_delay);
                self.current_frame = (self.current_frame + 1) % count;
                cur_delay = frame_delays[self.current_frame].max(Duration::from_millis(20));
                steps += 1;
            }
            self.last_frame_instant = Some(now);
            Some(
                cur_delay
                    .saturating_sub(elapsed)
                    .max(Duration::from_millis(20)),
            )
        } else {
            Some(
                cur_delay
                    .saturating_sub(elapsed)
                    .max(Duration::from_millis(20)),
            )
        }
    }
}

/// Computes scale factor that fits `(natural_w, natural_h)` inside `canvas_size` with comfortable padding.
pub(crate) fn compute_fit_scale(natural_w: f32, natural_h: f32, canvas_size: Vec2) -> f32 {
    if natural_w <= 0.0 || natural_h <= 0.0 {
        return 1.0;
    }
    let avail_w = (canvas_size.x - FIT_PADDING_PX).max(16.0);
    let avail_h = (canvas_size.y - FIT_PADDING_PX).max(16.0);
    (avail_w / natural_w).min(avail_h / natural_h)
}

/// Adjusts `pan` when zooming from `cur_zoom` to `new_zoom` so the pixel at
/// `cursor_offset_from_center` remains anchored beneath the pointer.
pub(crate) fn zoom_around_point(
    cur_zoom: f32,
    new_zoom: f32,
    cursor_offset_from_center: Vec2,
    pan: Vec2,
) -> Vec2 {
    if cur_zoom <= 0.0 || new_zoom <= 0.0 {
        return pan;
    }
    let ratio = new_zoom / cur_zoom;
    cursor_offset_from_center * (1.0 - ratio) + pan * ratio
}

/// Quantizes desired SVG rasterization max-side into stable buckets (`64..=4096`)
/// so smooth wheel zooming stays responsive while keeping vector artwork razor-sharp.
pub(crate) fn quantize_svg_raster_max_side(
    natural_w: f32,
    natural_h: f32,
    effective_zoom: f32,
    pixels_per_point: f32,
) -> u32 {
    const BUCKETS: &[u32] = &[64, 128, 256, 512, 768, 1024, 1536, 2048, 3072, 4096];
    let nat_max = natural_w.max(natural_h).max(1.0);
    let target = (nat_max * effective_zoom.max(0.05) * pixels_per_point.max(1.0)).ceil() as u32;
    for &b in BUCKETS {
        if target <= b {
            return b;
        }
    }
    4096
}

/// Formats a byte count cleanly (`512 B`, `14.2 KB`, `3.45 MB`).
pub(crate) fn format_byte_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if (bytes as f64) < MB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else {
        format!("{:.2} MB", bytes as f64 / MB)
    }
}

/// Formats a concise file-size comparison string (`14.2 KB → 9.8 KB (-31.0%)`).
pub(crate) fn format_byte_delta(old_bytes: Option<u64>, new_bytes: Option<u64>) -> String {
    match (old_bytes, new_bytes) {
        (Some(old), Some(new)) => {
            let old_s = format_byte_size(old);
            let new_s = format_byte_size(new);
            if old == 0 {
                format!("{old_s} -> {new_s}")
            } else {
                let pct = ((new as f64 - old as f64) / old as f64) * 100.0;
                let sign = if pct > 0.0 { "+" } else { "" };
                format!("{old_s} -> {new_s} ({sign}{pct:.1}%)")
            }
        }
        (None, Some(new)) => format!("Added ({})", format_byte_size(new)),
        (Some(old), None) => format!("Deleted ({})", format_byte_size(old)),
        (None, None) => String::new(),
    }
}

/// Formats a concise pixel dimensions comparison string (`128x128 -> 256x256` or `256x256`).
pub(crate) fn format_dims_delta(
    old_dims: Option<(u32, u32)>,
    new_dims: Option<(u32, u32)>,
) -> String {
    match (old_dims, new_dims) {
        (Some((ow, oh)), Some((nw, nh))) if ow == nw && oh == nh => format!("{nw} x {nh}"),
        (Some((ow, oh)), Some((nw, nh))) => format!("{ow} x {oh} -> {nw} x {nh}"),
        (None, Some((nw, nh))) => format!("{nw} x {nh}"),
        (Some((ow, oh)), None) => format!("{ow} x {oh}"),
        (None, None) => String::new(),
    }
}
