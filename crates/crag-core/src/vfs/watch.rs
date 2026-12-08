//! Filesystem watching, external-change polling, and disk-conflict tracking.

use super::WorkspaceVfs;
use crate::buffer::{normalize_to_lf, BufferId, DiskSnapshot, FileEncoding, TailPollRequest};
use crate::caret::CaretSet;
use crate::path_utils::canonicalize_loose;
use crossbeam_channel::Sender;
#[cfg(not(any(windows, target_os = "macos")))]
use notify::RecommendedWatcher;
use notify::{Event, EventKind, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct BufferConflict {
    pub buffer_id: BufferId,
    pub path: PathBuf,
    pub disk_text: String,
    pub disk_snapshot: DiskSnapshot,
}

impl WorkspaceVfs {
    /// Registers a wake callback invoked from the background filesystem watcher thread
    /// whenever a non-ignored file event arrives (e.g., to call `egui::Context::request_repaint`).
    pub fn set_fs_wake_callback(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut guard) = self.fs_wake.lock() {
            *guard = Some(wake);
        }
    }

    /// Returns `true` when filesystem watcher events are waiting to be drained.
    pub fn has_pending_fs_events(&self) -> bool {
        !self.fs_rx.is_empty()
    }

    /// Enqueues a filesystem change notification for `path` through the watcher channel.
    pub fn notify_fs_path_changed(&self, path: PathBuf) {
        let _ = self.fs_tx.send(path);
    }

    pub fn watch_root(&mut self, root: &Path) {
        if self.watched_root.as_deref() == Some(root) {
            return;
        }
        let tx = self.fs_tx.clone();
        let wake = Arc::clone(&self.fs_wake);
        let root_owned = root.to_path_buf();
        let root_canon = canonicalize_loose(root);
        let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            if handle_fs_event_under(res, &tx, Some((&root_owned, &root_canon))) {
                let cb = wake.lock().ok().and_then(|g| g.clone());
                if let Some(f) = cb {
                    f();
                }
            }
        });
        if let Ok(mut w) = watcher {
            #[cfg(any(windows, target_os = "macos"))]
            let watched_ok = w.watch(root, RecursiveMode::Recursive).is_ok();
            #[cfg(not(any(windows, target_os = "macos")))]
            let watched_ok = watch_non_ignored_dirs(&mut w, root);
            if watched_ok {
                self._watcher = Some(w);
                self.watched_root = Some(root.to_path_buf());
                return;
            }
        }
        self._watcher = None;
        self.watched_root = None;
    }

    pub fn unwatch_root(&mut self) {
        self._watcher = None;
        self.watched_root = None;
    }

    pub fn has_conflict(&self, id: BufferId) -> bool {
        self.conflicts.iter().any(|c| c.buffer_id == id)
    }

    pub fn has_dismissed_conflict(&self, id: BufferId) -> bool {
        self.dismissed_conflicts.contains_key(&id)
    }

    /// Captures a Follow Tail poll request for `id` without touching the filesystem,
    /// attaching any dismissed-conflict snapshot so off-thread verification handles it.
    pub fn prepare_tail_poll(&mut self, id: BufferId) -> Option<TailPollRequest> {
        let mut req = self.buffers.get_mut(&id)?.prepare_tail_poll()?;
        req.dismissed_conflict = self.dismissed_conflicts.get(&id).cloned();
        Some(req)
    }

    /// Updates a dismissed conflict's cached mtime after an off-thread check confirms unchanged content.
    pub fn refresh_dismissed_conflict_mtime(
        &mut self,
        id: BufferId,
        expected: &DiskSnapshot,
        new_mtime: Option<SystemTime>,
    ) {
        if let Some(snap) = self.dismissed_conflicts.get_mut(&id) {
            if snap.matches_current(expected) {
                snap.mtime = new_mtime;
            }
        }
    }

    pub fn conflict_for(&self, id: BufferId) -> Option<&BufferConflict> {
        self.conflicts.iter().find(|c| c.buffer_id == id)
    }

    fn upsert_conflict_from_disk_bytes(
        &mut self,
        id: BufferId,
        path: PathBuf,
        disk_bytes: &[u8],
        disk_snapshot: DiskSnapshot,
    ) {
        let Some((exact_bytes_match, disk_text)) = self.buffers.get(&id).map(|buf| {
            let fallback_enc = buf
                .editorconfig_props
                .as_ref()
                .and_then(|p| p.charset)
                .or(Some(buf.encoding));
            let (disk_text, _) = FileEncoding::decode_with_fallback(disk_bytes, fallback_enc);
            let normalized_disk = normalize_to_lf(&disk_text);
            let exact_bytes_match = buf.rope == normalized_disk.as_ref()
                && !buf.had_decode_errors
                && buf.serialize_bytes() == disk_bytes;
            (exact_bytes_match, disk_text)
        }) else {
            return;
        };

        self.dismissed_conflicts.remove(&id);
        if exact_bytes_match {
            self.conflicts.retain(|c| c.buffer_id != id);
            if let Some(buf) = self.buffers.get_mut(&id) {
                buf.set_disk_snapshot(Some(disk_snapshot));
            }
            return;
        }
        if let Some(existing) = self.conflicts.iter_mut().find(|c| c.buffer_id == id) {
            existing.path = path;
            existing.disk_text = disk_text;
            existing.disk_snapshot = disk_snapshot;
        } else {
            self.conflicts.push(BufferConflict {
                buffer_id: id,
                path,
                disk_text,
                disk_snapshot,
            });
        }
    }

    pub fn queue_conflict_from_disk(&mut self, id: BufferId) -> Option<DiskSnapshot> {
        let path = self.buffers.get(&id)?.path.clone()?;
        let meta = std::fs::metadata(&path).ok();
        let disk_bytes = std::fs::read(&path).ok()?;
        let disk_snapshot = DiskSnapshot::from_bytes_and_meta(&disk_bytes, meta.as_ref());
        self.upsert_conflict_from_disk_bytes(id, path, &disk_bytes, disk_snapshot.clone());
        Some(disk_snapshot)
    }

    /// Records a disk conflict from already-read bytes and snapshot (e.g. captured off the UI thread),
    /// respecting previously dismissed snapshots.
    pub fn queue_conflict_from_disk_bytes(
        &mut self,
        id: BufferId,
        path: PathBuf,
        disk_bytes: &[u8],
        disk_snapshot: DiskSnapshot,
    ) {
        if self
            .dismissed_conflicts
            .get(&id)
            .is_some_and(|dismissed| dismissed.matches_current(&disk_snapshot))
        {
            return;
        }
        self.upsert_conflict_from_disk_bytes(id, path, disk_bytes, disk_snapshot);
    }

    /// Records a disk conflict from already-decoded text and snapshot captured off the UI thread
    /// (e.g. when a Follow Tail reload arrives after the user edited the buffer dirty),
    /// respecting previously dismissed snapshots without touching disk.
    pub fn queue_conflict_from_disk_text(
        &mut self,
        id: BufferId,
        path: PathBuf,
        disk_text: String,
        disk_snapshot: DiskSnapshot,
    ) {
        if self
            .dismissed_conflicts
            .get(&id)
            .is_some_and(|dismissed| dismissed.matches_current(&disk_snapshot))
        {
            return;
        }
        let Some(exact_bytes_match) = self.buffers.get(&id).map(|buf| {
            let normalized_disk = normalize_to_lf(&disk_text);
            if buf.rope != normalized_disk.as_ref() || buf.had_decode_errors {
                return false;
            }
            let mem_bytes = buf.serialize_bytes();
            DiskSnapshot::from_bytes_and_meta(&mem_bytes, None).matches_current(&disk_snapshot)
        }) else {
            return;
        };

        self.dismissed_conflicts.remove(&id);
        if exact_bytes_match {
            self.conflicts.retain(|c| c.buffer_id != id);
            if let Some(buf) = self.buffers.get_mut(&id) {
                buf.set_disk_snapshot(Some(disk_snapshot));
            }
            return;
        }
        if let Some(existing) = self.conflicts.iter_mut().find(|c| c.buffer_id == id) {
            existing.path = path;
            existing.disk_text = disk_text;
            existing.disk_snapshot = disk_snapshot;
        } else {
            self.conflicts.push(BufferConflict {
                buffer_id: id,
                path,
                disk_text,
                disk_snapshot,
            });
        }
    }

    /// Drains filesystem watcher events and checks open disk-backed buffers for external changes:
    /// auto-reloads clean buffers and queues conflicts for dirty ones.
    pub fn poll_external_changes(
        &mut self,
        carets_map: &mut HashMap<BufferId, CaretSet>,
    ) -> Vec<BufferId> {
        self.poll_external_changes_skipping(carets_map, &HashSet::new())
    }

    /// Same as [`Self::poll_external_changes`], while skipping synchronous disk reads/hashes for
    /// buffer IDs in `skip_ids` (such as Follow Tail buffers polled on a background worker).
    pub fn poll_external_changes_skipping(
        &mut self,
        carets_map: &mut HashMap<BufferId, CaretSet>,
        skip_ids: &HashSet<BufferId>,
    ) -> Vec<BufferId> {
        let mut watcher_paths = HashSet::new();
        let mut changed_set = HashSet::new();
        let mut changed_paths = Vec::new();
        while let Ok(p) = self.fs_rx.try_recv() {
            let c = canonicalize_loose(&p);
            if let Some(&id) = self.path_to_id.get(&c) {
                if skip_ids.contains(&id) {
                    if let Some(buf) = self.buffers.get_mut(&id) {
                        buf.mark_tail_verify_needed();
                    }
                    continue;
                }
            }
            watcher_paths.insert(c.clone());
            if changed_set.insert(c.clone()) {
                changed_paths.push(c);
            }
        }
        // Also inspect open disk-backed buffers directly so external edits outside the watched
        // root (or delayed/coalesced OS watcher notifications) are detected reliably while idle.
        for buf in self.buffers.values() {
            if skip_ids.contains(&buf.id) {
                continue;
            }
            let Some(path) = buf.path.as_ref() else {
                continue;
            };
            if changed_set.contains(path) {
                continue;
            }
            if let Ok(meta) = std::fs::metadata(path) {
                let disk_mtime = meta.modified().ok();
                let disk_len = meta.len();
                let unchanged = disk_mtime.is_some()
                    && disk_mtime == buf.disk_mtime
                    && disk_len == buf.disk_len;
                if !unchanged && changed_set.insert(path.clone()) {
                    changed_paths.push(path.clone());
                }
            }
        }
        let mut reloaded = Vec::new();
        for path in changed_paths {
            let Some(&id) = self.path_to_id.get(&path) else {
                continue;
            };
            if skip_ids.contains(&id) {
                continue;
            }
            let from_watcher = watcher_paths.contains(&path);
            let meta = std::fs::metadata(&path).ok();
            let disk_mtime = meta.as_ref().and_then(|m| m.modified().ok());
            let disk_len = meta.as_ref().map(std::fs::Metadata::len);

            let is_dirty = {
                let Some(buf) = self.buffers.get_mut(&id) else {
                    continue;
                };
                if !from_watcher
                    && disk_mtime.is_some()
                    && disk_mtime == buf.disk_mtime
                    && disk_len == Some(buf.disk_len)
                {
                    continue;
                }
                if let Some(ref expected_snap) = buf.disk_snapshot {
                    if let Ok(Some(cur_snap)) = DiskSnapshot::capture_from_path(&path) {
                        if expected_snap.matches_current(&cur_snap) {
                            buf.disk_mtime = cur_snap.mtime;
                            buf.disk_len = cur_snap.len;
                            self.dismissed_conflicts.remove(&id);
                            continue;
                        }
                        if buf.follow_tail && buf.matches_pending_tail_snapshot(&cur_snap) {
                            continue;
                        }
                        if self
                            .dismissed_conflicts
                            .get(&id)
                            .is_some_and(|dismissed| dismissed.matches_current(&cur_snap))
                        {
                            continue;
                        }
                    }
                }
                buf.is_dirty()
            };

            if !is_dirty {
                let mut fallback = CaretSet::single(0);
                let carets = carets_map.get_mut(&id).unwrap_or(&mut fallback);
                if self
                    .buffers
                    .get_mut(&id)
                    .is_some_and(|buf| buf.reload_from_disk(carets).is_ok())
                {
                    self.clear_conflict(id);
                    reloaded.push(id);
                }
            } else if let Ok(disk_bytes) = std::fs::read(&path) {
                let cur_snap = DiskSnapshot::from_bytes_and_meta(&disk_bytes, meta.as_ref());
                if self
                    .dismissed_conflicts
                    .get(&id)
                    .is_some_and(|dismissed| dismissed.matches_current(&cur_snap))
                {
                    continue;
                }
                self.upsert_conflict_from_disk_bytes(id, path, &disk_bytes, cur_snap);
            }
        }
        reloaded
    }

    pub fn conflicts(&self) -> &[BufferConflict] {
        &self.conflicts
    }

    /// Dismisses the conflict banner ("Keep Memory") while leaving `buf.disk_snapshot` at the
    /// pre-conflict baseline so auto-save and ordinary Save still require explicit overwrite approval.
    pub fn dismiss_conflict(&mut self, id: BufferId) {
        let mut removed_snap = None;
        self.conflicts.retain(|c| {
            if c.buffer_id == id {
                removed_snap = Some(c.disk_snapshot.clone());
                false
            } else {
                true
            }
        });
        if let Some(snap) = removed_snap.or_else(|| {
            self.buffers
                .get(&id)
                .and_then(|buf| buf.path.as_ref())
                .and_then(|path| DiskSnapshot::capture_from_path(path).ok().flatten())
        }) {
            self.dismissed_conflicts.insert(id, snap);
        }
    }

    /// Clears queued and dismissed conflict state after disk state has been reloaded or overwritten.
    pub fn clear_conflict(&mut self, id: BufferId) {
        self.conflicts.retain(|c| c.buffer_id != id);
        self.dismissed_conflicts.remove(&id);
    }
}

/// Returns `true` if any component of `path` belongs to `.git`, `target`, or `node_modules`.
pub(crate) fn is_ignored_watch_path(path: &Path) -> bool {
    path.components().any(|comp| {
        if let Component::Normal(seg) = comp {
            let s = seg.to_string_lossy();
            s.eq_ignore_ascii_case(".git")
                || s.eq_ignore_ascii_case("target")
                || s.eq_ignore_ascii_case("node_modules")
        } else {
            false
        }
    })
}

/// Checks ignore rules relative to `root` when `path` is inside `root`, so ancestor directories
/// named `target` or `node_modules` above `root` never suppress workspace notifications.
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
pub(crate) fn is_ignored_watch_path_under(root: Option<&Path>, path: &Path) -> bool {
    is_ignored_watch_path_with_roots(root.map(|r| (r, r)), path)
}

/// Checks ignore rules against either the raw watched root or its canonicalized form
/// (e.g., `/var` vs `/private/var` or symlinked workspace roots).
pub(super) fn is_ignored_watch_path_with_roots(roots: Option<(&Path, &Path)>, path: &Path) -> bool {
    let check_path = roots
        .and_then(|(raw, canon)| {
            path.strip_prefix(canon)
                .or_else(|_| path.strip_prefix(raw))
                .ok()
        })
        .unwrap_or(path);
    is_ignored_watch_path(check_path)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn watch_non_ignored_dirs(watcher: &mut RecommendedWatcher, root: &Path) -> bool {
    const MAX_WATCH_DIRS: usize = 4096;
    if watcher.watch(root, RecursiveMode::NonRecursive).is_err() {
        return false;
    }
    let mut stack = vec![root.to_path_buf()];
    let mut watched = 1usize;
    while let Some(dir) = stack.pop() {
        if watched >= MAX_WATCH_DIRS {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            // Use `entry.file_type()` (non-following lstat) so symlink directory loops never
            // exhaust `MAX_WATCH_DIRS` or starve real workspace directories.
            if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                let p = entry.path();
                if !is_ignored_watch_path_under(Some(root), &p)
                    && watcher.watch(&p, RecursiveMode::NonRecursive).is_ok()
                {
                    watched += 1;
                    stack.push(p);
                }
            }
        }
    }
    true
}

#[cfg(test)]
pub(super) fn handle_fs_event(res: notify::Result<Event>, tx: &Sender<PathBuf>) -> bool {
    handle_fs_event_under(res, tx, None)
}

pub(super) fn handle_fs_event_under(
    res: notify::Result<Event>,
    tx: &Sender<PathBuf>,
    roots: Option<(&Path, &Path)>,
) -> bool {
    let mut forwarded = false;
    if let Ok(ev) = res {
        if matches!(ev.kind, EventKind::Modify(_) | EventKind::Create(_)) {
            for p in ev.paths {
                if !is_ignored_watch_path_with_roots(roots, &p) && tx.send(p).is_ok() {
                    forwarded = true;
                }
            }
        }
    }
    forwarded
}
