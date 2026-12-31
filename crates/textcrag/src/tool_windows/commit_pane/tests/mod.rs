mod group_by_dir;
mod toolbar_sync;

use super::*;
use crag_core::{KeymapPreset, KeymapRegistry, ThemeKind};
use crag_vcs::{DiffHunk, HunkKind};
use std::collections::HashMap;
use std::sync::OnceLock;

fn test_keymap() -> &'static KeymapRegistry {
    static KEYMAP: OnceLock<KeymapRegistry> = OnceLock::new();
    KEYMAP.get_or_init(|| KeymapRegistry::from_preset(KeymapPreset::Standard, &HashMap::new()))
}

fn find_text_pos_exact(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Pos2> {
    fn walk(shape: &egui::Shape, needle: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(ts) => {
                if ts.galley.text().trim() == needle {
                    let sz = ts.galley.size();
                    return Some(Pos2::new(ts.pos.x + sz.x * 0.5, ts.pos.y + sz.y * 0.5));
                }
                None
            }
            egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
            _ => None,
        }
    }
    shapes.iter().rev().find_map(|cs| walk(&cs.shape, needle))
}

fn find_text_pos(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Pos2> {
    fn walk(shape: &egui::Shape, needle: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(ts) => {
                if ts.galley.text().contains(needle) {
                    let sz = ts.galley.size();
                    return Some(Pos2::new(ts.pos.x + sz.x * 0.5, ts.pos.y + sz.y * 0.5));
                }
                None
            }
            egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
            _ => None,
        }
    }
    shapes.iter().find_map(|cs| walk(&cs.shape, needle))
}

fn raw_with(events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 700.0))),
        focused: true,
        events,
        ..egui::RawInput::default()
    }
}

fn click_at(pos: Pos2, button: egui::PointerButton) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

fn make_hunk(id: usize, kind: HunkKind, start: usize, end: usize) -> DiffHunk {
    DiffHunk {
        id,
        kind,
        left_start: start,
        left_end: end,
        right_start: start,
        right_end: end,
        left_inline: Vec::new(),
        right_inline: Vec::new(),
    }
}

fn sample_entries() -> Vec<ChangedFileEntry> {
    vec![
        ChangedFileEntry {
            rel_path: "src/app.rs".into(),
            abs_path: PathBuf::from("/repo/src/app.rs"),
            status: FileVcsStatus::Modified,
            is_staged: false,
            has_unstaged: true,
            head_text: "a\nb\nc\nd\ne\n".into(),
            working_text: "A\nb\nc\nd\nE\n".into(),
            hunks: vec![
                make_hunk(0, HunkKind::Added, 0, 1),
                make_hunk(1, HunkKind::Modified, 3, 4),
                make_hunk(2, HunkKind::Removed, 6, 7),
                make_hunk(3, HunkKind::Unchanged, 8, 9),
            ],
        },
        ChangedFileEntry {
            rel_path: "conflict.rs".into(),
            abs_path: PathBuf::from("/repo/conflict.rs"),
            status: FileVcsStatus::Conflicted,
            is_staged: false,
            has_unstaged: true,
            head_text: "x\n".into(),
            working_text: "y\n".into(),
            hunks: vec![make_hunk(0, HunkKind::Modified, 0, 1)],
        },
        ChangedFileEntry {
            rel_path: "removed.txt".into(),
            abs_path: PathBuf::from("/repo/removed.txt"),
            status: FileVcsStatus::Deleted,
            is_staged: false,
            has_unstaged: true,
            head_text: "old\n".into(),
            working_text: String::new(),
            hunks: vec![],
        },
        ChangedFileEntry {
            rel_path: "new_untracked.md".into(),
            abs_path: PathBuf::from("/repo/new_untracked.md"),
            status: FileVcsStatus::Untracked,
            is_staged: false,
            has_unstaged: true,
            head_text: String::new(),
            working_text: "# hi\n".into(),
            hunks: vec![],
        },
    ]
}

fn run_commit_frame(
    egui_ctx: &egui::Context,
    raw: egui::RawInput,
    st: &mut CommitPaneState,
    focused: bool,
    pal: &ThemePalette,
) -> (egui::FullOutput, CommitPaneOutcome) {
    let mut outcome = CommitPaneOutcome::default();
    let out = crate::test_support::discard_textures(egui_ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            outcome = st.show(
                ui,
                &CommitPaneContext {
                    focused,
                    modal_open: false,
                    git_active: true,
                    git_network_in_flight: false,
                    git_busy_note: None,
                    group_by_directory: false,
                    git_workdir: None,
                    keymap: test_keymap(),
                    pal,
                },
            );
        });
    }));
    (out, outcome)
}

fn pane_with(init: impl FnOnce(&mut CommitStagingModel)) -> CommitPaneState {
    let mut pane = CommitPaneState::default();
    init(&mut pane.model);
    pane
}

#[test]
fn empty_state_amend_reset_and_history_dedup() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let mut st = pane_with(|m| {
        m.amend = true;
        m.head_commit = None;
        m.pre_amend_draft = Some("draft".into());
    });

    // Empty working tree + amend with no head_commit auto-resets amend
    let (out, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, false, &pal);
    assert!(!st.amend);
    assert!(st.pre_amend_draft.is_none());
    assert!(find_text_pos(&out.shapes, "No tracked modifications").is_some());
    assert_eq!(st.all_tri_state(), TriState::Unchecked);
    assert!(!st.can_commit());

    // Single non-expandable file (covers `any_expandable == false` file row alignment)
    st.sync_files(vec![ChangedFileEntry {
        rel_path: "solo.txt".into(),
        abs_path: PathBuf::from("/repo/solo.txt"),
        status: FileVcsStatus::Modified,
        is_staged: false,
        has_unstaged: true,
        head_text: "a\n".into(),
        working_text: "b\n".into(),
        hunks: vec![make_hunk(0, HunkKind::Modified, 0, 1)],
    }]);
    let _ = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
    st.sync_files(vec![]);

    // push_history ignores blank strings and deduplicates
    st.push_history("   ");
    assert!(st.message_history.is_empty());
    st.push_history("first msg");
    st.push_history("second msg");
    st.push_history("first msg");
    assert_eq!(st.message_history, vec!["first msg", "second msg"]);

    // set_amend no-op when already same value, and no-op when head_commit is None
    st.set_amend(false);
    assert!(!st.amend);
    st.set_amend(true);
    assert!(!st.amend);

    // With head_commit: enable with existing non-empty message keeps draft; disable keeps edited msg
    st.head_commit = Some(("abc1234".into(), "HEAD message".into()));
    st.message = "custom draft".into();
    st.set_amend(true);
    assert!(st.amend);
    assert_eq!(st.message, "custom draft");
    assert!(st.can_commit());
    st.set_amend(false);
    assert_eq!(st.message, "custom draft");

    // Enable with blank message autofills HEAD, disable restores blank draft
    st.message.clear();
    st.set_amend(true);
    assert_eq!(st.message, "HEAD message");
    st.set_amend(false);
    assert_eq!(st.message, "");
}

#[test]
fn commit_pane_ui_interactions_groups_context_menus_history_and_commit() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::LimestoneLight, 15.0);
    let entries = sample_entries();
    let mut st = pane_with(|m| {
        m.head_commit = Some(("deadbee".into(), "Prev commit\nbody".into()));
        m.message_history = vec!["Earlier commit".into()];
    });
    st.sync_files(entries.clone());

    // Tracked files auto-checked, untracked unchecked -> all_tri_state is Indeterminate
    assert_eq!(st.file_tri_state(&entries[0]), TriState::Checked);
    assert_eq!(st.file_tri_state(&entries[3]), TriState::Unchecked);
    assert_eq!(st.all_tri_state(), TriState::Indeterminate);

    // Explicitly unchecking a tracked file persists across subsequent sync_files refreshes
    st.set_entry_checked(&entries[0], false);
    assert_eq!(st.file_tri_state(&entries[0]), TriState::Unchecked);
    st.sync_files(entries.clone());
    assert_eq!(st.file_tri_state(&entries[0]), TriState::Unchecked);
    st.set_entry_checked(&entries[0], true);
    let sels = st.build_commit_selections();
    assert!(sels
        .iter()
        .any(|s| s.rel_path == "src/app.rs" && s.selected_hunks.is_none()));

    // Select src/app.rs so Diff toolbar button shows
    st.selected_rel = Some("src/app.rs".into());

    // Frame 1: full layout with conflicted Merge... button, Diff button, History menu
    let (out, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);

    // Click toolbar Refresh & Diff buttons
    let refresh_p = find_text_pos(&out.shapes, "Refresh").expect("Refresh btn");
    let diff_p = find_text_pos(&out.shapes, "Diff").expect("Diff btn");
    let sel_all_p = find_text_pos(&out.shapes, "Select All").expect("Select All");
    let merge_p = find_text_pos(&out.shapes, "Merge...").expect("Merge... btn");
    let amend_p = find_text_pos(&out.shapes, "Amend").expect("Amend cb");
    let history_p = find_text_pos(&out.shapes, "History").expect("History menu");

    let (_, act) = run_commit_frame(
        &ctx,
        raw_with(click_at(refresh_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert!(act.refresh_requested);

    let (_, act) = run_commit_frame(
        &ctx,
        raw_with(click_at(diff_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert_eq!(
        act.open_diff.as_ref().map(|e| e.rel_path.as_str()),
        Some("src/app.rs")
    );

    // Click Merge... button on conflicted row
    let (_, act) = run_commit_frame(
        &ctx,
        raw_with(click_at(merge_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert_eq!(act.resolve_conflict.as_deref(), Some("conflict.rs"));

    // Click Select All -> checks all; click again -> unchecks all
    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(sel_all_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert_eq!(st.all_tri_state(), TriState::Checked);

    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(sel_all_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert_eq!(st.all_tri_state(), TriState::Unchecked);

    // Click Tracked Changes & Untracked group headers to check both groups
    let (out_grp, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
    let changes_hdr = find_text_pos(&out_grp.shapes, "Changes (3)").expect("Changes hdr");
    let untracked_hdr =
        find_text_pos(&out_grp.shapes, "Untracked Files (1)").expect("Untracked hdr");

    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(changes_hdr, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert!(st.checked_files.contains("src/app.rs"));

    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(untracked_hdr, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert!(st.checked_files.contains("new_untracked.md"));

    // Click checkbox on app.rs row to uncheck, then click again to re-check
    let (out_rows, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
    let app_row_p = find_text_pos(&out_rows.shapes, "app.rs").expect("app.rs");
    let cb_p = Pos2::new(25.0, app_row_p.y);
    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(cb_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert_eq!(st.file_tri_state(&entries[0]), TriState::Unchecked);

    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(cb_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert_eq!(st.file_tri_state(&entries[0]), TriState::Checked);

    // Select conflict.rs by clicking its label, then double-click -> resolve_conflict
    let (out_c, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, false, &pal);
    let conf_p = find_text_pos(&out_c.shapes, "conflict.rs").expect("conflict.rs");
    let mut r1 = raw_with(click_at(conf_p, egui::PointerButton::Primary));
    r1.time = Some(1.0);
    let _ = run_commit_frame(&ctx, r1, &mut st, true, &pal);
    assert_eq!(st.selected_rel.as_deref(), Some("conflict.rs"));

    let mut r2 = raw_with(click_at(conf_p, egui::PointerButton::Primary));
    r2.time = Some(1.1);
    let (_, act) = run_commit_frame(&ctx, r2, &mut st, true, &pal);
    assert_eq!(act.resolve_conflict.as_deref(), Some("conflict.rs"));

    // Double-click app.rs -> open_diff
    let mut a1 = raw_with(click_at(app_row_p, egui::PointerButton::Primary));
    a1.time = Some(2.0);
    let _ = run_commit_frame(&ctx, a1, &mut st, true, &pal);
    let mut a2 = raw_with(click_at(app_row_p, egui::PointerButton::Primary));
    a2.time = Some(2.1);
    let (_, act) = run_commit_frame(&ctx, a2, &mut st, true, &pal);
    assert_eq!(
        act.open_diff.as_ref().map(|e| e.rel_path.as_str()),
        Some("src/app.rs")
    );

    // Context menu on conflict.rs: Show Diff, Resolve Conflicts, Open in Editor, Revert File
    for item in [
        "Show Diff",
        "Resolve Conflicts (3-Way Merge)...",
        "Open in Editor",
        "Revert File",
    ] {
        let _ = run_commit_frame(
            &ctx,
            raw_with(click_at(conf_p, egui::PointerButton::Secondary)),
            &mut st,
            true,
            &pal,
        );
        let (out_cm, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
        let p = find_text_pos(&out_cm.shapes, item).expect(item);
        let (_, act) = run_commit_frame(
            &ctx,
            raw_with(click_at(p, egui::PointerButton::Primary)),
            &mut st,
            true,
            &pal,
        );
        match item {
            "Show Diff" => assert!(act.open_diff.is_some()),
            "Resolve Conflicts (3-Way Merge)..." => assert!(act.resolve_conflict.is_some()),
            "Open in Editor" => assert!(act.open_file.is_some()),
            "Revert File" => assert!(act.rollback_file.is_some()),
            _ => unreachable!(),
        }
    }

    // Open History menu -> pick HEAD item, then pick message_history item
    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(history_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    let (out_hist, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
    let head_item = find_text_pos(&out_hist.shapes, "HEAD (deadbee)").expect("HEAD item");
    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(head_item, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert_eq!(st.message, "Prev commit\nbody");
    let _ = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);

    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(history_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    let (out_hist2, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
    let prev_item = find_text_pos(&out_hist2.shapes, "Earlier commit").expect("Earlier commit");
    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(prev_item, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert_eq!(st.message, "Earlier commit");

    // Click Commit and Commit & Push...
    let (out_btns, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
    let commit_p = find_text_pos_exact(&out_btns.shapes, "Commit").expect("Commit btn");
    let push_p = find_text_pos(&out_btns.shapes, "Commit & Push...").expect("Commit & Push");

    let (_, act) = run_commit_frame(
        &ctx,
        raw_with(click_at(commit_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert!(matches!(act.commit, Some((_, _, false, false))));

    let (_, act) = run_commit_frame(
        &ctx,
        raw_with(click_at(push_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert!(matches!(act.commit, Some((_, _, false, true))));

    // Toggle "Amend Last Commit" -> buttons keep "Commit" / "Commit & Push..." labels
    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(amend_p, egui::PointerButton::Primary)),
        &mut st,
        true,
        &pal,
    );
    assert!(st.amend);
    let (out_amend, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
    assert!(find_text_pos_exact(&out_amend.shapes, "Commit").is_some());
    assert!(find_text_pos_exact(&out_amend.shapes, "Commit & Push...").is_some());
    assert!(find_text_pos(&out_amend.shapes, "Amend Last Commit").is_some());
}

#[test]
fn commit_pane_keyboard_navigation_space_toggle_and_enter_diff() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let mut st = CommitPaneState::default();
    st.sync_files(sample_entries());
    assert!(st.selected_rel.is_none());

    let key_ev = |key: Key| {
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]
    };

    // Initial render
    let _ = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);

    // ArrowDown selects first entry ("src/app.rs"), second ArrowDown selects "conflict.rs"
    let _ = run_commit_frame(&ctx, raw_with(key_ev(Key::ArrowDown)), &mut st, true, &pal);
    assert_eq!(st.selected_rel.as_deref(), Some("src/app.rs"));

    let _ = run_commit_frame(&ctx, raw_with(key_ev(Key::ArrowDown)), &mut st, true, &pal);
    assert_eq!(st.selected_rel.as_deref(), Some("conflict.rs"));

    // ArrowUp returns to "src/app.rs"
    let _ = run_commit_frame(&ctx, raw_with(key_ev(Key::ArrowUp)), &mut st, true, &pal);
    assert_eq!(st.selected_rel.as_deref(), Some("src/app.rs"));

    // Space toggles checkbox state for selected file
    let before = st.checked_files.contains("src/app.rs");
    let _ = run_commit_frame(&ctx, raw_with(key_ev(Key::Space)), &mut st, true, &pal);
    assert_eq!(st.checked_files.contains("src/app.rs"), !before);

    // Enter opens diff for selected file
    let (_, act) = run_commit_frame(&ctx, raw_with(key_ev(Key::Enter)), &mut st, true, &pal);
    assert_eq!(
        act.open_diff.as_ref().map(|e| e.rel_path.as_str()),
        Some("src/app.rs")
    );
}

#[test]
fn commit_pane_pre_staged_index_sync_partial_badges_and_ctrl_enter_commit() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let mut st = CommitPaneState::default();
    let entries = vec![
        ChangedFileEntry {
            rel_path: "staged_partial.rs".into(),
            abs_path: PathBuf::from("/repo/staged_partial.rs"),
            status: FileVcsStatus::Modified,
            is_staged: true,
            has_unstaged: true,
            head_text: "a\nb\n".into(),
            working_text: "A\nB\n".into(),
            hunks: vec![make_hunk(0, HunkKind::Modified, 0, 2)],
        },
        ChangedFileEntry {
            rel_path: "unstaged.rs".into(),
            abs_path: PathBuf::from("/repo/unstaged.rs"),
            status: FileVcsStatus::Modified,
            is_staged: false,
            has_unstaged: true,
            head_text: "x\n".into(),
            working_text: "y\n".into(),
            hunks: vec![make_hunk(0, HunkKind::Modified, 0, 1)],
        },
    ];
    st.sync_files(entries);

    // When any file is staged in `.git/index`, only staged files default checked
    assert!(st.checked_files.contains("staged_partial.rs"));
    assert!(!st.checked_files.contains("unstaged.rs"));
    assert!(st.partial_index_paths().contains("staged_partial.rs"));

    // Renders `Partial` chip and triggers commit on Ctrl+Enter when message is non-empty
    st.message = "Commit via Ctrl+Enter".into();
    let (out, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
    assert!(
        find_text_pos(&out.shapes, "Partial").is_some(),
        "Partially staged file should render Partial badge"
    );

    let ctrl_enter_raw = raw_with(vec![
        egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
        egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
    ]);
    let (_, act) = run_commit_frame(&ctx, ctrl_enter_raw, &mut st, true, &pal);
    let (sels, msg, amend, also_push) = act.commit.expect("Ctrl+Enter should trigger commit");
    assert_eq!(msg, "Commit via Ctrl+Enter");
    assert!(!amend);
    assert!(!also_push);
    assert_eq!(sels.len(), 1);
    assert_eq!(sels[0].rel_path, "staged_partial.rs");
}

#[test]
fn merge_empty_diff_commit_and_ctrl_enter_in_message_box() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let mut st = pane_with(|m| {
        m.head_commit = Some(("1234567".into(), "Prev".into()));
        m.is_merging = true;
        m.has_unresolved_conflicts = true;
        m.amend = true;
        m.message = "Finish merge".into();
    });

    // Bug 23: Unresolved conflicts block empty-selection merge commit and merge clears amend
    assert!(!st.can_commit());
    let _ = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
    assert!(!st.amend, "amend must be cleared while merging");

    // Once conflicts are resolved, empty staged diff during merge IS committable
    st.has_unresolved_conflicts = false;
    assert!(st.can_commit());

    // Bug 28: Click into commit message box, then send Ctrl+Enter where frame-end modifiers == NONE
    // (simulating Windows key press + release arriving in one batch) and command == false!
    let (out0, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, false, &pal);
    let msg_pos = find_text_pos(&out0.shapes, "Finish merge").expect("message box text");
    let _ = run_commit_frame(
        &ctx,
        raw_with(click_at(msg_pos, egui::PointerButton::Primary)),
        &mut st,
        false,
        &pal,
    );

    let primary_only = if cfg!(target_os = "macos") {
        egui::Modifiers {
            mac_cmd: true,
            command: false,
            ..egui::Modifiers::NONE
        }
    } else {
        egui::Modifiers {
            ctrl: true,
            command: false,
            ..egui::Modifiers::NONE
        }
    };
    let batch = raw_with(vec![
        egui::Event::ModifiersChanged(primary_only),
        egui::Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: primary_only,
        },
        egui::Event::ModifiersChanged(egui::Modifiers::NONE),
        egui::Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    let (_, act) = run_commit_frame(&ctx, batch, &mut st, false, &pal);
    let (sels, msg, amend, also_push) = act.commit.expect(
        "Ctrl+Enter inside commit message field must commit even with frame-end NONE modifiers",
    );
    assert!(sels.is_empty());
    assert_eq!(msg, "Finish merge");
    assert!(!amend);
    assert!(!also_push);
}

#[test]
fn merge_mode_locks_partial_selection_and_commits_full_index() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let mut st = pane_with(|m| {
        m.head_commit = Some(("abcdef0".into(), "Base".into()));
        m.is_merging = true;
        m.has_unresolved_conflicts = false;
        m.message = "Complete merge".into();
    });
    let files = vec![
        ChangedFileEntry {
            rel_path: "shared.txt".into(),
            abs_path: PathBuf::from("shared.txt"),
            status: FileVcsStatus::Modified,
            is_staged: true,
            has_unstaged: false,
            head_text: String::new(),
            working_text: String::new(),
            hunks: Vec::new(),
        },
        ChangedFileEntry {
            rel_path: "incoming.txt".into(),
            abs_path: PathBuf::from("incoming.txt"),
            status: FileVcsStatus::Added,
            is_staged: true,
            has_unstaged: false,
            head_text: String::new(),
            working_text: String::new(),
            hunks: Vec::new(),
        },
    ];
    st.sync_files(files.clone());

    // Programmatic uncheck / set_all_checked must be ignored while merging,
    // and build_commit_selections / partial_index_paths must remain empty.
    st.set_entry_checked(&files[1], false);
    st.set_all_checked(false);
    assert!(st.checked_files.contains("shared.txt"));
    assert!(st.checked_files.contains("incoming.txt"));
    assert!(st.build_commit_selections().is_empty());
    assert!(st.partial_index_paths().is_empty());
    assert!(st.can_commit());

    // UI Spacebar toggle & checkbox clicks on incoming.txt must not uncheck it, and Commit emits empty selections (full merge).
    st.selected_rel = Some("incoming.txt".into());
    let (out, _) = run_commit_frame(
        &ctx,
        raw_with(vec![egui::Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]),
        &mut st,
        true,
        &pal,
    );
    assert!(st.checked_files.contains("incoming.txt"));
    assert!(find_text_pos(&out.shapes, "Merge in progress").is_some());

    if let Some(pos) = find_text_pos(&out.shapes, "incoming.txt") {
        let _ = run_commit_frame(
            &ctx,
            raw_with(click_at(
                Pos2::new((pos.x - 18.0).max(4.0), pos.y),
                egui::PointerButton::Primary,
            )),
            &mut st,
            true,
            &pal,
        );
    }
    assert!(st.checked_files.contains("incoming.txt"));

    if let Some(btn_pos) = find_text_pos_exact(&out.shapes, "Commit") {
        let (_, act) = run_commit_frame(
            &ctx,
            raw_with(click_at(btn_pos, egui::PointerButton::Primary)),
            &mut st,
            true,
            &pal,
        );
        let (sels, msg, amend, _) = act.commit.expect("Commit button must emit merge commit");
        assert!(sels.is_empty());
        assert_eq!(msg, "Complete merge");
        assert!(!amend);
    }
}

#[test]
fn commit_staging_model_pure_groups_navigation_and_stale_selection_cleanup() {
    let mut model = CommitStagingModel::default();
    assert_eq!(model.group_tri_state(false), TriState::Unchecked);
    assert_eq!(model.group_tri_state(true), TriState::Unchecked);
    assert!(!model.has_any_selected_file());
    assert!(!model.select_next());
    assert!(!model.select_prev());

    // Place an untracked file first in `files` to verify display-order navigation puts tracked first.
    let mut entries = sample_entries();
    entries.rotate_right(1);
    assert_eq!(entries[0].status, FileVcsStatus::Untracked);
    model.sync_files(entries);

    assert_eq!(model.group_count(false), 3);
    assert_eq!(model.group_count(true), 1);
    assert_eq!(model.group_tri_state(false), TriState::Checked);
    assert_eq!(model.group_tri_state(true), TriState::Unchecked);
    assert!(model.has_any_selected_file());

    // Message blank -> cannot commit; non-blank -> can commit via zero-alloc predicate.
    assert!(!model.can_commit());
    model.message = "Ship it".into();
    assert!(model.can_commit());

    // Group toggle unchecks all tracked files without touching untracked files.
    model.set_group_checked(false, false);
    assert_eq!(model.group_tri_state(false), TriState::Unchecked);
    assert!(!model.has_any_selected_file());
    assert!(!model.can_commit());

    // Check untracked group -> commits untracked only.
    model.set_group_checked(true, true);
    assert_eq!(model.group_tri_state(true), TriState::Checked);
    assert!(model.can_commit());
    assert_eq!(model.build_commit_selections().len(), 1);
    assert_eq!(
        model.build_commit_selections()[0].rel_path,
        "new_untracked.md"
    );

    // Keyboard navigation walks tracked files in order, then untracked last.
    assert!(model.select_next());
    assert_eq!(model.selected_rel.as_deref(), Some("src/app.rs"));
    assert!(model.select_next());
    assert_eq!(model.selected_rel.as_deref(), Some("conflict.rs"));
    assert!(model.select_next());
    assert_eq!(model.selected_rel.as_deref(), Some("removed.txt"));
    assert!(model.select_next());
    assert_eq!(model.selected_rel.as_deref(), Some("new_untracked.md"));
    // Clamps at end.
    assert!(model.select_next());
    assert_eq!(model.selected_rel.as_deref(), Some("new_untracked.md"));

    // Stepping up returns through tracked files and clamps at start.
    assert!(model.select_prev());
    assert_eq!(model.selected_rel.as_deref(), Some("removed.txt"));
    model.selected_rel = None;
    assert!(model.select_prev());
    assert_eq!(model.selected_rel.as_deref(), Some("new_untracked.md"));

    // Spacebar toggle via model toggles selected file.
    model.toggle_selected_checked();
    assert!(!model.checked_files.contains("new_untracked.md"));

    // sync_files clears stale selected_rel when that file disappears from git status.
    model.selected_rel = Some("conflict.rs".into());
    model.sync_files(vec![]);
    assert!(model.selected_rel.is_none());
    assert!(!model.has_any_selected_file());
}

#[test]
fn non_merge_unresolved_conflicts_block_can_commit_and_surface_notice() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let mut st = pane_with(|m| {
        m.head_commit = Some(("1234567".into(), "Prev".into()));
        m.is_merging = false;
        m.has_unresolved_conflicts = true;
        m.message = "Commit unrelated".into();
        m.sync_files(vec![
            ChangedFileEntry {
                rel_path: "conflict.txt".into(),
                abs_path: PathBuf::from("conflict.txt"),
                status: FileVcsStatus::Conflicted,
                is_staged: false,
                has_unstaged: false,
                head_text: String::new(),
                working_text: String::new(),
                hunks: Vec::new(),
            },
            ChangedFileEntry {
                rel_path: "unrelated.txt".into(),
                abs_path: PathBuf::from("unrelated.txt"),
                status: FileVcsStatus::Modified,
                is_staged: false,
                has_unstaged: true,
                head_text: String::new(),
                working_text: String::new(),
                hunks: Vec::new(),
            },
        ]);
        m.set_rel_checked("unrelated.txt", true);
    });

    assert!(!st.can_commit());
    let (out, act) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
    assert!(act.commit.is_none());
    assert!(
        find_text_pos(&out.shapes, "Unresolved conflicts").is_some(),
        "expected unresolved conflicts notice in Commit pane"
    );
}

#[test]
fn cherry_pick_in_progress_enforces_whole_index_commit_mode() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let mut st = pane_with(|m| {
        m.head_commit = Some(("abc1234".into(), "head msg".into()));
        m.is_cherry_picking = true;
        m.amend = true;
        m.message = "Finish cherry-pick".into();
        m.sync_files(vec![
            ChangedFileEntry {
                rel_path: "resolved.txt".into(),
                abs_path: PathBuf::from("resolved.txt"),
                status: FileVcsStatus::Modified,
                is_staged: true,
                has_unstaged: false,
                head_text: String::new(),
                working_text: String::new(),
                hunks: Vec::new(),
            },
            ChangedFileEntry {
                rel_path: "unrelated.txt".into(),
                abs_path: PathBuf::from("unrelated.txt"),
                status: FileVcsStatus::Modified,
                is_staged: false,
                has_unstaged: true,
                head_text: String::new(),
                working_text: String::new(),
                hunks: Vec::new(),
            },
        ]);
    });

    assert!(st.is_whole_index_commit_mode());
    assert!(st.can_commit());
    assert!(st.build_commit_selections().is_empty());
    let (out, _) = run_commit_frame(&ctx, raw_with(vec![]), &mut st, true, &pal);
    assert!(!st.amend, "amend must be cleared during cherry-pick");
    assert!(
        find_text_pos(&out.shapes, "Cherry-pick in progress").is_some(),
        "expected cherry-pick whole-index banner in Commit pane"
    );
}

#[test]
fn commit_pane_toolbar_fits_select_all_refresh_and_diff_within_280px() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let mut st = pane_with(|m| {
        m.sync_files(sample_entries());
        m.selected_rel = Some("src/app.rs".into());
    });

    let panel_w = 280.0_f32;
    let out = crate::test_support::discard_textures(ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(panel_w, 600.0))),
            focused: true,
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let _ = st.show(
                        ui,
                        &CommitPaneContext {
                            focused: true,
                            modal_open: false,
                            git_active: true,
                            git_network_in_flight: false,
                            git_busy_note: None,
                            group_by_directory: false,
                            git_workdir: None,
                            keymap: test_keymap(),
                            pal: &pal,
                        },
                    );
                });
        },
    ));

    fn find_text_rect_exact(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Rect> {
        fn walk(shape: &egui::Shape, needle: &str) -> Option<Rect> {
            match shape {
                egui::Shape::Text(ts) => {
                    if ts.galley.text().trim() == needle {
                        Some(Rect::from_min_size(ts.pos, ts.galley.size()))
                    } else {
                        None
                    }
                }
                egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| walk(&cs.shape, needle))
    }

    let sel_r = find_text_rect_exact(&out.shapes, "Select All")
        .expect("Select All must render in 280px Commit toolbar");
    let ref_r = find_text_rect_exact(&out.shapes, "Refresh")
        .expect("Refresh must render in 280px Commit toolbar");
    let diff_r = find_text_rect_exact(&out.shapes, "Diff")
        .expect("Diff must render in 280px Commit toolbar");

    assert!(
        sel_r.max.x < ref_r.min.x && ref_r.max.x < diff_r.min.x,
        "toolbar controls must lay out left-to-right without overlap: Select All={sel_r:?}, Refresh={ref_r:?}, Diff={diff_r:?}"
    );
    assert!(
        diff_r.max.x <= panel_w - 6.0,
        "Diff button text (max.x={:.1}) must fit inside default 280px sidebar with padding",
        diff_r.max.x
    );
}

#[test]
fn commit_pane_narrow_160px_toolbar_uses_compact_icons_without_clipping_and_live_diff_shortcut() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let mut overrides = HashMap::new();
    overrides.insert("CompareFiles".into(), "Ctrl+Alt+D".into());
    let custom_km = KeymapRegistry::from_preset(KeymapPreset::Standard, &overrides);

    let mut st = pane_with(|m| {
        m.sync_files(sample_entries());
        m.selected_rel = Some("src/app.rs".into());
    });

    let panel_w = 160.0_f32;
    let run_narrow = |events: Vec<egui::Event>,
                      st: &mut CommitPaneState|
     -> (egui::FullOutput, CommitPaneOutcome) {
        let mut outcome = CommitPaneOutcome::default();
        let out = crate::test_support::discard_textures(ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(panel_w, 600.0))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        outcome = st.show(
                            ui,
                            &CommitPaneContext {
                                focused: true,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: false,
                                git_busy_note: None,
                                group_by_directory: false,
                                git_workdir: None,
                                keymap: &custom_km,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        (out, outcome)
    };

    let (out, _) = run_narrow(vec![], &mut st);
    // Compact mode omits full text labels so all 3 buttons fit inside 160px without clipping
    assert!(
        find_text_pos_exact(&out.shapes, "Select All").is_none(),
        "160px compact toolbar must hide 'Select All' text label"
    );
    assert!(
        find_text_pos_exact(&out.shapes, "Refresh").is_none(),
        "160px compact toolbar must hide 'Refresh' text label"
    );
    assert!(
        find_text_pos_exact(&out.shapes, "Diff").is_none(),
        "160px compact toolbar must hide 'Diff' text label"
    );

    // Measure every toolbar stroke/shape in the top toolbar band (y < 36) and verify all sit <= 160px
    // AND locate the 3 interactive icon centers (Select All checkbox, Refresh, Diff).
    let mut toolbar_max_x = 0.0_f32;
    let mut diff_icon_xs = Vec::new();
    fn scan_toolbar(
        shape: &egui::Shape,
        accent: Color32,
        max_x: &mut f32,
        diff_xs: &mut Vec<(f32, f32)>,
    ) {
        match shape {
            egui::Shape::LineSegment { points, stroke } => {
                if points[0].y < 34.0 && points[1].y < 34.0 {
                    // Skip the full-width bottom divider line at y ~ 36
                    if (points[1].x - points[0].x).abs() < 120.0 {
                        *max_x = max_x.max(points[0].x.max(points[1].x));
                    }
                    if stroke.color == accent {
                        diff_xs.push((
                            f32::midpoint(points[0].x, points[1].x),
                            f32::midpoint(points[0].y, points[1].y),
                        ));
                    }
                }
            }
            egui::Shape::Rect(r) => {
                if r.rect.max.y < 36.0 && r.rect.width() < 60.0 {
                    *max_x = max_x.max(r.rect.max.x);
                }
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    scan_toolbar(s, accent, max_x, diff_xs);
                }
            }
            _ => {}
        }
    }
    for cs in &out.shapes {
        scan_toolbar(
            &cs.shape,
            pal.text_accent,
            &mut toolbar_max_x,
            &mut diff_icon_xs,
        );
    }
    assert!(
        !diff_icon_xs.is_empty(),
        "Diff icon button must paint in 160px compact toolbar"
    );
    assert!(
        toolbar_max_x <= panel_w - 4.0,
        "All 3 compact toolbar buttons must fit inside 160px without clipping (max_x={toolbar_max_x:.1})"
    );

    // Click the Diff icon directly (inside 0..160px) -> emits open_diff!
    let diff_center = Pos2::new(
        diff_icon_xs.iter().map(|(x, _)| *x).sum::<f32>() / diff_icon_xs.len() as f32,
        diff_icon_xs.iter().map(|(_, y)| *y).sum::<f32>() / diff_icon_xs.len() as f32,
    );
    assert!(diff_center.x < panel_w);
    let (_, diff_out) = run_narrow(click_at(diff_center, egui::PointerButton::Primary), &mut st);
    assert!(
        diff_out.open_diff.is_some(),
        "Clicking compact Diff icon inside 160px toolbar must emit open_diff"
    );

    // Right-click a file row -> "Show Diff" displays live keymap shortcut `Ctrl+Alt+D`
    let app_pos = find_text_pos(&out.shapes, "app.rs").expect("app.rs row");
    let _ = run_narrow(click_at(app_pos, egui::PointerButton::Secondary), &mut st);
    let (out_rc, _) = run_narrow(vec![], &mut st);
    assert!(find_text_pos(&out_rc.shapes, "Show Diff").is_some());
    assert!(
        find_text_pos(&out_rc.shapes, "Ctrl+Alt+D").is_some(),
        "Commit pane 'Show Diff' context menu must display live shortcut from KeymapRegistry"
    );
}

#[test]
fn commit_pane_cherry_pick_disabled_checkbox_selects_row_and_ctrl_enter_requests_repaint() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let km = KeymapRegistry::from_preset(KeymapPreset::Standard, &HashMap::new());

    let mut st = pane_with(|m| {
        m.sync_files(sample_entries());
        m.selected_rel = None;
        m.is_merging = false;
        m.is_cherry_picking = true;
    });

    let sim_time = std::cell::Cell::new(1.0_f64);
    let run = |events: Vec<egui::Event>,
               s: &mut CommitPaneState,
               dt: f64|
     -> (egui::FullOutput, CommitPaneOutcome) {
        let now = sim_time.get() + dt;
        sim_time.set(now);
        let mut outcome = CommitPaneOutcome::default();
        let out = crate::test_support::discard_textures(ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 600.0))),
                focused: true,
                time: Some(now),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        outcome = s.show(
                            ui,
                            &CommitPaneContext {
                                focused: true,
                                modal_open: false,
                                git_active: true,
                                git_network_in_flight: false,
                                git_busy_note: None,
                                group_by_directory: false,
                                git_workdir: None,
                                keymap: &km,
                                pal: &pal,
                            },
                        );
                    });
            },
        ));
        (out, outcome)
    };

    // 1. Clicking disabled checkbox hitbox during cherry-pick / revert must fall through to Select.
    let (out0, _) = run(vec![], &mut st, 0.02);
    let app_pos = find_text_pos(&out0.shapes, "app.rs").expect("app.rs row");
    let cb_pos = Pos2::new(22.0, app_pos.y);
    let _ = run(
        click_at(cb_pos, egui::PointerButton::Primary),
        &mut st,
        0.02,
    );
    assert_eq!(
        st.model.selected_rel.as_deref(),
        Some("src/app.rs"),
        "clicking disabled checkbox during cherry-pick must select the row"
    );

    st.model.selected_rel = None;
    st.model.is_cherry_picking = false;
    st.model.is_reverting = true;
    let _ = run(
        click_at(cb_pos, egui::PointerButton::Primary),
        &mut st,
        0.02,
    );
    assert_eq!(
        st.model.selected_rel.as_deref(),
        Some("src/app.rs"),
        "clicking disabled checkbox during revert must select the row"
    );

    // 2. Cmd/Ctrl+Enter drains Event::Key from i.events and MUST still request an immediate repaint.
    st.model.is_reverting = false;
    st.model.message = "ship commit".into();
    let _ = run(vec![], &mut st, 0.02);
    let (out_commit, commit_act) = run(
        vec![egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
        &mut st,
        0.02,
    );
    assert!(commit_act.commit.is_some());
    assert_eq!(
        out_commit.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "Cmd/Ctrl+Enter draining Event::Key must still schedule an immediate repaint"
    );
    let mut causes = Vec::new();
    let follow_time = sim_time.get() + 0.02;
    sim_time.set(follow_time);
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 600.0))),
            focused: true,
            time: Some(follow_time),
            events: vec![],
            ..Default::default()
        },
        |ui| {
            let c = ui.ctx();
            causes = c
                .repaint_causes()
                .into_iter()
                .map(|cause| format!("{cause:?}").replace('\\', "/"))
                .collect();
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let _ = st.show(
                        ui,
                        &CommitPaneContext {
                            focused: true,
                            modal_open: false,
                            git_active: true,
                            git_network_in_flight: false,
                            git_busy_note: None,
                            group_by_directory: false,
                            git_workdir: None,
                            keymap: &km,
                            pal: &pal,
                        },
                    );
                });
        },
    ));
    assert!(
        causes.iter().any(|c| c.contains("commit_pane/mod.rs")),
        "follow-up empty-event frame must cite commit_pane/mod.rs in repaint_causes, got {causes:?}"
    );
    let mut settled = false;
    for _ in 0..25 {
        let (out_idle, _) = run(vec![], &mut st, 0.05);
        if out_idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay
            > std::time::Duration::ZERO
        {
            settled = true;
            break;
        }
    }
    assert!(settled, "CommitPane must settle cleanly on idle frames");
}

#[test]
fn commit_pane_virtualizes_large_file_list_via_show_rows() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let km = KeymapRegistry::from_preset(KeymapPreset::Standard, &HashMap::new());

    let entries: Vec<ChangedFileEntry> = (0..120)
        .map(|i| ChangedFileEntry {
            rel_path: format!("src/file_{i:03}.rs"),
            abs_path: PathBuf::from(format!("/repo/src/file_{i:03}.rs")),
            status: FileVcsStatus::Modified,
            is_staged: false,
            has_unstaged: true,
            head_text: "a\n".into(),
            working_text: "b\n".into(),
            hunks: vec![make_hunk(0, HunkKind::Modified, 0, 1)],
        })
        .collect();
    let mut st = pane_with(|m| {
        m.sync_files(entries);
    });

    let out = crate::test_support::discard_textures(ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 400.0))),
            focused: true,
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let _ = st.show(
                        ui,
                        &CommitPaneContext {
                            focused: true,
                            modal_open: false,
                            git_active: true,
                            git_network_in_flight: false,
                            git_busy_note: None,
                            group_by_directory: false,
                            git_workdir: None,
                            keymap: &km,
                            pal: &pal,
                        },
                    );
                });
        },
    ));

    let mut painted_files = 0usize;
    fn count_file_labels(shape: &egui::Shape, out_count: &mut usize) {
        match shape {
            egui::Shape::Text(ts) => {
                let txt = ts.galley.text();
                if txt.starts_with("file_")
                    && Path::new(txt)
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("rs"))
                {
                    *out_count += 1;
                }
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    count_file_labels(s, out_count);
                }
            }
            _ => {}
        }
    }
    for cs in &out.shapes {
        count_file_labels(&cs.shape, &mut painted_files);
    }
    assert!(
        painted_files > 0 && painted_files < 40,
        "expected < 40 virtualized rows painted out of 120 in 400px viewport, got {painted_files}"
    );
}
