//! Git repository, VCS hunk navigation/rollback, blame, stash, and diff-comparison
//! command handlers.

use crate::app::TextCragApp;
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use crate::widgets::editor_viewport::editor_line_height;
use crate::widgets::stripe::ToolWindowId;
use crag_core::{ActionId, BufferId, CaretSet, TextBuffer};
use crag_vcs::GitWorkspace;
use std::sync::Arc;

impl TextCragApp {
    pub(super) fn execute_git_action(&mut self, action: ActionId) {
        match action {
            ActionId::GitCommit => self.toggle_tool_window(ToolWindowId::Commit),
            ActionId::GitPush => {
                self.open_push_dialog();
            }
            ActionId::GitPull => {
                if self.vcs.git.is_some() {
                    if self.workers.is_git_network_in_flight() {
                        self.runtime.status_msg =
                            "Git network operation already in progress...".into();
                    } else {
                        self.close_transient_popups();
                        self.modals.update_dialog.open = true;
                    }
                }
            }
            ActionId::GitFetch => {
                self.request_git_fetch();
            }
            ActionId::GitBranchesPopup => {
                self.close_transient_popups();
                self.refresh_git_state();
                self.modals.branches_popup.open = true;
            }
            ActionId::GitRevertLines => {
                if let Some(bid) = self.active_buffer_id() {
                    self.ensure_gutter_hunks_fresh(bid);
                    let cur_line = self
                        .workspace
                        .splits
                        .find_group(self.workspace.active_group_id)
                        .and_then(|g| g.active_tab())
                        .and_then(|t| {
                            self.workspace
                                .vfs
                                .get(bid)
                                .map(|b| b.char_to_line_col(t.view.carets.primary().head).0)
                        })
                        .unwrap_or(0);
                    let hunk_sel = self
                        .vcs
                        .gutter_hunk_cache
                        .get(&bid)
                        .and_then(|(_, hs)| {
                            hs.iter()
                                .find(|h| cur_line >= h.start_line && cur_line <= h.end_line)
                                .or_else(|| hs.first())
                        })
                        .map(|h| h.selection.clone());
                    if let Some(sel) = hunk_sel {
                        self.rollback_hunk_in_buffer(bid, &sel);
                    }
                }
            }
            ActionId::NextVcsChange | ActionId::PrevVcsChange => {
                let fwd = action == ActionId::NextVcsChange;
                if let Some(bid) = self.active_buffer_id() {
                    self.ensure_gutter_hunks_fresh(bid);
                    let hunks: Arc<[crag_vcs::GutterHunk]> = self
                        .vcs
                        .gutter_hunk_cache
                        .get(&bid)
                        .map_or_else(|| Arc::from([]), |(_, h)| Arc::clone(h));
                    let lh = editor_line_height(&self.cfg);
                    self.with_active_editor(|buf, tab, _, _| {
                        let (cur, _) = buf.char_to_line_col(tab.view.carets.primary().head);
                        let target = if fwd {
                            hunks
                                .iter()
                                .find(|h| h.start_line > cur)
                                .or_else(|| hunks.first())
                        } else {
                            hunks
                                .iter()
                                .rev()
                                .find(|h| h.start_line < cur)
                                .or_else(|| hunks.last())
                        };
                        if let Some(h) = target {
                            tab.view.carets =
                                CaretSet::single(buf.line_col_to_char(h.start_line, 0));
                            tab.view.scroll_to_line(h.start_line, lh);
                        }
                    });
                }
            }
            ActionId::GitShowBlame => {
                if let Some(bid) = self.active_buffer_id() {
                    let path_opt = self.workspace.vfs.get(bid).and_then(|b| b.path.clone());
                    let mut turning_on = false;
                    self.with_active_editor(|_, tab, _, _| {
                        tab.view.show_blame = !tab.view.show_blame;
                        turning_on = tab.view.show_blame;
                    });
                    if turning_on {
                        if let Some(p) = path_opt {
                            self.request_blame_file(p);
                        }
                    }
                }
            }
            ActionId::GitShowHistory => {
                if let Some(path) = self
                    .active_buffer_id()
                    .and_then(|bid| self.workspace.vfs.get(bid))
                    .and_then(|b| b.path.clone())
                {
                    self.open_path_history(&path, false);
                } else {
                    self.runtime.status_msg =
                        "Save the file inside a Git repository to view its history".into();
                }
            }
            ActionId::GitStashChanges => {
                if self.vcs.git.is_some() {
                    self.close_transient_popups();
                    self.modals.stash_dialog.unstash_mode = false;
                    self.modals.stash_dialog.open = true;
                }
            }
            ActionId::GitUnstashChanges => {
                if self.vcs.git.is_some() {
                    self.close_transient_popups();
                    self.modals.stash_dialog.unstash_mode = true;
                    self.modals.stash_dialog.open = true;
                    self.request_stash_list();
                }
            }
            ActionId::GitInitRepo => {
                if let Some(root) = self.workspace.project_root.clone() {
                    match GitWorkspace::init_repo(&root) {
                        Ok(gw) => {
                            self.vcs.git = Some(gw);
                            self.vcs.cached_ahead_behind = (0, 0);
                            self.workers.bump_git_repo_gen();
                            self.vcs.blame_cache.clear();
                            self.vcs.blame_versions.clear();
                            self.panels.git_log_pane.clear_history_tabs();
                            self.refresh_git_state();
                            self.runtime.status_msg =
                                format!("Initialized Git repository in {}", root.display());
                        }
                        Err(e) => {
                            self.runtime.status_msg = format!("Git init failed: {e}");
                        }
                    }
                } else {
                    self.runtime.status_msg =
                        "Open a folder first to initialize a Git repository".into();
                }
            }
            ActionId::CompareFiles => {
                if self.panels.project_tree.selected.len() == 2 {
                    self.open_compare_files(
                        &self.panels.project_tree.selected[0].clone(),
                        &self.panels.project_tree.selected[1].clone(),
                    );
                } else {
                    let raster_diff_req = self.active_buffer_id().and_then(|bid| {
                        let buf = self.workspace.vfs.get(bid)?;
                        let p = buf.path.as_ref()?;
                        if !crate::widgets::image_viewer::is_raster_image_path(p) {
                            return None;
                        }
                        let head_pair = self.vcs.git.as_ref()?.head_file_raw_bytes_with_path(p)?;
                        Some((buf.title.clone(), p.clone(), head_pair))
                    });
                    if let Some((title, p, head_pair)) = raster_diff_req {
                        let did = self.open_diff_tab(DiffTabSpec {
                            dedup_key: Some(format!("git_head:{}", p.display())),
                            tab_title: format!("Diff: {title}"),
                            tooltip: format!("Git Diff — {} (HEAD vs Working)", p.display()),
                            left: DiffPaneSpec {
                                label: "HEAD".to_string(),
                                text: "",
                                editable: false,
                            },
                            right: DiffPaneSpec {
                                label: title,
                                text: "",
                                editable: false,
                            },
                            target_right_path: Some(p.clone()),
                        });
                        if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
                            if !d.is_dirty() {
                                d.is_working_tree_git_diff = true;
                                d.staged_hunk_ids.clear();
                                d.staged_hunk_ids_key = None;
                            }
                        }
                        self.attach_working_tree_image_diff_with_head(
                            did,
                            &p,
                            Some(Some(head_pair)),
                            None,
                        );
                    } else {
                        let diff_req = self.active_buffer_id().and_then(|bid| {
                            let buf = self.workspace.vfs.get(bid)?;
                            let p = buf.path.as_ref()?;
                            if crate::widgets::image_viewer::is_raster_image_path(p) {
                                return None;
                            }
                            let head = self.vcs.git.as_ref()?.head_file_content(p)?;
                            Some((buf.title.clone(), buf.text(), p.clone(), head))
                        });
                        if let Some((title, working, p, head)) = diff_req {
                            let staged = self
                                .vcs
                                .git
                                .as_ref()
                                .map_or_default(|g| g.staged_hunk_ids(&p, &working));
                            let has_head_svg = Some(true);
                            let did = self.open_diff_tab(DiffTabSpec {
                                dedup_key: Some(format!("git_head:{}", p.display())),
                                tab_title: format!("Diff: {title}"),
                                tooltip: format!("Git Diff — {} (HEAD vs Working)", p.display()),
                                left: DiffPaneSpec {
                                    label: "HEAD".to_string(),
                                    text: &head,
                                    editable: false,
                                },
                                right: DiffPaneSpec {
                                    label: title,
                                    text: &working,
                                    editable: true,
                                },
                                target_right_path: Some(p.clone()),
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
                            }
                            self.attach_working_tree_image_diff_with_head(
                                did,
                                &p,
                                None,
                                has_head_svg,
                            );
                        } else {
                            let start_dir = self.active_start_dir();
                            if let Some(picked) = self.pick_file_dialog(start_dir.as_deref()) {
                                self.open_compare_file_with_editor(&picked);
                            }
                        }
                    }
                }
            }
            ActionId::CompareFileWithEditor => {
                let start_dir = self.active_start_dir();
                if let Some(picked) = self.pick_file_dialog(start_dir.as_deref()) {
                    self.open_compare_file_with_editor(&picked);
                }
            }
            ActionId::CompareWithClipboard => {
                let clip = self.current_clipboard_payload().map_or_default(|p| p.text);
                if let Some(bid) = self.active_buffer_id() {
                    let req = self
                        .workspace
                        .vfs
                        .get(bid)
                        .map(|buf| (buf.title.clone(), buf.text(), buf.path.clone()));
                    if let Some((title, txt, path)) = req {
                        let dedup_key = match &path {
                            Some(p) => format!(
                                "clipboard:path:{}",
                                crag_core::canonicalize_loose(p).display()
                            ),
                            None => format!("clipboard:buf:{}", bid.0),
                        };
                        let tooltip = match &path {
                            Some(p) => format!("Compare with Clipboard — {}", p.display()),
                            None => format!("Compare with Clipboard — {title}"),
                        };
                        self.open_diff_tab(DiffTabSpec {
                            dedup_key: Some(dedup_key),
                            tab_title: format!("Clipboard vs {title}"),
                            tooltip,
                            left: DiffPaneSpec {
                                label: "Clipboard".to_string(),
                                text: &clip,
                                editable: true,
                            },
                            right: DiffPaneSpec {
                                label: title,
                                text: &txt,
                                editable: true,
                            },
                            target_right_path: path,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    pub(in crate::app) fn rollback_hunk_in_buffer(
        &mut self,
        bid: BufferId,
        sel: &crag_vcs::HunkSelection,
    ) {
        let path_opt = self.workspace.vfs.get(bid).and_then(|b| b.path.clone());
        let (Some(ref git), Some(p)) = (&self.vcs.git, path_opt) else {
            return;
        };
        let Some(head) = git.head_file_content(&p) else {
            return;
        };
        let Some(cur_text) = self.workspace.vfs.get(bid).map(TextBuffer::text) else {
            return;
        };
        match crag_vcs::rollback_hunk_selection_text(&head, &cur_text, sel) {
            Ok(rolled) => {
                if let Some(tab) = self
                    .workspace
                    .splits
                    .find_group_mut(self.workspace.active_group_id)
                    .and_then(|g| g.active_tab_mut())
                {
                    if let Some(buf) = self.workspace.vfs.get_mut(bid) {
                        buf.replace_all_text(&rolled, &mut tab.view.carets);
                        self.runtime.status_msg = "Rolled back Git hunk".into();
                    }
                }
            }
            Err(err) => {
                self.runtime.status_msg = format!("Revert hunk error: {err}");
            }
        }
    }
}
