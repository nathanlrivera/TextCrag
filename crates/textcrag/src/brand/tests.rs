use super::*;
use crag_core::ThemeKind;

#[test]
fn window_icon_and_ico_encoding_are_valid() {
    let icon = app_window_icon();
    assert_eq!(icon.width, 128);
    assert_eq!(icon.height, 128);
    assert_eq!(icon.rgba.len(), 128 * 128 * 4);

    // Corner (0, 0) outside rounded tile must be fully transparent
    assert_eq!(icon.rgba[3], 0, "Top-left corner should be transparent");

    // Center pixel (64, 64) hits the Caret Ice (#E6F1FF) vertical stem
    let c_idx = (64 * 128 + 64) * 4;
    assert!(
        icon.rgba[c_idx] >= 220
            && icon.rgba[c_idx + 1] >= 230
            && icon.rgba[c_idx + 2] >= 245
            && icon.rgba[c_idx + 3] == 255,
        "Center pixel should be bright Caret Ice, got {:?}",
        &icon.rgba[c_idx..c_idx + 4]
    );

    // Verify 32×32 taskbar icon fills the full Windows 11 0..=31 pixel keyline (zero shrunken margin)
    let tb = rasterize_brand_icon_rgba(32);
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (32u32, 0u32, 32u32, 0u32);
    for y in 0..32u32 {
        for x in 0..32u32 {
            if tb[((y * 32 + x) * 4 + 3) as usize] >= 128 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    assert_eq!(
        (min_x, max_x, min_y, max_y),
        (0, 31, 0, 31),
        "32x32 taskbar icon should span full 0..=31 keyline"
    );

    // Verify canonical 8-frame Windows 11 ICO encoder output directly
    let expected_sizes: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];
    let bytes = encode_brand_ico(&expected_sizes);
    assert!(bytes.len() > 2048, "ICO payload unexpectedly small");
    assert_eq!(
        &bytes[0..6],
        &[0, 0, 1, 0, 8, 0],
        "Expected 8-frame Windows 11 ICO header"
    );
    assert_eq!(
        bytes,
        encode_brand_ico(&expected_sizes),
        "ICO encoder output should be deterministic"
    );

    // Validate all 8 ICO directory entries (16 bytes each starting at offset 6)
    for (idx, &size) in expected_sizes.iter().enumerate() {
        let entry_off = 6 + idx * 16;
        let expected_dim = if size == 256 { 0u8 } else { size as u8 };
        assert_eq!(
            bytes[entry_off], expected_dim,
            "ICO entry {idx} width mismatch"
        );
        assert_eq!(
            bytes[entry_off + 1],
            expected_dim,
            "ICO entry {idx} height mismatch"
        );
        let data_size = u32::from_le_bytes(
            bytes[entry_off + 8..entry_off + 12]
                .try_into()
                .expect("4-byte size"),
        ) as usize;
        let data_offset = u32::from_le_bytes(
            bytes[entry_off + 12..entry_off + 16]
                .try_into()
                .expect("4-byte offset"),
        ) as usize;
        assert!(data_size > 0, "ICO entry {idx} must be non-empty");
        assert!(
            data_offset >= 6 + expected_sizes.len() * 16 && data_offset + data_size <= bytes.len(),
            "ICO entry {idx} bounds ({data_offset}..{}) out of range ({})",
            data_offset + data_size,
            bytes.len()
        );
    }
}

#[test]
fn brand_emblem_and_watermark_emit_shapes_in_all_themes() {
    let ctx = crate::theme::test_egui_ctx();
    crate::theme::install_app_fonts(&ctx);

    for &theme in ThemeKind::all() {
        let pal = ThemePalette::for_theme(theme, 15.0);
        let out = crate::test_support::discard_textures(ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    paint_brand_emblem(
                        ui.painter(),
                        Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::splat(64.0)),
                    );
                    paint_brand_watermark(ui.painter(), Pos2::new(200.0, 120.0), 64.0, &pal);
                    let wm_rect = paint_brand_wordmark(
                        ui.painter(),
                        Pos2::new(200.0, 190.0),
                        22.0,
                        true,
                        &pal,
                    );
                    assert!(wm_rect.width() > 40.0 && wm_rect.height() > 14.0);
                });
            },
        ));
        assert!(
            out.shapes.len() >= 6,
            "Expected rich brand shapes for {theme:?}"
        );
    }
}
