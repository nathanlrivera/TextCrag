use super::*;
use crag_core::{BufferId, CaretSet, IndentStyle, TextBuffer};

#[test]
fn all_target_languages_highlight_and_parse_cleanly() {
    let samples: &[(LanguageId, &str)] = &[
        (
            LanguageId::Rust,
            "pub struct Crag { pub id: u32 }\npub fn run() { let x = 42; }",
        ),
        (
            LanguageId::CSharp,
            "namespace App {\n  public class Service {\n    public int Run() { return 1; }\n  }\n}",
        ),
        (LanguageId::C, "int add(int a, int b) {\n  return a + b;\n}"),
        (
            LanguageId::Cpp,
            "class Engine {\npublic:\n  void start() { auto x = 10; }\n};",
        ),
        (
            LanguageId::Go,
            "package main\ntype Config struct { Port int }\nfunc main() { x := 42 }\n",
        ),
        (
            LanguageId::Java,
            "public class Main {\n  public static void main(String[] args) { System.out.println(1); }\n}",
        ),
        (
            LanguageId::Kotlin,
            "data class User(val name: String)\nfun greet(u: User) = println(u.name)\n",
        ),
        (
            LanguageId::Swift,
            "struct Point { let x: Int }\nfunc origin() -> Point { return Point(x: 0) }\n",
        ),
        (
            LanguageId::Scala,
            "object App {\n  def run(x: Int): Int = x + 1\n}\n",
        ),
        (
            LanguageId::Dart,
            "class Counter {\n  int count = 0;\n  void inc() { count++; }\n}\n",
        ),
        (
            LanguageId::Python,
            "class Worker:\n    \"\"\"Runs tasks.\"\"\"\n    def execute(self, name: str) -> str:\n        return f'done {name}'\n",
        ),
        (
            LanguageId::Ruby,
            "class UserController\n  def index\n    :ok\n  end\nend",
        ),
        (
            LanguageId::JavaScript,
            "function greet(name) {\n  return `hi ${name}`;\n}",
        ),
        (
            LanguageId::TypeScript,
            "interface User { id: number }\nexport function load(u: User): number { return u.id; }",
        ),
        (
            LanguageId::Tsx,
            "export function Btn() { return <button className=\"ok\">Click</button>; }",
        ),
        (
            LanguageId::Php,
            "<?php\nclass Greeter {\n  public function say(string $name): string { return \"Hi $name\"; }\n}\n",
        ),
        (
            LanguageId::Lua,
            "local function add(a, b)\n  return a + b\nend\n",
        ),
        (
            LanguageId::Zig,
            "const std = @import(\"std\");\npub fn main() void { const x: i32 = 1; _ = x; }\n",
        ),
        (
            LanguageId::Elixir,
            "defmodule Math do\n  def add(a, b), do: a + b\nend\n",
        ),
        (LanguageId::R, "add <- function(a, b) {\n  return(a + b)\n}\n"),
        (
            LanguageId::Hcl,
            "resource \"aws_s3_bucket\" \"logs\" {\n  bucket = \"textcrag-logs\"\n}\n",
        ),
        (
            LanguageId::Html,
            "<html><body><div class=\"card\">Hello</div></body></html>",
        ),
        (
            LanguageId::Css,
            ".card { color: #CC7832; background: #2B2B2B; }",
        ),
        (
            LanguageId::Json,
            "{\n  \"name\": \"TextCrag\",\n  \"fast\": true,\n  \"count\": 3\n}",
        ),
        (
            LanguageId::Bash,
            "#!/bin/bash\nif [ -f a ]; then\n  echo \"hi\"\nfi\n",
        ),
        (
            LanguageId::Sql,
            "SELECT id, name FROM users WHERE active = 1 ORDER BY id DESC;",
        ),
        (
            LanguageId::PowerShell,
            "function Get-Crag { param($Name) Write-Host $Name }",
        ),
        (
            LanguageId::Shader,
            "#include \"Common.ush\"\nstruct VSOut { float4 Pos : SV_Position; };\nfloat4 MainPS() : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }\n",
        ),
        (
            LanguageId::CMake,
            "cmake_minimum_required(VERSION 3.24)\nproject(TextCrag)\nadd_executable(app main.cpp)\n",
        ),
        (
            LanguageId::Makefile,
            ".PHONY: build\nbuild:\n\tcargo build --release\n",
        ),
        (
            LanguageId::Dockerfile,
            "FROM rust:1.85 AS builder\nWORKDIR /app\nCOPY --from=0 . .\nRUN cargo build\n",
        ),
        (
            LanguageId::Protobuf,
            "syntax = \"proto3\";\nmessage Ping { int32 id = 1; string note = 2; }\n",
        ),
        (
            LanguageId::GraphQl,
            "type User { id: ID! name: String! }\nquery GetUser($id: ID!) { user(id: $id) { name } }\n",
        ),
        (
            LanguageId::Batch,
            "@echo off\nREM build script\n:start\nset NAME=TextCrag\necho \"%NAME%\"\n",
        ),
        (
            LanguageId::DiffPatch,
            "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ a/src/a.rs\n@@ -1,2 +1,2 @@\n-let x = 1;\n+let x = 2;\n",
        ),
        (
            LanguageId::Markdown,
            "# Title\n\n```rust\nfn demo() {}\n```\n\n| A | B |\n|---|---|\n| 1 | 222 |",
        ),
        (
            LanguageId::Xml,
            "<?xml version=\"1.0\"?>\n<Project><ItemGroup><Compile Include=\"A.cs\"/></ItemGroup></Project>",
        ),
        (LanguageId::Yaml, "server:\n  host: localhost\n  port: 8080\n"),
        (
            LanguageId::Toml,
            "[package]\nname = \"textcrag\"\nversion = \"0.1.0\"\n",
        ),
        (LanguageId::IniConf, "[core]\nauto_save = true\n"),
        (LanguageId::Csv, "id,name,role\n1,alice,admin\n"),
        (
            LanguageId::PlainLog,
            "2026-11-30 INFO started\n2026-11-30 ERROR failed\n",
        ),
    ];

    assert_eq!(
        samples.len(),
        LanguageId::all().len(),
        "Every LanguageId variant must be covered in all_target_languages_highlight_and_parse_cleanly"
    );

    for (lang, src) in samples {
        if treesitter_engine::tree_sitter_language(*lang).is_some() {
            assert!(
                treesitter_engine::analyze_with_tree_sitter(*lang, src, 1).is_some(),
                "Tree-sitter parser failed to load/parse {lang:?}"
            );
        }
        let snap = analyze_document(*lang, src, 1);
        assert_eq!(snap.language, *lang);
        let total_tokens: usize = snap.lines.iter().map(|s| s.len()).sum();
        assert!(total_tokens > 0, "Expected highlight tokens for {lang:?}");
        for (line_idx, spans) in snap.lines.iter().enumerate() {
            assert!(
                spans.iter().all(|s| s.start_col < s.end_col),
                "Zero-length span on {lang:?} line {line_idx}: {spans:?}"
            );
            assert!(
                spans.windows(2).all(|w| w[0].end_col <= w[1].start_col),
                "Overlapping spans on {lang:?} line {line_idx}: {spans:?}"
            );
        }
    }

    // Verify Tier 1, Tier 2, Tier 3, and Python detection
    use std::path::Path;
    assert_eq!(
        LanguageId::detect(Some(Path::new("app.py")), ""),
        LanguageId::Python
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("types.pyi")), ""),
        LanguageId::Python
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("BUILD.bazel")), ""),
        LanguageId::Python
    );
    assert_eq!(
        LanguageId::detect(None, "#!/usr/bin/env python3"),
        LanguageId::Python
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("main.go")), ""),
        LanguageId::Go
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("Main.kt")), ""),
        LanguageId::Kotlin
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("App.swift")), ""),
        LanguageId::Swift
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("init.lua")), ""),
        LanguageId::Lua
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("build.zig")), ""),
        LanguageId::Zig
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("index.php")), ""),
        LanguageId::Php
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("Main.scala")), ""),
        LanguageId::Scala
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("main.dart")), ""),
        LanguageId::Dart
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("mix.exs")), ""),
        LanguageId::Elixir
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("model.R")), ""),
        LanguageId::R
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("main.tf")), ""),
        LanguageId::Hcl
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("BasePass.usf")), ""),
        LanguageId::Shader
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("CMakeLists.txt")), ""),
        LanguageId::CMake
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("Makefile")), ""),
        LanguageId::Makefile
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("Dockerfile.dev")), ""),
        LanguageId::Dockerfile
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("api.proto")), ""),
        LanguageId::Protobuf
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("schema.graphql")), ""),
        LanguageId::GraphQl
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("build.cmd")), ""),
        LanguageId::Batch
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("fix.patch")), ""),
        LanguageId::DiffPatch
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("MyGame.uproject")), ""),
        LanguageId::Json
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("App.vue")), ""),
        LanguageId::Html
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("Page.svelte")), ""),
        LanguageId::Html
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("View.razor")), ""),
        LanguageId::Html
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("go.mod")), ""),
        LanguageId::IniConf
    );
}

#[test]
fn extend_and_shrink_selection_uses_ast() {
    let code = "fn calc() {\n    let myValue = \"hello world\";\n}\n";
    let buf = TextBuffer::from_str(BufferId(1), "a.rs", code);
    let snap = analyze_document(LanguageId::Rust, code, 0);
    // Caret on 'V' of `myValue`
    let pos = code.find("Value").unwrap();
    let mut carets = CaretSet::single(pos);

    assert!(extend_selection(&buf, &mut carets, &snap));
    let (s1, e1) = carets.primary().range();
    assert_eq!(&code[s1..e1], "Value"); // Subword first!

    assert!(extend_selection(&buf, &mut carets, &snap));
    let (s2, e2) = carets.primary().range();
    assert_eq!(&code[s2..e2], "myValue"); // Full identifier next!

    assert!(extend_selection(&buf, &mut carets, &snap));
    let (s3, e3) = carets.primary().range();
    assert!(e3 - s3 > e2 - s2); // Enclosing AST statement

    // Shrink back step-by-step
    assert!(shrink_selection(&mut carets));
    assert_eq!(carets.primary().range(), (s2, e2));
    assert!(shrink_selection(&mut carets));
    assert_eq!(carets.primary().range(), (s1, e1));
}

#[test]
fn smart_join_merges_strings() {
    let mut buf = TextBuffer::from_str(
        BufferId(1),
        "a.js",
        "const s = \"hello \" +\n    \"world\";",
    );
    let mut carets = CaretSet::single(0);
    assert!(smart_join_lines(
        &mut buf,
        &mut carets,
        LanguageId::JavaScript
    ));
    assert_eq!(buf.text(), "const s = \"hello world\";");
}

#[test]
fn native_json_formatters_preserve_order_and_minify() {
    let formatted = format_json("{\"z\":1,\"a\":2}", IndentStyle::Spaces(2)).unwrap();
    let z_pos = formatted.find("\"z\"").unwrap();
    let a_pos = formatted.find("\"a\"").unwrap();
    assert!(formatted.contains('\n'));
    assert!(z_pos < a_pos, "format_json must preserve key order");

    let minified = minify_json("{\n  \"z\": 1,\n  \"a\": 2\n}").unwrap();
    assert_eq!(minified, "{\"z\":1,\"a\":2}");

    // Sort JSON keys alphabetically
    let sorted =
        sort_json_keys_pretty("{\"z\":1,\"a\":{\"d\":2,\"b\":3}}", IndentStyle::Spaces(2)).unwrap();
    let a_pos = sorted.find("\"a\"").unwrap();
    let z_pos = sorted.find("\"z\"").unwrap();
    let b_pos = sorted.find("\"b\"").unwrap();
    let d_pos = sorted.find("\"d\"").unwrap();
    assert!(a_pos < z_pos && b_pos < d_pos);
}

#[test]
fn subword_fuzzy_and_workspace_file_index() {
    let m = fuzzy_match("UCR", "UserController.rb").unwrap();
    assert!(m.score > 0);
    assert_eq!(
        parse_goto_suffix("main.rs:42:10"),
        ("main.rs", Some(42), Some(10))
    );

    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("engine.rs");
    std::fs::write(&file, "pub struct TextCragEngine {}\n").unwrap();

    let idx = WorkspaceIndex::new();
    idx.rebuild_sync(tmp.path());
    assert_eq!(idx.file_count(), 1);
    let files = idx.search_files("eng", 10);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].0.file_name, "engine.rs");
}

#[test]
fn all_42_languages_produce_strictly_disjoint_spans_including_escaped_strings() {
    let escaped_samples = [
        "let s = \"a\\nb\";\n",
        "{\n  \"key\\n\": \"val\\t1\"\n}\n",
        "$(TARGET): dep\nFOO = \"bar:baz\"\n",
        "a,,c\n",
    ];
    for &lang in LanguageId::all() {
        for sample in escaped_samples {
            let snap = analyze_document(lang, sample, 1);
            for (line_idx, spans) in snap.lines.iter().enumerate() {
                assert!(
                    spans.iter().all(|s| s.start_col < s.end_col),
                    "Zero-length span for {lang:?} line {line_idx}: {spans:?}"
                );
                assert!(
                    spans.windows(2).all(|w| w[0].end_col <= w[1].start_col),
                    "Overlapping spans for {lang:?} line {line_idx}: {spans:?}"
                );
            }
        }
    }
    // Verify `token_at` resolves escape inside `"a\nb"` accurately
    let snap = analyze_document(LanguageId::Rust, "let s = \"a\\nb\";\n", 1);
    assert_eq!(snap.token_at(0, 8), TokenKind::String);
    assert_eq!(snap.token_at(0, 10), TokenKind::StringEscape);
    assert_eq!(snap.token_at(0, 12), TokenKind::String);
}
