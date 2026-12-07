use super::*;

mod cli_startup_and_git_tools;
mod end_to_end_flows;
mod fonts_and_visual_rendering;
mod window_dpi_and_theme;

pub(crate) fn update_test_textures(
    textures: &mut std::collections::HashMap<egui::TextureId, (usize, usize, Vec<[u8; 4]>)>,
    delta: &egui::TexturesDelta,
) {
    for (id, img_delta) in &delta.set {
        let (w, h, pixels): (usize, usize, Vec<[u8; 4]>) = match &img_delta.image {
            egui::ImageData::Color(c) => (
                c.size[0],
                c.size[1],
                c.pixels.iter().map(egui::Color32::to_array).collect(),
            ),
            egui::ImageData::Font(f) => (
                f.size[0],
                f.size[1],
                f.srgba_pixels(None).map(|p| p.to_array()).collect(),
            ),
        };
        if let Some([px, py]) = img_delta.pos {
            if let Some((tw, _th, dst)) = textures.get_mut(id) {
                for y in 0..h {
                    for x in 0..w {
                        dst[(py + y) * (*tw) + (px + x)] = pixels[y * w + x];
                    }
                }
            }
        } else {
            textures.insert(*id, (w, h, pixels));
        }
    }
    for id in &delta.free {
        textures.remove(id);
    }
}

pub(crate) fn rasterize_egui_rgba(
    ctx: &egui::Context,
    out: egui::FullOutput,
    textures: &std::collections::HashMap<egui::TextureId, (usize, usize, Vec<[u8; 4]>)>,
    logical_size: (u32, u32),
    ppp: f32,
    bg: [u8; 4],
) -> (usize, usize, Vec<u8>) {
    let pw = (logical_size.0 as f32 * ppp).round() as usize;
    let ph = (logical_size.1 as f32 * ppp).round() as usize;
    let mut fb = vec![0u8; pw * ph * 4];
    for px in fb.as_chunks_mut::<4>().0 {
        *px = bg;
    }
    let clipped = ctx.tessellate(out.shapes, out.pixels_per_point);
    for egui::ClippedPrimitive {
        clip_rect,
        primitive,
    } in clipped
    {
        let egui::epaint::Primitive::Mesh(mesh) = primitive else {
            continue;
        };
        let tex = textures.get(&mesh.texture_id);
        let cx0 = ((clip_rect.min.x * ppp).floor() as isize).clamp(0, pw as isize);
        let cy0 = ((clip_rect.min.y * ppp).floor() as isize).clamp(0, ph as isize);
        let cx1 = ((clip_rect.max.x * ppp).ceil() as isize).clamp(0, pw as isize);
        let cy1 = ((clip_rect.max.y * ppp).ceil() as isize).clamp(0, ph as isize);
        if cx1 <= cx0 || cy1 <= cy0 {
            continue;
        }
        let (tris, _) = mesh.indices.as_chunks::<3>();
        for &[i0, i1, i2] in tris {
            let v0 = mesh.vertices[i0 as usize];
            let v1 = mesh.vertices[i1 as usize];
            let v2 = mesh.vertices[i2 as usize];
            let x0 = v0.pos.x * ppp;
            let y0 = v0.pos.y * ppp;
            let x1 = v1.pos.x * ppp;
            let y1 = v1.pos.y * ppp;
            let x2 = v2.pos.x * ppp;
            let y2 = v2.pos.y * ppp;

            let area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
            if area.abs() < 1e-4 {
                continue;
            }
            let inv_area = 1.0 / area;
            let min_x = (x0.min(x1).min(x2).floor() as isize).max(cx0);
            let max_x = (x0.max(x1).max(x2).ceil() as isize).min(cx1 - 1);
            let min_y = (y0.min(y1).min(y2).floor() as isize).max(cy0);
            let max_y = (y0.max(y1).max(y2).ceil() as isize).min(cy1 - 1);
            if min_x > max_x || min_y > max_y {
                continue;
            }

            let c0 = v0.color.to_array();
            let c1 = v1.color.to_array();
            let c2 = v2.color.to_array();

            for py in min_y..=max_y {
                let fy = py as f32 + 0.5;
                for px in min_x..=max_x {
                    let fx = px as f32 + 0.5;
                    let w0 = ((x1 - fx) * (y2 - fy) - (x2 - fx) * (y1 - fy)) * inv_area;
                    let w1 = ((x2 - fx) * (y0 - fy) - (x0 - fx) * (y2 - fy)) * inv_area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                        continue;
                    }
                    let vr = (c0[0] as f32 * w0 + c1[0] as f32 * w1 + c2[0] as f32 * w2)
                        .clamp(0.0, 255.0);
                    let vg = (c0[1] as f32 * w0 + c1[1] as f32 * w1 + c2[1] as f32 * w2)
                        .clamp(0.0, 255.0);
                    let vb = (c0[2] as f32 * w0 + c1[2] as f32 * w1 + c2[2] as f32 * w2)
                        .clamp(0.0, 255.0);
                    let va = (c0[3] as f32 * w0 + c1[3] as f32 * w1 + c2[3] as f32 * w2)
                        .clamp(0.0, 255.0);

                    let (sr, sg, sb, sa) = if let Some((tw, th, tpx)) = tex {
                        let u = (v0.uv.x * w0 + v1.uv.x * w1 + v2.uv.x * w2).clamp(0.0, 1.0);
                        let v = (v0.uv.y * w0 + v1.uv.y * w1 + v2.uv.y * w2).clamp(0.0, 1.0);
                        let tx = ((u * (*tw as f32)) as usize).min(tw.saturating_sub(1));
                        let ty = ((v * (*th as f32)) as usize).min(th.saturating_sub(1));
                        let tp = tpx[ty * (*tw) + tx];
                        (
                            vr * tp[0] as f32 / 255.0,
                            vg * tp[1] as f32 / 255.0,
                            vb * tp[2] as f32 / 255.0,
                            va * tp[3] as f32 / 255.0,
                        )
                    } else {
                        (vr, vg, vb, va)
                    };

                    // Premultiplied alpha over-compositing (matches egui::epaint GPU shader!)
                    let idx = (py as usize * pw + px as usize) * 4;
                    let inv_a = 1.0 - (sa / 255.0);
                    fb[idx] = (sr + fb[idx] as f32 * inv_a).clamp(0.0, 255.0) as u8;
                    fb[idx + 1] = (sg + fb[idx + 1] as f32 * inv_a).clamp(0.0, 255.0) as u8;
                    fb[idx + 2] = (sb + fb[idx + 2] as f32 * inv_a).clamp(0.0, 255.0) as u8;
                    fb[idx + 3] = 255;
                }
            }
        }
    }
    (pw, ph, fb)
}

pub(crate) fn rasterize_egui_png(
    ctx: &egui::Context,
    out: egui::FullOutput,
    textures: &std::collections::HashMap<egui::TextureId, (usize, usize, Vec<[u8; 4]>)>,
    logical_size: (u32, u32),
    ppp: f32,
    bg: [u8; 4],
    dest_path: &Path,
) {
    let (pw, ph, fb) = rasterize_egui_rgba(ctx, out, textures, logical_size, ppp, bg);
    if let Some(parent) = dest_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let img = image::RgbaImage::from_raw(pw as u32, ph as u32, fb).expect("valid rgba");
    img.save(dest_path).expect("save png");
}
