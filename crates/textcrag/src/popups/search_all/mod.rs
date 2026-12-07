//! Search All (`Ctrl+T` / `Ctrl+E`), Go to File (`Ctrl+P` / `Ctrl+Shift+N`),
//! Go to Line (`Ctrl+G` / `:line:col`), and Command Palette (`Ctrl+Shift+A`) with subword-initial matching,
//! `:line:col` suffix jumping, and inline vector toggle switches.

mod index;

use self::index::{CachedSearchResults, SearchAllIndex};
use crate::popups::code_popups::clicked_outside_window;
use crate::theme::ThemePalette;
use crate::widgets::icons::{icon_button, paint_file_icon, paint_icon, UiIcon};
use crag_core::{ActionId, AppConfig, KeymapPreset, KeymapRegistry, ThemeKind};
use crag_syntax::{LanguageId, WorkspaceIndex};
use egui::{Color32, CornerRadius, FontId, Key, Margin, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::path::{Path, PathBuf};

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

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        index: &WorkspaceIndex,
        recent_files: &[PathBuf],
        project_root: Option<&Path>,
        keymap: &KeymapRegistry,
        cfg: &AppConfig,
        pal: &ThemePalette,
    ) -> SearchAllOutcome {
        let mut outcome = SearchAllOutcome::default();
        if !self.open {
            self.was_open = false;
            return outcome;
        }
        let just_opened = !self.was_open;
        self.was_open = true;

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

        let mut close_now = false;
        let mut activate_selected = false;
        let mut nav_scroll = false;

        ctx.input(|i| {
            if i.key_pressed(Key::Escape) {
                close_now = true;
            } else if i.key_pressed(Key::ArrowDown) && !items.is_empty() {
                self.selected = (self.selected + 1) % items.len();
                nav_scroll = true;
            } else if i.key_pressed(Key::ArrowUp) && !items.is_empty() {
                self.selected = (self.selected + items.len() - 1) % items.len();
                nav_scroll = true;
            } else if i.key_pressed(Key::Tab) {
                let all = SearchAllTab::all();
                let pos = all.iter().position(|t| *t == self.tab).unwrap_or(0);
                self.tab = all[(pos + 1) % all.len()];
                self.selected = 0;
            } else if i.key_pressed(Key::Enter) && !items.is_empty() {
                activate_selected = true;
            }
        });

        let safe_screen = ctx.screen_rect().shrink(12.0);
        let max_w = (safe_screen.width() - 20.0).max(260.0);
        let def_w = (620.0 * pal.m.scale.min(1.15)).min(max_w);
        let win_resp = egui::Window::new("Search All")
            .title_bar(false)
            .fade_in(false)
            .collapsible(false)
            .resizable(true)
            .constrain_to(safe_screen)
            .min_width(def_w)
            .max_width(max_w)
            .default_width(def_w)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 72.0))
            .frame(
                egui::Frame::window(ctx.style().as_ref())
                    .fill(pal.chrome_bg)
                    .stroke(Stroke::new(1.0_f32, pal.tab_underline))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(0)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;

                // Flat tab header strip (`pal.m.tab_h`) with 3px bottom underline
                let header_w = ui.available_width().max(def_w);
                let (hdr_rect, _) =
                    ui.allocate_exact_size(Vec2::new(header_w, pal.m.tab_h), Sense::hover());
                ui.painter()
                    .rect_filled(hdr_rect, 0.0, pal.header_unfocused);
                ui.painter().line_segment(
                    [
                        Pos2::new(hdr_rect.min.x, hdr_rect.max.y - 0.5),
                        Pos2::new(hdr_rect.max.x, hdr_rect.max.y - 0.5),
                    ],
                    Stroke::new(1.0_f32, pal.border_dark),
                );
                let mut hdr_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(hdr_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                hdr_ui.set_clip_rect(hdr_rect.intersect(ui.clip_rect()));
                hdr_ui.spacing_mut().item_spacing.x = 0.0;
                hdr_ui.add_space(8.0);
                for &t in SearchAllTab::all() {
                    let active = self.tab == t;
                    let font = FontId::proportional(pal.m.font_md);
                    let lbl_col = if active {
                        pal.text_bright
                    } else {
                        pal.text_muted
                    };
                    let galley =
                        hdr_ui
                            .painter()
                            .layout_no_wrap(t.label().to_string(), font, lbl_col);
                    let tab_w = galley.size().x + 26.0;
                    let (tr, resp) =
                        hdr_ui.allocate_exact_size(Vec2::new(tab_w, pal.m.tab_h), Sense::click());
                    if active {
                        hdr_ui.painter().rect_filled(tr, 0.0, pal.tab_active);
                    } else if resp.hovered() {
                        hdr_ui.painter().rect_filled(tr, 0.0, pal.tab_hover);
                    }
                    hdr_ui.painter().galley(
                        Pos2::new(
                            tr.center().x - galley.size().x * 0.5,
                            tr.center().y - galley.size().y * 0.5,
                        ),
                        galley,
                        Color32::TRANSPARENT,
                    );
                    if active {
                        let bar = Rect::from_min_max(Pos2::new(tr.min.x, tr.max.y - 3.0), tr.max);
                        hdr_ui
                            .painter()
                            .rect_filled(bar, CornerRadius::same(1), pal.tab_underline);
                    }
                    if resp.clicked() {
                        self.tab = t;
                        self.selected = 0;
                        self.focus_input = true;
                    }
                }
                hdr_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(8.0);
                    if icon_button(ui, UiIcon::Close, pal.text_muted, None, "Close (Esc)", pal) {
                        close_now = true;
                    }
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("Tab: switch · > actions")
                            .size(pal.m.font_xs)
                            .color(pal.text_muted),
                    );
                });

                // Query row with left Search vector icon (aligned at x = 18.0 / text x = 36.0)
                egui::Frame::NONE
                    .fill(pal.editor_bg)
                    .inner_margin(Margin::symmetric(10, 8))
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
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.query)
                                    .frame(false)
                                    .font(FontId::proportional(pal.m.font_md))
                                    .desired_width(ui.available_width())
                                    .hint_text("Type file:line, :line:col, or > action..."),
                            );
                            if self.focus_input {
                                resp.request_focus();
                                self.focus_input = false;
                            }
                            if resp.changed() {
                                self.selected = 0;
                            }
                        });
                    });

                // 1px divider below query input
                let sep_w = ui.available_width().max(def_w);
                let (sr, _) = ui.allocate_exact_size(Vec2::new(sep_w, 1.0), Sense::hover());
                ui.painter().rect_filled(sr, 0.0, pal.border_dark);

                // Results list
                let list_h = (340.0 * pal.m.scale).min(safe_screen.height() * 0.55);
                egui::Frame::NONE
                    .fill(pal.chrome_bg)
                    .inner_margin(Margin::symmetric(0, 3))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("se_results")
                            .auto_shrink([false, false])
                            .max_height(list_h)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                if items.is_empty() {
                                    egui::Frame::NONE
                                        .inner_margin(Margin::symmetric(12, 10))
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

        if activate_selected {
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
                        // Keep Command Palette open on inline toggle switches
                        if toggle_state.is_none() {
                            close_now = true;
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
    let row_h = (pal.m.row_h + 2.0).round();
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(260.0), row_h),
        Sense::click(),
    );
    if is_sel && scroll_into_view {
        resp.scroll_to_me(None);
    }
    let pill = rect.shrink2(Vec2::new(4.0, 1.0));
    if is_sel {
        ui.painter()
            .rect_filled(pill, CornerRadius::same(4), pal.tree_sel_focused);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(pill, CornerRadius::same(4), pal.stripe_hover);
    }

    let main_col = ThemePalette::row_fg(is_sel, true, pal.text_primary);
    let sub_col = pal.row_muted_fg(is_sel, true);
    let text_x = rect.min.x + 36.0;

    match item {
        SearchResultItem::File {
            path, display, sub, ..
        } => {
            let lang = LanguageId::detect(Some(path.as_path()), "");
            paint_file_icon(
                ui.painter(),
                Pos2::new(rect.min.x + 18.0, rect.center().y),
                (pal.m.icon_sz - 1.0).max(13.0),
                lang,
                pal,
            );
            let right_g = ui.painter().layout_no_wrap(
                sub.clone(),
                FontId::proportional(pal.m.font_sm),
                sub_col,
            );
            let right_w = right_g.size().x;
            let left_max_x = (rect.max.x - right_w - 28.0).max(text_x + 30.0);
            let left_clip = Rect::from_min_max(
                Pos2::new(text_x, rect.min.y),
                Pos2::new(left_max_x, rect.max.y),
            )
            .intersect(ui.clip_rect());
            ui.painter().with_clip_rect(left_clip).text(
                Pos2::new(text_x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                display,
                FontId::proportional(pal.m.font_md),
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
        SearchResultItem::GotoLine { display, .. } => {
            paint_icon(
                ui.painter(),
                Pos2::new(rect.min.x + 18.0, rect.center().y),
                (pal.m.icon_sz * 0.75).max(12.0),
                UiIcon::JumpToSource,
                if is_sel {
                    Color32::WHITE
                } else {
                    pal.text_accent
                },
            );
            let right_g = ui.painter().layout_no_wrap(
                goto_shortcut.to_owned(),
                FontId::proportional(pal.m.font_sm),
                sub_col,
            );
            let right_w = right_g.size().x;
            let left_max_x = (rect.max.x - right_w - 28.0).max(text_x + 30.0);
            let left_clip = Rect::from_min_max(
                Pos2::new(text_x, rect.min.y),
                Pos2::new(left_max_x, rect.max.y),
            )
            .intersect(ui.clip_rect());
            ui.painter().with_clip_rect(left_clip).text(
                Pos2::new(text_x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                display,
                FontId::proportional(pal.m.font_md),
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
        SearchResultItem::Action {
            display,
            shortcut,
            category,
            toggle_state,
            ..
        } => {
            paint_icon(
                ui.painter(),
                Pos2::new(rect.min.x + 18.0, rect.center().y),
                (pal.m.icon_sz * 0.65).max(12.0),
                UiIcon::ChevronRight,
                if is_sel { Color32::WHITE } else { pal.ok_green },
            );

            let right_reserve = if let Some(on) = toggle_state {
                let pill_w = 28.0_f32;
                let pill_h = 14.0_f32;
                let pill_rect = Rect::from_center_size(
                    Pos2::new(rect.max.x - 16.0 - pill_w * 0.5, rect.center().y),
                    Vec2::new(pill_w, pill_h),
                );
                let track_col = if *on {
                    pal.ok_green
                } else if is_sel {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 70)
                } else if pal.is_light {
                    Color32::from_gray(185)
                } else {
                    Color32::from_gray(95)
                };
                ui.painter().rect_filled(pill_rect, pill_h * 0.5, track_col);
                let thumb_r = (pill_h * 0.5 - 2.0).max(4.0);
                let thumb_x = if *on {
                    pill_rect.max.x - pill_h * 0.5
                } else {
                    pill_rect.min.x + pill_h * 0.5
                };
                ui.painter().circle_filled(
                    Pos2::new(thumb_x, pill_rect.center().y),
                    thumb_r,
                    Color32::WHITE,
                );
                pill_w + 28.0
            } else if !shortcut.is_empty() {
                let sc_g = ui.painter().layout_no_wrap(
                    shortcut.clone(),
                    FontId::proportional(pal.m.font_sm),
                    sub_col,
                );
                let sc_w = sc_g.size().x;
                ui.painter().galley(
                    Pos2::new(
                        rect.max.x - 16.0 - sc_w,
                        rect.center().y - sc_g.size().y * 0.5,
                    ),
                    sc_g,
                    Color32::TRANSPARENT,
                );
                sc_w + 28.0
            } else {
                16.0
            };

            let left_max_x = (rect.max.x - right_reserve).max(text_x + 30.0);
            let left_clip = Rect::from_min_max(
                Pos2::new(text_x, rect.min.y),
                Pos2::new(left_max_x, rect.max.y),
            )
            .intersect(ui.clip_rect());
            let left_p = ui.painter().with_clip_rect(left_clip);
            let title_g = left_p.layout_no_wrap(
                display.clone(),
                FontId::proportional(pal.m.font_md),
                main_col,
            );
            let title_w = title_g.size().x;
            left_p.galley(
                Pos2::new(text_x, rect.center().y - title_g.size().y * 0.5),
                title_g,
                Color32::TRANSPARENT,
            );
            left_p.text(
                Pos2::new(text_x + title_w + 8.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                format!("[{category}]"),
                FontId::proportional(pal.m.font_sm),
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
                Pos2::new(rect.min.x + 18.0, rect.center().y),
                (pal.m.icon_sz * 0.72).max(12.0),
                UiIcon::SettingsGear,
                if is_sel {
                    Color32::WHITE
                } else {
                    pal.text_accent
                },
            );
            let right_lbl = if *active { "Active" } else { "Switch" };
            let right_g = ui.painter().layout_no_wrap(
                right_lbl.to_string(),
                FontId::proportional(pal.m.font_xs),
                if *active && !is_sel {
                    pal.ok_green
                } else {
                    sub_col
                },
            );
            let right_w = right_g.size().x;
            let left_max_x = (rect.max.x - right_w - 28.0).max(text_x + 30.0);
            let left_clip = Rect::from_min_max(
                Pos2::new(text_x, rect.min.y),
                Pos2::new(left_max_x, rect.max.y),
            )
            .intersect(ui.clip_rect());
            ui.painter().with_clip_rect(left_clip).text(
                Pos2::new(text_x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                display,
                FontId::proportional(pal.m.font_md),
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
