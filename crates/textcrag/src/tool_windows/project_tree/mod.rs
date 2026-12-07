//! `Project` Panel (`Alt+1`) with Quick Filter (type-to-filter), VCS filename coloring,
//! *Reveal Active File in Tree*, *Compact Nested Folders*, `Ctrl+D` Compare 2 Selected Files,
//! and File CRUD (`Alt+Ins`, `Shift+F6`, `F5`, `F6`, `Del`).

mod modals;
mod model;
#[cfg(test)]
mod tests;

pub(crate) use modals::FileOpModal;

use self::model::{file_name_lossy, TreeModel, TreeNavKey, TreeRow};
use crate::theme::{font_ui_medium, ThemePalette};
use crate::widgets::icons::{paint_file_icon, paint_icon, UiIcon};
use crate::widgets::menu_and_bars::{menu_row, menu_separator};
use crate::widgets::quick_filter::QuickFilterState;
use crag_vcs::FileVcsStatus;
use egui::{CornerRadius, FontId, Key, Pos2, Rect, Ui};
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
    nav_scroll_needed: bool,
    model: TreeModel,
}

/// Actions emitted by a single frame of [`ProjectTreeState::show`].
#[derive(Debug, Default)]
pub(crate) struct ProjectTreeOutcome {
    pub(crate) open_file: Option<PathBuf>,
    pub(crate) compare_files: Option<(PathBuf, PathBuf)>,
    pub(crate) compare_with_editor: Option<PathBuf>,
    pub(crate) compare_with_picker: Option<PathBuf>,
    pub(crate) created_file: Option<PathBuf>,
    pub(crate) renamed_file: Option<(PathBuf, PathBuf)>,
    pub(crate) deleted_file: Option<(PathBuf, String)>,
    pub(crate) focus_editor: bool,
    pub(crate) refresh_git: bool,
}

/// Read-only inputs required to render one frame of the `Project` panel.
pub(crate) struct ProjectTreeContext<'a> {
    pub(crate) focused: bool,
    pub(crate) project_root: Option<&'a Path>,
    pub(crate) vcs_statuses: &'a HashMap<PathBuf, FileVcsStatus>,
    pub(crate) compact_dirs: bool,
    pub(crate) single_click_open: bool,
    pub(crate) pal: &'a ThemePalette,
}

/// Deferred row interaction produced while borrowing `&TreeRow` immutably from `TreeModel`.
enum RowAction {
    None,
    DirClick {
        path: PathBuf,
        ctrl: bool,
        was_open: bool,
    },
    FileOpen(PathBuf),
    FileSelect {
        path: PathBuf,
        ctrl: bool,
    },
    OpenModal(FileOpModal),
}

impl ProjectTreeState {
    /// Clears cached directory listings so the next frame refreshes from disk.
    pub(crate) fn invalidate_dir_cache(&mut self) {
        self.model.invalidate();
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

        let tree_rect = ui.available_rect_before_wrap();

        egui::ScrollArea::both()
            .id_salt("project_tree_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(6.0);
                self.render_project_scope(ui, ctx, canon_root.as_deref(), &mut outcome);
                ui.add_space(8.0);
            });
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

    fn handle_keyboard_shortcuts(
        &mut self,
        ui: &mut Ui,
        ctx: &ProjectTreeContext<'_>,
        canon_root: Option<&Path>,
        outcome: &mut ProjectTreeOutcome,
    ) {
        if !ctx.focused || self.file_op_modal.is_some() || ui.ctx().wants_keyboard_input() {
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

    fn render_project_scope(
        &mut self,
        ui: &mut Ui,
        ctx: &ProjectTreeContext<'_>,
        canon_root: Option<&Path>,
        outcome: &mut ProjectTreeOutcome,
    ) {
        let Some(root) = canon_root else {
            self.model.clear_visible_rows();
            Self::paint_empty_state(ui, "No folder open.\nUse File → Open Folder...", ctx.pal);
            return;
        };

        self.expanded.insert(root.to_path_buf());
        self.model.build_visible_rows(
            root,
            &self.expanded,
            ctx.compact_dirs,
            self.sort_by_type,
            &self.quick_filter,
        );

        let canon_selected = self.model.canonicalize_set(&self.selected);
        let row_count = self.model.visible_rows().len();
        let mut pending_actions: Vec<RowAction> = Vec::new();

        for idx in 0..row_count {
            let row = &self.model.visible_rows()[idx];
            let is_sel = canon_selected.contains(&row.path);
            let action = if row.is_dir {
                Self::paint_dir_row(ui, row, is_sel, self.nav_scroll_needed, ctx)
            } else {
                Self::paint_file_row(
                    ui,
                    row,
                    is_sel,
                    self.nav_scroll_needed,
                    &self.selected,
                    ctx,
                    outcome,
                )
            };
            if !matches!(action, RowAction::None) {
                pending_actions.push(action);
            }
        }

        for action in pending_actions {
            match action {
                RowAction::None => {}
                RowAction::DirClick {
                    path,
                    ctrl,
                    was_open,
                } => {
                    if ctrl {
                        if !self.selected.contains(&path) {
                            self.selected.push(path.clone());
                        }
                    } else {
                        self.selected = vec![path.clone()];
                    }
                    if was_open && !self.quick_filter.is_active() {
                        self.model.remove_expanded_dir(&path, &mut self.expanded);
                    } else {
                        self.expanded.insert(path);
                    }
                }
                RowAction::FileOpen(path) => {
                    self.selected = vec![path.clone()];
                    outcome.open_file = Some(path);
                }
                RowAction::FileSelect { path, ctrl } => {
                    if ctrl {
                        if !self.selected.contains(&path) {
                            self.selected.push(path);
                        }
                    } else {
                        self.selected = vec![path];
                    }
                }
                RowAction::OpenModal(modal) => {
                    self.open_file_op(modal);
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
        let pill = if pal.is_high_contrast {
            rect
        } else {
            rect.shrink2(egui::vec2(8.0, 1.0))
        };
        let pill_rad = if pal.is_high_contrast {
            CornerRadius::ZERO
        } else {
            CornerRadius::same(pal.control_radius)
        };
        if is_sel {
            let bg = if focused {
                pal.tree_sel_focused
            } else {
                pal.tree_sel_unfocused
            };
            ui.painter().rect_filled(pill, pill_rad, bg);
        } else if resp.hovered() {
            ui.painter().rect_filled(pill, pill_rad, pal.stripe_hover);
        }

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
        );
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

        let mut action = RowAction::None;
        if resp.clicked() {
            action = RowAction::DirClick {
                path: row.path.clone(),
                ctrl: ui.input(|i| i.modifiers.ctrl),
                was_open: row.is_open,
            };
        }
        resp.context_menu(|ui| {
            if menu_row(ui, None, "New File...", "Alt+Insert", pal) {
                action = RowAction::OpenModal(FileOpModal::NewFile {
                    parent_dir: row.path.clone(),
                    name: String::new(),
                });
                ui.close_menu();
            }
            if menu_row(ui, None, "New Directory...", "", pal) {
                action = RowAction::OpenModal(FileOpModal::NewDir {
                    parent_dir: row.path.clone(),
                    name: String::new(),
                });
                ui.close_menu();
            }
            if row.depth > 0 {
                menu_separator(ui, pal);
                if menu_row(ui, None, "Rename...", "Shift+F6", pal) {
                    let n = file_name_lossy(&row.path);
                    action = RowAction::OpenModal(FileOpModal::Rename {
                        target: row.path.clone(),
                        new_name: n,
                    });
                    ui.close_menu();
                }
                if menu_row(ui, None, "Delete...", "Del", pal) {
                    action = RowAction::OpenModal(FileOpModal::ConfirmDelete {
                        target: row.path.clone(),
                    });
                    ui.close_menu();
                }
            }
        });
        action
    }

    fn paint_file_row(
        ui: &mut Ui,
        row: &TreeRow,
        is_sel: bool,
        nav_scroll_needed: bool,
        selected: &[PathBuf],
        ctx: &ProjectTreeContext<'_>,
        outcome: &mut ProjectTreeOutcome,
    ) -> RowAction {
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
        let pill = if pal.is_high_contrast {
            rect
        } else {
            rect.shrink2(egui::vec2(8.0, 1.0))
        };
        let pill_rad = if pal.is_high_contrast {
            CornerRadius::ZERO
        } else {
            CornerRadius::same(pal.control_radius)
        };
        if is_sel {
            let bg = if focused {
                pal.tree_sel_focused
            } else {
                pal.tree_sel_unfocused
            };
            ui.painter().rect_filled(pill, pill_rad, bg);
        } else if resp.hovered() {
            ui.painter().rect_filled(pill, pill_rad, pal.stripe_hover);
        }

        // Crisp folded-corner file icon aligned with directory icon column
        let icon_x = rect.min.x + 16.0 + indent + (16.0 * pal.m.scale).round();
        paint_file_icon(
            ui.painter(),
            egui::pos2(icon_x, rect.center().y),
            (pal.m.icon_sz - 1.0).max(13.0),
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
        );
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

        let mut action = RowAction::None;
        let ctrl = ui.input(|i| i.modifiers.ctrl);
        if resp.double_clicked() || (ctx.single_click_open && resp.clicked() && !ctrl) {
            action = RowAction::FileOpen(row.path.clone());
        } else if resp.clicked() {
            action = RowAction::FileSelect {
                path: row.path.clone(),
                ctrl,
            };
        }

        resp.context_menu(|ui| {
            if menu_row(ui, None, "Open", "", pal) {
                outcome.open_file = Some(row.path.clone());
                ui.close_menu();
            }
            if selected.len() == 2 && menu_row(ui, None, "Compare Selected Files", "Ctrl+D", pal) {
                outcome.compare_files = Some((selected[0].clone(), selected[1].clone()));
                ui.close_menu();
            }
            if selected.len() <= 1 && row.path.is_file() {
                if menu_row(ui, None, "Compare File with Editor", "", pal) {
                    outcome.compare_with_editor = Some(row.path.clone());
                    ui.close_menu();
                }
                if menu_row(ui, None, "Compare With...", "", pal) {
                    outcome.compare_with_picker = Some(row.path.clone());
                    ui.close_menu();
                }
            }
            menu_separator(ui, pal);
            if menu_row(ui, None, "Rename...", "Shift+F6", pal) {
                let n = file_name_lossy(&row.path);
                action = RowAction::OpenModal(FileOpModal::Rename {
                    target: row.path.clone(),
                    new_name: n,
                });
                ui.close_menu();
            }
            if menu_row(ui, None, "Copy...", "F5", pal) {
                let n = file_name_lossy(&row.path);
                action = RowAction::OpenModal(FileOpModal::Copy {
                    target: row.path.clone(),
                    dest_name: format!("copy_{n}"),
                });
                ui.close_menu();
            }
            if menu_row(ui, None, "Move...", "F6", pal) {
                let dest_path = row.path.to_string_lossy().into_owned();
                action = RowAction::OpenModal(FileOpModal::Move {
                    target: row.path.clone(),
                    dest_path,
                });
                ui.close_menu();
            }
            menu_separator(ui, pal);
            if menu_row(ui, None, "Delete...", "Del", pal) {
                action = RowAction::OpenModal(FileOpModal::ConfirmDelete {
                    target: row.path.clone(),
                });
                ui.close_menu();
            }
        });
        action
    }

    fn active_target_dir(&mut self, project_root: Option<&Path>) -> Option<PathBuf> {
        self.model.active_target_dir(&self.selected, project_root)
    }
}
