use super::*;
use crate::self_test::run_headless_self_test;

#[test]
fn startup_reopens_last_project_and_restores_maximized_window_state() {
    let ctx = egui::Context::default();
    init_app_context(&ctx);

    let proj_dir =
        std::env::temp_dir().join(format!("textcrag_reopen_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&proj_dir);
    let canon_proj = crag_core::canonicalize_loose(&proj_dir);

    // 1. Launching with `last_project` and no CLI args automatically reopens it
    let cfg = crag_core::AppConfig {
        last_project: Some(proj_dir.clone()),
        window_maximized: true,
        window_width: 1440.0,
        window_height: 860.0,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    assert_eq!(
        app.workspace.project_root.as_deref(),
        Some(canon_proj.as_path())
    );
    assert_eq!(
        app.active_buffer_id(),
        None,
        "Should not auto-create a welcome buffer on startup"
    );

    // 2. Startup settle frames reinforce Maximized(true) and ignore early maximized=false blips
    let make_vp_input = |w: f32, h: f32, maximized: Option<bool>, minimized: Option<bool>| {
        let mut inp = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w, h),
            )),
            focused: true,
            ..Default::default()
        };
        let vp = inp.viewports.entry(egui::ViewportId::ROOT).or_default();
        vp.maximized = maximized;
        vp.minimized = minimized;
        vp.inner_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(w, h),
        ));
        inp
    };
    let out_frame1 = test_support::discard_textures(ctx.run_ui(
        make_vp_input(1440.0, 860.0, Some(false), Some(false)),
        |ui| {
            app.render_frame(ui);
        },
    ));
    let cmds = &out_frame1
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("root viewport")
        .commands;
    assert!(
        cmds.contains(&egui::ViewportCommand::Maximized(true)),
        "Expected startup Maximized(true) viewport command, got {cmds:?}"
    );
    assert!(
        app.cfg.window_maximized,
        "Early pre-settle maximized=false must not clear window_maximized"
    );

    // Finish settle frames, then settle as maximized
    for _ in 0..6 {
        let _ = test_support::discard_textures(ctx.run_ui(
            make_vp_input(1920.0, 1040.0, Some(true), Some(false)),
            |ui| {
                app.render_frame(ui);
            },
        ));
    }
    assert!(app.cfg.window_maximized);

    // 3. Minimizing a maximized window (e.g. taskbar close) must preserve window_maximized = true
    let _ = test_support::discard_textures(ctx.run_ui(
        make_vp_input(160.0, 28.0, Some(false), Some(true)),
        |ui| {
            app.render_frame(ui);
        },
    ));
    assert!(
        app.cfg.window_maximized,
        "Minimized frame must not overwrite window_maximized"
    );
    assert_eq!(app.cfg.window_width, 1440.0);
    assert_eq!(app.cfg.window_height, 860.0);

    // 4. Restoring (unmaximizing) updates window_maximized = false and records normal window size
    let _ = test_support::discard_textures(ctx.run_ui(
        make_vp_input(1520.0, 880.0, Some(false), Some(false)),
        |ui| {
            app.render_frame(ui);
        },
    ));
    assert!(!app.cfg.window_maximized);
    assert_eq!(app.cfg.window_width, 1520.0);
    assert_eq!(app.cfg.window_height, 880.0);

    // 5. Explicitly closing the project prevents reopening it on the next launch
    app.execute_action(&ctx, crag_core::ActionId::CloseProject);
    assert_eq!(app.workspace.project_root, None);
    assert!(app.cfg.last_project_closed);
    let closed_cfg = app.cfg.clone();
    let app2 = TextCragApp::new_with_config(closed_cfg, None, None, None, true);
    assert_eq!(
        app2.workspace.project_root, None,
        "Explicitly closed project should not be auto-reopened"
    );
    assert_eq!(app2.active_buffer_id(), None);

    let _ = std::fs::remove_dir_all(&proj_dir);
}

#[test]
fn parse_cli_args_covers_all_modes_and_goto_suffixes() {
    let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();

    let target = |p: &str, line: Option<usize>, col: Option<usize>| CliTarget {
        path: PathBuf::from(p),
        line,
        col,
    };

    // Empty args
    assert_eq!(
        parse_cli_invocation(&s(&[])),
        CliInvocation::OpenTargets(Vec::new())
    );

    // Top-level flags only in flag position
    assert_eq!(
        parse_cli_invocation(&s(&["--self-test"])),
        CliInvocation::SelfTest
    );
    assert_eq!(
        parse_cli_invocation(&s(&["--help"])),
        CliInvocation::PrintHelp
    );
    assert_eq!(parse_cli_invocation(&s(&["-h"])), CliInvocation::PrintHelp);
    let help = cli_help_text();
    for needle in [
        "--help",
        "--version",
        "--install-git-tools",
        "--uninstall-git-tools",
        "--self-test",
        "diff",
        "merge",
    ] {
        assert!(help.contains(needle), "Help text missing `{needle}`");
    }

    // Flags in positional positions or after `--` are treated as file paths
    assert_eq!(
        parse_cli_invocation(&s(&["foo.rs", "--self-test"])),
        CliInvocation::OpenTargets(vec![
            target("foo.rs", None, None),
            target("--self-test", None, None),
        ])
    );
    assert_eq!(
        parse_cli_invocation(&s(&["--", "--help"])),
        CliInvocation::OpenTargets(vec![target("--help", None, None)])
    );
    assert_eq!(
        parse_cli_invocation(&s(&["--", "-V", "--self-test"])),
        CliInvocation::OpenTargets(vec![
            target("-V", None, None),
            target("--self-test", None, None),
        ])
    );
    assert_eq!(
        parse_cli_invocation(&s(&["diff", "foo", "-V"])),
        CliInvocation::DiffFiles(PathBuf::from("foo"), PathBuf::from("-V"))
    );
    assert_eq!(
        parse_cli_invocation(&s(&["diff", "--", "-h", "-V"])),
        CliInvocation::DiffFiles(PathBuf::from("-h"), PathBuf::from("-V"))
    );
    assert_eq!(
        parse_cli_invocation(&s(&["merge", "b", "l", "r", "--help"])),
        CliInvocation::MergeFiles {
            base: PathBuf::from("b"),
            local: PathBuf::from("l"),
            remote: PathBuf::from("r"),
            merged: PathBuf::from("--help"),
        }
    );

    // diff / --diff / -d with 2 file paths
    for flag in ["diff", "--diff", "-d"] {
        assert_eq!(
            parse_cli_invocation(&s(&[flag, "left.rs", "right.rs"])),
            CliInvocation::DiffFiles(PathBuf::from("left.rs"), PathBuf::from("right.rs"))
        );
    }

    // Plain file / directory target
    assert_eq!(
        parse_cli_invocation(&s(&["src/lib.rs"])),
        CliInvocation::OpenTargets(vec![target("src/lib.rs", None, None)])
    );
    assert_eq!(
        parse_cli_invocation(&s(&["/tmp/project_dir"])),
        CliInvocation::OpenTargets(vec![target("/tmp/project_dir", None, None)])
    );

    // Multiple positional file targets with :line:col
    assert_eq!(
        parse_cli_invocation(&s(&["file1.rs:10", "file2.rs:20:3"])),
        CliInvocation::OpenTargets(vec![
            target("file1.rs", Some(9), None),
            target("file2.rs", Some(19), Some(2)),
        ])
    );

    // file:line and file:line:col (1-based CLI -> 0-based internal, saturating_sub)
    assert_eq!(
        parse_cli_invocation(&s(&["src/main.rs:12"])),
        CliInvocation::OpenTargets(vec![target("src/main.rs", Some(11), None)])
    );
    assert_eq!(
        parse_cli_invocation(&s(&["src/main.rs:12:5"])),
        CliInvocation::OpenTargets(vec![target("src/main.rs", Some(11), Some(4))])
    );
    assert_eq!(
        parse_cli_invocation(&s(&["src/main.rs:0:0"])),
        CliInvocation::OpenTargets(vec![target("src/main.rs", Some(0), Some(0))])
    );

    // Windows drive path with :line:col
    assert_eq!(
        parse_cli_invocation(&s(&[r"C:\dir\file.rs:10:2"])),
        CliInvocation::OpenTargets(vec![target(r"C:\dir\file.rs", Some(9), Some(1))])
    );

    // Unknown leading flag returns UsageError; `--` bypasses flag parsing
    assert!(matches!(
        parse_cli_invocation(&s(&["--unknown-flag"])),
        CliInvocation::UsageError(_)
    ));
    assert_eq!(
        parse_cli_invocation(&s(&["--", "-weird.txt"])),
        CliInvocation::OpenTargets(vec![target("-weird.txt", None, None)])
    );

    // macOS LaunchServices `-psn_*` process serial number args are stripped on macOS only
    let psn_only = strip_macos_launch_args(&s(&["-psn_0_123456"]), true);
    assert_eq!(
        parse_cli_invocation(&psn_only),
        CliInvocation::OpenTargets(vec![])
    );
    let psn_with_file = strip_macos_launch_args(&s(&["-psn_0_123456", "notes.md:10"]), true);
    assert_eq!(
        parse_cli_invocation(&psn_with_file),
        CliInvocation::OpenTargets(vec![target("notes.md", Some(9), None)])
    );
    let psn_after_double_dash = strip_macos_launch_args(&s(&["--", "-psn_0_123456"]), true);
    assert_eq!(
        parse_cli_invocation(&psn_after_double_dash),
        CliInvocation::OpenTargets(vec![target("-psn_0_123456", None, None)])
    );
    let psn_non_macos = strip_macos_launch_args(&s(&["-psn_0_123456"]), false);
    assert!(matches!(
        parse_cli_invocation(&psn_non_macos),
        CliInvocation::UsageError(_)
    ));

    // macOS .app bundle detection distinguishes bundled launches from cargo/CLI binaries
    // and verifies Contents/Info.plist existence + symlink resolution.
    assert!(macos_app_bundle_contents_dir(Path::new(
        "/Users/dev/Applications/TextCrag.app/Contents/MacOS/textcrag"
    ))
    .is_some());
    assert!(macos_app_bundle_contents_dir(Path::new(
        "/Users/dev/Projects/TextCrag/target/release/textcrag"
    ))
    .is_none());
    assert!(!is_running_from_macos_app_bundle(Path::new(
        "/Users/dev/Projects/TextCrag/target/release/textcrag"
    )));
    {
        let bundle_tmp = tempfile::tempdir().unwrap();
        let contents = bundle_tmp.path().join("TextCrag.app").join("Contents");
        let macos_bin = contents.join("MacOS").join("textcrag");
        std::fs::create_dir_all(macos_bin.parent().unwrap()).unwrap();
        std::fs::write(&macos_bin, b"bin").unwrap();
        // Without Contents/Info.plist, path-only lookalike must NOT count as a valid .app bundle
        assert!(!is_running_from_macos_app_bundle(&macos_bin));
        // Once Contents/Info.plist exists, both direct path and symlink resolve as bundled
        std::fs::write(contents.join("Info.plist"), b"<plist/>").unwrap();
        assert!(is_running_from_macos_app_bundle(&macos_bin));
        #[cfg(unix)]
        {
            let link_path = bundle_tmp.path().join("textcrag_link");
            std::os::unix::fs::symlink(&macos_bin, &link_path).unwrap();
            assert!(is_running_from_macos_app_bundle(&link_path));
        }
    }
    let mac_dock = brand::app_macos_dock_icon();
    assert_eq!((mac_dock.width, mac_dock.height), (256, 256));
    assert_eq!(mac_dock.rgba[3], 0, "macOS Dock icon must keep HIG margin");
}

#[test]
fn startup_helpers_window_params_build_app_and_self_test() {
    let cfg = crag_core::AppConfig {
        window_width: 200.0,
        window_height: 99999.0,
        window_maximized: true,
        ..Default::default()
    };
    assert_eq!(window_init_params(&cfg), (640.0, 4320.0, true));

    let vp_max = build_root_viewport(1280.0, 800.0, true);
    assert_eq!(vp_max.maximized, Some(true));
    assert_eq!(vp_max.inner_size, None);

    let vp_normal = build_root_viewport(1280.0, 800.0, false);
    assert_eq!(vp_normal.maximized, Some(false));
    assert_eq!(vp_normal.inner_size, Some(egui::vec2(1280.0, 800.0)));

    let ctx = egui::Context::default();
    init_app_context(&ctx);

    win_dwm::set_dwm_transitions_disabled(0, true);
    win_dwm::install_dpi_drag_subclass(0);
    assert!(!win_dwm::is_window_in_size_move(0));
    let mock_cc = eframe::CreationContext::_new_kittest(ctx.clone());
    assert_eq!(win_dwm::extract_win32_hwnd(&mock_cc), None);

    // Build DiffFiles invocation in a temp git repo
    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir_path = std::env::temp_dir().join(format!("textcrag_main_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir_path);
    std::fs::create_dir_all(&dir_path).unwrap();
    let _guard = TempDirGuard(dir_path.clone());
    let _ = GitWorkspace::init_repo(&dir_path).unwrap();
    let left = dir_path.join("left.txt");
    let right = dir_path.join("right.txt");
    std::fs::write(&left, "alpha\nbeta\n").unwrap();
    std::fs::write(&right, "alpha\ngamma\n").unwrap();

    let app_diff = build_app_from_invocation(
        CliInvocation::DiffFiles(left.clone(), right.clone()),
        crag_core::AppConfig::default(),
        true,
    );
    assert!(app_diff.panels.open_left_tw.is_none());
    assert!(app_diff.vcs.git.is_some());
    assert!(app_diff.active_diff_tab_id().is_some());

    // Build OpenTargets invocation with file + line/col
    let app_file = build_app_from_invocation(
        CliInvocation::OpenTargets(vec![CliTarget {
            path: left.clone(),
            line: Some(1),
            col: Some(2),
        }]),
        crag_core::AppConfig::default(),
        true,
    );
    assert!(app_file.active_buffer_id().is_some());
    assert!(app_file.panels.open_left_tw.is_none());

    // Build OpenTargets invocation with directory and maximized startup flag
    let app_dir = build_app_from_invocation(
        CliInvocation::OpenTargets(vec![CliTarget {
            path: dir_path.clone(),
            line: None,
            col: None,
        }]),
        crag_core::AppConfig {
            window_maximized: true,
            ..Default::default()
        },
        true,
    );
    assert!(app_dir.workspace.project_root.is_some());
    assert!(app_dir.runtime.restore_saved_size_on_unmaximize);

    // Exercise full headless self-test smoke pipeline (uses in_memory_mode = true, read-only)
    let self_test_msg = run_headless_self_test().expect("headless self-test should succeed");
    assert!(self_test_msg.starts_with("SELF_TEST_OK"));
}

#[test]
fn cli_open_multiple_targets_opens_all_files_with_goto_positions_and_project_root() {
    let dir = tempfile::tempdir().unwrap();
    let f1 = dir.path().join("first.rs");
    let f2 = dir.path().join("second.rs");
    std::fs::write(&f1, "line1\nline2\nline3\n").unwrap();
    std::fs::write(&f2, "aaa\nbbb\nccc_target\n").unwrap();

    // 1. Multiple files with :line and :line:col
    let app_files = build_app_from_invocation(
        CliInvocation::OpenTargets(vec![
            CliTarget {
                path: f1.clone(),
                line: Some(1),
                col: None,
            },
            CliTarget {
                path: f2.clone(),
                line: Some(2),
                col: Some(3),
            },
        ]),
        crag_core::AppConfig::default(),
        true,
    );
    assert!(app_files.workspace.project_root.is_none());
    let group_tabs = &app_files
        .workspace
        .splits
        .find_group(app_files.workspace.active_group_id)
        .unwrap()
        .tabs;
    assert_eq!(group_tabs.len(), 2);
    let active_tab = app_files
        .workspace
        .splits
        .find_group(app_files.workspace.active_group_id)
        .unwrap()
        .active_tab()
        .unwrap();
    let active_buf = app_files
        .workspace
        .vfs
        .get(active_tab.buffer_id().unwrap())
        .unwrap();
    assert_eq!(
        active_buf.path.as_deref(),
        Some(crag_core::canonicalize_loose(&f2).as_path())
    );
    assert_eq!(
        active_buf.char_to_line_col(active_tab.view.carets.primary().head),
        (2, 3)
    );

    // 2. Directory + multiple files sets project_root and opens all file tabs
    let app_proj = build_app_from_invocation(
        CliInvocation::OpenTargets(vec![
            CliTarget {
                path: dir.path().to_path_buf(),
                line: None,
                col: None,
            },
            CliTarget {
                path: f1,
                line: Some(0),
                col: Some(2),
            },
            CliTarget {
                path: f2,
                line: Some(1),
                col: Some(1),
            },
        ]),
        crag_core::AppConfig::default(),
        true,
    );
    assert_eq!(
        app_proj.workspace.project_root.as_deref(),
        Some(crag_core::canonicalize_loose(dir.path()).as_path())
    );
    assert_eq!(
        app_proj
            .workspace
            .splits
            .find_group(app_proj.workspace.active_group_id)
            .unwrap()
            .tabs
            .len(),
        2
    );
}

#[test]
fn install_git_tools_commands_escapes_quotes_dollar_backticks_and_backslashes() {
    // Windows path with spaces, double quotes, $VAR, and backticks
    let win_tricky = Path::new(r#"C:\Users\o"brien\$HOME\`id`\textcrag.exe"#);
    let win_cmds = install_git_tools_commands(win_tricky);
    let win_diff = win_cmds
        .iter()
        .find(|c| c.get(2).map(String::as_str) == Some("difftool.textcrag.cmd"))
        .unwrap();
    assert_eq!(
        win_diff[3],
        r#""C:/Users/o\"brien/\$HOME/\`id\`/textcrag.exe" diff "$LOCAL" "$REMOTE""#
    );
    let win_merge = win_cmds
        .iter()
        .find(|c| c.get(2).map(String::as_str) == Some("mergetool.textcrag.cmd"))
        .unwrap();
    assert_eq!(
        win_merge[3],
        r#""C:/Users/o\"brien/\$HOME/\`id\`/textcrag.exe" merge "$BASE" "$LOCAL" "$REMOTE" "$MERGED""#
    );

    // POSIX path with spaces, quotes, $, backticks, and literal backslash
    let posix_tricky = Path::new(r#"/opt/my "crag" $dir `cmd` \slash/textcrag"#);
    let posix_cmds = install_git_tools_commands(posix_tricky);
    let posix_diff = posix_cmds
        .iter()
        .find(|c| c.get(2).map(String::as_str) == Some("difftool.textcrag.cmd"))
        .unwrap();
    assert_eq!(
        posix_diff[3],
        r#""/opt/my \"crag\" \$dir \`cmd\` \\slash/textcrag" diff "$LOCAL" "$REMOTE""#
    );
}

#[test]
fn cli_merge_and_install_git_tools_parsing_commands_and_resolution_flow() {
    // 1. parse_cli_invocation for `merge`, `--merge`, `-m`, and `--install-git-tools`
    for flag in ["merge", "--merge", "-m"] {
        let inv = parse_cli_invocation(&[
            flag.into(),
            "base.rs".into(),
            "local.rs".into(),
            "remote.rs".into(),
            "merged.rs".into(),
        ]);
        assert_eq!(
            inv,
            CliInvocation::MergeFiles {
                base: PathBuf::from("base.rs"),
                local: PathBuf::from("local.rs"),
                remote: PathBuf::from("remote.rs"),
                merged: PathBuf::from("merged.rs"),
            }
        );
    }
    assert_eq!(
        parse_cli_invocation(&["--install-git-tools".into()]),
        CliInvocation::InstallGitTools
    );

    // 2. install_git_tools_commands emits POSIX-slash quoted difftool + mergetool config commands
    let cmds = install_git_tools_commands(Path::new(r"C:\Program Files\TextCrag\textcrag.exe"));
    assert_eq!(cmds.len(), 7);
    assert!(cmds
        .iter()
        .any(|c| c == &["config", "--global", "diff.tool", "textcrag"]));
    assert!(cmds
        .iter()
        .any(|c| c == &["config", "--global", "merge.tool", "textcrag"]));
    assert!(cmds.iter().any(|c| c
        == &[
            "config",
            "--global",
            "mergetool.textcrag.trustExitCode",
            "true"
        ]));
    assert!(cmds.iter().any(|c| {
        c.len() == 4
            && c[2] == "mergetool.textcrag.cmd"
            && c[3]
                == "\"C:/Program Files/TextCrag/textcrag.exe\" merge \"$BASE\" \"$LOCAL\" \"$REMOTE\" \"$MERGED\""
    }));

    // 3. read_merge_stage_file treats /dev/null and NUL as None
    assert!(read_merge_stage_bytes(Path::new("/dev/null")).is_none());
    assert!(read_merge_stage_bytes(Path::new("NUL")).is_none());

    // 4. End-to-end CLI MergeFiles builds a Merge tab, preserves CRLF, writes `merged`, and sets resolved flag
    let dir = tempfile::tempdir().unwrap();
    let base_p = dir.path().join("base.rs");
    let local_p = dir.path().join("local.rs");
    let remote_p = dir.path().join("remote.rs");
    let merged_p = dir.path().join("merged.rs");
    std::fs::write(&base_p, "a\r\nb\r\nc\r\n").unwrap();
    std::fs::write(&local_p, "a_local\r\nb\r\nc\r\n").unwrap();
    std::fs::write(&remote_p, "a_remote\r\nb\r\nc_remote\r\n").unwrap();

    let mut app = build_app_from_invocation(
        CliInvocation::MergeFiles {
            base: base_p,
            local: local_p,
            remote: remote_p,
            merged: merged_p.clone(),
        },
        crag_core::AppConfig::default(),
        true,
    );
    assert!(app.diff_merge.cli_merge_mode);
    let resolved_flag = Arc::clone(app.diff_merge.cli_merge_resolved.as_ref().unwrap());
    assert!(!resolved_flag.load(Ordering::Acquire));

    let mid = app
        .active_merge_tab_id()
        .expect("Merge tab should be active");
    let m = app.diff_merge.merge_tabs.get_mut(&mid).unwrap();
    m.doc.apply_non_conflicting_changes();
    let conflict_ids: Vec<usize> = m
        .doc
        .regions
        .iter()
        .filter(|r| r.kind == crag_vcs::MergeRegionKind::Conflict)
        .map(|r| r.id)
        .collect();
    for cid in conflict_ids {
        m.doc
            .resolve_region(cid, crag_vcs::MergeResolution::AcceptedLeft);
    }
    m.center_buf
        .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
    let rel = m.rel_path.clone();
    let target = m.target_output_path.clone();
    let formatted = m.formatted_resolved_text();
    assert!(app.resolve_merge_tab(mid, rel, target, formatted));

    assert!(resolved_flag.load(Ordering::Acquire));
    assert!(app.diff_merge.pending_cli_close);
    assert!(app.active_merge_tab_id().is_none());
    let disk = std::fs::read_to_string(&merged_p).unwrap();
    assert_eq!(disk, "a_local\r\nb\r\nc_remote\r\n");
}

#[test]
fn cli_diff_and_merge_ephemeral_mode_preserves_disk_config_and_session() {
    use eframe::App as _;

    let tmp = tempfile::tempdir().unwrap();
    let persist_dir = tmp.path().join("persist");
    std::fs::create_dir_all(&persist_dir).unwrap();
    let cfg_path = persist_dir.join("settings.toml");
    let session_path = persist_dir.join("session.json");

    let saved_project = tmp.path().join("saved_workspace");
    std::fs::create_dir_all(&saved_project).unwrap();
    let saved_cfg = crag_core::AppConfig {
        reopen_last_project: true,
        last_project_closed: false,
        last_project: Some(saved_project.clone()),
        keymap_onboarded: true,
        ..crag_core::AppConfig::default()
    };
    saved_cfg.save_to_path(&cfg_path).unwrap();
    let saved_session = crag_core::SessionState {
        version: crag_core::SESSION_SCHEMA_VERSION,
        project_root: Some(saved_project.clone()),
        active_group_id: 1,
        splits: crag_core::SessionSplitNode::Leaf(crag_core::SessionTabGroup {
            id: 1,
            active_index: 0,
            tabs: Vec::new(),
        }),
        buffers: Vec::new(),
    };
    saved_session.save_to_path(&session_path).unwrap();
    let orig_cfg_bytes = std::fs::read(&cfg_path).unwrap();
    let orig_session_bytes = std::fs::read(&session_path).unwrap();

    let left = tmp.path().join("left.txt");
    let right = tmp.path().join("right.txt");
    let base = tmp.path().join("base.txt");
    let merged = tmp.path().join("merged.txt");
    std::fs::write(&left, "alpha\nbeta\n").unwrap();
    std::fs::write(&right, "alpha\ngamma\n").unwrap();
    std::fs::write(&base, "alpha\nbase\n").unwrap();

    let ctx = egui::Context::default();
    init_app_context(&ctx);

    // 1. CLI DiffFiles sets ephemeral_cli_mode and preserves settings.toml & session.json
    //    across both periodic frame saves and on_exit().
    let mut diff_app = build_app_from_invocation(
        CliInvocation::DiffFiles(left.clone(), right.clone()),
        saved_cfg.clone(),
        true,
    );
    assert!(diff_app.runtime.ephemeral_cli_mode);
    assert!(!diff_app.cfg.reopen_last_project);
    assert!(diff_app.cfg.last_project_closed);
    diff_app.runtime.in_memory_mode = false;
    diff_app.runtime.test_persistence_dir = Some(persist_dir.clone());
    diff_app.runtime.last_session_save =
        std::time::Instant::now() - std::time::Duration::from_secs(30);
    let _ = test_support::discard_textures(ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        },
        |ui| diff_app.render_frame(ui),
    ));
    diff_app.on_exit(None);
    assert_eq!(std::fs::read(&cfg_path).unwrap(), orig_cfg_bytes);
    assert_eq!(std::fs::read(&session_path).unwrap(), orig_session_bytes);

    // 2. CLI MergeFiles also sets ephemeral_cli_mode and preserves settings.toml & session.json.
    let mut merge_app = build_app_from_invocation(
        CliInvocation::MergeFiles {
            base: base.clone(),
            local: left.clone(),
            remote: right.clone(),
            merged: merged.clone(),
        },
        saved_cfg.clone(),
        true,
    );
    assert!(merge_app.runtime.ephemeral_cli_mode);
    merge_app.runtime.in_memory_mode = false;
    merge_app.runtime.test_persistence_dir = Some(persist_dir.clone());
    merge_app.runtime.last_session_save =
        std::time::Instant::now() - std::time::Duration::from_secs(30);
    let _ = test_support::discard_textures(ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        },
        |ui| merge_app.render_frame(ui),
    ));
    merge_app.on_exit(None);
    assert_eq!(std::fs::read(&cfg_path).unwrap(), orig_cfg_bytes);
    assert_eq!(std::fs::read(&session_path).unwrap(), orig_session_bytes);

    // 3. Normal OpenTargets does NOT set ephemeral_cli_mode and DOES persist on exit.
    let mut normal_app = build_app_from_invocation(
        CliInvocation::OpenTargets(vec![CliTarget {
            path: left.clone(),
            line: None,
            col: None,
        }]),
        crag_core::AppConfig {
            show_whitespaces: true,
            keymap_onboarded: true,
            ..saved_cfg
        },
        true,
    );
    assert!(!normal_app.runtime.ephemeral_cli_mode);
    normal_app.runtime.in_memory_mode = false;
    normal_app.runtime.test_persistence_dir = Some(persist_dir.clone());
    normal_app.on_exit(None);
    let reloaded = crag_core::AppConfig::load_from_path(&cfg_path);
    assert!(reloaded.show_whitespaces);
}

#[test]
fn cli_diff_relative_filename_discovers_git_repo_from_non_empty_parent() {
    let tmp = tempfile::tempdir().unwrap();
    let repo_dir = tmp.path().join("repo");
    std::fs::create_dir_all(&repo_dir).unwrap();
    let _ws = GitWorkspace::init_repo(&repo_dir).unwrap();
    let left_in_repo = repo_dir.join("left.txt");
    std::fs::write(&left_in_repo, "hello\n").unwrap();

    // Bare relative filename has `parent() == Some("")`, which must be skipped in favor of `left_in_repo`.
    let rel_right = PathBuf::from("rel_right.txt");
    assert_eq!(rel_right.parent(), Some(Path::new("")));
    assert_eq!(
        cli_parent_dir(&rel_right, &left_in_repo),
        Some(repo_dir.clone())
    );
    assert_eq!(
        cli_parent_dir(Path::new("a.txt"), Path::new("b.txt")),
        std::env::current_dir().ok()
    );

    let app = build_app_from_invocation(
        CliInvocation::DiffFiles(left_in_repo, rel_right),
        crag_core::AppConfig::default(),
        true,
    );
    assert!(
        app.vcs.git.is_some(),
        "DiffFiles with bare relative right filename must still discover git repo from left path"
    );
}

#[test]
fn cli_nonexistent_file_targets_open_empty_buffers_discover_git_and_save_safely() {
    let tmp = tempfile::tempdir().unwrap();
    let repo_dir = tmp.path().join("repo");
    std::fs::create_dir_all(&repo_dir).unwrap();
    let _ws = GitWorkspace::init_repo(&repo_dir).unwrap();

    let new_nested = repo_dir.join("new_sub").join("fresh.rs");
    let new_extra = repo_dir.join("extra_new.rs");
    let raced_new = repo_dir.join("raced_new.rs");
    assert!(!new_nested.exists());
    assert!(!new_extra.exists());

    // 1. Opening nonexistent initial + additional CLI targets creates empty buffers without touching disk
    let mut app = build_app_from_invocation(
        CliInvocation::OpenTargets(vec![
            CliTarget {
                path: new_nested.clone(),
                line: None,
                col: None,
            },
            CliTarget {
                path: new_extra.clone(),
                line: None,
                col: None,
            },
        ]),
        crag_core::AppConfig::default(),
        true,
    );
    assert!(
        app.vcs.git.is_some(),
        "Nonexistent CLI path under a repo should still discover Git from an existing ancestor"
    );
    assert!(app.panels.open_left_tw.is_none());
    assert!(!new_nested.exists());
    assert!(!new_extra.exists());

    let extra_bid = app.active_buffer_id().unwrap();
    let extra_buf = app.workspace.vfs.get(extra_bid).unwrap();
    assert_eq!(
        extra_buf.path.as_deref(),
        Some(crag_core::canonicalize_loose(&new_extra).as_path())
    );
    assert!(extra_buf.expect_disk_missing);
    assert_eq!(extra_buf.text(), "");

    // Explicit Save on an untouched empty new-file buffer creates the file on disk
    assert!(app.save_buffer_by_id(extra_bid));
    assert!(new_extra.is_file());
    assert!(
        !app.workspace
            .vfs
            .get(extra_bid)
            .unwrap()
            .expect_disk_missing
    );

    // Edit and save the nested nonexistent target (creates parent dir + file on save)
    let nested_bid = app
        .workspace
        .vfs
        .id_for_path(&crag_core::canonicalize_loose(&new_nested))
        .unwrap();
    app.open_buffer_in_active_group(nested_bid);
    let mut cs = crag_core::CaretSet::single(0);
    assert!(app
        .workspace
        .vfs
        .get_mut(nested_bid)
        .unwrap()
        .replace_all_text("fn created() {}\n", &mut cs));
    assert!(app.save_buffer_by_id(nested_bid));
    let expected_nested = format!(
        "fn created() {{}}{}",
        crag_core::LineEnding::detect("").as_str()
    );
    assert_eq!(
        std::fs::read_to_string(&new_nested).unwrap(),
        expected_nested
    );

    // 2. If another process creates the nonexistent target before Save, Save refuses to clobber it
    app.open_additional_cli_target(&raced_new, None, None);
    let raced_bid = app.active_buffer_id().unwrap();
    std::fs::write(&raced_new, "external content\n").unwrap();
    assert!(!app.save_buffer_by_id(raced_bid));
    assert_eq!(
        std::fs::read_to_string(&raced_new).unwrap(),
        "external content\n"
    );
}

#[test]
fn cli_rejects_malformed_diff_merge_and_unknown_leading_flags_with_usage_errors() {
    let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();

    // diff / --diff / -d with wrong arg count -> UsageError
    for flag in ["diff", "--diff", "-d"] {
        assert!(matches!(
            parse_cli_invocation(&s(&[flag])),
            CliInvocation::UsageError(_)
        ));
        assert!(matches!(
            parse_cli_invocation(&s(&[flag, "only_one.txt"])),
            CliInvocation::UsageError(_)
        ));
        assert!(matches!(
            parse_cli_invocation(&s(&[flag, "a.txt", "b.txt", "c.txt"])),
            CliInvocation::UsageError(_)
        ));
        assert!(matches!(
            parse_cli_invocation(&s(&[flag, "--", "only_one.txt"])),
            CliInvocation::UsageError(_)
        ));
        assert!(matches!(
            parse_cli_invocation(&s(&[flag, "--", "a.txt", "b.txt", "c.txt"])),
            CliInvocation::UsageError(_)
        ));
        assert_eq!(
            parse_cli_invocation(&s(&[flag, "--help"])),
            CliInvocation::PrintHelp
        );
        assert_eq!(
            parse_cli_invocation(&s(&[flag, "-h"])),
            CliInvocation::PrintHelp
        );
    }

    // merge / --merge / -m with wrong arg count -> UsageError
    for flag in ["merge", "--merge", "-m"] {
        for bad_args in [
            vec![flag],
            vec![flag, "base.txt"],
            vec![flag, "base.txt", "local.txt", "remote.txt"],
            vec![flag, "b", "l", "r", "m", "extra"],
            vec![flag, "--", "b", "l", "r"],
            vec![flag, "--", "b", "l", "r", "m", "extra"],
        ] {
            assert!(
                matches!(
                    parse_cli_invocation(&s(&bad_args)),
                    CliInvocation::UsageError(_)
                ),
                "expected UsageError for {bad_args:?}"
            );
        }
        assert_eq!(
            parse_cli_invocation(&s(&[flag, "--help"])),
            CliInvocation::PrintHelp
        );
        assert_eq!(
            parse_cli_invocation(&s(&[flag, "-h"])),
            CliInvocation::PrintHelp
        );
    }

    // Unknown leading flags -> UsageError; `--` opens files starting with `-`
    for bad in ["--bogus", "-x", "-"] {
        assert!(
            matches!(
                parse_cli_invocation(&s(&[bad])),
                CliInvocation::UsageError(_)
            ),
            "expected UsageError for `{bad}`"
        );
    }
    assert_eq!(
        parse_cli_invocation(&s(&["--", "-weird.txt"])),
        CliInvocation::OpenTargets(vec![CliTarget {
            path: PathBuf::from("-weird.txt"),
            line: None,
            col: None,
        }])
    );
}

#[test]
fn cli_git_tools_install_plan_preserves_prompts_and_uninstall_is_scoped() {
    assert_eq!(
        parse_cli_invocation(&["--uninstall-git-tools".into()]),
        CliInvocation::UninstallGitTools
    );

    let exe = Path::new(r"C:\Tools\textcrag.exe");
    let mut existing = std::collections::HashMap::new();
    existing.insert("diff.tool".to_string(), "vimdiff".to_string());
    existing.insert("difftool.prompt".to_string(), "true".to_string());
    existing.insert("mergetool.prompt".to_string(), "true".to_string());

    let (cmds, report) = plan_install_git_tools_actions(exe, &existing);
    assert_eq!(
        cmds.len(),
        5,
        "Existing prompt keys must not be overwritten"
    );
    assert!(!cmds
        .iter()
        .any(|c| matches!(c[2].as_str(), "difftool.prompt" | "mergetool.prompt")));
    assert!(report
        .iter()
        .any(|line| line.contains("kept existing difftool.prompt = true")));
    assert!(report
        .iter()
        .any(|line| line.contains("kept existing mergetool.prompt = true")));
    assert!(report
        .iter()
        .any(|line| line.contains("replaced previous value: vimdiff")));

    // Uninstall removes TextCrag sections and only unsets diff.tool/merge.tool if pointing to textcrag
    let uninstall_cmds = uninstall_git_tools_commands(Some("textcrag"), Some("kdiff3"), true, true);
    assert_eq!(
        uninstall_cmds,
        vec![
            vec![
                "config".to_string(),
                "--global".into(),
                "--remove-section".into(),
                "difftool.textcrag".into(),
            ],
            vec![
                "config".to_string(),
                "--global".into(),
                "--remove-section".into(),
                "mergetool.textcrag".into(),
            ],
            vec![
                "config".to_string(),
                "--global".into(),
                "--unset".into(),
                "diff.tool".into(),
            ],
        ]
    );
}

#[test]
fn treesitter_query_snapshots_preserve_crag_search_lexical_context_filtering() {
    use crag_core::{BufferId, TextBuffer};
    use crag_search::{find_all_in_buffer, LexicalContextFilter, SearchOptions};
    use crag_syntax::{analyze_document, LanguageId};

    let cases: &[(LanguageId, &str, &str)] = &[
        (
            LanguageId::Rust,
            "a.rs",
            "/// needle in doc\n// needle in comment\nfn f() {\n    let needle = \"hi\\nneedle\";\n}\n",
        ),
        (
            LanguageId::Python,
            "a.py",
            "def f():\n    \"\"\"needle in doc\"\"\"\n    # needle in comment\n    needle = \"needle\"\n",
        ),
        (
            LanguageId::JavaScript,
            "a.js",
            "// needle in comment\nconst needle = `hi ${needle}\\nneedle`;\n",
        ),
    ];

    for &(lang, name, src) in cases {
        let buf = TextBuffer::from_str(BufferId(1), name, src);
        let snap = analyze_document(lang, src, buf.version);
        let run = |filter: LexicalContextFilter| {
            let opts = SearchOptions {
                query: "needle".into(),
                context_filter: filter,
                ..Default::default()
            };
            find_all_in_buffer(&buf, &opts, Some(&snap)).unwrap()
        };

        let all = run(LexicalContextFilter::Anywhere);
        let in_comments = run(LexicalContextFilter::InComments);
        let in_strings = run(LexicalContextFilter::InStrings);
        let except_comments = run(LexicalContextFilter::ExceptComments);
        let except_strings = run(LexicalContextFilter::ExceptStrings);

        assert!(!in_comments.is_empty(), "{lang:?} should match in comments");
        assert!(!in_strings.is_empty(), "{lang:?} should match in strings");
        assert_eq!(
            in_comments.len() + except_comments.len(),
            all.len(),
            "{lang:?} comment partition mismatch"
        );
        assert_eq!(
            in_strings.len() + except_strings.len(),
            all.len(),
            "{lang:?} string partition mismatch"
        );
    }
}

#[cfg(unix)]
#[test]
fn parse_cli_invocation_os_preserves_non_utf8_paths() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let raw = OsString::from_vec(b"dir/\xff_non_utf8.txt".to_vec());
    let stripped = strip_macos_launch_args_os(&[OsString::from("-psn_0_99"), raw.clone()], true);
    assert_eq!(stripped, vec![raw.clone()]);
    assert_eq!(
        parse_cli_invocation_os(&stripped),
        CliInvocation::OpenTargets(vec![CliTarget {
            path: PathBuf::from(&raw),
            line: None,
            col: None,
        }])
    );
}

#[test]
fn cli_diff_merge_skip_keymap_onboarding_and_preserve_space_and_cwd() {
    let dir = tempfile::tempdir().unwrap();
    let f_left = dir.path().join("left.txt");
    let f_right = dir.path().join("right.txt");
    std::fs::write(&f_left, "a\n").unwrap();
    std::fs::write(&f_right, "b\n").unwrap();

    let fresh_cfg = crag_core::AppConfig {
        keymap_onboarded: false,
        ..Default::default()
    };

    let diff_app = build_app_from_gui_invocation(
        GuiInvocation::DiffFiles(f_left.clone(), f_right.clone()),
        fresh_cfg.clone(),
        true,
    );
    assert!(!diff_app.modals.show_keymap_picker);

    let merge_app = build_app_from_gui_invocation(
        GuiInvocation::MergeFiles {
            base: f_left.clone(),
            local: f_left,
            remote: f_right.clone(),
            merged: f_right,
        },
        fresh_cfg,
        true,
    );
    assert!(!merge_app.modals.show_keymap_picker);

    assert_eq!(
        cli_parent_dir(Path::new("a.rs"), Path::new("b.rs")),
        std::env::current_dir().ok()
    );
    assert_eq!(
        parse_cli_target(" notes.txt:12:3"),
        CliTarget {
            path: PathBuf::from(" notes.txt"),
            line: Some(11),
            col: Some(2),
        }
    );
}
