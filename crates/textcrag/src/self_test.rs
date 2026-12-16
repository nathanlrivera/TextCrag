//! Headless UI & Engine smoke verification (`textcrag --self-test`):
//! Exercises workspace indexing, splits, syntax highlighting, Search All, Find in Files,
//! Side-by-Side Diff, 3-Way Merge, Commit pane, Git Log graph, and Settings dialog
//! geometry stability across real `egui` frames.

use crate::app::{init_app_context, TextCragApp};
use crate::brand::{encode_brand_ico, rasterize_icon_rgba};
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crate::popups::search_all::SearchAllTab;
use crate::popups::settings_dialog::SettingsSection;
use crate::widgets::stripe::ToolWindowId;
use crag_vcs::ThreeWayDocument;
use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static SELF_TEST_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn create_unique_self_test_dir() -> Option<PathBuf> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for _ in 0..64 {
        let seq = SELF_TEST_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = base.join(format!("textcrag_self_test_{pid}_{nanos}_{seq}"));
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Some(candidate),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

/// Runs the deterministic 11-frame headless self-test suite invoked by `textcrag --self-test`.
pub(crate) fn run_headless_self_test() -> Result<String, String> {
    macro_rules! ensure {
        ($cond:expr, $($arg:tt)+) => {
            if !($cond) {
                return Err(format!($($arg)+));
            }
        };
    }
    macro_rules! ensure_eq {
        ($left:expr, $right:expr, $($arg:tt)+) => {
            let (l, r) = (&($left), &($right));
            if l != r {
                return Err(format!("{}: left={l:?}, right={r:?}", format_args!($($arg)+)));
            }
        };
    }

    struct TempDirCleanup(Option<PathBuf>);
    impl Drop for TempDirCleanup {
        fn drop(&mut self) {
            if let Some(dir) = self.0.take() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    ensure!(
        !encode_brand_ico(&[16]).is_empty(),
        "Basalt Monolith ICO encoder should produce a non-empty payload"
    );
    ensure!(
        rasterize_icon_rgba(32, true).len() == 32 * 32 * 4,
        "Basalt Monolith macOS icon rasterizer should produce 32x32 RGBA"
    );

    let ctx = egui::Context::default();
    init_app_context(&ctx);

    let Some(root) = create_unique_self_test_dir() else {
        return Err("Could not create ephemeral self-test workspace directory".into());
    };
    let _temp_cleanup = TempDirCleanup(Some(root.clone()));

    let cargo_toml = root.join("Cargo.toml");
    std::fs::write(
        &cargo_toml,
        "[workspace]\nmembers = [\"crates/textcrag\"]\n\n[workspace.package]\nname = \"TextCrag\"\nversion = \"1.0.0\"\n",
    )
    .map_err(|e| format!("Failed to write self-test Cargo.toml: {e}"))?;

    let main_rs = root
        .join("crates")
        .join("textcrag")
        .join("src")
        .join("main.rs");
    if let Some(parent) = main_rs.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create self-test fixture directories: {e}"))?;
    }
    std::fs::write(
        &main_rs,
        "//! TextCrag standalone self-test fixture.\npub fn textcrag_probe() -> &'static str {\n    \"TextCrag\"\n}\nfn main() {\n    let _ = textcrag_probe();\n}\n",
    )
    .map_err(|e| format!("Failed to write self-test main.rs: {e}"))?;

    let mut app = TextCragApp::new(None, None, None, true);
    app.open_project_folder(root.clone(), true);

    ensure!(
        app.workspace.workspace_index.file_count() >= 2,
        "WorkspaceIndex should discover synthetic self-test fixture files"
    );

    // Open Cargo.toml & crates/textcrag/src/main.rs in splits
    app.open_file_at(&cargo_toml, Some(0), Some(0));
    app.execute_action(&ctx, crag_core::ActionId::SplitRight);
    app.open_file_at(&main_rs, Some(0), Some(0));

    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0));
    let raw_input = egui::RawInput {
        screen_rect: Some(screen),
        focused: true,
        ..egui::RawInput::default()
    };

    fn shapes_contain_text(shapes: &[egui::epaint::ClippedShape], needle: &str) -> bool {
        fn visit(shape: &egui::Shape, needle: &str) -> bool {
            match shape {
                egui::Shape::Text(ts) => ts.galley.text().contains(needle),
                egui::Shape::Vec(v) => v.iter().any(|s| visit(s, needle)),
                _ => false,
            }
        }
        shapes.iter().any(|cs| visit(&cs.shape, needle))
    }

    // Frame 1: Normal Dark UI with 36px Left Icon Rail (Commit badge), Project + Git Log + Splits
    app.panels.open_left_tw = Some(ToolWindowId::Project);
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    let out1 = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(
        out1.shapes.len() > 50,
        "Expected rich TextCrag UI painted shapes"
    );

    // Frame 2: Unified Command Palette (`>` Actions query + All) & Commit Pane
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.modals.search_all.open_with(SearchAllTab::All);
    app.modals.search_all.query = ">Theme".into();
    let _ = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    let out2 = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(out2.shapes.len() > 50, "Expected painted shapes in frame 2");
    ensure!(
        shapes_contain_text(&out2.shapes, "Theme:"),
        "Unified Command Palette `>Theme` should surface Theme switching entries"
    );
    let mut esc_inp = raw_input.clone();
    esc_inp.events.push(egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = ctx.run(esc_inp, |ctx| app.render_frame(ctx));
    ensure!(
        !app.modals.search_all.open,
        "Escape should dismiss Command Palette"
    );

    // Frame 3: Find in Files with Live Editable Preview
    app.modals
        .find_in_files
        .trigger(false, Some("TextCrag".into()), Some(&root));
    app.modals
        .find_in_files
        .recompute(Some(&root), &app.workspace.vfs, &HashSet::new());
    let out3 = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(out3.shapes.len() > 50, "Expected painted shapes in frame 3");
    app.modals.find_in_files.open = false;

    // Frame 4: Side-by-Side Diff Document Tab
    let diff_id = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("self_test_diff".into()),
        tab_title: "Diff: sample.rs".into(),
        tooltip: "Self-Test Diff (Before vs After)".into(),
        left: DiffPaneSpec {
            label: "Before".into(),
            text: "fn a() {\n    let x = 1;\n}\n",
            editable: false,
        },
        right: DiffPaneSpec {
            label: "After".into(),
            text: "fn a() {\n    let x = 2;\n    let y = 3;\n}\n",
            editable: true,
        },
        target_right_path: None,
    });
    ensure_eq!(
        app.active_diff_tab_id(),
        Some(diff_id),
        "Expected newly opened diff tab to be active"
    );
    let out4 = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(out4.shapes.len() > 50, "Expected painted shapes in frame 4");
    app.execute_action(&ctx, crag_core::ActionId::CloseTab);
    ensure_eq!(app.active_diff_tab_id(), None, "Expected diff tab to close");

    // Frame 5: First-Class 3-Way Merge Conflict Resolver Tab + Limestone Light Theme
    app.cfg.theme = crag_core::ThemeKind::LimestoneLight;
    let doc = ThreeWayDocument::from_three_blobs(
        "a\nb\nc\n",
        "a_ours\nb\nc\n",
        "a_theirs\nb\nc_theirs\n",
    );
    let merge_id = app.open_merge_tab("conflict.rs".into(), doc, None);
    ensure_eq!(
        app.active_merge_tab_id(),
        Some(merge_id),
        "Expected newly opened merge tab to be active"
    );
    let out5 = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(out5.shapes.len() > 50, "Expected painted shapes in frame 5");
    app.execute_action(&ctx, crag_core::ActionId::CloseTab);
    ensure_eq!(
        app.active_merge_tab_id(),
        None,
        "Expected merge tab to close"
    );

    // Frame 6: Lossless JSON Format + Minify (preserving original key order) back in Graphite Slate
    app.cfg.theme = crag_core::ThemeKind::GraphiteSlate;
    let json_bid = app
        .workspace
        .vfs
        .new_untitled("payload.json", "{\"z\":1,\"a\":2,\"m\":[true,false]}");
    app.open_buffer_in_active_group(json_bid);
    app.execute_action(&ctx, crag_core::ActionId::FormatJson);
    let formatted_json = app
        .workspace
        .vfs
        .get(json_bid)
        .map_or_default(crag_core::TextBuffer::text);
    ensure!(
        formatted_json.contains('\n')
            && formatted_json.find("\"z\"") < formatted_json.find("\"a\""),
        "FormatJson should pretty-print while preserving original key order"
    );
    app.execute_action(&ctx, crag_core::ActionId::MinifyJson);
    let minified_json = app
        .workspace
        .vfs
        .get(json_bid)
        .map_or_default(crag_core::TextBuffer::text);
    ensure_eq!(
        minified_json,
        "{\"z\":1,\"a\":2,\"m\":[true,false]}",
        "MinifyJson mismatch"
    );
    app.execute_action(&ctx, crag_core::ActionId::FormatJson);
    let out6 = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(out6.shapes.len() > 50, "Expected painted shapes in frame 6");

    // Frame 7: Rainbow CSV + PlainLog Syntax Rendering
    let csv_bid = app
        .workspace
        .vfs
        .new_untitled("data.csv", "id,name,role\n1,Alice,Admin\n2,Bob,Dev\n");
    app.open_buffer_in_active_group(csv_bid);
    let out7a = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(
        out7a.shapes.len() > 50,
        "Expected painted shapes in frame 7a"
    );

    let log_bid = app.workspace.vfs.new_untitled(
        "server.log",
        "2026-04-01 10:00:00 INFO Server started\n2026-04-01 10:00:01 WARN Slow query\n2026-04-01 10:00:02 ERROR Connection reset\n",
    );
    app.open_buffer_in_active_group(log_bid);
    let out7b = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(
        out7b.shapes.len() > 50,
        "Expected painted shapes in frame 7b"
    );

    // Phase 5 Live Regex Log Filter smoke test on server.log (match, invert, clear)
    let log_total_lines = app
        .workspace
        .vfs
        .get(log_bid)
        .map_or(0, crag_core::TextBuffer::len_lines);
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.log_filter.opts.query = "ERROR".into();
    }
    let out7b_filt = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    let expected_badge = format!("1 / {log_total_lines} lines");
    ensure!(
        shapes_contain_text(&out7b_filt.shapes, &expected_badge),
        "Live Log Filter should paint '{expected_badge}' on server.log"
    );
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        ensure_eq!(
            tab.view.log_filter.visible_lines.as_deref(),
            Some(&vec![2usize]),
            "Filtered log visible lines mismatch"
        );
        tab.view.log_filter.opts.invert = true;
    }
    let _ = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        ensure_eq!(
            tab.view.log_filter.match_count,
            log_total_lines.saturating_sub(1),
            "Inverted log filter match count mismatch"
        );
        tab.view.log_filter.opts.invert = false;
        tab.view.log_filter.clear();
    }

    // Phase 5 incremental Tree-sitter edit transaction on an untitled Rust buffer
    let rs_bid = app
        .workspace
        .vfs
        .new_untitled("inc_probe.rs", "fn main() {\n    let x = 1;\n}\n");
    app.open_buffer_in_active_group(rs_bid);
    app.ensure_syntax_fresh(rs_bid);
    if let Some(b) = app.workspace.vfs.get_mut(rs_bid) {
        let pos = b.text().find("let x = 1;").unwrap_or(0);
        let cpos = b.rope.byte_to_char(pos);
        let carets = crag_core::CaretSet::single(cpos);
        b.apply_transaction(
            vec![crag_core::TextEdit {
                start: cpos,
                removed: String::new(),
                inserted: "let added = 42;\n    ".into(),
            }],
            carets.clone(),
            carets,
            crag_core::UndoGroupKind::Atomic,
        );
    }
    app.ensure_syntax_fresh(rs_bid);
    ensure!(
        app.syntax
            .syntax_cache
            .get(&rs_bid)
            .is_some_and(|s| s.lines.len() >= 4
                && s.lines[1]
                    .iter()
                    .any(|sp| sp.kind == crag_syntax::TokenKind::Keyword)),
        "Incremental Tree-sitter edit should refresh syntax snapshot with Keyword span"
    );

    // Frame 7b: Soft-Wrap + tabbed/CJK/emoji buffer with manual language override
    let wrap_bid = app.workspace.vfs.new_untitled(
        "unicode_wrap.txt",
        "\t日本語テスト 🚀 alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau\nsecond\tline\n",
    );
    if let Some(b) = app.workspace.vfs.get_mut(wrap_bid) {
        b.language_override = Some("Markdown".into());
    }
    app.cfg.soft_wrap = true;
    app.open_buffer_in_active_group(wrap_bid);
    let out7c = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(
        out7c.shapes.len() > 50,
        "Expected painted shapes in frame 7c"
    );
    app.cfg.soft_wrap = false;
    app.open_buffer_in_active_group(log_bid);

    // Frame 7c: Floating top-right Ctrl+F overlay on server.log (2 frames for egui::Area sizing pass)
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.find_bar.open = true;
        tab.view.find_bar.opts.query = "INFO".into();
        if let Some(b) = app.workspace.vfs.get(log_bid) {
            tab.view.find_bar.recompute(b, None);
        }
    }
    let _ = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    let out_find = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(
        out_find.shapes.len() > 50,
        "Expected painted shapes for Find overlay"
    );
    ensure!(
        shapes_contain_text(&out_find.shapes, "1/1"),
        "Floating Ctrl+F overlay should paint match count '1/1' on server.log"
    );
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.find_bar.open = false;
    }

    // Frame 8: Command Palette `:line:col` jump (`Ctrl+G`)
    app.execute_action(&ctx, crag_core::ActionId::GotoLine);
    ensure!(
        app.modals.search_all.open,
        "GotoLine should open Command Palette"
    );
    app.modals.search_all.query = ":2:5".into();
    let mut jump_inp = raw_input.clone();
    jump_inp.events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let out8 = ctx.run(jump_inp, |ctx| app.render_frame(ctx));
    ensure!(out8.shapes.len() > 50, "Expected painted shapes in frame 8");
    ensure!(
        !app.modals.search_all.open,
        "Enter should close Command Palette after jump"
    );
    let caret_lc = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .and_then(|t| {
            app.workspace
                .vfs
                .get(log_bid)
                .map(|b| b.char_to_line_col(t.view.carets.primary().head))
        });
    ensure_eq!(
        caret_lc,
        Some((1, 4)),
        "Expected :2:5 jump to line 1, col 4"
    );

    // Frame 9: Settings Dialog stability & strict screen containment across mouse movement + section switches
    app.modals.settings_dialog.open = true;
    let sections = [
        SettingsSection::SystemSettings,
        SettingsSection::Appearance,
        SettingsSection::EditorGeneral,
        SettingsSection::EditorTabs,
        SettingsSection::EditorFont,
        SettingsSection::Keymap,
    ];
    let mut baseline: Option<egui::Rect> = None;
    for step in 0..12usize {
        app.modals.settings_dialog.section = sections[step % sections.len()];
        let mut inp = raw_input.clone();
        inp.events.push(egui::Event::PointerMoved(egui::pos2(
            260.0 + (step as f32) * 37.0,
            180.0 + (step as f32) * 23.0,
        )));
        let _ = ctx.run(inp, |ctx| app.render_frame(ctx));
        let Some(r) = app.modals.settings_dialog.last_window_rect else {
            return Err("Settings window rect should be recorded".into());
        };
        ensure!(
            screen.contains_rect(r.shrink(1.0)),
            "Settings window {r:?} overflowed screen {screen:?}"
        );
        if step >= 2 {
            if let Some(b) = baseline {
                ensure!(
                    (r.width() - b.width()).abs() < 0.5 && (r.height() - b.height()).abs() < 0.5,
                    "Settings window size drifted: baseline={b:?} current={r:?}"
                );
            } else {
                baseline = Some(r);
            }
        }
    }
    app.modals.settings_dialog.open = false;

    // Frame 10: Help -> About dialog and embedded symbol/emoji glyph rendering verification.
    app.modals.about_dialog.open = true;
    let out_about = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(
        out_about.shapes.len() > 20,
        "Expected painted shapes for Help -> About"
    );
    let Some(r) = app.modals.about_dialog.last_window_rect else {
        return Err("AboutDialog window rect should be recorded".into());
    };
    ensure!(
        screen.contains_rect(r.shrink(1.0)),
        "AboutDialog {r:?} overflowed screen {screen:?}"
    );
    app.modals.about_dialog.open = false;

    // Frame 11: Unified macOS native titlebar mode (centered title + Search All chip).
    let expected_title = crate::macos_native::format_macos_window_title(
        app.workspace.project_root.as_deref(),
        Some("server.log"),
    );
    app.runtime.native_menu_bar_active = true;
    let out_titlebar = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    app.runtime.native_menu_bar_active = false;
    ensure!(
        out_titlebar.shapes.len() > 50,
        "Expected painted shapes in native titlebar frame"
    );
    ensure!(
        shapes_contain_text(&out_titlebar.shapes, &expected_title),
        "Native titlebar should render centered window title '{expected_title}'"
    );
    ensure!(
        shapes_contain_text(&out_titlebar.shapes, "Search All..."),
        "Native titlebar should render right-aligned 'Search All...' chip"
    );

    // Verify native image & SVG decoding end-to-end inside headless UI frames.
    let ico_path = root.join("self_test_icon.ico");
    std::fs::write(&ico_path, encode_brand_ico(&[16]))
        .map_err(|e| format!("Failed to write self-test ICO: {e}"))?;
    app.open_file_at(&ico_path, None, None);
    let ico_bid = app
        .active_buffer_id()
        .ok_or_else(|| "Expected active buffer for self-test ICO".to_string())?;
    let _ = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(
        matches!(
            app.workspace.image_cache.entries.get(&ico_bid).map(|e| &e.state),
            Some(crate::widgets::image_viewer::ImageLoadState::Ready(a)) if a.natural_width == 16 && a.natural_height == 16
        ),
        "Self-test ICO image should decode to Ready 16x16"
    );

    let svg_path = root.join("self_test_badge.svg");
    std::fs::write(
        &svg_path,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"32\"><rect width=\"64\" height=\"32\" fill=\"#4a88c7\"/></svg>",
    )
    .map_err(|e| format!("Failed to write self-test SVG: {e}"))?;
    app.open_file_at(&svg_path, None, None);
    let svg_bid = app
        .active_buffer_id()
        .ok_or_else(|| "Expected active buffer for self-test SVG".to_string())?;
    let _ = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(
        matches!(
            app.workspace.image_cache.entries.get(&svg_bid).map(|e| &e.state),
            Some(crate::widgets::image_viewer::ImageLoadState::Ready(a)) if a.natural_width == 64 && a.natural_height == 32
        ),
        "Self-test SVG image should decode to Ready 64x32"
    );

    // Verify native Markdown Preview (Code -> Split via ToggleMarkdownPreview + pure Preview GFM rendering).
    let md_path = root.join("self_test_notes.md");
    std::fs::write(
        &md_path,
        "# Self Test Markdown\n\n> [!NOTE]\n> GFM alert note.\n\n| ColA | ColB |\n| --- | --- |\n| AlphaVal | BetaVal |\n\n- [ ] Check preview\n\n```rust\nfn ok() {}\n```\n",
    )
    .map_err(|e| format!("Failed to write self-test Markdown: {e}"))?;
    app.open_file_at(&md_path, Some(0), Some(0));
    app.execute_action(&ctx, crag_core::ActionId::ToggleMarkdownPreview);
    let out_md_split = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(
        shapes_contain_text(&out_md_split.shapes, "Sync Scroll")
            && shapes_contain_text(&out_md_split.shapes, "Outline"),
        "Self-test Markdown Split preview should render Sync Scroll and Outline controls"
    );
    // Switch to pure Preview mode (source editor hidden) to prove rendered GFM elements
    // actually come from the Markdown preview renderer rather than the source code editor.
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view
            .markdown_view
            .set_mode(crate::widgets::markdown_preview::MarkdownViewMode::Preview);
    }
    let out_md_preview = ctx.run(raw_input.clone(), |ctx| app.render_frame(ctx));
    ensure!(
        shapes_contain_text(&out_md_preview.shapes, "Self Test Markdown")
            && shapes_contain_text(&out_md_preview.shapes, "GFM alert note.")
            && shapes_contain_text(&out_md_preview.shapes, "AlphaVal")
            && shapes_contain_text(&out_md_preview.shapes, "Check preview"),
        "Self-test pure Markdown Preview should paint rendered heading, alert, table, and task text"
    );
    ensure!(
        !shapes_contain_text(&out_md_preview.shapes, "# Self Test Markdown")
            && !shapes_contain_text(&out_md_preview.shapes, "[!NOTE]")
            && !shapes_contain_text(&out_md_preview.shapes, "- [ ] Check preview"),
        "Self-test pure Markdown Preview must hide raw Markdown syntax tokens from the source editor"
    );

    // Verify symbol & emoji glyph coverage on embedded Proportional and Monospace fonts.
    let prop_font = egui::FontId::proportional(crag_core::AppConfig::default().ui_font_size);
    let mono_font = egui::FontId::monospace(14.0);
    let mut missing_glyph: Option<String> = None;
    let _ = ctx.run(raw_input, |ctx| {
        ctx.fonts(|f| {
            for ch in ['✓', '⚠', '▾', '▶', '◀', '→', '🚀', '❤', '❄', '☆', '©']
            {
                if !f.has_glyph(&prop_font, ch) {
                    missing_glyph = Some(format!(
                        "Expected embedded Proportional font stack to render U+{:04X} ({ch})",
                        ch as u32
                    ));
                    break;
                }
                if !f.has_glyph(&mono_font, ch) {
                    missing_glyph = Some(format!(
                        "Expected embedded Monospace font stack to render U+{:04X} ({ch})",
                        ch as u32
                    ));
                    break;
                }
            }
        });
    });
    if let Some(err) = missing_glyph {
        return Err(err);
    }

    Ok(format!(
        "SELF_TEST_OK (indexed {} files, 11 UI frames verified)",
        app.workspace.workspace_index.file_count(),
    ))
}
