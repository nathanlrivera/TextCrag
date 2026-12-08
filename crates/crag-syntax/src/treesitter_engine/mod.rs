//! Incremental Tree-sitter engine covering all 25 compiled-in programming, scripting,
//! markup, and infrastructure grammars:
//! Rust, C#, C, C++, Go, Java, Kotlin, Swift, Scala, Dart, Python, Ruby, JS, TS, TSX,
//! PHP, Lua, Zig, Elixir, R, HCL/Terraform, HTML, CSS, JSON, and Bash.

mod cache;
mod queries;
mod spans;
mod walk;

pub(crate) use cache::parse_with_pooled_parser;
pub use cache::{IncrementalTreeCache, RopeAnalyzeParams};
pub(crate) use spans::{compute_line_starts, normalize_line_spans};

use crag_lang::{LanguageId, SyntaxSnapshot};
use tree_sitter::Language;
use walk::extract_snapshot_from_str;

pub(crate) fn tree_sitter_language(lang: LanguageId) -> Option<Language> {
    let lf = match lang {
        LanguageId::Rust => tree_sitter_rust::LANGUAGE,
        LanguageId::CSharp => tree_sitter_c_sharp::LANGUAGE,
        LanguageId::C => tree_sitter_c::LANGUAGE,
        LanguageId::Cpp => tree_sitter_cpp::LANGUAGE,
        LanguageId::Go => tree_sitter_go::LANGUAGE,
        LanguageId::Java => tree_sitter_java::LANGUAGE,
        LanguageId::Kotlin => tree_sitter_kotlin_ng::LANGUAGE,
        LanguageId::Swift => tree_sitter_swift::LANGUAGE,
        LanguageId::Scala => tree_sitter_scala::LANGUAGE,
        LanguageId::Dart => tree_sitter_dart_orchard::LANGUAGE,
        LanguageId::Python => tree_sitter_python::LANGUAGE,
        LanguageId::Ruby => tree_sitter_ruby::LANGUAGE,
        LanguageId::JavaScript => tree_sitter_javascript::LANGUAGE,
        LanguageId::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
        LanguageId::Tsx => tree_sitter_typescript::LANGUAGE_TSX,
        LanguageId::Php => tree_sitter_php::LANGUAGE_PHP,
        LanguageId::Lua => tree_sitter_lua::LANGUAGE,
        LanguageId::Zig => tree_sitter_zig::LANGUAGE,
        LanguageId::Elixir => tree_sitter_elixir::LANGUAGE,
        LanguageId::R => tree_sitter_r::LANGUAGE,
        LanguageId::Hcl => tree_sitter_hcl::LANGUAGE,
        LanguageId::Html => tree_sitter_html::LANGUAGE,
        LanguageId::Css => tree_sitter_css::LANGUAGE,
        LanguageId::Json => tree_sitter_json::LANGUAGE,
        LanguageId::Bash => tree_sitter_bash::LANGUAGE,
        _ => return None,
    };
    Some(Language::new(lf))
}

pub(crate) fn analyze_with_tree_sitter(
    lang: LanguageId,
    text: &str,
    buffer_version: u64,
) -> Option<SyntaxSnapshot> {
    let tree = parse_with_pooled_parser(lang, text)?;
    Some(extract_snapshot_from_str(lang, text, &tree, buffer_version))
}

#[cfg(test)]
mod tests;
