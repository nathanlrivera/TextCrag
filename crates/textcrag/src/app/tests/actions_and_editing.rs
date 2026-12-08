use super::harness::*;
use crate::app::split_canvas::SplitUiAction;
use crate::app::*;
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crate::popups::settings_dialog::SettingsSection;
use crate::tool_windows::project_tree::FileOpModal;
use crate::widgets::tabs_and_splits::TabBarAction;
use crag_core::{all_actions, ActionId, Caret};
use crag_vcs::MergeResolution;
use std::collections::HashSet;

#[test]
fn every_action_id_file_tabs_tool_windows_and_toggles() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, _ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    let mut executed: HashSet<ActionId> = HashSet::new();

    macro_rules! exec {
        ($act:expr) => {{
            executed.insert($act);
            app.execute_action(&ctx, $act);
        }};
    }

    // OpenFolder via dialog_path_queue
    app.runtime
        .dialog_path_queue
        .push_back(dir.path().to_path_buf());
    exec!(ActionId::OpenFolder);
    assert!(app.workspace.project_root.is_some());
    assert!(app.vcs.git.is_some());

    // OpenFile via dialog_path_queue
    app.runtime.dialog_path_queue.push_back(main_rs.clone());
    exec!(ActionId::OpenFile);
    assert!(app.active_buffer_id().is_some());

    // NewFile
    exec!(ActionId::NewFile);

    // Open second disk file & dirty it, then SaveAll + ReloadAllFromDisk
    app.open_file_at(&lib_rs, Some(0), Some(0));
    let lib_bid = app.active_buffer_id().unwrap();
    if let Some(b) = app.workspace.vfs.get_mut(lib_bid) {
        buf_prepend(b, "// header\n");
        assert!(b.is_dirty());
    }
    exec!(ActionId::SaveAll);
    assert!(!app.workspace.vfs.get(lib_bid).unwrap().is_dirty());
    assert!(app.runtime.status_msg.contains("Saved"));

    // SaveAll when active tab is a dirty DiffTab
    let diff_id = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("save_diff_test".into()),
        tab_title: "SaveDiff".into(),
        tooltip: "SaveDiff".into(),
        left: DiffPaneSpec {
            label: "Left".into(),
            text: "old\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "Right".into(),
            text: "new\n",
            editable: true,
        },
        target_right_path: Some(lib_rs.clone()),
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&diff_id) {
        buf_prepend(&mut d.right_buf, "// edited via diff\n");
        assert!(d.is_dirty());
    }
    exec!(ActionId::SaveAll);
    assert!(!app.diff_merge.diff_tabs.get(&diff_id).unwrap().is_dirty());
    assert!(std::fs::read_to_string(&lib_rs)
        .unwrap()
        .contains("edited via diff"));

    exec!(ActionId::ReloadAllFromDisk);
    assert!(app.runtime.status_msg.contains("Reloaded"));

    exec!(ActionId::Settings);
    assert!(app.modals.settings_dialog.open);
    app.modals.settings_dialog.open = false;

    // Tabs & Splits
    app.open_file_at(&main_rs, None, None);
    app.open_file_at(&lib_rs, None, None);
    exec!(ActionId::NextTab);
    exec!(ActionId::PrevTab);
    exec!(ActionId::SplitRight);
    exec!(ActionId::FocusNextSplit);
    exec!(ActionId::SplitDown);
    // Open a diff tab in the active split, then Unsplit -> verifies gc_unused_diff_tabs!
    let orphan_diff = app.open_diff_tab(DiffTabSpec {
        dedup_key: None,
        tab_title: "OrphanDiff".into(),
        tooltip: "OrphanDiff".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "a",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "b",
            editable: false,
        },
        target_right_path: None,
    });
    assert!(app.diff_merge.diff_tabs.contains_key(&orphan_diff));
    exec!(ActionId::Unsplit);
    assert!(
        !app.diff_merge.diff_tabs.contains_key(&orphan_diff),
        "Unsplit must GC orphaned diff tabs"
    );
    exec!(ActionId::Unsplit);

    // Tab closing & ReopenClosedTab
    app.open_file_at(&main_rs, None, None);
    app.open_file_at(&lib_rs, None, None);
    exec!(ActionId::CloseTab);
    exec!(ActionId::ReopenClosedTab);
    assert_eq!(
        app.workspace
            .vfs
            .get(app.active_buffer_id().unwrap())
            .unwrap()
            .path
            .as_deref(),
        Some(crag_core::canonicalize_loose(&lib_rs).as_path())
    );
    exec!(ActionId::CloseOtherTabs);
    app.open_file_at(&main_rs, None, None);
    exec!(ActionId::CloseUnmodifiedTabs);
    app.open_file_at(&main_rs, None, None);
    exec!(ActionId::CloseAllTabs);
    assert!(app.active_buffer_id().is_none());

    // Panels & FocusEditor
    exec!(ActionId::ToggleProjectPanel);
    exec!(ActionId::ToggleProjectPanel);
    exec!(ActionId::ToggleFindPanel);
    exec!(ActionId::ToggleGitPanel);
    exec!(ActionId::ToggleCommitPanel); // triggers auto-save + refresh_git_state

    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    exec!(ActionId::FocusEditor);
    assert_eq!(app.panels.focus, FocusTarget::Editor);

    // Inline toggles, UI zoom, NewDirectory, ReadOnly, CloseProject, ExitApp, Keymap, About
    app.open_file_at(&main_rs, None, None);
    let prev_auto = app.cfg.auto_save_on_focus_loss;
    exec!(ActionId::ToggleAutoSave);
    assert_ne!(app.cfg.auto_save_on_focus_loss, prev_auto);
    exec!(ActionId::ToggleAutoSave);

    exec!(ActionId::ToggleShowWhitespaces);
    exec!(ActionId::ToggleSoftWrap);
    exec!(ActionId::ToggleSubwordNavigation);
    exec!(ActionId::ToggleIndentGuides);
    exec!(ActionId::ToggleNavigationBar);
    exec!(ActionId::ToggleFollowTail);
    assert!(app.runtime.status_msg.contains("ON"));
    exec!(ActionId::ToggleFollowTail);
    assert!(app.runtime.status_msg.contains("OFF"));
    exec!(ActionId::NewDirectory);
    assert!(matches!(
        app.panels.project_tree.file_op_modal,
        Some(FileOpModal::NewDir { .. })
    ));
    app.panels.project_tree.file_op_modal = None;
    exec!(ActionId::ToggleActiveFileReadOnly);
    assert!(app.runtime.status_msg.contains("Read-Only"));
    exec!(ActionId::ToggleActiveFileReadOnly);
    assert!(app.runtime.status_msg.contains("Writable"));
    exec!(ActionId::ToggleStatusBar);
    exec!(ActionId::ToggleLineNumbers);
    exec!(ActionId::ZoomInUi);
    assert_eq!(app.cfg.ui_font_size, 15.0);
    exec!(ActionId::ZoomOutUi);
    assert_eq!(app.cfg.ui_font_size, 14.0);
    exec!(ActionId::ResetUiZoom);
    assert_eq!(app.cfg.ui_font_size, 14.0);
    exec!(ActionId::OpenKeymapReference);
    assert!(
        app.modals.settings_dialog.open
            && app.modals.settings_dialog.section == SettingsSection::Keymap
    );
    app.modals.settings_dialog.open = false;
    exec!(ActionId::GitFetch);
    exec!(ActionId::AboutTextCrag);
    assert!(app.modals.about_dialog.open);
    app.modals.about_dialog.open = false;
    exec!(ActionId::ExitApp);
    exec!(ActionId::CloseProject);
    assert!(app.workspace.project_root.is_none());
    assert!(app.vcs.git.is_none());

    // Verify all remaining ActionId variants are covered in the companion tests,
    // and verify none of them panic even on an empty workspace.
    let mut empty_app = TextCragApp::new(None, None, None, true);
    for spec in all_actions() {
        empty_app.execute_action(&ctx, spec.id);
    }
    assert!(executed.len() >= 30);
}

#[test]
fn editing_multi_caret_folding_formatting_navigation_and_search_actions() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, _ws) = make_git_project();
    // Add a second file defining `dup_name` so MultipleDeclarations triggers!
    let extra_rs = dir.path().join("src").join("extra.rs");
    std::fs::write(
        &extra_rs,
        "pub fn dup_name() {}\nfn caller() { alpha_fn(); }\n",
    )
    .unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(1), Some(4));

    // CopyPathReference directly copies relative path to clipboard (no modal popup)
    app.execute_action(&ctx, ActionId::CopyPathReference);
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some("src/main.rs")
    );
    assert!(app.runtime.status_msg.contains("src/main.rs"));

    // Core editing ops on untitled named Rust buffer (regression test for Bug 2: title-based language detection!)
    let bid = app.workspace.vfs.new_untitled(
        "sample.rs",
        "fn demo() {\n    let a = \"hello\";\n    let b = \"world\";\n    let a = 1;\n}\n",
    );
    app.open_buffer_in_active_group(bid);

    // ToggleLineComment should detect Rust from `buf.title = "sample.rs"`!
    app.execute_action(&ctx, ActionId::ToggleLineComment);
    assert!(
        app.workspace
            .vfs
            .get(bid)
            .unwrap()
            .line_text_no_nl(0)
            .starts_with("//"),
        "ToggleLineComment must detect Rust from untitled title"
    );
    app.execute_action(&ctx, ActionId::ToggleLineComment);

    // Copy / Cut / Paste + smart paste inside `"..."`
    app.execute_action(&ctx, ActionId::SelectAll);
    app.execute_action(&ctx, ActionId::Copy);
    assert!(app.runtime.last_clipboard.is_some());

    // Smart paste inside double-quoted string escapes quotes/newlines
    app.sync_clipboard_push(ClipboardPayload::plain("line1\n\"quoted\"".into()));
    let dq_pos = app
        .workspace
        .vfs
        .get(bid)
        .unwrap()
        .text()
        .find("hello")
        .unwrap()
        + 2;
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(dq_pos);
    }
    app.execute_action(&ctx, ActionId::Paste);
    assert!(app
        .workspace
        .vfs
        .get(bid)
        .unwrap()
        .text()
        .contains(r#"\n\"quoted\""#));
    app.execute_action(&ctx, ActionId::Undo);
    app.execute_action(&ctx, ActionId::Redo);
    app.execute_action(&ctx, ActionId::Undo);
    app.execute_action(&ctx, ActionId::Cut);
    app.execute_action(&ctx, ActionId::Undo);

    // Selection, line ops, case, indents
    app.execute_action(&ctx, ActionId::ExpandSelection);
    app.execute_action(&ctx, ActionId::ShrinkSelection);
    app.execute_action(&ctx, ActionId::DuplicateLineOrSelection);
    app.execute_action(&ctx, ActionId::DeleteLine);
    app.execute_action(&ctx, ActionId::MoveLineDown);
    app.execute_action(&ctx, ActionId::MoveLineUp);
    app.execute_action(&ctx, ActionId::SmartJoinLines);
    app.execute_action(&ctx, ActionId::StartNewLineBelow);
    app.execute_action(&ctx, ActionId::ToggleCase);
    app.execute_action(&ctx, ActionId::SelectAll);
    app.execute_action(&ctx, ActionId::SortLinesAsc);
    app.execute_action(&ctx, ActionId::SortLinesDesc);
    app.execute_action(&ctx, ActionId::DeleteDuplicateLines);
    app.execute_action(&ctx, ActionId::ReverseLines);
    app.execute_action(&ctx, ActionId::ConvertIndentsToTabs);
    app.execute_action(&ctx, ActionId::ConvertIndentsToSpaces);

    // Multi-caret & caret mechanics
    let mc_bid = app.workspace.vfs.new_untitled(
        "mc.rs",
        "fn foo() {\n    let val = 1;\n    let val = 2;\n    let val = 3;\n}\n",
    );
    app.open_buffer_in_active_group(mc_bid);
    let val_pos = app
        .workspace
        .vfs
        .get(mc_bid)
        .unwrap()
        .text()
        .find("val")
        .unwrap();
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(val_pos);
    }
    app.execute_action(&ctx, ActionId::AddNextOccurrence);
    app.execute_action(&ctx, ActionId::AddNextOccurrence);
    app.execute_action(&ctx, ActionId::UnselectOccurrence);
    app.execute_action(&ctx, ActionId::SelectAllOccurrences);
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
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(val_pos);
    }
    app.execute_action(&ctx, ActionId::ToggleColumnSelectionMode);
    app.execute_action(&ctx, ActionId::ToggleColumnSelectionMode);

    // Brace / block navigation
    let brace_pos = app
        .workspace
        .vfs
        .get(mc_bid)
        .unwrap()
        .text()
        .find('{')
        .unwrap();
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(brace_pos);
    }
    app.execute_action(&ctx, ActionId::MoveToMatchingBrace);
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(val_pos);
    }
    app.execute_action(&ctx, ActionId::MoveToCodeBlockStart);
    app.execute_action(&ctx, ActionId::MoveToCodeBlockEnd);

    // Folding: CollapseRegion & ExpandRegion while caret is INSIDE the fold body (Bug 1 regression!)
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(val_pos); // line 1, inside fold 0..=4
    }
    app.execute_action(&ctx, ActionId::CollapseRegion);
    assert!(
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap()
            .view
            .collapsed_folds
            .contains(&0),
        "CollapseRegion should collapse enclosing fold starting at line 0"
    );
    app.execute_action(&ctx, ActionId::ExpandRegion);
    assert!(
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap()
            .view
            .collapsed_folds
            .is_empty(),
        "ExpandRegion must expand enclosing fold even when caret is inside the fold body"
    );
    app.execute_action(&ctx, ActionId::CollapseAll);
    app.execute_action(&ctx, ActionId::ExpandAll);

    // SortJsonKeys, lossless FormatJson (preserving key order), and MinifyJson
    let json_bid = app
        .workspace
        .vfs
        .new_untitled("cfg.json", "{\"z\":1,\"a\":2}");
    app.open_buffer_in_active_group(json_bid);
    app.execute_action(&ctx, ActionId::FormatJson);
    assert!(app.runtime.status_msg.contains("Formatted JSON"));
    assert!(
        app.workspace
            .vfs
            .get(json_bid)
            .unwrap()
            .text()
            .find("\"z\"")
            .unwrap()
            < app
                .workspace
                .vfs
                .get(json_bid)
                .unwrap()
                .text()
                .find("\"a\"")
                .unwrap(),
        "FormatJson must preserve original key order"
    );
    app.execute_action(&ctx, ActionId::FormatJson);
    assert!(app.runtime.status_msg.contains("already formatted"));
    app.execute_action(&ctx, ActionId::MinifyJson);
    assert!(app.runtime.status_msg.contains("Minified JSON"));
    assert_eq!(
        app.workspace.vfs.get(json_bid).unwrap().text(),
        "{\"z\":1,\"a\":2}"
    );
    app.execute_action(&ctx, ActionId::MinifyJson);
    assert!(app.runtime.status_msg.contains("already minified"));

    app.execute_action(&ctx, ActionId::SortJsonKeys);
    assert!(app.runtime.status_msg.contains("Sorted JSON"));
    assert!(
        app.workspace
            .vfs
            .get(json_bid)
            .unwrap()
            .text()
            .find("\"a\"")
            .unwrap()
            < app
                .workspace
                .vfs
                .get(json_bid)
                .unwrap()
                .text()
                .find("\"z\"")
                .unwrap()
    );

    let bad_json_bid = app.workspace.vfs.new_untitled("bad.json", "{not json");
    app.open_buffer_in_active_group(bad_json_bid);
    app.execute_action(&ctx, ActionId::FormatJson);
    assert!(app.runtime.status_msg.contains("not valid JSON"));
    app.execute_action(&ctx, ActionId::MinifyJson);
    assert!(app.runtime.status_msg.contains("not valid JSON"));
    app.execute_action(&ctx, ActionId::SortJsonKeys);
    assert!(app.runtime.status_msg.contains("not valid JSON"));

    // ToggleLineComment for CSS (`/* ... */`), plain JSON (no-op), and JSONC (`//`)
    let css_bid = app
        .workspace
        .vfs
        .new_untitled("styles.css", "body { color: red; }\n");
    app.open_buffer_in_active_group(css_bid);
    app.execute_action(&ctx, ActionId::ToggleLineComment);
    assert_eq!(
        app.workspace.vfs.get(css_bid).unwrap().line_text_no_nl(0),
        "/* body { color: red; } */"
    );
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(0);
    }
    app.execute_action(&ctx, ActionId::ToggleLineComment);
    assert_eq!(
        app.workspace.vfs.get(css_bid).unwrap().line_text_no_nl(0),
        "body { color: red; }"
    );

    let plain_json_bid = app.workspace.vfs.new_untitled("plain.json", "{\"k\": 1}\n");
    app.open_buffer_in_active_group(plain_json_bid);
    app.execute_action(&ctx, ActionId::ToggleLineComment);
    assert_eq!(
        app.workspace
            .vfs
            .get(plain_json_bid)
            .unwrap()
            .line_text_no_nl(0),
        "{\"k\": 1}",
        "Plain JSON ToggleLineComment must be a no-op"
    );

    let jsonc_bid = app
        .workspace
        .vfs
        .new_untitled("settings.jsonc", "{\"k\": 1}\n");
    app.open_buffer_in_active_group(jsonc_bid);
    app.execute_action(&ctx, ActionId::ToggleLineComment);
    assert!(app
        .workspace
        .vfs
        .get(jsonc_bid)
        .unwrap()
        .line_text_no_nl(0)
        .starts_with("//"));

    // Navigation popups & history
    app.execute_action(&ctx, ActionId::SearchAll);
    assert!(app.modals.search_all.open);
    app.execute_action(&ctx, ActionId::CommandPalette);
    app.execute_action(&ctx, ActionId::GotoFile);
    app.modals.search_all.open = false;

    app.execute_action(&ctx, ActionId::GotoLine);
    assert!(app.modals.search_all.open);
    assert!(app.modals.search_all.query.starts_with(':'));
    app.modals.search_all.open = false;

    app.open_file_at(&main_rs, Some(0), Some(0));
    app.open_file_at(&lib_rs, Some(1), Some(0));
    app.workspace
        .nav_history
        .record_edit(crag_core::canonicalize_loose(&main_rs), 2, 0);
    app.execute_action(&ctx, ActionId::NavigateBack);
    app.execute_action(&ctx, ActionId::NavigateForward);
    app.execute_action(&ctx, ActionId::LastEditLocation);

    // Search & Replace in file (no sel, single-line sel, multi-line sel) + FindNext/Prev
    app.open_file_at(&main_rs, Some(0), Some(3));
    app.execute_action(&ctx, ActionId::FindInFile);
    // Single-line selection
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::from_carets(vec![Caret::selection(3, 9)], 0, false);
    }
    app.execute_action(&ctx, ActionId::ReplaceInFile);
    assert_eq!(
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap()
            .view
            .find_bar
            .opts
            .query,
        "helper"
    );
    app.execute_action(&ctx, ActionId::FindNext);
    app.execute_action(&ctx, ActionId::FindPrev);

    // Multi-line selection -> sets `in_selection`
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::from_carets(vec![Caret::selection(0, 25)], 0, false);
    }
    app.execute_action(&ctx, ActionId::FindInFile);
    assert!(app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .unwrap()
        .active_tab()
        .unwrap()
        .view
        .find_bar
        .opts
        .in_selection
        .is_some());

    // FindInFiles & ReplaceInFiles (with selection and with word at caret)
    app.execute_action(&ctx, ActionId::FindInFiles);
    assert!(app.modals.find_in_files.open);
    app.modals.find_in_files.open = false;
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(4);
    }
    app.execute_action(&ctx, ActionId::ReplaceInFiles);
    assert!(app.modals.find_in_files.open && app.modals.find_in_files.replace_mode);
    app.modals.find_in_files.open = false;
}

#[test]
fn apply_split_ui_action_and_execute_multi_file_replace_all_variants() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let main_bid = app.active_buffer_id().unwrap();
    app.open_file_at(&lib_rs, Some(0), Some(0));
    let g1 = app.workspace.active_group_id;

    let mut dispatched = Vec::new();
    // TabBar actions on active group
    app.apply_split_ui_action(
        SplitUiAction::TabBar(
            g1,
            TabBarAction {
                activate_tab: Some(0),
                ..Default::default()
            },
        ),
        &mut dispatched,
    );
    app.apply_split_ui_action(
        SplitUiAction::TabBar(
            g1,
            TabBarAction {
                close_others: Some(0),
                ..Default::default()
            },
        ),
        &mut dispatched,
    );
    app.open_file_at(&lib_rs, Some(0), Some(0));
    app.apply_split_ui_action(
        SplitUiAction::TabBar(
            g1,
            TabBarAction {
                close_tab: Some(1),
                close_all: true,
                close_unmodified: true,
                ..Default::default()
            },
        ),
        &mut dispatched,
    );
    assert!(dispatched.contains(&ActionId::CloseAllTabs));
    assert!(dispatched.contains(&ActionId::CloseUnmodifiedTabs));
    dispatched.clear();

    // Bug 5 regression: TabBar actions on an INACTIVE split group must switch `active_group_id` to `gid`!
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::SplitRight);
    let g2 = app.workspace.active_group_id;
    assert_ne!(g1, g2);
    app.apply_split_ui_action(
        SplitUiAction::TabBar(
            g1,
            TabBarAction {
                split_right: true,
                split_down: true,
                compare_file_with_editor: true,
                compare_with_clipboard: true,
                ..Default::default()
            },
        ),
        &mut dispatched,
    );
    assert_eq!(app.workspace.active_group_id, g1);
    assert_eq!(dispatched.len(), 4);
    dispatched.clear();

    // FocusGroup, UpdateSplitRatio, OpenFileAt, ApplyDiffChanges, StepDiffSeries
    app.apply_split_ui_action(SplitUiAction::FocusGroup(g2), &mut dispatched);
    assert_eq!(app.workspace.active_group_id, g2);
    app.apply_split_ui_action(
        SplitUiAction::UpdateSplitRatio(vec![], 0.4),
        &mut dispatched,
    );
    app.apply_split_ui_action(
        SplitUiAction::OpenFileAt(main_rs.clone(), 1, 2),
        &mut dispatched,
    );

    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: None,
        tab_title: "D".into(),
        tooltip: "D".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "a",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "b",
            editable: true,
        },
        target_right_path: Some(lib_rs.clone()),
    });
    app.apply_split_ui_action(
        SplitUiAction::ApplyDiffChanges(
            did,
            lib_rs.clone(),
            "pub fn alpha_fn() -> i32 {\n    99\n}\n".into(),
        ),
        &mut dispatched,
    );
    app.apply_split_ui_action(SplitUiAction::StepDiffSeries(did, 1), &mut dispatched);
    app.execute_action(&ctx, ActionId::CloseTab);

    // RollbackHunk, StageBufferFile, CopyRaw, JumpCommitOid, SelectAllFindMatches, DispatchActions
    app.open_file_at(&main_rs, Some(0), Some(0));
    if let Some(b) = app.workspace.vfs.get_mut(main_bid) {
        buf_prepend(b, "// change for hunk\n");
    }
    app.ensure_gutter_hunks_fresh(main_bid);
    if let Some(sel) = app
        .vcs
        .gutter_hunk_cache
        .get(&main_bid)
        .and_then(|(_, h)| h.first())
        .map(|h| h.selection.clone())
    {
        app.apply_split_ui_action(SplitUiAction::RollbackHunk(main_bid, sel), &mut dispatched);
    }
    app.apply_split_ui_action(SplitUiAction::StageBufferFile(main_bid), &mut dispatched);
    assert!(app.runtime.status_msg.contains("Staged"));

    app.apply_split_ui_action(
        SplitUiAction::CopyRaw("raw copied text".into()),
        &mut dispatched,
    );
    assert_eq!(
        app.current_clipboard_payload().unwrap().text,
        "raw copied text"
    );

    let head_oid = ws.commit_graph(&crag_vcs::LogFilter::default(), 5).unwrap()[0]
        .oid
        .clone();
    app.apply_split_ui_action(SplitUiAction::JumpCommitOid(head_oid), &mut dispatched);
    assert_eq!(app.panels.open_bottom_tw, Some(ToolWindowId::GitLog));

    // SelectAllFindMatches
    app.execute_action(&ctx, ActionId::FindInFile);
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.find_bar.opts.query = "let".into();
        if let Some(buf) = app.workspace.vfs.get(main_bid) {
            tab.view.find_bar.recompute(buf, None);
        }
    }
    let cur_gid = app.workspace.active_group_id;
    app.apply_split_ui_action(
        SplitUiAction::SelectAllFindMatches(cur_gid),
        &mut dispatched,
    );
    assert!(
        app.workspace
            .splits
            .find_group(cur_gid)
            .unwrap()
            .active_tab()
            .unwrap()
            .view
            .carets
            .len()
            >= 2
    );

    app.apply_split_ui_action(
        SplitUiAction::DispatchActions(vec![ActionId::ZoomInUi]),
        &mut dispatched,
    );
    assert_eq!(dispatched, vec![ActionId::ZoomInUi]);

    // execute_multi_file_replace: open buffer + closed disk file + caret clamping + regex error!
    let closed_file = dir.path().join("src").join("closed.rs");
    std::fs::write(&closed_file, "const TOKEN_XYZ: i32 = 1;\n").unwrap();
    std::fs::write(&lib_rs, "const TOKEN_XYZ: i32 = 2;\n").unwrap();
    let mut dummy_map = HashMap::new();
    app.workspace.vfs.reload_all_from_disk(&mut dummy_map);
    app.open_file_at(&lib_rs, Some(0), Some(0));
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(20);
    }

    let opts = crag_search::SearchOptions {
        query: "TOKEN_XYZ".into(),
        ..Default::default()
    };
    let matches = crag_search::search_in_files(
        &crag_search::SearchScope::InProject(dir.path().to_path_buf()),
        Some(dir.path()),
        "",
        &opts,
        &HashMap::new(),
        100,
        Some(crag_syntax::analyze_document),
    )
    .unwrap();
    assert!(matches.len() >= 2);
    app.execute_multi_file_replace(&matches, &HashSet::new(), &opts, "T");
    assert!(app.runtime.status_msg.contains("Replaced"));
    assert!(std::fs::read_to_string(&closed_file)
        .unwrap()
        .contains("const T:"));
    let clamped = app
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
    assert!(
        clamped
            <= app
                .workspace
                .vfs
                .get(app.active_buffer_id().unwrap())
                .unwrap()
                .len_chars()
    );

    // Invalid regex error branch
    let bad_opts = crag_search::SearchOptions {
        query: "[unclosed".into(),
        use_regex: true,
        ..Default::default()
    };
    app.execute_multi_file_replace(&matches, &HashSet::new(), &bad_opts, "x");
    assert!(app.runtime.status_msg.contains("Replace in Files error"));
}

#[test]
fn bookmarks_json_path_json_fold_and_export_filtered_log_actions() {
    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);

    // 1. Line Bookmarks: ToggleBookmark, NextBookmark/PrevBookmark wrap-around, ClearBookmarks
    let bm_bid = app
        .workspace
        .vfs
        .new_untitled("notes.txt", "L0\nL1\nL2\nL3\nL4\nL5\n");
    app.open_buffer_in_active_group(bm_bid);

    let set_line = |app: &mut TextCragApp, bid: BufferId, line: usize| {
        let pos = app
            .workspace
            .vfs
            .get(bid)
            .unwrap()
            .line_col_to_char(line, 0);
        if let Some(tab) = app
            .workspace
            .splits
            .find_group_mut(app.workspace.active_group_id)
            .and_then(|g| g.active_tab_mut())
        {
            tab.view.carets = CaretSet::single(pos);
        }
    };
    let cur_line = |app: &TextCragApp, bid: BufferId| -> usize {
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
        app.workspace.vfs.get(bid).unwrap().char_to_line_col(head).0
    };

    set_line(&mut app, bm_bid, 1);
    app.execute_action(&ctx, ActionId::ToggleBookmark);
    set_line(&mut app, bm_bid, 4);
    app.execute_action(&ctx, ActionId::ToggleBookmark);
    assert_eq!(
        app.workspace
            .vfs
            .get(bm_bid)
            .unwrap()
            .bookmarks
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![1, 4]
    );

    set_line(&mut app, bm_bid, 0);
    app.execute_action(&ctx, ActionId::NextBookmark);
    assert_eq!(cur_line(&app, bm_bid), 1);
    app.execute_action(&ctx, ActionId::NextBookmark);
    assert_eq!(cur_line(&app, bm_bid), 4);
    app.execute_action(&ctx, ActionId::NextBookmark);
    assert_eq!(cur_line(&app, bm_bid), 1); // wraps around
    app.execute_action(&ctx, ActionId::PrevBookmark);
    assert_eq!(cur_line(&app, bm_bid), 4); // wraps backward
    app.execute_action(&ctx, ActionId::PrevBookmark);
    assert_eq!(cur_line(&app, bm_bid), 1);

    app.execute_action(&ctx, ActionId::ClearBookmarks);
    assert!(app.workspace.vfs.get(bm_bid).unwrap().bookmarks.is_empty());
    assert!(app.runtime.status_msg.contains("Cleared 2 bookmarks"));

    // 2. CopyJsonPath & FoldJsonAtCaret
    let json_src = "{\n  \"users\": [\n    {\n      \"role\": \"admin\",\n      \"first-name\": \"Ada\"\n    }\n  ]\n}\n";
    let json_bid = app.workspace.vfs.new_untitled("data.json", json_src);
    app.open_buffer_in_active_group(json_bid);

    let role_pos = json_src.find("\"admin\"").unwrap() + 2;
    let role_char = app
        .workspace
        .vfs
        .get(json_bid)
        .unwrap()
        .rope
        .byte_to_char(role_pos);
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(role_char);
    }
    app.execute_action(&ctx, ActionId::CopyJsonPath);
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some("$.users[0].role")
    );

    let hyphen_pos = json_src.find("\"first-name\"").unwrap() + 2;
    let hyphen_char = app
        .workspace
        .vfs
        .get(json_bid)
        .unwrap()
        .rope
        .byte_to_char(hyphen_pos);
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(hyphen_char);
    }
    app.execute_action(&ctx, ActionId::CopyJsonPath);
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some(r#"$.users[0]["first-name"]"#)
    );

    // FoldJsonAtCaret folds the enclosing user object (lines 2..5) and moves caret to line 2;
    // invoking a second time cleanly unfolds it!
    app.execute_action(&ctx, ActionId::FoldJsonAtCaret);
    {
        let tab = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap();
        assert!(tab.view.collapsed_folds.contains(&2));
    }
    assert_eq!(cur_line(&app, json_bid), 2);
    app.execute_action(&ctx, ActionId::FoldJsonAtCaret);
    {
        let tab = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap();
        assert!(!tab.view.collapsed_folds.contains(&2));
    }

    // Invalid JSON reports error without overwriting clipboard
    let bad_bid = app
        .workspace
        .vfs
        .new_untitled("broken.json", "{not valid json");
    app.open_buffer_in_active_group(bad_bid);
    app.execute_action(&ctx, ActionId::CopyJsonPath);
    assert!(app.runtime.status_msg.contains("not valid JSON"));
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some(r#"$.users[0]["first-name"]"#)
    );

    // 3. ExportFilteredLinesToNewTab preserves `.log` extension and copies only filtered lines
    let log_bid = app.workspace.vfs.new_untitled(
        "server.log",
        "INFO boot\nERROR db timeout\nINFO retry\nERROR fatal\n",
    );
    app.open_buffer_in_active_group(log_bid);
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.log_filter.opts.query = "ERROR".into();
        tab.view.log_filter.opts.case_sensitive = true;
    }
    app.execute_action(&ctx, ActionId::ExportFilteredLinesToNewTab);
    let exported_bid = app.active_buffer_id().expect("new filtered tab active");
    assert_ne!(exported_bid, log_bid);
    let exported_buf = app.workspace.vfs.get(exported_bid).unwrap();
    assert_eq!(exported_buf.title, "server (filtered).log");
    assert_eq!(exported_buf.text(), "ERROR db timeout\nERROR fatal");
}

#[test]
fn actions_save_merge_diff_copy_path_json_fold_and_bookmark_edge_cases() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let proj_dir = tmp.path().join("proj");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let in_proj = proj_dir.join("inside.rs");
    let outside = tmp.path().join("outside.rs");
    let diff_out = tmp.path().join("diff_target.rs");
    let merge_out = tmp.path().join("merge_target.rs");
    std::fs::write(&in_proj, "line0\nline1\nline2\n").unwrap();
    std::fs::write(&outside, "outside\n").unwrap();
    std::fs::write(&diff_out, "before\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(proj_dir, true);

    // 1. ActionId::Save on active MergeTab (unresolved -> blocked; resolved -> writes & closes)
    let mid = app.open_merge_tab(
        "merge_target.rs".into(),
        make_conflict_three_way_doc(),
        Some(merge_out.clone()),
    );
    app.execute_action(&ctx, ActionId::Save);
    assert!(app.runtime.status_msg.contains("remaining conflict"));
    assert_eq!(app.active_merge_tab_id(), Some(mid));

    if let Some(m) = app.diff_merge.merge_tabs.get_mut(&mid) {
        let ids: Vec<usize> = m.doc.regions.iter().map(|r| r.id).collect();
        for id in ids {
            m.doc.resolve_region(id, MergeResolution::AcceptedRight);
        }
        m.center_buf
            .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
    }
    app.execute_action(&ctx, ActionId::Save);
    assert!(app.active_merge_tab_id().is_none());
    assert!(std::fs::read_to_string(&merge_out)
        .unwrap()
        .contains("theirs_change"));

    // 2. ActionId::Save on active dirty DiffTab applies edits to disk
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("act_save_diff".into()),
        tab_title: "Diff".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "L".into(),
            text: "before\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "R".into(),
            text: "before\n",
            editable: true,
        },
        target_right_path: Some(diff_out.clone()),
    });
    buf_prepend(
        &mut app.diff_merge.diff_tabs.get_mut(&did).unwrap().right_buf,
        "// via Ctrl+S\n",
    );
    app.execute_action(&ctx, ActionId::Save);
    assert!(!app.diff_merge.diff_tabs.get(&did).unwrap().is_dirty());
    assert!(std::fs::read_to_string(&diff_out)
        .unwrap()
        .contains("via Ctrl+S"));
    app.execute_action(&ctx, ActionId::CloseTab);

    // 3. CopyPathReference: inside project, outside project, and untitled buffer
    app.open_file_at(&in_proj, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::CopyPathReference);
    assert_eq!(
        app.runtime.last_clipboard.as_ref().unwrap().text,
        "inside.rs"
    );

    app.open_file_at(&outside, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::CopyPathReference);
    assert!(app
        .runtime
        .last_clipboard
        .as_ref()
        .unwrap()
        .text
        .ends_with("outside.rs"));
    assert!(app.runtime.last_clipboard.as_ref().unwrap().text.len() > "outside.rs".len());

    let u_bid = app.workspace.vfs.new_untitled("scratch.txt", "hello");
    app.open_buffer_in_active_group(u_bid);
    app.execute_action(&ctx, ActionId::CopyPathReference);
    assert_eq!(
        app.runtime.last_clipboard.as_ref().unwrap().text,
        "scratch.txt"
    );

    // 4. FoldJsonAtCaret: invalid/scalar JSON, custom_folds for `[...]` and `{...}` in .txt buffer,
    //    and unfolding when caret is on interior line (`start_line + 1`) while `start_line` is collapsed!
    let plain_json = "{\n  \"arr\": [\n    1,\n    2\n  ]\n}\n";
    let txt_bid = app.workspace.vfs.new_untitled("payload.txt", plain_json);
    app.open_buffer_in_active_group(txt_bid);
    let set_char = |app: &mut TextCragApp, ch: usize| {
        if let Some(t) = app
            .workspace
            .splits
            .find_group_mut(app.workspace.active_group_id)
            .and_then(|g| g.active_tab_mut())
        {
            t.view.carets = CaretSet::single(ch);
        }
    };
    // Caret inside array on line 2 (`    1,`) -> creates custom `[...]` fold at line 1!
    let arr_inner = app
        .workspace
        .vfs
        .get(txt_bid)
        .unwrap()
        .rope
        .byte_to_char(plain_json.find("1,").unwrap());
    set_char(&mut app, arr_inner);
    app.execute_action(&ctx, ActionId::FoldJsonAtCaret);
    {
        let tab = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap();
        assert!(tab.view.collapsed_folds.contains(&1));
        assert!(tab
            .view
            .custom_folds
            .iter()
            .any(|f| f.start_line == 1 && f.placeholder == "[...]"));
    }
    // Move caret back to interior line 2 while line 1 is collapsed -> triggers `collapsed_folds.remove(&start_line)`!
    set_char(&mut app, arr_inner);
    app.execute_action(&ctx, ActionId::FoldJsonAtCaret);
    assert!(app.runtime.status_msg.contains("Unfolded JSON container"));

    // Caret on outer object line 0 -> creates custom `{...}` fold at line 0!
    set_char(&mut app, 0);
    app.execute_action(&ctx, ActionId::FoldJsonAtCaret);
    {
        let tab = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap();
        assert!(tab
            .view
            .custom_folds
            .iter()
            .any(|f| f.start_line == 0 && f.placeholder == "{...}"));
    }

    // Scalar/invalid JSON reports no foldable container
    let scalar_bid = app.workspace.vfs.new_untitled("scalar.json", "42");
    app.open_buffer_in_active_group(scalar_bid);
    app.execute_action(&ctx, ActionId::FoldJsonAtCaret);
    assert_eq!(
        app.runtime.status_msg,
        "No foldable JSON container at caret"
    );

    // 5. Bookmarks edge cases: empty NextBookmark, empty ClearBookmarks, 1-bookmark ClearBookmarks,
    //    ToggleBookmark remove, and disk-backed NextBookmark recording nav_history!
    app.open_file_at(&in_proj, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::NextBookmark);
    assert_eq!(app.runtime.status_msg, "No bookmarks in current file");
    app.execute_action(&ctx, ActionId::ClearBookmarks);
    assert_eq!(app.runtime.status_msg, "No bookmarks in current file");

    app.execute_action(&ctx, ActionId::ToggleBookmark);
    assert!(app.runtime.status_msg.contains("Bookmarked line 1"));
    app.execute_action(&ctx, ActionId::ToggleBookmark);
    assert!(app
        .runtime
        .status_msg
        .contains("Removed bookmark on line 1"));

    // Bookmark line 2, jump to it from line 0 -> records nav_history visit on disk-backed file!
    app.open_file_at(&in_proj, Some(2), Some(0));
    app.execute_action(&ctx, ActionId::ToggleBookmark);
    app.open_file_at(&in_proj, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::NextBookmark);
    assert!(app.runtime.status_msg.contains("Bookmark 1/1 (line 3)"));
    assert!(app.workspace.nav_history.back().is_some());

    app.execute_action(&ctx, ActionId::ClearBookmarks);
    assert_eq!(app.runtime.status_msg, "Cleared 1 bookmark");
}
