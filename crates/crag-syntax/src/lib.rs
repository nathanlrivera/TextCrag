//! `crag-syntax` — Self-contained 42-language Tree-sitter & structural highlighting engine,
//! lossless JSON formatters, structural actions (Expand/Shrink Selection, Smart Join),
//! subword fuzzy matching, and background workspace file index (Search All).

mod ast_actions;
mod custom_langs;
mod format;
mod fuzzy;
mod treesitter_engine;
mod workspace_index;

pub use ast_actions::{
    enclosing_string_on_line, extend_selection, extend_selection_with_ast, shrink_selection,
    smart_join_lines,
};
pub use crag_lang::{
    AstRange, CommentTokens, FileBadge, FoldKind, FoldRegion, HighlightSpan, LanguageId,
    SyntaxSnapshot, TokenKind,
};
pub use format::{
    format_json, json_fold_range_at_byte, json_path_at_byte, minify_json, sort_json_keys_pretty,
};
pub use fuzzy::{fuzzy_match, parse_goto_suffix, FuzzyMatch};
pub use treesitter_engine::{IncrementalTreeCache, RopeAnalyzeParams};
pub use workspace_index::{IndexedFile, WorkspaceIndex};

/// Unified entry point: parses & highlights any supported language into a `SyntaxSnapshot`.
pub fn analyze_document(lang: LanguageId, text: &str, buffer_version: u64) -> SyntaxSnapshot {
    if let Some(snap) = treesitter_engine::analyze_with_tree_sitter(lang, text, buffer_version) {
        snap
    } else {
        custom_langs::analyze_custom(lang, text, buffer_version)
    }
}

/// Viewport-only syntax highlighter for huge files (`> 2 MB`): analyzes only the visible line slice
/// and returns a `SyntaxSnapshot` with folds shifted by `start_line_offset`.
pub fn analyze_lines_slice(
    lang: LanguageId,
    slice_text: &str,
    start_line_offset: usize,
    buffer_version: u64,
) -> SyntaxSnapshot {
    let mut snap = analyze_document(lang, slice_text, buffer_version);
    for f in &mut snap.folds {
        f.start_line += start_line_offset;
        f.end_line += start_line_offset;
    }
    snap
}

#[cfg(test)]
mod tests;
