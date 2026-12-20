use super::*;
use crag_core::ThemeKind;
use egui::{Event, Modifiers, PointerButton, RawInput};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

struct TempTestDir(PathBuf);

impl TempTestDir {
    fn new(prefix: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("textcrag_{prefix}_{}_{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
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
fn toggle_value_for_covers_all_toggles_and_fallback() {
    let cfg = AppConfig {
        auto_save_on_focus_loss: false,
        auto_save_idle_enabled: true,
        show_whitespaces: true,
        soft_wrap: true,
        show_indent_guides: true,
        show_navigation_bar: true,
        show_status_bar: true,
        show_line_numbers: true,
        ..Default::default()
    };

    for id in [
        ActionId::ToggleAutoSave,
        ActionId::ToggleShowWhitespaces,
        ActionId::ToggleSoftWrap,
        ActionId::ToggleIndentGuides,
        ActionId::ToggleNavigationBar,
        ActionId::ToggleStatusBar,
        ActionId::ToggleLineNumbers,
    ] {
        assert!(
            SearchAllIndex::toggle_value_for(id, &cfg),
            "expected true for {id:?}"
        );
    }
    assert!(!SearchAllIndex::toggle_value_for(ActionId::SaveAll, &cfg));
}

#[test]
fn search_all_all_tabs_suffix_jump_toggles_and_keyboard() {
    let dir = TempTestDir::new("search_all");
    let f_main = dir.path().join("engine.rs");
    let f_recent = dir.path().join("recent_note.md");
    std::fs::write(
        &f_main,
        "pub struct Reactor {}\npub fn ignite_reactor() {}\n",
    )
    .unwrap();
    std::fs::write(&f_recent, "# Recent note\n").unwrap();

    let index = WorkspaceIndex::new();
    index.rebuild_sync(dir.path());
    let recent = vec![f_recent.clone()];
    let root = Some(dir.path());
    let cfg = AppConfig::default();
    let keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let mut cfg = cfg;
    cfg.show_whitespaces = false;
    cfg.show_line_numbers = true;
    let dark_pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let light_pal = ThemePalette::for_theme(ThemeKind::LimestoneLight, 15.0);

    let ctx = crate::theme::test_egui_ctx();
    let mut se = SearchAllState::default();
    let mut out = SearchAllOutcome::default();

    // Closed state
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        out = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: root,
                keymap: &keymap,
                cfg: &cfg,
                pal: &dark_pal,
            },
        );
    }));
    assert!(out.open_file.is_none());
    assert!(out.run_action.is_none());

    // Open on All tab with empty query -> MRU recent file surfaces first!
    se.open_with(SearchAllTab::All);
    assert_eq!(se.tab, SearchAllTab::All);
    let (full_all, _) = settle(&ctx, |ctx| {
        se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: root,
                keymap: &keymap,
                cfg: &cfg,
                pal: &dark_pal,
            },
        )
    });
    let cached_empty = se.cached_results.as_ref().expect("cached results");
    assert!(
        matches!(
            cached_empty.items.first(),
            Some(SearchResultItem::File { path, .. }) if path == &f_recent
        ),
        "Empty-query Search All should surface MRU recent files first"
    );

    for expected_tab in [
        SearchAllTab::Files,
        SearchAllTab::Actions,
        SearchAllTab::All,
    ] {
        let _ = crate::test_support::discard_textures(ctx.run_pass(
            raw(vec![key_ev(Key::Tab)]),
            |ctx| {
                out = se.show(
                    ctx,
                    &SearchAllContext {
                        index: &index,
                        recent_files: &recent,
                        project_root: root,
                        keymap: &keymap,
                        cfg: &cfg,
                        pal: &dark_pal,
                    },
                );
            },
        ));
        assert_eq!(se.tab, expected_tab);
    }

    // Hover & click Files tab
    let files_tab = find_exact(&full_all, "Files").expect("Files tab");
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::PointerMoved(files_tab)]),
        |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &recent,
                    project_root: root,
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &dark_pal,
                },
            );
        },
    ));
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(files_tab)), |ctx| {
        out = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: root,
                keymap: &keymap,
                cfg: &cfg,
                pal: &dark_pal,
            },
        );
    }));
    assert_eq!(se.tab, SearchAllTab::Files);

    // File:line:col suffix jump via Enter
    se.query = "engine.rs:10:2".into();
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &recent,
                    project_root: root,
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &dark_pal,
                },
            );
        }));
    assert_eq!(out.open_file, Some((f_main.clone(), Some(9), Some(1))));
    assert!(!se.open);

    // Leading `:line:col` Go to Line jump (Ctrl+G) via open_goto_line and Enter
    se.open_goto_line(42, 5);
    assert_eq!(se.query, ":42:5");
    let f_goto = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        out = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: root,
                keymap: &keymap,
                cfg: &cfg,
                pal: &dark_pal,
            },
        );
    }));
    assert!(find_text(&f_goto, "Go to Line 42, Column 5").is_some());
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &recent,
                    project_root: root,
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &dark_pal,
                },
            );
        }));
    assert_eq!(out.goto_line, Some((41, 4)));
    assert!(!se.open);

    // Leading `:7` (line only) jump via click
    se.open_with(SearchAllTab::All);
    se.query = ":7".into();
    let f_line = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        out = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: root,
                keymap: &keymap,
                cfg: &cfg,
                pal: &dark_pal,
            },
        );
    }));
    let goto_pos = find_text(&f_line, "Go to Line 7").expect("Go to Line 7 row");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(goto_pos)), |ctx| {
        out = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: root,
                keymap: &keymap,
                cfg: &cfg,
                pal: &dark_pal,
            },
        );
    }));
    assert_eq!(out.goto_line, Some((6, 0)));
    assert!(!se.open);

    // Actions tab: toggle action (ON and OFF, dark & light) stays open on Enter!
    se.open_with(SearchAllTab::Actions);
    se.query = "Whitespaces".into();
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        out = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: root,
                keymap: &keymap,
                cfg: &cfg,
                pal: &light_pal,
            },
        );
    }));
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &recent,
                    project_root: root,
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &dark_pal,
                },
            );
        }));
    assert_eq!(out.run_action, Some(ActionId::ToggleShowWhitespaces));
    assert!(se.open, "toggle action should keep Search All open");

    // Toggle ON state in dark & light themes + unselected toggle OFF
    cfg.show_whitespaces = true;
    se.query = "Toggle".into();
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        out = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: root,
                keymap: &keymap,
                cfg: &cfg,
                pal: &light_pal,
            },
        );
    }));
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        out = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: root,
                keymap: &keymap,
                cfg: &cfg,
                pal: &dark_pal,
            },
        );
    }));

    // Non-toggle action closes popup on Enter
    se.query = "Save All".into();
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &recent,
                    project_root: root,
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &dark_pal,
                },
            );
        }));
    assert_eq!(out.run_action, Some(ActionId::SaveAll));
    assert!(!se.open);

    // Nothing found + typing in search box + Escape
    se.open_with(SearchAllTab::All);
    se.query = "zzzz_no_match_ever".into();
    let f_none = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        out = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: root,
                keymap: &keymap,
                cfg: &cfg,
                pal: &dark_pal,
            },
        );
    }));
    assert!(find_text(&f_none, "Nothing found").is_some());

    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::Text("x".into())]),
        |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &recent,
                    project_root: root,
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &dark_pal,
                },
            );
        },
    ));
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape)]),
        |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &recent,
                    project_root: root,
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &dark_pal,
                },
            );
        },
    ));
    assert!(!se.open);
}

#[test]
fn search_all_result_cache_reuses_and_invalidates_on_config_toggles() {
    let dir = TempTestDir::new("se_cache");
    std::fs::write(dir.path().join("alpha.rs"), "pub fn alpha_fn() {}\n").unwrap();

    let index = WorkspaceIndex::new();
    index.rebuild_sync(dir.path());
    let mut cfg = AppConfig::default();
    let keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let ctx = crate::theme::test_egui_ctx();

    let mut se = SearchAllState::default();
    se.open_with(SearchAllTab::Actions);
    se.query = "Whitespaces".into();

    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &[],
                project_root: Some(dir.path()),
                keymap: &keymap,
                cfg: &cfg,
                pal: &pal,
            },
        );
    }));
    let ptr1 = se.cached_results.as_ref().unwrap().items.as_ptr();
    let bits1 = se.cached_results.as_ref().unwrap().key.toggle_bits;

    // Second identical frame reuses cached Vec allocation without rebuilding
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &[],
                project_root: Some(dir.path()),
                keymap: &keymap,
                cfg: &cfg,
                pal: &pal,
            },
        );
    }));
    let ptr2 = se.cached_results.as_ref().unwrap().items.as_ptr();
    assert_eq!(ptr1, ptr2);

    // Toggling show_whitespaces changes toggle_bits and refreshes cached Action toggle_state
    cfg.show_whitespaces = !cfg.show_whitespaces;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &[],
                project_root: Some(dir.path()),
                keymap: &keymap,
                cfg: &cfg,
                pal: &pal,
            },
        );
    }));
    let cached = se.cached_results.as_ref().unwrap();
    assert_ne!(cached.key.toggle_bits, bits1);
    let has_updated_toggle = cached.items.iter().any(|item| {
        matches!(
            item,
            SearchResultItem::Action {
                id: ActionId::ToggleShowWhitespaces,
                toggle_state: Some(v),
                ..
            } if *v == cfg.show_whitespaces
        )
    });
    assert!(has_updated_toggle);

    // Changing custom_shortcuts also changes toggle_bits
    let bits2 = cached.key.toggle_bits;
    cfg.custom_shortcuts
        .insert("SaveAll".into(), "Ctrl+Alt+S".into());
    assert_ne!(SearchAllIndex::config_toggle_bits(&cfg), bits2);
}

#[test]
fn search_all_gt_prefix_theme_keymap_and_outside_click_dismissal() {
    let dir = TempTestDir::new("se_phase3");
    std::fs::write(dir.path().join("theme_demo.rs"), "fn main() {}\n").unwrap();

    let index = WorkspaceIndex::new();
    index.rebuild_sync(dir.path());
    let cfg = AppConfig::default();
    let keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let ctx = crate::theme::test_egui_ctx();

    let mut se = SearchAllState::default();
    se.open_with(SearchAllTab::All);
    se.query = ">Theme: Limestone".into();
    let (_, _) = settle(&ctx, |ctx| {
        se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &[],
                project_root: Some(dir.path()),
                keymap: &keymap,
                cfg: &cfg,
                pal: &pal,
            },
        )
    });

    // `>` prefix must exclude file matches (`theme_demo.rs`) and return SetTheme item
    let cached = se.cached_results.as_ref().expect("cached items");
    assert!(!cached.items.is_empty());
    assert!(
        cached
            .items
            .iter()
            .all(|it| !matches!(it, SearchResultItem::File { .. })),
        ">` prefix must route strictly to Actions/Settings, not files"
    );
    let mut out = SearchAllOutcome::default();
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &[],
                    project_root: Some(dir.path()),
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &pal,
                },
            );
        }));
    assert_eq!(out.set_theme, Some(ThemeKind::LimestoneLight));
    assert!(!se.open);

    // `>Keymap: Standard` emits set_keymap outcome
    se.open_with(SearchAllTab::All);
    se.query = ">Keymap: Standard".into();
    let (_, _) = settle(&ctx, |ctx| {
        se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &[],
                project_root: Some(dir.path()),
                keymap: &keymap,
                cfg: &cfg,
                pal: &pal,
            },
        )
    });
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &[],
                    project_root: Some(dir.path()),
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &pal,
                },
            );
        }));
    assert_eq!(out.set_keymap, Some(KeymapPreset::Standard));
    assert!(!se.open);

    // Outside click dismisses popup after frame 1
    se.open_with(SearchAllTab::All);
    let (_, _) = settle(&ctx, |ctx| {
        se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &[],
                project_root: Some(dir.path()),
                keymap: &keymap,
                cfg: &cfg,
                pal: &pal,
            },
        )
    });
    assert!(se.open);
    let outside = Pos2::new(8.0, 8.0);
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![
            Event::PointerMoved(outside),
            Event::PointerButton {
                pos: outside,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            Event::PointerButton {
                pos: outside,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ]),
        |ctx| {
            let _ = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &[],
                    project_root: Some(dir.path()),
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &pal,
                },
            );
        },
    ));
    assert!(!se.open, "clicking outside SearchAll should dismiss it");
}

#[test]
fn find_action_clears_previous_query_on_reopen() {
    let dir = TempTestDir::new("se_reopen_clear");
    let index = WorkspaceIndex::new();
    let cfg = AppConfig::default();
    let keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let ctx = crate::theme::test_egui_ctx();

    let mut se = SearchAllState::default();
    let mut out = SearchAllOutcome::default();

    // Open Command Palette, type "minify", execute Minify JSON (closes popup)
    se.open_with(SearchAllTab::Actions);
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        out = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &[],
                project_root: Some(dir.path()),
                keymap: &keymap,
                cfg: &cfg,
                pal: &pal,
            },
        );
    }));
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::Text("minify".into())]),
        |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &[],
                    project_root: Some(dir.path()),
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &pal,
                },
            );
        },
    ));
    assert_eq!(se.query, "minify");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &[],
                    project_root: Some(dir.path()),
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &pal,
                },
            );
        }));
    assert_eq!(out.run_action, Some(ActionId::MinifyJson));
    assert!(!se.open);

    // Reopen Command Palette -> query must be empty so typing "sort json" finds Sort JSON Keys
    se.open_with(SearchAllTab::Actions);
    assert!(
        se.query.is_empty(),
        "reopening Command Palette must clear stale query"
    );
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        out = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &[],
                project_root: Some(dir.path()),
                keymap: &keymap,
                cfg: &cfg,
                pal: &pal,
            },
        );
    }));
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::Text("sort json".into())]),
        |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &[],
                    project_root: Some(dir.path()),
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &pal,
                },
            );
        },
    ));
    assert_eq!(se.query, "sort json");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &[],
                    project_root: Some(dir.path()),
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &pal,
                },
            );
        }));
    assert_eq!(out.run_action, Some(ActionId::SortJsonKeys));
    assert!(!se.open);

    // Switching tabs while ALREADY open keeps the in-progress query
    se.open_with(SearchAllTab::Files);
    se.query = "main".into();
    se.open_with(SearchAllTab::Actions);
    assert_eq!(se.query, "main");
}

#[test]
fn search_all_cache_invalidates_on_project_root_switch_with_same_recent_files() {
    let dir_a = TempTestDir::new("se_proj_a");
    let dir_b = TempTestDir::new("se_proj_b");
    let nested = dir_a.path().join("src");
    std::fs::create_dir_all(&nested).unwrap();
    let file_in_a = nested.join("shared.rs");
    std::fs::write(&file_in_a, "fn a() {}\n").unwrap();

    // Same WorkspaceIndex (same epoch) and same recent_files slice, only `project_root` changes!
    let index = WorkspaceIndex::new();
    let recent = vec![file_in_a.clone()];
    let cfg = AppConfig::default();
    let keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let ctx = crate::theme::test_egui_ctx();

    let mut se = SearchAllState::default();
    se.open_with(SearchAllTab::Files);

    // Render under Project A -> relative path is "src/shared.rs"
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: Some(dir_a.path()),
                keymap: &keymap,
                cfg: &cfg,
                pal: &pal,
            },
        );
    }));
    let sub_a = match se.cached_results.as_ref().unwrap().items.first() {
        Some(SearchResultItem::File { sub, .. }) => sub.clone(),
        other => panic!("expected File item under project A, got {other:?}"),
    };
    assert_eq!(sub_a, "src/shared.rs");

    // Switch project_root to Project B with identical index epoch & recent list -> cache MUST invalidate
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &recent,
                project_root: Some(dir_b.path()),
                keymap: &keymap,
                cfg: &cfg,
                pal: &pal,
            },
        );
    }));
    let cached_b = se.cached_results.as_ref().unwrap();
    assert_eq!(cached_b.key.project_root.as_deref(), Some(dir_b.path()));
    let sub_b = match cached_b.items.first() {
        Some(SearchResultItem::File { sub, .. }) => sub.clone(),
        other => panic!("expected File item under project B, got {other:?}"),
    };
    assert_ne!(
        sub_b, "src/shared.rs",
        "switching project_root must invalidate cached relative path instead of serving stale Project A path"
    );
    assert_eq!(sub_b, file_in_a.display().to_string());
}

#[test]
fn config_toggle_bits_distinguish_all_five_themes_and_auto_palette_selection() {
    let mut bits_set = std::collections::HashSet::new();
    for &theme in ThemeKind::all() {
        let cfg = AppConfig {
            theme,
            ..Default::default()
        };
        bits_set.insert(SearchAllIndex::config_toggle_bits(&cfg));
    }
    assert_eq!(
        bits_set.len(),
        ThemeKind::all().len(),
        "config_toggle_bits must produce a unique cache key for every ThemeKind variant"
    );

    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        theme: ThemeKind::GraphiteSlate,
        ..Default::default()
    };
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    let index = WorkspaceIndex::default();
    let mut se = SearchAllState::default();
    se.open_with(SearchAllTab::Actions);
    se.query = "Theme: Auto".into();

    let (_, _) = settle(&ctx, |ctx| {
        se.show(
            ctx,
            &SearchAllContext {
                index: &index,
                recent_files: &[],
                project_root: None,
                keymap: &keymap,
                cfg: &cfg,
                pal: &pal,
            },
        )
    });
    let mut out = SearchAllOutcome::default();
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = se.show(
                ctx,
                &SearchAllContext {
                    index: &index,
                    recent_files: &[],
                    project_root: None,
                    keymap: &keymap,
                    cfg: &cfg,
                    pal: &pal,
                },
            );
        }));
    assert_eq!(out.set_theme, Some(ThemeKind::Auto));
    assert!(!se.open);
}
