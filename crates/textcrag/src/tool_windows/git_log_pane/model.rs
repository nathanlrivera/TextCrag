//! Pure commit-graph layout helpers, cached timestamp formatting, and selection
//! transitions for the `Git` log panel.

use crag_vcs::CommitGraphRow;
use time::OffsetDateTime;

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

/// Looks up the lane color index of an edge from row `idx - 1` landing on `lane`.
pub(crate) fn incoming_edge_color(
    rows: &[CommitGraphRow],
    idx: usize,
    lane: usize,
) -> Option<usize> {
    let prev = idx.checked_sub(1).and_then(|p| rows.get(p))?;
    prev.edges
        .iter()
        .find(|pe| pe.to_lane == lane)
        .map(|pe| pe.color_idx)
}

/// Returns `true` when row `idx - 1` routes an edge into `lane`.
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
