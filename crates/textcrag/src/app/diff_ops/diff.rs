//! Two-way diff tab lifecycle, diff save application, compare-files workflows,
//! rename path remapping, and diff file-series navigation.

use super::helpers::{
    commit_diff_pane_labels, normalize_eol_for_write, remap_dedup_key, remap_diff_pane_label,
    remap_path_with_prefix, select_diff_target_side, step_series_index,
};
use crate::app::{FocusTarget, InMemoryImageMeta, TextCragApp};
use crate::popups::diff_and_merge::{
    DiffFileSeries, DiffImageState, DiffPaneSpec, DiffTabSpec, DiffTabState, ImageDiffSideSource,
};
use crate::widgets::image_viewer::{
    detect_diff_side_image_format, detect_image_format_from_path, is_raster_image_path,
    ImageFormatKind,
};
use crate::widgets::tabs_and_splits::DiffTabId;
use crag_core::{CaretSet, TextBuffer};
use crag_vcs::{CommitFileRawDiff, ThreeWayDocument};
use std::path::{Path, PathBuf};
use std::sync::Arc;

impl TextCragApp {
    /// Opens or focuses a two-way diff document tab described by `spec`, deduplicating by
    /// `spec.dedup_key` when present.
    pub(crate) fn open_diff_tab(&mut self, spec: DiffTabSpec<'_>) -> DiffTabId {
        self.open_diff_tab_inner(spec, None)
    }

    fn open_diff_tab_inner(
        &mut self,
        spec: DiffTabSpec<'_>,
        precomputed_right_baseline: Option<Option<&str>>,
    ) -> DiffTabId {
        let right_target_baseline = match precomputed_right_baseline {
            Some(precomputed) => precomputed.map(str::to_owned),
            None => spec
                .right
                .editable
                .then_some(spec.target_right_path.as_deref())
                .flatten()
                .and_then(|p| self.snapshot_target_text(p)),
        };
        if let Some(ref key) = spec.dedup_key {
            let existing = self
                .diff_merge
                .diff_tabs
                .iter()
                .find(|(_, d)| d.dedup_key.as_deref() == Some(key.as_str()))
                .map(|(&id, _)| id);
            if let Some(did) = existing {
                if let Some(diff) = self.diff_merge.diff_tabs.get_mut(&did) {
                    let was_clean = !diff.is_dirty();
                    diff.refresh_if_clean(spec);
                    if was_clean {
                        diff.target_right_baseline = right_target_baseline;
                    }
                }
                let target_gid = self
                    .workspace
                    .splits
                    .find_group_with_diff(did)
                    .unwrap_or(self.workspace.active_group_id);
                self.workspace.active_group_id = target_gid;
                self.workspace.tab_tick += 1;
                let tick = self.workspace.tab_tick;
                let limit = self.cfg.tab_limit;
                if let Some(g) = self.workspace.splits.find_group_mut(target_gid) {
                    g.open_or_focus_diff(
                        did,
                        tick,
                        limit,
                        &self.workspace.vfs,
                        &self.diff_merge.diff_tabs,
                        &self.diff_merge.merge_tabs,
                    );
                }
                self.panels.focus = FocusTarget::Editor;
                return did;
            }
        }

        let did = DiffTabId(self.diff_merge.next_diff_tab_id);
        self.diff_merge.next_diff_tab_id += 1;
        let mut state = DiffTabState::new(spec);
        state.target_right_baseline = right_target_baseline;
        self.diff_merge.diff_tabs.insert(did, state);
        self.workspace.tab_tick += 1;
        let tick = self.workspace.tab_tick;
        let limit = self.cfg.tab_limit;
        if let Some(g) = self
            .workspace
            .splits
            .find_group_mut(self.workspace.active_group_id)
        {
            g.open_or_focus_diff(
                did,
                tick,
                limit,
                &self.workspace.vfs,
                &self.diff_merge.diff_tabs,
                &self.diff_merge.merge_tabs,
            );
        }
        self.gc_unused_diff_tabs();
        self.gc_unused_merge_tabs();
        self.panels.focus = FocusTarget::Editor;
        did
    }

    pub(in crate::app) fn gc_unused_diff_tabs(&mut self) {
        let splits = &self.workspace.splits;
        let removed: Vec<DiffTabId> = self
            .diff_merge
            .diff_tabs
            .keys()
            .copied()
            .filter(|&did| !splits.contains_diff_tab(did))
            .collect();
        for did in removed {
            self.diff_merge.diff_tabs.remove(&did);
            self.workers.clear_image_pending_for_diff(did);
        }
        let tabs = &self.diff_merge.diff_tabs;
        self.workers
            .retain_diff_staged_pending(|did| tabs.contains_key(&did));
    }

    pub(in crate::app) fn attach_image_diff_sources(
        &mut self,
        did: DiffTabId,
        is_svg: bool,
        left: ImageDiffSideSource,
        right: ImageDiffSideSource,
    ) {
        let should_clear = if let Some(diff) = self.diff_merge.diff_tabs.get_mut(&did) {
            if diff.is_dirty() && diff.image_diff.is_some() {
                return;
            }
            if let Some(ref mut existing) = diff.image_diff {
                existing.update_sources_if_changed(is_svg, left, right)
            } else {
                diff.image_diff = Some(DiffImageState::new(is_svg, left, right));
                true
            }
        } else {
            false
        };
        if should_clear {
            self.workers.clear_image_pending_for_diff(did);
        }
    }

    #[cfg(test)]
    pub(in crate::app) fn attach_working_tree_image_diff(
        &mut self,
        did: DiffTabId,
        abs_path: &Path,
    ) {
        self.attach_working_tree_image_diff_with_head(did, abs_path, None, None);
    }

    pub(in crate::app) fn attach_working_tree_image_diff_with_head(
        &mut self,
        did: DiffTabId,
        abs_path: &Path,
        preloaded_head: Option<Option<(String, Vec<u8>)>>,
        preloaded_svg_has_head: Option<bool>,
    ) {
        let Some(fmt) = detect_image_format_from_path(abs_path) else {
            return;
        };
        let is_svg = fmt.is_svg();
        let left = if is_svg {
            let has_head = preloaded_svg_has_head.unwrap_or_else(|| {
                self.diff_merge
                    .diff_tabs
                    .get(&did)
                    .is_some_and(|d| d.left_buf.len_chars() > 0)
                    || self
                        .vcs
                        .git
                        .as_ref()
                        .and_then(|g| g.head_file_raw_bytes_with_path(abs_path))
                        .is_some()
            });
            if has_head {
                ImageDiffSideSource::LiveSvgBuffer {
                    path_hint: Some(abs_path.to_path_buf()),
                    allow_disk_resources: false,
                }
            } else {
                ImageDiffSideSource::Missing
            }
        } else {
            let head_pair = preloaded_head.unwrap_or_else(|| {
                self.vcs
                    .git
                    .as_ref()
                    .and_then(|g| g.head_file_raw_bytes_with_path(abs_path))
            });
            match head_pair {
                Some((head_rel, bytes)) => ImageDiffSideSource::RawBytes {
                    bytes: Arc::from(bytes),
                    path_hint: Some(PathBuf::from(head_rel)),
                    format_hint: None,
                },
                None => ImageDiffSideSource::Missing,
            }
        };
        let right = if is_svg {
            if abs_path.is_file() || self.workspace.vfs.id_for_path(abs_path).is_some() {
                ImageDiffSideSource::LiveSvgBuffer {
                    path_hint: Some(abs_path.to_path_buf()),
                    allow_disk_resources: true,
                }
            } else {
                ImageDiffSideSource::Missing
            }
        } else if abs_path.is_file() {
            ImageDiffSideSource::from_disk_path(abs_path.to_path_buf())
        } else {
            ImageDiffSideSource::Missing
        };
        self.attach_image_diff_sources(did, is_svg, left, right);
    }

    /// Evaluates whether a commit raw diff should open as a visual image diff, returning
    /// `Some((is_svg, left_source, right_source))` only when at least one present side is an
    /// image and no present side is non-image text.
    pub(in crate::app) fn build_commit_image_diff_sources(
        rel_path: &str,
        raw: &CommitFileRawDiff,
    ) -> Option<(bool, ImageDiffSideSource, ImageDiffSideSource)> {
        let old_fmt = detect_diff_side_image_format(
            raw.old_path.as_deref().map(Path::new),
            raw.old_bytes.as_deref(),
        );
        let new_fmt =
            detect_diff_side_image_format(Some(Path::new(rel_path)), raw.new_bytes.as_deref());
        let old_present = raw.old_bytes.is_some();
        let new_present = raw.new_bytes.is_some();
        if (old_present && old_fmt.is_none()) || (new_present && new_fmt.is_none()) {
            return None;
        }
        if old_fmt.is_none() && new_fmt.is_none() {
            return None;
        }
        let is_svg = (!old_present || old_fmt == Some(ImageFormatKind::Svg))
            && (!new_present || new_fmt == Some(ImageFormatKind::Svg));
        let left = match &raw.old_bytes {
            Some(bytes) => ImageDiffSideSource::RawBytes {
                bytes: Arc::from(bytes.as_slice()),
                path_hint: raw.old_path.as_deref().map(PathBuf::from),
                format_hint: None,
            },
            None => ImageDiffSideSource::Missing,
        };
        let right = match &raw.new_bytes {
            Some(bytes) => ImageDiffSideSource::RawBytes {
                bytes: Arc::from(bytes.as_slice()),
                path_hint: Some(PathBuf::from(rel_path)),
                format_hint: None,
            },
            None => ImageDiffSideSource::Missing,
        };
        Some((is_svg, left, right))
    }

    pub(in crate::app) fn attach_compare_paths_image_diff(
        &mut self,
        did: DiffTabId,
        p1: &Path,
        p2: &Path,
    ) {
        let f1 = detect_image_format_from_path(p1);
        let f2 = detect_image_format_from_path(p2);
        let p1_exists = p1.is_file() || self.workspace.vfs.id_for_path(p1).is_some();
        let p2_exists = p2.is_file() || self.workspace.vfs.id_for_path(p2).is_some();
        // Never trap image-vs-text comparisons in visual-only diff mode.
        let both_compatible = (f1.is_some() && f2.is_some())
            || (f1.is_some() && !p2_exists)
            || (f2.is_some() && !p1_exists);
        if !both_compatible {
            return;
        }
        let is_svg = (!p1_exists || f1 == Some(ImageFormatKind::Svg))
            && (!p2_exists || f2 == Some(ImageFormatKind::Svg));
        let side_for = |p: &Path, f: Option<ImageFormatKind>, exists: bool| {
            if !exists {
                ImageDiffSideSource::Missing
            } else if f == Some(ImageFormatKind::Svg) {
                ImageDiffSideSource::LiveSvgBuffer {
                    path_hint: Some(p.to_path_buf()),
                    allow_disk_resources: true,
                }
            } else {
                ImageDiffSideSource::from_disk_path(p.to_path_buf())
            }
        };
        self.attach_image_diff_sources(
            did,
            is_svg,
            side_for(p1, f1, p1_exists),
            side_for(p2, f2, p2_exists),
        );
    }

    pub(in crate::app) fn apply_diff_changes(
        &mut self,
        did: DiffTabId,
        target_path: PathBuf,
        new_text: String,
    ) -> bool {
        let target_canon = crag_core::canonicalize_loose(&target_path);
        let (baseline_info, is_disk_conflict_tab, expected_snap) = self
            .diff_merge
            .diff_tabs
            .get(&did)
            .map_or((None, false, None), |d| {
                let is_conflict_tab = d
                    .dedup_key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("disk_conflict:"));
                let left_matches = d
                    .target_left_path
                    .as_deref()
                    .is_some_and(|p| crag_core::canonicalize_loose(p) == target_canon);
                let right_matches = d
                    .target_right_path
                    .as_deref()
                    .is_some_and(|p| crag_core::canonicalize_loose(p) == target_canon);
                let left_dirty = d.left_buf.version != d.saved_left_version;
                let right_dirty = d.right_buf.version != d.saved_right_version;
                match select_diff_target_side(left_matches, right_matches, left_dirty, right_dirty)
                {
                    Some(true) => (
                        Some((
                            true,
                            d.base_left_text.clone(),
                            d.target_left_baseline.clone(),
                        )),
                        is_conflict_tab,
                        d.target_left_disk_snapshot.clone(),
                    ),
                    Some(false) => (
                        Some((
                            false,
                            d.base_right_text.clone(),
                            d.target_right_baseline.clone(),
                        )),
                        is_conflict_tab,
                        d.target_right_disk_snapshot.clone(),
                    ),
                    None => (None, is_conflict_tab, None),
                }
            });

        // Untouched diff side: never rewrite or re-encode disk files when no edit occurred.
        if let Some((is_left, ref base_pane_text, _)) = baseline_info {
            if *base_pane_text == new_text {
                if let Some(diff) = self.diff_merge.diff_tabs.get_mut(&did) {
                    diff.mark_side_saved(is_left);
                }
                self.runtime.status_msg =
                    format!("No changes to apply for {}", target_path.display());
                return true;
            }
        }

        let open_bid = self.workspace.vfs.id_for_path(&target_path);
        let cur_disk_snapshot = crag_core::DiskSnapshot::capture_from_path(&target_path)
            .ok()
            .flatten();
        let disk_info: Option<(String, crag_core::FileEncoding, crag_core::LineEnding, bool)> =
            std::fs::read(&target_path).ok().map(|raw| {
                let configured = crag_core::EditorConfigProps::resolve_for_file(&target_path)
                    .and_then(|p| p.charset);
                let (decoded, enc) =
                    crag_core::FileEncoding::decode_with_fallback(&raw, configured);
                let utf16_bom = crag_core::has_utf16_bom_bytes(enc, &raw);
                let eol = crag_core::LineEnding::detect(&decoded);
                let lf = decoded.replace("\r\n", "\n").replace('\r', "\n");
                (lf, enc, eol, utf16_bom)
            });

        let (current_text, regular_is_dirty, open_enc_eol_ver) = if let Some(bid) = open_bid {
            if let Some(b) = self.workspace.vfs.get(bid) {
                (
                    Some(b.text()),
                    b.is_dirty(),
                    Some((b.encoding, b.line_ending, b.version)),
                )
            } else {
                (
                    disk_info.as_ref().map(|(t, _, _, _)| t.clone()),
                    false,
                    None,
                )
            }
        } else {
            (
                disk_info.as_ref().map(|(t, _, _, _)| t.clone()),
                false,
                None,
            )
        };

        let mut merged_concurrent = false;
        let final_text =
            if let (Some((_, ref base_pane_text, ref target_baseline)), Some(ref cur_text)) =
                (&baseline_info, &current_text)
            {
                let expected_target = target_baseline.as_deref().unwrap_or(base_pane_text);
                if (cur_text == base_pane_text && cur_text == expected_target)
                    || cur_text == &new_text
                {
                    new_text
                } else if !regular_is_dirty {
                    if let Some(merged) =
                        crag_vcs::merge_non_overlapping_blobs(expected_target, cur_text, &new_text)
                    {
                        merged_concurrent = true;
                        merged
                    } else {
                        let title = target_path.file_name().map_or_else(
                            || target_path.display().to_string(),
                            |s| s.to_string_lossy().into_owned(),
                        );
                        let mut doc = ThreeWayDocument::from_three_blobs(
                            expected_target,
                            cur_text,
                            &new_text,
                        );
                        if let Some((enc, eol, _)) = open_enc_eol_ver {
                            doc.encoding = enc;
                            doc.line_ending = eol;
                        } else if let Some((_, enc, eol, _)) = disk_info.as_ref() {
                            doc.encoding = *enc;
                            doc.line_ending = *eol;
                        }
                        self.open_merge_tab(title, doc, Some(target_path.clone()));
                        self.runtime.status_msg = format!(
                            "Conflict: {} changed since diff opened — opened 3-way merge",
                            target_path.display()
                        );
                        return false;
                    }
                } else {
                    let title = target_path.file_name().map_or_else(
                        || target_path.display().to_string(),
                        |s| s.to_string_lossy().into_owned(),
                    );
                    let mut doc =
                        ThreeWayDocument::from_three_blobs(expected_target, cur_text, &new_text);
                    if let Some((enc, eol, _)) = open_enc_eol_ver {
                        doc.encoding = enc;
                        doc.line_ending = eol;
                    } else if let Some((_, enc, eol, _)) = disk_info.as_ref() {
                        doc.encoding = *enc;
                        doc.line_ending = *eol;
                    }
                    let mid = self.open_merge_tab(title, doc, Some(target_path.clone()));
                    if let (Some(bid), Some((_, _, ver)), Some(m)) = (
                        open_bid,
                        open_enc_eol_ver,
                        self.diff_merge.merge_tabs.get_mut(&mid),
                    ) {
                        m.expected_vfs_version = Some((bid, ver));
                    }
                    self.runtime.status_msg = format!(
                        "Conflict: {} has unsaved edits — opened 3-way merge",
                        target_path.display()
                    );
                    return false;
                }
            } else {
                new_text
            };

        let expected_for_write = if merged_concurrent && !is_disk_conflict_tab {
            cur_disk_snapshot.clone()
        } else {
            expected_snap
        };

        let saved_disk_snapshot = if let Some(bid) = open_bid {
            if self.workspace.vfs.has_conflict(bid) && !is_disk_conflict_tab {
                self.runtime.status_msg = format!(
                    "External file change conflict queued for {} — resolve conflict before applying diff",
                    target_path.display()
                );
                return false;
            }
            let check = self.workspace.vfs.get(bid).map(|b| {
                (
                    b.read_only || b.is_binary,
                    b.encoding,
                    b.encoding.find_unrepresentable_chars(&final_text, 5),
                    b.disk_snapshot.clone(),
                )
            });
            let buf_snap = if let Some((ro, enc, loss, b_snap)) = check {
                if ro {
                    self.runtime.status_msg =
                        format!("Cannot apply diff to read-only {}", target_path.display());
                    return false;
                }
                if !loss.is_lossless() {
                    self.runtime.status_msg = format!(
                        "Cannot apply diff to {} as {}: {}",
                        target_path.display(),
                        enc.label(),
                        loss.summary()
                    );
                    return false;
                }
                b_snap
            } else {
                None
            };
            let effective_expected = expected_for_write.or(buf_snap);
            if let Err(err) =
                crag_core::validate_disk_snapshot(&target_path, effective_expected.as_ref())
            {
                if matches!(err, crag_core::CheckedWriteError::ExternalChange { .. }) {
                    self.workspace.vfs.queue_conflict_from_disk(bid);
                }
                self.runtime.status_msg = format!(
                    "Failed to apply diff changes to {}: {err}",
                    target_path.display()
                );
                return false;
            }

            let mut map = self.collect_carets_map();
            let mut dummy = CaretSet::single(0);
            let carets = map.get_mut(&bid).unwrap_or(&mut dummy);
            let (replaced, save_res) = if let Some(b) = self.workspace.vfs.get_mut(bid) {
                let changed = b.replace_all_text(&final_text, carets);
                let res = b.save_with_expected_snapshot(
                    effective_expected.as_ref(),
                    crag_core::TrimWhitespaceMode::None,
                    false,
                    carets,
                    false,
                );
                if res.is_err() && changed {
                    let _ = b.undo(carets);
                }
                (changed, res)
            } else {
                (false, Ok(target_path.clone()))
            };
            let _ = replaced;
            self.apply_carets_map(&map);
            match save_res {
                Ok(_) => {
                    if is_disk_conflict_tab {
                        self.workspace.vfs.clear_conflict(bid);
                    }
                    self.clamp_open_carets_and_invalidate(bid);
                    self.workspace
                        .vfs
                        .get(bid)
                        .and_then(|b| b.disk_snapshot.clone())
                }
                Err(err) => {
                    if crag_core::is_disk_conflict_error(&err) {
                        self.workspace.vfs.queue_conflict_from_disk(bid);
                    }
                    self.runtime.status_msg = format!(
                        "Failed to apply diff changes to {}: {err}",
                        target_path.display()
                    );
                    return false;
                }
            }
        } else {
            let (enc, eol, utf16_bom) = disk_info.as_ref().map_or(
                (
                    crag_core::FileEncoding::Utf8,
                    crag_core::LineEnding::Lf,
                    true,
                ),
                |(_, e, le, bom)| (*e, *le, *bom),
            );
            let loss = enc.find_unrepresentable_chars(&final_text, 5);
            if !loss.is_lossless() {
                self.runtime.status_msg = format!(
                    "Cannot apply diff to {} as {}: {}",
                    target_path.display(),
                    enc.label(),
                    loss.summary()
                );
                return false;
            }
            let with_eol = normalize_eol_for_write(&final_text, eol);
            let bytes = enc.encode_with_bom(&with_eol, utf16_bom);
            let effective_expected = expected_for_write.as_ref().or(cur_disk_snapshot.as_ref());
            match crag_core::atomic_write_checked(&target_path, effective_expected, &bytes) {
                Ok(snap) => Some(snap),
                Err(err) => {
                    self.runtime.status_msg = format!(
                        "Failed to apply diff changes to {}: {err}",
                        target_path.display()
                    );
                    return false;
                }
            }
        };

        if let Some(diff) = self.diff_merge.diff_tabs.get_mut(&did) {
            if let Some((is_left, _, _)) = baseline_info {
                if merged_concurrent {
                    if is_left {
                        diff.left_buf
                            .replace_all_text(&final_text, &mut diff.left_view.carets);
                    } else {
                        diff.right_buf
                            .replace_all_text(&final_text, &mut diff.right_view.carets);
                    }
                    diff.recompute_diff_and_folds();
                }
                if is_left {
                    diff.target_left_disk_snapshot = saved_disk_snapshot;
                } else {
                    diff.target_right_disk_snapshot = saved_disk_snapshot;
                }
                diff.mark_side_saved(is_left);
            } else {
                diff.target_right_disk_snapshot = saved_disk_snapshot;
                diff.mark_saved();
            }
        }
        self.refresh_git_state();
        self.runtime.status_msg = if merged_concurrent {
            format!(
                "Merged non-overlapping diff changes into {}",
                target_path.display()
            )
        } else {
            format!("Applied diff changes to {}", target_path.display())
        };
        true
    }

    fn configure_left_file_target(
        &mut self,
        did: DiffTabId,
        left_path: &Path,
        left_disk_snap: Option<crag_core::DiskSnapshot>,
        left_target_baseline: Option<String>,
        existed_dirty: bool,
    ) {
        if let Some(diff) = self.diff_merge.diff_tabs.get_mut(&did) {
            diff.target_left_path = Some(left_path.to_path_buf());
            diff.target_left_disk_snapshot = left_disk_snap;
            diff.left_buf.path = Some(left_path.to_path_buf());
            if !existed_dirty {
                diff.saved_left_version = diff.left_buf.version;
                diff.base_left_text = diff.left_buf.text();
                diff.target_left_baseline = left_target_baseline;
            }
        }
    }

    pub(crate) fn open_compare_files(&mut self, p1: &Path, p2: &Path) -> DiffTabId {
        let f1 = detect_image_format_from_path(p1);
        let f2 = detect_image_format_from_path(p2);
        let p1_exists = p1.is_file() || self.workspace.vfs.id_for_path(p1).is_some();
        let p2_exists = p2.is_file() || self.workspace.vfs.id_for_path(p2).is_some();
        let skip_text_diff = ((f1.is_some() && f2.is_some())
            || (f1.is_some() && !p2_exists)
            || (f2.is_some() && !p1_exists))
            && (f1.is_some_and(ImageFormatKind::is_raster)
                || f2.is_some_and(ImageFormatKind::is_raster));

        let left_target_baseline = (!skip_text_diff)
            .then(|| self.snapshot_target_text(p1))
            .flatten();
        let right_target_baseline = (!skip_text_diff)
            .then(|| self.snapshot_target_text(p2))
            .flatten();
        let t1 = left_target_baseline.as_deref().unwrap_or("");
        let t2 = right_target_baseline.as_deref().unwrap_or("");
        let n1 = p1
            .file_name()
            .map_or_default(|s| s.to_string_lossy().into_owned());
        let n2 = p2
            .file_name()
            .map_or_default(|s| s.to_string_lossy().into_owned());
        let c1 = crag_core::canonicalize_loose(p1);
        let c2 = crag_core::canonicalize_loose(p2);
        let dedup_key = format!("compare:{}:{}", c1.display(), c2.display());
        let existed_dirty = self
            .diff_merge
            .diff_tabs
            .values()
            .find(|d| d.dedup_key.as_deref() == Some(dedup_key.as_str()))
            .is_some_and(DiffTabState::is_dirty);
        let did = self.open_diff_tab_inner(
            DiffTabSpec {
                dedup_key: Some(dedup_key),
                tab_title: format!("{n1} vs {n2}"),
                tooltip: format!("Compare {} vs {}", p1.display(), p2.display()),
                left: DiffPaneSpec {
                    label: n1,
                    text: t1,
                    editable: !skip_text_diff,
                },
                right: DiffPaneSpec {
                    label: n2,
                    text: t2,
                    editable: !skip_text_diff,
                },
                target_right_path: Some(p2.to_path_buf()),
            },
            Some(right_target_baseline.as_deref()),
        );
        let left_disk_snap = crag_core::DiskSnapshot::capture_from_path(p1)
            .ok()
            .flatten();
        self.configure_left_file_target(
            did,
            p1,
            left_disk_snap,
            left_target_baseline,
            existed_dirty,
        );
        self.attach_compare_paths_image_diff(did, p1, p2);
        did
    }

    pub(crate) fn open_compare_file_with_editor(&mut self, other_path: &Path) {
        let other_fmt = detect_image_format_from_path(other_path);
        let other_name = other_path.file_name().map_or_else(
            || other_path.display().to_string(),
            |s| s.to_string_lossy().into_owned(),
        );
        let other_canon = crag_core::canonicalize_loose(other_path);
        let left_disk_snap = crag_core::DiskSnapshot::capture_from_path(other_path)
            .ok()
            .flatten();
        if let Some(bid) = self.active_buffer_id() {
            if let Some(buf) = self.workspace.vfs.get(bid) {
                let title = buf.title.clone();
                let editor_path = buf.path.clone();
                let ed_fmt = self
                    .workspace
                    .image_cache
                    .detect_buffer_image_format(bid, buf);
                let ed_in_mem_bytes = match self.workspace.image_cache.in_memory_meta.get(&bid) {
                    Some(InMemoryImageMeta::RasterBytes { bytes, .. }) => Some(Arc::clone(bytes)),
                    _ => None,
                };
                let visual_compatible = other_fmt.is_some() && ed_fmt.is_some();
                let skip_text_diff = visual_compatible
                    && (other_fmt.is_some_and(ImageFormatKind::is_raster)
                        || ed_fmt.is_some_and(ImageFormatKind::is_raster));

                let left_target_baseline = (!skip_text_diff)
                    .then(|| self.snapshot_target_text(other_path))
                    .flatten();
                let other_text = left_target_baseline.as_deref().unwrap_or("");
                let editor_text = if skip_text_diff {
                    String::new()
                } else {
                    buf.text()
                };
                let ed_identity = match &editor_path {
                    Some(p) => format!("path:{}", crag_core::canonicalize_loose(p).display()),
                    None => format!("buf:{}", bid.0),
                };
                let dedup_key = format!("compare_ed:{}:{ed_identity}", other_canon.display());
                let existed_dirty = self
                    .diff_merge
                    .diff_tabs
                    .values()
                    .find(|d| d.dedup_key.as_deref() == Some(dedup_key.as_str()))
                    .is_some_and(DiffTabState::is_dirty);
                let right_baseline =
                    (!skip_text_diff && editor_path.is_some()).then_some(editor_text.as_str());
                let did = self.open_diff_tab_inner(
                    DiffTabSpec {
                        dedup_key: Some(dedup_key),
                        tab_title: format!("{other_name} vs {title}"),
                        tooltip: format!("Compare {} with Editor ({title})", other_path.display()),
                        left: DiffPaneSpec {
                            label: other_name,
                            text: other_text,
                            editable: !skip_text_diff,
                        },
                        right: DiffPaneSpec {
                            label: title,
                            text: &editor_text,
                            editable: !skip_text_diff,
                        },
                        target_right_path: editor_path.clone(),
                    },
                    Some(right_baseline),
                );
                self.configure_left_file_target(
                    did,
                    other_path,
                    left_disk_snap,
                    left_target_baseline,
                    existed_dirty,
                );
                if visual_compatible {
                    let is_svg = other_fmt == Some(ImageFormatKind::Svg)
                        && ed_fmt == Some(ImageFormatKind::Svg);
                    let left_src = if !other_path.is_file()
                        && self.workspace.vfs.id_for_path(other_path).is_none()
                    {
                        ImageDiffSideSource::Missing
                    } else if other_fmt == Some(ImageFormatKind::Svg) {
                        ImageDiffSideSource::LiveSvgBuffer {
                            path_hint: Some(other_path.to_path_buf()),
                            allow_disk_resources: true,
                        }
                    } else {
                        ImageDiffSideSource::from_disk_path(other_path.to_path_buf())
                    };
                    let right_src = if ed_fmt == Some(ImageFormatKind::Svg) {
                        ImageDiffSideSource::LiveSvgBuffer {
                            path_hint: editor_path.clone(),
                            allow_disk_resources: editor_path.is_some(),
                        }
                    } else if let Some(bytes) = ed_in_mem_bytes {
                        ImageDiffSideSource::RawBytes {
                            bytes,
                            path_hint: editor_path,
                            format_hint: None,
                        }
                    } else if let Some(ed_p) = editor_path.filter(|p| p.is_file()) {
                        ImageDiffSideSource::from_disk_path(ed_p)
                    } else {
                        ImageDiffSideSource::Missing
                    };
                    self.attach_image_diff_sources(did, is_svg, left_src, right_src);
                }
                return;
            }
        }
        let left_target_baseline = self.snapshot_target_text(other_path);
        let other_text = left_target_baseline.as_deref().unwrap_or("");
        let dedup_key = format!("compare_ed:{}", other_canon.display());
        let existed_dirty = self
            .diff_merge
            .diff_tabs
            .values()
            .find(|d| d.dedup_key.as_deref() == Some(dedup_key.as_str()))
            .is_some_and(DiffTabState::is_dirty);
        let did = self.open_diff_tab_inner(
            DiffTabSpec {
                dedup_key: Some(dedup_key),
                tab_title: format!("{other_name} vs Scratch"),
                tooltip: format!("Compare {} with Scratch", other_path.display()),
                left: DiffPaneSpec {
                    label: other_name,
                    text: other_text,
                    editable: true,
                },
                right: DiffPaneSpec {
                    label: "Scratch".to_string(),
                    text: "",
                    editable: true,
                },
                target_right_path: None,
            },
            Some(None),
        );
        self.configure_left_file_target(
            did,
            other_path,
            left_disk_snap,
            left_target_baseline,
            existed_dirty,
        );
    }

    /// Remaps file and folder-prefix paths across all open diff and merge tabs after a project rename.
    pub(in crate::app) fn rename_diff_and_merge_paths(&mut self, old_path: &Path, new_path: &Path) {
        let old_canon = crag_core::canonicalize_loose(old_path);
        let new_canon = crag_core::canonicalize_loose(new_path);
        let old_canon_str = old_canon.display().to_string();
        let new_canon_str = new_canon.display().to_string();
        let old_raw_str = old_path.display().to_string();
        let new_raw_str = new_path.display().to_string();
        let project_root = self.workspace.project_root.as_deref();

        for diff in self.diff_merge.diff_tabs.values_mut() {
            let mut changed = false;
            if let Some(ref lp) = diff.target_left_path.clone() {
                if let Some(np) = remap_path_with_prefix(lp, &old_canon, &new_canon) {
                    let old_name = lp
                        .file_name()
                        .map_or_default(|s| s.to_string_lossy().into_owned());
                    let new_name = np
                        .file_name()
                        .map_or_default(|s| s.to_string_lossy().into_owned());
                    if let Some(new_lbl) =
                        remap_diff_pane_label(&diff.left_label, lp, &np, project_root)
                    {
                        diff.left_label = new_lbl;
                    }
                    if !old_name.is_empty() && old_name != new_name {
                        diff.tab_title = diff.tab_title.replace(&old_name, &new_name);
                    }
                    diff.tooltip = diff
                        .tooltip
                        .replace(&lp.display().to_string(), &np.display().to_string());
                    diff.target_left_path = Some(np.clone());
                    diff.left_buf.path = Some(np);
                    diff.clear_syntax_caches();
                    changed = true;
                }
            }
            if let Some(ref rp) = diff.target_right_path.clone() {
                if let Some(np) = remap_path_with_prefix(rp, &old_canon, &new_canon) {
                    let old_name = rp
                        .file_name()
                        .map_or_default(|s| s.to_string_lossy().into_owned());
                    let new_name = np
                        .file_name()
                        .map_or_default(|s| s.to_string_lossy().into_owned());
                    if let Some(new_lbl) =
                        remap_diff_pane_label(&diff.right_label, rp, &np, project_root)
                    {
                        diff.right_label = new_lbl;
                    }
                    if !old_name.is_empty() && old_name != new_name {
                        diff.tab_title = diff.tab_title.replace(&old_name, &new_name);
                    }
                    diff.tooltip = diff
                        .tooltip
                        .replace(&rp.display().to_string(), &np.display().to_string());
                    diff.target_right_path = Some(np.clone());
                    diff.right_buf.path = Some(np.clone());
                    if diff.target_left_path.is_none() {
                        diff.left_buf.path = Some(np);
                    }
                    diff.clear_syntax_caches();
                    changed = true;
                }
            }
            if let Some(ref hint) = diff.syntax_path_hint.clone() {
                if let Some(np) = remap_path_with_prefix(hint, &old_canon, &new_canon) {
                    diff.syntax_path_hint = Some(np);
                }
            }
            if let Some(DiffFileSeries::WorkingTree { ref mut paths, .. }) = diff.nav_series {
                for p in paths.iter_mut() {
                    if let Some(np) = remap_path_with_prefix(p, &old_canon, &new_canon) {
                        *p = np;
                    }
                }
            }
            if let Some(ref mut im) = diff.image_diff {
                for side in [&mut im.left, &mut im.right] {
                    match &mut side.source {
                        ImageDiffSideSource::DiskPath { path, .. } => {
                            if let Some(np) = remap_path_with_prefix(path, &old_canon, &new_canon) {
                                *path = np;
                                changed = true;
                            }
                        }
                        ImageDiffSideSource::LiveSvgBuffer { path_hint, .. }
                        | ImageDiffSideSource::RawBytes { path_hint, .. } => {
                            if let Some(ref p) = path_hint.clone() {
                                if let Some(np) = remap_path_with_prefix(p, &old_canon, &new_canon)
                                {
                                    *path_hint = Some(np);
                                    changed = true;
                                }
                            }
                        }
                        ImageDiffSideSource::Missing => {}
                    }
                }
            }
            if changed {
                if let Some(ref mut key) = diff.dedup_key {
                    *key = remap_dedup_key(
                        key,
                        &old_canon_str,
                        &new_canon_str,
                        &old_raw_str,
                        &new_raw_str,
                    );
                }
            }
        }

        for m in self.diff_merge.merge_tabs.values_mut() {
            let mut changed = false;
            if let Some(ref tp) = m.target_output_path.clone() {
                if let Some(np) = remap_path_with_prefix(tp, &old_canon, &new_canon) {
                    let old_name = tp
                        .file_name()
                        .map_or_default(|s| s.to_string_lossy().into_owned());
                    let new_name = np
                        .file_name()
                        .map_or_default(|s| s.to_string_lossy().into_owned());
                    m.target_output_path = Some(np.clone());
                    m.left_buf.path = Some(np.clone());
                    m.center_buf.path = Some(np.clone());
                    m.right_buf.path = Some(np.clone());
                    if !old_name.is_empty() && old_name != new_name {
                        m.tab_title = format!("Merge: {new_name}");
                    }
                    m.tooltip = m
                        .tooltip
                        .replace(&tp.display().to_string(), &np.display().to_string());
                    changed = true;
                }
            }
            if let Some(root) = project_root {
                let rel_abs = root.join(&m.rel_path);
                if let Some(np) = remap_path_with_prefix(&rel_abs, &old_canon, &new_canon) {
                    if let Ok(new_rel) = np.strip_prefix(root) {
                        let new_rel_str = new_rel.to_string_lossy().replace('\\', "/");
                        m.tooltip = m.tooltip.replace(&m.rel_path, &new_rel_str);
                        m.rel_path = new_rel_str;
                        if let Some(fname) = np.file_name() {
                            m.tab_title = format!("Merge: {}", fname.to_string_lossy());
                        }
                        m.left_buf.path = Some(np.clone());
                        m.center_buf.path = Some(np.clone());
                        m.right_buf.path = Some(np);
                        changed = true;
                    }
                }
            }
            if changed {
                if let Some(ref mut key) = m.dedup_key {
                    *key = remap_dedup_key(
                        key,
                        &old_canon_str,
                        &new_canon_str,
                        &old_raw_str,
                        &new_raw_str,
                    );
                }
            }
        }
    }

    pub(crate) fn step_diff_series(&mut self, did: DiffTabId, delta: isize) {
        let Some(diff) = self.diff_merge.diff_tabs.get(&did) else {
            return;
        };
        if diff.is_dirty() {
            self.runtime.status_msg =
                "Apply or revert unsaved diff edits before switching files".to_string();
            return;
        }
        let Some(series) = diff.nav_series.clone() else {
            return;
        };
        let Some(new_idx) = step_series_index(series.index(), series.len(), delta) else {
            return;
        };
        match series {
            DiffFileSeries::WorkingTree { paths, .. } => {
                let target = paths[new_idx].clone();
                let is_raster = is_raster_image_path(&target);
                let preloaded_head = if is_raster {
                    Some(
                        self.vcs
                            .git
                            .as_ref()
                            .and_then(|g| g.head_file_raw_bytes_with_path(&target)),
                    )
                } else {
                    None
                };
                let (working, head, staged, has_head_svg) = if is_raster {
                    (
                        String::new(),
                        String::new(),
                        std::collections::HashSet::new(),
                        None,
                    )
                } else {
                    let working = self
                        .workspace
                        .vfs
                        .id_for_path(&target)
                        .and_then(|id| self.workspace.vfs.get(id).map(TextBuffer::text))
                        .unwrap_or_else(|| Self::read_text_auto_lf(&target));
                    let head_opt = self
                        .vcs
                        .git
                        .as_ref()
                        .and_then(|g| g.head_file_content(&target));
                    let has_head = Some(head_opt.is_some());
                    let head = head_opt.unwrap_or_default();
                    let staged = self
                        .vcs
                        .git
                        .as_ref()
                        .map_or_default(|g| g.staged_hunk_ids(&target, &working));
                    (working, head, staged, has_head)
                };
                let fname = target.file_name().map_or_else(
                    || target.display().to_string(),
                    |s| s.to_string_lossy().into_owned(),
                );
                let rel_lbl = self
                    .workspace
                    .project_root
                    .as_deref()
                    .and_then(|r| target.strip_prefix(r).ok())
                    .map_or_else(|| fname.clone(), |p| p.to_string_lossy().replace('\\', "/"));
                if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
                    let dedup_key = Some(format!("git_head:{}", target.display()));
                    d.refresh_if_clean(DiffTabSpec {
                        dedup_key: dedup_key.clone(),
                        tab_title: format!("Diff: {fname}"),
                        tooltip: format!("Git Diff — {rel_lbl} (HEAD vs Working)"),
                        left: DiffPaneSpec {
                            label: "HEAD".to_string(),
                            text: &head,
                            editable: false,
                        },
                        right: DiffPaneSpec {
                            label: rel_lbl,
                            text: &working,
                            editable: !is_raster,
                        },
                        target_right_path: Some(target.clone()),
                    });
                    d.is_working_tree_git_diff = true;
                    if d.diff_opts == crag_vcs::DiffOptions::default() {
                        d.set_staged_hunk_ids(staged);
                    } else {
                        d.staged_hunk_ids.clear();
                        d.staged_hunk_ids_key = None;
                    }
                    d.dedup_key = dedup_key;
                    d.pending_scroll_to_first_hunk = true;
                    d.nav_series = Some(DiffFileSeries::WorkingTree {
                        paths,
                        index: new_idx,
                    });
                }
                self.attach_working_tree_image_diff_with_head(
                    did,
                    &target,
                    preloaded_head,
                    has_head_svg,
                );
                if self
                    .diff_merge
                    .diff_tabs
                    .get(&did)
                    .is_some_and(|d| d.image_diff.is_none())
                {
                    self.workers.clear_image_pending_for_diff(did);
                }
            }
            DiffFileSeries::Commit { oid, rel_paths, .. } => {
                let rel = rel_paths[new_idx].clone();
                let raw_opt = self
                    .vcs
                    .git
                    .as_ref()
                    .and_then(|g| g.commit_file_raw_diff_details(&oid, &rel).ok());
                if let Some(raw) = raw_opt {
                    let img_sources = Self::build_commit_image_diff_sources(&rel, &raw);
                    let is_raster_diff =
                        img_sources.as_ref().is_some_and(|(is_svg, _, _)| !*is_svg);
                    let (old_text, new_text) = if is_raster_diff {
                        (String::new(), String::new())
                    } else {
                        let decode = |opt: &Option<Vec<u8>>| {
                            opt.as_deref().map_or_else(String::new, |b| {
                                let (txt, _) = crag_core::FileEncoding::decode_auto(b);
                                crag_core::normalize_to_lf(&txt).into_owned()
                            })
                        };
                        (decode(&raw.old_bytes), decode(&raw.new_bytes))
                    };
                    let short_oid = &oid[..7.min(oid.len())];
                    let fname = Path::new(&rel)
                        .file_name()
                        .map_or_else(|| rel.clone(), |s| s.to_string_lossy().into_owned());
                    let (left_label, tooltip) = commit_diff_pane_labels(
                        short_oid,
                        &rel,
                        raw.old_path.as_deref(),
                        raw.is_merge_first_parent,
                    );
                    if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
                        let dedup_key = Some(format!("commit:{oid}:{rel}"));
                        d.refresh_if_clean(DiffTabSpec {
                            dedup_key: dedup_key.clone(),
                            tab_title: format!("Diff: {fname} ({short_oid})"),
                            tooltip,
                            left: DiffPaneSpec {
                                label: left_label,
                                text: &old_text,
                                editable: false,
                            },
                            right: DiffPaneSpec {
                                label: short_oid.to_string(),
                                text: &new_text,
                                editable: false,
                            },
                            target_right_path: None,
                        });
                        d.is_working_tree_git_diff = false;
                        d.staged_hunk_ids.clear();
                        d.staged_hunk_ids_key = None;
                        d.dedup_key = dedup_key;
                        d.syntax_path_hint = Some(PathBuf::from(&rel));
                        d.pending_scroll_to_first_hunk = true;
                        d.nav_series = Some(DiffFileSeries::Commit {
                            oid: oid.clone(),
                            rel_paths,
                            index: new_idx,
                        });
                    }
                    if let Some((is_svg, left, right)) = img_sources {
                        self.attach_image_diff_sources(did, is_svg, left, right);
                    } else {
                        self.workers.clear_image_pending_for_diff(did);
                    }
                }
            }
        }
    }
}
