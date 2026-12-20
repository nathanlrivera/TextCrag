//! Modal dialogs for file and directory CRUD operations in the `Project` panel,
//! built on the shared [`ModalDialog`] chrome.

use super::model::{
    copy_dir_recursive, delete_single_path, file_name_lossy, normalize_tree_path, remap_tree_path,
    validate_non_existing_target,
};
use super::{ProjectTreeOutcome, ProjectTreeState};
use crate::popups::code_popups::{paint_modal_footer, ModalDialog};
use crate::theme::{dialog_button, ThemePalette};
use crag_core::canonicalize_loose;
use egui::{FontId, Key};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Active modal dialog for creating, renaming, copying, moving, or deleting entries.
#[derive(Debug, Clone)]
pub(crate) enum FileOpModal {
    NewFile { parent_dir: PathBuf, name: String },
    NewDir { parent_dir: PathBuf, name: String },
    Rename { target: PathBuf, new_name: String },
    Copy { target: PathBuf, dest_name: String },
    Move { target: PathBuf, dest_path: String },
    ConfirmDelete { target: PathBuf },
    ConfirmDeleteMultiple { targets: Vec<PathBuf> },
}

impl FileOpModal {
    fn title(&self) -> &'static str {
        match self {
            Self::NewFile { .. } => "New File",
            Self::NewDir { .. } => "New Directory",
            Self::Rename { .. } => "Rename",
            Self::Copy { .. } => "Copy File",
            Self::Move { .. } => "Move File",
            Self::ConfirmDelete { .. } => "Delete File",
            Self::ConfirmDeleteMultiple { .. } => "Delete Items",
        }
    }
}

/// Presentation & keyboard inputs for [`render_name_prompt`].
struct NamePromptSpec<'a> {
    subtitle: &'a str,
    confirm_label: &'a str,
    enter: bool,
    focus_input: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModalDecision {
    Confirm,
    Cancel,
}

struct NamePromptOutcome {
    decision: Option<ModalDecision>,
    refocus_input: bool,
    edit_id: Option<egui::Id>,
}

/// Renders a single-line prompt field with optional inline error, Cancel, and primary action buttons.
/// Returns a [`NamePromptOutcome`] without performing any filesystem side effects inside the modal
/// closure so header `×` dismissal or `Escape` can safely veto confirmation.
fn render_name_prompt(
    ui: &mut egui::Ui,
    spec: &NamePromptSpec<'_>,
    value: &mut String,
    error_msg: &mut Option<String>,
    pal: &ThemePalette,
) -> NamePromptOutcome {
    ui.label(
        egui::RichText::new(spec.subtitle)
            .size(pal.m.font_sm)
            .color(pal.text_muted),
    );
    ui.add_space(6.0);
    let edit_resp = ui.add(
        egui::TextEdit::singleline(value)
            .font(FontId::proportional(pal.m.font_md))
            .desired_width(ui.available_width()),
    );
    if spec.focus_input {
        edit_resp.request_focus();
    }
    if edit_resp.changed() {
        *error_msg = None;
    }
    if let Some(ref err) = error_msg {
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(err)
                .size(pal.m.font_sm)
                .color(pal.error_color),
        );
    }

    let submit_via_enter =
        spec.enter && (spec.focus_input || edit_resp.has_focus() || edit_resp.lost_focus());
    let edit_id = Some(edit_resp.id);
    paint_modal_footer(ui, |ui| {
        let cancel_clicked = dialog_button(ui, "Cancel", false, pal).clicked();
        let confirm_clicked = dialog_button(ui, spec.confirm_label, true, pal).clicked();
        if cancel_clicked {
            NamePromptOutcome {
                decision: Some(ModalDecision::Cancel),
                refocus_input: false,
                edit_id,
            }
        } else if confirm_clicked || submit_via_enter {
            if value.trim().is_empty() {
                NamePromptOutcome {
                    decision: None,
                    refocus_input: submit_via_enter,
                    edit_id,
                }
            } else {
                NamePromptOutcome {
                    decision: Some(ModalDecision::Confirm),
                    refocus_input: submit_via_enter,
                    edit_id,
                }
            }
        } else {
            NamePromptOutcome {
                decision: None,
                refocus_input: false,
                edit_id,
            }
        }
    })
}

fn path_matches_or_inside(candidate: &Path, target: &Path, canon_target: &Path) -> bool {
    if candidate == target || candidate.starts_with(target) {
        return true;
    }
    let canon_candidate = canonicalize_loose(candidate);
    canon_candidate == canon_target || canon_candidate.starts_with(canon_target)
}

impl ProjectTreeState {
    fn remap_after_rename_or_move(
        &mut self,
        old_path: &Path,
        new_path: &Path,
        project_root: Option<&Path>,
    ) {
        let dest_norm = normalize_tree_path(new_path, project_root);
        let old_c = canonicalize_loose(old_path);

        let mut next_expanded = HashSet::with_capacity(self.expanded.len() + 4);
        for exp in self.expanded.drain() {
            let mapped = remap_tree_path(&exp, old_path, &old_c, &dest_norm).unwrap_or(exp);
            next_expanded.insert(mapped);
        }
        let mut cur = dest_norm.parent();
        while let Some(dir) = cur {
            next_expanded.insert(dir.to_path_buf());
            if project_root.is_some_and(|root| dir == root) {
                break;
            }
            cur = dir.parent();
        }
        self.expanded = next_expanded;

        let mut next_selected = Vec::with_capacity(self.selected.len().max(1));
        let mut remapped_any = false;
        for sel in self.selected.drain(..) {
            if let Some(mapped) = remap_tree_path(&sel, old_path, &old_c, &dest_norm) {
                remapped_any = true;
                if !next_selected.contains(&mapped) {
                    next_selected.push(mapped);
                }
            } else if !next_selected.contains(&sel) {
                next_selected.push(sel);
            }
        }
        if !remapped_any {
            next_selected.clear();
            next_selected.push(dest_norm);
        }
        self.selected = next_selected;
        self.nav_scroll_needed = true;
    }

    fn prune_deleted_target(&mut self, target: &Path, canon_target: &Path) {
        self.selected
            .retain(|p| !path_matches_or_inside(p, target, canon_target));
        self.expanded
            .retain(|p| !path_matches_or_inside(p, target, canon_target));
    }

    /// Renders an active [`FileOpModal`] even when the Project panel itself is hidden, preventing
    /// an orphaned modal from deadlocking `any_modal_open()`.
    pub(crate) fn render_file_op_modal_standalone(
        &mut self,
        ctx: &egui::Context,
        project_root: Option<&Path>,
        pal: &ThemePalette,
    ) -> ProjectTreeOutcome {
        let mut outcome = ProjectTreeOutcome::default();
        self.render_file_op_modal(ctx, project_root, pal, &mut outcome);
        outcome
    }

    /// Renders the active [`FileOpModal`], if any, and applies confirmed filesystem mutations
    /// without silently overwriting existing targets.
    pub(super) fn render_file_op_modal(
        &mut self,
        ctx: &egui::Context,
        project_root: Option<&Path>,
        pal: &ThemePalette,
        outcome: &mut ProjectTreeOutcome,
    ) {
        let Some(mut modal) = self.file_op_modal.take() else {
            self.file_op_modal_focused_title = None;
            return;
        };
        let mut keep = true;
        let mut error_msg = self.file_op_error.take();
        let title = modal.title();
        let focus_input = self.file_op_modal_focused_title != Some(title);
        self.file_op_modal_focused_title = Some(title);

        let modal_out =
            ModalDialog::new(("project_tree_file_op", title), title, 360.0).show(ctx, pal, |ui| {
                let enter = ui.input(|i| i.key_pressed(Key::Enter) && !i.key_pressed(Key::Escape));

                match &mut modal {
                    FileOpModal::NewFile { parent_dir, name } => {
                        let subtitle = format!("Directory: {}", parent_dir.display());
                        render_name_prompt(
                            ui,
                            &NamePromptSpec {
                                subtitle: &subtitle,
                                confirm_label: "Create",
                                enter,
                                focus_input,
                            },
                            name,
                            &mut error_msg,
                            pal,
                        )
                    }
                    FileOpModal::NewDir { parent_dir, name } => {
                        let subtitle = format!("Parent: {}", parent_dir.display());
                        render_name_prompt(
                            ui,
                            &NamePromptSpec {
                                subtitle: &subtitle,
                                confirm_label: "Create",
                                enter,
                                focus_input,
                            },
                            name,
                            &mut error_msg,
                            pal,
                        )
                    }
                    FileOpModal::Rename { target, new_name } => {
                        let subtitle = format!("Rename: {}", target.display());
                        render_name_prompt(
                            ui,
                            &NamePromptSpec {
                                subtitle: &subtitle,
                                confirm_label: "Rename",
                                enter,
                                focus_input,
                            },
                            new_name,
                            &mut error_msg,
                            pal,
                        )
                    }
                    FileOpModal::Copy { target, dest_name } => {
                        let subtitle = format!("Copy: {}", target.display());
                        render_name_prompt(
                            ui,
                            &NamePromptSpec {
                                subtitle: &subtitle,
                                confirm_label: "OK",
                                enter,
                                focus_input,
                            },
                            dest_name,
                            &mut error_msg,
                            pal,
                        )
                    }
                    FileOpModal::Move { target, dest_path } => {
                        let subtitle = format!("Move from: {}", target.display());
                        render_name_prompt(
                            ui,
                            &NamePromptSpec {
                                subtitle: &subtitle,
                                confirm_label: "OK",
                                enter,
                                focus_input,
                            },
                            dest_path,
                            &mut error_msg,
                            pal,
                        )
                    }
                    FileOpModal::ConfirmDelete { target } => {
                        ui.label(
                            egui::RichText::new(format!("Delete `{}`?", target.display()))
                                .size(pal.m.font_md),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(
                                "(This action permanently deletes the item from disk)",
                            )
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                        );
                        if let Some(ref err) = error_msg {
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(err)
                                    .size(pal.m.font_sm)
                                    .color(pal.error_color),
                            );
                        }
                        let decision = paint_modal_footer(ui, |ui| {
                            let cancel_clicked = dialog_button(ui, "Cancel", false, pal).clicked();
                            let delete_clicked = dialog_button(ui, "Delete", true, pal).clicked();
                            if cancel_clicked {
                                Some(ModalDecision::Cancel)
                            } else if delete_clicked
                                || (enter && !ui.ctx().egui_wants_keyboard_input())
                            {
                                Some(ModalDecision::Confirm)
                            } else {
                                None
                            }
                        });
                        NamePromptOutcome {
                            decision,
                            refocus_input: false,
                            edit_id: None,
                        }
                    }
                    FileOpModal::ConfirmDeleteMultiple { targets } => {
                        ui.label(
                            egui::RichText::new(format!("Delete {} items?", targets.len()))
                                .size(pal.m.font_md),
                        );
                        ui.add_space(4.0);
                        for t in targets.iter().take(5) {
                            let name = file_name_lossy(t);
                            ui.label(
                                egui::RichText::new(format!("  • {name}"))
                                    .size(pal.m.font_sm)
                                    .color(pal.text_primary),
                            );
                        }
                        if targets.len() > 5 {
                            ui.label(
                                egui::RichText::new(format!("  … +{} more", targets.len() - 5))
                                    .size(pal.m.font_sm)
                                    .color(pal.text_muted),
                            );
                        }
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(
                                "(This action permanently deletes the items from disk)",
                            )
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                        );
                        if let Some(ref err) = error_msg {
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(err)
                                    .size(pal.m.font_sm)
                                    .color(pal.error_color),
                            );
                        }
                        let decision = paint_modal_footer(ui, |ui| {
                            let cancel_clicked = dialog_button(ui, "Cancel", false, pal).clicked();
                            let delete_clicked = dialog_button(ui, "Delete", true, pal).clicked();
                            if cancel_clicked {
                                Some(ModalDecision::Cancel)
                            } else if delete_clicked
                                || (enter && !ui.ctx().egui_wants_keyboard_input())
                            {
                                Some(ModalDecision::Confirm)
                            } else {
                                None
                            }
                        });
                        NamePromptOutcome {
                            decision,
                            refocus_input: false,
                            edit_id: None,
                        }
                    }
                }
            });

        let mut refocus_edit_id: Option<egui::Id> = None;
        if modal_out.dismissed {
            keep = false;
        } else if let Some(prompt_out) = modal_out.inner {
            match prompt_out.decision {
                Some(ModalDecision::Cancel) => keep = false,
                Some(ModalDecision::Confirm) => {
                    match &mut modal {
                        FileOpModal::NewFile { parent_dir, name } => {
                            let target = parent_dir.join(name.trim());
                            if let Err(err) = validate_non_existing_target(&target) {
                                error_msg = Some(err);
                            } else {
                                let mkdir_res = target.parent().map_or(Ok(()), fs::create_dir_all);
                                match mkdir_res.and_then(|()| fs::write(&target, "")) {
                                    Ok(()) => {
                                        outcome.created_file = Some(target.clone());
                                        outcome.open_file = Some(target);
                                        outcome.refresh_git = true;
                                        self.invalidate_dir_cache();
                                        keep = false;
                                    }
                                    Err(err) => {
                                        error_msg = Some(format!("Create failed: {err}"));
                                    }
                                }
                            }
                        }
                        FileOpModal::NewDir { parent_dir, name } => {
                            let target = parent_dir.join(name.trim());
                            if let Err(err) = validate_non_existing_target(&target) {
                                error_msg = Some(err);
                            } else {
                                match fs::create_dir_all(&target) {
                                    Ok(()) => {
                                        self.expanded.insert(canonicalize_loose(&target));
                                        self.invalidate_dir_cache();
                                        keep = false;
                                    }
                                    Err(err) => {
                                        error_msg = Some(format!("Create dir failed: {err}"));
                                    }
                                }
                            }
                        }
                        FileOpModal::Rename { target, new_name } => {
                            if let Some(parent) = target.parent() {
                                let dest = parent.join(new_name.trim());
                                if dest == *target {
                                    keep = false;
                                } else if let Err(err) = validate_non_existing_target(&dest) {
                                    error_msg = Some(err);
                                } else {
                                    match fs::rename(target.as_path(), &dest) {
                                        Ok(()) => {
                                            self.remap_after_rename_or_move(
                                                target.as_path(),
                                                &dest,
                                                project_root,
                                            );
                                            outcome.renamed_file = Some((target.clone(), dest));
                                            outcome.refresh_git = true;
                                            self.invalidate_dir_cache();
                                            keep = false;
                                        }
                                        Err(err) => {
                                            error_msg = Some(format!("Rename failed: {err}"));
                                        }
                                    }
                                }
                            } else {
                                keep = false;
                            }
                        }
                        FileOpModal::Copy { target, dest_name } => {
                            if let Some(parent) = target.parent() {
                                let dest = parent.join(dest_name.trim());
                                if let Err(err) = validate_non_existing_target(&dest) {
                                    error_msg = Some(err);
                                } else {
                                    let is_dir = fs::symlink_metadata(target.as_path())
                                        .is_ok_and(|m| m.file_type().is_dir());
                                    if is_dir {
                                        match copy_dir_recursive(target.as_path(), &dest) {
                                            Ok(()) => {
                                                outcome.copied_dir = Some(dest);
                                                outcome.refresh_git = true;
                                                self.invalidate_dir_cache();
                                                keep = false;
                                            }
                                            Err(err) => {
                                                error_msg = Some(err);
                                            }
                                        }
                                    } else {
                                        match fs::copy(target.as_path(), &dest) {
                                            Ok(_) => {
                                                outcome.created_file = Some(dest.clone());
                                                outcome.open_file = Some(dest);
                                                outcome.refresh_git = true;
                                                self.invalidate_dir_cache();
                                                keep = false;
                                            }
                                            Err(err) => {
                                                error_msg = Some(format!("Copy failed: {err}"));
                                            }
                                        }
                                    }
                                }
                            } else {
                                keep = false;
                            }
                        }
                        FileOpModal::Move { target, dest_path } => {
                            let dest = PathBuf::from(dest_path.trim());
                            if dest == *target {
                                keep = false;
                            } else if let Err(err) = validate_non_existing_target(&dest) {
                                error_msg = Some(err);
                            } else {
                                let mkdir_res = dest
                                    .parent()
                                    .filter(|p| !p.as_os_str().is_empty())
                                    .map_or(Ok(()), fs::create_dir_all);
                                match mkdir_res.and_then(|()| fs::rename(target.as_path(), &dest)) {
                                    Ok(()) => {
                                        self.remap_after_rename_or_move(
                                            target.as_path(),
                                            &dest,
                                            project_root,
                                        );
                                        outcome.renamed_file = Some((target.clone(), dest));
                                        outcome.refresh_git = true;
                                        self.invalidate_dir_cache();
                                        keep = false;
                                    }
                                    Err(err) => {
                                        error_msg = Some(format!("Move failed: {err}"));
                                    }
                                }
                            }
                        }
                        FileOpModal::ConfirmDelete { target } => {
                            let canon_target = canonicalize_loose(target.as_path());
                            match delete_single_path(target.as_path()) {
                                Ok(()) => {
                                    self.prune_deleted_target(target.as_path(), &canon_target);
                                    // Do not read file contents into memory prior to deletion
                                    // (avoids stalls/OOM on large or binary files).
                                    outcome.deleted_file = Some((target.clone(), String::new()));
                                    outcome.refresh_git = true;
                                    self.invalidate_dir_cache();
                                    keep = false;
                                }
                                Err(err) => {
                                    error_msg = Some(format!("Delete failed: {err}"));
                                }
                            }
                        }
                        FileOpModal::ConfirmDeleteMultiple { targets } => {
                            let mut deleted = Vec::new();
                            let mut remaining = Vec::new();
                            let mut first_err = None;
                            for target in targets.drain(..) {
                                let canon_target = canonicalize_loose(target.as_path());
                                match delete_single_path(target.as_path()) {
                                    Ok(()) => {
                                        self.prune_deleted_target(target.as_path(), &canon_target);
                                        deleted.push(target);
                                    }
                                    Err(err) => {
                                        if first_err.is_none() {
                                            first_err = Some(format!(
                                                "Delete failed for {}: {err}",
                                                file_name_lossy(&target)
                                            ));
                                        }
                                        remaining.push(target);
                                    }
                                }
                            }
                            *targets = remaining;
                            if !deleted.is_empty() {
                                outcome.deleted_files.extend(deleted);
                                outcome.refresh_git = true;
                                self.invalidate_dir_cache();
                            }
                            if let Some(err) = first_err {
                                error_msg = Some(err);
                            } else {
                                keep = false;
                            }
                        }
                    }
                    if keep && prompt_out.refocus_input {
                        refocus_edit_id = prompt_out.edit_id;
                    }
                }
                None => {
                    if prompt_out.refocus_input {
                        refocus_edit_id = prompt_out.edit_id;
                    }
                }
            }
        }

        if keep {
            if let Some(id) = refocus_edit_id {
                ctx.memory_mut(|m| m.request_focus(id));
            }
            self.file_op_modal = Some(modal);
            self.file_op_error = error_msg;
        } else {
            self.file_op_error = None;
            self.file_op_modal_focused_title = None;
            crate::theme::clear_egui_focus(ctx);
            ctx.request_repaint();
        }
    }
}
