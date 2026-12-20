//! Breadcrumb Navigation Bar and Interactive Footer Status Bar.

use super::breadcrumbs::CachedBreadcrumbs;
use super::{
    compact_pill_menu_button, menu_header, menu_icon_row, menu_row, menu_separator,
    status_bar_pill_button,
};
use crate::platform_shell::{reveal_in_os_label, CopyPathKind};
use crate::theme::{font_ui_medium, ThemePalette};
use crate::widgets::icons::{paint_file_or_image_icon, paint_icon, UiIcon};
use crate::widgets::image_viewer::format_byte_size;
use crag_core::{AppConfig, CaretSet, FileEncoding, IndentStyle, LineEnding, TextBuffer};
use crag_syntax::LanguageId;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(test)]
thread_local! {
    static NAV_BAR_IS_DIR_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn nav_bar_is_dir_probes() -> usize {
    NAV_BAR_IS_DIR_PROBES.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(super) fn reset_nav_bar_is_dir_probes() {
    NAV_BAR_IS_DIR_PROBES.with(|c| c.set(0));
}

pub(super) const PULL_BUTTON_TOOLTIP: &str = "Pull changes";
pub(super) const GOTO_LINE_TOOLTIP: &str = "Go to Line : Column";

struct StatusSyncPillSpec<'a> {
    icon: UiIcon,
    badge: Option<(String, Color32)>,
    tooltip: &'a str,
    enabled: bool,
    pill_h: f32,
}

fn status_bar_git_sync_button(
    ui: &mut Ui,
    spec: &StatusSyncPillSpec<'_>,
    pal: &ThemePalette,
) -> bool {
    let sync_ic_sz = (pal.m.icon_sz - 2.0).max(13.0);
    let pad_x = 5.0_f32;
    let gap = 3.0_f32;
    let galley = spec.badge.as_ref().map(|(text, _)| {
        ui.painter().layout_no_wrap(
            text.clone(),
            font_ui_medium(pal.m.font_xs),
            Color32::PLACEHOLDER,
        )
    });
    let width = match &galley {
        Some(g) => (pad_x + sync_ic_sz + gap + g.size().x + pad_x)
            .round()
            .max(spec.pill_h + 2.0),
        None => spec.pill_h + 2.0,
    };
    let sense = if spec.enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, spec.pill_h), sense);
    let highlighted = spec.enabled && (resp.hovered() || resp.has_focus());
    if highlighted {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(pal.control_radius),
            pal.stripe_hover,
        );
    }
    if spec.enabled && resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(pal.control_radius),
            Stroke::new(1.0_f32, pal.text_accent),
            egui::StrokeKind::Inside,
        );
    }
    let base_ic_col = if highlighted {
        pal.text_bright
    } else if let Some((_, accent)) = &spec.badge {
        *accent
    } else {
        pal.text_muted
    };
    let ic_col = if spec.enabled {
        base_ic_col
    } else {
        base_ic_col.gamma_multiply(0.45)
    };
    let ic_center = match &galley {
        Some(_) => Pos2::new(rect.min.x + pad_x + sync_ic_sz * 0.5, rect.center().y),
        None => rect.center(),
    };
    paint_icon(ui.painter(), ic_center, sync_ic_sz, spec.icon, ic_col);
    if let (Some(g), Some((_, accent))) = (galley, &spec.badge) {
        let base_txt_col = if highlighted {
            pal.text_bright
        } else {
            *accent
        };
        let txt_col = if spec.enabled {
            base_txt_col
        } else {
            base_txt_col.gamma_multiply(0.45)
        };
        ui.painter().galley(
            Pos2::new(
                rect.min.x + pad_x + sync_ic_sz + gap,
                (rect.center().y - g.size().y * 0.5).round(),
            ),
            g,
            txt_col,
        );
    }
    let resp = resp.on_hover_text(spec.tooltip);
    spec.enabled && resp.clicked()
}

fn paint_status_sep(ui: &mut Ui, pal: &ThemePalette) {
    let (r, _) = ui.allocate_exact_size(
        Vec2::new(
            (14.0 * pal.m.scale).round(),
            (pal.m.status_bar_h - 12.0).max(12.0),
        ),
        Sense::hover(),
    );
    ui.painter().line_segment(
        [
            Pos2::new(r.center().x, r.min.y),
            Pos2::new(r.center().x, r.max.y),
        ],
        Stroke::new(1.0_f32, pal.border_light.gamma_multiply(0.55)),
    );
}

/// Actions emitted by a single frame of [`show_navigation_bar`].
#[derive(Debug, Default)]
pub(crate) struct NavBarAction {
    pub(crate) open_file: Option<PathBuf>,
    pub(crate) copy_path: Option<(PathBuf, CopyPathKind)>,
    pub(crate) reveal_in_project: Option<PathBuf>,
    pub(crate) reveal_in_os: Option<PathBuf>,
    pub(crate) open_in_terminal: Option<PathBuf>,
    pub(crate) find_in_folder: Option<PathBuf>,
    pub(crate) new_file_in_dir: Option<PathBuf>,
    pub(crate) new_dir_in_dir: Option<PathBuf>,
}

struct BreadcrumbMenuSpec<'a> {
    path: &'a Path,
    is_dir: bool,
    is_root: bool,
    popup_id: Option<egui::Id>,
}

fn close_breadcrumb_menu(ui: &Ui, popup_id: Option<egui::Id>) {
    match popup_id {
        Some(id) => egui::Popup::close_id(ui.ctx(), id),
        None => ui.close(),
    }
}

fn render_breadcrumb_context_menu_items(
    ui: &mut Ui,
    spec: &BreadcrumbMenuSpec<'_>,
    pal: &ThemePalette,
    act: &mut NavBarAction,
) {
    let BreadcrumbMenuSpec {
        path,
        is_dir,
        is_root,
        popup_id,
    } = *spec;
    if menu_row(ui, None, "Copy Path", "", pal) {
        act.copy_path = Some((path.to_path_buf(), CopyPathKind::Absolute));
        close_breadcrumb_menu(ui, popup_id);
    }
    if !is_root && menu_row(ui, None, "Copy Relative Path", "", pal) {
        act.copy_path = Some((path.to_path_buf(), CopyPathKind::Relative));
        close_breadcrumb_menu(ui, popup_id);
    }
    if menu_row(ui, None, "Copy Name", "", pal) {
        act.copy_path = Some((path.to_path_buf(), CopyPathKind::FileName));
        close_breadcrumb_menu(ui, popup_id);
    }
    menu_separator(ui, pal);
    if menu_row(ui, None, "Reveal in Project Panel", "", pal) {
        act.reveal_in_project = Some(path.to_path_buf());
        close_breadcrumb_menu(ui, popup_id);
    }
    if menu_row(ui, None, reveal_in_os_label(), "", pal) {
        act.reveal_in_os = Some(path.to_path_buf());
        close_breadcrumb_menu(ui, popup_id);
    }
    if is_dir {
        menu_separator(ui, pal);
        if menu_row(ui, None, "Find in Folder...", "", pal) {
            act.find_in_folder = Some(path.to_path_buf());
            close_breadcrumb_menu(ui, popup_id);
        }
        if menu_row(ui, None, "New File...", "", pal) {
            act.new_file_in_dir = Some(path.to_path_buf());
            close_breadcrumb_menu(ui, popup_id);
        }
        if menu_row(ui, None, "New Directory...", "", pal) {
            act.new_dir_in_dir = Some(path.to_path_buf());
            close_breadcrumb_menu(ui, popup_id);
        }
        if menu_row(ui, None, "Open in Terminal", "", pal) {
            act.open_in_terminal = Some(path.to_path_buf());
            close_breadcrumb_menu(ui, popup_id);
        }
    }
}

struct DirBreadcrumbPillSpec<'a> {
    label: &'a str,
    path: &'a Path,
    is_root: bool,
    h: f32,
    pad_x: f32,
}

fn paint_dir_breadcrumb_pill(
    ui: &mut Ui,
    spec: &DirBreadcrumbPillSpec<'_>,
    pal: &ThemePalette,
    act: &mut NavBarAction,
) {
    let font = FontId::proportional(pal.m.font_sm);
    let galley = ui
        .painter()
        .layout_no_wrap(spec.label.to_string(), font, Color32::PLACEHOLDER);
    let btn_w = (galley.size().x + spec.pad_x * 2.0).round();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(btn_w, spec.h), Sense::click());

    let drop_id = resp.id.with("dir_dropdown");
    let ctx_id = resp.id.with("ctx_menu");
    let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());

    let drop_cmd = (resp.clicked() && !modal_open).then(|| {
        egui::Popup::close_id(ui.ctx(), ctx_id);
        egui::SetOpenCommand::Bool(!egui::Popup::is_id_open(ui.ctx(), drop_id))
    });
    let ctx_cmd = (resp.secondary_clicked() && !modal_open).then(|| {
        egui::Popup::close_id(ui.ctx(), drop_id);
        egui::SetOpenCommand::Bool(true)
    });

    let is_open = !modal_open
        && (egui::Popup::is_id_open(ui.ctx(), drop_id)
            || egui::Popup::is_id_open(ui.ctx(), ctx_id));
    let text_col = if is_open {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(pal.control_radius),
            pal.header_focused,
        );
        pal.header_fg(true)
    } else if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(pal.control_radius),
            pal.stripe_hover,
        );
        pal.text_bright
    } else {
        pal.text_muted
    };
    ui.painter().galley(
        Pos2::new(
            (rect.center().x - galley.size().x * 0.5).round(),
            (rect.center().y - galley.size().y * 0.5).round(),
        ),
        galley,
        text_col,
    );

    egui::Popup::from_response(&resp)
        .id(drop_id)
        .open_memory(drop_cmd)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if modal_open {
                egui::Popup::close_id(ui.ctx(), drop_id);
                return;
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            let menu_cache_id = egui::Id::unique(("nav_bar_dir_menu", spec.path));
            let now = Instant::now();
            let cached_entries = ui
                .ctx()
                .data(|d| d.get_temp::<(Instant, Arc<[(PathBuf, String, bool)]>)>(menu_cache_id));
            let entries: Arc<[(PathBuf, String, bool)]> = match cached_entries {
                Some((ts, list)) if now.duration_since(ts) < Duration::from_secs(1) => list,
                _ => {
                    let mut raw: Vec<(PathBuf, bool)> = std::fs::read_dir(spec.path)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|e| {
                            let is_d = e
                                .file_type()
                                .map_or_else(|_| e.path().is_dir(), |ft| ft.is_dir());
                            (e.path(), is_d)
                        })
                        .collect();
                    raw.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                    let trimmed: Arc<[(PathBuf, String, bool)]> = raw
                        .into_iter()
                        .take(40)
                        .map(|(p, is_d)| {
                            let name = p
                                .file_name()
                                .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                            (p, name, is_d)
                        })
                        .collect::<Vec<_>>()
                        .into();
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(menu_cache_id, (now, Arc::clone(&trimmed)));
                    });
                    trimmed
                }
            };
            for (p, n, is_d) in entries.iter() {
                let clicked = if *is_d {
                    menu_icon_row(
                        ui,
                        Some((UiIcon::Folder, pal.folder_color)),
                        None,
                        n,
                        "",
                        pal,
                    )
                } else {
                    let lang = LanguageId::detect(Some(p), "");
                    menu_icon_row(ui, None, Some(lang), n, "", pal)
                };
                if clicked {
                    if !*is_d && p.is_file() {
                        act.open_file = Some(p.clone());
                    }
                    egui::Popup::close_id(ui.ctx(), drop_id);
                }
            }
        });

    egui::Popup::from_response(&resp)
        .id(ctx_id)
        .open_memory(ctx_cmd)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if modal_open {
                egui::Popup::close_id(ui.ctx(), ctx_id);
                return;
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            render_breadcrumb_context_menu_items(
                ui,
                &BreadcrumbMenuSpec {
                    path: spec.path,
                    is_dir: true,
                    is_root: spec.is_root,
                    popup_id: Some(ctx_id),
                },
                pal,
                act,
            );
        });
}

/// Renders the Breadcrumb Navigation Bar (`project > src > file.rs`).
pub(crate) fn show_navigation_bar(
    ui: &mut Ui,
    project_root: Option<&Path>,
    active_file: Option<&Path>,
    pal: &ThemePalette,
) -> NavBarAction {
    let mut act = NavBarAction::default();
    let bar_rect = ui.max_rect();
    ui.painter().line_segment(
        [
            Pos2::new(bar_rect.min.x, bar_rect.max.y - 0.5),
            Pos2::new(bar_rect.max.x, bar_rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );
    let inset_x = (12.0 * pal.m.scale).round();
    let inner = Rect::from_min_max(
        Pos2::new(bar_rect.min.x + inset_x, bar_rect.min.y),
        Pos2::new(bar_rect.max.x - inset_x, bar_rect.max.y - 1.0),
    );
    let mut nav_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("nav_bar_left")
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    {
        let ui = &mut nav_ui;
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.visuals_mut().button_frame = false;

        let crumb_h = (pal.m.nav_bar_h - 6.0).max(22.0);
        let crumb_pad = (8.0 * pal.m.scale).round();

        // Left breadcrumbs (cached per `(project_root, active_file)` to avoid per-frame `is_dir` syscalls)
        if let Some(root) = project_root {
            let cache_id = egui::Id::unique("nav_bar_breadcrumbs_cache");
            let cached: Arc<CachedBreadcrumbs> = ui
                .ctx()
                .data(|d| d.get_temp::<Arc<CachedBreadcrumbs>>(cache_id))
                .filter(|c| c.matches(root, active_file))
                .unwrap_or_else(|| {
                    let built = Arc::new(CachedBreadcrumbs::build(root, active_file, |p| {
                        #[cfg(test)]
                        NAV_BAR_IS_DIR_PROBES.with(|c| c.set(c.get() + 1));
                        p.is_dir()
                    }));
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(cache_id, Arc::clone(&built)));
                    built
                });

            for (idx, seg) in cached.segments.iter().enumerate() {
                if idx > 0 {
                    let (chev_r, _) =
                        ui.allocate_exact_size(Vec2::new(16.0, crumb_h), Sense::hover());
                    paint_icon(
                        ui.painter(),
                        chev_r.center(),
                        (pal.m.icon_sz - 4.0).max(12.0),
                        UiIcon::ChevronRight,
                        pal.text_muted,
                    );
                }
                if seg.is_dir {
                    let is_root = idx == 0;
                    ui.push_id(idx, |ui| {
                        paint_dir_breadcrumb_pill(
                            ui,
                            &DirBreadcrumbPillSpec {
                                label: &seg.label,
                                path: &seg.path,
                                is_root,
                                h: crumb_h,
                                pad_x: crumb_pad,
                            },
                            pal,
                            &mut act,
                        );
                    });
                } else {
                    let lang = LanguageId::detect(Some(&seg.path), "");
                    let ic_sz = (pal.m.icon_sz - 2.0).max(13.0);
                    let font = font_ui_medium(pal.m.font_sm);
                    let g = ui
                        .painter()
                        .layout_no_wrap(seg.label.clone(), font, pal.text_bright);
                    let w = crumb_pad + ic_sz + 6.0 + g.size().x + crumb_pad;
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, crumb_h), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(pal.control_radius),
                            pal.stripe_hover,
                        );
                    }
                    paint_file_or_image_icon(
                        ui.painter(),
                        Pos2::new(r.min.x + crumb_pad + ic_sz * 0.5, r.center().y),
                        ic_sz,
                        Some(seg.path.as_path()),
                        lang,
                        pal,
                    );
                    ui.painter().galley(
                        Pos2::new(
                            r.min.x + crumb_pad + ic_sz + 6.0,
                            (r.center().y - g.size().y * 0.5).round(),
                        ),
                        g,
                        Color32::TRANSPARENT,
                    );
                    let modal_open = crate::theme::app_modal_open_this_pass(&resp.ctx);
                    resp.context_menu(|ui| {
                        if modal_open {
                            ui.close();
                            return;
                        }
                        ui.spacing_mut().item_spacing.y = 0.0;
                        render_breadcrumb_context_menu_items(
                            ui,
                            &BreadcrumbMenuSpec {
                                path: &seg.path,
                                is_dir: false,
                                is_root: false,
                                popup_id: None,
                            },
                            pal,
                            &mut act,
                        );
                    });
                }
            }
        } else if let Some(file) = active_file {
            ui.label(egui::RichText::new(file.to_string_lossy()).size(pal.m.font_sm));
        }
    }

    act
}

/// Read-only status-bar metadata shown when the active tab is displaying a pure image preview.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StatusBarImageInfo {
    pub(crate) format_label: &'static str,
    pub(crate) dimensions: Option<(u32, u32)>,
    pub(crate) frame_count: usize,
    pub(crate) file_size_bytes: Option<u64>,
    pub(crate) zoom_pct: u32,
}

/// Borrowed inputs for rendering the footer status bar.
pub(crate) struct StatusBarContext<'a> {
    pub(crate) status_msg: &'a str,
    pub(crate) active_buf: Option<&'a TextBuffer>,
    pub(crate) active_lang: Option<LanguageId>,
    pub(crate) active_image_info: Option<StatusBarImageInfo>,
    pub(crate) carets: Option<&'a CaretSet>,
    pub(crate) git_branch: Option<&'a str>,
    pub(crate) git_ahead_behind: (usize, usize),
    pub(crate) git_network_in_flight: bool,
    pub(crate) git_busy_note: Option<&'a str>,
    pub(crate) modal_open: bool,
    pub(crate) indexing: bool,
    pub(crate) cfg: &'a AppConfig,
    pub(crate) pal: &'a ThemePalette,
}

#[derive(Default)]
pub(crate) struct StatusBarAction {
    pub(crate) goto_line: bool,
    pub(crate) set_line_ending: Option<LineEnding>,
    pub(crate) reload_encoding: Option<FileEncoding>,
    pub(crate) convert_encoding: Option<FileEncoding>,
    pub(crate) set_indent: Option<IndentStyle>,
    /// `Some(None)` resets to Auto-Detect; `Some(Some(lang))` sets an explicit syntax override.
    pub(crate) set_language: Option<Option<LanguageId>>,
    pub(crate) toggle_read_only: bool,
    pub(crate) toggle_auto_save: bool,
    pub(crate) open_branches: bool,
    pub(crate) git_pull: bool,
    pub(crate) git_push: bool,
}

/// Renders the Interactive Footer Status Bar with scaled `HiDPI` typography and vector icons.
pub(crate) fn show_status_bar(ui: &mut Ui, ctx: &StatusBarContext<'_>) -> StatusBarAction {
    let pal = ctx.pal;
    let mut act = StatusBarAction::default();
    let bar_rect = ui.max_rect();
    ui.painter().line_segment(
        [
            Pos2::new(bar_rect.min.x, bar_rect.min.y + 0.5),
            Pos2::new(bar_rect.max.x, bar_rect.min.y + 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );
    let inset_x = (14.0 * pal.m.scale).round();
    let inner = Rect::from_min_max(
        Pos2::new(bar_rect.min.x + inset_x, bar_rect.min.y + 1.0),
        Pos2::new(bar_rect.max.x - inset_x, bar_rect.max.y),
    );
    let pill_h = (pal.m.status_bar_h - 6.0).max(22.0);
    let pill_pad = (8.0 * pal.m.scale).round();

    let mut sb_right = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("status_bar_right")
            .max_rect(inner)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    sb_right.set_clip_rect(inner.intersect(ui.clip_rect()));
    sb_right.visuals_mut().button_frame = false;
    {
        let ui = &mut sb_right;
        ui.spacing_mut().item_spacing.x = 4.0;
        // Auto-Save badge
        let auto_lbl = if ctx.cfg.auto_save_on_focus_loss || ctx.cfg.auto_save_idle_enabled {
            "Auto-Save: ON"
        } else {
            "Auto-Save: OFF"
        };
        if status_bar_pill_button(ui, auto_lbl, "Click to toggle Auto-Save", pal) {
            act.toggle_auto_save = true;
        }
        paint_status_sep(ui, pal);

        // Git Branch widget + compact Push / Pull icon buttons (vector arrow + numeric count when > 0)
        if let Some(br) = ctx.git_branch {
            let (ahead, behind) = ctx.git_ahead_behind;
            let sync_enabled = !ctx.modal_open && !ctx.git_network_in_flight;
            let busy_note = ctx.git_busy_note.or_else(|| {
                ctx.git_network_in_flight
                    .then_some("Git network operation in progress")
            });
            let mut push_tip = if ahead > 0 {
                format!("Push commits ({ahead} ahead)")
            } else {
                "Push commits".to_string()
            };
            if let Some(note) = busy_note {
                push_tip.push_str(" — ");
                push_tip.push_str(note);
            }
            let mut pull_tip = if behind > 0 {
                format!("{PULL_BUTTON_TOOLTIP} ({behind} behind)")
            } else {
                PULL_BUTTON_TOOLTIP.to_string()
            };
            if let Some(note) = busy_note {
                pull_tip.push_str(" — ");
                pull_tip.push_str(note);
            }

            // Right-to-left order: Push (rightmost), Pull, then Git: <branch>
            if status_bar_git_sync_button(
                ui,
                &StatusSyncPillSpec {
                    icon: UiIcon::PushUp,
                    badge: (ahead > 0).then(|| (ahead.to_string(), pal.vcs_modified)),
                    tooltip: &push_tip,
                    enabled: sync_enabled,
                    pill_h,
                },
                pal,
            ) {
                act.git_push = true;
            }

            if status_bar_git_sync_button(
                ui,
                &StatusSyncPillSpec {
                    icon: UiIcon::PullDown,
                    badge: (behind > 0).then(|| (behind.to_string(), pal.warn_color)),
                    tooltip: &pull_tip,
                    enabled: sync_enabled,
                    pill_h,
                },
                pal,
            ) {
                act.git_pull = true;
            }

            let full_lbl = format!("Git: {br}");
            let font = FontId::proportional(pal.m.font_sm);
            let ic_sz = (pal.m.icon_sz - 2.0).max(13.0);
            let base_git_cap = (200.0 * pal.m.scale).round();
            let min_git_cap = (72.0 * pal.m.scale).round();
            let max_git_lbl_w = if ctx.active_buf.is_some() || ctx.active_image_info.is_some() {
                (inner.width() - (720.0 * pal.m.scale).round()).clamp(min_git_cap, base_git_cap)
            } else {
                base_git_cap.min((inner.width() * 0.28).max(min_git_cap))
            };
            let (lbl, branch_truncated) = crate::widgets::icons::ellipsize_text_to_width(
                ui.painter(),
                &full_lbl,
                font.clone(),
                max_git_lbl_w,
            );
            let g = ui.painter().layout_no_wrap(lbl, font, Color32::PLACEHOLDER);
            let (r, resp) = ui.allocate_exact_size(
                Vec2::new(
                    (pill_pad + ic_sz + 5.0 + g.size().x + pill_pad).round(),
                    pill_h,
                ),
                Sense::click(),
            );
            if resp.hovered() {
                ui.painter().rect_filled(
                    r,
                    CornerRadius::same(pal.control_radius),
                    pal.stripe_hover,
                );
            }
            paint_icon(
                ui.painter(),
                Pos2::new(r.min.x + pill_pad + ic_sz * 0.5, r.center().y),
                ic_sz,
                UiIcon::GitBranch,
                pal.vcs_added,
            );
            let col = if resp.hovered() {
                pal.text_bright
            } else {
                pal.text_primary
            };
            ui.painter().galley(
                Pos2::new(
                    r.min.x + pill_pad + ic_sz + 5.0,
                    (r.center().y - g.size().y * 0.5).round(),
                ),
                g,
                col,
            );
            let br_tip = if branch_truncated {
                format!("Click to open Git Branches popup ({br})")
            } else {
                "Click to open Git Branches popup".to_string()
            };
            if resp.on_hover_text(br_tip).clicked() {
                act.open_branches = true;
            }
            paint_status_sep(ui, pal);
        }

        if let Some(img_info) = ctx.active_image_info {
            let font = FontId::proportional(pal.m.font_sm);
            ui.label(
                egui::RichText::new(format!("{}%", img_info.zoom_pct))
                    .font(font.clone())
                    .color(pal.text_primary),
            );
            paint_status_sep(ui, pal);
            if let Some(sz) = img_info.file_size_bytes {
                ui.label(
                    egui::RichText::new(format_byte_size(sz))
                        .font(font.clone())
                        .color(pal.text_muted),
                );
                paint_status_sep(ui, pal);
            }
            if img_info.frame_count > 1 {
                ui.label(
                    egui::RichText::new(format!("{} frames", img_info.frame_count))
                        .font(font.clone())
                        .color(pal.text_muted),
                );
                paint_status_sep(ui, pal);
            }
            if let Some((w, h)) = img_info.dimensions {
                ui.label(
                    egui::RichText::new(format!("{w} x {h} px"))
                        .font(font.clone())
                        .color(pal.text_primary),
                );
                paint_status_sep(ui, pal);
            }
            ui.label(
                egui::RichText::new(img_info.format_label)
                    .font(font_ui_medium(pal.m.font_sm))
                    .color(pal.text_accent),
            );
        } else if let Some(buf) = ctx.active_buf {
            // Read-Only lock toggle (vector icon)
            let (lock_ic, lock_col, lock_tip) = if buf.read_only {
                (
                    UiIcon::LockClosed,
                    pal.warn_color,
                    "Read-Only (click to unlock)",
                )
            } else {
                (UiIcon::LockOpen, pal.text_muted, "Writable (click to lock)")
            };
            let (lr, lresp) =
                ui.allocate_exact_size(Vec2::new(pill_h + 2.0, pill_h), Sense::click());
            if lresp.hovered() {
                ui.painter().rect_filled(
                    lr,
                    CornerRadius::same(pal.control_radius),
                    pal.stripe_hover,
                );
            }
            paint_icon(
                ui.painter(),
                lr.center(),
                (pal.m.icon_sz - 2.0).max(13.0),
                lock_ic,
                lock_col,
            );
            if lresp.on_hover_text(lock_tip).clicked() {
                act.toggle_read_only = true;
            }
            paint_status_sep(ui, pal);

            // Syntax / Language mode selector pill (manual override or Auto-Detect)
            let eff_lang = ctx.active_lang.unwrap_or(LanguageId::PlainLog);
            compact_pill_menu_button(ui, eff_lang.display_name(), pill_h, pill_pad, pal, |ui| {
                if menu_row(
                    ui,
                    Some(buf.language_override.is_none()),
                    "Auto-Detect",
                    "",
                    pal,
                ) {
                    act.set_language = Some(None);
                    ui.close();
                }
                menu_separator(ui, pal);
                let lang_max_h = (320.0 * pal.m.scale).min(
                    (ui.ctx().content_rect().height() - pal.m.status_bar_h - pal.m.row_h - 44.0)
                        .max(120.0),
                );
                egui::ScrollArea::vertical()
                    .id_salt("status_lang_picker_scroll")
                    .max_height(lang_max_h)
                    .show(ui, |ui| {
                        for &lang in LanguageId::all() {
                            let is_cur = buf
                                .language_override
                                .as_deref()
                                .is_some_and(|ov| ov.eq_ignore_ascii_case(lang.display_name()));
                            if menu_row(ui, Some(is_cur), lang.display_name(), "", pal) {
                                act.set_language = Some(Some(lang));
                                ui.close();
                            }
                        }
                    });
            });
            paint_status_sep(ui, pal);

            // Indentation widget
            let ind_lbl = if buf.editorconfig_active {
                format!("{} (.editorconfig)", buf.indent_style.label())
            } else {
                buf.indent_style.label()
            };
            compact_pill_menu_button(ui, &ind_lbl, pill_h, pill_pad, pal, |ui| {
                if menu_row(ui, None, "2 spaces", "", pal) {
                    act.set_indent = Some(IndentStyle::Spaces(2));
                    ui.close();
                }
                if menu_row(ui, None, "4 spaces", "", pal) {
                    act.set_indent = Some(IndentStyle::Spaces(4));
                    ui.close();
                }
                if menu_row(ui, None, "Tab (4)", "", pal) {
                    act.set_indent = Some(IndentStyle::Tabs(4));
                    ui.close();
                }
            });
            paint_status_sep(ui, pal);

            // Encoding widget
            compact_pill_menu_button(ui, buf.encoding.label(), pill_h, pill_pad, pal, |ui| {
                let sec_h = ((ui.ctx().content_rect().height() - pal.m.status_bar_h - 100.0) * 0.5)
                    .clamp(112.0, 260.0 * pal.m.scale);
                menu_header(ui, "Convert Encoding", pal);
                if buf.read_only || buf.is_binary {
                    menu_header(ui, "Read-only (unlock to convert)", pal);
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("status_enc_convert_scroll")
                        .max_height(sec_h)
                        .show(ui, |ui| {
                            for enc in FileEncoding::all() {
                                if menu_row(
                                    ui,
                                    Some(buf.encoding == *enc),
                                    &format!("Convert to {}", enc.label()),
                                    "",
                                    pal,
                                ) {
                                    act.convert_encoding = Some(*enc);
                                    ui.close();
                                }
                            }
                        });
                }
                menu_separator(ui, pal);
                menu_header(ui, "Reload with Encoding", pal);
                egui::ScrollArea::vertical()
                    .id_salt("status_enc_reload_scroll")
                    .max_height(sec_h)
                    .show(ui, |ui| {
                        for enc in FileEncoding::all() {
                            if menu_row(ui, None, &format!("Reload as {}", enc.label()), "", pal) {
                                act.reload_encoding = Some(*enc);
                                ui.close();
                            }
                        }
                    });
            });
            paint_status_sep(ui, pal);

            // Line Separator widget (`LF` / `CRLF` / `CR`)
            compact_pill_menu_button(ui, buf.line_ending.label(), pill_h, pill_pad, pal, |ui| {
                if buf.read_only || buf.is_binary {
                    menu_header(ui, "Read-only (unlock to change)", pal);
                } else {
                    for le in [LineEnding::Lf, LineEnding::CrLf, LineEnding::Cr] {
                        if menu_row(ui, Some(buf.line_ending == le), le.label(), "", pal) {
                            act.set_line_ending = Some(le);
                            ui.close();
                        }
                    }
                }
            });
            paint_status_sep(ui, pal);

            // Caret Line:Col & Selection counter (clickable -> Go to Line)
            if let Some(cs) = ctx.carets {
                let (line, col) = buf.char_to_line_col(cs.primary().head);
                let mut pos_str = format!("{}:{}", line + 1, col + 1);
                if cs.len() > 1 {
                    let _ = write!(pos_str, " ({} carets)", cs.len());
                } else if !cs.primary().is_empty() {
                    let (s, e) = cs.primary().range();
                    let chars = e - s;
                    let (sl, _) = buf.char_to_line_col(s);
                    let (el, _) = buf.char_to_line_col(e);
                    if el > sl {
                        let _ = write!(pos_str, " ({chars} chars, {} line breaks)", el - sl);
                    } else {
                        let _ = write!(pos_str, " ({chars} chars)");
                    }
                }
                if status_bar_pill_button(ui, &pos_str, GOTO_LINE_TOOLTIP, pal) {
                    act.goto_line = true;
                }
            }
        }
    }

    // Measure the leftmost pixel occupied by right-hand status controls before laying out the
    // left status message so long/multiline text truncates cleanly without overlapping pills.
    let right_used_min_x = if sb_right.min_rect().width() > 0.0 {
        sb_right.min_rect().min.x
    } else {
        inner.max.x
    };
    let left_rect = Rect::from_min_max(
        inner.min,
        Pos2::new(
            (right_used_min_x - (10.0 * pal.m.scale).round()).max(inner.min.x),
            inner.max.y,
        ),
    );
    let mut sb_left = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("status_bar_left")
            .max_rect(left_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    sb_left.set_clip_rect(left_rect.intersect(ui.clip_rect()));
    sb_left.set_max_width(left_rect.width());
    {
        let ui = &mut sb_left;
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.visuals_mut().button_frame = false;

        let single_line: std::borrow::Cow<'_, str> = if ctx.status_msg.contains(['\r', '\n']) {
            let mut cleaned = String::with_capacity(ctx.status_msg.len());
            for part in ctx.status_msg.split_whitespace() {
                if !cleaned.is_empty() {
                    cleaned.push(' ');
                }
                cleaned.push_str(part);
            }
            std::borrow::Cow::Owned(cleaned)
        } else {
            std::borrow::Cow::Borrowed(ctx.status_msg)
        };
        let is_multiline = matches!(single_line, std::borrow::Cow::Owned(_));
        let idx_reserve = if ctx.indexing {
            (116.0 * pal.m.scale).round()
        } else {
            0.0
        };
        let msg_max_w = (ui.available_width() - idx_reserve).max(0.0);
        if msg_max_w >= 8.0 {
            let msg_font = FontId::proportional(pal.m.font_sm);
            let (shown, msg_truncated) = crate::widgets::icons::ellipsize_text_to_width(
                ui.painter(),
                single_line.as_ref(),
                msg_font.clone(),
                msg_max_w,
            );
            let resp = ui.add(
                egui::Label::new(
                    egui::RichText::new(shown)
                        .font(msg_font)
                        .color(pal.text_primary),
                )
                .truncate(),
            );
            if (is_multiline || msg_truncated) && !ctx.status_msg.is_empty() {
                resp.on_hover_text(ctx.status_msg);
            }
        }
        if ctx.indexing && ui.available_width() >= 24.0 {
            paint_status_sep(ui, pal);
            ui.add(
                egui::Label::new(
                    egui::RichText::new("Indexing files...")
                        .size(pal.m.font_sm)
                        .color(pal.text_accent),
                )
                .truncate(),
            );
        }
    }

    act
}
