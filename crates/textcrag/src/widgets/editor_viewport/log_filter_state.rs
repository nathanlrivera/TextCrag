//! Live log filter state, cancellable background worker controller, and large/binary file banners.

use super::{EditorViewState, EditorViewportOutcome};
use crate::theme::{compact_button, ThemePalette};
use crate::widgets::icons::{paint_icon, UiIcon};
use crag_core::TextBuffer;
use crag_search::{
    filter_rope_lines, filter_rope_lines_cancellable, LogFilterOptions, LogFilterResult,
};
use egui::{Pos2, Sense, Stroke, Ui};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug)]
struct AsyncLogFilterPayload {
    generation: u64,
    buf_version: u64,
    opts: LogFilterOptions,
    result: Result<LogFilterResult, String>,
}

#[derive(Debug)]
pub(super) struct AsyncLogFilterJob {
    pub(super) cancel: Arc<AtomicBool>,
    rx: crossbeam_channel::Receiver<AsyncLogFilterPayload>,
}

#[derive(Debug, Default, Clone)]
pub(crate) struct LiveLogFilterState {
    pub(crate) opts: LogFilterOptions,
    /// When `true`, large/live filtering runs on a cancellable background thread using O(1) `Rope::clone()`.
    /// Defaults to `false` so deterministic headless unit tests stay synchronous.
    pub(crate) async_mode: bool,
    pub(crate) is_filtering: bool,
    cached_buf_version: u64,
    cached_opts: LogFilterOptions,
    pub(crate) visible_lines: Option<Arc<Vec<usize>>>,
    pub(crate) matched_lines: Option<Arc<Vec<usize>>>,
    pub(crate) match_count: usize,
    pub(crate) regex_error: Option<String>,
    pub(crate) filter_gen: u64,
    in_flight_gen: u64,
    pending_buf_version: u64,
    pending_opts: LogFilterOptions,
    pub(super) in_flight: Option<Arc<AsyncLogFilterJob>>,
}

impl LiveLogFilterState {
    pub(crate) fn cancel_in_flight(&mut self) {
        if let Some(job) = self.in_flight.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.is_filtering = false;
    }

    pub(crate) fn clear(&mut self) {
        self.cancel_in_flight();
        self.opts.query.clear();
        self.visible_lines = None;
        self.matched_lines = None;
        self.match_count = 0;
        self.regex_error = None;
        self.cached_opts = self.opts.clone();
        self.filter_gen = self.filter_gen.wrapping_add(1);
    }

    fn apply_result(
        &mut self,
        res: Result<LogFilterResult, String>,
        buf_version: u64,
        opts: LogFilterOptions,
    ) {
        match res {
            Ok(res) => {
                debug_assert!(
                    res.visible_lines.windows(2).all(|w| w[0] <= w[1]),
                    "log filter visible_lines must remain sorted ascending"
                );
                debug_assert!(
                    res.matched_lines.windows(2).all(|w| w[0] <= w[1]),
                    "log filter matched_lines must remain sorted ascending"
                );
                self.visible_lines = Some(Arc::new(res.visible_lines));
                self.matched_lines = Some(Arc::new(res.matched_lines));
                self.match_count = res.match_count;
                self.regex_error = None;
            }
            Err(err) => {
                self.visible_lines = None;
                self.matched_lines = None;
                self.match_count = 0;
                self.regex_error = Some(err);
            }
        }
        self.cached_buf_version = buf_version;
        self.cached_opts = opts;
        self.filter_gen = self.filter_gen.wrapping_add(1);
    }

    /// Polls any in-flight background log filter worker and applies its result if still current.
    pub(crate) fn poll_async(&mut self) -> bool {
        let Some(job) = self.in_flight.clone() else {
            return false;
        };
        match job.rx.try_recv() {
            Ok(payload) => {
                self.in_flight = None;
                self.is_filtering = false;
                if payload.generation == self.in_flight_gen && !self.opts.query.is_empty() {
                    self.apply_result(payload.result, payload.buf_version, payload.opts);
                    return true;
                }
                false
            }
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                self.in_flight = None;
                self.is_filtering = false;
                false
            }
            Err(crossbeam_channel::TryRecvError::Empty) => false,
        }
    }

    pub(crate) fn sync_if_dirty(&mut self, buf: &TextBuffer) {
        let _ = self.sync_with_ctx(buf, None);
    }

    pub(crate) fn sync_with_ctx(
        &mut self,
        buf: &TextBuffer,
        repaint_ctx: Option<&egui::Context>,
    ) -> bool {
        let updated = self.poll_async();

        if self.opts.query.is_empty() {
            self.cancel_in_flight();
            if self.visible_lines.is_some()
                || self.regex_error.is_some()
                || !self.cached_opts.query.is_empty()
            {
                self.visible_lines = None;
                self.matched_lines = None;
                self.match_count = 0;
                self.regex_error = None;
                self.cached_opts = self.opts.clone();
                self.cached_buf_version = buf.version;
                self.filter_gen = self.filter_gen.wrapping_add(1);
                return true;
            }
            return updated;
        }

        let cache_fresh = self.cached_buf_version == buf.version
            && self.cached_opts == self.opts
            && (self.visible_lines.is_some() || self.regex_error.is_some());
        if cache_fresh {
            self.cancel_in_flight();
            return updated;
        }

        if !self.async_mode {
            let res = filter_rope_lines(&buf.rope, &self.opts);
            let opts = self.opts.clone();
            self.apply_result(res, buf.version, opts);
            return true;
        }

        if self.in_flight.is_some()
            && self.pending_buf_version == buf.version
            && self.pending_opts == self.opts
        {
            return updated;
        }

        self.cancel_in_flight();
        self.in_flight_gen = self.in_flight_gen.wrapping_add(1);
        self.pending_buf_version = buf.version;
        self.pending_opts = self.opts.clone();
        self.is_filtering = true;

        let rope = buf.rope.clone();
        let opts = self.opts.clone();
        let generation = self.in_flight_gen;
        let buf_version = buf.version;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let ctx_bg = repaint_ctx.cloned();
        let (tx, rx) = crossbeam_channel::bounded(1);

        let spawned = std::thread::Builder::new()
            .name("textcrag-log-filter".into())
            .spawn(move || {
                match filter_rope_lines_cancellable(&rope, &opts, &cancel_bg) {
                    Ok(Some(res)) => {
                        let _ = tx.send(AsyncLogFilterPayload {
                            generation,
                            buf_version,
                            opts,
                            result: Ok(res),
                        });
                    }
                    Err(err) => {
                        let _ = tx.send(AsyncLogFilterPayload {
                            generation,
                            buf_version,
                            opts,
                            result: Err(err),
                        });
                    }
                    Ok(None) => {}
                }
                if let Some(ctx) = ctx_bg {
                    ctx.request_repaint();
                }
            });

        if spawned.is_ok() {
            self.in_flight = Some(Arc::new(AsyncLogFilterJob { cancel, rx }));
            updated
        } else {
            self.is_filtering = false;
            let res = filter_rope_lines(&buf.rope, &self.opts);
            let opts = self.opts.clone();
            self.apply_result(res, buf.version, opts);
            true
        }
    }
}

pub(super) fn render_large_or_log_banner(
    ui: &mut Ui,
    id_salt: &(impl std::hash::Hash + std::fmt::Debug),
    buf: &TextBuffer,
    view: &mut EditorViewState,
    allow_input: bool,
    pal: &ThemePalette,
    outcome: &mut EditorViewportOutcome,
) {
    let banner_resp = egui::Frame::NONE
        .fill(pal.editor_bg)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                if buf.is_large_file {
                    let (ic_r, _) = ui.allocate_exact_size(
                        egui::vec2(pal.m.icon_sz, pal.m.icon_sz),
                        Sense::hover(),
                    );
                    paint_icon(
                        ui.painter(),
                        ic_r.center(),
                        (pal.m.icon_sz - 2.0).max(13.0),
                        UiIcon::WarningTriangle,
                        pal.warn_color,
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "Large File Mode ({:.1} MB · viewport-only highlighting)",
                            buf.disk_len as f64 / (1024.0 * 1024.0)
                        ))
                        .size(pal.m.font_sm)
                        .color(pal.warn_color),
                    );
                    ui.separator();
                }
                let tail_lbl = if buf.follow_tail {
                    "Follow Tail: ON"
                } else {
                    "Follow Tail: OFF"
                };
                let (dot_r, _) =
                    ui.allocate_exact_size(egui::vec2(10.0, pal.m.icon_sz), Sense::hover());
                if buf.follow_tail {
                    ui.painter()
                        .circle_filled(dot_r.center(), 4.0, pal.ok_green);
                } else {
                    ui.painter().circle_stroke(
                        dot_r.center(),
                        3.5,
                        Stroke::new(1.25_f32, pal.text_muted),
                    );
                }
                if compact_button(ui, tail_lbl, buf.follow_tail, pal).clicked() && allow_input {
                    outcome.toggle_follow_tail = true;
                }

                ui.separator();

                // Live Regex Log Filter controls
                let has_err = view.log_filter.regex_error.is_some();
                let mut filter_changed = false;
                let border_col = if has_err {
                    pal.error_color
                } else {
                    pal.border_control
                };
                egui::Frame::NONE
                    .fill(pal.surface_raised)
                    .stroke(Stroke::new(1.0_f32, border_col))
                    .corner_radius(egui::CornerRadius::same(pal.control_radius))
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        let filter_id = ui.scope_id().with((id_salt, "live_log_filter_query"));
                        if !allow_input {
                            ui.ctx().memory_mut(|m| {
                                if m.has_focus(filter_id) {
                                    m.surrender_focus(filter_id);
                                }
                            });
                        }
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut view.log_filter.opts.query)
                                .id(filter_id)
                                .interactive(allow_input)
                                .hint_text("Filter lines")
                                .frame(egui::Frame::NONE)
                                .desired_width((150.0 * pal.m.scale).round()),
                        );
                        if allow_input && (resp.clicked() || resp.gained_focus() || resp.changed())
                        {
                            outcome.clicked_focus = true;
                        }
                        if resp.changed() {
                            filter_changed = true;
                        }
                    });

                if compact_button(ui, ".*", view.log_filter.opts.regex, pal)
                    .on_hover_text("Regex filter")
                    .clicked()
                    && allow_input
                {
                    view.log_filter.opts.regex = !view.log_filter.opts.regex;
                    filter_changed = true;
                }
                if compact_button(ui, "Aa", view.log_filter.opts.case_sensitive, pal)
                    .on_hover_text("Match case")
                    .clicked()
                    && allow_input
                {
                    view.log_filter.opts.case_sensitive = !view.log_filter.opts.case_sensitive;
                    filter_changed = true;
                }
                if compact_button(ui, "!", view.log_filter.opts.invert, pal)
                    .on_hover_text("Invert match (exclude matching lines)")
                    .clicked()
                    && allow_input
                {
                    view.log_filter.opts.invert = !view.log_filter.opts.invert;
                    filter_changed = true;
                }

                // Surrounding context stepper (`±0` .. `±10`)
                if compact_button(ui, "−", false, pal)
                    .on_hover_text("Decrease context lines")
                    .clicked()
                    && allow_input
                    && view.log_filter.opts.context_lines > 0
                {
                    view.log_filter.opts.context_lines -= 1;
                    filter_changed = true;
                }
                ui.label(
                    egui::RichText::new(format!("±{}", view.log_filter.opts.context_lines))
                        .size(pal.m.font_sm)
                        .color(if view.log_filter.opts.context_lines > 0 {
                            pal.text_primary
                        } else {
                            pal.text_muted
                        }),
                )
                .on_hover_text("Surrounding context lines shown around each match");
                if compact_button(ui, "+", false, pal)
                    .on_hover_text("Increase context lines")
                    .clicked()
                    && allow_input
                    && view.log_filter.opts.context_lines < 10
                {
                    view.log_filter.opts.context_lines += 1;
                    filter_changed = true;
                }

                if !view.log_filter.opts.query.is_empty()
                    && compact_button(ui, "×", false, pal)
                        .on_hover_text("Clear filter")
                        .clicked()
                    && allow_input
                {
                    view.log_filter.clear();
                    filter_changed = false;
                }

                if filter_changed {
                    view.log_filter.sync_with_ctx(buf, Some(ui.ctx()));
                }

                if view.log_filter.is_filtering {
                    ui.label(
                        egui::RichText::new("Filtering...")
                            .size(pal.m.font_sm)
                            .color(pal.text_accent),
                    );
                } else if let Some(ref err) = view.log_filter.regex_error {
                    ui.label(
                        egui::RichText::new("Invalid regex")
                            .size(pal.m.font_sm)
                            .color(pal.error_color),
                    )
                    .on_hover_text(err);
                } else if !view.log_filter.opts.query.is_empty() {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!(
                                "{} / {} lines",
                                view.log_filter.match_count,
                                buf.len_lines()
                            ))
                            .size(pal.m.font_sm)
                            .color(pal.text_muted),
                        )
                        .extend(),
                    );
                    if view
                        .log_filter
                        .visible_lines
                        .as_ref()
                        .is_some_and(|v| !v.is_empty())
                        && compact_button(ui, "Open in New Tab", false, pal)
                            .on_hover_text("Export filtered lines into a new untitled tab")
                            .clicked()
                        && allow_input
                    {
                        outcome.export_filtered_to_tab = true;
                    }
                }
            });
        });
    let br = banner_resp.response.rect;
    if allow_input {
        let press_pos = ui.input(|i| {
            (i.pointer.primary_pressed() || i.pointer.secondary_pressed())
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        if press_pos.is_some_and(|pos| {
            br.contains(pos)
                && ui
                    .ctx()
                    .layer_id_at(pos)
                    .is_none_or(|layer| layer == ui.layer_id())
        }) {
            outcome.clicked_focus = true;
        }
    }
    ui.painter().line_segment(
        [
            Pos2::new(br.min.x, br.max.y - 0.5),
            Pos2::new(br.max.x, br.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );
}

pub(super) fn render_binary_file_banner(
    ui: &mut Ui,
    buf: &TextBuffer,
    view: &mut EditorViewState,
    allow_input: bool,
    pal: &ThemePalette,
) {
    let banner_resp = egui::Frame::NONE
        .fill(pal.editor_bg)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (ic_r, _) = ui.allocate_exact_size(
                    egui::vec2(pal.m.icon_sz, pal.m.icon_sz),
                    Sense::hover(),
                );
                paint_icon(
                    ui.painter(),
                    ic_r.center(),
                    (pal.m.icon_sz - 2.0).max(13.0),
                    UiIcon::WarningTriangle,
                    pal.warn_color,
                );
                let banner_msg = if buf.is_binary {
                    format!(
                        "Binary file ({} bytes) — read-only hex preview. Use the Encoding menu in the status bar to reload as text.",
                        buf.disk_len
                    )
                } else {
                    "Showing raw text fallback for image file.".to_string()
                };
                ui.label(
                    egui::RichText::new(banner_msg)
                        .size(pal.m.font_sm)
                        .color(pal.warn_color),
                );
                if view.image_view.show_hex_fallback
                    && compact_button(ui, "Back to Image", false, pal).clicked()
                    && allow_input
                {
                    view.image_view.show_hex_fallback = false;
                }
            });
        });
    let br = banner_resp.response.rect;
    ui.painter().line_segment(
        [
            Pos2::new(br.min.x, br.max.y - 0.5),
            Pos2::new(br.max.x, br.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );
}
