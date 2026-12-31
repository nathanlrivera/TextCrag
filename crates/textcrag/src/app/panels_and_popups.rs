//! Panel body rendering (`Project`, `Find`, `Commit`, `Git Log`) and
//! modal popup / dialog orchestration for [`TextCragApp`].

use super::{
    FocusTarget, PendingCloseAction, PendingEncodingAction, PendingGitConfirm, TextCragApp,
};
use crate::popups::code_popups::{paint_modal_footer, ModalDialog};
use crate::popups::diff_and_merge::{DiffFileSeries, DiffPaneSpec, DiffTabSpec};
use crate::popups::find_in_files_dialog::FindInFilesContext;
use crate::theme::{dialog_button, ThemePalette};
use crate::tool_windows::commit_pane::CommitPaneContext;
use crate::tool_windows::find_results::FindResultsContext;
use crate::tool_windows::project_tree::ProjectTreeContext;
use crate::widgets::editor_viewport::editor_line_height;
use crate::widgets::stripe::ToolWindowId;
use crate::widgets::tabs_and_splits::TabKind;
use crate::widgets::tool_window::{
    paint_tool_window_header, CommitViewOptions, ProjectViewOptions, ToolWindowHeaderOptions,
};

use crag_core::{
    ActionId, BufferId, CaretSet, ClipboardPayload, FileEncoding, KeymapPreset, KeymapRegistry,
};
use egui::Ui;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

impl TextCragApp {
    pub(super) fn render_tool_window_body(
        &mut self,
        ui: &mut Ui,
        tw: ToolWindowId,
        pal: &ThemePalette,
        modal_open_at_start: bool,
        dispatched: &mut Vec<ActionId>,
    ) {
        // Lock `ui.min_rect()` to the panel's exact allocated size and clip children inside it
        // so empty/tall panels never auto-shrink or auto-grow SidePanel / TopBottomPanel!
        let (_, full_rect) = ui.allocate_space(ui.available_size());
        let mut body_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(full_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        body_ui.set_clip_rect(full_rect.intersect(ui.clip_rect()));
        body_ui.spacing_mut().item_spacing.y = 0.0;
        let ui = &mut body_ui;

        let prev_focus = self.panels.focus;
        let focused = self.panels.focus == FocusTarget::ToolWindow(tw);
        let sub = match tw {
            ToolWindowId::Project => self
                .workspace
                .project_root
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy().into_owned()),
            ToolWindowId::GitLog => self.vcs.cached_branch.clone(),
            _ => None,
        };
        let (new_file_sc, new_dir_sc, compare_sc) = if tw == ToolWindowId::Project {
            (
                self.keymap.shortcut_label(ActionId::NewFile),
                self.keymap.shortcut_label(ActionId::NewDirectory),
                self.keymap.shortcut_label(ActionId::CompareFiles),
            )
        } else {
            (String::new(), String::new(), String::new())
        };
        let header_opts = match tw {
            ToolWindowId::Project => ToolWindowHeaderOptions::Project(ProjectViewOptions {
                compact_folders: self.cfg.compact_folders,
                always_select_open_file: self.cfg.always_select_open_file,
                show_compare: self.panels.project_tree.selected.len() == 2,
                new_file_shortcut: &new_file_sc,
                new_dir_shortcut: &new_dir_sc,
                compare_shortcut: &compare_sc,
            }),
            ToolWindowId::Commit => ToolWindowHeaderOptions::Commit(CommitViewOptions {
                group_by_directory: self.cfg.commit_group_by_directory,
            }),
            _ => ToolWindowHeaderOptions::None,
        };
        let modal_open_before_hdr = modal_open_at_start || self.any_modal_open();
        let hdr = paint_tool_window_header(ui, tw, focused, sub.as_deref(), header_opts, pal);
        if !modal_open_before_hdr {
            if hdr.clicked_focus {
                self.panels.focus = FocusTarget::ToolWindow(tw);
            }
            if hdr.clicked_hide {
                if self.panels.open_left_tw == Some(tw) {
                    self.panels.open_left_tw = None;
                }
                if self.panels.open_bottom_tw == Some(tw) {
                    self.panels.open_bottom_tw = None;
                }
                if tw == ToolWindowId::Find {
                    self.panels.find_results.clear_preview();
                    self.gc_unused_buffers();
                }
                self.panels.focus = FocusTarget::Editor;
                ui.ctx().request_repaint();
                return;
            }
            if hdr.clicked_new_file {
                self.panels
                    .project_tree
                    .trigger_new_file(self.workspace.project_root.as_deref());
                ui.ctx().request_repaint();
            }
            if hdr.clicked_new_dir {
                self.panels
                    .project_tree
                    .trigger_new_dir(self.workspace.project_root.as_deref());
                ui.ctx().request_repaint();
            }
            if hdr.clicked_compare_selected {
                if let Some((a, b)) = self.panels.project_tree.selected_compare_pair() {
                    self.open_compare_files(&a, &b);
                    dispatched.retain(|act_id| *act_id != ActionId::CompareFiles);
                    ui.ctx().request_repaint();
                }
            }
            if hdr.toggle_compact_folders {
                self.cfg.compact_folders = !self.cfg.compact_folders;
                self.save_config();
                ui.ctx().request_repaint();
            }
            if hdr.toggle_always_select_open {
                self.cfg.always_select_open_file = !self.cfg.always_select_open_file;
                self.save_config();
                ui.ctx().request_repaint();
            }
            if hdr.toggle_commit_group_by_dir {
                self.cfg.commit_group_by_directory = !self.cfg.commit_group_by_directory;
                self.save_config();
                ui.ctx().request_repaint();
            }
        }

        let blocking_confirm =
            self.modals.blocking_confirm_modal_open() || self.modals.git_error_dialog.open;
        let modal_open = modal_open_at_start || self.any_modal_open();
        if modal_open {
            crate::theme::mark_app_modal_open_this_pass(ui.ctx());
        }
        let body_focused = focused && !modal_open;
        let body_rect = ui.available_rect_before_wrap();
        let body_press_pos = (!modal_open)
            .then(|| {
                ui.input(|i| {
                    (i.pointer.primary_pressed() || i.pointer.secondary_pressed())
                        .then(|| i.pointer.interact_pos())
                        .flatten()
                })
            })
            .flatten();
        let body_clicked = body_press_pos.is_some_and(|pos| {
            body_rect.contains(pos)
                && ui
                    .ctx()
                    .layer_id_at(pos)
                    .is_none_or(|layer| layer == ui.layer_id())
        });
        if body_clicked {
            self.panels.focus = FocusTarget::ToolWindow(tw);
        }

        match tw {
            ToolWindowId::Project => {
                let suspended_file_op = if blocking_confirm {
                    self.panels.project_tree.file_op_modal.take()
                } else {
                    None
                };
                let act = self.panels.project_tree.show(
                    ui,
                    &ProjectTreeContext {
                        focused: body_focused,
                        project_root: self.workspace.project_root.as_deref(),
                        git_workdir: self.vcs.git.as_ref().map(crag_vcs::GitWorkspace::workdir),
                        vcs_statuses: &self.vcs.vcs_statuses,
                        compact_dirs: self.cfg.compact_folders,
                        keymap: &self.keymap,
                        pal,
                    },
                );
                if suspended_file_op.is_some() && self.panels.project_tree.file_op_modal.is_none() {
                    self.panels.project_tree.file_op_modal = suspended_file_op;
                }
                self.apply_project_tree_outcome(act, dispatched);
            }
            ToolWindowId::Find => {
                let act = self.panels.find_results.show_with_ctx(
                    ui,
                    &mut self.workspace.vfs,
                    &FindResultsContext {
                        focused: body_focused,
                        modal_open,
                        cfg: &self.cfg,
                        keymap: &self.keymap,
                        pal,
                    },
                );
                if modal_open {
                    return;
                }
                if let Some((p, l, c)) = act.open_match {
                    self.open_file_at(&p, Some(l), Some(c));
                }
                if let Some((p, l, c)) = act.open_match_to_side {
                    self.open_file_to_the_side(&p, Some(l), Some(c));
                }
                if let Some((text, status)) = act.copy_text {
                    self.copy_text_to_clipboard(text, status);
                }
                if let Some((p, kind)) = act.copy_path {
                    self.copy_path_to_clipboard(&p, kind);
                }
                if let Some(p) = act.reveal_in_project {
                    self.reveal_path_in_project_tree(&p);
                }
                if let Some(p) = act.reveal_in_os {
                    self.reveal_path_in_file_manager(&p);
                }
                if act.rerun_search {
                    let vcs_set: HashSet<PathBuf> = self.vcs.vcs_statuses.keys().cloned().collect();
                    let scope = crate::widgets::find_preview::build_search_scope(
                        self.panels.find_results.scope_tab,
                        self.workspace.project_root.as_deref(),
                        &self.panels.find_results.dir_input,
                        self.panels.find_results.recursive,
                        &vcs_set,
                    );
                    let open_ids = self.open_editor_buffer_ids();
                    let open_map = crate::widgets::find_preview::collect_open_map(
                        &self.workspace.vfs,
                        Some(&open_ids),
                    );
                    match crag_search::search_in_files_report(
                        &scope,
                        self.workspace.project_root.as_deref(),
                        &self.panels.find_results.file_mask,
                        &self.panels.find_results.opts,
                        &open_map,
                        2000,
                        Some(crag_syntax::analyze_document),
                    ) {
                        Ok(report) => {
                            self.panels.find_results.matches = report.matches;
                            self.panels.find_results.skipped_oversized_files =
                                report.skipped_oversized_files;
                            self.panels.find_results.excluded.clear();
                            self.panels.find_results.preview.invalidate();
                            let limit_mib = crag_search::MAX_SEARCHABLE_FILE_BYTES / (1024 * 1024);
                            self.runtime.status_msg = if self
                                .panels
                                .find_results
                                .skipped_oversized_files
                                .is_empty()
                            {
                                format!(
                                    "Re-ran search: {} match(es)",
                                    self.panels.find_results.matches.len()
                                )
                            } else {
                                format!(
                                        "Re-ran search: {} match(es) ({} closed file(s) > {limit_mib} MiB skipped)",
                                        self.panels.find_results.matches.len(),
                                        self.panels.find_results.skipped_oversized_files.len()
                                    )
                            };
                        }
                        Err(err) => {
                            self.panels.find_results.matches.clear();
                            self.panels.find_results.skipped_oversized_files.clear();
                            self.panels.find_results.excluded.clear();
                            self.runtime.status_msg = format!("Find in Files error: {err}");
                        }
                    }
                }
                if act.replace_all_non_excluded {
                    if let Err(err) =
                        crag_search::FileMaskFilter::parse(&self.panels.find_results.file_mask)
                    {
                        self.runtime.status_msg = format!("Replace blocked: {err}");
                    } else {
                        let matches = self.panels.find_results.matches.clone();
                        let excluded = self.panels.find_results.excluded.clone();
                        let opts = self.panels.find_results.opts.clone();
                        let replacement = self.panels.find_results.replacement.clone();
                        self.execute_multi_file_replace(&matches, &excluded, &opts, &replacement);
                    }
                }
                if act.focus_editor {
                    self.panels.focus = FocusTarget::Editor;
                }
            }
            ToolWindowId::Commit => {
                let git_busy_note = self.workers.git_network_busy_note();
                let act = self.panels.commit_pane.show(
                    ui,
                    &CommitPaneContext {
                        focused: body_focused,
                        modal_open,
                        git_active: self.vcs.git.is_some(),
                        git_network_in_flight: self.workers.is_git_network_in_flight(),
                        git_busy_note: git_busy_note.as_deref(),
                        group_by_directory: self.cfg.commit_group_by_directory,
                        git_workdir: self.vcs.git.as_ref().map(crag_vcs::GitWorkspace::workdir),
                        keymap: &self.keymap,
                        pal,
                    },
                );
                if modal_open {
                    return;
                }
                for (flag, action) in [
                    (act.fetch_requested, ActionId::GitFetch),
                    (act.pull_requested, ActionId::GitPull),
                    (act.push_requested, ActionId::GitPush),
                ] {
                    if flag
                        && !self.workers.is_git_network_in_flight()
                        && !dispatched.contains(&action)
                    {
                        dispatched.push(action);
                    }
                }
                if act.refresh_requested {
                    if self.auto_save_enabled() {
                        let mut map = self.collect_carets_map();
                        let batch =
                            self.workspace
                                .vfs
                                .save_all_auto(&self.cfg, &mut map, "Auto-Save");
                        self.apply_carets_map(&map);
                        self.record_saved_batch(batch);
                    }
                    self.refresh_git_state();
                }
                if let Some(entry) = act.open_diff {
                    dispatched.retain(|a| *a != ActionId::CompareFiles);
                    let paths: Vec<PathBuf> = self
                        .panels
                        .commit_pane
                        .files
                        .iter()
                        .map(|f| f.abs_path.clone())
                        .collect();
                    let series_idx = paths.iter().position(|p| p == &entry.abs_path).unwrap_or(0);
                    let fname = entry.abs_path.file_name().map_or_else(
                        || entry.rel_path.clone(),
                        |s| s.to_string_lossy().into_owned(),
                    );
                    let target_abs = entry.abs_path.clone();
                    let is_raster = crate::widgets::image_viewer::is_raster_image_path(&target_abs);
                    let is_new_untracked = matches!(
                        entry.status,
                        crag_vcs::FileVcsStatus::Added | crag_vcs::FileVcsStatus::Untracked
                    );
                    let (head_txt, working_txt) = if is_raster {
                        ("", "")
                    } else {
                        (entry.head_text.as_str(), entry.working_text.as_str())
                    };
                    let has_head_svg =
                        (!is_raster).then_some(!is_new_untracked || !head_txt.is_empty());
                    let preloaded_head = (is_raster && is_new_untracked).then_some(None);
                    let working_snap = if is_raster {
                        String::new()
                    } else {
                        entry.working_text.clone()
                    };
                    let did = self.open_diff_tab(DiffTabSpec {
                        dedup_key: Some(format!("git_head:{}", entry.abs_path.display())),
                        tab_title: format!("Diff: {fname}"),
                        tooltip: format!("Git Diff — {} (HEAD vs Working)", entry.rel_path),
                        left: DiffPaneSpec {
                            label: "HEAD".to_string(),
                            text: head_txt,
                            editable: false,
                        },
                        right: DiffPaneSpec {
                            label: entry.rel_path,
                            text: working_txt,
                            editable: !is_raster,
                        },
                        target_right_path: Some(entry.abs_path),
                    });
                    let staged = if is_raster {
                        HashSet::new()
                    } else {
                        self.vcs
                            .git
                            .as_ref()
                            .map_or_default(|g| g.staged_hunk_ids(&target_abs, &working_snap))
                    };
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
                        d.nav_series = Some(DiffFileSeries::WorkingTree {
                            paths,
                            index: series_idx,
                        });
                    }
                    self.attach_working_tree_image_diff_with_head(
                        did,
                        &target_abs,
                        preloaded_head,
                        has_head_svg,
                    );
                }
                if let Some(rel) = act.resolve_conflict {
                    let loaded = self
                        .vcs
                        .git
                        .as_ref()
                        .map(|git| git.load_three_way_conflict(&rel));
                    if let Some(res) = loaded {
                        match res {
                            Ok(doc) => {
                                self.open_merge_tab(rel, doc, None);
                            }
                            Err(e) => self.runtime.status_msg = format!("Merge load error: {e}"),
                        }
                    }
                }
                if let Some(p) = act.open_file {
                    self.open_file_at(&p, None, None);
                }
                if let Some(p) = act.stage_file {
                    self.stage_or_unstage_path(&p, true);
                }
                if let Some(p) = act.unstage_file {
                    self.stage_or_unstage_path(&p, false);
                }
                if let Some(p) = act.show_git_history {
                    self.open_path_history(&p, false);
                }
                if let Some(p) = act.show_dir_git_history {
                    self.open_path_history(&p, true);
                }
                if let Some((p, kind)) = act.copy_path {
                    self.copy_path_to_clipboard(&p, kind);
                }
                if let Some(p) = act.reveal_in_project {
                    self.reveal_path_in_project_tree(&p);
                }
                if let Some(p) = act.reveal_in_os {
                    self.reveal_path_in_file_manager(&p);
                }
                if let Some(entry) = act.rollback_file {
                    self.modals.pending_git_confirm =
                        Some(PendingGitConfirm::RollbackFile { entry });
                }
                if let Some(target) = act.delete_untracked_file {
                    self.panels.project_tree.file_op_error = None;
                    self.panels.project_tree.file_op_modal = Some(
                        crate::tool_windows::project_tree::FileOpModal::ConfirmDelete { target },
                    );
                }
                if let Some((sels, msg, amend, also_push)) = act.commit {
                    ui.ctx().request_repaint();
                    let preserve_partial = self.panels.commit_pane.partial_index_paths();
                    let mut pre_commit_save_failed = false;
                    // Flush only dirty buffers explicitly checked for commit (never unchecked drafts,
                    // and never files with intentionally staged partial hunks).
                    if let Some(workdir) = self.vcs.git.as_ref().map(|g| g.workdir().to_path_buf())
                    {
                        let selected_ids: Vec<BufferId> = sels
                            .iter()
                            .filter(|sel| !preserve_partial.contains(&sel.rel_path))
                            .filter_map(|sel| {
                                self.workspace.vfs.id_for_path(&workdir.join(&sel.rel_path))
                            })
                            .collect();
                        if !selected_ids.is_empty() {
                            let mut map = self.collect_carets_map();
                            let batch = self.workspace.vfs.save_buffers(
                                &selected_ids,
                                &self.cfg,
                                &mut map,
                                "Pre-Commit Save",
                            );
                            pre_commit_save_failed = !batch.errors.is_empty();
                            self.apply_carets_map(&map);
                            self.record_saved_batch(batch);

                            if !pre_commit_save_failed {
                                let still_dirty: Vec<String> = selected_ids
                                    .iter()
                                    .filter_map(|&bid| self.workspace.vfs.get(bid))
                                    .filter(|b| b.is_dirty())
                                    .map(|b| b.title.clone())
                                    .collect();
                                if !still_dirty.is_empty() {
                                    pre_commit_save_failed = true;
                                    let first = &still_dirty[0];
                                    self.runtime.status_msg = if still_dirty.len() == 1 {
                                        format!(
                                            "Commit blocked: unsaved changes in {first} could not be saved"
                                        )
                                    } else {
                                        format!(
                                            "Commit blocked: unsaved changes in {first} (+{} more) could not be saved",
                                            still_dirty.len() - 1
                                        )
                                    };
                                }
                            }
                        }
                    }

                    if !pre_commit_save_failed {
                        self.request_git_commit(sels, preserve_partial, msg, amend, also_push);
                    }
                }
            }
            ToolWindowId::GitLog => {
                let (suspended_branch_oid, suspended_tag_oid) = if blocking_confirm {
                    (
                        self.panels.git_log_pane.modal_new_branch_oid.take(),
                        self.panels.git_log_pane.modal_new_tag_oid.take(),
                    )
                } else {
                    (None, None)
                };
                let git_busy_note = self.workers.git_network_busy_note();
                let act = self.panels.git_log_pane.show_with_ctx(
                    ui,
                    &crate::tool_windows::git_log_pane::GitLogPaneContext {
                        focused: body_focused,
                        modal_open,
                        git_active: self.vcs.git.is_some(),
                        git_network_in_flight: self.workers.is_git_network_in_flight(),
                        git_busy_note: git_busy_note.as_deref(),
                        keymap: &self.keymap,
                        pal,
                    },
                );
                if suspended_branch_oid.is_some()
                    && self.panels.git_log_pane.modal_new_branch_oid.is_none()
                {
                    self.panels.git_log_pane.modal_new_branch_oid = suspended_branch_oid;
                }
                if suspended_tag_oid.is_some()
                    && self.panels.git_log_pane.modal_new_tag_oid.is_none()
                {
                    self.panels.git_log_pane.modal_new_tag_oid = suspended_tag_oid;
                }
                self.apply_git_log_action(act, dispatched);
            }
        }
        if self.panels.focus != prev_focus {
            ui.ctx().request_repaint();
        }
    }

    fn apply_project_tree_outcome(
        &mut self,
        act: crate::tool_windows::project_tree::ProjectTreeOutcome,
        dispatched: &mut Vec<ActionId>,
    ) {
        if let Some(created_p) = act.created_file {
            self.workspace.workspace_index.update_file(&created_p);
            self.invalidate_markdown_image_path(&created_p);
        }
        if act.copied_dir.is_some() {
            if let Some(ref root) = self.workspace.project_root {
                if self.runtime.in_memory_mode {
                    self.workspace.workspace_index.rebuild_sync(root);
                } else {
                    self.workspace.workspace_index.rebuild_async(root.clone());
                }
            }
        }
        let mut deleted_any_needs_rebuild = false;
        let mut all_deleted = act.deleted_files;
        if let Some((deleted_p, _)) = act.deleted_file {
            all_deleted.push(deleted_p);
        }
        for deleted_p in all_deleted {
            self.invalidate_markdown_image_path(&deleted_p);
            let before_epoch = self.workspace.workspace_index.epoch();
            self.workspace.workspace_index.update_file(&deleted_p);
            if self.workspace.workspace_index.epoch() == before_epoch {
                deleted_any_needs_rebuild = true;
            }
        }
        if deleted_any_needs_rebuild {
            if let Some(ref root) = self.workspace.project_root {
                if self.runtime.in_memory_mode {
                    self.workspace.workspace_index.rebuild_sync(root);
                } else {
                    self.workspace.workspace_index.rebuild_async(root.clone());
                }
            }
        }
        if let Some(p) = act.open_file {
            self.open_file_at(&p, None, None);
        }
        if let Some(p) = act.open_file_to_side {
            self.open_file_to_the_side(&p, None, None);
        }
        for p in act.open_files {
            self.open_file_at(&p, None, None);
        }
        if let Some((a, b)) = act.compare_files {
            self.open_compare_files(&a, &b);
            dispatched.retain(|a| *a != ActionId::CompareFiles);
        }
        if let Some(p) = act.compare_with_editor {
            self.open_compare_file_with_editor(&p);
            dispatched.retain(|a| *a != ActionId::CompareFiles);
        }
        if let Some(p) = act.compare_with_picker {
            let dir = p.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
            if let Some(other) = self.pick_file_dialog(Some(&dir)) {
                self.open_compare_files(&p, &other);
            }
        }
        if let Some(p) = act.compare_with_clipboard {
            self.open_compare_file_with_clipboard(&p);
        }
        if let Some((paths, kind)) = act.copy_paths {
            self.copy_paths_to_clipboard(&paths, kind);
        }
        if let Some(p) = act.reveal_in_os {
            self.reveal_path_in_file_manager(&p);
        }
        if let Some(p) = act.open_in_terminal {
            self.open_path_in_terminal(&p);
        }
        if let Some((dir, replace_mode)) = act.find_in_folder {
            self.open_find_in_directory(&dir, replace_mode);
        }
        if let Some((p, is_dir)) = act.show_git_history {
            self.open_path_history(&p, is_dir);
        }
        if let Some(p) = act.git_show_diff {
            self.open_working_tree_diff_for_path(&p);
            dispatched.retain(|a| *a != ActionId::CompareFiles);
        }
        if let Some(p) = act.git_stage_file {
            self.stage_or_unstage_path(&p, true);
        }
        if let Some(p) = act.git_unstage_file {
            self.stage_or_unstage_path(&p, false);
        }
        if let Some(p) = act.git_revert_file {
            self.request_rollback_path(&p);
        }
        if act.reload_from_disk {
            let n = self.reload_all_buffers_from_disk_and_invalidate();
            self.runtime.status_msg = format!("Reloaded {n} clean buffer(s) from disk");
        }
        if let Some((old_p, new_p)) = act.renamed_file {
            self.workspace.vfs.rename_path(&old_p, &new_p);
            let stale_syntax_ids: Vec<BufferId> = self
                .workspace
                .vfs
                .iter()
                .filter(|(&bid, buf)| {
                    self.syntax
                        .syntax_lang_cache
                        .get(&bid)
                        .is_some_and(|c| !c.matches(buf))
                })
                .map(|(&bid, _)| bid)
                .collect();
            for bid in stale_syntax_ids {
                self.syntax.invalidate_buffer(bid);
                self.workers.clear_syntax_pending(bid);
                self.invalidate_find_bars_for_buffer(bid);
            }
            let stale_img_ids: Vec<BufferId> = self
                .workspace
                .vfs
                .iter()
                .filter(|(&bid, buf)| {
                    self.workspace
                        .image_cache
                        .entries
                        .get(&bid)
                        .is_some_and(|e| e.key.path != buf.path)
                })
                .map(|(&bid, _)| bid)
                .collect();
            for bid in stale_img_ids {
                self.workspace.image_cache.invalidate_decoded_only(bid);
                self.workers.clear_image_pending_for_buffer(bid);
            }
            self.rename_diff_and_merge_paths(&old_p, &new_p);
            self.workspace.nav_history.rename_path(&old_p, &new_p);
            self.rename_closed_tab_carets(&old_p, &new_p);
            self.invalidate_markdown_image_path(&old_p);
            self.invalidate_markdown_image_path(&new_p);
            self.vcs.invalidate_for_repo_change();
            if new_p.is_dir() {
                if let Some(ref root) = self.workspace.project_root {
                    if self.runtime.in_memory_mode {
                        self.workspace.workspace_index.rebuild_sync(root);
                    } else {
                        self.workspace.workspace_index.rebuild_async(root.clone());
                    }
                }
            } else {
                self.workspace.workspace_index.update_file(&old_p);
                self.workspace.workspace_index.update_file(&new_p);
            }
        }
        if act.refresh_git {
            self.refresh_git_state();
        }
        if act.focus_editor {
            self.panels.focus = FocusTarget::Editor;
        } else if act.focus_tree {
            self.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Project);
        }
    }

    fn apply_git_log_action(
        &mut self,
        act: crate::tool_windows::git_log_pane::GitLogAction,
        dispatched: &mut Vec<ActionId>,
    ) {
        if act.refresh_graph {
            self.refresh_git_state();
        } else if act.filter_changed {
            self.request_git_log_filter();
        }
        for (flag, action) in [
            (act.fetch_requested, ActionId::GitFetch),
            (act.pull_requested, ActionId::GitPull),
            (act.push_requested, ActionId::GitPush),
        ] {
            if flag && !self.workers.is_git_network_in_flight() && !dispatched.contains(&action) {
                dispatched.push(action);
            }
        }
        if let Some(oid) = act.select_commit_oid {
            self.request_commit_files(oid);
        }
        if let Some((oid, rel)) = act.open_commit_file_diff {
            dispatched.retain(|a| *a != ActionId::CompareFiles);
            let rel_paths: Vec<String> = self
                .panels
                .git_log_pane
                .selected_commit_files
                .iter()
                .map(|(r, _)| r.clone())
                .collect();
            self.open_commit_file_diff_tab(&oid, &rel, rel_paths);
        }
        if let Some(tab_id) = act.load_history_tab {
            self.request_history_tab_load(tab_id);
        }
        if let Some((tab_id, oid)) = act.select_history_commit {
            self.request_history_commit_files(tab_id, oid);
        }
        if let Some(oid) = act.copy_revision_hash {
            self.sync_clipboard_push(ClipboardPayload::plain(oid.clone()));
            self.runtime.status_msg = format!("Copied commit hash {}", &oid[..7.min(oid.len())]);
        }
        if let Some((text, status)) = act.copy_text {
            self.copy_text_to_clipboard(text, status);
        }
        if let Some((oid, rel)) = act.compare_commit_file_with_local {
            if let Some(abs_path) = self.resolve_safe_repo_path(&rel) {
                dispatched.retain(|a| *a != ActionId::CompareFiles);
                self.open_compare_commit_rel_with_local(&oid, &rel, &abs_path, &rel);
            }
        }
        if let Some((oid, rel)) = act.open_commit_file_revision {
            if self.resolve_safe_repo_path(&rel).is_some() {
                self.open_history_revision_tab(&oid, &rel);
            }
        }
        if let Some(rel) = act.open_working_file {
            if let Some(abs_path) = self.resolve_safe_repo_path(&rel) {
                if abs_path.is_file() {
                    self.open_file_at(&abs_path, None, None);
                } else {
                    self.runtime.status_msg = format!("File no longer exists on disk: {rel}");
                }
            }
        }
        if let Some(rel) = act.show_file_history {
            if let Some(abs_path) = self.resolve_safe_repo_path(&rel) {
                self.open_path_history(&abs_path, false);
            }
        }
        if let Some((rel, kind)) = act.copy_repo_rel_path {
            if let Some(abs_path) = self.resolve_safe_repo_path(&rel) {
                match kind {
                    crate::platform_shell::CopyPathKind::Relative => {
                        let msg = format!("Copied path: {rel}");
                        self.copy_text_to_clipboard(rel, msg);
                    }
                    other => self.copy_path_to_clipboard(&abs_path, other),
                }
            }
        }
        if let Some(rel) = act.reveal_repo_file_in_project {
            if let Some(abs_path) = self.resolve_safe_repo_path(&rel) {
                self.reveal_path_in_project_tree(&abs_path);
            }
        }
        if let Some(rel) = act.reveal_repo_file_in_os {
            if let Some(abs_path) = self.resolve_safe_repo_path(&rel) {
                self.reveal_path_in_file_manager(&abs_path);
            }
        }
        if let Some((tab_id, oid, rel)) = act.open_history_file_diff {
            dispatched.retain(|a| *a != ActionId::CompareFiles);
            self.open_history_commit_file_diff_tab(tab_id, &oid, &rel);
        }
        if let Some((tab_id, oid, rel)) = act.open_history_commit_file_diff {
            dispatched.retain(|a| *a != ActionId::CompareFiles);
            self.open_history_commit_file_diff_tab(tab_id, &oid, &rel);
        }
        if let Some((tab_id, oid, path_at_commit)) = act.compare_history_with_local {
            dispatched.retain(|a| *a != ActionId::CompareFiles);
            self.open_compare_history_with_local(tab_id, &oid, &path_at_commit);
        }
        if let Some((_tab_id, older_oid, older_path, newer_oid, newer_path)) =
            act.compare_history_commits
        {
            dispatched.retain(|a| *a != ActionId::CompareFiles);
            self.open_compare_history_commits(&older_oid, &older_path, &newer_oid, &newer_path);
        }
        if let Some((_tab_id, oid, path_at_commit)) = act.open_history_revision {
            self.open_history_revision_tab(&oid, &path_at_commit);
        }
        if let Some(oid) = act.checkout_revision {
            if let Some(ref git) = self.vcs.git {
                let short = &oid[..7.min(oid.len())];
                let res = git.checkout_revision(&oid);
                let ok = res.is_ok();
                self.runtime.status_msg =
                    res.map_or_else(|e| e.to_string(), |()| format!("Checked out {short}"));
                if ok {
                    self.reload_all_buffers_from_disk_and_invalidate();
                }
                self.refresh_git_state();
            }
        }
        if let Some((name, oid)) = act.create_branch_at {
            if let Some(ref git) = self.vcs.git {
                self.runtime.status_msg = git
                    .create_branch(&name, Some(&oid), true)
                    .map_or_else(|e| e.to_string(), |()| format!("Created branch {name}"));
                self.refresh_git_state();
            }
        }
        if let Some((tag, oid)) = act.create_tag_at {
            if let Some(ref git) = self.vcs.git {
                self.runtime.status_msg = git
                    .create_tag(&tag, &oid)
                    .map_or_else(|e| e.to_string(), |()| format!("Created tag {tag}"));
                self.refresh_git_state();
            }
        }
        if let Some(oid) = act.cherry_pick {
            if let Some(ref git) = self.vcs.git {
                let res = git.cherry_pick_commit(&oid);
                let ok = res.is_ok();
                self.runtime.status_msg =
                    res.map_or_else(|e| e.to_string(), |()| "Cherry-picked commit".into());
                if ok {
                    self.reload_all_buffers_from_disk_and_invalidate();
                }
                self.refresh_git_state();
            }
        }
        if let Some(oid) = act.revert_commit {
            if let Some(ref git) = self.vcs.git {
                let res = git.revert_commit(&oid);
                let ok = res.is_ok();
                self.runtime.status_msg =
                    res.map_or_else(|e| e.to_string(), |()| "Reverted commit".into());
                if ok {
                    self.reload_all_buffers_from_disk_and_invalidate();
                }
                self.refresh_git_state();
            }
        }
        if let Some((oid, mode)) = act.reset_to {
            if mode == crag_vcs::GitResetMode::Hard {
                let short_oid = oid[..7.min(oid.len())].to_string();
                self.modals.pending_git_confirm =
                    Some(PendingGitConfirm::ResetHard { oid, short_oid });
            } else if let Some(ref git) = self.vcs.git {
                let short = &oid[..7.min(oid.len())];
                self.runtime.status_msg = git.reset_to_commit(&oid, mode).map_or_else(
                    |e| e.to_string(),
                    |()| format!("Reset ({mode:?}) to {short}"),
                );
                self.refresh_git_state();
            }
        }
    }

    pub(super) fn open_commit_file_diff_tab(
        &mut self,
        oid: &str,
        rel: &str,
        rel_paths: Vec<String>,
    ) {
        let series_idx = rel_paths.iter().position(|r| r == rel).unwrap_or(0);
        let raw_opt = self
            .vcs
            .git
            .as_ref()
            .and_then(|git| git.commit_file_raw_diff_details(oid, rel).ok());
        if let Some(raw) = raw_opt {
            let img_sources = Self::build_commit_image_diff_sources(rel, &raw);
            let is_raster_diff = img_sources.as_ref().is_some_and(|(is_svg, _, _)| !*is_svg);
            let (old_text, new_text) = if is_raster_diff {
                (String::new(), String::new())
            } else {
                let decode = |opt: &Option<Vec<u8>>| {
                    opt.as_deref().map_or_else(String::new, |b| {
                        let (txt, _) = FileEncoding::decode_auto(b);
                        crag_core::normalize_to_lf(&txt).into_owned()
                    })
                };
                (decode(&raw.old_bytes), decode(&raw.new_bytes))
            };
            let short_oid = &oid[..7.min(oid.len())];
            let fname = Path::new(rel)
                .file_name()
                .map_or_else(|| rel.to_string(), |s| s.to_string_lossy().into_owned());
            let (left_label, tooltip) = super::diff_ops::helpers::commit_diff_pane_labels(
                short_oid,
                rel,
                raw.old_path.as_deref(),
                raw.is_merge_first_parent,
            );
            let did = self.open_diff_tab(DiffTabSpec {
                dedup_key: Some(format!("commit:{oid}:{rel}")),
                tab_title: format!("Diff: {fname} ({short_oid})"),
                tooltip,
                left: DiffPaneSpec {
                    label: left_label,
                    text: &old_text,
                    editable: false,
                },
                right: DiffPaneSpec {
                    label: short_oid.to_string(),
                    text: &new_text,
                    editable: false,
                },
                target_right_path: None,
            });
            if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
                d.syntax_path_hint = Some(PathBuf::from(rel));
                d.nav_series = Some(DiffFileSeries::Commit {
                    oid: oid.to_string(),
                    rel_paths,
                    index: series_idx,
                });
            }
            if let Some((is_svg, left, right)) = img_sources {
                self.attach_image_diff_sources(did, is_svg, left, right);
            }
        }
    }

    pub(super) fn open_history_commit_file_diff_tab(&mut self, tab_id: u64, oid: &str, rel: &str) {
        let rel_paths: Vec<String> = self
            .panels
            .git_log_pane
            .history_tab_mut(tab_id)
            .map_or_else(Vec::new, |tab| {
                tab.ensure_display_files()
                    .iter()
                    .map(|f| f.rel_path.clone())
                    .collect()
            });
        self.open_commit_file_diff_tab(oid, rel, rel_paths);
    }

    fn open_compare_history_with_local(&mut self, tab_id: u64, oid: &str, path_at_commit: &str) {
        let Some((abs_path, tab_rel)) = self
            .panels
            .git_log_pane
            .history_tab(tab_id)
            .map(|t| (t.abs_path.clone(), t.rel_path.clone()))
        else {
            return;
        };
        self.open_compare_commit_rel_with_local(oid, path_at_commit, &abs_path, &tab_rel);
    }

    fn open_compare_commit_rel_with_local(
        &mut self,
        oid: &str,
        path_at_commit: &str,
        abs_path: &Path,
        tab_rel: &str,
    ) {
        let abs_path = abs_path.to_path_buf();
        let tab_rel = tab_rel.to_string();
        let Some(git) = self.vcs.git.as_ref() else {
            return;
        };
        let left_raw = match git.read_raw_file_at_commit(oid, path_at_commit) {
            Ok(opt) => opt,
            Err(err) => {
                self.runtime.status_msg = format!("Failed reading commit blob: {err}");
                return;
            }
        };
        let old_fmt = crate::widgets::image_viewer::detect_diff_side_image_format(
            Some(Path::new(path_at_commit)),
            left_raw.as_deref(),
        );
        let new_fmt = crate::widgets::image_viewer::detect_image_format_from_path(&abs_path);
        let right_exists =
            abs_path.is_file() || self.workspace.vfs.id_for_path(&abs_path).is_some();
        let left_present = left_raw.is_some();
        let is_image_diff = (old_fmt.is_some() || new_fmt.is_some())
            && (!left_present || old_fmt.is_some())
            && (!right_exists || new_fmt.is_some());
        let is_svg = is_image_diff
            && (!left_present
                || old_fmt == Some(crate::widgets::image_viewer::ImageFormatKind::Svg))
            && (!right_exists
                || new_fmt == Some(crate::widgets::image_viewer::ImageFormatKind::Svg));
        let is_raster_diff = is_image_diff && !is_svg;

        let left_text = if is_raster_diff {
            String::new()
        } else {
            left_raw.as_deref().map_or_else(String::new, |b| {
                let (txt, _) = FileEncoding::decode_auto(b);
                crag_core::normalize_to_lf(&txt).into_owned()
            })
        };
        let right_text = if is_raster_diff {
            String::new()
        } else {
            self.snapshot_target_text(&abs_path).unwrap_or_default()
        };
        let short_oid = &oid[..7.min(oid.len())];
        let fname = abs_path
            .file_name()
            .map_or_else(|| tab_rel.clone(), |s| s.to_string_lossy().into_owned());
        let left_label = if path_at_commit != tab_rel {
            format!("{short_oid} ({path_at_commit})")
        } else {
            short_oid.to_string()
        };
        let dedup_key = format!(
            "commit_local:{oid}:{path_at_commit}:{}",
            crag_core::canonicalize_loose(&abs_path).display()
        );
        let did = self.open_diff_tab(DiffTabSpec {
            dedup_key: Some(dedup_key),
            tab_title: format!("Diff: {fname} ({short_oid} vs Local)"),
            tooltip: format!(
                "Git History — {path_at_commit} ({short_oid}) vs {}",
                abs_path.display()
            ),
            left: DiffPaneSpec {
                label: left_label,
                text: &left_text,
                editable: false,
            },
            right: DiffPaneSpec {
                label: fname,
                text: &right_text,
                editable: !is_raster_diff,
            },
            target_right_path: Some(abs_path.clone()),
        });
        if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
            d.syntax_path_hint = Some(abs_path.clone());
        }
        if is_image_diff {
            let left_src = match left_raw {
                Some(bytes) => crate::popups::diff_and_merge::ImageDiffSideSource::RawBytes {
                    bytes: std::sync::Arc::from(bytes),
                    path_hint: Some(PathBuf::from(path_at_commit)),
                    format_hint: None,
                },
                None => crate::popups::diff_and_merge::ImageDiffSideSource::Missing,
            };
            let right_src = if !right_exists {
                crate::popups::diff_and_merge::ImageDiffSideSource::Missing
            } else if new_fmt == Some(crate::widgets::image_viewer::ImageFormatKind::Svg) {
                crate::popups::diff_and_merge::ImageDiffSideSource::LiveSvgBuffer {
                    path_hint: Some(abs_path),
                    allow_disk_resources: true,
                }
            } else {
                crate::popups::diff_and_merge::ImageDiffSideSource::from_disk_path(abs_path)
            };
            self.attach_image_diff_sources(did, is_svg, left_src, right_src);
        }
    }

    fn open_compare_history_commits(
        &mut self,
        older_oid: &str,
        older_path: &str,
        newer_oid: &str,
        newer_path: &str,
    ) {
        let Some(git) = self.vcs.git.as_ref() else {
            return;
        };
        let older_raw = match git.read_raw_file_at_commit(older_oid, older_path) {
            Ok(opt) => opt,
            Err(err) => {
                self.runtime.status_msg = format!("Failed reading older commit blob: {err}");
                return;
            }
        };
        let newer_raw = match git.read_raw_file_at_commit(newer_oid, newer_path) {
            Ok(opt) => opt,
            Err(err) => {
                self.runtime.status_msg = format!("Failed reading newer commit blob: {err}");
                return;
            }
        };
        let old_fmt = crate::widgets::image_viewer::detect_diff_side_image_format(
            Some(Path::new(older_path)),
            older_raw.as_deref(),
        );
        let new_fmt = crate::widgets::image_viewer::detect_diff_side_image_format(
            Some(Path::new(newer_path)),
            newer_raw.as_deref(),
        );
        let old_present = older_raw.is_some();
        let new_present = newer_raw.is_some();
        let is_image_diff = (old_fmt.is_some() || new_fmt.is_some())
            && (!old_present || old_fmt.is_some())
            && (!new_present || new_fmt.is_some());
        let is_svg = is_image_diff
            && (!old_present
                || old_fmt == Some(crate::widgets::image_viewer::ImageFormatKind::Svg))
            && (!new_present
                || new_fmt == Some(crate::widgets::image_viewer::ImageFormatKind::Svg));
        let is_raster_diff = is_image_diff && !is_svg;

        let decode_opt = |opt: &Option<Vec<u8>>| {
            opt.as_deref().map_or_else(String::new, |b| {
                let (txt, _) = FileEncoding::decode_auto(b);
                crag_core::normalize_to_lf(&txt).into_owned()
            })
        };
        let older_text = if is_raster_diff {
            String::new()
        } else {
            decode_opt(&older_raw)
        };
        let newer_text = if is_raster_diff {
            String::new()
        } else {
            decode_opt(&newer_raw)
        };
        let s_old = &older_oid[..7.min(older_oid.len())];
        let s_new = &newer_oid[..7.min(newer_oid.len())];
        let fname = Path::new(newer_path).file_name().map_or_else(
            || newer_path.to_string(),
            |s| s.to_string_lossy().into_owned(),
        );
        let renamed = older_path != newer_path;
        let left_label = if renamed {
            format!("{s_old} ({older_path})")
        } else {
            s_old.to_string()
        };
        let right_label = if renamed {
            format!("{s_new} ({newer_path})")
        } else {
            s_new.to_string()
        };
        let did = self.open_diff_tab(DiffTabSpec {
            dedup_key: Some(format!(
                "commit_cmp:{older_oid}:{older_path}:{newer_oid}:{newer_path}"
            )),
            tab_title: format!("Diff: {fname} ({s_old}..{s_new})"),
            tooltip: format!("Compare {older_path} ({s_old}) vs {newer_path} ({s_new})"),
            left: DiffPaneSpec {
                label: left_label,
                text: &older_text,
                editable: false,
            },
            right: DiffPaneSpec {
                label: right_label,
                text: &newer_text,
                editable: false,
            },
            target_right_path: None,
        });
        if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
            d.syntax_path_hint = Some(PathBuf::from(newer_path));
        }
        if is_image_diff {
            let left_src = match older_raw {
                Some(bytes) => crate::popups::diff_and_merge::ImageDiffSideSource::RawBytes {
                    bytes: std::sync::Arc::from(bytes),
                    path_hint: Some(PathBuf::from(older_path)),
                    format_hint: None,
                },
                None => crate::popups::diff_and_merge::ImageDiffSideSource::Missing,
            };
            let right_src = match newer_raw {
                Some(bytes) => crate::popups::diff_and_merge::ImageDiffSideSource::RawBytes {
                    bytes: std::sync::Arc::from(bytes),
                    path_hint: Some(PathBuf::from(newer_path)),
                    format_hint: None,
                },
                None => crate::popups::diff_and_merge::ImageDiffSideSource::Missing,
            };
            self.attach_image_diff_sources(did, is_svg, left_src, right_src);
        }
    }

    pub(super) fn open_history_revision_tab(&mut self, oid: &str, path_at_commit: &str) {
        let short_oid = &oid[..7.min(oid.len())];
        let key = (oid.to_string(), path_at_commit.to_string());
        if let Some(&existing_bid) = self.vcs.revision_buffers.get(&key) {
            if self.workspace.vfs.get(existing_bid).is_some() {
                if let Some(gid) = self.workspace.splits.find_group_with_buffer(existing_bid) {
                    self.workspace.active_group_id = gid;
                }
                self.open_buffer_in_active_group(existing_bid);
                return;
            }
            self.vcs.revision_buffers.remove(&key);
        }
        let Some(git) = self.vcs.git.as_ref() else {
            return;
        };
        let img_fmt =
            crate::widgets::image_viewer::detect_image_format_from_path(Path::new(path_at_commit));
        let (text, raw_image_bytes) = if let Some(fmt) = img_fmt.filter(|f| f.is_raster()) {
            match git.read_raw_file_at_commit(oid, path_at_commit) {
                Ok(Some(bytes)) => (String::new(), Some((fmt, bytes))),
                Ok(None) => {
                    self.runtime.status_msg =
                        format!("File '{path_at_commit}' does not exist in commit {short_oid}");
                    return;
                }
                Err(err) => {
                    self.runtime.status_msg = format!("Failed loading revision: {err}");
                    return;
                }
            }
        } else {
            match git.read_file_at_commit(oid, path_at_commit) {
                Ok(Some(txt)) => (txt, None),
                Ok(None) => {
                    self.runtime.status_msg =
                        format!("File '{path_at_commit}' does not exist in commit {short_oid}");
                    return;
                }
                Err(err) => {
                    self.runtime.status_msg = format!("Failed loading revision: {err}");
                    return;
                }
            }
        };
        let fname = Path::new(path_at_commit).file_name().map_or_else(
            || path_at_commit.to_string(),
            |s| s.to_string_lossy().into_owned(),
        );
        let title = format!("{fname} ({short_oid})");
        let bid = self.workspace.vfs.new_untitled(title, &text);
        if let Some(buf) = self.workspace.vfs.get_mut(bid) {
            buf.read_only = true;
            if let Some((fmt, bytes)) = raw_image_bytes {
                buf.is_binary = true;
                buf.disk_len = bytes.len() as u64;
                self.workspace.image_cache.in_memory_meta.insert(
                    bid,
                    super::InMemoryImageMeta::RasterBytes {
                        format: fmt,
                        bytes: std::sync::Arc::from(bytes),
                    },
                );
            } else {
                if img_fmt == Some(crate::widgets::image_viewer::ImageFormatKind::Svg) {
                    self.workspace
                        .image_cache
                        .in_memory_meta
                        .insert(bid, super::InMemoryImageMeta::SvgRevision);
                }
                buf.language_override =
                    crag_syntax::LanguageId::detect_from_path(Path::new(path_at_commit))
                        .map(|l| l.display_name().to_string());
            }
        }
        self.workspace.ephemeral_buffers.insert(bid);
        self.vcs.revision_buffers.insert(key, bid);
        self.open_buffer_in_active_group(bid);
    }

    pub(super) fn render_all_popups(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        dispatched: &mut Vec<ActionId>,
    ) {
        if self.modals.blocking_confirm_modal_open() {
            // Suspend all non-blocking modals behind blocking confirmation modals so only one
            // scrim and one modal render and handle input. Reset `was_open` on outside-click-
            // dismissable popups so closing the confirm modal never triggers a stray outside-click
            // dismissal on resume, while leaving `settings_dialog.was_open` and
            // `find_in_files.was_open` intact so `backup_cfg` and dragged positions are preserved.
            self.modals.branches_popup.suspend_for_blocking_modal();
            self.panels.project_tree.reset_file_op_modal_focus();
            self.panels.git_log_pane.reset_ref_modal_focus();
            self.modals.search_all.suspend_for_blocking_modal();

            // Render at most one blocking confirmation modal per frame.
            if self.modals.pending_close.is_some() {
                self.render_pending_close_modal(ctx, pal);
            } else if self.modals.pending_git_confirm.is_some() {
                self.render_git_confirm_modal(ctx, pal);
            } else if self.modals.pending_encoding_action.is_some() {
                self.render_encoding_action_modal(ctx, pal);
            } else if self.modals.pending_external_url.is_some() {
                self.render_external_url_confirm_modal(ctx, pal);
            }

            if !self.modals.blocking_confirm_modal_open() {
                ctx.request_repaint();
            }
            return;
        }
        if self.modals.git_error_dialog.open {
            self.modals.branches_popup.suspend_for_blocking_modal();
            self.panels.project_tree.reset_file_op_modal_focus();
            self.panels.git_log_pane.reset_ref_modal_focus();
            self.modals.search_all.suspend_for_blocking_modal();
            let err_out = self.modals.git_error_dialog.show(ctx, pal);
            if let Some(copy_text) = err_out.copy_text {
                self.sync_clipboard_push(ClipboardPayload::plain(copy_text));
                self.runtime.status_msg = "Copied Git error output to clipboard".into();
            }
            if err_out.dismissed || !self.modals.git_error_dialog.open {
                ctx.request_repaint();
            }
            return;
        }

        // Render any orphaned tool-window modal whose owning panel is hidden so it remains
        // visible/dismissable and can never deadlock `any_modal_open()`.
        if self.panels.project_tree.file_op_modal.is_some()
            && self.panels.open_left_tw != Some(ToolWindowId::Project)
        {
            let act = self.panels.project_tree.render_file_op_modal_standalone(
                ctx,
                self.workspace.project_root.as_deref(),
                pal,
            );
            self.apply_project_tree_outcome(act, dispatched);
        }
        if self.panels.git_log_pane.has_open_modal()
            && self.panels.open_bottom_tw != Some(ToolWindowId::GitLog)
        {
            let act = self
                .panels
                .git_log_pane
                .render_ref_modals_standalone(ctx, pal);
            self.apply_git_log_action(act, dispatched);
        }

        // Search All (recent files, workspace files, actions, and `:line[:col]` navigation)
        let se_out = self.modals.search_all.show(
            ctx,
            &crate::popups::search_all::SearchAllContext {
                index: &self.workspace.workspace_index,
                recent_files: self.workspace.vfs.recent_files(),
                project_root: self.workspace.project_root.as_deref(),
                keymap: &self.keymap,
                cfg: &self.cfg,
                pal,
            },
        );
        if let Some((p, l, c)) = se_out.open_file {
            self.open_file_at(&p, l, c);
        }
        if let Some((l, c)) = se_out.goto_line {
            let lh = editor_line_height(&self.cfg);
            self.with_active_editor(|buf, tab, _, _| {
                tab.view.carets = CaretSet::single(buf.line_col_to_char(l, c));
                tab.view.scroll_to_line(l, lh);
            });
        }
        if let Some(act) = se_out.run_action {
            dispatched.push(act);
        }
        if let Some(theme) = se_out.set_theme {
            self.cfg.theme = theme;
            self.save_config();
            self.runtime.status_msg = format!("Theme switched to {}", theme.label());
        }
        if let Some(preset) = se_out.set_keymap {
            self.cfg.keymap_preset = preset;
            self.keymap = KeymapRegistry::from_preset(preset, &self.cfg.custom_shortcuts);
            self.runtime.keymap_revision = self.runtime.keymap_revision.wrapping_add(1);
            self.save_config();
            self.runtime.status_msg = format!("Keymap switched to {}", preset.label());
        }

        // Find & Replace in Files (`Ctrl+Shift+F` / `Ctrl+Shift+R`) with Async Search & Read-Only Preview
        if self.modals.find_in_files.open {
            let vcs_set: HashSet<PathBuf> = self.vcs.vcs_statuses.keys().cloned().collect();
            let open_ids = self.open_editor_buffer_ids();
            let fif_out = self.modals.find_in_files.show(
                ctx,
                &mut self.workspace.vfs,
                &FindInFilesContext {
                    project_root: self.workspace.project_root.as_deref(),
                    vcs_changed: &vcs_set,
                    open_buffer_ids: Some(&open_ids),
                    cfg: &self.cfg,
                    keymap: &self.keymap,
                    pal,
                    async_search: !self.runtime.in_memory_mode,
                },
            );
            if !self.modals.find_in_files.open {
                self.modals.find_in_files.clear_preview();
                self.gc_unused_buffers();
            }
            if let Some((p, l, c)) = fif_out.open_in_editor {
                self.open_file_at(&p, Some(l), Some(c));
            }
            if fif_out.pin_to_find_window {
                self.panels.find_results.query_summary =
                    format!("'{}' in files", self.modals.find_in_files.opts.query);
                self.panels.find_results.scope_tab = self.modals.find_in_files.scope_tab;
                self.panels.find_results.dir_input = self.modals.find_in_files.dir_input.clone();
                self.panels.find_results.recursive = self.modals.find_in_files.recursive;
                self.panels.find_results.file_mask = self.modals.find_in_files.file_mask.clone();
                self.panels.find_results.opts = self.modals.find_in_files.opts.clone();
                self.panels.find_results.replacement =
                    self.modals.find_in_files.replacement.clone();
                self.panels.find_results.replace_mode = self.modals.find_in_files.replace_mode;
                self.panels.find_results.matches = self.modals.find_in_files.matches.clone();
                self.panels.find_results.skipped_oversized_files =
                    self.modals.find_in_files.skipped_oversized_files.clone();
                self.panels.find_results.excluded.clear();
                self.panels.find_results.preview.invalidate();
                self.panels.open_bottom_tw = Some(ToolWindowId::Find);
                self.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Find);
            }
            if fif_out.replace_all_requested {
                if let Err(err) =
                    crag_search::FileMaskFilter::parse(&self.modals.find_in_files.file_mask)
                {
                    self.modals.find_in_files.mask_error = Some(err.to_string());
                    self.runtime.status_msg = format!("Replace in Files blocked: {err}");
                } else {
                    let has_pending_fs = self.workspace.vfs.has_pending_fs_events();
                    let mut map = self.collect_carets_map();
                    let reloaded = self.workspace.vfs.poll_external_changes(&mut map);
                    self.apply_carets_map(&map);
                    if has_pending_fs && !self.workspace.image_cache.markdown_images.is_empty() {
                        self.clear_markdown_image_cache();
                    }
                    for bid in reloaded {
                        let reloaded_path =
                            self.workspace.vfs.get(bid).and_then(|b| b.path.clone());
                        self.syntax.invalidate_buffer(bid);
                        self.workspace.image_cache.invalidate_decoded_only(bid);
                        if let Some(ref p) = reloaded_path {
                            self.invalidate_markdown_image_path(p);
                        }
                        self.workers.clear_syntax_pending(bid);
                        self.workers.clear_image_pending_for_buffer(bid);
                        self.invalidate_find_bars_for_buffer(bid);
                        self.request_syntax_refresh(bid);
                    }
                    let scope = self
                        .modals
                        .find_in_files
                        .build_scope_for_replace(self.workspace.project_root.as_deref(), &vcs_set);
                    let open_map: std::collections::HashMap<PathBuf, String> = self
                        .workspace
                        .vfs
                        .iter()
                        .filter(|(bid, _)| self.workspace.splits.contains_buffer(**bid))
                        .filter_map(|(_, b)| {
                            b.path
                                .as_deref()
                                .map(|p| (crag_core::canonicalize_loose(p), b.text()))
                        })
                        .collect();
                    let opts = self.modals.find_in_files.opts.clone();
                    let replacement = self.modals.find_in_files.replacement.clone();
                    match crag_search::search_in_files_report(
                        &scope,
                        self.workspace.project_root.as_deref(),
                        &self.modals.find_in_files.file_mask,
                        &opts,
                        &open_map,
                        usize::MAX,
                        Some(crag_syntax::analyze_document),
                    ) {
                        Ok(report) => {
                            self.execute_multi_file_replace(
                                &report.matches,
                                &HashSet::new(),
                                &opts,
                                &replacement,
                            );
                            if !report.skipped_oversized_files.is_empty() {
                                use std::fmt::Write as _;
                                let limit_mib =
                                    crag_search::MAX_SEARCHABLE_FILE_BYTES / (1024 * 1024);
                                let _ = write!(
                                    self.runtime.status_msg,
                                    "; {} closed file(s) > {limit_mib} MiB skipped",
                                    report.skipped_oversized_files.len()
                                );
                            }
                        }
                        Err(e) => {
                            if let crag_search::SearchInFilesError::InvalidMask(ref mask_err) = e {
                                self.modals.find_in_files.mask_error = Some(mask_err.to_string());
                            }
                            self.runtime.status_msg = format!("Replace in Files error: {e}");
                        }
                    }
                }
            }
        } else if self.modals.find_in_files.was_open || self.modals.find_in_files.is_searching {
            self.modals.find_in_files.was_open = false;
            self.modals.find_in_files.cancel_in_flight();
        }

        // Git Dialogs (Branches, Push, Update/Pull, Stash/Unstash)
        let br_out = self.modals.branches_popup.show(ctx, pal);
        if let Some(name) = br_out.checkout {
            if let Some(ref git) = self.vcs.git {
                let res = git.checkout_branch(&name);
                let ok = res.is_ok();
                self.runtime.status_msg =
                    res.map_or_else(|e| e.to_string(), |()| format!("Checked out {name}"));
                if ok {
                    self.reload_all_buffers_from_disk_and_invalidate();
                }
                self.refresh_git_state();
            }
        }
        if let Some(name) = br_out.create_and_checkout {
            if let Some(ref git) = self.vcs.git {
                self.runtime.status_msg = git.create_branch(&name, None, true).map_or_else(
                    |e| e.to_string(),
                    |()| format!("Created & switched to {name}"),
                );
                self.refresh_git_state();
            }
        }
        if let Some(name) = br_out.merge_into_current {
            let mut open_conflict: Option<(String, crag_vcs::ThreeWayDocument)> = None;
            if let Some(ref git) = self.vcs.git {
                let mut mutated = false;
                match git.merge_branch(&name) {
                    Ok(conflicts) if conflicts.is_empty() => {
                        mutated = true;
                        self.runtime.status_msg = format!("Merged '{name}' cleanly");
                    }
                    Ok(conflicts) => {
                        mutated = true;
                        self.runtime.status_msg = format!(
                            "Merge conflicts in {} file(s) — opening 3-Way Merge",
                            conflicts.len()
                        );
                        if let Ok(doc) = git.load_three_way_conflict(&conflicts[0]) {
                            open_conflict = Some((conflicts[0].clone(), doc));
                        }
                    }
                    Err(e) => self.runtime.status_msg = format!("Merge error: {e}"),
                }
                if mutated {
                    self.reload_all_buffers_from_disk_and_invalidate();
                }
                self.refresh_git_state();
            }
            if let Some((rel, doc)) = open_conflict {
                self.open_merge_tab(rel, doc, None);
            }
        }
        if let Some(name) = br_out.delete_branch {
            self.modals.pending_git_confirm = Some(PendingGitConfirm::DeleteBranch { name });
            self.modals.branches_popup.suspend_for_blocking_modal();
            self.panels.project_tree.reset_file_op_modal_focus();
            self.panels.git_log_pane.reset_ref_modal_focus();
            ctx.request_repaint();
            return;
        }

        if let Some(push_opts) = self.modals.push_dialog.show(ctx, pal) {
            let expected_branch = (!self.modals.push_dialog.branch.is_empty())
                .then(|| self.modals.push_dialog.branch.clone());
            let expected_head_oid = self
                .modals
                .push_dialog
                .head_oid
                .clone()
                .filter(|s| !s.is_empty());
            let expected_destination = self
                .modals
                .push_dialog
                .effective_destination_for(push_opts.set_upstream)
                .cloned();
            if self.modals.push_dialog.preview_gen > 0
                && (expected_branch.is_none()
                    || expected_head_oid.is_none()
                    || expected_destination.is_none())
            {
                self.runtime.status_msg =
                    "Push error: outgoing preview was not verified — reopen Push to retry".into();
            } else {
                self.request_git_push_checked(
                    expected_branch,
                    expected_head_oid,
                    expected_destination,
                    push_opts,
                );
            }
        }
        if let Some(rebase) = self.modals.update_dialog.show(ctx, pal) {
            self.request_git_pull(rebase);
        }
        let st_out = self.modals.stash_dialog.show(ctx, pal);
        if let Some(msg) = st_out.save_stash {
            if let Some(ref git) = self.vcs.git {
                let res = git.stash_save(&msg);
                let ok = res.is_ok();
                self.runtime.status_msg =
                    res.map_or_else(|e| e.to_string(), |_| format!("Stashed: {msg}"));
                if ok {
                    self.reload_all_buffers_from_disk_and_invalidate();
                }
                self.refresh_git_state();
            }
        }
        if let Some(idx) = st_out.pop_stash {
            let oid_opt = self
                .modals
                .stash_dialog
                .entries
                .iter()
                .find(|s| s.index == idx)
                .map(|s| s.oid.clone());
            if let Some(ref git) = self.vcs.git {
                if let Some(oid) = oid_opt {
                    let res = git.stash_pop_by_oid(&oid);
                    let ok = res.is_ok();
                    self.runtime.status_msg =
                        res.map_or_else(|e| e.to_string(), |()| "Popped stash".into());
                    if ok {
                        self.reload_all_buffers_from_disk_and_invalidate();
                    }
                } else {
                    self.runtime.status_msg =
                        format!("Stash stash@{{{idx}}} is no longer available");
                }
                self.refresh_git_state();
                self.request_stash_list();
            }
        }
        if let Some(idx) = st_out.drop_stash {
            if let Some(entry) = self
                .modals
                .stash_dialog
                .entries
                .iter()
                .find(|s| s.index == idx)
            {
                let label = format!("stash@{{{}}}: {}", entry.index, entry.message);
                self.modals.pending_git_confirm = Some(PendingGitConfirm::DropStash {
                    oid: entry.oid.clone(),
                    label,
                });
                ctx.request_repaint();
                return;
            }
            self.runtime.status_msg = format!("Stash stash@{{{idx}}} is no longer available");
        }

        // Settings / Preferences (`Ctrl+Alt+S`)
        let settings_out =
            self.modals
                .settings_dialog
                .show(ctx, &mut self.cfg, &mut self.keymap, pal);
        if settings_out.keymap_changed {
            self.runtime.keymap_revision = self.runtime.keymap_revision.wrapping_add(1);
        }
        if settings_out.should_persist {
            self.save_config();
        }

        // About TextCrag Dialog
        if let Some(info) = self.modals.about_dialog.show(ctx, pal) {
            self.sync_clipboard_push(ClipboardPayload::plain(info));
            self.runtime.status_msg = "Copied TextCrag version info".into();
        }

        // First-Launch Keymap Onboarding Picker (shown once when keymap_onboarded is false)
        self.render_keymap_picker_modal(ctx, pal);
    }

    fn render_encoding_action_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        let Some(pending) = self.modals.pending_encoding_action.clone() else {
            return;
        };
        let title_for = |bid: BufferId| {
            self.workspace
                .vfs
                .get(bid)
                .map_or_else(|| "Buffer".to_string(), |b| b.title.clone())
        };

        let (heading, message) = match &pending {
            PendingEncodingAction::ReloadDirty {
                buffer_id,
                encoding,
            } => (
                "Reload with Encoding",
                format!(
                    "'{}' has unsaved changes. Reloading as {} from disk will discard your in-memory edits.",
                    title_for(*buffer_id),
                    encoding.label()
                ),
            ),
            PendingEncodingAction::ConvertLossy {
                buffer_id,
                target_encoding,
                loss,
            } => (
                "Unsupported Characters for Encoding",
                format!(
                    "'{}' contains {} that cannot be encoded in {}.\n\nReplace unsupported characters with '?' in the editor, or cancel to keep the current encoding?",
                    title_for(*buffer_id),
                    loss.summary(),
                    target_encoding.label()
                ),
            ),
            PendingEncodingAction::SaveLossy {
                buffer_id,
                encoding,
                loss,
                ..
            } => (
                "Unsupported Characters for Save",
                format!(
                    "'{}' contains {} that cannot be saved in {}.\n\nChoose how to proceed before writing to disk:",
                    title_for(*buffer_id),
                    loss.summary(),
                    encoding.label()
                ),
            ),
        };

        let mut cancelled = false;
        let mut choice: Option<u8> = None;

        let outcome = ModalDialog::new("encoding_action_confirm_modal", heading, 470.0).show(
            ctx,
            pal,
            |ui| {
                ui.label(
                    egui::RichText::new(&message)
                        .size(pal.m.font_md)
                        .color(pal.text_bright),
                );
                paint_modal_footer(ui, |ui| {
                    if dialog_button(ui, "Cancel", false, pal).clicked() {
                        cancelled = true;
                    }
                    match &pending {
                        PendingEncodingAction::ReloadDirty { .. } => {
                            if dialog_button(ui, "Reload & Discard", true, pal).clicked() {
                                choice = Some(1);
                            }
                        }
                        PendingEncodingAction::ConvertLossy { .. } => {
                            if dialog_button(ui, "Convert & Replace with '?'", true, pal).clicked()
                            {
                                choice = Some(1);
                            }
                        }
                        PendingEncodingAction::SaveLossy { .. } => {
                            if dialog_button(ui, "Save as UTF-8", true, pal).clicked() {
                                choice = Some(2);
                            }
                            if dialog_button(ui, "Replace with '?' & Save", false, pal).clicked() {
                                choice = Some(1);
                            }
                        }
                    }
                });
            },
        );

        if outcome.dismissed || cancelled {
            self.modals.pending_encoding_action = None;
            return;
        }
        let Some(selected) = choice else {
            return;
        };
        self.modals.pending_encoding_action = None;

        match pending {
            PendingEncodingAction::ReloadDirty {
                buffer_id,
                encoding,
            } => {
                if selected == 1 {
                    self.apply_reload_with_encoding(buffer_id, encoding);
                }
            }
            PendingEncodingAction::ConvertLossy {
                buffer_id,
                target_encoding,
                ..
            } => {
                if selected == 1 {
                    let info = self.workspace.vfs.get(buffer_id).map(|b| {
                        (
                            b.read_only,
                            b.title.clone(),
                            target_encoding.replace_unrepresentable_with_qmark(&b.text()),
                        )
                    });
                    if let Some((is_ro, title, replaced)) = info {
                        if is_ro {
                            self.runtime.status_msg = format!(
                                "{title} is read-only; cannot replace unrepresentable characters"
                            );
                        } else {
                            let mut map = self.collect_carets_map();
                            let mut dummy = CaretSet::single(0);
                            let carets = map.get_mut(&buffer_id).unwrap_or(&mut dummy);
                            if let Some(b) = self.workspace.vfs.get_mut(buffer_id) {
                                b.replace_all_text(&replaced, carets);
                                b.convert_encoding(target_encoding);
                            }
                            self.apply_carets_map(&map);
                            self.clamp_open_carets_and_invalidate(buffer_id);
                            self.runtime.status_msg = format!(
                                "Converted to {} and replaced unsupported characters with '?'",
                                target_encoding.label()
                            );
                        }
                    }
                }
            }
            PendingEncodingAction::SaveLossy {
                buffer_id,
                save_as_path,
                encoding,
                after_save_close,
                ..
            } => {
                let mut saved = false;
                if selected == 2 {
                    if let Some(b) = self.workspace.vfs.get_mut(buffer_id) {
                        b.convert_encoding(FileEncoding::Utf8);
                    }
                    saved = if let Some(dest) = save_as_path {
                        self.save_buffer_to_path(buffer_id, dest, false)
                    } else {
                        self.save_buffer_by_id(buffer_id)
                    };
                    if saved {
                        self.runtime.status_msg = "Converted encoding to UTF-8 and saved".into();
                    }
                } else if selected == 1 {
                    let info = self.workspace.vfs.get(buffer_id).map(|b| {
                        (
                            b.read_only,
                            b.title.clone(),
                            encoding.replace_unrepresentable_with_qmark(&b.text()),
                        )
                    });
                    if let Some((is_ro, title, replaced)) = info {
                        if is_ro && save_as_path.is_none() {
                            self.runtime.status_msg = format!("{title} is read-only");
                        } else {
                            let mut map = self.collect_carets_map();
                            let mut dummy = CaretSet::single(0);
                            let carets = map.get_mut(&buffer_id).unwrap_or(&mut dummy);
                            if let Some(b) = self.workspace.vfs.get_mut(buffer_id) {
                                let prev_ro = b.read_only;
                                b.read_only = false;
                                b.replace_all_text(&replaced, carets);
                                b.read_only = prev_ro;
                            }
                            self.apply_carets_map(&map);
                            self.clamp_open_carets_and_invalidate(buffer_id);
                            saved = if let Some(dest) = save_as_path {
                                self.save_buffer_to_path(buffer_id, dest, true)
                            } else {
                                self.save_buffer_by_id(buffer_id)
                            };
                            if saved {
                                self.runtime.status_msg = format!(
                                    "Replaced unsupported characters with '?' and saved as {}",
                                    encoding.label()
                                );
                            }
                        }
                    }
                }

                if saved {
                    if let Some(continuation) = after_save_close {
                        self.resume_pending_close_after_save(ctx, continuation);
                    }
                }
            }
        }
    }

    fn resume_pending_close_after_save(
        &mut self,
        ctx: &egui::Context,
        continuation: PendingCloseAction,
    ) {
        match continuation {
            PendingCloseAction::CloseTab { group_id, tab_idx } => {
                self.request_close_tab(group_id, tab_idx);
            }
            PendingCloseAction::CloseMultiple {
                group_id,
                tab_indices,
            } => {
                self.request_close_multiple(group_id, tab_indices);
            }
            PendingCloseAction::ExitApp { .. } => {
                self.handle_window_close_request(ctx);
                if self.modals.pending_encoding_action.is_none()
                    && self.modals.pending_close.is_none()
                {
                    self.runtime.allow_immediate_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn render_external_url_confirm_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        let Some(raw_url) = self.modals.pending_external_url.clone() else {
            return;
        };
        let sanitized = match crate::widgets::markdown_preview::inspect_external_url(&raw_url) {
            Ok(s) => s,
            Err(reason) => {
                self.modals.pending_external_url = None;
                self.runtime.status_msg = format!("Blocked invalid external link: {reason}");
                return;
            }
        };

        let mut open_browser = false;
        let mut copy_link = false;
        let mut cancelled = false;

        let dest_prefix = if sanitized.scheme.eq_ignore_ascii_case("mailto") {
            "Recipient"
        } else {
            "Host"
        };
        let scheme_upper = sanitized.scheme.to_ascii_uppercase();

        let outcome = ModalDialog::new("confirm_external_url_dialog", "Open External Link", 520.0)
            .show(ctx, pal, |ui| {
                ui.label(
                    egui::RichText::new("Open this external link in your default browser?")
                        .size(pal.m.font_md)
                        .color(pal.text_bright),
                );
                ui.add_space(8.0);

                // Prominent host/recipient badge so destination authority is unmistakable.
                egui::Frame::NONE
                    .fill(pal.accent_soft)
                    .stroke(egui::Stroke::new(1.0_f32, pal.accent_border))
                    .corner_radius(egui::CornerRadius::same(pal.control_radius))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |hui| {
                        hui.set_min_width((hui.available_width() - 4.0).max(80.0));
                        hui.horizontal_wrapped(|row| {
                            row.label(
                                egui::RichText::new(format!("[{scheme_upper}]"))
                                    .font(egui::FontId::monospace(pal.m.font_sm))
                                    .strong()
                                    .color(pal.text_accent),
                            );
                            row.label(
                                egui::RichText::new(format!("{dest_prefix}:"))
                                    .size(pal.m.font_sm)
                                    .color(pal.text_muted),
                            );
                            row.label(
                                egui::RichText::new(&sanitized.host_display)
                                    .font(egui::FontId::monospace(pal.m.font_md))
                                    .strong()
                                    .color(pal.text_bright),
                            );
                        });
                    });

                if sanitized.has_userinfo_or_escapes {
                    ui.add_space(6.0);
                    egui::Frame::NONE
                        .fill(pal.chip_bg)
                        .stroke(egui::Stroke::new(1.0_f32, pal.warn_color))
                        .corner_radius(egui::CornerRadius::same(pal.control_radius))
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |wui| {
                            wui.set_min_width((wui.available_width() - 4.0).max(80.0));
                            wui.add(
                                egui::Label::new(
                                    egui::RichText::new(
                                        "Warning: URL contains embedded credentials (userinfo) or hidden control/directional characters.",
                                    )
                                    .size(pal.m.font_sm)
                                    .strong()
                                    .color(pal.warn_color),
                                )
                                .wrap(),
                            );
                        });
                }

                ui.add_space(8.0);
                egui::Frame::NONE
                    .fill(pal.surface_raised)
                    .stroke(egui::Stroke::new(1.0_f32, pal.border_control))
                    .corner_radius(egui::CornerRadius::same(pal.control_radius))
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |fui| {
                        fui.set_min_width((fui.available_width() - 4.0).max(80.0));
                        egui::ScrollArea::vertical()
                            .id_salt("confirm_external_url_scroll")
                            .max_height(140.0)
                            .auto_shrink([false, true])
                            .show(fui, |sui| {
                                sui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&sanitized.display_url)
                                            .font(egui::FontId::monospace(pal.m.font_sm))
                                            .color(pal.text_accent),
                                    )
                                    .wrap(),
                                );
                            });
                    });

                paint_modal_footer(ui, |ui| {
                    if dialog_button(ui, "Cancel", false, pal).clicked() {
                        cancelled = true;
                    }
                    if dialog_button(ui, "Copy Link", false, pal).clicked() {
                        copy_link = true;
                    }
                    if dialog_button(ui, "Open in Browser", true, pal).clicked() {
                        open_browser = true;
                    }
                });
            });

        if outcome.dismissed || cancelled {
            self.modals.pending_external_url = None;
        } else if copy_link {
            self.modals.pending_external_url = None;
            self.sync_clipboard_push(ClipboardPayload::plain(sanitized.url));
            self.runtime.status_msg = "Copied link to clipboard".into();
        } else if open_browser {
            self.modals.pending_external_url = None;
            ctx.open_url(egui::OpenUrl::new_tab(&sanitized.url));
            self.runtime.status_msg = format!("Opened external link: {}", sanitized.display_url);
        }
    }

    fn render_git_confirm_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        let Some(pending) = self.modals.pending_git_confirm.clone() else {
            return;
        };
        let (heading, message, confirm_label) = match &pending {
            PendingGitConfirm::ResetHard { short_oid, .. } => (
                "Confirm Hard Reset",
                format!(
                    "Reset current branch hard to {short_oid}? All uncommitted working-tree and staged changes will be permanently discarded."
                ),
                "Reset Hard",
            ),
            PendingGitConfirm::RollbackFile { entry } => (
                "Confirm Revert File",
                format!(
                    "Discard all local changes to '{}' and restore it to HEAD?",
                    entry.rel_path
                ),
                "Revert File",
            ),
            PendingGitConfirm::DeleteBranch { name } => (
                "Confirm Delete Branch",
                format!("Permanently delete local branch '{name}'?"),
                "Delete Branch",
            ),
            PendingGitConfirm::DropStash { label, .. } => (
                "Confirm Drop Stash",
                format!("Permanently drop '{label}'?"),
                "Drop Stash",
            ),
        };

        let mut confirmed = false;
        let mut cancelled = false;

        let outcome = ModalDialog::new("git_destructive_confirm_modal", heading, 430.0).show(
            ctx,
            pal,
            |ui| {
                ui.label(
                    egui::RichText::new(&message)
                        .size(pal.m.font_md)
                        .color(pal.text_bright),
                );
                paint_modal_footer(ui, |ui| {
                    if dialog_button(ui, "Cancel", false, pal).clicked() {
                        cancelled = true;
                    }
                    if dialog_button(ui, confirm_label, true, pal).clicked() {
                        confirmed = true;
                    }
                });
            },
        );

        if outcome.dismissed || cancelled {
            self.modals.pending_git_confirm = None;
            return;
        }
        if !confirmed {
            return;
        }
        self.modals.pending_git_confirm = None;
        match pending {
            PendingGitConfirm::ResetHard { oid, short_oid } => {
                if let Some(ref git) = self.vcs.git {
                    self.runtime.status_msg = git
                        .reset_to_commit(&oid, crag_vcs::GitResetMode::Hard)
                        .map_or_else(
                            |e| e.to_string(),
                            |()| format!("Reset (Hard) to {short_oid}"),
                        );
                    let _ = self.reload_all_buffers_from_disk_and_invalidate();
                    self.refresh_git_state();
                }
            }
            PendingGitConfirm::RollbackFile { entry } => {
                let Some(ref git) = self.vcs.git else {
                    self.runtime.status_msg =
                        format!("Rollback failed for {}: no Git repository", entry.rel_path);
                    return;
                };
                let restored_on_disk = match git.revert_file_to_head(&entry.rel_path) {
                    Ok(restored) => restored,
                    Err(err) => {
                        self.runtime.status_msg =
                            format!("Rollback failed for {}: {err}", entry.rel_path);
                        return;
                    }
                };
                let mut map = self.collect_carets_map();
                let mut rolled_back_bid = None;
                if let Some(bid) = self.workspace.vfs.id_for_path(&entry.abs_path) {
                    if restored_on_disk {
                        let mut dummy = CaretSet::single(0);
                        let carets = map.get_mut(&bid).unwrap_or(&mut dummy);
                        let reloaded_ok = self
                            .workspace
                            .vfs
                            .get_mut(bid)
                            .is_some_and(|b| b.reload_from_disk(carets).is_ok());
                        if reloaded_ok {
                            self.workspace.vfs.clear_conflict(bid);
                        }
                        rolled_back_bid = Some(bid);
                    } else {
                        self.workspace.vfs.clear_conflict(bid);
                        let mut gids = Vec::new();
                        self.workspace.splits.group_ids(&mut gids);
                        for gid in gids {
                            let indices: Vec<usize> =
                                self.workspace.splits.find_group(gid).map_or_default(|g| {
                                    g.tabs
                                        .iter()
                                        .enumerate()
                                        .filter_map(|(i, t)| {
                                            (t.buffer_id() == Some(bid)).then_some(i)
                                        })
                                        .collect()
                                });
                            if !indices.is_empty() {
                                self.force_close_multiple_discarding(gid, &indices);
                            }
                        }
                        self.discard_unreferenced_buffer(bid);
                    }
                }
                let reloaded_others = self.workspace.vfs.reload_all_from_disk(&mut map);
                self.apply_carets_map(&map);
                if let Some(bid) = rolled_back_bid {
                    self.clamp_open_carets_and_invalidate(bid);
                }
                self.invalidate_markdown_image_path(&entry.abs_path);
                if reloaded_others > 0 {
                    self.syntax.clear_all();
                    self.workers.clear_all_syntax_pending();
                    self.workers.clear_syntax_trees();
                    self.clear_markdown_image_cache();
                    self.workspace.image_cache.clear_decoded();
                    self.workers.clear_all_image_pending();
                    self.workspace.invalidate_all_find_bars();
                }
                self.refresh_git_state();
                self.runtime.status_msg = format!("Rolled back {}", entry.rel_path);
            }
            PendingGitConfirm::DeleteBranch { name } => {
                if let Some(ref git) = self.vcs.git {
                    self.runtime.status_msg = git
                        .delete_branch(&name)
                        .map_or_else(|e| e.to_string(), |()| format!("Deleted branch {name}"));
                    self.refresh_git_state();
                }
            }
            PendingGitConfirm::DropStash { oid, .. } => {
                if let Some(ref git) = self.vcs.git {
                    self.runtime.status_msg = git
                        .stash_drop_by_oid(&oid)
                        .map_or_else(|e| e.to_string(), |()| "Dropped stash".into());
                    self.request_stash_list();
                }
            }
        }
    }

    fn render_keymap_picker_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        if !self.modals.show_keymap_picker {
            return;
        }
        let mut chosen: Option<KeymapPreset> = None;
        let classic_preset = KeymapPreset::classic_for_platform();
        let current_preset = self.cfg.keymap_preset;

        let outcome = ModalDialog::new("first_launch_keymap_picker", "Choose Your Keymap", 480.0)
            .show(ctx, pal, |ui| {
                ui.label(
                    egui::RichText::new("Welcome to TextCrag — choose your preferred keymap:")
                        .size(pal.m.font_md)
                        .strong()
                        .color(pal.text_bright),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "You can switch presets or customize shortcuts anytime in Settings → Keymap.",
                    )
                    .size(pal.m.font_sm)
                    .color(pal.text_muted),
                );
                ui.add_space(12.0);

                let (std_desc, classic_desc) = if cfg!(target_os = "macos") {
                    (
                        "Cmd+P Go to File · Cmd+Shift+P Command Palette · Cmd+D Next Occurrence · Cmd+W Close Tab",
                        "Cmd+E Search All · Cmd+Backspace Delete Line · Cmd+D Duplicate Line · Cmd+, Settings",
                    )
                } else {
                    (
                        "Ctrl+P Go to File · Ctrl+Shift+P Command Palette · Ctrl+D Next Occurrence · Ctrl+W Close Tab",
                        "Ctrl+E Search All · Ctrl+Y Delete Line · Ctrl+D Duplicate Line · Ctrl+Alt+S Settings",
                    )
                };
                let cards = [
                    (
                        KeymapPreset::Standard,
                        "Standard (VS Code / Sublime Text style)",
                        std_desc,
                    ),
                    (classic_preset, classic_preset.label(), classic_desc),
                ];

                let card_w = (ui.available_width() - 22.0).max(200.0);
                for (preset, title, desc) in cards {
                    let selected = current_preset == preset;
                    let card_resp = egui::Frame::NONE
                        .fill(pal.editor_bg)
                        .stroke(egui::Stroke::new(
                            if selected { 1.5_f32 } else { 1.0_f32 },
                            if selected {
                                pal.tab_underline
                            } else {
                                pal.border_dark
                            },
                        ))
                        .corner_radius(egui::CornerRadius::same(4))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(card_w);
                            ui.label(
                                egui::RichText::new(title)
                                    .size(pal.m.font_md)
                                    .strong()
                                    .color(pal.text_bright),
                            );
                            ui.add_space(3.0);
                            ui.label(
                                egui::RichText::new(desc)
                                    .size(pal.m.font_xs)
                                    .color(pal.text_muted),
                            );
                        })
                        .response
                        .interact(egui::Sense::click());
                    if card_resp.clicked() {
                        chosen = Some(preset);
                    }
                    ui.add_space(8.0);
                }

                paint_modal_footer(ui, |ui| {
                    if dialog_button(ui, "Use Standard", true, pal).clicked() {
                        chosen = Some(KeymapPreset::Standard);
                    }
                    if dialog_button(ui, "Use Crag Classic", false, pal).clicked() {
                        chosen = Some(classic_preset);
                    }
                });
            });

        if outcome.dismissed && chosen.is_none() {
            chosen = Some(self.cfg.keymap_preset);
        }

        if let Some(preset) = chosen {
            self.cfg.keymap_preset = preset;
            self.cfg.keymap_onboarded = true;
            self.keymap = KeymapRegistry::from_preset(preset, &self.cfg.custom_shortcuts);
            self.runtime.keymap_revision = self.runtime.keymap_revision.wrapping_add(1);
            self.modals.show_keymap_picker = false;
            self.save_config();
            self.runtime.status_msg = format!("Keymap configured: {}", preset.label());
        }
    }

    fn render_pending_close_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        let Some(pending) = self.modals.pending_close.clone() else {
            return;
        };

        let mut dirty_titles: Vec<String> = Vec::new();
        let is_exit = matches!(pending, PendingCloseAction::ExitApp { .. });
        match &pending {
            PendingCloseAction::CloseTab { group_id, tab_idx } => {
                if let Some(tab) = self
                    .workspace
                    .splits
                    .find_group(*group_id)
                    .and_then(|g| g.tabs.get(*tab_idx))
                {
                    match tab.kind {
                        TabKind::Buffer(bid) => {
                            if let Some(b) = self.workspace.vfs.get(bid) {
                                dirty_titles.push(b.title.clone());
                            }
                        }
                        TabKind::Diff(did) => {
                            if let Some(d) = self.diff_merge.diff_tabs.get(&did) {
                                dirty_titles.push(d.tab_title.clone());
                            }
                        }
                        TabKind::Merge(mid) => {
                            if let Some(m) = self.diff_merge.merge_tabs.get(&mid) {
                                dirty_titles.push(m.tab_title.clone());
                            }
                        }
                    }
                }
            }
            PendingCloseAction::CloseMultiple {
                group_id,
                tab_indices,
            } => {
                if let Some(g) = self.workspace.splits.find_group(*group_id) {
                    for &idx in tab_indices {
                        if let Some(t) = g.tabs.get(idx) {
                            if self.tab_needs_close_confirm(t.kind) {
                                match t.kind {
                                    TabKind::Buffer(bid) => {
                                        if let Some(b) = self.workspace.vfs.get(bid) {
                                            dirty_titles.push(b.title.clone());
                                        }
                                    }
                                    TabKind::Diff(did) => {
                                        if let Some(d) = self.diff_merge.diff_tabs.get(&did) {
                                            dirty_titles.push(d.tab_title.clone());
                                        }
                                    }
                                    TabKind::Merge(mid) => {
                                        if let Some(m) = self.diff_merge.merge_tabs.get(&mid) {
                                            dirty_titles.push(m.tab_title.clone());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            PendingCloseAction::ExitApp { dirty_buffers } => {
                for &bid in dirty_buffers {
                    if let Some(b) = self.workspace.vfs.get(bid) {
                        dirty_titles.push(b.title.clone());
                    }
                }
                for d in self.diff_merge.diff_tabs.values() {
                    if d.is_dirty() {
                        dirty_titles.push(d.tab_title.clone());
                    }
                }
                for m in self.diff_merge.merge_tabs.values() {
                    if m.is_dirty() {
                        dirty_titles.push(m.tab_title.clone());
                    }
                }
            }
        }

        let heading = if dirty_titles.is_empty() && is_exit {
            "Confirm Exit"
        } else {
            "Unsaved Changes"
        };
        let prompt = if dirty_titles.is_empty() && is_exit {
            "Are you sure you want to exit TextCrag?".to_string()
        } else if dirty_titles.len() == 1 {
            format!(
                "Do you want to save changes to '{}' before closing?",
                dirty_titles[0]
            )
        } else {
            format!(
                "You have {} unsaved document(s). Save changes before closing?",
                dirty_titles.len()
            )
        };

        let mut choice: Option<&'static str> = None;

        let outcome =
            ModalDialog::new("unsaved_changes_modal", heading, 430.0).show(ctx, pal, |ui| {
                ui.label(
                    egui::RichText::new(&prompt)
                        .size(pal.m.font_md)
                        .color(pal.text_bright),
                );
                if dirty_titles.len() > 1 {
                    ui.add_space(6.0);
                    egui::Frame::NONE
                        .fill(pal.editor_bg)
                        .stroke(egui::Stroke::new(1.0_f32, pal.border_dark))
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            for title in dirty_titles.iter().take(8) {
                                ui.label(
                                    egui::RichText::new(format!("• {title}"))
                                        .size(pal.m.font_sm)
                                        .color(pal.text_primary),
                                );
                            }
                            if dirty_titles.len() > 8 {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "… and {} more",
                                        dirty_titles.len() - 8
                                    ))
                                    .size(pal.m.font_xs)
                                    .color(pal.text_muted),
                                );
                            }
                        });
                }
                paint_modal_footer(ui, |ui| {
                    if dialog_button(ui, "Cancel", false, pal).clicked() {
                        choice = Some("cancel");
                    }
                    let discard_lbl = if dirty_titles.is_empty() && is_exit {
                        "Exit"
                    } else {
                        "Don't Save"
                    };
                    if dialog_button(ui, discard_lbl, dirty_titles.is_empty(), pal).clicked() {
                        choice = Some("discard");
                    }
                    if !dirty_titles.is_empty() && dialog_button(ui, "Save", true, pal).clicked() {
                        choice = Some("save");
                    }
                });
            });

        if outcome.dismissed && choice.is_none() {
            choice = Some("cancel");
        }

        match choice {
            Some("cancel") => {
                self.modals.pending_close = None;
            }
            Some("discard") => {
                self.modals.pending_close = None;
                match pending {
                    PendingCloseAction::CloseTab { group_id, tab_idx } => {
                        self.force_close_tab_discarding(group_id, tab_idx);
                    }
                    PendingCloseAction::CloseMultiple {
                        group_id,
                        tab_indices,
                    } => {
                        self.force_close_multiple_discarding(group_id, &tab_indices);
                    }
                    PendingCloseAction::ExitApp { .. } => {
                        self.runtime.discard_dirty_on_exit = true;
                        self.runtime.allow_immediate_close = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            Some("save") => {
                self.modals.pending_close = None;
                let mut all_saved = true;
                match pending {
                    PendingCloseAction::CloseTab { group_id, tab_idx } => {
                        let kind_opt = self
                            .workspace
                            .splits
                            .find_group(group_id)
                            .and_then(|g| g.tabs.get(tab_idx))
                            .map(|t| t.kind);
                        if let Some(kind) = kind_opt {
                            all_saved =
                                self.save_tab_kind(kind) && !self.tab_needs_close_confirm(kind);
                            if !all_saved {
                                if let TabKind::Buffer(bid) = kind {
                                    let _ = self.attach_lossy_close_continuation(
                                        bid,
                                        PendingCloseAction::CloseTab { group_id, tab_idx },
                                    );
                                }
                            }
                        }
                        if all_saved {
                            self.force_close_tab(group_id, tab_idx);
                        }
                    }
                    PendingCloseAction::CloseMultiple {
                        group_id,
                        tab_indices,
                    } => {
                        let kinds: Vec<TabKind> = self
                            .workspace
                            .splits
                            .find_group(group_id)
                            .map_or_default(|g| {
                                tab_indices
                                    .iter()
                                    .filter_map(|&idx| g.tabs.get(idx).map(|t| t.kind))
                                    .collect()
                            });
                        let mut seen_bids = HashSet::new();
                        for kind in &kinds {
                            match *kind {
                                TabKind::Buffer(bid) => {
                                    if seen_bids.insert(bid)
                                        && self
                                            .workspace
                                            .vfs
                                            .get(bid)
                                            .is_some_and(|b| b.is_dirty() && !b.is_binary)
                                        && (!self.save_buffer_by_id(bid)
                                            || self
                                                .workspace
                                                .vfs
                                                .get(bid)
                                                .is_some_and(crag_core::TextBuffer::is_dirty))
                                    {
                                        let _ = self.attach_lossy_close_continuation(
                                            bid,
                                            PendingCloseAction::CloseMultiple {
                                                group_id,
                                                tab_indices: tab_indices.clone(),
                                            },
                                        );
                                        all_saved = false;
                                        break;
                                    }
                                }
                                other => {
                                    if self.tab_needs_close_confirm(other)
                                        && (!self.save_tab_kind(other)
                                            || self.tab_needs_close_confirm(other))
                                    {
                                        all_saved = false;
                                        break;
                                    }
                                }
                            }
                        }
                        if all_saved && !self.close_multiple_needs_confirm(group_id, &tab_indices) {
                            self.force_close_multiple(group_id, &tab_indices);
                        }
                    }
                    PendingCloseAction::ExitApp { dirty_buffers } => {
                        for bid in dirty_buffers {
                            if !self.save_buffer_by_id(bid)
                                || self
                                    .workspace
                                    .vfs
                                    .get(bid)
                                    .is_some_and(crag_core::TextBuffer::is_dirty)
                            {
                                let remaining = self.dirty_buffers_for_exit();
                                let _ = self.attach_lossy_close_continuation(
                                    bid,
                                    PendingCloseAction::ExitApp {
                                        dirty_buffers: remaining,
                                    },
                                );
                                all_saved = false;
                                break;
                            }
                        }
                        if all_saved {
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
                            for did in dirty_dids {
                                if !self.save_tab_kind(TabKind::Diff(did))
                                    || self.tab_needs_close_confirm(TabKind::Diff(did))
                                {
                                    all_saved = false;
                                    break;
                                }
                            }
                        }
                        if all_saved {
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
                                if !self.save_tab_kind(TabKind::Merge(mid)) {
                                    all_saved = false;
                                    break;
                                }
                            }
                        }
                        if all_saved {
                            self.runtime.allow_immediate_close = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn save_tab_kind(&mut self, kind: TabKind) -> bool {
        match kind {
            TabKind::Buffer(bid) => self.save_buffer_by_id(bid),
            TabKind::Diff(did) => {
                let pending = self.diff_merge.diff_tabs.get_mut(&did).map_or_default(|d| {
                    d.commit_unified_inline_edit();
                    d.collect_pending_saves()
                });
                let mut ok = true;
                for (path, txt) in pending {
                    if !self.apply_diff_changes(did, path, txt) {
                        ok = false;
                    }
                }
                ok
            }
            TabKind::Merge(mid) => {
                if let Some(m) = self.diff_merge.merge_tabs.get(&mid) {
                    let rel = m.rel_path.clone();
                    let target = m.target_output_path.clone();
                    let resolved = m.formatted_resolved_text();
                    self.resolve_merge_tab(mid, rel, target, resolved)
                } else {
                    true
                }
            }
        }
    }
}

#[cfg(test)]
mod stacked_modal_tests {
    use super::*;
    use crate::test_support;
    use crag_vcs::{BranchInfo, StashEntry};
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Vec2};

    fn count_fullscreen_scrims(
        out: &egui::FullOutput,
        screen: Rect,
        scrim_bg: egui::Color32,
    ) -> usize {
        fn walk(shape: &egui::Shape, screen: Rect, scrim_bg: egui::Color32, count: &mut usize) {
            match shape {
                egui::Shape::Rect(r) => {
                    if r.fill == scrim_bg
                        && (r.rect.width() - screen.width()).abs() < 2.0
                        && (r.rect.height() - screen.height()).abs() < 2.0
                    {
                        *count += 1;
                    }
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        walk(s, screen, scrim_bg, count);
                    }
                }
                _ => {}
            }
        }
        let mut count = 0;
        for cs in &out.shapes {
            walk(&cs.shape, screen, scrim_bg, &mut count);
        }
        count
    }

    fn count_foreground_layers(ctx: &egui::Context) -> usize {
        ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .into_iter()
                .filter(|lid| lid.order == egui::Order::Foreground)
                .count()
        })
    }

    fn click_events(pos: Pos2) -> Vec<Event> {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn branches_delete_confirm_suspends_parent_and_survives_escape_and_header_close_x() {
        let ctx = test_support::make_ctx();
        let mut app = TextCragApp::new(None, None, None, true);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let pal = ThemePalette::for_theme(app.cfg.theme, app.cfg.ui_font_size);

        app.modals.branches_popup.open = true;
        app.modals.branches_popup.branches = vec![
            BranchInfo {
                name: "main".into(),
                is_remote: false,
                is_head: true,
                upstream: None,
                ahead: 0,
                behind: 0,
            },
            BranchInfo {
                name: "feat/cleanup".into(),
                is_remote: false,
                is_head: false,
                upstream: None,
                ahead: 0,
                behind: 0,
            },
        ];

        // Settle BranchesPopup, open row submenu, and click Delete
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| {
                app.render_frame(c);
            },
        );
        let (f_open, ()) = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        let feat_rect = test_support::find_text_rect(&f_open, "feat/cleanup").expect("branch row");
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, click_events(feat_rect.center())),
            |c| app.render_frame(c),
        );
        let (f_sub, ()) = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        let del_rect = test_support::find_text_rect(&f_sub, "Delete").expect("Delete menu row");
        let (f_click_del, ()) = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, click_events(del_rect.center())),
            |c| app.render_frame(c),
        );
        assert!(
            matches!(
                app.modals.pending_git_confirm,
                Some(PendingGitConfirm::DeleteBranch { ref name }) if name == "feat/cleanup"
            ),
            "Clicking Delete must arm DeleteBranch confirmation"
        );
        assert_eq!(
            count_fullscreen_scrims(&f_click_del, screen, pal.scrim_bg),
            1,
            "Frame clicking Delete must never double-paint scrims"
        );

        // Next frame(s): ONLY Confirm Delete Branch renders (1 scrim, 1 foreground modal, parent suspended)
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        let (f_confirm, ()) = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        assert!(test_support::find_text_rect(&f_confirm, "Confirm Delete Branch").is_some());
        assert!(
            test_support::find_text_rect(&f_confirm, "Git Branches").is_none(),
            "Suspended BranchesPopup must not render behind confirmation modal"
        );
        assert_eq!(
            count_fullscreen_scrims(&f_confirm, screen, pal.scrim_bg),
            1,
            "Exactly one scrim must render while confirmation modal is open"
        );
        assert_eq!(
            count_foreground_layers(&ctx),
            1,
            "Exactly one Foreground modal layer must render while confirmation modal is open"
        );

        // Escape cancels ONLY the confirmation modal, keeping BranchesPopup intact on the next frame
        let esc = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![esc.clone()]),
            |c| app.render_frame(c),
        );
        assert!(app.modals.pending_git_confirm.is_none());
        assert!(
            app.modals.branches_popup.open,
            "Escape on DeleteBranch confirm must leave parent BranchesPopup open"
        );
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        let (f_resumed, ()) = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        assert!(test_support::find_text_rect(&f_resumed, "Git Branches").is_some());

        // Re-trigger DeleteBranch confirm and click its header `×` button -> must NOT dismiss BranchesPopup
        app.modals.pending_git_confirm = Some(PendingGitConfirm::DeleteBranch {
            name: "feat/cleanup".into(),
        });
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        let confirm_rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("git_destructive_confirm_modal")))
            .expect("confirm modal rect");
        let btn_sz = (pal.m.header_h - 8.0).clamp(18.0, 26.0);
        let close_x = Pos2::new(
            confirm_rect.max.x - 10.0 - btn_sz * 0.5,
            confirm_rect.min.y + pal.m.header_h * 0.5,
        );
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, click_events(close_x)),
            |c| app.render_frame(c),
        );
        assert!(app.modals.pending_git_confirm.is_none());
        assert!(
            app.modals.branches_popup.open,
            "Clicking confirm modal header '×' must not close suspended BranchesPopup"
        );
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        let (f_after_x, ()) = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        assert!(app.modals.branches_popup.open);
        assert!(test_support::find_text_rect(&f_after_x, "Git Branches").is_some());
    }

    #[test]
    fn stash_drop_confirm_and_settings_backup_cfg_survive_blocking_confirm_suspension() {
        let ctx = test_support::make_ctx();
        let mut app = TextCragApp::new(None, None, None, true);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let pal = ThemePalette::for_theme(app.cfg.theme, app.cfg.ui_font_size);

        // 1. StashDialog -> Drop suspends StashDialog and restores cleanly on Escape
        app.modals.stash_dialog.open = true;
        app.modals.stash_dialog.unstash_mode = true;
        app.modals.stash_dialog.entries = vec![StashEntry {
            index: 0,
            message: "WIP refactor".into(),
            oid: "abc123".into(),
        }];
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        let (f_stash, ()) = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        let drop_rect = test_support::find_text_rect(&f_stash, "Drop").expect("Drop button");
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, click_events(drop_rect.center())),
            |c| app.render_frame(c),
        );
        assert!(matches!(
            app.modals.pending_git_confirm,
            Some(PendingGitConfirm::DropStash { .. })
        ));
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        let (f_confirm, ()) = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        assert!(test_support::find_text_rect(&f_confirm, "Confirm Drop Stash").is_some());
        assert!(test_support::find_text_rect(&f_confirm, "Unstash Changes").is_none());
        assert_eq!(count_fullscreen_scrims(&f_confirm, screen, pal.scrim_bg), 1);
        assert_eq!(count_foreground_layers(&ctx), 1);

        let esc = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![esc.clone()]),
            |c| app.render_frame(c),
        );
        assert!(app.modals.pending_git_confirm.is_none());
        assert!(app.modals.stash_dialog.open);
        app.modals.stash_dialog.open = false;

        // 2. SettingsDialog open with unapplied edits + pending_close -> backup_cfg preserved!
        let orig_soft_wrap = app.cfg.soft_wrap;
        app.modals.settings_dialog.open = true;
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        assert!(app.modals.settings_dialog.backup_cfg.is_some());
        app.cfg.soft_wrap = !orig_soft_wrap;

        app.modals.pending_close = Some(PendingCloseAction::ExitApp {
            dirty_buffers: Vec::new(),
        });
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        let (f_exit, ()) = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![]),
            |c| app.render_frame(c),
        );
        assert!(test_support::find_text_rect(&f_exit, "Confirm Exit").is_some());
        assert_eq!(count_fullscreen_scrims(&f_exit, screen, pal.scrim_bg), 1);
        assert_eq!(count_foreground_layers(&ctx), 1);
        assert!(
            app.modals.settings_dialog.was_open,
            "SettingsDialog::was_open must stay true while suspended so backup_cfg is not clobbered"
        );
        assert_eq!(
            app.modals
                .settings_dialog
                .backup_cfg
                .as_ref()
                .map(|b| b.soft_wrap),
            Some(orig_soft_wrap)
        );

        // Cancel pending_close via Escape, then Escape Settings -> must restore original backup_cfg!
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![esc.clone()]),
            |c| app.render_frame(c),
        );
        assert!(app.modals.pending_close.is_none());
        assert!(app.modals.settings_dialog.open);
        let _ = test_support::run_frame_ui(
            &ctx,
            test_support::raw_input_sized(1280.0, 800.0, vec![esc]),
            |c| app.render_frame(c),
        );
        assert!(!app.modals.settings_dialog.open);
        assert_eq!(
            app.cfg.soft_wrap, orig_soft_wrap,
            "Cancelling Settings after pending_close must still restore pre-edit backup_cfg"
        );
    }
}
