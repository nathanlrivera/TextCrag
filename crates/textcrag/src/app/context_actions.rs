//! Shared context-menu action helpers for [`TextCragApp`]: path copying, Project Tree & OS
//! file-manager reveal, terminal launch, directory-scoped Find/Replace, split opening,
//! clipboard/working-tree diffing, Git staging/rollback, single-buffer reload, and side tab close.

use super::{FocusTarget, PendingGitConfirm, TextCragApp};
use crate::platform_shell::{self, CopyPathKind};
use crate::popups::diff_and_merge::{DiffFileSeries, DiffPaneSpec, DiffTabSpec};
use crate::widgets::stripe::ToolWindowId;
use crag_core::{
    canonicalize_loose, format_copy_absolute_path, format_copy_file_name,
    format_copy_path_with_line, format_copy_relative_path, normalize_to_lf,
    paths_resolve_to_same_file, BufferId, CaretSet, ClipboardPayload, FileEncoding,
};
use crag_vcs::FileVcsStatus;
use std::path::{Path, PathBuf};

const MAX_CONTEXT_COMPARE_BYTES: u64 = 16 * 1024 * 1024;

impl TextCragApp {
    pub(super) fn format_path_for_copy(&self, path: &Path, kind: CopyPathKind) -> String {
        let root = self.workspace.project_root.as_deref();
        match kind {
            CopyPathKind::Absolute => format_copy_absolute_path(path),
            CopyPathKind::Relative => format_copy_relative_path(path, root),
            CopyPathKind::FileName => format_copy_file_name(path),
            CopyPathKind::WithLine(line_1based) => {
                format_copy_path_with_line(path, root, line_1based)
            }
        }
    }

    pub(super) fn copy_text_to_clipboard(&mut self, text: String, status_msg: String) {
        self.sync_clipboard_push(ClipboardPayload::plain(text));
        self.runtime.status_msg = status_msg;
    }

    pub(super) fn copy_path_to_clipboard(&mut self, path: &Path, kind: CopyPathKind) {
        let formatted = self.format_path_for_copy(path, kind);
        if formatted.is_empty() {
            return;
        }
        let status = format!("Copied path: {formatted}");
        self.copy_text_to_clipboard(formatted, status);
    }

    pub(super) fn copy_paths_to_clipboard(&mut self, paths: &[PathBuf], kind: CopyPathKind) {
        if paths.is_empty() {
            return;
        }
        if paths.len() == 1 {
            self.copy_path_to_clipboard(&paths[0], kind);
            return;
        }
        let lines: Vec<String> = paths
            .iter()
            .map(|p| self.format_path_for_copy(p, kind))
            .filter(|s| !s.is_empty())
            .collect();
        if lines.is_empty() {
            return;
        }
        let count = lines.len();
        self.copy_text_to_clipboard(lines.join("\n"), format!("Copied {count} paths"));
    }

    /// Returns `true` when `path` is lexically or canonically contained in `project_root`.
    pub(super) fn is_path_in_project(&self, path: &Path) -> bool {
        let Some(root) = self.workspace.project_root.as_deref() else {
            return false;
        };
        if path.starts_with(root) {
            return true;
        }
        let canon_root = canonicalize_loose(root);
        let canon_path = canonicalize_loose(path);
        canon_path.starts_with(&canon_root)
    }

    pub(super) fn reveal_path_in_project_tree(&mut self, path: &Path) {
        let Some(root) = self.workspace.project_root.clone() else {
            self.runtime.status_msg = "Open a project folder first to reveal files".into();
            return;
        };
        if !self.is_path_in_project(path) {
            self.runtime.status_msg = "File is outside the open project folder".into();
            return;
        }
        self.panels.open_left_tw = Some(ToolWindowId::Project);
        self.panels.project_tree.reveal_file(&root, path);
        self.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
        self.runtime.status_msg =
            format!("Revealed {}", format_copy_relative_path(path, Some(&root)));
    }

    pub(super) fn reveal_path_in_file_manager(&mut self, path: &Path) {
        let label = platform_shell::reveal_in_os_label();
        if self.runtime.in_memory_mode {
            self.runtime.status_msg = format!("{label}: {}", format_copy_absolute_path(path));
            return;
        }
        match platform_shell::reveal_in_file_manager(path) {
            Ok(()) => {
                self.runtime.status_msg = format!("{label}: {}", format_copy_file_name(path));
            }
            Err(err) => {
                self.runtime.status_msg = err;
            }
        }
    }

    pub(super) fn open_path_in_terminal(&mut self, path: &Path) {
        if self.runtime.in_memory_mode {
            self.runtime.status_msg =
                format!("Open in Terminal: {}", format_copy_absolute_path(path));
            return;
        }
        match platform_shell::open_in_terminal(path) {
            Ok(()) => {
                self.runtime.status_msg = format!(
                    "Opened terminal in {}",
                    platform_shell::resolve_terminal_dir(path)
                        .map_or_else(|_| path.display().to_string(), |d| d.display().to_string())
                );
            }
            Err(err) => {
                self.runtime.status_msg = err;
            }
        }
    }

    pub(super) fn open_find_in_directory(&mut self, dir: &Path, replace_mode: bool) {
        self.close_transient_popups();
        self.modals
            .find_in_files
            .trigger_in_directory(dir, replace_mode, None);
    }

    pub(super) fn open_file_to_the_side(
        &mut self,
        path: &Path,
        line: Option<usize>,
        col: Option<usize>,
    ) {
        if let Some(sib) = self
            .workspace
            .splits
            .sibling_group_id(self.workspace.active_group_id)
        {
            self.workspace.active_group_id = sib;
        } else {
            let has_tabs = self
                .workspace
                .splits
                .find_group(self.workspace.active_group_id)
                .is_some_and(|g| !g.tabs.is_empty());
            if has_tabs {
                self.do_split(true);
            }
        }
        self.open_file_at(path, line, col);
    }

    pub(super) fn read_text_for_context_compare(&self, path: &Path) -> Result<String, String> {
        if let Some(bid) = self.workspace.vfs.id_for_path(path) {
            if let Some(buf) = self.workspace.vfs.get(bid) {
                return Ok(buf.text());
            }
        }
        let meta = std::fs::metadata(path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        if meta.len() > MAX_CONTEXT_COMPARE_BYTES {
            return Err(format!("File too large to compare: {}", path.display()));
        }
        let bytes =
            std::fs::read(path).map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        let (decoded, _) = FileEncoding::decode_auto(&bytes);
        Ok(normalize_to_lf(&decoded).into_owned())
    }

    pub(super) fn open_compare_file_with_clipboard(&mut self, path: &Path) {
        let clip = self.current_clipboard_payload().map_or_default(|p| p.text);
        let txt = match self.read_text_for_context_compare(path) {
            Ok(t) => t,
            Err(err) => {
                self.runtime.status_msg = err;
                return;
            }
        };
        let title = format_copy_file_name(path);
        let canon = canonicalize_loose(path);
        self.open_diff_tab(DiffTabSpec {
            dedup_key: Some(format!("clipboard:path:{}", canon.display())),
            tab_title: format!("Clipboard vs {title}"),
            tooltip: format!(
                "Compare with Clipboard — {}",
                format_copy_absolute_path(path)
            ),
            left: DiffPaneSpec {
                label: "Clipboard".to_string(),
                text: &clip,
                editable: false,
            },
            right: DiffPaneSpec {
                label: title,
                text: &txt,
                editable: true,
            },
            target_right_path: Some(path.to_path_buf()),
        });
    }

    pub(super) fn open_working_tree_diff_for_path(&mut self, path: &Path) {
        let Some(git) = self.vcs.git.as_ref() else {
            self.runtime.status_msg = "No Git repository open".into();
            return;
        };
        let target_abs = path.to_path_buf();
        let fname = format_copy_file_name(&target_abs);
        let rel = git
            .repo_rel_path(&target_abs)
            .unwrap_or_else(|| fname.clone());
        let is_raster = crate::widgets::image_viewer::is_raster_image_path(&target_abs);
        let status = self
            .vcs
            .vcs_statuses
            .get(&target_abs)
            .copied()
            .or_else(|| {
                self.vcs
                    .vcs_statuses
                    .iter()
                    .find(|(k, _)| paths_resolve_to_same_file(k, &target_abs))
                    .map(|(_, &s)| s)
            })
            .unwrap_or(FileVcsStatus::Modified);
        let is_new_untracked = matches!(status, FileVcsStatus::Added | FileVcsStatus::Untracked);

        if is_raster {
            let preloaded_head = if is_new_untracked {
                Some(None)
            } else {
                git.head_file_raw_bytes_with_path(&target_abs).map(Some)
            };
            let did = self.open_diff_tab(DiffTabSpec {
                dedup_key: Some(format!("git_head:{}", target_abs.display())),
                tab_title: format!("Diff: {fname}"),
                tooltip: format!("Git Diff — {rel} (HEAD vs Working)"),
                left: DiffPaneSpec {
                    label: "HEAD".to_string(),
                    text: "",
                    editable: false,
                },
                right: DiffPaneSpec {
                    label: rel,
                    text: "",
                    editable: false,
                },
                target_right_path: Some(target_abs.clone()),
            });
            if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
                if !d.is_dirty() {
                    d.is_working_tree_git_diff = true;
                    d.staged_hunk_ids.clear();
                    d.staged_hunk_ids_key = None;
                }
            }
            self.attach_working_tree_image_diff_with_head(did, &target_abs, preloaded_head, None);
            return;
        }

        // Deleted working file: compare HEAD against empty string.
        let working_txt = self
            .read_text_for_context_compare(&target_abs)
            .unwrap_or_default();
        let head_txt = git.head_file_content(&target_abs).unwrap_or_default();
        if head_txt.is_empty() && working_txt.is_empty() && status == FileVcsStatus::Clean {
            self.runtime.status_msg = format!("No Git changes in {fname}");
            return;
        }
        let has_head_svg = Some(!is_new_untracked || !head_txt.is_empty());
        let staged = git.staged_hunk_ids(&target_abs, &working_txt);
        let did = self.open_diff_tab(DiffTabSpec {
            dedup_key: Some(format!("git_head:{}", target_abs.display())),
            tab_title: format!("Diff: {fname}"),
            tooltip: format!("Git Diff — {rel} (HEAD vs Working)"),
            left: DiffPaneSpec {
                label: "HEAD".to_string(),
                text: &head_txt,
                editable: false,
            },
            right: DiffPaneSpec {
                label: rel,
                text: &working_txt,
                editable: true,
            },
            target_right_path: Some(target_abs.clone()),
        });
        if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
            if !d.is_dirty() {
                d.is_working_tree_git_diff = true;
                if d.diff_opts == crag_vcs::DiffOptions::default() {
                    d.set_staged_hunk_ids(staged);
                } else {
                    d.staged_hunk_ids.clear();
                    d.staged_hunk_ids_key = None;
                }
            } else if d.is_working_tree_git_diff {
                d.staged_hunk_ids_key = None;
            }
            if d.nav_series.is_none() && !self.panels.commit_pane.files.is_empty() {
                let paths: Vec<PathBuf> = self
                    .panels
                    .commit_pane
                    .files
                    .iter()
                    .map(|f| f.abs_path.clone())
                    .collect();
                if let Some(index) = paths
                    .iter()
                    .position(|p| paths_resolve_to_same_file(p, &target_abs))
                {
                    d.nav_series = Some(DiffFileSeries::WorkingTree { paths, index });
                }
            }
        }
        self.attach_working_tree_image_diff_with_head(did, &target_abs, None, has_head_svg);
    }

    pub(super) fn stage_or_unstage_path(&mut self, path: &Path, stage: bool) {
        let Some(ref git) = self.vcs.git else {
            return;
        };
        let res = if stage {
            git.stage_file(path)
        } else {
            git.unstage_file(path)
        };
        match res {
            Ok(()) => {
                self.refresh_git_state();
                let verb = if stage { "Staged" } else { "Unstaged" };
                self.runtime.status_msg = format!("{verb} {}", format_copy_file_name(path));
            }
            Err(err) => {
                let verb = if stage { "staging" } else { "unstaging" };
                self.runtime.status_msg =
                    format!("Failed {verb} {}: {err}", format_copy_file_name(path));
            }
        }
    }

    pub(super) fn request_rollback_path(&mut self, path: &Path) {
        let entry = self
            .panels
            .commit_pane
            .files
            .iter()
            .find(|f| paths_resolve_to_same_file(&f.abs_path, path))
            .cloned()
            .or_else(|| {
                self.vcs.git.as_ref().and_then(|git| {
                    git.changed_files()
                        .into_iter()
                        .find(|f| paths_resolve_to_same_file(&f.abs_path, path))
                })
            });
        if let Some(entry) = entry {
            self.modals.pending_git_confirm = Some(PendingGitConfirm::RollbackFile { entry });
        } else {
            self.runtime.status_msg = format!(
                "No revertible Git changes in {}",
                format_copy_file_name(path)
            );
        }
    }

    pub(super) fn reload_single_buffer_from_disk(&mut self, bid: BufferId) {
        if self.workspace.ephemeral_buffers.contains(&bid) {
            self.runtime.status_msg = "Git revision buffers cannot be reloaded from disk".into();
            return;
        }
        let Some((title, is_dirty, has_path)) = self
            .workspace
            .vfs
            .get(bid)
            .map(|b| (b.title.clone(), b.is_dirty(), b.path.is_some()))
        else {
            return;
        };
        if !has_path {
            self.runtime.status_msg = format!("{title} has no file on disk");
            return;
        }
        if is_dirty {
            self.runtime.status_msg = format!("Cannot reload {title}: buffer has unsaved changes");
            return;
        }
        let mut map = self.collect_carets_map();
        let carets = map.entry(bid).or_insert_with(|| CaretSet::single(0));
        let res = self
            .workspace
            .vfs
            .get_mut(bid)
            .map(|b| b.reload_from_disk(carets));
        self.apply_carets_map(&map);
        match res {
            Some(Ok(())) => {
                self.clamp_open_carets_and_invalidate(bid);
                self.runtime.status_msg = format!("Reloaded {title} from disk");
            }
            Some(Err(err)) => {
                self.runtime.status_msg = format!("Failed reloading {title}: {err}");
            }
            None => {}
        }
    }

    pub(super) fn close_tabs_on_side(&mut self, gid: u64, anchor_idx: usize, to_right: bool) {
        let indices: Vec<usize> = self.workspace.splits.find_group(gid).map_or_default(|g| {
            if to_right {
                let start = anchor_idx.saturating_add(1).min(g.tabs.len());
                (start..g.tabs.len()).collect()
            } else {
                (0..anchor_idx.min(g.tabs.len())).collect()
            }
        });
        if !indices.is_empty() {
            self.request_close_multiple(gid, indices);
        }
    }

    pub(super) fn tab_buffer_path(&self, gid: u64, idx: usize) -> Option<PathBuf> {
        self.workspace
            .splits
            .find_group(gid)
            .and_then(|g| g.tabs.get(idx))
            .and_then(crate::widgets::tabs_and_splits::EditorTab::buffer_id)
            .and_then(|bid| self.workspace.vfs.get(bid))
            .and_then(|b| b.path.clone())
    }

    pub(super) fn tab_buffer_id(&self, gid: u64, idx: usize) -> Option<BufferId> {
        self.workspace
            .splits
            .find_group(gid)
            .and_then(|g| g.tabs.get(idx))
            .and_then(crate::widgets::tabs_and_splits::EditorTab::buffer_id)
    }

    pub(super) fn resolve_safe_repo_path(&self, rel: &str) -> Option<PathBuf> {
        let git = self.vcs.git.as_ref()?;
        let rel_path = Path::new(rel);
        if rel.is_empty() || rel_path.is_absolute() {
            return None;
        }
        let workdir = git.workdir();
        let joined = workdir.join(rel_path);
        if !crag_core::is_path_inside_git_workdir(&joined, workdir) {
            return None;
        }
        Some(joined)
    }
}
