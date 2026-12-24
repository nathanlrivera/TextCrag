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

#[test]
fn svg_preview_blocks_line_mutators_and_multi_split_svg_settles() {
    let dir = tempfile::tempdir().unwrap();
    let svg_path = dir.path().join("diagram.svg");
    let orig_xml = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60">
  <rect x="0" y="0" width="120" height="60" fill="#2266aa"/>
  <circle cx="60" cy="30" r="18" fill="#ffffff"/>
</svg>
"##;
    std::fs::write(&svg_path, orig_xml).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_file_at(&svg_path, None, None);
    let bid = app.active_buffer_id().unwrap();
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));

    // Mutating `with_active_editor` actions must NOT scramble hidden XML in SVG Preview mode
    for action in [
        ActionId::SortLinesAsc,
        ActionId::SortLinesDesc,
        ActionId::ReverseLines,
        ActionId::DeleteDuplicateLines,
        ActionId::ConvertIndentsToSpaces,
        ActionId::ConvertIndentsToTabs,
    ] {
        app.execute_action(&ctx, action);
    }
    let buf = app.workspace.vfs.get(bid).unwrap();
    assert!(
        !buf.is_dirty(),
        "SVG preview must block line/indent mutators"
    );
    assert_eq!(buf.text(), orig_xml);

    // Open the same SVG in two splits at different zoom levels (100% vs 400%) -> must settle
    app.do_split(false);
    let mut gids = Vec::new();
    app.workspace.splits.group_ids(&mut gids);
    assert_eq!(gids.len(), 2);
    if let Some(g0) = app.workspace.splits.find_group_mut(gids[0]) {
        if let Some(t) = g0.active_tab_mut() {
            t.view.image_view.fit_mode = crate::widgets::image_viewer::ImageFitMode::Custom(1.0);
        }
    }
    if let Some(g1) = app.workspace.splits.find_group_mut(gids[1]) {
        if let Some(t) = g1.active_tab_mut() {
            t.view.image_view.fit_mode = crate::widgets::image_viewer::ImageFitMode::Custom(4.0);
        }
    }
    let mut settled = 0usize;
    let mut last_delay = Duration::ZERO;
    for _ in 0..8 {
        let out = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
        last_delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        if last_delay > Duration::ZERO {
            settled += 1;
            if settled >= 2 {
                break;
            }
        } else {
            settled = 0;
        }
    }
    assert!(
        settled >= 2,
        "multi-split same SVG at different zooms must settle cleanly, got {last_delay:?}"
    );
}

#[test]
fn git_refresh_preserves_image_diff_mode_zoom_and_handles_cross_format_and_svg_revisions() {
    let (tmp, main_rs, _lib_rs, ws) = make_git_project();
    let root = tmp.path().to_path_buf();

    let svg_path = root.join("logo.svg");
    let jpg_path = root.join("pic.jpg");
    std::fs::write(
        &svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40" fill="#111"/></svg>"##,
    )
    .unwrap();
    let img = RgbaImage::from_pixel(12, 10, Rgba([20, 140, 220, 255]));
    let mut jpg_buf = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .into_rgb8()
        .write_to(&mut jpg_buf, ImageFormat::Jpeg)
        .unwrap();
    std::fs::write(&jpg_path, jpg_buf.into_inner()).unwrap();

    let commit_oid = ws
        .commit_partial(
            &[
                PartialCommitFile {
                    rel_path: "logo.svg".into(),
                    selected_hunks: None,
                },
                PartialCommitFile {
                    rel_path: "pic.jpg".into(),
                    selected_hunks: None,
                },
            ],
            "add svg and jpg",
            false,
        )
        .unwrap();

    // Modify SVG in working tree
    std::fs::write(
        &svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="40"><rect width="80" height="40" fill="#0f0"/></svg>"##,
    )
    .unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(root.clone(), true);
    app.refresh_git_state();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. Open working-tree SVG diff via ActionId::CompareFiles, toggle to XML Diff + zoom 2x,
    //    then trigger refresh_git_state() -> visual_mode & zoom must be preserved!
    app.open_file_at(&svg_path, None, None);
    app.execute_action(&ctx, ActionId::CompareFiles);
    let svg_did = app.active_diff_tab_id().expect("svg diff tab");
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    {
        let diff = app.diff_merge.diff_tabs.get_mut(&svg_did).unwrap();
        let im = diff.image_diff.as_mut().unwrap();
        im.visual_mode = false;
        im.shared_view.fit_mode = crate::widgets::image_viewer::ImageFitMode::Custom(2.0);
    }
    app.refresh_git_state();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    {
        let diff = app.diff_merge.diff_tabs.get(&svg_did).unwrap();
        let im = diff.image_diff.as_ref().expect("image_diff preserved");
        assert!(
            !im.visual_mode,
            "Git refresh must preserve user's XML Diff mode instead of resetting to Visual"
        );
        assert_eq!(
            im.shared_view.fit_mode,
            crate::widgets::image_viewer::ImageFitMode::Custom(2.0)
        );
    }

    // 2. Comparing an image with a text file must NOT trap the user in visual-only diff mode
    let png_path = root.join("sample.png");
    write_png(&png_path, 16, 16, [255, 0, 0, 255]);
    let mixed_did = app.open_compare_files(&png_path, &main_rs);
    assert!(
        app.diff_merge.diff_tabs[&mixed_did].image_diff.is_none(),
        "image-vs-text compare must stay a normal text diff"
    );

    // 3. Cross-format staged rename (`pic.jpg` -> `pic.png` with new PNG bytes) decodes both sides cleanly
    let renamed_png = root.join("pic.png");
    let mut mv_cmd = std::process::Command::new("git");
    mv_cmd.args(["mv", "pic.jpg", "pic.png"]).current_dir(&root);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        mv_cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mv_status = mv_cmd.status().unwrap();
    assert!(mv_status.success());
    write_png(&renamed_png, 24, 16, [0, 200, 100, 255]);
    app.open_file_at(&renamed_png, None, None);
    app.execute_action(&ctx, ActionId::CompareFiles);
    let ren_did = app.active_diff_tab_id().expect("renamed image diff");
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    {
        let im = app.diff_merge.diff_tabs[&ren_did]
            .image_diff
            .as_ref()
            .expect("visual diff attached for staged rename");
        assert_eq!(im.dims_summary(), "12 x 10 -> 24 x 16");
    }

    // 4. Git History SVG revision opens as SVG viewer (not raw XML only)
    app.open_history_revision_tab(&commit_oid, "logo.svg");
    let rev_bid = app.active_buffer_id().expect("revision buffer");
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let rev_buf = app.workspace.vfs.get(rev_bid).unwrap();
    assert_eq!(
        app.workspace
            .image_cache
            .detect_buffer_image_format(rev_bid, rev_buf),
        Some(crate::widgets::image_viewer::ImageFormatKind::Svg)
    );
    assert!(matches!(
        app.workspace.image_cache.entries.get(&rev_bid).map(|e| &e.state),
        Some(ImageLoadState::Ready(a)) if (a.natural_width, a.natural_height) == (40, 40)
    ));

    // 5. Diff bytes_summary must NOT report "Deleted" / "Added" when a non-missing side is Loading/Error
    let mut loading_diff = crate::popups::diff_and_merge::DiffImageState::new(
        false,
        crate::popups::diff_and_merge::ImageDiffSideSource::from_disk_path(png_path.clone()),
        crate::popups::diff_and_merge::ImageDiffSideSource::from_disk_path(renamed_png.clone()),
    );
    let ready_asset = std::sync::Arc::new(
        crate::widgets::image_viewer::decode_image_from_path(&png_path, 0, 1.0, false).unwrap(),
    );
    loading_diff.left.state = ImageLoadState::Ready(ready_asset);
    loading_diff.right.state = ImageLoadState::Loading;
    let summary = loading_diff.bytes_summary();
    assert!(
        !summary.contains("Deleted") && !summary.contains("Added"),
        "Loading right side must not report Deleted/Added, got {summary:?}"
    );

    // 6. BackgroundWorkers::latest_image_gen removes entries on eviction/gc instead of leaking
    let gens_before = app.workers.latest_image_gen_len();
    app.evict_buffer_and_caches(rev_bid);
    assert!(
        app.workers.latest_image_gen_len() <= gens_before,
        "evicting a buffer must not grow latest_image_gen"
    );
}

#[test]
fn html_with_inline_svg_stays_text_diff_png_skips_find_prefill_and_dirty_svg_diff_survives_reattach(
) {
    let (tmp, _main_rs, _lib_rs, ws) = make_git_project();
    let root = tmp.path().to_path_buf();

    // 1. Commit `index.html` containing an inline `<svg>` -> must NOT be hijacked into visual diff
    let html_path = root.join("index.html");
    std::fs::write(
        &html_path,
        "<!DOCTYPE html><html><body><svg width=\"10\" height=\"10\"></svg></body></html>\n",
    )
    .unwrap();
    let html_oid = ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "index.html".into(),
                selected_hunks: None,
            }],
            "add index.html with inline svg",
            false,
        )
        .unwrap();
    let raw_html = ws
        .commit_file_raw_diff_details(&html_oid, "index.html")
        .unwrap();
    assert!(
        TextCragApp::build_commit_image_diff_sources("index.html", &raw_html).is_none(),
        "HTML commit diff with inline <svg> must remain a normal text diff"
    );

    let png_path = root.join("sample.png");
    write_png(&png_path, 16, 16, [255, 0, 0, 255]);
    let svg_path = root.join("icon.svg");
    std::fs::write(
        &svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#222"/></svg>"##,
    )
    .unwrap();
    let _svg_oid = ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "icon.svg".into(),
                selected_hunks: None,
            }],
            "add icon.svg",
            false,
        )
        .unwrap();
    std::fs::write(
        &svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#0f0"/></svg>"##,
    )
    .unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(root, true);
    app.refresh_git_state();
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 2. ActionId::FindInFiles while viewing a PNG must NOT prefill query with hex-dump offset
    app.open_file_at(&png_path, None, None);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    app.modals.find_in_files.opts.query.clear();
    app.execute_action(&ctx, ActionId::FindInFiles);
    assert!(
        app.modals.find_in_files.opts.query.is_empty(),
        "FindInFiles on PNG preview must not prefill hidden hex dump text, got {:?}",
        app.modals.find_in_files.opts.query
    );

    // 3. Re-attaching working-tree diff on a dirty SVG diff tab must preserve its existing image_diff
    app.open_file_at(&svg_path, None, None);
    app.execute_action(&ctx, ActionId::CompareFiles);
    let svg_did = app.active_diff_tab_id().expect("svg diff tab");
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let gen_before = {
        let diff = app.diff_merge.diff_tabs.get_mut(&svg_did).unwrap();
        let mut c = CaretSet::single(0);
        let updated = format!("{}<!-- unsaved -->", diff.right_buf.text());
        assert!(diff.right_buf.replace_all_text(&updated, &mut c));
        assert!(diff.is_dirty());
        diff.image_diff.as_ref().unwrap().generation
    };
    app.attach_working_tree_image_diff(svg_did, &svg_path);
    let gen_after = app.diff_merge.diff_tabs[&svg_did]
        .image_diff
        .as_ref()
        .unwrap()
        .generation;
    assert_eq!(
        gen_before, gen_after,
        "re-attaching a dirty SVG diff tab must not clobber its existing image_diff"
    );
}

#[test]
fn image_viewer_and_svg_toolbar_buttons_never_clip_vertically_across_font_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let png_path = dir.path().join("toolbar_check.png");
    let svg_path = dir.path().join("toolbar_check.svg");
    write_png(&png_path, 32, 24, [40, 120, 240, 255]);
    std::fs::write(
        &svg_path,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="24"><rect width="32" height="24" fill="blue"/></svg>"#,
    )
    .unwrap();

    fn assert_toolbar_controls_unclipped(
        label: &str,
        out: &egui::FullOutput,
        expected_labels: &[&str],
    ) {
        for &btn_text in expected_labels {
            let txt_r = find_text_rect(out, btn_text)
                .unwrap_or_else(|| panic!("{label}: expected toolbar button label {btn_text:?}"));
            let mut found_btn = false;
            fn visit(
                label: &str,
                btn_text: &str,
                center: egui::Pos2,
                clip: egui::Rect,
                shape: &egui::Shape,
                found: &mut bool,
            ) {
                match shape {
                    egui::Shape::Rect(rs) => {
                        if rs.stroke.width > 0.0
                            && rs.rect.contains(center)
                            && rs.rect.height() >= 14.0
                            && rs.rect.height() <= 80.0
                        {
                            *found = true;
                            let vbr = rs.visual_bounding_rect();
                            assert!(
                                vbr.min.y >= clip.min.y - 0.1 && vbr.max.y <= clip.max.y + 0.1,
                                "{label}: button {btn_text:?} clipped vertically: vbr={vbr:?}, clip={clip:?}"
                            );
                        }
                    }
                    egui::Shape::Vec(children) => {
                        for c in children {
                            visit(label, btn_text, center, clip, c, found);
                        }
                    }
                    _ => {}
                }
            }
            for cs in &out.shapes {
                visit(
                    label,
                    btn_text,
                    txt_r.center(),
                    cs.clip_rect,
                    &cs.shape,
                    &mut found_btn,
                );
            }
            assert!(
                found_btn,
                "{label}: expected bordered button rect around {btn_text:?}"
            );
        }
    }

    for ppp in [1.0_f32, 1.25, 1.5] {
        for ui_font_sz in [11.0_f32, 12.0, 14.0, 16.0, 18.0, 24.0] {
            let mut raw = make_raw(1280.0, 800.0);
            if let Some(vp) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
                vp.native_pixels_per_point = Some(ppp);
            }

            // 1. Ready PNG viewer (right-aligned Copy Image / Fit / 1:1 / + / - compact buttons)
            let ctx = make_ctx();
            let mut app = TextCragApp::new(None, None, None, true);
            app.cfg.theme = crag_core::ThemeKind::LimestoneLight;
            app.cfg.ui_font_size = ui_font_sz;
            app.open_file_at(&png_path, None, None);
            let _ = run_frame(&ctx, &mut app, raw.clone());
            let out = run_frame(&ctx, &mut app, raw.clone());
            assert_toolbar_controls_unclipped(
                &format!("png ppp={ppp} f={ui_font_sz}"),
                &out,
                &["Copy Image", "Fit", "1:1", "+", "-"],
            );

            // 2. Ready SVG viewer across Preview, Split, and Code modes
            for mode in [SvgViewMode::Preview, SvgViewMode::Split, SvgViewMode::Code] {
                let ctx = make_ctx();
                let mut app = TextCragApp::new(None, None, None, true);
                app.cfg.theme = crag_core::ThemeKind::LimestoneLight;
                app.cfg.ui_font_size = ui_font_sz;
                app.open_file_at(&svg_path, None, None);
                if let Some(t) = app
                    .workspace
                    .splits
                    .find_group_mut(app.workspace.active_group_id)
                    .and_then(|g| g.active_tab_mut())
                {
                    t.view.image_view.svg_mode = mode;
                }
                let _ = run_frame(&ctx, &mut app, raw.clone());
                let out = run_frame(&ctx, &mut app, raw.clone());
                let expected: &[&str] = if mode == SvgViewMode::Code {
                    &["Preview", "Split", "Code"]
                } else {
                    &["Preview", "Split", "Code", "Copy Image", "Fit", "1:1"]
                };
                assert_toolbar_controls_unclipped(
                    &format!("svg({mode:?}) ppp={ppp} f={ui_font_sz}"),
                    &out,
                    expected,
                );
            }
        }
    }
}
