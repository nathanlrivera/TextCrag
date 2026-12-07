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

    pub(crate) fn normalize_amend_state(&mut self) {
        if self.amend && (self.head_commit.is_none() || self.is_whole_index_commit_mode()) {
            self.amend = false;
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
            if let Some((_, head_msg)) = &self.head_commit {
                self.amend = true;
                self.pre_amend_draft = Some(self.message.clone());
                if self.message.trim().is_empty() {
                    self.message = head_msg.clone();
                }
            }
        } else {
            self.amend = false;
            if let Some(prev) = self.pre_amend_draft.take() {
                let matches_head = self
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
        let whole_index = self.is_whole_index_commit_mode();
        !self.has_unresolved_conflicts
            && !self.message.trim().is_empty()
            && ((self.amend && self.head_commit.is_some() && !whole_index)
                || whole_index
                || self.has_any_selected_file())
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
