use super::*;
use crag_core::ThemeKind;
use egui::{Event, Key, Modifiers, PointerButton, RawInput};

fn dark_pal() -> ThemePalette {
    ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0)
}

fn light_pal() -> ThemePalette {
    ThemePalette::for_theme(ThemeKind::LimestoneLight, 15.0)
}

fn raw(mut events: Vec<Event>) -> RawInput {
    if !events.is_empty() {
        let modifiers = events
            .iter()
            .find_map(|ev| match ev {
                Event::Key { modifiers, .. } | Event::PointerButton { modifiers, .. } => {
                    Some(*modifiers)
                }
                _ => None,
            })
            .unwrap_or(Modifiers::NONE);
        events.insert(0, Event::ModifiersChanged(modifiers));
    }
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
        focused: true,
        events,
        ..Default::default()
    }
}

fn settle<R>(ctx: &egui::Context, mut f: impl FnMut(&egui::Context) -> R) -> (egui::FullOutput, R) {
    for _ in 0..3 {
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |c| {
            let _ = f(c);
        }));
    }
    let mut res = None;
    let full = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |c| {
        res = Some(f(c));
    }));
    (full, res.unwrap())
}

fn key_ev(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn click_evs(pos: Pos2) -> Vec<Event> {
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

fn collect_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<(String, Rect)>) {
    fn visit(s: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match s {
            egui::Shape::Text(ts) => {
                out.push((
                    ts.galley.text().to_string(),
                    Rect::from_min_size(ts.pos, ts.galley.size()),
                ));
            }
            egui::Shape::Vec(v) => {
                for x in v {
                    visit(x, out);
                }
            }
            _ => {}
        }
    }
    for cs in shapes {
        visit(&cs.shape, out);
    }
}

fn find_exact(full: &egui::FullOutput, exact: &str) -> Option<Pos2> {
    let mut list = Vec::new();
    collect_texts(&full.shapes, &mut list);
    list.into_iter()
        .find(|(t, _)| t == exact)
        .map(|(_, r)| r.center())
}

#[test]
fn helpers_header_and_search_box_cover_all_variants() {
    let ctx = crate::theme::test_egui_ctx();
    let lpal = light_pal();
    let dpal = dark_pal();
    let mut query = String::new();
    let mut req_focus = true;

    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            paint_popup_header(ui, "Light Header", "Ctrl+L", &lpal);
            paint_popup_header(ui, "Dark Header", "", &dpal);
            let _ = popup_search_box(ui, &mut query, "Search...", &mut req_focus, "s1", &dpal);
        });
    }));
    assert!(!req_focus);
    // Second frame with focus on search box exercises `focused == true` border color
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = popup_search_box(ui, &mut query, "Search...", &mut req_focus, "s1", &dpal);
        });
    }));
}

#[test]
fn about_dialog_copy_close_and_escape() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = dark_pal();
    let mut dlg = AboutDialog::default();
    let mut copied = None;

    // Closed dialog returns None
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(vec![]), |ctx| copied = dlg.show(ctx, &pal)),
    );
    assert!(copied.is_none());

    // Open main view -> click Copy
    dlg.open = true;
    let (f_main, _) = settle(&ctx, |ctx| dlg.show(ctx, &pal));
    assert!(dlg.last_window_rect.is_some());
    let copy_pos = find_exact(&f_main, "Copy").expect("Copy button");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(copy_pos)), |ctx| copied = dlg.show(ctx, &pal)),
    );
    assert!(copied.as_deref().is_some_and(|s| s.contains("TextCrag")
        && s.contains("MIT")
        && s.contains("https://github.com/nathanlrivera/TextCrag")));

    // Escape closes dialog
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape)]),
        |ctx| {
            copied = dlg.show(ctx, &pal);
        },
    ));
    assert!(!dlg.open);

    // Close button closes dialog
    dlg.open = true;
    let (f_m2, _) = settle(&ctx, |ctx| dlg.show(ctx, &pal));
    let close_m = find_exact(&f_m2, "Close").expect("Main Close button");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(close_m)), |ctx| copied = dlg.show(ctx, &pal)),
    );
    assert!(!dlg.open);
}

fn header_close_button_center(win_rect: Rect, pal: &ThemePalette) -> Pos2 {
    let btn_sz = (pal.m.header_h - 8.0).clamp(18.0, 26.0);
    Pos2::new(
        win_rect.max.x - 10.0 - btn_sz * 0.5,
        win_rect.min.y + pal.m.header_h * 0.5,
    )
}

#[test]
fn about_dialog_header_close_button_closes_dialog() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = dark_pal();
    let mut dlg = AboutDialog {
        open: true,
        last_window_rect: None,
    };

    let _ = settle(&ctx, |ctx| dlg.show(ctx, &pal));
    let win_rect = dlg.last_window_rect.expect("AboutDialog window rect");
    let close_x = header_close_button_center(win_rect, &pal);

    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(close_x)), |ctx| {
        let _ = dlg.show(ctx, &pal);
    }));
    assert!(
        !dlg.open,
        "Clicking the header '×' button on AboutDialog must close the dialog"
    );
}

#[test]
fn modal_dialog_chrome_handles_escape_header_close_and_footer_buttons() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = dark_pal();

    let render_modal = |ctx: &egui::Context| {
        ModalDialog::new("test_confirm_modal", "Confirm Action", 420.0).show(ctx, &pal, |ui| {
            ui.label("Proceed with operation?");
            paint_modal_footer(ui, |ui| {
                let mut choice = None;
                if crate::theme::dialog_button(ui, "Cancel", false, &pal).clicked() {
                    choice = Some("cancel");
                }
                if crate::theme::dialog_button(ui, "Confirm", true, &pal).clicked() {
                    choice = Some("confirm");
                }
                choice
            })
        })
    };

    let (full, settled_outcome) = settle(&ctx, render_modal);
    assert!(!settled_outcome.dismissed);
    assert_eq!(settled_outcome.inner, Some(None));
    let win_rect = settled_outcome
        .window_rect
        .expect("ModalDialog window rect");
    assert!(ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .any(|lid| lid.order == egui::Order::Foreground)
    }));

    // Clicking Confirm footer button returns its choice
    let confirm_pos = find_exact(&full, "Confirm").expect("Confirm button");
    let mut confirm_outcome = None;
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(confirm_pos)), |ctx| {
            confirm_outcome = Some(render_modal(ctx));
        }));
    let confirm_outcome = confirm_outcome.unwrap();
    assert!(!confirm_outcome.dismissed);
    assert_eq!(confirm_outcome.inner, Some(Some("confirm")));

    // Clicking header '×' close button marks outcome.dismissed
    let close_x = header_close_button_center(win_rect, &pal);
    let mut close_x_outcome = None;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(close_x)), |ctx| {
        close_x_outcome = Some(render_modal(ctx));
    }));
    assert!(close_x_outcome.unwrap().dismissed);

    // Pressing Escape marks outcome.dismissed
    let mut esc_outcome = None;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape)]),
        |ctx| {
            esc_outcome = Some(render_modal(ctx));
        },
    ));
    assert!(esc_outcome.unwrap().dismissed);
}

#[test]
fn paint_popup_header_uses_aaa_row_muted_fg_for_hint_in_high_contrast() {
    let ctx = crate::theme::test_egui_ctx();
    let hc_pal = ThemePalette::for_theme(ThemeKind::HighContrast, 14.0);
    let out = crate::test_support::discard_textures(ctx.run_ui(raw(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = paint_popup_header(ui, "Test Popup", "Esc", &hc_pal);
        });
    }));
    let esc_color = out.shapes.iter().find_map(|cs| {
        fn walk(s: &egui::Shape, needle: &str) -> Option<Color32> {
            match s {
                egui::Shape::Text(ts) if ts.galley.text() == needle => ts
                    .galley
                    .job
                    .sections
                    .first()
                    .map(|sec| sec.format.color)
                    .or(Some(ts.fallback_color)),
                egui::Shape::Vec(v) => v.iter().find_map(|c| walk(c, needle)),
                _ => None,
            }
        }
        walk(&cs.shape, "Esc")
    });
    assert_eq!(
        esc_color,
        Some(hc_pal.row_muted_fg(true, true)),
        "High Contrast popup header hint must use AAA row_muted_fg(true, true)"
    );
}
