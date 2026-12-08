use super::spans::push_multiline_span;
use super::*;
use crag_core::ropey::Rope;
use crag_core::BufferId;
use crag_lang::{FoldKind, TokenKind};

fn has_token(snap: &SyntaxSnapshot, kind: TokenKind) -> bool {
    snap.lines.iter().any(|l| l.iter().any(|s| s.kind == kind))
}

#[test]
fn tree_sitter_language_covers_25_and_rejects_custom() {
    let ts_langs = [
        LanguageId::Rust,
        LanguageId::CSharp,
        LanguageId::C,
        LanguageId::Cpp,
        LanguageId::Go,
        LanguageId::Java,
        LanguageId::Kotlin,
        LanguageId::Swift,
        LanguageId::Scala,
        LanguageId::Dart,
        LanguageId::Python,
        LanguageId::Ruby,
        LanguageId::JavaScript,
        LanguageId::TypeScript,
        LanguageId::Tsx,
        LanguageId::Php,
        LanguageId::Lua,
        LanguageId::Zig,
        LanguageId::Elixir,
        LanguageId::R,
        LanguageId::Hcl,
        LanguageId::Html,
        LanguageId::Css,
        LanguageId::Json,
        LanguageId::Bash,
    ];
    for lang in ts_langs {
        assert!(
            tree_sitter_language(lang).is_some(),
            "expected grammar for {lang:?}"
        );
    }
    for custom in [
        LanguageId::Sql,
        LanguageId::Xml,
        LanguageId::Markdown,
        LanguageId::Yaml,
        LanguageId::Toml,
        LanguageId::PlainLog,
    ] {
        assert!(tree_sitter_language(custom).is_none());
        assert!(analyze_with_tree_sitter(custom, "hello", 1).is_none());
    }
}

#[test]
fn folds_cover_comments_imports_blocks_regions_and_dedup() {
    // Block comment fold, multi-line import fold, block fold, same-line dedup, and region fold
    let rust_src = "\
/* multi-line
   block comment */
use std::{
    collections::HashMap,
    io,
};
// region Helpers
fn demo() { let nested = {
    1 + 2
}; }
// endregion
";
    let snap = analyze_with_tree_sitter(LanguageId::Rust, rust_src, 1).unwrap();
    assert!(
        snap.folds
            .iter()
            .any(|f| f.kind == FoldKind::Comment && f.placeholder == "/* ... */"),
        "expected comment fold, got {:?}",
        snap.folds
    );
    assert!(
        snap.folds
            .iter()
            .any(|f| f.kind == FoldKind::Imports && f.placeholder == "..."),
        "expected imports fold, got {:?}",
        snap.folds
    );
    assert!(snap.folds.iter().any(|f| f.kind == FoldKind::Block));
    assert!(snap.folds.iter().any(|f| f.kind == FoldKind::Region));
    // Dedup check: start_lines must be strictly unique
    let start_lines: Vec<usize> = snap.folds.iter().map(|f| f.start_line).collect();
    let mut deduped = start_lines.clone();
    deduped.dedup();
    assert_eq!(start_lines, deduped);

    // Go multi-line import block
    let go_src = "package main\nimport (\n    \"fmt\"\n    \"os\"\n)\nfunc main() {\n    fmt.Println(os.Args)\n}\n";
    let go_snap = analyze_with_tree_sitter(LanguageId::Go, go_src, 1).unwrap();
    assert!(go_snap.folds.iter().any(|f| f.kind == FoldKind::Imports));

    // JS multi-line import statement
    let js_src = "import {\n  alpha,\n  beta,\n} from './mod';\n";
    let js_snap = analyze_with_tree_sitter(LanguageId::JavaScript, js_src, 1).unwrap();
    assert!(js_snap.folds.iter().any(|f| f.kind == FoldKind::Imports));

    // Python multi-line import_from_statement (regression: root `module` must not hijack line 0 fold)
    let py_src = "from os import (\n    path,\n    sep,\n)\ndef work():\n    return 1\n";
    let py_snap = analyze_with_tree_sitter(LanguageId::Python, py_src, 1).unwrap();
    assert!(py_snap
        .folds
        .iter()
        .any(|f| f.start_line == 0 && f.kind == FoldKind::Imports));
    assert!(py_snap
        .folds
        .iter()
        .any(|f| f.start_line == 4 && f.kind == FoldKind::Block));

    // Ruby non-root `module` still folds
    let rb_src = "module Outer\n  def hi\n    1\n  end\nend\n";
    let rb_snap = analyze_with_tree_sitter(LanguageId::Ruby, rb_src, 1).unwrap();
    assert!(rb_snap
        .folds
        .iter()
        .any(|f| f.start_line == 0 && f.end_line == 4));
}

#[test]
fn interpolated_strings_escapes_and_doc_comments() {
    // JS template string with interpolation and without interpolation
    let js = "const a = `hello ${user.name}\\n`;\nconst b = `plain`;\n";
    let js_snap = analyze_with_tree_sitter(LanguageId::JavaScript, js, 1).unwrap();
    assert!(has_token(&js_snap, TokenKind::String));
    assert!(has_token(&js_snap, TokenKind::StringEscape));

    // Ruby string interpolation & plain string
    let rb = "msg = \"hello #{name}\"\nplain = \"world\"\n";
    let rb_snap = analyze_with_tree_sitter(LanguageId::Ruby, rb, 1).unwrap();
    assert!(has_token(&rb_snap, TokenKind::String));

    // PHP encapsed_string with variable interpolation
    let php = "<?php\n$msg = \"hi $name\";\n";
    let php_snap = analyze_with_tree_sitter(LanguageId::Php, php, 1).unwrap();
    assert!(has_token(&php_snap, TokenKind::String));

    // Kotlin line & multi-line interpolated strings
    let kt = "val a = \"hi $name\"\nval b = \"\"\"hi ${name}\"\"\"\n";
    let kt_snap = analyze_with_tree_sitter(LanguageId::Kotlin, kt, 1).unwrap();
    assert!(has_token(&kt_snap, TokenKind::String));

    // C# interpolated_string_expression
    let cs = "class A { string S(string n) => $\"hi {n}\"; }\n";
    let cs_snap = analyze_with_tree_sitter(LanguageId::CSharp, cs, 1).unwrap();
    assert!(has_token(&cs_snap, TokenKind::String));

    // HCL quoted_template with interpolation
    let hcl = "locals {\n  greeting = \"hi ${var.name}\"\n}\n";
    let hcl_snap = analyze_with_tree_sitter(LanguageId::Hcl, hcl, 1).unwrap();
    assert!(has_token(&hcl_snap, TokenKind::String));

    // Rust doc comments (///, //!, /** */), regular comments, escapes, raw string, char
    let rust = "\
//! module doc
/// item doc
/** block doc */
// normal comment
fn f() {
    let s = \"a\\nb\";
    let r = r#\"raw\"#;
    let c = 'x';
}
";
    let rs_snap = analyze_with_tree_sitter(LanguageId::Rust, rust, 1).unwrap();
    assert!(has_token(&rs_snap, TokenKind::DocComment));
    assert!(has_token(&rs_snap, TokenKind::Comment));
    assert!(has_token(&rs_snap, TokenKind::StringEscape));
    assert!(has_token(&rs_snap, TokenKind::String));

    // Python docstrings (""" and ''')
    let py =
        "def f():\n    \"\"\"Triple double.\"\"\"\n    '''Triple single.'''\n    x = \"regular\"\n";
    let py_snap = analyze_with_tree_sitter(LanguageId::Python, py, 1).unwrap();
    assert!(has_token(&py_snap, TokenKind::DocComment));
    assert!(has_token(&py_snap, TokenKind::String));
}

#[test]
fn token_classification_covers_all_special_kinds() {
    // JSON keys, strings, numbers, booleans, null
    let json = "{\n  \"key\": \"val\",\n  \"num\": 42.5,\n  \"ok\": true,\n  \"nil\": null\n}\n";
    let json_snap = analyze_with_tree_sitter(LanguageId::Json, json, 1).unwrap();
    assert!(has_token(&json_snap, TokenKind::JsonKey));
    assert!(has_token(&json_snap, TokenKind::String));
    assert!(has_token(&json_snap, TokenKind::Number));
    assert!(has_token(&json_snap, TokenKind::Boolean));

    // HTML tags, erroneous end tag, attributes, and plain text (returns None)
    let html = "<div class=\"hero\">plain text</span></div>\n";
    let html_snap = analyze_with_tree_sitter(LanguageId::Html, html, 1).unwrap();
    assert!(has_token(&html_snap, TokenKind::Tag));
    assert!(has_token(&html_snap, TokenKind::Attribute));

    // CSS selectors, properties, color_value, plain_value, unit
    let css = "div#main.card:hover {\n  color: #CC7832;\n  display: flex;\n  width: 12px;\n}\n";
    let css_snap = analyze_with_tree_sitter(LanguageId::Css, css, 1).unwrap();
    assert!(has_token(&css_snap, TokenKind::Tag));
    assert!(has_token(&css_snap, TokenKind::Attribute));
    assert!(has_token(&css_snap, TokenKind::Number));

    // TSX JSX elements, attributes (`property_identifier` -> `Field`)
    let tsx = "export const Box = () => <div style={{ color: \"#112233\" }}>Hi</div>;\n";
    let tsx_snap = analyze_with_tree_sitter(LanguageId::Tsx, tsx, 1).unwrap();
    assert!(has_token(&tsx_snap, TokenKind::Field));
    assert!(has_token(&tsx_snap, TokenKind::String));

    // Zig BUILTINIDENTIFIER (@import), LINESTRING, const, numbers
    let zig = "const std = @import(\"std\");\nconst s = \\\\line string\n;\npub fn main() void { const MAX_VAL: i32 = 0x10; _ = MAX_VAL; }\n";
    let zig_snap = analyze_with_tree_sitter(LanguageId::Zig, zig, 1).unwrap();
    assert!(has_token(&zig_snap, TokenKind::Macro));
    assert!(has_token(&zig_snap, TokenKind::Constant));

    // Rust macro_invocation, ALL_CAPS constant, field_identifier, primitive_type, type_identifier
    let rust = "\
#[derive(Debug)]
struct Item { count: u32 }
const MAX_LIMIT: usize = 100;
fn demo(it: Item) {
    println!(\"{}\", it.count);
    let _ = MAX_LIMIT;
}
";
    let rs_snap = analyze_with_tree_sitter(LanguageId::Rust, rust, 1).unwrap();
    assert!(has_token(&rs_snap, TokenKind::Macro));
    assert!(has_token(&rs_snap, TokenKind::Constant));
    assert!(has_token(&rs_snap, TokenKind::Field));
    assert!(has_token(&rs_snap, TokenKind::Type));
    assert!(has_token(&rs_snap, TokenKind::FunctionDecl));

    // C preprocessor (#define preproc_arg), sized_type_specifier, hex literal
    let c_code = "#define LIMIT 0xFF\nunsigned long calc(int x) { int n = 0x10; return (unsigned long)x + n + LIMIT; }\n";
    let c_snap = analyze_with_tree_sitter(LanguageId::C, c_code, 1).unwrap();
    assert!(has_token(&c_snap, TokenKind::Annotation));
    assert!(has_token(&c_snap, TokenKind::Type));
    assert!(has_token(&c_snap, TokenKind::Number));

    // Java annotations, integral/floating_point/void types, hex & decimal literals
    let java = "\
class Demo {
    @Override
    public void run() {
        int a = 123;
        int b = 0x1A;
        double c = 3.14;
        boolean ok = true;
    }
}
";
    let java_snap = analyze_with_tree_sitter(LanguageId::Java, java, 1).unwrap();
    assert!(has_token(&java_snap, TokenKind::Type));
    assert!(has_token(&java_snap, TokenKind::Number));
    assert!(has_token(&java_snap, TokenKind::Boolean));

    // Ruby symbols, hash_key_symbol, instance_variable, class_variable, require keyword
    let ruby = "\
require 'json'
class Box
  @@total = 0
  def init
    @count = 1
    h = { key: :sym }
    nil
  end
end
";
    let rb_snap = analyze_with_tree_sitter(LanguageId::Ruby, ruby, 1).unwrap();
    assert!(has_token(&rb_snap, TokenKind::Constant));
    assert!(has_token(&rb_snap, TokenKind::Field));
    assert!(has_token(&rb_snap, TokenKind::Boolean));
    assert!(has_token(&rb_snap, TokenKind::Keyword));

    // Elixir atoms, charlist, alias
    let ex =
        "defmodule Demo do\n  def run do\n    x = :ok\n    y = 'abc'\n    {x, y}\n  end\nend\n";
    let ex_snap = analyze_with_tree_sitter(LanguageId::Elixir, ex, 1).unwrap();
    assert!(has_token(&ex_snap, TokenKind::Constant));
    assert!(has_token(&ex_snap, TokenKind::String));
    assert!(has_token(&ex_snap, TokenKind::Type));

    // R booleans TRUE/FALSE/NULL/NA and library keyword
    let r_code = "library(stats)\nx <- c(TRUE, FALSE, NULL, NA)\n";
    let r_snap = analyze_with_tree_sitter(LanguageId::R, r_code, 1).unwrap();
    assert!(has_token(&r_snap, TokenKind::Boolean));
    assert!(has_token(&r_snap, TokenKind::Keyword));

    // Dart single-quoted string & mixin/class
    let dart = "mixin Loggable {}\nclass App with Loggable {\n  final s = 'hello';\n}\n";
    let dart_snap = analyze_with_tree_sitter(LanguageId::Dart, dart, 1).unwrap();
    assert!(has_token(&dart_snap, TokenKind::String));
    assert!(has_token(&dart_snap, TokenKind::Class));

    // Bash keywords & commands
    let bash = "export FOO=1\nif true; then\n  echo $FOO\nfi\n";
    let bash_snap = analyze_with_tree_sitter(LanguageId::Bash, bash, 1).unwrap();
    assert!(has_token(&bash_snap, TokenKind::Keyword));
}

#[test]
fn all_25_tree_sitter_queries_compile_cleanly() {
    let mut compiled_count = 0usize;
    for &lang in LanguageId::all() {
        if tree_sitter_language(lang).is_none() {
            assert!(queries::highlight_query_source(lang).is_none());
            continue;
        }
        let src = queries::highlight_query_source(lang).expect("query source for TS language");
        assert!(
            !src.contains("#lua-match?"),
            "{lang:?} query must not use unsupported #lua-match?"
        );
        assert!(
            !src.contains("#is-not? local"),
            "{lang:?} query must not use unsupported #is-not? local"
        );
        let compiled = queries::compile_highlight_query_strict(lang)
            .unwrap_or_else(|e| panic!("query compilation failed for {lang:?}: {e}"));
        assert!(
            !compiled.capture_kinds.is_empty(),
            "{lang:?} query should declare captures"
        );
        compiled_count += 1;
    }
    assert_eq!(compiled_count, 25);
}

#[test]
fn query_highlighting_regressions_for_keywords_constants_macros_and_doc_comments() {
    let tok_for = |lang: LanguageId, src: &str, needle: &str| -> TokenKind {
        let snap = analyze_with_tree_sitter(lang, src, 1).unwrap();
        let byte_pos = src.find(needle).unwrap();
        let line_idx = src[..byte_pos].bytes().filter(|&b| b == b'\n').count();
        let line_start = src[..byte_pos].rfind('\n').map_or(0, |i| i + 1);
        let col = src[line_start..byte_pos].chars().count();
        snap.token_at(line_idx, col)
    };

    // C variables named after C++ keywords must NOT highlight as Keyword / ControlKeyword
    let c_src = "int class = 1;\nint new = 2;\nint delete = 3;\nint nullptr = 4;\n";
    for ident in ["class", "new", "delete", "nullptr"] {
        let tok = tok_for(LanguageId::C, c_src, ident);
        assert!(
            !matches!(tok, TokenKind::Keyword | TokenKind::ControlKeyword),
            "C identifier `{ident}` must not highlight as keyword, got {tok:?}"
        );
    }

    // Java identifiers named after C#/TS/PHP keywords must NOT highlight as Keyword / ControlKeyword
    let java_src =
        "class T { void f() { int foreach = 1; int namespace = 2; int readonly = 3; int async = 4; } }\n";
    for ident in ["foreach", "namespace", "readonly", "async"] {
        let tok = tok_for(LanguageId::Java, java_src, ident);
        assert!(
            !matches!(tok, TokenKind::Keyword | TokenKind::ControlKeyword),
            "Java identifier `{ident}` must not highlight as keyword, got {tok:?}"
        );
    }

    // C# identifiers named after Java keywords must NOT highlight as Keyword / ControlKeyword
    let cs_src = "class T { void F() { int extends = 1; int implements = 2; int package = 3; } }\n";
    for ident in ["extends", "implements", "package"] {
        let tok = tok_for(LanguageId::CSharp, cs_src, ident);
        assert!(
            !matches!(tok, TokenKind::Keyword | TokenKind::ControlKeyword),
            "C# identifier `{ident}` must not highlight as keyword, got {tok:?}"
        );
    }

    // `__` must NOT highlight as Constant, while `MAX_LEN` MUST be Constant
    for (lang, src) in [
        (
            LanguageId::Rust,
            "fn f() { let __ = 1; let _ = MAX_LEN; }\n",
        ),
        (LanguageId::JavaScript, "const __ = 1; const x = MAX_LEN;\n"),
        (LanguageId::TypeScript, "const __ = 1; const x = MAX_LEN;\n"),
        (LanguageId::C, "void f() { int __ = 1; int x = MAX_LEN; }\n"),
        (LanguageId::Python, "__ = 1\nx = MAX_LEN\n"),
        (
            LanguageId::Java,
            "class T { int __ = 1; int x = MAX_LEN; }\n",
        ),
        (
            LanguageId::Zig,
            "pub fn f() void { const __ = 1; const x = MAX_LEN; _ = __; _ = x; }\n",
        ),
    ] {
        assert_ne!(
            tok_for(lang, src, "__"),
            TokenKind::Constant,
            "{lang:?} must not classify `__` as Constant"
        );
        assert_eq!(
            tok_for(lang, src, "MAX_LEN"),
            TokenKind::Constant,
            "{lang:?} should classify `MAX_LEN` as Constant"
        );
    }

    // Rust `println!("hi\n")` (`Macro` + `String` + `StringEscape`) and `/// doc` (`DocComment`)
    let rust = "/// doc\nfn f() {\n    println!(\"hi\\n\");\n}\n";
    let snap = analyze_with_tree_sitter(LanguageId::Rust, rust, 1).unwrap();
    assert_eq!(snap.token_at(0, 0), TokenKind::DocComment);
    assert_eq!(snap.token_at(2, 4), TokenKind::Macro); // `println`
    assert_eq!(snap.token_at(2, 11), TokenKind::Macro); // `!`
    assert_eq!(snap.token_at(2, 13), TokenKind::String); // `"`
    assert_eq!(snap.token_at(2, 14), TokenKind::String); // `h`
    assert_eq!(snap.token_at(2, 16), TokenKind::StringEscape); // `\n`
    assert_eq!(snap.token_at(2, 18), TokenKind::String); // `"`

    // Byte-range-scoped viewport query matches full-file `analyze_rope` on queried lines
    let rope = Rope::from_str(rust);
    let mut cache = IncrementalTreeCache::new();
    let bid = BufferId(123);
    let full = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &rope,
        version: 1,
        base_version: 0,
        edits: &[],
        reset_tree: true,
    });
    let line2_start = rope.line_to_byte(2);
    let line3_end = rope.len_bytes();
    let (start_line, vp_lines) = cache
        .highlight_cached_byte_range(bid, LanguageId::Rust, 1, &rope, line2_start..line3_end)
        .unwrap();
    assert!(cache
        .highlight_cached_byte_range(bid, LanguageId::Rust, 999, &rope, line2_start..line3_end)
        .is_none());
    assert_eq!(start_line, 2);
    assert_eq!(vp_lines[0], full.lines[2]);
}

#[test]
fn helper_functions_handle_utf8_boundaries_and_edge_cases() {
    // compute_line_starts
    assert_eq!(compute_line_starts(""), vec![0]);
    assert_eq!(compute_line_starts("abc\ndef\n"), vec![0, 4, 8]);

    // push_multiline_span edge cases
    let text = "a日\n\nb語";
    let ls = compute_line_starts(text);
    let mut lines = vec![Vec::new(); ls.len()];

    // Invalid ranges: start >= end or end > text.len() -> no-op
    push_multiline_span(text, &ls, 4, 4, TokenKind::String, &mut lines);
    push_multiline_span(text, &ls, 0, text.len() + 10, TokenKind::String, &mut lines);
    assert!(lines.iter().all(Vec::is_empty));

    // Multi-line span crossing an empty middle line (e_b <= s_b on line 1)
    push_multiline_span(text, &ls, 0, text.len(), TokenKind::Comment, &mut lines);
    assert_eq!(lines[0].len(), 1);
    assert_eq!(lines[0][0].start_col, 0);
    assert_eq!(lines[0][0].end_col, 2);
    assert!(lines[1].is_empty());
    assert_eq!(lines[2].len(), 1);
    assert_eq!(lines[2][0].start_col, 0);
    assert_eq!(lines[2][0].end_col, 2);

    // Non-char-boundary offsets inside '日' (bytes 1..4) -> must not panic!
    let mut lines_utf8 = vec![Vec::new(); ls.len()];
    push_multiline_span(text, &ls, 2, 3, TokenKind::Keyword, &mut lines_utf8);
    push_multiline_span(text, &ls, 0, 3, TokenKind::Keyword, &mut lines_utf8);
    assert_eq!(lines_utf8[0].len(), 1);
    assert_eq!(lines_utf8[0][0].end_col, 1);

    // lines_out shorter than line_starts -> stops cleanly at lines_out.len()
    let mut short_out = vec![Vec::new(); 1];
    push_multiline_span(text, &ls, 0, text.len(), TokenKind::String, &mut short_out);
    assert_eq!(short_out[0].len(), 1);
}

#[test]
fn empty_and_malformed_inputs_never_panic_across_all_25_grammars() {
    let inputs = [
        "",
        "\n\n",
        "// 日本語 🚀\n",
        "{{{((([[[ \"unclosed\n/* unclosed",
    ];
    for &lang in LanguageId::all() {
        if tree_sitter_language(lang).is_none() {
            continue;
        }
        for input in inputs {
            let snap = analyze_with_tree_sitter(lang, input, 1).unwrap();
            assert_eq!(snap.language, lang);
            assert!(!snap.lines.is_empty());
        }
    }
}

#[test]
fn incremental_tree_cache_matches_fresh_parse_across_edits_undo_and_lang_switch() {
    use crag_core::{CaretSet, TextBuffer, TextEdit, UndoGroupKind};

    let mut cache = IncrementalTreeCache::new();
    let bid = BufferId(42);
    let mut carets = CaretSet::default();
    let mut buf = TextBuffer::from_str(
        bid,
        "test.rs",
        "// region Core\nfn alpha(x: i32) -> i32 {\n    let msg = \"hello 日本語\";\n    x + 1\n}\n// endregion\n",
    );

    let assert_enclosing_matches =
        |cache: &IncrementalTreeCache, buf: &TextBuffer, fresh: &SyntaxSnapshot, probe: usize| {
            let mut got = cache
                .enclosing_ast_ranges(bid, LanguageId::Rust, buf.version, probe..probe)
                .unwrap();
            let mut expected: Vec<_> = fresh
                .ast_ranges
                .iter()
                .copied()
                .filter(|r| (r.start_byte as usize) <= probe && (r.end_byte as usize) >= probe)
                .collect();
            got.sort_by_key(|r| (r.start_byte, r.end_byte));
            got.dedup();
            expected.sort_by_key(|r| (r.start_byte, r.end_byte));
            expected.dedup();
            assert_eq!(got, expected);
        };

    // 1. Initial parse
    let (base, edits, reset) = buf.take_pending_syntax_edits();
    let snap1 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: base,
        edits: &edits,
        reset_tree: reset,
    });
    let fresh1 = crate::analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    assert_eq!(snap1.lines, fresh1.lines);
    assert_eq!(snap1.folds, fresh1.folds);
    assert!(snap1.ast_ranges.is_empty());
    assert_enclosing_matches(&cache, &buf, &fresh1, buf.text().find("x + 1").unwrap());

    // 2. Multi-line insert edit
    let pos = buf.text().find("x + 1").unwrap();
    let char_pos = buf.rope.byte_to_char(pos);
    buf.apply_transaction(
        vec![TextEdit {
            start: char_pos,
            removed: String::new(),
            inserted: "let y = 2;\n    ".to_string(),
        }],
        carets.clone(),
        carets.clone(),
        UndoGroupKind::Atomic,
    );
    let (base, edits, reset) = buf.take_pending_syntax_edits();
    assert!(!reset && edits.len() == 1);
    let snap2 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: base,
        edits: &edits,
        reset_tree: reset,
    });
    let fresh2 = crate::analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    assert_eq!(snap2.lines, fresh2.lines);
    assert_eq!(snap2.folds, fresh2.folds);
    assert!(snap2.ast_ranges.is_empty());
    assert_enclosing_matches(&cache, &buf, &fresh2, buf.text().find("let y").unwrap());

    // 3. Delete edit
    let del_start = buf
        .rope
        .byte_to_char(buf.text().find("let y = 2;").unwrap());
    buf.apply_transaction(
        vec![TextEdit {
            start: del_start,
            removed: "let y = 2;".to_string(),
            inserted: String::new(),
        }],
        carets.clone(),
        carets.clone(),
        UndoGroupKind::Atomic,
    );
    let (base, edits, reset) = buf.take_pending_syntax_edits();
    assert!(!reset && edits.len() == 1);
    let snap3 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: base,
        edits: &edits,
        reset_tree: reset,
    });
    let fresh3 = crate::analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    assert_eq!(snap3.lines, fresh3.lines);
    assert_eq!(snap3.folds, fresh3.folds);
    assert!(snap3.ast_ranges.is_empty());
    assert_enclosing_matches(&cache, &buf, &fresh3, buf.text().find("x + 1").unwrap());

    // 4. Undo edit
    assert!(buf.undo(&mut carets));
    let (base, edits, reset) = buf.take_pending_syntax_edits();
    assert!(!reset && edits.len() == 1);
    let snap4 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: base,
        edits: &edits,
        reset_tree: reset,
    });
    let fresh4 = crate::analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    assert_eq!(snap4.lines, fresh4.lines);
    assert_eq!(snap4.folds, fresh4.folds);
    assert!(snap4.ast_ranges.is_empty());
    assert_enclosing_matches(&cache, &buf, &fresh4, buf.text().find("let y").unwrap());

    // 5. Language switch (Tree-sitter -> Tree-sitter and -> custom)
    let py_rope = Rope::from_str("def greet():\n    return \"hi\"\n");
    let snap_py = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Python,
        rope: &py_rope,
        version: 100,
        base_version: 99,
        edits: &[],
        reset_tree: false,
    });
    let fresh_py =
        crate::analyze_document(LanguageId::Python, "def greet():\n    return \"hi\"\n", 100);
    assert_eq!(snap_py.lines, fresh_py.lines);

    let yaml_rope = Rope::from_str("key: value\n");
    let snap_yaml = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Yaml,
        rope: &yaml_rope,
        version: 101,
        base_version: 100,
        edits: &[],
        reset_tree: false,
    });
    let fresh_yaml = crate::analyze_document(LanguageId::Yaml, "key: value\n", 101);
    assert_eq!(snap_yaml.lines, fresh_yaml.lines);

    cache.remove(bid);
    cache.clear();
}

#[test]
fn long_non_ascii_single_line_highlights_accurately_and_fast() {
    use std::fmt::Write as _;

    // 20+ KB single line packed with non-ASCII strings and numeric tokens
    let mut line = String::from("let arr = [");
    for i in 0..400 {
        if i > 0 {
            line.push_str(", ");
        }
        let _ = write!(line, "\"日本語🚀_{i}\", {i}");
    }
    line.push_str("];\n");
    assert!(line.len() > 10_000);

    let snap_str = analyze_with_tree_sitter(LanguageId::JavaScript, &line, 1).unwrap();
    let rope = Rope::from_str(&line);
    let mut cache = IncrementalTreeCache::new();
    let snap_rope = cache.analyze_rope(RopeAnalyzeParams {
        bid: BufferId(7),
        lang: LanguageId::JavaScript,
        rope: &rope,
        version: 1,
        base_version: 0,
        edits: &[],
        reset_tree: true,
    });

    assert_eq!(snap_str.lines, snap_rope.lines);
    assert!(snap_str.lines[0]
        .iter()
        .any(|s| s.kind == TokenKind::Keyword));
    assert!(
        snap_str.lines[0]
            .iter()
            .filter(|s| s.kind == TokenKind::String)
            .count()
            >= 400
    );
    assert!(
        snap_str.lines[0]
            .iter()
            .filter(|s| s.kind == TokenKind::Number)
            .count()
            >= 400
    );
    // Verify last numeric token column matches exact char position on the line
    let line_chars = line.trim_end_matches('\n').chars().count();
    let last_span = snap_str.lines[0].last().unwrap();
    assert_eq!(last_span.end_col, line_chars);
}

#[test]
fn overlapping_string_spans_flatten_disjointly_and_token_at_sees_escape() {
    let rust = "let s = \"a\\nb\";\n";
    let snap = analyze_with_tree_sitter(LanguageId::Rust, rust, 1).unwrap();
    let line0 = &snap.lines[0];
    assert!(
        line0.windows(2).all(|w| w[0].end_col <= w[1].start_col),
        "expected strictly disjoint spans, got {line0:?}"
    );
    let q_open = rust.find('"').unwrap();
    let esc_pos = rust.find('\\').unwrap();
    let b_pos = esc_pos + 2;
    let q_close = b_pos + 1;
    assert_eq!(snap.token_at(0, q_open), TokenKind::String);
    assert_eq!(snap.token_at(0, q_open + 1), TokenKind::String);
    assert_eq!(snap.token_at(0, esc_pos), TokenKind::StringEscape);
    assert_eq!(snap.token_at(0, esc_pos + 1), TokenKind::StringEscape);
    assert_eq!(snap.token_at(0, b_pos), TokenKind::String);
    assert_eq!(snap.token_at(0, q_close), TokenKind::String);
}

#[test]
fn incremental_tree_cache_reparses_fresh_when_version_changes_with_empty_edits() {
    let mut cache = IncrementalTreeCache::new();
    let bid = BufferId(99);
    let rope1 = Rope::from_str("fn alpha() { let x = 1; }\n");
    let snap1 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &rope1,
        version: 1,
        base_version: 0,
        edits: &[],
        reset_tree: false,
    });
    assert!(has_token(&snap1, TokenKind::Number));

    // Buffer mutated to version 2 with `base_version == 1` (matches cached) but empty edits:
    // must NOT feed unedited old_tree into Tree-sitter.
    let rope2 = Rope::from_str("// completely replaced comment\nlet s = \"hello\";\n");
    let snap2 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &rope2,
        version: 2,
        base_version: 1,
        edits: &[],
        reset_tree: false,
    });
    let fresh2 = analyze_with_tree_sitter(LanguageId::Rust, &rope2.to_string(), 2).unwrap();
    assert_eq!(snap2.lines, fresh2.lines);
    assert_eq!(snap2.folds, fresh2.folds);
    assert!(snap2.ast_ranges.is_empty());
}

#[test]
fn crlf_multiline_spans_trim_trailing_carriage_return_consistently() {
    let src = "// hello\r\n/* a\r\n   b */\r\n";
    let snap_str = analyze_with_tree_sitter(LanguageId::Rust, src, 1).unwrap();
    let rope = Rope::from_str(src);
    let mut cache = IncrementalTreeCache::new();
    let snap_rope = cache.analyze_rope(RopeAnalyzeParams {
        bid: BufferId(11),
        lang: LanguageId::Rust,
        rope: &rope,
        version: 1,
        base_version: 0,
        edits: &[],
        reset_tree: true,
    });
    assert_eq!(snap_str.lines, snap_rope.lines);
    // Line 0 is `// hello` (8 chars, excluding `\r`)
    assert_eq!(snap_str.lines[0][0].end_col, 8);
    // Line 1 is `/* a` (4 chars, excluding `\r`)
    assert_eq!(snap_str.lines[1][0].end_col, 4);
    // Line 2 is `   b */` (7 chars, excluding `\r`)
    assert_eq!(snap_str.lines[2][0].end_col, 7);
}

#[test]
fn boolean_classification_is_scoped_per_language_and_does_not_leak_to_identifiers() {
    let tok_for = |lang: LanguageId, src: &str, needle: &str| -> TokenKind {
        let snap = analyze_with_tree_sitter(lang, src, 1).unwrap();
        let byte_pos = src.find(needle).unwrap();
        let line_idx = src[..byte_pos].bytes().filter(|&b| b == b'\n').count();
        let line_start = src[..byte_pos].rfind('\n').map_or(0, |i| i + 1);
        let col = src[line_start..byte_pos].chars().count();
        snap.token_at(line_idx, col)
    };

    // Rust: `NA`, `None`, `nil`, `undefined` are identifiers, not Boolean; `true` is Boolean.
    let rust = "fn f() {\n    let NA = 1;\n    let None = 2;\n    let nil = 3;\n    let undefined = 4;\n    let ok = true;\n}\n";
    assert_ne!(tok_for(LanguageId::Rust, rust, "NA"), TokenKind::Boolean);
    assert_ne!(tok_for(LanguageId::Rust, rust, "None"), TokenKind::Boolean);
    assert_ne!(tok_for(LanguageId::Rust, rust, "nil"), TokenKind::Boolean);
    assert_ne!(
        tok_for(LanguageId::Rust, rust, "undefined"),
        TokenKind::Boolean
    );
    assert_eq!(tok_for(LanguageId::Rust, rust, "true"), TokenKind::Boolean);

    // Go: `NA` and `None` are identifiers, while `nil` is Boolean.
    let go = "package p\nfunc f() {\n    NA := 1\n    None := 2\n    var x any = nil\n    _ = NA\n    _ = None\n    _ = x\n}\n";
    assert_ne!(tok_for(LanguageId::Go, go, "NA"), TokenKind::Boolean);
    assert_ne!(tok_for(LanguageId::Go, go, "None"), TokenKind::Boolean);
    assert_eq!(tok_for(LanguageId::Go, go, "nil"), TokenKind::Boolean);

    // TypeScript: `NA` and `None` are identifiers, while `undefined` and `null` are Boolean.
    let ts = "const NA = 1;\nconst None = 2;\nconst u = undefined;\nconst n = null;\n";
    assert_ne!(
        tok_for(LanguageId::TypeScript, ts, "NA"),
        TokenKind::Boolean
    );
    assert_ne!(
        tok_for(LanguageId::TypeScript, ts, "None"),
        TokenKind::Boolean
    );
    assert_eq!(
        tok_for(LanguageId::TypeScript, ts, "undefined"),
        TokenKind::Boolean
    );
    assert_eq!(
        tok_for(LanguageId::TypeScript, ts, "null"),
        TokenKind::Boolean
    );

    // Python: `None`, `True`, `False` are Boolean, while `NA` and `nil` are not.
    let py = "x = None\ny = True\nz = False\nNA = 1\nnil = 2\n";
    assert_eq!(tok_for(LanguageId::Python, py, "None"), TokenKind::Boolean);
    assert_eq!(tok_for(LanguageId::Python, py, "True"), TokenKind::Boolean);
    assert_eq!(tok_for(LanguageId::Python, py, "False"), TokenKind::Boolean);
    assert_ne!(tok_for(LanguageId::Python, py, "NA"), TokenKind::Boolean);
    assert_ne!(tok_for(LanguageId::Python, py, "nil"), TokenKind::Boolean);

    // R: `TRUE`, `FALSE`, `NULL`, `NA` are all Boolean.
    let r = "x <- c(TRUE, FALSE, NULL, NA)\n";
    assert_eq!(tok_for(LanguageId::R, r, "TRUE"), TokenKind::Boolean);
    assert_eq!(tok_for(LanguageId::R, r, "FALSE"), TokenKind::Boolean);
    assert_eq!(tok_for(LanguageId::R, r, "NULL"), TokenKind::Boolean);
    assert_eq!(tok_for(LanguageId::R, r, "NA"), TokenKind::Boolean);
}

#[test]
fn query_coverage_preserves_decorators_constants_and_builtins_across_languages() {
    let tok_for = |lang: LanguageId, src: &str, needle: &str| -> TokenKind {
        let snap = analyze_with_tree_sitter(lang, src, 1).unwrap();
        let byte_pos = src.find(needle).unwrap();
        let line_idx = src[..byte_pos].bytes().filter(|&b| b == b'\n').count();
        let line_start = src[..byte_pos].rfind('\n').map_or(0, |i| i + 1);
        let col = src[line_start..byte_pos].chars().count();
        snap.token_at(line_idx, col)
    };

    // Python decorators & constants with digits
    let py = "@staticmethod\ndef f():\n    return MAX_2\n";
    assert_eq!(
        tok_for(LanguageId::Python, py, "staticmethod"),
        TokenKind::Annotation
    );
    assert_eq!(
        tok_for(LanguageId::Python, py, "MAX_2"),
        TokenKind::Constant
    );

    // ALL_CAPS constants in Go, C#, Swift, Scala, Dart
    for (lang, src) in [
        (LanguageId::Go, "package p\nconst MAX_LEN = 10\n"),
        (LanguageId::CSharp, "class C { const int MAX_LEN = 10; }\n"),
        (LanguageId::Swift, "let MAX_LEN = 10\n"),
        (LanguageId::Scala, "object O { val MAX_LEN = 10 }\n"),
        (LanguageId::Dart, "const MAX_LEN = 10;\n"),
    ] {
        assert_eq!(
            tok_for(lang, src, "MAX_LEN"),
            TokenKind::Constant,
            "{lang:?} should highlight MAX_LEN as Constant"
        );
    }

    // Bash builtins & booleans
    let bash = "f() {\n  local x=1\n  if true; then\n    return 0\n  fi\n  exit 1\n}\n";
    assert_eq!(tok_for(LanguageId::Bash, bash, "local"), TokenKind::Keyword);
    assert_eq!(tok_for(LanguageId::Bash, bash, "true"), TokenKind::Boolean);
    assert_eq!(
        tok_for(LanguageId::Bash, bash, "return"),
        TokenKind::Keyword
    );
    assert_eq!(tok_for(LanguageId::Bash, bash, "exit"), TokenKind::Keyword);

    // Kotlin break/continue and C goto
    let kt = "fun f() {\n    while (true) { break }\n}\n";
    assert_eq!(
        tok_for(LanguageId::Kotlin, kt, "break"),
        TokenKind::ControlKeyword
    );
    let c_src = "void f() { goto end; end: return; }\n";
    assert_eq!(
        tok_for(LanguageId::C, c_src, "goto"),
        TokenKind::ControlKeyword
    );
}

#[test]
fn incremental_line_highlighting_matches_fresh_parse_on_large_rust_file() {
    use crag_core::{CaretSet, TextBuffer, TextEdit, UndoGroupKind};
    use std::fmt::Write as _;

    let mut src = String::from("const BASE_VAL: usize = 1;\n");
    for i in 0..220 {
        let _ = writeln!(
            src,
            "fn item_{i}(arg: i32) -> i32 {{\n    let local_{i} = arg + BASE_VAL as i32;\n    local_{i}\n}}"
        );
    }

    let mut cache = IncrementalTreeCache::new();
    let bid = BufferId(777);
    let mut buf = TextBuffer::from_str(bid, "large.rs", &src);
    let mut carets = CaretSet::default();

    let assert_matches = |cache: &mut IncrementalTreeCache, buf: &mut TextBuffer| {
        let (base, edits, reset) = buf.take_pending_syntax_edits();
        let inc = cache.analyze_rope(RopeAnalyzeParams {
            bid,
            lang: LanguageId::Rust,
            rope: &buf.rope,
            version: buf.version,
            base_version: base,
            edits: &edits,
            reset_tree: reset,
        });
        let fresh = crate::analyze_document(LanguageId::Rust, &buf.text(), buf.version);
        assert_eq!(inc.lines, fresh.lines);
        assert_eq!(inc.folds, fresh.folds);
        assert!(inc.ast_ranges.is_empty());
    };

    // Initial full parse
    assert_matches(&mut cache, &mut buf);

    // 1. Single-line edit in the middle + identifier case flip (`BASE_VAL` -> `base_val`)
    let pos_mid = buf.text().find("item_110").unwrap();
    let pos_const = buf.text().find("BASE_VAL as i32").unwrap();
    let c_mid = buf.rope.byte_to_char(pos_mid);
    let c_const = buf.rope.byte_to_char(pos_const);
    buf.apply_transaction(
        vec![
            TextEdit {
                start: c_const,
                removed: "BASE_VAL".into(),
                inserted: "base_val".into(),
            },
            TextEdit {
                start: c_mid,
                removed: "item_110".into(),
                inserted: "renamed_item_110".into(),
            },
        ],
        carets.clone(),
        carets.clone(),
        UndoGroupKind::Atomic,
    );
    assert_matches(&mut cache, &mut buf);

    // 2. Open a multi-line block comment near line 10 (cascades across many lines)
    let pos_open = buf.text().find("fn item_2(").unwrap();
    let c_open = buf.rope.byte_to_char(pos_open);
    buf.apply_transaction(
        vec![TextEdit {
            start: c_open,
            removed: String::new(),
            inserted: "/* open comment\n".into(),
        }],
        carets.clone(),
        carets.clone(),
        UndoGroupKind::Atomic,
    );
    assert_matches(&mut cache, &mut buf);

    // 3. Close the multi-line block comment 40 lines later
    let pos_close = buf.text().find("fn item_15(").unwrap();
    let c_close = buf.rope.byte_to_char(pos_close);
    buf.apply_transaction(
        vec![TextEdit {
            start: c_close,
            removed: String::new(),
            inserted: "close comment */\n".into(),
        }],
        carets.clone(),
        carets.clone(),
        UndoGroupKind::Atomic,
    );
    assert_matches(&mut cache, &mut buf);

    // 4. Undo steps back to original
    assert!(buf.undo(&mut carets));
    assert_matches(&mut cache, &mut buf);
    assert!(buf.undo(&mut carets));
    assert_matches(&mut cache, &mut buf);
    assert!(buf.undo(&mut carets));
    assert_matches(&mut cache, &mut buf);
}

#[test]
fn incremental_analyze_rope_shares_unchanged_line_arcs_and_updates_regions_incrementally() {
    use crag_core::{CaretSet, TextBuffer, TextEdit, UndoGroupKind};
    use std::sync::Arc;

    let initial = "\
// region Top
fn keep_top() -> i32 {
    let a = 1;
    a + 1
}
// endregion

fn middle() -> i32 {
    let mid = 10;
    mid
}

// region Bottom
fn keep_bottom() -> i32 {
    let b = 2;
    b + 2
}
// endregion
";
    let bid = BufferId(901);
    let mut buf = TextBuffer::from_str(bid, "regions.rs", initial);
    let mut cache = IncrementalTreeCache::new();
    let carets = CaretSet::default();

    let (base, edits, reset) = buf.take_pending_syntax_edits();
    let snap1 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: base,
        edits: &edits,
        reset_tree: reset,
    });
    let fresh1 = crate::analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    assert_eq!(snap1.lines, fresh1.lines);
    assert_eq!(snap1.folds, fresh1.folds);

    // Edit only inside `middle()` (line 8): untouched lines in Top and Bottom must share Arc ptrs.
    let mid_pos = buf.rope.byte_to_char(buf.text().find("10").unwrap());
    buf.apply_transaction(
        vec![TextEdit {
            start: mid_pos,
            removed: "10".into(),
            inserted: "99".into(),
        }],
        carets.clone(),
        carets.clone(),
        UndoGroupKind::Atomic,
    );
    let (base, edits, reset) = buf.take_pending_syntax_edits();
    let snap2 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: base,
        edits: &edits,
        reset_tree: reset,
    });
    let fresh2 = crate::analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    assert_eq!(snap2.lines, fresh2.lines);
    assert_eq!(snap2.folds, fresh2.folds);
    assert!(
        Arc::ptr_eq(&snap1.lines[1], &snap2.lines[1]),
        "unchanged top line must share Arc allocation"
    );
    assert!(
        Arc::ptr_eq(&snap1.lines[13], &snap2.lines[13]),
        "unchanged bottom line must share Arc allocation"
    );

    // Insert a new `#region` block across multiple lines inside middle()
    let mid_ret = buf.rope.byte_to_char(buf.text().find("    mid").unwrap());
    buf.apply_transaction(
        vec![TextEdit {
            start: mid_ret,
            removed: String::new(),
            inserted: "    // region Inner\n    let extra = 3;\n    // endregion\n".into(),
        }],
        carets.clone(),
        carets.clone(),
        UndoGroupKind::Atomic,
    );
    let (base, edits, reset) = buf.take_pending_syntax_edits();
    let snap3 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: base,
        edits: &edits,
        reset_tree: reset,
    });
    let fresh3 = crate::analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    assert_eq!(snap3.lines, fresh3.lines);
    assert_eq!(snap3.folds, fresh3.folds);
    // Line 13 shifted down by 3 lines to line 16 and still shares the exact same Arc!
    assert!(
        Arc::ptr_eq(&snap1.lines[13], &snap3.lines[16]),
        "shifted unchanged bottom line must still share original Arc allocation"
    );

    // Split `// region Top` across two lines so it is no longer a valid marker
    let split_pos = buf.rope.byte_to_char(buf.text().find("gion Top").unwrap());
    buf.apply_transaction(
        vec![TextEdit {
            start: split_pos,
            removed: String::new(),
            inserted: "\n".into(),
        }],
        carets.clone(),
        carets.clone(),
        UndoGroupKind::Atomic,
    );
    let (base, edits, reset) = buf.take_pending_syntax_edits();
    let snap4 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: base,
        edits: &edits,
        reset_tree: reset,
    });
    let fresh4 = crate::analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    assert_eq!(snap4.lines, fresh4.lines);
    assert_eq!(snap4.folds, fresh4.folds);

    // Rejoin `// re` + `\n` + `gion Top` to restore the marker
    buf.apply_transaction(
        vec![TextEdit {
            start: split_pos,
            removed: "\n".into(),
            inserted: String::new(),
        }],
        carets.clone(),
        carets.clone(),
        UndoGroupKind::Atomic,
    );
    let (base, edits, reset) = buf.take_pending_syntax_edits();
    let snap5 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: base,
        edits: &edits,
        reset_tree: reset,
    });
    let fresh5 = crate::analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    assert_eq!(snap5.lines, fresh5.lines);
    assert_eq!(snap5.folds, fresh5.folds);

    // Delete `// region Inner` and verify region folds stay exact
    let inner_start = buf
        .rope
        .byte_to_char(buf.text().find("    // region Inner\n").unwrap());
    buf.apply_transaction(
        vec![TextEdit {
            start: inner_start,
            removed: "    // region Inner\n".into(),
            inserted: String::new(),
        }],
        carets.clone(),
        carets,
        UndoGroupKind::Atomic,
    );
    let (base, edits, reset) = buf.take_pending_syntax_edits();
    let snap6 = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: base,
        edits: &edits,
        reset_tree: reset,
    });
    let fresh6 = crate::analyze_document(LanguageId::Rust, &buf.text(), buf.version);
    assert_eq!(snap6.lines, fresh6.lines);
    assert_eq!(snap6.folds, fresh6.folds);
}

#[test]
fn on_demand_enclosing_ast_ranges_expands_selection_past_20000_nodes() {
    use crag_core::{CaretSet, TextBuffer};
    use std::fmt::Write as _;

    // Construct a Rust file with >20,000 named CST nodes and expand selection at the very bottom.
    let mut src = String::from("fn huge() {\n");
    for i in 0..3_200 {
        let _ = writeln!(src, "    let v_{i} = ({i} + 1) * 2;");
    }
    src.push_str("    let tail_result = compute(alpha_val, beta_val);\n}\n");

    let bid = BufferId(902);
    let buf = TextBuffer::from_str(bid, "huge.rs", &src);
    let mut cache = IncrementalTreeCache::new();
    let snap = cache.analyze_rope(RopeAnalyzeParams {
        bid,
        lang: LanguageId::Rust,
        rope: &buf.rope,
        version: buf.version,
        base_version: 0,
        edits: &[],
        reset_tree: true,
    });
    assert!(snap.ast_ranges.is_empty());

    let caret_byte = src.find("alpha_val").unwrap() + 2;
    let caret_char = buf.rope.byte_to_char(caret_byte);
    let mut carets = CaretSet::single(caret_char);

    let mut seen = Vec::new();
    for _ in 0..10 {
        if !crate::extend_selection_with_ast(&buf, &mut carets, &snap, |s, e| {
            cache
                .enclosing_ast_ranges(bid, LanguageId::Rust, buf.version, s..e)
                .unwrap_or_default()
        }) {
            break;
        }
        let (s, e) = carets.primary().range();
        seen.push(buf.rope.slice(s..e).to_string());
    }

    assert!(
        seen.iter().any(|s| s == "compute(alpha_val, beta_val)"),
        "expected on-demand AST expansion to include call expression past 20,000 nodes, got: {seen:?}"
    );
}

#[test]
fn unicode_line_separator_and_dense_nested_span_normalization_do_not_panic_or_stall() {
    use crate::HighlightSpan;
    let src = "// first\u{2028}let x = 1;\n";
    let rope = Rope::from_str(src);
    let mut cache = IncrementalTreeCache::new();
    let snap = cache.analyze_rope(RopeAnalyzeParams {
        bid: BufferId(903),
        lang: LanguageId::Rust,
        rope: &rope,
        version: 1,
        base_version: 0,
        edits: &[],
        reset_tree: true,
    });
    assert_eq!(snap.lines.len(), rope.len_lines());

    // Dense nested overlapping spans normalize in O(K log K) with inner-span priority
    let mut spans = Vec::with_capacity(2000);
    for i in 0..1000 {
        spans.push(HighlightSpan {
            start_col: i,
            end_col: 4000 - i,
            kind: TokenKind::String,
        });
        spans.push(HighlightSpan {
            start_col: i + 1,
            end_col: i + 2,
            kind: TokenKind::StringEscape,
        });
    }
    normalize_line_spans(&mut spans);
    assert!(spans.windows(2).all(|w| w[0].end_col <= w[1].start_col));
    assert!(spans.iter().any(|s| s.kind == TokenKind::StringEscape));
}
