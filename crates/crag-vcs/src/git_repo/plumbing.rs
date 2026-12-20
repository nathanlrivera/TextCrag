//! Low-level Git plumbing: porcelain parsing, blob decoding/reading, path validation,
//! temporary/lock index guards, and index mutation helpers.

use super::{FileVcsStatus, PorcelainEntry};
use crate::diff_engine::normalize_lf;
use crate::error::{VcsError, VcsResult};
use crate::git_cli::{
    extract_cli_error, git_path, resolve_git_dir, run_git_raw, run_git_stdout,
    run_git_stdout_with_env, run_git_text, run_git_with_stdin, run_git_with_stdin_and_env,
};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) fn read_porcelain_entries_checked(workdir: &Path) -> VcsResult<Vec<PorcelainEntry>> {
    let bytes = run_git_stdout(
        workdir,
        [
            "-c",
            "core.quotepath=false",
            "status",
            "--porcelain=v1",
            "-z",
            "-uall",
        ],
    )?;
    Ok(parse_porcelain_z(&bytes))
}

pub(super) fn normalize_rel(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_string()
}

/// Resolves the `HEAD` path corresponding to `rel`: for staged renames (`orig -> rel`), returns `orig`
/// whenever `rel` does not exist in `HEAD`, otherwise returns `rel`.
pub(super) fn resolve_head_rel_for_staged_path(workdir: &Path, rel: &str) -> String {
    let rel_norm = normalize_rel(rel);
    if path_in_head(workdir, &rel_norm).unwrap_or(false) {
        return rel_norm;
    }
    for entry in read_porcelain_entries(workdir) {
        if entry.is_staged && normalize_rel(&entry.rel_path) == rel_norm {
            if let Some(orig) = entry.orig_path {
                return normalize_rel(&orig);
            }
        }
    }
    rel_norm
}

/// Reads the raw `HEAD` blob for `rel` in a single `git cat-file` invocation, falling back to
/// the original `HEAD` path when `rel` is a staged rename. Returns `(head_rel_path, raw_bytes)`.
pub(super) fn read_raw_head_blob_resolving_rename(
    workdir: &Path,
    rel: &str,
) -> Option<(String, Vec<u8>)> {
    let rel_norm = normalize_rel(rel);
    if let Some(bytes) = read_raw_head_blob(workdir, &rel_norm) {
        return Some((rel_norm, bytes));
    }
    for entry in read_porcelain_entries(workdir) {
        if entry.is_staged && normalize_rel(&entry.rel_path) == rel_norm {
            if let Some(orig) = entry.orig_path {
                let orig_norm = normalize_rel(&orig);
                return read_raw_head_blob(workdir, &orig_norm).map(|bytes| (orig_norm, bytes));
            }
        }
    }
    None
}

pub(super) fn read_porcelain_entries(workdir: &Path) -> Vec<PorcelainEntry> {
    read_porcelain_entries_checked(workdir).unwrap_or_default()
}

pub(super) fn parse_porcelain_z(bytes: &[u8]) -> Vec<PorcelainEntry> {
    let parts: Vec<&[u8]> = bytes.split(|&b| b == 0).collect();
    let mut entries = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let part = parts[i];
        i += 1;
        if part.len() < 4 || part[2] != b' ' {
            continue;
        }
        let x = part[0] as char;
        let y = part[1] as char;
        let rel_path = String::from_utf8_lossy(&part[3..]).replace('\\', "/");
        let orig_path = if matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C') {
            // `--porcelain=v1 -z` emits the original path as the next NUL-delimited token.
            if i < parts.len() {
                let p = String::from_utf8_lossy(parts[i]).replace('\\', "/");
                i += 1;
                (!p.is_empty()).then_some(p)
            } else {
                None
            }
        } else {
            None
        };
        let status = status_to_enum_xy(x, y);
        let is_conflicted = status == FileVcsStatus::Conflicted;
        let is_staged = !is_conflicted && !matches!(x, ' ' | '?' | '!');
        let has_unstaged = !is_conflicted && !matches!(y, ' ' | '!');
        let is_rename = x == 'R' || y == 'R';
        entries.push(PorcelainEntry {
            rel_path,
            orig_path,
            status,
            is_staged,
            has_unstaged,
            is_rename,
        });
    }
    entries
}

pub(super) fn status_to_enum_xy(x: char, y: char) -> FileVcsStatus {
    if x == 'U' || y == 'U' || (x == 'D' && y == 'D') || (x == 'A' && y == 'A') {
        FileVcsStatus::Conflicted
    } else if x == '?' && y == '?' {
        FileVcsStatus::Untracked
    } else if x == 'A' {
        FileVcsStatus::Added
    } else if x == 'D' || y == 'D' {
        FileVcsStatus::Deleted
    } else if x == 'R' || y == 'R' {
        FileVcsStatus::Renamed
    } else if matches!(x, 'M' | 'T' | 'C') || matches!(y, 'M' | 'T' | 'C') {
        FileVcsStatus::Modified
    } else if x == '!' && y == '!' {
        FileVcsStatus::Ignored
    } else {
        FileVcsStatus::Clean
    }
}

pub(super) fn decode_blob_text(bytes: &[u8]) -> String {
    let (text, _) = crag_core::FileEncoding::decode_auto(bytes);
    normalize_lf(&text).into_owned()
}

pub(super) fn read_raw_index_blob(workdir: &Path, rel_path: &str) -> Option<Vec<u8>> {
    let rel_norm = rel_path.replace('\\', "/");
    let spec = format!(":0:{rel_norm}");
    let out = run_git_raw(workdir, ["cat-file", "blob", &spec], None).ok()?;
    out.status.success().then_some(out.stdout)
}

pub(super) fn read_index_blob(workdir: &Path, rel_path: &str) -> Option<String> {
    let raw = read_raw_index_blob(workdir, rel_path)?;
    Some(decode_blob_text(&raw))
}

pub(super) fn read_raw_head_blob(workdir: &Path, rel_path: &str) -> Option<Vec<u8>> {
    let rel_norm = rel_path.replace('\\', "/");
    let spec = format!("HEAD:{rel_norm}");
    let out = run_git_raw(workdir, ["cat-file", "blob", &spec], None).ok()?;
    out.status.success().then_some(out.stdout)
}

pub(super) fn read_working_head_blob(workdir: &Path, rel_path: &str) -> Option<Vec<u8>> {
    let rel_norm = rel_path.replace('\\', "/");
    let spec = format!("HEAD:{rel_norm}");
    if let Ok(out) = run_git_raw(workdir, ["cat-file", "--filters", &spec], None) {
        if out.status.success() {
            return Some(out.stdout);
        }
    }
    read_raw_head_blob(workdir, &rel_norm)
}

pub(super) fn read_head_blob(workdir: &Path, rel_path: &str) -> Option<String> {
    let raw = read_raw_head_blob(workdir, rel_path)?;
    Some(decode_blob_text(&raw))
}

pub(super) enum BoundedFileContent {
    Missing,
    Text(String),
    SkippedLargeOrBinary,
}

pub(super) fn read_working_file_bounded(abs: &Path, max_bytes: u64) -> BoundedFileContent {
    let file = match fs::File::open(abs) {
        Ok(f) => f,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return BoundedFileContent::Missing;
        }
        Err(_) => return BoundedFileContent::SkippedLargeOrBinary,
    };
    let Ok(meta) = file.metadata() else {
        return BoundedFileContent::SkippedLargeOrBinary;
    };
    if !meta.is_file() {
        return BoundedFileContent::Missing;
    }
    if meta.len() > max_bytes {
        return BoundedFileContent::SkippedLargeOrBinary;
    }
    let cap = usize::try_from(meta.len()).unwrap_or(0).min(64 * 1024);
    let mut buf = Vec::with_capacity(cap);
    if file.take(max_bytes + 1).read_to_end(&mut buf).is_err() {
        return BoundedFileContent::SkippedLargeOrBinary;
    }
    if buf.len() as u64 > max_bytes || crag_core::is_likely_binary(&buf) {
        return BoundedFileContent::SkippedLargeOrBinary;
    }
    BoundedFileContent::Text(decode_blob_text(&buf))
}

#[derive(Clone)]
pub(super) enum BatchHeadBlob {
    Missing,
    Text(String),
    SkippedLargeOrBinary,
}

fn read_head_blob_bounded(workdir: &Path, rel_path: &str, max_bytes: u64) -> BatchHeadBlob {
    let rel_norm = rel_path.replace('\\', "/");
    let spec = format!("HEAD:{rel_norm}");
    let Ok(size_out) = run_git_raw(workdir, ["cat-file", "-s", &spec], None) else {
        return BatchHeadBlob::Missing;
    };
    if !size_out.status.success() {
        return BatchHeadBlob::Missing;
    }
    let Ok(size) = String::from_utf8_lossy(&size_out.stdout)
        .trim()
        .parse::<u64>()
    else {
        return BatchHeadBlob::Missing;
    };
    if size > max_bytes {
        return BatchHeadBlob::SkippedLargeOrBinary;
    }
    let Some(raw) = read_raw_head_blob(workdir, &rel_norm) else {
        return BatchHeadBlob::Missing;
    };
    if crag_core::is_likely_binary(&raw) {
        return BatchHeadBlob::SkippedLargeOrBinary;
    }
    BatchHeadBlob::Text(decode_blob_text(&raw))
}

pub(super) fn parse_batch_check_blob_line(line: &str) -> Option<(&str, u64)> {
    let line = line.trim_end_matches('\r');
    if line.ends_with(" missing") || line.ends_with(" ambiguous") {
        return None;
    }
    let mut parts = line.split_whitespace();
    let oid = parts.next()?;
    let kind = parts.next()?;
    let size_str = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if kind != "blob" || oid.len() < 40 || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let size = size_str.parse::<u64>().ok()?;
    Some((oid, size))
}

pub(super) fn read_head_blobs_batched(
    workdir: &Path,
    rel_paths: &[String],
    max_bytes: u64,
) -> HashMap<String, BatchHeadBlob> {
    let mut out = HashMap::new();
    if rel_paths.is_empty() {
        return out;
    }

    let mut batch_paths: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for rel in rel_paths {
        let rel_norm = rel.replace('\\', "/");
        if !seen.insert(rel_norm.clone()) {
            continue;
        }
        if rel_norm.contains('\n') || rel_norm.contains('\r') {
            out.insert(
                rel.clone(),
                read_head_blob_bounded(workdir, &rel_norm, max_bytes),
            );
        } else {
            batch_paths.push(rel.clone());
        }
    }
    if batch_paths.is_empty() {
        return out;
    }

    let mut check_stdin = String::new();
    for rel in &batch_paths {
        let rel_norm = rel.replace('\\', "/");
        check_stdin.push_str("HEAD:");
        check_stdin.push_str(&rel_norm);
        check_stdin.push('\n');
    }
    let Ok(check_bytes) = run_git_with_stdin(
        workdir,
        ["cat-file", "--batch-check"],
        check_stdin.as_bytes(),
    ) else {
        for rel in batch_paths {
            out.insert(
                rel.clone(),
                read_head_blob_bounded(workdir, &rel, max_bytes),
            );
        }
        return out;
    };

    let check_text = String::from_utf8_lossy(&check_bytes);
    let mut check_lines = check_text.lines();
    let mut to_fetch: Vec<(String, String)> = Vec::new();
    for rel in &batch_paths {
        let Some(line) = check_lines.next() else {
            out.insert(rel.clone(), BatchHeadBlob::Missing);
            continue;
        };
        let Some((oid, size)) = parse_batch_check_blob_line(line) else {
            out.insert(rel.clone(), BatchHeadBlob::Missing);
            continue;
        };
        if size > max_bytes {
            out.insert(rel.clone(), BatchHeadBlob::SkippedLargeOrBinary);
            continue;
        }
        to_fetch.push((rel.clone(), oid.to_string()));
    }

    if to_fetch.is_empty() {
        return out;
    }

    let mut unique_oids: Vec<String> = Vec::new();
    let mut seen_oids = std::collections::HashSet::new();
    for (_, oid) in &to_fetch {
        if seen_oids.insert(oid.clone()) {
            unique_oids.push(oid.clone());
        }
    }

    let mut fetch_stdin = String::new();
    for oid in &unique_oids {
        fetch_stdin.push_str(oid);
        fetch_stdin.push('\n');
    }
    let Ok(batch_raw) =
        run_git_with_stdin(workdir, ["cat-file", "--batch"], fetch_stdin.as_bytes())
    else {
        for (rel, _) in to_fetch {
            out.insert(
                rel.clone(),
                read_head_blob_bounded(workdir, &rel, max_bytes),
            );
        }
        return out;
    };

    let mut oid_blobs: HashMap<String, BatchHeadBlob> = HashMap::new();
    let mut cursor = 0usize;
    for oid in &unique_oids {
        if cursor >= batch_raw.len() {
            break;
        }
        let Some(nl_rel) = batch_raw[cursor..].iter().position(|&b| b == b'\n') else {
            break;
        };
        let header_raw = &batch_raw[cursor..cursor + nl_rel];
        cursor += nl_rel + 1;
        let header = String::from_utf8_lossy(header_raw);
        let Some((_resp_oid, size_u64)) = parse_batch_check_blob_line(&header) else {
            oid_blobs.insert(oid.clone(), BatchHeadBlob::Missing);
            continue;
        };
        let Ok(size) = usize::try_from(size_u64) else {
            oid_blobs.insert(oid.clone(), BatchHeadBlob::Missing);
            break;
        };
        if cursor + size > batch_raw.len() {
            oid_blobs.insert(oid.clone(), BatchHeadBlob::Missing);
            break;
        }
        let payload = &batch_raw[cursor..cursor + size];
        cursor += size;
        if batch_raw.get(cursor) == Some(&b'\r') {
            cursor += 1;
        }
        if batch_raw.get(cursor) == Some(&b'\n') {
            cursor += 1;
        }
        let blob = if crag_core::is_likely_binary(payload) {
            BatchHeadBlob::SkippedLargeOrBinary
        } else {
            BatchHeadBlob::Text(decode_blob_text(payload))
        };
        oid_blobs.insert(oid.clone(), blob);
    }

    for (rel, oid) in to_fetch {
        let blob = oid_blobs
            .get(&oid)
            .cloned()
            .unwrap_or(BatchHeadBlob::Missing);
        out.insert(rel, blob);
    }
    out
}

pub(super) fn read_raw_commit_blob(workdir: &Path, rev: &str, rel_path: &str) -> Option<Vec<u8>> {
    let rel_norm = rel_path.replace('\\', "/");
    let spec = format!("{rev}:{rel_norm}");
    let out = run_git_raw(workdir, ["cat-file", "blob", &spec], None).ok()?;
    out.status.success().then_some(out.stdout)
}

pub(super) fn read_blob_by_oid(workdir: &Path, oid: &str) -> Option<Vec<u8>> {
    if oid.is_empty() || oid.bytes().all(|b| b == b'0') {
        return None;
    }
    let out = run_git_raw(workdir, ["cat-file", "blob", oid], None).ok()?;
    out.status.success().then_some(out.stdout)
}

fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

pub(crate) fn validate_repo_rel_path(rel_path: &str) -> VcsResult<String> {
    let rel_norm = rel_path.replace('\\', "/");
    if rel_norm.is_empty()
        || rel_norm.bytes().any(|b| b < 0x20)
        || has_windows_drive_prefix(&rel_norm)
        || Path::new(&rel_norm).is_absolute()
        || Path::new(&rel_norm).components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
        || rel_norm.split('/').any(|seg| {
            let trimmed = seg.trim_end_matches(['.', ' ']);
            seg.is_empty()
                || trimmed.is_empty()
                || trimmed == "."
                || trimmed == ".."
                || trimmed.eq_ignore_ascii_case(".git")
        })
    {
        return Err(VcsError::from(format!(
            "Invalid repository-relative path: {rel_path}"
        )));
    }
    Ok(rel_norm)
}

pub(super) fn path_in_head(workdir: &Path, rel_norm: &str) -> VcsResult<bool> {
    let out = run_git_stdout(
        workdir,
        [
            "--literal-pathspecs",
            "-c",
            "core.quotepath=false",
            "ls-tree",
            "-z",
            "HEAD",
            "--",
            rel_norm,
        ],
    )?;
    Ok(!out.is_empty())
}

pub(super) fn path_in_index(workdir: &Path, rel_norm: &str) -> VcsResult<bool> {
    let out = run_git_stdout(
        workdir,
        [
            "--literal-pathspecs",
            "-c",
            "core.quotepath=false",
            "ls-files",
            "-z",
            "--",
            rel_norm,
        ],
    )?;
    Ok(!out.is_empty())
}

pub(super) fn is_same_case_only_rename(
    rel_abs: &Path,
    orig_abs: &Path,
    rel_norm: &str,
    orig_norm: &str,
) -> bool {
    if !orig_norm.eq_ignore_ascii_case(rel_norm) {
        return false;
    }
    match (fs::canonicalize(rel_abs), fs::canonicalize(orig_abs)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

pub(super) fn validate_absent_rename_source(workdir: &Path, orig_norm: &str) -> VcsResult<()> {
    let parts: Vec<&str> = orig_norm.split('/').collect();
    let mut dir_cursor = workdir.to_path_buf();
    for &dir_seg in parts.iter().take(parts.len().saturating_sub(1)) {
        dir_cursor.push(dir_seg);
        match fs::symlink_metadata(&dir_cursor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(VcsError::from(format!(
                        "Cannot revert rename: unexpected non-directory at parent of '{orig_norm}'; aborting to preserve both paths and the staged rename"
                    )));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => {
                return Err(VcsError::from(format!(
                    "Cannot inspect parent of rename source '{orig_norm}': {e}"
                )));
            }
        }
    }
    let orig_abs = workdir.join(orig_norm);
    match fs::symlink_metadata(&orig_abs) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(VcsError::from(format!(
            "Cannot revert rename: original path '{orig_norm}' already exists in the working tree; aborting to preserve both paths and the staged rename"
        ))),
        Err(e) => Err(VcsError::from(format!(
            "Cannot inspect rename source '{orig_norm}': {e}"
        ))),
    }
}

pub(super) fn is_bare_repo(workdir: &Path) -> bool {
    run_git_text(workdir, ["rev-parse", "--is-bare-repository"]).is_ok_and(|s| s.trim() == "true")
}

pub(super) fn has_head_commit(workdir: &Path) -> bool {
    run_git_raw(workdir, ["rev-parse", "--verify", "-q", "HEAD"], None)
        .is_ok_and(|o| o.status.success())
}

pub(super) fn ensure_git_author_identity(workdir: &Path) -> VcsResult<()> {
    let out = run_git_raw(workdir, ["var", "GIT_AUTHOR_IDENT"], None)?;
    if out.status.success() {
        let ident = String::from_utf8_lossy(&out.stdout);
        let trimmed = ident.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('<') {
            return Ok(());
        }
    }
    Err(VcsError::from(
        "Git author identity (user.name / user.email) is not configured. Configure it with `git config user.name` and `git config user.email`.",
    ))
}

/// Verifies `oid_hex` resolves to a commit and rejects merge commits (> 1 parent).
pub(super) fn verify_non_merge_commit(
    workdir: &Path,
    oid_hex: &str,
    operation: &str,
) -> VcsResult<String> {
    let spec = format!("{oid_hex}^{{commit}}");
    let full_oid = run_git_text(workdir, ["rev-parse", "--verify", &spec])?
        .trim()
        .to_string();
    let parents_line = run_git_text(workdir, ["rev-list", "--parents", "-n", "1", &full_oid])?;
    if parents_line.split_whitespace().count() > 2 {
        return Err(VcsError::from(format!(
            "Cannot {operation} a merge commit without specifying a mainline parent"
        )));
    }
    Ok(full_oid)
}

static GIT_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn create_exclusive_temp_dir(base_dir: &Path, prefix: &str) -> VcsResult<PathBuf> {
    for _ in 0..64 {
        let seq = GIT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = base_dir.join(format!("{prefix}-{}-{seq}", std::process::id()));
        let mut builder = fs::DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(VcsError::Io(err)),
        }
    }
    Err(VcsError::from(
        "Failed to create an exclusive temporary directory",
    ))
}

pub(super) struct TempIndexGuard {
    dir: PathBuf,
    index_path: PathBuf,
}

impl TempIndexGuard {
    pub(super) fn path(&self) -> &Path {
        &self.index_path
    }
}

impl Drop for TempIndexGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub(super) struct TempDirGuard(pub(super) PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
pub(super) type BeforeLiveIndexPublishHook = Box<dyn FnMut(&Path, &Path) -> VcsResult<()>>;

#[cfg(test)]
thread_local! {
    static BEFORE_LIVE_INDEX_PUBLISH_HOOK: std::cell::RefCell<Option<BeforeLiveIndexPublishHook>> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
pub(super) fn set_before_live_index_publish_hook(hook: Option<BeforeLiveIndexPublishHook>) {
    BEFORE_LIVE_INDEX_PUBLISH_HOOK.with(|cell| {
        *cell.borrow_mut() = hook;
    });
}

#[cfg(test)]
fn invoke_before_live_index_publish_hook(live_index: &Path, lock_path: &Path) -> VcsResult<()> {
    let mut hook = BEFORE_LIVE_INDEX_PUBLISH_HOOK.with(|cell| cell.borrow_mut().take());
    if let Some(ref mut f) = hook {
        f(live_index, lock_path)?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) type AmendLifecycleHook = Box<dyn FnMut(&Path) -> VcsResult<()>>;

#[cfg(test)]
thread_local! {
    static BEFORE_AMEND_SPAWN_HOOK: std::cell::RefCell<Option<AmendLifecycleHook>> =
        std::cell::RefCell::new(None);
    static BEFORE_AMEND_CAS_PUBLISH_HOOK: std::cell::RefCell<Option<AmendLifecycleHook>> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
pub(super) fn set_before_amend_spawn_hook(hook: Option<AmendLifecycleHook>) {
    BEFORE_AMEND_SPAWN_HOOK.with(|cell| {
        *cell.borrow_mut() = hook;
    });
}

#[cfg(test)]
pub(super) fn set_before_amend_cas_publish_hook(hook: Option<AmendLifecycleHook>) {
    BEFORE_AMEND_CAS_PUBLISH_HOOK.with(|cell| {
        *cell.borrow_mut() = hook;
    });
}

#[cfg(test)]
pub(super) fn invoke_before_amend_spawn_hook(workdir: &Path) -> VcsResult<()> {
    let mut hook = BEFORE_AMEND_SPAWN_HOOK.with(|cell| cell.borrow_mut().take());
    if let Some(ref mut f) = hook {
        f(workdir)?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn invoke_before_amend_cas_publish_hook(workdir: &Path) -> VcsResult<()> {
    let mut hook = BEFORE_AMEND_CAS_PUBLISH_HOOK.with(|cell| cell.borrow_mut().take());
    if let Some(ref mut f) = hook {
        f(workdir)?;
    }
    Ok(())
}

/// Exclusive lockfile reservation on the repository's live `.git/index` using `.git/index.lock`.
/// Only removes `.git/index.lock` on drop if this guard created it.
pub(super) struct LiveIndexLockGuard {
    live_index: PathBuf,
    lock_path: PathBuf,
    file: Option<fs::File>,
    armed: bool,
}

impl LiveIndexLockGuard {
    pub(super) fn acquire(live_index: &Path) -> VcsResult<Self> {
        let mut lock_os = OsString::from(live_index.as_os_str());
        lock_os.push(".lock");
        let lock_path = PathBuf::from(lock_os);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(file) => Ok(Self {
                live_index: live_index.to_path_buf(),
                lock_path,
                file: Some(file),
                armed: true,
            }),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(VcsError::Message(format!(
                    "Unable to create '{}': File exists. Another Git process or stale lock holds the index; HEAD and index were left untouched.",
                    lock_path.display()
                )))
            }
            Err(err) => Err(VcsError::Io(err)),
        }
    }

    pub(super) fn publish_from_index_file(&mut self, replacement_index: &Path) -> VcsResult<()> {
        let bytes = fs::read(replacement_index)?;
        let mut f = self
            .file
            .take()
            .ok_or_else(|| VcsError::from("Live index lock handle missing"))?;
        f.seek(SeekFrom::Start(0))?;
        f.set_len(0)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        drop(f);
        #[cfg(test)]
        invoke_before_live_index_publish_hook(&self.live_index, &self.lock_path)?;
        fs::rename(&self.lock_path, &self.live_index)?;
        self.armed = false;
        Ok(())
    }
}

impl Drop for LiveIndexLockGuard {
    fn drop(&mut self) {
        if self.armed {
            drop(self.file.take());
            let _ = fs::remove_file(&self.lock_path);
        }
    }
}

pub(super) fn create_replacement_index_guard(
    workdir: &Path,
    live_index: &Path,
) -> VcsResult<TempIndexGuard> {
    let fallback_tmp;
    let base_dir = match live_index.parent().filter(|p| p.exists()) {
        Some(p) => p,
        None => {
            fallback_tmp = std::env::temp_dir();
            &fallback_tmp
        }
    };
    let dir = create_exclusive_temp_dir(base_dir, "textcrag-live-repl-index")?;
    let index_path = dir.join("index");
    let guard = TempIndexGuard { dir, index_path };
    if live_index.exists() {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut dst = opts.open(guard.path())?;
        let mut src = fs::File::open(live_index)?;
        std::io::copy(&mut src, &mut dst)?;
        dst.sync_all()?;
    } else {
        let envs = [("GIT_INDEX_FILE", guard.path().as_os_str())];
        run_git_stdout_with_env(workdir, ["read-tree", "--empty"], &envs)?;
    }
    Ok(guard)
}

pub(super) fn create_temp_index_guard(
    workdir: &Path,
    base_treeish: Option<&str>,
) -> VcsResult<TempIndexGuard> {
    let live_index = git_path(workdir, "index")?;
    let parent = live_index
        .parent()
        .ok_or_else(|| VcsError::from("Could not resolve Git index directory"))?;
    fs::create_dir_all(parent)?;
    let dir = create_exclusive_temp_dir(parent, "textcrag-commit-index")?;
    let index_path = dir.join("index");
    let guard = TempIndexGuard { dir, index_path };
    if let Some(treeish) = base_treeish {
        let envs = [("GIT_INDEX_FILE", guard.path().as_os_str())];
        run_git_stdout_with_env(workdir, ["read-tree", treeish], &envs)?;
    }
    Ok(guard)
}

pub(super) fn symbolic_ref_head(workdir: &Path) -> VcsResult<Option<String>> {
    let out = run_git_raw(workdir, ["symbolic-ref", "-q", "HEAD"], None)?;
    if out.status.success() {
        let trimmed = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok((!trimmed.is_empty()).then_some(trimmed))
    } else if out.status.code() == Some(1) && out.stderr.is_empty() {
        Ok(None)
    } else {
        Err(VcsError::Git(extract_cli_error(&out)))
    }
}

pub(super) fn read_consistent_head_target(
    workdir: &Path,
) -> VcsResult<(Option<String>, Option<String>)> {
    for _ in 0..4 {
        let sym1 = symbolic_ref_head(workdir)?;
        let spec = match sym1.as_deref() {
            Some(r) => format!("{r}^{{commit}}"),
            None => "HEAD^{commit}".to_string(),
        };
        let oid_out = run_git_raw(workdir, ["rev-parse", "--verify", "-q", &spec], None)?;
        let oid = if oid_out.status.success() {
            let trimmed = String::from_utf8_lossy(&oid_out.stdout).trim().to_string();
            (!trimmed.is_empty()).then_some(trimmed)
        } else {
            None
        };
        let sym2 = symbolic_ref_head(workdir)?;
        if sym1 == sym2 {
            return Ok((sym1, oid));
        }
    }
    Err(VcsError::Message(
        "Amend aborted: HEAD is changing concurrently — refresh and review HEAD before amending"
            .to_string(),
    ))
}

pub(super) fn create_isolated_amend_gitdir_guard(
    workdir: &Path,
    pinned_head_oid: &str,
) -> VcsResult<TempDirGuard> {
    let real_git_dir = resolve_git_dir(workdir)
        .ok_or_else(|| VcsError::from("Cannot commit in an invalid or bare repository"))?;
    let commondir_bytes = if !real_git_dir.join("commondir").is_file() {
        b"..\n".to_vec()
    } else {
        let out = run_git_raw(
            workdir,
            ["rev-parse", "--path-format=absolute", "--git-common-dir"],
            None,
        )?;
        if !out.status.success() {
            return Err(VcsError::Git(extract_cli_error(&out)));
        }
        let trimmed = out.stdout.strip_suffix(b"\n").unwrap_or(&out.stdout);
        let trimmed = trimmed.strip_suffix(b"\r").unwrap_or(trimmed);
        if trimmed.is_empty() {
            return Err(VcsError::from("Could not resolve Git common directory"));
        }
        let mut raw = trimmed.to_vec();
        raw.push(b'\n');
        raw
    };
    let guard = TempDirGuard(create_exclusive_temp_dir(
        &real_git_dir,
        "textcrag-amend-gitdir",
    )?);
    fs::write(guard.0.join("commondir"), &commondir_bytes)?;
    let wt_cfg = real_git_dir.join("config.worktree");
    if wt_cfg.is_file() {
        fs::copy(&wt_cfg, guard.0.join("config.worktree"))?;
    }
    fs::write(guard.0.join("HEAD"), format!("{pinned_head_oid}\n"))?;
    Ok(guard)
}

pub(super) fn index_env_for(index_file: Option<&Path>) -> Vec<(&'static str, &OsStr)> {
    index_file.map_or_default(|p| vec![("GIT_INDEX_FILE", p.as_os_str())])
}

pub(super) fn index_has_unresolved_conflicts(
    workdir: &Path,
    index_file: Option<&Path>,
) -> VcsResult<bool> {
    let envs_buf = index_env_for(index_file);
    let out = run_git_stdout_with_env(
        workdir,
        ["-c", "core.quotepath=false", "ls-files", "-u", "-z"],
        &envs_buf,
    )?;
    Ok(!out.is_empty())
}

pub(super) fn read_index_stage0_entry(
    workdir: &Path,
    index_file: Option<&Path>,
    rel_norm: &str,
) -> Option<(String, String)> {
    let envs_buf = index_env_for(index_file);
    let bytes = run_git_stdout_with_env(
        workdir,
        [
            "--literal-pathspecs",
            "-c",
            "core.quotepath=false",
            "ls-files",
            "--stage",
            "-z",
            "--",
            rel_norm,
        ],
        &envs_buf,
    )
    .ok()?;
    for rec in bytes.split(|&b| b == 0) {
        if rec.is_empty() {
            continue;
        }
        let rec_str = String::from_utf8_lossy(rec);
        let Some((meta, path)) = rec_str.split_once('\t') else {
            continue;
        };
        if path.replace('\\', "/") != rel_norm {
            continue;
        }
        let mut parts = meta.split_whitespace();
        let (Some(mode), Some(oid), Some(stage)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if stage == "0" {
            return Some((mode.to_string(), oid.to_string()));
        }
    }
    None
}

pub(super) fn restore_path_to_head_in_index(workdir: &Path, rel_norm: &str) -> VcsResult<()> {
    restore_path_to_head_in_index_in(workdir, None, rel_norm)
}

pub(super) fn restore_path_to_head_in_index_in(
    workdir: &Path,
    index_file: Option<&Path>,
    rel_norm: &str,
) -> VcsResult<()> {
    restore_path_to_treeish_in_index_in(
        workdir,
        index_file,
        has_head_commit(workdir).then_some("HEAD"),
        rel_norm,
    )
}

pub(super) fn restore_path_to_treeish_in_index_in(
    workdir: &Path,
    index_file: Option<&Path>,
    treeish: Option<&str>,
    rel_norm: &str,
) -> VcsResult<()> {
    let rel_norm = rel_norm
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_string();
    let envs_buf = index_env_for(index_file);
    if let Some(treeish) = treeish {
        let bytes = run_git_stdout(
            workdir,
            [
                "--literal-pathspecs",
                "-c",
                "core.quotepath=false",
                "ls-tree",
                "-z",
                treeish,
                "--",
                &rel_norm,
            ],
        )?;
        for rec in bytes.split(|&b| b == 0) {
            if rec.is_empty() {
                continue;
            }
            let rec_str = String::from_utf8_lossy(rec);
            let Some((meta, path)) = rec_str.split_once('\t') else {
                continue;
            };
            if path.replace('\\', "/").trim_end_matches('/') != rel_norm {
                continue;
            }
            let mut parts = meta.split_whitespace();
            let (Some(mode), Some(obj_type), Some(oid)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if obj_type == "tree" {
                return Ok(());
            }
            if obj_type == "blob" || (obj_type == "commit" && mode == "160000") {
                let cacheinfo = format!("{mode},{oid},{rel_norm}");
                run_git_stdout_with_env(
                    workdir,
                    ["update-index", "--add", "--cacheinfo", &cacheinfo],
                    &envs_buf,
                )?;
                return Ok(());
            }
        }
    }
    run_git_stdout_with_env(
        workdir,
        [
            "--literal-pathspecs",
            "update-index",
            "--force-remove",
            "--",
            &rel_norm,
        ],
        &envs_buf,
    )?;
    Ok(())
}

/// Applies Git's working-tree-to-index conversion rules (`core.autocrlf`, `core.eol`, `.gitattributes`,
/// clean filters) using an isolated temporary object store so `.git/objects` is never dirtied on error.
pub(super) fn clean_working_bytes_for_git(
    workdir: &Path,
    rel_norm: &str,
    work_bytes: &[u8],
) -> VcsResult<Vec<u8>> {
    let obj_dir = create_exclusive_temp_dir(&std::env::temp_dir(), "textcrag-git-obj")?;
    let _guard = TempDirGuard(obj_dir.clone());
    let repo_obj_dir = git_path(workdir, "objects")?;
    let envs = [
        ("GIT_OBJECT_DIRECTORY", obj_dir.as_os_str()),
        ("GIT_ALTERNATE_OBJECT_DIRECTORIES", repo_obj_dir.as_os_str()),
    ];
    let path_arg = format!("--path={rel_norm}");
    let oid_bytes = run_git_with_stdin_and_env(
        workdir,
        ["hash-object", "-w", &path_arg, "--stdin"],
        work_bytes,
        &envs,
    )?;
    let oid = String::from_utf8_lossy(&oid_bytes).trim().to_string();
    run_git_stdout_with_env(workdir, ["cat-file", "blob", &oid], &envs)
}

pub(super) fn write_raw_blob_to_index(
    workdir: &Path,
    index_file: Option<&Path>,
    rel_norm: &str,
    raw_bytes: &[u8],
) -> VcsResult<()> {
    let rel_norm = rel_norm.replace('\\', "/");
    let file_mode = read_index_stage0_entry(workdir, index_file, &rel_norm)
        .or_else(|| {
            index_file
                .is_some()
                .then(|| read_index_stage0_entry(workdir, None, &rel_norm))
                .flatten()
        })
        .map_or_else(|| "100644".to_string(), |(m, _)| m);
    let oid_bytes = run_git_with_stdin(workdir, ["hash-object", "-w", "--stdin"], raw_bytes)?;
    let blob_oid = String::from_utf8_lossy(&oid_bytes).trim().to_string();
    let cacheinfo = format!("{file_mode},{blob_oid},{rel_norm}");
    let envs_buf = index_env_for(index_file);
    run_git_stdout_with_env(
        workdir,
        ["update-index", "--add", "--cacheinfo", &cacheinfo],
        &envs_buf,
    )?;
    Ok(())
}

pub(super) fn write_staged_text_to_index(
    workdir: &Path,
    rel_norm: &str,
    mut staged_content: String,
    raw_head: Option<&[u8]>,
    raw_working: &str,
) -> VcsResult<()> {
    // Preserve CRLF in partial-hunk staging when `core.autocrlf` is not normalizing to LF.
    let autocrlf = run_git_text(workdir, ["config", "--get", "core.autocrlf"])
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if autocrlf != "true" && autocrlf != "input" {
        let sample = raw_head.map_or_else(
            || raw_working.to_string(),
            |b| String::from_utf8_lossy(b).into_owned(),
        );
        let crlf_count = sample.matches("\r\n").count();
        let bare_lf_count = sample.matches('\n').count().saturating_sub(crlf_count);
        if crlf_count > bare_lf_count {
            staged_content = staged_content.replace('\n', "\r\n");
        }
    }

    let has_utf8_bom = raw_head.is_some_and(|b| b.starts_with(&[0xEF, 0xBB, 0xBF]));
    let blob_bytes =
        if has_utf8_bom && !staged_content.is_empty() && !staged_content.starts_with('\u{FEFF}') {
            let mut out = Vec::with_capacity(3 + staged_content.len());
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            out.extend_from_slice(staged_content.as_bytes());
            out
        } else {
            staged_content.into_bytes()
        };

    write_raw_blob_to_index(workdir, None, rel_norm, &blob_bytes)
}
