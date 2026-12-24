//! Git Popups & Dialogs:
//! - Git Branches Popup with Quick Filter (*Checkout*, *New Branch*, *Merge*, *Delete*)
//! - Push Dialog with Outgoing Commits Preview and Push Options
//! - Pull Dialog (Merge vs Rebase)
//! - Stash / Unstash Dialog
//! - Git Error Dialog with full multi-line CLI output

mod branches;
mod model;

#[cfg(test)]
use branches::BranchesOutcome;
pub(crate) use branches::BranchesPopup;
#[cfg(test)]
use model::BranchTreeModel;

use crate::popups::code_popups::{dialog_frame, paint_modal_footer, ModalDialog};
use crate::theme::{dialog_button, paint_list_row_bg, paint_modal_scrim, ThemePalette};
use crate::widgets::icons::{paint_icon, UiIcon};
use crag_vcs::{CommitGraphRow, PushDestination, PushOptions, StashEntry};
use egui::{Color32, FontId, Key, Margin, Pos2, Rect, Sense, Stroke, Vec2};

#[derive(Debug, Default)]
pub(crate) struct PushDialog {
    pub(crate) open: bool,
    pub(crate) branch: String,
    pub(crate) head_oid: Option<String>,
    pub(crate) destination: Option<PushDestination>,
    pub(crate) publish_destination: Option<PushDestination>,
    pub(crate) has_upstream: bool,
    pub(crate) set_upstream: bool,
    pub(crate) push_tags: bool,
    pub(crate) force_with_lease: bool,
    pub(crate) outgoing: Vec<CommitGraphRow>,
    pub(crate) loading: bool,
    pub(crate) preview_failed: bool,
    pub(crate) preview_error: Option<String>,
    pub(crate) preview_gen: u64,
}

impl PushDialog {
    /// Opens the Push dialog in a loading state, clearing any prior branch's outgoing preview.
    pub(crate) fn begin_loading(&mut self, branch_hint: String, preview_gen: u64) {
        self.open = true;
        self.branch = branch_hint;
        self.head_oid = None;
        self.destination = None;
        self.publish_destination = None;
        self.has_upstream = false;
        self.set_upstream = false;
        self.force_with_lease = false;
        self.outgoing.clear();
        self.loading = true;
        self.preview_failed = false;
        self.preview_error = None;
        self.preview_gen = preview_gen;
    }

    /// Closes the Push dialog and resets `force_with_lease` so force-push never persists.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.force_with_lease = false;
    }

    /// Resets all cached Push dialog state when closing a project or detaching a repository.
    pub(crate) fn clear_for_project_close(&mut self) {
        self.open = false;
        self.branch.clear();
        self.head_oid = None;
        self.destination = None;
        self.publish_destination = None;
        self.has_upstream = false;
        self.set_upstream = false;
        self.push_tags = false;
        self.force_with_lease = false;
        self.preview_gen = 0;
        self.outgoing.clear();
        self.loading = false;
        self.preview_failed = false;
        self.preview_error = None;
    }

    /// Resolves the destination that would be pushed when `set_upstream` has the given value.
    pub(crate) fn effective_destination_for(&self, set_upstream: bool) -> Option<&PushDestination> {
        self.destination.as_ref().or_else(|| {
            set_upstream
                .then_some(self.publish_destination.as_ref())
                .flatten()
        })
    }

    /// Resolves the active push destination based on the current `set_upstream` checkbox state.
    pub(crate) fn effective_destination(&self) -> Option<&PushDestination> {
        self.effective_destination_for(self.set_upstream)
    }

    /// Returns `true` only when Push confirmation is safe: not loading, no preview error, and
    /// (for all dialogs opened via [`Self::begin_loading`] with `preview_gen > 0`) a verified
    /// non-empty branch name, `HEAD` commit OID, and effective push destination.
    pub(crate) fn can_confirm(&self) -> bool {
        if self.loading || self.preview_failed || self.preview_error.is_some() {
            return false;
        }
        if self.preview_gen > 0 {
            return !self.branch.is_empty()
                && self.head_oid.as_deref().is_some_and(|oid| !oid.is_empty())
                && self.effective_destination().is_some();
        }
        true
    }

    /// Returns `Some(options)` if user confirmed Push.
    pub(crate) fn show(&mut self, ctx: &egui::Context, pal: &ThemePalette) -> Option<PushOptions> {
        if !self.open {
            self.force_with_lease = false;
            return None;
        }
        let mut confirmed: Option<PushOptions> = None;
        let mut close = false;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
        paint_modal_scrim(ctx, "git_push", pal);
        let safe_screen = ctx.content_rect().shrink(12.0);
        let max_w = (safe_screen.width() - 20.0).max(260.0);
        let max_inner_h = (safe_screen.height() - 96.0).max(240.0);
        let btn_h = (pal.m.row_h + 4.0).round();
        // Reserve vertical space for wrapped option checkboxes + spacing + Push/Cancel footer so
        // the commit ScrollArea can never push footer controls past the modal's bottom clip rect.
        let footer_reserve = (btn_h + pal.m.row_h * 2.0 + 42.0).round();
        let desired_scroll_h = (240.0 * pal.m.scale).min(safe_screen.height() * 0.38);
        let def_inner_h =
            (desired_scroll_h + footer_reserve + pal.m.row_h * 2.5 + 32.0).min(max_inner_h);
        egui::Window::new("Push Commits")
            .order(egui::Order::Foreground)
            .frame(dialog_frame(ctx, pal))
            .fade_in(false)
            .collapsible(false)
            .resizable(true)
            .constrain_to(safe_screen)
            .max_width(max_w)
            .max_height(max_inner_h)
            .default_width((540.0 * pal.m.scale).min(max_w))
            .default_height(def_inner_h)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let ic_sz = (pal.m.icon_sz - 1.0).max(13.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(ic_sz + 2.0), Sense::hover());
                    paint_icon(
                        ui.painter(),
                        r.center(),
                        ic_sz,
                        UiIcon::GitBranch,
                        pal.vcs_added,
                    );
                    ui.label(
                        egui::RichText::new(format!("Branch: {}", self.branch))
                            .size(pal.m.font_md)
                            .strong()
                            .color(pal.text_accent),
                    );
                    if let Some(dest) = self.effective_destination() {
                        let target = if dest.remote == "." {
                            format!("→ {}", dest.short_branch())
                        } else {
                            format!("→ {}/{}", dest.remote, dest.short_branch())
                        };
                        ui.label(
                            egui::RichText::new(target)
                                .size(pal.m.font_md)
                                .color(pal.text_muted),
                        );
                    }
                });
                if !self.loading
                    && !self.preview_failed
                    && self.preview_gen > 0
                    && self.effective_destination().is_none()
                {
                    let hint = if self.publish_destination.is_some() {
                        "No upstream tracking branch configured — check 'Set upstream (-u)' to publish to origin/<branch>."
                    } else {
                        "No upstream tracking branch or 'origin' remote configured."
                    };
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(hint)
                            .size(pal.m.font_sm)
                            .color(pal.warn_color),
                    );
                }
                ui.add_space(8.0);
                let max_h = (ui.available_height() - footer_reserve).clamp(64.0, desired_scroll_h);
                egui::Frame::NONE
                    .fill(pal.editor_bg)
                    .stroke(Stroke::new(1.0_f32, pal.border_dark))
                    .show(ui, |ui| {
                        if self.loading || self.preview_error.is_some() || self.outgoing.is_empty()
                        {
                            let (empty_msg, msg_color): (&str, Color32) = if self.loading {
                                ("Loading outgoing commits...", pal.text_muted)
                            } else if let Some(ref err) = self.preview_error {
                                (err.as_str(), pal.warn_color)
                            } else {
                                (
                                    "No outgoing commits ahead of upstream (or no upstream tracking branch set).",
                                    pal.text_muted,
                                )
                            };
                            egui::ScrollArea::vertical()
                                .id_salt("push_commits")
                                .auto_shrink([false, false])
                                .max_height(max_h)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    egui::Frame::NONE
                                        .inner_margin(Margin::same(10))
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(empty_msg)
                                                    .size(pal.m.font_sm)
                                                    .color(msg_color),
                                            );
                                        });
                                });
                        } else {
                            let row_h = (pal.m.row_h + 2.0).round();
                            let oid_col_w = (72.0 * pal.m.scale).round();
                            ui.scope(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                egui::ScrollArea::vertical()
                                    .id_salt("push_commits")
                                    .auto_shrink([false, false])
                                    .max_height(max_h)
                                    .show_rows(ui, row_h, self.outgoing.len(), |ui, row_range| {
                                        let end = row_range.end.min(self.outgoing.len());
                                        for c in &self.outgoing[row_range.start..end] {
                                            let w = ui.available_width().max(260.0);
                                            let (rect, resp) = ui.allocate_exact_size(
                                                Vec2::new(w, row_h),
                                                Sense::hover(),
                                            );
                                            if resp.hovered() {
                                                ui.painter().rect_filled(
                                                    rect,
                                                    0.0,
                                                    pal.stripe_hover,
                                                );
                                            }
                                            ui.painter().text(
                                                Pos2::new(rect.min.x + 12.0, rect.center().y),
                                                egui::Align2::LEFT_CENTER,
                                                &c.short_oid,
                                                FontId::monospace(pal.m.font_sm),
                                                pal.text_accent,
                                            );
                                            let auth_g = ui.painter().layout_no_wrap(
                                                c.author.clone(),
                                                FontId::proportional(pal.m.font_sm),
                                                pal.text_muted,
                                            );
                                            let auth_w = auth_g.size().x;
                                            let sum_x = rect.min.x + oid_col_w + 12.0;
                                            let sum_max_x =
                                                (rect.max.x - auth_w - 24.0).max(sum_x + 40.0);
                                            let sum_clip = Rect::from_min_max(
                                                Pos2::new(sum_x, rect.min.y),
                                                Pos2::new(sum_max_x, rect.max.y),
                                            )
                                            .intersect(ui.clip_rect());
                                            ui.painter().with_clip_rect(sum_clip).text(
                                                Pos2::new(sum_x, rect.center().y),
                                                egui::Align2::LEFT_CENTER,
                                                &c.summary,
                                                FontId::proportional(pal.m.font_md),
                                                pal.text_primary,
                                            );
                                            ui.painter().galley(
                                                Pos2::new(
                                                    rect.max.x - 14.0 - auth_w,
                                                    rect.center().y - auth_g.size().y * 0.5,
                                                ),
                                                auth_g,
                                                Color32::TRANSPARENT,
                                            );
                                        }
                                    });
                            });
                        }
                    });
                ui.add_space(8.0);
                ui.add_enabled_ui(!self.loading, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        ui.checkbox(&mut self.set_upstream, "Set upstream (-u)")
                            .on_hover_text(
                                "Set upstream tracking branch (auto-targets origin/<branch> when untracked)",
                            );
                        ui.checkbox(&mut self.push_tags, "Push tags").on_hover_text(
                            "Push all local tags alongside the branch (git push --tags)",
                        );
                        let force_label = if self.force_with_lease {
                            egui::RichText::new("Force (--force-with-lease)")
                                .color(pal.warn_color)
                        } else {
                            egui::RichText::new("Force (--force-with-lease)")
                        };
                        ui.checkbox(&mut self.force_with_lease, force_label)
                            .on_hover_text(
                                "Safely overwrite remote history only if the remote tip has not moved (resets on dialog close)",
                            );
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let can_push = self.can_confirm();
                        ui.add_enabled_ui(can_push, |ui| {
                            let push_clicked = dialog_button(ui, "Push", true, pal).clicked();
                            if can_push && push_clicked {
                                confirmed = Some(PushOptions {
                                    set_upstream: self.set_upstream,
                                    push_tags: self.push_tags,
                                    force_with_lease: self.force_with_lease,
                                });
                                close = true;
                            }
                        });
                        if dialog_button(ui, "Cancel", false, pal).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if close {
            self.close();
            crate::theme::clear_egui_focus(ctx);
            ctx.request_repaint();
        }
        confirmed
    }
}

/// Outcome returned by a single frame of [`GitErrorDialog::show`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct GitErrorOutcome {
    pub(crate) copy_text: Option<String>,
    pub(crate) dismissed: bool,
}

/// Dismissible modal displaying the full multi-line Git CLI error output from a failed operation.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct GitErrorDialog {
    pub(crate) open: bool,
    pub(crate) operation: String,
    pub(crate) details: String,
}

impl GitErrorDialog {
    /// Opens the error dialog with normalized LF line endings while preserving full multi-line output.
    pub(crate) fn show_error(&mut self, operation: impl Into<String>, details: impl Into<String>) {
        let raw = details.into();
        let normalized = crag_core::normalize_to_lf(&raw)
            .trim_end_matches('\n')
            .to_string();
        self.open = true;
        self.operation = operation.into();
        self.details = normalized;
    }

    /// Closes the error dialog and clears stored operation/output text.
    pub(crate) fn clear(&mut self) {
        self.open = false;
        self.operation.clear();
        self.details.clear();
    }

    /// Renders the Git Error modal when open and returns copy/dismiss actions for this frame.
    pub(crate) fn show(&mut self, ctx: &egui::Context, pal: &ThemePalette) -> GitErrorOutcome {
        let mut out = GitErrorOutcome::default();
        if !self.open {
            return out;
        }
        let heading = if self.operation.trim().is_empty() {
            "Git operation failed".to_string()
        } else {
            format!("Git {} failed", self.operation.trim())
        };
        let body_text = if self.details.trim().is_empty() {
            "Git command failed with no output."
        } else {
            self.details.as_str()
        };
        let safe_screen = ctx.content_rect().shrink(12.0);
        let max_h = (260.0 * pal.m.scale).min(safe_screen.height() * 0.45);
        let mut clicked_close = false;
        let mut clicked_copy = false;

        let outcome =
            ModalDialog::new("git_error_dialog", "Git Error", 560.0).show(ctx, pal, |ui| {
                ui.label(
                    egui::RichText::new(&heading)
                        .size(pal.m.font_md)
                        .strong()
                        .color(pal.error_color),
                );
                ui.add_space(8.0);
                egui::Frame::NONE
                    .fill(pal.editor_bg)
                    .stroke(Stroke::new(1.0_f32, pal.border_dark))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        egui::ScrollArea::vertical()
                            .id_salt("git_error_details_scroll")
                            .max_height(max_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(body_text)
                                            .font(FontId::monospace(pal.m.font_sm))
                                            .color(pal.text_primary),
                                    )
                                    .wrap()
                                    .selectable(true),
                                );
                            });
                    });
                paint_modal_footer(ui, |ui| {
                    if dialog_button(ui, "Close", true, pal).clicked() {
                        clicked_close = true;
                    }
                    if dialog_button(ui, "Copy Error", false, pal).clicked() {
                        clicked_copy = true;
                    }
                });
            });

        if clicked_copy {
            out.copy_text = Some(body_text.to_string());
        }
        if outcome.dismissed || clicked_close {
            self.clear();
            out.dismissed = true;
            crate::theme::clear_egui_focus(ctx);
            ctx.request_repaint();
        }
        out
    }
}

#[derive(Debug, Default)]
pub(crate) struct UpdateProjectDialog {
    pub(crate) open: bool,
    pub(crate) rebase: bool,
}

impl UpdateProjectDialog {
    /// Returns `Some(rebase)` if confirmed.
    pub(crate) fn show(&mut self, ctx: &egui::Context, pal: &ThemePalette) -> Option<bool> {
        if !self.open {
            return None;
        }
        let mut run = None;
        let mut close = false;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
        paint_modal_scrim(ctx, "git_update", pal);
        let safe_screen = ctx.content_rect().shrink(12.0);
        let max_w = (safe_screen.width() - 20.0).max(260.0);
        egui::Window::new("Pull")
            .order(egui::Order::Foreground)
            .frame(dialog_frame(ctx, pal))
            .fade_in(false)
            .collapsible(false)
            .resizable(false)
            .constrain_to(safe_screen)
            .max_width(max_w)
            .default_width((460.0 * pal.m.scale).min(max_w))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(pal.editor_bg)
                    .stroke(Stroke::new(1.0_f32, pal.border_dark))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.radio_value(
                            &mut self.rebase,
                            false,
                            "Merge incoming changes into current branch (git pull --no-rebase)",
                        );
                        ui.add_space(8.0);
                        ui.radio_value(
                            &mut self.rebase,
                            true,
                            "Rebase current branch on top of incoming changes (git pull --rebase)",
                        );
                    });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if dialog_button(ui, "OK", true, pal).clicked() {
                            run = Some(self.rebase);
                            close = true;
                        }
                        if dialog_button(ui, "Cancel", false, pal).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if close {
            self.open = false;
            crate::theme::clear_egui_focus(ctx);
            ctx.request_repaint();
        }
        run
    }
}

#[derive(Debug, Default)]
pub(crate) struct StashDialog {
    pub(crate) open: bool,
    pub(crate) unstash_mode: bool,
    pub(crate) message: String,
    pub(crate) entries: Vec<StashEntry>,
    pub(crate) selected: usize,
    was_open: bool,
}

#[derive(Debug, Default)]
pub(crate) struct StashOutcome {
    pub(crate) save_stash: Option<String>,
    pub(crate) pop_stash: Option<usize>,
    pub(crate) drop_stash: Option<usize>,
}

impl StashDialog {
    pub(crate) fn show(&mut self, ctx: &egui::Context, pal: &ThemePalette) -> StashOutcome {
        let mut out = StashOutcome::default();
        if !self.open {
            self.was_open = false;
            return out;
        }
        let just_opened = !self.was_open;
        self.was_open = true;
        let mut close = false;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            close = true;
        }
        if self.selected >= self.entries.len() {
            self.selected = self.entries.len().saturating_sub(1);
        }
        let title = if self.unstash_mode {
            "Unstash Changes"
        } else {
            "Stash Changes"
        };
        paint_modal_scrim(ctx, "git_stash", pal);
        let safe_screen = ctx.content_rect().shrink(12.0);
        let max_w = (safe_screen.width() - 20.0).max(260.0);
        let max_inner_h = (safe_screen.height() - 96.0).max(200.0);
        let btn_h = (pal.m.row_h + 4.0).round();
        let unstash_footer_reserve = (btn_h + 26.0).round();
        let desired_stash_h = (220.0 * pal.m.scale).min(safe_screen.height() * 0.42);
        let mut win = egui::Window::new(title)
            .order(egui::Order::Foreground)
            .frame(dialog_frame(ctx, pal))
            .fade_in(false)
            .collapsible(false)
            .resizable(true)
            .constrain_to(safe_screen)
            .max_width(max_w)
            .max_height(max_inner_h)
            .default_width((480.0 * pal.m.scale).min(max_w))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0));
        if self.unstash_mode {
            win = win
                .default_height((desired_stash_h + unstash_footer_reserve + 24.0).min(max_inner_h));
        }
        win.show(ctx, |ui| {
            if !self.unstash_mode {
                ui.label("Stash message:");
                ui.add_space(4.0);
                let te = ui.add(
                    egui::TextEdit::singleline(&mut self.message)
                        .desired_width(ui.available_width())
                        .hint_text("WIP..."),
                );
                if just_opened {
                    te.request_focus();
                }
                ui.add_space(10.0);
                let enter = ui.input(|i| i.key_pressed(Key::Enter) && !i.key_pressed(Key::Escape));
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let create_clicked = dialog_button(ui, "Create Stash", true, pal).clicked();
                        let cancel_clicked = dialog_button(ui, "Cancel", false, pal).clicked();
                        if cancel_clicked {
                            close = true;
                        } else if !close
                            && (create_clicked
                                || (enter && (just_opened || te.has_focus() || te.lost_focus())))
                        {
                            let msg = if self.message.trim().is_empty() {
                                "TextCrag WIP".into()
                            } else {
                                self.message.trim().to_string()
                            };
                            out.save_stash = Some(msg);
                            self.message.clear();
                            close = true;
                        }
                    });
                });
            } else {
                let stash_scroll_h =
                    (ui.available_height() - unstash_footer_reserve).clamp(64.0, desired_stash_h);
                egui::Frame::NONE
                    .fill(pal.editor_bg)
                    .stroke(Stroke::new(1.0_f32, pal.border_dark))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("stash_entries")
                            .auto_shrink([false, false])
                            .max_height(stash_scroll_h)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                if self.entries.is_empty() {
                                    egui::Frame::NONE.inner_margin(Margin::same(10)).show(
                                        ui,
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new("No stashes found.")
                                                    .size(pal.m.font_sm)
                                                    .color(pal.text_muted),
                                            );
                                        },
                                    );
                                } else {
                                    let row_h = (pal.m.row_h + 2.0).round();
                                    let id_col_w = (88.0 * pal.m.scale).round();
                                    for (idx, s) in self.entries.iter().enumerate() {
                                        let is_sel = idx == self.selected;
                                        let w = ui.available_width().max(240.0);
                                        let (rect, resp) = ui.allocate_exact_size(
                                            Vec2::new(w, row_h),
                                            Sense::click(),
                                        );
                                        paint_list_row_bg(
                                            ui.painter(),
                                            rect,
                                            Vec2::new(6.0, 0.5),
                                            is_sel,
                                            true,
                                            resp.hovered(),
                                            pal,
                                        );
                                        ui.painter().text(
                                            Pos2::new(rect.min.x + 12.0, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            format!("stash@{{{}}}", s.index),
                                            FontId::monospace(pal.m.font_sm),
                                            pal.row_fg(is_sel, true, pal.text_accent),
                                        );
                                        let msg_x = rect.min.x + id_col_w + 12.0;
                                        let clip = Rect::from_min_max(
                                            Pos2::new(msg_x, rect.min.y),
                                            Pos2::new(rect.max.x - 14.0, rect.max.y),
                                        )
                                        .intersect(ui.clip_rect());
                                        ui.painter().with_clip_rect(clip).text(
                                            Pos2::new(msg_x, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            &s.message,
                                            FontId::proportional(pal.m.font_md),
                                            pal.row_fg(is_sel, true, pal.text_primary),
                                        );
                                        if resp.clicked() {
                                            self.selected = idx;
                                        }
                                    }
                                }
                            });
                    });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if dialog_button(ui, "Close", false, pal).clicked() {
                            close = true;
                        }
                        ui.add_enabled_ui(!self.entries.is_empty(), |ui| {
                            if dialog_button(ui, "Drop", false, pal).clicked() {
                                if let Some(s) = self.entries.get(self.selected) {
                                    out.drop_stash = Some(s.index);
                                }
                            }
                            if dialog_button(ui, "Pop Stash", true, pal).clicked() {
                                if let Some(s) = self.entries.get(self.selected) {
                                    out.pop_stash = Some(s.index);
                                    close = true;
                                }
                            }
                        });
                    });
                });
            }
        });
        if close {
            self.open = false;
            self.was_open = false;
            crate::theme::clear_egui_focus(ctx);
            ctx.request_repaint();
        }
        out
    }
}

#[cfg(test)]
mod tests;
