//! Buffer bookmarks and line-index shifting across edits, line moves, undo, and redo.

use super::TextBuffer;
use crate::undo::{ByteEdit, LineMoveBookmarkOp};
use std::collections::{BTreeSet, HashSet};
use std::ops::Bound;

fn shift_line_index_for_byte_edit(line: usize, edit: &ByteEdit) -> Option<usize> {
    if line < edit.start_row {
        Some(line)
    } else if line == edit.start_row {
        if edit.start_col_byte == 0
            && edit.old_end_row == edit.start_row
            && edit.old_end_col_byte == 0
            && edit.new_end_row > edit.start_row
        {
            Some(line.saturating_add(edit.new_end_row - edit.start_row))
        } else {
            Some(line)
        }
    } else if line < edit.old_end_row {
        None
    } else if line == edit.old_end_row {
        if edit.old_end_col_byte == 0 {
            Some(edit.new_end_row)
        } else {
            None
        }
    } else {
        Some(
            line.saturating_add(edit.new_end_row)
                .saturating_sub(edit.old_end_row),
        )
    }
}

impl TextBuffer {
    /// Toggles a bookmark on 0-based `line`. Returns `true` if added, `false` if removed or out of bounds.
    pub fn toggle_bookmark(&mut self, line: usize) -> bool {
        if line >= self.len_lines() {
            return false;
        }
        if self.bookmarks.remove(&line) {
            false
        } else {
            self.bookmarks.insert(line);
            true
        }
    }

    /// Returns the next bookmarked line strictly after `current_line`, wrapping around to the first bookmark.
    pub fn next_bookmark(&self, current_line: usize) -> Option<usize> {
        self.bookmarks
            .range((Bound::Excluded(current_line), Bound::Unbounded))
            .next()
            .or_else(|| self.bookmarks.iter().next())
            .copied()
    }

    /// Returns the previous bookmarked line strictly before `current_line`, wrapping around to the last bookmark.
    pub fn prev_bookmark(&self, current_line: usize) -> Option<usize> {
        self.bookmarks
            .range(..current_line)
            .next_back()
            .or_else(|| self.bookmarks.iter().next_back())
            .copied()
    }

    /// Clears all bookmarks in this buffer, returning the number removed.
    pub fn clear_bookmarks(&mut self) -> usize {
        let count = self.bookmarks.len();
        self.bookmarks.clear();
        count
    }

    pub(super) fn shift_bookmark_set_for_byte_edit(
        bookmarks: &mut BTreeSet<usize>,
        edit: &ByteEdit,
        max_line: usize,
    ) {
        if bookmarks.is_empty() || edit.old_end_row == edit.new_end_row {
            return;
        }
        let old = std::mem::take(bookmarks);
        for b in old {
            if let Some(new_line) = shift_line_index_for_byte_edit(b, edit) {
                if new_line < max_line {
                    bookmarks.insert(new_line);
                }
            }
        }
    }

    pub(super) fn shift_bookmarks_for_byte_edits(&mut self, edits: &[ByteEdit]) {
        if self.bookmarks.is_empty() || edits.is_empty() {
            return;
        }
        let max_line = self.len_lines();
        let row_edits: Vec<&ByteEdit> = edits
            .iter()
            .filter(|e| e.old_end_row != e.new_end_row)
            .collect();
        if row_edits.is_empty() {
            return;
        }
        if row_edits.len() == 1 {
            Self::shift_bookmark_set_for_byte_edit(&mut self.bookmarks, row_edits[0], max_line);
            return;
        }
        if let Some(plan) = BatchLineShiftPlan::try_build(&row_edits) {
            let old = std::mem::take(&mut self.bookmarks);
            for line in old {
                if let Some(new_line) = plan.shift_line(line) {
                    if new_line < max_line {
                        self.bookmarks.insert(new_line);
                    }
                }
            }
            return;
        }
        for edit in row_edits {
            Self::shift_bookmark_set_for_byte_edit(&mut self.bookmarks, edit, max_line);
        }
    }

    pub(super) fn mark_modified_lines_after_edits(
        &mut self,
        edits: &[ByteEdit],
        marked_ranges: &[(usize, usize)],
    ) {
        let max_line = self.len_lines();
        if edits.len() == 1 {
            let (s, e) = marked_ranges[0];
            for l in s..=e.min(max_line.saturating_sub(1)) {
                self.modified_lines.insert(l);
            }
            return;
        }
        let strictly_descending = edits
            .windows(2)
            .all(|w| w[1].old_end_row < w[0].start_row && w[1].new_end_row < w[0].start_row);
        if strictly_descending {
            let mut suffix_delta: isize = 0;
            for (be, &(s, e)) in edits.iter().zip(marked_ranges.iter()).rev() {
                let rs = (s as isize + suffix_delta).max(0) as usize;
                let re = (e as isize + suffix_delta).max(0) as usize;
                for l in rs..=re.min(max_line.saturating_sub(1)) {
                    self.modified_lines.insert(l);
                }
                suffix_delta += be.new_end_row as isize - be.old_end_row as isize;
            }
            return;
        }
        for (idx, &(s, e)) in marked_ranges.iter().enumerate() {
            for l in s..=e {
                let mut cur = Some(l);
                for later in &edits[idx + 1..] {
                    let Some(line) = cur else { break };
                    cur = shift_line_index_for_byte_edit(line, later);
                }
                if let Some(final_l) = cur {
                    if final_l < max_line {
                        self.modified_lines.insert(final_l);
                    }
                }
            }
        }
    }

    pub(super) fn shift_modified_lines_for_byte_edits(&mut self, edits: &[ByteEdit]) {
        if self.modified_lines.is_empty() || edits.is_empty() {
            return;
        }
        let max_line = self.len_lines();
        let row_edits: Vec<&ByteEdit> = edits
            .iter()
            .filter(|e| e.old_end_row != e.new_end_row)
            .collect();
        if row_edits.is_empty() {
            return;
        }
        if row_edits.len() == 1 {
            let edit = row_edits[0];
            let old: HashSet<usize> = std::mem::take(&mut self.modified_lines);
            self.modified_lines.reserve(old.len());
            for line in old {
                if let Some(new_line) = shift_line_index_for_byte_edit(line, edit) {
                    if new_line < max_line {
                        self.modified_lines.insert(new_line);
                    }
                }
            }
            return;
        }
        if let Some(plan) = BatchLineShiftPlan::try_build(&row_edits) {
            let old: HashSet<usize> = std::mem::take(&mut self.modified_lines);
            self.modified_lines.reserve(old.len());
            for line in old {
                if let Some(new_line) = plan.shift_line(line) {
                    if new_line < max_line {
                        self.modified_lines.insert(new_line);
                    }
                }
            }
            return;
        }
        for edit in row_edits {
            let old: HashSet<usize> = std::mem::take(&mut self.modified_lines);
            self.modified_lines.reserve(old.len());
            for line in old {
                if let Some(new_line) = shift_line_index_for_byte_edit(line, edit) {
                    if new_line < max_line {
                        self.modified_lines.insert(new_line);
                    }
                }
            }
        }
    }

    pub(super) fn restore_bookmarks_for_step(
        &mut self,
        from_snap: &BTreeSet<usize>,
        to_snap: &BTreeSet<usize>,
        byte_edits: &[ByteEdit],
        line_move: Option<LineMoveBookmarkOp>,
    ) {
        if self.bookmarks == *from_snap {
            let max_line = self.len_lines();
            self.bookmarks = to_snap.iter().copied().filter(|&l| l < max_line).collect();
            return;
        }
        let max_line = self.len_lines();
        let mut user_added: BTreeSet<usize> =
            self.bookmarks.difference(from_snap).copied().collect();
        let mut user_removed: BTreeSet<usize> =
            from_snap.difference(&self.bookmarks).copied().collect();
        for be in byte_edits {
            Self::shift_bookmark_set_for_byte_edit(&mut user_added, be, max_line);
            Self::shift_bookmark_set_for_byte_edit(&mut user_removed, be, max_line);
        }
        if let Some(op) = line_move {
            op.apply(&mut user_added);
            op.apply(&mut user_removed);
        }
        let mut merged: BTreeSet<usize> = to_snap
            .difference(&user_removed)
            .copied()
            .filter(|&l| l < max_line)
            .collect();
        merged.extend(user_added.into_iter().filter(|&l| l < max_line));
        self.bookmarks = merged;
    }
}

struct BatchLineShiftEntry {
    orig_start: usize,
    orig_old_end: usize,
    pre_coord_offset: isize,
    post_edit_delta: isize,
    cum_delta_before: isize,
    edit: ByteEdit,
}

struct BatchLineShiftPlan {
    entries: Vec<BatchLineShiftEntry>,
}

impl BatchLineShiftPlan {
    fn try_build(row_edits: &[&ByteEdit]) -> Option<Self> {
        let is_descending = row_edits
            .windows(2)
            .all(|w| w[1].old_end_row < w[0].start_row);
        if is_descending {
            let mut entries = Vec::with_capacity(row_edits.len());
            let mut cum_delta: isize = 0;
            for &edit in row_edits.iter().rev() {
                entries.push(BatchLineShiftEntry {
                    orig_start: edit.start_row,
                    orig_old_end: edit.old_end_row,
                    pre_coord_offset: 0,
                    post_edit_delta: cum_delta,
                    cum_delta_before: cum_delta,
                    edit: *edit,
                });
                cum_delta += edit.new_end_row as isize - edit.old_end_row as isize;
            }
            return Some(Self { entries });
        }

        let mut entries = Vec::with_capacity(row_edits.len());
        let mut cum_delta: isize = 0;
        let mut prev_orig_old_end: Option<usize> = None;
        for &edit in row_edits {
            let orig_start_i = edit.start_row as isize - cum_delta;
            let orig_old_end_i = edit.old_end_row as isize - cum_delta;
            if orig_start_i < 0 || orig_old_end_i < orig_start_i {
                return None;
            }
            let orig_start = orig_start_i as usize;
            let orig_old_end = orig_old_end_i as usize;
            if prev_orig_old_end.is_some_and(|prev| orig_start <= prev) {
                return None;
            }
            entries.push(BatchLineShiftEntry {
                orig_start,
                orig_old_end,
                pre_coord_offset: cum_delta,
                post_edit_delta: 0,
                cum_delta_before: cum_delta,
                edit: *edit,
            });
            prev_orig_old_end = Some(orig_old_end);
            cum_delta += edit.new_end_row as isize - edit.old_end_row as isize;
        }
        Some(Self { entries })
    }

    fn shift_line(&self, line: usize) -> Option<usize> {
        let idx = self.entries.partition_point(|e| e.orig_old_end < line);
        if let Some(entry) = self.entries.get(idx) {
            if line >= entry.orig_start {
                let local_in = (line as isize + entry.pre_coord_offset).max(0) as usize;
                let local_out = shift_line_index_for_byte_edit(local_in, &entry.edit)?;
                return usize::try_from(local_out as isize + entry.post_edit_delta).ok();
            }
            return usize::try_from(line as isize + entry.cum_delta_before).ok();
        }
        let total_delta = self.entries.last().map_or(0, |e| {
            e.cum_delta_before + (e.edit.new_end_row as isize - e.edit.old_end_row as isize)
        });
        usize::try_from(line as isize + total_delta).ok()
    }
}
