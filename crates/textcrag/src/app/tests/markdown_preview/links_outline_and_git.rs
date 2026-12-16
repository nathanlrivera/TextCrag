use super::super::harness::*;
use super::{active_caret_line, send_key_1400, set_active_md_mode, write_svg};
use crate::app::*;
use crate::widgets::image_viewer::ImageLoadState;
use crate::widgets::markdown_preview::MarkdownViewMode;
use crag_vcs::GitWorkspace;
use egui::{Key, Modifiers, Pos2};
use std::fmt::Write as _;
use std::path::Path;

#[test]
fn markdown_links_navigate_anchors_workspace_files_and_confirm_external_urls() {
    let dir = TestTempDir::new();
    let rs_path = dir.path().join("target.rs");
    std::fs::write(&rs_path, "fn l1() {}\nfn l2() {}\nfn l3() {}\n").unwrap();
    let md_path = dir.path().join("index.md");
    let mut body = String::from(
        "# Top\n\n[Jump Anchor](#bottom-section) | [Open Code](./target.rs#L3) | [External Docs](https://example.com/security)\n\n",
    );
    for i in 0..45 {
        let _ = write!(
            body,
            "Spacer paragraph line {i} with enough text to create scrollable height.\n\n"
        );
    }
    body.push_str("## Bottom Section\n\nReached the bottom!\n");
    std::fs::write(&md_path, &body).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&md_path, Some(0), Some(0));
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);

    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let bid = app.active_buffer_id().unwrap();
    let gid = app.workspace.active_group_id;

    // 1. Anchor link scrolls preview downward to Bottom Section
    app.activate_markdown_link(gid, bid, "#bottom-section");
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let scroll_after_anchor = app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .map_or(0.0, |t| t.view.markdown_view.preview_scroll_y);
    assert!(
        scroll_after_anchor > 50.0,
        "expected #bottom-section anchor to scroll preview, got {scroll_after_anchor}"
    );

    // 2. External link opens confirmation modal (never opens browser directly)
    let ext_url = "https://example.com/security";
    app.activate_markdown_link(gid, bid, ext_url);
    assert_eq!(app.modals.pending_external_url.as_deref(), Some(ext_url));
    assert!(app.any_modal_open());

    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let out_modal = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    assert!(find_text_rect(&out_modal, "Open External Link").is_some());
    assert!(find_text_rect(&out_modal, ext_url).is_some());

    // Pressing Enter while Window frame has focus must NOT auto-open the external URL
    let out_enter = send_key_1400(&ctx, &mut app, Key::Enter, Modifiers::NONE);
    assert_eq!(app.modals.pending_external_url.as_deref(), Some(ext_url));
    assert!(out_enter.platform_output.commands.is_empty());

    // Escape cancels without opening browser
    let out_esc = send_key_1400(&ctx, &mut app, Key::Escape, Modifiers::NONE);
    assert!(app.modals.pending_external_url.is_none());
    assert!(out_esc.platform_output.commands.is_empty());

    // Copy Link copies URL and closes modal
    app.activate_markdown_link(gid, bid, ext_url);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let out_m2 = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    assert!(click_in(&ctx, &mut app, &out_m2, "Copy Link", 1400.0, 700.0).is_some());
    assert!(app.modals.pending_external_url.is_none());
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some(ext_url)
    );

    // Clicking "Open in Browser" emits OpenUrl command and closes modal
    app.activate_markdown_link(gid, bid, ext_url);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let out_m3 = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let open_rect = find_text_rect(&out_m3, "Open in Browser").expect("Open in Browser button");
    let mut r1 = make_raw(1400.0, 700.0);
    r1.events
        .push(egui::Event::PointerMoved(open_rect.center()));
    let _ = run_frame(&ctx, &mut app, r1);
    let mut r2 = make_raw(1400.0, 700.0);
    r2.events
        .push(egui::Event::PointerMoved(open_rect.center()));
    r2.events.push(egui::Event::PointerButton {
        pos: open_rect.center(),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r2);
    let mut r3 = make_raw(1400.0, 700.0);
    r3.events
        .push(egui::Event::PointerMoved(open_rect.center()));
    r3.events.push(egui::Event::PointerButton {
        pos: open_rect.center(),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    let out_open = run_frame(&ctx, &mut app, r3);
    assert!(app.modals.pending_external_url.is_none());
    assert!(
        out_open.platform_output.commands.iter().any(|cmd| matches!(
            cmd,
            egui::OutputCommand::OpenUrl(ou) if ou.url == ext_url
        )),
        "expected OpenUrl command for {ext_url}, got {:?}",
        out_open.platform_output.commands
    );

    // 3. Relative workspace link opens target.rs at line 3 (0-based line 2)
    let _ = out;
    app.activate_markdown_link(gid, bid, "./target.rs#L3");
    let active_bid = app.active_buffer_id().unwrap();
    let active_buf = app.workspace.vfs.get(active_bid).unwrap();
    assert_eq!(active_buf.title, "target.rs");
    assert_eq!(active_caret_line(&app), 2);
}

/// M10 (P1): External URL confirmation modal rejects malformed/unsupported schemes, displays host
/// highlight, flags userinfo (`https://user:pass@evil.example/`) and bidi/control escapes
/// (`\u{202E}`), bounds very long URLs inside a scrollable region so Cancel/Open buttons stay
/// visible & clickable, and supports header `×` dismissal.
#[test]
fn m10_external_url_modal_validates_highlights_host_flags_deceptive_urls_and_bounds_long_urls() {
    let dir = TestTempDir::new();
    let md_path = dir.path().join("urls.md");
    std::fs::write(&md_path, "# URLs\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&md_path, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();
    let gid = app.workspace.active_group_id;

    // 1. Malformed and unsupported schemes are rejected without opening modal
    for bad in [
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "file:///C:/Windows/win.ini",
        "https://",
        "https://:443/path",
        "https://exa mple.com/bad",
    ] {
        app.activate_markdown_link(gid, bid, bad);
        assert!(
            app.modals.pending_external_url.is_none(),
            "malformed/unsupported URL {bad:?} must not open confirmation modal"
        );
        assert!(
            app.runtime.status_msg.contains("Blocked"),
            "expected blocked status message for {bad:?}, got {:?}",
            app.runtime.status_msg
        );
    }

    // 2. Userinfo URL highlights true host `evil.example` and displays security warning banner
    app.activate_markdown_link(gid, bid, "https://user:pass@evil.example/login");
    assert!(app.modals.pending_external_url.is_some());
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 650.0));
    let out_user = run_frame(&ctx, &mut app, make_raw(1200.0, 650.0));
    assert!(find_text_rect(&out_user, "[HTTPS]").is_some());
    assert!(find_text_rect(&out_user, "Host:").is_some());
    assert!(
        find_text_rect(&out_user, "evil.example").is_some(),
        "true destination host must be highlighted"
    );
    assert!(
        find_text_rect(&out_user, "Warning: URL contains embedded credentials").is_some(),
        "userinfo URL must display warning banner"
    );
    // Close via header × icon button (right end of modal header bar, same Y as title)
    let title_rect = find_text_rect(&out_user, "Open External Link").expect("modal title rect");
    let close_pos = Pos2::new(
        (title_rect.min.x - 16.0) + 520.0 - 23.0,
        title_rect.center().y,
    );
    let _ = send_click(&ctx, &mut app, close_pos, 1200.0, 650.0);
    assert!(
        app.modals.pending_external_url.is_none(),
        "clicking header close icon button should dismiss modal"
    );

    // 3. Bidi override (`\u{202E}`) URL displays visible `\u{202E}` escape + warning banner
    let bidi_url = "https://example.com/\u{202E}txt.exe";
    app.activate_markdown_link(gid, bid, bidi_url);
    assert!(app.modals.pending_external_url.is_some());
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 650.0));
    let out_bidi = run_frame(&ctx, &mut app, make_raw(1200.0, 650.0));
    assert!(
        find_text_rect(&out_bidi, r"\u{202E}").is_some(),
        "bidi override must be visibly escaped as \\u{{202E}}"
    );
    assert!(find_text_rect(&out_bidi, "Warning: URL contains embedded credentials").is_some());
    app.modals.pending_external_url = None;

    // 4. Very long URL (4,000+ chars) stays inside bounded ScrollArea so Cancel & Open stay visible
    let long_url = format!("https://longhost.example/{}", "segment/".repeat(500));
    app.activate_markdown_link(gid, bid, &long_url);
    let _ = run_frame(&ctx, &mut app, make_raw(1000.0, 520.0));
    let out_long = run_frame(&ctx, &mut app, make_raw(1000.0, 520.0));
    let cancel_rect = find_text_rect(&out_long, "Cancel").expect("Cancel button visible");
    let open_rect =
        find_text_rect(&out_long, "Open in Browser").expect("Open in Browser button visible");
    assert!(
        cancel_rect.max.y < 520.0 && open_rect.max.y < 520.0,
        "footer buttons must remain on-screen for long URLs (cancel={cancel_rect:?}, open={open_rect:?})"
    );
    assert!(click_in(&ctx, &mut app, &out_long, "Cancel", 1000.0, 520.0).is_some());
    assert!(app.modals.pending_external_url.is_none());
}

fn run_git_in(dir: &Path, args: &[&str]) -> String {
    let out = git_cmd()
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// M11 (P2): Git revision buffer for a nested subdirectory file (`docs/sub/README.md`) resolves
/// relative local images and relative links against `<project_root>/docs/sub`, NOT `<project_root>`.
#[test]
fn m11_git_revision_nested_markdown_resolves_relative_images_and_links_against_subdir() {
    let dir = TestTempDir::new();
    let root = dir.path();
    let _ws = GitWorkspace::init_repo(root).unwrap();
    let git_cfg_path = root.join(".git").join("config");
    let mut cfg = std::fs::read_to_string(&git_cfg_path).unwrap();
    cfg.push_str(
        "\n[user]\n\tname = Crag Tester\n\temail = tester@textcrag.local\n[commit]\n\tgpgsign = false\n[core]\n\tautocrlf = false\n",
    );
    std::fs::write(&git_cfg_path, cfg).unwrap();

    // Put a decoy diagram.svg (30x30) at repo root and the real diagram.svg (150x75) + sibling.md
    // inside docs/sub/.
    write_svg(&root.join("diagram.svg"), 30, 30, "#ff0000");
    let sub_dir = root.join("docs").join("sub");
    std::fs::create_dir_all(&sub_dir).unwrap();
    write_svg(&sub_dir.join("diagram.svg"), 150, 75, "#00aa66");
    std::fs::write(sub_dir.join("sibling.md"), "# Sibling Doc\n").unwrap();
    let readme_path = sub_dir.join("README.md");
    std::fs::write(
        &readme_path,
        "# Subdir Revision\n\n![Sub Diagram](./diagram.svg)\n\n[Sibling](./sibling.md)\n",
    )
    .unwrap();

    let _ = run_git_in(root, &["add", "-A"]);
    let _ = run_git_in(root, &["commit", "-m", "add nested docs"]);
    let oid = run_git_in(root, &["rev-parse", "HEAD"]);

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(root.to_path_buf()), None, None, true);
    app.panels.open_left_tw = None;
    app.open_history_revision_tab(&oid, "docs/sub/README.md");
    let rev_bid = app.active_buffer_id().expect("revision buffer opened");
    let gid = app.workspace.active_group_id;
    assert!(
        app.workspace.vfs.get(rev_bid).unwrap().path.is_none(),
        "revision buffer is untitled/in-memory"
    );

    let expected_base = crag_core::canonicalize_loose(&sub_dir);
    let actual_base = app
        .effective_markdown_base_dir(rev_bid)
        .map(|p| crag_core::canonicalize_loose(&p));
    assert_eq!(
        actual_base.as_deref(),
        Some(expected_base.as_path()),
        "revision buffer base dir must resolve to <project_root>/docs/sub"
    );

    set_active_md_mode(&mut app, MarkdownViewMode::Preview);
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));

    // Must decode docs/sub/diagram.svg (150x75), NOT root diagram.svg (30x30)!
    let decoded_sub = app.workspace.image_cache.markdown_images.values().any(|st| {
        matches!(st, ImageLoadState::Ready(a) if a.natural_width == 150 && a.natural_height == 75)
    });
    assert!(
        decoded_sub,
        "expected docs/sub/diagram.svg (150x75) to decode, got {:?}",
        app.workspace.image_cache.markdown_images
    );

    // Relative link `./sibling.md` from revision buffer opens `docs/sub/sibling.md`
    app.activate_markdown_link(gid, rev_bid, "./sibling.md");
    let opened_bid = app.active_buffer_id().unwrap();
    let opened_path = app
        .workspace
        .vfs
        .get(opened_bid)
        .and_then(|b| b.path.as_deref())
        .map(crag_core::canonicalize_loose);
    assert_eq!(
        opened_path,
        Some(crag_core::canonicalize_loose(&sub_dir.join("sibling.md"))),
        "relative link from nested revision buffer must open docs/sub/sibling.md"
    );
}

/// M12 (P1) & L2 (P2):
/// - Nested heading inside a blockquote appears in Outline and scrolls accurately.
/// - `# A`, `# A`, `# A-1` generate non-colliding slugs (`a`, `a-1`, `a-1-1`).
/// - `#Install%20Guide` resolves to `install-guide` and scrolls accurately.
/// - `CommonMark` email autolink `<dev@example.com>` routes to the `mailto:` external confirmation
///   modal (NOT treated as a workspace file!).
#[test]
fn m12_and_l2_nested_headings_dedup_slugs_percent_fragments_and_email_autolink() {
    let dir = TestTempDir::new();
    let md_path = dir.path().join("headings.md");
    let mut body = String::from(
        "# A\n\n# A\n\n# A-1\n\nContact <dev@example.com> or jump to [Install](#Install%20Guide).\n\n",
    );
    for i in 0..35 {
        let _ = writeln!(body, "Spacer paragraph {i} for scroll height.\n");
    }
    body.push_str("> ## Quoted Heading Target\n>\n> Nested inside a blockquote.\n\n");
    for i in 0..25 {
        let _ = writeln!(body, "More spacer paragraph {i}.\n");
    }
    body.push_str("## Install Guide\n\nInstallation instructions.\n");
    std::fs::write(&md_path, &body).unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.panels.open_left_tw = None;
    app.open_file_at(&md_path, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();
    let gid = app.workspace.active_group_id;
    set_active_md_mode(&mut app, MarkdownViewMode::Preview);

    let out = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));

    // Verify collision-free slugs and nested heading membership in doc.headings
    {
        let (_, doc) = app.syntax.markdown_cache.get(&bid).expect("cached doc");
        let slugs: Vec<&str> = doc.headings.iter().map(|h| h.slug.as_str()).collect();
        assert_eq!(
            slugs,
            vec![
                "a",
                "a-1",
                "a-1-1",
                "quoted-heading-target",
                "install-guide"
            ],
            "headings must include nested blockquote heading and avoid # A / # A / # A-1 collisions"
        );
        assert!(doc.resolve_heading_slug("Install%20Guide").is_some());
        assert_eq!(
            doc.resolve_heading_slug("Install%20Guide"),
            doc.resolve_heading_slug("install-guide")
        );
    }

    // Open Outline dropdown -> nested blockquote heading appears and clicking it scrolls preview!
    let out_outline =
        click_in(&ctx, &mut app, &out, "Outline ▾", 1400.0, 700.0).expect("Outline button clicked");
    assert!(
        find_text_rect(&out_outline, "Quoted Heading Target").is_some(),
        "nested heading inside blockquote must appear in Outline popup"
    );
    assert!(
        click_in(
            &ctx,
            &mut app,
            &out_outline,
            "Quoted Heading Target",
            1400.0,
            700.0
        )
        .is_some(),
        "clicking nested heading in Outline"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let scroll_quoted = app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .markdown_view
        .preview_scroll_y;
    assert!(
        scroll_quoted > 100.0,
        "selecting nested heading from Outline must scroll preview, got {scroll_quoted}"
    );

    // Percent-encoded fragment `#Install%20Guide` resolves and scrolls even further down
    app.activate_markdown_link(gid, bid, "#Install%20Guide");
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let scroll_install = app
        .workspace
        .splits
        .find_group(gid)
        .and_then(|g| g.active_tab())
        .unwrap()
        .view
        .markdown_view
        .preview_scroll_y;
    assert!(
        scroll_install > scroll_quoted + 50.0,
        "#Install%20Guide must scroll past Quoted Heading Target ({scroll_quoted}), got {scroll_install}"
    );

    // L2: Click rendered CommonMark email autolink `<dev@example.com>` -> opens mailto: modal!
    if let Some(tab) = app
        .workspace
        .splits
        .find_group_mut(gid)
        .and_then(|g| g.active_tab_mut())
    {
        tab.view.markdown_view.pending_force_preview_y = Some(0.0);
    }
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let out_top = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let email_pos = super::find_glyph_pos(&out_top, "dev@example.com", 10, 0.5)
        .expect("rendered email autolink glyph");
    let _ = send_click(&ctx, &mut app, email_pos, 1400.0, 700.0);
    assert_eq!(
        app.modals.pending_external_url.as_deref(),
        Some("mailto:dev@example.com"),
        "CommonMark email autolink <dev@example.com> must route to mailto: confirmation modal"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    let out_mailto = run_frame(&ctx, &mut app, make_raw(1400.0, 700.0));
    assert!(find_text_rect(&out_mailto, "[MAILTO]").is_some());
    assert!(find_text_rect(&out_mailto, "Recipient:").is_some());
    assert!(find_text_rect(&out_mailto, "dev@example.com").is_some());
}

/// L4 (P2): When opening a relative link with `#heading` fails (e.g. unreadable/locked target
/// file), the caret in the old active buffer must NOT jump even if the old active buffer also has
/// a heading with the same slug!
#[test]
fn l4_failed_relative_heading_link_does_not_move_caret_in_old_active_buffer() {
    let dir = TestTempDir::new();
    let old_md = dir.path().join("current.md");
    let locked_md = dir.path().join("locked.md");
    let mut old_body = String::from("# Current\n\n[Open Locked](./locked.md#shared-heading)\n\n");
    for i in 0..30 {
        let _ = writeln!(old_body, "Line {i}");
    }
    old_body.push_str("## Shared Heading\n\nShould NOT jump here!\n");
    std::fs::write(&old_md, &old_body).unwrap();
    std::fs::write(&locked_md, "# Locked\n\n## Shared Heading\n").unwrap();

    let ctx = make_ctx();
    let mut app = TextCragApp::new(Some(dir.path().to_path_buf()), None, None, true);
    app.open_file_at(&old_md, Some(0), Some(0));
    let old_bid = app.active_buffer_id().unwrap();
    let gid = app.workspace.active_group_id;
    assert_eq!(active_caret_line(&app), 0);

    // Lock target file so `path.is_file()` is true, yet `open_file_at_inner` fails I/O!
    let _unlock = lock_path_unreadable(&locked_md);
    app.activate_markdown_link(gid, old_bid, "./locked.md#shared-heading");

    assert_eq!(
        app.active_buffer_id(),
        Some(old_bid),
        "active buffer should remain current.md when locked.md fails to open"
    );
    assert_eq!(
        active_caret_line(&app),
        0,
        "failed relative #heading open must NOT jump caret in old active buffer"
    );
    let _ = run_frame(&ctx, &mut app, make_raw(1400.0, 900.0));
}
