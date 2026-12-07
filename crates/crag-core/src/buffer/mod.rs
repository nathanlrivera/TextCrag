//! Rope-backed `TextBuffer` with lossless encodings, line endings, indent rules, and undo history.

mod bookmarks;
mod disk;
mod encoding;
mod streaming;
mod tail;

#[cfg(test)]
mod tests;

pub use disk::{
    atomic_write_checked, atomic_write_checked_state, is_disk_conflict_error,
    is_pending_tail_bytes_error, validate_disk_snapshot, CheckedWriteError, DiskSnapshot,
    ExpectedDiskState,
};
pub(crate) use disk::{atomic_write_file, DiskConflictError, PendingTailBytesError};
#[cfg(test)]
use disk::{set_before_checked_rename_hook, ATOMIC_TMP_SEQ};
#[cfg(test)]
use encoding::format_binary_hex_preview;
pub use encoding::{
    has_utf16_bom_bytes, is_likely_binary, normalize_to_lf, EncodingLossReport, FileEncoding,
    IndentStyle, LineEnding, UnrepresentableChar,
};
#[cfg(test)]
use streaming::stream_bytes_into_rope;
pub use streaming::Hash128;
pub use tail::{
    execute_tail_poll, RotatedTailLoad, TailDiskIssue, TailPollOutcome, TailPollRequest,
};

use crate::caret::CaretSet;
use crate::config::TrimWhitespaceMode;
use crate::editorconfig::EditorConfigProps;
use crate::path_utils::paths_resolve_to_same_file;
use crate::undo::{
    ByteEdit, LineMoveBookmarkOp, TextEdit, UndoGroupKind, UndoStack, UndoTransaction,
};
use ropey::Rope;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use streaming::{stream_file_into_rope, StreamedFileDetails};

pub const LARGE_FILE_THRESHOLD_BYTES: u64 = 2 * 1024 * 1024;
const MAX_PENDING_SYNTAX_EDITS: usize = 256;

#[derive(Debug)]
pub(crate) struct StreamedFileLoad {
    rope: Rope,
    encoding: FileEncoding,
    has_utf16_le_bom: bool,
    has_utf16_be_bom: bool,
    line_ending: LineEnding,
    indent_style: IndentStyle,
    is_binary: bool,
    had_decode_errors: bool,
    disk_len: u64,
    disk_mtime: Option<SystemTime>,
    disk_snapshot: Option<DiskSnapshot>,
}

fn utf16_bom_for_loaded(enc: FileEncoding, has_le_bom: bool, has_be_bom: bool) -> bool {
    match enc {
        FileEncoding::Utf16Le => has_le_bom,
        FileEncoding::Utf16Be => has_be_bom,
        _ => true,
    }
}

fn load_file_into_rope(
    path: &Path,
    file_len: u64,
    configured_charset: Option<FileEncoding>,
) -> io::Result<StreamedFileLoad> {
    load_file_into_rope_inner(path, file_len, configured_charset, false)
}

fn load_file_into_rope_inner(
    path: &Path,
    file_len_hint: u64,
    configured_charset: Option<FileEncoding>,
    force_encoding: bool,
) -> io::Result<StreamedFileLoad> {
    let mut file = File::open(path)?;
    let meta = file.metadata().ok();
    let disk_mtime = meta.as_ref().and_then(|m| m.modified().ok());
    let actual_hint = meta.as_ref().map_or(file_len_hint, fs::Metadata::len);
    let StreamedFileDetails {
        rope,
        encoding,
        has_utf16_le_bom,
        has_utf16_be_bom,
        line_ending,
        indent_style,
        is_binary,
        had_decode_errors,
        bytes_len,
        content_hash,
    } = stream_file_into_rope(&mut file, actual_hint, configured_charset, force_encoding)?;
    let disk_snapshot = if is_binary {
        None
    } else {
        Some(DiskSnapshot {
            len: bytes_len,
            mtime: disk_mtime,
            content_hash,
        })
    };
    Ok(StreamedFileLoad {
        rope,
        encoding,
        has_utf16_le_bom,
        has_utf16_be_bom,
        line_ending,
        indent_style,
        is_binary,
        had_decode_errors,
        disk_len: if is_binary { actual_hint } else { bytes_len },
        disk_mtime,
        disk_snapshot,
    })
}

fn resolve_loaded_encoding(
    loaded: &StreamedFileLoad,
    ec: Option<&EditorConfigProps>,
) -> FileEncoding {
    if loaded.has_utf16_le_bom || loaded.has_utf16_be_bom {
        // Never overwrite a detected UTF-16 BOM encoding with `.editorconfig` `charset`.
        return loaded.encoding;
    }
    ec.and_then(|p| p.charset).unwrap_or(loaded.encoding)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BufferId(pub u64);

pub struct TextBuffer {
    pub id: BufferId,
    pub rope: Rope,
    pub path: Option<PathBuf>,
    pub title: String,
    pub line_ending: LineEnding,
    saved_line_ending: LineEnding,
    pub encoding: FileEncoding,
    pub saved_encoding: FileEncoding,
    pub utf16_bom: bool,
    saved_utf16_bom: bool,
    pub indent_style: IndentStyle,
    pub editorconfig_active: bool,
    pub(crate) editorconfig_props: Option<EditorConfigProps>,
    pub read_only: bool,
    pub is_binary: bool,
    pub had_decode_errors: bool,
    pub language_override: Option<String>,
    pub is_large_file: bool,
    pub follow_tail: bool,
    pub disk_len: u64,
    pub(crate) disk_mtime: Option<SystemTime>,
    pub disk_snapshot: Option<DiskSnapshot>,
    pub expect_disk_missing: bool,
    pub version: u64,
    saved_version: u64,
    text_version: u64,
    saved_text_version: u64,
    next_version: u64,
    pub last_edit_time: Option<Instant>,
    pub(crate) undo_stack: UndoStack,
    modified_lines: HashSet<usize>,
    pub bookmarks: BTreeSet<usize>,
    pending_syntax_edits: Vec<ByteEdit>,
    syntax_edits_base_version: u64,
    syntax_tree_reset: bool,
    tail_incomplete_len: usize,
    tail_incomplete_snapshot: Option<DiskSnapshot>,
    tail_pending_cr: bool,
    tail_verify_epoch: u64,
    tail_verified_epoch: u64,
    tail_disk_issue: Option<TailDiskIssue>,
    tail_disk_issue_reported: bool,
}

impl TextBuffer {
    pub fn from_str(id: BufferId, title: impl Into<String>, text: &str) -> Self {
        let line_ending = LineEnding::detect(text);
        let normalized = normalize_to_lf(text);
        let indent_style = IndentStyle::detect(&normalized);
        let is_large_file = (text.len() as u64) >= LARGE_FILE_THRESHOLD_BYTES;
        Self {
            id,
            rope: Rope::from_str(&normalized),
            path: None,
            title: title.into(),
            line_ending,
            saved_line_ending: line_ending,
            encoding: FileEncoding::Utf8,
            saved_encoding: FileEncoding::Utf8,
            utf16_bom: true,
            saved_utf16_bom: true,
            indent_style,
            editorconfig_active: false,
            editorconfig_props: None,
            read_only: false,
            is_binary: false,
            had_decode_errors: false,
            language_override: None,
            is_large_file,
            follow_tail: false,
            disk_len: 0,
            disk_mtime: None,
            disk_snapshot: None,
            expect_disk_missing: false,
            version: 0,
            saved_version: 0,
            text_version: 0,
            saved_text_version: 0,
            next_version: 1,
            last_edit_time: None,
            undo_stack: UndoStack::new(2000),
            modified_lines: HashSet::new(),
            bookmarks: BTreeSet::new(),
            pending_syntax_edits: Vec::new(),
            syntax_edits_base_version: 0,
            syntax_tree_reset: true,
            tail_incomplete_len: 0,
            tail_incomplete_snapshot: None,
            tail_pending_cr: false,
            tail_verify_epoch: 0,
            tail_verified_epoch: 0,
            tail_disk_issue: None,
            tail_disk_issue_reported: false,
        }
    }

    pub fn from_file(id: BufferId, path: &Path) -> io::Result<Self> {
        let metadata = fs::metadata(path).ok();
        let file_len_hint = metadata.as_ref().map_or(0, fs::Metadata::len);
        let mut read_only = metadata
            .as_ref()
            .is_some_and(|m| m.permissions().readonly());

        let pre_ec = EditorConfigProps::resolve_for_file(path);
        let configured_charset = pre_ec.as_ref().and_then(|p| p.charset);
        let loaded = load_file_into_rope(path, file_len_hint, configured_charset)?;
        let file_len = loaded.disk_len;
        let disk_mtime = loaded.disk_mtime;
        let is_binary = loaded.is_binary;
        if is_binary {
            read_only = true;
        }
        let is_large_file = !is_binary && file_len >= LARGE_FILE_THRESHOLD_BYTES;
        let ec = if is_binary { None } else { pre_ec };
        let editorconfig_active = ec.is_some();
        let indent_style = ec
            .as_ref()
            .and_then(EditorConfigProps::indent_style)
            .unwrap_or(loaded.indent_style);
        let final_le = ec
            .as_ref()
            .and_then(|p| p.end_of_line)
            .unwrap_or(loaded.line_ending);
        let final_enc = if is_binary {
            loaded.encoding
        } else {
            resolve_loaded_encoding(&loaded, ec.as_ref())
        };
        let utf16_bom = if is_binary {
            true
        } else {
            utf16_bom_for_loaded(final_enc, loaded.has_utf16_le_bom, loaded.has_utf16_be_bom)
        };

        let title = path.file_name().map_or_else(
            || path.to_string_lossy().into_owned(),
            |s| s.to_string_lossy().into_owned(),
        );

        Ok(Self {
            id,
            rope: loaded.rope,
            path: Some(path.to_path_buf()),
            title,
            line_ending: final_le,
            saved_line_ending: final_le,
            encoding: final_enc,
            saved_encoding: final_enc,
            utf16_bom,
            saved_utf16_bom: utf16_bom,
            indent_style,
            editorconfig_active,
            editorconfig_props: ec,
            read_only,
            is_binary,
            had_decode_errors: loaded.had_decode_errors,
            language_override: None,
            is_large_file,
            follow_tail: false,
            disk_len: file_len,
            disk_mtime,
            disk_snapshot: loaded.disk_snapshot,
            expect_disk_missing: false,
            version: 0,
            saved_version: 0,
            text_version: 0,
            saved_text_version: 0,
            next_version: 1,
            last_edit_time: None,
            undo_stack: UndoStack::new(2000),
            modified_lines: HashSet::new(),
            bookmarks: BTreeSet::new(),
            pending_syntax_edits: Vec::new(),
            syntax_edits_base_version: 0,
            syntax_tree_reset: true,
            tail_incomplete_len: 0,
            tail_incomplete_snapshot: None,
            tail_pending_cr: false,
            tail_verify_epoch: 0,
            tail_verified_epoch: 0,
            tail_disk_issue: None,
            tail_disk_issue_reported: false,
        })
    }

    /// Creates an empty buffer bound to a not-yet-existing file path without touching disk until saved.
    pub fn new_for_path(id: BufferId, path: &Path) -> Self {
        let ec = EditorConfigProps::resolve_for_file(path);
        let indent_style = ec
            .as_ref()
            .and_then(EditorConfigProps::indent_style)
            .unwrap_or_else(|| IndentStyle::detect(""));
        let line_ending = ec
            .as_ref()
            .and_then(|p| p.end_of_line)
            .unwrap_or_else(|| LineEnding::detect(""));
        let encoding = ec
            .as_ref()
            .and_then(|p| p.charset)
            .unwrap_or(FileEncoding::Utf8);
        let title = path.file_name().map_or_else(
            || path.to_string_lossy().into_owned(),
            |s| s.to_string_lossy().into_owned(),
        );
        Self {
            id,
            rope: Rope::new(),
            path: Some(path.to_path_buf()),
            title,
            line_ending,
            saved_line_ending: line_ending,
            encoding,
            saved_encoding: encoding,
            utf16_bom: true,
            saved_utf16_bom: true,
            indent_style,
            editorconfig_active: ec.is_some(),
            editorconfig_props: ec,
            read_only: false,
            is_binary: false,
            had_decode_errors: false,
            language_override: None,
            is_large_file: false,
            follow_tail: false,
            disk_len: 0,
            disk_mtime: None,
            disk_snapshot: None,
            expect_disk_missing: true,
            version: 0,
            saved_version: 0,
            text_version: 0,
            saved_text_version: 0,
            next_version: 1,
            last_edit_time: None,
            undo_stack: UndoStack::new(2000),
            modified_lines: HashSet::new(),
            bookmarks: BTreeSet::new(),
            pending_syntax_edits: Vec::new(),
            syntax_edits_base_version: 0,
            syntax_tree_reset: true,
            tail_incomplete_len: 0,
            tail_incomplete_snapshot: None,
            tail_pending_cr: false,
            tail_verify_epoch: 0,
            tail_verified_epoch: 0,
            tail_disk_issue: None,
            tail_disk_issue_reported: false,
        }
    }

    fn record_syntax_edits(&mut self, edits: impl IntoIterator<Item = ByteEdit>) {
        if self.syntax_tree_reset {
            return;
        }
        for e in edits {
            if self.pending_syntax_edits.len() >= MAX_PENDING_SYNTAX_EDITS {
                self.pending_syntax_edits.clear();
                self.syntax_tree_reset = true;
                return;
            }
            self.pending_syntax_edits.push(e);
        }
    }

    /// Drains queued incremental [`ByteEdit`]s since the last syntax sync, returning
    /// `(base_version, edits, reset_tree)` and advancing `syntax_edits_base_version` to `self.version`.
    pub fn take_pending_syntax_edits(&mut self) -> (u64, Vec<ByteEdit>, bool) {
        let base_ver = self.syntax_edits_base_version;
        let reset = self.syntax_tree_reset;
        let edits = std::mem::take(&mut self.pending_syntax_edits);
        self.syntax_edits_base_version = self.version;
        self.syntax_tree_reset = false;
        (base_ver, edits, reset)
    }

    #[inline]
    fn alloc_version(&mut self) -> u64 {
        let ver = self.next_version;
        self.next_version = self.next_version.wrapping_add(1);
        if self.next_version == 0 {
            self.next_version = 1;
        }
        ver
    }

    #[inline]
    fn sync_saved_version_if_clean(&mut self) {
        if self.text_version == self.saved_text_version
            && self.line_ending == self.saved_line_ending
            && self.encoding == self.saved_encoding
            && self.utf16_bom == self.saved_utf16_bom
        {
            self.saved_version = self.version;
        }
    }

    #[inline]
    pub fn is_dirty(&self) -> bool {
        self.version != self.saved_version
            || self.text_version != self.saved_text_version
            || self.line_ending != self.saved_line_ending
            || self.encoding != self.saved_encoding
            || self.utf16_bom != self.saved_utf16_bom
    }

    #[inline]
    pub fn len_lines(&self) -> usize {
        self.rope.len_lines().max(1)
    }

    #[inline]
    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// Returns the content of `line_idx` without trailing `\n`, borrowing directly from the rope
    /// when the line fits in a single chunk.
    pub fn line_cow_no_nl(&self, line_idx: usize) -> Cow<'_, str> {
        if line_idx >= self.rope.len_lines() {
            return Cow::Borrowed("");
        }
        let slice = self.rope.line(line_idx);
        if let Some(s) = slice.as_str() {
            Cow::Borrowed(s.strip_suffix('\n').unwrap_or(s))
        } else {
            let mut owned = slice.to_string();
            if owned.ends_with('\n') {
                owned.pop();
            }
            Cow::Owned(owned)
        }
    }

    /// Returns the content of `line_idx` without trailing `\n`.
    pub fn line_text_no_nl(&self, line_idx: usize) -> String {
        self.line_cow_no_nl(line_idx).into_owned()
    }

    /// Returns the char length of `line_idx` excluding trailing `\n`.
    #[inline]
    pub fn line_len_chars_no_nl(&self, line_idx: usize) -> usize {
        if line_idx >= self.rope.len_lines() {
            return 0;
        }
        let line = self.rope.line(line_idx);
        let len = line.len_chars();
        if len > 0 && line.char(len - 1) == '\n' {
            len - 1
        } else {
            len
        }
    }

    /// Converts `(line, col)` (0-based, clamped) to char index.
    #[inline]
    pub fn line_col_to_char(&self, line: usize, col: usize) -> usize {
        let clamped_line = line.min(self.rope.len_lines().saturating_sub(1));
        let line_start = self.rope.line_to_char(clamped_line);
        let line_len = self.line_len_chars_no_nl(clamped_line);
        line_start + col.min(line_len)
    }

    /// Converts char index to `(line, col)` (0-based).
    #[inline]
    pub fn char_to_line_col(&self, char_idx: usize) -> (usize, usize) {
        let c = char_idx.min(self.rope.len_chars());
        let line = self.rope.char_to_line(c);
        let col = c - self.rope.line_to_char(line);
        (line, col)
    }

    /// Applies an atomic batch of `TextEdit`s (already ordered for sequential application),
    /// records them onto the undo stack, increments version, and marks modified lines.
    pub fn apply_transaction(
        &mut self,
        edits: Vec<TextEdit>,
        before_carets: CaretSet,
        after_carets: CaretSet,
        group_kind: UndoGroupKind,
    ) -> bool {
        if self.read_only || edits.is_empty() {
            return false;
        }
        let before_version = self.text_version;
        let before_bookmarks = self.bookmarks.clone();
        let mut byte_edits = Vec::with_capacity(edits.len());
        for edit in &edits {
            let be = edit.apply_with_byte_edit(&mut self.rope);
            self.shift_bookmarks_for_byte_edit(&be);
            self.shift_modified_lines_for_byte_edit(&be);
            let pure_line_prefix_insert = be.start_col_byte == 0
                && be.old_end_row == be.start_row
                && be.old_end_col_byte == 0
                && be.new_end_row > be.start_row
                && be.new_end_col_byte == 0
                && edit.removed.is_empty();
            let mark_end_row = if pure_line_prefix_insert {
                be.new_end_row.saturating_sub(1)
            } else {
                be.new_end_row
            };
            for l in be.start_row..=mark_end_row {
                self.modified_lines.insert(l);
            }
            byte_edits.push(be);
        }
        let bookmark_snapshot = if before_bookmarks.is_empty() && self.bookmarks.is_empty() {
            None
        } else {
            Some(Box::new((before_bookmarks, self.bookmarks.clone())))
        };
        self.record_syntax_edits(byte_edits);
        self.version = self.alloc_version();
        self.text_version = self.version;
        self.last_edit_time = Some(Instant::now());
        self.undo_stack.push(UndoTransaction {
            edits,
            before_carets,
            after_carets,
            timestamp: Instant::now(),
            group_kind,
            before_version,
            after_version: self.text_version,
            bookmark_line_move: None,
            bookmark_snapshot,
        });
        true
    }

    /// Applies an atomic line-move transaction and shifts bookmarks along with the moved block,
    /// recording the inverse permutation on the undo stack for Undo/Redo.
    pub(crate) fn apply_line_move_transaction(
        &mut self,
        edits: Vec<TextEdit>,
        before_carets: CaretSet,
        after_carets: CaretSet,
        move_op: LineMoveBookmarkOp,
    ) -> bool {
        let ok = self.apply_transaction(edits, before_carets, after_carets, UndoGroupKind::Atomic);
        if ok {
            self.undo_stack.set_last_bookmark_line_move(move_op);
            move_op.apply(&mut self.bookmarks);
            self.undo_stack
                .set_last_after_bookmarks(self.bookmarks.clone());
        }
        ok
    }

    pub fn undo(&mut self, carets: &mut CaretSet) -> bool {
        if self.read_only {
            return false;
        }
        if let Some(step) = self.undo_stack.undo_step(&mut self.rope) {
            *carets = step.carets;
            carets.clamp(self.rope.len_chars());
            if let Some((before_bm, after_bm)) = step.bookmark_snapshot {
                self.restore_bookmarks_for_step(
                    &after_bm,
                    &before_bm,
                    &step.byte_edits,
                    step.line_move.map(LineMoveBookmarkOp::inverse),
                );
            } else {
                for be in &step.byte_edits {
                    self.shift_bookmarks_for_byte_edit(be);
                }
                if let Some(op) = step.line_move {
                    op.inverse().apply(&mut self.bookmarks);
                }
            }
            for be in &step.byte_edits {
                self.shift_modified_lines_for_byte_edit(be);
            }
            self.record_syntax_edits(step.byte_edits);
            self.version = step.version;
            self.text_version = step.version;
            self.sync_saved_version_if_clean();
            self.last_edit_time = Some(Instant::now());
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self, carets: &mut CaretSet) -> bool {
        if self.read_only {
            return false;
        }
        if let Some(step) = self.undo_stack.redo_step(&mut self.rope) {
            *carets = step.carets;
            carets.clamp(self.rope.len_chars());
            if let Some((before_bm, after_bm)) = step.bookmark_snapshot {
                self.restore_bookmarks_for_step(
                    &before_bm,
                    &after_bm,
                    &step.byte_edits,
                    step.line_move,
                );
            } else {
                for be in &step.byte_edits {
                    self.shift_bookmarks_for_byte_edit(be);
                }
                if let Some(op) = step.line_move {
                    op.apply(&mut self.bookmarks);
                }
            }
            for be in &step.byte_edits {
                self.shift_modified_lines_for_byte_edit(be);
            }
            self.record_syntax_edits(step.byte_edits);
            self.version = step.version;
            self.text_version = step.version;
            self.sync_saved_version_if_clean();
            self.last_edit_time = Some(Instant::now());
            true
        } else {
            false
        }
    }

    /// Replaces the entire buffer content atomically as a single undoable transaction (used by Format/Revert).
    pub fn replace_all_text(&mut self, new_text: &str, carets: &mut CaretSet) -> bool {
        if self.read_only {
            return false;
        }
        let normalized = normalize_to_lf(new_text);
        let old = self.rope.to_string();
        if old == normalized.as_ref() {
            return false;
        }
        let before = carets.clone();
        let edit = TextEdit {
            start: 0,
            removed: old,
            inserted: normalized.into_owned(),
        };
        let mut after = carets.clone();
        let new_len = edit.inserted.chars().count();
        after.clamp(new_len);
        let ok = self.apply_transaction(vec![edit], before, after.clone(), UndoGroupKind::Atomic);
        if ok {
            *carets = after;
        }
        ok
    }

    pub fn trim_trailing_whitespace(
        &mut self,
        mode: TrimWhitespaceMode,
        carets: &mut CaretSet,
    ) -> bool {
        self.trim_trailing_whitespace_with_options(mode, carets, false)
    }

    fn plan_trim_trailing_whitespace(
        &self,
        mode: TrimWhitespaceMode,
        carets: &CaretSet,
        skip_caret_lines: bool,
    ) -> Option<(Vec<TextEdit>, CaretSet)> {
        if self.read_only || mode == TrimWhitespaceMode::None {
            return None;
        }
        let caret_lines: HashSet<usize> = if skip_caret_lines {
            let max_ch = self.rope.len_chars();
            let mut set = HashSet::new();
            for c in carets.as_slice() {
                set.insert(self.rope.char_to_line(c.head.min(max_ch)));
                set.insert(self.rope.char_to_line(c.anchor.min(max_ch)));
            }
            set
        } else {
            HashSet::new()
        };
        let mut edits = Vec::new();
        // Walk lines in reverse so earlier edits don't shift later char offsets
        let total = self.rope.len_lines();
        for line_idx in (0..total).rev() {
            if skip_caret_lines && caret_lines.contains(&line_idx) {
                continue;
            }
            if mode == TrimWhitespaceMode::ModifiedLines && !self.modified_lines.contains(&line_idx)
            {
                continue;
            }
            let line = self.line_cow_no_nl(line_idx);
            let trimmed = line.trim_end_matches([' ', '\t']);
            if trimmed.len() < line.len() {
                let trimmed_chars = if trimmed.is_ascii() {
                    trimmed.len()
                } else {
                    trimmed.chars().count()
                };
                let start = self.rope.line_to_char(line_idx) + trimmed_chars;
                let removed = line[trimmed.len()..].to_string();
                edits.push(TextEdit {
                    start,
                    removed,
                    inserted: String::new(),
                });
            }
        }
        if edits.is_empty() {
            return None;
        }
        let mut after = carets.clone();
        for e in &edits {
            let rm = e.removed.chars().count();
            for c in after.as_mut_slice() {
                if c.head > e.start {
                    c.head = c.head.saturating_sub(rm.min(c.head - e.start));
                }
                if c.anchor > e.start {
                    c.anchor = c.anchor.saturating_sub(rm.min(c.anchor - e.start));
                }
            }
        }
        after.normalize();
        Some((edits, after))
    }

    /// Trims trailing whitespace, optionally skipping lines that currently hold an active caret
    /// (used during idle / focus-loss auto-saves so typing spaces under the cursor is never stripped).
    pub fn trim_trailing_whitespace_with_options(
        &mut self,
        mode: TrimWhitespaceMode,
        carets: &mut CaretSet,
        skip_caret_lines: bool,
    ) -> bool {
        let Some((edits, after)) =
            self.plan_trim_trailing_whitespace(mode, carets, skip_caret_lines)
        else {
            return false;
        };
        let before = carets.clone();
        let ok = self.apply_transaction(edits, before, after.clone(), UndoGroupKind::Atomic);
        if ok {
            *carets = after;
        }
        ok
    }

    pub fn ensure_final_newline(&mut self, carets: &mut CaretSet) -> bool {
        if self.read_only || self.rope.len_chars() == 0 {
            return false;
        }
        if self.rope.char(self.rope.len_chars() - 1) == '\n' {
            return false;
        }
        let before = carets.clone();
        let edit = TextEdit {
            start: self.rope.len_chars(),
            removed: String::new(),
            inserted: "\n".to_string(),
        };
        self.apply_transaction(vec![edit], before, carets.clone(), UndoGroupKind::Atomic)
    }

    pub fn serialize_bytes(&self) -> Vec<u8> {
        self.encoding
            .encode_rope_with_bom(&self.rope, self.line_ending, self.utf16_bom)
    }

    /// Scans the buffer for characters that cannot be represented losslessly in `encoding`.
    pub fn unrepresentable_chars_for(
        &self,
        encoding: FileEncoding,
        max_samples: usize,
    ) -> EncodingLossReport {
        if encoding.is_unicode() {
            return EncodingLossReport::default();
        }
        encoding.find_unrepresentable_chars_in_chunks(self.rope.chunks(), max_samples)
    }

    pub fn set_disk_snapshot(&mut self, snap: Option<DiskSnapshot>) {
        if let Some(ref s) = snap {
            self.disk_len = s.len;
            self.disk_mtime = s.mtime;
            self.expect_disk_missing = false;
        }
        self.disk_snapshot = snap;
    }

    pub fn save(
        &mut self,
        trim_mode: TrimWhitespaceMode,
        ensure_nl: bool,
        carets: &mut CaretSet,
    ) -> io::Result<PathBuf> {
        self.save_inner(trim_mode, ensure_nl, carets, false, true, None)
    }

    /// Saves during idle / focus-loss auto-save: atomically writes to disk while never trimming
    /// trailing whitespace on lines that currently contain an active caret.
    pub fn save_auto(
        &mut self,
        trim_mode: TrimWhitespaceMode,
        ensure_nl: bool,
        carets: &mut CaretSet,
    ) -> io::Result<PathBuf> {
        self.save_inner(trim_mode, ensure_nl, carets, true, true, None)
    }

    /// Saves validating against an explicit `expected` disk snapshot (e.g., the disk version
    /// presented in a conflict prompt) rather than `self.disk_snapshot`.
    pub fn save_with_expected_snapshot(
        &mut self,
        expected: Option<&DiskSnapshot>,
        trim_mode: TrimWhitespaceMode,
        ensure_nl: bool,
        carets: &mut CaretSet,
        skip_caret_lines: bool,
    ) -> io::Result<PathBuf> {
        self.save_inner(
            trim_mode,
            ensure_nl,
            carets,
            skip_caret_lines,
            expected.is_some(),
            expected,
        )
    }

    fn save_inner(
        &mut self,
        trim_mode: TrimWhitespaceMode,
        ensure_nl: bool,
        carets: &mut CaretSet,
        skip_caret_lines: bool,
        validate_disk: bool,
        expected_override: Option<&DiskSnapshot>,
    ) -> io::Result<PathBuf> {
        if self.is_binary {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Binary buffer is read-only",
            ));
        }
        if self.read_only {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Buffer is read-only",
            ));
        }
        let path = self.path.clone().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Buffer has no file path")
        })?;
        if validate_disk && self.had_decode_errors {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Cannot save: file contained invalid {} byte sequence(s) that were replaced with '\u{FFFD}'; reload with the original encoding or use Save As to a different file",
                    self.encoding.label()
                ),
            ));
        }
        let loss = self.unrepresentable_chars_for(self.encoding, 3);
        if !loss.is_lossless() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Cannot save as {} without data loss: {}",
                    self.encoding.label(),
                    loss.summary()
                ),
            ));
        }

        if validate_disk && expected_override.is_none() && self.tail_incomplete_len > 0 {
            if let Some(ref incomplete_snap) = self.tail_incomplete_snapshot {
                if let Ok(Some(cur)) = DiskSnapshot::capture_from_path(&path) {
                    if incomplete_snap.matches_current(&cur) {
                        return Err(io::Error::new(
                            io::ErrorKind::WouldBlock,
                            PendingTailBytesError {
                                pending_len: self.tail_incomplete_len,
                                encoding: self.encoding,
                            },
                        ));
                    }
                }
            }
        }

        let expected_state = if validate_disk {
            if let Some(snap) = expected_override
                .cloned()
                .or_else(|| self.disk_snapshot.clone())
            {
                Some(ExpectedDiskState::Snapshot(snap))
            } else if self.expect_disk_missing {
                Some(ExpectedDiskState::Missing)
            } else {
                let _ = DiskSnapshot::capture_from_path(&path)?;
                return Err(io::Error::other(DiskConflictError { path }));
            }
        } else {
            None
        };
        if let Err(err) = disk::validate_expected_disk_state(&path, expected_state.as_ref()) {
            return Err(match err {
                CheckedWriteError::ExternalChange { .. } => {
                    io::Error::other(DiskConflictError { path })
                }
                CheckedWriteError::BaselineUnavailable { reason } => io::Error::other(reason),
                CheckedWriteError::Io(e) => e,
            });
        }

        let effective_trim = self
            .editorconfig_props
            .as_ref()
            .and_then(|p| p.trim_trailing_whitespace)
            .map_or(trim_mode, |b| {
                if b {
                    TrimWhitespaceMode::All
                } else {
                    TrimWhitespaceMode::None
                }
            });
        let effective_nl = self
            .editorconfig_props
            .as_ref()
            .and_then(|p| p.insert_final_newline)
            .unwrap_or(ensure_nl);

        // Compute save-time edits and serialize from an O(1) CoW rope clone so a failed checked
        // write never mutates the live buffer, undo history, or caret state.
        let trim_plan =
            self.plan_trim_trailing_whitespace(effective_trim, carets, skip_caret_lines);
        let mut preview_rope = if trim_plan.is_some() || effective_nl {
            Some(self.rope.clone())
        } else {
            None
        };
        let mut needs_final_nl = false;
        if let Some(ref mut rope) = preview_rope {
            if let Some((ref edits, _)) = trim_plan {
                for e in edits {
                    e.apply(rope);
                }
            }
            if effective_nl && rope.len_chars() > 0 && rope.char(rope.len_chars() - 1) != '\n' {
                needs_final_nl = true;
                rope.insert(rope.len_chars(), "\n");
            }
        }
        let bytes = match preview_rope.as_ref() {
            Some(rope) if trim_plan.is_some() || needs_final_nl => self
                .encoding
                .encode_rope_with_bom(rope, self.line_ending, self.utf16_bom),
            _ => self.serialize_bytes(),
        };

        let new_snapshot = match atomic_write_checked_state(&path, expected_state.as_ref(), &bytes)
        {
            Ok(snap) => snap,
            Err(CheckedWriteError::ExternalChange { .. }) => {
                return Err(io::Error::other(DiskConflictError { path }));
            }
            Err(CheckedWriteError::BaselineUnavailable { reason }) => {
                return Err(io::Error::other(reason));
            }
            Err(CheckedWriteError::Io(e)) => return Err(e),
        };

        if let Some((edits, after)) = trim_plan {
            let before = carets.clone();
            if self.apply_transaction(edits, before, after.clone(), UndoGroupKind::Atomic) {
                *carets = after;
            }
        }
        if needs_final_nl {
            self.ensure_final_newline(carets);
        }

        self.disk_mtime = new_snapshot.mtime;
        self.disk_len = new_snapshot.len;
        self.disk_snapshot = Some(new_snapshot);
        self.expect_disk_missing = false;
        if !validate_disk {
            self.had_decode_errors = false;
        }
        self.is_large_file = self.disk_len >= LARGE_FILE_THRESHOLD_BYTES;
        self.reset_tail_state();
        self.saved_version = self.version;
        self.saved_text_version = self.text_version;
        self.saved_line_ending = self.line_ending;
        self.saved_encoding = self.encoding;
        self.saved_utf16_bom = self.utf16_bom;
        self.undo_stack.break_coalesce();
        self.modified_lines.clear();
        Ok(path)
    }

    pub fn save_as(
        &mut self,
        new_path: PathBuf,
        trim_mode: TrimWhitespaceMode,
        ensure_nl: bool,
        carets: &mut CaretSet,
    ) -> io::Result<PathBuf> {
        self.save_as_inner(new_path, trim_mode, ensure_nl, carets, true)
    }

    /// Saves to `new_path`, applying destination `.editorconfig` indentation, line ending,
    /// whitespace, and final-newline rules while keeping the buffer's explicitly chosen encoding.
    pub fn save_as_keep_encoding(
        &mut self,
        new_path: PathBuf,
        trim_mode: TrimWhitespaceMode,
        ensure_nl: bool,
        carets: &mut CaretSet,
    ) -> io::Result<PathBuf> {
        self.save_as_inner(new_path, trim_mode, ensure_nl, carets, false)
    }

    fn save_as_inner(
        &mut self,
        new_path: PathBuf,
        trim_mode: TrimWhitespaceMode,
        ensure_nl: bool,
        carets: &mut CaretSet,
        apply_ec_charset: bool,
    ) -> io::Result<PathBuf> {
        if self.is_binary {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Binary buffer is read-only",
            ));
        }
        let same_as_original = self
            .path
            .as_deref()
            .is_some_and(|orig| paths_resolve_to_same_file(orig, &new_path));
        if same_as_original && self.read_only {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Buffer is read-only",
            ));
        }
        if same_as_original && self.had_decode_errors {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Cannot save: file contained invalid {} byte sequence(s) that were replaced with '\u{FFFD}'; reload with the original encoding or use Save As to a different file",
                    self.encoding.label()
                ),
            ));
        }
        let ec = EditorConfigProps::resolve_for_file(&new_path);
        let prev_title = std::mem::replace(
            &mut self.title,
            new_path.file_name().map_or_else(
                || new_path.to_string_lossy().into_owned(),
                |s| s.to_string_lossy().into_owned(),
            ),
        );
        let prev_path = self.path.replace(new_path);
        let prev_read_only = std::mem::replace(&mut self.read_only, false);
        let prev_ec_active = std::mem::replace(&mut self.editorconfig_active, ec.is_some());
        let prev_indent = self.indent_style;
        let prev_le = self.line_ending;
        let prev_enc = self.encoding;
        let prev_utf16_bom = self.utf16_bom;
        if let Some(ref props) = ec {
            if let Some(style) = props.indent_style() {
                self.indent_style = style;
            }
            if let Some(le) = props.end_of_line {
                self.line_ending = le;
            }
            if apply_ec_charset {
                if let Some(enc) = props.charset {
                    if self.encoding != enc {
                        self.encoding = enc;
                        self.utf16_bom = true;
                    }
                }
            }
        }
        let prev_ec_props = std::mem::replace(&mut self.editorconfig_props, ec);

        match self.save_inner(trim_mode, ensure_nl, carets, false, same_as_original, None) {
            Ok(saved) => Ok(saved),
            Err(err) => {
                self.title = prev_title;
                self.path = prev_path;
                self.read_only = prev_read_only;
                self.editorconfig_active = prev_ec_active;
                self.editorconfig_props = prev_ec_props;
                self.indent_style = prev_indent;
                self.line_ending = prev_le;
                self.encoding = prev_enc;
                self.utf16_bom = prev_utf16_bom;
                Err(err)
            }
        }
    }

    fn replace_rope_clearing_undo(&mut self, rope: Rope, carets: Option<&mut CaretSet>) {
        self.rope = rope;
        self.undo_stack.clear();
        if let Some(c) = carets {
            c.clamp(self.rope.len_chars());
        }
        let max_line = self.len_lines();
        self.bookmarks.retain(|&l| l < max_line);
        self.pending_syntax_edits.clear();
        self.syntax_tree_reset = true;
        self.version = self.alloc_version();
        self.text_version = self.version;
    }

    fn finish_clean_load_state(
        &mut self,
        disk_len: u64,
        disk_mtime: Option<SystemTime>,
        disk_snapshot: Option<DiskSnapshot>,
        is_binary: bool,
    ) {
        self.disk_mtime = disk_mtime;
        self.disk_len = disk_len;
        self.disk_snapshot = disk_snapshot;
        self.expect_disk_missing = false;
        self.is_large_file = !is_binary && disk_len >= LARGE_FILE_THRESHOLD_BYTES;
        self.saved_version = self.version;
        self.saved_text_version = self.text_version;
        self.saved_line_ending = self.line_ending;
        self.saved_encoding = self.encoding;
        self.saved_utf16_bom = self.utf16_bom;
        self.modified_lines.clear();
    }

    fn apply_binary_load_state(&mut self, loaded: StreamedFileLoad, carets: Option<&mut CaretSet>) {
        self.is_binary = true;
        self.had_decode_errors = false;
        self.read_only = true;
        self.editorconfig_active = false;
        self.editorconfig_props = None;
        self.encoding = FileEncoding::Utf8;
        self.utf16_bom = true;
        self.line_ending = LineEnding::Lf;
        let disk_len = loaded.disk_len;
        let disk_mtime = loaded.disk_mtime;
        self.replace_rope_clearing_undo(loaded.rope, carets);
        self.finish_clean_load_state(disk_len, disk_mtime, None, true);
    }

    fn apply_non_binary_editorconfig_props(
        &mut self,
        loaded: &StreamedFileLoad,
        ec: Option<EditorConfigProps>,
        update_indent_without_ec: bool,
    ) {
        let final_enc = resolve_loaded_encoding(loaded, ec.as_ref());
        self.encoding = final_enc;
        self.utf16_bom =
            utf16_bom_for_loaded(final_enc, loaded.has_utf16_le_bom, loaded.has_utf16_be_bom);
        self.line_ending = ec
            .as_ref()
            .and_then(|p| p.end_of_line)
            .unwrap_or(loaded.line_ending);
        if let Some(style) = ec.as_ref().and_then(EditorConfigProps::indent_style) {
            self.indent_style = style;
        } else if update_indent_without_ec {
            self.indent_style = loaded.indent_style;
        }
        self.editorconfig_active = ec.is_some();
        self.editorconfig_props = ec;
    }

    pub fn reload_from_disk(&mut self, carets: &mut CaretSet) -> io::Result<()> {
        let path = self.path.clone().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Buffer has no file path")
        })?;
        let meta = fs::metadata(&path).ok();
        let disk_len_hint = meta.as_ref().map_or(0, fs::Metadata::len);
        let pre_ec = EditorConfigProps::resolve_for_file(&path);
        let configured_charset = pre_ec.as_ref().and_then(|p| p.charset);
        let loaded = load_file_into_rope(&path, disk_len_hint, configured_charset)?;
        self.reset_tail_state();
        if loaded.is_binary {
            self.apply_binary_load_state(loaded, Some(carets));
            return Ok(());
        }
        let was_binary = self.is_binary;
        self.is_binary = false;
        if was_binary {
            self.read_only = meta.as_ref().is_some_and(|m| m.permissions().readonly());
        }
        self.apply_non_binary_editorconfig_props(&loaded, pre_ec, true);

        let disk_len = loaded.disk_len;
        let is_large = disk_len >= LARGE_FILE_THRESHOLD_BYTES;
        if was_binary || is_large || self.read_only {
            self.replace_rope_clearing_undo(loaded.rope, Some(carets));
        } else {
            let normalized = loaded.rope.to_string();
            self.replace_all_text(&normalized, carets);
        }
        self.had_decode_errors = loaded.had_decode_errors;
        self.finish_clean_load_state(disk_len, loaded.disk_mtime, loaded.disk_snapshot, false);
        Ok(())
    }

    pub fn reload_with_encoding(
        &mut self,
        encoding: FileEncoding,
        carets: &mut CaretSet,
    ) -> io::Result<()> {
        let path = self.path.clone().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Buffer has no file path")
        })?;
        let meta = fs::metadata(&path).ok();
        let len_hint = meta.as_ref().map_or(0, fs::Metadata::len);
        let loaded = load_file_into_rope_inner(&path, len_hint, Some(encoding), true)?;
        let was_binary = self.is_binary;
        self.is_binary = false;
        if was_binary {
            self.read_only = meta.as_ref().is_some_and(|m| m.permissions().readonly());
        }
        self.reset_tail_state();

        let ec = EditorConfigProps::resolve_for_file(&path);
        self.encoding = encoding;
        self.utf16_bom =
            utf16_bom_for_loaded(encoding, loaded.has_utf16_le_bom, loaded.has_utf16_be_bom);
        self.line_ending = ec
            .as_ref()
            .and_then(|p| p.end_of_line)
            .unwrap_or(loaded.line_ending);
        if let Some(style) = ec.as_ref().and_then(EditorConfigProps::indent_style) {
            self.indent_style = style;
        } else if was_binary {
            self.indent_style = loaded.indent_style;
        }
        self.editorconfig_active = ec.is_some();
        self.editorconfig_props = ec;

        let is_large = loaded.disk_len >= LARGE_FILE_THRESHOLD_BYTES;
        if was_binary || is_large || self.read_only {
            if was_binary || self.rope != loaded.rope {
                self.replace_rope_clearing_undo(loaded.rope, Some(carets));
            }
        } else {
            let normalized = loaded.rope.to_string();
            self.replace_all_text(&normalized, carets);
        }
        self.had_decode_errors = loaded.had_decode_errors;
        self.finish_clean_load_state(
            loaded.disk_len,
            loaded.disk_mtime,
            loaded.disk_snapshot,
            false,
        );
        Ok(())
    }

    pub fn convert_encoding(&mut self, encoding: FileEncoding) {
        if self.read_only || self.is_binary {
            return;
        }
        self.reset_tail_state();
        if self.encoding != encoding {
            self.encoding = encoding;
            self.utf16_bom = if encoding == self.saved_encoding {
                self.saved_utf16_bom
            } else {
                true
            };
            self.version = self.alloc_version();
            self.sync_saved_version_if_clean();
        }
    }

    pub fn set_line_ending(&mut self, le: LineEnding) {
        if self.read_only || self.is_binary {
            return;
        }
        if self.line_ending != le {
            self.line_ending = le;
            self.version = self.alloc_version();
            self.sync_saved_version_if_clean();
        }
    }
}
