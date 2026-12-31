//! Pure domain model for the `Commit` panel: file sync, tri-state selection,
//! zero-allocation commit readiness, amend draft preservation, and keyboard navigation.

use crag_vcs::{ChangedFileEntry, FileVcsStatus, PartialCommitFile};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// Tri-state checkbox selection state for files, groups, and "Select All".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TriState {
    Unchecked,
    Indeterminate,
    Checked,
}

/// Single virtualized display row rendered inside the `Commit` file list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommitDisplayRow {
    TrackedHeader {
        count: usize,
    },
    EmptyTrackedMessage,
    UntrackedHeader {
        count: usize,
    },
    Directory(usize),
    File {
        file_idx: usize,
        depth: usize,
        grouped: bool,
    },
}

/// Metadata for a single compacted directory node in grouped-by-directory view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CommitDirNode {
    pub(super) untracked: bool,
    pub(super) dir_path: String,
    pub(super) label: String,
    pub(super) depth: usize,
    pub(super) is_open: bool,
    pub(super) file_count: usize,
    pub(super) pool_start: usize,
    pub(super) pool_end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CommitRowsCacheKey {
    files_epoch: u64,
    files_len: usize,
    collapsed_epoch: u64,
    collapsed_tracked_len: usize,
    collapsed_untracked_len: usize,
    group_by_directory: bool,
}

#[derive(Debug, Default)]
struct CommitRowCache {
    key: Option<CommitRowsCacheKey>,
    rows: Vec<CommitDisplayRow>,
    dir_nodes: Vec<CommitDirNode>,
    dir_file_pool: Vec<usize>,
}

#[derive(Default)]
struct DirTrieNode<'a> {
    subdirs: BTreeMap<&'a str, DirTrieNode<'a>>,
    direct_files: Vec<usize>,
}

/// Returns `true` when `rel_path` lies strictly underneath directory `dir_path` on a path boundary.
pub(crate) fn file_is_under_dir(rel_path: &str, dir_path: &str) -> bool {
    let dir = dir_path.trim_matches(['/', '\\']);
    if dir.is_empty() {
        return false;
    }
    if !rel_path.contains('\\') && !dir.contains('\\') {
        return rel_path
            .trim_start_matches('/')
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/') && rest.len() > 1);
    }
    let mut rel_segs = rel_path.split(['/', '\\']).filter(|s| !s.is_empty());
    for d_seg in dir.split(['/', '\\']).filter(|s| !s.is_empty()) {
        if rel_segs.next() != Some(d_seg) {
            return false;
        }
    }
    rel_segs.next().is_some()
}

/// Resolves an absolute path for a grouped directory node without issuing OS syscalls.
pub(super) fn resolve_dir_abs_path(
    git_workdir: Option<&Path>,
    dir_path: &str,
    sample_file: &ChangedFileEntry,
) -> PathBuf {
    if let Some(wd) = git_workdir {
        return wd.join(dir_path);
    }
    let dir_seg_count = dir_path
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .count();
    let rel_seg_count = sample_file
        .rel_path
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .count();
    let hops = rel_seg_count.saturating_sub(dir_seg_count);
    let mut cur = sample_file.abs_path.as_path();
    for _ in 0..hops {
        if let Some(parent) = cur.parent() {
            cur = parent;
        } else {
            break;
        }
    }
    cur.to_path_buf()
}

fn rel_file_name(rel_path: &str) -> &str {
    rel_path
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(rel_path)
}

fn build_section_trie<'a>(files: &'a [ChangedFileEntry], untracked: bool) -> DirTrieNode<'a> {
    let mut root = DirTrieNode::default();
    for (idx, f) in files.iter().enumerate() {
        if (f.status == FileVcsStatus::Untracked) != untracked {
            continue;
        }
        let segs: Vec<&str> = f
            .rel_path
            .split(['/', '\\'])
            .filter(|s| !s.is_empty())
            .collect();
        if segs.len() <= 1 {
            root.direct_files.push(idx);
        } else {
            let mut cur = &mut root;
            for &seg in &segs[..segs.len() - 1] {
                cur = cur.subdirs.entry(seg).or_default();
            }
            cur.direct_files.push(idx);
        }
    }
    sort_trie_direct_files(&mut root, files);
    root
}

fn sort_trie_direct_files(node: &mut DirTrieNode<'_>, files: &[ChangedFileEntry]) {
    node.direct_files.sort_by(|&a, &b| {
        let fa = &files[a].rel_path;
        let fb = &files[b].rel_path;
        rel_file_name(fa).cmp(rel_file_name(fb)).then(fa.cmp(fb))
    });
    for child in node.subdirs.values_mut() {
        sort_trie_direct_files(child, files);
    }
}

fn collect_trie_descendant_files(node: &DirTrieNode<'_>, out: &mut Vec<usize>) {
    for child in node.subdirs.values() {
        collect_trie_descendant_files(child, out);
    }
    out.extend_from_slice(&node.direct_files);
}

fn collect_compacted_dir_paths(
    node: &DirTrieNode<'_>,
    parent_prefix: &str,
    depth: usize,
    all_dirs: &mut Vec<String>,
    top_level_dirs: &mut Vec<String>,
) {
    for (&seg_name, child_node) in &node.subdirs {
        let mut cur_node = child_node;
        let mut dir_path = if parent_prefix.is_empty() {
            seg_name.to_string()
        } else {
            format!("{parent_prefix}/{seg_name}")
        };
        while cur_node.direct_files.is_empty() && cur_node.subdirs.len() == 1 {
            let Some((&next_seg, next_node)) = cur_node.subdirs.iter().next() else {
                break;
            };
            dir_path.push('/');
            dir_path.push_str(next_seg);
            cur_node = next_node;
        }
        if depth == 0 {
            top_level_dirs.push(dir_path.clone());
        }
        all_dirs.push(dir_path.clone());
        collect_compacted_dir_paths(cur_node, &dir_path, depth + 1, all_dirs, top_level_dirs);
    }
}

struct SectionFlattenBuilder<'a> {
    rows: &'a mut Vec<CommitDisplayRow>,
    dir_nodes: &'a mut Vec<CommitDirNode>,
    dir_file_pool: &'a mut Vec<usize>,
    collapsed_migrations: Vec<(bool, String, String)>,
    selected_dir_migration: Option<(bool, String)>,
}

struct SectionFlattenScope<'a> {
    untracked: bool,
    collapsed_set: &'a HashSet<String>,
    selected_dir: Option<&'a (bool, String)>,
}

impl SectionFlattenBuilder<'_> {
    fn flatten_section_trie(
        &mut self,
        root: &DirTrieNode<'_>,
        untracked: bool,
        collapsed_set: &HashSet<String>,
        selected_dir: Option<&(bool, String)>,
    ) {
        let scope = SectionFlattenScope {
            untracked,
            collapsed_set,
            selected_dir,
        };
        for (&seg_name, child_trie) in &root.subdirs {
            self.emit_compacted_dir(seg_name, child_trie, "", 0, &scope);
        }
        for &file_idx in &root.direct_files {
            self.rows.push(CommitDisplayRow::File {
                file_idx,
                depth: 0,
                grouped: true,
            });
        }
    }

    fn emit_compacted_dir(
        &mut self,
        seg_name: &str,
        trie_node: &DirTrieNode<'_>,
        parent_prefix: &str,
        depth: usize,
        scope: &SectionFlattenScope<'_>,
    ) {
        let mut chain_prefixes: Vec<String> = Vec::new();
        let mut cur_node = trie_node;
        let mut label = seg_name.to_string();
        let mut dir_path = if parent_prefix.is_empty() {
            seg_name.to_string()
        } else {
            format!("{parent_prefix}/{seg_name}")
        };
        while cur_node.direct_files.is_empty() && cur_node.subdirs.len() == 1 {
            let Some((&next_seg, next_node)) = cur_node.subdirs.iter().next() else {
                break;
            };
            chain_prefixes.push(dir_path.clone());
            label.push('/');
            label.push_str(next_seg);
            dir_path.push('/');
            dir_path.push_str(next_seg);
            cur_node = next_node;
        }

        let mut is_collapsed = scope.collapsed_set.contains(&dir_path);
        for old_prefix in chain_prefixes {
            if scope.collapsed_set.contains(&old_prefix) {
                is_collapsed = true;
                self.collapsed_migrations.push((
                    scope.untracked,
                    old_prefix.clone(),
                    dir_path.clone(),
                ));
            }
            if scope
                .selected_dir
                .is_some_and(|(u, d)| *u == scope.untracked && *d == old_prefix)
            {
                self.selected_dir_migration = Some((scope.untracked, dir_path.clone()));
            }
        }

        let pool_start = self.dir_file_pool.len();
        collect_trie_descendant_files(cur_node, self.dir_file_pool);
        let pool_end = self.dir_file_pool.len();
        let file_count = pool_end - pool_start;

        let is_open = !is_collapsed;
        let dir_idx = self.dir_nodes.len();
        self.dir_nodes.push(CommitDirNode {
            untracked: scope.untracked,
            dir_path: dir_path.clone(),
            label,
            depth,
            is_open,
            file_count,
            pool_start,
            pool_end,
        });
        self.rows.push(CommitDisplayRow::Directory(dir_idx));

        if is_open {
            for (&child_seg, child_node) in &cur_node.subdirs {
                self.emit_compacted_dir(child_seg, child_node, &dir_path, depth + 1, scope);
            }
            for &file_idx in &cur_node.direct_files {
                self.rows.push(CommitDisplayRow::File {
                    file_idx,
                    depth: depth + 1,
                    grouped: true,
                });
            }
        }
    }
}

/// Pure, UI-independent state and staging logic for the `Commit` panel.
#[derive(Debug, Default)]
pub(crate) struct CommitStagingModel {
    pub(crate) files: Vec<ChangedFileEntry>,
    pub(crate) checked_files: HashSet<String>,
    /// Tracks files already observed by `sync_files` so user-unchecked tracked files stay unchecked across refreshes.
    seen_files: HashSet<String>,
    /// Tracks which files were staged on the previous sync so newly staged files (via Diff/Gutter) auto-check.
    prev_staged_files: HashSet<String>,
    pub(crate) selected_rel: Option<String>,
    /// Selected directory row `(untracked, dir_path)` when `Group by Directory` is active.
    pub(crate) selected_dir: Option<(bool, String)>,
    collapsed_tracked_dirs: HashSet<String>,
    collapsed_untracked_dirs: HashSet<String>,
    files_epoch: u64,
    collapsed_epoch: u64,
    row_cache: CommitRowCache,
    pub(crate) message: String,
    pub(crate) amend: bool,
    pub(crate) is_merging: bool,
    pub(crate) is_cherry_picking: bool,
    pub(crate) is_reverting: bool,
    pub(crate) has_unresolved_conflicts: bool,
    /// Full `HEAD` commit OID when known, or `None` on an unborn/detached repository.
    pub(crate) head_oid: Option<String>,
    /// Commit OID pinned when `Amend` was enabled, preserved independently of refreshed `HEAD`
    /// metadata so external `HEAD` replacements cannot silently retarget an in-progress amend.
    pub(crate) amend_target_oid: Option<String>,
    /// `true` when `HEAD` was observed as born but loading its commit metadata failed transiently.
    pub(crate) head_commit_unverified: bool,
    /// `(short_oid, full_message)` of `HEAD`, or `None` on an unborn branch.
    pub(crate) head_commit: Option<(String, String)>,
    /// Saved commit message draft before checking `Amend`, restored if unedited on uncheck.
    pub(crate) pre_amend_draft: Option<String>,
    pub(crate) message_history: Vec<String>,
}

impl CommitStagingModel {
    pub(crate) fn sync_files(&mut self, new_files: Vec<ChangedFileEntry>) {
        let any_staged = new_files.iter().any(|f| f.is_staged);
        for f in &new_files {
            let is_new = self.seen_files.insert(f.rel_path.clone());
            let newly_staged = f.is_staged && !self.prev_staged_files.contains(&f.rel_path);
            if is_new {
                if any_staged {
                    if f.is_staged {
                        self.checked_files.insert(f.rel_path.clone());
                    }
                } else if f.status != FileVcsStatus::Untracked {
                    self.checked_files.insert(f.rel_path.clone());
                }
            } else if newly_staged {
                self.checked_files.insert(f.rel_path.clone());
            }
        }
        let present: HashSet<&str> = new_files.iter().map(|f| f.rel_path.as_str()).collect();
        self.checked_files.retain(|k| present.contains(k.as_str()));
        self.seen_files.retain(|k| present.contains(k.as_str()));
        if self
            .selected_rel
            .as_deref()
            .is_some_and(|sel| !present.contains(sel))
        {
            self.selected_rel = None;
        }
        let prev_tracked_collapsed = self.collapsed_tracked_dirs.len();
        self.collapsed_tracked_dirs.retain(|dir| {
            new_files.iter().any(|f| {
                f.status != FileVcsStatus::Untracked && file_is_under_dir(&f.rel_path, dir)
            })
        });
        let prev_untracked_collapsed = self.collapsed_untracked_dirs.len();
        self.collapsed_untracked_dirs.retain(|dir| {
            new_files.iter().any(|f| {
                f.status == FileVcsStatus::Untracked && file_is_under_dir(&f.rel_path, dir)
            })
        });
        if self.collapsed_tracked_dirs.len() != prev_tracked_collapsed
            || self.collapsed_untracked_dirs.len() != prev_untracked_collapsed
        {
            self.collapsed_epoch = self.collapsed_epoch.wrapping_add(1);
        }
        if let Some((untracked, ref dir)) = self.selected_dir {
            let still_present = new_files.iter().any(|f| {
                (f.status == FileVcsStatus::Untracked) == untracked
                    && file_is_under_dir(&f.rel_path, dir)
            });
            if !still_present {
                self.selected_dir = None;
            }
        }
        self.prev_staged_files = new_files
            .iter()
            .filter(|f| f.is_staged)
            .map(|f| f.rel_path.clone())
            .collect();
        self.files = new_files;
        self.files_epoch = self.files_epoch.wrapping_add(1);
    }

    /// Resets transient directory-tree UI state and invalidates the display-row cache.
    pub(crate) fn clear_directory_tree_state(&mut self) {
        self.collapsed_tracked_dirs.clear();
        self.collapsed_untracked_dirs.clear();
        self.selected_dir = None;
        self.row_cache.key = None;
        self.row_cache.rows.clear();
        self.row_cache.dir_nodes.clear();
        self.row_cache.dir_file_pool.clear();
        self.collapsed_epoch = self.collapsed_epoch.wrapping_add(1);
    }

    /// Selects a changed file row and clears any active directory row selection.
    pub(crate) fn select_file_rel(&mut self, rel: String) {
        self.selected_rel = Some(rel);
        self.selected_dir = None;
    }

    /// Selects a grouped directory row and clears any active file row selection.
    pub(crate) fn select_directory(&mut self, untracked: bool, dir_path: String) {
        self.selected_dir = Some((untracked, dir_path));
        self.selected_rel = None;
    }

    /// Clears or resolves any directory selection when switching into flat list mode.
    pub(crate) fn normalize_selection_for_mode(&mut self, group_by_directory: bool) {
        if !group_by_directory {
            if let Some((untracked, dir)) = self.selected_dir.take() {
                if self.selected_rel.is_none() {
                    self.selected_rel = self
                        .files
                        .iter()
                        .find(|f| {
                            (f.status == FileVcsStatus::Untracked) == untracked
                                && file_is_under_dir(&f.rel_path, &dir)
                        })
                        .map(|f| f.rel_path.clone());
                }
            }
        }
    }

    fn collapsed_set(&self, untracked: bool) -> &HashSet<String> {
        if untracked {
            &self.collapsed_untracked_dirs
        } else {
            &self.collapsed_tracked_dirs
        }
    }

    fn collapsed_set_mut(&mut self, untracked: bool) -> &mut HashSet<String> {
        if untracked {
            &mut self.collapsed_untracked_dirs
        } else {
            &mut self.collapsed_tracked_dirs
        }
    }

    /// Returns `true` when directory `(untracked, dir_path)` is currently collapsed.
    pub(crate) fn is_dir_collapsed(&self, untracked: bool, dir_path: &str) -> bool {
        self.collapsed_set(untracked).contains(dir_path)
    }

    /// Collapses or expands `(untracked, dir_path)`. When collapsing hides the active file or
    /// descendant directory selection, promotes selection to `(untracked, dir_path)`.
    pub(crate) fn set_dir_collapsed(
        &mut self,
        untracked: bool,
        dir_path: &str,
        collapsed: bool,
    ) -> bool {
        let changed = if collapsed {
            self.collapsed_set_mut(untracked)
                .insert(dir_path.to_string())
        } else {
            self.collapsed_set_mut(untracked).remove(dir_path)
        };
        if changed {
            self.collapsed_epoch = self.collapsed_epoch.wrapping_add(1);
        }
        if collapsed {
            let hide_selected_file = self.selected_rel.as_deref().is_some_and(|sel| {
                self.files.iter().any(|f| {
                    f.rel_path == sel
                        && (f.status == FileVcsStatus::Untracked) == untracked
                        && file_is_under_dir(sel, dir_path)
                })
            });
            let hide_selected_dir = self
                .selected_dir
                .as_ref()
                .is_some_and(|(u, d)| *u == untracked && file_is_under_dir(d, dir_path));
            if hide_selected_file || hide_selected_dir {
                self.select_directory(untracked, dir_path.to_string());
            }
        }
        changed
    }

    /// Toggles collapse/expand state for `(untracked, dir_path)`.
    pub(crate) fn toggle_dir_collapsed(&mut self, untracked: bool, dir_path: &str) -> bool {
        let next = !self.is_dir_collapsed(untracked, dir_path);
        self.set_dir_collapsed(untracked, dir_path, next)
    }

    /// Expands all collapsed directory rows across both Tracked and Untracked sections.
    pub(crate) fn expand_all_dirs(&mut self) {
        if !self.collapsed_tracked_dirs.is_empty() || !self.collapsed_untracked_dirs.is_empty() {
            self.collapsed_tracked_dirs.clear();
            self.collapsed_untracked_dirs.clear();
            self.collapsed_epoch = self.collapsed_epoch.wrapping_add(1);
        }
    }

    /// Collapses every compacted directory node across Tracked and Untracked sections and promotes
    /// any newly hidden selection to its top-level collapsed directory.
    pub(crate) fn collapse_all_dirs(&mut self) {
        let mut tracked_all = Vec::new();
        let mut tracked_top = Vec::new();
        let tracked_trie = build_section_trie(&self.files, false);
        collect_compacted_dir_paths(&tracked_trie, "", 0, &mut tracked_all, &mut tracked_top);

        let mut untracked_all = Vec::new();
        let mut untracked_top = Vec::new();
        let untracked_trie = build_section_trie(&self.files, true);
        collect_compacted_dir_paths(
            &untracked_trie,
            "",
            0,
            &mut untracked_all,
            &mut untracked_top,
        );

        let mut changed = false;
        for dir in tracked_all {
            if self.collapsed_tracked_dirs.insert(dir) {
                changed = true;
            }
        }
        for dir in untracked_all {
            if self.collapsed_untracked_dirs.insert(dir) {
                changed = true;
            }
        }
        if changed {
            self.collapsed_epoch = self.collapsed_epoch.wrapping_add(1);
        }

        if let Some(sel_rel) = self.selected_rel.as_deref() {
            if let Some(file) = self.files.iter().find(|f| f.rel_path == sel_rel) {
                let untracked = file.status == FileVcsStatus::Untracked;
                let tops = if untracked {
                    &untracked_top
                } else {
                    &tracked_top
                };
                if let Some(top_dir) = tops.iter().find(|d| file_is_under_dir(sel_rel, d)) {
                    self.select_directory(untracked, top_dir.clone());
                }
            }
        } else if let Some((untracked, ref sel_dir)) = self.selected_dir {
            let tops = if untracked {
                &untracked_top
            } else {
                &tracked_top
            };
            if let Some(top_dir) = tops.iter().find(|d| file_is_under_dir(sel_dir, d)) {
                self.select_directory(untracked, top_dir.clone());
            }
        }
    }

    pub(crate) fn whole_index_op_label(&self) -> Option<&'static str> {
        if self.is_merging {
            Some("merge")
        } else if self.is_cherry_picking {
            Some("cherry-pick")
        } else if self.is_reverting {
            Some("revert")
        } else {
            None
        }
    }

    pub(crate) fn is_whole_index_commit_mode(&self) -> bool {
        self.whole_index_op_label().is_some()
    }

    pub(crate) fn oid_identities_match(target: &str, current: &str) -> bool {
        let t = target.trim();
        let c = current.trim();
        if t.is_empty() || c.is_empty() || !t.is_ascii() || !c.is_ascii() {
            return false;
        }
        if t.len() >= 40 && c.len() >= 40 {
            t.eq_ignore_ascii_case(c)
        } else {
            let min_len = t.len().min(c.len());
            min_len >= 7 && t[..min_len].eq_ignore_ascii_case(&c[..min_len])
        }
    }

    /// Returns `true` when `Amend` is active and `HEAD` has moved to a different commit than
    /// the one captured in [`Self::amend_target_oid`] when `Amend` was enabled.
    pub(crate) fn is_amend_target_stale(&self) -> bool {
        if !self.amend {
            return false;
        }
        let Some(ref target) = self.amend_target_oid else {
            return false;
        };
        if let Some(ref cur_full) = self.head_oid {
            return !Self::oid_identities_match(target, cur_full);
        }
        if let Some((ref cur_short, _)) = self.head_commit {
            return !Self::oid_identities_match(target, cur_short);
        }
        false
    }

    /// Latches `amend_target_oid` from the previously cached `HEAD` identity before a refresh
    /// replaces `head_oid`/`head_commit`, and upgrades a short-OID target of the **same** commit
    /// to its full 40-char OID without ever replacing it with a different commit's OID.
    pub(crate) fn latch_amend_target_before_refresh(&mut self, incoming_head_oid: Option<&str>) {
        if !self.amend {
            return;
        }
        if self.amend_target_oid.is_none() {
            self.amend_target_oid = self
                .head_oid
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    self.head_commit
                        .as_ref()
                        .map(|(short, _)| short.clone())
                        .filter(|s| !s.trim().is_empty())
                });
        }
        if let (Some(cur_target), Some(new_full)) =
            (self.amend_target_oid.as_deref(), incoming_head_oid)
        {
            if cur_target.len() < 40
                && new_full.len() >= 40
                && Self::oid_identities_match(cur_target, new_full)
            {
                self.amend_target_oid = Some(new_full.to_string());
            }
        }
    }

    pub(crate) fn normalize_amend_state(&mut self) {
        if self.amend
            && ((!self.head_commit_unverified && self.head_commit.is_none())
                || self.is_whole_index_commit_mode())
        {
            self.amend = false;
            self.amend_target_oid = None;
            self.pre_amend_draft = None;
        }
    }

    pub(crate) fn build_commit_selections(&self) -> Vec<PartialCommitFile> {
        if self.is_whole_index_commit_mode() {
            return Vec::new();
        }
        self.files
            .iter()
            .filter(|f| self.checked_files.contains(&f.rel_path))
            .map(|f| PartialCommitFile {
                rel_path: f.rel_path.clone(),
                selected_hunks: None,
            })
            .collect()
    }

    /// Zero-allocation predicate indicating whether at least one changed file is checked.
    pub(crate) fn has_any_selected_file(&self) -> bool {
        if self.is_whole_index_commit_mode() {
            return false;
        }
        self.files
            .iter()
            .any(|f| self.checked_files.contains(&f.rel_path))
    }

    /// Returns checked files that currently have BOTH staged and unstaged changes in `.git/index`,
    /// so committing preserves their partially staged hunks instead of blindly staging unstaged edits.
    pub(crate) fn partial_index_paths(&self) -> HashSet<String> {
        if self.is_whole_index_commit_mode() {
            return HashSet::new();
        }
        self.files
            .iter()
            .filter(|f| self.checked_files.contains(&f.rel_path) && f.is_staged && f.has_unstaged)
            .map(|f| f.rel_path.clone())
            .collect()
    }

    pub(crate) fn file_tri_state(&self, f: &ChangedFileEntry) -> TriState {
        if self.is_whole_index_commit_mode() || self.checked_files.contains(&f.rel_path) {
            TriState::Checked
        } else {
            TriState::Unchecked
        }
    }

    pub(crate) fn slice_tri_state(&self, entries: &[ChangedFileEntry]) -> TriState {
        self.iter_tri_state(entries.iter())
    }

    /// Computes tri-state for either the tracked (`untracked = false`) or untracked
    /// (`untracked = true`) file group without allocating or cloning file entries.
    pub(crate) fn group_tri_state(&self, untracked: bool) -> TriState {
        self.iter_tri_state(
            self.files
                .iter()
                .filter(|f| (f.status == FileVcsStatus::Untracked) == untracked),
        )
    }

    /// Computes tri-state for all descendant files under `(untracked, dir_path)` without allocating.
    pub(crate) fn dir_tri_state(&self, untracked: bool, dir_path: &str) -> TriState {
        self.iter_tri_state(self.files.iter().filter(|f| {
            (f.status == FileVcsStatus::Untracked) == untracked
                && file_is_under_dir(&f.rel_path, dir_path)
        }))
    }

    /// Computes tri-state directly from a cached directory node's descendant file indices.
    pub(super) fn dir_node_tri_state(&self, dir_idx: usize) -> TriState {
        let Some(node) = self.row_cache.dir_nodes.get(dir_idx) else {
            return TriState::Unchecked;
        };
        let pool = &self.row_cache.dir_file_pool[node.pool_start..node.pool_end];
        self.iter_tri_state(pool.iter().filter_map(|&idx| self.files.get(idx)))
    }

    /// Returns a representative descendant file for deriving a directory node's absolute path.
    pub(super) fn dir_node_sample_file(&self, dir_idx: usize) -> Option<&ChangedFileEntry> {
        let node = self.row_cache.dir_nodes.get(dir_idx)?;
        let &file_idx = self.row_cache.dir_file_pool.get(node.pool_start)?;
        self.files.get(file_idx)
    }

    /// Checks or unchecks every file in section `untracked` underneath `dir_path`.
    pub(crate) fn set_dir_checked(&mut self, untracked: bool, dir_path: &str, check: bool) {
        if self.is_whole_index_commit_mode() {
            return;
        }
        for f in &self.files {
            if (f.status == FileVcsStatus::Untracked) == untracked
                && file_is_under_dir(&f.rel_path, dir_path)
            {
                if !self.seen_files.contains(&f.rel_path) {
                    self.seen_files.insert(f.rel_path.clone());
                }
                if check {
                    self.checked_files.insert(f.rel_path.clone());
                } else {
                    self.checked_files.remove(&f.rel_path);
                }
            }
        }
    }

    pub(crate) fn group_count(&self, untracked: bool) -> usize {
        self.files
            .iter()
            .filter(|f| (f.status == FileVcsStatus::Untracked) == untracked)
            .count()
    }

    fn iter_tri_state<'a>(&self, entries: impl Iterator<Item = &'a ChangedFileEntry>) -> TriState {
        let mut any_entry = false;
        let mut any_checked = false;
        let mut all_checked = true;
        for f in entries {
            any_entry = true;
            match self.file_tri_state(f) {
                TriState::Checked => any_checked = true,
                TriState::Indeterminate => {
                    any_checked = true;
                    all_checked = false;
                }
                TriState::Unchecked => all_checked = false,
            }
        }
        if !any_entry {
            TriState::Unchecked
        } else if all_checked {
            TriState::Checked
        } else if any_checked {
            TriState::Indeterminate
        } else {
            TriState::Unchecked
        }
    }

    pub(crate) fn all_tri_state(&self) -> TriState {
        self.slice_tri_state(&self.files)
    }

    #[cfg(test)]
    pub(crate) fn set_entry_checked(&mut self, f: &ChangedFileEntry, check: bool) {
        self.set_rel_checked(&f.rel_path, check);
    }

    pub(crate) fn set_rel_checked(&mut self, rel_path: &str, check: bool) {
        if self.is_whole_index_commit_mode() {
            return;
        }
        if !self.seen_files.contains(rel_path) {
            self.seen_files.insert(rel_path.to_string());
        }
        if check {
            if !self.checked_files.contains(rel_path) {
                self.checked_files.insert(rel_path.to_string());
            }
        } else {
            self.checked_files.remove(rel_path);
        }
    }

    pub(crate) fn set_group_checked(&mut self, untracked: bool, check: bool) {
        if self.is_whole_index_commit_mode() {
            return;
        }
        for f in &self.files {
            if (f.status == FileVcsStatus::Untracked) == untracked {
                if !self.seen_files.contains(&f.rel_path) {
                    self.seen_files.insert(f.rel_path.clone());
                }
                if check {
                    self.checked_files.insert(f.rel_path.clone());
                } else {
                    self.checked_files.remove(&f.rel_path);
                }
            }
        }
    }

    pub(crate) fn set_all_checked(&mut self, check: bool) {
        if self.is_whole_index_commit_mode() {
            return;
        }
        for f in &self.files {
            if !self.seen_files.contains(&f.rel_path) {
                self.seen_files.insert(f.rel_path.clone());
            }
            if check {
                self.checked_files.insert(f.rel_path.clone());
            } else {
                self.checked_files.remove(&f.rel_path);
            }
        }
    }

    pub(crate) fn set_amend(&mut self, enable: bool) {
        if enable == self.amend {
            return;
        }
        if enable {
            if self.head_commit_unverified {
                return;
            }
            if let Some((short_oid, head_msg)) = &self.head_commit {
                let target = self
                    .head_oid
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| short_oid.clone());
                if target.trim().is_empty() {
                    return;
                }
                self.amend = true;
                self.amend_target_oid = Some(target);
                self.pre_amend_draft = Some(self.message.clone());
                if self.message.trim().is_empty() {
                    self.message = head_msg.clone();
                }
            }
        } else {
            let was_stale = self.is_amend_target_stale();
            self.amend = false;
            self.amend_target_oid = None;
            if let Some(prev) = self.pre_amend_draft.take() {
                let matches_head = !was_stale
                    && self
                        .head_commit
                        .as_ref()
                        .is_some_and(|(_, hm)| self.message.trim() == hm.trim());
                if matches_head {
                    self.message = prev;
                }
            }
        }
    }

    pub(crate) fn can_commit(&self) -> bool {
        if self.amend
            && (self.head_commit_unverified
                || self.head_commit.is_none()
                || self.is_amend_target_stale())
        {
            return false;
        }
        let whole_index = self.is_whole_index_commit_mode();
        !self.has_unresolved_conflicts
            && !self.message.trim().is_empty()
            && ((self.amend && !whole_index) || whole_index || self.has_any_selected_file())
    }

    pub(crate) fn push_history(&mut self, msg: &str) {
        let m = msg.trim().to_string();
        if m.is_empty() {
            return;
        }
        self.message_history.retain(|x| x != &m);
        self.message_history.insert(0, m);
        self.message_history.truncate(20);
    }

    /// Returns the index of the currently selected file inside [`Self::files`], without cloning.
    pub(crate) fn selected_index(&self) -> Option<usize> {
        let rel = self.selected_rel.as_deref()?;
        self.files.iter().position(|f| f.rel_path == rel)
    }

    /// Iterates indices into [`Self::files`] in display order (tracked first, then untracked).
    fn ordered_indices(&self) -> impl Iterator<Item = usize> + '_ {
        let tracked = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.status != FileVcsStatus::Untracked)
            .map(|(idx, _)| idx);
        let untracked = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.status == FileVcsStatus::Untracked)
            .map(|(idx, _)| idx);
        tracked.chain(untracked)
    }

    /// Ensures the cached display-row list matches the current file list, collapse state, and
    /// grouping mode, performing zero allocations on steady-state cache hits.
    pub(crate) fn ensure_display_rows(&mut self, group_by_directory: bool) {
        let key = CommitRowsCacheKey {
            files_epoch: self.files_epoch,
            files_len: self.files.len(),
            collapsed_epoch: self.collapsed_epoch,
            collapsed_tracked_len: self.collapsed_tracked_dirs.len(),
            collapsed_untracked_len: self.collapsed_untracked_dirs.len(),
            group_by_directory,
        };
        if self.row_cache.key == Some(key) {
            return;
        }

        let mut rows = std::mem::take(&mut self.row_cache.rows);
        let mut dir_nodes = std::mem::take(&mut self.row_cache.dir_nodes);
        let mut dir_file_pool = std::mem::take(&mut self.row_cache.dir_file_pool);
        rows.clear();
        dir_nodes.clear();
        dir_file_pool.clear();

        let tracked_count = self.group_count(false);
        let untracked_count = self.group_count(true);

        if !group_by_directory {
            rows.push(CommitDisplayRow::TrackedHeader {
                count: tracked_count,
            });
            if tracked_count == 0 {
                rows.push(CommitDisplayRow::EmptyTrackedMessage);
            } else {
                for (idx, f) in self.files.iter().enumerate() {
                    if f.status != FileVcsStatus::Untracked {
                        rows.push(CommitDisplayRow::File {
                            file_idx: idx,
                            depth: 0,
                            grouped: false,
                        });
                    }
                }
            }
            rows.push(CommitDisplayRow::UntrackedHeader {
                count: untracked_count,
            });
            for (idx, f) in self.files.iter().enumerate() {
                if f.status == FileVcsStatus::Untracked {
                    rows.push(CommitDisplayRow::File {
                        file_idx: idx,
                        depth: 0,
                        grouped: false,
                    });
                }
            }
        } else {
            let mut builder = SectionFlattenBuilder {
                rows: &mut rows,
                dir_nodes: &mut dir_nodes,
                dir_file_pool: &mut dir_file_pool,
                collapsed_migrations: Vec::new(),
                selected_dir_migration: None,
            };

            builder.rows.push(CommitDisplayRow::TrackedHeader {
                count: tracked_count,
            });
            if tracked_count == 0 {
                builder.rows.push(CommitDisplayRow::EmptyTrackedMessage);
            } else {
                let trie = build_section_trie(&self.files, false);
                builder.flatten_section_trie(
                    &trie,
                    false,
                    &self.collapsed_tracked_dirs,
                    self.selected_dir.as_ref(),
                );
            }

            builder.rows.push(CommitDisplayRow::UntrackedHeader {
                count: untracked_count,
            });
            if untracked_count > 0 {
                let trie = build_section_trie(&self.files, true);
                builder.flatten_section_trie(
                    &trie,
                    true,
                    &self.collapsed_untracked_dirs,
                    self.selected_dir.as_ref(),
                );
            }

            let collapsed_migrations = builder.collapsed_migrations;
            let selected_dir_migration = builder.selected_dir_migration;
            if !collapsed_migrations.is_empty() {
                for (untracked, old_prefix, new_dir_path) in collapsed_migrations {
                    let set = self.collapsed_set_mut(untracked);
                    set.remove(&old_prefix);
                    set.insert(new_dir_path);
                }
                self.collapsed_epoch = self.collapsed_epoch.wrapping_add(1);
            }
            if let Some((untracked, new_dir_path)) = selected_dir_migration {
                self.selected_dir = Some((untracked, new_dir_path));
            }
        }

        let final_key = CommitRowsCacheKey {
            files_epoch: self.files_epoch,
            files_len: self.files.len(),
            collapsed_epoch: self.collapsed_epoch,
            collapsed_tracked_len: self.collapsed_tracked_dirs.len(),
            collapsed_untracked_len: self.collapsed_untracked_dirs.len(),
            group_by_directory,
        };
        self.row_cache.rows = rows;
        self.row_cache.dir_nodes = dir_nodes;
        self.row_cache.dir_file_pool = dir_file_pool;
        self.row_cache.key = Some(final_key);
    }

    pub(super) fn display_rows(&self) -> &[CommitDisplayRow] {
        &self.row_cache.rows
    }

    pub(super) fn dir_node(&self, dir_idx: usize) -> &CommitDirNode {
        &self.row_cache.dir_nodes[dir_idx]
    }

    /// Returns the display-row index of the currently selected file or directory.
    pub(super) fn selected_display_row(&self, group_by_directory: bool) -> Option<usize> {
        if let Some(sel_rel) = self.selected_rel.as_deref() {
            return self.row_cache.rows.iter().position(|row| match *row {
                CommitDisplayRow::File { file_idx, .. } => self
                    .files
                    .get(file_idx)
                    .is_some_and(|f| f.rel_path == sel_rel),
                _ => false,
            });
        }
        if group_by_directory {
            if let Some((untracked, ref dir_path)) = self.selected_dir {
                return self.row_cache.rows.iter().position(|row| match *row {
                    CommitDisplayRow::Directory(dir_idx) => {
                        let node = &self.row_cache.dir_nodes[dir_idx];
                        node.untracked == untracked && node.dir_path == *dir_path
                    }
                    _ => false,
                });
            }
        }
        None
    }

    fn visible_anchor_row(&self) -> Option<usize> {
        if let Some(pos) = self.selected_display_row(true) {
            return Some(pos);
        }
        let (target_untracked, target_path): (bool, &str) =
            if let Some(sel_rel) = self.selected_rel.as_deref() {
                let file = self.files.iter().find(|f| f.rel_path == sel_rel)?;
                (file.status == FileVcsStatus::Untracked, sel_rel)
            } else if let Some((u, ref dir)) = self.selected_dir {
                (u, dir.as_str())
            } else {
                return None;
            };
        self.row_cache
            .rows
            .iter()
            .enumerate()
            .rev()
            .find_map(|(pos, row)| match *row {
                CommitDisplayRow::Directory(dir_idx) => {
                    let node = &self.row_cache.dir_nodes[dir_idx];
                    (node.untracked == target_untracked
                        && file_is_under_dir(target_path, &node.dir_path))
                    .then_some(pos)
                }
                _ => None,
            })
    }

    fn select_display_row(&mut self, row_pos: usize) -> bool {
        let Some(&row) = self.row_cache.rows.get(row_pos) else {
            return false;
        };
        match row {
            CommitDisplayRow::File { file_idx, .. } => {
                if let Some(f) = self.files.get(file_idx) {
                    self.select_file_rel(f.rel_path.clone());
                    true
                } else {
                    false
                }
            }
            CommitDisplayRow::Directory(dir_idx) => {
                if let Some(node) = self.row_cache.dir_nodes.get(dir_idx) {
                    self.select_directory(node.untracked, node.dir_path.clone());
                    true
                } else {
                    false
                }
            }
            CommitDisplayRow::TrackedHeader { .. }
            | CommitDisplayRow::EmptyTrackedMessage
            | CommitDisplayRow::UntrackedHeader { .. } => false,
        }
    }

    /// Moves selection down one row in display order (flat files, or visible directories + files).
    pub(crate) fn select_next_row(&mut self, group_by_directory: bool) -> bool {
        if self.files.is_empty() {
            return false;
        }
        if !group_by_directory {
            return self.select_next_flat();
        }
        self.ensure_display_rows(true);
        let is_navigable = |row: &CommitDisplayRow| {
            matches!(
                row,
                CommitDisplayRow::Directory(_) | CommitDisplayRow::File { .. }
            )
        };
        let target_pos = match self.visible_anchor_row() {
            None => self.row_cache.rows.iter().position(is_navigable),
            Some(cur) => self
                .row_cache
                .rows
                .iter()
                .enumerate()
                .skip(cur + 1)
                .find_map(|(i, r)| is_navigable(r).then_some(i))
                .or(Some(cur)),
        };
        target_pos.is_some_and(|pos| self.select_display_row(pos))
    }

    /// Moves selection up one row in display order (flat files, or visible directories + files).
    pub(crate) fn select_prev_row(&mut self, group_by_directory: bool) -> bool {
        if self.files.is_empty() {
            return false;
        }
        if !group_by_directory {
            return self.select_prev_flat();
        }
        self.ensure_display_rows(true);
        let is_navigable = |row: &CommitDisplayRow| {
            matches!(
                row,
                CommitDisplayRow::Directory(_) | CommitDisplayRow::File { .. }
            )
        };
        let target_pos = match self.visible_anchor_row() {
            None => self.row_cache.rows.iter().rposition(is_navigable),
            Some(cur) => self
                .row_cache
                .rows
                .iter()
                .enumerate()
                .take(cur)
                .rev()
                .find_map(|(i, r)| is_navigable(r).then_some(i))
                .or(Some(cur)),
        };
        target_pos.is_some_and(|pos| self.select_display_row(pos))
    }

    /// Applies `ArrowRight` (`expand_or_into == true`) or `ArrowLeft` (`expand_or_into == false`)
    /// in grouped-by-directory mode. Returns `true` when selection moved and scroll-into-view is needed.
    pub(crate) fn apply_tree_horizontal_key(&mut self, expand_or_into: bool) -> bool {
        if self.files.is_empty() {
            return false;
        }
        self.ensure_display_rows(true);
        if expand_or_into {
            let Some((untracked, dir_path)) = self.selected_dir.clone() else {
                return false;
            };
            if self.is_dir_collapsed(untracked, &dir_path) {
                self.set_dir_collapsed(untracked, &dir_path, false);
                return false;
            }
            let Some(cur_pos) = self.selected_display_row(true) else {
                return false;
            };
            let Some(&next_row) = self.row_cache.rows.get(cur_pos + 1) else {
                return false;
            };
            let is_child = match next_row {
                CommitDisplayRow::Directory(child_idx) => {
                    let child = &self.row_cache.dir_nodes[child_idx];
                    child.untracked == untracked && file_is_under_dir(&child.dir_path, &dir_path)
                }
                CommitDisplayRow::File { file_idx, .. } => {
                    self.files.get(file_idx).is_some_and(|f| {
                        (f.status == FileVcsStatus::Untracked) == untracked
                            && file_is_under_dir(&f.rel_path, &dir_path)
                    })
                }
                _ => false,
            };
            if is_child {
                return self.select_display_row(cur_pos + 1);
            }
            false
        } else {
            if let Some((untracked, dir_path)) = self.selected_dir.clone() {
                if !self.is_dir_collapsed(untracked, &dir_path) {
                    self.set_dir_collapsed(untracked, &dir_path, true);
                    return false;
                }
                let Some(cur_pos) = self.selected_display_row(true) else {
                    return false;
                };
                if let Some(parent_pos) = self.row_cache.rows[..cur_pos]
                    .iter()
                    .enumerate()
                    .rev()
                    .find_map(|(i, row)| match *row {
                        CommitDisplayRow::Directory(p_idx) => {
                            let p = &self.row_cache.dir_nodes[p_idx];
                            (p.untracked == untracked && file_is_under_dir(&dir_path, &p.dir_path))
                                .then_some(i)
                        }
                        _ => None,
                    })
                {
                    return self.select_display_row(parent_pos);
                }
                return false;
            }
            let Some(sel_rel) = self.selected_rel.clone() else {
                return false;
            };
            let Some(file_idx) = self.files.iter().position(|f| f.rel_path == sel_rel) else {
                return false;
            };
            let untracked = self.files[file_idx].status == FileVcsStatus::Untracked;
            let Some(cur_pos) = self.selected_display_row(true) else {
                return false;
            };
            if let Some(parent_pos) = self.row_cache.rows[..cur_pos]
                .iter()
                .enumerate()
                .rev()
                .find_map(|(i, row)| match *row {
                    CommitDisplayRow::Directory(p_idx) => {
                        let p = &self.row_cache.dir_nodes[p_idx];
                        (p.untracked == untracked && file_is_under_dir(&sel_rel, &p.dir_path))
                            .then_some(i)
                    }
                    _ => None,
                })
            {
                return self.select_display_row(parent_pos);
            }
            false
        }
    }

    /// Toggles the checkbox of the currently selected file or directory row.
    pub(crate) fn toggle_selected_row_checked(&mut self, group_by_directory: bool) {
        if self.is_whole_index_commit_mode() {
            return;
        }
        if group_by_directory {
            if let Some((untracked, dir_path)) = self.selected_dir.clone() {
                let check = self.dir_tri_state(untracked, &dir_path) != TriState::Checked;
                self.set_dir_checked(untracked, &dir_path, check);
                return;
            }
        }
        self.toggle_selected_checked();
    }

    /// Moves selection down one row in flat display order (tracked then untracked).
    /// Returns `true` when selection was updated.
    #[cfg(test)]
    pub(crate) fn select_next(&mut self) -> bool {
        self.select_next_row(false)
    }

    /// Moves selection up one row in flat display order (tracked then untracked).
    /// Returns `true` when selection was updated.
    #[cfg(test)]
    pub(crate) fn select_prev(&mut self) -> bool {
        self.select_prev_row(false)
    }

    fn select_next_flat(&mut self) -> bool {
        if self.files.is_empty() {
            return false;
        }
        let target_idx = {
            let mut iter = self.ordered_indices();
            let Some(first) = iter.next() else {
                return false;
            };
            match self.selected_rel.as_deref() {
                None => first,
                Some(cur) => {
                    if self.files[first].rel_path == cur {
                        iter.next().unwrap_or(first)
                    } else {
                        let mut last = first;
                        let mut found_next = None;
                        let mut saw_cur = false;
                        for idx in iter {
                            if saw_cur {
                                found_next = Some(idx);
                                break;
                            }
                            if self.files[idx].rel_path == cur {
                                saw_cur = true;
                            }
                            last = idx;
                        }
                        if saw_cur {
                            found_next.unwrap_or(last)
                        } else {
                            first
                        }
                    }
                }
            }
        };
        self.select_file_rel(self.files[target_idx].rel_path.clone());
        true
    }

    fn select_prev_flat(&mut self) -> bool {
        if self.files.is_empty() {
            return false;
        }
        let cur = self.selected_rel.as_deref();
        let mut prev_idx = None;
        let mut last_idx = None;
        let mut target_idx = None;
        for idx in self.ordered_indices() {
            if cur == Some(self.files[idx].rel_path.as_str()) {
                target_idx = Some(prev_idx.unwrap_or(idx));
                break;
            }
            prev_idx = Some(idx);
            last_idx = Some(idx);
        }
        let Some(chosen) = target_idx.or(last_idx) else {
            return false;
        };
        self.select_file_rel(self.files[chosen].rel_path.clone());
        true
    }

    /// Toggles the checkbox of the currently selected file when not in a whole-index Git operation.
    pub(crate) fn toggle_selected_checked(&mut self) {
        if self.is_whole_index_commit_mode() {
            return;
        }
        if let Some(idx) = self.selected_index() {
            let check = self.file_tri_state(&self.files[idx]) != TriState::Checked;
            let rel = self.files[idx].rel_path.clone();
            self.set_rel_checked(&rel, check);
        }
    }
}

/// Pure, UI-independent sizing metrics for a toolbar tri-state checkbox label.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CommitCheckboxMetrics {
    pub(super) cb_sz: f32,
    pub(super) height: f32,
    pub(super) pad_x: f32,
    pub(super) label_gap: f32,
    pub(super) font_size: f32,
}

/// Pure, UI-independent sizing metrics for a toolbar icon/label button.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CommitButtonMetrics {
    pub(super) icon_sz: f32,
    pub(super) min_width: f32,
    pub(super) height: f32,
    pub(super) pad_left: f32,
    pub(super) pad_right: f32,
    pub(super) label_gap: f32,
    pub(super) font_size: f32,
}

/// Measured pixel widths of the Commit toolbar text labels at a single density's font size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CommitToolbarLabelWidths {
    pub(super) select_all: f32,
    pub(super) refresh: f32,
    pub(super) diff: f32,
}

/// UI scale/typography inputs needed to compute Commit toolbar density presets without `egui`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CommitToolbarScaleInput {
    pub(super) scale: f32,
    pub(super) icon_sz: f32,
    pub(super) row_h: f32,
    pub(super) font_sm: f32,
}

/// Selected density preset for the Commit toolbar (`Spacious`, `Cozy`, or `IconOnly`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommitToolbarDensityKind {
    Spacious,
    Cozy,
    IconOnly,
}

/// Resolved adaptive density metrics for the Commit pane toolbar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CommitToolbarDensity {
    pub(super) kind: CommitToolbarDensityKind,
    pub(super) show_labels: bool,
    pub(super) margin_x: i8,
    pub(super) margin_y: i8,
    pub(super) item_spacing: f32,
    pub(super) sep_h: f32,
    pub(super) checkbox: CommitCheckboxMetrics,
    pub(super) button: CommitButtonMetrics,
}

impl CommitToolbarDensity {
    pub(super) fn spacious(inp: CommitToolbarScaleInput) -> Self {
        let btn_h = inp.row_h.max((inp.icon_sz + 12.0).round());
        Self {
            kind: CommitToolbarDensityKind::Spacious,
            show_labels: true,
            margin_x: 8,
            margin_y: 6,
            item_spacing: 4.0,
            sep_h: (inp.icon_sz + 2.0).round(),
            checkbox: CommitCheckboxMetrics {
                cb_sz: (14.0 * inp.scale).round(),
                height: (inp.row_h - 2.0).max(22.0),
                pad_x: 4.0,
                label_gap: 6.0,
                font_size: inp.font_sm,
            },
            button: CommitButtonMetrics {
                icon_sz: inp.icon_sz,
                min_width: btn_h,
                height: btn_h,
                pad_left: 7.0,
                pad_right: 7.0,
                label_gap: 6.0,
                font_size: inp.font_sm,
            },
        }
    }

    pub(super) fn cozy(inp: CommitToolbarScaleInput) -> Self {
        let icon_sz = (inp.icon_sz - 2.0).max(12.0).round();
        let height = (24.0 * inp.scale).round().max(22.0);
        let font_size = (inp.font_sm - 1.5).max(10.5);
        Self {
            kind: CommitToolbarDensityKind::Cozy,
            show_labels: true,
            margin_x: 5,
            margin_y: 6,
            item_spacing: 2.0,
            sep_h: (icon_sz + 1.0).round(),
            checkbox: CommitCheckboxMetrics {
                cb_sz: (12.0 * inp.scale).round(),
                height,
                pad_x: 2.0,
                label_gap: 3.0,
                font_size,
            },
            button: CommitButtonMetrics {
                icon_sz,
                min_width: (20.0 * inp.scale).round().max(18.0),
                height,
                pad_left: 2.0,
                pad_right: 2.0,
                label_gap: 2.5,
                font_size,
            },
        }
    }

    pub(super) fn icon_only(inp: CommitToolbarScaleInput) -> Self {
        let icon_sz = (inp.icon_sz - 2.0).max(12.0).round();
        let height = (24.0 * inp.scale).round().max(22.0);
        Self {
            kind: CommitToolbarDensityKind::IconOnly,
            show_labels: false,
            margin_x: 4,
            margin_y: 6,
            item_spacing: 2.0,
            sep_h: (icon_sz + 1.0).round(),
            checkbox: CommitCheckboxMetrics {
                cb_sz: (12.0 * inp.scale).round(),
                height,
                pad_x: 2.0,
                label_gap: 0.0,
                font_size: inp.font_sm,
            },
            button: CommitButtonMetrics {
                icon_sz,
                min_width: (22.0 * inp.scale).round().max(18.0),
                height,
                pad_left: 2.0,
                pad_right: 2.0,
                label_gap: 0.0,
                font_size: inp.font_sm,
            },
        }
    }

    pub(super) fn measure_inner_width(
        &self,
        labels: CommitToolbarLabelWidths,
        has_selection: bool,
    ) -> f32 {
        let cb_w = if self.show_labels {
            (self.checkbox.pad_x
                + self.checkbox.cb_sz
                + self.checkbox.label_gap
                + labels.select_all
                + self.checkbox.pad_x)
                .round()
        } else {
            (self.checkbox.pad_x * 2.0 + self.checkbox.cb_sz).round()
        };
        let btn_w = |text_w: Option<f32>| -> f32 {
            match text_w {
                Some(tw) if self.show_labels => (self.button.pad_left
                    + self.button.icon_sz
                    + self.button.label_gap
                    + tw
                    + self.button.pad_right)
                    .max(self.button.min_width),
                _ => self.button.min_width,
            }
        };
        let refresh_w = btn_w(Some(labels.refresh));
        let sync_w = btn_w(None) * 3.0;
        let mut total = cb_w + 1.0 + refresh_w + 1.0 + sync_w;
        let mut item_count = 7usize;
        if has_selection {
            total += 1.0 + btn_w(Some(labels.diff));
            item_count += 2;
        }
        total + self.item_spacing * (item_count - 1) as f32
    }
}

/// Chooses `Spacious`, `Cozy`, or `IconOnly` based on measured label widths and outer width.
pub(super) fn pick_commit_toolbar_density(
    outer_avail_w: f32,
    has_selection: bool,
    inp: CommitToolbarScaleInput,
    spacious_labels: CommitToolbarLabelWidths,
    cozy_labels: CommitToolbarLabelWidths,
) -> CommitToolbarDensity {
    let spacious = CommitToolbarDensity::spacious(inp);
    if spacious.measure_inner_width(spacious_labels, has_selection)
        <= outer_avail_w - 2.0 * f32::from(spacious.margin_x)
    {
        return spacious;
    }
    let cozy = CommitToolbarDensity::cozy(inp);
    if cozy.measure_inner_width(cozy_labels, has_selection)
        <= outer_avail_w - 2.0 * f32::from(cozy.margin_x)
    {
        return cozy;
    }
    CommitToolbarDensity::icon_only(inp)
}
