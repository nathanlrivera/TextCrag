use super::*;
use crag_core::ThemeKind;
use egui::{Event, Modifiers, PointerButton, RawInput};

fn all_ui_icons() -> &'static [UiIcon] {
    &[
        UiIcon::Folder,
        UiIcon::FolderOpen,
        UiIcon::FolderPlus,
        UiIcon::FilePlus,
        UiIcon::GitBranch,
        UiIcon::CommitCheck,
        UiIcon::PushUp,
        UiIcon::PullDown,
        UiIcon::Rollback,
        UiIcon::Refresh,
        UiIcon::Search,
        UiIcon::SettingsGear,
        UiIcon::LockClosed,
        UiIcon::LockOpen,
        UiIcon::Close,
        UiIcon::DiffArrows,
        UiIcon::ChevronRight,
        UiIcon::ChevronDown,
        UiIcon::Back,
        UiIcon::Forward,
        UiIcon::MinimizeDash,
        UiIcon::WarningTriangle,
        UiIcon::CollapseFold,
        UiIcon::JumpToSource,
    ]
}

#[test]
fn paint_every_ui_icon_and_every_language_file_icon() {
    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));

    for theme in [ThemeKind::GraphiteSlate, ThemeKind::LimestoneLight] {
        let pal = ThemePalette::for_theme(theme, 15.0);
        let out = ctx.run(
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let painter = ui.painter();
                    for (idx, &icon) in all_ui_icons().iter().enumerate() {
                        let x = 24.0 + (idx % 10) as f32 * 32.0;
                        let y = 24.0 + (idx / 10) as f32 * 32.0;
                        paint_icon(painter, Pos2::new(x, y), 16.0, icon, pal.text_primary);
                    }
                    for (idx, &lang) in LanguageId::all().iter().enumerate() {
                        let x = 24.0 + (idx % 12) as f32 * 28.0;
                        let y = 220.0 + (idx / 12) as f32 * 28.0;
                        paint_file_icon(painter, Pos2::new(x, y), 16.0, lang, &pal);
                    }
                });
            },
        );
        assert!(
            out.shapes.len() > 80,
            "Expected rich shapes painting all icons & file badges"
        );
    }
}

#[test]
fn icon_button_with_and_without_label_hovers_and_clicks() {
    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0));
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);

    let render = |events: Vec<Event>| -> (bool, bool, Pos2, Pos2) {
        let mut b1 = false;
        let mut b2 = false;
        let mut c1 = Pos2::ZERO;
        let mut c2 = Pos2::ZERO;
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        let p1 = ui.cursor().min;
                        b1 = icon_button(ui, UiIcon::Refresh, pal.text_primary, None, "", &pal);
                        c1 = p1 + Vec2::new(10.0, 10.0);

                        let p2 = ui.cursor().min;
                        b2 = icon_button(
                            ui,
                            UiIcon::CommitCheck,
                            pal.ok_green,
                            Some("Commit"),
                            "Commit changes",
                            &pal,
                        );
                        c2 = p2 + Vec2::new(24.0, 10.0);
                    });
                });
            },
        );
        (b1, b2, c1, c2)
    };

    let (_, _, c1, c2) = render(vec![]);
    let _ = render(vec![Event::PointerMoved(c1)]);
    let (b1, _, _, _) = render(vec![
        Event::PointerMoved(c1),
        Event::PointerButton {
            pos: c1,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerButton {
            pos: c1,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ]);
    assert!(b1, "Icon-only button should click");

    let _ = render(vec![Event::PointerMoved(c2)]);
    let (_, b2, _, _) = render(vec![
        Event::PointerMoved(c2),
        Event::PointerButton {
            pos: c2,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerButton {
            pos: c2,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ]);
    assert!(b2, "Labeled icon button should click");
}
