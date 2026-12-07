//! Lossless RFC 8259 JSON parser and formatter preserving duplicate object keys,
//! original key order, and arbitrary-precision number tokens without intermediate
//! `serde_json::to_string` allocations.

use crag_core::IndentStyle;
use std::borrow::Cow;
use std::fmt::Write as _;

const MAX_JSON_NESTING_DEPTH: usize = 512;

/// Lossless JSON value tree preserving duplicate object members and verbatim number tokens.
enum JsonNode<'a> {
    Null,
    Bool(bool),
    Number(&'a str),
    String(Cow<'a, str>),
    Array(Vec<JsonNode<'a>>),
    Object(Vec<(Cow<'a, str>, JsonNode<'a>)>),
}

struct JsonParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_root(&mut self) -> Option<JsonNode<'a>> {
        self.skip_ws();
        let node = self.parse_value(0)?;
        self.skip_ws();
        if self.pos == self.bytes.len() {
            Some(node)
        } else {
            None
        }
    }

    fn parse_value(&mut self, depth: usize) -> Option<JsonNode<'a>> {
        if depth > MAX_JSON_NESTING_DEPTH {
            return None;
        }
        self.skip_ws();
        match self.peek()? {
            b'{' => self.parse_object(depth + 1),
            b'[' => self.parse_array(depth + 1),
            b'"' => self.parse_string().map(JsonNode::String),
            b't' => self.parse_literal(b"true", JsonNode::Bool(true)),
            b'f' => self.parse_literal(b"false", JsonNode::Bool(false)),
            b'n' => self.parse_literal(b"null", JsonNode::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => None,
        }
    }

    fn parse_literal(&mut self, expected: &[u8], node: JsonNode<'a>) -> Option<JsonNode<'a>> {
        if self.bytes.get(self.pos..self.pos + expected.len()) == Some(expected) {
            self.pos += expected.len();
            Some(node)
        } else {
            None
        }
    }

    fn parse_string(&mut self) -> Option<Cow<'a, str>> {
        if self.peek() != Some(b'"') {
            return None;
        }
        let start = self.pos;
        self.pos += 1;
        let mut has_escape = false;
        while let Some(b) = self.peek() {
            if b == b'\\' {
                has_escape = true;
                self.pos += 1;
                self.peek()?;
                self.pos += 1;
            } else if b == b'"' {
                let content_end = self.pos;
                self.pos += 1;
                if !has_escape {
                    return self.src.get(start + 1..content_end).map(Cow::Borrowed);
                }
                let raw = self.src.get(start..self.pos)?;
                return serde_json::from_str::<String>(raw).ok().map(Cow::Owned);
            } else if b < 0x20 {
                // RFC 8259 forbids unescaped control characters U+0000..=U+001F
                return None;
            } else {
                self.pos += 1;
            }
        }
        None
    }

    fn parse_number(&mut self) -> Option<JsonNode<'a>> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek()? {
            b'0' => {
                self.pos += 1;
                if self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    return None;
                }
            }
            b'1'..=b'9' => {
                self.pos += 1;
                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => return None,
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return None;
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return None;
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        Some(JsonNode::Number(self.src.get(start..self.pos)?))
    }

    fn parse_array(&mut self, depth: usize) -> Option<JsonNode<'a>> {
        self.pos += 1; // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Some(JsonNode::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek()? {
                b',' => {
                    self.pos += 1;
                    self.skip_ws();
                }
                b']' => {
                    self.pos += 1;
                    return Some(JsonNode::Array(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Option<JsonNode<'a>> {
        self.pos += 1; // '{'
        self.skip_ws();
        let mut entries = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Some(JsonNode::Object(entries));
        }
        loop {
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return None;
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            entries.push((key, val));
            self.skip_ws();
            match self.peek()? {
                b',' => {
                    self.pos += 1;
                    self.skip_ws();
                }
                b'}' => {
                    self.pos += 1;
                    return Some(JsonNode::Object(entries));
                }
                _ => return None,
            }
        }
    }
}

/// Writes `s` as a quoted, RFC 8259 JSON-escaped string directly into `out` without
/// allocating a temporary `String`.
pub(super) fn write_json_escaped_str(out: &mut String, s: &str) {
    out.push('"');
    let bytes = s.as_bytes();
    let mut chunk_start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        let esc = match b {
            b'"' => Some("\\\""),
            b'\\' => Some("\\\\"),
            0x08 => Some("\\b"),
            0x0C => Some("\\f"),
            b'\n' => Some("\\n"),
            b'\r' => Some("\\r"),
            b'\t' => Some("\\t"),
            0x00..=0x1F => None,
            _ => continue,
        };
        if i > chunk_start {
            out.push_str(&s[chunk_start..i]);
        }
        if let Some(seq) = esc {
            out.push_str(seq);
        } else {
            let _ = write!(out, "\\u{b:04x}");
        }
        chunk_start = i + 1;
    }
    if chunk_start < s.len() {
        out.push_str(&s[chunk_start..]);
    }
    out.push('"');
}

fn push_indent(out: &mut String, unit: &str, depth: usize) {
    for _ in 0..depth {
        out.push_str(unit);
    }
}

fn write_json_node(node: &JsonNode<'_>, out: &mut String, indent: Option<&str>, depth: usize) {
    match node {
        JsonNode::Null => out.push_str("null"),
        JsonNode::Bool(true) => out.push_str("true"),
        JsonNode::Bool(false) => out.push_str("false"),
        JsonNode::Number(raw) => out.push_str(raw),
        JsonNode::String(s) => write_json_escaped_str(out, s),
        JsonNode::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
            } else if let Some(unit) = indent {
                out.push_str("[\n");
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        out.push_str(",\n");
                    }
                    push_indent(out, unit, depth + 1);
                    write_json_node(item, out, indent, depth + 1);
                }
                out.push('\n');
                push_indent(out, unit, depth);
                out.push(']');
            } else {
                out.push('[');
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        out.push(',');
                    }
                    write_json_node(item, out, None, depth + 1);
                }
                out.push(']');
            }
        }
        JsonNode::Object(entries) => {
            if entries.is_empty() {
                out.push_str("{}");
            } else if let Some(unit) = indent {
                out.push_str("{\n");
                for (idx, (k, v)) in entries.iter().enumerate() {
                    if idx > 0 {
                        out.push_str(",\n");
                    }
                    push_indent(out, unit, depth + 1);
                    write_json_escaped_str(out, k);
                    out.push_str(": ");
                    write_json_node(v, out, indent, depth + 1);
                }
                out.push('\n');
                push_indent(out, unit, depth);
                out.push('}');
            } else {
                out.push('{');
                for (idx, (k, v)) in entries.iter().enumerate() {
                    if idx > 0 {
                        out.push(',');
                    }
                    write_json_escaped_str(out, k);
                    out.push(':');
                    write_json_node(v, out, None, depth + 1);
                }
                out.push('}');
            }
        }
    }
}

fn sort_json_node_recursive(node: JsonNode<'_>) -> JsonNode<'_> {
    match node {
        JsonNode::Object(entries) => {
            let mut sorted: Vec<(Cow<'_, str>, JsonNode<'_>)> = entries
                .into_iter()
                .map(|(k, v)| (k, sort_json_node_recursive(v)))
                .collect();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            JsonNode::Object(sorted)
        }
        JsonNode::Array(items) => {
            JsonNode::Array(items.into_iter().map(sort_json_node_recursive).collect())
        }
        other => other,
    }
}

/// Pretty-prints valid JSON while preserving original object key order and duplicate members.
/// Returns `None` if `text` is not valid JSON.
pub fn format_json(text: &str, indent: IndentStyle) -> Option<String> {
    let root = JsonParser::new(text).parse_root()?;
    let unit = indent.unit_str();
    let mut out = String::with_capacity(text.len() + 64);
    write_json_node(&root, &mut out, Some(&unit), 0);
    Some(out)
}

/// Minifies valid JSON into compact single-line form while preserving original key order and duplicates.
/// Returns `None` if `text` is not valid JSON.
pub fn minify_json(text: &str) -> Option<String> {
    let root = JsonParser::new(text).parse_root()?;
    let mut out = String::with_capacity(text.len());
    write_json_node(&root, &mut out, None, 0);
    Some(out)
}

/// Recursively sorts all JSON object keys alphabetically (stably preserving duplicate members)
/// and pretty-prints with `indent`.
pub fn sort_json_keys_pretty(text: &str, indent: IndentStyle) -> Option<String> {
    let root = JsonParser::new(text).parse_root()?;
    let sorted = sort_json_node_recursive(root);
    let unit = indent.unit_str();
    let mut out = String::with_capacity(text.len() + 64);
    write_json_node(&sorted, &mut out, Some(&unit), 0);
    Some(out)
}
