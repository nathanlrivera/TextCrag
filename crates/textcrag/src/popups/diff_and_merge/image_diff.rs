//! Visual side-by-side image diff state & UI (`Old` vs `New`) embedded inside [`DiffTabState`].
//!
//! Synchronizes zoom, pan, and animation playback across left/right panes, displays dimensions
//! and file-size deltas, preserves diff file-series navigation (`◀`/`▶`), and offers a
//! `[Visual | XML Diff]` switcher for SVG diffs.

use super::two_way_model::{DiffTabOutput, DiffTabState};
use super::two_way_ui::format_series_step_tooltip;
use super::DiffTabRenderCtx;
use crate::theme::{compact_button, font_ui_medium, ThemePalette};
use crate::widgets::icons::{paint_icon, UiIcon};
use crate::widgets::image_viewer::{
    format_actual_size_tooltip, format_byte_delta, format_byte_size, format_dims_delta,
    paint_image_canvas_pane, toolbar_icon_btn, toolbar_segment_button, DecodedImageAsset,
    ImageCanvasPaneCtx, ImageFitMode, ImageFormatKind, ImageLoadState, ImageTextureCache,
    ImageViewState,
};
use egui::{CornerRadius, FontId, Id, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime};

/// Raw source backing one side (left or right) of a visual image diff tab.
#[derive(Debug, Clone)]
pub(crate) enum ImageDiffSideSource {
    /// Side does not exist (e.g. newly added or deleted image in Git).
    Missing,
    /// Load image bytes from disk path off the UI thread.
    DiskPath {
        path: PathBuf,
        disk_len: Option<u64>,
        disk_mtime: Option<SystemTime>,
    },
    /// Decode in-memory raw bytes (e.g. Git `HEAD` or commit blob).
    RawBytes {
        bytes: Arc<[u8]>,
        path_hint: Option<PathBuf>,
        format_hint: Option<ImageFormatKind>,
    },
    /// Render live SVG text from `DiffTabState::left_buf` or `right_buf`.
    LiveSvgBuffer {
        path_hint: Option<PathBuf>,
        allow_disk_resources: bool,
    },
}

impl ImageDiffSideSource {
    pub(crate) fn from_disk_path(path: PathBuf) -> Self {
        let meta = std::fs::metadata(&path).ok();
        let disk_len = meta.as_ref().map(std::fs::Metadata::len);
        let disk_mtime = meta.as_ref().and_then(|m| m.modified().ok());
        Self::DiskPath {
            path,
            disk_len,
            disk_mtime,
        }
    }

    pub(crate) fn same_content_as(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Missing, Self::Missing) => true,
            (
                Self::DiskPath {
                    path: p1,
                    disk_len: l1,
                    disk_mtime: m1,
                },
                Self::DiskPath {
                    path: p2,
                    disk_len: l2,
                    disk_mtime: m2,
                },
            ) => p1 == p2 && l1.is_some() && l1 == l2 && m1.is_some() && m1 == m2,
            (
                Self::RawBytes {
                    bytes: b1,
                    path_hint: p1,
                    format_hint: f1,
                },
                Self::RawBytes {
                    bytes: b2,
                    path_hint: p2,
                    format_hint: f2,
                },
            ) => b1.as_ref() == b2.as_ref() && p1 == p2 && f1 == f2,
            (
                Self::LiveSvgBuffer {
                    path_hint: p1,
                    allow_disk_resources: a1,
                },
                Self::LiveSvgBuffer {
                    path_hint: p2,
                    allow_disk_resources: a2,
                },
            ) => p1 == p2 && a1 == a2,
            _ => false,
        }
    }
}

/// Per-side decode & GPU texture state inside [`DiffImageState`].
pub(crate) struct DiffImageSideState {
    pub(crate) source: ImageDiffSideSource,
    pub(crate) state: ImageLoadState,
    pub(crate) texture: ImageTextureCache,
    pub(crate) last_svg_version: u64,
    pub(crate) last_svg_max_side: u32,
}

impl DiffImageSideState {
    pub(crate) fn new(source: ImageDiffSideSource) -> Self {
        let state = match source {
            ImageDiffSideSource::Missing => ImageLoadState::Error(String::new()),
            _ => ImageLoadState::Loading,
        };
        Self {
            source,
            state,
            texture: ImageTextureCache::default(),
            last_svg_version: u64::MAX,
            last_svg_max_side: 0,
        }
    }

    pub(crate) fn ready_asset(&self) -> Option<&Arc<DecodedImageAsset>> {
        match &self.state {
            ImageLoadState::Ready(a) => Some(a),
            ImageLoadState::Loading | ImageLoadState::Error(_) => None,
        }
    }
}

/// Side-by-side visual image diff attachment stored on [`DiffTabState`].
pub(crate) struct DiffImageState {
    pub(crate) is_svg: bool,
    pub(crate) visual_mode: bool,
    pub(crate) generation: u64,
    pub(crate) left: DiffImageSideState,
    pub(crate) right: DiffImageSideState,
    pub(crate) shared_view: ImageViewState,
}

impl DiffImageState {
    pub(crate) fn new(
        is_svg: bool,
        left_source: ImageDiffSideSource,
        right_source: ImageDiffSideSource,
    ) -> Self {
        Self {
            is_svg,
            visual_mode: true,
            generation: 1,
            left: DiffImageSideState::new(left_source),
            right: DiffImageSideState::new(right_source),
            shared_view: ImageViewState::default(),
        }
    }

    /// Replaces both side sources (e.g. on Git refresh) while preserving `visual_mode` and zoom.
    pub(crate) fn replace_sources(
        &mut self,
        is_svg: bool,
        left_source: ImageDiffSideSource,
        right_source: ImageDiffSideSource,
    ) {
        self.is_svg = is_svg;
        self.generation = self.generation.wrapping_add(1).max(1);
        self.left = DiffImageSideState::new(left_source);
        self.right = DiffImageSideState::new(right_source);
    }

    /// Replaces both side sources only when content/metadata actually changed, avoiding
    /// needless re-decodes and loading flashes on unrelated Git refreshes.
    pub(crate) fn update_sources_if_changed(
        &mut self,
        is_svg: bool,
        left_source: ImageDiffSideSource,
        right_source: ImageDiffSideSource,
    ) -> bool {
        let left_errored = !matches!(self.left.source, ImageDiffSideSource::Missing)
            && matches!(self.left.state, ImageLoadState::Error(_));
        let right_errored = !matches!(self.right.source, ImageDiffSideSource::Missing)
            && matches!(self.right.state, ImageLoadState::Error(_));
        if self.is_svg == is_svg
            && !left_errored
            && !right_errored
            && self.left.source.same_content_as(&left_source)
            && self.right.source.same_content_as(&right_source)
        {
            return false;
        }
        self.replace_sources(is_svg, left_source, right_source);
        true
    }

    pub(crate) fn apply_decoded_side(
        &mut self,
        is_right: bool,
        generation: u64,
        outcome: Result<Arc<DecodedImageAsset>, String>,
    ) {
        if generation != self.generation {
            return;
        }
        let side = if is_right {
            &mut self.right
        } else {
            &mut self.left
        };
        match outcome {
            Ok(asset) => {
                if side.last_svg_max_side == 0 && asset.raster_max_side > 0 {
                    side.last_svg_max_side = asset.raster_max_side;
                }
                side.state = ImageLoadState::Ready(asset);
            }
            Err(err) => {
                side.texture.clear();
                side.state = ImageLoadState::Error(err);
            }
        }
    }

    pub(crate) fn dims_summary(&self) -> String {
        let l = self
            .left
            .ready_asset()
            .map(|a| (a.natural_width, a.natural_height));
        let r = self
            .right
            .ready_asset()
            .map(|a| (a.natural_width, a.natural_height));
        format_dims_delta(l, r)
    }

    pub(crate) fn bytes_summary(&self) -> String {
        let left_missing = matches!(self.left.source, ImageDiffSideSource::Missing);
        let right_missing = matches!(self.right.source, ImageDiffSideSource::Missing);
        let l = self.left.ready_asset().map(|a| a.file_size_bytes);
        let r = self.right.ready_asset().map(|a| a.file_size_bytes);
        match (l, r) {
            (Some(old), Some(new)) => format_byte_delta(Some(old), Some(new)),
            (None, Some(new)) if left_missing => format_byte_delta(None, Some(new)),
            (Some(old), None) if right_missing => format_byte_delta(Some(old), None),
            (Some(sz), None) | (None, Some(sz)) => format_byte_size(sz),
            (None, None) => String::new(),
        }
    }

    fn max_frame_count(&self) -> usize {
        let lf = self.left.ready_asset().map_or(0, |a| a.frames.len());
        let rf = self.right.ready_asset().map_or(0, |a| a.frames.len());
        lf.max(rf)
    }
}

struct DiffSidePaneCtx<'a> {
    pane_rect: Rect,
    id: Id,
    label: &'a str,
    empty_caption: &'a str,
    allow_input: bool,
    pal: &'a ThemePalette,
}

fn paint_diff_side_pane(
    ui: &mut Ui,
    pane: &DiffSidePaneCtx<'_>,
    side: &mut DiffImageSideState,
    shared_view: &mut ImageViewState,
) -> bool {
    let DiffSidePaneCtx {
        pane_rect,
        id,
        label,
        empty_caption,
        allow_input,
        pal,
    } = *pane;
    let mut clicked_focus = false;
    let hdr_h = (pal.m.row_h + 2.0).max(24.0);
    let hdr_rect = Rect::from_min_size(pane_rect.min, Vec2::new(pane_rect.width(), hdr_h));
    let canvas_rect = Rect::from_min_max(
        Pos2::new(
            pane_rect.min.x,
            (pane_rect.min.y + hdr_h).min(pane_rect.max.y),
        ),
        pane_rect.max,
    );

    ui.painter().rect_filled(hdr_rect, 0.0, pal.chrome_bg);
    ui.painter().line_segment(
        [
            Pos2::new(hdr_rect.min.x, hdr_rect.max.y - 0.5),
            Pos2::new(hdr_rect.max.x, hdr_rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_hairline),
    );
    let mut hdr_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id.with("hdr"))
            .max_rect(hdr_rect.shrink2(Vec2::new(10.0, 2.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    hdr_ui.set_clip_rect(hdr_rect.intersect(ui.clip_rect()));
    hdr_ui.label(
        egui::RichText::new(label)
            .font(font_ui_medium(pal.m.font_sm))
            .color(pal.text_primary),
    );
    if let Some(asset) = side.ready_asset() {
        hdr_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format!(
                    "{} x {}  |  {}",
                    asset.natural_width,
                    asset.natural_height,
                    format_byte_size(asset.file_size_bytes)
                ))
                .font(FontId::proportional(pal.m.font_xs))
                .color(pal.text_muted),
            );
        });
    }

    let clipped_canvas = canvas_rect.intersect(ui.clip_rect());

    if matches!(side.source, ImageDiffSideSource::Missing) {
        side.texture.clear();
        let painter = ui.painter_at(clipped_canvas);
        painter.rect_filled(canvas_rect, 0.0, pal.editor_bg);
        let resp = ui.interact(canvas_rect, id.with("missing"), Sense::click());
        if allow_input && resp.clicked() {
            clicked_focus = true;
        }
        let card = Rect::from_center_size(
            canvas_rect.center(),
            Vec2::new((canvas_rect.width() - 16.0).clamp(80.0, 260.0), 54.0),
        );
        let rad = CornerRadius::same(pal.control_radius);
        painter.rect_filled(card, rad, pal.chrome_bg);
        painter.rect_stroke(
            card,
            rad,
            Stroke::new(1.0_f32, pal.border_light),
            egui::StrokeKind::Inside,
        );
        painter.text(
            card.center(),
            egui::Align2::CENTER_CENTER,
            empty_caption,
            FontId::proportional(pal.m.font_sm),
            pal.text_muted,
        );
        return clicked_focus;
    }

    match &side.state {
        ImageLoadState::Ready(asset) => {
            let asset_clone = Arc::clone(asset);
            let mut c_ui = ui.new_child(egui::UiBuilder::new().max_rect(canvas_rect));
            c_ui.set_clip_rect(clipped_canvas);
            if paint_image_canvas_pane(
                &mut c_ui,
                &ImageCanvasPaneCtx {
                    canvas_rect,
                    id: id.with("canvas"),
                    allow_input,
                    pal,
                },
                &asset_clone,
                &mut side.texture,
                shared_view,
            ) {
                clicked_focus = true;
            }
        }
        ImageLoadState::Loading => {
            let painter = ui.painter_at(clipped_canvas);
            painter.rect_filled(canvas_rect, 0.0, pal.editor_bg);
            let resp = ui.interact(canvas_rect, id.with("loading"), Sense::click());
            if allow_input && resp.clicked() {
                clicked_focus = true;
            }
            painter.text(
                canvas_rect.center(),
                egui::Align2::CENTER_CENTER,
                "Decoding image...",
                FontId::proportional(pal.m.font_sm),
                pal.text_muted,
            );
        }
        ImageLoadState::Error(err) => {
            side.texture.clear();
            let painter = ui.painter_at(clipped_canvas);
            painter.rect_filled(canvas_rect, 0.0, pal.editor_bg);
            let resp = ui.interact(canvas_rect, id.with("err"), Sense::click());
            if allow_input && resp.clicked() {
                clicked_focus = true;
            }
            let msg = if err.is_empty() {
                empty_caption
            } else {
                err.as_str()
            };
            let galley = painter.layout(
                msg.to_string(),
                FontId::proportional(pal.m.font_sm),
                pal.warn_color,
                (canvas_rect.width() - 32.0).max(80.0),
            );
            let pos = Pos2::new(
                canvas_rect.center().x - galley.size().x * 0.5,
                canvas_rect.center().y - galley.size().y * 0.5,
            );
            painter.galley(pos, galley, pal.warn_color);
        }
    }
    clicked_focus
}

impl DiffTabState {
    pub(crate) fn is_visual_image_diff_active(&self) -> bool {
        self.image_diff.as_ref().is_some_and(|im| im.visual_mode)
    }

    pub(super) fn show_visual_image_diff_in_tab(
        &mut self,
        ui: &mut Ui,
        render_ctx: &DiffTabRenderCtx<'_>,
        out: &mut DiffTabOutput,
    ) {
        let DiffTabRenderCtx {
            tab_id,
            group_id,
            is_focused,
            pal,
            ..
        } = *render_ctx;
        let modal_open = crate::theme::background_blocked_by_modal(ui);
        let allow_input = !modal_open;
        let full_rect = ui.available_rect_before_wrap();
        if full_rect.width() < 40.0 || full_rect.height() < 40.0 {
            return;
        }
        let _ = ui.allocate_space(full_rect.size());

        let toolbar_h = (pal.m.row_h + 14.0).round();
        let toolbar_rect =
            Rect::from_min_size(full_rect.min, Vec2::new(full_rect.width(), toolbar_h));
        let body_rect = Rect::from_min_max(
            Pos2::new(full_rect.min.x, toolbar_rect.max.y),
            full_rect.max,
        );
        let pane_hdr_h = (pal.m.row_h + 2.0).max(24.0);
        let pane_canvas_sz = Vec2::new(
            (body_rect.width() * 0.5).max(16.0),
            (body_rect.height() - pane_hdr_h).max(16.0),
        );

        // Keyboard shortcuts for series navigation, Jump to Source, zoom, and animation play/pause.
        if is_focused && allow_input && !ui.ctx().egui_wants_keyboard_input() {
            let mut step_file: Option<isize> = None;
            let mut jump_src = false;
            let mut key_zoom: Option<f32> = None;
            let mut reset_one = false;
            let mut reset_fit = false;
            let mut toggle_play = false;
            ui.ctx().input(|i| {
                let cmd = i.modifiers.command || i.modifiers.ctrl;
                let alt = i.modifiers.alt;
                if alt && i.modifiers.shift && !i.modifiers.ctrl && !i.modifiers.mac_cmd {
                    if i.key_pressed(Key::ArrowLeft) {
                        step_file = Some(-1);
                    } else if i.key_pressed(Key::ArrowRight) {
                        step_file = Some(1);
                    }
                }
                if i.key_pressed(Key::F4) && !cmd && !alt && !i.modifiers.shift {
                    jump_src = true;
                }
                if !alt && (i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals)) {
                    key_zoom = Some(1.25);
                } else if !alt && i.key_pressed(Key::Minus) {
                    key_zoom = Some(0.8);
                } else if cmd && !alt && !i.modifiers.shift && i.key_pressed(Key::Num0) {
                    reset_one = true;
                } else if !cmd && !alt && i.key_pressed(Key::F) {
                    reset_fit = true;
                } else if !cmd && !alt && i.key_pressed(Key::Space) {
                    toggle_play = true;
                }
            });
            if let Some(step) = step_file {
                if self.nav_series.as_ref().is_some_and(|s| s.len() > 1) {
                    out.step_series = Some(step);
                }
            }
            if jump_src {
                if let Some(target) = self.source_jump_target() {
                    out.jump_to_source = Some(target);
                }
            }
            if let Some(ref mut im) = self.image_diff {
                let (ref_w, ref_h) = im
                    .right
                    .ready_asset()
                    .or_else(|| im.left.ready_asset())
                    .map_or((256.0, 256.0), |a| {
                        (
                            a.natural_width.max(1) as f32,
                            a.natural_height.max(1) as f32,
                        )
                    });
                if let Some(factor) = key_zoom {
                    im.shared_view
                        .step_zoom(ref_w, ref_h, pane_canvas_sz, factor);
                } else if reset_one {
                    im.shared_view.reset_actual_size();
                } else if reset_fit {
                    im.shared_view.reset_fit();
                } else if toggle_play && im.max_frame_count() > 1 {
                    im.shared_view.playing = !im.shared_view.playing;
                    im.shared_view.last_frame_instant = Some(Instant::now());
                }
            }
        }

        ui.painter().rect_filled(toolbar_rect, 0.0, pal.editor_bg);
        ui.painter().line_segment(
            [
                Pos2::new(toolbar_rect.min.x, toolbar_rect.max.y - 0.5),
                Pos2::new(toolbar_rect.max.x, toolbar_rect.max.y - 0.5),
            ],
            Stroke::new(1.0_f32, pal.border_hairline),
        );

        let nav_series_info = self
            .nav_series
            .as_ref()
            .filter(|s| s.len() > 1)
            .map(|s| (s.index(), s.len()));
        let jump_target = self.source_jump_target();
        let window_focused = ui.ctx().input(|i| i.focused);

        let left_label = self.left_label.as_str();
        let right_label = self.right_label.as_str();
        let Some(ref mut im) = self.image_diff else {
            return;
        };

        // Advance synced animation if either side is animated and window is focused.
        let max_frames = im.max_frame_count();
        if max_frames > 1 {
            let delays: &[std::time::Duration] = im
                .right
                .ready_asset()
                .filter(|a| a.frames.len() == max_frames)
                .or_else(|| im.left.ready_asset())
                .map_or(&[], |a| a.frame_delays());
            if let Some(wait) = im.shared_view.advance_animation(
                Instant::now(),
                delays,
                window_focused && allow_input,
            ) {
                ui.ctx().request_repaint_after(wait);
            }
        }

        // Toolbar layout
        let btn_h = (toolbar_h - 10.0).max(20.0);
        let tb_inner = toolbar_rect.shrink2(Vec2::new(10.0, 4.0));
        let mut tb_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("img_diff_tb", group_id, tab_id))
                .max_rect(tb_inner)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        tb_ui.set_clip_rect(tb_inner.intersect(ui.clip_rect()));
        tb_ui.spacing_mut().item_spacing.x = 5.0;

        let (ic_r, _) =
            tb_ui.allocate_exact_size(Vec2::splat((pal.m.icon_sz - 1.0).max(14.0)), Sense::hover());
        paint_icon(
            tb_ui.painter(),
            ic_r.center(),
            (pal.m.icon_sz - 1.0).max(14.0),
            UiIcon::DiffArrows,
            pal.text_accent,
        );

        if let Some((idx, total)) = nav_series_info {
            let is_mac = cfg!(target_os = "macos");
            if toolbar_icon_btn(
                &mut tb_ui,
                UiIcon::Back,
                format_series_step_tooltip(false, is_mac),
                btn_h,
                pal,
            ) && allow_input
            {
                out.step_series = Some(-1);
                out.clicked_focus = true;
            }
            tb_ui.label(
                egui::RichText::new(format!("{}/{total}", idx + 1))
                    .font(FontId::proportional(pal.m.font_sm))
                    .color(pal.text_muted),
            );
            if toolbar_icon_btn(
                &mut tb_ui,
                UiIcon::Forward,
                format_series_step_tooltip(true, is_mac),
                btn_h,
                pal,
            ) && allow_input
            {
                out.step_series = Some(1);
                out.clicked_focus = true;
            }
        }

        if let Some(target) = jump_target {
            if toolbar_icon_btn(
                &mut tb_ui,
                UiIcon::JumpToSource,
                "Jump to Source (F4)",
                btn_h,
                pal,
            ) && allow_input
            {
                out.jump_to_source = Some(target);
                out.clicked_focus = true;
            }
        }

        if im.is_svg {
            if toolbar_segment_button(
                &mut tb_ui,
                "Visual",
                im.visual_mode,
                "Side-by-side rendered SVG comparison",
                btn_h,
                pal,
            ) && allow_input
            {
                im.visual_mode = true;
                out.clicked_focus = true;
            }
            if toolbar_segment_button(
                &mut tb_ui,
                "XML Diff",
                !im.visual_mode,
                "Switch to 2-way XML text diff for line/hunk staging",
                btn_h,
                pal,
            ) && allow_input
            {
                im.visual_mode = false;
                out.clicked_focus = true;
            }
        }

        // Dimensions & byte delta readout
        let dims_s = im.dims_summary();
        let bytes_s = im.bytes_summary();
        let meta_txt = match (dims_s.is_empty(), bytes_s.is_empty()) {
            (false, false) => format!("{dims_s}  |  {bytes_s}"),
            (false, true) => dims_s,
            (true, false) => bytes_s,
            (true, true) => "Image Diff".to_string(),
        };
        tb_ui.add_space(4.0);
        tb_ui.label(
            egui::RichText::new(meta_txt)
                .font(FontId::proportional(pal.m.font_sm))
                .color(pal.text_muted),
        );

        if max_frames > 1 {
            tb_ui.add_space(6.0);
            if toolbar_icon_btn(&mut tb_ui, UiIcon::Back, "Previous frame", btn_h, pal)
                && allow_input
            {
                im.shared_view.playing = false;
                im.shared_view.step_frame(-1, max_frames);
                out.clicked_focus = true;
            }
            let (play_ic, play_tip) = if im.shared_view.playing {
                (UiIcon::Pause, "Pause synced animation (Space)")
            } else {
                (UiIcon::Play, "Play synced animation (Space)")
            };
            if toolbar_icon_btn(&mut tb_ui, play_ic, play_tip, btn_h, pal) && allow_input {
                im.shared_view.playing = !im.shared_view.playing;
                im.shared_view.last_frame_instant = Some(Instant::now());
                out.clicked_focus = true;
            }
            if toolbar_icon_btn(&mut tb_ui, UiIcon::Forward, "Next frame", btn_h, pal)
                && allow_input
            {
                im.shared_view.playing = false;
                im.shared_view.step_frame(1, max_frames);
                out.clicked_focus = true;
            }
        }

        // Right-aligned synced zoom controls
        let (ref_w, ref_h) = im
            .right
            .ready_asset()
            .or_else(|| im.left.ready_asset())
            .map_or((256.0, 256.0), |a| {
                (
                    a.natural_width.max(1) as f32,
                    a.natural_height.max(1) as f32,
                )
            });
        tb_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if compact_button(
                ui,
                "Fit",
                matches!(im.shared_view.fit_mode, ImageFitMode::FitToWindow),
                pal,
            )
            .on_hover_text("Fit both images to panes (F)")
            .clicked()
                && allow_input
            {
                im.shared_view.reset_fit();
                out.clicked_focus = true;
            }
            let eff_z = im.shared_view.effective_zoom(ref_w, ref_h, pane_canvas_sz);
            if compact_button(ui, "1:1", (eff_z - 1.0).abs() < 0.01, pal)
                .on_hover_text(format_actual_size_tooltip(cfg!(target_os = "macos")))
                .clicked()
                && allow_input
            {
                im.shared_view.reset_actual_size();
                out.clicked_focus = true;
            }
            if compact_button(ui, "+", false, pal)
                .on_hover_text("Zoom in (+)")
                .clicked()
                && allow_input
            {
                im.shared_view.step_zoom(ref_w, ref_h, pane_canvas_sz, 1.25);
                out.clicked_focus = true;
            }
            let pct = (eff_z * 100.0).round() as u32;
            ui.label(
                egui::RichText::new(format!("{pct}%"))
                    .font(FontId::proportional(pal.m.font_sm))
                    .color(pal.text_primary),
            );
            if compact_button(ui, "-", false, pal)
                .on_hover_text("Zoom out (-)")
                .clicked()
                && allow_input
            {
                im.shared_view.step_zoom(ref_w, ref_h, pane_canvas_sz, 0.8);
                out.clicked_focus = true;
            }
        });

        // Split body 50/50 side-by-side with center divider line
        let mid_x = (body_rect.min.x + body_rect.width() * 0.5).round();
        let left_r = Rect::from_min_max(body_rect.min, Pos2::new(mid_x, body_rect.max.y));
        let right_r = Rect::from_min_max(Pos2::new(mid_x + 1.0, body_rect.min.y), body_rect.max);

        if paint_diff_side_pane(
            ui,
            &DiffSidePaneCtx {
                pane_rect: left_r,
                id: Id::unique(("img_diff_l", group_id, tab_id)),
                label: left_label,
                empty_caption: "Not present (Added)",
                allow_input,
                pal,
            },
            &mut im.left,
            &mut im.shared_view,
        ) {
            out.clicked_focus = true;
        }
        ui.painter().line_segment(
            [
                Pos2::new(mid_x + 0.5, body_rect.min.y),
                Pos2::new(mid_x + 0.5, body_rect.max.y),
            ],
            Stroke::new(1.0_f32, pal.border_dark),
        );
        if paint_diff_side_pane(
            ui,
            &DiffSidePaneCtx {
                pane_rect: right_r,
                id: Id::unique(("img_diff_r", group_id, tab_id)),
                label: right_label,
                empty_caption: "Deleted",
                allow_input,
                pal,
            },
            &mut im.right,
            &mut im.shared_view,
        ) {
            out.clicked_focus = true;
        }
    }
}
