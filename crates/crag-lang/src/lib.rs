//! `crag-lang` — Lightweight language registry (42 languages) and syntax snapshot types
//! shared by `crag-syntax`, `crag-search`, and `textcrag` without pulling in Tree-sitter.

mod language;
mod types;

pub use language::{CommentTokens, FileBadge, LanguageId};
pub use types::{
    build_region_folds_from_markers, extract_region_folds, extract_region_folds_from_rope,
    parse_region_marker_line, AstRange, FoldKind, FoldRegion, HighlightSpan, RegionMarkerKind,
    SyntaxSnapshot, TokenKind,
};
