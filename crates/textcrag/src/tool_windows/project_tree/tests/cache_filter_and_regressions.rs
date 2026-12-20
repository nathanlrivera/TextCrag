use super::super::model::{
    is_ignored_dir_name, validate_non_existing_target, TreeModel, TreeNavKey,
};
use super::*;
use crate::test_support::make_ctx;
use crag_core::ThemeKind;
use std::fs;
use std::sync::Arc;

#[test]
fn project_tree_dir_cache_hits_and_invalidates_on_sort_and_mutations() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let tmp = TestTempDir::new("dir_cache");
    let root = tmp.path();
    fs::write(root.join("alpha.txt"), "a").unwrap();
    fs::write(root.join("beta.rs"), "b").unwrap();

    let vcs = HashMap::new();
    let mut st = ProjectTreeState::default();
    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: true,
        keymap: test_keymap(),
        pal: &pal,
    };

    // First frame populates cache
    let canon_root = crag_core::canonicalize_loose(root);
    let (out1, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert!(find_text_pos(&out1, "alpha.txt").is_some());
    let cached_first = st.model.dir_cache_entry(&canon_root).expect("root cached");

    // Second frame within 500ms reuses exact Arc without re-scanning disk
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let cached_second = st.model.dir_cache_entry(&canon_root).expect("root cached");
    assert!(Arc::ptr_eq(&cached_first, &cached_second));

    // Toggling sort_by_type invalidates cache immediately
    st.sort_by_type = true;
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let cached_sorted = st
        .model
        .dir_cache_entry(&canon_root)
        .expect("root re-cached");
    assert!(!Arc::ptr_eq(&cached_second, &cached_sorted));

    // Confirming NewFile modal invalidates cache immediately so next frame renders new file
    st.file_op_modal = Some(FileOpModal::NewFile {
        parent_dir: root.to_path_buf(),
        name: "fresh.md".into(),
    });
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Enter, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );
    assert!(st.model.dir_cache_is_empty());
    let (out_after, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert!(find_text_pos(&out_after, "fresh.md").is_some());
}

#[test]
fn project_tree_sort_tiebreak_deep_filter_unfocused_dir_ctrl_clicks_and_root_menu() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::LimestoneLight, 15.0);
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let vcs = HashMap::new();

    // Create two files with identical extensions (exercises sort_by_type tie-breaker),
    // multi-subdir hierarchy (exercises dir_has_quick_filter_match on subdirs), and >12 deep chain.
    let f_a = root.join("a.rs");
    let f_b = root.join("b.rs");
    fs::write(&f_a, "fn a() {}").unwrap();
    fs::write(&f_b, "fn b() {}").unwrap();

    let parent = root.join("parent");
    let sub_match = parent.join("sub_match");
    let sub_other = parent.join("sub_other");
    fs::create_dir_all(&sub_match).unwrap();
    fs::create_dir_all(&sub_other).unwrap();
    fs::write(sub_match.join("deep_leaf.rs"), "").unwrap();
    fs::write(sub_other.join("other.rs"), "").unwrap();

    let mut deep_chain = root.join("depth_root");
    for i in 0..14 {
        deep_chain = deep_chain.join(format!("d{i}"));
    }
    fs::create_dir_all(&deep_chain).unwrap();
    fs::write(deep_chain.join("bottom.rs"), "").unwrap();

    // active_target_dir: selected path without parent falls back to project_root
    let mut st = ProjectTreeState {
        selected: vec![PathBuf::new()],
        ..Default::default()
    };
    assert_eq!(
        st.active_target_dir(Some(root)),
        Some(crag_core::canonicalize_loose(root))
    );
    st.selected.clear();

    // Non-existent root & empty-path root exercise read_dir Err fallback & file_name None fallback
    let missing_root = root.join("does_not_exist");
    let _ = run_tree_frame(
        &ctx,
        raw_with(vec![]),
        &mut st,
        &ProjectTreeContext {
            focused: false,
            project_root: Some(&missing_root),
            git_workdir: None,
            vcs_statuses: &vcs,
            compact_dirs: false,
            keymap: test_keymap(),
            pal: &pal,
        },
    );
    let _ = run_tree_frame(
        &ctx,
        raw_with(vec![]),
        &mut st,
        &ProjectTreeContext {
            focused: false,
            project_root: Some(Path::new("")),
            git_workdir: None,
            vcs_statuses: &vcs,
            compact_dirs: false,
            keymap: test_keymap(),
            pal: &pal,
        },
    );

    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: false,
        keymap: test_keymap(),
        pal: &pal,
    };

    // sort_by_type with same extension (`a.rs`, `b.rs`)
    st.sort_by_type = true;
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    st.sort_by_type = false;

    // Quick filter matching a nested directory name directly & matching a file inside nested subdir
    st.quick_filter.query = "sub_match".into();
    let (out_sub, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert!(find_text_pos(&out_sub, "sub_match").is_some());

    st.quick_filter.query = "deep_leaf".into();
    let (out_leaf, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert!(find_text_pos(&out_leaf, "deep_leaf.rs").is_some());

    // Quick filter traversing past depth > 12 returns false safely
    st.quick_filter.query = "zzznomatch".into();
    let (out_deep, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert!(find_text_pos(&out_deep, "bottom.rs").is_none());
    st.quick_filter.query.clear();

    // Unfocused selected directory row renders with tree_sel_unfocused
    st.expanded.insert(parent.clone());
    st.selected = vec![parent.clone()];
    let _ = run_tree_frame(
        &ctx,
        raw_with(vec![]),
        &mut st,
        &ProjectTreeContext {
            focused: false,
            ..tctx
        },
    );

    // Ctrl+click a different directory pushes it onto `selected`
    let canon_parent = crag_core::canonicalize_loose(&parent);
    let canon_sub_match = crag_core::canonicalize_loose(&sub_match);
    st.expanded.insert(canon_parent.clone());
    st.selected = vec![canon_parent.clone()];
    let (out_dirs, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let sub_pos = find_text_pos(&out_dirs, "sub_match").expect("sub_match row");
    let ctrl_dir = raw_with(click_at(
        sub_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::CTRL,
    ));
    let _ = run_tree_frame(&ctx, ctrl_dir, &mut st, &tctx);
    assert!(st.selected.contains(&canon_parent));
    assert!(st.selected.contains(&canon_sub_match));

    // Ctrl+click toggles an already-selected file OFF, and a second Ctrl+click re-selects it
    // without duplicates.
    let canon_a = crag_core::canonicalize_loose(&f_a);
    st.selected = vec![canon_a.clone()];
    let (out_files, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let a_pos = find_text_pos(&out_files, "a.rs").expect("a.rs row");
    let ctrl_file = raw_with(click_at(
        a_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::CTRL,
    ));
    let _ = run_tree_frame(&ctx, ctrl_file, &mut st, &tctx);
    assert!(
        st.selected.is_empty(),
        "Ctrl+click on an already-selected file must toggle it off"
    );
    let ctrl_file_again = raw_with(click_at(
        a_pos,
        egui::PointerButton::Primary,
        egui::Modifiers::CTRL,
    ));
    let _ = run_tree_frame(&ctx, ctrl_file_again, &mut st, &tctx);
    assert_eq!(st.selected, vec![canon_a]);

    // Right-click on the root directory row (depth == 0) omits Rename/Delete
    let root_name = root.file_name().unwrap().to_string_lossy().into_owned();
    let root_pos = find_text_pos(&out_files, &root_name).expect("root dir row");
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            root_pos,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    let (out_root_cm, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert!(find_text_pos(&out_root_cm, "New File...").is_some());
    assert!(find_text_pos(&out_root_cm, "Rename...").is_none());
}

#[test]
fn arrow_right_expands_and_descends_with_explicit_case_alias_project_root() {
    let ctx = make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    let tmp = TestTempDir::new("tree_case_alias");
    let root = tmp.path();
    let sub_dir = root.join("AliasSub");
    let child_file = sub_dir.join("child.txt");
    fs::create_dir_all(&sub_dir).unwrap();
    fs::write(&child_file, "hello").unwrap();

    let mut roots_to_test = vec![sub_dir.join("..")];
    let flipped_str: String = root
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
    let flipped_root = PathBuf::from(flipped_str);
    let same_case_alias = flipped_root != root
        && fs::canonicalize(root).ok().is_some()
        && fs::canonicalize(root).ok() == fs::canonicalize(&flipped_root).ok();
    if same_case_alias {
        roots_to_test.push(flipped_root);
    }

    for alias_root in roots_to_test {
        let vcs = HashMap::new();
        let mut st = ProjectTreeState::default();
        st.expanded.insert(alias_root.clone());
        st.selected = vec![crag_core::canonicalize_loose(&sub_dir)];

        let tctx = ProjectTreeContext {
            focused: true,
            project_root: Some(&alias_root),
            git_workdir: None,
            vcs_statuses: &vcs,
            compact_dirs: false,
            keymap: test_keymap(),
            pal: &pal,
        };

        // Frame 1: ensure cached flat rows are built and collapsed sub_dir is selected
        let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
        // ArrowRight 1: expands AliasSub (which stays collapsed initially)
        let _ = run_tree_frame(
            &ctx,
            raw_with(key_event(Key::ArrowRight, egui::Modifiers::NONE)),
            &mut st,
            &tctx,
        );
        assert!(
            st.expanded
                .contains(&crag_core::canonicalize_loose(&sub_dir)),
            "ArrowRight must expand canonicalized directory under aliased root {alias_root:?}"
        );

        // ArrowRight 2: descends into first child (`child.txt`)
        let _ = run_tree_frame(
            &ctx,
            raw_with(key_event(Key::ArrowRight, egui::Modifiers::NONE)),
            &mut st,
            &tctx,
        );
        assert_eq!(
            st.selected,
            vec![crag_core::canonicalize_loose(&child_file)],
            "Second ArrowRight must descend into child under aliased root {alias_root:?}"
        );
    }
}

#[test]
fn tree_model_pure_compact_collapse_filter_memo_and_keyboard_nav() {
    let tmp = TestTempDir::new("pure_model");
    let root = tmp.path();
    let chain = root.join("a").join("b").join("c");
    fs::create_dir_all(&chain).unwrap();
    let leaf = chain.join("target_leaf.rs");
    let root_file = root.join("main.rs");
    fs::write(&leaf, "fn main() {}").unwrap();
    fs::write(&root_file, "fn root() {}").unwrap();

    assert!(is_ignored_dir_name(".git"));
    assert!(is_ignored_dir_name("target"));
    assert!(is_ignored_dir_name("node_modules"));
    assert!(!is_ignored_dir_name("src"));
    assert!(validate_non_existing_target(&root_file).is_err());
    assert!(validate_non_existing_target(&root.join("fresh.rs")).is_ok());

    let mut model = TreeModel::default();
    let canon_root = model.sync_cache(Some(root), false).expect("canon root");
    let mut expanded = HashSet::from([canon_root.clone()]);
    let mut selected = Vec::new();

    let empty_filter = QuickFilterState::default();
    let leaf_filter = QuickFilterState {
        query: "target_leaf".into(),
        match_cursor: 0,
    };

    // Compact folder collapse merges `a/b/c` into a single row.
    model.build_visible_rows(&canon_root, &expanded, true, false, &empty_filter);
    let labels: Vec<&str> = model
        .visible_rows()
        .iter()
        .map(|r| r.label.as_str())
        .collect();
    assert!(labels.contains(&"a/b/c"));
    assert!(labels.contains(&"main.rs"));

    // Quick-filter memoization populates per-(generation, query) cache and clears on invalidation.
    model.build_visible_rows(&canon_root, &expanded, true, false, &leaf_filter);
    assert!(model.any_visible_match());
    assert!(model.filter_memo_len() > 0);
    assert!(model
        .visible_rows()
        .iter()
        .any(|r| r.label == "target_leaf.rs"));
    assert!(!model.visible_rows().iter().any(|r| r.label == "main.rs"));

    model.invalidate();
    assert_eq!(model.filter_memo_len(), 0);
    assert!(model.dir_cache_is_empty());

    // Pure keyboard navigation transitions without egui.
    let canon_root = model.sync_cache(Some(root), false).expect("canon root");
    model.build_visible_rows(&canon_root, &expanded, true, false, &empty_filter);
    let out1 = model.apply_nav_key(
        TreeNavKey::ArrowDown,
        Some(&canon_root),
        &mut selected,
        &mut expanded,
    );
    assert!(out1.nav_scroll_needed);
    assert_eq!(selected, vec![canon_root.clone()]);

    let _ = model.apply_nav_key(
        TreeNavKey::ArrowDown,
        Some(&canon_root),
        &mut selected,
        &mut expanded,
    );
    let canon_chain = crag_core::canonicalize_loose(&chain);
    assert_eq!(selected, vec![canon_chain.clone()]);

    // ArrowRight expands compact dir `a/b/c`; rebuild rows; ArrowRight descends to `target_leaf.rs`.
    let _ = model.apply_nav_key(
        TreeNavKey::ArrowRight,
        Some(&canon_root),
        &mut selected,
        &mut expanded,
    );
    assert!(expanded.contains(&canon_chain));
    model.build_visible_rows(&canon_root, &expanded, true, false, &empty_filter);
    let _ = model.apply_nav_key(
        TreeNavKey::ArrowRight,
        Some(&canon_root),
        &mut selected,
        &mut expanded,
    );
    let canon_leaf = crag_core::canonicalize_loose(&leaf);
    assert_eq!(selected, vec![canon_leaf.clone()]);

    // Enter on file row emits open_file + focus_editor.
    let open_out = model.apply_nav_key(
        TreeNavKey::Enter,
        Some(&canon_root),
        &mut selected,
        &mut expanded,
    );
    assert_eq!(open_out.open_file, Some(canon_leaf));
    assert!(open_out.focus_editor);
}

#[test]
fn right_click_unselected_file_shows_single_file_context_menu_on_frame_one_and_uses_live_shortcuts()
{
    let tmp = TestTempDir::new("rc_frame1");
    let root = tmp.path();
    let f_a = root.join("alpha.rs");
    let f_b = root.join("beta.rs");
    let f_c = root.join("gamma.rs");
    fs::write(&f_a, "fn a() {}\n").unwrap();
    fs::write(&f_b, "fn b() {}\n").unwrap();
    fs::write(&f_c, "fn c() {}\n").unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
    let vcs = HashMap::new();
    let mut overrides = HashMap::new();
    overrides.insert("NewFile".into(), "Ctrl+Alt+N".into());
    overrides.insert("CompareFiles".into(), "Ctrl+Alt+D".into());
    let custom_km = KeymapRegistry::from_preset(KeymapPreset::Standard, &overrides);

    let mut st = ProjectTreeState::default();
    let canon_a = crag_core::canonicalize_loose(&f_a);
    let canon_b = crag_core::canonicalize_loose(&f_b);
    let canon_c = crag_core::canonicalize_loose(&f_c);
    st.selected = vec![canon_a.clone(), canon_b.clone()];

    let tctx = ProjectTreeContext {
        focused: true,
        project_root: Some(root),
        git_workdir: None,
        vcs_statuses: &vcs,
        compact_dirs: false,
        keymap: &custom_km,
        pal: &pal,
    };

    // Prime layout so we have exact row coordinates for alpha.rs, gamma.rs, and root folder
    let (f0, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let gamma_pos = find_text_pos(&f0, "gamma.rs").expect("gamma.rs row");
    let alpha_pos = find_text_pos(&f0, "alpha.rs").expect("alpha.rs row");

    // Warm gamma.rs's context-menu Area once and close it so egui caches its geometry (skipping
    // the initial sizing pass on the next right-click, which exposes any Frame-1 stale selection).
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            gamma_pos,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Escape, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );

    // 1. Frame 1 right-click on unselected `gamma.rs` while `[alpha.rs, beta.rs]` are selected:
    //    must IMMEDIATELY render "Compare File with Editor" (NOT "Compare Selected Files")!
    st.selected = vec![canon_a.clone(), canon_b.clone()];
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let (_f_rc_c, _) = run_tree_frame(
        &ctx,
        raw_with(click_at(
            gamma_pos,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    assert_eq!(st.selected, vec![canon_c]);
    let (f_rc_c_visible, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert!(
        find_text_pos(&f_rc_c_visible, "Compare File with Editor").is_some(),
        "Frame 1 right-clicking unselected file C must show 'Compare File with Editor'"
    );
    assert!(
        find_text_pos(&f_rc_c_visible, "Compare Selected Files").is_none(),
        "Frame 1 right-clicking unselected file C must NOT show stale 'Compare Selected Files'"
    );
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Escape, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );

    // 2. Right-click selected `alpha.rs` while `[alpha.rs, beta.rs]` are selected:
    //    must show "Compare Selected Files" with live custom shortcut `Ctrl+Alt+D` (not hardcoded Ctrl+D)
    st.selected = vec![canon_a, canon_b];
    let _ = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            alpha_pos,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    let (f_rc_a, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert!(find_text_pos(&f_rc_a, "Compare Selected Files").is_some());
    assert!(
        find_text_pos(&f_rc_a, "Ctrl+Alt+D").is_some(),
        "Compare Selected Files must render live shortcut from KeymapRegistry"
    );
    let _ = run_tree_frame(
        &ctx,
        raw_with(key_event(Key::Escape, egui::Modifiers::NONE)),
        &mut st,
        &tctx,
    );

    // 3. Right-click root directory -> "New File..." shows live custom shortcut `Ctrl+Alt+N` (never hardcoded Alt+Insert)
    let root_name = root.file_name().unwrap().to_string_lossy().into_owned();
    let root_pos = find_text_pos(&f0, &root_name).expect("root dir row");
    let _ = run_tree_frame(
        &ctx,
        raw_with(click_at(
            root_pos,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
        )),
        &mut st,
        &tctx,
    );
    let (f_rc_dir, _) = run_tree_frame(&ctx, raw_with(vec![]), &mut st, &tctx);
    assert!(find_text_pos(&f_rc_dir, "New File...").is_some());
    assert!(
        find_text_pos(&f_rc_dir, "Ctrl+Alt+N").is_some(),
        "New File... must render live shortcut from KeymapRegistry"
    );
    assert!(
        find_text_pos(&f_rc_dir, "Alt+Insert").is_none(),
        "New File... must never hardcode Alt+Insert"
    );
}

#[test]
fn tree_model_build_visible_rows_caches_steady_state_and_invalidates_on_key_changes() {
    let tmp = TestTempDir::new("rows_cache");
    let root = tmp.path();
    let sub = root.join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::write(root.join("top.txt"), "t").unwrap();
    fs::write(sub.join("inner.txt"), "i").unwrap();

    let mut model = TreeModel::default();
    let canon_root = model.sync_cache(Some(root), false).unwrap();
    let mut expanded = HashSet::new();
    expanded.insert(canon_root.clone());
    let mut filter = QuickFilterState::default();

    model.build_visible_rows(&canon_root, &expanded, false, false, &filter);
    assert_eq!(model.visible_rows().len(), 3); // root, sub, top.txt

    // Create a brand new file on disk within the same cache epoch: steady-state cache hit
    // keeps the cached `visible_rows` until expanded/filter/invalidate changes.
    fs::write(root.join("late.txt"), "l").unwrap();
    model.build_visible_rows(&canon_root, &expanded, false, false, &filter);
    assert_eq!(model.visible_rows().len(), 3);

    // Expanding `sub` changes `expanded` key -> rebuilds visible rows cleanly.
    expanded.insert(sub.clone());
    model.build_visible_rows(&canon_root, &expanded, false, false, &filter);
    assert_eq!(model.visible_rows().len(), 4);

    // Query change invalidates -> only matching entries appear.
    filter.query = "inner".into();
    model.build_visible_rows(&canon_root, &expanded, false, false, &filter);
    assert_eq!(model.visible_rows().len(), 3); // root, sub, inner.txt

    // Explicit `invalidate()` clears dir + visible_rows caches so `late.txt` appears.
    filter.clear();
    model.invalidate();
    let canon_root = model.sync_cache(Some(root), false).unwrap();
    model.build_visible_rows(&canon_root, &expanded, false, false, &filter);
    assert_eq!(model.visible_rows().len(), 5);
}
