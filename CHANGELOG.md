# Changelog

All notable changes to TextCrag will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.0.0] - 2026-12-06

### Added

- Initial MIT-licensed open-source release of **TextCrag** (`crag-core`, `crag-lang`, `crag-syntax`, `crag-search`, `crag-vcs`, and `textcrag`).
- Rope-backed text buffer (`ropey`) with buffered streaming large-file handling, encoding detection/transcoding, `.editorconfig` support, multi-caret editing, subword navigation, and undo/redo coalescing.
- Syntax highlighting and code folding for 42 languages & formats (25 via Tree-sitter `.scm` highlight queries in `crates/crag-syntax/queries/` and upstream grammar queries, 17 via built-in pure-Rust structural highlighters including Plain Text / Log), plus AST expand/shrink selection, smart join lines, and lossless JSON formatting.
- In-file regex/preserve-case/lexical-context search & replace, parallel project-wide Find & Replace in Files, Search All fuzzy navigation, and log filter.
- Integrated Git workflow via host system `git` CLI with interactive commit graph, partial hunk staging/committing, 2-way intra-line diff, 3-way merge conflict resolver, and `--install-git-tools` CLI registration.
- Four built-in themes (`Basalt Monolith`, `Graphite Slate`, `Limestone Light`, `High Contrast`), three keymap presets, and Portable Mode (`textcrag.portable` / `portable_data/`).
- CI license/source policy checks (`cargo-deny`) and target-scoped third-party license bundles for binary releases (`cargo-about`, SIL OFL font notices, adapted highlight query notices, `regex-syntax` Unicode Data Files notice, Tree-sitter Unicode/ICU notice, and Rust standard-library notices).
