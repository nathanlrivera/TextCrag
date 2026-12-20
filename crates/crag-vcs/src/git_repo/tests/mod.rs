//! Shared test harness and modular test suites for [`super::GitWorkspace`].

mod binary_blobs;
mod branches_merge_ops;
mod commit_and_partial;
mod discovery_and_status;
mod hunk_staging_and_revert;
mod push_options_and_remote;

use super::{GitWorkspace, PartialCommitFile};
use crate::git_cli::{run_git_text, run_git_with_stdin};
use std::path::Path;

pub(super) fn commit_parent_count(dir: &Path, oid: &str) -> usize {
    let line = run_git_text(dir, ["rev-list", "--parents", "-n", "1", oid]).unwrap();
    line.split_whitespace().count().saturating_sub(1)
}

pub(super) fn head_oid(dir: &Path) -> String {
    run_git_text(dir, ["rev-parse", "HEAD"])
        .unwrap()
        .trim()
        .to_string()
}

pub(super) fn hash_blob(dir: &Path, data: &[u8]) -> String {
    let out = run_git_with_stdin(dir, ["hash-object", "-w", "--stdin"], data).unwrap();
    String::from_utf8_lossy(&out).trim().to_string()
}

pub(super) fn init_configured_repo() -> (tempfile::TempDir, GitWorkspace) {
    let dir = tempfile::tempdir().unwrap();
    let ws = GitWorkspace::init_repo(dir.path()).unwrap();
    ws.set_local_test_identity("Crag Tester", "tester@textcrag.local")
        .unwrap();
    (dir, ws)
}

pub(super) fn commit_whole(ws: &GitWorkspace, rel_paths: &[&str], msg: &str) -> String {
    let sels: Vec<PartialCommitFile> = rel_paths
        .iter()
        .map(|p| PartialCommitFile {
            rel_path: (*p).to_string(),
            selected_hunks: None,
        })
        .collect();
    ws.commit_partial(&sels, msg, false).unwrap()
}
