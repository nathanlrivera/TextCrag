//! `Commit` Panel (`Alt+2` / `Ctrl+K`) featuring:
//! - Tracked Changes & Untracked file list with file-level commit checkboxes
//! - Amend commit toggle + Commit Message History
//! - 1-click Diff (`Ctrl+D`) & 3-Way Merge Conflict Resolver launch

mod model;
#[cfg(test)]
mod tests;

pub(crate) use model::{CommitStagingModel, TriState};

use crate::theme::{compact_button, font_ui_medium, paint_list_row_bg, ThemePalette};
use crate::widgets::icons::{icon_button, paint_file_or_image_icon, paint_icon, UiIcon};
use crate::widgets::menu_and_bars::{menu_row, menu_separator};
use crag_core::{ActionId, KeymapRegistry};
use crag_syntax::LanguageId;
use crag_vcs::{ChangedFileEntry, FileVcsStatus, PartialCommitFile};
use egui::{Color32, CornerRadius, FontId, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy)]
enum CommitDisplayRow {
    TrackedHeader { count: usize },
    EmptyTrackedMessage,
    File(usize),
    UntrackedHeader { count: usize },
}

/// Persistent UI state for the `Commit` panel.
#[derive(Debug, Default)]
pub(crate) struct CommitPaneState {
    pub(crate) model: CommitStagingModel,
    nav_scroll_needed: bool,
    display_rows: Vec<CommitDisplayRow>,
}

impl Deref for CommitPaneState {
    type Target = CommitStagingModel;

    fn deref(&self) -> &Self::Target {
        &self.model
    }
}

impl DerefMut for CommitPaneState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.model
    }
}

/// Actions emitted by a single frame of [`CommitPaneState::show`].
#[derive(Debug, Default)]
pub(crate) struct CommitPaneOutcome {
    pub(crate) refresh_requested: bool,
    pub(crate) open_diff: Option<ChangedFileEntry>,
    pub(crate) resolve_conflict: Option<String>,
    pub(crate) open_file: Option<PathBuf>,
    pub(crate) rollback_file: Option<ChangedFileEntry>,
    pub(crate) commit: Option<(
        Vec<PartialCommitFile>,
        String,
        bool,
        bool, /* also_push */
    )>,
}

/// Read-only inputs required to render one frame of the `Commit` panel.
pub(crate) struct CommitPaneContext<'a> {
    pub(crate) focused: bool,
    pub(crate) modal_open: bool,
    pub(crate) keymap: &'a KeymapRegistry,
    pub(crate) pal: &'a ThemePalette,
}

/// Descriptor for a tri-state checkbox with an inline label and optional badge.
struct CheckboxLabelSpec<'a> {
    state: TriState,
    label: &'a str,
    badge: Option<&'a str>,
    enabled: bool,
    tooltip: &'a str,
}

/// Deferred row interaction produced while borrowing `&ChangedFileEntry` immutably.
enum RowInteraction {
    None,
    ToggleCheck(bool),
    Select,
}

impl CommitPaneState {
    /// Renders the `Commit` panel and returns any triggered actions.
    pub(crate) fn show(&mut self, ui: &mut Ui, ctx: &CommitPaneContext<'_>) -> CommitPaneOutcome {
        let pal = ctx.pal;
        let mut outcome = CommitPaneOutcome::default();
        self.model.normalize_amend_state();

        if ctx.focused
            && !ctx.modal_open
            && !crate::theme::background_blocked_by_modal(ui)
            && !ui.ctx().wants_keyboard_input()
            && !crate::theme::any_overlay_menu_or_popup_open(ui.ctx())
            && !self.model.files.is_empty()
        {
            ui.input(|i| {
                if i.key_pressed(Key::ArrowDown) {
                    if self.model.select_next() {
                        self.nav_scroll_needed = true;
                    }
                } else if i.key_pressed(Key::ArrowUp) {
                    if self.model.select_prev() {
                        self.nav_scroll_needed = true;
                    }
                } else if i.key_pressed(Key::Space) {
                    self.model.toggle_selected_checked();
                } else if i.events.iter().any(|ev| {
                    matches!(
                        ev,
                        egui::Event::Key {
                            key: Key::Enter,
                            pressed: true,
                            modifiers,
                            ..
                        } if !modifiers.ctrl
                            && !modifiers.mac_cmd
                            && !modifiers.command
                            && !modifiers.alt
                    ) || matches!(
                        ev,
                        egui::Event::Key {
                            key: Key::D,
                            pressed: true,
                            modifiers,
                            ..
                        } if (modifiers.command || modifiers.ctrl || modifiers.mac_cmd)
                            && !modifiers.alt
                    )
                }) {
                    if let Some(idx) = self.model.selected_index() {
                        outcome.open_diff = Some(self.model.files[idx].clone());
                    }
                }
            });
        }

        self.render_toolbar(ui, ctx, &mut outcome);
        self.render_file_groups(ui, ctx, &mut outcome);
        self.nav_scroll_needed = false;
        self.render_commit_footer(ui, ctx.focused, ctx.modal_open, pal, &mut outcome);

        outcome
    }

    fn render_toolbar(
        &mut self,
        ui: &mut Ui,
        ctx: &CommitPaneContext<'_>,
        outcome: &mut CommitPaneOutcome,
    ) {
        let pal = ctx.pal;
        let diff_sc = ctx.keymap.shortcut_label(ActionId::CompareFiles);
        let diff_tip = if diff_sc.is_empty() {
            "Show Diff".to_string()
        } else {
            format!("Show Diff ({diff_sc})")
        };
        let tb_resp = egui::Frame::NONE
            .fill(Color32::TRANSPARENT)
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                let compact = ui.available_width() < (255.0 * pal.m.scale);
                let paint_vsep = |ui: &mut Ui| {
                    let (sr, _) = ui.allocate_exact_size(
                        Vec2::new(1.0, (pal.m.icon_sz + 2.0).round()),
                        Sense::hover(),
                    );
                    ui.painter().line_segment(
                        [
                            Pos2::new(sr.center().x, sr.min.y),
                            Pos2::new(sr.center().x, sr.max.y),
                        ],
                        Stroke::new(1.0_f32, pal.border_dark),
                    );
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let all_state = self.model.all_tri_state();
                    let has_files = !self.model.files.is_empty();
                    let whole_index_op = self.model.whole_index_op_label();
                    let tip = if let Some(op) = whole_index_op {
                        if op == "merge" {
                            "Partial file selection is disabled while merging"
                        } else if op == "cherry-pick" {
                            "Partial file selection is disabled during a cherry-pick"
                        } else {
                            "Partial file selection is disabled during a revert"
                        }
                    } else if !has_files {
                        "No changed or untracked files"
                    } else if all_state == TriState::Checked {
                        "Select All: uncheck all files"
                    } else {
                        "Select All: check all changed and untracked files"
                    };
                    if Self::interactive_checkbox_label(
                        ui,
                        &CheckboxLabelSpec {
                            state: all_state,
                            label: if compact { "" } else { "Select All" },
                            badge: None,
                            enabled: has_files && whole_index_op.is_none(),
                            tooltip: tip,
                        },
                        pal,
                    ) && !ctx.modal_open
                    {
                        self.model.set_all_checked(all_state != TriState::Checked);
                    }
                    paint_vsep(ui);
                    if icon_button(
                        ui,
                        UiIcon::Refresh,
                        pal.text_primary,
                        (!compact).then_some("Refresh"),
                        "Refresh Git status",
                        pal,
                    ) && !ctx.modal_open
                    {
                        outcome.refresh_requested = true;
                    }
                    if let Some(sel_idx) = self.model.selected_index() {
                        paint_vsep(ui);
                        if icon_button(
                            ui,
                            UiIcon::DiffArrows,
                            pal.text_accent,
                            (!compact).then_some("Diff"),
                            &diff_tip,
                            pal,
                        ) && !ctx.modal_open
                        {
                            outcome.open_diff = Some(self.model.files[sel_idx].clone());
                        }
                    }
                });
            });
        let tbr = tb_resp.response.rect;
        ui.painter().line_segment(
            [
                Pos2::new(tbr.min.x, tbr.max.y - 0.5),
                Pos2::new(tbr.max.x, tbr.max.y - 0.5),
            ],
            Stroke::new(1.0_f32, pal.border_dark),
        );
    }

    fn render_file_groups(
        &mut self,
        ui: &mut Ui,
        ctx: &CommitPaneContext<'_>,
        outcome: &mut CommitPaneOutcome,
    ) {
        let pal = ctx.pal;
        if let Some(op) = self.model.whole_index_op_label() {
            let banner = match op {
                "merge" => {
                    "Merge in progress — partial selection disabled; commits full resolved index"
                }
                "cherry-pick" => {
                    "Cherry-pick in progress — partial selection disabled; commits full resolved index"
                }
                _ => {
                    "Revert in progress — partial selection disabled; commits full resolved index"
                }
            };
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(banner)
                            .size(pal.m.font_xs)
                            .color(pal.text_accent),
                    );
                });
        } else if self.model.has_unresolved_conflicts {
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(
                            "Unresolved conflicts — resolve all conflicts before committing",
                        )
                        .size(pal.m.font_xs)
                        .color(pal.warn_color),
                    );
                });
        }

        let avail_h = ui.available_height().max(180.0);
        let bottom_reserve = (204.0 * pal.m.scale).round();
        let list_h = (avail_h - bottom_reserve).max(70.0);
        let cb_left_offset = 12.0;
        let row_h = pal.m.row_h.max(26.0);

        let tracked_count = self.model.group_count(false);
        let untracked_count = self.model.group_count(true);
        let tracked_state = self.model.group_tri_state(false);
        let untracked_state = self.model.group_tri_state(true);
        let allow_partial = !self.model.is_whole_index_commit_mode();

        let mut rows = std::mem::take(&mut self.display_rows);
        rows.clear();
        let mut target_display_row: Option<usize> = None;
        let selected_rel = self.model.selected_rel.as_deref();

        rows.push(CommitDisplayRow::TrackedHeader {
            count: tracked_count,
        });
        if tracked_count == 0 {
            rows.push(CommitDisplayRow::EmptyTrackedMessage);
        } else {
            for (idx, f) in self.model.files.iter().enumerate() {
                if f.status != FileVcsStatus::Untracked {
                    if selected_rel == Some(f.rel_path.as_str()) {
                        target_display_row = Some(rows.len());
                    }
                    rows.push(CommitDisplayRow::File(idx));
                }
            }
        }
        rows.push(CommitDisplayRow::UntrackedHeader {
            count: untracked_count,
        });
        for (idx, f) in self.model.files.iter().enumerate() {
            if f.status == FileVcsStatus::Untracked {
                if selected_rel == Some(f.rel_path.as_str()) {
                    target_display_row = Some(rows.len());
                }
                rows.push(CommitDisplayRow::File(idx));
            }
        }

        let total_rows = rows.len();
        let nav_scroll = self.nav_scroll_needed;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical()
                .id_salt("commit_changes_scroll")
                .max_height(list_h)
                .auto_shrink([false, false])
                .show_rows(ui, row_h, total_rows, |ui, row_range| {
                    if nav_scroll {
                        if let Some(target_row) = target_display_row {
                            let origin_y = ui.cursor().min.y - (row_range.start as f32) * row_h;
                            let target_rect = Rect::from_min_size(
                                Pos2::new(
                                    ui.cursor().min.x,
                                    origin_y + (target_row as f32) * row_h,
                                ),
                                Vec2::new(ui.available_width().max(160.0), row_h),
                            );
                            ui.scroll_to_rect(target_rect, None);
                        }
                    }

                    let end = row_range.end.min(total_rows);
                    for row in rows[row_range.start..end].iter().copied() {
                        match row {
                            CommitDisplayRow::TrackedHeader { count } => {
                                if Self::paint_group_header(
                                    ui,
                                    &format!("Tracked Changes ({count})"),
                                    (count > 0).then_some((
                                        tracked_state,
                                        cb_left_offset,
                                        allow_partial,
                                    )),
                                    pal,
                                ) && !ctx.modal_open
                                {
                                    self.model.set_group_checked(
                                        false,
                                        tracked_state != TriState::Checked,
                                    );
                                }
                            }
                            CommitDisplayRow::EmptyTrackedMessage => {
                                let (msg_r, _) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width().max(140.0), row_h),
                                    Sense::hover(),
                                );
                                ui.painter()
                                    .with_clip_rect(msg_r.intersect(ui.clip_rect()))
                                    .text(
                                        Pos2::new(msg_r.min.x + 12.0, msg_r.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        "No tracked modifications",
                                        FontId::proportional(pal.m.font_md),
                                        pal.text_muted,
                                    );
                            }
                            CommitDisplayRow::UntrackedHeader { count } => {
                                if Self::paint_group_header(
                                    ui,
                                    &format!("Untracked Files ({count})"),
                                    (count > 0).then_some((
                                        untracked_state,
                                        cb_left_offset,
                                        allow_partial,
                                    )),
                                    pal,
                                ) && !ctx.modal_open
                                {
                                    self.model.set_group_checked(
                                        true,
                                        untracked_state != TriState::Checked,
                                    );
                                }
                            }
                            CommitDisplayRow::File(idx) => {
                                self.render_file_item(ui, idx, ctx, outcome);
                            }
                        }
                    }
                });
        });
        rows.clear();
        self.display_rows = rows;
    }

    fn render_commit_footer(
        &mut self,
        ui: &mut Ui,
        focused: bool,
        modal_open: bool,
        pal: &ThemePalette,
        outcome: &mut CommitPaneOutcome,
    ) {
        // Single 1px divider above commit message area
        let sep_w = ui.available_width().max(100.0);
        let (sep_r, _) = ui.allocate_exact_size(Vec2::new(sep_w, 1.0), Sense::hover());
        ui.painter().line_segment(
            [
                Pos2::new(sep_r.min.x, sep_r.min.y + 0.5),
                Pos2::new(sep_r.max.x, sep_r.min.y + 0.5),
            ],
            Stroke::new(1.0_f32, pal.border_dark),
        );

        // Commit options, History dropdown, Commit message & primary action buttons
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(12, 12))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.horizontal(|ui| {
                    let whole_index_op = self.model.whole_index_op_label();
                    let can_amend = self.model.head_commit.is_some() && whole_index_op.is_none();
                    let amend_tip = if let Some(op) = whole_index_op {
                        format!("Cannot amend while a {op} is in progress")
                    } else {
                        match &self.model.head_commit {
                            Some((oid, msg)) => {
                                let summary = msg.lines().next().unwrap_or("");
                                format!("Amend last commit ({oid}): {summary}")
                            }
                            None => "No previous commit to amend".to_string(),
                        }
                    };
                    let amend_state = if self.model.amend {
                        TriState::Checked
                    } else {
                        TriState::Unchecked
                    };
                    if Self::interactive_checkbox_label(
                        ui,
                        &CheckboxLabelSpec {
                            state: amend_state,
                            label: "Amend Last Commit",
                            // HEAD oid is shown in the tooltip; the longer label leaves no room for a badge.
                            badge: None,
                            enabled: can_amend,
                            tooltip: &amend_tip,
                        },
                        pal,
                    ) && !modal_open
                    {
                        self.model.set_amend(!self.model.amend);
                    }

                    if !self.model.message_history.is_empty() || self.model.head_commit.is_some() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.menu_button("History", |ui| {
                                if modal_open {
                                    ui.close_menu();
                                    return;
                                }
                                if let Some((oid, head_msg)) = &self.model.head_commit {
                                    let first = head_msg.lines().next().unwrap_or(head_msg);
                                    let lbl = format!("HEAD ({oid}): {first}");
                                    if menu_row(ui, None, &lbl, "", pal) {
                                        self.model.message = head_msg.clone();
                                        ui.close_menu();
                                    }
                                    if !self.model.message_history.is_empty() {
                                        menu_separator(ui, pal);
                                    }
                                }
                                for msg in self.model.message_history.iter().take(12) {
                                    let first = msg.lines().next().unwrap_or(msg);
                                    if menu_row(ui, None, first, "", pal) {
                                        self.model.message = msg.clone();
                                        ui.close_menu();
                                    }
                                }
                            });
                            crate::theme::track_dropdown_menu_bar(ui);
                        });
                    }
                });

                let commit_sc = if cfg!(target_os = "macos") {
                    "Cmd+Enter"
                } else {
                    "Ctrl+Enter"
                };
                let hint = if self.model.amend {
                    format!("Amend commit message... ({commit_sc} to commit)")
                } else {
                    format!("Commit Message... ({commit_sc} to commit)")
                };
                let msg_id = ui.id().with("commit_msg_edit");
                if modal_open {
                    ui.ctx().memory_mut(|m| {
                        if m.has_focus(msg_id) {
                            m.surrender_focus(msg_id);
                        }
                    });
                }
                let msg_has_focus = !modal_open && ui.ctx().memory(|m| m.has_focus(msg_id));
                let is_ctrl_enter = |ev: &egui::Event| -> bool {
                    matches!(
                        ev,
                        egui::Event::Key {
                            key,
                            physical_key,
                            pressed: true,
                            modifiers,
                            ..
                        } if (*key == Key::Enter || *physical_key == Some(Key::Enter))
                            && (modifiers.ctrl || modifiers.mac_cmd || modifiers.command)
                            && !modifiers.alt
                    )
                };
                let overlay_open = crate::theme::any_overlay_menu_or_popup_open(ui.ctx());
                let mut ctrl_enter_commit = false;
                if !modal_open
                    && !overlay_open
                    && self.model.can_commit()
                    && (msg_has_focus || (focused && !ui.ctx().wants_keyboard_input()))
                {
                    ctrl_enter_commit = ui.ctx().input_mut(|i| {
                        let mut found = false;
                        i.events.retain(|ev| {
                            if is_ctrl_enter(ev) {
                                found = true;
                                false
                            } else {
                                true
                            }
                        });
                        found
                    });
                }
                let te_resp = ui.add(
                    egui::TextEdit::multiline(&mut self.model.message)
                        .id(msg_id)
                        .interactive(!modal_open)
                        .font(FontId::proportional(pal.m.font_md))
                        .margin(egui::Margin::symmetric(10, 8))
                        .desired_width(ui.available_width())
                        .desired_rows(3)
                        .hint_text(hint),
                );
                if !modal_open
                    && !overlay_open
                    && !ctrl_enter_commit
                    && self.model.can_commit()
                    && (msg_has_focus
                        || te_resp.has_focus()
                        || (focused && !ui.ctx().wants_keyboard_input()))
                {
                    let post_hit = ui.ctx().input_mut(|i| {
                        let mut found = false;
                        i.events.retain(|ev| {
                            if is_ctrl_enter(ev) {
                                found = true;
                                false
                            } else {
                                true
                            }
                        });
                        found
                    });
                    if post_hit {
                        if self.model.message.ends_with('\n') {
                            self.model.message.pop();
                        }
                        ctrl_enter_commit = true;
                    }
                }
                if ctrl_enter_commit && self.model.can_commit() {
                    let sels = self.model.build_commit_selections();
                    let msg = self.model.message.clone();
                    self.model.push_history(&msg);
                    outcome.commit = Some((sels, msg, self.model.amend, false));
                    ui.ctx().request_repaint();
                }

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let can_commit = self.model.can_commit();
                    let primary_lbl = "Commit";
                    let push_lbl = "Commit & Push...";
                    let commit_tip = if self.model.amend {
                        format!("Amend the last commit with the selected changes ({commit_sc})")
                    } else {
                        format!("Commit selected changes ({commit_sc})")
                    };
                    ui.add_enabled_ui(can_commit, |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if compact_button(ui, primary_lbl, true, pal)
                            .on_hover_text(commit_tip)
                            .clicked()
                            && !modal_open
                        {
                            let sels = self.model.build_commit_selections();
                            let msg = self.model.message.clone();
                            self.model.push_history(&msg);
                            outcome.commit = Some((sels, msg, self.model.amend, false));
                        }
                        if compact_button(ui, push_lbl, false, pal).clicked() && !modal_open {
                            let sels = self.model.build_commit_selections();
                            let msg = self.model.message.clone();
                            self.model.push_history(&msg);
                            outcome.commit = Some((sels, msg, self.model.amend, true));
                        }
                    });
                });
            });
    }

    fn interactive_checkbox_label(
        ui: &mut Ui,
        spec: &CheckboxLabelSpec<'_>,
        pal: &ThemePalette,
    ) -> bool {
        let cb_sz = (14.0 * pal.m.scale).round();
        let h = (pal.m.row_h - 2.0).max(22.0);
        let pad_x = 4.0;
        let lbl_col = if spec.enabled {
            pal.text_primary
        } else {
            pal.text_muted
        };
        let lbl_g = ui.painter().layout_no_wrap(
            spec.label.to_string(),
            FontId::proportional(pal.m.font_sm),
            lbl_col,
        );
        let badge_g = spec.badge.map(|b| {
            ui.painter().layout_no_wrap(
                b.to_string(),
                FontId::proportional(pal.m.font_xs),
                pal.text_muted,
            )
        });
        let badge_w = badge_g.as_ref().map_or(0.0, |g| g.size().x + 6.0);
        let label_gap = if spec.label.is_empty() { 0.0 } else { 6.0 };
        let total_w = (pad_x + cb_sz + label_gap + lbl_g.size().x + badge_w + pad_x).round();
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(total_w, h),
            if spec.enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let resp = if spec.tooltip.is_empty() {
            resp
        } else {
            resp.on_hover_text(spec.tooltip)
        };
        if spec.enabled && resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(3), pal.stripe_hover);
        }
        let cb_rect = Rect::from_center_size(
            Pos2::new(rect.min.x + pad_x + cb_sz * 0.5, rect.center().y),
            Vec2::splat(cb_sz),
        );
        Self::paint_tri_checkbox(ui.painter(), cb_rect, spec.state, false, spec.enabled, pal);
        let lbl_x = cb_rect.max.x + 6.0;
        let lbl_w = lbl_g.size().x;
        ui.painter().galley(
            Pos2::new(lbl_x, rect.center().y - lbl_g.size().y * 0.5),
            lbl_g,
            Color32::TRANSPARENT,
        );
        if let Some(bg) = badge_g {
            ui.painter().galley(
                Pos2::new(lbl_x + lbl_w + 6.0, rect.center().y - bg.size().y * 0.5),
                bg,
                Color32::TRANSPARENT,
            );
        }
        spec.enabled && resp.clicked()
    }

    fn paint_group_header(
        ui: &mut Ui,
        title: &str,
        checkbox: Option<(TriState, f32, bool)>,
        pal: &ThemePalette,
    ) -> bool {
        let row_h = pal.m.row_h.max(26.0);
        let clickable = checkbox.is_some_and(|(_, _, en)| en);
        let (r, resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().max(140.0), row_h),
            if clickable {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if let Some((state, cb_left, enabled)) = checkbox {
            if enabled && resp.hovered() {
                ui.painter().rect_filled(r, 0.0, pal.stripe_hover);
            }
            let cb_sz = (14.0 * pal.m.scale).round();
            let cb_rect = Rect::from_center_size(
                Pos2::new(r.min.x + cb_left + cb_sz * 0.5, r.center().y),
                Vec2::splat(cb_sz),
            );
            Self::paint_tri_checkbox(ui.painter(), cb_rect, state, false, enabled, pal);
            ui.painter().text(
                Pos2::new(cb_rect.max.x + 7.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                title,
                FontId::proportional(pal.m.font_sm),
                pal.text_muted,
            );
            enabled && resp.clicked()
        } else {
            ui.painter().text(
                Pos2::new(r.min.x + 12.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                title,
                FontId::proportional(pal.m.font_sm),
                pal.text_muted,
            );
            false
        }
    }

    fn paint_tri_checkbox(
        painter: &egui::Painter,
        rect: Rect,
        state: TriState,
        on_focused_sel: bool,
        enabled: bool,
        pal: &ThemePalette,
    ) {
        let alpha = if enabled { 1.0 } else { 0.45 };
        let cb_rad = if pal.is_high_contrast { 2.0 } else { 4.0 };
        match state {
            TriState::Checked | TriState::Indeterminate => {
                painter.rect_filled(rect, cb_rad, pal.button_primary_bg.gamma_multiply(alpha));
                painter.rect_stroke(
                    rect,
                    cb_rad,
                    Stroke::new(1.0_f32, pal.accent_border.gamma_multiply(alpha)),
                    egui::StrokeKind::Inside,
                );
                let fg = ThemePalette::contrast_fg_on(pal.button_primary_bg).gamma_multiply(alpha);
                if state == TriState::Checked {
                    paint_icon(
                        painter,
                        rect.center(),
                        (11.0 * pal.m.scale).round(),
                        UiIcon::CommitCheck,
                        fg,
                    );
                } else {
                    let half = (rect.width() * 0.28).max(3.0);
                    let y = rect.center().y.round();
                    painter.line_segment(
                        [
                            Pos2::new(rect.center().x - half, y),
                            Pos2::new(rect.center().x + half, y),
                        ],
                        Stroke::new((1.8 * pal.m.scale).clamp(1.5, 2.4), fg),
                    );
                }
            }
            TriState::Unchecked => {
                painter.rect_filled(rect, cb_rad, pal.surface_raised.gamma_multiply(alpha));
                let border = if on_focused_sel && pal.is_high_contrast {
                    Color32::from_gray(220)
                } else {
                    pal.border_control.gamma_multiply(alpha)
                };
                painter.rect_stroke(
                    rect,
                    cb_rad,
                    Stroke::new(1.0_f32, border),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }

    fn render_file_item(
        &mut self,
        ui: &mut Ui,
        idx: usize,
        ctx: &CommitPaneContext<'_>,
        outcome: &mut CommitPaneOutcome,
    ) {
        let interaction = {
            let f = &self.model.files[idx];
            let pal = ctx.pal;
            let focused = ctx.focused;
            let file_state = self.model.file_tri_state(f);
            let is_selected = self.model.selected_rel.as_deref() == Some(f.rel_path.as_str());

            let row_w = ui.available_width().max(160.0);
            let row_h = pal.m.row_h.max(26.0);
            let (row_r, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
            let merge_reserve = if f.status == FileVcsStatus::Conflicted {
                (78.0 * pal.m.scale).round()
            } else {
                0.0
            };
            let main_r = Rect::from_min_max(
                row_r.min,
                Pos2::new(
                    (row_r.max.x - merge_reserve).max(row_r.min.x + 24.0),
                    row_r.max.y,
                ),
            );
            let row_resp = ui.interact(
                main_r,
                ui.id().with(("commit_file_row", &f.rel_path)),
                Sense::click(),
            );

            paint_list_row_bg(
                ui.painter(),
                row_r,
                Vec2::new(8.0, 1.0),
                is_selected,
                focused,
                row_resp.hovered(),
                pal,
            );

            // Crisp scaled painted checkbox
            let cb_sz = (14.0 * pal.m.scale).round();
            let cb_left = row_r.min.x + 12.0;
            let cb_rect = Rect::from_center_size(
                Pos2::new(cb_left + cb_sz * 0.5, row_r.center().y),
                Vec2::splat(cb_sz),
            );
            let cb_hit = cb_rect.expand(3.0);
            Self::paint_tri_checkbox(
                ui.painter(),
                cb_rect,
                file_state,
                is_selected && focused,
                !self.model.is_whole_index_commit_mode(),
                pal,
            );

            // Folded-corner file icon
            let ic_sz = (pal.m.icon_sz - 1.0).max(13.0);
            let ic_cx = cb_rect.max.x + 8.0 + ic_sz * 0.5;
            let lang = LanguageId::detect(Some(&f.abs_path), "");
            paint_file_or_image_icon(
                ui.painter(),
                Pos2::new(ic_cx, row_r.center().y),
                ic_sz,
                Some(&f.abs_path),
                lang,
                pal,
            );

            // Right-aligned subtle status pill (`Staged` / `Partial`) reserved first so narrow
            // sidebars clip the directory path cleanly instead of truncating the badge mid-word.
            let mut text_right_edge = main_r.max.x - 14.0;
            if f.is_staged {
                let tag = if f.has_unstaged { "Partial" } else { "Staged" };
                let tag_col = if is_selected && focused && pal.is_high_contrast {
                    Color32::WHITE
                } else {
                    pal.vcs_added
                };
                let tag_g = ui.painter().layout_no_wrap(
                    tag.to_string(),
                    FontId::proportional((pal.m.font_xs - 0.5).max(10.5)),
                    tag_col,
                );
                let pad_x = 5.0;
                let pill_w = tag_g.size().x + pad_x * 2.0;
                let pill_h = (tag_g.size().y + 3.0).min(row_r.height() - 4.0);
                let chip_r = Rect::from_min_size(
                    Pos2::new(
                        (text_right_edge - pill_w).max(ic_cx + ic_sz * 0.5 + 36.0),
                        (row_r.center().y - pill_h * 0.5).round(),
                    ),
                    Vec2::new(pill_w, pill_h),
                );
                ui.painter()
                    .rect_filled(chip_r, CornerRadius::same(4), pal.chip_bg);
                ui.painter().rect_stroke(
                    chip_r,
                    CornerRadius::same(4),
                    Stroke::new(1.0_f32, pal.chip_border),
                    egui::StrokeKind::Inside,
                );
                ui.painter().galley(
                    Pos2::new(
                        chip_r.min.x + pad_x,
                        (chip_r.center().y - tag_g.size().y * 0.5).round(),
                    ),
                    tag_g,
                    Color32::TRANSPARENT,
                );
                text_right_edge = chip_r.min.x - 6.0;
            }

            // Filename + muted parent dir
            let (dir_part, file_name) = match f.rel_path.rfind('/') {
                Some(pos) => (&f.rel_path[..pos], &f.rel_path[pos + 1..]),
                None => ("", f.rel_path.as_str()),
            };
            let text_x = ic_cx + ic_sz * 0.5 + 7.0;
            let clip_r = Rect::from_min_max(
                Pos2::new(text_x, row_r.min.y),
                Pos2::new(text_right_edge.max(text_x + 16.0), row_r.max.y),
            )
            .intersect(ui.clip_rect());
            let clipped = ui.painter().with_clip_rect(clip_r);
            let name_col = pal.row_fg(is_selected, focused, pal.vcs_color(f.status));
            let name_font = if is_selected && focused {
                font_ui_medium(pal.m.font_sm)
            } else {
                FontId::proportional(pal.m.font_sm)
            };
            let name_g = ui
                .painter()
                .layout_no_wrap(file_name.to_string(), name_font, name_col);
            let cur_x = text_x + name_g.size().x + 6.0;
            clipped.galley(
                Pos2::new(text_x, (row_r.center().y - name_g.size().y * 0.5).round()),
                name_g,
                Color32::TRANSPARENT,
            );

            let muted_col = pal.row_muted_fg(is_selected, focused);
            if !dir_part.is_empty() && cur_x < text_right_edge - 8.0 {
                let dir_g = ui.painter().layout_no_wrap(
                    dir_part.to_string(),
                    FontId::proportional(pal.m.font_xs),
                    muted_col,
                );
                clipped.galley(
                    Pos2::new(cur_x, (row_r.center().y - dir_g.size().y * 0.5).round()),
                    dir_g,
                    Color32::TRANSPARENT,
                );
            }

            // Optional right-aligned `Merge...` button for conflicted files
            if f.status == FileVcsStatus::Conflicted {
                let merge_box = Rect::from_min_max(
                    Pos2::new(main_r.max.x + 2.0, row_r.min.y),
                    Pos2::new(row_r.max.x - 4.0, row_r.max.y),
                );
                let mut merge_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(("commit_merge_btn", &f.rel_path))
                        .max_rect(merge_box)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                );
                if compact_button(&mut merge_ui, "Merge...", false, pal).clicked()
                    && !ctx.modal_open
                {
                    outcome.resolve_conflict = Some(f.rel_path.clone());
                }
            }

            let mut row_action = RowInteraction::None;
            if !ctx.modal_open && row_resp.clicked() {
                let ppos = row_resp.interact_pointer_pos();
                if ppos.is_some_and(|p| cb_hit.contains(p))
                    && !self.model.is_whole_index_commit_mode()
                {
                    row_action = RowInteraction::ToggleCheck(file_state != TriState::Checked);
                } else {
                    row_action = RowInteraction::Select;
                }
            }
            if !ctx.modal_open && row_resp.double_clicked() {
                let ppos = row_resp.interact_pointer_pos();
                let on_control = ppos.is_some_and(|p| cb_hit.contains(p));
                if !on_control {
                    if f.status == FileVcsStatus::Conflicted {
                        outcome.resolve_conflict = Some(f.rel_path.clone());
                    } else {
                        outcome.open_diff = Some(f.clone());
                    }
                }
            }

            row_resp.context_menu(|ui| {
                if ctx.modal_open {
                    ui.close_menu();
                    return;
                }
                let diff_sc = ctx.keymap.shortcut_label(ActionId::CompareFiles);
                if menu_row(ui, None, "Show Diff", &diff_sc, pal) {
                    outcome.open_diff = Some(f.clone());
                    ui.close_menu();
                }
                if f.status == FileVcsStatus::Conflicted
                    && menu_row(ui, None, "Resolve Conflicts (3-Way Merge)...", "", pal)
                {
                    outcome.resolve_conflict = Some(f.rel_path.clone());
                    ui.close_menu();
                }
                if menu_row(ui, None, "Open in Editor", "", pal) {
                    outcome.open_file = Some(f.abs_path.clone());
                    ui.close_menu();
                }
                if f.status != FileVcsStatus::Untracked {
                    menu_separator(ui, pal);
                    if menu_row(ui, None, "Revert File", "", pal) {
                        outcome.rollback_file = Some(f.clone());
                        ui.close_menu();
                    }
                }
            });

            row_action
        };

        match interaction {
            RowInteraction::None => {}
            RowInteraction::ToggleCheck(check) => {
                let rel = self.model.files[idx].rel_path.clone();
                self.model.set_rel_checked(&rel, check);
            }
            RowInteraction::Select => {
                self.model.selected_rel = Some(self.model.files[idx].rel_path.clone());
            }
        }
    }
}
