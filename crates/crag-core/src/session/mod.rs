//! Hot-Exit workspace session persistence (`session.json`): preserves split tree geometry,
//! open tabs, carets, scroll positions, folds, language overrides, and unsaved/untitled buffers.

use crate::buffer::{
    atomic_write_private_file, DiskSnapshot, FileEncoding, IndentStyle, LineEnding,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

pub const SESSION_SCHEMA_VERSION: u32 = 1;

/// Persisted snapshot of the disk version a dirty buffer was last synchronized with,
/// allowing Hot-Exit recovery to detect external edits made while `TextCrag` was closed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionDiskBaseline {
    pub len: u64,
    pub content_hash_hex: String,
}

impl SessionDiskBaseline {
    pub fn from_snapshot(snap: &DiskSnapshot) -> Self {
        Self {
            len: snap.len,
            content_hash_hex: format!("{:032x}", snap.content_hash),
        }
    }

    pub fn to_snapshot(&self) -> Option<DiskSnapshot> {
        let content_hash = u128::from_str_radix(&self.content_hash_hex, 16).ok()?;
        Some(DiskSnapshot {
            len: self.len,
            mtime: None,
            content_hash,
        })
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionBuffer {
    pub session_buf_id: u64,
    pub path: Option<PathBuf>,
    pub title: String,
    pub dirty_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_baseline: Option<SessionDiskBaseline>,
    pub encoding: FileEncoding,
    #[serde(default = "default_true")]
    pub utf16_bom: bool,
    pub line_ending: LineEnding,
    pub indent_style: IndentStyle,
    pub language_override: Option<String>,
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionTab {
    pub session_buf_id: u64,
    pub carets: Vec<(usize, usize)>,
    pub primary_caret: usize,
    pub scroll_y: f32,
    pub scroll_x: f32,
    pub collapsed_folds: Vec<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionTabGroup {
    pub id: u64,
    pub active_index: usize,
    pub tabs: Vec<SessionTab>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum SessionSplitNode {
    Leaf(SessionTabGroup),
    Branch {
        horizontal: bool,
        ratio: f32,
        left: Box<SessionSplitNode>,
        right: Box<SessionSplitNode>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionState {
    pub version: u32,
    pub project_root: Option<PathBuf>,
    pub active_group_id: u64,
    pub splits: SessionSplitNode,
    pub buffers: Vec<SessionBuffer>,
}

impl SessionState {
    pub fn default_path() -> Option<PathBuf> {
        crate::config::config_dir_path().map(|d| d.join("session.json"))
    }

    pub fn save_to_path(&self, path: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        atomic_write_private_file(path, &bytes)
    }

    pub fn load_from_path(path: &Path) -> Option<Self> {
        let bytes = fs::read(path).ok()?;
        let Ok(parsed) = serde_json::from_slice::<Self>(&bytes) else {
            let backup_path = path.with_extension("json.corrupt.bak");
            let _ = fs::copy(path, &backup_path);
            return None;
        };
        if parsed.version != SESSION_SCHEMA_VERSION {
            return None;
        }
        Some(parsed)
    }

    pub fn save_default(&self) -> io::Result<()> {
        let Some(path) = Self::default_path() else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Could not resolve config directory for session state",
            ));
        };
        self.save_to_path(&path)
    }

    pub fn load_default() -> Option<Self> {
        let path = Self::default_path()?;
        Self::load_from_path(&path)
    }
}
