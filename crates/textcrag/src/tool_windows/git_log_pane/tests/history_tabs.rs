use super::model::HISTORY_PAGE_SIZE;
use super::*;
use crate::test_support::{
    click_at, collect_text_rects, double_click_at_ui, find_exact_pos, find_text_pos,
    find_text_rect, key_ev, make_ctx, raw_input_sized, right_click_at, run_frame_ui,
};
use crate::theme::ThemePalette;
use crag_core::ThemeKind;
use crag_vcs::{
    CommitGraphRow, FileVcsStatus, HistoryBranchScope, HistoryTargetKind, PathHistoryEntry,
    PathHistoryPage, RefBadge, RefKind,
};
use egui::{Event, FullOutput, Key, Modifiers, PointerButton, Pos2};
use std::path::PathBuf;

fn sample_row(oid: &str, summary: &str, ts: i64, branch: Option<&str>) -> CommitGraphRow {
    let refs = branch.map_or_default(|name| {
        vec![RefBadge {
            name: name.to_string(),
            kind: RefKind::LocalBranch,
        }]
    });
    CommitGraphRow {
        oid: oid.to_string(),
        short_oid: oid.chars().take(7).collect(),
        parents: vec![],
        author: "Alice".to_string(),
        email: "alice@example.com".to_string(),
        timestamp: ts,
        summary: summary.to_string(),
        message: format!("{summary}\n\nCommit body for {oid}"),
        refs,
        lane: 0,
        max_lanes: 1,
        edges: vec![],
        color_idx: 0,
    }
}

fn sample_history_entry(
    oid: &str,
    summary: &str,
    path_at_commit: &str,
    renamed_from: Option<&str>,
    file_status: Option<FileVcsStatus>,
    ts: i64,
    branch: Option<&str>,
) -> PathHistoryEntry {
    PathHistoryEntry {
        commit: sample_row(oid, summary, ts, branch),
        path_at_commit: path_at_commit.to_string(),
        renamed_from: renamed_from.map(str::to_string),
        file_status,
    }
}

fn render_pane(
    ctx: &egui::Context,
    state: &mut GitLogPaneState,
    focused: bool,
    events: Vec<Event>,
) -> (FullOutput, GitLogAction) {
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);
    run_frame_ui(ctx, raw_input_sized(1100.0, 620.0, events), |ui| {
        let mut act = GitLogAction::default();
        egui::CentralPanel::default().show(ui, |ui| {
            act = state.show(ui, focused, &pal);
        });
        act
    })
}

fn find_commit_row_pos(out: &FullOutput, needle: &str) -> Option<Pos2> {
    let mut items = Vec::new();
    collect_text_rects(&out.shapes, &mut items);
    items
        .iter()
        .find(|(t, r)| r.max.x < 710.0 && r.min.y > 40.0 && t.contains(needle))
        .map(|(_, r)| r.center())
}

fn click_with_mods(pos: Pos2, button: PointerButton, modifiers: Modifiers) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers,
        },
        Event::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers,
        },
    ]
}

fn has_text(out: &FullOutput, needle: &str) -> bool {
    let mut items = Vec::new();
    collect_text_rects(&out.shapes, &mut items);
    items.iter().any(|(t, _)| t.contains(needle))
}

#[test]
fn history_subtab_strip_visibility_dedup_switching_and_close() {
    let ctx = make_ctx();
    let mut state = GitLogPaneState {
        rows: vec![sample_row(
            "1111111",
            "root log commit",
            1_700_000_000,
            Some("main"),
        )],
        ..Default::default()
    };

    // With zero History sub-tabs, the sub-tab strip is completely hidden.
    let (out0, _) = render_pane(&ctx, &mut state, true, vec![]);
    assert!(
        find_exact_pos(&out0, "Log").is_none(),
        "Log sub-tab strip must stay hidden until a History tab opens"
    );

    // Opening the same file target focuses & dedups; opening as Directory opens a second tab.
    let file_path = PathBuf::from("/repo/src/main.rs");
    let id_file = state.open_or_focus_history_tab(
        file_path.clone(),
        "src/main.rs".to_string(),
        HistoryTargetKind::File,
    );
    let id_file_again = state.open_or_focus_history_tab(
        file_path,
        "src/main.rs".to_string(),
        HistoryTargetKind::File,
    );
    assert_eq!(id_file, id_file_again);
    assert_eq!(state.history_tabs.len(), 1);
    assert_eq!(state.active_tab, GitPaneTab::History(id_file));

    let id_dir = state.open_or_focus_history_tab(
        PathBuf::from("/repo/src/main.rs"),
        "src/main.rs".to_string(),
        HistoryTargetKind::Directory,
    );
    assert_ne!(id_file, id_dir);
    assert_eq!(state.history_tabs.len(), 2);
    assert_eq!(state.active_tab, GitPaneTab::History(id_dir));

    let (out1, _) = render_pane(&ctx, &mut state, true, vec![]);
    let log_pos = find_exact_pos(&out1, "Log").expect("sub-tab strip should show Log tab");
    assert!(has_text(&out1, "History: main.rs"));

    // Click Log tab -> activates Log; click first History tab -> activates it.
    let _ = render_pane(&ctx, &mut state, true, click_at(log_pos));
    assert_eq!(state.active_tab, GitPaneTab::Log);

    let (out2, _) = render_pane(&ctx, &mut state, true, vec![]);
    let first_tab_rect =
        find_text_rect(&out2, "History: main.rs").expect("History tab label should be visible");
    let _ = render_pane(&ctx, &mut state, true, click_at(first_tab_rect.center()));

    // Middle-click one tab -> closes that tab.
    let (out3, _) = render_pane(&ctx, &mut state, true, vec![]);
    let mut rects = Vec::new();
    collect_text_rects(&out3.shapes, &mut rects);
    let hist_rects: Vec<_> = rects
        .iter()
        .filter(|(t, _)| t.trim() == "History: main.rs")
        .map(|(_, r)| *r)
        .collect();
    assert_eq!(hist_rects.len(), 2);
    let _ = render_pane(
        &ctx,
        &mut state,
        true,
        click_with_mods(
            hist_rects[0].center(),
            PointerButton::Middle,
            Modifiers::NONE,
        ),
    );
    assert_eq!(state.history_tabs.len(), 1);
    let remaining_id = state.history_tabs[0].id;
    state.active_tab = GitPaneTab::History(remaining_id);

    // Click the close `×` button on the remaining History tab -> falls back to Log.
    let (out4, _) = render_pane(&ctx, &mut state, true, vec![]);
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);
    let icon_sz = (pal.m.icon_sz - 2.0).max(12.0);
    let close_sz = icon_sz.clamp(11.0, 14.0);
    let rem_lbl = find_text_rect(&out4, "History: main.rs").expect("remaining tab label");
    let tab_start_x = rem_lbl.min.x - (10.0 + icon_sz + 6.0);
    let tab_w = (10.0 + icon_sz + 6.0 + rem_lbl.width() + 8.0 + close_sz + 8.0).max(108.0);
    let close_x = tab_start_x + tab_w - 8.0 - close_sz * 0.5;
    let close_pos = Pos2::new(close_x, rem_lbl.center().y);
    let _ = render_pane(&ctx, &mut state, true, click_at(close_pos));
    assert!(state.history_tabs.is_empty());
    assert_eq!(state.active_tab, GitPaneTab::Log);
    let (out5, _) = render_pane(&ctx, &mut state, true, vec![]);
    assert!(
        find_exact_pos(&out5, "Log").is_none(),
        "closing the last History tab must hide the sub-tab strip again"
    );
}

#[test]
fn history_toolbar_branch_switcher_follow_renames_and_refresh() {
    let ctx = make_ctx();
    let mut state = GitLogPaneState {
        branch_list: vec!["main".to_string(), "feature/ui".to_string()],
        ..Default::default()
    };
    let tab_id = state.open_or_focus_history_tab(
        PathBuf::from("/repo/src/lib.rs"),
        "src/lib.rs".to_string(),
        HistoryTargetKind::File,
    );
    state.history_tab_mut(tab_id).unwrap().apply_loaded_page(
        PathHistoryPage {
            entries: vec![sample_history_entry(
                "aaaa111",
                "edit lib",
                "src/lib.rs",
                Some("src/old_lib.rs"),
                Some(FileVcsStatus::Modified),
                1_700_000_100,
                Some("main"),
            )],
            has_more: false,
            show_graph_lanes: false,
        },
        None,
        None,
        None,
    );

    let (out0, _) = render_pane(&ctx, &mut state, true, vec![]);
    assert!(has_text(&out0, "src/lib.rs"));
    assert!(has_text(&out0, "from old_lib.rs"));

    // Toggle Follow Renames off then on.
    let follow_pos = find_text_pos(&out0, "Follow Renames").expect("Follow Renames checkbox");
    let (_, act1) = render_pane(&ctx, &mut state, true, click_at(follow_pos));
    assert_eq!(act1.load_history_tab, Some(tab_id));
    assert!(!state.history_tab(tab_id).unwrap().follow_renames_pref);

    let (_, act2) = render_pane(&ctx, &mut state, true, click_at(follow_pos));
    assert_eq!(act2.load_history_tab, Some(tab_id));
    assert!(state.history_tab(tab_id).unwrap().follow_renames_pref);

    // Switch Branch ComboBox to `All` -> Follow Renames stays checked in pref but disabled cleanly.
    let (out_combo0, _) = render_pane(&ctx, &mut state, true, vec![]);
    let head_pos = find_exact_pos(&out_combo0, "HEAD").expect("HEAD branch combo");
    let _ = render_pane(&ctx, &mut state, true, click_at(head_pos));
    let (out_combo_open, _) = render_pane(&ctx, &mut state, true, vec![]);
    let all_pos = find_exact_pos(&out_combo_open, "All").expect("All option in branch combo");
    let (_, act_all) = render_pane(&ctx, &mut state, true, click_at(all_pos));
    assert_eq!(act_all.load_history_tab, Some(tab_id));
    let (out_all, _) = render_pane(&ctx, &mut state, true, vec![]);
    let tab = state.history_tab(tab_id).unwrap();
    assert_eq!(tab.branch_scope, HistoryBranchScope::All);
    assert!(!tab.effective_follow_renames());

    // Clicking Follow Renames while `All` is active is a no-op.
    let follow_disabled_pos = find_text_pos(&out_all, "Follow Renames").unwrap();
    let (_, act_disabled) = render_pane(&ctx, &mut state, true, click_at(follow_disabled_pos));
    assert_eq!(act_disabled.load_history_tab, None);
    assert!(state.history_tab(tab_id).unwrap().follow_renames_pref);

    // Switch to `feature/ui` -> re-enables Follow Renames.
    let (out_all2, _) = render_pane(&ctx, &mut state, true, vec![]);
    let combo_all_pos = find_exact_pos(&out_all2, "All").unwrap();
    let _ = render_pane(&ctx, &mut state, true, click_at(combo_all_pos));
    let (out_br_menu, _) = render_pane(&ctx, &mut state, true, vec![]);
    let feat_pos = find_exact_pos(&out_br_menu, "feature/ui").expect("feature/ui option");
    let (_, act_feat) = render_pane(&ctx, &mut state, true, click_at(feat_pos));
    assert_eq!(act_feat.load_history_tab, Some(tab_id));
    let tab = state.history_tab(tab_id).unwrap();
    assert_eq!(
        tab.branch_scope,
        HistoryBranchScope::Branch("feature/ui".to_string())
    );
    assert!(tab.effective_follow_renames());
}

#[test]
fn file_history_multiselect_context_menus_and_deleted_guard() {
    let ctx = make_ctx();
    let mut state = GitLogPaneState::default();
    let tab_id = state.open_or_focus_history_tab(
        PathBuf::from("/repo/src/mod.rs"),
        "src/mod.rs".to_string(),
        HistoryTargetKind::File,
    );
    state.history_tab_mut(tab_id).unwrap().apply_loaded_page(
        PathHistoryPage {
            entries: vec![
                sample_history_entry(
                    "cccc333333",
                    "delete mod.rs",
                    "src/mod.rs",
                    None,
                    Some(FileVcsStatus::Deleted),
                    1_700_000_300,
                    Some("main"),
                ),
                sample_history_entry(
                    "bbbb222222",
                    "rename to mod.rs",
                    "src/mod.rs",
                    Some("src/old_mod.rs"),
                    Some(FileVcsStatus::Renamed),
                    1_700_000_200,
                    None,
                ),
                sample_history_entry(
                    "aaaa111111",
                    "create old_mod.rs",
                    "src/old_mod.rs",
                    None,
                    Some(FileVcsStatus::Added),
                    1_700_000_100,
                    None,
                ),
            ],
            has_more: false,
            show_graph_lanes: false,
        },
        None,
        None,
        None,
    );

    // Initial selection is idx 0 (`delete mod.rs`). Ctrl-click idx 2 (`create old_mod.rs`) -> secondary.
    let (out0, _) = render_pane(&ctx, &mut state, true, vec![]);
    let c1_pos = find_commit_row_pos(&out0, "create old_mod.rs").expect("oldest commit");
    let (_, act_ctrl) = render_pane(
        &ctx,
        &mut state,
        true,
        click_with_mods(c1_pos, PointerButton::Primary, Modifiers::CTRL),
    );
    assert_eq!(act_ctrl.select_history_commit, None);
    {
        let tab = state.history_tab(tab_id).unwrap();
        let (older, newer) = tab.selected_compare_pair().expect("2-commit compare pair");
        assert_eq!(older.commit.oid, "aaaa111111");
        assert_eq!(older.path_at_commit, "src/old_mod.rs");
        assert_eq!(newer.commit.oid, "cccc333333");
        assert_eq!(newer.path_at_commit, "src/mod.rs");
    }

    // Right-click idx 0 (already selected; Deleted) -> has Compare Selected Commits, hides Open Revision.
    let c3_pos = find_commit_row_pos(&out0, "delete mod.rs").expect("newest commit");
    let _ = render_pane(&ctx, &mut state, true, right_click_at(c3_pos));
    let (out_ctx0, _) = render_pane(&ctx, &mut state, true, vec![]);
    assert!(has_text(&out_ctx0, "Show Diff"));
    assert!(has_text(&out_ctx0, "Compare with Local"));
    assert!(has_text(&out_ctx0, "Compare Selected Commits"));
    assert!(
        !has_text(&out_ctx0, "Open Revision"),
        "Open Revision must be hidden on Deleted commits"
    );
    assert!(has_text(&out_ctx0, "Copy Revision Hash"));

    let cmp_pos = find_exact_pos(&out_ctx0, "Compare Selected Commits").unwrap();
    let (_, act_cmp) = render_pane(&ctx, &mut state, true, click_at(cmp_pos));
    assert_eq!(
        act_cmp.compare_history_commits,
        Some((
            tab_id,
            "aaaa111111".into(),
            "src/old_mod.rs".into(),
            "cccc333333".into(),
            "src/mod.rs".into()
        ))
    );

    // Shift-click idx 1 -> updates secondary selection to idx 1.
    let (out_mid, _) = render_pane(&ctx, &mut state, true, vec![]);
    let c2_pos = find_commit_row_pos(&out_mid, "rename to mod.rs").unwrap();
    let _ = render_pane(
        &ctx,
        &mut state,
        true,
        click_with_mods(c2_pos, PointerButton::Primary, Modifiers::SHIFT),
    );
    assert_eq!(
        state
            .history_tab(tab_id)
            .unwrap()
            .secondary_selected_oid
            .as_deref(),
        Some("bbbb222222")
    );

    // Right-click unselected row idx 2 -> selects idx 2 cleanly, clears pair, suppresses Compare Selected Commits.
    let (_, act_rc) = render_pane(&ctx, &mut state, true, right_click_at(c1_pos));
    assert_eq!(
        act_rc.select_history_commit,
        Some((tab_id, "aaaa111111".into()))
    );
    let (out_rclick_unselected, _) = render_pane(&ctx, &mut state, true, vec![]);
    assert!(
        !has_text(&out_rclick_unselected, "Compare Selected Commits"),
        "Right-clicking an unselected row must not offer Compare Selected Commits for stale selection"
    );
    assert!(
        has_text(&out_rclick_unselected, "Open Revision"),
        "Non-deleted commit must offer Open Revision"
    );
    let rev_pos = find_exact_pos(&out_rclick_unselected, "Open Revision").unwrap();
    let (_, act_rev) = render_pane(&ctx, &mut state, true, click_at(rev_pos));
    assert_eq!(
        act_rev.open_history_revision,
        Some((tab_id, "aaaa111111".into(), "src/old_mod.rs".into()))
    );
}

#[test]
fn directory_history_menu_details_target_toggle_pagination_and_keyboard() {
    let ctx = make_ctx();
    let mut state = GitLogPaneState::default();
    let tab_id = state.open_or_focus_history_tab(
        PathBuf::from("/repo/src/sub"),
        "src/sub".to_string(),
        HistoryTargetKind::Directory,
    );
    state.history_tab_mut(tab_id).unwrap().apply_loaded_page(
        PathHistoryPage {
            entries: vec![
                sample_history_entry(
                    "dddd444444",
                    "touch sub and readme",
                    "src/sub",
                    None,
                    None,
                    1_700_000_400,
                    Some("main"),
                ),
                sample_history_entry(
                    "cccc333333",
                    "older sub touch",
                    "src/sub",
                    None,
                    None,
                    1_700_000_300,
                    None,
                ),
            ],
            has_more: true,
            show_graph_lanes: true,
        },
        Some("dddd444444".to_string()),
        Some(vec![
            ("README.md".to_string(), FileVcsStatus::Modified),
            ("src/sub/b.rs".to_string(), FileVcsStatus::Added),
            ("tests/t.rs".to_string(), FileVcsStatus::Modified),
            ("src/sub/a.rs".to_string(), FileVcsStatus::Modified),
        ]),
        None,
    );

    let (out0, _) = render_pane(&ctx, &mut state, true, vec![]);
    // Details pane sorts target-matching files first while preserving relative order inside groups.
    let display_paths: Vec<(&str, bool)> = state
        .history_tab(tab_id)
        .unwrap()
        .display_files()
        .iter()
        .map(|f| (f.rel_path.as_str(), f.matches_target))
        .collect();
    assert_eq!(
        display_paths,
        vec![
            ("src/sub/b.rs", true),
            ("src/sub/a.rs", true),
            ("README.md", false),
            ("tests/t.rs", false),
        ]
    );
    assert!(has_text(&out0, "Changed Files (4)"));
    assert!(has_text(&out0, "Load More Commits..."));

    // Toggle "All files" -> "Target only" (takes effect for next frame render).
    let all_files_pos = find_exact_pos(&out0, "All files").expect("Target filter button");
    let _ = render_pane(&ctx, &mut state, true, click_at(all_files_pos));
    let (out_only, _) = render_pane(&ctx, &mut state, true, vec![]);
    assert!(has_text(&out_only, "Changed Files (2/4)"));
    assert!(has_text(&out_only, "Target only"));
    assert_eq!(state.history_tab(tab_id).unwrap().display_files().len(), 2);

    // Directory context menu contains only Copy Revision Hash.
    let row0_pos = find_commit_row_pos(&out_only, "touch sub and readme").unwrap();
    let _ = render_pane(&ctx, &mut state, true, right_click_at(row0_pos));
    let (out_menu, _) = render_pane(&ctx, &mut state, true, vec![]);
    assert!(has_text(&out_menu, "Copy Revision Hash"));
    assert!(!has_text(&out_menu, "Show Diff"));
    assert!(!has_text(&out_menu, "Compare with Local"));
    assert!(!has_text(&out_menu, "Compare Selected Commits"));
    assert!(!has_text(&out_menu, "Open Revision"));
    let copy_pos = find_exact_pos(&out_menu, "Copy Revision Hash").unwrap();
    let (_, act_copy) = render_pane(&ctx, &mut state, true, click_at(copy_pos));
    assert_eq!(act_copy.copy_revision_hash.as_deref(), Some("dddd444444"));

    // Keyboard Enter on Directory commit opens first displayed (target-matching) file diff.
    let (_, act_enter) = render_pane(
        &ctx,
        &mut state,
        true,
        vec![key_ev(Key::Enter, Modifiers::NONE)],
    );
    assert_eq!(
        act_enter.open_history_commit_file_diff,
        Some((tab_id, "dddd444444".into(), "src/sub/b.rs".into()))
    );

    // ArrowDown / ArrowUp navigation emits select_history_commit.
    let (_, act_down) = render_pane(
        &ctx,
        &mut state,
        true,
        vec![key_ev(Key::ArrowDown, Modifiers::NONE)],
    );
    assert_eq!(
        act_down.select_history_commit,
        Some((tab_id, "cccc333333".into()))
    );
    let (_, act_up) = render_pane(
        &ctx,
        &mut state,
        true,
        vec![key_ev(Key::ArrowUp, Modifiers::NONE)],
    );
    assert_eq!(
        act_up.select_history_commit,
        Some((tab_id, "dddd444444".into()))
    );

    // Double-click also works on Directory history (with files populated, opens first match).
    state
        .history_tab_mut(tab_id)
        .unwrap()
        .set_selected_commit_files(vec![
            ("README.md".into(), FileVcsStatus::Modified),
            ("src/sub/b.rs".into(), FileVcsStatus::Added),
        ]);
    let (out_dbl_prep, _) = render_pane(&ctx, &mut state, true, vec![]);
    let row0_pos2 = find_commit_row_pos(&out_dbl_prep, "touch sub and readme").unwrap();
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);
    let (_, act_dbl) = double_click_at_ui(&ctx, row0_pos2, |ui| {
        let mut act = GitLogAction::default();
        egui::CentralPanel::default().show(ui, |ui| {
            act = state.show(ui, true, &pal);
        });
        act
    });
    assert_eq!(
        act_dbl.open_history_commit_file_diff,
        Some((tab_id, "dddd444444".into(), "src/sub/b.rs".into()))
    );

    // Click "Load More Commits..." -> bumps limit by HISTORY_PAGE_SIZE and requests reload.
    let (out_more, _) = render_pane(&ctx, &mut state, true, vec![]);
    let more_pos = find_text_pos(&out_more, "Load More Commits...").unwrap();
    let (_, act_more) = render_pane(&ctx, &mut state, true, click_at(more_pos));
    assert_eq!(act_more.load_history_tab, Some(tab_id));
    let tab = state.history_tab(tab_id).unwrap();
    assert_eq!(tab.limit, HISTORY_PAGE_SIZE * 2);
    assert!(tab.loading);
}

#[test]
fn file_history_keyboard_ctrl_d_compares_selected_pair_or_opens_diff() {
    let ctx = make_ctx();
    let mut state = GitLogPaneState::default();
    let tab_id = state.open_or_focus_history_tab(
        PathBuf::from("/repo/a.rs"),
        "a.rs".to_string(),
        HistoryTargetKind::File,
    );
    state.history_tab_mut(tab_id).unwrap().apply_loaded_page(
        PathHistoryPage {
            entries: vec![
                sample_history_entry("2222222", "second", "a.rs", None, None, 200, None),
                sample_history_entry("1111111", "first", "a.rs", None, None, 100, None),
            ],
            has_more: false,
            show_graph_lanes: false,
        },
        None,
        None,
        None,
    );

    // Single selection + Ctrl+D -> open diff vs parent.
    let (_, act_single) = render_pane(
        &ctx,
        &mut state,
        true,
        vec![key_ev(Key::D, Modifiers::CTRL)],
    );
    assert_eq!(
        act_single.open_history_file_diff,
        Some((tab_id, "2222222".into(), "a.rs".into()))
    );

    // Two selected commits + Ctrl+D -> compare selected commits (older vs newer).
    state
        .history_tab_mut(tab_id)
        .unwrap()
        .toggle_secondary_selection(1);
    let (_, act_pair) = render_pane(
        &ctx,
        &mut state,
        true,
        vec![key_ev(Key::D, Modifiers::CTRL)],
    );
    assert_eq!(
        act_pair.compare_history_commits,
        Some((
            tab_id,
            "1111111".into(),
            "a.rs".into(),
            "2222222".into(),
            "a.rs".into()
        ))
    );
}

#[test]
fn history_tabs_render_aligned_hash_column_and_hover_tooltip() {
    let ctx = make_ctx();
    ctx.global_style_mut(|s| s.interaction.tooltip_delay = 0.0);
    let mut state = GitLogPaneState::default();

    let oid_new = "aaaa111111111111111111111111111111111111";
    let oid_old = "bbbb222222222222222222222222222222222222";

    let mut e_new = sample_history_entry(
        oid_new,
        "latest file update",
        "src/lib.rs",
        None,
        Some(FileVcsStatus::Modified),
        1_700_000_200,
        Some("main"),
    );
    e_new.commit.author = "Ada Lovelace".into();
    let mut e_old = sample_history_entry(
        oid_old,
        "initial lib commit",
        "src/lib.rs",
        None,
        Some(FileVcsStatus::Added),
        1_700_000_100,
        None,
    );
    e_old.commit.author = "Bo".into();

    // 1. File History (linear graph lanes off): aligned right-side hashes + full OID tooltip + Ctrl-click
    let file_tab_id = state.open_or_focus_history_tab(
        PathBuf::from("/repo/src/lib.rs"),
        "src/lib.rs".to_string(),
        HistoryTargetKind::File,
    );
    state
        .history_tab_mut(file_tab_id)
        .unwrap()
        .apply_loaded_page(
            PathHistoryPage {
                entries: vec![e_new.clone(), e_old.clone()],
                has_more: false,
                show_graph_lanes: false,
            },
            None,
            None,
            None,
        );

    let (out_file, _) = render_pane(&ctx, &mut state, true, vec![]);
    let mut f_texts = Vec::new();
    collect_text_rects(&out_file.shapes, &mut f_texts);
    let find_left = |texts: &[(String, Rect)], needle: &str| -> Rect {
        texts
            .iter()
            .find(|(t, r)| r.max.x < 710.0 && r.min.y > 60.0 && t.contains(needle))
            .map_or_else(|| panic!("expected left-pane text '{needle}'"), |(_, r)| *r)
    };

    let fh0 = find_left(&f_texts, "aaaa111");
    let fh1 = find_left(&f_texts, "bbbb222");
    let fm0 = find_left(&f_texts, "Ada Lovelace");
    let fm1 = find_left(&f_texts, "Bo  ");
    let fs0 = find_left(&f_texts, "latest file update");

    assert!((fh0.min.x - fh1.min.x).abs() < 0.5);
    assert!(fh0.min.x >= fm0.max.x + 8.0 && fh1.min.x >= fm1.max.x + 8.0);

    // Hovering summary does not trigger full SHA tooltip; hovering hash cell does.
    let (out_sum_hover, _) = render_pane(
        &ctx,
        &mut state,
        true,
        vec![Event::PointerMoved(fs0.center())],
    );
    assert!(find_exact_pos(&out_sum_hover, oid_new).is_none());

    let _ = render_pane(
        &ctx,
        &mut state,
        true,
        vec![Event::PointerMoved(fh0.center())],
    );
    let (out_hash_hover, _) = render_pane(
        &ctx,
        &mut state,
        true,
        vec![Event::PointerMoved(fh0.center())],
    );
    assert!(
        find_exact_pos(&out_hash_hover, oid_new).is_some(),
        "hovering File History hash cell must show full OID tooltip"
    );

    // Ctrl-click over the second hash still triggers two-commit comparison selection.
    let _ = render_pane(
        &ctx,
        &mut state,
        true,
        click_with_mods(fh1.center(), PointerButton::Primary, Modifiers::CTRL),
    );
    assert!(state
        .history_tab(file_tab_id)
        .unwrap()
        .selected_compare_pair()
        .is_some());

    // 2. Directory History (lane graph enabled): aligned hash column + hover tooltip.
    let dir_tab_id = state.open_or_focus_history_tab(
        PathBuf::from("/repo/src"),
        "src".to_string(),
        HistoryTargetKind::Directory,
    );
    state
        .history_tab_mut(dir_tab_id)
        .unwrap()
        .apply_loaded_page(
            PathHistoryPage {
                entries: vec![e_new, e_old],
                has_more: false,
                show_graph_lanes: true,
            },
            None,
            None,
            None,
        );

    let dir_ctx = make_ctx();
    dir_ctx.global_style_mut(|s| s.interaction.tooltip_delay = 0.0);
    let (out_dir, _) = render_pane(&dir_ctx, &mut state, true, vec![]);
    let mut d_texts = Vec::new();
    collect_text_rects(&out_dir.shapes, &mut d_texts);
    let dh0 = find_left(&d_texts, "aaaa111");
    let dh1 = find_left(&d_texts, "bbbb222");
    let dm0 = find_left(&d_texts, "Ada Lovelace");
    assert!((dh0.min.x - dh1.min.x).abs() < 0.5);
    assert!(dh0.min.x >= dm0.max.x + 8.0);

    let _ = render_pane(
        &dir_ctx,
        &mut state,
        true,
        vec![Event::PointerMoved(dh1.center())],
    );
    let (out_dir_hover, _) = render_pane(
        &dir_ctx,
        &mut state,
        true,
        vec![Event::PointerMoved(dh1.center())],
    );
    let mut hover_texts = Vec::new();
    collect_text_rects(&out_dir_hover.shapes, &mut hover_texts);
    assert!(
        find_exact_pos(&out_dir_hover, oid_old).is_some(),
        "hovering Directory History hash cell must show full OID tooltip; texts={hover_texts:?}"
    );
}
