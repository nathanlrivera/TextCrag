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
                let out = ctx.run(
                    RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let _ = paint_tool_window_header(
                                ui,
                                ToolWindowId::Project,
                                focused,
                                subtitle,
                                Some(ProjectViewOptions::default()),
                                &pal,
                            );
                        });
                    },
                );
                assert!(out.shapes.len() > 5);
            }
        }
    }

    // Interactive clicks: focus, hide, and Project options gear popup
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);
    let run_header = |events: Vec<Event>| -> (ToolHeaderAction, Rect, egui::FullOutput) {
        let mut act = ToolHeaderAction::default();
        let mut header_rect = Rect::NOTHING;
        let out = ctx.run(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let start = ui.cursor().min;
                    let avail_w = ui.available_width().max(80.0);
                    header_rect = Rect::from_min_size(start, Vec2::new(avail_w, pal.m.header_h));
                    act = paint_tool_window_header(
                        ui,
                        ToolWindowId::Project,
                        true,
                        Some("workspace"),
                        Some(ProjectViewOptions::default()),
                        &pal,
                    );
                });
            },
        );
        (act, header_rect, out)
    };

    let (_, rect, _) = run_header(vec![]);
    let btn_sz = (pal.m.header_h - 6.0).clamp(22.0, 28.0);
    let right_pad = (10.0 * pal.m.scale).round();
    let gap = (5.0 * pal.m.scale).round();
    let hide_c = Pos2::new(rect.max.x - right_pad - btn_sz * 0.5, rect.center().y);
    let gear_c = Pos2::new(hide_c.x - btn_sz - gap, rect.center().y);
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
