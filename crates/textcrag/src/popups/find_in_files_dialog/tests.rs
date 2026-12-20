use super::*;
use crag_core::{KeymapPreset, KeymapRegistry, ThemeKind};
use egui::{Event, Modifiers, PointerButton, RawInput};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

fn test_keymap() -> &'static KeymapRegistry {
    static KEYMAP: OnceLock<KeymapRegistry> = OnceLock::new();
    KEYMAP.get_or_init(|| KeymapRegistry::from_preset(KeymapPreset::Standard, &HashMap::new()))
}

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

fn test_pal() -> ThemePalette {
    ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0)
}

fn raw(mut events: Vec<Event>, time: f64) -> RawInput {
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
        time: Some(time),
        events,
        ..Default::default()
    }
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
fn find_in_files_scopes_recompute_and_regex_error() {
    let dir = TempTestDir::new("fif_scopes");
    let root = dir.path();
    let sub = root.join("nested");
    std::fs::create_dir_all(&sub).unwrap();
    let f1 = root.join("alpha.rs");
    let f2 = sub.join("beta.rs");
    std::fs::write(&f1, "fn alpha_needle() {\n    let alpha_needle = 1;\n}\n").unwrap();
    std::fs::write(&f2, "fn beta_needle() {}\n").unwrap();

    let mut vfs = WorkspaceVfs::default();
    let _ = vfs.open_file(&f1).unwrap();
    let mut vcs_changed = HashSet::new();
    vcs_changed.insert(f2.clone());

    let mut dlg = FindInFilesDialog::default();
    // Multiline initial query is ignored
    dlg.trigger(false, Some("line1\nline2".into()), Some(root));
    assert!(dlg.opts.query.is_empty());
    assert!(!dlg.dir_input.is_empty());

    // Single-line query
    dlg.trigger(false, Some("needle".into()), Some(root));
    assert_eq!(dlg.opts.query, "needle");

    // InProject with root
    dlg.scope_tab = FindInFilesScopeTab::InProject;
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    assert!(dlg.matches.len() >= 3);

    // InProject without root falls back to OpenFiles
    dlg.recompute(None, &vfs, &vcs_changed);
    assert_eq!(dlg.matches.len(), 2);

    // Directory recursive vs non-recursive
    dlg.scope_tab = FindInFilesScopeTab::Directory;
    dlg.recursive = false;
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    assert_eq!(dlg.matches.len(), 2);
    dlg.recursive = true;
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    assert_eq!(dlg.matches.len(), 3);

    // OpenFiles
    dlg.scope_tab = FindInFilesScopeTab::OpenFiles;
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    assert_eq!(dlg.matches.len(), 2);

    // VcsChanged
    dlg.scope_tab = FindInFilesScopeTab::VcsChanged;
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    assert_eq!(dlg.matches.len(), 1);

    // Invalid regex sets regex_error
    dlg.opts.use_regex = true;
    dlg.opts.query = "[unclosed".into();
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    assert!(dlg.regex_error.is_some());
    assert!(dlg.matches.is_empty());

    // Empty query clears error & matches
    dlg.opts.query.clear();
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    assert!(dlg.regex_error.is_none());
    assert!(dlg.matches.is_empty());
}

#[test]
fn find_in_files_ui_controls_tabs_replace_keyboard_and_live_preview() {
    let dir = TempTestDir::new("fif_ui");
    let root = dir.path();
    let f1 = root.join("one.rs");
    let f2 = root.join("two.rs");
    std::fs::write(&f1, "fn target_one() {\n    let target_two = 1;\n}\n").unwrap();
    std::fs::write(&f2, "// target comment\nfn other() {}\n").unwrap();

    let mut vfs = WorkspaceVfs::default();
    let _ = vfs.open_file(&f1).unwrap();
    let mut vcs_changed = HashSet::new();
    vcs_changed.insert(f2.clone());

    let cfg = AppConfig::default();
    let pal = test_pal();
    let view = FindInFilesContext {
        project_root: Some(root),
        vcs_changed: &vcs_changed,
        open_buffer_ids: None,
        cfg: &cfg,
        keymap: test_keymap(),
        pal: &pal,
        async_search: false,
    };
    let ctx = crate::theme::test_egui_ctx();
    let mut dlg = FindInFilesDialog::default();
    let mut out = FindInFilesOutcome::default();
    let mut t = 1.0;

    // Closed state
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    assert!(!dlg.was_open);

    // Open with empty query -> renders "No matches" and empty preview message
    dlg.trigger(false, None, Some(root));
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    t += 0.1;
    let f_empty = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    assert!(find_text(&f_empty, "No matches").is_some());
    assert!(find_text(&f_empty, "Type a search query above").is_some());

    // Type query into focused Find box -> triggers qr.changed() and recompute
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::Text("target".into())], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    t += 0.1;
    let f_matches = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    assert_eq!(dlg.matches.len(), 3);
    assert!(dlg.last_window_rect.is_some());

    // Toggle Cc, W, .*, AB buttons
    for lbl in ["Cc", "W", ".*", "AB"] {
        let p = find_exact(&f_matches, lbl).expect(lbl);
        t += 0.1;
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(p), t), |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        }));
    }
    assert!(dlg.opts.case_sensitive);
    assert!(dlg.opts.whole_word);
    assert!(dlg.opts.use_regex);
    assert!(dlg.opts.preserve_case);

    // Toggle them back off so we have matches again
    for lbl in ["Cc", "W", ".*"] {
        let p = find_exact(&f_matches, lbl).expect(lbl);
        t += 0.1;
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(p), t), |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        }));
    }

    // Open Context Filter combo box and select "In Comments" then back to "Anywhere"
    t += 0.1;
    let f_ctx = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    let combo_pos = find_exact(&f_ctx, "Anywhere").expect("context combo");
    t += 0.1;
    let f_combo =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(combo_pos), t), |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        }));
    t += 0.1;
    let f_combo2 = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    let comments_pos = find_exact(&f_combo2, "In Comments")
        .or_else(|| find_exact(&f_combo, "In Comments"))
        .expect("In Comments item");
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(click_evs(comments_pos), t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    assert_eq!(dlg.opts.context_filter, LexicalContextFilter::InComments);
    dlg.opts.context_filter = LexicalContextFilter::Anywhere;
    dlg.recompute(Some(root), &vfs, &vcs_changed);

    // Switch scope tabs: Directory (+ toggle Recursively), Open Files, VCS Changed, In Project
    t += 0.1;
    let f_tabs = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    let dir_tab = find_exact(&f_tabs, "Directory").expect("Directory tab");
    t += 0.1;
    let f_dir =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(dir_tab), t), |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        }));
    assert_eq!(dlg.scope_tab, FindInFilesScopeTab::Directory);
    t += 0.1;
    let f_dir2 = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    let rec_cb = find_exact(&f_dir2, "Recursively")
        .or_else(|| find_exact(&f_dir, "Recursively"))
        .expect("Recursively checkbox");
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(rec_cb), t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    assert!(!dlg.recursive);

    assert!(
        find_exact(&f_tabs, "VCS Changed").is_none(),
        "Find in Files modal must label the Git scope as 'Git Changed', not 'VCS Changed'"
    );
    for (lbl, expected) in [
        ("Open Files", FindInFilesScopeTab::OpenFiles),
        ("Git Changed", FindInFilesScopeTab::VcsChanged),
        ("In Project", FindInFilesScopeTab::InProject),
    ] {
        let p = find_exact(&f_tabs, lbl).expect(lbl);
        t += 0.1;
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(p), t), |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        }));
        assert_eq!(dlg.scope_tab, expected);
    }

    // ArrowDown & ArrowUp navigation + hover/click/double-click on match row
    dlg.selected = 99; // test clamp
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    assert!(dlg.selected < dlg.matches.len());

    dlg.selected = 0;
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::ArrowDown, Modifiers::NONE)], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    assert_eq!(dlg.selected, 1);
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::ArrowUp, Modifiers::NONE)], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    assert_eq!(dlg.selected, 0);

    // Hover & click second match row
    t += 0.1;
    let f_rows = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    let row2_pos = find_text(&f_rows, "target_two").expect("second match row");
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::PointerMoved(row2_pos)], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    t += 0.1;
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(row2_pos), t), |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        }));
    assert_eq!(dlg.selected, 1);

    // Preview pane is strictly read-only: typing does not edit the preview buffer
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    ctx.memory_mut(|m| m.surrender_focus(egui::Id::NULL));
    let text_before = dlg
        .preview
        .buf_id
        .and_then(|id| vfs.get(id))
        .map(crag_core::TextBuffer::text);
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::Text("Z".into())], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    let text_after = dlg
        .preview
        .buf_id
        .and_then(|id| vfs.get(id))
        .map(crag_core::TextBuffer::text);
    assert_eq!(
        text_before, text_after,
        "read-only preview must ignore typed text"
    );

    // Pressing plain Enter opens the selected match in the main editor
    t += 0.1;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Enter, Modifiers::NONE)], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    assert!(out.open_in_editor.is_some());
    assert!(!dlg.open);

    // Reopen and verify "Open in Main Editor" button
    dlg.trigger(false, Some("target".into()), Some(root));
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    t += 0.5;
    let f_prev = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    let open_main = find_exact(&f_prev, "Open in Main Editor").expect("Open in Main Editor");
    t += 0.1;
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(open_main), t), |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        }));
    assert!(out.open_in_editor.is_some());
    assert!(!dlg.open);

    // Double-click match row opens in editor
    dlg.trigger(false, Some("target".into()), Some(root));
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    t += 0.5;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    t += 0.1;
    let f_dc = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    let row0 = find_text(&f_dc, "target_one").expect("row 0");
    t += 0.05;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(row0), t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    t += 0.05;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(row0), t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    assert!(out.open_in_editor.is_some());
    assert!(!dlg.open);

    // Replace mode + Replace All button
    dlg.trigger(true, Some("target".into()), Some(root));
    dlg.replacement = "renamed".into();
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    t += 0.5;
    let f_rep = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    let rep_all = find_exact(&f_rep, "Replace All").expect("Replace All");
    t += 0.1;
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(rep_all), t), |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        }));
    assert!(out.replace_all_requested);
    assert!(!dlg.open);

    // Open in Find Window button & Ctrl+Enter & Close & Escape + Regex Error rendering
    dlg.trigger(false, Some("target".into()), Some(root));
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    t += 0.5;
    let f_pin = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    let pin_btn = find_exact(&f_pin, "Open in Find Window").expect("Open in Find Window");
    t += 0.1;
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(pin_btn), t), |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        }));
    assert!(out.pin_to_find_window);
    assert!(!dlg.open);

    // Ctrl+Enter shortcut
    dlg.trigger(false, Some("target".into()), Some(root));
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    t += 0.5;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Enter, Modifiers::CTRL)], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    assert!(out.pin_to_find_window);
    assert!(!dlg.open);

    // Regex error display + Close button
    dlg.trigger(false, Some("[bad".into()), Some(root));
    dlg.opts.use_regex = true;
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    t += 0.5;
    let f_err = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        out = dlg.show(ctx, &mut vfs, &view);
    }));
    assert!(find_text(&f_err, "Regex error:").is_some());
    let close_btn = find_exact(&f_err, "Close").expect("Close");
    t += 0.1;
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(close_btn), t), |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        }));
    assert!(!dlg.open);

    // Escape
    dlg.trigger(false, None, Some(root));
    t += 0.5;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape, Modifiers::NONE)], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    assert!(!dlg.open);
}

#[test]
fn find_in_files_preview_syntax_cache_reuses_and_invalidates() {
    let dir = TempTestDir::new("fif_syntax_cache");
    let root = dir.path();
    let f1 = root.join("one.rs");
    std::fs::write(&f1, "fn target_fn() { let x = 1; }\n").unwrap();

    let mut vfs = WorkspaceVfs::default();
    let vcs_changed = HashSet::new();
    let cfg = AppConfig::default();
    let pal = test_pal();
    let view = FindInFilesContext {
        project_root: Some(root),
        vcs_changed: &vcs_changed,
        open_buffer_ids: None,
        cfg: &cfg,
        keymap: test_keymap(),
        pal: &pal,
        async_search: false,
    };
    let ctx = crate::theme::test_egui_ctx();
    let mut dlg = FindInFilesDialog::default();
    dlg.trigger(false, Some("target_fn".into()), Some(root));
    dlg.recompute(Some(root), &vfs, &vcs_changed);

    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], 1.0), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));
    let snap1 = Arc::clone(&dlg.preview.syntax_cache.as_ref().unwrap().3);

    // Second frame with unchanged preview buffer reuses exact same Arc
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], 1.1), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));
    assert!(Arc::ptr_eq(
        &snap1,
        &dlg.preview.syntax_cache.as_ref().unwrap().3
    ));

    // Mutating the preview buffer bumps version and updates the syntax cache
    let bid = dlg.preview.buf_id.unwrap();
    let mut carets = crag_core::CaretSet::single(0);
    vfs.get_mut(bid)
        .unwrap()
        .replace_all_text("fn target_fn() { let y = 2; }\n", &mut carets);
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], 1.2), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));
    assert!(!Arc::ptr_eq(
        &snap1,
        &dlg.preview.syntax_cache.as_ref().unwrap().3
    ));
}

#[test]
fn find_in_files_async_search_delivers_results_and_cancels_on_close() {
    let dir = TempTestDir::new("fif_async");
    let root = dir.path();
    let f1 = root.join("async_hit.rs");
    std::fs::write(&f1, "fn async_needle() {}\n").unwrap();

    let mut vfs = WorkspaceVfs::default();
    let vcs_changed = HashSet::new();
    let cfg = AppConfig::default();
    let pal = test_pal();
    let view = FindInFilesContext {
        project_root: Some(root),
        vcs_changed: &vcs_changed,
        open_buffer_ids: None,
        cfg: &cfg,
        keymap: test_keymap(),
        pal: &pal,
        async_search: true,
    };
    let ctx = crate::theme::test_egui_ctx();
    let mut dlg = FindInFilesDialog::default();
    dlg.trigger(false, Some("async_needle".into()), Some(root));

    let mut t = 1.0;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));
    for _ in 0..50 {
        if !dlg.is_searching && !dlg.matches.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        t += 0.05;
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
            let _ = dlg.show(ctx, &mut vfs, &view);
        }));
    }
    assert!(!dlg.is_searching);
    assert_eq!(dlg.matches.len(), 1);
    assert_eq!(dlg.matches[0].rel_path, "async_hit.rs");

    // Closing cancels any active worker state cleanly
    dlg.open = false;
    t += 0.05;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));
    assert!(!dlg.is_searching);
}

#[test]
fn find_in_files_model_and_virtualized_match_list_unit_tests() {
    assert!(!FindInFilesModel::should_accept_initial_query(""));
    assert!(!FindInFilesModel::should_accept_initial_query("a\nb"));
    assert!(FindInFilesModel::should_accept_initial_query("needle"));
    assert!(FindInFilesModel::validate_file_mask("*.rs, !*test*").is_ok());

    assert_eq!(FindInFilesModel::clamp_selection(5, 0), 0);
    assert_eq!(FindInFilesModel::clamp_selection(5, 3), 2);
    assert_eq!(FindInFilesModel::step_selection_down(2, 3), 0);
    assert_eq!(FindInFilesModel::step_selection_up(0, 3), 2);

    // Scroll-offset math keeps selected row inside the viewport (including wrap-around to row 1999)
    let off_down = FindInFilesModel::scroll_offset_for_row(1999, 28.0, 0.0, 200.0, 2000);
    assert!((off_down - (2000.0 * 28.0 - 200.0)).abs() < 0.01);
    let off_up = FindInFilesModel::scroll_offset_for_row(0, 28.0, off_down, 200.0, 2000);
    assert!(off_up.abs() < 0.01);

    assert!(FindInFilesModel::can_replace_all(false, 2, None, None));
    assert!(!FindInFilesModel::can_replace_all(true, 2, None, None));
    assert!(!FindInFilesModel::can_replace_all(false, 0, None, None));
    assert!(!FindInFilesModel::can_replace_all(
        false,
        2,
        Some("bad mask"),
        None
    ));
    assert_eq!(
        FindInFilesModel::match_count_label(true, 2000),
        "2000+ matches (showing first 2000)"
    );
    assert_eq!(
        FindInFilesModel::match_count_label(false, 7),
        "7 matches found"
    );

    // Virtualized rendering of 2,000 matches only paints the visible window of rows
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let cfg = AppConfig::default();
    let mut vfs = WorkspaceVfs::default();
    let vcs_changed = HashSet::new();
    let view = FindInFilesContext {
        project_root: None,
        vcs_changed: &vcs_changed,
        open_buffer_ids: None,
        cfg: &cfg,
        keymap: test_keymap(),
        pal: &pal,
        async_search: false,
    };
    let mut dlg = FindInFilesDialog {
        open: true,
        matches: (0..2000)
            .map(|i| FileSearchMatch {
                path: PathBuf::from(format!("src/file_{i}.rs")),
                rel_path: format!("src/file_{i}.rs"),
                line: i,
                end_line: i,
                col_start: 0,
                col_end: 6,
                byte_start: 0,
                byte_end: 6,
                line_preview: format!("match_row_{i:04}"),
                matched_text: "match".into(),
                source_hash: None,
            })
            .collect(),
        ..Default::default()
    };
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], 1.0), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));
    let full = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], 1.1), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));
    let mut painted = Vec::new();
    collect_texts(&full.shapes, &mut painted);
    let painted_rows = painted
        .iter()
        .filter(|(t, _)| t.starts_with("match_row_"))
        .count();
    assert!(
        painted_rows > 0 && painted_rows < 60,
        "virtualized match list should paint only visible rows, painted {painted_rows}"
    );
}

#[test]
fn find_in_files_dialog_surfaces_oversized_closed_file_omission_and_searches_when_open() {
    let dir = TempTestDir::new("fif_oversized");
    let root = dir.path();
    let huge = root.join("huge.txt");
    let mut bytes = vec![b'a'; crag_search::MAX_SEARCHABLE_FILE_BYTES as usize + 32];
    bytes[0..6].copy_from_slice(b"needle");
    std::fs::write(&huge, &bytes).unwrap();

    let mut vfs = WorkspaceVfs::default();
    let vcs_changed = HashSet::new();
    let cfg = AppConfig::default();
    let pal = test_pal();
    let view = FindInFilesContext {
        project_root: Some(root),
        vcs_changed: &vcs_changed,
        open_buffer_ids: None,
        cfg: &cfg,
        keymap: test_keymap(),
        pal: &pal,
        async_search: false,
    };
    let ctx = crate::theme::test_egui_ctx();
    let mut dlg = FindInFilesDialog::default();
    dlg.trigger(false, Some("needle".into()), Some(root));
    dlg.recompute(Some(root), &vfs, &vcs_changed);

    assert!(dlg.matches.is_empty());
    assert_eq!(dlg.skipped_oversized_files, vec!["huge.txt".to_string()]);

    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], 1.0), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));
    let out = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], 1.1), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));
    assert!(
        find_text(&out, "1 closed file > 4 MiB skipped").is_some(),
        "empty search result must clearly surface skipped >4 MiB file"
    );
    assert!(find_text(&out, "No matches in searched files").is_some());

    // Opening the oversized file in VFS allows searching its contents and clears skipped_oversized_files.
    let _ = vfs.open_file(&huge).unwrap();
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    assert_eq!(dlg.matches.len(), 1);
    assert!(dlg.skipped_oversized_files.is_empty());
}

#[test]
fn escape_and_navigation_keys_do_not_act_behind_open_context_filter_combobox() {
    let dir = TempTestDir::new("fif_combo_esc");
    let root = dir.path();
    let f1 = root.join("sample.rs");
    std::fs::write(&f1, "let needle = 1;\nlet needle = 2;\n").unwrap();

    let mut vfs = WorkspaceVfs::default();
    let vcs_changed = HashSet::new();
    let cfg = AppConfig::default();
    let pal = test_pal();
    let view = FindInFilesContext {
        project_root: Some(root),
        vcs_changed: &vcs_changed,
        open_buffer_ids: None,
        cfg: &cfg,
        keymap: test_keymap(),
        pal: &pal,
        async_search: false,
    };
    let ctx = crate::theme::test_egui_ctx();
    let mut dlg = FindInFilesDialog::default();
    dlg.trigger(false, Some("needle".into()), Some(root));
    dlg.recompute(Some(root), &vfs, &vcs_changed);
    assert_eq!(dlg.matches.len(), 2);
    assert_eq!(dlg.selected, 0);

    let mut t = 1.0;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));
    t += 0.2;
    let f_open = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));

    // Click the fif_ctx ComboBox ("Anywhere") to open its popup
    let combo_pos =
        find_exact(&f_open, LexicalContextFilter::Anywhere.label()).expect("fif_ctx combo");
    t += 0.2;
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(combo_pos), t), |ctx| {
            let _ = dlg.show(ctx, &mut vfs, &view);
        }));
    t += 0.2;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![], t), |ctx| {
        let _ = dlg.show(ctx, &mut vfs, &view);
    }));
    assert!(
        egui::Popup::is_any_open(&ctx),
        "fif_ctx ComboBox popup should be open"
    );

    // ArrowDown & Enter must NOT move selection or open match while ComboBox popup is open
    t += 0.2;
    let mut out = FindInFilesOutcome::default();
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::ArrowDown, Modifiers::NONE)], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    assert_eq!(
        dlg.selected, 0,
        "ArrowDown must not move match selection behind open ComboBox"
    );
    assert!(dlg.open);

    t += 0.2;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Enter, Modifiers::NONE)], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    assert!(
        out.open_in_editor.is_none(),
        "Enter must not open match behind open ComboBox"
    );
    assert!(dlg.open);

    // First Escape closes only the ComboBox, NOT FindInFilesDialog
    t += 0.2;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape, Modifiers::NONE)], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    assert!(
        dlg.open,
        "Escape while fif_ctx ComboBox is open must not close FindInFilesDialog"
    );
    assert!(
        !egui::Popup::is_any_open(&ctx),
        "fif_ctx ComboBox popup should close on Escape"
    );

    // Second Escape closes FindInFilesDialog
    t += 0.2;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape, Modifiers::NONE)], t),
        |ctx| {
            out = dlg.show(ctx, &mut vfs, &view);
        },
    ));
    assert!(!dlg.open, "Second Escape must close FindInFilesDialog");
}
