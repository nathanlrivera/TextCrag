use super::super::bars::{nav_bar_is_dir_probes, reset_nav_bar_is_dir_probes};
use super::super::breadcrumbs::CachedBreadcrumbs;
use super::*;
use crag_core::ThemeKind;
use egui::{Event, RawInput, Rect};
use std::path::{Path, PathBuf};
#[test]
fn navigation_bar_breadcrumbs_dropdown_and_external_file() {
    let tmp = std::env::temp_dir().join(format!("textcrag_nav_test_{}", std::process::id()));
    let sub = tmp.join("src");
    let nested_dir = sub.join("nested");
    let _ = std::fs::create_dir_all(&nested_dir);
    let file_a = sub.join("main.rs");
    let file_b = sub.join("lib.rs");
    let _ = std::fs::write(&file_a, "fn main() {}\n");
    let _ = std::fs::write(&file_b, "pub fn lib() {}\n");

    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 400.0));
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);

    let run_nav = |events: Vec<Event>,
                   root: Option<&Path>,
                   active: Option<&Path>|
     -> (Option<PathBuf>, egui::FullOutput) {
        let mut open_req = None;
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::Panel::top("nav")
                    .exact_size(pal.m.nav_bar_h)
                    .show(ui, |ui| {
                        open_req = show_navigation_bar(ui, root, active, &pal).open_file;
                    });
            },
        ));
        (open_req, out)
    };

    // 1. project_root = None with active_file = Some(...)
    let _ = run_nav(vec![], None, Some(&file_a));

    // 2. project_root = Some(...) with active_file = None
    let _ = run_nav(vec![], Some(&tmp), None);

    // 3. Regression: active_file outside project_root should NOT produce blank breadcrumb labels
    let external = PathBuf::from(if cfg!(windows) {
        r"C:\outside_folder\scratch.txt"
    } else {
        "/outside_folder/scratch.txt"
    });
    let (_, ext_out) = run_nav(vec![], Some(&tmp), Some(&external));
    let ext_texts = collect_all_texts(&ext_out.shapes);
    assert!(ext_texts.iter().any(|t| t == "scratch.txt"));
    assert!(!ext_texts.iter().any(String::is_empty));

    // 4. Normal file inside project_root: click "src" breadcrumb dropdown -> click "lib.rs" -> returns Some(file_b)
    let (_, out0) = run_nav(vec![], Some(&tmp), Some(&file_a));
    let src_pos = find_text_center(&out0.shapes, "src").expect("src breadcrumb");
    let _ = run_nav(
        vec![Event::PointerMoved(src_pos)],
        Some(&tmp),
        Some(&file_a),
    );
    let _ = run_nav(click_at(src_pos), Some(&tmp), Some(&file_a));
    let (_, drop_out) = run_nav(vec![], Some(&tmp), Some(&file_a));
    let lib_pos =
        find_text_center(&drop_out.shapes, "lib.rs").expect("lib.rs in breadcrumb dropdown");
    let (opened, _) = run_nav(click_at(lib_pos), Some(&tmp), Some(&file_a));
    assert_eq!(opened, Some(file_b.clone()));
    let _ = run_nav(vec![], Some(&tmp), Some(&file_a));

    // Open dropdown again and click nested directory (closes menu without returning file)
    let _ = run_nav(click_at(src_pos), Some(&tmp), Some(&file_a));
    let (_, drop_out2) = run_nav(vec![], Some(&tmp), Some(&file_a));
    let nested_pos = find_text_center(&drop_out2.shapes, "nested").expect("nested dir in dropdown");
    let (opened_dir, _) = run_nav(click_at(nested_pos), Some(&tmp), Some(&file_a));
    assert_eq!(opened_dir, None);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn navigation_bar_caches_breadcrumb_is_dir_probes_across_frames() {
    let tmp = std::env::temp_dir().join(format!("textcrag_nav_cache_{}", std::process::id()));
    let sub = tmp.join("src");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&sub).unwrap();
    let f1 = sub.join("alpha.rs");
    let f2 = sub.join("beta.rs");
    std::fs::write(&f1, "fn a() {}\n").unwrap();
    std::fs::write(&f2, "fn b() {}\n").unwrap();

    // Pure CachedBreadcrumbs builder test
    let mut pure_calls = 0usize;
    let built = CachedBreadcrumbs::build(&tmp, Some(&f1), |p| {
        pure_calls += 1;
        p.is_dir()
    });
    assert_eq!(pure_calls, 3); // root, src, alpha.rs
    assert_eq!(built.segments.len(), 3);
    assert!(built.segments[0].is_dir);
    assert!(built.segments[1].is_dir);
    assert!(!built.segments[2].is_dir);
    assert!(built.matches(&tmp, Some(&f1)));
    assert!(!built.matches(&tmp, Some(&f2)));

    // Render 5 steady-state frames for f1 -> is_dir probes happen ONLY on frame 1
    let ctx = crate::test_support::make_ctx();
    let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0);
    reset_nav_bar_is_dir_probes();
    for _ in 0..5 {
        let _ =
            crate::test_support::run_frame_ui(&ctx, crate::test_support::raw_input(vec![]), |ui| {
                egui::Panel::top("nav_cache_test").show(ui, |ui| {
                    let _ = show_navigation_bar(ui, Some(&tmp), Some(&f1), &pal).open_file;
                });
            });
    }
    let after_f1 = nav_bar_is_dir_probes();
    assert_eq!(
        after_f1, 3,
        "steady-state frames must reuse cached breadcrumb is_dir flags (got {after_f1} probes)"
    );

    // Switching active_file invalidates cache and probes once for the new path
    let _ = crate::test_support::run_frame_ui(&ctx, crate::test_support::raw_input(vec![]), |ui| {
        egui::Panel::top("nav_cache_test").show(ui, |ui| {
            let _ = show_navigation_bar(ui, Some(&tmp), Some(&f2), &pal).open_file;
        });
    });
    assert_eq!(nav_bar_is_dir_probes(), 6);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn navigation_bar_dual_popups_dir_dropdown_and_context_menus() {
    let tmp = std::env::temp_dir().join(format!("textcrag_nav_ctx_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let sub = tmp.join("src");
    std::fs::create_dir_all(&sub).unwrap();
    let file_a = sub.join("main.rs");
    let file_b = sub.join("lib.rs");
    std::fs::write(&file_a, "fn main() {}\n").unwrap();
    std::fs::write(&file_b, "pub fn lib() {}\n").unwrap();

    let ctx = crate::theme::test_egui_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 500.0));
    let pal = ThemePalette::for_theme(ThemeKind::GraphiteSlate, 15.0);

    let run = |events: Vec<Event>| -> (NavBarAction, egui::FullOutput) {
        let mut act = NavBarAction::default();
        let out = crate::test_support::discard_textures(ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::Panel::top("nav_ctx_test")
                    .exact_size(pal.m.nav_bar_h)
                    .show(ui, |ui| {
                        act = show_navigation_bar(ui, Some(&tmp), Some(&file_a), &pal);
                    });
            },
        ));
        (act, out)
    };

    let (_, f0) = run(vec![]);
    let src_pos = find_text_center(&f0.shapes, "src").expect("src breadcrumb");
    let main_pos = find_text_center(&f0.shapes, "main.rs").expect("main.rs breadcrumb");

    // 1. Right-click directory pill opens context menu (NOT sibling dropdown).
    let _ = run(crate::test_support::right_click_at(src_pos));
    let (_, dir_menu) = run(vec![]);
    let dir_texts = collect_all_texts(&dir_menu.shapes);
    assert!(dir_texts.iter().any(|t| t == "Copy Path"));
    assert!(dir_texts.iter().any(|t| t == "Copy Relative Path"));
    assert!(dir_texts.iter().any(|t| t == "Find in Folder..."));
    assert!(dir_texts.iter().any(|t| t == "New File..."));
    assert!(dir_texts.iter().any(|t| t == "Open in Terminal"));
    assert!(!dir_texts.iter().any(|t| t == "lib.rs"));

    let find_pos = find_text_center(&dir_menu.shapes, "Find in Folder...").unwrap();
    let (act_find, _) = run(click_at(find_pos));
    assert_eq!(act_find.find_in_folder, Some(sub.clone()));

    // 2. Left-click directory pill still opens sibling dropdown.
    let _ = run(click_at(src_pos));
    let (_, drop_out) = run(vec![]);
    assert!(
        find_text_center(&drop_out.shapes, "lib.rs").is_some(),
        "left-click on dir breadcrumb must still open sibling dropdown"
    );

    // 3. Right-click file leaf opens file context menu without folder-only items.
    let _ = run(crate::test_support::right_click_at(main_pos));
    let (_, file_menu) = run(vec![]);
    let file_texts = collect_all_texts(&file_menu.shapes);
    assert!(file_texts.iter().any(|t| t == "Copy Relative Path"));
    assert!(file_texts.iter().any(|t| t == "Reveal in Project Panel"));
    assert!(!file_texts.iter().any(|t| t == "Find in Folder..."));
    assert!(!file_texts.iter().any(|t| t == "Open in Terminal"));

    let rel_pos = find_text_center(&file_menu.shapes, "Copy Relative Path").unwrap();
    let (act_rel, _) = run(click_at(rel_pos));
    assert_eq!(
        act_rel.copy_path,
        Some((
            file_a.clone(),
            crate::platform_shell::CopyPathKind::Relative
        ))
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
