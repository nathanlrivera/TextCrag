use super::*;
use crag_core::ThemeKind;
use crag_vcs::BranchInfo;
use egui::{Event, Modifiers, PointerButton, RawInput};

fn test_pal() -> ThemePalette {
    ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0)
}

fn raw(mut events: Vec<Event>) -> RawInput {
    if !events.is_empty() {
        let modifiers = events
            .iter()
            .find_map(|ev| match ev {
                Event::Key { modifiers, .. } | Event::PointerButton { modifiers, .. } => {
                    Some(*modifiers)
                }
                _ => None,
            })
            .unwrap_or(Modifiers::NONE);
        events.insert(0, Event::ModifiersChanged(modifiers));
    }
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
        focused: true,
        events,
        ..Default::default()
    }
}

fn settle<R>(ctx: &egui::Context, mut f: impl FnMut(&egui::Context) -> R) -> (egui::FullOutput, R) {
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |c| {
        let _ = f(c);
    }));
    let mut res = None;
    let full = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |c| {
        res = Some(f(c));
    }));
    (full, res.unwrap())
}

fn key_ev(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn click_evs(pos: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn collect_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<(String, Rect)>) {
    fn visit(s: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match s {
            egui::Shape::Text(ts) => {
                out.push((
                    ts.galley.text().to_string(),
                    Rect::from_min_size(ts.pos, ts.galley.size()),
                ));
            }
            egui::Shape::Vec(v) => {
                for x in v {
                    visit(x, out);
                }
            }
            _ => {}
        }
    }
    for cs in shapes {
        visit(&cs.shape, out);
    }
}

fn find_text(full: &egui::FullOutput, needle: &str) -> Option<Pos2> {
    let mut list = Vec::new();
    collect_texts(&full.shapes, &mut list);
    list.into_iter()
        .find(|(t, _)| t.contains(needle))
        .map(|(_, r)| r.center())
}

fn find_exact_text(full: &egui::FullOutput, exact: &str) -> Option<Pos2> {
    let mut list = Vec::new();
    collect_texts(&full.shapes, &mut list);
    list.into_iter()
        .find(|(t, _)| t == exact)
        .map(|(_, r)| r.center())
}

#[test]
fn branches_popup_filter_create_submenu_and_remote_checkout() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let branches = vec![
        BranchInfo {
            name: "main".into(),
            is_remote: false,
            is_head: true,
            upstream: Some("origin/main".into()),
            ahead: 2,
            behind: 1,
        },
        BranchInfo {
            name: "feature/ui".into(),
            is_remote: false,
            is_head: false,
            upstream: None,
            ahead: 3,
            behind: 2,
        },
        BranchInfo {
            name: "origin/develop".into(),
            is_remote: true,
            is_head: false,
            upstream: None,
            ahead: 1,
            behind: 1,
        },
    ];

    let mut popup = BranchesPopup::default();
    let mut out = BranchesOutcome::default();
    // Closed resets flags
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(vec![]), |ctx| out = popup.show(ctx, &pal)),
    );
    assert!(popup.focus_input);

    popup.open = true;
    popup.branches = branches;
    let (full, _) = settle(&ctx, |ctx| popup.show(ctx, &pal));

    // Hover HEAD branch and non-HEAD branch
    let main_pos = find_text(&full, "main").expect("main branch");
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::PointerMoved(main_pos)]),
        |ctx| {
            out = popup.show(ctx, &pal);
        },
    ));

    // Click "+ New Branch...", then Cancel cancels creating_new without closing popup
    let new_btn = find_text(&full, "+ New Branch...").expect("new branch btn");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(new_btn)), |ctx| out = popup.show(ctx, &pal)),
    );
    assert!(popup.creating_new);
    assert!(popup.open);

    let full_new = crate::test_support::discard_textures(
        ctx.run_pass(raw(vec![]), |ctx| out = popup.show(ctx, &pal)),
    );
    let cancel_btn = find_exact_text(&full_new, "Cancel").expect("Cancel btn");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(cancel_btn)), |ctx| {
            out = popup.show(ctx, &pal);
        }));
    assert!(!popup.creating_new);
    assert!(popup.open);

    // Escape while creating_new returns to search without closing
    popup.creating_new = true;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape)]),
        |ctx| {
            out = popup.show(ctx, &pal);
        },
    ));
    assert!(!popup.creating_new);
    assert!(popup.open);

    // Create new branch via Enter key
    popup.creating_new = true;
    popup.new_branch_name = "  feat/new-branch  ".into();
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = popup.show(ctx, &pal);
        }));
    assert_eq!(out.create_and_checkout.as_deref(), Some("feat/new-branch"));
    assert!(!popup.open);

    // Local non-HEAD branch submenu: Checkout, Merge into Current, Delete
    for (action_lbl, expected_kind) in [("Checkout", 0), ("Merge into Current", 1), ("Delete", 2)] {
        popup.open = true;
        popup.creating_new = false;
        let f1 = crate::test_support::discard_textures(
            ctx.run_pass(raw(vec![]), |ctx| out = popup.show(ctx, &pal)),
        );
        let feat_pos = find_text(&f1, "feature/ui").expect("feature/ui row");
        let f2 =
            crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(feat_pos)), |ctx| {
                out = popup.show(ctx, &pal);
            }));
        let f3 = crate::test_support::discard_textures(
            ctx.run_pass(raw(vec![]), |ctx| out = popup.show(ctx, &pal)),
        );
        let act_pos = find_exact_text(&f3, action_lbl)
            .or_else(|| find_exact_text(&f2, action_lbl))
            .expect(action_lbl);
        let _ = crate::test_support::discard_textures(
            ctx.run_pass(raw(click_evs(act_pos)), |ctx| out = popup.show(ctx, &pal)),
        );
        match expected_kind {
            0 => {
                assert_eq!(out.checkout.as_deref(), Some("feature/ui"));
                assert!(!popup.open);
            }
            1 => {
                assert_eq!(out.merge_into_current.as_deref(), Some("feature/ui"));
                assert!(!popup.open);
            }
            _ => {
                assert_eq!(out.delete_branch.as_deref(), Some("feature/ui"));
            }
        }
    }

    // Hover and click remote branch
    popup.open = true;
    let fr = crate::test_support::discard_textures(
        ctx.run_pass(raw(vec![]), |ctx| out = popup.show(ctx, &pal)),
    );
    let rem_pos = find_text(&fr, "origin/develop").expect("remote branch");
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::PointerMoved(rem_pos)]),
        |ctx| {
            out = popup.show(ctx, &pal);
        },
    ));
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(rem_pos)), |ctx| out = popup.show(ctx, &pal)),
    );
    assert_eq!(out.checkout.as_deref(), Some("origin/develop"));
    assert!(!popup.open);

    // Escape closes popup
    popup.open = true;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape)]),
        |ctx| {
            out = popup.show(ctx, &pal);
        },
    ));
    assert!(!popup.open);
}

#[test]
fn push_dialog_empty_nonempty_push_cancel_and_escape() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut dlg = PushDialog::default();

    // Closed returns None
    let mut pushed = None;
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(vec![]), |ctx| pushed = dlg.show(ctx, &pal)),
    );
    assert!(pushed.is_none());

    // Empty outgoing commits + Cancel
    dlg.open = true;
    dlg.branch = "main".into();
    let (f_empty, _) = settle(&ctx, |ctx| dlg.show(ctx, &pal));
    assert!(find_text(&f_empty, "No outgoing commits").is_some());
    let cancel_pos = find_exact_text(&f_empty, "Cancel").expect("Cancel button");
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(cancel_pos)), |ctx| {
            pushed = dlg.show(ctx, &pal);
        }));
    assert!(pushed.is_none());
    assert!(!dlg.open);

    // Non-empty outgoing commits + hover + Push
    dlg.open = true;
    dlg.outgoing = vec![CommitGraphRow {
        oid: "1234567890abcdef".into(),
        short_oid: "1234567".into(),
        summary: "Add feature".into(),
        message: "Add feature\n".into(),
        author: "Alice".into(),
        email: "alice@example.com".into(),
        timestamp: 1_700_000_000,
        parents: vec![],
        lane: 0,
        color_idx: 0,
        max_lanes: 1,
        edges: vec![],
        refs: vec![],
    }];
    let (f_list, _) = settle(&ctx, |ctx| dlg.show(ctx, &pal));
    let row_pos = find_text(&f_list, "Add feature").expect("commit row");
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::PointerMoved(row_pos)]),
        |ctx| {
            pushed = dlg.show(ctx, &pal);
        },
    ));
    let push_pos = find_exact_text(&f_list, "Push").expect("Push button");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(push_pos)), |ctx| pushed = dlg.show(ctx, &pal)),
    );
    assert_eq!(pushed, Some(PushOptions::default()));
    assert!(!dlg.open);

    // Escape closes
    dlg.open = true;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape)]),
        |ctx| {
            pushed = dlg.show(ctx, &pal);
        },
    ));
    assert!(pushed.is_none());
    assert!(!dlg.open);
}

#[test]
fn update_project_dialog_merge_rebase_ok_cancel_and_escape() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut dlg = UpdateProjectDialog::default();

    // Closed
    let mut res = None;
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(vec![]), |ctx| res = dlg.show(ctx, &pal)),
    );
    assert!(res.is_none());

    // Open, switch radio to Rebase, click OK
    dlg.open = true;
    dlg.rebase = false;
    let (f1, _) = settle(&ctx, |ctx| dlg.show(ctx, &pal));
    let rebase_pos = find_text(&f1, "Rebase current branch").expect("Rebase radio");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(rebase_pos)), |ctx| res = dlg.show(ctx, &pal)),
    );
    assert!(dlg.rebase);

    let ok_pos = find_exact_text(&f1, "OK").expect("OK button");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(ok_pos)), |ctx| res = dlg.show(ctx, &pal)),
    );
    assert_eq!(res, Some(true));
    assert!(!dlg.open);

    // Reopen, switch back to Merge, click Cancel
    dlg.open = true;
    let (f2, _) = settle(&ctx, |ctx| dlg.show(ctx, &pal));
    let merge_pos = find_text(&f2, "Merge incoming changes").expect("Merge radio");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(merge_pos)), |ctx| res = dlg.show(ctx, &pal)),
    );
    assert!(!dlg.rebase);

    let cancel_pos = find_exact_text(&f2, "Cancel").expect("Cancel button");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(cancel_pos)), |ctx| res = dlg.show(ctx, &pal)),
    );
    assert!(res.is_none());
    assert!(!dlg.open);

    // Escape closes
    dlg.open = true;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape)]),
        |ctx| {
            res = dlg.show(ctx, &pal);
        },
    ));
    assert!(res.is_none());
    assert!(!dlg.open);
}

#[test]
fn stash_dialog_create_and_unstash_modes() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut dlg = StashDialog::default();
    let mut out = StashOutcome::default();

    // Closed
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(vec![]), |ctx| out = dlg.show(ctx, &pal)),
    );
    assert!(out.save_stash.is_none());

    // Create mode with empty message -> defaults to "TextCrag WIP"
    dlg.open = true;
    dlg.unstash_mode = false;
    dlg.message = "   ".into();
    let (f_create, _) = settle(&ctx, |ctx| dlg.show(ctx, &pal));
    let create_btn = find_exact_text(&f_create, "Create Stash").expect("Create Stash");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(create_btn)), |ctx| out = dlg.show(ctx, &pal)),
    );
    assert_eq!(out.save_stash.as_deref(), Some("TextCrag WIP"));
    assert!(!dlg.open);

    // Create mode with custom message + Enter
    dlg.open = true;
    dlg.message = "my wip stash".into();
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = dlg.show(ctx, &pal);
        }));
    assert_eq!(out.save_stash.as_deref(), Some("my wip stash"));
    assert!(!dlg.open);

    // Create mode Cancel
    dlg.open = true;
    let (f_c2, _) = settle(&ctx, |ctx| dlg.show(ctx, &pal));
    let cancel_btn = find_exact_text(&f_c2, "Cancel").expect("Cancel");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(cancel_btn)), |ctx| out = dlg.show(ctx, &pal)),
    );
    assert!(out.save_stash.is_none());
    assert!(!dlg.open);

    // Unstash mode empty
    dlg.open = true;
    dlg.unstash_mode = true;
    dlg.entries.clear();
    let (f_empty, _) = settle(&ctx, |ctx| dlg.show(ctx, &pal));
    assert!(find_text(&f_empty, "No stashes found.").is_some());
    let close_btn = find_exact_text(&f_empty, "Close").expect("Close");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(close_btn)), |ctx| out = dlg.show(ctx, &pal)),
    );
    assert!(!dlg.open);

    // Unstash mode with entries: clamp selected, hover & click row, Drop, Pop Stash, Escape
    dlg.open = true;
    dlg.unstash_mode = true;
    dlg.selected = 99;
    dlg.entries = vec![
        StashEntry {
            index: 0,
            message: "WIP first".into(),
            oid: "aaa".into(),
        },
        StashEntry {
            index: 1,
            message: "WIP second".into(),
            oid: "bbb".into(),
        },
    ];
    let (f_u, _) = settle(&ctx, |ctx| dlg.show(ctx, &pal));
    assert_eq!(dlg.selected, 1);

    let first_pos = find_text(&f_u, "WIP first").expect("first stash");
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![Event::PointerMoved(first_pos)]),
        |ctx| {
            out = dlg.show(ctx, &pal);
        },
    ));
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(first_pos)), |ctx| out = dlg.show(ctx, &pal)),
    );
    assert_eq!(dlg.selected, 0);

    let drop_btn = find_exact_text(&f_u, "Drop").expect("Drop");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(drop_btn)), |ctx| out = dlg.show(ctx, &pal)),
    );
    assert_eq!(out.drop_stash, Some(0));
    assert!(dlg.open);

    let pop_btn = find_exact_text(&f_u, "Pop Stash").expect("Pop Stash");
    let _ = crate::test_support::discard_textures(
        ctx.run_pass(raw(click_evs(pop_btn)), |ctx| out = dlg.show(ctx, &pal)),
    );
    assert_eq!(out.pop_stash, Some(0));
    assert!(!dlg.open);

    // Escape closes
    dlg.open = true;
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape)]),
        |ctx| {
            out = dlg.show(ctx, &pal);
        },
    ));
    assert!(!dlg.open);
}

#[test]
fn branches_popup_keyboard_navigation_and_enter_checkout() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut bp = BranchesPopup::default();
    bp.open = true;
    bp.branches = vec![
        BranchInfo {
            name: "main".into(),
            is_head: true,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        BranchInfo {
            name: "feature/keyboard".into(),
            is_head: false,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        BranchInfo {
            name: "origin/release".into(),
            is_head: false,
            is_remote: true,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
    ];

    let _ = settle(&ctx, |ctx| bp.show(ctx, &pal));
    assert_eq!(bp.selected_idx, 0);

    // ArrowDown moves to "feature/keyboard", Enter emits checkout and closes
    let mut out = BranchesOutcome::default();
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::ArrowDown)]),
        |ctx| {
            out = bp.show(ctx, &pal);
        },
    ));
    assert_eq!(bp.selected_idx, 1);
    assert!(out.checkout.is_none());

    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = bp.show(ctx, &pal);
        }));
    assert_eq!(out.checkout.as_deref(), Some("feature/keyboard"));
    assert!(!bp.open);
}

#[test]
fn branches_popup_uses_full_row_width_without_spurious_clipping() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let ultra_long =
        "feature/extremely-long-branch-name-that-genuinely-exceeds-the-git-branches-popup-width";
    let mut bp = BranchesPopup::default();
    bp.open = true;
    bp.branches = vec![
        BranchInfo {
            name: "main".into(),
            is_head: true,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        BranchInfo {
            name: "alternate".into(),
            is_head: false,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        BranchInfo {
            name: "feature/coverage-alpha".into(),
            is_head: false,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        BranchInfo {
            name: "feature/coverage-beta".into(),
            is_head: false,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        BranchInfo {
            name: ultra_long.into(),
            is_head: false,
            is_remote: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
    ];

    let (full, _) = settle(&ctx, |ctx| bp.show(ctx, &pal));

    // Verify all visible branch text shapes and their clip rects!
    let mut visible_texts: Vec<(String, Rect, Rect)> = Vec::new();
    for cs in &full.shapes {
        fn visit_clipped(s: &egui::Shape, clip: Rect, out: &mut Vec<(String, Rect, Rect)>) {
            match s {
                egui::Shape::Text(ts) => {
                    // Ignore the invisible transparent menu_button label
                    if ts.override_text_color != Some(Color32::TRANSPARENT) {
                        out.push((
                            ts.galley.text().to_string(),
                            Rect::from_min_size(ts.pos, ts.galley.size()),
                            clip,
                        ));
                    }
                }
                egui::Shape::Vec(v) => {
                    for x in v {
                        visit_clipped(x, clip, out);
                    }
                }
                _ => {}
            }
        }
        visit_clipped(&cs.shape, cs.clip_rect, &mut visible_texts);
    }

    for expected in [
        "main",
        "alternate",
        "feature/coverage-alpha",
        "feature/coverage-beta",
    ] {
        let entry = visible_texts
            .iter()
            .find(|(t, _, _)| t == expected)
            .unwrap_or_else(|| {
                panic!(
                    "expected full unclipped branch name '{expected}', painted: {:?}",
                    visible_texts.iter().map(|(t, _, _)| t).collect::<Vec<_>>()
                )
            });
        assert!(
            entry.2.max.x >= entry.1.max.x - 1.0,
            "branch '{expected}' clip rect {:?} must not clip its text rect {:?}",
            entry.2,
            entry.1
        );
    }

    assert!(
        visible_texts
            .iter()
            .any(|(t, _, _)| t.starts_with("feature/extremely-long") && t.ends_with('…')),
        "ultra-long branch name must truncate cleanly with ellipsis, painted: {:?}",
        visible_texts.iter().map(|(t, _, _)| t).collect::<Vec<_>>()
    );
}

#[test]
fn branch_tree_model_filtering_and_git_dialog_titles_omit_hardcoded_shortcuts() {
    let branches = vec![
        BranchInfo {
            name: "main".into(),
            is_remote: false,
            is_head: true,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        BranchInfo {
            name: "feat/search".into(),
            is_remote: false,
            is_head: false,
            upstream: None,
            ahead: 1,
            behind: 0,
        },
        BranchInfo {
            name: "origin/feat/search".into(),
            is_remote: true,
            is_head: false,
            upstream: None,
            ahead: 0,
            behind: 2,
        },
    ];

    let all = BranchTreeModel::filter(&branches, "");
    assert_eq!(all.local_indices, vec![0, 1]);
    assert_eq!(all.remote_indices, vec![2]);
    assert_eq!(all.visible_len(), 3);
    assert_eq!(all.resolve_enter_checkout(&branches, 0), None); // HEAD cannot checkout
    assert_eq!(
        all.resolve_enter_checkout(&branches, 1).as_deref(),
        Some("feat/search")
    );
    assert_eq!(
        all.resolve_enter_checkout(&branches, 2).as_deref(),
        Some("origin/feat/search")
    );
    assert_eq!(all.clamp_selection(99), 2);
    assert_eq!(all.move_down(1), 2);
    assert_eq!(BranchTreeModel::move_up(2), 1);

    let filtered = BranchTreeModel::filter(&branches, "search");
    assert_eq!(filtered.local_indices, vec![1]);
    assert_eq!(filtered.remote_indices, vec![2]);
    assert_eq!(filtered.visible_len(), 2);

    // Push & Pull dialog window titles must not hardcode stale platform/preset shortcut hints
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut push = PushDialog {
        open: true,
        branch: "main".into(),
        outgoing: Vec::new(),
        ..PushDialog::default()
    };
    let (f_push, _) = settle(&ctx, |c| push.show(c, &pal));
    assert!(find_text(&f_push, "Push Commits").is_some());
    assert!(
        find_text(&f_push, "Ctrl+Shift+K").is_none(),
        "PushDialog must not hardcode Ctrl+Shift+K"
    );

    let mut pull = UpdateProjectDialog {
        open: true,
        rebase: false,
    };
    let (f_pull, _) = settle(&ctx, |c| pull.show(c, &pal));
    assert!(find_exact_text(&f_pull, "Pull").is_some());
    assert!(
        find_text(&f_pull, "Ctrl+T").is_none(),
        "UpdateProjectDialog must not hardcode Ctrl+T"
    );
}

#[test]
fn branches_popup_open_submenu_guards_escape_arrows_enter_and_uses_contrast_fg() {
    let ctx = crate::theme::test_egui_ctx();
    let light_pal = ThemePalette::for_theme(ThemeKind::LimestoneLight, 15.0);
    let mut popup = BranchesPopup::default();
    popup.open = true;
    popup.branches = vec![
        BranchInfo {
            name: "main".into(),
            is_remote: false,
            is_head: true,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        BranchInfo {
            name: "feature/one".into(),
            is_remote: false,
            is_head: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        BranchInfo {
            name: "feature/two".into(),
            is_remote: false,
            is_head: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
    ];
    popup.selected_idx = 1;

    let (f_open, _) = settle(&ctx, |ctx| popup.show(ctx, &light_pal));
    // Verify highlighted branch row in LimestoneLight paints dark icon strokes, not Color32::WHITE
    let feat_pos = find_text(&f_open, "feature/one").expect("feature/one row");
    let row_icon_colors = |shapes: &[egui::epaint::ClippedShape]| -> Vec<Color32> {
        let mut out = Vec::new();
        fn walk(shape: &egui::Shape, feat_pos: Pos2, out: &mut Vec<Color32>) {
            match shape {
                egui::Shape::LineSegment { points, stroke } => {
                    if points[0].x < feat_pos.x
                        && (points[0].y - feat_pos.y).abs() < 12.0
                        && (points[1].y - feat_pos.y).abs() < 12.0
                    {
                        out.push(stroke.color);
                    }
                }
                egui::Shape::Circle(c) => {
                    if c.center.x < feat_pos.x && (c.center.y - feat_pos.y).abs() < 12.0 {
                        out.push(c.stroke.color);
                    }
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        walk(s, feat_pos, out);
                    }
                }
                _ => {}
            }
        }
        for cs in shapes {
            walk(&cs.shape, feat_pos, &mut out);
        }
        out
    };
    let icon_cols = row_icon_colors(&f_open.shapes);
    assert!(
        !icon_cols.is_empty(),
        "expected vector branch icon strokes on highlighted row"
    );
    assert!(
        icon_cols.iter().all(|&c| c != Color32::WHITE),
        "Highlighted branch row in LimestoneLight must not paint Color32::WHITE icon strokes: {icon_cols:?}"
    );
    assert!(
        icon_cols.contains(&ThemePalette::contrast_fg_on(light_pal.tree_sel_focused)),
        "Highlighted branch row icon must use contrast_fg_on(tree_sel_focused): {icon_cols:?}"
    );

    // Click feature/one row to open its branch action submenu
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(feat_pos)), |ctx| {
        let _ = popup.show(ctx, &light_pal);
    }));
    let f_sub = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = popup.show(ctx, &light_pal);
    }));
    assert!(
        find_exact_text(&f_sub, "Checkout").is_some(),
        "Branch submenu should be open"
    );

    // Enter (before ArrowDown focuses a submenu entry) and ArrowDown while submenu is open must
    // NOT move selection or check out a branch behind it.
    let mut out = BranchesOutcome::default();
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Enter)]), |ctx| {
            out = popup.show(ctx, &light_pal);
        }));
    assert!(
        out.checkout.is_none(),
        "Enter must not check out a branch behind an open submenu"
    );
    assert!(popup.open);
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::ArrowDown)]),
        |ctx| {
            out = popup.show(ctx, &light_pal);
        },
    ));
    assert_eq!(
        popup.selected_idx, 1,
        "ArrowDown must not move selection while branch submenu is open"
    );

    // First Escape closes only the submenu, NOT BranchesPopup
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape)]),
        |ctx| {
            out = popup.show(ctx, &light_pal);
        },
    ));
    assert!(
        popup.open,
        "Escape while branch submenu is open must close only the submenu"
    );
    let f_after_esc = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = popup.show(ctx, &light_pal);
    }));
    assert!(
        find_exact_text(&f_after_esc, "Checkout").is_none(),
        "Submenu should be closed after first Escape"
    );

    // Second Escape now closes BranchesPopup
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![key_ev(Key::Escape)]),
        |ctx| {
            out = popup.show(ctx, &light_pal);
        },
    ));
    assert!(!popup.open, "Second Escape must close BranchesPopup");
}

#[test]
fn branches_popup_outside_click_closes_only_open_submenu_first() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut popup = BranchesPopup::default();
    popup.open = true;
    popup.branches = vec![
        BranchInfo {
            name: "main".into(),
            is_remote: false,
            is_head: true,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        BranchInfo {
            name: "feature/submenu-dismiss".into(),
            is_remote: false,
            is_head: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
    ];

    let (f_open, _) = settle(&ctx, |ctx| popup.show(ctx, &pal));
    let feat_pos = find_text(&f_open, "feature/submenu-dismiss").expect("feature row");

    // Open branch row submenu
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(feat_pos)), |ctx| {
        let _ = popup.show(ctx, &pal);
    }));
    let f_sub = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = popup.show(ctx, &pal);
    }));
    assert!(
        find_exact_text(&f_sub, "Checkout").is_some(),
        "Branch submenu should be visible before outside click"
    );

    // Click 1 outside (real 2-frame press -> release, matching AppKit/winit pointer frames where
    // `i.pointer.any_pressed() && i.pointer.primary_down()` is true on mouse-down) closes ONLY
    // the branch submenu while keeping BranchesPopup open.
    let outside = Pos2::new(12.0, 12.0);
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![
            Event::PointerMoved(outside),
            Event::PointerButton {
                pos: outside,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ]),
        |ctx| {
            let _ = popup.show(ctx, &pal);
        },
    ));
    assert!(
        popup.open,
        "First outside press with an open branch submenu must keep BranchesPopup open"
    );
    let f_after_first = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![
            Event::PointerMoved(outside),
            Event::PointerButton {
                pos: outside,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ]),
        |ctx| {
            let _ = popup.show(ctx, &pal);
        },
    ));
    assert!(
        popup.open,
        "Completing the first outside click must still keep BranchesPopup open"
    );
    assert!(
        !egui::Popup::is_any_open(&ctx),
        "Submenu popup state must be closed after first outside click"
    );
    let f_after_settle = crate::test_support::discard_textures(ctx.run_pass(raw(vec![]), |ctx| {
        let _ = popup.show(ctx, &pal);
    }));
    assert!(
        find_exact_text(&f_after_settle, "Checkout").is_none(),
        "Submenu must be closed after first outside click"
    );
    let _ = f_after_first;

    // Click 2 outside now dismisses BranchesPopup
    let _ = crate::test_support::discard_textures(ctx.run_pass(
        raw(vec![
            Event::PointerMoved(outside),
            Event::PointerButton {
                pos: outside,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ]),
        |ctx| {
            let _ = popup.show(ctx, &pal);
        },
    ));
    assert!(
        !popup.open,
        "Second outside click (with no submenu open) must dismiss BranchesPopup"
    );
}

#[test]
fn push_dialog_options_publish_target_and_force_reset_on_close() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let pub_dest = PushDestination {
        remote: "origin".into(),
        remote_ref: "refs/heads/feat/new".into(),
        push_urls: vec![b"/virtual/origin.git".to_vec()],
    };

    // 1. Untracked branch with publish_destination: auto-checked `set_upstream`, shows origin/<branch>,
    //    no remote selector dropdown, unchecking disables Push and shows hint.
    let mut dlg = PushDialog {
        open: true,
        branch: "feat/new".into(),
        head_oid: Some("1234567890abcdef".into()),
        destination: None,
        publish_destination: Some(pub_dest.clone()),
        has_upstream: false,
        set_upstream: true,
        preview_gen: 1,
        ..PushDialog::default()
    };
    let (f_pub, _) = settle(&ctx, |c| dlg.show(c, &pal));
    assert!(find_text(&f_pub, "→ origin/feat/new").is_some());
    assert!(find_text(&f_pub, "Set upstream (-u)").is_some());
    assert!(find_text(&f_pub, "Push tags").is_some());
    assert!(find_text(&f_pub, "Force (--force-with-lease)").is_some());
    assert!(find_text(&f_pub, "Remote:").is_none());
    assert!(dlg.can_confirm());

    // Unchecking `Set upstream (-u)` disables Push and shows the publish hint.
    let u_pos = find_exact_text(&f_pub, "Set upstream (-u)").expect("Set upstream checkbox");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(u_pos)), |c| {
        let _ = dlg.show(c, &pal);
    }));
    assert!(!dlg.set_upstream);
    assert!(!dlg.can_confirm());
    let (f_disabled, _) = settle(&ctx, |c| dlg.show(c, &pal));
    assert!(find_text(&f_disabled, "check 'Set upstream (-u)'").is_some());

    // Re-check all three options and confirm Push -> returns all flags true and resets force_with_lease.
    for lbl in [
        "Set upstream (-u)",
        "Push tags",
        "Force (--force-with-lease)",
    ] {
        let (frame, _) = settle(&ctx, |c| dlg.show(c, &pal));
        let pos = find_exact_text(&frame, lbl).expect(lbl);
        let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(pos)), |c| {
            let _ = dlg.show(c, &pal);
        }));
    }
    assert!(dlg.set_upstream && dlg.push_tags && dlg.force_with_lease);
    assert!(dlg.can_confirm());

    let (f_ready, _) = settle(&ctx, |c| dlg.show(c, &pal));
    let push_pos = find_exact_text(&f_ready, "Push").expect("Push button");
    let mut confirmed = None;
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(push_pos)), |c| {
        confirmed = dlg.show(c, &pal);
    }));
    assert_eq!(
        confirmed,
        Some(PushOptions {
            set_upstream: true,
            push_tags: true,
            force_with_lease: true,
        })
    );
    assert!(!dlg.open);
    assert!(
        !dlg.force_with_lease,
        "Force (--force-with-lease) must reset after confirming Push"
    );

    // 2. Tracked branch leaves `set_upstream` unchecked; Cancel resets `force_with_lease`.
    dlg.open = true;
    dlg.destination = Some(pub_dest);
    dlg.publish_destination = None;
    dlg.has_upstream = true;
    dlg.set_upstream = false;
    dlg.force_with_lease = true;
    let (f_cancel, _) = settle(&ctx, |c| dlg.show(c, &pal));
    let cancel_pos = find_exact_text(&f_cancel, "Cancel").expect("Cancel button");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(cancel_pos)), |c| {
        confirmed = dlg.show(c, &pal);
    }));
    assert!(confirmed.is_none());
    assert!(!dlg.open);
    assert!(
        !dlg.force_with_lease,
        "Force (--force-with-lease) must reset on Cancel"
    );

    // 3. Escape resets `force_with_lease`.
    dlg.open = true;
    dlg.force_with_lease = true;
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Escape)]), |c| {
            confirmed = dlg.show(c, &pal);
        }));
    assert!(confirmed.is_none());
    assert!(!dlg.open);
    assert!(
        !dlg.force_with_lease,
        "Force (--force-with-lease) must reset on Escape"
    );

    // 4. Programmatic close() resets `force_with_lease`.
    dlg.open = true;
    dlg.force_with_lease = true;
    dlg.close();
    assert!(!dlg.open);
    assert!(!dlg.force_with_lease);
}

#[test]
fn git_error_dialog_displays_multiline_output_copies_and_dismisses() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = test_pal();
    let mut dlg = GitErrorDialog::default();
    let raw_err = "To https://example.com/repo.git\r\n ! [rejected] main -> main (non-fast-forward)\r\nhint: Updates were rejected.\n\n";
    let expected = "To https://example.com/repo.git\n ! [rejected] main -> main (non-fast-forward)\nhint: Updates were rejected.";
    dlg.show_error("Push", raw_err);
    assert!(dlg.open);
    assert_eq!(dlg.details, expected);

    let (f_err, _) = settle(&ctx, |c| dlg.show(c, &pal));
    assert!(find_text(&f_err, "Git Error").is_some());
    assert!(find_text(&f_err, "Git Push failed").is_some());
    assert!(find_text(&f_err, "non-fast-forward").is_some());
    assert!(find_text(&f_err, "Updates were rejected").is_some());

    // Copy Error returns full multi-line text without closing the modal.
    let copy_pos = find_exact_text(&f_err, "Copy Error").expect("Copy Error button");
    let mut out = GitErrorOutcome::default();
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(copy_pos)), |c| {
        out = dlg.show(c, &pal);
    }));
    assert_eq!(out.copy_text.as_deref(), Some(expected));
    assert!(!out.dismissed);
    assert!(dlg.open);

    // Close button dismisses and clears stored text.
    let close_pos = find_exact_text(&f_err, "Close").expect("Close button");
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(close_pos)), |c| {
        out = dlg.show(c, &pal);
    }));
    assert!(out.dismissed);
    assert!(!dlg.open);
    assert!(dlg.operation.is_empty());
    assert!(dlg.details.is_empty());

    // Escape dismisses and clears.
    dlg.show_error("Fetch", "fatal: could not read from remote");
    let _ = settle(&ctx, |c| dlg.show(c, &pal));
    let _ =
        crate::test_support::discard_textures(ctx.run_pass(raw(vec![key_ev(Key::Escape)]), |c| {
            out = dlg.show(c, &pal);
        }));
    assert!(out.dismissed);
    assert!(!dlg.open);
    assert!(dlg.details.is_empty());

    // Header `×` button dismisses and clears.
    dlg.show_error("Pull", "CONFLICT (content): Merge conflict in a.txt");
    let _ = settle(&ctx, |c| dlg.show(c, &pal));
    let win_rect = ctx
        .memory(|m| m.area_rect(egui::Id::unique("git_error_dialog")))
        .expect("git_error_dialog rect");
    let btn_sz = (pal.m.header_h - 8.0).clamp(18.0, 26.0);
    let close_x = Pos2::new(
        win_rect.max.x - 10.0 - btn_sz * 0.5,
        win_rect.min.y + pal.m.header_h * 0.5,
    );
    let _ = crate::test_support::discard_textures(ctx.run_pass(raw(click_evs(close_x)), |c| {
        out = dlg.show(c, &pal);
    }));
    assert!(out.dismissed);
    assert!(!dlg.open);
    assert!(dlg.operation.is_empty());
    assert!(dlg.details.is_empty());
}

#[test]
fn push_and_unstash_dialogs_never_clip_footer_buttons_at_large_fonts_or_short_viewports() {
    use crate::test_support::{discard_textures, raw_input_sized};
    use crate::theme::{apply_app_theme, test_egui_ctx};

    fn assert_controls_unclipped(
        label: &str,
        out: &egui::FullOutput,
        expected_labels: &[&str],
        require_button_frame: &[&str],
    ) {
        fn find_text_and_clip(
            clip: Rect,
            shape: &egui::Shape,
            needle: &str,
            res: &mut Option<(Rect, Rect)>,
        ) {
            match shape {
                egui::Shape::Text(ts) => {
                    if ts.galley.text() == needle {
                        *res = Some((Rect::from_min_size(ts.pos, ts.galley.size()), clip));
                    }
                }
                egui::Shape::Vec(children) => {
                    for c in children {
                        find_text_and_clip(clip, c, needle, res);
                    }
                }
                _ => {}
            }
        }
        fn check_frame(
            label: &str,
            needle: &str,
            center: Pos2,
            clip: Rect,
            shape: &egui::Shape,
            found: &mut bool,
        ) {
            match shape {
                egui::Shape::Rect(rs) => {
                    if rs.stroke.width > 0.0
                        && rs.rect.contains(center)
                        && rs.rect.height() >= 20.0
                        && rs.rect.height() <= 80.0
                    {
                        *found = true;
                        let vbr = rs.visual_bounding_rect();
                        assert!(
                            vbr.min.y >= clip.min.y - 0.1 && vbr.max.y <= clip.max.y + 0.1,
                            "{label}: button frame for {needle:?} clipped vertically: vbr={vbr:?}, clip={clip:?}"
                        );
                    }
                }
                egui::Shape::Vec(children) => {
                    for c in children {
                        check_frame(label, needle, center, clip, c, found);
                    }
                }
                _ => {}
            }
        }

        for &needle in expected_labels {
            let mut found_txt = None;
            for cs in &out.shapes {
                find_text_and_clip(cs.clip_rect, &cs.shape, needle, &mut found_txt);
            }
            let (r, clip) =
                found_txt.unwrap_or_else(|| panic!("{label}: expected control text {needle:?}"));
            assert!(
                r.min.y >= clip.min.y - 0.25 && r.max.y <= clip.max.y + 0.25,
                "{label}: control text {needle:?} clipped vertically: r={r:?}, clip={clip:?}"
            );
            if require_button_frame.contains(&needle) {
                let mut found_frame = false;
                for cs in &out.shapes {
                    check_frame(
                        label,
                        needle,
                        r.center(),
                        cs.clip_rect,
                        &cs.shape,
                        &mut found_frame,
                    );
                }
                assert!(
                    found_frame,
                    "{label}: expected bordered button rect around {needle:?}"
                );
            }
        }
    }

    for (vw, vh) in [(1280.0_f32, 800.0_f32), (960.0, 540.0)] {
        for font_sz in [11.0_f32, 14.0, 18.0, 24.0] {
            let cfg = crag_core::AppConfig {
                theme: ThemeKind::LimestoneLight,
                ui_font_size: font_sz,
                ..crag_core::AppConfig::default()
            };

            // 1. PushDialog (with publish hint + checkboxes + Push/Cancel footer)
            let ctx = test_egui_ctx();
            let pal = apply_app_theme(&ctx, &cfg, None);
            let mut push = PushDialog {
                open: true,
                branch: "main".into(),
                head_oid: Some("1234567".into()),
                publish_destination: Some(PushDestination {
                    remote: "origin".into(),
                    remote_ref: "refs/heads/main".into(),
                    push_urls: Vec::new(),
                }),
                preview_gen: 1,
                ..PushDialog::default()
            };
            let _ = discard_textures(ctx.run_pass(raw_input_sized(vw, vh, vec![]), |c| {
                let _ = push.show(c, &pal);
            }));
            let out = discard_textures(ctx.run_pass(raw_input_sized(vw, vh, vec![]), |c| {
                let _ = push.show(c, &pal);
            }));
            assert_controls_unclipped(
                &format!("push {vw}x{vh} f={font_sz}"),
                &out,
                &[
                    "Set upstream (-u)",
                    "Push tags",
                    "Force (--force-with-lease)",
                    "Push",
                    "Cancel",
                ],
                &["Push", "Cancel"],
            );

            // 2. StashDialog in unstash_mode with entries + Pop Stash / Drop / Close footer
            let ctx = test_egui_ctx();
            let pal = apply_app_theme(&ctx, &cfg, None);
            let mut stash = StashDialog {
                open: true,
                unstash_mode: true,
                entries: vec![StashEntry {
                    index: 0,
                    oid: "1234567".into(),
                    message: "WIP on main".into(),
                }],
                ..StashDialog::default()
            };
            let _ = discard_textures(ctx.run_pass(raw_input_sized(vw, vh, vec![]), |c| {
                let _ = stash.show(c, &pal);
            }));
            let out = discard_textures(ctx.run_pass(raw_input_sized(vw, vh, vec![]), |c| {
                let _ = stash.show(c, &pal);
            }));
            assert_controls_unclipped(
                &format!("unstash {vw}x{vh} f={font_sz}"),
                &out,
                &["Pop Stash", "Drop", "Close"],
                &["Pop Stash", "Drop", "Close"],
            );
        }
    }
}
