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
pub(crate) fn raw_input_sized(width: f32, height: f32, mut events: Vec<Event>) -> RawInput {
    let has_mods_event = events
        .iter()
        .any(|ev| matches!(ev, Event::ModifiersChanged(_)));
    if !events.is_empty() && !has_mods_event {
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
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
        focused: true,
        time: Some(next_test_time(0.02)),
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

fn sync_frame_modifiers(ctx: &egui::Context, raw: &mut RawInput) {
    if raw
        .events
        .iter()
        .any(|ev| matches!(ev, Event::ModifiersChanged(_)))
    {
        return;
    }
    let desired = raw
        .events
        .iter()
        .find_map(|ev| match ev {
            Event::Key { modifiers, .. }
            | Event::PointerButton { modifiers, .. }
            | Event::MouseWheel { modifiers, .. } => Some(*modifiers),
            _ => None,
        })
        .unwrap_or(Modifiers::NONE);
    if ctx.input(|i| i.modifiers) != desired {
        raw.events.insert(0, Event::ModifiersChanged(desired));
    }
}

/// Executes one headless `egui` pass with `raw` input and returns `(FullOutput, R)`.
pub(crate) fn run_frame<R>(
    ctx: &egui::Context,
    mut raw: RawInput,
    mut f: impl FnMut(&egui::Context) -> R,
) -> (FullOutput, R) {
    sync_frame_modifiers(ctx, &mut raw);
    let mut res = None;
    let mut full = ctx.run_pass(raw, |c| {
        res = Some(f(c));
    });
    full.textures_delta.clear();
    (full, res.expect("egui frame closure always runs"))
}

/// Executes one headless `egui` UI frame with `raw` input and returns `(FullOutput, R)`.
pub(crate) fn run_frame_ui<R>(
    ctx: &egui::Context,
    mut raw: RawInput,
    mut f: impl FnMut(&mut egui::Ui) -> R,
) -> (FullOutput, R) {
    sync_frame_modifiers(ctx, &mut raw);
    let mut res = None;
    let mut full = ctx.run_ui(raw, |ui| {
        res = Some(f(ui));
    });
    full.textures_delta.clear();
    (full, res.expect("egui frame closure always runs"))
}

/// Discards unapplied `TexturesDelta` entries on headless `egui 0.38` outputs so `Drop` does not
/// trip `epaint`'s `debug_assert!`.
pub(crate) fn discard_textures(mut out: FullOutput) -> FullOutput {
    out.textures_delta.clear();
    out
}

/// Executes two rapid primary clicks across consecutive UI frames at `pos` so `egui`
/// recognizes a double-click, returning the second frame's `(FullOutput, R)`.
#[cfg(test)]
pub(crate) fn double_click_at_ui<R>(
    ctx: &egui::Context,
    pos: Pos2,
    mut f: impl FnMut(&mut egui::Ui) -> R,
) -> (FullOutput, R) {
    let _ = next_test_time(1.0);
    let _ = run_frame_ui(ctx, raw_input(click_at(pos)), &mut f);
    run_frame_ui(ctx, raw_input(click_at(pos)), f)
}

/// Applies `CREATE_NO_WINDOW` on Windows so spawned test subprocesses never flash a console
/// window or steal desktop focus.
pub(crate) fn apply_no_window(_cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        _cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Builds a non-interactive `git` [`std::process::Command`] that suppresses Windows console
/// window creation (`CREATE_NO_WINDOW`) and terminal prompts (`GIT_TERMINAL_PROMPT=0`).
pub(crate) fn git_cmd() -> std::process::Command {
    let mut cmd = std::process::Command::new("git");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    apply_no_window(&mut cmd);
    cmd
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

        let (out, ()) = run_frame_ui(&ctx, raw_input(vec![]), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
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

        let _ = run_frame_ui(
            &ctx,
            raw_input_sized(800.0, 600.0, click_at(exact_pos)),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    if ui.button("Action Target").clicked() {
                        clicks += 1;
                    }
                });
            },
        );
        assert_eq!(clicks, 1);

        let _ = run_frame_ui(&ctx, raw_input(right_click_at(exact_pos)), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                if ui.button("Action Target").secondary_clicked() {
                    right_clicks += 1;
                }
            });
        });
        assert_eq!(right_clicks, 1);

        let _ = double_click_at_ui(&ctx, exact_pos, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                if ui.button("Action Target").double_clicked() {
                    double_clicks += 1;
                }
            });
        });
        assert_eq!(double_clicks, 1);

        let _ = run_frame_ui(&ctx, raw_input(vec![]), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.text_edit_singleline(&mut buf).request_focus();
            });
        });
        let _ = run_frame_ui(&ctx, raw_input(vec![text_ev("hi")]), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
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

    #[test]
    fn subprocess_commands_suppress_console_windows_and_test_binary_uses_console_subsystem() {
        let mut cmd = git_cmd();
        assert_eq!(cmd.get_program(), "git");
        assert!(
            cmd.get_envs()
                .any(|(k, v)| k == "GIT_TERMINAL_PROMPT" && v == Some(std::ffi::OsStr::new("0"))),
            "git_cmd() must disable interactive git terminal prompts"
        );
        let out = cmd.arg("--version").output().expect("run git --version");
        assert!(
            out.status.success(),
            "git --version failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        #[cfg(windows)]
        {
            const IMAGE_SUBSYSTEM_WINDOWS_CUI: u16 = 3;
            let exe = std::env::current_exe().expect("current test exe path");
            let bytes = std::fs::read(&exe).expect("read current test exe");
            assert_eq!(&bytes[0..2], b"MZ", "expected DOS MZ header");
            let e_lfanew = u32::from_le_bytes(
                bytes[0x3C..0x40]
                    .try_into()
                    .expect("e_lfanew bytes in PE header"),
            ) as usize;
            assert_eq!(
                &bytes[e_lfanew..e_lfanew + 4],
                b"PE\0\0",
                "expected PE signature"
            );
            let opt = e_lfanew + 24;
            let magic = u16::from_le_bytes(bytes[opt..opt + 2].try_into().expect("PE magic bytes"));
            assert!(
                magic == 0x010B || magic == 0x020B,
                "unexpected PE optional header magic: 0x{magic:04X}"
            );
            let subsystem = u16::from_le_bytes(
                bytes[opt + 68..opt + 70]
                    .try_into()
                    .expect("PE subsystem bytes"),
            );
            assert_eq!(
                subsystem, IMAGE_SUBSYSTEM_WINDOWS_CUI,
                "textcrag test binary must use console subsystem (3) so child processes do not pop up windows"
            );
        }

        // Guard against future unguarded `Command::new(...)` calls anywhere under `crates/`.
        let workspace_crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates/ directory");
        let mut stack = vec![workspace_crates.to_path_buf()];
        let mut rs_files = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("read crates dir") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension() == Some(std::ffi::OsStr::new("rs")) {
                    rs_files.push(path);
                }
            }
        }
        assert!(
            !rs_files.is_empty(),
            "expected workspace Rust source files under {}",
            workspace_crates.display()
        );

        let needle = concat!("Command::", "new(");
        let mut unguarded = Vec::new();
        for file in rs_files {
            let content = std::fs::read_to_string(&file).expect("read source file");
            let lines: Vec<&str> = content.lines().collect();
            for (idx, line) in lines.iter().enumerate() {
                let trimmed = line.trim();
                if trimmed.starts_with("//") || !trimmed.contains(needle) {
                    continue;
                }
                let end = (idx + 20).min(lines.len());
                let guarded = lines[idx..end].iter().any(|next| {
                    next.contains("apply_no_window") || next.contains("CREATE_NO_WINDOW")
                });
                if !guarded {
                    unguarded.push(format!("{}:{}: {}", file.display(), idx + 1, trimmed));
                }
            }
        }
        assert!(
            unguarded.is_empty(),
            "Found Command::new call sites missing apply_no_window / CREATE_NO_WINDOW:\n{}",
            unguarded.join("\n")
        );
    }
}
