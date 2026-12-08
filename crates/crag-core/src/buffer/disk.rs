//! Disk snapshots, optimistic external-change validation, and atomic checked file writes.

use super::encoding::FileEncoding;
use super::streaming::Hash128;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskSnapshot {
    pub len: u64,
    pub mtime: Option<SystemTime>,
    pub content_hash: u128,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpectedDiskState {
    /// Destination did not exist when captured; fail with `ExternalChange` if it now exists.
    Missing,
    /// Destination existed with this snapshot; fail with `ExternalChange` if current disk content differs or was deleted.
    Snapshot(DiskSnapshot),
    /// Capturing the destination baseline failed; checked writes must refuse until re-captured or reviewed.
    CaptureFailed(String),
}

impl DiskSnapshot {
    pub fn from_bytes_and_meta(bytes: &[u8], meta: Option<&fs::Metadata>) -> Self {
        let mut hasher = Hash128::new();
        hasher.update(bytes);
        Self {
            len: bytes.len() as u64,
            mtime: meta.and_then(|m| m.modified().ok()),
            content_hash: hasher.finish(),
        }
    }

    pub fn capture_from_path(path: &Path) -> io::Result<Option<Self>> {
        let mut file = match File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let meta = file.metadata().ok();
        let mut hasher = Hash128::new();
        let mut buf = [0u8; 64 * 1024];
        let mut read_len = 0u64;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            read_len += n as u64;
            hasher.update(&buf[..n]);
        }
        Ok(Some(Self {
            len: read_len,
            mtime: meta.as_ref().and_then(|m| m.modified().ok()),
            content_hash: hasher.finish(),
        }))
    }

    pub fn capture_state_from_path(path: &Path) -> io::Result<ExpectedDiskState> {
        Ok(match Self::capture_from_path(path)? {
            Some(snap) => ExpectedDiskState::Snapshot(snap),
            None => ExpectedDiskState::Missing,
        })
    }

    pub fn capture_expected_state_from_path(path: &Path) -> ExpectedDiskState {
        match Self::capture_from_path(path) {
            Ok(Some(snap)) => ExpectedDiskState::Snapshot(snap),
            Ok(None) => ExpectedDiskState::Missing,
            Err(err) => ExpectedDiskState::CaptureFailed(err.to_string()),
        }
    }

    pub fn matches_current(&self, current: &DiskSnapshot) -> bool {
        self.len == current.len && self.content_hash == current.content_hash
    }
}

#[derive(Debug, Clone)]
pub(crate) struct DiskConflictError {
    pub(crate) path: PathBuf,
}

impl fmt::Display for DiskConflictError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "File changed on disk externally: {}",
            self.path.display()
        )
    }
}

impl std::error::Error for DiskConflictError {}

#[derive(Debug, Clone)]
pub(crate) struct PendingTailBytesError {
    pub(crate) pending_len: usize,
    pub(crate) encoding: FileEncoding,
}

impl fmt::Display for PendingTailBytesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Save deferred: Follow Tail is waiting for the remaining bytes of an incomplete {} character ({} trailing byte(s) pending on disk)",
            self.encoding.label(),
            self.pending_len
        )
    }
}

impl std::error::Error for PendingTailBytesError {}

pub fn is_pending_tail_bytes_error(err: &io::Error) -> bool {
    err.get_ref()
        .is_some_and(<dyn std::error::Error + Send + Sync + 'static>::is::<PendingTailBytesError>)
}

#[derive(Debug)]
pub enum CheckedWriteError {
    ExternalChange { current: Option<DiskSnapshot> },
    BaselineUnavailable { reason: String },
    Io(io::Error),
}

impl fmt::Display for CheckedWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExternalChange { current: None } => {
                write!(f, "Destination file was deleted externally")
            }
            Self::ExternalChange { current: Some(_) } => {
                write!(f, "File changed on disk externally")
            }
            Self::BaselineUnavailable { reason } => {
                write!(f, "Destination baseline unavailable: {reason}")
            }
            Self::Io(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for CheckedWriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ExternalChange { .. } | Self::BaselineUnavailable { .. } => None,
            Self::Io(err) => Some(err),
        }
    }
}

pub fn is_disk_conflict_error(err: &io::Error) -> bool {
    err.get_ref()
        .is_some_and(<dyn std::error::Error + Send + Sync + 'static>::is::<DiskConflictError>)
}

pub fn validate_disk_snapshot(
    path: &Path,
    expected: Option<&DiskSnapshot>,
) -> Result<(), CheckedWriteError> {
    let state = expected.cloned().map(ExpectedDiskState::Snapshot);
    validate_expected_disk_state(path, state.as_ref())
}

pub(crate) fn validate_expected_disk_state(
    path: &Path,
    expected: Option<&ExpectedDiskState>,
) -> Result<(), CheckedWriteError> {
    let Some(exp) = expected else {
        return Ok(());
    };
    if let ExpectedDiskState::CaptureFailed(reason) = exp {
        return Err(CheckedWriteError::BaselineUnavailable {
            reason: reason.clone(),
        });
    }
    match (exp, DiskSnapshot::capture_from_path(path)) {
        (ExpectedDiskState::Snapshot(snap), Ok(Some(cur))) if !snap.matches_current(&cur) => {
            Err(CheckedWriteError::ExternalChange { current: Some(cur) })
        }
        (ExpectedDiskState::Snapshot(_), Ok(None)) => {
            Err(CheckedWriteError::ExternalChange { current: None })
        }
        (ExpectedDiskState::Missing, Ok(Some(cur))) => {
            Err(CheckedWriteError::ExternalChange { current: Some(cur) })
        }
        (_, Ok(_)) => Ok(()),
        (_, Err(err)) => Err(CheckedWriteError::Io(err)),
    }
}

#[cfg(test)]
type BeforeCheckedRenameHook = Box<dyn FnMut(&Path, &Path)>;

#[cfg(test)]
thread_local! {
    static BEFORE_CHECKED_RENAME_HOOK: std::cell::RefCell<Option<BeforeCheckedRenameHook>> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
pub(crate) fn set_before_checked_rename_hook(hook: Option<BeforeCheckedRenameHook>) {
    BEFORE_CHECKED_RENAME_HOOK.with(|cell| {
        *cell.borrow_mut() = hook;
    });
}

#[cfg(test)]
fn invoke_before_checked_rename_hook(path: &Path, tmp_path: &Path) {
    let mut hook = BEFORE_CHECKED_RENAME_HOOK.with(|cell| cell.borrow_mut().take());
    if let Some(ref mut f) = hook {
        f(path, tmp_path);
    }
}

pub fn atomic_write_checked(
    path: &Path,
    expected: Option<&DiskSnapshot>,
    bytes: &[u8],
) -> Result<DiskSnapshot, CheckedWriteError> {
    let state = expected.cloned().map(ExpectedDiskState::Snapshot);
    atomic_write_checked_state(path, state.as_ref(), bytes)
}

/// Writes and syncs a sibling temporary file first, then revalidates `expected` immediately
/// before renaming over `path` so external modifications arriving during preparation are never clobbered.
pub fn atomic_write_checked_state(
    path: &Path,
    expected: Option<&ExpectedDiskState>,
    bytes: &[u8],
) -> Result<DiskSnapshot, CheckedWriteError> {
    if let Some(ExpectedDiskState::CaptureFailed(reason)) = expected {
        return Err(CheckedWriteError::BaselineUnavailable {
            reason: reason.clone(),
        });
    }
    let target = resolve_write_target(path);
    let tmp_path =
        prepare_atomic_temp_file(&target, bytes, false).map_err(CheckedWriteError::Io)?;
    #[cfg(test)]
    invoke_before_checked_rename_hook(path, &tmp_path);
    if let Err(err) = validate_expected_disk_state(path, expected) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, &target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(CheckedWriteError::Io(err));
    }
    let meta = fs::metadata(&target).ok();
    Ok(DiskSnapshot::from_bytes_and_meta(bytes, meta.as_ref()))
}

pub(super) static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn resolve_write_target(path: &Path) -> PathBuf {
    let Ok(sym_meta) = fs::symlink_metadata(path) else {
        return path.to_path_buf();
    };
    if !sym_meta.file_type().is_symlink() {
        return path.to_path_buf();
    }
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    // Dangling symlink: resolve relative chain without canonicalize failing on missing target.
    let mut cur = path.to_path_buf();
    for _ in 0..40 {
        let Ok(link_target) = fs::read_link(&cur) else {
            break;
        };
        let next = if link_target.is_absolute() {
            link_target
        } else {
            cur.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .join(link_target)
        };
        cur = next;
        match fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => continue,
            _ => return cur,
        }
    }
    path.to_path_buf()
}

fn prepare_atomic_temp_file(
    target: &Path,
    bytes: &[u8],
    private_mode: bool,
) -> io::Result<PathBuf> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let existing_perms = fs::metadata(target).ok().map(|m| m.permissions());
    if existing_perms
        .as_ref()
        .is_some_and(fs::Permissions::readonly)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("Destination file is read-only: {}", target.display()),
        ));
    }
    let file_name = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("buffer");
    let pid = std::process::id();

    let mut tmp_path = PathBuf::new();
    let mut file_opt = None;
    for _ in 0..32 {
        let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{file_name}.textcrag-tmp-{pid}-{seq}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        if private_mode || existing_perms.is_some() {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(f) => {
                tmp_path = candidate;
                file_opt = Some(f);
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    let mut file = file_opt.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Failed to allocate unique temporary file for atomic save",
        )
    })?;

    if let Err(err) = file.write_all(bytes) {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = file.sync_all() {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    drop(file);

    if !private_mode {
        if let Some(perms) = existing_perms {
            if !perms.readonly() {
                if let Err(err) = fs::set_permissions(&tmp_path, perms) {
                    if err.kind() != io::ErrorKind::Unsupported {
                        let _ = fs::remove_file(&tmp_path);
                        return Err(err);
                    }
                }
            }
        }
    }

    Ok(tmp_path)
}

fn atomic_write_with_mode(path: &Path, bytes: &[u8], private_mode: bool) -> io::Result<()> {
    let target = resolve_write_target(path);
    let tmp_path = prepare_atomic_temp_file(&target, bytes, private_mode)?;
    if let Err(err) = fs::rename(&tmp_path, &target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// Atomically writes `bytes` to `path` via a sibling temporary file + `rename`, preserving
/// symlinks and existing non-readonly permissions and cleaning up the temp file on failure.
#[cfg(test)]
pub(crate) fn atomic_write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    atomic_write_with_mode(path, bytes, false)
}

/// Atomically writes sensitive `bytes` (e.g. Hot-Exit session or config) with `0600` permissions on Unix.
pub(crate) fn atomic_write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    atomic_write_with_mode(path, bytes, true)
}
