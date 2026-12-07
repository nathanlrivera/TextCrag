//! Pure, UI-independent helpers for diff-target resolution, rename path remapping,
//! diff file-series stepping, and 3-way merge baseline/warning evaluation.

use crate::popups::diff_and_merge::{MergeDestinationWarning, MergeDestinationWarningKind};
use crag_core::{CheckedWriteError, ExpectedDiskState, LineEnding};
use std::path::{Path, PathBuf};

/// Remaps `path` when its canonical form equals `old_canon` or lies underneath `old_canon`.
pub(in crate::app) fn remap_path_with_prefix(
    path: &Path,
    old_canon: &Path,
    new_canon: &Path,
) -> Option<PathBuf> {
    let p_canon = crag_core::canonicalize_loose(path);
    if p_canon == old_canon {
        Some(new_canon.to_path_buf())
    } else if let Ok(rel) = p_canon.strip_prefix(old_canon) {
        Some(new_canon.join(rel))
    } else {
        None
    }
}

/// Returns `true` for synthetic pane labels that should never be rewritten on file rename.
pub(in crate::app) fn is_fixed_diff_pane_label(label: &str) -> bool {
    matches!(
        label,
        "HEAD" | "Clipboard" | "Parent" | "First Parent" | "Scratch"
    ) || label.starts_with("Parent (")
        || label.starts_with("First Parent (")
}

/// Computes `(left_label, tooltip)` for a commit or two-parent merge commit diff view.
pub(in crate::app) fn commit_diff_pane_labels(
    short_oid: &str,
    rel: &str,
    old_path: Option<&str>,
    is_merge_first_parent: bool,
) -> (String, String) {
    let base_parent = if is_merge_first_parent {
        "First Parent"
    } else {
        "Parent"
    };
    let title_prefix = if is_merge_first_parent {
        format!("Merge {short_oid} (vs 1st parent)")
    } else {
        format!("Commit {short_oid}")
    };
    match old_path {
        Some(old_p) if old_p != rel => (
            format!("{base_parent} ({old_p})"),
            format!("{title_prefix} — {old_p} -> {rel}"),
        ),
        _ => (base_parent.to_string(), format!("{title_prefix} — {rel}")),
    }
}

/// Computes the updated diff-pane label after renaming `old_path` to `new_path`, or `None`
/// if `current_label` should remain unchanged.
pub(in crate::app) fn remap_diff_pane_label(
    current_label: &str,
    old_path: &Path,
    new_path: &Path,
    project_root: Option<&Path>,
) -> Option<String> {
    if is_fixed_diff_pane_label(current_label) {
        return None;
    }
    let old_name = old_path
        .file_name()
        .map_or_default(|s| s.to_string_lossy().into_owned());
    let new_name = new_path
        .file_name()
        .map_or_default(|s| s.to_string_lossy().into_owned());
    if current_label == old_name {
        Some(new_name)
    } else if let Some(root) = project_root {
        new_path
            .strip_prefix(root)
            .ok()
            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
    } else {
        None
    }
}

/// Rewrites canonical and raw path substrings inside a diff/merge deduplication key.
pub(in crate::app) fn remap_dedup_key(
    key: &str,
    old_canon_str: &str,
    new_canon_str: &str,
    old_raw_str: &str,
    new_raw_str: &str,
) -> String {
    key.replace(old_canon_str, new_canon_str)
        .replace(old_raw_str, new_raw_str)
}

/// Decides which side of a two-way diff owns a pending save to `target_path`.
/// Returns `Some(true)` for left, `Some(false)` for right, or `None` if neither matches.
pub(in crate::app) fn select_diff_target_side(
    left_matches: bool,
    right_matches: bool,
    left_dirty: bool,
    right_dirty: bool,
) -> Option<bool> {
    if left_matches && right_matches {
        Some(left_dirty && !right_dirty)
    } else if left_matches {
        Some(true)
    } else if right_matches {
        Some(false)
    } else {
        None
    }
}

/// Computes the next wrapped index in a diff file series of length `len`, returning `None`
/// when stepping is a no-op (`len <= 1`).
pub(in crate::app) fn step_series_index(current: usize, len: usize, delta: isize) -> Option<usize> {
    if len <= 1 {
        return None;
    }
    Some(((current as isize + delta).rem_euclid(len as isize)) as usize)
}

/// Resolves the [`ExpectedDiskState`] to pass to checked atomic writes during 3-way merge save.
pub(in crate::app) fn compute_merge_expected_state(
    dest_canon: &Path,
    approved_override: Option<(PathBuf, ExpectedDiskState)>,
    expected_output_path: Option<&Path>,
    expected_output_disk_state: Option<ExpectedDiskState>,
) -> ExpectedDiskState {
    if let Some((approved_path, observed)) = approved_override {
        if crag_core::canonicalize_loose(&approved_path) == dest_canon
            && !matches!(observed, ExpectedDiskState::CaptureFailed(_))
        {
            observed
        } else {
            ExpectedDiskState::CaptureFailed(
                "Approved destination path does not match save target".into(),
            )
        }
    } else if expected_output_path.is_some_and(|p| crag_core::canonicalize_loose(p) == dest_canon) {
        expected_output_disk_state.unwrap_or_else(|| {
            ExpectedDiskState::CaptureFailed("Destination baseline was not captured".into())
        })
    } else {
        ExpectedDiskState::CaptureFailed("Destination path has no captured baseline".into())
    }
}

/// Converts a failed checked file write into a user-facing [`MergeDestinationWarning`].
pub(in crate::app) fn build_merge_write_warning(
    dest: &Path,
    expected: &ExpectedDiskState,
    err: &CheckedWriteError,
) -> MergeDestinationWarning {
    match err {
        CheckedWriteError::ExternalChange { current: None } => MergeDestinationWarning {
            path: dest.to_path_buf(),
            kind: MergeDestinationWarningKind::ExternalChange {
                observed: ExpectedDiskState::Missing,
                summary: format!(
                    "Destination {} was deleted on disk — review resolution before clicking Recreate & Save",
                    dest.display()
                ),
            },
        },
        CheckedWriteError::ExternalChange { current: Some(cur) } => {
            let verb = if matches!(expected, ExpectedDiskState::Missing) {
                "appeared on disk"
            } else {
                "changed externally on disk"
            };
            MergeDestinationWarning {
                path: dest.to_path_buf(),
                kind: MergeDestinationWarningKind::ExternalChange {
                    observed: ExpectedDiskState::Snapshot(cur.clone()),
                    summary: format!(
                        "Destination {} {verb} — review resolution before clicking Overwrite & Save",
                        dest.display()
                    ),
                },
            }
        }
        CheckedWriteError::BaselineUnavailable { reason } => MergeDestinationWarning {
            path: dest.to_path_buf(),
            kind: MergeDestinationWarningKind::CaptureFailed(reason.clone()),
        },
        CheckedWriteError::Io(io_err) => MergeDestinationWarning {
            path: dest.to_path_buf(),
            kind: MergeDestinationWarningKind::CaptureFailed(io_err.to_string()),
        },
    }
}

/// Converts a failed repository merge-resolution write into a [`MergeDestinationWarning`].
pub(in crate::app) fn build_repo_merge_write_warning(
    dest: &Path,
    expected: &ExpectedDiskState,
    observed: ExpectedDiskState,
    err_msg: &str,
) -> MergeDestinationWarning {
    match (expected, observed) {
        (ExpectedDiskState::CaptureFailed(reason), _) => MergeDestinationWarning {
            path: dest.to_path_buf(),
            kind: MergeDestinationWarningKind::CaptureFailed(reason.clone()),
        },
        (_, ExpectedDiskState::CaptureFailed(reason)) => MergeDestinationWarning {
            path: dest.to_path_buf(),
            kind: MergeDestinationWarningKind::CaptureFailed(reason),
        },
        (ExpectedDiskState::Snapshot(_), ExpectedDiskState::Missing) => MergeDestinationWarning {
            path: dest.to_path_buf(),
            kind: MergeDestinationWarningKind::ExternalChange {
                observed: ExpectedDiskState::Missing,
                summary: format!(
                    "Destination {} was deleted on disk — review resolution before clicking Recreate & Save",
                    dest.display()
                ),
            },
        },
        (_, observed @ ExpectedDiskState::Snapshot(_)) => MergeDestinationWarning {
            path: dest.to_path_buf(),
            kind: MergeDestinationWarningKind::ExternalChange {
                observed,
                summary: format!(
                    "Destination {} failed validation ({err_msg}) — review resolution before clicking Overwrite & Save",
                    dest.display()
                ),
            },
        },
        (_, observed @ ExpectedDiskState::Missing) => MergeDestinationWarning {
            path: dest.to_path_buf(),
            kind: MergeDestinationWarningKind::ExternalChange {
                observed,
                summary: format!(
                    "Destination {} is missing ({err_msg}) — review before retrying",
                    dest.display()
                ),
            },
        },
    }
}

/// Converts LF-normalized text to the target [`LineEnding`] prior to encoding for disk writes.
pub(in crate::app) fn normalize_eol_for_write(text_lf: &str, eol: LineEnding) -> String {
    match eol {
        LineEnding::Lf => text_lf.to_string(),
        LineEnding::CrLf => text_lf.replace('\n', "\r\n"),
        LineEnding::Cr => text_lf.replace('\n', "\r"),
    }
}
