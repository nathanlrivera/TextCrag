//! Search All (`Ctrl+T` / `Ctrl+E`), Go to File (`Ctrl+P` / `Ctrl+Shift+N`),
//! Go to Line (`Ctrl+G` / `:line:col`), and Command Palette (`Ctrl+Shift+A`) with subword-initial matching,
//! `:line:col` suffix jumping, and inline vector toggle switches.

mod index;

use self::index::{CachedSearchResults, SearchAllIndex};
use crate::popups::code_popups::clicked_outside_window;
use crate::theme::{
    font_ui_medium, paint_list_row_bg, paint_modal_scrim, paint_shortcut_keycaps, ThemePalette,
};
use crate::widgets::icons::{icon_button, paint_file_or_image_icon, paint_icon, UiIcon};
use crag_core::{ActionId, AppConfig, KeymapPreset, KeymapRegistry, ThemeKind};
use crag_syntax::{LanguageId, WorkspaceIndex};
use egui::{Color32, CornerRadius, FontId, Key, Margin, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::path::{Path, PathBuf};

pub(crate) struct SearchAllContext<'a> {
    pub(crate) index: &'a WorkspaceIndex,
    pub(crate) recent_files: &'a [PathBuf],
    pub(crate) project_root: Option<&'a Path>,
    pub(crate) keymap: &'a KeymapRegistry,
    pub(crate) cfg: &'a AppConfig,
    pub(crate) pal: &'a ThemePalette,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchAllTab {
    All,
    Files,
    Actions,
}

impl SearchAllTab {
    pub(crate) fn label(self) -> &'static str {
        match self {
            SearchAllTab::All => "All",
            SearchAllTab::Files => "Files",
            SearchAllTab::Actions => "Actions",
        }
    }

    pub(crate) fn all() -> &'static [SearchAllTab] {
        use SearchAllTab::*;
        &[All, Files, Actions]
    }
}

#[derive(Debug, Clone)]
pub(crate) enum SearchResultItem {
    File {
        path: PathBuf,
        display: String,
        sub: String,
        line: Option<usize>,
        col: Option<usize>,
    },
    GotoLine {
        line_0: usize,
        col_0: usize,
        display: String,
    },
    Action {
        id: ActionId,
        display: String,
        shortcut: String,
        category: &'static str,
        toggle_state: Option<bool>,
    },
    SetTheme {
        theme: ThemeKind,
        display: String,
        active: bool,
    },
    SetKeymap {
        preset: KeymapPreset,
        display: String,
        active: bool,
    },
}

#[derive(Debug)]
pub(crate) struct SearchAllState {
    pub(crate) open: bool,
    pub(crate) tab: SearchAllTab,
    pub(crate) query: String,
    pub(crate) selected: usize,
    pub(crate) focus_input: bool,
    was_open: bool,
    cached_results: Option<CachedSearchResults>,
}

impl Default for SearchAllState {
    fn default() -> Self {
        Self {
            open: false,
            tab: SearchAllTab::All,
            query: String::new(),
            selected: 0,
            focus_input: false,
            was_open: false,
            cached_results: None,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct SearchAllOutcome {
    pub(crate) open_file: Option<(PathBuf, Option<usize>, Option<usize>)>,
    pub(crate) goto_line: Option<(usize, usize)>,
    pub(crate) run_action: Option<ActionId>,
    pub(crate) set_theme: Option<ThemeKind>,
    pub(crate) set_keymap: Option<KeymapPreset>,
}

impl SearchAllState {
    pub(crate) fn open_with(&mut self, tab: SearchAllTab) {
        if !self.open {
            self.query.clear();
        }
        self.open = true;
        self.tab = tab;
        self.selected = 0;
        self.focus_input = true;
    }

    pub(crate) fn open_goto_line(&mut self, cur_line_1: usize, cur_col_1: usize) {
        self.open = true;
        self.tab = SearchAllTab::All;
        self.query = format!(":{cur_line_1}:{cur_col_1}");
        self.selected = 0;
        self.focus_input = true;
    }

    pub(crate) fn suspend_for_blocking_modal(&mut self) {
        self.was_open = false;
    }

    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        input: &SearchAllContext<'_>,
    ) -> SearchAllOutcome {
        let SearchAllContext {
            index,
            recent_files,
            project_root,
            keymap,
            cfg,
            pal,
        } = *input;
        let mut outcome = SearchAllOutcome::default();
        if !self.open {
            self.was_open = false;
            return outcome;
        }
        let just_opened = !self.was_open;
        self.was_open = true;

        let mut close_now = false;
        let mut activate_selected = false;
        let mut enter_pressed = false;
        let mut tab_pill_clicked = false;
        let mut nav_scroll = false;
        let mut search_edit_id: Option<egui::Id> = None;

        // Process Tab switching BEFORE building/caching `items` so the tab pill header and the
        // results list update atomically on the same frame with zero 1-frame mismatch.
        ctx.input(|i| {
            if i.key_pressed(Key::Escape) {
                close_now = true;
            } else if i.key_pressed(Key::Tab) {
                let all = SearchAllTab::all();
                let pos = all.iter().position(|t| *t == self.tab).unwrap_or(0);
                self.tab = all[(pos + 1) % all.len()];
                self.selected = 0;
                self.focus_input = true;
            }
        });

        let cache_key = SearchAllIndex::cache_key(
            self.tab,
            &self.query,
            index,
            recent_files,
            project_root,
            cfg,
        );
        let cache_hit = self
            .cached_results
            .as_ref()
            .is_some_and(|c| c.key == cache_key);
        if !cache_hit {
            let items = SearchAllIndex::build_results(
                self.tab,
                &self.query,
                index,
                recent_files,
                project_root,
                keymap,
                cfg,
            );
            self.cached_results = Some(CachedSearchResults {
                key: cache_key,
                items,
            });
        }
        let items: &[SearchResultItem] = self
            .cached_results
            .as_ref()
            .map_or(&[], |c| c.items.as_slice());
        if self.selected >= items.len() {
            self.selected = items.len().saturating_sub(1);
        }

        if !close_now {
            ctx.input(|i| {
                if i.key_pressed(Key::ArrowDown) && !items.is_empty() {
                    self.selected = (self.selected + 1) % items.len();
                    nav_scroll = true;
                } else if i.key_pressed(Key::ArrowUp) && !items.is_empty() {
                    self.selected = (self.selected + items.len() - 1) % items.len();
                    nav_scroll = true;
                } else if i.key_pressed(Key::Enter) && !items.is_empty() {
                    enter_pressed = true;
                }
            });
        }

        paint_modal_scrim(ctx, "search_all", pal);
        let safe_screen = ctx.content_rect().shrink(12.0);
        let max_w = (safe_screen.width() - 20.0).max(260.0);
        let def_w = (660.0 * pal.m.scale.min(1.15)).min(max_w);
        let win_resp = egui::Window::new("Search All")
            .order(egui::Order::Foreground)
            .title_bar(false)
            .fade_in(false)
            .collapsible(false)
            .resizable(false)
            .constrain_to(safe_screen)
            .min_width(def_w)
            .max_width(max_w)
            .default_width(def_w)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 72.0))
            .frame(
                egui::Frame::window(ctx.global_style().as_ref())
                    .fill(pal.popup_bg)
                    .stroke(Stroke::new(1.0_f32, pal.border_control))
                    .corner_radius(CornerRadius::same(pal.popup_radius))
                    .shadow(pal.popup_shadow())
                    .inner_margin(Margin::same(0)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;

                // Title-bar-free Command Palette header: borderless search input on left,
                // compact rounded pill tab switcher (`All | Files | Actions`) & close on right.
                egui::Frame::NONE
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let ic_sz = pal.m.icon_sz;
                            let (ic_r, _) = ui
                                .allocate_exact_size(Vec2::new(16.0, ic_sz + 4.0), Sense::hover());
                            paint_icon(
                                ui.painter(),
                                ic_r.center(),
                                ic_sz,
                                UiIcon::Search,
                                pal.text_muted,
                            );

                            let mut tabs_w = 0.0_f32;
                            for &t in SearchAllTab::all() {
                                let tab_font = if self.tab == t {
                                    font_ui_medium(pal.m.font_xs)
                                } else {
                                    FontId::proportional(pal.m.font_xs)
                                };
                                let g = ui.painter().layout_no_wrap(
                                    t.label().to_string(),
                                    tab_font,
                                    pal.text_muted,
                                );
                                tabs_w += g.size().x + 18.0 + 5.0;
                            }
                            let close_w = pal.m.row_h.max((pal.m.icon_sz + 12.0).round());
                            let right_w = tabs_w + close_w + 22.0;
                            let avail_w = ui.available_width();
                            let min_input_w = 48.0_f32.min((avail_w * 0.4).max(32.0));
                            let input_w = (avail_w - right_w).max(min_input_w);

                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.query)
                                    .frame(egui::Frame::NONE)
                                    .lock_focus(true)
                                    .return_key(None)
                                    .font(FontId::proportional(pal.m.font_md))
                                    .desired_width(input_w)
                                    .hint_text("Type file:line, :line:col, or > action..."),
                            );
                            search_edit_id = Some(resp.id);
                            if self.focus_input {
                                resp.request_focus();
                                self.focus_input = false;
                            }
                            if resp.changed() {
                                self.selected = 0;
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    if icon_button(
                                        ui,
                                        UiIcon::Close,
                                        pal.text_muted,
                                        None,
                                        "Close (Esc)",
                                        pal,
                                    ) {
                                        close_now = true;
                                    }
                                    ui.add_space(6.0);
                                    for &t in SearchAllTab::all().iter().rev() {
                                        let active = self.tab == t;
                                        let font = if active {
                                            font_ui_medium(pal.m.font_xs)
                                        } else {
                                            FontId::proportional(pal.m.font_xs)
                                        };
                                        let lbl_col = if active {
                                            pal.text_bright
                                        } else {
                                            pal.text_muted
                                        };
                                        let galley = ui.painter().layout_no_wrap(
                                            t.label().to_string(),
                                            font,
                                            lbl_col,
                                        );
                                        let pill_w = galley.size().x + 18.0;
                                        let pill_h = (galley.size().y + 9.0).max(24.0);
                                        let (tr, tresp) = ui.allocate_exact_size(
                                            Vec2::new(pill_w, pill_h),
                                            Sense::click(),
                                        );
                                        let rad = CornerRadius::same(pal.control_radius);
                                        if active {
                                            ui.painter().rect_filled(tr, rad, pal.tree_sel_focused);
                                        } else if tresp.hovered() {
                                            ui.painter().rect_filled(tr, rad, pal.stripe_hover);
                                        }
                                        ui.painter().galley(
                                            Pos2::new(
                                                (tr.center().x - galley.size().x * 0.5).round(),
                                                (tr.center().y - galley.size().y * 0.5).round(),
                                            ),
                                            galley,
                                            Color32::TRANSPARENT,
                                        );
                                        if tresp.clicked() {
                                            self.tab = t;
                                            self.selected = 0;
                                            self.focus_input = true;
                                            tab_pill_clicked = true;
                                            ui.ctx().request_repaint();
                                        }
                                    }
                                },
                            );
                        });
                    });

                // 1px hairline divider below query input
                let sep_w = ui.available_width().max(def_w);
                let (sr, _) = ui.allocate_exact_size(Vec2::new(sep_w, 1.0), Sense::hover());
                ui.painter().rect_filled(sr, 0.0, pal.border_hairline);

                // Results list
                let list_h = (370.0 * pal.m.scale).min(safe_screen.height() * 0.56);
                egui::Frame::NONE
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin::symmetric(0, 8))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("se_results")
                            .auto_shrink([false, false])
                            .max_height(list_h)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                if items.is_empty() {
                                    egui::Frame::NONE
                                        .inner_margin(Margin::symmetric(16, 12))
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new("Nothing found")
                                                    .size(pal.m.font_md)
                                                    .color(pal.text_muted),
                                            );
                                        });
                                    return;
                                }
                                let goto_shortcut = keymap.shortcut_label(ActionId::GotoLine);
                                for (idx, item) in items.iter().enumerate() {
                                    let is_sel = idx == self.selected;
                                    if render_result_row(
                                        ui,
                                        item,
                                        is_sel,
                                        nav_scroll,
                                        &goto_shortcut,
                                        pal,
                                    ) {
                                        self.selected = idx;
                                        activate_selected = true;
                                    }
                                }
                            });
                    });
            });

        if let Some(wr) = win_resp {
            if clicked_outside_window(ctx, wr.response.rect, just_opened) {
                close_now = true;
            }
        }

        if !close_now && !tab_pill_clicked && (activate_selected || enter_pressed) {
            if let Some(item) = items.get(self.selected) {
                match item {
                    SearchResultItem::File {
                        path, line, col, ..
                    } => {
                        outcome.open_file = Some((
                            path.clone(),
                            line.map(|l| l.saturating_sub(1)),
                            col.map(|c| c.saturating_sub(1)),
                        ));
                        close_now = true;
                    }
                    SearchResultItem::GotoLine { line_0, col_0, .. } => {
                        outcome.goto_line = Some((*line_0, *col_0));
                        close_now = true;
                    }
                    SearchResultItem::Action {
                        id, toggle_state, ..
                    } => {
                        outcome.run_action = Some(*id);
                        // Keep Command Palette open and focused on inline toggle switches
                        if toggle_state.is_none() {
                            close_now = true;
                        } else {
                            self.focus_input = true;
                        }
                    }
                    SearchResultItem::SetTheme { theme, .. } => {
                        outcome.set_theme = Some(*theme);
                        close_now = true;
                    }
                    SearchResultItem::SetKeymap { preset, .. } => {
                        outcome.set_keymap = Some(*preset);
                        close_now = true;
                    }
                }
            }
        }

        if close_now {
            self.open = false;
            self.was_open = false;
            crate::theme::clear_egui_focus(ctx);
            ctx.request_repaint();
        } else if self.focus_input {
            if let Some(id) = search_edit_id {
                ctx.memory_mut(|m| m.request_focus(id));
                self.focus_input = false;
            }
        }
        outcome
    }
}

fn render_result_row(
    ui: &mut Ui,
    item: &SearchResultItem,
    is_sel: bool,
    scroll_into_view: bool,
    goto_shortcut: &str,
    pal: &ThemePalette,
) -> bool {
    let row_h = (pal.m.row_h + 6.0).round();
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(260.0), row_h),
        Sense::click(),
    );
    if is_sel && scroll_into_view {
        resp.scroll_to_me(None);
    }
    paint_list_row_bg(
        ui.painter(),
        rect,
        Vec2::new(8.0, 1.0),
        is_sel,
        true,
        resp.hovered(),
        pal,
    );

    let main_col = pal.row_fg(is_sel, true, pal.text_primary);
    let sub_col = pal.row_muted_fg(is_sel, true);
    let main_font = if is_sel {
        font_ui_medium(pal.m.font_sm)
    } else {
        FontId::proportional(pal.m.font_sm)
    };
    let text_x = rect.min.x + 42.0;

    match item {
        SearchResultItem::File {
            path, display, sub, ..
        } => {
            let lang = LanguageId::detect(Some(path.as_path()), "");
            paint_file_or_image_icon(
                ui.painter(),
                Pos2::new(rect.min.x + 22.0, rect.center().y),
                (pal.m.icon_sz - 1.0).max(13.0),
                Some(path.as_path()),
                lang,
                pal,
            );
            let right_g = ui.painter().layout_no_wrap(
                sub.clone(),
                FontId::proportional(pal.m.font_xs),
                sub_col,
            );
            let right_w = right_g.size().x;
            let left_max_x = (rect.max.x - right_w - 30.0).max(text_x + 30.0);
            let left_clip = Rect::from_min_max(
                Pos2::new(text_x, rect.min.y),
                Pos2::new(left_max_x, rect.max.y),
            )
            .intersect(ui.clip_rect());
            ui.painter().with_clip_rect(left_clip).text(
                Pos2::new(text_x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                display,
                main_font,
                main_col,
            );
            ui.painter().galley(
                Pos2::new(
                    rect.max.x - 18.0 - right_w,
                    (rect.center().y - right_g.size().y * 0.5).round(),
                ),
                right_g,
                Color32::TRANSPARENT,
            );
        }
        SearchResultItem::GotoLine { display, .. } => {
            paint_icon(
                ui.painter(),
                Pos2::new(rect.min.x + 22.0, rect.center().y),
                (pal.m.icon_sz * 0.75).max(12.0),
                UiIcon::JumpToSource,
                if is_sel && pal.is_high_contrast {
                    Color32::WHITE
                } else {
                    pal.text_accent
                },
            );
            let caps_left = paint_shortcut_keycaps(
                ui.painter(),
                rect.max.x - 18.0,
                rect.center().y,
                goto_shortcut,
                pal.row_muted_fg(is_sel, true),
                pal,
            );
            let left_max_x = (caps_left - 10.0).max(text_x + 30.0);
            let left_clip = Rect::from_min_max(
                Pos2::new(text_x, rect.min.y),
                Pos2::new(left_max_x, rect.max.y),
            )
            .intersect(ui.clip_rect());
            ui.painter().with_clip_rect(left_clip).text(
                Pos2::new(text_x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                display,
                main_font,
                main_col,
            );
        }
        SearchResultItem::Action {
            display,
            shortcut,
            category,
            toggle_state,
            ..
        } => {
            paint_icon(
                ui.painter(),
                Pos2::new(rect.min.x + 22.0, rect.center().y),
                (pal.m.icon_sz * 0.65).max(12.0),
                UiIcon::ChevronRight,
                if is_sel {
                    pal.text_bright
                } else {
                    pal.text_muted
                },
            );

            let left_max_x = if let Some(on) = toggle_state {
                let pill_w = 28.0_f32;
                let pill_h = 14.0_f32;
                let pill_rect = Rect::from_center_size(
                    Pos2::new(rect.max.x - 18.0 - pill_w * 0.5, rect.center().y),
                    Vec2::new(pill_w, pill_h),
                );
                let track_col = if *on {
                    pal.tab_underline
                } else if pal.is_high_contrast {
                    Color32::from_rgb(0x18, 0x18, 0x18)
                } else if pal.is_light {
                    Color32::from_gray(195)
                } else {
                    Color32::from_gray(75)
                };
                ui.painter().rect_filled(pill_rect, pill_h * 0.5, track_col);
                if pal.is_high_contrast {
                    ui.painter().rect_stroke(
                        pill_rect,
                        pill_h * 0.5,
                        Stroke::new(1.0_f32, Color32::WHITE),
                        egui::StrokeKind::Inside,
                    );
                }
                let thumb_r = (pill_h * 0.5 - 2.0).max(4.0);
                let thumb_x = if *on {
                    pill_rect.max.x - pill_h * 0.5
                } else {
                    pill_rect.min.x + pill_h * 0.5
                };
                let thumb_col = ThemePalette::contrast_fg_on(track_col);
                ui.painter().circle_filled(
                    Pos2::new(thumb_x, pill_rect.center().y),
                    thumb_r,
                    thumb_col,
                );
                (pill_rect.min.x - 12.0).max(text_x + 30.0)
            } else if !shortcut.is_empty() {
                let caps_left = paint_shortcut_keycaps(
                    ui.painter(),
                    rect.max.x - 18.0,
                    rect.center().y,
                    shortcut,
                    pal.row_muted_fg(is_sel, true),
                    pal,
                );
                (caps_left - 10.0).max(text_x + 30.0)
            } else {
                (rect.max.x - 18.0).max(text_x + 30.0)
            };

            let left_clip = Rect::from_min_max(
                Pos2::new(text_x, rect.min.y),
                Pos2::new(left_max_x, rect.max.y),
            )
            .intersect(ui.clip_rect());
            let left_p = ui.painter().with_clip_rect(left_clip);
            let title_g = left_p.layout_no_wrap(display.clone(), main_font, main_col);
            let title_w = title_g.size().x;
            left_p.galley(
                Pos2::new(text_x, (rect.center().y - title_g.size().y * 0.5).round()),
                title_g,
                Color32::TRANSPARENT,
            );
            left_p.text(
                Pos2::new(text_x + title_w + 8.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                *category,
                FontId::proportional(pal.m.font_xs),
                sub_col,
            );
        }
        SearchResultItem::SetTheme {
            display, active, ..
        }
        | SearchResultItem::SetKeymap {
            display, active, ..
        } => {
            paint_icon(
                ui.painter(),
                Pos2::new(rect.min.x + 22.0, rect.center().y),
                (pal.m.icon_sz * 0.72).max(12.0),
                UiIcon::SettingsGear,
                if is_sel && pal.is_high_contrast {
                    Color32::WHITE
                } else {
                    pal.text_accent
                },
            );
            let right_lbl = if *active { "Active" } else { "Switch" };
            let right_g = ui.painter().layout_no_wrap(
                right_lbl.to_string(),
                FontId::proportional(pal.m.font_xs),
                if *active && !(is_sel && pal.is_high_contrast) {
                    pal.ok_green
                } else {
                    sub_col
                },
            );
            let right_w = right_g.size().x;
            let left_max_x = (rect.max.x - right_w - 30.0).max(text_x + 30.0);
            let left_clip = Rect::from_min_max(
                Pos2::new(text_x, rect.min.y),
                Pos2::new(left_max_x, rect.max.y),
            )
            .intersect(ui.clip_rect());
            ui.painter().with_clip_rect(left_clip).text(
                Pos2::new(text_x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                display,
                main_font,
                main_col,
            );
            ui.painter().galley(
                Pos2::new(
                    rect.max.x - 16.0 - right_w,
                    rect.center().y - right_g.size().y * 0.5,
                ),
                right_g,
                Color32::TRANSPARENT,
            );
        }
    }

    resp.clicked()
}

#[cfg(test)]
mod tests;
