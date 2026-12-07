//! Pure grouped-row virtualization index and selection helpers for the `Find` panel.

use crag_search::FileSearchMatch;
use std::collections::HashSet;
use std::ops::Range;

/// Single virtualized display row inside the grouped `Find` results list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FindDisplayRow {
    /// File group header referencing the first match index for that file run.
    FileHeader { match_idx: usize },
    /// Individual match row referencing its index inside `FindResultsState::matches`.
    MatchRow { match_idx: usize },
}

/// Cached flat row index mapping grouped file headers and matches for O(visible) rendering.
#[derive(Debug, Default)]
pub(crate) struct FindRowIndex {
    display_rows: Vec<FindDisplayRow>,
    match_to_display_row: Vec<usize>,
}

impl FindRowIndex {
    /// Ensures the flat grouped row index matches `matches`, avoiding allocations when unchanged.
    pub(crate) fn sync_matches(&mut self, matches: &[FileSearchMatch]) {
        if self.is_in_sync(matches) {
            return;
        }
        self.rebuild(matches);
    }

    fn is_in_sync(&self, matches: &[FileSearchMatch]) -> bool {
        if self.match_to_display_row.len() != matches.len() {
            return false;
        }
        let mut expected_rows = 0usize;
        for (idx, m) in matches.iter().enumerate() {
            let starts_group = idx == 0 || matches[idx - 1].rel_path != m.rel_path;
            if starts_group {
                if self.display_rows.get(expected_rows)
                    != Some(&FindDisplayRow::FileHeader { match_idx: idx })
                {
                    return false;
                }
                expected_rows += 1;
            }
            if self.match_to_display_row[idx] != expected_rows
                || self.display_rows.get(expected_rows)
                    != Some(&FindDisplayRow::MatchRow { match_idx: idx })
            {
                return false;
            }
            expected_rows += 1;
        }
        expected_rows == self.display_rows.len()
    }

    fn rebuild(&mut self, matches: &[FileSearchMatch]) {
        self.display_rows.clear();
        self.match_to_display_row.clear();
        self.match_to_display_row.reserve(matches.len());

        let mut last_rel: Option<&str> = None;
        for (idx, m) in matches.iter().enumerate() {
            if last_rel != Some(m.rel_path.as_str()) {
                last_rel = Some(m.rel_path.as_str());
                self.display_rows
                    .push(FindDisplayRow::FileHeader { match_idx: idx });
            }
            let row_idx = self.display_rows.len();
            self.match_to_display_row.push(row_idx);
            self.display_rows
                .push(FindDisplayRow::MatchRow { match_idx: idx });
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.display_rows.len()
    }

    pub(crate) fn display_row_for_match(&self, match_idx: usize) -> Option<usize> {
        self.match_to_display_row.get(match_idx).copied()
    }

    /// Returns the slice of display rows clamped safely to `0..self.len()`.
    pub(crate) fn visible_slice(&self, range: Range<usize>) -> &[FindDisplayRow] {
        let len = self.display_rows.len();
        let start = range.start.min(len);
        let end = range.end.min(len).max(start);
        &self.display_rows[start..end]
    }
}

/// Drops out-of-bounds excluded indices and clamps `selected_idx` into `0..matches_len`.
pub(crate) fn clamp_selection_and_exclusions(
    matches_len: usize,
    selected_idx: &mut usize,
    excluded: &mut HashSet<usize>,
) {
    excluded.retain(|&idx| idx < matches_len);
    if matches_len > 0 && *selected_idx >= matches_len {
        *selected_idx = matches_len - 1;
    }
}

/// Toggles exclusion of `idx` when it is within `0..matches_len`.
pub(crate) fn toggle_excluded(matches_len: usize, idx: usize, excluded: &mut HashSet<usize>) {
    if idx < matches_len && !excluded.insert(idx) {
        excluded.remove(&idx);
    }
}

/// Steps `selected_idx` down (`down == true`) or up (`down == false`), returning whether scrolling is requested.
pub(crate) fn step_selection(matches_len: usize, selected_idx: &mut usize, down: bool) -> bool {
    if matches_len == 0 {
        return false;
    }
    if down {
        *selected_idx = (*selected_idx + 1).min(matches_len - 1);
    } else {
        *selected_idx = selected_idx.saturating_sub(1);
    }
    true
}

/// Counts non-excluded matches safely without underflow.
pub(crate) fn active_match_count(matches_len: usize, excluded_len: usize) -> usize {
    matches_len.saturating_sub(excluded_len)
}
