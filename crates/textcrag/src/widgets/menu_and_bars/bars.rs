//! Breadcrumb Navigation Bar and Interactive Footer Status Bar.

use super::breadcrumbs::CachedBreadcrumbs;
use super::{
    compact_pill_menu_button, menu_header, menu_icon_row, menu_row, menu_separator,
    status_bar_pill_button,
};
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

/// Renders the Breadcrumb Navigation Bar (`project > src > file.rs`).
pub(crate) fn show_navigation_bar(
    ui: &mut Ui,
    project_root: Option<&Path>,
    active_file: Option<&Path>,
    pal: &ThemePalette,
) -> Option<PathBuf> {
    let mut open_file_req = None;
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
            let cache_id = egui::Id::new("nav_bar_breadcrumbs_cache");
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
                    ui.push_id(idx, |ui| {
                        compact_pill_menu_button(ui, &seg.label, crumb_h, crumb_pad, pal, |ui| {
                            let menu_cache_id = egui::Id::new(("nav_bar_dir_menu", &seg.path));
                            let now = Instant::now();
                            let cached_entries = ui.ctx().data(|d| {
                                d.get_temp::<(Instant, Arc<[(PathBuf, String, bool)]>)>(
                                    menu_cache_id,
                                )
                            });
                            let entries: Arc<[(PathBuf, String, bool)]> = match cached_entries {
                                Some((ts, list))
                                    if now.duration_since(ts) < Duration::from_secs(1) =>
                                {
                                    list
                                }
                                _ => {
                                    let mut raw: Vec<(PathBuf, bool)> =
                                        std::fs::read_dir(&seg.path)
                                            .into_iter()
                                            .flatten()
                                            .flatten()
                                            .map(|e| {
                                                let is_d = e.file_type().map_or_else(
                                                    |_| e.path().is_dir(),
                                                    |ft| ft.is_dir(),
                                                );
                                                (e.path(), is_d)
                                            })
                                            .collect();
                                    raw.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                                    let trimmed: Arc<[(PathBuf, String, bool)]> = raw
                                        .into_iter()
                                        .take(40)
                                        .map(|(p, is_d)| {
                                            let name =
                                                p.file_name().map_or_else(String::new, |s| {
                                                    s.to_string_lossy().into_owned()
                                                });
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
                                        open_file_req = Some(p.clone());
                                    }
                                    ui.close_menu();
                                }
                            }
                        });
                    });
                } else {
                    let lang = LanguageId::detect(Some(&seg.path), "");
                    let ic_sz = (pal.m.icon_sz - 2.0).max(13.0);
                    let font = font_ui_medium(pal.m.font_sm);
                    let g = ui
                        .painter()
                        .layout_no_wrap(seg.label.clone(), font, pal.text_bright);
                    let w = crumb_pad + ic_sz + 6.0 + g.size().x + crumb_pad;
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, crumb_h), Sense::hover());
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
                }
            }
        } else if let Some(file) = active_file {
            ui.label(egui::RichText::new(file.to_string_lossy()).size(pal.m.font_sm));
        }
    }

    open_file_req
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
    let mut sb_left = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("status_bar_left")
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    {
        let ui = &mut sb_left;
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.visuals_mut().button_frame = false;

        ui.label(
            egui::RichText::new(ctx.status_msg)
                .font(FontId::proportional(pal.m.font_sm))
                .color(pal.text_primary),
        );
        if ctx.indexing {
            paint_status_sep(ui, pal);
            ui.label(
                egui::RichText::new("Indexing files...")
                    .size(pal.m.font_sm)
                    .color(pal.text_accent),
            );
        }
    }

    let pill_h = (pal.m.status_bar_h - 6.0).max(22.0);
    let pill_pad = (8.0 * pal.m.scale).round();

    let mut sb_right = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("status_bar_right")
            .max_rect(inner)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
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

        // Git Branch widget + compact Push / Pull icon buttons
        if let Some(br) = ctx.git_branch {
            let sync_ic_sz = (pal.m.icon_sz - 2.0).max(13.0);
            // Right-to-left order: Push (rightmost), Pull, then Git: <branch>
            let (push_r, push_resp) =
                ui.allocate_exact_size(Vec2::new(pill_h + 2.0, pill_h), Sense::click());
            if push_resp.hovered() {
                ui.painter().rect_filled(
                    push_r,
                    CornerRadius::same(pal.control_radius),
                    pal.stripe_hover,
                );
            }
            paint_icon(
                ui.painter(),
                push_r.center(),
                sync_ic_sz,
                UiIcon::PushUp,
                if push_resp.hovered() {
                    pal.text_bright
                } else {
                    pal.text_muted
                },
            );
            if push_resp.on_hover_text("Push commits").clicked() {
                act.git_push = true;
            }

            let (pull_r, pull_resp) =
                ui.allocate_exact_size(Vec2::new(pill_h + 2.0, pill_h), Sense::click());
            if pull_resp.hovered() {
                ui.painter().rect_filled(
                    pull_r,
                    CornerRadius::same(pal.control_radius),
                    pal.stripe_hover,
                );
            }
            paint_icon(
                ui.painter(),
                pull_r.center(),
                sync_ic_sz,
                UiIcon::PullDown,
                if pull_resp.hovered() {
                    pal.text_bright
                } else {
                    pal.text_muted
                },
            );
            if pull_resp.on_hover_text(PULL_BUTTON_TOOLTIP).clicked() {
                act.git_pull = true;
            }

            let lbl = format!("Git: {br}");
            let font = FontId::proportional(pal.m.font_sm);
            let ic_sz = (pal.m.icon_sz - 2.0).max(13.0);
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
            if resp
                .on_hover_text("Click to open Git Branches popup")
                .clicked()
            {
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
                    ui.close_menu();
                }
                menu_separator(ui, pal);
                let lang_max_h = (320.0 * pal.m.scale).min(
                    (ui.ctx().screen_rect().height() - pal.m.status_bar_h - pal.m.row_h - 44.0)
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
                                ui.close_menu();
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
                    ui.close_menu();
                }
                if menu_row(ui, None, "4 spaces", "", pal) {
                    act.set_indent = Some(IndentStyle::Spaces(4));
                    ui.close_menu();
                }
                if menu_row(ui, None, "Tab (4)", "", pal) {
                    act.set_indent = Some(IndentStyle::Tabs(4));
                    ui.close_menu();
                }
            });
            paint_status_sep(ui, pal);

            // Encoding widget
            compact_pill_menu_button(ui, buf.encoding.label(), pill_h, pill_pad, pal, |ui| {
                let sec_h = ((ui.ctx().screen_rect().height() - pal.m.status_bar_h - 100.0) * 0.5)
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
                                    ui.close_menu();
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
                                ui.close_menu();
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
                            ui.close_menu();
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

    act
}
