use super::*;
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crate::popups::settings_dialog::SettingsSection;

fn preview_output_dir() -> PathBuf {
    std::env::var_os("TEXTCRAG_PREVIEW_DIR").map_or_else(
        || {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("target")
                .join("ui_previews")
        },
        PathBuf::from,
    )
}

/// Software-rasterizes `egui`'s exact tessellated triangles & `FontImage` atlas at 1.5x `HiDPI`
/// into crisp PNG screenshots so visual polish (fonts, icons, borders, alignment) can be inspected directly!
#[test]
#[ignore = "Generates visual polish preview PNGs under target/ui_previews/"]
fn render_visual_polish_preview_png() {
    use std::collections::HashMap;

    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let mut app = TextCragApp::new(None, None, None, true);
    app.cfg.show_navigation_bar = true;
    app.open_project_folder(root.clone(), true);
    let cargo_toml = root.join("Cargo.toml");
    if cargo_toml.is_file() {
        app.open_file_at(&cargo_toml, Some(0), Some(0));
    }
    let theme_rs = root
        .join("crates")
        .join("textcrag")
        .join("src")
        .join("theme.rs");
    if theme_rs.is_file() {
        app.open_file_at(&theme_rs, Some(0), Some(0));
    }
    app.panels.open_left_tw = Some(widgets::stripe::ToolWindowId::Project);
    app.panels.open_bottom_tw = Some(widgets::stripe::ToolWindowId::GitLog);
    app.panels.project_tree.expanded.insert(root.join("crates"));
    app.panels
        .project_tree
        .expanded
        .insert(root.join("crates").join("textcrag"));

    let ppp = 1.5_f32;
    let lw = 1280u32;
    let lh = 760u32;
    let mut inp = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(lw as f32, lh as f32),
        )),
        focused: true,
        ..Default::default()
    };
    inp.viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .native_pixels_per_point = Some(ppp);

    let mut textures = HashMap::new();
    let mut last_out = None;
    let mut t = 0.0_f64;
    for _ in 0..3 {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        last_out = Some(out);
    }

    let scratch_dir = preview_output_dir();
    if let Some(out) = last_out {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp,
            [0x1E, 0x21, 0x24, 0xFF],
            &scratch_dir.join("ui_polish_main.png"),
        );
    }

    // Second preview: Settings dialog open
    app.modals.settings_dialog.open = true;
    app.modals.settings_dialog.section = SettingsSection::Appearance;
    let mut last_out2 = None;
    for _ in 0..4 {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        last_out2 = Some(out);
    }
    if let Some(out) = last_out2 {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp,
            [0x1E, 0x21, 0x24, 0xFF],
            &scratch_dir.join("ui_polish_settings.png"),
        );
    }

    // Settings dialog in Limestone Light with pointer hovering a checkbox (`Reveal Active File in Tree`)
    app.cfg.theme = crag_core::ThemeKind::LimestoneLight;
    let mut light_cb_rects: Vec<egui::Rect> = Vec::new();
    for _ in 0..3 {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        light_cb_rects.clear();
        for cs in &out.shapes {
            if let egui::Shape::Rect(rs) = &cs.shape {
                let r = rs.rect;
                if r.min.x > 400.0
                    && r.width() >= 10.0
                    && r.width() <= 24.0
                    && (r.width() - r.height()).abs() < 1.0
                {
                    light_cb_rects.push(r);
                }
            }
        }
    }
    light_cb_rects.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    if let Some(&hover_cb) = light_cb_rects.get(6).or_else(|| light_cb_rects.first()) {
        let mut last_out2_hover = None;
        for _ in 0..3 {
            t += 0.1;
            let mut frame_inp = inp.clone();
            frame_inp.time = Some(t);
            frame_inp
                .events
                .push(egui::Event::PointerMoved(hover_cb.center()));
            let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
            update_test_textures(&mut textures, &mut out.textures_delta);
            last_out2_hover = Some(out);
        }
        if let Some(out) = last_out2_hover {
            rasterize_egui_png(
                &ctx,
                out,
                &textures,
                (lw, lh),
                ppp,
                [0xF4, 0xF5, 0xF7, 0xFF],
                &scratch_dir.join("ui_polish_settings_hover_light.png"),
            );
        }
    }
    app.cfg.theme = crag_core::ThemeKind::GraphiteSlate;
    app.modals.settings_dialog.open = false;
    app.panels.open_bottom_tw = None;

    // Fourth preview: Open `File` menu (verifying submenu vs item left-gutter alignment) + Empty Editor Watermark
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        g.tabs.clear();
        g.active_index = 0;
    }
    let file_pos = egui::pos2(26.0, 16.0);
    let click_events = [
        vec![
            egui::Event::PointerMoved(file_pos),
            egui::Event::PointerButton {
                pos: file_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        vec![
            egui::Event::PointerMoved(file_pos),
            egui::Event::PointerButton {
                pos: file_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        vec![egui::Event::PointerMoved(egui::pos2(90.0, 48.0))],
        vec![egui::Event::PointerMoved(egui::pos2(90.0, 48.0))],
        vec![egui::Event::PointerMoved(egui::pos2(90.0, 48.0))],
    ];
    let mut last_out4 = None;
    for evs in click_events {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        frame_inp.events = evs;
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        last_out4 = Some(out);
    }
    if let Some(out) = last_out4 {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp,
            [0x1E, 0x21, 0x24, 0xFF],
            &scratch_dir.join("ui_polish_menu.png"),
        );
    }

    // Fifth preview: Limestone Light theme + Search All (proving Light-theme contrast across tabs, stripes, headers, & popups)
    t += 0.1;
    let mut esc_inp = inp.clone();
    esc_inp.time = Some(t);
    esc_inp.events = vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }];
    let mut out_esc = ctx.run_ui(esc_inp, |ui| app.render_frame(ui));
    update_test_textures(&mut textures, &mut out_esc.textures_delta);

    app.cfg.theme = crag_core::ThemeKind::LimestoneLight;
    if theme_rs.is_file() {
        app.open_file_at(&theme_rs, Some(0), Some(0));
    }
    if cargo_toml.is_file() {
        app.open_file_at(&cargo_toml, Some(0), Some(0));
    }
    app.panels.open_bottom_tw = Some(widgets::stripe::ToolWindowId::GitLog);
    app.modals.search_all.open = true;
    app.modals.search_all.tab = popups::search_all::SearchAllTab::All;
    app.modals.search_all.query = "save".to_string();
    let mut last_out5 = None;
    for _ in 0..3 {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        last_out5 = Some(out);
    }
    if let Some(out) = last_out5 {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp,
            [0xF2, 0xF2, 0xF2, 0xFF],
            &scratch_dir.join("ui_polish_light.png"),
        );
    }

    // Sixth previews: Basalt Monolith brand showcases (Empty Editor Watermark in Slate & Light + About Dialog)
    app.modals.search_all.open = false;
    app.panels.open_bottom_tw = None;
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        g.tabs.clear();
        g.active_index = 0;
    }

    // Empty Editor — Graphite Slate
    app.cfg.theme = crag_core::ThemeKind::GraphiteSlate;
    let mut last_brand_empty_dark = None;
    for _ in 0..3 {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        last_brand_empty_dark = Some(out);
    }
    if let Some(out) = last_brand_empty_dark {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp,
            [0x1E, 0x21, 0x24, 0xFF],
            &scratch_dir.join("brand_empty_slate.png"),
        );
    }

    // Empty Editor — Limestone Light
    app.cfg.theme = crag_core::ThemeKind::LimestoneLight;
    let mut last_brand_empty_light = None;
    for _ in 0..3 {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        last_brand_empty_light = Some(out);
    }
    if let Some(out) = last_brand_empty_light {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp,
            [0xF2, 0xF2, 0xF2, 0xFF],
            &scratch_dir.join("brand_empty_light.png"),
        );
    }

    // About TextCrag Dialog — Graphite Slate
    app.cfg.theme = crag_core::ThemeKind::GraphiteSlate;
    if theme_rs.is_file() {
        app.open_file_at(&theme_rs, Some(0), Some(0));
    }
    app.modals.about_dialog.open = true;
    let mut last_brand_about = None;
    for _ in 0..3 {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        last_brand_about = Some(out);
    }
    if let Some(out) = last_brand_about {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp,
            [0x1E, 0x21, 0x24, 0xFF],
            &scratch_dir.join("brand_about_slate.png"),
        );
    }
    // Basalt Monolith Theme Showcase (Project Tree + Split: Code & Empty Watermark + Git Log)
    app.modals.about_dialog.open = false;
    app.cfg.theme = crag_core::ThemeKind::BasaltMonolith;
    app.panels.open_bottom_tw = Some(widgets::stripe::ToolWindowId::GitLog);
    app.execute_action(&ctx, crag_core::ActionId::SplitRight);
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        g.tabs.clear();
        g.active_index = 0;
    }
    let mut last_brand_basalt = None;
    for _ in 0..3 {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        last_brand_basalt = Some(out);
    }
    if let Some(out) = last_brand_basalt {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp,
            [0x1E, 0x21, 0x24, 0xFF],
            &scratch_dir.join("brand_basalt_theme.png"),
        );
    }

    // Diff Document Tab Showcase (Basalt Monolith with code tabs + active Side-by-Side Diff tab)
    app.execute_action(&ctx, crag_core::ActionId::Unsplit);
    app.panels.open_bottom_tw = None;
    if cargo_toml.is_file() {
        app.open_file_at(&cargo_toml, Some(0), Some(0));
    }
    if theme_rs.is_file() {
        app.open_file_at(&theme_rs, Some(0), Some(0));
    }
    let diff_left_sample = concat!(
        "pub struct UiMetrics {\n",
        "    pub scale: f32,\n",
        "    pub menu_bar_h: f32,\n",
        "    pub toolbar_h: f32,\n",
        "    pub tab_h: f32,\n",
        "}\n",
        "// unchanged context 01\n",
        "// unchanged context 02\n",
        "// unchanged context 03\n",
        "// unchanged context 04\n",
        "// unchanged context 05\n",
        "// unchanged context 06\n",
        "// unchanged context 07\n",
        "// unchanged context 08\n",
        "// unchanged context 09\n",
        "// unchanged context 10\n",
        "// unchanged context 11\n",
        "// unchanged context 12\n",
        "// unchanged context 13\n",
        "// unchanged context 14\n",
        "impl UiMetrics {\n",
        "    pub fn default_height() -> f32 {\n",
        "        28.0\n",
        "    }\n",
        "}\n",
    );
    let diff_right_sample = concat!(
        "pub struct UiMetrics {\n",
        "    pub scale: f32,\n",
        "    pub menu_bar_h: f32,\n",
        "    pub toolbar_h: f32,\n",
        "    pub header_h: f32,\n",
        "    pub tab_h: f32,\n",
        "}\n",
        "// unchanged context 01\n",
        "// unchanged context 02\n",
        "// unchanged context 03\n",
        "// unchanged context 04\n",
        "// unchanged context 05\n",
        "// unchanged context 06\n",
        "// unchanged context 07\n",
        "// unchanged context 08\n",
        "// unchanged context 09\n",
        "// unchanged context 10\n",
        "// unchanged context 11\n",
        "// unchanged context 12\n",
        "// unchanged context 13\n",
        "// unchanged context 14\n",
        "impl UiMetrics {\n",
        "    pub fn default_height() -> f32 {\n",
        "        32.0\n",
        "    }\n",
        "}\n",
    );
    let preview_did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("preview_diff_tab".into()),
        tab_title: "Diff: theme.rs".into(),
        tooltip: "Git Diff — crates/textcrag/src/theme.rs (HEAD vs Working)".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: diff_left_sample,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "crates/textcrag/src/theme.rs".into(),
            text: diff_right_sample,
            editable: true,
        },
        target_right_path: Some(theme_rs.clone()),
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&preview_did) {
        d.collapse_unchanged = true;
        d.nav_series = Some(popups::diff_and_merge::DiffFileSeries::WorkingTree {
            paths: vec![
                theme_rs.clone(),
                cargo_toml.clone(),
                root.join("crates")
                    .join("textcrag")
                    .join("src")
                    .join("app")
                    .join("mod.rs"),
            ],
            index: 0,
        });
        d.recompute_diff_and_folds();
    }
    let mut last_diff_tab = None;
    for _ in 0..3 {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        last_diff_tab = Some(out);
    }
    if let Some(out) = last_diff_tab {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp,
            [0x1E, 0x21, 0x24, 0xFF],
            &scratch_dir.join("ui_polish_diff_tab.png"),
        );
    }

    // Unified ("Oneside") Diff Viewer Showcase (dual line numbers, syntax + inline highlights, collapsed banner)
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&preview_did) {
        d.unified_mode = true;
    }
    let mut last_diff_uni = None;
    for _ in 0..3 {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        last_diff_uni = Some(out);
    }
    if let Some(out) = last_diff_uni {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp,
            [0x1E, 0x21, 0x24, 0xFF],
            &scratch_dir.join("ui_polish_diff_unified.png"),
        );
    }
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&preview_did) {
        d.unified_mode = false;
    }

    // Commit Panel Showcase (Select All tri-state checkbox, group checkboxes, Amend auto-fill)
    app.panels.open_left_tw = Some(widgets::stripe::ToolWindowId::Commit);
    app.panels.commit_pane.head_commit = Some((
        "105d381".into(),
        "Polish diff document tab and commit panel".into(),
    ));
    app.panels.commit_pane.sync_files(vec![
        crag_vcs::ChangedFileEntry {
            rel_path: "crates/textcrag/src/app/mod.rs".into(),
            abs_path: root.join("crates/textcrag/src/app/mod.rs"),
            status: crag_vcs::FileVcsStatus::Modified,
            is_staged: false,
            has_unstaged: true,
            head_text: "a\nb\nc\nd\ne\n".into(),
            working_text: "a2\nb\nc\nd\ne2\n".into(),
            hunks: crag_vcs::compute_diff("a\nb\nc\nd\ne\n", "a2\nb\nc\nd\ne2\n")
                .hunks
                .into_iter()
                .filter(|h| h.kind != crag_vcs::HunkKind::Unchanged)
                .collect(),
        },
        crag_vcs::ChangedFileEntry {
            rel_path: "crates/textcrag/src/theme.rs".into(),
            abs_path: root.join("crates/textcrag/src/theme.rs"),
            status: crag_vcs::FileVcsStatus::Modified,
            is_staged: false,
            has_unstaged: true,
            head_text: "x\n".into(),
            working_text: "y\n".into(),
            hunks: crag_vcs::compute_diff("x\n", "y\n")
                .hunks
                .into_iter()
                .filter(|h| h.kind != crag_vcs::HunkKind::Unchanged)
                .collect(),
        },
        crag_vcs::ChangedFileEntry {
            rel_path: "notes/scratch.md".into(),
            abs_path: root.join("notes/scratch.md"),
            status: crag_vcs::FileVcsStatus::Untracked,
            is_staged: false,
            has_unstaged: true,
            head_text: String::new(),
            working_text: "todo\n".into(),
            hunks: Vec::new(),
        },
    ]);
    app.panels.commit_pane.message.clear();
    app.panels.commit_pane.amend = false;
    app.panels.commit_pane.set_amend(true);
    let mut last_commit_pane = None;
    for _ in 0..3 {
        t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(&mut textures, &mut out.textures_delta);
        last_commit_pane = Some(out);
    }
    if let Some(out) = last_commit_pane {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp,
            [0x1E, 0x21, 0x24, 0xFF],
            &scratch_dir.join("ui_polish_commit.png"),
        );
    }

    assert!(scratch_dir.join("ui_polish_main.png").is_file());
    assert!(scratch_dir.join("ui_polish_settings.png").is_file());
    assert!(scratch_dir.join("ui_polish_menu.png").is_file());
    assert!(scratch_dir.join("ui_polish_light.png").is_file());
    assert!(scratch_dir.join("ui_polish_diff_tab.png").is_file());
    assert!(scratch_dir.join("ui_polish_commit.png").is_file());
    assert!(scratch_dir.join("brand_empty_slate.png").is_file());
    assert!(scratch_dir.join("brand_empty_light.png").is_file());
    assert!(scratch_dir.join("brand_about_slate.png").is_file());
    assert!(scratch_dir.join("brand_basalt_theme.png").is_file());

    // Generate 1:1 Windows 11 Dark & Light Taskbar Icon Comparison Sheet (16, 24, 32, 48, 128)
    let sheet_w = 560u32;
    let sheet_h = 340u32;
    let mut sheet = vec![0u8; (sheet_w * sheet_h * 4) as usize];
    let fill_rect = |buf: &mut [u8], x0: u32, y0: u32, w: u32, h: u32, col: [u8; 4]| {
        for y in y0..(y0 + h).min(sheet_h) {
            for x in x0..(x0 + w).min(sheet_w) {
                let i = ((y * sheet_w + x) * 4) as usize;
                buf[i..i + 4].copy_from_slice(&col);
            }
        }
    };
    let blit_rgba = |buf: &mut [u8], dx: u32, dy: u32, sw: u32, sh: u32, src: &[u8]| {
        for y in 0..sh {
            for x in 0..sw {
                let tx = dx + x;
                let ty = dy + y;
                if tx >= sheet_w || ty >= sheet_h {
                    continue;
                }
                let si = ((y * sw + x) * 4) as usize;
                let di = ((ty * sheet_w + tx) * 4) as usize;
                let a = src[si + 3] as f32 / 255.0;
                let inv = 1.0 - a;
                buf[di] = (src[si] as f32 * a + buf[di] as f32 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                buf[di + 1] = (src[si + 1] as f32 * a + buf[di + 1] as f32 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                buf[di + 2] = (src[si + 2] as f32 * a + buf[di + 2] as f32 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                buf[di + 3] = 255;
            }
        }
    };

    // Top half: Windows 11 Dark Taskbar (#1C1E22); Bottom half: Light Taskbar (#E8ECF2)
    fill_rect(&mut sheet, 0, 0, sheet_w, 170, [0x1C, 0x1E, 0x22, 255]);
    fill_rect(&mut sheet, 0, 170, sheet_w, 170, [0xE8, 0xEC, 0xF2, 255]);
    fill_rect(&mut sheet, 0, 169, sheet_w, 2, [0x3E, 0x44, 0x4C, 255]);

    // Reference full-keyline 32x32 neighbor tiles on Dark & Light taskbars (left & right of 32x32 TextCrag)
    let sizes_and_x: [(u32, u32); 5] = [(16, 24), (24, 68), (32, 160), (48, 260), (128, 360)];
    // Neighboring full-keyline 32x32 reference app tiles beside our 32x32 icon
    for &row_cy in &[85u32, 255u32] {
        fill_rect(
            &mut sheet,
            114,
            row_cy - 16,
            32,
            32,
            [0x2B, 0x7A, 0xD4, 255],
        ); // Ref blue 32px icon
        fill_rect(
            &mut sheet,
            206,
            row_cy - 16,
            32,
            32,
            [0xD9, 0xA3, 0x43, 255],
        ); // Ref gold folder 32px icon
           // Active taskbar pill behind our 32x32 TextCrag icon
        let pill_col = if row_cy < 170 {
            [0x2D, 0x31, 0x38, 255]
        } else {
            [0xFF, 0xFF, 0xFF, 255]
        };
        fill_rect(&mut sheet, 154, row_cy - 22, 44, 44, pill_col);
        fill_rect(&mut sheet, 168, row_cy + 19, 16, 3, [0x6C, 0xB2, 0xF7, 255]);
    }

    for &(sz, x) in &sizes_and_x {
        let rgba = brand::rasterize_brand_icon_rgba(sz);
        blit_rgba(&mut sheet, x, 85 - sz / 2, sz, sz, &rgba);
        blit_rgba(&mut sheet, x, 255 - sz / 2, sz, sz, &rgba);
    }
    let sheet_img = image::RgbaImage::from_raw(sheet_w, sheet_h, sheet).expect("valid sheet");
    sheet_img
        .save(scratch_dir.join("brand_icon_taskbar_check.png"))
        .expect("save taskbar check sheet");
    assert!(scratch_dir.join("brand_icon_taskbar_check.png").is_file());
}

#[test]
fn embedded_fonts_exclude_emoji_icon_font_and_render_symbols_and_emoji() {
    let defs = theme::embedded_font_definitions();
    let names: Vec<&str> = defs.font_data.keys().map(String::as_str).collect();
    assert_eq!(
        defs.font_data.len(),
        5,
        "expected exactly 5 embedded fonts: {names:?}"
    );
    for required in [
        "ibm_plex_sans",
        "ibm_plex_sans_medium",
        "ibm_plex_mono",
        "noto_sans_symbols_2",
        "noto_emoji",
    ] {
        assert!(
            defs.font_data.contains_key(required),
            "missing required embedded font {required}"
        );
    }
    for forbidden in ["emoji-icon-font", "Ubuntu-Light", "Hack"] {
        assert!(
            !defs.font_data.contains_key(forbidden),
            "{forbidden} must not be embedded"
        );
    }

    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let _ = test_support::discard_textures(ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 200.0),
            )),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.label("probe");
            });
        },
    ));

    let required_glyphs = ['✓', '⚠', '▾', '▶', '◀', '→', '↗', '🚀', '❤', '❄', '☆', '©'];
    ctx.fonts_mut(|f| {
        for ch in required_glyphs {
            assert!(
                f.has_glyph(&egui::FontId::proportional(14.0), ch),
                "proportional font stack missing glyph U+{:04X} ({ch})",
                ch as u32
            );
            assert!(
                f.has_glyph(&egui::FontId::monospace(14.0), ch),
                "monospace font stack missing symbol/emoji glyph U+{:04X} ({ch})",
                ch as u32
            );
        }
        for ch in ['a', 'Z', '0', '{', '}', '→', '─'] {
            assert!(
                f.has_glyph(&egui::FontId::monospace(14.0), ch),
                "monospace font stack missing code glyph U+{:04X} ({ch})",
                ch as u32
            );
        }
    });

    // Also verify the pure embedded font stack (without any host OS fonts) covers symbols & emoji
    // on both Proportional and Monospace families
    let pure_ctx = theme::test_egui_ctx();
    let _ = test_support::discard_textures(pure_ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 200.0),
            )),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.label("probe");
            });
        },
    ));
    pure_ctx.fonts_mut(|f| {
        for ch in required_glyphs {
            assert!(
                f.has_glyph(&egui::FontId::proportional(14.0), ch),
                "pure embedded proportional font stack missing glyph U+{:04X} ({ch})",
                ch as u32
            );
            assert!(
                f.has_glyph(&egui::FontId::monospace(14.0), ch),
                "pure embedded monospace font stack missing glyph U+{:04X} ({ch})",
                ch as u32
            );
        }
        assert!(
            f.has_glyph(&egui::FontId::monospace(14.0), '─'),
            "pure embedded monospace font stack missing box-drawing glyph U+2500"
        );
    });

    // Software-rasterize symbols & emoji in both Proportional and Monospace to verify non-empty ink pixels
    let mut textures = std::collections::HashMap::new();
    let sample_text = "✓ ⚠ ▾ ▶ ◀ → ↗ 🚀 ❤ ❄ ☆ ©";
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 96.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(egui::Color32::BLACK))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(sample_text)
                                    .font(egui::FontId::new(22.0, family.clone()))
                                    .color(egui::Color32::WHITE),
                            );
                        });
                },
            );
            update_test_textures(&mut textures, &mut out.textures_delta);
        }
        let (_w, _h, rgba) =
            rasterize_egui_rgba(&ctx, out, &textures, (480, 96), 1.0, [0, 0, 0, 255]);
        let lit_pixels = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 32 || px[1] > 32 || px[2] > 32)
            .count();
        assert!(
            lit_pixels > 200,
            "expected visible rasterized ink for {family:?} symbols & emoji, got only {lit_pixels} lit pixels"
        );
    }
}

#[test]
fn editor_font_family_switching_and_missing_font_fallback() {
    let (default_defs, used_custom) = theme::build_app_font_definitions("");
    assert!(!used_custom);
    assert_eq!(
        default_defs
            .families
            .get(&egui::FontFamily::Monospace)
            .and_then(|v| v.first())
            .map(String::as_str),
        Some("ibm_plex_mono")
    );

    let (missing_defs, used_missing) =
        theme::build_app_font_definitions("__NonExistent_Font_XYZ__");
    assert!(!used_missing);
    let system_fonts = theme::available_system_mono_fonts();
    assert!(!system_fonts
        .iter()
        .any(|f| f.eq_ignore_ascii_case("__NonExistent_Font_XYZ__")));
    assert_eq!(
        missing_defs
            .families
            .get(&egui::FontFamily::Monospace)
            .and_then(|v| v.first())
            .map(String::as_str),
        Some("ibm_plex_mono")
    );

    if let Some(first_sys) = system_fonts.first() {
        let (custom_defs, ok) = theme::build_app_font_definitions(first_sys);
        assert!(ok, "expected system monospace font {first_sys} to load");
        let mono_chain = custom_defs
            .families
            .get(&egui::FontFamily::Monospace)
            .expect("monospace family");
        assert_eq!(mono_chain[0], "user_editor_mono");
        assert_eq!(mono_chain[1], "ibm_plex_mono");

        // Verify live switching and reverting on an egui::Context
        let ctx = theme::test_egui_ctx();
        theme::sync_app_fonts(&ctx, first_sys);
        theme::sync_app_fonts(&ctx, "");
    }
}

#[test]
fn diff_inline_highlight_aligns_horizontally_and_vertically_with_ibm_plex_mono_at_fractional_dpi() {
    use crate::widgets::editor_viewport::{
        editor_char_width, editor_line_height, editor_text_y_offset,
        paint_highlighted_line_segment, LinePaintStyle,
    };
    use crag_syntax::{HighlightSpan, TokenKind};

    let ctx = theme::test_egui_ctx();
    let ppp = 1.5_f32;
    ctx.set_pixels_per_point(ppp);

    let cfg = crag_core::AppConfig {
        theme: crag_core::ThemeKind::LimestoneLight,
        font_size: 15.0,
        line_spacing: 1.25,
        ..Default::default()
    };
    let pal = theme::ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);
    let font_id = egui::FontId::monospace(cfg.font_size);
    let line_height = editor_line_height(&cfg);
    let line = "                FontId::proportional(pal.m.font_sm),";
    let spans = [
        HighlightSpan {
            start_col: 22,
            end_col: 24,
            kind: TokenKind::Operator,
        },
        HighlightSpan {
            start_col: 24,
            end_col: 36,
            kind: TokenKind::FunctionCall,
        },
        HighlightSpan {
            start_col: 36,
            end_col: 37,
            kind: TokenKind::Punctuation,
        },
        HighlightSpan {
            start_col: 41,
            end_col: 42,
            kind: TokenKind::Field,
        },
        HighlightSpan {
            start_col: 43,
            end_col: 50,
            kind: TokenKind::Field,
        },
        HighlightSpan {
            start_col: 50,
            end_col: 52,
            kind: TokenKind::Punctuation,
        },
    ];

    let row_y = 20.0_f32;
    let x_origin_raw = 10.0_f32;
    let mut measured_char_w = 0.0_f32;
    let mut measured_run_w = 0.0_f32;
    let mut measured_x_base = 0.0_f32;
    let mut textures = std::collections::HashMap::new();
    let mut out = egui::FullOutput::default();
    let logical_size = (560u32, 64u32);

    for _ in 0..2 {
        out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(logical_size.0 as f32, logical_size.1 as f32),
                )),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(egui::Color32::WHITE))
                    .show(ui, |ui| {
                        let char_w = editor_char_width(ui, &font_id);
                        let text_y_off = editor_text_y_offset(ui, &font_id, line_height);
                        let x_base = (x_origin_raw * ppp).round() / ppp;
                        measured_char_w = char_w;
                        measured_x_base = x_base;
                        measured_run_w = ui
                            .painter()
                            .layout_no_wrap(
                                "                FontId".to_string(),
                                font_id.clone(),
                                egui::Color32::BLACK,
                            )
                            .size()
                            .x;

                        // Paint green inline diff highlight for cols 16..52 (`FontId::proportional(pal.m.font_sm),`)
                        let hl_x0 = x_base + 16.0 * char_w;
                        let hl_x1 = x_base + 52.0 * char_w;
                        ui.painter().rect_filled(
                            egui::Rect::from_min_max(
                                egui::Pos2::new(hl_x0, row_y),
                                egui::Pos2::new(hl_x1, row_y + line_height),
                            ),
                            1.0,
                            pal.diff_inline_add,
                        );

                        let style = LinePaintStyle {
                            theme: cfg.theme.resolve(None),
                            font: &font_id,
                            char_w,
                            tab_width: 4,
                            show_whitespaces: false,
                            pal: &pal,
                        };
                        paint_highlighted_line_segment(
                            ui.painter(),
                            line,
                            0,
                            &spans,
                            egui::Pos2::new(x_base, row_y + text_y_off),
                            &style,
                        );
                    });
            },
        );
        update_test_textures(&mut textures, &mut out.textures_delta);
    }

    // 1. Horizontal cell width must match epaint's exact per-glyph advance with zero cumulative drift
    //    (the galley's trailing edge adds one unrounded `advance_width` on the last glyph, <= 0.5 pt).
    assert!(
        (measured_run_w - 22.0 * measured_char_w).abs() < 0.5,
        "expected 22-char run width ({measured_run_w:.3}) to match 22 * editor_char_width ({:.3})",
        22.0 * measured_char_w
    );

    // 2. Rasterize at 1.5x DPI and verify all dark text ink stays inside the highlight box
    let (pw, ph, rgba) = rasterize_egui_rgba(
        &ctx,
        out,
        &textures,
        logical_size,
        ppp,
        [255, 255, 255, 255],
    );
    let hl_x0_px = ((measured_x_base + 16.0 * measured_char_w) * ppp).round() as usize;
    let hl_x1_px = ((measured_x_base + 52.0 * measured_char_w) * ppp).round() as usize;
    let hl_y0_px = (row_y * ppp).round() as usize;
    let hl_y1_px = ((row_y + line_height) * ppp).round() as usize;

    let mut min_x = usize::MAX;
    let mut max_x = 0usize;
    let mut min_y = usize::MAX;
    let mut max_y = 0usize;
    for y in 0..ph {
        for x in 0..pw {
            let off = (y * pw + x) * 4;
            let (r, g, b) = (rgba[off], rgba[off + 1], rgba[off + 2]);
            // Dark text pixels (distinct from white background and light green highlight)
            if r < 110 && g < 110 && b < 110 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }

    assert!(
        min_x < max_x && min_y < max_y,
        "expected rasterized glyph pixels"
    );
    assert!(
        min_x >= hl_x0_px.saturating_sub(1) && min_x <= hl_x0_px + 4,
        "leftmost glyph pixel x={min_x} misaligned with highlight left edge x={hl_x0_px}"
    );
    assert!(
        max_x >= hl_x1_px.saturating_sub(6) && max_x <= hl_x1_px + 1,
        "rightmost glyph pixel x={max_x} misaligned with highlight right edge x={hl_x1_px}"
    );
    assert!(
        min_y >= hl_y0_px && max_y <= hl_y1_px,
        "glyph vertical bounds y={min_y}..={max_y} overflow highlight box y={hl_y0_px}..={hl_y1_px}"
    );
}

#[test]
fn default_editor_font_renders_japanese_and_climbing_emoji_and_preserves_utf8_on_save() {
    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let _ = test_support::discard_textures(ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 200.0),
            )),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.label("probe");
            });
        },
    ));

    // On Windows (and any OS with installed CJK + emoji system fallback fonts), verify the
    // default Monospace & Proportional stacks resolve real glyphs rather than placeholders.
    #[cfg(target_os = "windows")]
    {
        let unicode_chars = ['日', '本', '語', '🧗'];
        ctx.fonts_mut(|f| {
            for ch in unicode_chars {
                assert!(
                    f.has_glyph(&egui::FontId::monospace(14.0), ch),
                    "default Monospace font stack missing fallback glyph U+{:04X} ({ch})",
                    ch as u32
                );
                assert!(
                    f.has_glyph(&egui::FontId::proportional(14.0), ch),
                    "default Proportional font stack missing fallback glyph U+{:04X} ({ch})",
                    ch as u32
                );
            }
        });

        let render_glyph_rgba = |text: &str| -> Vec<u8> {
            let mut textures = std::collections::HashMap::new();
            let mut out = egui::FullOutput::default();
            for _ in 0..2 {
                out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(240.0, 64.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE.fill(egui::Color32::BLACK))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(text)
                                        .font(egui::FontId::monospace(24.0))
                                        .color(egui::Color32::WHITE),
                                );
                            });
                    },
                );
                update_test_textures(&mut textures, &mut out.textures_delta);
            }
            let (_w, _h, rgba) =
                rasterize_egui_rgba(&ctx, out, &textures, (240, 64), 1.0, [0, 0, 0, 255]);
            rgba
        };

        let placeholder_rgba = render_glyph_rgba("\u{FFFD}");
        for ch in unicode_chars {
            let s = ch.to_string();
            let rgba = render_glyph_rgba(&s);
            let lit = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[0] > 32 || px[1] > 32 || px[2] > 32)
                .count();
            assert!(
                lit > 20,
                "expected visible rasterized ink for U+{:04X} ({ch}), got {lit} lit pixels",
                ch as u32
            );
            assert_ne!(
                rgba, placeholder_rgba,
                "U+{:04X} ({ch}) must not rasterize as the replacement placeholder glyph",
                ch as u32
            );
        }
    }

    // Verify UTF-8 roundtrip on disk preserves `日本語 🧗` verbatim
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("notes.txt");
    let content = "gamma alphabet Alpha ångström 日本語 🧗\n";
    std::fs::write(&p, content).unwrap();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_file_at(&p, None, None);
    let bid = app.active_buffer_id().unwrap();
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), content);
    app.execute_action(&ctx, crag_core::ActionId::Save);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), content);
}

#[test]
fn ui_medium_family_resolves_glyphs_and_rasterizes_distinct_medium_weight() {
    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let _ = test_support::discard_textures(ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(480.0, 96.0),
            )),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.label("probe");
            });
        },
    ));

    let medium_font = theme::font_ui_medium(14.0);
    let required_glyphs = ['A', 'g', '0', '✓', '⚠', '▾', '→', '🚀', '©'];
    ctx.fonts_mut(|f| {
        for ch in required_glyphs {
            assert!(
                f.has_glyph(&medium_font, ch),
                "ui_medium_family missing glyph U+{:04X} ({ch})",
                ch as u32
            );
        }
    });

    // Also verify pure embedded stack covers ui_medium_family without host OS fonts
    let pure_ctx = theme::test_egui_ctx();
    let _ = test_support::discard_textures(pure_ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(480.0, 96.0),
            )),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.label("probe");
            });
        },
    ));
    pure_ctx.fonts_mut(|f| {
        for ch in required_glyphs {
            assert!(
                f.has_glyph(&medium_font, ch),
                "pure embedded ui_medium_family missing glyph U+{:04X} ({ch})",
                ch as u32
            );
        }
    });

    // Software-rasterize identical heading text in Medium vs Regular Proportional and verify
    // visible ink AND distinct glyph strokes (proving ibm_plex_sans_medium is loaded & active).
    let sample = "Project Commit Diff ✓ →";
    let render_family = |family: egui::FontFamily| -> (usize, Vec<u8>) {
        let mut textures = std::collections::HashMap::new();
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = pure_ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420.0, 72.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(egui::Color32::BLACK))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(sample)
                                    .font(egui::FontId::new(20.0, family.clone()))
                                    .color(egui::Color32::WHITE),
                            );
                        });
                },
            );
            update_test_textures(&mut textures, &mut out.textures_delta);
        }
        let (_w, _h, rgba) =
            rasterize_egui_rgba(&pure_ctx, out, &textures, (420, 72), 1.0, [0, 0, 0, 255]);
        let lit = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 32 || px[1] > 32 || px[2] > 32)
            .count();
        (lit, rgba)
    };

    let (medium_lit, medium_rgba) = render_family(theme::ui_medium_family());
    let (regular_lit, regular_rgba) = render_family(egui::FontFamily::Proportional);
    assert!(
        medium_lit > 200,
        "expected visible rasterized ink for ui_medium_family, got {medium_lit}"
    );
    assert!(
        medium_lit > regular_lit,
        "Medium weight ({medium_lit} lit px) should carry slightly more ink than Regular ({regular_lit} lit px)"
    );
    assert_ne!(
        medium_rgba, regular_rgba,
        "ui_medium_family must rasterize ibm_plex_sans_medium rather than falling back identically to Regular"
    );
}
