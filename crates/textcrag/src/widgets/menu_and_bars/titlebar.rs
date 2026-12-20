//! Unified macOS window titlebar (`34pt` minimum matching standard `menu_bar_h`,
//! expanding smoothly at high UI scale), replacing the in-window Windows/Linux menu bar
//! when `NSApp.mainMenu` is active.

use super::{measure_search_all_chip, paint_search_all_chip};
use crate::theme::{font_ui_medium, ThemePalette};
use crag_core::KeymapRegistry;
use egui::{Pos2, Rect, Sense, Stroke, Ui, Vec2};

/// Minimum macOS unified titlebar height (`34pt`, matching standard `menu_bar_h` without a
/// dummy `NSToolbar`).
pub(crate) const MACOS_TITLEBAR_HEIGHT: f32 = 34.0;

/// Horizontal inset reserved on the left for macOS traffic light buttons when windowed.
const TRAFFIC_LIGHT_INSET_X: f32 = 78.0;

/// Returns the effective macOS unified titlebar height for the active UI scale,
/// keeping at least [`MACOS_TITLEBAR_HEIGHT`] while expanding cleanly at large `ui_font_size`.
pub(crate) fn macos_titlebar_height(pal: &ThemePalette) -> f32 {
    MACOS_TITLEBAR_HEIGHT.max(pal.m.menu_bar_h)
}

/// Borrowed inputs for rendering the unified macOS titlebar.
pub(crate) struct MacTitlebarContext<'a> {
    pub(crate) title: &'a str,
    pub(crate) keymap: &'a KeymapRegistry,
    pub(crate) window_focused: bool,
    pub(crate) is_fullscreen: bool,
    pub(crate) pal: &'a ThemePalette,
}

/// Interactive outcomes emitted by the unified macOS titlebar.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MacTitlebarOutput {
    pub(crate) open_search_all: bool,
    pub(crate) double_clicked: bool,
    pub(crate) start_drag: bool,
    /// Temp-data latch key set when `start_drag` fires; callers that decline the OS drag handoff
    /// (e.g. non-mouse `NSApp.currentEvent` such as trackpad `Pressure`) clear it so the next
    /// `PointerMoved` frame of the same press retries immediately.
    pub(crate) drag_init_id: Option<egui::Id>,
}

/// Renders the unified macOS titlebar with traffic-light clearance on the left,
/// centered ellipsized window title, right-aligned `Search All...` quick-trigger pill,
/// and native drag-to-move / double-click interaction when windowed.
pub(crate) fn show_macos_titlebar(ui: &mut Ui, ctx: &MacTitlebarContext<'_>) -> MacTitlebarOutput {
    let mut out = MacTitlebarOutput::default();
    let pal = ctx.pal;
    let bar_rect = ui.max_rect();

    // Subtle 1px bottom hairline separating titlebar chrome from content
    ui.painter().line_segment(
        [
            Pos2::new(bar_rect.min.x, bar_rect.max.y - 0.5),
            Pos2::new(bar_rect.max.x, bar_rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );

    let left_inset = if ctx.is_fullscreen {
        14.0
    } else {
        TRAFFIC_LIGHT_INSET_X
    };
    let right_inset = (12.0 * pal.m.scale).round();

    // Compute right-aligned Search All quick-trigger chip bounds first so the drag region
    // and centered title never overlap the interactive chip.
    let chip = measure_search_all_chip(ui, ctx.keymap, bar_rect.height(), pal);
    let show_chip = bar_rect.width() > left_inset + right_inset + chip.width + 180.0;
    let chip_rect = show_chip.then(|| {
        let min_x = (bar_rect.max.x - right_inset - chip.width).round();
        let min_y = (bar_rect.center().y - chip.height * 0.5).round();
        Rect::from_min_size(Pos2::new(min_x, min_y), Vec2::new(chip.width, chip.height))
    });

    // Interactive drag / double-click background spanning the titlebar excluding the chip
    let drag_max_x = chip_rect.map_or(bar_rect.max.x - right_inset, |r| r.min.x - 8.0);
    if drag_max_x > bar_rect.min.x + left_inset {
        let drag_rect = Rect::from_min_max(
            Pos2::new(bar_rect.min.x + left_inset, bar_rect.min.y),
            Pos2::new(drag_max_x, bar_rect.max.y - 1.0),
        );
        let drag_resp = ui.interact(
            drag_rect,
            ui.scope_id().with("macos_titlebar_drag"),
            Sense::click_and_drag(),
        );
        // Track per-press drag initiation so a stationary long-press (where egui fires
        // `drag_started_by` without pointer motion) never triggers a spurious drag, while
        // moving the pointer afterward during the same press still initiates a single drag.
        let drag_init_id = drag_resp.id.with("drag_initiated");
        let new_press = ui.input(|i| i.pointer.primary_pressed());
        if new_press || !drag_resp.dragged_by(egui::PointerButton::Primary) {
            ui.ctx().data_mut(|d| d.insert_temp(drag_init_id, false));
        }
        if !ctx.is_fullscreen && drag_resp.dragged_by(egui::PointerButton::Primary) {
            let drag_initiated = ui
                .ctx()
                .data(|d| d.get_temp::<bool>(drag_init_id).unwrap_or(false));
            if !drag_initiated {
                let pointer_moved = ui.input(|i| {
                    i.pointer.delta().length_sq() > 0.0
                        || i.events
                            .iter()
                            .any(|e| matches!(e, egui::Event::PointerMoved(_)))
                });
                if pointer_moved {
                    ui.ctx().data_mut(|d| d.insert_temp(drag_init_id, true));
                    out.start_drag = true;
                    out.drag_init_id = Some(drag_init_id);
                }
            }
        }
        if !ctx.is_fullscreen && drag_resp.double_clicked_by(egui::PointerButton::Primary) {
            out.double_clicked = true;
        }
    }

    // Centered native macOS window title (truncated cleanly with ellipsis inside the safe zone)
    let safe_left = bar_rect.min.x + left_inset + 8.0;
    let safe_right = drag_max_x - 8.0;
    let max_title_w = (safe_right - safe_left).max(0.0);
    if max_title_w > 24.0 && !ctx.title.is_empty() {
        let title_col = if ctx.window_focused {
            pal.text_primary
        } else {
            pal.text_muted
        };
        let title_font = font_ui_medium(pal.m.font_sm);
        let mut job = egui::text::LayoutJob::single_section(
            ctx.title.to_owned(),
            egui::text::TextFormat::simple(title_font, title_col),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(max_title_w);
        let title_g = ui.painter().layout_job(job);
        let ideal_x = (bar_rect.center().x - title_g.size().x * 0.5).round();
        let clamped_x = ideal_x.min(safe_right - title_g.size().x).max(safe_left);
        let title_y = (bar_rect.center().y - title_g.size().y * 0.5).round();
        let clip = Rect::from_min_max(
            Pos2::new(safe_left, bar_rect.min.y),
            Pos2::new(safe_right, bar_rect.max.y - 1.0),
        );
        ui.painter()
            .with_clip_rect(clip)
            .galley(Pos2::new(clamped_x, title_y), title_g, title_col);
    }

    // Right-aligned Search All quick-trigger chip
    if let Some(rect) = chip_rect {
        let resp = ui.interact(
            rect,
            ui.scope_id().with("macos_titlebar_search_all"),
            Sense::click(),
        );
        if paint_search_all_chip(ui, rect, resp, chip, pal) {
            out.open_search_all = true;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{click_at, find_text_pos, make_ctx, raw_input_sized, run_frame_ui};
    use crag_core::{KeymapPreset, ThemeKind};
    use std::collections::HashMap;

    fn render_titlebar(
        ctx: &egui::Context,
        input: egui::RawInput,
        title: &str,
        keymap: &KeymapRegistry,
        is_fullscreen: bool,
        pal: &ThemePalette,
    ) -> (egui::FullOutput, MacTitlebarOutput) {
        run_frame_ui(ctx, input, |ui| {
            let mut res = MacTitlebarOutput::default();
            egui::Panel::top("macos_titlebar")
                .exact_size(macos_titlebar_height(pal))
                .frame(egui::Frame::NONE.fill(pal.chrome_bg))
                .show(ui, |ui| {
                    res = show_macos_titlebar(
                        ui,
                        &MacTitlebarContext {
                            title,
                            keymap,
                            window_focused: true,
                            is_fullscreen,
                            pal,
                        },
                    );
                });
            res
        })
    }

    fn root_commands(out: &egui::FullOutput) -> &[egui::ViewportCommand] {
        &out.viewport_output
            .get(&egui::ViewportId::ROOT)
            .expect("root viewport")
            .commands
    }

    #[test]
    fn macos_titlebar_renders_title_and_triggers_search_all_click() {
        let ctx = make_ctx();
        let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
        let keymap =
            KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());

        let (out1, res1) = render_titlebar(
            &ctx,
            raw_input_sized(1200.0, 600.0, vec![]),
            "main.rs — TextCrag",
            &keymap,
            false,
            &pal,
        );
        assert!(!res1.open_search_all);
        assert!(find_text_pos(&out1, "main.rs — TextCrag").is_some());
        let search_pos = find_text_pos(&out1, "Search All...").expect("Search All chip");

        let (_out2, res2) = render_titlebar(
            &ctx,
            raw_input_sized(1200.0, 600.0, click_at(search_pos)),
            "main.rs — TextCrag",
            &keymap,
            false,
            &pal,
        );
        assert!(res2.open_search_all);
    }

    #[test]
    fn macos_titlebar_drag_and_long_press_and_double_click() {
        let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
        let keymap =
            KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());
        let drag_pos = Pos2::new(400.0, 18.0);

        // 1. Immediate click + pointer movement emits `start_drag == true` ONCE
        //    (not on subsequent drag frames, and never directly emits ViewportCommand::StartDrag).
        let ctx_drag = make_ctx();
        let _ = render_titlebar(
            &ctx_drag,
            raw_input_sized(1200.0, 600.0, vec![]),
            "main.rs — TextCrag",
            &keymap,
            false,
            &pal,
        );
        let mut p1 = raw_input_sized(
            1200.0,
            600.0,
            vec![
                egui::Event::PointerMoved(drag_pos),
                egui::Event::PointerButton {
                    pos: drag_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        p1.time = Some(1.0);
        let (out_p1, res_p1) =
            render_titlebar(&ctx_drag, p1, "main.rs — TextCrag", &keymap, false, &pal);
        assert!(!res_p1.start_drag);
        assert!(!root_commands(&out_p1).contains(&egui::ViewportCommand::StartDrag));

        let mut p2 = raw_input_sized(
            1200.0,
            600.0,
            vec![egui::Event::PointerMoved(Pos2::new(
                drag_pos.x + 16.0,
                drag_pos.y,
            ))],
        );
        p2.time = Some(1.05);
        let (out_drag, res_drag) =
            render_titlebar(&ctx_drag, p2, "main.rs — TextCrag", &keymap, false, &pal);
        assert!(
            res_drag.start_drag,
            "pointer drag with motion should emit start_drag == true"
        );
        assert!(
            !root_commands(&out_drag).contains(&egui::ViewportCommand::StartDrag),
            "titlebar must delegate StartDrag through MacTitlebarOutput rather than sending directly"
        );

        // Subsequent drag frame while still held must NOT re-emit start_drag.
        let mut p3 = raw_input_sized(
            1200.0,
            600.0,
            vec![egui::Event::PointerMoved(Pos2::new(
                drag_pos.x + 32.0,
                drag_pos.y,
            ))],
        );
        p3.time = Some(1.10);
        let (_, res_drag_cont) =
            render_titlebar(&ctx_drag, p3, "main.rs — TextCrag", &keymap, false, &pal);
        assert!(
            !res_drag_cont.start_drag,
            "subsequent drag frames within the same press must not re-emit start_drag"
        );

        // Releasing resets drag_initiated so a fresh click+drag emits start_drag again.
        let mut p_rel = raw_input_sized(
            1200.0,
            600.0,
            vec![egui::Event::PointerButton {
                pos: Pos2::new(drag_pos.x + 32.0, drag_pos.y),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        p_rel.time = Some(1.15);
        let (_, res_rel) =
            render_titlebar(&ctx_drag, p_rel, "main.rs — TextCrag", &keymap, false, &pal);
        assert!(!res_rel.start_drag);

        // 2. Stationary hold >0.8s (where egui fires drag_started_by with zero pointer motion)
        //    must NOT emit start_drag, and THEN moving the pointer while still held DOES emit
        //    start_drag == true once.
        let ctx_lp = make_ctx();
        let _ = render_titlebar(
            &ctx_lp,
            raw_input_sized(1200.0, 600.0, vec![]),
            "main.rs — TextCrag",
            &keymap,
            false,
            &pal,
        );
        let mut press_inp = raw_input_sized(
            1200.0,
            600.0,
            vec![
                egui::Event::PointerMoved(drag_pos),
                egui::Event::PointerButton {
                    pos: drag_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        press_inp.time = Some(1.0);
        let (out_press, res_press) = render_titlebar(
            &ctx_lp,
            press_inp,
            "main.rs — TextCrag",
            &keymap,
            false,
            &pal,
        );
        assert!(!res_press.start_drag);
        assert!(!root_commands(&out_press).contains(&egui::ViewportCommand::StartDrag));

        let mut hold_inp = raw_input_sized(1200.0, 600.0, vec![]);
        hold_inp.time = Some(2.5);
        let (out_hold, res_hold) = render_titlebar(
            &ctx_lp,
            hold_inp,
            "main.rs — TextCrag",
            &keymap,
            false,
            &pal,
        );
        assert!(
            !res_hold.start_drag,
            "stationary long-press (>0.8s) must not emit start_drag"
        );
        assert!(!root_commands(&out_hold).contains(&egui::ViewportCommand::StartDrag));

        let mut move_after_hold = raw_input_sized(
            1200.0,
            600.0,
            vec![egui::Event::PointerMoved(Pos2::new(
                drag_pos.x + 14.0,
                drag_pos.y,
            ))],
        );
        move_after_hold.time = Some(2.55);
        let (_, res_move_after_hold) = render_titlebar(
            &ctx_lp,
            move_after_hold,
            "main.rs — TextCrag",
            &keymap,
            false,
            &pal,
        );
        assert!(
            res_move_after_hold.start_drag,
            "moving the pointer after a stationary long-press while still held must emit start_drag"
        );

        let mut move_again = raw_input_sized(
            1200.0,
            600.0,
            vec![egui::Event::PointerMoved(Pos2::new(
                drag_pos.x + 28.0,
                drag_pos.y,
            ))],
        );
        move_again.time = Some(2.60);
        let (_, res_move_again) = render_titlebar(
            &ctx_lp,
            move_again,
            "main.rs — TextCrag",
            &keymap,
            false,
            &pal,
        );
        assert!(
            !res_move_again.start_drag,
            "further pointer movement after drag initiation must not re-emit start_drag"
        );

        // 3. Double-click in windowed mode sets double_clicked = true
        let ctx_dbl = make_ctx();
        let _ = render_titlebar(
            &ctx_dbl,
            raw_input_sized(1200.0, 600.0, vec![]),
            "main.rs — TextCrag",
            &keymap,
            false,
            &pal,
        );
        let mut c1 = raw_input_sized(1200.0, 600.0, click_at(drag_pos));
        c1.time = Some(1.0);
        let _ = render_titlebar(&ctx_dbl, c1, "main.rs — TextCrag", &keymap, false, &pal);
        let mut c2 = raw_input_sized(1200.0, 600.0, click_at(drag_pos));
        c2.time = Some(1.1);
        let (_, res_dbl) =
            render_titlebar(&ctx_dbl, c2, "main.rs — TextCrag", &keymap, false, &pal);
        assert!(res_dbl.double_clicked);
    }

    #[test]
    fn macos_titlebar_fullscreen_disables_drag_and_double_click() {
        let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
        let keymap =
            KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());
        let pos = Pos2::new(400.0, 18.0);

        let ctx = make_ctx();
        let _ = render_titlebar(
            &ctx,
            raw_input_sized(1200.0, 600.0, vec![]),
            "main.rs — TextCrag",
            &keymap,
            true,
            &pal,
        );
        let mut p1 = raw_input_sized(
            1200.0,
            600.0,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        p1.time = Some(1.0);
        let _ = render_titlebar(&ctx, p1, "main.rs — TextCrag", &keymap, true, &pal);
        let mut p2 = raw_input_sized(
            1200.0,
            600.0,
            vec![egui::Event::PointerMoved(Pos2::new(pos.x + 20.0, pos.y))],
        );
        p2.time = Some(1.05);
        let (out_drag, res_drag) =
            render_titlebar(&ctx, p2, "main.rs — TextCrag", &keymap, true, &pal);
        assert!(!res_drag.start_drag);
        assert!(!root_commands(&out_drag).contains(&egui::ViewportCommand::StartDrag));

        let ctx_dbl = make_ctx();
        let _ = render_titlebar(
            &ctx_dbl,
            raw_input_sized(1200.0, 600.0, vec![]),
            "main.rs — TextCrag",
            &keymap,
            true,
            &pal,
        );
        let mut c1 = raw_input_sized(1200.0, 600.0, click_at(pos));
        c1.time = Some(1.0);
        let _ = render_titlebar(&ctx_dbl, c1, "main.rs — TextCrag", &keymap, true, &pal);
        let mut c2 = raw_input_sized(1200.0, 600.0, click_at(pos));
        c2.time = Some(1.1);
        let (_, res_dbl) = render_titlebar(&ctx_dbl, c2, "main.rs — TextCrag", &keymap, true, &pal);
        assert!(!res_dbl.double_clicked);
    }

    #[test]
    fn macos_titlebar_handles_narrow_clamp_high_ui_scale_and_diff_merge_titles() {
        let keymap =
            KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());

        // 1. Narrow clamp hides Search All chip and truncates long title cleanly with ellipsis
        let ctx_narrow = make_ctx();
        let pal_std = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
        let long_title =
            "extremely_long_nested_module_implementation_file_name.rs — TextCragWorkspace";
        let (out_narrow, _) = render_titlebar(
            &ctx_narrow,
            raw_input_sized(300.0, 600.0, vec![]),
            long_title,
            &keymap,
            false,
            &pal_std,
        );
        assert!(
            find_text_pos(&out_narrow, "Search All...").is_none(),
            "Search All chip must hide cleanly on narrow windows"
        );
        let elided_title = out_narrow.shapes.iter().any(|cs| {
            fn visit(shape: &egui::Shape, needle: &str) -> bool {
                match shape {
                    egui::Shape::Text(ts) => {
                        ts.galley.text() == needle
                            && ts.galley.elided
                            && ts
                                .galley
                                .rows
                                .first()
                                .and_then(|r| r.glyphs.last())
                                .is_some_and(|g| g.chr == '…')
                            && ts.galley.size().x <= 200.0
                    }
                    egui::Shape::Vec(v) => v.iter().any(|s| visit(s, needle)),
                    _ => false,
                }
            }
            visit(&cs.shape, long_title)
        });
        assert!(
            elided_title,
            "Overlong title should elide with '…' and fit inside narrow safe width"
        );

        // 2. Small/default UI scales clamp to 34pt while larger scales match `menu_bar_h`
        assert_eq!(MACOS_TITLEBAR_HEIGHT, 34.0);
        let pal_small = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 12.0);
        let pal_default = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
        assert_eq!(macos_titlebar_height(&pal_small), MACOS_TITLEBAR_HEIGHT);
        assert_eq!(macos_titlebar_height(&pal_default), MACOS_TITLEBAR_HEIGHT);
        assert_eq!(macos_titlebar_height(&pal_std), pal_std.m.menu_bar_h);
        let pal_big = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 24.0);
        assert_eq!(macos_titlebar_height(&pal_big), pal_big.m.menu_bar_h);
        assert!(
            macos_titlebar_height(&pal_big) > MACOS_TITLEBAR_HEIGHT,
            "Titlebar height should scale above 34px at ui_font_size = 24.0"
        );
        let ctx_big = make_ctx();
        let (out_big, _) = render_titlebar(
            &ctx_big,
            raw_input_sized(1400.0, 800.0, vec![]),
            "Diff: left.rs ↔ right.rs — TextCrag",
            &keymap,
            false,
            &pal_big,
        );
        assert!(find_text_pos(&out_big, "Diff: left.rs ↔ right.rs — TextCrag").is_some());
        let chip_pos = find_text_pos(&out_big, "Search All...").expect("scaled Search All chip");
        assert!(
            chip_pos.y > 0.0 && chip_pos.y < macos_titlebar_height(&pal_big),
            "Scaled Search All chip center {chip_pos:?} must stay inside titlebar height {}",
            macos_titlebar_height(&pal_big)
        );

        // 3. Merge tab title renders cleanly
        let (out_merge, _) = render_titlebar(
            &ctx_big,
            raw_input_sized(1400.0, 800.0, vec![]),
            "Merge: conflict.rs",
            &keymap,
            false,
            &pal_big,
        );
        assert!(find_text_pos(&out_merge, "Merge: conflict.rs").is_some());
    }

    #[test]
    fn macos_titlebar_declined_drag_handoff_retries_when_latch_cleared() {
        let ctx = make_ctx();
        let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
        let keymap =
            KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &HashMap::new());

        let _ = render_titlebar(
            &ctx,
            raw_input_sized(1200.0, 800.0, vec![]),
            "main.rs",
            &keymap,
            false,
            &pal,
        );

        let p0 = Pos2::new(320.0, 16.0);
        let p1 = Pos2::new(348.0, 16.0);
        let p2 = Pos2::new(376.0, 16.0);
        let (_, res0) = render_titlebar(
            &ctx,
            raw_input_sized(
                1200.0,
                800.0,
                vec![
                    egui::Event::PointerMoved(p0),
                    egui::Event::PointerButton {
                        pos: p0,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            ),
            "main.rs",
            &keymap,
            false,
            &pal,
        );
        assert!(!res0.start_drag);

        // First motion emits start_drag + drag_init_id; simulate AppKit declining due to a
        // non-mouse currentEvent (e.g. Force Touch trackpad Pressure) by clearing the latch
        // WITHOUT calling ctx.stop_dragging().
        let (_, res1) = render_titlebar(
            &ctx,
            raw_input_sized(1200.0, 800.0, vec![egui::Event::PointerMoved(p1)]),
            "main.rs",
            &keymap,
            false,
            &pal,
        );
        assert!(res1.start_drag);
        let latch_id = res1
            .drag_init_id
            .expect("drag_init_id when start_drag fires");
        ctx.data_mut(|d| d.insert_temp(latch_id, false));

        // Next PointerMoved frame of the same press must immediately retry start_drag.
        let (_, res2) = render_titlebar(
            &ctx,
            raw_input_sized(1200.0, 800.0, vec![egui::Event::PointerMoved(p2)]),
            "main.rs",
            &keymap,
            false,
            &pal,
        );
        assert!(
            res2.start_drag,
            "clearing drag_init_id on a declined OS handoff must allow immediate retry on next move"
        );
    }
}
