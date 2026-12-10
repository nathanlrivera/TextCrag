//! Diff & Merge Suite:
//! - Side-by-Side & Unified Diff Viewer (`Ctrl+D`, Compare with Clipboard, Open Blank Diff Window)
//!   with straight-edged hunk connectors, intra-line word highlights, `⇥`/`⇤` apply arrows, `F7`/`Shift+F7`
//! - 3-Way Merge Conflict Resolver (*Yours* | *Editable Result* | *Theirs*) with 1-click `Apply Non-Conflicting Changes`

mod image_diff;
mod paint;
mod three_way_model;
mod three_way_ui;
mod two_way_model;
mod two_way_ui;
mod unified_ui;

#[cfg(test)]
mod tests;

pub(crate) use image_diff::{DiffImageState, ImageDiffSideSource};
pub(crate) use three_way_model::{
    MergeDestinationWarning, MergeDestinationWarningKind, MergeTabState,
};
pub(crate) use two_way_model::{
    DiffFileSeries, DiffPaneSpec, DiffTabSpec, DiffTabState, StagedHunkKey,
};

/// Borrowed per-frame inputs required to render a Diff or 3-Way Merge editor tab.
pub(crate) struct DiffTabRenderCtx<'a> {
    pub(crate) tab_id: u64,
    pub(crate) group_id: u64,
    pub(crate) is_focused: bool,
    pub(crate) cfg: &'a crag_core::AppConfig,
    pub(crate) keymap: &'a crag_core::KeymapRegistry,
    pub(crate) pal: &'a crate::theme::ThemePalette,
}

use crag_core::TextBuffer;
use crag_syntax::{analyze_document, LanguageId, SyntaxSnapshot};
use std::sync::Arc;

/// Cached syntax analysis entry keyed by `(language, buffer_version)`.
pub(super) type SyntaxCacheEntry = (LanguageId, u64, Arc<SyntaxSnapshot>);

/// Returns a cached [`SyntaxSnapshot`] when `(lang, buf.version)` matches, otherwise re-analyzes.
pub(super) fn cached_syntax_snapshot(
    cache: &mut Option<SyntaxCacheEntry>,
    lang: LanguageId,
    buf: &TextBuffer,
) -> Arc<SyntaxSnapshot> {
    if let Some((cached_lang, cached_ver, snap)) = cache {
        if *cached_lang == lang && *cached_ver == buf.version {
            return Arc::clone(snap);
        }
    }
    let snap = Arc::new(analyze_document(lang, &buf.text(), buf.version));
    *cache = Some((lang, buf.version, Arc::clone(&snap)));
    snap
}
