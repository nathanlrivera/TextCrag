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
                        open_req = show_navigation_bar(ui, root, active, &pal);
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
                    let _ = show_navigation_bar(ui, Some(&tmp), Some(&f1), &pal);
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
            let _ = show_navigation_bar(ui, Some(&tmp), Some(&f2), &pal);
        });
    });
    assert_eq!(nav_bar_is_dir_probes(), 6);

    let _ = std::fs::remove_dir_all(&tmp);
}
