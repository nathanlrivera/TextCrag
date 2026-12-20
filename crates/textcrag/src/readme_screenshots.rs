//! Headless README screenshot and animated GIF generator (`Basalt Monolith` theme).
//!
//! Run on demand with:
//! `cargo test -p textcrag generate_readme_screenshots -- --ignored --nocapture`

use crate::app::{init_app_context, TextCragApp};
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crate::popups::search_all::SearchAllTab;
use crate::tests::{rasterize_egui_png, rasterize_egui_rgba, update_test_textures};
use crate::widgets;
use crag_core::ThemeKind;
use crag_search::LexicalContextFilter;
use crag_vcs::{
    compute_diff, ChangedFileEntry, CommitGraphRow, FileVcsStatus, GraphEdge, HunkKind,
    MergeRegionKind, MergeResolution, RefBadge, RefKind, ThreeWayDocument,
};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

fn theme_shell_bg_rgba(theme: ThemeKind) -> [u8; 4] {
    crate::theme::ThemePalette::for_theme(theme, 14.0)
        .shell_bg
        .to_array()
}
const SHOWCASE_WORKSPACE_STATUS: &str = "Opened workspace: ~/projects/TextCrag";

fn set_neutral_showcase_status(app: &mut TextCragApp) {
    app.runtime.status_msg = SHOWCASE_WORKSPACE_STATUS.into();
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

fn pump_frames(
    app: &mut TextCragApp,
    ctx: &egui::Context,
    inp: &egui::RawInput,
    textures: &mut HashMap<egui::TextureId, (usize, usize, Vec<[u8; 4]>)>,
    t: &mut f64,
    frames: usize,
) -> Option<egui::FullOutput> {
    let mut last = None;
    for _ in 0..frames {
        *t += 0.1;
        let mut frame_inp = inp.clone();
        frame_inp.time = Some(*t);
        let mut out = ctx.run_ui(frame_inp, |ui| app.render_frame(ui));
        update_test_textures(textures, &mut out.textures_delta);
        last = Some(out);
    }
    last
}

fn populate_showcase_commit_graph(app: &mut TextCragApp) {
    app.panels.git_log_pane.branch_list = vec![
        "master".into(),
        "feat/agent-diff-ux".into(),
        "fix/log-filter-ctx".into(),
    ];
    app.panels.git_log_pane.rows = vec![
        CommitGraphRow {
            oid: "a84f2c1093e1d7a2b5c9f4120084e19f73c10d22".into(),
            short_oid: "a84f2c1".into(),
            summary: "Merge branch 'feat/agent-diff-ux' into master".into(),
            message: "Merge branch 'feat/agent-diff-ux' into master".into(),
            author: "Nathan Rivera".into(),
            email: "nathan@example.com".into(),
            timestamp: 1_796_390_400,
            parents: vec!["9c31b04".into(), "4e72a19".into()],
            lane: 0,
            color_idx: 0,
            max_lanes: 2,
            edges: vec![
                GraphEdge {
                    from_lane: 0,
                    to_lane: 0,
                    color_idx: 0,
                    is_merge: false,
                },
                GraphEdge {
                    from_lane: 0,
                    to_lane: 1,
                    color_idx: 1,
                    is_merge: true,
                },
            ],
            refs: vec![
                RefBadge {
                    name: "HEAD -> master".into(),
                    kind: RefKind::Head,
                },
                RefBadge {
                    name: "origin/master".into(),
                    kind: RefKind::RemoteBranch,
                },
                RefBadge {
                    name: "v1.0.0".into(),
                    kind: RefKind::Tag,
                },
            ],
        },
        CommitGraphRow {
            oid: "4e72a19b2c8104f9a3d11874c205e9a1b044f111".into(),
            short_oid: "4e72a19".into(),
            summary: "Add partial line & hunk staging from diff gutter".into(),
            message: "Add partial line & hunk staging from diff gutter".into(),
            author: "Nathan Rivera".into(),
            email: "nathan@example.com".into(),
            timestamp: 1_796_386_800,
            parents: vec!["9c31b04".into()],
            lane: 1,
            color_idx: 1,
            max_lanes: 2,
            edges: vec![
                GraphEdge {
                    from_lane: 0,
                    to_lane: 0,
                    color_idx: 0,
                    is_merge: false,
                },
                GraphEdge {
                    from_lane: 1,
                    to_lane: 0,
                    color_idx: 1,
                    is_merge: false,
                },
            ],
            refs: vec![RefBadge {
                name: "feat/agent-diff-ux".into(),
                kind: RefKind::LocalBranch,
            }],
        },
        CommitGraphRow {
            oid: "9c31b04e812d0a5b7f332c190e84a7712b99c300".into(),
            short_oid: "9c31b04".into(),
            summary: "Support surrounding context lines in live log filter".into(),
            message: "Support surrounding context lines in live log filter".into(),
            author: "Nathan Rivera".into(),
            email: "nathan@example.com".into(),
            timestamp: 1_796_379_600,
            parents: vec!["7d19e88".into()],
            lane: 0,
            color_idx: 0,
            max_lanes: 2,
            edges: vec![
                GraphEdge {
                    from_lane: 0,
                    to_lane: 0,
                    color_idx: 0,
                    is_merge: false,
                },
                GraphEdge {
                    from_lane: 0,
                    to_lane: 1,
                    color_idx: 2,
                    is_merge: true,
                },
            ],
            refs: vec![],
        },
        CommitGraphRow {
            oid: "7d19e881a5c0f32e8b44109d2c77b61a4e001920".into(),
            short_oid: "7d19e88".into(),
            summary: "Preserve key order and precision in JSON formatter".into(),
            message: "Preserve key order and precision in JSON formatter".into(),
            author: "Nathan Rivera".into(),
            email: "nathan@example.com".into(),
            timestamp: 1_796_372_400,
            parents: vec!["f5cec27".into()],
            lane: 0,
            color_idx: 0,
            max_lanes: 2,
            edges: vec![
                GraphEdge {
                    from_lane: 0,
                    to_lane: 0,
                    color_idx: 0,
                    is_merge: false,
                },
                GraphEdge {
                    from_lane: 1,
                    to_lane: 0,
                    color_idx: 2,
                    is_merge: false,
                },
            ],
            refs: vec![RefBadge {
                name: "fix/log-filter-ctx".into(),
                kind: RefKind::LocalBranch,
            }],
        },
        CommitGraphRow {
            oid: "f5cec2781104a93be4c7d2015a66e89b1d402100".into(),
            short_oid: "f5cec27".into(),
            summary: "Initial commit".into(),
            message: "Initial commit".into(),
            author: "Nathan Rivera".into(),
            email: "nathan@example.com".into(),
            timestamp: 1_796_365_200,
            parents: vec![],
            lane: 0,
            color_idx: 0,
            max_lanes: 1,
            edges: vec![],
            refs: vec![],
        },
    ];
    app.panels.git_log_pane.selected_idx = 0;
    app.panels.git_log_pane.selected_oid = Some(app.panels.git_log_pane.rows[0].oid.clone());
    app.panels.git_log_pane.selected_commit_files = vec![
        (
            "crates/textcrag/src/app/diff_ops.rs".into(),
            FileVcsStatus::Modified,
        ),
        (
            "crates/textcrag/src/theme.rs".into(),
            FileVcsStatus::Modified,
        ),
        (
            "crates/crag-vcs/src/merge3/mod.rs".into(),
            FileVcsStatus::Modified,
        ),
        (
            "crates/crag-search/src/log_filter.rs".into(),
            FileVcsStatus::Added,
        ),
    ];
}

fn populate_showcase_commit_pane(app: &mut TextCragApp, root: &Path) {
    app.panels.commit_pane.head_commit = Some((
        "a84f2c1".into(),
        "Merge branch 'feat/agent-diff-ux' into master".into(),
    ));
    let left_a = "fn apply_hunk(buf: &mut TextBuffer) {\n    buf.stage_line(1);\n}\n";
    let right_a =
        "fn apply_hunk(buf: &mut TextBuffer, hunk: usize) {\n    buf.stage_hunk(hunk);\n}\n";
    let left_b = "pub const ACCENT: Color32 = Color32::from_rgb(0x4F, 0x8C, 0xFF);\n";
    let right_b = "pub const ACCENT: Color32 = Color32::from_rgb(0x5B, 0x9B, 0xFA);\n";
    let left_c = "pub fn can_resolve(&self) -> bool {\n    self.unresolved == 0\n}\n";
    let right_c =
        "pub fn can_resolve(&self) -> bool {\n    self.unresolved == 0 && self.pending == 0\n}\n";
    app.panels.commit_pane.sync_files(vec![
        ChangedFileEntry {
            rel_path: "crates/textcrag/src/theme.rs".into(),
            abs_path: root
                .join("crates")
                .join("textcrag")
                .join("src")
                .join("theme.rs"),
            status: FileVcsStatus::Modified,
            is_staged: true,
            has_unstaged: false,
            head_text: left_b.into(),
            working_text: right_b.into(),
            hunks: compute_diff(left_b, right_b)
                .hunks
                .into_iter()
                .filter(|h| h.kind != HunkKind::Unchanged)
                .collect(),
        },
        ChangedFileEntry {
            rel_path: "crates/textcrag/src/app/diff_ops.rs".into(),
            abs_path: root
                .join("crates")
                .join("textcrag")
                .join("src")
                .join("app")
                .join("diff_ops.rs"),
            status: FileVcsStatus::Modified,
            is_staged: false,
            has_unstaged: true,
            head_text: left_a.into(),
            working_text: right_a.into(),
            hunks: compute_diff(left_a, right_a)
                .hunks
                .into_iter()
                .filter(|h| h.kind != HunkKind::Unchanged)
                .collect(),
        },
        ChangedFileEntry {
            rel_path: "crates/crag-vcs/src/merge3/mod.rs".into(),
            abs_path: root
                .join("crates")
                .join("crag-vcs")
                .join("src")
                .join("merge3")
                .join("mod.rs"),
            status: FileVcsStatus::Modified,
            is_staged: false,
            has_unstaged: true,
            head_text: left_c.into(),
            working_text: right_c.into(),
            hunks: compute_diff(left_c, right_c)
                .hunks
                .into_iter()
                .filter(|h| h.kind != HunkKind::Unchanged)
                .collect(),
        },
    ]);
    app.panels.commit_pane.selected_rel = Some("crates/textcrag/src/theme.rs".into());
    app.panels.commit_pane.message =
        "Review agent changes: refine intra-line diff contrast & hunk staging".into();
}

fn open_showcase_diff_tab(
    app: &mut TextCragApp,
    theme_rs: &Path,
) -> widgets::tabs_and_splits::DiffTabId {
    let diff_left = concat!(
        "pub struct ThemePalette {\n",
        "    pub bg_editor: Color32,\n",
        "    pub bg_chrome: Color32,\n",
        "    pub accent: Color32,\n",
        "    pub border_subtle: Color32,\n",
        "}\n",
        "// unchanged palette field 01\n",
        "// unchanged palette field 02\n",
        "// unchanged palette field 03\n",
        "// unchanged palette field 04\n",
        "// unchanged palette field 05\n",
        "// unchanged palette field 06\n",
        "// unchanged palette field 07\n",
        "// unchanged palette field 08\n",
        "// unchanged palette field 09\n",
        "// unchanged palette field 10\n",
        "// unchanged palette field 11\n",
        "// unchanged palette field 12\n",
        "impl ThemePalette {\n",
        "    pub fn diff_alpha() -> u8 {\n",
        "        28\n",
        "    }\n",
        "\n",
        "    pub fn status_text(dirty: bool) -> &'static str {\n",
        "        if dirty { \"modified\" } else { \"clean\" }\n",
        "    }\n",
        "}\n",
    );
    let diff_right = concat!(
        "pub struct ThemePalette {\n",
        "    pub bg_editor: Color32,\n",
        "    pub bg_chrome: Color32,\n",
        "    pub accent: Color32,\n",
        "    pub accent_muted: Color32,\n",
        "    pub border_subtle: Color32,\n",
        "}\n",
        "// unchanged palette field 01\n",
        "// unchanged palette field 02\n",
        "// unchanged palette field 03\n",
        "// unchanged palette field 04\n",
        "// unchanged palette field 05\n",
        "// unchanged palette field 06\n",
        "// unchanged palette field 07\n",
        "// unchanged palette field 08\n",
        "// unchanged palette field 09\n",
        "// unchanged palette field 10\n",
        "// unchanged palette field 11\n",
        "// unchanged palette field 12\n",
        "impl ThemePalette {\n",
        "    pub fn diff_alpha(hc: bool) -> u8 {\n",
        "        if hc { 64 } else { 42 }\n",
        "    }\n",
        "\n",
        "    pub fn status_text(dirty: bool) -> &'static str {\n",
        "        if dirty { \"unsaved\" } else { \"saved\" }\n",
        "    }\n",
        "}\n",
    );
    let did = app.open_diff_tab(DiffTabSpec {
        dedup_key: Some("readme_showcase_diff".into()),
        tab_title: "Diff: theme.rs".into(),
        tooltip: "Git Diff — crates/textcrag/src/theme.rs (HEAD vs Working)".into(),
        left: DiffPaneSpec {
            label: "HEAD".into(),
            text: diff_left,
            editable: false,
        },
        right: DiffPaneSpec {
            label: "crates/textcrag/src/theme.rs".into(),
            text: diff_right,
            editable: true,
        },
        target_right_path: Some(theme_rs.to_path_buf()),
    });
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&did) {
        d.collapse_unchanged = true;
        d.recompute_diff_and_folds();
    }
    did
}

fn sample_agent_log_text() -> &'static str {
    concat!(
        "13:18:01.104 INFO  harness Starting workspace check\n",
        "13:18:01.219 DEBUG vfs     Loaded 42 files (0.8 ms)\n",
        "13:18:01.344 INFO  syntax  Initialized 42 grammars\n",
        "13:18:01.512 DEBUG vcs     HEAD a84f2c1, 3 dirty files\n",
        "13:18:01.890 WARN  merge   Pending conflict in theme.rs\n",
        "13:18:02.015 INFO  search  Parallel grep: 128 hits (14 ms)\n",
        "13:18:02.411 DEBUG patch   Applied hunk 2/3 to merge3.rs\n",
        "13:18:02.774 ERROR verify  test_hunk_stage failed (got 1)\n",
        "13:18:02.779 DEBUG verify  Frame: commit_and_stage:184\n",
        "13:18:03.102 INFO  patch   Re-reading hunk header offsets\n",
        "13:18:03.488 WARN  fs      External edit on merge3/mod.rs\n",
        "13:18:03.905 INFO  patch   Updated staging range 42..58\n",
        "13:18:04.221 DEBUG runner  Re-running crag-vcs tests\n",
        "13:18:04.618 INFO  runner  test_hunk_stage ... ok\n",
        "13:18:04.930 ERROR rpc     Symbol cache timeout (offline)\n",
        "13:18:05.004 INFO  rpc     Using local tree-sitter index\n",
        "13:18:05.312 DEBUG json    Formatted payload (lossless)\n",
        "13:18:05.815 INFO  runner  All 48 checks passed\n",
    )
}

fn sample_three_way_blobs() -> (&'static str, &'static str, &'static str) {
    let base = concat!(
        "pub struct AgentReviewConfig {\n",
        "    pub max_diff_bytes: usize,\n",
        "    pub auto_stage_clean: bool,\n",
        "    pub context_lines: usize,\n",
        "    pub show_inline_diff: bool,\n",
        "    pub timeout_secs: u64,\n",
        "}\n",
        "\n",
        "impl Default for AgentReviewConfig {\n",
        "    fn default() -> Self {\n",
        "        Self {\n",
        "            max_diff_bytes: 2 * 1024 * 1024,\n",
        "            auto_stage_clean: false,\n",
        "            context_lines: 3,\n",
        "            show_inline_diff: true,\n",
        "            timeout_secs: 30,\n",
        "        }\n",
        "    }\n",
        "}\n",
    );
    let ours = concat!(
        "pub struct AgentReviewConfig {\n",
        "    pub max_diff_bytes: usize,\n",
        "    pub auto_stage_clean: bool,\n",
        "    pub context_lines: usize,\n",
        "    pub show_inline_diff: bool,\n",
        "    pub collapse_unchanged: bool,\n",
        "    pub timeout_secs: u64,\n",
        "}\n",
        "\n",
        "impl Default for AgentReviewConfig {\n",
        "    fn default() -> Self {\n",
        "        Self {\n",
        "            max_diff_bytes: 4 * 1024 * 1024,\n",
        "            auto_stage_clean: false,\n",
        "            context_lines: 3,\n",
        "            show_inline_diff: true,\n",
        "            collapse_unchanged: true,\n",
        "            timeout_secs: 30,\n",
        "        }\n",
        "    }\n",
        "}\n",
    );
    let theirs = concat!(
        "pub struct AgentReviewConfig {\n",
        "    pub max_diff_bytes: usize,\n",
        "    pub auto_stage_clean: bool,\n",
        "    pub context_lines: usize,\n",
        "    pub show_inline_diff: bool,\n",
        "    pub timeout_secs: u64,\n",
        "}\n",
        "\n",
        "impl Default for AgentReviewConfig {\n",
        "    fn default() -> Self {\n",
        "        Self {\n",
        "            max_diff_bytes: 8 * 1024 * 1024,\n",
        "            auto_stage_clean: false,\n",
        "            context_lines: 5,\n",
        "            show_inline_diff: true,\n",
        "            timeout_secs: 60,\n",
        "        }\n",
        "    }\n",
        "}\n",
    );
    (base, ours, theirs)
}

// ---------------------------------------------------------------------------
// Self-contained pure-Rust GIF89a encoder (255-color median-cut + delta rects)
// ---------------------------------------------------------------------------

struct GifFrame<'a> {
    rgba: &'a [u8],
    delay_cs: u16,
}

#[derive(Clone, Copy)]
struct ColorCount {
    r: u8,
    g: u8,
    b: u8,
    count: u64,
}

fn build_global_palette(frames: &[GifFrame<'_>]) -> Vec<[u8; 3]> {
    let mut hist: HashMap<u32, u64> = HashMap::new();
    for frame in frames {
        for px in frame.rgba.as_chunks::<4>().0 {
            let key = (u32::from(px[0]) << 16) | (u32::from(px[1]) << 8) | u32::from(px[2]);
            *hist.entry(key).or_insert(0) += 1;
        }
    }

    let colors: Vec<ColorCount> = hist
        .into_iter()
        .map(|(k, count)| ColorCount {
            r: ((k >> 16) & 0xFF) as u8,
            g: ((k >> 8) & 0xFF) as u8,
            b: (k & 0xFF) as u8,
            count,
        })
        .collect();

    if colors.len() <= 255 {
        let mut pal: Vec<[u8; 3]> = colors.iter().map(|c| [c.r, c.g, c.b]).collect();
        while pal.len() < 256 {
            pal.push([0, 0, 0]);
        }
        return pal;
    }

    let mut buckets: Vec<Vec<ColorCount>> = vec![colors];
    while buckets.len() < 255 {
        // Split the bucket with the largest weighted color-range * log-population score.
        let mut best_idx = None;
        let mut best_score = 0_u128;
        for (i, b) in buckets.iter().enumerate() {
            if b.len() <= 1 {
                continue;
            }
            let (mut min_r, mut max_r) = (255_u8, 0_u8);
            let (mut min_g, mut max_g) = (255_u8, 0_u8);
            let (mut min_b, mut max_b) = (255_u8, 0_u8);
            let mut pop = 0_u64;
            for c in b {
                min_r = min_r.min(c.r);
                max_r = max_r.max(c.r);
                min_g = min_g.min(c.g);
                max_g = max_g.max(c.g);
                min_b = min_b.min(c.b);
                max_b = max_b.max(c.b);
                pop += c.count;
            }
            let span = u128::from(max_r - min_r)
                .max(u128::from(max_g - min_g))
                .max(u128::from(max_b - min_b));
            let score = span * u128::from(pop.max(1));
            if score > best_score {
                best_score = score;
                best_idx = Some(i);
            }
        }
        let Some(idx) = best_idx else {
            break;
        };
        let mut bucket = buckets.swap_remove(idx);
        let (mut min_r, mut max_r) = (255_u8, 0_u8);
        let (mut min_g, mut max_g) = (255_u8, 0_u8);
        let (mut min_b, mut max_b) = (255_u8, 0_u8);
        for c in &bucket {
            min_r = min_r.min(c.r);
            max_r = max_r.max(c.r);
            min_g = min_g.min(c.g);
            max_g = max_g.max(c.g);
            min_b = min_b.min(c.b);
            max_b = max_b.max(c.b);
        }
        let dr = max_r - min_r;
        let dg = max_g - min_g;
        let db = max_b - min_b;
        if dr >= dg && dr >= db {
            bucket.sort_unstable_by_key(|c| c.r);
        } else if dg >= db {
            bucket.sort_unstable_by_key(|c| c.g);
        } else {
            bucket.sort_unstable_by_key(|c| c.b);
        }
        let mid = bucket.len() / 2;
        let right = bucket.split_off(mid);
        buckets.push(bucket);
        buckets.push(right);
    }

    let mut pal: Vec<[u8; 3]> = buckets
        .iter()
        .map(|b| {
            let mut sr = 0_u128;
            let mut sg = 0_u128;
            let mut sb = 0_u128;
            let mut total = 0_u128;
            for c in b {
                let w = u128::from(c.count);
                sr += u128::from(c.r) * w;
                sg += u128::from(c.g) * w;
                sb += u128::from(c.b) * w;
                total += w;
            }
            let total = total.max(1);
            [(sr / total) as u8, (sg / total) as u8, (sb / total) as u8]
        })
        .collect();
    while pal.len() < 256 {
        pal.push([0, 0, 0]);
    }
    pal
}

fn nearest_palette_index(pal: &[[u8; 3]], cache: &mut HashMap<u32, u8>, r: u8, g: u8, b: u8) -> u8 {
    let key = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
    if let Some(&idx) = cache.get(&key) {
        return idx;
    }
    let mut best_idx = 0_u8;
    let mut best_dist = u32::MAX;
    for (i, &[pr, pg, pb]) in pal.iter().take(255).enumerate() {
        let dr = i32::from(r) - i32::from(pr);
        let dg = i32::from(g) - i32::from(pg);
        let db = i32::from(b) - i32::from(pb);
        let dist = (dr * dr + dg * dg + db * db) as u32;
        if dist < best_dist {
            best_dist = dist;
            best_idx = i as u8;
            if dist == 0 {
                break;
            }
        }
    }
    cache.insert(key, best_idx);
    best_idx
}

fn lzw_encode_gif(indices: &[u8], min_code_size: u8) -> Vec<u8> {
    let clear_code: u16 = 1 << min_code_size;
    let eoi_code: u16 = clear_code + 1;
    let mut out = Vec::with_capacity(indices.len() / 2);

    let mut bit_buf: u32 = 0;
    let mut bit_count: u8 = 0;
    let mut emit_code = |code: u16, code_size: u8, buf: &mut Vec<u8>| {
        bit_buf |= u32::from(code) << bit_count;
        bit_count += code_size;
        while bit_count >= 8 {
            buf.push((bit_buf & 0xFF) as u8);
            bit_buf >>= 8;
            bit_count -= 8;
        }
    };

    let mut code_size = min_code_size + 1;
    let mut next_code = eoi_code + 1;
    let mut dict: HashMap<u32, u16> = HashMap::with_capacity(4096);

    emit_code(clear_code, code_size, &mut out);

    if let Some(&first) = indices.first() {
        let mut prefix = u16::from(first);
        for &byte in &indices[1..] {
            let key = (u32::from(prefix) << 8) | u32::from(byte);
            if let Some(&existing) = dict.get(&key) {
                prefix = existing;
            } else {
                emit_code(prefix, code_size, &mut out);
                if next_code < 4096 {
                    dict.insert(key, next_code);
                    next_code += 1;
                    if next_code > (1 << code_size) && code_size < 12 {
                        code_size += 1;
                    }
                } else {
                    emit_code(clear_code, code_size, &mut out);
                    dict.clear();
                    code_size = min_code_size + 1;
                    next_code = eoi_code + 1;
                }
                prefix = u16::from(byte);
            }
        }
        emit_code(prefix, code_size, &mut out);
    }

    emit_code(eoi_code, code_size, &mut out);
    if bit_count > 0 {
        out.push((bit_buf & 0xFF) as u8);
    }
    out
}

fn write_gif89a(path: &Path, width: u16, height: u16, frames: &[GifFrame<'_>]) {
    let pal = build_global_palette(frames);
    let mut color_cache: HashMap<u32, u8> = HashMap::with_capacity(8192);

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let file = File::create(path).expect("create gif");
    let mut w = BufWriter::new(file);

    // Header + Logical Screen Descriptor (GCT present, 8-bit color, 256 entries)
    w.write_all(b"GIF89a").expect("gif header");
    w.write_all(&width.to_le_bytes()).expect("gif width");
    w.write_all(&height.to_le_bytes()).expect("gif height");
    w.write_all(&[0xF7, 0x00, 0x00]).expect("gif lsd");

    for &[r, g, b] in &pal {
        w.write_all(&[r, g, b]).expect("gif gct");
    }

    // Netscape 2.0 infinite loop application extension
    w.write_all(&[0x21, 0xFF, 0x0B]).expect("netscape ext");
    w.write_all(b"NETSCAPE2.0").expect("netscape id");
    w.write_all(&[0x03, 0x01, 0x00, 0x00, 0x00])
        .expect("netscape loop");

    let uw = usize::from(width);
    let uh = usize::from(height);
    let mut prev_canvas = vec![0_u8; uw * uh];
    let mut curr_canvas = vec![0_u8; uw * uh];

    for (frame_idx, frame) in frames.iter().enumerate() {
        for (i, px) in frame.rgba.as_chunks::<4>().0.iter().enumerate() {
            curr_canvas[i] = nearest_palette_index(&pal, &mut color_cache, px[0], px[1], px[2]);
        }

        let (rx, ry, rw, rh, use_transparent, rect_indices) = if frame_idx == 0 {
            (0_u16, 0_u16, width, height, false, curr_canvas.clone())
        } else {
            let mut min_x = uw;
            let mut min_y = uh;
            let mut max_x = 0_usize;
            let mut max_y = 0_usize;
            for y in 0..uh {
                let row_off = y * uw;
                for x in 0..uw {
                    let idx = row_off + x;
                    if curr_canvas[idx] != prev_canvas[idx] {
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x);
                        max_y = max_y.max(y);
                    }
                }
            }
            if min_x > max_x || min_y > max_y {
                (0_u16, 0_u16, 1_u16, 1_u16, true, vec![255_u8])
            } else {
                let cw = max_x - min_x + 1;
                let ch = max_y - min_y + 1;
                let mut sub = Vec::with_capacity(cw * ch);
                for y in min_y..=max_y {
                    let row_off = y * uw;
                    for x in min_x..=max_x {
                        let idx = row_off + x;
                        if curr_canvas[idx] == prev_canvas[idx] {
                            sub.push(255_u8);
                        } else {
                            sub.push(curr_canvas[idx]);
                        }
                    }
                }
                (min_x as u16, min_y as u16, cw as u16, ch as u16, true, sub)
            }
        };

        prev_canvas.copy_from_slice(&curr_canvas);

        // Graphic Control Extension: disposal = 1 (leave in place)
        let packed = if use_transparent { 0x05_u8 } else { 0x04_u8 };
        let delay = frame.delay_cs.to_le_bytes();
        w.write_all(&[0x21, 0xF9, 0x04, packed, delay[0], delay[1], 0xFF, 0x00])
            .expect("gif gce");

        // Image Descriptor
        w.write_all(&[0x2C]).expect("img sep");
        w.write_all(&rx.to_le_bytes()).expect("img x");
        w.write_all(&ry.to_le_bytes()).expect("img y");
        w.write_all(&rw.to_le_bytes()).expect("img w");
        w.write_all(&rh.to_le_bytes()).expect("img h");
        w.write_all(&[0x00]).expect("img packed");

        // LZW image data sub-blocks
        let min_code_size = 8_u8;
        w.write_all(&[min_code_size]).expect("min code size");
        let lzw_bytes = lzw_encode_gif(&rect_indices, min_code_size);
        for chunk in lzw_bytes.chunks(255) {
            w.write_all(&[chunk.len() as u8]).expect("subblock len");
            w.write_all(chunk).expect("subblock data");
        }
        w.write_all(&[0x00]).expect("block terminator");
    }

    w.write_all(&[0x3B]).expect("gif trailer");
    w.flush().expect("flush gif");
}

// ---------------------------------------------------------------------------
// README screenshot & animated GIF generator
// ---------------------------------------------------------------------------

#[test]
#[ignore = "Generates README PNG screenshots and workflow GIF under docs/screenshots/"]
fn generate_readme_screenshots() {
    let root = repo_root();
    let verify_dir = std::env::var_os("TEXTCRAG_VISUAL_VERIFY_DIR").map(PathBuf::from);
    let out_dir = verify_dir
        .clone()
        .unwrap_or_else(|| root.join("docs").join("screenshots"));
    std::fs::create_dir_all(&out_dir).expect("create screenshot output dir");

    let temp_dir = tempfile::tempdir().expect("create tempdir");
    let log_path = temp_dir.path().join("agent-run.log");
    std::fs::write(&log_path, sample_agent_log_text()).expect("write agent-run.log");

    let cargo_toml = root.join("Cargo.toml");
    let theme_rs = root
        .join("crates")
        .join("textcrag")
        .join("src")
        .join("theme.rs");
    let actions_rs = root
        .join("crates")
        .join("textcrag")
        .join("src")
        .join("app")
        .join("actions")
        .join("mod.rs");

    let ctx = egui::Context::default();
    init_app_context(&ctx);
    let mut app = TextCragApp::new(None, None, None, true);
    app.cfg.theme = ThemeKind::BasaltMonolith;
    app.cfg.show_navigation_bar = true;
    app.open_project_folder(root.clone(), true);
    set_neutral_showcase_status(&mut app);

    let basalt_bg = theme_shell_bg_rgba(ThemeKind::BasaltMonolith);
    let limestone_bg = theme_shell_bg_rgba(ThemeKind::LimestoneLight);
    let high_contrast_bg = theme_shell_bg_rgba(ThemeKind::HighContrast);

    let basalt_line = std::fs::read_to_string(&theme_rs)
        .ok()
        .and_then(|src| {
            src.lines()
                .position(|l| l.contains("ResolvedTheme::BasaltMonolith => Self"))
        })
        .unwrap_or(0);
    if cargo_toml.is_file() {
        app.open_file_at(&cargo_toml, Some(0), Some(0));
    }
    if actions_rs.is_file() {
        app.open_file_at(&actions_rs, Some(0), Some(0));
    }
    if theme_rs.is_file() {
        app.open_file_at(&theme_rs, Some(basalt_line), Some(0));
    }

    let lw = 1280_u32;
    let lh = 760_u32;
    let ppp_png = 1.5_f32;
    let make_inp = |ppp: f32| {
        let mut inp = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(lw as f32, lh as f32),
            )),
            focused: true,
            ..Default::default()
        };
        inp.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        inp
    };

    let inp_png = make_inp(ppp_png);
    let mut textures = HashMap::new();
    let mut t = 0.0_f64;

    // Warm up so initial workspace/git background workers finish before synthetic overrides.
    let _ = pump_frames(&mut app, &ctx, &inp_png, &mut textures, &mut t, 4);
    set_neutral_showcase_status(&mut app);

    // -----------------------------------------------------------------------
    // 1. Hero PNG: Basalt Monolith + Project Tree + Rust code + Commit Graph
    // -----------------------------------------------------------------------
    app.panels.open_left_tw = Some(widgets::stripe::ToolWindowId::Project);
    app.panels.open_bottom_tw = Some(widgets::stripe::ToolWindowId::GitLog);
    app.panels.project_tree.expanded.insert(root.join("crates"));
    app.panels
        .project_tree
        .expanded
        .insert(root.join("crates").join("textcrag"));
    app.panels
        .project_tree
        .expanded
        .insert(root.join("crates").join("textcrag").join("src"));
    populate_showcase_commit_graph(&mut app);
    set_neutral_showcase_status(&mut app);

    if let Some(out) = pump_frames(&mut app, &ctx, &inp_png, &mut textures, &mut t, 4) {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp_png,
            basalt_bg,
            &out_dir.join("hero-editor-git-log.png"),
        );
    }

    // -----------------------------------------------------------------------
    // 2. Diff & Hunk Review PNG: Commit Pane + Side-by-Side Intra-Line Diff
    // -----------------------------------------------------------------------
    app.panels.open_bottom_tw = None;
    app.panels.open_left_tw = Some(widgets::stripe::ToolWindowId::Commit);
    populate_showcase_commit_pane(&mut app, &root);
    let _ = open_showcase_diff_tab(&mut app, &theme_rs);
    set_neutral_showcase_status(&mut app);

    if let Some(out) = pump_frames(&mut app, &ctx, &inp_png, &mut textures, &mut t, 4) {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp_png,
            basalt_bg,
            &out_dir.join("diff-and-commit.png"),
        );
    }

    // -----------------------------------------------------------------------
    // 3. Log Filter & Surgical Search PNG: Split view (Log Filter | Find/Context Filter)
    // -----------------------------------------------------------------------
    app.panels.open_left_tw = None;
    app.panels.open_bottom_tw = None;
    app.open_file_at(&log_path, Some(0), Some(0));
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        if let Some(tab) = g.active_tab_mut() {
            tab.view.log_filter.async_mode = false;
            tab.view.log_filter.opts.query = "ERROR|WARN".into();
            tab.view.log_filter.opts.regex = true;
            tab.view.log_filter.opts.context_lines = 1;
        }
    }

    app.execute_action(&ctx, crag_core::ActionId::SplitRight);
    app.open_file_at(&theme_rs, Some(basalt_line), Some(0));
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        if let Some(tab) = g.active_tab_mut() {
            tab.view.find_bar.open = true;
            tab.view.find_bar.replace_mode = true;
            tab.view.find_bar.opts.query = "Color32".into();
            tab.view.find_bar.replacement = "AccentColor".into();
            tab.view.find_bar.opts.context_filter = LexicalContextFilter::ExceptComments;
            if let Some(bid) = tab.buffer_id() {
                if let Some(buf) = app.workspace.vfs.get(bid) {
                    let snap = app.syntax.syntax_cache.get(&bid).cloned();
                    tab.view.find_bar.recompute(buf, snap.as_deref());
                }
            }
        }
    }
    set_neutral_showcase_status(&mut app);

    if let Some(out) = pump_frames(&mut app, &ctx, &inp_png, &mut textures, &mut t, 4) {
        rasterize_egui_png(
            &ctx,
            out,
            &textures,
            (lw, lh),
            ppp_png,
            basalt_bg,
            &out_dir.join("log-filter-and-search.png"),
        );
    }

    // Optional visual-verification extra captures (`TEXTCRAG_VISUAL_VERIFY_DIR`):
    // SearchAll Command Palette, Settings Dialog, and Limestone Light hero view.
    if verify_dir.is_some() {
        app.execute_action(&ctx, crag_core::ActionId::Unsplit);
        if let Some(g) = app
            .workspace
            .splits
            .find_group_mut(app.workspace.active_group_id)
        {
            if let Some(tab) = g.active_tab_mut() {
                tab.view.find_bar.open = false;
            }
        }
        app.panels.open_left_tw = Some(widgets::stripe::ToolWindowId::Project);
        app.panels.open_bottom_tw = Some(widgets::stripe::ToolWindowId::GitLog);
        app.open_file_at(&theme_rs, Some(basalt_line), Some(0));
        populate_showcase_commit_graph(&mut app);
        set_neutral_showcase_status(&mut app);

        // Extra 1: Search All Command Palette (dark)
        app.modals.search_all.open_with(SearchAllTab::All);
        app.modals.search_all.query = "theme".into();
        if let Some(out) = pump_frames(&mut app, &ctx, &inp_png, &mut textures, &mut t, 4) {
            rasterize_egui_png(
                &ctx,
                out,
                &textures,
                (lw, lh),
                ppp_png,
                basalt_bg,
                &out_dir.join("search-all-dark.png"),
            );
        }
        app.modals.search_all.open = false;

        // Extra 2: Settings Dialog (dark, Appearance section)
        app.modals.settings_dialog.open = true;
        app.modals.settings_dialog.section =
            crate::popups::settings_dialog::SettingsSection::Appearance;
        if let Some(out) = pump_frames(&mut app, &ctx, &inp_png, &mut textures, &mut t, 4) {
            rasterize_egui_png(
                &ctx,
                out,
                &textures,
                (lw, lh),
                ppp_png,
                basalt_bg,
                &out_dir.join("settings-dark.png"),
            );
        }
        app.modals.settings_dialog.open = false;

        // Extra 3: Hero view in Limestone Light
        app.cfg.theme = ThemeKind::LimestoneLight;
        if let Some(out) = pump_frames(&mut app, &ctx, &inp_png, &mut textures, &mut t, 4) {
            rasterize_egui_png(
                &ctx,
                out,
                &textures,
                (lw, lh),
                ppp_png,
                limestone_bg,
                &out_dir.join("hero-limestone-light.png"),
            );
        }

        // Extra 4: High Contrast Search All (verifies toggles, scrim, dirty tab ×, HC badges)
        app.cfg.theme = ThemeKind::HighContrast;
        app.modals.search_all.open_with(SearchAllTab::All);
        app.modals.search_all.query = "theme".into();
        if let Some(out) = pump_frames(&mut app, &ctx, &inp_png, &mut textures, &mut t, 4) {
            rasterize_egui_png(
                &ctx,
                out,
                &textures,
                (lw, lh),
                ppp_png,
                high_contrast_bg,
                &out_dir.join("high-contrast-search-all.png"),
            );
        }
        app.modals.search_all.open = false;

        // Extra 5: High Contrast Settings (verifies dialog buttons, scrim, slider)
        app.modals.settings_dialog.open = true;
        app.modals.settings_dialog.section =
            crate::popups::settings_dialog::SettingsSection::Appearance;
        if let Some(out) = pump_frames(&mut app, &ctx, &inp_png, &mut textures, &mut t, 4) {
            rasterize_egui_png(
                &ctx,
                out,
                &textures,
                (lw, lh),
                ppp_png,
                high_contrast_bg,
                &out_dir.join("high-contrast-settings.png"),
            );
        }
        app.modals.settings_dialog.open = false;
        return;
    }

    // -----------------------------------------------------------------------
    // 4. Animated GIF: Coding-Agent Review Loop (~10.1s at 1.0x scale)
    // -----------------------------------------------------------------------
    app.execute_action(&ctx, crag_core::ActionId::Unsplit);
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        if let Some(tab) = g.active_tab_mut() {
            tab.view.find_bar.open = false;
        }
    }

    let ppp_gif = 1.0_f32;
    let inp_gif = make_inp(ppp_gif);
    let mut gif_textures = HashMap::new();
    let mut captured_frames: Vec<(Vec<u8>, u16)> = Vec::new();

    let mut record_step = |app: &mut TextCragApp, delay_cs: u16| {
        set_neutral_showcase_status(app);
        if let Some(out) = pump_frames(app, &ctx, &inp_gif, &mut gif_textures, &mut t, 3) {
            let (_, _, rgba) =
                rasterize_egui_rgba(&ctx, out, &gif_textures, (lw, lh), ppp_gif, basalt_bg);
            captured_frames.push((rgba, delay_cs));
        }
    };

    // Frame 1: Commit pane + theme.rs open
    app.panels.open_left_tw = Some(widgets::stripe::ToolWindowId::Commit);
    app.panels.open_bottom_tw = None;
    app.open_file_at(&theme_rs, Some(basalt_line), Some(0));
    record_step(&mut app, 140);

    // Frame 2: Side-by-side Diff tab
    let diff_id = open_showcase_diff_tab(&mut app, &theme_rs);
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&diff_id) {
        d.unified_mode = false;
    }
    record_step(&mut app, 160);

    // Frame 3: Unified diff mode
    if let Some(d) = app.diff_merge.diff_tabs.get_mut(&diff_id) {
        d.unified_mode = true;
    }
    record_step(&mut app, 100);

    // Frame 4: 3-Way Merge Conflict Resolver (unresolved)
    app.panels.open_left_tw = None;
    let (base, ours, theirs) = sample_three_way_blobs();
    let merge_doc = ThreeWayDocument::from_three_blobs(base, ours, theirs);
    let mid = app.open_merge_tab(
        "crates/crag-core/src/review_config.rs".into(),
        merge_doc,
        None,
    );
    record_step(&mut app, 110);

    // Frame 5: Apply non-conflicting changes
    if let Some(m) = app.diff_merge.merge_tabs.get_mut(&mid) {
        m.sync_center_if_edited();
        if m.doc.apply_non_conflicting_changes() > 0 {
            m.center_buf
                .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
            m.last_center_version = m.center_buf.version;
        }
    }
    record_step(&mut app, 75);

    // Frame 6: Resolve remaining conflict -> all green
    if let Some(m) = app.diff_merge.merge_tabs.get_mut(&mid) {
        let conflict_ids: Vec<usize> = m
            .doc
            .regions
            .iter()
            .filter(|r| {
                r.kind == MergeRegionKind::Conflict && r.resolution == MergeResolution::Pending
            })
            .map(|r| r.id)
            .collect();
        for cid in conflict_ids {
            m.doc.resolve_region(cid, MergeResolution::AcceptedRight);
        }
        m.center_buf
            .replace_all_text(&m.doc.center_result, &mut m.center_view.carets);
        m.last_center_version = m.center_buf.version;
    }
    record_step(&mut app, 95);

    // Frames 7-9: Search All fuzzy jump progression
    app.open_file_at(&theme_rs, Some(basalt_line), Some(0));
    app.modals.search_all.open_with(SearchAllTab::All);
    app.modals.search_all.query = "th".into();
    record_step(&mut app, 30);

    app.modals.search_all.query = "theme".into();
    record_step(&mut app, 35);

    app.modals.search_all.query = format!("theme.rs:{}", basalt_line + 1);
    record_step(&mut app, 85);

    // Frame 10: Close Search All, show unfiltered log
    app.modals.search_all.open = false;
    app.open_file_at(&log_path, Some(0), Some(0));
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        if let Some(tab) = g.active_tab_mut() {
            tab.view.log_filter.clear();
            tab.view.log_filter.async_mode = false;
        }
    }
    record_step(&mut app, 50);

    // Frame 11: Apply live Log Filter (ERROR|WARN + ±1 context)
    if let Some(g) = app
        .workspace
        .splits
        .find_group_mut(app.workspace.active_group_id)
    {
        if let Some(tab) = g.active_tab_mut() {
            tab.view.log_filter.async_mode = false;
            tab.view.log_filter.opts.query = "ERROR|WARN".into();
            tab.view.log_filter.opts.regex = true;
            tab.view.log_filter.opts.context_lines = 1;
        }
    }
    record_step(&mut app, 130);

    let gif_frames: Vec<GifFrame<'_>> = captured_frames
        .iter()
        .map(|(rgba, delay_cs)| GifFrame {
            rgba: rgba.as_slice(),
            delay_cs: *delay_cs,
        })
        .collect();
    write_gif89a(
        &out_dir.join("workflow-demo.gif"),
        lw as u16,
        lh as u16,
        &gif_frames,
    );
}
