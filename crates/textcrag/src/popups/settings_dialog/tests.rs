use super::*;
use crag_core::KeymapPreset;
use egui::{Event, Modifiers, PointerButton, RawInput};

fn test_pal() -> ThemePalette {
    ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0)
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
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |c| {
        let _ = f(c);
    }));
    let mut res = None;
    let full = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |c| {
        res = Some(f(c));
    }));
    (full, res.unwrap())
}

fn key_ev(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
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

fn find_text(full: &egui::FullOutput, needle: &str) -> Option<Pos2> {
    let mut list = Vec::new();
    collect_texts(&full.shapes, &mut list);
    list.into_iter()
        .find(|(t, _)| t.contains(needle))
        .map(|(_, r)| r.center())
}

fn find_exact(full: &egui::FullOutput, exact: &str) -> Option<Pos2> {
    let mut list = Vec::new();
    collect_texts(&full.shapes, &mut list);
    list.into_iter()
        .find(|(t, _)| t == exact)
        .map(|(_, r)| r.center())
}

#[test]
fn settings_dialog_all_six_sections_toggles_apply_cancel_and_ok() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut cfg = AppConfig {
        ui_font_size: 18.0,
        ..Default::default()
    };
    let mut keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut dlg = SettingsDialog::default();
    let mut changed = false;

    // Closed state
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    assert!(!changed);
    assert!(dlg.backup_cfg.is_none());

    // Open on SystemSettings + verify real right-pane search filtering
    dlg.open = true;
    dlg.search_query = "font".into();
    let (f_filtered, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));
    assert!(dlg.backup_cfg.is_some());
    assert!(dlg.last_window_rect.is_some());
    // "font" does not match Focus Loss on SystemSettings, so real filtering hides it
    assert!(find_text(&f_filtered, "Focus Loss").is_none());

    // Clear search filter to exercise all SystemSettings controls
    dlg.search_query.clear();
    let (f_sys, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));

    // Toggle SystemSettings checkboxes + TrimWhitespace combo
    for needle in [
        "Focus Loss",
        "idle for (sec)",
        "ends with a line break",
        "Reopen last project",
    ] {
        let p = find_text(&f_sys, needle).expect(needle);
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(p)), |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        }));
        assert!(changed, "expected change clicking {needle}");
    }
    let trim_combo = find_exact(&f_sys, cfg.trim_trailing_whitespace.label()).expect("trim combo");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(trim_combo)), |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        }));
    let f_trim = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    if let Some(all_opt) = find_exact(&f_trim, TrimWhitespaceMode::All.label()) {
        let _ =
            crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(all_opt)), |ctx| {
                changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
            }));
        assert_eq!(cfg.trim_trailing_whitespace, TrimWhitespaceMode::All);
    }

    // Click Appearance in left tree (with hover first)
    let app_tree = find_exact(&f_sys, "Appearance").expect("Appearance tree item");
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::PointerMoved(app_tree)]),
        |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        },
    ));
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(app_tree)), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    assert_eq!(dlg.section, SettingsSection::Appearance);

    let f_app = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    // Reset UI font size button + theme combo + checkboxes
    let reset_btn = find_exact(&f_app, "Reset (14)").expect("Reset (14)");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(reset_btn)), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    assert!((cfg.ui_font_size - 14.0).abs() < 0.01);

    let theme_combo = find_exact(&f_app, cfg.theme.label()).expect("theme combo");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(theme_combo)), |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        }));
    let f_th = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    if let Some(lt) = find_exact(&f_th, ThemeKind::LimestoneLight.label()) {
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(lt)), |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        }));
        assert_eq!(cfg.theme, ThemeKind::LimestoneLight);
    }

    for needle in [
        "Show Navigation Bar",
        "Show Status Bar",
        "Compact Nested Folders",
        "Reveal Active File in Tree",
    ] {
        let f_cur = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        }));
        if let Some(p) = find_text(&f_cur, needle) {
            let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(p)), |ctx| {
                changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
            }));
        }
    }

    // EditorGeneral section
    let gen_tree = find_exact(&f_sys, "General").expect("General tree item");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(gen_tree)), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    assert_eq!(dlg.section, SettingsSection::EditorGeneral);
    let f_gen = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    for needle in ["Smart Keys", "Soft-wrap lines", "Highlight usages"] {
        if let Some(p) = find_text(&f_gen, needle) {
            let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(p)), |ctx| {
                changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
            }));
        }
    }

    // EditorTabs section
    let tabs_tree = find_exact(&f_sys, "Editor Tabs").expect("Editor Tabs tree item");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(tabs_tree)), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    assert_eq!(dlg.section, SettingsSection::EditorTabs);
    let f_tabs = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    if let Some(ast) = find_text(&f_tabs, "modified indicator") {
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(ast)), |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        }));
    }

    // EditorFont section
    let font_tree = find_exact(&f_sys, "Font & Gutter").expect("Font & Gutter tree item");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(font_tree)), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    assert_eq!(dlg.section, SettingsSection::EditorFont);
    let f_font = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    for needle in [
        "Show Line Numbers",
        "Show Indent Guides",
        "Show Whitespaces",
        "Hard-Wrap Column Guide",
    ] {
        if let Some(p) = find_text(&f_font, needle) {
            let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(p)), |ctx| {
                changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
            }));
        }
    }

    // Click Apply -> updates backup_cfg, stays open
    let f_apply = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    let apply_btn = find_exact(&f_apply, "Apply").expect("Apply button");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(apply_btn)), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    assert!(changed);
    assert!(dlg.open);

    // Mutate cfg further, then Cancel -> restores post-Apply backup_cfg while preserving window geometry
    let saved_soft_wrap = cfg.soft_wrap;
    cfg.soft_wrap = !saved_soft_wrap;
    cfg.window_width = 1920.0;
    let cancel_btn = find_exact(&f_apply, "Cancel").expect("Cancel button");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(cancel_btn)), |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        }));
    assert!(!dlg.open);
    assert_eq!(cfg.soft_wrap, saved_soft_wrap);
    assert!((cfg.window_width - 1920.0).abs() < 0.01);

    // Reopen, mutate, click OK -> keeps mutated value
    dlg.open = true;
    let f_ok = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    cfg.soft_wrap = !saved_soft_wrap;
    let ok_btn = find_exact(&f_ok, "OK").expect("OK button");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(ok_btn)), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    assert!(!dlg.open);
    assert_eq!(cfg.soft_wrap, !saved_soft_wrap);
}

#[test]
fn settings_dialog_keymap_search_find_by_key_rebind_reset_and_escape() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut cfg = AppConfig::default();
    let mut keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut dlg = SettingsDialog::default();
    let mut changed = false;

    dlg.open = true;
    dlg.section = SettingsSection::Keymap;

    let (f_km, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));

    // Switch Keymap Preset combo
    let preset_combo = find_exact(&f_km, cfg.keymap_preset.label()).expect("keymap preset");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(preset_combo)), |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        }));
    let f_kp = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    if let Some(mac_opt) = find_exact(&f_kp, KeymapPreset::ClassicIdeMacOS.label()) {
        let _ =
            crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(mac_opt)), |ctx| {
                changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
            }));
        assert_eq!(cfg.keymap_preset, KeymapPreset::ClassicIdeMacOS);
    }

    // Click "Search by Shortcut" -> Escape cancels listening
    let f_km2 = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    let find_btn = find_exact(&f_km2, "Search by Shortcut").expect("Find Shortcut");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(find_btn)), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    assert!(dlg.listening_find_shortcut);
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape, Modifiers::NONE)]),
        |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        },
    ));
    assert!(!dlg.listening_find_shortcut);
    assert!(dlg.open);

    // Click "Search by Shortcut" -> press Ctrl+S sets found_shortcut_filter
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(find_btn)), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    let f_filtered = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::S, Modifiers::CTRL)]),
        |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        },
    ));
    assert!(dlg.found_shortcut_filter.is_some());
    assert!(!dlg.listening_find_shortcut);
    let _ = find_text(&f_filtered, "Filter:");

    // Clear shortcut filter and test text filter + Rebind button + key press + Reset Custom
    dlg.found_shortcut_filter = None;
    dlg.keymap_filter = "save".into();
    let f_search = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    let rebind_pos = find_exact(&f_search, "Rebind").expect("Rebind button");
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::PointerMoved(rebind_pos)]),
        |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        },
    ));
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(rebind_pos)), |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        }));
    assert!(dlg.rebinding_action.is_some());

    // Render frame while rebinding (shows "Listening..." and warning banner)
    let f_reb = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    assert!(find_exact(&f_reb, "Listening...").is_some());

    // Press Ctrl+Alt+S to commit rebind
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(
            Key::S,
            Modifiers {
                ctrl: true,
                alt: true,
                ..Modifiers::NONE
            },
        )]),
        |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        },
    ));
    assert!(dlg.rebinding_action.is_none());
    assert!(!cfg.custom_shortcuts.is_empty());

    // Click "Reset Custom" button
    let f_rc = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
    }));
    let reset_custom = find_exact(&f_rc, "Reset Custom").expect("Reset Custom");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(reset_custom)), |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        }));
    assert!(cfg.custom_shortcuts.is_empty());

    // Escape cancels & restores backup_cfg (preset reverts to the default Standard preset)
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape, Modifiers::NONE)]),
        |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        },
    ));
    assert!(!dlg.open);
    assert_eq!(cfg.keymap_preset, KeymapPreset::platform_default());
}

#[test]
fn settings_dialog_keymap_unbind_reset_and_conflict_warning() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut cfg = AppConfig::default();
    let mut keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut dlg = SettingsDialog {
        open: true,
        section: SettingsSection::Keymap,
        keymap_filter: "Save All".into(),
        ..SettingsDialog::default()
    };

    let (f0, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));

    // 1. Click "Unbind" on Save All -> stores empty string and removes chord
    let unbind_btn = find_exact(&f0, "Unbind").expect("Unbind button");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(unbind_btn)), |ctx| {
            let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
        }));
    assert_eq!(
        cfg.custom_shortcuts.get("SaveAll").map(String::as_str),
        Some("")
    );
    assert!(keymap.shortcuts_for(ActionId::SaveAll).is_empty());

    // 2. Per-action "Reset" restores default shortcut and removes custom override
    let f_after_unbind = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
    }));
    let reset_btn = find_exact(&f_after_unbind, "Reset").expect("per-action Reset button");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(reset_btn)), |ctx| {
        let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
    }));
    assert!(!cfg.custom_shortcuts.contains_key("SaveAll"));
    assert!(!keymap.shortcuts_for(ActionId::SaveAll).is_empty());

    // 3. Rebinding SaveAll to Ctrl+F / Cmd+F (already used by Find) emits conflict_notice
    let f_after_reset = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
    }));
    let rebind_btn = find_exact(&f_after_reset, "Rebind").expect("Rebind button");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(rebind_btn)), |ctx| {
            let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
        }));
    assert_eq!(dlg.rebinding_action, Some(ActionId::SaveAll));
    let primary_egui_mod = if cfg!(target_os = "macos") {
        Modifiers::MAC_CMD
    } else {
        Modifiers::CTRL
    };
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::F, primary_egui_mod)]),
        |ctx| {
            let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
        },
    ));
    assert!(dlg.rebinding_action.is_none());
    assert!(
        dlg.conflict_notice
            .as_deref()
            .is_some_and(|n| n.contains("previously bound to")),
        "expected conflict warning when rebinding to an already-used chord, got {:?}",
        dlg.conflict_notice
    );
}

#[test]
fn settings_dialog_editor_font_picker_preview_missing_notice_and_cancel_revert() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut cfg = AppConfig::default();
    let mut keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut dlg = SettingsDialog {
        open: true,
        section: SettingsSection::EditorFont,
        ..Default::default()
    };

    // 1. Default Editor Font section shows picker label, built-in font label, and live preview
    let (f0, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));
    assert!(find_text(&f0, "Editor Font:").is_some());
    assert!(find_text(&f0, crate::theme::BUILTIN_EDITOR_FONT_LABEL).is_some());
    assert!(find_text(&f0, "fn main()").is_some());
    assert!(find_text(&f0, "not installed").is_none());

    // 2. Search filter "typeface" matches EditorFont section controls
    dlg.search_query = "typeface".into();
    let (f_q, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));
    assert!(find_text(&f_q, "Editor Font:").is_some());
    dlg.search_query.clear();

    // 3. Mutating editor_font_family to a missing font displays missing-font notice,
    //    marks settings dirty (Apply enabled), and Cancel reverts editor_font_family.
    cfg.editor_font_family = "MissingFontXYZ".into();
    let (f_miss, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));
    assert!(
        find_text(&f_miss, "not installed").is_some(),
        "expected missing-font warning for uninstalled editor_font_family"
    );
    assert!(
        !app_config_eq(dlg.backup_cfg.as_ref().expect("backup_cfg"), &cfg),
        "changing editor_font_family must mark settings dirty for Apply"
    );

    let cancel_btn = find_exact(&f_miss, "Cancel").expect("Cancel button");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(cancel_btn)), |ctx| {
            let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
        }));
    assert!(!dlg.open);
    assert!(
        cfg.editor_font_family.is_empty(),
        "Cancel should revert editor_font_family to backup"
    );
}

#[test]
fn settings_dialog_sidebar_search_auto_switches_section_and_filters_subsections() {
    assert_eq!(SettingsSection::all().len(), 6);

    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut cfg = AppConfig::default();
    let mut keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut dlg = SettingsDialog {
        open: true,
        section: SettingsSection::SystemSettings,
        ..Default::default()
    };

    // 1. Click sidebar search box and type "keymap" -> auto-switches to SettingsSection::Keymap
    let (f0, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));
    let search_pos = find_text(&f0, "Search settings...").expect("sidebar search box");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(search_pos)), |ctx| {
            let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
        }));
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::Text("keymap".into())]),
        |ctx| {
            let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
        },
    ));
    assert_eq!(dlg.section, SettingsSection::Keymap);

    // 2. Append unmatched suffix -> no section matches (search_resp.changed() true, find() returns None)
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::Text("_nomatch_xyz".into())]),
        |ctx| {
            let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
        },
    ));
    assert_eq!(dlg.section, SettingsSection::Keymap);

    // 3. Clear search, switch to SystemSettings, then click "Keymap" directly in the left tree
    dlg.search_query.clear();
    dlg.section = SettingsSection::SystemSettings;
    let (f_tree, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));
    let km_tree = find_exact(&f_tree, "Keymap").expect("Keymap tree item");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(km_tree)), |ctx| {
        let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
    }));
    assert_eq!(dlg.section, SettingsSection::Keymap);

    // 4. Exercise subsection search filter false branches across all sections
    for (sec, query) in [
        (SettingsSection::SystemSettings, "focus loss"),
        (SettingsSection::SystemSettings, "line break"),
        (SettingsSection::Appearance, "navigation"),
        (SettingsSection::EditorTabs, "asterisk"),
        (SettingsSection::EditorTabs, "lru"),
        (SettingsSection::EditorFont, "gutter"),
    ] {
        dlg.section = sec;
        dlg.search_query = query.into();
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
            let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
        }));
    }

    // 5. Cancel when backup_cfg is None closes cleanly without mutating cfg
    dlg.search_query.clear();
    dlg.backup_cfg = None;
    let mut changed = true;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape, Modifiers::NONE)]),
        |ctx| {
            changed = dlg.show(ctx, &mut cfg, &mut keymap, &pal).changed;
        },
    ));
    assert!(!dlg.open);
    assert!(!changed);
}

#[test]
fn settings_dialog_drag_values_slider_confirm_exit_and_font_dropdown() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut cfg = AppConfig::default();
    let mut keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut dlg = SettingsDialog {
        open: true,
        section: SettingsSection::SystemSettings,
        ..Default::default()
    };

    let edit_numeric_widget = |ctx: &egui::Context,
                               dlg: &mut SettingsDialog,
                               cfg: &mut AppConfig,
                               keymap: &mut KeymapRegistry,
                               pos: Pos2,
                               new_val: &str|
     -> bool {
        let mut changed = false;
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(pos)), |c| {
            let _ = dlg.show(c, cfg, keymap, &pal);
        }));
        let _ = crate::test_support::discard_textures(ctx.run_pass(
            raw(vec![
                Event::Text(new_val.into()),
                key_ev(Key::Enter, Modifiers::NONE),
            ]),
            |c| {
                changed = dlg.show(c, cfg, keymap, &pal).changed;
            },
        ));
        changed
    };

    // 1. SystemSettings: Confirm exit checkbox + auto_save_idle_secs DragValue
    let (f_sys, _) = settle(&ctx, |c| dlg.show(c, &mut cfg, &mut keymap, &pal));
    let confirm_pos = find_text(&f_sys, "Confirm before exiting").expect("confirm exit checkbox");
    let mut changed = false;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(confirm_pos)), |c| {
        changed = dlg.show(c, &mut cfg, &mut keymap, &pal).changed;
    }));
    assert!(changed);
    assert!(cfg.confirm_exit);

    let idle_pos = find_exact(&f_sys, "15").expect("auto_save_idle_secs DragValue");
    assert!(edit_numeric_widget(
        &ctx,
        &mut dlg,
        &mut cfg,
        &mut keymap,
        idle_pos,
        "45",
    ));
    assert_eq!(cfg.auto_save_idle_secs, 45);

    // 2. Appearance: UI Font Size Slider value edit
    dlg.section = SettingsSection::Appearance;
    let (f_app, _) = settle(&ctx, |c| dlg.show(c, &mut cfg, &mut keymap, &pal));
    assert!(
        find_text(&f_app, "px").is_some(),
        "UI font size slider must display px suffix"
    );
    let slider_val_pos = find_text(&f_app, "14 px")
        .or_else(|| find_text(&f_app, "14.0 px"))
        .or_else(|| find_exact(&f_app, "14.0"))
        .or_else(|| find_exact(&f_app, "14"))
        .expect("UI font size slider value");
    assert!(edit_numeric_widget(
        &ctx,
        &mut dlg,
        &mut cfg,
        &mut keymap,
        slider_val_pos,
        "18",
    ));
    assert!((cfg.ui_font_size - 18.0).abs() < 0.01);

    // 3. EditorTabs: tab_limit DragValue
    dlg.section = SettingsSection::EditorTabs;
    let (f_tabs, _) = settle(&ctx, |c| dlg.show(c, &mut cfg, &mut keymap, &pal));
    let tab_limit_pos = find_exact(&f_tabs, "25").expect("tab_limit DragValue");
    assert!(edit_numeric_widget(
        &ctx,
        &mut dlg,
        &mut cfg,
        &mut keymap,
        tab_limit_pos,
        "12",
    ));
    assert_eq!(cfg.tab_limit, 12);

    // 4. EditorFont: open Editor Font ComboBox, select system font (if available) then built-in font,
    //    and edit font_size, line_spacing, hard_wrap_column DragValues
    dlg.section = SettingsSection::EditorFont;
    let (f_font, _) = settle(&ctx, |c| dlg.show(c, &mut cfg, &mut keymap, &pal));
    let font_combo_pos =
        find_exact(&f_font, crate::theme::BUILTIN_EDITOR_FONT_LABEL).expect("editor font combo");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(font_combo_pos)), |c| {
            let _ = dlg.show(c, &mut cfg, &mut keymap, &pal);
        }));
    let f_font_menu = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |c| {
        let _ = dlg.show(c, &mut cfg, &mut keymap, &pal);
    }));

    let sys_fonts = crate::theme::available_system_mono_fonts();
    if let Some(first_sys) = sys_fonts.first() {
        let opt_pos = find_exact(&f_font_menu, first_sys).expect("first system mono font option");
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(opt_pos)), |c| {
            changed = dlg.show(c, &mut cfg, &mut keymap, &pal).changed;
        }));
        assert!(changed);
        assert_eq!(cfg.editor_font_family, *first_sys);

        // Render frame with matched installed family (exact.clone() label), then switch back to built-in
        let (f_matched, _) = settle(&ctx, |c| dlg.show(c, &mut cfg, &mut keymap, &pal));
        let reopen_pos = find_exact(&f_matched, first_sys).expect("matched system font combo");
        let _ =
            crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(reopen_pos)), |c| {
                let _ = dlg.show(c, &mut cfg, &mut keymap, &pal);
            }));
        let f_reopen = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |c| {
            let _ = dlg.show(c, &mut cfg, &mut keymap, &pal);
        }));
        let builtin_opt =
            find_exact(&f_reopen, crate::theme::BUILTIN_EDITOR_FONT_LABEL).expect("builtin option");
        let _ =
            crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(builtin_opt)), |c| {
                changed = dlg.show(c, &mut cfg, &mut keymap, &pal).changed;
            }));
        assert!(changed);
        assert!(cfg.editor_font_family.is_empty());
    } else {
        // Fallback when no system mono fonts are installed: select built-in row from open popup
        let mut list = Vec::new();
        collect_texts(&f_font_menu.shapes, &mut list);
        let builtin_row = list
            .into_iter()
            .filter(|(t, _)| t == crate::theme::BUILTIN_EDITOR_FONT_LABEL)
            .map(|(_, r)| r.center())
            .next_back()
            .expect("builtin menu row");
        let _ =
            crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(builtin_row)), |c| {
                changed = dlg.show(c, &mut cfg, &mut keymap, &pal).changed;
            }));
        assert!(changed);
    }

    let (f_nums, _) = settle(&ctx, |c| dlg.show(c, &mut cfg, &mut keymap, &pal));
    let font_sz_pos = find_exact(&f_nums, "14.0")
        .or_else(|| find_exact(&f_nums, "14"))
        .expect("font_size DragValue");
    assert!(edit_numeric_widget(
        &ctx,
        &mut dlg,
        &mut cfg,
        &mut keymap,
        font_sz_pos,
        "16",
    ));
    assert!((cfg.font_size - 16.0).abs() < 0.01);

    let (f_nums2, _) = settle(&ctx, |c| dlg.show(c, &mut cfg, &mut keymap, &pal));
    let lh_pos = find_exact(&f_nums2, "1.25").expect("line_spacing DragValue");
    assert!(edit_numeric_widget(
        &ctx,
        &mut dlg,
        &mut cfg,
        &mut keymap,
        lh_pos,
        "1.5",
    ));
    assert!((cfg.line_spacing - 1.5).abs() < 0.01);

    let (f_nums3, _) = settle(&ctx, |c| dlg.show(c, &mut cfg, &mut keymap, &pal));
    let hw_pos = find_exact(&f_nums3, "120").expect("hard_wrap_column DragValue");
    assert!(edit_numeric_widget(
        &ctx,
        &mut dlg,
        &mut cfg,
        &mut keymap,
        hw_pos,
        "100",
    ));
    assert_eq!(cfg.hard_wrap_column, 100);
}

#[test]
fn settings_draft_and_keymap_conflict_checker_unit_tests() {
    let base = AppConfig::default();
    let mut edited = base.clone();
    assert!(!SettingsDraft::is_dirty(Some(&base), &edited));
    edited.tab_limit = base.tab_limit + 5;
    edited.window_width = 1600.0;
    edited.keymap_onboarded = true;
    assert!(SettingsDraft::is_dirty(Some(&base), &edited));

    let mut keymap = KeymapRegistry::from_preset(edited.keymap_preset, &edited.custom_shortcuts);
    SettingsDraft::restore_backup(base.clone(), &mut edited, &mut keymap);
    assert_eq!(edited.tab_limit, base.tab_limit);
    assert!((edited.window_width - 1600.0).abs() < 0.01);
    assert!(edited.keymap_onboarded);

    assert_eq!(
        SettingsDraft::resolve_search_section(SettingsSection::SystemSettings, "keymap"),
        Some(SettingsSection::Keymap)
    );
    assert_eq!(
        SettingsDraft::resolve_search_section(SettingsSection::Keymap, "keymap"),
        None
    );

    assert_eq!(
        KeymapConflictChecker::effective_filter("  Save ", "theme"),
        "save"
    );
    assert_eq!(KeymapConflictChecker::effective_filter("", "keymap"), "");
    assert_eq!(
        KeymapConflictChecker::effective_filter("", "Bookmark"),
        "bookmark"
    );

    let primary_f = KeyChord {
        mods: if cfg!(target_os = "macos") {
            crag_core::Modifiers::CMD
        } else {
            crag_core::Modifiers::CTRL
        },
        key: crag_core::KeyCode::F,
    };
    let notice = KeymapConflictChecker::rebind_action(
        &mut edited,
        &mut keymap,
        ActionId::SaveAll,
        primary_f,
    );
    assert!(notice
        .as_deref()
        .is_some_and(|n| n.contains("previously bound to")));
    KeymapConflictChecker::unbind_action(&mut edited, &mut keymap, ActionId::SaveAll);
    assert!(keymap.shortcuts_for(ActionId::SaveAll).is_empty());
    KeymapConflictChecker::reset_action(&mut edited, &mut keymap, ActionId::SaveAll);
    assert!(!edited.custom_shortcuts.contains_key("SaveAll"));

    let filtered = KeymapConflictChecker::filtered_actions(&keymap, None, "save all");
    assert!(filtered.iter().any(|m| m.id == ActionId::SaveAll));
}

#[test]
fn escape_with_open_combobox_closes_popup_without_cancelling_settings_or_reverting_edits() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut cfg = AppConfig::default();
    let mut keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut dlg = SettingsDialog {
        open: true,
        section: SettingsSection::Appearance,
        ..Default::default()
    };

    let (f_open, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));
    // Make an unapplied edit while the dialog is open
    let orig_nav = cfg.show_navigation_bar;
    cfg.show_navigation_bar = !orig_nav;

    // Open the Theme ComboBox popup
    let theme_combo = find_exact(&f_open, cfg.theme.label()).expect("theme combo");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(theme_combo)), |ctx| {
            let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
        }));
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
    }));
    assert!(
        egui::Popup::is_any_open(&ctx),
        "Theme ComboBox popup should be open before pressing Escape"
    );

    // First Escape: must close only the ComboBox popup, keeping Settings open & edits intact
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape, Modifiers::NONE)]),
        |ctx| {
            let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
        },
    ));
    assert!(
        dlg.open,
        "Escape while ComboBox is open must not cancel SettingsDialog"
    );
    assert_eq!(
        cfg.show_navigation_bar, !orig_nav,
        "Escape closing ComboBox must not revert unapplied settings edits"
    );
    assert!(
        !egui::Popup::is_any_open(&ctx),
        "ComboBox popup should close on Escape"
    );

    // Second Escape: now that no popup is open, Escape cancels Settings and restores backup
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape, Modifiers::NONE)]),
        |ctx| {
            let _ = dlg.show(ctx, &mut cfg, &mut keymap, &pal);
        },
    ));
    assert!(
        !dlg.open,
        "Second Escape with no popup open must cancel SettingsDialog"
    );
    assert_eq!(cfg.show_navigation_bar, orig_nav);
}

#[test]
fn keymap_listening_button_uses_dark_contrast_fg_on_light_theme() {
    let ctx = crate::theme::test_egui_ctx();
    let light_pal = ThemePalette::for_theme(ThemeKind::LimestoneLight, 15.0);
    let mut cfg = AppConfig {
        theme: ThemeKind::LimestoneLight,
        ..Default::default()
    };
    let mut keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut dlg = SettingsDialog {
        open: true,
        section: SettingsSection::Keymap,
        keymap_filter: "Save".into(),
        rebinding_action: Some(ActionId::Save),
        ..Default::default()
    };
    let (full, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &light_pal));
    let listening_fg = full.shapes.iter().find_map(|cs| {
        fn walk(shape: &egui::Shape) -> Option<egui::Color32> {
            match shape {
                egui::Shape::Text(ts) if ts.galley.text() == "Listening..." => ts
                    .galley
                    .job
                    .sections
                    .first()
                    .map_or(ts.fallback_color, |sec| sec.format.color)
                    .into(),
                egui::Shape::Vec(v) => v.iter().find_map(walk),
                _ => None,
            }
        }
        walk(&cs.shape)
    });
    assert_eq!(
        listening_fg,
        Some(ThemePalette::contrast_fg_on(light_pal.tree_sel_focused)),
        "Listening... button on LimestoneLight must use dark contrast_fg_on(tree_sel_focused), not Color32::WHITE"
    );
}

#[test]
fn keymap_search_by_shortcut_and_rebind_are_mutually_exclusive() {
    let ctx = crate::test_support::make_ctx();
    let pal = test_pal();
    let mut cfg = AppConfig::default();
    let mut keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut dlg = SettingsDialog {
        open: true,
        section: SettingsSection::Keymap,
        keymap_filter: "Save".into(),
        listening_find_shortcut: true,
        ..Default::default()
    };

    let (full, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));
    let rebind_pos = find_exact(&full, "Rebind").expect("Rebind button");
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(crate::test_support::click_at(rebind_pos)),
        |c| {
            let _ = dlg.show(c, &mut cfg, &mut keymap, &pal);
        },
    ));
    assert!(
        !dlg.listening_find_shortcut,
        "clicking Rebind must cancel active listening_find_shortcut"
    );
    assert!(dlg.rebinding_action.is_some());

    let (full2, _) = settle(&ctx, |ctx| dlg.show(ctx, &mut cfg, &mut keymap, &pal));
    let search_pos = find_exact(&full2, "Search by Shortcut").expect("Search by Shortcut button");
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(crate::test_support::click_at(search_pos)),
        |c| {
            let _ = dlg.show(c, &mut cfg, &mut keymap, &pal);
        },
    ));
    assert!(dlg.listening_find_shortcut);
    assert!(
        dlg.rebinding_action.is_none(),
        "enabling Search by Shortcut must cancel active rebinding_action"
    );
}

#[test]
fn appearance_theme_supports_auto_search_selection_and_cancel_rollback() {
    let ctx = crate::test_support::make_ctx();
    let pal = test_pal();
    let mut cfg = AppConfig {
        theme: ThemeKind::GraphiteSlate,
        ..Default::default()
    };
    let mut keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut dlg = SettingsDialog {
        open: true,
        section: SettingsSection::EditorGeneral,
        ..Default::default()
    };

    for q in ["auto", "system"] {
        assert!(
            SettingsSection::Appearance.search_keywords().contains(q),
            "Appearance search keywords should include {q:?}"
        );
        assert_eq!(
            SettingsDraft::resolve_search_section(SettingsSection::Appearance, q),
            None,
            "query {q:?} should stay on Appearance"
        );
    }
    assert_eq!(
        SettingsDraft::resolve_search_section(SettingsSection::EditorGeneral, "auto system"),
        Some(SettingsSection::Appearance),
        "query \"auto system\" should jump to Appearance"
    );

    dlg.section = SettingsSection::Appearance;
    dlg.search_query = "auto".into();
    let (f_open, _) = settle(&ctx, |c| dlg.show(c, &mut cfg, &mut keymap, &pal));
    let combo = find_exact(&f_open, cfg.theme.label()).expect("theme combo");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(combo)), |c| {
        let _ = dlg.show(c, &mut cfg, &mut keymap, &pal);
    }));
    let (f_menu, _) = settle(&ctx, |c| dlg.show(c, &mut cfg, &mut keymap, &pal));
    let auto_item = find_exact(&f_menu, ThemeKind::Auto.label()).expect("Auto (System) menu row");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(auto_item)), |c| {
        let _ = dlg.show(c, &mut cfg, &mut keymap, &pal);
    }));
    assert_eq!(cfg.theme, ThemeKind::Auto);

    // Cancel rolls back to GraphiteSlate
    let (f_cancel, _) = settle(&ctx, |c| dlg.show(c, &mut cfg, &mut keymap, &pal));
    let cancel_btn = find_exact(&f_cancel, "Cancel").expect("Cancel button");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(cancel_btn)), |c| {
        let _ = dlg.show(c, &mut cfg, &mut keymap, &pal);
    }));
    assert_eq!(cfg.theme, ThemeKind::GraphiteSlate);
}
