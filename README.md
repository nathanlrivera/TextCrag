<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="crates/textcrag/assets/brand/logo-wordmark-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="crates/textcrag/assets/brand/logo-wordmark-light.svg">
    <img alt="TextCrag — Rock-solid text editing" src="crates/textcrag/assets/brand/logo-wordmark-dark.svg" width="440">
  </picture>
</p>

<p align="center">
  <strong>A fast, native Rust companion editor and Git diff/3-way merge tool for coding-agent workflows.</strong><br>
  Let your coding agent write the code. Reach for TextCrag to inspect files, review diffs, stage hunks, filter logs, and make surgical edits—without booting a heavy IDE.
</p>

<p align="center">
  <a href="https://github.com/nathanlrivera/TextCrag/actions/workflows/ci.yml">
    <img src="https://github.com/nathanlrivera/TextCrag/actions/workflows/ci.yml/badge.svg?branch=master" alt="CI">
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="License: MIT">
  </a>
</p>

<p align="center">
  <img src="docs/screenshots/hero-editor-git-log.png" alt="TextCrag in Basalt Monolith showing project tree, syntax-highlighted Rust code, and the interactive Git Commit Graph" width="960">
</p>

---

## Built for Coding-Agent & Terminal Workflows

- **Review agent edits with precision:** Inspect working-tree diffs, browse an interactive Commit Graph, stage or commit individual lines and hunks, roll back gutter hunks, and resolve 3-way merge conflicts—or register it globally as `git difftool` / `git mergetool` with `textcrag --install-git-tools`.
- **Safe alongside external edits:** External-change conflict detection and explicit save by default keep open buffers predictable while coding agents or CLI tools modify files on disk.
- **Self-contained native binary:** A single native Rust binary (`egui`/`eframe`) with statically bundled IBM Plex + Noto symbol/emoji fallback fonts and syntax support for 42 languages & formats (25 Tree-sitter grammars plus 17 built-in pure-Rust structural highlighters)—no Electron, no Node runtime, no heavy symbol/LSP indexing (lightweight file-path indexing only), and no plugin setup required.
- **Built for logs, JSON, and surgical tweaks:** Open multi-megabyte logs cleanly, filter log lines on the fly, format/minify/sort JSON without losing key order or numeric precision, jump straight to `file:line:col`, and run multi-cursor or AST-aware edits.
- **Familiar and portable:** Pick a keymap preset on first launch (VS Code / Sublime Text style or Crag Classic for Windows/Linux/macOS), inherit `.editorconfig`, or drop a `textcrag.portable` file next to the binary for single-folder portability.

---

## Try It in 30 Seconds

### Install

- **Windows (x64):** Download the pre-built standalone ZIP from [GitHub Releases](https://github.com/nathanlrivera/TextCrag/releases) (pre-built release binaries are currently published for Windows x64).
- **Linux, macOS, or Windows (from Git via Cargo):**

  ```sh
  cargo install --git https://github.com/nathanlrivera/TextCrag.git textcrag --locked
  ```

  *(Linux users: install the GUI development headers listed under [Prerequisites](#prerequisites) before building.)*

### First Commands to Try

```sh
textcrag .                         # Open a repo: project tree, git status, commit graph & fuzzy nav
textcrag path/to/file.rs:42        # Jump straight to a file:line from terminal or agent output
textcrag diff before.txt after.txt # Launch a standalone 2-way intra-line diff
textcrag --install-git-tools       # Register globally as git difftool & mergetool
```

---

## In Action

<p align="center">
  <img src="docs/screenshots/workflow-demo.gif" alt="TextCrag workflow demo: Commit pane, side-by-side and unified diff, 3-way merge conflict resolver, Search All fuzzy jump, and live Log Filter" width="960"><br>
  <sub>Commit pane → side-by-side &amp; unified intra-line diff → 3-way merge resolution → Search All → live Log Filter</sub>
</p>

---

## What You Get Out of the Box

### Git, Diff & 3-Way Merge
- **Standalone Diff & Merge Tool:** 2-way intra-line diff with hunk apply/rollback and a dedicated 3-way merge conflict resolver—launchable directly from the CLI or via `git difftool` / `git mergetool`.
- **Git UI Integration:** Powered by your system `git` CLI (`git` on `PATH`), featuring an interactive Commit Graph lane layout, branch/stash workflows, inline blame, gutter-hunk rollback, and partial line/hunk staging and committing.

<p align="center">
  <img src="docs/screenshots/diff-and-commit.png" alt="TextCrag side-by-side intra-line diff and Commit pane for partial hunk review" width="900">
</p>

### Fast Editing & Large Files
- **Built for Huge Files:** Rope-backed buffers (`ropey`) with buffered streaming file reads, viewport-only syntax highlighting above `2 MB`, and encoding detection/transcoding.
- **42 Languages & Formats:** Syntax highlighting and code folding across 42 languages and formats (25 via Tree-sitter grammars, 17 via built-in pure-Rust structural highlighters including Plain Text / Log), plus multi-cursor editing, subword navigation, AST-aware Expand/Shrink Selection, and Smart Join Lines.
- **Safe Alongside External Tools:** External-change conflict detection, explicit save by default (auto-save is opt-in), and automatic `.editorconfig` inheritance.

### Search, Logs & JSON Wrangling
- **Surgical Find & Replace:** In-file regex search with **Preserve Case** replacement and **lexical context filtering** (restrict matches to comments, strings, or code), plus parallel project-wide Find & Replace in Files with file masks and Search All fuzzy navigation.
- **Dedicated Log Filter:** Filter noisy log files rapidly without mutating the source buffer.
- **Lossless JSON Tools:** Pretty-print, minify, and sort keys while preserving original key order (when formatting) and arbitrary numeric precision, plus JSON path inspection at the cursor.

<p align="center">
  <img src="docs/screenshots/log-filter-and-search.png" alt="TextCrag split view showing live regex Log Filter with context lines and Find and Replace with lexical context filtering" width="900">
</p>

### Themes, Keymaps & Portable Mode
- **4 Built-In Palettes:** **Basalt Monolith** (default), **Graphite Slate**, **Limestone Light**, and **High Contrast**, paired with bundled IBM Plex Mono and IBM Plex Sans fonts (plus Noto symbol/emoji fallback fonts).
- **3 Keymap Presets:** **Standard (VS Code / Sublime Text style)**, **Crag Classic (Windows/Linux)**, and **Crag Classic (macOS)**, all customizable via user overrides.
- **Portable Mode:** Place a `textcrag.portable` marker file or a `portable_data/` directory next to the `textcrag` executable to keep configuration and session state beside the binary.

---

## CLI Reference

```text
textcrag [PATH[:LINE[:COL]]...]                    Open file(s), directory, or project at line/column
textcrag -- <PATH[:LINE[:COL]]...>                 Treat all following arguments as paths
textcrag diff <LOCAL> <REMOTE>                     Open 2-way diff view (also: --diff, -d)
textcrag merge <BASE> <LOCAL> <REMOTE> <MERGED>    Open 3-way merge resolver (also: --merge, -m)
textcrag --install-git-tools                       Register TextCrag as global git difftool & mergetool
textcrag --uninstall-git-tools                     Remove TextCrag global git difftool & mergetool config
textcrag --self-test                               Run headless UI/layout self-test diagnostics
textcrag --version                                 Print version (also: -V)
textcrag --help                                    Print CLI usage help (also: -h)
```

---

## Building from Source

### Prerequisites

- **Rust toolchain:** Stable (Rust 1.98+, `edition = "2021"`).
- **Git CLI (runtime, optional):** `git` on `PATH` for Git repository UI features (standalone file editing, 2-way diff, and 3-way merge work without `git`).
- **Windows (MSVC):** Visual Studio Build Tools with C++ (`link.exe` and Windows SDK `rc.exe` for application resources). Standalone builds statically link the MSVC C runtime (`+crt-static` in `.cargo/config.toml`).
- **macOS:** Xcode Command Line Tools (`xcode-select --install`).
- **Linux:** C compiler (`cc`) and X11/Wayland/GTK development headers.

<details>
<summary>Linux (Debian/Ubuntu) apt packages</summary>

```sh
sudo apt-get update
sudo apt-get install -y \
  pkg-config libgtk-3-dev libxkbcommon-dev libwayland-dev \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libx11-dev libgl1-mesa-dev
```

</details>

### Build & Run

```sh
git clone https://github.com/nathanlrivera/TextCrag.git
cd TextCrag
cargo build --release --locked -p textcrag
cargo run --release --locked -p textcrag
```

<details>
<summary>Packaging release archives (maintainers &amp; redistributors)</summary>

`scripts/package_release.py` builds a Git source archive (`textcrag-<version>-src.zip`), a target-specific binary ZIP (`textcrag-<version>-<target>.zip`), and `SHA256SUMS.txt`. The binary ZIP bundles:

- `textcrag` / `textcrag.exe`
- `LICENSE` (TextCrag MIT License), `THIRD-PARTY-NOTICES.md`, and `TRADEMARKS.md`
- `licenses/OFL-IBMPlex.txt` and `licenses/OFL-Noto.txt` (bundled font notices)
- `licenses/highlight-queries-NOTICES.txt` (upstream MIT notices for adapted Tree-sitter highlight queries)
- `licenses/THIRD-PARTY-LICENSES.html` (target-scoped dependency notices generated with `cargo-about --locked --fail`)
- `licenses/regex-syntax-UNICODE-LICENSE.txt` (`regex-syntax` Unicode Data Files notice)
- `licenses/tree-sitter-ICU-LICENSE.txt` (Tree-sitter bundled Unicode/ICU lexer notice)
- `licenses/rust/COPYRIGHT-library.html` and `licenses/rust/licenses/*.txt` (Rust standard-library notices from the exact toolchain used to build the binary)

Redistributors of TextCrag binaries must preserve TextCrag's MIT copyright and permission notice (`LICENSE`) and comply with all applicable third-party licenses (`THIRD-PARTY-NOTICES.md` and `licenses/`); keeping the official ZIP intact is recommended for convenience. [TRADEMARKS.md](TRADEMARKS.md) is the separate policy governing use of the TextCrag name, logo, and branding (and is not a condition of MIT redistribution).

To package for a specific target `<triple>` (or omit `--target <triple>` from both `cargo build` and `package_release.py` to target the host platform):

```sh
cargo deny check licenses sources
cargo build --release --locked --target <triple> -p textcrag
python scripts/package_release.py --target <triple>
```

</details>

---

## Workspace Architecture

| Crate | Responsibility |
| --- | --- |
| [`crates/crag-core`](crates/crag-core) | Rope VFS, multi-caret ops, subword navigation, undo/redo, `.editorconfig`, keymaps, config, and session state |
| [`crates/crag-lang`](crates/crag-lang) | Lightweight 42-language registry, comment/badge metadata, and syntax snapshot types (no Tree-sitter dependency) |
| [`crates/crag-syntax`](crates/crag-syntax) | Syntax highlighting for 42 languages & formats (25 Tree-sitter grammars, 17 built-in pure-Rust structural highlighters), AST actions, JSON formatting, fuzzy matching, lightweight file-path workspace index |
| [`crates/crag-search`](crates/crag-search) | In-file search/replace, parallel multi-file search/replace, and log filtering |
| [`crates/crag-vcs`](crates/crag-vcs) | System `git` CLI workspace ops, commit graph layout, 2-way intra-line diff, and 3-way merge engine |
| [`crates/textcrag`](crates/textcrag) | Desktop `egui`/`eframe` UI, tool windows, popups, themes, branding, and CLI entry point |

---

## Project Policies & Legal

TextCrag is an MIT-licensed solo project. Pull requests are not currently accepted, but bug reports and feature requests are welcome via [GitHub Issues](https://github.com/nathanlrivera/TextCrag/issues).

- [Contribution Policy](CONTRIBUTING.md) · [Security Policy](SECURITY.md) · [Trademark Policy](TRADEMARKS.md) · [Changelog](CHANGELOG.md)
- [MIT License](LICENSE) · [Third-Party Notices](THIRD-PARTY-NOTICES.md) (including bundled SIL OFL 1.1 fonts, dependency notices, and Rust standard-library notices)
- **Privacy:** TextCrag has no telemetry and makes no network connections of its own; Git push, pull, and fetch run your system `git`.

### Trademarks

"TextCrag" and the TextCrag logo are trademarks of Nathan Rivera (see [TRADEMARKS.md](TRADEMARKS.md)).

Visual Studio and Visual Studio Code are trademarks of Microsoft Corporation. Sublime Text is a trademark of Sublime HQ Pty Ltd. IBM Plex is a trademark of International Business Machines Corporation. Git and the Git logo are trademarks of Software Freedom Conservancy, Inc. Windows is a trademark of Microsoft Corporation; macOS is a trademark of Apple Inc.; Linux® is the registered trademark of Linus Torvalds. Third-party names are used only to describe compatibility, bundled fonts, build prerequisites, or keybinding style. TextCrag is an independent project and is not affiliated with, sponsored by, or endorsed by any of these trademark owners.
