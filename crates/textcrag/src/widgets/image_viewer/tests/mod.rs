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

#[test]
fn decodes_all_eight_supported_formats_and_animated_gif() {
    let img = sample_rgba_image(12, 8, [40, 180, 90, 255]);

    // PNG
    let png_bytes = encode_raster(&img, ImageFormat::Png);
    let png = decode_image_bytes(&png_bytes, Some(Path::new("a.png")), None, 512, false)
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
        false,
    )
    .expect("decode jpg");
    assert_eq!(jpg.format, ImageFormatKind::Jpeg);
    assert_eq!((jpg.natural_width, jpg.natural_height), (12, 8));

    // Animated GIF (3 frames)
    let gif_bytes = encode_animated_gif(3, 5);
    let gif = decode_image_bytes(&gif_bytes, Some(Path::new("anim.gif")), None, 512, false)
        .expect("decode gif");
    assert_eq!(gif.format, ImageFormatKind::Gif);
    assert_eq!((gif.natural_width, gif.natural_height), (8, 6));
    assert_eq!(gif.frames.len(), 3);
    assert_eq!(gif.frames[0].delay, Duration::from_millis(50));

    // WebP (lossless)
    let mut webp_bytes = Vec::new();
    let webp_enc = image::codecs::webp::WebPEncoder::new_lossless(&mut webp_bytes);
    webp_enc
        .write_image(img.as_raw(), 12, 8, image::ExtendedColorType::Rgba8)
        .expect("encode webp");
    let webp = decode_image_bytes(&webp_bytes, Some(Path::new("a.webp")), None, 512, false)
        .expect("decode webp");
    assert_eq!(webp.format, ImageFormatKind::Webp);
    assert_eq!((webp.natural_width, webp.natural_height), (12, 8));

    // BMP
    let bmp_bytes = encode_raster(&img, ImageFormat::Bmp);
    let bmp = decode_image_bytes(&bmp_bytes, Some(Path::new("a.bmp")), None, 512, false)
        .expect("decode bmp");
    assert_eq!(bmp.format, ImageFormatKind::Bmp);
    assert_eq!((bmp.natural_width, bmp.natural_height), (12, 8));

    // Multi-size ICO (picks largest 64x64 entry)
    let ico_bytes = encode_brand_ico(&[16, 32, 64]);
    let ico = decode_image_bytes(&ico_bytes, Some(Path::new("app.ico")), None, 512, false)
        .expect("decode ico");
    assert_eq!(ico.format, ImageFormatKind::Ico);
    assert_eq!((ico.natural_width, ico.natural_height), (64, 64));

    // TIFF
    let tiff_bytes = encode_raster(&img, ImageFormat::Tiff);
    let tiff = decode_image_bytes(&tiff_bytes, Some(Path::new("a.tiff")), None, 512, false)
        .expect("decode tiff");
    assert_eq!(tiff.format, ImageFormatKind::Tiff);
    assert_eq!((tiff.natural_width, tiff.natural_height), (12, 8));

    // SVG with `<text>` rendered via embedded IBM Plex font
    let svg_src =
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60" viewBox="0 0 120 60">
        <rect x="4" y="4" width="112" height="52" fill="#3a86ff" fill-opacity="0.5"/>
        <text x="16" y="38" font-family="IBM Plex Sans" font-size="18" fill="#ffffff">Crag</text>
    </svg>"##;
    let svg = decode_image_bytes(svg_src, Some(Path::new("badge.svg")), None, 256, false)
        .expect("decode svg");
    assert_eq!(svg.format, ImageFormatKind::Svg);
    assert_eq!((svg.natural_width, svg.natural_height), (120, 60));
    assert_eq!(svg.frames[0].image.size, [256, 128]);
    assert!(
        svg.frames[0]
            .image
            .pixels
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
        false,
    )
    .expect_err("corrupt png should error");
    assert!(err.contains("PNG"), "error should mention format: {err}");

    // Forge a PNG IHDR declaring 30000 x 30000 pixels (decompression bomb)
    let mut bomb = png_bytes.clone();
    // IHDR width at offset 16..20, height at 20..24
    bomb[16..20].copy_from_slice(&30_000u32.to_be_bytes());
    bomb[20..24].copy_from_slice(&30_000u32.to_be_bytes());
    let bomb_err = decode_image_bytes(&bomb, Some(Path::new("bomb.png")), None, 256, false)
        .expect_err("oversized dimensions should be rejected before decode");
    assert!(
        bomb_err.contains("exceed") || bomb_err.contains("Invalid PNG"),
        "unexpected bomb error: {bomb_err}"
    );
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
    assert!(wait2 >= Duration::from_millis(20));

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
