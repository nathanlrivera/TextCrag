//! `crag-core` — Rope VFS, multi-caret editing, undo/redo, `.editorconfig`,
//! navigation history, clipboard history, keymaps, and persistent preferences.

mod buffer;
mod caret;
mod clipboard;
mod config;
pub mod edit_ops;
mod editorconfig;
mod history;
mod keymap;
mod path_utils;
mod session;
mod undo;
mod unicode_layout;
mod vfs;
mod word;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) fn apply_no_window(_cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        _cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

pub use ropey;

pub use buffer::{
    atomic_write_checked, atomic_write_checked_state, execute_tail_poll, has_utf16_bom_bytes,
    is_disk_conflict_error, is_likely_binary, is_pending_tail_bytes_error, normalize_to_lf,
    validate_disk_snapshot, BufferId, CheckedWriteError, DiskSnapshot, EncodingLossReport,
    ExpectedDiskState, FileEncoding, Hash128, IndentStyle, LineEnding, RotatedTailLoad,
    TailDiskIssue, TailPollOutcome, TailPollRequest, TextBuffer, UnrepresentableChar,
    LARGE_FILE_THRESHOLD_BYTES,
};
pub use caret::{Caret, CaretSet};
pub use clipboard::ClipboardPayload;
pub use config::{
    config_dir_path, is_portable_mode, local_data_dir_path, portable_data_dir, AppConfig,
    ConfigError, KeymapPreset, ResolvedTheme, SystemColorScheme, ThemeKind, TrimWhitespaceMode,
};
pub use editorconfig::EditorConfigProps;
pub use history::{NavHistory, NavLocation};
pub use keymap::{
    all_actions, ActionId, ActionMeta, KeyChord, KeyCode, KeyContext, KeymapRegistry, Modifiers,
};
pub use path_utils::{
    canonicalize_loose, format_copy_absolute_path, format_copy_file_name,
    format_copy_path_with_line, format_copy_relative_path, is_path_inside_git_workdir,
    paths_resolve_to_same_file,
};
pub use session::{
    SessionBuffer, SessionDiskBaseline, SessionSplitNode, SessionState, SessionTab,
    SessionTabGroup, SESSION_SCHEMA_VERSION,
};
pub use undo::{ByteEdit, TextEdit, UndoGroupKind};
pub use unicode_layout::{
    byte_offset_to_visual_col, char_col_to_visual_col, for_each_grapheme_cell,
    prev_grapheme_char_idx, tab_advance, visual_col_to_char_col, visual_line_width,
    wrap_line_segments, WrappedSegment,
};
pub use vfs::{BufferConflict, SaveBatchResult, SavedEvent, WorkspaceVfs};
pub use word::word_range_at;
