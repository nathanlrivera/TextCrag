//! `Git` Panel (`Alt+3`) with:
//! - Virtualized multi-lane colored Commit Graph (`ScrollArea::show_rows`, cached timestamps)
//! - `HEAD`, Local Branch, Remote Branch & Tag `RefBadge` pills
//! - Text / Branch / Author / Path filter bar
//! - Right-pane Commit Details & virtualized Changed Files list (`Ctrl+D` opens Diff)
//! - Context menu: Checkout Revision, New Branch, New Tag, Cherry-Pick, Revert, Reset (Soft/Mixed/Hard)

mod history_ui;
mod model;
#[cfg(test)]
mod tests;

use self::model::{
    clamp_selected_idx, commit_body, compute_commit_row_columns, compute_filter_toolbar_layout,
    compute_narrow_filter_scroll_max_height, display_short_oid, prev_incoming_edge_color,
    prev_lane_has_incoming_edge, row_has_straight_dot_edge, short_oid, step_selection,
    CommitMetaCache,
};
pub(crate) use self::model::{GitPaneTab, HistoryTabState};
use crate::platform_shell::{reveal_in_os_label, CopyPathKind};
use crate::popups::code_popups::{paint_modal_footer, ModalDialog};
use crate::theme::{dialog_button, font_ui_medium, paint_list_row_bg, ThemePalette};
use crate::widgets::icons::{
    ellipsize_text_to_width, format_git_sync_tooltip_with_note, paint_file_or_image_icon,
    toolbar_icon_button, ToolbarButtonMetrics, ToolbarButtonSpec, UiIcon,
};
use crate::widgets::menu_and_bars::{menu_row, menu_separator, menu_submenu};
use crag_core::{ActionId, KeymapRegistry};
use crag_syntax::LanguageId;
use crag_vcs::{
    CommitGraphRow, FileVcsStatus, GitResetMode, HistoryTargetKind, LogFilter, RefKind,
};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui};
use std::path::{Path, PathBuf};

/// Persistent UI state for the `Git` panel.
#[derive(Debug, Default)]
pub(crate) struct GitLogPaneState {
    pub(crate) filter: LogFilter,
    pub(crate) branch_list: Vec<String>,
    pub(crate) rows: Vec<CommitGraphRow>,
    pub(crate) selected_idx: usize,
    pub(crate) selected_oid: Option<String>,
    pub(crate) selected_commit_files: Vec<(String, FileVcsStatus)>,
    pub(crate) active_tab: GitPaneTab,
    pub(crate) history_tabs: Vec<HistoryTabState>,
    next_history_tab_id: u64,
    pub(crate) modal_new_branch_oid: Option<String>,
    pub(crate) modal_new_tag_oid: Option<String>,
    pub(crate) modal_input: String,
    ref_modal_focused_id: Option<&'static str>,
    meta_cache: CommitMetaCache,
    nav_scroll_needed: bool,
}

/// Read-only inputs required to render one frame of the `Git` panel.
pub(crate) struct GitLogPaneContext<'a> {
    pub(crate) focused: bool,
    pub(crate) modal_open: bool,
    pub(crate) git_active: bool,
    pub(crate) git_network_in_flight: bool,
    pub(crate) git_busy_note: Option<&'a str>,
    pub(crate) keymap: &'a KeymapRegistry,
    pub(crate) pal: &'a ThemePalette,
}

/// Right-side commit row metadata and short hash inputs for shared row painting.
pub(super) struct CommitRowRightMeta<'a> {
    pub(super) meta_txt: &'a str,
    pub(super) short_hash: &'a str,
    pub(super) hash_col_w: f32,
    pub(super) is_sel: bool,
    pub(super) focused: bool,
}

/// Actions emitted by a single frame of [`GitLogPaneState::show_with_ctx`].
#[derive(Debug, Default)]
pub(crate) struct GitLogAction {
    pub(crate) refresh_graph: bool,
    pub(crate) fetch_requested: bool,
    pub(crate) pull_requested: bool,
    pub(crate) push_requested: bool,
    pub(crate) filter_changed: bool,
    pub(crate) select_commit_oid: Option<String>,
    pub(crate) open_commit_file_diff: Option<(String, String)>,
    pub(crate) checkout_revision: Option<String>,
    pub(crate) create_branch_at: Option<(String, String)>,
    pub(crate) create_tag_at: Option<(String, String)>,
    pub(crate) cherry_pick: Option<String>,
    pub(crate) revert_commit: Option<String>,
    pub(crate) reset_to: Option<(String, GitResetMode)>,
    pub(crate) load_history_tab: Option<u64>,
    pub(crate) select_history_commit: Option<(u64, String)>,
    pub(crate) open_history_file_diff: Option<(u64, String, String)>,
    pub(crate) compare_history_with_local: Option<(u64, String, String)>,
    pub(crate) compare_history_commits: Option<(u64, String, String, String, String)>,
    pub(crate) open_history_revision: Option<(u64, String, String)>,
    pub(crate) open_history_commit_file_diff: Option<(u64, String, String)>,
    pub(crate) copy_revision_hash: Option<String>,
    pub(crate) copy_text: Option<(String, String)>,
    pub(crate) compare_commit_file_with_local: Option<(String, String)>,
    pub(crate) open_commit_file_revision: Option<(String, String)>,
    pub(crate) open_working_file: Option<String>,
    pub(crate) show_file_history: Option<String>,
    pub(crate) copy_repo_rel_path: Option<(String, CopyPathKind)>,
    pub(crate) reveal_repo_file_in_project: Option<String>,
    pub(crate) reveal_repo_file_in_os: Option<String>,
}

pub(super) struct CommitFileMenuSpec<'a> {
    pub(super) oid: &'a str,
    pub(super) rel: &'a str,
    pub(super) status: FileVcsStatus,
    pub(super) modal_open: bool,
}

pub(super) fn render_commit_file_context_menu(
    resp: &egui::Response,
    spec: &CommitFileMenuSpec<'_>,
    pal: &ThemePalette,
    on_show_diff: impl FnOnce(&mut GitLogAction),
    act: &mut GitLogAction,
) {
    let CommitFileMenuSpec {
        oid,
        rel,
        status,
        modal_open,
    } = *spec;
    let mut show_diff_fn = Some(on_show_diff);
    resp.context_menu(|ui| {
        if modal_open {
            ui.close();
            return;
        }
        if menu_row(ui, None, "Show Diff", "", pal) {
            if let Some(f) = show_diff_fn.take() {
                f(act);
            }
            ui.close();
        }
        if menu_row(ui, None, "Compare with Local", "", pal) {
            act.compare_commit_file_with_local = Some((oid.to_string(), rel.to_string()));
            ui.close();
        }
        if status != FileVcsStatus::Deleted && menu_row(ui, None, "Open Revision", "", pal) {
            act.open_commit_file_revision = Some((oid.to_string(), rel.to_string()));
            ui.close();
        }
        if menu_row(ui, None, "Open Current File", "", pal) {
            act.open_working_file = Some(rel.to_string());
            ui.close();
        }
        if menu_row(ui, None, "Show File History", "", pal) {
            act.show_file_history = Some(rel.to_string());
            ui.close();
        }
        menu_separator(ui, pal);
        if menu_row(ui, None, "Copy Relative Path", "", pal) {
            act.copy_repo_rel_path = Some((rel.to_string(), CopyPathKind::Relative));
            ui.close();
        }
        if menu_row(ui, None, "Copy Path", "", pal) {
            act.copy_repo_rel_path = Some((rel.to_string(), CopyPathKind::Absolute));
            ui.close();
        }
        if menu_row(ui, None, "Reveal in Project Panel", "", pal) {
            act.reveal_repo_file_in_project = Some(rel.to_string());
            ui.close();
        }
        if menu_row(ui, None, reveal_in_os_label(), "", pal) {
            act.reveal_repo_file_in_os = Some(rel.to_string());
            ui.close();
        }
    });
}

/// Text labels for a single-input ref creation modal (New Branch / New Tag).
struct RefModalSpec {
    id_salt: &'static str,
    window_title: &'static str,
    subtitle_prefix: &'static str,
    hint_text: &'static str,
    confirm_label: &'static str,
}

fn layout_single_line_ellipsized(
    painter: &egui::Painter,
    text: &str,
    font_id: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat::simple(font_id, color),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width.max(1.0));
    painter.layout_job(job)
}

/// Parameters for [`render_bounded_branch_combo`].
pub(super) struct BranchComboSpec<'a> {
    pub(super) selected_full: &'a str,
    pub(super) width: f32,
    pub(super) row_h: f32,
    pub(super) modal_open: bool,
}

/// Computes the vertical row height needed so toolbar icon buttons, single-line filter
/// `TextEdit`s (`Margin::symmetric(8, 5)`), and the themed `Branch:` `ComboBox` fit vertically
/// without bottom-border clipping at any UI font size or fractional DPI scale.
pub(super) fn toolbar_control_row_height(ui: &Ui, btn_w: f32, pal: &ThemePalette) -> f32 {
    let btn_font = egui::TextStyle::Button.resolve(ui.style());
    let body_font = egui::TextStyle::Body.resolve(ui.style());
    let sm_font = FontId::proportional(pal.m.font_sm);
    let (btn_line_h, edit_line_h) = ui.fonts_mut(|f| {
        (
            f.row_height(&btn_font),
            f.row_height(&sm_font).max(f.row_height(&body_font)),
        )
    });
    let interact_h = ui.spacing().interact_size.y;
    let combo_h = (btn_line_h + ui.spacing().button_padding.y * 2.0)
        .max(interact_h)
        .ceil();
    let edit_h = (edit_line_h + 10.0).max(interact_h).ceil();
    btn_w.max(pal.m.row_h).max(combo_h + 2.0).max(edit_h + 2.0)
}

/// Renders a width-bounded branch selector `ComboBox` that ellipsizes its selected label so long
/// branch names cannot push sibling controls off the toolbar, showing the full name on hover.
pub(super) fn render_bounded_branch_combo(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    spec: &BranchComboSpec<'_>,
    pal: &ThemePalette,
    add_menu: impl FnOnce(&mut Ui),
) {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_max_w = (spec.width - (28.0 * pal.m.scale).round()).max(14.0);
    let (display_lbl, truncated) =
        ellipsize_text_to_width(ui.painter(), spec.selected_full, font, text_max_w);
    ui.allocate_ui_with_layout(
        egui::vec2(spec.width, spec.row_h),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_max_width(spec.width);
            let combo_resp = egui::ComboBox::from_id_salt(id_salt)
                .selected_text(display_lbl)
                .width(spec.width)
                .truncate()
                .show_ui(ui, |ui| {
                    if spec.modal_open {
                        egui::Popup::close_all(ui.ctx());
                        return;
                    }
                    add_menu(ui);
                });
            let resp = if truncated {
                combo_resp.response.on_hover_text(spec.selected_full)
            } else {
                combo_resp.response
            };
            if spec.modal_open && resp.clicked() {
                egui::Popup::close_all(ui.ctx());
            }
        },
    );
}

/// Renders right-to-left `[Fetch] [Pull] [Push] | [Refresh]` toolbar controls
/// (allocating `Refresh` first so it stays pinned to the far right edge).
pub(super) fn render_toolbar_actions(
    ui: &mut Ui,
    ctx: &GitLogPaneContext<'_>,
    modal_open: bool,
    refresh_tooltip: &str,
    action_btn_w: f32,
    act: &mut GitLogAction,
) -> bool {
    let pal = ctx.pal;
    let std_metrics = ToolbarButtonMetrics::standard(pal);
    let metrics = if action_btn_w + 0.5 < std_metrics.min_width {
        ToolbarButtonMetrics {
            icon_sz: std_metrics.icon_sz.min((action_btn_w - 6.0).max(11.0)),
            min_width: action_btn_w,
            height: action_btn_w,
            pad_left: 2.0,
            pad_right: 2.0,
            label_gap: 0.0,
            font_size: pal.m.font_sm,
        }
    } else {
        std_metrics
    };
    let sync_enabled = ctx.git_active && !modal_open && !ctx.git_network_in_flight;
    let busy_note = ctx.git_busy_note.or_else(|| {
        ctx.git_network_in_flight
            .then_some("Git network operation in progress")
    });
    let fetch_tip =
        format_git_sync_tooltip_with_note("Fetch", ActionId::GitFetch, ctx.keymap, busy_note);
    let pull_tip =
        format_git_sync_tooltip_with_note("Pull...", ActionId::GitPull, ctx.keymap, busy_note);
    let push_tip =
        format_git_sync_tooltip_with_note("Push...", ActionId::GitPush, ctx.keymap, busy_note);
    let mut refresh_clicked = false;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let btn = |ui: &mut Ui, icon: UiIcon, tooltip: &str, enabled: bool| {
            toolbar_icon_button(
                ui,
                &ToolbarButtonSpec {
                    icon,
                    icon_color: pal.text_primary,
                    label: None,
                    tooltip,
                    metrics,
                    enabled,
                },
                pal,
            )
        };
        if btn(ui, UiIcon::Refresh, refresh_tooltip, !modal_open) {
            refresh_clicked = true;
        }
        let (sr, _) = ui.allocate_exact_size(
            egui::vec2(1.0, (metrics.icon_sz + 2.0).round()),
            Sense::hover(),
        );
        ui.painter().line_segment(
            [
                Pos2::new(sr.center().x, sr.min.y),
                Pos2::new(sr.center().x, sr.max.y),
            ],
            Stroke::new(1.0_f32, pal.border_dark),
        );
        if btn(ui, UiIcon::PushUp, &push_tip, sync_enabled) {
            act.push_requested = true;
        }
        if btn(ui, UiIcon::PullDown, &pull_tip, sync_enabled) {
            act.pull_requested = true;
        }
        if btn(ui, UiIcon::FetchDown, &fetch_tip, sync_enabled) {
            act.fetch_requested = true;
        }
    });
    refresh_clicked
}

fn ref_badge_accent(kind: RefKind, pal: &ThemePalette) -> Color32 {
    match kind {
        RefKind::Head => pal.tab_underline,
        RefKind::LocalBranch => pal.vcs_added,
        RefKind::RemoteBranch => {
            if pal.is_high_contrast {
                Color32::from_rgb(0xB6, 0x9E, 0xFF)
            } else if pal.is_light {
                Color32::from_rgb(0x7E, 0x5B, 0xEF)
            } else {
                Color32::from_rgb(0xA6, 0x8E, 0xF5)
            }
        }
        RefKind::Tag => pal.warn_color,
    }
}

impl GitLogPaneState {
    /// Returns `true` when either the New Branch or New Tag modal window is currently open.
    pub(crate) fn has_open_modal(&self) -> bool {
        self.modal_new_branch_oid.is_some() || self.modal_new_tag_oid.is_some()
    }

    /// Opens an existing History sub-tab for `(rel_path, target_kind)` or creates a new one,
    /// activates it, bumps its generation, and returns its tab ID.
    pub(crate) fn open_or_focus_history_tab(
        &mut self,
        abs_path: PathBuf,
        rel_path: String,
        target_kind: HistoryTargetKind,
    ) -> u64 {
        if let Some(existing) = self
            .history_tabs
            .iter_mut()
            .find(|t| t.rel_path == rel_path && t.target_kind == target_kind)
        {
            existing.abs_path = abs_path;
            existing.bump_gen_and_mark_loading();
            let id = existing.id;
            self.active_tab = GitPaneTab::History(id);
            return id;
        }
        let id = self.next_history_tab_id.max(1);
        self.next_history_tab_id = id + 1;
        let tab = HistoryTabState::new(id, abs_path, rel_path, target_kind);
        self.history_tabs.push(tab);
        self.active_tab = GitPaneTab::History(id);
        id
    }

    /// Closes the History sub-tab matching `tab_id`, activating a neighbor or `Log`.
    pub(crate) fn close_history_tab(&mut self, tab_id: u64) {
        let Some(pos) = self.history_tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        self.history_tabs.remove(pos);
        if self.active_tab == GitPaneTab::History(tab_id) {
            if self.history_tabs.is_empty() {
                self.active_tab = GitPaneTab::Log;
            } else if pos > 0 {
                self.active_tab = GitPaneTab::History(self.history_tabs[pos - 1].id);
            } else {
                self.active_tab = GitPaneTab::History(self.history_tabs[0].id);
            }
        }
    }

    /// Looks up a History sub-tab by ID.
    pub(crate) fn history_tab(&self, tab_id: u64) -> Option<&HistoryTabState> {
        self.history_tabs.iter().find(|t| t.id == tab_id)
    }

    /// Looks up a mutable History sub-tab by ID.
    pub(crate) fn history_tab_mut(&mut self, tab_id: u64) -> Option<&mut HistoryTabState> {
        self.history_tabs.iter_mut().find(|t| t.id == tab_id)
    }

    /// Closes all History sub-tabs and restores `Log` as the active tab.
    pub(crate) fn clear_history_tabs(&mut self) {
        self.history_tabs.clear();
        self.active_tab = GitPaneTab::Log;
    }

    /// Renders the `Git` panel and returns any triggered actions.
    #[cfg(test)]
    pub(super) fn show(&mut self, ui: &mut Ui, focused: bool, pal: &ThemePalette) -> GitLogAction {
        static TEST_KEYMAP: std::sync::OnceLock<KeymapRegistry> = std::sync::OnceLock::new();
        let keymap = TEST_KEYMAP.get_or_init(|| {
            KeymapRegistry::from_preset(
                crag_core::KeymapPreset::Standard,
                &std::collections::HashMap::new(),
            )
        });
        self.show_with_ctx(
            ui,
            &GitLogPaneContext {
                focused,
                modal_open: false,
                git_active: true,
                git_network_in_flight: false,
                git_busy_note: None,
                keymap,
                pal,
            },
        )
    }

    /// Renders the `Git` panel, disabling sync actions while inactive/busy/modal and surrendering
    /// filter `TextEdit` focus while `modal_open`.
    pub(crate) fn show_with_ctx(
        &mut self,
        ui: &mut Ui,
        ctx: &GitLogPaneContext<'_>,
    ) -> GitLogAction {
        let focused = ctx.focused;
        let pal = ctx.pal;
        let mut act = GitLogAction::default();
        if self.has_open_modal() {
            crate::theme::mark_app_modal_open_this_pass(ui.ctx());
        }
        let modal_open = ctx.modal_open
            || self.has_open_modal()
            || crate::theme::background_blocked_by_modal(ui);

        if !self.history_tabs.is_empty() {
            self.render_sub_tab_strip(ui, focused, modal_open, pal);
        }

        if let GitPaneTab::History(tab_id) = self.active_tab {
            if self.history_tab(tab_id).is_some() {
                self.render_history_tab(ui, tab_id, ctx, modal_open, &mut act);
                self.render_ref_modals(ui.ctx(), pal, &mut act);
                return act;
            }
            self.active_tab = GitPaneTab::Log;
        }

        self.render_filter_toolbar(ui, ctx, modal_open, &mut act);

        if self.rows.is_empty() {
            self.meta_cache.sync_len(0);
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(
                            "No Git commits found (or not inside a Git repository).",
                        )
                        .size(pal.m.font_md)
                        .color(pal.text_muted),
                    );
                });
            self.render_ref_modals(ui.ctx(), pal, &mut act);
            return act;
        }

        clamp_selected_idx(self.rows.len(), &mut self.selected_idx);
        if focused
            && !ui.ctx().egui_wants_keyboard_input()
            && !modal_open
            && !crate::theme::any_overlay_menu_or_popup_open(ui.ctx())
        {
            ui.input(|i| {
                if i.key_pressed(egui::Key::ArrowDown) {
                    if let Some(oid) = step_selection(
                        &self.rows,
                        &mut self.selected_idx,
                        &mut self.selected_oid,
                        true,
                    ) {
                        self.nav_scroll_needed = true;
                        act.select_commit_oid = Some(oid);
                    }
                } else if i.key_pressed(egui::Key::ArrowUp) {
                    if let Some(oid) = step_selection(
                        &self.rows,
                        &mut self.selected_idx,
                        &mut self.selected_oid,
                        false,
                    ) {
                        self.nav_scroll_needed = true;
                        act.select_commit_oid = Some(oid);
                    }
                } else if crate::input::input_has_unmodified_enter(i, ctx.keymap)
                    || crate::input::input_matches_compare_files(i, ctx.keymap)
                {
                    if let (Some(row), Some((rel, _))) = (
                        self.rows.get(self.selected_idx),
                        self.selected_commit_files.first(),
                    ) {
                        act.open_commit_file_diff = Some((row.oid.clone(), rel.clone()));
                    }
                }
            });
        }

        // 2-column split inside Git Log: Left = Visual Commit Graph, Right = Commit Metadata & Changed Files
        let total_w = ui.available_width().max(300.0);
        let left_w = (total_w * 0.65).max(200.0);
        let right_w = (total_w - left_w - 1.0).max(120.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let split_h = ui.available_height().max(80.0);

            self.render_commit_graph_table(ui, left_w, focused, pal, &mut act);
            self.nav_scroll_needed = false;

            let (sep_r, _) = ui.allocate_exact_size(egui::vec2(1.0, split_h), Sense::hover());
            ui.painter().line_segment(
                [
                    Pos2::new(sep_r.min.x + 0.5, sep_r.min.y),
                    Pos2::new(sep_r.min.x + 0.5, sep_r.max.y),
                ],
                Stroke::new(1.0_f32, pal.border_dark),
            );

            self.render_commit_details(ui, right_w, pal, &mut act);
        });

        self.render_ref_modals(ui.ctx(), pal, &mut act);

        act
    }

    fn render_filter_toolbar(
        &mut self,
        ui: &mut Ui,
        ctx: &GitLogPaneContext<'_>,
        modal_open: bool,
        act: &mut GitLogAction,
    ) {
        let pal = ctx.pal;
        let panel_x = ui.max_rect().x_range();
        let pane_avail_h = ui.available_height();
        let tb_resp = egui::Frame::NONE
            .fill(Color32::TRANSPARENT)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                let total_inner_w = ui.available_width().max(96.0);
                ui.set_min_width(total_inner_w);
                let scale = pal.m.scale;
                let btn_w = pal.m.row_h.max((pal.m.icon_sz + 12.0).round());
                let row_h = toolbar_control_row_height(ui, btn_w, pal);
                let sm_font = FontId::proportional(pal.m.font_sm);
                let measure_w = |s: &str| {
                    ui.painter()
                        .layout_no_wrap(s.to_string(), sm_font.clone(), Color32::TRANSPARENT)
                        .size()
                        .x
                };
                let labels_w = [
                    measure_w("Search:"),
                    measure_w("Branch:"),
                    measure_w("User:"),
                    measure_w("Path:"),
                ];
                let layout =
                    compute_filter_toolbar_layout(total_inner_w, labels_w, btn_w, 16.0, scale);

                let text_id = ui.scope_id().with("git_log_filter_text");
                let author_id = ui.scope_id().with("git_log_filter_author");
                let path_id = ui.scope_id().with("git_log_filter_path");
                if modal_open {
                    ui.ctx().memory_mut(|m| {
                        for id in [text_id, author_id, path_id] {
                            if m.has_focus(id) {
                                m.surrender_focus(id);
                            }
                        }
                    });
                }

                let mut changed = false;
                let filter_text = &mut self.filter.text;
                let filter_branch = &mut self.filter.branch;
                let filter_author = &mut self.filter.author;
                let filter_path = &mut self.filter.path;
                let branch_list = &self.branch_list;
                let mut draw_search = |ui: &mut Ui, field_w: f32, changed: &mut bool| {
                    ui.label(
                        egui::RichText::new("Search:")
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(filter_text)
                                .id(text_id)
                                .interactive(!modal_open)
                                .font(FontId::proportional(pal.m.font_sm))
                                .margin(egui::Margin::symmetric(8, 5))
                                .desired_width(field_w)
                                .hint_text("Message or hash"),
                        )
                        .changed()
                    {
                        *changed = true;
                    }
                };
                let mut draw_branch = |ui: &mut Ui, field_w: f32, changed: &mut bool| {
                    ui.label(
                        egui::RichText::new("Branch:")
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                    );
                    let cur_br = filter_branch.clone().unwrap_or_else(|| "All".to_string());
                    render_bounded_branch_combo(
                        ui,
                        "git_log_branch",
                        &BranchComboSpec {
                            selected_full: &cur_br,
                            width: field_w,
                            row_h,
                            modal_open,
                        },
                        pal,
                        |ui| {
                            if menu_row(ui, Some(cur_br == "All"), "All", "", pal) {
                                *filter_branch = None;
                                *changed = true;
                                ui.close();
                            }
                            if !branch_list.is_empty() {
                                let menu_h = pal.m.row_h.round();
                                egui::ScrollArea::vertical()
                                    .id_salt("git_log_branch_menu_scroll")
                                    .max_height((260.0 * pal.m.scale).round())
                                    .show_rows(ui, menu_h, branch_list.len(), |ui, range| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        let end = range.end.min(branch_list.len());
                                        for b in &branch_list[range.start..end] {
                                            if menu_row(ui, Some(&cur_br == b), b, "", pal) {
                                                *filter_branch = Some(b.clone());
                                                *changed = true;
                                                ui.close();
                                            }
                                        }
                                    });
                            }
                        },
                    );
                };
                let mut draw_author = |ui: &mut Ui, field_w: f32, changed: &mut bool| {
                    ui.label(
                        egui::RichText::new("User:")
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(filter_author)
                                .id(author_id)
                                .interactive(!modal_open)
                                .font(FontId::proportional(pal.m.font_sm))
                                .margin(egui::Margin::symmetric(8, 5))
                                .desired_width(field_w)
                                .hint_text("Author"),
                        )
                        .changed()
                    {
                        *changed = true;
                    }
                };
                let mut draw_path = |ui: &mut Ui, field_w: f32, changed: &mut bool| {
                    ui.label(
                        egui::RichText::new("Path:")
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(filter_path)
                                .id(path_id)
                                .interactive(!modal_open)
                                .font(FontId::proportional(pal.m.font_sm))
                                .margin(egui::Margin::symmetric(8, 5))
                                .desired_width(field_w)
                                .hint_text("Filter path"),
                        )
                        .changed()
                    {
                        *changed = true;
                    }
                };
                let alloc_clipped_row =
                    |ui: &mut Ui,
                     salt: &str,
                     row_w: f32,
                     item_spacing: f32,
                     h: f32,
                     body: &mut dyn FnMut(&mut Ui)| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(row_w, h), Sense::hover());
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .id_salt(salt)
                                .max_rect(r)
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        );
                        child.set_clip_rect(r.intersect(ui.clip_rect()));
                        child.set_max_width(r.width());
                        child.spacing_mut().item_spacing.x = item_spacing;
                        body(&mut child);
                    };

                if layout.single_field_rows {
                    let (act_rect, _) = ui.allocate_exact_size(
                        egui::vec2(total_inner_w, layout.action_btn_w),
                        Sense::hover(),
                    );
                    let mut right_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt("git_log_tb_row1_right")
                            .max_rect(act_rect)
                            .layout(egui::Layout::right_to_left(egui::Align::Center)),
                    );
                    right_ui.set_clip_rect(act_rect.intersect(ui.clip_rect()));
                    if render_toolbar_actions(
                        &mut right_ui,
                        ctx,
                        modal_open,
                        "Refresh Git Log",
                        layout.action_btn_w,
                        act,
                    ) {
                        act.refresh_graph = true;
                    }
                    ui.add_space(4.0);
                    let mut draw_four_rows =
                        |ui: &mut Ui, row_w: f32, rl: model::FilterToolbarLayout| {
                            let mut draw_se =
                                |u: &mut Ui| draw_search(u, rl.search_w, &mut changed);
                            alloc_clipped_row(
                                ui,
                                "git_log_tb_r_search",
                                row_w,
                                rl.item_spacing,
                                row_h,
                                &mut draw_se,
                            );
                            ui.add_space(4.0);
                            let mut draw_br =
                                |u: &mut Ui| draw_branch(u, rl.branch_w, &mut changed);
                            alloc_clipped_row(
                                ui,
                                "git_log_tb_r_branch",
                                row_w,
                                rl.item_spacing,
                                row_h,
                                &mut draw_br,
                            );
                            ui.add_space(4.0);
                            let mut draw_au =
                                |u: &mut Ui| draw_author(u, rl.author_w, &mut changed);
                            alloc_clipped_row(
                                ui,
                                "git_log_tb_r_author",
                                row_w,
                                rl.item_spacing,
                                row_h,
                                &mut draw_au,
                            );
                            ui.add_space(4.0);
                            let mut draw_pa = |u: &mut Ui| draw_path(u, rl.path_w, &mut changed);
                            alloc_clipped_row(
                                ui,
                                "git_log_tb_r_path",
                                row_w,
                                rl.item_spacing,
                                row_h,
                                &mut draw_pa,
                            );
                        };
                    if let Some(max_h) = compute_narrow_filter_scroll_max_height(
                        pane_avail_h,
                        layout.action_btn_w,
                        row_h,
                    ) {
                        egui::ScrollArea::vertical()
                            .id_salt("git_log_narrow_filters_scroll")
                            .animated(false)
                            .max_height(max_h)
                            .show(ui, |ui| {
                                let scroll_w = ui.available_width().max(64.0);
                                let row_layout = compute_filter_toolbar_layout(
                                    scroll_w, labels_w, btn_w, 16.0, scale,
                                );
                                draw_four_rows(ui, scroll_w, row_layout);
                            });
                    } else {
                        draw_four_rows(ui, total_inner_w, layout);
                    }
                } else {
                    let (left_rect, right_rect) = if layout.stack_actions_row {
                        let (act_rect, _) = ui.allocate_exact_size(
                            egui::vec2(total_inner_w, layout.action_btn_w),
                            Sense::hover(),
                        );
                        ui.add_space(4.0);
                        let (r1, _) = ui
                            .allocate_exact_size(egui::vec2(total_inner_w, row_h), Sense::hover());
                        (r1, act_rect)
                    } else {
                        let (row1_rect, _) = ui
                            .allocate_exact_size(egui::vec2(total_inner_w, row_h), Sense::hover());
                        let left_max_x =
                            (row1_rect.max.x - layout.action_reserve).max(row1_rect.min.x);
                        let l = Rect::from_min_max(
                            row1_rect.min,
                            Pos2::new(left_max_x, row1_rect.max.y),
                        );
                        let right_min_x = (row1_rect.max.x - layout.action_w).max(row1_rect.min.x);
                        let r = Rect::from_min_max(
                            Pos2::new(right_min_x, row1_rect.min.y),
                            row1_rect.max,
                        );
                        (l, r)
                    };

                    let mut left_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt("git_log_tb_row1_left")
                            .max_rect(left_rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    left_ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                    left_ui.set_max_width(left_rect.width());
                    left_ui.spacing_mut().item_spacing.x = layout.item_spacing;
                    draw_search(&mut left_ui, layout.search_w, &mut changed);
                    left_ui.add_space(layout.group_gap);
                    draw_branch(&mut left_ui, layout.branch_w, &mut changed);
                    if !layout.two_row {
                        left_ui.add_space(layout.group_gap);
                        draw_author(&mut left_ui, layout.author_w, &mut changed);
                        left_ui.add_space(layout.group_gap);
                        draw_path(&mut left_ui, layout.path_w, &mut changed);
                    }

                    let mut right_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt("git_log_tb_row1_right")
                            .max_rect(right_rect)
                            .layout(egui::Layout::right_to_left(egui::Align::Center)),
                    );
                    right_ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
                    if render_toolbar_actions(
                        &mut right_ui,
                        ctx,
                        modal_open,
                        "Refresh Git Log",
                        layout.action_btn_w,
                        act,
                    ) {
                        act.refresh_graph = true;
                    }

                    if layout.two_row {
                        ui.add_space(4.0);
                        let mut draw_r2 = |u: &mut Ui| {
                            draw_author(u, layout.author_w, &mut changed);
                            u.add_space(layout.group_gap);
                            draw_path(u, layout.path_w, &mut changed);
                        };
                        alloc_clipped_row(
                            ui,
                            "git_log_tb_row2",
                            total_inner_w,
                            layout.item_spacing,
                            row_h,
                            &mut draw_r2,
                        );
                    }
                }

                if changed {
                    act.filter_changed = true;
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

    fn render_commit_graph_table(
        &mut self,
        ui: &mut Ui,
        left_w: f32,
        focused: bool,
        pal: &ThemePalette,
        act: &mut GitLogAction,
    ) {
        self.meta_cache.sync_len(self.rows.len());
        let total_rows = self.rows.len();
        let row_h = (pal.m.row_h + 4.0).round();
        let lane_spacing = (14.0 * pal.m.scale).round();
        let nav_scroll_needed = self.nav_scroll_needed;
        let modal_open = self.has_open_modal() || crate::theme::app_modal_open_this_pass(ui.ctx());
        let hash_col_w = Self::measure_hash_col_width(ui, pal);

        ui.vertical(|ui| {
            ui.set_width(left_w);
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(0, 6))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::ScrollArea::vertical()
                        .id_salt("git_graph_scroll")
                        .auto_shrink([false, false])
                        .show_rows(ui, row_h, total_rows, |ui, row_range| {
                            if nav_scroll_needed && !row_range.contains(&self.selected_idx) {
                                let origin_y = ui.cursor().min.y - (row_range.start as f32) * row_h;
                                let target_rect = Rect::from_min_size(
                                    Pos2::new(
                                        ui.cursor().min.x,
                                        origin_y + (self.selected_idx as f32) * row_h,
                                    ),
                                    egui::vec2(left_w, row_h),
                                );
                                ui.scroll_to_rect(target_rect, None);
                            }

                            let end = row_range.end.min(self.rows.len());
                            for idx in row_range.start..end {
                                let is_sel = self.selected_idx == idx;
                                let (rect, resp) = ui
                                    .allocate_exact_size(egui::vec2(left_w, row_h), Sense::click());
                                if is_sel && nav_scroll_needed {
                                    resp.scroll_to_me(None);
                                }
                                paint_list_row_bg(
                                    ui.painter(),
                                    rect,
                                    egui::vec2(8.0, 1.5),
                                    is_sel,
                                    focused,
                                    resp.hovered(),
                                    pal,
                                );

                                let prev_row = idx.checked_sub(1).and_then(|p| self.rows.get(p));
                                let row = &self.rows[idx];
                                Self::paint_graph_lanes(ui, prev_row, row, rect, lane_spacing, pal);

                                let meta_txt = self.meta_cache.meta_for(idx, row);
                                let short_hash = display_short_oid(row);
                                let (content_max_x, hash_rect) = Self::paint_row_meta_and_hash(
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
                                let cur_x = Self::paint_ref_badges(
                                    ui,
                                    row,
                                    rect,
                                    lane_spacing,
                                    content_max_x,
                                    is_sel,
                                    pal,
                                );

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
                                        &row.summary,
                                        sum_font,
                                        pal.row_fg(is_sel, focused, pal.text_primary),
                                    );
                                }

                                let oid_clone = row.oid.clone();
                                let short_clone = row.short_oid.clone();
                                let message_clone = row.message.clone();
                                if !modal_open
                                    && (resp.clicked() || (resp.secondary_clicked() && !is_sel))
                                {
                                    self.selected_idx = idx;
                                    self.selected_oid = Some(oid_clone.clone());
                                    act.select_commit_oid = Some(oid_clone.clone());
                                }

                                let resp = Self::attach_hash_hover_tooltip(
                                    ui, resp, hash_rect, &oid_clone, modal_open,
                                );
                                resp.context_menu(|ui| {
                                    if modal_open {
                                        ui.close();
                                        return;
                                    }
                                    if menu_row(ui, None, "Checkout Revision", "", pal) {
                                        act.checkout_revision = Some(oid_clone.clone());
                                        ui.close();
                                    }
                                    if menu_row(ui, None, "New Branch from Commit...", "", pal) {
                                        self.modal_new_branch_oid = Some(oid_clone.clone());
                                        self.modal_input.clear();
                                        ui.close();
                                    }
                                    if menu_row(ui, None, "New Tag...", "", pal) {
                                        self.modal_new_tag_oid = Some(oid_clone.clone());
                                        self.modal_input.clear();
                                        ui.close();
                                    }
                                    menu_separator(ui, pal);
                                    if menu_row(ui, None, "Cherry-Pick", "", pal) {
                                        act.cherry_pick = Some(oid_clone.clone());
                                        ui.close();
                                    }
                                    if menu_row(ui, None, "Revert Commit", "", pal) {
                                        act.revert_commit = Some(oid_clone.clone());
                                        ui.close();
                                    }
                                    menu_submenu(
                                        ui,
                                        "Reset Current Branch to Here...",
                                        pal,
                                        |ui| {
                                            if menu_row(
                                                ui,
                                                None,
                                                "Soft (keep staged & working)",
                                                "",
                                                pal,
                                            ) {
                                                act.reset_to =
                                                    Some((oid_clone.clone(), GitResetMode::Soft));
                                                ui.close();
                                            }
                                            if menu_row(
                                                ui,
                                                None,
                                                "Mixed (keep working changes)",
                                                "",
                                                pal,
                                            ) {
                                                act.reset_to =
                                                    Some((oid_clone.clone(), GitResetMode::Mixed));
                                                ui.close();
                                            }
                                            if menu_row(
                                                ui,
                                                None,
                                                "Hard (discard all local changes)",
                                                "",
                                                pal,
                                            ) {
                                                act.reset_to =
                                                    Some((oid_clone.clone(), GitResetMode::Hard));
                                                ui.close();
                                            }
                                        },
                                    );
                                    menu_separator(ui, pal);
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
    }

    pub(super) fn measure_hash_col_width(ui: &Ui, pal: &ThemePalette) -> f32 {
        ui.painter()
            .layout_no_wrap(
                "0000000".to_string(),
                FontId::monospace(pal.m.font_xs),
                Color32::TRANSPARENT,
            )
            .size()
            .x
            .ceil()
    }

    pub(super) fn paint_row_meta_and_hash(
        ui: &Ui,
        rect: Rect,
        spec: CommitRowRightMeta<'_>,
        pal: &ThemePalette,
    ) -> (f32, Option<Rect>) {
        let muted = pal.row_muted_fg(spec.is_sel, spec.focused);
        let meta_galley = ui.painter().layout_no_wrap(
            spec.meta_txt.to_string(),
            FontId::proportional(pal.m.font_xs),
            muted,
        );
        let cols = compute_commit_row_columns(
            rect.min.x,
            rect.max.x,
            meta_galley.size().x,
            spec.hash_col_w,
        );
        let mid_y = rect.center().y;
        let row_clip = rect.intersect(ui.clip_rect());

        if let Some((meta_min_x, _)) = cols.meta_x {
            ui.painter().with_clip_rect(row_clip).galley(
                Pos2::new(meta_min_x, (mid_y - meta_galley.size().y * 0.5).round()),
                meta_galley,
                Color32::TRANSPARENT,
            );
        }

        let hash_rect = cols.hash_x.map(|(hash_min_x, hash_max_x)| {
            let hr = Rect::from_min_max(
                Pos2::new(hash_min_x, rect.min.y),
                Pos2::new(hash_max_x, rect.max.y),
            );
            if !spec.short_hash.is_empty() {
                let hash_galley = ui.painter().layout_no_wrap(
                    spec.short_hash.to_string(),
                    FontId::monospace(pal.m.font_xs),
                    muted,
                );
                let hash_clip = hr.intersect(ui.clip_rect());
                ui.painter().with_clip_rect(hash_clip).galley(
                    Pos2::new(hash_min_x, (mid_y - hash_galley.size().y * 0.5).round()),
                    hash_galley,
                    Color32::TRANSPARENT,
                );
            }
            hr
        });

        (cols.content_max_x, hash_rect)
    }

    pub(super) fn attach_hash_hover_tooltip(
        ui: &Ui,
        resp: egui::Response,
        hash_rect: Option<Rect>,
        full_oid: &str,
        modal_open: bool,
    ) -> egui::Response {
        let Some(hr) = hash_rect else {
            return resp;
        };
        if modal_open
            || full_oid.is_empty()
            || !resp.hovered()
            || crate::theme::any_overlay_menu_or_popup_open(ui.ctx())
        {
            return resp;
        }
        let pointer_in_hash = ui
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|pos| hr.contains(pos));
        if pointer_in_hash {
            resp.on_hover_text_at_pointer(full_oid)
        } else {
            resp
        }
    }

    pub(super) fn paint_graph_lanes(
        ui: &Ui,
        prev_row: Option<&CommitGraphRow>,
        row: &CommitGraphRow,
        rect: Rect,
        lane_spacing: f32,
        pal: &ThemePalette,
    ) {
        let graph_x0 = rect.min.x + 16.0;
        let mid_y = rect.center().y;
        if !row_has_straight_dot_edge(row) {
            if let Some(prev_color_idx) = prev_incoming_edge_color(prev_row, row.lane) {
                let x_dot = graph_x0 + row.lane as f32 * lane_spacing;
                let prev_col = ThemePalette::graph_lane_color(prev_color_idx);
                ui.painter().line_segment(
                    [Pos2::new(x_dot, rect.min.y), Pos2::new(x_dot, mid_y)],
                    Stroke::new(1.8_f32, prev_col),
                );
            }
        }
        for e in &row.edges {
            let x_from = graph_x0 + e.from_lane as f32 * lane_spacing;
            let x_to = graph_x0 + e.to_lane as f32 * lane_spacing;
            let col = ThemePalette::graph_lane_color(e.color_idx);
            if e.from_lane == e.to_lane {
                let y_start = if prev_lane_has_incoming_edge(prev_row, e.from_lane) {
                    rect.min.y
                } else {
                    mid_y
                };
                ui.painter().line_segment(
                    [Pos2::new(x_from, y_start), Pos2::new(x_to, rect.max.y)],
                    Stroke::new(1.8_f32, col),
                );
            } else {
                let bez = egui::epaint::CubicBezierShape::from_points_stroke(
                    [
                        Pos2::new(x_from, mid_y),
                        Pos2::new(x_from, rect.max.y),
                        Pos2::new(x_to, mid_y),
                        Pos2::new(x_to, rect.max.y),
                    ],
                    false,
                    Color32::TRANSPARENT,
                    Stroke::new(1.6_f32, col),
                );
                ui.painter().add(bez);
            }
        }
        let dot_x = graph_x0 + row.lane as f32 * lane_spacing;
        let dot_col = ThemePalette::graph_lane_color(row.color_idx);
        ui.painter()
            .circle_filled(Pos2::new(dot_x, mid_y), 3.8, dot_col);
        ui.painter().circle_stroke(
            Pos2::new(dot_x, mid_y),
            3.8,
            Stroke::new(1.0_f32, pal.editor_bg),
        );
    }

    pub(super) fn paint_ref_badges(
        ui: &Ui,
        row: &CommitGraphRow,
        rect: Rect,
        lane_spacing: f32,
        max_x: f32,
        is_sel: bool,
        pal: &ThemePalette,
    ) -> f32 {
        let graph_x0 = rect.min.x + 16.0;
        let mid_y = rect.center().y;
        let row_h = rect.height();
        let mut cur_x = graph_x0 + ((row.max_lanes.clamp(1, 6) - 1) as f32 * lane_spacing) + 12.0;
        if row.refs.is_empty() || cur_x >= max_x {
            return cur_x.min(max_x);
        }
        let hard_clip = Rect::from_min_max(rect.min, Pos2::new(max_x.max(rect.min.x), rect.max.y))
            .intersect(ui.clip_rect());
        let badge_painter = ui.painter().with_clip_rect(hard_clip);
        let mut painted_any = false;

        for (b_idx, badge) in row.refs.iter().enumerate() {
            let avail = max_x - cur_x;
            if avail < 24.0 {
                break;
            }
            let accent = ref_badge_accent(badge.kind, pal);
            if pal.is_high_contrast {
                let fg = ThemePalette::contrast_fg_on(accent);
                let g = badge_painter.layout_no_wrap(
                    badge.name.clone(),
                    FontId::proportional(pal.m.font_xs),
                    fg,
                );
                let bh = (g.size().y + 4.0).clamp(18.0, (row_h - 6.0).max(18.0));
                let natural_w = g.size().x + 14.0;
                if natural_w > avail && b_idx > 0 {
                    let rem = row.refs.len() - b_idx;
                    let more_g = badge_painter.layout_no_wrap(
                        format!("+{rem}"),
                        FontId::proportional(pal.m.font_xs),
                        pal.text_bright,
                    );
                    let more_w = more_g.size().x + 10.0;
                    if more_w <= avail {
                        let mr = Rect::from_min_size(
                            Pos2::new(cur_x, mid_y - bh * 0.5),
                            egui::vec2(more_w, bh),
                        );
                        badge_painter.rect_filled(mr, CornerRadius::same(3), pal.chip_bg);
                        badge_painter.rect_stroke(
                            mr,
                            CornerRadius::same(3),
                            Stroke::new(1.0_f32, pal.chip_border),
                            egui::StrokeKind::Inside,
                        );
                        badge_painter.galley(
                            Pos2::new(
                                mr.min.x + 5.0,
                                (mr.center().y - more_g.size().y * 0.5).round(),
                            ),
                            more_g,
                            Color32::TRANSPARENT,
                        );
                        cur_x = mr.max.x + 4.0;
                    }
                    break;
                }
                let bw = natural_w.min(avail);
                let g = if natural_w > avail {
                    layout_single_line_ellipsized(
                        &badge_painter,
                        &badge.name,
                        FontId::proportional(pal.m.font_xs),
                        fg,
                        (bw - 12.0).max(1.0),
                    )
                } else {
                    g
                };
                let br =
                    Rect::from_min_size(Pos2::new(cur_x, mid_y - bh * 0.5), egui::vec2(bw, bh));
                badge_painter.rect_filled(br, CornerRadius::same(3), accent);
                if is_sel {
                    badge_painter.rect_stroke(
                        br,
                        CornerRadius::same(3),
                        Stroke::new(1.0_f32, Color32::WHITE),
                        egui::StrokeKind::Inside,
                    );
                }
                let text_clip = Rect::from_min_max(
                    Pos2::new(br.min.x + 5.0, br.min.y),
                    Pos2::new((br.max.x - 5.0).max(br.min.x + 5.0), br.max.y),
                )
                .intersect(hard_clip);
                badge_painter.with_clip_rect(text_clip).galley(
                    Pos2::new(br.min.x + 7.0, (br.center().y - g.size().y * 0.5).round()),
                    g,
                    Color32::TRANSPARENT,
                );
                cur_x = br.max.x + 4.0;
                painted_any = true;
                if natural_w > avail {
                    break;
                }
            } else {
                // Quiet bordered chip with a crisp 6px colored status dot
                let g = badge_painter.layout_no_wrap(
                    badge.name.clone(),
                    font_ui_medium(pal.m.font_xs),
                    pal.text_primary,
                );
                let dot_r = 2.8_f32;
                let bh = (g.size().y + 6.0).clamp(20.0, (row_h - 8.0).max(20.0));
                let natural_w = 8.0 + dot_r * 2.0 + 6.0 + g.size().x + 8.0;
                if natural_w > avail && b_idx > 0 {
                    let rem = row.refs.len() - b_idx;
                    let more_g = badge_painter.layout_no_wrap(
                        format!("+{rem}"),
                        font_ui_medium(pal.m.font_xs),
                        pal.text_muted,
                    );
                    let more_w = more_g.size().x + 12.0;
                    if more_w <= avail {
                        let mr = Rect::from_min_size(
                            Pos2::new(cur_x, (mid_y - bh * 0.5).round()),
                            egui::vec2(more_w, bh),
                        );
                        badge_painter.rect_filled(mr, CornerRadius::same(5), pal.chip_bg);
                        badge_painter.rect_stroke(
                            mr,
                            CornerRadius::same(5),
                            Stroke::new(1.0_f32, pal.chip_border),
                            egui::StrokeKind::Inside,
                        );
                        badge_painter.galley(
                            Pos2::new(
                                mr.min.x + 6.0,
                                (mr.center().y - more_g.size().y * 0.5).round(),
                            ),
                            more_g,
                            Color32::TRANSPARENT,
                        );
                        cur_x = mr.max.x + 6.0;
                    }
                    break;
                }
                let bw = natural_w.min(avail);
                let g = if natural_w > avail {
                    layout_single_line_ellipsized(
                        &badge_painter,
                        &badge.name,
                        font_ui_medium(pal.m.font_xs),
                        pal.text_primary,
                        (bw - (8.0 + dot_r * 2.0 + 12.0)).max(1.0),
                    )
                } else {
                    g
                };
                let br = Rect::from_min_size(
                    Pos2::new(cur_x, (mid_y - bh * 0.5).round()),
                    egui::vec2(bw, bh),
                );
                badge_painter.rect_filled(br, CornerRadius::same(5), pal.chip_bg);
                badge_painter.rect_stroke(
                    br,
                    CornerRadius::same(5),
                    Stroke::new(1.0_f32, pal.chip_border),
                    egui::StrokeKind::Inside,
                );
                badge_painter.circle_filled(
                    Pos2::new(br.min.x + 8.0 + dot_r, br.center().y),
                    dot_r,
                    accent,
                );
                let text_x = br.min.x + 8.0 + dot_r * 2.0 + 6.0;
                let text_clip = Rect::from_min_max(
                    Pos2::new(text_x, br.min.y),
                    Pos2::new((br.max.x - 6.0).max(text_x), br.max.y),
                )
                .intersect(hard_clip);
                badge_painter.with_clip_rect(text_clip).galley(
                    Pos2::new(text_x, (br.center().y - g.size().y * 0.5).round()),
                    g,
                    Color32::TRANSPARENT,
                );
                cur_x = br.max.x + 6.0;
                painted_any = true;
                if natural_w > avail {
                    break;
                }
            }
        }
        if painted_any {
            cur_x = (cur_x + 6.0).min(max_x);
        }
        cur_x.min(max_x)
    }

    fn render_commit_details(
        &self,
        ui: &mut Ui,
        right_w: f32,
        pal: &ThemePalette,
        act: &mut GitLogAction,
    ) {
        ui.vertical(|ui| {
            ui.set_width(right_w);
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some(sel) = self.rows.get(self.selected_idx) {
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        ui.label(
                            egui::RichText::new(&sel.summary)
                                .font(font_ui_medium(pal.m.font_md))
                                .color(pal.text_bright),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} · {} <{}>",
                                sel.short_oid, sel.author, sel.email
                            ))
                            .color(pal.text_muted)
                            .size(pal.m.font_sm),
                        );
                        let body = commit_body(&sel.message);
                        if !body.is_empty() {
                            egui::ScrollArea::vertical()
                                .id_salt(("git_commit_body_scroll", &sel.oid))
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

                let (div_r, _) = ui.allocate_exact_size(egui::vec2(right_w, 1.0), Sense::hover());
                ui.painter().line_segment(
                    [
                        Pos2::new(div_r.min.x, div_r.min.y + 0.5),
                        Pos2::new(div_r.max.x, div_r.min.y + 0.5),
                    ],
                    Stroke::new(1.0_f32, pal.border_dark),
                );

                let hdr_h = (30.0 * pal.m.scale).round();
                let (hdr_r, _) = ui.allocate_exact_size(egui::vec2(right_w, hdr_h), Sense::hover());
                let files_hdr = if sel.parents.len() > 1 {
                    format!(
                        "Changed Files vs 1st parent ({})",
                        self.selected_commit_files.len()
                    )
                } else {
                    format!("Changed Files ({})", self.selected_commit_files.len())
                };
                ui.painter().text(
                    Pos2::new(hdr_r.min.x + 16.0, hdr_r.center().y),
                    egui::Align2::LEFT_CENTER,
                    files_hdr,
                    FontId::proportional(pal.m.font_sm),
                    pal.text_muted,
                );

                let file_count = self.selected_commit_files.len();
                egui::ScrollArea::vertical()
                    .id_salt("git_commit_files_scroll")
                    .auto_shrink([false, false])
                    .show_rows(ui, pal.m.row_h, file_count, |ui, row_range| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let end = row_range.end.min(file_count);
                        for (rel, st) in &self.selected_commit_files[row_range.start..end] {
                            let (fr, resp) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width().max(100.0), pal.m.row_h),
                                Sense::click(),
                            );
                            paint_list_row_bg(
                                ui.painter(),
                                fr,
                                egui::vec2(8.0, 1.0),
                                false,
                                false,
                                resp.hovered(),
                                pal,
                            );
                            let lang = LanguageId::detect(Some(Path::new(rel)), "");
                            let ic_c =
                                Pos2::new(fr.min.x + 16.0 + pal.m.icon_sz * 0.5, fr.center().y);
                            paint_file_or_image_icon(
                                ui.painter(),
                                ic_c,
                                (pal.m.icon_sz - 1.0).max(13.0),
                                Some(Path::new(rel)),
                                lang,
                                pal,
                            );
                            let tx = ic_c.x + pal.m.icon_sz * 0.5 + 8.0;
                            let clip_r = Rect::from_min_max(
                                Pos2::new(tx, fr.min.y),
                                Pos2::new((fr.max.x - 14.0).max(tx + 12.0), fr.max.y),
                            )
                            .intersect(ui.clip_rect());
                            ui.painter().with_clip_rect(clip_r).text(
                                Pos2::new(tx, fr.center().y),
                                egui::Align2::LEFT_CENTER,
                                rel,
                                FontId::proportional(pal.m.font_sm),
                                pal.vcs_color(*st),
                            );
                            let modal_open = self.has_open_modal()
                                || crate::theme::app_modal_open_this_pass(ui.ctx());
                            if !modal_open && (resp.clicked() || resp.double_clicked()) {
                                act.open_commit_file_diff = Some((sel.oid.clone(), rel.clone()));
                            }
                            render_commit_file_context_menu(
                                &resp,
                                &CommitFileMenuSpec {
                                    oid: &sel.oid,
                                    rel,
                                    status: *st,
                                    modal_open,
                                },
                                pal,
                                |a| a.open_commit_file_diff = Some((sel.oid.clone(), rel.clone())),
                                act,
                            );
                        }
                    });
            }
        });
    }

    /// Resets the one-shot input focus latch for an active ref modal (used when suspended behind
    /// a blocking confirmation modal so resuming re-focuses the input field once).
    pub(crate) fn reset_ref_modal_focus(&mut self) {
        self.ref_modal_focused_id = None;
    }

    /// Renders any active ref creation modal even when the Git panel itself is hidden, preventing
    /// an orphaned modal from deadlocking `any_modal_open()`.
    pub(crate) fn render_ref_modals_standalone(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
    ) -> GitLogAction {
        let mut act = GitLogAction::default();
        self.render_ref_modals(ctx, pal, &mut act);
        act
    }

    fn render_ref_modals(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        act: &mut GitLogAction,
    ) {
        if self.modal_new_branch_oid.is_none() && self.modal_new_tag_oid.is_none() {
            self.ref_modal_focused_id = None;
            return;
        }
        if let Some(oid) = self.modal_new_branch_oid.clone() {
            let spec = RefModalSpec {
                id_salt: "git_log_new_branch_modal",
                window_title: "Create New Branch",
                subtitle_prefix: "Base commit",
                hint_text: "Branch name",
                confirm_label: "Create & Checkout",
            };
            if let Some(confirmed) = self.render_single_ref_modal(ctx, &oid, &spec, pal) {
                if let Some(name) = confirmed {
                    act.create_branch_at = Some((name, oid));
                }
                self.modal_new_branch_oid = None;
                self.ref_modal_focused_id = None;
                crate::theme::clear_egui_focus(ctx);
                ctx.request_repaint();
            }
        }
        if let Some(oid) = self.modal_new_tag_oid.clone() {
            let spec = RefModalSpec {
                id_salt: "git_log_new_tag_modal",
                window_title: "Create Tag",
                subtitle_prefix: "Target commit",
                hint_text: "Tag name",
                confirm_label: "Create Tag",
            };
            if let Some(confirmed) = self.render_single_ref_modal(ctx, &oid, &spec, pal) {
                if let Some(name) = confirmed {
                    act.create_tag_at = Some((name, oid));
                }
                self.modal_new_tag_oid = None;
                self.ref_modal_focused_id = None;
                crate::theme::clear_egui_focus(ctx);
                ctx.request_repaint();
            }
        }
    }

    /// Renders a single-input ref modal using [`ModalDialog`]. Returns `None` while still open,
    /// `Some(None)` if cancelled, or `Some(Some(trimmed_name))` if confirmed.
    fn render_single_ref_modal(
        &mut self,
        ctx: &egui::Context,
        oid: &str,
        spec: &RefModalSpec,
        pal: &ThemePalette,
    ) -> Option<Option<String>> {
        let focus_input = self.ref_modal_focused_id != Some(spec.id_salt);
        self.ref_modal_focused_id = Some(spec.id_salt);
        let outcome =
            ModalDialog::new(spec.id_salt, spec.window_title, 320.0).show(ctx, pal, |ui| {
                let short = short_oid(oid);
                ui.label(
                    egui::RichText::new(format!("{}: {short}", spec.subtitle_prefix))
                        .size(pal.m.font_sm)
                        .color(pal.text_muted),
                );
                ui.add_space(6.0);
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.modal_input)
                        .font(FontId::proportional(pal.m.font_md))
                        .desired_width(ui.available_width())
                        .hint_text(spec.hint_text),
                );
                if focus_input {
                    r.request_focus();
                }
                let enter = ui.input(|i| {
                    i.key_pressed(egui::Key::Enter) && !i.key_pressed(egui::Key::Escape)
                });
                let submit_via_enter = enter && (focus_input || r.has_focus() || r.lost_focus());
                paint_modal_footer(ui, |ui| {
                    let cancel_clicked = dialog_button(ui, "Cancel", false, pal).clicked();
                    let confirm_clicked =
                        dialog_button(ui, spec.confirm_label, true, pal).clicked();
                    if cancel_clicked {
                        Some(None)
                    } else if confirm_clicked || submit_via_enter {
                        let trimmed = self.modal_input.trim();
                        if trimmed.is_empty() {
                            if submit_via_enter {
                                r.request_focus();
                            }
                            None
                        } else {
                            Some(Some(trimmed.to_string()))
                        }
                    } else {
                        None
                    }
                })
            });
        if outcome.dismissed {
            Some(None)
        } else {
            outcome.inner.flatten()
        }
    }
}
