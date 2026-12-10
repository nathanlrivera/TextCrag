//! Safe, bounded pure-Rust raster & SVG decoding into `egui::ColorImage` frames.
//!
//! Runs off the UI thread (or synchronously in deterministic headless tests) and enforces
//! decompression limits, premultiplied vs. unmultiplied alpha invariants, and lazy SVG fontdb init.

use super::model::{detect_image_format, ImageFormatKind};
use crate::theme::{
    IBM_PLEX_MONO_REGULAR_BYTES, IBM_PLEX_SANS_MEDIUM_BYTES, IBM_PLEX_SANS_REGULAR_BYTES,
    NOTO_SANS_SYMBOLS_2_BYTES,
};
use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub(crate) const MAX_IMAGE_FILE_BYTES: u64 = 128 * 1024 * 1024;
pub(crate) const MAX_IMAGE_DIMENSION: u32 = 16_384;
pub(crate) const MAX_IMAGE_PIXELS: u64 = 64_000_000;
pub(crate) const MAX_ANIMATION_TOTAL_BYTES: usize = 128 * 1024 * 1024;
pub(crate) const MAX_ANIMATION_FRAMES: usize = 512;
pub(crate) const MAX_TEXTURE_SIDE: u32 = 4096;
pub(crate) const DEFAULT_SVG_RASTER_MAX_SIDE: u32 = 1024;

/// A single decoded image frame ready for GPU upload.
#[derive(Debug, Clone)]
pub(crate) struct DecodedFrame {
    pub(crate) image: Arc<egui::ColorImage>,
    pub(crate) delay: Duration,
}

/// Decoded static or animated image asset with original metadata.
#[derive(Debug, Clone)]
pub(crate) struct DecodedImageAsset {
    pub(crate) format: ImageFormatKind,
    pub(crate) natural_width: u32,
    pub(crate) natural_height: u32,
    pub(crate) file_size_bytes: u64,
    pub(crate) frames: Vec<DecodedFrame>,
    pub(crate) animation_truncated: bool,
}

impl DecodedImageAsset {
    pub(crate) fn frame_delays(&self) -> Vec<Duration> {
        self.frames.iter().map(|f| f.delay).collect()
    }

    pub(crate) fn frame_image(&self, index: usize) -> Option<&Arc<egui::ColorImage>> {
        if self.frames.is_empty() {
            return None;
        }
        self.frames.get(index % self.frames.len()).map(|f| &f.image)
    }
}

/// Converts any `egui::ColorImage` (stored as premultiplied `Color32`) into tightly packed
/// unmultiplied RGBA8 bytes suitable for `arboard::ImageData`.
pub(crate) fn color_image_to_unmultiplied_rgba(img: &egui::ColorImage) -> Vec<u8> {
    let mut out = Vec::with_capacity(img.pixels.len().saturating_mul(4));
    for px in &img.pixels {
        let [r, g, b, a] = px.to_srgba_unmultiplied();
        out.extend_from_slice(&[r, g, b, a]);
    }
    out
}

/// Lazily initializes a shared `usvg` font database seeded with `TextCrag`'s embedded IBM Plex & Noto
/// fonts, and optionally system fonts (skipped in headless/in-memory mode so startup/tests stay instant).
fn shared_svg_fontdb(load_system_fonts: bool) -> Arc<fontdb::Database> {
    static EMBEDDED_ONLY: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    static WITH_SYSTEM: OnceLock<Arc<fontdb::Database>> = OnceLock::new();

    let build_embedded = || {
        let mut db = fontdb::Database::new();
        db.load_font_data(IBM_PLEX_SANS_REGULAR_BYTES.to_vec());
        db.load_font_data(IBM_PLEX_SANS_MEDIUM_BYTES.to_vec());
        db.load_font_data(IBM_PLEX_MONO_REGULAR_BYTES.to_vec());
        db.load_font_data(NOTO_SANS_SYMBOLS_2_BYTES.to_vec());
        db.set_sans_serif_family("IBM Plex Sans");
        db.set_monospace_family("IBM Plex Mono");
        db.set_serif_family("IBM Plex Sans");
        db
    };

    if load_system_fonts {
        Arc::clone(WITH_SYSTEM.get_or_init(|| {
            let mut db = build_embedded();
            db.load_system_fonts();
            Arc::new(db)
        }))
    } else {
        Arc::clone(EMBEDDED_ONLY.get_or_init(|| Arc::new(build_embedded())))
    }
}

/// Reads an image file from disk (enforcing `MAX_IMAGE_FILE_BYTES`) and decodes it.
pub(crate) fn decode_image_from_path(
    path: &Path,
    svg_raster_max_side: u32,
    load_system_fonts: bool,
) -> Result<DecodedImageAsset, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("Failed to inspect {}: {e}", path.display()))?;
    if meta.len() > MAX_IMAGE_FILE_BYTES {
        return Err(format!(
            "Image exceeds maximum supported file size ({} > {})",
            super::model::format_byte_size(meta.len()),
            super::model::format_byte_size(MAX_IMAGE_FILE_BYTES)
        ));
    }
    let bytes =
        std::fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    decode_image_bytes(
        &bytes,
        Some(path),
        None,
        svg_raster_max_side,
        load_system_fonts,
    )
}

/// Decodes raw image bytes (raster or SVG) with strict dimension and memory guards.
pub(crate) fn decode_image_bytes(
    bytes: &[u8],
    path_hint: Option<&Path>,
    format_hint: Option<ImageFormatKind>,
    svg_raster_max_side: u32,
    load_system_fonts: bool,
) -> Result<DecodedImageAsset, String> {
    if bytes.is_empty() {
        return Err("Image file is empty".to_string());
    }
    if bytes.len() as u64 > MAX_IMAGE_FILE_BYTES {
        return Err(format!(
            "Image exceeds maximum supported file size ({} > {})",
            super::model::format_byte_size(bytes.len() as u64),
            super::model::format_byte_size(MAX_IMAGE_FILE_BYTES)
        ));
    }

    let fmt = format_hint
        .or_else(|| detect_image_format(path_hint, Some(bytes)))
        .ok_or_else(|| "Unsupported or unrecognized image format".to_string())?;

    if fmt == ImageFormatKind::Svg {
        return decode_svg_bytes(bytes, path_hint, svg_raster_max_side, load_system_fonts);
    }

    match fmt {
        ImageFormatKind::Gif => decode_gif_bytes(bytes),
        ImageFormatKind::Webp => decode_webp_bytes(bytes),
        other => decode_static_raster_bytes(bytes, other),
    }
}

fn check_dimensions(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("Image has zero width or height".to_string());
    }
    if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(format!(
            "Image dimensions ({width} x {height}) exceed maximum allowed {MAX_IMAGE_DIMENSION}px side"
        ));
    }
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if pixels > MAX_IMAGE_PIXELS {
        return Err(format!(
            "Image resolution ({width} x {height} = {:.1} MP) exceeds safe decode limit ({:.0} MP)",
            pixels as f64 / 1_000_000.0,
            MAX_IMAGE_PIXELS as f64 / 1_000_000.0
        ));
    }
    Ok(())
}

fn build_image_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits
}

fn normalize_frame_delay(numer_ms: u32, denom_ms: u32) -> Duration {
    let ms = if denom_ms == 0 {
        0
    } else {
        u64::from(numer_ms) / u64::from(denom_ms)
    };
    if ms < 15 {
        Duration::from_millis(100)
    } else {
        Duration::from_millis(ms.min(60_000))
    }
}

fn rgba_to_bounded_color_image(rgba: image::RgbaImage) -> Arc<egui::ColorImage> {
    let (w, h) = rgba.dimensions();
    let final_rgba = if w > MAX_TEXTURE_SIDE || h > MAX_TEXTURE_SIDE {
        let scale =
            (MAX_TEXTURE_SIDE as f64 / f64::from(w)).min(MAX_TEXTURE_SIDE as f64 / f64::from(h));
        let nw = ((f64::from(w) * scale).round() as u32).clamp(1, MAX_TEXTURE_SIDE);
        let nh = ((f64::from(h) * scale).round() as u32).clamp(1, MAX_TEXTURE_SIDE);
        image::imageops::resize(&rgba, nw, nh, image::imageops::FilterType::Triangle)
    } else {
        rgba
    };
    let (fw, fh) = final_rgba.dimensions();
    Arc::new(egui::ColorImage::from_rgba_unmultiplied(
        [fw as usize, fh as usize],
        final_rgba.as_raw(),
    ))
}

fn to_image_crate_format(fmt: ImageFormatKind) -> Option<ImageFormat> {
    match fmt {
        ImageFormatKind::Png => Some(ImageFormat::Png),
        ImageFormatKind::Jpeg => Some(ImageFormat::Jpeg),
        ImageFormatKind::Gif => Some(ImageFormat::Gif),
        ImageFormatKind::Webp => Some(ImageFormat::WebP),
        ImageFormatKind::Bmp => Some(ImageFormat::Bmp),
        ImageFormatKind::Ico => Some(ImageFormat::Ico),
        ImageFormatKind::Tiff => Some(ImageFormat::Tiff),
        ImageFormatKind::Svg => None,
    }
}

fn decode_static_raster_bytes(
    bytes: &[u8],
    fmt: ImageFormatKind,
) -> Result<DecodedImageAsset, String> {
    let crate_fmt = to_image_crate_format(fmt)
        .ok_or_else(|| format!("Unsupported raster format {}", fmt.badge_label()))?;

    let mut dim_reader = ImageReader::with_format(Cursor::new(bytes), crate_fmt);
    dim_reader.limits(build_image_limits());
    let (nat_w, nat_h) = dim_reader
        .into_dimensions()
        .map_err(|e| format!("Invalid {} header: {e}", fmt.badge_label()))?;
    check_dimensions(nat_w, nat_h)?;

    let mut reader = ImageReader::with_format(Cursor::new(bytes), crate_fmt);
    reader.limits(build_image_limits());
    let dyn_img = reader
        .decode()
        .map_err(|e| format!("Failed to decode {}: {e}", fmt.badge_label()))?;
    let color_img = rgba_to_bounded_color_image(dyn_img.into_rgba8());

    Ok(DecodedImageAsset {
        format: fmt,
        natural_width: nat_w,
        natural_height: nat_h,
        file_size_bytes: bytes.len() as u64,
        frames: vec![DecodedFrame {
            image: color_img,
            delay: Duration::from_millis(100),
        }],
        animation_truncated: false,
    })
}

fn collect_animation_frames<'a, D: AnimationDecoder<'a>>(
    decoder: D,
    format: ImageFormatKind,
    nat_w: u32,
    nat_h: u32,
    file_size_bytes: u64,
) -> Result<DecodedImageAsset, String> {
    let mut frames = Vec::new();
    let mut total_bytes = 0usize;
    let mut truncated = false;

    for frame_res in decoder.into_frames() {
        let frame = frame_res.map_err(|e| {
            format!(
                "Failed to decode {} animation frame: {e}",
                format.badge_label()
            )
        })?;
        let (num, den) = frame.delay().numer_denom_ms();
        let delay = normalize_frame_delay(num, den);
        let color_img = rgba_to_bounded_color_image(frame.into_buffer());
        let frame_bytes = color_img.pixels.len().saturating_mul(4);
        if !frames.is_empty()
            && (frames.len() >= MAX_ANIMATION_FRAMES
                || total_bytes.saturating_add(frame_bytes) > MAX_ANIMATION_TOTAL_BYTES)
        {
            truncated = true;
            break;
        }
        total_bytes = total_bytes.saturating_add(frame_bytes);
        frames.push(DecodedFrame {
            image: color_img,
            delay,
        });
    }

    if frames.is_empty() {
        return Err(format!(
            "{} contains no decodable frames",
            format.badge_label()
        ));
    }

    Ok(DecodedImageAsset {
        format,
        natural_width: nat_w,
        natural_height: nat_h,
        file_size_bytes,
        frames,
        animation_truncated: truncated,
    })
}

fn decode_gif_bytes(bytes: &[u8]) -> Result<DecodedImageAsset, String> {
    let mut decoder =
        GifDecoder::new(Cursor::new(bytes)).map_err(|e| format!("Invalid GIF image: {e}"))?;
    let (nat_w, nat_h) = decoder.dimensions();
    check_dimensions(nat_w, nat_h)?;
    decoder
        .set_limits(build_image_limits())
        .map_err(|e| format!("GIF exceeds decode limits: {e}"))?;
    collect_animation_frames(
        decoder,
        ImageFormatKind::Gif,
        nat_w,
        nat_h,
        bytes.len() as u64,
    )
}

fn decode_webp_bytes(bytes: &[u8]) -> Result<DecodedImageAsset, String> {
    let mut decoder =
        WebPDecoder::new(Cursor::new(bytes)).map_err(|e| format!("Invalid WebP image: {e}"))?;
    let (nat_w, nat_h) = decoder.dimensions();
    check_dimensions(nat_w, nat_h)?;
    decoder
        .set_limits(build_image_limits())
        .map_err(|e| format!("WebP exceeds decode limits: {e}"))?;

    if decoder.has_animation() {
        collect_animation_frames(
            decoder,
            ImageFormatKind::Webp,
            nat_w,
            nat_h,
            bytes.len() as u64,
        )
    } else {
        let dyn_img = DynamicImage::from_decoder(decoder)
            .map_err(|e| format!("Failed to decode WebP: {e}"))?;
        let color_img = rgba_to_bounded_color_image(dyn_img.into_rgba8());
        Ok(DecodedImageAsset {
            format: ImageFormatKind::Webp,
            natural_width: nat_w,
            natural_height: nat_h,
            file_size_bytes: bytes.len() as u64,
            frames: vec![DecodedFrame {
                image: color_img,
                delay: Duration::from_millis(100),
            }],
            animation_truncated: false,
        })
    }
}

/// Decodes and rasterizes an SVG document via `resvg` at `raster_max_side` (clamped `64..=4096`).
pub(crate) fn decode_svg_bytes(
    bytes: &[u8],
    path_hint: Option<&Path>,
    raster_max_side: u32,
    load_system_fonts: bool,
) -> Result<DecodedImageAsset, String> {
    let mut opt = resvg::usvg::Options {
        fontdb: shared_svg_fontdb(load_system_fonts),
        ..resvg::usvg::Options::default()
    };
    if load_system_fonts {
        opt.resources_dir = path_hint.and_then(Path::parent).map(Path::to_path_buf);
    }

    let tree = resvg::usvg::Tree::from_data(bytes, &opt)
        .map_err(|e| format!("Invalid SVG markup: {e}"))?;
    let size = tree.size();
    let nat_w_f = size.width();
    let nat_h_f = size.height();
    if !nat_w_f.is_finite() || !nat_h_f.is_finite() || nat_w_f <= 0.0 || nat_h_f <= 0.0 {
        return Err("SVG has invalid or empty viewport dimensions".to_string());
    }

    let clamped_max = raster_max_side.clamp(64, MAX_TEXTURE_SIDE);
    let max_nat = nat_w_f.max(nat_h_f);
    let scale = (clamped_max as f32 / max_nat).min(MAX_TEXTURE_SIDE as f32 / max_nat);
    let pix_w = (nat_w_f * scale)
        .round()
        .clamp(1.0, MAX_TEXTURE_SIDE as f32) as u32;
    let pix_h = (nat_h_f * scale)
        .round()
        .clamp(1.0, MAX_TEXTURE_SIDE as f32) as u32;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(pix_w, pix_h)
        .ok_or_else(|| format!("Failed to allocate {pix_w}x{pix_h} SVG raster surface"))?;
    let sx = pix_w as f32 / nat_w_f;
    let sy = pix_h as f32 / nat_h_f;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(sx, sy),
        &mut pixmap.as_mut(),
    );

    // `tiny_skia::Pixmap` stores premultiplied RGBA8, matching `ColorImage::from_rgba_premultiplied`.
    let color_img = Arc::new(egui::ColorImage::from_rgba_premultiplied(
        [pix_w as usize, pix_h as usize],
        pixmap.data(),
    ));

    Ok(DecodedImageAsset {
        format: ImageFormatKind::Svg,
        natural_width: nat_w_f.round().max(1.0) as u32,
        natural_height: nat_h_f.round().max(1.0) as u32,
        file_size_bytes: bytes.len() as u64,
        frames: vec![DecodedFrame {
            image: color_img,
            delay: Duration::from_millis(100),
        }],
        animation_truncated: false,
    })
}
