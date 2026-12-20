//! Workspace Virtual File System, MRU Recent Files, Closed Tabs stack, Auto-Save, and Disk Watcher.

mod save;
mod watch;

#[cfg(test)]
mod tests;

pub use save::{SaveBatchResult, SavedEvent};
pub use watch::BufferConflict;

#[cfg(test)]
use watch::{handle_fs_event, is_ignored_watch_path, is_ignored_watch_path_under};

use crate::buffer::{BufferId, DiskSnapshot, TextBuffer};
use crate::caret::CaretSet;
use crate::path_utils::{canonicalize_loose, remap_renamed_path};
use crossbeam_channel::{unbounded, Receiver, Sender};
use notify::RecommendedWatcher;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub(super) type FsWakeCallback = Arc<dyn Fn() + Send + Sync>;

pub struct WorkspaceVfs {
    next_id: u64,
    pub(super) buffers: HashMap<BufferId, TextBuffer>,
    pub(super) path_to_id: HashMap<PathBuf, BufferId>,
    recent_files: Vec<PathBuf>,
    closed_tabs: VecDeque<PathBuf>,
    pub(super) conflicts: Vec<BufferConflict>,
    pub(super) dismissed_conflicts: HashMap<BufferId, DiskSnapshot>,
    pub(super) _watcher: Option<RecommendedWatcher>,
    pub(super) fs_rx: Receiver<PathBuf>,
    pub(super) fs_tx: Sender<PathBuf>,
    pub(super) fs_wake: Arc<Mutex<Option<FsWakeCallback>>>,
    pub(super) watched_root: Option<PathBuf>,
}

impl Default for WorkspaceVfs {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceVfs {
    pub fn new() -> Self {
        let (fs_tx, fs_rx) = unbounded();
        Self {
            next_id: 1,
            buffers: HashMap::new(),
            path_to_id: HashMap::new(),
            recent_files: Vec::new(),
            closed_tabs: VecDeque::new(),
            conflicts: Vec::new(),
            dismissed_conflicts: HashMap::new(),
            _watcher: None,
            fs_rx,
            fs_tx,
            fs_wake: Arc::new(Mutex::new(None)),
            watched_root: None,
        }
    }

    pub fn new_untitled(&mut self, title: impl Into<String>, text: &str) -> BufferId {
        let id = BufferId(self.next_id);
        self.next_id += 1;
        let buf = TextBuffer::from_str(id, title, text);
        self.buffers.insert(id, buf);
        id
    }

    pub fn open_file(&mut self, path: &Path) -> io::Result<BufferId> {
        let canonical = canonicalize_loose(path);
        if let Some(&existing) = self.path_to_id.get(&canonical) {
            self.touch_recent(canonical);
            return Ok(existing);
        }
        let id = BufferId(self.next_id);
        self.next_id += 1;
        let mut buf = TextBuffer::from_file(id, &canonical)?;
        buf.path = Some(canonical.clone());
        self.buffers.insert(id, buf);
        self.path_to_id.insert(canonical.clone(), id);
        self.touch_recent(canonical);
        Ok(id)
    }

    /// Opens an existing file or creates an empty buffer bound to `path` if it does not exist yet
    /// on disk (without creating the file on disk until the user saves).
    pub fn open_or_new_file(&mut self, path: &Path) -> io::Result<BufferId> {
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else if let Ok(cwd) = std::env::current_dir() {
            cwd.join(path)
        } else {
            path.to_path_buf()
        };
        let canonical = canonicalize_loose(&resolved);
        if let Some(&existing) = self.path_to_id.get(&canonical) {
            self.touch_recent(canonical);
            return Ok(existing);
        }
        match self.open_file(&canonical) {
            Ok(id) => Ok(id),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let id = BufferId(self.next_id);
                self.next_id += 1;
                let buf = TextBuffer::new_for_path(id, &canonical);
                self.buffers.insert(id, buf);
                self.path_to_id.insert(canonical, id);
                Ok(id)
            }
            Err(e) => Err(e),
        }
    }

    pub fn get(&self, id: BufferId) -> Option<&TextBuffer> {
        self.buffers.get(&id)
    }

    pub fn get_mut(&mut self, id: BufferId) -> Option<&mut TextBuffer> {
        self.buffers.get_mut(&id)
    }

    pub fn id_for_path(&self, path: &Path) -> Option<BufferId> {
        let canonical = canonicalize_loose(path);
        self.path_to_id.get(&canonical).copied()
    }

    /// Looks up a buffer by an already-canonicalized path without issuing filesystem syscalls.
    pub fn id_for_canonical_path(&self, canon: &Path) -> Option<BufferId> {
        self.path_to_id.get(canon).copied()
    }

    /// Returns the currently watched project root directory, if a watcher is active.
    pub fn watched_root(&self) -> Option<&Path> {
        self.watched_root.as_deref()
    }

    pub fn all_ids(&self) -> Vec<BufferId> {
        self.buffers.keys().copied().collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&BufferId, &TextBuffer)> {
        self.buffers.iter()
    }

    /// Evicts a buffer from the VFS (typically after its last tab is closed), releasing memory
    /// and cleaning up path mappings and pending disk conflicts.
    pub fn remove_buffer(&mut self, id: BufferId) -> Option<TextBuffer> {
        let removed = self.buffers.remove(&id);
        self.path_to_id.retain(|_, &mut bid| bid != id);
        self.conflicts.retain(|c| c.buffer_id != id);
        self.dismissed_conflicts.remove(&id);
        removed
    }

    pub fn record_closed_path(&mut self, path: PathBuf) {
        self.closed_tabs.retain(|p| p != &path);
        self.closed_tabs.push_back(path);
        if self.closed_tabs.len() > 50 {
            self.closed_tabs.pop_front();
        }
    }

    pub fn pop_closed_tab(&mut self) -> Option<PathBuf> {
        self.closed_tabs.pop_back()
    }

    pub fn has_closed_tabs(&self) -> bool {
        !self.closed_tabs.is_empty()
    }

    pub fn touch_recent(&mut self, path: PathBuf) {
        self.recent_files.retain(|p| p != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(100);
    }

    pub fn recent_files(&self) -> &[PathBuf] {
        &self.recent_files
    }

    pub fn rename_path(&mut self, old_path: &Path, new_path: &Path) {
        let old_c = canonicalize_loose(old_path);
        let new_c = canonicalize_loose(new_path);

        let moved_entries: Vec<(PathBuf, PathBuf, BufferId)> = self
            .path_to_id
            .iter()
            .filter_map(|(path, &id)| {
                remap_renamed_path(path, &old_c, &new_c).map(|mapped| (path.clone(), mapped, id))
            })
            .collect();
        for (old_entry, _, _) in &moved_entries {
            self.path_to_id.remove(old_entry);
        }
        for (_, new_entry, id) in moved_entries {
            if let Some(displaced_id) = self.path_to_id.insert(new_entry.clone(), id) {
                if displaced_id != id {
                    let remove_clean = self
                        .buffers
                        .get(&displaced_id)
                        .is_some_and(|b| !b.is_dirty());
                    if remove_clean {
                        self.buffers.remove(&displaced_id);
                    } else if let Some(displaced_buf) = self.buffers.get_mut(&displaced_id) {
                        displaced_buf.path = None;
                        displaced_buf.title = format!("{} (Displaced)", displaced_buf.title);
                    }
                    self.conflicts.retain(|c| c.buffer_id != displaced_id);
                    self.dismissed_conflicts.remove(&displaced_id);
                }
            }
            if let Some(buf) = self.buffers.get_mut(&id) {
                buf.path = Some(new_entry.clone());
                buf.title = new_entry
                    .file_name()
                    .map_or_else(|| buf.title.clone(), |s| s.to_string_lossy().into_owned());
                let ec = crate::editorconfig::EditorConfigProps::resolve_for_file(&new_entry);
                buf.editorconfig_active = ec.is_some();
                buf.editorconfig_props = ec;
            }
        }

        let mut seen_recent = Vec::with_capacity(self.recent_files.len());
        for r in self.recent_files.drain(..) {
            let mapped = remap_renamed_path(&r, &old_c, &new_c).unwrap_or(r);
            if !seen_recent.contains(&mapped) {
                seen_recent.push(mapped);
            }
        }
        self.recent_files = seen_recent;
        for c in &mut self.closed_tabs {
            if let Some(mapped) = remap_renamed_path(c, &old_c, &new_c) {
                *c = mapped;
            }
        }
        for conf in &mut self.conflicts {
            if let Some(mapped) = remap_renamed_path(&conf.path, &old_c, &new_c) {
                conf.path = mapped;
            }
        }
    }

    pub fn reload_all_from_disk(&mut self, carets_map: &mut HashMap<BufferId, CaretSet>) -> usize {
        let mut reloaded_ids = Vec::new();
        for (&id, buf) in &mut self.buffers {
            if buf.path.is_some() && !buf.is_dirty() {
                let mut fallback = CaretSet::single(0);
                let carets = carets_map.get_mut(&id).unwrap_or(&mut fallback);
                if buf.reload_from_disk(carets).is_ok() {
                    reloaded_ids.push(id);
                }
            }
        }
        for id in &reloaded_ids {
            self.clear_conflict(*id);
        }
        reloaded_ids.len()
    }
}
