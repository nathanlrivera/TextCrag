use super::model::{
    compute_commit_row_columns, display_short_oid, format_commit_timestamp, incoming_edge_color,
    lane_has_incoming_edge, CommitRowColumns,
};
use super::*;
use crag_core::ThemeKind;
use crag_vcs::{GraphEdge, RefBadge};

mod history_tabs;
mod toolbar_sync;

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
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 600.0))),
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

fn key_press(key: egui::Key) -> Vec<egui::Event> {
    vec![egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]
}

fn sample_graph_rows() -> Vec<CommitGraphRow> {
    vec![
        CommitGraphRow {
            oid: "1111111111111111111111111111111111111111".into(),
            short_oid: "1111111".into(),
            summary: "Merge feature into main".into(),
            message: "Merge feature into main".into(),
            author: "Alice".into(),
            email: "alice@example.com".into(),
            timestamp: 1_700_000_000,
            parents: vec!["2222222".into(), "3333333".into()],
            lane: 0,
            color_idx: 0,
            max_lanes: 2,
            edges: vec![
                GraphEdge {
                    from_lane: 0,
                    to_lane: 0,
                    color_idx: 0,
                    is_merge: false,
                },
                GraphEdge {
                    from_lane: 0,
                    to_lane: 1,
                    color_idx: 1,
                    is_merge: true,
                },
            ],
            refs: vec![
                RefBadge {
                    name: "HEAD -> main".into(),
                    kind: RefKind::Head,
                },
                RefBadge {
                    name: "origin/main".into(),
                    kind: RefKind::RemoteBranch,
                },
            ],
        },
        CommitGraphRow {
            oid: "2222222222222222222222222222222222222222".into(),
            short_oid: "2222222".into(),
            summary: "Feature branch work".into(),
            message: "Feature branch work".into(),
            author: "Bob".into(),
            email: "bob@example.com".into(),
            timestamp: 1_699_900_000,
            parents: vec!["3333333".into()],
            lane: 1,
            color_idx: 1,
            max_lanes: 2,
            edges: vec![
                GraphEdge {
                    from_lane: 0,
                    to_lane: 0,
                    color_idx: 0,
                    is_merge: false,
                },
                GraphEdge {
                    from_lane: 1,
                    to_lane: 0,
                    color_idx: 1,
                    is_merge: false,
                },
            ],
            refs: vec![
                RefBadge {
                    name: "feature".into(),
                    kind: RefKind::LocalBranch,
                },
                RefBadge {
                    name: "v1.0.0".into(),
                    kind: RefKind::Tag,
                },
            ],
        },
        CommitGraphRow {
            oid: "3333333333333333333333333333333333333333".into(),
            short_oid: "3333333".into(),
            summary: "Initial commit".into(),
            message: "Initial commit".into(),
            author: "Alice".into(),
            email: "alice@example.com".into(),
            timestamp: 1_699_800_000,
            parents: vec![],
            lane: 0,
            color_idx: 0,
            max_lanes: 1,
            edges: vec![],
            refs: vec![],
        },
    ]
}

#[test]
fn empty_graph_state_and_filter_toolbar() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let mut st = GitLogPaneState {
        branch_list: vec!["main".into(), "feature".into()],
        ..GitLogPaneState::default()
    };

    let out = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &pal);
        });
    }));
    assert!(find_text_pos(&out.shapes, "No Git commits found").is_some());

    // Branch combobox selection: select "feature", then back to "All"
    let br_pos = find_text_pos(&out.shapes, "All").expect("Branch combo");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(br_pos, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &pal);
            });
        },
    ));
    let out_dd = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &pal);
        });
    }));
    let feat_pos = find_text_pos(&out_dd.shapes, "feature").expect("feature opt");
    let mut act = GitLogAction::default();
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(feat_pos, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &pal);
            });
        },
    ));
    assert_eq!(st.filter.branch.as_deref(), Some("feature"));
    assert!(act.filter_changed);
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &pal);
        });
    }));

    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(br_pos, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &pal);
            });
        },
    ));
    let out_dd2 = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &pal);
        });
    }));
    let all_opt = find_text_pos(&out_dd2.shapes, "All").expect("All opt");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(all_opt, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &pal);
            });
        },
    ));
    assert!(st.filter.branch.is_none());
    assert!(act.filter_changed);

    // Edit Search, User, and Path filter TextEdits
    for hint in ["Message or hash", "Author", "Filter path"] {
        let p = find_text_pos(&out.shapes, hint).expect(hint);
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw_with(click_at(p, egui::PointerButton::Primary)),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    st.show(ui, true, &pal);
                });
            },
        ));
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw_with(vec![egui::Event::Text("x".into())]),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    act = st.show(ui, true, &pal);
                });
            },
        ));
        assert!(
            act.filter_changed,
            "expected filter_changed for filter {hint}"
        );
    }
    assert_eq!(st.filter.text, "x");
    assert_eq!(st.filter.author, "x");
    assert_eq!(st.filter.path, "x");

    // Click Refresh icon button on right end of toolbar
    let refresh_p = Pos2::new(978.0, br_pos.y);
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(refresh_p, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &pal);
            });
        },
    ));
    assert!(act.refresh_graph);
}

#[test]
fn commit_graph_selection_files_context_menu_and_branch_tag_modals() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::LimestoneLight, 15.0);
    let mut st = GitLogPaneState {
        rows: sample_graph_rows(),
        selected_idx: 0,
        selected_commit_files: vec![
            ("src/main.rs".into(), FileVcsStatus::Modified),
            ("README.md".into(), FileVcsStatus::Added),
        ],
        ..GitLogPaneState::default()
    };

    // Render focused & unfocused
    let out = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &pal);
        });
    }));
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, false, &pal);
        });
    }));

    // Hover & click second commit row
    let row2_p = find_text_pos(&out.shapes, "Feature branch work").expect("row 2");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(vec![egui::Event::PointerMoved(row2_p)]),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &pal);
            });
        },
    ));
    let mut act = GitLogAction::default();
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(row2_p, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &pal);
            });
        },
    ));
    assert_eq!(st.selected_idx, 1);
    assert_eq!(
        act.select_commit_oid.as_deref(),
        Some("2222222222222222222222222222222222222222")
    );

    // Hover & click changed file in right pane -> open_commit_file_diff
    let file_p = find_text_pos(&out.shapes, "src/main.rs").expect("changed file");
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(vec![egui::Event::PointerMoved(file_p)]),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &pal);
            });
        },
    ));
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(click_at(file_p, egui::PointerButton::Primary)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &pal);
            });
        },
    ));
    assert_eq!(
        act.open_commit_file_diff,
        Some((
            "2222222222222222222222222222222222222222".into(),
            "src/main.rs".into()
        ))
    );

    // Context menu actions: Checkout, Cherry-Pick, Revert, New Branch, New Tag
    for item in [
        "Checkout Revision",
        "Cherry-Pick",
        "Revert Commit",
        "New Branch from Commit...",
        "New Tag...",
    ] {
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw_with(click_at(row2_p, egui::PointerButton::Secondary)),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    st.show(ui, true, &pal);
                });
            },
        ));
        let out_cm = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &pal);
            });
        }));
        let p = find_text_pos(&out_cm.shapes, item).expect(item);
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw_with(click_at(p, egui::PointerButton::Primary)),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    act = st.show(ui, true, &pal);
                });
            },
        ));
        match item {
            "Checkout Revision" => assert!(act.checkout_revision.is_some()),
            "Cherry-Pick" => assert!(act.cherry_pick.is_some()),
            "Revert Commit" => assert!(act.revert_commit.is_some()),
            "New Branch from Commit..." => {
                assert!(st.modal_new_branch_oid.is_some());
                st.modal_new_branch_oid = None;
                let _ = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        st.show(ui, true, &pal);
                    });
                }));
            }
            "New Tag..." => {
                assert!(st.modal_new_tag_oid.is_some());
                st.modal_new_tag_oid = None;
                let _ = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        st.show(ui, true, &pal);
                    });
                }));
            }
            _ => unreachable!(),
        }
    }

    // Reset submenu: Soft, Mixed, Hard
    for (lbl, expected) in [
        ("Soft (keep staged & working)", GitResetMode::Soft),
        ("Mixed (keep working changes)", GitResetMode::Mixed),
        ("Hard (discard all local changes)", GitResetMode::Hard),
    ] {
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw_with(click_at(row2_p, egui::PointerButton::Secondary)),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    st.show(ui, true, &pal);
                });
            },
        ));
        let out_cm = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &pal);
            });
        }));
        let sub_p =
            find_text_pos(&out_cm.shapes, "Reset Current Branch to Here...").expect("Reset sub");
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw_with(vec![egui::Event::PointerMoved(sub_p)]),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    st.show(ui, true, &pal);
                });
            },
        ));
        let out_sub = crate::test_support::discard_textures(ctx.run_ui(
            raw_with(vec![egui::Event::PointerMoved(sub_p)]),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    st.show(ui, true, &pal);
                });
            },
        ));
        let opt_p = find_text_pos(&out_sub.shapes, lbl).expect(lbl);
        let _ = crate::test_support::discard_textures(ctx.run_ui(
            raw_with(click_at(opt_p, egui::PointerButton::Primary)),
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    act = st.show(ui, true, &pal);
                });
            },
        ));
        assert_eq!(act.reset_to.as_ref().map(|(_, m)| *m), Some(expected));
    }

    // New Branch modal: Escape closes, Enter creates branch
    st.modal_new_branch_oid = Some("2222222222222222222222222222222222222222".into());
    st.modal_input = "topic-branch".into();
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(key_press(egui::Key::Escape)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &pal);
            });
        },
    ));
    assert!(st.modal_new_branch_oid.is_none());

    st.modal_new_branch_oid = Some("2222222222222222222222222222222222222222".into());
    st.modal_input = "topic-branch".into();
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(key_press(egui::Key::Enter)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &pal);
            });
        },
    ));
    assert_eq!(
        act.create_branch_at,
        Some((
            "topic-branch".into(),
            "2222222222222222222222222222222222222222".into()
        ))
    );
    assert!(st.modal_new_branch_oid.is_none());

    // New Tag modal: Escape closes, Enter creates tag
    st.modal_new_tag_oid = Some("2222222222222222222222222222222222222222".into());
    st.modal_input = "v2.0".into();
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(key_press(egui::Key::Escape)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                st.show(ui, true, &pal);
            });
        },
    ));
    assert!(st.modal_new_tag_oid.is_none());

    st.modal_new_tag_oid = Some("2222222222222222222222222222222222222222".into());
    st.modal_input = "v2.0".into();
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(key_press(egui::Key::Enter)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &pal);
            });
        },
    ));
    assert_eq!(
        act.create_tag_at,
        Some((
            "v2.0".into(),
            "2222222222222222222222222222222222222222".into()
        ))
    );
    assert!(st.modal_new_tag_oid.is_none());
}

#[test]
fn git_log_pane_keyboard_navigation_and_enter_diff() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let mut st = GitLogPaneState {
        rows: sample_graph_rows(),
        selected_commit_files: vec![("src/main.rs".into(), FileVcsStatus::Modified)],
        ..GitLogPaneState::default()
    };

    let mut act = GitLogAction::default();
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            act = st.show(ui, true, &pal);
        });
    }));

    // Initial selected_idx is 0; ArrowDown moves to index 1 ("2222..."), ArrowUp returns to 0 ("1111...")
    assert_eq!(st.selected_idx, 0);
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(key_press(egui::Key::ArrowDown)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &pal);
            });
        },
    ));
    assert_eq!(st.selected_idx, 1);
    assert_eq!(
        act.select_commit_oid.as_deref(),
        Some("2222222222222222222222222222222222222222")
    );

    // ArrowUp moves back to first commit (index 0)
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(key_press(egui::Key::ArrowUp)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &pal);
            });
        },
    ));
    assert_eq!(st.selected_idx, 0);
    assert_eq!(
        act.select_commit_oid.as_deref(),
        Some("1111111111111111111111111111111111111111")
    );

    // Enter opens diff for first changed file of selected commit
    let _ = crate::test_support::discard_textures(ctx.run_ui(
        raw_with(key_press(egui::Key::Enter)),
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = st.show(ui, true, &pal);
            });
        },
    ));
    assert_eq!(
        act.open_commit_file_diff,
        Some((
            "1111111111111111111111111111111111111111".into(),
            "src/main.rs".into()
        ))
    );
    assert_eq!(
        st.selected_oid.as_deref(),
        Some("1111111111111111111111111111111111111111"),
        "keyboard navigation must record selected_oid for refresh preservation"
    );
}

#[test]
fn git_log_model_helpers_and_timestamp_cache_coherence() {
    let rows = sample_graph_rows();
    assert!(row_has_straight_dot_edge(&rows[0]));
    assert!(!row_has_straight_dot_edge(&rows[1]));
    assert_eq!(incoming_edge_color(&rows, 1, 1), Some(1));
    assert!(lane_has_incoming_edge(&rows, 1, 0));
    assert!(!lane_has_incoming_edge(&rows, 0, 0));
    assert_eq!(short_oid("abcdef123456"), "abcdef1");
    assert_eq!(short_oid("abc"), "abc");
    assert_eq!(short_oid("héllo_wörld_oid"), "héllo_w");
    assert_eq!(commit_body("title\n\n  body line  \n"), "body line");
    assert_eq!(commit_body("single line"), "");

    let mut cache = CommitMetaCache::default();
    cache.sync_len(rows.len());
    let first = cache.meta_for(0, &rows[0]).to_string();
    assert!(first.starts_with("Alice  2023-11-14 "));
    assert_eq!(cache.populated_count(), 1);
    assert_eq!(cache.meta_for(0, &rows[0]), first);

    // Replacing row in place with a different OID/timestamp invalidates that cache slot.
    let mut updated = rows[0].clone();
    updated.oid = "9999999999999999999999999999999999999999".into();
    updated.author = "Carol".into();
    let second = cache.meta_for(0, &updated);
    assert!(second.starts_with("Carol  2023-11-14 "));
}

#[test]
fn git_log_pane_virtualizes_large_commit_history_and_lazily_formats_timestamps() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let rows: Vec<CommitGraphRow> = (0..320)
        .map(|i| CommitGraphRow {
            oid: format!("{i:040x}"),
            short_oid: format!("{i:07x}"),
            summary: format!("Commit entry #{i:03}"),
            message: format!("Commit entry #{i:03}"),
            author: "Dev".into(),
            email: "dev@example.com".into(),
            timestamp: 1_700_000_000 - (i as i64) * 3_600,
            parents: vec![],
            lane: 0,
            color_idx: 0,
            max_lanes: 1,
            edges: vec![],
            refs: vec![],
        })
        .collect();

    let mut st = GitLogPaneState {
        rows,
        ..GitLogPaneState::default()
    };

    let out = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &pal);
        });
    }));

    assert!(
        find_text_pos(&out.shapes, "Commit entry #000").is_some(),
        "top visible commit must render"
    );
    assert!(
        find_text_pos(&out.shapes, "Commit entry #319").is_none(),
        "off-screen commit #319 must be virtualized away"
    );
    assert!(
        st.meta_cache.populated_count() < 60,
        "timestamp cache should only format visible rows, got {}",
        st.meta_cache.populated_count()
    );
}

#[test]
fn git_log_pane_labels_merge_commit_changed_files_against_first_parent() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let mut st = GitLogPaneState {
        rows: sample_graph_rows(),
        selected_idx: 0, // 2-parent merge commit in sample_graph_rows()
        selected_commit_files: vec![("docs/merged_feature.rs".into(), FileVcsStatus::Added)],
        ..GitLogPaneState::default()
    };

    let out = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &pal);
        });
    }));
    assert!(
        find_text_pos(&out.shapes, "Changed Files vs 1st parent (1)").is_some(),
        "merge commit details header must label first-parent comparison"
    );

    // Selecting the non-merge parent commit renders the standard header.
    st.selected_idx = 1;
    let out_single = crate::test_support::discard_textures(ctx.run_ui(raw_with(vec![]), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            st.show(ui, true, &pal);
        });
    }));
    assert!(find_text_pos(&out_single.shapes, "Changed Files (1)").is_some());
}

#[test]
fn format_commit_timestamp_matches_utc_boundaries_and_invalid_inputs() {
    assert_eq!(format_commit_timestamp(1_700_000_000), "2023-11-14 22:13");
    assert_eq!(format_commit_timestamp(1_796_390_400), "2026-12-04 13:20");
    assert_eq!(format_commit_timestamp(0), "1970-01-01 00:00");
    assert_eq!(format_commit_timestamp(-86_400), "1969-12-31 00:00");
    assert_eq!(format_commit_timestamp(-1), "1969-12-31 23:59");
    assert_eq!(format_commit_timestamp(1_709_164_800), "2024-02-29 00:00");
    assert_eq!(format_commit_timestamp(i64::MIN), "");
    assert_eq!(format_commit_timestamp(i64::MAX), "");
}

#[test]
fn git_log_ref_badges_respect_author_date_bound_and_hc_remote_contrast() {
    // 1. High Contrast RemoteBranch badge contrast must pass WCAG AAA (>= 7:1)
    let hc_pal = ThemePalette::for_theme(ThemeKind::HighContrast, 14.0);
    let remote_bg = ref_badge_accent(RefKind::RemoteBranch, &hc_pal);
    let remote_fg = ThemePalette::contrast_fg_on(remote_bg);
    let ratio = ThemePalette::contrast_ratio(remote_fg, remote_bg);
    assert!(
        ratio >= 7.0,
        "HighContrast RemoteBranch badge contrast {ratio:.2}:1 must pass WCAG AAA (>= 7.0)"
    );

    // 2. Many long ref badges in a narrow Git Log pane never overlap Author/Date or bleed right
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let mut rows = sample_graph_rows();
    rows[0].author = "Ada Lovelace".into();
    rows[0].refs = vec![
        RefBadge {
            name: "HEAD -> feature/very-long-branch-name".into(),
            kind: RefKind::Head,
        },
        RefBadge {
            name: "origin/feature/very-long-branch-name".into(),
            kind: RefKind::RemoteBranch,
        },
        RefBadge {
            name: "release/v2026.12.07-candidate".into(),
            kind: RefKind::Tag,
        },
        RefBadge {
            name: "backup/extra-long-local-ref".into(),
            kind: RefKind::LocalBranch,
        },
    ];
    let mut st = GitLogPaneState {
        rows,
        selected_idx: 0,
        ..GitLogPaneState::default()
    };

    let out = crate::test_support::discard_textures(ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(720.0, 420.0))),
            focused: true,
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    st.show(ui, true, &pal);
                });
        },
    ));

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(ts) => {
                out.push((
                    ts.galley.text().to_owned(),
                    Rect::from_min_size(ts.pos, ts.galley.size()),
                ));
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }
    let mut texts = Vec::new();
    for cs in &out.shapes {
        collect_texts(&cs.shape, &mut texts);
    }

    let author_r = texts
        .iter()
        .find(|(t, r)| t.contains("Ada Lovelace") && r.min.x < 460.0)
        .map(|(_, r)| *r)
        .expect("Author column text must render in left commit graph pane");

    // Every ref badge text on the same row must end strictly left of Author's min.x
    for (txt, r) in &texts {
        if (r.center().y - author_r.center().y).abs() < 10.0 && r.min.x < author_r.min.x {
            assert!(
                r.max.x <= author_r.min.x - 4.0,
                "row text '{txt}' ({r:?}) overlapped Author column ({author_r:?})"
            );
        }
    }
}

#[test]
fn commit_row_column_layout_and_short_oid_bounds() {
    // 1. Standard width places Hash far right, Author+Date to its left, Summary strictly left of Author+Date
    assert_eq!(
        compute_commit_row_columns(0.0, 600.0, 180.0, 50.0),
        CommitRowColumns {
            content_max_x: 334.0,
            meta_x: Some((344.0, 524.0)),
            hash_x: Some((536.0, 586.0)),
        }
    );

    // 2. Narrow width drops Author+Date first while preserving Hash + minimum Summary room
    assert_eq!(
        compute_commit_row_columns(0.0, 260.0, 180.0, 50.0),
        CommitRowColumns {
            content_max_x: 186.0,
            meta_x: None,
            hash_x: Some((196.0, 246.0)),
        }
    );

    // 3. Extremely narrow width drops both right columns cleanly
    assert_eq!(
        compute_commit_row_columns(0.0, 130.0, 180.0, 50.0),
        CommitRowColumns {
            content_max_x: 120.0,
            meta_x: None,
            hash_x: None,
        }
    );

    // 4. display_short_oid falls back to oid and clamps to 7 chars safely
    let mut rows = sample_graph_rows();
    rows[0].short_oid = "abcdef123456".into();
    assert_eq!(display_short_oid(&rows[0]), "abcdef1");

    rows[0].short_oid.clear();
    rows[0].oid = "9876543210fedcba".into();
    assert_eq!(display_short_oid(&rows[0]), "9876543");

    rows[0].oid = "éßçåøπ∆Ω".into();
    assert_eq!(display_short_oid(&rows[0]), "éßçåøπ∆");
}

#[test]
fn git_log_hash_column_alignment_hover_tooltip_and_copy_menu() {
    let ctx = crate::test_support::make_ctx();
    ctx.global_style_mut(|s| s.interaction.tooltip_delay = 0.0);
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let mut rows = sample_graph_rows();
    rows[0].author = "Ada Lovelace".into();
    rows[1].author = "Bo".into();
    let full_oid0 = rows[0].oid.clone();
    let full_oid1 = rows[1].oid.clone();

    let mut st = GitLogPaneState {
        rows,
        selected_idx: 0,
        ..GitLogPaneState::default()
    };

    let render =
        |st: &mut GitLogPaneState, events: Vec<egui::Event>| -> (egui::FullOutput, GitLogAction) {
            let mut act = GitLogAction::default();
            let out = crate::test_support::discard_textures(ctx.run_ui(
                crate::test_support::raw_input_sized(1100.0, 620.0, events),
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        act = st.show(ui, true, &pal);
                    });
                },
            ));
            (out, act)
        };

    let (out0, _) = render(&mut st, vec![]);
    let mut texts = Vec::new();
    crate::test_support::collect_text_rects(&out0.shapes, &mut texts);

    let find_left = |needle: &str| -> Rect {
        texts
            .iter()
            .find(|(t, r)| r.max.x < 715.0 && t.contains(needle))
            .map_or_else(|| panic!("expected left-pane text '{needle}'"), |(_, r)| *r)
    };

    let hash0 = find_left("1111111");
    let hash1 = find_left("2222222");
    let meta0 = find_left("Ada Lovelace");
    let meta1 = find_left("Bo  ");
    let sum0 = find_left("Merge feature into main");

    // Same vertical column edge across rows despite different author lengths, strictly right of Author+Date
    assert!(
        (hash0.min.x - hash1.min.x).abs() < 0.5,
        "hash column must align vertically: row0={hash0:?}, row1={hash1:?}"
    );
    assert!(
        hash0.min.x >= meta0.max.x + 8.0 && hash1.min.x >= meta1.max.x + 8.0,
        "hash column must sit strictly right of Author+Date"
    );

    // Hovering summary does not display full 40-char SHA tooltip
    let (out_hover_sum, _) = render(&mut st, vec![egui::Event::PointerMoved(sum0.center())]);
    assert!(
        crate::test_support::find_text_rect(&out_hover_sum, &full_oid0).is_none(),
        "hovering summary must not trigger full hash tooltip"
    );

    // Hovering hash cell renders full 40-char SHA tooltip
    let _ = render(&mut st, vec![egui::Event::PointerMoved(hash0.center())]);
    let (out_hover_hash, _) = render(&mut st, vec![egui::Event::PointerMoved(hash0.center())]);
    assert!(
        crate::test_support::find_text_rect(&out_hover_hash, &full_oid0).is_some(),
        "hovering hash cell must display full commit SHA tooltip"
    );

    // Clicking hash area still selects row 1 cleanly
    let (_, act_sel) = render(&mut st, crate::test_support::click_at(hash1.center()));
    assert_eq!(st.selected_idx, 1);
    assert_eq!(
        act_sel.select_commit_oid.as_deref(),
        Some(full_oid1.as_str())
    );

    // Right-clicking main Log row offers `Copy Revision Hash` and emits full OID
    let _ = render(&mut st, crate::test_support::right_click_at(hash0.center()));
    let (out_menu, _) = render(&mut st, vec![]);
    let copy_pos = crate::test_support::find_exact_pos(&out_menu, "Copy Revision Hash")
        .expect("Log context menu must include Copy Revision Hash");
    let (_, act_copy) = render(&mut st, crate::test_support::click_at(copy_pos));
    assert_eq!(
        act_copy.copy_revision_hash.as_deref(),
        Some(full_oid0.as_str())
    );
}
