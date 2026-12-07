//! Pure query, file-mask, selection, and virtualized scroll-offset model for [`super::FindInFilesDialog`].

use crag_search::{
    FileMaskFilter, FileSearchMatch, SearchInFilesError, SearchInFilesReport,
    MAX_SEARCHABLE_FILE_BYTES,
};

/// Maximum number of matches retained and displayed in the match list.
pub(super) const MAX_DISPLAY_MATCHES: usize = 2000;

/// Limit passed to `crag_search` so we detect truncation cleanly (`> MAX_DISPLAY_MATCHES`).
pub(super) const SEARCH_FETCH_LIMIT: usize = MAX_DISPLAY_MATCHES + 1;

/// Normalized outcome of applying a synchronous or asynchronous search result.
pub(super) struct SearchResultUpdate {
    pub(super) matches: Vec<FileSearchMatch>,
    pub(super) skipped_oversized_files: Vec<String>,
    pub(super) truncated: bool,
    pub(super) regex_error: Option<String>,
    pub(super) mask_error: Option<String>,
    pub(super) invalidate_preview: bool,
}

/// Pure query/mask/selection helpers decoupled from `egui`.
pub(super) struct FindInFilesModel;

impl FindInFilesModel {
    /// Returns `true` when `initial_query` is a valid non-empty single-line seed query.
    pub(super) fn should_accept_initial_query(q: &str) -> bool {
        !q.is_empty() && !q.contains('\n')
    }

    /// Validates a comma-separated glob file mask (`*.rs, !*test*`).
    pub(super) fn validate_file_mask(mask: &str) -> Result<(), String> {
        FileMaskFilter::parse(mask)
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    /// Applies a `crag_search` result into a normalized [`SearchResultUpdate`].
    pub(super) fn apply_search_result(
        res: Result<SearchInFilesReport, SearchInFilesError>,
    ) -> SearchResultUpdate {
        match res {
            Ok(mut report) => {
                let truncated = report.matches.len() > MAX_DISPLAY_MATCHES;
                report.matches.truncate(MAX_DISPLAY_MATCHES);
                SearchResultUpdate {
                    matches: report.matches,
                    skipped_oversized_files: report.skipped_oversized_files,
                    truncated,
                    regex_error: None,
                    mask_error: None,
                    invalidate_preview: true,
                }
            }
            Err(SearchInFilesError::InvalidMask(err)) => SearchResultUpdate {
                matches: Vec::new(),
                skipped_oversized_files: Vec::new(),
                truncated: false,
                regex_error: None,
                mask_error: Some(err.to_string()),
                invalidate_preview: false,
            },
            Err(SearchInFilesError::Regex(err)) => SearchResultUpdate {
                matches: Vec::new(),
                skipped_oversized_files: Vec::new(),
                truncated: false,
                regex_error: Some(err.to_string()),
                mask_error: None,
                invalidate_preview: false,
            },
        }
    }

    /// Clamps `selected` into `0..len` (or `0` when `len == 0`).
    pub(super) fn clamp_selection(selected: usize, len: usize) -> usize {
        if len == 0 {
            0
        } else {
            selected.min(len - 1)
        }
    }

    /// Advances selection by one row with wrap-around.
    pub(super) fn step_selection_down(selected: usize, len: usize) -> usize {
        if len == 0 {
            0
        } else {
            (selected + 1) % len
        }
    }

    /// Moves selection back by one row with wrap-around.
    pub(super) fn step_selection_up(selected: usize, len: usize) -> usize {
        if len == 0 {
            0
        } else {
            (selected + len - 1) % len
        }
    }

    /// Computes a vertical scroll offset that keeps `selected` fully visible inside a
    /// `viewport_h`-tall virtualized list of `total_rows` rows each `row_h` tall.
    pub(super) fn scroll_offset_for_row(
        selected: usize,
        row_h: f32,
        cur_offset: f32,
        viewport_h: f32,
        total_rows: usize,
    ) -> f32 {
        let total_h = (total_rows as f32) * row_h;
        let max_scroll = (total_h - viewport_h).max(0.0);
        let row_top = (selected as f32) * row_h;
        let row_bot = row_top + row_h;
        let mut desired = cur_offset.clamp(0.0, max_scroll);
        if row_bot > desired + viewport_h {
            desired = (row_bot - viewport_h).min(max_scroll);
        }
        if row_top < desired {
            desired = row_top.max(0.0);
        }
        desired
    }

    /// Returns `true` when "Replace All" may be executed safely.
    pub(super) fn can_replace_all(
        is_searching: bool,
        match_count: usize,
        mask_error: Option<&str>,
        regex_error: Option<&str>,
    ) -> bool {
        !is_searching && match_count > 0 && mask_error.is_none() && regex_error.is_none()
    }

    /// Formats the match-count status label.
    pub(super) fn match_count_label(truncated: bool, match_count: usize) -> String {
        if truncated {
            format!("{MAX_DISPLAY_MATCHES}+ matches (showing first {MAX_DISPLAY_MATCHES})")
        } else {
            format!("{match_count} matches found")
        }
    }

    /// Formats a concise warning label and tooltip when closed files exceed [`MAX_SEARCHABLE_FILE_BYTES`].
    pub(super) fn skipped_oversized_summary(skipped: &[String]) -> Option<(String, String)> {
        if skipped.is_empty() {
            return None;
        }
        let limit_mib = MAX_SEARCHABLE_FILE_BYTES / (1024 * 1024);
        let label = if skipped.len() == 1 {
            format!("1 closed file > {limit_mib} MiB skipped")
        } else {
            format!("{} closed files > {limit_mib} MiB skipped", skipped.len())
        };
        let preview: Vec<&str> = skipped.iter().take(10).map(String::as_str).collect();
        let more = skipped.len().saturating_sub(preview.len());
        let list_text = if more > 0 {
            format!("{} (+{more} more)", preview.join(", "))
        } else {
            preview.join(", ")
        };
        let tooltip = format!(
            "Skipped closed file(s) larger than {limit_mib} MiB (open a file to search its contents): {list_text}"
        );
        Some((label, tooltip))
    }
}
