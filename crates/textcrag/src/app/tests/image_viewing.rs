use super::harness::*;
use crate::app::TextCragApp;
use crate::widgets::image_viewer::{ImageLoadState, SvgViewMode};
use crag_core::{ActionId, CaretSet, SessionState, SESSION_SCHEMA_VERSION};
use crag_vcs::PartialCommitFile;
use image::{ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

fn write_png(path: &Path, w: u32, h: u32, color: [u8; 4]) {
    let img = RgbaImage::from_pixel(w, h, Rgba(color));
    let mut buf = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut buf, ImageFormat::Png)
        .unwrap();
    std::fs::write(path, buf.into_inner()).unwrap();
}

fn write_animated_gif(path: &Path, frames: usize) {
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame};

    let mut bytes = Vec::new();
    {
        let mut enc = GifEncoder::new(&mut bytes);
        enc.set_repeat(Repeat::Infinite).unwrap();
        for i in 0..frames {
            let rgba = RgbaImage::from_pixel(10, 8, Rgba([(i * 90) as u8, 120, 220, 255]));
            let frame = Frame::from_parts(rgba, 0, 0, Delay::from_numer_denom_ms(60, 1));
            enc.encode_frame(frame).unwrap();
        }
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn raster_and_animated_gif_tabs_decode_settle_pause_when_unfocused_and_copy() {
    let dir = tempfile::tempdir().unwrap();
    let png_path = dir.path().join("hero.png");
    let gif_path = dir.path().join("spinner.gif");
    write_png(&png_path, 24, 18, [40, 120, 240, 255]);
    write_animated_gif(&gif_path, 3);

    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_file_at(&png_path, None, None);

    let png_bid = app.active_buffer_id().expect("png buffer open");
    // Render up to 5 frames for initial egui layout settling, then verify 2 consecutive idle frames.
    let mut settled_count = 0usize;
    let mut last_delay = Duration::ZERO;
    for _ in 0..6 {
        let out = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
        last_delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        if last_delay > Duration::ZERO {
            settled_count += 1;
            if settled_count >= 2 {
                break;
            }
        } else {
            settled_count = 0;
        }
    }
    assert!(
        settled_count >= 2,
        "static PNG viewer must settle to positive repaint_delay, got {last_delay:?} (causes: {:?})",
        ctx.repaint_causes()
    );

    let entry = app
        .workspace
        .image_cache
        .entries
        .get(&png_bid)
        .expect("png decoded entry");
    match &entry.state {
        ImageLoadState::Ready(asset) => {
            assert_eq!((asset.natural_width, asset.natural_height), (24, 18));
            assert_eq!(asset.frames.len(), 1);
        }
        other => panic!("expected Ready PNG asset, got {other:?}"),
    }

    // ActionId::Copy on a pure raster image tab copies the image dimensions
    app.execute_action(&ctx, ActionId::Copy);
    assert_eq!(app.runtime.last_copied_image_dims, Some((24, 18)));
    assert!(
        app.runtime.status_msg.contains("24 x 18"),
        "expected status message confirming image copy, got {:?}",
        app.runtime.status_msg
    );

    // Open animated GIF: schedules positive frame timer when focused, pauses when unfocused
    app.open_file_at(&gif_path, None, None);
    let gif_bid = app.active_buffer_id().expect("gif buffer open");
    let mut focused_raw = make_raw(1200.0, 800.0);
    focused_raw.focused = true;
    let _ = run_frame(&ctx, &mut app, focused_raw.clone());
    let out_anim = run_frame(&ctx, &mut app, focused_raw);
    let anim_delay = out_anim.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    assert!(
        anim_delay > Duration::ZERO && anim_delay <= Duration::from_secs(1),
        "focused animated GIF should schedule bounded positive repaint timer, got {anim_delay:?}"
    );
    match &app
        .workspace
        .image_cache
        .entries
        .get(&gif_bid)
        .unwrap()
        .state
    {
        ImageLoadState::Ready(asset) => assert_eq!(asset.frames.len(), 3),
        other => panic!("expected Ready GIF asset, got {other:?}"),
    }

    // Unfocused window must pause animation frame timer repaints
    let mut unfocused_raw = make_raw(1200.0, 800.0);
    unfocused_raw.focused = false;
    let _ = run_frame(&ctx, &mut app, unfocused_raw);
    let tab = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .unwrap()
        .active_tab()
        .unwrap();
    assert!(
        tab.view.image_view.last_frame_instant.is_none(),
        "animation clock should pause when window is unfocused"
    );
}

#[test]
fn svg_defaults_to_preview_live_updates_in_split_and_auto_switches_to_code_on_line_jump() {
    let dir = tempfile::tempdir().unwrap();
    let svg_path = dir.path().join("badge.svg");
    std::fs::write(
        &svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50">
  <rect width="100" height="50" fill="#4a88c7"/>
</svg>
"##,
    )
    .unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_file_at(&svg_path, None, None);
    let bid = app.active_buffer_id().unwrap();
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));

    // Default SVG mode is Preview and decoded size is 100x50
    let mode = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .unwrap()
        .active_tab()
        .unwrap()
        .view
        .image_view
        .svg_mode;
    assert_eq!(mode, SvgViewMode::Preview);
    match &app.workspace.image_cache.entries.get(&bid).unwrap().state {
        ImageLoadState::Ready(asset) => {
            assert_eq!((asset.natural_width, asset.natural_height), (100, 50));
        }
        other => panic!("expected Ready SVG asset, got {other:?}"),
    }

    // Text-mutating actions in Preview mode must NOT silently mutate the hidden XML buffer
    app.execute_action(&ctx, ActionId::DeleteLine);
    assert!(
        !app.workspace.vfs.get(bid).unwrap().is_dirty(),
        "DeleteLine must not mutate hidden XML while in SVG Preview mode"
    );

    // Switch to Split mode and edit XML in memory (unsaved): preview live-updates to 200x80
    app.workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .unwrap()
        .active_tab_mut()
        .unwrap()
        .view
        .image_view
        .svg_mode = SvgViewMode::Split;
    let mut carets = CaretSet::single(0);
    app.workspace.vfs.get_mut(bid).unwrap().replace_all_text(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="80">
  <rect width="200" height="80" fill="#ff6600"/>
</svg>
"##,
        &mut carets,
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    match &app.workspace.image_cache.entries.get(&bid).unwrap().state {
        ImageLoadState::Ready(asset) => {
            assert_eq!((asset.natural_width, asset.natural_height), (200, 80));
        }
        other => panic!("expected live-updated Ready SVG asset, got {other:?}"),
    }

    // Switch back to Preview, then trigger FindInFile -> auto-switches to Code
    app.workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .unwrap()
        .active_tab_mut()
        .unwrap()
        .view
        .image_view
        .svg_mode = SvgViewMode::Preview;
    app.execute_action(&ctx, ActionId::FindInFile);
    assert_eq!(
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap()
            .view
            .image_view
            .svg_mode,
        SvgViewMode::Code
    );

    // Switch back to Preview, then open_file_at with Some(line) -> auto-switches to Code
    app.workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .unwrap()
        .active_tab_mut()
        .unwrap()
        .view
        .image_view
        .svg_mode = SvgViewMode::Preview;
    app.open_file_at(&svg_path, Some(1), Some(2));
    assert_eq!(
        app.workspace
            .splits
            .find_group(app.workspace.active_group_id)
            .unwrap()
            .active_tab()
            .unwrap()
            .view
            .image_view
            .svg_mode,
        SvgViewMode::Code
    );
}

#[test]
fn live_disk_reload_and_session_roundtrip_preserve_image_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let png_path = dir.path().join("asset.png");
    let svg_path = dir.path().join("icon.svg");
    write_png(&png_path, 16, 16, [10, 200, 10, 255]);
    std::fs::write(
        &svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle cx="16" cy="16" r="12" fill="#fff"/></svg>"##,
    )
    .unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_file_at(&png_path, None, None);
    let png_bid = app.active_buffer_id().unwrap();
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    match &app
        .workspace
        .image_cache
        .entries
        .get(&png_bid)
        .unwrap()
        .state
    {
        ImageLoadState::Ready(asset) => {
            assert_eq!((asset.natural_width, asset.natural_height), (16, 16));
        }
        other => panic!("expected 16x16 PNG, got {other:?}"),
    }

    // Overwrite PNG on disk with new dimensions and trigger watcher event
    write_png(&png_path, 48, 32, [220, 40, 40, 255]);
    app.workspace.vfs.notify_fs_path_changed(png_path.clone());
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    match &app
        .workspace
        .image_cache
        .entries
        .get(&png_bid)
        .unwrap()
        .state
    {
        ImageLoadState::Ready(asset) => {
            assert_eq!((asset.natural_width, asset.natural_height), (48, 32));
        }
        other => panic!("expected reloaded 48x32 PNG, got {other:?}"),
    }

    // Open SVG alongside PNG and verify SessionState (v1) roundtrip
    app.open_file_at(&svg_path, None, None);
    let session_path = dir.path().join("session.json");
    let state = app.capture_session();
    assert_eq!(state.version, SESSION_SCHEMA_VERSION);
    state.save_to_path(&session_path).unwrap();

    let loaded = SessionState::load_from_path(&session_path).expect("load session");
    let mut restored = TextCragApp::new(None, None, None, true);
    restored.restore_session(loaded);
    let _ = run_frame(&ctx, &mut restored, make_raw(1200.0, 800.0));
    let open_paths: Vec<_> = restored
        .workspace
        .vfs
        .iter()
        .filter_map(|(_, b)| b.path.clone())
        .collect();
    assert_eq!(open_paths.len(), 2);
}

#[test]
fn git_visual_image_diffs_and_svg_diff_toggle_work_end_to_end() {
    let (tmp, _main_rs, _lib_rs, ws) = make_git_project();
    let root = tmp.path().to_path_buf();

    let png_path = root.join("icon.png");
    let svg_path = root.join("badge.svg");
    write_png(&png_path, 16, 16, [20, 80, 200, 255]);
    std::fs::write(
        &svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40" fill="#111"/></svg>"##,
    )
    .unwrap();
    let commit1 = ws
        .commit_partial(
            &[
                PartialCommitFile {
                    rel_path: "icon.png".into(),
                    selected_hunks: None,
                },
                PartialCommitFile {
                    rel_path: "badge.svg".into(),
                    selected_hunks: None,
                },
            ],
            "initial images",
            false,
        )
        .unwrap();

    // Modify both images in the working tree
    write_png(&png_path, 32, 24, [240, 120, 20, 255]);
    std::fs::write(
        &svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="60"><rect width="80" height="60" fill="#0f0"/></svg>"##,
    )
    .unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(root.clone(), true);
    app.refresh_git_state();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Open working-tree diff for icon.png (with series containing both files)
    let did = app.open_compare_files(&png_path, &png_path);
    app.attach_working_tree_image_diff(did, &png_path);
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.nav_series = Some(crate::popups::diff_and_merge::DiffFileSeries::WorkingTree {
            paths: vec![png_path.clone(), svg_path.clone()],
            index: 0,
        });
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    {
        let diff = app.diff_merge.diff_tabs.get(&did).unwrap();
        assert!(diff.is_visual_image_diff_active());
        let im = diff.image_diff.as_ref().unwrap();
        assert_eq!(im.dims_summary(), "16 x 16 -> 32 x 24");
    }

    // StepDiffSeries -> badge.svg (defaults to visual SVG diff, can toggle to XML Diff)
    app.step_diff_series(did, 1);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    {
        let diff = app.diff_merge.diff_tabs.get_mut(&did).unwrap();
        assert!(diff.is_visual_image_diff_active());
        let im = diff.image_diff.as_mut().unwrap();
        assert!(im.is_svg);
        assert_eq!(im.dims_summary(), "40 x 40 -> 80 x 60");
        im.visual_mode = false;
        assert!(!diff.is_visual_image_diff_active());
    }
    // Render XML diff frame cleanly without panicking
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Open commit diff for commit1 (Added icon.png: left Missing, right 16x16)
    app.open_commit_file_diff_tab(&commit1, "icon.png", vec!["icon.png".into()]);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let commit_did = app.active_diff_tab_id().expect("commit diff active");
    let commit_diff = app.diff_merge.diff_tabs.get(&commit_did).unwrap();
    assert!(commit_diff.is_visual_image_diff_active());
    assert_eq!(
        commit_diff.image_diff.as_ref().unwrap().dims_summary(),
        "16 x 16"
    );
}
