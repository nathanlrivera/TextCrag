use super::*;
use crate::test_support::find_text_rect;
use egui::{Event, PointerButton, RawInput};

fn find_toolbar_sep_xs(out: &egui::FullOutput, border_dark: Color32) -> Vec<f32> {
    fn walk(shape: &egui::Shape, border_dark: Color32, xs: &mut Vec<f32>) {
        match shape {
            egui::Shape::LineSegment { points, stroke } => {
                if stroke.color == border_dark
                    && (points[0].x - points[1].x).abs() < 0.5
                    && (points[1].y - points[0].y).abs() >= 10.0
                    && points[0].y < 36.0
                    && points[1].y < 36.0
                {
                    xs.push(points[0].x);
                }
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    walk(s, border_dark, xs);
                }
            }
            _ => {}
        }
    }
    let mut xs = Vec::new();
    for cs in &out.shapes {
        walk(&cs.shape, border_dark, &mut xs);
    }
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < 1.0);
    xs
}

fn sync_button_centers(out: &egui::FullOutput, border_dark: Color32, y: f32) -> (Pos2, Pos2, Pos2) {
    let seps = find_toolbar_sep_xs(out, border_dark);
    assert!(
        seps.len() >= 3,
        "Expected at least 3 toolbar separators (SelectAll | Refresh | Fetch Pull Push | Diff), got {seps:?}"
    );
    let left = seps[1];
    let right = seps[2];
    let span = right - left;
    assert!(span > 40.0, "Unexpectedly narrow sync group span: {span}");
    (
        Pos2::new(left + span / 6.0, y),
        Pos2::new(left + span * 0.5, y),
        Pos2::new(left + span * 5.0 / 6.0, y),
    )
}

#[test]
fn commit_pane_sync_toolbar_tooltips_dispatch_and_disabled_states() {
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let mut overrides = HashMap::new();
    overrides.insert("GitFetch".into(), "Ctrl+Alt+F".into());
    overrides.insert("GitPull".into(), "Ctrl+Alt+L".into());
    overrides.insert("GitPush".into(), "Ctrl+Alt+P".into());
    let km = KeymapRegistry::from_preset(KeymapPreset::Standard, &overrides);

    let fetch_sc = km.shortcut_label(ActionId::GitFetch);
    let pull_sc = km.shortcut_label(ActionId::GitPull);
    let push_sc = km.shortcut_label(ActionId::GitPush);
    assert!(!fetch_sc.is_empty() && !pull_sc.is_empty() && !push_sc.is_empty());

    let run = |ctx: &egui::Context,
               st: &mut CommitPaneState,
               width: f32,
               modal_open: bool,
               git_active: bool,
               in_flight: bool,
               events: Vec<Event>|
     -> (egui::FullOutput, CommitPaneOutcome) {
        let mut outcome = CommitPaneOutcome::default();
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 600.0))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        outcome = st.show(
                            ui,
                            &CommitPaneContext {
                                focused: true,
                                modal_open,
                                git_active,
                                git_network_in_flight: in_flight,
                                git_busy_note: None,
                                group_by_directory: false,
                                git_workdir: None,
                                keymap: &km,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        (out, outcome)
    };

    for (width, toolbar_y, expect_labels) in [
        (500.0, 20.0, true),
        (280.0, 18.0, true),
        (160.0, 18.0, false),
    ] {
        let ctx = crate::theme::test_egui_ctx();
        let mut st = pane_with(|m| {
            m.sync_files(sample_entries());
            m.selected_rel = Some("src/app.rs".into());
        });

        let (out0, _) = run(&ctx, &mut st, width, false, true, false, vec![]);
        assert_eq!(
            find_text_pos_exact(&out0.shapes, "Select All").is_some(),
            expect_labels,
            "width={width}: Select All label visibility mismatch"
        );
        assert_eq!(
            find_text_pos_exact(&out0.shapes, "Refresh").is_some(),
            expect_labels,
            "width={width}: Refresh label visibility mismatch"
        );
        assert_eq!(
            find_text_pos_exact(&out0.shapes, "Diff").is_some(),
            expect_labels,
            "width={width}: Diff label visibility mismatch"
        );

        let (fetch_pos, pull_pos, push_pos) =
            sync_button_centers(&out0, pal.border_dark, toolbar_y);
        assert!(
            push_pos.x < width,
            "width={width}: Push button must sit inside panel width"
        );

        // Hover checks shortcut-aware tooltips on 280px and 500px (fresh hover timing per button).
        if width >= 280.0 {
            let mut time = 1.0_f64;
            for (pos, expected) in [
                (fetch_pos, format!("Fetch ({fetch_sc})")),
                (pull_pos, format!("Pull... ({pull_sc})")),
                (push_pos, format!("Push... ({push_sc})")),
            ] {
                let mut out_h = None;
                for ev in [
                    vec![Event::PointerMoved(Pos2::new(1.0, 500.0))],
                    vec![Event::PointerMoved(pos)],
                    vec![],
                    vec![],
                ] {
                    time += 1.0;
                    let mut raw = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 600.0))),
                        focused: true,
                        time: Some(time),
                        events: ev,
                        ..Default::default()
                    };
                    raw.predicted_dt = 0.0;
                    out_h = Some(crate::test_support::discard_textures(ctx.run_ui(
                        raw,
                        |ui| {
                            egui::CentralPanel::default()
                                .frame(egui::Frame::NONE)
                                .show(ui, |ui| {
                                    let _ = st.show(
                                        ui,
                                        &CommitPaneContext {
                                            focused: true,
                                            modal_open: false,
                                            git_active: true,
                                            git_network_in_flight: false,
                                            git_busy_note: None,
                                            group_by_directory: false,
                                            git_workdir: None,
                                            keymap: &km,
                                            pal: &pal,
                                        },
                                    );
                                });
                        },
                    )));
                }
                let out_h = out_h.unwrap();
                assert!(
                    find_text_rect(&out_h, &expected).is_some(),
                    "width={width}: expected tooltip '{expected}'"
                );
            }
        }

        // Enabled clicks dispatch respective actions.
        let (_, f_act) = run(
            &ctx,
            &mut st,
            width,
            false,
            true,
            false,
            click_at(fetch_pos, PointerButton::Primary),
        );
        assert!(f_act.fetch_requested && !f_act.pull_requested && !f_act.push_requested);
        let (_, l_act) = run(
            &ctx,
            &mut st,
            width,
            false,
            true,
            false,
            click_at(pull_pos, PointerButton::Primary),
        );
        assert!(l_act.pull_requested && !l_act.fetch_requested && !l_act.push_requested);
        let (_, p_act) = run(
            &ctx,
            &mut st,
            width,
            false,
            true,
            false,
            click_at(push_pos, PointerButton::Primary),
        );
        assert!(p_act.push_requested && !p_act.fetch_requested && !p_act.pull_requested);

        // Disabled under modal_open, git_network_in_flight, or !git_active.
        for (modal_open, git_active, in_flight, label) in [
            (true, true, false, "modal_open"),
            (false, true, true, "git_network_in_flight"),
            (false, false, false, "!git_active"),
        ] {
            for pos in [fetch_pos, pull_pos, push_pos] {
                let (_, act) = run(
                    &ctx,
                    &mut st,
                    width,
                    modal_open,
                    git_active,
                    in_flight,
                    click_at(pos, PointerButton::Primary),
                );
                assert!(
                    !act.fetch_requested && !act.pull_requested && !act.push_requested,
                    "width={width}, {label}: sync button click must be suppressed"
                );
            }
        }
    }
}

#[test]
fn commit_toolbar_pure_density_full_width_separator_busy_tooltip_dpi_focus_and_remap() {
    use super::super::model::{
        pick_commit_toolbar_density, CommitToolbarDensityKind, CommitToolbarLabelWidths,
        CommitToolbarScaleInput,
    };

    // 1. Pure density picker unit test (no egui::Context).
    let inp = CommitToolbarScaleInput {
        scale: 1.0,
        icon_sz: 15.0,
        row_h: 28.0,
        font_sm: 12.5,
    };
    let spacious_lbl = CommitToolbarLabelWidths {
        select_all: 56.0,
        refresh: 43.0,
        diff: 21.0,
    };
    let cozy_lbl = CommitToolbarLabelWidths {
        select_all: 50.0,
        refresh: 38.0,
        diff: 19.0,
    };
    assert_eq!(
        pick_commit_toolbar_density(420.0, true, inp, spacious_lbl, cozy_lbl).kind,
        CommitToolbarDensityKind::Spacious
    );
    assert_eq!(
        pick_commit_toolbar_density(280.0, true, inp, spacious_lbl, cozy_lbl).kind,
        CommitToolbarDensityKind::Cozy
    );
    assert_eq!(
        pick_commit_toolbar_density(160.0, true, inp, spacious_lbl, cozy_lbl).kind,
        CommitToolbarDensityKind::IconOnly
    );

    // 2. Full-width bottom toolbar separator + font-size/fractional-DPI matrix + Commit & Push disabled when busy.
    let km = test_keymap();
    for (font_sz, ppp, width) in [
        (11.0_f32, 1.0_f32, 320.0_f32),
        (14.0, 1.25, 340.0),
        (18.0, 1.5, 420.0),
        (22.0, 1.75, 520.0),
    ] {
        let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, font_sz);
        let ctx = crate::theme::test_egui_ctx();
        let mut st = pane_with(|m| {
            m.sync_files(sample_entries());
            m.selected_rel = Some("src/app.rs".into());
            m.message = "wip".into();
        });
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 600.0))),
            focused: true,
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        let out = crate::test_support::discard_textures(ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let _ = st.show(
                        ui,
                        &CommitPaneContext {
                            focused: true,
                            modal_open: false,
                            git_active: true,
                            git_network_in_flight: false,
                            git_busy_note: None,
                            group_by_directory: false,
                            git_workdir: None,
                            keymap: km,
                            pal: &pal,
                        },
                    );
                });
        }));
        let mut max_hsep = 0.0_f32;
        fn scan_hsep(shape: &egui::Shape, col: Color32, max_y: f32, out_max: &mut f32) {
            match shape {
                egui::Shape::LineSegment { points, stroke } => {
                    if stroke.color == col
                        && (points[0].y - points[1].y).abs() < 0.5
                        && points[0].y > 18.0
                        && points[0].y < max_y
                    {
                        *out_max = out_max.max(points[0].x.max(points[1].x));
                    }
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        scan_hsep(s, col, max_y, out_max);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            scan_hsep(
                &cs.shape,
                pal.border_dark,
                64.0 * pal.m.scale,
                &mut max_hsep,
            );
        }
        assert!(
            max_hsep >= width - 1.0,
            "font={font_sz} ppp={ppp} w={width}: Commit toolbar separator must reach panel boundary (max_x={max_hsep:.1})"
        );
    }

    // 3. Busy tooltip displays custom cross-repo busy note & Commit & Push button is suppressed while in flight.
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let ctx = crate::theme::test_egui_ctx();
    let mut st = pane_with(|m| {
        m.sync_files(sample_entries());
        m.selected_rel = Some("src/app.rs".into());
        m.message = "ship".into();
    });
    let width = 460.0_f32;
    let out0 = crate::test_support::discard_textures(ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 600.0))),
            focused: true,
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let _ = st.show(
                        ui,
                        &CommitPaneContext {
                            focused: true,
                            modal_open: false,
                            git_active: true,
                            git_network_in_flight: true,
                            git_busy_note: Some("Git network operation in progress (RepoA)"),
                            group_by_directory: false,
                            git_workdir: None,
                            keymap: km,
                            pal: &pal,
                        },
                    );
                });
        },
    ));
    let (fetch_pos, _, _) = sync_button_centers(&out0, pal.border_dark, 20.0);
    let mut out_busy = None;
    for (idx, ev) in [
        vec![Event::PointerMoved(Pos2::new(1.0, 500.0))],
        vec![Event::PointerMoved(fetch_pos)],
        vec![],
        vec![],
    ]
    .into_iter()
    .enumerate()
    {
        out_busy = Some(crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 600.0))),
                focused: true,
                time: Some((idx + 1) as f64),
                events: ev,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let _ = st.show(
                            ui,
                            &CommitPaneContext {
                                focused: true,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: true,
                                git_busy_note: Some("Git network operation in progress (RepoA)"),
                                group_by_directory: false,
                                git_workdir: None,
                                keymap: km,
                                pal: &pal,
                            },
                        );
                    });
            },
        )));
    }
    assert!(
        find_text_rect(
            &out_busy.unwrap(),
            "Git network operation in progress (RepoA)"
        )
        .is_some(),
        "Busy Commit toolbar Fetch tooltip must include cross-repo busy note"
    );

    // 4. Tabbing into toolbar paints a visible accent focus ring and Space activates the focused button.
    let ctx_kb = crate::theme::test_egui_ctx();
    let mut st_kb = pane_with(|m| {
        m.sync_files(sample_entries());
        m.selected_rel = Some("src/app.rs".into());
    });
    let mut saw_focus_ring = false;
    let mut triggered_fetch = false;
    let mut t = 1.0_f64;
    for _ in 0..8 {
        t += 0.2;
        let out_tab = crate::test_support::discard_textures(ctx_kb.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(460.0, 600.0))),
                focused: true,
                time: Some(t),
                events: vec![Event::Key {
                    key: Key::Tab,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let _ = st_kb.show(
                            ui,
                            &CommitPaneContext {
                                focused: false,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: false,
                                git_busy_note: None,
                                group_by_directory: false,
                                git_workdir: None,
                                keymap: km,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        fn has_accent_ring(shape: &egui::Shape, accent: Color32) -> bool {
            match shape {
                egui::Shape::Rect(rs) => {
                    rs.rect.max.y < 42.0 && rs.stroke.color == accent && rs.stroke.width >= 0.9
                }
                egui::Shape::Vec(v) => v.iter().any(|s| has_accent_ring(s, accent)),
                _ => false,
            }
        }
        if out_tab
            .shapes
            .iter()
            .any(|cs| has_accent_ring(&cs.shape, pal.text_accent))
        {
            saw_focus_ring = true;
            t += 0.2;
            let mut act = CommitPaneOutcome::default();
            let _ = crate::test_support::discard_textures(ctx_kb.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(460.0, 600.0))),
                    focused: true,
                    time: Some(t),
                    events: vec![Event::Key {
                        key: Key::Space,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            act = st_kb.show(
                                ui,
                                &CommitPaneContext {
                                    focused: false,
                                    modal_open: false,
                                    git_active: true,
                                    git_network_in_flight: false,
                                    git_busy_note: None,
                                    group_by_directory: false,
                                    git_workdir: None,
                                    keymap: km,
                                    pal: &pal,
                                },
                            );
                        });
                },
            ));
            if act.fetch_requested {
                triggered_fetch = true;
                break;
            }
        }
    }
    assert!(
        saw_focus_ring,
        "Tabbing into Commit toolbar buttons must paint a visible accent focus ring"
    );
    assert!(
        triggered_fetch,
        "Pressing Space on focused Fetch toolbar button must trigger fetch_requested"
    );

    // 5. Remapped Ctrl+D -> GitFetch does NOT trigger pane-local open_diff.
    let mut overrides = HashMap::new();
    overrides.insert("GitFetch".into(), "Ctrl+D".into());
    overrides.insert("CompareFiles".into(), "Ctrl+Alt+Shift+D".into());
    let custom_km = KeymapRegistry::from_preset(KeymapPreset::Standard, &overrides);
    let mut act_remap = CommitPaneOutcome::default();
    let ctx_r = crate::theme::test_egui_ctx();
    let mut st_r = pane_with(|m| {
        m.sync_files(sample_entries());
        m.selected_rel = Some("src/app.rs".into());
    });
    let _ = crate::test_support::discard_textures(ctx_r.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 600.0))),
            focused: true,
            events: vec![Event::Key {
                key: Key::D,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            }],
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    act_remap = st_r.show(
                        ui,
                        &CommitPaneContext {
                            focused: true,
                            modal_open: false,
                            git_active: true,
                            git_network_in_flight: false,
                            git_busy_note: None,
                            group_by_directory: false,
                            git_workdir: None,
                            keymap: &custom_km,
                            pal: &pal,
                        },
                    );
                });
        },
    ));
    assert!(
        act_remap.open_diff.is_none(),
        "Remapped Ctrl+D -> GitFetch must not also emit open_diff"
    );

    // 6. Remapped Shift+Enter -> GitPull does NOT open diff, and primary+Enter -> GitFetch does NOT commit.
    let commit_enter_str = if cfg!(target_os = "macos") {
        "Cmd+Enter"
    } else {
        "Ctrl+Enter"
    };
    let commit_enter_mods = if cfg!(target_os = "macos") {
        egui::Modifiers::MAC_CMD
    } else {
        egui::Modifiers::CTRL
    };
    let mut overrides_enter = HashMap::new();
    overrides_enter.insert("GitFetch".into(), commit_enter_str.into());
    overrides_enter.insert("GitPull".into(), "Shift+Enter".into());
    let enter_km = KeymapRegistry::from_preset(KeymapPreset::Standard, &overrides_enter);
    let mut st_e = pane_with(|m| {
        m.sync_files(sample_entries());
        m.selected_rel = Some("src/app.rs".into());
        m.message = "Do not commit on remapped chord".into();
    });
    for (mods, label) in [
        (egui::Modifiers::SHIFT, "Shift+Enter"),
        (commit_enter_mods, commit_enter_str),
        (
            commit_enter_mods | egui::Modifiers::SHIFT,
            "Primary+Shift+Enter",
        ),
    ] {
        let mut act_e = CommitPaneOutcome::default();
        let _ = crate::test_support::discard_textures(ctx_r.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 600.0))),
                focused: true,
                events: vec![Event::Key {
                    key: Key::Enter,
                    physical_key: Some(Key::Enter),
                    pressed: true,
                    repeat: false,
                    modifiers: mods,
                }],
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        act_e = st_e.show(
                            ui,
                            &CommitPaneContext {
                                focused: true,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: false,
                                git_busy_note: None,
                                group_by_directory: false,
                                git_workdir: None,
                                keymap: &enter_km,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        assert!(
            act_e.open_diff.is_none(),
            "{label} must not emit open_diff when remapped"
        );
        assert!(
            act_e.commit.is_none(),
            "{label} must not emit an unintended commit"
        );
    }

    // 7. Disabled "Commit & Push..." button suppresses clicks and renders busy tooltip via on_disabled_hover_text.
    let ctx_cp = crate::theme::test_egui_ctx();
    let mut st_cp = pane_with(|m| {
        m.sync_files(sample_entries());
        m.message = "Ready to commit".into();
    });
    let out_cp0 = crate::test_support::discard_textures(ctx_cp.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 600.0))),
            focused: true,
            time: Some(0.5),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let _ = st_cp.show(
                        ui,
                        &CommitPaneContext {
                            focused: true,
                            modal_open: false,
                            git_active: true,
                            git_network_in_flight: true,
                            git_busy_note: Some("Git network operation in progress (RepoA)"),
                            group_by_directory: false,
                            git_workdir: None,
                            keymap: km,
                            pal: &pal,
                        },
                    );
                });
        },
    ));
    let cp_pos = find_text_rect(&out_cp0, "Commit & Push...")
        .expect("Commit & Push... button")
        .center();
    let mut cp_act = CommitPaneOutcome::default();
    let mut run_cp = |t: f64, evs: Vec<Event>| {
        crate::test_support::discard_textures(ctx_cp.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 600.0))),
                focused: true,
                time: Some(t),
                events: evs,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        cp_act = st_cp.show(
                            ui,
                            &CommitPaneContext {
                                focused: true,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: true,
                                git_busy_note: Some("Git network operation in progress (RepoA)"),
                                group_by_directory: false,
                                git_workdir: None,
                                keymap: km,
                                pal: &pal,
                            },
                        );
                    });
            },
        ))
    };
    let _ = run_cp(1.0, vec![Event::PointerMoved(Pos2::new(1.0, 1.0))]);
    let _ = run_cp(2.0, vec![Event::PointerMoved(cp_pos)]);
    let _ = run_cp(3.0, vec![]);
    let out_cp_hover = run_cp(4.0, vec![]);
    assert!(
        find_text_rect(&out_cp_hover, "Git network operation in progress (RepoA)").is_some(),
        "Hovering disabled Commit & Push... must display the cross-repo busy tooltip"
    );
    let _ = run_cp(
        5.0,
        vec![
            Event::PointerMoved(cp_pos),
            Event::PointerButton {
                pos: cp_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            Event::PointerButton {
                pos: cp_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(
        cp_act.commit.is_none(),
        "Clicking disabled Commit & Push... while network is busy must not submit a commit"
    );
}
