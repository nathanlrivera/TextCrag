# Changelog

All notable changes to TextCrag will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.6.0] - 2026-12-31

Collapsible directory grouping with tri-state folder checkboxes in the **Commit** pane, plus Tree-sitter grammar and D-Bus security dependency updates.

### Added

- **Commit Pane Directory Grouping:** Added a **Group by Directory** view mode to the **Commit** panel (`Alt+2` / `Ctrl+K`), accessible from the Commit panel header **Options** gear menu and **Settings → Appearance** (`commit_group_by_directory`). Groups **Tracked Changes** and **Untracked Files** independently into virtualized, collapsible directory trees with single-child folder chain compaction (e.g., `crates/textcrag/src`), tri-state directory checkboxes across nested and collapsed subtrees, full tree keyboard navigation (`ArrowUp`/`ArrowDown`/`ArrowLeft`/`ArrowRight`/`Space`/`Enter`), and directory context menu actions (`Expand`/`Collapse`, `Expand All`/`Collapse All`, `Check`/`Uncheck Directory`, `Show History`, path copying, and Project/OS reveal).

### Changed

- **Updated Tree-sitter Grammars:** Updated `tree-sitter-c-sharp` (`0.24.0` → `0.25.1`) and `tree-sitter-scala` (`0.26.14` → `0.26.15`).

### Fixed

- **Linux D-Bus Transitive Dependency Advisories:** Updated `zbus` / `zbus_macros` (`5.19.0` → `5.19.2`), `zvariant` (`5.15.1` → `5.15.2`), and `zvariant_utils` (`4.2.0` → `4.2.1`) to resolve `RUSTSEC-2026-0724`, `RUSTSEC-2026-0740`, and `RUSTSEC-2026-0741` (transitive via `dark-light` on Linux).

## [1.5.1] - 2026-12-24

Bug-fix release resolving vertical UI clipping across toolbars, inline diff editing, and Git dialogs.

### Fixed

- **Git Log & History Toolbar Clipping:** Sized Git Log filter and Path History toolbar rows from resolved font metrics, button padding, and input margins so `Branch:` dropdowns and `Search`/`User`/`Path` text inputs never clip their bottom borders across UI font sizes (11–24pt), fractional DPI scales, and responsive breakpoints.
- **Image Viewer, Markdown & Diff Clipping:** Increased Image Viewer / SVG header bar and Markdown fenced code-block header heights so right-aligned `compact_button` controls never clip at smaller UI font sizes, and adjusted Unified Diff inline `TextEdit` sizing and vertical glyph clip slack so borders and text descenders stay unclipped inside diff rows.
- **Git Push & Stash Modal Footer Layout:** Bounded `Push Commits` and `Stash` (unstash mode) modal heights and dynamically sized their inner scroll areas so option checkboxes and footer action buttons remain visible and unclipped at large UI fonts (18–24pt) and short viewports.
- **Follow-Tail Test Isolation:** Isolated follow-tail test state from prior tailed buffers to prevent cross-test interference.

## [1.5.0] - 2026-12-20

Native offline Markdown preview (`Code` / `Split` / `Preview`), cross-platform **Auto (System)** dark/light theme mode, Git remote sync toolbars with ahead/behind status indicators, branch publishing, push options, and full **Git Error** diagnostics, enriched right-click context menus across editor and tool panes, supply-chain hardening, and major dependency upgrades.

### Added

- **Native Offline Markdown Preview:** Added in-tab `Code` | `Split` | `Preview` Markdown rendering (`Ctrl+Shift+V` / `Cmd+Shift+V`, with native macOS menu integration) powered by `pulldown-cmark` and `crag-syntax` highlighting across 42 languages for fenced code blocks, offline local raster and SVG image decoding with strict workspace containment, interactive undoable GFM task checkboxes, virtualized Outline and viewport culling, two-way wrap/fold-aware scroll sync, and safe external link confirmation.
- **Cross-Platform Auto (System) Dark/Light Theme Mode:** Added **Auto (System)** as the new default theme mode backed by `dark-light`, watching OS dark/light preference changes live across Windows, macOS, and Linux and pairing **Basalt Monolith** with **Limestone Light**.
- **Git Remote Sync Toolbar, Ahead/Behind Indicators & Push Workflow:** Added `Fetch`, `Pull`, and `Push` toolbar actions to the **Commit** and **Git Log** panes (with adaptive layout, narrow-width scrolling, keyboard focus rings, and bounded virtualized branch selectors), compact ahead/behind indicators in the status bar, untracked local branch publishing (`-u`) to `origin/<branch>`, `--tags` and safe `--force-with-lease` push options (reset whenever the **Push** dialog closes), a single in-flight Git network operation guard, and a dismissible **Git Error** modal displaying full multi-line Git CLI failures.
- **Enriched Right-Click Context Menus & OS Shell Actions:** Added cross-platform path copying (`Absolute`, `Relative`, `File Name`, `Path:Line`), OS file-manager reveal, **Open in Terminal**, directory-scoped Find/Replace, split open, side tab close, and **Reopen Closed Tab** actions, and upgraded context menus across the **Project Tree**, **Editor Tab Bar**, **Editor Viewport** and gutters, **Breadcrumb Navigation Bar**, **Commit** pane, **Find Results**, **Git Log** and **Path History**, **Image Viewer**, and **Markdown Preview**.

### Changed

- **Supply-Chain & Dependency Hardening:** Added a 7-day Cargo publish-age cooldown in `.cargo/config.toml`, Dependabot cooldowns and a `tree-sitter` dependency group, SHA-pinned GitHub Actions, a weekly RustSec advisory CI schedule, `actions/attest` build provenance attestations in `.github/workflows/release.yml`, `cargo-deny` advisories/bans checks with `yanked = "deny"`, and updated `about.toml` and `THIRD-PARTY-NOTICES.md`.
- **Major Dependency Upgrades:** Upgraded `egui` / `eframe` (`0.31.1` → `0.38.1`), `tree-sitter` (`0.25.10` → `0.27.3`), `tree-sitter-c` (`0.23.4` → `0.24.2`), `tree-sitter-css` (`0.23.2` → `0.25.0`), `tree-sitter-go` (`0.23.4` → `0.25.0`), `tree-sitter-php` (`0.23.11` → `0.25.2`), `resvg` (`0.47.0` → `0.51.0`), `notify` (`8.2.2` → `9.0.1`), `similar` (`2.7.0` → `3.3.0`), `rfd` (`0.15.4` → `0.18.0`), and `fontdb` (`0.23.0` → `0.24.0`), and added `pulldown-cmark` (`0.13.6`) and `dark-light` (`3.0.0`).

### Fixed

- **Git Repo Safety, Amend Isolation & Push Validation:** Pinned `--git-dir` / `--work-tree` and guarded branch/tag mutations against removed nested repositories falling through to parent repos; added generation-tracked push preview validation with fail-closed confirmation, NUL-delimited effective push URL verification, credential redaction, and close/detach destination resets; pinned **Amend** target OIDs with isolated commondir gitdir execution and atomic `update-ref` CAS; and suppressed focused non-text widget shortcut double-dispatch on mapped/default `Enter` and `Space` chords.
- **Cross-Platform Path, Shortcut & Async Image Hardening:** Fixed drive-root path normalization and non-Windows Clippy parity, kept `Ctrl/Cmd+Shift+V` clipboard-chord normalization working across `egui-winit`, migrated SVG font loading to `resvg::usvg::fontdb`, and stabilized async Markdown image cache tests.

## [1.4.1] - 2026-12-11

Maintenance release updating Rust crate dependencies and GitHub Actions release workflow actions.

### Changed

- **Updated Rust Dependencies:** Updated `parking_lot` (`0.12.5` → `0.13.0`), `serde_json` (`1.0.154` → `1.0.157`), `tree-sitter-python` (`0.23.6` → `0.25.0`), `tree-sitter-bash` (`0.23.3` → `0.25.1`), and `tree-sitter-rust` (`0.23.3` → `0.24.2`).
- **Updated Release Workflow Actions:** Updated `actions/upload-artifact` (`v4` → `v7`) and `actions/download-artifact` (`v4` → `v8`) in `.github/workflows/release.yml`.

## [1.4.0] - 2026-12-09

Native pure-Rust image viewing across 8 formats (including animated GIF/WebP playback and interactive `Preview` / `Split` / `Code` SVG editing modes), visual side-by-side image diffs across Git and standalone compare workflows, and security, format-sniffing, and performance hardening.

### Added

- **Native Image Viewer & Animated Playback:** Added a native pure-Rust viewer for `PNG`, `JPEG`, `GIF`, `WebP`, `BMP`, `ICO`, `TIFF`, and `SVG` with a transparency checkerboard backdrop, shrink-to-fit and cursor-anchored zoom, click-drag panning, nearest-neighbor magnification above 100%, EXIF orientation handling, animated GIF/WebP playback controls, image metadata in the status bar, `Copy Image` (`Ctrl+C` / `Cmd+C`), and corrupt-image Hex/Text fallback with one-click return.
- **Interactive SVG Preview, Split & Code Modes:** Added dedicated `Preview`, `Split` (live XML editing alongside debounced re-rasterization), and `Code` modes for `.svg` files with quantized zoom-aware crisp re-rasterization and automatic switch to `Code` on line-jump or Find/Goto Line actions.
- **Visual Side-by-Side Image Diffs & Binary Git Plumbing:** Added synchronized zoom, pan, and animation playback with dimension and byte-size deltas across Git `HEAD vs Working`, commit diffs, Git History comparisons, file-to-file / file-to-editor diffs, and CLI `textcrag diff`, plus a `[Visual | XML Diff]` toggle for SVG diffs and binary-safe `HEAD`/commit blob reading in `crag-vcs`.

### Fixed

- **Image Security, Format Sniffing & Diff Lifecycle Hardening:** Enforced strict dimension, pixel, file-size, and animation-frame bounds, safe relative-only SVG `<image>` href containment, strict XML prolog and BMP/ICO header sniffing (preventing HTML/Markdown files with inline `<svg>` or `"BM"` text from being misclassified as image diffs), off-thread `HEAD` raster diff refreshes, per-view bounded GPU texture caching keyed by monotonic asset IDs, pure-preview action guards, and narrow-pane UI clipping fixes.

## [1.3.0] - 2026-12-09

Per-file and directory Git commit history tabs, Commit Hash column in Git Log and History, Win32 multi-monitor DPI drag stability fixes, and streamlined editing with subword navigation, Expand/Shrink Selection, and Smart Join Lines removed.

### Added

- **Git File & Directory Commit History:** Added closable per-file and per-directory **History** sub-tabs inside the **Git** tool window (`Alt+3`), accessible from the Project Tree, editor tab bar, editor context menu, and **Git → Show History**, with optional `--follow` rename tracking, branch scope filtering (`HEAD`, `All`, or specific branch), paginated loading, commit-graph lanes, two-commit comparison, and target-highlighted commit details.
- **Commit Hash Column in Git Log & History:** Added a right-aligned 7-character short commit hash column to both the **Git Log** and **History** commit lists with graceful width degradation on narrow panes.

### Changed

- **Crag Classic (Windows/Linux) Close Tab Shortcut:** Replaced `Ctrl+F4` with `Ctrl+W` for **Close Tab** in `Crag Classic (Windows/Linux)`, and updated the first-launch Keymap Picker card to highlight **Delete Line** (`Ctrl+Y` / `Cmd+Backspace`).

### Removed

- **Subword Navigation, Expand/Shrink Selection & Smart Join Lines:** Removed editor subword (`camelCase` / `snake_case`) caret navigation (preserving standard whole-word navigation and Search All / Quick Filter fuzzy subword-initial matching), AST-aware **Expand Selection** / **Shrink Selection** (along with unused `AstRange` snapshot plumbing), and **Smart Join Lines**.

### Fixed

- **Win32 Multi-Monitor DPI Drag Stability & Theme Fallback:** Added a Win32 `WM_DPICHANGED` / `WM_WINDOWPOSCHANGING` drag-guard subclass and active drag/resize geometry-sync pause to prevent cross-monitor DPI drag resize loops on Windows, pinned active `egui` theme styles across both dark and light slots to avoid style fallback and redundant native theme refreshes, and gated `win_dwm` helper types for non-Windows Clippy parity alongside aligned async test timeouts.

## [1.2.0] - 2026-12-08

Native macOS AppKit menu bar and unified titlebar integration, automated Apple Silicon `.app`/`.dmg` release packaging, inline diff/merge editing fixes, modal focus isolation, and broad performance and safety hardening across the workspace.

### Added

- **Native macOS Menu Bar & Unified Titlebar:** Added a native AppKit global menu bar (`NSApp.mainMenu`) following Apple HIG with live synchronization for recent projects, encoding/line-ending/editor toggles, Git state, keymap shortcuts, and `Cmd+Q` exit guards; replaced the in-window menu bar on macOS with a unified transparent titlebar behind native traffic lights featuring centered document/project titles, drag-to-move, double-click zoom, and the **Search All** pill, plus native `NSAppearance`, window background, and `documentEdited` synchronization and HIG-padded Dock icon sizing.
- **macOS `.app` Bundle Packager & Apple Silicon `.dmg` Releases:** Added `scripts/build_macos_app.py` (with regression tests) to generate 10-size Retina `.icns` icons, validated `Info.plist` metadata (`NSPrincipalClass`, SemVer-safe `CFBundleVersion`), ad-hoc or Developer ID code signatures, full target-scoped third-party release notices (`--release-notices`), optional `--universal` (`lipo`) builds, `--install`, and verified drag-to-Applications `.dmg` disk images; added macOS `.app`/DMG verification in CI, automated `TextCrag-<version>-macos-arm64.dmg` publishing with unified `SHA256SUMS.txt` in `.github/workflows/release.yml`, and `x86_64-apple-darwin` coverage in `deny.toml`.

### Changed

- **Always Single-Click File Open in Project View:** Project Tree now always opens files on single-click (removing the separate single-click toggle setting), with clean `Cmd/Ctrl+Click` multi-select toggling and panel focus updates.
- **Default UI Font Size Calibration:** Adjusted the default `ui_font_size` from `15.0` to `14.0` to match the removed `-1.0` internal scale offset, keeping the rendered `14px` UI scale crisp and monotonic across `11..=24`.
- **Leaner Runtime Dependencies & List Virtualization:** Removed the unused `eframe` `persistence` feature and added virtualization and frame-level caching across large lists, panels, and editor views.

### Fixed

- **macOS AppKit Safety, Modal Gating & Non-macOS CI Parity:** Encapsulated native `NSWindow` handles safely, removed macOS 11+-only `NSToolbar` usage for macOS 10.15+-safe titlebar chrome, gated native menu commands and titlebar actions on active modals and focused text inputs, synchronized live Settings keymap edits to `NSApp.mainMenu`, guarded macOS fullscreen/zoomed window geometry persistence and dirty-state indicators, deduplicated menu trees, and resolved non-macOS `clippy -D warnings` parity warnings.
- **UI Polish, Keycaps & Accessibility:** Fixed shortcut keycap parsing for literal `+` keys and multi-chord (`; `) bindings, unified modal backdrop scrims and Z-order above the inline Find bar, improved High Contrast tab close-button and contrast compliance, resolved Project Tree header, Git Log ref badge, Find bar, and editor card 1px border clipping, and replaced remaining hardcoded rail/toolbar shortcut tooltips with live `KeymapRegistry` labels.
- **Release Workflow & Packager Hardening:** Fixed the release `publish` job (`GH_REPO`, `--verify-tag`, strict stray-file rejection, and explicit verified asset uploads), set `MACOSX_DEPLOYMENT_TARGET` in both `.github/workflows/release.yml` and `scripts/build_macos_app.py` with safely quoted `CFLAGS`/`CXXFLAGS`, added mounted DMG verification (with `hdiutil detach` retry/force fallback) and synchronous Python-driven Windows `--version`/`--self-test` smoke tests, enforced explicit UTF-8 subprocess decoding and atomic bundle/DMG replacement alongside Mach-O/FAT/PNG/`.icns`/legal-notice verification in `scripts/build_macos_app.py` and `scripts/package_release.py`, and tightened `dispatch 0.2.0` warning allowlisting.
- **Inline Diff Editing, Staged Hunks & 3-Way Merge Sync:** Hardened split and unified inline diff editing (commit on save, view toggles, and toolbar controls while preserving expanded blocks), fixed exact staged-hunk matching across refreshes and staged renames, aligned bijective soft-wrap/fold synchronized scrolling, and added live 3-way merge center synchronization with fold and soft-wrap connector alignment.
- **Modal, Popup & Menu Focus Isolation:** Blocked background editor, tool-window, and shortcut input behind open modals, dropdown menus, and popups; added Frame-1 click guards, orphaned popup reaping, and reliable tool-window focus and repaint transitions.
- **Core, Git, Search & UI Hardening:** Fixed multi-caret reverse-edit adjustment, prevented "Don't Save" on Exit from resurrecting dirty drafts in `session.json`, fixed VFS rename conflict cleanup and canonical watcher ignores, improved in-selection search/replace to O(N) with CRLF-to-LF normalization, hardened Project Tree symlink safety and cached visible rows, virtualized the **Commit** panel and **Push** dialog with `ScrollArea::show_rows`, cached branch filtering and folded viewport lines, eliminated per-frame filesystem syscalls in **Settings** and the navigation bar, and fixed CLI diff/merge onboarding and goto-path parsing.

## [1.1.0] - 2026-12-07

Modern desktop UI redesign and layout spacing overhaul for calmer visual hierarchy, improved readability, and consistent Git terminology across the workspace.

### Added

- **Bundled `IBM Plex Sans Medium` Typography:** Embedded `IBM Plex Sans Medium` (`v3.006`, documented in `THIRD-PARTY-NOTICES.md`) for active editor tabs, panel and dialog headings, selected rows, and primary action buttons.
- **Native Windows DWM Window Styling:** Synchronizes the native Windows titlebar and window border colors with the active dark or light theme.
- **Dimmed Modal Backdrop Scrims & Quick-Trigger Search Chip:** Added translucent backdrop scrims behind floating modals and **Search All**, plus a right-aligned **Search All** shortcut chip in the top menu bar.

### Changed

- **Modern Surface Hierarchy & Controls:** Redesigned the outer shell, inset editor and bottom panel cards, editor tabs, tool window headers, left icon rail, outline icons, **Search All** command palette, **Settings**, **Find in Files**, and Git dialogs with refined borders, rounded pill controls, and subtle elevation.
- **4px/8px Layout & Spacing Overhaul:** Increased breathing room across the entire UI—taller menu (`34px`), navigation (`30px`), and status (`30px`) bars, wider icon rail (`44px`), roomier panel headers and tabs (`36px`), `28px` list/tree rows (`32px` Git Log commit rows), `8px` shell gutters, wider editor gutter margins, and `16–20px` modal padding.
- **Default Code Font Size:** Raised the default editor code display font size from `13px` to `14px` for improved legibility alongside the UI chrome.
- **Consistent Git Terminology:** Replaced remaining user-facing `"VCS"` and `"Version Control"` labels with `"Git"` across the **Find in Files** scope tab (`Git Changed`), editor gutter change tooltip and inline diff popup (`Git Change`), hunk rollback status message (`Rolled back Git hunk`), and the uninitialized repository menu/action (`Initialize Git Repository (git init)`).
- **Documentation & Screenshots:** Polished `README.md` install, build, and release packaging instructions and refreshed `docs/screenshots/` assets to reflect the updated UI and `14px` code font.

### Fixed

- **Compact Split-Pane Find Bar & Encoding Menu Overflow:** Kept the inline **Find & Replace** top row on a single line in narrow split panes, aligned **Commit** pane checkboxes cleanly with **Select All**, updated modal viewport clamping bounds for larger dialog margins, and placed the status-bar **Encoding** menu's Convert and Reload lists into bounded scroll areas so they remain usable on shorter viewports.

## [1.0.0] - 2026-12-06

Initial MIT-licensed open-source release of **TextCrag**, a fast, native Rust companion editor and Git diff/3-way merge tool built with `egui`/`eframe`.

### Added

#### Core Editor, Buffers & Data Safety

- **Rope-Backed Buffers & Large-File Support:** UTF-8 rope buffers (`ropey`) with buffered streaming file loads, automatic large-file mode (viewport-only syntax highlighting above `2 MiB`), read-only hex preview for binary files, and live **Follow Log Tail** streaming with truncation and log-rotation detection.
- **Multi-Caret & Line Editing:** Multiple carets (`Add Next Match to Selection`, `Skip Last Occurrence`, `Select All Matches`, and `Column Selection Mode`), line and selection transforms (duplicate, move up/down, delete, toggle case, toggle line comments, sort A–Z / Z–A, deduplicate, reverse, convert indents to spaces/tabs), bracket and block-boundary navigation, and coalesced undo/redo transactions.
- **Encodings, Line Endings & `.editorconfig`:** Automatic detection and transcoding across 11 encodings (`UTF-8`, `UTF-8 BOM`, `UTF-16 LE`, `UTF-16 BE`, `Windows-1252`, `ISO-8859-1`, `Windows-1251`, `Shift_JIS`, `GB18030`, `EUC-KR`, and `Big5`), `LF` / `CRLF` / `CR` line-ending detection and conversion, pre-save lossy-encoding guards, and `.editorconfig` inheritance.
- **Safe-by-Default Persistence & Hot-Exit:** Explicit save by default (with opt-in focus-loss and idle Auto-Save), checked atomic writes that detect external disk modifications and protect read-only files, external-change conflict resolution, and Hot-Exit session persistence (`session.json`) restoring splits, tabs, carets, scroll positions, folds, language overrides, and unsaved drafts with external-change baselines.

#### Languages, Syntax & JSON Tools

- **42 Built-In Languages & Formats:** Syntax highlighting, file badges, line-comment metadata, per-buffer manual language override, and code folding (syntax regions, `#region` markers, and manual fold/unfold):
  - *25 Tree-sitter grammars:* Rust, C#, C, C++, Go, Java, Kotlin, Swift, Scala, Dart, Python, Ruby, JavaScript, TypeScript, TSX, PHP, Lua, Zig, Elixir, R, HCL / Terraform, HTML, CSS, JSON, and Shell / Bash.
  - *17 pure-Rust structural highlighters:* SQL, PowerShell, Shader (HLSL / GLSL / WGSL), CMake, Makefile, Dockerfile, Protocol Buffers, GraphQL, Batch / CMD, Diff / Patch, Markdown, XML, YAML, TOML, INI / Config, CSV / TSV, and Plain Text / Log.
- **Lossless JSON Tools:** **Format JSON**, **Minify JSON**, and **Sort JSON Keys** (preserving key order when formatting and arbitrary numeric precision), plus **Copy JSON Path at Caret** and **Fold / Unfold JSON Container at Caret**.

#### Search, Replace & Log Filtering

- **In-File Find & Replace:** Literal and regular-expression search with case sensitivity, whole-word matching, **Preserve Case** replacement, and **lexical context filtering** (restrict matches to code, comments, or strings).
- **Project-Wide Search & Replace:** Parallel **Find in Files** and **Replace in Files** with `.gitignore`-aware traversal, glob file masks, live match previews, and a virtualized **Find Results** tool window.
- **Dedicated Log Filter:** Non-destructive live regex/text log filtering with configurable context lines and one-click export of filtered lines to a new tab.

#### Git Workflow, 2-Way Diff & 3-Way Merge

- **Host `git` CLI Integration:** Zero `libgit2` dependency; supports repository discovery and initialization (`git init`), gutter change indicators with hunk navigation and rollback, file revert, and inline `git blame` annotations.
- **Commit Pane & Interactive Commit Graph:** Per-file and partial hunk/line staging and committing (preserving UTF-8 BOMs and line endings) in the **Commit** tool window, alongside a virtualized **Git Log** tool window featuring lane-based commit graph rendering, ref badges, log filtering, and commit diff inspection.
- **Branches, Remotes & Stashes:** Quick-filtered **Branches** popup (checkout, create, merge, delete), **Push** dialog with outgoing commits preview, **Pull** dialog (merge vs. rebase), **Fetch**, and **Stash / Unstash** workflows.
- **2-Way Diff & 3-Way Merge Resolver:** Intra-line **2-way diff** (side-by-side and unified views, hunk apply/rollback/stage/unstage, file-to-file, file-to-editor, and compare-with-clipboard) and a **3-way merge conflict resolver** (`BASE` / `LOCAL` / `REMOTE` -> `MERGED`).

#### Workspace, Navigation & Desktop UI

- **Workspace & Panels:** Recursive horizontal/vertical editor splits, drag-reorderable tab groups with LRU management, **Project Tree** tool window (with create, rename, and delete file/folder dialogs), **Navigation Bar** breadcrumbs, file bookmarks, Back/Forward and Last Edit Location history, soft wrap, indent guides, whitespace rendering, line numbers, overview scrollbar markers, and UI zoom.
- **Keyboard-First Navigation:** **Search All** (fuzzy search across project files, open tabs, actions, and inline settings toggles), **Command Palette**, **Go to File**, **Go to Line : Column**, and **Keymap Reference**.
- **Themes & Bundled Typography:** Four built-in palettes (**Basalt Monolith**, **Graphite Slate**, **Limestone Light**, and **High Contrast**) paired with statically embedded **IBM Plex Mono**, **IBM Plex Sans**, **Noto Emoji**, and **Noto Sans Symbols 2** fonts, plus optional system font selection.

#### Configuration, CLI & Portability

- **Customizable Keymaps:** Three presets (**Standard (VS Code / Sublime Text style)**, **Crag Classic (Windows/Linux)**, and **Crag Classic (macOS)**) with first-launch onboarding, context-scoped bindings, and per-action overrides in **Settings**.
- **CLI & External Tool Integration:** Open files or directories with `PATH[:LINE[:COL]]` jump targets (`--` path separator supported), ephemeral standalone `diff` (`--diff` / `-d`) and `merge` (`--merge` / `-m`) modes that leave user config and Hot-Exit session untouched, `--install-git-tools` / `--uninstall-git-tools` global Git registration, `--self-test` headless UI/layout diagnostics, `--version` (`-V`), and `--help` (`-h`).
- **Portable Mode & Zero Telemetry:** Single-folder portability via an adjacent `textcrag.portable` marker file or `portable_data/` directory; no telemetry and no self-initiated network connections.

#### Architecture, Packaging & Compliance

- **Six-Crate Rust Workspace:** Modular `crag-core`, `crag-lang`, `crag-syntax`, `crag-search`, `crag-vcs`, and `textcrag` crates targeting Windows, Linux (X11 & Wayland), and macOS, verified in GitHub Actions CI (`cargo fmt`, `cargo clippy`, workspace tests, and headless `--self-test`).
- **Automated Release Packaging & Attribution:** Windows x64 static-CRT (`+crt-static`) GitHub Release workflow and deterministic packager (`scripts/package_release.py`) producing the clean Git source archive, binary ZIP with provenance verification, and `SHA256SUMS.txt`, alongside `cargo-deny` policy checks and full target-scoped third-party license bundles (`cargo-about`, SIL OFL 1.1 font licenses, adapted Tree-sitter highlight query notices, `regex-syntax` Unicode Data Files notice, Tree-sitter Unicode/ICU notice, and Rust standard-library notices).

[Unreleased]: https://github.com/nathanlrivera/TextCrag/compare/v1.6.0...HEAD
[1.6.0]: https://github.com/nathanlrivera/TextCrag/compare/v1.5.1...v1.6.0
[1.5.1]: https://github.com/nathanlrivera/TextCrag/compare/v1.5.0...v1.5.1
[1.5.0]: https://github.com/nathanlrivera/TextCrag/compare/v1.4.1...v1.5.0
[1.4.1]: https://github.com/nathanlrivera/TextCrag/compare/v1.4.0...v1.4.1
[1.4.0]: https://github.com/nathanlrivera/TextCrag/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/nathanlrivera/TextCrag/compare/v1.2.0...v1.3.0
[1.2.0]: https://github.com/nathanlrivera/TextCrag/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/nathanlrivera/TextCrag/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/nathanlrivera/TextCrag/releases/tag/v1.0.0
