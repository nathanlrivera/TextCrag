use super::harness::*;
use crate::app::*;
use crate::theme::ThemePalette;
use crate::widgets::stripe::ToolWindowId;
use crag_core::{ActionId, CaretSet};
use egui::{Key, Pos2, Rect};
use std::collections::HashMap;

fn has_fill_in_x_range(
    shapes: &[egui::epaint::ClippedShape],
    color: egui::Color32,
    min_x: f32,
    max_x: f32,
) -> bool {
    fn visit(s: &egui::Shape, color: egui::Color32, min_x: f32, max_x: f32) -> bool {
        match s {
            egui::Shape::Rect(r) => {
                r.fill == color && r.rect.center().x >= min_x && r.rect.center().x <= max_x
            }
            egui::Shape::Vec(v) => v.iter().any(|x| visit(x, color, min_x, max_x)),
            _ => false,
        }
    }
    shapes
        .iter()
        .any(|cs| visit(&cs.shape, color, min_x, max_x))
}

fn click_once(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    pos: Pos2,
    button: egui::PointerButton,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    let mut r = make_raw(1400.0, 900.0);
    r.events = vec![
        egui::Event::ModifiersChanged(modifiers),
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers,
        },
        egui::Event::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers,
        },
    ];
    run_frame(ctx, app, r)
}

fn assert_causes_and_settle(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    expected_sites: &[&str],
    label: &str,
) -> egui::FullOutput {
    let mut causes = Vec::new();
    let follow = crate::test_support::discard_textures(ctx.run_ui(make_raw(1400.0, 900.0), |ui| {
        let c = ui.ctx();
        causes = c
            .repaint_causes()
            .into_iter()
            .map(|cause| format!("{cause:?}").replace('\\', "/"))
            .collect();
        app.render_frame(ui);
    }));
    for site in expected_sites {
        assert!(
            causes.iter().any(|c| c.contains(site)),
            "{label}: follow-up empty-event frame must cite {site:?} in repaint_causes, got {causes:?}"
        );
    }
    let mut settled_count = 0usize;
    let mut last_delay = std::time::Duration::ZERO;
    let mut last_causes = Vec::new();
    for _ in 0..5 {
        let mut frame_causes = Vec::new();
        let out =
            crate::test_support::discard_textures(ctx.run_ui(make_raw(1400.0, 900.0), |ui| {
                let c = ui.ctx();
                frame_causes = c
                    .repaint_causes()
                    .into_iter()
                    .map(|cause| format!("{cause:?}").replace('\\', "/"))
                    .collect();
                app.render_frame(ui);
            }));
        last_delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        last_causes = frame_causes;
        if last_delay > std::time::Duration::ZERO {
            settled_count += 1;
            if settled_count >= 2 {
                break;
            }
        } else {
            settled_count = 0;
        }
    }
    assert!(
        settled_count >= 2,
        "{label}: idle frames must settle without a repaint loop (delay={last_delay:?}, prev_causes={last_causes:?})"
    );
    follow
}

#[test]
fn buffer_split_focus_and_project_tree_row_clicks_schedule_immediate_repaints() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(src.join("b.rs"), "fn b() {}\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::Editor;
    let pal = ThemePalette::for_theme(app.cfg.theme, app.cfg.ui_font_size);

    // 1. Two buffer splits showing the same untitled buffer (SplitRight makes right group active):
    //    clicking the left buffer split must preserve Right's active underline on the click frame
    //    (zero mid-frame desync), activate Left, cite app/frame.rs in repaint_causes, and settle.
    app.execute_action(&ctx, ActionId::NewFile);
    let left_gid = app.workspace.active_group_id;
    app.execute_action(&ctx, ActionId::SplitRight);
    let right_gid = app.workspace.active_group_id;
    assert_ne!(left_gid, right_gid);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    let out_split = click_once(
        &ctx,
        &mut app,
        Pos2::new(500.0, 420.0),
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.workspace.active_group_id, left_gid);
    assert!(
        has_fill_in_x_range(&out_split.shapes, pal.tab_underline, 800.0, 1400.0),
        "click frame must still paint previously-active Right split underline (no mid-frame desync)"
    );
    let follow_split =
        assert_causes_and_settle(&ctx, &mut app, &["frame.rs"], "split focus switch");
    assert!(
        has_fill_in_x_range(&follow_split.shapes, pal.tab_underline, 260.0, 800.0),
        "follow-up frame must paint newly-active Left split underline"
    );

    // 2. Clicking from a focused docked tool window into the active buffer tab must switch focus
    //    to Editor, cite frame.rs in repaint_causes, and settle cleanly.
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = click_once(
        &ctx,
        &mut app,
        Pos2::new(540.0, 450.0),
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(app.panels.focus, FocusTarget::Editor);
    let _ = assert_causes_and_settle(&ctx, &mut app, &["frame.rs"], "tool-window to buffer click");

    // 3. ProjectTree directory click and Ctrl/Cmd+Click multi-select must cite explicit app repaint
    //    call sites in repaint_causes, render expanded children / Compare pair, and settle cleanly.
    let f_tree = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let src_pos = find_text_rect(&f_tree, "src")
        .expect("src directory row in ProjectTree")
        .center();
    let _ = click_once(
        &ctx,
        &mut app,
        src_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        app.panels.focus,
        FocusTarget::ToolWindow(ToolWindowId::Project)
    );
    let f_exp = assert_causes_and_settle(
        &ctx,
        &mut app,
        &["project_tree/mod.rs", "panels_and_popups.rs"],
        "ProjectTree directory click",
    );
    let a_pos = find_text_rect(&f_exp, "a.rs")
        .expect("expanded a.rs row")
        .center();
    let b_pos = find_text_rect(&f_exp, "b.rs")
        .expect("expanded b.rs row")
        .center();

    app.panels.project_tree.selected.clear();
    let _ = click_once(
        &ctx,
        &mut app,
        a_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::COMMAND,
    );
    let _ = assert_causes_and_settle(
        &ctx,
        &mut app,
        &["project_tree/mod.rs"],
        "multi-select a.rs",
    );
    let _ = click_once(
        &ctx,
        &mut app,
        b_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::COMMAND,
    );
    assert_eq!(app.panels.project_tree.selected.len(), 2);
    let _ = assert_causes_and_settle(
        &ctx,
        &mut app,
        &["project_tree/mod.rs"],
        "multi-select b.rs",
    );
    assert!(app.panels.project_tree.selected_compare_pair().is_some());
}

#[test]
fn tool_window_body_clicks_transfer_focus_from_editor_and_ctrl_enter_commit_repaints() {
    let (dir, main_rs, _lib_rs, _ws) = make_git_project();
    std::fs::write(&main_rs, "fn main() {\n    let v = 2;\n}\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().expect("opened main.rs");
    let orig_text = app.workspace.vfs.get(main_bid).unwrap().text();
    app.refresh_git_state();

    // 1. Commit panel body click transfers focus from Editor so Space toggles checkbox, not buffer.
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.focus = FocusTarget::Editor;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_commit = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let commit_bounds = Rect::from_min_max(Pos2::new(30.0, 80.0), Pos2::new(320.0, 600.0));
    let main_row =
        find_text_rect_where(&f_commit, "main.rs", |r| commit_bounds.contains(r.center()))
            .expect("main.rs row in Commit panel")
            .center();
    let _ = click_once(
        &ctx,
        &mut app,
        main_row,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        app.panels.focus,
        FocusTarget::ToolWindow(ToolWindowId::Commit),
        "clicking inside Commit body must transfer focus from Editor"
    );
    let _ = assert_causes_and_settle(
        &ctx,
        &mut app,
        &["panels_and_popups.rs"],
        "Commit body focus transition",
    );
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Space,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().text(),
        orig_text,
        "pressing Space after clicking Commit body must NOT edit open Editor buffer"
    );

    // 2. CommitPane Cmd/Ctrl+Enter drains Event::Key out of i.events; blocked pre-commit save
    //    must STILL schedule a 0ms repaint on the key frame itself so status_msg repaints immediately.
    app.panels.commit_pane.set_rel_checked("src/main.rs", true);
    app.panels.commit_pane.message = "blocked commit".into();
    if let Some(buf) = app.workspace.vfs.get_mut(main_bid) {
        buf_prepend(buf, "// unsaved\n");
        buf.read_only = true; // forces save_buffers to leave buffer dirty -> Commit blocked
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut r_commit = make_raw(1400.0, 900.0);
    r_commit.events = vec![
        egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
        egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
    ];
    let out_ce = run_frame(&ctx, &mut app, r_commit);
    assert!(
        app.runtime.status_msg.contains("read-only")
            || app.runtime.status_msg.contains("Commit blocked:"),
        "expected read-only/blocked commit status, got {:?}",
        app.runtime.status_msg
    );
    assert_eq!(
        out_ce.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "Cmd/Ctrl+Enter draining Event::Key must still schedule an immediate repaint"
    );
    let _ = assert_causes_and_settle(
        &ctx,
        &mut app,
        &["commit_pane/mod.rs", "panels_and_popups.rs"],
        "Cmd/Ctrl+Enter blocked commit repaint",
    );

    // Restore clean editable buffer for GitLog & Find checks
    if let Some(buf) = app.workspace.vfs.get_mut(main_bid) {
        buf.read_only = false;
        let mut carets = CaretSet::single(0);
        buf.replace_all_text(&orig_text, &mut carets);
    }

    // 3. Git Log body click transfers focus from Editor so Enter does NOT insert a newline in buffer.
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.refresh_git_state();
    app.panels.focus = FocusTarget::Editor;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_log = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let bottom_bounds = Rect::from_min_max(Pos2::new(30.0, 520.0), Pos2::new(1360.0, 880.0));
    let commit_row = find_text_rect_where(&f_log, "Initial commit", |r| {
        bottom_bounds.contains(r.center())
    })
    .expect("commit row in Git Log panel")
    .center();
    let _ = click_once(
        &ctx,
        &mut app,
        commit_row,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        app.panels.focus,
        FocusTarget::ToolWindow(ToolWindowId::GitLog),
        "clicking inside Git Log body must transfer focus from Editor"
    );
    let _ = assert_causes_and_settle(
        &ctx,
        &mut app,
        &["panels_and_popups.rs"],
        "Git Log body focus transition",
    );
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Enter,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().text(),
        orig_text,
        "pressing Enter after clicking Git Log body must NOT edit open Editor buffer"
    );

    // 4. Find panel body right-click transfers focus from Editor so Delete excludes match, not buffer.
    let fopts = crag_search::SearchOptions {
        query: "main".into(),
        ..Default::default()
    };
    app.panels.find_results.matches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(dir.path().to_path_buf()),
        Some(dir.path()),
        "",
        &fopts,
        &HashMap::new(),
        20,
        Some(crag_syntax::analyze_document),
    )
    .unwrap();
    app.panels.find_results.opts = fopts;
    app.panels.find_results.selected_idx = 0;
    app.panels.find_results.excluded.clear();
    app.panels.open_bottom_tw = Some(ToolWindowId::Find);
    app.panels.focus = FocusTarget::Editor;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_find = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let rerun_pos = find_text_rect_where(&f_find, "Re-run", |r| bottom_bounds.contains(r.center()))
        .expect("Re-run button in Find panel")
        .center();
    let _ = click_once(
        &ctx,
        &mut app,
        rerun_pos,
        egui::PointerButton::Secondary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        app.panels.focus,
        FocusTarget::ToolWindow(ToolWindowId::Find),
        "clicking inside Find body must transfer focus from Editor"
    );
    let _ = assert_causes_and_settle(
        &ctx,
        &mut app,
        &["panels_and_popups.rs"],
        "Find body focus transition",
    );
    let _ = send_key(
        &ctx,
        &mut app,
        Key::Delete,
        egui::Modifiers::NONE,
        1400.0,
        900.0,
    );
    assert_eq!(
        app.workspace.vfs.get(main_bid).unwrap().text(),
        orig_text,
        "pressing Delete after clicking Find body must NOT delete text in open Editor buffer"
    );
    assert!(
        app.panels.find_results.excluded.contains(&0),
        "pressing Delete after clicking Find body must toggle match exclusion"
    );
}

#[test]
fn modals_isolate_tool_window_shortcuts_and_background_text_edits() {
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    std::fs::write(&main_rs, "fn main() {\n    let modal_guard = 2;\n}\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.refresh_git_state();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let head_before = ws
        .commit_graph(&crag_vcs::LogFilter::default(), 5)
        .unwrap()
        .len();

    // 1. Issue #1a: Commit focused + can_commit() + Find in Files open -> Cmd/Ctrl+Enter MUST pin
    //    Find in Files results and MUST NOT trigger an unintended git commit.
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    app.panels.commit_pane.set_rel_checked("src/main.rs", true);
    app.panels.commit_pane.message = "must not commit behind modal".into();
    app.execute_action(&ctx, ActionId::FindInFiles);
    app.modals.find_in_files.opts.query = "modal_guard".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(app.modals.find_in_files.open);

    let mut r_pin = make_raw(1400.0, 900.0);
    r_pin.events = vec![
        egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
        egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
    ];
    let _ = run_frame(&ctx, &mut app, r_pin);
    assert!(
        !app.modals.find_in_files.open,
        "Cmd/Ctrl+Enter in Find in Files must pin & close Find in Files instead of being stolen by Commit"
    );
    assert_eq!(app.panels.open_bottom_tw, Some(ToolWindowId::Find));
    assert!(!app.panels.find_results.matches.is_empty());
    assert_eq!(
        ws.commit_graph(&crag_vcs::LogFilter::default(), 5)
            .unwrap()
            .len(),
        head_before,
        "Commit panel must NOT execute git commit when Find in Files modal is open"
    );

    // 2. Issue #2a: Commit message TextEdit holds egui focus -> opening non-TextEdit modals
    //    (Settings or blocking PendingClose) must surrender msg_id focus and block typing & Cmd/Ctrl+Enter.
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    let f_commit = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let msg_pos = find_text_rect_where(&f_commit, "must not commit behind modal", |r| {
        r.min.x < 340.0
    })
    .expect("commit message TextEdit")
    .center();
    let _ = click_once(
        &ctx,
        &mut app,
        msg_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    let mut r_ok = make_raw(1400.0, 900.0);
    r_ok.events.push(egui::Event::Text("!".into()));
    let _ = run_frame(&ctx, &mut app, r_ok);
    assert!(
        app.panels.commit_pane.message.contains('!'),
        "sanity check: commit message box should hold focus before opening modal, got {:?}",
        app.panels.commit_pane.message
    );
    let saved_msg = app.panels.commit_pane.message.clone();

    // Open non-TextEdit Settings modal while msg_id held focus: typing & Cmd/Ctrl+Enter must not leak.
    app.execute_action(&ctx, ActionId::Settings);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut r_leak = make_raw(1400.0, 900.0);
    r_leak.events = vec![
        egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
        egui::Event::Text("LEAK".into()),
        egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
    ];
    let _ = run_frame(&ctx, &mut app, r_leak);
    assert_eq!(
        app.panels.commit_pane.message, saved_msg,
        "typing behind Settings modal must NOT mutate Commit message box"
    );
    assert_eq!(
        ws.commit_graph(&crag_vcs::LogFilter::default(), 5)
            .unwrap()
            .len(),
        head_before,
        "Cmd/Ctrl+Enter behind Settings modal must NOT execute git commit"
    );
    app.modals.settings_dialog.open = false;

    // 3. Issue #1b: ProjectTree focused + Settings modal open -> Delete/typing must NOT stack
    //    ConfirmDelete modal or activate quick_filter behind Settings.
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    app.panels.project_tree.selected = vec![crag_core::canonicalize_loose(&main_rs)];
    app.execute_action(&ctx, ActionId::Settings);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut r_proj = make_raw(1400.0, 900.0);
    r_proj.events = vec![
        egui::Event::Key {
            key: Key::Delete,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::Text("abc".into()),
    ];
    let _ = run_frame(&ctx, &mut app, r_proj);
    assert!(
        app.panels.project_tree.file_op_modal.is_none(),
        "Delete behind Settings modal must NOT open stacked ProjectTree ConfirmDelete modal"
    );
    assert!(
        !app.panels.project_tree.quick_filter.is_active(),
        "typing behind Settings modal must NOT feed ProjectTree quick_filter"
    );
    app.modals.settings_dialog.open = false;

    // 4. Issue #2b: GitLog filter TextEdit holds focus + Settings modal open -> typing must not leak.
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::GitLog);
    let f_log = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let search_pos = find_text_rect_where(&f_log, "Message or hash", |r| r.min.y > 500.0)
        .expect("GitLog Search filter TextEdit")
        .center();
    let _ = click_once(
        &ctx,
        &mut app,
        search_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    let mut r_log_ok = make_raw(1400.0, 900.0);
    r_log_ok.events.push(egui::Event::Text("ok".into()));
    let _ = run_frame(&ctx, &mut app, r_log_ok);
    assert_eq!(
        app.panels.git_log_pane.filter.text, "ok",
        "precondition: GitLog Search filter TextEdit must actually hold focus before opening Settings"
    );
    app.execute_action(&ctx, ActionId::Settings);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut r_log_leak = make_raw(1400.0, 900.0);
    r_log_leak.events.push(egui::Event::Text("LEAK".into()));
    let _ = run_frame(&ctx, &mut app, r_log_leak);
    assert_eq!(
        app.panels.git_log_pane.filter.text, "ok",
        "typing behind Settings modal must NOT mutate GitLog filter TextEdit"
    );
    app.modals.settings_dialog.open = false;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 5. Issue #2c: EditorViewport in-file FindBar holds focus + Settings modal open -> typing must not leak.
    app.panels.focus = FocusTarget::Editor;
    app.execute_action(&ctx, ActionId::FindInFile);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut r_find_ok = make_raw(1400.0, 900.0);
    r_find_ok.events.push(egui::Event::Text("ok".into()));
    let _ = run_frame(&ctx, &mut app, r_find_ok);
    let find_query_before = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .map_or_default(|t| t.view.find_bar.opts.query.clone());
    assert_eq!(
        find_query_before, "ok",
        "precondition: EditorViewport FindBar query must hold focus before opening Settings"
    );
    app.execute_action(&ctx, ActionId::Settings);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut r_find_leak = make_raw(1400.0, 900.0);
    r_find_leak.events.push(egui::Event::Text("LEAK".into()));
    let _ = run_frame(&ctx, &mut app, r_find_leak);
    let find_query = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .map_or_default(|t| t.view.find_bar.opts.query.clone());
    assert_eq!(
        find_query, "ok",
        "typing behind Settings modal must NOT mutate EditorViewport FindBar query"
    );
}

#[test]
fn round17_modal_layer_tab_isolation_header_guards_and_unified_click() {
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    std::fs::write(&main_rs, "fn main() {\n    println!(\"v2\");\n}\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    app.refresh_git_state();
    app.panels.commit_pane.set_rel_checked("src/main.rs", true);
    app.panels.commit_pane.message = "should not commit".into();
    assert!(app.panels.commit_pane.can_commit());
    let head_before = ws
        .commit_graph(&crag_vcs::LogFilter::default(), 5)
        .unwrap()
        .len();

    // 1. Focus a background Commit pane button via Tab from the Commit message box, then open
    //    Settings modal. Frame 1 must immediately drop background focus, Frame 2+ must register
    //    `top_modal_layer` so Tab stays inside the modal, and Enter/Space must NEVER activate
    //    background Commit/Amend controls.
    let f0 = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let msg_pos = find_text_rect_where(&f0, "should not commit", |r| r.max.x < 450.0)
        .expect("Commit message box")
        .center();
    let _ = click_once(
        &ctx,
        &mut app,
        msg_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    let msg_focus_id = ctx
        .memory(egui::Memory::focused)
        .expect("Commit message box should hold focus");
    // Tab once from the Commit message box -> moves focus directly to the "Commit" button.
    let mut tab_raw = make_raw(1400.0, 900.0);
    tab_raw.events.push(egui::Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, tab_raw);
    let commit_btn_id = ctx
        .memory(egui::Memory::focused)
        .expect("Tab from Commit message box should move focus to the Commit button");
    assert_ne!(commit_btn_id, msg_focus_id);

    // Open Settings and immediately send Enter + Space on Frame 1 (before top_modal_layer existed).
    app.execute_action(&ctx, ActionId::Settings);
    let mut r_f1 = make_raw(1400.0, 900.0);
    r_f1.events = vec![
        egui::Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    let _ = run_frame(&ctx, &mut app, r_f1);
    assert_eq!(
        ws.commit_graph(&crag_vcs::LogFilter::default(), 5)
            .unwrap()
            .len(),
        head_before,
        "Enter/Space on modal Frame 1 must NOT trigger background Commit button"
    );
    let modal_layer = ctx
        .memory(egui::Memory::top_modal_layer)
        .expect("open Settings modal must register egui top_modal_layer via paint_modal_scrim");
    assert_eq!(modal_layer.order, egui::Order::Middle);

    // Press Tab repeatedly while Settings is open; focus must never escape to the background
    // Commit button or land on the non-focusable scrim Area move widget, and Enter/Space must not commit.
    let scrim_move_id = egui::Id::unique(("textcrag_scrim", "settings_dialog")).with("move");
    for _ in 0..8 {
        let mut r_tab = make_raw(1400.0, 900.0);
        r_tab.events.push(egui::Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = run_frame(&ctx, &mut app, r_tab);
        let focused = ctx.memory(egui::Memory::focused);
        assert!(
            focused.is_some(),
            "Tab inside open Settings modal must focus an interactive modal control"
        );
        assert_ne!(
            focused,
            Some(scrim_move_id),
            "Tab inside open modal must never land on the non-focusable scrim Area move widget"
        );
        assert_ne!(
            focused,
            Some(commit_btn_id),
            "Tab inside open modal must never escape to background Commit button"
        );
    }
    let mut r_act = make_raw(1400.0, 900.0);
    r_act.events.push(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_act);
    assert_eq!(
        ws.commit_graph(&crag_vcs::LogFilter::default(), 5)
            .unwrap()
            .len(),
        head_before
    );

    // Dismiss Settings via Escape and verify top_modal_layer + focus clear immediately on close.
    let mut r_esc = make_raw(1400.0, 900.0);
    r_esc.events.push(egui::Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_esc);
    assert!(!app.modals.settings_dialog.open);
    assert!(
        ctx.memory(egui::Memory::top_modal_layer).is_none(),
        "closing Settings must immediately clear top_modal_layer for the very next frame"
    );
    assert!(
        !ctx.egui_wants_keyboard_input(),
        "closing Settings must not leave stale widget focus"
    );

    // Non-vacuous proof: closing Settings schedules a cleanup repaint so the closed scrim area
    // leaves hit-testing immediately; then Tab -> Commit button + Enter genuinely executes git commit.
    assert!(
        ctx.has_requested_repaint(),
        "closing Settings must request a repaint to clear the closed modal/scrim layers"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = click_once(
        &ctx,
        &mut app,
        msg_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    let mut r_tab_commit = make_raw(1400.0, 900.0);
    r_tab_commit.events.push(egui::Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_tab_commit);
    assert_eq!(ctx.memory(egui::Memory::focused), Some(commit_btn_id));
    let mut r_do_commit = make_raw(1400.0, 900.0);
    r_do_commit.events.push(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_do_commit);
    assert_eq!(
        ws.commit_graph(&crag_vcs::LogFilter::default(), 5)
            .unwrap()
            .len(),
        head_before + 1,
        "non-vacuous proof: Tab -> Commit button + Enter must genuinely execute git commit when no modal is open"
    );

    // 2. Tool-window header buttons behind an open modal must be ignored even on Frame 1.
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_proj = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let pal = ThemePalette::for_theme(app.cfg.theme, app.cfg.ui_font_size);
    let proj_hdr = find_text_rect_where(&f_proj, "Project", |r| r.min.y < 100.0 && r.max.x < 350.0)
        .expect("Project tool-window header title");
    let proj_hdr_rect = Rect::from_min_max(
        Pos2::new(pal.m.stripe_w, proj_hdr.center().y - pal.m.header_h * 0.5),
        Pos2::new(
            pal.m.stripe_w + app.panels.left_panel_width,
            proj_hdr.center().y + pal.m.header_h * 0.5,
        ),
    );
    let hdr_layout =
        crate::widgets::tool_window::compute_tool_header_layout(proj_hdr_rect, true, false, &pal);
    let hide_icon_pos = hdr_layout.hide_r.center();
    app.execute_action(&ctx, ActionId::Settings);
    let _ = click_once(
        &ctx,
        &mut app,
        hide_icon_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        app.panels.open_left_tw,
        Some(ToolWindowId::Project),
        "clicking Project header Hide button on modal Frame 1 must NOT hide tool window"
    );
    app.modals.settings_dialog.open = false;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = click_once(
        &ctx,
        &mut app,
        hide_icon_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        app.panels.open_left_tw, None,
        "precondition: clicking the exact same Hide button with no modal open must hide Project"
    );

    // 3. Issue #2: Unified Diff scroll area must NOT steal FocusTarget::Editor when occluded by
    //    an open foreground modal/scrim, and MUST focus Editor once the modal closes.
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("r17_unified_test".into()),
        tab_title: "Diff: main.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "fn main() {\n    println!(\"v1\");\n}\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "main.rs".into(),
            text: "fn main() {\n    println!(\"v2\");\n}\n",
            editable: true,
        },
        target_right_path: Some(main_rs.clone()),
    });
    app.diff_merge.diff_tabs.get_mut(&did).unwrap().unified_mode = true;
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    let f_uni = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let uni_pos = find_text_rect_where(&f_uni, "v2", |r| r.min.x > 300.0 && r.min.y > 100.0)
        .expect("Unified diff code line")
        .center();

    app.execute_action(&ctx, ActionId::Settings);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = click_once(
        &ctx,
        &mut app,
        uni_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        app.panels.focus,
        FocusTarget::ToolWindow(ToolWindowId::Commit),
        "clicking occluded Unified diff scroll area behind Settings modal must NOT steal focus"
    );

    // Close Settings and confirm clicking the same Unified diff point DOES focus Editor.
    app.modals.settings_dialog.open = false;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = click_once(
        &ctx,
        &mut app,
        uni_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        app.panels.focus,
        FocusTarget::Editor,
        "precondition: clicking unoccluded Unified diff scroll area must focus Editor"
    );
}

#[test]
fn round17_find_bar_log_filter_focus_blocks_commit_ctrl_enter_and_one_shot_modals() {
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    std::fs::write(&main_rs, "fn main() {\n    println!(\"edited\");\n}\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.refresh_git_state();
    app.panels.commit_pane.set_rel_checked("src/main.rs", true);
    app.panels.commit_pane.message = "accidental commit".into();
    assert!(app.panels.commit_pane.can_commit());
    let head_before = ws
        .commit_graph(&crag_vcs::LogFilter::default(), 5)
        .unwrap()
        .len();
    let commit_mods = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };

    // 1. Issue #3a: Clicking FindBar TextEdit while Commit is focused transfers focus to Editor
    //    AND prevents Cmd/Ctrl+Enter from committing (both via focus transfer and via
    //    `!wants_keyboard_input()` guard).
    app.execute_action(&ctx, ActionId::FindInFile);
    app.with_active_editor(|_, tab, _, _| {
        tab.view.find_bar.opts.query = "find_target_tok".into();
        tab.view.find_bar.request_focus_query = false;
    });
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_fb = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let fb_pos = find_text_rect_where(&f_fb, "find_target_tok", |r| r.min.x > 300.0)
        .expect("FindBar query input")
        .center();
    let _ = click_once(
        &ctx,
        &mut app,
        fb_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        app.panels.focus,
        FocusTarget::Editor,
        "clicking FindBar query input must transfer focus from Commit to Editor"
    );
    assert!(ctx.egui_wants_keyboard_input());
    // Also force FocusTarget::ToolWindow(Commit) while FindBar still holds egui keyboard focus
    // to prove the belt-and-suspenders guard in CommitPane blocks Cmd/Ctrl+Enter.
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    let mut r_ce = make_raw(1400.0, 900.0);
    r_ce.events = vec![
        egui::Event::ModifiersChanged(commit_mods),
        egui::Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: commit_mods,
        },
    ];
    let _ = run_frame(&ctx, &mut app, r_ce);
    assert_eq!(
        ws.commit_graph(&crag_vcs::LogFilter::default(), 5)
            .unwrap()
            .len(),
        head_before,
        "Cmd/Ctrl+Enter while FindBar TextEdit holds focus must NOT execute git commit"
    );
    // Close FindBar.
    app.with_active_editor(|_, tab, _, _| tab.view.find_bar.open = false);

    // 2. Issue #3b: Clicking LiveLogFilter TextEdit while Commit is focused transfers focus to
    //    Editor and prevents Cmd/Ctrl+Enter from committing.
    app.with_active_editor(|buf, _, _, _| buf.is_large_file = true);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    let f_lf = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let lf_pos = find_text_rect_where(&f_lf, "Filter lines", |r| r.min.x > 300.0)
        .expect("LiveLogFilter input")
        .center();
    let _ = click_once(
        &ctx,
        &mut app,
        lf_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        app.panels.focus,
        FocusTarget::Editor,
        "clicking LiveLogFilter input must transfer focus from Commit to Editor"
    );
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    let mut r_ce2 = make_raw(1400.0, 900.0);
    r_ce2.events = vec![
        egui::Event::ModifiersChanged(commit_mods),
        egui::Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: commit_mods,
        },
    ];
    let _ = run_frame(&ctx, &mut app, r_ce2);
    assert_eq!(
        ws.commit_graph(&crag_vcs::LogFilter::default(), 5)
            .unwrap()
            .len(),
        head_before,
        "Cmd/Ctrl+Enter while LiveLogFilter holds focus must NOT execute git commit"
    );
    app.with_active_editor(|buf, _, _, _| buf.is_large_file = false);

    // 3. Issue #4a: ProjectTree NewFile modal focuses input ONCE (allowing Tab to Cancel, and
    //    Enter on focused Cancel cancels instead of creating), confirming via Enter does NOT
    //    leak a newline into the Editor on the same frame, and leaves zero dead focus on Frame N+1.
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    app.panels.project_tree.file_op_modal =
        Some(crate::tool_windows::project_tree::FileOpModal::NewFile {
            parent_dir: dir.path().to_path_buf(),
            name: "cancelled.rs".into(),
        });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let edit_id = ctx
        .memory(egui::Memory::focused)
        .expect("NewFile modal should focus its TextEdit on Frame 1");
    let mut r_tab = make_raw(1400.0, 900.0);
    r_tab.events.push(egui::Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_tab);
    assert_ne!(
        ctx.memory(egui::Memory::focused),
        Some(edit_id),
        "Tab inside ProjectTree NewFile modal must move focus off TextEdit (not yanked back)"
    );
    // Tab until Cancel is focused (first button in right-to-left footer is Cancel -> 1 Tab from TextEdit).
    let mut r_enter_cancel = make_raw(1400.0, 900.0);
    r_enter_cancel.events.push(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_enter_cancel);
    assert!(
        app.panels.project_tree.file_op_modal.is_none(),
        "Enter on focused Cancel button must close NewFile modal"
    );
    assert!(
        !dir.path().join("cancelled.rs").exists(),
        "Enter on focused Cancel button must cancel instead of creating cancelled.rs"
    );

    // Now confirm NewFile via Enter: newly opened file must NOT receive a same-frame stray '\n'
    // and Frame N+1 must have no dead TextEdit focus or stale top_modal_layer.
    app.panels.project_tree.file_op_modal =
        Some(crate::tool_windows::project_tree::FileOpModal::NewFile {
            parent_dir: dir.path().to_path_buf(),
            name: "created.rs".into(),
        });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut r_confirm = make_raw(1400.0, 900.0);
    r_confirm.events.push(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_confirm);
    assert!(dir.path().join("created.rs").exists());
    assert!(app.panels.project_tree.file_op_modal.is_none());
    let created_text = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert_eq!(
        created_text, "",
        "closing ProjectTree NewFile modal via Enter must NOT leak '\\n' into central Editor on the same frame"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        !ctx.egui_wants_keyboard_input(),
        "Frame N+1 after ProjectTree modal close must have zero dead TextEdit focus"
    );
    assert!(ctx.memory(egui::Memory::top_modal_layer).is_none());

    // 4. Issue #4b: GitLog ref modal focuses input ONCE (Tab escapes TextEdit) and clears focus on close.
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.panels.git_log_pane.modal_new_branch_oid = Some("abcdef1234567".into());
    app.panels.git_log_pane.modal_input = "topic".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let ref_edit_id = ctx
        .memory(egui::Memory::focused)
        .expect("GitLog New Branch modal should focus its TextEdit on Frame 1");
    let mut r_tab2 = make_raw(1400.0, 900.0);
    r_tab2.events.push(egui::Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_tab2);
    assert_ne!(
        ctx.memory(egui::Memory::focused),
        Some(ref_edit_id),
        "Tab inside GitLog ref modal must move focus off TextEdit"
    );
    let mut r_esc2 = make_raw(1400.0, 900.0);
    r_esc2.events.push(egui::Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_esc2);
    assert!(app.panels.git_log_pane.modal_new_branch_oid.is_none());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        !ctx.egui_wants_keyboard_input(),
        "Frame N+1 after GitLog ref modal close must have zero dead TextEdit focus"
    );

    // 5. Issue #4c: BranchesPopup `creating_new` focuses new-branch input ONCE so clicking back
    //    into "Filter branches..." actually retains focus and Enter there does NOT create a branch.
    app.modals.branches_popup.open = true;
    app.modals.branches_popup.creating_new = true;
    app.modals.branches_popup.new_branch_name = "feat/not-yet".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_br = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let new_br_id = ctx
        .memory(egui::Memory::focused)
        .expect("BranchesPopup creating_new should focus new branch input on Frame 1");
    let filter_pos = find_text_rect_where(&f_br, "Filter branches...", |_| true)
        .expect("BranchesPopup filter box")
        .center();
    let _ = click_once(
        &ctx,
        &mut app,
        filter_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_ne!(
        ctx.memory(egui::Memory::focused),
        Some(new_br_id),
        "clicking Filter branches... while creating_new must NOT have focus yanked back"
    );
    let mut r_br_txt = make_raw(1400.0, 900.0);
    r_br_txt.events = vec![
        egui::Event::Text("main".into()),
        egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    let _ = run_frame(&ctx, &mut app, r_br_txt);
    assert_eq!(app.modals.branches_popup.query, "main");
    assert!(
        app.modals.branches_popup.open && app.modals.branches_popup.creating_new,
        "pressing Enter inside Filter branches... must NOT submit new branch creation"
    );
}
