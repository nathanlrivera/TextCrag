# TextCrag Agent Guide

TextCrag is a native Rust desktop text editor (`egui`/`eframe`) with 6 internal workspace crates (`publish = false`, `[lints] workspace = true`). Keep this guide authoritative: every rule below reflects hard invariants or real regressions fixed in this codebase.

## 1. Workspace Map & Crate Boundaries

```
crag-core   ──► ropey buffer, multi-caret edit_ops, keymap, config, session, VFS, path_utils
crag-lang   ──► 42-language registry (LanguageId) & SyntaxSnapshot types (depends ONLY on crag-core)
crag-syntax ──► Tree-sitter (25 grammars) + custom_langs scanners, JSON format, fuzzy, WorkspaceIndex
crag-search ──► in-file & parallel in-files search/replace, log_filter (depends on crag-core + crag-lang)
crag-vcs    ──► Git CLI workflow, 2-way diff, 3-way merge, commit graph (depends on crag-core)
textcrag    ──► egui/eframe desktop binary (UI, app state, workers, CLI, self-test)
```

- **Non-UI crates stay 100% free of `egui`/`eframe`/`winit`.**
- **Never let `crag-search` depend on `crag-syntax` or `tree-sitter-*`.** Pass `DocAnalyzer` (`fn(LanguageId, &str, u64) -> SyntaxSnapshot`) from callers so `crag-search`, `crag-vcs`, and `crag-syntax` compile in parallel.
- **Keep `FORBIDDEN_DEPS` (`git2`, `libgit2-sys`, `libz-sys`) out of the dependency graph.** Git integration uses the system `git` CLI exclusively.
- **Sync release metadata on topology/dep changes:** if workspace crates are added, split, or renamed, update `WORKSPACE_CRATES` in `scripts/package_release.py`. Any dependency or feature change must comply with `deny.toml` (`cargo deny check advisories bans licenses sources`) and preserve `BUILD_PROVENANCE_MARKER`.

## 2. Hard Architectural Rules

### Application State (`crates/textcrag/src/app/`)
- **Never add flat fields to `TextCragApp`.** Place state in its lifecycle-owning sub-state in `crates/textcrag/src/app/state.rs`:
  - `WorkspaceState` (VFS, splits, tabs, history, workspace index)
  - `SyntaxCacheState` (`invalidate_buffer`, `clear_all`)
  - `VcsState` (`invalidate_for_repo_change`, `clear_for_project_close`)
  - `DiffMergeRegistry` (2-way/3-way tab lifecycle & CLI merge state)
  - `PanelDockState` (`clear_project_ui_state`)
  - `ModalState` (single source of truth for `any_modal_open` — must also include tool-window modals such as `project_tree` and `git_log_pane`)
  - `RuntimeHostState` (DPI, clipboard, timers, `ephemeral_cli_mode`)
- **Borrow sub-states disjointly** (`SplitCanvasDeps` pattern in `app/split_canvas.rs`) rather than cloning `SplitNode`, `EditorViewState`, or buffers per frame.
- **Wire every new cache into all invalidation paths** (`CloseProject`, `refresh_git_state`, `ReloadAllFromDisk`, `ResetHard`, `Pull`, `RollbackFile`, tree CRUD).

### UI Architecture & Per-Frame Performance (`crates/textcrag/src/`)
- **Separate pure logic from `egui::Ui` rendering.** Put state transitions, layout/geometry math, filtering, and row indexing in `model.rs` / `layout.rs` modules that unit-test without an `egui::Context`.
- **No per-frame OS syscalls or heavy clones in render paths:**
  - Never call `canonicalize`, `is_dir`, or `fs::read_to_string` per row/frame; cache by epoch/path.
  - Never clone `AppConfig`, `ChangedFileEntry` texts, or full file strings per frame (borrow or use `Cow` / `Arc`).
  - Never materialize a `Rope` via `.text()` / `.to_string()` before bounding — extract bounded UTF-8 prefixes or narrow byte/char slices directly from `&Rope`.
  - Virtualize any list that can exceed ~50 rows with `ScrollArea::show_rows` (`unified_ui`, `git_log_pane`, `find_results`, `find_in_files_dialog`, `keymap_tab`).
  - Pixel-bucket dense scrollbar/overview markers and use binary search (`partition_point`) on sorted gutter hunks.
- **Explicit cache keys & construction invariants:** every cache needs a typed key struct containing every input affecting output (e.g., `custom_folds`, `project_root`, theme, highlight mode). Every binary-searched slice (`HighlightSpan`, filtered log rows) must enforce its sorted/disjoint invariant at construction (`normalize_line_spans`).
- **`egui 0.38` interaction gotchas:** always check `if resp.double_clicked()` *before* `if resp.clicked()` (`double_clicked()` also sets `clicked() == true` on the second click). Inside composite clickable cards (`ui.interact(..., Sense::click())`), build inner labels/icons with `.selectable(false).sense(Sense::empty())` / `Sense::empty()` so child widgets never steal hover, tooltips, or clicks.

### Visibility, Lints & Single-Source-of-Truth Helpers
- **`textcrag` (binary crate):** zero bare `pub` items or fields — use `pub(crate)`, `pub(super)`, or private.
- **Library crates:** keep internal modules private `mod` (exception: `crag_core::edit_ops`) and export a minimal crate-root `pub use` surface.
- **Zero new `#[allow(...)]` in production code.** Respect root `Cargo.toml` lints (`unwrap_used = "deny"`, `expect_used = "deny"`, `unsafe_op_in_unsafe_fn = "deny"`, `unused_qualifications = "warn"`) and `rustfmt.toml` (`max_width = 100`, `newline_style = "Unix"`).
- **Reuse shared helpers instead of re-implementing:**
  - LF normalization & paths: `crag_core::{normalize_to_lf, canonicalize_loose, paths_resolve_to_same_file}`
  - Encoding/BOM: `crag_core::FileEncoding::encode_with_bom` (never drop `utf16_bom` via plain `encode`)
  - Repo path safety (inside `crag-vcs`): `git_repo::plumbing::validate_repo_rel_path` (rejects case-variant `.GIT/...` and traversal)
  - Shared UI primitives: `theme::editor_line_height`, `widgets::find_preview`, `popups::code_popups::ModalDialog` (`Order::Foreground` + working `×`/Esc), `test_support`

## 3. Domain Gotchas & Invariants

- **Data safety & persistence:**
  - CLI `diff`/`merge` runs with `ephemeral_cli_mode = true` and must never overwrite on-disk `AppConfig` or Hot-Exit `SessionState` (`SESSION_SCHEMA_VERSION`).
  - Preserve UTF-8 BOMs across raw-byte hunk staging/unstaging/partial commits; never let `.editorconfig` `charset` overwrite a detected UTF-16 BOM.
  - Auto-Save + lossy encoding on close must chain via `after_save_close` continuation — never stack `pending_encoding_action` and `pending_close` modals.
  - Preserve checked atomic writes, read-only same-path `Save As` rejection, failed-save non-mutation, and `crag-core/tests/large_file_alloc.rs` memory bounds.
  - Persist `AppConfig` immediately when Settings OK/Apply or view toggle actions change preferences.
  - Untrusted or document-referenced local paths (e.g., Markdown assets/links) must pass decode-first lexical rejection (UNC `\\`/`//`, Windows verbatim/device `\\?\`/`\\.\`/ADS/DOS device names, `file:`, and empty-root CWD fallback) plus off-thread `std::fs::canonicalize` containment against `allowed_roots` (`decode_contained_image_from_path`); resolve Git revision buffer relative paths via `VcsState::revision_buffers`, not `project_root`.
- **Git CLI (`crag-vcs`):**
  - Batch queries into a single `git log` / `for-each-ref` call (pass `-n <limit>` when unfiltered; use `--name-only` / `%(upstream:track)` — never spawn `git` per commit or per branch).
  - Feed large `stdin` payloads concurrently with `wait_with_output()` via `std::thread::scope` to prevent pipe deadlocks.
- **Keyboard & shortcuts:**
  - Never hardcode platform shortcut strings in labels/menus; query `KeymapRegistry`.
  - Keep focused `TextEdit` chord exemptions working across Windows/Linux (`Ctrl`) and macOS (`Cmd`) for copy/paste/cut/select-all/undo/redo (`input::is_text_edit_exempt_chord`).
  - `egui-winit 0.38` fixed shifted/alt clipboard chords upstream via `command_only()`, though earlier versions (e.g., `0.31.1`) intercepted `command + C/V/X` without excluding `Shift`/`Alt` (emitting `Event::Copy`/`Cut`/`Paste` or dropping key-down when the clipboard is empty/non-text). Keep `input::normalize_winit_clipboard_chords` wired in `eframe::App::raw_input_hook` (all platforms) + `render_frame` fallback so shifted/alt clipboard chords always dispatch as key chords without pasting.
- **Portability & Windows toolchain:**
  - Preserve Windows/Linux/macOS `#[cfg]` paths (`win_dwm`, non-following Unix dir watch) and Unix LF line endings.
  - Never place a `#[cfg(windows)]` block between `if cond { return true; }` and a trailing `false` (or vice versa): when `#[cfg(windows)]` compiles out on Linux/macOS, CI fails with `-D clippy::needless-bool`. Extract a `#[cfg(windows)]` / `#[cfg(not(windows))]` helper returning `bool` and compose with `||` / `&&`.
  - On Unix, `std::path::Path` treats `\` in `r"C:\repo\docs"` as a literal filename character rather than a separator; normalize `\` to `/` on `X:\...` drive-letter inputs in cross-platform lexical helpers or gate Windows-separator `Path` tests with `#[cfg(windows)]`.
  - On Windows, if `link.exe` is not on `PATH` (e.g., sandboxed shells), initialize the MSVC environment (`vcvars64.bat`) before running `cargo`.

## 4. Testing, Verification & Git Hygiene

- **Test organization:** split large test modules into topic submodules (`tests/mod.rs` + topic files); avoid growing any test file past ~1,500 LOC. Reuse `crates/textcrag/src/test_support.rs` for headless `egui` tests.
- **Test integrity:** never delete, weaken, or `#[ignore]` existing tests (`generate_readme_screenshots` is the only intentionally ignored test). Whenever fixing a bug, add a targeted regression test proving the fix.
- **Verification gate before finishing changes:**
  ```sh
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets --locked -- -D warnings
  cargo test --workspace --locked
  cargo run -p textcrag --locked -- --self-test
  ```
  Run `cargo test -p textcrag --no-run --locked` if touching `readme_screenshots`/app APIs, and `cargo deny check advisories bans licenses sources` + `cargo build --release --locked` if changing `Cargo.toml`/`Cargo.lock` or release paths.
- **Git safety:** never push, force-push, amend pushed commits, or reset/discard unrelated user changes. Only create commits when requested, using conventional commit messages (e.g., `fix(crag-vcs): ...`, `refactor(textcrag): ...`).
