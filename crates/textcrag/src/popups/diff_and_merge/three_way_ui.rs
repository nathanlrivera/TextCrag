//! 3-Way Merge Conflict Resolver UI (`MergeTabState::show_in_tab`):
//! *Local (Yours)* | *Editable Result* | *Remote (Theirs)* with dual straight-edged hunk connector
//! channels, `F7`/`Shift+F7` navigation, destination safety banner, and cached overlays.

use super::cached_syntax_snapshot;
use super::paint::{paint_apply_arrow, paint_hunk_connector, paint_plus_icon, HunkConnectorSpec};
use super::three_way_model::{MergeDestinationWarningKind, MergeTabOutput, MergeTabState};
use crate::theme::{compact_button, ThemePalette};
use crate::widgets::editor_viewport::{show_editor_viewport, EditorViewportContext};
use crate::widgets::icons::{icon_button, paint_icon, UiIcon};
use crag_vcs::{MergeRegionKind, MergeResolution};
use egui::{Color32, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2};

impl MergeTabState {
    fn show_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        toolbar_rect: Rect,
        line_height: f32,
        pal: &ThemePalette,
        out: &mut MergeTabOutput,
    ) {
        ui.painter().rect_filled(toolbar_rect, 0.0, pal.chrome_bg);
        ui.painter().line_segment(
            [
                Pos2::new(toolbar_rect.min.x, toolbar_rect.max.y - 0.5),
                Pos2::new(toolbar_rect.max.x, toolbar_rect.max.y - 0.5),
            ],
            Stroke::new(1.0_f32, pal.border_dark),
        );

        let tb_pad_x = (12.0 * pal.m.scale).round();
        let tb_inner = Rect::from_min_max(
            Pos2::new(toolbar_rect.min.x + tb_pad_x, toolbar_rect.min.y),
            Pos2::new(toolbar_rect.max.x - tb_pad_x, toolbar_rect.max.y - 1.0),
        );
        let mut tb_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(tb_inner)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        tb_ui.set_clip_rect(
            tb_inner
                .expand2(Vec2::new(2.0, 0.0))
                .intersect(ui.clip_rect()),
        );
        let ui = &mut tb_ui;
        let modal_open = crate::theme::background_blocked_by_modal(ui);
        ui.spacing_mut().item_spacing.x = 8.0;
        let unresolved = self.doc.unresolved_conflict_count();
        let mut pending = self.doc.pending_change_count();
        let mut can_resolve = self.can_resolve();
        let col = if unresolved > 0 {
            pal.error_color
        } else if pending > 0 {
            pal.vcs_modified
        } else {
            pal.ok_green
        };
        ui.label(
            egui::RichText::new(format!("{unresolved} conflicts, {pending} pending"))
                .size(pal.m.font_sm)
                .strong()
                .color(col),
        );
        ui.separator();

        let nav_col = if unresolved > 0 {
            pal.text_primary
        } else {
            pal.text_muted
        };
        if icon_button(
            ui,
            UiIcon::PushUp,
            nav_col,
            Some("Prev"),
            "Previous Conflict (Shift+F7)",
            pal,
        ) && !modal_open
        {
            self.jump_conflict(false, line_height);
            out.clicked_focus = true;
        }
        if icon_button(
            ui,
            UiIcon::PullDown,
            nav_col,
            Some("Next"),
            "Next Conflict (F7)",
            pal,
        ) && !modal_open
        {
            self.jump_conflict(true, line_height);
            out.clicked_focus = true;
        }
        ui.separator();

        if compact_button(ui, "Apply Non-Conflicting Changes", false, pal).clicked() && !modal_open
        {
            if self.apply_non_conflicting_changes() > 0 {
                pending = self.doc.pending_change_count();
                can_resolve = self.can_resolve();
                ui.ctx().request_repaint();
            }
            out.clicked_focus = true;
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if compact_button(ui, "Cancel", false, pal).clicked() && !modal_open {
                out.close_tab = true;
                out.clicked_focus = true;
                ui.ctx().request_repaint();
            }
            let apply_lbl = if self.target_output_path.is_some() {
                "Save Resolved"
            } else {
                "Apply & Mark Resolved"
            };
            let disabled_tip = if unresolved > 0 {
                format!("Resolve {unresolved} remaining conflict(s) before saving")
            } else {
                format!("Apply or ignore {pending} pending change(s) before saving")
            };
            ui.add_enabled_ui(can_resolve, |ui| {
                let resp = compact_button(ui, apply_lbl, can_resolve, pal)
                    .on_disabled_hover_text(disabled_tip);
                if !modal_open && can_resolve && resp.clicked() {
                    out.apply_resolved = Some((
                        self.rel_path.clone(),
                        self.target_output_path.clone(),
                        self.formatted_resolved_text(),
                    ));
                    out.clicked_focus = true;
                    ui.ctx().request_repaint();
                }
            });
        });
    }

    fn show_destination_warning_banner(
        &self,
        ui: &mut egui::Ui,
        warn_rect: Rect,
        pal: &ThemePalette,
        out: &mut MergeTabOutput,
    ) {
        let Some(ref warn) = self.destination_warning else {
            return;
        };
        let tb_pad_x = (8.0 * pal.m.scale).round();
        ui.painter().rect_filled(warn_rect, 0.0, pal.panel_bg);
        ui.painter().line_segment(
            [
                Pos2::new(warn_rect.min.x, warn_rect.max.y - 0.5),
                Pos2::new(warn_rect.max.x, warn_rect.max.y - 0.5),
            ],
            Stroke::new(1.0_f32, pal.border_dark),
        );
        let w_inner = Rect::from_min_max(
            Pos2::new(warn_rect.min.x + tb_pad_x, warn_rect.min.y),
            Pos2::new(warn_rect.max.x - tb_pad_x, warn_rect.max.y - 1.0),
        );
        let mut w_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(w_inner)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        w_ui.set_clip_rect(w_inner.intersect(ui.clip_rect()));
        w_ui.spacing_mut().item_spacing.x = 6.0;
        let modal_open = crate::theme::background_blocked_by_modal(&w_ui);
        match warn.kind {
            MergeDestinationWarningKind::CaptureFailed(ref reason) => {
                w_ui.label(
                    egui::RichText::new(format!(
                        "Could not capture destination baseline for {}: {reason}",
                        warn.path.display()
                    ))
                    .size(pal.m.font_sm)
                    .color(pal.error_color),
                );
                w_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if compact_button(ui, "Retry Baseline Check", false, pal).clicked()
                        && !modal_open
                    {
                        out.retry_destination_baseline = true;
                        out.clicked_focus = true;
                        ui.ctx().request_repaint();
                    }
                });
            }
            MergeDestinationWarningKind::ExternalChange {
                ref observed,
                ref summary,
            } => {
                w_ui.label(
                    egui::RichText::new(summary.as_str())
                        .size(pal.m.font_sm)
                        .color(pal.vcs_modified),
                );
                let approve_lbl = if matches!(observed, crag_core::ExpectedDiskState::Missing) {
                    "Recreate & Save"
                } else {
                    "Overwrite & Save"
                };
                let can_resolve = self.can_resolve();
                w_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(can_resolve, |ui| {
                        if !modal_open
                            && compact_button(ui, approve_lbl, can_resolve, pal).clicked()
                            && can_resolve
                        {
                            out.approve_apply_resolved = Some((
                                self.rel_path.clone(),
                                self.target_output_path.clone(),
                                self.formatted_resolved_text(),
                            ));
                            out.clicked_focus = true;
                            ui.ctx().request_repaint();
                        }
                    });
                    if compact_button(ui, "Recheck Destination", false, pal).clicked()
                        && !modal_open
                    {
                        out.retry_destination_baseline = true;
                        out.clicked_focus = true;
                        ui.ctx().request_repaint();
                    }
                });
            }
        }
    }

    /// Renders the 3-Way Merge resolver edge-to-edge inside an editor tab leaf.
    pub(crate) fn show_in_tab(
        &mut self,
        ui: &mut egui::Ui,
        render_ctx: &super::DiffTabRenderCtx<'_>,
    ) -> MergeTabOutput {
        let super::DiffTabRenderCtx {
            tab_id,
            group_id,
            is_focused,
            cfg,
            keymap,
            pal,
        } = *render_ctx;
        let mut out = MergeTabOutput::default();
        let modal_open = crate::theme::background_blocked_by_modal(ui);
        let line_height = crate::theme::editor_line_height(cfg);

        if is_focused && !modal_open && !crate::theme::any_overlay_menu_or_popup_open(ui.ctx()) {
            let (f7_next, f7_prev) = ui.input(|i| {
                (
                    i.key_pressed(Key::F7)
                        && !i.modifiers.shift
                        && !i.modifiers.ctrl
                        && !i.modifiers.alt
                        && !i.modifiers.mac_cmd,
                    i.key_pressed(Key::F7)
                        && i.modifiers.shift
                        && !i.modifiers.ctrl
                        && !i.modifiers.alt
                        && !i.modifiers.mac_cmd,
                )
            });
            if f7_next {
                self.jump_conflict(true, line_height);
            } else if f7_prev {
                self.jump_conflict(false, line_height);
            }
        }

        let full_rect = ui.available_rect_before_wrap();
        if full_rect.width() < 60.0 || full_rect.height() < 60.0 {
            return out;
        }
        let _ = ui.allocate_space(full_rect.size());

        let toolbar_h = (pal.m.row_h + 14.0).round();
        let toolbar_rect =
            Rect::from_min_size(full_rect.min, Vec2::new(full_rect.width(), toolbar_h));
        let warn_h = if self.destination_warning.is_some() {
            (pal.m.row_h + 8.0).round()
        } else {
            0.0
        };
        let warn_rect = Rect::from_min_size(
            Pos2::new(full_rect.min.x, toolbar_rect.max.y),
            Vec2::new(full_rect.width(), warn_h),
        );
        let body_rect =
            Rect::from_min_max(Pos2::new(full_rect.min.x, warn_rect.max.y), full_rect.max);

        self.sync_center_if_edited();
        self.show_toolbar(ui, toolbar_rect, line_height, pal, &mut out);
        self.show_destination_warning_banner(ui, warn_rect, pal, &mut out);

        // Reuse cached per-pane overlays (auto-invalidates if doc.regions or theme palette changes)
        self.ensure_overlays(pal);

        let avail = body_rect;
        let header_h = (30.0 * pal.m.scale).round();
        let btn_sz = (17.0 * pal.m.scale).round().clamp(16.0, 22.0);
        let ch_w = (btn_sz * 2.0 + 8.0)
            .round()
            .max((42.0 * pal.m.scale).round());
        let pane_w = ((avail.width() - ch_w * 2.0) / 3.0).max(80.0);
        let pane_h = (avail.height() - header_h).max(60.0);

        let r_left = Rect::from_min_size(
            Pos2::new(avail.min.x, avail.min.y + header_h),
            Vec2::new(pane_w, pane_h),
        );
        let r_ch1 = Rect::from_min_size(
            Pos2::new(r_left.max.x, avail.min.y + header_h),
            Vec2::new(ch_w, pane_h),
        );
        let r_center = Rect::from_min_size(
            Pos2::new(r_ch1.max.x, avail.min.y + header_h),
            Vec2::new(pane_w, pane_h),
        );
        let r_ch2 = Rect::from_min_size(
            Pos2::new(r_center.max.x, avail.min.y + header_h),
            Vec2::new(ch_w, pane_h),
        );
        let r_right = Rect::from_min_size(
            Pos2::new(r_ch2.max.x, avail.min.y + header_h),
            Vec2::new(pane_w, pane_h),
        );

        let hdr_specs = [
            (r_left.min.x, self.left_label.as_str(), pal.vcs_modified),
            (r_center.min.x, self.center_label.as_str(), pal.ok_green),
            (r_right.min.x, self.right_label.as_str(), pal.vcs_added),
        ];
        for (x0, lbl, col) in hdr_specs {
            let hr = Rect::from_min_size(Pos2::new(x0, avail.min.y), Vec2::new(pane_w, header_h));
            ui.painter().rect_filled(hr, 0.0, pal.panel_bg);
            ui.painter().rect_stroke(
                hr,
                0.0,
                Stroke::new(1.0_f32, pal.border_dark),
                egui::StrokeKind::Inside,
            );
            ui.painter()
                .with_clip_rect(hr.intersect(ui.clip_rect()))
                .text(
                    Pos2::new(hr.min.x + 10.0, hr.center().y),
                    egui::Align2::LEFT_CENTER,
                    lbl,
                    FontId::proportional(pal.m.font_sm),
                    col,
                );
        }

        let lang = self.detect_language();
        let l_snap = cached_syntax_snapshot(&mut self.left_syntax_cache, lang, &self.left_buf);
        let c_snap = cached_syntax_snapshot(&mut self.center_syntax_cache, lang, &self.center_buf);
        let r_snap = cached_syntax_snapshot(&mut self.right_syntax_cache, lang, &self.right_buf);

        let li = r_left.shrink(1.0);
        let mut lu = ui.new_child(egui::UiBuilder::new().max_rect(li));
        lu.set_clip_rect(li.intersect(ui.clip_rect()));
        let lo = {
            let vp = EditorViewportContext {
                cfg,
                keymap,
                pal,
                snap: &l_snap,
                gutter_hunks: &[],
                blame_lines: &[],
                diff_overlay: Some(&self.overlay_cache.left),
                is_focused: false,
                allow_input: false,
                compact_embed: true,
                can_show_git_history: false,
            };
            let lo = show_editor_viewport(
                &mut lu,
                ("m3_left", group_id, tab_id),
                &mut self.left_buf,
                &mut self.left_view,
                &vp,
            );
            if lo.clicked_focus {
                out.clicked_focus = true;
            }
            lo
        };
        ui.painter().rect_stroke(
            r_left,
            0.0,
            Stroke::new(1.0_f32, pal.border_dark),
            egui::StrokeKind::Inside,
        );

        let ci = r_center.shrink(1.0);
        let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(ci));
        cu.set_clip_rect(ci.intersect(ui.clip_rect()));
        let co = {
            let vp = EditorViewportContext {
                cfg,
                keymap,
                pal,
                snap: &c_snap,
                gutter_hunks: &[],
                blame_lines: &[],
                diff_overlay: Some(&self.overlay_cache.center),
                is_focused,
                allow_input: true,
                compact_embed: true,
                can_show_git_history: false,
            };
            let co = show_editor_viewport(
                &mut cu,
                ("m3_center", group_id, tab_id),
                &mut self.center_buf,
                &mut self.center_view,
                &vp,
            );
            if co.clicked_focus {
                out.clicked_focus = true;
            }
            if co.edited {
                ui.ctx().request_repaint();
            }
            co
        };
        ui.painter().rect_stroke(
            r_center,
            0.0,
            Stroke::new(1.0_f32, pal.border_dark),
            egui::StrokeKind::Inside,
        );

        let ri = r_right.shrink(1.0);
        let mut ru = ui.new_child(egui::UiBuilder::new().max_rect(ri));
        ru.set_clip_rect(ri.intersect(ui.clip_rect()));
        let ro = {
            let vp = EditorViewportContext {
                cfg,
                keymap,
                pal,
                snap: &r_snap,
                gutter_hunks: &[],
                blame_lines: &[],
                diff_overlay: Some(&self.overlay_cache.right),
                is_focused: false,
                allow_input: false,
                compact_embed: true,
                can_show_git_history: false,
            };
            let ro = show_editor_viewport(
                &mut ru,
                ("m3_right", group_id, tab_id),
                &mut self.right_buf,
                &mut self.right_view,
                &vp,
            );
            if ro.clicked_focus {
                out.clicked_focus = true;
            }
            ro
        };
        ui.painter().rect_stroke(
            r_right,
            0.0,
            Stroke::new(1.0_f32, pal.border_dark),
            egui::StrokeKind::Inside,
        );

        // Synchronized vertical scroll across all 3 merge panes
        if (self.left_view.scroll_y - lo.pre_input_scroll_y).abs() > 0.1 {
            let cy = self.left_view.scroll_y.clamp(0.0, co.max_scroll_y);
            let ry = self.left_view.scroll_y.clamp(0.0, ro.max_scroll_y);
            if (cy - self.center_view.scroll_y).abs() > 0.1
                || (ry - self.right_view.scroll_y).abs() > 0.1
            {
                self.center_view.scroll_y = cy;
                self.right_view.scroll_y = ry;
                ui.ctx().request_repaint();
            }
        } else if (self.center_view.scroll_y - co.pre_input_scroll_y).abs() > 0.1 {
            let ly = self.center_view.scroll_y.clamp(0.0, lo.max_scroll_y);
            let ry = self.center_view.scroll_y.clamp(0.0, ro.max_scroll_y);
            if (ly - self.left_view.scroll_y).abs() > 0.1
                || (ry - self.right_view.scroll_y).abs() > 0.1
            {
                self.left_view.scroll_y = ly;
                self.right_view.scroll_y = ry;
                ui.ctx().request_repaint();
            }
        } else if (self.right_view.scroll_y - ro.pre_input_scroll_y).abs() > 0.1 {
            let ly = self.right_view.scroll_y.clamp(0.0, lo.max_scroll_y);
            let cy = self.right_view.scroll_y.clamp(0.0, co.max_scroll_y);
            if (ly - self.left_view.scroll_y).abs() > 0.1
                || (cy - self.center_view.scroll_y).abs() > 0.1
            {
                self.left_view.scroll_y = ly;
                self.center_view.scroll_y = cy;
                ui.ctx().request_repaint();
            }
        }

        // Keep merged region ranges synchronized immediately after any same-frame center edit.
        self.sync_center_if_edited();

        // Paint Dual Straight-Edged Hunk Connector Channels + Accept Left (`⇥`), Accept Right (`⇤`), Ignore (`×`), Both (`+`) buttons
        let p1 = ui.painter_at(r_ch1);
        let p2 = ui.painter_at(r_ch2);
        p1.rect_filled(r_ch1, 0.0, pal.chrome_bg);
        p2.rect_filled(r_ch2, 0.0, pal.chrome_bg);

        let mut resolve_req: Option<(usize, MergeResolution)> = None;
        {
            let left_vis = self.left_vis_cache.resolve(
                cfg.soft_wrap,
                self.left_buf.version,
                self.left_buf.len_lines(),
                &self.left_view,
                &l_snap.folds,
            );
            let center_vis = self.center_vis_cache.resolve(
                cfg.soft_wrap,
                self.center_buf.version,
                self.center_buf.len_lines(),
                &self.center_view,
                &c_snap.folds,
            );
            let right_vis = self.right_vis_cache.resolve(
                cfg.soft_wrap,
                self.right_buf.version,
                self.right_buf.len_lines(),
                &self.right_view,
                &r_snap.folds,
            );
            for r in &self.doc.regions {
                if r.kind == MergeRegionKind::Unchanged || r.resolution != MergeResolution::Pending
                {
                    continue;
                }
                let col = if r.kind == MergeRegionKind::Conflict {
                    pal.diff_conflict_bg
                } else {
                    pal.diff_mod_bg
                };
                let l_row0 = left_vis.line_to_vis_row(r.left_range.0);
                let l_row1 = left_vis.line_to_vis_row(r.left_range.1.max(r.left_range.0));
                let c_row0 = center_vis.line_to_vis_row(r.center_range.0);
                let c_row1 = center_vis.line_to_vis_row(r.center_range.1.max(r.center_range.0));
                let r_row0 = right_vis.line_to_vis_row(r.right_range.0);
                let r_row1 = right_vis.line_to_vis_row(r.right_range.1.max(r.right_range.0));

                let ly0 = r_ch1.min.y + l_row0 as f32 * line_height - self.left_view.scroll_y;
                let ly1 = r_ch1.min.y + l_row1 as f32 * line_height - self.left_view.scroll_y;
                let cy0 = r_ch1.min.y + c_row0 as f32 * line_height - self.center_view.scroll_y;
                let cy1 = r_ch1.min.y + c_row1 as f32 * line_height - self.center_view.scroll_y;
                let ry0 = r_ch2.min.y + r_row0 as f32 * line_height - self.right_view.scroll_y;
                let ry1 = r_ch2.min.y + r_row1 as f32 * line_height - self.right_view.scroll_y;

                let ch1_vis =
                    ly1.max(cy1) >= r_ch1.min.y - btn_sz && ly0.min(cy0) <= r_ch1.max.y + btn_sz;
                let ch2_vis =
                    cy1.max(ry1) >= r_ch2.min.y - btn_sz && cy0.min(ry0) <= r_ch2.max.y + btn_sz;

                if ch1_vis {
                    paint_hunk_connector(
                        &p1,
                        &HunkConnectorSpec {
                            x0: r_ch1.min.x,
                            x1: r_ch1.max.x,
                            ly0,
                            ly1: ly1.max(ly0 + 4.0),
                            ry0: cy0,
                            ry1: cy1.max(cy0 + 4.0),
                            fill: col,
                            stroke_col: pal.border_light,
                        },
                    );

                    let by1 = f32::midpoint(ly0, cy0)
                        .clamp(r_ch1.min.y + 2.0, r_ch1.max.y - btn_sz - 2.0);
                    let b_acc_l =
                        Rect::from_min_size(Pos2::new(r_ch1.min.x + 2.0, by1), Vec2::splat(btn_sz));
                    let b_ign_l = Rect::from_min_size(
                        Pos2::new(r_ch1.max.x - btn_sz - 2.0, by1),
                        Vec2::splat(btn_sz),
                    );
                    let resp_al = ui
                        .interact(
                            b_acc_l,
                            ui.scope_id().with(("m3_al", group_id, tab_id, r.id)),
                            Sense::click(),
                        )
                        .on_hover_text("Accept Left (Yours)");
                    let resp_il = ui
                        .interact(
                            b_ign_l,
                            ui.scope_id().with(("m3_il", group_id, tab_id, r.id)),
                            Sense::click(),
                        )
                        .on_hover_text("Ignore");

                    let al_bg = if resp_al.hovered() {
                        pal.button_primary_hover_bg()
                    } else {
                        pal.button_primary_bg
                    };
                    p1.rect_filled(b_acc_l, 2.0, al_bg);
                    paint_apply_arrow(
                        &p1,
                        b_acc_l.center(),
                        btn_sz * 0.85,
                        true,
                        ThemePalette::contrast_fg_on(al_bg),
                    );

                    let il_bg = if resp_il.hovered() {
                        pal.error_color
                    } else if pal.is_high_contrast {
                        pal.surface_raised
                    } else {
                        Color32::from_rgb(0x66, 0x6A, 0x6E)
                    };
                    p1.rect_filled(b_ign_l, 2.0, il_bg);
                    if pal.is_high_contrast {
                        p1.rect_stroke(
                            b_ign_l,
                            2.0,
                            Stroke::new(1.0_f32, pal.border_control),
                            egui::StrokeKind::Inside,
                        );
                    }
                    paint_icon(
                        &p1,
                        b_ign_l.center(),
                        (btn_sz * 0.72).max(12.0),
                        UiIcon::Close,
                        ThemePalette::contrast_fg_on(il_bg),
                    );

                    if !modal_open && resp_al.clicked() {
                        resolve_req = Some((r.id, MergeResolution::AcceptedLeft));
                        out.clicked_focus = true;
                    }
                    if !modal_open && resp_il.clicked() {
                        resolve_req = Some((r.id, MergeResolution::Ignored));
                        out.clicked_focus = true;
                    }
                }

                if ch2_vis {
                    paint_hunk_connector(
                        &p2,
                        &HunkConnectorSpec {
                            x0: r_ch2.min.x,
                            x1: r_ch2.max.x,
                            ly0: cy0,
                            ly1: cy1.max(cy0 + 4.0),
                            ry0,
                            ry1: ry1.max(ry0 + 4.0),
                            fill: col,
                            stroke_col: pal.border_light,
                        },
                    );

                    let by2 = f32::midpoint(ry0, cy0)
                        .clamp(r_ch2.min.y + 2.0, r_ch2.max.y - btn_sz - 2.0);
                    let b_acc_r =
                        Rect::from_min_size(Pos2::new(r_ch2.min.x + 2.0, by2), Vec2::splat(btn_sz));
                    let b_both = Rect::from_min_size(
                        Pos2::new(r_ch2.max.x - btn_sz - 2.0, by2),
                        Vec2::splat(btn_sz),
                    );
                    let resp_ar = ui
                        .interact(
                            b_acc_r,
                            ui.scope_id().with(("m3_ar", group_id, tab_id, r.id)),
                            Sense::click(),
                        )
                        .on_hover_text("Accept Right (Theirs)");
                    let resp_ab = ui
                        .interact(
                            b_both,
                            ui.scope_id().with(("m3_ab", group_id, tab_id, r.id)),
                            Sense::click(),
                        )
                        .on_hover_text("Accept Both");

                    let ar_bg = if resp_ar.hovered() {
                        pal.button_primary_hover_bg()
                    } else {
                        pal.button_primary_bg
                    };
                    p2.rect_filled(b_acc_r, 2.0, ar_bg);
                    paint_apply_arrow(
                        &p2,
                        b_acc_r.center(),
                        btn_sz * 0.85,
                        false,
                        ThemePalette::contrast_fg_on(ar_bg),
                    );

                    let ab_bg = if resp_ab.hovered() {
                        pal.ok_green
                    } else {
                        pal.vcs_added
                    };
                    p2.rect_filled(b_both, 2.0, ab_bg);
                    paint_plus_icon(
                        &p2,
                        b_both.center(),
                        btn_sz,
                        ThemePalette::contrast_fg_on(ab_bg),
                    );

                    if !modal_open && resp_ar.clicked() {
                        resolve_req = Some((r.id, MergeResolution::AcceptedRight));
                        out.clicked_focus = true;
                    }
                    if !modal_open && resp_ab.clicked() {
                        resolve_req = Some((r.id, MergeResolution::AcceptedLeftThenRight));
                        out.clicked_focus = true;
                    }
                }
            }
        }

        if let Some((rid, res)) = resolve_req {
            if self.resolve_region(rid, res) {
                ui.ctx().request_repaint();
            }
        }

        out
    }
}
