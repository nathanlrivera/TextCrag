use super::harness::*;
use crate::app::split_canvas::SplitUiAction;
use crate::app::*;
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crag_core::{ActionId, FileEncoding, LineEnding};
use crag_vcs::{MergeResolution, PartialCommitFile, ThreeWayDocument};
use std::collections::HashSet;
use std::sync::atomic::Ordering;

#[test]
fn pending_merges_rejected_until_resolved_for_cli_and_git() {
    let ctx = crate::theme::test_egui_ctx();

    // 1. Standalone CLI merge scenario: conflict on `color` + independent incoming edit on `footer`
    let base = "top\ncolor=blue\ncontext one\ncontext two\nfooter=old\n";
    let local = "top\ncolor=green\ncontext one\ncontext two\nfooter=old\n";
    let remote = "top\ncolor=red\ncontext one\ncontext two\nfooter=new\n";

    let tmp = tempfile::tempdir().unwrap();
    let merged_out = tmp.path().join("merged.txt");
    let sentinel = "ORIGINAL_MERGED_CONTENT\n";
    std::fs::write(&merged_out, sentinel).unwrap();

    let mut cli_app = TextCragApp::new(None, None, None, true);
    let cli_flag = Arc::new(AtomicBool::new(false));
    cli_app.diff_merge.cli_merge_mode = true;
    cli_app.diff_merge.cli_merge_resolved = Some(Arc::clone(&cli_flag));
    let cli_doc = ThreeWayDocument::from_three_blobs(base, local, remote);
    let cli_mid = cli_app.open_merge_tab("merged.txt".into(), cli_doc, Some(merged_out.clone()));

    // With conflict and incoming edit pending, clicking "Save Resolved" must be rejected
    let _ = click_label(&ctx, &mut cli_app, "Save Resolved", 1400.0, 900.0);
    assert_eq!(std::fs::read_to_string(&merged_out).unwrap(), sentinel);
    assert!(!cli_flag.load(Ordering::Acquire));
    assert!(!cli_app.diff_merge.pending_cli_close);
    assert_eq!(cli_app.active_merge_tab_id(), Some(cli_mid));

    // Choosing only local color while incoming edit is still pending must still reject saving
    if let Some(m) = cli_app.diff_merge.merge_tabs.get_mut(&cli_mid) {
        let cid = m
            .doc
            .regions
            .iter()
            .find(|r| r.kind == crag_vcs::MergeRegionKind::Conflict)
            .unwrap()
            .id;
        m.doc.resolve_region(cid, MergeResolution::AcceptedLeft);
        m.center_buf
            .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
    }
    let _ = click_label(&ctx, &mut cli_app, "Save Resolved", 1400.0, 900.0);
    assert_eq!(std::fs::read_to_string(&merged_out).unwrap(), sentinel);
    assert!(!cli_flag.load(Ordering::Acquire));
    assert_eq!(cli_app.active_merge_tab_id(), Some(cli_mid));

    // Apply the independent incoming edit, then Save Resolved succeeds with color=green & footer=new
    assert!(click_label(
        &ctx,
        &mut cli_app,
        "Apply Non-Conflicting Changes",
        1400.0,
        900.0,
    ));
    assert!(click_label(
        &ctx,
        &mut cli_app,
        "Save Resolved",
        1400.0,
        900.0
    ));
    assert!(cli_flag.load(Ordering::Acquire));
    assert!(cli_app.runtime.allow_immediate_close);
    assert!(cli_app.active_merge_tab_id().is_none());
    let cli_saved = std::fs::read_to_string(&merged_out).unwrap();
    assert!(cli_saved.contains("color=green"));
    assert!(cli_saved.contains("footer=new"));
    assert!(!cli_saved.contains("color=blue"));
    assert!(!cli_saved.contains("footer=old"));

    // 2. Git resolver scenario: unmerged index entries and working file remain intact on rejection
    let (dir, _, _, ws) = make_git_project();
    let cfg_path = dir.path().join("settings.ini");
    std::fs::write(&cfg_path, base).unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "settings.ini".into(),
            selected_hunks: None,
        }],
        "base settings",
        false,
    )
    .unwrap();
    let main_branch = ws.current_branch();
    ws.create_branch("incoming", None, true).unwrap();
    std::fs::write(&cfg_path, remote).unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "settings.ini".into(),
            selected_hunks: None,
        }],
        "incoming edits",
        false,
    )
    .unwrap();
    ws.checkout_branch(&main_branch).unwrap();
    std::fs::write(&cfg_path, local).unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "settings.ini".into(),
            selected_hunks: None,
        }],
        "local edits",
        false,
    )
    .unwrap();
    let conflicts = ws.merge_branch("incoming").unwrap();
    assert!(conflicts.iter().any(|c| c == "settings.ini"));
    let conflict_before = std::fs::read_to_string(&cfg_path).unwrap();

    let mut git_app = TextCragApp::new(None, None, None, true);
    git_app.open_project_folder(dir.path().to_path_buf(), true);
    let git_doc = ws.load_three_way_conflict("settings.ini").unwrap();
    let git_mid = git_app.open_merge_tab("settings.ini".into(), git_doc, None);

    // Attempt to resolve while pending -> working file and Git unmerged index remain intact
    let _ = click_label(&ctx, &mut git_app, "Apply & Mark Resolved", 1400.0, 900.0);
    assert_eq!(std::fs::read_to_string(&cfg_path).unwrap(), conflict_before);
    assert_eq!(git_app.active_merge_tab_id(), Some(git_mid));
    assert!(
        ws.changed_files()
            .iter()
            .any(|f| f.rel_path == "settings.ini" && f.status == FileVcsStatus::Conflicted),
        "Git index must keep unmerged conflict entries intact after rejected resolve"
    );

    // Choose local color and apply incoming edit -> Apply & Mark Resolved stages color=green & footer=new
    if let Some(m) = git_app.diff_merge.merge_tabs.get_mut(&git_mid) {
        let cid = m
            .doc
            .regions
            .iter()
            .find(|r| r.kind == crag_vcs::MergeRegionKind::Conflict)
            .unwrap()
            .id;
        m.doc.resolve_region(cid, MergeResolution::AcceptedLeft);
        m.center_buf
            .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
    }
    assert!(click_label(
        &ctx,
        &mut git_app,
        "Apply Non-Conflicting Changes",
        1400.0,
        900.0,
    ));
    assert!(click_label(
        &ctx,
        &mut git_app,
        "Apply & Mark Resolved",
        1400.0,
        900.0,
    ));
    assert!(git_app.active_merge_tab_id().is_none());
    let git_saved = std::fs::read_to_string(&cfg_path).unwrap();
    assert!(git_saved.contains("color=green"));
    assert!(git_saved.contains("footer=new"));
    assert!(
        !ws.changed_files()
            .iter()
            .any(|f| f.rel_path == "settings.ini" && f.status == FileVcsStatus::Conflicted),
        "resolved file should no longer have unmerged index entries"
    );
}

#[test]
fn committing_one_file_leaves_unchecked_draft_dirty() {
    let ctx = crate::theme::test_egui_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();

    let cfg = AppConfig {
        auto_save_on_focus_loss: false,
        auto_save_idle_enabled: false,
        keymap_onboarded: true,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);

    // Open both files; modify main.rs on disk (will be committed) and make an unsaved draft in lib.rs
    let lib_disk_before = std::fs::read_to_string(&lib_rs).unwrap();
    app.open_file_at(&lib_rs, Some(0), Some(0));
    let lib_bid = app.active_buffer_id().unwrap();
    app.open_file_at(&main_rs, Some(0), Some(0));
    std::fs::write(&main_rs, "fn main() { println!(\"committed\"); }\n").unwrap();

    // Unsaved edit in lib.rs in memory (with Auto-Save OFF)
    if let Some(b) = app.workspace.vfs.get_mut(lib_bid) {
        let mut cs = CaretSet::single(0);
        let _ = crag_core::edit_ops::insert_text(b, &mut cs, "// UNSAVED DRAFT\n", false);
    }
    assert!(app.workspace.vfs.get(lib_bid).unwrap().is_dirty());

    // Open Commit panel, refresh Git state, leave lib.rs unchecked, check only src/main.rs
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.refresh_git_state();
    app.panels.commit_pane.set_all_checked(false);
    let main_entry = app
        .panels
        .commit_pane
        .files
        .iter()
        .find(|f| f.rel_path == "src/main.rs")
        .cloned()
        .expect("src/main.rs should be listed in Commit pane");
    app.panels.commit_pane.set_entry_checked(&main_entry, true);
    app.panels.commit_pane.message = "Commit main only".into();

    assert!(click_label(&ctx, &mut app, "Commit", 1400.0, 900.0));

    // Unchecked draft lib.rs MUST stay dirty in memory and untouched on disk!
    assert!(
        app.workspace.vfs.get(lib_bid).unwrap().is_dirty(),
        "unchecked draft must stay dirty when Auto-Save is off"
    );
    assert_eq!(
        std::fs::read_to_string(&lib_rs).unwrap(),
        lib_disk_before,
        "unchecked draft must not be flushed to disk when committing another file"
    );
    assert!(ws
        .head_commit_info()
        .is_some_and(|(_, m)| m.contains("Commit main only")));
}

#[test]
fn split_unsplit_stale_diff_apply_and_compare_clipboard_regressions() {
    let ctx = crate::theme::test_egui_ctx();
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

    // Bug 01: Unsplit preserves exclusive dirty tab in surviving pane
    let tmp = tempfile::tempdir().unwrap();
    let left_file = tmp.path().join("left.txt");
    let right_file = tmp.path().join("right.txt");
    std::fs::write(&left_file, "left\n").unwrap();
    std::fs::write(&right_file, "orig\n").unwrap();
    let mut app = make_app();
    app.open_file_at(&left_file, None, None);
    app.execute_action(&ctx, ActionId::SplitRight);
    app.open_file_at(&right_file, None, None);
    // Close the cloned left_file tab in the right pane so right_file is exclusively in right pane
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        g.tabs
            .retain(|t| t.buffer_id() == app.workspace.vfs.id_for_path(&right_file));
        g.active_index = 0;
    }
    let right_bid = app.active_buffer_id().unwrap();
    buf_prepend(app.workspace.vfs.get_mut(right_bid).unwrap(), "draft ");
    assert!(app.workspace.vfs.get(right_bid).unwrap().is_dirty());
    app.execute_action(&ctx, ActionId::Unsplit);
    assert!(
        app.workspace.splits.contains_buffer(right_bid),
        "Unsplit must keep exclusive dirty buffer open in surviving pane"
    );
    assert!(app.workspace.vfs.get(right_bid).unwrap().is_dirty());
    assert_eq!(
        app.workspace.vfs.get(right_bid).unwrap().text(),
        "draft orig\n"
    );

    // Bug 02: Applying stale diff preserves non-overlapping regular-editor save AND opens 3-way merge on overlap
    let stale_f = tmp.path().join("two_lines.txt");
    std::fs::write(&stale_f, "line1\nline2\n").unwrap();
    app.open_file_at(&stale_f, None, None);
    let stale_bid = app.active_buffer_id().unwrap();
    app.sync_clipboard_push(ClipboardPayload::plain("clip\n".into()));
    app.execute_action(&ctx, ActionId::CompareWithClipboard);
    let stale_did = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| match t.kind {
            TabKind::Diff(id) => Some(id),
            _ => None,
        })
        .unwrap();
    // Edit line 1 on the diff file side
    {
        let d = app.diff_merge.diff_tabs.get_mut(&stale_did).unwrap();
        let mut cs = CaretSet::single(0);
        d.right_buf.replace_all_text("line1 diff\nline2\n", &mut cs);
    }
    // Switch to regular tab, edit line 2, and save
    app.open_file_at(&stale_f, None, None);
    {
        let b = app.workspace.vfs.get_mut(stale_bid).unwrap();
        let mut cs = CaretSet::single(0);
        b.replace_all_text("line1\nline2 editor\n", &mut cs);
    }
    app.execute_action(&ctx, ActionId::Save);
    assert!(!app.workspace.vfs.get(stale_bid).unwrap().is_dirty());
    // Apply diff changes -> both edits preserved & regular tab stays clean
    let new_diff_txt = app
        .diff_merge
        .diff_tabs
        .get(&stale_did)
        .unwrap()
        .right_buf
        .text();
    app.apply_diff_changes(stale_did, stale_f.clone(), new_diff_txt);
    assert_eq!(
        std::fs::read_to_string(&stale_f).unwrap(),
        "line1 diff\nline2 editor\n"
    );
    assert_eq!(
        app.workspace.vfs.get(stale_bid).unwrap().text(),
        "line1 diff\nline2 editor\n"
    );
    assert!(!app.workspace.vfs.get(stale_bid).unwrap().is_dirty());

    // Overlapping edit on line 1 opens 3-way merge instead of silently overwriting
    {
        let d = app.diff_merge.diff_tabs.get_mut(&stale_did).unwrap();
        let mut cs = CaretSet::single(0);
        d.right_buf
            .replace_all_text("line1 from_diff\nline2 editor\n", &mut cs);
    }
    {
        let b = app.workspace.vfs.get_mut(stale_bid).unwrap();
        let mut cs = CaretSet::single(0);
        b.replace_all_text("line1 from_editor\nline2 editor\n", &mut cs);
    }
    app.execute_action(&ctx, ActionId::Save);
    let conflict_txt = app
        .diff_merge
        .diff_tabs
        .get(&stale_did)
        .unwrap()
        .right_buf
        .text();
    app.apply_diff_changes(stale_did, stale_f.clone(), conflict_txt);
    assert_eq!(
        std::fs::read_to_string(&stale_f).unwrap(),
        "line1 from_editor\nline2 editor\n",
        "conflicting stale diff apply must not overwrite disk"
    );
    assert!(
        !app.diff_merge.merge_tabs.is_empty(),
        "conflicting stale diff apply must surface a 3-way merge tab"
    );

    // Bug 03: Same-named files in different directories get distinct Compare with Clipboard tabs
    let nested_dir = tmp.path().join("nested");
    std::fs::create_dir_all(&nested_dir).unwrap();
    let u1 = tmp.path().join("unique.txt");
    let u2 = nested_dir.join("unique.txt");
    std::fs::write(&u1, "root unique\n").unwrap();
    std::fs::write(&u2, "nested unique\n").unwrap();
    let mut app3 = make_app();
    app3.open_file_at(&u1, None, None);
    app3.execute_action(&ctx, ActionId::CompareWithClipboard);
    let did_u1 = app3
        .workspace
        .splits
        .find_group(app3.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| match t.kind {
            TabKind::Diff(id) => Some(id),
            _ => None,
        })
        .unwrap();
    {
        let d = app3.diff_merge.diff_tabs.get_mut(&did_u1).unwrap();
        let mut cs = CaretSet::single(0);
        d.right_buf.replace_all_text("root pending edit\n", &mut cs);
    }
    app3.open_file_at(&u2, None, None);
    app3.execute_action(&ctx, ActionId::CompareWithClipboard);
    let did_u2 = app3
        .workspace
        .splits
        .find_group(app3.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| match t.kind {
            TabKind::Diff(id) => Some(id),
            _ => None,
        })
        .unwrap();
    assert_ne!(
        did_u1, did_u2,
        "nested/unique.txt must open a separate diff tab"
    );
    assert_eq!(
        app3.diff_merge
            .diff_tabs
            .get(&did_u2)
            .unwrap()
            .right_buf
            .text(),
        "nested unique\n"
    );
    assert_eq!(
        app3.diff_merge
            .diff_tabs
            .get(&did_u1)
            .unwrap()
            .right_buf
            .text(),
        "root pending edit\n"
    );
    {
        let d = app3.diff_merge.diff_tabs.get_mut(&did_u2).unwrap();
        let mut cs = CaretSet::single(0);
        d.right_buf.replace_all_text("nested applied\n", &mut cs);
    }
    let u2_new = app3
        .diff_merge
        .diff_tabs
        .get(&did_u2)
        .unwrap()
        .right_buf
        .text();
    app3.apply_diff_changes(did_u2, u2.clone(), u2_new);
    assert_eq!(std::fs::read_to_string(&u2).unwrap(), "nested applied\n");
    assert_eq!(std::fs::read_to_string(&u1).unwrap(), "root unique\n");

    // Bug 06 & Bug 21: UTF-16 BE with BOM + CRLF stays byte-identical on untouched Apply Changes,
    // preserves UTF-16 BE + CRLF on edited Apply Changes, and leaves regular tab clean!
    let utf16_f = tmp.path().join("utf16be.txt");
    let orig_bytes = FileEncoding::Utf16Be.encode("alpha\r\nbeta\r\n");
    std::fs::write(&utf16_f, &orig_bytes).unwrap();
    let mut app6 = make_app();
    app6.open_file_at(&utf16_f, None, None);
    let u16_bid = app6.active_buffer_id().unwrap();
    assert_eq!(
        app6.workspace.vfs.get(u16_bid).unwrap().encoding,
        FileEncoding::Utf16Be
    );
    assert_eq!(
        app6.workspace.vfs.get(u16_bid).unwrap().line_ending,
        LineEnding::CrLf
    );
    app6.execute_action(&ctx, ActionId::CompareWithClipboard);
    let did_u16 = app6
        .workspace
        .splits
        .find_group(app6.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| match t.kind {
            TabKind::Diff(id) => Some(id),
            _ => None,
        })
        .unwrap();
    let untouched = app6
        .diff_merge
        .diff_tabs
        .get(&did_u16)
        .unwrap()
        .right_buf
        .text();
    app6.apply_diff_changes(did_u16, utf16_f.clone(), untouched);
    assert_eq!(
        std::fs::read(&utf16_f).unwrap(),
        orig_bytes,
        "untouched Apply Changes must leave UTF-16 BE + BOM + CRLF file byte-for-byte identical"
    );

    // Now edit in diff and Apply Changes -> preserves UTF-16 BE + BOM + CRLF AND regular tab is clean (Bug 21)
    {
        let d = app6.diff_merge.diff_tabs.get_mut(&did_u16).unwrap();
        let mut cs = CaretSet::single(0);
        d.right_buf.replace_all_text("alpha2\nbeta\n", &mut cs);
    }
    let edited_u16 = app6
        .diff_merge
        .diff_tabs
        .get(&did_u16)
        .unwrap()
        .right_buf
        .text();
    app6.apply_diff_changes(did_u16, utf16_f.clone(), edited_u16);
    assert_eq!(
        std::fs::read(&utf16_f).unwrap(),
        FileEncoding::Utf16Be.encode("alpha2\r\nbeta\r\n")
    );
    assert!(
        !app6.workspace.vfs.get(u16_bid).unwrap().is_dirty(),
        "regular editor tab must be clean after successful diff apply"
    );
    // Closing the regular tab must NOT trigger PendingCloseAction
    app6.open_file_at(&utf16_f, None, None);
    app6.execute_action(&ctx, ActionId::CloseTab);
    assert!(app6.modals.pending_close.is_none());

    // Bug 07: Session restore preserves current disk UTF-16 BE + CRLF for a previously clean UTF-8/LF tab
    let sess_f = tmp.path().join("keys.txt");
    std::fs::write(&sess_f, "old utf8\n").unwrap();
    let mut app7 = make_app();
    app7.open_file_at(&sess_f, None, None);
    assert!(!app7
        .workspace
        .vfs
        .get(app7.active_buffer_id().unwrap())
        .unwrap()
        .is_dirty());
    let session = app7.capture_session();
    // Externally replace with UTF-16 BE + CRLF while closed
    let ext_u16 = FileEncoding::Utf16Be.encode("new utf16\r\nline2\r\n");
    std::fs::write(&sess_f, &ext_u16).unwrap();
    let mut app7_re = make_app();
    app7_re.restore_session(session);
    let r_bid = app7_re.active_buffer_id().unwrap();
    let r_buf = app7_re.workspace.vfs.get(r_bid).unwrap();
    assert!(
        !r_buf.is_dirty(),
        "clean tab must reopen clean with disk format"
    );
    assert_eq!(r_buf.encoding, FileEncoding::Utf16Be);
    assert_eq!(r_buf.line_ending, LineEnding::CrLf);
    app7_re.execute_action(&ctx, ActionId::Save);
    assert_eq!(std::fs::read(&sess_f).unwrap(), ext_u16);
}

#[test]
fn merge_draft_safety_two_file_diff_and_save_all_diff_regressions() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);

    // Bug 05: resolve_merge_tab refuses to overwrite unsaved draft in ordinary open editor
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(main_bid).unwrap(),
        "// unsaved draft\n",
    );
    assert!(app.workspace.vfs.get(main_bid).unwrap().is_dirty());
    let mut clean_doc = ThreeWayDocument::from_three_blobs("a\n", "b\n", "c\n");
    let cid = clean_doc
        .regions
        .iter()
        .find(|r| r.kind == crag_vcs::MergeRegionKind::Conflict)
        .unwrap()
        .id;
    clean_doc.resolve_region(cid, MergeResolution::AcceptedLeft);
    let mid_guard = app.open_merge_tab("src/main.rs".into(), clean_doc, Some(main_rs.clone()));
    assert!(
        !app.resolve_merge_tab(
            mid_guard,
            "src/main.rs".into(),
            Some(main_rs.clone()),
            "b\n".into()
        ),
        "resolve_merge_tab must block when open ordinary editor has unsaved edits"
    );
    assert!(app.diff_merge.merge_tabs.contains_key(&mid_guard));
    assert!(app
        .workspace
        .vfs
        .get(main_bid)
        .unwrap()
        .text()
        .starts_with("// unsaved draft"));
    app.close_merge_tab_without_prompt(mid_guard);

    // Bug 29: ActionId::Undo and ActionId::Redo work inside editable 3-way merge center pane
    let merge_doc = ThreeWayDocument::from_three_blobs("base\n", "ours\n", "theirs\n");
    let mid_undo = app.open_merge_tab("undo_merge.rs".into(), merge_doc, None);
    {
        let m = app.diff_merge.merge_tabs.get_mut(&mid_undo).unwrap();
        m.center_buf.apply_transaction(
            vec![crag_core::TextEdit {
                start: 0,
                removed: String::new(),
                inserted: "EDITED ".into(),
            }],
            CaretSet::single(0),
            CaretSet::single(7),
            crag_core::UndoGroupKind::Typing,
        );
        assert_eq!(m.center_buf.text(), "EDITED base\n");
    }
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(
        app.diff_merge.merge_tabs[&mid_undo].center_buf.text(),
        "base\n"
    );
    app.execute_action(&ctx, ActionId::Redo);
    assert_eq!(
        app.diff_merge.merge_tabs[&mid_undo].center_buf.text(),
        "EDITED base\n"
    );
    app.close_merge_tab_without_prompt(mid_undo);

    // Bug 07: open_compare_file_with_editor loads live unsaved buffer (not stale disk)
    let other_f = dir.path().join("other.txt");
    std::fs::write(&other_f, "disk_other\n").unwrap();
    app.open_file_at(&other_f, Some(0), Some(0));
    let other_bid = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(other_bid).unwrap(),
        "DRAFT_OTHER\n",
    );
    app.open_file_at(&lib_rs, Some(0), Some(0));
    app.open_compare_file_with_editor(&other_f);
    let cmp_did = app.active_diff_tab_id().unwrap();
    assert!(
        app.diff_merge.diff_tabs[&cmp_did]
            .left_buf
            .text()
            .starts_with("DRAFT_OTHER\n"),
        "Compare File with Editor must load live unsaved buffer content"
    );

    // Bug 08: Editing BOTH sides of a two-file comparison saves BOTH files cleanly
    let f_left = dir.path().join("both_left.txt");
    let f_right = dir.path().join("both_right.txt");
    std::fs::write(&f_left, "left_orig\n").unwrap();
    std::fs::write(&f_right, "right_orig\n").unwrap();
    let both_did = app.open_compare_files(&f_left, &f_right);
    buf_prepend(
        &mut app
            .diff_merge
            .diff_tabs
            .get_mut(&both_did)
            .unwrap()
            .left_buf,
        "L_",
    );
    buf_prepend(
        &mut app
            .diff_merge
            .diff_tabs
            .get_mut(&both_did)
            .unwrap()
            .right_buf,
        "R_",
    );
    let pending = app.diff_merge.diff_tabs[&both_did].collect_pending_saves();
    assert_eq!(pending.len(), 2);
    for (p, txt) in pending {
        assert!(app.apply_diff_changes(both_did, p, txt));
    }
    assert_eq!(std::fs::read_to_string(&f_left).unwrap(), "L_left_orig\n");
    assert_eq!(std::fs::read_to_string(&f_right).unwrap(), "R_right_orig\n");
    assert!(!app.diff_merge.diff_tabs[&both_did].is_dirty());

    // Bug 16: Renaming a file remaps open diff targets so Apply writes to new path, not old path
    let f_old = dir.path().join("before_rename.txt");
    let f_new = dir.path().join("after_rename.txt");
    std::fs::write(&f_old, "orig_body\n").unwrap();
    let ren_did = app.open_compare_files(&f_old, &f_right);
    buf_prepend(
        &mut app.diff_merge.diff_tabs.get_mut(&ren_did).unwrap().left_buf,
        "REN_",
    );
    std::fs::rename(&f_old, &f_new).unwrap();
    app.rename_diff_and_merge_paths(&f_old, &f_new);
    let ren_pending = app.diff_merge.diff_tabs[&ren_did].collect_pending_saves();
    assert_eq!(ren_pending.len(), 1);
    assert_eq!(
        crag_core::canonicalize_loose(&ren_pending[0].0),
        crag_core::canonicalize_loose(&f_new)
    );
    assert!(app.apply_diff_changes(ren_did, ren_pending[0].0.clone(), ren_pending[0].1.clone()));
    assert!(
        !f_old.exists(),
        "Apply after rename must NOT recreate old path"
    );
    assert_eq!(std::fs::read_to_string(&f_new).unwrap(), "REN_orig_body\n");

    // Bug 22: ActionId::SaveAll saves edits in an INACTIVE diff tab
    buf_prepend(
        &mut app.diff_merge.diff_tabs.get_mut(&ren_did).unwrap().left_buf,
        "INACTIVE_",
    );
    assert!(app.diff_merge.diff_tabs[&ren_did].is_dirty());
    app.open_file_at(&lib_rs, Some(0), Some(0)); // make ren_did INACTIVE
    assert!(app.active_diff_tab_id().is_none());
    app.execute_action(&ctx, ActionId::SaveAll);
    assert!(!app.diff_merge.diff_tabs[&ren_did].is_dirty());
    assert_eq!(
        std::fs::read_to_string(&f_new).unwrap(),
        "INACTIVE_REN_orig_body\n"
    );

    // Bug 09: Auto-Save enabled still guards normal OS exit when a diff tab is dirty
    buf_prepend(
        &mut app.diff_merge.diff_tabs.get_mut(&ren_did).unwrap().left_buf,
        "EXIT_",
    );
    app.cfg.auto_save_idle_enabled = true;
    app.runtime.allow_immediate_close = false;
    app.modals.pending_close = None;
    let mut close_raw = make_raw(1200.0, 800.0);
    close_raw
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    let _ = run_frame(&ctx, &mut app, close_raw);
    assert!(
        matches!(
            app.modals.pending_close,
            Some(PendingCloseAction::ExitApp { .. })
        ),
        "Auto-Save must NOT allow normal exit to discard a dirty comparison"
    );
    app.modals.pending_close = None;
    app.cfg.auto_save_idle_enabled = false;

    // Bug 17 & Bug 19: Previewing a closed mixed-EOL file in FindInFiles does NOT count it as an
    // open editor in OpenFiles scope AND closed-file Replace preserves its mixed CRLF/LF!
    let closed_mixed = dir.path().join("closed_mixed.txt");
    std::fs::write(&closed_mixed, "a\r\nb target\r\nc\nd\n").unwrap();
    // Simulate FindInFiles preview loading the closed file into VFS without an editor tab
    let preview_bid = app.workspace.vfs.open_file(&closed_mixed).unwrap();
    assert!(!app.workspace.splits.contains_buffer(preview_bid));
    let open_ids = app.open_editor_buffer_ids();
    assert!(!open_ids.contains(&preview_bid));
    app.modals.find_in_files.scope_tab =
        crate::popups::find_in_files_dialog::FindInFilesScopeTab::OpenFiles;
    app.modals.find_in_files.opts.query = "target".into();
    app.modals.find_in_files.recompute_with_open_ids(
        app.workspace.project_root.as_deref(),
        &app.workspace.vfs,
        &HashSet::new(),
        Some(&open_ids),
    );
    assert!(
        app.modals.find_in_files.matches.is_empty(),
        "preview-only buffer must NOT appear in Open Files search scope"
    );
    app.modals.find_in_files.scope_tab =
        crate::popups::find_in_files_dialog::FindInFilesScopeTab::InProject;
    app.modals.find_in_files.recompute_with_open_ids(
        app.workspace.project_root.as_deref(),
        &app.workspace.vfs,
        &HashSet::new(),
        Some(&open_ids),
    );
    let matches_clone = app.modals.find_in_files.matches.clone();
    let opts_clone = app.modals.find_in_files.opts.clone();
    app.execute_multi_file_replace(&matches_clone, &HashSet::new(), &opts_clone, "DONE");
    assert_eq!(
        std::fs::read(&closed_mixed).unwrap(),
        b"a\r\nb DONE\r\nc\nd\n",
        "closed-file replace must preserve mixed CRLF/LF even if previewed in VFS"
    );

    // Bug 27: Explicitly selecting an older commit in Git Log survives refresh after a new commit
    app.refresh_git_state();
    assert!(!app.panels.git_log_pane.rows.is_empty());
    let first_oid = app.panels.git_log_pane.rows[0].oid.clone();
    app.panels.git_log_pane.selected_idx = 0;
    app.panels.git_log_pane.selected_oid = Some(first_oid.clone());
    std::fs::write(&lib_rs, "pub fn alpha_fn() -> i32 { 777 }\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "src/lib.rs".into(),
            selected_hunks: None,
        }],
        "New commit on top",
        false,
    )
    .unwrap();
    app.refresh_git_state();
    assert_eq!(
        app.panels.git_log_pane.rows[app.panels.git_log_pane.selected_idx].oid, first_oid,
        "refreshing Git Log must keep explicitly selected commit OID active"
    );

    // Bug 33 & Bug 34: Read-only JSON blocks line-ending change, encoding conversion, and JSON format
    let ro_json = dir.path().join("locked.json");
    std::fs::write(&ro_json, "{\"b\":1,\"a\":2}\r\n").unwrap();
    app.open_file_at(&ro_json, Some(0), Some(0));
    let jbid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(jbid).unwrap().read_only = true;
    app.request_set_line_ending(jbid, LineEnding::Lf);
    assert_eq!(
        app.workspace.vfs.get(jbid).unwrap().line_ending,
        LineEnding::CrLf
    );
    app.request_convert_encoding(jbid, FileEncoding::Utf8Bom);
    assert_eq!(
        app.workspace.vfs.get(jbid).unwrap().encoding,
        FileEncoding::Utf8
    );
    app.execute_action(&ctx, ActionId::FormatJson);
    assert!(
        app.runtime.status_msg.contains("read-only"),
        "FormatJson on read-only file must report read-only, got: {}",
        app.runtime.status_msg
    );
    app.execute_action(&ctx, ActionId::MinifyJson);
    assert!(app.runtime.status_msg.contains("read-only"));
    app.execute_action(&ctx, ActionId::SortJsonKeys);
    assert!(app.runtime.status_msg.contains("read-only"));
}

#[test]
fn conflict_overwrite_and_rollback_hunk_guards() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let ws = GitWorkspace::init_repo(tmp.path()).unwrap();
    for (k, v) in [
        ("user.name", "Crag Tester"),
        ("user.email", "tester@textcrag.local"),
    ] {
        assert!(git_cmd()
            .args(["config", k, v])
            .current_dir(tmp.path())
            .output()
            .unwrap()
            .status
            .success());
    }
    let f = tmp.path().join("a.txt");
    std::fs::write(&f, "line1\nold\nline3\n").unwrap();
    ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "a.txt".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "base",
        false,
    )
    .unwrap();

    // 1. Overwrite Disk detects post-conflict V2 edits, preserves V2 + local draft, then succeeds with V2 snapshot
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
    app.open_project_folder(tmp.path().to_path_buf(), true);
    app.open_file_at(&f, None, None);
    let bid = app.active_buffer_id().unwrap();
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "// local draft\n");

    std::fs::write(&f, "external_v1\n").unwrap();
    let mut carets = app.collect_carets_map();
    let _ = app.workspace.vfs.poll_external_changes(&mut carets);
    assert!(app.workspace.vfs.has_conflict(bid));
    let v1_snap = app
        .workspace
        .vfs
        .conflict_for(bid)
        .unwrap()
        .disk_snapshot
        .clone();

    std::fs::write(&f, "external_v2_newer\n").unwrap();
    app.resolve_conflict_overwrite(bid, &v1_snap);
    assert!(app.workspace.vfs.has_conflict(bid));
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "external_v2_newer\n");
    assert!(app
        .workspace
        .vfs
        .get(bid)
        .unwrap()
        .text()
        .starts_with("// local draft\n"));

    let v2_snap = app
        .workspace
        .vfs
        .conflict_for(bid)
        .unwrap()
        .disk_snapshot
        .clone();
    app.resolve_conflict_overwrite(bid, &v2_snap);
    assert!(!app.workspace.vfs.has_conflict(bid));
    assert_eq!(
        std::fs::read_to_string(&f).unwrap(),
        "// local draft\nline1\nold\nline3\n"
    );

    // Reset clean file to working modification `old` -> `new` for RollbackDiffHunk checks
    std::fs::write(&f, "line1\nnew\nline3\n").unwrap();
    let mut cs = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .reload_from_disk(&mut cs)
        .unwrap();

    let head_txt = "line1\nold\nline3\n";
    let work_txt = "line1\nnew\nline3\n";
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some(format!("git_head:{}", f.display())),
        tab_title: "Diff: a.txt".into(),
        tooltip: "Git Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: head_txt,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "a.txt".into(),
            text: work_txt,
            editable: true,
        },
        target_right_path: Some(f.clone()),
    });
    let diff =
        crag_vcs::compute_diff_with_options(head_txt, work_txt, crag_vcs::DiffOptions::default());
    let sel = crag_vcs::HunkSelection::from_diff_hunk(
        head_txt,
        work_txt,
        &diff.hunks[diff.changed_indices[0]],
    );
    let mut disp = Vec::new();

    // (a) Dirty editor buffer prevents RollbackDiffHunk and preserves draft + disk
    buf_prepend(app.workspace.vfs.get_mut(bid).unwrap(), "// unsaved edit\n");
    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did, f.clone(), sel.clone()),
        &mut disp,
    );
    assert!(app.runtime.status_msg.contains("unsaved changes"));
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "line1\nnew\nline3\n");
    assert!(app
        .workspace
        .vfs
        .get(bid)
        .unwrap()
        .text()
        .starts_with("// unsaved edit\n"));

    // Reload clean buffer so next guard checks stale diff snapshot
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .reload_from_disk(&mut cs)
        .unwrap();

    // (b) Stale diff snapshot vs external disk edit V2 fails and preserves V2
    std::fs::write(&f, "line1\nexternal_v2\nline3\n").unwrap();
    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did, f.clone(), sel.clone()),
        &mut disp,
    );
    assert!(app.runtime.status_msg.contains("Revert hunk failed"));
    assert_eq!(
        std::fs::read_to_string(&f).unwrap(),
        "line1\nexternal_v2\nline3\n"
    );

    // (c) Failed write (read-only file) preserves buffer/diff state and reports failure
    app.workspace.vfs.clear_conflict(bid);
    std::fs::write(&f, "line1\nnew\nline3\n").unwrap();
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .reload_from_disk(&mut cs)
        .unwrap();
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.right_buf
            .replace_all_text("line1\nnew\nline3\n", &mut d.right_view.carets);
        d.target_right_disk_snapshot = crag_core::DiskSnapshot::capture_from_path(&f)
            .ok()
            .flatten();
        d.mark_saved();
    }
    let orig_perms = std::fs::metadata(&f).unwrap().permissions();
    let mut perms = orig_perms.clone();
    perms.set_readonly(true);
    std::fs::set_permissions(&f, perms).unwrap();

    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did, f.clone(), sel),
        &mut disp,
    );
    let _ = std::fs::set_permissions(&f, orig_perms);

    assert!(app.runtime.status_msg.contains("Revert hunk failed"));
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "line1\nnew\nline3\n");
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        "line1\nnew\nline3\n"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
}

#[test]
fn merge_locked_and_deleted_destination_require_review_and_preserve_external_changes() {
    use crate::popups::diff_and_merge::{MergeDestinationWarningKind, MergeTabState};
    use crag_core::ExpectedDiskState;

    let tmp = tempfile::tempdir().unwrap();

    // 1. Locked standalone destination (capture fails at merge open) -> unlock + external edit
    //    -> Save refuses, keeps resolution open -> review -> second external edit -> approve still rejects
    //    -> re-review + approve writes resolved text cleanly.
    let locked_dest = tmp.path().join("locked_merge.txt");
    std::fs::write(&locked_dest, "initial_locked\n").unwrap();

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

    let unlock = lock_path_unreadable(&locked_dest);
    let mid_locked = app.open_merge_tab(
        "locked_merge.txt".into(),
        ThreeWayDocument::from_three_blobs(
            "resolved_locked\n",
            "resolved_locked\n",
            "resolved_locked\n",
        ),
        Some(locked_dest.clone()),
    );
    unlock();

    {
        let m = app.diff_merge.merge_tabs.get(&mid_locked).unwrap();
        assert!(m.can_resolve());
        assert!(
            matches!(
                m.expected_output_disk_state,
                Some(ExpectedDiskState::CaptureFailed(_))
            ),
            "locked destination must record CaptureFailed, got: {:?}",
            m.expected_output_disk_state
        );
        assert!(matches!(
            m.destination_warning.as_ref().map(|w| &w.kind),
            Some(MergeDestinationWarningKind::CaptureFailed(_))
        ));
    }

    std::fs::write(&locked_dest, "external_edit_after_unlock\n").unwrap();
    assert!(!app.resolve_merge_tab(
        mid_locked,
        "locked_merge.txt".into(),
        Some(locked_dest.clone()),
        "resolved_locked\n".into(),
    ));
    assert!(app.runtime.status_msg.contains("Merge save failed:"));
    assert_eq!(
        std::fs::read_to_string(&locked_dest).unwrap(),
        "external_edit_after_unlock\n"
    );
    assert!(app.diff_merge.merge_tabs.contains_key(&mid_locked));
    assert_eq!(
        app.diff_merge
            .merge_tabs
            .get(&mid_locked)
            .unwrap()
            .center_buf
            .text(),
        "resolved_locked\n"
    );

    // Explicitly review the now-readable destination -> ExternalChange warning presented
    assert!(app.review_merge_destination(mid_locked));
    assert!(matches!(
        app.diff_merge
            .merge_tabs
            .get(&mid_locked)
            .unwrap()
            .destination_warning
            .as_ref()
            .map(|w| &w.kind),
        Some(MergeDestinationWarningKind::ExternalChange {
            observed: ExpectedDiskState::Snapshot(_),
            ..
        })
    ));

    // A second external edit arriving after review must STILL be rejected on explicit approve
    std::fs::write(&locked_dest, "second_external_edit\n").unwrap();
    assert!(!app.approve_merge_destination_and_resolve(
        mid_locked,
        "locked_merge.txt".into(),
        Some(locked_dest.clone()),
        "resolved_locked\n".into(),
    ));
    assert_eq!(
        std::fs::read_to_string(&locked_dest).unwrap(),
        "second_external_edit\n"
    );
    assert!(app.diff_merge.merge_tabs.contains_key(&mid_locked));

    // Re-review and approve writes the resolution and closes the merge tab
    assert!(app.review_merge_destination(mid_locked));
    assert!(app.approve_merge_destination_and_resolve(
        mid_locked,
        "locked_merge.txt".into(),
        Some(locked_dest.clone()),
        "resolved_locked\n".into(),
    ));
    assert!(!app.diff_merge.merge_tabs.contains_key(&mid_locked));
    assert_eq!(
        std::fs::read_to_string(&locked_dest).unwrap(),
        "resolved_locked\n"
    );

    // 2. Existing destination deleted while merge is open -> Save refuses (not recreated),
    //    keeps merge resolution available, and explicit approve recreates it.
    let deleted_dest = tmp.path().join("deleted_while_open.txt");
    std::fs::write(&deleted_dest, "pre_delete\n").unwrap();
    let mid_del = app.open_merge_tab(
        "deleted_while_open.txt".into(),
        ThreeWayDocument::from_three_blobs(
            "recreated_resolution\n",
            "recreated_resolution\n",
            "recreated_resolution\n",
        ),
        Some(deleted_dest.clone()),
    );
    assert!(matches!(
        app.diff_merge
            .merge_tabs
            .get(&mid_del)
            .unwrap()
            .expected_output_disk_state,
        Some(ExpectedDiskState::Snapshot(_))
    ));
    std::fs::remove_file(&deleted_dest).unwrap();

    assert!(!app.resolve_merge_tab(
        mid_del,
        "deleted_while_open.txt".into(),
        Some(deleted_dest.clone()),
        "recreated_resolution\n".into(),
    ));
    assert!(
        !deleted_dest.exists(),
        "deleted destination must not be silently recreated"
    );
    assert!(app.diff_merge.merge_tabs.contains_key(&mid_del));
    assert!(matches!(
        app.diff_merge
            .merge_tabs
            .get(&mid_del)
            .unwrap()
            .destination_warning
            .as_ref()
            .map(|w| &w.kind),
        Some(MergeDestinationWarningKind::ExternalChange {
            observed: ExpectedDiskState::Missing,
            ..
        })
    ));

    assert!(app.approve_merge_destination_and_resolve(
        mid_del,
        "deleted_while_open.txt".into(),
        Some(deleted_dest.clone()),
        "recreated_resolution\n".into(),
    ));
    assert_eq!(
        std::fs::read_to_string(&deleted_dest).unwrap(),
        "recreated_resolution\n"
    );
    assert!(!app.diff_merge.merge_tabs.contains_key(&mid_del));

    // 3. Repository conflict resolution with locked destination at merge open
    let repo_dir = tmp.path().join("locked_merge_repo");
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
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        "base",
        false,
    )
    .unwrap();
    let main_br = ws.current_branch();
    ws.create_branch("side", None, true).unwrap();
    std::fs::write(&conf_file, "theirs\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        "theirs",
        false,
    )
    .unwrap();
    ws.checkout_branch(&main_br).unwrap();
    std::fs::write(&conf_file, "ours\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        "ours",
        false,
    )
    .unwrap();
    assert_eq!(
        ws.merge_branch("side").unwrap(),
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
    let unlock_repo = lock_path_unreadable(&conf_file);
    let mid_repo_locked = git_app.open_merge_tab(
        "conf.txt".into(),
        ThreeWayDocument::from_three_blobs("merged_repo\n", "merged_repo\n", "merged_repo\n"),
        None,
    );
    unlock_repo();
    assert!(matches!(
        git_app
            .diff_merge
            .merge_tabs
            .get(&mid_repo_locked)
            .unwrap()
            .expected_output_disk_state,
        Some(ExpectedDiskState::CaptureFailed(_))
    ));
    std::fs::write(&conf_file, "repo_external_edit\n").unwrap();
    assert!(!git_app.resolve_merge_tab(
        mid_repo_locked,
        "conf.txt".into(),
        None,
        "merged_repo\n".into(),
    ));
    assert_eq!(
        std::fs::read_to_string(&conf_file).unwrap(),
        "repo_external_edit\n"
    );
    assert!(git_app.diff_merge.merge_tabs.contains_key(&mid_repo_locked));
    // Verify MergeTabState warning fields compile cleanly
    let _check_type: Option<&MergeTabState> = git_app.diff_merge.merge_tabs.get(&mid_repo_locked);
}
