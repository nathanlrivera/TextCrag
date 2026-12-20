mod images_and_cache;
mod links_outline_and_git;
mod scroll_perf_and_resilience;
mod shortcuts_and_interaction;
mod tasks_and_editing;

use super::harness::*;
use crate::app::*;
use crate::widgets::markdown_preview::MarkdownViewMode;
use crag_core::{ActionId, ThemeKind};
use egui::{Key, Modifiers, Pos2, Rect, TextureId};
use image::{ImageFormat, Rgba, RgbaImage};
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

pub(super) fn send_key_1400(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    key: Key,
    modifiers: Modifiers,
) -> egui::FullOutput {
    let mut r = make_raw(1400.0, 900.0);
    r.events = vec![
        egui::Event::ModifiersChanged(modifiers),
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        },
    ];
    run_frame(ctx, app, r)
}

pub(super) fn active_md_mode(app: &TextCragApp) -> Option<MarkdownViewMode> {
    app.workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .map(|t| t.view.markdown_view.mode)
}

pub(super) fn set_active_md_mode(app: &mut TextCragApp, mode: MarkdownViewMode) {
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.markdown_view.set_mode(mode);
    }
}

pub(super) fn active_caret_line(app: &TextCragApp) -> usize {
    let bid = app.active_buffer_id().expect("active buffer");
    let buf = app.workspace.vfs.get(bid).expect("buffer exists");
    let head = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .expect("active tab")
        .view
        .carets
        .primary()
        .head;
    buf.char_to_line_col(head).0
}

pub(super) fn write_svg(path: &Path, w: u32, h: u32, fill: &str) {
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"{fill}\"/></svg>"
    );
    std::fs::write(path, svg).unwrap();
}

pub(super) fn write_png(path: &Path, w: u32, h: u32, color: [u8; 4]) {
    let img = RgbaImage::from_pixel(w, h, Rgba(color));
    let mut buf = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut buf, ImageFormat::Png)
        .unwrap();
    std::fs::write(path, buf.into_inner()).unwrap();
}

/// Finds the screen-space position inside the `char_index`-th glyph of the first painted text
/// galley containing `needle`, at horizontal fraction `frac_x` (`0.0` = left edge, `1.0` = right).
pub(super) fn find_glyph_pos(
    out: &egui::FullOutput,
    needle: &str,
    char_index: usize,
    frac_x: f32,
) -> Option<Pos2> {
    fn visit(shape: &egui::Shape, needle: &str, char_index: usize, frac_x: f32) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(ts) => {
                if !ts.galley.text().contains(needle) {
                    return None;
                }
                let mut offset = 0usize;
                for row in &ts.galley.rows {
                    let count = row.glyphs.len();
                    if char_index >= offset && char_index < offset + count {
                        let col = char_index - offset;
                        let glyph = &row.glyphs[col];
                        let x0 = glyph.pos.x;
                        let x1 = row
                            .glyphs
                            .get(col + 1)
                            .map_or_else(|| glyph.max_x(), |next| next.pos.x.max(x0));
                        let x = ts.pos.x + x0 + (x1 - x0) * frac_x.clamp(0.05, 0.95);
                        let y = ts.pos.y + row.rect().center().y;
                        return Some(Pos2::new(x, y));
                    }
                    offset += row.char_count_including_newline().0;
                }
                None
            }
            egui::Shape::Vec(children) => children
                .iter()
                .find_map(|c| visit(c, needle, char_index, frac_x)),
            _ => None,
        }
    }
    out.shapes
        .iter()
        .find_map(|cs| visit(&cs.shape, needle, char_index, frac_x))
}

/// Finds the screen-space bounding rect of a painted non-font-atlas textured image mesh whose
/// left edge is at least `min_x`.
pub(super) fn find_painted_image_rect(out: &egui::FullOutput, min_x: f32) -> Option<Rect> {
    fn visit(shape: &egui::Shape, min_x: f32) -> Option<Rect> {
        match shape {
            egui::Shape::Mesh(mesh) => {
                if mesh.texture_id != TextureId::Managed(0) && !mesh.vertices.is_empty() {
                    let bounds = mesh.calc_bounds();
                    if bounds.min.x >= min_x && bounds.width() >= 12.0 && bounds.height() >= 12.0 {
                        return Some(bounds);
                    }
                }
                None
            }
            egui::Shape::Vec(children) => children.iter().find_map(|c| visit(c, min_x)),
            _ => None,
        }
    }
    out.shapes.iter().find_map(|cs| visit(&cs.shape, min_x))
}

/// Advances the shared deterministic test clock monotonically by ~`seconds` without rendering
/// extra frames so double-click windows and tooltip hover delays trigger cleanly.
pub(super) fn advance_test_clock(seconds: f32) {
    let steps = ((seconds / 0.02).ceil() as usize).max(1);
    for _ in 0..steps {
        let _ = make_raw(1400.0, 900.0);
    }
}

/// Moves the pointer onto `pos` across two positions and lets it rest across realistic frames
/// past `egui`'s click-suppression window (`0.1s`) and tooltip delay (`0.5s`), returning the
/// frame output with any hover tooltip rendered.
pub(super) fn hover_pos_for_tooltip(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    pos: Pos2,
    w: f32,
    h: f32,
) -> egui::FullOutput {
    advance_test_clock(0.20);
    let mut r0 = make_raw(w, h);
    r0.events
        .push(egui::Event::PointerMoved(Pos2::new(pos.x - 2.0, pos.y)));
    let _ = run_frame(ctx, app, r0);
    let mut r1 = make_raw(w, h);
    r1.events.push(egui::Event::PointerMoved(pos));
    let _ = run_frame(ctx, app, r1);
    let mut out = run_frame(ctx, app, make_raw(w, h));
    for _ in 0..45 {
        out = run_frame(ctx, app, make_raw(w, h));
    }
    out
}

/// Runs a pointer double-click after advancing past any prior click window so `egui` always
/// recognizes click #1 and click #2 as `double_clicked()` (never coalesced into a triple-click).
pub(super) fn send_fresh_double_click(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    pos: Pos2,
    w: f32,
    h: f32,
) -> egui::FullOutput {
    advance_test_clock(0.65);
    let mut reset = make_raw(w, h);
    reset.events.push(egui::Event::PointerMoved(pos));
    let _ = run_frame(ctx, app, reset);
    send_double_click(ctx, app, pos, w, h);
    run_frame(ctx, app, make_raw(w, h))
}

#[test]
fn markdown_tab_defaults_to_code_and_toggles_across_code_split_preview() {
    let dir = TestTempDir::new();
    let md_path = dir.path().join("README.md");
    std::fs::write(&md_path, "# Hello TextCrag\n\nBody paragraph.\n").unwrap();
    let rs_path = dir.path().join("lib.rs");
    std::fs::write(&rs_path, "pub fn x() {}\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&md_path, Some(0), Some(0));

    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Code));
    let out_code = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(find_text_rect(&out_code, "Code").is_some());
    assert!(find_text_rect(&out_code, "Split").is_some());
    assert!(find_text_rect(&out_code, "Preview").is_some());

    // ActionId::ToggleMarkdownPreview toggles Code -> Split -> Code
    app.execute_action(&ctx, ActionId::ToggleMarkdownPreview);
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Split));
    let out_split = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(find_text_rect(&out_split, "Sync Scroll").is_some());
    assert!(find_text_rect(&out_split, "Outline ▾").is_some());

    app.execute_action(&ctx, ActionId::ToggleMarkdownPreview);
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Code));

    // Clicking Preview remembers Preview as last_preview_mode on next ToggleMarkdownPreview
    assert!(click_in(&ctx, &mut app, &out_code, "Preview", 1400.0, 900.0).is_some());
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Preview));
    app.execute_action(&ctx, ActionId::ToggleMarkdownPreview);
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Code));
    app.execute_action(&ctx, ActionId::ToggleMarkdownPreview);
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Preview));

    // Pressing FindInFile in pure Preview mode reveals the editor by flipping Preview -> Split
    app.execute_action(&ctx, ActionId::FindInFile);
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Split));

    // Untitled buffer with manual Markdown language override also gets the preview bar
    let untitled = app.workspace.vfs.new_untitled("scratch.txt", "# Scratch\n");
    if let Some(b) = app.workspace.vfs.get_mut(untitled) {
        b.language_override = Some("Markdown".into());
    }
    app.open_buffer_in_active_group(untitled);
    let out_untitled = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(find_text_rect(&out_untitled, "Preview").is_some());

    // Non-Markdown file ignores ToggleMarkdownPreview with clear status message
    app.open_file_at(&rs_path, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::ToggleMarkdownPreview);
    assert!(app.runtime.status_msg.contains("Markdown"));
}

#[test]
fn markdown_preview_showcase_renders_cleanly_and_supports_optional_png_capture() {
    let dir = TestTempDir::new();
    let svg_path = dir.path().join("architecture.svg");
    std::fs::write(
        &svg_path,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"420\" height=\"64\" viewBox=\"0 0 420 64\">\
         <rect x=\"1\" y=\"1\" width=\"418\" height=\"62\" rx=\"8\" fill=\"#23272e\" stroke=\"#4a88c7\" stroke-width=\"1.5\"/>\
         <rect x=\"14\" y=\"14\" width=\"110\" height=\"36\" rx=\"6\" fill=\"#2d3748\" stroke=\"#74baff\"/>\
         <text x=\"69\" y=\"36\" fill=\"#e6f1ff\" font-size=\"12\" font-family=\"sans-serif\" text-anchor=\"middle\">ropey Buffer</text>\
         <line x1=\"124\" y1=\"32\" x2=\"154\" y2=\"32\" stroke=\"#74baff\" stroke-width=\"2\"/>\
         <rect x=\"154\" y=\"14\" width=\"118\" height=\"36\" rx=\"6\" fill=\"#2d3748\" stroke=\"#74baff\"/>\
         <text x=\"213\" y=\"36\" fill=\"#e6f1ff\" font-size=\"12\" font-family=\"sans-serif\" text-anchor=\"middle\">pulldown-cmark</text>\
         <line x1=\"272\" y1=\"32\" x2=\"302\" y2=\"32\" stroke=\"#74baff\" stroke-width=\"2\"/>\
         <rect x=\"302\" y=\"14\" width=\"104\" height=\"36\" rx=\"6\" fill=\"#1f3a2e\" stroke=\"#5cb874\"/>\
         <text x=\"354\" y=\"36\" fill=\"#d9f7e3\" font-size=\"12\" font-family=\"sans-serif\" text-anchor=\"middle\">egui Preview</text>\
         </svg>",
    )
    .unwrap();
    let md_path = dir.path().join("GUIDE.md");
    std::fs::write(
        &md_path,
        "# TextCrag Markdown Preview\n\n\
Native **CommonMark + GFM** preview with *two-way scroll sync*, `crag-syntax` highlighting, and [safe external links](https://github.com/nathanlrivera/TextCrag).\n\n\
> [!NOTE]\n\
> Press `Ctrl+Shift+V` (or `Cmd+Shift+V` on macOS) to toggle **Code** and **Split / Preview**.\n\n\
## Release Checklist\n\n\
- [x] Cached `pulldown-cmark` GFM parser & Outline dropdown\n\
- [x] Interactive undoable task checkboxes\n\
- [ ] Review live Split preview screenshot\n\n\
## Feature Matrix\n\n\
| Feature | Engine | Mode |\n\
| :--- | :---: | ---: |\n\
| Code Fences | `crag-syntax` (42 langs) | Cached |\n\
| Local SVG/PNG | `image` + `resvg` | Offline |\n\n\
![Markdown Pipeline](./architecture.svg)\n\n\
```rust\n\
pub fn render_markdown(doc: &MarkdownDocument) -> usize {\n\
    // Syntax-highlighted with TextCrag's 42-language engine\n\
    doc.blocks.len()\n\
}\n\
```\n",
    )
    .unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.cfg.theme = ThemeKind::BasaltMonolith;
    app.panels.open_left_tw = None;
    app.open_file_at(&md_path, Some(0), Some(0));
    set_active_md_mode(&mut app, MarkdownViewMode::Split);

    let mut textures: HashMap<TextureId, (usize, usize, Vec<[u8; 4]>)> = HashMap::new();
    let mut last_out = None;
    for step in 0..4 {
        let mut raw = make_raw(1400.0, 900.0);
        raw.time = Some(1.0 + f64::from(step) * 0.1);
        let mut out = ctx.run_ui(raw, |ui| app.render_frame(ui));
        crate::tests::update_test_textures(&mut textures, &mut out.textures_delta);
        last_out = Some(out);
    }
    let out = last_out.expect("rendered frame");
    assert!(find_text_rect(&out, "TextCrag Markdown Preview").is_some());
    assert!(find_text_rect(&out, "Release Checklist").is_some());
    assert!(find_text_rect(&out, "Feature Matrix").is_some());

    if let Ok(dest) = std::env::var("TEXTCRAG_CAPTURE_MD_PREVIEW_PNG") {
        let dest = dest.trim();
        let bg = ThemePalette::for_theme(app.cfg.theme, app.cfg.ui_font_size)
            .shell_bg
            .to_array();
        crate::tests::rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (1400, 900),
            1.0,
            bg,
            &PathBuf::from(dest),
        );
    }
}
