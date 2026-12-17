//! Pure domain model for the `Commit` panel: file sync, tri-state selection,
//! zero-allocation commit readiness, amend draft preservation, and keyboard navigation.

use crag_vcs::{ChangedFileEntry, FileVcsStatus, PartialCommitFile};
use std::collections::HashSet;

/// Tri-state checkbox selection state for files, groups, and "Select All".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TriState {
    Unchecked,
    Indeterminate,
    Checked,
}

/// Pure, UI-independent state and staging logic for the `Commit` panel.
#[derive(Debug, Default)]
pub(crate) struct CommitStagingModel {
    pub(crate) files: Vec<ChangedFileEntry>,
    pub(crate) checked_files: HashSet<String>,
    /// Tracks files already observed by `sync_files` so user-unchecked tracked files stay unchecked across refreshes.
    seen_files: HashSet<String>,
    /// Tracks which files were staged on the previous sync so newly staged files (via Diff/Gutter) auto-check.
    prev_staged_files: HashSet<String>,
    pub(crate) selected_rel: Option<String>,
    pub(crate) message: String,
    pub(crate) amend: bool,
    pub(crate) is_merging: bool,
    pub(crate) is_cherry_picking: bool,
    pub(crate) is_reverting: bool,
    pub(crate) has_unresolved_conflicts: bool,
    /// Full `HEAD` commit OID when known, or `None` on an unborn/detached repository.
    pub(crate) head_oid: Option<String>,
    /// Commit OID pinned when `Amend` was enabled, preserved independently of refreshed `HEAD`
    /// metadata so external `HEAD` replacements cannot silently retarget an in-progress amend.
    pub(crate) amend_target_oid: Option<String>,
    /// `true` when `HEAD` was observed as born but loading its commit metadata failed transiently.
    pub(crate) head_commit_unverified: bool,
    /// `(short_oid, full_message)` of `HEAD`, or `None` on an unborn branch.
    pub(crate) head_commit: Option<(String, String)>,
    /// Saved commit message draft before checking `Amend`, restored if unedited on uncheck.
    pub(crate) pre_amend_draft: Option<String>,
    pub(crate) message_history: Vec<String>,
}

impl CommitStagingModel {
    pub(crate) fn sync_files(&mut self, new_files: Vec<ChangedFileEntry>) {
        let any_staged = new_files.iter().any(|f| f.is_staged);
        for f in &new_files {
            let is_new = self.seen_files.insert(f.rel_path.clone());
            let newly_staged = f.is_staged && !self.prev_staged_files.contains(&f.rel_path);
            if is_new {
                if any_staged {
                    if f.is_staged {
                        self.checked_files.insert(f.rel_path.clone());
                    }
                } else if f.status != FileVcsStatus::Untracked {
                    self.checked_files.insert(f.rel_path.clone());
                }
            } else if newly_staged {
                self.checked_files.insert(f.rel_path.clone());
            }
        }
        let present: HashSet<&str> = new_files.iter().map(|f| f.rel_path.as_str()).collect();
        self.checked_files.retain(|k| present.contains(k.as_str()));
        self.seen_files.retain(|k| present.contains(k.as_str()));
        if self
            .selected_rel
            .as_deref()
            .is_some_and(|sel| !present.contains(sel))
        {
            self.selected_rel = None;
        }
        self.prev_staged_files = new_files
            .iter()
            .filter(|f| f.is_staged)
            .map(|f| f.rel_path.clone())
            .collect();
        self.files = new_files;
    }

    pub(crate) fn whole_index_op_label(&self) -> Option<&'static str> {
        if self.is_merging {
            Some("merge")
        } else if self.is_cherry_picking {
            Some("cherry-pick")
        } else if self.is_reverting {
            Some("revert")
        } else {
            None
        }
    }

    pub(crate) fn is_whole_index_commit_mode(&self) -> bool {
        self.whole_index_op_label().is_some()
    }

    pub(crate) fn oid_identities_match(target: &str, current: &str) -> bool {
        let t = target.trim();
        let c = current.trim();
        if t.is_empty() || c.is_empty() || !t.is_ascii() || !c.is_ascii() {
            return false;
        }
        if t.len() >= 40 && c.len() >= 40 {
            t.eq_ignore_ascii_case(c)
        } else {
            let min_len = t.len().min(c.len());
            min_len >= 7 && t[..min_len].eq_ignore_ascii_case(&c[..min_len])
        }
    }

    /// Returns `true` when `Amend` is active and `HEAD` has moved to a different commit than
    /// the one captured in [`Self::amend_target_oid`] when `Amend` was enabled.
    pub(crate) fn is_amend_target_stale(&self) -> bool {
        if !self.amend {
            return false;
        }
        let Some(ref target) = self.amend_target_oid else {
            return false;
        };
        if let Some(ref cur_full) = self.head_oid {
            return !Self::oid_identities_match(target, cur_full);
        }
        if let Some((ref cur_short, _)) = self.head_commit {
            return !Self::oid_identities_match(target, cur_short);
        }
        false
    }

    /// Latches `amend_target_oid` from the previously cached `HEAD` identity before a refresh
    /// replaces `head_oid`/`head_commit`, and upgrades a short-OID target of the **same** commit
    /// to its full 40-char OID without ever replacing it with a different commit's OID.
    pub(crate) fn latch_amend_target_before_refresh(&mut self, incoming_head_oid: Option<&str>) {
        if !self.amend {
            return;
        }
        if self.amend_target_oid.is_none() {
            self.amend_target_oid = self
                .head_oid
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    self.head_commit
                        .as_ref()
                        .map(|(short, _)| short.clone())
                        .filter(|s| !s.trim().is_empty())
                });
        }
        if let (Some(cur_target), Some(new_full)) =
            (self.amend_target_oid.as_deref(), incoming_head_oid)
        {
            if cur_target.len() < 40
                && new_full.len() >= 40
                && Self::oid_identities_match(cur_target, new_full)
            {
                self.amend_target_oid = Some(new_full.to_string());
            }
        }
    }

    pub(crate) fn normalize_amend_state(&mut self) {
        if self.amend
            && ((!self.head_commit_unverified && self.head_commit.is_none())
                || self.is_whole_index_commit_mode())
        {
            self.amend = false;
            self.amend_target_oid = None;
            self.pre_amend_draft = None;
        }
    }

    pub(crate) fn build_commit_selections(&self) -> Vec<PartialCommitFile> {
        if self.is_whole_index_commit_mode() {
            return Vec::new();
        }
        self.files
            .iter()
            .filter(|f| self.checked_files.contains(&f.rel_path))
            .map(|f| PartialCommitFile {
                rel_path: f.rel_path.clone(),
                selected_hunks: None,
            })
            .collect()
    }

    /// Zero-allocation predicate indicating whether at least one changed file is checked.
    pub(crate) fn has_any_selected_file(&self) -> bool {
        if self.is_whole_index_commit_mode() {
            return false;
        }
        self.files
            .iter()
            .any(|f| self.checked_files.contains(&f.rel_path))
    }

    /// Returns checked files that currently have BOTH staged and unstaged changes in `.git/index`,
    /// so committing preserves their partially staged hunks instead of blindly staging unstaged edits.
    pub(crate) fn partial_index_paths(&self) -> HashSet<String> {
        if self.is_whole_index_commit_mode() {
            return HashSet::new();
        }
        self.files
            .iter()
            .filter(|f| self.checked_files.contains(&f.rel_path) && f.is_staged && f.has_unstaged)
            .map(|f| f.rel_path.clone())
            .collect()
    }

    pub(crate) fn file_tri_state(&self, f: &ChangedFileEntry) -> TriState {
        if self.is_whole_index_commit_mode() || self.checked_files.contains(&f.rel_path) {
            TriState::Checked
        } else {
            TriState::Unchecked
        }
    }

    pub(crate) fn slice_tri_state(&self, entries: &[ChangedFileEntry]) -> TriState {
        self.iter_tri_state(entries.iter())
    }

    /// Computes tri-state for either the tracked (`untracked = false`) or untracked
    /// (`untracked = true`) file group without allocating or cloning file entries.
    pub(crate) fn group_tri_state(&self, untracked: bool) -> TriState {
        self.iter_tri_state(
            self.files
                .iter()
                .filter(|f| (f.status == FileVcsStatus::Untracked) == untracked),
        )
    }

    pub(crate) fn group_count(&self, untracked: bool) -> usize {
        self.files
            .iter()
            .filter(|f| (f.status == FileVcsStatus::Untracked) == untracked)
            .count()
    }

    fn iter_tri_state<'a>(&self, entries: impl Iterator<Item = &'a ChangedFileEntry>) -> TriState {
        let mut any_entry = false;
        let mut any_checked = false;
        let mut all_checked = true;
        for f in entries {
            any_entry = true;
            match self.file_tri_state(f) {
                TriState::Checked => any_checked = true,
                TriState::Indeterminate => {
                    any_checked = true;
                    all_checked = false;
                }
                TriState::Unchecked => all_checked = false,
            }
        }
        if !any_entry {
            TriState::Unchecked
        } else if all_checked {
            TriState::Checked
        } else if any_checked {
            TriState::Indeterminate
        } else {
            TriState::Unchecked
        }
    }

    pub(crate) fn all_tri_state(&self) -> TriState {
        self.slice_tri_state(&self.files)
    }

    #[cfg(test)]
    pub(crate) fn set_entry_checked(&mut self, f: &ChangedFileEntry, check: bool) {
        self.set_rel_checked(&f.rel_path, check);
    }

    pub(crate) fn set_rel_checked(&mut self, rel_path: &str, check: bool) {
        if self.is_whole_index_commit_mode() {
            return;
        }
        if !self.seen_files.contains(rel_path) {
            self.seen_files.insert(rel_path.to_string());
        }
        if check {
            if !self.checked_files.contains(rel_path) {
                self.checked_files.insert(rel_path.to_string());
            }
        } else {
            self.checked_files.remove(rel_path);
        }
    }

    pub(crate) fn set_group_checked(&mut self, untracked: bool, check: bool) {
        if self.is_whole_index_commit_mode() {
            return;
        }
        for f in &self.files {
            if (f.status == FileVcsStatus::Untracked) == untracked {
                if !self.seen_files.contains(&f.rel_path) {
                    self.seen_files.insert(f.rel_path.clone());
                }
                if check {
                    self.checked_files.insert(f.rel_path.clone());
                } else {
                    self.checked_files.remove(&f.rel_path);
                }
            }
        }
    }

    pub(crate) fn set_all_checked(&mut self, check: bool) {
        if self.is_whole_index_commit_mode() {
            return;
        }
        for f in &self.files {
            if !self.seen_files.contains(&f.rel_path) {
                self.seen_files.insert(f.rel_path.clone());
            }
            if check {
                self.checked_files.insert(f.rel_path.clone());
            } else {
                self.checked_files.remove(&f.rel_path);
            }
        }
    }

    pub(crate) fn set_amend(&mut self, enable: bool) {
        if enable == self.amend {
            return;
        }
        if enable {
            if self.head_commit_unverified {
                return;
            }
            if let Some((short_oid, head_msg)) = &self.head_commit {
                let target = self
                    .head_oid
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| short_oid.clone());
                if target.trim().is_empty() {
                    return;
                }
                self.amend = true;
                self.amend_target_oid = Some(target);
                self.pre_amend_draft = Some(self.message.clone());
                if self.message.trim().is_empty() {
                    self.message = head_msg.clone();
                }
            }
        } else {
            let was_stale = self.is_amend_target_stale();
            self.amend = false;
            self.amend_target_oid = None;
            if let Some(prev) = self.pre_amend_draft.take() {
                let matches_head = !was_stale
                    && self
                        .head_commit
                        .as_ref()
                        .is_some_and(|(_, hm)| self.message.trim() == hm.trim());
                if matches_head {
                    self.message = prev;
                }
            }
        }
    }

    pub(crate) fn can_commit(&self) -> bool {
        if self.amend
            && (self.head_commit_unverified
                || self.head_commit.is_none()
                || self.is_amend_target_stale())
        {
            return false;
        }
        let whole_index = self.is_whole_index_commit_mode();
        !self.has_unresolved_conflicts
            && !self.message.trim().is_empty()
            && ((self.amend && !whole_index) || whole_index || self.has_any_selected_file())
    }

    pub(crate) fn push_history(&mut self, msg: &str) {
        let m = msg.trim().to_string();
        if m.is_empty() {
            return;
        }
        self.message_history.retain(|x| x != &m);
        self.message_history.insert(0, m);
        self.message_history.truncate(20);
    }

    /// Returns the index of the currently selected file inside [`Self::files`], without cloning.
    pub(crate) fn selected_index(&self) -> Option<usize> {
        let rel = self.selected_rel.as_deref()?;
        self.files.iter().position(|f| f.rel_path == rel)
    }

    /// Iterates indices into [`Self::files`] in display order (tracked first, then untracked).
    fn ordered_indices(&self) -> impl Iterator<Item = usize> + '_ {
        let tracked = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.status != FileVcsStatus::Untracked)
            .map(|(idx, _)| idx);
        let untracked = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.status == FileVcsStatus::Untracked)
            .map(|(idx, _)| idx);
        tracked.chain(untracked)
    }

    /// Moves selection down one row in display order (tracked then untracked).
    /// Returns `true` when selection was updated.
    pub(crate) fn select_next(&mut self) -> bool {
        if self.files.is_empty() {
            return false;
        }
        let target_idx = {
            let mut iter = self.ordered_indices();
            let Some(first) = iter.next() else {
                return false;
            };
            match self.selected_rel.as_deref() {
                None => first,
                Some(cur) => {
                    if self.files[first].rel_path == cur {
                        iter.next().unwrap_or(first)
                    } else {
                        let mut last = first;
                        let mut found_next = None;
                        let mut saw_cur = false;
                        for idx in iter {
                            if saw_cur {
                                found_next = Some(idx);
                                break;
                            }
                            if self.files[idx].rel_path == cur {
                                saw_cur = true;
                            }
                            last = idx;
                        }
                        if saw_cur {
                            found_next.unwrap_or(last)
                        } else {
                            first
                        }
                    }
                }
            }
        };
        self.selected_rel = Some(self.files[target_idx].rel_path.clone());
        true
    }

    /// Moves selection up one row in display order (tracked then untracked).
    /// Returns `true` when selection was updated.
    pub(crate) fn select_prev(&mut self) -> bool {
        if self.files.is_empty() {
            return false;
        }
        let cur = self.selected_rel.as_deref();
        let mut prev_idx = None;
        let mut last_idx = None;
        let mut target_idx = None;
        for idx in self.ordered_indices() {
            if cur == Some(self.files[idx].rel_path.as_str()) {
                target_idx = Some(prev_idx.unwrap_or(idx));
                break;
            }
            prev_idx = Some(idx);
            last_idx = Some(idx);
        }
        let Some(chosen) = target_idx.or(last_idx) else {
            return false;
        };
        self.selected_rel = Some(self.files[chosen].rel_path.clone());
        true
    }

    /// Toggles the checkbox of the currently selected file when not in a whole-index Git operation.
    pub(crate) fn toggle_selected_checked(&mut self) {
        if self.is_whole_index_commit_mode() {
            return;
        }
        if let Some(idx) = self.selected_index() {
            let check = self.file_tri_state(&self.files[idx]) != TriState::Checked;
            let rel = self.files[idx].rel_path.clone();
            self.set_rel_checked(&rel, check);
        }
    }
}

/// Pure, UI-independent sizing metrics for a toolbar tri-state checkbox label.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CommitCheckboxMetrics {
    pub(super) cb_sz: f32,
    pub(super) height: f32,
    pub(super) pad_x: f32,
    pub(super) label_gap: f32,
    pub(super) font_size: f32,
}

/// Pure, UI-independent sizing metrics for a toolbar icon/label button.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CommitButtonMetrics {
    pub(super) icon_sz: f32,
    pub(super) min_width: f32,
    pub(super) height: f32,
    pub(super) pad_left: f32,
    pub(super) pad_right: f32,
    pub(super) label_gap: f32,
    pub(super) font_size: f32,
}

/// Measured pixel widths of the Commit toolbar text labels at a single density's font size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CommitToolbarLabelWidths {
    pub(super) select_all: f32,
    pub(super) refresh: f32,
    pub(super) diff: f32,
}

/// UI scale/typography inputs needed to compute Commit toolbar density presets without `egui`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CommitToolbarScaleInput {
    pub(super) scale: f32,
    pub(super) icon_sz: f32,
    pub(super) row_h: f32,
    pub(super) font_sm: f32,
}

/// Selected density preset for the Commit toolbar (`Spacious`, `Cozy`, or `IconOnly`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommitToolbarDensityKind {
    Spacious,
    Cozy,
    IconOnly,
}

/// Resolved adaptive density metrics for the Commit pane toolbar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CommitToolbarDensity {
    pub(super) kind: CommitToolbarDensityKind,
    pub(super) show_labels: bool,
    pub(super) margin_x: i8,
    pub(super) margin_y: i8,
    pub(super) item_spacing: f32,
    pub(super) sep_h: f32,
    pub(super) checkbox: CommitCheckboxMetrics,
    pub(super) button: CommitButtonMetrics,
}

impl CommitToolbarDensity {
    pub(super) fn spacious(inp: CommitToolbarScaleInput) -> Self {
        let btn_h = inp.row_h.max((inp.icon_sz + 12.0).round());
        Self {
            kind: CommitToolbarDensityKind::Spacious,
            show_labels: true,
            margin_x: 8,
            margin_y: 6,
            item_spacing: 4.0,
            sep_h: (inp.icon_sz + 2.0).round(),
            checkbox: CommitCheckboxMetrics {
                cb_sz: (14.0 * inp.scale).round(),
                height: (inp.row_h - 2.0).max(22.0),
                pad_x: 4.0,
                label_gap: 6.0,
                font_size: inp.font_sm,
            },
            button: CommitButtonMetrics {
                icon_sz: inp.icon_sz,
                min_width: btn_h,
                height: btn_h,
                pad_left: 7.0,
                pad_right: 7.0,
                label_gap: 6.0,
                font_size: inp.font_sm,
            },
        }
    }

    pub(super) fn cozy(inp: CommitToolbarScaleInput) -> Self {
        let icon_sz = (inp.icon_sz - 2.0).max(12.0).round();
        let height = (24.0 * inp.scale).round().max(22.0);
        let font_size = (inp.font_sm - 1.5).max(10.5);
        Self {
            kind: CommitToolbarDensityKind::Cozy,
            show_labels: true,
            margin_x: 5,
            margin_y: 6,
            item_spacing: 2.0,
            sep_h: (icon_sz + 1.0).round(),
            checkbox: CommitCheckboxMetrics {
                cb_sz: (12.0 * inp.scale).round(),
                height,
                pad_x: 2.0,
                label_gap: 3.0,
                font_size,
            },
            button: CommitButtonMetrics {
                icon_sz,
                min_width: (20.0 * inp.scale).round().max(18.0),
                height,
                pad_left: 2.0,
                pad_right: 2.0,
                label_gap: 2.5,
                font_size,
            },
        }
    }

    pub(super) fn icon_only(inp: CommitToolbarScaleInput) -> Self {
        let icon_sz = (inp.icon_sz - 2.0).max(12.0).round();
        let height = (24.0 * inp.scale).round().max(22.0);
        Self {
            kind: CommitToolbarDensityKind::IconOnly,
            show_labels: false,
            margin_x: 4,
            margin_y: 6,
            item_spacing: 2.0,
            sep_h: (icon_sz + 1.0).round(),
            checkbox: CommitCheckboxMetrics {
                cb_sz: (12.0 * inp.scale).round(),
                height,
                pad_x: 2.0,
                label_gap: 0.0,
                font_size: inp.font_sm,
            },
            button: CommitButtonMetrics {
                icon_sz,
                min_width: (22.0 * inp.scale).round().max(18.0),
                height,
                pad_left: 2.0,
                pad_right: 2.0,
                label_gap: 0.0,
                font_size: inp.font_sm,
            },
        }
    }

    pub(super) fn measure_inner_width(
        &self,
        labels: CommitToolbarLabelWidths,
        has_selection: bool,
    ) -> f32 {
        let cb_w = if self.show_labels {
            (self.checkbox.pad_x
                + self.checkbox.cb_sz
                + self.checkbox.label_gap
                + labels.select_all
                + self.checkbox.pad_x)
                .round()
        } else {
            (self.checkbox.pad_x * 2.0 + self.checkbox.cb_sz).round()
        };
        let btn_w = |text_w: Option<f32>| -> f32 {
            match text_w {
                Some(tw) if self.show_labels => (self.button.pad_left
                    + self.button.icon_sz
                    + self.button.label_gap
                    + tw
                    + self.button.pad_right)
                    .max(self.button.min_width),
                _ => self.button.min_width,
            }
        };
        let refresh_w = btn_w(Some(labels.refresh));
        let sync_w = btn_w(None) * 3.0;
        let mut total = cb_w + 1.0 + refresh_w + 1.0 + sync_w;
        let mut item_count = 7usize;
        if has_selection {
            total += 1.0 + btn_w(Some(labels.diff));
            item_count += 2;
        }
        total + self.item_spacing * (item_count - 1) as f32
    }
}

/// Chooses `Spacious`, `Cozy`, or `IconOnly` based on measured label widths and outer width.
pub(super) fn pick_commit_toolbar_density(
    outer_avail_w: f32,
    has_selection: bool,
    inp: CommitToolbarScaleInput,
    spacious_labels: CommitToolbarLabelWidths,
    cozy_labels: CommitToolbarLabelWidths,
) -> CommitToolbarDensity {
    let spacious = CommitToolbarDensity::spacious(inp);
    if spacious.measure_inner_width(spacious_labels, has_selection)
        <= outer_avail_w - 2.0 * f32::from(spacious.margin_x)
    {
        return spacious;
    }
    let cozy = CommitToolbarDensity::cozy(inp);
    if cozy.measure_inner_width(cozy_labels, has_selection)
        <= outer_avail_w - 2.0 * f32::from(cozy.margin_x)
    {
        return cozy;
    }
    CommitToolbarDensity::icon_only(inp)
}
