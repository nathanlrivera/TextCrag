// Pure-`std` supersampled rasterizer and Windows `.ico` encoder for TextCrag's
// **Basalt Monolith** brand icon (Windows 11 full-keyline square plate, macOS HIG
// padded squircle icon, and hero-scaled basalt crag & Caret Ice I-beam). Shared by
// `src/brand/mod.rs`, `build.rs`, and `scripts/build_macos_app.py`.

fn signed_distance_rounded_rect(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let hx = (x1 - x0) * 0.5;
    let hy = (y1 - y0) * 0.5;
    let r = r.min(hx).min(hy).max(0.0);
    let qx = (x - (x0 + hx)).abs() - (hx - r);
    let qy = (y - (y0 + hy)).abs() - (hy - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn inside_rounded_rect(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let r = r.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5).max(0.0);
    let cx = x.clamp(x0 + r, x1 - r);
    let cy = y.clamp(y0 + r, y1 - r);
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= r * r
}

fn point_in_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let d1 = (p.0 - b.0) * (a.1 - b.1) - (a.0 - b.0) * (p.1 - b.1);
    let d2 = (p.0 - c.0) * (b.1 - c.1) - (b.0 - c.0) * (p.1 - c.1);
    let d3 = (p.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (p.1 - a.1);
    let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
    let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
    !(has_neg && has_pos)
}

fn lerp_rgb_f32(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn sample_basalt_monolith(x: f32, y: f32, small_opt: bool) -> ([f32; 3], f32) {
    // 1. Full-keyline Windows 11 rounded plate (0.8..127.2 at <=32px, 2.0..126.0 at >32px)
    let (pad, rim_w) = if small_opt {
        (0.8_f32, 3.0_f32)
    } else {
        (2.0_f32, 2.4_f32)
    };
    let lo = pad;
    let hi = 128.0 - pad;
    let rx = 26.0_f32;
    if !inside_rounded_rect(x, y, lo, lo, hi, hi, rx) {
        return ([0.0, 0.0, 0.0], 0.0);
    }

    // 2. Top-lit Obsidian plate (#292F37 -> #171A1E) & specular slate rim (#525E6E -> #343C46)
    //    so the full square silhouette stays distinct on both dark and light Windows 11 taskbars
    let plate_t = ((y - lo) / (hi - lo)).clamp(0.0, 1.0);
    let in_inner = inside_rounded_rect(
        x,
        y,
        lo + rim_w,
        lo + rim_w,
        hi - rim_w,
        hi - rim_w,
        (rx - rim_w).max(4.0),
    );
    let mut rgb = if in_inner {
        lerp_rgb_f32(
            [0x29 as f32, 0x2F as f32, 0x37 as f32],
            [0x17 as f32, 0x1A as f32, 0x1E as f32],
            plate_t,
        )
    } else {
        lerp_rgb_f32(
            [0x52 as f32, 0x5E as f32, 0x6E as f32],
            [0x34 as f32, 0x3C as f32, 0x46 as f32],
            plate_t,
        )
    };

    let p = (x, y);
    // 3. Hero-scaled Left sunlit crag facet (14..58, 19..107 — 3 exact non-overlapping convex triangles)
    let in_left = point_in_triangle(p, (14.0, 107.0), (29.5, 61.0), (40.5, 66.0))
        || point_in_triangle(p, (14.0, 107.0), (40.5, 66.0), (58.0, 107.0))
        || point_in_triangle(p, (40.5, 66.0), (58.0, 19.0), (58.0, 107.0));
    if in_left {
        let t = ((y - 19.0) / 88.0).clamp(0.0, 1.0);
        rgb = lerp_rgb_f32(
            [0x74 as f32, 0xBA as f32, 0xFF as f32],
            [0x4A as f32, 0x88 as f32, 0xC7 as f32],
            t,
        );
    }

    // 4. Hero-scaled Right shadowed crag facet (70..114, 31..107 — 3 exact non-overlapping convex triangles)
    let in_right = point_in_triangle(p, (70.0, 31.0), (90.0, 55.0), (70.0, 107.0))
        || point_in_triangle(p, (70.0, 107.0), (90.0, 55.0), (114.0, 107.0))
        || point_in_triangle(p, (90.0, 55.0), (99.5, 50.0), (114.0, 107.0));
    if in_right {
        let t = ((y - 31.0) / 76.0).clamp(0.0, 1.0);
        rgb = lerp_rgb_f32(
            [0x43 as f32, 0x6F as f32, 0x9E as f32],
            [0x27 as f32, 0x41 as f32, 0x5E as f32],
            t,
        );
    }

    // 5. Central luminous I-beam Caret (#E6F1FF) with optical weight tuning for <=32px taskbar icons
    let (bar_x0, bar_x1, stem_x0, stem_x1, top_y0, top_y1, bot_y0, bot_y1) = if small_opt {
        (49.0, 79.0, 60.6, 67.4, 13.5, 20.5, 107.5, 114.5)
    } else {
        (50.0, 78.0, 61.4, 66.6, 14.0, 20.0, 108.0, 114.0)
    };
    let in_caret = inside_rounded_rect(x, y, bar_x0, top_y0, bar_x1, top_y1, 2.0)
        || ((stem_x0..=stem_x1).contains(&x) && (17.0..=111.0).contains(&y))
        || inside_rounded_rect(x, y, bar_x0, bot_y0, bar_x1, bot_y1, 2.0);
    if in_caret {
        rgb = [0xE6 as f32, 0xF1 as f32, 0xFF as f32];
    }

    (rgb, 1.0)
}

/// Samples the **Basalt Monolith** icon inset to the macOS HIG app icon safe area
/// (824×824 inside a 1024×1024 canvas, i.e., `12.5..115.5` in 128-unit space) with
/// a subtle analytical drop shadow so the Dock/Finder icon aligns with native macOS apps.
fn sample_macos_basalt_monolith(x: f32, y: f32, small_opt: bool) -> ([f32; 3], f32) {
    let plate_lo = if small_opt { 0.8_f32 } else { 2.0_f32 };
    let plate_w = 128.0 - 2.0 * plate_lo;
    let mac_lo = 12.5_f32;
    let mac_hi = 115.5_f32;
    let mac_w = mac_hi - mac_lo;
    let scale = plate_w / mac_w;

    let sx = plate_lo + (x - mac_lo) * scale;
    let sy = plate_lo + (y - mac_lo) * scale;
    let (rgb, a) = sample_basalt_monolith(sx, sy, small_opt);
    if a > 0.0 {
        return (rgb, a);
    }

    let mac_r = 26.0_f32 / scale;
    let shadow_dy = 1.8_f32;
    let blur = 4.2_f32;
    let sd = signed_distance_rounded_rect(x, y - shadow_dy, mac_lo, mac_lo, mac_hi, mac_hi, mac_r);
    if sd < blur {
        let t = (1.0 - sd.max(0.0) / blur).clamp(0.0, 1.0);
        return ([0.0, 0.0, 0.0], 0.28 * t * t);
    }
    ([0.0, 0.0, 0.0], 0.0)
}

/// Rasterizes the **Basalt Monolith** icon into `size × size` straight unpremultiplied RGBA
/// using adaptive supersampled anti-aliasing. When `macos_hig_padding` is `true`, insets the
/// icon to the standard macOS HIG squircle safe area with a subtle drop shadow.
pub(crate) fn rasterize_icon_rgba(size: u32, macos_hig_padding: bool) -> Vec<u8> {
    let sz = size.max(1);
    let mut out = vec![0u8; (sz * sz * 4) as usize];
    let small_opt = sz <= 32;
    let inv_sz = 1.0_f32 / (sz as f32);
    let ss: u32 = if sz <= 64 {
        8
    } else if macos_hig_padding && sz >= 512 {
        2
    } else {
        4
    };
    let inv_ss = 1.0_f32 / (ss as f32);
    let total_samples = (ss * ss) as f32;

    for py in 0..sz {
        for px in 0..sz {
            let mut sum_r = 0.0_f32;
            let mut sum_g = 0.0_f32;
            let mut sum_b = 0.0_f32;
            let mut sum_a = 0.0_f32;

            for sy in 0..ss {
                let y = (py as f32 + (sy as f32 + 0.5) * inv_ss) * inv_sz * 128.0;
                for sx in 0..ss {
                    let x = (px as f32 + (sx as f32 + 0.5) * inv_ss) * inv_sz * 128.0;
                    let (rgb, a) = if macos_hig_padding {
                        sample_macos_basalt_monolith(x, y, small_opt)
                    } else {
                        sample_basalt_monolith(x, y, small_opt)
                    };
                    sum_r += rgb[0] * a;
                    sum_g += rgb[1] * a;
                    sum_b += rgb[2] * a;
                    sum_a += a;
                }
            }

            let idx = ((py * sz + px) * 4) as usize;
            if sum_a > 1e-5 {
                let inv_a = 1.0 / sum_a;
                out[idx] = (sum_r * inv_a).round().clamp(0.0, 255.0) as u8;
                out[idx + 1] = (sum_g * inv_a).round().clamp(0.0, 255.0) as u8;
                out[idx + 2] = (sum_b * inv_a).round().clamp(0.0, 255.0) as u8;
                out[idx + 3] = ((sum_a / total_samples) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Rasterizes the **Basalt Monolith** icon into `size × size` straight unpremultiplied RGBA
/// using adaptive supersampled anti-aliasing (8×8 for `<=64px`, 4×4 for `>64px`).
pub(crate) fn rasterize_brand_icon_rgba(size: u32) -> Vec<u8> {
    rasterize_icon_rgba(size, false)
}

/// Encodes a multi-resolution Windows `.ico` file using 32-bit BGRA `BITMAPINFOHEADER` DIB frames
/// plus 1-bit `AND` masks (universally supported by `rc.exe` and all Windows Explorer / Taskbar sizes).
pub(crate) fn encode_brand_ico(sizes: &[u32]) -> Vec<u8> {
    let mut frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &raw_sz in sizes {
        let sz = raw_sz.max(1);
        let rgba = rasterize_brand_icon_rgba(sz);
        let xor_bytes = (sz * sz * 4) as usize;
        let and_row_stride = (sz.div_ceil(32) * 4) as usize;
        let and_bytes = and_row_stride * (sz as usize);
        let mut dib = Vec::with_capacity(40 + xor_bytes + and_bytes);

        // BITMAPINFOHEADER (40 bytes)
        dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
        dib.extend_from_slice(&(sz as i32).to_le_bytes()); // biWidth
        dib.extend_from_slice(&((sz * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
        dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
        dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
        dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
        dib.extend_from_slice(&(xor_bytes as u32).to_le_bytes()); // biSizeImage
        dib.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
        dib.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
        dib.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
        dib.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

        // Bottom-up BGRA XOR bitmap
        for y in (0..sz).rev() {
            for x in 0..sz {
                let idx = ((y * sz + x) * 4) as usize;
                dib.push(rgba[idx + 2]); // B
                dib.push(rgba[idx + 1]); // G
                dib.push(rgba[idx]); // R
                dib.push(rgba[idx + 3]); // A
            }
        }

        // Bottom-up 1-bit AND transparency mask (1 = transparent, 0 = opaque)
        for y in (0..sz).rev() {
            let mut row = vec![0u8; and_row_stride];
            for x in 0..sz {
                let idx = ((y * sz + x) * 4) as usize;
                if rgba[idx + 3] == 0 {
                    row[(x / 8) as usize] |= 0x80u8 >> (x % 8);
                }
            }
            dib.extend_from_slice(&row);
        }

        frames.push((sz, dib));
    }

    let count = frames.len() as u16;
    let header_len = 6usize + 16usize * frames.len();
    let total_payload: usize = frames.iter().map(|(_, d)| d.len()).sum();
    let mut ico = Vec::with_capacity(header_len + total_payload);

    // ICONDIR (6 bytes)
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = 1 (ICO)
    ico.extend_from_slice(&count.to_le_bytes());

    // ICONDIRENTRY × count (16 bytes each)
    let mut offset = header_len as u32;
    for (sz, dib) in &frames {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        ico.push(dim); // bWidth
        ico.push(dim); // bHeight
        ico.push(0); // bColorCount
        ico.push(0); // bReserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        ico.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        ico.extend_from_slice(&(dib.len() as u32).to_le_bytes()); // dwBytesInRes
        ico.extend_from_slice(&offset.to_le_bytes()); // dwImageOffset
        offset += dib.len() as u32;
    }

    for (_, dib) in frames {
        ico.extend_from_slice(&dib);
    }

    ico
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_and_sampling_helpers_cover_all_regions() {
        assert!(!inside_rounded_rect(-1.0, 5.0, 0.0, 0.0, 10.0, 10.0, 2.0));
        assert!(!inside_rounded_rect(11.0, 5.0, 0.0, 0.0, 10.0, 10.0, 2.0));
        assert!(!inside_rounded_rect(5.0, -1.0, 0.0, 0.0, 10.0, 10.0, 2.0));
        assert!(!inside_rounded_rect(5.0, 11.0, 0.0, 0.0, 10.0, 10.0, 2.0));
        // Corner outside rounded arc
        assert!(!inside_rounded_rect(0.1, 0.1, 0.0, 0.0, 10.0, 10.0, 4.0));
        assert!(inside_rounded_rect(5.0, 5.0, 0.0, 0.0, 10.0, 10.0, 4.0));

        assert!(point_in_triangle(
            (1.0, 1.0),
            (0.0, 0.0),
            (4.0, 0.0),
            (0.0, 4.0)
        ));
        assert!(!point_in_triangle(
            (3.5, 3.5),
            (0.0, 0.0),
            (4.0, 0.0),
            (0.0, 4.0)
        ));

        assert_eq!(
            lerp_rgb_f32([0.0, 10.0, 20.0], [100.0, 110.0, 120.0], -1.0),
            [0.0, 10.0, 20.0]
        );
        assert_eq!(
            lerp_rgb_f32([0.0, 10.0, 20.0], [100.0, 110.0, 120.0], 0.5),
            [50.0, 60.0, 70.0]
        );
        assert_eq!(
            lerp_rgb_f32([0.0, 10.0, 20.0], [100.0, 110.0, 120.0], 2.0),
            [100.0, 110.0, 120.0]
        );

        for small_opt in [true, false] {
            // Outside rounded plate corner
            assert_eq!(sample_basalt_monolith(0.0, 0.0, small_opt).1, 0.0);
            // Rim pixel
            assert_eq!(sample_basalt_monolith(64.0, 2.5, small_opt).1, 1.0);
            // Inner obsidian plate
            let (obs, a) = sample_basalt_monolith(20.0, 30.0, small_opt);
            assert_eq!(a, 1.0);
            assert!(obs[0] < 60.0 && obs[1] < 60.0);
            // Left sunlit crag
            let (left, a) = sample_basalt_monolith(45.0, 80.0, small_opt);
            assert_eq!(a, 1.0);
            assert!(left[2] > left[0]);
            // Right shadowed crag
            let (right, a) = sample_basalt_monolith(85.0, 80.0, small_opt);
            assert_eq!(a, 1.0);
            assert!(right[2] > right[0]);
            // Central Caret Ice stem
            let (caret, a) = sample_basalt_monolith(64.0, 64.0, small_opt);
            assert_eq!(a, 1.0);
            assert_eq!(caret, [0xE6 as f32, 0xF1 as f32, 0xFF as f32]);
        }
    }

    #[test]
    fn rasterize_and_encode_ico_all_sizes_and_zero_clamp() {
        // Zero size clamps cleanly to 1x1
        let tiny = rasterize_brand_icon_rgba(0);
        assert_eq!(tiny.len(), 4);

        // Both <=64 (8x8 SS) and >64 (4x4 SS) and small_opt <=32
        for &sz in &[16u32, 32, 48, 96] {
            let rgba = rasterize_brand_icon_rgba(sz);
            assert_eq!(rgba.len(), (sz * sz * 4) as usize);
            // Top-left corner outside rounded plate is transparent
            assert_eq!(rgba[3], 0);
            // Center hits opaque Caret Ice stem
            let mid = ((sz / 2) * sz + (sz / 2)) as usize * 4;
            assert_eq!(rgba[mid + 3], 255);
        }

        // Encode multi-resolution ICO including 256px (dim byte == 0)
        let sizes = [16u32, 32, 64, 256];
        let ico = encode_brand_ico(&sizes);
        assert_eq!(&ico[0..6], &[0, 0, 1, 0, 4, 0]);

        let mut expected_offset = 6u32 + 16 * sizes.len() as u32;
        for (i, &sz) in sizes.iter().enumerate() {
            let entry = &ico[6 + i * 16..6 + (i + 1) * 16];
            let expected_dim = if sz >= 256 { 0u8 } else { sz as u8 };
            assert_eq!(entry[0], expected_dim);
            assert_eq!(entry[1], expected_dim);
            assert_eq!(u16::from_le_bytes([entry[4], entry[5]]), 1);
            assert_eq!(u16::from_le_bytes([entry[6], entry[7]]), 32);
            let bytes_in_res = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
            let img_offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);
            assert_eq!(img_offset, expected_offset);

            let dib = &ico[img_offset as usize..(img_offset + bytes_in_res) as usize];
            assert_eq!(u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]), 40);
            assert_eq!(
                i32::from_le_bytes([dib[4], dib[5], dib[6], dib[7]]),
                sz as i32
            );
            assert_eq!(
                i32::from_le_bytes([dib[8], dib[9], dib[10], dib[11]]),
                (sz * 2) as i32
            );
            expected_offset += bytes_in_res;
        }
        assert_eq!(ico.len(), expected_offset as usize);

        // Regression: encode_brand_ico(&[0]) clamps to 1x1 valid DIB instead of 0x0 header
        let zero_ico = encode_brand_ico(&[0]);
        assert_eq!(&zero_ico[0..6], &[0, 0, 1, 0, 1, 0]);
        assert_eq!(zero_ico[6], 1);
        assert_eq!(zero_ico[7], 1);

        // macOS HIG padded icon leaves transparent outer border and opaque Caret Ice center
        let mac_rgba = rasterize_icon_rgba(64, true);
        assert_eq!(mac_rgba.len(), 64 * 64 * 4);
        // Outer edge pixels are transparent (inset ~10% per macOS HIG)
        assert_eq!(mac_rgba[3], 0);
        assert_eq!(mac_rgba[(32 * 64) * 4 + 3], 0);
        // Center pixel hits opaque Caret Ice stem
        let center_idx = (32 * 64 + 32) * 4;
        assert_eq!(mac_rgba[center_idx + 3], 255);
        assert!(mac_rgba[center_idx] >= 220 && mac_rgba[center_idx + 2] >= 245);
        // Subtle drop shadow just below the bottom plate edge (~y=117 in 128-unit space -> py=58)
        let shadow_idx = (58 * 64 + 32) * 4;
        assert!(
            mac_rgba[shadow_idx + 3] > 0 && mac_rgba[shadow_idx + 3] < 128,
            "expected translucent macOS drop shadow below plate, got alpha {}",
            mac_rgba[shadow_idx + 3]
        );
    }
}
