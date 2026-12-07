mod follow_tail_vfs;
mod open_rename_mru;
mod save_and_autosave;
mod watch_and_conflicts;

use super::*;
use crate::undo::{TextEdit, UndoGroupKind};

pub(super) fn make_dirty(buf: &mut TextBuffer, inserted: &str) {
    let end = buf.len_chars();
    buf.apply_transaction(
        vec![TextEdit {
            start: end,
            removed: String::new(),
            inserted: inserted.to_string(),
        }],
        CaretSet::single(end),
        CaretSet::single(end + inserted.chars().count()),
        UndoGroupKind::Atomic,
    );
}
