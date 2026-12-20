use super::super::harness::*;
use super::{
    find_painted_image_rect, hover_pos_for_tooltip, set_active_md_mode, write_png, write_svg,
};
use crate::app::state::MAX_MARKDOWN_IMAGE_CACHE_ENTRIES;
use crate::app::*;
use crate::widgets::image_viewer::{decode_contained_image_from_path, ImageLoadState};
use crate::widgets::markdown_preview::{
    parse_markdown_document, parse_markdown_rope, MarkdownBlock, MarkdownImageSource,
    MarkdownInline, MarkdownViewMode,
};
use crag_core::{ActionId, CaretSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

#[test]
fn markdown_local_images_decode_offline_and_remote_images_render_as_badges() {
    let dir = TestTempDir::new();
    let svg_path = dir.path().join("diagram.svg");
    write_svg(&svg_path, 120, 60, "#4a88c7");
    let md_path = dir.path().join("doc.md");
    std::fs::write(
        &md_path,
        "# Media\n\n![Architecture Diagram](./diagram.svg)\n\n![Remote Banner](https://example.com/banner.png)\n",
    )
    .unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&md_path, Some(0), Some(0));
    set_active_md_mode(&mut app, MarkdownViewMode::Split);

    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let decoded = app
        .workspace
        .image_cache
        .markdown_images
        .values()
        .any(|st| matches!(st, ImageLoadState::Ready(a) if a.natural_width == 120 && a.natural_height == 60));
    assert!(
        decoded,
        "expected local SVG image to decode via image worker"
    );
    assert!(
        find_text_rect(&out, "Remote image: Remote Banner").is_some(),
        "remote http(s) image must render as an offline badge"
    );

    // CloseProject clears both markdown_cache and markdown_images
    app.execute_action(&ctx, ActionId::CloseProject);
    assert!(app.syntax.markdown_cache.is_empty());
    assert!(app.workspace.image_cache.markdown_images.is_empty());
}

/// H2 (P0): Local image traversal (`../secret.png`), UNC paths (`\\server\share\a.png`,
/// `//server/share/a.png`, percent-encoded), Windows device paths (`\\?\C:\foo.png`), untitled
/// buffers with no project root (no CWD fallback), and symlinks/paths escaping the workspace root
/// are all blocked and never decoded.
#[test]
fn h2_blocks_traversal_unc_device_untitled_and_symlink_escape_images() {
    let outer = TestTempDir::new();
    let secret_png = outer.path().join("secret.png");
    write_png(&secret_png, 32, 32, [255, 0, 0, 255]);

    let workspace = outer.path().join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let safe_png = workspace.join("safe.png");
    write_png(&safe_png, 24, 16, [0, 180, 90, 255]);

    let md_path = workspace.join("README.md");
    std::fs::write(
        &md_path,
        "# Security\n\n\
![Traversal](../secret.png)\n\n\
![UNC Backslash](\\\\server\\share\\a.png)\n\n\
![UNC Slash](//server/share/a.png)\n\n\
![UNC Encoded](%5C%5Cserver%5Cshare%5Ca.png)\n\n\
![Device Verbatim](\\\\?\\C:\\foo.png)\n\n\
![Device Dot](\\\\.\\CON.png)\n\n\
![File Scheme](file:///C:/secret.png)\n\n\
![Safe](./safe.png)\n",
    )
    .unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(workspace.clone()), None, None, true);
    app.open_file_at(&md_path, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);

    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Only safe.png should ever enter local_images or markdown_images!
    let (_, doc) = app.syntax.markdown_cache.get(&bid).expect("parsed doc");
    assert_eq!(
        doc.local_images.len(),
        1,
        "only safe.png should be accepted as local image, got {:?}",
        doc.local_images
    );
    assert!(doc.local_images[0].path.ends_with("safe.png"));
    assert_eq!(
        app.workspace.image_cache.markdown_images.len(),
        1,
        "blocked paths must never be dispatched to the image worker"
    );

    // Direct parser+resolver checks for all hostile destinations.
    for hostile in [
        "../secret.png",
        r"\\server\share\a.png",
        "//server/share/a.png",
        "%5C%5Cserver%5Cshare%5Ca.png",
        r"\\?\C:\foo.png",
        r"\\.\C:\foo.png",
        "//?/C:/foo.png",
        "file://server/share/a.png",
    ] {
        let doc = parse_markdown_document(
            &format!("![x](<{hostile}>)"),
            Some(&workspace),
            Some(&workspace),
        );
        assert!(
            doc.local_images.is_empty(),
            "expected {hostile:?} to be rejected from local_images, got {:?}",
            doc.local_images
        );
    }

    // Untitled buffer with NO open project root must NOT fall back to process CWD!
    let mut app_no_proj = TextCragApp::new(None, None, None, true);
    let untitled_bid = app_no_proj
        .workspace
        .vfs
        .new_untitled("scratch.md", "![Relative](./safe.png)\n");
    app_no_proj.open_buffer_in_active_group(untitled_bid);
    set_active_md_mode(&mut app_no_proj, MarkdownViewMode::Preview);
    let _ = run_frame(&ctx, &mut app_no_proj, make_raw(1400.0, 900.0));
    assert!(
        app_no_proj.workspace.image_cache.markdown_images.is_empty(),
        "untitled buffer without project root must never decode relative images via CWD"
    );
    let untitled_doc = parse_markdown_document("![Relative](./safe.png)", None, None);
    assert!(
        untitled_doc.local_images.is_empty(),
        "untitled doc with no base/root must reject local image"
    );

    // Off-thread containment check must reject out-of-root target AND empty allowed_roots.
    let direct_escape = decode_contained_image_from_path(
        &secret_png,
        std::slice::from_ref(&workspace),
        1024,
        1.0,
        false,
    );
    assert!(
        direct_escape.is_err(),
        "decode_contained_image_from_path must block files outside allowed_roots"
    );
    assert!(
        decode_contained_image_from_path(&safe_png, &[], 1024, 1.0, false).is_err(),
        "decode_contained_image_from_path must reject empty allowed_roots"
    );
    assert!(
        decode_contained_image_from_path(
            &safe_png,
            std::slice::from_ref(&workspace),
            1024,
            1.0,
            false,
        )
        .is_ok(),
        "decode_contained_image_from_path must allow contained files"
    );

    // If OS allows creating a symlink inside workspace pointing outside, verify the full app
    // worker pipeline blocks it as ImageLoadState::Error and never decodes it!
    let symlink_path = workspace.join("escape_link.png");
    let symlink_created = {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&secret_png, &symlink_path).is_ok()
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_file(&secret_png, &symlink_path).is_ok()
        }
    };
    if symlink_created {
        let sym_md = workspace.join("symlink_doc.md");
        std::fs::write(&sym_md, "# Symlink\n\n![Esc](./escape_link.png)\n").unwrap();
        let mut sym_app = TextCragApp::new(Some(workspace.clone()), None, None, true);
        sym_app.open_file_at(&sym_md, Some(0), Some(0));
        set_active_md_mode(&mut sym_app, MarkdownViewMode::Preview);
        let _ = run_frame(&ctx, &mut sym_app, make_raw(1400.0, 900.0));
        let state = sym_app
            .workspace
            .image_cache
            .markdown_images
            .values()
            .next()
            .expect("worker result recorded for symlink");
        assert!(
            matches!(state, ImageLoadState::Error(_)),
            "symlink escaping workspace root must fail containment check, got {state:?}"
        );
    }
}

/// H3 (P0): Bounded LRU cache (128 entries) never drops in-flight `Loading` slots, retires worker
/// generation records on eviction, and two simultaneous active previews whose combined image count
/// exceeds 64 decode cleanly via the real async worker without thrashing.
#[test]
fn h3_lru_eviction_preserves_loading_slots_retires_worker_gens_and_handles_two_active_previews() {
    let dir = TestTempDir::new();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);

    // 1. Fill cache to 128: slot 1..=120 are Ready, slot 121..=128 are in-flight Loading.
    let sample_png = dir.path().join("sample.png");
    write_png(&sample_png, 8, 8, [50, 100, 200, 255]);
    let decoded_asset = Arc::new(
        decode_contained_image_from_path(
            &sample_png,
            &[dir.path().to_path_buf()],
            1024,
            1.0,
            false,
        )
        .unwrap(),
    );

    for i in 0..MAX_MARKDOWN_IMAGE_CACHE_ENTRIES {
        let p = dir.path().join(format!("slot_{i:03}.png"));
        let (slot_opt, retired) = app.workspace.image_cache.alloc_markdown_image_slot(&p);
        assert!(slot_opt.is_some());
        assert!(retired.is_empty());
        let state = if i < 120 {
            ImageLoadState::Ready(Arc::clone(&decoded_asset))
        } else {
            ImageLoadState::Loading
        };
        app.workspace.image_cache.markdown_images.insert(p, state);
    }
    assert_eq!(
        app.workspace.image_cache.markdown_images.len(),
        MAX_MARKDOWN_IMAGE_CACHE_ENTRIES
    );

    // Touch slot_000 so slot_001 becomes the oldest non-loading LRU victim.
    let p0 = dir.path().join("slot_000.png");
    let p1 = dir.path().join("slot_001.png");
    let p120 = dir.path().join("slot_120.png"); // Loading!
    app.workspace.image_cache.touch_markdown_image(&p0);

    let extra = dir.path().join("extra_129.png");
    let (extra_slot, retired) = app.workspace.image_cache.alloc_markdown_image_slot(&extra);
    assert!(extra_slot.is_some(), "should evict LRU Ready slot");
    assert_eq!(retired.len(), 1, "exactly one LRU slot retired");
    assert!(
        !app.workspace.image_cache.markdown_images.contains_key(&p1),
        "oldest untouched Ready entry (slot_001) should be evicted"
    );
    assert!(
        app.workspace.image_cache.markdown_images.contains_key(&p0),
        "recently touched Ready entry (slot_000) must survive"
    );
    assert!(
        matches!(
            app.workspace.image_cache.markdown_images.get(&p120),
            Some(ImageLoadState::Loading)
        ),
        "in-flight Loading entry must NEVER be evicted"
    );
    for slot in retired {
        app.workers
            .retire_image_target(ImageDecodeTarget::MarkdownAsset(slot));
    }
    app.workspace
        .image_cache
        .markdown_images
        .insert(extra, ImageLoadState::Loading);
    assert_eq!(
        app.workspace.image_cache.markdown_images.len(),
        MAX_MARKDOWN_IMAGE_CACHE_ENTRIES
    );

    // Now make EVERY slot Loading: allocating a 129th slot must return None rather than evicting
    // an in-flight Loading entry!
    for state in app.workspace.image_cache.markdown_images.values_mut() {
        *state = ImageLoadState::Loading;
    }
    let blocked_extra = dir.path().join("extra_130.png");
    let (blocked_slot, blocked_retired) = app
        .workspace
        .image_cache
        .alloc_markdown_image_slot(&blocked_extra);
    assert!(
        blocked_slot.is_none(),
        "must refuse to evict when all 128 slots are Loading"
    );
    assert!(blocked_retired.is_empty());

    // 2. Two simultaneously visible split Markdown docs with 40 distinct images each (80 total > 64)
    // decoded through the real async image worker thread settle cleanly with zero thrash.
    let dir2 = TestTempDir::new();
    let mut doc_a = String::from("# Doc A\n\n");
    let mut doc_b = String::from("# Doc B\n\n");
    for i in 0..40 {
        let a_img = dir2.path().join(format!("a_{i:02}.png"));
        let b_img = dir2.path().join(format!("b_{i:02}.png"));
        write_png(&a_img, 12, 12, [20, 80, (i * 5) as u8, 255]);
        write_png(&b_img, 12, 12, [(i * 5) as u8, 160, 40, 255]);
        let _ = writeln!(doc_a, "![A{i}](./a_{i:02}.png)\n");
        let _ = writeln!(doc_b, "![B{i}](./b_{i:02}.png)\n");
    }
    let path_a = dir2.path().join("a.md");
    let path_b = dir2.path().join("b.md");
    std::fs::write(&path_a, &doc_a).unwrap();
    std::fs::write(&path_b, &doc_b).unwrap();

    let ctx = make_ctx();
    let mut async_app = TextCragApp::new(Some(dir2.path().to_path_buf()), None, None, true);
    async_app.workers.set_sync_mode(false);
    async_app.panels.open_left_tw = None;
    async_app.open_file_at(&path_a, Some(0), Some(0));
    set_active_md_mode(&mut async_app, MarkdownViewMode::Preview);
    async_app.execute_action(&ctx, ActionId::SplitRight);
    async_app.open_file_at(&path_b, Some(0), Some(0));
    set_active_md_mode(&mut async_app, MarkdownViewMode::Preview);

    // On macOS/Windows, delayed watcher events for the just-written PNGs can flush while
    // the first async decode pass runs, causing a subsequent frame to clear `markdown_images`
    // and re-enqueue the 80 decodes. The image worker can also finish all 80 decodes before
    // `run_frame` returns (leaving `is_busy() == false` while results remain queued in the
    // worker channel and entries stay `Loading` until the next frame drains them). Pump
    // bounded frame+idle cycles until the worker is idle and no entries remain `Loading`.
    let mut settled_after_frames = false;
    for _ in 0..4 {
        let _ = run_frame(&ctx, &mut async_app, make_raw(1400.0, 900.0));
        let has_loading = async_app
            .workspace
            .image_cache
            .markdown_images
            .values()
            .any(|st| matches!(st, ImageLoadState::Loading));
        if !async_app.workers.is_busy() && !has_loading {
            settled_after_frames = true;
            break;
        }
        assert!(
            async_app.workers.wait_until_idle(Duration::from_secs(20)),
            "async image worker must finish all 80 images"
        );
    }
    assert!(
        settled_after_frames,
        "two simultaneous 40-image previews must settle without eviction thrash"
    );
    let ready_count = async_app
        .workspace
        .image_cache
        .markdown_images
        .values()
        .filter(|st| matches!(st, ImageLoadState::Ready(_)))
        .count();
    assert_eq!(
        ready_count, 80,
        "all 80 images across both simultaneous previews must stay Ready without eviction thrash"
    );

    // Clearing retires every slot in worker's latest_image_gen (no leak).
    async_app.clear_markdown_image_cache();
    assert!(async_app.workspace.image_cache.markdown_images.is_empty());
    assert_eq!(
        async_app.workers.latest_image_gen_len(),
        0,
        "clearing markdown image cache must retire all worker generation entries"
    );
}

/// M6 & M7 (P1): Disk modification / missing-to-created recovery / Save / `CloseProject` /
/// `refresh_git_state` / `ReloadAllFromDisk` invalidate cached Markdown image assets (both `Ready`
/// and `Error`), retire worker targets, and clear tab `inline_image_textures`. Also verifies the
/// per-view `inline_image_textures` cache is pruned when references are removed and bounded <= 32.
#[test]
fn m6_and_m7_image_cache_and_tab_textures_invalidate_across_lifecycle_events() {
    let (dir, _main_rs, _lib_rs, _ws) = make_git_project();
    let img_path = dir.path().join("asset.svg");
    let missing_path = dir.path().join("later.svg");
    write_svg(&img_path, 80, 40, "#4a88c7");
    let md_path = dir.path().join("doc.md");
    std::fs::write(
        &md_path,
        "# Assets\n\n![Asset](./asset.svg)\n\n![Later](./later.svg)\n",
    )
    .unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = None;
    app.open_file_at(&md_path, Some(0), Some(0));
    let md_bid = app.active_buffer_id().unwrap();
    let gid = app.workspace.active_group_id;
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);

    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Confirm initial states: asset.svg is Ready(80x40), later.svg is Error, tab has texture.
    let asset_ready = app
        .workspace
        .image_cache
        .markdown_images
        .iter()
        .any(|(p, st)| p.ends_with("asset.svg") && matches!(st, ImageLoadState::Ready(a) if a.natural_width == 80 && a.natural_height == 40));
    let later_err = app
        .workspace
        .image_cache
        .markdown_images
        .iter()
        .any(|(p, st)| p.ends_with("later.svg") && matches!(st, ImageLoadState::Error(_)));
    assert!(asset_ready, "asset.svg should decode to 80x40");
    assert!(later_err, "missing later.svg should record Error");
    let tex_count_before = app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .markdown_view
        .inline_image_textures
        .len();
    assert!(
        tex_count_before >= 1,
        "decoded local image should upload a per-tab texture"
    );

    // 1. Modify asset.svg on disk (resize to 160x90) AND create missing later.svg -> save / invalidate
    write_svg(&img_path, 160, 90, "#22cc66");
    write_svg(&missing_path, 64, 32, "#ffaa00");
    app.invalidate_markdown_image_path(&img_path);
    app.invalidate_markdown_image_path(&missing_path);
    assert!(
        app.workspace
            .splits
            .find_group(gid)
            .and_then(|g| g.active_tab())
            .unwrap()
            .view
            .markdown_view
            .inline_image_textures
            .is_empty(),
        "path invalidation must clear stale tab inline_image_textures"
    );

    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let asset_updated = app
        .workspace
        .image_cache
        .markdown_images
        .iter()
        .any(|(p, st)| p.ends_with("asset.svg") && matches!(st, ImageLoadState::Ready(a) if a.natural_width == 160 && a.natural_height == 90));
    let later_recovered = app
        .workspace
        .image_cache
        .markdown_images
        .iter()
        .any(|(p, st)| p.ends_with("later.svg") && matches!(st, ImageLoadState::Ready(a) if a.natural_width == 64 && a.natural_height == 32));
    assert!(asset_updated, "modified asset.svg must re-decode to 160x90");
    assert!(
        later_recovered,
        "previously missing later.svg must recover from Error to Ready"
    );

    // 2. Saving an edited SVG buffer invalidates cached Markdown image automatically.
    app.open_file_at(&img_path, Some(0), Some(0));
    let svg_bid = app.active_buffer_id().unwrap();
    let mut cs = CaretSet::single(0);
    app.workspace.vfs.get_mut(svg_bid).unwrap().replace_all_text(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"50\"><rect width=\"200\" height=\"50\" fill=\"#9933ff\"/></svg>",
        &mut cs,
    );
    app.execute_action(&ctx, ActionId::Save);
    assert!(
        !app.workspace
            .image_cache
            .markdown_images
            .keys()
            .any(|p| p.ends_with("asset.svg")),
        "saving an SVG file must invalidate its cached Markdown image"
    );

    // Switch back to doc.md so it re-decodes at 200x50 and uploads tab texture again.
    app.open_buffer_in_active_group(md_bid);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(app
        .workspace
        .image_cache
        .markdown_images
        .iter()
        .any(|(p, st)| p.ends_with("asset.svg") && matches!(st, ImageLoadState::Ready(a) if a.natural_width == 200 && a.natural_height == 50)));

    // 3. refresh_git_state clears cached markdown images AND tab textures
    app.refresh_git_state();
    assert!(
        app.workspace.image_cache.markdown_images.is_empty(),
        "refresh_git_state must clear cached markdown images"
    );
    assert!(
        app.workspace
            .splits
            .find_group(gid)
            .and_then(|g| g.active_tab())
            .unwrap()
            .view
            .markdown_view
            .inline_image_textures
            .is_empty(),
        "refresh_git_state must clear tab inline_image_textures"
    );

    // Re-populate, then verify removing image references while staying in Split mode prunes textures.
    set_active_md_mode(&mut app, MarkdownViewMode::Split);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(!app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .markdown_view
        .inline_image_textures
        .is_empty());
    let mut cs2 = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(md_bid)
        .unwrap()
        .replace_all_text("# Assets Removed\n\nNo images remain.\n", &mut cs2);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(
        app.workspace
            .splits
            .find_group(gid)
            .and_then(|g| g.active_tab())
            .unwrap()
            .view
            .markdown_view
            .inline_image_textures
            .is_empty(),
        "editing away image references in Split mode must prune unreferenced tab textures"
    );

    // Re-add an image, render, then CloseProject -> clears cache + tab textures + worker gens.
    let mut cs3 = CaretSet::single(0);
    app.workspace
        .vfs
        .get_mut(md_bid)
        .unwrap()
        .replace_all_text("# Back\n\n![Asset](./asset.svg)\n", &mut cs3);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    app.execute_action(&ctx, ActionId::CloseProject);
    assert!(app.workspace.image_cache.markdown_images.is_empty());
    assert_eq!(app.workers.latest_image_gen_len(), 0);
}

/// M8 (P1): Document referencing > 64 unique local images shows an explicit skipped-cap notice
/// for images past 64 (and NEVER displays `"Loading image"` for them).
#[test]
fn m8_images_past_64_cap_show_explicit_skipped_notice_never_loading() {
    let dir = TestTempDir::new();
    let mut md = String::from("# Gallery\n\n");
    for i in 0..66 {
        let p = dir.path().join(format!("pic_{i:02}.png"));
        write_png(&p, 16, 12, [40, 120, 200, 255]);
        let _ = writeln!(md, "![Pic {i:02}](./pic_{i:02}.png)\n");
    }
    let md_path = dir.path().join("gallery.md");
    std::fs::write(&md_path, &md).unwrap();

    // Verify parser classifies images 0..64 as LocalPath and 64..66 as SkippedCap
    let rope = crag_core::ropey::Rope::from_str(&md);
    let parsed = parse_markdown_rope(&rope, Some(dir.path()), Some(dir.path()));
    assert_eq!(parsed.local_images.len(), 64);
    let skipped_count = parsed
        .blocks
        .iter()
        .filter_map(|b| match b {
            MarkdownBlock::Paragraph { inlines, .. } => Some(inlines),
            _ => None,
        })
        .flatten()
        .filter(|inl| {
            matches!(
                inl,
                MarkdownInline::Image {
                    source: MarkdownImageSource::SkippedCap(_),
                    ..
                }
            )
        })
        .count();
    assert_eq!(skipped_count, 2, "images #65 and #66 must be SkippedCap");

    // Render in Preview scrolled to bottom so image #65/#66 are visible, and assert truthful label.
    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = None;
    app.open_file_at(&md_path, Some(0), Some(0));
    let gid = app.workspace.active_group_id;
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Scroll preview all the way to the bottom where Pic 64 & Pic 65 sit.
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(gid)
        .and_then(|g| g.active_tab_mut())
    {
        let max_y = tab.view.markdown_view.max_preview_scroll_y();
        tab.view.markdown_view.pending_force_preview_y = Some(max_y + 500.0);
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out_bottom = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    assert!(
        find_text_rect(
            &out_bottom,
            "Image skipped (64-image preview limit reached)"
        )
        .is_some(),
        "images beyond 64 must show explicit skipped-cap notice"
    );
    assert!(
        find_text_rect(&out_bottom, "Loading image").is_none(),
        "skipped images must NEVER claim 'Loading image'"
    );

    // Also verify M7 per-view texture cache cap <= 32 even when 64 local images are ready!
    let tex_len = app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .markdown_view
        .inline_image_textures
        .len();
    assert!(
        tex_len <= 32,
        "per-view inline_image_textures must stay bounded <= 32, got {tex_len}"
    );
}

/// L3 (P1): Linked local images (`[![Badge](./badge.svg)](https://docs.example.com/guide)`) keep
/// link target tooltips, single-click link opening, and right-click `Copy Link` consistent across
/// `Ready`, `Loading`, AND `Error` states.
#[test]
fn l3_linked_local_image_preserves_tooltip_and_copy_link_in_ready_loading_and_error_states() {
    let dir = TestTempDir::new();
    let badge_svg = dir.path().join("badge.svg");
    write_svg(&badge_svg, 140, 44, "#4a88c7");
    let md_path = dir.path().join("linked_img.md");
    let link_ready = "https://docs.example.com/ready";
    let link_err = "https://docs.example.com/missing";
    std::fs::write(
        &md_path,
        format!(
            "# Linked Images\n\n\
             [![Ready Badge](./badge.svg)]({link_ready})\n\n\
             [![Broken Badge](./does_not_exist.png)]({link_err})\n"
        ),
    )
    .unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = None;
    app.open_file_at(&md_path, Some(0), Some(0));
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);

    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // 1. Ready linked local image: hover shows link target tooltip, right-click offers Copy Link
    let ready_img_rect = find_painted_image_rect(&out, 40.0).expect("ready linked image rect");
    let hover_out = hover_pos_for_tooltip(&ctx, &mut app, ready_img_rect.center(), 1400.0, 900.0);
    assert!(
        find_text_rect(&hover_out, link_ready).is_some(),
        "hovering Ready linked local image must display link destination tooltip"
    );
    let out_ctx_ready = send_right_click(&ctx, &mut app, ready_img_rect.center(), 1400.0, 900.0);
    assert!(
        click_in(&ctx, &mut app, &out_ctx_ready, "Copy Link", 1400.0, 900.0).is_some(),
        "Ready linked local image must offer Copy Link in context menu"
    );
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some(link_ready)
    );

    // 2. Error linked local image: hover shows link tooltip, right-click offers Copy Link
    let out_after = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let err_rect = find_text_rect(&out_after, "Image unavailable: Broken Badge")
        .expect("error linked image placeholder");
    let hover_err = hover_pos_for_tooltip(&ctx, &mut app, err_rect.center(), 1400.0, 900.0);
    assert!(
        find_text_rect(&hover_err, link_err).is_some(),
        "hovering Error linked local image must display link destination tooltip"
    );
    let out_ctx_err = send_right_click(&ctx, &mut app, err_rect.center(), 1400.0, 900.0);
    assert!(
        click_in(&ctx, &mut app, &out_ctx_err, "Copy Link", 1400.0, 900.0).is_some(),
        "Error linked local image must offer Copy Link in context menu"
    );
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some(link_err)
    );

    // 3. Loading linked local image: force badge.svg to Loading and verify tooltip + Copy Link!
    let badge_key: PathBuf = app
        .workspace
        .image_cache
        .markdown_images
        .keys()
        .find(|p| p.ends_with("badge.svg"))
        .cloned()
        .expect("badge cache key");
    app.workspace
        .image_cache
        .markdown_images
        .insert(badge_key, ImageLoadState::Loading);

    let out_loading = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let loading_rect = find_text_rect(&out_loading, "Loading image: Ready Badge")
        .expect("loading linked image placeholder");
    let hover_loading = hover_pos_for_tooltip(&ctx, &mut app, loading_rect.center(), 1400.0, 900.0);
    assert!(
        find_text_rect(&hover_loading, link_ready).is_some(),
        "hovering Loading linked local image must display link destination tooltip"
    );
    app.runtime.last_clipboard = None;
    let out_ctx_loading = send_right_click(&ctx, &mut app, loading_rect.center(), 1400.0, 900.0);
    assert!(
        click_in(&ctx, &mut app, &out_ctx_loading, "Copy Link", 1400.0, 900.0).is_some(),
        "Loading linked local image must offer Copy Link in context menu"
    );
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some(link_ready)
    );
}
