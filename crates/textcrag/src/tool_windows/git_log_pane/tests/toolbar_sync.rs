use super::*;

#[test]
fn git_log_and_history_toolbars_sync_buttons_tooltips_dispatch_and_disable() {
    use crate::test_support::{find_text_rect, raw_input_sized};
    use std::collections::HashMap;

    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let mut overrides = HashMap::new();
    overrides.insert("GitFetch".into(), "Ctrl+Alt+F".into());
    overrides.insert("GitPull".into(), "Ctrl+Alt+L".into());
    overrides.insert("GitPush".into(), "Ctrl+Alt+P".into());
    let km = KeymapRegistry::from_preset(crag_core::KeymapPreset::Standard, &overrides);
    let fetch_sc = km.shortcut_label(ActionId::GitFetch);
    let pull_sc = km.shortcut_label(ActionId::GitPull);
    let push_sc = km.shortcut_label(ActionId::GitPush);

    let panel_w = 1000.0_f32;
    let btn_w = pal.m.row_h.max((pal.m.icon_sz + 12.0).round());
    let right = panel_w - 12.0;
    let push_cx = right - btn_w - 4.0 - 1.0 - 4.0 - btn_w * 0.5;
    let pull_cx = right - btn_w - 4.0 - 1.0 - 4.0 - btn_w - 4.0 - btn_w * 0.5;
    let fetch_cx = right - btn_w - 4.0 - 1.0 - 4.0 - btn_w * 2.0 - 8.0 - btn_w * 0.5;

    let render = |ctx: &egui::Context,
                  st: &mut GitLogPaneState,
                  width: f32,
                  modal_open: bool,
                  git_active: bool,
                  in_flight: bool,
                  events: Vec<egui::Event>|
     -> (egui::FullOutput, GitLogAction) {
        let mut act = GitLogAction::default();
        let out = crate::test_support::discard_textures(ctx.run_ui(
            raw_input_sized(width, 480.0, events),
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        act = st.show_with_ctx(
                            ui,
                            &GitLogPaneContext {
                                focused: true,
                                modal_open,
                                git_active,
                                git_network_in_flight: in_flight,
                                git_busy_note: None,
                                keymap: &km,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        (out, act)
    };

    for (mode, toolbar_y) in [
        ("log", 8.0 + btn_w * 0.5),
        (
            "history",
            (pal.m.tab_h - 2.0).clamp(24.0, 28.0) + 7.0 + btn_w * 0.5,
        ),
    ] {
        let ctx = crate::theme::test_egui_ctx();
        let mut st = GitLogPaneState {
            rows: sample_graph_rows(),
            branch_list: vec!["main".into()],
            ..GitLogPaneState::default()
        };
        if mode == "history" {
            let _ = st.open_or_focus_history_tab(
                PathBuf::from("/repo/src/main.rs"),
                "src/main.rs".into(),
                HistoryTargetKind::File,
            );
        }
        let _ = render(&ctx, &mut st, panel_w, false, true, false, vec![]);

        let fetch_pos = Pos2::new(fetch_cx, toolbar_y);
        let pull_pos = Pos2::new(pull_cx, toolbar_y);
        let push_pos = Pos2::new(push_cx, toolbar_y);

        // Verify shortcut-aware tooltips on hover using a dedicated context so local monotonic
        // tooltip timestamps never jump ahead of `raw_input_sized`'s clock on `ctx`.
        let ctx_tip = crate::theme::test_egui_ctx();
        let mut warm = raw_input_sized(panel_w, 480.0, vec![]);
        warm.time = Some(0.5);
        let _ = crate::test_support::discard_textures(ctx_tip.run_ui(warm, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let _ = st.show_with_ctx(
                        ui,
                        &GitLogPaneContext {
                            focused: true,
                            modal_open: false,
                            git_active: true,
                            git_network_in_flight: false,
                            git_busy_note: None,
                            keymap: &km,
                            pal: &pal,
                        },
                    );
                });
        }));
        let mut time = 1.0_f64;
        for (pos, expected) in [
            (fetch_pos, format!("Fetch ({fetch_sc})")),
            (pull_pos, format!("Pull... ({pull_sc})")),
            (push_pos, format!("Push... ({push_sc})")),
        ] {
            let mut out_h = None;
            for ev in [
                vec![egui::Event::PointerMoved(Pos2::new(1.0, 460.0))],
                vec![egui::Event::PointerMoved(pos)],
                vec![],
                vec![],
            ] {
                time += 1.0;
                let mut raw = raw_input_sized(panel_w, 480.0, ev);
                raw.time = Some(time);
                out_h = Some(crate::test_support::discard_textures(ctx_tip.run_ui(
                    raw,
                    |ui| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ui, |ui| {
                                let _ = st.show_with_ctx(
                                    ui,
                                    &GitLogPaneContext {
                                        focused: true,
                                        modal_open: false,
                                        git_active: true,
                                        git_network_in_flight: false,
                                        git_busy_note: None,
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
                "mode={mode}: expected tooltip '{expected}'"
            );
        }

        // Enabled clicks dispatch Fetch / Pull / Push.
        let (_, f_act) = render(
            &ctx,
            &mut st,
            panel_w,
            false,
            true,
            false,
            click_at(fetch_pos, egui::PointerButton::Primary),
        );
        assert!(f_act.fetch_requested, "mode={mode}: Fetch click");
        let (_, l_act) = render(
            &ctx,
            &mut st,
            panel_w,
            false,
            true,
            false,
            click_at(pull_pos, egui::PointerButton::Primary),
        );
        assert!(l_act.pull_requested, "mode={mode}: Pull click");
        let (_, p_act) = render(
            &ctx,
            &mut st,
            panel_w,
            false,
            true,
            false,
            click_at(push_pos, egui::PointerButton::Primary),
        );
        assert!(p_act.push_requested, "mode={mode}: Push click");

        // Disabled under modal_open, git_network_in_flight, and !git_active.
        for (modal_open, git_active, in_flight, label) in [
            (true, true, false, "modal_open"),
            (false, true, true, "git_network_in_flight"),
            (false, false, false, "!git_active"),
        ] {
            for pos in [fetch_pos, pull_pos, push_pos] {
                let (_, act) = render(
                    &ctx,
                    &mut st,
                    panel_w,
                    modal_open,
                    git_active,
                    in_flight,
                    click_at(pos, egui::PointerButton::Primary),
                );
                assert!(
                    !act.fetch_requested && !act.pull_requested && !act.push_requested,
                    "mode={mode}, {label}: sync button must be disabled"
                );
            }
        }
    }

    // Narrow 720px Log toolbar keeps sync icons right of the filter controls without overlap.
    let ctx_n = crate::theme::test_egui_ctx();
    let mut st_n = GitLogPaneState {
        rows: sample_graph_rows(),
        branch_list: vec!["main".into()],
        ..GitLogPaneState::default()
    };
    let (out_n, _) = render(&ctx_n, &mut st_n, 720.0, false, true, false, vec![]);
    let path_hint = find_text_rect(&out_n, "Filter path").expect("Filter path hint");
    let fetch_left_720 = 720.0 - 12.0 - btn_w * 4.0 - 16.0 - 1.0;
    assert!(
        path_hint.max.x < fetch_left_720,
        "Narrow 720px toolbar filter overlapped Fetch: path_hint={path_hint:?}, fetch_left={fetch_left_720}"
    );
}

#[test]
fn git_log_toolbar_pure_layout_and_width_sweep_with_long_branch_never_overlap() {
    use super::model::{
        action_toolbar_width, compute_filter_toolbar_layout, compute_history_toolbar_layout,
        FollowCheckboxMode,
    };
    use crate::test_support::raw_input_sized;
    use std::collections::HashMap;

    // 1. Pure layout unit checks across breakpoints (no egui::Context).
    let action_w = action_toolbar_width(28.0, 4.0);
    assert_eq!(action_w, 129.0);
    let labels = [44.0, 42.0, 30.0, 28.0];
    let wide = compute_filter_toolbar_layout(1000.0, labels, 28.0, 16.0, 1.0);
    assert!(!wide.two_row);
    assert!(!wide.stack_actions_row);
    assert_eq!(wide.search_w, 156.0);
    // At 820pt inner width (former buggy breakpoint), must stay in scaled compact 1-row, not jump to full 496.
    let at_820 = compute_filter_toolbar_layout(820.0, labels, 28.0, 16.0, 1.0);
    assert!(!at_820.two_row);
    let sum_820 = at_820.search_w + at_820.branch_w + at_820.author_w + at_820.path_w;
    assert!(
        sum_820
            + labels.iter().sum::<f32>()
            + 48.0
            + 7.0 * at_820.item_spacing
            + 3.0 * at_820.group_gap
            <= 820.0 - at_820.action_reserve + 1.0,
        "820pt layout must fit strictly inside left_budget: {at_820:?}"
    );
    // Narrow width wraps to 2 rows cleanly; very narrow 24pt font stacks actions onto their own row.
    let narrow = compute_filter_toolbar_layout(520.0, labels, 28.0, 16.0, 1.0);
    assert!(narrow.two_row);
    let ultra_24 = compute_filter_toolbar_layout(200.0, [75.0, 72.0, 52.0, 48.0], 48.0, 16.0, 1.7);
    assert!(ultra_24.stack_actions_row);
    assert!(ultra_24.two_row);
    assert!(action_toolbar_width(ultra_24.action_btn_w, 4.0) <= 200.0);

    let hist_narrow =
        compute_history_toolbar_layout(460.0, 15.0, 42.0, Some((115.0, 62.0, 22.0)), 28.0, 1.0);
    assert!(hist_narrow.follow_mode != FollowCheckboxMode::Full);
    assert!(hist_narrow.path_max_w + hist_narrow.branch_w <= 460.0 - hist_narrow.action_reserve);
    let hist_ultra_24 =
        compute_history_toolbar_layout(200.0, 24.0, 72.0, Some((180.0, 96.0, 32.0)), 48.0, 1.7);
    assert!(hist_ultra_24.stack_actions_row);
    assert!(action_toolbar_width(hist_ultra_24.action_btn_w, 4.0) <= 200.0);

    // 2. Rendered sweep across 700..=1000 with a 70-char branch name at 14pt and 18pt UI fonts.
    let long_branch =
        "feature/customer-onboarding/implement-enterprise-configuration-validation".to_string();
    let km = KeymapRegistry::from_preset(crag_core::KeymapPreset::Standard, &HashMap::new());
    for font_sz in [14.0_f32, 18.0_f32] {
        let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, font_sz);
        let btn_w = pal.m.row_h.max((pal.m.icon_sz + 12.0).round());
        let action_w = action_toolbar_width(btn_w, 4.0);
        for width in [700.0_f32, 780.0, 820.0, 850.0, 880.0, 1000.0] {
            let ctx = crate::theme::test_egui_ctx();
            let mut st = GitLogPaneState {
                rows: sample_graph_rows(),
                branch_list: vec![long_branch.clone()],
                ..GitLogPaneState::default()
            };
            st.filter.branch = Some(long_branch.clone());
            let mut path_rect = Rect::NOTHING;
            let mut combo_rect = Rect::NOTHING;
            let mut combo_text = String::new();
            let mut row1_texts: Vec<String> = Vec::new();
            let out = crate::test_support::discard_textures(ctx.run_ui(
                raw_input_sized(width, 480.0, vec![]),
                |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            let _ = st.show_with_ctx(
                                ui,
                                &GitLogPaneContext {
                                    focused: true,
                                    modal_open: false,
                                    git_active: true,
                                    git_network_in_flight: false,
                                    git_busy_note: None,
                                    keymap: &km,
                                    pal: &pal,
                                },
                            );
                        });
                },
            ));
            let fetch_left = width - 12.0 - action_w;
            let row1_bottom = 8.0 + btn_w + 1.0;
            fn walk_rects(
                shape: &egui::Shape,
                bounds: (f32, f32, f32, f32),
                long_branch: &str,
                out_path: &mut Rect,
                out_combo: &mut Rect,
                out_combo_text: &mut String,
                row1_texts: &mut Vec<String>,
            ) {
                let (row1_bottom, fetch_left, width, font_sz) = bounds;
                match shape {
                    egui::Shape::Text(ts) => {
                        let t = ts.galley.text();
                        let r = Rect::from_min_size(ts.pos, ts.galley.size());
                        if r.center().y <= row1_bottom {
                            row1_texts.push(t.to_string());
                            assert!(
                                r.max.x <= fetch_left + 1.0,
                                "font={font_sz} w={width}: row1 text '{t}' ({r:?}) crossed fetch_left={fetch_left}",
                            );
                            assert!(
                                t != long_branch,
                                "font={font_sz} w={width}: long branch label was not truncated",
                            );
                            let prefix = t.strip_suffix('…').unwrap_or("");
                            if !prefix.is_empty() && long_branch.starts_with(prefix) {
                                *out_combo = r;
                                *out_combo_text = t.to_string();
                            }
                        }
                        if t.contains("Filter path") {
                            *out_path = r;
                        }
                    }
                    egui::Shape::Rect(rs) => {
                        if rs.rect.center().y <= row1_bottom
                            && rs.rect.width() < width * 0.5
                            && rs.rect.min.x < fetch_left - 2.0
                            && rs.rect.width() >= 30.0
                        {
                            assert!(
                                rs.rect.max.x <= fetch_left + 1.0,
                                "font={font_sz} w={width}: row1 widget rect {:?} crossed fetch_left={fetch_left}",
                                rs.rect
                            );
                        }
                    }
                    egui::Shape::Vec(v) => {
                        for s in v {
                            walk_rects(
                                s,
                                bounds,
                                long_branch,
                                out_path,
                                out_combo,
                                out_combo_text,
                                row1_texts,
                            );
                        }
                    }
                    _ => {}
                }
            }
            for cs in &out.shapes {
                walk_rects(
                    &cs.shape,
                    (row1_bottom, fetch_left, width, font_sz),
                    &long_branch,
                    &mut path_rect,
                    &mut combo_rect,
                    &mut combo_text,
                    &mut row1_texts,
                );
            }
            assert!(
                combo_rect.width() > 0.0
                    && combo_rect.width() < 200.0 * pal.m.scale
                    && combo_text.contains('…')
                    && combo_text.len() < long_branch.len(),
                "font={font_sz} w={width}: long branch label must be truncated, got rect={combo_rect:?} text={combo_text:?} row1={row1_texts:?}"
            );
            assert!(
                path_rect.max.x < width,
                "font={font_sz} w={width}: Path filter must stay inside panel"
            );
        }
    }

    // 3. Directory History tab with long branch name + remapped Ctrl+D -> GitFetch (no diff emitted).
    let mut overrides = HashMap::new();
    overrides.insert("GitFetch".into(), "Ctrl+D".into());
    overrides.insert("CompareFiles".into(), "Ctrl+Alt+Shift+D".into());
    let custom_km = KeymapRegistry::from_preset(crag_core::KeymapPreset::Standard, &overrides);
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let ctx = crate::theme::test_egui_ctx();
    let mut st = GitLogPaneState {
        rows: sample_graph_rows(),
        selected_commit_files: vec![("src/main.rs".into(), FileVcsStatus::Modified)],
        branch_list: vec![long_branch.clone()],
        ..GitLogPaneState::default()
    };
    let mut act = GitLogAction::default();
    let ctrl_d = vec![egui::Event::Key {
        key: egui::Key::D,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::CTRL,
    }];
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_input_sized(1000.0, 480.0, ctrl_d),
        |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    act = st.show_with_ctx(
                        ui,
                        &GitLogPaneContext {
                            focused: true,
                            modal_open: false,
                            git_active: true,
                            git_network_in_flight: false,
                            git_busy_note: None,
                            keymap: &custom_km,
                            pal: &pal,
                        },
                    );
                });
        },
    ));
    assert!(
        act.open_commit_file_diff.is_none(),
        "Remapped Ctrl+D -> GitFetch must not also emit open_commit_file_diff"
    );

    let tid = st.open_or_focus_history_tab(
        PathBuf::from("/repo/crates/textcrag/src"),
        "crates/textcrag/src".into(),
        HistoryTargetKind::Directory,
    );
    if let Some(tab) = st.history_tab_mut(tid) {
        tab.branch_scope = crag_vcs::HistoryBranchScope::Branch(long_branch.clone());
        tab.loading = false;
        let row = sample_graph_rows().remove(0);
        tab.selected_idx = 0;
        tab.selected_oid = Some(row.oid.clone());
        tab.entries.push(crag_vcs::PathHistoryEntry {
            commit: row,
            path_at_commit: "crates/textcrag/src/main.rs".into(),
            renamed_from: None,
            file_status: Some(FileVcsStatus::Modified),
        });
        tab.set_selected_commit_files(vec![(
            "crates/textcrag/src/main.rs".into(),
            FileVcsStatus::Modified,
        )]);
    }
    // Send remapped Ctrl+D and Shift+Enter directly to the active History tab -> zero diff actions.
    let mut overrides_hist = HashMap::new();
    overrides_hist.insert("GitFetch".into(), "Ctrl+D".into());
    overrides_hist.insert("GitPull".into(), "Shift+Enter".into());
    overrides_hist.insert("CompareFiles".into(), "Ctrl+Alt+Shift+D".into());
    let hist_km = KeymapRegistry::from_preset(crag_core::KeymapPreset::Standard, &overrides_hist);
    for (key, modifiers) in [
        (egui::Key::D, egui::Modifiers::CTRL),
        (egui::Key::Enter, egui::Modifiers::SHIFT),
    ] {
        let mut h_act = GitLogAction::default();
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw_input_sized(
                1000.0,
                480.0,
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
            ),
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        h_act = st.show_with_ctx(
                            ui,
                            &GitLogPaneContext {
                                focused: true,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: false,
                                git_busy_note: None,
                                keymap: &hist_km,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        assert!(h_act.open_history_file_diff.is_none());
        assert!(h_act.open_history_commit_file_diff.is_none());
        assert!(h_act.open_commit_file_diff.is_none());
    }

    let btn_w = pal.m.row_h.max((pal.m.icon_sz + 12.0).round());
    let fetch_left_dir = 720.0 - 12.0 - action_toolbar_width(btn_w, 4.0);
    let out_dir = crate::test_support::discard_textures(ctx.run_ui(
        raw_input_sized(720.0, 480.0, vec![]),
        |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let _ = st.show_with_ctx(
                        ui,
                        &GitLogPaneContext {
                            focused: true,
                            modal_open: false,
                            git_active: true,
                            git_network_in_flight: false,
                            git_busy_note: None,
                            keymap: &km,
                            pal: &pal,
                        },
                    );
                });
        },
    ));
    let tb_top = (pal.m.tab_h - 2.0).clamp(24.0, 28.0) + 7.0;
    for cs in &out_dir.shapes {
        if let egui::Shape::Text(ts) = &cs.shape {
            let r = Rect::from_min_size(ts.pos, ts.galley.size());
            if r.center().y >= tb_top && r.center().y <= tb_top + btn_w {
                assert!(
                    r.max.x <= fetch_left_dir + 1.0,
                    "Directory History toolbar text '{}' ({r:?}) crossed fetch_left={fetch_left_dir}",
                    ts.galley.text()
                );
            }
        }
    }

    // 4. Narrow 220pt and 360pt viewports at 24pt UI font stack action strip and render all filter
    // and History labels unclipped inside the viewport, with clickable Fetch.
    let pal_24 = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 24.0);
    let btn_24 = pal_24.m.row_h.max((pal_24.m.icon_sz + 12.0).round());
    for narrow_w in [220.0_f32, 360.0] {
        let ctx_24 = crate::theme::test_egui_ctx();
        let mut st_24 = GitLogPaneState {
            rows: sample_graph_rows(),
            branch_list: vec![long_branch.clone()],
            ..GitLogPaneState::default()
        };
        let mut act_24 = GitLogAction::default();
        let out_log_24 = crate::test_support::discard_textures(ctx_24.run_ui(
            raw_input_sized(narrow_w, 600.0, vec![]),
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        act_24 = st_24.show_with_ctx(
                            ui,
                            &GitLogPaneContext {
                                focused: true,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: false,
                                git_busy_note: None,
                                keymap: &km,
                                pal: &pal_24,
                            },
                        );
                    });
            },
        ));
        let act_btn_24 = model::fit_action_btn_w((narrow_w - 24.0).max(96.0), btn_24, 4.0);
        for lbl in ["Search:", "Branch:", "User:", "Path:"] {
            let r = crate::test_support::find_text_rect(&out_log_24, lbl)
                .unwrap_or_else(|| panic!("w={narrow_w} 24pt: missing {lbl}"));
            assert!(
                r.min.y >= 8.0 + act_btn_24 && r.max.x <= narrow_w - 10.0,
                "w={narrow_w} 24pt: {lbl} ({r:?}) clipped or overlapped stacked action row (h={act_btn_24})"
            );
        }
        let right_24 = narrow_w - 12.0;
        let fetch_cx_24 = right_24 - act_btn_24 - 4.0 - 1.0 - 4.0 - act_btn_24 * 2.5 - 8.0;
        let fetch_cy_24 = 8.0 + act_btn_24 * 0.5;
        assert!(fetch_cx_24 >= 12.0);
        let _ = crate::test_support::discard_textures(ctx_24.run_ui(
            raw_input_sized(
                narrow_w,
                600.0,
                crate::test_support::click_at(Pos2::new(fetch_cx_24, fetch_cy_24)),
            ),
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        act_24 = st_24.show_with_ctx(
                            ui,
                            &GitLogPaneContext {
                                focused: true,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: false,
                                git_busy_note: None,
                                keymap: &km,
                                pal: &pal_24,
                            },
                        );
                    });
            },
        ));
        assert!(
            act_24.fetch_requested,
            "w={narrow_w} 24pt: clicking Fetch in stacked action row must trigger fetch_requested"
        );

        let _ = st_24.open_or_focus_history_tab(
            PathBuf::from("/repo/src"),
            "src".into(),
            HistoryTargetKind::Directory,
        );
        let out_hist_24 = crate::test_support::discard_textures(ctx_24.run_ui(
            raw_input_sized(narrow_w, 600.0, vec![]),
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let _ = st_24.show_with_ctx(
                            ui,
                            &GitLogPaneContext {
                                focused: true,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: false,
                                git_busy_note: None,
                                keymap: &km,
                                pal: &pal_24,
                            },
                        );
                    });
            },
        ));
        for lbl in ["src", "Branch:"] {
            let r = crate::test_support::find_text_rect(&out_hist_24, lbl)
                .unwrap_or_else(|| panic!("History w={narrow_w} 24pt: missing {lbl}"));
            assert!(
                r.max.x <= narrow_w - 10.0,
                "History w={narrow_w} 24pt: {lbl} ({r:?}) clipped past viewport"
            );
        }
    }

    // 4b. Realistic docked bottom-panel height (260pt minus ~65pt header = 195pt) at 220pt width
    // and 24pt font clamps the 4 single-field filter rows into a scrollable viewport so Fetch stays
    // clickable and User:/Path: can be scrolled into view, clicked, and edited.
    let row_h_24 = btn_24.max(pal_24.m.row_h);
    let act_btn_220 = model::fit_action_btn_w(220.0 - 24.0, btn_24, 4.0);
    assert!(
        compute_narrow_filter_scroll_max_height(195.0, act_btn_220, row_h_24).is_some(),
        "195pt docked viewport at 24pt font must enable filter scroll clamping"
    );
    assert!(
        compute_narrow_filter_scroll_max_height(600.0, act_btn_220, row_h_24).is_none(),
        "600pt tall viewport must not wrap narrow filters in a scroll area"
    );
    let find_visible_text = |out: &egui::FullOutput, needle: &str, max_y: f32| -> Option<Rect> {
        for cs in &out.shapes {
            let mut items = Vec::new();
            crate::test_support::collect_text_rects(std::slice::from_ref(cs), &mut items);
            for (txt, r) in items {
                let vis = r.intersect(cs.clip_rect);
                if txt.contains(needle)
                    && vis.height() >= r.height() * 0.5
                    && vis.width() > 2.0
                    && vis.center().y >= 0.0
                    && vis.center().y <= max_y
                {
                    return Some(vis);
                }
            }
        }
        None
    };
    let ctx_dock = crate::theme::test_egui_ctx();
    let mut st_dock = GitLogPaneState {
        rows: sample_graph_rows(),
        branch_list: vec![long_branch],
        ..GitLogPaneState::default()
    };
    let run_dock = |c: &egui::Context, st: &mut GitLogPaneState, evs: Vec<egui::Event>| {
        let mut act = GitLogAction::default();
        let out = crate::test_support::discard_textures(c.run_ui(
            raw_input_sized(220.0, 195.0, evs),
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        act = st.show_with_ctx(
                            ui,
                            &GitLogPaneContext {
                                focused: true,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: false,
                                git_busy_note: None,
                                keymap: &km,
                                pal: &pal_24,
                            },
                        );
                    });
            },
        ));
        (out, act)
    };
    let (out_d0, _) = run_dock(&ctx_dock, &mut st_dock, vec![]);
    assert!(
        find_visible_text(&out_d0, "Search:", 195.0).is_some(),
        "Search: must be visibly unclipped initially in 220x195 docked viewport"
    );
    let fetch_pos_d = Pos2::new(
        (220.0 - 12.0) - act_btn_220 - 4.0 - 1.0 - 4.0 - act_btn_220 * 2.5 - 8.0,
        8.0 + act_btn_220 * 0.5,
    );
    let (_, act_fetch_d) = run_dock(
        &ctx_dock,
        &mut st_dock,
        crate::test_support::click_at(fetch_pos_d),
    );
    assert!(
        act_fetch_d.fetch_requested,
        "Fetch must stay clickable at top of 220x195 docked viewport"
    );
    let scroll_hover = Pos2::new(60.0, 8.0 + act_btn_220 + 20.0);
    let _ = run_dock(
        &ctx_dock,
        &mut st_dock,
        vec![egui::Event::PointerMoved(scroll_hover)],
    );
    let mut out_scrolled = out_d0;
    let mut saw_user = false;
    for _ in 0..8 {
        let (o, _) = run_dock(
            &ctx_dock,
            &mut st_dock,
            vec![
                egui::Event::PointerMoved(scroll_hover),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -40.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        if find_visible_text(&o, "User:", 195.0).is_some() {
            saw_user = true;
        }
        out_scrolled = o;
    }
    assert!(
        saw_user,
        "Scrolling narrow filter toolbar must bring User: into the 195pt docked viewport"
    );
    assert!(
        find_visible_text(&out_scrolled, "Path:", 195.0).is_some(),
        "Scrolling narrow filter toolbar must bring Path: into the 195pt docked viewport"
    );
    let path_hint = find_visible_text(&out_scrolled, "Filter path", 195.0)
        .expect("Filter path input must be visibly unclipped after scrolling");
    let _ = run_dock(
        &ctx_dock,
        &mut st_dock,
        crate::test_support::click_at(path_hint.center()),
    );
    let (_, act_type) = run_dock(
        &ctx_dock,
        &mut st_dock,
        vec![egui::Event::Text("src/lib.rs".into())],
    );
    assert_eq!(st_dock.filter.path, "src/lib.rs");
    assert!(act_type.filter_changed);

    // 5. Keyboard Tab focus specifically reaches the Git Log Fetch button (not just Refresh),
    // paints an accent focus ring around it, and Space activates fetch_requested.
    fn has_accent_stroke_containing(shape: &egui::Shape, accent: Color32, pt: Pos2) -> bool {
        match shape {
            egui::Shape::Rect(rs) => {
                rs.stroke.color == accent && rs.stroke.width >= 0.9 && rs.rect.contains(pt)
            }
            egui::Shape::Vec(v) => v
                .iter()
                .any(|s| has_accent_stroke_containing(s, accent, pt)),
            _ => false,
        }
    }
    let fetch_pt = Pos2::new(
        1000.0 - 12.0 - btn_w - 4.0 - 1.0 - 4.0 - btn_w * 2.5 - 8.0,
        8.0 + btn_w * 0.5,
    );
    let ctx_kb = crate::theme::test_egui_ctx();
    let mut st_kb = GitLogPaneState {
        rows: sample_graph_rows(),
        branch_list: vec!["main".into()],
        ..GitLogPaneState::default()
    };
    let mut focused_fetch = false;
    let mut activated_fetch = false;
    for _ in 0..16 {
        let out_tab = crate::test_support::discard_textures(ctx_kb.run_ui(
            raw_input_sized(
                1000.0,
                480.0,
                vec![egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ),
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let _ = st_kb.show_with_ctx(
                            ui,
                            &GitLogPaneContext {
                                focused: false,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: false,
                                git_busy_note: None,
                                keymap: &km,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        if out_tab
            .shapes
            .iter()
            .any(|cs| has_accent_stroke_containing(&cs.shape, pal.text_accent, fetch_pt))
        {
            focused_fetch = true;
            let mut sp_act = GitLogAction::default();
            let _ = crate::test_support::discard_textures(ctx_kb.run_ui(
                raw_input_sized(
                    1000.0,
                    480.0,
                    vec![egui::Event::Key {
                        key: egui::Key::Space,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                ),
                |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            sp_act = st_kb.show_with_ctx(
                                ui,
                                &GitLogPaneContext {
                                    focused: false,
                                    modal_open: false,
                                    git_active: true,
                                    git_network_in_flight: false,
                                    git_busy_note: None,
                                    keymap: &km,
                                    pal: &pal,
                                },
                            );
                        });
                },
            ));
            activated_fetch = sp_act.fetch_requested;
            break;
        }
    }
    assert!(
        focused_fetch,
        "Tabbing must place the accent focus ring specifically around the Git Log Fetch button at {fetch_pt:?}"
    );
    assert!(
        activated_fetch,
        "Pressing Space on the focused Git Log Fetch button must trigger fetch_requested"
    );
}

#[test]
fn git_log_and_history_toolbar_controls_never_clip_vertically_under_app_theme() {
    use crate::test_support::raw_input_sized;
    use std::collections::HashMap;

    fn assert_no_vertical_clip_in_band(
        label: &str,
        out: &egui::FullOutput,
        band_max_y: f32,
        min_expected_controls: usize,
    ) {
        fn visit(
            label: &str,
            clip: Rect,
            shape: &egui::Shape,
            band_max_y: f32,
            controls_checked: &mut usize,
        ) {
            match shape {
                egui::Shape::Rect(rs) => {
                    if rs.stroke.width > 0.0 && rs.rect.height() >= 14.0 && rs.rect.height() <= 64.0
                    {
                        let vbr = rs.visual_bounding_rect();
                        if vbr.max.y <= band_max_y && vbr.intersects(clip) {
                            *controls_checked += 1;
                            assert!(
                                vbr.min.y >= clip.min.y - 0.1 && vbr.max.y <= clip.max.y + 0.1,
                                "{label}: toolbar control rect vertically clipped: vbr={vbr:?}, clip={clip:?}"
                            );
                        }
                    }
                }
                egui::Shape::Text(ts) => {
                    let r = Rect::from_min_size(ts.pos, ts.galley.size());
                    if r.max.y <= band_max_y && r.intersects(clip) {
                        assert!(
                            r.min.y >= clip.min.y - 0.25 && r.max.y <= clip.max.y + 0.25,
                            "{label}: toolbar text {:?} vertically clipped: rect={r:?}, clip={clip:?}",
                            ts.galley.text()
                        );
                    }
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        visit(label, clip, child, band_max_y, controls_checked);
                    }
                }
                _ => {}
            }
        }
        let mut controls_checked = 0usize;
        for cs in &out.shapes {
            visit(
                label,
                cs.clip_rect,
                &cs.shape,
                band_max_y,
                &mut controls_checked,
            );
        }
        assert!(
            controls_checked >= min_expected_controls,
            "{label}: expected at least {min_expected_controls} bordered toolbar controls in y<= {band_max_y}, found {controls_checked}"
        );
    }

    let km = KeymapRegistry::from_preset(crag_core::KeymapPreset::Standard, &HashMap::new());
    for ppp in [1.0_f32, 1.25, 1.5] {
        for font_sz in [11.0_f32, 12.0, 14.0, 16.0, 18.0, 24.0] {
            let ctx = crate::theme::test_egui_ctx();
            let cfg = crag_core::AppConfig {
                theme: ThemeKind::LimestoneLight,
                ui_font_size: font_sz,
                ..crag_core::AppConfig::default()
            };
            let pal = crate::theme::apply_app_theme(&ctx, &cfg, None);

            // 1. Log tab across 1-row wide, 1-row compact, 2-row, and 4 single-field rows
            //    (with both empty hints and non-empty filter text).
            for (filled, width) in [
                (false, 1200.0_f32),
                (true, 1200.0),
                (false, 820.0),
                (false, 720.0),
                (false, 520.0),
                (false, 320.0),
            ] {
                let mut st = GitLogPaneState {
                    rows: sample_graph_rows(),
                    branch_list: vec!["main".into(), "feature/test".into()],
                    ..GitLogPaneState::default()
                };
                if filled {
                    st.filter.text = "init".into();
                    st.filter.author = "alice".into();
                    st.filter.path = "src/".into();
                    st.filter.branch = Some("main".into());
                }
                let mut raw = raw_input_sized(width, 600.0, vec![]);
                if let Some(vp) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
                    vp.native_pixels_per_point = Some(ppp);
                }
                let mut toolbar_bottom = 0.0_f32;
                let out = crate::test_support::discard_textures(ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            let _ = st.show_with_ctx(
                                ui,
                                &GitLogPaneContext {
                                    focused: true,
                                    modal_open: false,
                                    git_active: true,
                                    git_network_in_flight: false,
                                    git_busy_note: None,
                                    keymap: &km,
                                    pal: &pal,
                                },
                            );
                            toolbar_bottom = ui.max_rect().max.y;
                        });
                }));
                // Only inspect the toolbar region above the commit table (upper half of 600pt).
                let band_y = (320.0_f32).min(toolbar_bottom);
                assert_no_vertical_clip_in_band(
                    &format!("log ppp={ppp} f={font_sz} w={width} filled={filled}"),
                    &out,
                    band_y,
                    4,
                );
            }

            // 2. History sub-tab (including sub-tab strip + Branch ComboBox across wide & stacked)
            for width in [1200.0_f32, 600.0, 360.0] {
                let mut st = GitLogPaneState {
                    rows: sample_graph_rows(),
                    branch_list: vec!["main".into(), "feature/test".into()],
                    ..GitLogPaneState::default()
                };
                let _ = st.open_or_focus_history_tab(
                    PathBuf::from("/repo/src/main.rs"),
                    "src/main.rs".into(),
                    HistoryTargetKind::File,
                );
                let mut raw = raw_input_sized(width, 600.0, vec![]);
                if let Some(vp) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
                    vp.native_pixels_per_point = Some(ppp);
                }
                let out = crate::test_support::discard_textures(ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            let _ = st.show_with_ctx(
                                ui,
                                &GitLogPaneContext {
                                    focused: true,
                                    modal_open: false,
                                    git_active: true,
                                    git_network_in_flight: false,
                                    git_busy_note: None,
                                    keymap: &km,
                                    pal: &pal,
                                },
                            );
                        });
                }));
                assert_no_vertical_clip_in_band(
                    &format!("history ppp={ppp} f={font_sz} w={width}"),
                    &out,
                    260.0,
                    1,
                );
            }
        }
    }
}
