use super::super::menu_bar::top_menu_bar_button;
use super::*;
use crag_core::{
    ActionId, AppConfig, BufferId, FileEncoding, KeymapPreset, KeymapRegistry, LineEnding,
    TextBuffer, ThemeKind,
};
use egui::{Event, Modifiers, RawInput, Rect};
use std::path::PathBuf;
#[test]
fn menu_helpers_render_hover_and_click() {
    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 500.0));
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);

    let run = |events: Vec<Event>| -> (bool, bool, bool, egui::FullOutput) {
        let mut r1 = false;
        let mut r2 = false;
        let mut r3 = false;
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    // Also test top_menu_bar_button with non-zero mnemonic index
                    egui::MenuBar::new().ui(ui, |ui| {
                        top_menu_bar_button(ui, "Custom", 2, true, &pal, |ui| {
                            menu_header(ui, "Section", &pal);
                        });
                    });
                    menu_header(ui, "Header", &pal);
                    menu_separator(ui, &pal);
                    r1 = menu_row(ui, Some(true), "Checked Row", "Ctrl+X", &pal);
                    r2 = menu_icon_row(
                        ui,
                        Some((UiIcon::Folder, pal.folder_color)),
                        None,
                        "Folder Row",
                        "Alt+F",
                        &pal,
                    );
                    r3 = menu_icon_row(ui, None, Some(LanguageId::Rust), "Rust File Row", "", &pal);
                    let _ = menu_icon_row(
                        ui,
                        Some((UiIcon::Search, pal.text_accent)),
                        None,
                        "Accent Row",
                        "",
                        &pal,
                    );
                    let _ = status_bar_pill_button(ui, "NoTip", "", &pal);
                });
            },
        ));
        (r1, r2, r3, out)
    };

    let (_, _, _, out0) = run(vec![]);
    let p1 = find_text_center(&out0.shapes, "Checked Row").unwrap();
    let p2 = find_text_center(&out0.shapes, "Folder Row").unwrap();
    let p3 = find_text_center(&out0.shapes, "Rust File Row").unwrap();
    let p4 = find_text_center(&out0.shapes, "Accent Row").unwrap();
    let p_custom = find_text_center(&out0.shapes, "Custom").unwrap();

    let _ = run(vec![Event::PointerMoved(p_custom)]);
    let _ = run(vec![Event::PointerMoved(p1)]);
    let (r1, _, _, _) = run(click_at(p1));
    assert!(r1);

    let _ = run(vec![Event::PointerMoved(p2)]);
    let (_, r2, _, _) = run(click_at(p2));
    assert!(r2);

    let _ = run(vec![Event::PointerMoved(p3)]);
    let (_, _, r3, _) = run(click_at(p3));
    assert!(r3);

    let _ = run(vec![Event::PointerMoved(p4)]);
}

#[test]
fn menu_bar_opens_all_7_menus_submenus_and_dispatches_actions() {
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
    let keymap =
        KeymapRegistry::from_preset(KeymapPreset::default(), &std::collections::HashMap::new());
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);
    let mut buf = TextBuffer::from_str(BufferId(1), "demo.rs", "fn main() {}\n");
    buf.read_only = true;
    buf.follow_tail = true;

    // Helper that opens menu path [top, sub1, ..., leaf] in a fresh egui::Context and clicks `leaf`!
    let click_menu_path =
        |path: &[&str], cfg: &AppConfig, git_active: bool, alt_held: bool| -> MenuBarOutput {
            let ctx = crate::theme::test_egui_ctx();
            let run_once =
                |mut events: Vec<Event>, mods: Modifiers| -> (MenuBarOutput, egui::FullOutput) {
                    let mut out_bar = MenuBarOutput::default();
                    if mods != Modifiers::NONE || !events.is_empty() {
                        events.insert(0, Event::ModifiersChanged(mods));
                    }
                    let out = crate::test_support::discard_textures(ctx.run_ui(
                        RawInput {
                            screen_rect: Some(screen),
                            events,
                            ..Default::default()
                        },
                        |ui| {
                            egui::Panel::top("menu_bar")
                                .exact_size(pal.m.menu_bar_h)
                                .show(ui, |ui| {
                                    out_bar = show_menu_bar(
                                        ui,
                                        &MenuBarContext {
                                            keymap: &keymap,
                                            cfg,
                                            git_active,
                                            active_buf: Some(&buf),
                                            column_mode: true,
                                            markdown_preview_active: false,
                                            pal: &pal,
                                        },
                                    );
                                });
                        },
                    ));
                    (out_bar, out)
                };

            let mods = if alt_held {
                Modifiers::ALT
            } else {
                Modifiers::NONE
            };
            let (_, mut last_out) = run_once(vec![], mods);
            let mut last_bar = MenuBarOutput::default();
            for (i, &label) in path.iter().enumerate() {
                let pos = find_text_center(&last_out.shapes, label).unwrap_or_else(|| {
                    panic!(
                        "Could not find menu item '{label}' in path {path:?}; visible: {:?}",
                        collect_all_texts(&last_out.shapes)
                    )
                });
                let is_last = i + 1 == path.len();
                if i == 0 {
                    // Click top-level menu bar button to open dropdown
                    let (b, o) = run_once(click_at(pos), Modifiers::NONE);
                    last_bar = b;
                    last_out = o;
                    if !is_last {
                        let (_, o2) = run_once(vec![], Modifiers::NONE);
                        last_out = o2;
                    }
                } else if !is_last {
                    // Hover + click submenu row to open nested submenu
                    let _ = run_once(vec![Event::PointerMoved(pos)], Modifiers::NONE);
                    let (b, _) = run_once(click_at(pos), Modifiers::NONE);
                    last_bar = b;
                    let (_, o2) = run_once(vec![Event::PointerMoved(pos)], Modifiers::NONE);
                    last_out = o2;
                } else {
                    let _ = run_once(vec![Event::PointerMoved(pos)], Modifiers::NONE);
                    let (b, o) = run_once(click_at(pos), Modifiers::NONE);
                    last_bar = b;
                    last_out = o;
                }
            }
            last_bar
        };

    let mut cfg_empty = AppConfig::default();
    cfg_empty.recent_projects.clear();

    let cfg_recent = AppConfig {
        recent_projects: vec![PathBuf::from("E:/Projects/DemoApp")],
        ..Default::default()
    };

    // 1. FILE menu (including Alt held underlines, New, Open Recent empty & populated + Clear List, File Properties)
    let o = click_menu_path(&["File", "New", "File..."], &cfg_empty, true, true);
    assert_eq!(o.dispatched, vec![ActionId::NewFile]);

    let _ = click_menu_path(
        &["File", "Open Recent", "No recent projects"],
        &cfg_empty,
        true,
        false,
    );
    let o = click_menu_path(
        &["File", "Open Recent", "DemoApp"],
        &cfg_recent,
        true,
        false,
    );
    assert_eq!(
        o.open_recent_project,
        Some(PathBuf::from("E:/Projects/DemoApp"))
    );

    let o = click_menu_path(
        &["File", "Open Recent", "Clear List"],
        &cfg_recent,
        true,
        false,
    );
    assert!(o.clear_recent_projects);

    let o = click_menu_path(
        &["File", "File Properties", "File Encoding", "UTF-8"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.set_encoding, Some(FileEncoding::Utf8));

    let o = click_menu_path(
        &["File", "File Properties", "Line Separators", "CRLF"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.set_line_ending, Some(LineEnding::CrLf));

    let o = click_menu_path(
        &["File", "File Properties", "Toggle Read-Only"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::ToggleActiveFileReadOnly]);

    let o = click_menu_path(&["File", "Save All"], &cfg_empty, true, false);
    assert_eq!(o.dispatched, vec![ActionId::SaveAll]);

    let o = click_menu_path(
        &["File", "Save Files Automatically"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::ToggleAutoSave]);

    // 2. EDIT menu + Find, Sort Lines, Convert Indents submenus
    let o = click_menu_path(
        &["Edit", "Find", "Find in Files..."],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::FindInFiles]);

    let o = click_menu_path(&["Edit", "JSON", "Format JSON"], &cfg_empty, true, false);
    assert_eq!(o.dispatched, vec![ActionId::FormatJson]);

    let o = click_menu_path(
        &["Edit", "Sort Lines", "Sort Lines (A-Z)"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::SortLinesAsc]);

    let o = click_menu_path(
        &["Edit", "Convert Indents", "To Tabs"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::ConvertIndentsToTabs]);

    // 3. VIEW menu + Panels, Appearance, Folding, Active Editor submenus
    let o = click_menu_path(&["View", "Panels", "Project"], &cfg_empty, true, false);
    assert_eq!(o.dispatched, vec![ActionId::ToggleProjectPanel]);

    let o = click_menu_path(
        &["View", "Appearance", "Navigation Bar"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::ToggleNavigationBar]);

    let o = click_menu_path(
        &["View", "Folding", "Collapse All"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::CollapseAll]);

    let o = click_menu_path(
        &["View", "Active Editor", "Soft-Wrap"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::ToggleSoftWrap]);

    let o = click_menu_path(
        &["View", "Active Editor", "Follow Log Tail (Live Stream)"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::ToggleFollowTail]);

    // 4. NAVIGATE menu
    let o = click_menu_path(&["Navigate", "Search All"], &cfg_empty, true, false);
    assert_eq!(o.dispatched, vec![ActionId::SearchAll]);

    // 5a. GIT menu (git_active = true) + Current File & Uncommitted Changes submenus
    let o = click_menu_path(
        &["Git", "Current File", "Show Diff"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::CompareFiles]);

    let o = click_menu_path(
        &["Git", "Uncommitted Changes", "Stash Changes..."],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::GitStashChanges]);

    // 5b. Git menu (git_active = false)
    let o = click_menu_path(
        &["Git", "Initialize Git Repository (git init)..."],
        &cfg_empty,
        false,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::GitInitRepo]);

    // 6. WINDOW menu + Editor Tabs submenu
    let o = click_menu_path(
        &["Window", "Editor Tabs", "Split Right"],
        &cfg_empty,
        true,
        false,
    );
    assert_eq!(o.dispatched, vec![ActionId::SplitRight]);

    // 7. HELP menu
    let o = click_menu_path(&["Help", "About TextCrag"], &cfg_empty, true, false);
    assert_eq!(o.dispatched, vec![ActionId::AboutTextCrag]);

    // 8. Narrow menu bar hides Search All chip cleanly based on measured chip width
    let narrow_ctx = crate::theme::test_egui_ctx();
    let narrow_screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 500.0));
    let narrow_out = crate::test_support::discard_textures(narrow_ctx.run_ui(
        RawInput {
            screen_rect: Some(narrow_screen),
            ..Default::default()
        },
        |ui| {
            egui::Panel::top("menu_bar")
                .exact_size(pal.m.menu_bar_h)
                .show(ui, |ui| {
                    let _ = show_menu_bar(
                        ui,
                        &MenuBarContext {
                            keymap: &keymap,
                            cfg: &cfg_empty,
                            git_active: true,
                            active_buf: Some(&buf),
                            column_mode: false,
                            markdown_preview_active: false,
                            pal: &pal,
                        },
                    );
                });
        },
    ));
    assert!(
        find_text_center(&narrow_out.shapes, "Search All...").is_none(),
        "Search All chip must hide cleanly when available width is smaller than measured chip width"
    );
}

#[test]
fn menu_row_hover_uses_full_bleed_sharp_rect_in_high_contrast() {
    let ctx = crate::theme::test_egui_ctx();
    let hc_pal = ThemePalette::for_theme(ThemeKind::HighContrast, 14.0);
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0));

    let f0 = crate::test_support::discard_textures(ctx.run_ui(
        RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let _ = menu_row(ui, None, "High Contrast Item", "", &hc_pal);
                });
        },
    ));
    let pos = find_text_center(&f0.shapes, "High Contrast Item").expect("menu row text");
    let f_hover = crate::test_support::discard_textures(ctx.run_ui(
        RawInput {
            screen_rect: Some(screen),
            events: vec![Event::PointerMoved(pos)],
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let _ = menu_row(ui, None, "High Contrast Item", "", &hc_pal);
                });
        },
    ));

    let hover_rect = f_hover.shapes.iter().find_map(|cs| {
        fn walk(shape: &egui::Shape, fill: Color32) -> Option<(Rect, CornerRadius)> {
            match shape {
                egui::Shape::Rect(r) if r.fill == fill => Some((r.rect, r.corner_radius)),
                egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, fill)),
                _ => None,
            }
        }
        walk(&cs.shape, hc_pal.tree_sel_focused)
    });
    let (rect, radius) = hover_rect.expect("High Contrast menu_row hover background rect");
    assert_eq!(
        radius,
        CornerRadius::ZERO,
        "High Contrast menu row hover must use sharp CornerRadius::ZERO"
    );
    assert!(
        rect.min.x <= 1.0 && rect.max.x >= screen.max.x - 1.0,
        "High Contrast menu row hover must be full-bleed (no horizontal inset), got {rect:?}"
    );
}
