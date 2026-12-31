use super::*;
use crate::test_support::{collect_text_rects, find_text_rect};
use egui::{Event, Modifiers, PointerButton, RawInput};
use model::{file_is_under_dir, CommitDisplayRow};

fn make_entry(rel_path: &str, status: FileVcsStatus) -> ChangedFileEntry {
    ChangedFileEntry {
        rel_path: rel_path.to_string(),
        abs_path: PathBuf::from(format!("/repo/{rel_path}")),
        status,
        is_staged: false,
        has_unstaged: true,
        head_text: "a\n".into(),
        working_text: "b\n".into(),
        hunks: vec![make_hunk(0, HunkKind::Modified, 0, 1)],
    }
}

fn run_grouped_frame(
    egui_ctx: &egui::Context,
    raw: RawInput,
    st: &mut CommitPaneState,
    focused: bool,
    group_by_directory: bool,
    pal: &ThemePalette,
) -> (egui::FullOutput, CommitPaneOutcome) {
    let mut outcome = CommitPaneOutcome::default();
    let out = crate::test_support::discard_textures(egui_ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                outcome = st.show(
                    ui,
                    &CommitPaneContext {
                        focused,
                        modal_open: false,
                        git_active: true,
                        git_network_in_flight: false,
                        git_busy_note: None,
                        group_by_directory,
                        git_workdir: Some(Path::new("/repo")),
                        keymap: test_keymap(),
                        pal,
                    },
                );
            });
    }));
    (out, outcome)
}

#[test]
fn file_is_under_dir_respects_path_boundaries() {
    assert!(file_is_under_dir("src/app.rs", "src"));
    assert!(file_is_under_dir("src/sub/mod.rs", "src"));
    assert!(file_is_under_dir("src\\sub\\mod.rs", "src"));
    assert!(!file_is_under_dir("src_old/app.rs", "src"));
    assert!(!file_is_under_dir("src", "src"));
    assert!(!file_is_under_dir("src/app.rs", ""));
}

#[test]
fn grouped_tree_compacts_single_child_chains_and_separates_sections() {
    let mut m = CommitStagingModel::default();
    m.sync_files(vec![
        make_entry("Cargo.toml", FileVcsStatus::Modified),
        make_entry("crates/crag-core/src/lib.rs", FileVcsStatus::Modified),
        make_entry("crates/textcrag/Cargo.toml", FileVcsStatus::Modified),
        make_entry("crates/textcrag/src/main.rs", FileVcsStatus::Modified),
        make_entry("crates/textcrag/src/app/mod.rs", FileVcsStatus::Modified),
        make_entry("src/new_a.rs", FileVcsStatus::Untracked),
        make_entry("src/deep/only/new_b.rs", FileVcsStatus::Untracked),
        make_entry("notes.txt", FileVcsStatus::Untracked),
    ]);

    m.ensure_display_rows(true);
    let summary: Vec<String> = m
        .display_rows()
        .iter()
        .map(|row| match *row {
            CommitDisplayRow::TrackedHeader { count } => format!("H:tracked({count})"),
            CommitDisplayRow::EmptyTrackedMessage => "EMPTY".to_string(),
            CommitDisplayRow::UntrackedHeader { count } => format!("H:untracked({count})"),
            CommitDisplayRow::Directory(idx) => {
                let n = m.dir_node(idx);
                format!(
                    "D[u={},d={},c={}]:{}|{}",
                    n.untracked, n.depth, n.file_count, n.label, n.dir_path
                )
            }
            CommitDisplayRow::File {
                file_idx,
                depth,
                grouped,
            } => format!("F[d={depth},g={grouped}]:{}", m.files[file_idx].rel_path),
        })
        .collect();

    assert_eq!(
        summary,
        vec![
            "H:tracked(5)",
            // `crates` has 2 subdirs -> does not compact
            "D[u=false,d=0,c=4]:crates|crates",
            // `crag-core` -> `src` compacts into one folder node
            "D[u=false,d=1,c=1]:crag-core/src|crates/crag-core/src",
            "F[d=2,g=true]:crates/crag-core/src/lib.rs",
            // `textcrag` has both direct file Cargo.toml and subdir src -> stops compacting here
            "D[u=false,d=1,c=3]:textcrag|crates/textcrag",
            "D[u=false,d=2,c=2]:src|crates/textcrag/src",
            "D[u=false,d=3,c=1]:app|crates/textcrag/src/app",
            "F[d=4,g=true]:crates/textcrag/src/app/mod.rs",
            "F[d=3,g=true]:crates/textcrag/src/main.rs",
            "F[d=2,g=true]:crates/textcrag/Cargo.toml",
            // Root-level file comes after root-level directories
            "F[d=0,g=true]:Cargo.toml",
            "H:untracked(3)",
            "D[u=true,d=0,c=2]:src|src",
            "D[u=true,d=1,c=1]:deep/only|src/deep/only",
            "F[d=2,g=true]:src/deep/only/new_b.rs",
            "F[d=1,g=true]:src/new_a.rs",
            "F[d=0,g=true]:notes.txt",
        ]
    );
}

#[test]
fn directory_tristate_checkbox_collapsed_toggle_and_whole_index_guard() {
    let mut m = CommitStagingModel::default();
    m.sync_files(vec![
        make_entry("crates/a/one.rs", FileVcsStatus::Modified),
        make_entry("crates/a/two.rs", FileVcsStatus::Modified),
        make_entry("crates/b/three.rs", FileVcsStatus::Modified),
        make_entry("crates/a/untracked.rs", FileVcsStatus::Untracked),
    ]);

    // Tracked files auto-checked, untracked unchecked -> sections are independent.
    assert_eq!(m.dir_tri_state(false, "crates"), TriState::Checked);
    assert_eq!(m.dir_tri_state(false, "crates/a"), TriState::Checked);
    assert_eq!(m.dir_tri_state(true, "crates/a"), TriState::Unchecked);

    // Unchecking one file under crates/a turns crates/a and crates Indeterminate.
    m.set_rel_checked("crates/a/one.rs", false);
    assert_eq!(m.dir_tri_state(false, "crates/a"), TriState::Indeterminate);
    assert_eq!(m.dir_tri_state(false, "crates"), TriState::Indeterminate);
    assert_eq!(m.dir_tri_state(false, "crates/b"), TriState::Checked);

    // Collapse crates/a and toggle it checked -> checks hidden files inside it without touching untracked.
    m.set_dir_collapsed(false, "crates/a", true);
    m.ensure_display_rows(true);
    let dir_a_idx = m
        .display_rows()
        .iter()
        .find_map(|r| match *r {
            CommitDisplayRow::Directory(i)
                if !m.dir_node(i).untracked && m.dir_node(i).dir_path == "crates/a" =>
            {
                Some(i)
            }
            _ => None,
        })
        .expect("crates/a dir node should remain visible when collapsed");
    assert_eq!(m.dir_node_tri_state(dir_a_idx), TriState::Indeterminate);

    m.set_dir_checked(false, "crates/a", true);
    assert_eq!(m.dir_tri_state(false, "crates/a"), TriState::Checked);
    assert_eq!(m.dir_tri_state(false, "crates"), TriState::Checked);
    assert_eq!(m.dir_tri_state(true, "crates/a"), TriState::Unchecked);

    // Unchecking parent `crates` unchecks all tracked descendants across subfolders.
    m.set_dir_checked(false, "crates", false);
    assert_eq!(m.dir_tri_state(false, "crates"), TriState::Unchecked);
    assert_eq!(m.dir_tri_state(false, "crates/a"), TriState::Unchecked);
    assert_eq!(m.dir_tri_state(false, "crates/b"), TriState::Unchecked);

    // Whole-index mode (merge) forces Checked and ignores set_dir_checked.
    m.is_merging = true;
    assert_eq!(m.dir_tri_state(false, "crates"), TriState::Checked);
    m.set_dir_checked(false, "crates", false);
    assert_eq!(m.dir_tri_state(false, "crates"), TriState::Checked);
}

#[test]
fn collapse_expand_selection_promotion_migration_and_pruning() {
    let mut m = CommitStagingModel::default();
    m.sync_files(vec![
        make_entry("crates/textcrag/Cargo.toml", FileVcsStatus::Modified),
        make_entry("crates/textcrag/src/main.rs", FileVcsStatus::Modified),
    ]);
    m.ensure_display_rows(true);

    // Selecting a nested file and collapsing its ancestor promotes selection to that ancestor.
    m.select_file_rel("crates/textcrag/src/main.rs".into());
    assert!(m.set_dir_collapsed(false, "crates/textcrag", true));
    assert_eq!(m.selected_rel, None);
    assert_eq!(m.selected_dir, Some((false, "crates/textcrag".into())));

    // Removing Cargo.toml causes `crates/textcrag` to compact into `crates/textcrag/src`;
    // collapsed state and selected_dir migrate seamlessly to the compacted path.
    m.sync_files(vec![make_entry(
        "crates/textcrag/src/main.rs",
        FileVcsStatus::Modified,
    )]);
    m.ensure_display_rows(true);
    assert!(m.is_dir_collapsed(false, "crates/textcrag/src"));
    assert_eq!(m.selected_dir, Some((false, "crates/textcrag/src".into())));

    // Switching back to flat mode resolves selected_dir to its first file cleanly.
    m.normalize_selection_for_mode(false);
    assert_eq!(m.selected_dir, None);
    assert_eq!(
        m.selected_rel.as_deref(),
        Some("crates/textcrag/src/main.rs")
    );

    // Expand all clears collapsed sets; collapse all re-collapses and promotes selection.
    m.expand_all_dirs();
    assert!(!m.is_dir_collapsed(false, "crates/textcrag/src"));
    m.collapse_all_dirs();
    assert!(m.is_dir_collapsed(false, "crates/textcrag/src"));
    assert_eq!(m.selected_dir, Some((false, "crates/textcrag/src".into())));

    // sync_files prunes stale collapsed directories whose files disappeared.
    m.sync_files(vec![make_entry("other/file.rs", FileVcsStatus::Modified)]);
    assert!(!m.is_dir_collapsed(false, "crates/textcrag/src"));
    assert_eq!(m.selected_dir, None);

    // clear_directory_tree_state resets all collapsed/selected directory state.
    m.set_dir_collapsed(false, "other", true);
    m.select_directory(false, "other".into());
    m.clear_directory_tree_state();
    assert!(!m.is_dir_collapsed(false, "other"));
    assert_eq!(m.selected_dir, None);
}

#[test]
fn grouped_keyboard_navigation_arrow_keys_and_space_toggle() {
    let mut m = CommitStagingModel::default();
    m.sync_files(vec![
        make_entry("crates/textcrag/src/a.rs", FileVcsStatus::Modified),
        make_entry("crates/textcrag/src/b.rs", FileVcsStatus::Modified),
        make_entry("root.txt", FileVcsStatus::Modified),
    ]);

    // ArrowDown walks compacted dir -> a.rs -> b.rs -> root.txt.
    assert!(m.select_next_row(true));
    assert_eq!(m.selected_dir, Some((false, "crates/textcrag/src".into())));

    // ArrowLeft collapses open directory in place.
    assert!(!m.apply_tree_horizontal_key(false));
    assert!(m.is_dir_collapsed(false, "crates/textcrag/src"));

    // ArrowDown skips hidden children a.rs/b.rs and lands directly on root.txt.
    assert!(m.select_next_row(true));
    assert_eq!(m.selected_rel.as_deref(), Some("root.txt"));

    // ArrowUp returns to collapsed dir.
    assert!(m.select_prev_row(true));
    assert_eq!(m.selected_dir, Some((false, "crates/textcrag/src".into())));

    // Space toggles the selected directory's checkbox (all tracked files inside it).
    m.toggle_selected_row_checked(true);
    assert_eq!(
        m.dir_tri_state(false, "crates/textcrag/src"),
        TriState::Unchecked
    );
    m.toggle_selected_row_checked(true);
    assert_eq!(
        m.dir_tri_state(false, "crates/textcrag/src"),
        TriState::Checked
    );

    // ArrowRight expands collapsed dir, second ArrowRight steps into first child a.rs.
    assert!(!m.apply_tree_horizontal_key(true));
    assert!(!m.is_dir_collapsed(false, "crates/textcrag/src"));
    assert!(m.apply_tree_horizontal_key(true));
    assert_eq!(m.selected_rel.as_deref(), Some("crates/textcrag/src/a.rs"));

    // ArrowLeft on a file jumps back up to its compacted parent folder.
    assert!(m.apply_tree_horizontal_key(false));
    assert_eq!(m.selected_dir, Some((false, "crates/textcrag/src".into())));
}

#[test]
fn grouped_ui_click_checkbox_collapse_context_menu_and_same_dir_in_both_sections() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let mut st = pane_with(|m| {
        m.sync_files(vec![
            make_entry("src/app.rs", FileVcsStatus::Modified),
            make_entry("src/lib.rs", FileVcsStatus::Modified),
            make_entry("src/new.rs", FileVcsStatus::Untracked),
        ]);
    });

    // Render grouped view with identical "src" folder under both Tracked and Untracked.
    let (out, _) = run_grouped_frame(&ctx, raw_with(vec![]), &mut st, true, true, &pal);
    let mut text_rects = Vec::new();
    collect_text_rects(&out.shapes, &mut text_rects);
    let mut src_rects: Vec<Rect> = text_rects
        .into_iter()
        .filter_map(|(t, r)| (t.trim() == "src").then_some(r))
        .collect();
    src_rects.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    assert_eq!(
        src_rects.len(),
        2,
        "expected separate `src` folder rows under Tracked and Untracked"
    );
    let tracked_src_r = src_rects[0];
    let untracked_src_r = src_rects[1];
    assert!(tracked_src_r.max.y < untracked_src_r.min.y);
    assert!(
        find_text_pos_exact(&out.shapes, "app.rs").is_some(),
        "grouped file row should show filename"
    );
    assert!(
        find_text_pos_exact(&out.shapes, "(2)").is_some(),
        "tracked src folder should show muted file count (2)"
    );
    assert!(
        find_text_pos_exact(&out.shapes, "(1)").is_some(),
        "untracked src folder should show muted file count (1)"
    );

    // Click the tracked `src` directory checkbox (to the left of the folder icon + label) -> unchecks tracked src without collapsing!
    let cb_sz = (14.0 * pal.m.scale).round();
    let chev_sz = (pal.m.icon_sz - 4.0).max(11.0);
    let cb_center_x = 10.0 + chev_sz + 4.0 + cb_sz * 0.5;
    let cb_pos = Pos2::new(cb_center_x, tracked_src_r.center().y);
    let _ = run_grouped_frame(
        &ctx,
        raw_with(click_at(cb_pos, PointerButton::Primary)),
        &mut st,
        true,
        true,
        &pal,
    );
    assert_eq!(st.dir_tri_state(false, "src"), TriState::Unchecked);
    assert!(!st.is_dir_collapsed(false, "src"));
    // Untracked `src` stays unaffected.
    assert_eq!(st.dir_tri_state(true, "src"), TriState::Unchecked);

    // Click on the folder label itself -> selects & collapses tracked `src`.
    let _ = run_grouped_frame(
        &ctx,
        raw_with(click_at(tracked_src_r.center(), PointerButton::Primary)),
        &mut st,
        true,
        true,
        &pal,
    );
    assert!(st.is_dir_collapsed(false, "src"));
    assert_eq!(st.selected_dir, Some((false, "src".into())));

    // Next frame hides app.rs & lib.rs while untracked new.rs remains visible!
    let (out_collapsed, _) = run_grouped_frame(&ctx, raw_with(vec![]), &mut st, true, true, &pal);
    assert!(find_text_pos_exact(&out_collapsed.shapes, "app.rs").is_none());
    assert!(find_text_pos_exact(&out_collapsed.shapes, "new.rs").is_some());

    // Enter on selected collapsed directory expands it again.
    let enter_ev = vec![Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }];
    let _ = run_grouped_frame(&ctx, raw_with(enter_ev), &mut st, true, true, &pal);
    assert!(!st.is_dir_collapsed(false, "src"));

    // Right-click tracked `src` folder -> next frame renders context menu -> "Show History" emits show_dir_git_history.
    let _ = run_grouped_frame(
        &ctx,
        raw_with(click_at(tracked_src_r.center(), PointerButton::Secondary)),
        &mut st,
        true,
        true,
        &pal,
    );
    let (out_menu, _) = run_grouped_frame(&ctx, raw_with(vec![]), &mut st, true, true, &pal);
    let hist_pos = find_text_pos_exact(&out_menu.shapes, "Show History")
        .expect("Show History should appear in tracked directory context menu");
    assert!(
        find_text_pos_exact(&out_menu.shapes, "Check Directory").is_some(),
        "Check Directory should appear when folder is unchecked"
    );
    let (_, hist_out) = run_grouped_frame(
        &ctx,
        raw_with(click_at(hist_pos, PointerButton::Primary)),
        &mut st,
        true,
        true,
        &pal,
    );
    assert_eq!(
        hist_out.show_dir_git_history,
        Some(PathBuf::from("/repo/src"))
    );

    // Narrow 160px panel renders cleanly without panicking or clipping folder selection.
    let narrow_raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(160.0, 400.0))),
        focused: true,
        ..Default::default()
    };
    let (narrow_out, _) = run_grouped_frame(&ctx, narrow_raw, &mut st, true, true, &pal);
    assert!(find_text_rect(&narrow_out, "src").is_some());
}

#[test]
fn grouped_commit_pane_virtualizes_large_nested_tree_via_show_rows() {
    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let entries: Vec<ChangedFileEntry> = (0..120)
        .map(|i| {
            let dir = format!("crates/pkg_{:02}/src", i / 4);
            make_entry(&format!("{dir}/file_{i:03}.rs"), FileVcsStatus::Modified)
        })
        .collect();
    let mut st = pane_with(|m| {
        m.sync_files(entries);
    });

    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 400.0))),
        focused: true,
        ..Default::default()
    };
    let (out, _) = run_grouped_frame(&ctx, raw, &mut st, true, true, &pal);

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
        "expected < 40 virtualized grouped file rows painted out of 120 in 400px viewport, got {painted_files}"
    );
}
