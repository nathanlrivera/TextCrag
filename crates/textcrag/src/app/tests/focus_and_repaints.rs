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
    r.modifiers = modifiers;
    r.events = vec![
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
    let follow = ctx.run(make_raw(1400.0, 900.0), |c| {
        causes = c
            .repaint_causes()
            .into_iter()
            .map(|cause| format!("{cause:?}"))
            .collect();
        app.render_frame(c);
    });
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
        let out = ctx.run(make_raw(1400.0, 900.0), |c| {
            frame_causes = c
                .repaint_causes()
                .into_iter()
                .map(|cause| format!("{cause:?}"))
                .collect();
            app.render_frame(c);
        });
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
    r_commit.modifiers = egui::Modifiers::COMMAND;
    r_commit.events = vec![egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }];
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
    r_pin.modifiers = egui::Modifiers::COMMAND;
    r_pin.events = vec![egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }];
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
    r_leak.modifiers = egui::Modifiers::COMMAND;
    r_leak.events = vec![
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
    app.execute_action(&ctx, ActionId::Settings);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut r_log_leak = make_raw(1400.0, 900.0);
    r_log_leak.events.push(egui::Event::Text("LEAK".into()));
    let _ = run_frame(&ctx, &mut app, r_log_leak);
    assert!(
        app.panels.git_log_pane.filter.text.is_empty(),
        "typing behind Settings modal must NOT mutate GitLog filter TextEdit, got {:?}",
        app.panels.git_log_pane.filter.text
    );
    app.modals.settings_dialog.open = false;

    // 5. Issue #2c: EditorViewport in-file FindBar holds focus + Settings modal open -> typing must not leak.
    app.panels.focus = FocusTarget::Editor;
    app.execute_action(&ctx, ActionId::FindInFile);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let mut r_find_ok = make_raw(1400.0, 900.0);
    r_find_ok.events.push(egui::Event::Text("ok".into()));
    let _ = run_frame(&ctx, &mut app, r_find_ok);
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
    assert!(
        !find_query.contains("LEAK"),
        "typing behind Settings modal must NOT mutate EditorViewport FindBar query, got {find_query:?}"
    );
}
