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

    pub(super) fn shift_bookmarks_for_byte_edit(&mut self, edit: &ByteEdit) {
        let max_line = self.len_lines();
        Self::shift_bookmark_set_for_byte_edit(&mut self.bookmarks, edit, max_line);
    }

    pub(super) fn shift_modified_lines_for_byte_edit(&mut self, edit: &ByteEdit) {
        if self.modified_lines.is_empty() || edit.old_end_row == edit.new_end_row {
            return;
        }
        let max_line = self.len_lines();
        let old: HashSet<usize> = std::mem::take(&mut self.modified_lines);
        for line in old {
            if let Some(new_line) = shift_line_index_for_byte_edit(line, edit) {
                if new_line < max_line {
                    self.modified_lines.insert(new_line);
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
