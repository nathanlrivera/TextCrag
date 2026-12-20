use super::super::harness::*;
use super::{
    active_caret_line, active_md_mode, find_glyph_pos, find_painted_image_rect,
    send_fresh_double_click, set_active_md_mode, write_svg,
};
use crate::app::*;
use crate::widgets::markdown_preview::MarkdownViewMode;
use crag_core::{Caret, CaretSet};
use egui::{Event, Key, Modifiers, Pos2};

/// H1 (P0): `Ctrl+Shift+V` (and `Cmd+Shift+V`) with `Event::Paste("clipboard text")` toggles
/// Markdown Preview without pasting into the buffer or losing selection; empty-clipboard release
/// (`Key::V` release-only with `command+shift`) also toggles without double-firing; plain `Ctrl+V`
/// still pastes normally.
#[test]
fn h1_ctrl_shift_v_toggles_preview_without_pasting_and_plain_ctrl_v_pastes() {
    let dir = TestTempDir::new();
    let md_path = dir.path().join("notes.md");
    let initial = "# Notes\n\nKeep this untouched.\n";
    std::fs::write(&md_path, initial).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&md_path, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();
    // Put an active selection in the editor so any unintended paste would overwrite it.
    let sel_carets = CaretSet::from_carets(vec![Caret::selection(9, 13)], 0, false);
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.carets = sel_carets.clone();
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Code));

    // 1. Populated clipboard: egui-winit delivers Event::Paste + command+shift modifiers (no Key::V press).
    let cmd_shift = Modifiers {
        command: true,
        shift: true,
        ctrl: !cfg!(target_os = "macos"),
        mac_cmd: cfg!(target_os = "macos"),
        alt: false,
    };
    let mut raw_paste = make_raw(1400.0, 900.0);
    raw_paste.events = vec![
        Event::ModifiersChanged(cmd_shift),
        Event::Paste("CLIPBOARD_SHOULD_NOT_PASTE".into()),
    ];
    app.preprocess_raw_input(&ctx, &mut raw_paste);
    let _ = run_frame(&ctx, &mut app, raw_paste);

    assert_eq!(
        active_md_mode(&app),
        Some(MarkdownViewMode::Split),
        "Ctrl+Shift+V with Event::Paste must toggle Code -> Split"
    );
    let buf = app.workspace.vfs.get(bid).unwrap();
    assert_eq!(buf.text(), initial, "buffer text must remain untouched");
    assert!(!buf.is_dirty(), "buffer must remain clean");
    let current_carets = app
        .workspace
        .splits
        .find_group(app.workspace.active_group_id)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .carets
        .clone();
    assert_eq!(current_carets, sel_carets, "selection must be preserved");

    // Key::V release following the rewritten Event::Paste must NOT double-toggle back to Code!
    let mut raw_rel_after_paste = make_raw(1400.0, 900.0);
    raw_rel_after_paste.events = vec![
        Event::ModifiersChanged(cmd_shift),
        Event::Key {
            key: Key::V,
            physical_key: Some(Key::V),
            pressed: false,
            repeat: false,
            modifiers: cmd_shift,
        },
    ];
    app.preprocess_raw_input(&ctx, &mut raw_rel_after_paste);
    let _ = run_frame(&ctx, &mut app, raw_rel_after_paste);
    assert_eq!(
        active_md_mode(&app),
        Some(MarkdownViewMode::Split),
        "Key::V release after already-handled paste chord must not double-toggle"
    );

    // 2. Empty clipboard: egui-winit swallows key-down completely and emits only Key::V release.
    let mut raw_empty_rel = make_raw(1400.0, 900.0);
    raw_empty_rel.events = vec![
        Event::ModifiersChanged(cmd_shift),
        Event::Key {
            key: Key::V,
            physical_key: Some(Key::V),
            pressed: false,
            repeat: false,
            modifiers: cmd_shift,
        },
    ];
    app.preprocess_raw_input(&ctx, &mut raw_empty_rel);
    let _ = run_frame(&ctx, &mut app, raw_empty_rel);
    assert_eq!(
        active_md_mode(&app),
        Some(MarkdownViewMode::Code),
        "empty-clipboard Ctrl+Shift+V (release-only) must toggle Split -> Code"
    );
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), initial);
    assert!(!app.workspace.vfs.get(bid).unwrap().is_dirty());

    // 3. Fallback path without preprocess_raw_input (headless ctx.run directly with Event::Paste + command+shift)
    let mut raw_direct = make_raw(1400.0, 900.0);
    raw_direct.events = vec![
        Event::ModifiersChanged(Modifiers::COMMAND | Modifiers::SHIFT),
        Event::Paste("DIRECT_SHOULD_NOT_PASTE".into()),
    ];
    let _ = run_frame(&ctx, &mut app, raw_direct);
    assert_eq!(
        active_md_mode(&app),
        Some(MarkdownViewMode::Split),
        "render_frame fallback normalization must also toggle Code -> Split without pasting"
    );
    assert_eq!(app.workspace.vfs.get(bid).unwrap().text(), initial);

    // Clear shifted_v_keydown_seen by releasing modifiers, return to Code mode, then verify plain Ctrl+V pastes.
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    set_active_md_mode(&mut app, MarkdownViewMode::Code);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    let plain_cmd = Modifiers {
        command: true,
        shift: false,
        ctrl: !cfg!(target_os = "macos"),
        mac_cmd: cfg!(target_os = "macos"),
        alt: false,
    };
    let mut raw_plain_paste = make_raw(1400.0, 900.0);
    raw_plain_paste.events = vec![
        Event::ModifiersChanged(plain_cmd),
        Event::Paste("PASTED_OK".into()),
    ];
    app.preprocess_raw_input(&ctx, &mut raw_plain_paste);
    let _ = run_frame(&ctx, &mut app, raw_plain_paste);

    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Code));
    let after_plain = app.workspace.vfs.get(bid).unwrap().text();
    assert!(
        after_plain.contains("PASTED_OK"),
        "plain Ctrl+V must still paste clipboard text, got:\n{after_plain}"
    );
}

/// H5 (P0) & L1 (P2): Real pointer double-click on a heading, paragraph, table body row, local
/// image, and code block in pure `Preview` mode switches to `Split` and moves the editor caret to
/// the exact 0-based source line (specifically verifying table body rows hit `header + 2`, NOT
/// the Markdown delimiter row `header + 1`).
#[test]
fn h5_and_l1_double_click_preview_blocks_switches_to_split_at_exact_source_lines() {
    let dir = TestTempDir::new();
    let img_path = dir.path().join("figure.svg");
    write_svg(&img_path, 160, 48, "#3a7bd5");
    let md_path = dir.path().join("nav.md");
    // Line indices (0-based):
    // 0: # Top Document
    // 1: (empty)
    // 2: ## Target Heading
    // 3: (empty)
    // 4: Unique paragraph target text.
    // 5: (empty)
    // 6: | ColA | ColB |
    // 7: | --- | --- |
    // 8: | FirstBodyCell | Beta |
    // 9: | SecondBodyCell | Delta |
    // 10: (empty)
    // 11: ![Figure](./figure.svg)
    // 12: (empty)
    // 13: ```rust
    // 14: fn code_target_line() {}
    // 15: ```
    let content = "\
# Top Document

## Target Heading

Unique paragraph target text.

| ColA | ColB |
| --- | --- |
| FirstBodyCell | Beta |
| SecondBodyCell | Delta |

![Figure](./figure.svg)

```rust
fn code_target_line() {}
```
";
    std::fs::write(&md_path, content).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = None;
    app.open_file_at(&md_path, Some(0), Some(0));

    // 1. Double-click heading (line 2)
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let heading_rect = find_text_rect(&out, "Target Heading").expect("heading rect");
    let _ = send_fresh_double_click(&ctx, &mut app, heading_rect.center(), 1400.0, 900.0);
    assert_eq!(
        active_md_mode(&app),
        Some(MarkdownViewMode::Split),
        "double-clicking heading in Preview must switch to Split"
    );
    assert_eq!(active_caret_line(&app), 2, "heading source line");

    // 2. Double-click ordinary paragraph (line 4)
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);
    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let para_rect = find_text_rect(&out, "Unique paragraph target text.").expect("paragraph rect");
    let _ = send_fresh_double_click(&ctx, &mut app, para_rect.center(), 1400.0, 900.0);
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Split));
    assert_eq!(active_caret_line(&app), 4, "paragraph source line");

    // 3. Double-click first table body row (line 8, NOT delimiter row line 7 — verifies L1!)
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);
    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let row1_rect = find_text_rect(&out, "FirstBodyCell").expect("table body row 1 rect");
    let _ = send_fresh_double_click(&ctx, &mut app, row1_rect.center(), 1400.0, 900.0);
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Split));
    assert_eq!(
        active_caret_line(&app),
        8,
        "first table body row must jump to line 8 (not delimiter line 7)"
    );

    // 4. Double-click second table body row (line 9)
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);
    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let row2_rect = find_text_rect(&out, "SecondBodyCell").expect("table body row 2 rect");
    let _ = send_fresh_double_click(&ctx, &mut app, row2_rect.center(), 1400.0, 900.0);
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Split));
    assert_eq!(active_caret_line(&app), 9, "second table body row line 9");

    // 5. Double-click decoded local image (line 11)
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let img_rect = find_painted_image_rect(&out, 40.0).expect("painted local image mesh rect");
    let _ = send_fresh_double_click(&ctx, &mut app, img_rect.center(), 1400.0, 900.0);
    assert_eq!(
        active_md_mode(&app),
        Some(MarkdownViewMode::Split),
        "double-clicking local image in Preview must switch to Split"
    );
    assert_eq!(active_caret_line(&app), 11, "local image source line 11");

    // 6. Double-click code block (line 13)
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);
    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let code_rect = find_text_rect(&out, "code_target_line").expect("code block rect");
    let _ = send_fresh_double_click(&ctx, &mut app, code_rect.center(), 1400.0, 900.0);
    assert_eq!(active_md_mode(&app), Some(MarkdownViewMode::Split));
    assert_eq!(active_caret_line(&app), 13, "code block source line 13");
}

/// M9 (P1): Adjacent links `[First](https://a.example/one)[Second](https://b.example/two)` —
/// clicking or right-clicking the LEFT half of the first character of `Second` activates/copies
/// `b.example/two`, never `a.example/one`; wrapped links also click and right-click Copy Link
/// accurately, and trailing whitespace past a link hits nothing.
#[test]
fn m9_adjacent_and_wrapped_link_hit_testing_clicks_and_copies_exact_target() {
    let dir = TestTempDir::new();
    let md_path = dir.path().join("links.md");
    std::fs::write(
        &md_path,
        "# Links\n\n[First](https://a.example/one)[Second](https://b.example/two)\n\n\
         Introductory prefix words before a [very long descriptive wrapped hyperlink label that spans across multiple rendered preview lines](https://wrapped.example/target) trailing text.\n",
    )
    .unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = None;
    app.open_file_at(&md_path, Some(0), Some(0));
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);

    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Galley text is "FirstSecond": indices 0..5 are "First", indices 5..11 are "Second".
    // Click left quarter of 'S' (char index 5, frac_x = 0.15) — previously mis-hit "First"!
    let second_left_pos =
        find_glyph_pos(&out, "FirstSecond", 5, 0.15).expect("left half of 'S' in Second");
    let _ = send_click(&ctx, &mut app, second_left_pos, 1400.0, 900.0);
    assert_eq!(
        app.modals.pending_external_url.as_deref(),
        Some("https://b.example/two"),
        "clicking left half of 'Second' must open Second's destination, never First's"
    );
    app.modals.pending_external_url = None;
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Right-click left quarter of 'S' -> Copy Link must copy Second's destination.
    let out_ctx = send_right_click(&ctx, &mut app, second_left_pos, 1400.0, 900.0);
    assert!(
        click_in(&ctx, &mut app, &out_ctx, "Copy Link", 1400.0, 900.0).is_some(),
        "Copy Link context menu item expected on right-click of Second"
    );
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some("https://b.example/two")
    );

    // Click right side of 't' in "First" (char index 4, frac_x = 0.85) -> opens First.
    let first_right_pos =
        find_glyph_pos(&out, "FirstSecond", 4, 0.85).expect("right half of 't' in First");
    let _ = send_click(&ctx, &mut app, first_right_pos, 1400.0, 900.0);
    assert_eq!(
        app.modals.pending_external_url.as_deref(),
        Some("https://a.example/one"),
        "clicking right half of 'First' must open First's destination"
    );
    app.modals.pending_external_url = None;

    // Click whitespace well past the right end of "FirstSecond" -> must NOT activate any link.
    let para_rect = find_text_rect(&out, "FirstSecond").expect("adjacent links rect");
    let past_end = Pos2::new(para_rect.max.x + 30.0, para_rect.center().y);
    let _ = send_click(&ctx, &mut app, past_end, 1400.0, 900.0);
    assert!(
        app.modals.pending_external_url.is_none(),
        "clicking whitespace past link end must not activate any link"
    );

    // Narrow viewport so the second paragraph wraps the link across rows; click a glyph in the
    // second half of the wrapped link text.
    let _ = run_frame(&ctx, &mut app, make_raw(420.0, 900.0));
    let out_narrow = run_frame(&ctx, &mut app, make_raw(420.0, 900.0));
    let target_needle = "rendered preview lines";
    let full_para = "Introductory prefix words before a very long descriptive wrapped hyperlink label that spans across multiple rendered preview lines trailing text.";
    let char_idx = full_para
        .find(target_needle)
        .map(|b| full_para[..b].chars().count() + 2)
        .unwrap();
    let wrapped_pos = find_glyph_pos(&out_narrow, target_needle, char_idx, 0.5)
        .expect("glyph inside wrapped link");
    let _ = send_click(&ctx, &mut app, wrapped_pos, 420.0, 900.0);
    assert_eq!(
        app.modals.pending_external_url.as_deref(),
        Some("https://wrapped.example/target"),
        "clicking wrapped link segment must open wrapped target URL"
    );
}
