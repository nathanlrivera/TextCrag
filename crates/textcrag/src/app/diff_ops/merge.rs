//! Three-way merge tab lifecycle, destination baseline review, and checked merge save.

use super::helpers::{
    build_merge_write_warning, build_repo_merge_write_warning, compute_merge_expected_state,
};
use crate::app::{FocusTarget, TextCragApp};
use crate::popups::diff_and_merge::{
    MergeDestinationWarning, MergeDestinationWarningKind, MergeTabState,
};
use crate::widgets::tabs_and_splits::{MergeTabId, TabKind};
use crag_core::CaretSet;
use crag_vcs::ThreeWayDocument;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

impl TextCragApp {
    /// Opens or focuses a first-class 3-Way Merge document tab inside the active editor split.
    pub(crate) fn open_merge_tab(
        &mut self,
        rel_path: String,
        doc: ThreeWayDocument,
        target_output_path: Option<PathBuf>,
    ) -> MergeTabId {
        let dedup_key = format!(
            "merge:{}",
            target_output_path
                .as_ref()
                .map_or_else(|| rel_path.clone(), |p| p.display().to_string())
        );
        if let Some((&mid, _)) = self
            .diff_merge
            .merge_tabs
            .iter()
            .find(|(_, m)| m.dedup_key.as_deref() == Some(dedup_key.as_str()))
        {
            let target_gid = self
                .workspace
                .splits
                .find_group_with_merge(mid)
                .unwrap_or(self.workspace.active_group_id);
            self.workspace.active_group_id = target_gid;
            self.workspace.tab_tick += 1;
            let tick = self.workspace.tab_tick;
            let limit = self.cfg.tab_limit;
            if let Some(g) = self.workspace.splits.find_group_mut(target_gid) {
                g.open_or_focus_merge(
                    mid,
                    tick,
                    limit,
                    &self.workspace.vfs,
                    &self.diff_merge.diff_tabs,
                    &self.diff_merge.merge_tabs,
                );
            }
            self.panels.focus = FocusTarget::Editor;
            return mid;
        }

        let mid = MergeTabId(self.diff_merge.next_merge_tab_id);
        self.diff_merge.next_merge_tab_id += 1;
        let mut state = MergeTabState::new(rel_path, doc, target_output_path);
        if state.expected_output_disk_state.is_none() {
            if let Some(ref git) = self.vcs.git {
                let target_abs = git.workdir().join(state.rel_path.replace('\\', "/"));
                state.capture_destination_baseline(&target_abs);
            }
        }
        self.diff_merge.merge_tabs.insert(mid, state);
        self.workspace.tab_tick += 1;
        let tick = self.workspace.tab_tick;
        let limit = self.cfg.tab_limit;
        if let Some(g) = self
            .workspace
            .splits
            .find_group_mut(self.workspace.active_group_id)
        {
            g.open_or_focus_merge(
                mid,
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
        mid
    }

    pub(in crate::app) fn gc_unused_merge_tabs(&mut self) {
        let splits = &self.workspace.splits;
        self.diff_merge
            .merge_tabs
            .retain(|&mid, _| splits.contains_merge_tab(mid));
    }

    pub(in crate::app) fn close_merge_tab_without_prompt(&mut self, mid: MergeTabId) {
        let mut gids = Vec::new();
        self.workspace.splits.group_ids(&mut gids);
        for gid in gids {
            let indices: Vec<usize> = self.workspace.splits.find_group(gid).map_or_default(|g| {
                g.tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.kind == TabKind::Merge(mid))
                    .map(|(i, _)| i)
                    .collect()
            });
            if !indices.is_empty() {
                self.force_close_multiple(gid, &indices);
            }
        }
    }

    pub(crate) fn resolve_merge_tab(
        &mut self,
        mid: MergeTabId,
        rel_path: String,
        target_output_path: Option<PathBuf>,
        resolved_text: String,
    ) -> bool {
        self.resolve_merge_tab_inner(mid, rel_path, target_output_path, resolved_text, None)
    }

    pub(crate) fn review_merge_destination(&mut self, mid: MergeTabId) -> bool {
        let Some((rel_path, target_output_path, prev_path, prev_state)) =
            self.diff_merge.merge_tabs.get(&mid).map(|m| {
                (
                    m.rel_path.clone(),
                    m.target_output_path.clone(),
                    m.expected_output_path.clone(),
                    m.expected_output_disk_state.clone(),
                )
            })
        else {
            return false;
        };
        let Some(dest_abs) = target_output_path.or_else(|| {
            self.vcs
                .git
                .as_ref()
                .map(|g| g.workdir().join(rel_path.replace('\\', "/")))
        }) else {
            self.runtime.status_msg =
                "No Git repository or output file target for merge tab".into();
            return false;
        };
        let observed = crag_core::DiskSnapshot::capture_expected_state_from_path(&dest_abs);
        if let crag_core::ExpectedDiskState::CaptureFailed(ref reason) = observed {
            if let Some(m) = self.diff_merge.merge_tabs.get_mut(&mid) {
                m.expected_output_path = Some(dest_abs.clone());
                m.expected_output_disk_state = Some(observed.clone());
                m.destination_warning = Some(MergeDestinationWarning {
                    path: dest_abs.clone(),
                    kind: MergeDestinationWarningKind::CaptureFailed(reason.clone()),
                });
            }
            self.runtime.status_msg = format!(
                "Could not inspect destination {}: {reason}",
                dest_abs.display()
            );
            return false;
        }
        let matches_previous = prev_path.as_deref().is_some_and(|p| {
            crag_core::canonicalize_loose(p) == crag_core::canonicalize_loose(&dest_abs)
        }) && prev_state.as_ref().is_some_and(|prev| {
            !matches!(prev, crag_core::ExpectedDiskState::CaptureFailed(_)) && *prev == observed
        });
        if matches_previous {
            if let Some(m) = self.diff_merge.merge_tabs.get_mut(&mid) {
                m.destination_warning = None;
            }
            self.runtime.status_msg =
                format!("Destination {} matches baseline", dest_abs.display());
            return true;
        }
        let summary = match &observed {
            crag_core::ExpectedDiskState::Missing => format!(
                "Destination {} was deleted on disk — review resolution before clicking Recreate & Save",
                dest_abs.display()
            ),
            crag_core::ExpectedDiskState::Snapshot(_) => format!(
                "Destination {} changed on disk — review resolution before clicking Overwrite & Save",
                dest_abs.display()
            ),
            crag_core::ExpectedDiskState::CaptureFailed(_) => unreachable!(),
        };
        if let Some(m) = self.diff_merge.merge_tabs.get_mut(&mid) {
            m.destination_warning = Some(MergeDestinationWarning {
                path: dest_abs,
                kind: MergeDestinationWarningKind::ExternalChange {
                    observed,
                    summary: summary.clone(),
                },
            });
        }
        self.runtime.status_msg = summary;
        true
    }

    pub(crate) fn approve_merge_destination_and_resolve(
        &mut self,
        mid: MergeTabId,
        rel_path: String,
        target_output_path: Option<PathBuf>,
        resolved_text: String,
    ) -> bool {
        let approved = self
            .diff_merge
            .merge_tabs
            .get(&mid)
            .and_then(|m| m.destination_warning.as_ref())
            .and_then(|w| match &w.kind {
                MergeDestinationWarningKind::ExternalChange { observed, .. }
                    if !matches!(observed, crag_core::ExpectedDiskState::CaptureFailed(_)) =>
                {
                    Some((w.path.clone(), observed.clone()))
                }
                _ => None,
            });
        if approved.is_none() {
            let _ = self.review_merge_destination(mid);
            self.runtime.status_msg = "Destination baseline requires review before saving".into();
            return false;
        }
        self.resolve_merge_tab_inner(mid, rel_path, target_output_path, resolved_text, approved)
    }

    fn reload_open_buffer_after_merge_write(&mut self, dest: &Path) {
        if let Some(bid) = self.workspace.vfs.id_for_path(dest) {
            let mut map = self.collect_carets_map();
            let mut dummy = CaretSet::single(0);
            let carets = map.get_mut(&bid).unwrap_or(&mut dummy);
            let reloaded_ok = self
                .workspace
                .vfs
                .get_mut(bid)
                .is_some_and(|b| b.reload_from_disk(carets).is_ok());
            self.apply_carets_map(&map);
            if reloaded_ok {
                self.workspace.vfs.clear_conflict(bid);
            }
            self.clamp_open_carets_and_invalidate(bid);
        }
    }

    fn resolve_merge_tab_inner(
        &mut self,
        mid: MergeTabId,
        rel_path: String,
        target_output_path: Option<PathBuf>,
        resolved_text: String,
        approved_override: Option<(PathBuf, crag_core::ExpectedDiskState)>,
    ) -> bool {
        let target_abs = target_output_path.clone().or_else(|| {
            self.vcs
                .git
                .as_ref()
                .map(|g| g.workdir().join(rel_path.replace('\\', "/")))
        });
        let merge_meta = self.diff_merge.merge_tabs.get(&mid).map(|m| {
            (
                m.unresolved_count(),
                m.pending_count(),
                m.rel_path.clone(),
                m.doc.encoding,
                m.expected_vfs_version,
                m.expected_output_path.clone(),
                m.expected_output_disk_state.clone(),
            )
        });
        let (encoding, expected_vfs_version, expected_output_path, expected_output_disk_state) =
            if let Some((unresolved, pending, m_rel, enc, exp_ver, exp_path, exp_disk)) = merge_meta
            {
                if unresolved > 0 {
                    self.runtime.status_msg =
                        format!("Resolve {unresolved} remaining conflict(s) before saving {m_rel}");
                    return false;
                }
                if pending > 0 {
                    self.runtime.status_msg = format!(
                        "Apply or ignore {pending} pending change(s) before saving {m_rel}"
                    );
                    return false;
                }
                (enc, exp_ver, exp_path, exp_disk)
            } else {
                (crag_core::FileEncoding::Utf8, None, None, None)
            };
        let Some(ref dest_abs) = target_abs else {
            self.runtime.status_msg =
                "No Git repository or output file target for merge tab".into();
            return false;
        };
        let dest_canon = crag_core::canonicalize_loose(dest_abs);
        let expected_state = compute_merge_expected_state(
            &dest_canon,
            approved_override,
            expected_output_path.as_deref(),
            expected_output_disk_state,
        );
        let resolved_lf = resolved_text.replace("\r\n", "\n").replace('\r', "\n");
        let include_utf16_bom = target_abs
            .as_deref()
            .and_then(|abs| {
                self.workspace
                    .vfs
                    .id_for_path(abs)
                    .and_then(|bid| self.workspace.vfs.get(bid))
                    .map(|b| b.utf16_bom)
                    .or_else(|| {
                        std::fs::read(abs)
                            .ok()
                            .map(|raw| crag_core::has_utf16_bom_bytes(encoding, &raw))
                    })
            })
            .unwrap_or(true);
        let encoded_bytes = encoding.encode_with_bom(&resolved_text, include_utf16_bom);

        // Bug 05 guard: never silently discard unsaved edits in an open ordinary editor buffer.
        if let Some(ref abs) = target_abs {
            if let Some(bid) = self
                .workspace
                .vfs
                .id_for_path(abs)
                .filter(|&bid| self.workspace.splits.contains_buffer(bid))
            {
                if let Some(b) = self.workspace.vfs.get(bid) {
                    if b.is_dirty()
                        && b.text() != resolved_lf
                        && expected_vfs_version != Some((bid, b.version))
                    {
                        self.runtime.status_msg = format!(
                            "Cannot apply merge: {} has unsaved edits in the editor — save or discard them first",
                            abs.display()
                        );
                        return false;
                    }
                }
            }
        }

        // Bug 04 guard: verify lossless encoding before writing/staging.
        let loss = encoding.find_unrepresentable_chars(&resolved_lf, 5);
        if !loss.is_lossless() {
            self.runtime.status_msg = format!(
                "Cannot save merge for {rel_path} as {}: {}",
                encoding.label(),
                loss.summary()
            );
            return false;
        }

        if let Some(dest) = target_output_path {
            match crag_core::atomic_write_checked_state(
                &dest,
                Some(&expected_state),
                &encoded_bytes,
            ) {
                Ok(_) => {
                    if let Some(m) = self.diff_merge.merge_tabs.get_mut(&mid) {
                        m.destination_warning = None;
                        m.mark_saved();
                    }
                    self.reload_open_buffer_after_merge_write(&dest);
                    if let Some(ref flag) = self.diff_merge.cli_merge_resolved {
                        flag.store(true, Ordering::Release);
                    }
                    self.close_merge_tab_without_prompt(mid);
                    self.runtime.status_msg = format!("Saved resolved merge to {}", dest.display());
                    if self.diff_merge.cli_merge_mode {
                        self.runtime.allow_immediate_close = true;
                        self.diff_merge.pending_cli_close = true;
                    }
                    true
                }
                Err(e) => {
                    if let Some(m) = self.diff_merge.merge_tabs.get_mut(&mid) {
                        m.destination_warning =
                            Some(build_merge_write_warning(&dest, &expected_state, &e));
                    }
                    if matches!(e, crag_core::CheckedWriteError::ExternalChange { .. }) {
                        if let Some(bid) = self.workspace.vfs.id_for_path(&dest) {
                            self.workspace.vfs.queue_conflict_from_disk(bid);
                        }
                        self.runtime.status_msg = format!(
                            "Merge save blocked — {} ({}); review resolution before retrying",
                            dest.display(),
                            e
                        );
                    } else {
                        self.runtime.status_msg = format!("Merge save failed: {e}");
                    }
                    false
                }
            }
        } else if let Some(ref git) = self.vcs.git {
            let abs = git.workdir().join(rel_path.replace('\\', "/"));
            match git.mark_conflict_resolved_bytes_checked(
                &rel_path,
                &encoded_bytes,
                Some(&expected_state),
            ) {
                Ok(()) => {
                    if let Some(m) = self.diff_merge.merge_tabs.get_mut(&mid) {
                        m.destination_warning = None;
                        m.mark_saved();
                    }
                    self.reload_open_buffer_after_merge_write(&abs);
                    self.close_merge_tab_without_prompt(mid);
                    self.refresh_git_state();
                    self.runtime.status_msg = format!("Resolved conflict: {rel_path}");
                    true
                }
                Err(e) => {
                    if let Some(bid) = self.workspace.vfs.id_for_path(&abs) {
                        self.workspace.vfs.queue_conflict_from_disk(bid);
                    }
                    let observed = crag_core::DiskSnapshot::capture_expected_state_from_path(&abs);
                    if let Some(m) = self.diff_merge.merge_tabs.get_mut(&mid) {
                        m.destination_warning = Some(build_repo_merge_write_warning(
                            &abs,
                            &expected_state,
                            observed,
                            &e.to_string(),
                        ));
                    }
                    self.runtime.status_msg =
                        format!("Resolve failed: {e} (resolution kept for review)");
                    false
                }
            }
        } else {
            self.runtime.status_msg =
                "No Git repository or output file target for merge tab".into();
            false
        }
    }
}
