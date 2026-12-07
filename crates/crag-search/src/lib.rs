//! `crag-search` — In-file regex/preserve-case/context-filtered search & replace (`Ctrl+F`/`Ctrl+R`)
//! and parallel project-wide `Find & Replace in Files` (`Ctrl+Shift+F`/`Ctrl+Shift+R`).

mod in_file;
mod in_files;
mod log_filter;

#[cfg(test)]
mod tests;

pub use in_file::{
    find_all_in_buffer, lexical_filter_syntax_ready, replace_all_in_buffer,
    replace_single_in_buffer, LexicalContextFilter, MatchSpan, SearchOptions,
};
pub use in_files::{
    compute_replace_in_files, search_in_files, search_in_files_cancellable,
    search_in_files_cancellable_report, search_in_files_report, DocAnalyzer, FileMaskError,
    FileMaskFilter, FileSearchMatch, MultiFileReplaceOutcome, SearchInFilesError,
    SearchInFilesReport, SearchRunControls, SearchScope, MAX_SEARCHABLE_FILE_BYTES,
};
pub use log_filter::{
    filter_rope_lines, filter_rope_lines_cancellable, LogFilterOptions, LogFilterResult,
};
