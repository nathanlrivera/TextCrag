//! Follow-Tail live log streaming, split-character deferral, and log-rotation reload handling.

use super::disk::DiskSnapshot;
use super::encoding::{normalize_to_lf, FileEncoding};
use super::streaming::Hash128;
use super::{load_file_into_rope, StreamedFileLoad, TextBuffer, LARGE_FILE_THRESHOLD_BYTES};
use crate::editorconfig::EditorConfigProps;
use crate::undo::TextEdit;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Disk availability issue observed by off-thread Follow Tail polling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TailDiskIssue {
    Missing,
    Unreadable(String),
}

impl TailDiskIssue {
    /// Returns an actionable save-error description for this disk availability issue.
    pub fn save_error_message(&self) -> String {
        match self {
            Self::Missing => {
                "File was deleted on disk — use Save As to keep your draft".to_string()
            }
            Self::Unreadable(err) => format!("Cannot read file on disk: {err}"),
        }
    }
}

/// Snapshot of buffer state captured on the UI thread before dispatching a background
/// Follow Tail check (`execute_tail_poll`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TailPollRequest {
    pub path: PathBuf,
    pub encoding: FileEncoding,
    pub disk_len: u64,
    pub disk_mtime: Option<SystemTime>,
    pub disk_snapshot: Option<DiskSnapshot>,
    pub expect_disk_missing: bool,
    pub dismissed_conflict: Option<DiskSnapshot>,
    pub tail_incomplete_len: usize,
    pub tail_incomplete_snapshot: Option<DiskSnapshot>,
    pub was_dirty: bool,
    pub baseline_version: u64,
    pub baseline_saved_version: u64,
    pub force_verify: bool,
    pub verify_epoch: u64,
}

/// Opaque payload for a rotated/truncated Follow Tail file reload.
#[derive(Debug)]
pub struct RotatedTailLoad(Box<StreamedFileLoad>);

impl RotatedTailLoad {
    /// Returns the decoded text and disk snapshot for surfacing an external conflict if the
    /// buffer became dirty before this off-thread reload reached the UI thread.
    pub fn conflict_text_and_snapshot(&self) -> Option<(String, DiskSnapshot)> {
        if self.0.is_binary {
            return None;
        }
        let snap = self.0.disk_snapshot.clone()?;
        Some((self.0.rope.to_string(), snap))
    }
}

/// Result produced off the render thread by [`execute_tail_poll`].
#[derive(Debug)]
pub enum TailPollOutcome {
    NoChange {
        clear_incomplete: bool,
        refreshed_mtime: Option<Option<SystemTime>>,
        refreshed_dismissed_mtime: Option<Option<SystemTime>>,
    },
    Appended {
        decoded: String,
        tail_had_decode_errors: bool,
        updated_disk_len: Option<u64>,
        updated_disk_mtime: Option<SystemTime>,
        updated_disk_snapshot: Option<DiskSnapshot>,
        incomplete_len: usize,
        incomplete_snapshot: Option<DiskSnapshot>,
    },
    RotatedReload {
        loaded: RotatedTailLoad,
        pre_ec: Option<EditorConfigProps>,
    },
    DirtyPrefixChanged {
        path: PathBuf,
        disk_bytes: Option<Vec<u8>>,
        disk_snapshot: Option<DiskSnapshot>,
    },
    FileMissing {
        path: PathBuf,
    },
    FileUnreadable {
        path: PathBuf,
        error: String,
    },
}

/// Streams exactly `len` bytes from `file` into `hasher`, returning `Ok(false)` if EOF is reached early.
fn read_exact_into_hasher(file: &mut File, len: u64, hasher: &mut Hash128) -> io::Result<bool> {
    let mut remaining = len;
    let mut buf = [0u8; 64 * 1024];
    while remaining > 0 {
        let want = (remaining as usize).min(buf.len());
        let n = file.read(&mut buf[..want])?;
        if n == 0 {
            return Ok(false);
        }
        hasher.update(&buf[..n]);
        remaining -= n as u64;
    }
    Ok(true)
}

impl TextBuffer {
    fn clear_tail_stream_buffers(&mut self) {
        self.tail_incomplete_len = 0;
        self.tail_incomplete_snapshot = None;
        self.tail_pending_cr = false;
    }

    pub fn reset_tail_state(&mut self) {
        self.clear_tail_stream_buffers();
        self.tail_verified_epoch = self.tail_verify_epoch;
        self.clear_tail_disk_issue();
    }

    /// Records that a filesystem watcher event or deferred autosave requires full off-thread
    /// Follow Tail verification even if file length and mtime appear unchanged.
    pub fn mark_tail_verify_needed(&mut self) {
        self.tail_verify_epoch = self.tail_verify_epoch.saturating_add(1);
    }

    /// Marks watcher/autosave verification requests up through `epoch` as handled.
    pub fn acknowledge_tail_verify_epoch(&mut self, epoch: u64) {
        self.tail_verified_epoch = self.tail_verified_epoch.max(epoch);
    }

    /// Returns `true` when off-thread Follow Tail content verification is pending for this buffer.
    pub fn needs_tail_verify(&self) -> bool {
        self.tail_verify_epoch > self.tail_verified_epoch
    }

    pub fn tail_disk_issue(&self) -> Option<&TailDiskIssue> {
        self.tail_disk_issue.as_ref()
    }

    pub fn is_tail_disk_missing(&self) -> bool {
        matches!(self.tail_disk_issue, Some(TailDiskIssue::Missing))
    }

    pub fn is_tail_disk_unreadable(&self) -> bool {
        matches!(self.tail_disk_issue, Some(TailDiskIssue::Unreadable(_)))
    }

    pub fn tail_disk_issue_reported(&self) -> bool {
        self.tail_disk_issue_reported
    }

    pub fn mark_tail_disk_issue_reported(&mut self) {
        self.tail_disk_issue_reported = true;
    }

    pub fn clear_tail_disk_issue(&mut self) {
        self.tail_disk_issue = None;
        self.tail_disk_issue_reported = false;
    }

    fn set_tail_disk_issue(&mut self, issue: TailDiskIssue) {
        if self.tail_disk_issue.as_ref() != Some(&issue) {
            self.tail_disk_issue = Some(issue);
            self.tail_disk_issue_reported = false;
        }
    }

    /// Fast O(1) check (no full-file read or hash) used by idle and focus-loss autosave to decide
    /// whether a Follow Tail buffer must wait for background verification before writing to disk.
    pub fn needs_tail_verification_for_autosave(&self) -> bool {
        if !self.follow_tail || self.is_binary || self.had_decode_errors {
            return false;
        }
        if self.has_pending_tail_bytes() || self.needs_tail_verify() {
            return true;
        }
        let Some(path) = self.path.as_deref() else {
            return false;
        };
        if self.expect_disk_missing {
            return !matches!(
                fs::metadata(path),
                Err(e) if e.kind() == io::ErrorKind::NotFound
            );
        }
        match fs::metadata(path) {
            Ok(meta) => {
                let cur_len = meta.len();
                let cur_mtime = meta.modified().ok();
                cur_len != self.disk_len
                    || self.disk_mtime.is_none()
                    || cur_mtime != self.disk_mtime
            }
            Err(_) => true,
        }
    }

    /// Returns `true` when Follow Tail sees incomplete trailing bytes of a multi-byte character
    /// (UTF-8 or UTF-16) on disk that have not yet been decoded into the rope.
    pub fn has_pending_tail_bytes(&self) -> bool {
        self.tail_incomplete_len > 0
    }

    /// Returns `true` when `current` matches the exact verified prefix + incomplete trailing bytes
    /// last observed by Follow Tail (so external-change polling avoids reloading `\u{FFFD}` or
    /// raising a spurious conflict banner while waiting for the remaining bytes of the character).
    pub fn matches_pending_tail_snapshot(&self, current: &DiskSnapshot) -> bool {
        self.tail_incomplete_len > 0
            && self
                .tail_incomplete_snapshot
                .as_ref()
                .is_some_and(|snap| snap.matches_current(current))
    }

    fn apply_loaded_rotated_tail_file(
        &mut self,
        loaded: StreamedFileLoad,
        pre_ec: Option<EditorConfigProps>,
    ) -> bool {
        self.clear_tail_stream_buffers();
        if loaded.is_binary {
            self.apply_binary_load_state(loaded, None);
            return true;
        }
        self.is_binary = false;
        self.had_decode_errors = loaded.had_decode_errors;
        self.apply_non_binary_editorconfig_props(&loaded, pre_ec, true);
        let new_len = loaded.disk_len;
        let disk_mtime = loaded.disk_mtime;
        let disk_snapshot = loaded.disk_snapshot;
        self.replace_rope_clearing_undo(loaded.rope, None);
        self.finish_clean_load_state(new_len, disk_mtime, disk_snapshot, false);
        true
    }

    /// Decodes the longest complete character prefix of `raw` for `encoding`, returning
    /// `(decoded_text, consumed_bytes, had_decode_errors)`.
    /// Any incomplete trailing multi-byte UTF-8 or UTF-16 sequence (`raw[consumed_bytes..]`) stays
    /// unconsumed on disk until the remaining bytes arrive.
    fn decode_tail_complete_prefix_for_encoding(
        encoding: FileEncoding,
        raw: &[u8],
    ) -> (String, usize, bool) {
        match encoding {
            FileEncoding::Utf8 | FileEncoding::Utf8Bom => {
                let mut out = String::with_capacity(raw.len());
                let mut pos = 0usize;
                let mut had_errors = false;
                while pos < raw.len() {
                    match std::str::from_utf8(&raw[pos..]) {
                        Ok(valid) => {
                            out.push_str(valid);
                            pos = raw.len();
                        }
                        Err(err) => {
                            let valid_len = err.valid_up_to();
                            if valid_len > 0 {
                                if let Ok(valid) = std::str::from_utf8(&raw[pos..pos + valid_len]) {
                                    out.push_str(valid);
                                }
                                pos += valid_len;
                            }
                            if let Some(bad_len) = err.error_len() {
                                had_errors = true;
                                out.push('\u{FFFD}');
                                pos += bad_len;
                            } else {
                                break;
                            }
                        }
                    }
                }
                (out, pos, had_errors)
            }
            FileEncoding::Utf16Le | FileEncoding::Utf16Be => {
                let is_le = encoding == FileEncoding::Utf16Le;
                let mut usable = raw.len() & !1;
                if usable >= 2 {
                    let last_u16 = if is_le {
                        u16::from_le_bytes([raw[usable - 2], raw[usable - 1]])
                    } else {
                        u16::from_be_bytes([raw[usable - 2], raw[usable - 1]])
                    };
                    if (0xD800..=0xDBFF).contains(&last_u16) {
                        usable -= 2;
                    }
                }
                let units = raw[..usable].as_chunks::<2>().0.iter().map(|&pair| {
                    if is_le {
                        u16::from_le_bytes(pair)
                    } else {
                        u16::from_be_bytes(pair)
                    }
                });
                let mut had_errors = false;
                let mut decoded = String::with_capacity(usable);
                for res in char::decode_utf16(units) {
                    match res {
                        Ok(ch) => decoded.push(ch),
                        Err(_) => {
                            had_errors = true;
                            decoded.push('\u{FFFD}');
                        }
                    }
                }
                (decoded, usable, had_errors)
            }
            FileEncoding::Iso8859_1 => (raw.iter().map(|&b| b as char).collect(), raw.len(), false),
            other => {
                if let Some(enc) = other.encoding_rs_table() {
                    if raw.is_empty() {
                        return (String::new(), 0, false);
                    }
                    let decode_streaming_complete = |slice: &[u8]| -> (String, bool, bool) {
                        let mut dec = enc.new_decoder_without_bom_handling();
                        let cap = dec
                            .max_utf8_buffer_length(slice.len())
                            .unwrap_or(slice.len() * 3 + 4);
                        let mut out = String::with_capacity(cap);
                        let mut off = 0usize;
                        let mut had_err = false;
                        loop {
                            let (res, read, err) =
                                dec.decode_to_string(&slice[off..], &mut out, false);
                            off += read;
                            had_err |= err;
                            match res {
                                encoding_rs::CoderResult::InputEmpty => break,
                                encoding_rs::CoderResult::OutputFull => {
                                    out.reserve(64);
                                }
                            }
                        }
                        let mut flush = String::with_capacity(8);
                        let (_, _, flush_err) = dec.decode_to_string(&[], &mut flush, true);
                        (out, had_err, flush_err)
                    };
                    let (out, had_err, has_pending_tail) = decode_streaming_complete(raw);
                    if !has_pending_tail {
                        return (out, raw.len(), had_err);
                    }
                    // Multi-byte CJK encodings (Shift_JIS, GB18030, EUC-KR, Big5) can leave 1..=3
                    // valid lead/continuation bytes buffered at EOF; trim to the longest prefix
                    // that flushes cleanly without generating a spurious replacement character.
                    let max_trim = 3.min(raw.len());
                    for trim in 1..=max_trim {
                        let prefix_len = raw.len() - trim;
                        let (p_out, p_err, p_pending) =
                            decode_streaming_complete(&raw[..prefix_len]);
                        if !p_pending {
                            return (p_out, prefix_len, p_err);
                        }
                    }
                }
                let (decoded, had_errors) = other.decode_without_bom_with_errors(raw);
                (decoded, raw.len(), had_errors)
            }
        }
    }

    /// Captures the buffer's current Follow Tail baseline without touching the filesystem.
    pub fn prepare_tail_poll(&mut self) -> Option<TailPollRequest> {
        if !self.follow_tail {
            self.reset_tail_state();
            return None;
        }
        if self.is_binary {
            return None;
        }
        let path = self.path.clone()?;
        Some(TailPollRequest {
            path,
            encoding: self.encoding,
            disk_len: self.disk_len,
            disk_mtime: self.disk_mtime,
            disk_snapshot: self.disk_snapshot.clone(),
            expect_disk_missing: self.expect_disk_missing,
            dismissed_conflict: None,
            tail_incomplete_len: self.tail_incomplete_len,
            tail_incomplete_snapshot: self.tail_incomplete_snapshot.clone(),
            was_dirty: self.is_dirty(),
            baseline_version: self.version,
            baseline_saved_version: self.saved_version,
            force_verify: self.needs_tail_verify() || self.tail_disk_issue.is_some(),
            verify_epoch: self.tail_verify_epoch,
        })
    }

    /// Returns `true` when `req` still matches this buffer's live Follow Tail baseline.
    pub fn tail_poll_request_matches(&self, req: &TailPollRequest) -> bool {
        self.follow_tail
            && !self.is_binary
            && self.path.as_deref() == Some(req.path.as_path())
            && self.encoding == req.encoding
            && self.disk_len == req.disk_len
            && self.disk_snapshot == req.disk_snapshot
            && self.tail_incomplete_len == req.tail_incomplete_len
            && self.saved_version == req.baseline_saved_version
    }

    /// Applies an off-thread [`TailPollOutcome`] if the buffer state still matches `req`,
    /// returning `true` when the buffer text/content changed and callers should refresh syntax/scroll.
    pub fn apply_tail_poll_outcome(
        &mut self,
        req: &TailPollRequest,
        outcome: TailPollOutcome,
    ) -> bool {
        if !self.tail_poll_request_matches(req) {
            return false;
        }

        match outcome {
            TailPollOutcome::NoChange {
                clear_incomplete,
                refreshed_mtime,
                ..
            } => {
                self.acknowledge_tail_verify_epoch(req.verify_epoch);
                self.clear_tail_disk_issue();
                if clear_incomplete {
                    self.tail_incomplete_len = 0;
                    self.tail_incomplete_snapshot = None;
                }
                if let Some(mtime) = refreshed_mtime {
                    self.disk_mtime = mtime;
                    if let Some(ref mut snap) = self.disk_snapshot {
                        snap.mtime = mtime;
                    }
                }
                false
            }
            TailPollOutcome::DirtyPrefixChanged { .. } => {
                self.acknowledge_tail_verify_epoch(req.verify_epoch);
                self.clear_tail_disk_issue();
                self.tail_incomplete_len = 0;
                self.tail_incomplete_snapshot = None;
                false
            }
            TailPollOutcome::FileMissing { .. } => {
                self.acknowledge_tail_verify_epoch(req.verify_epoch);
                self.tail_incomplete_len = 0;
                self.tail_incomplete_snapshot = None;
                self.set_tail_disk_issue(TailDiskIssue::Missing);
                false
            }
            TailPollOutcome::FileUnreadable { error, .. } => {
                self.acknowledge_tail_verify_epoch(req.verify_epoch);
                self.set_tail_disk_issue(TailDiskIssue::Unreadable(error));
                false
            }
            TailPollOutcome::RotatedReload { loaded, pre_ec } => {
                if self.is_dirty() || self.version != req.baseline_version {
                    // Do NOT acknowledge `req.verify_epoch` when discarding a reload;
                    // callers either surface the conflict from `loaded` and acknowledge
                    // the epoch, or keep verification pending for the next off-thread poll.
                    self.tail_incomplete_len = 0;
                    self.tail_incomplete_snapshot = None;
                    return false;
                }
                self.acknowledge_tail_verify_epoch(req.verify_epoch);
                self.clear_tail_disk_issue();
                self.apply_loaded_rotated_tail_file(*loaded.0, pre_ec)
            }
            TailPollOutcome::Appended {
                decoded,
                tail_had_decode_errors,
                updated_disk_len,
                updated_disk_mtime,
                updated_disk_snapshot,
                incomplete_len,
                incomplete_snapshot,
            } => {
                self.acknowledge_tail_verify_epoch(req.verify_epoch);
                self.clear_tail_disk_issue();
                if tail_had_decode_errors {
                    self.had_decode_errors = true;
                }
                if let Some(updated_len) = updated_disk_len {
                    self.disk_len = updated_len;
                    self.disk_mtime = updated_disk_mtime;
                    self.is_large_file = self.disk_len >= LARGE_FILE_THRESHOLD_BYTES;
                    self.disk_snapshot = updated_disk_snapshot;
                }
                if incomplete_len > 0 {
                    self.tail_incomplete_len = incomplete_len;
                    self.tail_incomplete_snapshot = incomplete_snapshot;
                } else {
                    self.tail_incomplete_len = 0;
                    self.tail_incomplete_snapshot = None;
                }

                if decoded.is_empty() {
                    return false;
                }
                let slice = if self.tail_pending_cr {
                    self.tail_pending_cr = false;
                    decoded.strip_prefix('\n').unwrap_or(&decoded)
                } else {
                    &decoded
                };
                if slice.ends_with('\r') {
                    self.tail_pending_cr = true;
                }
                let normalized = normalize_to_lf(slice).into_owned();
                if normalized.is_empty() {
                    return false;
                }

                let is_dirty_now = self.is_dirty();
                let text_was_clean = self.text_version == self.saved_text_version;
                let end_char = self.rope.len_chars();
                let edit = TextEdit {
                    start: end_char,
                    removed: String::new(),
                    inserted: normalized,
                };
                let byte_edit = edit.apply_with_byte_edit(&mut self.rope);
                self.record_syntax_edits([byte_edit]);
                self.version = self.alloc_version();
                self.text_version = self.version;
                if is_dirty_now {
                    self.undo_stack.break_coalesce();
                    if text_was_clean {
                        self.saved_text_version = self.text_version;
                    }
                } else {
                    self.saved_version = self.version;
                    self.saved_text_version = self.text_version;
                }
                true
            }
        }
    }

    /// Streams newly appended tail bytes from disk when `follow_tail` is active (Log Viewer mode),
    /// detecting file rotation/replacement, carrying split multi-byte characters and split CRLF
    /// sequences across reads, and preserving unsaved local edits while absorbing pure tail appends.
    ///
    /// Tradeoff: verifies the entire previously loaded byte prefix `[0..self.disk_len]` in
    /// `O(file_size)` before accepting a suffix append so in-place prefix tampering or rotation
    /// with equal/larger size is never misclassified as a pure append.
    pub fn poll_tail_append(&mut self) -> bool {
        let Some(req) = self.prepare_tail_poll() else {
            return false;
        };
        let outcome = execute_tail_poll(&req);
        self.apply_tail_poll_outcome(&req, outcome)
    }
}

fn tail_io_error_outcome(path: &Path, err: &io::Error) -> TailPollOutcome {
    if err.kind() == io::ErrorKind::NotFound {
        TailPollOutcome::FileMissing {
            path: path.to_path_buf(),
        }
    } else {
        TailPollOutcome::FileUnreadable {
            path: path.to_path_buf(),
            error: err.to_string(),
        }
    }
}

fn capture_dirty_prefix_changed(path: &Path) -> TailPollOutcome {
    let meta = fs::metadata(path).ok();
    match fs::read(path) {
        Ok(disk_bytes) => {
            let disk_snapshot = Some(DiskSnapshot::from_bytes_and_meta(
                &disk_bytes,
                meta.as_ref(),
            ));
            TailPollOutcome::DirtyPrefixChanged {
                path: path.to_path_buf(),
                disk_bytes: Some(disk_bytes),
                disk_snapshot,
            }
        }
        Err(err) => tail_io_error_outcome(path, &err),
    }
}

fn load_rotated_tail_outcome(path: &Path, meta: &fs::Metadata) -> TailPollOutcome {
    let new_len_hint = meta.len();
    let pre_ec = EditorConfigProps::resolve_for_file(path);
    let configured_charset = pre_ec.as_ref().and_then(|p| p.charset);
    match load_file_into_rope(path, new_len_hint, configured_charset) {
        Ok(loaded) => TailPollOutcome::RotatedReload {
            loaded: RotatedTailLoad(Box::new(loaded)),
            pre_ec,
        },
        Err(err) => tail_io_error_outcome(path, &err),
    }
}

/// Executes a Follow Tail disk metadata check, full-prefix `Hash128` verification, suffix decode,
/// dismissed-conflict check, or rotation reload off the UI thread.
pub fn execute_tail_poll(req: &TailPollRequest) -> TailPollOutcome {
    let meta = match fs::metadata(&req.path) {
        Ok(m) => m,
        Err(err) => {
            if req.expect_disk_missing && err.kind() == io::ErrorKind::NotFound {
                return TailPollOutcome::NoChange {
                    clear_incomplete: true,
                    refreshed_mtime: None,
                    refreshed_dismissed_mtime: None,
                };
            }
            return tail_io_error_outcome(&req.path, &err);
        }
    };
    let new_len = meta.len();
    let new_mtime = meta.modified().ok();

    if req.was_dirty {
        if let Some(ref dismissed_snap) = req.dismissed_conflict {
            if !req.force_verify
                && new_len == dismissed_snap.len
                && dismissed_snap.mtime.is_some()
                && new_mtime == dismissed_snap.mtime
            {
                return TailPollOutcome::NoChange {
                    clear_incomplete: false,
                    refreshed_mtime: None,
                    refreshed_dismissed_mtime: None,
                };
            }
            let disk_bytes = match fs::read(&req.path) {
                Ok(bytes) => bytes,
                Err(err) => return tail_io_error_outcome(&req.path, &err),
            };
            let cur_meta = fs::metadata(&req.path).ok();
            let cur_mtime = cur_meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .or(new_mtime);
            let cur_snap = DiskSnapshot::from_bytes_and_meta(&disk_bytes, cur_meta.as_ref());
            if dismissed_snap.matches_current(&cur_snap) {
                return TailPollOutcome::NoChange {
                    clear_incomplete: false,
                    refreshed_mtime: None,
                    refreshed_dismissed_mtime: Some(cur_mtime),
                };
            }
            return TailPollOutcome::DirtyPrefixChanged {
                path: req.path.clone(),
                disk_bytes: Some(disk_bytes),
                disk_snapshot: Some(cur_snap),
            };
        }
    }

    if req.expect_disk_missing {
        if req.was_dirty {
            return capture_dirty_prefix_changed(&req.path);
        }
        return load_rotated_tail_outcome(&req.path, &meta);
    }

    if new_len < req.disk_len {
        if req.was_dirty {
            return capture_dirty_prefix_changed(&req.path);
        }
        return load_rotated_tail_outcome(&req.path, &meta);
    }
    if !req.force_verify && new_len == req.disk_len && new_mtime == req.disk_mtime {
        return TailPollOutcome::NoChange {
            clear_incomplete: true,
            refreshed_mtime: None,
            refreshed_dismissed_mtime: None,
        };
    }
    if !req.force_verify
        && req.tail_incomplete_len > 0
        && req
            .tail_incomplete_snapshot
            .as_ref()
            .is_some_and(|s| s.len == new_len && s.mtime.is_some() && s.mtime == new_mtime)
    {
        return TailPollOutcome::NoChange {
            clear_incomplete: false,
            refreshed_mtime: None,
            refreshed_dismissed_mtime: None,
        };
    }

    let mut file = match File::open(&req.path) {
        Ok(f) => f,
        Err(err) => return tail_io_error_outcome(&req.path, &err),
    };
    let file_mtime = file
        .metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .or(new_mtime);

    // Verify the entire previously loaded byte prefix [0..req.disk_len] matches our baseline
    // snapshot before accepting any suffix append or advancing the save baseline.
    let mut hasher = Hash128::new();
    let prefix_complete = match read_exact_into_hasher(&mut file, req.disk_len, &mut hasher) {
        Ok(complete) => complete,
        Err(err) => return tail_io_error_outcome(&req.path, &err),
    };
    let prefix_hash = hasher.finish();
    let prefix_matches = prefix_complete
        && match req.disk_snapshot.as_ref() {
            Some(snap) => snap.len == req.disk_len && snap.content_hash == prefix_hash,
            None => false,
        };
    if !prefix_matches {
        drop(file);
        if req.was_dirty {
            return capture_dirty_prefix_changed(&req.path);
        }
        return load_rotated_tail_outcome(&req.path, &meta);
    }

    let mut appended = Vec::with_capacity(new_len.saturating_sub(req.disk_len) as usize);
    if let Err(err) = file.read_to_end(&mut appended) {
        return tail_io_error_outcome(&req.path, &err);
    }
    drop(file);
    if appended.is_empty() {
        return TailPollOutcome::NoChange {
            clear_incomplete: true,
            refreshed_mtime: Some(file_mtime),
            refreshed_dismissed_mtime: None,
        };
    }

    // Only advance the save baseline across the complete, decoded prefix of `appended`.
    // Any incomplete trailing bytes of a split multi-byte character remain unconsumed on disk
    // so Save defers instead of silently overwriting and dropping them.
    let (decoded, consumed_len, tail_had_decode_errors) =
        TextBuffer::decode_tail_complete_prefix_for_encoding(req.encoding, &appended);
    let incomplete_len = appended.len() - consumed_len;

    let (updated_disk_len, updated_disk_snapshot) = if consumed_len > 0 {
        hasher.update(&appended[..consumed_len]);
        let updated_len = req.disk_len + consumed_len as u64;
        let updated_hash = hasher.finish();
        (
            Some(updated_len),
            Some(DiskSnapshot {
                len: updated_len,
                mtime: file_mtime,
                content_hash: updated_hash,
            }),
        )
    } else {
        (None, None)
    };

    let incomplete_snapshot = if incomplete_len > 0 {
        hasher.update(&appended[consumed_len..]);
        Some(DiskSnapshot {
            len: updated_disk_len.unwrap_or(req.disk_len) + incomplete_len as u64,
            mtime: file_mtime,
            content_hash: hasher.finish(),
        })
    } else {
        None
    };

    TailPollOutcome::Appended {
        decoded,
        tail_had_decode_errors,
        updated_disk_len,
        updated_disk_mtime: file_mtime,
        updated_disk_snapshot,
        incomplete_len,
        incomplete_snapshot,
    }
}
