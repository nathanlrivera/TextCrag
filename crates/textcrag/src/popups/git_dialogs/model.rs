//! Pure branch filtering and keyboard selection model for [`super::BranchesPopup`].

use crag_syntax::fuzzy_match;
use crag_vcs::BranchInfo;

/// Filtered local and remote branch index partition with flat keyboard navigation.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct BranchTreeModel {
    pub(super) local_indices: Vec<usize>,
    pub(super) remote_indices: Vec<usize>,
}

impl BranchTreeModel {
    /// Filters `branches` against fuzzy `query`, partitioning matches into local and remote buckets.
    pub(super) fn filter(branches: &[BranchInfo], query: &str) -> Self {
        let mut local_indices = Vec::new();
        let mut remote_indices = Vec::new();
        for (idx, b) in branches.iter().enumerate() {
            if fuzzy_match(query, &b.name).is_some() {
                if b.is_remote {
                    remote_indices.push(idx);
                } else {
                    local_indices.push(idx);
                }
            }
        }
        Self {
            local_indices,
            remote_indices,
        }
    }

    pub(super) fn visible_len(&self) -> usize {
        self.local_indices.len() + self.remote_indices.len()
    }

    pub(super) fn clamp_selection(&self, selected: usize) -> usize {
        let len = self.visible_len();
        if len == 0 {
            0
        } else {
            selected.min(len - 1)
        }
    }

    pub(super) fn move_down(&self, selected: usize) -> usize {
        let len = self.visible_len();
        if len == 0 {
            0
        } else {
            (selected + 1).min(len - 1)
        }
    }

    pub(super) fn move_up(selected: usize) -> usize {
        selected.saturating_sub(1)
    }

    /// Maps a flat visible row index (local rows followed by remote rows) back to the source slice index.
    pub(super) fn branch_index_at(&self, flat_idx: usize) -> Option<usize> {
        if flat_idx < self.local_indices.len() {
            self.local_indices.get(flat_idx).copied()
        } else {
            self.remote_indices
                .get(flat_idx - self.local_indices.len())
                .copied()
        }
    }

    /// Resolves the branch name to check out on Enter, returning `None` if HEAD or out of bounds.
    pub(super) fn resolve_enter_checkout(
        &self,
        branches: &[BranchInfo],
        flat_idx: usize,
    ) -> Option<String> {
        let branch = self
            .branch_index_at(flat_idx)
            .and_then(|i| branches.get(i))?;
        if branch.is_head {
            None
        } else {
            Some(branch.name.clone())
        }
    }
}
