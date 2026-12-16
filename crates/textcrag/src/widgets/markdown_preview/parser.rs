//! `pulldown-cmark` `CommonMark` + GFM pull parser -> cached [`MarkdownDocument`] tree.
//!
//! Parsed once per buffer version (never per frame), capturing exact source line spans,
//! heading IDs and slugs (including nested headings), budgeted pre-highlighted `crag-syntax`
//! snapshots for fenced code blocks, GFM alert metadata, YAML/TOML frontmatter, exact task
//! checkbox byte ranges, and lexically contained local image requests.

use super::model::{
    normalize_heading_slug, percent_decode_uri_component, resolve_fence_language,
    resolve_markdown_image_source, slugify_heading, LocalMarkdownImageReq, MarkdownImageSource,
};
use crag_core::ropey::Rope;
use crag_syntax::{analyze_document, LanguageId, SyntaxSnapshot};
use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, LinkType, MetadataBlockKind,
    Options, Parser, Tag, TagEnd,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Upper byte bound parsed for Markdown preview so multi-megabyte log-like `.md` files remain fast.
pub(crate) const MAX_MARKDOWN_PREVIEW_BYTES: usize = 2 * 1024 * 1024;
/// Maximum nested container depth (`BlockQuote` / `List`) permitted in a parsed AST so neither
/// rendering nor recursive `Drop` can exhaust the UI thread stack.
pub(crate) const MAX_MARKDOWN_NESTING_DEPTH: usize = 24;
/// Maximum code-block size fed to `crag-syntax` per fenced block.
const MAX_CODE_BLOCK_HIGHLIGHT_BYTES: usize = 128 * 1024;
/// Maximum aggregate code-block bytes fed to `crag-syntax` across an entire document.
const MAX_TOTAL_CODE_HIGHLIGHT_BYTES: usize = 256 * 1024;
/// Maximum number of fenced code blocks highlighted with `crag-syntax` in one document.
const MAX_HIGHLIGHTED_CODE_BLOCKS: usize = 64;
/// Maximum unique local images collected per document for off-thread decoding.
pub(crate) const MAX_MARKDOWN_IMAGES: usize = 64;

/// Inclusive 0-based source line span in the Markdown buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct SourceLineSpan {
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
}

/// GitHub-style blockquote alert category (`[!NOTE]` .. `[!CAUTION]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkdownAlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl MarkdownAlertKind {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::Tip => "Tip",
            Self::Important => "Important",
            Self::Warning => "Warning",
            Self::Caution => "Caution",
        }
    }
}

/// Horizontal column alignment inside a GFM table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TableAlign {
    None,
    Left,
    Center,
    Right,
}

/// Inline text formatting flags stacked while walking inline `pulldown-cmark` events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct InlineStyle {
    pub(crate) strong: bool,
    pub(crate) emphasis: bool,
    pub(crate) strikethrough: bool,
    pub(crate) code: bool,
}

/// A single inline element inside a paragraph, heading, or table cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MarkdownInline {
    Text {
        text: String,
        style: InlineStyle,
        link_dest: Option<Arc<str>>,
    },
    SoftBreak,
    HardBreak,
    Image {
        alt: String,
        raw_dest: String,
        source: MarkdownImageSource,
        link_dest: Option<Arc<str>>,
    },
}

/// Metadata for an interactive GFM task-list checkbox (`- [ ]` / `- [\t]` / `- [x]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TaskCheckboxMeta {
    pub(crate) checked: bool,
    /// Exact byte offset in the Markdown source where `[` begins.
    pub(crate) marker_byte_offset: usize,
    /// Exact byte length of the `[...]` marker in the Markdown source.
    pub(crate) marker_byte_len: usize,
}

/// One item inside an ordered or unordered Markdown list.
#[derive(Debug, Clone)]
pub(crate) struct MarkdownListItem {
    pub(crate) task: Option<TaskCheckboxMeta>,
    pub(crate) blocks: Vec<MarkdownBlock>,
    pub(crate) span: SourceLineSpan,
}

/// One body row inside a GFM table along with its exact source line span.
#[derive(Debug, Clone)]
pub(crate) struct MarkdownTableRow {
    pub(crate) cells: Vec<Vec<MarkdownInline>>,
    pub(crate) span: SourceLineSpan,
}

/// Top-level or nested rendered block element.
#[derive(Debug, Clone)]
pub(crate) enum MarkdownBlock {
    Frontmatter {
        kind_label: &'static str,
        raw: String,
        span: SourceLineSpan,
    },
    Heading {
        heading_id: usize,
        level: u8,
        slug: String,
        inlines: Vec<MarkdownInline>,
        span: SourceLineSpan,
    },
    Paragraph {
        inlines: Vec<MarkdownInline>,
        span: SourceLineSpan,
    },
    CodeBlock {
        lang_label: Option<String>,
        code: String,
        syntax: Option<SyntaxSnapshot>,
        span: SourceLineSpan,
    },
    BlockQuote {
        alert: Option<MarkdownAlertKind>,
        blocks: Vec<MarkdownBlock>,
        span: SourceLineSpan,
    },
    List {
        start_number: Option<u64>,
        items: Vec<MarkdownListItem>,
        span: SourceLineSpan,
    },
    Table {
        alignments: Vec<TableAlign>,
        header_span: SourceLineSpan,
        headers: Vec<Vec<MarkdownInline>>,
        rows: Vec<MarkdownTableRow>,
        span: SourceLineSpan,
    },
    ThematicBreak {
        span: SourceLineSpan,
    },
}

impl MarkdownBlock {
    pub(crate) fn span(&self) -> SourceLineSpan {
        match self {
            Self::Frontmatter { span, .. }
            | Self::Heading { span, .. }
            | Self::Paragraph { span, .. }
            | Self::CodeBlock { span, .. }
            | Self::BlockQuote { span, .. }
            | Self::List { span, .. }
            | Self::Table { span, .. }
            | Self::ThematicBreak { span } => *span,
        }
    }
}

/// Heading entry recorded for the `Outline` jump dropdown and `#slug` resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HeadingTocEntry {
    pub(crate) heading_id: usize,
    pub(crate) level: u8,
    pub(crate) title: String,
    pub(crate) slug: String,
    pub(crate) block_idx: usize,
    pub(crate) line: usize,
}

/// Cached immutable parsed Markdown document ready for fast per-frame `egui` rendering.
#[derive(Debug, Clone, Default)]
pub(crate) struct MarkdownDocument {
    pub(crate) blocks: Vec<MarkdownBlock>,
    pub(crate) headings: Vec<HeadingTocEntry>,
    pub(crate) heading_slug_to_id: HashMap<String, usize>,
    pub(crate) heading_slug_to_line: HashMap<String, usize>,
    pub(crate) local_images: Vec<LocalMarkdownImageReq>,
    pub(crate) truncated_large_file: bool,
}

impl MarkdownDocument {
    /// Resolves a raw `#fragment` or slug string to `(heading_id, source_line)`.
    ///
    /// Resolution order:
    /// 1. Exact lowercase trimmed match (after stripping any leading `#`).
    /// 2. Percent-decoded lowercase trimmed match.
    /// 3. GitHub-style normalized slug fallback (`normalize_heading_slug(&percent_decoded)`).
    pub(crate) fn resolve_heading_slug(&self, raw_slug: &str) -> Option<(usize, usize)> {
        let trimmed = raw_slug.trim().trim_start_matches('#').trim();
        if trimmed.is_empty() {
            return None;
        }
        let lookup = |candidate: &str| -> Option<(usize, usize)> {
            let id = *self.heading_slug_to_id.get(candidate)?;
            let line = self
                .heading_slug_to_line
                .get(candidate)
                .copied()
                .or_else(|| self.headings.get(id).map(|h| h.line))?;
            Some((id, line))
        };

        let lower = trimmed.to_lowercase();
        if let Some(hit) = lookup(&lower) {
            return Some(hit);
        }

        let decoded = percent_decode_uri_component(trimmed);
        let decoded_lower = decoded.trim().to_lowercase();
        if decoded_lower != lower {
            if let Some(hit) = lookup(&decoded_lower) {
                return Some(hit);
            }
        }

        let normalized = normalize_heading_slug(&decoded);
        if normalized != lower && normalized != decoded_lower {
            if let Some(hit) = lookup(&normalized) {
                return Some(hit);
            }
        }

        None
    }
}

struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    fn new(src: &str) -> Self {
        let mut starts = vec![0usize];
        for (i, &b) in src.as_bytes().iter().enumerate() {
            if b == b'\n' {
                starts.push(i + 1);
            }
        }
        Self { starts }
    }

    fn byte_to_line(&self, byte_offset: usize) -> usize {
        self.starts
            .partition_point(|&s| s <= byte_offset)
            .saturating_sub(1)
    }

    fn range_to_span(&self, range: std::ops::Range<usize>) -> SourceLineSpan {
        let start_line = self.byte_to_line(range.start);
        let end_byte = range.end.saturating_sub(1).max(range.start);
        let end_line = self.byte_to_line(end_byte).max(start_line);
        SourceLineSpan {
            start_line,
            end_line,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExcessContainer {
    BlockQuote,
    List,
    ListItem,
}

enum ContainerFrame {
    Root(Vec<MarkdownBlock>),
    Frontmatter {
        kind_label: &'static str,
        raw: String,
        span: SourceLineSpan,
    },
    Heading {
        level: u8,
        explicit_id: Option<String>,
        inlines: Vec<MarkdownInline>,
        span: SourceLineSpan,
    },
    Paragraph {
        inlines: Vec<MarkdownInline>,
        span: SourceLineSpan,
    },
    CodeBlock {
        lang_tag: Option<String>,
        code: String,
        span: SourceLineSpan,
    },
    BlockQuote {
        alert: Option<MarkdownAlertKind>,
        blocks: Vec<MarkdownBlock>,
        span: SourceLineSpan,
    },
    List {
        start_number: Option<u64>,
        items: Vec<MarkdownListItem>,
        span: SourceLineSpan,
    },
    ListItem {
        task: Option<TaskCheckboxMeta>,
        blocks: Vec<MarkdownBlock>,
        pending_inlines: Vec<MarkdownInline>,
        span: SourceLineSpan,
    },
    Table {
        alignments: Vec<TableAlign>,
        header_span: SourceLineSpan,
        headers: Vec<Vec<MarkdownInline>>,
        rows: Vec<MarkdownTableRow>,
        in_head: bool,
        current_row: Vec<Vec<MarkdownInline>>,
        current_row_span: SourceLineSpan,
        span: SourceLineSpan,
    },
    TableCell {
        inlines: Vec<MarkdownInline>,
    },
    Image {
        raw_dest: String,
        alt: String,
    },
}

fn push_block(stack: &mut [ContainerFrame], block: MarkdownBlock) {
    if let Some(top) = stack.last_mut() {
        match top {
            ContainerFrame::Root(blocks) | ContainerFrame::BlockQuote { blocks, .. } => {
                blocks.push(block);
            }
            ContainerFrame::ListItem {
                blocks,
                pending_inlines,
                span,
                ..
            } => {
                if !pending_inlines.is_empty() {
                    let flushed = std::mem::take(pending_inlines);
                    blocks.push(MarkdownBlock::Paragraph {
                        inlines: flushed,
                        span: *span,
                    });
                }
                blocks.push(block);
            }
            _ => {}
        }
    }
}

fn push_inline(stack: &mut [ContainerFrame], inline: MarkdownInline, span: SourceLineSpan) {
    if let Some(top) = stack.last_mut() {
        match top {
            ContainerFrame::Heading { inlines, .. }
            | ContainerFrame::Paragraph { inlines, .. }
            | ContainerFrame::TableCell { inlines } => {
                inlines.push(inline);
            }
            ContainerFrame::ListItem {
                pending_inlines, ..
            } => {
                pending_inlines.push(inline);
            }
            ContainerFrame::BlockQuote { blocks, .. } => {
                if let Some(MarkdownBlock::Paragraph { inlines, .. }) = blocks.last_mut() {
                    inlines.push(inline);
                } else {
                    blocks.push(MarkdownBlock::Paragraph {
                        inlines: vec![inline],
                        span,
                    });
                }
            }
            ContainerFrame::Image { alt, .. } => {
                if let MarkdownInline::Text { text, .. } = inline {
                    alt.push_str(&text);
                }
            }
            _ => {}
        }
    }
}

fn plain_text_of_inlines(inlines: &[MarkdownInline]) -> String {
    let mut out = String::new();
    for item in inlines {
        match item {
            MarkdownInline::Text { text, .. } => out.push_str(text),
            MarkdownInline::SoftBreak | MarkdownInline::HardBreak => out.push(' '),
            MarkdownInline::Image { alt, .. } => out.push_str(alt),
        }
    }
    out
}

fn map_heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn map_alert_kind(kind: BlockQuoteKind) -> MarkdownAlertKind {
    match kind {
        BlockQuoteKind::Note => MarkdownAlertKind::Note,
        BlockQuoteKind::Tip => MarkdownAlertKind::Tip,
        BlockQuoteKind::Important => MarkdownAlertKind::Important,
        BlockQuoteKind::Warning => MarkdownAlertKind::Warning,
        BlockQuoteKind::Caution => MarkdownAlertKind::Caution,
    }
}

fn map_alignment(align: Alignment) -> TableAlign {
    match align {
        Alignment::None => TableAlign::None,
        Alignment::Left => TableAlign::Left,
        Alignment::Center => TableAlign::Center,
        Alignment::Right => TableAlign::Right,
    }
}

fn slice_to_safe_preview_prefix(source: &str) -> (&str, bool) {
    if source.len() <= MAX_MARKDOWN_PREVIEW_BYTES {
        return (source, false);
    }
    let mut end = MAX_MARKDOWN_PREVIEW_BYTES;
    while end > 0 && !source.is_char_boundary(end) {
        end -= 1;
    }
    if let Some(nl) = source[..end].rfind('\n') {
        end = nl + 1;
    }
    (&source[..end], true)
}

/// Extracts at most [`MAX_MARKDOWN_PREVIEW_BYTES`] from `rope` on a valid UTF-8 char boundary
/// without materializing the full rope into memory.
fn extract_bounded_rope_prefix(rope: &Rope) -> (String, bool) {
    let total_bytes = rope.len_bytes();
    if total_bytes <= MAX_MARKDOWN_PREVIEW_BYTES {
        let mut out = String::with_capacity(total_bytes);
        for chunk in rope.chunks() {
            out.push_str(chunk);
        }
        return (out, false);
    }
    let mut char_end = rope.byte_to_char(MAX_MARKDOWN_PREVIEW_BYTES);
    if rope.char_to_byte(char_end) > MAX_MARKDOWN_PREVIEW_BYTES {
        char_end = char_end.saturating_sub(1);
    }
    let slice = rope.slice(..char_end);
    let mut out = String::with_capacity(slice.len_bytes());
    for chunk in slice.chunks() {
        out.push_str(chunk);
    }
    if let Some(nl) = out.rfind('\n') {
        out.truncate(nl + 1);
    }
    (out, true)
}

/// Recursively indexes every heading in document order (including headings nested inside
/// blockquotes, callouts, and lists), assigning sequential `heading_id` values.
fn collect_headings_from_blocks(
    blocks: &mut [MarkdownBlock],
    top_block_idx: Option<usize>,
    next_heading_id: &mut usize,
    headings: &mut Vec<HeadingTocEntry>,
    heading_slug_to_id: &mut HashMap<String, usize>,
    heading_slug_to_line: &mut HashMap<String, usize>,
) {
    for (idx, block) in blocks.iter_mut().enumerate() {
        let root_block_idx = top_block_idx.unwrap_or(idx);
        match block {
            MarkdownBlock::Heading {
                heading_id,
                level,
                slug,
                inlines,
                span,
            } => {
                let id = *next_heading_id;
                *next_heading_id += 1;
                *heading_id = id;
                let title = plain_text_of_inlines(inlines);
                heading_slug_to_id.entry(slug.clone()).or_insert(id);
                heading_slug_to_line
                    .entry(slug.clone())
                    .or_insert(span.start_line);
                headings.push(HeadingTocEntry {
                    heading_id: id,
                    level: *level,
                    title,
                    slug: slug.clone(),
                    block_idx: root_block_idx,
                    line: span.start_line,
                });
            }
            MarkdownBlock::BlockQuote { blocks: inner, .. } => {
                collect_headings_from_blocks(
                    inner,
                    Some(root_block_idx),
                    next_heading_id,
                    headings,
                    heading_slug_to_id,
                    heading_slug_to_line,
                );
            }
            MarkdownBlock::List { items, .. } => {
                for item in items {
                    collect_headings_from_blocks(
                        &mut item.blocks,
                        Some(root_block_idx),
                        next_heading_id,
                        headings,
                        heading_slug_to_id,
                        heading_slug_to_line,
                    );
                }
            }
            _ => {}
        }
    }
}

/// Parses a bounded prefix of `rope` (at most [`MAX_MARKDOWN_PREVIEW_BYTES`]) into an immutable
/// [`MarkdownDocument`] without materializing the entire rope into a `String`.
pub(crate) fn parse_markdown_rope(
    rope: &Rope,
    base_dir: Option<&Path>,
    project_root: Option<&Path>,
) -> MarkdownDocument {
    let (bounded, truncated) = extract_bounded_rope_prefix(rope);
    let mut doc = parse_markdown_document(&bounded, base_dir, project_root);
    if truncated {
        doc.truncated_large_file = true;
    }
    doc
}

/// Parses `source` into an immutable [`MarkdownDocument`] cached per buffer version.
pub(crate) fn parse_markdown_document(
    source: &str,
    base_dir: Option<&Path>,
    project_root: Option<&Path>,
) -> MarkdownDocument {
    let (bounded, truncated_large_file) = slice_to_safe_preview_prefix(source);
    let line_idx = LineIndex::new(bounded);

    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_GFM);
    opts.insert(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);
    opts.insert(Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS);
    opts.insert(Options::ENABLE_HEADING_ATTRIBUTES);

    let mut stack: Vec<ContainerFrame> = vec![ContainerFrame::Root(Vec::new())];
    let mut container_depth = 0usize;
    let mut excess_containers: Vec<ExcessContainer> = Vec::new();
    let mut strong_depth = 0usize;
    let mut emphasis_depth = 0usize;
    let mut strike_depth = 0usize;
    let mut link_stack: Vec<Arc<str>> = Vec::new();
    let mut seen_slug_counts: HashMap<String, usize> = HashMap::new();
    let mut used_slugs: HashSet<String> = HashSet::new();
    let mut local_images: Vec<LocalMarkdownImageReq> = Vec::new();
    let mut seen_local_images: HashSet<PathBuf> = HashSet::new();
    let mut highlighted_code_blocks = 0usize;
    let mut highlighted_code_bytes = 0usize;

    for (ev, range) in Parser::new_ext(bounded, opts).into_offset_iter() {
        let span = line_idx.range_to_span(range.clone());
        match ev {
            Event::Start(tag) => match tag {
                Tag::MetadataBlock(kind) => {
                    let kind_label = match kind {
                        MetadataBlockKind::YamlStyle => "YAML Frontmatter",
                        MetadataBlockKind::PlusesStyle => "TOML Frontmatter",
                    };
                    stack.push(ContainerFrame::Frontmatter {
                        kind_label,
                        raw: String::new(),
                        span,
                    });
                }
                Tag::Heading { level, id, .. } => {
                    stack.push(ContainerFrame::Heading {
                        level: map_heading_level(level),
                        explicit_id: id.map(pulldown_cmark::CowStr::into_string),
                        inlines: Vec::new(),
                        span,
                    });
                }
                Tag::Paragraph => {
                    stack.push(ContainerFrame::Paragraph {
                        inlines: Vec::new(),
                        span,
                    });
                }
                Tag::CodeBlock(kind) => {
                    let lang_tag = match kind {
                        CodeBlockKind::Fenced(info) => {
                            let s = info.trim().to_owned();
                            (!s.is_empty()).then_some(s)
                        }
                        CodeBlockKind::Indented => None,
                    };
                    stack.push(ContainerFrame::CodeBlock {
                        lang_tag,
                        code: String::new(),
                        span,
                    });
                }
                Tag::BlockQuote(kind) => {
                    if container_depth < MAX_MARKDOWN_NESTING_DEPTH && excess_containers.is_empty()
                    {
                        container_depth += 1;
                        stack.push(ContainerFrame::BlockQuote {
                            alert: kind.map(map_alert_kind),
                            blocks: Vec::new(),
                            span,
                        });
                    } else {
                        excess_containers.push(ExcessContainer::BlockQuote);
                    }
                }
                Tag::List(start_number) => {
                    if container_depth < MAX_MARKDOWN_NESTING_DEPTH && excess_containers.is_empty()
                    {
                        container_depth += 1;
                        stack.push(ContainerFrame::List {
                            start_number,
                            items: Vec::new(),
                            span,
                        });
                    } else {
                        excess_containers.push(ExcessContainer::List);
                    }
                }
                Tag::Item => {
                    if excess_containers.is_empty()
                        && matches!(stack.last(), Some(ContainerFrame::List { .. }))
                    {
                        stack.push(ContainerFrame::ListItem {
                            task: None,
                            blocks: Vec::new(),
                            pending_inlines: Vec::new(),
                            span,
                        });
                    } else {
                        excess_containers.push(ExcessContainer::ListItem);
                    }
                }
                Tag::Table(alignments) => {
                    stack.push(ContainerFrame::Table {
                        alignments: alignments.into_iter().map(map_alignment).collect(),
                        header_span: span,
                        headers: Vec::new(),
                        rows: Vec::new(),
                        in_head: false,
                        current_row: Vec::new(),
                        current_row_span: span,
                        span,
                    });
                }
                Tag::TableHead => {
                    if let Some(ContainerFrame::Table {
                        header_span,
                        in_head,
                        current_row,
                        current_row_span,
                        ..
                    }) = stack.last_mut()
                    {
                        *in_head = true;
                        current_row.clear();
                        *header_span = span;
                        *current_row_span = span;
                    }
                }
                Tag::TableRow => {
                    if let Some(ContainerFrame::Table {
                        current_row,
                        current_row_span,
                        ..
                    }) = stack.last_mut()
                    {
                        current_row.clear();
                        *current_row_span = span;
                    }
                }
                Tag::TableCell => {
                    stack.push(ContainerFrame::TableCell {
                        inlines: Vec::new(),
                    });
                }
                Tag::Strong => strong_depth += 1,
                Tag::Emphasis => emphasis_depth += 1,
                Tag::Strikethrough => strike_depth += 1,
                Tag::Link {
                    link_type,
                    dest_url,
                    ..
                } => {
                    let dest: Arc<str> = if link_type == LinkType::Email
                        && !dest_url
                            .as_bytes()
                            .get(..7)
                            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"mailto:"))
                    {
                        Arc::from(format!("mailto:{dest_url}"))
                    } else {
                        Arc::from(dest_url.as_ref())
                    };
                    link_stack.push(dest);
                }
                Tag::Image { dest_url, .. } => {
                    stack.push(ContainerFrame::Image {
                        raw_dest: dest_url.into_string(),
                        alt: String::new(),
                    });
                }
                _ => {}
            },
            Event::End(tag_end) => match tag_end {
                TagEnd::MetadataBlock(_) => {
                    if let Some(ContainerFrame::Frontmatter {
                        kind_label,
                        raw,
                        span,
                    }) = stack.pop()
                    {
                        push_block(
                            &mut stack,
                            MarkdownBlock::Frontmatter {
                                kind_label,
                                raw: raw.trim_end().to_owned(),
                                span,
                            },
                        );
                    }
                }
                TagEnd::Heading(_) => {
                    if let Some(ContainerFrame::Heading {
                        level,
                        explicit_id,
                        inlines,
                        span,
                    }) = stack.pop()
                    {
                        let plain = plain_text_of_inlines(&inlines);
                        let slug_src = explicit_id
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or(&plain);
                        let slug =
                            slugify_heading(slug_src, &mut seen_slug_counts, &mut used_slugs);
                        push_block(
                            &mut stack,
                            MarkdownBlock::Heading {
                                heading_id: 0,
                                level,
                                slug,
                                inlines,
                                span,
                            },
                        );
                    }
                }
                TagEnd::Paragraph => {
                    if let Some(ContainerFrame::Paragraph { inlines, span }) = stack.pop() {
                        push_block(&mut stack, MarkdownBlock::Paragraph { inlines, span });
                    }
                }
                TagEnd::CodeBlock => {
                    if let Some(ContainerFrame::CodeBlock {
                        lang_tag,
                        mut code,
                        span,
                    }) = stack.pop()
                    {
                        if code.ends_with('\n') {
                            code.pop();
                            if code.ends_with('\r') {
                                code.pop();
                            }
                        }
                        let language = lang_tag.as_deref().and_then(resolve_fence_language);
                        let lang_label =
                            language.map(|l| l.display_name().to_owned()).or_else(|| {
                                lang_tag.as_deref().and_then(|info| {
                                    let tok = info
                                        .split(|c: char| {
                                            c.is_ascii_whitespace() || c == ',' || c == '{'
                                        })
                                        .next()
                                        .unwrap_or("")
                                        .trim();
                                    (!tok.is_empty()).then(|| tok.to_owned())
                                })
                            });
                        let syntax = language.and_then(|lang| {
                            if lang == LanguageId::PlainLog
                                || code.len() > MAX_CODE_BLOCK_HIGHLIGHT_BYTES
                                || highlighted_code_blocks >= MAX_HIGHLIGHTED_CODE_BLOCKS
                                || highlighted_code_bytes.saturating_add(code.len())
                                    > MAX_TOTAL_CODE_HIGHLIGHT_BYTES
                            {
                                return None;
                            }
                            highlighted_code_blocks += 1;
                            highlighted_code_bytes =
                                highlighted_code_bytes.saturating_add(code.len());
                            Some(analyze_document(lang, &code, 0))
                        });
                        push_block(
                            &mut stack,
                            MarkdownBlock::CodeBlock {
                                lang_label,
                                code,
                                syntax,
                                span,
                            },
                        );
                    }
                }
                TagEnd::BlockQuote(_) => {
                    if excess_containers.last() == Some(&ExcessContainer::BlockQuote) {
                        excess_containers.pop();
                    } else if matches!(stack.last(), Some(ContainerFrame::BlockQuote { .. })) {
                        if let Some(ContainerFrame::BlockQuote {
                            alert,
                            blocks,
                            span,
                        }) = stack.pop()
                        {
                            container_depth = container_depth.saturating_sub(1);
                            push_block(
                                &mut stack,
                                MarkdownBlock::BlockQuote {
                                    alert,
                                    blocks,
                                    span,
                                },
                            );
                        }
                    }
                }
                TagEnd::List(_) => {
                    if excess_containers.last() == Some(&ExcessContainer::List) {
                        excess_containers.pop();
                    } else if matches!(stack.last(), Some(ContainerFrame::List { .. })) {
                        if let Some(ContainerFrame::List {
                            start_number,
                            items,
                            span,
                        }) = stack.pop()
                        {
                            container_depth = container_depth.saturating_sub(1);
                            push_block(
                                &mut stack,
                                MarkdownBlock::List {
                                    start_number,
                                    items,
                                    span,
                                },
                            );
                        }
                    }
                }
                TagEnd::Item => {
                    if excess_containers.last() == Some(&ExcessContainer::ListItem) {
                        excess_containers.pop();
                    } else if matches!(stack.last(), Some(ContainerFrame::ListItem { .. })) {
                        if let Some(ContainerFrame::ListItem {
                            task,
                            mut blocks,
                            pending_inlines,
                            span,
                        }) = stack.pop()
                        {
                            if !pending_inlines.is_empty() {
                                blocks.push(MarkdownBlock::Paragraph {
                                    inlines: pending_inlines,
                                    span,
                                });
                            }
                            if let Some(ContainerFrame::List { items, .. }) = stack.last_mut() {
                                items.push(MarkdownListItem { task, blocks, span });
                            }
                        }
                    }
                }
                TagEnd::TableHead => {
                    if let Some(ContainerFrame::Table {
                        headers,
                        in_head,
                        current_row,
                        ..
                    }) = stack.last_mut()
                    {
                        *headers = std::mem::take(current_row);
                        *in_head = false;
                    }
                }
                TagEnd::TableRow => {
                    if let Some(ContainerFrame::Table {
                        header_span,
                        headers,
                        rows,
                        in_head,
                        current_row,
                        current_row_span,
                        ..
                    }) = stack.last_mut()
                    {
                        let cells = std::mem::take(current_row);
                        if *in_head {
                            *headers = cells;
                            *header_span = *current_row_span;
                        } else {
                            rows.push(MarkdownTableRow {
                                cells,
                                span: *current_row_span,
                            });
                        }
                    }
                }
                TagEnd::TableCell => {
                    if let Some(ContainerFrame::TableCell { inlines }) = stack.pop() {
                        if let Some(ContainerFrame::Table { current_row, .. }) = stack.last_mut() {
                            current_row.push(inlines);
                        }
                    }
                }
                TagEnd::Table => {
                    if let Some(ContainerFrame::Table {
                        alignments,
                        header_span,
                        headers,
                        rows,
                        span,
                        ..
                    }) = stack.pop()
                    {
                        push_block(
                            &mut stack,
                            MarkdownBlock::Table {
                                alignments,
                                header_span,
                                headers,
                                rows,
                                span,
                            },
                        );
                    }
                }
                TagEnd::Strong => strong_depth = strong_depth.saturating_sub(1),
                TagEnd::Emphasis => emphasis_depth = emphasis_depth.saturating_sub(1),
                TagEnd::Strikethrough => strike_depth = strike_depth.saturating_sub(1),
                TagEnd::Link => {
                    link_stack.pop();
                }
                TagEnd::Image => {
                    if let Some(ContainerFrame::Image { raw_dest, alt }) = stack.pop() {
                        let mut source =
                            resolve_markdown_image_source(&raw_dest, base_dir, project_root);
                        if let MarkdownImageSource::LocalPath {
                            ref path,
                            ref allowed_roots,
                        } = source
                        {
                            if !seen_local_images.contains(path) {
                                if local_images.len() < MAX_MARKDOWN_IMAGES {
                                    seen_local_images.insert(path.clone());
                                    local_images.push(LocalMarkdownImageReq {
                                        path: path.clone(),
                                        allowed_roots: allowed_roots.clone(),
                                    });
                                } else {
                                    source = MarkdownImageSource::SkippedCap(raw_dest.clone());
                                }
                            }
                        }
                        push_inline(
                            &mut stack,
                            MarkdownInline::Image {
                                alt,
                                raw_dest,
                                source,
                                link_dest: link_stack.last().cloned(),
                            },
                            span,
                        );
                    }
                }
                _ => {}
            },
            Event::Text(text) => {
                if let Some(ContainerFrame::CodeBlock { code, .. }) = stack.last_mut() {
                    code.push_str(&text);
                } else if let Some(ContainerFrame::Frontmatter { raw, .. }) = stack.last_mut() {
                    raw.push_str(&text);
                } else {
                    push_inline(
                        &mut stack,
                        MarkdownInline::Text {
                            text: text.into_string(),
                            style: InlineStyle {
                                strong: strong_depth > 0,
                                emphasis: emphasis_depth > 0,
                                strikethrough: strike_depth > 0,
                                code: false,
                            },
                            link_dest: link_stack.last().cloned(),
                        },
                        span,
                    );
                }
            }
            Event::Code(code_str) => {
                push_inline(
                    &mut stack,
                    MarkdownInline::Text {
                        text: code_str.into_string(),
                        style: InlineStyle {
                            strong: strong_depth > 0,
                            emphasis: emphasis_depth > 0,
                            strikethrough: strike_depth > 0,
                            code: true,
                        },
                        link_dest: link_stack.last().cloned(),
                    },
                    span,
                );
            }
            Event::SoftBreak => {
                if let Some(ContainerFrame::CodeBlock { code, .. }) = stack.last_mut() {
                    code.push('\n');
                } else {
                    push_inline(&mut stack, MarkdownInline::SoftBreak, span);
                }
            }
            Event::HardBreak => {
                push_inline(&mut stack, MarkdownInline::HardBreak, span);
            }
            Event::Rule => {
                push_block(&mut stack, MarkdownBlock::ThematicBreak { span });
            }
            Event::TaskListMarker(checked) => {
                if !excess_containers.contains(&ExcessContainer::ListItem) {
                    for frame in stack.iter_mut().rev() {
                        match frame {
                            ContainerFrame::ListItem { task, .. } => {
                                if task.is_none() {
                                    *task = Some(TaskCheckboxMeta {
                                        checked,
                                        marker_byte_offset: range.start,
                                        marker_byte_len: range.end.saturating_sub(range.start),
                                    });
                                }
                                break;
                            }
                            ContainerFrame::Paragraph { .. } => {}
                            _ => break,
                        }
                    }
                }
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                // Render raw HTML line breaks cleanly while ignoring unsafe HTML tags.
                let trimmed = html.trim();
                if trimmed.eq_ignore_ascii_case("<br>")
                    || trimmed.eq_ignore_ascii_case("<br/>")
                    || trimmed.eq_ignore_ascii_case("<br />")
                {
                    push_inline(&mut stack, MarkdownInline::HardBreak, span);
                }
            }
            _ => {}
        }
    }

    let mut blocks = match stack.into_iter().next() {
        Some(ContainerFrame::Root(blocks)) => blocks,
        _ => Vec::new(),
    };

    let mut next_heading_id = 0usize;
    let mut headings = Vec::new();
    let mut heading_slug_to_id = HashMap::new();
    let mut heading_slug_to_line = HashMap::new();
    collect_headings_from_blocks(
        &mut blocks,
        None,
        &mut next_heading_id,
        &mut headings,
        &mut heading_slug_to_id,
        &mut heading_slug_to_line,
    );

    MarkdownDocument {
        blocks,
        headings,
        heading_slug_to_id,
        heading_slug_to_line,
        local_images,
        truncated_large_file,
    }
}
