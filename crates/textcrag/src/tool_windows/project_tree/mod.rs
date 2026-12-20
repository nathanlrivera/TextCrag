//! `Project` Panel (`Alt+1`) with Quick Filter (type-to-filter), VCS filename coloring,
//! *Reveal Active File in Tree*, *Compact Nested Folders*, `Ctrl+D` Compare 2 Selected Files,
//! and File CRUD (`Alt+Ins`, `Shift+F6`, `F5`, `F6`, `Del`).

mod modals;
mod model;
#[cfg(test)]
mod tests;

pub(crate) use modals::FileOpModal;

use self::model::{
    delete_shortcut_label, file_name_lossy, TreeModel, TreeNavKey, TreeRow, MAX_EXPAND_SUBTREE_DIRS,
};
use crate::platform_shell::{reveal_in_os_label, CopyPathKind};
use crate::theme::{font_ui_medium, paint_list_row_bg, ThemePalette};
use crate::widgets::icons::{paint_file_or_image_icon, paint_icon, UiIcon};
use crate::widgets::menu_and_bars::{menu_row, menu_separator, menu_submenu};
use crate::widgets::quick_filter::QuickFilterState;
use crag_core::{ActionId, KeymapRegistry};
use crag_vcs::FileVcsStatus;
use egui::{FontId, Key, Pos2, Rect, Ui};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Persistent UI state for the `Project` panel.
#[derive(Debug, Default)]
pub(crate) struct ProjectTreeState {
    pub(crate) expanded: HashSet<PathBuf>,
    pub(crate) selected: Vec<PathBuf>,
    pub(crate) quick_filter: QuickFilterState,
    pub(crate) file_op_modal: Option<FileOpModal>,
    pub(crate) file_op_error: Option<String>,
    pub(crate) sort_by_type: bool,
    file_op_modal_focused_title: Option<&'static str>,
    nav_scroll_needed: bool,
    model: TreeModel,
}

/// Actions emitted by a single frame of [`ProjectTreeState::show`].
#[derive(Debug, Default)]
pub(crate) struct ProjectTreeOutcome {
    pub(crate) open_file: Option<PathBuf>,
    pub(crate) open_file_to_side: Option<PathBuf>,
    pub(crate) open_files: Vec<PathBuf>,
    pub(crate) compare_files: Option<(PathBuf, PathBuf)>,
    pub(crate) compare_with_editor: Option<PathBuf>,
    pub(crate) compare_with_picker: Option<PathBuf>,
    pub(crate) compare_with_clipboard: Option<PathBuf>,
    pub(crate) copy_paths: Option<(Vec<PathBuf>, CopyPathKind)>,
    pub(crate) reveal_in_os: Option<PathBuf>,
    pub(crate) open_in_terminal: Option<PathBuf>,
    pub(crate) find_in_folder: Option<(PathBuf, bool)>,
    pub(crate) show_git_history: Option<(PathBuf, bool)>,
    pub(crate) git_show_diff: Option<PathBuf>,
    pub(crate) git_stage_file: Option<PathBuf>,
    pub(crate) git_unstage_file: Option<PathBuf>,
    pub(crate) git_revert_file: Option<PathBuf>,
    pub(crate) reload_from_disk: bool,
    pub(crate) created_file: Option<PathBuf>,
    pub(crate) copied_dir: Option<PathBuf>,
    pub(crate) renamed_file: Option<(PathBuf, PathBuf)>,
    pub(crate) deleted_file: Option<(PathBuf, String)>,
    pub(crate) deleted_files: Vec<PathBuf>,
    pub(crate) focus_editor: bool,
    pub(crate) focus_tree: bool,
    pub(crate) refresh_git: bool,
}

/// Read-only inputs required to render one frame of the `Project` panel.
pub(crate) struct ProjectTreeContext<'a> {
    pub(crate) focused: bool,
    pub(crate) project_root: Option<&'a Path>,
    pub(crate) git_workdir: Option<&'a Path>,
    pub(crate) vcs_statuses: &'a HashMap<PathBuf, FileVcsStatus>,
    pub(crate) compact_dirs: bool,
    pub(crate) keymap: &'a KeymapRegistry,
    pub(crate) pal: &'a ThemePalette,
}

/// Deferred row interaction produced while borrowing `&TreeRow` immutably from `TreeModel`.
#[derive(Clone, Copy)]
struct FileSelectionView<'a> {
    selected: &'a [PathBuf],
    open_files: &'a [PathBuf],
}

enum RowAction {
    None,
    DirClick {
        path: PathBuf,
        multi_select: bool,
        was_open: bool,
    },
    FileOpen(PathBuf),
    FileMultiSelect(PathBuf),
    RightClickSelect(PathBuf),
    OpenModal(FileOpModal),
    ExpandSubtree(PathBuf),
    CollapseSubtree(PathBuf),
    ReloadTree,
}

impl ProjectTreeState {
    /// Clears cached directory listings so the next frame refreshes from disk.
    pub(crate) fn invalidate_dir_cache(&mut self) {
        self.model.invalidate();
    }

    /// Resets the one-shot input focus latch for an active file-op modal (used when suspended
    /// behind a blocking confirmation modal so resuming re-focuses the prompt field once).
    pub(crate) fn reset_file_op_modal_focus(&mut self) {
        self.file_op_modal_focused_title = None;
    }

    /// Expands all ancestor directories of `file` up to `root` and selects `file`.
    pub(crate) fn reveal_file(&mut self, root: &Path, file: &Path) {
        self.invalidate_dir_cache();
        let canon_root = self.model.canonicalize_cached(root);
        let canon_file = self.model.canonicalize_cached(file);
        let mut cur = canon_file.parent();
        while let Some(dir) = cur {
            self.expanded.insert(dir.to_path_buf());
            if dir == canon_root {
                break;
            }
            cur = dir.parent();
        }
        self.selected = vec![canon_file];
    }

    /// Opens the New File modal targeting the currently selected directory (or project root).
    pub(crate) fn trigger_new_file(&mut self, project_root: Option<&Path>) {
        let canon_root = self.model.sync_cache(project_root, self.sort_by_type);
        if let Some(dir) = self.active_target_dir(canon_root.as_deref()) {
            self.open_file_op(FileOpModal::NewFile {
                parent_dir: dir,
                name: String::new(),
            });
        }
    }

    /// Opens the New Directory modal targeting the currently selected directory (or project root).
    pub(crate) fn trigger_new_dir(&mut self, project_root: Option<&Path>) {
        let canon_root = self.model.sync_cache(project_root, self.sort_by_type);
        if let Some(dir) = self.active_target_dir(canon_root.as_deref()) {
            self.open_file_op(FileOpModal::NewDir {
                parent_dir: dir,
                name: String::new(),
            });
        }
    }

    /// Returns the pair of selected paths when exactly 2 entries are selected for comparison.
    pub(crate) fn selected_compare_pair(&self) -> Option<(PathBuf, PathBuf)> {
        (self.selected.len() == 2).then(|| (self.selected[0].clone(), self.selected[1].clone()))
    }

    /// Renders the `Project` panel and returns any triggered actions.
    pub(crate) fn show(&mut self, ui: &mut Ui, ctx: &ProjectTreeContext<'_>) -> ProjectTreeOutcome {
        let canon_root = self.model.sync_cache(ctx.project_root, self.sort_by_type);
        let pal = ctx.pal;
        let mut outcome = ProjectTreeOutcome::default();

        self.handle_keyboard_shortcuts(ui, ctx, canon_root.as_deref(), &mut outcome);
        if self.file_op_modal.is_some() {
            crate::theme::mark_app_modal_open_this_pass(ui.ctx());
        }

        let tree_rect = ui.available_rect_before_wrap();

        if let Some(root) = canon_root.as_deref() {
            self.expanded.insert(root.to_path_buf());
            self.model.build_visible_rows(
                root,
                &self.expanded,
                ctx.compact_dirs,
                self.sort_by_type,
                &self.quick_filter,
            );
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(0, 6))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    self.render_virtualized_tree_rows(ui, ctx, &mut outcome);
                });
        } else {
            self.model.clear_visible_rows();
            egui::ScrollArea::both()
                .id_salt("project_tree_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    Self::paint_empty_state(ui, "No folder open.\nUse File → Open Folder...", pal);
                    ui.add_space(8.0);
                });
        }
        self.nav_scroll_needed = false;

        self.quick_filter.paint_chip(
            ui,
            tree_rect,
            self.model.any_visible_match() || !self.quick_filter.is_active(),
            pal,
        );

        // Render File CRUD modal if active
        self.render_file_op_modal(ui.ctx(), ctx.project_root, pal, &mut outcome);

        outcome
    }

    fn open_file_op(&mut self, modal: FileOpModal) {
        self.file_op_error = None;
        self.file_op_modal = Some(modal);
    }

    fn toggle_selected_path(&mut self, path: PathBuf) {
        let mut removed = false;
        self.selected.retain(|p| {
            if self.model.canonicalize_cached(p) == path {
                removed = true;
                false
            } else {
                true
            }
        });
        if !removed {
            self.selected.push(path);
        }
    }

    fn handle_keyboard_shortcuts(
        &mut self,
        ui: &mut Ui,
        ctx: &ProjectTreeContext<'_>,
        canon_root: Option<&Path>,
        outcome: &mut ProjectTreeOutcome,
    ) {
        if !ctx.focused
            || self.file_op_modal.is_some()
            || crate::theme::background_blocked_by_modal(ui)
            || ui.ctx().egui_wants_keyboard_input()
            || crate::theme::any_overlay_menu_or_popup_open(ui.ctx())
        {
            return;
        }
        if self.quick_filter.handle_input(ui.ctx()) {
            outcome.focus_editor = true;
        }
        let mut nav_key = None;
        ui.input(|i| {
            if i.modifiers.alt && i.key_pressed(Key::Insert) {
                if let Some(dir) = self.active_target_dir(canon_root) {
                    self.open_file_op(FileOpModal::NewFile {
                        parent_dir: dir,
                        name: String::new(),
                    });
                }
            } else if i.modifiers.shift && i.key_pressed(Key::F6) {
                if let Some(sel) = self.selected.first().cloned() {
                    let name = file_name_lossy(&sel);
                    self.open_file_op(FileOpModal::Rename {
                        target: sel,
                        new_name: name,
                    });
                }
            } else if !i.modifiers.shift && !i.modifiers.ctrl && i.key_pressed(Key::F5) {
                if let Some(sel) = self.selected.first().cloned() {
                    let name = file_name_lossy(&sel);
                    self.open_file_op(FileOpModal::Copy {
                        target: sel,
                        dest_name: format!("copy_{name}"),
                    });
                }
            } else if !i.modifiers.shift && !i.modifiers.ctrl && i.key_pressed(Key::F6) {
                if let Some(sel) = self.selected.first().cloned() {
                    let dest_path = sel.to_string_lossy().into_owned();
                    self.open_file_op(FileOpModal::Move {
                        target: sel,
                        dest_path,
                    });
                }
            } else if i.key_pressed(Key::Delete) {
                if let Some(sel) = self.selected.first().cloned() {
                    self.open_file_op(FileOpModal::ConfirmDelete { target: sel });
                }
            } else if (i.modifiers.command || i.modifiers.ctrl || i.modifiers.mac_cmd)
                && i.key_pressed(Key::D)
            {
                if self.selected.len() == 2 {
                    outcome.compare_files =
                        Some((self.selected[0].clone(), self.selected[1].clone()));
                } else if self.selected.len() == 1 && self.selected[0].is_file() {
                    outcome.compare_with_editor = Some(self.selected[0].clone());
                }
            } else if i.key_pressed(Key::ArrowDown) {
                nav_key = Some(TreeNavKey::ArrowDown);
            } else if i.key_pressed(Key::ArrowUp) {
                nav_key = Some(TreeNavKey::ArrowUp);
            } else if i.key_pressed(Key::ArrowRight) {
                nav_key = Some(TreeNavKey::ArrowRight);
            } else if i.key_pressed(Key::ArrowLeft) {
                nav_key = Some(TreeNavKey::ArrowLeft);
            } else if i.key_pressed(Key::Enter) {
                nav_key = Some(TreeNavKey::Enter);
            }
        });

        if let Some(key) = nav_key {
            let nav_out =
                self.model
                    .apply_nav_key(key, canon_root, &mut self.selected, &mut self.expanded);
            if nav_out.nav_scroll_needed {
                self.nav_scroll_needed = true;
            }
            if let Some(path) = nav_out.open_file {
                outcome.open_file = Some(path);
            }
            if nav_out.focus_editor {
                outcome.focus_editor = true;
            }
        }
    }

    fn render_virtualized_tree_rows(
        &mut self,
        ui: &mut Ui,
        ctx: &ProjectTreeContext<'_>,
        outcome: &mut ProjectTreeOutcome,
    ) {
        let canon_selected = self.model.canonicalize_set(&self.selected);
        let selected_row_idx = if self.nav_scroll_needed {
            self.selected.first().and_then(|s| {
                let cs = self.model.canonicalize_cached(s);
                self.model.visible_rows().iter().position(|r| r.path == cs)
            })
        } else {
            None
        };
        let row_count = self.model.visible_rows().len();
        let row_h = ctx.pal.m.row_h;
        let nav_scroll_needed = self.nav_scroll_needed;
        let multi_open_files: Vec<PathBuf> = if self.selected.len() > 1 {
            self.selected
                .iter()
                .filter(|p| {
                    let cp = self.model.canonicalize_cached(p);
                    self.model.is_cached_dir(&cp) != Some(true)
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let mut pending_actions: Vec<RowAction> = Vec::new();
        let canon_root_owned = self.model.visible_rows().first().map(|r| r.path.clone());

        let scroll_out = egui::ScrollArea::both()
            .id_salt("project_tree_scroll")
            .auto_shrink([false, false])
            .show_rows(ui, row_h, row_count, |ui, row_range| {
                ui.spacing_mut().item_spacing.y = 2.0;

                if let Some(sel_idx) = selected_row_idx {
                    if !row_range.contains(&sel_idx) {
                        let pitch = row_h + 2.0;
                        let origin_y = ui.cursor().min.y - (row_range.start as f32) * pitch;
                        let target_rect = Rect::from_min_size(
                            Pos2::new(ui.cursor().min.x, origin_y + (sel_idx as f32) * pitch),
                            egui::vec2(ui.available_width().max(140.0), row_h),
                        );
                        ui.scroll_to_rect(target_rect, None);
                    }
                }

                let end = row_range.end.min(self.model.visible_rows().len());
                for idx in row_range.start..end {
                    let row = &self.model.visible_rows()[idx];
                    let is_sel = canon_selected.contains(&row.path);
                    let action = if row.is_dir {
                        Self::paint_dir_row(ui, row, is_sel, nav_scroll_needed, ctx, outcome)
                    } else {
                        let sel_view = FileSelectionView {
                            selected: &self.selected,
                            open_files: &multi_open_files,
                        };
                        Self::paint_file_row(
                            ui,
                            row,
                            is_sel,
                            nav_scroll_needed,
                            sel_view,
                            ctx,
                            outcome,
                        )
                    };
                    if !matches!(action, RowAction::None) {
                        pending_actions.push(action);
                    }
                }
            });

        if let Some(root_path) = canon_root_owned {
            let pitch = row_h + 2.0;
            let content_h = row_count as f32 * pitch;
            let empty_top = (scroll_out.inner_rect.min.y + content_h
                - scroll_out.state.clamped_offset().y)
                .max(scroll_out.inner_rect.min.y);
            if empty_top + 4.0 < scroll_out.inner_rect.max.y {
                let empty_rect = Rect::from_min_max(
                    Pos2::new(scroll_out.inner_rect.min.x, empty_top),
                    scroll_out.inner_rect.max,
                );
                let bg_resp = ui.interact(
                    empty_rect,
                    ui.scope_id().with("project_tree_empty_bg"),
                    egui::Sense::click(),
                );
                let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());
                let pal = ctx.pal;
                bg_resp.context_menu(|ui| {
                    if modal_open {
                        ui.close();
                        return;
                    }
                    let new_file_sc = ctx.keymap.shortcut_label(ActionId::NewFile);
                    let new_dir_sc = ctx.keymap.shortcut_label(ActionId::NewDirectory);
                    if menu_row(ui, None, "New File...", &new_file_sc, pal) {
                        pending_actions.push(RowAction::OpenModal(FileOpModal::NewFile {
                            parent_dir: root_path.clone(),
                            name: String::new(),
                        }));
                        ui.close();
                    }
                    if menu_row(ui, None, "New Directory...", &new_dir_sc, pal) {
                        pending_actions.push(RowAction::OpenModal(FileOpModal::NewDir {
                            parent_dir: root_path.clone(),
                            name: String::new(),
                        }));
                        ui.close();
                    }
                    menu_separator(ui, pal);
                    if menu_row(ui, None, "Find in Project...", "", pal) {
                        outcome.find_in_folder = Some((root_path.clone(), false));
                        ui.close();
                    }
                    if menu_row(ui, None, "Collapse All", "", pal) {
                        pending_actions.push(RowAction::CollapseSubtree(root_path.clone()));
                        ui.close();
                    }
                    if menu_row(ui, None, "Reload from Disk", "", pal) {
                        pending_actions.push(RowAction::ReloadTree);
                        ui.close();
                    }
                    menu_separator(ui, pal);
                    if menu_row(ui, None, reveal_in_os_label(), "", pal) {
                        outcome.reveal_in_os = Some(root_path.clone());
                        ui.close();
                    }
                    if menu_row(ui, None, "Open in Terminal", "", pal) {
                        outcome.open_in_terminal = Some(root_path.clone());
                        ui.close();
                    }
                });
            }
        }

        if !pending_actions.is_empty() {
            ui.ctx().request_repaint();
        }
        for action in pending_actions {
            match action {
                RowAction::None => {}
                RowAction::DirClick {
                    path,
                    multi_select,
                    was_open,
                } => {
                    outcome.focus_tree = true;
                    if multi_select {
                        self.toggle_selected_path(path);
                    } else {
                        self.selected = vec![path.clone()];
                        if was_open && !self.quick_filter.is_active() {
                            self.model.remove_expanded_dir(&path, &mut self.expanded);
                        } else {
                            self.expanded.insert(path);
                        }
                    }
                }
                RowAction::FileOpen(path) => {
                    self.selected = vec![path.clone()];
                    outcome.open_file = Some(path);
                }
                RowAction::FileMultiSelect(path) => {
                    self.toggle_selected_path(path);
                    outcome.focus_tree = true;
                }
                RowAction::RightClickSelect(path) => {
                    if !canon_selected.contains(&path) {
                        self.selected = vec![path];
                    }
                    outcome.focus_tree = true;
                }
                RowAction::OpenModal(modal) => {
                    self.open_file_op(modal);
                    outcome.focus_tree = true;
                }
                RowAction::ExpandSubtree(dir) => {
                    self.model.expand_subtree(
                        &dir,
                        &mut self.expanded,
                        self.sort_by_type,
                        MAX_EXPAND_SUBTREE_DIRS,
                    );
                    outcome.focus_tree = true;
                }
                RowAction::CollapseSubtree(dir) => {
                    let canon_root = ctx.project_root.map(|r| self.model.canonicalize_cached(r));
                    self.model
                        .collapse_subtree(&dir, canon_root.as_deref(), &mut self.expanded);
                    outcome.focus_tree = true;
                }
                RowAction::ReloadTree => {
                    self.invalidate_dir_cache();
                    outcome.reload_from_disk = true;
                    outcome.refresh_git = true;
                    outcome.focus_tree = true;
                }
            }
        }
    }

    fn paint_empty_state(ui: &mut Ui, message: &str, pal: &ThemePalette) {
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(message)
                        .size(pal.m.font_md)
                        .color(pal.text_muted),
                );
            });
    }

    fn paint_dir_row(
        ui: &mut Ui,
        row: &TreeRow,
        is_sel: bool,
        nav_scroll_needed: bool,
        ctx: &ProjectTreeContext<'_>,
        outcome: &mut ProjectTreeOutcome,
    ) -> RowAction {
        let pal = ctx.pal;
        let focused = ctx.focused;
        let indent = row.depth as f32 * (18.0 * pal.m.scale);

        let (rect, resp) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(140.0), pal.m.row_h),
            egui::Sense::click(),
        );
        if is_sel && nav_scroll_needed {
            resp.scroll_to_me(None);
        }
        paint_list_row_bg(
            ui.painter(),
            rect,
            egui::vec2(8.0, 1.0),
            is_sel,
            focused,
            resp.hovered(),
            pal,
        );

        let chev_x = rect.min.x + 16.0 + indent;
        paint_icon(
            ui.painter(),
            egui::pos2(chev_x, rect.center().y),
            (pal.m.icon_sz - 4.0).max(11.0),
            if row.is_open {
                UiIcon::ChevronDown
            } else {
                UiIcon::ChevronRight
            },
            pal.row_muted_fg(is_sel, focused),
        );
        let fold_x = chev_x + (16.0 * pal.m.scale).round();
        paint_icon(
            ui.painter(),
            egui::pos2(fold_x, rect.center().y),
            (pal.m.icon_sz - 1.0).max(13.0),
            if row.is_open {
                UiIcon::FolderOpen
            } else {
                UiIcon::Folder
            },
            if is_sel && focused {
                pal.text_bright
            } else {
                pal.folder_color
            },
        );
        let dir_text_x = fold_x + pal.m.icon_sz * 0.5 + 8.0;
        let dir_clip = Rect::from_min_max(
            Pos2::new(dir_text_x, rect.min.y),
            Pos2::new((rect.max.x - 14.0).max(dir_text_x + 12.0), rect.max.y),
        )
        .intersect(ui.clip_rect());
        let dir_font = if (is_sel && focused) || row.depth == 0 {
            font_ui_medium(pal.m.font_sm)
        } else {
            FontId::proportional(pal.m.font_sm)
        };
        ui.painter().with_clip_rect(dir_clip).text(
            egui::pos2(dir_text_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            &row.label,
            dir_font,
            pal.row_fg(is_sel, focused, pal.text_primary),
        );

        let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());
        let mut action = RowAction::None;
        if !modal_open {
            if resp.clicked() {
                action = RowAction::DirClick {
                    path: row.path.clone(),
                    multi_select: ui
                        .input(|i| i.modifiers.command || i.modifiers.ctrl || i.modifiers.mac_cmd),
                    was_open: row.is_open,
                };
            } else if resp.secondary_clicked() {
                action = RowAction::RightClickSelect(row.path.clone());
            }
        }
        resp.context_menu(|ui| {
            if modal_open {
                ui.close();
                return;
            }
            let new_file_sc = ctx.keymap.shortcut_label(ActionId::NewFile);
            let new_dir_sc = ctx.keymap.shortcut_label(ActionId::NewDirectory);
            let del_sc = delete_shortcut_label(cfg!(target_os = "macos"));
            if menu_row(ui, None, "New File...", &new_file_sc, pal) {
                action = RowAction::OpenModal(FileOpModal::NewFile {
                    parent_dir: row.path.clone(),
                    name: String::new(),
                });
                ui.close();
            }
            if menu_row(ui, None, "New Directory...", &new_dir_sc, pal) {
                action = RowAction::OpenModal(FileOpModal::NewDir {
                    parent_dir: row.path.clone(),
                    name: String::new(),
                });
                ui.close();
            }
            menu_separator(ui, pal);
            if menu_row(ui, None, "Find in Folder...", "", pal) {
                outcome.find_in_folder = Some((row.path.clone(), false));
                ui.close();
            }
            if menu_row(ui, None, "Replace in Folder...", "", pal) {
                outcome.find_in_folder = Some((row.path.clone(), true));
                ui.close();
            }
            menu_separator(ui, pal);
            if menu_row(ui, None, "Copy Path", "", pal) {
                outcome.copy_paths = Some((vec![row.path.clone()], CopyPathKind::Absolute));
                ui.close();
            }
            if row.depth > 0 && menu_row(ui, None, "Copy Relative Path", "", pal) {
                outcome.copy_paths = Some((vec![row.path.clone()], CopyPathKind::Relative));
                ui.close();
            }
            if menu_row(ui, None, "Copy Name", "", pal) {
                outcome.copy_paths = Some((vec![row.path.clone()], CopyPathKind::FileName));
                ui.close();
            }
            menu_separator(ui, pal);
            if menu_row(ui, None, reveal_in_os_label(), "", pal) {
                outcome.reveal_in_os = Some(row.path.clone());
                ui.close();
            }
            if menu_row(ui, None, "Open in Terminal", "", pal) {
                outcome.open_in_terminal = Some(row.path.clone());
                ui.close();
            }
            menu_separator(ui, pal);
            if menu_row(ui, None, "Expand All", "", pal) {
                action = RowAction::ExpandSubtree(row.path.clone());
                ui.close();
            }
            if menu_row(ui, None, "Collapse All", "", pal) {
                action = RowAction::CollapseSubtree(row.path.clone());
                ui.close();
            }
            if menu_row(ui, None, "Reload from Disk", "", pal) {
                action = RowAction::ReloadTree;
                ui.close();
            }
            if row.depth > 0 {
                menu_separator(ui, pal);
                if menu_row(ui, None, "Rename...", "Shift+F6", pal) {
                    let n = file_name_lossy(&row.path);
                    action = RowAction::OpenModal(FileOpModal::Rename {
                        target: row.path.clone(),
                        new_name: n,
                    });
                    ui.close();
                }
                if menu_row(ui, None, "Copy...", "F5", pal) {
                    let n = file_name_lossy(&row.path);
                    action = RowAction::OpenModal(FileOpModal::Copy {
                        target: row.path.clone(),
                        dest_name: format!("copy_{n}"),
                    });
                    ui.close();
                }
                if menu_row(ui, None, "Move...", "F6", pal) {
                    let dest_path = row.path.to_string_lossy().into_owned();
                    action = RowAction::OpenModal(FileOpModal::Move {
                        target: row.path.clone(),
                        dest_path,
                    });
                    ui.close();
                }
                if menu_row(ui, None, "Delete...", del_sc, pal) {
                    action = RowAction::OpenModal(FileOpModal::ConfirmDelete {
                        target: row.path.clone(),
                    });
                    ui.close();
                }
            }
            if ctx
                .git_workdir
                .is_some_and(|w| crag_core::is_path_inside_git_workdir(&row.path, w))
            {
                menu_separator(ui, pal);
                let hist_sc = ctx.keymap.shortcut_label(ActionId::GitShowHistory);
                menu_submenu(ui, "Git", pal, |ui| {
                    if menu_row(ui, None, "Show History", &hist_sc, pal) {
                        outcome.show_git_history = Some((row.path.clone(), true));
                        ui.close();
                    }
                });
            }
        });
        action
    }

    fn paint_file_row(
        ui: &mut Ui,
        row: &TreeRow,
        is_sel: bool,
        nav_scroll_needed: bool,
        sel_view: FileSelectionView<'_>,
        ctx: &ProjectTreeContext<'_>,
        outcome: &mut ProjectTreeOutcome,
    ) -> RowAction {
        let selected = sel_view.selected;
        let multi_open_files = sel_view.open_files;
        let pal = ctx.pal;
        let focused = ctx.focused;
        let vcs = ctx
            .vcs_statuses
            .get(&row.path)
            .copied()
            .unwrap_or(FileVcsStatus::Clean);
        let indent = row.depth as f32 * (18.0 * pal.m.scale);

        let (rect, resp) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(140.0), pal.m.row_h),
            egui::Sense::click(),
        );
        if is_sel && nav_scroll_needed {
            resp.scroll_to_me(None);
        }
        paint_list_row_bg(
            ui.painter(),
            rect,
            egui::vec2(8.0, 1.0),
            is_sel,
            focused,
            resp.hovered(),
            pal,
        );

        // Crisp file or image icon aligned with directory icon column
        let icon_x = rect.min.x + 16.0 + indent + (16.0 * pal.m.scale).round();
        paint_file_or_image_icon(
            ui.painter(),
            egui::pos2(icon_x, rect.center().y),
            (pal.m.icon_sz - 1.0).max(13.0),
            Some(&row.path),
            row.lang
                .unwrap_or_else(|| crag_syntax::LanguageId::detect(Some(&row.path), "")),
            pal,
        );

        let text_x = icon_x + pal.m.icon_sz * 0.5 + 8.0;
        let text_col = pal.row_fg(is_sel, focused, pal.vcs_color(vcs));
        let text_max_x = rect.max.x - 14.0;
        let clip_r = Rect::from_min_max(
            Pos2::new(text_x, rect.min.y),
            Pos2::new(text_max_x.max(text_x + 12.0), rect.max.y),
        )
        .intersect(ui.clip_rect());
        let file_font = if is_sel && focused {
            font_ui_medium(pal.m.font_sm)
        } else {
            FontId::proportional(pal.m.font_sm)
        };
        ui.painter().with_clip_rect(clip_r).text(
            Pos2::new(text_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            &row.label,
            file_font,
            text_col,
        );

        let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());
        let mut action = RowAction::None;
        if !modal_open {
            let multi_select =
                ui.input(|i| i.modifiers.command || i.modifiers.ctrl || i.modifiers.mac_cmd);
            if multi_select && resp.clicked() {
                action = RowAction::FileMultiSelect(row.path.clone());
            } else if resp.clicked() && !resp.double_clicked() {
                action = RowAction::FileOpen(row.path.clone());
            } else if resp.secondary_clicked() {
                action = RowAction::RightClickSelect(row.path.clone());
            }
        }

        let right_clicked_unselected = !modal_open && resp.secondary_clicked() && !is_sel;
        let menu_selected: &[PathBuf] = if right_clicked_unselected {
            std::slice::from_ref(&row.path)
        } else {
            selected
        };

        resp.context_menu(|ui| {
            if modal_open {
                ui.close();
                return;
            }
            let compare_sc = ctx.keymap.shortcut_label(ActionId::CompareFiles);
            let compare_ed_sc = ctx.keymap.shortcut_label(ActionId::CompareFileWithEditor);
            let del_sc = delete_shortcut_label(cfg!(target_os = "macos"));

            if menu_selected.len() > 1 {
                if !multi_open_files.is_empty()
                    && menu_row(ui, None, "Open Selected Files", "", pal)
                {
                    outcome.open_files = multi_open_files.to_vec();
                    ui.close();
                }
                if menu_selected.len() == 2
                    && menu_row(ui, None, "Compare Selected Files", &compare_sc, pal)
                {
                    outcome.compare_files =
                        Some((menu_selected[0].clone(), menu_selected[1].clone()));
                    ui.close();
                }
                menu_separator(ui, pal);
                if menu_row(ui, None, "Copy Paths", "", pal) {
                    outcome.copy_paths = Some((menu_selected.to_vec(), CopyPathKind::Absolute));
                    ui.close();
                }
                if menu_row(ui, None, "Copy Relative Paths", "", pal) {
                    outcome.copy_paths = Some((menu_selected.to_vec(), CopyPathKind::Relative));
                    ui.close();
                }
                menu_separator(ui, pal);
                let del_label = format!("Delete {} Items...", menu_selected.len());
                if menu_row(ui, None, &del_label, del_sc, pal) {
                    action = RowAction::OpenModal(FileOpModal::ConfirmDeleteMultiple {
                        targets: menu_selected.to_vec(),
                    });
                    ui.close();
                }
                return;
            }

            if menu_row(ui, None, "Open", "", pal) {
                outcome.open_file = Some(row.path.clone());
                ui.close();
            }
            if menu_row(ui, None, "Open to the Side", "", pal) {
                outcome.open_file_to_side = Some(row.path.clone());
                ui.close();
            }
            if !row.is_dir {
                menu_separator(ui, pal);
                if menu_row(ui, None, "Compare File with Editor", &compare_ed_sc, pal) {
                    outcome.compare_with_editor = Some(row.path.clone());
                    ui.close();
                }
                if menu_row(ui, None, "Compare With...", "", pal) {
                    outcome.compare_with_picker = Some(row.path.clone());
                    ui.close();
                }
                if menu_row(ui, None, "Compare with Clipboard", "", pal) {
                    outcome.compare_with_clipboard = Some(row.path.clone());
                    ui.close();
                }
            }
            menu_separator(ui, pal);
            if menu_row(ui, None, "Copy Path", "", pal) {
                outcome.copy_paths = Some((vec![row.path.clone()], CopyPathKind::Absolute));
                ui.close();
            }
            if menu_row(ui, None, "Copy Relative Path", "", pal) {
                outcome.copy_paths = Some((vec![row.path.clone()], CopyPathKind::Relative));
                ui.close();
            }
            if menu_row(ui, None, "Copy File Name", "", pal) {
                outcome.copy_paths = Some((vec![row.path.clone()], CopyPathKind::FileName));
                ui.close();
            }
            menu_separator(ui, pal);
            if menu_row(ui, None, reveal_in_os_label(), "", pal) {
                outcome.reveal_in_os = Some(row.path.clone());
                ui.close();
            }
            if menu_row(ui, None, "Open in Terminal", "", pal) {
                outcome.open_in_terminal = Some(row.path.clone());
                ui.close();
            }
            menu_separator(ui, pal);
            if menu_row(ui, None, "Rename...", "Shift+F6", pal) {
                let n = file_name_lossy(&row.path);
                action = RowAction::OpenModal(FileOpModal::Rename {
                    target: row.path.clone(),
                    new_name: n,
                });
                ui.close();
            }
            if menu_row(ui, None, "Copy...", "F5", pal) {
                let n = file_name_lossy(&row.path);
                action = RowAction::OpenModal(FileOpModal::Copy {
                    target: row.path.clone(),
                    dest_name: format!("copy_{n}"),
                });
                ui.close();
            }
            if menu_row(ui, None, "Move...", "F6", pal) {
                let dest_path = row.path.to_string_lossy().into_owned();
                action = RowAction::OpenModal(FileOpModal::Move {
                    target: row.path.clone(),
                    dest_path,
                });
                ui.close();
            }
            menu_separator(ui, pal);
            if menu_row(ui, None, "Delete...", del_sc, pal) {
                action = RowAction::OpenModal(FileOpModal::ConfirmDelete {
                    target: row.path.clone(),
                });
                ui.close();
            }
            if ctx
                .git_workdir
                .is_some_and(|w| crag_core::is_path_inside_git_workdir(&row.path, w))
            {
                menu_separator(ui, pal);
                let hist_sc = ctx.keymap.shortcut_label(ActionId::GitShowHistory);
                let show_diff = !matches!(vcs, FileVcsStatus::Clean | FileVcsStatus::Untracked);
                let show_stage = vcs != FileVcsStatus::Clean;
                let show_unstage = matches!(
                    vcs,
                    FileVcsStatus::Modified
                        | FileVcsStatus::Added
                        | FileVcsStatus::Deleted
                        | FileVcsStatus::Renamed
                        | FileVcsStatus::Conflicted
                );
                let show_revert = !matches!(vcs, FileVcsStatus::Clean | FileVcsStatus::Untracked);
                let has_wt_actions = show_diff || show_stage || show_unstage || show_revert;
                menu_submenu(ui, "Git", pal, |ui| {
                    if show_diff && menu_row(ui, None, "Show Diff", "", pal) {
                        outcome.git_show_diff = Some(row.path.clone());
                        ui.close();
                    }
                    if show_stage && menu_row(ui, None, "Stage File", "", pal) {
                        outcome.git_stage_file = Some(row.path.clone());
                        ui.close();
                    }
                    if show_unstage && menu_row(ui, None, "Unstage File", "", pal) {
                        outcome.git_unstage_file = Some(row.path.clone());
                        ui.close();
                    }
                    if show_revert && menu_row(ui, None, "Revert File...", "", pal) {
                        outcome.git_revert_file = Some(row.path.clone());
                        ui.close();
                    }
                    if has_wt_actions {
                        menu_separator(ui, pal);
                    }
                    if menu_row(ui, None, "Show History", &hist_sc, pal) {
                        outcome.show_git_history = Some((row.path.clone(), false));
                        ui.close();
                    }
                });
            }
        });
        action
    }

    fn active_target_dir(&mut self, project_root: Option<&Path>) -> Option<PathBuf> {
        self.model.active_target_dir(&self.selected, project_root)
    }
}
