use super::*;
use crag_core::ThemeKind;
use egui::{Event, Modifiers, PointerButton, RawInput, Vec2};

fn all_tool_windows() -> [ToolWindowId; 4] {
    [
        ToolWindowId::Project,
        ToolWindowId::Commit,
        ToolWindowId::GitLog,
        ToolWindowId::Find,
    ]
}

#[test]
fn tool_window_id_metadata_is_consistent() {
    for tw in all_tool_windows() {
        assert!(!tw.title().is_empty());
        assert!(tw.mnemonic_digit().is_ascii_digit());
        let _ = tw.icon();
        let _ = tw.side();
    }
    assert_eq!(ToolWindowId::Project.title(), "Project");
    assert_eq!(ToolWindowId::Project.mnemonic_digit(), '1');
    assert_eq!(ToolWindowId::Commit.mnemonic_digit(), '2');
    assert_eq!(ToolWindowId::GitLog.mnemonic_digit(), '3');
    assert_eq!(ToolWindowId::Find.mnemonic_digit(), '4');
    assert_eq!(ToolWindowId::Project.side(), StripeSide::Left);
    assert_eq!(ToolWindowId::Commit.side(), StripeSide::Left);
    assert_eq!(ToolWindowId::GitLog.side(), StripeSide::Bottom);
    assert_eq!(ToolWindowId::Find.side(), StripeSide::Bottom);
}

#[test]
fn vertical_stripe_buttons_render_hover_and_click() {
    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 500.0));

    for theme in [ThemeKind::GraphiteSlate, ThemeKind::LimestoneLight] {
        let pal = ThemePalette::for_theme(theme, 15.0);
        for active in [false, true] {
            for left_side in [true, false] {
                let out = ctx.run(
                    RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.horizontal(|ui| {
                                for tw in all_tool_windows() {
                                    let badge = (tw == ToolWindowId::Find).then_some("12");
                                    let _ = vertical_stripe_button(
                                        ui, tw, active, left_side, badge, &pal,
                                    );
                                }
                            });
                        });
                    },
                );
                assert!(out.shapes.len() > 10);
            }
        }
    }

    // Hover and click a vertical stripe button
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);
    let render_btn = |events: Vec<Event>| -> (bool, Pos2) {
        let mut v_clicked = false;
        let mut v_center = Pos2::ZERO;
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let v_before = ui.cursor().min;
                    v_clicked =
                        vertical_stripe_button(ui, ToolWindowId::Project, false, true, None, &pal);
                    v_center = Pos2::new(v_before.x + 18.0, v_before.y + 18.0);
                });
            },
        );
        (v_clicked, v_center)
    };

    let (_, v_center) = render_btn(vec![]);
    let _ = render_btn(vec![Event::PointerMoved(v_center)]);
    let (v_clicked, _) = render_btn(vec![
        Event::PointerMoved(v_center),
        Event::PointerButton {
            pos: v_center,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerButton {
            pos: v_center,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ]);
    assert!(v_clicked, "Vertical stripe button should register click");
}
