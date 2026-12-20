use super::*;
use crate::popups::settings_dialog::SettingsSection;

#[test]
fn dialogs_fit_screen_and_never_change_size_on_mouse_move() {
    for &(vp_w, vp_h) in &[(1400.0_f32, 900.0_f32), (920.0_f32, 580.0_f32)] {
        let ctx = egui::Context::default();
        init_app_context(&ctx);
        let mut app = TextCragApp::new(None, None, None, true);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(vp_w, vp_h));
        let base_input = egui::RawInput {
            screen_rect: Some(screen),
            focused: true,
            ..Default::default()
        };

        // 1. SettingsDialog: 25 mouse-move frames cycling through every section
        app.modals.settings_dialog.open = true;
        let sections = [
            SettingsSection::SystemSettings,
            SettingsSection::Appearance,
            SettingsSection::EditorGeneral,
            SettingsSection::EditorTabs,
            SettingsSection::EditorFont,
            SettingsSection::Keymap,
        ];
        let mut settings_base: Option<egui::Rect> = None;
        for frame in 0..25usize {
            app.modals.settings_dialog.section = sections[frame % sections.len()];
            let mut inp = base_input.clone();
            inp.events.push(egui::Event::PointerMoved(egui::pos2(
                (120.0 + (frame as f32) * 31.0).min(vp_w - 20.0),
                (100.0 + (frame as f32) * 19.0).min(vp_h - 20.0),
            )));
            let _ = test_support::discard_textures(ctx.run_ui(inp, |ui| app.render_frame(ui)));
            let rect = app
                .modals
                .settings_dialog
                .last_window_rect
                .expect("SettingsDialog rect missing");
            assert!(
                screen.contains_rect(rect.shrink(1.0)),
                "Viewport {:?}: Settings rect {:?} overflowed screen",
                (vp_w, vp_h),
                rect
            );
            if frame >= 2 {
                if let Some(b) = settings_base {
                    assert!(
                        (rect.width() - b.width()).abs() < 0.5
                            && (rect.height() - b.height()).abs() < 0.5,
                        "Viewport {:?} frame {}: Settings drifted from {:?} to {:?}",
                        (vp_w, vp_h),
                        frame,
                        b.size(),
                        rect.size()
                    );
                } else {
                    settings_base = Some(rect);
                }
            }
        }
        app.modals.settings_dialog.open = false;

        // 2. FindInFilesDialog: 10 mouse-move frames
        app.modals.find_in_files.open = true;
        let mut fif_base: Option<egui::Rect> = None;
        for frame in 0..10usize {
            let mut inp = base_input.clone();
            inp.events.push(egui::Event::PointerMoved(egui::pos2(
                180.0 + (frame as f32) * 35.0,
                160.0 + (frame as f32) * 18.0,
            )));
            let _ = test_support::discard_textures(ctx.run_ui(inp, |ui| app.render_frame(ui)));
            let rect = app
                .modals
                .find_in_files
                .last_window_rect
                .expect("FindInFilesDialog rect missing");
            assert!(
                screen.contains_rect(rect.shrink(1.0)),
                "Viewport {:?}: FindInFiles rect {:?} overflowed screen",
                (vp_w, vp_h),
                rect
            );
            if frame >= 2 {
                if let Some(b) = fif_base {
                    assert!(
                        (rect.width() - b.width()).abs() < 0.5
                            && (rect.height() - b.height()).abs() < 0.5,
                        "Viewport {:?} frame {}: FindInFiles drifted from {:?} to {:?}",
                        (vp_w, vp_h),
                        frame,
                        b.size(),
                        rect.size()
                    );
                } else {
                    fif_base = Some(rect);
                }
            }
        }
        app.modals.find_in_files.open = false;
    }
}

#[test]
fn cross_monitor_dpi_transition_preserves_panels_and_dialogs() {
    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut app = TextCragApp::new(None, None, None, true);
    app.panels.open_left_tw = Some(widgets::stripe::ToolWindowId::Project);
    app.panels.open_bottom_tw = Some(widgets::stripe::ToolWindowId::GitLog);
    app.panels.left_panel_width = 280.0;
    app.panels.bottom_panel_height = 240.0;
    app.modals.settings_dialog.open = true;

    let make_input = |w: f32, h: f32, ppp: f32, shift: bool| {
        let mut inp = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w, h),
            )),
            focused: true,
            events: vec![egui::Event::ModifiersChanged(egui::Modifiers {
                shift,
                ..Default::default()
            })],
            ..Default::default()
        };
        inp.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        inp
    };

    // 1. Settled on 4K monitor (225% DPI, 1380x800 logical)
    for _ in 0..3 {
        let _ = test_support::discard_textures(ctx.run_ui(
            make_input(1380.0, 800.0, 2.25, false),
            |ui| {
                app.render_frame(ui);
            },
        ));
    }

    // 2. Desynced drag frame onto 1080p monitor (ppp drops 2.25 -> 1.0 before WM_SIZE shrinks physical size)
    //    plus Shift tap (simulating Win+Shift+Left/Right)
    let _ =
        test_support::discard_textures(ctx.run_ui(make_input(3105.0, 1800.0, 1.0, true), |ui| {
            app.render_frame(ui);
        }));
    let _ =
        test_support::discard_textures(ctx.run_ui(make_input(1380.0, 800.0, 1.0, false), |ui| {
            app.render_frame(ui);
        }));
    // Settle on 1080p monitor
    for _ in 0..4 {
        let _ = test_support::discard_textures(ctx.run_ui(
            make_input(1380.0, 800.0, 1.0, false),
            |ui| {
                app.render_frame(ui);
            },
        ));
    }

    // 3. Reverse desynced drag frame back onto 4K monitor (ppp jumps 1.0 -> 2.25 before WM_SIZE grows -> 613x355 collapse!)
    let _ =
        test_support::discard_textures(ctx.run_ui(make_input(613.0, 355.0, 2.25, true), |ui| {
            app.render_frame(ui);
        }));
    let _ =
        test_support::discard_textures(ctx.run_ui(make_input(613.0, 355.0, 2.25, false), |ui| {
            app.render_frame(ui);
        }));
    // Settle back on 4K monitor (1380x800 logical)
    for _ in 0..6 {
        let _ = test_support::discard_textures(ctx.run_ui(
            make_input(1380.0, 800.0, 2.25, false),
            |ui| {
                app.render_frame(ui);
            },
        ));
    }

    assert!(
        (app.panels.left_panel_width - 280.0).abs() < 2.0,
        "Left panel width crushed across DPI transition: {}",
        app.panels.left_panel_width
    );
    assert!(
        (app.panels.bottom_panel_height - 240.0).abs() < 2.0,
        "Bottom panel height crushed across DPI transition: {}",
        app.panels.bottom_panel_height
    );

    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1380.0, 800.0));
    let srect = app
        .modals
        .settings_dialog
        .last_window_rect
        .expect("Settings dialog rect should be present");
    assert!(
        screen.contains_rect(srect.shrink(1.0)),
        "Settings dialog {srect:?} overflowed screen {screen:?}"
    );
    assert!(
        srect.width() >= 700.0,
        "Settings dialog remained crushed after DPI transition: {srect:?}"
    );
    assert!(
        !app.modals.search_all.open,
        "Shift transitions during cross-monitor move should not open Search All"
    );
}

#[test]
fn native_window_theme_syncs_with_app_theme() {
    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut cfg = crag_core::AppConfig::default();

    let cases = [
        (crag_core::ThemeKind::GraphiteSlate, egui::SystemTheme::Dark),
        (
            crag_core::ThemeKind::LimestoneLight,
            egui::SystemTheme::Light,
        ),
        (
            crag_core::ThemeKind::BasaltMonolith,
            egui::SystemTheme::Dark,
        ),
        (crag_core::ThemeKind::HighContrast, egui::SystemTheme::Dark),
        (
            crag_core::ThemeKind::LimestoneLight,
            egui::SystemTheme::Light,
        ),
    ];

    for (theme_kind, expected_sys) in cases {
        cfg.theme = theme_kind;
        let out = test_support::discard_textures(ctx.run_pass(egui::RawInput::default(), |ctx| {
            let _ = theme::apply_app_theme(ctx, &cfg, None);
        }));
        let cmds = &out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .expect("root viewport output")
            .commands;
        assert!(
            cmds.contains(&egui::ViewportCommand::SetTheme(expected_sys)),
            "Expected SetTheme({expected_sys:?}) for {theme_kind:?}, got {cmds:?}"
        );
    }
}

#[test]
fn dpi_scale_change_does_not_reemit_native_set_theme() {
    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut cfg = crag_core::AppConfig {
        theme: crag_core::ThemeKind::BasaltMonolith,
        ..Default::default()
    };

    let make_ppp_input = |ppp: f32| {
        let mut inp = egui::RawInput::default();
        inp.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        inp
    };

    // Initial frame syncs native theme once.
    let init_out = test_support::discard_textures(ctx.run_pass(make_ppp_input(1.0), |ctx| {
        let _ = theme::apply_app_theme(ctx, &cfg, None);
    }));
    let init_cmds = &init_out
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("root viewport output")
        .commands;
    assert!(init_cmds.contains(&egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark)));

    // Cross-monitor DPI scale changes must not re-emit `ViewportCommand::SetTheme`.
    for ppp in [1.5, 2.25, 1.0] {
        let out = test_support::discard_textures(ctx.run_pass(make_ppp_input(ppp), |ctx| {
            let _ = theme::apply_app_theme(ctx, &cfg, None);
        }));
        let cmds = &out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .expect("root viewport output")
            .commands;
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::SetTheme(_))),
            "DPI change to {ppp} should not re-emit SetTheme, got {cmds:?}"
        );
    }

    // Actual theme change still emits `ViewportCommand::SetTheme`.
    cfg.theme = crag_core::ThemeKind::LimestoneLight;
    let changed_out = test_support::discard_textures(ctx.run_pass(make_ppp_input(1.0), |ctx| {
        let _ = theme::apply_app_theme(ctx, &cfg, None);
    }));
    let changed_cmds = &changed_out
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("root viewport output")
        .commands;
    assert!(changed_cmds.contains(&egui::ViewportCommand::SetTheme(egui::SystemTheme::Light)));
}

#[test]
fn startup_theme_ignores_mismatched_os_system_theme_on_first_frame() {
    let make_input = |ppp: f32, sys_theme: Option<egui::Theme>| {
        let mut inp = egui::RawInput {
            system_theme: sys_theme,
            ..Default::default()
        };
        inp.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        inp
    };

    // 1. Dark app theme (BasaltMonolith) pre-applied before Frame 1, OS reports Light on Frame 1
    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let cfg = crag_core::AppConfig {
        theme: crag_core::ThemeKind::BasaltMonolith,
        ..Default::default()
    };
    let pal = theme::apply_app_theme(&ctx, &cfg, None);

    let _ = test_support::discard_textures(ctx.run_pass(
        make_input(1.5, Some(egui::Theme::Light)),
        |ctx| {
            let _ = theme::apply_app_theme(ctx, &cfg, None);
        },
    ));
    assert_eq!(
        ctx.options(|o| o.theme_preference),
        egui::ThemePreference::Dark
    );
    let style = ctx.global_style();
    assert!(style.visuals.dark_mode);
    assert_eq!(
        style.visuals.widgets.noninteractive.bg_stroke.color,
        pal.border_hairline
    );
    assert_eq!(style.visuals.window_fill, pal.popup_bg);

    // Subsequent OS system_theme + DPI transitions must keep our palette and emit zero SetTheme cmds
    for (ppp, sys) in [
        (1.5, Some(egui::Theme::Light)),
        (2.25, Some(egui::Theme::Dark)),
        (1.0, Some(egui::Theme::Light)),
    ] {
        let out = test_support::discard_textures(ctx.run_pass(make_input(ppp, sys), |ctx| {
            let _ = theme::apply_app_theme(ctx, &cfg, None);
        }));
        let cmds = &out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .expect("root viewport output")
            .commands;
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::SetTheme(_))),
            "System theme/DPI change ({ppp}, {sys:?}) should not emit SetTheme, got {cmds:?}"
        );
        assert_eq!(
            ctx.global_style()
                .visuals
                .widgets
                .noninteractive
                .bg_stroke
                .color,
            pal.border_hairline
        );
    }

    // 2. Inverse: Light app theme (LimestoneLight) pre-applied before Frame 1, OS reports Dark
    let light_ctx = egui::Context::default();
    init_app_context(&light_ctx);
    let light_cfg = crag_core::AppConfig {
        theme: crag_core::ThemeKind::LimestoneLight,
        ..Default::default()
    };
    let light_pal = theme::apply_app_theme(&light_ctx, &light_cfg, None);

    let _ = test_support::discard_textures(light_ctx.run_pass(
        make_input(1.5, Some(egui::Theme::Dark)),
        |ctx| {
            let _ = theme::apply_app_theme(ctx, &light_cfg, None);
        },
    ));
    assert_eq!(
        light_ctx.options(|o| o.theme_preference),
        egui::ThemePreference::Light
    );
    let light_style = light_ctx.global_style();
    assert!(!light_style.visuals.dark_mode);
    assert_eq!(
        light_style.visuals.widgets.noninteractive.bg_stroke.color,
        light_pal.border_hairline
    );
}

#[test]
fn about_dialog_fits_screen() {
    for &(vp_w, vp_h) in &[(1280.0_f32, 760.0_f32), (820.0_f32, 540.0_f32)] {
        let ctx = egui::Context::default();
        init_app_context(&ctx);
        let mut app = TextCragApp::new(None, None, None, true);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(vp_w, vp_h));
        let base_input = egui::RawInput {
            screen_rect: Some(screen),
            focused: true,
            ..Default::default()
        };

        app.modals.about_dialog.open = true;
        let mut out_shapes = 0usize;
        for _ in 0..3 {
            let out = test_support::discard_textures(
                ctx.run_ui(base_input.clone(), |ui| app.render_frame(ui)),
            );
            out_shapes = out.shapes.len();
        }
        assert!(out_shapes > 10, "Expected AboutDialog shapes");
        let rect = app
            .modals
            .about_dialog
            .last_window_rect
            .expect("AboutDialog window rect should be recorded");
        assert!(
            screen.contains_rect(rect.shrink(1.0)),
            "Viewport {:?}: AboutDialog {:?} overflowed screen {:?}",
            (vp_w, vp_h),
            rect,
            screen
        );
    }
}

#[test]
fn checkboxes_and_radios_never_clip_on_hover() {
    fn collect_rect_shapes(
        shape: &egui::Shape,
        clip: egui::Rect,
        out: &mut Vec<(egui::epaint::RectShape, egui::Rect)>,
    ) {
        match shape {
            egui::Shape::Rect(rs) => out.push((rs.clone(), clip)),
            egui::Shape::Vec(v) => {
                for s in v {
                    collect_rect_shapes(s, clip, out);
                }
            }
            _ => {}
        }
    }

    fn collect_circle_shapes(
        shape: &egui::Shape,
        clip: egui::Rect,
        out: &mut Vec<(egui::epaint::CircleShape, egui::Rect)>,
    ) {
        match shape {
            egui::Shape::Circle(cs) => out.push((*cs, clip)),
            egui::Shape::Vec(v) => {
                for s in v {
                    collect_circle_shapes(s, clip, out);
                }
            }
            _ => {}
        }
    }

    for theme in [
        crag_core::ThemeKind::LimestoneLight,
        crag_core::ThemeKind::BasaltMonolith,
    ] {
        let ctx = egui::Context::default();
        init_app_context(&ctx);
        let mut app = TextCragApp::new(None, None, None, true);
        app.cfg.theme = theme;
        let pal = theme::ThemePalette::for_theme(theme, app.cfg.ui_font_size);

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0));
        let make_inp = |t: f64, pointer: Option<egui::Pos2>| {
            let mut inp = egui::RawInput {
                screen_rect: Some(screen),
                focused: true,
                time: Some(t),
                ..Default::default()
            };
            inp.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(2.0);
            if let Some(p) = pointer {
                inp.events.push(egui::Event::PointerMoved(p));
            }
            inp
        };

        // 1. SettingsDialog (Appearance section) — hover checkbox & verify zero clipping
        app.modals.settings_dialog.open = true;
        app.modals.settings_dialog.section = SettingsSection::Appearance;
        let mut t = 0.0_f64;
        let mut warmup_out = None;
        for _ in 0..3 {
            t += 0.1;
            warmup_out = Some(test_support::discard_textures(
                ctx.run_ui(make_inp(t, None), |ui| app.render_frame(ui)),
            ));
        }
        let mut rects = Vec::new();
        for cs in &warmup_out.unwrap().shapes {
            collect_rect_shapes(&cs.shape, cs.clip_rect, &mut rects);
        }
        let mut cbs: Vec<egui::Rect> = rects
            .iter()
            .filter_map(|(rs, _)| {
                let r = rs.rect;
                if r.min.x > 350.0
                    && r.width() >= 10.0
                    && r.width() <= 24.0
                    && (r.width() - r.height()).abs() < 1.0
                {
                    Some(r)
                } else {
                    None
                }
            })
            .collect();
        cbs.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
        assert!(
            cbs.len() >= 5,
            "Expected Appearance checkboxes to be rendered, found {}",
            cbs.len()
        );

        let target_cb = cbs[cbs.len() - 2];
        let mut hover_out = None;
        for _ in 0..3 {
            t += 0.1;
            hover_out = Some(test_support::discard_textures(ctx.run_ui(
                make_inp(t, Some(target_cb.center())),
                |ui| {
                    app.render_frame(ui);
                },
            )));
        }
        let mut hover_rects = Vec::new();
        for cs in &hover_out.unwrap().shapes {
            collect_rect_shapes(&cs.shape, cs.clip_rect, &mut hover_rects);
        }
        let mut saw_hovered_cb = false;
        for (rs, clip) in &hover_rects {
            let r = rs.rect;
            if r.min.x > 350.0
                && r.width() >= 10.0
                && r.width() <= 24.0
                && (r.width() - r.height()).abs() < 1.0
            {
                let vb = rs.visual_bounding_rect();
                assert!(
                    clip.contains_rect(vb),
                    "Theme {theme:?}: Settings checkbox visual bounds {vb:?} clipped by {clip:?}"
                );
                assert!(
                    vb.min.x >= clip.min.x + 1.0,
                    "Theme {theme:?}: Settings checkbox left edge {vb:?} too close to clip {clip:?}"
                );
                if rs.stroke.color == pal.tab_underline {
                    saw_hovered_cb = true;
                }
            }
        }
        assert!(
            saw_hovered_cb,
            "Theme {theme:?}: expected hovered checkbox with tab_underline stroke"
        );
        app.modals.settings_dialog.open = false;

        // 2. FindInFilesDialog (Directory scope -> Recursively checkbox)
        app.modals.find_in_files.open = true;
        app.modals.find_in_files.scope_tab =
            popups::find_in_files_dialog::FindInFilesScopeTab::Directory;
        let mut fif_out = None;
        for _ in 0..3 {
            t += 0.1;
            fif_out = Some(test_support::discard_textures(
                ctx.run_ui(make_inp(t, None), |ui| app.render_frame(ui)),
            ));
        }
        let mut fif_rects = Vec::new();
        for cs in &fif_out.unwrap().shapes {
            collect_rect_shapes(&cs.shape, cs.clip_rect, &mut fif_rects);
        }
        if let Some((cb_rs, _)) = fif_rects.iter().find(|(rs, _)| {
            let r = rs.rect;
            r.min.x > 300.0
                && r.width() >= 10.0
                && r.width() <= 24.0
                && (r.width() - r.height()).abs() < 1.0
        }) {
            let center = cb_rs.rect.center();
            let mut fif_hover = None;
            for _ in 0..3 {
                t += 0.1;
                fif_hover = Some(test_support::discard_textures(
                    ctx.run_ui(make_inp(t, Some(center)), |ui| app.render_frame(ui)),
                ));
            }
            let mut h_rects = Vec::new();
            for cs in &fif_hover.unwrap().shapes {
                collect_rect_shapes(&cs.shape, cs.clip_rect, &mut h_rects);
            }
            for (rs, clip) in &h_rects {
                let r = rs.rect;
                if r.min.x > 300.0
                    && r.width() >= 10.0
                    && r.width() <= 24.0
                    && (r.width() - r.height()).abs() < 1.0
                {
                    let vb = rs.visual_bounding_rect();
                    assert!(
                        clip.contains_rect(vb),
                        "Theme {theme:?}: FindInFiles checkbox {vb:?} clipped by {clip:?}"
                    );
                }
            }
        }
        app.modals.find_in_files.open = false;

        // 3. UpdateProjectDialog (radio_value circles)
        app.modals.update_dialog.open = true;
        let mut upd_out = None;
        for _ in 0..3 {
            t += 0.1;
            upd_out = Some(test_support::discard_textures(
                ctx.run_ui(make_inp(t, None), |ui| app.render_frame(ui)),
            ));
        }
        let mut circles = Vec::new();
        for cs in &upd_out.unwrap().shapes {
            collect_circle_shapes(&cs.shape, cs.clip_rect, &mut circles);
        }
        let radio_center = circles
            .iter()
            .find(|(c, _)| c.radius >= 5.0 && c.radius <= 12.0 && c.center.x > 300.0)
            .map(|(c, _)| c.center)
            .expect("Expected radio circle in UpdateProjectDialog");
        let mut upd_hover = None;
        for _ in 0..3 {
            t += 0.1;
            upd_hover = Some(test_support::discard_textures(
                ctx.run_ui(make_inp(t, Some(radio_center)), |ui| app.render_frame(ui)),
            ));
        }
        let mut h_circles = Vec::new();
        for cs in &upd_hover.unwrap().shapes {
            collect_circle_shapes(&cs.shape, cs.clip_rect, &mut h_circles);
        }
        for (c, clip) in &h_circles {
            if c.radius >= 5.0 && c.radius <= 12.0 && c.center.x > 300.0 {
                let vb = c.visual_bounding_rect();
                assert!(
                    clip.contains_rect(vb),
                    "Theme {theme:?}: Radio button {vb:?} clipped by {clip:?}"
                );
            }
        }
        app.modals.update_dialog.open = false;
    }
}

#[test]
fn auto_theme_resolves_live_switches_and_updates_markdown_cache_and_clear_color() {
    use crag_core::{ResolvedTheme, SystemColorScheme, ThemeKind};
    use eframe::App as _;

    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut app = TextCragApp::new(None, None, None, true);
    assert_eq!(app.cfg.theme, ThemeKind::Auto);
    let md_bid = app
        .workspace
        .vfs
        .new_untitled("README.md", "# Title\n\nBody\n");
    app.open_buffer_in_active_group(md_bid);
    let md_tab = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
        .expect("markdown tab");
    md_tab
        .view
        .markdown_view
        .set_mode(widgets::markdown_preview::MarkdownViewMode::Preview);

    let run_one = |app: &mut TextCragApp| {
        let inp = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 700.0),
            )),
            ..Default::default()
        };
        test_support::discard_textures(ctx.run_ui(inp, |ui| app.render_frame(ui)))
    };

    // 1. Auto + None falls back to Dark (BasaltMonolith)
    app.set_system_color_scheme(None);
    let out_none = run_one(&mut app);
    assert_eq!(app.resolved_theme(), ResolvedTheme::BasaltMonolith);
    assert!(ctx.global_style().visuals.dark_mode);
    let dark_clear = app.clear_color(&ctx.global_style().visuals);
    let basalt_bg =
        theme::ThemePalette::for_resolved(ResolvedTheme::BasaltMonolith, app.cfg.ui_font_size)
            .chrome_bg
            .to_normalized_gamma_f32();
    assert_eq!(dark_clear, [basalt_bg[0], basalt_bg[1], basalt_bg[2], 1.0]);
    let cmds_none = &out_none
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("root vp")
        .commands;
    assert!(cmds_none.contains(&egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark)));

    // 2. Auto + live switch Dark -> Light updates visuals, SetTheme, clear_color, and Markdown cache
    app.set_system_color_scheme(Some(SystemColorScheme::Light));
    let out_light = run_one(&mut app);
    assert_eq!(app.resolved_theme(), ResolvedTheme::LimestoneLight);
    assert!(!ctx.global_style().visuals.dark_mode);
    let light_clear = app.clear_color(&ctx.global_style().visuals);
    let limestone_bg =
        theme::ThemePalette::for_resolved(ResolvedTheme::LimestoneLight, app.cfg.ui_font_size)
            .chrome_bg
            .to_normalized_gamma_f32();
    assert_eq!(
        light_clear,
        [limestone_bg[0], limestone_bg[1], limestone_bg[2], 1.0]
    );
    let cmds_light = &out_light
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("root vp")
        .commands;
    assert!(cmds_light.contains(&egui::ViewportCommand::SetTheme(egui::SystemTheme::Light)));
    let md_cached_theme = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| t.view.markdown_view.cached_layout_theme);
    assert_eq!(md_cached_theme, Some(ResolvedTheme::LimestoneLight));

    // 3. Auto + live switch Light -> Dark switches back
    app.set_system_color_scheme(Some(SystemColorScheme::Dark));
    let out_dark = run_one(&mut app);
    assert_eq!(app.resolved_theme(), ResolvedTheme::BasaltMonolith);
    assert!(ctx.global_style().visuals.dark_mode);
    let cmds_dark = &out_dark
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("root vp")
        .commands;
    assert!(cmds_dark.contains(&egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark)));
    let md_cached_dark = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| t.view.markdown_view.cached_layout_theme);
    assert_eq!(md_cached_dark, Some(ResolvedTheme::BasaltMonolith));
}

#[test]
fn explicit_themes_ignore_live_system_color_scheme_changes() {
    use crag_core::{ResolvedTheme, SystemColorScheme, ThemeKind};

    for (theme_kind, expected_resolved, expected_sys) in [
        (
            ThemeKind::BasaltMonolith,
            ResolvedTheme::BasaltMonolith,
            egui::SystemTheme::Dark,
        ),
        (
            ThemeKind::GraphiteSlate,
            ResolvedTheme::GraphiteSlate,
            egui::SystemTheme::Dark,
        ),
        (
            ThemeKind::LimestoneLight,
            ResolvedTheme::LimestoneLight,
            egui::SystemTheme::Light,
        ),
        (
            ThemeKind::HighContrast,
            ResolvedTheme::HighContrast,
            egui::SystemTheme::Dark,
        ),
    ] {
        let ctx = egui::Context::default();
        init_app_context(&ctx);
        let cfg = crag_core::AppConfig {
            theme: theme_kind,
            ..Default::default()
        };
        let init_out =
            test_support::discard_textures(ctx.run_pass(egui::RawInput::default(), |c| {
                let _ = theme::apply_app_theme(c, &cfg, Some(SystemColorScheme::Dark));
            }));
        let init_cmds = &init_out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .expect("root vp")
            .commands;
        assert!(init_cmds.contains(&egui::ViewportCommand::SetTheme(expected_sys)));
        assert_eq!(
            cfg.theme.resolve(Some(SystemColorScheme::Dark)),
            expected_resolved
        );

        for sys in [
            Some(SystemColorScheme::Light),
            Some(SystemColorScheme::Dark),
            None,
        ] {
            let out =
                test_support::discard_textures(ctx.run_pass(egui::RawInput::default(), |c| {
                    let pal = theme::apply_app_theme(c, &cfg, sys);
                    assert_eq!(pal.resolved_theme, expected_resolved);
                }));
            let cmds = &out
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .expect("root vp")
                .commands;
            assert!(
                !cmds
                    .iter()
                    .any(|c| matches!(c, egui::ViewportCommand::SetTheme(_))),
                "Explicit {theme_kind:?} must not re-emit SetTheme on OS switch to {sys:?}, got {cmds:?}"
            );
        }
    }
}

#[test]
fn live_watcher_update_switches_auto_theme_in_poll_background_workers() {
    use crag_core::{ResolvedTheme, SystemColorScheme, ThemeKind};

    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut app = TextCragApp::new(None, None, None, true);
    app.cfg.theme = ThemeKind::Auto;
    let (tx, rx) = crossbeam_channel::unbounded();
    app.runtime.system_theme_watcher = Some(system_theme::SystemThemeWatcher::from_receiver(rx));

    tx.send(Some(SystemColorScheme::Dark)).unwrap();
    tx.send(Some(SystemColorScheme::Light)).unwrap();

    let inp = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    let out = test_support::discard_textures(ctx.run_ui(inp, |ui| app.render_frame(ui)));
    assert_eq!(
        app.runtime.system_color_scheme,
        Some(SystemColorScheme::Light)
    );
    assert_eq!(app.resolved_theme(), ResolvedTheme::LimestoneLight);
    assert!(!ctx.global_style().visuals.dark_mode);
    let cmds = &out
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("root vp")
        .commands;
    assert!(cmds.contains(&egui::ViewportCommand::SetTheme(egui::SystemTheme::Light)));
}
