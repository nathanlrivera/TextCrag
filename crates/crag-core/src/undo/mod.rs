//! Transactional undo/redo stack preserved seamlessly across auto-saves and explicit saves.

use crate::caret::CaretSet;
use ropey::Rope;
use std::collections::{BTreeSet, VecDeque};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoGroupKind {
    Typing,
    Backspace,
    Delete,
    Atomic,
}

/// UTF-8 byte & `(row, byte_col)` edit descriptor matching Tree-sitter's `InputEdit` coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteEdit {
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start_row: usize,
    pub start_col_byte: usize,
    pub old_end_row: usize,
    pub old_end_col_byte: usize,
    pub new_end_row: usize,
    pub new_end_col_byte: usize,
}

fn apply_span_with_byte_edit(
    rope: &mut Rope,
    start_char: usize,
    remove_chars: usize,
    inserted: &str,
) -> ByteEdit {
    let start_c = start_char.min(rope.len_chars());
    let end_c = start_c.saturating_add(remove_chars).min(rope.len_chars());
    let start_byte = rope.char_to_byte(start_c);
    let old_end_byte = rope.char_to_byte(end_c);
    let start_row = rope.char_to_line(start_c);
    let start_col_byte = start_byte - rope.line_to_byte(start_row);
    let old_end_row = rope.char_to_line(end_c);
    let old_end_col_byte = old_end_byte - rope.line_to_byte(old_end_row);

    if start_c < end_c {
        rope.remove(start_c..end_c);
    }
    if !inserted.is_empty() {
        rope.insert(start_c.min(rope.len_chars()), inserted);
    }

    let new_end_byte = (start_byte + inserted.len()).min(rope.len_bytes());
    let new_end_row = rope.byte_to_line(new_end_byte);
    let new_end_col_byte = new_end_byte - rope.line_to_byte(new_end_row);
    ByteEdit {
        start_byte,
        old_end_byte,
        new_end_byte,
        start_row,
        start_col_byte,
        old_end_row,
        old_end_col_byte,
        new_end_row,
        new_end_col_byte,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    /// Start char index when the edit is applied.
    pub start: usize,
    /// Text removed starting at `start`.
    pub removed: String,
    /// Text inserted at `start`.
    pub inserted: String,
}

impl TextEdit {
    pub fn apply_with_byte_edit(&self, rope: &mut Rope) -> ByteEdit {
        let remove_len = self.removed.chars().count();
        apply_span_with_byte_edit(rope, self.start, remove_len, &self.inserted)
    }

    pub fn revert_with_byte_edit(&self, rope: &mut Rope) -> ByteEdit {
        let insert_len = self.inserted.chars().count();
        apply_span_with_byte_edit(rope, self.start, insert_len, &self.removed)
    }

    pub fn apply(&self, rope: &mut Rope) {
        let _ = self.apply_with_byte_edit(rope);
    }

    pub fn revert(&self, rope: &mut Rope) {
        let _ = self.revert_with_byte_edit(rope);
    }
}

/// Reversible line-block movement descriptor used to keep bookmarks attached to moved lines
/// across Move Line, Undo, and Redo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineMoveBookmarkOp {
    /// Original 0-based start line of the moved block before moving.
    pub(crate) start_line: usize,
    /// Original 0-based inclusive end line of the moved block before moving.
    pub(crate) end_line: usize,
    /// `true` when moving the block up by 1 line, `false` when moving down by 1 line.
    pub(crate) moved_up: bool,
}

impl LineMoveBookmarkOp {
    pub(crate) fn apply(self, bookmarks: &mut BTreeSet<usize>) {
        if bookmarks.is_empty() {
            return;
        }
        let old = std::mem::take(bookmarks);
        for b in old {
            let mapped = if self.moved_up {
                if b + 1 == self.start_line {
                    self.end_line
                } else if b >= self.start_line && b <= self.end_line {
                    b.saturating_sub(1)
                } else {
                    b
                }
            } else if b == self.end_line + 1 {
                self.start_line
            } else if b >= self.start_line && b <= self.end_line {
                b + 1
            } else {
                b
            };
            bookmarks.insert(mapped);
        }
    }

    pub(crate) fn inverse(self) -> Self {
        if self.moved_up {
            Self {
                start_line: self.start_line.saturating_sub(1),
                end_line: self.end_line.saturating_sub(1),
                moved_up: false,
            }
        } else {
            Self {
                start_line: self.start_line + 1,
                end_line: self.end_line + 1,
                moved_up: true,
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct UndoTransaction {
    /// Edits stored in application order.
    pub(crate) edits: Vec<TextEdit>,
    pub(crate) before_carets: CaretSet,
    pub(crate) after_carets: CaretSet,
    pub(crate) timestamp: Instant,
    pub(crate) group_kind: UndoGroupKind,
    /// Buffer version immediately before this transaction.
    pub(crate) before_version: u64,
    /// Buffer version immediately after this transaction.
    pub(crate) after_version: u64,
    /// Optional line-move permutation so bookmarks follow moved lines through Undo/Redo.
    pub(crate) bookmark_line_move: Option<LineMoveBookmarkOp>,
    /// Optional `(before_bookmarks, after_bookmarks)` snapshot so Undo/Redo restores bookmarks
    /// dropped by line deletions or replacements while preserving later manual bookmark toggles.
    pub(crate) bookmark_snapshot: Option<Box<(BTreeSet<usize>, BTreeSet<usize>)>>,
}

/// Result returned by [`UndoStack::undo_step`] / [`UndoStack::redo_step`].
pub(crate) struct UndoStepEffects {
    pub(crate) carets: CaretSet,
    pub(crate) version: u64,
    pub(crate) byte_edits: Vec<ByteEdit>,
    pub(crate) line_move: Option<LineMoveBookmarkOp>,
    pub(crate) bookmark_snapshot: Option<(BTreeSet<usize>, BTreeSet<usize>)>,
}

const MAX_UNDO_BYTES: usize = 64 * 1024 * 1024;

fn tx_bytes(tx: &UndoTransaction) -> usize {
    tx.edits
        .iter()
        .map(|e| e.inserted.len() + e.removed.len())
        .sum()
}

#[derive(Debug)]
pub(crate) struct UndoStack {
    undo: VecDeque<UndoTransaction>,
    redo: Vec<UndoTransaction>,
    max_entries: usize,
    undo_bytes: usize,
    coalesce_blocked: bool,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new(2000)
    }
}

impl UndoStack {
    pub(crate) fn new(max_entries: usize) -> Self {
        Self {
            undo: VecDeque::new(),
            redo: Vec::new(),
            max_entries: max_entries.max(32),
            undo_bytes: 0,
            coalesce_blocked: false,
        }
    }

    /// Prevents the next pushed transaction from coalescing into the previous one
    /// (e.g. across a save boundary so the saved version remains reachable via undo/redo).
    pub(crate) fn break_coalesce(&mut self) {
        self.coalesce_blocked = true;
    }

    pub(crate) fn push(&mut self, tx: UndoTransaction) {
        if tx.edits.is_empty() {
            return;
        }
        self.redo.clear();
        let blocked = std::mem::take(&mut self.coalesce_blocked);

        // Coalesce rapid single-character typing / backspace bursts within 400ms
        let coalesce_window = Duration::from_millis(400);
        if !blocked {
            if let Some(last) = self.undo.back_mut() {
                if last.group_kind == tx.group_kind
                    && matches!(
                        tx.group_kind,
                        UndoGroupKind::Typing | UndoGroupKind::Backspace | UndoGroupKind::Delete
                    )
                    && last.after_carets == tx.before_carets
                    && tx.timestamp.saturating_duration_since(last.timestamp) <= coalesce_window
                    && tx.edits.len() == 1
                    && last.edits.len() < 128
                    && !last.edits[0].inserted.contains('\n')
                    && !last.edits[0].removed.contains('\n')
                    && !tx.edits[0].inserted.contains('\n')
                    && !tx.edits[0].removed.contains('\n')
                {
                    let added_bytes = tx_bytes(&tx);
                    last.edits.extend(tx.edits);
                    last.after_carets = tx.after_carets;
                    last.timestamp = tx.timestamp;
                    last.after_version = tx.after_version;
                    self.undo_bytes += added_bytes;
                    match (&mut last.bookmark_snapshot, tx.bookmark_snapshot) {
                        (Some(last_snap), Some(tx_snap)) => {
                            last_snap.1 = tx_snap.1;
                        }
                        (Some(last_snap), None) => {
                            last_snap.1.clear();
                        }
                        (None, Some(tx_snap)) => {
                            last.bookmark_snapshot = Some(Box::new((BTreeSet::new(), tx_snap.1)));
                        }
                        (None, None) => {}
                    }
                    while self.undo.len() > 1 && self.undo_bytes > MAX_UNDO_BYTES {
                        if let Some(evicted) = self.undo.pop_front() {
                            self.undo_bytes = self.undo_bytes.saturating_sub(tx_bytes(&evicted));
                        }
                    }
                    return;
                }
            }
        }

        self.undo_bytes += tx_bytes(&tx);
        self.undo.push_back(tx);
        while self.undo.len() > self.max_entries
            || (self.undo.len() > 1 && self.undo_bytes > MAX_UNDO_BYTES)
        {
            if let Some(evicted) = self.undo.pop_front() {
                self.undo_bytes = self.undo_bytes.saturating_sub(tx_bytes(&evicted));
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Updates the `before_carets` recorded on the most recently pushed undo transaction.
    pub(crate) fn set_last_before_carets(&mut self, before_carets: CaretSet) {
        if let Some(last) = self.undo.back_mut() {
            last.before_carets = before_carets;
        }
    }

    /// Updates the `after_carets` recorded on the most recently pushed undo transaction.
    pub(crate) fn set_last_after_carets(&mut self, after_carets: CaretSet) {
        if let Some(last) = self.undo.back_mut() {
            last.after_carets = after_carets;
        }
    }

    /// Attaches a reversible bookmark line-move permutation to the most recently pushed transaction.
    pub(crate) fn set_last_bookmark_line_move(&mut self, op: LineMoveBookmarkOp) {
        if let Some(last) = self.undo.back_mut() {
            last.bookmark_line_move = Some(op);
        }
    }

    /// Updates the post-transaction bookmark snapshot on the most recently pushed transaction.
    pub(crate) fn set_last_after_bookmarks(&mut self, after: BTreeSet<usize>) {
        if let Some(last) = self.undo.back_mut() {
            if let Some(ref mut snap) = last.bookmark_snapshot {
                snap.1 = after;
            } else if !after.is_empty() {
                last.bookmark_snapshot = Some(Box::new((BTreeSet::new(), after)));
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn undo(&mut self, rope: &mut Rope) -> Option<(CaretSet, u64)> {
        self.undo_step(rope).map(|s| (s.carets, s.version))
    }

    pub(crate) fn undo_step(&mut self, rope: &mut Rope) -> Option<UndoStepEffects> {
        let tx = self.undo.pop_back()?;
        self.undo_bytes = self.undo_bytes.saturating_sub(tx_bytes(&tx));
        self.coalesce_blocked = true;
        let mut byte_edits = Vec::with_capacity(tx.edits.len());
        for edit in tx.edits.iter().rev() {
            byte_edits.push(edit.revert_with_byte_edit(rope));
        }
        let carets = tx.before_carets.clone();
        let version = tx.before_version;
        let line_move = tx.bookmark_line_move;
        let bookmark_snapshot = tx.bookmark_snapshot.as_deref().cloned();
        self.redo.push(tx);
        Some(UndoStepEffects {
            carets,
            version,
            byte_edits,
            line_move,
            bookmark_snapshot,
        })
    }

    #[cfg(test)]
    pub(crate) fn redo(&mut self, rope: &mut Rope) -> Option<(CaretSet, u64)> {
        self.redo_step(rope).map(|s| (s.carets, s.version))
    }

    pub(crate) fn redo_step(&mut self, rope: &mut Rope) -> Option<UndoStepEffects> {
        let tx = self.redo.pop()?;
        self.coalesce_blocked = true;
        let mut byte_edits = Vec::with_capacity(tx.edits.len());
        for edit in &tx.edits {
            byte_edits.push(edit.apply_with_byte_edit(rope));
        }
        let carets = tx.after_carets.clone();
        let version = tx.after_version;
        let line_move = tx.bookmark_line_move;
        let bookmark_snapshot = tx.bookmark_snapshot.as_deref().cloned();
        self.undo_bytes += tx_bytes(&tx);
        self.undo.push_back(tx);
        while self.undo.len() > self.max_entries
            || (self.undo.len() > 1 && self.undo_bytes > MAX_UNDO_BYTES)
        {
            if let Some(evicted) = self.undo.pop_front() {
                self.undo_bytes = self.undo_bytes.saturating_sub(tx_bytes(&evicted));
            }
        }
        Some(UndoStepEffects {
            carets,
            version,
            byte_edits,
            line_move,
            bookmark_snapshot,
        })
    }

    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.undo_bytes = 0;
        self.coalesce_blocked = false;
    }
}
