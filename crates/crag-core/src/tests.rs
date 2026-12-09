use super::*;
use crate::edit_ops::*;
use crate::subword::next_word_boundary;
use std::collections::HashMap;

#[test]
fn subword_boundaries() {
    let r = ropey::Rope::from_str("HTTPServerRequest_id2Name");
    let mut stops = vec![0];
    let mut p = 0;
    while p < r.len_chars() {
        let n = next_word_boundary(&r, p, true);
        assert!(n > p);
        stops.push(n);
        p = n;
    }
    let words: Vec<String> = stops
        .windows(2)
        .map(|w| r.slice(w[0]..w[1]).to_string())
        .collect();
    assert_eq!(
        words,
        vec!["HTTP", "Server", "Request", "_", "id", "2", "Name"]
    );
}

#[test]
fn duplicate_and_delete_line_behavior() {
    let mut buf = TextBuffer::from_str(BufferId(1), "test.rs", "alpha\nbeta\ngamma");
    let mut carets = CaretSet::single(2); // "al|pha"
    assert!(duplicate_line_or_selection(&mut buf, &mut carets));
    assert_eq!(buf.text(), "alpha\nalpha\nbeta\ngamma");
    assert_eq!(buf.char_to_line_col(carets.primary().head), (1, 2));

    // Duplicate inline selection
    carets = CaretSet::from_carets(vec![Caret::selection(0, 5)], 0, false);
    assert!(duplicate_line_or_selection(&mut buf, &mut carets));
    assert_eq!(buf.text(), "alphaalpha\nalpha\nbeta\ngamma");

    // Ctrl+Y Delete Line
    carets = CaretSet::single(0);
    assert!(delete_line(&mut buf, &mut carets));
    assert_eq!(buf.text(), "alpha\nbeta\ngamma");

    // Toggle Line Comment with `//` and `<!--` (HTML/XML/Markdown)
    let mut cbuf = TextBuffer::from_str(BufferId(2), "a.rs", "    let x = 1;\n");
    let mut ccarets = CaretSet::single(4);
    assert!(toggle_line_comment(&mut cbuf, &mut ccarets, "//"));
    assert_eq!(cbuf.text(), "    // let x = 1;\n");
    ccarets = CaretSet::single(4);
    assert!(toggle_line_comment(&mut cbuf, &mut ccarets, "//"));
    assert_eq!(cbuf.text(), "    let x = 1;\n");

    let mut mdbuf = TextBuffer::from_str(BufferId(3), "note.md", "  hello world\n");
    let mut mdcarets = CaretSet::single(2);
    assert!(toggle_line_comment(&mut mdbuf, &mut mdcarets, "<!--"));
    assert_eq!(mdbuf.text(), "  <!-- hello world -->\n");
    mdcarets = CaretSet::single(2);
    assert!(toggle_line_comment(&mut mdbuf, &mut mdcarets, "<!--"));
    assert_eq!(mdbuf.text(), "  hello world\n");
}

#[test]
fn empty_selection_whole_line_copy_pastes_above_current_line() {
    let mut buf = TextBuffer::from_str(BufferId(1), "t.txt", "first\nsecond\nthird");
    let mut carets = CaretSet::single(2); // on "first"
    let payload = copy_payload(&buf, &carets);
    assert!(payload.is_whole_line);
    assert_eq!(payload.text, "first\n");

    // Move to middle of "third" and paste -> should insert "first\n" ABOVE "third"
    carets = CaretSet::single(15);
    assert!(paste_payload(&mut buf, &mut carets, &payload, false));
    assert_eq!(buf.text(), "first\nsecond\nfirst\nthird");
}

#[test]
fn multi_caret_and_rectangular_1_to_1_paste() {
    let mut buf = TextBuffer::from_str(BufferId(1), "t.txt", "foo = 1\nfoo = 2\nfoo = 3");
    let mut carets = CaretSet::single(1);
    assert!(select_all_occurrences(&buf, &mut carets));
    assert_eq!(carets.len(), 3);
    let payload = ClipboardPayload {
        text: "a\nb\nc".into(),
        per_caret_lines: vec!["a".into(), "b".into(), "c".into()],
        is_whole_line: false,
    };
    assert!(paste_payload(&mut buf, &mut carets, &payload, false));
    assert_eq!(buf.text(), "a = 1\nb = 2\nc = 3");
}

#[test]
fn undo_survives_save_and_restores_clean_state() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sample.txt");
    std::fs::write(&path, "hello\n").unwrap();

    let mut buf = TextBuffer::from_file(BufferId(1), &path).unwrap();
    let mut carets = CaretSet::single(5);
    insert_text(&mut buf, &mut carets, " world", true);
    assert!(buf.is_dirty());
    buf.save(TrimWhitespaceMode::None, true, &mut carets)
        .unwrap();
    assert!(!buf.is_dirty());
    // Undo still works across save!
    assert!(buf.undo(&mut carets));
    assert_eq!(buf.text(), "hello\n");
    assert!(buf.is_dirty());
    assert!(buf.redo(&mut carets));
    assert_eq!(buf.text(), "hello world\n");
    assert!(!buf.is_dirty());
}

#[test]
fn encoding_and_crlf_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("win.txt");
    let raw = FileEncoding::Utf16Le.encode("line1\r\nline2\r\n");
    std::fs::write(&path, raw).unwrap();

    let mut buf = TextBuffer::from_file(BufferId(1), &path).unwrap();
    assert_eq!(buf.encoding, FileEncoding::Utf16Le);
    assert_eq!(buf.line_ending, LineEnding::CrLf);
    assert_eq!(buf.text(), "line1\nline2\n");
    let mut carets = CaretSet::single(0);
    buf.save(TrimWhitespaceMode::None, true, &mut carets)
        .unwrap();
    let reread = std::fs::read(&path).unwrap();
    assert!(reread.starts_with(&[0xFF, 0xFE]));
}

#[test]
fn editorconfig_hierarchical_inheritance() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join(".editorconfig"),
        "root = true\n[*]\nindent_style = space\nindent_size = 4\nend_of_line = lf\n[*.rb]\nindent_size = 2\n",
    )
    .unwrap();
    let sub = tmp.path().join("app");
    std::fs::create_dir_all(&sub).unwrap();
    let rb = sub.join("user.rb");
    std::fs::write(&rb, "class User\nend\n").unwrap();

    let props = EditorConfigProps::resolve_for_file(&rb).unwrap();
    assert_eq!(props.indent_style(), Some(IndentStyle::Spaces(2)));
    assert_eq!(props.end_of_line, Some(LineEnding::Lf));
}

#[test]
fn keymap_presets_bind_expected_chords() {
    let empty = HashMap::new();
    let win = KeymapRegistry::from_preset(KeymapPreset::ClassicIdeWindowsLinux, &empty);
    assert_eq!(
        win.lookup(KeyChord::new(Modifiers::CTRL, KeyCode::W)),
        Some(ActionId::ExpandSelection)
    );
    assert_eq!(
        win.lookup(KeyChord::new(Modifiers::CTRL, KeyCode::F4)),
        Some(ActionId::CloseTab)
    );
    assert_eq!(
        win.lookup(KeyChord::new(Modifiers::CTRL, KeyCode::D)),
        Some(ActionId::DuplicateLineOrSelection)
    );
    assert_eq!(
        win.lookup(KeyChord::new(Modifiers::CTRL, KeyCode::Y)),
        Some(ActionId::DeleteLine)
    );
    assert_eq!(
        win.lookup(KeyChord::new(Modifiers::CTRL, KeyCode::R)),
        Some(ActionId::ReplaceInFile)
    );

    let mac = KeymapRegistry::from_preset(KeymapPreset::ClassicIdeMacOS, &empty);
    assert_eq!(
        mac.lookup(KeyChord::new(Modifiers::CMD, KeyCode::W)),
        Some(ActionId::CloseTab)
    );
    assert_eq!(
        mac.lookup(KeyChord::new(Modifiers::ALT, KeyCode::Up)),
        Some(ActionId::ExpandSelection)
    );

    let std = KeymapRegistry::from_preset(KeymapPreset::Standard, &empty);
    let primary = if cfg!(target_os = "macos") {
        Modifiers::CMD
    } else {
        Modifiers::CTRL
    };
    assert_eq!(
        std.lookup(KeyChord::new(primary, KeyCode::T)),
        Some(ActionId::SearchAll)
    );
    assert_eq!(
        std.lookup(KeyChord::new(primary, KeyCode::P)),
        Some(ActionId::GotoFile)
    );
}

#[test]
fn smart_keys_and_brace_matching() {
    let mut buf = TextBuffer::from_str(BufferId(1), "code.rs", "fn a() { let x = (1 + 2); }");
    assert_eq!(matching_brace_pos(&buf, 7), Some(26));
    assert_eq!(enclosing_block_bounds(&buf, 15), Some((7, 26)));

    let mut carets = CaretSet::single(buf.len_chars());
    insert_text(&mut buf, &mut carets, "(", true);
    assert!(buf.text().ends_with("()"));
    assert_eq!(carets.primary().head, buf.len_chars() - 1);
    // Smart backspace deletes both '(' and ')'
    backspace(&mut buf, &mut carets, true);
    assert!(!buf.text().ends_with("()"));
}

#[test]
fn smart_string_escape_paste_vs_raw_paste() {
    let mut buf = TextBuffer::from_str(BufferId(1), "t.rs", "let s = \"\";");
    let mut carets = CaretSet::single(9); // inside ""
    let payload = ClipboardPayload::plain("line1\n\"quoted\"".to_string());
    assert!(paste_payload_smart(
        &mut buf,
        &mut carets,
        &payload,
        false,
        true
    ));
    assert_eq!(buf.text(), "let s = \"line1\\n\\\"quoted\\\"\";");

    // Paste Simple (raw) does NOT escape
    let mut buf2 = TextBuffer::from_str(BufferId(2), "t.rs", "let s = \"\";");
    let mut carets2 = CaretSet::single(9);
    assert!(paste_payload_smart(
        &mut buf2,
        &mut carets2,
        &payload,
        true,
        true
    ));
    assert_eq!(buf2.text(), "let s = \"line1\n\"quoted\"\";");
}

#[test]
fn follow_tail_streams_appended_log_bytes() {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("app.log");
    std::fs::write(&path, "INFO boot\n").unwrap();

    let mut buf = TextBuffer::from_file(BufferId(1), &path).unwrap();
    buf.follow_tail = true;
    assert!(!buf.poll_tail_append());

    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    writeln!(f, "ERROR crash").unwrap();
    drop(f);

    assert!(buf.poll_tail_append());
    assert_eq!(buf.text(), "INFO boot\nERROR crash\n");
    assert!(!buf.is_dirty());
}

#[test]
fn canonical_settings_toml_variants_deserialize_cleanly() {
    let raw = r#"
        theme = "GraphiteSlate"
        keymap_preset = "Standard"
        subword_navigation = true
        compact_folders = false
    "#;
    let cfg: AppConfig = toml::from_str(raw).expect("settings.toml should deserialize");
    assert_eq!(cfg.theme, ThemeKind::GraphiteSlate);
    assert_eq!(cfg.keymap_preset, KeymapPreset::Standard);
    assert!(cfg.subword_navigation);
    assert!(!cfg.compact_folders);

    let light_raw = r#"
        theme = "LimestoneLight"
        keymap_preset = "ClassicIdeMacOS"
    "#;
    let cfg2: AppConfig = toml::from_str(light_raw).expect("light config");
    assert_eq!(cfg2.theme, ThemeKind::LimestoneLight);
    assert_eq!(cfg2.keymap_preset, KeymapPreset::ClassicIdeMacOS);
}

#[test]
fn startup_project_and_window_state_config_roundtrip() {
    let dir1 = tempfile::tempdir().unwrap();
    let dir2 = tempfile::tempdir().unwrap();

    // Legacy config containing only `recent_projects` still reopens most recent valid directory
    let mut legacy_cfg = AppConfig::default();
    legacy_cfg.add_recent_project(dir1.path().to_path_buf());
    assert_eq!(
        legacy_cfg.startup_project_to_reopen().as_deref(),
        Some(dir1.path())
    );

    // Explicit `last_project` takes precedence and survives TOML roundtrip with window state
    let mut cfg = AppConfig {
        reopen_last_project: true,
        last_project: Some(dir2.path().to_path_buf()),
        last_project_closed: false,
        window_maximized: true,
        window_width: 1520.0,
        window_height: 890.0,
        ..Default::default()
    };
    cfg.add_recent_project(dir1.path().to_path_buf());
    let raw = toml::to_string_pretty(&cfg).expect("serialize AppConfig");
    let parsed: AppConfig = toml::from_str(&raw).expect("deserialize AppConfig");
    assert!(parsed.window_maximized);
    assert_eq!(parsed.window_width, 1520.0);
    assert_eq!(parsed.window_height, 890.0);
    assert_eq!(
        parsed.startup_project_to_reopen().as_deref(),
        Some(dir2.path())
    );

    // Explicitly closing project suppresses reopening
    let mut closed_cfg = parsed.clone();
    closed_cfg.last_project = None;
    closed_cfg.last_project_closed = true;
    assert_eq!(closed_cfg.startup_project_to_reopen(), None);

    // Disabling `reopen_last_project` suppresses reopening
    let mut disabled_cfg = parsed;
    disabled_cfg.reopen_last_project = false;
    assert_eq!(disabled_cfg.startup_project_to_reopen(), None);
}

#[test]
fn multicaret_cut_duplicate_and_batch_comment_regressions() {
    // 1. Mixed empty + selected carets in cut_payload delete full line for empty caret
    let mut buf = TextBuffer::from_str(BufferId(901), "cut.txt", "foo bar\nbaz qux\nend\n");
    let mut carets = CaretSet::from_carets(vec![Caret::selection(0, 3), Caret::point(8)], 0, false);
    let payload = cut_payload(&mut buf, &mut carets).unwrap();
    assert_eq!(payload.text, "foo\nbaz qux");
    assert_eq!(buf.text(), " bar\nend\n");

    // 2. Mixed empty + selection caret on same line in duplicate_line_or_selection
    let mut d_buf = TextBuffer::from_str(BufferId(902), "dup.txt", "hello world");
    let mut d_carets =
        CaretSet::from_carets(vec![Caret::point(2), Caret::selection(6, 11)], 0, false);
    assert!(duplicate_line_or_selection(&mut d_buf, &mut d_carets));
    assert_eq!(d_buf.text(), "hello worldworld\nhello world");

    // 3. Batch prefix ending in space ("REM ") does not double-space on toggle_line_comment
    let mut b_buf = TextBuffer::from_str(BufferId(903), "test.bat", "echo hi\n");
    let mut b_carets = CaretSet::single(0);
    assert!(toggle_line_comment(&mut b_buf, &mut b_carets, "REM "));
    assert_eq!(b_buf.text(), "REM echo hi\n");
    b_carets = CaretSet::single(0);
    assert!(toggle_line_comment(&mut b_buf, &mut b_carets, "REM "));
    assert_eq!(b_buf.text(), "echo hi\n");
}

#[test]
fn path_inside_git_workdir_handles_roots_siblings_git_dir_and_windows_case() {
    use std::path::Path;

    let root = if cfg!(windows) {
        Path::new(r"C:\Repos\TextCrag")
    } else {
        Path::new("/repos/TextCrag")
    };

    assert!(is_path_inside_git_workdir(root, root));
    assert!(is_path_inside_git_workdir(
        &root.join("src").join("main.rs"),
        root
    ));
    assert!(is_path_inside_git_workdir(&root.join("src"), root));

    // Sibling prefix trap must be false
    let sibling = if cfg!(windows) {
        Path::new(r"C:\Repos\TextCrag2\src\main.rs")
    } else {
        Path::new("/repos/TextCrag2/src/main.rs")
    };
    assert!(!is_path_inside_git_workdir(sibling, root));

    // Traversal outside root must be false
    assert!(!is_path_inside_git_workdir(
        &root.join("..").join("Other").join("a.rs"),
        root
    ));

    // `.git` and case/trailing-dot variants must be rejected
    assert!(!is_path_inside_git_workdir(
        &root.join(".git").join("config"),
        root
    ));
    assert!(!is_path_inside_git_workdir(
        &root.join(".GIT").join("HEAD"),
        root
    ));
    assert!(!is_path_inside_git_workdir(&root.join(".git"), root));
    assert!(!is_path_inside_git_workdir(&root.join(".git."), root));

    // Empty paths must be false
    assert!(!is_path_inside_git_workdir(Path::new(""), root));
    assert!(!is_path_inside_git_workdir(root, Path::new("")));

    #[cfg(windows)]
    {
        assert!(is_path_inside_git_workdir(
            Path::new(r"c:\repos\textcrag\Src\Main.rs"),
            Path::new(r"C:\Repos\TextCrag")
        ));
        assert!(is_path_inside_git_workdir(
            Path::new(r"\\?\C:\Repos\TextCrag\src\lib.rs"),
            Path::new(r"C:\Repos\TextCrag")
        ));
    }
}
