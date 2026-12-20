//! Pure domain model, scroll-sync geometry, heading slugger, fence-language resolver,
//! link/image target classifier, external URL sanitizer, and task-checkbox toggle helpers
//! for Markdown preview.
//!
//! Independent of `egui::Ui` so all logic unit-tests cleanly without an `egui::Context`.

use crate::widgets::image_viewer::{detect_image_format_from_path, ImageTextureCache};
use crag_core::ropey::Rope;
use crag_core::ResolvedTheme;
use crag_syntax::{parse_goto_suffix, LanguageId};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

/// Display mode for a Markdown document tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum MarkdownViewMode {
    /// Standard text editor only (default when opening `.md` files).
    #[default]
    Code,
    /// Side-by-side code editor (left) and live rendered preview (right).
    Split,
    /// Full-width rendered Markdown preview.
    Preview,
}

/// Rendered top-level block vertical anchor used for two-way scroll sync and `#heading` jumps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BlockScrollAnchor {
    pub(crate) block_idx: usize,
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
    pub(crate) top_y: f32,
    pub(crate) bottom_y: f32,
}

/// Explicit cache key for a parsed [`super::MarkdownDocument`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MarkdownDocCacheKey {
    pub(crate) buffer_version: u64,
    pub(crate) base_dir: Option<PathBuf>,
    pub(crate) project_root: Option<PathBuf>,
}

/// Per-tab Markdown preview state stored inside `EditorViewState`.
#[derive(Debug, Clone)]
pub(crate) struct MarkdownViewState {
    pub(crate) mode: MarkdownViewMode,
    /// Last non-`Code` mode (`Split` or `Preview`) restored by `ToggleMarkdownPreview`.
    pub(crate) last_preview_mode: MarkdownViewMode,
    pub(crate) split_ratio: f32,
    pub(crate) sync_scroll: bool,
    pub(crate) preview_scroll_y: f32,
    pub(crate) pending_force_preview_y: Option<f32>,
    pub(crate) pending_anchor_slug: Option<String>,
    pub(crate) pending_initial_sync_from_editor: bool,
    pub(crate) last_synced_editor_scroll_y: f32,
    pub(crate) last_synced_preview_scroll_y: f32,
    pub(crate) block_y_anchors: Vec<BlockScrollAnchor>,
    pub(crate) heading_y_offsets: HashMap<usize, f32>,
    pub(crate) cached_doc_version: Option<u64>,
    pub(crate) cached_block_heights: Vec<f32>,
    pub(crate) cached_layout_width_bits: u32,
    pub(crate) cached_layout_font_bits: (u32, u32),
    pub(crate) cached_layout_theme: Option<ResolvedTheme>,
    pub(crate) preview_content_height: f32,
    pub(crate) preview_viewport_height: f32,
    pub(crate) inline_image_textures: HashMap<PathBuf, ImageTextureCache>,
}

impl Default for MarkdownViewState {
    fn default() -> Self {
        Self {
            mode: MarkdownViewMode::Code,
            last_preview_mode: MarkdownViewMode::Split,
            split_ratio: 0.5,
            sync_scroll: true,
            preview_scroll_y: 0.0,
            pending_force_preview_y: None,
            pending_anchor_slug: None,
            pending_initial_sync_from_editor: false,
            last_synced_editor_scroll_y: 0.0,
            last_synced_preview_scroll_y: 0.0,
            block_y_anchors: Vec::new(),
            heading_y_offsets: HashMap::new(),
            cached_doc_version: None,
            cached_block_heights: Vec::new(),
            cached_layout_width_bits: 0,
            cached_layout_font_bits: (0, 0),
            cached_layout_theme: None,
            preview_content_height: 0.0,
            preview_viewport_height: 0.0,
            inline_image_textures: HashMap::new(),
        }
    }
}

impl MarkdownViewState {
    pub(crate) fn is_preview_visible(&self) -> bool {
        self.mode != MarkdownViewMode::Code
    }

    pub(crate) fn clear_textures(&mut self) {
        self.inline_image_textures.clear();
    }

    pub(crate) fn set_mode(&mut self, next: MarkdownViewMode) {
        if next != MarkdownViewMode::Code {
            self.last_preview_mode = next;
        }
        if self.mode != next {
            let was_code = self.mode == MarkdownViewMode::Code;
            self.mode = next;
            if next == MarkdownViewMode::Code {
                self.clear_textures();
                self.pending_initial_sync_from_editor = false;
            } else if (was_code || next == MarkdownViewMode::Split) && self.sync_scroll {
                self.pending_initial_sync_from_editor = true;
            }
        }
    }

    /// Toggles between `Code` and `last_preview_mode` (`Split` by default, or `Preview` if last used).
    pub(crate) fn toggle_mode(&mut self) -> MarkdownViewMode {
        match self.mode {
            MarkdownViewMode::Code => {
                let target = if self.last_preview_mode == MarkdownViewMode::Code {
                    MarkdownViewMode::Split
                } else {
                    self.last_preview_mode
                };
                self.set_mode(target);
            }
            MarkdownViewMode::Split | MarkdownViewMode::Preview => {
                self.last_preview_mode = self.mode;
                self.set_mode(MarkdownViewMode::Code);
            }
        }
        self.mode
    }

    pub(crate) fn max_preview_scroll_y(&self) -> f32 {
        (self.preview_content_height - self.preview_viewport_height).max(0.0)
    }
}

/// Builds a sorted, monotonically non-decreasing list of `(source_line, preview_y)` anchor knots
/// spanning `(0.0, 0.0)` through `(last_line, preview_max_scroll)`.
fn build_scroll_knots(
    last_line: f32,
    anchors: &[BlockScrollAnchor],
    preview_max_scroll: f32,
) -> Vec<(f32, f32)> {
    let mut knots = Vec::with_capacity(anchors.len().saturating_mul(2) + 2);
    knots.push((0.0_f32, 0.0_f32));

    let push_monotonic = |knots: &mut Vec<(f32, f32)>, raw_l: f32, raw_y: f32| {
        if !raw_l.is_finite() || !raw_y.is_finite() {
            return;
        }
        let l = raw_l.clamp(0.0, last_line);
        let y = raw_y.clamp(0.0, preview_max_scroll);
        let (prev_l, prev_y) = knots.last().copied().unwrap_or((0.0, 0.0));
        let next_l = l.max(prev_l);
        let next_y = y.max(prev_y);
        if (next_l - prev_l).abs() <= 1e-6 && (next_y - prev_y).abs() <= 1e-6 {
            return;
        }
        knots.push((next_l, next_y));
    };

    for a in anchors {
        let start_l = a.start_line as f32;
        let end_l = (a.end_line.max(a.start_line) + 1) as f32;
        let top_y = a.top_y.max(0.0);
        let bottom_y = a.bottom_y.max(top_y);
        push_monotonic(&mut knots, start_l, top_y);
        push_monotonic(&mut knots, end_l, bottom_y);
    }

    push_monotonic(&mut knots, last_line, preview_max_scroll);
    knots
}

/// Evaluates a monotonically non-decreasing piecewise-linear curve defined by `knots`.
/// When `invert` is `false`, maps `line -> y`; when `true`, maps `y -> line`.
fn eval_piecewise_monotonic(knots: &[(f32, f32)], x: f32, invert: bool) -> f32 {
    let Some(&first) = knots.first() else {
        return 0.0;
    };
    let Some(&last) = knots.last() else {
        return 0.0;
    };
    let axis = |p: (f32, f32)| if invert { (p.1, p.0) } else { (p.0, p.1) };
    let (x_first, y_first) = axis(first);
    let (x_last, y_last) = axis(last);
    if x <= x_first {
        return y_first;
    }
    if x >= x_last {
        return y_last;
    }

    let idx = knots.partition_point(|&p| axis(p).0 <= x);
    if idx == 0 {
        return y_first;
    }
    let Some(&p1) = knots.get(idx) else {
        return y_last;
    };
    let (x0, y0) = axis(knots[idx - 1]);
    let (x1, y1) = axis(p1);
    let dx = x1 - x0;
    if dx <= 1e-6 {
        return y1;
    }
    let t = ((x - x0) / dx).clamp(0.0, 1.0);
    y0 + t * (y1 - y0)
}

/// Maps a fractional 0-based editor top line to a preview scroll offset using continuous,
/// monotonic piecewise-linear interpolation across rendered block anchors.
pub(crate) fn editor_line_to_preview_y(
    top_line: f32,
    total_lines: usize,
    anchors: &[BlockScrollAnchor],
    preview_max_scroll: f32,
) -> f32 {
    if !top_line.is_finite()
        || !preview_max_scroll.is_finite()
        || top_line <= 0.0
        || preview_max_scroll <= 0.0
        || total_lines <= 1
    {
        return 0.0;
    }
    let last_line = total_lines.saturating_sub(1) as f32;
    if top_line >= last_line {
        return preview_max_scroll;
    }
    if anchors.is_empty() {
        return ((top_line / last_line) * preview_max_scroll).clamp(0.0, preview_max_scroll);
    }

    let knots = build_scroll_knots(last_line, anchors, preview_max_scroll);
    eval_piecewise_monotonic(&knots, top_line, false).clamp(0.0, preview_max_scroll)
}

/// Maps a preview scroll Y offset back to a fractional 0-based editor top line using continuous,
/// monotonic piecewise-linear interpolation across rendered block anchors.
pub(crate) fn preview_y_to_editor_line(
    preview_y: f32,
    total_lines: usize,
    anchors: &[BlockScrollAnchor],
    preview_max_scroll: f32,
) -> f32 {
    if !preview_y.is_finite()
        || !preview_max_scroll.is_finite()
        || preview_y <= 0.0
        || total_lines <= 1
        || preview_max_scroll <= 0.0
    {
        return 0.0;
    }
    let last_line = total_lines.saturating_sub(1) as f32;
    if preview_y >= preview_max_scroll {
        return last_line;
    }
    if anchors.is_empty() {
        return ((preview_y / preview_max_scroll) * last_line).clamp(0.0, last_line);
    }

    let knots = build_scroll_knots(last_line, anchors, preview_max_scroll);
    eval_piecewise_monotonic(&knots, preview_y, true).clamp(0.0, last_line)
}

/// Normalizes heading text into a GitHub-compatible base anchor slug without deduplication.
pub(crate) fn normalize_heading_slug(text: &str) -> String {
    let mut base = String::with_capacity(text.len());
    for ch in text.trim().chars() {
        if ch.is_alphanumeric() {
            for low in ch.to_lowercase() {
                base.push(low);
            }
        } else if ch == '-' || ch == '_' {
            base.push(ch);
        } else if ch.is_whitespace() {
            base.push('-');
        }
    }
    if base.is_empty() {
        base.push_str("section");
    }
    base
}

/// Generates a GitHub-compatible heading anchor slug, deduplicating collision-free against all
/// previously reserved slugs (`# A`, `# A`, `# A-1` -> `a`, `a-1`, `a-1-1`).
pub(crate) fn slugify_heading(
    text: &str,
    seen_counts: &mut HashMap<String, usize>,
    used_slugs: &mut HashSet<String>,
) -> String {
    let base = normalize_heading_slug(text);
    if used_slugs.insert(base.clone()) {
        seen_counts.entry(base.clone()).or_insert(1);
        return base;
    }
    let mut counter = seen_counts.get(&base).copied().unwrap_or(1).max(1);
    loop {
        let candidate = format!("{base}-{counter}");
        counter += 1;
        if used_slugs.insert(candidate.clone()) {
            seen_counts.insert(base, counter);
            return candidate;
        }
    }
}

/// Resolves a Markdown fenced code block info string (e.g. `"rust,ignore"`, `"c++"`, `"ts"`) to a
/// [`LanguageId`] supported by `crag-syntax`.
pub(crate) fn resolve_fence_language(info_str: &str) -> Option<LanguageId> {
    let raw_tag = info_str
        .split(|c: char| c.is_ascii_whitespace() || c == ',' || c == '{' || c == ';')
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches('.');
    if raw_tag.is_empty() {
        return None;
    }

    let lower = raw_tag.to_ascii_lowercase();
    let aliased = match lower.as_str() {
        "rs" | "rust" => Some(LanguageId::Rust),
        "cs" | "c#" | "csharp" => Some(LanguageId::CSharp),
        "c" | "h" => Some(LanguageId::C),
        "cpp" | "c++" | "cxx" | "cc" | "hpp" | "hxx" => Some(LanguageId::Cpp),
        "go" | "golang" => Some(LanguageId::Go),
        "java" => Some(LanguageId::Java),
        "kt" | "kts" | "kotlin" => Some(LanguageId::Kotlin),
        "swift" => Some(LanguageId::Swift),
        "scala" | "sc" => Some(LanguageId::Scala),
        "dart" => Some(LanguageId::Dart),
        "py" | "python" | "python3" | "py3" => Some(LanguageId::Python),
        "rb" | "ruby" => Some(LanguageId::Ruby),
        "js" | "javascript" | "jsx" | "mjs" | "cjs" => Some(LanguageId::JavaScript),
        "ts" | "typescript" | "mts" | "cts" => Some(LanguageId::TypeScript),
        "tsx" => Some(LanguageId::Tsx),
        "php" => Some(LanguageId::Php),
        "lua" => Some(LanguageId::Lua),
        "zig" => Some(LanguageId::Zig),
        "ex" | "exs" | "elixir" => Some(LanguageId::Elixir),
        "r" => Some(LanguageId::R),
        "hcl" | "tf" | "tfvars" | "terraform" => Some(LanguageId::Hcl),
        "html" | "htm" => Some(LanguageId::Html),
        "css" | "scss" | "less" => Some(LanguageId::Css),
        "json" | "jsonc" | "json5" => Some(LanguageId::Json),
        "sh" | "bash" | "zsh" | "shell" | "console" | "shellsession" => Some(LanguageId::Bash),
        "sql" | "postgres" | "postgresql" | "sqlite" | "mysql" => Some(LanguageId::Sql),
        "ps1" | "psm1" | "pwsh" | "powershell" => Some(LanguageId::PowerShell),
        "hlsl" | "glsl" | "wgsl" | "vert" | "frag" | "shader" => Some(LanguageId::Shader),
        "cmake" => Some(LanguageId::CMake),
        "make" | "makefile" | "mk" => Some(LanguageId::Makefile),
        "docker" | "dockerfile" => Some(LanguageId::Dockerfile),
        "proto" | "protobuf" => Some(LanguageId::Protobuf),
        "gql" | "graphql" => Some(LanguageId::GraphQl),
        "bat" | "cmd" | "batch" => Some(LanguageId::Batch),
        "diff" | "patch" => Some(LanguageId::DiffPatch),
        "md" | "markdown" | "mdx" => Some(LanguageId::Markdown),
        "xml" | "svg" | "xaml" | "plist" => Some(LanguageId::Xml),
        "yml" | "yaml" => Some(LanguageId::Yaml),
        "toml" => Some(LanguageId::Toml),
        "ini" | "cfg" | "conf" | "properties" => Some(LanguageId::IniConf),
        "csv" | "tsv" => Some(LanguageId::Csv),
        "txt" | "text" | "plain" | "plaintext" | "log" => Some(LanguageId::PlainLog),
        _ => None,
    };
    if aliased.is_some() {
        return aliased;
    }
    if let Some(lang) = LanguageId::from_display_name(raw_tag) {
        return Some(lang);
    }
    let synthetic = format!("snippet.{lower}");
    LanguageId::detect_from_path(Path::new(&synthetic))
}

/// Decodes `%XX` URI percent escapes into UTF-8 text (leaving malformed sequences untouched).
pub(crate) fn percent_decode_uri_component(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_owned())
}

/// Strictly percent-decodes a local filesystem URI component, rejecting NUL bytes,
/// ASCII/Unicode control characters, and invalid UTF-8 sequences.
fn percent_decode_strict_local_path(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let byte = if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                i += 3;
                (hi << 4) | lo
            } else {
                let b = bytes[i];
                i += 1;
                b
            }
        } else {
            let b = bytes[i];
            i += 1;
            b
        };
        if byte < 0x20 || byte == 0x7F {
            return None;
        }
        out.push(byte);
    }
    let decoded = String::from_utf8(out).ok()?;
    if decoded.chars().any(char::is_control) {
        return None;
    }
    Some(decoded)
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Normalizes `.` and `..` path components purely lexically without touching the filesystem.
pub(crate) fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {
                    // Stay clamped at filesystem root rather than pushing `..` above root.
                }
                None | Some(Component::ParentDir | Component::CurDir) => {
                    out.push(comp.as_os_str());
                }
            },
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn strip_trusted_windows_verbatim(path: &Path) -> PathBuf {
    if let Some(s) = path.to_str() {
        if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{unc}"));
        }
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path.to_path_buf()
}

fn normalize_allowed_root(path: &Path) -> PathBuf {
    let stripped = strip_trusted_windows_verbatim(path);
    if let Some(s) = stripped.to_str() {
        if has_windows_drive_root(s) && s.contains('\\') {
            return normalize_lexical_path(Path::new(&s.replace('\\', "/")));
        }
    }
    normalize_lexical_path(&stripped)
}

fn path_components_equal(a: Component<'_>, b: Component<'_>) -> bool {
    #[cfg(windows)]
    {
        match (a, b) {
            (Component::Prefix(pa), Component::Prefix(pb)) => {
                pa.as_os_str().to_string_lossy().to_lowercase()
                    == pb.as_os_str().to_string_lossy().to_lowercase()
            }
            (Component::Normal(na), Component::Normal(nb)) => {
                na.to_string_lossy().to_lowercase() == nb.to_string_lossy().to_lowercase()
            }
            _ => a == b,
        }
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

fn lexical_paths_equal(a: &Path, b: &Path) -> bool {
    let mut ca = a.components();
    let mut cb = b.components();
    loop {
        match (ca.next(), cb.next()) {
            (Some(x), Some(y)) => {
                if !path_components_equal(x, y) {
                    return false;
                }
            }
            (None, None) => return true,
            _ => return false,
        }
    }
}

/// Returns `true` when lexically normalized `candidate` lies strictly underneath lexically
/// normalized `root` without any `..` escape components and without touching the filesystem.
fn is_lexically_contained(candidate: &Path, root: &Path) -> bool {
    if candidate.as_os_str().is_empty() || root.as_os_str().is_empty() {
        return false;
    }
    let mut cand_comps = candidate.components();
    let mut had_root_comp = false;
    for rc in root.components() {
        had_root_comp = true;
        let Some(cc) = cand_comps.next() else {
            return false;
        };
        if !path_components_equal(cc, rc) {
            return false;
        }
    }
    if !had_root_comp {
        return false;
    }
    let mut had_child = false;
    for rem in cand_comps {
        match rem {
            Component::ParentDir | Component::Prefix(_) => return false,
            Component::Normal(_) => had_child = true,
            Component::RootDir | Component::CurDir => {}
        }
    }
    had_child
}

fn compute_allowed_image_roots(
    base_dir: Option<&Path>,
    project_root: Option<&Path>,
) -> Vec<PathBuf> {
    let mut roots = Vec::with_capacity(2);
    if let Some(base) = base_dir {
        if !base.as_os_str().is_empty() {
            let norm = normalize_allowed_root(base);
            if !norm.as_os_str().is_empty() {
                roots.push(norm);
            }
        }
    }
    if let Some(root) = project_root {
        if !root.as_os_str().is_empty() {
            let norm = normalize_allowed_root(root);
            if !norm.as_os_str().is_empty() && !roots.iter().any(|r| lexical_paths_equal(r, &norm))
            {
                roots.push(norm);
            }
        }
    }
    roots
}

/// Returns `true` if `s` has a Windows drive letter prefix such as `C:/...` or `C:\...`.
fn has_windows_drive_root(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\')
}

/// Returns `true` if `s` looks like a UNC path, Windows device/verbatim path, NT object prefix,
/// Windows drive-relative path (`C:foo` or `\foo`), or contains NTFS alternate data streams or
/// Windows reserved device filenames.
fn has_disallowed_local_image_syntax(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() {
        return true;
    }
    // Reject UNC (`\\server\share`, `//server/share`, `\/...`, `/\...`), verbatim/device
    // prefixes (`\\?\`, `\\.\`, `//?/`, `//./`), and any leading backslash (`\foo`, `\??\...`).
    if b[0] == b'\\' {
        return true;
    }
    if b[0] == b'/' && b.get(1).is_some_and(|&c| c == b'/' || c == b'\\') {
        return true;
    }
    // Reject NT object manager prefix `/??/...`
    if s.starts_with("/??/") || s.starts_with("/??\\") {
        return true;
    }
    // Reject Windows drive-relative paths (`C:foo.png` without slash) and colons anywhere outside
    // a leading `X:/` or `X:\` drive prefix (blocks NTFS ADS `file.png:stream` & stray schemes).
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        if !matches!(b.get(2), Some(b'/' | b'\\')) {
            return true;
        }
        if s[2..].contains(':') {
            return true;
        }
    } else if s.contains(':') {
        return true;
    }
    // Reject Windows reserved DOS device names (CON, PRN, AUX, NUL, COM1..9, LPT1..9) in any segment.
    let tail = if has_windows_drive_root(s) {
        &s[3..]
    } else {
        s
    };
    for seg in tail.split(['/', '\\']) {
        let trimmed = seg.trim_end_matches(['.', ' ']);
        let stem = trimmed.split('.').next().unwrap_or("");
        if is_windows_reserved_device_name(stem) {
            return true;
        }
    }
    false
}

fn is_windows_reserved_device_name(stem: &str) -> bool {
    let b = stem.as_bytes();
    stem.eq_ignore_ascii_case("CON")
        || stem.eq_ignore_ascii_case("PRN")
        || stem.eq_ignore_ascii_case("AUX")
        || stem.eq_ignore_ascii_case("NUL")
        || (b.len() == 4
            && (b[..3].eq_ignore_ascii_case(b"COM") || b[..3].eq_ignore_ascii_case(b"LPT"))
            && matches!(b[3], b'1'..=b'9'))
}

/// Detects an explicit URI scheme (`scheme:...`) while avoiding false positives on Windows drive
/// paths (`C:\foo` or `C:/foo`) and `file.rs:42` goto suffixes.
fn detect_uri_scheme(dest: &str) -> Option<&str> {
    let colon = dest.find(':')?;
    // Single-letter ASCII prefixes like `C:\...` or `C:/...` are Windows drive letters.
    if colon == 1 && dest.as_bytes()[0].is_ascii_alphabetic() {
        let next = dest.as_bytes().get(2).copied();
        if matches!(next, Some(b'/' | b'\\')) {
            return None;
        }
    }
    let prefix = &dest[..colon];
    if prefix.is_empty() {
        return None;
    }
    // Check RFC 3986 scheme syntax: ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )
    let mut chars = prefix.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    // Reject `file.rs:42` (contains `.` followed by digits after `:`) as a goto-line suffix, not a scheme.
    if prefix.contains('.')
        && dest[colon + 1..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
    {
        return None;
    }
    if chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        // Require either `://`, `mailto:`, `javascript:`, `vbscript:`, `data:`, `file:`, or non-digit after `:`
        let rest = &dest[colon + 1..];
        if rest.starts_with("//")
            || prefix.eq_ignore_ascii_case("mailto")
            || prefix.eq_ignore_ascii_case("javascript")
            || prefix.eq_ignore_ascii_case("vbscript")
            || prefix.eq_ignore_ascii_case("data")
            || prefix.eq_ignore_ascii_case("file")
            || prefix.eq_ignore_ascii_case("tel")
            || (!rest.is_empty() && !rest.chars().next().is_some_and(|c| c.is_ascii_digit()))
        {
            return Some(prefix);
        }
    }
    None
}

/// Parses GitHub-style line/column fragments such as `L42`, `L42C5`, `L42-L50` into 0-based `(line, col)`.
fn parse_line_fragment(fragment: &str) -> Option<(usize, Option<usize>)> {
    let trimmed = fragment.trim();
    let rest = trimmed
        .strip_prefix('L')
        .or_else(|| trimmed.strip_prefix('l'))?;
    // Allow range suffix like `L42-L50` or `L42-50` by taking the start segment before `-`.
    let start_part = rest.split('-').next().unwrap_or(rest);
    if let Some((line_str, col_str)) = start_part
        .split_once('C')
        .or_else(|| start_part.split_once('c'))
    {
        let line_1 = line_str.parse::<usize>().ok()?;
        let col_1 = col_str.parse::<usize>().ok()?;
        if line_1 == 0 {
            return None;
        }
        return Some((line_1 - 1, Some(col_1.saturating_sub(1))));
    }
    let line_1 = start_part.parse::<usize>().ok()?;
    if line_1 == 0 {
        return None;
    }
    Some((line_1 - 1, None))
}

/// Classified navigation target for a clicked Markdown link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MarkdownLinkTarget {
    Noop,
    Anchor(String),
    ExternalUrl(String),
    WorkspaceFile {
        path: PathBuf,
        line: Option<usize>,
        col: Option<usize>,
        heading_slug: Option<String>,
    },
    UnsupportedScheme(String),
}

/// Classifies a Markdown link destination without touching the filesystem.
pub(crate) fn classify_markdown_link(
    raw_dest: &str,
    base_dir: Option<&Path>,
    project_root: Option<&Path>,
) -> MarkdownLinkTarget {
    let dest = raw_dest.trim();
    if dest.is_empty() {
        return MarkdownLinkTarget::Noop;
    }

    if let Some(frag) = dest.strip_prefix('#') {
        let decoded = percent_decode_uri_component(frag).trim().to_lowercase();
        if decoded.is_empty() {
            return MarkdownLinkTarget::Noop;
        }
        return MarkdownLinkTarget::Anchor(decoded);
    }

    if let Some(scheme) = detect_uri_scheme(dest) {
        if scheme.eq_ignore_ascii_case("http")
            || scheme.eq_ignore_ascii_case("https")
            || scheme.eq_ignore_ascii_case("mailto")
        {
            return MarkdownLinkTarget::ExternalUrl(dest.to_owned());
        }
        return MarkdownLinkTarget::UnsupportedScheme(scheme.to_ascii_lowercase());
    }

    let (raw_path_and_query, frag_opt) = match dest.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (dest, None),
    };
    let raw_path_only = raw_path_and_query
        .split_once('?')
        .map_or(raw_path_and_query, |(p, _)| p);
    let decoded_path = percent_decode_uri_component(raw_path_only);

    let (mut line, mut col, mut heading_slug) = (None, None, None);
    if let Some(frag) = frag_opt {
        let frag_dec = percent_decode_uri_component(frag);
        if let Some((l, c)) = parse_line_fragment(&frag_dec) {
            line = Some(l);
            col = c;
        } else {
            let slug = frag_dec.trim().to_lowercase();
            if !slug.is_empty() {
                heading_slug = Some(slug);
            }
        }
    }

    let (clean_path_str, goto_line, goto_col) = if line.is_none() {
        let (p, l_opt, c_opt) = parse_goto_suffix(&decoded_path);
        (
            p,
            l_opt.map(|l| l.saturating_sub(1)),
            c_opt.map(|c| c.saturating_sub(1)),
        )
    } else {
        (decoded_path.as_str(), None, None)
    };
    if line.is_none() {
        line = goto_line;
        col = goto_col;
    }

    let path_str = clean_path_str.trim();
    if path_str.is_empty() {
        return heading_slug.map_or(MarkdownLinkTarget::Noop, MarkdownLinkTarget::Anchor);
    }

    let resolved = resolve_local_path_lexically(path_str, base_dir, project_root);
    MarkdownLinkTarget::WorkspaceFile {
        path: resolved,
        line,
        col,
        heading_slug,
    }
}

fn resolve_local_path_lexically(
    path_str: &str,
    base_dir: Option<&Path>,
    project_root: Option<&Path>,
) -> PathBuf {
    let raw_p = Path::new(path_str);
    // Treat root-relative `/docs/foo.md` as project-root-relative when a project is open
    // (while leaving Windows `C:\...` drive paths untouched).
    if let Some(stripped) = path_str.strip_prefix('/') {
        if let Some(root) = project_root {
            return normalize_lexical_path(&root.join(stripped));
        }
    }
    if raw_p.is_absolute() {
        return normalize_lexical_path(raw_p);
    }
    if let Some(base) = base_dir.or(project_root) {
        return normalize_lexical_path(&base.join(raw_p));
    }
    normalize_lexical_path(raw_p)
}

/// Request metadata for off-thread canonicalized containment check and decoding of a local image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocalMarkdownImageReq {
    pub(crate) path: PathBuf,
    pub(crate) allowed_roots: Vec<PathBuf>,
}

/// Resolved source classification for an inline or standalone Markdown image (`![alt](dest)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MarkdownImageSource {
    LocalPath {
        path: PathBuf,
        allowed_roots: Vec<PathBuf>,
    },
    RemoteUrl(String),
    SkippedCap(String),
    Unsupported(String),
}

/// Classifies an image destination (`![alt](dest)`) purely lexically without touching the filesystem.
///
/// Rejects UNC paths, Windows device/verbatim prefixes, `file:` URLs, NUL/control bytes,
/// untitled buffers with no open project root, and any path escaping `allowed_roots`.
pub(crate) fn resolve_markdown_image_source(
    raw_dest: &str,
    base_dir: Option<&Path>,
    project_root: Option<&Path>,
) -> MarkdownImageSource {
    let dest = raw_dest.trim();
    if dest.is_empty() {
        return MarkdownImageSource::Unsupported(String::new());
    }
    if let Some(scheme) = detect_uri_scheme(dest) {
        if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
            return MarkdownImageSource::RemoteUrl(dest.to_owned());
        }
        return MarkdownImageSource::Unsupported(dest.to_owned());
    }

    let no_frag = dest.split_once('#').map_or(dest, |(p, _)| p);
    let path_only = no_frag.split_once('?').map_or(no_frag, |(p, _)| p);
    let Some(decoded) = percent_decode_strict_local_path(path_only) else {
        return MarkdownImageSource::Unsupported(dest.to_owned());
    };
    let trimmed = decoded.trim();
    if trimmed.is_empty()
        || detect_uri_scheme(trimmed).is_some()
        || has_disallowed_local_image_syntax(trimmed)
    {
        return MarkdownImageSource::Unsupported(dest.to_owned());
    }

    let allowed_roots = compute_allowed_image_roots(base_dir, project_root);
    if allowed_roots.is_empty() {
        // Never fall back to process CWD when both base_dir and project_root are absent.
        return MarkdownImageSource::Unsupported(dest.to_owned());
    }

    // Normalize separators to `/` so backslash traversal (`..\secret.png`) behaves identically
    // across Windows, Linux, and macOS.
    let slash_norm = trimmed.replace('\\', "/");
    let norm_base = base_dir
        .filter(|p| !p.as_os_str().is_empty())
        .map(normalize_allowed_root);
    let norm_root = project_root
        .filter(|p| !p.as_os_str().is_empty())
        .map(normalize_allowed_root);

    let resolved = if let Some(stripped) = slash_norm.strip_prefix('/') {
        if let Some(ref root) = norm_root {
            normalize_lexical_path(&root.join(stripped))
        } else {
            normalize_lexical_path(Path::new(&slash_norm))
        }
    } else if has_windows_drive_root(&slash_norm) || Path::new(&slash_norm).is_absolute() {
        normalize_lexical_path(Path::new(&slash_norm))
    } else if let Some(anchor) = norm_base.as_deref().or(norm_root.as_deref()) {
        normalize_lexical_path(&anchor.join(&slash_norm))
    } else {
        return MarkdownImageSource::Unsupported(dest.to_owned());
    };

    if !allowed_roots
        .iter()
        .any(|root| is_lexically_contained(&resolved, root))
    {
        return MarkdownImageSource::Unsupported(dest.to_owned());
    }

    if detect_image_format_from_path(&resolved).is_some() {
        MarkdownImageSource::LocalPath {
            path: resolved,
            allowed_roots,
        }
    } else {
        MarkdownImageSource::Unsupported(dest.to_owned())
    }
}

/// Validated external URL metadata prepared for the confirmation modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SanitizedExternalUrl {
    pub(crate) url: String,
    pub(crate) scheme: String,
    pub(crate) host_display: String,
    pub(crate) display_url: String,
    pub(crate) has_userinfo_or_escapes: bool,
}

fn is_deceptive_or_control_char(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            // Unicode bidirectional controls & isolates
            '\u{061C}'
                | '\u{200E}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                // Zero-width / invisible formatting chars
                | '\u{00AD}'
                | '\u{200B}'..='\u{200D}'
                | '\u{2060}'..='\u{2064}'
                | '\u{FEFF}'
        )
}

fn escape_deceptive_chars(s: &str) -> (String, bool) {
    let mut out = String::with_capacity(s.len());
    let mut escaped_any = false;
    for ch in s.chars() {
        if is_deceptive_or_control_char(ch) {
            escaped_any = true;
            let _ = write!(out, "\\u{{{:04X}}}", ch as u32);
        } else {
            out.push(ch);
        }
    }
    (out, escaped_any)
}

fn validate_http_authority(authority: &str) -> Result<(&str, bool), String> {
    if authority.is_empty() {
        return Err("External URL is missing a host".to_owned());
    }
    if authority.contains('\\') {
        return Err("External URL authority contains an invalid backslash".to_owned());
    }
    let (has_userinfo, host_port) = match authority.rsplit_once('@') {
        Some((_, hp)) => (true, hp),
        None => (false, authority),
    };
    if host_port.is_empty() {
        return Err("External URL is missing a host".to_owned());
    }

    if host_port.starts_with('[') {
        let Some(close_idx) = host_port.find(']') else {
            return Err("External URL has an unclosed IPv6 host literal".to_owned());
        };
        let inside = &host_port[1..close_idx];
        if inside.is_empty()
            || !inside
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        {
            return Err("External URL has an invalid IPv6 host literal".to_owned());
        }
        let after = &host_port[close_idx + 1..];
        if !after.is_empty() {
            let Some(port_str) = after.strip_prefix(':') else {
                return Err("External URL has trailing characters after IPv6 host".to_owned());
            };
            if port_str.is_empty()
                || !port_str.bytes().all(|b| b.is_ascii_digit())
                || port_str.parse::<u16>().is_err()
            {
                return Err("External URL has an invalid port number".to_owned());
            }
        }
        return Ok((host_port, has_userinfo));
    }

    if host_port.contains('[') || host_port.contains(']') {
        return Err("External URL host contains invalid brackets".to_owned());
    }

    let raw_host = match host_port.split_once(':') {
        Some((h, port_str)) => {
            if port_str.is_empty()
                || !port_str.bytes().all(|b| b.is_ascii_digit())
                || port_str.parse::<u16>().is_err()
            {
                return Err("External URL has an invalid port number".to_owned());
            }
            h
        }
        None => host_port,
    };

    if raw_host.is_empty()
        || raw_host == "."
        || raw_host == ".."
        || raw_host.contains("..")
        || raw_host.starts_with('.')
        || raw_host.contains(['/', '\\', '?', '#', '@'])
    {
        return Err("External URL has an invalid host".to_owned());
    }

    Ok((host_port, has_userinfo))
}

fn validate_mailto_recipients(after_scheme: &str) -> Result<&str, String> {
    let addr_part = after_scheme
        .split_once('?')
        .map_or(after_scheme, |(addrs, _)| addrs);
    if addr_part.is_empty() {
        return Err("External mailto URL is missing a recipient".to_owned());
    }
    for recipient in addr_part.split(',') {
        let Some((local, domain)) = recipient.split_once('@') else {
            return Err("External mailto URL has an invalid recipient address".to_owned());
        };
        if local.is_empty() || domain.is_empty() || domain.contains('@') {
            return Err("External mailto URL has an invalid recipient address".to_owned());
        }
    }
    Ok(addr_part)
}

/// Validates and sanitizes an external URL (`http`, `https`, or `mailto`) before showing the
/// external link confirmation modal or opening it via the OS handler.
pub(crate) fn inspect_external_url(raw: &str) -> Result<SanitizedExternalUrl, String> {
    if raw.trim().is_empty() {
        return Err("External URL is empty".to_owned());
    }
    let trimmed = raw.trim_matches(' ');
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Err("External URL contains invalid control characters".to_owned());
    }
    if trimmed.contains(' ') {
        return Err("External URL contains unencoded whitespace".to_owned());
    }

    let Some(colon) = trimmed.find(':') else {
        return Err("External URL is missing a scheme".to_owned());
    };
    let scheme = trimmed[..colon].to_ascii_lowercase();
    let after_scheme = &trimmed[colon + 1..];

    let (raw_host_display, has_userinfo) = match scheme.as_str() {
        "http" | "https" => {
            let Some(after_slashes) = after_scheme.strip_prefix("//") else {
                return Err("External HTTP(S) URL must start with '//'".to_owned());
            };
            let auth_end = after_slashes
                .find(['/', '?', '#'])
                .unwrap_or(after_slashes.len());
            let authority = &after_slashes[..auth_end];
            validate_http_authority(authority)?
        }
        "mailto" => (validate_mailto_recipients(after_scheme)?, false),
        _ => return Err(format!("Unsupported external URL scheme: {scheme}")),
    };

    let (display_url, url_had_escapes) = escape_deceptive_chars(trimmed);
    let (host_display, host_had_escapes) = escape_deceptive_chars(raw_host_display);
    let has_userinfo_or_escapes = has_userinfo || url_had_escapes || host_had_escapes;

    Ok(SanitizedExternalUrl {
        url: trimmed.to_owned(),
        scheme,
        host_display,
        display_url,
        has_userinfo_or_escapes,
    })
}

/// Validates a GFM task checkbox marker (`[ ]`, `[\t]`, `[x]`, `[X]`) in `rope` at
/// `marker_byte_offset..marker_byte_offset + marker_byte_len`, checking both buffer version
/// and expected checked state without materializing the full rope.
///
/// Returns `Some((inner_start_byte, inner_end_byte, replacement))` — the byte range of the
/// inner character(s) between `[` and `]` in `rope` and the replacement text (`"x"` or `" "`).
pub(crate) fn compute_task_checkbox_toggle_in_rope(
    rope: &Rope,
    expected_version: u64,
    actual_version: u64,
    marker_byte_offset: usize,
    marker_byte_len: usize,
    expected_checked: bool,
) -> Option<(usize, usize, &'static str)> {
    if expected_version != actual_version {
        return None;
    }
    if !(3..=8).contains(&marker_byte_len) {
        return None;
    }
    let marker_end = marker_byte_offset.checked_add(marker_byte_len)?;
    if marker_end > rope.len_bytes() {
        return None;
    }
    let start_char = rope.try_byte_to_char(marker_byte_offset).ok()?;
    let end_char = rope.try_byte_to_char(marker_end).ok()?;
    if rope.char_to_byte(start_char) != marker_byte_offset
        || rope.char_to_byte(end_char) != marker_end
    {
        return None;
    }
    let marker_str = rope.slice(start_char..end_char).to_string();
    let bytes = marker_str.as_bytes();
    if bytes.len() != marker_byte_len || bytes.first() != Some(&b'[') || bytes.last() != Some(&b']')
    {
        return None;
    }
    let inner = &marker_str[1..marker_str.len() - 1];
    let (actual_checked, replacement) = match inner {
        " " | "\t" => (false, "x"),
        "x" | "X" => (true, " "),
        s if s.chars().count() == 1
            && s.chars()
                .all(|c| c.is_whitespace() && c != '\n' && c != '\r') =>
        {
            (false, "x")
        }
        _ => return None,
    };
    if actual_checked != expected_checked {
        return None;
    }
    Some((marker_byte_offset + 1, marker_end - 1, replacement))
}
