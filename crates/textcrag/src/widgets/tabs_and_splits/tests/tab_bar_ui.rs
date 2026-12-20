use super::*;
use crag_core::ThemeKind;
use egui::{Event, Modifiers, PointerButton, RawInput, Vec2};

#[test]
fn show_tab_bar_interactions_and_context_menu() {
    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0));
    let mut vfs = WorkspaceVfs::default();
    let b1 = vfs.new_untitled("main.rs", "fn main() {}");
    let b2 = vfs.new_untitled("lib.rs", "pub fn lib() {}");
    if let Some(buf) = vfs.get_mut(b1) {
        buf.path = Some(PathBuf::from("src/main.rs"));
        buf.version += 1; // dirty
    }
    let mut diffs = HashMap::new();
    let d1 = DiffTabId(10);
    let d2 = DiffTabId(11);
    diffs.insert(d1, make_diff("Diff: main.rs", true));
    diffs.insert(d2, make_diff("", false)); // exercises empty title -> "Diff" fallback
    let mut merges = HashMap::new();
    let m1 = MergeTabId(20);
    merges.insert(
        m1,
        MergeTabState::new(
            "src/conflict.rs".into(),
            crag_vcs::ThreeWayDocument::from_three_blobs("a\n", "b\n", "c\n"),
            None,
        ),
    );

    let mut vcs = HashMap::new();
    vcs.insert(PathBuf::from("src/main.rs"), FileVcsStatus::Modified);

    let mut group = TabGroup::new(1);
    group.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);
    group.open_or_focus(b2, 2, 10, &vfs, &diffs, &merges);
    group.open_or_focus_diff(d1, 3, 10, &vfs, &diffs, &merges);
    group.open_or_focus_diff(d2, 4, 10, &vfs, &diffs, &merges);
    group.open_or_focus_merge(m1, 5, 10, &vfs, &diffs, &merges);
    // Add stale buffer & diff ids to exercise `let Some(...) else { continue };`
    group.tabs.push(EditorTab {
        kind: TabKind::Buffer(BufferId(99999)),
        last_used_tick: 6,
        view: EditorViewState::default(),
    });
    group.tabs.push(EditorTab {
        kind: TabKind::Diff(DiffTabId(99999)),
        last_used_tick: 7,
        view: EditorViewState::default(),
    });
    group.active_index = 0;

    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);

    // Empty group returns early; active/inactive group states render cleanly
    let empty_group = TabGroup::new(99);
    for is_active_group in [true, false] {
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = show_tab_bar(
                        ui,
                        &TabBarContext {
                            group: &empty_group,
                            is_active_group,
                            is_top_left: true,
                            is_top_right: true,
                            show_dirty_asterisk: true,
                            vfs: &vfs,
                            image_cache: None,
                            cached_languages: &HashMap::new(),
                            diff_tabs: &diffs,
                            merge_tabs: &merges,
                            vcs_statuses: &vcs,
                            project_root: None,
                            git_workdir: None,
                            has_splits: false,
                            can_reopen_closed_tab: false,
                            keymap: None,
                            pal: &pal,
                        },
                    );
                    let _ = show_tab_bar(
                        ui,
                        &TabBarContext {
                            group: &group,
                            is_active_group,
                            is_top_left: true,
                            is_top_right: true,
                            show_dirty_asterisk: true,
                            vfs: &vfs,
                            image_cache: None,
                            cached_languages: &HashMap::new(),
                            diff_tabs: &diffs,
                            merge_tabs: &merges,
                            vcs_statuses: &vcs,
                            project_root: None,
                            git_workdir: None,
                            has_splits: false,
                            can_reopen_closed_tab: false,
                            keymap: None,
                            pal: &pal,
                        },
                    );
                });
            },
        ));
    }

    let run_bar = |mut events: Vec<Event>,
                   mods: Modifiers,
                   g: &TabGroup|
     -> (TabBarAction, egui::FullOutput) {
        let mut act = TabBarAction::default();
        if mods != Modifiers::NONE || !events.is_empty() {
            events.insert(0, Event::ModifiersChanged(mods));
        }
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    act = show_tab_bar(
                        ui,
                        &TabBarContext {
                            group: g,
                            is_active_group: true,
                            is_top_left: true,
                            is_top_right: true,
                            show_dirty_asterisk: true,
                            vfs: &vfs,
                            image_cache: None,
                            cached_languages: &HashMap::new(),
                            diff_tabs: &diffs,
                            merge_tabs: &merges,
                            vcs_statuses: &vcs,
                            project_root: None,
                            git_workdir: None,
                            has_splits: false,
                            can_reopen_closed_tab: false,
                            keymap: None,
                            pal: &pal,
                        },
                    );
                });
            },
        ));
        (act, out)
    };

    // Prime layout and find tab positions
    let (_, out0) = run_bar(vec![], Modifiers::NONE, &group);
    let lib_rect = find_text_rect(&out0.shapes, "lib.rs").expect("lib.rs tab label");
    let diff_rect = find_text_rect(&out0.shapes, "Diff: main.rs").expect("diff tab label");
    assert!(
        find_text_rect(&out0.shapes, "Merge: conflict.rs").is_some(),
        "unresolved Merge tab should display cleanly with its title"
    );
    let has_dirty_dot = out0.shapes.iter().any(|cs| {
        fn has_dot(shape: &egui::Shape, accent: egui::Color32) -> bool {
            match shape {
                egui::Shape::Circle(c) => c.fill == accent && (c.radius - 3.0).abs() < 0.5,
                egui::Shape::Vec(v) => v.iter().any(|s| has_dot(s, accent)),
                _ => false,
            }
        }
        has_dot(&cs.shape, pal.tab_underline)
    });
    assert!(
        has_dirty_dot,
        "dirty/unresolved tabs should paint the Glacier Blue dirty dot indicator"
    );
    assert!(
        find_text_rect(&out0.shapes, "Diff").is_some(),
        "empty diff title falls back to Diff"
    );

    // Hover & left-click inactive tab -> activate_tab
    let _ = run_bar(
        vec![Event::PointerMoved(lib_rect.center())],
        Modifiers::NONE,
        &group,
    );
    let (act, _) = run_bar(
        click_btn(lib_rect.center(), PointerButton::Primary, Modifiers::NONE),
        Modifiers::NONE,
        &group,
    );
    assert_eq!(act.activate_tab, Some(1));

    // Middle-click tab -> close_tab
    let (act, _) = run_bar(
        click_btn(lib_rect.center(), PointerButton::Middle, Modifiers::NONE),
        Modifiers::NONE,
        &group,
    );
    assert_eq!(act.close_tab, Some(1));

    // Locate exact close `x` button for `lib.rs` accounting for `.max(114.0)` minimum tab width
    let icon_sz = pal.m.icon_sz;
    let close_sz = (icon_sz + 2.0).round();
    let lib_tab_min_x = lib_rect.min.x - (12.0 + icon_sz + 8.0);
    let lib_tab_w = (12.0 + icon_sz + 8.0 + lib_rect.width() + 10.0 + close_sz + 8.0).max(114.0);
    let x_pos = Pos2::new(
        lib_tab_min_x + lib_tab_w - close_sz * 0.5 - 8.0,
        lib_rect.center().y,
    );
    let _ = run_bar(vec![Event::PointerMoved(x_pos)], Modifiers::NONE, &group);
    let (act, _) = run_bar(
        click_btn(x_pos, PointerButton::Primary, Modifiers::NONE),
        Modifiers::NONE,
        &group,
    );
    assert_eq!(act.close_tab, Some(1));

    // Alt+Click close `x` -> close_others
    let (act, _) = run_bar(
        click_btn(x_pos, PointerButton::Primary, Modifiers::ALT),
        Modifiers::ALT,
        &group,
    );
    assert_eq!(act.close_others, Some(1));

    // Right-click context menu on Buffer tab (`lib.rs`) -> click EVERY menu item!
    type TabActionCheck = fn(&TabBarAction) -> bool;
    let menu_items: &[(&str, TabActionCheck)] = &[
        ("Close", |a| a.close_tab == Some(1)),
        ("Close Other Tabs", |a| a.close_others == Some(1)),
        ("Close All Tabs", |a| a.close_all),
        ("Close Saved Tabs", |a| a.close_unmodified),
        ("Split Right", |a| {
            a.split_right && a.activate_tab == Some(1)
        }),
        ("Split Down", |a| a.split_down && a.activate_tab == Some(1)),
        ("Compare File with Editor...", |a| {
            a.compare_file_with_editor
        }),
        ("Compare with Clipboard", |a| a.compare_with_clipboard),
    ];

    for &(label, check) in menu_items {
        // Right-click to open context menu
        let _ = run_bar(
            click_btn(lib_rect.center(), PointerButton::Secondary, Modifiers::NONE),
            Modifiers::NONE,
            &group,
        );
        let (_, menu_out) = run_bar(vec![], Modifiers::NONE, &group);
        let item_r = find_text_rect(&menu_out.shapes, label)
            .unwrap_or_else(|| panic!("Context menu item '{label}' should appear"));
        let (act, _) = run_bar(
            click_btn(item_r.center(), PointerButton::Primary, Modifiers::NONE),
            Modifiers::NONE,
            &group,
        );
        assert!(
            check(&act),
            "Clicking '{label}' did not set expected TabBarAction"
        );
        let _ = run_bar(vec![], Modifiers::NONE, &group);
    }

    // Right-click Diff tab -> hides buffer-only Compare rows
    let _ = run_bar(
        click_btn(
            diff_rect.center(),
            PointerButton::Secondary,
            Modifiers::NONE,
        ),
        Modifiers::NONE,
        &group,
    );
    let (_, diff_menu) = run_bar(vec![], Modifiers::NONE, &group);
    assert!(find_text_rect(&diff_menu.shapes, "Close").is_some());
    assert!(find_text_rect(&diff_menu.shapes, "Compare with Clipboard").is_none());
}

#[test]
fn show_tab_bar_clean_merge_stale_merge_and_drag_reorder_lifecycle() {
    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0));
    let mut vfs = WorkspaceVfs::default();
    let b1 = vfs.new_untitled("alpha.rs", "fn a() {}");
    let b2 = vfs.new_untitled("beta.rs", "fn b() {}");
    let b3 = vfs.new_untitled("gamma.rs", "fn c() {}");
    let diffs = HashMap::new();
    let mut merges = HashMap::new();
    let m_clean = MergeTabId(30);
    merges.insert(
        m_clean,
        MergeTabState::new(
            "clean_merge.rs".into(),
            crag_vcs::ThreeWayDocument::from_three_blobs("ok\n", "ok\n", "ok\n"),
            None,
        ),
    );
    let vcs = HashMap::new();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);

    // 1. Clean resolved merge tab (active & inactive, active & inactive group) + stale merge tab
    let mut mg_group = TabGroup::new(50);
    mg_group.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);
    mg_group.open_or_focus_merge(m_clean, 2, 10, &vfs, &diffs, &merges);
    mg_group.tabs.push(EditorTab {
        kind: TabKind::Merge(MergeTabId(99999)),
        last_used_tick: 3,
        view: EditorViewState::default(),
    });

    for (active_idx, is_active_group) in [(0, true), (1, true), (1, false)] {
        mg_group.active_index = active_idx;
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = show_tab_bar(
                        ui,
                        &TabBarContext {
                            group: &mg_group,
                            is_active_group,
                            is_top_left: true,
                            is_top_right: true,
                            show_dirty_asterisk: true,
                            vfs: &vfs,
                            image_cache: None,
                            cached_languages: &HashMap::new(),
                            diff_tabs: &diffs,
                            merge_tabs: &merges,
                            vcs_statuses: &vcs,
                            project_root: None,
                            git_workdir: None,
                            has_splits: false,
                            can_reopen_closed_tab: false,
                            keymap: None,
                            pal: &pal,
                        },
                    );
                });
            },
        ));
        assert!(
            find_text_rect(&out.shapes, "Merge: clean_merge.rs").is_some(),
            "resolved clean merge tab should render without asterisk"
        );
    }

    // 2. Drag-and-drop tab reordering (rightward, past-end, leftward, self-drop, and stale drag cleanup)
    let mut group = TabGroup::new(51);
    group.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);
    group.open_or_focus(b2, 2, 10, &vfs, &diffs, &merges);
    group.open_or_focus(b3, 3, 10, &vfs, &diffs, &merges);
    group.active_index = 0;

    let mut t = 1.0_f64;
    let mut run_bar = |events: Vec<Event>, g: &TabGroup| -> (TabBarAction, egui::FullOutput) {
        t += 0.05;
        let mut act = TabBarAction::default();
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    act = show_tab_bar(
                        ui,
                        &TabBarContext {
                            group: g,
                            is_active_group: true,
                            is_top_left: true,
                            is_top_right: true,
                            show_dirty_asterisk: true,
                            vfs: &vfs,
                            image_cache: None,
                            cached_languages: &HashMap::new(),
                            diff_tabs: &diffs,
                            merge_tabs: &merges,
                            vcs_statuses: &vcs,
                            project_root: None,
                            git_workdir: None,
                            has_splits: false,
                            can_reopen_closed_tab: false,
                            keymap: None,
                            pal: &pal,
                        },
                    );
                });
            },
        ));
        (act, out)
    };

    let (_, out0) = run_bar(vec![], &group);
    let r_alpha = find_text_rect(&out0.shapes, "alpha.rs").expect("alpha.rs");
    let r_beta = find_text_rect(&out0.shapes, "beta.rs").expect("beta.rs");
    let r_gamma = find_text_rect(&out0.shapes, "gamma.rs").expect("gamma.rs");

    // 2a. Drag tab 0 (alpha) rightward across gamma's left edge, then past gamma's right edge, then drop -> (0, 2)
    let _ = run_bar(
        vec![
            Event::PointerMoved(r_alpha.center()),
            Event::PointerButton {
                pos: r_alpha.center(),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
        &group,
    );
    let before_gamma_center = Pos2::new(r_gamma.min.x - 10.0, r_alpha.center().y);
    let _ = run_bar(vec![Event::PointerMoved(before_gamma_center)], &group);
    let past_gamma = Pos2::new(r_gamma.max.x + 80.0, r_alpha.center().y);
    let _ = run_bar(vec![Event::PointerMoved(past_gamma)], &group);
    let (act_right, _) = run_bar(
        vec![Event::PointerButton {
            pos: past_gamma,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
        &group,
    );
    assert_eq!(act_right.reorder_tab, Some((0, 2)));

    // 2b. Drag tab 2 (gamma) leftward past alpha's center -> drop yields (2, 0)
    let _ = run_bar(
        vec![
            Event::PointerMoved(r_gamma.center()),
            Event::PointerButton {
                pos: r_gamma.center(),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
        &group,
    );
    let before_alpha_center = Pos2::new(r_alpha.min.x - 5.0, r_gamma.center().y);
    let _ = run_bar(vec![Event::PointerMoved(before_alpha_center)], &group);
    let (act_left, _) = run_bar(
        vec![Event::PointerButton {
            pos: before_alpha_center,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
        &group,
    );
    assert_eq!(act_left.reorder_tab, Some((2, 0)));

    // 2c. Drag tab 1 (beta) slightly within itself -> target == from -> reorder_tab is None
    let _ = run_bar(
        vec![
            Event::PointerMoved(r_beta.center()),
            Event::PointerButton {
                pos: r_beta.center(),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
        &group,
    );
    let still_beta = Pos2::new(r_beta.center().x + 8.0, r_beta.center().y);
    let _ = run_bar(vec![Event::PointerMoved(still_beta)], &group);
    let (act_same, _) = run_bar(
        vec![Event::PointerButton {
            pos: still_beta,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
        &group,
    );
    assert_eq!(act_same.reorder_tab, None);

    // 2d. Stale dragging_idx cleanup when tabs shrink mid-drag (`from >= group.tabs.len()`)
    let _ = run_bar(
        vec![
            Event::PointerMoved(r_gamma.center()),
            Event::PointerButton {
                pos: r_gamma.center(),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
        &group,
    );
    let _ = run_bar(vec![Event::PointerMoved(r_beta.center())], &group);
    let mut shrunk = TabGroup::new(51);
    shrunk.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);
    let (act_shrunk, _) = run_bar(vec![Event::PointerMoved(r_alpha.center())], &shrunk);
    assert_eq!(act_shrunk.reorder_tab, None);
    assert_eq!(
        ctx.data(|d| d.get_temp::<usize>(egui::Id::unique(("tab_drag", 51_u64)))),
        None
    );
    let _ = run_bar(
        vec![Event::PointerButton {
            pos: r_alpha.center(),
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
        &shrunk,
    );
}

#[test]
fn tab_strip_scrolls_newly_activated_tab_into_view() {
    let ctx = crate::theme::test_egui_ctx();
    let narrow = Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0));
    let mut vfs = WorkspaceVfs::default();
    let diffs = HashMap::new();
    let merges = HashMap::new();
    let vcs = HashMap::new();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);

    let mut group = TabGroup::new(77);
    for i in 0..10 {
        let bid = vfs.new_untitled(format!("tab_{i:02}_long_name.rs"), "");
        group.open_or_focus(bid, i as u64 + 1, 20, &vfs, &diffs, &merges);
    }
    group.active_index = 0;

    let run_strip = |g: &TabGroup| -> egui::FullOutput {
        crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(narrow),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = show_tab_bar(
                        ui,
                        &TabBarContext {
                            group: g,
                            is_active_group: true,
                            is_top_left: true,
                            is_top_right: true,
                            show_dirty_asterisk: true,
                            vfs: &vfs,
                            image_cache: None,
                            cached_languages: &HashMap::new(),
                            diff_tabs: &diffs,
                            merge_tabs: &merges,
                            vcs_statuses: &vcs,
                            project_root: None,
                            git_workdir: None,
                            has_splits: false,
                            can_reopen_closed_tab: false,
                            keymap: None,
                            pal: &pal,
                        },
                    );
                });
            },
        ))
    };

    // Frame 1: tab 0 active -> tab 0 is visible on screen
    let out0 = run_strip(&group);
    let r0 = find_text_rect(&out0.shapes, "tab_00_long_name.rs").expect("tab 0 visible");
    assert!(r0.min.x >= 0.0 && r0.max.x <= narrow.max.x);

    // Activate tab 9 (far offscreen to the right) -> must scroll into view immediately!
    group.active_index = 9;
    let out9 = run_strip(&group);
    let r9 = find_text_rect(&out9.shapes, "tab_09_long_name.rs").expect("tab 9 rendered");
    assert!(
        r9.min.x >= 0.0 && r9.max.x <= narrow.max.x + 2.0,
        "newly activated tab 9 must be scrolled inside viewport [0..{}], got {r9:?}",
        narrow.max.x
    );

    // Activate tab 0 again -> must scroll back left so tab 0 is inside viewport!
    group.active_index = 0;
    let out_back = run_strip(&group);
    let r0_back = find_text_rect(&out_back.shapes, "tab_00_long_name.rs").expect("tab 0 rendered");
    assert!(
        r0_back.min.x >= 0.0 && r0_back.max.x <= narrow.max.x + 2.0,
        "re-activated tab 0 must be scrolled inside viewport, got {r0_back:?}"
    );
}

#[test]
fn tab_context_menu_omits_hardcoded_ctrl_f4() {
    let ctx = crate::test_support::make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let mut vfs = WorkspaceVfs::default();
    let b1 = vfs.new_untitled("main.rs", "fn main() {}\n");
    let diffs = HashMap::new();
    let merges = HashMap::new();
    let vcs = HashMap::new();
    let cached_langs = HashMap::new();
    let mut group = TabGroup::new(42);
    group.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);

    let run = |events: Vec<Event>| {
        crate::test_support::run_frame_ui(&ctx, crate::test_support::raw_input(events), |ui| {
            egui::Panel::top("tab_ctx_no_hardcoded_sc").show(ui, |ui| {
                let _ = show_tab_bar(
                    ui,
                    &TabBarContext {
                        group: &group,
                        is_active_group: true,
                        is_top_left: true,
                        is_top_right: true,
                        show_dirty_asterisk: true,
                        vfs: &vfs,
                        image_cache: None,
                        cached_languages: &cached_langs,
                        diff_tabs: &diffs,
                        merge_tabs: &merges,
                        vcs_statuses: &vcs,
                        project_root: None,
                        git_workdir: None,
                        has_splits: false,
                        can_reopen_closed_tab: false,
                        keymap: None,
                        pal: &pal,
                    },
                );
            });
        })
        .0
    };

    let f0 = run(vec![]);
    let tab_pos = find_text_rect(&f0.shapes, "main.rs")
        .expect("tab rect")
        .center();
    let _ = run(crate::test_support::right_click_at(tab_pos));
    let f_menu = run(vec![]);
    assert!(find_text_rect(&f_menu.shapes, "Close").is_some());
    assert!(
        find_text_rect(&f_menu.shapes, "Ctrl+F4").is_none(),
        "tab context menu must not display hardcoded Ctrl+F4"
    );
}

#[test]
fn tab_bar_high_contrast_keeps_close_visible_hover_no_flicker_and_non_top_left_corner() {
    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 200.0));
    let mut vfs = WorkspaceVfs::default();
    let b1 = vfs.new_untitled("dirty.rs", "fn a() {}\n");
    let b2 = vfs.new_untitled("other.rs", "fn b() {}\n");
    if let Some(buf) = vfs.get_mut(b1) {
        buf.version += 1; // dirty
    }
    let diffs = HashMap::new();
    let merges = HashMap::new();
    let vcs = HashMap::new();
    let mut group = TabGroup::new(88);
    group.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);
    group.open_or_focus(b2, 2, 10, &vfs, &diffs, &merges);
    group.active_index = 0;

    // 1. High Contrast keeps BOTH dirty dot and close `×` strokes visible on dirty tabs
    let hc_pal = ThemePalette::for_theme(ThemeKind::HighContrast, 14.0);
    let hc_out = crate::test_support::discard_textures(ctx.run_ui(
        RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = show_tab_bar(
                    ui,
                    &TabBarContext {
                        group: &group,
                        is_active_group: true,
                        is_top_left: true,
                        is_top_right: true,
                        show_dirty_asterisk: true,
                        vfs: &vfs,
                        image_cache: None,
                        cached_languages: &HashMap::new(),
                        diff_tabs: &diffs,
                        merge_tabs: &merges,
                        vcs_statuses: &vcs,
                        project_root: None,
                        git_workdir: None,
                        has_splits: false,
                        can_reopen_closed_tab: false,
                        keymap: None,
                        pal: &hc_pal,
                    },
                );
            });
        },
    ));
    let dirty_rect = find_text_rect(&hc_out.shapes, "dirty.rs").expect("dirty.rs tab");
    let mut found_dot = false;
    let mut close_diagonals = 0usize;
    fn inspect_hc(
        shape: &egui::Shape,
        row_y: f32,
        dirty_max_x: f32,
        found_dot: &mut bool,
        close_diagonals: &mut usize,
    ) {
        match shape {
            egui::Shape::Circle(c)
                if (c.center.y - row_y).abs() < 12.0 && c.center.x > dirty_max_x =>
            {
                *found_dot = true;
            }
            egui::Shape::LineSegment { points, .. } => {
                let [a, b] = *points;
                if (a.y - row_y).abs() < 12.0
                    && a.x > dirty_max_x
                    && a.x < dirty_max_x + 48.0
                    && (a.x - b.x).abs() > 3.0
                    && (a.y - b.y).abs() > 3.0
                {
                    *close_diagonals += 1;
                }
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    inspect_hc(s, row_y, dirty_max_x, found_dot, close_diagonals);
                }
            }
            _ => {}
        }
    }
    for cs in &hc_out.shapes {
        inspect_hc(
            &cs.shape,
            dirty_rect.center().y,
            dirty_rect.max.x,
            &mut found_dot,
            &mut close_diagonals,
        );
    }
    assert!(
        found_dot,
        "High Contrast dirty tab must still paint dirty indicator dot"
    );
    assert!(
        close_diagonals >= 2,
        "High Contrast dirty tab must keep close `×` visible beside the dirty dot, got {close_diagonals} diagonals"
    );

    // 2. Hovering close `×` on an inactive tab preserves tab_hover background (no flicker)
    //    AND `is_top_left: false` omits nw corner radius on tab 0.
    let dark_pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let prime_out = crate::test_support::discard_textures(ctx.run_ui(
        RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = show_tab_bar(
                    ui,
                    &TabBarContext {
                        group: &group,
                        is_active_group: true,
                        is_top_left: false,
                        is_top_right: true,
                        show_dirty_asterisk: true,
                        vfs: &vfs,
                        image_cache: None,
                        cached_languages: &HashMap::new(),
                        diff_tabs: &diffs,
                        merge_tabs: &merges,
                        vcs_statuses: &vcs,
                        project_root: None,
                        git_workdir: None,
                        has_splits: false,
                        can_reopen_closed_tab: false,
                        keymap: None,
                        pal: &dark_pal,
                    },
                );
            });
        },
    ));
    let other_rect = find_text_rect(&prime_out.shapes, "other.rs").expect("other.rs tab");
    let icon_sz = dark_pal.m.icon_sz;
    let close_sz = (icon_sz + 2.0).round();
    let other_min_x = other_rect.min.x - (16.0 + icon_sz + 8.0);
    let other_w = (16.0 + icon_sz + 8.0 + other_rect.width() + 12.0 + close_sz + 10.0).max(126.0);
    let close_pos = Pos2::new(
        other_min_x + other_w - close_sz * 0.5 - 10.0,
        other_rect.center().y,
    );

    let hover_out = crate::test_support::discard_textures(ctx.run_ui(
        RawInput {
            screen_rect: Some(screen),
            events: vec![Event::PointerMoved(close_pos)],
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = show_tab_bar(
                    ui,
                    &TabBarContext {
                        group: &group,
                        is_active_group: true,
                        is_top_left: false,
                        is_top_right: true,
                        show_dirty_asterisk: true,
                        vfs: &vfs,
                        image_cache: None,
                        cached_languages: &HashMap::new(),
                        diff_tabs: &diffs,
                        merge_tabs: &merges,
                        vcs_statuses: &vcs,
                        project_root: None,
                        git_workdir: None,
                        has_splits: false,
                        can_reopen_closed_tab: false,
                        keymap: None,
                        pal: &dark_pal,
                    },
                );
            });
        },
    ));

    let mut saw_tab_hover = false;
    let mut tab0_has_nw_radius = false;
    fn inspect_dark(
        shape: &egui::Shape,
        hover_col: egui::Color32,
        active_col: egui::Color32,
        other_min_x: f32,
        saw_tab_hover: &mut bool,
        tab0_has_nw_radius: &mut bool,
    ) {
        match shape {
            egui::Shape::Rect(rs) => {
                if rs.fill == hover_col
                    && rs.rect.min.x >= other_min_x - 2.0
                    && rs.rect.width() > 60.0
                {
                    *saw_tab_hover = true;
                }
                if rs.fill == active_col && rs.rect.min.x < other_min_x && rs.corner_radius.nw > 0 {
                    *tab0_has_nw_radius = true;
                }
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    inspect_dark(
                        s,
                        hover_col,
                        active_col,
                        other_min_x,
                        saw_tab_hover,
                        tab0_has_nw_radius,
                    );
                }
            }
            _ => {}
        }
    }
    for cs in &hover_out.shapes {
        inspect_dark(
            &cs.shape,
            dark_pal.tab_hover,
            dark_pal.tab_active,
            other_min_x,
            &mut saw_tab_hover,
            &mut tab0_has_nw_radius,
        );
    }
    assert!(
        saw_tab_hover,
        "hovering close_rect on inactive tab must keep tab_hover background painted (no flicker)"
    );
    assert!(
        !tab0_has_nw_radius,
        "non-top-left split tab 0 must not round its nw corner"
    );
}

#[test]
fn tab_context_menu_displays_live_keymap_shortcut_platform_close_others_and_corner_rounding() {
    assert_eq!(close_others_click_hint(true), "Option+Click ×");
    assert_eq!(close_others_click_hint(false), "Alt+Click ×");

    let strip = Rect::from_min_max(Pos2::new(100.0, 0.0), Pos2::new(500.0, 36.0));
    let first_tab = Rect::from_min_max(Pos2::new(100.0, 0.0), Pos2::new(240.0, 36.0));
    let mid_tab = Rect::from_min_max(Pos2::new(240.0, 0.0), Pos2::new(380.0, 36.0));
    let right_flush_tab = Rect::from_min_max(Pos2::new(380.0, 0.0), Pos2::new(500.0, 36.0));
    assert_eq!(
        compute_tab_corner_radius(first_tab, strip, true, true, 8.0),
        egui::CornerRadius {
            nw: 7,
            ne: 0,
            sw: 0,
            se: 0
        }
    );
    assert_eq!(
        compute_tab_corner_radius(mid_tab, strip, true, true, 8.0),
        egui::CornerRadius::ZERO
    );
    assert_eq!(
        compute_tab_corner_radius(right_flush_tab, strip, true, true, 8.0),
        egui::CornerRadius {
            nw: 0,
            ne: 7,
            sw: 0,
            se: 0
        }
    );
    // When at_top is false (is_top_left = false, is_top_right = false) or HighContrast (radius 0)
    assert_eq!(
        compute_tab_corner_radius(first_tab, strip, false, false, 8.0),
        egui::CornerRadius::ZERO
    );
    assert_eq!(
        compute_tab_corner_radius(right_flush_tab, strip, true, true, 0.0),
        egui::CornerRadius::ZERO
    );

    // Live keymap shortcut wired into TabBar right-click context menu
    let ctx = crate::test_support::make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let km =
        crag_core::KeymapRegistry::from_preset(crag_core::KeymapPreset::Standard, &HashMap::new());
    let expected_close_sc = km.shortcut_label(crag_core::ActionId::CloseTab);
    assert!(!expected_close_sc.is_empty());
    let expected_others = close_others_click_hint(cfg!(target_os = "macos"));

    let mut vfs = WorkspaceVfs::default();
    let b1 = vfs.new_untitled("main.rs", "fn main() {}\n");
    let diffs = HashMap::new();
    let merges = HashMap::new();
    let vcs = HashMap::new();
    let cached_langs = HashMap::new();
    let mut group = TabGroup::new(43);
    group.open_or_focus(b1, 1, 10, &vfs, &diffs, &merges);

    let run = |events: Vec<Event>| {
        crate::test_support::run_frame_ui(&ctx, crate::test_support::raw_input(events), |ui| {
            egui::Panel::top("tab_ctx_live_sc").show(ui, |ui| {
                let _ = show_tab_bar(
                    ui,
                    &TabBarContext {
                        group: &group,
                        is_active_group: true,
                        is_top_left: true,
                        is_top_right: true,
                        show_dirty_asterisk: true,
                        vfs: &vfs,
                        image_cache: None,
                        cached_languages: &cached_langs,
                        diff_tabs: &diffs,
                        merge_tabs: &merges,
                        vcs_statuses: &vcs,
                        project_root: None,
                        git_workdir: None,
                        has_splits: false,
                        can_reopen_closed_tab: false,
                        keymap: Some(&km),
                        pal: &pal,
                    },
                );
            });
        })
        .0
    };

    let f0 = run(vec![]);
    let tab_pos = find_text_rect(&f0.shapes, "main.rs")
        .expect("tab rect")
        .center();
    let _ = run(crate::test_support::right_click_at(tab_pos));
    let f_menu = run(vec![]);
    assert!(
        find_text_rect(&f_menu.shapes, &expected_close_sc).is_some(),
        "Tab context menu Close row must show live keymap shortcut '{expected_close_sc}'"
    );
    assert!(
        find_text_rect(&f_menu.shapes, expected_others).is_some(),
        "Tab context menu Close Other Tabs row must show '{expected_others}'"
    );
}

#[test]
fn tab_context_menu_shows_git_history_only_for_in_repo_file_tabs() {
    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 500.0));
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);
    let keymap =
        crag_core::KeymapRegistry::from_preset(crag_core::KeymapPreset::Standard, &HashMap::new());
    let repo_dir = PathBuf::from(if cfg!(windows) { r"C:\repo" } else { "/repo" });
    let external_path = PathBuf::from(if cfg!(windows) {
        r"C:\outside\ext.rs"
    } else {
        "/outside/ext.rs"
    });

    let mut vfs = WorkspaceVfs::default();
    let b_in_repo = vfs.new_untitled("in_repo.rs", "fn a() {}\n");
    if let Some(buf) = vfs.get_mut(b_in_repo) {
        buf.path = Some(repo_dir.join("src").join("in_repo.rs"));
    }
    let b_untitled = vfs.new_untitled("untitled.txt", "hello\n");
    let b_external = vfs.new_untitled("ext.rs", "fn b() {}\n");
    if let Some(buf) = vfs.get_mut(b_external) {
        buf.path = Some(external_path);
    }

    let mut diffs = HashMap::new();
    let d1 = DiffTabId(77);
    diffs.insert(d1, make_diff("Diff: in_repo.rs", false));
    let merges = HashMap::new();
    let vcs = HashMap::new();

    let mut group = TabGroup::new(1);
    group.open_or_focus(b_in_repo, 1, 10, &vfs, &diffs, &merges);
    group.open_or_focus(b_untitled, 2, 10, &vfs, &diffs, &merges);
    group.open_or_focus(b_external, 3, 10, &vfs, &diffs, &merges);
    group.open_or_focus_diff(d1, 4, 10, &vfs, &diffs, &merges);

    let run = |events: Vec<Event>| -> (TabBarAction, egui::FullOutput) {
        let mut act = TabBarAction::default();
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    act = show_tab_bar(
                        ui,
                        &TabBarContext {
                            group: &group,
                            is_active_group: true,
                            is_top_left: true,
                            is_top_right: true,
                            show_dirty_asterisk: true,
                            vfs: &vfs,
                            image_cache: None,
                            cached_languages: &HashMap::new(),
                            diff_tabs: &diffs,
                            merge_tabs: &merges,
                            vcs_statuses: &vcs,
                            project_root: None,
                            git_workdir: Some(&repo_dir),
                            has_splits: false,
                            can_reopen_closed_tab: false,
                            keymap: Some(&keymap),
                            pal: &pal,
                        },
                    );
                });
            },
        ));
        (act, out)
    };

    let (_, f0) = run(vec![]);

    // 1. In-repo file tab shows and emits `Show Git History` for tab 0.
    let in_repo_pos = find_text_rect(&f0.shapes, "in_repo.rs").unwrap().center();
    let _ = run(crate::test_support::right_click_at(in_repo_pos));
    let (_, f_menu_repo) = run(vec![]);
    let hist_pos = find_text_rect(&f_menu_repo.shapes, "Show Git History")
        .expect("in-repo file tab must offer Show Git History")
        .center();
    let (act_hist, _) = run(crate::test_support::click_at(hist_pos));
    assert_eq!(act_hist.show_git_history, Some(0));

    // 2. Untitled, external, and diff tabs must hide `Show Git History`.
    for tab_label in ["untitled.txt", "ext.rs", "Diff: in_repo.rs"] {
        let pos = find_text_rect(&f0.shapes, tab_label)
            .unwrap_or_else(|| panic!("missing tab '{tab_label}'"))
            .center();
        let _ = run(crate::test_support::right_click_at(pos));
        let (_, f_menu) = run(vec![]);
        assert!(
            find_text_rect(&f_menu.shapes, "Show Git History").is_none(),
            "tab '{tab_label}' must NOT offer Show Git History"
        );
    }
}
