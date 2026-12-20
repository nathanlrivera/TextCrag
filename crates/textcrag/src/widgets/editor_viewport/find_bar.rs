//! Floating top-right in-file Find & Replace overlay card (`Ctrl+F` / `Ctrl+R`) that never shifts editor lines.

use super::{
    editor_line_height, jump_find_match, EditorViewState, EditorViewportContext,
    EditorViewportOutcome,
};
use crate::theme::compact_button;
use crate::widgets::icons::{icon_button, UiIcon};
use crate::widgets::menu_and_bars::menu_row;
use crag_core::{ActionId, KeymapRegistry, TextBuffer};
use crag_search::{
    find_all_in_buffer, replace_all_in_buffer, replace_single_in_buffer, LexicalContextFilter,
    MatchSpan, SearchOptions,
};
use crag_syntax::{LanguageId, SyntaxSnapshot};
use egui::{CornerRadius, FontId, Key, Pos2, Rect, Sense, Stroke, Ui};

pub(crate) fn lexical_unavailable_explanation(
    buf: &TextBuffer,
    opts: &SearchOptions,
    snap: Option<&SyntaxSnapshot>,
) -> Option<String> {
    if crag_search::lexical_filter_syntax_ready(buf, opts, snap) {
        return None;
    }
    if buf.is_large_file {
        Some(format!(
            "{} is unavailable for files >= 2 MiB (full syntax analysis skipped); switch filter to Anywhere",
            opts.context_filter.label()
        ))
    } else {
        Some(format!(
            "{} requires syntax analysis for the current buffer version; switch filter to Anywhere",
            opts.context_filter.label()
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SyntaxCacheKey {
    language: LanguageId,
    buffer_version: u64,
    snapshot_id: u64,
    is_analyzed: bool,
    lines_len: usize,
    folds_len: usize,
    folds_hash: u64,
}

pub(super) fn syntax_snapshot_cache_key(snap: Option<&SyntaxSnapshot>) -> Option<SyntaxCacheKey> {
    snap.map(|s| SyntaxCacheKey {
        language: s.language,
        buffer_version: s.buffer_version,
        snapshot_id: s.snapshot_id,
        is_analyzed: s.is_analyzed,
        lines_len: s.lines.len(),
        folds_len: s.folds.len(),
        folds_hash: super::layout::hash_fold_regions(&s.folds),
    })
}

#[derive(Debug, Default, Clone)]
pub(crate) struct InFileFindState {
    pub(crate) open: bool,
    pub(crate) replace_mode: bool,
    pub(crate) opts: SearchOptions,
    pub(crate) replacement: String,
    pub(crate) matches: Vec<MatchSpan>,
    pub(crate) current_match: usize,
    pub(crate) regex_error: Option<String>,
    pub(crate) lexical_unavailable_reason: Option<String>,
    pub(crate) request_focus_query: bool,
    pub(super) input_had_focus: bool,
    cached_buf_version: Option<u64>,
    cached_opts: Option<SearchOptions>,
    cached_syntax_ready: bool,
    cached_language_override: Option<Option<String>>,
    cached_syntax_key: Option<Option<SyntaxCacheKey>>,
}

impl InFileFindState {
    pub(crate) fn options_requires_syntax(&self) -> bool {
        self.opts.context_filter != LexicalContextFilter::Anywhere
    }

    /// Drops cached find metadata so the next sync recomputes against current language and syntax.
    pub(crate) fn invalidate_cache(&mut self) {
        self.cached_buf_version = None;
        self.cached_opts = None;
        self.cached_syntax_ready = false;
        self.cached_language_override = None;
        self.cached_syntax_key = None;
    }

    #[cfg(test)]
    pub(crate) fn is_cache_valid(&self) -> bool {
        self.cached_buf_version.is_some()
    }

    /// Recomputes cached matches when the find bar's buffer version, search options, language,
    /// syntax snapshot, or lexical syntax readiness changed since the previous compute.
    pub(crate) fn sync_if_stale(&mut self, buf: &TextBuffer, snap: Option<&SyntaxSnapshot>) {
        if !self.open {
            return;
        }
        let syntax_ready = crag_search::lexical_filter_syntax_ready(buf, &self.opts, snap);
        let syntax_key = syntax_snapshot_cache_key(snap);
        if self.cached_buf_version != Some(buf.version)
            || self.cached_opts.as_ref() != Some(&self.opts)
            || self.cached_syntax_ready != syntax_ready
            || self.cached_language_override.as_ref() != Some(&buf.language_override)
            || self.cached_syntax_key.as_ref() != Some(&syntax_key)
        {
            self.recompute(buf, snap);
        } else {
            self.lexical_unavailable_reason =
                lexical_unavailable_explanation(buf, &self.opts, snap);
        }
    }

    pub(crate) fn recompute(&mut self, buf: &TextBuffer, snap: Option<&SyntaxSnapshot>) {
        self.cached_buf_version = Some(buf.version);
        self.cached_opts = Some(self.opts.clone());
        self.cached_syntax_ready = crag_search::lexical_filter_syntax_ready(buf, &self.opts, snap);
        self.cached_language_override = Some(buf.language_override.clone());
        self.cached_syntax_key = Some(syntax_snapshot_cache_key(snap));
        self.lexical_unavailable_reason = lexical_unavailable_explanation(buf, &self.opts, snap);
        if !self.open || self.opts.query.is_empty() {
            self.matches.clear();
            self.regex_error = None;
            return;
        }
        if self.lexical_unavailable_reason.is_some() {
            self.matches.clear();
            self.regex_error = None;
            return;
        }
        match find_all_in_buffer(buf, &self.opts, snap) {
            Ok(m) => {
                self.matches = m;
                self.regex_error = None;
                if self.current_match >= self.matches.len() {
                    self.current_match = 0;
                }
            }
            Err(e) => {
                self.matches.clear();
                self.regex_error = Some(e.to_string());
            }
        }
    }
}

fn short_filter_label(filter: LexicalContextFilter) -> &'static str {
    match filter {
        LexicalContextFilter::Anywhere => "Filter",
        LexicalContextFilter::InComments => "Comments",
        LexicalContextFilter::InStrings => "Strings",
        LexicalContextFilter::ExceptComments => "!Comments",
        LexicalContextFilter::ExceptStrings => "!Strings",
    }
}

#[derive(Debug, Clone, Copy)]
struct FindBarLayout {
    card_w: f32,
    inner_w: f32,
    input_w: f32,
    pad_x: i8,
    item_gap: f32,
    compact: bool,
}

fn compute_find_bar_layout(text_rect_w: f32, scale: f32) -> FindBarLayout {
    let max_card_w = (text_rect_w - 8.0).max(240.0);
    let card_w = (700.0 * scale).round().min(max_card_w);
    let compact = card_w < (560.0 * scale);
    let pad_x: i8 = if compact { 6 } else { 10 };
    let inner_w = (card_w - f32::from(pad_x) * 2.0).max(0.0);
    let t = ((card_w / scale - 320.0) / (680.0 - 320.0)).clamp(0.0, 1.0);
    let input_w = ((64.0 + t * 66.0) * scale)
        .round()
        .min((inner_w - 64.0).max(56.0));
    let item_gap = if compact { 2.0 } else { 4.0 };
    FindBarLayout {
        card_w,
        inner_w,
        input_w,
        pad_x,
        item_gap,
        compact,
    }
}

fn tooltip_with_shortcut(base: &str, keymap: &KeymapRegistry, action: ActionId) -> String {
    let sc = keymap.shortcut_label(action);
    if sc.is_empty() {
        base.to_owned()
    } else {
        format!("{base} ({sc})")
    }
}

pub(super) fn render_find_replace_overlay(
    ui: &mut Ui,
    id_salt: &(impl std::hash::Hash + std::fmt::Debug),
    text_rect: Rect,
    buf: &mut TextBuffer,
    view: &mut EditorViewState,
    ctx_data: &EditorViewportContext<'_>,
    outcome: &mut EditorViewportOutcome,
) {
    let pal = ctx_data.pal;
    let modal_open = crate::theme::background_blocked_by_modal(ui);
    let overlay_open_at_start = crate::theme::any_overlay_menu_or_popup_open(ui.ctx());
    let allow_controls = !modal_open && (ctx_data.allow_input || ctx_data.is_focused);
    let lh = editor_line_height(ctx_data.cfg);
    let mut input_has_focus_now = false;
    let layout = compute_find_bar_layout(text_rect.width(), pal.m.scale);
    let card_w = layout.card_w;
    let compact = layout.compact;
    let input_w = layout.input_w;
    let pad_x = layout.pad_x;
    let toggle_slot_w = pal.m.row_h.max((pal.m.icon_sz + 12.0).round());
    let anchor = Pos2::new(
        (text_rect.max.x - card_w - 6.0).max(text_rect.min.x + 4.0),
        text_rect.min.y + 10.0,
    );

    let area_id = ui.scope_id().with((id_salt, "find_overlay_card"));
    let card_radius = (pal.control_radius + 2).min(pal.popup_radius);
    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .fade_in(false)
        .fixed_pos(anchor)
        .constrain_to(text_rect.shrink(3.0))
        .show(ui.ctx(), |ui| {
            let shadow = pal.popup_shadow();
            egui::Frame::NONE
                .fill(pal.popup_bg)
                .stroke(Stroke::new(1.0_f32, pal.border_control))
                .corner_radius(CornerRadius::same(card_radius))
                .shadow(shadow)
                .inner_margin(egui::Margin::symmetric(pad_x, 10))
                .show(ui, |ui| {
                    ui.set_width(layout.inner_w);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let mut changed = false;

                    // Top row: Replace chevron, Find input, Cc/W/.* toggles, Sel, Filter popup, count, Prev/Next, Close
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(layout.item_gap, 8.0);
                        let chev = if view.find_bar.replace_mode {
                            UiIcon::ChevronDown
                        } else {
                            UiIcon::ChevronRight
                        };
                        let replace_tip = tooltip_with_shortcut(
                            "Toggle Replace",
                            ctx_data.keymap,
                            ActionId::ReplaceInFile,
                        );
                        if icon_button(ui, chev, pal.text_muted, None, &replace_tip, pal)
                            && allow_controls
                        {
                            view.find_bar.replace_mode = !view.find_bar.replace_mode;
                        }
                        let q_id = ui.scope_id().with((id_salt, "find_bar_query"));
                        if !allow_controls {
                            ui.ctx().memory_mut(|m| {
                                if m.has_focus(q_id) {
                                    m.surrender_focus(q_id);
                                }
                            });
                        }
                        let q_resp = ui.add(
                            egui::TextEdit::singleline(&mut view.find_bar.opts.query)
                                .id(q_id)
                                .interactive(allow_controls)
                                .desired_width(input_w)
                                .margin(egui::Margin::symmetric(if compact { 6 } else { 8 }, 5))
                                .hint_text("Find..."),
                        );
                        if allow_controls && view.find_bar.request_focus_query {
                            q_resp.request_focus();
                            view.find_bar.request_focus_query = false;
                            input_has_focus_now = true;
                        }
                        if allow_controls
                            && (q_resp.clicked() || q_resp.gained_focus() || q_resp.changed())
                        {
                            outcome.clicked_focus = true;
                        }
                        if q_resp.changed() {
                            changed = true;
                        }
                        if allow_controls
                            && q_resp.lost_focus()
                            && ui.input(|i| i.key_pressed(Key::Enter))
                        {
                            jump_find_match(buf, view, !ui.input(|i| i.modifiers.shift), lh);
                            outcome.caret_moved = true;
                            q_resp.request_focus();
                            input_has_focus_now = true;
                        }
                        if q_resp.has_focus() || ui.ctx().memory(|m| m.has_focus(q_id)) {
                            input_has_focus_now = true;
                        }
                        if allow_controls
                            && (q_resp.has_focus() || q_resp.lost_focus())
                            && !overlay_open_at_start
                            && !crate::theme::any_overlay_menu_or_popup_open(ui.ctx())
                            && ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            view.find_bar.open = false;
                        }

                        if compact_button(ui, "Cc", view.find_bar.opts.case_sensitive, pal)
                            .on_hover_text("Match Case")
                            .clicked()
                            && allow_controls
                        {
                            view.find_bar.opts.case_sensitive = !view.find_bar.opts.case_sensitive;
                            changed = true;
                        }
                        if compact_button(ui, "W", view.find_bar.opts.whole_word, pal)
                            .on_hover_text("Whole Words")
                            .clicked()
                            && allow_controls
                        {
                            view.find_bar.opts.whole_word = !view.find_bar.opts.whole_word;
                            changed = true;
                        }
                        if compact_button(ui, ".*", view.find_bar.opts.use_regex, pal)
                            .on_hover_text("Regex")
                            .clicked()
                            && allow_controls
                        {
                            view.find_bar.opts.use_regex = !view.find_bar.opts.use_regex;
                            changed = true;
                        }

                        let in_sel = view.find_bar.opts.in_selection.is_some();
                        if compact_button(ui, "Sel", in_sel, pal)
                            .on_hover_text("In Selection")
                            .clicked()
                            && allow_controls
                        {
                            if in_sel {
                                view.find_bar.opts.in_selection = None;
                            } else if !view.carets.primary().is_empty() {
                                view.find_bar.opts.in_selection =
                                    Some(view.carets.primary().range());
                            }
                            changed = true;
                        }

                        // Compact LexicalContextFilter popup button
                        let filter_active =
                            view.find_bar.opts.context_filter != LexicalContextFilter::Anywhere;
                        let filter_popup_id = ui.scope_id().with("find_ctx_filter_popup");
                        let filter_btn = compact_button(
                            ui,
                            short_filter_label(view.find_bar.opts.context_filter),
                            filter_active,
                            pal,
                        )
                        .on_hover_text(format!(
                            "Lexical Context: {}",
                            view.find_bar.opts.context_filter.label()
                        ));
                        let filter_toggle_cmd =
                            (filter_btn.clicked() && allow_controls).then(|| {
                                egui::SetOpenCommand::Bool(!egui::Popup::is_id_open(
                                    ui.ctx(),
                                    filter_popup_id,
                                ))
                            });
                        egui::Popup::from_response(&filter_btn)
                            .id(filter_popup_id)
                            .open_memory(filter_toggle_cmd)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                            .show(|ui| {
                                if !allow_controls {
                                    egui::Popup::close_id(ui.ctx(), filter_popup_id);
                                    return;
                                }
                                ui.set_min_width(160.0 * pal.m.scale);
                                for cf in LexicalContextFilter::all() {
                                    if menu_row(
                                        ui,
                                        Some(view.find_bar.opts.context_filter == *cf),
                                        cf.label(),
                                        "",
                                        pal,
                                    ) && allow_controls
                                    {
                                        view.find_bar.opts.context_filter = *cf;
                                        changed = true;
                                        egui::Popup::close_id(ui.ctx(), filter_popup_id);
                                    }
                                }
                            });

                        if changed {
                            view.find_bar.recompute(buf, Some(ctx_data.snap));
                        } else {
                            view.find_bar.sync_if_stale(buf, Some(ctx_data.snap));
                        }
                        let lexical_blocked = view.find_bar.lexical_unavailable_reason.is_some();

                        let (count_txt, count_col) =
                            if let Some(ref err) = view.find_bar.regex_error {
                                (format!("Regex err: {err}"), pal.error_color)
                            } else if lexical_blocked {
                                ("Syntax N/A".to_string(), pal.error_color)
                            } else if view.find_bar.matches.is_empty() {
                                ("0 results".to_string(), pal.text_muted)
                            } else {
                                (
                                    format!(
                                        "{}/{}",
                                        view.find_bar.current_match + 1,
                                        view.find_bar.matches.len()
                                    ),
                                    pal.text_primary,
                                )
                            };
                        let count_galley = ui.painter().layout_no_wrap(
                            count_txt,
                            FontId::proportional(pal.m.font_sm),
                            count_col,
                        );
                        let min_count_w = (36.0 * pal.m.scale).round();
                        let max_count_w = if view.find_bar.regex_error.is_some() {
                            (124.0 * pal.m.scale).round()
                        } else {
                            (84.0 * pal.m.scale).round()
                        };
                        let count_w =
                            (count_galley.size().x.ceil() + 4.0).clamp(min_count_w, max_count_w);
                        let (cnt_r, _) = ui
                            .allocate_exact_size(egui::vec2(count_w, pal.m.row_h), Sense::hover());
                        ui.painter()
                            .with_clip_rect(cnt_r.intersect(ui.clip_rect()))
                            .galley(
                                Pos2::new(
                                    cnt_r.min.x + 2.0,
                                    (cnt_r.center().y - count_galley.size().y * 0.5).round(),
                                ),
                                count_galley,
                                egui::Color32::TRANSPARENT,
                            );

                        let prev_tip = tooltip_with_shortcut(
                            "Previous Match",
                            ctx_data.keymap,
                            ActionId::FindPrev,
                        );
                        if icon_button(ui, UiIcon::PushUp, pal.text_primary, None, &prev_tip, pal)
                            && allow_controls
                        {
                            jump_find_match(buf, view, false, lh);
                            outcome.caret_moved = true;
                        }
                        let next_tip = tooltip_with_shortcut(
                            "Next Match",
                            ctx_data.keymap,
                            ActionId::FindNext,
                        );
                        if icon_button(ui, UiIcon::PullDown, pal.text_primary, None, &next_tip, pal)
                            && allow_controls
                        {
                            jump_find_match(buf, view, true, lh);
                            outcome.caret_moved = true;
                        }
                        if !view.find_bar.replace_mode {
                            ui.add_enabled_ui(
                                view.find_bar.lexical_unavailable_reason.is_none(),
                                |ui| {
                                    if compact_button(ui, "Select All", false, pal)
                                        .on_hover_text("Select All Matches")
                                        .clicked()
                                        && allow_controls
                                    {
                                        outcome.select_all_find_matches = true;
                                    }
                                },
                            );
                        }
                        if icon_button(ui, UiIcon::Close, pal.text_muted, None, "Close (Esc)", pal)
                            && allow_controls
                        {
                            view.find_bar.open = false;
                        }
                    });

                    // Second row (when Replace mode is expanded)
                    if view.find_bar.replace_mode {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(layout.item_gap, 8.0);
                            ui.allocate_exact_size(
                                egui::vec2(toggle_slot_w, pal.m.row_h),
                                Sense::hover(),
                            );
                            let r_id = ui.scope_id().with((id_salt, "find_bar_replace"));
                            if !allow_controls {
                                ui.ctx().memory_mut(|m| {
                                    if m.has_focus(r_id) {
                                        m.surrender_focus(r_id);
                                    }
                                });
                            }
                            let r_resp = ui.add(
                                egui::TextEdit::singleline(&mut view.find_bar.replacement)
                                    .id(r_id)
                                    .interactive(allow_controls)
                                    .desired_width(input_w)
                                    .margin(egui::Margin::symmetric(if compact { 6 } else { 8 }, 5))
                                    .hint_text("Replace with ($1, ${name}, \\u...)"),
                            );
                            if allow_controls
                                && (r_resp.clicked() || r_resp.gained_focus() || r_resp.changed())
                            {
                                outcome.clicked_focus = true;
                            }
                            if r_resp.has_focus() || ui.ctx().memory(|m| m.has_focus(r_id)) {
                                input_has_focus_now = true;
                            }
                            if allow_controls
                                && (r_resp.has_focus() || r_resp.lost_focus())
                                && !overlay_open_at_start
                                && !crate::theme::any_overlay_menu_or_popup_open(ui.ctx())
                                && ui.input(|i| i.key_pressed(Key::Escape))
                            {
                                view.find_bar.open = false;
                            }
                            if compact_button(ui, "AB", view.find_bar.opts.preserve_case, pal)
                                .on_hover_text("Preserve Case")
                                .clicked()
                                && allow_controls
                            {
                                view.find_bar.opts.preserve_case =
                                    !view.find_bar.opts.preserve_case;
                            }
                            ui.add_enabled_ui(
                                view.find_bar.lexical_unavailable_reason.is_none(),
                                |ui| {
                                    if compact_button(ui, "Replace", false, pal).clicked()
                                        && allow_controls
                                    {
                                        view.find_bar.sync_if_stale(buf, Some(ctx_data.snap));
                                        if let Some(m) = view
                                            .find_bar
                                            .matches
                                            .get(view.find_bar.current_match)
                                            .cloned()
                                        {
                                            let rep = view.find_bar.replacement.clone();
                                            let opts = view.find_bar.opts.clone();
                                            let len_before = buf.len_chars();
                                            let was_zero_width = m.start_char == m.end_char;
                                            let prev_idx = view.find_bar.current_match;
                                            if replace_single_in_buffer(
                                                buf,
                                                &mut view.carets,
                                                &opts,
                                                &m,
                                                &rep,
                                                Some(ctx_data.snap),
                                            )
                                            .unwrap_or(false)
                                            {
                                                let len_after = buf.len_chars();
                                                let delta =
                                                    len_after as isize - len_before as isize;
                                                if let Some((s, e)) =
                                                    view.find_bar.opts.in_selection
                                                {
                                                    let new_e = ((e as isize + delta)
                                                        .max(s as isize)
                                                        as usize)
                                                        .min(len_after);
                                                    view.find_bar.opts.in_selection =
                                                        Some((s.min(new_e), new_e));
                                                }
                                                view.find_bar.recompute(buf, Some(ctx_data.snap));
                                                if was_zero_width
                                                    && !view.find_bar.matches.is_empty()
                                                    && view
                                                        .find_bar
                                                        .matches
                                                        .get(prev_idx)
                                                        .is_some_and(|nm| {
                                                            nm.start_char == m.start_char
                                                        })
                                                {
                                                    view.find_bar.current_match = (prev_idx + 1)
                                                        % view.find_bar.matches.len();
                                                }
                                                outcome.edited = true;
                                            }
                                        }
                                    }
                                    if compact_button(ui, "Replace All", false, pal).clicked()
                                        && allow_controls
                                    {
                                        let rep = view.find_bar.replacement.clone();
                                        let opts = view.find_bar.opts.clone();
                                        let len_before = buf.len_chars();
                                        if replace_all_in_buffer(
                                            buf,
                                            &mut view.carets,
                                            &opts,
                                            &rep,
                                            Some(ctx_data.snap),
                                        )
                                        .unwrap_or(0)
                                            > 0
                                        {
                                            let len_after = buf.len_chars();
                                            let delta = len_after as isize - len_before as isize;
                                            if let Some((s, e)) = view.find_bar.opts.in_selection {
                                                let new_e = ((e as isize + delta).max(s as isize)
                                                    as usize)
                                                    .min(len_after);
                                                view.find_bar.opts.in_selection =
                                                    Some((s.min(new_e), new_e));
                                            }
                                            view.find_bar.recompute(buf, Some(ctx_data.snap));
                                            outcome.edited = true;
                                        }
                                    }
                                    if compact_button(ui, "Select All", false, pal)
                                        .on_hover_text("Select All Matches")
                                        .clicked()
                                        && allow_controls
                                    {
                                        outcome.select_all_find_matches = true;
                                    }
                                },
                            );
                        });
                    }
                    if let Some(ref reason) = view.find_bar.lexical_unavailable_reason {
                        ui.label(
                            egui::RichText::new(reason)
                                .size(pal.m.font_sm)
                                .color(pal.error_color),
                        );
                    }
                });
        });
    view.find_bar.input_had_focus = view.find_bar.open && allow_controls && input_has_focus_now;
    if allow_controls {
        let area_rect = area_resp.response.rect;
        let area_layer = area_resp.response.layer_id;
        let press_pos = ui.input(|i| {
            (i.pointer.primary_pressed() || i.pointer.secondary_pressed())
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        if press_pos.is_some_and(|pos| {
            area_rect.contains(pos)
                && ui
                    .ctx()
                    .layer_id_at(pos)
                    .is_none_or(|layer| layer == area_layer)
        }) {
            outcome.clicked_focus = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_bar_layout_scales_smoothly_without_cliff_and_never_overflows_card() {
        let mut prev_input_w = 0.0_f32;
        for w in (240..=760).step_by(2) {
            let l = compute_find_bar_layout(w as f32, 1.0);
            assert!(
                l.inner_w <= l.card_w - f32::from(l.pad_x) * 2.0 + 0.01,
                "inner_w {} overflowed card_w {} (pad_x={}) at text_rect_w={w}",
                l.inner_w,
                l.card_w,
                l.pad_x
            );
            assert!(
                l.input_w >= prev_input_w,
                "input_w dropped from {prev_input_w} to {} at text_rect_w={w}",
                l.input_w
            );
            if prev_input_w > 0.0 {
                assert!(
                    (l.input_w - prev_input_w).abs() <= 4.0,
                    "input_w jumped sharply from {prev_input_w} to {} at text_rect_w={w}",
                    l.input_w
                );
            }
            prev_input_w = l.input_w;
        }
        let l619 = compute_find_bar_layout(631.0, 1.0);
        let l620 = compute_find_bar_layout(632.0, 1.0);
        assert!(
            (l620.input_w - l619.input_w).abs() <= 2.0,
            "no compact cliff near 620px: {} vs {}",
            l619.input_w,
            l620.input_w
        );
    }

    #[test]
    fn find_bar_tooltips_query_live_keymap_across_platforms_and_unbound_actions() {
        let mut overrides = std::collections::HashMap::new();
        let mac_std = KeymapRegistry::from_preset_for_platform(
            crag_core::KeymapPreset::Standard,
            true,
            &overrides,
        );
        let win_std = KeymapRegistry::from_preset_for_platform(
            crag_core::KeymapPreset::Standard,
            false,
            &overrides,
        );

        assert_eq!(
            tooltip_with_shortcut("Toggle Replace", &mac_std, ActionId::ReplaceInFile),
            format!(
                "Toggle Replace ({})",
                mac_std.shortcut_label(ActionId::ReplaceInFile)
            )
        );
        assert_eq!(
            tooltip_with_shortcut("Previous Match", &mac_std, ActionId::FindPrev),
            format!(
                "Previous Match ({})",
                mac_std.shortcut_label(ActionId::FindPrev)
            )
        );
        assert_eq!(
            tooltip_with_shortcut("Next Match", &win_std, ActionId::FindNext),
            format!(
                "Next Match ({})",
                win_std.shortcut_label(ActionId::FindNext)
            )
        );

        overrides.insert("ReplaceInFile".into(), "none".into());
        let unbound = KeymapRegistry::from_preset_for_platform(
            crag_core::KeymapPreset::Standard,
            false,
            &overrides,
        );
        assert_eq!(
            tooltip_with_shortcut("Toggle Replace", &unbound, ActionId::ReplaceInFile),
            "Toggle Replace"
        );
    }
}
