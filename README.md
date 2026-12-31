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
  <a href="#install">Install</a> ·
  <a href="#what-you-get-out-of-the-box">Features</a> ·
  <a href="#cli-reference">CLI</a> ·
  <a href="#building-from-source">Build from Source</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

<p align="center">
  <img src="docs/screenshots/hero-editor-git-log.png" alt="TextCrag in Basalt Monolith showing project tree, syntax-highlighted Rust code, and the interactive Git Commit Graph" width="960">
</p>

---

## Built for Coding-Agent & Terminal Workflows

- **Review agent edits with precision:** Inspect working-tree diffs, browse an interactive Commit Graph, stage or commit individual lines and hunks, roll back gutter hunks, and resolve 3-way merge conflicts—or register it globally as `git difftool` / `git mergetool` with `textcrag --install-git-tools`.
- **Safe alongside external edits:** External-change conflict detection and explicit save by default keep open buffers predictable while coding agents or CLI tools modify files on disk.
- **Self-contained native binary:** A single Rust executable (`egui`/`eframe`) with bundled IBM Plex and Noto symbol/emoji fallback fonts plus syntax highlighting for 42 languages & formats—no Electron, no Node runtime, no heavy LSP/symbol indexing (lightweight file-path indexing only), and no plugin setup required.
- **Built for logs, JSON, and surgical tweaks:** Open multi-megabyte logs cleanly, tail and filter log lines on the fly, format/minify/sort JSON without losing key order or numeric precision, jump straight to `file:line:col`, and make fast multi-cursor edits.
- **Familiar and portable:** Pick a keymap preset on first launch (VS Code / Sublime Text style or Crag Classic for Windows/Linux/macOS), inherit `.editorconfig`, or drop a `textcrag.portable` file next to the binary for single-folder portability.

---

## Quick Start

### Install

- **Windows (x64 — pre-built binary):** Download the latest standalone ZIP from [GitHub Releases](https://github.com/nathanlrivera/TextCrag/releases), extract it, and run `textcrag.exe` (no installer or Visual C++ Redistributable required). Add the extracted folder to your `PATH` to launch `textcrag` from any terminal.
- **macOS (Apple Silicon — pre-built `.dmg`):** Download `TextCrag-<version>-macos-arm64.dmg` from [GitHub Releases](https://github.com/nathanlrivera/TextCrag/releases), open it, and drag `TextCrag.app` into `/Applications` (or `~/Applications`). Because the release bundle is ad-hoc signed (not Apple-notarized), clear the browser quarantine attribute before first launch:

  ```sh
  xattr -dr com.apple.quarantine /Applications/TextCrag.app
  ```

  *(Use `~/Applications/TextCrag.app` if you dragged the app into your user Applications folder. On macOS Sequoia (15+) and later, Gatekeeper blocks quarantined ad-hoc-signed apps—often reporting `"TextCrag" is damaged and can't be opened` or an unverified-developer warning—so clearing `com.apple.quarantine` via `xattr` is the most reliable way to launch; if macOS offers **Open Anyway** under **System Settings → Privacy & Security**, you can use that as well. To also launch `textcrag` from your terminal, symlink `/Applications/TextCrag.app/Contents/MacOS/textcrag` onto your `PATH`, e.g. `/opt/homebrew/bin/textcrag` or `/usr/local/bin/textcrag`.)*
- **Linux, Intel macOS, or any platform (from Git via Cargo):** Install straight into `~/.cargo/bin`:

  ```sh
  cargo install --git https://github.com/nathanlrivera/TextCrag.git textcrag --locked
  ```

  *(Requires Rust 1.98+ and the platform build tools listed under [Prerequisites](#prerequisites).)*

### First Commands to Try

```sh
textcrag .                         # Open a repo: project tree, Git status, commit graph & fuzzy nav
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
- **Standalone Diff & Merge Tool:** 2-way intra-line diff with hunk apply/rollback, visual side-by-side image diffing (with a `Visual` / `XML Diff` toggle for SVGs), and a dedicated 3-way merge conflict resolver—launchable directly from the CLI or via `git difftool` / `git mergetool`.
- **Git UI Integration:** Powered by your system `git` CLI (`git` on `PATH`), featuring an interactive Commit Graph lane layout with short commit hashes, per-file and directory commit history, Fetch/Pull/Push remote sync toolbars in the **Commit** and **Git Log** panes, status bar ahead/behind indicators, branch publishing (`-u`), `--tags` and `--force-with-lease` push options, full **Git Error** diagnostics, branch/stash workflows, inline blame, gutter-hunk rollback, partial line/hunk staging and committing, and collapsible directory grouping in the **Commit** pane.

<p align="center">
  <img src="docs/screenshots/diff-and-commit.png" alt="TextCrag side-by-side intra-line diff and Commit pane for partial hunk review" width="900">
</p>

### Fast Editing, Large Files, Markdown & Image Viewing
- **Built for Huge Files:** Rope-backed buffers (`ropey`) with buffered streaming file reads, viewport-only syntax highlighting above `2 MiB`, read-only hex preview for binary files, and automatic encoding detection/transcoding.
- **Native Offline Markdown Preview:** Toggle in-tab `Code` / `Split` / `Preview` modes (`Ctrl+Shift+V` / `Cmd+Shift+V`) with `pulldown-cmark` rendering, syntax-highlighted fenced code blocks across 42 languages, interactive undoable GFM task checkboxes, a virtualized Outline, two-way scroll sync, safe external link confirmation, and workspace-contained offline raster and SVG images.
- **Native Image & SVG Viewer:** View `PNG`, `JPEG`, `GIF` (animated), `WebP` (static/animated), `BMP`, `ICO`, `TIFF`, and `SVG` files natively with zoom/pan controls, transparency checkerboard, EXIF orientation support, animation playback, `Copy Image`, and interactive `Preview` / `Split` / `Code` modes for `.svg` editing.
- **42 Languages & Formats:** Syntax highlighting and code folding across 42 languages and formats (25 via Tree-sitter grammars, 17 via built-in pure-Rust structural highlighters including Plain Text / Log), multi-cursor editing, and enriched right-click context menus across editor and tool panes (path/line copying, OS file-manager reveal, and Open in Terminal).
- **Safe Alongside External Tools:** External-change conflict detection, explicit save by default (auto-save is opt-in), Hot-Exit session restore, and automatic `.editorconfig` inheritance.

### Search, Logs & JSON Wrangling
- **Surgical Find & Replace:** In-file regex search with **Preserve Case** replacement and **lexical context filtering** (restrict matches to comments, strings, or code), plus parallel project-wide Find & Replace in Files with file masks and **Search All** fuzzy navigation.
- **Dedicated Log Tools:** Non-destructive live regex **Log Filter** (with context lines and export to a new tab) plus live **Follow Log Tail** streaming for active logs.
- **Lossless JSON Tools:** Pretty-print, minify, and sort keys while preserving original key order (when formatting) and arbitrary numeric precision, plus JSON path inspection at the cursor.

<p align="center">
  <img src="docs/screenshots/log-filter-and-search.png" alt="TextCrag split view showing live regex Log Filter with context lines and Find and Replace with lexical context filtering" width="900">
</p>

### Themes, Keymaps & Portable Mode
- **Auto Mode & 4 Built-In Palettes:** **Auto (System)** (default — follows OS dark/light mode live across Windows, macOS, and Linux, pairing **Basalt Monolith** and **Limestone Light**), plus **Basalt Monolith**, **Graphite Slate**, **Limestone Light**, and **High Contrast**, paired with bundled IBM Plex Mono and IBM Plex Sans fonts (plus Noto symbol/emoji fallback fonts).
- **3 Keymap Presets:** **Standard (VS Code / Sublime Text style)** (default), **Crag Classic (Windows/Linux)**, and **Crag Classic (macOS)**, all customizable via user overrides.
- **Portable Mode:** Place a `textcrag.portable` marker file or a `portable_data/` directory next to the `textcrag` executable to keep configuration (`settings.toml`) and session state beside the binary. *(On macOS, avoid placing portable files inside a signed `TextCrag.app/Contents/MacOS/` bundle because modifying bundle contents invalidates its code signature; use standard macOS Application Support storage for signed `.app` bundles, or use a standalone binary / unsigned bundle if you need Portable Mode.)*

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

`diff` and `merge` open in ephemeral mode—leaving your saved settings and Hot-Exit session untouched—and `--install-git-tools` configures `mergetool.textcrag.trustExitCode = true` so `git mergetool` knows whether you saved or canceled a merge.

---

## Building from Source

### Prerequisites

- **Rust toolchain:** Stable Rust **1.98+** — install or update via [rustup](https://rustup.rs/) (`rustup update stable`).
- **Git CLI (optional at runtime):** `git` on `PATH` enables Git repository UI features; standalone file editing, 2-way diff, and 3-way merge work without `git`.
- **Platform build tools:**
  - **Windows:** [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the **Desktop development with C++** workload (provides `link.exe` and Windows SDK `rc.exe`). Builds from a local clone statically link the MSVC C runtime (`+crt-static` in `.cargo/config.toml`), so the compiled `textcrag.exe` needs no external Visual C++ Redistributable.
  - **macOS:** Xcode Command Line Tools (`xcode-select --install`).
  - **Linux:** A C compiler (`cc`), `pkg-config`, and GTK 3, X11/XCB, Wayland, `libxkbcommon`, and OpenGL development headers.

<details>
<summary>Linux (Debian/Ubuntu) apt packages</summary>

```sh
sudo apt-get update
sudo apt-get install -y \
  build-essential pkg-config libgtk-3-dev libxkbcommon-dev libwayland-dev \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libx11-dev libgl1-mesa-dev
```

</details>

### Build, Run & Install Locally

Clone the repository:

```sh
git clone https://github.com/nathanlrivera/TextCrag.git
cd TextCrag
```

Then choose how you want to run or install it:

- **Build and launch directly:**

  ```sh
  cargo run --release --locked -p textcrag
  ```

- **Build a standalone release binary** (written to `target/release/textcrag`, or `target/release/textcrag.exe` on Windows):

  ```sh
  cargo build --release --locked -p textcrag
  ```

- **Build a macOS `.app` bundle** (written to `target/macos/TextCrag.app`, ready to drag into `/Applications` or `~/Applications`):

  ```sh
  python3 scripts/build_macos_app.py
  ```

  *(Generates the macOS `TextCrag.icns` app icon, `Info.plist`, and ad-hoc code signature automatically. Pass `--install` to copy straight into `~/Applications`, `--dmg` to also produce a verified drag-to-Applications `.dmg`, or `--universal` to combine Apple Silicon + Intel builds via `lipo` — first install both Rust targets with `rustup target add aarch64-apple-darwin x86_64-apple-darwin`.)*

- **Install onto your `PATH`** (installs `textcrag` into `~/.cargo/bin`):

  ```sh
  cargo install --path crates/textcrag --locked
  ```

*(To run the workspace formatting, Clippy, and test suite, see [CONTRIBUTING.md](CONTRIBUTING.md#verification-checks).)*

<details>
<summary>Packaging release archives (maintainers &amp; redistributors)</summary>

`scripts/package_release.py` creates a Git source archive (`textcrag-<version>-src.zip`), a platform binary ZIP (`textcrag-<version>-<target>.zip`), and `SHA256SUMS.txt` in `target/release-dist/`. On macOS, `scripts/build_macos_app.py --release-notices --dmg` builds `TextCrag.app` (with third-party notices under `Contents/Resources/`) and `TextCrag-<version>-macos-<arch>.dmg` without writing `SHA256SUMS.txt` or a source ZIP (the GitHub Release workflow combines the Windows/source ZIPs and macOS DMG into one unified `SHA256SUMS.txt`).

**Additional packaging prerequisites:** Python 3 (`python` or `python3`), `git`, and the Cargo license-compliance tools (plus outbound HTTPS access so `cargo-about` can fetch checksum-pinned upstream license files):

```sh
cargo install --locked cargo-deny cargo-about
```

**Package for your current machine (recommended):**

```sh
cargo deny check advisories bans licenses sources
cargo build --release --locked -p textcrag
python scripts/package_release.py
```

*(On macOS and Linux, use `python3` if `python` is not aliased. The script automatically detects your host Rust target via `rustc -vV`.)*

**Package for a specific Rust target** (for example `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`, or `aarch64-apple-darwin` — pass the same target to both commands):

```sh
# Example: Windows x64 (binary ZIP + source ZIP + SHA256SUMS.txt)
cargo deny check advisories bans licenses sources
cargo build --release --locked --target x86_64-pc-windows-msvc -p textcrag
python scripts/package_release.py --target x86_64-pc-windows-msvc

# Example: macOS Apple Silicon (.app + verified drag-to-Applications .dmg with full release notices)
cargo deny check advisories bans licenses sources
MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --locked --target aarch64-apple-darwin -p textcrag
python3 scripts/build_macos_app.py --target aarch64-apple-darwin --skip-build --release-notices --dmg --out-dir target/release-dist
```

**Release binary packages bundle:**

- `textcrag` / `textcrag.exe` (at the archive root of binary ZIPs, or at `TextCrag.app/Contents/MacOS/textcrag` inside macOS `.app` / `.dmg` bundles)
- Under the ZIP root or `TextCrag.app/Contents/Resources/`:
  - `LICENSE` (TextCrag MIT License), `THIRD-PARTY-NOTICES.md`, and `TRADEMARKS.md`
  - `licenses/OFL-IBMPlex.txt` and `licenses/OFL-Noto.txt` (bundled font notices)
  - `licenses/highlight-queries-NOTICES.txt` (upstream MIT notices for adapted Tree-sitter highlight queries)
  - `licenses/THIRD-PARTY-LICENSES.html` (target-scoped dependency notices generated with `cargo-about --locked --fail`; `--universal` macOS builds ship per-target `THIRD-PARTY-LICENSES-aarch64-apple-darwin.html` and `THIRD-PARTY-LICENSES-x86_64-apple-darwin.html`)
  - `licenses/regex-syntax-UNICODE-LICENSE.txt` (`regex-syntax` Unicode Data Files notice)
  - `licenses/tree-sitter-ICU-LICENSE.txt` (Tree-sitter bundled Unicode/ICU lexer notice)
  - `licenses/rust/COPYRIGHT-library.html` and `licenses/rust/licenses/*.txt` (Rust standard-library notices from the exact toolchain used to build the binary)

Redistributors of TextCrag binaries must preserve TextCrag's MIT copyright and permission notice (`LICENSE`) and comply with all applicable third-party licenses (`THIRD-PARTY-NOTICES.md` and `licenses/`); keeping the official binary ZIP or macOS `.dmg` / `.app` bundle intact is recommended for convenience. [TRADEMARKS.md](TRADEMARKS.md) is the separate policy governing use of the TextCrag name, logo, and branding (and is not a condition of MIT redistribution).

</details>

---

## Workspace Architecture

| Crate | Responsibility |
| --- | --- |
| [`crates/crag-core`](crates/crag-core) | Rope VFS, multi-caret ops, undo/redo, `.editorconfig`, keymaps, config, and session state |
| [`crates/crag-lang`](crates/crag-lang) | Lightweight 42-language registry, comment/badge metadata, and syntax snapshot types (no Tree-sitter dependency) |
| [`crates/crag-syntax`](crates/crag-syntax) | Syntax highlighting (25 Tree-sitter grammars + 17 pure-Rust highlighters), JSON formatting, fuzzy matching, and file-path workspace index |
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
