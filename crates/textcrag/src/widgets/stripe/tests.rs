use super::*;
use crag_core::{ActionId, KeymapPreset, KeymapRegistry, ThemeKind};
use egui::{Event, Modifiers, PointerButton, RawInput, Vec2};
use std::collections::HashMap;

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
        let _ = tw.toggle_action();
        let _ = tw.icon();
        let _ = tw.side();
    }
    assert_eq!(ToolWindowId::Project.title(), "Project");
    assert_eq!(
        ToolWindowId::Project.toggle_action(),
        ActionId::ToggleProjectPanel
    );
    assert_eq!(
        ToolWindowId::Commit.toggle_action(),
        ActionId::ToggleCommitPanel
    );
    assert_eq!(
        ToolWindowId::GitLog.toggle_action(),
        ActionId::ToggleGitPanel
    );
    assert_eq!(
        ToolWindowId::Find.toggle_action(),
        ActionId::ToggleFindPanel
    );
    assert_eq!(ToolWindowId::Project.side(), StripeSide::Left);
    assert_eq!(ToolWindowId::Commit.side(), StripeSide::Left);
    assert_eq!(ToolWindowId::GitLog.side(), StripeSide::Bottom);
    assert_eq!(ToolWindowId::Find.side(), StripeSide::Bottom);
}

#[test]
fn format_stripe_tooltip_uses_live_keymap_shortcuts_and_badges() {
    let mac_km =
        KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());
    let win_km = KeymapRegistry::from_preset_for_platform(
        KeymapPreset::ClassicIdeWindowsLinux,
        false,
        &HashMap::new(),
    );

    let mac_proj = mac_km.shortcut_label(ToolWindowId::Project.toggle_action());
    assert_eq!(
        format_stripe_tooltip(ToolWindowId::Project.title(), None, &mac_proj),
        format!("Project ({mac_proj})")
    );
    assert!(!mac_proj.contains("Alt+"));

    let mac_commit = mac_km.shortcut_label(ToolWindowId::Commit.toggle_action());
    assert_eq!(
        format_stripe_tooltip(ToolWindowId::Commit.title(), Some("4"), &mac_commit),
        format!("Commit (4) — {mac_commit}")
    );

    let win_find = win_km.shortcut_label(ToolWindowId::Find.toggle_action());
    assert_eq!(
        format_stripe_tooltip(ToolWindowId::Find.title(), Some("12"), &win_find),
        "Find (12) — Alt+4"
    );

    // Unbound actions omit shortcut parentheses/dashes cleanly
    assert_eq!(format_stripe_tooltip("Project", None, ""), "Project");
    assert_eq!(format_stripe_tooltip("Commit", Some("2"), ""), "Commit (2)");
}

#[test]
fn vertical_stripe_buttons_render_hover_and_click() {
    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 500.0));

    for theme in [ThemeKind::GraphiteSlate, ThemeKind::LimestoneLight] {
        let pal = ThemePalette::for_theme(theme, 15.0);
        for active in [false, true] {
            for left_side in [true, false] {
                let out = crate::test_support::discard_textures(ctx.run_ui(
                    RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for tw in all_tool_windows() {
                                    let badge = (tw == ToolWindowId::Find).then_some("12");
                                    let _ = vertical_stripe_button(
                                        ui, tw, active, left_side, badge, "Cmd+1", &pal,
                                    );
                                }
                            });
                        });
                    },
                ));
                assert!(out.shapes.len() > 10);
            }
        }
    }

    // Hover and click a vertical stripe button
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);
    let render_btn = |events: Vec<Event>| -> (bool, Pos2) {
        let mut v_clicked = false;
        let mut v_center = Pos2::ZERO;
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let v_before = ui.cursor().min;
                    v_clicked = vertical_stripe_button(
                        ui,
                        ToolWindowId::Project,
                        false,
                        true,
                        None,
                        "Cmd+B",
                        &pal,
                    );
                    v_center = Pos2::new(v_before.x + 18.0, v_before.y + 18.0);
                });
            },
        ));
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
