//! Settings Dialog (`Ctrl+Alt+S` / `Cmd+,`) with:
//! - Left hierarchical section tree + search spotlight
//! - System Settings (Auto-Save on Focus Loss & Idle Seconds, Trim Trailing Whitespace, Final Newline)
//! - Appearance (Basalt Monolith / Graphite Slate / Limestone Light / High Contrast, UI Font Size / Scale, Chrome visibility)
//! - Editor General, Tabs (Tab Limit, Modified Asterisk), Typography & Gutter
//! - Keymap with 3 Presets (`Standard (VS Code / Sublime Text style)`, `Crag Classic (Windows/Linux)`, `Crag Classic (macOS)`) & **"Search by Shortcut"**

mod keymap_tab;
mod model;

#[cfg(test)]
use self::model::KeymapConflictChecker;
use self::model::{matches_filter, SettingsDraft};

use crate::popups::code_popups::{dialog_frame, popup_search_box};
use crate::theme::{
    compact_button, dialog_button, font_ui_medium, keep_popups_above_modal, paint_list_row_bg,
    paint_modal_scrim, ThemePalette,
};
use crate::widgets::icons::{paint_icon, UiIcon};
use crate::widgets::menu_and_bars::menu_row;
use crag_core::{ActionId, AppConfig, KeyChord, KeymapRegistry, ThemeKind, TrimWhitespaceMode};
use egui::{CornerRadius, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsSection {
    #[default]
    SystemSettings,
    Appearance,
    EditorGeneral,
    EditorTabs,
    EditorFont,
    Keymap,
}

impl SettingsSection {
    pub(crate) fn label(self) -> &'static str {
        match self {
            SettingsSection::SystemSettings => "Workspace  ›  System Settings",
            SettingsSection::Appearance => "Workspace  ›  Appearance",
            SettingsSection::EditorGeneral => "Editor  ›  General",
            SettingsSection::EditorTabs => "Editor  ›  Editor Tabs",
            SettingsSection::EditorFont => "Editor  ›  Font & Gutter",
            SettingsSection::Keymap => "Keymap",
        }
    }

    pub(crate) fn tree_label(self) -> &'static str {
        match self {
            SettingsSection::SystemSettings => "System Settings",
            SettingsSection::Appearance => "Appearance",
            SettingsSection::EditorGeneral => "General",
            SettingsSection::EditorTabs => "Editor Tabs",
            SettingsSection::EditorFont => "Font & Gutter",
            SettingsSection::Keymap => "Keymap",
        }
    }

    pub(crate) fn search_keywords(self) -> &'static str {
        match self {
            SettingsSection::SystemSettings => {
                "system settings autosave auto save focus loss idle trailing whitespace newline startup reopen last project confirm exit portable storage data directory"
            }
            SettingsSection::Appearance => {
                "appearance theme auto system dark light basalt monolith graphite slate limestone light high contrast ui font size scale zoom navigation status bar compact project tree commit group directory"
            }
            SettingsSection::EditorGeneral => {
                "editor general smart keys soft wrap highlight"
            }
            SettingsSection::EditorTabs => {
                "editor tabs tab limit lru mark modified indicator asterisk dot"
            }
            SettingsSection::EditorFont => {
                "editor font family typeface monospace code size line height spacing hard wrap guide column line numbers indent guides whitespaces gutter"
            }
            SettingsSection::Keymap => {
                "keymap shortcuts keybind preset textcrag windows linux macos standard vscode sublime crag classic alternative rebind unbind find shortcut"
            }
        }
    }

    pub(crate) fn all() -> &'static [SettingsSection] {
        &[
            SettingsSection::SystemSettings,
            SettingsSection::Appearance,
            SettingsSection::EditorGeneral,
            SettingsSection::EditorTabs,
            SettingsSection::EditorFont,
            SettingsSection::Keymap,
        ]
    }
}

#[derive(Debug, Default)]
pub(crate) struct SettingsDialog {
    pub(crate) open: bool,
    pub(crate) was_open: bool,
    pub(crate) backup_cfg: Option<AppConfig>,
    pub(crate) last_window_rect: Option<Rect>,
    pub(crate) section: SettingsSection,
    pub(crate) search_query: String,
    pub(crate) keymap_filter: String,
    pub(crate) listening_find_shortcut: bool,
    pub(crate) found_shortcut_filter: Option<KeyChord>,
    pub(crate) rebinding_action: Option<ActionId>,
    pub(crate) conflict_notice: Option<String>,
    pub(super) cached_storage_dirs: Option<(Option<PathBuf>, Option<PathBuf>)>,
}

#[cfg(test)]
fn app_config_eq(a: &AppConfig, b: &AppConfig) -> bool {
    SettingsDraft::configs_equal(a, b)
}

/// Result returned by a single frame of [`SettingsDialog::show`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SettingsDialogOutcome {
    /// `true` when any setting changed or was confirmed/reverted (live preview or rollback).
    pub(crate) changed: bool,
    /// `true` when the user explicitly clicked `Apply` or `OK` and config should be saved to disk.
    pub(crate) should_persist: bool,
    /// `true` when `cfg.keymap_preset` or `cfg.custom_shortcuts` changed (including live edits,
    /// OK/Apply confirmation, or Cancel rollback) so native menu bindings must resync.
    pub(crate) keymap_changed: bool,
}

impl SettingsDialog {
    /// Renders the Settings dialog and reports whether settings and/or keymap bindings changed.
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        cfg: &mut AppConfig,
        keymap: &mut KeymapRegistry,
        pal: &ThemePalette,
    ) -> SettingsDialogOutcome {
        if !self.open {
            self.was_open = false;
            self.backup_cfg = None;
            self.cached_storage_dirs = None;
            return SettingsDialogOutcome::default();
        }
        let just_opened = !self.was_open;
        if just_opened {
            self.was_open = true;
            self.backup_cfg = Some(cfg.clone());
        }

        let mut changed = false;
        let mut should_persist = false;
        let mut keymap_changed = false;
        let mut close = false;
        let mut cancel = false;

        // Capture live key press when "Search by Shortcut" or "Rebind Action" is active
        if self.listening_find_shortcut || self.rebinding_action.is_some() {
            if self.capture_keymap_shortcut(ctx, cfg, keymap) {
                changed = true;
                keymap_changed = true;
            }
        } else if !egui::Popup::is_any_open(ctx) && ctx.input(|i| i.key_pressed(Key::Escape)) {
            cancel = true;
            close = true;
        }

        paint_modal_scrim(ctx, "settings_dialog", pal);
        // Clamp strictly inside the active viewport so Settings ALWAYS fits on screen (including 4K @ 200-250% DPI).
        let safe_screen = ctx.content_rect().shrink(16.0);
        let max_inner_w = (safe_screen.width() - 40.0).max(320.0);
        let max_inner_h = (safe_screen.height() - 104.0).max(220.0);
        let min_inner_w = 500.0_f32.min(max_inner_w);
        let min_inner_h = 320.0_f32.min(max_inner_h);
        let def_inner_w = (780.0 * pal.m.scale.min(1.25))
            .round()
            .clamp(min_inner_w, max_inner_w);
        let def_inner_h = (510.0 * pal.m.scale.min(1.25))
            .round()
            .clamp(min_inner_h, max_inner_h);

        let dpi_epoch = ctx.data(|d| {
            d.get_temp::<u32>(egui::Id::unique("crag_dpi_epoch"))
                .unwrap_or(0)
        });
        let mut win = egui::Window::new("Settings")
            .id(egui::Id::unique(("settings_modal_v2", dpi_epoch)))
            .order(egui::Order::Foreground)
            .frame(dialog_frame(ctx, pal))
            .fade_in(false)
            .collapsible(false)
            .resizable(true)
            .scroll([false, false])
            .constrain_to(safe_screen)
            .min_size(Vec2::new(min_inner_w, min_inner_h))
            .max_size(Vec2::new(max_inner_w, max_inner_h))
            .default_size(Vec2::new(def_inner_w, def_inner_h));

        if just_opened {
            let init_outer = Vec2::new(def_inner_w + 34.0, def_inner_h + 76.0);
            let centered = (safe_screen.center() - init_outer * 0.5).max(safe_screen.min);
            win = win.current_pos(centered);
        }

        let win_resp = win.show(ctx, |ui| {
            // Reserve the EXACT bounded inner body rect once so child widgets can NEVER push or
            // shrink `ui.min_rect()` and trigger egui::Resize drift on mouse movement or tab switches
            let body_w = ui.available_width().clamp(min_inner_w, max_inner_w);
            let body_h = ui.available_height().clamp(min_inner_h, max_inner_h);
            let (_, full_rect) = ui.allocate_space(Vec2::new(body_w, body_h));

            let footer_h = (pal.m.row_h + 20.0).round();
            let footer_rect = Rect::from_min_max(
                Pos2::new(
                    full_rect.min.x,
                    (full_rect.max.y - footer_h).max(full_rect.min.y),
                ),
                full_rect.max,
            );
            let content_bottom = (footer_rect.min.y - 10.0).max(full_rect.min.y + 40.0);
            let left_w = (220.0 * pal.m.scale.min(1.15))
                .round()
                .clamp(160.0, (body_w * 0.34).max(160.0));
            let left_rect = Rect::from_min_max(
                full_rect.min,
                Pos2::new(
                    (full_rect.min.x + left_w).min(full_rect.max.x),
                    content_bottom,
                ),
            );
            let sep_x = left_rect.max.x + 12.0;
            let right_rect = Rect::from_min_max(
                Pos2::new(
                    (sep_x + (22.0 * pal.m.scale).round()).min(full_rect.max.x),
                    full_rect.min.y + 4.0,
                ),
                Pos2::new(full_rect.max.x, content_bottom),
            );

            // Fill left sidebar region & paint crisp edge-to-edge 1px dividers with unbroken T-junctions
            let sidebar_bg = Rect::from_min_max(
                Pos2::new(full_rect.min.x - 16.0, full_rect.min.y - 16.0),
                Pos2::new(sep_x, footer_rect.min.y),
            );
            ui.painter().rect_filled(sidebar_bg, 0.0, pal.panel_bg);
            ui.painter().line_segment(
                [
                    Pos2::new(full_rect.min.x - 16.0, full_rect.min.y - 16.0),
                    Pos2::new(full_rect.max.x + 16.0, full_rect.min.y - 16.0),
                ],
                Stroke::new(1.0_f32, pal.border_dark),
            );
            ui.painter().line_segment(
                [
                    Pos2::new(sep_x, full_rect.min.y - 16.0),
                    Pos2::new(sep_x, footer_rect.min.y),
                ],
                Stroke::new(1.0_f32, pal.border_dark),
            );
            ui.painter().line_segment(
                [
                    Pos2::new(full_rect.min.x - 16.0, footer_rect.min.y),
                    Pos2::new(full_rect.max.x + 16.0, footer_rect.min.y),
                ],
                Stroke::new(1.0_f32, pal.border_dark),
            );

            // 1. Left Preferences Tree + Search Spotlight (strictly clipped child)
            let mut left_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(left_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            left_ui.set_clip_rect(left_rect.expand(2.0).intersect(ui.clip_rect()));
            let mut no_focus = false;
            let search_resp = popup_search_box(
                &mut left_ui,
                &mut self.search_query,
                "Search settings...",
                &mut no_focus,
                "settings_sidebar_search",
                pal,
            );
            left_ui.add_space(12.0);
            let q = self.search_query.trim().to_ascii_lowercase();
            if search_resp.changed() {
                if let Some(first_match) = SettingsDraft::resolve_search_section(self.section, &q) {
                    self.section = first_match;
                }
            }
            egui::ScrollArea::vertical()
                .id_salt("settings_tree_scroll_v2")
                .auto_shrink([false, false])
                .max_height(left_ui.available_height().max(40.0))
                .show(&mut left_ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    paint_tree_group_header(ui, "Workspace", pal);
                    for &sec in &[SettingsSection::SystemSettings, SettingsSection::Appearance] {
                        if paint_tree_item(ui, sec, self.section == sec, &q, true, pal) {
                            self.section = sec;
                        }
                    }
                    ui.add_space(8.0);
                    paint_tree_group_header(ui, "Editor", pal);
                    for &sec in &[
                        SettingsSection::EditorGeneral,
                        SettingsSection::EditorTabs,
                        SettingsSection::EditorFont,
                    ] {
                        if paint_tree_item(ui, sec, self.section == sec, &q, true, pal) {
                            self.section = sec;
                        }
                    }
                    ui.add_space(8.0);
                    if paint_tree_item(
                        ui,
                        SettingsSection::Keymap,
                        self.section == SettingsSection::Keymap,
                        &q,
                        false,
                        pal,
                    ) {
                        self.section = SettingsSection::Keymap;
                    }
                });

            // 2. Right Section Panel (strictly clipped child with wrapped text + non-shrinking ScrollArea)
            let mut right_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(right_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            right_ui.set_clip_rect(right_rect.expand(2.0).intersect(ui.clip_rect()));
            right_ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);

            right_ui.label(
                egui::RichText::new(self.section.label())
                    .size(pal.m.font_lg)
                    .strong()
                    .color(pal.text_primary),
            );
            right_ui.add_space(6.0);
            right_ui.separator();
            right_ui.add_space(14.0);

            if self.section == SettingsSection::Keymap {
                if self.show_keymap_tab(&mut right_ui, cfg, keymap, pal) {
                    changed = true;
                    keymap_changed = true;
                }
            } else {
                if self.section == SettingsSection::SystemSettings
                    && self.cached_storage_dirs.is_none()
                {
                    self.cached_storage_dirs =
                        Some((crag_core::portable_data_dir(), crag_core::config_dir_path()));
                }
                let scroll_h = right_ui.available_height().max(60.0);
                egui::ScrollArea::vertical()
                    .id_salt("settings_body_v2")
                    .auto_shrink([false, false])
                    .max_height(scroll_h)
                    .show(&mut right_ui, |ui| {
                        egui::Frame::NONE
                            .inner_margin(egui::Margin {
                                left: 2,
                                right: 8,
                                top: 2,
                                bottom: 10,
                            })
                            .show(ui, |ui| {
                                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                                ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
                                ui.spacing_mut().icon_spacing = 8.0;
                                match self.section {
                                    SettingsSection::SystemSettings => {
                                        if show_system_settings_section(
                                            ui,
                                            cfg,
                                            &q,
                                            pal,
                                            self.cached_storage_dirs.as_ref(),
                                        ) {
                                            changed = true;
                                        }
                                    }
                                    SettingsSection::Appearance => {
                                        if show_appearance_section(ui, cfg, &q, pal) {
                                            changed = true;
                                        }
                                    }
                                    SettingsSection::EditorGeneral => {
                                        if show_editor_general_section(ui, cfg, &q) {
                                            changed = true;
                                        }
                                    }
                                    SettingsSection::EditorTabs => {
                                        if show_editor_tabs_section(ui, cfg, &q) {
                                            changed = true;
                                        }
                                    }
                                    SettingsSection::EditorFont => {
                                        if show_editor_font_section(ui, cfg, &q, pal) {
                                            changed = true;
                                        }
                                    }
                                    SettingsSection::Keymap => {}
                                }
                            });
                    });
            }

            // 3. Bottom Dialog Button Bar (`OK`, `Cancel`, `Apply`)
            let btn_rect = Rect::from_min_max(
                Pos2::new(footer_rect.min.x, footer_rect.min.y + 12.0),
                Pos2::new(full_rect.max.x, full_rect.max.y),
            );
            let mut footer_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(btn_rect)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            footer_ui.set_clip_rect(btn_rect.expand(2.0).intersect(ui.clip_rect()));
            footer_ui.spacing_mut().item_spacing.x = 10.0;

            let is_dirty = SettingsDraft::is_dirty(self.backup_cfg.as_ref(), cfg);
            footer_ui.add_enabled_ui(is_dirty, |ui| {
                if dialog_button(ui, "Apply", false, pal).clicked() {
                    if self.backup_cfg.as_ref().is_some_and(|b| {
                        b.keymap_preset != cfg.keymap_preset
                            || b.custom_shortcuts != cfg.custom_shortcuts
                    }) {
                        *keymap =
                            KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
                        keymap_changed = true;
                    }
                    self.backup_cfg = Some(cfg.clone());
                    changed = true;
                    should_persist = true;
                }
            });
            if dialog_button(&mut footer_ui, "Cancel", false, pal).clicked() {
                cancel = true;
                close = true;
            }
            if dialog_button(&mut footer_ui, "OK", true, pal).clicked() {
                if self.backup_cfg.as_ref().is_some_and(|b| {
                    b.keymap_preset != cfg.keymap_preset
                        || b.custom_shortcuts != cfg.custom_shortcuts
                }) {
                    *keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
                    keymap_changed = true;
                }
                self.backup_cfg = None;
                changed = true;
                should_persist = true;
                close = true;
            }
        });

        if let Some(ref wr) = win_resp {
            keep_popups_above_modal(ctx, wr.response.layer_id, None);
        }
        self.last_window_rect = win_resp.map(|r| r.response.rect);

        if cancel {
            if let Some(prev) = self.backup_cfg.take() {
                if prev.keymap_preset != cfg.keymap_preset
                    || prev.custom_shortcuts != cfg.custom_shortcuts
                {
                    keymap_changed = true;
                }
                SettingsDraft::restore_backup(prev, cfg, keymap);
                changed = true;
            }
        }
        if close {
            self.open = false;
            self.was_open = false;
            self.listening_find_shortcut = false;
            self.rebinding_action = None;
            self.conflict_notice = None;
        }
        SettingsDialogOutcome {
            changed,
            should_persist,
            keymap_changed,
        }
    }
}

fn show_system_settings_section(
    ui: &mut egui::Ui,
    cfg: &mut AppConfig,
    q: &str,
    pal: &ThemePalette,
    storage_dirs: Option<&(Option<PathBuf>, Option<PathBuf>)>,
) -> bool {
    let mut changed = false;
    let show_focus = matches_filter(
        q,
        "autosave auto save files switching different application focus loss",
    );
    let show_idle = matches_filter(q, "autosave auto save files idle seconds");
    if show_focus || show_idle {
        ui.label(egui::RichText::new("Autosave").strong());
        if show_focus
            && ui
                .checkbox(
                    &mut cfg.auto_save_on_focus_loss,
                    "Save files when switching to a different application (Focus Loss)",
                )
                .changed()
        {
            changed = true;
        }
        if show_idle {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(
                        &mut cfg.auto_save_idle_enabled,
                        "Save files if TextCrag is idle for (sec):",
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .add(egui::DragValue::new(&mut cfg.auto_save_idle_secs).range(2..=300))
                    .changed()
                {
                    changed = true;
                }
            });
        }
        ui.add_space(12.0);
    }

    let show_trim = matches_filter(q, "on save remove trailing spaces whitespace");
    let show_nl = matches_filter(q, "on save ensure final newline line break");
    if show_trim || show_nl {
        ui.label(egui::RichText::new("On Save").strong());
        if show_trim {
            ui.horizontal_wrapped(|ui| {
                ui.label("Remove trailing spaces on:");
                egui::ComboBox::from_id_salt("trim_ws")
                    .selected_text(cfg.trim_trailing_whitespace.label())
                    .show_ui(ui, |ui| {
                        for m in [
                            TrimWhitespaceMode::ModifiedLines,
                            TrimWhitespaceMode::All,
                            TrimWhitespaceMode::None,
                        ] {
                            if menu_row(
                                ui,
                                Some(cfg.trim_trailing_whitespace == m),
                                m.label(),
                                "",
                                pal,
                            ) {
                                cfg.trim_trailing_whitespace = m;
                                changed = true;
                            }
                        }
                    });
            });
        }
        if show_nl
            && ui
                .checkbox(
                    &mut cfg.ensure_final_newline,
                    "Ensure every saved file ends with a line break",
                )
                .changed()
        {
            changed = true;
        }
        ui.add_space(12.0);
    }

    let show_reopen = matches_filter(q, "startup reopen last project");
    let show_confirm = matches_filter(q, "startup confirm exit close");
    if show_reopen || show_confirm {
        ui.label(egui::RichText::new("Startup").strong());
        if show_reopen
            && ui
                .checkbox(
                    &mut cfg.reopen_last_project,
                    "Reopen last project on startup",
                )
                .changed()
        {
            changed = true;
        }
        if show_confirm
            && ui
                .checkbox(&mut cfg.confirm_exit, "Confirm before exiting TextCrag")
                .changed()
        {
            changed = true;
        }
        ui.add_space(12.0);
    }

    if matches_filter(q, "storage mode portable standard data directory config") {
        ui.label(egui::RichText::new("Storage Mode").strong());
        let (portable_opt, std_opt) =
            storage_dirs.map_or((None, None), |(p, s)| (p.as_deref(), s.as_deref()));
        if let Some(portable_dir) = portable_opt {
            ui.label(
                egui::RichText::new(format!("Portable Mode ({})", portable_dir.display()))
                    .color(pal.ok_green),
            );
        } else if let Some(std_dir) = std_opt {
            ui.label(format!("Standard ({})", std_dir.display()));
        } else {
            ui.label("Standard (system config directory)");
        }
        ui.label(
            egui::RichText::new(
                "Create an empty `textcrag.portable` file or `portable_data/` folder next to the executable to store settings and session state portably.",
            )
            .size(pal.m.font_sm)
            .color(pal.text_muted),
        );
    }
    changed
}

fn show_appearance_section(
    ui: &mut egui::Ui,
    cfg: &mut AppConfig,
    q: &str,
    pal: &ThemePalette,
) -> bool {
    let mut changed = false;
    if matches_filter(
        q,
        "appearance theme auto system dark light basalt monolith graphite slate limestone light high contrast",
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Theme:");
            egui::ComboBox::from_id_salt("theme_pick")
                .selected_text(cfg.theme.label())
                .show_ui(ui, |ui| {
                    for &t in ThemeKind::all() {
                        if menu_row(ui, Some(cfg.theme == t), t.label(), "", pal) {
                            cfg.theme = t;
                            changed = true;
                        }
                    }
                });
        });
    }
    if matches_filter(q, "appearance ui font size scale zoom menus tabs") {
        ui.horizontal_wrapped(|ui| {
            ui.label("UI Font Size / UI Scale:");
            if ui
                .add(
                    egui::Slider::new(&mut cfg.ui_font_size, 11.0..=24.0)
                        .step_by(1.0)
                        .suffix(" px"),
                )
                .changed()
            {
                changed = true;
            }
            if compact_button(ui, "Reset (14)", false, pal).clicked() {
                cfg.ui_font_size = 14.0;
                changed = true;
            }
        });
        ui.label(
            egui::RichText::new(
                "Scales menus, tabs, panels, and status bar independently of code editor font size.",
            )
            .size(pal.m.font_sm)
            .color(pal.text_muted),
        );
        ui.add_space(8.0);
    }
    if matches_filter(q, "show navigation bar breadcrumb")
        && ui
            .checkbox(&mut cfg.show_navigation_bar, "Show Navigation Bar")
            .changed()
    {
        changed = true;
    }
    if matches_filter(q, "show status bar footer")
        && ui
            .checkbox(&mut cfg.show_status_bar, "Show Status Bar")
            .changed()
    {
        changed = true;
    }
    if matches_filter(q, "compact nested folders single child project tree")
        && ui
            .checkbox(&mut cfg.compact_folders, "Compact Nested Folders")
            .changed()
    {
        changed = true;
    }
    if matches_filter(q, "reveal active file project tree")
        && ui
            .checkbox(
                &mut cfg.always_select_open_file,
                "Reveal Active File in Tree",
            )
            .changed()
    {
        changed = true;
    }
    if matches_filter(
        q,
        "group commit changes by directory commit panel folder tree",
    ) && ui
        .checkbox(
            &mut cfg.commit_group_by_directory,
            "Group Commit Changes by Directory",
        )
        .changed()
    {
        changed = true;
    }
    changed
}

fn show_editor_general_section(ui: &mut egui::Ui, cfg: &mut AppConfig, q: &str) -> bool {
    let mut changed = false;
    if matches_filter(
        q,
        "editor general smart keys auto pair brackets quotes surround selection backspace",
    ) && ui
        .checkbox(
            &mut cfg.smart_keys,
            "Smart Keys (auto-pair brackets/quotes, surround selection, smart backspace)",
        )
        .changed()
    {
        changed = true;
    }
    if matches_filter(q, "editor general soft wrap lines")
        && ui.checkbox(&mut cfg.soft_wrap, "Soft-wrap lines").changed()
    {
        changed = true;
    }
    if matches_filter(q, "editor general highlight usages identifier caret")
        && ui
            .checkbox(
                &mut cfg.highlight_identifier_under_caret,
                "Highlight usages of identifier at caret",
            )
            .changed()
    {
        changed = true;
    }
    changed
}

fn show_editor_tabs_section(ui: &mut egui::Ui, cfg: &mut AppConfig, q: &str) -> bool {
    let mut changed = false;
    if matches_filter(q, "editor tabs limit lru eviction") {
        ui.horizontal_wrapped(|ui| {
            ui.label("Tab limit (LRU eviction):");
            if ui
                .add(egui::DragValue::new(&mut cfg.tab_limit).range(1..=50))
                .changed()
            {
                changed = true;
            }
        });
    }
    if matches_filter(q, "editor tabs mark modified indicator asterisk dot") {
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        if ui
            .checkbox(
                &mut cfg.show_modified_asterisk,
                "Show modified indicator on tabs",
            )
            .changed()
        {
            changed = true;
        }
    }
    changed
}

fn show_editor_font_section(
    ui: &mut egui::Ui,
    cfg: &mut AppConfig,
    q: &str,
    pal: &ThemePalette,
) -> bool {
    crate::theme::sync_app_fonts(ui.ctx(), &cfg.editor_font_family);
    let mut changed = false;
    let show_font_family = matches_filter(q, "editor font family typeface monospace code");
    let show_font_sz = matches_filter(q, "editor font size");
    let show_lh = matches_filter(q, "editor font line height spacing multiplier");
    let show_hw = matches_filter(q, "editor font hard wrap guide column");
    if show_font_family {
        let system_fonts = crate::theme::available_system_mono_fonts();
        let trimmed = cfg.editor_font_family.trim().to_owned();
        let matched_family = if trimmed.is_empty() {
            None
        } else {
            system_fonts
                .iter()
                .find(|fam| fam.eq_ignore_ascii_case(&trimmed))
                .cloned()
        };
        let is_missing = !trimmed.is_empty() && matched_family.is_none();
        let selected_label = if trimmed.is_empty() {
            crate::theme::BUILTIN_EDITOR_FONT_LABEL.to_owned()
        } else if let Some(ref exact) = matched_family {
            exact.clone()
        } else {
            format!("{trimmed} (not installed)")
        };

        let combo_w = (250.0 * pal.m.scale)
            .min((ui.available_width() - 90.0).max(160.0))
            .max(160.0)
            .round();
        let mut font_changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Editor Font:");
            egui::ComboBox::from_id_salt("editor_font_family")
                .width(combo_w)
                .selected_text(selected_label)
                .show_ui(ui, |ui| {
                    if menu_row(
                        ui,
                        Some(trimmed.is_empty()),
                        crate::theme::BUILTIN_EDITOR_FONT_LABEL,
                        "",
                        pal,
                    ) {
                        cfg.editor_font_family.clear();
                        font_changed = true;
                        changed = true;
                    }
                    if !system_fonts.is_empty() {
                        ui.separator();
                        for fam in &system_fonts {
                            let is_sel = !trimmed.is_empty() && fam.eq_ignore_ascii_case(&trimmed);
                            if menu_row(ui, Some(is_sel), fam, "", pal) {
                                cfg.editor_font_family = fam.clone();
                                font_changed = true;
                                changed = true;
                            }
                        }
                    }
                });
        });
        if font_changed {
            crate::theme::sync_app_fonts(ui.ctx(), &cfg.editor_font_family);
        }
        if is_missing {
            ui.label(
                egui::RichText::new(format!(
                    "Font \"{trimmed}\" is not installed on this machine — using IBM Plex Mono."
                ))
                .size(pal.m.font_xs)
                .color(pal.warn_color),
            );
        }
        egui::Frame::NONE
            .fill(pal.editor_bg)
            .stroke(Stroke::new(1.0_f32, pal.border_dark))
            .corner_radius(CornerRadius::same(pal.control_radius))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("fn main() -> Result<(), Err> { /* 0O 1lI != */ }")
                            .font(FontId::monospace(cfg.font_size.clamp(9.0, 30.0)))
                            .color(pal.text_primary),
                    )
                    .wrap_mode(egui::TextWrapMode::Truncate),
                );
            });
    }
    if show_font_sz {
        ui.horizontal_wrapped(|ui| {
            ui.label("Editor Font Size:");
            if ui
                .add(
                    egui::DragValue::new(&mut cfg.font_size)
                        .speed(0.5)
                        .range(9.0..=30.0),
                )
                .changed()
            {
                changed = true;
            }
        });
    }
    if show_lh {
        ui.horizontal_wrapped(|ui| {
            ui.label("Line Height Multiplier:");
            if ui
                .add(
                    egui::DragValue::new(&mut cfg.line_spacing)
                        .speed(0.05)
                        .range(1.0..=2.0),
                )
                .changed()
            {
                changed = true;
            }
        });
    }
    if show_hw {
        ui.horizontal_wrapped(|ui| {
            ui.label("Hard-wrap Guide Column:");
            if ui
                .add(egui::DragValue::new(&mut cfg.hard_wrap_column).range(40..=240))
                .changed()
            {
                changed = true;
            }
        });
    }
    if show_font_family || show_font_sz || show_lh || show_hw {
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
    }
    if matches_filter(q, "gutter show line numbers")
        && ui
            .checkbox(&mut cfg.show_line_numbers, "Show Line Numbers")
            .changed()
    {
        changed = true;
    }
    if matches_filter(q, "gutter show indent guides")
        && ui
            .checkbox(&mut cfg.show_indent_guides, "Show Indent Guides")
            .changed()
    {
        changed = true;
    }
    if matches_filter(q, "gutter show whitespaces")
        && ui
            .checkbox(&mut cfg.show_whitespaces, "Show Whitespaces (· and →)")
            .changed()
    {
        changed = true;
    }
    if matches_filter(q, "gutter show hard wrap column guide")
        && ui
            .checkbox(&mut cfg.show_hard_wrap_guide, "Show Hard-Wrap Column Guide")
            .changed()
    {
        changed = true;
    }
    changed
}

fn paint_tree_group_header(ui: &mut egui::Ui, label: &str, pal: &ThemePalette) {
    let w = ui.available_width().max(100.0);
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(w, (pal.m.row_h * 0.92).round()), Sense::hover());
    let ic_x = rect.min.x + (11.0 * pal.m.scale).round();
    paint_icon(
        ui.painter(),
        Pos2::new(ic_x, rect.center().y),
        (pal.m.icon_sz * 0.72).max(11.0),
        UiIcon::ChevronDown,
        pal.text_muted,
    );
    let text_x = rect.min.x + (22.0 * pal.m.scale).round();
    let clip = Rect::from_min_max(
        Pos2::new(text_x, rect.min.y),
        Pos2::new(rect.max.x - 4.0, rect.max.y),
    )
    .intersect(ui.clip_rect());
    ui.painter().with_clip_rect(clip).text(
        Pos2::new(text_x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(pal.m.font_sm),
        pal.text_muted,
    );
}

fn paint_tree_item(
    ui: &mut egui::Ui,
    sec: SettingsSection,
    selected: bool,
    query_lower: &str,
    indented: bool,
    pal: &ThemePalette,
) -> bool {
    let w = ui.available_width().max(100.0);
    let row_h = (pal.m.row_h + 2.0).round();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::click());
    paint_list_row_bg(
        ui.painter(),
        rect,
        Vec2::new(4.0, 1.0),
        selected,
        true,
        resp.hovered(),
        pal,
    );
    let matched = !query_lower.is_empty()
        && (sec.tree_label().to_ascii_lowercase().contains(query_lower)
            || sec.search_keywords().contains(query_lower));
    let col = if selected {
        pal.row_fg(true, true, pal.text_primary)
    } else if matched {
        pal.warn_color
    } else {
        pal.text_primary
    };
    let x_pad = if indented {
        (32.0 * pal.m.scale).round()
    } else {
        (22.0 * pal.m.scale).round()
    };
    let clip = Rect::from_min_max(
        Pos2::new(rect.min.x + x_pad, rect.min.y),
        Pos2::new(rect.max.x - 8.0, rect.max.y),
    )
    .intersect(ui.clip_rect());
    let font = if selected {
        font_ui_medium(pal.m.font_sm)
    } else {
        FontId::proportional(pal.m.font_sm)
    };
    ui.painter().with_clip_rect(clip).text(
        Pos2::new(rect.min.x + x_pad, rect.center().y),
        egui::Align2::LEFT_CENTER,
        sec.tree_label(),
        font,
        col,
    );
    resp.clicked()
}

#[cfg(test)]
mod tests;
