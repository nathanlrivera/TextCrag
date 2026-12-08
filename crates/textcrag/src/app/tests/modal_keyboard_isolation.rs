use super::harness::*;
use crate::app::*;
use crate::popups::search_all::SearchAllTab;
use crate::theme::ThemePalette;
use crate::tool_windows::project_tree::FileOpModal;
use crate::widgets::stripe::ToolWindowId;
use crag_core::{ActionId, TextBuffer};
use egui::{Key, Modifiers, Pos2};

fn send_key(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    key: Key,
    modifiers: Modifiers,
) -> egui::FullOutput {
    let mut r = make_raw(1400.0, 900.0);
    r.modifiers = modifiers;
    r.events.push(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    });
    run_frame(ctx, app, r)
}

fn click_primary(ctx: &egui::Context, app: &mut TextCragApp, pos: Pos2) -> egui::FullOutput {
    let mut r = make_raw(1400.0, 900.0);
    r.events = vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ];
    run_frame(ctx, app, r)
}

fn click_secondary(ctx: &egui::Context, app: &mut TextCragApp, pos: Pos2) -> egui::FullOutput {
    let mut r = make_raw(1400.0, 900.0);
    r.events = vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ];
    run_frame(ctx, app, r)
}

fn send_text(ctx: &egui::Context, app: &mut TextCragApp, txt: &str) -> egui::FullOutput {
    let mut r = make_raw(1400.0, 900.0);
    r.events.push(egui::Event::Text(txt.to_string()));
    run_frame(ctx, app, r)
}

#[test]
fn project_tree_file_op_modal_header_close_enter_does_not_mutate_disk_and_error_refocuses() {
    let (dir, main_rs, _lib_rs, _ws) = make_git_project();
    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. ConfirmDelete: Tab must never land on the scrim, pressing Enter on Window frame focus
    //    must not delete, and pressing Enter on the focused header `×` close button must dismiss
    //    without deleting the file from disk.
    app.panels.project_tree.file_op_modal = Some(FileOpModal::ConfirmDelete {
        target: main_rs.clone(),
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let scrim_move_id = egui::Id::new(("textcrag_scrim", "Delete File")).with("move");
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::NONE);
    let focused_first = ctx.memory(egui::Memory::focused);
    assert!(focused_first.is_some());
    assert_ne!(
        focused_first,
        Some(scrim_move_id),
        "Tab inside ConfirmDelete must never land on the non-focusable scrim"
    );
    // Pressing Enter while the Window frame itself has focus must NOT delete or dismiss.
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(
        app.panels.project_tree.file_op_modal.is_some(),
        "Enter on focused ConfirmDelete Window frame must NOT dismiss or confirm"
    );
    assert!(
        main_rs.exists(),
        "Enter on focused ConfirmDelete Window frame must NEVER delete file from disk"
    );
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::NONE);
    let focused_x = ctx.memory(egui::Memory::focused);
    assert!(focused_x.is_some());
    assert_ne!(focused_x, Some(scrim_move_id));
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(
        app.panels.project_tree.file_op_modal.is_none(),
        "Enter on focused header close button must dismiss ConfirmDelete"
    );
    assert!(
        main_rs.exists(),
        "Enter on focused header close button in ConfirmDelete must NEVER delete file from disk"
    );

    // 2. NewFile: Shift+Tab from TextEdit focuses header `×`; Enter must dismiss without creating.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    app.panels.project_tree.file_op_modal = Some(FileOpModal::NewFile {
        parent_dir: dir.path().to_path_buf(),
        name: "must_not_create.rs".into(),
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let edit_id = ctx
        .memory(egui::Memory::focused)
        .expect("NewFile modal must focus TextEdit on open");
    // Shift+Tab queues `FocusDirection::Previous` into `id_next_frame`; settle one frame so
    // `Memory::focused()` reflects the newly promoted header `×` button before asserting.
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::SHIFT);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let focused_after_shift_tab = ctx.memory(egui::Memory::focused);
    assert!(focused_after_shift_tab.is_some());
    assert_ne!(
        focused_after_shift_tab,
        Some(edit_id),
        "Shift+Tab from NewFile TextEdit must move focus to header close button"
    );
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(app.panels.project_tree.file_op_modal.is_none());
    assert!(
        !dir.path().join("must_not_create.rs").exists(),
        "Enter on focused header close button in NewFile must NEVER create file on disk"
    );

    // 3. Validation error on Enter IMMEDIATELY restores focus to TextEdit on the same frame
    //    (zero 1-frame lag) while keeping Tab working.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    app.panels.project_tree.file_op_modal = Some(FileOpModal::NewFile {
        parent_dir: dir.path().to_path_buf(),
        name: "src/main.rs".into(),
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let err_edit_id = ctx
        .memory(egui::Memory::focused)
        .expect("NewFile TextEdit should hold focus");
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(
        app.panels.project_tree.file_op_modal.is_some()
            && app.panels.project_tree.file_op_error.is_some(),
        "precondition: creating existing path must stay open with validation error"
    );
    // Immediately send text on the VERY NEXT frame (no intermediate settle frame).
    let _ = send_text(&ctx, &mut app, "_2");
    assert!(
        matches!(
            &app.panels.project_tree.file_op_modal,
            Some(FileOpModal::NewFile { name, .. }) if name.contains("_2")
        ),
        "validation error on Enter must restore TextEdit focus immediately with zero 1-frame lag"
    );
    assert_eq!(
        ctx.memory(egui::Memory::focused),
        Some(err_edit_id),
        "NewFile TextEdit should remain focused after immediate post-error typing"
    );
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::NONE);
    assert_ne!(
        ctx.memory(egui::Memory::focused),
        Some(err_edit_id),
        "Tab must still move focus off TextEdit after validation-error refocus"
    );
}

#[test]
fn modal_frame1_blocks_left_stripe_and_findbar_and_orphaned_modals_never_deadlock() {
    let (dir, main_rs, _lib_rs, _ws) = make_git_project();
    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_base = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let pal = ThemePalette::for_theme(app.cfg.theme, app.cfg.ui_font_size);

    // Locate the top left_stripe "Project" button (first stripe icon below the top bar).
    let proj_hdr = find_text_rect_where(&f_base, "Project", |r| r.min.y < 120.0 && r.max.x < 350.0)
        .expect("Project header title");
    let project_stripe_pos = Pos2::new(pal.m.stripe_w * 0.5, proj_hdr.min.y + 18.0);

    // 1. Frame-1 click on left_stripe while ProjectTree modal opens must NOT hide Project panel.
    app.execute_action(&ctx, ActionId::NewDirectory);
    assert!(app.panels.project_tree.file_op_modal.is_some());
    let _ = click_primary(&ctx, &mut app, project_stripe_pos);
    assert_eq!(
        app.panels.open_left_tw,
        Some(ToolWindowId::Project),
        "Frame-1 click on left_stripe while modal opens must NOT hide the modal's owning panel"
    );
    // Dismiss modal, settle repaint, and prove clicking the exact same stripe button hides Project.
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(!app.any_modal_open());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = click_primary(&ctx, &mut app, project_stripe_pos);
    assert_eq!(
        app.panels.open_left_tw, None,
        "precondition: clicking the exact same Project stripe button with no modal open must hide Project"
    );

    // 2. Structural anti-deadlock: even if open_left_tw / open_bottom_tw is None while a
    //    ProjectTree or GitLog modal is set, render_all_popups renders it and Escape closes it.
    app.panels.open_left_tw = None;
    app.panels.project_tree.file_op_modal = Some(FileOpModal::NewDir {
        parent_dir: dir.path().to_path_buf(),
        name: "orphan_dir".into(),
    });
    assert!(app.any_modal_open());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_orph_proj = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        find_text_rect_where(&f_orph_proj, "New Directory", |_| true).is_some(),
        "orphaned ProjectTree modal must still render visibly when Project panel is hidden"
    );
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(!app.any_modal_open());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    app.panels.open_bottom_tw = None;
    app.panels.git_log_pane.modal_new_branch_oid = Some("abcdef1234567".into());
    assert!(app.any_modal_open());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_orph_git = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        find_text_rect_where(&f_orph_git, "Create New Branch", |_| true).is_some(),
        "orphaned GitLog ref modal must still render visibly when GitLog panel is hidden"
    );
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(!app.any_modal_open());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 3. Frame-1 click on FindBar "Replace All" behind newly opened Settings must NOT mutate buffer.
    app.panels.focus = FocusTarget::Editor;
    app.execute_action(&ctx, ActionId::ReplaceInFile);
    app.with_active_editor(|_, tab, _, _| {
        tab.view.find_bar.opts.query = "main".into();
        tab.view.find_bar.replacement = "REPLACED_TOK".into();
        tab.view.find_bar.request_focus_query = false;
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_rep = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let rep_all_pos = find_text_rect_where(&f_rep, "Replace All", |r| r.min.x > 200.0)
        .expect("FindBar Replace All button")
        .center();
    app.execute_action(&ctx, ActionId::Settings);
    let _ = click_primary(&ctx, &mut app, rep_all_pos);
    let text_behind_modal = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert!(
        !text_behind_modal.contains("REPLACED_TOK"),
        "Frame-1 click on FindBar Replace All while Settings opens must NOT mutate buffer"
    );
    // Close Settings, settle repaint, and prove clicking the exact same Replace All mutates buffer.
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = click_primary(&ctx, &mut app, rep_all_pos);
    let text_after_close = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert!(
        text_after_close.contains("REPLACED_TOK"),
        "precondition: clicking exact same Replace All with no modal open must replace buffer text"
    );
}

#[test]
fn branches_stash_search_all_find_in_files_and_git_log_keyboard_safety() {
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let initial_branch = ws.current_branch();
    ws.create_branch("feature/other", None, false).unwrap();
    // Make working tree dirty so Stash would actually create a stash if triggered!
    std::fs::write(&main_rs, "fn main() {\n    let dirty_for_stash = 1;\n}\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&lib_rs, Some(0), Some(0));
    app.refresh_git_state();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. BranchesPopup (creating_new): Shift+Tab to header `×` + Enter must close without creating.
    app.modals.branches_popup.open = true;
    app.modals.branches_popup.branches = ws.list_branches().unwrap();
    app.modals.branches_popup.creating_new = true;
    app.modals.branches_popup.new_branch_name = "feat/unintended".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_br = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    // Shift+Tab twice from new-branch TextEdit: first lands on Filter branches, second lands on `×`.
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::SHIFT);
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::SHIFT);
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(!app.modals.branches_popup.open);
    assert!(
        !ws.list_branches()
            .unwrap()
            .iter()
            .any(|b| b.name == "feat/unintended"),
        "Enter on focused header close button in BranchesPopup creating_new must NOT create branch"
    );

    // 1b. BranchesPopup (creating_new): pressing Enter TWICE after clicking Filter branches must NOT create.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    app.modals.branches_popup.open = true;
    app.modals.branches_popup.creating_new = true;
    app.modals.branches_popup.new_branch_name = "feat/double-enter".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let filter_pos = find_text_rect_where(&f_br, "Filter branches...", |_| true)
        .expect("Filter branches box")
        .center();
    let _ = click_primary(&ctx, &mut app, filter_pos);
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(
        app.modals.branches_popup.open,
        "pressing Enter twice in Filter branches while creating_new must NOT create a branch"
    );
    assert!(!ws
        .list_branches()
        .unwrap()
        .iter()
        .any(|b| b.name == "feat/double-enter"));
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(!app.modals.branches_popup.open);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1c. BranchesPopup (!creating_new): Shift+Tab from Filter box to `×` + Enter must NOT checkout.
    app.modals.branches_popup.open = true;
    app.modals.branches_popup.creating_new = false;
    app.modals.branches_popup.selected_idx = 1; // "feature/other"
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let br_filter_id = ctx
        .memory(egui::Memory::focused)
        .expect("BranchesPopup must focus filter box on open");
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::SHIFT);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_ne!(ctx.memory(egui::Memory::focused), Some(br_filter_id));
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(!app.modals.branches_popup.open);
    assert_eq!(
        ws.current_branch(),
        initial_branch,
        "Enter on focused header close button in BranchesPopup must NOT checkout selected branch"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 2. StashDialog: Tab from message TextEdit to Cancel + Enter must NOT run git stash push.
    app.modals.stash_dialog.open = true;
    app.modals.stash_dialog.unstash_mode = false;
    app.modals.stash_dialog.message = "must not stash".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let stash_edit_id = ctx
        .memory(egui::Memory::focused)
        .expect("StashDialog must focus message TextEdit on open");
    // Right-to-left footer: Create Stash is first focus stop after TextEdit, Cancel is second.
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::NONE);
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::NONE);
    assert_ne!(ctx.memory(egui::Memory::focused), Some(stash_edit_id));
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(
        !app.modals.stash_dialog.open,
        "Enter on focused Cancel button in StashDialog must close dialog"
    );
    assert!(
        ws.stash_list().unwrap().is_empty(),
        "Enter on focused Cancel button in StashDialog must NEVER execute git stash push"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 3. SearchAll: pressing Tab cycles tabs while keeping focus locked on the search TextEdit.
    app.execute_action(&ctx, ActionId::SearchAll);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let sa_edit_id = ctx
        .memory(egui::Memory::focused)
        .expect("SearchAll must focus search TextEdit on open");
    assert_eq!(app.modals.search_all.tab, SearchAllTab::All);
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::NONE);
    assert_eq!(app.modals.search_all.tab, SearchAllTab::Files);
    assert_eq!(
        ctx.memory(egui::Memory::focused),
        Some(sa_edit_id),
        "Tab in SearchAll must switch tabs without dropping focus to the Close button"
    );
    let mut r_txt = make_raw(1400.0, 900.0);
    r_txt.events.push(egui::Event::Text("main".into()));
    let _ = run_frame(&ctx, &mut app, r_txt);
    assert_eq!(app.modals.search_all.query, "main");
    assert!(app.modals.search_all.open);
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(!app.modals.search_all.open);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 4. FindInFilesDialog: Tab to "Cc" toggle + Enter toggles case_sensitive without opening match
    //    or closing dialog; Tab to "Close" + Enter closes without opening selected match.
    let active_before = app.active_buffer_id();
    app.execute_action(&ctx, ActionId::FindInFiles);
    app.modals.find_in_files.opts.query = "dirty_for_stash".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        !app.modals.find_in_files.matches.is_empty(),
        "precondition: Find in Files must have matches in main.rs"
    );
    // Tab once from Find query input -> lands on "Cc" toggle button.
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::NONE);
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(
        app.modals.find_in_files.opts.case_sensitive,
        "precondition: Enter on focused Cc button must toggle Match Case"
    );
    assert!(
        app.modals.find_in_files.open,
        "Enter on focused Cc button in FindInFiles must NOT open match or close dialog"
    );
    assert_eq!(
        app.active_buffer_id(),
        active_before,
        "Enter on focused Cc button in FindInFiles must NOT switch active editor tab"
    );
    // Focus Close button via Tab (past W, .*, AB, Context ComboBox -> 5 Tabs from Cc) and press Enter.
    for _ in 0..5 {
        let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::NONE);
    }
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(
        !app.modals.find_in_files.open,
        "Enter on focused Close button in FindInFiles must close dialog"
    );
    assert_eq!(
        app.active_buffer_id(),
        active_before,
        "Enter on focused Close button in FindInFiles must NOT open selected match"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 5. GitLog ref modal: Shift+Tab to header `×` + Enter must close without creating branch.
    let head_oid = ws
        .commit_graph(&crag_vcs::LogFilter::default(), 1)
        .unwrap()
        .pop()
        .expect("HEAD commit")
        .oid;
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.panels.git_log_pane.modal_new_branch_oid = Some(head_oid);
    app.panels.git_log_pane.modal_input = "gitlog_unintended".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let gl_edit_id = ctx
        .memory(egui::Memory::focused)
        .expect("GitLog ref modal must focus input on open");
    let _ = send_key(&ctx, &mut app, Key::Tab, Modifiers::SHIFT);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_ne!(ctx.memory(egui::Memory::focused), Some(gl_edit_id));
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(app.panels.git_log_pane.modal_new_branch_oid.is_none());
    assert!(
        !ws.list_branches()
            .unwrap()
            .iter()
            .any(|b| b.name == "gitlog_unintended"),
        "Enter on focused header close button in GitLog ref modal must NOT create branch"
    );
}

#[test]
fn background_context_menu_and_combobox_close_when_modal_opens_without_resurrecting() {
    let (dir, main_rs, _lib_rs, _ws) = make_git_project();
    std::fs::write(&main_rs, "fn main() {\n    let modified_ctx = 1;\n}\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.refresh_git_state();
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_commit = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. Open background Commit file context menu and verify "Revert File" is visibly rendered.
    let main_row =
        find_text_rect_where(&f_commit, "main.rs", |r| r.max.x < 400.0 && r.min.y > 80.0)
            .expect("main.rs row in Commit panel");
    let _ = click_secondary(&ctx, &mut app, main_row.center());
    let f_menu = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let revert_rect = find_text_rect_where(&f_menu, "Revert File", |_| true)
        .expect("precondition: Commit context menu should render Revert File");

    // 2. Opening Settings must immediately close the background context menu instead of leaving
    //    it interactive above the modal, and clicking its old position must NOT trigger rollback.
    app.execute_action(&ctx, ActionId::Settings);
    let f_modal1 = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        find_text_rect_where(&f_modal1, "Revert File", |_| true).is_none(),
        "opening Settings must immediately close background Commit context menu on Frame 1"
    );
    let f_modal2 = click_primary(&ctx, &mut app, revert_rect.center());
    assert!(
        find_text_rect_where(&f_modal2, "Revert File", |_| true).is_none(),
        "background Commit context menu must stay closed behind open Settings"
    );
    assert!(
        app.modals.pending_git_confirm.is_none(),
        "clicking old position of closed background context menu must NOT trigger Revert File"
    );
    // Closing Settings must NOT resurrect the stale background context menu.
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(!app.modals.settings_dialog.open);
    let f_after = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        find_text_rect_where(&f_after, "Revert File", |_| true).is_none(),
        "closing Settings must NOT resurrect stale background context menu"
    );

    // 3. Background GitLog Branch ComboBox must close when Settings opens (not stay pinned above
    //    Settings) so the very first Escape closes Settings cleanly.
    app.panels.open_left_tw = None;
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::GitLog);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_git = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let branch_lbl =
        find_text_rect_where(&f_git, "Branch:", |r| r.min.y > 400.0).expect("GitLog Branch: label");
    let combo_btn = find_text_rect_where(&f_git, "All", |r| {
        r.min.x > branch_lbl.max.x && (r.center().y - branch_lbl.center().y).abs() < 20.0
    })
    .expect("GitLog Branch ComboBox button");
    let _ = click_primary(&ctx, &mut app, combo_btn.center());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        ctx.memory(egui::Memory::any_popup_open),
        "precondition: GitLog Branch ComboBox popup must be open"
    );

    app.execute_action(&ctx, ActionId::Settings);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        !ctx.memory(egui::Memory::any_popup_open),
        "opening Settings must close stale background GitLog Branch ComboBox popup"
    );
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(
        !app.modals.settings_dialog.open,
        "first Escape must close Settings immediately (not get swallowed by stale ComboBox)"
    );
}

#[test]
fn modal_frame1_blocks_commit_find_results_and_diff_while_foreground_preview_scrolls() {
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    std::fs::write(&main_rs, "fn main() {\n    let dirty_commit = 1;\n}\n").unwrap();
    let mut long_lib = String::from("pub fn token_alpha() {}\n");
    for i in 0..80 {
        use std::fmt::Write as _;
        let _ = writeln!(long_lib, "pub fn line_{i}() {{}}");
    }
    std::fs::write(&lib_rs, &long_lib).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.refresh_git_state();

    // 1. Frame-1 click on Commit button behind newly opened Settings must NOT create a git commit.
    let commits_before = ws
        .commit_graph(&crag_vcs::LogFilter::default(), 20)
        .unwrap()
        .len();
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.commit_pane.model.message = "Frame-1 guarded commit".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_commit = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let commit_btn =
        find_text_rect_where(&f_commit, "Commit", |r| r.max.x < 400.0 && r.min.y > 400.0)
            .expect("Commit panel primary Commit button");

    app.execute_action(&ctx, ActionId::Settings);
    let _ = click_primary(&ctx, &mut app, commit_btn.center());
    assert_eq!(
        ws.commit_graph(&crag_vcs::LogFilter::default(), 20)
            .unwrap()
            .len(),
        commits_before,
        "Frame-1 click on Commit button while Settings opens must NOT commit"
    );
    // Non-vacuous proof: close Settings, settle 1 frame, click exact same Commit button -> commits!
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = click_primary(&ctx, &mut app, commit_btn.center());
    assert_eq!(
        ws.commit_graph(&crag_vcs::LogFilter::default(), 20)
            .unwrap()
            .len(),
        commits_before + 1,
        "precondition: clicking exact same Commit button with no modal open must commit"
    );

    // 2. Frame-1 click on FindResults "Replace All" behind Settings must NOT mutate lib.rs on disk.
    app.panels.open_left_tw = None;
    app.panels.open_bottom_tw = Some(ToolWindowId::Find);
    app.panels.find_results.opts.query = "token_alpha".into();
    app.panels.find_results.replacement = "token_omega".into();
    app.panels.find_results.replace_mode = true;
    app.panels.find_results.matches = crag_search::search_in_files_report(
        &crag_search::SearchScope::InProject(dir.path().to_path_buf()),
        Some(dir.path()),
        "",
        &app.panels.find_results.opts,
        &HashMap::new(),
        100,
        None,
    )
    .expect("search_in_files_report for token_alpha")
    .matches;
    assert!(
        !app.panels.find_results.matches.is_empty(),
        "precondition: FindResults must have matches for token_alpha"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_find = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let rep_all_btn = find_text_rect_where(&f_find, "Replace All", |r| r.min.y > 400.0)
        .expect("FindResults Replace All button");

    app.execute_action(&ctx, ActionId::Settings);
    let _ = click_primary(&ctx, &mut app, rep_all_btn.center());
    assert!(
        std::fs::read_to_string(&lib_rs)
            .unwrap()
            .contains("token_alpha"),
        "Frame-1 click on FindResults Replace All while Settings opens must NOT mutate disk"
    );
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = click_primary(&ctx, &mut app, rep_all_btn.center());
    assert!(
        std::fs::read_to_string(&lib_rs)
            .unwrap()
            .contains("token_omega"),
        "precondition: clicking exact same FindResults Replace All with no modal open must replace on disk"
    );

    // 3. Frame-1 click on 2-way Diff "Apply Changes" behind Settings must NOT write edited diff to disk.
    app.panels.open_bottom_tw = None;
    app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("test_frame1_diff".into()),
        tab_title: "main.rs (Diff)".into(),
        tooltip: "main.rs".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "fn main() {}\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "Working".into(),
            text: "fn main() {\n    let edited_diff_tok = 99;\n}\n",
            editable: true,
        },
        target_right_path: Some(main_rs.clone()),
    });
    // Mark right pane dirty so Apply Changes writes to disk when clicked.
    if let Some(d) = app.diff_merge.diff_tabs.values_mut().next() {
        d.right_buf.replace_all_text(
            "fn main() {\n    let edited_diff_tok = 100;\n}\n",
            &mut d.right_view.carets,
        );
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_diff = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let apply_btn = find_text_rect_where(&f_diff, "Apply Changes", |r| r.min.y < 220.0)
        .or_else(|| find_text_rect_where(&f_diff, "Apply", |r| r.min.y < 220.0))
        .expect("Diff toolbar Apply Changes button");

    app.execute_action(&ctx, ActionId::Settings);
    let _ = click_primary(&ctx, &mut app, apply_btn.center());
    assert!(
        !std::fs::read_to_string(&main_rs)
            .unwrap()
            .contains("edited_diff_tok = 100"),
        "Frame-1 click on Diff Apply Changes while Settings opens must NOT write to disk"
    );
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = click_primary(&ctx, &mut app, apply_btn.center());
    assert!(
        std::fs::read_to_string(&main_rs)
            .unwrap()
            .contains("edited_diff_tok = 100"),
        "precondition: clicking exact same Diff Apply Changes with no modal open must write to disk"
    );

    // 4. Foreground modal's OWN embedded EditorViewport (FindInFiles preview) must stay scrollable.
    app.execute_action(&ctx, ActionId::FindInFiles);
    app.modals.find_in_files.opts.query = "token_omega".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_fif = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        !app.modals.find_in_files.matches.is_empty(),
        "precondition: FindInFiles should match token_omega in long lib.rs"
    );
    let preview_line = find_text_rect_where(&f_fif, "line_0", |r| r.min.y > 300.0)
        .expect("FindInFiles preview EditorViewport line_0");
    let mut r_wheel = make_raw(1400.0, 900.0);
    r_wheel.events = vec![
        egui::Event::PointerMoved(preview_line.center()),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            modifiers: Modifiers::NONE,
        },
    ];
    let _ = run_frame(&ctx, &mut app, r_wheel);
    assert!(
        app.modals.find_in_files.preview.view.scroll_y > 0.0,
        "FindInFiles foreground modal's own preview EditorViewport must remain scrollable"
    );
}

#[test]
fn search_all_focus_and_same_frame_tab_plus_findbar_escape_and_refocus_regressions() {
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    std::fs::write(&main_rs, "foo one\nfoo two\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.refresh_git_state();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. SearchAll: inline toggle Enter + inline toggle click + empty-results Enter keep focus
    //    immediately (zero 1-frame lag), and Tab updates results on the SAME frame.
    app.execute_action(&ctx, ActionId::SearchAll);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let sa_edit_id = ctx
        .memory(egui::Memory::focused)
        .expect("SearchAll must focus search input on open");

    let initial_wrap = app.cfg.soft_wrap;
    let _ = send_text(&ctx, &mut app, "> Soft-Wrap");
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_toggle = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert_eq!(
        app.cfg.soft_wrap, !initial_wrap,
        "Enter should toggle Soft-Wrap"
    );
    assert!(
        app.modals.search_all.open,
        "inline toggle Enter must keep SearchAll open"
    );
    assert_eq!(
        ctx.memory(egui::Memory::focused),
        Some(sa_edit_id),
        "inline toggle Enter must preserve search-input focus immediately"
    );
    let _ = send_text(&ctx, &mut app, "x");
    assert_eq!(
        app.modals.search_all.query, "> Soft-Wrapx",
        "typing immediately after inline toggle Enter must go straight into search query"
    );

    // Click inline toggle row with mouse -> must toggle back and IMMEDIATELY refocus search input.
    app.modals.search_all.query = "> Soft-Wrap".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let toggle_row = find_text_rect_where(&f_toggle, "Soft-Wrap", |r| r.min.y > 110.0)
        .expect("Soft-Wrap row in SearchAll");
    let _ = click_primary(&ctx, &mut app, toggle_row.center());
    assert_eq!(
        app.cfg.soft_wrap, initial_wrap,
        "clicking Soft-Wrap row must toggle back"
    );
    assert!(app.modals.search_all.open);
    let _ = send_text(&ctx, &mut app, "y");
    assert!(
        app.modals.search_all.query.contains('y'),
        "typing immediately after clicking inline toggle row must go into search query (no 1-frame lag), got {:?}",
        app.modals.search_all.query
    );

    // Empty-results Enter must NOT drop search-input focus.
    app.modals.search_all.query = "zzzz_no_match_999".into();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert!(app.modals.search_all.open);
    assert_eq!(
        ctx.memory(egui::Memory::focused),
        Some(sa_edit_id),
        "Enter on empty SearchAll results must keep search-input focus"
    );

    // Same-frame Tab update: switching All -> Files must drop Action items on the EXACT Tab frame.
    app.modals.search_all.query = "Soft-Wrap".into();
    app.modals.search_all.tab = SearchAllTab::All;
    let f_all = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        find_text_rect_where(&f_all, "Soft-Wrap", |r| r.min.y > 110.0).is_some(),
        "precondition: All tab should show Soft-Wrap action"
    );
    let f_tab = send_key(&ctx, &mut app, Key::Tab, Modifiers::NONE);
    assert_eq!(app.modals.search_all.tab, SearchAllTab::Files);
    assert!(
        find_text_rect_where(&f_tab, "Soft-Wrap", |r| r.min.y > 110.0).is_none(),
        "pressing Tab in SearchAll must rebuild results on the SAME frame (no 1-frame mismatch)"
    );
    assert!(
        find_text_rect_where(&f_tab, "Nothing found", |r| r.min.y > 110.0).is_some(),
        "Files tab on the Tab frame must immediately show empty state for action-only query"
    );
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 2. FindBar Escape: closes FindBar when its input holds focus WITHOUT collapsing multi-carets.
    app.panels.focus = FocusTarget::Editor;
    app.execute_action(&ctx, ActionId::FindInFile);
    app.with_active_editor(|_, tab, _, _| {
        tab.view.find_bar.opts.query = "foo".into();
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_fb = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let sel_all_btn = find_text_rect_where(&f_fb, "Select All", |r| r.min.x > 200.0)
        .expect("FindBar Select All button");
    let _ = click_primary(&ctx, &mut app, sel_all_btn.center());
    let mut caret_count = 0;
    app.with_active_editor(|_, tab, _, _| {
        caret_count = tab.view.carets.len();
    });
    assert_eq!(
        caret_count, 2,
        "precondition: Select All must create 2 carets"
    );

    // Focus FindBar query input via FindInFile action, render 1 frame, then IMMEDIATELY press Escape.
    app.execute_action(&ctx, ActionId::FindInFile);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    let mut find_open = true;
    app.with_active_editor(|_, tab, _, _| {
        find_open = tab.view.find_bar.open;
        caret_count = tab.view.carets.len();
    });
    assert!(
        !find_open,
        "Escape while FindBar input is focused must close FindBar"
    );
    assert_eq!(
        caret_count, 2,
        "Escape closing FindBar must NOT collapse active multi-carets"
    );

    // 3. Immediate same-frame refocus on empty Enter in BranchesPopup and GitLog ref modal.
    app.modals.branches_popup.open = true;
    app.modals.branches_popup.branches = ws.list_branches().unwrap();
    app.modals.branches_popup.creating_new = true;
    app.modals.branches_popup.new_branch_name.clear();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    // Zero settle frame: immediately type on the very next frame.
    let _ = send_text(&ctx, &mut app, "a");
    assert_eq!(
        app.modals.branches_popup.new_branch_name, "a",
        "empty Enter in BranchesPopup creating_new must keep focus with zero 1-frame lag"
    );
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    let head_oid = ws
        .commit_graph(&crag_vcs::LogFilter::default(), 1)
        .unwrap()
        .pop()
        .expect("HEAD commit")
        .oid;
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.panels.git_log_pane.modal_new_branch_oid = Some(head_oid);
    app.panels.git_log_pane.modal_input.clear();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    let _ = send_text(&ctx, &mut app, "b");
    assert_eq!(
        app.panels.git_log_pane.modal_input, "b",
        "empty Enter in GitLog ref modal must keep focus with zero 1-frame lag"
    );
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 4. Orphaned ProjectTree modal suspended behind a blocking confirm modal must re-focus on resume.
    app.panels.open_left_tw = None;
    app.panels.project_tree.file_op_modal = Some(FileOpModal::NewFile {
        parent_dir: dir.path().to_path_buf(),
        name: "orphan".into(),
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let orphan_edit_id = ctx
        .memory(egui::Memory::focused)
        .expect("precondition: orphaned NewFile modal must focus TextEdit initially");
    // Suspend behind a blocking confirmation modal, then dismiss the blocking modal.
    app.modals.pending_git_confirm = Some(PendingGitConfirm::DeleteBranch {
        name: "dummy".into(),
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(app.modals.pending_git_confirm.is_none());
    // Resume frame renders the orphaned modal and re-focuses its TextEdit.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_text(&ctx, &mut app, ".rs");
    assert_eq!(
        ctx.memory(egui::Memory::focused),
        Some(orphan_edit_id),
        "orphaned ProjectTree modal must re-focus its TextEdit after blocking confirm modal closes"
    );
    assert!(
        matches!(
            &app.panels.project_tree.file_op_modal,
            Some(FileOpModal::NewFile { name, .. }) if name.contains(".rs")
        ),
        "typing after resuming orphaned ProjectTree modal must edit the prompt field"
    );
}

#[test]
fn open_findbar_filter_context_menu_and_status_dropdown_block_editor_keyboard_and_reap_orphans() {
    let (dir, main_rs, lib_rs, _ws) = make_git_project();
    let initial_text = "foo one\nfoo two\n";
    std::fs::write(&main_rs, initial_text).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&lib_rs, Some(0), Some(0));
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.panels.focus = FocusTarget::Editor;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Open FindBar, select both matches so multi-carets are active, and open its Filter popup.
    app.execute_action(&ctx, ActionId::FindInFile);
    app.with_active_editor(|_, tab, _, _| {
        tab.view.find_bar.opts.query = "foo".into();
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_fb = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let sel_all_btn = find_text_rect_where(&f_fb, "Select All", |r| r.min.x > 200.0)
        .expect("FindBar Select All button");
    let _ = click_primary(&ctx, &mut app, sel_all_btn.center());
    let f_fb2 = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let filter_btn = find_text_rect_where(&f_fb2, "Filter", |r| r.min.x > 200.0 && r.min.y < 200.0)
        .expect("FindBar LexicalContextFilter button");
    let _ = click_primary(&ctx, &mut app, filter_btn.center());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        ctx.memory(egui::Memory::any_popup_open),
        "precondition: FindBar Filter popup must be open"
    );

    // 1. Typing / Backspace while FindBar Filter popup is open must NOT mutate the editor buffer.
    let _ = send_text(&ctx, &mut app, "Z");
    let _ = send_key(&ctx, &mut app, Key::Backspace, Modifiers::NONE);
    let cur_text = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert_eq!(
        cur_text, initial_text,
        "typing/Backspace while FindBar Filter popup is open must NOT edit the buffer"
    );

    // 2. Escape while FindBar Filter popup is open must close ONLY the popup (preserving FindBar
    //    and multi-carets, and clearing Memory::popup with zero leak).
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(
        !ctx.memory(egui::Memory::any_popup_open),
        "Escape must cleanly close FindBar Filter popup without leaking Memory::popup"
    );
    let mut find_open = false;
    let mut caret_count = 0;
    app.with_active_editor(|_, tab, _, _| {
        find_open = tab.view.find_bar.open;
        caret_count = tab.view.carets.len();
    });
    assert!(
        find_open,
        "Escape dismissing FindBar Filter popup must NOT also close FindBar"
    );
    assert_eq!(
        caret_count, 2,
        "Escape dismissing FindBar Filter popup must NOT collapse multi-carets"
    );

    // 3. Switching tabs while FindBar Filter popup is open must reap the orphaned Memory::popup
    //    so it never poisons the newly active tab.
    let _ = click_primary(&ctx, &mut app, filter_btn.center());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(ctx.memory(egui::Memory::any_popup_open));
    app.execute_action(&ctx, ActionId::NextTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        !ctx.memory(egui::Memory::any_popup_open),
        "switching away from tab with open FindBar Filter popup must reap orphaned Memory::popup"
    );
    app.execute_action(&ctx, ActionId::PrevTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 4. Right-click editor context menu must block buffer edits and absorb Escape cleanly.
    let ed_pos = Pos2::new(400.0, 350.0);
    let _ = click_secondary(&ctx, &mut app, ed_pos);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        ctx.is_context_menu_open(),
        "precondition: editor right-click context menu must be open"
    );
    let _ = send_text(&ctx, &mut app, "Q");
    let _ = send_key(&ctx, &mut app, Key::Backspace, Modifiers::NONE);
    let text_after_ctx = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert_eq!(
        text_after_ctx, initial_text,
        "typing/Backspace while editor context menu is open must NOT edit the buffer"
    );
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(
        !ctx.is_context_menu_open(),
        "Escape must close editor context menu"
    );
    app.with_active_editor(|_, tab, _, _| {
        find_open = tab.view.find_bar.open;
        caret_count = tab.view.carets.len();
    });
    assert!(
        find_open && caret_count == 2,
        "Escape closing editor context menu must NOT close FindBar or collapse multi-carets"
    );

    // 5. Status bar dropdown menu ("UTF-8") must block buffer edits and absorb Escape cleanly.
    let f_sb = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let utf8_btn = find_text_rect_where(&f_sb, "UTF-8", |r| r.min.y > 840.0)
        .expect("status bar UTF-8 encoding pill");
    let _ = click_primary(&ctx, &mut app, utf8_btn.center());
    let f_enc = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        find_text_rect_where(&f_enc, "UTF-16 LE", |_| true).is_some(),
        "precondition: status bar encoding dropdown menu must be open"
    );
    let _ = send_text(&ctx, &mut app, "W");
    let _ = send_key(&ctx, &mut app, Key::Backspace, Modifiers::NONE);
    let text_after_enc = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert_eq!(
        text_after_enc, initial_text,
        "typing/Backspace while status bar dropdown menu is open must NOT edit the buffer"
    );
    let f_esc_enc = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(
        find_text_rect_where(&f_esc_enc, "UTF-16 LE", |_| true).is_none(),
        "Escape must close status bar dropdown menu"
    );
    app.with_active_editor(|_, tab, _, _| {
        find_open = tab.view.find_bar.open;
        caret_count = tab.view.carets.len();
    });
    assert!(
        find_open && caret_count == 2,
        "Escape closing status bar dropdown menu must NOT close FindBar or collapse multi-carets"
    );

    // Non-vacuous check: with all overlays closed, typing DOES edit the buffer again.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_text(&ctx, &mut app, "X");
    let text_after_close = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert_ne!(
        text_after_close, initial_text,
        "precondition: typing with no overlay open must edit the buffer"
    );
}

#[test]
fn orphaned_context_menus_global_shortcuts_and_render_order_dropdowns() {
    let (dir, main_rs, lib_rs, _ws) = make_git_project();
    let main_initial = "line_one\nline_two\n";
    let lib_initial = "pub fn lib_fn() {}\n";
    std::fs::write(&main_rs, main_initial).unwrap();
    std::fs::write(&lib_rs, lib_initial).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&lib_rs, Some(0), Some(0));
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.refresh_git_state();
    app.panels.focus = FocusTarget::Editor;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. Orphaned Editor context menu on tab switch must be reaped immediately (zero lockout).
    let _ = click_secondary(&ctx, &mut app, Pos2::new(400.0, 350.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        ctx.is_context_menu_open(),
        "precondition: editor context menu must be open before tab switch"
    );

    // 2. While context menu is open, global shortcuts (Cmd/Ctrl+D, Cmd/Ctrl+F) and OS Paste
    //    must be blocked from mutating the buffer or opening FindBar underneath the menu.
    let cmd_mod = Modifiers {
        command: true,
        mac_cmd: cfg!(target_os = "macos"),
        ctrl: !cfg!(target_os = "macos"),
        ..Modifiers::NONE
    };
    let mut r_paste_and_chord = make_raw(1400.0, 900.0);
    r_paste_and_chord.modifiers = cmd_mod;
    r_paste_and_chord
        .events
        .push(egui::Event::Paste("PASTED_BLOCKED".into()));
    r_paste_and_chord.events.push(egui::Event::Key {
        key: Key::D,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: cmd_mod,
    });
    r_paste_and_chord.events.push(egui::Event::Key {
        key: Key::F,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: cmd_mod,
    });
    let _ = run_frame(&ctx, &mut app, r_paste_and_chord);
    let main_text = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert_eq!(
        main_text, main_initial,
        "global shortcuts and Paste must NOT mutate buffer underneath an open context menu"
    );
    let mut find_opened = false;
    app.with_active_editor(|_, tab, _, _| {
        find_opened = tab.view.find_bar.open;
    });
    assert!(
        !find_opened,
        "Cmd/Ctrl+F shortcut must NOT open FindBar underneath an open context menu"
    );

    // Switch away to lib.rs while main.rs context menu is open -> must reap orphaned BarState!
    app.execute_action(&ctx, ActionId::NextTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        !ctx.is_context_menu_open(),
        "switching away from tab with open context menu must reap orphaned egui context menu"
    );
    let _ = send_text(&ctx, &mut app, "X");
    let lib_after = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert!(
        lib_after.contains('X'),
        "keyboard typing must NOT be deadlocked after reaping orphaned context menu on tab switch"
    );
    // Restore lib.rs text and verify non-vacuous Paste works when no overlay is open.
    let mut r_paste = make_raw(1400.0, 900.0);
    r_paste.events.push(egui::Event::Paste("PASTED_OK".into()));
    let _ = run_frame(&ctx, &mut app, r_paste);
    let lib_pasted = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert!(
        lib_pasted.contains("PASTED_OK"),
        "precondition: Paste with no overlay open must insert text into active buffer"
    );

    // 3. CommitPane History dropdown (rendered AFTER CommitPane's Space/Enter keyboard handler):
    //    must block Space toggling behind it AND untrack immediately after clicking a History item.
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_cm = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let first_rel = app
        .panels
        .commit_pane
        .model
        .files
        .first()
        .expect("precondition: Commit panel has changed file")
        .rel_path
        .clone();
    let checked_before = app
        .panels
        .commit_pane
        .model
        .checked_files
        .contains(&first_rel);
    let hist_btn = find_text_rect_where(&f_cm, "History", |r| r.max.x < 400.0)
        .expect("Commit panel History dropdown button");
    let _ = click_primary(&ctx, &mut app, hist_btn.center());
    let f_hist = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let head_item = find_text_rect_where(&f_hist, "HEAD (", |_| true)
        .expect("precondition: History dropdown must show HEAD commit entry");
    let _ = send_key(&ctx, &mut app, Key::Space, Modifiers::NONE);
    assert_eq!(
        app.panels
            .commit_pane
            .model
            .checked_files
            .contains(&first_rel),
        checked_before,
        "Space must NOT toggle Commit file checkbox behind open History dropdown"
    );
    // Click HEAD item (calls ui.close_menu()) -> must immediately untrack dropdown bar.
    let _ = click_primary(&ctx, &mut app, head_item.center());
    assert!(
        !crate::theme::any_overlay_menu_or_popup_open(&ctx),
        "clicking a History menu item that calls ui.close_menu() must immediately untrack the dropdown"
    );
    // Also verify hiding Commit panel while a file context menu is open reaps the orphaned menu.
    let main_row = find_text_rect_where(&f_cm, "main.rs", |r| r.max.x < 400.0 && r.min.y > 80.0)
        .expect("main.rs row in Commit panel");
    let _ = click_secondary(&ctx, &mut app, main_row.center());
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(ctx.is_context_menu_open());
    app.panels.open_left_tw = None;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        !ctx.is_context_menu_open(),
        "hiding Commit panel with an open context menu must reap orphaned context menu"
    );

    // 4. Split View: Left Split Editor focused + Right Split Diff toolbar dropdown open
    //    (Left Split renders BEFORE Right Split): typing in Left Split must be blocked while
    //    dropdown is open, and closing the Diff tab must reap the orphaned dropdown bar.
    app.panels.focus = FocusTarget::Editor;
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::SplitRight);
    let mut gids = Vec::new();
    app.workspace.splits.group_ids(&mut gids);
    let left_group_id = gids[0];
    let right_group_id = gids[1];
    app.workspace.active_group_id = right_group_id;
    let _did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("split_dropdown_test".into()),
        tab_title: "DiffSplit".into(),
        tooltip: "DiffSplit".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "a\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "b\n",
            editable: true,
        },
        target_right_path: None,
    });
    // Keep keyboard focus on Left Split Editor while opening Right Split Diff toolbar dropdown.
    app.workspace.active_group_id = left_group_id;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let f_split = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let ignore_btn = find_text_rect_where(&f_split, "Ignore: None", |r| r.min.x > 600.0)
        .or_else(|| find_text_rect_where(&f_split, "None", |r| r.min.x > 600.0 && r.min.y < 180.0))
        .expect("Right Split Diff Ignore dropdown");
    let _ = click_primary(&ctx, &mut app, ignore_btn.center());
    let f_ign = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        find_text_rect_where(&f_ign, "Ignore whitespaces", |_| true).is_some(),
        "precondition: Right Split Diff Ignore dropdown menu must be open"
    );
    let left_before = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    let _ = send_text(&ctx, &mut app, "Z");
    let _ = send_key(&ctx, &mut app, Key::Backspace, Modifiers::NONE);
    let left_during = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert_eq!(
        left_during, left_before,
        "Left Split Editor (rendered before Right Split) must NOT mutate behind open Right Split Diff dropdown"
    );

    // Close the Right Split Diff tab while its Ignore dropdown is open -> must reap orphaned bar!
    app.workspace.active_group_id = right_group_id;
    app.execute_action(&ctx, ActionId::CloseTab);
    app.workspace.active_group_id = left_group_id;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        !crate::theme::any_overlay_menu_or_popup_open(&ctx),
        "closing Diff tab with open toolbar dropdown must reap orphaned dropdown BarState"
    );
    let _ = send_text(&ctx, &mut app, "Y");
    let left_after = app
        .active_buffer_id()
        .and_then(|bid| app.workspace.vfs.get(bid))
        .map_or_default(TextBuffer::text);
    assert!(
        left_after.contains('Y'),
        "Left Split Editor must accept typing again after orphaned Diff dropdown is reaped"
    );
}

#[test]
fn modal_blocks_focused_tool_window_shortcuts() {
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    std::fs::write(&main_rs, "pub fn needle_a() {}\n").unwrap();
    std::fs::write(&lib_rs, "pub fn needle_a() {}\n").unwrap();
    ws.commit_selected(
        &[crag_vcs::PartialCommitFile {
            rel_path: "src/lib.rs".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "second commit",
        false,
    )
    .unwrap();
    // Re-dirty both files so CommitPane lists 2 files.
    std::fs::write(&main_rs, "pub fn needle_a() { let a = 1; }\n").unwrap();
    std::fs::write(&lib_rs, "pub fn needle_a() { let b = 2; }\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&main_rs, None, None);
    app.refresh_git_state();

    // Seed FindResults with 2 matches.
    app.panels.find_results.opts.query = "needle_a".into();
    app.panels.find_results.matches = crag_search::search_in_files_report(
        &crag_search::SearchScope::InProject(dir.path().to_path_buf()),
        Some(dir.path()),
        "",
        &app.panels.find_results.opts,
        &HashMap::new(),
        100,
        None,
    )
    .unwrap()
    .matches;
    assert!(app.panels.find_results.matches.len() >= 2);

    // 1. ProjectTree: ArrowDown & Delete blocked while Settings modal is open.
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let canon_main = crag_core::canonicalize_loose(&main_rs);
    app.panels.project_tree.selected = vec![canon_main.clone()];
    app.execute_action(&ctx, ActionId::Settings);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(&ctx, &mut app, Key::ArrowDown, Modifiers::NONE);
    let _ = send_key(&ctx, &mut app, Key::Delete, Modifiers::NONE);
    assert_eq!(app.panels.project_tree.selected, vec![canon_main]);
    assert!(app.panels.project_tree.file_op_modal.is_none());

    // 2. CommitPane: ArrowDown & Space blocked while Settings modal is open.
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    app.panels.commit_pane.model.selected_rel = Some("src/lib.rs".into());
    let checked_before = app.panels.commit_pane.model.checked_files.clone();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(&ctx, &mut app, Key::ArrowDown, Modifiers::NONE);
    let _ = send_key(&ctx, &mut app, Key::Space, Modifiers::NONE);
    assert_eq!(
        app.panels.commit_pane.model.selected_rel.as_deref(),
        Some("src/lib.rs")
    );
    assert_eq!(app.panels.commit_pane.model.checked_files, checked_before);

    // 3. GitLogPane: ArrowDown blocked while Settings modal is open.
    app.panels.open_left_tw = None;
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::GitLog);
    let log_idx_before = app.panels.git_log_pane.selected_idx;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(&ctx, &mut app, Key::ArrowDown, Modifiers::NONE);
    assert_eq!(app.panels.git_log_pane.selected_idx, log_idx_before);

    // 4. FindResults: ArrowDown & Delete blocked while Settings modal is open.
    app.panels.open_bottom_tw = Some(ToolWindowId::Find);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Find);
    app.panels.find_results.selected_idx = 0;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = send_key(&ctx, &mut app, Key::ArrowDown, Modifiers::NONE);
    let _ = send_key(&ctx, &mut app, Key::Delete, Modifiers::NONE);
    assert_eq!(app.panels.find_results.selected_idx, 0);
    assert!(app.panels.find_results.excluded.is_empty());
}
