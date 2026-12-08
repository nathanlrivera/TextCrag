use super::harness::*;
use crate::app::*;
use crate::tool_windows::project_tree::FileOpModal;
use crag_core::{ActionId, FileEncoding, LineEnding};
use egui::Key;
use std::time::{Duration, Instant};

#[test]
fn edit_after_save_and_undo_prompts_on_close() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("undo_repro.txt");
    std::fs::write(&f, "").unwrap();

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

    // Type 'x', save, undo, type 'y'
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut r_x = make_raw(1280.0, 800.0);
    r_x.events.push(egui::Event::Text("x".into()));
    let _ = run_frame(&ctx, &mut app, r_x);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "x");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    app.execute_action(&ctx, ActionId::Save);
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "x");

    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    let mut r_y = make_raw(1280.0, 800.0);
    r_y.events.push(egui::Event::Text("y".into()));
    let _ = run_frame(&ctx, &mut app, r_y);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "y");
    assert!(
        app.workspace.vfs.get(bid).unwrap().is_dirty(),
        "typing 'y' after save+undo must stay dirty"
    );

    // Attempting to close the tab must prompt for unsaved changes instead of silently discarding 'y'
    let gid = app.workspace.active_group_id;
    let tab_idx = app.workspace.splits.find_group(gid).unwrap().active_index;
    app.request_close_tab(gid, tab_idx);
    assert!(
        app.modals.pending_close.is_some(),
        "closing tab with post-undo edit must show unsaved-changes prompt"
    );
    assert!(
        app.workspace
            .splits
            .find_group(gid)
            .unwrap()
            .active_tab()
            .is_some(),
        "tab must stay open while prompt is active"
    );
}

#[test]
fn renaming_folder_remaps_open_descendant_and_saves_to_new_path() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dest_dir = root.join("dest");
    std::fs::create_dir_all(&dest_dir).unwrap();
    let file_old = dest_dir.join("relocated.txt");
    std::fs::write(&file_old, "initial\n").unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(root.to_path_buf(), true);
    app.open_file_at(&file_old, None, None);
    let bid = app.active_buffer_id().unwrap();

    // Make an unsaved edit
    let mut carets = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("edited_after_folder_rename\n", &mut carets);
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Open Project panel and rename `dest` -> `renamed-dest`
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    app.panels.project_tree.selected = vec![dest_dir.clone()];
    app.panels.project_tree.file_op_modal = Some(FileOpModal::Rename {
        target: dest_dir.clone(),
        new_name: "renamed-dest".into(),
    });
    let mut r_enter = make_raw(1280.0, 800.0);
    r_enter.events.push(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_enter);

    let renamed_dir = root.join("renamed-dest");
    let file_new = crag_core::canonicalize_loose(&renamed_dir.join("relocated.txt"));
    assert!(!dest_dir.exists(), "old folder must no longer exist");
    assert!(renamed_dir.exists(), "renamed folder must exist");
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().path.as_deref(),
        Some(file_new.as_path()),
        "open descendant buffer must point to renamed-dest/relocated.txt"
    );
    assert!(
        app.workspace.vfs.get(bid).unwrap().is_dirty(),
        "unsaved edit must be preserved across folder rename"
    );

    // Press Ctrl+S -> must write to renamed-dest/relocated.txt and NOT recreate dest/
    app.execute_action(&ctx, ActionId::Save);
    assert!(
        !dest_dir.exists(),
        "saving after folder rename must NOT recreate the old folder"
    );
    assert_eq!(
        std::fs::read_to_string(renamed_dir.join("relocated.txt")).unwrap(),
        "edited_after_folder_rename\n"
    );
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
}

#[test]
fn lossy_encoding_convert_and_save_prompt_and_sync_editor() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("currency.txt");
    std::fs::write(&f, "café €").unwrap();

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
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Utf8
    );

    // 1. Convert to ISO-8859-1 must detect unrepresentable '€' and prompt
    app.request_convert_encoding(bid, FileEncoding::Iso8859_1);
    assert!(matches!(
        app.modals.pending_encoding_action,
        Some(PendingEncodingAction::ConvertLossy {
            target_encoding: FileEncoding::Iso8859_1,
            ..
        })
    ));
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Utf8
    );

    // Cancel keeps UTF-8 and original text
    assert!(click_label(&ctx, &mut app, "Cancel", 1280.0, 800.0));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Utf8
    );
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café €");

    // Confirm "Convert & Replace with '?'" updates editor text to match disk representation
    app.request_convert_encoding(bid, FileEncoding::Iso8859_1);
    assert!(click_label(
        &ctx,
        &mut app,
        "Convert & Replace with '?'",
        1280.0,
        800.0
    ));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Iso8859_1
    );
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café ?");

    // Save writes ISO-8859-1 bytes matching the editor, and reopening matches
    app.execute_action(&ctx, ActionId::Save);
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(std::fs::read(&f).unwrap(), b"caf\xe9 ?");

    // 2. SaveLossy path: editing '€' into an ISO-8859-1 buffer prompts on Save
    let mut carets = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("café €", &mut carets);
    app.execute_action(&ctx, ActionId::Save);
    assert!(matches!(
        app.modals.pending_encoding_action,
        Some(PendingEncodingAction::SaveLossy {
            encoding: FileEncoding::Iso8859_1,
            ..
        })
    ));
    // Disk still untouched until user decides
    assert_eq!(std::fs::read(&f).unwrap(), b"caf\xe9 ?");

    // Cancel leaves disk and buffer unchanged
    assert!(click_label(&ctx, &mut app, "Cancel", 1280.0, 800.0));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café €");

    // "Replace with '?' & Save" syncs editor to "café ?" and saves ISO-8859-1
    app.execute_action(&ctx, ActionId::Save);
    assert!(click_label(
        &ctx,
        &mut app,
        "Replace with '?' & Save",
        1280.0,
        800.0
    ));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café ?");
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(std::fs::read(&f).unwrap(), b"caf\xe9 ?");

    // "Save as UTF-8" switches encoding to UTF-8 and preserves '€' losslessly
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("café €", &mut carets);
    app.execute_action(&ctx, ActionId::Save);
    assert!(click_label(&ctx, &mut app, "Save as UTF-8", 1280.0, 800.0));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Utf8
    );
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café €");
    assert_eq!(std::fs::read(&f).unwrap(), "café €".as_bytes());
}

#[test]
fn dirty_reload_with_encoding_prompts_before_discarding() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("win1252.txt");
    std::fs::write(&f, b"caf\xe9 \x80").unwrap();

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
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café €");

    // Make an unsaved edit
    let mut carets = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("unsaved draft", &mut carets);
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Reload as Windows-1252 on a dirty buffer must prompt instead of immediately replacing
    app.request_reload_with_encoding(bid, FileEncoding::Windows1252);
    assert!(matches!(
        app.modals.pending_encoding_action,
        Some(PendingEncodingAction::ReloadDirty {
            encoding: FileEncoding::Windows1252,
            ..
        })
    ));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "unsaved draft");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Cancel preserves the draft
    assert!(click_label(&ctx, &mut app, "Cancel", 1280.0, 800.0));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "unsaved draft");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Confirming "Reload & Discard" reloads from disk and clears dirty state
    app.request_reload_with_encoding(bid, FileEncoding::Windows1252);
    assert!(click_label(
        &ctx,
        &mut app,
        "Reload & Discard",
        1280.0,
        800.0
    ));
    assert!(app.modals.pending_encoding_action.is_none());
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "café €");
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
}

#[test]
fn undo_keeps_dirty_while_line_ending_conversion_pending() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("wide.txt");
    std::fs::write(&f, "alpha\r\nbeta\r\n").unwrap();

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
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().line_ending,
        LineEnding::CrLf
    );

    // Type one character, convert CRLF -> LF, then Ctrl+Z
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut raw_t = make_raw(1280.0, 800.0);
    raw_t.events.push(egui::Event::Text("Q".into()));
    let _ = run_frame(&ctx, &mut app, raw_t);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .set_line_ending(LineEnding::Lf);
    app.execute_action(&ctx, ActionId::Undo);

    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "alpha\nbeta\n");
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().line_ending,
        LineEnding::Lf
    );
    assert!(
        app.workspace.vfs.get(bid).unwrap().is_dirty(),
        "tab must stay dirty when LF conversion is still pending after Undo"
    );

    // Closing tab must prompt instead of silently dropping the LF conversion
    let gid = app.workspace.active_group_id;
    let tab_idx = app.workspace.splits.find_group(gid).unwrap().active_index;
    app.request_close_tab(gid, tab_idx);
    assert!(app.modals.pending_close.is_some());
    app.modals.pending_close = None;

    // Saving writes LF to disk and clears dirty state
    app.execute_action(&ctx, ActionId::Save);
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());
    assert_eq!(std::fs::read(&f).unwrap(), b"alpha\nbeta\n");
}

#[test]
fn save_as_applies_destination_editorconfig_on_first_write() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("start.txt");
    let dest_dir = tmp.path().join("destination");
    std::fs::create_dir_all(&dest_dir).unwrap();
    std::fs::write(&src, "x").unwrap();
    std::fs::write(
        dest_dir.join(".editorconfig"),
        "root = true\n[*.txt]\ncharset = utf-8-bom\nend_of_line = crlf\ninsert_final_newline = true\n",
    )
    .unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_file_at(&src, None, None);
    let bid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(bid).unwrap().line_ending = LineEnding::Lf;
    app.workspace.vfs.get_mut(bid).unwrap().encoding = FileEncoding::Utf8;

    let dest = dest_dir.join("saved.txt");
    app.runtime.dialog_path_queue.push_back(dest.clone());
    app.execute_action(&ctx, ActionId::SaveAs);

    assert_eq!(
        std::fs::read(&dest).unwrap(),
        b"\xEF\xBB\xBFx\r\n",
        "first Save As write must apply destination .editorconfig charset, CRLF, and final newline"
    );
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().encoding,
        FileEncoding::Utf8Bom
    );
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().line_ending,
        LineEnding::CrLf
    );
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Second save produces identical bytes
    app.execute_action(&ctx, ActionId::Save);
    assert_eq!(std::fs::read(&dest).unwrap(), b"\xEF\xBB\xBFx\r\n");
}

#[test]
fn followed_log_close_save_and_bomless_utf16_save() {
    use std::io::Write as _;

    let ctx = crate::theme::test_egui_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ..AppConfig::default()
    };

    // 1. Bug #11 full UI flow: Follow Tail ON, Auto-Save OFF, edit line 1, append externally,
    // poll frame -> NO "File changed on disk" conflict banner, both edits visible, tab dirty,
    // Ctrl+F4 -> Save writes BOTH line 1 local draft AND externally appended line to disk!
    let log_path = tmp.path().join("app.log");
    std::fs::write(&log_path, "first\r\nsecond\r\n").unwrap();

    let mut app = TextCragApp::new_with_config(cfg.clone(), None, None, None, true);
    app.open_file_at(&log_path, Some(0), Some(5));
    let log_bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    assert!(app.workspace.vfs.get(log_bid).unwrap().follow_tail);

    // Edit line 1 in the editor ("first" -> "first manualdraft")
    if let Some(b) = app.workspace.vfs.get_mut(log_bid) {
        let mut cs = CaretSet::single(5);
        let _ = crag_core::edit_ops::insert_text(b, &mut cs, " manualdraft", false);
    }
    assert!(app.workspace.vfs.get(log_bid).unwrap().is_dirty());

    // External process appends a line
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .unwrap();
        f.write_all(b"third_external\r\n").unwrap();
    }

    // Trigger FS poll frame (like idle 250ms Follow Tail tick)
    app.runtime.last_fs_poll = Instant::now() - Duration::from_secs(1);
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));

    assert!(
        app.workspace.vfs.conflicts().is_empty(),
        "pure tail append on dirty followed log must not raise a disk conflict"
    );
    assert_eq!(
        app.workspace.vfs.get(log_bid).unwrap().text(),
        "first manualdraft\nsecond\nthird_external\n"
    );
    assert!(app.workspace.vfs.get(log_bid).unwrap().is_dirty());

    // Press Ctrl+F4 (CloseTab) -> Unsaved Changes modal -> click Save
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(
        app.modals.pending_close.is_some(),
        "closing dirty followed log must prompt to save"
    );
    assert!(
        click_label(&ctx, &mut app, "Save", 1280.0, 800.0),
        "must click Save in unsaved-changes dialog"
    );
    assert!(app.modals.pending_close.is_none());
    assert_eq!(
        std::fs::read(&log_path).unwrap(),
        b"first manualdraft\r\nsecond\r\nthird_external\r\n",
        "Save on close must preserve both the local line-1 edit and externally appended line"
    );

    // 1b. Immediate Ctrl+F4 -> Save BEFORE any poll frame runs after external append
    let log2 = tmp.path().join("immediate.log");
    std::fs::write(&log2, "alpha\r\n").unwrap();
    app.open_file_at(&log2, Some(0), Some(5));
    let log2_bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::ToggleFollowTail);
    if let Some(b) = app.workspace.vfs.get_mut(log2_bid) {
        let mut cs = CaretSet::single(5);
        let _ = crag_core::edit_ops::insert_text(b, &mut cs, " draft", false);
    }
    {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&log2)
            .unwrap();
        f.write_all(b"beta_fast\r\n").unwrap();
    }
    // Keep last_fs_poll recent so run_frame does NOT poll before clicking Save
    app.runtime.last_fs_poll = Instant::now();
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_some());
    assert!(click_label(&ctx, &mut app, "Save", 1280.0, 800.0));
    assert_eq!(
        std::fs::read(&log2).unwrap(),
        b"alpha draft\r\nbeta_fast\r\n",
        "Save must flush pending follow-tail appends even before the periodic poll tick"
    );

    // 2. Untouched 32-byte BOM-less UTF-16 LE file Ctrl+S must NOT add FF FE BOM
    let u16_dir = tmp.path().join("utf16_nobom_ui");
    std::fs::create_dir_all(&u16_dir).unwrap();
    std::fs::write(
        u16_dir.join(".editorconfig"),
        "root = true\n[*.txt]\ncharset = utf-16le\n",
    )
    .unwrap();
    let u16_path = u16_dir.join("note.txt");
    let orig_32 = FileEncoding::Utf16Le.encode_with_bom("hello world 123\n", false);
    assert_eq!(orig_32.len(), 32);
    assert!(!orig_32.starts_with(&[0xFF, 0xFE]));
    std::fs::write(&u16_path, &orig_32).unwrap();

    let mut app2 = TextCragApp::new_with_config(cfg, None, None, None, true);
    app2.open_file_at(&u16_path, Some(0), Some(0));
    let u16_bid = app2.active_buffer_id().unwrap();
    assert_eq!(
        app2.workspace.vfs.get(u16_bid).unwrap().encoding,
        FileEncoding::Utf16Le
    );
    assert!(!app2.workspace.vfs.get(u16_bid).unwrap().utf16_bom);

    // Press Ctrl+S untouched -> file must remain exact 32 bytes with NO FF FE BOM
    app2.execute_action(&ctx, ActionId::Save);
    let after_untouched = std::fs::read(&u16_path).unwrap();
    assert_eq!(
        after_untouched.len(),
        32,
        "Ctrl+S on untouched 32-byte BOM-less UTF-16 LE must not grow to 34 bytes"
    );
    assert!(!after_untouched.starts_with(&[0xFF, 0xFE]));
    assert_eq!(after_untouched, orig_32);

    // Edit and press Ctrl+S -> still BOM-less UTF-16 LE
    if let Some(b) = app2.workspace.vfs.get_mut(u16_bid) {
        let mut cs = CaretSet::single(0);
        let _ = crag_core::edit_ops::insert_text(b, &mut cs, "!", false);
    }
    app2.execute_action(&ctx, ActionId::Save);
    let after_edited = std::fs::read(&u16_path).unwrap();
    assert_eq!(after_edited.len(), 34);
    assert!(!after_edited.starts_with(&[0xFF, 0xFE]));
    assert_eq!(
        after_edited,
        FileEncoding::Utf16Le.encode_with_bom("!hello world 123\n", false)
    );
}

#[test]
fn dirty_tab_close_guards_with_autosave_on() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let file_auto = tmp.path().join("auto_close.rs");
    let file_fail = tmp.path().join("conflict_close.rs");
    let file_split = tmp.path().join("split_close.rs");
    std::fs::write(&file_auto, "initial_auto\n").unwrap();
    std::fs::write(&file_fail, "initial_fail\n").unwrap();
    std::fs::write(&file_split, "initial_split\n").unwrap();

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
    app.cfg.auto_save_idle_enabled = true;
    app.cfg.auto_save_on_focus_loss = true;
    app.cfg.ensure_final_newline = false;

    // (a) Edit followed immediately by closing last tab with autosave ON -> saves to disk & closes
    app.open_file_at(&file_auto, None, None);
    let bid_auto = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_auto).unwrap(),
        "// saved_on_close\n",
    );
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_none());
    assert!(app.workspace.vfs.get(bid_auto).is_none());
    assert_eq!(
        std::fs::read_to_string(&file_auto).unwrap(),
        "// saved_on_close\ninitial_auto\n"
    );

    // (b) Untitled draft closed with autosave ON -> keeps buffer alive in VFS until explicit Don't Save
    app.execute_action(&ctx, ActionId::NewFile);
    let bid_untitled = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_untitled).unwrap(),
        "untitled draft data",
    );
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_some());
    assert!(app.workspace.vfs.get(bid_untitled).is_some());
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_u = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_u, "Don't Save", 1200.0, 800.0).is_some());
    assert!(app.modals.pending_close.is_none());
    assert!(app.workspace.vfs.get(bid_untitled).is_none());

    // (c) Failed save on close (external disk change before close) -> keeps tab & dirty buffer alive!
    app.open_file_at(&file_fail, None, None);
    let bid_fail = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_fail).unwrap(),
        "// unsaved local\n",
    );
    std::fs::write(&file_fail, "external_disk_v1\n").unwrap();
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_some());
    assert_eq!(app.active_buffer_id(), Some(bid_fail));
    assert!(app.workspace.vfs.get(bid_fail).unwrap().is_dirty());
    assert_eq!(
        std::fs::read_to_string(&file_fail).unwrap(),
        "external_disk_v1\n"
    );

    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_c = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_c, "Cancel", 1200.0, 800.0).is_some());
    assert!(app.modals.pending_close.is_none());
    assert!(app.workspace.vfs.get(bid_fail).is_some());
    app.execute_action(&ctx, ActionId::CloseTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_d = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(click_in(&ctx, &mut app, &f_d, "Don't Save", 1200.0, 800.0).is_some());
    assert!(app.workspace.vfs.get(bid_fail).is_none());

    // (d) Closing one split when dirty buffer remains visible in another split keeps buffer alive and dirty
    app.cfg.auto_save_idle_enabled = false;
    app.cfg.auto_save_on_focus_loss = false;
    app.open_file_at(&file_split, None, None);
    let bid_split = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_split).unwrap(),
        "// in two splits\n",
    );
    app.execute_action(&ctx, ActionId::SplitRight);
    assert_eq!(app.workspace.splits.count_tabs_for_buffer(bid_split), 2);
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.modals.pending_close.is_none());
    assert_eq!(app.workspace.splits.count_tabs_for_buffer(bid_split), 1);
    assert!(app
        .workspace
        .vfs
        .get(bid_split)
        .is_some_and(TextBuffer::is_dirty));
}
