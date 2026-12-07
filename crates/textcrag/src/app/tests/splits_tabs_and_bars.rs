use super::harness::*;
use crate::app::split_canvas::SplitUiAction;
use crate::app::*;
use crate::popups::diff_and_merge::{DiffFileSeries, DiffPaneSpec, DiffTabSpec};
use crate::widgets::tabs_and_splits::{SplitNode, TabBarAction};
use crag_core::{ActionId, FileEncoding, IndentStyle, LineEnding, ThemeKind};
use eframe::App as _;
use egui::{Key, Pos2, Rect};
use std::time::{Duration, Instant};

#[test]
fn render_frame_panels_splits_conflict_autosave_and_tail() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, _ws) = make_git_project();
    let cfg = AppConfig {
        window_maximized: true,
        show_navigation_bar: true,
        auto_save_on_focus_loss: true,
        auto_save_idle_enabled: true,
        auto_save_idle_secs: 1,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));

    // 1. Startup window settle frames + viewport maximized/unmaximized tracking
    for _ in 0..6 {
        let mut raw = make_raw(1400.0, 900.0);
        let vp = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        vp.minimized = Some(false);
        vp.maximized = Some(true);
        vp.inner_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1400.0, 900.0)));
        let _ = run_frame(&ctx, &mut app, raw);
    }
    // Transition to unmaximized with a new inner_rect -> updates cfg.window_width/height
    {
        let mut raw = make_raw(1200.0, 760.0);
        let vp = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        vp.minimized = Some(false);
        vp.maximized = Some(false);
        vp.inner_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1200.0, 760.0)));
        let _ = run_frame(&ctx, &mut app, raw);
    }
    assert!(!app.cfg.window_maximized);
    assert_eq!(app.cfg.window_width, 1200.0);
    assert_eq!(app.cfg.window_height, 760.0);

    // 2. Auto-save on focus loss (<250ms debounce branch, then >=250ms save branch)
    let main_bid = app.active_buffer_id().unwrap();
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        buf_prepend(b, "// focus loss edit\n");
    }
    assert!(app.workspace.vfs.get(main_bid).unwrap().is_dirty());
    let mut unfocused = make_raw(1400.0, 900.0);
    unfocused.focused = false;
    let _ = run_frame(&ctx, &mut app, unfocused.clone());
    assert!(app.runtime.focus_lost_since.is_some());
    // Backdate focus_lost_since by 300ms -> triggers auto-save!
    app.runtime.focus_lost_since = Some(Instant::now() - Duration::from_millis(350));
    let _ = run_frame(&ctx, &mut app, unfocused);
    assert!(!app.workspace.vfs.get(main_bid).unwrap().is_dirty());

    // Return focus
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 3. Idle auto-save check (>=2s elapsed)
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        buf_prepend(b, "// idle edit\n");
        b.last_edit_time = Some(Instant::now() - Duration::from_secs(5));
    }
    app.runtime.last_auto_save_check = Instant::now() - Duration::from_secs(3);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(!app.workspace.vfs.get(main_bid).unwrap().is_dirty());

    // 4. Follow tail streaming in render_frame (`last_fs_poll` backdated)
    let log_path = dir.path().join("app.log");
    std::fs::write(&log_path, "line 1\n").unwrap();
    app.open_file_at(&log_path, Some(0), Some(0));
    let log_bid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(log_bid).unwrap().follow_tail = true;
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        writeln!(f, "line 2 appended").unwrap();
    }
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(1);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(app
        .workspace
        .vfs
        .get(log_bid)
        .unwrap()
        .text()
        .contains("line 2 appended"));

    // 5. External disk conflict banner: View Diff, Load Disk Changes (caret clamp!), Keep Memory
    app.open_file_at(&lib_rs, Some(0), Some(0));
    let lib_bid = app.active_buffer_id().unwrap();
    let make_conflict = |app: &mut TextCragApp, disk_content: &str| {
        // Dirty the buffer in memory & write different content on disk, then trigger watcher
        if let Some(b) = app.workspace.vfs.get_mut(lib_bid) {
            buf_prepend(b, "// very long in-memory edit that pushes caret way out\n");
        }
        if let Some(tab) = app
            .workspace
            .splits
            .find_group_mut(app.workspace.active_group_id)
            .and_then(|g| g.active_tab_mut())
        {
            tab.view.carets = CaretSet::single(50);
        }
        std::fs::write(&lib_rs, disk_content).unwrap();
        // Sleep briefly so OS watcher/mtime picks up change, or poll repeatedly up to 300ms
        let deadline = Instant::now() + Duration::from_millis(400);
        while app.workspace.vfs.conflicts().is_empty() && Instant::now() < deadline {
            app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(1);
            let _ = run_frame(&ctx, app, make_raw(1400.0, 900.0));
            if app.workspace.vfs.conflicts().is_empty() {
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    };
    make_conflict(&mut app, "short\n");
    if !app.workspace.vfs.conflicts().is_empty() {
        assert!(click_label(&ctx, &mut app, "View Diff", 1400.0, 900.0));
        assert!(app.active_diff_tab_id().is_some());
        app.execute_action(&ctx, ActionId::CloseTab);
        assert!(click_label(
            &ctx,
            &mut app,
            "Load Disk Changes",
            1400.0,
            900.0
        ));
        assert!(app.workspace.vfs.conflicts().is_empty());
        let head = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap()
            .view
            .carets
            .primary()
            .head;
        assert!(head <= 6, "Load Disk Changes must clamp open tab carets");
    }
    make_conflict(&mut app, "other disk text\n");
    if !app.workspace.vfs.conflicts().is_empty() {
        assert!(click_label(&ctx, &mut app, "Keep Memory", 1400.0, 900.0));
        assert!(app.workspace.vfs.conflicts().is_empty());
    }

    // 6. All 4 docked panels render cleanly
    for tw in [ToolWindowId::Project, ToolWindowId::Commit] {
        app.panels.open_left_tw = Some(tw);
        let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    }
    for tw in [ToolWindowId::GitLog, ToolWindowId::Find] {
        app.panels.open_bottom_tw = Some(tw);
        let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    }

    // Click perimeter stripe buttons
    app.panels.open_left_tw = None;
    app.panels.open_bottom_tw = None;
    let _ = click_label(&ctx, &mut app, "Git", 1400.0, 900.0);
    let _ = click_label(&ctx, &mut app, "Find", 1400.0, 900.0);
    app.panels.open_left_tw = None;
    app.panels.open_bottom_tw = None;

    // 7. Horizontal & Vertical SplitNode rendering
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::SplitRight);
    app.execute_action(&ctx, ActionId::SplitDown);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    app.execute_action(&ctx, ActionId::Unsplit);
    app.execute_action(&ctx, ActionId::Unsplit);

    // 8. Rainbow CSV and Markdown text rendering in EditorViewport
    let md_bid = app
        .workspace
        .vfs
        .new_untitled("readme.md", "# Title\n\nBody text\n");
    app.open_buffer_in_active_group(md_bid);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    let csv_bid = app.workspace.vfs.new_untitled("grid.csv", "a,b\n1,2\n");
    app.open_buffer_in_active_group(csv_bid);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 11. Empty editor watermark (tall with emblem + short without emblem + click shortcut row!)
    app.execute_action(&ctx, ActionId::CloseAllTabs);
    if app.modals.pending_close.is_some() {
        assert!(click_label(&ctx, &mut app, "Don't Save", 1400.0, 900.0));
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 300.0)); // short -> show_emblem = false
    assert!(click_label(&ctx, &mut app, "Search All", 1400.0, 900.0));
    assert!(app.modals.search_all.open);
    app.modals.search_all.open = false;

    // 13. eframe::App trait methods (`clear_color`, `persist_egui_memory`, `on_exit`)
    for theme in [
        ThemeKind::GraphiteSlate,
        ThemeKind::BasaltMonolith,
        ThemeKind::LimestoneLight,
    ] {
        app.cfg.theme = theme;
        let cc = app.clear_color(&egui::Visuals::dark());
        assert_eq!(cc[3], 1.0);
    }
    assert!(!app.persist_egui_memory());
    app.open_file_at(&main_rs, Some(0), Some(0));
    if let Some(b) = app.workspace.vfs.get_mut(app.active_buffer_id().unwrap()) {
        buf_prepend(b, "// on_exit edit\n");
    }
    app.on_exit(None);
    assert!(!app
        .workspace
        .vfs
        .get(app.active_buffer_id().unwrap())
        .unwrap()
        .is_dirty());
}

#[test]
fn bars_stripes_splits_dividers_and_diff_tab_ui_outcomes() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, _ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.cfg.show_navigation_bar = true;
    app.cfg.show_status_bar = true;
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. MenuBar: File -> File Properties -> File Encoding -> UTF-8 BOM
    let base = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let m1 = click_in(&ctx, &mut app, &base, "File", 1400.0, 900.0).unwrap();
    let m2 = hover_in(&ctx, &mut app, &m1, "File Properties", 1400.0, 900.0).unwrap();
    let m3 = hover_in(&ctx, &mut app, &m2, "File Encoding", 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m3, "UTF-8 BOM", 1400.0, 900.0).is_some());
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().encoding,
        FileEncoding::Utf8Bom
    );

    // MenuBar: File -> File Properties -> Line Separators -> CRLF
    let base = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let m1 = click_in(&ctx, &mut app, &base, "File", 1400.0, 900.0).unwrap();
    let m2 = hover_in(&ctx, &mut app, &m1, "File Properties", 1400.0, 900.0).unwrap();
    let m3 = hover_in(&ctx, &mut app, &m2, "Line Separators", 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m3, "CRLF", 1400.0, 900.0).is_some());
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().line_ending,
        LineEnding::CrLf
    );

    // MenuBar: File -> Open Recent -> project & Clear List
    let recent_name = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    app.cfg.add_recent_project(dir.path().to_path_buf());
    let base = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let m1 = click_in(&ctx, &mut app, &base, "File", 1400.0, 900.0).unwrap();
    let m2 = hover_in(&ctx, &mut app, &m1, "Open Recent", 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m2, &recent_name, 1400.0, 900.0).is_some());
    assert!(app.runtime.status_msg.contains("Opened workspace"));
    for _ in 0..100 {
        if !app.workspace.workspace_index.is_indexing() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    app.cfg.add_recent_project(dir.path().to_path_buf());
    let base = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let m1 = click_in(&ctx, &mut app, &base, "File", 1400.0, 900.0).unwrap();
    let m2 = hover_in(&ctx, &mut app, &m1, "Open Recent", 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m2, "Clear List", 1400.0, 900.0).is_some());
    assert!(app.cfg.recent_projects.is_empty());

    // 2. StatusBar: goto_line, toggle_auto_save, open_branches, set_line_ending, convert_encoding, reload_encoding, set_indent, toggle_read_only
    app.open_file_at(&main_rs, Some(0), Some(0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(click_label(&ctx, &mut app, "1:1", 1400.0, 900.0));
    assert!(app.modals.search_all.open);
    assert!(app.modals.search_all.query.starts_with(':'));
    app.modals.search_all.open = false;

    let prev_auto = app.cfg.auto_save_on_focus_loss;
    assert!(click_label(&ctx, &mut app, "Auto-Save", 1400.0, 900.0));
    assert_ne!(app.cfg.auto_save_on_focus_loss, prev_auto);

    // Status bar line ending menu
    let cur_le_lbl = app.workspace.vfs.get(main_bid).unwrap().line_ending.label();
    let base = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let m_le = click_in(&ctx, &mut app, &base, cur_le_lbl, 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m_le, "LF", 1400.0, 900.0).is_some());
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().line_ending,
        LineEnding::Lf
    );

    // Status bar encoding menu: Convert & Reload
    let cur_enc_lbl = app.workspace.vfs.get(main_bid).unwrap().encoding.label();
    let base = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let m_enc = click_in(&ctx, &mut app, &base, cur_enc_lbl, 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m_enc, "Convert to UTF-8", 1400.0, 900.0).is_some());
    app.runtime.status_msg.clear();
    let cur_enc_lbl2 = app.workspace.vfs.get(main_bid).unwrap().encoding.label();
    let base = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let m_enc2 = click_in(&ctx, &mut app, &base, cur_enc_lbl2, 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m_enc2, "Reload as UTF-8", 1400.0, 900.0).is_some());

    // Status bar indent menu
    let base = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let m_ind = click_in(&ctx, &mut app, &base, "4 spaces", 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m_ind, "2 spaces", 1400.0, 900.0).is_some());
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().indent_style,
        IndentStyle::Spaces(2)
    );

    // Status bar read-only lock toggle
    let out_sb = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    if let Some(sp_r) = find_text_rect(&out_sb, "2 spaces") {
        let _ = send_click(
            &ctx,
            &mut app,
            Pos2::new(1386.0, sp_r.center().y),
            1400.0,
            900.0,
        );
    }

    // Status bar branch click (constrain to bottom status bar so `main` doesn't match `main.rs`)
    let br_name = app.vcs.git.as_ref().unwrap().current_branch();
    let out_br = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut br_items = Vec::new();
    for cs in &out_br.shapes {
        collect_text_rects(&cs.shape, &mut br_items);
    }
    let br_pos = br_items
        .iter()
        .find(|(t, r)| t.contains(&br_name) && r.min.y > 850.0)
        .map(|(_, r)| r.center())
        .expect("branch label in status bar");
    let _ = send_click(&ctx, &mut app, br_pos, 1400.0, 900.0);
    assert!(app.modals.branches_popup.open);
    app.modals.branches_popup.open = false;

    // 3. NavigationBar breadcrumb dropdown -> open sibling file (`lib.rs`)
    app.panels.open_left_tw = None;
    let base = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let m_nav = click_in(&ctx, &mut app, &base, "src", 1400.0, 900.0).unwrap();
    assert!(click_in(&ctx, &mut app, &m_nav, "lib.rs", 1400.0, 900.0).is_some());
    assert_eq!(
        app.workspace
            .vfs
            .get(app.active_buffer_id().unwrap())
            .unwrap()
            .title,
        "lib.rs"
    );

    // 4. Left vertical stripe buttons (`Project`, `Commit`, `Structure`)
    // Left stripe is at x = 14.0 (stripe_w = 28)
    let _ = send_click(&ctx, &mut app, Pos2::new(14.0, 120.0), 1400.0, 900.0);
    let _ = send_click(&ctx, &mut app, Pos2::new(14.0, 200.0), 1400.0, 900.0);
    let _ = send_click(&ctx, &mut app, Pos2::new(14.0, 800.0), 1400.0, 900.0);
    app.panels.open_left_tw = None;
    app.panels.open_bottom_tw = None;

    // 5. Horizontal & Vertical split dividers: drag + double-click reset!
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::SplitRight);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    // Central panel spans roughly x=[28..1400], mid_x ~= 714
    send_drag(
        &ctx,
        &mut app,
        Pos2::new(714.0, 450.0),
        Pos2::new(600.0, 450.0),
        1400.0,
        900.0,
    );
    send_double_click(&ctx, &mut app, Pos2::new(600.0, 450.0), 1400.0, 900.0);
    app.execute_action(&ctx, ActionId::Unsplit);
    app.execute_action(&ctx, ActionId::SplitDown);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    // Vertical split mid_y ~= 450
    send_drag(
        &ctx,
        &mut app,
        Pos2::new(700.0, 460.0),
        Pos2::new(700.0, 380.0),
        1400.0,
        900.0,
    );
    send_double_click(&ctx, &mut app, Pos2::new(700.0, 380.0), 1400.0, 900.0);
    app.execute_action(&ctx, ActionId::Unsplit);

    // 6. EditorViewport clicks, caret movement (`nav_history.record_visit`), and edits (`record_edit`)
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.panels.focus = FocusTarget::Editor;
    let _ = send_click(&ctx, &mut app, Pos2::new(300.0, 260.0), 1400.0, 900.0);
    let _ = send_key(
        &ctx,
        &mut app,
        Key::ArrowDown,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    let mut type_raw = make_raw(1400.0, 900.0);
    type_raw.events.push(egui::Event::Text("//".into()));
    let _ = run_frame(&ctx, &mut app, type_raw);
    app.execute_action(&ctx, ActionId::Undo);

    // 8. DiffTab inside render_frame (also exercises NavBar diff-tab `target_right_path` fallback!)
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("render_diff_ui".into()),
        tab_title: "Diff: main.rs".into(),
        tooltip: "Diff: main.rs".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "fn a() {}\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "Working".into(),
            text: "fn a() { let x = 1; }\n",
            editable: true,
        },
        target_right_path: Some(main_rs.clone()),
    });
    app.diff_merge.diff_tabs.get_mut(&did).unwrap().nav_series =
        Some(DiffFileSeries::WorkingTree {
            paths: vec![main_rs.clone(), lib_rs.clone()],
            index: 0,
        });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    // Click inside diff tab (`clicked_focus`)
    let _ = send_click(&ctx, &mut app, Pos2::new(500.0, 300.0), 1400.0, 900.0);
    // Dirty right buffer & click Apply button
    buf_prepend(
        &mut app.diff_merge.diff_tabs.get_mut(&did).unwrap().right_buf,
        "// diff apply\n",
    );
    let _ = click_label(&ctx, &mut app, "Apply", 1400.0, 900.0);

    // 9. Empty editor background click (`FocusGroup`)
    app.execute_action(&ctx, ActionId::CloseAllTabs);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let _ = send_click(&ctx, &mut app, Pos2::new(150.0, 200.0), 1400.0, 900.0);
    assert_eq!(app.panels.focus, FocusTarget::Editor);
}

#[test]
fn maximized_startup_avoids_redundant_maximize_and_restores_saved_size_on_unmaximize() {
    let ctx = make_ctx();
    let cfg = AppConfig {
        window_maximized: true,
        window_width: 1440.0,
        window_height: 860.0,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.runtime.restore_saved_size_on_unmaximize = true;
    assert_eq!(app.runtime.startup_window_settle_frames, 5);

    // 1. When OS reports already maximized during settle frames, do not spam Maximized(true)
    for _ in 0..5 {
        let mut raw = make_raw(1920.0, 1040.0);
        let vp = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        vp.minimized = Some(false);
        vp.maximized = Some(true);
        vp.inner_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1920.0, 1040.0)));
        let out = run_frame(&ctx, &mut app, raw);
        let cmds = &out.viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(
            !cmds.contains(&egui::ViewportCommand::Maximized(true)),
            "Expected no redundant Maximized(true) when already maximized, got {cmds:?}"
        );
    }
    assert_eq!(app.runtime.startup_window_settle_frames, 0);
    assert!(app.cfg.window_maximized);

    // 2. First unmaximize restores saved [1440, 860] instead of overwriting with 800x600 fallback
    let mut raw_restore = make_raw(800.0, 600.0);
    let vp = raw_restore
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default();
    vp.minimized = Some(false);
    vp.maximized = Some(false);
    vp.inner_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0)));
    let out_restore = run_frame(&ctx, &mut app, raw_restore);
    let cmds = &out_restore.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(
        cmds.contains(&egui::ViewportCommand::InnerSize(egui::vec2(1440.0, 860.0))),
        "Expected InnerSize(1440, 860) on first unmaximize, got {cmds:?}"
    );
    assert!(!app.cfg.window_maximized);
    assert!(!app.runtime.restore_saved_size_on_unmaximize);
    assert_eq!(app.cfg.window_width, 1440.0);
    assert_eq!(app.cfg.window_height, 860.0);
}

#[test]
fn long_path_conflict_banner_view_diff_remains_clickable() {
    let dir = TestTempDir::new();
    let deep_dir = dir
        .path()
        .join("Packages")
        .join("OpenAI.Codex_2p2nqsd0c76g0")
        .join("LocalCache")
        .join("Local")
        .join("Temp")
        .join("workspace_with_a_very_long_directory_name_segment")
        .join("src");
    std::fs::create_dir_all(&deep_dir).unwrap();
    let long_file = deep_dir.join("module_with_long_filename_for_banner_regression.rs");
    assert!(
        long_file.to_string_lossy().len() >= 150,
        "expected long test path >= 150 chars, got {}",
        long_file.to_string_lossy().len()
    );
    std::fs::write(&long_file, "fn initial() {}\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new_with_config(
        AppConfig::default(),
        Some(dir.path().to_path_buf()),
        None,
        None,
        true,
    );
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.open_file_at(&long_file, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();

    // 1. Trigger external disk conflict on long path and click "View Diff" + "Keep Memory"
    if let Some(b) = app.workspace.vfs.get_mut(bid) {
        buf_prepend(b, "// in-memory change on long path\n");
    }
    std::fs::write(&long_file, "fn disk_changed() {}\n").unwrap();
    let deadline = Instant::now() + Duration::from_millis(600);
    while app.workspace.vfs.conflicts().is_empty() && Instant::now() < deadline {
        app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(1);
        let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
        if app.workspace.vfs.conflicts().is_empty() {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    assert!(
        !app.workspace.vfs.conflicts().is_empty(),
        "expected external disk conflict to be detected"
    );
    assert!(
        click_label(&ctx, &mut app, "View Diff", 1280.0, 800.0),
        "View Diff button must remain visible & clickable with long paths"
    );
    assert!(app.active_diff_tab_id().is_some());
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(
        click_label(&ctx, &mut app, "Keep Memory", 1280.0, 800.0),
        "Keep Memory button must remain visible & clickable with long paths"
    );
    assert!(app.workspace.vfs.conflicts().is_empty());
}

#[test]
fn split_canvas_vertical_divider_diff_hunks_buffer_outcomes_and_merge_tab_ui() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, _ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.panels.open_left_tw = None;
    app.panels.open_bottom_tw = None;
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();

    // 1. Vertical split divider: exact hit-test drag changes ratio, double-click resets to 0.5
    app.execute_action(&ctx, ActionId::SplitDown);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out_split = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let div_y = find_vertical_split_divider_y(&out_split, 10.0, 250.0, 650.0)
        .expect("vertical split horizontal divider line");
    send_drag(
        &ctx,
        &mut app,
        Pos2::new(700.0, div_y),
        Pos2::new(700.0, div_y - 120.0),
        1400.0,
        900.0,
    );
    let SplitNode::Branch {
        horizontal: false,
        ratio: dragged_ratio,
        ..
    } = app.workspace.splits
    else {
        panic!("expected vertical split branch");
    };
    assert!(
        dragged_ratio < 0.45,
        "dragging vertical split divider upward should reduce ratio, got {dragged_ratio}"
    );
    let out_after_drag = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let new_div_y = find_vertical_split_divider_y(&out_after_drag, 10.0, 150.0, 650.0)
        .expect("updated vertical split divider line");
    send_double_click(&ctx, &mut app, Pos2::new(700.0, new_div_y), 1400.0, 900.0);
    let SplitNode::Branch {
        horizontal: false,
        ratio: reset_ratio,
        ..
    } = app.workspace.splits
    else {
        panic!("expected vertical split branch");
    };
    assert!(
        (reset_ratio - 0.5).abs() < 0.01,
        "double-clicking vertical split divider must reset ratio to 0.5, got {reset_ratio}"
    );
    app.execute_action(&ctx, ActionId::Unsplit);

    // 2. TabBar activate_tab & reorder_tab actions
    app.open_file_at(&lib_rs, Some(0), Some(0));
    let lib_bid = app.active_buffer_id().unwrap();
    let gid = app.workspace.active_group_id;
    let mut disp = Vec::new();
    app.apply_split_ui_action(
        SplitUiAction::TabBar(
            gid,
            TabBarAction {
                activate_tab: Some(0),
                reorder_tab: Some((0, 1)),
                ..Default::default()
            },
        ),
        &mut disp,
    );
    assert_eq!(
        app.workspace.splits.find_group(gid).unwrap().tabs[1].buffer_id(),
        Some(main_bid)
    );
    assert_eq!(
        app.workspace.splits.find_group(gid).unwrap().tabs[0].buffer_id(),
        Some(lib_bid)
    );

    // 3. Fallback empty SyntaxSnapshot in render_buffer_tab when async syntax job is pending
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.workers.set_sync_mode(false);
    app.syntax.syntax_cache.remove(&main_bid);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    app.workers.set_sync_mode(true);
    assert!(app.workers.is_sync_mode());

    // 4. Buffer tab outcomes: caret_moved, edited, inline VCS popup (Copy Old, Stage Hunk,
    //    Unstage Hunk, Stage File, Rollback), Blame jump, FindBar Select All, Log export, ContextMenu
    let mod_main = "fn helper() {\n    let x = 777;\n    let y = 2;\n}\n\nfn main() {\n    helper();\n    alpha_fn();\n}\n";
    std::fs::write(&main_rs, mod_main).unwrap();
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        let mut cs = CaretSet::single(0);
        b.replace_all_text(mod_main, &mut cs);
    }
    app.panels.focus = FocusTarget::Editor;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::ArrowDown,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    let mut txt_raw = make_raw(1400.0, 900.0);
    txt_raw.events.push(egui::Event::Text("//".into()));
    let _ = run_frame(&ctx, &mut app, txt_raw);
    app.execute_action(&ctx, ActionId::Undo);

    // Inline VCS popup buttons on modified git buffer
    app.ensure_gutter_hunks_fresh(main_bid);
    let hid = app.vcs.gutter_hunk_cache.get(&main_bid).unwrap().1[0].id;
    let open_vcs_popup = |app: &mut TextCragApp, h: usize| {
        if let Some(t) = app
            .workspace
            .splits
            .find_group_mut(app.workspace.active_group_id)
            .and_then(|g| g.active_tab_mut())
        {
            t.view.active_vcs_popup_hunk = Some(h);
        }
    };

    open_vcs_popup(&mut app, hid);
    assert!(click_label(&ctx, &mut app, "Copy Old", 1400.0, 900.0));
    assert!(app
        .runtime
        .last_clipboard
        .as_ref()
        .is_some_and(|p| p.text.contains("let x = 1")));

    open_vcs_popup(&mut app, hid);
    assert!(click_label(&ctx, &mut app, "Stage Hunk", 1400.0, 900.0));
    assert!(app
        .vcs
        .staged_hunks_cache
        .get(&main_bid)
        .is_some_and(|s| s.contains(&hid)));

    open_vcs_popup(&mut app, hid);
    assert!(click_label(&ctx, &mut app, "Unstage Hunk", 1400.0, 900.0));
    assert!(!app
        .vcs
        .staged_hunks_cache
        .get(&main_bid)
        .is_some_and(|s| s.contains(&hid)));

    open_vcs_popup(&mut app, hid);
    assert!(click_label(&ctx, &mut app, "Stage File", 1400.0, 900.0));
    assert!(app.runtime.status_msg.contains("Staged"));

    open_vcs_popup(&mut app, hid);
    assert!(click_label(&ctx, &mut app, "Revert", 1400.0, 900.0));
    assert_eq!(app.runtime.status_msg, "Rolled back Git hunk");
    assert!(app
        .workspace
        .vfs
        .get(main_bid)
        .unwrap()
        .text()
        .contains("let x = 1;"));

    // Blame gutter click -> JumpCommitOid opens GitLog
    app.execute_action(&ctx, ActionId::GitShowBlame);
    assert!(click_label(&ctx, &mut app, "Crag Tester", 1400.0, 900.0));
    assert_eq!(app.panels.open_bottom_tw, Some(ToolWindowId::GitLog));
    app.panels.open_bottom_tw = None;
    app.execute_action(&ctx, ActionId::GitShowBlame); // turn off blame

    // In-file FindBar "Select All" -> SelectAllFindMatches
    app.execute_action(&ctx, ActionId::FindInFile);
    if let Some(t) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        t.view.find_bar.opts.query = "helper".into();
        if let Some(b) = app.workspace.vfs.get(main_bid) {
            t.view.find_bar.recompute(b, None);
        }
    }
    assert!(click_label(&ctx, &mut app, "Select All", 1400.0, 900.0));
    assert!(
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap()
            .view
            .carets
            .len()
            >= 2
    );
    if let Some(t) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        t.view.find_bar.open = false;
    }

    // Editor right-click context menu -> dispatched_actions
    let ctx_out = send_right_click(&ctx, &mut app, Pos2::new(400.0, 260.0), 1400.0, 900.0);
    assert!(
        click_in(
            &ctx,
            &mut app,
            &ctx_out,
            "Column Selection Mode",
            1400.0,
            900.0,
        )
        .is_some(),
        "expected Column Selection Mode in editor context menu"
    );
    assert!(
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap()
            .view
            .carets
            .column_mode
    );

    // Log banner "Open in New Tab" -> ExportFilteredLogToTab
    let log_bid = app
        .workspace
        .vfs
        .new_untitled("worker.log", "INFO boot\nERROR timeout\nERROR crash\n");
    app.open_buffer_in_active_group(log_bid);
    if let Some(t) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        t.view.log_filter.opts.query = "ERROR".into();
    }
    assert!(click_label(
        &ctx,
        &mut app,
        "Open in New Tab",
        1400.0,
        900.0
    ));
    let exp_bid = app.active_buffer_id().unwrap();
    assert_eq!(
        app.workspace.vfs.get(exp_bid).unwrap().title,
        "worker (filtered).log"
    );

    // 5. DiffTab UI outcomes: F4 jump_to_source, Alt+Shift+Right step_series,
    //    Stage Hunk, Unstage Hunk, Revert Hunk (LF, CRLF, CR, and non-open file!) + error branches
    // Use a fresh modification so `.git/index` does not already hold this hunk staged
    let diff_main = "fn helper() {\n    let x = 888;\n    let y = 2;\n}\n\nfn main() {\n    helper();\n    alpha_fn();\n}\n";
    std::fs::write(&main_rs, diff_main).unwrap();
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        let mut cs = CaretSet::single(0);
        b.replace_all_text(diff_main, &mut cs);
    }
    std::fs::write(&lib_rs, "pub fn alpha_fn() -> i32 {\n    999\n}\n").unwrap();
    let head_main = app
        .vcs
        .git
        .as_ref()
        .unwrap()
        .head_file_content(&main_rs)
        .unwrap();
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some(format!("git_head:{}", main_rs.display())),
        tab_title: "Diff: main.rs".into(),
        tooltip: "Git Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: &head_main,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "src/main.rs".into(),
            text: diff_main,
            editable: true,
        },
        target_right_path: Some(main_rs.clone()),
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.is_working_tree_git_diff = true;
        d.nav_series = Some(DiffFileSeries::WorkingTree {
            paths: vec![main_rs.clone(), lib_rs.clone()],
            index: 0,
        });
    }
    app.panels.focus = FocusTarget::Editor;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Alt+Shift+ArrowRight steps series to lib.rs, Alt+Shift+ArrowLeft steps back to main.rs
    let _ = send_key(
        &ctx,
        &mut app,
        Key::ArrowRight,
        egui::Modifiers::ALT | egui::Modifiers::SHIFT,
        1400.0,
        900.0,
    );
    assert_eq!(
        app.diff_merge.diff_tabs.get(&did).unwrap().tab_title,
        "Diff: lib.rs"
    );
    let _ = send_key(
        &ctx,
        &mut app,
        Key::ArrowLeft,
        egui::Modifiers::ALT | egui::Modifiers::SHIFT,
        1400.0,
        900.0,
    );
    assert_eq!(
        app.diff_merge.diff_tabs.get(&did).unwrap().tab_title,
        "Diff: main.rs"
    );

    // Stage Hunk -> Unstage Hunk -> Revert Hunk via DiffTab toolbar buttons
    assert!(click_label(&ctx, &mut app, "Stage Hunk", 1400.0, 900.0));
    assert!(app.runtime.status_msg.contains("Staged hunk"));
    assert!(!app
        .diff_merge
        .diff_tabs
        .get(&did)
        .unwrap()
        .staged_hunk_ids
        .is_empty());

    assert!(click_label(&ctx, &mut app, "Unstage Hunk", 1400.0, 900.0));
    assert!(app.runtime.status_msg.contains("Unstaged hunk"));
    assert!(app
        .diff_merge
        .diff_tabs
        .get(&did)
        .unwrap()
        .staged_hunk_ids
        .is_empty());

    // Write CRLF to disk and refresh open buffer/diff snapshot before Revert Hunk
    let crlf_mod = mod_main.replace('\n', "\r\n");
    std::fs::write(&main_rs, &crlf_mod).unwrap();
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        let mut cs = CaretSet::single(0);
        let _ = b.reload_from_disk(&mut cs);
    }
    app.workspace.vfs.clear_conflict(main_bid);
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.right_buf
            .replace_all_text(mod_main, &mut d.right_view.carets);
        d.target_right_disk_snapshot = crag_core::DiskSnapshot::capture_from_path(&main_rs)
            .ok()
            .flatten();
        d.mark_saved();
        d.recompute_diff_and_folds();
    }
    assert!(click_label(&ctx, &mut app, "Revert Hunk", 1400.0, 900.0));
    assert!(
        app.runtime.status_msg.contains("Rolled back hunk"),
        "expected Rolled back hunk, got: {}",
        app.runtime.status_msg
    );
    assert!(std::fs::read_to_string(&main_rs).unwrap().contains("\r\n"));

    // Also test RollbackDiffHunk with CR line ending & with a non-open file + hunk error branches
    let cr_mod = mod_main.replace('\n', "\r");
    std::fs::write(&main_rs, &cr_mod).unwrap();
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        let mut cs = CaretSet::single(0);
        let _ = b.reload_from_disk(&mut cs);
    }
    app.workspace.vfs.clear_conflict(main_bid);
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.right_buf
            .replace_all_text(mod_main, &mut d.right_view.carets);
        d.target_right_disk_snapshot = crag_core::DiskSnapshot::capture_from_path(&main_rs)
            .ok()
            .flatten();
        d.mark_saved();
        d.recompute_diff_and_folds();
    }
    // Error branches for Stage/Unstage hunk on a file outside the Git repository
    let outside_dir = tempfile::tempdir().unwrap();
    let outside_file = outside_dir.path().join("outside.rs");
    std::fs::write(&outside_file, "fn outside() {}\n").unwrap();
    let outside_bid = app.workspace.vfs.open_file(&outside_file).unwrap();
    let empty_sel = crag_vcs::HunkSelection {
        left_start: 0,
        left_end: 0,
        right_start: 0,
        right_end: 0,
        left_lines: Vec::new(),
        right_lines: Vec::new(),
        left_snapshot_hash: 0,
        right_snapshot_hash: 0,
    };
    app.apply_split_ui_action(
        SplitUiAction::StageBufferHunk(outside_bid, empty_sel.clone()),
        &mut disp,
    );
    assert!(app.runtime.status_msg.contains("Stage hunk error:"));
    app.apply_split_ui_action(
        SplitUiAction::UnstageBufferHunk(outside_bid, empty_sel.clone()),
        &mut disp,
    );
    assert!(app.runtime.status_msg.contains("Unstage hunk error:"));
    app.apply_split_ui_action(
        SplitUiAction::StageDiffHunk(did, outside_file.clone(), empty_sel.clone()),
        &mut disp,
    );
    assert!(app.runtime.status_msg.contains("Stage hunk error:"));
    app.apply_split_ui_action(
        SplitUiAction::UnstageDiffHunk(did, outside_file, empty_sel),
        &mut disp,
    );
    assert!(app.runtime.status_msg.contains("Unstage hunk error:"));

    let real_sel = {
        let d = app.diff_merge.diff_tabs.get(&did).unwrap();
        let h = &d.cached_diff.hunks[d.cached_diff.changed_indices[0]];
        crag_vcs::HunkSelection::from_diff_hunk(&d.left_buf.text(), &d.right_buf.text(), h)
    };
    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did, main_rs.clone(), real_sel),
        &mut disp,
    );
    assert!(std::fs::read_to_string(&main_rs).unwrap().contains('\r'));

    // Non-open file RollbackDiffHunk path (close lib_rs from VFS first)
    app.open_file_at(&lib_rs, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.workspace.vfs.id_for_path(&lib_rs).is_none());
    let head_lib = app
        .vcs
        .git
        .as_ref()
        .unwrap()
        .head_file_content(&lib_rs)
        .unwrap();
    let lib_disk_mod = "pub fn alpha_fn() -> i32 {\n    999\n}\n";
    std::fs::write(&lib_rs, lib_disk_mod).unwrap();
    let did_lib = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("lib_non_open_rollback".into()),
        tab_title: "Diff: lib.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: &head_lib,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "src/lib.rs".into(),
            text: lib_disk_mod,
            editable: true,
        },
        target_right_path: Some(lib_rs.clone()),
    });
    let lib_sel = {
        let d = app.diff_merge.diff_tabs.get(&did_lib).unwrap();
        let h = &d.cached_diff.hunks[d.cached_diff.changed_indices[0]];
        crag_vcs::HunkSelection::from_diff_hunk(&d.left_buf.text(), &d.right_buf.text(), h)
    };
    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did_lib, lib_rs.clone(), lib_sel),
        &mut disp,
    );
    assert!(std::fs::read_to_string(&lib_rs).unwrap().contains("42"));

    // F4 inside focused DiffTab -> jump_to_source -> OpenFileAt
    app.panels.focus = FocusTarget::Editor;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(
        &ctx,
        &mut app,
        Key::F4,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert_eq!(
        app.active_buffer_id(),
        app.workspace.vfs.id_for_path(&lib_rs)
    );

    // 6. MergeTab rendered inside split canvas: Cancel in cli_merge_mode triggers CloseMergeTab & pending_cli_close
    app.diff_merge.cli_merge_mode = true;
    app.runtime.allow_immediate_close = false;
    let _mid = app.open_merge_tab(
        "cli_merge.rs".into(),
        make_conflict_three_way_doc(),
        Some(dir.path().join("cli_merged_out.rs")),
    );
    assert!(click_label(&ctx, &mut app, "Cancel", 1400.0, 900.0));
    assert!(app.active_merge_tab_id().is_none());
    assert!(app.runtime.allow_immediate_close);
    // Run one more frame so pending_cli_close emits ViewportCommand::Close (`frame.rs:67-70`)
    let out_close = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = out_close;
    assert!(!app.diff_merge.pending_cli_close);
}

#[test]
fn pure_window_guard_dpi_settle_and_geometry_transitions() {
    use crate::app::window_guard::{
        step_dpi_transition, update_window_geometry_state, DpiStepOutcome, WindowGeometryUpdate,
    };
    use crag_core::AppConfig;

    let mut last_ppp = 0.0;
    let mut settle = 0u8;
    let mut epoch = 0u32;

    // Initial DPI observation records scale without entering transition.
    assert_eq!(
        step_dpi_transition(&mut last_ppp, &mut settle, &mut epoch, 1.0),
        DpiStepOutcome {
            in_transition: false,
            settled_now: false,
            request_repaint: false,
        }
    );
    assert_eq!(last_ppp, 1.0);
    assert_eq!(epoch, 0);

    // Cross-monitor DPI jump triggers 3 settle frames and bumps epoch on frame 3.
    let s1 = step_dpi_transition(&mut last_ppp, &mut settle, &mut epoch, 2.0);
    assert!(s1.in_transition && !s1.settled_now && s1.request_repaint);
    assert_eq!(settle, 2);
    assert_eq!(epoch, 0);

    let s2 = step_dpi_transition(&mut last_ppp, &mut settle, &mut epoch, 2.0);
    assert!(s2.in_transition && !s2.settled_now && s2.request_repaint);
    assert_eq!(settle, 1);

    let s3 = step_dpi_transition(&mut last_ppp, &mut settle, &mut epoch, 2.0);
    assert!(s3.in_transition && s3.settled_now && s3.request_repaint);
    assert_eq!(settle, 0);
    assert_eq!(epoch, 1);

    let s4 = step_dpi_transition(&mut last_ppp, &mut settle, &mut epoch, 2.0);
    assert!(!s4.in_transition && !s4.settled_now && !s4.request_repaint);

    // Window geometry transitions: minimized ignored, maximize saves config, unmaximize restores size.
    let mut cfg = AppConfig {
        window_maximized: true,
        window_width: 1440.0,
        window_height: 860.0,
        ..AppConfig::default()
    };
    let mut restore_flag = true;

    assert_eq!(
        update_window_geometry_state(
            &mut cfg,
            &mut restore_flag,
            true,
            Some(false),
            Some((300.0, 200.0))
        ),
        WindowGeometryUpdate {
            save_config: false,
            restore_inner_size: None,
        }
    );
    assert!(cfg.window_maximized);
    assert!(restore_flag);

    assert_eq!(
        update_window_geometry_state(
            &mut cfg,
            &mut restore_flag,
            false,
            Some(false),
            Some((1200.0, 700.0)),
        ),
        WindowGeometryUpdate {
            save_config: true,
            restore_inner_size: Some((1440.0, 860.0)),
        }
    );
    assert!(!cfg.window_maximized);
    assert!(!restore_flag);
    assert_eq!((cfg.window_width, cfg.window_height), (1440.0, 860.0));

    // Subsequent unmaximized resize updates saved dimensions (and ignores tiny sizes).
    let _ = update_window_geometry_state(
        &mut cfg,
        &mut restore_flag,
        false,
        Some(false),
        Some((1520.4, 880.6)),
    );
    assert_eq!((cfg.window_width, cfg.window_height), (1520.0, 881.0));
    let _ = update_window_geometry_state(
        &mut cfg,
        &mut restore_flag,
        false,
        Some(false),
        Some((200.0, 100.0)),
    );
    assert_eq!((cfg.window_width, cfg.window_height), (1520.0, 881.0));
}

#[test]
fn pure_window_guard_focus_loss_autosave_debounce() {
    use crate::app::window_guard::{
        evaluate_focus_loss_autosave, FocusLossAutoSaveAction, FOCUS_LOSS_AUTOSAVE_DEBOUNCE,
    };

    let t0 = Instant::now();
    let mut was_focused = true;
    let mut lost_since = None;

    // Losing focus starts the debounce timer and asks for a delayed repaint.
    let a1 =
        evaluate_focus_loss_autosave(&mut was_focused, &mut lost_since, false, false, true, t0);
    assert!(matches!(a1, FocusLossAutoSaveAction::WaitRepaint(_)));
    assert_eq!(lost_since, Some(t0));

    // Suppressed during DPI transition even after debounce elapses.
    let t_after = t0 + FOCUS_LOSS_AUTOSAVE_DEBOUNCE + Duration::from_millis(10);
    assert_eq!(
        evaluate_focus_loss_autosave(
            &mut was_focused,
            &mut lost_since,
            false,
            true,
            true,
            t_after
        ),
        FocusLossAutoSaveAction::None
    );

    // Fires once DPI transition ends and clears `lost_since`.
    assert_eq!(
        evaluate_focus_loss_autosave(
            &mut was_focused,
            &mut lost_since,
            false,
            false,
            true,
            t_after
        ),
        FocusLossAutoSaveAction::SaveNow
    );
    assert_eq!(lost_since, None);

    // Regaining focus clears any pending timer.
    let _ = evaluate_focus_loss_autosave(
        &mut was_focused,
        &mut lost_since,
        true,
        false,
        true,
        t_after,
    );
    let _ = evaluate_focus_loss_autosave(
        &mut was_focused,
        &mut lost_since,
        false,
        false,
        true,
        t_after,
    );
    assert!(lost_since.is_some());
    assert_eq!(
        evaluate_focus_loss_autosave(
            &mut was_focused,
            &mut lost_since,
            true,
            false,
            true,
            t_after
        ),
        FocusLossAutoSaveAction::None
    );
    assert_eq!(lost_since, None);
}

#[test]
fn blocking_confirm_modal_blocks_search_all_shortcuts_and_preserves_find_in_files_was_open() {
    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    let bid = app.workspace.vfs.new_untitled("dirty.rs", "let x = 1;\n");
    if let Some(b) = app.workspace.vfs.get_mut(bid) {
        b.version += 1;
    }
    app.open_buffer_in_active_group(bid);

    // 1. Open SearchAll in All tab + activate blocking `pending_close` modal
    app.modals.search_all.open = true;
    app.modals.search_all.tab = crate::popups::search_all::SearchAllTab::All;
    app.modals.search_all.query.clear();
    app.modals.pending_close = Some(PendingCloseAction::ExitApp {
        dirty_buffers: vec![bid],
    });

    // Press GotoFile chord (Ctrl+P on Windows/Linux, Cmd+P on macOS — query active keymap)
    let goto_chord = app
        .keymap
        .shortcut_for(ActionId::GotoFile)
        .expect("GotoFile binding");
    let goto_mods = egui::Modifiers {
        ctrl: goto_chord.mods.ctrl,
        alt: goto_chord.mods.alt,
        shift: goto_chord.mods.shift,
        mac_cmd: goto_chord.mods.cmd,
        command: if cfg!(target_os = "macos") {
            goto_chord.mods.cmd
        } else {
            goto_chord.mods.ctrl
        },
    };
    let goto_key = match goto_chord.key {
        crag_core::KeyCode::P => Key::P,
        crag_core::KeyCode::N => Key::N,
        other => panic!("unexpected GotoFile key {other:?}"),
    };
    let mut raw = make_raw(1280.0, 800.0);
    raw.modifiers = goto_mods;
    raw.events.push(egui::Event::Key {
        key: goto_key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: goto_mods,
    });
    let _ = run_frame(&ctx, &mut app, raw.clone());
    assert_eq!(
        app.modals.search_all.tab,
        crate::popups::search_all::SearchAllTab::All,
        "blocking confirm modal must prevent palette mode-switch shortcuts from dispatching into SearchAll"
    );

    // Positive control: once the blocking modal closes, the exact same chord switches SearchAll to Files
    app.modals.pending_close = None;
    let _ = run_frame(&ctx, &mut app, raw);
    assert_eq!(
        app.modals.search_all.tab,
        crate::popups::search_all::SearchAllTab::Files,
        "GotoFile chord should switch SearchAll to Files once no blocking confirm modal is open"
    );
    app.modals.search_all.open = false;

    // 2. Find in Files preserves `was_open == true` across blocking-modal suspension so dragged
    //    window coordinates are not snapped back to center on resume.
    app.modals.find_in_files.open = true;
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert!(app.modals.find_in_files.was_open);

    app.modals.pending_close = Some(PendingCloseAction::ExitApp {
        dirty_buffers: vec![bid],
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert!(
        app.modals.find_in_files.was_open,
        "suspending Find in Files behind a blocking confirm modal must keep was_open == true"
    );
}

#[test]
fn disk_conflict_banner_matches_inset_card_top_corner_radius() {
    let ctx = make_ctx();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("conflict.rs");
    std::fs::write(&path, "original\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.cfg.theme = ThemeKind::BasaltMonolith;
    app.open_file_at(&path, Some(0), Some(0));
    let bid = app.active_buffer_id().expect("active buffer");
    if let Some(b) = app.workspace.vfs.get_mut(bid) {
        let mut cs = CaretSet::single(0);
        b.replace_all_text("in memory\n", &mut cs);
    }
    std::fs::write(&path, "on disk changed\n").unwrap();
    let mut carets = app.collect_carets_map();
    let _ = app.workspace.vfs.poll_external_changes(&mut carets);
    assert!(
        !app.workspace.vfs.conflicts().is_empty(),
        "expected external disk conflict"
    );

    let pal = ThemePalette::for_theme(app.cfg.theme, app.cfg.ui_font_size);
    let out = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let expected_top = (pal.inset_radius as u8).saturating_sub(1);
    let expected_rad = egui::CornerRadius {
        nw: expected_top,
        ne: expected_top,
        sw: 0,
        se: 0,
    };
    let has_rounded_banner = out.shapes.iter().any(|cs| {
        fn walk(s: &egui::Shape, fill: egui::Color32, rad: egui::CornerRadius) -> bool {
            match s {
                egui::Shape::Rect(rs) => rs.fill == fill && rs.corner_radius == rad,
                egui::Shape::Vec(v) => v.iter().any(|c| walk(c, fill, rad)),
                _ => false,
            }
        }
        walk(&cs.shape, pal.diff_conflict_bg, expected_rad)
    });
    assert!(
        has_rounded_banner,
        "disk conflict banner must use top CornerRadius {expected_rad:?} to sit flush inside rounded inset card"
    );
}

#[test]
fn unified_inline_edit_focus_commit_and_rollback_hunk_guards() {
    let ctx = make_ctx();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("edit.txt");
    std::fs::write(&file, "line1\nnew\nline3\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("focus_rollback_guard".into()),
        tab_title: "Diff: edit.txt".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "line1\nold\nline3\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "edit.txt".into(),
            text: "line1\nnew\nline3\n",
            editable: true,
        },
        target_right_path: Some(file.clone()),
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.unified_mode = true;
        d.editing_unified_line = Some((0, "line1_modal_draft".into()));
    }

    // 1. Opening a modal suspends focus without destroying or committing the live inline draft.
    app.modals.find_in_files.open = true;
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert_eq!(
        app.diff_merge.diff_tabs[&did].editing_unified_line,
        Some((0, "line1_modal_draft".into())),
        "opening a modal must preserve live Unified inline draft"
    );

    // 2. Closing modal & moving focus to a non-editor pane (e.g., Project tool window) commits the draft.
    app.modals.find_in_files.open = false;
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert!(app.diff_merge.diff_tabs[&did]
        .editing_unified_line
        .is_none());
    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "line1_modal_draft\nnew\nline3\n"
    );

    // 3. RollbackDiffHunk refuses when diff tab has unsaved changes (preserving right_buf + disk).
    let sel = {
        let d = &app.diff_merge.diff_tabs[&did];
        let h = &d.cached_diff.hunks[d.cached_diff.changed_indices[0]];
        crag_vcs::HunkSelection::from_diff_hunk(&d.left_buf.text(), &d.right_buf.text(), h)
    };
    let mut disp = Vec::new();
    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did, file.clone(), sel),
        &mut disp,
    );
    assert!(app
        .runtime
        .status_msg
        .contains("diff tab has unsaved changes"));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "line1\nnew\nline3\n"
    );
    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "line1_modal_draft\nnew\nline3\n"
    );

    // 4. Clean diff tab with a no-op editing_unified_line succeeds rollback and clears the draft.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.right_buf
            .replace_all_text("line1\nnew\nline3\n", &mut d.right_view.carets);
        d.mark_saved();
        d.recompute_diff_and_folds();
        d.editing_unified_line = Some((0, "line1".into()));
    }
    let clean_sel = {
        let d = &app.diff_merge.diff_tabs[&did];
        let h = &d.cached_diff.hunks[d.cached_diff.changed_indices[0]];
        crag_vcs::HunkSelection::from_diff_hunk(&d.left_buf.text(), &d.right_buf.text(), h)
    };
    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did, file.clone(), clean_sel),
        &mut disp,
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "line1\nold\nline3\n"
    );
    assert!(app.diff_merge.diff_tabs[&did]
        .editing_unified_line
        .is_none());
}
