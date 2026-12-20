use super::super::model::{format_macos_window_title, macos_window_title_matches, MacMenuCommand};
use crate::app::{init_app_context, TextCragApp};
use crate::test_support::{click_at, find_text_pos, make_ctx, raw_input_sized, run_frame_ui};
use crag_core::{ActionId, AppConfig};
use std::path::Path;

#[test]
fn macos_native_chrome_syncs_menu_title_and_dirty_on_same_frame_as_popups_and_actions() {
    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut cfg = AppConfig {
        keymap_onboarded: true,
        ..AppConfig::default()
    };
    cfg.custom_shortcuts
        .insert(format!("{:?}", ActionId::ExitApp), "Cmd+Shift+Q".into());
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.runtime.native_menu_bar_active = true;

    let bid = app
        .workspace
        .vfs
        .new_untitled("initial.rs", "fn main() {}\n");
    app.open_buffer_in_active_group(bid);

    // Warm up two steady frames so initial menu/title/dirty sync settles.
    for _ in 0..2 {
        let _ = run_frame_ui(&ctx, raw_input_sized(1280.0, 820.0, vec![]), |ui| {
            app.render_frame(ui);
        });
    }
    assert_eq!(app.runtime.last_macos_title.as_deref(), Some("initial.rs"));
    assert_eq!(app.runtime.last_macos_document_edited, Some(false));
    let syncs_steady = app.runtime.macos_menu.sync_apply_count();

    // 1. Mutating keymap inside `render_all_popups` (clicking "Reset Custom" in Settings -> Keymap)
    //    must rebuild `macos_menu` on the SAME frame (zero 1-frame staleness).
    app.modals.settings_dialog.open = true;
    app.modals.settings_dialog.section = crate::popups::settings_dialog::SettingsSection::Keymap;
    let _ = run_frame_ui(&ctx, raw_input_sized(1400.0, 900.0, vec![]), |ui| {
        app.render_frame(ui);
    });
    let (out_settings, ()) = run_frame_ui(&ctx, raw_input_sized(1400.0, 900.0, vec![]), |ui| {
        app.render_frame(ui);
    });
    let syncs_before_reset = app.runtime.macos_menu.sync_apply_count();
    let reset_pos =
        find_text_pos(&out_settings, "Reset Custom").expect("Reset Custom button in Keymap tab");
    let _ = run_frame_ui(
        &ctx,
        raw_input_sized(1400.0, 900.0, click_at(reset_pos)),
        |ui| {
            app.render_frame(ui);
        },
    );
    assert!(app.cfg.custom_shortcuts.is_empty());
    assert_eq!(
        app.runtime.macos_menu.sync_apply_count(),
        syncs_before_reset + 1,
        "Settings -> Keymap Reset Custom must sync macOS menu on the exact same frame"
    );
    app.modals.settings_dialog.open = false;
    let _ = run_frame_ui(&ctx, raw_input_sized(1280.0, 820.0, vec![]), |ui| {
        app.render_frame(ui);
    });

    // 2. Dispatching a menu-checked toggle via `execute_action` syncs `macos_menu` on the SAME frame.
    let syncs_before_toggle = app.runtime.macos_menu.sync_apply_count();
    let wrap_before = app.cfg.soft_wrap;
    app.runtime
        .macos_menu
        .push_test_command(MacMenuCommand::Action(ActionId::ToggleSoftWrap));
    let _ = run_frame_ui(&ctx, raw_input_sized(1280.0, 820.0, vec![]), |ui| {
        app.render_frame(ui);
    });
    assert_ne!(app.cfg.soft_wrap, wrap_before);
    assert_eq!(
        app.runtime.macos_menu.sync_apply_count(),
        syncs_before_toggle + 1,
        "execute_action(ToggleSoftWrap) must sync macOS menu on the exact same frame"
    );
    assert!(app.runtime.macos_menu.sync_apply_count() > syncs_steady);

    // 3. Opening a new tab via `execute_action` updates `last_macos_title` AND requests an immediate
    //    repaint on the SAME frame so the painted egui titlebar catches up without waiting for input.
    app.runtime
        .macos_menu
        .push_test_command(MacMenuCommand::Action(ActionId::NewFile));
    let (out_new, ()) = run_frame_ui(&ctx, raw_input_sized(1280.0, 820.0, vec![]), |ui| {
        app.render_frame(ui);
    });
    assert_ne!(
        app.runtime.last_macos_title.as_deref(),
        Some("initial.rs"),
        "execute_action(NewFile) must sync macOS window title on the exact same frame"
    );
    let repaint_after_new = out_new
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("root viewport")
        .repaint_delay;
    assert_eq!(
        repaint_after_new,
        std::time::Duration::ZERO,
        "changing window title after render_top_bars must request an immediate repaint"
    );

    // 4. Editing via `execute_action` updates `last_macos_document_edited` on the SAME frame.
    app.runtime
        .macos_menu
        .push_test_command(MacMenuCommand::Action(ActionId::DuplicateLineOrSelection));
    let (out_dirty, ()) = run_frame_ui(&ctx, raw_input_sized(1280.0, 820.0, vec![]), |ui| {
        app.render_frame(ui);
    });
    assert_eq!(
        app.runtime.last_macos_document_edited,
        Some(true),
        "mutating buffer in execute_action must sync documentEdited on the exact same frame"
    );
    let repaint_after_dirty = out_dirty
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("root viewport")
        .repaint_delay;
    assert_eq!(repaint_after_dirty, std::time::Duration::ZERO);
}

#[test]
fn macos_window_title_matches_agrees_with_format_for_all_combinations() {
    let proj = Path::new("/tmp/TextCrag");
    for (root, title) in [
        (Some(proj), Some("main.rs")),
        (Some(proj), Some("  padded.rs  ")),
        (Some(proj), Some("   ")),
        (Some(proj), None),
        (None, Some("Diff: a.rs")),
        (None, None),
    ] {
        let formatted = format_macos_window_title(root, title);
        assert!(macos_window_title_matches(&formatted, root, title));
        assert!(!macos_window_title_matches(
            &format!("{formatted}!"),
            root,
            title
        ));
    }
}

#[test]
fn macos_titlebar_drag_recovers_after_omitted_mouseup_for_hover_and_second_drag() {
    let ctx = make_ctx();
    let cfg = AppConfig {
        keymap_onboarded: true,
        ..AppConfig::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.runtime.native_menu_bar_active = true;

    let run_with_hook = |app: &mut TextCragApp,
                         mut raw: egui::RawInput,
                         hw_primary_down: bool|
     -> egui::FullOutput {
        app.reconcile_pending_macos_drag_release(&ctx, &mut raw, hw_primary_down);
        let (out, ()) = run_frame_ui(&ctx, raw, |ui| {
            app.render_frame(ui);
        });
        out
    };

    // Warm up layout
    let _ = run_with_hook(&mut app, raw_input_sized(1280.0, 820.0, vec![]), false);

    // Drag #1 on unified titlebar (y = 16 inside 34pt titlebar, left of Search All chip)
    let p1 = egui::Pos2::new(400.0, 16.0);
    let p2 = egui::Pos2::new(428.0, 16.0);
    let _ = run_with_hook(
        &mut app,
        raw_input_sized(
            1280.0,
            820.0,
            vec![
                egui::Event::PointerMoved(p1),
                egui::Event::PointerButton {
                    pos: p1,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        ),
        true,
    );
    let _ = run_with_hook(
        &mut app,
        raw_input_sized(1280.0, 820.0, vec![egui::Event::PointerMoved(p2)]),
        true,
    );
    assert!(
        app.runtime.pending_macos_drag_release,
        "handing off titlebar drag must arm omitted-mouseUp reconciliation"
    );
    assert!(
        ctx.dragged_id().is_none(),
        "ctx.stop_dragging() must clear egui dragged widget immediately on OS drag handoff"
    );

    // Simulate AppKit consuming mouseUp: no PointerButton release event arrives; hardware button is up.
    // Moving pointer afterward must inject synthetic release and restore pointer_down == false.
    let _ = run_with_hook(
        &mut app,
        raw_input_sized(
            1280.0,
            820.0,
            vec![egui::Event::PointerMoved(egui::Pos2::new(450.0, 16.0))],
        ),
        false,
    );
    assert!(!app.runtime.pending_macos_drag_release);
    assert!(
        !ctx.input(|i| i.pointer.primary_down()),
        "synthetic release must clear stuck primary_down so hover & tooltips work again"
    );

    // Drag #2 immediately after synthetic release (realistic 2-frame press then move)
    let p3 = egui::Pos2::new(460.0, 16.0);
    let p4 = egui::Pos2::new(492.0, 16.0);
    let _ = run_with_hook(
        &mut app,
        raw_input_sized(
            1280.0,
            820.0,
            vec![
                egui::Event::PointerMoved(p3),
                egui::Event::PointerButton {
                    pos: p3,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        ),
        true,
    );
    let _ = run_with_hook(
        &mut app,
        raw_input_sized(1280.0, 820.0, vec![egui::Event::PointerMoved(p4)]),
        true,
    );
    assert!(
        app.runtime.pending_macos_drag_release,
        "second consecutive titlebar drag must re-arm and initiate cleanly"
    );
    assert!(ctx.dragged_id().is_none());

    // Drag #3 arriving directly with a new press and ZERO intermediate hover/release frame
    // (AppKit swallowed drag #2's mouseUp and the user immediately started drag #3).
    let p5 = egui::Pos2::new(500.0, 16.0);
    let p6 = egui::Pos2::new(534.0, 16.0);
    let _ = run_with_hook(
        &mut app,
        raw_input_sized(
            1280.0,
            820.0,
            vec![
                egui::Event::PointerMoved(p5),
                egui::Event::PointerButton {
                    pos: p5,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        ),
        true,
    );
    assert!(
        !app.runtime.pending_macos_drag_release,
        "new press after omitted mouseUp must consume prior pending drag release"
    );
    let _ = run_with_hook(
        &mut app,
        raw_input_sized(1280.0, 820.0, vec![egui::Event::PointerMoved(p6)]),
        true,
    );
    assert!(
        app.runtime.pending_macos_drag_release,
        "back-to-back drag with zero intermediate hover frames must still inject prior release and trigger drag"
    );
    assert!(ctx.dragged_id().is_none());
}
