//! `crag-vcs` — Git workflow (host `git` CLI), 2-Way Intra-Line Diff (`similar`),
//! 3-Way Merge Conflict Resolver, Commit Graph lane layout (`Alt+3`), and Partial Hunk Staging/Commit (`Ctrl+K`).

mod diff_engine;
mod error;
mod git_cli;
mod git_graph;
mod git_repo;
mod merge3;

pub use diff_engine::{
    apply_hunk_left_to_right, apply_hunk_right_to_left,
    apply_hunk_selection_to_working_bytes_with_encoding, compute_diff, compute_diff_with_options,
    compute_gutter_hunks, rollback_hunk_selection_text, DiffHighlightMode, DiffHunk,
    DiffIgnoreMode, DiffOptions, DocumentDiff, GutterHunk, HunkKind, HunkSelection, InlineSpan,
};
pub use error::{GitCliError, VcsError, VcsResult};
pub use git_graph::{
    CommitGraphRow, GraphEdge, HistoryBranchScope, HistoryTargetKind, LogFilter, PathHistoryEntry,
    PathHistoryPage, PathHistoryQuery, RefBadge, RefKind,
};
pub use git_repo::{
    BlameLine, BranchInfo, ChangedFileEntry, CommitFileDiff, CommitFileRawDiff, FileVcsStatus,
    GitResetMode, GitWorkspace, HeadBranchStatus, PartialCommitFile, PushDestination, PushOptions,
    PushPreviewInfo, StashEntry, WorkingTreeSnapshot, MAX_CHANGED_FILE_DIFF_BYTES,
};
pub use merge3::{
    merge_non_overlapping_blobs, MergeRegion, MergeRegionKind, MergeResolution, ThreeWayDocument,
};

#[cfg(test)]
mod tests;
