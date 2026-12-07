//! Tree-sitter JSON CST navigation utilities (`JSONPath` at caret and container folding),
//! reusing the thread-local pooled `TS_PARSER`.

use super::lossless::write_json_escaped_str;
use crate::treesitter_engine::parse_with_pooled_parser;
use crag_lang::LanguageId;
use std::fmt::Write as _;

fn parse_valid_json_tree(text: &str) -> Option<tree_sitter::Tree> {
    if text.trim().is_empty() {
        return None;
    }
    let tree = parse_with_pooled_parser(LanguageId::Json, text)?;
    let value_count = {
        let root = tree.root_node();
        if root.has_error() {
            return None;
        }
        let mut cursor = root.walk();
        root.named_children(&mut cursor)
            .filter(|ch| !ch.is_extra() && ch.kind() != "comment")
            .count()
    };
    if value_count != 1 {
        return None;
    }
    Some(tree)
}

fn is_simple_json_path_ident(s: &str) -> bool {
    let mut bytes = s.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn leaf_node_for_json_offset(
    root: tree_sitter::Node<'_>,
    byte_offset: usize,
    len: usize,
) -> Option<tree_sitter::Node<'_>> {
    let offset = byte_offset.min(len);
    let mut node = root.descendant_for_byte_range(offset, offset)?;
    if node.kind() == "document" && offset > 0 {
        if let Some(prev) = root.descendant_for_byte_range(offset - 1, offset - 1) {
            node = prev;
        }
    }
    Some(node)
}

/// Computes the standard `JSONPath` expression (e.g. `$.users[0].role` or `$.users[0]["first-name"]`)
/// at `byte_offset` inside a valid JSON document. Returns `None` if `text` is not valid JSON.
pub fn json_path_at_byte(text: &str, byte_offset: usize) -> Option<String> {
    enum PathSeg {
        Key(String),
        Index(usize),
    }

    let tree = parse_valid_json_tree(text)?;
    let root = tree.root_node();
    let node = leaf_node_for_json_offset(root, byte_offset, text.len())?;

    let mut segments = Vec::new();
    let mut cur = Some(node);
    while let Some(n) = cur {
        if n.kind() == "pair" {
            if let Some(key_node) = n.child_by_field_name("key") {
                let raw = &text[key_node.byte_range()];
                let key = serde_json::from_str::<String>(raw)
                    .unwrap_or_else(|_| raw.trim_matches('"').to_string());
                segments.push(PathSeg::Key(key));
            }
        }
        if let Some(parent) = n.parent() {
            if parent.kind() == "array" && n.is_named() && !n.is_extra() && n.kind() != "comment" {
                let mut cursor = parent.walk();
                let mut idx = 0usize;
                for child in parent.named_children(&mut cursor) {
                    if child.is_extra() || child.kind() == "comment" {
                        continue;
                    }
                    if child.id() == n.id() {
                        segments.push(PathSeg::Index(idx));
                        break;
                    }
                    idx += 1;
                }
            }
        }
        cur = n.parent();
    }

    segments.reverse();
    let mut out = String::from("$");
    for seg in segments {
        match seg {
            PathSeg::Index(idx) => {
                let _ = write!(out, "[{idx}]");
            }
            PathSeg::Key(k) => {
                if is_simple_json_path_ident(&k) {
                    let _ = write!(out, ".{k}");
                } else {
                    out.push('[');
                    write_json_escaped_str(&mut out, &k);
                    out.push(']');
                }
            }
        }
    }
    Some(out)
}

/// Returns the 0-based `(start_line, end_line)` range of the innermost multi-line JSON `object`
/// or `array` enclosing `byte_offset`. When the caret is on a `"key": { ... }` or `"key": [ ... ]`
/// pair, prefers that pair's multi-line container value before climbing to outer containers.
pub fn json_fold_range_at_byte(text: &str, byte_offset: usize) -> Option<(usize, usize)> {
    let tree = parse_valid_json_tree(text)?;
    let root = tree.root_node();
    let node = leaf_node_for_json_offset(root, byte_offset, text.len())?;

    let mut cur = Some(node);
    while let Some(n) = cur {
        if n.kind() == "pair" {
            if let Some(val) = n.child_by_field_name("value") {
                if matches!(val.kind(), "object" | "array")
                    && val.end_position().row > val.start_position().row
                {
                    return Some((val.start_position().row, val.end_position().row));
                }
            }
        }
        if matches!(n.kind(), "object" | "array") && n.end_position().row > n.start_position().row {
            return Some((n.start_position().row, n.end_position().row));
        }
        cur = n.parent();
    }
    None
}
