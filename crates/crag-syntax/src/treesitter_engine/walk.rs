//! Unified Tree-sitter CST snapshot extraction:
//! - Full `&str` extraction (`extract_snapshot_from_str`) for direct `analyze_document` callers,
//!   including full `ast_ranges`.
//! - Incremental `&Rope` extraction (`extract_initial_from_rope`, `build_incremental_snapshot`)
//!   that shares `Arc<Vec<HighlightSpan>>` lines, prunes single-line subtrees when collecting CST
//!   folds, and reuses cached `#region` markers without full-file `ast_ranges` allocation.

use super::queries::{highlight_tree_rope, highlight_tree_str};
use super::spans::{
    compute_line_starts, normalize_line_spans, push_multiline_span_rope,
    push_multiline_span_with_cursor, LineColCursor,
};
use crag_core::ropey::{Rope, RopeSlice};
use crag_lang::{
    build_region_folds_from_markers, extract_region_folds, parse_region_marker_line, AstRange,
    FoldKind, FoldRegion, HighlightSpan, LanguageId, RegionMarkerKind, SyntaxSnapshot,
};
use std::sync::Arc;
use tree_sitter::{Node, Tree};

pub(super) fn wrap_lines_arc(lines: Vec<Vec<HighlightSpan>>) -> Vec<Arc<Vec<HighlightSpan>>> {
    let empty = SyntaxSnapshot::empty_line();
    lines
        .into_iter()
        .map(|mut spans| {
            if spans.is_empty() {
                Arc::clone(&empty)
            } else {
                normalize_line_spans(&mut spans);
                Arc::new(spans)
            }
        })
        .collect()
}

pub(super) fn parse_region_marker_rope_line(
    line: RopeSlice<'_>,
    scratch: &mut String,
) -> Option<RegionMarkerKind> {
    if let Some(s) = line.as_str() {
        parse_region_marker_line(s)
    } else {
        scratch.clear();
        for chunk in line.chunks() {
            scratch.push_str(chunk);
        }
        parse_region_marker_line(scratch)
    }
}

pub(super) fn collect_region_markers_from_rope(rope: &Rope) -> Vec<(usize, RegionMarkerKind)> {
    let mut markers = Vec::new();
    let mut scratch = String::new();
    for (idx, line) in rope.lines().enumerate() {
        if let Some(kind) = parse_region_marker_rope_line(line, &mut scratch) {
            markers.push((idx, kind));
        }
    }
    markers
}

pub(super) fn extract_snapshot_from_str(
    lang: LanguageId,
    text: &str,
    tree: &Tree,
    buffer_version: u64,
) -> SyntaxSnapshot {
    let line_starts = compute_line_starts(text);
    let line_count = line_starts.len().max(1);
    let mut raw_lines = vec![Vec::new(); line_count];
    let mut cursor = LineColCursor::default();
    highlight_tree_str(lang, text, tree, None, |start_byte, end_byte, kind| {
        push_multiline_span_with_cursor(
            text,
            &line_starts,
            start_byte,
            end_byte,
            kind,
            &mut raw_lines,
            &mut cursor,
        );
    });

    let mut snap = SyntaxSnapshot {
        language: lang,
        buffer_version,
        snapshot_id: SyntaxSnapshot::next_snapshot_id(),
        is_analyzed: true,
        lines: wrap_lines_arc(raw_lines),
        folds: Vec::new(),
        ast_ranges: Vec::new(),
    };
    collect_ast_and_folds(tree, &mut snap);
    extract_region_folds(text, &mut snap.folds);
    snap.folds.sort_by_key(|f| (f.start_line, f.end_line));
    snap.folds.dedup_by_key(|f| f.start_line);
    snap
}

pub(super) fn extract_initial_from_rope(
    lang: LanguageId,
    rope: &Rope,
    tree: &Tree,
    buffer_version: u64,
) -> (SyntaxSnapshot, Vec<(usize, RegionMarkerKind)>) {
    let line_count = rope.len_lines().max(1);
    let mut raw_lines = vec![Vec::new(); line_count];
    highlight_tree_rope(lang, rope, tree, None, |start_byte, end_byte, kind| {
        push_multiline_span_rope(rope, start_byte, end_byte, kind, &mut raw_lines);
    });
    let lines = wrap_lines_arc(raw_lines);
    let region_markers = collect_region_markers_from_rope(rope);
    let snap = build_incremental_snapshot(lang, tree, buffer_version, lines, &region_markers);
    (snap, region_markers)
}

pub(super) fn build_incremental_snapshot(
    lang: LanguageId,
    tree: &Tree,
    buffer_version: u64,
    lines: Vec<Arc<Vec<HighlightSpan>>>,
    region_markers: &[(usize, RegionMarkerKind)],
) -> SyntaxSnapshot {
    let mut folds = Vec::new();
    collect_cst_folds(tree, &mut folds);
    build_region_folds_from_markers(region_markers, &mut folds);
    folds.sort_by_key(|f| (f.start_line, f.end_line));
    folds.dedup_by_key(|f| f.start_line);
    SyntaxSnapshot {
        language: lang,
        buffer_version,
        snapshot_id: SyntaxSnapshot::next_snapshot_id(),
        is_analyzed: true,
        lines,
        folds,
        ast_ranges: Vec::new(),
    }
}

fn collect_cst_folds(tree: &Tree, folds: &mut Vec<FoldRegion>) {
    let mut cursor = tree.walk();
    let mut descend = true;
    loop {
        if descend {
            let node = cursor.node();
            let start_row = node.start_position().row;
            let end_row = node.end_position().row;
            if end_row > start_row {
                maybe_push_fold(node, node.kind(), folds);
                if cursor.goto_first_child() {
                    continue;
                }
            }
        }
        if cursor.goto_next_sibling() {
            descend = true;
        } else if cursor.goto_parent() {
            descend = false;
        } else {
            break;
        }
    }
}

fn collect_ast_and_folds(tree: &Tree, snap: &mut SyntaxSnapshot) {
    let root = tree.root_node();
    let mut stack: Vec<Node> = vec![root];

    while let Some(node) = stack.pop() {
        let kind = node.kind();
        let start_byte = node.start_byte();
        let end_byte = node.end_byte();

        // 1. AST Ranges for Extend/Shrink Selection (`Ctrl+W`)
        if node.is_named() && end_byte > start_byte {
            snap.ast_ranges.push(AstRange {
                start_byte: u32::try_from(start_byte).unwrap_or(u32::MAX),
                end_byte: u32::try_from(end_byte).unwrap_or(u32::MAX),
            });
        }

        // 2. Fold Regions (skip root CST node, e.g. Python's top-level `module`)
        maybe_push_fold(node, kind, &mut snap.folds);

        // Push children in reverse order so traversal is left-to-right
        let count = node.child_count();
        for i in (0..count).rev() {
            if let Some(ch) = node.child(i) {
                stack.push(ch);
            }
        }
    }
}

fn maybe_push_fold(node: Node, kind: &str, folds: &mut Vec<FoldRegion>) {
    let start_pt = node.start_position();
    let end_pt = node.end_position();
    if node.parent().is_some() && end_pt.row > start_pt.row && is_foldable_kind(kind) {
        let fold_kind = if kind.contains("comment") {
            FoldKind::Comment
        } else if kind.contains("import") || kind.contains("use_") || kind.contains("using") {
            FoldKind::Imports
        } else {
            FoldKind::Block
        };
        let placeholder = match fold_kind {
            FoldKind::Comment => "/* ... */".to_string(),
            FoldKind::Imports => "...".to_string(),
            _ => "{...}".to_string(),
        };
        folds.push(FoldRegion {
            start_line: start_pt.row,
            end_line: end_pt.row,
            kind: fold_kind,
            placeholder,
        });
    }
}

fn is_foldable_kind(kind: &str) -> bool {
    matches!(
        kind,
        "block"
            | "compound_statement"
            | "declaration_list"
            | "field_declaration_list"
            | "enum_variant_list"
            | "statement_block"
            | "class_body"
            | "interface_body"
            | "struct_body"
            | "enum_body"
            | "function_body"
            | "table_constructor"
            | "object"
            | "array"
            | "suite"
            | "body_statement"
            | "function_definition"
            | "function_item"
            | "function_declaration"
            | "method_declaration"
            | "class_definition"
            | "class_declaration"
            | "object_declaration"
            | "object_definition"
            | "trait_definition"
            | "protocol_declaration"
            | "record_declaration"
            | "struct_declaration"
            | "struct_item"
            | "impl_item"
            | "element"
            | "rule_set"
            | "block_comment"
            | "multiline_comment"
            | "comment"
            | "method"
            | "class"
            | "module"
            | "do_block"
            | "import_declaration"
            | "import_statement"
            | "import_from_statement"
            | "use_declaration"
            | "using_directive"
    )
}
