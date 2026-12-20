use super::super::harness::*;
use super::{active_md_mode, set_active_md_mode};
use crate::app::*;
use crate::widgets::markdown_preview::{
    editor_line_to_preview_y, parse_markdown_rope, preview_y_to_editor_line, MarkdownBlock,
    MarkdownViewMode, MAX_MARKDOWN_NESTING_DEPTH,
};
use crag_core::ActionId;
use crag_syntax::{FoldKind, FoldRegion};
use egui::{Event, Modifiers, MouseWheelUnit, Pos2, Vec2};
use std::fmt::Write as _;
use std::time::Duration;

#[test]
fn split_mode_scroll_sync_stays_calm_when_idle_and_double_click_jumps_caret() {
    let dir = TestTempDir::new();
    let md_path = dir.path().join("long.md");
    let mut body = String::from("# Long Document\n\n");
    for i in 0..80 {
        let _ = write!(body, "## Section {i}\n\nParagraph {i} body text.\n\n");
    }
    std::fs::write(&md_path, &body).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&md_path, Some(0), Some(0));
    set_active_md_mode(&mut app, MarkdownViewMode::Split);

    // Prime layout and block anchors
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let gid = app.workspace.active_group_id;
    let bid = app.active_buffer_id().unwrap();

    // Idle frame must not spin at Duration::ZERO continuous repaints
    let out_idle = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let delay = out_idle
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .unwrap()
        .repaint_delay;
    assert!(
        delay > Duration::ZERO,
        "idle Split Markdown frame must not request continuous zero-delay repaints"
    );

    // Scrolling the editor drives preview scroll
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(gid)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.scroll_y = 600.0;
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let prev_y_synced = app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .markdown_view
        .preview_scroll_y;
    assert!(
        prev_y_synced > 100.0,
        "expected editor scroll to sync preview scroll, got {prev_y_synced}"
    );

    // Turning off Sync Scroll keeps panes independent
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(gid)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.markdown_view.sync_scroll = false;
        tab.view.scroll_y = 0.0;
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let prev_y_unlocked = app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .markdown_view
        .preview_scroll_y;
    assert!(
        (prev_y_unlocked - prev_y_synced).abs() < 2.0,
        "unlocked preview should stay at {prev_y_synced}, got {prev_y_unlocked}"
    );

    // JumpEditorToLine from pure Preview flips to Split and moves caret to line
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);
    app.jump_markdown_editor_to_line(gid, bid, 20);
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Split));
    assert_eq!(super::active_caret_line(&app), 20);
}

fn max_block_depth(blocks: &[MarkdownBlock], depth: usize) -> usize {
    let mut best = depth;
    for b in blocks {
        match b {
            MarkdownBlock::BlockQuote { blocks: inner, .. } => {
                best = best.max(max_block_depth(inner, depth + 1));
            }
            MarkdownBlock::List { items, .. } => {
                for item in items {
                    best = best.max(max_block_depth(&item.blocks, depth + 1));
                }
            }
            _ => {}
        }
    }
    best
}

/// H4 (P0): Deeply nested blockquotes (200 levels of `> > > ...`) and deeply nested lists parse,
/// cap container depth cleanly, render in `Preview` mode without stack overflow, and drop cleanly.
#[test]
fn h4_deeply_nested_blockquotes_and_lists_parse_render_and_drop_without_stack_overflow() {
    let mut deep_md = String::from("# Deep Nesting\n\n");
    for _ in 0..200 {
        deep_md.push_str("> ");
    }
    deep_md.push_str("Deep blockquote leaf text\n\n");
    for depth in 0..200 {
        for _ in 0..depth {
            deep_md.push_str("  ");
        }
        let _ = writeln!(deep_md, "- nested item {depth}");
    }

    let rope = crag_core::ropey::Rope::from_str(&deep_md);
    let parsed = parse_markdown_rope(&rope, None, None);
    let measured_depth = max_block_depth(&parsed.blocks, 0);
    assert!(
        measured_depth <= MAX_MARKDOWN_NESTING_DEPTH + 1,
        "container nesting depth must be bounded around MAX_MARKDOWN_NESTING_DEPTH ({MAX_MARKDOWN_NESTING_DEPTH}), got {measured_depth}"
    );
    drop(parsed);

    let dir = TestTempDir::new();
    let md_path = dir.path().join("deep.md");
    std::fs::write(&md_path, &deep_md).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = None;
    app.open_file_at(&md_path, Some(0), Some(0));
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);

    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert!(find_text_rect(&out, "Deep Nesting").is_some());
}

/// H6 & H7 (P0 & P2):
/// - Large > 2 MiB rope parses only the bounded prefix (`truncated_large_file == true`) without
///   materializing the entire buffer, and aggregate fenced-code highlighting caps stay bounded.
/// - Outline popup with > 200 headings renders via virtualized `show_rows` (painting only the
///   visible window, never all 250 headings).
/// - Multi-hundred-block document renders with viewport culling (painting far fewer blocks than
///   total blocks) and stays idle-calm.
#[test]
fn h6_and_h7_large_rope_truncation_outline_virtualization_and_block_viewport_culling() {
    // 1. H6: > 2.4 MiB rope parses bounded prefix without OOM
    let mut huge = String::with_capacity(2_500_000);
    huge.push_str("# Huge Markdown\n\n");
    let line = "This is a realistic markdown paragraph line with enough bytes to grow fast.\n\n";
    while huge.len() < 2_450_000 {
        huge.push_str(line);
    }
    huge.push_str("## Tail Beyond 2 MiB Cap\n");
    let huge_rope = crag_core::ropey::Rope::from_str(&huge);
    assert!(huge_rope.len_bytes() > 2 * 1024 * 1024);
    let parsed_huge = parse_markdown_rope(&huge_rope, None, None);
    assert!(
        parsed_huge.truncated_large_file,
        "document > 2 MiB must set truncated_large_file"
    );
    assert!(
        parsed_huge
            .resolve_heading_slug("tail-beyond-2-mib-cap")
            .is_none(),
        "tail past 2 MiB cap must not be parsed"
    );

    // Aggregate fenced-code highlight cap (> 64 code blocks)
    let mut many_code = String::from("# Many Fences\n\n");
    for i in 0..80 {
        let _ = write!(
            many_code,
            "```rust\nfn fence_{i}() -> usize {{ {i} }}\n```\n\n"
        );
    }
    let code_doc = parse_markdown_rope(&crag_core::ropey::Rope::from_str(&many_code), None, None);
    let highlighted_blocks = code_doc
        .blocks
        .iter()
        .filter(|b| {
            matches!(
                b,
                MarkdownBlock::CodeBlock {
                    syntax: Some(_),
                    ..
                }
            )
        })
        .count();
    let total_code_blocks = code_doc
        .blocks
        .iter()
        .filter(|b| matches!(b, MarkdownBlock::CodeBlock { .. }))
        .count();
    assert_eq!(total_code_blocks, 80);
    assert!(
        highlighted_blocks <= 64,
        "fenced code highlighting must obey aggregate 64-block cap, got {highlighted_blocks}"
    );

    // 2. H7: Outline popup > 200 headings + large 400-block document viewport culling
    let dir = TestTempDir::new();
    let md_path = dir.path().join("big_doc.md");
    let mut big = String::from("# Master Index\n\n");
    for i in 0..240 {
        let _ = write!(
            big,
            "## OutlineEntry{i:03}\n\nBlockBodyMarker{i:03} content line.\n\n"
        );
    }
    std::fs::write(&md_path, &big).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = None;
    app.open_file_at(&md_path, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);

    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let out_doc = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    assert!(
        app.syntax
            .markdown_cache
            .get(&bid)
            .unwrap()
            .1
            .headings
            .len()
            > 200
    );

    // Count how many distinct BlockBodyMarkerXXX galleys were actually painted on screen:
    // viewport culling must skip the vast majority of the 240 sections!
    let mut painted_texts = Vec::new();
    for cs in &out_doc.shapes {
        collect_text_rects(&cs.shape, &mut painted_texts);
    }
    let painted_body_markers = painted_texts
        .iter()
        .filter(|(t, _)| t.contains("BlockBodyMarker"))
        .count();
    assert!(
        painted_body_markers > 0 && painted_body_markers < 60,
        "viewport culling must paint only visible blocks (expected < 60 of 240, got {painted_body_markers})"
    );

    // Open Outline ▾ popup with 241 headings: `show_rows` virtualization must paint only ~15-25 rows!
    let out_outline =
        click_in(&ctx, &mut app, &out_doc, "Outline ▾", 1400.0, 800.0).expect("Outline button");
    let mut outline_texts = Vec::new();
    for cs in &out_outline.shapes {
        collect_text_rects(&cs.shape, &mut outline_texts);
    }
    let painted_outline_entries = outline_texts
        .iter()
        .filter(|(t, _)| t.contains("OutlineEntry"))
        .count();
    assert!(
        painted_outline_entries > 0 && painted_outline_entries < 80,
        "Outline popup must virtualize 241 headings via show_rows (got {painted_outline_entries} painted entries)"
    );
}

/// M4 & M5 (P1):
/// - Entering `Split` from a scrolled `Code` view defers initial scroll sync until preview
///   measures non-zero content height, then jumps `preview_scroll_y` to match editor scroll.
/// - Preview mouse-wheel scrolling drives the editor's `scroll_y` in `Split` mode.
/// - Scroll sync stays monotonic and accurate when lines are **folded** AND **soft-wrapped**.
/// - Same buffer open simultaneously in `Split` and `Preview` across two groups stays independent.
#[test]
fn m4_and_m5_initial_split_sync_preview_wheel_scroll_and_monotonicity_with_folds_and_wrap() {
    let dir = TestTempDir::new();
    let md_path = dir.path().join("sync.md");
    let mut body = String::from("# Scroll Sync Doc\n\n");
    for i in 0..90 {
        let _ = write!(
            body,
            "## Chapter {i}\n\n\
             Paragraph {i} contains enough prose to wrap across multiple visual rows when soft word wrapping is turned on in the split editor pane.\n\n"
        );
    }
    std::fs::write(&md_path, &body).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = None;
    app.open_file_at(&md_path, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();
    let gid = app.workspace.active_group_id;

    // 1. M4: Scroll editor in Code mode BEFORE ever opening Preview/Split
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(gid)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.scroll_y = 900.0;
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));

    // Toggle Code -> Split: preview_content_height is initially 0.0, so pending_initial_sync_from_editor
    // must apply after first layout measures content height!
    app.execute_action(&ctx, ActionId::ToggleMarkdownPreview);
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Split));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));

    let prev_y_initial = app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .markdown_view
        .preview_scroll_y;
    assert!(
        prev_y_initial > 200.0,
        "entering Split from scrolled Code editor must sync preview_scroll_y after first layout, got {prev_y_initial}"
    );

    // 2. M5: Wheel-scrolling the preview pane (right half) drives editor scroll_y!
    let editor_before_wheel = app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .scroll_y;
    let preview_center = Pos2::new(1100.0, 450.0);
    let mut wheel_raw = make_raw(1400.0, 800.0);
    wheel_raw.events.push(Event::PointerMoved(preview_center));
    wheel_raw.events.push(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: Vec2::new(0.0, -320.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, wheel_raw);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let editor_after_wheel = app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .scroll_y;
    assert!(
        editor_after_wheel > editor_before_wheel + 20.0,
        "mouse wheel scrolling preview must drive editor scroll_y downward ({editor_before_wheel} -> {editor_after_wheel})"
    );

    // 3. M5: Enable soft-wrap AND collapse a 40-line fold; verify top_source_line_f32,
    // editor_line_to_preview_y, and reverse mapping stay strictly monotonic and finite.
    app.cfg.soft_wrap = true;
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(gid)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.custom_folds.push(FoldRegion {
            start_line: 10,
            end_line: 50,
            kind: FoldKind::Block,
            placeholder: "{...}".into(),
        });
        tab.view.collapsed_folds.insert(10);
        tab.view.scroll_y = 0.0;
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));

    let total_lines = app.workspace.vfs.get(bid).unwrap().len_lines();
    let lh = editor_line_height(&app.cfg).max(1.0);
    let (anchors, max_prev) = {
        let tab = app
            .workspace
            .splits
            .find_group(gid)
            .and_then(|g| g.active_tab())
            .unwrap();
        (
            tab.view.markdown_view.block_y_anchors.clone(),
            tab.view.markdown_view.max_preview_scroll_y(),
        )
    };
    assert!(max_prev > 100.0);

    let mut prev_src_line = 0.0_f32;
    let mut prev_mapped_y = 0.0_f32;
    for step in 0..=40 {
        let sy = step as f32 * 40.0;
        let top_line = {
            let tab = app
                .workspace
                .splits
                .find_group_mut(gid)
                .and_then(|g| g.active_tab_mut())
                .unwrap();
            tab.view.scroll_y = sy;
            tab.view.top_source_line_f32(total_lines, lh)
        };
        assert!(top_line.is_finite());
        assert!(
            top_line + 1e-4 >= prev_src_line,
            "top_source_line_f32 went backward under wrap+fold: {prev_src_line} -> {top_line}"
        );
        let mapped_y = editor_line_to_preview_y(top_line, total_lines, &anchors, max_prev);
        assert!(mapped_y.is_finite());
        assert!(
            mapped_y + 1e-4 >= prev_mapped_y,
            "editor_line_to_preview_y went backward: {prev_mapped_y} -> {mapped_y}"
        );
        prev_src_line = top_line;
        prev_mapped_y = mapped_y;
    }

    // Reverse sweep preview_y -> editor line -> editor scroll_y must also be monotonic
    let mut prev_rev_y = 0.0_f32;
    for step in 0..=40 {
        let py = (step as f32 / 40.0) * max_prev;
        let line = preview_y_to_editor_line(py, total_lines, &anchors, max_prev);
        let tab = app
            .workspace
            .splits
            .find_group(gid)
            .and_then(|g| g.active_tab())
            .unwrap();
        let ed_y = tab
            .view
            .scroll_y_for_source_line_f32(line, total_lines, lh, 600.0);
        assert!(ed_y.is_finite());
        assert!(
            ed_y + 1e-4 >= prev_rev_y,
            "reverse scroll sync went backward under wrap+fold: {prev_rev_y} -> {ed_y}"
        );
        prev_rev_y = ed_y;
    }

    // 4. Same buffer open simultaneously in Split (group 1) and Preview (group 2)
    app.execute_action(&ctx, ActionId::SplitRight);
    let gid2 = app.workspace.active_group_id;
    assert_ne!(gid, gid2);
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 800.0));
    let mode_g1 = app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .map(|t| t.view.markdown_view.mode);
    let mode_g2 = app
        .workspace
        .splits
        .find_group(gid2)
        .and_then(|g| g.active_tab())
        .map(|t| t.view.markdown_view.mode);
    assert_eq!(mode_g1, Some(MarkdownViewMode::Split));
    assert_eq!(mode_g2, Some(MarkdownViewMode::Preview));
}

/// L5: Centralized `is_buffer_markdown_preview_eligible` returns consistent results across `.md`,
/// manual Markdown override, non-Markdown code files, binary buffers, and SVG/image buffers.
#[test]
fn l5_markdown_preview_eligibility_helper_is_consistent() {
    let dir = TestTempDir::new();
    let md_path = dir.path().join("doc.md");
    let rs_path = dir.path().join("main.rs");
    let svg_path = dir.path().join("icon.svg");
    std::fs::write(&md_path, "# Hi\n").unwrap();
    std::fs::write(&rs_path, "fn main() {}\n").unwrap();
    super::write_svg(&svg_path, 32, 32, "#123456");

    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&md_path, Some(0), Some(0));
    let md_bid = app.active_buffer_id().unwrap();
    assert!(app.is_buffer_markdown_preview_eligible(md_bid));

    app.open_file_at(&rs_path, Some(0), Some(0));
    let rs_bid = app.active_buffer_id().unwrap();
    assert!(!app.is_buffer_markdown_preview_eligible(rs_bid));

    app.open_file_at(&svg_path, Some(0), Some(0));
    let svg_bid = app.active_buffer_id().unwrap();
    assert!(!app.is_buffer_markdown_preview_eligible(svg_bid));

    // Binary .md buffer is ineligible
    if let Some(b) = app.workspace.vfs.get_mut(md_bid) {
        b.is_binary = true;
    }
    assert!(!app.is_buffer_markdown_preview_eligible(md_bid));
}
