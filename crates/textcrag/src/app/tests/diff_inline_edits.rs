use super::harness::*;
use crate::app::split_canvas::SplitUiAction;
use crate::app::*;
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crag_core::ActionId;
use egui::Rect;

#[test]
fn unified_inline_edit_focus_commit_and_rollback_hunk_guards() {
    let ctx = make_ctx();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("edit.txt");
    std::fs::write(&file, "line1\nnew\nline3\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("focus_rollback_guard".into()),
        tab_title: "Diff: edit.txt".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "line1\nold\nline3\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "edit.txt".into(),
            text: "line1\nnew\nline3\n",
            editable: true,
        },
        target_right_path: Some(file.clone()),
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.unified_mode = true;
        d.editing_unified_line = Some((0, "line1_modal_draft".into()));
    }

    // 1. Opening a modal suspends focus without destroying or committing the live inline draft.
    app.modals.find_in_files.open = true;
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert_eq!(
        app.diff_merge.diff_tabs[&did].editing_unified_line,
        Some((0, "line1_modal_draft".into())),
        "opening a modal must preserve live Unified inline draft"
    );

    // 2. Closing modal & moving focus to a non-editor pane (e.g., Project tool window) commits the draft.
    app.modals.find_in_files.open = false;
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert!(app.diff_merge.diff_tabs[&did]
        .editing_unified_line
        .is_none());
    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "line1_modal_draft\nnew\nline3\n"
    );

    // 3. RollbackDiffHunk refuses when diff tab has unsaved changes (preserving right_buf + disk).
    let sel = {
        let d = &app.diff_merge.diff_tabs[&did];
        let h = &d.cached_diff.hunks[d.cached_diff.changed_indices[0]];
        crag_vcs::HunkSelection::from_diff_hunk(&d.left_buf.text(), &d.right_buf.text(), h)
    };
    let mut disp = Vec::new();
    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did, file.clone(), sel),
        &mut disp,
    );
    assert!(app
        .runtime
        .status_msg
        .contains("diff tab has unsaved changes"));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "line1\nnew\nline3\n"
    );
    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "line1_modal_draft\nnew\nline3\n"
    );

    // 4. Clean diff tab with a no-op editing_unified_line succeeds rollback and clears the draft.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.right_buf
            .replace_all_text("line1\nnew\nline3\n", &mut d.right_view.carets);
        d.mark_saved();
        d.recompute_diff_and_folds();
        d.editing_unified_line = Some((0, "line1".into()));
    }
    let clean_sel = {
        let d = &app.diff_merge.diff_tabs[&did];
        let h = &d.cached_diff.hunks[d.cached_diff.changed_indices[0]];
        crag_vcs::HunkSelection::from_diff_hunk(&d.left_buf.text(), &d.right_buf.text(), h)
    };
    app.apply_split_ui_action(
        SplitUiAction::RollbackDiffHunk(did, file.clone(), clean_sel),
        &mut disp,
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "line1\nold\nline3\n"
    );
    assert!(app.diff_merge.diff_tabs[&did]
        .editing_unified_line
        .is_none());
}

#[test]
fn split_diff_tab_preserves_unified_inline_edit_and_same_group_tab_switch_commits() {
    let ctx = make_ctx();
    let dir = tempfile::tempdir().unwrap();
    let other_file = dir.path().join("other.rs");
    std::fs::write(&other_file, "fn other() {}\n").unwrap();
    let diff_file = dir.path().join("target.rs");
    std::fs::write(&diff_file, "alpha_row\nbeta_row\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_file_at(&other_file, Some(0), Some(0));
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("split_inline_diff".into()),
        tab_title: "Diff: target.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "alpha_old\nbeta_row\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "target.rs".into(),
            text: "alpha_row\nbeta_row\n",
            editable: true,
        },
        target_right_path: Some(diff_file),
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.unified_mode = true;
    }

    // Split right so two split panes share the same TabKind::Diff(did).
    app.execute_action(&ctx, ActionId::SplitRight);
    let mut group_ids = Vec::new();
    app.workspace.splits.group_ids(&mut group_ids);
    assert_eq!(group_ids.len(), 2);
    let left_gid = group_ids[0];
    let right_gid = group_ids[1];

    // 1. Focus left split pane, click alpha_row in left pane -> must stay open across frames
    //    even while the right unfocused split renders the same DiffTabId.
    app.workspace.active_group_id = left_gid;
    app.panels.focus = FocusTarget::Editor;
    let settled = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let mut alpha_rects = Vec::new();
    for cs in &settled.shapes {
        collect_text_rects(&cs.shape, &mut alpha_rects);
    }
    let mut alphas: Vec<Rect> = alpha_rects
        .into_iter()
        .filter(|(t, _)| t.contains("alpha_row"))
        .map(|(_, r)| r)
        .collect();
    alphas.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    assert!(
        alphas.len() >= 2,
        "expected alpha_row rendered in both split panes, found {alphas:?}"
    );

    let _ = send_click(&ctx, &mut app, alphas[0].center(), 1400.0, 800.0);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    assert_eq!(
        app.diff_merge.diff_tabs[&did].editing_unified_line,
        Some((0, "alpha_row".into())),
        "left split pane must keep editing_unified_line open across frames"
    );

    // Mutate the live draft, then click beta_row in the RIGHT split pane -> commits line 0
    // and keeps line 1 open in the right pane across subsequent frames.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.editing_unified_line = Some((0, "alpha_left_edit".into()));
    }
    let mid_out = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let mut beta_rects = Vec::new();
    for cs in &mid_out.shapes {
        collect_text_rects(&cs.shape, &mut beta_rects);
    }
    let mut betas: Vec<Rect> = beta_rects
        .into_iter()
        .filter(|(t, _)| t.contains("beta_row"))
        .map(|(_, r)| r)
        .collect();
    betas.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    assert!(betas.len() >= 2);

    let _ = send_click(
        &ctx,
        &mut app,
        betas.last().unwrap().center(),
        1400.0,
        800.0,
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    assert_eq!(app.workspace.active_group_id, right_gid);
    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "alpha_left_edit\nbeta_row\n",
        "clicking beta_row in right split pane must commit prior draft from left pane"
    );
    assert_eq!(
        app.diff_merge.diff_tabs[&did].editing_unified_line,
        Some((1, "beta_row".into())),
        "right split pane must keep editing_unified_line open even though left pane renders first"
    );

    // 2. Switching away from the diff tab in the SAME split group via NextTab commits the draft.
    // Unsplit the active right pane so left_gid holds [other.rs, Diff: target.rs], then NextTab.
    app.execute_action(&ctx, ActionId::Unsplit);
    app.workspace.active_group_id = left_gid;
    app.panels.focus = FocusTarget::Editor;
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.editing_unified_line = Some((1, "beta_tab_switch_edit".into()));
    }
    app.execute_action(&ctx, ActionId::NextTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    assert!(
        app.diff_merge.diff_tabs[&did]
            .editing_unified_line
            .is_none(),
        "NextTab away from Unified diff tab must commit active inline edit"
    );
    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "alpha_left_edit\nbeta_tab_switch_edit\n"
    );

    // 3. Clicking the sibling tab header in the same split group commits on the same frame.
    app.execute_action(&ctx, ActionId::NextTab);
    let tab_frame = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.editing_unified_line = Some((1, "beta_header_click_edit".into()));
    }
    let other_tab_rect = find_text_rect(&tab_frame, "other.rs").expect("other.rs tab header");
    let _ = send_click(&ctx, &mut app, other_tab_rect.center(), 1400.0, 800.0);
    assert!(
        app.diff_merge.diff_tabs[&did]
            .editing_unified_line
            .is_none(),
        "clicking sibling tab header must commit active inline edit on the same frame"
    );
    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "alpha_left_edit\nbeta_header_click_edit\n"
    );

    // 4. No-op unfocused commit via commit_unfocused_diff_inline_edits must request immediate repaint.
    app.execute_action(&ctx, ActionId::NextTab);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.editing_unified_line = Some((1, "beta_header_click_edit".into()));
    }
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
    let noop_out = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    assert!(app.diff_merge.diff_tabs[&did]
        .editing_unified_line
        .is_none());
    assert_eq!(
        noop_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "no-op unfocused inline commit must request an immediate repaint"
    );
}

#[test]
fn split_working_tree_diff_right_toolbar_stage_unstage_preserves_exact_hunk_and_remaps_staged_ids()
{
    let ctx = make_ctx();
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    let head_txt = "a\nx\nb\nc\nd\ne\nf\n";
    let work_txt = "a\nx\nB\nc\nD\ne\nF\n";
    std::fs::write(&main_rs, head_txt).unwrap();
    ws.stage_file(&main_rs).unwrap();
    ws.commit_selected(
        &[crag_vcs::PartialCommitFile {
            rel_path: "src/main.rs".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "seed multi-hunk",
        false,
    )
    .unwrap();
    std::fs::write(&main_rs, work_txt).unwrap();

    // Stage ONLY hunk d->D in the Git index.
    let init_diff = crag_vcs::compute_diff(head_txt, work_txt);
    let d_hunk = init_diff
        .hunks
        .iter()
        .find(|h| h.left_start == 4 && h.left_end == 5)
        .expect("d->D hunk");
    let d_sel = crag_vcs::HunkSelection::from_diff_hunk(head_txt, work_txt, d_hunk);
    ws.stage_hunk_selection(&main_rs, None, &d_sel).unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some(format!("git_head:{}", main_rs.display())),
        tab_title: "Diff: main.rs".into(),
        tooltip: "Git Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: head_txt,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "main.rs".into(),
            text: work_txt,
            editable: true,
        },
        target_right_path: Some(main_rs.clone()),
    });
    let init_staged = ws.staged_hunk_ids(&main_rs, work_txt);
    assert!(init_staged.contains(&d_hunk.id));
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.is_working_tree_git_diff = true;
        d.unified_mode = true;
        d.pending_scroll_to_first_hunk = false;
        d.set_staged_hunk_ids(init_staged);
    }

    // Split right so left_gid (focused) and right_gid (unfocused) share the same working-tree Diff.
    app.execute_action(&ctx, ActionId::SplitRight);
    let mut group_ids = Vec::new();
    app.workspace.splits.group_ids(&mut group_ids);
    assert_eq!(group_ids.len(), 2);
    let left_gid = group_ids[0];
    app.workspace.active_group_id = left_gid;
    app.panels.focus = FocusTarget::Editor;

    // Advance selection from hunk 0 (b->B) to hunk 1 (d->D, staged) via F7 shortcut.
    let _ = run_frame(&ctx, &mut app, make_raw(1800.0, 800.0));
    let _ = send_key(
        &ctx,
        &mut app,
        egui::Key::F7,
        egui::Modifiers::NONE,
        1800.0,
        800.0,
    );

    // Case A (Split pane): Edit line 0 (a->A) inline in LEFT split, then click Unstage in RIGHT
    // split toolbar. Left pane commits on blur before right pane renders; right pane must still
    // unstage exact d->D (NOT flip to Stage and stage b->B!).
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.editing_unified_line = Some((0, "A".into()));
    }
    let f_edit = run_frame(&ctx, &mut app, make_raw(1800.0, 800.0));
    let mut unstage_rects = Vec::new();
    for cs in &f_edit.shapes {
        collect_text_rects(&cs.shape, &mut unstage_rects);
    }
    let right_unstage = unstage_rects
        .into_iter()
        .filter(|(t, _)| t.contains("Unstage"))
        .map(|(_, r)| r)
        .max_by(|a, b| a.min.x.total_cmp(&b.min.x))
        .expect("right pane Unstage button");
    let _ = send_click(&ctx, &mut app, right_unstage.center(), 1800.0, 800.0);
    let _ = run_frame(&ctx, &mut app, make_raw(1800.0, 800.0));

    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "A\nx\nB\nc\nD\ne\nF\n"
    );
    let staged_after_a = ws.staged_hunk_ids(&main_rs, "A\nx\nB\nc\nD\ne\nF\n");
    assert!(
        staged_after_a.is_empty(),
        "clicking right-pane Unstage after left-pane inline edit must unstage d->D and never stage b->B, got {staged_after_a:?}"
    );

    // Case A2 (Split pane, real 2-frame click on Stage while left-pane inline edit eliminates
    // selected hunk b->B): Press blurs left TextEdit on frame 1, release clicks Stage on frame 2;
    // must commit B->b and NOT silently stage shifted hunk d->D!
    app.workspace.active_group_id = left_gid;
    app.panels.focus = FocusTarget::Editor;
    let _ = run_frame(&ctx, &mut app, make_raw(1800.0, 800.0));
    // Step back from hunk 2 (d->D) to hunk 1 (b->B) via Shift+F7.
    let _ = send_key(
        &ctx,
        &mut app,
        egui::Key::F7,
        egui::Modifiers::SHIFT,
        1800.0,
        800.0,
    );
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.editing_unified_line = Some((2, "b".into()));
    }
    let f_b = run_frame(&ctx, &mut app, make_raw(1800.0, 800.0));
    let mut stage_rects = Vec::new();
    for cs in &f_b.shapes {
        collect_text_rects(&cs.shape, &mut stage_rects);
    }
    let right_stage = stage_rects
        .into_iter()
        .filter(|(t, _)| t.contains("Stage"))
        .map(|(_, r)| r)
        .max_by(|a, b| a.min.x.total_cmp(&b.min.x))
        .expect("right pane Stage button");
    let _ = send_click(&ctx, &mut app, right_stage.center(), 1800.0, 800.0);
    let _ = run_frame(&ctx, &mut app, make_raw(1800.0, 800.0));
    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "A\nx\nb\nc\nD\ne\nF\n"
    );
    assert!(
        ws.staged_hunk_ids(&main_rs, "A\nx\nb\nc\nD\ne\nF\n")
            .is_empty(),
        "2-frame right-pane Stage click when left-pane edit eliminated b->B must NOT stage d->D"
    );
    // Restore B for subsequent remap checks.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.right_buf
            .replace_all_text("A\nx\nB\nc\nD\ne\nF\n", &mut d.right_view.carets);
        d.recompute_diff_and_folds();
    }

    // Case B (Remap on hunk merge/shift): Re-stage ONLY d->D against A\nx\nB\nc\nD\ne\nF\n.
    let cur_diff = crag_vcs::compute_diff(head_txt, "A\nx\nB\nc\nD\ne\nF\n");
    let d_hunk2 = cur_diff
        .hunks
        .iter()
        .find(|h| h.left_start == 4 && h.left_end == 5)
        .expect("d->D hunk after a->A");
    let d_sel2 =
        crag_vcs::HunkSelection::from_diff_hunk(head_txt, "A\nx\nB\nc\nD\ne\nF\n", d_hunk2);
    ws.stage_hunk_selection(&main_rs, Some(b"A\nx\nB\nc\nD\ne\nF\n"), &d_sel2)
        .unwrap();
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.set_staged_hunk_ids(ws.staged_hunk_ids(&main_rs, "A\nx\nB\nc\nD\ne\nF\n"));
        // Edit line 1 (x -> X), merging lines 0..3 into id=0, shifting d->D to id=2 and f->F to id=4!
        d.editing_unified_line = Some((1, "X".into()));
        assert!(d.commit_unified_inline_edit());
        d.recompute_diff_and_folds();
        let new_d_id = d
            .cached_diff
            .hunks
            .iter()
            .find(|h| h.left_start == 4 && h.left_end == 5)
            .expect("remapped d->D")
            .id;
        let new_f_id = d
            .cached_diff
            .hunks
            .iter()
            .find(|h| h.left_start == 6 && h.left_end == 7)
            .expect("unstaged f->F")
            .id;
        assert!(
            d.staged_hunk_ids.contains(&new_d_id),
            "staged d->D must remap to its new sequential id {new_d_id}"
        );
        assert!(
            !d.staged_hunk_ids.contains(&new_f_id),
            "unstaged f->F (id={new_f_id}) must never inherit d->D's stale id"
        );

        // Case C (swap_sides with inline edit inside staged hunk): Editing d->DD and calling
        // swap_sides() twice must NOT stash/restore stale staged_hunk_ids for d->DD.
        d.editing_unified_line = Some((4, "DD".into()));
        d.swap_sides();
        d.swap_sides();
        assert!(
            d.staged_hunk_ids.is_empty(),
            "swap_sides must remap/drop staged_hunk_ids for inline edits before stashing"
        );
    }

    // Case D (diff_opts change refreshes staged_hunk_ids via GitWorker):
    // Reset working text to match staged d->D, change diff_opts, and verify sync worker refresh.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.right_buf
            .replace_all_text("A\nx\nB\nc\nD\ne\nF\n", &mut d.right_view.carets);
        d.diff_opts.ignore = crag_vcs::DiffIgnoreMode::IgnoreWhitespaces;
        d.recompute_diff_and_folds();
        assert!(
            d.staged_hunk_ids.is_empty(),
            "changing diff_opts must immediately clear stale staged_hunk_ids"
        );
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let d_refreshed = &app.diff_merge.diff_tabs[&did];
    let d_id_opts = d_refreshed
        .cached_diff
        .hunks
        .iter()
        .find(|h| h.left_start == 4 && h.left_end == 5)
        .expect("d->D under IgnoreAllWhitespaces")
        .id;
    assert!(
        d_refreshed.staged_hunk_ids.contains(&d_id_opts),
        "GitWorker DiffTabStagedHunks must restore exact staged_hunk_ids after diff_opts change"
    );
}

#[test]
fn reopen_dirty_diff_state_refresh_races_close_project_cache_and_save_repaint() {
    let ctx = make_ctx();
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    let head_txt = "a\nx\nb\nc\nd\n";
    let work_txt = "a\nx\nB\nc\nD\n";
    std::fs::write(&main_rs, head_txt).unwrap();
    ws.stage_file(&main_rs).unwrap();
    ws.commit_selected(
        &[crag_vcs::PartialCommitFile {
            rel_path: "src/main.rs".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "seed dirty reopen test",
        false,
    )
    .unwrap();
    std::fs::write(&main_rs, work_txt).unwrap();

    // Stage d->D in Git index.
    let init_diff = crag_vcs::compute_diff(head_txt, work_txt);
    let d_hunk = init_diff
        .hunks
        .iter()
        .find(|h| h.left_start == 4 && h.left_end == 5)
        .expect("d->D");
    let d_sel = crag_vcs::HunkSelection::from_diff_hunk(head_txt, work_txt, d_hunk);
    ws.stage_hunk_selection(&main_rs, None, &d_sel).unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));

    // Open working-tree diff via ActionId::CompareFiles.
    app.execute_action(&ctx, ActionId::CompareFiles);
    let did = app.active_diff_tab_id().expect("opened git_head diff tab");
    assert!(app.diff_merge.diff_tabs[&did].is_working_tree_git_diff);
    assert!(app.diff_merge.diff_tabs[&did]
        .staged_hunk_ids
        .contains(&d_hunk.id));

    // 1. Re-opening an already-open DIRTY unswapped tab via CompareFiles must NOT stamp disk's
    //    staged_hunk_ids onto the dirty d->DD right buffer.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.unified_mode = true;
        d.editing_unified_line = Some((4, "DD".into()));
        assert!(d.commit_unified_inline_edit());
        d.recompute_diff_and_folds();
        assert!(d.staged_hunk_ids.is_empty());
    }
    // Focus main.rs buffer tab so CompareFiles targets main.rs, then re-invoke CompareFiles.
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::CompareFiles);
    assert_eq!(app.active_diff_tab_id(), Some(did));
    assert!(
        app.diff_merge.diff_tabs[&did].staged_hunk_ids.is_empty(),
        "re-opening dirty git_head diff must not overwrite staged_hunk_ids with disk's staged set"
    );
    assert!(
        app.diff_merge.diff_tabs[&did].staged_hunk_ids_key.is_none(),
        "re-opening dirty git_head diff must leave staged_hunk_ids_key invalidated for worker sync"
    );

    // 2. Re-opening an already-open DIRTY+SWAPPED tab must NOT clobber is_working_tree_git_diff = false.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.swap_sides();
        assert!(!d.is_working_tree_git_diff);
        assert!(d.is_dirty());
    }
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::CompareFiles);
    assert!(
        !app.diff_merge.diff_tabs[&did].is_working_tree_git_diff,
        "re-opening a dirty swapped diff tab must keep is_working_tree_git_diff == false"
    );

    // Swap back and restore clean buffer matching disk for async StateRefreshed race tests.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.swap_sides();
        d.right_buf
            .replace_all_text(work_txt, &mut d.right_view.carets);
        d.mark_saved();
        d.recompute_diff_and_folds();
        d.set_staged_hunk_ids(ws.staged_hunk_ids(&main_rs, work_txt));
    }

    // 3. Async StateRefreshed arriving while diff_opts changed must NOT stamp DoNotIgnore IDs
    //    under IgnoreWhitespaces; and arriving while an uncommitted inline edit is open must
    //    clear staged_hunk_ids_key so cancelling via Escape still re-syncs.
    let tab_path = app.diff_merge.diff_tabs[&did]
        .target_right_path
        .clone()
        .expect("diff target_right_path");
    let refresh_gen = app.workers.git_refresh_gen();
    let repo_gen = app.workers.git_repo_gen();
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.diff_opts.ignore = crag_vcs::DiffIgnoreMode::IgnoreWhitespaces;
        d.set_staged_hunk_ids([999].into_iter().collect());
    }
    let stale_snap = GitResult::StateRefreshed(Box::new(workers::GitStateSnapshot {
        refresh_gen,
        repo_gen,
        repo_valid: true,
        status_ok: true,
        current_branch: "master".into(),
        ahead_behind: (0, 0),
        vcs_statuses: HashMap::new(),
        head_oid: None,
        head_commit: None,
        head_commit_ok: true,
        is_merging: false,
        is_cherry_picking: false,
        is_reverting: false,
        has_unresolved_conflicts: false,
        changed_files: Vec::new(),
        head_diff_updates: Vec::new(),
        head_image_diff_updates: Vec::new(),
        head_diff_staged: vec![(
            tab_path.clone(),
            crag_vcs::DiffOptions::default(),
            [d_hunk.id].into_iter().collect(),
        )],
        branches: None,
        commit_graph_rows: None,
        selected_commit_oid: None,
        selected_commit_files: None,
    }));
    app.apply_git_result(stale_snap);
    assert!(
        app.diff_merge.diff_tabs[&did].staged_hunk_ids.is_empty(),
        "StateRefreshed with DoNotIgnore staged IDs must clear mismatched IDs under IgnoreWhitespaces"
    );
    assert!(app.diff_merge.diff_tabs[&did].staged_hunk_ids_key.is_none());

    // Uncommitted inline edit race: StateRefreshed while editing_unified_line is dirty must clear key.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.diff_opts = crag_vcs::DiffOptions::default();
        d.set_staged_hunk_ids([d_hunk.id].into_iter().collect());
        d.editing_unified_line = Some((0, "A_uncommitted".into()));
    }
    let dirty_snap = GitResult::StateRefreshed(Box::new(workers::GitStateSnapshot {
        refresh_gen,
        repo_gen,
        repo_valid: true,
        status_ok: true,
        current_branch: "master".into(),
        ahead_behind: (0, 0),
        vcs_statuses: HashMap::new(),
        head_oid: None,
        head_commit: None,
        head_commit_ok: true,
        is_merging: false,
        is_cherry_picking: false,
        is_reverting: false,
        has_unresolved_conflicts: false,
        changed_files: Vec::new(),
        head_diff_updates: Vec::new(),
        head_image_diff_updates: Vec::new(),
        head_diff_staged: vec![(tab_path, crag_vcs::DiffOptions::default(), HashSet::new())],
        branches: None,
        commit_graph_rows: None,
        selected_commit_oid: None,
        selected_commit_files: None,
    }));
    app.apply_git_result(dirty_snap);
    assert!(
        app.diff_merge.diff_tabs[&did].staged_hunk_ids_key.is_none(),
        "StateRefreshed skipped on dirty inline-edit tab must clear staged_hunk_ids_key"
    );

    // 4. ActionId::Save and ActionId::SaveAll on a no-op inline edit clear editing_unified_line
    //    AND schedule an immediate repaint.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.editing_unified_line = Some((0, "a".into())); // no-op draft
    }
    let save_out =
        crate::test_support::discard_textures(ctx.run_pass(make_raw(1280.0, 800.0), |c| {
            app.execute_action(c, ActionId::Save);
        }));
    assert!(app.diff_merge.diff_tabs[&did]
        .editing_unified_line
        .is_none());
    assert_eq!(
        save_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "ActionId::Save dismissing a no-op inline edit must request immediate repaint"
    );

    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.editing_unified_line = Some((0, "a".into()));
    }
    let save_all_out =
        crate::test_support::discard_textures(ctx.run_pass(make_raw(1280.0, 800.0), |c| {
            app.execute_action(c, ActionId::SaveAll);
        }));
    assert!(app.diff_merge.diff_tabs[&did]
        .editing_unified_line
        .is_none());
    assert_eq!(
        save_all_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "ActionId::SaveAll dismissing a no-op inline edit must request immediate repaint"
    );

    // 5. CloseProject and refresh_git_state() with vcs.git == None must clear staged_hunk_ids
    //    and staged_hunk_ids_key on open diff tabs (including stashed swapped state).
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.set_staged_hunk_ids([d_hunk.id].into_iter().collect());
    }
    app.execute_action(&ctx, ActionId::CloseProject);
    assert!(app.diff_merge.diff_tabs[&did].staged_hunk_ids.is_empty());
    assert!(app.diff_merge.diff_tabs[&did].staged_hunk_ids_key.is_none());

    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.set_staged_hunk_ids([d_hunk.id].into_iter().collect());
        d.swap_sides(); // stash staged_hunk_ids while swapped
    }
    app.vcs.git = None;
    app.refresh_git_state();
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.swap_sides();
        assert!(
            d.staged_hunk_ids.is_empty(),
            "refresh_git_state with vcs.git == None must also clear stashed staged_hunk_ids"
        );
    }
}

#[test]
fn diff_staged_hunks_delivery_survives_frame2_recompute_epoch_guards_and_swapped_refresh() {
    let ctx = make_ctx();
    let (dir, main_rs, lib_rs, ws) = make_git_project();
    let head_txt = "a\nx\nb\nc\nd\ne\nf\n";
    let work_txt = "a\nx\nB\nc\nD\ne\nF\n";
    std::fs::write(&main_rs, head_txt).unwrap();
    ws.stage_file(&main_rs).unwrap();
    ws.commit_selected(
        &[crag_vcs::PartialCommitFile {
            rel_path: "src/main.rs".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "seed round10 multi-hunk",
        false,
    )
    .unwrap();
    std::fs::write(&main_rs, work_txt).unwrap();

    // Stage ONLY d->D (line 4).
    let init_diff = crag_vcs::compute_diff(head_txt, work_txt);
    let d_hunk = init_diff
        .hunks
        .iter()
        .find(|h| h.left_start == 4 && h.left_end == 5)
        .expect("d->D");
    let d_sel = crag_vcs::HunkSelection::from_diff_hunk(head_txt, work_txt, d_hunk);
    ws.stage_hunk_selection(&main_rs, None, &d_sel).unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.execute_action(&ctx, ActionId::CompareFiles);
    let did = app.active_diff_tab_id().expect("opened git_head diff tab");

    // 1. HIGH #1 (Unified Enter commit + sync delivery on Frame 1 + recompute on Frame 2):
    //    Editing line 0 (a->A) and pressing Enter delivers post-edit staged_hunk_ids at the end
    //    of Frame 1 before Frame 2's recompute_diff_and_folds(); Frame 2 must NOT double-remap
    //    d->D's new id onto unrelated unstaged f->F!
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.unified_mode = true;
        d.pending_scroll_to_first_hunk = false;
        d.editing_unified_line = Some((0, "A".into()));
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    // Frame 1: Enter commits line 0 -> end of frame delivers DiffTabStagedHunks for A/x/B/c/D/e/F.
    let _ = send_key(
        &ctx,
        &mut app,
        egui::Key::Enter,
        egui::Modifiers::NONE,
        1280.0,
        800.0,
    );
    // Frame 2: show_in_tab sees last_versions != (0, 1) and runs recompute_diff_and_folds().
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    {
        let d = &app.diff_merge.diff_tabs[&did];
        assert_eq!(d.right_buf.text(), "A\nx\nB\nc\nD\ne\nF\n");
        let new_d_id = d
            .cached_diff
            .hunks
            .iter()
            .find(|h| h.left_start == 4 && h.left_end == 5)
            .expect("d->D after a->A")
            .id;
        let new_f_id = d
            .cached_diff
            .hunks
            .iter()
            .find(|h| h.left_start == 6 && h.left_end == 7)
            .expect("f->F after a->A")
            .id;
        assert!(
            d.staged_hunk_ids.contains(&new_d_id),
            "Frame 2 recompute must preserve delivered staged_hunk_ids for d->D (id={new_d_id}), got {:?}",
            d.staged_hunk_ids
        );
        assert!(
            !d.staged_hunk_ids.contains(&new_f_id),
            "Frame 2 recompute must NOT double-remap d->D onto unstaged f->F (id={new_f_id})"
        );
    }

    // 2. HIGH #1 (Side-by-Side / multi-line edit delivered before recompute_diff_and_folds):
    //    Mutating right_buf without last_inline_edit, delivering DiffTabStagedHunks, and then
    //    running recompute_diff_and_folds() must NOT wipe the delivered staged_hunk_ids.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.unified_mode = false;
        d.right_buf
            .replace_all_text("AA\nx\nB\nc\nD\ne\nF\n", &mut d.right_view.carets);
    }
    // Frame 1 delivers DiffTabStagedHunks in pre-pass/post-pass; Frame 2 settles recompute.
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    {
        let d = &app.diff_merge.diff_tabs[&did];
        let sbs_d_id = d
            .cached_diff
            .hunks
            .iter()
            .find(|h| h.left_start == 4 && h.left_end == 5)
            .expect("d->D in Side-by-Side")
            .id;
        assert!(
            d.staged_hunk_ids.contains(&sbs_d_id),
            "Side-by-Side delivered staged_hunk_ids must not be wiped by recompute_diff_and_folds"
        );
    }

    // 3. HIGH #2 (Stale DiffTabStagedHunks across refresh_if_clean / step_diff_series):
    //    Capture key at file A (versions 0, 0), switch tab via refresh_if_clean to lib_rs
    //    (versions also 0, 0, refresh_epoch bumped!), then deliver stale result for old epoch.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.mark_saved();
    }
    let old_key = app.diff_merge.diff_tabs[&did].current_staged_hunk_key();
    let refresh_gen = app.workers.git_refresh_gen();
    let repo_gen = app.workers.git_repo_gen();
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.refresh_if_clean(DiffTabSpec {
            dedup_key: Some(format!("git_head:{}", lib_rs.display())),
            tab_title: "Diff: lib.rs".into(),
            tooltip: "Diff".into(),
            left: DiffPaneSpec {
                label: "HEAD".into(),
                text: "old_lib\n",
                editable: false,
            },
            right: DiffPaneSpec {
                label: "lib.rs".into(),
                text: "new_lib\n",
                editable: true,
            },
            target_right_path: Some(lib_rs.clone()),
        });
        d.is_working_tree_git_diff = true;
    }
    assert_ne!(
        app.diff_merge.diff_tabs[&did].refresh_epoch,
        old_key.refresh_epoch
    );
    app.apply_git_result(GitResult::DiffTabStagedHunks {
        refresh_gen,
        repo_gen,
        did,
        key: old_key,
        staged_hunk_ids: [0, 1, 2].into_iter().collect(),
    });
    assert!(
        app.diff_merge.diff_tabs[&did].staged_hunk_ids.is_empty(),
        "stale DiffTabStagedHunks from prior refresh_epoch must not poison switched file"
    );
    assert!(app.diff_merge.diff_tabs[&did].staged_hunk_ids_key.is_none());

    // 4. MEDIUM #4 (refresh_git_state with vcs.git.is_some() clears stashed staged_hunk_ids):
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.set_staged_hunk_ids([0].into_iter().collect());
        d.swap_sides(); // stashes staged_hunk_ids = {0}
        assert!(!d.is_working_tree_git_diff);
    }
    assert!(app.vcs.git.is_some());
    app.refresh_git_state();
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.swap_sides(); // swaps back: stashed IDs must have been cleared by refresh_git_state()!
        assert!(
            d.staged_hunk_ids.is_empty(),
            "refresh_git_state with active GitWorkspace must clear stashed staged_hunk_ids on swapped tabs"
        );
    }

    // 5. MEDIUM #1 (Async diff_opts round-trip O1 -> O2 -> O1 while K2 is in-flight):
    //    Switching O1 -> O2 clears staged_hunk_ids AND invalidates staged_hunk_ids_key = None
    //    so toggling back O2 -> O1 re-dispatches K1 instead of staying permanently empty.
    let o1 = crag_vcs::DiffOptions::default();
    let o2 = crag_vcs::DiffOptions {
        ignore: crag_vcs::DiffIgnoreMode::IgnoreWhitespaces,
        ..crag_vcs::DiffOptions::default()
    };
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.refresh_if_clean(DiffTabSpec {
            dedup_key: Some(format!("git_head:{}", main_rs.display())),
            tab_title: "Diff: main.rs".into(),
            tooltip: "Diff".into(),
            left: DiffPaneSpec {
                label: "HEAD".into(),
                text: head_txt,
                editable: false,
            },
            right: DiffPaneSpec {
                label: "main.rs".into(),
                text: work_txt,
                editable: true,
            },
            target_right_path: Some(main_rs.clone()),
        });
        d.is_working_tree_git_diff = true;
        d.diff_opts = o1;
        d.recompute_diff_and_folds();
        d.set_staged_hunk_ids(ws.staged_hunk_ids(&main_rs, work_txt));
        assert!(d.staged_hunk_ids.contains(&d_hunk.id));
        let k1 = d.current_staged_hunk_key();
        assert_eq!(d.staged_hunk_ids_key, Some(k1));

        // Frame 1: O1 -> O2 clears staged_hunk_ids AND MUST clear staged_hunk_ids_key = None!
        d.diff_opts = o2;
        d.recompute_diff_and_folds();
        assert!(d.staged_hunk_ids.is_empty());
        assert!(
            d.staged_hunk_ids_key.is_none(),
            "recompute_diff_and_folds clearing staged_hunk_ids on diff_opts change must clear staged_hunk_ids_key"
        );

        // Frame 2 (before K2 completes): toggle back O2 -> O1.
        d.diff_opts = o1;
        d.recompute_diff_and_folds();
        assert!(d.staged_hunk_ids_key.is_none());
    }
    // Now run a frame: request_diff_tab_staged_hunks_refresh() sees staged_hunk_ids_key == None != Some(K1)
    // and re-dispatches K1, restoring d->D's staged state!
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert!(
        app.diff_merge.diff_tabs[&did]
            .staged_hunk_ids
            .contains(&d_hunk.id),
        "toggling diff_opts O1 -> O2 -> O1 while K2 is in-flight must re-dispatch K1 and restore staged d->D"
    );
}

#[test]
fn diff_readonly_left_click_then_right_edit_allows_undo_and_state_refreshed_clears_stashed_staged_hunks(
) {
    let ctx = make_ctx();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("undo_target.rs");
    std::fs::write(&file, "alpha\nbeta_new\ngamma\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some(format!("git_head:{}", file.display())),
        tab_title: "Diff: undo_target.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "alpha\nbeta_old\ngamma\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "undo_target.rs".into(),
            text: "alpha\nbeta_new\ngamma\n",
            editable: true,
        },
        target_right_path: Some(file.clone()),
    });

    // 1. MEDIUM #2 (Side-by-Side): click read-only Left pane (active_pane_right = false),
    //    then type directly into Right pane -> active_pane_right flips to true and Undo works!
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.is_working_tree_git_diff = true;
        d.unified_mode = false;
        d.active_pane_right = false;
        d.pending_scroll_to_first_hunk = false;
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut ev_type = make_raw(1280.0, 800.0);
    ev_type.events.push(egui::Event::Text("Z".into()));
    let _ = run_frame(&ctx, &mut app, ev_type);
    {
        let d = &app.diff_merge.diff_tabs[&did];
        assert!(
            d.right_buf.text().starts_with("Zalpha\n"),
            "expected Side-by-Side edit on right_buf, got {:?}",
            d.right_buf.text()
        );
        assert!(
            d.active_pane_right,
            "editing right_buf in Side-by-Side must switch active_pane_right = true for Undo/Redo"
        );
    }
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "alpha\nbeta_new\ngamma\n",
        "ActionId::Undo must undo Side-by-Side right_buf edit even after prior Left pane click"
    );

    // 2. MEDIUM #2 (Unified): start with active_pane_right = false, switch to Unified,
    //    edit a working line inline and commit -> active_pane_right flips to true and Undo works!
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.active_pane_right = false;
        d.unified_mode = true;
    }
    let f_uni = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let beta_pos = crate::test_support::find_text_pos(&f_uni, "beta_new")
        .expect("beta_new row in Unified diff");
    let _ = send_click(&ctx, &mut app, beta_pos, 1280.0, 800.0);
    assert!(
        app.diff_merge.diff_tabs[&did].active_pane_right,
        "starting Unified inline edit must set active_pane_right = true"
    );
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.active_pane_right = false; // also verify commit path sets active_pane_right = true
        d.editing_unified_line = Some((1, "beta_inline_edited".into()));
    }
    let _ = send_key(
        &ctx,
        &mut app,
        egui::Key::Enter,
        egui::Modifiers::NONE,
        1280.0,
        800.0,
    );
    {
        let d = &app.diff_merge.diff_tabs[&did];
        assert_eq!(d.right_buf.text(), "alpha\nbeta_inline_edited\ngamma\n");
        assert!(
            d.active_pane_right,
            "committing Unified inline edit must set active_pane_right = true"
        );
    }
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "alpha\nbeta_new\ngamma\n",
        "ActionId::Undo must undo Unified inline edit after prior Left pane click"
    );

    // 3. LOW #3: Async GitResult::StateRefreshed arriving while a working-tree diff tab is swapped
    //    must clear its stashed staged_hunk_ids so swapping back never resurrects stale badges.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.is_working_tree_git_diff = true;
        d.set_staged_hunk_ids([0].into_iter().collect());
        d.swap_sides(); // simulates user swapping sides while GitJob::RefreshState is in-flight
        assert!(!d.is_working_tree_git_diff);
    }
    let refresh_gen = app.workers.git_refresh_gen();
    let repo_gen = app.workers.git_repo_gen();
    app.apply_git_result(GitResult::StateRefreshed(Box::new(
        workers::GitStateSnapshot {
            refresh_gen,
            repo_gen,
            repo_valid: true,
            status_ok: true,
            current_branch: "main".into(),
            ahead_behind: (0, 0),
            vcs_statuses: HashMap::new(),
            head_oid: None,
            head_commit: None,
            head_commit_ok: true,
            is_merging: false,
            is_cherry_picking: false,
            is_reverting: false,
            has_unresolved_conflicts: false,
            changed_files: Vec::new(),
            head_diff_updates: Vec::new(),
            head_image_diff_updates: Vec::new(),
            head_diff_staged: Vec::new(),
            branches: None,
            commit_graph_rows: None,
            selected_commit_oid: None,
            selected_commit_files: None,
        },
    )));
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.swap_sides(); // swap back to HEAD | Working
        assert!(
            d.staged_hunk_ids.is_empty(),
            "async StateRefreshed must clear stashed staged_hunk_ids on swapped tabs, got {:?}",
            d.staged_hunk_ids
        );
    }
}

#[test]
fn diff_readonly_pane_click_preserves_copy_and_routes_mutating_actions_and_series_step_repaints() {
    let ctx = make_ctx();
    let dir = tempfile::tempdir().unwrap();
    let f1 = dir.path().join("one.rs");
    let f2 = dir.path().join("two.rs");
    std::fs::write(&f1, "alpha\nbeta_work\ngamma\n").unwrap();
    std::fs::write(&f2, "two_work\n").unwrap();

    let mut app = TextCragApp::new(None, None, None, true);
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some(format!("git_head:{}", f1.display())),
        tab_title: "Diff: one.rs".into(),
        tooltip: "Diff".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: "HEAD_LINE\nbeta_head\ngamma\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "one.rs".into(),
            text: "alpha\nbeta_work\ngamma\n",
            editable: true,
        },
        target_right_path: Some(f1.clone()),
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.unified_mode = false;
        d.active_pane_right = false; // simulates clicking read-only HEAD pane
        d.pending_scroll_to_first_hunk = false;
        d.nav_series = Some(crate::popups::diff_and_merge::DiffFileSeries::WorkingTree {
            paths: vec![f1.clone(), f2.clone()],
            index: 0,
        });
    }

    // 1. Copy / SelectAll still honor read-only Left pane when active_pane_right == false.
    app.execute_action(&ctx, ActionId::SelectAll);
    app.execute_action(&ctx, ActionId::Copy);
    let clip = app
        .current_clipboard_payload()
        .expect("copied HEAD text into clipboard");
    assert!(
        clip.text.starts_with("HEAD_LINE\n"),
        "Copy with active_pane_right=false must copy from read-only Left pane, got {:?}",
        clip.text
    );

    // 2. Paste / DeleteLine / Undo / Redo route to sole editable Right pane despite active_pane_right=false.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.active_pane_right = false;
        d.right_view.carets = CaretSet::single(0);
    }
    app.sync_clipboard_push(ClipboardPayload::plain("PASTED_".into()));
    app.execute_action(&ctx, ActionId::Paste);
    assert!(
        app.diff_merge.diff_tabs[&did]
            .right_buf
            .text()
            .starts_with("PASTED_alpha\n"),
        "Paste after clicking read-only Left pane must paste into editable Right pane"
    );
    // Simulate clicking read-only Left pane again, then pressing Undo (and even switching to Unified!).
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.active_pane_right = false;
        d.unified_mode = true;
    }
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(
        app.diff_merge.diff_tabs[&did].right_buf.text(),
        "alpha\nbeta_work\ngamma\n",
        "Undo after clicking read-only Left pane and switching to Unified must undo Right edit"
    );

    // 3. Symmetry after Swap Sides (Left editable, Right read-only): clicking read-only Right
    //    must still route Undo/Paste to editable Left.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.unified_mode = false;
        d.swap_sides();
        d.active_pane_right = true; // clicked read-only Right (HEAD)
        d.left_view.carets = CaretSet::single(0);
    }
    app.execute_action(&ctx, ActionId::Paste);
    assert!(
        app.diff_merge.diff_tabs[&did]
            .left_buf
            .text()
            .starts_with("PASTED_alpha\n"),
        "after Swap Sides, Paste with read-only Right focused must paste into editable Left"
    );
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.active_pane_right = true;
    }
    app.execute_action(&ctx, ActionId::Undo);
    assert_eq!(
        app.diff_merge.diff_tabs[&did].left_buf.text(),
        "alpha\nbeta_work\ngamma\n"
    );

    // 4. Deferred SplitUiAction toolbar button (`Compare Next File`) requests immediate repaint.
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.swap_sides(); // back to HEAD | one.rs
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let f0 = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let mut texts = Vec::new();
    crate::test_support::collect_text_rects(&f0.shapes, &mut texts);
    let ratio_rect = texts
        .into_iter()
        .find(|(t, _)| t == "1/2")
        .map(|(_, r)| r)
        .expect("1/2 series counter");
    let next_btn_pos = egui::Pos2::new(ratio_rect.max.x + 14.0, ratio_rect.center().y);
    let out_step = send_click(&ctx, &mut app, next_btn_pos, 1280.0, 800.0);
    assert_eq!(
        out_step.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::ZERO,
        "deferred SplitUiAction::StepDiffSeries button click must request an immediate repaint"
    );
}

#[test]
fn unified_inline_edit_text_edit_fits_within_diff_row_under_app_theme() {
    for ui_font_sz in [11.0_f32, 14.0, 24.0] {
        for ed_font_sz in [11.0_f32, 13.0, 16.0, 24.0] {
            let ctx = make_ctx();
            let mut app = TextCragApp::new(None, None, None, true);
            app.cfg.theme = crag_core::ThemeKind::LimestoneLight;
            app.cfg.ui_font_size = ui_font_sz;
            app.cfg.font_size = ed_font_sz;
            let line_h = crate::theme::editor_line_height(&app.cfg);

            let did = app.open_diff_tab(DiffTabSpec {
                dedup_key: Some(format!("uni_inline_fit_{ui_font_sz}_{ed_font_sz}")),
                tab_title: "Unified Inline Fit".into(),
                tooltip: "Unified Inline Fit".into(),
                left: DiffPaneSpec {
                    label: "Left".into(),
                    text: "alpha\nbeta_old\ngamma\n",
                    editable: false,
                },
                right: DiffPaneSpec {
                    label: "Right".into(),
                    text: "alpha\npgy_UNIQUE_INLINE_TOKEN\ngamma\n",
                    editable: true,
                },
                target_right_path: None,
            });
            if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
                d.unified_mode = true;
                d.pending_scroll_to_first_hunk = false;
                d.editing_unified_line = Some((1, "pgy_UNIQUE_INLINE_TOKEN".into()));
            }
            app.panels.focus = FocusTarget::Editor;

            let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
            let out = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));

            let mut token_and_clip = None;
            fn find_token_and_clip(
                clip: Rect,
                shape: &egui::Shape,
                needle: &str,
                out: &mut Option<(Rect, Rect)>,
            ) {
                match shape {
                    egui::Shape::Text(ts) => {
                        if ts.galley.text().contains(needle) {
                            *out = Some((Rect::from_min_size(ts.pos, ts.galley.size()), clip));
                        }
                    }
                    egui::Shape::Vec(children) => {
                        for child in children {
                            find_token_and_clip(clip, child, needle, out);
                        }
                    }
                    _ => {}
                }
            }
            for cs in &out.shapes {
                find_token_and_clip(
                    cs.clip_rect,
                    &cs.shape,
                    "pgy_UNIQUE_INLINE_TOKEN",
                    &mut token_and_clip,
                );
            }
            let (token_r, token_clip) = token_and_clip.unwrap_or_else(|| {
                panic!("ui={ui_font_sz} ed={ed_font_sz}: expected inline edit text")
            });
            assert!(
                token_r.min.y >= token_clip.min.y - 0.1 && token_r.max.y <= token_clip.max.y + 0.1,
                "ui={ui_font_sz} ed={ed_font_sz}: inline unified TextEdit text was vertically clipped: token={token_r:?}, clip={token_clip:?}"
            );

            let mut edit_box = None;
            fn find_edit_box(shape: &egui::Shape, center: egui::Pos2, out: &mut Option<Rect>) {
                match shape {
                    egui::Shape::Rect(rs) => {
                        if rs.stroke.width > 0.0
                            && rs.rect.contains(center)
                            && rs.rect.width() > 200.0
                            && rs.rect.height() <= 80.0
                        {
                            *out = Some(rs.visual_bounding_rect());
                        }
                    }
                    egui::Shape::Vec(children) => {
                        for child in children {
                            find_edit_box(child, center, out);
                        }
                    }
                    _ => {}
                }
            }
            for cs in &out.shapes {
                find_edit_box(&cs.shape, token_r.center(), &mut edit_box);
            }
            let edit_r = edit_box.unwrap_or_else(|| {
                panic!("ui={ui_font_sz} ed={ed_font_sz}: expected inline TextEdit frame")
            });
            assert!(
                edit_r.height() <= line_h + 1.0,
                "ui={ui_font_sz} ed={ed_font_sz}: inline unified TextEdit height ({:.1}) exceeded diff row line_height ({:.1})",
                edit_r.height(),
                line_h
            );
        }
    }
}
