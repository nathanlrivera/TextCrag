//! Git Branches popup with quick-filter search, branch creation, checkout, merge, and delete.

use super::model::BranchTreeModel;
use crate::popups::code_popups::{
    clicked_outside_window, paint_popup_header, popup_frame, popup_search_box,
};
use crate::theme::{
    compact_button, keep_popups_above_modal, paint_list_row_bg, paint_modal_scrim, ThemePalette,
};
use crate::widgets::icons::{paint_icon, UiIcon};
use crate::widgets::menu_and_bars::menu_row;
use crag_vcs::BranchInfo;
use egui::{Color32, FontId, Key, Margin, Pos2, Rect, Sense, Stroke, Vec2};

#[derive(Debug, Default)]
struct BranchTreeCache {
    valid: bool,
    branches_len: usize,
    branches_hash: u64,
    query: String,
    model: BranchTreeModel,
}

fn compute_branches_hash(branches: &[BranchInfo]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x100_0000_01b3);
    };
    mix(&mut h, branches.len() as u64);
    for b in branches {
        mix(&mut h, u64::from(b.is_remote));
        for &byte in b.name.as_bytes() {
            mix(&mut h, u64::from(byte));
        }
        mix(&mut h, 0xff);
    }
    h
}

#[derive(Debug, Default)]
pub(crate) struct BranchesPopup {
    pub(crate) open: bool,
    pub(crate) branches: Vec<BranchInfo>,
    pub(crate) query: String,
    pub(crate) new_branch_name: String,
    pub(crate) creating_new: bool,
    pub(crate) focus_input: bool,
    pub(crate) selected_idx: usize,
    was_open: bool,
    creating_new_was_open: bool,
    submenu_open: bool,
    cached_tree: Option<BranchTreeCache>,
}

#[derive(Debug, Default)]
pub(crate) struct BranchesOutcome {
    pub(crate) checkout: Option<String>,
    pub(crate) create_and_checkout: Option<String>,
    pub(crate) merge_into_current: Option<String>,
    pub(crate) delete_branch: Option<String>,
}

impl BranchesPopup {
    /// Resets transient open/submenu latches while suspended behind a blocking confirmation modal
    /// so resuming does not misinterpret stale pointer events as an outside-click dismissal.
    pub(crate) fn suspend_for_blocking_modal(&mut self) {
        self.was_open = false;
        self.creating_new_was_open = false;
        self.submenu_open = false;
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, pal: &ThemePalette) -> BranchesOutcome {
        let mut out = BranchesOutcome::default();
        if !self.open {
            self.was_open = false;
            self.creating_new_was_open = false;
            self.submenu_open = false;
            self.focus_input = true;
            self.creating_new = false;
            self.selected_idx = 0;
            self.cached_tree = None;
            return out;
        }
        let just_opened = !self.was_open;
        self.was_open = true;
        let popup_open = self.submenu_open || egui::Popup::is_any_open(ctx);
        let esc_pressed = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut close = false;
        if !popup_open && esc_pressed {
            if self.creating_new {
                self.creating_new = false;
                self.creating_new_was_open = false;
                self.focus_input = true;
            } else {
                close = true;
            }
        }

        let mut cached = self.cached_tree.take().unwrap_or_default();
        let branches_hash = compute_branches_hash(&self.branches);
        if !cached.valid
            || cached.branches_len != self.branches.len()
            || cached.branches_hash != branches_hash
            || cached.query != self.query
        {
            cached.model = BranchTreeModel::filter(&self.branches, &self.query);
            cached.branches_len = self.branches.len();
            cached.branches_hash = branches_hash;
            cached.query.clear();
            cached.query.push_str(&self.query);
            cached.valid = true;
        }
        let model = &cached.model;
        let visible_len = model.visible_len();
        self.selected_idx = model.clamp_selection(self.selected_idx);

        let mut nav_scroll = false;
        let plain_enter_pressed = !popup_open
            && !esc_pressed
            && ctx.input(|i| i.key_pressed(Key::Enter) && !i.key_pressed(Key::Escape));
        if !self.creating_new && !popup_open && visible_len > 0 {
            if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
                self.selected_idx = model.move_down(self.selected_idx);
                nav_scroll = true;
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
                self.selected_idx = BranchTreeModel::move_up(self.selected_idx);
                nav_scroll = true;
            }
        }

        paint_modal_scrim(ctx, "git_branches", pal);
        let safe_screen = ctx.content_rect().shrink(12.0);
        let max_w = (safe_screen.width() - 20.0).max(260.0);
        let mut open_submenu_layer: Option<egui::LayerId> = None;
        let mut submenu_closed_this_frame = false;
        let mut focused_search_this_frame = false;
        let mut search_had_or_lost_focus = false;
        let mut new_branch_clicked = false;
        let win_resp = egui::Window::new("Git Branches")
            .order(egui::Order::Foreground)
            .title_bar(false)
            .fade_in(false)
            .collapsible(false)
            .resizable(true)
            .constrain_to(safe_screen)
            .max_width(max_w)
            .default_width((390.0 * pal.m.scale).min(max_w))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .frame(popup_frame(ctx, pal))
            .show(ctx, |ui| {
                if paint_popup_header(ui, "Git Branches", "Esc", pal) {
                    close = true;
                }
                egui::Frame::NONE
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        let mut req_focus = self.focus_input && !self.creating_new;
                        focused_search_this_frame = req_focus;
                        let search_resp = popup_search_box(
                            ui,
                            &mut self.query,
                            "Filter branches...",
                            &mut req_focus,
                            "branches_quick_filter",
                            pal,
                        );
                        search_had_or_lost_focus =
                            search_resp.has_focus() || search_resp.lost_focus();
                        if search_resp.changed() {
                            self.selected_idx = 0;
                        }
                        if self.focus_input && !self.creating_new {
                            self.focus_input = false;
                        }
                        ui.add_space(10.0);

                        if self.creating_new {
                            let focus_new_branch = !self.creating_new_was_open;
                            self.creating_new_was_open = true;
                            ui.horizontal(|ui| {
                                let te_id = ui.scope_id().with("branches_new_branch_name");
                                let te_focused_before = ui.ctx().memory(|m| m.has_focus(te_id));
                                let te = ui.add(
                                    egui::TextEdit::singleline(&mut self.new_branch_name)
                                        .id(te_id)
                                        .desired_width(
                                            (ui.available_width() - 140.0 * pal.m.scale).max(120.0),
                                        )
                                        .hint_text("New branch name..."),
                                );
                                if focus_new_branch {
                                    te.request_focus();
                                }
                                let enter = ui.input(|i| {
                                    i.key_pressed(Key::Enter) && !i.key_pressed(Key::Escape)
                                });
                                let create_clicked =
                                    compact_button(ui, "Create", true, pal).clicked();
                                let cancel_clicked =
                                    compact_button(ui, "Cancel", false, pal).clicked();
                                let submit_via_enter = enter
                                    && (focus_new_branch
                                        || te.has_focus()
                                        || (te_focused_before && te.lost_focus()));
                                if cancel_clicked {
                                    self.creating_new = false;
                                    self.creating_new_was_open = false;
                                    self.focus_input = true;
                                } else if !close && (create_clicked || submit_via_enter) {
                                    let trimmed = self.new_branch_name.trim();
                                    if trimmed.is_empty() {
                                        if submit_via_enter {
                                            te.request_focus();
                                        }
                                    } else {
                                        out.create_and_checkout = Some(trimmed.to_string());
                                        self.creating_new = false;
                                        self.creating_new_was_open = false;
                                        self.new_branch_name.clear();
                                        close = true;
                                    }
                                }
                            });
                        } else {
                            self.creating_new_was_open = false;
                            if compact_button(ui, "+ New Branch...", false, pal).clicked() {
                                self.creating_new = true;
                                new_branch_clicked = true;
                            }
                        }
                        ui.add_space(10.0);

                        egui::Frame::NONE
                            .fill(pal.editor_bg)
                            .stroke(Stroke::new(1.0_f32, pal.border_dark))
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical()
                                    .id_salt("branches_scroll")
                                    .auto_shrink([false, false])
                                    .max_height(
                                        (320.0 * pal.m.scale).min(safe_screen.height() * 0.55),
                                    )
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        let row_h = (pal.m.row_h + 4.0).round();
                                        let mut flat_idx = 0usize;
                                        paint_branch_section_header(ui, "Local Branches", pal);
                                        for &bi in &model.local_indices {
                                            let b = &self.branches[bi];
                                            let is_sel = flat_idx == self.selected_idx;
                                            flat_idx += 1;
                                            if b.is_head {
                                                // HEAD branch: crisp static indicator row (no empty popup)
                                                let w = ui.available_width().max(220.0);
                                                let (rect, resp) = ui.allocate_exact_size(
                                                    Vec2::new(w, row_h),
                                                    Sense::hover(),
                                                );
                                                if is_sel && nav_scroll {
                                                    resp.scroll_to_me(Some(egui::Align::Center));
                                                }
                                                paint_list_row_bg(
                                                    ui.painter(),
                                                    rect,
                                                    Vec2::new(6.0, 0.5),
                                                    false,
                                                    true,
                                                    is_sel || resp.hovered(),
                                                    pal,
                                                );
                                                if paint_branch_row_contents(
                                                    ui, rect, b, false, false, pal,
                                                ) {
                                                    resp.on_hover_text(&b.name);
                                                }
                                            } else {
                                                let row_w = ui.available_width().max(220.0);
                                                let h = row_h;
                                                let (resp, is_open) = ui
                                                    .push_id(("local_branch_row", bi), |ui| {
                                                        ui.allocate_ui_with_layout(
                                                            Vec2::new(row_w, h),
                                                            egui::Layout::top_down_justified(
                                                                egui::Align::LEFT,
                                                            ),
                                                            |ui| {
                                                                ui.style_mut().wrap_mode = Some(
                                                                    egui::TextWrapMode::Truncate,
                                                                );
                                                                ui.spacing_mut().button_padding =
                                                                    Vec2::ZERO;
                                                                ui.spacing_mut().interact_size =
                                                                    Vec2::new(row_w, h);
                                                                let vis =
                                                                    &mut ui.style_mut().visuals;
                                                                vis.button_frame = false;
                                                                vis.override_text_color =
                                                                    Some(Color32::TRANSPARENT);
                                                                vis.widgets.inactive.bg_fill =
                                                                    Color32::TRANSPARENT;
                                                                vis.widgets.inactive.weak_bg_fill =
                                                                    Color32::TRANSPARENT;
                                                                vis.widgets.inactive.bg_stroke =
                                                                    Stroke::NONE;
                                                                vis.widgets.inactive.fg_stroke =
                                                                    Stroke::NONE;
                                                                vis.widgets.hovered.bg_fill =
                                                                    Color32::TRANSPARENT;
                                                                vis.widgets.hovered.weak_bg_fill =
                                                                    Color32::TRANSPARENT;
                                                                vis.widgets.hovered.bg_stroke =
                                                                    Stroke::NONE;
                                                                vis.widgets.hovered.fg_stroke =
                                                                    Stroke::NONE;
                                                                vis.widgets.active.bg_fill =
                                                                    Color32::TRANSPARENT;
                                                                vis.widgets.active.weak_bg_fill =
                                                                    Color32::TRANSPARENT;
                                                                vis.widgets.active.bg_stroke =
                                                                    Stroke::NONE;
                                                                vis.widgets.active.fg_stroke =
                                                                    Stroke::NONE;
                                                                vis.widgets.open.bg_fill =
                                                                    Color32::TRANSPARENT;
                                                                vis.widgets.open.weak_bg_fill =
                                                                    Color32::TRANSPARENT;
                                                                vis.widgets.open.bg_stroke =
                                                                    Stroke::NONE;
                                                                vis.widgets.open.fg_stroke =
                                                                    Stroke::NONE;

                                                                let mut row_menu_open = false;
                                                                let inner =
                                                                    ui.menu_button(&b.name, |ui| {
                                                                        row_menu_open = true;
                                                                        open_submenu_layer =
                                                                            Some(ui.layer_id());
                                                                        ui.style_mut().wrap_mode =
                                                                            None;
                                                                        ui.style_mut()
                                                                            .visuals
                                                                            .override_text_color =
                                                                            Some(pal.text_primary);
                                                                        ui.spacing_mut()
                                                                            .item_spacing
                                                                            .y = 0.0;
                                                                        if menu_row(
                                                                            ui, None, "Checkout",
                                                                            "", pal,
                                                                        ) {
                                                                            out.checkout =
                                                                                Some(b.name.clone());
                                                                            close = true;
                                                                            ui.close();
                                                                        }
                                                                        if menu_row(
                                                                            ui,
                                                                            None,
                                                                            "Merge into Current",
                                                                            "",
                                                                            pal,
                                                                        ) {
                                                                            out.merge_into_current =
                                                                                Some(b.name.clone());
                                                                            close = true;
                                                                            ui.close();
                                                                        }
                                                                        ui.separator();
                                                                        if menu_row(
                                                                            ui, None, "Delete", "",
                                                                            pal,
                                                                        ) {
                                                                            out.delete_branch =
                                                                                Some(b.name.clone());
                                                                            submenu_closed_this_frame =
                                                                                true;
                                                                            ui.close();
                                                                        }
                                                                    });
                                                                (
                                                                    inner.response,
                                                                    row_menu_open
                                                                        || inner.inner.is_some(),
                                                                )
                                                            },
                                                        )
                                                        .inner
                                                    })
                                                    .inner;

                                                if is_sel && nav_scroll {
                                                    resp.scroll_to_me(Some(egui::Align::Center));
                                                }
                                                let highlighted =
                                                    is_sel || resp.hovered() || is_open;
                                                paint_list_row_bg(
                                                    ui.painter(),
                                                    resp.rect,
                                                    Vec2::new(6.0, 0.5),
                                                    highlighted,
                                                    true,
                                                    false,
                                                    pal,
                                                );
                                                if paint_branch_row_contents(
                                                    ui,
                                                    resp.rect,
                                                    b,
                                                    highlighted,
                                                    true,
                                                    pal,
                                                ) {
                                                    resp.on_hover_text(&b.name);
                                                }
                                            }
                                        }

                                        ui.add_space(4.0);
                                        paint_branch_section_header(ui, "Remote Branches", pal);
                                        for &bi in &model.remote_indices {
                                            let b = &self.branches[bi];
                                            let is_sel = flat_idx == self.selected_idx;
                                            flat_idx += 1;
                                            let w = ui.available_width().max(220.0);
                                            let (rect, resp) = ui.allocate_exact_size(
                                                Vec2::new(w, row_h),
                                                Sense::click(),
                                            );
                                            if is_sel && nav_scroll {
                                                resp.scroll_to_me(Some(egui::Align::Center));
                                            }
                                            let highlighted = is_sel || resp.hovered();
                                            paint_list_row_bg(
                                                ui.painter(),
                                                rect,
                                                Vec2::new(6.0, 0.5),
                                                highlighted,
                                                true,
                                                false,
                                                pal,
                                            );
                                            let clipped = paint_branch_row_contents(
                                                ui,
                                                rect,
                                                b,
                                                highlighted,
                                                false,
                                                pal,
                                            );
                                            if resp.clicked() {
                                                out.checkout = Some(b.name.clone());
                                                close = true;
                                            }
                                            if clipped {
                                                resp.on_hover_text(&b.name);
                                            }
                                        }
                                    });
                            });
                    });
            });

        let any_submenu_open = open_submenu_layer.is_some();
        if !self.creating_new
            && !popup_open
            && !any_submenu_open
            && !close
            && !new_branch_clicked
            && out.checkout.is_none()
            && out.merge_into_current.is_none()
            && out.delete_branch.is_none()
            && visible_len > 0
            && plain_enter_pressed
            && (focused_search_this_frame
                || search_had_or_lost_focus
                || !ctx.egui_wants_keyboard_input())
        {
            if let Some(target) = model.resolve_enter_checkout(&self.branches, self.selected_idx) {
                out.checkout = Some(target);
                close = true;
            }
        }
        if let Some(wr) = win_resp {
            keep_popups_above_modal(ctx, wr.response.layer_id, open_submenu_layer);
            if clicked_outside_window(
                ctx,
                wr.response.rect,
                just_opened || popup_open || any_submenu_open,
            ) {
                close = true;
            }
        }
        self.submenu_open = any_submenu_open
            && !esc_pressed
            && !submenu_closed_this_frame
            && egui::Popup::is_any_open(ctx);

        if close {
            self.open = false;
            self.was_open = false;
            self.creating_new = false;
            self.creating_new_was_open = false;
            self.submenu_open = false;
            crate::theme::clear_egui_focus(ctx);
            ctx.request_repaint();
        }
        self.cached_tree = Some(cached);
        out
    }
}

fn paint_branch_section_header(ui: &mut egui::Ui, title: &str, pal: &ThemePalette) {
    let w = ui.available_width().max(200.0);
    let h = (24.0 * pal.m.scale).round();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, pal.chrome_bg);
    ui.painter().line_segment(
        [
            Pos2::new(rect.min.x, rect.min.y + 0.5),
            Pos2::new(rect.max.x, rect.min.y + 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );
    ui.painter().line_segment(
        [
            Pos2::new(rect.min.x, rect.max.y - 0.5),
            Pos2::new(rect.max.x, rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );
    ui.painter().text(
        Pos2::new(rect.min.x + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(pal.m.font_sm),
        pal.text_muted,
    );
}

fn paint_branch_row_contents(
    ui: &egui::Ui,
    rect: Rect,
    b: &BranchInfo,
    highlighted: bool,
    show_submenu_chevron: bool,
    pal: &ThemePalette,
) -> bool {
    let ic_sz = (pal.m.icon_sz - 2.0).max(13.0);
    let mut x = rect.min.x + 16.0;

    let sel_fg = ThemePalette::contrast_fg_on(pal.tree_sel_focused);
    if b.is_head {
        paint_icon(
            ui.painter(),
            Pos2::new(x, rect.center().y),
            ic_sz * 0.85,
            UiIcon::CommitCheck,
            if highlighted { sel_fg } else { pal.ok_green },
        );
        x += (16.0 * pal.m.scale).round();
    }

    let branch_ic_col = if highlighted {
        sel_fg
    } else if b.is_head {
        pal.ok_green
    } else if b.is_remote {
        pal.text_muted
    } else {
        pal.text_accent
    };
    paint_icon(
        ui.painter(),
        Pos2::new(x, rect.center().y),
        ic_sz,
        UiIcon::GitBranch,
        branch_ic_col,
    );
    let text_x = x + (16.0 * pal.m.scale).round();

    // Right-side indicators: optional chevron + vector ahead/behind badges
    let mut right_x = rect.max.x - 12.0;
    if show_submenu_chevron {
        let chev_col = pal.row_muted_fg(highlighted, true);
        paint_icon(
            ui.painter(),
            Pos2::new(right_x - 4.0, rect.center().y),
            (pal.m.icon_sz - 4.0).max(11.0),
            UiIcon::ChevronRight,
            chev_col,
        );
        right_x -= 16.0;
    }

    let meta_col = pal.row_muted_fg(highlighted, true);
    let badge_ic_sz = (pal.m.icon_sz * 0.72).max(11.0);
    if b.behind > 0 {
        let g = ui.painter().layout_no_wrap(
            b.behind.to_string(),
            FontId::proportional(pal.m.font_xs),
            meta_col,
        );
        let gw = g.size().x;
        ui.painter().galley(
            Pos2::new(right_x - gw, rect.center().y - g.size().y * 0.5),
            g,
            Color32::TRANSPARENT,
        );
        right_x -= gw + badge_ic_sz * 0.6 + 2.0;
        paint_icon(
            ui.painter(),
            Pos2::new(right_x, rect.center().y),
            badge_ic_sz,
            UiIcon::PullDown,
            if highlighted && pal.is_high_contrast {
                Color32::WHITE
            } else {
                pal.warn_color
            },
        );
        right_x -= badge_ic_sz * 0.6 + 6.0;
    }
    if b.ahead > 0 {
        let g = ui.painter().layout_no_wrap(
            b.ahead.to_string(),
            FontId::proportional(pal.m.font_xs),
            meta_col,
        );
        let gw = g.size().x;
        ui.painter().galley(
            Pos2::new(right_x - gw, rect.center().y - g.size().y * 0.5),
            g,
            Color32::TRANSPARENT,
        );
        right_x -= gw + badge_ic_sz * 0.6 + 2.0;
        paint_icon(
            ui.painter(),
            Pos2::new(right_x, rect.center().y),
            badge_ic_sz,
            UiIcon::PushUp,
            if highlighted && pal.is_high_contrast {
                Color32::WHITE
            } else {
                pal.vcs_modified
            },
        );
        right_x -= badge_ic_sz * 0.6 + 6.0;
    }

    let base_col = if b.is_head {
        pal.ok_green
    } else {
        pal.text_primary
    };
    let name_col = pal.row_fg(highlighted, true, base_col);
    let font_id = FontId::proportional(pal.m.font_md);
    let avail_w = (right_x - text_x).max(24.0);
    let left_clip = Rect::from_min_max(
        Pos2::new(text_x, rect.min.y),
        Pos2::new((text_x + avail_w).min(rect.max.x), rect.max.y),
    )
    .intersect(ui.clip_rect());

    let full_galley = ui
        .painter()
        .layout_no_wrap(b.name.clone(), font_id.clone(), name_col);
    let (galley, clipped) = if full_galley.size().x <= avail_w + 0.5 {
        (full_galley, false)
    } else {
        let char_indices: Vec<usize> = b.name.char_indices().map(|(idx, _)| idx).collect();
        let mut lo = 0usize;
        let mut hi = char_indices.len();
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let end_byte = if mid == char_indices.len() {
                b.name.len()
            } else {
                char_indices[mid]
            };
            let mut candidate = String::with_capacity(end_byte + 3);
            candidate.push_str(&b.name[..end_byte]);
            candidate.push('…');
            let g = ui
                .painter()
                .layout_no_wrap(candidate, font_id.clone(), name_col);
            if g.size().x <= avail_w + 0.5 {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let end_byte = if lo == char_indices.len() {
            b.name.len()
        } else {
            char_indices[lo]
        };
        let mut display = String::with_capacity(end_byte + 3);
        display.push_str(&b.name[..end_byte]);
        display.push('…');
        (
            ui.painter().layout_no_wrap(display, font_id, name_col),
            true,
        )
    };
    ui.painter().with_clip_rect(left_clip).galley(
        Pos2::new(text_x, rect.center().y - galley.size().y * 0.5),
        galley,
        Color32::TRANSPARENT,
    );
    clipped
}
