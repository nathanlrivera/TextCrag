//! Pooled Tree-sitter parser and persistent per-buffer incremental CST cache.

use super::tree_sitter_language;
use super::walk::{
    build_incremental_snapshot, extract_initial_from_rope, parse_region_marker_rope_line,
    wrap_lines_arc,
};
use crag_core::ropey::Rope;
use crag_core::{BufferId, ByteEdit};
use crag_lang::{AstRange, HighlightSpan, LanguageId, RegionMarkerKind, SyntaxSnapshot};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use tree_sitter::{InputEdit, Parser, Point, Tree};

thread_local! {
    static TS_PARSER: RefCell<Parser> = RefCell::new(Parser::new());
}

pub(crate) fn parse_with_pooled_parser(lang: LanguageId, text: &str) -> Option<Tree> {
    let ts_lang = tree_sitter_language(lang)?;
    TS_PARSER.with(|cell| {
        let mut parser = cell.borrow_mut();
        parser.reset();
        parser.set_language(&ts_lang).ok()?;
        parser.parse(text, None)
    })
}

fn parse_rope_with_parser(
    parser: &mut Parser,
    lang: LanguageId,
    rope: &Rope,
    old_tree: Option<&Tree>,
) -> Option<Tree> {
    let ts_lang = tree_sitter_language(lang)?;
    parser.reset();
    parser.set_language(&ts_lang).ok()?;
    let total_bytes = rope.len_bytes();
    parser.parse_with_options(
        &mut |byte_idx: usize, _pos: Point| -> &[u8] {
            if byte_idx >= total_bytes {
                &[]
            } else {
                let (chunk, chunk_byte_idx, _, _) = rope.chunk_at_byte(byte_idx);
                &chunk.as_bytes()[byte_idx - chunk_byte_idx..]
            }
        },
        old_tree,
        None,
    )
}

struct CachedTree {
    lang: LanguageId,
    version: u64,
    tree: Tree,
    lines: Vec<Arc<Vec<HighlightSpan>>>,
    region_markers: Vec<(usize, RegionMarkerKind)>,
}

/// Persistent per-buffer Tree-sitter CST cache enabling O(edit) incremental reparsing
/// via `Tree::edit`, range-scoped incremental line highlighting with shared `Arc` line spans,
/// incremental `#region` marker maintenance, on-demand AST range lookup, and zero-copy Rope chunk feeding.
pub struct IncrementalTreeCache {
    parser: Parser,
    trees: HashMap<BufferId, CachedTree>,
}

impl Default for IncrementalTreeCache {
    fn default() -> Self {
        Self::new()
    }
}

pub struct RopeAnalyzeParams<'a> {
    pub bid: BufferId,
    pub lang: LanguageId,
    pub rope: &'a Rope,
    pub version: u64,
    pub base_version: u64,
    pub edits: &'a [ByteEdit],
    pub reset_tree: bool,
}

impl IncrementalTreeCache {
    pub fn new() -> Self {
        Self {
            parser: Parser::new(),
            trees: HashMap::new(),
        }
    }

    pub fn remove(&mut self, bid: BufferId) {
        self.trees.remove(&bid);
    }

    pub fn clear(&mut self) {
        self.trees.clear();
    }

    pub fn analyze_rope(&mut self, params: RopeAnalyzeParams<'_>) -> SyntaxSnapshot {
        let RopeAnalyzeParams {
            bid,
            lang,
            rope,
            version,
            base_version,
            edits,
            reset_tree,
        } = params;
        if tree_sitter_language(lang).is_none() {
            self.trees.remove(&bid);
            return crate::custom_langs::analyze_custom(lang, &rope.to_string(), version);
        }

        let cached = self.trees.remove(&bid);
        let mut old_entry = match cached {
            Some(entry) if !reset_tree && entry.lang == lang && entry.version == base_version => {
                if entry.version == version && edits.is_empty() {
                    let snap = build_incremental_snapshot(
                        lang,
                        &entry.tree,
                        version,
                        entry.lines.clone(),
                        &entry.region_markers,
                    );
                    self.trees.insert(bid, entry);
                    return snap;
                }
                if !edits.is_empty() {
                    Some(entry)
                } else {
                    None
                }
            }
            _ => None,
        };

        let mut edited_line_ranges: Vec<(usize, usize)> = Vec::new();
        let mut lines_synced = false;
        if let Some(entry) = old_entry.as_mut() {
            lines_synced = true;
            let empty_line = SyntaxSnapshot::empty_line();
            for e in edits {
                entry.tree.edit(&InputEdit {
                    start_byte: e.start_byte,
                    old_end_byte: e.old_end_byte,
                    new_end_byte: e.new_end_byte,
                    start_position: Point::new(e.start_row, e.start_col_byte),
                    old_end_position: Point::new(e.old_end_row, e.old_end_col_byte),
                    new_end_position: Point::new(e.new_end_row, e.new_end_col_byte),
                });
                if lines_synced
                    && e.start_row <= e.old_end_row
                    && e.old_end_row < entry.lines.len()
                    && e.start_row <= e.new_end_row
                {
                    let old_span = e.old_end_row - e.start_row + 1;
                    let new_span = e.new_end_row - e.start_row + 1;
                    entry.lines.splice(
                        e.start_row..=e.old_end_row,
                        std::iter::repeat_with(|| Arc::clone(&empty_line)).take(new_span),
                    );
                    let delta = new_span as isize - old_span as isize;
                    // Drop markers on overwritten/deleted lines and shift markers below.
                    entry.region_markers.retain_mut(|(line_idx, _)| {
                        if *line_idx < e.start_row {
                            true
                        } else if *line_idx <= e.old_end_row {
                            false
                        } else {
                            *line_idx = (*line_idx as isize + delta).max(0) as usize;
                            true
                        }
                    });
                    for (rs, re) in &mut edited_line_ranges {
                        if *re < e.start_row {
                            continue;
                        }
                        if *rs > e.old_end_row {
                            *rs = (*rs as isize + delta).max(0) as usize;
                            *re = (*re as isize + delta).max(0) as usize;
                        } else {
                            *rs = (*rs).min(e.start_row);
                            *re = ((*re as isize + delta).max(e.new_end_row as isize)) as usize;
                        }
                    }
                    edited_line_ranges.push((e.start_row, e.new_end_row));
                } else {
                    lines_synced = false;
                }
            }
        }

        let old_tree_ref = old_entry.as_ref().map(|e| &e.tree);
        if let Some(new_tree) = parse_rope_with_parser(&mut self.parser, lang, rope, old_tree_ref) {
            let target_line_count = rope.len_lines().max(1);
            if let Some(mut entry) =
                old_entry.filter(|e| lines_synced && e.lines.len() == target_line_count)
            {
                let total_bytes = rope.len_bytes();
                let merged_edited = merge_line_ranges(edited_line_ranges, target_line_count);
                update_region_markers_for_ranges(rope, &merged_edited, &mut entry.region_markers);

                let mut dirty_line_ranges = merged_edited;
                for r in entry.tree.changed_ranges(&new_tree) {
                    let s_b = r.start_byte.min(total_bytes);
                    let e_b = r.end_byte.min(total_bytes);
                    let s_line = rope.byte_to_line(s_b);
                    let e_line = if e_b > s_b {
                        rope.byte_to_line(e_b.saturating_sub(1))
                    } else {
                        s_line
                    };
                    dirty_line_ranges.push((s_line, e_line));
                }

                let merged_dirty = merge_line_ranges(dirty_line_ranges, target_line_count);
                let empty_line = SyntaxSnapshot::empty_line();
                for (s_line, e_line) in merged_dirty {
                    let start_b = rope.line_to_byte(s_line);
                    let end_b = if e_line + 1 < target_line_count {
                        rope.line_to_byte(e_line + 1)
                    } else {
                        total_bytes
                    };
                    let mut tmp = vec![Vec::new(); e_line - s_line + 1];
                    highlight_byte_range_into(
                        lang,
                        rope,
                        &new_tree,
                        start_b..end_b,
                        s_line,
                        &mut tmp,
                    );
                    for (offset, spans) in tmp.into_iter().enumerate() {
                        entry.lines[s_line + offset] = if spans.is_empty() {
                            Arc::clone(&empty_line)
                        } else {
                            Arc::new(spans)
                        };
                    }
                }
                let snap = build_incremental_snapshot(
                    lang,
                    &new_tree,
                    version,
                    entry.lines.clone(),
                    &entry.region_markers,
                );
                entry.version = version;
                entry.tree = new_tree;
                self.trees.insert(bid, entry);
                snap
            } else {
                let (snap, region_markers) =
                    extract_initial_from_rope(lang, rope, &new_tree, version);
                self.trees.insert(
                    bid,
                    CachedTree {
                        lang,
                        version,
                        tree: new_tree,
                        lines: snap.lines.clone(),
                        region_markers,
                    },
                );
                snap
            }
        } else {
            SyntaxSnapshot::empty(lang, version, rope.len_lines().max(1))
        }
    }

    /// Queries enclosing named CST node byte ranges on demand from the cached parse tree
    /// for `bid`, avoiding eager full-file `ast_ranges` flattening on every edit.
    pub fn enclosing_ast_ranges(
        &self,
        bid: BufferId,
        lang: LanguageId,
        version: u64,
        byte_range: Range<usize>,
    ) -> Option<Vec<AstRange>> {
        let entry = self.trees.get(&bid)?;
        if entry.lang != lang || entry.version != version {
            return None;
        }
        let root = entry.tree.root_node();
        let root_end = root.end_byte();
        let start = byte_range.start.min(root_end);
        let end = byte_range.end.min(root_end).max(start);

        let mut out = Vec::new();
        let mut collect_ancestors = |mut cur: Option<tree_sitter::Node<'_>>| {
            while let Some(node) = cur {
                if node.is_named() {
                    let ns = node.start_byte();
                    let ne = node.end_byte();
                    if ns <= start && ne >= end && ne > ns {
                        let range = AstRange {
                            start_byte: u32::try_from(ns).unwrap_or(u32::MAX),
                            end_byte: u32::try_from(ne).unwrap_or(u32::MAX),
                        };
                        if !out.contains(&range) {
                            out.push(range);
                        }
                    }
                }
                cur = node.parent();
            }
        };

        collect_ancestors(root.named_descendant_for_byte_range(start, end));
        if start == end {
            if start > 0 {
                collect_ancestors(root.named_descendant_for_byte_range(start - 1, start));
            }
            if start < root_end {
                collect_ancestors(root.named_descendant_for_byte_range(start, start + 1));
            }
        }
        Some(out)
    }

    /// Highlights a byte range directly against the cached CST for `bid` using a
    /// viewport-scoped `QueryCursor::set_byte_range`, returning `(start_line, normalized_lines)`.
    pub fn highlight_cached_byte_range(
        &self,
        bid: BufferId,
        lang: LanguageId,
        version: u64,
        rope: &Rope,
        byte_range: Range<usize>,
    ) -> Option<(usize, Vec<Arc<Vec<HighlightSpan>>>)> {
        let entry = self.trees.get(&bid)?;
        if entry.lang != lang || entry.version != version {
            return None;
        }
        let total = rope.len_bytes();
        let start_b = byte_range.start.min(total);
        let end_b = byte_range.end.min(total).max(start_b);
        let start_line = rope.byte_to_line(start_b);
        let end_line = if end_b > start_b {
            rope.byte_to_line(end_b.saturating_sub(1))
        } else {
            start_line
        };
        let line_count = end_line.saturating_sub(start_line) + 1;
        let mut lines = vec![Vec::new(); line_count];
        highlight_byte_range_into(
            lang,
            rope,
            &entry.tree,
            start_b..end_b,
            start_line,
            &mut lines,
        );
        Some((start_line, wrap_lines_arc(lines)))
    }
}

fn update_region_markers_for_ranges(
    rope: &Rope,
    edited_ranges: &[(usize, usize)],
    markers: &mut Vec<(usize, RegionMarkerKind)>,
) {
    if edited_ranges.is_empty() {
        return;
    }
    let rope_lines = rope.len_lines();
    let mut added = false;
    let mut scratch = String::new();
    for &(s_line, e_line) in edited_ranges {
        markers.retain(|(l, _)| *l < s_line || *l > e_line);
        let clamped_end = e_line.min(rope_lines.saturating_sub(1));
        if s_line > clamped_end || rope_lines == 0 {
            continue;
        }
        for line_idx in s_line..=clamped_end {
            if let Some(kind) = parse_region_marker_rope_line(rope.line(line_idx), &mut scratch) {
                markers.push((line_idx, kind));
                added = true;
            }
        }
    }
    if added {
        markers.sort_by_key(|(line_idx, _)| *line_idx);
    }
}

fn highlight_byte_range_into(
    lang: LanguageId,
    rope: &Rope,
    tree: &Tree,
    byte_range: Range<usize>,
    start_line: usize,
    lines_out: &mut [Vec<HighlightSpan>],
) {
    for spans in lines_out.iter_mut() {
        spans.clear();
    }
    super::queries::highlight_tree_rope(lang, rope, tree, Some(byte_range), |s, e, kind| {
        super::spans::push_multiline_span_rope_offset(rope, s, e, kind, start_line, lines_out);
    });
    for spans in lines_out.iter_mut() {
        super::spans::normalize_line_spans(spans);
    }
}

fn merge_line_ranges(mut ranges: Vec<(usize, usize)>, line_count: usize) -> Vec<(usize, usize)> {
    if ranges.is_empty() || line_count == 0 {
        return Vec::new();
    }
    let max_line = line_count - 1;
    for (s, e) in &mut ranges {
        *s = (*s).min(max_line);
        *e = (*e).min(max_line).max(*s);
    }
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (s, e) in ranges {
        if let Some(last) = merged.last_mut() {
            if s <= last.1.saturating_add(1) {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}
