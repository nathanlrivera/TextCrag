//! Scope resolution and gitignore-aware directory walking for `Find in Files`.

use super::mask::FileMaskFilter;
use crag_core::canonicalize_loose;
use ignore::WalkBuilder;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_WALKED_FILES: usize = 25_000;

#[derive(Debug, Clone)]
pub enum SearchScope {
    InProject(PathBuf),
    Directory { path: PathBuf, recursive: bool },
    OpenFiles,
    VcsChangedFiles(HashSet<PathBuf>),
}

pub(super) fn normalize_scope_path(path: &Path, project_root: Option<&Path>) -> PathBuf {
    let abs = if path.is_relative() {
        if let Some(root) = project_root {
            root.join(path)
        } else {
            path.to_path_buf()
        }
    } else {
        path.to_path_buf()
    };
    canonicalize_loose(&abs)
}

pub(super) fn collect_scope_files(
    scope: &SearchScope,
    project_root: Option<&Path>,
    canon_open: &HashMap<PathBuf, &str>,
    mask: &FileMaskFilter,
    cancel: &AtomicBool,
) -> Vec<PathBuf> {
    match scope {
        SearchScope::OpenFiles => canon_open
            .keys()
            .filter(|p| mask.matches_with_root(p, project_root))
            .cloned()
            .collect(),
        SearchScope::VcsChangedFiles(set) => {
            let mut seen = HashSet::new();
            let mut out = Vec::new();
            for p in set {
                let canon = normalize_scope_path(p, project_root);
                if canon.is_file()
                    && mask.matches_with_root(&canon, project_root)
                    && seen.insert(canon.clone())
                {
                    out.push(canon);
                }
            }
            out
        }
        SearchScope::InProject(root) => {
            let canon_scope = normalize_scope_path(root, project_root);
            walk_dir_filtered(
                &canon_scope,
                project_root.or(Some(canon_scope.as_path())),
                true,
                mask,
                cancel,
            )
        }
        SearchScope::Directory { path, recursive } => {
            let canon_scope = normalize_scope_path(path, project_root);
            walk_dir_filtered(
                &canon_scope,
                project_root.or(Some(canon_scope.as_path())),
                *recursive,
                mask,
                cancel,
            )
        }
    }
}

fn walk_dir_filtered(
    root: &Path,
    project_root: Option<&Path>,
    recursive: bool,
    mask: &FileMaskFilter,
    cancel: &AtomicBool,
) -> Vec<PathBuf> {
    let mut wb = WalkBuilder::new(root);
    wb.hidden(false)
        .git_ignore(true)
        .git_global(true)
        .filter_entry(|e| {
            let depth = e.depth();
            if depth == 0 {
                return true;
            }
            if !e.file_type().is_some_and(|t| t.is_dir()) {
                return true;
            }
            let n = e.file_name().to_string_lossy();
            if n == ".git" || n == "node_modules" {
                return false;
            }
            !(depth == 1 && n == "target")
        });
    if !recursive {
        wb.max_depth(Some(1));
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in wb.build().flatten() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if entry.file_type().is_some_and(|t| t.is_file()) {
            let canon = canonicalize_loose(entry.path());
            if mask.matches_with_root(&canon, project_root) && seen.insert(canon.clone()) {
                out.push(canon);
                if out.len() >= MAX_WALKED_FILES {
                    break;
                }
            }
        }
    }
    out
}
