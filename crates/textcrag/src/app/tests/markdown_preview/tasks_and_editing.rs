use super::super::harness::*;
use super::set_active_md_mode;
use crate::app::*;
use crate::widgets::markdown_preview::MarkdownViewMode;
use crag_core::{ActionId, Caret, CaretSet};
use egui::Pos2;

#[test]
fn markdown_task_checkbox_toggles_undoably_and_respects_read_only() {
    let dir = TestTempDir::new();
    let md_path = dir.path().join("tasks.md");
    std::fs::write(&md_path, "# Tasks\n\n- [ ] Ship preview\n- [x] Done item\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&md_path, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);

    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let task_rect = find_text_rect(&out, "Ship preview").expect("task label");
    let cb_pos = Pos2::new(task_rect.min.x - 14.0, task_rect.center().y);
    let _ = send_click(&ctx, &mut app, cb_pos, 1400.0, 900.0);

    let after_check = app.workspace.vfs.get(bid).unwrap().text();
    assert!(
        after_check.contains("- [x] Ship preview"),
        "expected checkbox to toggle to [x], got:\n{after_check}"
    );
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Undo and Redo must work directly while still in pure Markdown Preview mode!
    app.execute_action(&ctx, ActionId::Undo);
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .text()
            .contains("- [ ] Ship preview"),
        "Undo in Preview mode should revert checkbox edit"
    );
    app.execute_action(&ctx, ActionId::Redo);
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .text()
            .contains("- [x] Ship preview"),
        "Redo in Preview mode should reapply checkbox edit"
    );

    // Read-only buffer refuses checkbox mutation
    app.workspace.vfs.get_mut(bid).unwrap().read_only = true;
    let _ = send_click(&ctx, &mut app, cb_pos, 1400.0, 900.0);
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .text()
            .contains("- [x] Ship preview"),
        "Read-only buffer must not mutate on checkbox click"
    );
}

/// M1 & M2 & M3 (P1):
/// - Loose-list checkboxes, nested/ordered/blockquoted tasks, and `[\t]` tab markers parse and
///   toggle properly via real clicks.
/// - Unicode characters + CRLF input before the clicked checkbox toggle cleanly.
/// - Originating tab's real multi-caret / non-zero `CaretSet` (including selections and column
///   mode) is preserved identically across checkbox click, Undo, and Redo.
/// - Stale `buffer_version` and mismatched `expected_checked` are cleanly rejected.
#[test]
fn m1_m2_m3_loose_and_tab_checkboxes_preserve_multi_carets_and_reject_stale_actions() {
    let dir = TestTempDir::new();
    let md_path = dir.path().join("loose_tasks.md");
    // Use CRLF line endings + multibyte Unicode (CJK & emoji) before checkboxes.
    let raw_crlf = "# 日本語 🚀 タスク\r\n\r\n\
- [ ] First loose task\r\n\r\n\
- [\t] Tab marker task\r\n\r\n\
1. [ ] Ordered task\r\n\r\n\
> - [ ] Blockquoted task\r\n\r\n\
Trailing anchor line for multi-caret selections.\r\n";
    std::fs::write(&md_path, raw_crlf).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = None;
    app.open_file_at(&md_path, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();
    let gid = app.workspace.active_group_id;

    // Install a non-trivial multi-caret CaretSet with selections and column_mode = true.
    let buf_len = app.workspace.vfs.get(bid).unwrap().len_chars();
    let real_carets = CaretSet::from_carets(
        vec![
            Caret::selection(buf_len - 25, buf_len - 18),
            Caret::point(buf_len - 5),
        ],
        1,
        true,
    );
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(gid)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = real_carets.clone();
    }
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);

    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. Click loose-list checkbox ("First loose task")
    let loose_rect = find_text_rect(&out, "First loose task").expect("loose task label");
    let _ = send_click(
        &ctx,
        &mut app,
        Pos2::new(loose_rect.min.x - 14.0, loose_rect.center().y),
        1400.0,
        900.0,
    );
    let txt_after_loose = app.workspace.vfs.get(bid).unwrap().text();
    assert!(
        txt_after_loose.contains("- [x] First loose task"),
        "loose-list checkbox must toggle to [x], got:\n{txt_after_loose}"
    );

    // M1: Multi-caret set must be preserved on the tab and across Undo + Redo!
    let carets_now = |a: &TextCragApp| {
        a.workspace
            .splits
            .find_group(gid)
            .and_then(|g| g.active_tab())
            .unwrap()
            .view
            .carets
            .clone()
    };
    assert_eq!(
        carets_now(&app),
        real_carets,
        "carets preserved after click"
    );

    app.execute_action(&ctx, ActionId::Undo);
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .text()
            .contains("- [ ] First loose task"),
        "Undo must revert loose checkbox"
    );
    assert_eq!(
        carets_now(&app),
        real_carets,
        "Undo of checkbox edit must preserve real multi-caret CaretSet"
    );

    app.execute_action(&ctx, ActionId::Redo);
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .text()
            .contains("- [x] First loose task"),
        "Redo must reapply loose checkbox"
    );
    assert_eq!(
        carets_now(&app),
        real_carets,
        "Redo of checkbox edit must preserve real multi-caret CaretSet"
    );

    // 2. Click `[\t]` tab-marker checkbox ("Tab marker task")
    let out2 = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let tab_rect = find_text_rect(&out2, "Tab marker task").expect("tab marker task label");
    let _ = send_click(
        &ctx,
        &mut app,
        Pos2::new(tab_rect.min.x - 14.0, tab_rect.center().y),
        1400.0,
        900.0,
    );
    let txt_after_tab = app.workspace.vfs.get(bid).unwrap().text();
    assert!(
        txt_after_tab.contains("- [x] Tab marker task"),
        "tab-whitespace [\\t] checkbox must toggle to [x], got:\n{txt_after_tab}"
    );

    // 3. Click ordered task and blockquoted task checkboxes
    let out3 = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let ord_rect = find_text_rect(&out3, "Ordered task").expect("ordered task label");
    let _ = send_click(
        &ctx,
        &mut app,
        Pos2::new(ord_rect.min.x - 14.0, ord_rect.center().y),
        1400.0,
        900.0,
    );
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .text()
            .contains("1. [x] Ordered task"),
        "ordered list checkbox must toggle to [x]"
    );

    let out4 = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let bq_rect = find_text_rect(&out4, "Blockquoted task").expect("blockquoted task label");
    let _ = send_click(
        &ctx,
        &mut app,
        Pos2::new(bq_rect.min.x - 14.0, bq_rect.center().y),
        1400.0,
        900.0,
    );
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .text()
            .contains("> - [x] Blockquoted task"),
        "blockquoted task checkbox must toggle to [x]"
    );

    // 4. M2: Reject stale buffer_version AND mismatched expected_checked cleanly
    let cur_text = app.workspace.vfs.get(bid).unwrap().text();
    let cur_ver = app.workspace.vfs.get(bid).unwrap().version;
    let marker_offset = cur_text
        .find("[x] First loose task")
        .expect("marker offset");

    // Stale version -> ignored
    app.toggle_markdown_task_checkbox(gid, bid, cur_ver.saturating_sub(1), marker_offset, 3, true);
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().version,
        cur_ver,
        "stale buffer_version must be rejected without mutation"
    );

    // Current version, wrong expected_checked (marker is [x] == true, pass false) -> ignored
    app.toggle_markdown_task_checkbox(gid, bid, cur_ver, marker_offset, 3, false);
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().version,
        cur_ver,
        "mismatched expected_checked must be rejected without mutation"
    );

    // Exact current version + matching expected_checked -> toggles back to [ ]
    app.toggle_markdown_task_checkbox(gid, bid, cur_ver, marker_offset, 3, true);
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .text()
            .contains("- [ ] First loose task"),
        "matching version + checked state must toggle back to [ ]"
    );
}
