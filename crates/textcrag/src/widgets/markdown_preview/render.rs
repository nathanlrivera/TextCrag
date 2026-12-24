//! Theme-native `egui` renderer for [`MarkdownDocument`] and the compact `Code | Split | Preview`
//! tab header bar.

use super::model::{BlockScrollAnchor, MarkdownImageSource, MarkdownViewMode, MarkdownViewState};
use super::parser::{
    MarkdownAlertKind, MarkdownBlock, MarkdownDocument, MarkdownInline, MarkdownListItem,
    MarkdownTableRow, SourceLineSpan, TableAlign, MAX_MARKDOWN_IMAGES, MAX_MARKDOWN_NESTING_DEPTH,
};
use crate::platform_shell::{reveal_in_os_label, CopyPathKind};
use crate::theme::{compact_button, font_ui_medium, ThemePalette};
use crate::widgets::icons::{paint_icon, UiIcon};
use crate::widgets::image_viewer::{
    paint_checkerboard_backdrop, toolbar_segment_button, ImageLoadState, ImageTextureCache,
};
use crate::widgets::menu_and_bars::{menu_row, menu_separator};
use crag_core::{ActionId, KeymapRegistry, ResolvedTheme};
use crag_syntax::{HighlightSpan, SyntaxSnapshot, TokenKind};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Color32, CornerRadius, CursorIcon, FontFamily, FontId, Id, Pos2, Rect, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Maximum per-view GPU image textures retained simultaneously inside a Markdown preview tab.
const MAX_INLINE_IMAGE_TEXTURES: usize = 32;
/// Vertical viewport overscan (in logical pixels) for block-level virtualization.
const VIEWPORT_OVERSCAN_PX: f32 = 240.0;
/// Item count threshold above which top-level lists tail-cull off-screen trailing items.
const VIRTUALIZE_LIST_THRESHOLD: usize = 100;
/// Row count threshold above which top-level tables tail-cull off-screen trailing rows.
const VIRTUALIZE_TABLE_THRESHOLD: usize = 100;
/// Line count threshold above which fenced code blocks layout only the visible line slice.
const VIRTUALIZE_CODE_LINE_THRESHOLD: usize = 120;

/// User interaction returned from [`show_markdown_header`].
#[derive(Default)]
pub(crate) struct MarkdownHeaderOutcome {
    pub(crate) clicked_focus: bool,
    pub(crate) mode_changed: bool,
    pub(crate) sync_scroll_enabled: bool,
    pub(crate) jump_to_heading: Option<(String, usize)>,
}

/// Borrowed inputs for [`show_markdown_preview`].
pub(crate) struct MarkdownPreviewCtx<'a> {
    pub(crate) id_salt: Id,
    pub(crate) doc_version: u64,
    pub(crate) theme: ResolvedTheme,
    pub(crate) editor_font_size: f32,
    pub(crate) is_read_only: bool,
    pub(crate) allow_input: bool,
    pub(crate) has_file_path: bool,
    pub(crate) in_project: bool,
    pub(crate) markdown_images: &'a HashMap<PathBuf, ImageLoadState>,
    pub(crate) pal: &'a ThemePalette,
}

/// User action triggered inside [`show_markdown_preview`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MarkdownPreviewAction {
    ActivateLink(String),
    CopyRaw(String),
    CopyPath(CopyPathKind),
    RevealInProject,
    RevealInOs,
    ToggleTaskCheckbox {
        marker_byte_offset: usize,
        marker_byte_len: usize,
        currently_checked: bool,
    },
    JumpToSourceLine(usize),
}

/// Outcome returned from [`show_markdown_preview`].
#[derive(Default)]
pub(crate) struct MarkdownPreviewOutcome {
    pub(crate) clicked_focus: bool,
    pub(crate) actions: Vec<MarkdownPreviewAction>,
}

/// Renders the slim `Code | Split | Preview` header bar across the top of a Markdown buffer tab.
pub(crate) fn show_markdown_header(
    ui: &mut Ui,
    view: &mut MarkdownViewState,
    doc: Option<&MarkdownDocument>,
    keymap: &KeymapRegistry,
    allow_input: bool,
    id_salt: Id,
    pal: &ThemePalette,
) -> MarkdownHeaderOutcome {
    let mut out = MarkdownHeaderOutcome::default();
    let bar_h = (pal.m.row_h + 6.0).max(28.0);
    let (bar_rect, bar_resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(1.0), bar_h),
        Sense::click(),
    );
    if allow_input && bar_resp.clicked() {
        out.clicked_focus = true;
    }
    ui.painter().rect_filled(bar_rect, 0.0, pal.chrome_bg);
    ui.painter().line_segment(
        [
            Pos2::new(bar_rect.min.x, bar_rect.max.y - 0.5),
            Pos2::new(bar_rect.max.x, bar_rect.max.y - 0.5),
        ],
        Stroke::new(1.0_f32, pal.border_dark),
    );

    let inner = bar_rect.shrink2(Vec2::new(8.0, 3.0));
    let btn_h = (bar_h - 8.0).max(20.0);
    let sc = keymap.shortcut_label(ActionId::ToggleMarkdownPreview);
    let toggle_hint = if sc.is_empty() {
        String::new()
    } else {
        format!(" ({sc})")
    };

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id_salt.with("md_hdr"))
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.set_clip_rect(inner.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing.x = 4.0;

    let code_tip = format!("Show Markdown source editor{toggle_hint}");
    if toolbar_segment_button(
        &mut child,
        "Code",
        view.mode == MarkdownViewMode::Code,
        &code_tip,
        btn_h,
        pal,
    ) && allow_input
    {
        if view.mode != MarkdownViewMode::Code {
            view.set_mode(MarkdownViewMode::Code);
            out.mode_changed = true;
        }
        out.clicked_focus = true;
    }

    let split_tip = format!("Side-by-side Markdown editor and live preview{toggle_hint}");
    if toolbar_segment_button(
        &mut child,
        "Split",
        view.mode == MarkdownViewMode::Split,
        &split_tip,
        btn_h,
        pal,
    ) && allow_input
    {
        if view.mode != MarkdownViewMode::Split {
            view.set_mode(MarkdownViewMode::Split);
            out.mode_changed = true;
        }
        out.clicked_focus = true;
    }

    let preview_tip = format!("Show rendered Markdown preview{toggle_hint}");
    if toolbar_segment_button(
        &mut child,
        "Preview",
        view.mode == MarkdownViewMode::Preview,
        &preview_tip,
        btn_h,
        pal,
    ) && allow_input
    {
        if view.mode != MarkdownViewMode::Preview {
            view.set_mode(MarkdownViewMode::Preview);
            out.mode_changed = true;
        }
        out.clicked_focus = true;
    }

    // Right-aligned contextual controls (Sync Scroll lock in Split, Outline dropdown in Split/Preview)
    let right_ui_rect = Rect::from_min_max(Pos2::new(child.cursor().min.x, inner.min.y), inner.max);
    if right_ui_rect.width() > 40.0 {
        let mut right_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(id_salt.with("md_hdr_right"))
                .max_rect(right_ui_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        right_ui.set_clip_rect(right_ui_rect.intersect(ui.clip_rect()));
        right_ui.spacing_mut().item_spacing.x = 6.0;

        if view.mode != MarkdownViewMode::Code {
            if let Some(d) = doc.filter(|d| !d.headings.is_empty()) {
                let outline_popup_id = id_salt.with("md_outline_popup");
                let outline_btn = paint_outline_button(&mut right_ui, btn_h, pal);
                let outline_toggle_cmd = if allow_input && outline_btn.clicked() {
                    out.clicked_focus = true;
                    Some(egui::SetOpenCommand::Bool(!egui::Popup::is_id_open(
                        right_ui.ctx(),
                        outline_popup_id,
                    )))
                } else {
                    None
                };
                let modal_open = crate::theme::app_modal_open_this_pass(right_ui.ctx());
                egui::Popup::from_response(&outline_btn)
                    .id(outline_popup_id)
                    .open_memory(outline_toggle_cmd)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|pui| {
                        if modal_open {
                            egui::Popup::close_id(pui.ctx(), outline_popup_id);
                            return;
                        }
                        pui.set_min_width((240.0 * pal.m.scale).max(210.0));
                        pui.spacing_mut().item_spacing.y = 0.0;
                        let row_h = pal.m.row_h.round();
                        ScrollArea::vertical()
                            .id_salt(outline_popup_id.with("scroll"))
                            .max_height(320.0)
                            .auto_shrink([false, true])
                            .show_rows(pui, row_h, d.headings.len(), |sui, row_range| {
                                sui.spacing_mut().item_spacing.y = 0.0;
                                for idx in row_range {
                                    if let Some(h) = d.headings.get(idx) {
                                        let indent =
                                            "  ".repeat(usize::from(h.level.saturating_sub(1)));
                                        let title_line = format!("{indent}{}", h.title);
                                        let line_hint = format!("L{}", h.line + 1);
                                        if menu_row(sui, None, &title_line, &line_hint, pal) {
                                            out.jump_to_heading = Some((h.slug.clone(), h.line));
                                            egui::Popup::close_id(sui.ctx(), outline_popup_id);
                                        }
                                    }
                                }
                            });
                    });
            }
        }

        if view.mode == MarkdownViewMode::Split {
            let sync_clicked =
                paint_sync_scroll_button(&mut right_ui, view.sync_scroll, btn_h, pal);
            if allow_input && sync_clicked {
                view.sync_scroll = !view.sync_scroll;
                if view.sync_scroll {
                    out.sync_scroll_enabled = true;
                }
                out.clicked_focus = true;
            }
        }
    }

    out
}

fn paint_sync_scroll_button(ui: &mut Ui, active: bool, height: f32, pal: &ThemePalette) -> bool {
    let font = if active {
        font_ui_medium(pal.m.font_sm)
    } else {
        FontId::proportional(pal.m.font_sm)
    };
    let text_col = if active {
        pal.text_accent
    } else {
        pal.text_muted
    };
    let g = ui
        .painter()
        .layout_no_wrap("Sync Scroll".to_owned(), font, text_col);
    let icon_sz = (pal.m.icon_sz - 3.0).max(11.0);
    let w = (icon_sz + 6.0 + g.size().x + 14.0).round();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::click());
    let bg = if active {
        pal.accent_soft
    } else if resp.hovered() {
        pal.stripe_hover
    } else {
        pal.surface_raised
    };
    let border = if active {
        pal.accent_border
    } else {
        pal.border_control
    };
    let rad = CornerRadius::same(pal.control_radius);
    ui.painter().rect_filled(rect, rad, bg);
    ui.painter()
        .rect_stroke(rect, rad, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    let icon = if active {
        UiIcon::LockClosed
    } else {
        UiIcon::LockOpen
    };
    let icon_center = Pos2::new(rect.min.x + 7.0 + icon_sz * 0.5, rect.center().y);
    paint_icon(ui.painter(), icon_center, icon_sz, icon, text_col);
    ui.painter().galley(
        Pos2::new(
            rect.min.x + 7.0 + icon_sz + 5.0,
            rect.center().y - g.size().y * 0.5,
        ),
        g,
        text_col,
    );
    let tip = if active {
        "Scroll sync ON — click to unlock editor and preview scrolling"
    } else {
        "Scroll sync OFF — click to lock editor and preview scrolling"
    };
    resp.on_hover_text(tip).clicked()
}

fn paint_outline_button(ui: &mut Ui, height: f32, pal: &ThemePalette) -> egui::Response {
    let font = FontId::proportional(pal.m.font_sm);
    let g = ui
        .painter()
        .layout_no_wrap("Outline ▾".to_owned(), font, pal.text_primary);
    let w = (g.size().x + 14.0).round();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::click());
    let bg = if resp.hovered() {
        pal.stripe_hover
    } else {
        pal.surface_raised
    };
    let rad = CornerRadius::same(pal.control_radius);
    ui.painter().rect_filled(rect, rad, bg);
    ui.painter().rect_stroke(
        rect,
        rad,
        Stroke::new(1.0_f32, pal.border_control),
        StrokeKind::Inside,
    );
    ui.painter().galley(
        Pos2::new(
            rect.center().x - g.size().x * 0.5,
            rect.center().y - g.size().y * 0.5,
        ),
        g,
        if resp.hovered() {
            pal.text_bright
        } else {
            pal.text_primary
        },
    );
    resp.on_hover_text("Jump to Markdown heading")
}

/// Renders the cached [`MarkdownDocument`] inside a theme-native scrollable document canvas.
pub(crate) fn show_markdown_preview(
    ui: &mut Ui,
    doc: &MarkdownDocument,
    view: &mut MarkdownViewState,
    ctx_data: &MarkdownPreviewCtx<'_>,
) -> MarkdownPreviewOutcome {
    let mut out = MarkdownPreviewOutcome::default();
    let pal = ctx_data.pal;
    let total_rect = ui.available_rect_before_wrap();
    if total_rect.width() < 20.0 || total_rect.height() < 20.0 {
        let _ = ui.allocate_rect(total_rect, Sense::hover());
        return out;
    }

    let clipped = total_rect.intersect(ui.clip_rect());
    ui.painter_at(clipped)
        .rect_filled(total_rect, 0.0, pal.editor_bg);

    let pad_x = (22.0 * pal.m.scale)
        .round()
        .min((total_rect.width() * 0.12).max(8.0));
    let pad_y = (16.0 * pal.m.scale).round();
    let block_gap = (10.0 * pal.m.scale).round();
    let body_font_size = pal.m.font_md;
    let code_font_size = ctx_data.editor_font_size.clamp(11.0, 24.0);
    let est_inner_w = (total_rect.width() - pad_x * 2.0).max(80.0);
    let est_max_reading_w = (900.0 * pal.m.scale).min(est_inner_w);
    let layout_width_bits = total_rect.width().round().to_bits();
    let font_bits = (body_font_size.to_bits(), code_font_size.to_bits());
    let theme_opt = Some(ctx_data.theme);

    let doc_changed = view.cached_doc_version != Some(ctx_data.doc_version);
    if doc_changed {
        if !view.inline_image_textures.is_empty() {
            let referenced: HashSet<&Path> = doc
                .local_images
                .iter()
                .map(|req| req.path.as_path())
                .collect();
            view.inline_image_textures
                .retain(|path, _| referenced.contains(path.as_path()));
        }
        view.cached_doc_version = Some(ctx_data.doc_version);
    }
    if view.inline_image_textures.len() > MAX_INLINE_IMAGE_TEXTURES {
        let keep_none = HashSet::new();
        enforce_inline_texture_cap(
            &mut view.inline_image_textures,
            &keep_none,
            MAX_INLINE_IMAGE_TEXTURES,
        );
    }

    let layout_changed = doc_changed
        || view.cached_layout_width_bits != layout_width_bits
        || view.cached_layout_font_bits != font_bits
        || view.cached_layout_theme != theme_opt
        || view.cached_block_heights.len() != doc.blocks.len();
    if layout_changed {
        view.heading_y_offsets.clear();
        view.cached_block_heights.clear();
        view.cached_block_heights.reserve(doc.blocks.len());
        let est_ctx = EstimateLayoutCtx {
            body_font_size,
            code_font_size,
            scale: pal.m.scale,
            markdown_images: ctx_data.markdown_images,
        };
        for block in &doc.blocks {
            view.cached_block_heights.push(estimate_block_height(
                block,
                est_max_reading_w,
                &est_ctx,
                0,
            ));
        }
        view.cached_layout_width_bits = layout_width_bits;
        view.cached_layout_font_bits = font_bits;
        view.cached_layout_theme = theme_opt;
    }

    // Resolve any pending `#heading` anchor jump via exact `heading_y_offsets` or estimated block Y.
    let mut need_anchor_followup = false;
    if let Some(slug) = view.pending_anchor_slug.clone() {
        if let Some((heading_id, source_line)) = doc.resolve_heading_slug(&slug) {
            if let Some(&top_y) = view.heading_y_offsets.get(&heading_id) {
                view.pending_force_preview_y = Some(top_y.max(0.0));
                view.pending_anchor_slug = None;
            } else {
                let blocks_start_y = pad_y + if doc.truncated_large_file { 54.0 } else { 0.0 };
                if let Some(est_y) = estimate_y_for_source_line(
                    doc,
                    &view.cached_block_heights,
                    source_line,
                    blocks_start_y,
                    block_gap,
                ) {
                    view.pending_force_preview_y = Some(est_y.max(0.0));
                }
                need_anchor_followup = true;
            }
        } else if !doc.blocks.is_empty() {
            view.pending_anchor_slug = None;
        }
    }

    let mut scroll_area = ScrollArea::vertical()
        .id_salt(ctx_data.id_salt.with("md_preview_scroll"))
        .auto_shrink([false, false]);
    if let Some(forced_y) = view.pending_force_preview_y.take() {
        scroll_area = scroll_area.vertical_scroll_offset(forced_y.max(0.0));
    }

    let mut body_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(ctx_data.id_salt.with("md_preview_host"))
            .max_rect(total_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    body_ui.set_clip_rect(clipped);

    let mut visible_image_paths: HashSet<PathBuf> = HashSet::new();
    let scroll_out = scroll_area.show_viewport(&mut body_ui, |sui, viewport| {
        let default_item_spacing_y = sui.spacing().item_spacing.y;
        sui.spacing_mut().item_spacing.y = 0.0;
        let content_origin_y = sui.cursor().min.y;
        let inner_w = (sui.available_width() - pad_x * 2.0).max(80.0);
        let max_reading_w = (900.0 * pal.m.scale).min(inner_w);
        let side_margin = ((sui.available_width() - max_reading_w) * 0.5).max(pad_x);

        sui.add_space(pad_y);

        if doc.truncated_large_file {
            render_truncated_banner(sui, side_margin, max_reading_w, pal);
            sui.add_space(10.0);
        }

        if doc.blocks.is_empty() {
            sui.horizontal(|hui| {
                hui.add_space(side_margin);
                hui.label(
                    egui::RichText::new("Empty Markdown document")
                        .font(FontId::proportional(pal.m.font_md))
                        .color(pal.text_muted),
                );
            });
        }

        let vis_min_y = (viewport.min.y - VIEWPORT_OVERSCAN_PX).max(0.0);
        let vis_max_y = viewport.max.y + VIEWPORT_OVERSCAN_PX;
        let vis_screen_min_y = content_origin_y + vis_min_y;
        let vis_screen_max_y = content_origin_y + vis_max_y;

        view.block_y_anchors.clear();
        view.block_y_anchors.reserve(doc.blocks.len());

        let mut pending_skip_h = 0.0_f32;
        let mut cur_rel_y = (sui.cursor().min.y - content_origin_y).max(0.0);

        for (block_idx, block) in doc.blocks.iter().enumerate() {
            let cached_h = view
                .cached_block_heights
                .get(block_idx)
                .copied()
                .unwrap_or(0.0);
            let block_top_y = cur_rel_y;
            let span = block.span();

            let is_outside_viewport =
                cached_h > 0.0 && (block_top_y + cached_h < vis_min_y || block_top_y > vis_max_y);
            if is_outside_viewport {
                let block_bottom_y = block_top_y + cached_h;
                view.block_y_anchors.push(BlockScrollAnchor {
                    block_idx,
                    start_line: span.start_line,
                    end_line: span.end_line,
                    top_y: block_top_y,
                    bottom_y: block_bottom_y,
                });
                pending_skip_h += cached_h + block_gap;
                cur_rel_y = block_bottom_y + block_gap;
                continue;
            }

            if pending_skip_h > 0.0 {
                sui.allocate_space(Vec2::new(1.0, pending_skip_h));
                pending_skip_h = 0.0;
            }

            let actual_top_y = (sui.cursor().min.y - content_origin_y).max(0.0);
            let mut render_state = BlockRenderCtx {
                base_id: ctx_data.id_salt.with(("md_blk", block_idx)),
                theme: ctx_data.theme,
                code_font_size,
                is_read_only: ctx_data.is_read_only,
                allow_input: ctx_data.allow_input,
                has_file_path: ctx_data.has_file_path,
                in_project: ctx_data.in_project,
                markdown_images: ctx_data.markdown_images,
                inline_textures: &mut view.inline_image_textures,
                visible_image_paths: &mut visible_image_paths,
                heading_y_offsets: &mut view.heading_y_offsets,
                content_origin_y,
                vis_screen_min_y,
                vis_screen_max_y,
                pal,
                out: &mut out,
            };

            sui.horizontal(|hui| {
                hui.add_space(side_margin);
                hui.allocate_ui_with_layout(
                    Vec2::new(max_reading_w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |bui| {
                        bui.spacing_mut().item_spacing.y = default_item_spacing_y;
                        bui.set_max_width(max_reading_w);
                        render_block(bui, block, &mut render_state, 0);
                    },
                );
            });

            let actual_bottom_y = (sui.cursor().min.y - content_origin_y).max(actual_top_y);
            let measured_h = (actual_bottom_y - actual_top_y).max(1.0);
            if let Some(slot) = view.cached_block_heights.get_mut(block_idx) {
                *slot = measured_h;
            }
            view.block_y_anchors.push(BlockScrollAnchor {
                block_idx,
                start_line: span.start_line,
                end_line: span.end_line,
                top_y: actual_top_y,
                bottom_y: actual_bottom_y,
            });
            sui.add_space(block_gap);
            cur_rel_y = (sui.cursor().min.y - content_origin_y).max(actual_bottom_y + block_gap);
        }

        if pending_skip_h > 0.0 {
            sui.allocate_space(Vec2::new(1.0, pending_skip_h));
        }

        sui.add_space(pad_y * 2.0);
    });

    view.preview_scroll_y = scroll_out.state.clamped_offset().y.max(0.0);
    view.preview_content_height = scroll_out.content_size.y.max(0.0);
    view.preview_viewport_height = scroll_out.inner_rect.height().max(0.0);

    // Refine an anchor jump once the target block enters the viewport and records exact heading Y.
    if need_anchor_followup {
        if let Some(slug) = view.pending_anchor_slug.take() {
            if let Some((heading_id, _)) = doc.resolve_heading_slug(&slug) {
                if let Some(&exact_y) = view.heading_y_offsets.get(&heading_id) {
                    let clamped = exact_y.clamp(0.0, view.max_preview_scroll_y());
                    if (clamped - view.preview_scroll_y).abs() > 1.0 {
                        view.pending_force_preview_y = Some(clamped);
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
    }

    if ctx_data.allow_input
        && ui.input(|i| {
            i.pointer.primary_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| total_rect.contains(p))
        })
    {
        out.clicked_focus = true;
    }

    let _ = ui.allocate_rect(total_rect, Sense::hover());
    out
}

fn render_truncated_banner(ui: &mut Ui, side_margin: f32, width: f32, pal: &ThemePalette) {
    ui.horizontal(|hui| {
        hui.add_space(side_margin);
        egui::Frame::NONE
            .fill(pal.warn_color.gamma_multiply(0.12))
            .stroke(Stroke::new(1.0_f32, pal.warn_color.gamma_multiply(0.45)))
            .corner_radius(CornerRadius::same(pal.control_radius))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(hui, |fui| {
                fui.set_max_width((width - 20.0).max(60.0));
                fui.label(
                    egui::RichText::new(
                        "Large Markdown file (> 2 MB): preview displays the first 2 MB to keep editing responsive.",
                    )
                    .font(FontId::proportional(pal.m.font_sm))
                    .color(pal.warn_color),
                );
            });
    });
}

struct EstimateLayoutCtx<'a> {
    body_font_size: f32,
    code_font_size: f32,
    scale: f32,
    markdown_images: &'a HashMap<PathBuf, ImageLoadState>,
}

fn estimate_inlines_height(
    inlines: &[MarkdownInline],
    avail_w: f32,
    font_size: f32,
    markdown_images: &HashMap<PathBuf, ImageLoadState>,
) -> f32 {
    if inlines.is_empty() {
        return (font_size * 1.35).max(14.0);
    }
    let avg_char_w = (font_size * 0.54).max(4.0);
    let chars_per_line = (avail_w / avg_char_w).floor().max(1.0);
    let line_h = (font_size * 1.35).max(14.0);
    let mut total_h = 0.0_f32;
    let mut run_chars = 0usize;

    let flush_run = |chars: &mut usize, total: &mut f32| {
        if *chars > 0 {
            let lines = (*chars as f32 / chars_per_line).ceil().max(1.0);
            *total += lines * line_h;
            *chars = 0;
        }
    };

    for item in inlines {
        match item {
            MarkdownInline::Text { text, .. } => {
                run_chars = run_chars.saturating_add(text.chars().count());
            }
            MarkdownInline::SoftBreak => {
                run_chars = run_chars.saturating_add(1);
            }
            MarkdownInline::HardBreak => {
                flush_run(&mut run_chars, &mut total_h);
                total_h += line_h;
            }
            MarkdownInline::Image { source, .. } => {
                flush_run(&mut run_chars, &mut total_h);
                let img_h = match source {
                    MarkdownImageSource::LocalPath { path, .. } => {
                        match markdown_images.get(path) {
                            Some(ImageLoadState::Ready(asset)) => {
                                let nat_w = asset.natural_width.max(1) as f32;
                                let nat_h = asset.natural_height.max(1) as f32;
                                let scale = (avail_w.max(48.0) / nat_w).min(1.0);
                                (nat_h * scale).round().max(16.0)
                            }
                            _ => (font_size * 2.2 + 12.0).max(32.0),
                        }
                    }
                    MarkdownImageSource::RemoteUrl(_)
                    | MarkdownImageSource::SkippedCap(_)
                    | MarkdownImageSource::Unsupported(_) => (font_size * 2.2 + 12.0).max(32.0),
                };
                total_h += img_h + 4.0;
            }
        }
    }
    flush_run(&mut run_chars, &mut total_h);
    total_h.max(line_h)
}

fn estimate_list_items_height(
    items: &[MarkdownListItem],
    avail_w: f32,
    ctx: &EstimateLayoutCtx<'_>,
    depth: usize,
) -> f32 {
    if depth > MAX_MARKDOWN_NESTING_DEPTH {
        return (ctx.body_font_size * 1.4).max(16.0);
    }
    let inner_w = (avail_w - 28.0 * ctx.scale).max(40.0);
    let mut h = 0.0_f32;
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            h += 4.0;
        }
        let mut item_h = 0.0_f32;
        for (bidx, child) in item.blocks.iter().enumerate() {
            if bidx > 0 {
                item_h += 4.0;
            }
            item_h += estimate_block_height(child, inner_w, ctx, depth + 1);
        }
        h += item_h.max(ctx.body_font_size * 1.35);
    }
    h.max(12.0)
}

fn estimate_block_height(
    block: &MarkdownBlock,
    avail_w: f32,
    ctx: &EstimateLayoutCtx<'_>,
    depth: usize,
) -> f32 {
    if depth > MAX_MARKDOWN_NESTING_DEPTH {
        return (ctx.body_font_size * 1.4).max(16.0);
    }
    let h = match block {
        MarkdownBlock::Frontmatter { raw, .. } => {
            let lines = raw.lines().count().max(1);
            38.0 + lines as f32 * (ctx.body_font_size * 1.25)
        }
        MarkdownBlock::Heading { level, inlines, .. } => {
            let (font_sz, show_rule) = match *level {
                1 => ((ctx.body_font_size * 1.72).round(), true),
                2 => ((ctx.body_font_size * 1.42).round(), true),
                3 => ((ctx.body_font_size * 1.20).round(), false),
                4 => ((ctx.body_font_size * 1.07).round(), false),
                5 => (ctx.body_font_size, false),
                _ => ((ctx.body_font_size * 0.94).round(), false),
            };
            estimate_inlines_height(inlines, avail_w, font_sz, ctx.markdown_images)
                + if show_rule { 6.0 } else { 0.0 }
        }
        MarkdownBlock::Paragraph { inlines, .. } => {
            estimate_inlines_height(inlines, avail_w, ctx.body_font_size, ctx.markdown_images)
        }
        MarkdownBlock::CodeBlock { code, .. } => {
            let lines = code.split('\n').count().max(1);
            let hdr_h = (26.0 * ctx.scale).max(24.0);
            hdr_h + 16.0 + lines as f32 * (ctx.code_font_size * 1.32)
        }
        MarkdownBlock::BlockQuote { alert, blocks, .. } => {
            let inner_w = (avail_w - 24.0).max(40.0);
            let mut sum = 16.0
                + if alert.is_some() {
                    ctx.body_font_size * 1.6 + 4.0
                } else {
                    0.0
                };
            for (idx, child) in blocks.iter().enumerate() {
                if idx > 0 {
                    sum += 6.0;
                }
                sum += estimate_block_height(child, inner_w, ctx, depth + 1);
            }
            sum
        }
        MarkdownBlock::List { items, .. } => estimate_list_items_height(items, avail_w, ctx, depth),
        MarkdownBlock::Table { headers, rows, .. } => {
            let row_count = usize::from(!headers.is_empty()) + rows.len();
            let row_h = (ctx.body_font_size * 1.35 + 10.0).max(26.0);
            row_count.max(1) as f32 * row_h + 4.0
        }
        MarkdownBlock::ThematicBreak { .. } => 12.0,
    };
    h.max(8.0)
}

fn estimate_y_for_source_line(
    doc: &MarkdownDocument,
    cached_block_heights: &[f32],
    target_line: usize,
    blocks_start_y: f32,
    block_gap: f32,
) -> Option<f32> {
    if doc.blocks.is_empty() {
        return None;
    }
    let mut cur_y = blocks_start_y;
    for (idx, block) in doc.blocks.iter().enumerate() {
        let h = cached_block_heights
            .get(idx)
            .copied()
            .unwrap_or(24.0)
            .max(1.0);
        let span = block.span();
        if target_line <= span.start_line {
            return Some(cur_y);
        }
        if target_line <= span.end_line {
            let line_span = span.end_line.saturating_sub(span.start_line) + 1;
            let offset_lines = target_line.saturating_sub(span.start_line);
            let frac = (offset_lines as f32 / line_span.max(1) as f32).clamp(0.0, 1.0);
            return Some(cur_y + frac * h);
        }
        cur_y += h + block_gap;
    }
    Some((cur_y - block_gap).max(0.0))
}

fn enforce_inline_texture_cap(
    textures: &mut HashMap<PathBuf, ImageTextureCache>,
    keep_paths: &HashSet<PathBuf>,
    max_len: usize,
) {
    while textures.len() > max_len {
        let victim = textures
            .keys()
            .filter(|p| !keep_paths.contains(*p))
            .min()
            .cloned()
            .or_else(|| textures.keys().min().cloned());
        match victim {
            Some(key) => {
                textures.remove(&key);
            }
            None => break,
        }
    }
}

struct BlockRenderCtx<'a> {
    base_id: Id,
    theme: ResolvedTheme,
    code_font_size: f32,
    is_read_only: bool,
    allow_input: bool,
    has_file_path: bool,
    in_project: bool,
    markdown_images: &'a HashMap<PathBuf, ImageLoadState>,
    inline_textures: &'a mut HashMap<PathBuf, ImageTextureCache>,
    visible_image_paths: &'a mut HashSet<PathBuf>,
    heading_y_offsets: &'a mut HashMap<usize, f32>,
    content_origin_y: f32,
    vis_screen_min_y: f32,
    vis_screen_max_y: f32,
    pal: &'a ThemePalette,
    out: &'a mut MarkdownPreviewOutcome,
}

fn render_block(ui: &mut Ui, block: &MarkdownBlock, rctx: &mut BlockRenderCtx<'_>, depth: usize) {
    let pal = rctx.pal;
    if depth > MAX_MARKDOWN_NESTING_DEPTH {
        ui.label(
            egui::RichText::new("… (nesting depth limit reached)")
                .font(FontId::proportional(pal.m.font_xs))
                .italics()
                .color(pal.text_muted),
        );
        return;
    }
    match block {
        MarkdownBlock::Frontmatter {
            kind_label,
            raw,
            span,
        } => {
            render_frontmatter(ui, kind_label, raw, span.start_line, rctx);
        }
        MarkdownBlock::Heading {
            heading_id,
            level,
            inlines,
            span,
            ..
        } => {
            let rel_y = (ui.cursor().min.y - rctx.content_origin_y).max(0.0);
            rctx.heading_y_offsets.insert(*heading_id, rel_y);
            let base_md = pal.m.font_md;
            let (font_sz, text_col, show_rule) = match *level {
                1 => ((base_md * 1.72).round(), pal.text_bright, true),
                2 => ((base_md * 1.42).round(), pal.text_bright, true),
                3 => ((base_md * 1.20).round(), pal.text_bright, false),
                4 => ((base_md * 1.07).round(), pal.text_primary, false),
                5 => (base_md, pal.text_primary, false),
                _ => ((base_md * 0.94).round(), pal.text_muted, false),
            };
            render_inlines_flow(
                ui,
                inlines,
                InlineRenderStyle {
                    font_size: font_sz,
                    default_bold: true,
                    text_color: text_col,
                    source_line: span.start_line,
                    id: rctx
                        .base_id
                        .with(("h", *heading_id, span.start_line, depth)),
                },
                rctx,
            );
            if show_rule {
                ui.add_space(4.0);
                let w = ui.available_width().max(10.0);
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, 2.0), Sense::hover());
                ui.painter().line_segment(
                    [
                        Pos2::new(r.min.x, r.center().y),
                        Pos2::new(r.max.x, r.center().y),
                    ],
                    Stroke::new(1.0_f32, pal.border_hairline),
                );
            }
        }
        MarkdownBlock::Paragraph { inlines, span } => {
            render_inlines_flow(
                ui,
                inlines,
                InlineRenderStyle {
                    font_size: pal.m.font_md,
                    default_bold: false,
                    text_color: pal.text_primary,
                    source_line: span.start_line,
                    id: rctx.base_id.with(("p", span.start_line, depth)),
                },
                rctx,
            );
        }
        MarkdownBlock::CodeBlock {
            lang_label,
            code,
            syntax,
            span,
        } => {
            render_code_block(
                ui,
                lang_label.as_deref(),
                code,
                syntax.as_ref(),
                span.start_line,
                depth,
                rctx,
            );
        }
        MarkdownBlock::BlockQuote {
            alert,
            blocks,
            span,
        } => {
            render_blockquote(ui, *alert, blocks, span.start_line, depth, rctx);
        }
        MarkdownBlock::List {
            start_number,
            items,
            ..
        } => {
            render_list(ui, *start_number, items, depth, rctx);
        }
        MarkdownBlock::Table {
            alignments,
            headers,
            header_span,
            rows,
            span,
        } => {
            render_table(
                ui,
                TableRenderSpec {
                    alignments,
                    headers,
                    header_span: *header_span,
                    rows,
                    table_start_line: span.start_line,
                    depth,
                },
                rctx,
            );
        }
        MarkdownBlock::ThematicBreak { span } => {
            let w = ui.available_width().max(16.0);
            let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 12.0), Sense::click());
            ui.painter().line_segment(
                [
                    Pos2::new(r.min.x, r.center().y),
                    Pos2::new(r.max.x, r.center().y),
                ],
                Stroke::new(1.5_f32, pal.border_light),
            );
            if rctx.allow_input && resp.double_clicked() {
                rctx.out
                    .actions
                    .push(MarkdownPreviewAction::JumpToSourceLine(span.start_line));
            }
        }
    }
}

fn render_frontmatter(
    ui: &mut Ui,
    kind_label: &'static str,
    raw: &str,
    source_line: usize,
    rctx: &mut BlockRenderCtx<'_>,
) {
    let pal = rctx.pal;
    let frame_resp = egui::Frame::NONE
        .fill(pal.surface_raised)
        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
        .corner_radius(CornerRadius::same(pal.control_radius))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |fui| {
            fui.set_min_width((fui.available_width() - 4.0).max(40.0));
            fui.add(
                egui::Label::new(
                    egui::RichText::new(kind_label)
                        .font(font_ui_medium(pal.m.font_xs))
                        .color(pal.text_muted),
                )
                .selectable(false)
                .sense(Sense::empty()),
            );
            fui.add_space(4.0);
            for line in raw.lines() {
                fui.add(
                    egui::Label::new(
                        egui::RichText::new(line)
                            .font(FontId::monospace(pal.m.font_sm))
                            .color(pal.text_primary),
                    )
                    .selectable(false)
                    .sense(Sense::empty()),
                );
            }
        });
    let hit = ui.interact(
        frame_resp.response.rect,
        rctx.base_id.with(("fm", source_line)),
        Sense::click(),
    );
    if rctx.allow_input && hit.double_clicked() {
        rctx.out
            .actions
            .push(MarkdownPreviewAction::JumpToSourceLine(source_line));
    }
}

fn alert_accent_color(kind: MarkdownAlertKind, pal: &ThemePalette) -> Color32 {
    match kind {
        MarkdownAlertKind::Note => pal.text_accent,
        MarkdownAlertKind::Tip => pal.ok_green,
        MarkdownAlertKind::Important => {
            if pal.is_light {
                Color32::from_rgb(0x82, 0x50, 0xDF)
            } else {
                Color32::from_rgb(0xA3, 0x71, 0xF7)
            }
        }
        MarkdownAlertKind::Warning => pal.warn_color,
        MarkdownAlertKind::Caution => pal.error_color,
    }
}

fn render_blockquote(
    ui: &mut Ui,
    alert: Option<MarkdownAlertKind>,
    blocks: &[MarkdownBlock],
    source_line: usize,
    depth: usize,
    rctx: &mut BlockRenderCtx<'_>,
) {
    let pal = rctx.pal;
    let (bar_col, bg_col) = match alert {
        Some(kind) => {
            let accent = alert_accent_color(kind, pal);
            let alpha = if pal.is_light { 0.08 } else { 0.12 };
            (accent, accent.gamma_multiply(alpha))
        }
        None => (
            pal.border_light,
            pal.surface_raised
                .gamma_multiply(if pal.is_light { 0.55 } else { 0.45 }),
        ),
    };

    let inner_res = egui::Frame::NONE
        .fill(bg_col)
        .corner_radius(CornerRadius::same(pal.control_radius))
        .inner_margin(egui::Margin {
            left: 14,
            right: 10,
            top: 8,
            bottom: 8,
        })
        .show(ui, |qui| {
            qui.set_min_width((qui.available_width() - 4.0).max(40.0));
            if let Some(kind) = alert {
                qui.horizontal(|hui| {
                    let badge = match kind {
                        MarkdownAlertKind::Note => "ℹ",
                        MarkdownAlertKind::Tip => "✦",
                        MarkdownAlertKind::Important => "!",
                        MarkdownAlertKind::Warning => "⚠",
                        MarkdownAlertKind::Caution => "✖",
                    };
                    hui.label(
                        egui::RichText::new(format!("{badge} {}", kind.label()))
                            .font(font_ui_medium(pal.m.font_md))
                            .color(bar_col),
                    );
                });
                qui.add_space(4.0);
            }
            for (idx, child) in blocks.iter().enumerate() {
                if idx > 0 {
                    qui.add_space(6.0);
                }
                let saved = rctx.base_id;
                rctx.base_id = saved.with(("bq", source_line, depth, idx));
                render_block(qui, child, rctx, depth + 1);
                rctx.base_id = saved;
            }
        });

    let rect = inner_res.response.rect;
    let bar_rect = Rect::from_min_max(rect.min, Pos2::new(rect.min.x + 3.5, rect.max.y));
    ui.painter()
        .rect_filled(bar_rect, CornerRadius::same(2), bar_col);
}

fn render_list(
    ui: &mut Ui,
    start_number: Option<u64>,
    items: &[MarkdownListItem],
    depth: usize,
    rctx: &mut BlockRenderCtx<'_>,
) {
    let pal = rctx.pal;
    let bullet = match depth % 3 {
        0 => "•",
        1 => "◦",
        _ => "▪",
    };
    let indent_px = (18.0 * pal.m.scale).round();
    let allow_tail_cull = depth == 0 && items.len() > VIRTUALIZE_LIST_THRESHOLD;

    for (idx, item) in items.iter().enumerate() {
        if allow_tail_cull && ui.cursor().min.y > rctx.vis_screen_max_y {
            let est_ctx = EstimateLayoutCtx {
                body_font_size: pal.m.font_md,
                code_font_size: rctx.code_font_size,
                scale: pal.m.scale,
                markdown_images: rctx.markdown_images,
            };
            let rem_h = estimate_list_items_height(
                &items[idx..],
                ui.available_width().max(40.0),
                &est_ctx,
                depth,
            );
            ui.allocate_space(Vec2::new(1.0, rem_h));
            break;
        }
        if idx > 0 {
            ui.add_space(4.0);
        }
        ui.horizontal_top(|hui| {
            hui.spacing_mut().item_spacing.x = 6.0;
            if depth > 0 {
                hui.add_space((4.0 * pal.m.scale).round());
            }
            if let Some(task) = item.task {
                let box_sz = (15.0 * pal.m.scale).round().clamp(14.0, 20.0);
                let row_pad = ((pal.m.font_md - box_sz) * 0.5).max(1.0);
                let (slot_r, resp) = hui.allocate_exact_size(
                    Vec2::new(indent_px.max(box_sz + 2.0), box_sz + row_pad * 2.0),
                    Sense::click(),
                );
                let box_r = Rect::from_center_size(slot_r.center(), Vec2::splat(box_sz));
                let rad = CornerRadius::same(3);
                if task.checked {
                    hui.painter().rect_filled(box_r, rad, pal.button_primary_bg);
                    hui.painter().rect_stroke(
                        box_r,
                        rad,
                        Stroke::new(1.0_f32, pal.accent_border),
                        StrokeKind::Inside,
                    );
                    let c = box_r.center();
                    let u = box_sz / 14.0;
                    let stroke = Stroke::new((1.8 * u).max(1.5), Color32::WHITE);
                    hui.painter().line_segment(
                        [
                            Pos2::new(c.x - 3.6 * u, c.y + 0.2 * u),
                            Pos2::new(c.x - 1.0 * u, c.y + 2.8 * u),
                        ],
                        stroke,
                    );
                    hui.painter().line_segment(
                        [
                            Pos2::new(c.x - 1.0 * u, c.y + 2.8 * u),
                            Pos2::new(c.x + 3.8 * u, c.y - 2.8 * u),
                        ],
                        stroke,
                    );
                } else {
                    let fill = if resp.hovered() && !rctx.is_read_only {
                        pal.stripe_hover
                    } else {
                        pal.surface_raised
                    };
                    hui.painter().rect_filled(box_r, rad, fill);
                    hui.painter().rect_stroke(
                        box_r,
                        rad,
                        Stroke::new(1.2_f32, pal.border_control),
                        StrokeKind::Inside,
                    );
                }

                if rctx.is_read_only {
                    resp.on_hover_text("Document is read-only");
                } else {
                    if resp.hovered() && rctx.allow_input {
                        hui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let resp = resp.on_hover_text(if task.checked {
                        "Uncheck task"
                    } else {
                        "Complete task"
                    });
                    if rctx.allow_input && resp.clicked() {
                        rctx.out
                            .actions
                            .push(MarkdownPreviewAction::ToggleTaskCheckbox {
                                marker_byte_offset: task.marker_byte_offset,
                                marker_byte_len: task.marker_byte_len,
                                currently_checked: task.checked,
                            });
                    }
                }
            } else {
                let marker = match start_number {
                    Some(start) => format!("{}.", start.saturating_add(idx as u64)),
                    None => bullet.to_owned(),
                };
                let g = hui.painter().layout_no_wrap(
                    marker,
                    FontId::proportional(pal.m.font_md),
                    pal.text_muted,
                );
                let marker_w = indent_px.max(g.size().x + 4.0);
                let (mr, _) = hui.allocate_exact_size(
                    Vec2::new(marker_w, g.size().y.max(pal.m.font_md)),
                    Sense::hover(),
                );
                hui.painter().galley(
                    Pos2::new(mr.max.x - g.size().x - 2.0, mr.min.y),
                    g,
                    pal.text_muted,
                );
            }

            let content_w = hui.available_width().max(40.0);
            hui.allocate_ui_with_layout(
                Vec2::new(content_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |cui| {
                    cui.set_max_width(content_w);
                    for (bidx, child) in item.blocks.iter().enumerate() {
                        if bidx > 0 {
                            cui.add_space(4.0);
                        }
                        let saved = rctx.base_id;
                        rctx.base_id = saved.with(("li", item.span.start_line, depth, idx, bidx));
                        render_block(cui, child, rctx, depth + 1);
                        rctx.base_id = saved;
                    }
                },
            );
        });
    }
}

fn render_code_block(
    ui: &mut Ui,
    lang_label: Option<&str>,
    code: &str,
    syntax: Option<&SyntaxSnapshot>,
    source_line: usize,
    depth: usize,
    rctx: &mut BlockRenderCtx<'_>,
) {
    let pal = rctx.pal;
    let block_id = rctx.base_id.with(("code", source_line, depth));
    let rad = CornerRadius::same(pal.control_radius);

    let card = egui::Frame::NONE
        .fill(pal.chrome_bg)
        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
        .corner_radius(rad)
        .show(ui, |fui| {
            let full_w = fui.available_width().max(80.0);
            fui.set_min_width(full_w);

            // Header bar: language label + Copy button (tall enough for `compact_button` + padding)
            let copy_btn_h = pal.m.row_h.max(26.0);
            let hdr_h = (copy_btn_h + 6.0).round();
            let (hdr_rect, hdr_resp) =
                fui.allocate_exact_size(Vec2::new(full_w, hdr_h), Sense::click());
            fui.painter().rect_filled(
                hdr_rect,
                CornerRadius {
                    nw: pal.control_radius,
                    ne: pal.control_radius,
                    sw: 0,
                    se: 0,
                },
                pal.surface_raised,
            );
            fui.painter().line_segment(
                [
                    Pos2::new(hdr_rect.min.x, hdr_rect.max.y - 0.5),
                    Pos2::new(hdr_rect.max.x, hdr_rect.max.y - 0.5),
                ],
                Stroke::new(1.0_f32, pal.border_hairline),
            );
            if rctx.allow_input && hdr_resp.double_clicked() {
                rctx.out
                    .actions
                    .push(MarkdownPreviewAction::JumpToSourceLine(source_line));
            }
            attach_code_block_context_menu(&hdr_resp, code, source_line, rctx);

            let hdr_inner = hdr_rect.shrink2(Vec2::new(10.0, 2.0));
            let mut h_ui = fui.new_child(
                egui::UiBuilder::new()
                    .id_salt(block_id.with("hdr"))
                    .max_rect(hdr_inner)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            h_ui.add(
                egui::Label::new(
                    egui::RichText::new(lang_label.unwrap_or("Code"))
                        .font(font_ui_medium(pal.m.font_xs))
                        .color(pal.text_muted),
                )
                .selectable(false)
                .sense(Sense::empty()),
            );
            h_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |rui| {
                if compact_button(rui, "Copy", false, pal)
                    .on_hover_text("Copy code block to clipboard")
                    .clicked()
                    && rctx.allow_input
                {
                    rctx.out
                        .actions
                        .push(MarkdownPreviewAction::CopyRaw(code.to_owned()));
                }
            });

            // Code body inside horizontal scroll area
            let code_font = FontId::monospace(rctx.code_font_size);
            let total_lines = code.split('\n').count().max(1);
            let body_margin = egui::Margin::symmetric(10, 8);
            egui::Frame::NONE
                .inner_margin(body_margin)
                .show(fui, |bui| {
                    ScrollArea::horizontal()
                        .id_salt(block_id.with("hscroll"))
                        .auto_shrink([false, true])
                        .show(bui, |sui| {
                            if total_lines <= VIRTUALIZE_CODE_LINE_THRESHOLD {
                                let job = build_highlighted_code_job_range(
                                    code,
                                    syntax,
                                    rctx.theme,
                                    &code_font,
                                    0..total_lines,
                                );
                                let galley = sui.fonts_mut(|f| f.layout_job(job));
                                let (r, resp) =
                                    sui.allocate_exact_size(galley.size(), Sense::click());
                                sui.painter().galley(r.min, galley, pal.text_primary);
                                if rctx.allow_input && resp.double_clicked() {
                                    rctx.out
                                        .actions
                                        .push(MarkdownPreviewAction::JumpToSourceLine(source_line));
                                }
                                attach_code_block_context_menu(&resp, code, source_line, rctx);
                            } else {
                                sui.spacing_mut().item_spacing.y = 0.0;
                                let line_h = sui.fonts_mut(|f| f.row_height(&code_font)).max(1.0);
                                let block_top_y = sui.cursor().min.y;
                                let vis_start = (((rctx.vis_screen_min_y - block_top_y) / line_h)
                                    .floor()
                                    .max(0.0)
                                    as usize)
                                    .min(total_lines);
                                let vis_end = (((rctx.vis_screen_max_y - block_top_y) / line_h)
                                    .ceil()
                                    .max(0.0)
                                    as usize)
                                    .clamp(vis_start, total_lines);

                                if vis_start > 0 {
                                    sui.allocate_space(Vec2::new(1.0, vis_start as f32 * line_h));
                                }
                                if vis_start < vis_end {
                                    let job = build_highlighted_code_job_range(
                                        code,
                                        syntax,
                                        rctx.theme,
                                        &code_font,
                                        vis_start..vis_end,
                                    );
                                    let galley = sui.fonts_mut(|f| f.layout_job(job));
                                    let (r, resp) =
                                        sui.allocate_exact_size(galley.size(), Sense::click());
                                    sui.painter().galley(r.min, galley, pal.text_primary);
                                    if rctx.allow_input && resp.double_clicked() {
                                        rctx.out.actions.push(
                                            MarkdownPreviewAction::JumpToSourceLine(source_line),
                                        );
                                    }
                                    attach_code_block_context_menu(&resp, code, source_line, rctx);
                                }
                                if vis_end < total_lines {
                                    sui.allocate_space(Vec2::new(
                                        1.0,
                                        (total_lines - vis_end) as f32 * line_h,
                                    ));
                                }
                            }
                        });
                });
        });

    let _ = card;
}

fn append_markdown_file_context_items(mui: &mut Ui, rctx: &mut BlockRenderCtx<'_>) {
    if !rctx.has_file_path {
        return;
    }
    let pal = rctx.pal;
    menu_separator(mui, pal);
    if menu_row(mui, None, "Copy Path", "", pal) {
        rctx.out
            .actions
            .push(MarkdownPreviewAction::CopyPath(CopyPathKind::Absolute));
        mui.close();
    }
    if menu_row(mui, None, "Copy Relative Path", "", pal) {
        rctx.out
            .actions
            .push(MarkdownPreviewAction::CopyPath(CopyPathKind::Relative));
        mui.close();
    }
    if rctx.in_project && menu_row(mui, None, "Reveal in Project Panel", "", pal) {
        rctx.out
            .actions
            .push(MarkdownPreviewAction::RevealInProject);
        mui.close();
    }
    if menu_row(mui, None, reveal_in_os_label(), "", pal) {
        rctx.out.actions.push(MarkdownPreviewAction::RevealInOs);
        mui.close();
    }
}

fn attach_code_block_context_menu(
    resp: &egui::Response,
    code: &str,
    source_line: usize,
    rctx: &mut BlockRenderCtx<'_>,
) {
    let modal_open = crate::theme::app_modal_open_this_pass(&resp.ctx);
    let pal = rctx.pal;
    resp.context_menu(|mui| {
        if modal_open || !rctx.allow_input {
            mui.close();
            return;
        }
        if menu_row(mui, None, "Copy Code Block", "", pal) {
            rctx.out
                .actions
                .push(MarkdownPreviewAction::CopyRaw(code.to_owned()));
            mui.close();
        }
        menu_separator(mui, pal);
        if menu_row(mui, None, "Jump to Source Line", "", pal) {
            rctx.out
                .actions
                .push(MarkdownPreviewAction::JumpToSourceLine(source_line));
            mui.close();
        }
        append_markdown_file_context_items(mui, rctx);
    });
}

/// Builds a `LayoutJob` for lines in `line_range` of a fenced code block using `SyntaxSnapshot`
/// char-column spans.
fn build_highlighted_code_job_range(
    code: &str,
    syntax: Option<&SyntaxSnapshot>,
    theme: ResolvedTheme,
    font: &FontId,
    line_range: Range<usize>,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let default_rgb = TokenKind::Normal.rgb(theme);
    let default_col = Color32::from_rgb(default_rgb[0], default_rgb[1], default_rgb[2]);

    if code.is_empty() || line_range.is_empty() {
        job.append(
            " ",
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: default_col,
                ..TextFormat::default()
            },
        );
        return job;
    }

    for (emitted, (line_idx, raw_line)) in code
        .split('\n')
        .enumerate()
        .skip(line_range.start)
        .take(line_range.len())
        .enumerate()
    {
        if emitted > 0 {
            job.append(
                "\n",
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: default_col,
                    ..TextFormat::default()
                },
            );
        }
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let spans: &[HighlightSpan] = syntax
            .and_then(|s| s.lines.get(line_idx))
            .map_or(&[], |v| v.as_slice());
        append_highlighted_code_line(&mut job, line, spans, theme, font, default_col);
    }

    job
}

fn append_highlighted_code_line(
    job: &mut LayoutJob,
    line: &str,
    spans: &[HighlightSpan],
    theme: ResolvedTheme,
    font: &FontId,
    default_col: Color32,
) {
    if line.is_empty() {
        return;
    }
    if spans.is_empty() {
        job.append(
            line,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: default_col,
                ..TextFormat::default()
            },
        );
        return;
    }

    // HighlightSpan columns are UTF-8 char indices (not byte offsets).
    let mut char_bytes: Vec<usize> = line.char_indices().map(|(b, _)| b).collect();
    char_bytes.push(line.len());
    let total_chars = char_bytes.len().saturating_sub(1);

    let mut col = 0usize;
    let mut span_idx = 0usize;
    while col < total_chars {
        while span_idx < spans.len()
            && (spans[span_idx].end_col <= col
                || spans[span_idx].end_col <= spans[span_idx].start_col)
        {
            span_idx += 1;
        }
        let (raw_end, col32) = if span_idx < spans.len() && spans[span_idx].start_col <= col {
            let sp = spans[span_idx];
            let rgb = sp.kind.rgb(theme);
            (
                sp.end_col.min(total_chars),
                Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
            )
        } else {
            let next_start = spans
                .get(span_idx)
                .map_or(total_chars, |s| s.start_col.min(total_chars));
            (next_start, default_col)
        };
        let end_col = raw_end.min(total_chars).max(col + 1);
        let b0 = char_bytes[col];
        let b1 = char_bytes[end_col];
        if let Some(seg) = line.get(b0..b1) {
            job.append(
                seg,
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: col32,
                    ..TextFormat::default()
                },
            );
        }
        col = end_col;
    }
}

struct TableRenderSpec<'a> {
    alignments: &'a [TableAlign],
    headers: &'a [Vec<MarkdownInline>],
    header_span: SourceLineSpan,
    rows: &'a [MarkdownTableRow],
    table_start_line: usize,
    depth: usize,
}

fn render_table(ui: &mut Ui, spec: TableRenderSpec<'_>, rctx: &mut BlockRenderCtx<'_>) {
    let pal = rctx.pal;
    let col_count = spec
        .alignments
        .len()
        .max(spec.headers.len())
        .max(spec.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0));
    if col_count == 0 {
        return;
    }

    let table_id = rctx
        .base_id
        .with(("tbl", spec.table_start_line, spec.depth));
    let avail_w = ui.available_width().max(120.0);
    let min_col_w = (96.0 * pal.m.scale).round();
    let natural_col_w = ((avail_w - 2.0) / col_count as f32).max(min_col_w);
    let allow_tail_cull = spec.depth == 0 && spec.rows.len() > VIRTUALIZE_TABLE_THRESHOLD;

    ScrollArea::horizontal()
        .id_salt(table_id.with("hscroll"))
        .auto_shrink([false, true])
        .show(ui, |sui| {
            egui::Frame::NONE
                .stroke(Stroke::new(1.0_f32, pal.border_control))
                .corner_radius(CornerRadius::same(pal.control_radius))
                .show(sui, |fui| {
                    let mut remaining_rows = 0usize;
                    egui::Grid::new(table_id.with("grid"))
                        .num_columns(col_count)
                        .spacing(Vec2::new(0.0, 0.0))
                        .striped(false)
                        .show(fui, |gui| {
                            // Header row
                            if !spec.headers.is_empty() {
                                for c in 0..col_count {
                                    let cell = spec.headers.get(c).map_or(&[][..], Vec::as_slice);
                                    let align =
                                        spec.alignments.get(c).copied().unwrap_or(TableAlign::None);
                                    render_table_cell(
                                        gui,
                                        TableCellSpec {
                                            inlines: cell,
                                            align,
                                            is_header: true,
                                            bg: pal.surface_raised,
                                            col_w: natural_col_w,
                                            source_line: spec.header_span.start_line,
                                            cell_id: table_id.with(("th", c)),
                                        },
                                        rctx,
                                    );
                                }
                                gui.end_row();
                            }

                            // Body rows (exact `row.span.start_line` from parser, tail-culled past viewport)
                            for (r_idx, row) in spec.rows.iter().enumerate() {
                                if allow_tail_cull && gui.cursor().min.y > rctx.vis_screen_max_y {
                                    remaining_rows = spec.rows.len() - r_idx;
                                    break;
                                }
                                let row_bg = if r_idx % 2 == 1 {
                                    pal.surface_raised.gamma_multiply(if pal.is_light {
                                        0.45
                                    } else {
                                        0.35
                                    })
                                } else {
                                    pal.editor_bg
                                };
                                for c in 0..col_count {
                                    let cell = row.cells.get(c).map_or(&[][..], Vec::as_slice);
                                    let align =
                                        spec.alignments.get(c).copied().unwrap_or(TableAlign::None);
                                    render_table_cell(
                                        gui,
                                        TableCellSpec {
                                            inlines: cell,
                                            align,
                                            is_header: false,
                                            bg: row_bg,
                                            col_w: natural_col_w,
                                            source_line: row.span.start_line,
                                            cell_id: table_id.with(("td", r_idx, c)),
                                        },
                                        rctx,
                                    );
                                }
                                gui.end_row();
                            }
                        });
                    if remaining_rows > 0 {
                        let est_row_h = (pal.m.font_sm * 1.35 + 10.0).max(24.0);
                        fui.allocate_space(Vec2::new(
                            (natural_col_w * col_count as f32).max(1.0),
                            remaining_rows as f32 * est_row_h,
                        ));
                    }
                });
        });
}

struct TableCellSpec<'a> {
    inlines: &'a [MarkdownInline],
    align: TableAlign,
    is_header: bool,
    bg: Color32,
    col_w: f32,
    source_line: usize,
    cell_id: Id,
}

fn render_table_cell(ui: &mut Ui, spec: TableCellSpec<'_>, rctx: &mut BlockRenderCtx<'_>) {
    let pal = rctx.pal;
    let egui_align = match spec.align {
        TableAlign::Center => egui::Align::Center,
        TableAlign::Right => egui::Align::Max,
        TableAlign::None | TableAlign::Left => egui::Align::Min,
    };
    egui::Frame::NONE
        .fill(spec.bg)
        .stroke(Stroke::new(0.5_f32, pal.border_hairline))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |cui| {
            let inner_w = (spec.col_w - 16.0).max(40.0);
            cui.set_min_width(inner_w);
            cui.set_max_width(inner_w);
            cui.with_layout(egui::Layout::top_down(egui_align), |aui| {
                if spec.inlines.is_empty() {
                    let (_, resp) = aui.allocate_exact_size(
                        Vec2::new(inner_w, (pal.m.font_sm * 1.35).max(16.0)),
                        Sense::click(),
                    );
                    if rctx.allow_input && resp.double_clicked() {
                        rctx.out
                            .actions
                            .push(MarkdownPreviewAction::JumpToSourceLine(spec.source_line));
                    }
                } else {
                    render_inlines_flow(
                        aui,
                        spec.inlines,
                        InlineRenderStyle {
                            font_size: pal.m.font_sm,
                            default_bold: spec.is_header,
                            text_color: if spec.is_header {
                                pal.text_bright
                            } else {
                                pal.text_primary
                            },
                            source_line: spec.source_line,
                            id: spec.cell_id,
                        },
                        rctx,
                    );
                }
            });
        });
}

struct InlineRenderStyle {
    font_size: f32,
    default_bold: bool,
    text_color: Color32,
    source_line: usize,
    id: Id,
}

/// Renders a mixed inline sequence (formatted text runs + links + inline/block images).
fn render_inlines_flow(
    ui: &mut Ui,
    inlines: &[MarkdownInline],
    style: InlineRenderStyle,
    rctx: &mut BlockRenderCtx<'_>,
) {
    if inlines.is_empty() {
        return;
    }

    // Split into contiguous text-run batches interleaved with image widgets so images render cleanly
    // at natural/fit dimensions while text paragraphs wrap seamlessly in a single Galley.
    let mut run_start = 0usize;
    let mut part_idx = 0usize;
    for (i, item) in inlines.iter().enumerate() {
        if let MarkdownInline::Image {
            alt,
            raw_dest,
            source,
            link_dest,
        } = item
        {
            if run_start < i {
                render_text_galley(
                    ui,
                    &inlines[run_start..i],
                    &style,
                    style.id.with(("txt", part_idx)),
                    rctx,
                );
                part_idx += 1;
            }
            render_markdown_image(
                ui,
                MarkdownImageSpec {
                    alt,
                    raw_dest,
                    source,
                    link_dest: link_dest.as_deref(),
                    source_line: style.source_line,
                    id: style.id.with(("img", part_idx)),
                },
                rctx,
            );
            part_idx += 1;
            run_start = i + 1;
        }
    }
    if run_start < inlines.len() {
        render_text_galley(
            ui,
            &inlines[run_start..],
            &style,
            style.id.with(("txt", part_idx)),
            rctx,
        );
    }
}

/// Resolves the exact character index under `rel` (galley-local coordinates) using painted
/// glyph geometry so adjacent links and trailing wrapped whitespace hit-test accurately.
fn hit_char_index_in_galley(galley: &egui::Galley, rel: Vec2) -> Option<usize> {
    let row_count = galley.rows.len();
    let mut row_char_start = 0usize;
    for (row_idx, row) in galley.rows.iter().enumerate() {
        let is_last_row = row_idx + 1 == row_count;
        let in_row_y = rel.y >= row.rect().top()
            && (rel.y < row.rect().bottom() || (is_last_row && rel.y <= row.rect().bottom()));
        if in_row_y {
            let glyph_count = row.glyphs.len();
            for (col, glyph) in row.glyphs.iter().enumerate() {
                let x0 = row.pos.x + glyph.pos.x;
                let x1 = row.pos.x
                    + row
                        .glyphs
                        .get(col + 1)
                        .map_or_else(|| glyph.max_x(), |next| next.pos.x.max(glyph.pos.x));
                if x1 <= x0 {
                    continue;
                }
                let hit_x = if col + 1 == glyph_count {
                    rel.x >= x0 && rel.x <= x1
                } else {
                    rel.x >= x0 && rel.x < x1
                };
                if hit_x {
                    return Some(row_char_start + col);
                }
            }
            return None;
        }
        row_char_start += row.char_count_including_newline().0;
    }
    None
}

/// Returns the link destination whose strictly half-open character range contains the glyph
/// under `pos`, or `None` for non-link text or whitespace past row ends.
pub(super) fn hit_link_in_galley(
    galley: &egui::Galley,
    rect: Rect,
    pos: Pos2,
    link_char_ranges: &[(Range<usize>, Arc<str>)],
) -> Option<Arc<str>> {
    if link_char_ranges.is_empty() || !rect.contains(pos) {
        return None;
    }
    let char_idx = hit_char_index_in_galley(galley, pos - rect.min)?;
    link_char_ranges
        .iter()
        .find(|(range, _)| range.contains(&char_idx))
        .map(|(_, dest)| Arc::clone(dest))
}

fn render_text_galley(
    ui: &mut Ui,
    inlines: &[MarkdownInline],
    style: &InlineRenderStyle,
    id: Id,
    rctx: &mut BlockRenderCtx<'_>,
) {
    let pal = rctx.pal;
    let avail_w = ui.available_width().max(40.0);
    let mut job = LayoutJob::default();
    job.wrap.max_width = avail_w;

    let mut link_char_ranges: Vec<(Range<usize>, Arc<str>)> = Vec::new();
    let mut char_cursor = 0usize;

    for item in inlines {
        match item {
            MarkdownInline::Text {
                text,
                style: ist,
                link_dest,
            } => {
                if text.is_empty() {
                    continue;
                }
                let is_link = link_dest.is_some();
                let color = if is_link {
                    pal.text_accent
                } else {
                    style.text_color
                };
                let font_id = if ist.code {
                    FontId::new((style.font_size * 0.92).max(11.0), FontFamily::Monospace)
                } else if style.default_bold || ist.strong {
                    font_ui_medium(style.font_size)
                } else {
                    FontId::proportional(style.font_size)
                };
                let fmt = TextFormat {
                    font_id,
                    color,
                    background: if ist.code {
                        pal.surface_raised
                    } else {
                        Color32::TRANSPARENT
                    },
                    italics: ist.emphasis,
                    underline: if is_link {
                        Stroke::new(1.0_f32, pal.text_accent)
                    } else {
                        Stroke::NONE
                    },
                    strikethrough: if ist.strikethrough {
                        Stroke::new(1.0_f32, color)
                    } else {
                        Stroke::NONE
                    },
                    ..TextFormat::default()
                };
                let seg_chars = text.chars().count();
                if let Some(dest) = link_dest {
                    link_char_ranges.push((char_cursor..char_cursor + seg_chars, Arc::clone(dest)));
                }
                job.append(text, 0.0, fmt);
                char_cursor += seg_chars;
            }
            MarkdownInline::SoftBreak => {
                job.append(
                    " ",
                    0.0,
                    TextFormat {
                        font_id: FontId::proportional(style.font_size),
                        color: style.text_color,
                        ..TextFormat::default()
                    },
                );
                char_cursor += 1;
            }
            MarkdownInline::HardBreak => {
                job.append(
                    "\n",
                    0.0,
                    TextFormat {
                        font_id: FontId::proportional(style.font_size),
                        color: style.text_color,
                        ..TextFormat::default()
                    },
                );
                char_cursor += 1;
            }
            MarkdownInline::Image { .. } => {}
        }
    }

    if job.text.is_empty() {
        return;
    }

    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let (rect, resp) = ui.allocate_exact_size(galley.size(), Sense::click());
    ui.painter()
        .galley(rect.min, Arc::clone(&galley), style.text_color);

    let hit_link_at = |pos: Pos2| -> Option<Arc<str>> {
        hit_link_in_galley(&galley, rect, pos, &link_char_ranges)
    };

    let hovered_link = resp.hover_pos().and_then(hit_link_at);
    let ctx_link_key = id.with("ctx_link");

    if rctx.allow_input {
        if let Some(ref dest) = hovered_link {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            let _ = resp.clone().on_hover_text(dest.as_ref());
        }

        if resp.secondary_clicked() {
            let clicked_link = match resp.interact_pointer_pos() {
                Some(pos) => hit_link_at(pos),
                None => hovered_link.clone(),
            };
            ui.data_mut(|d| {
                if let Some(dest) = clicked_link {
                    d.insert_temp(ctx_link_key, dest.to_string());
                } else {
                    d.remove::<String>(ctx_link_key);
                }
            });
        }

        // Check `double_clicked()` BEFORE `clicked()` because egui sets both flags on double-click.
        if resp.double_clicked() {
            let on_link = match resp.interact_pointer_pos() {
                Some(pos) => hit_link_at(pos).is_some(),
                None => hovered_link.is_some(),
            };
            if !on_link {
                rctx.out
                    .actions
                    .push(MarkdownPreviewAction::JumpToSourceLine(style.source_line));
            }
        } else if resp.clicked() {
            let clicked_dest = match resp.interact_pointer_pos() {
                Some(pos) => hit_link_at(pos),
                None => hovered_link,
            };
            if let Some(dest) = clicked_dest {
                rctx.out
                    .actions
                    .push(MarkdownPreviewAction::ActivateLink(dest.to_string()));
            }
        }
    }

    let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());
    resp.context_menu(|mui| {
        if modal_open || !rctx.allow_input {
            mui.close();
            return;
        }
        let saved_link = mui.data(|d| d.get_temp::<String>(ctx_link_key));
        if let Some(dest) = saved_link {
            if menu_row(mui, None, "Open Link", "", pal) {
                rctx.out
                    .actions
                    .push(MarkdownPreviewAction::ActivateLink(dest.clone()));
                mui.close();
            }
            if menu_row(mui, None, "Copy Link", "", pal) {
                rctx.out.actions.push(MarkdownPreviewAction::CopyRaw(dest));
                mui.close();
            }
            menu_separator(mui, pal);
        }
        if menu_row(mui, None, "Jump to Source Line", "", pal) {
            rctx.out
                .actions
                .push(MarkdownPreviewAction::JumpToSourceLine(style.source_line));
            mui.close();
        }
        append_markdown_file_context_items(mui, rctx);
    });
}

struct MarkdownImageSpec<'a> {
    alt: &'a str,
    raw_dest: &'a str,
    source: &'a MarkdownImageSource,
    link_dest: Option<&'a str>,
    source_line: usize,
    id: Id,
}

struct ImageInteractionSpec<'a> {
    link_dest: Option<&'a str>,
    link_menu_label: &'a str,
    image_dest: Option<&'a str>,
    hover_detail: Option<&'a str>,
    source_line: usize,
}

/// Shared click, double-click, hover tooltip, and context-menu interaction handler for decoded
/// local images and image placeholder cards (keeps linked image affordances consistent across
/// `Ready`, `Loading`, `Error`, `SkippedCap`, `RemoteUrl`, and `Unsupported` states).
fn handle_image_interaction(
    ui: &mut Ui,
    resp: egui::Response,
    spec: ImageInteractionSpec<'_>,
    rctx: &mut BlockRenderCtx<'_>,
) {
    let pal = rctx.pal;
    let tooltip: Option<String> = match (spec.link_dest, spec.hover_detail) {
        (Some(dest), Some(detail)) if !detail.is_empty() && detail != dest => {
            Some(format!("{dest}\n{detail}"))
        }
        (Some(dest), _) => Some(dest.to_owned()),
        (None, Some(detail)) if !detail.is_empty() => Some(detail.to_owned()),
        (None, _) => None,
    };

    let resp = if rctx.allow_input {
        if spec.link_dest.is_some() && resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if let Some(tip) = tooltip {
            resp.on_hover_text(tip)
        } else {
            resp
        }
    } else {
        resp
    };

    if rctx.allow_input {
        // Check `double_clicked()` BEFORE `clicked()` because egui sets both flags on double-click.
        if resp.double_clicked() {
            if spec.link_dest.is_none() {
                rctx.out
                    .actions
                    .push(MarkdownPreviewAction::JumpToSourceLine(spec.source_line));
            }
        } else if resp.clicked() {
            if let Some(dest) = spec.link_dest {
                rctx.out
                    .actions
                    .push(MarkdownPreviewAction::ActivateLink(dest.to_owned()));
            }
        }
    }

    let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());
    resp.context_menu(|mui| {
        if modal_open || !rctx.allow_input {
            mui.close();
            return;
        }
        let mut had_top_items = false;
        if let Some(dest) = spec.link_dest {
            had_top_items = true;
            if menu_row(mui, None, spec.link_menu_label, "", pal) {
                rctx.out
                    .actions
                    .push(MarkdownPreviewAction::ActivateLink(dest.to_owned()));
                mui.close();
            }
            if menu_row(mui, None, "Copy Link", "", pal) {
                rctx.out
                    .actions
                    .push(MarkdownPreviewAction::CopyRaw(dest.to_owned()));
                mui.close();
            }
        }
        if let Some(img_dest) = spec.image_dest {
            had_top_items = true;
            if menu_row(mui, None, "Copy Image Path", "", pal) {
                rctx.out
                    .actions
                    .push(MarkdownPreviewAction::CopyRaw(img_dest.to_owned()));
                mui.close();
            }
        }
        if had_top_items {
            menu_separator(mui, pal);
        }
        if menu_row(mui, None, "Jump to Source Line", "", pal) {
            rctx.out
                .actions
                .push(MarkdownPreviewAction::JumpToSourceLine(spec.source_line));
            mui.close();
        }
        append_markdown_file_context_items(mui, rctx);
    });
}

fn render_markdown_image(ui: &mut Ui, spec: MarkdownImageSpec<'_>, rctx: &mut BlockRenderCtx<'_>) {
    let MarkdownImageSpec {
        alt,
        raw_dest,
        source,
        link_dest,
        source_line,
        id,
    } = spec;
    let pal = rctx.pal;
    match source {
        MarkdownImageSource::LocalPath { path, .. } => match rctx.markdown_images.get(path) {
            Some(ImageLoadState::Ready(asset)) => {
                let nat_w = (asset.natural_width.max(1)) as f32;
                let nat_h = (asset.natural_height.max(1)) as f32;
                let max_w = ui.available_width().max(48.0);
                let scale = (max_w / nat_w).min(1.0);
                let disp_w = (nat_w * scale).round().max(16.0);
                let disp_h = (nat_h * scale).round().max(16.0);
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(disp_w, disp_h), Sense::click());
                let vis = rect.intersect(ui.clip_rect());
                if vis.is_positive() {
                    paint_checkerboard_backdrop(ui, vis, rect.min, pal);
                    if !rctx.inline_textures.contains_key(path)
                        && rctx.inline_textures.len() >= MAX_INLINE_IMAGE_TEXTURES
                    {
                        enforce_inline_texture_cap(
                            rctx.inline_textures,
                            rctx.visible_image_paths,
                            MAX_INLINE_IMAGE_TEXTURES.saturating_sub(1),
                        );
                    }
                    rctx.visible_image_paths.insert(path.clone());
                    let tex_cache = rctx.inline_textures.entry(path.clone()).or_default();
                    if let Some(tex) = tex_cache.ensure_for_frame(ui.ctx(), asset, 0, false) {
                        ui.painter().image(
                            tex.id(),
                            rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(2),
                        Stroke::new(1.0_f32, pal.border_hairline),
                        StrokeKind::Outside,
                    );
                }
                let img_info = if alt.is_empty() {
                    format!(
                        "{raw_dest} ({}×{})",
                        asset.natural_width, asset.natural_height
                    )
                } else {
                    format!(
                        "{alt} — {raw_dest} ({}×{})",
                        asset.natural_width, asset.natural_height
                    )
                };
                handle_image_interaction(
                    ui,
                    resp,
                    ImageInteractionSpec {
                        link_dest,
                        link_menu_label: "Open Link",
                        image_dest: Some(raw_dest),
                        hover_detail: Some(&img_info),
                        source_line,
                    },
                    rctx,
                );
            }
            Some(ImageLoadState::Loading) | None => {
                let label = if alt.is_empty() {
                    format!("Loading image: {raw_dest}")
                } else {
                    format!("Loading image: {alt} ({raw_dest})")
                };
                render_image_placeholder_card(
                    ui,
                    ImagePlaceholderSpec {
                        label: &label,
                        is_error: false,
                        clickable_url: link_dest,
                        link_menu_label: "Open Link",
                        image_dest: Some(raw_dest),
                        source_line,
                        id,
                    },
                    rctx,
                );
            }
            Some(ImageLoadState::Error(err)) => {
                rctx.inline_textures.remove(path);
                let label = if alt.is_empty() {
                    format!("Image unavailable: {raw_dest} — {err}")
                } else {
                    format!("Image unavailable: {alt} ({raw_dest}) — {err}")
                };
                render_image_placeholder_card(
                    ui,
                    ImagePlaceholderSpec {
                        label: &label,
                        is_error: true,
                        clickable_url: link_dest,
                        link_menu_label: "Open Link",
                        image_dest: Some(raw_dest),
                        source_line,
                        id,
                    },
                    rctx,
                );
            }
        },
        MarkdownImageSource::SkippedCap(dest) => {
            let display_dest = if dest.is_empty() {
                raw_dest
            } else {
                dest.as_str()
            };
            let label = if alt.is_empty() {
                format!(
                    "Image skipped ({MAX_MARKDOWN_IMAGES}-image preview limit reached): {display_dest}"
                )
            } else {
                format!(
                    "Image skipped ({MAX_MARKDOWN_IMAGES}-image preview limit reached): {alt} ({display_dest})"
                )
            };
            render_image_placeholder_card(
                ui,
                ImagePlaceholderSpec {
                    label: &label,
                    is_error: false,
                    clickable_url: link_dest,
                    link_menu_label: "Open Link",
                    image_dest: Some(display_dest),
                    source_line,
                    id,
                },
                rctx,
            );
        }
        MarkdownImageSource::RemoteUrl(url) => {
            let target_url = link_dest.unwrap_or(url.as_str());
            let label = if alt.is_empty() {
                format!("Remote image: {url}")
            } else {
                format!("Remote image: {alt}")
            };
            render_image_placeholder_card(
                ui,
                ImagePlaceholderSpec {
                    label: &label,
                    is_error: false,
                    clickable_url: Some(target_url),
                    link_menu_label: if link_dest.is_some() {
                        "Open Link"
                    } else {
                        "Open Image URL"
                    },
                    image_dest: Some(url.as_str()),
                    source_line,
                    id,
                },
                rctx,
            );
        }
        MarkdownImageSource::Unsupported(dest) => {
            let label = if alt.is_empty() {
                format!("Image: {dest}")
            } else {
                format!("Image: {alt} ({dest})")
            };
            render_image_placeholder_card(
                ui,
                ImagePlaceholderSpec {
                    label: &label,
                    is_error: false,
                    clickable_url: link_dest,
                    link_menu_label: "Open Link",
                    image_dest: Some(dest.as_str()),
                    source_line,
                    id,
                },
                rctx,
            );
        }
    }
}

struct ImagePlaceholderSpec<'a> {
    label: &'a str,
    is_error: bool,
    clickable_url: Option<&'a str>,
    link_menu_label: &'a str,
    image_dest: Option<&'a str>,
    source_line: usize,
    id: Id,
}

fn render_image_placeholder_card(
    ui: &mut Ui,
    spec: ImagePlaceholderSpec<'_>,
    rctx: &mut BlockRenderCtx<'_>,
) {
    let pal = rctx.pal;
    let border_col = if spec.is_error {
        pal.warn_color.gamma_multiply(0.55)
    } else if spec.clickable_url.is_some() {
        pal.accent_border
    } else {
        pal.border_control
    };
    let text_col = if spec.is_error {
        pal.warn_color
    } else if spec.clickable_url.is_some() {
        pal.text_accent
    } else {
        pal.text_muted
    };

    let frame = egui::Frame::NONE
        .fill(pal.surface_raised)
        .stroke(Stroke::new(1.0_f32, border_col))
        .corner_radius(CornerRadius::same(pal.control_radius))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |fui| {
            fui.horizontal_wrapped(|hui| {
                if spec.is_error {
                    let (ir, _) = hui.allocate_exact_size(Vec2::splat(14.0), Sense::empty());
                    paint_icon(
                        hui.painter(),
                        ir.center(),
                        13.0,
                        UiIcon::WarningTriangle,
                        pal.warn_color,
                    );
                }
                hui.add(
                    egui::Label::new(
                        egui::RichText::new(spec.label)
                            .font(FontId::proportional(pal.m.font_sm))
                            .color(text_col),
                    )
                    .selectable(false)
                    .sense(Sense::empty()),
                );
            });
        });

    let resp = ui.interact(
        frame.response.rect,
        spec.id.with("img_card"),
        Sense::click(),
    );
    handle_image_interaction(
        ui,
        resp,
        ImageInteractionSpec {
            link_dest: spec.clickable_url,
            link_menu_label: spec.link_menu_label,
            image_dest: spec.image_dest,
            hover_detail: None,
            source_line: spec.source_line,
        },
        rctx,
    );
}
