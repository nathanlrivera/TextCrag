use super::*;
use crag_core::{KeymapPreset, KeymapRegistry, ThemeKind};
use std::collections::HashMap;
use std::sync::OnceLock;

fn test_keymap() -> &'static KeymapRegistry {
    static KEYMAP: OnceLock<KeymapRegistry> = OnceLock::new();
    KEYMAP.get_or_init(|| KeymapRegistry::from_preset(KeymapPreset::Standard, &HashMap::new()))
}

fn find_text_pos(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Pos2> {
    fn walk(shape: &egui::Shape, needle: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(ts) => {
                if ts.galley.text().contains(needle) {
                    let sz = ts.galley.size();
                    return Some(Pos2::new(ts.pos.x + sz.x * 0.5, ts.pos.y + sz.y * 0.5));
                }
                None
            }
            egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
            _ => None,
        }
    }
    shapes.iter().find_map(|cs| walk(&cs.shape, needle))
}

fn raw_with(events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 500.0))),
        focused: true,
        events,
        ..egui::RawInput::default()
    }
}

fn click_at(pos: Pos2, button: egui::PointerButton) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

fn key_press(key: Key) -> Vec<egui::Event> {
    vec![egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]
}

fn sample_matches() -> Vec<FileSearchMatch> {
    vec![
        FileSearchMatch {
            path: PathBuf::from("/proj/src/main.rs"),
            rel_path: "src/main.rs".into(),
            line: 4,
            end_line: 4,
            col_start: 2,
            col_end: 8,
            byte_start: 2,
            byte_end: 8,
            line_preview: "fn alpha_one() {}".into(),
            matched_text: "alpha".into(),
            source_hash: None,
        },
        FileSearchMatch {
            path: PathBuf::from("/proj/src/main.rs"),
            rel_path: "src/main.rs".into(),
            line: 12,
            end_line: 12,
            col_start: 4,
            col_end: 10,
            byte_start: 4,
            byte_end: 10,
            line_preview: "let alpha_two = 1;".into(),
            matched_text: "alpha".into(),
            source_hash: None,
        },
        FileSearchMatch {
            path: PathBuf::from("/proj/src/util.py"),
            rel_path: "src/util.py".into(),
            line: 0,
            end_line: 0,
            col_start: 0,
            col_end: 5,
            byte_start: 0,
            byte_end: 5,
            line_preview: "def alpha_three():".into(),
            matched_text: "alpha".into(),
            source_hash: None,
        },
    ]
}

#[test]
fn empty_state_and_stale_index_clamping() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let cfg = AppConfig::default();
    let mut vfs = WorkspaceVfs::default();
    let mut st = FindResultsState {
        query_summary: "alpha".into(),
        selected_idx: 99,
        ..FindResultsState::default()
    };
    st.excluded.insert(42);

    let mut act = FindResultsAction::default();
    let out = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            act = st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
        });
    }));
    assert!(find_text_pos(&out.shapes, "No pinned search results").is_some());
    assert!(st.excluded.is_empty());
    assert!(act.open_match.is_none());

    // Populating matches clamps out-of-bounds selected_idx and drops stale excluded indices
    st.matches = sample_matches();
    st.selected_idx = 50;
    st.excluded.insert(10);
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, false, &mut vfs, &cfg, test_keymap(), &pal);
        });
    }));
    assert_eq!(st.selected_idx, 2);
    assert!(st.excluded.is_empty());
}

#[test]
fn keyboard_navigation_exclude_restore_replace_and_mouse_interactions() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::LimestoneLight, 15.0);
    let cfg = AppConfig::default();
    let mut vfs = WorkspaceVfs::default();
    let mut st = FindResultsState {
        query_summary: "alpha".into(),
        matches: sample_matches(),
        ..FindResultsState::default()
    };

    // Initial render (focused): Replace bar is hidden by default until toggled
    let out = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
        });
    }));
    assert!(find_text_pos(&out.shapes, "src/main.rs").is_some());
    assert!(find_text_pos(&out.shapes, "src/util.py").is_some());
    assert!(find_text_pos(&out.shapes, "Replace All").is_none());

    // Click Re-run button -> emits rerun_search
    let rerun_pos = find_text_pos(&out.shapes, "Re-run").expect("Re-run btn");
    let mut act = FindResultsAction::default();
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(rerun_pos, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    assert!(act.rerun_search);

    // Click Replace toggle -> reveals Replace All controls
    let toggle_rep_pos = find_text_pos(&out.shapes, "Replace").expect("Replace toggle btn");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(toggle_rep_pos, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    assert!(st.replace_mode);

    // ArrowDown -> index 1
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(key_press(Key::ArrowDown)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    assert_eq!(st.selected_idx, 1);

    // Delete -> exclude index 1
    let _ =
        crate::test_support::discard_textures(ctx.run_ui(raw_with(key_press(Key::Delete)), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        }));
    assert!(st.excluded.contains(&1));

    // Render with excluded row (strikethrough + "Restore Excluded" button visible)
    let out_excl = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
        });
    }));
    assert!(find_text_pos(&out_excl.shapes, "Restore Excluded").is_some());
    let replace_pos = find_text_pos(&out_excl.shapes, "Replace All").expect("Replace All btn");

    // Delete again -> toggles exclusion off
    let _ =
        crate::test_support::discard_textures(ctx.run_ui(raw_with(key_press(Key::Delete)), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        }));
    assert!(!st.excluded.contains(&1));

    // Re-exclude, lay out so "Restore Excluded" button is mounted, then click it
    st.excluded.insert(1);
    let out_restore = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
        });
    }));
    let restore_pos =
        find_text_pos(&out_restore.shapes, "Restore Excluded").expect("Restore Excluded btn");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(restore_pos, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    assert!(st.excluded.is_empty());

    // Click Replace All button
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(replace_pos, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    assert!(act.replace_all_non_excluded);

    // ArrowUp -> index 0, Enter -> opens match & focuses editor
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(key_press(Key::ArrowUp)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    assert_eq!(st.selected_idx, 0);

    let _ =
        crate::test_support::discard_textures(ctx.run_ui(raw_with(key_press(Key::Enter)), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        }));
    assert_eq!(
        act.open_match,
        Some((PathBuf::from("/proj/src/main.rs"), 4, 2))
    );
    assert!(act.focus_editor);

    // Escape -> focuses editor
    let _ =
        crate::test_support::discard_textures(ctx.run_ui(raw_with(key_press(Key::Escape)), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        }));
    assert!(act.focus_editor);

    // Hover and click row 2 ("alpha_three")
    let row2_pos = find_text_pos(&out_excl.shapes, "alpha_three").expect("row 2");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(vec![egui::Event::PointerMoved(row2_pos)]),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(row2_pos, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    assert_eq!(st.selected_idx, 2);
    assert_eq!(
        act.open_match,
        Some((PathBuf::from("/proj/src/util.py"), 0, 0))
    );

    // Double click row 2 (two rapid clicks across consecutive frames)
    let mut d1 = raw_with(click_at(row2_pos, egui::PointerButton::Primary));
    d1.time = Some(1.0);
    let _ = crate::test_support::discard_textures(ctx.run_ui(d1, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
        });
    }));
    let mut d2 = raw_with(click_at(row2_pos, egui::PointerButton::Primary));
    d2.time = Some(1.1);
    let _ = crate::test_support::discard_textures(ctx.run_ui(d2, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            act = st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
        });
    }));
    assert!(act.focus_editor);
    assert_eq!(
        act.open_match,
        Some((PathBuf::from("/proj/src/util.py"), 0, 0))
    );

    // Context menu: right-click row 2 -> Exclude Match -> right-click again -> Include Match
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(row2_pos, egui::PointerButton::Secondary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    let out_ctx = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
        });
    }));
    let excl_menu_pos =
        find_text_pos(&out_ctx.shapes, "Exclude Match").expect("Exclude Match menu item");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(excl_menu_pos, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    assert!(st.excluded.contains(&2));
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
        });
    }));

    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(row2_pos, egui::PointerButton::Secondary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    let out_ctx2 = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
        });
    }));
    let incl_menu_pos =
        find_text_pos(&out_ctx2.shapes, "Include Match").expect("Include Match menu item");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(incl_menu_pos, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
            });
        },
    ));
    assert!(!st.excluded.contains(&2));
}

#[test]
fn find_row_index_groups_maps_slices_and_detects_in_place_updates() {
    let mut index = FindRowIndex::default();
    index.sync_matches(&[]);
    assert_eq!(index.len(), 0);
    assert_eq!(index.display_row_for_match(0), None);
    assert!(index.visible_slice(0..10).is_empty());

    let mut matches = sample_matches();
    index.sync_matches(&matches);
    // 2 file headers (`src/main.rs`, `src/util.py`) + 3 matches = 5 rows.
    assert_eq!(index.len(), 5);
    assert_eq!(
        index.visible_slice(0..5),
        &[
            FindDisplayRow::FileHeader { match_idx: 0 },
            FindDisplayRow::MatchRow { match_idx: 0 },
            FindDisplayRow::MatchRow { match_idx: 1 },
            FindDisplayRow::FileHeader { match_idx: 2 },
            FindDisplayRow::MatchRow { match_idx: 2 },
        ]
    );
    assert_eq!(index.display_row_for_match(0), Some(1));
    assert_eq!(index.display_row_for_match(1), Some(2));
    assert_eq!(index.display_row_for_match(2), Some(4));
    // Out-of-bounds slice clamps safely without panicking.
    assert_eq!(index.visible_slice(3..99).len(), 2);
    assert!(index.visible_slice(99..120).is_empty());

    // Mutating match 1's file path in place splits into 3 file groups (6 display rows).
    matches[1].rel_path = "src/other.rs".into();
    index.sync_matches(&matches);
    assert_eq!(index.len(), 6);
    assert_eq!(index.display_row_for_match(1), Some(3));
    assert_eq!(index.display_row_for_match(2), Some(5));
}

#[test]
fn find_results_virtualizes_large_match_list_to_viewport_window() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let cfg = AppConfig::default();
    let mut vfs = WorkspaceVfs::default();

    let matches: Vec<FileSearchMatch> = (0..1_200)
        .map(|i| FileSearchMatch {
            path: PathBuf::from(format!("/proj/src/file_{:03}.rs", i / 4)),
            rel_path: format!("src/file_{:03}.rs", i / 4),
            line: i % 40,
            end_line: i % 40,
            col_start: 0,
            col_end: 5,
            byte_start: 0,
            byte_end: 5,
            line_preview: format!("fn unique_match_token_{i:04}() {{}}"),
            matched_text: "unique_match_token".into(),
            source_hash: None,
        })
        .collect();

    let mut st = FindResultsState {
        query_summary: "unique_match_token".into(),
        matches,
        ..FindResultsState::default()
    };

    let out = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &mut vfs, &cfg, test_keymap(), &pal);
        });
    }));

    assert!(
        find_text_pos(&out.shapes, "unique_match_token_0000").is_some(),
        "top visible match must render"
    );
    assert!(
        find_text_pos(&out.shapes, "unique_match_token_1199").is_none(),
        "off-screen match 1199 must be virtualized away instead of painted"
    );
}

#[test]
fn empty_state_renders_live_find_in_files_shortcut_and_handles_unbound() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let cfg = AppConfig::default();
    let mut vfs = WorkspaceVfs::default();
    let mut st = FindResultsState::default();

    let mut custom_ov = HashMap::new();
    custom_ov.insert("FindInFiles".into(), "Alt+Shift+F".into());
    let custom_km = KeymapRegistry::from_preset(KeymapPreset::Standard, &custom_ov);
    let out_custom = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = st.show(ui, true, &mut vfs, &cfg, &custom_km, &pal);
        });
    }));
    assert!(
        find_text_pos(&out_custom.shapes, "Alt+Shift+F").is_some(),
        "Find Results empty state must query live FindInFiles shortcut"
    );
    assert!(
        find_text_pos(&out_custom.shapes, "Ctrl+Shift+F").is_none(),
        "Find Results empty state must not hardcode Ctrl+Shift+F"
    );

    let mut unbound_ov = HashMap::new();
    unbound_ov.insert("FindInFiles".into(), "none".into());
    let unbound_km = KeymapRegistry::from_preset(KeymapPreset::Standard, &unbound_ov);
    let out_unbound = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = st.show(ui, true, &mut vfs, &cfg, &unbound_km, &pal);
        });
    }));
    assert!(
        find_text_pos(
            &out_unbound.shapes,
            "Use Find in Files → Open in Find Window"
        )
        .is_some(),
        "Unbound FindInFiles should fall back cleanly to action name"
    );
}
