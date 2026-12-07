//! Pure breadcrumb segment builder and cached directory-probe state for the navigation bar.

use std::path::{Path, PathBuf};

/// A single resolved breadcrumb segment in the navigation bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BreadcrumbSegment {
    pub(super) path: PathBuf,
    pub(super) label: String,
    pub(super) is_dir: bool,
}

/// Cached breadcrumb trail keyed by `(project_root, active_file)` so `Path::is_dir()`
/// OS syscalls only run when the active path actually changes rather than every frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CachedBreadcrumbs {
    pub(super) root: PathBuf,
    pub(super) active_file: Option<PathBuf>,
    pub(super) segments: Vec<BreadcrumbSegment>,
}

impl CachedBreadcrumbs {
    pub(super) fn matches(&self, root: &Path, active_file: Option<&Path>) -> bool {
        self.root == root && self.active_file.as_deref() == active_file
    }

    /// Builds breadcrumb segments from `root` and optional `active_file`, probing directory
    /// status through `is_dir` once per segment.
    pub(super) fn build(
        root: &Path,
        active_file: Option<&Path>,
        mut is_dir: impl FnMut(&Path) -> bool,
    ) -> Self {
        let root_name = root.file_name().map_or_else(
            || root.to_string_lossy().into_owned(),
            |s| s.to_string_lossy().into_owned(),
        );
        let rel_parts: Vec<PathBuf> = if let Some(file) = active_file {
            if let Ok(rel) = file.strip_prefix(root) {
                let mut acc = root.to_path_buf();
                let mut list = vec![acc.clone()];
                for comp in rel.components() {
                    acc.push(comp);
                    list.push(acc.clone());
                }
                list
            } else {
                vec![root.to_path_buf(), file.to_path_buf()]
            }
        } else {
            vec![root.to_path_buf()]
        };

        let segments = rel_parts
            .into_iter()
            .enumerate()
            .map(|(idx, seg_path)| {
                let label = if idx == 0 {
                    root_name.clone()
                } else {
                    seg_path.file_name().map_or_else(
                        || seg_path.to_string_lossy().into_owned(),
                        |s| s.to_string_lossy().into_owned(),
                    )
                };
                let seg_is_dir = is_dir(&seg_path);
                BreadcrumbSegment {
                    path: seg_path,
                    label,
                    is_dir: seg_is_dir,
                }
            })
            .collect();

        Self {
            root: root.to_path_buf(),
            active_file: active_file.map(Path::to_path_buf),
            segments,
        }
    }
}
