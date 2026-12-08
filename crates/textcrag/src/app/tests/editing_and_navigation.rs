use super::harness::*;
use crate::app::*;
use crag_core::{ActionId, Caret, IndentStyle, LineEnding};
use crag_vcs::{PartialCommitFile, ThreeWayDocument};
use egui::Key;
use std::collections::HashSet;

#[test]
fn view_toggle_actions_persist_config_to_disk() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let cfg_path = tmp.path().join("settings.toml");

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            show_whitespaces: false,
            soft_wrap: false,
            subword_navigation: false,
            show_indent_guides: false,
            show_navigation_bar: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        false,
    );
    app.runtime.test_persistence_dir = Some(tmp.path().to_path_buf());
    app.save_config();

    app.execute_action(&ctx, ActionId::ToggleShowWhitespaces);
    assert!(AppConfig::load_from_path(&cfg_path).show_whitespaces);

    app.execute_action(&ctx, ActionId::ToggleSoftWrap);
    assert!(AppConfig::load_from_path(&cfg_path).soft_wrap);

    app.execute_action(&ctx, ActionId::ToggleSubwordNavigation);
    assert!(AppConfig::load_from_path(&cfg_path).subword_navigation);

    app.execute_action(&ctx, ActionId::ToggleIndentGuides);
    assert!(AppConfig::load_from_path(&cfg_path).show_indent_guides);

    app.execute_action(&ctx, ActionId::ToggleNavigationBar);
    assert!(AppConfig::load_from_path(&cfg_path).show_navigation_bar);
}

#[test]
fn pure_actions_resolve_start_dir_and_comment_prefix() {
    use crate::app::actions::{line_comment_prefix_for_buffer, resolve_start_dir};
    use crag_syntax::LanguageId;
    use std::path::{Path, PathBuf};

    assert_eq!(
        resolve_start_dir(
            Some(Path::new("/repo/src/main.rs")),
            Some(Path::new("/repo"))
        ),
        Some(PathBuf::from("/repo/src"))
    );
    assert_eq!(
        resolve_start_dir(None, Some(Path::new("/repo"))),
        Some(PathBuf::from("/repo"))
    );
    assert_eq!(resolve_start_dir(None, None), None);

    assert_eq!(
        line_comment_prefix_for_buffer(
            Some(Path::new("settings.jsonc")),
            "settings.jsonc",
            LanguageId::Json
        ),
        "//"
    );
    assert_eq!(
        line_comment_prefix_for_buffer(None, "config.JSON5", LanguageId::Json),
        "//"
    );
    assert_eq!(
        line_comment_prefix_for_buffer(Some(Path::new("lib.rs")), "lib.rs", LanguageId::Rust),
        "//"
    );
    assert_eq!(
        line_comment_prefix_for_buffer(
            Some(Path::new("script.py")),
            "script.py",
            LanguageId::Python
        ),
        "#"
    );
    assert_eq!(
        line_comment_prefix_for_buffer(Some(Path::new("go.mod")), "go.mod", LanguageId::IniConf),
        "//"
    );
    assert_eq!(
        line_comment_prefix_for_buffer(
            Some(Path::new(".gitignore")),
            ".gitignore",
            LanguageId::IniConf
        ),
        "#"
    );
    assert_eq!(
        line_comment_prefix_for_buffer(
            Some(Path::new(".env.local")),
            ".env.local",
            LanguageId::IniConf
        ),
        "#"
    );
}

#[test]
fn pure_actions_json_transform_and_status_formatting() {
    use crate::app::actions::{
        apply_json_transform, format_json_transform_status, JsonTransformOutcome,
    };
    use crag_core::{BufferId, CaretSet, TextBuffer};
    use crag_syntax::format_json;

    let mut buf = TextBuffer::from_str(BufferId(1), "data.json", r#"{"b":1,"a":2}"#);
    let mut carets = CaretSet::single(0);
    let out = apply_json_transform(&mut buf, &mut carets, format_json);
    assert_eq!(out, JsonTransformOutcome::Applied);
    assert_eq!(
        format_json_transform_status(&out, "Formatted", "Already", "Invalid"),
        "Formatted"
    );

    let out_again = apply_json_transform(&mut buf, &mut carets, format_json);
    assert_eq!(out_again, JsonTransformOutcome::Unchanged);
    assert_eq!(
        format_json_transform_status(&out_again, "Formatted", "Already", "Invalid"),
        "Already"
    );

    buf.read_only = true;
    let out_ro = apply_json_transform(&mut buf, &mut carets, format_json);
    assert_eq!(out_ro, JsonTransformOutcome::ReadOnly("data.json".into()));
    assert_eq!(
        format_json_transform_status(&out_ro, "Formatted", "Already", "Invalid"),
        "data.json is read-only"
    );

    buf.is_binary = true;
    let out_bin = apply_json_transform(&mut buf, &mut carets, format_json);
    assert_eq!(out_bin, JsonTransformOutcome::Binary("data.json".into()));
    assert_eq!(
        format_json_transform_status(&out_bin, "Formatted", "Already", "Invalid"),
        "data.json is a read-only binary preview"
    );

    let mut invalid_buf = TextBuffer::from_str(BufferId(2), "bad.json", "{not json");
    let out_inv = apply_json_transform(&mut invalid_buf, &mut carets, format_json);
    assert_eq!(out_inv, JsonTransformOutcome::Invalid);
    assert_eq!(
        format_json_transform_status(&out_inv, "Formatted", "Already", "Invalid"),
        "Invalid"
    );
}

#[test]
fn pure_actions_code_nav_pos_filters_comments_and_strings() {
    use crate::app::actions::{compute_code_nav_pos, CodeNavTarget};
    use crag_core::{BufferId, TextBuffer};
    use crag_syntax::{IncrementalTreeCache, LanguageId, RopeAnalyzeParams};

    let src = "fn demo() {\n    let s = \"}\"; // }\n    let x = 1;\n}\n";
    let buf = TextBuffer::from_str(BufferId(1), "demo.rs", src);
    let mut cache = IncrementalTreeCache::default();
    let snap = cache.analyze_rope(RopeAnalyzeParams {
        bid: buf.id,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: 0,
        edits: &[],
        reset_tree: true,
    });
    let open_brace = src.find('{').unwrap();
    let real_close_brace = src.rfind('}').unwrap();
    let inside_body = src.find("let x").unwrap();

    assert_eq!(
        compute_code_nav_pos(&buf, open_brace, Some(&snap), CodeNavTarget::MatchingBrace),
        Some(real_close_brace)
    );
    assert_eq!(
        compute_code_nav_pos(&buf, inside_body, Some(&snap), CodeNavTarget::BlockStart),
        Some(open_brace)
    );
    assert_eq!(
        compute_code_nav_pos(&buf, inside_body, Some(&snap), CodeNavTarget::BlockEnd),
        Some(real_close_brace)
    );
}

#[test]
fn pure_actions_format_multi_file_replace_status() {
    use crate::app::actions::format_multi_file_replace_status;

    assert_eq!(
        format_multi_file_replace_status(5, 2, 0, &[]),
        "Replaced 5 occurrence(s) across 2 file(s)"
    );
    assert_eq!(
        format_multi_file_replace_status(
            3,
            1,
            1,
            &["a.rs (read-only)".into(), "b.rs (binary file)".into()]
        ),
        "Replaced 3 occurrence(s) across 1 file(s) (1 dirty open file(s) updated in memory, not saved); skipped 2 file(s): a.rs (read-only), b.rs (binary file)"
    );
    let many: Vec<String> = (1..=5).map(|i| format!("f{i}.rs (ro)")).collect();
    assert_eq!(
        format_multi_file_replace_status(1, 1, 0, &many),
        "Replaced 1 occurrence(s) across 1 file(s); skipped 5 file(s): f1.rs (ro), f2.rs (ro), f3.rs (ro) (+2 more)"
    );
}

#[test]
fn json_actions_preserve_large_integer_on_disk() {
    let ctx = crate::theme::test_egui_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let json_path = tmp.path().join("config.json");
    let orig = r#"{"z":900719925474099312345,"a":{"y":2,"b":[true,false,null]},"exp":1.25e-11}"#;
    std::fs::write(&json_path, orig).unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_file_at(&json_path, None, None);
    let bid = app.active_buffer_id().unwrap();

    for act in [
        ActionId::FormatJson,
        ActionId::MinifyJson,
        ActionId::SortJsonKeys,
    ] {
        // Reset to original input before each command independently
        if let Some(b) = app.workspace.vfs.get_mut(bid) {
            let mut cs = CaretSet::single(0);
            b.replace_all_text(orig, &mut cs);
        }
        app.execute_action(&ctx, act);
        let text = app.workspace.vfs.get(bid).unwrap().text();
        assert!(
            text.contains("900719925474099312345"),
            "{act:?} rounded large integer: {text}"
        );
        assert!(
            !text.contains("9.007199254740993e+20"),
            "{act:?} produced scientific notation rounding: {text}"
        );
    }

    // Save sorted output to disk and verify exact integer persists
    app.execute_action(&ctx, ActionId::Save);
    let saved = std::fs::read_to_string(&json_path).unwrap();
    assert!(saved.contains("900719925474099312345"));
    assert!(saved.find("\"a\"").unwrap() < saved.find("\"z\"").unwrap());
}

#[test]
fn alt1_alt2_do_not_insert_digits_into_focused_editor() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        keymap_preset: crag_core::KeymapPreset::ClassicIdeWindowsLinux,
        keymap_onboarded: true,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    let bid = app.workspace.vfs.new_untitled("notes.txt", "hello");
    app.open_buffer_in_active_group(bid);
    app.panels.open_left_tw = None;
    app.panels.focus = FocusTarget::Editor;

    let mut raw_alt1 = make_raw(1280.0, 800.0);
    raw_alt1.modifiers = egui::Modifiers::ALT;
    raw_alt1.events.push(egui::Event::Key {
        key: Key::Num1,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::ALT,
    });
    raw_alt1.events.push(egui::Event::Text("1".into()));
    let _ = run_frame(&ctx, &mut app, raw_alt1);
    assert_eq!(app.panels.open_left_tw, Some(ToolWindowId::Project));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "hello");
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Refocus editor and press Alt+2
    app.panels.focus = FocusTarget::Editor;
    let mut raw_alt2 = make_raw(1280.0, 800.0);
    raw_alt2.modifiers = egui::Modifiers::ALT;
    raw_alt2.events.push(egui::Event::Key {
        key: Key::Num2,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::ALT,
    });
    raw_alt2.events.push(egui::Event::Text("2".into()));
    let _ = run_frame(&ctx, &mut app, raw_alt2);
    assert_eq!(app.panels.open_left_tw, Some(ToolWindowId::Commit));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "hello");
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Refocus editor and type unmodified "1" and "2" -> inserts normally
    app.panels.focus = FocusTarget::Editor;
    let mut raw_plain = make_raw(1280.0, 800.0);
    raw_plain.events.push(egui::Event::Key {
        key: Key::Num1,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    raw_plain.events.push(egui::Event::Text("1".into()));
    raw_plain.events.push(egui::Event::Key {
        key: Key::Num2,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    raw_plain.events.push(egui::Event::Text("2".into()));
    let _ = run_frame(&ctx, &mut app, raw_plain);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "12hello");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());
}

#[test]
fn typing_over_multiline_selection_does_not_crash() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("lines.txt");
    let orig = "red\nred\nblue\nKEEP\nTAIL\n";
    std::fs::write(&f, orig).unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_file_at(&f, None, None);
    let bid = app.active_buffer_id().unwrap();
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));

    // Ctrl+A, then type 'x' in a live frame (previously panicked in ropey::Rope::line_to_char)
    app.execute_action(&ctx, ActionId::SelectAll);
    let mut raw_x = make_raw(1280.0, 800.0);
    raw_x.events.push(egui::Event::Text("x".into()));
    let _ = run_frame(&ctx, &mut app, raw_x);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "x");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Undo restores original multiline text
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), orig);

    // Partial multiline selection: select first 3 lines ("red\nred\nblue\n") and type 'y'
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::from_carets(vec![Caret::selection(0, 13)], 0, false);
    }
    let mut raw_y = make_raw(1280.0, 800.0);
    raw_y.events.push(egui::Event::Text("y".into()));
    let _ = run_frame(&ctx, &mut app, raw_y);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "yKEEP\nTAIL\n");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), orig);
}

#[test]
fn json_commands_preserve_duplicate_members() {
    let tmp = tempfile::tempdir().unwrap();
    let input = r#"{"id":1,"id":2,"other":3}"#;
    let ctx = crate::theme::test_egui_ctx();

    for (name, action) in [
        ("format.json", ActionId::FormatJson),
        ("minify.json", ActionId::MinifyJson),
        ("sort.json", ActionId::SortJsonKeys),
    ] {
        let f = tmp.path().join(name);
        std::fs::write(&f, input).unwrap();
        let cfg = AppConfig {
            auto_save_idle_enabled: false,
            auto_save_on_focus_loss: false,
            keymap_onboarded: true,
            ensure_final_newline: false,
            ..Default::default()
        };
        let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
        app.open_file_at(&f, None, None);
        let bid = app.active_buffer_id().unwrap();
        app.execute_action(&ctx, action);
        app.execute_action(&ctx, ActionId::Save);

        let saved = std::fs::read_to_string(&f).unwrap();
        let id1 = saved
            .find("\"id\": 1")
            .or_else(|| saved.find("\"id\":1"))
            .unwrap_or_else(|| panic!("{action:?} dropped first duplicate member: {saved}"));
        let id2 = saved
            .find("\"id\": 2")
            .or_else(|| saved.find("\"id\":2"))
            .unwrap_or_else(|| panic!("{action:?} dropped second duplicate member: {saved}"));
        let other = saved
            .find("\"other\": 3")
            .or_else(|| saved.find("\"other\":3"))
            .unwrap_or_else(|| panic!("{action:?} dropped other member: {saved}"));
        assert!(id1 < id2, "{action:?} reordered duplicate keys: {saved}");
        assert!(other > 0);
        assert_eq!(
            app.workspace.vfs.get(bid).unwrap().text(),
            saved.replace("\r\n", "\n")
        );
    }
}

#[test]
fn line_editing_and_bookmarks_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };

    // Bug 4: Delete Duplicate Lines keeps selection ending right before KEEP
    let f4 = tmp.path().join("lines.txt");
    std::fs::write(&f4, "red\nred\nblue\nKEEP\nTAIL\n").unwrap();
    let mut app = TextCragApp::new_with_config(cfg.clone(), None, None, None, true);
    app.open_file_at(&f4, None, None);
    let b4 = app.active_buffer_id().unwrap();
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::from_carets(vec![Caret::selection(0, 13)], 0, false);
    }
    app.execute_action(&ctx, ActionId::DeleteDuplicateLines);
    assert_eq!(
        app.workspace.vfs.get(b4).unwrap().text(),
        "red\nblue\nKEEP\nTAIL\n"
    );
    let sel_after = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .unwrap()
        .active_tab()
        .unwrap()
        .view
        .carets
        .primary()
        .range();
    assert_eq!(sel_after, (0, 9));
    let mut raw_x = make_raw(1280.0, 800.0);
    raw_x.events.push(egui::Event::Text("x".into()));
    let _ = run_frame(&ctx, &mut app, raw_x);
    assert_eq!(app.workspace.vfs.get(b4).unwrap().text(), "xKEEP\nTAIL\n");

    // Bugs 6 & 7: Move Line Down -> Undo -> Redo preserves caret on `two` and bookmarks follow
    let f6 = tmp.path().join("moves.txt");
    std::fs::write(&f6, "one\ntwo\nthree\nfour\n").unwrap();
    app.open_file_at(&f6, Some(1), Some(0));
    let b6 = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(b6).unwrap().toggle_bookmark(1); // `two`
    app.workspace.vfs.get_mut(b6).unwrap().toggle_bookmark(3); // `four`

    app.execute_action(&ctx, ActionId::MoveLineDown);
    assert_eq!(
        app.workspace
            .vfs
            .get(b6)
            .unwrap()
            .bookmarks
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![2, 3]
    );
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(
        app.workspace
            .vfs
            .get(b6)
            .unwrap()
            .bookmarks
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![1, 3]
    );
    app.execute_action(&ctx, ActionId::Redo);
    assert_eq!(
        app.workspace
            .vfs
            .get(b6)
            .unwrap()
            .bookmarks
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![2, 3]
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut raw_type = make_raw(1280.0, 800.0);
    raw_type.events.push(egui::Event::Text("x".into()));
    let _ = run_frame(&ctx, &mut app, raw_type);
    assert_eq!(
        app.workspace.vfs.get(b6).unwrap().text(),
        "one\nthree\nxtwo\nfour\n"
    );

    // Bug 8: Convert Indents to Spaces preserves visual column when tab follows space
    let f8 = tmp.path().join("mixed.txt");
    std::fs::write(&f8, " \tfirst\n    second\n").unwrap();
    app.open_file_at(&f8, None, None);
    let b8 = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(b8).unwrap().indent_style = IndentStyle::Spaces(4);
    app.execute_action(&ctx, ActionId::ConvertIndentsToSpaces);
    app.execute_action(&ctx, ActionId::Save);
    assert_eq!(
        std::fs::read_to_string(&f8).unwrap().replace("\r\n", "\n"),
        "    first\n    second\n"
    );

    // Bug 9: Delete Line at EOF preserves preceding line's newline (78 0A)
    let f9 = tmp.path().join("rules.txt");
    std::fs::write(&f9, b"x\nlast\n").unwrap();
    app.open_file_at(&f9, Some(1), Some(0));
    let b9 = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(b9).unwrap().line_ending = LineEnding::Lf;
    app.execute_action(&ctx, ActionId::DeleteLine);
    app.execute_action(&ctx, ActionId::Save);
    assert_eq!(std::fs::read(&f9).unwrap(), b"x\n");
}

#[test]
fn clipboard_events_find_selection_brace_nav_and_last_edit_regressions() {
    let ctx = crate::theme::test_egui_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let make_app = || {
        let cfg = AppConfig {
            auto_save_idle_enabled: false,
            auto_save_on_focus_loss: false,
            keymap_onboarded: true,
            ensure_final_newline: false,
            ..Default::default()
        };
        TextCragApp::new_with_config(cfg, None, None, None, true)
    };

    // Bug 10: Windows Event::Copy / Event::Cut / Event::Paste through render_frame
    let clip_f = tmp.path().join("clip.txt");
    std::fs::write(&clip_f, "alpha beta").unwrap();
    let mut app = make_app();
    app.open_file_at(&clip_f, None, None);
    let clip_bid = app.active_buffer_id().unwrap();
    app.panels.open_left_tw = None;
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 760.0));
    // Paste external text via Event::Paste
    let mut r_paste = make_raw(1200.0, 760.0);
    r_paste.events.push(egui::Event::Paste("START ".into()));
    let _ = run_frame(&ctx, &mut app, r_paste);
    assert_eq!(
        app.workspace.vfs.get(clip_bid).unwrap().text(),
        "START alpha beta"
    );
    // Select "alpha" (6..11), send Event::Copy, then move to end and send Event::Paste
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::from_carets(vec![Caret::selection(6, 11)], 0, false);
    }
    let mut r_copy = make_raw(1200.0, 760.0);
    r_copy.events.push(egui::Event::Copy);
    let _ = run_frame(&ctx, &mut app, r_copy);
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some("alpha")
    );
    // Cut "alpha" via Event::Cut
    let mut r_cut = make_raw(1200.0, 760.0);
    r_cut.events.push(egui::Event::Cut);
    let _ = run_frame(&ctx, &mut app, r_cut);
    assert_eq!(
        app.workspace.vfs.get(clip_bid).unwrap().text(),
        "START  beta"
    );

    // Bug 11: Reopening Find with empty selection clears obsolete in_selection range
    let find_f = tmp.path().join("find.txt");
    std::fs::write(&find_f, "aa\nbb\ncat\n").unwrap();
    app.open_file_at(&find_f, None, None);
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.find_bar.opts.in_selection = Some((0, 6));
        tab.view.find_bar.opts.query = "cat".into();
        tab.view.carets = CaretSet::single(10); // EOF, no selection
    }
    app.execute_action(&ctx, ActionId::FindInFile);
    let tab = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap();
    assert!(
        tab.view.find_bar.opts.in_selection.is_none(),
        "reopening Find with no selection must clear obsolete in_selection"
    );
    assert_eq!(tab.view.find_bar.matches.len(), 1);

    // Bug 17: Rust brace & block navigation ignore string and comment braces
    let braces_f = tmp.path().join("braces.rs");
    let braces_src = "fn demo() {\n    let s = \"}\";\n    // {\n    let x = 1;\n}\n";
    std::fs::write(&braces_f, braces_src).unwrap();
    app.open_file_at(&braces_f, Some(0), Some(10)); // on opening '{'
    let b_bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::MoveToMatchingBrace);
    let head1 = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .carets
        .primary()
        .head;
    assert_eq!(
        app.workspace
            .vfs
            .get(b_bid)
            .unwrap()
            .char_to_line_col(head1),
        (4, 0),
        "MoveToMatchingBrace must skip string '}}' and land on function closing brace"
    );
    // From line 4 (`    let x = 1;`, 0-based line 3), MoveToCodeBlockStart must skip `// {`
    app.open_file_at(&braces_f, Some(3), Some(4));
    app.execute_action(&ctx, ActionId::MoveToCodeBlockStart);
    let head2 = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .carets
        .primary()
        .head;
    assert_eq!(
        app.workspace
            .vfs
            .get(b_bid)
            .unwrap()
            .char_to_line_col(head2),
        (0, 10),
        "MoveToCodeBlockStart must skip comment '{{' and land on function opening brace"
    );

    // Bug 18: LastEditLocation tracks DuplicateLineOrSelection in file B over older edit in file A
    let fa = tmp.path().join("file_a.txt");
    let fb = tmp.path().join("file_b.txt");
    let fc = tmp.path().join("file_c.txt");
    let long_a: String = (1..=20)
        .map(|i| format!("line_{i:02} content here\n"))
        .collect();
    std::fs::write(&fa, &long_a).unwrap();
    std::fs::write(&fb, "first line\nsecond line\n").unwrap();
    std::fs::write(&fc, "third file\n").unwrap();
    let mut nav_app = make_app();
    nav_app.open_file_at(&fa, Some(0), Some(0));
    let bid_a = nav_app.active_buffer_id().unwrap();
    nav_app
        .workspace
        .nav_history
        .record_edit(crag_core::canonicalize_loose(&fa), 0, 0);
    nav_app.open_file_at(&fb, Some(0), Some(0));
    nav_app.execute_action(&ctx, ActionId::DuplicateLineOrSelection);
    nav_app.execute_action(&ctx, ActionId::Save);
    nav_app.open_file_at(&fa, Some(0), Some(0));
    nav_app.execute_action(&ctx, ActionId::LastEditLocation);
    let cur_path = nav_app
        .workspace
        .vfs
        .get(nav_app.active_buffer_id().unwrap())
        .and_then(|b| b.path.clone())
        .unwrap();
    assert_eq!(
        cur_path,
        crag_core::canonicalize_loose(&fb),
        "LastEditLocation must jump to file B duplicated via Ctrl+D"
    );
    let _ = bid_a;

    // Bug 19: Navigate Back returns to file A at line 16, col 7 after opening B from Project (line = None)
    let mut back_app = make_app();
    back_app.open_file_at(&fc, None, None);
    back_app.open_file_at(&fa, None, None);
    // Simulate clicking line 16, col 7 (0-based 15, 6)
    let fa_bid = back_app.active_buffer_id().unwrap();
    let pos_16_7 = back_app
        .workspace
        .vfs
        .get(fa_bid)
        .unwrap()
        .line_col_to_char(15, 6);
    if let Some(tab) = back_app
        .workspace
        .splits
        .find_group_mut(back_app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(pos_16_7);
    }
    back_app
        .workspace
        .nav_history
        .record_visit(crag_core::canonicalize_loose(&fa), 15, 6);
    // Open B from Project (`open_file_at(&fb, None, None)`)
    back_app.open_file_at(&fb, None, None);
    // Navigate Back once -> must return to A at line 16, col 7 (not skip A to C!)
    back_app.execute_action(&ctx, ActionId::NavigateBack);
    let back_bid = back_app.active_buffer_id().unwrap();
    let back_buf = back_app.workspace.vfs.get(back_bid).unwrap();
    assert_eq!(
        back_buf.path.as_deref(),
        Some(crag_core::canonicalize_loose(&fa).as_path())
    );
    let back_head = back_app
        .workspace
        .splits
        .find_group(back_app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .carets
        .primary()
        .head;
    assert_eq!(back_buf.char_to_line_col(back_head), (15, 6));

    // Bug 20: ReopenClosedTab restores caret position (line 9, col 9 -> 0-based (8, 8))
    back_app.open_file_at(&fa, Some(8), Some(8));
    back_app.execute_action(&ctx, ActionId::CloseTab);
    back_app.execute_action(&ctx, ActionId::ReopenClosedTab);
    let re_bid = back_app.active_buffer_id().unwrap();
    let re_buf = back_app.workspace.vfs.get(re_bid).unwrap();
    assert_eq!(
        re_buf.path.as_deref(),
        Some(crag_core::canonicalize_loose(&fa).as_path())
    );
    let re_head = back_app
        .workspace
        .splits
        .find_group(back_app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .carets
        .primary()
        .head;
    assert_eq!(
        re_buf.char_to_line_col(re_head),
        (8, 8),
        "ReopenClosedTab must restore line 9, col 9"
    );
}

#[test]
fn load_disk_failure_merge_output_and_two_split_single_replace() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();

    // 1. Failed Load Disk Changes preserves conflict banner and local draft
    let load_fail_path = tmp.path().join("load_fail.rs");
    std::fs::write(&load_fail_path, "v0\n").unwrap();
    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            auto_save_idle_enabled: false,
            auto_save_on_focus_loss: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app.open_file_at(&load_fail_path, None, None);
    let bid_fail = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_fail).unwrap(),
        "// unsaved draft\n",
    );
    std::fs::write(&load_fail_path, "external_v1\n").unwrap();
    app.workspace
        .vfs
        .queue_conflict_from_disk(bid_fail)
        .unwrap();
    assert!(app.workspace.vfs.has_conflict(bid_fail));

    // Delete file before clicking Load Disk Changes -> reload fails, conflict & draft preserved
    std::fs::remove_file(&load_fail_path).unwrap();
    assert!(click_label(
        &ctx,
        &mut app,
        "Load Disk Changes",
        1200.0,
        800.0
    ));
    assert!(app
        .runtime
        .status_msg
        .contains("Failed to load disk changes"));
    assert!(app.workspace.vfs.has_conflict(bid_fail));
    assert_eq!(
        app.workspace.vfs.get(bid_fail).unwrap().text(),
        "// unsaved draft\nv0\n"
    );
    app.execute_action(&ctx, ActionId::CloseTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_discard = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let _ = click_in(&ctx, &mut app, &f_discard, "Don't Save", 1200.0, 800.0);

    // 2a. Three-way merge output conflict when existing destination changed externally
    let merge_existing = tmp.path().join("merge_existing.txt");
    std::fs::write(&merge_existing, "original_target\n").unwrap();
    let mid_existing = app.open_merge_tab(
        "merge_existing.txt".into(),
        ThreeWayDocument::from_three_blobs(
            "original_target\n",
            "original_target\n",
            "original_target\n",
        ),
        Some(merge_existing.clone()),
    );
    std::fs::write(&merge_existing, "external_modified_while_open\n").unwrap();
    assert!(!app.resolve_merge_tab(
        mid_existing,
        "merge_existing.txt".into(),
        Some(merge_existing.clone()),
        "resolved_output\n".into(),
    ));
    assert_eq!(
        std::fs::read_to_string(&merge_existing).unwrap(),
        "external_modified_while_open\n"
    );
    assert!(
        app.diff_merge.merge_tabs.contains_key(&mid_existing),
        "merge tab must remain open for review after destination conflict"
    );

    // 2b. Three-way merge output conflict when missing destination appears on disk while merge is open
    let merge_new = tmp.path().join("merge_new.txt");
    let mid_new = app.open_merge_tab(
        "merge_new.txt".into(),
        ThreeWayDocument::from_three_blobs("new_res\n", "new_res\n", "new_res\n"),
        Some(merge_new.clone()),
    );
    std::fs::write(&merge_new, "appeared_externally\n").unwrap();
    assert!(!app.resolve_merge_tab(
        mid_new,
        "merge_new.txt".into(),
        Some(merge_new.clone()),
        "new_res\n".into(),
    ));
    assert_eq!(
        std::fs::read_to_string(&merge_new).unwrap(),
        "appeared_externally\n"
    );
    assert!(
        app.diff_merge.merge_tabs.contains_key(&mid_new),
        "merge tab must remain open when nonexistent destination appears on disk"
    );

    // 2c. Git merge tab rejects external modification of destination before overwriting/staging
    let repo_dir = tmp.path().join("merge_repo");
    std::fs::create_dir_all(&repo_dir).unwrap();
    let ws = GitWorkspace::init_repo(&repo_dir).unwrap();
    for (k, v) in [
        ("user.name", "Crag Tester"),
        ("user.email", "tester@textcrag.local"),
    ] {
        assert!(git_cmd()
            .args(["config", k, v])
            .current_dir(&repo_dir)
            .output()
            .unwrap()
            .status
            .success());
    }
    let conf_file = repo_dir.join("conf.txt");
    std::fs::write(&conf_file, "base\n").unwrap();
    ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "base",
        false,
    )
    .unwrap();
    let main_br = ws.current_branch();
    ws.create_branch("other", None, true).unwrap();
    std::fs::write(&conf_file, "theirs\n").unwrap();
    ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "theirs",
        false,
    )
    .unwrap();
    ws.checkout_branch(&main_br).unwrap();
    std::fs::write(&conf_file, "ours\n").unwrap();
    ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "ours",
        false,
    )
    .unwrap();
    assert_eq!(
        ws.merge_branch("other").unwrap(),
        vec!["conf.txt".to_string()]
    );

    let mut git_app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    git_app.open_project_folder(repo_dir, true);
    let mid_git = git_app.open_merge_tab(
        "conf.txt".into(),
        ThreeWayDocument::from_three_blobs("ours\n", "ours+theirs\n", "theirs\n"),
        None,
    );
    std::fs::write(&conf_file, "external_disk_edit\n").unwrap();
    assert!(!git_app.resolve_merge_tab(mid_git, "conf.txt".into(), None, "ours+theirs\n".into(),));
    assert_eq!(
        std::fs::read_to_string(&conf_file).unwrap(),
        "external_disk_edit\n"
    );
    assert!(ws.has_unresolved_conflicts());
    assert!(git_app.diff_merge.merge_tabs.contains_key(&mid_git));

    // 3. Two-split Single Replace with Except Comments: edit in split 2 moves match into a comment
    let split_rs = tmp.path().join("split_lex.rs");
    std::fs::write(&split_rs, "let needle = 1;\n").unwrap();
    let mut split_app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    split_app.open_file_at(&split_rs, None, None);
    let split_bid = split_app.active_buffer_id().unwrap();
    let gid1 = split_app.workspace.active_group_id;
    split_app.ensure_syntax_fresh(split_bid);
    split_app.execute_action(&ctx, ActionId::ReplaceInFile);
    if let Some(t) = split_app
        .workspace
        .splits
        .find_group_mut(gid1)
        .and_then(|g| g.active_tab_mut())
    {
        t.view.find_bar.opts.query = "needle".into();
        t.view.find_bar.replacement = "SHOULD_NOT_REPLACE".into();
        t.view.find_bar.opts.context_filter = crag_search::LexicalContextFilter::ExceptComments;
        let snap = split_app
            .syntax
            .syntax_cache
            .get(&split_bid)
            .map(Arc::as_ref);
        t.view
            .find_bar
            .recompute(split_app.workspace.vfs.get(split_bid).unwrap(), snap);
        assert_eq!(t.view.find_bar.matches.len(), 1);
    }

    // Open same file in second split and insert `// ` before `let needle = 1;`
    split_app.execute_action(&ctx, ActionId::SplitRight);
    let gid2 = split_app.workspace.active_group_id;
    assert_ne!(gid1, gid2);
    if let Some(b) = split_app.workspace.vfs.get_mut(split_bid) {
        let mut cs = CaretSet::single(0);
        assert!(crag_core::edit_ops::insert_text(b, &mut cs, "// ", false));
    }

    // Focus split 1, render frame (which refreshes syntax + find matches), and click Replace
    split_app.workspace.active_group_id = gid1;
    let out_split = run_frame(&ctx, &mut split_app, make_raw(1400.0, 900.0));
    let _ = click_in(&ctx, &mut split_app, &out_split, "Replace", 1400.0, 900.0);
    assert_eq!(
        split_app.workspace.vfs.get(split_bid).unwrap().text(),
        "// let needle = 1;\n"
    );
}

#[test]
fn find_except_comments_refreshes_across_syntax_language_switch() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("lang_switch.rs");
    std::fs::write(&file, "// needle\nlet x = needle;\n").unwrap();

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app.open_file_at(&file, None, None);
    let bid = app.active_buffer_id().unwrap();
    let initial_version = app.workspace.vfs.get(bid).unwrap().version;
    app.ensure_syntax_fresh(bid);
    assert_eq!(
        app.syntax.syntax_cache.get(&bid).unwrap().language,
        LanguageId::Rust
    );

    // Open Find with ExceptComments ("// needle" is a comment in Rust, so only 1 match)
    app.execute_action(&ctx, ActionId::ReplaceInFile);
    {
        let tab = app
            .workspace
            .splits
            .find_group_mut(app.workspace.active_group_id)
            .and_then(|g| g.active_tab_mut())
            .unwrap();
        tab.view.find_bar.opts.query = "needle".into();
        tab.view.find_bar.replacement = "target".into();
        tab.view.find_bar.opts.context_filter = crag_search::LexicalContextFilter::ExceptComments;
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().version, initial_version);
    {
        let tab = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .unwrap();
        assert_eq!(
            tab.view.find_bar.matches.len(),
            1,
            "Rust mode must exclude `// needle` under ExceptComments"
        );
    }

    // Switch language to Python without editing buffer text or version (`// needle` is code in Python)
    if let Some(b) = app.workspace.vfs.get_mut(bid) {
        b.language_override = Some(LanguageId::Python.display_name().to_string());
    }
    app.syntax.syntax_cache.remove(&bid);
    app.workers.clear_syntax_pending(bid);
    app.invalidate_find_bars_for_buffer(bid);
    app.ensure_syntax_fresh(bid);
    assert_eq!(
        app.syntax.syntax_cache.get(&bid).unwrap().language,
        LanguageId::Python
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().version, initial_version);
    {
        let tab = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .unwrap();
        assert_eq!(
            tab.view.find_bar.matches.len(),
            2,
            "Python mode must include `// needle` under ExceptComments"
        );
    }

    // Switch language BACK to Rust (Auto-Detect) -> buffer version still unchanged, matches return to 1
    if let Some(b) = app.workspace.vfs.get_mut(bid) {
        b.language_override = None;
    }
    app.syntax.syntax_cache.remove(&bid);
    app.workers.clear_syntax_pending(bid);
    app.invalidate_find_bars_for_buffer(bid);
    app.ensure_syntax_fresh(bid);
    assert_eq!(
        app.syntax.syntax_cache.get(&bid).unwrap().language,
        LanguageId::Rust
    );
    let frame_back = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().version, initial_version);
    {
        let tab = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .unwrap();
        assert_eq!(
            tab.view.find_bar.matches.len(),
            1,
            "switching back to Rust must again exclude `// needle`"
        );
    }

    // Single Replace still revalidates and replaces only the non-comment occurrence
    assert!(click_in(&ctx, &mut app, &frame_back, "Replace", 1400.0, 900.0).is_some());
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        "// needle\nlet x = target;\n"
    );
}
