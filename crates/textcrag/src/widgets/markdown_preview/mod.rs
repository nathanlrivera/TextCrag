//! Native `CommonMark` + GFM Markdown preview powered by `pulldown-cmark`,
//! reusing `crag-syntax` (42 languages) for fenced code blocks and `image` + `resvg`
//! for offline local images/SVGs.

mod model;
mod parser;
mod render;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use model::MarkdownImageSource;
pub(crate) use model::{
    classify_markdown_link, compute_task_checkbox_toggle_in_rope, editor_line_to_preview_y,
    inspect_external_url, preview_y_to_editor_line, MarkdownDocCacheKey, MarkdownLinkTarget,
    MarkdownViewMode, MarkdownViewState,
};
#[cfg(test)]
pub(crate) use parser::{
    parse_markdown_document, MarkdownBlock, MarkdownInline, MAX_MARKDOWN_NESTING_DEPTH,
};
pub(crate) use parser::{parse_markdown_rope, MarkdownDocument};
pub(crate) use render::{
    show_markdown_header, show_markdown_preview, MarkdownPreviewAction, MarkdownPreviewCtx,
    MarkdownPreviewOutcome,
};
