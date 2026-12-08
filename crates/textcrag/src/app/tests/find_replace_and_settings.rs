use super::harness::*;
use crate::app::split_canvas::SplitUiAction;
use crate::app::*;
use crag_core::ActionId;
use egui::Key;
use std::collections::HashSet;

#[test]
fn settings_dialog_ok_and_apply_persist_config_to_disk() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let cfg_path = tmp.path().join("settings.toml");

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            show_whitespaces: false,
            soft_wrap: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        false,
    );
    app.runtime.test_persistence_dir = Some(tmp.path().to_path_buf());
    app.save_config();
    assert!(!AppConfig::load_from_path(&cfg_path).show_whitespaces);

    // 1. Apply persists live config edits to disk while keeping the dialog open.
    app.execute_action(&ctx, ActionId::Settings);
    assert!(app.modals.settings_dialog.open);
    // Render one frame so SettingsDialog captures its initial backup_cfg before edits.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    app.cfg.show_whitespaces = true;
    assert!(click_label(&ctx, &mut app, "Apply", 1400.0, 900.0));
    assert!(app.modals.settings_dialog.open);
    assert!(app.cfg.show_whitespaces);
    assert!(
        AppConfig::load_from_path(&cfg_path).show_whitespaces,
        "clicking Apply in Settings must persist AppConfig to disk"
    );

    // 2. OK persists subsequent edits to disk and closes the dialog.
    app.cfg.soft_wrap = true;
    assert!(click_label(&ctx, &mut app, "OK", 1400.0, 900.0));
    assert!(!app.modals.settings_dialog.open);
    assert!(app.cfg.soft_wrap);
    let persisted = AppConfig::load_from_path(&cfg_path);
    assert!(persisted.show_whitespaces);
    assert!(
        persisted.soft_wrap,
        "clicking OK in Settings must persist AppConfig to disk"
    );
}

#[test]
fn close_project_clears_vcs_panel_and_modal_caches() {
    let ctx = make_ctx();
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();

    // Populate VCS, panel, and modal git caches.
    app.vcs.cached_branch = Some("master".into());
    app.vcs
        .head_blob_cache
        .insert(main_rs.clone(), Some("head".into()));
    app.vcs
        .vcs_statuses
        .insert(main_rs.clone(), FileVcsStatus::Modified);
    app.vcs
        .staged_hunks_cache
        .insert(bid, Arc::new(HashSet::from([0])));
    app.vcs
        .blame_cache
        .insert(main_rs.clone(), Vec::new().into());
    app.vcs.blame_versions.insert(main_rs.clone(), (1, 3));
    app.panels.project_tree.selected.push(main_rs.clone());
    app.panels.git_log_pane.rows = ws
        .commit_graph(&crag_vcs::LogFilter::default(), 10)
        .unwrap();
    assert!(!app.panels.git_log_pane.rows.is_empty());
    app.modals
        .branches_popup
        .branches
        .push(crag_vcs::BranchInfo {
            name: "master".into(),
            is_head: true,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        });
    app.modals.push_dialog.branch = "master".into();
    app.modals
        .push_dialog
        .outgoing
        .push(app.panels.git_log_pane.rows[0].clone());
    app.modals.stash_dialog.entries.push(crag_vcs::StashEntry {
        index: 0,
        oid: "deadbeef".into(),
        message: "wip".into(),
    });
    assert!(app.workspace.workspace_index.file_count() > 0);

    app.execute_action(&ctx, ActionId::CloseProject);

    assert!(app.workspace.project_root.is_none());
    assert!(app.vcs.git.is_none());
    assert!(app.vcs.cached_branch.is_none());
    assert!(app.vcs.head_blob_cache.is_empty());
    assert!(app.vcs.vcs_statuses.is_empty());
    assert!(app.vcs.gutter_hunk_cache.is_empty());
    assert!(app.vcs.staged_hunks_cache.is_empty());
    assert!(app.vcs.blame_cache.is_empty());
    assert!(app.vcs.blame_versions.is_empty());
    assert!(app.panels.project_tree.selected.is_empty());
    assert!(app.panels.project_tree.expanded.is_empty());
    assert!(app.panels.commit_pane.files.is_empty());
    assert!(app.panels.git_log_pane.rows.is_empty());
    assert!(app.modals.branches_popup.branches.is_empty());
    assert!(app.modals.push_dialog.outgoing.is_empty());
    assert!(app.modals.stash_dialog.entries.is_empty());
    assert_eq!(app.workspace.workspace_index.file_count(), 0);
}

#[test]
fn git_log_pane_ref_modals_block_shortcuts_and_render_foreground() {
    let ctx = make_ctx();
    let (dir, main_rs, _lib_rs, _ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);

    assert!(!app.panels.git_log_pane.has_open_modal());
    assert!(!app.any_modal_open());

    let gid = app.workspace.active_group_id;
    let initial_tabs = app.workspace.splits.find_group(gid).unwrap().tabs.len();

    // 1. New Branch modal sets has_open_modal(), blocks global shortcuts, and uses Order::Foreground.
    app.panels.git_log_pane.modal_new_branch_oid = Some("1234567890abcdef".into());
    assert!(app.panels.git_log_pane.has_open_modal());
    assert!(app.any_modal_open());
    let _ = send_key(&ctx, &mut app, Key::N, egui::Modifiers::CTRL, 1400.0, 900.0);
    assert_eq!(
        app.workspace.splits.find_group(gid).unwrap().tabs.len(),
        initial_tabs,
        "Ctrl+N must be blocked while GitLogPane New Branch modal is open"
    );
    let has_foreground_window = ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .any(|id| id.order == egui::Order::Foreground)
    });
    assert!(
        has_foreground_window,
        "GitLogPane ref modal must render on egui::Order::Foreground"
    );

    // 2. New Tag modal also reports has_open_modal() and any_modal_open().
    app.panels.git_log_pane.modal_new_branch_oid = None;
    app.panels.git_log_pane.modal_new_tag_oid = Some("fedcba0987654321".into());
    assert!(app.panels.git_log_pane.has_open_modal());
    assert!(app.any_modal_open());
    let _ = send_key(&ctx, &mut app, Key::N, egui::Modifiers::CTRL, 1400.0, 900.0);
    assert_eq!(
        app.workspace.splits.find_group(gid).unwrap().tabs.len(),
        initial_tabs
    );
}

#[test]
#[allow(clippy::permissions_set_readonly_false)]
fn replace_in_files_skips_readonly_open_and_closed_files() {
    let tmp = tempfile::tempdir().unwrap();
    let open_ro = tmp.path().join("open_ro.txt");
    let closed_ro = tmp.path().join("closed_ro.txt");
    std::fs::write(&open_ro, "token one\ntoken two\n").unwrap();
    std::fs::write(&closed_ro, "token three\n").unwrap();

    // Set OS ReadOnly attribute on the closed file
    let orig_perms = std::fs::metadata(&closed_ro).unwrap().permissions();
    let mut ro_perms = orig_perms.clone();
    ro_perms.set_readonly(true);
    std::fs::set_permissions(&closed_ro, ro_perms).unwrap();

    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(tmp.path().to_path_buf(), true);
    app.open_file_at(&open_ro, None, None);
    let open_bid = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(open_bid).unwrap().read_only = true;

    let opts = crag_search::SearchOptions {
        query: "token".into(),
        ..Default::default()
    };
    let open_map: HashMap<PathBuf, String> = app
        .workspace
        .vfs
        .iter()
        .filter_map(|(_, b)| b.path.clone().map(|p| (p, b.text())))
        .collect();
    let matches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &open_map,
        100,
        Some(crag_syntax::analyze_document),
    )
    .unwrap();
    assert_eq!(matches.len(), 3);

    app.execute_multi_file_replace(&matches, &HashSet::new(), &opts, "REPLACED");

    // Restore writable permissions before assertions/cleanup so TempDir can remove the file on Windows
    let mut rw_perms = std::fs::metadata(&closed_ro).unwrap().permissions();
    rw_perms.set_readonly(false);
    std::fs::set_permissions(&closed_ro, rw_perms).unwrap();

    assert!(
        app.runtime
            .status_msg
            .contains("Replaced 0 occurrence(s) across 0 file(s)"),
        "status must count only successful writes, got: {}",
        app.runtime.status_msg
    );
    assert!(
        app.runtime.status_msg.contains("skipped 2 file(s)"),
        "status must report skipped count, got: {}",
        app.runtime.status_msg
    );
    assert!(
        app.runtime.status_msg.contains("open_ro.txt")
            && app.runtime.status_msg.contains("closed_ro.txt"),
        "status must identify skipped files, got: {}",
        app.runtime.status_msg
    );
    assert_eq!(
        app.workspace.vfs.get(open_bid).unwrap().text(),
        "token one\ntoken two\n"
    );
    assert_eq!(
        std::fs::read_to_string(&open_ro).unwrap(),
        "token one\ntoken two\n"
    );
    assert_eq!(
        std::fs::read_to_string(&closed_ro).unwrap(),
        "token three\n"
    );
}

#[test]
fn replace_in_files_preserves_unrelated_unsaved_draft_when_autosave_off() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("a.txt");
    std::fs::write(&f, "id=123\nend-a\n").unwrap();

    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(tmp.path().to_path_buf(), true);
    app.open_file_at(&f, None, None);
    let bid = app.active_buffer_id().unwrap();

    // Make an unrelated unsaved draft edit on line 2
    let mut carets = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(bid)
        .unwrap()
        .replace_all_text("id=123\nend-a draft\n", &mut carets);
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    let opts = crag_search::SearchOptions {
        query: "id=123".into(),
        ..Default::default()
    };
    let open_map: HashMap<PathBuf, String> = app
        .workspace
        .vfs
        .iter()
        .filter_map(|(_, b)| b.path.clone().map(|p| (p, b.text())))
        .collect();
    let matches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &open_map,
        100,
        Some(crag_syntax::analyze_document),
    )
    .unwrap();
    assert_eq!(matches.len(), 1);

    app.execute_multi_file_replace(&matches, &HashSet::new(), &opts, "ticket-123");

    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        "ticket-123\nend-a draft\n",
        "in-memory buffer must receive the replacement while preserving the draft"
    );
    assert!(
        app.workspace.vfs.get(bid).unwrap().is_dirty(),
        "buffer must remain dirty so unrelated draft is not silently saved"
    );
    assert_eq!(
        std::fs::read_to_string(&f).unwrap(),
        "id=123\nend-a\n",
        "on-disk file must remain untouched when Auto-Save is off and buffer was dirty"
    );
    assert!(
        app.runtime
            .status_msg
            .contains("Replaced 1 occurrence(s) across 1 file(s)")
            && app.runtime.status_msg.contains("not saved"),
        "status must mention in-memory unsaved update, got: {}",
        app.runtime.status_msg
    );
}

#[test]
fn pinned_find_preview_recovers_after_closing_editor_tab() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("pinned_match.txt");
    std::fs::write(&f, "header_line\nneedle_unique_preview_line\nfooter_line\n").unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(tmp.path().to_path_buf(), true);
    app.open_file_at(&f, None, None);

    let opts = crag_search::SearchOptions {
        query: "needle_unique_preview_line".into(),
        ..Default::default()
    };
    let matches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &HashMap::new(),
        100,
        Some(crag_syntax::analyze_document),
    )
    .unwrap();
    assert_eq!(matches.len(), 1);

    // Pin matches into the Find panel
    app.panels.find_results.matches = matches;
    app.panels.find_results.selected_idx = 0;
    app.panels.find_results.preview.invalidate();
    app.panels.open_bottom_tw = Some(ToolWindowId::Find);

    // Render initial frame -> preview loads active buffer
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let initial_preview_bid = app
        .panels
        .find_results
        .preview
        .buf_id
        .expect("preview buffer loaded");
    assert_eq!(Some(initial_preview_bid), app.active_buffer_id());

    // Close the editor tab (triggers gc_unused_buffers, evicting initial_preview_bid)
    app.execute_action(&ctx, ActionId::CloseTab);
    assert!(app.active_buffer_id().is_none());
    assert!(app.workspace.vfs.get(initial_preview_bid).is_none());

    // Render next frame -> pinned Find preview must self-heal instead of showing "Preview unavailable"
    let out_after_close = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut painted = Vec::new();
    for s in &out_after_close.shapes {
        collect_text_rects(&s.shape, &mut painted);
    }
    assert!(
        !painted
            .iter()
            .any(|(t, _)| t.contains("Preview unavailable")),
        "pinned Find preview must recover after closing the editor tab"
    );
    assert!(
        painted.iter().any(|(t, _)| t.contains("header_line")),
        "pinned Find preview must still render file content after tab close"
    );
    let recovered_bid = app
        .panels
        .find_results
        .preview
        .buf_id
        .expect("preview must reopen buffer");
    assert!(app.workspace.vfs.get(recovered_bid).is_some());

    // Clicking the same match row again must reopen the editor tab and keep preview live
    let row_pos = painted
        .iter()
        .find(|(t, _)| t.contains("2:1"))
        .map(|(_, r)| r.center())
        .expect("match row in Find panel");
    let _ = send_click(&ctx, &mut app, row_pos, 1280.0, 800.0);
    let out_reopened = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert!(
        app.active_buffer_id().is_some(),
        "clicking match row must reopen the file in the editor"
    );
    let mut painted_reopened = Vec::new();
    for s in &out_reopened.shapes {
        collect_text_rects(&s.shape, &mut painted_reopened);
    }
    assert!(
        !painted_reopened
            .iter()
            .any(|(t, _)| t.contains("Preview unavailable")),
        "preview must stay valid after reopening the match"
    );
}

#[test]
fn reopening_find_action_clears_previous_query() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("doc.json");
    std::fs::write(&f, "{\n  \"z\": 1,\n  \"a\": 2\n}").unwrap();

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

    // Open Command Palette -> type "minify" -> Enter runs Minify JSON
    app.execute_action(&ctx, ActionId::CommandPalette);
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut r_min = make_raw(1280.0, 800.0);
    r_min.events.push(egui::Event::Text("minify".into()));
    let _ = run_frame(&ctx, &mut app, r_min);
    assert_eq!(app.modals.search_all.query, "minify");
    let mut r_enter = make_raw(1280.0, 800.0);
    r_enter.events.push(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_enter);
    assert!(!app.modals.search_all.open);
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        r#"{"z":1,"a":2}"#
    );

    // Reopen Command Palette -> type "sort json" -> query must be "sort json", NOT "minifysort json"
    app.execute_action(&ctx, ActionId::CommandPalette);
    assert!(app.modals.search_all.query.is_empty());
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut r_sort = make_raw(1280.0, 800.0);
    r_sort.events.push(egui::Event::Text("sort json".into()));
    let _ = run_frame(&ctx, &mut app, r_sort);
    assert_eq!(app.modals.search_all.query, "sort json");
    let mut r_enter2 = make_raw(1280.0, 800.0);
    r_enter2.events.push(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_enter2);
    assert!(!app.modals.search_all.open);
    let sorted = app.workspace.vfs.get(bid).unwrap().text();
    assert!(sorted.find("\"a\"").unwrap() < sorted.find("\"z\"").unwrap());
}

#[test]
fn directory_dot_case_alias_replace_and_invalid_masks() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let sub = tmp.path().join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let target = tmp.path().join("target.rs");
    let unrelated = tmp.path().join("unrelated.rs");
    std::fs::write(&target, "let needle = 1;\n").unwrap();
    std::fs::write(&unrelated, "let other = 1;\n").unwrap();

    let flip_case = |p: &Path| -> PathBuf {
        let s: String = p
            .to_string_lossy()
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() {
                    c.to_ascii_uppercase()
                } else if c.is_ascii_uppercase() {
                    c.to_ascii_lowercase()
                } else {
                    c
                }
            })
            .collect();
        PathBuf::from(s)
    };
    let alias_case_root = flip_case(tmp.path());
    let same_case_alias = alias_case_root != tmp.path()
        && std::fs::canonicalize(tmp.path()).ok().is_some()
        && std::fs::canonicalize(tmp.path()).ok() == std::fs::canonicalize(&alias_case_root).ok();
    let mut alias_roots = vec![sub.join("..")];
    if same_case_alias {
        alias_roots.push(alias_case_root);
    }

    for alias_root in alias_roots {
        std::fs::write(&target, "let needle = 1;\n").unwrap();
        std::fs::write(&unrelated, "let other = 1;\n").unwrap();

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
        app.cfg.auto_save_idle_enabled = false;
        app.cfg.auto_save_on_focus_loss = false;
        app.open_project_folder(alias_root, true);
        app.open_file_at(&sub.join("..").join("target.rs"), None, None);
        let target_bid = app.active_buffer_id().unwrap();
        buf_prepend(
            app.workspace.vfs.get_mut(target_bid).unwrap(),
            "// dirty draft\n",
        );

        app.open_file_at(&unrelated, None, None);
        let unrelated_bid = app.active_buffer_id().unwrap();
        buf_prepend(
            app.workspace.vfs.get_mut(unrelated_bid).unwrap(),
            "// keep unrelated\n",
        );

        // 1. Invalid masks surface validation error and block search/replacement
        app.modals.find_in_files.trigger(
            true,
            Some("needle".into()),
            app.workspace.project_root.as_deref(),
        );
        app.modals.find_in_files.replacement = "replaced".into();
        app.modals.find_in_files.scope_tab =
            crate::popups::find_in_files_dialog::FindInFilesScopeTab::Directory;
        app.modals.find_in_files.dir_input = ".".into();
        for bad_mask in ["[", "![", "*.rs, !["] {
            app.modals.find_in_files.file_mask = bad_mask.into();
            app.modals.find_in_files.recompute(
                app.workspace.project_root.as_deref(),
                &app.workspace.vfs,
                &HashSet::new(),
            );
            assert!(
                app.modals.find_in_files.mask_error.is_some(),
                "mask {bad_mask:?} must report mask_error"
            );
            assert!(app.modals.find_in_files.matches.is_empty());
        }

        // 2. Valid mask + Directory `.` with aliased project_root replaces open dirty buffer
        //    in memory ONLY, leaves disk untouched (autosave OFF), and preserves unrelated draft.
        app.modals.find_in_files.file_mask = "*.rs".into();
        app.modals.find_in_files.recompute(
            app.workspace.project_root.as_deref(),
            &app.workspace.vfs,
            &HashSet::new(),
        );
        assert!(app.modals.find_in_files.mask_error.is_none());
        assert_eq!(app.modals.find_in_files.matches.len(), 1);
        assert!(click_label(&ctx, &mut app, "Replace All", 1400.0, 900.0));
        app.modals.find_in_files.open = false;

        assert_eq!(
            app.workspace.vfs.get(target_bid).unwrap().text(),
            "// dirty draft\nlet replaced = 1;\n"
        );
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "let needle = 1;\n"
        );
        assert_eq!(
            app.workspace.vfs.get(unrelated_bid).unwrap().text(),
            "// keep unrelated\nlet other = 1;\n"
        );
        assert_eq!(
            std::fs::read_to_string(&unrelated).unwrap(),
            "let other = 1;\n"
        );
    }
}

#[test]
fn replace_in_files_preserves_malformed_utf8_bom_and_utf16_closed_files() {
    let tmp = tempfile::tempdir().unwrap();
    let bad_utf8 = tmp.path().join("bad_bom.txt");
    let bad_u16le = tmp.path().join("bad_u16le.txt");
    let bad_u16be = tmp.path().join("bad_u16be.txt");
    let good = tmp.path().join("good.txt");

    let bad_utf8_bytes = b"\xEF\xBB\xBFneedle\n\xFF\n".to_vec();
    let mut bad_u16le_bytes = FileEncoding::Utf16Le.encode_with_bom("needle\n", true);
    bad_u16le_bytes.push(0x41);
    let mut bad_u16be_bytes = FileEncoding::Utf16Be.encode_with_bom("needle\n", true);
    bad_u16be_bytes.extend_from_slice(&[0xD8, 0x00]);

    std::fs::write(&bad_utf8, &bad_utf8_bytes).unwrap();
    std::fs::write(&bad_u16le, &bad_u16le_bytes).unwrap();
    std::fs::write(&bad_u16be, &bad_u16be_bytes).unwrap();
    std::fs::write(&good, "needle\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(tmp.path().to_path_buf(), true);

    let opts = crag_search::SearchOptions {
        query: "needle".into(),
        ..Default::default()
    };
    let matches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "*.txt",
        &opts,
        &HashMap::new(),
        100,
        None,
    )
    .unwrap();
    assert_eq!(matches.len(), 4);

    app.execute_multi_file_replace(&matches, &HashSet::new(), &opts, "updated");

    assert_eq!(std::fs::read(&bad_utf8).unwrap(), bad_utf8_bytes);
    assert_eq!(std::fs::read(&bad_u16le).unwrap(), bad_u16le_bytes);
    assert_eq!(std::fs::read(&bad_u16be).unwrap(), bad_u16be_bytes);
    assert_eq!(std::fs::read_to_string(&good).unwrap(), "updated\n");
    assert!(
        app.runtime.status_msg.contains("invalid") && app.runtime.status_msg.contains("skipped"),
        "expected skip reason for malformed encoding, got: {}",
        app.runtime.status_msg
    );
}

#[test]
fn settings_dialog_keymap_changes_and_cancel_rollback_bump_keymap_revision() {
    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    app.cfg.keymap_preset = crag_core::KeymapPreset::Standard;
    app.keymap = KeymapRegistry::from_preset(app.cfg.keymap_preset, &app.cfg.custom_shortcuts);

    // 1. Open Settings -> Keymap and switch preset from Standard to ClassicIdeWindowsLinux -> bumps revision
    let rev0 = app.runtime.keymap_revision;
    app.execute_action(&ctx, ActionId::Settings);
    app.modals.settings_dialog.section = crate::popups::settings_dialog::SettingsSection::Keymap;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    let target_preset = crag_core::KeymapPreset::ClassicIdeWindowsLinux;
    assert!(
        click_label(
            &ctx,
            &mut app,
            crag_core::KeymapPreset::Standard.label(),
            1400.0,
            900.0,
        ),
        "expected Keymap Preset combo showing Standard"
    );
    assert!(
        click_label(&ctx, &mut app, target_preset.label(), 1400.0, 900.0),
        "expected {} option in Keymap Preset dropdown",
        target_preset.label()
    );
    assert_eq!(app.cfg.keymap_preset, target_preset);
    let rev1 = app.runtime.keymap_revision;
    assert!(
        rev1 > rev0,
        "switching keymap preset in Settings must bump keymap_revision ({rev0} -> {rev1})"
    );

    // 2. Clicking Cancel rolls back keymap_preset to Standard AND bumps keymap_revision again
    assert!(click_label(&ctx, &mut app, "Cancel", 1400.0, 900.0));
    assert!(!app.modals.settings_dialog.open);
    assert_eq!(app.cfg.keymap_preset, crag_core::KeymapPreset::Standard);
    let rev2 = app.runtime.keymap_revision;
    assert!(
        rev2 > rev1,
        "canceling Settings after a live keymap edit must bump keymap_revision on rollback ({rev1} -> {rev2})"
    );

    // 3. Re-open Settings -> Keymap, click Reset Custom after adding a custom shortcut -> bumps revision
    app.cfg
        .custom_shortcuts
        .insert(format!("{:?}", ActionId::Save), "Ctrl+Alt+S".into());
    app.keymap = KeymapRegistry::from_preset(app.cfg.keymap_preset, &app.cfg.custom_shortcuts);
    app.execute_action(&ctx, ActionId::Settings);
    app.modals.settings_dialog.section = crate::popups::settings_dialog::SettingsSection::Keymap;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let rev3 = app.runtime.keymap_revision;
    assert!(
        click_label(&ctx, &mut app, "Reset Custom", 1400.0, 900.0),
        "expected Reset Custom button in Keymap tab"
    );
    assert!(app.cfg.custom_shortcuts.is_empty());
    let rev4 = app.runtime.keymap_revision;
    assert!(
        rev4 > rev3,
        "resetting custom shortcuts in Settings must bump keymap_revision ({rev3} -> {rev4})"
    );
    assert!(click_label(&ctx, &mut app, "OK", 1400.0, 900.0));
    assert!(!app.modals.settings_dialog.open);
}

#[test]
fn open_project_folder_clears_stale_git_state_and_ui_when_switching_to_non_git_folder() {
    let (dir_git, f_a, _lib_rs, _ws) = make_git_project();
    std::fs::write(&f_a, "fn a() { 1 }\n").unwrap();

    let dir_plain = tempfile::tempdir().unwrap();
    std::fs::write(dir_plain.path().join("plain.txt"), "hello\n").unwrap();

    let mut app = TextCragApp::new(Some(dir_git.path().to_path_buf()), None, None, true);
    app.refresh_git_state();
    assert!(app.vcs.git.is_some());
    assert!(app.vcs.cached_branch.is_some());
    assert!(!app.panels.commit_pane.files.is_empty());
    app.modals.branches_popup.branches = vec![crag_vcs::BranchInfo {
        name: "master".into(),
        is_head: true,
        is_remote: false,
        upstream: None,
        ahead: 0,
        behind: 0,
    }];

    app.open_project_folder(dir_plain.path().to_path_buf(), true);
    assert!(app.vcs.git.is_none());
    assert!(app.vcs.cached_branch.is_none());
    assert!(app.vcs.vcs_statuses.is_empty());
    assert!(app.panels.commit_pane.files.is_empty());
    assert!(app.panels.git_log_pane.rows.is_empty());
    assert!(app.modals.branches_popup.branches.is_empty());
}

#[test]
fn next_tab_and_prev_tab_update_lru_tick() {
    let dir = tempfile::tempdir().unwrap();
    let f1 = dir.path().join("a.rs");
    let f2 = dir.path().join("b.rs");
    std::fs::write(&f1, "a\n").unwrap();
    std::fs::write(&f2, "b\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&f1, None, None);
    app.open_file_at(&f2, None, None);

    let (t0_init, t1_init) = {
        let g = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap();
        assert_eq!(g.active_index, 1);
        (g.tabs[0].last_used_tick, g.tabs[1].last_used_tick)
    };
    assert!(t1_init > t0_init);

    app.execute_action(&ctx, ActionId::NextTab);
    let t0_next = {
        let g = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap();
        assert_eq!(g.active_index, 0);
        g.tabs[0].last_used_tick
    };
    assert!(t0_next > t1_init);

    app.execute_action(&ctx, ActionId::PrevTab);
    let t1_prev = {
        let g = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap();
        assert_eq!(g.active_index, 1);
        g.tabs[1].last_used_tick
    };
    assert!(t1_prev > t0_next);
}

#[test]
fn session_fingerprint_changes_when_utf16_bom_toggles() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("u16.txt");
    let mut bytes = vec![0xFF, 0xFE];
    for ch in "hello\n".encode_utf16() {
        bytes.extend_from_slice(&ch.to_le_bytes());
    }
    std::fs::write(&f, bytes).unwrap();

    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&f, None, None);
    let bid = app.active_buffer_id().unwrap();
    let fp_with_bom = app.session_fingerprint();
    {
        let buf = app.workspace.vfs.get_mut(bid).unwrap();
        assert!(buf.utf16_bom);
        buf.utf16_bom = false;
    }
    let fp_without_bom = app.session_fingerprint();
    assert_ne!(fp_with_bom, fp_without_bom);
}

#[test]
fn stage_buffer_file_action_reports_error_when_git_stage_fails() {
    let (dir, f, _lib_rs, _ws) = make_git_project();
    std::fs::write(&f, "v2\n").unwrap();

    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&f, None, None);
    let bid = app.active_buffer_id().unwrap();

    // Hold `.git/index.lock` so `git add` fails cleanly.
    std::fs::write(dir.path().join(".git/index.lock"), b"lock").unwrap();
    let ok = app.apply_split_ui_action(SplitUiAction::StageBufferFile(bid), &mut Vec::new());
    assert!(!ok);
    assert!(
        app.runtime.status_msg.contains("Failed staging"),
        "expected failure status, got: {}",
        app.runtime.status_msg
    );
}

#[test]
fn settings_dialog_cancel_and_escape_roll_back_and_do_not_persist_to_disk() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let cfg_path = tmp.path().join("settings.toml");

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            show_whitespaces: false,
            soft_wrap: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        false,
    );
    app.runtime.test_persistence_dir = Some(tmp.path().to_path_buf());
    app.save_config();
    assert!(!AppConfig::load_from_path(&cfg_path).show_whitespaces);

    // 1. Cancel restores live config and avoids persisting unconfirmed edits.
    app.execute_action(&ctx, ActionId::Settings);
    assert!(app.modals.settings_dialog.open);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    app.cfg.show_whitespaces = true;
    assert!(click_label(&ctx, &mut app, "Cancel", 1400.0, 900.0));
    assert!(!app.modals.settings_dialog.open);
    assert!(!app.cfg.show_whitespaces);
    assert!(
        !AppConfig::load_from_path(&cfg_path).show_whitespaces,
        "clicking Cancel in Settings must not persist unconfirmed AppConfig edits to disk"
    );

    // 2. Escape behaves identically: rolls back live edits without writing to disk.
    app.execute_action(&ctx, ActionId::Settings);
    assert!(app.modals.settings_dialog.open);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    app.cfg.show_whitespaces = true;
    let mut esc_raw = make_raw(1400.0, 900.0);
    esc_raw.events.push(egui::Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, esc_raw);
    assert!(!app.modals.settings_dialog.open);
    assert!(!app.cfg.show_whitespaces);
    assert!(
        !AppConfig::load_from_path(&cfg_path).show_whitespaces,
        "pressing Escape in Settings must not persist unconfirmed AppConfig edits to disk"
    );
}
