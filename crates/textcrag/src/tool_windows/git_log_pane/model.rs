//! Pure commit-graph layout helpers, cached timestamp formatting, selection
//! transitions, and History sub-tab models for the `Git` log panel.

use crag_vcs::{
    CommitGraphRow, FileVcsStatus, HistoryBranchScope, HistoryTargetKind, PathHistoryEntry,
    PathHistoryPage, PathHistoryQuery,
};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

/// Default page size when initially loading or expanding a file/directory history tab.
pub(crate) const HISTORY_PAGE_SIZE: usize = 250;

/// Active sub-tab inside the docked `Git` tool window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum GitPaneTab {
    #[default]
    Log,
    History(u64),
}

/// Cached, sorted/filtered changed-file row rendered in a History sub-tab's Commit Details pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HistoryDisplayFile {
    pub(crate) rel_path: String,
    pub(crate) status: FileVcsStatus,
    pub(crate) matches_target: bool,
}

/// Persistent UI state for a single closable file/directory History sub-tab.
#[derive(Debug)]
pub(crate) struct HistoryTabState {
    pub(crate) id: u64,
    pub(crate) target_kind: HistoryTargetKind,
    pub(crate) abs_path: PathBuf,
    pub(crate) rel_path: String,
    pub(crate) title: String,
    pub(crate) branch_scope: HistoryBranchScope,
    pub(crate) follow_renames_pref: bool,
    pub(crate) limit: usize,
    pub(crate) entries: Vec<PathHistoryEntry>,
    pub(crate) has_more: bool,
    pub(crate) show_graph_lanes: bool,
    pub(crate) loading: bool,
    pub(crate) error: Option<String>,
    pub(crate) selected_idx: usize,
    pub(crate) selected_oid: Option<String>,
    pub(crate) secondary_selected_oid: Option<String>,
    pub(crate) selected_commit_files: Vec<(String, FileVcsStatus)>,
    pub(crate) only_target_files: bool,
    cached_display_files: Vec<HistoryDisplayFile>,
    display_files_dirty: bool,
    pub(super) meta_cache: CommitMetaCache,
    pub(super) nav_scroll_needed: bool,
    pub(crate) history_gen: u64,
    pub(crate) pending_open_diff_oid: Option<String>,
}

/// Derives a concise tab title such as `"History: main.rs"` or `"History: src"`.
pub(crate) fn history_tab_title(rel_path: &str, abs_path: &Path) -> String {
    let trimmed = rel_path.trim_end_matches('/');
    let name = trimmed
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            abs_path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "Repository".to_string());
    format!("History: {name}")
}

impl HistoryTabState {
    pub(crate) fn new(
        id: u64,
        abs_path: PathBuf,
        rel_path: String,
        target_kind: HistoryTargetKind,
    ) -> Self {
        let title = history_tab_title(&rel_path, &abs_path);
        Self {
            id,
            target_kind,
            abs_path,
            rel_path,
            title,
            branch_scope: HistoryBranchScope::Head,
            follow_renames_pref: target_kind == HistoryTargetKind::File,
            limit: HISTORY_PAGE_SIZE,
            entries: Vec::new(),
            has_more: false,
            show_graph_lanes: false,
            loading: true,
            error: None,
            selected_idx: 0,
            selected_oid: None,
            secondary_selected_oid: None,
            selected_commit_files: Vec::new(),
            only_target_files: false,
            cached_display_files: Vec::new(),
            display_files_dirty: true,
            meta_cache: CommitMetaCache::default(),
            nav_scroll_needed: false,
            history_gen: 1,
            pending_open_diff_oid: None,
        }
    }

    pub(crate) fn display_path(&self) -> &str {
        if self.rel_path.is_empty() {
            "/"
        } else {
            &self.rel_path
        }
    }

    pub(crate) fn effective_follow_renames(&self) -> bool {
        self.target_kind == HistoryTargetKind::File
            && self.follow_renames_pref
            && self.branch_scope != HistoryBranchScope::All
    }

    pub(crate) fn build_query(&self) -> PathHistoryQuery {
        PathHistoryQuery {
            rel_path: self.rel_path.clone(),
            target_kind: self.target_kind,
            branch_scope: self.branch_scope.clone(),
            follow_renames: self.effective_follow_renames(),
            limit: self.limit,
        }
    }

    pub(crate) fn bump_gen_and_mark_loading(&mut self) -> u64 {
        self.history_gen = self.history_gen.wrapping_add(1).max(1);
        self.loading = true;
        self.error = None;
        self.history_gen
    }

    pub(crate) fn file_matches_target(&self, file_rel: &str) -> bool {
        match self.target_kind {
            HistoryTargetKind::File => {
                if file_rel == self.rel_path {
                    return true;
                }
                self.entries.get(self.selected_idx).is_some_and(|e| {
                    e.path_at_commit == file_rel || e.renamed_from.as_deref() == Some(file_rel)
                })
            }
            HistoryTargetKind::Directory => {
                if self.rel_path.is_empty() {
                    true
                } else {
                    file_rel == self.rel_path
                        || file_rel
                            .strip_prefix(&self.rel_path)
                            .is_some_and(|rest| rest.starts_with('/'))
                }
            }
        }
    }

    pub(crate) fn set_selected_commit_files(&mut self, files: Vec<(String, FileVcsStatus)>) {
        self.selected_commit_files = files;
        self.display_files_dirty = true;
    }

    pub(crate) fn set_only_target_files(&mut self, only: bool) {
        if self.only_target_files != only {
            self.only_target_files = only;
            self.display_files_dirty = true;
        }
    }

    pub(crate) fn ensure_display_files(&mut self) -> &[HistoryDisplayFile] {
        if self.display_files_dirty {
            self.cached_display_files.clear();
            for (rel_path, status) in &self.selected_commit_files {
                let matches_target = self.file_matches_target(rel_path);
                if self.only_target_files && !matches_target {
                    continue;
                }
                self.cached_display_files.push(HistoryDisplayFile {
                    rel_path: rel_path.clone(),
                    status: *status,
                    matches_target,
                });
            }
            self.cached_display_files
                .sort_by_key(|item| !item.matches_target);
            self.display_files_dirty = false;
        }
        &self.cached_display_files
    }

    pub(crate) fn display_files(&self) -> &[HistoryDisplayFile] {
        &self.cached_display_files
    }

    pub(crate) fn select_primary_idx(&mut self, idx: usize) -> Option<String> {
        let oid = self.entries.get(idx)?.commit.oid.clone();
        let same_row =
            self.selected_idx == idx && self.selected_oid.as_deref() == Some(oid.as_str());
        self.selected_idx = idx;
        self.selected_oid = Some(oid.clone());
        self.secondary_selected_oid = None;
        self.pending_open_diff_oid = None;
        if same_row && !self.selected_commit_files.is_empty() {
            return None;
        }
        self.selected_commit_files.clear();
        self.display_files_dirty = true;
        Some(oid)
    }

    pub(crate) fn step_selection(&mut self, down: bool) -> Option<String> {
        let next_idx = if down {
            (self.selected_idx + 1 < self.entries.len()).then_some(self.selected_idx + 1)
        } else {
            (self.selected_idx > 0 && self.selected_idx < self.entries.len())
                .then_some(self.selected_idx - 1)
        }?;
        self.nav_scroll_needed = true;
        self.select_primary_idx(next_idx)
    }

    /// Toggles secondary commit selection (`Ctrl`/`Cmd`-click) for two-commit file comparison.
    /// Returns `Some(new_primary_oid)` if promoting the secondary commit changed the primary commit.
    pub(crate) fn toggle_secondary_selection(&mut self, idx: usize) -> Option<String> {
        if self.target_kind != HistoryTargetKind::File {
            return self.select_primary_idx(idx);
        }
        let clicked_oid = self.entries.get(idx)?.commit.oid.clone();
        if idx == self.selected_idx {
            if let Some(sec_oid) = self.secondary_selected_oid.take() {
                if let Some(sec_idx) = self.entries.iter().position(|e| e.commit.oid == sec_oid) {
                    self.selected_idx = sec_idx;
                    self.selected_oid = Some(sec_oid.clone());
                    self.selected_commit_files.clear();
                    self.display_files_dirty = true;
                    return Some(sec_oid);
                }
            }
            return None;
        }
        if self.secondary_selected_oid.as_deref() == Some(clicked_oid.as_str()) {
            self.secondary_selected_oid = None;
        } else {
            self.secondary_selected_oid = Some(clicked_oid);
        }
        None
    }

    /// Sets secondary commit selection (`Shift`-click) for two-commit file comparison.
    pub(crate) fn set_shift_secondary_selection(&mut self, idx: usize) {
        if self.target_kind != HistoryTargetKind::File {
            let _ = self.select_primary_idx(idx);
            return;
        }
        if idx == self.selected_idx {
            return;
        }
        if let Some(entry) = self.entries.get(idx) {
            self.secondary_selected_oid = Some(entry.commit.oid.clone());
        }
    }

    /// Returns `(older_entry, newer_entry)` when two distinct file-history commits are selected.
    pub(crate) fn selected_compare_pair(&self) -> Option<(&PathHistoryEntry, &PathHistoryEntry)> {
        if self.target_kind != HistoryTargetKind::File {
            return None;
        }
        let sec_oid = self.secondary_selected_oid.as_deref()?;
        let primary_entry = self.entries.get(self.selected_idx)?;
        if let Some(ref sel_oid) = self.selected_oid {
            if &primary_entry.commit.oid != sel_oid {
                return None;
            }
        }
        let sec_idx = self.entries.iter().position(|e| e.commit.oid == sec_oid)?;
        if sec_idx == self.selected_idx {
            return None;
        }
        // Index 0 is newest; higher index is older.
        let older_idx = self.selected_idx.max(sec_idx);
        let newer_idx = self.selected_idx.min(sec_idx);
        Some((&self.entries[older_idx], &self.entries[newer_idx]))
    }

    pub(crate) fn apply_loaded_page(
        &mut self,
        page: PathHistoryPage,
        selected_commit_oid: Option<String>,
        selected_commit_files: Option<Vec<(String, FileVcsStatus)>>,
        error: Option<String>,
    ) -> Option<String> {
        self.loading = false;
        self.error = error;
        if self.error.is_some() && page.entries.is_empty() {
            self.entries.clear();
            self.has_more = false;
            self.selected_idx = 0;
            self.selected_oid = None;
            self.secondary_selected_oid = None;
            self.selected_commit_files.clear();
            self.display_files_dirty = true;
            self.meta_cache.sync_len(0);
            return None;
        }

        let desired_oid = self.selected_oid.clone().or_else(|| {
            self.entries
                .get(self.selected_idx)
                .map(|e| e.commit.oid.clone())
        });
        let prev_secondary = self.secondary_selected_oid.clone();

        self.entries = page.entries;
        self.has_more = page.has_more;
        self.show_graph_lanes = page.show_graph_lanes;
        self.meta_cache.sync_len(self.entries.len());
        self.display_files_dirty = true;

        if self.entries.is_empty() {
            self.selected_idx = 0;
            self.selected_oid = None;
            self.secondary_selected_oid = None;
            self.selected_commit_files.clear();
            return None;
        }

        if let Some(ref oid) = desired_oid {
            if let Some(pos) = self.entries.iter().position(|e| &e.commit.oid == oid) {
                self.selected_idx = pos;
                self.selected_oid = Some(oid.clone());
            } else {
                self.selected_idx = self.selected_idx.min(self.entries.len().saturating_sub(1));
                self.selected_oid = Some(self.entries[self.selected_idx].commit.oid.clone());
            }
        } else {
            self.selected_idx = 0;
            self.selected_oid = Some(self.entries[0].commit.oid.clone());
        }

        self.secondary_selected_oid = prev_secondary.filter(|sec| {
            self.selected_oid.as_deref() != Some(sec.as_str())
                && self.entries.iter().any(|e| &e.commit.oid == sec)
        });

        let active_oid = self.entries[self.selected_idx].commit.oid.clone();
        if selected_commit_oid.as_deref() == Some(active_oid.as_str()) {
            if let Some(files) = selected_commit_files {
                self.selected_commit_files = files;
            } else {
                self.selected_commit_files.clear();
            }
            None
        } else {
            self.selected_commit_files.clear();
            Some(active_oid)
        }
    }
}

/// Cached formatted `"<author>  YYYY-MM-DD HH:MM"` label for a single commit graph row.
#[derive(Debug, Clone)]
struct CachedCommitMeta {
    oid: String,
    timestamp: i64,
    author_date: String,
}

/// Lazy per-row metadata cache that formats UTC timestamps only for visible rows
/// and stays coherent even when `GitLogPaneState::rows` is replaced directly.
#[derive(Debug, Default)]
pub(crate) struct CommitMetaCache {
    entries: Vec<Option<CachedCommitMeta>>,
}

impl CommitMetaCache {
    pub(crate) fn sync_len(&mut self, len: usize) {
        if self.entries.len() != len {
            self.entries.resize(len, None);
        }
    }

    pub(crate) fn meta_for(&mut self, idx: usize, row: &CommitGraphRow) -> &str {
        if idx >= self.entries.len() {
            self.entries.resize(idx + 1, None);
        }
        let is_hit = self.entries[idx]
            .as_ref()
            .is_some_and(|c| c.oid == row.oid && c.timestamp == row.timestamp);
        if !is_hit {
            self.entries[idx] = Some(CachedCommitMeta {
                oid: row.oid.clone(),
                timestamp: row.timestamp,
                author_date: format_row_meta(&row.author, row.timestamp),
            });
        }
        self.entries[idx]
            .as_ref()
            .map_or("", |c| c.author_date.as_str())
    }

    #[cfg(test)]
    pub(crate) fn populated_count(&self) -> usize {
        self.entries.iter().filter(|e| e.is_some()).count()
    }
}

/// Formats a Unix timestamp (seconds) as UTC `YYYY-MM-DD HH:MM`, returning empty on invalid timestamps.
pub(crate) fn format_commit_timestamp(timestamp: i64) -> String {
    OffsetDateTime::from_unix_timestamp(timestamp).map_or_else(
        |_| String::new(),
        |dt| {
            let year = dt.year();
            let month = u8::from(dt.month());
            let day = dt.day();
            let hour = dt.hour();
            let minute = dt.minute();
            if year < 0 {
                let abs_year = year.unsigned_abs();
                format!("-{abs_year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
            } else {
                format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
            }
        },
    )
}

/// Formats the right-aligned author and date metadata string for a commit graph row.
pub(crate) fn format_row_meta(author: &str, timestamp: i64) -> String {
    let date_str = format_commit_timestamp(timestamp);
    format!("{author}  {date_str}")
}

/// Returns up to 7 Unicode scalar values of `oid` without ever panicking on non-ASCII bytes.
pub(crate) fn short_oid(oid: &str) -> &str {
    match oid.char_indices().nth(7) {
        Some((byte_idx, _)) => &oid[..byte_idx],
        None => oid,
    }
}

/// Returns the normalized short commit hash (at most 7 Unicode scalar values) for list display.
pub(crate) fn display_short_oid(row: &CommitGraphRow) -> &str {
    let raw = if row.short_oid.is_empty() {
        row.oid.as_str()
    } else {
        row.short_oid.as_str()
    };
    short_oid(raw)
}

/// Horizontal column bounds computed for a single commit list row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CommitRowColumns {
    pub(crate) content_max_x: f32,
    pub(crate) meta_x: Option<(f32, f32)>,
    pub(crate) hash_x: Option<(f32, f32)>,
}

/// Computes non-overlapping right-side `Author  Date` and `Hash` column bounds for a commit row,
/// dropping `Author  Date` first and then `Hash` when the row is too narrow.
pub(crate) fn compute_commit_row_columns(
    row_min_x: f32,
    row_max_x: f32,
    meta_w: f32,
    hash_col_w: f32,
) -> CommitRowColumns {
    const RIGHT_PAD: f32 = 14.0;
    const HASH_GAP: f32 = 12.0;
    const CONTENT_GAP: f32 = 10.0;
    const MIN_CONTENT_W: f32 = 80.0;

    let min_meta_bound = row_min_x + MIN_CONTENT_W + CONTENT_GAP;
    let hash_max_x = row_max_x - RIGHT_PAD;
    let hash_min_x = hash_max_x - hash_col_w;

    if hash_col_w <= 0.0 || hash_min_x < min_meta_bound {
        return CommitRowColumns {
            content_max_x: (row_max_x - CONTENT_GAP).max(row_min_x),
            meta_x: None,
            hash_x: None,
        };
    }

    let meta_max_x = hash_min_x - HASH_GAP;
    let meta_min_x = meta_max_x - meta_w;
    if meta_w > 0.0 && meta_min_x >= min_meta_bound {
        CommitRowColumns {
            content_max_x: (meta_min_x - CONTENT_GAP).min(row_max_x - CONTENT_GAP),
            meta_x: Some((meta_min_x, meta_max_x)),
            hash_x: Some((hash_min_x, hash_max_x)),
        }
    } else {
        CommitRowColumns {
            content_max_x: (hash_min_x - CONTENT_GAP).min(row_max_x - CONTENT_GAP),
            meta_x: None,
            hash_x: Some((hash_min_x, hash_max_x)),
        }
    }
}

/// Extracts the commit message body after the first newline, trimmed.
pub(crate) fn commit_body(message: &str) -> &str {
    message.split_once('\n').map_or("", |(_, rest)| rest.trim())
}

/// Returns `true` when `row` has a straight vertical edge through its own commit dot lane.
pub(crate) fn row_has_straight_dot_edge(row: &CommitGraphRow) -> bool {
    row.edges
        .iter()
        .any(|e| e.from_lane == row.lane && e.to_lane == row.lane)
}

/// Looks up the lane color index of an edge from `prev` landing on `lane`.
pub(crate) fn prev_incoming_edge_color(
    prev: Option<&CommitGraphRow>,
    lane: usize,
) -> Option<usize> {
    prev?
        .edges
        .iter()
        .find(|pe| pe.to_lane == lane)
        .map(|pe| pe.color_idx)
}

/// Returns `true` when `prev` routes an edge into `lane`.
pub(crate) fn prev_lane_has_incoming_edge(prev: Option<&CommitGraphRow>, lane: usize) -> bool {
    prev_incoming_edge_color(prev, lane).is_some()
}

/// Looks up the lane color index of an edge from row `idx - 1` landing on `lane`.
#[cfg(test)]
pub(crate) fn incoming_edge_color(
    rows: &[CommitGraphRow],
    idx: usize,
    lane: usize,
) -> Option<usize> {
    prev_incoming_edge_color(idx.checked_sub(1).and_then(|p| rows.get(p)), lane)
}

/// Returns `true` when row `idx - 1` routes an edge into `lane`.
#[cfg(test)]
pub(crate) fn lane_has_incoming_edge(rows: &[CommitGraphRow], idx: usize, lane: usize) -> bool {
    incoming_edge_color(rows, idx, lane).is_some()
}

/// Clamps `selected_idx` into `0..rows_len`.
pub(crate) fn clamp_selected_idx(rows_len: usize, selected_idx: &mut usize) {
    if *selected_idx >= rows_len {
        *selected_idx = rows_len.saturating_sub(1);
    }
}

/// Moves commit selection down (`down == true`) or up (`down == false`), returning the newly
/// selected OID if the selection actually changed.
pub(crate) fn step_selection(
    rows: &[CommitGraphRow],
    selected_idx: &mut usize,
    selected_oid: &mut Option<String>,
    down: bool,
) -> Option<String> {
    if down {
        if *selected_idx + 1 < rows.len() {
            *selected_idx += 1;
            let oid = rows[*selected_idx].oid.clone();
            *selected_oid = Some(oid.clone());
            return Some(oid);
        }
    } else if *selected_idx > 0 && *selected_idx < rows.len() {
        *selected_idx -= 1;
        let oid = rows[*selected_idx].oid.clone();
        *selected_oid = Some(oid.clone());
        return Some(oid);
    }
    None
}
