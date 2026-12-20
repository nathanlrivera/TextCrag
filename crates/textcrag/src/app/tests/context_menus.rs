//! End-to-end headless `egui` integration tests for all 9 right-click context menu surfaces.

use super::harness::*;
use crate::app::*;
use crate::platform_shell::reveal_in_os_label;
use crate::widgets::image_viewer::SvgViewMode;
use crate::widgets::markdown_preview::MarkdownViewMode;
use crate::widgets::stripe::ToolWindowId;
use crate::widgets::tabs_and_splits::SplitNode;
use crag_core::{ActionId, ClipboardPayload};
use crag_search::{search_in_files_report, SearchOptions, SearchScope};
use egui::{Key, Modifiers, Pos2, Rect};
use std::collections::HashMap;
use std::fs;

fn make_app(cfg: AppConfig) -> TextCragApp {
    TextCragApp::new_with_config(cfg, None, None, None, true)
}

fn right_click_exact_left(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    label: &str,
    max_x: f32,
) -> egui::FullOutput {
    let _ = run_frame(ctx, app, make_raw(1400.0, 900.0));
    let out = run_frame(ctx, app, make_raw(1400.0, 900.0));
    let rect = find_text_rect_where(&out, label, |r| r.min.x < max_x)
        .unwrap_or_else(|| panic!("missing label '{label}' with x < {max_x}"));
    send_right_click(ctx, app, rect.center(), 1400.0, 900.0)
}

fn menu_has(out: &egui::FullOutput, label: &str) -> bool {
    find_text_rect(out, label).is_some()
}

fn click_submenu_item(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    menu_out: &egui::FullOutput,
    submenu_label: &str,
    item_label: &str,
) {
    let sub_out = hover_in(ctx, app, menu_out, submenu_label, 1400.0, 900.0)
        .unwrap_or_else(|| panic!("missing submenu '{submenu_label}'"));
    assert!(
        click_in(ctx, app, &sub_out, item_label, 1400.0, 900.0).is_some(),
        "missing item '{item_label}' inside submenu '{submenu_label}'"
    );
}

#[test]
fn project_tree_context_menus_dir_file_multi_and_empty_bg() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let src = dir.path().join("src");
    // Modify main.rs so Git submenu offers working-tree actions.
    fs::write(&main_rs, "fn main() {\n    println!(\"modified\");\n}\n").unwrap();
    let extra = src.join("extra.txt");
    fs::write(&extra, "hello\n").unwrap();

    let mut app = make_app(AppConfig::default());
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.project_tree.expanded.insert(src.clone());
    app.refresh_git_state();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. Directory menu: Copy Relative Path, Find in Folder..., Reveal in OS, Open in Terminal, Copy...
    let dir_menu = right_click_exact_left(&ctx, &mut app, "src", 280.0);
    for lbl in [
        "Find in Folder...",
        "Replace in Folder...",
        "Copy Path",
        "Copy Relative Path",
        "Copy Name",
        reveal_in_os_label(),
        "Open in Terminal",
        "Expand All",
        "Collapse All",
        "Reload from Disk",
        "Copy...",
        "Move...",
    ] {
        assert!(menu_has(&dir_menu, lbl), "dir menu missing '{lbl}'");
    }
    click_in(
        &ctx,
        &mut app,
        &dir_menu,
        "Copy Relative Path",
        1400.0,
        900.0,
    )
    .unwrap();
    assert_eq!(app.runtime.last_clipboard.as_ref().unwrap().text, "src");

    let dir_menu2 = right_click_exact_left(&ctx, &mut app, "src", 280.0);
    click_in(
        &ctx,
        &mut app,
        &dir_menu2,
        "Find in Folder...",
        1400.0,
        900.0,
    )
    .unwrap();
    assert!(app.modals.find_in_files.open);
    assert_eq!(
        app.modals.find_in_files.scope_tab,
        crate::popups::find_in_files_dialog::FindInFilesScopeTab::Directory
    );
    app.modals.find_in_files.open = false;

    let dir_menu3 = right_click_exact_left(&ctx, &mut app, "src", 280.0);
    click_in(
        &ctx,
        &mut app,
        &dir_menu3,
        reveal_in_os_label(),
        1400.0,
        900.0,
    )
    .unwrap();
    assert!(app.runtime.status_msg.contains(reveal_in_os_label()));

    let dir_menu4 = right_click_exact_left(&ctx, &mut app, "src", 280.0);
    click_in(
        &ctx,
        &mut app,
        &dir_menu4,
        "Open in Terminal",
        1400.0,
        900.0,
    )
    .unwrap();
    assert!(app.runtime.status_msg.contains("Open in Terminal"));

    // 2. Modified file menu: Open to the Side, Compare with Clipboard, Git > Stage/Show Diff/Revert/History
    app.sync_clipboard_push(ClipboardPayload::plain("clip text".into()));
    let file_menu = right_click_exact_left(&ctx, &mut app, "main.rs", 280.0);
    for lbl in [
        "Open to the Side",
        "Compare with Clipboard",
        "Copy Path",
        "Copy Relative Path",
        "Copy File Name",
    ] {
        assert!(menu_has(&file_menu, lbl), "file menu missing '{lbl}'");
    }
    let git_sub = hover_in(&ctx, &mut app, &file_menu, "Git", 1400.0, 900.0).unwrap();
    for lbl in [
        "Show Diff",
        "Stage File",
        "Unstage File",
        "Revert File...",
        "Show History",
    ] {
        assert!(
            menu_has(&git_sub, lbl),
            "Project Tree Git submenu missing '{lbl}'"
        );
    }
    click_in(&ctx, &mut app, &git_sub, "Show Diff", 1400.0, 900.0).unwrap();
    assert!(app.active_diff_tab_id().is_some());

    // Open to the Side creates a split when only one group existed.
    let file_menu_side = right_click_exact_left(&ctx, &mut app, "lib.rs", 280.0);
    click_in(
        &ctx,
        &mut app,
        &file_menu_side,
        "Open to the Side",
        1400.0,
        900.0,
    )
    .unwrap();
    assert!(!matches!(app.workspace.splits, SplitNode::Leaf(_)));

    // 3. Multi-select menu: Copy Relative Paths + Delete 2 Items... modal
    app.panels.project_tree.selected = vec![
        crag_core::canonicalize_loose(&main_rs),
        crag_core::canonicalize_loose(&lib_rs),
    ];
    let multi_menu = right_click_exact_left(&ctx, &mut app, "main.rs", 280.0);
    for lbl in [
        "Open Selected Files",
        "Compare Selected Files",
        "Copy Paths",
        "Copy Relative Paths",
        "Delete 2 Items...",
    ] {
        assert!(
            menu_has(&multi_menu, lbl),
            "multi-select menu missing '{lbl}'"
        );
    }
    click_in(
        &ctx,
        &mut app,
        &multi_menu,
        "Copy Relative Paths",
        1400.0,
        900.0,
    )
    .unwrap();
    assert_eq!(
        app.runtime.last_clipboard.as_ref().unwrap().text,
        "src/main.rs\nsrc/lib.rs"
    );

    // 4. Empty space below rows offers Find in Project... and Collapse All.
    let empty_menu = send_right_click(&ctx, &mut app, Pos2::new(120.0, 620.0), 1400.0, 900.0);
    for lbl in [
        "New File...",
        "New Directory...",
        "Find in Project...",
        "Collapse All",
    ] {
        assert!(
            menu_has(&empty_menu, lbl),
            "empty tree menu missing '{lbl}'"
        );
    }
    let _ = ws;
}

#[test]
fn tab_bar_context_menu_and_empty_strip_actions() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, _ws) = make_git_project();
    let third = dir.path().join("src").join("third.rs");
    fs::write(&third, "pub fn third() {}\n").unwrap();

    let mut app = make_app(AppConfig::default());
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.panels.open_left_tw = None;
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.open_file_at(&lib_rs, Some(0), Some(0));
    app.open_file_at(&third, Some(0), Some(0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Right-click middle tab `lib.rs` (y < 120 to hit tab strip, not editor).
    let out0 = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let lib_tab_rect = find_text_rect_where(&out0, "lib.rs", |r| r.max.y < 120.0).unwrap();
    let m = send_right_click(&ctx, &mut app, lib_tab_rect.center(), 1400.0, 900.0);
    assert!(menu_has(&m, "Copy Path"));
    assert!(menu_has(&m, "Copy Relative Path"));
    assert!(menu_has(&m, "Show Git History"));
    click_submenu_item(&ctx, &mut app, &m, "File", "Read-Only");
    let lib_bid = app.workspace.vfs.id_for_path(&lib_rs).unwrap();
    assert!(app.workspace.vfs.get(lib_bid).unwrap().read_only);

    let m2 = send_right_click(&ctx, &mut app, lib_tab_rect.center(), 1400.0, 900.0);
    click_submenu_item(&ctx, &mut app, &m2, "More Tabs", "Close Tabs to the Right");
    assert!(app.workspace.vfs.id_for_path(&third).is_none());
    assert!(app.workspace.vfs.has_closed_tabs());

    // Empty tab strip right-click offers New File and Reopen Closed Tab.
    let strip_empty = send_right_click(
        &ctx,
        &mut app,
        Pos2::new(1100.0, lib_tab_rect.center().y),
        1400.0,
        900.0,
    );
    assert!(menu_has(&strip_empty, "New File"));
    assert!(menu_has(&strip_empty, "Reopen Closed Tab"));
    click_in(
        &ctx,
        &mut app,
        &strip_empty,
        "Reopen Closed Tab",
        1400.0,
        900.0,
    )
    .unwrap();
    assert!(app.workspace.vfs.id_for_path(&third).is_some());
}

#[test]
fn editor_text_gutter_and_blame_context_menus() {
    let ctx = make_ctx();
    let (dir, main_rs, _lib_rs, _ws) = make_git_project();
    let json_path = dir.path().join("cfg.json");
    fs::write(&json_path, "{\"k\": 1}\n").unwrap();
    let md_path = dir.path().join("README.md");
    fs::write(&md_path, "# Hi\n").unwrap();

    let mut app = make_app(AppConfig {
        show_line_numbers: true,
        ..AppConfig::default()
    });
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.panels.open_left_tw = None;
    app.open_file_at(&main_rs, Some(0), Some(0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. Rust file: hides Format JSON, shows Undo/Redo/Select All/Find/Copy Path / Reference.
    let ed_menu = send_right_click(&ctx, &mut app, Pos2::new(350.0, 180.0), 1400.0, 900.0);
    for lbl in [
        "Undo",
        "Redo",
        "Select All",
        "Find...",
        "Find in Files...",
        "Copy Path / Reference",
    ] {
        assert!(menu_has(&ed_menu, lbl), "editor menu missing '{lbl}'");
    }
    assert!(
        !menu_has(&ed_menu, "Format JSON"),
        "Format JSON must be hidden for Rust files"
    );
    click_submenu_item(
        &ctx,
        &mut app,
        &ed_menu,
        "Copy Path / Reference",
        "Copy File Name",
    );
    assert_eq!(app.runtime.last_clipboard.as_ref().unwrap().text, "main.rs");

    // 2. JSON file shows Format JSON + JSON submenu.
    app.open_file_at(&json_path, Some(0), Some(0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let json_menu = send_right_click(&ctx, &mut app, Pos2::new(350.0, 180.0), 1400.0, 900.0);
    assert!(menu_has(&json_menu, "Format JSON"));
    assert!(menu_has(&json_menu, "JSON"));

    // 3. Markdown file shows Toggle Markdown Preview.
    app.open_file_at(&md_path, Some(0), Some(0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let md_menu = send_right_click(&ctx, &mut app, Pos2::new(350.0, 180.0), 1400.0, 900.0);
    assert!(menu_has(&md_menu, "Toggle Markdown Preview"));

    // 4. Line-number gutter right-click targets clicked line for Toggle Bookmark & Copy Path with Line.
    app.open_file_at(&main_rs, Some(0), Some(0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out_ln = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let line3_rect = find_text_rect_where(&out_ln, "3", |r| r.min.x < 120.0 && r.min.y > 90.0)
        .expect("line number 3 in left gutter");
    let gutter_menu = send_right_click(&ctx, &mut app, line3_rect.center(), 1400.0, 900.0);
    assert!(menu_has(&gutter_menu, "Toggle Bookmark"));
    assert!(menu_has(&gutter_menu, "Copy Path with Line"));
    assert!(menu_has(&gutter_menu, "Soft-Wrap"));
    click_in(
        &ctx,
        &mut app,
        &gutter_menu,
        "Copy Path with Line",
        1400.0,
        900.0,
    )
    .unwrap();
    assert_eq!(
        app.runtime.last_clipboard.as_ref().unwrap().text,
        "src/main.rs:3"
    );

    let gutter_menu2 = send_right_click(&ctx, &mut app, line3_rect.center(), 1400.0, 900.0);
    click_in(
        &ctx,
        &mut app,
        &gutter_menu2,
        "Toggle Bookmark",
        1400.0,
        900.0,
    )
    .unwrap();
    let main_bid = app.workspace.vfs.id_for_path(&main_rs).unwrap();
    assert!(app
        .workspace
        .vfs
        .get(main_bid)
        .unwrap()
        .bookmarks
        .contains(&2));

    // 5. Blame gutter right-click offers Copy Commit Hash / Short Hash / Summary / Hide Blame.
    app.execute_action(&ctx, ActionId::GitShowBlame);
    // Load blame synchronously in test mode via the GitWorkspace helper.
    let blame_lines = app.vcs.git.as_ref().unwrap().blame_file(&main_rs).unwrap();
    assert!(!blame_lines.is_empty());
    let expected_oid = blame_lines[0].oid.clone();
    let expected_short = blame_lines[0].short_oid.clone();
    app.vcs
        .blame_cache
        .insert(main_rs.clone(), blame_lines.into());
    let out_blame = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let blame_rect = find_text_rect_where(&out_blame, "Crag Tester", |r| {
        r.min.x < 220.0 && r.min.y > 70.0
    })
    .expect("blame gutter text");
    let blame_menu = send_right_click(&ctx, &mut app, blame_rect.center(), 1400.0, 900.0);
    assert!(menu_has(&blame_menu, "Show Commit in Git Log"));
    assert!(menu_has(&blame_menu, "Copy Commit Hash"));
    assert!(menu_has(&blame_menu, "Copy Short Hash"));
    assert!(menu_has(&blame_menu, "Copy Commit Summary"));
    assert!(menu_has(&blame_menu, "Hide Blame"));
    click_in(
        &ctx,
        &mut app,
        &blame_menu,
        "Copy Short Hash",
        1400.0,
        900.0,
    )
    .unwrap();
    assert_eq!(
        app.runtime.last_clipboard.as_ref().unwrap().text,
        expected_short
    );
    assert!(!expected_oid.is_empty());
}

#[test]
fn commit_pane_find_results_and_git_log_changed_files_menus() {
    let ctx = make_ctx();
    let (dir, _main_rs, _lib_rs, _ws) = make_git_project();
    let untracked = dir.path().join("temp_untracked.txt");
    fs::write(&untracked, "scratch\n").unwrap();

    let mut app = make_app(AppConfig::default());
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.refresh_git_state();

    // 1. Commit Pane: untracked file menu offers Stage File, Copy Relative Path, Delete File... (confirmed)
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.open_bottom_tw = None;
    let commit_menu = right_click_exact_left(&ctx, &mut app, "temp_untracked.txt", 340.0);
    for lbl in [
        "Stage File",
        "Copy Path",
        "Copy Relative Path",
        "Reveal in Project Panel",
        "Delete File...",
    ] {
        assert!(menu_has(&commit_menu, lbl), "commit menu missing '{lbl}'");
    }
    click_in(
        &ctx,
        &mut app,
        &commit_menu,
        "Delete File...",
        1400.0,
        900.0,
    )
    .unwrap();
    assert!(app.panels.project_tree.file_op_modal.is_some());
    assert!(
        untracked.exists(),
        "Delete File... must open confirmation modal first"
    );
    // Cancel modal via Escape
    let _ = send_key(&ctx, &mut app, Key::Escape, Modifiers::NONE, 1400.0, 900.0);
    assert!(app.panels.project_tree.file_op_modal.is_none());
    assert!(untracked.exists());

    // 2. Find Results: file header and match row menus
    app.panels.open_left_tw = None;
    app.panels.open_bottom_tw = Some(ToolWindowId::Find);
    app.panels.find_results.opts = SearchOptions {
        query: "helper".into(),
        ..Default::default()
    };
    let report = search_in_files_report(
        &SearchScope::Directory {
            path: dir.path().join("src"),
            recursive: true,
        },
        Some(dir.path()),
        "*.rs",
        &app.panels.find_results.opts,
        &HashMap::new(),
        100,
        None,
    )
    .unwrap();
    assert_eq!(report.matches.len(), 2);
    app.panels.find_results.matches = report.matches;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out_find = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let hdr_rect = find_text_rect_where(&out_find, "src/main.rs", |r| r.min.y > 400.0)
        .expect("find results file header");
    let hdr_menu = send_right_click(&ctx, &mut app, hdr_rect.center(), 1400.0, 900.0);
    assert!(menu_has(&hdr_menu, "Open File"));
    assert!(menu_has(&hdr_menu, "Exclude All in File"));
    click_in(
        &ctx,
        &mut app,
        &hdr_menu,
        "Exclude All in File",
        1400.0,
        900.0,
    )
    .unwrap();
    assert_eq!(app.panels.find_results.excluded.len(), 2);

    let match_rect = find_text_rect_where(&out_find, "fn helper()", |r| r.min.y > 400.0)
        .expect("find results match row");
    let match_menu = send_right_click(&ctx, &mut app, match_rect.center(), 1400.0, 900.0);
    for lbl in [
        "Open to the Side",
        "Copy Match Line",
        "Copy Path with Line",
        "Include All in File",
    ] {
        assert!(menu_has(&match_menu, lbl), "match menu missing '{lbl}'");
    }
    click_in(
        &ctx,
        &mut app,
        &match_menu,
        "Copy Path with Line",
        1400.0,
        900.0,
    )
    .unwrap();
    assert_eq!(
        app.runtime.last_clipboard.as_ref().unwrap().text,
        "src/main.rs:1"
    );

    // 3. Git Log: commit menu Copy Short Hash + Changed Files menu Copy Relative Path
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out_log = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let commit_rect = find_text_rect_where(&out_log, "Initial commit", |r| {
        r.min.x < 500.0 && r.min.y > 400.0
    })
    .expect("commit row in Git Log");
    let log_menu = send_right_click(&ctx, &mut app, commit_rect.center(), 1400.0, 900.0);
    assert!(menu_has(&log_menu, "Copy Short Hash"));
    assert!(menu_has(&log_menu, "Copy Commit Message"));
    click_in(
        &ctx,
        &mut app,
        &log_menu,
        "Copy Commit Message",
        1400.0,
        900.0,
    )
    .unwrap();
    assert!(app
        .runtime
        .last_clipboard
        .as_ref()
        .unwrap()
        .text
        .contains("Initial commit"));

    let chg_rect = find_text_rect_where(&out_log, "src/main.rs", |r| {
        r.min.x > 600.0 && r.min.y > 450.0
    })
    .expect("changed file row in Git Log details");
    let chg_menu = send_right_click(&ctx, &mut app, chg_rect.center(), 1400.0, 900.0);
    for lbl in [
        "Show Diff",
        "Compare with Local",
        "Open Revision",
        "Open Current File",
        "Show File History",
        "Copy Relative Path",
    ] {
        assert!(
            menu_has(&chg_menu, lbl),
            "git changed file menu missing '{lbl}'"
        );
    }
    click_in(
        &ctx,
        &mut app,
        &chg_menu,
        "Copy Relative Path",
        1400.0,
        900.0,
    )
    .unwrap();
    assert_eq!(
        app.runtime.last_clipboard.as_ref().unwrap().text,
        "src/main.rs"
    );
}

#[test]
fn image_viewer_and_markdown_preview_context_menus() {
    let ctx = make_ctx();
    let (dir, _main_rs, _lib_rs, _ws) = make_git_project();
    let svg_path = dir.path().join("logo.svg");
    fs::write(
        &svg_path,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\"><rect width=\"64\" height=\"64\" fill=\"red\"/></svg>",
    )
    .unwrap();
    let md_path = dir.path().join("doc.md");
    fs::write(
        &md_path,
        "See [Docs](https://example.com) here.\n\n```rust\nlet answer = 42;\n```\n\n![Pic](missing.png)\n",
    )
    .unwrap();

    let mut app = make_app(AppConfig::default());
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.panels.open_left_tw = None;

    // 1. SVG Image Viewer canvas menu (open with None, None so SVG defaults to Preview mode)
    app.open_file_at(&svg_path, None, None);
    let svg_bid = app.active_buffer_id().unwrap();
    for _ in 0..4 {
        let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
        if matches!(
            app.workspace
                .image_cache
                .entries
                .get(&svg_bid)
                .map(|e| &e.state),
            Some(crate::widgets::image_viewer::ImageLoadState::Ready(_))
        ) {
            break;
        }
    }
    let iv_menu = send_right_click(&ctx, &mut app, Pos2::new(500.0, 350.0), 1400.0, 900.0);
    for lbl in [
        "Copy Image",
        "Copy Path",
        "Copy Relative Path",
        "Zoom In",
        "Fit to Window",
        "Reveal in Project Panel",
        "Preview",
        "Split",
        "Code",
    ] {
        assert!(menu_has(&iv_menu, lbl), "image viewer menu missing '{lbl}'");
    }
    click_in(
        &ctx,
        &mut app,
        &iv_menu,
        "Copy Relative Path",
        1400.0,
        900.0,
    )
    .unwrap();
    assert_eq!(
        app.runtime.last_clipboard.as_ref().unwrap().text,
        "logo.svg"
    );
    if let Some(tab) = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
    {
        assert_eq!(tab.view.image_view.svg_mode, SvgViewMode::Preview);
    }

    // 2. Markdown Preview context menus: code block, link + Jump to Source Line, image path
    app.open_file_at(&md_path, Some(0), Some(0));
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.markdown_view.set_mode(MarkdownViewMode::Preview);
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out_md = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    let code_rect = find_text_rect_where(&out_md, "let answer", |r| r.min.y > 70.0)
        .expect("markdown code block");
    let code_menu = send_right_click(&ctx, &mut app, code_rect.center(), 1400.0, 900.0);
    assert!(menu_has(&code_menu, "Copy Code Block"));
    assert!(menu_has(&code_menu, "Jump to Source Line"));
    assert!(menu_has(&code_menu, "Copy Relative Path"));
    click_in(&ctx, &mut app, &code_menu, "Copy Code Block", 1400.0, 900.0).unwrap();
    assert!(app
        .runtime
        .last_clipboard
        .as_ref()
        .unwrap()
        .text
        .contains("let answer = 42;"));

    let link_rect =
        find_text_rect_where(&out_md, "Docs", |r| r.min.y > 70.0).expect("markdown link text");
    let link_menu = send_right_click(&ctx, &mut app, link_rect.center(), 1400.0, 900.0);
    assert!(menu_has(&link_menu, "Open Link"));
    assert!(menu_has(&link_menu, "Copy Link"));
    assert!(menu_has(&link_menu, "Jump to Source Line"));

    let img_rect = find_text_rect_where(&out_md, "missing.png", |r| r.min.y > 70.0)
        .expect("markdown image placeholder");
    let img_menu = send_right_click(&ctx, &mut app, img_rect.center(), 1400.0, 900.0);
    assert!(menu_has(&img_menu, "Copy Image Path"));
    assert!(menu_has(&img_menu, "Jump to Source Line"));
    click_in(&ctx, &mut app, &img_menu, "Copy Image Path", 1400.0, 900.0).unwrap();
    assert_eq!(
        app.runtime.last_clipboard.as_ref().unwrap().text,
        "missing.png"
    );
    let _ = Rect::ZERO;
}
