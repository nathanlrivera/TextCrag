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

fn components_equal(a: Component<'_>, b: Component<'_>) -> bool {
    #[cfg(windows)]
    {
        match (a, b) {
            (Component::Prefix(pa), Component::Prefix(pb)) => {
                pa.as_os_str().to_string_lossy().to_lowercase()
                    == pb.as_os_str().to_string_lossy().to_lowercase()
            }
            (Component::Normal(na), Component::Normal(nb)) => {
                na.to_string_lossy().to_lowercase() == nb.to_string_lossy().to_lowercase()
            }
            _ => a == b,
        }
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

/// Returns `true` when `path` equals `workdir` or is lexically underneath `workdir`
/// (comparing components case-insensitively on Windows), without performing OS syscalls.
/// Returns `false` if `workdir` is empty or if the relative suffix contains a `.git` segment.
pub fn is_path_inside_git_workdir(path: &Path, workdir: &Path) -> bool {
    if path.as_os_str().is_empty() || workdir.as_os_str().is_empty() {
        return false;
    }
    let norm_path = lexical_normalize_path(path);
    let norm_workdir = lexical_normalize_path(workdir);
    let mut p_comps = norm_path.components();
    let mut had_workdir_comp = false;
    for wc in norm_workdir.components() {
        had_workdir_comp = true;
        let Some(pc) = p_comps.next() else {
            return false;
        };
        if !components_equal(pc, wc) {
            return false;
        }
    }
    if !had_workdir_comp {
        return false;
    }
    for rem in p_comps {
        match rem {
            Component::ParentDir => return false,
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                let trimmed = s.trim_end_matches(['.', ' ']);
                if trimmed.eq_ignore_ascii_case(".git") {
                    return false;
                }
            }
            Component::Prefix(_) | Component::RootDir | Component::CurDir => {}
        }
    }
    true
}

/// Strips Windows verbatim prefixes (`\\?\` / `\\?\UNC\`) and normalizes `.` / `..` segments
/// without issuing OS syscalls, preserving native path separators.
pub fn format_copy_absolute_path(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        return String::new();
    }
    lexical_normalize_path(path).to_string_lossy().into_owned()
}

fn relative_suffix_lexical(path: &Path, root: &Path) -> Option<String> {
    if path.as_os_str().is_empty() || root.as_os_str().is_empty() {
        return None;
    }
    let norm_path = lexical_normalize_path(path);
    let norm_root = lexical_normalize_path(root);
    let mut p_comps = norm_path.components();
    let mut had_root_comp = false;
    for rc in norm_root.components() {
        had_root_comp = true;
        let pc = p_comps.next()?;
        if !components_equal(pc, rc) {
            return None;
        }
    }
    if !had_root_comp {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for rem in p_comps {
        match rem {
            Component::Normal(seg) => parts.push(seg.to_string_lossy().into_owned()),
            Component::ParentDir => return None,
            Component::Prefix(_) | Component::RootDir | Component::CurDir => {}
        }
    }
    if parts.is_empty() {
        Some(".".to_string())
    } else {
        Some(parts.join("/"))
    }
}

/// Formats `path` relative to `project_root` using POSIX `/` separators when contained inside
/// `project_root` (matching case-insensitively on Windows and stripping `\\?\` prefixes).
/// Falls back to `canonicalize_loose` for symlinked roots, and to [`format_copy_absolute_path`]
/// when `project_root` is `None` or does not contain `path`.
pub fn format_copy_relative_path(path: &Path, project_root: Option<&Path>) -> String {
    if path.as_os_str().is_empty() {
        return String::new();
    }
    if let Some(root) = project_root {
        if let Some(rel) = relative_suffix_lexical(path, root) {
            return rel;
        }
        let canon_path = canonicalize_loose(path);
        let canon_root = canonicalize_loose(root);
        if let Some(rel) = relative_suffix_lexical(&canon_path, &canon_root) {
            return rel;
        }
    }
    format_copy_absolute_path(path)
}

/// Formats `path` with a 1-based line suffix (`<relative-or-absolute>:<line>`).
pub fn format_copy_path_with_line(
    path: &Path,
    project_root: Option<&Path>,
    line_1based: usize,
) -> String {
    format!(
        "{}:{}",
        format_copy_relative_path(path, project_root),
        line_1based.max(1)
    )
}

/// Returns the final filename component of `path`, falling back to [`format_copy_absolute_path`].
pub fn format_copy_file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || format_copy_absolute_path(path),
        |n| n.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_copy_helpers_cover_relative_outside_line_and_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let file = root.join("src").join("sub").join("main.rs");
        fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        fs::write(&file, "fn main() {}\n").expect("write");

        assert_eq!(
            format_copy_relative_path(&file, Some(root)),
            "src/sub/main.rs"
        );
        assert_eq!(format_copy_relative_path(root, Some(root)), ".");
        assert_eq!(
            format_copy_path_with_line(&file, Some(root), 42),
            "src/sub/main.rs:42"
        );
        assert_eq!(
            format_copy_path_with_line(&file, Some(root), 0),
            "src/sub/main.rs:1"
        );
        assert_eq!(format_copy_file_name(&file), "main.rs");

        let other = tempfile::tempdir().expect("other tempdir");
        let outside = other.path().join("ext.txt");
        let rel_outside = format_copy_relative_path(&outside, Some(root));
        assert_eq!(rel_outside, format_copy_absolute_path(&outside));
        assert_eq!(
            format_copy_relative_path(&outside, None),
            format_copy_absolute_path(&outside)
        );
        assert_eq!(format_copy_absolute_path(Path::new("")), "");
        assert_eq!(format_copy_relative_path(Path::new(""), Some(root)), "");
    }

    #[cfg(windows)]
    #[test]
    fn format_copy_helpers_strip_verbatim_and_match_case_on_windows() {
        let verbatim = Path::new(r"\\?\C:\Repo\src\lib.rs");
        let root_lower = Path::new(r"c:\repo");
        assert_eq!(format_copy_absolute_path(verbatim), r"C:\Repo\src\lib.rs");
        assert_eq!(
            format_copy_relative_path(verbatim, Some(root_lower)),
            "src/lib.rs"
        );
        assert_eq!(
            format_copy_path_with_line(verbatim, Some(root_lower), 7),
            "src/lib.rs:7"
        );
        assert_eq!(format_copy_file_name(verbatim), "lib.rs");
    }
}
