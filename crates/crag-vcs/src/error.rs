//! Typed error and result definitions for `crag-vcs`.

use std::fmt;

/// Error returned when invoking or interpreting output from the host `git` CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCliError(pub String);

impl fmt::Display for GitCliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GitCliError {}

/// Error type returned by version-control operations in `crag-vcs`.
#[derive(Debug)]
pub enum VcsError {
    /// Error propagated from the host `git` CLI.
    Git(GitCliError),
    /// Filesystem, process, or stream I/O error.
    Io(std::io::Error),
    /// Commit created `commit_oid` and advanced `HEAD`, but updating the live Git index failed;
    /// callers must not blindly retry the commit and should present the recovery guidance.
    CommitIndexSyncFailed {
        commit_oid: String,
        recovery: String,
        detail: String,
    },
    /// Contextual or domain-specific error message.
    Message(String),
}

/// Convenience result alias for `crag-vcs` operations.
pub type VcsResult<T> = Result<T, VcsError>;

impl fmt::Display for VcsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Git(err) => f.write_str(&err.0),
            Self::Io(err) => write!(f, "{err}"),
            Self::CommitIndexSyncFailed {
                commit_oid,
                recovery,
                detail,
            } => write!(
                f,
                "Commit {commit_oid} created (HEAD advanced), but updating the Git index failed ({detail}); do not retry commit — recover index with: {recovery}"
            ),
            Self::Message(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for VcsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Git(err) => Some(err),
            Self::Io(err) => Some(err),
            Self::CommitIndexSyncFailed { .. } | Self::Message(_) => None,
        }
    }
}

impl From<GitCliError> for VcsError {
    fn from(err: GitCliError) -> Self {
        Self::Git(err)
    }
}

impl From<std::io::Error> for VcsError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<String> for VcsError {
    fn from(msg: String) -> Self {
        Self::Message(msg)
    }
}

impl From<&str> for VcsError {
    fn from(msg: &str) -> Self {
        Self::Message(msg.to_string())
    }
}
