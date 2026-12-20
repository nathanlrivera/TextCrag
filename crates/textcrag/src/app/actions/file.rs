//! File, project, save, reload, and application exit command handlers.

use crate::app::{FocusTarget, TextCragApp};
use crate::tool_windows::project_tree::FileOpModal;
use crate::widgets::stripe::ToolWindowId;
use crag_core::ActionId;
use std::path::PathBuf;

impl TextCragApp {
    pub(super) fn execute_file_action(&mut self, ctx: &egui::Context, action: ActionId) {
        match action {
            ActionId::NewFile => {
                let bid = self
                    .workspace
                    .vfs
                    .new_untitled(format!("Untitled-{}", self.workspace.tab_tick), "");
                self.open_buffer_in_active_group(bid);
            }
            ActionId::NewDirectory => {
                let parent_dir = self.active_start_dir().unwrap_or_else(|| {
                    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                });
                self.panels.open_left_tw = Some(ToolWindowId::Project);
                self.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
                self.panels.project_tree.file_op_modal = Some(FileOpModal::NewDir {
                    parent_dir,
                    name: String::new(),
                });
            }
            ActionId::OpenFile => {
                if let Some(path) = self.pick_file_dialog(None) {
                    self.open_file_at(&path, None, None);
                }
            }
            ActionId::OpenFolder => {
                if let Some(dir) = self.pick_folder_dialog() {
                    self.open_project_folder(dir, false);
                }
            }
            ActionId::CloseProject => {
                self.workspace.project_root = None;
                self.workspace.vfs.unwatch_root();
                self.workspace.workspace_index = crag_syntax::WorkspaceIndex::new();
                self.vcs.clear_for_project_close();
                self.diff_merge.clear_staged_hunk_caches();
                self.workers.bump_git_repo_gen();
                self.workers.bump_git_refresh_gen();
                self.workers.clear_syntax_trees();
                self.syntax.markdown_cache.clear();
                self.clear_markdown_image_cache();
                self.workspace.image_cache.clear_decoded();
                self.workers.clear_all_image_pending();
                self.panels.clear_project_ui_state();
                self.modals.clear_git_dialogs_for_project_close();
                self.modals.find_in_files.cancel_in_flight();
                self.modals.find_in_files.clear_preview();
                self.gc_unused_buffers();
                self.cfg.last_project = None;
                self.cfg.last_project_closed = true;
                self.save_config();
                self.runtime.status_msg = "Closed project".into();
            }
            ActionId::Save => {
                if let Some(mid) = self.active_merge_tab_id() {
                    if let Some(m) = self.diff_merge.merge_tabs.get(&mid) {
                        let rel = m.rel_path.clone();
                        let target = m.target_output_path.clone();
                        let resolved = m.formatted_resolved_text();
                        self.resolve_merge_tab(mid, rel, target, resolved);
                    }
                } else if let Some(did) = self.active_diff_tab_id() {
                    let pending = self.diff_merge.diff_tabs.get_mut(&did).map_or_default(|d| {
                        if d.editing_unified_line.is_some() {
                            ctx.request_repaint();
                        }
                        d.commit_unified_inline_edit();
                        d.collect_pending_saves()
                    });
                    for (path, txt) in pending {
                        self.apply_diff_changes(did, path, txt);
                    }
                } else if let Some(bid) = self.active_buffer_id() {
                    self.save_buffer_by_id(bid);
                }
            }
            ActionId::SaveAs => {
                if let Some(bid) = self.active_buffer_id() {
                    self.save_buffer_as_by_id(bid);
                }
            }
            ActionId::SaveAll => {
                for d in self.diff_merge.diff_tabs.values_mut() {
                    if d.editing_unified_line.is_some() {
                        d.commit_unified_inline_edit();
                        ctx.request_repaint();
                    }
                }
                let mut dirty_dids: Vec<_> = self
                    .diff_merge
                    .diff_tabs
                    .iter()
                    .filter(|(&did, d)| {
                        self.workspace.splits.contains_diff_tab(did) && d.is_dirty()
                    })
                    .map(|(&did, _)| did)
                    .collect();
                dirty_dids.sort_by_key(|d| d.0);
                let mut extra_saved = 0usize;
                let mut extra_err: Option<String> = None;
                for did in dirty_dids {
                    let pending = self.diff_merge.diff_tabs.get_mut(&did).map_or_default(|d| {
                        d.commit_unified_inline_edit();
                        d.collect_pending_saves()
                    });
                    for (path, txt) in pending {
                        if self.apply_diff_changes(did, path, txt) {
                            extra_saved += 1;
                        } else if extra_err.is_none() {
                            extra_err = Some(self.runtime.status_msg.clone());
                        }
                    }
                }
                let mut dirty_mids: Vec<_> = self
                    .diff_merge
                    .merge_tabs
                    .iter()
                    .filter(|(&mid, m)| {
                        self.workspace.splits.contains_merge_tab(mid) && m.is_dirty()
                    })
                    .map(|(&mid, _)| mid)
                    .collect();
                dirty_mids.sort_by_key(|m| m.0);
                for mid in dirty_mids {
                    if let Some(m) = self.diff_merge.merge_tabs.get(&mid) {
                        let rel = m.rel_path.clone();
                        let target = m.target_output_path.clone();
                        let resolved = m.formatted_resolved_text();
                        if self.resolve_merge_tab(mid, rel, target, resolved) {
                            extra_saved += 1;
                        } else if extra_err.is_none() {
                            extra_err = Some(self.runtime.status_msg.clone());
                        }
                    }
                }
                let mut map = self.collect_carets_map();
                let batch = self.workspace.vfs.save_all(&self.cfg, &mut map, "Save All");
                let vfs_saved = batch.saved.len();
                let vfs_had_errors = !batch.errors.is_empty();
                self.apply_carets_map(&map);
                self.record_saved_batch(batch);
                if let Some(err_msg) = extra_err {
                    self.runtime.status_msg = err_msg;
                } else if extra_saved > 0 && !vfs_had_errors {
                    let total = extra_saved + vfs_saved;
                    self.runtime.status_msg = format!("Saved {total} file(s)");
                }
            }
            ActionId::ReloadAllFromDisk => {
                let n = self.reload_all_buffers_from_disk_and_invalidate();
                self.refresh_git_state();
                self.runtime.status_msg = format!("Reloaded {n} clean buffer(s) from disk");
            }
            ActionId::RevealInFileManager => {
                let target = self
                    .active_buffer_id()
                    .and_then(|bid| self.workspace.vfs.get(bid))
                    .and_then(|b| b.path.clone())
                    .or_else(|| self.workspace.project_root.clone());
                if let Some(path) = target {
                    self.reveal_path_in_file_manager(&path);
                } else {
                    self.runtime.status_msg = "No file or project folder open to reveal".into();
                }
            }
            ActionId::OpenInTerminal => {
                let target = self
                    .active_buffer_id()
                    .and_then(|bid| self.workspace.vfs.get(bid))
                    .and_then(|b| b.path.clone())
                    .or_else(|| self.workspace.project_root.clone());
                if let Some(path) = target {
                    self.open_path_in_terminal(&path);
                } else {
                    self.runtime.status_msg = "No file or project folder open for terminal".into();
                }
            }
            ActionId::ExitApp => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
    }
}
