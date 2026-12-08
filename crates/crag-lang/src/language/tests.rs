use super::*;

#[test]
fn all_variants_have_display_name_badge_and_comments() {
    let all = LanguageId::all();
    assert_eq!(all.len(), 42);
    for &lang in all {
        assert!(!lang.display_name().is_empty(), "{lang:?}");
        assert_eq!(
            LanguageId::from_display_name(lang.display_name()),
            Some(lang),
            "display_name roundtrip failed for {lang:?}"
        );
        let badge = lang.badge();
        assert!(!badge.tag.is_empty(), "{lang:?}");
        if lang == LanguageId::Json {
            assert_eq!(lang.comments().line, "", "{lang:?}");
        } else {
            assert!(!lang.comments().line.is_empty(), "{lang:?}");
        }
    }
    assert_eq!(
        LanguageId::from_display_name("rust"),
        Some(LanguageId::Rust)
    );
    assert_eq!(LanguageId::from_display_name("nonexistent_lang"), None);
    assert_ne!(
        LanguageId::Tsx.badge().tag,
        LanguageId::PlainLog.badge().tag
    );
    // Spot-check comment tokens across every comment-style group
    assert_eq!(LanguageId::Rust.comments().line, "//");
    assert_eq!(LanguageId::Css.comments().line, "/*");
    assert_eq!(LanguageId::Json.comments().line, "");
    assert_eq!(LanguageId::Lua.comments().line, "--");
    assert_eq!(LanguageId::Sql.comments().line, "--");
    assert_eq!(LanguageId::Python.comments().line, "#");
    assert_eq!(LanguageId::Batch.comments().line, "REM ");
    assert_eq!(LanguageId::Html.comments().line, "<!--");
    assert_eq!(LanguageId::Xml.comments().line, "<!--");
    assert_eq!(LanguageId::Markdown.comments().line, "<!--");
    assert_eq!(LanguageId::IniConf.comments().line, ";");
}

#[test]
fn from_fence_tag_covers_all_aliases_and_unknown() {
    let cases: &[(&str, LanguageId)] = &[
        ("rs", LanguageId::Rust),
        ("Rust", LanguageId::Rust),
        ("cs", LanguageId::CSharp),
        ("c#", LanguageId::CSharp),
        ("c", LanguageId::C),
        ("cpp", LanguageId::Cpp),
        ("c++", LanguageId::Cpp),
        ("go", LanguageId::Go),
        ("golang", LanguageId::Go),
        ("java", LanguageId::Java),
        ("kt", LanguageId::Kotlin),
        ("kotlin", LanguageId::Kotlin),
        ("swift", LanguageId::Swift),
        ("scala", LanguageId::Scala),
        ("sbt", LanguageId::Scala),
        ("dart", LanguageId::Dart),
        ("py", LanguageId::Python),
        ("starlark", LanguageId::Python),
        ("rb", LanguageId::Ruby),
        ("js", LanguageId::JavaScript),
        ("jsx", LanguageId::JavaScript),
        ("ts", LanguageId::TypeScript),
        ("tsx", LanguageId::Tsx),
        ("php", LanguageId::Php),
        ("lua", LanguageId::Lua),
        ("luau", LanguageId::Lua),
        ("zig", LanguageId::Zig),
        ("ex", LanguageId::Elixir),
        ("elixir", LanguageId::Elixir),
        ("r", LanguageId::R),
        ("hcl", LanguageId::Hcl),
        ("terraform", LanguageId::Hcl),
        ("html", LanguageId::Html),
        ("vue", LanguageId::Html),
        ("css", LanguageId::Css),
        ("scss", LanguageId::Css),
        ("sql", LanguageId::Sql),
        ("postgres", LanguageId::Sql),
        ("hlsl", LanguageId::Shader),
        ("wgsl", LanguageId::Shader),
        ("cmake", LanguageId::CMake),
        ("make", LanguageId::Makefile),
        ("dockerfile", LanguageId::Dockerfile),
        ("proto", LanguageId::Protobuf),
        ("gql", LanguageId::GraphQl),
        ("bat", LanguageId::Batch),
        ("diff", LanguageId::DiffPatch),
        ("md", LanguageId::Markdown),
        ("xml", LanguageId::Xml),
        ("svg", LanguageId::Xml),
        ("json", LanguageId::Json),
        ("jsonc", LanguageId::Json),
        ("yml", LanguageId::Yaml),
        ("toml", LanguageId::Toml),
        ("sh", LanguageId::Bash),
        ("bash", LanguageId::Bash),
        ("ps1", LanguageId::PowerShell),
        ("pwsh", LanguageId::PowerShell),
        ("ini", LanguageId::IniConf),
        ("env", LanguageId::IniConf),
        ("mjs", LanguageId::JavaScript),
        ("cts", LanguageId::TypeScript),
        ("mdx", LanguageId::Markdown),
        ("jsonl", LanguageId::Json),
        ("tfvars", LanguageId::Hcl),
        ("ksh", LanguageId::Bash),
        ("psm1", LanguageId::PowerShell),
        ("heex", LanguageId::Elixir),
        ("plist", LanguageId::Xml),
        ("csv", LanguageId::Csv),
        ("tsv", LanguageId::Csv),
    ];
    for &(tag, expected) in cases {
        assert_eq!(LanguageId::from_fence_tag(tag), Some(expected), "tag={tag}");
    }
    assert_eq!(LanguageId::from_fence_tag("  unknown_xyz  "), None);
}

#[test]
fn detect_covers_exact_filenames_prefixes_extensions_shebangs_and_headers() {
    // Exact filenames & prefix patterns
    let exact_names: &[(&str, LanguageId)] = &[
        ("Gemfile", LanguageId::Ruby),
        ("Rakefile", LanguageId::Ruby),
        ("CMakeLists.txt", LanguageId::CMake),
        ("Makefile", LanguageId::Makefile),
        ("GNUmakefile", LanguageId::Makefile),
        ("justfile", LanguageId::Makefile),
        ("Dockerfile", LanguageId::Dockerfile),
        ("Containerfile", LanguageId::Dockerfile),
        ("Dockerfile.prod", LanguageId::Dockerfile),
        ("Containerfile.dev", LanguageId::Dockerfile),
        ("SConstruct", LanguageId::Python),
        ("BUILD.bazel", LanguageId::Python),
        ("Pipfile", LanguageId::Python),
        (".bashrc", LanguageId::Bash),
        (".zshrc", LanguageId::Bash),
        ("go.mod", LanguageId::IniConf),
        (".gitignore", LanguageId::IniConf),
        (".env", LanguageId::IniConf),
        (".env.local", LanguageId::IniConf),
        ("tsconfig.json", LanguageId::Json),
        (".prettierrc", LanguageId::Json),
        ("Cargo.lock", LanguageId::Toml),
    ];
    for &(name, expected) in exact_names {
        assert_eq!(
            LanguageId::detect(Some(Path::new(name)), ""),
            expected,
            "name={name}"
        );
    }

    // All extension groups
    let extensions: &[(&str, LanguageId)] = &[
        ("a.rs", LanguageId::Rust),
        ("a.cs", LanguageId::CSharp),
        ("a.c", LanguageId::C),
        ("a.h", LanguageId::C),
        ("a.cpp", LanguageId::Cpp),
        ("a.hpp", LanguageId::Cpp),
        ("a.go", LanguageId::Go),
        ("a.java", LanguageId::Java),
        ("a.kt", LanguageId::Kotlin),
        ("a.swift", LanguageId::Swift),
        ("a.scala", LanguageId::Scala),
        ("a.dart", LanguageId::Dart),
        ("a.py", LanguageId::Python),
        ("a.rb", LanguageId::Ruby),
        ("a.js", LanguageId::JavaScript),
        ("a.ts", LanguageId::TypeScript),
        ("a.tsx", LanguageId::Tsx),
        ("a.php", LanguageId::Php),
        ("a.lua", LanguageId::Lua),
        ("a.zig", LanguageId::Zig),
        ("a.ex", LanguageId::Elixir),
        ("a.r", LanguageId::R),
        ("a.tf", LanguageId::Hcl),
        ("a.html", LanguageId::Html),
        ("a.css", LanguageId::Css),
        ("a.sql", LanguageId::Sql),
        ("a.wgsl", LanguageId::Shader),
        ("a.cmake", LanguageId::CMake),
        ("a.mk", LanguageId::Makefile),
        ("a.dockerfile", LanguageId::Dockerfile),
        ("a.proto", LanguageId::Protobuf),
        ("a.graphql", LanguageId::GraphQl),
        ("a.bat", LanguageId::Batch),
        ("a.diff", LanguageId::DiffPatch),
        ("a.md", LanguageId::Markdown),
        ("a.xml", LanguageId::Xml),
        ("a.json", LanguageId::Json),
        ("a.yaml", LanguageId::Yaml),
        ("a.toml", LanguageId::Toml),
        ("a.sh", LanguageId::Bash),
        ("a.ps1", LanguageId::PowerShell),
        ("a.ini", LanguageId::IniConf),
        ("a.csv", LanguageId::Csv),
        ("a.log", LanguageId::PlainLog),
    ];
    for &(file, expected) in extensions {
        assert_eq!(
            LanguageId::detect(Some(Path::new(file)), ""),
            expected,
            "file={file}"
        );
    }

    // Shebangs, headers, and fallback
    let headers: &[(&str, LanguageId)] = &[
        ("#!/usr/bin/env python3", LanguageId::Python),
        ("#!/usr/bin/env uv run", LanguageId::Python),
        ("#!/usr/bin/env ruby", LanguageId::Ruby),
        ("#!/usr/bin/env node", LanguageId::JavaScript),
        ("#!/usr/bin/env pwsh", LanguageId::PowerShell),
        ("#!/usr/bin/env lua", LanguageId::Lua),
        ("#!/usr/bin/env php", LanguageId::Php),
        ("#!/usr/bin/env elixir", LanguageId::Elixir),
        ("#!/usr/bin/env Rscript", LanguageId::R),
        ("#!/bin/bash", LanguageId::Bash),
        ("<?xml version=\"1.0\"?>", LanguageId::Xml),
        ("<?php echo 1;", LanguageId::Php),
        ("diff --git a/x b/x", LanguageId::DiffPatch),
        ("plain line without hints", LanguageId::PlainLog),
        ("#!/usr/bin/env unknown_interp", LanguageId::PlainLog),
    ];
    for &(line, expected) in headers {
        assert_eq!(LanguageId::detect(None, line), expected, "line={line}");
    }
    assert_eq!(
        LanguageId::detect(Some(Path::new("no_ext_unknown")), ""),
        LanguageId::PlainLog
    );
}

#[test]
fn shebang_detection_parses_interpreter_basename_without_substring_false_positives() {
    assert_eq!(
        LanguageId::detect(None, "#!/home/luvr/bin/bash"),
        LanguageId::Bash
    );
    assert_eq!(
        LanguageId::detect(None, "#!/home/josh/bin/perl"),
        LanguageId::PlainLog
    );
    assert_eq!(
        LanguageId::detect(None, "#!/usr/bin/env uv run"),
        LanguageId::Python
    );
    assert_eq!(
        LanguageId::detect(None, "#!/usr/bin/env -S uv run --script"),
        LanguageId::Python
    );
    assert_eq!(
        LanguageId::detect(None, "#!/usr/bin/env VAR=1 python3.12"),
        LanguageId::Python
    );
}
