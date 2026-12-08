//! Shared path canonicalization, Windows verbatim-prefix stripping, equivalence checks,
//! and directory/file rename remapping used across `buffer`, `vfs`, and `history`.

use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Strips Windows extended-length prefixes (`\\?\` and `\\?\UNC\`) while preserving UNC/WSL paths
/// and avoiding lossy UTF-8 conversion on paths without a Windows verbatim prefix.
pub(crate) fn strip_windows_verbatim_prefix(raw: &str) -> PathBuf {
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        PathBuf::from(raw)
    }
}

fn strip_windows_verbatim_path(path: &Path) -> PathBuf {
    if let Some(s) = path.to_str() {
        if s.starts_with(r"\\?\") {
            return strip_windows_verbatim_prefix(s);
        }
    }
    path.to_path_buf()
}

fn lexical_normalize_path(path: &Path) -> PathBuf {
    let stripped = strip_windows_verbatim_path(path);
    let mut out = PathBuf::new();
    for comp in stripped.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !stripped.is_absolute() {
                    out.push(comp.as_os_str());
                }
            }
            Component::Normal(s) => out.push(s),
        }
    }
    out
}

/// Canonicalizes `path` when it exists, or canonicalizes its deepest existing ancestor while
/// normalizing `.` / `..` components and stripping Windows `\\?\` verbatim prefixes.
/// Completely nonexistent relative or bare paths fall back cleanly without inventing prefixes.
pub fn canonicalize_loose(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    if let Ok(canon) = fs::canonicalize(path) {
        return strip_windows_verbatim_path(&canon);
    }
    let normalized = lexical_normalize_path(path);
    if normalized != path {
        if let Ok(canon) = fs::canonicalize(&normalized) {
            return strip_windows_verbatim_path(&canon);
        }
    }
    let mut tail: Vec<OsString> = Vec::new();
    let mut cursor: &Path = normalized.as_path();
    while let Some(name) = cursor.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            break;
        };
        if parent.as_os_str().is_empty() {
            break;
        }
        if let Ok(canon_parent) = fs::canonicalize(parent) {
            let mut base = strip_windows_verbatim_path(&canon_parent);
            for seg in tail.into_iter().rev() {
                base.push(seg);
            }
            return base;
        }
        cursor = parent;
    }
    normalized
}

fn absolutize_for_compare(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    }
}

/// Returns `true` when `a` and `b` resolve to the same destination file, including equivalent
/// path spellings (`.`, `..`, forward/back slashes, Windows casing/verbatim prefix, symlinks).
pub fn paths_resolve_to_same_file(a: &Path, b: &Path) -> bool {
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        if ca == cb {
            return true;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if let (Ok(ma), Ok(mb)) = (fs::metadata(&ca), fs::metadata(&cb)) {
                return ma.dev() == mb.dev() && ma.ino() == mb.ino();
            }
        }
        return false;
    }
    let na = canonicalize_loose(&absolutize_for_compare(a));
    let nb = canonicalize_loose(&absolutize_for_compare(b));
    #[cfg(windows)]
    {
        na.to_string_lossy().to_lowercase() == nb.to_string_lossy().to_lowercase()
    }
    #[cfg(not(windows))]
    {
        na == nb
    }
}

/// Remaps `path` when it equals `old_c` or resides inside directory `old_c` to its new path under `new_c`.
pub(crate) fn remap_renamed_path(path: &Path, old_c: &Path, new_c: &Path) -> Option<PathBuf> {
    if path == old_c {
        return Some(new_c.to_path_buf());
    }
    path.strip_prefix(old_c).ok().map(|rel| new_c.join(rel))
}
