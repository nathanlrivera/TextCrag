use super::harness::*;
use crate::app::split_canvas::SplitUiAction;
use crate::app::*;
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crate::popups::settings_dialog::SettingsSection;
use crate::tool_windows::project_tree::FileOpModal;
use crate::widgets::tabs_and_splits::TabBarAction;
use crag_core::{all_actions, ActionId, Caret, IndentStyle, LineEnding};
use crag_vcs::{MergeResolution, PartialCommitFile, ThreeWayDocument};
use egui::Key;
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
    assert_eq!(app.cfg.ui_font_size, 16.0);
    exec!(ActionId::ZoomOutUi);
    assert_eq!(app.cfg.ui_font_size, 15.0);
    exec!(ActionId::ResetUiZoom);
    assert_eq!(app.cfg.ui_font_size, 15.0);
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

#[test]
fn view_toggle_actions_persist_config_to_disk() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let cfg_path = tmp.path().join("settings.toml");

    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            show_whitespaces: false,
            soft_wrap: false,
            subword_navigation: false,
            show_indent_guides: false,
            show_navigation_bar: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        false,
    );
    app.runtime.test_persistence_dir = Some(tmp.path().to_path_buf());
    app.save_config();

    app.execute_action(&ctx, ActionId::ToggleShowWhitespaces);
    assert!(AppConfig::load_from_path(&cfg_path).show_whitespaces);

    app.execute_action(&ctx, ActionId::ToggleSoftWrap);
    assert!(AppConfig::load_from_path(&cfg_path).soft_wrap);

    app.execute_action(&ctx, ActionId::ToggleSubwordNavigation);
    assert!(AppConfig::load_from_path(&cfg_path).subword_navigation);

    app.execute_action(&ctx, ActionId::ToggleIndentGuides);
    assert!(AppConfig::load_from_path(&cfg_path).show_indent_guides);

    app.execute_action(&ctx, ActionId::ToggleNavigationBar);
    assert!(AppConfig::load_from_path(&cfg_path).show_navigation_bar);
}

#[test]
fn pure_actions_resolve_start_dir_and_comment_prefix() {
    use crate::app::actions::{line_comment_prefix_for_buffer, resolve_start_dir};
    use crag_syntax::LanguageId;
    use std::path::{Path, PathBuf};

    assert_eq!(
        resolve_start_dir(
            Some(Path::new("/repo/src/main.rs")),
            Some(Path::new("/repo"))
        ),
        Some(PathBuf::from("/repo/src"))
    );
    assert_eq!(
        resolve_start_dir(None, Some(Path::new("/repo"))),
        Some(PathBuf::from("/repo"))
    );
    assert_eq!(resolve_start_dir(None, None), None);

    assert_eq!(
        line_comment_prefix_for_buffer(
            Some(Path::new("settings.jsonc")),
            "settings.jsonc",
            LanguageId::Json
        ),
        "//"
    );
    assert_eq!(
        line_comment_prefix_for_buffer(None, "config.JSON5", LanguageId::Json),
        "//"
    );
    assert_eq!(
        line_comment_prefix_for_buffer(Some(Path::new("lib.rs")), "lib.rs", LanguageId::Rust),
        "//"
    );
    assert_eq!(
        line_comment_prefix_for_buffer(
            Some(Path::new("script.py")),
            "script.py",
            LanguageId::Python
        ),
        "#"
    );
}

#[test]
fn pure_actions_json_transform_and_status_formatting() {
    use crate::app::actions::{
        apply_json_transform, format_json_transform_status, JsonTransformOutcome,
    };
    use crag_core::{BufferId, CaretSet, TextBuffer};
    use crag_syntax::format_json;

    let mut buf = TextBuffer::from_str(BufferId(1), "data.json", r#"{"b":1,"a":2}"#);
    let mut carets = CaretSet::single(0);
    let out = apply_json_transform(&mut buf, &mut carets, format_json);
    assert_eq!(out, JsonTransformOutcome::Applied);
    assert_eq!(
        format_json_transform_status(&out, "Formatted", "Already", "Invalid"),
        "Formatted"
    );

    let out_again = apply_json_transform(&mut buf, &mut carets, format_json);
    assert_eq!(out_again, JsonTransformOutcome::Unchanged);
    assert_eq!(
        format_json_transform_status(&out_again, "Formatted", "Already", "Invalid"),
        "Already"
    );

    buf.read_only = true;
    let out_ro = apply_json_transform(&mut buf, &mut carets, format_json);
    assert_eq!(out_ro, JsonTransformOutcome::ReadOnly("data.json".into()));
    assert_eq!(
        format_json_transform_status(&out_ro, "Formatted", "Already", "Invalid"),
        "data.json is read-only"
    );

    buf.is_binary = true;
    let out_bin = apply_json_transform(&mut buf, &mut carets, format_json);
    assert_eq!(out_bin, JsonTransformOutcome::Binary("data.json".into()));
    assert_eq!(
        format_json_transform_status(&out_bin, "Formatted", "Already", "Invalid"),
        "data.json is a read-only binary preview"
    );

    let mut invalid_buf = TextBuffer::from_str(BufferId(2), "bad.json", "{not json");
    let out_inv = apply_json_transform(&mut invalid_buf, &mut carets, format_json);
    assert_eq!(out_inv, JsonTransformOutcome::Invalid);
    assert_eq!(
        format_json_transform_status(&out_inv, "Formatted", "Already", "Invalid"),
        "Invalid"
    );
}

#[test]
fn pure_actions_code_nav_pos_filters_comments_and_strings() {
    use crate::app::actions::{compute_code_nav_pos, CodeNavTarget};
    use crag_core::{BufferId, TextBuffer};
    use crag_syntax::{IncrementalTreeCache, LanguageId};

    let src = "fn demo() {\n    let s = \"}\"; // }\n    let x = 1;\n}\n";
    let buf = TextBuffer::from_str(BufferId(1), "demo.rs", src);
    let mut cache = IncrementalTreeCache::default();
    let snap = cache.analyze_rope(
        buf.id,
        LanguageId::Rust,
        &buf.rope,
        buf.version,
        0,
        &[],
        true,
    );
    let open_brace = src.find('{').unwrap();
    let real_close_brace = src.rfind('}').unwrap();
    let inside_body = src.find("let x").unwrap();

    assert_eq!(
        compute_code_nav_pos(&buf, open_brace, Some(&snap), CodeNavTarget::MatchingBrace),
        Some(real_close_brace)
    );
    assert_eq!(
        compute_code_nav_pos(&buf, inside_body, Some(&snap), CodeNavTarget::BlockStart),
        Some(open_brace)
    );
    assert_eq!(
        compute_code_nav_pos(&buf, inside_body, Some(&snap), CodeNavTarget::BlockEnd),
        Some(real_close_brace)
    );
}

#[test]
fn pure_actions_format_multi_file_replace_status() {
    use crate::app::actions::format_multi_file_replace_status;

    assert_eq!(
        format_multi_file_replace_status(5, 2, 0, &[]),
        "Replaced 5 occurrence(s) across 2 file(s)"
    );
    assert_eq!(
        format_multi_file_replace_status(
            3,
            1,
            1,
            &["a.rs (read-only)".into(), "b.rs (binary file)".into()]
        ),
        "Replaced 3 occurrence(s) across 1 file(s) (1 dirty open file(s) updated in memory, not saved); skipped 2 file(s): a.rs (read-only), b.rs (binary file)"
    );
    let many: Vec<String> = (1..=5).map(|i| format!("f{i}.rs (ro)")).collect();
    assert_eq!(
        format_multi_file_replace_status(1, 1, 0, &many),
        "Replaced 1 occurrence(s) across 1 file(s); skipped 5 file(s): f1.rs (ro), f2.rs (ro), f3.rs (ro) (+2 more)"
    );
}

#[test]
fn json_actions_preserve_large_integer_on_disk() {
    let ctx = crate::theme::test_egui_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let json_path = tmp.path().join("config.json");
    let orig = r#"{"z":900719925474099312345,"a":{"y":2,"b":[true,false,null]},"exp":1.25e-11}"#;
    std::fs::write(&json_path, orig).unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_file_at(&json_path, None, None);
    let bid = app.active_buffer_id().unwrap();

    for act in [
        ActionId::FormatJson,
        ActionId::MinifyJson,
        ActionId::SortJsonKeys,
    ] {
        // Reset to original input before each command independently
        if let Some(b) = app.workspace.vfs.get_mut(bid) {
            let mut cs = CaretSet::single(0);
            b.replace_all_text(orig, &mut cs);
        }
        app.execute_action(&ctx, act);
        let text = app.workspace.vfs.get(bid).unwrap().text();
        assert!(
            text.contains("900719925474099312345"),
            "{act:?} rounded large integer: {text}"
        );
        assert!(
            !text.contains("9.007199254740993e+20"),
            "{act:?} produced scientific notation rounding: {text}"
        );
    }

    // Save sorted output to disk and verify exact integer persists
    app.execute_action(&ctx, ActionId::Save);
    let saved = std::fs::read_to_string(&json_path).unwrap();
    assert!(saved.contains("900719925474099312345"));
    assert!(saved.find("\"a\"").unwrap() < saved.find("\"z\"").unwrap());
}

#[test]
fn alt1_alt2_do_not_insert_digits_into_focused_editor() {
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        keymap_preset: crag_core::KeymapPreset::ClassicIdeWindowsLinux,
        keymap_onboarded: true,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    let bid = app.workspace.vfs.new_untitled("notes.txt", "hello");
    app.open_buffer_in_active_group(bid);
    app.panels.open_left_tw = None;
    app.panels.focus = FocusTarget::Editor;

    let mut raw_alt1 = make_raw(1280.0, 800.0);
    raw_alt1.modifiers = egui::Modifiers::ALT;
    raw_alt1.events.push(egui::Event::Key {
        key: Key::Num1,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::ALT,
    });
    raw_alt1.events.push(egui::Event::Text("1".into()));
    let _ = run_frame(&ctx, &mut app, raw_alt1);
    assert_eq!(app.panels.open_left_tw, Some(ToolWindowId::Project));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "hello");
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Refocus editor and press Alt+2
    app.panels.focus = FocusTarget::Editor;
    let mut raw_alt2 = make_raw(1280.0, 800.0);
    raw_alt2.modifiers = egui::Modifiers::ALT;
    raw_alt2.events.push(egui::Event::Key {
        key: Key::Num2,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::ALT,
    });
    raw_alt2.events.push(egui::Event::Text("2".into()));
    let _ = run_frame(&ctx, &mut app, raw_alt2);
    assert_eq!(app.panels.open_left_tw, Some(ToolWindowId::Commit));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "hello");
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Refocus editor and type unmodified "1" and "2" -> inserts normally
    app.panels.focus = FocusTarget::Editor;
    let mut raw_plain = make_raw(1280.0, 800.0);
    raw_plain.events.push(egui::Event::Key {
        key: Key::Num1,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    raw_plain.events.push(egui::Event::Text("1".into()));
    raw_plain.events.push(egui::Event::Key {
        key: Key::Num2,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    raw_plain.events.push(egui::Event::Text("2".into()));
    let _ = run_frame(&ctx, &mut app, raw_plain);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "12hello");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());
}

#[test]
fn typing_over_multiline_selection_does_not_crash() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("lines.txt");
    let orig = "red\nred\nblue\nKEEP\nTAIL\n";
    std::fs::write(&f, orig).unwrap();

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
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));

    // Ctrl+A, then type 'x' in a live frame (previously panicked in ropey::Rope::line_to_char)
    app.execute_action(&ctx, ActionId::SelectAll);
    let mut raw_x = make_raw(1280.0, 800.0);
    raw_x.events.push(egui::Event::Text("x".into()));
    let _ = run_frame(&ctx, &mut app, raw_x);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "x");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());

    // Undo restores original multiline text
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), orig);

    // Partial multiline selection: select first 3 lines ("red\nred\nblue\n") and type 'y'
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::from_carets(vec![Caret::selection(0, 13)], 0, false);
    }
    let mut raw_y = make_raw(1280.0, 800.0);
    raw_y.events.push(egui::Event::Text("y".into()));
    let _ = run_frame(&ctx, &mut app, raw_y);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), "yKEEP\nTAIL\n");
    assert!(app.workspace.vfs.get(bid).unwrap().is_dirty());
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), orig);
}

#[test]
fn json_commands_preserve_duplicate_members() {
    let tmp = tempfile::tempdir().unwrap();
    let input = r#"{"id":1,"id":2,"other":3}"#;
    let ctx = crate::theme::test_egui_ctx();

    for (name, action) in [
        ("format.json", ActionId::FormatJson),
        ("minify.json", ActionId::MinifyJson),
        ("sort.json", ActionId::SortJsonKeys),
    ] {
        let f = tmp.path().join(name);
        std::fs::write(&f, input).unwrap();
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
        app.execute_action(&ctx, action);
        app.execute_action(&ctx, ActionId::Save);

        let saved = std::fs::read_to_string(&f).unwrap();
        let id1 = saved
            .find("\"id\": 1")
            .or_else(|| saved.find("\"id\":1"))
            .unwrap_or_else(|| panic!("{action:?} dropped first duplicate member: {saved}"));
        let id2 = saved
            .find("\"id\": 2")
            .or_else(|| saved.find("\"id\":2"))
            .unwrap_or_else(|| panic!("{action:?} dropped second duplicate member: {saved}"));
        let other = saved
            .find("\"other\": 3")
            .or_else(|| saved.find("\"other\":3"))
            .unwrap_or_else(|| panic!("{action:?} dropped other member: {saved}"));
        assert!(id1 < id2, "{action:?} reordered duplicate keys: {saved}");
        assert!(other > 0);
        assert_eq!(
            app.workspace.vfs.get(bid).unwrap().text(),
            saved.replace("\r\n", "\n")
        );
    }
}

#[test]
fn line_editing_and_bookmarks_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = crate::theme::test_egui_ctx();
    let cfg = AppConfig {
        auto_save_idle_enabled: false,
        auto_save_on_focus_loss: false,
        keymap_onboarded: true,
        ensure_final_newline: false,
        ..Default::default()
    };

    // Bug 4: Delete Duplicate Lines keeps selection ending right before KEEP
    let f4 = tmp.path().join("lines.txt");
    std::fs::write(&f4, "red\nred\nblue\nKEEP\nTAIL\n").unwrap();
    let mut app = TextCragApp::new_with_config(cfg.clone(), None, None, None, true);
    app.open_file_at(&f4, None, None);
    let b4 = app.active_buffer_id().unwrap();
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::from_carets(vec![Caret::selection(0, 13)], 0, false);
    }
    app.execute_action(&ctx, ActionId::DeleteDuplicateLines);
    assert_eq!(
        app.workspace.vfs.get(b4).unwrap().text(),
        "red\nblue\nKEEP\nTAIL\n"
    );
    let sel_after = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .unwrap()
        .active_tab()
        .unwrap()
        .view
        .carets
        .primary()
        .range();
    assert_eq!(sel_after, (0, 9));
    let mut raw_x = make_raw(1280.0, 800.0);
    raw_x.events.push(egui::Event::Text("x".into()));
    let _ = run_frame(&ctx, &mut app, raw_x);
    assert_eq!(app.workspace.vfs.get(b4).unwrap().text(), "xKEEP\nTAIL\n");

    // Bugs 6 & 7: Move Line Down -> Undo -> Redo preserves caret on `two` and bookmarks follow
    let f6 = tmp.path().join("moves.txt");
    std::fs::write(&f6, "one\ntwo\nthree\nfour\n").unwrap();
    app.open_file_at(&f6, Some(1), Some(0));
    let b6 = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(b6).unwrap().toggle_bookmark(1); // `two`
    app.workspace.vfs.get_mut(b6).unwrap().toggle_bookmark(3); // `four`

    app.execute_action(&ctx, ActionId::MoveLineDown);
    assert_eq!(
        app.workspace
            .vfs
            .get(b6)
            .unwrap()
            .bookmarks
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![2, 3]
    );
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(
        app.workspace
            .vfs
            .get(b6)
            .unwrap()
            .bookmarks
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![1, 3]
    );
    app.execute_action(&ctx, ActionId::Redo);
    assert_eq!(
        app.workspace
            .vfs
            .get(b6)
            .unwrap()
            .bookmarks
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![2, 3]
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut raw_type = make_raw(1280.0, 800.0);
    raw_type.events.push(egui::Event::Text("x".into()));
    let _ = run_frame(&ctx, &mut app, raw_type);
    assert_eq!(
        app.workspace.vfs.get(b6).unwrap().text(),
        "one\nthree\nxtwo\nfour\n"
    );

    // Bug 8: Convert Indents to Spaces preserves visual column when tab follows space
    let f8 = tmp.path().join("mixed.txt");
    std::fs::write(&f8, " \tfirst\n    second\n").unwrap();
    app.open_file_at(&f8, None, None);
    let b8 = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(b8).unwrap().indent_style = IndentStyle::Spaces(4);
    app.execute_action(&ctx, ActionId::ConvertIndentsToSpaces);
    app.execute_action(&ctx, ActionId::Save);
    assert_eq!(
        std::fs::read_to_string(&f8).unwrap().replace("\r\n", "\n"),
        "    first\n    second\n"
    );

    // Bug 9: Delete Line at EOF preserves preceding line's newline (78 0A)
    let f9 = tmp.path().join("rules.txt");
    std::fs::write(&f9, b"x\nlast\n").unwrap();
    app.open_file_at(&f9, Some(1), Some(0));
    let b9 = app.active_buffer_id().unwrap();
    app.workspace.vfs.get_mut(b9).unwrap().line_ending = LineEnding::Lf;
    app.execute_action(&ctx, ActionId::DeleteLine);
    app.execute_action(&ctx, ActionId::Save);
    assert_eq!(std::fs::read(&f9).unwrap(), b"x\n");
}

#[test]
fn clipboard_events_find_selection_brace_nav_and_last_edit_regressions() {
    let ctx = crate::theme::test_egui_ctx();
    let tmp = tempfile::tempdir().unwrap();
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

    // Bug 10: Windows Event::Copy / Event::Cut / Event::Paste through render_frame
    let clip_f = tmp.path().join("clip.txt");
    std::fs::write(&clip_f, "alpha beta").unwrap();
    let mut app = make_app();
    app.open_file_at(&clip_f, None, None);
    let clip_bid = app.active_buffer_id().unwrap();
    app.panels.open_left_tw = None;
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 760.0));
    // Paste external text via Event::Paste
    let mut r_paste = make_raw(1200.0, 760.0);
    r_paste.events.push(egui::Event::Paste("START ".into()));
    let _ = run_frame(&ctx, &mut app, r_paste);
    assert_eq!(
        app.workspace.vfs.get(clip_bid).unwrap().text(),
        "START alpha beta"
    );
    // Select "alpha" (6..11), send Event::Copy, then move to end and send Event::Paste
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::from_carets(vec![Caret::selection(6, 11)], 0, false);
    }
    let mut r_copy = make_raw(1200.0, 760.0);
    r_copy.events.push(egui::Event::Copy);
    let _ = run_frame(&ctx, &mut app, r_copy);
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some("alpha")
    );
    // Cut "alpha" via Event::Cut
    let mut r_cut = make_raw(1200.0, 760.0);
    r_cut.events.push(egui::Event::Cut);
    let _ = run_frame(&ctx, &mut app, r_cut);
    assert_eq!(
        app.workspace.vfs.get(clip_bid).unwrap().text(),
        "START  beta"
    );

    // Bug 11: Reopening Find with empty selection clears obsolete in_selection range
    let find_f = tmp.path().join("find.txt");
    std::fs::write(&find_f, "aa\nbb\ncat\n").unwrap();
    app.open_file_at(&find_f, None, None);
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.find_bar.opts.in_selection = Some((0, 6));
        tab.view.find_bar.opts.query = "cat".into();
        tab.view.carets = CaretSet::single(10); // EOF, no selection
    }
    app.execute_action(&ctx, ActionId::FindInFile);
    let tab = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap();
    assert!(
        tab.view.find_bar.opts.in_selection.is_none(),
        "reopening Find with no selection must clear obsolete in_selection"
    );
    assert_eq!(tab.view.find_bar.matches.len(), 1);

    // Bug 17: Rust brace & block navigation ignore string and comment braces
    let braces_f = tmp.path().join("braces.rs");
    let braces_src = "fn demo() {\n    let s = \"}\";\n    // {\n    let x = 1;\n}\n";
    std::fs::write(&braces_f, braces_src).unwrap();
    app.open_file_at(&braces_f, Some(0), Some(10)); // on opening '{'
    let b_bid = app.active_buffer_id().unwrap();
    app.execute_action(&ctx, ActionId::MoveToMatchingBrace);
    let head1 = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .carets
        .primary()
        .head;
    assert_eq!(
        app.workspace
            .vfs
            .get(b_bid)
            .unwrap()
            .char_to_line_col(head1),
        (4, 0),
        "MoveToMatchingBrace must skip string '}}' and land on function closing brace"
    );
    // From line 4 (`    let x = 1;`, 0-based line 3), MoveToCodeBlockStart must skip `// {`
    app.open_file_at(&braces_f, Some(3), Some(4));
    app.execute_action(&ctx, ActionId::MoveToCodeBlockStart);
    let head2 = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .carets
        .primary()
        .head;
    assert_eq!(
        app.workspace
            .vfs
            .get(b_bid)
            .unwrap()
            .char_to_line_col(head2),
        (0, 10),
        "MoveToCodeBlockStart must skip comment '{{' and land on function opening brace"
    );

    // Bug 18: LastEditLocation tracks DuplicateLineOrSelection in file B over older edit in file A
    let fa = tmp.path().join("file_a.txt");
    let fb = tmp.path().join("file_b.txt");
    let fc = tmp.path().join("file_c.txt");
    let long_a: String = (1..=20)
        .map(|i| format!("line_{i:02} content here\n"))
        .collect();
    std::fs::write(&fa, &long_a).unwrap();
    std::fs::write(&fb, "first line\nsecond line\n").unwrap();
    std::fs::write(&fc, "third file\n").unwrap();
    let mut nav_app = make_app();
    nav_app.open_file_at(&fa, Some(0), Some(0));
    let bid_a = nav_app.active_buffer_id().unwrap();
    nav_app
        .workspace
        .nav_history
        .record_edit(crag_core::canonicalize_loose(&fa), 0, 0);
    nav_app.open_file_at(&fb, Some(0), Some(0));
    nav_app.execute_action(&ctx, ActionId::DuplicateLineOrSelection);
    nav_app.execute_action(&ctx, ActionId::Save);
    nav_app.open_file_at(&fa, Some(0), Some(0));
    nav_app.execute_action(&ctx, ActionId::LastEditLocation);
    let cur_path = nav_app
        .workspace
        .vfs
        .get(nav_app.active_buffer_id().unwrap())
        .and_then(|b| b.path.clone())
        .unwrap();
    assert_eq!(
        cur_path,
        crag_core::canonicalize_loose(&fb),
        "LastEditLocation must jump to file B duplicated via Ctrl+D"
    );
    let _ = bid_a;

    // Bug 19: Navigate Back returns to file A at line 16, col 7 after opening B from Project (line = None)
    let mut back_app = make_app();
    back_app.open_file_at(&fc, None, None);
    back_app.open_file_at(&fa, None, None);
    // Simulate clicking line 16, col 7 (0-based 15, 6)
    let fa_bid = back_app.active_buffer_id().unwrap();
    let pos_16_7 = back_app
        .workspace
        .vfs
        .get(fa_bid)
        .unwrap()
        .line_col_to_char(15, 6);
    if let Some(tab) = back_app
        .workspace
        .splits
        .find_group_mut(back_app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = CaretSet::single(pos_16_7);
    }
    back_app
        .workspace
        .nav_history
        .record_visit(crag_core::canonicalize_loose(&fa), 15, 6);
    // Open B from Project (`open_file_at(&fb, None, None)`)
    back_app.open_file_at(&fb, None, None);
    // Navigate Back once -> must return to A at line 16, col 7 (not skip A to C!)
    back_app.execute_action(&ctx, ActionId::NavigateBack);
    let back_bid = back_app.active_buffer_id().unwrap();
    let back_buf = back_app.workspace.vfs.get(back_bid).unwrap();
    assert_eq!(
        back_buf.path.as_deref(),
        Some(crag_core::canonicalize_loose(&fa).as_path())
    );
    let back_head = back_app
        .workspace
        .splits
        .find_group(back_app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .carets
        .primary()
        .head;
    assert_eq!(back_buf.char_to_line_col(back_head), (15, 6));

    // Bug 20: ReopenClosedTab restores caret position (line 9, col 9 -> 0-based (8, 8))
    back_app.open_file_at(&fa, Some(8), Some(8));
    back_app.execute_action(&ctx, ActionId::CloseTab);
    back_app.execute_action(&ctx, ActionId::ReopenClosedTab);
    let re_bid = back_app.active_buffer_id().unwrap();
    let re_buf = back_app.workspace.vfs.get(re_bid).unwrap();
    assert_eq!(
        re_buf.path.as_deref(),
        Some(crag_core::canonicalize_loose(&fa).as_path())
    );
    let re_head = back_app
        .workspace
        .splits
        .find_group(back_app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .carets
        .primary()
        .head;
    assert_eq!(
        re_buf.char_to_line_col(re_head),
        (8, 8),
        "ReopenClosedTab must restore line 9, col 9"
    );
}

#[test]
fn load_disk_failure_merge_output_and_two_split_single_replace() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();

    // 1. Failed Load Disk Changes preserves conflict banner and local draft
    let load_fail_path = tmp.path().join("load_fail.rs");
    std::fs::write(&load_fail_path, "v0\n").unwrap();
    let mut app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            auto_save_idle_enabled: false,
            auto_save_on_focus_loss: false,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    app.open_file_at(&load_fail_path, None, None);
    let bid_fail = app.active_buffer_id().unwrap();
    buf_prepend(
        app.workspace.vfs.get_mut(bid_fail).unwrap(),
        "// unsaved draft\n",
    );
    std::fs::write(&load_fail_path, "external_v1\n").unwrap();
    app.workspace
        .vfs
        .queue_conflict_from_disk(bid_fail)
        .unwrap();
    assert!(app.workspace.vfs.has_conflict(bid_fail));

    // Delete file before clicking Load Disk Changes -> reload fails, conflict & draft preserved
    std::fs::remove_file(&load_fail_path).unwrap();
    assert!(click_label(
        &ctx,
        &mut app,
        "Load Disk Changes",
        1200.0,
        800.0
    ));
    assert!(app
        .runtime
        .status_msg
        .contains("Failed to load disk changes"));
    assert!(app.workspace.vfs.has_conflict(bid_fail));
    assert_eq!(
        app.workspace.vfs.get(bid_fail).unwrap().text(),
        "// unsaved draft\nv0\n"
    );
    app.execute_action(&ctx, ActionId::CloseTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let f_discard = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let _ = click_in(&ctx, &mut app, &f_discard, "Don't Save", 1200.0, 800.0);

    // 2a. Three-way merge output conflict when existing destination changed externally
    let merge_existing = tmp.path().join("merge_existing.txt");
    std::fs::write(&merge_existing, "original_target\n").unwrap();
    let mid_existing = app.open_merge_tab(
        "merge_existing.txt".into(),
        ThreeWayDocument::from_three_blobs(
            "original_target\n",
            "original_target\n",
            "original_target\n",
        ),
        Some(merge_existing.clone()),
    );
    std::fs::write(&merge_existing, "external_modified_while_open\n").unwrap();
    assert!(!app.resolve_merge_tab(
        mid_existing,
        "merge_existing.txt".into(),
        Some(merge_existing.clone()),
        "resolved_output\n".into(),
    ));
    assert_eq!(
        std::fs::read_to_string(&merge_existing).unwrap(),
        "external_modified_while_open\n"
    );
    assert!(
        app.diff_merge.merge_tabs.contains_key(&mid_existing),
        "merge tab must remain open for review after destination conflict"
    );

    // 2b. Three-way merge output conflict when missing destination appears on disk while merge is open
    let merge_new = tmp.path().join("merge_new.txt");
    let mid_new = app.open_merge_tab(
        "merge_new.txt".into(),
        ThreeWayDocument::from_three_blobs("new_res\n", "new_res\n", "new_res\n"),
        Some(merge_new.clone()),
    );
    std::fs::write(&merge_new, "appeared_externally\n").unwrap();
    assert!(!app.resolve_merge_tab(
        mid_new,
        "merge_new.txt".into(),
        Some(merge_new.clone()),
        "new_res\n".into(),
    ));
    assert_eq!(
        std::fs::read_to_string(&merge_new).unwrap(),
        "appeared_externally\n"
    );
    assert!(
        app.diff_merge.merge_tabs.contains_key(&mid_new),
        "merge tab must remain open when nonexistent destination appears on disk"
    );

    // 2c. Git merge tab rejects external modification of destination before overwriting/staging
    let repo_dir = tmp.path().join("merge_repo");
    std::fs::create_dir_all(&repo_dir).unwrap();
    let ws = GitWorkspace::init_repo(&repo_dir).unwrap();
    for (k, v) in [
        ("user.name", "Crag Tester"),
        ("user.email", "tester@textcrag.local"),
    ] {
        assert!(std::process::Command::new("git")
            .args(["config", k, v])
            .current_dir(&repo_dir)
            .status()
            .unwrap()
            .success());
    }
    let conf_file = repo_dir.join("conf.txt");
    std::fs::write(&conf_file, "base\n").unwrap();
    ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "base",
        false,
    )
    .unwrap();
    let main_br = ws.current_branch();
    ws.create_branch("other", None, true).unwrap();
    std::fs::write(&conf_file, "theirs\n").unwrap();
    ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "theirs",
        false,
    )
    .unwrap();
    ws.checkout_branch(&main_br).unwrap();
    std::fs::write(&conf_file, "ours\n").unwrap();
    ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "conf.txt".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "ours",
        false,
    )
    .unwrap();
    assert_eq!(
        ws.merge_branch("other").unwrap(),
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
    let mid_git = git_app.open_merge_tab(
        "conf.txt".into(),
        ThreeWayDocument::from_three_blobs("ours\n", "ours+theirs\n", "theirs\n"),
        None,
    );
    std::fs::write(&conf_file, "external_disk_edit\n").unwrap();
    assert!(!git_app.resolve_merge_tab(mid_git, "conf.txt".into(), None, "ours+theirs\n".into(),));
    assert_eq!(
        std::fs::read_to_string(&conf_file).unwrap(),
        "external_disk_edit\n"
    );
    assert!(ws.has_unresolved_conflicts());
    assert!(git_app.diff_merge.merge_tabs.contains_key(&mid_git));

    // 3. Two-split Single Replace with Except Comments: edit in split 2 moves match into a comment
    let split_rs = tmp.path().join("split_lex.rs");
    std::fs::write(&split_rs, "let needle = 1;\n").unwrap();
    let mut split_app = TextCragApp::new_with_config(
        AppConfig {
            keymap_onboarded: true,
            ..AppConfig::default()
        },
        None,
        None,
        None,
        true,
    );
    split_app.open_file_at(&split_rs, None, None);
    let split_bid = split_app.active_buffer_id().unwrap();
    let gid1 = split_app.workspace.active_group_id;
    split_app.ensure_syntax_fresh(split_bid);
    split_app.execute_action(&ctx, ActionId::ReplaceInFile);
    if let Some(t) = split_app
        .workspace
        .splits
        .find_group_mut(gid1)
        .and_then(|g| g.active_tab_mut())
    {
        t.view.find_bar.opts.query = "needle".into();
        t.view.find_bar.replacement = "SHOULD_NOT_REPLACE".into();
        t.view.find_bar.opts.context_filter = crag_search::LexicalContextFilter::ExceptComments;
        let snap = split_app
            .syntax
            .syntax_cache
            .get(&split_bid)
            .map(Arc::as_ref);
        t.view
            .find_bar
            .recompute(split_app.workspace.vfs.get(split_bid).unwrap(), snap);
        assert_eq!(t.view.find_bar.matches.len(), 1);
    }

    // Open same file in second split and insert `// ` before `let needle = 1;`
    split_app.execute_action(&ctx, ActionId::SplitRight);
    let gid2 = split_app.workspace.active_group_id;
    assert_ne!(gid1, gid2);
    if let Some(b) = split_app.workspace.vfs.get_mut(split_bid) {
        let mut cs = CaretSet::single(0);
        assert!(crag_core::edit_ops::insert_text(b, &mut cs, "// ", false));
    }

    // Focus split 1, render frame (which refreshes syntax + find matches), and click Replace
    split_app.workspace.active_group_id = gid1;
    let out_split = run_frame(&ctx, &mut split_app, make_raw(1400.0, 900.0));
    let _ = click_in(&ctx, &mut split_app, &out_split, "Replace", 1400.0, 900.0);
    assert_eq!(
        split_app.workspace.vfs.get(split_bid).unwrap().text(),
        "// let needle = 1;\n"
    );
}

#[test]
fn find_except_comments_refreshes_across_syntax_language_switch() {
    let ctx = make_ctx();
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("lang_switch.rs");
    std::fs::write(&file, "// needle\nlet x = needle;\n").unwrap();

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
    app.open_file_at(&file, None, None);
    let bid = app.active_buffer_id().unwrap();
    let initial_version = app.workspace.vfs.get(bid).unwrap().version;
    app.ensure_syntax_fresh(bid);
    assert_eq!(
        app.syntax.syntax_cache.get(&bid).unwrap().language,
        LanguageId::Rust
    );

    // Open Find with ExceptComments ("// needle" is a comment in Rust, so only 1 match)
    app.execute_action(&ctx, ActionId::ReplaceInFile);
    {
        let tab = app
            .workspace
            .splits
            .find_group_mut(app.workspace.active_group_id)
            .and_then(|g| g.active_tab_mut())
            .unwrap();
        tab.view.find_bar.opts.query = "needle".into();
        tab.view.find_bar.replacement = "target".into();
        tab.view.find_bar.opts.context_filter = crag_search::LexicalContextFilter::ExceptComments;
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().version, initial_version);
    {
        let tab = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .unwrap();
        assert_eq!(
            tab.view.find_bar.matches.len(),
            1,
            "Rust mode must exclude `// needle` under ExceptComments"
        );
    }

    // Switch language to Python without editing buffer text or version (`// needle` is code in Python)
    if let Some(b) = app.workspace.vfs.get_mut(bid) {
        b.language_override = Some(LanguageId::Python.display_name().to_string());
    }
    app.syntax.syntax_cache.remove(&bid);
    app.workers.clear_syntax_pending(bid);
    app.invalidate_find_bars_for_buffer(bid);
    app.ensure_syntax_fresh(bid);
    assert_eq!(
        app.syntax.syntax_cache.get(&bid).unwrap().language,
        LanguageId::Python
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().version, initial_version);
    {
        let tab = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .unwrap();
        assert_eq!(
            tab.view.find_bar.matches.len(),
            2,
            "Python mode must include `// needle` under ExceptComments"
        );
    }

    // Switch language BACK to Rust (Auto-Detect) -> buffer version still unchanged, matches return to 1
    if let Some(b) = app.workspace.vfs.get_mut(bid) {
        b.language_override = None;
    }
    app.syntax.syntax_cache.remove(&bid);
    app.workers.clear_syntax_pending(bid);
    app.invalidate_find_bars_for_buffer(bid);
    app.ensure_syntax_fresh(bid);
    assert_eq!(
        app.syntax.syntax_cache.get(&bid).unwrap().language,
        LanguageId::Rust
    );
    let frame_back = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(app.workspace.vfs.get(bid).unwrap().version, initial_version);
    {
        let tab = app
            .workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .unwrap();
        assert_eq!(
            tab.view.find_bar.matches.len(),
            1,
            "switching back to Rust must again exclude `// needle`"
        );
    }

    // Single Replace still revalidates and replaces only the non-comment occurrence
    assert!(click_in(&ctx, &mut app, &frame_back, "Replace", 1400.0, 900.0).is_some());
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        "// needle\nlet x = target;\n"
    );
}
