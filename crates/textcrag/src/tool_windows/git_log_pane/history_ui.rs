//! Closable History sub-tab strip, file/directory history commit list, and
//! target-highlighted Commit Details pane inside the `Git` tool window (`Alt+3`).

use super::model::{
    commit_body, compute_history_toolbar_layout, display_short_oid, FollowCheckboxMode, GitPaneTab,
    HistoryTabState, HISTORY_PAGE_SIZE,
};
use super::{
    render_bounded_branch_combo, render_toolbar_actions, toolbar_control_row_height,
    BranchComboSpec, CommitRowRightMeta, GitLogAction, GitLogPaneContext, GitLogPaneState,
};
use crate::theme::{compact_button, font_ui_medium, paint_list_row_bg, ThemePalette};
use crate::widgets::icons::{paint_file_or_image_icon, paint_icon, UiIcon};
use crate::widgets::menu_and_bars::{menu_row, menu_separator};
use crag_syntax::LanguageId;
use crag_vcs::{FileVcsStatus, HistoryBranchScope, HistoryTargetKind};
use egui::{Color32, CornerRadius, FontId, PointerButton, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::path::Path;

enum HistoryListEvent {
    Select(usize),
    ToggleSecondary(usize),
    ShiftSecondary(usize),
    RightClickSelect(usize),
    LoadMore,
}

impl GitLogPaneState {
    pub(super) fn render_sub_tab_strip(
        &mut self,
        ui: &mut Ui,
        focused: bool,
        modal_open: bool,
        pal: &ThemePalette,
    ) {
        let strip_h = (28.0 * pal.m.scale).round().max(24.0);
        let icon_sz = (pal.m.icon_sz - 2.0).max(12.0);
        let close_sz = icon_sz.clamp(11.0, 14.0);
        let font_regular = FontId::proportional(pal.m.font_sm);
        let font_active = font_ui_medium(pal.m.font_sm);

        let mut next_active: Option<GitPaneTab> = None;
        let mut close_tab_id: Option<u64> = None;

        egui::Frame::NONE.fill(pal.tab_inactive).show(ui, |ui| {
            let strip_r = Rect::from_min_size(
                ui.cursor().min,
                Vec2::new(ui.available_width().max(80.0), strip_h),
            );
            ui.painter().rect_filled(strip_r, 0.0, pal.tab_inactive);
            ui.painter().line_segment(
                [
                    Pos2::new(strip_r.min.x, strip_r.max.y - 0.5),
                    Pos2::new(strip_r.max.x, strip_r.max.y - 0.5),
                ],
                Stroke::new(1.0_f32, pal.border_hairline),
            );

            egui::ScrollArea::horizontal()
                .id_salt("git_pane_subtabs_scroll")
                .animated(false)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;

                        // Main `Log` tab
                        let log_active = self.active_tab == GitPaneTab::Log;
                        let log_col = if log_active {
                            pal.text_bright
                        } else {
                            pal.text_muted
                        };
                        let log_font = if log_active {
                            font_active.clone()
                        } else {
                            font_regular.clone()
                        };
                        let log_g =
                            ui.painter()
                                .layout_no_wrap("Log".to_string(), log_font, log_col);
                        let log_w = (12.0 + icon_sz + 6.0 + log_g.size().x + 14.0).max(70.0);
                        let (log_r, log_resp) =
                            ui.allocate_exact_size(Vec2::new(log_w, strip_h), Sense::click());
                        let log_bg = if log_active {
                            pal.tab_active
                        } else if log_resp.hovered() {
                            pal.tab_hover
                        } else {
                            Color32::TRANSPARENT
                        };
                        if log_bg != Color32::TRANSPARENT {
                            ui.painter().rect_filled(log_r, 0.0, log_bg);
                        }
                        if log_active {
                            paint_subtab_underline(ui, log_r, focused, pal);
                        }
                        let ic_c = Pos2::new(log_r.min.x + 12.0 + icon_sz * 0.5, log_r.center().y);
                        paint_icon(ui.painter(), ic_c, icon_sz, UiIcon::GitBranch, log_col);
                        ui.painter().galley(
                            Pos2::new(
                                ic_c.x + icon_sz * 0.5 + 6.0,
                                (log_r.center().y - log_g.size().y * 0.5).round(),
                            ),
                            log_g,
                            Color32::TRANSPARENT,
                        );
                        if !modal_open && log_resp.clicked() {
                            next_active = Some(GitPaneTab::Log);
                        }

                        // Closable History tabs
                        for tab in &self.history_tabs {
                            let is_active = self.active_tab == GitPaneTab::History(tab.id);
                            let text_col = if is_active {
                                pal.text_bright
                            } else {
                                pal.text_muted
                            };
                            let tab_font = if is_active {
                                font_active.clone()
                            } else {
                                font_regular.clone()
                            };
                            let g =
                                ui.painter()
                                    .layout_no_wrap(tab.title.clone(), tab_font, text_col);
                            let tab_w = (10.0 + icon_sz + 6.0 + g.size().x + 8.0 + close_sz + 8.0)
                                .max(108.0);
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(tab_w, strip_h), Sense::click());
                            let close_r = Rect::from_center_size(
                                Pos2::new(rect.max.x - 8.0 - close_sz * 0.5, rect.center().y),
                                Vec2::splat((close_sz + 4.0).round()),
                            );
                            let close_resp = ui.interact(
                                close_r,
                                ui.scope_id().with(("git_subtab_close", tab.id)),
                                Sense::click(),
                            );

                            let hovered = resp.hovered() || close_resp.hovered();
                            let bg = if is_active {
                                pal.tab_active
                            } else if hovered {
                                pal.tab_hover
                            } else {
                                Color32::TRANSPARENT
                            };
                            if bg != Color32::TRANSPARENT {
                                ui.painter().rect_filled(rect, 0.0, bg);
                            }
                            if is_active {
                                paint_subtab_underline(ui, rect, focused, pal);
                            }

                            let ic_c =
                                Pos2::new(rect.min.x + 10.0 + icon_sz * 0.5, rect.center().y);
                            if tab.target_kind == HistoryTargetKind::Directory {
                                paint_icon(
                                    ui.painter(),
                                    ic_c,
                                    icon_sz,
                                    UiIcon::Folder,
                                    pal.folder_color,
                                );
                            } else {
                                let rel_p = Path::new(&tab.rel_path);
                                let lang = LanguageId::detect(Some(rel_p), "");
                                paint_file_or_image_icon(
                                    ui.painter(),
                                    ic_c,
                                    icon_sz,
                                    Some(rel_p),
                                    lang,
                                    pal,
                                );
                            }
                            ui.painter().galley(
                                Pos2::new(
                                    ic_c.x + icon_sz * 0.5 + 6.0,
                                    (rect.center().y - g.size().y * 0.5).round(),
                                ),
                                g,
                                Color32::TRANSPARENT,
                            );

                            if close_resp.hovered() {
                                ui.painter().rect_filled(
                                    close_r,
                                    CornerRadius::same(3),
                                    pal.stripe_hover,
                                );
                            }
                            let x_col = if close_resp.hovered() {
                                pal.text_bright
                            } else {
                                pal.text_muted
                            };
                            paint_icon(
                                ui.painter(),
                                close_r.center(),
                                (close_sz - 2.0).max(10.0),
                                UiIcon::Close,
                                x_col,
                            );

                            let resp = resp.on_hover_text(tab.display_path());
                            if !modal_open {
                                if close_resp.clicked() || resp.clicked_by(PointerButton::Middle) {
                                    close_tab_id = Some(tab.id);
                                } else if resp.clicked() {
                                    next_active = Some(GitPaneTab::History(tab.id));
                                }
                            }
                        }
                    });
                });
        });

        if let Some(tab) = next_active {
            self.active_tab = tab;
        }
        if let Some(cid) = close_tab_id {
            self.close_history_tab(cid);
        }
    }

    pub(super) fn render_history_tab(
        &mut self,
        ui: &mut Ui,
        tab_id: u64,
        ctx: &GitLogPaneContext<'_>,
        modal_open: bool,
        act: &mut GitLogAction,
    ) {
        let focused = ctx.focused;
        let pal = ctx.pal;
        let branch_list = &self.branch_list;
        let Some(tab) = self.history_tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };

        render_history_toolbar(ui, branch_list, tab, ctx, modal_open, act);

        if tab.entries.is_empty() {
            tab.meta_cache.sync_len(0);
            let (msg, col) = if tab.loading {
                ("Loading Git history...".to_string(), pal.text_muted)
            } else if let Some(ref err) = tab.error {
                (err.clone(), pal.warn_color)
            } else {
                (
                    format!("No Git commits found for '{}'.", tab.display_path()),
                    pal.text_muted,
                )
            };
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(msg).size(pal.m.font_md).color(col));
                });
            return;
        }

        if tab.selected_idx >= tab.entries.len() {
            tab.selected_idx = tab.entries.len().saturating_sub(1);
        }

        if focused
            && !ui.ctx().egui_wants_keyboard_input()
            && !modal_open
            && !crate::theme::any_overlay_menu_or_popup_open(ui.ctx())
        {
            handle_history_keyboard(ui, tab, ctx.keymap, act);
        }

        let total_w = ui.available_width().max(300.0);
        let left_w = (total_w * 0.65).max(200.0);
        let right_w = (total_w - left_w - 1.0).max(120.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let split_h = ui.available_height().max(80.0);

            render_history_commit_list(ui, tab, left_w, focused, modal_open, pal, act);
            tab.nav_scroll_needed = false;

            let (sep_r, _) = ui.allocate_exact_size(Vec2::new(1.0, split_h), Sense::hover());
            ui.painter().line_segment(
                [
                    Pos2::new(sep_r.min.x + 0.5, sep_r.min.y),
                    Pos2::new(sep_r.min.x + 0.5, sep_r.max.y),
                ],
                Stroke::new(1.0_f32, pal.border_dark),
            );

            render_history_commit_details(ui, tab, right_w, modal_open, pal, act);
        });
    }
}

fn paint_subtab_underline(ui: &Ui, rect: Rect, focused: bool, pal: &ThemePalette) {
    let underline_col = if focused {
        pal.tab_underline
    } else {
        pal.border_control
    };
    let (inset_x, bar_h) = if pal.is_high_contrast {
        (0.0, 3.0)
    } else {
        (8.0, 1.5)
    };
    let bar_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + inset_x, rect.max.y - bar_h),
        Pos2::new(
            (rect.max.x - inset_x).max(rect.min.x + inset_x + 4.0),
            rect.max.y,
        ),
    );
    ui.painter()
        .rect_filled(bar_rect, CornerRadius::same(1), underline_col);
}

fn render_history_toolbar(
    ui: &mut Ui,
    branch_list: &[String],
    tab: &mut HistoryTabState,
    ctx: &GitLogPaneContext<'_>,
    modal_open: bool,
    act: &mut GitLogAction,
) {
    let pal = ctx.pal;
    let panel_x = ui.max_rect().x_range();
    let tb_resp = egui::Frame::NONE
        .fill(Color32::TRANSPARENT)
        .inner_margin(egui::Margin::symmetric(12, 7))
        .show(ui, |ui| {
            let total_inner_w = ui.available_width().max(96.0);
            ui.set_min_width(total_inner_w);
            let btn_w = pal.m.row_h.max((pal.m.icon_sz + 12.0).round());
            let row_h = toolbar_control_row_height(ui, btn_w, pal);
            let ic_sz = (pal.m.icon_sz - 2.0).max(12.0);
            let icon_slot_w = ic_sz + 2.0;
            let sm_font = FontId::proportional(pal.m.font_sm);
            let measure_w = |s: &str| {
                ui.painter()
                    .layout_no_wrap(s.to_string(), sm_font.clone(), Color32::TRANSPARENT)
                    .size()
                    .x
            };
            let branch_label_w = measure_w("Branch:");
            let cb_sz = (14.0 * pal.m.scale).round();
            let follow_widths = (tab.target_kind == HistoryTargetKind::File).then(|| {
                (
                    (8.0 + cb_sz + 6.0 + measure_w("Follow Renames")).round(),
                    (8.0 + cb_sz + 6.0 + measure_w("Follow")).round(),
                    (8.0 + cb_sz).round(),
                )
            });
            let layout = compute_history_toolbar_layout(
                total_inner_w,
                icon_slot_w,
                branch_label_w,
                follow_widths,
                btn_w,
                pal.m.scale,
            );
            let (left_rect, branch_row_rect, right_rect) = if layout.stack_actions_row {
                let (act_rect, _) = ui.allocate_exact_size(
                    Vec2::new(total_inner_w, layout.action_btn_w),
                    Sense::hover(),
                );
                ui.add_space(4.0);
                let (r1, _) =
                    ui.allocate_exact_size(Vec2::new(total_inner_w, row_h), Sense::hover());
                let r2 = if layout.stack_branch_row {
                    ui.add_space(4.0);
                    let (br, _) =
                        ui.allocate_exact_size(Vec2::new(total_inner_w, row_h), Sense::hover());
                    Some(br)
                } else {
                    None
                };
                (r1, r2, act_rect)
            } else {
                let (row_rect, _) =
                    ui.allocate_exact_size(Vec2::new(total_inner_w, row_h), Sense::hover());
                let left_max_x = (row_rect.max.x - layout.action_reserve).max(row_rect.min.x);
                let l = Rect::from_min_max(row_rect.min, Pos2::new(left_max_x, row_rect.max.y));
                let right_min_x = (row_rect.max.x - layout.action_w).max(row_rect.min.x);
                let r = Rect::from_min_max(Pos2::new(right_min_x, row_rect.min.y), row_rect.max);
                (l, None, r)
            };

            let mut reload_needed = false;
            let draw_branch_and_follow =
                |ui: &mut Ui, tab: &mut HistoryTabState, reload_needed: &mut bool| {
                    ui.label(
                        egui::RichText::new("Branch:")
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                    );
                    let cur_br = match &tab.branch_scope {
                        HistoryBranchScope::Head => "HEAD".to_string(),
                        HistoryBranchScope::All => "All".to_string(),
                        HistoryBranchScope::Branch(b) => b.clone(),
                    };
                    render_bounded_branch_combo(
                        ui,
                        ("git_history_branch", tab.id),
                        &BranchComboSpec {
                            selected_full: &cur_br,
                            width: layout.branch_w,
                            row_h,
                            modal_open,
                        },
                        pal,
                        |ui| {
                            if menu_row(
                                ui,
                                Some(tab.branch_scope == HistoryBranchScope::Head),
                                "HEAD",
                                "",
                                pal,
                            ) {
                                tab.branch_scope = HistoryBranchScope::Head;
                                *reload_needed = true;
                                ui.close();
                            }
                            if menu_row(
                                ui,
                                Some(tab.branch_scope == HistoryBranchScope::All),
                                "All",
                                "",
                                pal,
                            ) {
                                tab.branch_scope = HistoryBranchScope::All;
                                *reload_needed = true;
                                ui.close();
                            }
                            if !branch_list.is_empty() {
                                menu_separator(ui, pal);
                                let menu_h = pal.m.row_h.round();
                                egui::ScrollArea::vertical()
                                    .id_salt(("git_history_branch_scroll", tab.id))
                                    .max_height((260.0 * pal.m.scale).round())
                                    .show_rows(ui, menu_h, branch_list.len(), |ui, range| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        let end = range.end.min(branch_list.len());
                                        for b in &branch_list[range.start..end] {
                                            let is_cur = matches!(
                                                &tab.branch_scope,
                                                HistoryBranchScope::Branch(cur) if cur == b
                                            );
                                            if menu_row(ui, Some(is_cur), b, "", pal) {
                                                tab.branch_scope =
                                                    HistoryBranchScope::Branch(b.clone());
                                                *reload_needed = true;
                                                ui.close();
                                            }
                                        }
                                    });
                            }
                        },
                    );

                    let follow_label = match layout.follow_mode {
                        FollowCheckboxMode::Hidden => None,
                        FollowCheckboxMode::Full => Some("Follow Renames"),
                        FollowCheckboxMode::Short => Some("Follow"),
                        FollowCheckboxMode::IconOnly => Some(""),
                    };
                    if let Some(lbl) = follow_label {
                        ui.add_space(4.0);
                        let follow_enabled = tab.branch_scope != HistoryBranchScope::All;
                        let follow_checked = follow_enabled && tab.follow_renames_pref;
                        let tip = if follow_enabled {
                            "Follow file renames across commits (--follow)"
                        } else {
                            "Follow Renames requires HEAD or a single branch"
                        };
                        if paint_checkbox_toggle(ui, lbl, follow_checked, follow_enabled, tip, pal)
                            && !modal_open
                            && follow_enabled
                        {
                            tab.follow_renames_pref = !tab.follow_renames_pref;
                            *reload_needed = true;
                        }
                    }
                };

            let mut left_ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("git_history_tb_left", tab.id))
                    .max_rect(left_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            left_ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
            left_ui.set_max_width(left_rect.width());
            {
                let ui = &mut left_ui;
                ui.spacing_mut().item_spacing.x = 6.0;
                let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(icon_slot_w), Sense::hover());
                if tab.target_kind == HistoryTargetKind::Directory {
                    paint_icon(
                        ui.painter(),
                        ic_r.center(),
                        ic_sz,
                        UiIcon::Folder,
                        pal.folder_color,
                    );
                } else {
                    let rel_p = Path::new(&tab.rel_path);
                    let lang = LanguageId::detect(Some(rel_p), "");
                    paint_file_or_image_icon(
                        ui.painter(),
                        ic_r.center(),
                        ic_sz,
                        Some(rel_p),
                        lang,
                        pal,
                    );
                }

                let display_path = tab.display_path().to_string();
                if layout.path_max_w >= 8.0 {
                    ui.allocate_ui_with_layout(
                        Vec2::new(layout.path_max_w, row_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_max_width(layout.path_max_w);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&display_path)
                                        .font(font_ui_medium(pal.m.font_sm))
                                        .color(pal.text_primary),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&display_path);
                        },
                    );
                }

                if branch_row_rect.is_none() {
                    ui.add_space(4.0);
                    draw_branch_and_follow(ui, tab, &mut reload_needed);
                }
            }
            if let Some(br_rect) = branch_row_rect {
                let mut br_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(("git_history_tb_branch", tab.id))
                        .max_rect(br_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                br_ui.set_clip_rect(br_rect.intersect(ui.clip_rect()));
                br_ui.set_max_width(br_rect.width());
                br_ui.spacing_mut().item_spacing.x = 6.0;
                draw_branch_and_follow(&mut br_ui, tab, &mut reload_needed);
            }

            let mut right_ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("git_history_tb_right", tab.id))
                    .max_rect(right_rect)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            right_ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
            if render_toolbar_actions(
                &mut right_ui,
                ctx,
                modal_open,
                "Refresh History",
                layout.action_btn_w,
                act,
            ) {
                tab.bump_gen_and_mark_loading();
                act.load_history_tab = Some(tab.id);
            }

            if reload_needed {
                tab.limit = HISTORY_PAGE_SIZE;
                tab.bump_gen_and_mark_loading();
                act.load_history_tab = Some(tab.id);
            }
        });
    let tbr = tb_resp.response.rect;
    ui.painter().line_segment(
        [
            Pos2::new(panel_x.min, tbr.max.y - 0.5),
            Pos2::new(panel_x.max, tbr.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );
}

fn paint_checkbox_toggle(
    ui: &mut Ui,
    label: &str,
    checked: bool,
    enabled: bool,
    tooltip: &str,
    pal: &ThemePalette,
) -> bool {
    let cb_sz = (14.0 * pal.m.scale).round();
    let h = (pal.m.row_h - 2.0).max(22.0);
    let pad_x = 4.0;
    let alpha = if enabled { 1.0 } else { 0.45 };
    let lbl_col = if enabled {
        pal.text_primary
    } else {
        pal.text_muted
    };
    let lbl_g = (!label.is_empty()).then(|| {
        ui.painter().layout_no_wrap(
            label.to_string(),
            FontId::proportional(pal.m.font_sm),
            lbl_col,
        )
    });
    let (label_gap, lbl_w) = match &lbl_g {
        Some(g) => (6.0, g.size().x),
        None => (0.0, 0.0),
    };
    let total_w = (pad_x + cb_sz + label_gap + lbl_w + pad_x).round();
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(total_w, h),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let resp = if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    };
    if enabled && resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), pal.stripe_hover);
    }
    let cb_rect = Rect::from_center_size(
        Pos2::new(rect.min.x + pad_x + cb_sz * 0.5, rect.center().y),
        Vec2::splat(cb_sz),
    );
    let cb_rad = if pal.is_high_contrast { 2.0 } else { 4.0 };
    if checked {
        ui.painter()
            .rect_filled(cb_rect, cb_rad, pal.button_primary_bg.gamma_multiply(alpha));
        ui.painter().rect_stroke(
            cb_rect,
            cb_rad,
            Stroke::new(1.0_f32, pal.accent_border.gamma_multiply(alpha)),
            egui::StrokeKind::Inside,
        );
        let fg = ThemePalette::contrast_fg_on(pal.button_primary_bg).gamma_multiply(alpha);
        paint_icon(
            ui.painter(),
            cb_rect.center(),
            (11.0 * pal.m.scale).round(),
            UiIcon::CommitCheck,
            fg,
        );
    } else {
        ui.painter()
            .rect_filled(cb_rect, cb_rad, pal.surface_raised.gamma_multiply(alpha));
        ui.painter().rect_stroke(
            cb_rect,
            cb_rad,
            Stroke::new(1.0_f32, pal.border_control.gamma_multiply(alpha)),
            egui::StrokeKind::Inside,
        );
    }
    if let Some(g) = lbl_g {
        ui.painter().galley(
            Pos2::new(
                cb_rect.max.x + label_gap,
                rect.center().y - g.size().y * 0.5,
            ),
            g,
            Color32::TRANSPARENT,
        );
    }
    enabled && resp.clicked()
}

fn handle_history_keyboard(
    ui: &Ui,
    tab: &mut HistoryTabState,
    keymap: &crag_core::KeymapRegistry,
    act: &mut GitLogAction,
) {
    let mut step_dir: Option<bool> = None;
    let mut trigger_enter = false;
    let mut trigger_ctrl_d = false;

    ui.input(|i| {
        if i.key_pressed(egui::Key::ArrowDown) {
            step_dir = Some(true);
        } else if i.key_pressed(egui::Key::ArrowUp) {
            step_dir = Some(false);
        } else if crate::input::input_has_unmodified_enter(i, keymap) {
            trigger_enter = true;
        } else if crate::input::input_matches_compare_files(i, keymap) {
            trigger_ctrl_d = true;
        }
    });

    if let Some(down) = step_dir {
        if let Some(oid) = tab.step_selection(down) {
            act.select_history_commit = Some((tab.id, oid));
        }
        return;
    }

    if !trigger_enter && !trigger_ctrl_d {
        return;
    }

    if tab.target_kind == HistoryTargetKind::File {
        if trigger_ctrl_d {
            if let Some((older, newer)) = tab.selected_compare_pair() {
                act.compare_history_commits = Some((
                    tab.id,
                    older.commit.oid.clone(),
                    older.path_at_commit.clone(),
                    newer.commit.oid.clone(),
                    newer.path_at_commit.clone(),
                ));
                return;
            }
        }
        if let Some(sel) = tab.entries.get(tab.selected_idx) {
            act.open_history_file_diff =
                Some((tab.id, sel.commit.oid.clone(), sel.path_at_commit.clone()));
        }
    } else if let Some(sel_oid) = tab
        .entries
        .get(tab.selected_idx)
        .map(|e| e.commit.oid.clone())
    {
        let tab_id = tab.id;
        if let Some(first_file) = tab.ensure_display_files().first() {
            act.open_history_commit_file_diff =
                Some((tab_id, sel_oid, first_file.rel_path.clone()));
        } else {
            tab.pending_open_diff_oid = Some(sel_oid.clone());
            act.select_history_commit = Some((tab_id, sel_oid));
        }
    }
}

fn render_history_commit_list(
    ui: &mut Ui,
    tab: &mut HistoryTabState,
    left_w: f32,
    focused: bool,
    modal_open: bool,
    pal: &ThemePalette,
    act: &mut GitLogAction,
) {
    let tab_id = tab.id;
    let target_kind = tab.target_kind;
    let show_graph_lanes = tab.show_graph_lanes;
    let has_more = tab.has_more;
    let loading = tab.loading;
    let primary_idx = tab.selected_idx;
    let secondary_oid = tab.secondary_selected_oid.clone();
    let compare_pair_owned = tab.selected_compare_pair().map(|(older, newer)| {
        (
            older.commit.oid.clone(),
            older.path_at_commit.clone(),
            newer.commit.oid.clone(),
            newer.path_at_commit.clone(),
        )
    });
    let nav_scroll_needed = tab.nav_scroll_needed;
    let row_h = (pal.m.row_h + 4.0).round();
    let lane_spacing = (14.0 * pal.m.scale).round();
    let hash_col_w = GitLogPaneState::measure_hash_col_width(ui, pal);

    tab.meta_cache.sync_len(tab.entries.len());
    let entries_len = tab.entries.len();
    let total_rows = entries_len + usize::from(has_more);
    let mut events: Vec<HistoryListEvent> = Vec::new();
    let mut double_click_file: Option<(String, String)> = None;
    let mut double_click_dir: Option<(usize, String)> = None;

    ui.vertical(|ui| {
        ui.set_width(left_w);
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(0, 6))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical()
                    .id_salt(("git_history_scroll", tab_id))
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, total_rows, |ui, row_range| {
                        if nav_scroll_needed && !row_range.contains(&primary_idx) {
                            let origin_y = ui.cursor().min.y - (row_range.start as f32) * row_h;
                            let target_rect = Rect::from_min_size(
                                Pos2::new(
                                    ui.cursor().min.x,
                                    origin_y + (primary_idx as f32) * row_h,
                                ),
                                Vec2::new(left_w, row_h),
                            );
                            ui.scroll_to_rect(target_rect, None);
                        }

                        let end = row_range.end.min(total_rows);
                        for idx in row_range.start..end {
                            if idx == entries_len {
                                let (rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(left_w, row_h),
                                    if loading {
                                        Sense::hover()
                                    } else {
                                        Sense::click()
                                    },
                                );
                                if !loading && resp.hovered() {
                                    ui.painter().rect_filled(
                                        rect.shrink2(Vec2::new(8.0, 1.5)),
                                        CornerRadius::same(4),
                                        pal.stripe_hover,
                                    );
                                }
                                let lbl = if loading {
                                    "Loading more commits..."
                                } else {
                                    "Load More Commits..."
                                };
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    lbl,
                                    font_ui_medium(pal.m.font_sm),
                                    if loading {
                                        pal.text_muted
                                    } else {
                                        pal.text_accent
                                    },
                                );
                                if !modal_open && !loading && resp.clicked() {
                                    events.push(HistoryListEvent::LoadMore);
                                }
                                continue;
                            }

                            let entry = &tab.entries[idx];
                            let is_primary = primary_idx == idx;
                            let is_secondary = secondary_oid.as_deref()
                                == Some(entry.commit.oid.as_str())
                                && !is_primary;
                            let is_sel = is_primary || is_secondary;

                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(left_w, row_h), Sense::click());
                            if is_primary && nav_scroll_needed {
                                resp.scroll_to_me(None);
                            }
                            paint_list_row_bg(
                                ui.painter(),
                                rect,
                                Vec2::new(8.0, 1.5),
                                is_sel,
                                focused,
                                resp.hovered(),
                                pal,
                            );

                            if show_graph_lanes {
                                let prev_row = idx
                                    .checked_sub(1)
                                    .and_then(|p| tab.entries.get(p))
                                    .map(|e| &e.commit);
                                GitLogPaneState::paint_graph_lanes(
                                    ui,
                                    prev_row,
                                    &entry.commit,
                                    rect,
                                    lane_spacing,
                                    pal,
                                );
                            } else {
                                paint_linear_commit_dot(
                                    ui,
                                    rect,
                                    idx > 0,
                                    idx + 1 < entries_len,
                                    pal,
                                );
                            }

                            let meta_txt = tab.meta_cache.meta_for(idx, &entry.commit);
                            let short_hash = display_short_oid(&entry.commit);
                            let (content_max_x, hash_rect) =
                                GitLogPaneState::paint_row_meta_and_hash(
                                    ui,
                                    rect,
                                    CommitRowRightMeta {
                                        meta_txt,
                                        short_hash,
                                        hash_col_w,
                                        is_sel,
                                        focused,
                                    },
                                    pal,
                                );
                            let mut cur_x = GitLogPaneState::paint_ref_badges(
                                ui,
                                &entry.commit,
                                rect,
                                lane_spacing,
                                content_max_x,
                                is_sel,
                                pal,
                            );

                            if let Some(ref old_p) = entry.renamed_from {
                                cur_x =
                                    paint_rename_chip(ui, old_p, rect, cur_x, content_max_x, pal);
                            }

                            let mid_y = rect.center().y;
                            let clip_max_x = content_max_x.max(cur_x);
                            if clip_max_x > cur_x + 4.0 {
                                let summary_clip = Rect::from_min_max(
                                    Pos2::new(cur_x, rect.min.y),
                                    Pos2::new(clip_max_x, rect.max.y),
                                )
                                .intersect(ui.clip_rect());
                                let sum_font = if is_sel && focused {
                                    font_ui_medium(pal.m.font_sm)
                                } else {
                                    FontId::proportional(pal.m.font_sm)
                                };
                                ui.painter().with_clip_rect(summary_clip).text(
                                    Pos2::new(cur_x, mid_y),
                                    egui::Align2::LEFT_CENTER,
                                    &entry.commit.summary,
                                    sum_font,
                                    pal.row_fg(is_sel, focused, pal.text_primary),
                                );
                            }

                            if !modal_open {
                                if resp.double_clicked() {
                                    events.push(HistoryListEvent::Select(idx));
                                    if target_kind == HistoryTargetKind::File {
                                        double_click_file = Some((
                                            entry.commit.oid.clone(),
                                            entry.path_at_commit.clone(),
                                        ));
                                    } else {
                                        double_click_dir = Some((idx, entry.commit.oid.clone()));
                                    }
                                } else if resp.clicked() {
                                    let (cmd_mod, shift_mod) = ui.input(|i| {
                                        (
                                            i.modifiers.command
                                                || i.modifiers.ctrl
                                                || i.modifiers.mac_cmd,
                                            i.modifiers.shift,
                                        )
                                    });
                                    if cmd_mod && target_kind == HistoryTargetKind::File {
                                        events.push(HistoryListEvent::ToggleSecondary(idx));
                                    } else if shift_mod && target_kind == HistoryTargetKind::File {
                                        events.push(HistoryListEvent::ShiftSecondary(idx));
                                    } else {
                                        events.push(HistoryListEvent::Select(idx));
                                    }
                                } else if resp.secondary_clicked() && !is_sel {
                                    events.push(HistoryListEvent::RightClickSelect(idx));
                                }
                            }

                            let right_clicked_unselected =
                                !modal_open && resp.secondary_clicked() && !is_sel;
                            let menu_compare_pair = if right_clicked_unselected {
                                None
                            } else {
                                compare_pair_owned.as_ref()
                            };
                            let oid_clone = entry.commit.oid.clone();
                            let short_clone = entry.commit.short_oid.clone();
                            let message_clone = entry.commit.message.clone();
                            let path_clone = entry.path_at_commit.clone();
                            let file_status = entry.file_status;
                            let resp = GitLogPaneState::attach_hash_hover_tooltip(
                                ui, resp, hash_rect, &oid_clone, modal_open,
                            );
                            resp.context_menu(|ui| {
                                if modal_open {
                                    ui.close();
                                    return;
                                }
                                if target_kind == HistoryTargetKind::File {
                                    if menu_row(ui, None, "Show Diff", "", pal) {
                                        act.open_history_file_diff =
                                            Some((tab_id, oid_clone.clone(), path_clone.clone()));
                                        ui.close();
                                    }
                                    if menu_row(ui, None, "Compare with Local", "", pal) {
                                        act.compare_history_with_local =
                                            Some((tab_id, oid_clone.clone(), path_clone.clone()));
                                        ui.close();
                                    }
                                    if let Some((o_oid, o_path, n_oid, n_path)) = menu_compare_pair
                                    {
                                        if menu_row(ui, None, "Compare Selected Commits", "", pal) {
                                            act.compare_history_commits = Some((
                                                tab_id,
                                                o_oid.clone(),
                                                o_path.clone(),
                                                n_oid.clone(),
                                                n_path.clone(),
                                            ));
                                            ui.close();
                                        }
                                    }
                                    if file_status != Some(FileVcsStatus::Deleted)
                                        && menu_row(ui, None, "Open Revision", "", pal)
                                    {
                                        act.open_history_revision =
                                            Some((tab_id, oid_clone.clone(), path_clone.clone()));
                                        ui.close();
                                    }
                                    menu_separator(ui, pal);
                                }
                                if menu_row(ui, None, "Copy Revision Hash", "", pal) {
                                    act.copy_revision_hash = Some(oid_clone.clone());
                                    ui.close();
                                }
                                if menu_row(ui, None, "Copy Short Hash", "", pal) {
                                    act.copy_text = Some((
                                        short_clone.clone(),
                                        format!("Copied short hash {short_clone}"),
                                    ));
                                    ui.close();
                                }
                                if menu_row(ui, None, "Copy Commit Message", "", pal) {
                                    act.copy_text = Some((
                                        message_clone.clone(),
                                        "Copied commit message".to_string(),
                                    ));
                                    ui.close();
                                }
                            });
                        }
                    });
            });
    });

    for ev in events {
        match ev {
            HistoryListEvent::Select(idx) | HistoryListEvent::RightClickSelect(idx) => {
                if let Some(oid) = tab.select_primary_idx(idx) {
                    act.select_history_commit = Some((tab_id, oid));
                }
            }
            HistoryListEvent::ToggleSecondary(idx) => {
                if let Some(new_primary_oid) = tab.toggle_secondary_selection(idx) {
                    act.select_history_commit = Some((tab_id, new_primary_oid));
                }
            }
            HistoryListEvent::ShiftSecondary(idx) => {
                tab.set_shift_secondary_selection(idx);
            }
            HistoryListEvent::LoadMore => {
                tab.limit = tab.limit.saturating_add(HISTORY_PAGE_SIZE);
                tab.bump_gen_and_mark_loading();
                act.load_history_tab = Some(tab_id);
            }
        }
    }

    if let Some((oid, path)) = double_click_file {
        act.open_history_file_diff = Some((tab_id, oid, path));
    } else if let Some((_idx, oid)) = double_click_dir {
        if tab.selected_oid.as_deref() == Some(oid.as_str())
            && !tab.selected_commit_files.is_empty()
        {
            if let Some(first) = tab.ensure_display_files().first() {
                act.open_history_commit_file_diff = Some((tab_id, oid, first.rel_path.clone()));
            }
        } else {
            tab.pending_open_diff_oid = Some(oid.clone());
            act.select_history_commit = Some((tab_id, oid));
        }
    }
}

fn paint_linear_commit_dot(
    ui: &Ui,
    rect: Rect,
    has_above: bool,
    has_below: bool,
    pal: &ThemePalette,
) {
    let dot_x = rect.min.x + 16.0;
    let mid_y = rect.center().y;
    let col = ThemePalette::graph_lane_color(0);
    if has_above {
        ui.painter().line_segment(
            [Pos2::new(dot_x, rect.min.y), Pos2::new(dot_x, mid_y)],
            Stroke::new(1.8_f32, col),
        );
    }
    if has_below {
        ui.painter().line_segment(
            [Pos2::new(dot_x, mid_y), Pos2::new(dot_x, rect.max.y)],
            Stroke::new(1.8_f32, col),
        );
    }
    ui.painter()
        .circle_filled(Pos2::new(dot_x, mid_y), 3.8, col);
    ui.painter().circle_stroke(
        Pos2::new(dot_x, mid_y),
        3.8,
        Stroke::new(1.0_f32, pal.editor_bg),
    );
}

fn paint_rename_chip(
    ui: &Ui,
    old_path: &str,
    rect: Rect,
    cur_x: f32,
    max_x: f32,
    pal: &ThemePalette,
) -> f32 {
    let avail = max_x - cur_x;
    if avail < 44.0 {
        return cur_x;
    }
    let old_name = Path::new(old_path)
        .file_name()
        .map_or(old_path, |s| s.to_str().unwrap_or(old_path));
    let label = format!("from {old_name}");
    let g = ui.painter().layout_no_wrap(
        label,
        FontId::proportional((pal.m.font_xs - 0.5).max(10.0)),
        pal.text_muted,
    );
    let bh = (g.size().y + 4.0).clamp(17.0, (rect.height() - 8.0).max(17.0));
    let bw = (g.size().x + 10.0).min(avail);
    let br = Rect::from_min_size(
        Pos2::new(cur_x, (rect.center().y - bh * 0.5).round()),
        Vec2::new(bw, bh),
    );
    ui.painter()
        .rect_filled(br, CornerRadius::same(4), pal.chip_bg);
    ui.painter().rect_stroke(
        br,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, pal.chip_border),
        egui::StrokeKind::Inside,
    );
    let clip = Rect::from_min_max(
        Pos2::new(br.min.x + 5.0, br.min.y),
        Pos2::new((br.max.x - 5.0).max(br.min.x + 5.0), br.max.y),
    )
    .intersect(ui.clip_rect());
    ui.painter().with_clip_rect(clip).galley(
        Pos2::new(br.min.x + 5.0, (br.center().y - g.size().y * 0.5).round()),
        g,
        Color32::TRANSPARENT,
    );
    (br.max.x + 6.0).min(max_x)
}

fn render_history_commit_details(
    ui: &mut Ui,
    tab: &mut HistoryTabState,
    right_w: f32,
    modal_open: bool,
    pal: &ThemePalette,
    act: &mut GitLogAction,
) {
    tab.ensure_display_files();
    let tab_id = tab.id;
    let only_target_files = tab.only_target_files;
    let total_files = tab.selected_commit_files.len();
    let mut toggle_only = false;

    ui.vertical(|ui| {
        ui.set_width(right_w);
        ui.spacing_mut().item_spacing.y = 0.0;

        let Some(sel) = tab.entries.get(tab.selected_idx) else {
            return;
        };
        let sel_oid = sel.commit.oid.clone();
        let is_merge = sel.commit.parents.len() > 1;

        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(16, 14))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 7.0;
                ui.label(
                    egui::RichText::new(&sel.commit.summary)
                        .font(font_ui_medium(pal.m.font_md))
                        .color(pal.text_bright),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "{} · {} <{}>",
                        sel.commit.short_oid, sel.commit.author, sel.commit.email
                    ))
                    .color(pal.text_muted)
                    .size(pal.m.font_sm),
                );
                if let Some(ref old_p) = sel.renamed_from {
                    ui.label(
                        egui::RichText::new(format!("Renamed: {old_p} -> {}", sel.path_at_commit))
                            .color(pal.text_accent)
                            .size(pal.m.font_xs),
                    );
                }
                let body = commit_body(&sel.commit.message);
                if !body.is_empty() {
                    egui::ScrollArea::vertical()
                        .id_salt(("git_history_body_scroll", tab_id, &sel_oid))
                        .max_height((110.0 * pal.m.scale).round())
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(body)
                                        .size(pal.m.font_sm)
                                        .color(pal.text_primary),
                                )
                                .wrap(),
                            );
                        });
                }
            });

        let (div_r, _) = ui.allocate_exact_size(Vec2::new(right_w, 1.0), Sense::hover());
        ui.painter().line_segment(
            [
                Pos2::new(div_r.min.x, div_r.min.y + 0.5),
                Pos2::new(div_r.max.x, div_r.min.y + 0.5),
            ],
            Stroke::new(1.0_f32, pal.border_dark),
        );

        let display_files = tab.display_files();
        let hdr_h = (30.0 * pal.m.scale).round();
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(12, 4))
            .show(ui, |ui| {
                ui.set_min_height((hdr_h - 8.0).max(20.0));
                ui.horizontal(|ui| {
                    let files_hdr = if only_target_files {
                        format!("Changed Files ({}/{})", display_files.len(), total_files)
                    } else if is_merge {
                        format!("Changed Files vs 1st parent ({total_files})")
                    } else {
                        format!("Changed Files ({total_files})")
                    };
                    ui.label(
                        egui::RichText::new(files_hdr)
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let toggle_lbl = if only_target_files {
                            "Target only"
                        } else {
                            "All files"
                        };
                        if compact_button(ui, toggle_lbl, only_target_files, pal)
                            .on_hover_text(
                                "Toggle showing all changed files vs target matches only",
                            )
                            .clicked()
                            && !modal_open
                        {
                            toggle_only = true;
                        }
                    });
                });
            });

        let file_count = display_files.len();
        egui::ScrollArea::vertical()
            .id_salt(("git_history_files_scroll", tab_id))
            .auto_shrink([false, false])
            .show_rows(ui, pal.m.row_h, file_count, |ui, row_range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let end = row_range.end.min(file_count);
                for f in &display_files[row_range.start..end] {
                    let (fr, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width().max(100.0), pal.m.row_h),
                        Sense::click(),
                    );
                    paint_list_row_bg(
                        ui.painter(),
                        fr,
                        Vec2::new(8.0, 1.0),
                        false,
                        false,
                        resp.hovered(),
                        pal,
                    );
                    if f.matches_target {
                        let bar_r = Rect::from_min_size(
                            Pos2::new(fr.min.x + 6.0, fr.min.y + 4.0),
                            Vec2::new(2.5, (fr.height() - 8.0).max(6.0)),
                        );
                        ui.painter()
                            .rect_filled(bar_r, CornerRadius::same(1), pal.tab_underline);
                    }
                    let rel_p = Path::new(&f.rel_path);
                    let lang = LanguageId::detect(Some(rel_p), "");
                    let ic_c = Pos2::new(fr.min.x + 16.0 + pal.m.icon_sz * 0.5, fr.center().y);
                    paint_file_or_image_icon(
                        ui.painter(),
                        ic_c,
                        (pal.m.icon_sz - 1.0).max(13.0),
                        Some(rel_p),
                        lang,
                        pal,
                    );
                    let tx = ic_c.x + pal.m.icon_sz * 0.5 + 8.0;
                    let clip_r = Rect::from_min_max(
                        Pos2::new(tx, fr.min.y),
                        Pos2::new((fr.max.x - 14.0).max(tx + 12.0), fr.max.y),
                    )
                    .intersect(ui.clip_rect());
                    let font = if f.matches_target {
                        font_ui_medium(pal.m.font_sm)
                    } else {
                        FontId::proportional(pal.m.font_sm)
                    };
                    ui.painter().with_clip_rect(clip_r).text(
                        Pos2::new(tx, fr.center().y),
                        egui::Align2::LEFT_CENTER,
                        &f.rel_path,
                        font,
                        pal.vcs_color(f.status),
                    );
                    if !modal_open && (resp.clicked() || resp.double_clicked()) {
                        act.open_history_commit_file_diff =
                            Some((tab_id, sel_oid.clone(), f.rel_path.clone()));
                    }
                    super::render_commit_file_context_menu(
                        &resp,
                        &super::CommitFileMenuSpec {
                            oid: &sel_oid,
                            rel: &f.rel_path,
                            status: f.status,
                            modal_open,
                        },
                        pal,
                        |a| {
                            a.open_history_commit_file_diff =
                                Some((tab_id, sel_oid.clone(), f.rel_path.clone()));
                        },
                        act,
                    );
                }
            });
    });

    if toggle_only {
        tab.set_only_target_files(!only_target_files);
    }
}
