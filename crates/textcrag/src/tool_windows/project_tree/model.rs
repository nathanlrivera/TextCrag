//! Pure tree model for the `Project` panel: cached canonical paths, directory listing cache,
//! memoized quick-filter directory matching, compact single-child folder collapsing,
//! flat visible-row builder, keyboard navigation transitions, and file-op path helpers.

use crate::widgets::quick_filter::QuickFilterState;
use crag_core::canonicalize_loose;
use crag_syntax::LanguageId;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const DIR_CACHE_TTL: Duration = Duration::from_millis(500);
const MAX_TREE_DEPTH: usize = 12;
const MAX_COMPACT_HOPS: usize = 4;

#[derive(Debug, Clone)]
pub(crate) struct CachedDirEntry {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) is_dir: bool,
}

/// Flattened visible row produced by [`TreeModel::build_visible_rows`].
#[derive(Debug, Clone)]
pub(crate) struct TreeRow {
    pub(crate) path: PathBuf,
    pub(crate) label: String,
    pub(crate) depth: usize,
    pub(crate) is_dir: bool,
    pub(crate) is_open: bool,
    pub(crate) lang: Option<LanguageId>,
}

/// Pure keyboard navigation keys handled by [`TreeModel::apply_nav_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TreeNavKey {
    ArrowDown,
    ArrowUp,
    ArrowRight,
    ArrowLeft,
    Enter,
}

/// Result of applying a keyboard navigation transition on [`TreeModel`].
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct TreeNavOutcome {
    pub(crate) nav_scroll_needed: bool,
    pub(crate) open_file: Option<PathBuf>,
    pub(crate) focus_editor: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VisibleRowsCacheKey {
    cache_generation: u64,
    canon_root: PathBuf,
    expanded_len: usize,
    expanded_hash: u64,
    compact_dirs: bool,
    sort_by_type: bool,
    filter_query: String,
}

fn hash_path_set(paths: &HashSet<PathBuf>) -> u64 {
    let mut acc = 0u64;
    for p in paths {
        let mut h = DefaultHasher::new();
        p.hash(&mut h);
        let x = h.finish();
        acc = acc.wrapping_add(x ^ x.rotate_left(17));
    }
    acc
}

/// Pure, UI-independent tree cache, filter memoizer, flat-row builder, and navigation model.
#[derive(Debug, Default)]
pub(crate) struct TreeModel {
    dir_cache: HashMap<PathBuf, Arc<[CachedDirEntry]>>,
    canon_cache: HashMap<PathBuf, PathBuf>,
    last_dir_scan: Option<Instant>,
    last_raw_root: Option<PathBuf>,
    last_cached_root: Option<PathBuf>,
    last_sort_by_type: bool,
    cache_generation: u64,
    filter_memo_gen: u64,
    filter_memo_query: String,
    filter_match_memo: HashMap<PathBuf, bool>,
    visible_rows_key: Option<VisibleRowsCacheKey>,
    visible_rows: Vec<TreeRow>,
    any_visible_match: bool,
}

pub(crate) fn file_name_lossy(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

pub(crate) fn is_ignored_dir_name(name: &str) -> bool {
    matches!(name, ".git" | "target" | "node_modules")
}

/// Canonicalizes `path` while preserving the final path component when `path` itself is a symlink
/// (canonicalizing only its parent directory), so delete/rename/move operate on the symlink itself.
pub(crate) fn canonicalize_preserving_symlink_leaf(path: &Path) -> PathBuf {
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
            if !parent.as_os_str().is_empty() {
                return canonicalize_loose(parent).join(name);
            }
        }
        return path.to_path_buf();
    }
    canonicalize_loose(path)
}

pub(crate) const MAX_EXPAND_SUBTREE_DIRS: usize = 256;

pub(crate) fn delete_shortcut_label(is_macos: bool) -> &'static str {
    if is_macos {
        "⌫"
    } else {
        "Delete"
    }
}

/// Recursively copies directory `src` into non-existing directory `dst`, rejecting self-nested
/// destinations and skipping recursive symlink traversal.
pub(crate) fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    let src_c = canonicalize_loose(src);
    let dst_c = canonicalize_loose(dst);
    if dst_c == src_c || dst_c.starts_with(&src_c) {
        return Err("Cannot copy a directory into itself".to_string());
    }
    fs::create_dir_all(dst).map_err(|e| format!("Copy failed: {e}"))?;
    let rd = fs::read_dir(src).map_err(|e| format!("Copy failed: {e}"))?;
    for entry in rd {
        let entry = entry.map_err(|e| format!("Copy failed: {e}"))?;
        let child_src = entry.path();
        let child_dst = dst.join(entry.file_name());
        let meta = fs::symlink_metadata(&child_src).map_err(|e| format!("Copy failed: {e}"))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.file_type().is_dir() {
            copy_dir_recursive(&child_src, &child_dst)?;
        } else {
            fs::copy(&child_src, &child_dst).map_err(|e| format!("Copy failed: {e}"))?;
        }
    }
    Ok(())
}

/// Deletes a single file, directory, or symlink without following symlinks.
pub(crate) fn delete_single_path(target: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(target) {
        Ok(meta) if meta.file_type().is_symlink() => {
            fs::remove_file(target).or_else(|_| fs::remove_dir(target))
        }
        Ok(meta) if meta.file_type().is_dir() => fs::remove_dir_all(target),
        Ok(_) => fs::remove_file(target),
        Err(err) => Err(err),
    }
}

/// Validates that `target` does not already exist on disk before a create/rename/copy/move.
pub(crate) fn validate_non_existing_target(target: &Path) -> Result<(), String> {
    if fs::symlink_metadata(target).is_ok() {
        Err(format!("Target already exists: {}", target.display()))
    } else {
        Ok(())
    }
}

/// Re-expresses `path` under `project_root` when both share the same canonical prefix.
pub(crate) fn normalize_tree_path(path: &Path, project_root: Option<&Path>) -> PathBuf {
    if let Some(root) = project_root {
        let root_c = canonicalize_loose(root);
        let path_c = canonicalize_preserving_symlink_leaf(path);
        if let Ok(rel) = path_c.strip_prefix(&root_c) {
            return if rel.as_os_str().is_empty() {
                root.to_path_buf()
            } else {
                root.join(rel)
            };
        }
    }
    path.to_path_buf()
}

/// Remaps an existing expanded/selected tree entry when `old_path` is renamed or moved to `dest_norm`.
pub(crate) fn remap_tree_path(
    entry: &Path,
    old_path: &Path,
    old_c: &Path,
    dest_norm: &Path,
) -> Option<PathBuf> {
    if entry == old_path {
        return Some(dest_norm.to_path_buf());
    }
    if let Ok(rel) = entry.strip_prefix(old_path) {
        return Some(dest_norm.join(rel));
    }
    let entry_c = canonicalize_loose(entry);
    if entry_c == old_c {
        return Some(dest_norm.to_path_buf());
    }
    entry_c
        .strip_prefix(old_c)
        .ok()
        .map(|rel| dest_norm.join(rel))
}

impl TreeModel {
    /// Clears all directory, canonicalization, and quick-filter caches.
    pub(crate) fn invalidate(&mut self) {
        self.dir_cache.clear();
        self.canon_cache.clear();
        self.filter_match_memo.clear();
        self.visible_rows_key = None;
        self.last_dir_scan = None;
        self.cache_generation = self.cache_generation.wrapping_add(1);
    }

    /// Synchronizes cache TTL / root / sort mode and returns the cached canonical `project_root`.
    pub(crate) fn sync_cache(
        &mut self,
        raw_root: Option<&Path>,
        sort_by_type: bool,
    ) -> Option<PathBuf> {
        let expired = self
            .last_dir_scan
            .is_none_or(|t| t.elapsed() >= DIR_CACHE_TTL);
        if self.last_raw_root.as_deref() != raw_root
            || self.last_sort_by_type != sort_by_type
            || expired
        {
            self.dir_cache.clear();
            self.canon_cache.clear();
            self.filter_match_memo.clear();
            self.visible_rows_key = None;
            self.cache_generation = self.cache_generation.wrapping_add(1);
            self.last_dir_scan = Some(Instant::now());
            self.last_raw_root = raw_root.map(Path::to_path_buf);
            self.last_cached_root = raw_root.map(|r| self.canonicalize_cached(r));
            self.last_sort_by_type = sort_by_type;
        }
        self.last_cached_root.clone()
    }

    /// Returns a cached canonicalized path for `path`, preserving a symlink leaf without resolving
    /// through it to an external target, avoiding repeated OS syscalls within a cache epoch.
    pub(crate) fn canonicalize_cached(&mut self, path: &Path) -> PathBuf {
        if let Some(hit) = self.canon_cache.get(path) {
            return hit.clone();
        }
        let canon = canonicalize_preserving_symlink_leaf(path);
        self.canon_cache.insert(path.to_path_buf(), canon.clone());
        if canon != path {
            self.canon_cache.insert(canon.clone(), canon.clone());
        }
        canon
    }

    /// Returns a canonicalized set for any path collection using the per-epoch cache.
    pub(crate) fn canonicalize_set<'a>(
        &mut self,
        paths: impl IntoIterator<Item = &'a PathBuf>,
    ) -> HashSet<PathBuf> {
        paths
            .into_iter()
            .map(|p| self.canonicalize_cached(p))
            .collect()
    }

    pub(crate) fn visible_rows(&self) -> &[TreeRow] {
        &self.visible_rows
    }

    pub(crate) fn any_visible_match(&self) -> bool {
        self.any_visible_match
    }

    pub(crate) fn clear_visible_rows(&mut self) {
        self.visible_rows.clear();
        self.visible_rows_key = None;
        self.any_visible_match = false;
    }

    pub(crate) fn read_dir_cached(
        &mut self,
        canon_dir: &Path,
        sort_by_type: bool,
    ) -> Arc<[CachedDirEntry]> {
        if let Some(cached) = self.dir_cache.get(canon_dir) {
            return Arc::clone(cached);
        }
        let Ok(rd) = fs::read_dir(canon_dir) else {
            return Arc::from([]);
        };
        let mut entries: Vec<CachedDirEntry> = Vec::new();
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_ignored_dir_name(&name) {
                continue;
            }
            let ft = entry.file_type().ok();
            let is_symlink = ft.as_ref().is_some_and(fs::FileType::is_symlink);
            let (path, is_dir) = if is_symlink {
                (canon_dir.join(entry.file_name()), false)
            } else {
                (
                    canonicalize_loose(&entry.path()),
                    ft.is_some_and(|t| t.is_dir()),
                )
            };
            self.canon_cache.insert(path.clone(), path.clone());
            entries.push(CachedDirEntry { path, name, is_dir });
        }

        entries.sort_by(|a, b| {
            b.is_dir.cmp(&a.is_dir).then_with(|| {
                if sort_by_type {
                    a.path
                        .extension()
                        .cmp(&b.path.extension())
                        .then_with(|| a.path.cmp(&b.path))
                } else {
                    a.name
                        .bytes()
                        .map(|byte| byte.to_ascii_lowercase())
                        .cmp(b.name.bytes().map(|byte| byte.to_ascii_lowercase()))
                }
            })
        });

        let arc: Arc<[CachedDirEntry]> = Arc::from(entries);
        self.dir_cache
            .insert(canon_dir.to_path_buf(), Arc::clone(&arc));
        arc
    }

    /// Memoized recursive quick-filter probe keyed by `(cache_generation, query)`.
    pub(crate) fn dir_has_quick_filter_match(
        &mut self,
        canon_dir: &Path,
        depth: usize,
        sort_by_type: bool,
        quick_filter: &QuickFilterState,
    ) -> bool {
        if depth > MAX_TREE_DEPTH {
            return false;
        }
        let query = quick_filter.query.as_str();
        if self.filter_memo_gen != self.cache_generation || self.filter_memo_query != query {
            self.filter_match_memo.clear();
            self.filter_memo_gen = self.cache_generation;
            self.filter_memo_query.clear();
            self.filter_memo_query.push_str(query);
        }
        if let Some(&cached) = self.filter_match_memo.get(canon_dir) {
            return cached;
        }

        let entries = self.read_dir_cached(canon_dir, sort_by_type);
        let mut found = false;
        for entry in entries.iter() {
            if entry.is_dir {
                if quick_filter.matches_item(&entry.name)
                    || self.dir_has_quick_filter_match(
                        &entry.path,
                        depth + 1,
                        sort_by_type,
                        quick_filter,
                    )
                {
                    found = true;
                    break;
                }
            } else if quick_filter.matches_item(&entry.name) {
                found = true;
                break;
            }
        }
        self.filter_match_memo
            .insert(canon_dir.to_path_buf(), found);
        found
    }

    /// Collapses up to 4 single-child directory chains (`src/main/java`) when `compact_dirs` is enabled.
    pub(crate) fn collapse_compact_dir(
        &mut self,
        canon_dir: &Path,
        depth: usize,
        compact_dirs: bool,
        sort_by_type: bool,
    ) -> (PathBuf, String) {
        let mut display_dir = canon_dir.to_path_buf();
        let mut label = canon_dir.file_name().map_or_else(
            || canon_dir.to_string_lossy().into_owned(),
            |s| s.to_string_lossy().into_owned(),
        );
        if compact_dirs && depth > 0 {
            for _ in 0..MAX_COMPACT_HOPS {
                let children = self.read_dir_cached(&display_dir, sort_by_type);
                if children.len() == 1 && children[0].is_dir {
                    label.push('/');
                    label.push_str(&children[0].name);
                    display_dir.clone_from(&children[0].path);
                } else {
                    break;
                }
            }
        }
        (display_dir, label)
    }

    /// Rebuilds the flat visible row list for `canon_root`, returning early on steady-state cache hits.
    pub(crate) fn build_visible_rows(
        &mut self,
        canon_root: &Path,
        expanded: &HashSet<PathBuf>,
        compact_dirs: bool,
        sort_by_type: bool,
        quick_filter: &QuickFilterState,
    ) {
        let canon_expanded = self.canonicalize_set(expanded);
        let key = VisibleRowsCacheKey {
            cache_generation: self.cache_generation,
            canon_root: canon_root.to_path_buf(),
            expanded_len: canon_expanded.len(),
            expanded_hash: hash_path_set(&canon_expanded),
            compact_dirs,
            sort_by_type,
            filter_query: quick_filter.query.clone(),
        };
        if self.visible_rows_key.as_ref() == Some(&key) {
            return;
        }
        self.visible_rows.clear();
        self.any_visible_match = false;
        self.collect_dir_rows(
            canon_root,
            0,
            &canon_expanded,
            compact_dirs,
            sort_by_type,
            quick_filter,
        );
        self.visible_rows_key = Some(key);
    }

    fn collect_dir_rows(
        &mut self,
        canon_dir: &Path,
        depth: usize,
        canon_expanded: &HashSet<PathBuf>,
        compact_dirs: bool,
        sort_by_type: bool,
        quick_filter: &QuickFilterState,
    ) {
        let (display_dir, label) =
            self.collapse_compact_dir(canon_dir, depth, compact_dirs, sort_by_type);
        let filter_active = quick_filter.is_active();

        if filter_active && depth > 0 {
            let self_matches = quick_filter.matches_item(&label);
            if !self_matches
                && !self.dir_has_quick_filter_match(&display_dir, depth, sort_by_type, quick_filter)
            {
                return;
            }
            if self_matches {
                self.any_visible_match = true;
            }
        }

        let is_open = canon_expanded.contains(&display_dir) || filter_active;
        self.visible_rows.push(TreeRow {
            path: display_dir.clone(),
            label,
            depth,
            is_dir: true,
            is_open,
            lang: None,
        });

        if !is_open || depth > MAX_TREE_DEPTH {
            return;
        }

        let entries = self.read_dir_cached(&display_dir, sort_by_type);
        for child in entries.iter() {
            if child.is_dir {
                self.collect_dir_rows(
                    &child.path,
                    depth + 1,
                    canon_expanded,
                    compact_dirs,
                    sort_by_type,
                    quick_filter,
                );
            } else {
                if !quick_filter.matches_item(&child.name) {
                    continue;
                }
                self.any_visible_match = true;
                let lang = LanguageId::detect(Some(&child.path), "");
                self.visible_rows.push(TreeRow {
                    path: child.path.clone(),
                    label: child.name.clone(),
                    depth: depth + 1,
                    is_dir: false,
                    is_open: false,
                    lang: Some(lang),
                });
            }
        }
    }

    /// Resolves the target directory for New File / New Directory based on current selection or root.
    pub(crate) fn active_target_dir(
        &mut self,
        selected: &[PathBuf],
        project_root: Option<&Path>,
    ) -> Option<PathBuf> {
        if let Some(sel) = selected.first() {
            let canon_sel = self.canonicalize_cached(sel);
            if canon_sel.is_dir() {
                return Some(canon_sel);
            }
            if let Some(p) = canon_sel.parent() {
                return Some(p.to_path_buf());
            }
        }
        project_root.map(|r| self.canonicalize_cached(r))
    }

    /// Applies a keyboard navigation transition directly over `self.visible_rows` without cloning them.
    pub(crate) fn apply_nav_key(
        &mut self,
        key: TreeNavKey,
        canon_root: Option<&Path>,
        selected: &mut Vec<PathBuf>,
        expanded: &mut HashSet<PathBuf>,
    ) -> TreeNavOutcome {
        let mut outcome = TreeNavOutcome::default();
        match key {
            TreeNavKey::ArrowDown => {
                if self.visible_rows.is_empty() {
                    return outcome;
                }
                let sel_canon = selected.first().map(|s| self.canonicalize_cached(s));
                let cur_idx = sel_canon
                    .as_deref()
                    .and_then(|s| self.visible_rows.iter().position(|r| r.path == s));
                let next_idx = match cur_idx {
                    Some(idx) => (idx + 1).min(self.visible_rows.len() - 1),
                    None => 0,
                };
                *selected = vec![self.visible_rows[next_idx].path.clone()];
                outcome.nav_scroll_needed = true;
            }
            TreeNavKey::ArrowUp => {
                if self.visible_rows.is_empty() {
                    return outcome;
                }
                let sel_canon = selected.first().map(|s| self.canonicalize_cached(s));
                let cur_idx = sel_canon
                    .as_deref()
                    .and_then(|s| self.visible_rows.iter().position(|r| r.path == s));
                let prev_idx = match cur_idx {
                    Some(idx) => idx.saturating_sub(1),
                    None => self.visible_rows.len() - 1,
                };
                *selected = vec![self.visible_rows[prev_idx].path.clone()];
                outcome.nav_scroll_needed = true;
            }
            TreeNavKey::ArrowRight => {
                if self.visible_rows.is_empty() {
                    return outcome;
                }
                if let Some(sel) = selected.first().map(|p| self.canonicalize_cached(p)) {
                    if let Some(idx) = self.visible_rows.iter().position(|r| r.path == sel) {
                        if self.visible_rows[idx].is_dir {
                            let already_open = self.is_expanded_dir(&sel, expanded);
                            if !already_open {
                                expanded.insert(sel);
                            } else if let Some(next_row) = self.visible_rows.get(idx + 1) {
                                if next_row.path.starts_with(&sel) {
                                    *selected = vec![next_row.path.clone()];
                                    outcome.nav_scroll_needed = true;
                                }
                            }
                        }
                    }
                }
            }
            TreeNavKey::ArrowLeft => {
                if self.visible_rows.is_empty() {
                    return outcome;
                }
                if let Some(sel) = selected.first().map(|p| self.canonicalize_cached(p)) {
                    let is_dir_row = self
                        .visible_rows
                        .iter()
                        .find(|r| r.path == sel)
                        .is_some_and(|r| r.is_dir);
                    if is_dir_row && self.is_expanded_dir(&sel, expanded) {
                        if canon_root.is_none_or(|r| r != sel.as_path()) {
                            self.remove_expanded_dir(&sel, expanded);
                        }
                    } else if let Some(parent) = sel.parent() {
                        if let Some(parent_row) =
                            self.visible_rows.iter().rev().find(|r| {
                                r.is_dir && (r.path == parent || parent.starts_with(&r.path))
                            })
                        {
                            *selected = vec![parent_row.path.clone()];
                            outcome.nav_scroll_needed = true;
                        }
                    }
                }
            }
            TreeNavKey::Enter => {
                if let Some(sel) = selected.first().map(|p| self.canonicalize_cached(p)) {
                    let is_dir_row = self
                        .visible_rows
                        .iter()
                        .find(|r| r.path == sel)
                        .map_or_else(|| sel.is_dir(), |r| r.is_dir);
                    if is_dir_row {
                        if self.is_expanded_dir(&sel, expanded) {
                            self.remove_expanded_dir(&sel, expanded);
                        } else {
                            expanded.insert(sel);
                        }
                    } else {
                        outcome.open_file = Some(sel);
                        outcome.focus_editor = true;
                    }
                }
            }
        }
        outcome
    }

    fn is_expanded_dir(&mut self, canon_dir: &Path, expanded: &HashSet<PathBuf>) -> bool {
        if expanded.contains(canon_dir) {
            return true;
        }
        expanded
            .iter()
            .any(|p| self.canonicalize_cached(p) == canon_dir)
    }

    pub(crate) fn remove_expanded_dir(
        &mut self,
        canon_dir: &Path,
        expanded: &mut HashSet<PathBuf>,
    ) {
        expanded.remove(canon_dir);
        let aliases: Vec<PathBuf> = expanded
            .iter()
            .filter(|p| self.canonicalize_cached(p) == canon_dir)
            .cloned()
            .collect();
        for alias in aliases {
            expanded.remove(&alias);
        }
    }

    /// Expands `dir` and all descendant directories up to `MAX_TREE_DEPTH` and `max_dirs`.
    pub(crate) fn expand_subtree(
        &mut self,
        dir: &Path,
        expanded: &mut HashSet<PathBuf>,
        sort_by_type: bool,
        max_dirs: usize,
    ) {
        let root_canon = self.canonicalize_cached(dir);
        let mut stack = vec![(root_canon, 0usize)];
        let mut visited = 0usize;
        while let Some((cur, depth)) = stack.pop() {
            if visited >= max_dirs || depth > MAX_TREE_DEPTH {
                break;
            }
            visited += 1;
            expanded.insert(cur.clone());
            if depth == MAX_TREE_DEPTH {
                continue;
            }
            let entries = self.read_dir_cached(&cur, sort_by_type);
            for child in entries.iter() {
                if child.is_dir {
                    stack.push((child.path.clone(), depth + 1));
                }
            }
        }
    }

    /// Collapses all expanded directories under `dir` (and `dir` itself unless it is `canon_root`).
    pub(crate) fn collapse_subtree(
        &mut self,
        dir: &Path,
        canon_root: Option<&Path>,
        expanded: &mut HashSet<PathBuf>,
    ) {
        let target_c = self.canonicalize_cached(dir);
        let is_root = canon_root.is_some_and(|r| r == target_c.as_path());
        let to_remove: Vec<PathBuf> = expanded
            .iter()
            .filter(|p| {
                let pc = self.canonicalize_cached(p);
                if pc == target_c {
                    !is_root
                } else {
                    pc.starts_with(&target_c)
                }
            })
            .cloned()
            .collect();
        for p in to_remove {
            expanded.remove(&p);
        }
    }

    /// Returns `true` when `path` is known to be a directory in the visible rows cache.
    pub(crate) fn is_cached_dir(&self, path: &Path) -> Option<bool> {
        self.visible_rows
            .iter()
            .find(|r| r.path == path)
            .map(|r| r.is_dir)
    }

    #[cfg(test)]
    pub(crate) fn dir_cache_entry(&self, canon_dir: &Path) -> Option<Arc<[CachedDirEntry]>> {
        self.dir_cache.get(canon_dir).cloned()
    }

    #[cfg(test)]
    pub(crate) fn dir_cache_is_empty(&self) -> bool {
        self.dir_cache.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn filter_memo_len(&self) -> usize {
        self.filter_match_memo.len()
    }
}
