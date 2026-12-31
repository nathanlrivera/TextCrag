use super::*;
use crag_core::ThemeKind;
use egui::{Event, Modifiers, PointerButton, RawInput, Shape};

fn find_text_center(shapes: &[egui::epaint::ClippedShape], target: &str) -> Option<Pos2> {
    fn walk(shape: &Shape, target: &str) -> Option<Pos2> {
        match shape {
            Shape::Text(ts) => {
                if ts.galley.text() == target {
                    Some(ts.pos + ts.galley.size() * 0.5)
                } else {
                    None
                }
            }
            Shape::Vec(v) => v.iter().find_map(|s| walk(s, target)),
            _ => None,
        }
    }
    shapes.iter().find_map(|cs| walk(&cs.shape, target))
}

fn click_events(pos: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ]
}

#[test]
fn tool_window_header_focus_hide_and_project_options_popup() {
    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 320.0));

    // Cover dark/light, focused/unfocused, subtitle variants
    for theme in [ThemeKind::GraphiteSlate, ThemeKind::LimestoneLight] {
        let pal = ThemePalette::for_theme(theme, 15.0);
        for focused in [true, false] {
            for subtitle in [None, Some(""), Some("workspace")] {
                let out = crate::test_support::discard_textures(ctx.run_ui(
                    RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            let _ = paint_tool_window_header(
                                ui,
                                ToolWindowId::Project,
                                focused,
                                subtitle,
                                ToolWindowHeaderOptions::Project(ProjectViewOptions::default()),
                                &pal,
                            );
                        });
                    },
                ));
                assert!(out.shapes.len() > 5);
            }
        }
    }

    // Interactive clicks: focus, hide, and Project options gear popup
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);
    let run_header = |events: Vec<Event>| -> (ToolHeaderAction, Rect, egui::FullOutput) {
        let mut act = ToolHeaderAction::default();
        let mut header_rect = Rect::NOTHING;
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let start = ui.cursor().min;
                    let avail_w = ui.available_width().max(80.0);
                    header_rect = Rect::from_min_size(start, Vec2::new(avail_w, pal.m.header_h));
                    act = paint_tool_window_header(
                        ui,
                        ToolWindowId::Project,
                        true,
                        Some("workspace"),
                        ToolWindowHeaderOptions::Project(ProjectViewOptions::default()),
                        &pal,
                    );
                });
            },
        ));
        (act, header_rect, out)
    };

    let (_, rect, _) = run_header(vec![]);
    let layout = compute_tool_header_layout(rect, true, false, &pal);
    let hide_c = layout.hide_r.center();
    let gear_c = layout.gear_r.center();
    let title_c = Pos2::new(rect.min.x + 40.0, rect.center().y);

    // Click header title -> focus
    let (act, _, _) = run_header(click_events(title_c));
    assert!(act.clicked_focus);

    // Hover & click Hide button
    let _ = run_header(vec![Event::PointerMoved(hide_c)]);
    let (act, _, _) = run_header(click_events(hide_c));
    assert!(act.clicked_hide);

    // Hover & click Gear button -> opens Project tree options popup
    let _ = run_header(vec![Event::PointerMoved(gear_c)]);
    let _ = run_header(click_events(gear_c));
    let (_, _, popup_out) = run_header(vec![]);
    let compact_pos = find_text_center(&popup_out.shapes, "Compact Nested Folders")
        .expect("Compact Nested Folders option should be rendered in Project gear popup");
    let (act, _, _) = run_header(click_events(compact_pos));
    assert!(act.toggle_compact_folders);
}

#[test]
fn project_header_buttons_click_live_tooltips_and_narrow_160px_layout_safety() {
    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 200.0));
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let opts = ProjectViewOptions {
        compact_folders: true,
        always_select_open_file: false,
        show_compare: true,
        new_file_shortcut: "Cmd+N",
        new_dir_shortcut: "Cmd+Shift+N",
        compare_shortcut: "Cmd+D",
    };

    let run_header = |w: f32, subtitle: Option<&str>, events: Vec<Event>| {
        let mut act = ToolHeaderAction::default();
        let mut header_rect = Rect::NOTHING;
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, 200.0))),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let start = ui.cursor().min;
                        header_rect = Rect::from_min_size(start, Vec2::new(w, pal.m.header_h));
                        act = paint_tool_window_header(
                            ui,
                            ToolWindowId::Project,
                            true,
                            subtitle,
                            ToolWindowHeaderOptions::Project(opts),
                            &pal,
                        );
                    });
            },
        ));
        (act, header_rect, out)
    };

    // 1. Real pointer clicks on New File, New Directory, and Compare Selected buttons
    let (_, rect, _) = run_header(screen.width(), Some("workspace"), vec![]);
    let layout = compute_tool_header_layout(rect, true, true, &pal);

    let (act_nf, _, _) = run_header(
        screen.width(),
        Some("workspace"),
        click_events(layout.new_file_r.center()),
    );
    assert!(
        act_nf.clicked_new_file,
        "clicking New File header icon must fire clicked_new_file"
    );

    let (act_nd, _, _) = run_header(
        screen.width(),
        Some("workspace"),
        click_events(layout.new_dir_r.center()),
    );
    assert!(
        act_nd.clicked_new_dir,
        "clicking New Directory header icon must fire clicked_new_dir"
    );

    let (act_cmp, _, _) = run_header(
        screen.width(),
        Some("workspace"),
        click_events(layout.compare_r.center()),
    );
    assert!(
        act_cmp.clicked_compare_selected,
        "clicking Compare Selected header icon must fire clicked_compare_selected"
    );

    // 2. Live shortcut tooltip formatting never hardcodes Alt+Insert / Ctrl+D
    assert_eq!(
        format_shortcut_tooltip("New File...", opts.new_file_shortcut),
        "New File... (Cmd+N)"
    );
    assert_eq!(
        format_shortcut_tooltip("Compare Selected Files", opts.compare_shortcut),
        "Compare Selected Files (Cmd+D)"
    );
    assert_eq!(format_shortcut_tooltip("New File...", ""), "New File...");

    // 3. Narrow 160px panel width (min_left_w) never collides buttons with icon/title
    let narrow_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(160.0, pal.m.header_h));
    for show_compare in [false, true] {
        let narrow = compute_tool_header_layout(narrow_rect, true, show_compare, &pal);
        assert!(narrow.hide_r.max.x <= narrow_rect.max.x);
        assert!(narrow.gear_r.max.x <= narrow.hide_r.min.x);
        assert!(narrow.new_dir_r.max.x <= narrow.gear_r.min.x);
        assert!(narrow.new_file_r.max.x <= narrow.new_dir_r.min.x);
        if show_compare {
            assert!(narrow.compare_r.max.x <= narrow.new_file_r.min.x);
        }
        let icon_right = narrow_rect.min.x + narrow.left_pad + narrow.ic_sz + narrow.icon_gap;
        assert!(
            narrow.title_right_edge >= icon_right + 42.0,
            "at 160px (show_compare={show_compare}) buttons collided with icon/title: title_right={}, icon_right={}",
            narrow.title_right_edge,
            icon_right
        );
    }

    // 4. Long project subtitle chip truncates cleanly with intact right border left of buttons
    let (_, narrow_hdr, narrow_out) = run_header(
        220.0,
        Some("very-long-workspace-project-directory-name"),
        vec![],
    );
    let narrow_l = compute_tool_header_layout(narrow_hdr, true, true, &pal);
    fn collect_chip_rects(shape: &Shape, out: &mut Vec<Rect>) {
        match shape {
            Shape::Rect(rs) if rs.stroke.width > 0.0 && rs.rect.height() < 26.0 => {
                out.push(rs.rect);
            }
            Shape::Vec(v) => {
                for s in v {
                    collect_chip_rects(s, out);
                }
            }
            _ => {}
        }
    }
    let mut chips = Vec::new();
    for cs in &narrow_out.shapes {
        collect_chip_rects(&cs.shape, &mut chips);
    }
    for chip in chips {
        assert!(
            chip.max.x <= narrow_l.title_right_edge,
            "truncated subtitle chip {chip:?} must keep its right border left of buttons ({})",
            narrow_l.title_right_edge
        );
    }
}

#[test]
fn commit_header_gear_popup_toggles_group_by_directory_and_fits_160px() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 220.0));

    let run_header = |group_by_dir: bool, events: Vec<Event>| {
        let mut act = ToolHeaderAction::default();
        let mut header_rect = Rect::NOTHING;
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let start = ui.cursor().min;
                        header_rect = Rect::from_min_size(
                            start,
                            Vec2::new(ui.available_width().max(80.0), pal.m.header_h),
                        );
                        act = paint_tool_window_header(
                            ui,
                            ToolWindowId::Commit,
                            true,
                            None,
                            ToolWindowHeaderOptions::Commit(CommitViewOptions {
                                group_by_directory: group_by_dir,
                            }),
                            &pal,
                        );
                    });
            },
        ));
        (act, header_rect, out)
    };

    let (_, rect, _) = run_header(false, vec![]);
    let layout = compute_commit_header_layout(rect, &pal);
    assert!(layout.hide_r.max.x <= rect.max.x);
    assert!(layout.gear_r.max.x <= layout.hide_r.min.x);
    assert_eq!(layout.title_right_edge, layout.gear_r.min.x);

    // Narrow 160px panel width keeps Commit title clear of Gear + Hide buttons.
    let narrow_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(160.0, pal.m.header_h));
    let narrow = compute_commit_header_layout(narrow_rect, &pal);
    let icon_right = narrow_rect.min.x + narrow.left_pad + narrow.ic_sz + narrow.icon_gap;
    assert!(narrow.gear_r.max.x <= narrow.hide_r.min.x);
    assert!(
        narrow.title_right_edge >= icon_right + 48.0,
        "at 160px Commit header buttons collided with icon/title: title_right={}, icon_right={}",
        narrow.title_right_edge,
        icon_right
    );

    // Click Commit gear icon -> opens popup -> click "Group by Directory".
    let gear_c = layout.gear_r.center();
    let _ = run_header(false, click_events(gear_c));
    let (_, _, popup_out) = run_header(false, vec![]);
    assert!(
        find_text_center(&popup_out.shapes, "Commit Panel").is_some(),
        "Commit Panel header should appear in Commit gear popup"
    );
    let group_pos = find_text_center(&popup_out.shapes, "Group by Directory")
        .expect("Group by Directory option should appear in Commit gear popup");
    let (act, _, _) = run_header(false, click_events(group_pos));
    assert!(act.toggle_commit_group_by_dir);
}
