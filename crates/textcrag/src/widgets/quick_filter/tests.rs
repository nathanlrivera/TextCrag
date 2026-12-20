use super::*;
use crag_core::ThemeKind;
use egui::{Modifiers, Pos2, RawInput, Vec2};

fn run_input(ctx: &egui::Context, mut events: Vec<Event>, modifiers: Modifiers) {
    if modifiers != Modifiers::NONE || !events.is_empty() {
        events.insert(0, Event::ModifiersChanged(modifiers));
    }
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
        events,
        ..Default::default()
    };
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw, |_| {}));
}

fn key_press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

#[test]
fn quick_filter_typing_backspace_and_escape_lifecycle() {
    let ctx = crate::theme::test_egui_ctx();
    let mut qf = QuickFilterState::default();
    assert!(!qf.is_active());
    assert!(qf.matches_item("anything.rs"));

    // Typing characters appends and resets match_cursor
    qf.match_cursor = 5;
    run_input(&ctx, vec![Event::Text("mn\n\x01".into())], Modifiers::NONE);
    assert!(!qf.handle_input(&ctx));
    assert!(qf.is_active());
    assert_eq!(qf.query, "mn");
    assert_eq!(qf.match_cursor, 0);
    assert!(qf.matches_item("main.rs"));
    assert!(!qf.matches_item("Cargo.toml"));

    // Ctrl/Alt/Cmd text events are ignored
    run_input(&ctx, vec![Event::Text("z".into())], Modifiers::CTRL);
    assert!(!qf.handle_input(&ctx));
    assert_eq!(qf.query, "mn");

    run_input(&ctx, vec![Event::Text("z".into())], Modifiers::ALT);
    assert!(!qf.handle_input(&ctx));
    assert_eq!(qf.query, "mn");

    // Backspace pops last char and resets match_cursor
    qf.match_cursor = 3;
    run_input(
        &ctx,
        vec![key_press(Key::Backspace, Modifiers::NONE)],
        Modifiers::NONE,
    );
    assert!(!qf.handle_input(&ctx));
    assert_eq!(qf.query, "m");
    assert_eq!(qf.match_cursor, 0);

    // Unrelated event does nothing
    run_input(
        &ctx,
        vec![key_press(Key::ArrowDown, Modifiers::NONE)],
        Modifiers::NONE,
    );
    assert!(!qf.handle_input(&ctx));
    assert_eq!(qf.query, "m");

    // 1st Escape clears active query and returns false
    run_input(
        &ctx,
        vec![key_press(Key::Escape, Modifiers::NONE)],
        Modifiers::NONE,
    );
    assert!(!qf.handle_input(&ctx));
    assert!(!qf.is_active());
    assert!(qf.query.is_empty());

    // 2nd Escape on empty query returns true (focus editor)
    run_input(
        &ctx,
        vec![key_press(Key::Escape, Modifiers::NONE)],
        Modifiers::NONE,
    );
    assert!(qf.handle_input(&ctx));
}

#[test]
fn quick_filter_paint_chip_empty_matching_and_no_matches() {
    let ctx = crate::theme::test_egui_ctx();
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 240.0));

    for theme in [ThemeKind::GraphiteSlate, ThemeKind::LimestoneLight] {
        let pal = ThemePalette::for_theme(theme, 15.0);

        // Empty query paints nothing inside the panel
        let empty_qf = QuickFilterState::default();
        let out_empty = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    empty_qf.paint_chip(ui, rect, true, &pal);
                });
            },
        ));
        let baseline_shapes = out_empty.shapes.len();

        // Active query with matches & without matches paints chip shapes
        let active_qf = QuickFilterState {
            query: "main".into(),
            match_cursor: 0,
        };
        for has_matches in [true, false] {
            let out = crate::test_support::discard_textures(ctx.run_ui(
                RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        active_qf.paint_chip(ui, rect, has_matches, &pal);
                    });
                },
            ));
            assert!(
                out.shapes.len() > baseline_shapes,
                "Expected chip shapes for has_matches={has_matches} in {theme:?}"
            );
        }
    }
}
