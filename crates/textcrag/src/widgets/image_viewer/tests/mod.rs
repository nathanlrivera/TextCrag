use super::*;
use crate::brand::encode_brand_ico;
use egui::{ColorImage, Vec2};
use image::{ImageEncoder, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use std::path::Path;
use std::time::{Duration, Instant};

fn sample_rgba_image(w: u32, h: u32, pixel: [u8; 4]) -> RgbaImage {
    RgbaImage::from_pixel(w, h, Rgba(pixel))
}

fn encode_raster(img: &RgbaImage, fmt: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut out, fmt)
        .expect("encode raster fixture");
    out.into_inner()
}

fn encode_animated_gif(frame_count: usize, delay_cs: u16) -> Vec<u8> {
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame};

    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new(&mut out);
        enc.set_repeat(Repeat::Infinite).expect("set gif repeat");
        for i in 0..frame_count {
            let color = [((i * 80) % 255) as u8, 120, 200, 255];
            let rgba = sample_rgba_image(8, 6, color);
            let frame = Frame::from_parts(
                rgba,
                0,
                0,
                Delay::from_numer_denom_ms(u32::from(delay_cs) * 10, 1),
            );
            enc.encode_frame(frame).expect("encode gif frame");
        }
    }
    out
}

#[test]
fn detects_all_supported_extensions_case_insensitively() {
    assert_eq!(
        detect_image_format_from_path(Path::new("a.PNG")),
        Some(ImageFormatKind::Png)
    );
    assert_eq!(
        detect_image_format_from_path(Path::new("photo.JpEg")),
        Some(ImageFormatKind::Jpeg)
    );
    assert_eq!(
        detect_image_format_from_path(Path::new("photo.jpg")),
        Some(ImageFormatKind::Jpeg)
    );
    assert_eq!(
        detect_image_format_from_path(Path::new("anim.GIF")),
        Some(ImageFormatKind::Gif)
    );
    assert_eq!(
        detect_image_format_from_path(Path::new("hero.webp")),
        Some(ImageFormatKind::Webp)
    );
    assert_eq!(
        detect_image_format_from_path(Path::new("bitmap.BMP")),
        Some(ImageFormatKind::Bmp)
    );
    assert_eq!(
        detect_image_format_from_path(Path::new("app.ico")),
        Some(ImageFormatKind::Ico)
    );
    assert_eq!(
        detect_image_format_from_path(Path::new("scan.TIF")),
        Some(ImageFormatKind::Tiff)
    );
    assert_eq!(
        detect_image_format_from_path(Path::new("scan.tiff")),
        Some(ImageFormatKind::Tiff)
    );
    assert_eq!(
        detect_image_format_from_path(Path::new("logo.SVG")),
        Some(ImageFormatKind::Svg)
    );
    assert_eq!(detect_image_format_from_path(Path::new("main.rs")), None);
}

fn png_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn forge_valid_crc_png_dimensions(png_bytes: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut forged = png_bytes.to_vec();
    forged[16..20].copy_from_slice(&width.to_be_bytes());
    forged[20..24].copy_from_slice(&height.to_be_bytes());
    let crc = png_crc32(&forged[12..29]);
    forged[29..33].copy_from_slice(&crc.to_be_bytes());
    forged
}

fn inject_jpeg_exif_orientation(jpg_bytes: &[u8], orientation: u16) -> Vec<u8> {
    assert!(jpg_bytes.len() >= 2 && jpg_bytes[0] == 0xFF && jpg_bytes[1] == 0xD8);
    let mut app1 = Vec::with_capacity(36);
    app1.extend_from_slice(&[0xFF, 0xE1]); // APP1 marker
    app1.extend_from_slice(&34u16.to_be_bytes()); // Segment length including length field
    app1.extend_from_slice(b"Exif\0\0");
    app1.extend_from_slice(b"II"); // Little-endian TIFF
    app1.extend_from_slice(&42u16.to_le_bytes());
    app1.extend_from_slice(&8u32.to_le_bytes()); // IFD0 offset
    app1.extend_from_slice(&1u16.to_le_bytes()); // 1 IFD entry
    app1.extend_from_slice(&0x0112u16.to_le_bytes()); // Orientation tag
    app1.extend_from_slice(&3u16.to_le_bytes()); // SHORT
    app1.extend_from_slice(&1u32.to_le_bytes()); // count = 1
    app1.extend_from_slice(&orientation.to_le_bytes());
    app1.extend_from_slice(&[0, 0]);
    app1.extend_from_slice(&0u32.to_le_bytes()); // next IFD = 0

    let mut out = Vec::with_capacity(jpg_bytes.len() + app1.len());
    out.extend_from_slice(&jpg_bytes[..2]);
    out.extend_from_slice(&app1);
    out.extend_from_slice(&jpg_bytes[2..]);
    out
}

#[test]
fn decodes_all_eight_supported_formats_and_animated_gif() {
    let img = sample_rgba_image(12, 8, [40, 180, 90, 255]);

    // PNG
    let png_bytes = encode_raster(&img, ImageFormat::Png);
    let png = decode_image_bytes(
        &png_bytes,
        Some(Path::new("a.png")),
        None,
        512,
        1.0,
        false,
        false,
    )
    .expect("decode png");
    assert_eq!(png.format, ImageFormatKind::Png);
    assert_eq!((png.natural_width, png.natural_height), (12, 8));
    assert_eq!(png.frames.len(), 1);

    // JPEG (RGB)
    let mut jpg_bytes = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img.clone())
        .into_rgb8()
        .write_to(&mut jpg_bytes, ImageFormat::Jpeg)
        .expect("encode jpg");
    let jpg = decode_image_bytes(
        jpg_bytes.get_ref(),
        Some(Path::new("a.jpg")),
        None,
        512,
        1.0,
        false,
        false,
    )
    .expect("decode jpg");
    assert_eq!(jpg.format, ImageFormatKind::Jpeg);
    assert_eq!((jpg.natural_width, jpg.natural_height), (12, 8));

    // Animated GIF (3 frames)
    let gif_bytes = encode_animated_gif(3, 5);
    let gif = decode_image_bytes(
        &gif_bytes,
        Some(Path::new("anim.gif")),
        None,
        512,
        1.0,
        false,
        false,
    )
    .expect("decode gif");
    assert_eq!(gif.format, ImageFormatKind::Gif);
    assert_eq!((gif.natural_width, gif.natural_height), (8, 6));
    assert_eq!(gif.frames.len(), 3);
    assert_eq!(gif.frame_delays()[0], Duration::from_millis(50));

    // WebP (lossless)
    let mut webp_bytes = Vec::new();
    let webp_enc = image::codecs::webp::WebPEncoder::new_lossless(&mut webp_bytes);
    webp_enc
        .write_image(img.as_raw(), 12, 8, image::ExtendedColorType::Rgba8)
        .expect("encode webp");
    let webp = decode_image_bytes(
        &webp_bytes,
        Some(Path::new("a.webp")),
        None,
        512,
        1.0,
        false,
        false,
    )
    .expect("decode webp");
    assert_eq!(webp.format, ImageFormatKind::Webp);
    assert_eq!((webp.natural_width, webp.natural_height), (12, 8));

    // BMP
    let bmp_bytes = encode_raster(&img, ImageFormat::Bmp);
    let bmp = decode_image_bytes(
        &bmp_bytes,
        Some(Path::new("a.bmp")),
        None,
        512,
        1.0,
        false,
        false,
    )
    .expect("decode bmp");
    assert_eq!(bmp.format, ImageFormatKind::Bmp);
    assert_eq!((bmp.natural_width, bmp.natural_height), (12, 8));

    // Multi-size ICO (picks largest 64x64 entry)
    let ico_bytes = encode_brand_ico(&[16, 32, 64]);
    let ico = decode_image_bytes(
        &ico_bytes,
        Some(Path::new("app.ico")),
        None,
        512,
        1.0,
        false,
        false,
    )
    .expect("decode ico");
    assert_eq!(ico.format, ImageFormatKind::Ico);
    assert_eq!((ico.natural_width, ico.natural_height), (64, 64));

    // TIFF
    let tiff_bytes = encode_raster(&img, ImageFormat::Tiff);
    let tiff = decode_image_bytes(
        &tiff_bytes,
        Some(Path::new("a.tiff")),
        None,
        512,
        1.0,
        false,
        false,
    )
    .expect("decode tiff");
    assert_eq!(tiff.format, ImageFormatKind::Tiff);
    assert_eq!((tiff.natural_width, tiff.natural_height), (12, 8));

    // SVG with `<text>` rendered via embedded IBM Plex font
    let svg_src =
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60" viewBox="0 0 120 60">
        <rect x="4" y="4" width="112" height="52" fill="#3a86ff" fill-opacity="0.5"/>
        <text x="16" y="38" font-family="IBM Plex Sans" font-size="18" fill="#ffffff">Crag</text>
    </svg>"##;
    let svg = decode_image_bytes(
        svg_src,
        Some(Path::new("badge.svg")),
        None,
        256,
        1.0,
        false,
        false,
    )
    .expect("decode svg");
    assert_eq!(svg.format, ImageFormatKind::Svg);
    assert_eq!((svg.natural_width, svg.natural_height), (120, 60));
    assert_eq!(svg.frames[0].image.resolution(), [256, 128]);
    assert_ne!(png.asset_id, svg.asset_id);
    assert!(
        svg.frames[0]
            .image
            .pixels()
            .iter()
            .any(|p| p.a() > 0 && (p.r() > 0 || p.g() > 0 || p.b() > 0)),
        "rendered SVG should contain visible non-transparent pixels"
    );
}

#[test]
fn magic_bytes_detect_extensionless_images_and_reject_corrupt_or_oversized() {
    let img = sample_rgba_image(4, 4, [255, 0, 0, 255]);
    let png_bytes = encode_raster(&img, ImageFormat::Png);
    assert_eq!(
        detect_image_format(None, Some(&png_bytes)),
        Some(ImageFormatKind::Png)
    );

    let err = decode_image_bytes(
        b"not a valid png",
        Some(Path::new("bad.png")),
        None,
        256,
        1.0,
        false,
        false,
    )
    .expect_err("corrupt png should error");
    assert!(err.contains("PNG"), "error should mention format: {err}");

    // Valid-CRC32 PNG IHDR declaring 30000 x 30000 pixels (exceeds MAX_IMAGE_DIMENSION)
    let dim_bomb = forge_valid_crc_png_dimensions(&png_bytes, 30_000, 30_000);
    let dim_err = decode_image_bytes(
        &dim_bomb,
        Some(Path::new("dim_bomb.png")),
        None,
        256,
        1.0,
        false,
        false,
    )
    .expect_err("oversized dimension PNG should be rejected before decode");
    assert!(
        (dim_err.contains("exceed") || dim_err.contains("limit") || dim_err.contains("Dimension"))
            && !dim_err.to_ascii_lowercase().contains("crc"),
        "expected dimension limit error (not CRC error), got: {dim_err}"
    );

    // Valid-CRC32 PNG IHDR declaring 10000 x 10000 pixels (100 MP: under side limit, exceeds MAX_IMAGE_PIXELS)
    let pixel_bomb = forge_valid_crc_png_dimensions(&png_bytes, 10_000, 10_000);
    let pixel_err = decode_image_bytes(
        &pixel_bomb,
        Some(Path::new("pixel_bomb.png")),
        None,
        256,
        1.0,
        false,
        false,
    )
    .expect_err("100 MP PNG should be rejected by MAX_IMAGE_PIXELS");
    assert!(
        pixel_err.contains("exceeds safe decode limit") || pixel_err.contains("exceed"),
        "expected pixel-count limit error, got: {pixel_err}"
    );
}

#[test]
fn magic_bytes_override_misnamed_extensions_and_svg_sniffing_handles_comments_and_utf8() {
    let img = sample_rgba_image(12, 8, [30, 140, 220, 255]);
    let mut jpg_bytes = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .into_rgb8()
        .write_to(&mut jpg_bytes, ImageFormat::Jpeg)
        .expect("encode jpg");

    // JPEG misnamed as `.png` still decodes cleanly as JPEG
    let decoded = decode_image_bytes(
        jpg_bytes.get_ref(),
        Some(Path::new("misnamed.png")),
        Some(ImageFormatKind::Png),
        256,
        1.0,
        false,
        false,
    )
    .expect("misnamed jpeg should decode via magic bytes");
    assert_eq!(decoded.format, ImageFormatKind::Jpeg);
    assert_eq!((decoded.natural_width, decoded.natural_height), (12, 8));

    // SVG with leading license comment containing multibyte UTF-8 straddling byte 512 + DOCTYPE
    let mut svg_with_comment = String::from("<!-- ");
    svg_with_comment.push_str(&"a".repeat(505));
    svg_with_comment.push_str("© copyright notice -->\n<!DOCTYPE svg>\n<SVG xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"/>");
    assert_eq!(
        detect_image_format(None, Some(svg_with_comment.as_bytes())),
        Some(ImageFormatKind::Svg)
    );
}

#[test]
fn exif_orientation_rotates_jpeg_and_updates_natural_dimensions() {
    let img = sample_rgba_image(12, 8, [200, 60, 40, 255]);
    let mut raw_jpg = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .into_rgb8()
        .write_to(&mut raw_jpg, ImageFormat::Jpeg)
        .expect("encode jpg");
    let rotated_jpg = inject_jpeg_exif_orientation(raw_jpg.get_ref(), 6);
    let decoded = decode_image_bytes(
        &rotated_jpg,
        Some(Path::new("portrait.jpg")),
        None,
        256,
        1.0,
        false,
        false,
    )
    .expect("decode exif-oriented jpeg");
    assert_eq!(
        (decoded.natural_width, decoded.natural_height),
        (8, 12),
        "EXIF Orientation 6 (90 deg CW) must swap 12x8 to 8x12"
    );
}

#[test]
fn svg_security_blocks_traversal_and_auto_bucket_avoids_oversized_initial_raster() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("icons");
    std::fs::create_dir_all(&sub).unwrap();
    let secret_png = dir.path().join("secret.png");
    let red = sample_rgba_image(8, 8, [255, 0, 0, 255]);
    std::fs::write(&secret_png, encode_raster(&red, ImageFormat::Png)).unwrap();

    // Parent-traversal href `../secret.png` must be blocked even with resources_dir = Some(sub)
    let traversal_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32">
        <image href="../secret.png" width="32" height="32"/>
    </svg>"##;
    let decoded = decode_svg_bytes(traversal_svg, Some(&sub), 0, 1.0, false).expect("decode svg");
    assert!(
        decoded.frames[0].image.pixels().iter().all(|p| p.a() == 0),
        "blocked ../secret.png href must not paint any pixels from outside resources_dir"
    );
    // Auto-bucket (raster_max_side = 0) picks 64 for 32x32 at 1x instead of 1024
    assert_eq!(decoded.raster_max_side, 64);

    // Huge SVG user-unit viewport normalizes proportionally without saturating to u32::MAX
    let huge_svg =
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="100000" height="50000"><rect width="100000" height="50000" fill="#22aa44"/></svg>"##;
    let huge = decode_svg_bytes(huge_svg, None, 0, 1.0, false).expect("decode huge svg");
    assert_eq!((huge.natural_width, huge.natural_height), (16_384, 8_192));
}

#[test]
fn shrink_to_fit_and_cursor_zoom_geometry_are_exact() {
    let view = ImageViewState::default();
    let canvas = Vec2::new(800.0, 600.0);

    // Small 32x32 icon stays at 100% (1.0) under ShrinkToFit
    let small_z = view.effective_zoom(32.0, 32.0, canvas);
    assert!((small_z - 1.0).abs() < 1e-4);

    // Large 1600x1200 image shrinks to fit canvas (with 24px padding)
    let large_z = view.effective_zoom(1600.0, 1200.0, canvas);
    assert!(large_z < 0.5 && large_z > 0.45);

    // Zooming around cursor keeps the image-space coordinate under the pointer invariant
    let cursor_off = Vec2::new(120.0, -80.0);
    let old_pan = Vec2::new(20.0, -10.0);
    let old_z = 1.0_f32;
    let new_z = 2.5_f32;
    let new_pan = zoom_around_point(old_z, new_z, cursor_off, old_pan);
    let img_pt_before = (cursor_off - old_pan) / old_z;
    let img_pt_after = (cursor_off - new_pan) / new_z;
    assert!((img_pt_before - img_pt_after).length() < 1e-4);
}

#[test]
fn premultiplied_to_unmultiplied_rgba_roundtrips_cleanly() {
    let premul = ColorImage::from_rgba_unmultiplied([2, 1], &[200, 100, 50, 128, 10, 20, 30, 255]);
    let unmul = color_image_to_unmultiplied_rgba(&premul);
    assert_eq!(unmul.len(), 8);
    // Opaque pixel is exact
    assert_eq!(&unmul[4..8], &[10, 20, 30, 255]);
    // Semi-transparent pixel preserves alpha and approximate channel values (within +-2 rounding)
    assert_eq!(unmul[3], 128);
    assert!((i16::from(unmul[0]) - 200).abs() <= 2);
    assert!((i16::from(unmul[1]) - 100).abs() <= 2);
    assert!((i16::from(unmul[2]) - 50).abs() <= 2);
}

#[test]
fn animation_stepping_pauses_when_inactive_and_advances_when_playing() {
    let mut view = ImageViewState::default();
    let delays = [Duration::from_millis(50), Duration::from_millis(80)];
    let t0 = Instant::now();

    assert!(view.advance_animation(t0, &delays, false).is_none());
    assert_eq!(view.current_frame, 0);

    let wait1 = view
        .advance_animation(t0, &delays, true)
        .expect("should schedule next frame");
    assert_eq!(wait1, Duration::from_millis(50));
    assert_eq!(view.current_frame, 0);

    let wait2 = view
        .advance_animation(t0 + Duration::from_millis(60), &delays, true)
        .expect("should advance to frame 1");
    assert_eq!(view.current_frame, 1);
    assert_eq!(
        wait2,
        Duration::from_millis(70),
        "10ms overshoot remainder must be carried into frame 1's 80ms delay"
    );
    // Advancing by 70ms more (total 130ms = 50 + 80) must advance immediately without a wasted wakeup
    let wait3 = view
        .advance_animation(t0 + Duration::from_millis(130), &delays, true)
        .expect("should advance to frame 0 cleanly");
    assert_eq!(view.current_frame, 0);
    assert_eq!(wait3, Duration::from_millis(50));

    assert_eq!(format_byte_size(512), "512 B");
    assert_eq!(format_byte_size(2048), "2.0 KB");
    assert_eq!(
        format_dims_delta(Some((128, 128)), Some((256, 256))),
        "128 x 128 -> 256 x 256"
    );
    assert_eq!(
        format_byte_delta(Some(1000), Some(500)),
        "1000 B -> 500 B (-50.0%)"
    );
}

#[test]
fn texture_cache_keys_by_monotonic_asset_id_and_caches_animation_frames() {
    let ctx = egui::Context::default();
    let gif_bytes = encode_animated_gif(3, 5);
    let gif1 = decode_image_bytes(
        &gif_bytes,
        Some(Path::new("anim.gif")),
        None,
        512,
        1.0,
        false,
        false,
    )
    .expect("decode gif1");
    let gif2 = decode_image_bytes(
        &gif_bytes,
        Some(Path::new("anim.gif")),
        None,
        512,
        1.0,
        false,
        false,
    )
    .expect("decode gif2");
    assert_ne!(gif1.asset_id, gif2.asset_id);

    let mut cache = ImageTextureCache::default();
    let t0 = cache.ensure_for_frame(&ctx, &gif1, 0, false).unwrap();
    let t1 = cache.ensure_for_frame(&ctx, &gif1, 1, false).unwrap();
    assert_eq!(cache.cached_frame_count(), 2);
    // Re-fetching frame 0 returns the cached texture handle without re-uploading
    let t0_again = cache.ensure_for_frame(&ctx, &gif1, 0, false).unwrap();
    assert_eq!(t0.id(), t0_again.id());
    assert_ne!(t0.id(), t1.id());

    // Switching to a newly decoded asset invalidates old frames immediately
    let t0_new = cache.ensure_for_frame(&ctx, &gif2, 0, false).unwrap();
    assert_eq!(cache.cached_frame_count(), 1);
    assert_ne!(t0.id(), t0_new.id());

    cache.clear();
    assert_eq!(cache.cached_frame_count(), 0);
}

#[test]
fn strict_byte_sniffing_rejects_html_inline_svg_and_bm_text_while_accepting_real_images() {
    use super::model::{detect_diff_side_image_format, detect_image_format_from_bytes};

    // HTML / Markdown / generic XML documents containing inline `<svg>` must NOT sniff as SVG
    assert_eq!(
        detect_image_format_from_bytes(b"<!DOCTYPE html><html><body><svg></svg></body></html>"),
        None
    );
    assert_eq!(
        detect_image_format_from_bytes(b"<!-- comment --><div><svg/></div>"),
        None
    );
    assert_eq!(
        detect_image_format_from_bytes(b"<?xml version=\"1.0\"?><root><svg/></root>"),
        None
    );

    // Valid SVG document with XML declaration, comment, and SVG DOCTYPE must sniff as SVG
    let valid_svg_with_prolog = concat!(
        "\u{FEFF}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<!-- icon header -->\n",
        "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\">\n",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\"/>"
    );
    assert_eq!(
        detect_image_format_from_bytes(valid_svg_with_prolog.as_bytes()),
        Some(ImageFormatKind::Svg)
    );

    // Plain text starting with "BM" must NOT sniff as BMP
    assert_eq!(
        detect_image_format_from_bytes(b"BM25 scoring notes for full-text search index"),
        None
    );
    // Real encoded BMP must still sniff as BMP
    let img = sample_rgba_image(4, 4, [10, 20, 30, 255]);
    let bmp_bytes = encode_raster(&img, ImageFormat::Bmp);
    assert_eq!(
        detect_image_format_from_bytes(&bmp_bytes),
        Some(ImageFormatKind::Bmp)
    );

    // Diff side helper never hijacks known non-image extensions even if bytes look like SVG/PNG
    let png_bytes = encode_raster(&img, ImageFormat::Png);
    assert_eq!(
        detect_diff_side_image_format(
            Some(Path::new("index.html")),
            Some(b"<svg xmlns='http://www.w3.org/2000/svg'/>")
        ),
        None
    );
    assert_eq!(
        detect_diff_side_image_format(Some(Path::new("notes.txt")), Some(&png_bytes)),
        None
    );
    // Extensionless image blobs are still detected
    assert_eq!(
        detect_diff_side_image_format(Some(Path::new("blob_no_ext")), Some(&png_bytes)),
        Some(ImageFormatKind::Png)
    );

    // Direct SVG decode rejects empty input cleanly
    assert!(decode_svg_bytes(b"", None, 0, 1.0, false).is_err());
}
