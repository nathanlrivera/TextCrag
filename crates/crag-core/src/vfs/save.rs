//! Single-buffer and batch save orchestration (explicit Save, Save As, Save All, Focus-Loss, and Idle Auto-Save).

use super::WorkspaceVfs;
use crate::buffer::{
    is_disk_conflict_error, is_pending_tail_bytes_error, BufferId, DiskConflictError, DiskSnapshot,
    TailDiskIssue, TextBuffer,
};
use crate::caret::CaretSet;
use crate::config::AppConfig;
use crate::path_utils::{canonicalize_loose, paths_resolve_to_same_file};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct SavedEvent {
    pub buffer_id: BufferId,
    pub path: PathBuf,
    pub label: &'static str,
}

/// Outcome of a batch save operation (`save_all`, `save_all_auto`, `auto_save_tick`),
/// retaining both saved records and any per-file I/O errors so failures are surfaced to the UI.
#[derive(Debug, Default)]
pub struct SaveBatchResult {
    pub saved: Vec<SavedEvent>,
    pub errors: Vec<(PathBuf, String)>,
    pub deferred_tail: Vec<BufferId>,
}

impl WorkspaceVfs {
    pub fn save_buffer(
        &mut self,
        id: BufferId,
        cfg: &AppConfig,
        carets: &mut CaretSet,
        label: &'static str,
        is_auto_save: bool,
    ) -> io::Result<Option<SavedEvent>> {
        if let Some(conflict) = self.conflict_for(id).cloned() {
            if is_auto_save {
                return Ok(None);
            }
            return Err(io::Error::other(DiskConflictError {
                path: conflict.path,
            }));
        }
        if is_auto_save && self.dismissed_conflicts.contains_key(&id) {
            if let Some(buf) = self.buffers.get_mut(&id) {
                if buf.follow_tail && !buf.is_binary {
                    let still_missing = buf.is_tail_disk_missing()
                        && buf.path.as_deref().is_some_and(|p| {
                            matches!(std::fs::metadata(p), Err(e) if e.kind() == io::ErrorKind::NotFound)
                        });
                    if !still_missing && !buf.is_tail_disk_unreadable() {
                        buf.mark_tail_verify_needed();
                    }
                    return Ok(None);
                }
            }
            let dismissed_changed = self
                .buffers
                .get(&id)
                .and_then(|b| b.path.as_deref())
                .zip(self.dismissed_conflicts.get(&id))
                .is_some_and(|(path, snap)| {
                    crate::validate_disk_snapshot(path, Some(snap)).is_err()
                });
            if dismissed_changed {
                self.queue_conflict_from_disk(id);
            }
            return Ok(None);
        }
        let res: io::Result<Option<PathBuf>> = (|| {
            let Some(buf) = self.buffers.get_mut(&id) else {
                return Ok(None);
            };
            if is_auto_save
                && (!buf.is_dirty() || buf.path.is_none() || buf.read_only || buf.is_binary)
            {
                return Ok(None);
            }
            if !is_auto_save
                && !buf.is_dirty()
                && !buf.had_decode_errors
                && !buf.is_binary
                && !buf.read_only
                && !buf.expect_disk_missing
                && buf.path.is_some()
            {
                return Ok(None);
            }
            if is_auto_save {
                if buf.follow_tail && !buf.is_binary {
                    if let Some(issue) = buf.tail_disk_issue().cloned() {
                        match issue {
                            TailDiskIssue::Missing => {
                                let still_missing = buf.path.as_deref().is_some_and(|p| {
                                    matches!(std::fs::metadata(p), Err(e) if e.kind() == io::ErrorKind::NotFound)
                                });
                                if still_missing {
                                    return Ok(None);
                                }
                                buf.clear_tail_disk_issue();
                                buf.mark_tail_verify_needed();
                                return Ok(None);
                            }
                            TailDiskIssue::Unreadable(_) => {
                                return Ok(None);
                            }
                        }
                    }
                }
                if buf.needs_tail_verification_for_autosave() {
                    buf.mark_tail_verify_needed();
                    return Ok(None);
                }
            } else if buf.follow_tail && !buf.is_binary && buf.poll_tail_append() {
                carets.clamp(buf.len_chars());
            }
            let path = if is_auto_save {
                buf.save_auto(
                    cfg.trim_trailing_whitespace,
                    cfg.ensure_final_newline,
                    carets,
                )?
            } else {
                buf.save(
                    cfg.trim_trailing_whitespace,
                    cfg.ensure_final_newline,
                    carets,
                )?
            };
            Ok(Some(path))
        })();
        match res {
            Ok(Some(path)) => {
                self.clear_conflict(id);
                Ok(Some(SavedEvent {
                    buffer_id: id,
                    path,
                    label,
                }))
            }
            Ok(None) => Ok(None),
            Err(err) => {
                if is_auto_save && is_pending_tail_bytes_error(&err) {
                    return Ok(None);
                }
                if is_disk_conflict_error(&err) {
                    if is_auto_save && self.buffers.get(&id).is_some_and(|b| b.follow_tail) {
                        if let Some(buf) = self.buffers.get_mut(&id) {
                            buf.mark_tail_verify_needed();
                        }
                        return Ok(None);
                    }
                    self.queue_conflict_from_disk(id);
                }
                Err(err)
            }
        }
    }

    /// Explicitly overwrites disk during conflict resolution, validating that disk still matches
    /// `expected` (the disk version presented to the user) so newer external edits are not clobbered.
    pub fn save_buffer_resolving_conflict(
        &mut self,
        id: BufferId,
        expected: &DiskSnapshot,
        cfg: &AppConfig,
        carets: &mut CaretSet,
        label: &'static str,
    ) -> io::Result<Option<SavedEvent>> {
        let res: io::Result<Option<PathBuf>> = (|| {
            let Some(buf) = self.buffers.get_mut(&id) else {
                return Ok(None);
            };
            if buf.follow_tail && !buf.is_binary && buf.poll_tail_append() {
                carets.clamp(buf.len_chars());
            }
            let path = buf.save_with_expected_snapshot(
                Some(expected),
                cfg.trim_trailing_whitespace,
                cfg.ensure_final_newline,
                carets,
                false,
            )?;
            Ok(Some(path))
        })();
        match res {
            Ok(Some(path)) => {
                self.clear_conflict(id);
                Ok(Some(SavedEvent {
                    buffer_id: id,
                    path,
                    label,
                }))
            }
            Ok(None) => Ok(None),
            Err(err) => {
                if is_disk_conflict_error(&err) {
                    self.queue_conflict_from_disk(id);
                }
                Err(err)
            }
        }
    }

    pub fn save_buffer_as(
        &mut self,
        id: BufferId,
        new_path: PathBuf,
        cfg: &AppConfig,
        carets: &mut CaretSet,
    ) -> io::Result<SavedEvent> {
        self.save_buffer_as_inner(id, new_path, cfg, carets, true)
    }

    pub fn save_buffer_as_keep_encoding(
        &mut self,
        id: BufferId,
        new_path: PathBuf,
        cfg: &AppConfig,
        carets: &mut CaretSet,
    ) -> io::Result<SavedEvent> {
        self.save_buffer_as_inner(id, new_path, cfg, carets, false)
    }

    fn save_buffer_as_inner(
        &mut self,
        id: BufferId,
        new_path: PathBuf,
        cfg: &AppConfig,
        carets: &mut CaretSet,
        apply_ec_charset: bool,
    ) -> io::Result<SavedEvent> {
        let canon = canonicalize_loose(&new_path);
        let collides_with_other = self
            .path_to_id
            .get(&canon)
            .is_some_and(|&other| other != id)
            || self.buffers.iter().any(|(&bid, b)| {
                bid != id
                    && b.path
                        .as_deref()
                        .is_some_and(|p| paths_resolve_to_same_file(p, &canon))
            });
        if collides_with_other {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "Cannot Save As '{}': path is already open in another buffer",
                    canon.display()
                ),
            ));
        }
        let save_res: io::Result<()> = (|| {
            let Some(buf) = self.buffers.get_mut(&id) else {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "Buffer does not exist",
                ));
            };
            if apply_ec_charset {
                buf.save_as(
                    canon.clone(),
                    cfg.trim_trailing_whitespace,
                    cfg.ensure_final_newline,
                    carets,
                )?;
            } else {
                buf.save_as_keep_encoding(
                    canon.clone(),
                    cfg.trim_trailing_whitespace,
                    cfg.ensure_final_newline,
                    carets,
                )?;
            }
            Ok(())
        })();
        if let Err(err) = save_res {
            if is_disk_conflict_error(&err) {
                self.queue_conflict_from_disk(id);
            }
            return Err(err);
        }
        self.path_to_id.retain(|_, &mut bid| bid != id);
        self.path_to_id.insert(canon.clone(), id);
        self.clear_conflict(id);
        self.touch_recent(canon.clone());
        Ok(SavedEvent {
            buffer_id: id,
            path: canon,
            label: "Save As",
        })
    }

    fn save_batch_filtered<F>(
        &mut self,
        target_ids: Option<&[BufferId]>,
        cfg: &AppConfig,
        carets_map: &mut HashMap<BufferId, CaretSet>,
        label: &'static str,
        is_auto_save: bool,
        mut should_save: F,
    ) -> SaveBatchResult
    where
        F: FnMut(&TextBuffer) -> bool,
    {
        let mut batch = SaveBatchResult::default();
        let conflicted_ids: HashSet<BufferId> =
            self.conflicts.iter().map(|c| c.buffer_id).collect();
        let mut new_conflicts = Vec::new();
        let ids: Vec<BufferId> = match target_ids {
            Some(slice) => slice.to_vec(),
            None => self.buffers.keys().copied().collect(),
        };

        for id in ids {
            let Some(buf) = self.buffers.get_mut(&id) else {
                continue;
            };
            if !buf.is_dirty() || buf.path.is_none() {
                continue;
            }
            if buf.read_only || buf.is_binary {
                if target_ids.is_some() && !is_auto_save {
                    let p = buf
                        .path
                        .clone()
                        .unwrap_or_else(|| PathBuf::from(&buf.title));
                    let reason = if buf.is_binary {
                        "Binary buffer is read-only — cannot save unsaved changes"
                    } else {
                        "Buffer is read-only — unlock it before saving or committing"
                    };
                    batch.errors.push((p, reason.to_string()));
                }
                continue;
            }
            if conflicted_ids.contains(&id) {
                if !is_auto_save {
                    let p = buf
                        .path
                        .clone()
                        .unwrap_or_else(|| PathBuf::from(&buf.title));
                    batch.errors.push((
                        p,
                        "File changed on disk externally — resolve conflict before saving"
                            .to_string(),
                    ));
                }
                continue;
            }
            if is_auto_save {
                if let Some(dismissed_snap) = self.dismissed_conflicts.get(&id) {
                    if buf.follow_tail && !buf.is_binary {
                        let still_missing = buf.is_tail_disk_missing()
                            && buf.path.as_deref().is_some_and(|p| {
                                matches!(std::fs::metadata(p), Err(e) if e.kind() == io::ErrorKind::NotFound)
                            });
                        if !still_missing && !buf.is_tail_disk_unreadable() {
                            buf.mark_tail_verify_needed();
                        }
                        continue;
                    }
                    if let Some(path) = buf.path.as_deref() {
                        if crate::validate_disk_snapshot(path, Some(dismissed_snap)).is_err() {
                            new_conflicts.push(id);
                        }
                    }
                    continue;
                }
            }
            if !should_save(buf) {
                continue;
            }
            if is_auto_save && buf.follow_tail && !buf.is_binary {
                if let Some(issue) = buf.tail_disk_issue().cloned() {
                    match issue {
                        TailDiskIssue::Missing => {
                            let still_missing = buf.path.as_deref().is_some_and(|p| {
                                matches!(std::fs::metadata(p), Err(e) if e.kind() == io::ErrorKind::NotFound)
                            });
                            if still_missing {
                                if !buf.tail_disk_issue_reported() {
                                    buf.mark_tail_disk_issue_reported();
                                    let p = buf
                                        .path
                                        .clone()
                                        .unwrap_or_else(|| PathBuf::from(&buf.title));
                                    batch.errors.push((p, issue.save_error_message()));
                                }
                                continue;
                            }
                            buf.clear_tail_disk_issue();
                            buf.mark_tail_verify_needed();
                            batch.deferred_tail.push(id);
                            continue;
                        }
                        TailDiskIssue::Unreadable(_) => {
                            if !buf.tail_disk_issue_reported() {
                                buf.mark_tail_disk_issue_reported();
                                let p = buf
                                    .path
                                    .clone()
                                    .unwrap_or_else(|| PathBuf::from(&buf.title));
                                batch.errors.push((p, issue.save_error_message()));
                            }
                            continue;
                        }
                    }
                }
                if buf.needs_tail_verification_for_autosave() {
                    buf.mark_tail_verify_needed();
                    batch.deferred_tail.push(id);
                    continue;
                }
            }
            let mut fallback = CaretSet::single(0);
            let carets = carets_map.get_mut(&id).unwrap_or(&mut fallback);
            if !is_auto_save && buf.follow_tail && buf.poll_tail_append() {
                carets.clamp(buf.len_chars());
            }
            let res = if is_auto_save {
                buf.save_auto(
                    cfg.trim_trailing_whitespace,
                    cfg.ensure_final_newline,
                    carets,
                )
            } else {
                buf.save(
                    cfg.trim_trailing_whitespace,
                    cfg.ensure_final_newline,
                    carets,
                )
            };
            match res {
                Ok(path) => batch.saved.push(SavedEvent {
                    buffer_id: id,
                    path,
                    label,
                }),
                Err(err) => {
                    if is_auto_save && is_pending_tail_bytes_error(&err) {
                        batch.deferred_tail.push(id);
                        continue;
                    }
                    if is_disk_conflict_error(&err) {
                        if is_auto_save && buf.follow_tail {
                            buf.mark_tail_verify_needed();
                            batch.deferred_tail.push(id);
                            continue;
                        }
                        new_conflicts.push(id);
                    }
                    let p = buf
                        .path
                        .clone()
                        .unwrap_or_else(|| PathBuf::from(&buf.title));
                    batch.errors.push((p, err.to_string()));
                }
            }
        }
        for cid in new_conflicts {
            self.queue_conflict_from_disk(cid);
        }
        for ev in &batch.saved {
            self.clear_conflict(ev.buffer_id);
        }
        batch
    }

    /// Saves only the specified dirty disk-backed writable non-binary buffers (e.g., files
    /// explicitly checked for commit), reporting errors for any dirty read-only/binary buffers
    /// in `ids` while leaving all other dirty drafts untouched in memory and on disk.
    pub fn save_buffers(
        &mut self,
        ids: &[BufferId],
        cfg: &AppConfig,
        carets_map: &mut HashMap<BufferId, CaretSet>,
        label: &'static str,
    ) -> SaveBatchResult {
        self.save_batch_filtered(Some(ids), cfg, carets_map, label, false, |_| true)
    }

    /// Auto-saves only the specified dirty disk-backed buffers (e.g., retrying a Follow Tail
    /// autosave after off-thread verification completes), deferring again if another disk write
    /// arrives concurrently.
    pub fn save_buffers_auto(
        &mut self,
        ids: &[BufferId],
        cfg: &AppConfig,
        carets_map: &mut HashMap<BufferId, CaretSet>,
        label: &'static str,
    ) -> SaveBatchResult {
        self.save_batch_filtered(Some(ids), cfg, carets_map, label, true, |_| true)
    }

    pub fn save_all(
        &mut self,
        cfg: &AppConfig,
        carets_map: &mut HashMap<BufferId, CaretSet>,
        label: &'static str,
    ) -> SaveBatchResult {
        self.save_batch_filtered(None, cfg, carets_map, label, false, |_| true)
    }

    /// Saves all dirty disk-backed buffers during focus-loss auto-save, protecting trailing
    /// whitespace on active caret lines and returning any per-file I/O errors.
    pub fn save_all_auto(
        &mut self,
        cfg: &AppConfig,
        carets_map: &mut HashMap<BufferId, CaretSet>,
        label: &'static str,
    ) -> SaveBatchResult {
        self.save_batch_filtered(None, cfg, carets_map, label, true, |_| true)
    }

    /// Periodic auto-save tick honoring `AppConfig::auto_save_idle_enabled` and `auto_save_idle_secs`.
    pub fn auto_save_tick(
        &mut self,
        cfg: &AppConfig,
        carets_map: &mut HashMap<BufferId, CaretSet>,
    ) -> SaveBatchResult {
        if !cfg.auto_save_idle_enabled {
            return SaveBatchResult::default();
        }
        let idle = Duration::from_secs(cfg.auto_save_idle_secs.max(1));
        let now = Instant::now();
        self.save_batch_filtered(None, cfg, carets_map, "Auto-Save", true, |buf| {
            buf.last_edit_time
                .is_some_and(|t| now.saturating_duration_since(t) >= idle)
        })
    }
}
