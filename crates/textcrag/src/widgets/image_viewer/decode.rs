//! Safe, bounded pure-Rust raster & SVG decoding into `egui::ColorImage` frames.
//!
//! Runs off the UI thread (or synchronously in deterministic headless tests) and enforces
//! decompression limits, premultiplied vs. unmultiplied alpha invariants, and lazy SVG fontdb init.

use super::model::{
    detect_image_format_from_bytes, detect_image_format_from_path, quantize_svg_raster_max_side,
    ImageFormatKind,
};
use crate::theme::{
    IBM_PLEX_MONO_REGULAR_BYTES, IBM_PLEX_SANS_MEDIUM_BYTES, IBM_PLEX_SANS_REGULAR_BYTES,
    NOTO_SANS_SYMBOLS_2_BYTES,
};
use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::metadata::Orientation;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub(crate) const MAX_IMAGE_FILE_BYTES: u64 = 128 * 1024 * 1024;
pub(crate) const MAX_SVG_SOURCE_BYTES: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_EMBEDDED_SVG_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
pub(crate) const MAX_IMAGE_DIMENSION: u32 = 16_384;
pub(crate) const MAX_IMAGE_PIXELS: u64 = 64_000_000;
pub(crate) const MAX_ANIMATION_TOTAL_BYTES: usize = 128 * 1024 * 1024;
pub(crate) const MAX_ANIMATION_FRAMES: usize = 512;
pub(crate) const MAX_TEXTURE_SIDE: u32 = 4096;

static NEXT_ASSET_ID: AtomicU64 = AtomicU64::new(1);

fn next_asset_id() -> u64 {
    NEXT_ASSET_ID.fetch_add(1, Ordering::Relaxed)
}

/// A single decoded image frame ready for GPU upload.
#[derive(Debug, Clone)]
pub(crate) struct DecodedFrame {
    pub(crate) image: Arc<egui::ColorImage>,
}

/// Decoded static or animated image asset with original metadata.
#[derive(Debug, Clone)]
pub(crate) struct DecodedImageAsset {
    pub(crate) asset_id: u64,
    pub(crate) format: ImageFormatKind,
    pub(crate) natural_width: u32,
    pub(crate) natural_height: u32,
    pub(crate) raster_max_side: u32,
    pub(crate) file_size_bytes: u64,
    pub(crate) frames: Vec<DecodedFrame>,
    pub(crate) frame_delays: Vec<Duration>,
    pub(crate) animation_truncated: bool,
}

impl DecodedImageAsset {
    pub(crate) fn frame_delays(&self) -> &[Duration] {
        &self.frame_delays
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
    let mut out = Vec::with_capacity(img.pixels().len().saturating_mul(4));
    for px in img.pixels() {
        let [r, g, b, a] = px.to_srgba_unmultiplied();
        out.extend_from_slice(&[r, g, b, a]);
    }
    out
}

/// Lazily initializes a shared `usvg` font resolver seeded with `TextCrag`'s embedded IBM Plex & Noto
/// fonts, and optionally system fonts (skipped in headless/in-memory mode so startup/tests stay instant).
fn shared_svg_font_resolver(load_system_fonts: bool) -> &'static resvg::usvg::FontdbResolver {
    static EMBEDDED_ONLY: OnceLock<resvg::usvg::FontdbResolver> = OnceLock::new();
    static WITH_SYSTEM: OnceLock<resvg::usvg::FontdbResolver> = OnceLock::new();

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
        WITH_SYSTEM.get_or_init(|| {
            resvg::usvg::FontdbResolver::new(move || {
                let mut db = build_embedded();
                db.load_system_fonts();
                db
            })
        })
    } else {
        EMBEDDED_ONLY.get_or_init(|| resvg::usvg::FontdbResolver::new(build_embedded))
    }
}

fn read_file_bounded(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("Failed to inspect {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!(
            "Image path is not a regular file: {}",
            path.display()
        ));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "Image exceeds maximum supported file size ({} > {})",
            super::model::format_byte_size(meta.len()),
            super::model::format_byte_size(max_bytes)
        ));
    }
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("Failed to open {}: {e}", path.display()))?;
    if let Ok(open_meta) = file.metadata() {
        if !open_meta.is_file() {
            return Err(format!(
                "Image path is not a regular file: {}",
                path.display()
            ));
        }
        if open_meta.len() > max_bytes {
            return Err(format!(
                "Image exceeds maximum supported file size ({} > {})",
                super::model::format_byte_size(open_meta.len()),
                super::model::format_byte_size(max_bytes)
            ));
        }
    }
    let mut bytes = Vec::new();
    file.by_ref()
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!(
            "Image exceeds maximum supported file size (> {})",
            super::model::format_byte_size(max_bytes)
        ));
    }
    Ok(bytes)
}

fn is_unc_or_device_input_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    if raw.starts_with(r"\\") || raw.starts_with("//") {
        return true;
    }
    if let Some(Component::Prefix(prefix)) = path.components().next() {
        return matches!(
            prefix.kind(),
            Prefix::UNC(..)
                | Prefix::VerbatimUNC(..)
                | Prefix::DeviceNS(..)
                | Prefix::Verbatim(..)
                | Prefix::VerbatimDisk(..)
        );
    }
    false
}

fn is_canonical_unc_or_device(path: &Path) -> bool {
    if let Some(Component::Prefix(prefix)) = path.components().next() {
        return matches!(
            prefix.kind(),
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(..)
        );
    }
    let raw = path.to_string_lossy();
    raw.starts_with("//") || raw.starts_with(r"\\.\")
}

/// Reads an image file from disk (enforcing `MAX_IMAGE_FILE_BYTES`) and decodes it.
pub(crate) fn decode_image_from_path(
    path: &Path,
    svg_raster_max_side: u32,
    initial_ppp: f32,
    load_system_fonts: bool,
) -> Result<DecodedImageAsset, String> {
    let bytes = read_file_bounded(path, MAX_IMAGE_FILE_BYTES)?;
    decode_image_bytes(
        &bytes,
        Some(path),
        None,
        svg_raster_max_side,
        initial_ppp,
        true,
        load_system_fonts,
    )
}

/// Validates off-thread that `path` is an absolute non-UNC/non-device path and resolves via
/// `std::fs::canonicalize` inside at least one directory in `allowed_roots`, then decodes it.
pub(crate) fn decode_contained_image_from_path(
    path: &Path,
    allowed_roots: &[PathBuf],
    svg_raster_max_side: u32,
    initial_ppp: f32,
    load_system_fonts: bool,
) -> Result<DecodedImageAsset, String> {
    if allowed_roots.is_empty() {
        return Err("Blocked image outside document/workspace root".into());
    }
    if is_unc_or_device_input_path(path) {
        return Err("Blocked network or device image path".into());
    }
    if !path.is_absolute() {
        return Err("Blocked image outside document/workspace root".into());
    }
    let canonical_path = std::fs::canonicalize(path)
        .map_err(|e| format!("Failed to inspect {}: {e}", path.display()))?;
    if is_canonical_unc_or_device(&canonical_path) {
        return Err("Blocked network or device image path".into());
    }
    let contained = allowed_roots.iter().any(|root| {
        if is_canonical_unc_or_device(root) || !root.is_absolute() {
            return false;
        }
        std::fs::canonicalize(root)
            .ok()
            .is_some_and(|canon_root| canonical_path.starts_with(&canon_root))
    });
    if !contained {
        return Err("Blocked image outside document/workspace root".into());
    }
    decode_image_from_path(
        &canonical_path,
        svg_raster_max_side,
        initial_ppp,
        load_system_fonts,
    )
}

/// Decodes raw image bytes (raster or SVG) with strict dimension and memory guards.
pub(crate) fn decode_image_bytes(
    bytes: &[u8],
    path_hint: Option<&Path>,
    format_hint: Option<ImageFormatKind>,
    svg_raster_max_side: u32,
    initial_ppp: f32,
    allow_disk_resources: bool,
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

    // Prefer magic-byte detection over extension/format hints so misnamed files (e.g. a JPEG
    // saved as `.png` or a cross-format Git rename) still decode cleanly, while corrupt files
    // fall back to `format_hint` / `path_hint` for accurate error messages.
    let fmt = detect_image_format_from_bytes(bytes)
        .or(format_hint)
        .or_else(|| path_hint.and_then(detect_image_format_from_path))
        .ok_or_else(|| "Unsupported or unrecognized image format".to_string())?;

    if fmt == ImageFormatKind::Svg {
        let resources_dir = allow_disk_resources
            .then(|| path_hint.and_then(Path::parent))
            .flatten()
            .filter(|p| p.is_absolute());
        return decode_svg_bytes(
            bytes,
            resources_dir,
            svg_raster_max_side,
            initial_ppp,
            load_system_fonts,
        );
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

    let mut reader = ImageReader::with_format(Cursor::new(bytes), crate_fmt);
    reader.limits(build_image_limits());
    let mut decoder = reader
        .into_decoder()
        .map_err(|e| format!("Invalid {} header: {e}", fmt.badge_label()))?;
    let (raw_w, raw_h) = decoder.dimensions();
    check_dimensions(raw_w, raw_h)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);

    let mut dyn_img = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("Failed to decode {}: {e}", fmt.badge_label()))?;
    dyn_img.apply_orientation(orientation);
    let nat_w = dyn_img.width();
    let nat_h = dyn_img.height();
    let color_img = rgba_to_bounded_color_image(dyn_img.into_rgba8());
    let delay = Duration::from_millis(100);

    Ok(DecodedImageAsset {
        asset_id: next_asset_id(),
        format: fmt,
        natural_width: nat_w,
        natural_height: nat_h,
        raster_max_side: 0,
        file_size_bytes: bytes.len() as u64,
        frames: vec![DecodedFrame { image: color_img }],
        frame_delays: vec![delay],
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
    let mut frame_delays = Vec::new();
    let mut total_bytes = 0usize;
    let mut truncated = false;

    for frame_res in decoder.into_frames() {
        // Check frame limit before unwrapping/resizing so a corrupt or oversized post-limit
        // frame never fails decoding or allocates unnecessary RGBA buffers.
        if !frames.is_empty() && frames.len() >= MAX_ANIMATION_FRAMES {
            truncated = true;
            break;
        }
        let frame = frame_res.map_err(|e| {
            format!(
                "Failed to decode {} animation frame: {e}",
                format.badge_label()
            )
        })?;
        let (num, den) = frame.delay().numer_denom_ms();
        let delay = normalize_frame_delay(num, den);
        let color_img = rgba_to_bounded_color_image(frame.into_buffer());
        let frame_bytes = color_img.pixels().len().saturating_mul(4);
        if !frames.is_empty() && total_bytes.saturating_add(frame_bytes) > MAX_ANIMATION_TOTAL_BYTES
        {
            truncated = true;
            break;
        }
        total_bytes = total_bytes.saturating_add(frame_bytes);
        frame_delays.push(delay);
        frames.push(DecodedFrame { image: color_img });
    }

    if frames.is_empty() {
        return Err(format!(
            "{} contains no decodable frames",
            format.badge_label()
        ));
    }

    Ok(DecodedImageAsset {
        asset_id: next_asset_id(),
        format,
        natural_width: nat_w,
        natural_height: nat_h,
        raster_max_side: 0,
        file_size_bytes,
        frames,
        frame_delays,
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
    let (raw_w, raw_h) = decoder.dimensions();
    check_dimensions(raw_w, raw_h)?;
    decoder
        .set_limits(build_image_limits())
        .map_err(|e| format!("WebP exceeds decode limits: {e}"))?;

    if decoder.has_animation() {
        collect_animation_frames(
            decoder,
            ImageFormatKind::Webp,
            raw_w,
            raw_h,
            bytes.len() as u64,
        )
    } else {
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let mut dyn_img = DynamicImage::from_decoder(decoder)
            .map_err(|e| format!("Failed to decode WebP: {e}"))?;
        dyn_img.apply_orientation(orientation);
        let nat_w = dyn_img.width();
        let nat_h = dyn_img.height();
        let color_img = rgba_to_bounded_color_image(dyn_img.into_rgba8());
        let delay = Duration::from_millis(100);
        Ok(DecodedImageAsset {
            asset_id: next_asset_id(),
            format: ImageFormatKind::Webp,
            natural_width: nat_w,
            natural_height: nat_h,
            raster_max_side: 0,
            file_size_bytes: bytes.len() as u64,
            frames: vec![DecodedFrame { image: color_img }],
            frame_delays: vec![delay],
            animation_truncated: false,
        })
    }
}

fn validate_embedded_raster_kind(data: Arc<Vec<u8>>) -> Option<resvg::usvg::ImageKind> {
    if data.is_empty() || data.len() as u64 > MAX_EMBEDDED_SVG_IMAGE_BYTES {
        return None;
    }
    let guessed = ImageReader::new(Cursor::new(data.as_slice()))
        .with_guessed_format()
        .ok()?;
    let fmt = guessed.format()?;
    let mut dim_reader = ImageReader::with_format(Cursor::new(data.as_slice()), fmt);
    dim_reader.limits(build_image_limits());
    let (w, h) = dim_reader.into_dimensions().ok()?;
    check_dimensions(w, h).ok()?;
    match fmt {
        ImageFormat::Png => Some(resvg::usvg::ImageKind::PNG(data)),
        ImageFormat::Jpeg => Some(resvg::usvg::ImageKind::JPEG(data)),
        ImageFormat::Gif => Some(resvg::usvg::ImageKind::GIF(data)),
        ImageFormat::WebP => Some(resvg::usvg::ImageKind::WEBP(data)),
        _ => None,
    }
}

fn is_safe_relative_svg_href(href: &str) -> bool {
    let trimmed = href.trim();
    if trimmed.is_empty()
        || trimmed.contains("://")
        || trimmed.bytes().any(|b| b < 0x20)
        || trimmed
            .get(..5)
            .is_some_and(|p| p.eq_ignore_ascii_case("file:") || p.eq_ignore_ascii_case("data:"))
    {
        return false;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return false;
    }
    !path.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}

fn build_safe_svg_image_resolver() -> resvg::usvg::ImageHrefResolver<'static> {
    resvg::usvg::ImageHrefResolver {
        resolve_data: Box::new(|mime: &str, data: Arc<Vec<u8>>, _opts, _resolvers| {
            if mime.eq_ignore_ascii_case("image/svg+xml")
                || data.len() as u64 > MAX_EMBEDDED_SVG_IMAGE_BYTES
            {
                return None;
            }
            validate_embedded_raster_kind(data)
        }),
        resolve_string: Box::new(|href: &str, opts, _resolvers| {
            let base_dir = opts.resources_dir.as_deref()?;
            if !is_safe_relative_svg_href(href) {
                return None;
            }
            let canon_base = std::fs::canonicalize(base_dir).ok()?;
            let canon_target = std::fs::canonicalize(base_dir.join(href.trim())).ok()?;
            if !canon_target.starts_with(&canon_base) {
                return None;
            }
            let raw = read_file_bounded(&canon_target, MAX_EMBEDDED_SVG_IMAGE_BYTES).ok()?;
            validate_embedded_raster_kind(Arc::new(raw))
        }),
    }
}

/// Decodes and rasterizes an SVG document via `resvg`.
///
/// When `raster_max_side == 0`, automatically selects the initial quantized bucket from the
/// SVG's natural viewport dimensions and `initial_ppp` so initial open only rasterizes once.
pub(crate) fn decode_svg_bytes(
    bytes: &[u8],
    resources_dir: Option<&Path>,
    raster_max_side: u32,
    initial_ppp: f32,
    load_system_fonts: bool,
) -> Result<DecodedImageAsset, String> {
    if bytes.is_empty() {
        return Err("Image file is empty".to_string());
    }
    if bytes.len() as u64 > MAX_SVG_SOURCE_BYTES {
        return Err(format!(
            "SVG exceeds maximum supported preview size ({} > {})",
            super::model::format_byte_size(bytes.len() as u64),
            super::model::format_byte_size(MAX_SVG_SOURCE_BYTES)
        ));
    }
    let opt = resvg::usvg::Options {
        resources_dir: resources_dir
            .filter(|p| p.is_absolute())
            .map(Path::to_path_buf),
        ..resvg::usvg::Options::default()
    };
    let resolvers = resvg::usvg::Resolvers {
        image_href: build_safe_svg_image_resolver(),
        font: shared_svg_font_resolver(load_system_fonts),
    };

    let tree = resvg::usvg::Tree::from_data(bytes, &opt, &resolvers)
        .map_err(|e| format!("Invalid SVG markup: {e}"))?;
    let size = tree.size();
    let nat_w_f = size.width();
    let nat_h_f = size.height();
    if !nat_w_f.is_finite() || !nat_h_f.is_finite() || nat_w_f <= 0.0 || nat_h_f <= 0.0 {
        return Err("SVG has invalid or empty viewport dimensions".to_string());
    }

    // Normalize absurdly huge SVG user-unit viewports proportionally so `natural_width`/`height`
    // never saturate to `u32::MAX` and Fit/Zoom geometry stays well-conditioned.
    let max_nat = nat_w_f.max(nat_h_f);
    let (norm_w, norm_h) = if max_nat > MAX_IMAGE_DIMENSION as f32 {
        let down = MAX_IMAGE_DIMENSION as f32 / max_nat;
        ((nat_w_f * down).max(1.0), (nat_h_f * down).max(1.0))
    } else {
        (nat_w_f, nat_h_f)
    };

    let clamped_max = if raster_max_side == 0 {
        quantize_svg_raster_max_side(norm_w, norm_h, 1.0, initial_ppp.max(1.0))
    } else {
        raster_max_side.clamp(64, MAX_TEXTURE_SIDE)
    };
    let scale = clamped_max as f32 / max_nat;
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
    let delay = Duration::from_millis(100);

    Ok(DecodedImageAsset {
        asset_id: next_asset_id(),
        format: ImageFormatKind::Svg,
        natural_width: norm_w.round().clamp(1.0, MAX_IMAGE_DIMENSION as f32) as u32,
        natural_height: norm_h.round().clamp(1.0, MAX_IMAGE_DIMENSION as f32) as u32,
        raster_max_side: clamped_max,
        file_size_bytes: bytes.len() as u64,
        frames: vec![DecodedFrame { image: color_img }],
        frame_delays: vec![delay],
        animation_truncated: false,
    })
}
