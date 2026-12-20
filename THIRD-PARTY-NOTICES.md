# Third-Party Notices and Licenses

TextCrag is licensed under the [MIT License](LICENSE). Source distributions retain all upstream notices for bundled font software and adapted Tree-sitter highlight queries; binary distributions additionally bundle target-specific crate dependency notices, the `regex-syntax` Unicode Data Files notice, the Tree-sitter Unicode/ICU lexer notice, and Rust standard-library notices listed below.

---

## 1. Bundled Font Software (SIL Open Font License 1.1)

TextCrag embeds the following fonts into the application binary (`crates/textcrag/assets/fonts/`). These fonts are licensed under the **SIL Open Font License, Version 1.1**, which permits bundling and redistribution with software provided the font files are not sold by themselves and Reserved Font Names are not used by derivative font works.

### IBM Plex Mono & IBM Plex Sans
- **IBM Plex Mono**:
  - **File**: `crates/textcrag/assets/fonts/IBMPlexMono-Regular.ttf`
  - **Source**: <https://github.com/IBM/plex> (commit `ba3013d72a8419a22c758cc51c44e04ac7ea565b`, `packages/plex-mono/fonts/complete/ttf/IBMPlexMono-Regular.ttf`)
  - **Version**: `2.005`
  - **SHA-256**: `7C6FBDDCA4B700BE918F5F6183D9BD4464FA427FE435F0B480D77FE2BB8C5A43`
  - **Copyright**: Embedded TTF: `Copyright 2017 IBM Corp. All rights reserved.` (upstream OFL notice: `Copyright © 2017 IBM Corp. with Reserved Font Name "Plex"`)
- **IBM Plex Sans**:
  - **Files**:
    - `crates/textcrag/assets/fonts/IBMPlexSans-Regular.ttf`
      - **Source**: <https://github.com/IBM/plex> (commit `ba3013d72a8419a22c758cc51c44e04ac7ea565b`, `packages/plex-sans/fonts/complete/ttf/IBMPlexSans-Regular.ttf`)
      - **Version**: `3.006`
      - **SHA-256**: `B47EBD72B5CE53B60F909033FF84D6FC12358CC147E2981F8C321AD3F36246B6`
    - `crates/textcrag/assets/fonts/IBMPlexSans-Medium.ttf`
      - **Source**: <https://github.com/IBM/plex> (commit `ba3013d72a8419a22c758cc51c44e04ac7ea565b`, `packages/plex-sans/fonts/complete/ttf/IBMPlexSans-Medium.ttf`)
      - **Version**: `3.006`
      - **SHA-256**: `A494D5A69FA094F7071A9FFBC98E86C85337D1A29F3FC1FF7C2E1C46161DDF27`
  - **Copyright**: Embedded TTF: `Copyright 2018 IBM Corp. All rights reserved.` (upstream OFL notice: `Copyright © 2017 IBM Corp. with Reserved Font Name "Plex"`)
- **License**: SIL Open Font License, Version 1.1 with Reserved Font Name `"Plex"` — verbatim upstream text in [`crates/textcrag/assets/fonts/OFL.txt`](crates/textcrag/assets/fonts/OFL.txt) (shipped in binary releases as `licenses/OFL-IBMPlex.txt`)

### Noto Emoji & Noto Sans Symbols 2
- **Noto Emoji**:
  - **File**: `crates/textcrag/assets/fonts/NotoEmoji-Regular.ttf`
  - **Source**: Google Fonts static `Regular` (`fonts.gstatic.com` `notoemoji` `v65`; upstream <https://github.com/googlefonts/noto-emoji>)
  - **Version**: `3.006`
  - **SHA-256**: `24AAA2A20C9C06FFE9BF04284BFD1F14376A329D10122F902ABE2770817EB504`
  - **Copyright**: Embedded TTF: `Copyright 2013-2026 Google LLC` (upstream repository OFL notice: `Copyright 2013 Google LLC`, <https://github.com/googlefonts/noto-emoji>)
- **Noto Sans Symbols 2**:
  - **File**: `crates/textcrag/assets/fonts/NotoSansSymbols2-Regular.ttf`
  - **Source**: <https://github.com/notofonts/symbols> (release `NotoSansSymbols2-v2.008`, `NotoSansSymbols2/googlefonts/ttf/NotoSansSymbols2-Regular.ttf`)
  - **Version**: `2.008; ttfautohint (v1.8.4.7-5d5b)`
  - **SHA-256**: `7D5FB73B7CA67A6798101741F5D280A3D016A56A197AFCD4199DBB57B4B82A21`
  - **Copyright**: `Copyright 2022 The Noto Project Authors (https://github.com/notofonts/symbols)`
- **License**: SIL Open Font License, Version 1.1 — full text in [`crates/textcrag/assets/fonts/OFL-Noto.txt`](crates/textcrag/assets/fonts/OFL-Noto.txt) (shipped in binary releases as `licenses/OFL-Noto.txt`)

---

## 2. Bundled Tree-sitter Highlight Queries (MIT)

TextCrag ships six `.scm` highlight queries in `crates/crag-syntax/queries/`. `kotlin.scm` and `hcl.scm` are original TextCrag queries licensed under the root [MIT License](LICENSE). The four queries below incorporate or adapt passages from the corresponding locked upstream Tree-sitter highlight queries and preserve their full upstream MIT copyright and permission notices in [`crates/crag-syntax/queries/THIRD-PARTY-NOTICES.txt`](crates/crag-syntax/queries/THIRD-PARTY-NOTICES.txt) (shipped in binary releases as `licenses/highlight-queries-NOTICES.txt`, alongside the upstream grammar crate notices in `licenses/THIRD-PARTY-LICENSES.html`):

- `crates/crag-syntax/queries/javascript.scm` — adapted from `tree-sitter-javascript` `0.23.1` (`queries/highlights.scm`, commit `3a837b6f3658ca3618f2022f8707e29739c91364`): `Copyright (c) 2014 Max Brunsfeld` (MIT)
- `crates/crag-syntax/queries/c.scm` — adapted from `tree-sitter-c` `0.23.4` (`queries/highlights.scm`, commit `3efee11f784605d44623d7dadd6cd12a0f73ea92`): `Copyright (c) 2014 Max Brunsfeld` (MIT)
- `crates/crag-syntax/queries/rust.scm` — adapted from `tree-sitter-rust` `0.23.3` (`queries/highlights.scm`, commit `3d087c3df25286140393ddecc339208fae107149`): `Copyright (c) 2017 Maxim Sokolov` (MIT)
- `crates/crag-syntax/queries/zig.scm` — adapted from `tree-sitter-zig` `1.1.2` (`queries/highlights.scm`, commit `b670c8df85a1568f498aa5c8cae42f51a90473c0`): `Copyright (c) 2024 Amaan Qureshi <amaanq12@gmail.com>` (MIT)

---

## 3. Unicode & ICU Data Notices (`regex-syntax` & `tree-sitter`)

- **`regex-syntax` Unicode Data Files Notice**: `regex-syntax` `0.8.12` (with Unicode tables enabled via `regex`, `regex-automata`, `globset`, and `tree-sitter`) embeds Unicode character property tables governed by `src/unicode_tables/LICENSE-UNICODE` (`Copyright © 1991-2018 Unicode, Inc. All rights reserved.`). The verbatim upstream notice is extracted from the locked `regex-syntax` crate during packaging and ships in binary releases as `licenses/regex-syntax-UNICODE-LICENSE.txt`.
- **Tree-sitter Bundled Unicode/ICU Lexer Notice**: `tree-sitter` `0.27.3` bundles Unicode/ICU character property tables (`src/unicode/LICENSE` in the published crate; `lib/src/unicode/LICENSE` upstream) inside its compiled lexer runtime. The full Unicode/ICU notice is extracted from the locked `tree-sitter` crate during packaging and ships separately in binary releases as `licenses/tree-sitter-ICU-LICENSE.txt`.

---

## 4. Rust Standard Library

Compiled TextCrag executables statically link the Rust standard library (`std`, `core`, `alloc`, and bundled Unicode data tables). Binary releases include `licenses/rust/COPYRIGHT-library.html` and the applicable standard-library license texts (`Apache-2.0.txt`, `MIT.txt`, `LLVM-exception.txt`, `BSD-2-Clause.txt`, and `Unicode-3.0.txt`) under `licenses/rust/licenses/`, extracted directly from the exact Rust toolchain used to build the binary.

---

## 5. Direct Rust Crate Dependencies

All Rust crate dependencies in the workspace dependency graph are permissively licensed (`Apache-2.0`, `Apache-2.0 WITH LLVM-exception`, `MIT`, `BSD-2-Clause`, `BSD-3-Clause`, `Zlib`, `ISC`, `Unicode-3.0`, `CC0-1.0`, `BSL-1.0`, `Unlicense`, or `0BSD`). Git repository integration invokes the host system `git` CLI at runtime and does not link `libgit2` or `LibXDiff`.

Full per-crate license texts and copyright notices—generated from the locked dependency graph specifically for the target triple being packaged—ship in binary releases as `licenses/THIRD-PARTY-LICENSES.html` (or target-specific `licenses/THIRD-PARTY-LICENSES-aarch64-apple-darwin.html` and `licenses/THIRD-PARTY-LICENSES-x86_64-apple-darwin.html` in `--universal` macOS `.app` bundles). For macOS targets (`aarch64-apple-darwin` and `x86_64-apple-darwin`), `madsmtm/objc2` crates are clarified against verified upstream texts from commit `ee9a7ada2131f5944b8750428e265c15632f2a19` (while earlier locked `0.5.x` / `0.2.2` releases also carried `Copyright (c) Steven Sheldon` in `LICENSE.txt`, preserved via `objc-sys 0.3.5`), and `dispatch 0.2.0` (`SSheldon/rust-dispatch`, author Steven Sheldon, declared `MIT` in `Cargo.toml` without a bundled `LICENSE` file upstream) ships with the standard SPDX MIT text. Key direct dependencies include:

| Crate | Purpose | License |
| --- | --- | --- |
| `egui`, `eframe` | Immediate-mode GUI and windowing | `MIT OR Apache-2.0` |
| `fontdb` | System font discovery | `MIT` |
| `image` | Pure-Rust raster image decoding (`PNG`, `JPEG`, `GIF`, `WebP`, `BMP`, `ICO`, `TIFF`) | `MIT OR Apache-2.0` |
| `resvg` | Pure-Rust SVG parsing and rasterization (`usvg` / `tiny-skia`) | `Apache-2.0 OR MIT` |
| `raw-window-handle` | Native window handle interop | `MIT OR Apache-2.0 OR Zlib` |
| `objc2`, `objc2-foundation`, `objc2-app-kit` *(macOS)* | Native macOS AppKit menu bar & window integration | `MIT` (`objc2-app-kit`: `Zlib OR Apache-2.0 OR MIT`) |
| `rfd` | Native file open/save dialogs | `MIT` |
| `arboard` | Cross-platform clipboard | `MIT OR Apache-2.0` |
| `dark-light` | Cross-platform OS dark/light theme detection and live change watching | `MIT OR Apache-2.0` |
| `ropey` | UTF-8 rope text buffer | `MIT` |
| `unicode-segmentation` | Grapheme & word boundary segmentation | `MIT OR Apache-2.0` |
| `encoding_rs` | Character encoding detection & transcoding | `(Apache-2.0 OR MIT) AND BSD-3-Clause` |
| `notify` | Filesystem watch notifications | `CC0-1.0` |
| `serde`, `serde_json`, `toml` | Configuration & session serialization | `MIT OR Apache-2.0` |
| `time` | Timestamps & UTC date formatting | `MIT OR Apache-2.0` |
| `regex` | Regular expression search & replace | `MIT OR Apache-2.0` |
| `ignore`, `globset` | `.gitignore`-aware traversal & glob filters | `Unlicense OR MIT` |
| `rayon` | Data-parallel workspace search | `MIT OR Apache-2.0` |
| `crossbeam-channel` | Multi-producer worker channels | `MIT OR Apache-2.0` |
| `parking_lot` | Fast synchronization primitives | `MIT OR Apache-2.0` |
| `tree-sitter` | Incremental structural parsing runtime | `MIT` |
| `tree-sitter-*` (grammars) | Language grammars (`c`, `cpp`, `c-sharp`, `ruby`, `python`, `javascript`, `typescript`, `html`, `css`, `java`, `json`, `bash`, `rust`, `go`, `kotlin-ng`, `swift`, `lua`, `zig`, `php`, `scala`, `dart-orchard`, `r` = `MIT`; `elixir`, `hcl` = `Apache-2.0`) | `MIT` / `Apache-2.0` |
| `similar` | Line and intra-line diffing | `Apache-2.0` |
| `pulldown-cmark` | Pure-Rust CommonMark and GitHub Flavored Markdown parsing | `MIT` |

---

## 6. Binary Redistribution & Branding

Official binary releases ship as standalone ZIP archives (`textcrag-<version>-<target>.zip` on Windows, or locally packaged ZIPs) and as macOS `.app` / `.dmg` bundles (`TextCrag-<version>-macos-arm64.dmg` on macOS Apple Silicon):

- **Executable location:** `textcrag.exe` / `textcrag` at the archive root of binary ZIPs, or `TextCrag.app/Contents/MacOS/textcrag` inside macOS `.app` / `.dmg` bundles.
- **Bundled legal & third-party notices** (at the ZIP root, or inside `TextCrag.app/Contents/Resources/` for macOS bundles built with `--release-notices`):
  - `LICENSE` (TextCrag MIT License)
  - `THIRD-PARTY-NOTICES.md`
  - `TRADEMARKS.md`
  - `licenses/OFL-IBMPlex.txt`
  - `licenses/OFL-Noto.txt`
  - `licenses/highlight-queries-NOTICES.txt`
  - `licenses/THIRD-PARTY-LICENSES.html` (single-target releases) or `licenses/THIRD-PARTY-LICENSES-aarch64-apple-darwin.html` and `licenses/THIRD-PARTY-LICENSES-x86_64-apple-darwin.html` (`--universal` macOS builds)
  - `licenses/regex-syntax-UNICODE-LICENSE.txt`
  - `licenses/tree-sitter-ICU-LICENSE.txt`
  - `licenses/rust/COPYRIGHT-library.html` and `licenses/rust/licenses/*.txt`

Redistributors of TextCrag binaries must preserve TextCrag's MIT copyright and permission notice (`LICENSE`) and comply with all applicable third-party licenses (`THIRD-PARTY-NOTICES.md` and `licenses/`); keeping the official binary ZIP or macOS `.dmg` / `.app` bundle intact is recommended for convenience. The [MIT License](LICENSE) governs copyright permissions, while [TRADEMARKS.md](TRADEMARKS.md) is the separate policy governing use of the TextCrag name, logo, and branding (and is not a condition of MIT redistribution).

To verify license policy compliance, generate target-specific notices, and build validated release packages locally, run:

```sh
# Standalone binary ZIP + Git source archive (omit --target to target the host platform)
cargo deny check advisories bans licenses sources
cargo build --release --locked --target <triple> -p textcrag
python scripts/package_release.py --target <triple>

# macOS .app bundle + drag-to-Applications .dmg with full release notices
cargo deny check advisories bans licenses sources
MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --locked --target aarch64-apple-darwin -p textcrag
python3 scripts/build_macos_app.py --target aarch64-apple-darwin --skip-build --release-notices --dmg
# (Or pass --universal --release-notices --dmg to package both arm64 and x86_64 slices + per-target notices)
```
