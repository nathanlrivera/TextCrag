//! Top Menu Bar (`File  Edit  View  Navigate  Git  Window  Help`).

use super::{menu_header, menu_row, menu_separator, menu_submenu};
use crate::theme::{measure_shortcut_keycaps_width, paint_shortcut_keycaps, ThemePalette};
use crate::widgets::icons::{paint_icon, UiIcon};
use crag_core::{ActionId, AppConfig, FileEncoding, KeymapRegistry, LineEnding, TextBuffer};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::path::PathBuf;

/// Borrowed inputs for rendering the top menu bar.
pub(crate) struct MenuBarContext<'a> {
    pub(crate) keymap: &'a KeymapRegistry,
    pub(crate) cfg: &'a AppConfig,
    pub(crate) git_active: bool,
    pub(crate) active_buf: Option<&'a TextBuffer>,
    pub(crate) column_mode: bool,
    pub(crate) pal: &'a ThemePalette,
}

#[derive(Default)]
pub(crate) struct MenuBarOutput {
    pub(crate) dispatched: Vec<ActionId>,
    pub(crate) open_recent_project: Option<PathBuf>,
    pub(crate) clear_recent_projects: bool,
    pub(crate) set_encoding: Option<FileEncoding>,
    pub(crate) set_line_ending: Option<LineEnding>,
}

/// Declarative menu descriptor for static action rows, separators, and submenus.
#[derive(Clone, Copy)]
pub(crate) enum MenuEntry {
    Action(&'static str, ActionId),
    Separator,
    Submenu(&'static str, &'static [MenuEntry]),
}

pub(crate) const FIND_SUBMENU: &[MenuEntry] = &[
    MenuEntry::Action("Find...", ActionId::FindInFile),
    MenuEntry::Action("Replace...", ActionId::ReplaceInFile),
    MenuEntry::Action("Find Next Occurrence", ActionId::FindNext),
    MenuEntry::Action("Find Previous Occurrence", ActionId::FindPrev),
    MenuEntry::Separator,
    MenuEntry::Action("Select All Matches", ActionId::SelectAllOccurrences),
    MenuEntry::Action("Add Next Match to Selection", ActionId::AddNextOccurrence),
    MenuEntry::Action("Skip Last Occurrence", ActionId::UnselectOccurrence),
    MenuEntry::Separator,
    MenuEntry::Action("Find in Files...", ActionId::FindInFiles),
    MenuEntry::Action("Replace in Files...", ActionId::ReplaceInFiles),
    MenuEntry::Separator,
    MenuEntry::Action(
        "Open Filter Results in New Tab",
        ActionId::ExportFilteredLinesToNewTab,
    ),
];

pub(crate) const JSON_SUBMENU: &[MenuEntry] = &[
    MenuEntry::Action("Format JSON", ActionId::FormatJson),
    MenuEntry::Action("Sort JSON Keys", ActionId::SortJsonKeys),
    MenuEntry::Action("Minify JSON", ActionId::MinifyJson),
    MenuEntry::Separator,
    MenuEntry::Action("Copy JSON Path at Caret", ActionId::CopyJsonPath),
    MenuEntry::Action("Fold / Unfold JSON Container", ActionId::FoldJsonAtCaret),
];

pub(crate) const SORT_LINES_SUBMENU: &[MenuEntry] = &[
    MenuEntry::Action("Sort Lines (A-Z)", ActionId::SortLinesAsc),
    MenuEntry::Action("Sort Lines (Z-A)", ActionId::SortLinesDesc),
    MenuEntry::Action("Reverse Lines", ActionId::ReverseLines),
    MenuEntry::Action("Delete Duplicate Lines", ActionId::DeleteDuplicateLines),
];

pub(crate) const CONVERT_INDENTS_SUBMENU: &[MenuEntry] = &[
    MenuEntry::Action("To Spaces", ActionId::ConvertIndentsToSpaces),
    MenuEntry::Action("To Tabs", ActionId::ConvertIndentsToTabs),
];

pub(crate) const PANELS_SUBMENU: &[MenuEntry] = &[
    MenuEntry::Action("Project", ActionId::ToggleProjectPanel),
    MenuEntry::Action("Commit", ActionId::ToggleCommitPanel),
    MenuEntry::Action("Git", ActionId::ToggleGitPanel),
    MenuEntry::Action("Find", ActionId::ToggleFindPanel),
];

pub(crate) const FOLDING_SUBMENU: &[MenuEntry] = &[
    MenuEntry::Action("Expand", ActionId::ExpandRegion),
    MenuEntry::Action("Collapse", ActionId::CollapseRegion),
    MenuEntry::Action("Expand All", ActionId::ExpandAll),
    MenuEntry::Action("Collapse All", ActionId::CollapseAll),
];

const BOOKMARKS_SUBMENU: &[MenuEntry] = &[
    MenuEntry::Action("Toggle Bookmark", ActionId::ToggleBookmark),
    MenuEntry::Action("Next Bookmark", ActionId::NextBookmark),
    MenuEntry::Action("Previous Bookmark", ActionId::PrevBookmark),
    MenuEntry::Separator,
    MenuEntry::Action("Clear Bookmarks in File", ActionId::ClearBookmarks),
];

pub(crate) const NAVIGATE_MENU: &[MenuEntry] = &[
    MenuEntry::Action("Back", ActionId::NavigateBack),
    MenuEntry::Action("Forward", ActionId::NavigateForward),
    MenuEntry::Separator,
    MenuEntry::Action("Search All", ActionId::SearchAll),
    MenuEntry::Action("File...", ActionId::GotoFile),
    MenuEntry::Action("Line:Column...", ActionId::GotoLine),
    MenuEntry::Separator,
    MenuEntry::Action("Go to Last Edit", ActionId::LastEditLocation),
    MenuEntry::Submenu("Bookmarks", BOOKMARKS_SUBMENU),
    MenuEntry::Separator,
    MenuEntry::Action("Go to Matching Bracket", ActionId::MoveToMatchingBrace),
    MenuEntry::Action("Go to Block Start", ActionId::MoveToCodeBlockStart),
    MenuEntry::Action("Go to Block End", ActionId::MoveToCodeBlockEnd),
];

const GIT_CURRENT_FILE_SUBMENU: &[MenuEntry] = &[
    MenuEntry::Action("Show Diff", ActionId::CompareFiles),
    MenuEntry::Action("Revert Lines", ActionId::GitRevertLines),
    MenuEntry::Action("Show Blame", ActionId::GitShowBlame),
    MenuEntry::Separator,
    MenuEntry::Action("Next Change", ActionId::NextVcsChange),
    MenuEntry::Action("Previous Change", ActionId::PrevVcsChange),
];

const GIT_UNCOMMITTED_SUBMENU: &[MenuEntry] = &[
    MenuEntry::Action("Stash Changes...", ActionId::GitStashChanges),
    MenuEntry::Action("Unstash Changes...", ActionId::GitUnstashChanges),
    MenuEntry::Action("Revert Lines", ActionId::GitRevertLines),
];

pub(crate) const GIT_ACTIVE_MENU: &[MenuEntry] = &[
    MenuEntry::Action("Commit...", ActionId::GitCommit),
    MenuEntry::Action("Push...", ActionId::GitPush),
    MenuEntry::Action("Pull...", ActionId::GitPull),
    MenuEntry::Action("Fetch", ActionId::GitFetch),
    MenuEntry::Separator,
    MenuEntry::Action("Branches...", ActionId::GitBranchesPopup),
    MenuEntry::Separator,
    MenuEntry::Submenu("Current File", GIT_CURRENT_FILE_SUBMENU),
    MenuEntry::Submenu("Uncommitted Changes", GIT_UNCOMMITTED_SUBMENU),
];

pub(crate) const WINDOW_EDITOR_TABS_SUBMENU: &[MenuEntry] = &[
    MenuEntry::Action("Select Next Tab", ActionId::NextTab),
    MenuEntry::Action("Select Previous Tab", ActionId::PrevTab),
    MenuEntry::Separator,
    MenuEntry::Action("Close Tab", ActionId::CloseTab),
    MenuEntry::Action("Close Other Tabs", ActionId::CloseOtherTabs),
    MenuEntry::Action("Close All Tabs", ActionId::CloseAllTabs),
    MenuEntry::Action("Close Saved Tabs", ActionId::CloseUnmodifiedTabs),
    MenuEntry::Action("Reopen Closed Tab", ActionId::ReopenClosedTab),
    MenuEntry::Separator,
    MenuEntry::Action("Split Right", ActionId::SplitRight),
    MenuEntry::Action("Split Down", ActionId::SplitDown),
    MenuEntry::Action("Merge Splits", ActionId::Unsplit),
    MenuEntry::Action("Focus Next Split", ActionId::FocusNextSplit),
];

const HELP_MENU: &[MenuEntry] = &[
    MenuEntry::Action("Command Palette...", ActionId::CommandPalette),
    MenuEntry::Action("Keymap Reference...", ActionId::OpenKeymapReference),
    MenuEntry::Separator,
    MenuEntry::Action("About TextCrag", ActionId::AboutTextCrag),
];

fn render_menu_entries(
    ui: &mut Ui,
    ctx: &MenuBarContext<'_>,
    entries: &[MenuEntry],
    out: &mut MenuBarOutput,
) {
    for entry in entries {
        match entry {
            MenuEntry::Action(label, act) => act_item(ui, ctx, label, *act, out),
            MenuEntry::Separator => menu_separator(ui, ctx.pal),
            MenuEntry::Submenu(title, children) => {
                menu_submenu(ui, title, ctx.pal, |ui| {
                    render_menu_entries(ui, ctx, children, out);
                });
            }
        }
    }
}

/// Renders a spacious, commercial-grade top-level menu bar button (`File`, `Edit`, `View`, ...)
/// with generous `10px` horizontal padding, crisp `CornerRadius::same(4)` hover/open pill,
/// and `Alt`-held mnemonic underline.
pub(super) fn top_menu_bar_button(
    ui: &mut Ui,
    title: &str,
    mnemonic_idx: usize,
    show_underline: bool,
    pal: &ThemePalette,
    add_contents: impl FnOnce(&mut Ui),
) {
    let font = FontId::proportional(pal.m.font_md);
    let galley = ui
        .painter()
        .layout_no_wrap(title.to_string(), font.clone(), Color32::PLACEHOLDER);
    let pad_x = (11.0 * pal.m.scale).round();
    let btn_w = (galley.size().x + pad_x * 2.0).round();
    let btn_h = (pal.m.menu_bar_h - 8.0).round().max(24.0);

    let btn = egui::Button::new(
        egui::RichText::new(title)
            .font(font.clone())
            .color(Color32::TRANSPARENT),
    )
    .min_size(Vec2::new(btn_w, btn_h))
    .fill(Color32::TRANSPARENT)
    .stroke(Stroke::NONE)
    .frame(false);
    let mut menu_open = false;
    let inner_resp = egui::menu::menu_custom_button(ui, btn, |ui| {
        menu_open = true;
        ui.spacing_mut().item_spacing.y = 0.0;
        add_contents(ui);
    });
    let resp = inner_resp.response;
    let is_open = menu_open || inner_resp.inner.is_some();

    let text_col = if is_open {
        ui.painter().rect_filled(
            resp.rect,
            CornerRadius::same(pal.control_radius),
            pal.header_focused,
        );
        ui.painter().rect_stroke(
            resp.rect,
            CornerRadius::same(pal.control_radius),
            Stroke::new(1.0_f32, pal.border_control),
            egui::StrokeKind::Inside,
        );
        pal.header_fg(true)
    } else if resp.hovered() {
        ui.painter().rect_filled(
            resp.rect,
            CornerRadius::same(pal.control_radius),
            pal.stripe_hover,
        );
        pal.text_bright
    } else {
        pal.text_primary
    };

    let text_pos = Pos2::new(
        (resp.rect.center().x - galley.size().x * 0.5).round(),
        (resp.rect.center().y - galley.size().y * 0.5).round(),
    );
    let g_h = galley.size().y;
    ui.painter().galley(text_pos, galley, text_col);

    if show_underline {
        let prefix: String = title.chars().take(mnemonic_idx).collect();
        if let Some(ch) = title.chars().nth(mnemonic_idx) {
            let pre_w = if prefix.is_empty() {
                0.0
            } else {
                ui.painter()
                    .layout_no_wrap(prefix, font.clone(), text_col)
                    .size()
                    .x
            };
            let ch_w = ui
                .painter()
                .layout_no_wrap(ch.to_string(), font, text_col)
                .size()
                .x;
            let uy = text_pos.y + g_h - 1.5;
            ui.painter().line_segment(
                [
                    Pos2::new(text_pos.x + pre_w, uy),
                    Pos2::new(text_pos.x + pre_w + ch_w, uy),
                ],
                Stroke::new(1.0_f32, text_col),
            );
        }
    }
}

fn act_item(
    ui: &mut Ui,
    ctx: &MenuBarContext<'_>,
    label: &str,
    act: ActionId,
    out: &mut MenuBarOutput,
) {
    let sc = ctx.keymap.shortcut_label(act);
    if menu_row(ui, None, label, &sc, ctx.pal) {
        out.dispatched.push(act);
        ui.close_menu();
    }
}

fn toggle_item(
    ui: &mut Ui,
    ctx: &MenuBarContext<'_>,
    checked: bool,
    label: &str,
    act: ActionId,
    out: &mut MenuBarOutput,
) {
    let sc = ctx.keymap.shortcut_label(act);
    if menu_row(ui, Some(checked), label, &sc, ctx.pal) {
        out.dispatched.push(act);
        ui.close_menu();
    }
}

fn show_file_menu(ui: &mut Ui, ctx: &MenuBarContext<'_>, alt_held: bool, out: &mut MenuBarOutput) {
    let pal = ctx.pal;
    let cfg = ctx.cfg;
    let active_buf = ctx.active_buf;
    top_menu_bar_button(ui, "File", 0, alt_held, pal, |ui| {
        menu_submenu(ui, "New", pal, |ui| {
            act_item(ui, ctx, "File...", ActionId::NewFile, out);
            act_item(ui, ctx, "Directory...", ActionId::NewDirectory, out);
        });
        act_item(ui, ctx, "Open File...", ActionId::OpenFile, out);
        act_item(
            ui,
            ctx,
            "Open Folder / Project...",
            ActionId::OpenFolder,
            out,
        );
        menu_submenu(ui, "Open Recent", pal, |ui| {
            if cfg.recent_projects.is_empty() {
                menu_header(ui, "No recent projects", pal);
            } else {
                for p in &cfg.recent_projects {
                    let name = p.file_name().map_or_else(
                        || p.display().to_string(),
                        |s| s.to_string_lossy().into_owned(),
                    );
                    let hint = p.display().to_string();
                    if menu_row(ui, None, &name, &hint, pal) {
                        out.open_recent_project = Some(p.clone());
                        ui.close_menu();
                    }
                }
                menu_separator(ui, pal);
                if menu_row(ui, None, "Clear List", "", pal) {
                    out.clear_recent_projects = true;
                    ui.close_menu();
                }
            }
        });
        act_item(ui, ctx, "Close Project", ActionId::CloseProject, out);
        menu_separator(ui, pal);
        act_item(ui, ctx, "Settings...", ActionId::Settings, out);
        menu_submenu(ui, "File Properties", pal, |ui| {
            let cur_enc = active_buf.map(|b| b.encoding);
            let cur_le = active_buf.map(|b| b.line_ending);
            let is_ro = active_buf.is_some_and(|b| b.read_only);
            menu_submenu(ui, "File Encoding", pal, |ui| {
                for &enc in FileEncoding::all() {
                    if menu_row(ui, Some(cur_enc == Some(enc)), enc.label(), "", pal) {
                        out.set_encoding = Some(enc);
                        ui.close_menu();
                    }
                }
            });
            menu_submenu(ui, "Line Separators", pal, |ui| {
                for le in [LineEnding::Lf, LineEnding::CrLf, LineEnding::Cr] {
                    if menu_row(ui, Some(cur_le == Some(le)), le.label(), "", pal) {
                        out.set_line_ending = Some(le);
                        ui.close_menu();
                    }
                }
            });
            menu_separator(ui, pal);
            toggle_item(
                ui,
                ctx,
                is_ro,
                "Toggle Read-Only",
                ActionId::ToggleActiveFileReadOnly,
                out,
            );
        });
        menu_separator(ui, pal);
        act_item(ui, ctx, "Save", ActionId::Save, out);
        act_item(ui, ctx, "Save As...", ActionId::SaveAs, out);
        act_item(ui, ctx, "Save All", ActionId::SaveAll, out);
        act_item(
            ui,
            ctx,
            "Reload Files from Disk",
            ActionId::ReloadAllFromDisk,
            out,
        );
        toggle_item(
            ui,
            ctx,
            cfg.auto_save_on_focus_loss || cfg.auto_save_idle_enabled,
            "Save Files Automatically",
            ActionId::ToggleAutoSave,
            out,
        );
        menu_separator(ui, pal);
        act_item(ui, ctx, "Exit", ActionId::ExitApp, out);
    });
}

fn show_edit_menu(ui: &mut Ui, ctx: &MenuBarContext<'_>, alt_held: bool, out: &mut MenuBarOutput) {
    let pal = ctx.pal;
    top_menu_bar_button(ui, "Edit", 0, alt_held, pal, |ui| {
        const TOP_ENTRIES: &[MenuEntry] = &[
            MenuEntry::Action("Undo", ActionId::Undo),
            MenuEntry::Action("Redo", ActionId::Redo),
            MenuEntry::Separator,
            MenuEntry::Action("Cut", ActionId::Cut),
            MenuEntry::Action("Copy", ActionId::Copy),
            MenuEntry::Action("Copy Relative Path", ActionId::CopyPathReference),
            MenuEntry::Action("Paste", ActionId::Paste),
            MenuEntry::Separator,
            MenuEntry::Submenu("Find", FIND_SUBMENU),
            MenuEntry::Separator,
        ];
        const BOTTOM_ENTRIES: &[MenuEntry] = &[
            MenuEntry::Action("Select All", ActionId::SelectAll),
            MenuEntry::Action("Expand Selection", ActionId::ExpandSelection),
            MenuEntry::Action("Shrink Selection", ActionId::ShrinkSelection),
            MenuEntry::Separator,
            MenuEntry::Action("Toggle Case", ActionId::ToggleCase),
            MenuEntry::Action("Join Lines", ActionId::SmartJoinLines),
            MenuEntry::Action(
                "Duplicate Line or Selection",
                ActionId::DuplicateLineOrSelection,
            ),
            MenuEntry::Action("Delete Line", ActionId::DeleteLine),
            MenuEntry::Action("Move Line Up", ActionId::MoveLineUp),
            MenuEntry::Action("Move Line Down", ActionId::MoveLineDown),
            MenuEntry::Action("Toggle Line Comment", ActionId::ToggleLineComment),
            MenuEntry::Separator,
            MenuEntry::Submenu("JSON", JSON_SUBMENU),
            MenuEntry::Submenu("Sort Lines", SORT_LINES_SUBMENU),
            MenuEntry::Submenu("Convert Indents", CONVERT_INDENTS_SUBMENU),
        ];
        render_menu_entries(ui, ctx, TOP_ENTRIES, out);
        toggle_item(
            ui,
            ctx,
            ctx.column_mode,
            "Column Selection Mode",
            ActionId::ToggleColumnSelectionMode,
            out,
        );
        render_menu_entries(ui, ctx, BOTTOM_ENTRIES, out);
    });
}

fn show_view_menu(ui: &mut Ui, ctx: &MenuBarContext<'_>, alt_held: bool, out: &mut MenuBarOutput) {
    let pal = ctx.pal;
    let cfg = ctx.cfg;
    top_menu_bar_button(ui, "View", 0, alt_held, pal, |ui| {
        menu_submenu(ui, "Panels", pal, |ui| {
            render_menu_entries(ui, ctx, PANELS_SUBMENU, out);
        });
        menu_submenu(ui, "Appearance", pal, |ui| {
            toggle_item(
                ui,
                ctx,
                cfg.show_navigation_bar,
                "Navigation Bar",
                ActionId::ToggleNavigationBar,
                out,
            );
            toggle_item(
                ui,
                ctx,
                cfg.show_status_bar,
                "Status Bar",
                ActionId::ToggleStatusBar,
                out,
            );
            menu_separator(ui, pal);
            act_item(ui, ctx, "Zoom In UI", ActionId::ZoomInUi, out);
            act_item(ui, ctx, "Zoom Out UI", ActionId::ZoomOutUi, out);
            act_item(ui, ctx, "Reset UI Scale", ActionId::ResetUiZoom, out);
        });
        const COMPARE_ENTRIES: &[MenuEntry] = &[
            MenuEntry::Separator,
            MenuEntry::Action("Compare With...", ActionId::CompareFiles),
            MenuEntry::Action(
                "Compare File with Editor...",
                ActionId::CompareFileWithEditor,
            ),
            MenuEntry::Action("Compare with Clipboard", ActionId::CompareWithClipboard),
            MenuEntry::Separator,
            MenuEntry::Submenu("Folding", FOLDING_SUBMENU),
        ];
        render_menu_entries(ui, ctx, COMPARE_ENTRIES, out);
        menu_submenu(ui, "Active Editor", pal, |ui| {
            toggle_item(
                ui,
                ctx,
                cfg.soft_wrap,
                "Soft-Wrap",
                ActionId::ToggleSoftWrap,
                out,
            );
            toggle_item(
                ui,
                ctx,
                cfg.show_whitespaces,
                "Show Whitespaces",
                ActionId::ToggleShowWhitespaces,
                out,
            );
            toggle_item(
                ui,
                ctx,
                cfg.show_line_numbers,
                "Show Line Numbers",
                ActionId::ToggleLineNumbers,
                out,
            );
            toggle_item(
                ui,
                ctx,
                cfg.show_indent_guides,
                "Show Indent Guides",
                ActionId::ToggleIndentGuides,
                out,
            );
            toggle_item(
                ui,
                ctx,
                cfg.subword_navigation,
                "Use Subword Navigation",
                ActionId::ToggleSubwordNavigation,
                out,
            );
            menu_separator(ui, pal);
            act_item(
                ui,
                ctx,
                "Follow Log Tail (Live Stream)",
                ActionId::ToggleFollowTail,
                out,
            );
        });
    });
}

fn show_navigate_menu(
    ui: &mut Ui,
    ctx: &MenuBarContext<'_>,
    alt_held: bool,
    out: &mut MenuBarOutput,
) {
    top_menu_bar_button(ui, "Navigate", 0, alt_held, ctx.pal, |ui| {
        render_menu_entries(ui, ctx, NAVIGATE_MENU, out);
    });
}

fn show_git_menu(ui: &mut Ui, ctx: &MenuBarContext<'_>, alt_held: bool, out: &mut MenuBarOutput) {
    top_menu_bar_button(ui, "Git", 0, alt_held, ctx.pal, |ui| {
        if ctx.git_active {
            render_menu_entries(ui, ctx, GIT_ACTIVE_MENU, out);
        } else {
            act_item(
                ui,
                ctx,
                "Initialize Git Repository (git init)...",
                ActionId::GitInitRepo,
                out,
            );
        }
    });
}

fn show_window_menu(
    ui: &mut Ui,
    ctx: &MenuBarContext<'_>,
    alt_held: bool,
    out: &mut MenuBarOutput,
) {
    top_menu_bar_button(ui, "Window", 0, alt_held, ctx.pal, |ui| {
        menu_submenu(ui, "Editor Tabs", ctx.pal, |ui| {
            render_menu_entries(ui, ctx, WINDOW_EDITOR_TABS_SUBMENU, out);
        });
    });
}

fn show_help_menu(ui: &mut Ui, ctx: &MenuBarContext<'_>, alt_held: bool, out: &mut MenuBarOutput) {
    top_menu_bar_button(ui, "Help", 0, alt_held, ctx.pal, |ui| {
        render_menu_entries(ui, ctx, HELP_MENU, out);
    });
}

/// Renders the Top Menu Bar: `File  Edit  View  Navigate  Git  Window  Help`.
pub(crate) fn show_menu_bar(ui: &mut Ui, ctx: &MenuBarContext<'_>) -> MenuBarOutput {
    let mut out = MenuBarOutput::default();
    let alt_held = ui.input(|i| i.modifiers.alt && !i.modifiers.ctrl && !i.modifiers.shift);
    let pal = ctx.pal;

    let bar_rect = ui.max_rect();
    ui.painter().line_segment(
        [
            Pos2::new(bar_rect.min.x, bar_rect.max.y - 0.5),
            Pos2::new(bar_rect.max.x, bar_rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );
    let inset_x = (12.0 * pal.m.scale).round();
    let inner_rect = Rect::from_min_max(
        Pos2::new(bar_rect.min.x + inset_x, bar_rect.min.y),
        Pos2::new(bar_rect.max.x - inset_x, bar_rect.max.y - 1.0),
    );
    let mut bar_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut bar_ui;
    egui::menu::bar(ui, |ui| {
        ui.spacing_mut().item_spacing.x = (6.0 * pal.m.scale).round();
        show_file_menu(ui, ctx, alt_held, &mut out);
        show_edit_menu(ui, ctx, alt_held, &mut out);
        show_view_menu(ui, ctx, alt_held, &mut out);
        show_navigate_menu(ui, ctx, alt_held, &mut out);
        show_git_menu(ui, ctx, alt_held, &mut out);
        show_window_menu(ui, ctx, alt_held, &mut out);
        show_help_menu(ui, ctx, alt_held, &mut out);

        // Right-aligned Search All quick-trigger chip (when room permits)
        let sc = ctx.keymap.shortcut_label(ActionId::SearchAll);
        if ui.available_width() > (180.0 * pal.m.scale) {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let chip_h = (pal.m.menu_bar_h - 8.0).max(24.0);
                let lbl_font = FontId::proportional(pal.m.font_xs);
                let lbl_g = ui.painter().layout_no_wrap(
                    "Search All...".to_string(),
                    lbl_font,
                    Color32::PLACEHOLDER,
                );
                let sc_w = measure_shortcut_keycaps_width(ui.painter(), &sc, pal);
                let sc_gap = if sc_w > 0.0 { 12.0 } else { 0.0 };
                let ic_sz = (pal.m.icon_sz - 3.0).max(11.0);
                let chip_w = (10.0 + ic_sz + 8.0 + lbl_g.size().x + sc_gap + sc_w + 8.0).round();
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(chip_w, chip_h), Sense::click());
                let fill = if resp.hovered() {
                    pal.stripe_hover
                } else {
                    pal.chip_bg
                };
                let stroke = if resp.hovered() {
                    Stroke::new(1.0_f32, pal.border_control)
                } else {
                    Stroke::new(1.0_f32, pal.chip_border)
                };
                let rad = CornerRadius::same(pal.control_radius);
                ui.painter().rect_filled(rect, rad, fill);
                ui.painter()
                    .rect_stroke(rect, rad, stroke, egui::StrokeKind::Inside);
                let fg = if resp.hovered() {
                    pal.text_primary
                } else {
                    pal.text_muted
                };
                let ic_center = Pos2::new(rect.min.x + 10.0 + ic_sz * 0.5, rect.center().y);
                paint_icon(ui.painter(), ic_center, ic_sz, UiIcon::Search, fg);
                ui.painter().galley(
                    Pos2::new(
                        ic_center.x + ic_sz * 0.5 + 8.0,
                        (rect.center().y - lbl_g.size().y * 0.5).round(),
                    ),
                    lbl_g,
                    fg,
                );
                if !sc.is_empty() {
                    let _ = paint_shortcut_keycaps(
                        ui.painter(),
                        rect.max.x - 6.0,
                        rect.center().y,
                        &sc,
                        pal,
                    );
                }
                if resp.on_hover_text("Search All Files & Actions").clicked() {
                    out.dispatched.push(ActionId::SearchAll);
                }
            });
        }
    });

    out
}
