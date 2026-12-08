//! Pure domain model, conflict navigation, overlay caching, and resolution transforms
//! for the 3-Way Merge Conflict Resolver (`MergeTabState`).

use super::{two_way_model::PaneVisibleLinesCache, SyntaxCacheEntry};
use crate::theme::ThemePalette;
use crate::widgets::editor_viewport::{DiffLineOverlay, EditorViewState};
use crag_core::{BufferId, TextBuffer};
use crag_syntax::LanguageId;
use crag_vcs::{MergeRegion, MergeRegionKind, MergeResolution, ThreeWayDocument};
use egui::Color32;
use std::path::{Path, PathBuf};

/// Output emitted by rendering a [`MergeTabState`] inside an editor split leaf.
#[derive(Default)]
pub(crate) struct MergeTabOutput {
    pub(crate) clicked_focus: bool,
    /// `(rel_path, optional_cli_target_path, formatted_resolved_text)`
    pub(crate) apply_resolved: Option<(String, Option<PathBuf>, String)>,
    /// Explicitly reviewed destination state approved by the user (`Overwrite & Save` / `Recreate & Save`).
    pub(crate) approve_apply_resolved: Option<(String, Option<PathBuf>, String)>,
    pub(crate) retry_destination_baseline: bool,
    pub(crate) close_tab: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MergeDestinationWarningKind {
    CaptureFailed(String),
    ExternalChange {
        observed: crag_core::ExpectedDiskState,
        summary: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MergeDestinationWarning {
    pub(crate) path: PathBuf,
    pub(crate) kind: MergeDestinationWarningKind,
}

/// Palette colors that affect cached 3-way merge line overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MergeOverlayColors {
    pub(super) conflict_bg: Color32,
    pub(super) mod_bg: Color32,
    pub(super) add_bg: Color32,
}

impl MergeOverlayColors {
    pub(super) fn from_palette(pal: &ThemePalette) -> Self {
        Self {
            conflict_bg: pal.diff_conflict_bg,
            mod_bg: pal.diff_mod_bg,
            add_bg: pal.diff_add_bg,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MergeOverlayKey {
    regions_fingerprint: u64,
    colors: MergeOverlayColors,
}

/// Cached left/center/right [`DiffLineOverlay`] maps for [`MergeTabState`].
#[derive(Default)]
pub(super) struct MergeOverlayCache {
    key: Option<MergeOverlayKey>,
    pub(super) left: DiffLineOverlay,
    pub(super) center: DiffLineOverlay,
    pub(super) right: DiffLineOverlay,
}

impl MergeOverlayCache {
    /// Ensures cached overlays match `regions` and `colors`; returns `true` when rebuilt.
    pub(super) fn ensure(&mut self, regions: &[MergeRegion], colors: MergeOverlayColors) -> bool {
        let key = MergeOverlayKey {
            regions_fingerprint: compute_merge_regions_fingerprint(regions),
            colors,
        };
        if self.key == Some(key) {
            return false;
        }
        self.left.line_bgs.clear();
        self.center.line_bgs.clear();
        self.right.line_bgs.clear();
        for r in regions {
            if r.kind == MergeRegionKind::Unchanged || r.resolution != MergeResolution::Pending {
                continue;
            }
            let bg = match r.kind {
                MergeRegionKind::Conflict => colors.conflict_bg,
                MergeRegionKind::CleanOurs => colors.mod_bg,
                MergeRegionKind::CleanTheirs | MergeRegionKind::CleanBothSame => colors.add_bg,
                MergeRegionKind::Unchanged => Color32::TRANSPARENT,
            };
            for l in r.left_range.0..r.left_range.1 {
                self.left.line_bgs.insert(l, bg);
            }
            for l in r.center_range.0..r.center_range.1 {
                self.center.line_bgs.insert(l, bg);
            }
            for l in r.right_range.0..r.right_range.1 {
                self.right.line_bgs.insert(l, bg);
            }
        }
        self.key = Some(key);
        true
    }
}

fn fnv1a_mix(mut hash: u64, value: u64) -> u64 {
    hash ^= value;
    hash.wrapping_mul(0x100_0000_01b3)
}

/// Computes a fast, allocation-free fingerprint of all pending non-unchanged merge regions.
///
/// Keying on the live regions slice automatically detects external mutations to `doc.regions`
/// (such as direct `doc.resolve_region` calls) with zero per-frame allocations.
pub(super) fn compute_merge_regions_fingerprint(regions: &[MergeRegion]) -> u64 {
    let mut h = fnv1a_mix(0xcbf2_9ce4_8422_2325_u64, regions.len() as u64);
    for r in regions {
        if r.kind == MergeRegionKind::Unchanged || r.resolution != MergeResolution::Pending {
            continue;
        }
        h = fnv1a_mix(h, r.id as u64);
        let kind_tag = match r.kind {
            MergeRegionKind::Unchanged => 0,
            MergeRegionKind::CleanOurs => 1,
            MergeRegionKind::CleanTheirs => 2,
            MergeRegionKind::CleanBothSame => 3,
            MergeRegionKind::Conflict => 4,
        };
        h = fnv1a_mix(h, kind_tag);
        h = fnv1a_mix(h, r.left_range.0 as u64);
        h = fnv1a_mix(h, r.left_range.1 as u64);
        h = fnv1a_mix(h, r.center_range.0 as u64);
        h = fnv1a_mix(h, r.center_range.1 as u64);
        h = fnv1a_mix(h, r.right_range.0 as u64);
        h = fnv1a_mix(h, r.right_range.1 as u64);
    }
    h
}

/// First-class 3-Way Merge Conflict Resolver tab (*Yours* | *Editable Result* | *Theirs*).
pub(crate) struct MergeTabState {
    pub(crate) dedup_key: Option<String>,
    pub(crate) tab_title: String,
    pub(crate) tooltip: String,
    pub(crate) rel_path: String,
    pub(crate) target_output_path: Option<PathBuf>,
    pub(crate) left_label: String,
    pub(super) center_label: String,
    pub(crate) right_label: String,
    pub(crate) doc: ThreeWayDocument,
    pub(crate) left_buf: TextBuffer,
    pub(crate) center_buf: TextBuffer,
    pub(crate) right_buf: TextBuffer,
    pub(crate) left_view: EditorViewState,
    pub(crate) center_view: EditorViewState,
    pub(crate) right_view: EditorViewState,
    pub(super) saved_center_version: u64,
    pub(crate) last_center_version: u64,
    pub(crate) expected_vfs_version: Option<(BufferId, u64)>,
    pub(crate) expected_output_path: Option<PathBuf>,
    pub(crate) expected_output_disk_state: Option<crag_core::ExpectedDiskState>,
    pub(crate) destination_warning: Option<MergeDestinationWarning>,
    pub(super) current_conflict_idx: usize,
    pub(super) left_syntax_cache: Option<SyntaxCacheEntry>,
    pub(super) center_syntax_cache: Option<SyntaxCacheEntry>,
    pub(super) right_syntax_cache: Option<SyntaxCacheEntry>,
    pub(super) left_vis_cache: PaneVisibleLinesCache,
    pub(super) center_vis_cache: PaneVisibleLinesCache,
    pub(super) right_vis_cache: PaneVisibleLinesCache,
    pub(super) overlay_cache: MergeOverlayCache,
}

impl MergeTabState {
    /// Creates a new 3-Way Merge tab for `rel_path` (optionally writing to `target_output_path` in CLI mergetool mode).
    pub(crate) fn new(
        rel_path: String,
        doc: ThreeWayDocument,
        target_output_path: Option<PathBuf>,
    ) -> Self {
        let fname = target_output_path
            .as_deref()
            .and_then(Path::file_name)
            .or_else(|| Path::new(&rel_path).file_name())
            .map_or_else(|| rel_path.clone(), |s| s.to_string_lossy().into_owned());
        let dedup_key = Some(format!(
            "merge:{}",
            target_output_path
                .as_ref()
                .map_or_else(|| rel_path.clone(), |p| p.display().to_string())
        ));
        let tab_title = format!("Merge: {fname}");
        let tooltip = format!("3-Way Merge — {rel_path}");

        let syntax_path = target_output_path
            .clone()
            .unwrap_or_else(|| PathBuf::from(&rel_path));
        let mut left_buf = TextBuffer::from_str(BufferId(910_001), "Local (Yours)", &doc.left_ours);
        left_buf.path = Some(syntax_path.clone());
        left_buf.read_only = true;
        let mut center_buf =
            TextBuffer::from_str(BufferId(910_002), "Merge Result", &doc.center_result);
        center_buf.path = Some(syntax_path.clone());
        let saved_center_version = center_buf.version;
        let mut right_buf =
            TextBuffer::from_str(BufferId(910_003), "Remote (Theirs)", &doc.right_theirs);
        right_buf.path = Some(syntax_path);
        right_buf.read_only = true;

        let mut state = Self {
            dedup_key,
            tab_title,
            tooltip,
            rel_path,
            target_output_path: target_output_path.clone(),
            left_label: "Local (Yours)".to_string(),
            center_label: "Merge Result (Editable)".to_string(),
            right_label: "Remote (Theirs)".to_string(),
            doc,
            left_buf,
            center_buf,
            right_buf,
            left_view: EditorViewState::default(),
            center_view: EditorViewState::default(),
            right_view: EditorViewState::default(),
            saved_center_version,
            last_center_version: saved_center_version,
            expected_vfs_version: None,
            expected_output_path: None,
            expected_output_disk_state: None,
            destination_warning: None,
            current_conflict_idx: 0,
            left_syntax_cache: None,
            center_syntax_cache: None,
            right_syntax_cache: None,
            left_vis_cache: PaneVisibleLinesCache::default(),
            center_vis_cache: PaneVisibleLinesCache::default(),
            right_vis_cache: PaneVisibleLinesCache::default(),
            overlay_cache: MergeOverlayCache::default(),
        };
        if let Some(ref dest) = target_output_path {
            state.capture_destination_baseline(dest);
        }
        state
    }

    pub(crate) fn capture_destination_baseline(&mut self, dest: &Path) {
        let captured = crag_core::DiskSnapshot::capture_expected_state_from_path(dest);
        self.expected_output_path = Some(dest.to_path_buf());
        self.expected_output_disk_state = Some(captured.clone());
        self.destination_warning = match captured {
            crag_core::ExpectedDiskState::CaptureFailed(reason) => Some(MergeDestinationWarning {
                path: dest.to_path_buf(),
                kind: MergeDestinationWarningKind::CaptureFailed(reason),
            }),
            _ => None,
        };
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.center_buf.version != self.saved_center_version
    }

    pub(crate) fn mark_saved(&mut self) {
        self.saved_center_version = self.center_buf.version;
    }

    /// Synchronizes manual edits from `center_buf` into `doc` before any region resolution so
    /// targeted splicing preserves unrelated manual edits in the center pane.
    pub(crate) fn sync_center_if_edited(&mut self) {
        if self.center_buf.version != self.last_center_version {
            let current = self.center_buf.text();
            self.doc.sync_center_from_text(&current);
            self.last_center_version = self.center_buf.version;
        }
    }

    /// Applies all pending non-conflicting changes and syncs `center_buf`.
    pub(super) fn apply_non_conflicting_changes(&mut self) -> usize {
        self.sync_center_if_edited();
        let applied = self.doc.apply_non_conflicting_changes();
        if applied > 0 {
            self.center_buf
                .replace_all_text(&self.doc.center_result, &mut self.center_view.carets);
            self.last_center_version = self.center_buf.version;
        }
        applied
    }

    /// Resolves a single merge region and updates `center_buf`.
    pub(super) fn resolve_region(&mut self, region_id: usize, resolution: MergeResolution) -> bool {
        self.sync_center_if_edited();
        if self.doc.resolve_region(region_id, resolution) {
            self.center_buf
                .replace_all_text(&self.doc.center_result, &mut self.center_view.carets);
            self.last_center_version = self.center_buf.version;
            true
        } else {
            false
        }
    }

    /// Detects the syntax language using path metadata and the first non-empty line across
    /// center/left/right buffers so extensionless scripts with shebangs highlight accurately.
    pub(super) fn detect_language(&self) -> LanguageId {
        let syntax_path = self
            .target_output_path
            .as_deref()
            .unwrap_or_else(|| Path::new(&self.rel_path));
        let first_line = [&self.center_buf, &self.left_buf, &self.right_buf]
            .into_iter()
            .map(|b| b.line_cow_no_nl(0))
            .find(|line| !line.is_empty())
            .unwrap_or_default();
        LanguageId::detect(Some(syntax_path), &first_line)
    }

    /// Ensures cached per-pane overlays match current `doc.regions` and `pal`.
    pub(super) fn ensure_overlays(&mut self, pal: &ThemePalette) -> bool {
        self.overlay_cache
            .ensure(&self.doc.regions, MergeOverlayColors::from_palette(pal))
    }

    pub(crate) fn unresolved_count(&self) -> usize {
        self.doc.unresolved_conflict_count()
    }

    pub(crate) fn pending_count(&self) -> usize {
        self.doc.pending_change_count()
    }

    /// Returns `true` only when every conflict and pending non-conflicting change has been
    /// explicitly applied or ignored so saving cannot silently revert pending edits to base text.
    pub(crate) fn can_resolve(&self) -> bool {
        self.unresolved_count() == 0 && self.pending_count() == 0
    }

    /// Returns the center editor contents formatted with the original file's line ending (`LF`/`CRLF`/`CR`).
    pub(crate) fn formatted_resolved_text(&self) -> String {
        self.doc.formatted_result(&self.center_buf.text())
    }

    /// Jumps to the next (`forward = true`, `F7`) or previous (`forward = false`, `Shift+F7`)
    /// unresolved conflict region (falling back to all conflict regions when none remain unresolved).
    pub(crate) fn jump_conflict(&mut self, forward: bool, line_height: f32) -> bool {
        self.sync_center_if_edited();
        let mut targets: Vec<usize> = self
            .doc
            .regions
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.kind == MergeRegionKind::Conflict && r.resolution == MergeResolution::Pending
            })
            .map(|(i, _)| i)
            .collect();
        if targets.is_empty() {
            targets = self
                .doc
                .regions
                .iter()
                .enumerate()
                .filter(|(_, r)| r.kind == MergeRegionKind::Conflict)
                .map(|(i, _)| i)
                .collect();
        }
        if targets.is_empty() {
            return false;
        }
        let n = targets.len();
        self.current_conflict_idx = if forward {
            (self.current_conflict_idx + 1) % n
        } else {
            (self.current_conflict_idx + n - 1) % n
        };
        let r = &self.doc.regions[targets[self.current_conflict_idx]];
        self.left_view.scroll_to_line(r.left_range.0, line_height);
        self.center_view
            .scroll_to_line(r.center_range.0, line_height);
        self.right_view.scroll_to_line(r.right_range.0, line_height);
        true
    }
}
