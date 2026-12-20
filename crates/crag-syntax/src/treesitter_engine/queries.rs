//! Tree-sitter `.scm` highlight query loading, lazy compilation cache, zero-copy
//! `TextProvider` over `&Rope`, and capture-to-`TokenKind` mapping.

use super::tree_sitter_language;
use crag_core::ropey::Rope;
use crag_lang::{LanguageId, TokenKind};
use parking_lot::RwLock;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};
use tree_sitter::{Node, Query, QueryCursor, StreamingIterator as _, TextProvider, Tree};

const RUST_QUERY: &str = include_str!("../../queries/rust.scm");
const C_QUERY: &str = include_str!("../../queries/c.scm");
const JS_QUERY: &str = include_str!("../../queries/javascript.scm");
const ZIG_QUERY: &str = include_str!("../../queries/zig.scm");
const KOTLIN_QUERY: &str = include_str!("../../queries/kotlin.scm");
const HCL_QUERY: &str = include_str!("../../queries/hcl.scm");

pub(super) struct CompiledHighlightQuery {
    pub(super) query: Query,
    pub(super) capture_kinds: Vec<Option<TokenKind>>,
}

static QUERY_CACHE: OnceLock<RwLock<HashMap<LanguageId, Option<Arc<CompiledHighlightQuery>>>>> =
    OnceLock::new();

thread_local! {
    static TS_QUERY_CURSOR: RefCell<QueryCursor> = RefCell::new(QueryCursor::new());
}

pub(super) fn highlight_query_source(lang: LanguageId) -> Option<Cow<'static, str>> {
    let src: Cow<'static, str> = match lang {
        LanguageId::Rust => Cow::Borrowed(RUST_QUERY),
        LanguageId::C => Cow::Borrowed(C_QUERY),
        LanguageId::Cpp => Cow::Owned(format!(
            "{C_QUERY}\n{}\n(null \"nullptr\" @boolean)\n",
            tree_sitter_cpp::HIGHLIGHT_QUERY
        )),
        LanguageId::CSharp => Cow::Owned(format!(
            "{}\n((identifier) @constant\n (#match? @constant \"^[A-Z][A-Z0-9_]+$\"))\n",
            tree_sitter_c_sharp::HIGHLIGHTS_QUERY
        )),
        LanguageId::Go => Cow::Owned(format!(
            "{}\n((identifier) @constant\n (#match? @constant \"^[A-Z][A-Z0-9_]+$\"))\n",
            tree_sitter_go::HIGHLIGHTS_QUERY
        )),
        LanguageId::Java => Cow::Borrowed(tree_sitter_java::HIGHLIGHTS_QUERY),
        LanguageId::Kotlin => Cow::Borrowed(KOTLIN_QUERY),
        LanguageId::Swift => Cow::Owned(format!(
            "{}\n((simple_identifier) @constant\n (#match? @constant \"^[A-Z][A-Z0-9_]+$\"))\n",
            tree_sitter_swift::HIGHLIGHTS_QUERY
        )),
        LanguageId::Scala => Cow::Owned(format!(
            "{}\n((identifier) @constant\n (#match? @constant \"^[A-Z][A-Z0-9_]+$\"))\n",
            tree_sitter_scala::HIGHLIGHTS_QUERY
        )),
        LanguageId::Dart => Cow::Owned(format!(
            "{}\n(class_definition name: (identifier) @constructor)\n(mixin_declaration (identifier) @constructor)\n(documentation_comment) @comment.documentation\n((identifier) @constant\n (#match? @constant \"^[A-Z][A-Z0-9_]+$\"))\n",
            tree_sitter_dart_orchard::HIGHLIGHTS_QUERY
        )),
        LanguageId::Python => Cow::Owned(format!(
            "{}\n(decorator) @decorator\n(decorator (identifier) @decorator)\n(decorator (attribute attribute: (identifier) @decorator))\n(decorator (call function: (identifier) @decorator))\n(decorator (call function: (attribute attribute: (identifier) @decorator)))\n((identifier) @constant\n (#match? @constant \"^[A-Z][A-Z0-9_]+$\"))\n((expression_statement (string) @comment.documentation)\n (#match? @comment.documentation \"^(\\\"\\\"\\\"|''')\"))\n",
            tree_sitter_python::HIGHLIGHTS_QUERY
        )),
        LanguageId::Ruby => Cow::Owned(
            tree_sitter_ruby::HIGHLIGHTS_QUERY
                .replace("((identifier) @function.method\n (#is-not? local))", "")
                .replace("((identifier) @function.method\r\n (#is-not? local))", ""),
        ),
        LanguageId::JavaScript => Cow::Borrowed(JS_QUERY),
        LanguageId::TypeScript => Cow::Owned(format!(
            "{JS_QUERY}\n{}",
            tree_sitter_typescript::HIGHLIGHTS_QUERY
        )),
        LanguageId::Tsx => Cow::Owned(format!(
            "{JS_QUERY}\n{}\n{}",
            tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
            tree_sitter_typescript::HIGHLIGHTS_QUERY
        )),
        LanguageId::Php => Cow::Owned(format!(
            "{}\n(escape_sequence) @string.escape\n",
            tree_sitter_php::HIGHLIGHTS_QUERY
        )),
        LanguageId::Lua => Cow::Borrowed(tree_sitter_lua::HIGHLIGHTS_QUERY),
        LanguageId::Zig => Cow::Borrowed(ZIG_QUERY),
        LanguageId::Elixir => Cow::Borrowed(tree_sitter_elixir::HIGHLIGHTS_QUERY),
        LanguageId::R => Cow::Owned(format!(
            "{}\n((call function: (identifier) @keyword)\n (#any-of? @keyword \"library\" \"require\" \"source\"))\n",
            tree_sitter_r::HIGHLIGHTS_QUERY
        )),
        LanguageId::Hcl => Cow::Borrowed(HCL_QUERY),
        LanguageId::Html => Cow::Borrowed(tree_sitter_html::HIGHLIGHTS_QUERY),
        LanguageId::Css => Cow::Borrowed(tree_sitter_css::HIGHLIGHTS_QUERY),
        LanguageId::Json => Cow::Borrowed(tree_sitter_json::HIGHLIGHTS_QUERY),
        LanguageId::Bash => Cow::Owned(format!(
            "{}\n[\"declare\" \"local\" \"readonly\" \"typeset\"] @keyword\n((command_name (word) @keyword)\n (#any-of? @keyword \"return\" \"exit\"))\n((command_name (word) @boolean)\n (#any-of? @boolean \"true\" \"false\"))\n",
            tree_sitter_bash::HIGHLIGHT_QUERY
        )),
        _ => return None,
    };
    Some(src)
}

pub(super) fn capture_name_to_token_kind(lang: LanguageId, name: &str) -> Option<TokenKind> {
    if name.starts_with('_')
        || matches!(name, "embedded" | "spell" | "none" | "character.special")
        || name.ends_with(".__attribute__")
    {
        return None;
    }

    match name {
        "comment.unused" => Some(TokenKind::Variable),
        "comment.documentation" | "comment.doc" => Some(TokenKind::DocComment),
        n if n.starts_with("comment.doc") => Some(TokenKind::DocComment),
        "comment" => Some(TokenKind::Comment),
        n if n.starts_with("comment.") => Some(TokenKind::Comment),
        "escape" | "string.escape" => Some(TokenKind::StringEscape),
        "string.special.key" => Some(TokenKind::JsonKey),
        "string.special.symbol" => Some(TokenKind::Constant),
        "string" | "character" => Some(TokenKind::String),
        n if n.starts_with("string.") => Some(TokenKind::String),
        "number" | "float" => Some(TokenKind::Number),
        n if n.starts_with("number.") => Some(TokenKind::Number),
        "boolean" | "constant.builtin" | "constant.null" => Some(TokenKind::Boolean),
        "keyword.directive" | "decorator" | "preproc" => Some(TokenKind::Annotation),
        "keyword.control"
        | "keyword.return"
        | "keyword.conditional"
        | "keyword.repeat"
        | "keyword.exception"
        | "keyword.coroutine"
        | "conditional"
        | "repeat"
        | "exception" => Some(TokenKind::ControlKeyword),
        n if n.starts_with("keyword.control.") || n.starts_with("keyword.conditional.") => {
            Some(TokenKind::ControlKeyword)
        }
        "keyword" | "include" | "storageclass" | "type.qualifier" => Some(TokenKind::Keyword),
        n if n.starts_with("keyword.") => Some(TokenKind::Keyword),
        "constructor" => Some(TokenKind::Class),
        "type" | "module" | "namespace" => Some(TokenKind::Type),
        n if n.starts_with("type.") => Some(TokenKind::Type),
        "function.macro" | "constant.macro" | "function.special" => Some(TokenKind::Macro),
        "function.method" | "method" | "method.call" => Some(TokenKind::Method),
        n if n.starts_with("function.method.") => Some(TokenKind::Method),
        "function.call" => Some(TokenKind::FunctionCall),
        "function" | "function.builtin" => Some(TokenKind::FunctionDecl),
        n if n.starts_with("function.") => Some(TokenKind::FunctionDecl),
        "attribute" => {
            if matches!(
                lang,
                LanguageId::Html
                    | LanguageId::Css
                    | LanguageId::JavaScript
                    | LanguageId::TypeScript
                    | LanguageId::Tsx
            ) {
                Some(TokenKind::Attribute)
            } else {
                Some(TokenKind::Annotation)
            }
        }
        "tag" => Some(TokenKind::Tag),
        n if n.starts_with("tag.") => Some(TokenKind::Tag),
        "property" | "field" | "variable.member" => Some(TokenKind::Field),
        n if n.starts_with("property.") => Some(TokenKind::Field),
        "constant" | "identifier.constant" | "label" => Some(TokenKind::Constant),
        n if n.starts_with("constant.") => Some(TokenKind::Constant),
        "parameter" | "variable.parameter" | "identifier.parameter" => Some(TokenKind::Parameter),
        "variable" => Some(TokenKind::Variable),
        n if n.starts_with("variable.") => Some(TokenKind::Variable),
        "operator" => Some(TokenKind::Operator),
        "punctuation" | "delimiter" => Some(TokenKind::Punctuation),
        n if n.starts_with("punctuation.") => Some(TokenKind::Punctuation),
        "error" => Some(TokenKind::Error),
        _ => None,
    }
}

fn compile_highlight_query(lang: LanguageId) -> Result<CompiledHighlightQuery, String> {
    let ts_lang = tree_sitter_language(lang)
        .ok_or_else(|| format!("no tree-sitter language registered for {lang:?}"))?;
    let src = highlight_query_source(lang)
        .ok_or_else(|| format!("no highlight query source registered for {lang:?}"))?;
    let query = Query::new(&ts_lang, &src)
        .map_err(|err| format!("failed to compile highlight query for {lang:?}: {err}"))?;
    let capture_kinds = query
        .capture_names()
        .iter()
        .map(|name| capture_name_to_token_kind(lang, name))
        .collect();
    Ok(CompiledHighlightQuery {
        query,
        capture_kinds,
    })
}

fn get_compiled_query(lang: LanguageId) -> Option<Arc<CompiledHighlightQuery>> {
    let cache = QUERY_CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    if let Some(hit) = cache.read().get(&lang) {
        return hit.clone();
    }
    let compiled = compile_highlight_query(lang).ok().map(Arc::new);
    let mut guard = cache.write();
    guard
        .entry(lang)
        .or_insert_with(|| compiled.clone())
        .clone()
}

#[cfg(test)]
pub(super) fn compile_highlight_query_strict(
    lang: LanguageId,
) -> Result<CompiledHighlightQuery, String> {
    compile_highlight_query(lang)
}

struct RopeTextProvider<'a>(&'a Rope);

struct RopeByteChunks<'a> {
    rope: &'a Rope,
    byte_idx: usize,
    end_byte: usize,
}

impl<'a> Iterator for RopeByteChunks<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        if self.byte_idx >= self.end_byte {
            return None;
        }
        let (chunk, chunk_byte_idx, _, _) = self.rope.chunk_at_byte(self.byte_idx);
        let start_in_chunk = self.byte_idx.saturating_sub(chunk_byte_idx);
        let available = chunk.len().saturating_sub(start_in_chunk);
        if available == 0 {
            return None;
        }
        let take = available.min(self.end_byte - self.byte_idx);
        let bytes = &chunk.as_bytes()[start_in_chunk..start_in_chunk + take];
        self.byte_idx += take;
        Some(bytes)
    }
}

impl<'a> TextProvider<&'a [u8]> for RopeTextProvider<'a> {
    type I = RopeByteChunks<'a>;

    fn text(&mut self, node: Node) -> Self::I {
        let total = self.0.len_bytes();
        let byte_idx = node.start_byte().min(total);
        let end_byte = node.end_byte().min(total).max(byte_idx);
        RopeByteChunks {
            rope: self.0,
            byte_idx,
            end_byte,
        }
    }
}

fn str_is_doc_comment(text: &str, start_byte: usize, end_byte: usize) -> bool {
    text.as_bytes()
        .get(start_byte..end_byte.min(text.len()))
        .is_some_and(|b| b.starts_with(b"///") || b.starts_with(b"//!") || b.starts_with(b"/**"))
}

fn rope_is_doc_comment(rope: &Rope, start_byte: usize, end_byte: usize) -> bool {
    let total = rope.len_bytes();
    let end = end_byte.min(total);
    if start_byte >= end || end - start_byte < 3 {
        return false;
    }
    let mut buf = [0u8; 3];
    let mut filled = 0;
    let mut pos = start_byte;
    while filled < 3 && pos < end {
        let (chunk, chunk_byte_idx, _, _) = rope.chunk_at_byte(pos);
        let off = pos - chunk_byte_idx;
        let avail = &chunk.as_bytes()[off..];
        if avail.is_empty() {
            break;
        }
        let take = (3 - filled).min(avail.len());
        buf[filled..filled + take].copy_from_slice(&avail[..take]);
        filled += take;
        pos += take;
    }
    filled == 3 && (buf == *b"///" || buf == *b"//!" || buf == *b"/**")
}

fn run_highlight_query<T, I, D, P>(
    lang: LanguageId,
    tree: &Tree,
    text_provider: T,
    byte_range: Option<Range<usize>>,
    mut is_doc_prefix: D,
    mut push_span: P,
) where
    T: TextProvider<I>,
    I: AsRef<[u8]>,
    D: FnMut(usize, usize) -> bool,
    P: FnMut(usize, usize, TokenKind),
{
    let Some(compiled) = get_compiled_query(lang) else {
        return;
    };
    let root = tree.root_node();
    let range = byte_range.unwrap_or(0..(u32::MAX as usize));
    TS_QUERY_CURSOR.with(|cell| {
        let mut cursor = cell.borrow_mut();
        cursor.set_byte_range(range);
        let mut captures = cursor.captures(&compiled.query, root, text_provider);
        while let Some((mat, cap_idx)) = captures.next() {
            let Some(capture) = mat.captures().get(*cap_idx) else {
                continue;
            };
            let Some(mut kind) = compiled
                .capture_kinds
                .get(capture.index as usize)
                .copied()
                .flatten()
            else {
                continue;
            };
            if kind == TokenKind::Normal {
                continue;
            }
            let start_byte = capture.node.start_byte();
            let end_byte = capture.node.end_byte();
            if end_byte <= start_byte {
                continue;
            }
            if kind == TokenKind::Comment && is_doc_prefix(start_byte, end_byte) {
                kind = TokenKind::DocComment;
            }
            push_span(start_byte, end_byte, kind);
        }
    });
}

pub(super) fn highlight_tree_str<P>(
    lang: LanguageId,
    text: &str,
    tree: &Tree,
    byte_range: Option<Range<usize>>,
    push_span: P,
) where
    P: FnMut(usize, usize, TokenKind),
{
    run_highlight_query(
        lang,
        tree,
        text.as_bytes(),
        byte_range,
        |s, e| str_is_doc_comment(text, s, e),
        push_span,
    );
}

pub(super) fn highlight_tree_rope<P>(
    lang: LanguageId,
    rope: &Rope,
    tree: &Tree,
    byte_range: Option<Range<usize>>,
    push_span: P,
) where
    P: FnMut(usize, usize, TokenKind),
{
    run_highlight_query(
        lang,
        tree,
        RopeTextProvider(rope),
        byte_range,
        |s, e| rope_is_doc_comment(rope, s, e),
        push_span,
    );
}
