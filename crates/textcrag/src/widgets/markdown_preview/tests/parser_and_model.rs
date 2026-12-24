use super::super::model::{
    classify_markdown_link, compute_task_checkbox_toggle_in_rope, editor_line_to_preview_y,
    inspect_external_url, normalize_lexical_path, percent_decode_uri_component,
    preview_y_to_editor_line, resolve_fence_language, resolve_markdown_image_source,
    slugify_heading, BlockScrollAnchor, LocalMarkdownImageReq, MarkdownImageSource,
    MarkdownLinkTarget, MarkdownViewMode, MarkdownViewState,
};
use super::super::parser::{
    parse_markdown_document, parse_markdown_rope, MarkdownAlertKind, MarkdownBlock, MarkdownInline,
    TableAlign, MAX_MARKDOWN_IMAGES, MAX_MARKDOWN_NESTING_DEPTH, MAX_MARKDOWN_PREVIEW_BYTES,
};
use crate::widgets::image_viewer::ImageTextureCache;
use crag_core::ropey::Rope;
use crag_syntax::{LanguageId, TokenKind};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn max_block_nesting_depth(blocks: &[MarkdownBlock]) -> usize {
    let mut best = 0usize;
    for block in blocks {
        let d = match block {
            MarkdownBlock::BlockQuote { blocks: inner, .. } => 1 + max_block_nesting_depth(inner),
            MarkdownBlock::List { items, .. } => {
                1 + items
                    .iter()
                    .map(|it| max_block_nesting_depth(&it.blocks))
                    .max()
                    .unwrap_or(0)
            }
            _ => 0,
        };
        best = best.max(d);
    }
    best
}

fn collect_all_plain_text(blocks: &[MarkdownBlock], out: &mut String) {
    for block in blocks {
        match block {
            MarkdownBlock::Heading { inlines, .. } | MarkdownBlock::Paragraph { inlines, .. } => {
                for inl in inlines {
                    if let MarkdownInline::Text { text, .. } = inl {
                        out.push_str(text);
                    }
                }
            }
            MarkdownBlock::BlockQuote { blocks: inner, .. } => collect_all_plain_text(inner, out),
            MarkdownBlock::List { items, .. } => {
                for it in items {
                    collect_all_plain_text(&it.blocks, out);
                }
            }
            _ => {}
        }
    }
}

#[test]
fn view_state_defaults_to_code_remembers_mode_and_sets_initial_sync() {
    let mut st = MarkdownViewState::default();
    assert_eq!(st.mode, MarkdownViewMode::Code);
    assert!(!st.is_preview_visible());
    assert!(st.sync_scroll);
    assert!(!st.pending_initial_sync_from_editor);

    assert_eq!(st.toggle_mode(), MarkdownViewMode::Split);
    assert!(st.is_preview_visible());
    assert!(st.pending_initial_sync_from_editor);

    assert_eq!(st.toggle_mode(), MarkdownViewMode::Code);
    assert!(!st.pending_initial_sync_from_editor);

    assert_eq!(st.toggle_mode(), MarkdownViewMode::Split);

    st.set_mode(MarkdownViewMode::Preview);
    assert_eq!(st.mode, MarkdownViewMode::Preview);
    assert_eq!(st.toggle_mode(), MarkdownViewMode::Code);
    assert_eq!(st.toggle_mode(), MarkdownViewMode::Preview);

    st.inline_image_textures
        .insert(PathBuf::from("a.png"), ImageTextureCache::default());
    assert_eq!(st.inline_image_textures.len(), 1);
    st.clear_textures();
    assert!(st.inline_image_textures.is_empty());
}

#[test]
fn slugify_heading_deduplicates_collision_free_and_normalizes_unicode() {
    let mut counts = HashMap::new();
    let mut used = HashSet::new();
    assert_eq!(
        slugify_heading("Hello, World!", &mut counts, &mut used),
        "hello-world"
    );
    assert_eq!(
        slugify_heading("Hello, World!", &mut counts, &mut used),
        "hello-world-1"
    );
    assert_eq!(
        slugify_heading("Hello, World!", &mut counts, &mut used),
        "hello-world-2"
    );
    assert_eq!(slugify_heading("   ", &mut counts, &mut used), "section");
    assert_eq!(
        slugify_heading("Café & Rust_1", &mut counts, &mut used),
        "café--rust_1"
    );

    // M12 collision regression: `# A`, `# A`, `# A-1` must never collide on `a-1`
    let mut c2 = HashMap::new();
    let mut u2 = HashSet::new();
    assert_eq!(slugify_heading("A", &mut c2, &mut u2), "a");
    assert_eq!(slugify_heading("A", &mut c2, &mut u2), "a-1");
    assert_eq!(slugify_heading("A-1", &mut c2, &mut u2), "a-1-1");
}

#[test]
fn fence_language_resolver_covers_common_aliases_and_info_strings() {
    assert_eq!(resolve_fence_language("rust"), Some(LanguageId::Rust));
    assert_eq!(resolve_fence_language("rs,ignore"), Some(LanguageId::Rust));
    assert_eq!(
        resolve_fence_language("ts title=\"a.ts\""),
        Some(LanguageId::TypeScript)
    );
    assert_eq!(resolve_fence_language("c++"), Some(LanguageId::Cpp));
    assert_eq!(resolve_fence_language("c#"), Some(LanguageId::CSharp));
    assert_eq!(resolve_fence_language("sh"), Some(LanguageId::Bash));
    assert_eq!(resolve_fence_language("pwsh"), Some(LanguageId::PowerShell));
    assert_eq!(resolve_fence_language("yml"), Some(LanguageId::Yaml));
    assert_eq!(
        resolve_fence_language("dockerfile"),
        Some(LanguageId::Dockerfile)
    );
    assert_eq!(resolve_fence_language(""), None);
}

#[test]
fn parse_markdown_document_handles_gfm_frontmatter_alerts_tables_tasks_and_code() {
    let src = "\
---
title: Release Guide
author: TextCrag
---

# Overview

## Details {#custom-details}

## Details

Paragraph with **bold**, *italic*, ~~strike~~, `inline()`, and [link](./guide.md#L12).

> [!NOTE]
> Important note body.

> [!WARNING]
> Watch out for edge cases.

- [ ] First task — café 🚀
- [x] Done task
  - Nested bullet

| Name | Count | Align |
| :--- | :---: | ---: |
| Alpha | 1 | 100 |
| Beta | 2 | 200 |

```rust
// - [ ] Not a real task checkbox
pub fn greet() -> &'static str {
    \"hello\"
}
```
";

    let base = Path::new("/repo/docs");
    let root = Path::new("/repo");
    let doc = parse_markdown_document(src, Some(base), Some(root));

    assert!(!doc.truncated_large_file);
    assert_eq!(doc.headings.len(), 3);
    assert_eq!(doc.headings[0].heading_id, 0);
    assert_eq!(doc.headings[0].slug, "overview");
    assert_eq!(doc.headings[1].heading_id, 1);
    assert_eq!(doc.headings[1].slug, "custom-details");
    assert_eq!(doc.headings[2].heading_id, 2);
    assert_eq!(doc.headings[2].slug, "details");
    assert_eq!(doc.heading_slug_to_id.get("custom-details"), Some(&1));

    // Frontmatter block
    match &doc.blocks[0] {
        MarkdownBlock::Frontmatter {
            kind_label, raw, ..
        } => {
            assert_eq!(*kind_label, "YAML Frontmatter");
            assert!(raw.contains("title: Release Guide"));
        }
        other => panic!("expected Frontmatter, got {other:?}"),
    }

    // Alerts
    let alerts: Vec<MarkdownAlertKind> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            MarkdownBlock::BlockQuote { alert, .. } => *alert,
            _ => None,
        })
        .collect();
    assert_eq!(
        alerts,
        vec![MarkdownAlertKind::Note, MarkdownAlertKind::Warning]
    );

    // Task checkboxes have exact source byte offsets + lengths (and code block `- [ ]` is ignored)
    let list_items = doc
        .blocks
        .iter()
        .find_map(|b| match b {
            MarkdownBlock::List { items, .. } => Some(items),
            _ => None,
        })
        .expect("list block");
    assert_eq!(list_items.len(), 2);
    let t0 = list_items[0].task.expect("task 0");
    let t1 = list_items[1].task.expect("task 1");
    assert!(!t0.checked);
    assert!(t1.checked);
    assert_eq!(t0.marker_byte_len, 3);
    assert_eq!(t1.marker_byte_len, 3);
    assert_eq!(
        &src[t0.marker_byte_offset..t0.marker_byte_offset + t0.marker_byte_len],
        "[ ]"
    );
    assert_eq!(
        &src[t1.marker_byte_offset..t1.marker_byte_offset + t1.marker_byte_len],
        "[x]"
    );

    // Rope-based toggle helper verifies exact inner byte span, version, and expected checked state
    let rope = Rope::from_str(src);
    let (s0, e0, rep0) = compute_task_checkbox_toggle_in_rope(
        &rope,
        7,
        7,
        t0.marker_byte_offset,
        t0.marker_byte_len,
        false,
    )
    .expect("toggle task 0");
    assert_eq!(
        (s0, e0, rep0),
        (t0.marker_byte_offset + 1, t0.marker_byte_offset + 2, "x")
    );

    let (s1, e1, rep1) = compute_task_checkbox_toggle_in_rope(
        &rope,
        7,
        7,
        t1.marker_byte_offset,
        t1.marker_byte_len,
        true,
    )
    .expect("toggle task 1");
    assert_eq!(
        (s1, e1, rep1),
        (t1.marker_byte_offset + 1, t1.marker_byte_offset + 2, " ")
    );

    // Stale version or mismatched checked state is rejected cleanly
    assert_eq!(
        compute_task_checkbox_toggle_in_rope(
            &rope,
            7,
            8,
            t0.marker_byte_offset,
            t0.marker_byte_len,
            false
        ),
        None
    );
    assert_eq!(
        compute_task_checkbox_toggle_in_rope(
            &rope,
            7,
            7,
            t0.marker_byte_offset,
            t0.marker_byte_len,
            true
        ),
        None
    );
    assert_eq!(
        compute_task_checkbox_toggle_in_rope(&rope, 7, 7, 0, 3, false),
        None
    );

    // Table alignments, exact header span, and exact body row source spans (L1)
    let (alignments, header_span, headers, rows) = doc
        .blocks
        .iter()
        .find_map(|b| match b {
            MarkdownBlock::Table {
                alignments,
                header_span,
                headers,
                rows,
                ..
            } => Some((alignments, header_span, headers, rows)),
            _ => None,
        })
        .expect("table block");
    assert_eq!(
        alignments.as_slice(),
        &[TableAlign::Left, TableAlign::Center, TableAlign::Right]
    );
    assert_eq!(headers.len(), 3);
    assert_eq!(rows.len(), 2);
    // Header is on line 23 (0-based), delimiter on line 24, body rows on lines 25 and 26
    assert_eq!(
        src.lines().nth(header_span.start_line),
        Some("| Name | Count | Align |")
    );
    assert_eq!(
        src.lines().nth(rows[0].span.start_line),
        Some("| Alpha | 1 | 100 |")
    );
    assert_eq!(
        src.lines().nth(rows[1].span.start_line),
        Some("| Beta | 2 | 200 |")
    );
    assert_eq!(rows[0].span.start_line, header_span.start_line + 2);
    assert_eq!(rows[1].span.start_line, header_span.start_line + 3);

    // Code block pre-highlighted with crag-syntax
    let code_blk = doc
        .blocks
        .iter()
        .find_map(|b| match b {
            MarkdownBlock::CodeBlock {
                lang_label,
                code,
                syntax,
                ..
            } => Some((lang_label, code, syntax)),
            _ => None,
        })
        .expect("code block");
    assert_eq!(code_blk.0.as_deref(), Some("Rust"));
    assert!(code_blk.1.contains("pub fn greet()"));
    let snap = code_blk.2.as_ref().expect("pre-computed SyntaxSnapshot");
    assert!(snap
        .lines
        .iter()
        .flat_map(|l| l.iter())
        .any(|sp| sp.kind == TokenKind::Keyword));
}

#[test]
fn local_image_containment_rejects_traversal_unc_device_file_urls_and_untitled_cwd() {
    let base = Path::new("/workspace/docs");
    let root = Path::new("/workspace");
    let expected_roots = vec![normalize_lexical_path(base), normalize_lexical_path(root)];

    // Valid image inside base_dir
    assert_eq!(
        resolve_markdown_image_source("./assets/logo.svg#v1", Some(base), Some(root)),
        MarkdownImageSource::LocalPath {
            path: normalize_lexical_path(&PathBuf::from("/workspace/docs/assets/logo.svg")),
            allowed_roots: expected_roots.clone(),
        }
    );

    // Valid relative traversal staying within project_root
    assert_eq!(
        resolve_markdown_image_source("../shared/diagram.png", Some(base), Some(root)),
        MarkdownImageSource::LocalPath {
            path: normalize_lexical_path(&PathBuf::from("/workspace/shared/diagram.png")),
            allowed_roots: expected_roots.clone(),
        }
    );

    // Valid project-root-relative path
    assert_eq!(
        resolve_markdown_image_source("/assets/banner.png", Some(base), Some(root)),
        MarkdownImageSource::LocalPath {
            path: normalize_lexical_path(&PathBuf::from("/workspace/assets/banner.png")),
            allowed_roots: expected_roots.clone(),
        }
    );

    // Valid emoji filename does not panic
    assert!(matches!(
        resolve_markdown_image_source("./🚀.png", Some(base), Some(root)),
        MarkdownImageSource::LocalPath { .. }
    ));

    // Escaping BOTH base_dir and project_root is rejected
    assert!(matches!(
        resolve_markdown_image_source("../../secret.png", Some(base), Some(root)),
        MarkdownImageSource::Unsupported(_)
    ));
    // Backslash traversal escaping allowed_roots is rejected cross-platform
    assert!(matches!(
        resolve_markdown_image_source(r"..\..\secret.png", Some(base), Some(root)),
        MarkdownImageSource::Unsupported(_)
    ));
    // Root-relative traversal escaping project_root is rejected
    assert!(matches!(
        resolve_markdown_image_source("/../secret.png", Some(base), Some(root)),
        MarkdownImageSource::Unsupported(_)
    ));
    // Standalone file (project_root = None) rejects parent traversal outside base_dir
    assert!(matches!(
        resolve_markdown_image_source("../sibling.png", Some(base), None),
        MarkdownImageSource::Unsupported(_)
    ));

    // Untitled buffer with no project root NEVER falls back to process CWD
    assert!(matches!(
        resolve_markdown_image_source("./logo.png", None, None),
        MarkdownImageSource::Unsupported(_)
    ));
    assert!(matches!(
        resolve_markdown_image_source("/workspace/logo.png", None, None),
        MarkdownImageSource::Unsupported(_)
    ));

    // UNC, Windows verbatim/device prefixes, percent-encoded UNC, file: URLs, NUL/control, ADS, DOS devices
    let blocked = [
        r"\\server\share\leak.png",
        "//server/share/leak.png",
        "%5C%5Cserver%5Cshare%5Cleak.png",
        "%2F%2Fserver%2Fshare%2Fleak.png",
        r"\\?\C:\workspace\logo.png",
        r"\\.\pipe\logo.png",
        "//?/C:/workspace/logo.png",
        "//./pipe/logo.png",
        r"\??\C:\workspace\logo.png",
        r"\Windows\System32\logo.png",
        "file://server/share/leak.png",
        "file:///workspace/docs/logo.png",
        "%66ile://server/share/leak.png",
        "logo%00.png",
        "logo%0A.png",
        "C:relative.png",
        "./logo.png:ads",
        "./CON.png",
        "./NUL.svg",
        "./COM1.png",
        "data:image/png;base64,AAAA",
    ];
    for dest in blocked {
        assert!(
            matches!(
                resolve_markdown_image_source(dest, Some(base), Some(root)),
                MarkdownImageSource::Unsupported(_)
            ),
            "expected {dest:?} to be rejected as Unsupported"
        );
    }

    // Remote URLs stay RemoteUrl
    assert_eq!(
        resolve_markdown_image_source("https://cdn.example.com/pic.png", Some(base), Some(root)),
        MarkdownImageSource::RemoteUrl("https://cdn.example.com/pic.png".into())
    );

    // Windows drive path containment (allowed inside matching Windows root, blocked outside)
    let win_base = Path::new(r"C:\repo\docs");
    let win_root = Path::new(r"C:\repo");
    assert!(matches!(
        resolve_markdown_image_source(r"C:\repo\docs\pic.png", Some(win_base), Some(win_root)),
        MarkdownImageSource::LocalPath { .. }
    ));
    assert!(matches!(
        resolve_markdown_image_source(r"C:\Windows\pic.png", Some(win_base), Some(win_root)),
        MarkdownImageSource::Unsupported(_)
    ));

    // Parser collects LocalMarkdownImageReq with path + allowed_roots
    let md_with_imgs = "![diagram](./diagram.svg)\n\n![remote](https://example.com/a.png)\n";
    let doc = parse_markdown_document(md_with_imgs, Some(base), Some(root));
    assert_eq!(
        doc.local_images,
        vec![LocalMarkdownImageReq {
            path: normalize_lexical_path(&PathBuf::from("/workspace/docs/diagram.svg")),
            allowed_roots: expected_roots,
        }]
    );
}

#[test]
fn link_classification_handles_anchors_workspace_files_external_and_unsafe_schemes() {
    let base = Path::new("/workspace/docs");
    let root = Path::new("/workspace");

    assert_eq!(
        classify_markdown_link("#Install%20Guide", Some(base), Some(root)),
        MarkdownLinkTarget::Anchor("install guide".into())
    );
    assert_eq!(
        classify_markdown_link("https://example.com/a?x=1#top", Some(base), Some(root)),
        MarkdownLinkTarget::ExternalUrl("https://example.com/a?x=1#top".into())
    );
    assert_eq!(
        classify_markdown_link("mailto:dev@example.com", Some(base), Some(root)),
        MarkdownLinkTarget::ExternalUrl("mailto:dev@example.com".into())
    );
    assert_eq!(
        classify_markdown_link("javascript:alert(1)", Some(base), Some(root)),
        MarkdownLinkTarget::UnsupportedScheme("javascript".into())
    );
    assert_eq!(
        classify_markdown_link("data:text/html,hi", Some(base), Some(root)),
        MarkdownLinkTarget::UnsupportedScheme("data".into())
    );
    assert_eq!(
        classify_markdown_link("../src/main.rs#L42C5", Some(base), Some(root)),
        MarkdownLinkTarget::WorkspaceFile {
            path: normalize_lexical_path(&PathBuf::from("/workspace/src/main.rs")),
            line: Some(41),
            col: Some(4),
            heading_slug: None,
        }
    );
    assert_eq!(
        classify_markdown_link("./setup%20guide.md#Quick-Start", Some(base), Some(root)),
        MarkdownLinkTarget::WorkspaceFile {
            path: normalize_lexical_path(&PathBuf::from("/workspace/docs/setup guide.md")),
            line: None,
            col: None,
            heading_slug: Some("quick-start".into()),
        }
    );
    assert_eq!(
        classify_markdown_link("/README.md#L10", Some(base), Some(root)),
        MarkdownLinkTarget::WorkspaceFile {
            path: normalize_lexical_path(&PathBuf::from("/workspace/README.md")),
            line: Some(9),
            col: None,
            heading_slug: None,
        }
    );

    // Windows drive path is not misclassified as an unsupported URI scheme
    match classify_markdown_link(r"C:\repo\docs\note.md", Some(base), Some(root)) {
        MarkdownLinkTarget::WorkspaceFile { .. } => {}
        other => panic!("expected WorkspaceFile for Windows drive path, got {other:?}"),
    }

    assert_eq!(percent_decode_uri_component("a%20b%2Fc"), "a b/c");
}

#[test]
fn deeply_nested_blockquotes_and_lists_are_bounded_to_max_nesting_depth() {
    // 200 levels of nested blockquotes
    let mut deep_bq = "> ".repeat(200);
    deep_bq.push_str("Deep blockquote leaf\n");
    let doc_bq = parse_markdown_document(&deep_bq, None, None);
    let depth_bq = max_block_nesting_depth(&doc_bq.blocks);
    assert_eq!(depth_bq, MAX_MARKDOWN_NESTING_DEPTH);
    let mut text_bq = String::new();
    collect_all_plain_text(&doc_bq.blocks, &mut text_bq);
    assert!(
        text_bq.contains("Deep blockquote leaf"),
        "expected leaf text preserved, got {text_bq:?}"
    );
    drop(doc_bq);

    // 200 levels of nested lists
    let mut deep_list = String::new();
    for lvl in 0..200 {
        for _ in 0..lvl {
            deep_list.push_str("  ");
        }
        let _ = writeln!(deep_list, "- Level {lvl}");
    }
    let doc_list = parse_markdown_document(&deep_list, None, None);
    let depth_list = max_block_nesting_depth(&doc_list.blocks);
    assert!(
        depth_list <= MAX_MARKDOWN_NESTING_DEPTH,
        "expected depth <= {MAX_MARKDOWN_NESTING_DEPTH}, got {depth_list}"
    );
    let mut text_list = String::new();
    collect_all_plain_text(&doc_list.blocks, &mut text_list);
    assert!(text_list.contains("Level 199"));
    drop(doc_list);

    // Alternating blockquote + tight list past depth 24
    let mut mixed = "> ".repeat(30);
    mixed.push_str("- Tight item past depth cap\n");
    let doc_mixed = parse_markdown_document(&mixed, None, None);
    assert!(max_block_nesting_depth(&doc_mixed.blocks) <= MAX_MARKDOWN_NESTING_DEPTH);
    let mut text_mixed = String::new();
    collect_all_plain_text(&doc_mixed.blocks, &mut text_mixed);
    assert!(text_mixed.contains("Tight item past depth cap"));
}

#[test]
fn parse_markdown_rope_truncates_on_utf8_boundary_and_caps_code_highlighting_and_shares_links() {
    // 1. Bounded Rope parsing with multi-byte UTF-8 emoji straddling MAX_MARKDOWN_PREVIEW_BYTES
    let mut big = String::with_capacity(MAX_MARKDOWN_PREVIEW_BYTES + 1024);
    big.push_str("# Start Heading\n\n");
    let line = "🚀 alpha beta gamma delta epsilon\n";
    while big.len() <= MAX_MARKDOWN_PREVIEW_BYTES + 256 {
        big.push_str(line);
    }
    big.push_str("\n# Tail Beyond Cap\n");
    let rope = Rope::from_str(&big);
    let doc = parse_markdown_rope(&rope, None, None);
    assert!(doc.truncated_large_file);
    assert!(doc.headings.iter().any(|h| h.slug == "start-heading"));
    assert!(
        !doc.headings.iter().any(|h| h.slug == "tail-beyond-cap"),
        "tail past 2 MiB must not be parsed"
    );

    // 2. Aggregate syntax-highlighting block count cap (max 64 blocks)
    let mut many_blocks = String::new();
    for i in 0..70 {
        let _ = writeln!(many_blocks, "```rust\nfn f_{i}() {{}}\n```\n");
    }
    let doc_many = parse_markdown_document(&many_blocks, None, None);
    let highlighted_count = doc_many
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
    let total_code_blocks = doc_many
        .blocks
        .iter()
        .filter(|b| matches!(b, MarkdownBlock::CodeBlock { .. }))
        .count();
    assert_eq!(total_code_blocks, 70);
    assert_eq!(highlighted_count, 64);

    // 3. Aggregate syntax-highlighting byte budget (256 KiB total)
    let mut large_blocks = String::new();
    let payload_90k = "let x = 1;\n".repeat(9000); // ~99 KiB each (< 128 KiB per-block cap)
    for _ in 0..4 {
        large_blocks.push_str("```rust\n");
        large_blocks.push_str(&payload_90k);
        large_blocks.push_str("```\n\n");
    }
    let doc_budget = parse_markdown_document(&large_blocks, None, None);
    let highlighted_large = doc_budget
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
    assert_eq!(
        highlighted_large, 2,
        "only the first two ~99 KiB blocks fit within the 256 KiB aggregate highlight budget"
    );

    // 4. Shared Arc<str> link_dest across multiple inline runs inside one link
    let md_link = "[**bold** plain *italic* `code`](https://example.com/shared)\n";
    let doc_link = parse_markdown_document(md_link, None, None);
    let MarkdownBlock::Paragraph { inlines, .. } = &doc_link.blocks[0] else {
        panic!("expected paragraph");
    };
    let dests: Vec<&Arc<str>> = inlines
        .iter()
        .filter_map(|i| match i {
            MarkdownInline::Text {
                link_dest: Some(d), ..
            } => Some(d),
            _ => None,
        })
        .collect();
    assert!(dests.len() >= 4);
    for d in &dests[1..] {
        assert!(
            Arc::ptr_eq(dests[0], d),
            "all runs in one link must share a single Arc<str>"
        );
    }
}

#[test]
fn loose_list_tab_ordered_and_blockquoted_task_checkboxes_parse_and_toggle() {
    let src = "\
- [ ] First loose task

- [x] Second loose task

- [\t] Tab unchecked task

1. [X] Ordered checked task

> - [ ] Blockquoted task
";
    let doc = parse_markdown_document(src, None, None);
    let rope = Rope::from_str(src);

    let mut tasks = Vec::new();
    for block in &doc.blocks {
        match block {
            MarkdownBlock::List { items, .. } => {
                for item in items {
                    if let Some(t) = item.task {
                        tasks.push(t);
                    }
                }
            }
            MarkdownBlock::BlockQuote { blocks: inner, .. } => {
                for b in inner {
                    if let MarkdownBlock::List { items, .. } = b {
                        for item in items {
                            if let Some(t) = item.task {
                                tasks.push(t);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    assert_eq!(tasks.len(), 5, "expected all 5 task checkboxes to parse");
    assert!(!tasks[0].checked);
    assert!(tasks[1].checked);
    assert!(!tasks[2].checked);
    assert!(tasks[3].checked);
    assert!(!tasks[4].checked);

    // Verify exact marker text and rope toggle for tab marker `[\t]` and uppercase `[X]`
    let tab_task = tasks[2];
    assert_eq!(
        &src[tab_task.marker_byte_offset..tab_task.marker_byte_offset + tab_task.marker_byte_len],
        "[\t]"
    );
    let (ts, te, trep) = compute_task_checkbox_toggle_in_rope(
        &rope,
        1,
        1,
        tab_task.marker_byte_offset,
        tab_task.marker_byte_len,
        false,
    )
    .expect("tab checkbox toggle");
    assert_eq!(
        (ts, te, trep),
        (
            tab_task.marker_byte_offset + 1,
            tab_task.marker_byte_offset + 2,
            "x"
        )
    );

    let upper_task = tasks[3];
    assert_eq!(
        &src[upper_task.marker_byte_offset
            ..upper_task.marker_byte_offset + upper_task.marker_byte_len],
        "[X]"
    );
    let (us, ue, urep) = compute_task_checkbox_toggle_in_rope(
        &rope,
        1,
        1,
        upper_task.marker_byte_offset,
        upper_task.marker_byte_len,
        true,
    )
    .expect("uppercase X checkbox toggle");
    assert_eq!(
        (us, ue, urep),
        (
            upper_task.marker_byte_offset + 1,
            upper_task.marker_byte_offset + 2,
            " "
        )
    );
}

#[test]
fn images_beyond_cap_produce_explicit_skipped_cap_variant() {
    let base = Path::new("/workspace/docs");
    let root = Path::new("/workspace");
    let mut md = String::new();
    for i in 0..70 {
        let _ = writeln!(md, "![img {i}](./img_{i:02}.png)\n");
    }
    // Duplicate reference to img_00 after the cap should still resolve to LocalPath
    md.push_str("![dup 0](./img_00.png)\n");

    let doc = parse_markdown_document(&md, Some(base), Some(root));
    assert_eq!(doc.local_images.len(), MAX_MARKDOWN_IMAGES);

    let mut local_count = 0usize;
    let mut skipped_count = 0usize;
    for block in &doc.blocks {
        if let MarkdownBlock::Paragraph { inlines, .. } = block {
            for inl in inlines {
                if let MarkdownInline::Image { source, .. } = inl {
                    match source {
                        MarkdownImageSource::LocalPath { .. } => local_count += 1,
                        MarkdownImageSource::SkippedCap(_) => skipped_count += 1,
                        other => panic!("unexpected image source: {other:?}"),
                    }
                }
            }
        }
    }
    assert_eq!(local_count, MAX_MARKDOWN_IMAGES + 1);
    assert_eq!(skipped_count, 6);
}

#[test]
fn inspect_external_url_validates_schemes_hosts_userinfo_and_bidi_escapes() {
    let ok_https = inspect_external_url("https://example.com/docs?q=1#top").expect("valid https");
    assert_eq!(ok_https.scheme, "https");
    assert_eq!(ok_https.host_display, "example.com");
    assert_eq!(ok_https.display_url, "https://example.com/docs?q=1#top");
    assert!(!ok_https.has_userinfo_or_escapes);

    let ok_ipv6 = inspect_external_url("http://[::1]:8080/health").expect("valid ipv6");
    assert_eq!(ok_ipv6.host_display, "[::1]:8080");
    assert!(!ok_ipv6.has_userinfo_or_escapes);

    let ok_mailto =
        inspect_external_url("mailto:dev@example.com?subject=Hello").expect("valid mailto");
    assert_eq!(ok_mailto.scheme, "mailto");
    assert_eq!(ok_mailto.host_display, "dev@example.com");
    assert!(!ok_mailto.has_userinfo_or_escapes);

    // Userinfo flagged and stripped from host_display
    let userinfo = inspect_external_url("https://trusted.com:secret@evil.example/login")
        .expect("userinfo url parses with warning flag");
    assert_eq!(userinfo.host_display, "evil.example");
    assert!(userinfo.has_userinfo_or_escapes);

    // Bidi override and invisible Unicode characters are escaped visibly
    let bidi = inspect_external_url("https://example.com/report\u{202E}gpj.exe")
        .expect("bidi url parses with visible escape");
    assert!(bidi.has_userinfo_or_escapes);
    assert!(bidi.display_url.contains("\\u{202E}"));
    assert!(!bidi.display_url.contains('\u{202E}'));

    let bidi_host = inspect_external_url("https://ex\u{200E}ample.com/").expect("bidi host");
    assert!(bidi_host.has_userinfo_or_escapes);
    assert!(bidi_host.host_display.contains("\\u{200E}"));

    // Malformed / disallowed schemes / control chars rejected
    let rejected = [
        "",
        "   \t\n",
        "javascript:alert(1)",
        "data:text/html,<h1>hi</h1>",
        "file:///etc/passwd",
        "ftp://example.com/file",
        "https://",
        "https:///only-path",
        "https://user@",
        "https://good.com\\@evil.com/",
        "https://example.com:99999/",
        "https://example.com:/",
        "https://example.com/a\nb",
        "https://example.com/a\0b",
        "https://example.com/has space",
        "http:missing-slashes",
        "mailto:",
        "mailto:?subject=nobody",
        "mailto:not-an-email",
    ];
    for raw in rejected {
        assert!(
            inspect_external_url(raw).is_err(),
            "expected inspect_external_url({raw:?}) to return Err"
        );
    }
}

#[test]
fn nested_headings_collision_free_slugs_and_fragment_normalization_resolve() {
    let md = "\
# A

# A

# A-1

> ## Install Guide

- ### List Section
";
    let doc = parse_markdown_document(md, None, None);
    let slugs: Vec<&str> = doc.headings.iter().map(|h| h.slug.as_str()).collect();
    assert_eq!(
        slugs,
        vec!["a", "a-1", "a-1-1", "install-guide", "list-section"]
    );

    for (expected_id, h) in doc.headings.iter().enumerate() {
        assert_eq!(h.heading_id, expected_id);
    }

    // Verify nested heading block carries matching heading_id
    let bq_heading_id = doc.blocks.iter().find_map(|b| match b {
        MarkdownBlock::BlockQuote { blocks: inner, .. } => inner.iter().find_map(|ib| match ib {
            MarkdownBlock::Heading { heading_id, .. } => Some(*heading_id),
            _ => None,
        }),
        _ => None,
    });
    assert_eq!(bq_heading_id, Some(3));

    // Exact, percent-encoded, and space-decoded fragments resolve to nested heading
    assert_eq!(doc.resolve_heading_slug("install-guide"), Some((3, 6)));
    assert_eq!(doc.resolve_heading_slug("#Install-Guide"), Some((3, 6)));
    assert_eq!(doc.resolve_heading_slug("#Install%20Guide"), Some((3, 6)));
    assert_eq!(doc.resolve_heading_slug("install guide"), Some((3, 6)));
    assert_eq!(doc.resolve_heading_slug("a-1-1"), Some((2, 4)));
    assert_eq!(doc.resolve_heading_slug("list-section"), Some((4, 8)));
    assert_eq!(doc.resolve_heading_slug("does-not-exist"), None);
}

#[test]
fn email_autolink_prefixes_mailto_and_routes_as_external_url() {
    let md = "Contact <dev@example.com> or <mailto:ops@example.com>.\n";
    let doc = parse_markdown_document(md, Some(Path::new("/repo")), Some(Path::new("/repo")));
    let MarkdownBlock::Paragraph { inlines, .. } = &doc.blocks[0] else {
        panic!("expected paragraph");
    };
    let link_dests: Vec<&str> = inlines
        .iter()
        .filter_map(|i| match i {
            MarkdownInline::Text {
                link_dest: Some(d), ..
            } => Some(d.as_ref()),
            _ => None,
        })
        .collect();
    assert_eq!(
        link_dests,
        vec!["mailto:dev@example.com", "mailto:ops@example.com"]
    );
    assert_eq!(
        classify_markdown_link(
            link_dests[0],
            Some(Path::new("/repo")),
            Some(Path::new("/repo"))
        ),
        MarkdownLinkTarget::ExternalUrl("mailto:dev@example.com".into())
    );
    assert!(inspect_external_url(link_dests[0]).is_ok());
}

#[test]
fn scroll_sync_mapping_is_continuous_monotonic_and_roundtrips_cleanly() {
    let anchors = vec![
        BlockScrollAnchor {
            block_idx: 0,
            start_line: 0,
            end_line: 0,
            top_y: 0.0,
            bottom_y: 40.0,
        },
        BlockScrollAnchor {
            block_idx: 1,
            start_line: 2,
            end_line: 5,
            top_y: 50.0,
            bottom_y: 250.0,
        },
        BlockScrollAnchor {
            block_idx: 2,
            start_line: 7,
            end_line: 10,
            top_y: 270.0,
            bottom_y: 670.0,
        },
    ];

    assert_eq!(editor_line_to_preview_y(0.0, 12, &anchors, 500.0), 0.0);
    assert_eq!(editor_line_to_preview_y(11.0, 12, &anchors, 500.0), 500.0);

    // Continuity regression across single-line block [0..=0]: no jump near line 0.06
    let y_006 = editor_line_to_preview_y(0.06, 12, &anchors, 500.0);
    assert!(
        (y_006 - 2.4).abs() < 0.2,
        "expected smooth interpolation near 2.4px at line 0.06, got {y_006}"
    );

    let y_mid = editor_line_to_preview_y(4.0, 12, &anchors, 500.0);
    assert!(
        (y_mid - 150.0).abs() < 0.1,
        "expected exact mid-block interpolation 150.0, got {y_mid}"
    );
    let line_back = preview_y_to_editor_line(y_mid, 12, &anchors, 500.0);
    assert!(
        (line_back - 4.0).abs() < 0.05,
        "expected roundtrip near line 4.0, got {line_back}"
    );

    // Reverse monotonicity across the block-0 / gap boundary (y = 40.0 -> 40.1)
    let l_at_40 = preview_y_to_editor_line(40.0, 12, &anchors, 500.0);
    let l_at_40_1 = preview_y_to_editor_line(40.1, 12, &anchors, 500.0);
    assert!(
        l_at_40_1 >= l_at_40,
        "reverse mapping must not go backwards at boundary: {l_at_40} -> {l_at_40_1}"
    );

    // Full monotonicity sweep in both directions
    let mut prev_y = -1.0_f32;
    for step in 0..=220 {
        let line = step as f32 * 0.05;
        let y = editor_line_to_preview_y(line, 12, &anchors, 500.0);
        assert!(
            y.is_finite() && y >= prev_y - 1e-5,
            "non-monotonic at line {line}: {prev_y} -> {y}"
        );
        prev_y = y;
    }

    let mut prev_l = -1.0_f32;
    for step in 0..=200 {
        let y = step as f32 * 2.5;
        let line = preview_y_to_editor_line(y, 12, &anchors, 500.0);
        assert!(
            line.is_finite() && line >= prev_l - 1e-5,
            "non-monotonic at y {y}: {prev_l} -> {line}"
        );
        prev_l = line;
    }

    assert_eq!(preview_y_to_editor_line(0.0, 12, &anchors, 500.0), 0.0);
    assert_eq!(preview_y_to_editor_line(500.0, 12, &anchors, 500.0), 11.0);
    assert_eq!(editor_line_to_preview_y(f32::NAN, 12, &anchors, 500.0), 0.0);
    assert_eq!(preview_y_to_editor_line(f32::NAN, 12, &anchors, 500.0), 0.0);
}

#[test]
fn code_block_copy_button_fits_within_header_across_font_sizes() {
    use crate::test_support::{discard_textures, find_text_rect, raw_input_sized};
    use crate::theme::{apply_app_theme, test_egui_ctx};
    use crate::widgets::markdown_preview::{
        show_markdown_preview, MarkdownPreviewCtx, MarkdownViewState,
    };

    let md = "# Title\n\n```rust\nfn main() {}\n```\n";
    let doc = parse_markdown_document(md, None, None);
    let empty_images = HashMap::new();
    for font_sz in [11.0_f32, 12.0, 14.0, 16.0, 18.0, 24.0] {
        let ctx = test_egui_ctx();
        let cfg = crag_core::AppConfig {
            theme: crag_core::ThemeKind::LimestoneLight,
            ui_font_size: font_sz,
            ..crag_core::AppConfig::default()
        };
        let pal = apply_app_theme(&ctx, &cfg, None);
        let mut view = MarkdownViewState::default();
        let out = discard_textures(ctx.run_ui(raw_input_sized(900.0, 600.0, vec![]), |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let _ = show_markdown_preview(
                        ui,
                        &doc,
                        &mut view,
                        &MarkdownPreviewCtx {
                            id_salt: egui::Id::unique(("md_code_hdr_fit", font_sz as u32)),
                            doc_version: 1,
                            theme: pal.resolved_theme,
                            editor_font_size: cfg.font_size,
                            is_read_only: false,
                            allow_input: true,
                            has_file_path: false,
                            in_project: false,
                            markdown_images: &empty_images,
                            pal: &pal,
                        },
                    );
                });
        }));

        let copy_txt = find_text_rect(&out, "Copy")
            .unwrap_or_else(|| panic!("f={font_sz}: expected Copy button label in code block"));
        let mut copy_btn_rect = None;
        let mut copy_btn_clip = egui::Rect::EVERYTHING;
        let mut hdr_rect = None;
        fn visit(
            clip: egui::Rect,
            shape: &egui::Shape,
            center: egui::Pos2,
            copy_btn: &mut Option<egui::Rect>,
            copy_clip: &mut egui::Rect,
            hdr: &mut Option<egui::Rect>,
        ) {
            match shape {
                egui::Shape::Rect(rs) => {
                    if rs.rect.contains(center) && rs.stroke.width > 0.0 && rs.rect.width() < 160.0
                    {
                        *copy_btn = Some(rs.visual_bounding_rect());
                        *copy_clip = clip;
                    } else if rs.rect.contains(center)
                        && rs.stroke.width == 0.0
                        && rs.rect.width() > 200.0
                        && rs.rect.height() < 100.0
                    {
                        *hdr = Some(rs.rect);
                    }
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        visit(clip, child, center, copy_btn, copy_clip, hdr);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            visit(
                cs.clip_rect,
                &cs.shape,
                copy_txt.center(),
                &mut copy_btn_rect,
                &mut copy_btn_clip,
                &mut hdr_rect,
            );
        }
        let btn = copy_btn_rect
            .unwrap_or_else(|| panic!("f={font_sz}: expected painted Copy button rect"));
        let hdr =
            hdr_rect.unwrap_or_else(|| panic!("f={font_sz}: expected painted code header rect"));
        assert!(
            btn.min.y >= hdr.min.y - 0.1 && btn.max.y <= hdr.max.y + 0.1,
            "f={font_sz}: Copy button ({btn:?}) overflowed code block header ({hdr:?})"
        );
        assert!(
            btn.min.y >= copy_btn_clip.min.y - 0.1 && btn.max.y <= copy_btn_clip.max.y + 0.1,
            "f={font_sz}: Copy button ({btn:?}) was clipped by {copy_btn_clip:?}"
        );
    }
}
