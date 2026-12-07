//! Shared headless `egui` test helpers for crate-internal unit and integration tests.

use egui::epaint::ClippedShape;
use egui::{Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::cell::Cell;

thread_local! {
    static TEST_TIME: Cell<f64> = const { Cell::new(1.0) };
}

fn next_test_time(step: f64) -> f64 {
    TEST_TIME.with(|cell| {
        let next = cell.get() + step;
        cell.set(next);
        next
    })
}

/// Creates a headless `egui::Context` with the bundled `TextCrag` font stack installed.
pub(crate) fn make_ctx() -> egui::Context {
    crate::theme::test_egui_ctx()
}

/// Builds a focused `1280×800` [`RawInput`] containing `events`, inferring active modifiers
/// from the first key or pointer event and advancing a deterministic per-thread clock.
pub(crate) fn raw_input(events: Vec<Event>) -> RawInput {
    raw_input_sized(1280.0, 800.0, events)
}

/// Builds a focused [`RawInput`] with custom viewport dimensions (`width × height`) and `events`.
pub(crate) fn raw_input_sized(width: f32, height: f32, events: Vec<Event>) -> RawInput {
    let modifiers = events
        .iter()
        .find_map(|ev| match ev {
            Event::Key { modifiers, .. } | Event::PointerButton { modifiers, .. } => {
                Some(*modifiers)
            }
            _ => None,
        })
        .unwrap_or(Modifiers::NONE);
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
        focused: true,
        time: Some(next_test_time(0.02)),
        modifiers,
        events,
        ..RawInput::default()
    }
}

/// Returns pointer events for a primary (left) click at `pos`.
pub(crate) fn click_at(pos: Pos2) -> Vec<Event> {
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

/// Returns pointer events for a secondary (right) click at `pos`.
pub(crate) fn right_click_at(pos: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ]
}

/// Executes two rapid primary clicks across consecutive frames at `pos` so `egui`
/// recognizes a double-click, returning the second frame's `(FullOutput, R)`.
pub(crate) fn double_click_at<R>(
    ctx: &egui::Context,
    pos: Pos2,
    mut f: impl FnMut(&egui::Context) -> R,
) -> (FullOutput, R) {
    // Advance well past any previous click window so the first click begins click #1 cleanly.
    let _ = next_test_time(1.0);
    let _ = run_frame(ctx, raw_input(click_at(pos)), &mut f);
    run_frame(ctx, raw_input(click_at(pos)), f)
}

/// Returns a pressed [`Event::Key`] event with the given `modifiers`.
pub(crate) fn key_ev(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Returns an [`Event::Text`] event carrying `text`.
pub(crate) fn text_ev(text: impl Into<String>) -> Event {
    Event::Text(text.into())
}

/// Recursively collects every painted text galley and its screen-space [`Rect`] from `shapes`.
pub(crate) fn collect_text_rects(shapes: &[ClippedShape], out: &mut Vec<(String, Rect)>) {
    fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(ts) => {
                out.push((
                    ts.galley.text().to_string(),
                    Rect::from_min_size(ts.pos, ts.galley.size()),
                ));
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    visit(child, out);
                }
            }
            _ => {}
        }
    }
    for cs in shapes {
        visit(&cs.shape, out);
    }
}

/// Finds the screen-space [`Rect`] of painted text matching `needle`, preferring the topmost
/// exact trimmed match before falling back to a substring match.
pub(crate) fn find_text_rect(full: &FullOutput, needle: &str) -> Option<Rect> {
    let mut items = Vec::new();
    collect_text_rects(&full.shapes, &mut items);
    items
        .iter()
        .rev()
        .find(|(text, _)| text.trim() == needle)
        .or_else(|| items.iter().rev().find(|(text, _)| text.contains(needle)))
        .map(|(_, rect)| *rect)
}

/// Finds the center [`Pos2`] of painted text whose full or trimmed string equals `exact`.
pub(crate) fn find_exact_pos(full: &FullOutput, exact: &str) -> Option<Pos2> {
    let mut items = Vec::new();
    collect_text_rects(&full.shapes, &mut items);
    items
        .iter()
        .rev()
        .find(|(text, _)| text == exact)
        .or_else(|| items.iter().rev().find(|(text, _)| text.trim() == exact))
        .map(|(_, rect)| rect.center())
}

/// Finds the center [`Pos2`] of painted text containing `needle`.
pub(crate) fn find_text_pos(full: &FullOutput, needle: &str) -> Option<Pos2> {
    let mut items = Vec::new();
    collect_text_rects(&full.shapes, &mut items);
    items
        .iter()
        .rev()
        .find(|(text, _)| text.contains(needle))
        .map(|(_, rect)| rect.center())
}

/// Executes one headless `egui` frame with `raw` input and returns `(FullOutput, R)`.
pub(crate) fn run_frame<R>(
    ctx: &egui::Context,
    raw: RawInput,
    mut f: impl FnMut(&egui::Context) -> R,
) -> (FullOutput, R) {
    let mut res = None;
    let full = ctx.run(raw, |c| {
        res = Some(f(c));
    });
    (full, res.expect("egui frame closure always runs"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_support_helpers_drive_headless_egui_interactions() {
        let ctx = make_ctx();
        let mut clicks = 0usize;
        let mut right_clicks = 0usize;
        let mut double_clicks = 0usize;
        let mut buf = String::new();
        let mut esc_seen = false;

        let (out, ()) = run_frame(&ctx, raw_input(vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let r = ui.button("Action Target");
                if r.clicked() {
                    clicks += 1;
                }
                if r.secondary_clicked() {
                    right_clicks += 1;
                }
                if r.double_clicked() {
                    double_clicks += 1;
                }
                ui.text_edit_singleline(&mut buf).request_focus();
            });
        });

        let rect = find_text_rect(&out, "Action Target").expect("button rect");
        let exact_pos = find_exact_pos(&out, "Action Target").expect("exact button pos");
        let sub_pos = find_text_pos(&out, "Target").expect("substring button pos");
        assert_eq!(rect.center(), exact_pos);
        assert_eq!(exact_pos, sub_pos);

        let _ = run_frame(
            &ctx,
            raw_input_sized(800.0, 600.0, click_at(exact_pos)),
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if ui.button("Action Target").clicked() {
                        clicks += 1;
                    }
                });
            },
        );
        assert_eq!(clicks, 1);

        let _ = run_frame(&ctx, raw_input(right_click_at(exact_pos)), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if ui.button("Action Target").secondary_clicked() {
                    right_clicks += 1;
                }
            });
        });
        assert_eq!(right_clicks, 1);

        let _ = double_click_at(&ctx, exact_pos, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if ui.button("Action Target").double_clicked() {
                    double_clicks += 1;
                }
            });
        });
        assert_eq!(double_clicks, 1);

        let _ = run_frame(&ctx, raw_input(vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.text_edit_singleline(&mut buf).request_focus();
            });
        });
        let _ = run_frame(&ctx, raw_input(vec![text_ev("hi")]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.text_edit_singleline(&mut buf);
            });
        });
        let _ = run_frame(
            &ctx,
            raw_input(vec![key_ev(Key::Escape, Modifiers::NONE)]),
            |ctx| {
                esc_seen = ctx.input(|i| i.key_pressed(Key::Escape));
            },
        );
        assert!(esc_seen);
        assert_eq!(buf, "hi");
    }
}
