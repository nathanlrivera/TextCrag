//! Recursive split-tree canvas rendering (horizontal/vertical draggable dividers, tab groups,
//! document viewports, empty-editor watermark) and deferred UI action application for [`TextCragApp`].

use super::state::{
    is_buffer_markdown_preview_eligible, DiffMergeRegistry, ImageCacheState, SyntaxCacheState,
    VcsState,
};
use super::{FocusTarget, TextCragApp};
use crate::theme::ThemePalette;
use crate::widgets::editor_viewport::{
    editor_line_height, show_editor_viewport, EditorViewState, EditorViewportContext,
    EditorViewportOutcome,
};
use crate::widgets::image_viewer::{
    show_image_viewer, show_svg_code_header, ImageLoadState, ImageViewerCtx, SvgViewMode,
};
use crate::widgets::markdown_preview::{
    classify_markdown_link, compute_task_checkbox_toggle_in_rope, editor_line_to_preview_y,
    inspect_external_url, parse_markdown_rope, preview_y_to_editor_line, show_markdown_header,
    show_markdown_preview, MarkdownDocument, MarkdownLinkTarget, MarkdownPreviewAction,
    MarkdownPreviewCtx, MarkdownViewMode,
};
use crate::widgets::stripe::ToolWindowId;
use crate::widgets::tabs_and_splits::{
    show_tab_bar, DiffTabId, MergeTabId, SplitNode, TabBarAction, TabBarContext, TabGroup, TabKind,
};

use crag_core::{
    ActionId, AppConfig, BufferId, Caret, CaretSet, ClipboardPayload, KeymapRegistry, NavHistory,
    TextBuffer, TextEdit, UndoGroupKind, WorkspaceVfs,
};
use crag_syntax::SyntaxSnapshot;
use egui::{Color32, Pos2, Rect, Stroke, Ui};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Deferred UI action emitted while rendering the split tree.
pub(super) enum SplitUiAction {
    TabBar(u64, TabBarAction),
    RollbackHunk(BufferId, crag_vcs::HunkSelection),
    StageBufferHunk(BufferId, crag_vcs::HunkSelection),
    UnstageBufferHunk(BufferId, crag_vcs::HunkSelection),
    StageBufferFile(BufferId),
    CopyRaw(String),
    CopyTextWithStatus(String, String),
    CopyBufferPath(BufferId, crate::platform_shell::CopyPathKind),
    RevealBufferInProject(BufferId),
    RevealBufferInOs(BufferId),
    JumpCommitOid(String),
    SelectAllFindMatches(u64),
    UpdateSplitRatio(Vec<bool>, f32),
    DispatchActions(Vec<ActionId>),
    FocusGroup(u64),
    ApplyDiffChanges(DiffTabId, PathBuf, String),
    StageDiffHunk(DiffTabId, PathBuf, crag_vcs::HunkSelection),
    UnstageDiffHunk(DiffTabId, PathBuf, crag_vcs::HunkSelection),
    RollbackDiffHunk(DiffTabId, PathBuf, crag_vcs::HunkSelection),
    ResolveMergeTab(MergeTabId, String, Option<PathBuf>, String),
    ApproveResolveMergeTab(MergeTabId, String, Option<PathBuf>, String),
    ReviewMergeDestination(MergeTabId),
    CloseMergeTab(u64, MergeTabId),
    OpenFileAt(PathBuf, usize, usize),
    StepDiffSeries(DiffTabId, isize),
    ExportFilteredLogToTab(BufferId, Arc<Vec<usize>>),
    ToggleFollowTail(BufferId),
    CopyImage(Arc<egui::ColorImage>),
    ToggleMarkdownTask {
        gid: u64,
        bid: BufferId,
        doc_version: u64,
        marker_byte_offset: usize,
        marker_byte_len: usize,
        currently_checked: bool,
    },
    JumpEditorToLine {
        gid: u64,
        bid: BufferId,
        line: usize,
    },
    ActivateMarkdownLink {
        gid: u64,
        bid: BufferId,
        raw_dest: String,
    },
}

/// Per-frame mutable context threaded through recursive split-tree rendering.
pub(super) struct SplitRenderCtx<'a> {
    pub(super) branch_path: Vec<bool>,
    pub(super) pal: &'a ThemePalette,
    pub(super) actions: Vec<SplitUiAction>,
}

/// Disjoint borrows of [`TextCragApp`] fields required while mutably traversing `workspace.splits`.
pub(super) struct SplitCanvasDeps<'a> {
    pub(super) cfg: &'a AppConfig,
    pub(super) keymap: &'a KeymapRegistry,
    pub(super) vfs: &'a mut WorkspaceVfs,
    pub(super) image_cache: &'a mut ImageCacheState,
    pub(super) active_group_id: u64,
    pub(super) nav_history: &'a mut NavHistory,
    pub(super) syntax: &'a SyntaxCacheState,
    pub(super) vcs: &'a VcsState,
    pub(super) diff_merge: &'a mut DiffMergeRegistry,
    pub(super) project_root: Option<&'a Path>,
    pub(super) has_splits: bool,
    pub(super) can_reopen_closed_tab: bool,
    pub(super) focus: FocusTarget,
    pub(super) any_modal_open: bool,
    pub(super) window_focused: bool,
    pub(super) in_memory_mode: bool,
}

/// Collects `(buffer_id, svg_mode, show_hex_fallback, last_effective_zoom)` for active buffer tabs
/// across all leaf groups so background image/SVG decode requests run before mutably borrowing `splits`.
pub(super) fn collect_active_image_tabs(
    node: &SplitNode,
    out: &mut Vec<(BufferId, SvgViewMode, bool, f32)>,
) {
    match node {
        SplitNode::Branch { left, right, .. } => {
            collect_active_image_tabs(left, out);
            collect_active_image_tabs(right, out);
        }
        SplitNode::Leaf(group) => {
            if let Some(tab) = group.active_tab() {
                if let TabKind::Buffer(bid) = tab.kind {
                    out.push((
                        bid,
                        tab.view.image_view.svg_mode,
                        tab.view.image_view.show_hex_fallback,
                        tab.view.image_view.last_effective_zoom,
                    ));
                }
            }
        }
    }
}

/// Collects `(buffer_id, markdown_mode)` for every active buffer tab across leaf groups so
/// Markdown documents and inline local image decodes are prepared before mutably borrowing `splits`.
pub(super) fn collect_active_markdown_tabs(
    node: &SplitNode,
    out: &mut Vec<(BufferId, MarkdownViewMode)>,
) {
    match node {
        SplitNode::Branch { left, right, .. } => {
            collect_active_markdown_tabs(left, out);
            collect_active_markdown_tabs(right, out);
        }
        SplitNode::Leaf(group) => {
            if let Some(tab) = group.active_tab() {
                if let TabKind::Buffer(bid) = tab.kind {
                    out.push((bid, tab.view.markdown_view.mode));
                }
            }
        }
    }
}

/// Collects active [`DiffTabId`]s across all leaf groups so visual image diff decodes run before
/// mutably borrowing `splits`.
pub(super) fn collect_active_diff_tabs(node: &SplitNode, out: &mut Vec<DiffTabId>) {
    match node {
        SplitNode::Branch { left, right, .. } => {
            collect_active_diff_tabs(left, out);
            collect_active_diff_tabs(right, out);
        }
        SplitNode::Leaf(group) => {
            if let Some(tab) = group.active_tab() {
                if let TabKind::Diff(did) = tab.kind {
                    out.push(did);
                }
            }
        }
    }
}

/// Collects `(buffer_id, needs_fresh_syntax, show_blame)` for every currently active buffer tab
/// across all leaf groups so background refresh requests run before mutably borrowing `splits`.
pub(super) fn collect_active_buffer_tabs(node: &SplitNode, out: &mut Vec<(BufferId, bool, bool)>) {
    match node {
        SplitNode::Branch { left, right, .. } => {
            collect_active_buffer_tabs(left, out);
            collect_active_buffer_tabs(right, out);
        }
        SplitNode::Leaf(group) => {
            if let Some(tab) = group.active_tab() {
                if let TabKind::Buffer(bid) = tab.kind {
                    let needs_fresh_syntax =
                        tab.view.find_bar.open && tab.view.find_bar.options_requires_syntax();
                    out.push((bid, needs_fresh_syntax, tab.view.show_blame));
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct SplitEdgeFlags {
    at_top: bool,
    at_left: bool,
    at_right: bool,
}

pub(super) fn render_split_node(
    ui: &mut Ui,
    rect: Rect,
    node: &mut SplitNode,
    deps: &mut SplitCanvasDeps<'_>,
    sctx: &mut SplitRenderCtx<'_>,
    at_top: bool,
) {
    render_split_node_inner(
        ui,
        rect,
        node,
        deps,
        sctx,
        SplitEdgeFlags {
            at_top,
            at_left: true,
            at_right: true,
        },
    );
}

fn render_split_node_inner(
    ui: &mut Ui,
    rect: Rect,
    node: &mut SplitNode,
    deps: &mut SplitCanvasDeps<'_>,
    sctx: &mut SplitRenderCtx<'_>,
    edges: SplitEdgeFlags,
) {
    match node {
        SplitNode::Branch {
            horizontal,
            ratio,
            left,
            right,
        } => {
            if *horizontal {
                render_horizontal_branch(ui, rect, *ratio, (left, right), deps, sctx, edges);
            } else {
                render_vertical_branch(ui, rect, *ratio, (left, right), deps, sctx, edges);
            }
        }
        SplitNode::Leaf(group) => {
            render_leaf_group(ui, rect, group, deps, sctx, edges);
        }
    }
}

fn render_horizontal_branch(
    ui: &mut Ui,
    rect: Rect,
    ratio: f32,
    children: (&mut SplitNode, &mut SplitNode),
    deps: &mut SplitCanvasDeps<'_>,
    sctx: &mut SplitRenderCtx<'_>,
    edges: SplitEdgeFlags,
) {
    let (left, right) = children;
    let pal = sctx.pal;
    let hit_half = (4.0 * pal.m.scale).round().max(4.0);
    let split_x = (rect.min.x + rect.width() * ratio).round();
    let lr = Rect::from_min_max(rect.min, Pos2::new(split_x, rect.max.y));
    let rr = Rect::from_min_max(Pos2::new(split_x + 1.0, rect.min.y), rect.max);

    sctx.branch_path.push(false);
    render_split_node_inner(
        ui,
        lr,
        left,
        deps,
        sctx,
        SplitEdgeFlags {
            at_right: false,
            ..edges
        },
    );
    sctx.branch_path.pop();

    let hit = Rect::from_min_max(
        Pos2::new(split_x - hit_half, rect.min.y),
        Pos2::new(split_x + hit_half, rect.max.y),
    );
    let resp = ui.interact(
        hit,
        ui.scope_id().with(("split_h", sctx.branch_path.as_slice())),
        egui::Sense::click_and_drag(),
    );
    let hot = !deps.any_modal_open && (resp.hovered() || resp.dragged());
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if !deps.any_modal_open {
        if resp.double_clicked() {
            sctx.actions.push(SplitUiAction::UpdateSplitRatio(
                sctx.branch_path.clone(),
                0.5,
            ));
        } else if resp.dragged() && rect.width() > 40.0 {
            if let Some(pos) = resp.interact_pointer_pos() {
                let new_ratio = ((pos.x - rect.min.x) / rect.width()).clamp(0.12, 0.88);
                sctx.actions.push(SplitUiAction::UpdateSplitRatio(
                    sctx.branch_path.clone(),
                    new_ratio,
                ));
            }
        }
    }
    ui.painter().line_segment(
        [
            Pos2::new(split_x + 0.5, rect.min.y),
            Pos2::new(split_x + 0.5, rect.max.y),
        ],
        Stroke::new(
            if hot { 3.0_f32 } else { 1.0_f32 },
            if hot {
                pal.tab_underline
            } else {
                pal.border_dark
            },
        ),
    );

    sctx.branch_path.push(true);
    render_split_node_inner(
        ui,
        rr,
        right,
        deps,
        sctx,
        SplitEdgeFlags {
            at_left: false,
            ..edges
        },
    );
    sctx.branch_path.pop();
}

fn render_vertical_branch(
    ui: &mut Ui,
    rect: Rect,
    ratio: f32,
    children: (&mut SplitNode, &mut SplitNode),
    deps: &mut SplitCanvasDeps<'_>,
    sctx: &mut SplitRenderCtx<'_>,
    edges: SplitEdgeFlags,
) {
    let (left, right) = children;
    let pal = sctx.pal;
    let hit_half = (4.0 * pal.m.scale).round().max(4.0);
    let split_y = (rect.min.y + rect.height() * ratio).round();
    let tr = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, split_y));
    let br = Rect::from_min_max(Pos2::new(rect.min.x, split_y + 1.0), rect.max);

    sctx.branch_path.push(false);
    render_split_node_inner(ui, tr, left, deps, sctx, edges);
    sctx.branch_path.pop();

    let hit = Rect::from_min_max(
        Pos2::new(rect.min.x, split_y - hit_half),
        Pos2::new(rect.max.x, split_y + hit_half),
    );
    let resp = ui.interact(
        hit,
        ui.scope_id().with(("split_v", sctx.branch_path.as_slice())),
        egui::Sense::click_and_drag(),
    );
    let hot = !deps.any_modal_open && (resp.hovered() || resp.dragged());
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if !deps.any_modal_open {
        if resp.double_clicked() {
            sctx.actions.push(SplitUiAction::UpdateSplitRatio(
                sctx.branch_path.clone(),
                0.5,
            ));
        } else if resp.dragged() && rect.height() > 40.0 {
            if let Some(pos) = resp.interact_pointer_pos() {
                let new_ratio = ((pos.y - rect.min.y) / rect.height()).clamp(0.12, 0.88);
                sctx.actions.push(SplitUiAction::UpdateSplitRatio(
                    sctx.branch_path.clone(),
                    new_ratio,
                ));
            }
        }
    }
    ui.painter().line_segment(
        [
            Pos2::new(rect.min.x, split_y + 0.5),
            Pos2::new(rect.max.x, split_y + 0.5),
        ],
        Stroke::new(
            if hot { 3.0_f32 } else { 1.0_f32 },
            if hot {
                pal.tab_underline
            } else {
                pal.border_dark
            },
        ),
    );

    sctx.branch_path.push(true);
    render_split_node_inner(
        ui,
        br,
        right,
        deps,
        sctx,
        SplitEdgeFlags {
            at_top: false,
            ..edges
        },
    );
    sctx.branch_path.pop();
}

fn render_leaf_group(
    ui: &mut Ui,
    rect: Rect,
    group: &mut TabGroup,
    deps: &mut SplitCanvasDeps<'_>,
    sctx: &mut SplitRenderCtx<'_>,
    edges: SplitEdgeFlags,
) {
    let pal = sctx.pal;
    let gid = group.id;
    let is_active_group = deps.active_group_id == gid;
    let tab_h = pal.m.tab_h;

    let (tab_rect_opt, editor_rect) = if group.tabs.is_empty() {
        (None, rect)
    } else {
        (
            Some(Rect::from_min_size(
                rect.min,
                egui::vec2(rect.width(), tab_h),
            )),
            Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y + tab_h), rect.max),
        )
    };

    if let Some(tr) = tab_rect_opt {
        ui.scope_builder(egui::UiBuilder::new().max_rect(tr), |ui| {
            let ta = show_tab_bar(
                ui,
                &TabBarContext {
                    group: &*group,
                    is_active_group,
                    is_top_left: edges.at_top && edges.at_left,
                    is_top_right: edges.at_top && edges.at_right,
                    show_dirty_asterisk: deps.cfg.show_modified_asterisk,
                    vfs: deps.vfs,
                    image_cache: Some(&*deps.image_cache),
                    cached_languages: &deps.syntax.syntax_lang_cache,
                    diff_tabs: &deps.diff_merge.diff_tabs,
                    merge_tabs: &deps.diff_merge.merge_tabs,
                    vcs_statuses: &deps.vcs.vcs_statuses,
                    project_root: deps.project_root,
                    git_workdir: deps.vcs.git.as_ref().map(crag_vcs::GitWorkspace::workdir),
                    has_splits: deps.has_splits,
                    can_reopen_closed_tab: deps.can_reopen_closed_tab,
                    keymap: Some(deps.keymap),
                    pal,
                },
            );
            if !deps.any_modal_open {
                sctx.actions.push(SplitUiAction::TabBar(gid, ta));
            }
        });
    }

    ui.scope_builder(egui::UiBuilder::new().max_rect(editor_rect), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // Active Tab: Diff Document Tab, 3-Way Merge Tab, or Buffer EditorViewport
        if let Some(tab) = group.active_tab_mut() {
            match tab.kind {
                TabKind::Diff(did) => {
                    let is_focused = is_active_group
                        && deps.focus == FocusTarget::Editor
                        && !deps.any_modal_open;
                    if let Some(diff) = deps.diff_merge.diff_tabs.get_mut(&did) {
                        let d_out = diff.show_in_tab(
                            ui,
                            &crate::popups::diff_and_merge::DiffTabRenderCtx {
                                tab_id: did.0,
                                group_id: gid,
                                is_focused,
                                cfg: deps.cfg,
                                keymap: deps.keymap,
                                pal,
                            },
                        );
                        if !deps.any_modal_open {
                            if d_out.clicked_focus {
                                sctx.actions.push(SplitUiAction::FocusGroup(gid));
                            }
                            for (target_path, new_text) in d_out.apply_changes {
                                sctx.actions.push(SplitUiAction::ApplyDiffChanges(
                                    did,
                                    target_path,
                                    new_text,
                                ));
                            }
                            if let Some((p, l, c)) = d_out.jump_to_source {
                                sctx.actions.push(SplitUiAction::OpenFileAt(p, l, c));
                            }
                            if let Some(step) = d_out.step_series {
                                sctx.actions.push(SplitUiAction::StepDiffSeries(did, step));
                            }
                            if let Some((p, sel)) = d_out.stage_hunk {
                                sctx.actions.push(SplitUiAction::StageDiffHunk(did, p, sel));
                            }
                            if let Some((p, sel)) = d_out.unstage_hunk {
                                sctx.actions
                                    .push(SplitUiAction::UnstageDiffHunk(did, p, sel));
                            }
                            if let Some((p, sel)) = d_out.rollback_hunk {
                                sctx.actions
                                    .push(SplitUiAction::RollbackDiffHunk(did, p, sel));
                            }
                        }
                    }
                }
                TabKind::Merge(mid) => {
                    let is_focused = is_active_group
                        && deps.focus == FocusTarget::Editor
                        && !deps.any_modal_open;
                    if let Some(merge) = deps.diff_merge.merge_tabs.get_mut(&mid) {
                        let m_out = merge.show_in_tab(
                            ui,
                            &crate::popups::diff_and_merge::DiffTabRenderCtx {
                                tab_id: mid.0,
                                group_id: gid,
                                is_focused,
                                cfg: deps.cfg,
                                keymap: deps.keymap,
                                pal,
                            },
                        );
                        if !deps.any_modal_open {
                            if m_out.clicked_focus {
                                sctx.actions.push(SplitUiAction::FocusGroup(gid));
                            }
                            if let Some((rel, target, resolved)) = m_out.apply_resolved {
                                sctx.actions.push(SplitUiAction::ResolveMergeTab(
                                    mid, rel, target, resolved,
                                ));
                            } else if let Some((rel, target, resolved)) =
                                m_out.approve_apply_resolved
                            {
                                sctx.actions.push(SplitUiAction::ApproveResolveMergeTab(
                                    mid, rel, target, resolved,
                                ));
                            } else if m_out.retry_destination_baseline {
                                sctx.actions
                                    .push(SplitUiAction::ReviewMergeDestination(mid));
                            } else if m_out.close_tab {
                                sctx.actions.push(SplitUiAction::CloseMergeTab(gid, mid));
                            }
                        }
                    }
                }
                TabKind::Buffer(bid) => {
                    render_buffer_tab(ui, gid, bid, &mut tab.view, is_active_group, deps, sctx);
                }
            }
        } else {
            render_empty_editor_watermark(
                ui,
                gid,
                deps.keymap,
                pal,
                !deps.any_modal_open,
                &mut sctx.actions,
            );
        }
    });
}

fn render_buffer_tab(
    ui: &mut Ui,
    gid: u64,
    bid: BufferId,
    view: &mut EditorViewState,
    is_active_group: bool,
    deps: &mut SplitCanvasDeps<'_>,
    sctx: &mut SplitRenderCtx<'_>,
) {
    let pal = sctx.pal;
    let is_focused = is_active_group && deps.focus == FocusTarget::Editor && !deps.any_modal_open;
    let img_fmt_opt = deps
        .vfs
        .get(bid)
        .and_then(|b| deps.image_cache.detect_buffer_image_format(bid, b));

    // Pure raster image viewer (unless user explicitly switched to Hex/Text fallback after an error)
    if let Some(fmt) = img_fmt_opt {
        if fmt.is_raster() && !view.image_view.show_hex_fallback {
            let fallback_button_label = deps.vfs.get(bid).and_then(|b| {
                (b.len_chars() > 0).then_some(if b.is_binary { "View Hex" } else { "View Text" })
            });
            let fallback_loading = ImageLoadState::Loading;
            let load_state = deps
                .image_cache
                .entries
                .get(&bid)
                .map_or(&fallback_loading, |entry| &entry.state);
            let (has_file_path, in_project) = deps
                .vfs
                .get(bid)
                .and_then(|b| b.path.as_deref())
                .map_or((false, false), |p| {
                    let in_proj = deps.project_root.is_some_and(|root| {
                        crag_core::is_path_inside_git_workdir(p, root) || p.starts_with(root)
                    });
                    (true, in_proj)
                });
            let iv_out = show_image_viewer(
                ui,
                load_state,
                &mut view.image_textures,
                &mut view.image_view,
                &ImageViewerCtx {
                    id_salt: ui.scope_id().with(("img_vp", gid, bid.0)),
                    format_hint: fmt,
                    is_svg: false,
                    has_file_path,
                    in_project,
                    fallback_button_label,
                    is_focused,
                    allow_input: !deps.any_modal_open,
                    allow_animate: deps.window_focused && !deps.any_modal_open,
                    pal,
                },
            );
            if !deps.any_modal_open {
                if iv_out.clicked_focus {
                    sctx.actions.push(SplitUiAction::FocusGroup(gid));
                }
                if let Some(img) = iv_out.copy_image {
                    sctx.actions.push(SplitUiAction::CopyImage(img));
                }
                if let Some(kind) = iv_out.copy_path {
                    sctx.actions.push(SplitUiAction::CopyBufferPath(bid, kind));
                }
                if iv_out.reveal_in_project {
                    sctx.actions.push(SplitUiAction::RevealBufferInProject(bid));
                }
                if iv_out.reveal_in_os {
                    sctx.actions.push(SplitUiAction::RevealBufferInOs(bid));
                }
                if iv_out.switch_to_hex {
                    view.image_view.show_hex_fallback = true;
                }
            }
            return;
        }
        if fmt.is_svg() {
            match view.image_view.svg_mode {
                SvgViewMode::Preview => {
                    let fallback_loading = ImageLoadState::Loading;
                    let load_state = deps
                        .image_cache
                        .entries
                        .get(&bid)
                        .map_or(&fallback_loading, |entry| &entry.state);
                    let (has_file_path, in_project) = deps
                        .vfs
                        .get(bid)
                        .and_then(|b| b.path.as_deref())
                        .map_or((false, false), |p| {
                            let in_proj = deps.project_root.is_some_and(|root| {
                                crag_core::is_path_inside_git_workdir(p, root)
                                    || p.starts_with(root)
                            });
                            (true, in_proj)
                        });
                    let iv_out = show_image_viewer(
                        ui,
                        load_state,
                        &mut view.image_textures,
                        &mut view.image_view,
                        &ImageViewerCtx {
                            id_salt: ui.scope_id().with(("svg_vp", gid, bid.0)),
                            format_hint: fmt,
                            is_svg: true,
                            has_file_path,
                            in_project,
                            fallback_button_label: None,
                            is_focused,
                            allow_input: !deps.any_modal_open,
                            allow_animate: false,
                            pal,
                        },
                    );
                    if !deps.any_modal_open {
                        if iv_out.clicked_focus {
                            sctx.actions.push(SplitUiAction::FocusGroup(gid));
                        }
                        if let Some(img) = iv_out.copy_image {
                            sctx.actions.push(SplitUiAction::CopyImage(img));
                        }
                        if let Some(kind) = iv_out.copy_path {
                            sctx.actions.push(SplitUiAction::CopyBufferPath(bid, kind));
                        }
                        if iv_out.reveal_in_project {
                            sctx.actions.push(SplitUiAction::RevealBufferInProject(bid));
                        }
                        if iv_out.reveal_in_os {
                            sctx.actions.push(SplitUiAction::RevealBufferInOs(bid));
                        }
                    }
                    return;
                }
                SvgViewMode::Code => {
                    if show_svg_code_header(ui, &mut view.image_view, !deps.any_modal_open, pal) {
                        sctx.actions.push(SplitUiAction::FocusGroup(gid));
                    }
                    // Fall through to standard `show_editor_viewport` below.
                }
                SvgViewMode::Split => {
                    let full_r = ui.available_rect_before_wrap();
                    if full_r.width() < 20.0 || full_r.height() < 20.0 {
                        let _ = ui.allocate_rect(full_r, egui::Sense::hover());
                        return;
                    }
                    let ratio = view.image_view.svg_split_ratio.clamp(0.15, 0.85);
                    let split_x = (full_r.min.x + full_r.width() * ratio)
                        .round()
                        .clamp(full_r.min.x + 1.0, full_r.max.x - 2.0);
                    let left_r = Rect::from_min_max(full_r.min, Pos2::new(split_x, full_r.max.y));
                    let right_r =
                        Rect::from_min_max(Pos2::new(split_x + 1.0, full_r.min.y), full_r.max);

                    let mut left_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt(("svg_split_code", gid, bid.0))
                            .max_rect(left_r)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    left_ui.set_clip_rect(left_r.intersect(ui.clip_rect()));
                    left_ui.spacing_mut().item_spacing.y = 0.0;
                    render_text_editor_buffer_tab(
                        &mut left_ui,
                        gid,
                        bid,
                        view,
                        is_active_group,
                        deps,
                        sctx,
                    );

                    let hit_half = (4.0 * pal.m.scale).round().max(4.0);
                    let hit = Rect::from_min_max(
                        Pos2::new(split_x - hit_half, full_r.min.y),
                        Pos2::new(split_x + hit_half, full_r.max.y),
                    );
                    let sep_resp = ui.interact(
                        hit,
                        ui.scope_id().with(("svg_split_div", gid, bid.0)),
                        egui::Sense::click_and_drag(),
                    );
                    let hot = !deps.any_modal_open && (sep_resp.hovered() || sep_resp.dragged());
                    if hot {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    }
                    if !deps.any_modal_open {
                        if sep_resp.double_clicked() {
                            view.image_view.svg_split_ratio = 0.5;
                        } else if sep_resp.dragged() && full_r.width() > 40.0 {
                            if let Some(pos) = sep_resp.interact_pointer_pos() {
                                view.image_view.svg_split_ratio =
                                    ((pos.x - full_r.min.x) / full_r.width()).clamp(0.15, 0.85);
                            }
                        }
                    }
                    ui.painter().line_segment(
                        [
                            Pos2::new(split_x + 0.5, full_r.min.y),
                            Pos2::new(split_x + 0.5, full_r.max.y),
                        ],
                        Stroke::new(
                            if hot { 3.0_f32 } else { 1.0_f32 },
                            if hot {
                                pal.tab_underline
                            } else {
                                pal.border_dark
                            },
                        ),
                    );

                    let mut right_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt(("svg_split_preview", gid, bid.0))
                            .max_rect(right_r)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    right_ui.set_clip_rect(right_r.intersect(ui.clip_rect()));
                    right_ui.spacing_mut().item_spacing.y = 0.0;
                    let fallback_loading = ImageLoadState::Loading;
                    let load_state = deps
                        .image_cache
                        .entries
                        .get(&bid)
                        .map_or(&fallback_loading, |entry| &entry.state);
                    let (has_file_path, in_project) = deps
                        .vfs
                        .get(bid)
                        .and_then(|b| b.path.as_deref())
                        .map_or((false, false), |p| {
                            let in_proj = deps.project_root.is_some_and(|root| {
                                crag_core::is_path_inside_git_workdir(p, root)
                                    || p.starts_with(root)
                            });
                            (true, in_proj)
                        });
                    let iv_out = show_image_viewer(
                        &mut right_ui,
                        load_state,
                        &mut view.image_textures,
                        &mut view.image_view,
                        &ImageViewerCtx {
                            id_salt: ui.scope_id().with(("svg_vp", gid, bid.0)),
                            format_hint: fmt,
                            is_svg: true,
                            has_file_path,
                            in_project,
                            fallback_button_label: None,
                            is_focused: false,
                            allow_input: !deps.any_modal_open,
                            allow_animate: false,
                            pal,
                        },
                    );
                    if !deps.any_modal_open {
                        if iv_out.clicked_focus {
                            sctx.actions.push(SplitUiAction::FocusGroup(gid));
                        }
                        if let Some(img) = iv_out.copy_image {
                            sctx.actions.push(SplitUiAction::CopyImage(img));
                        }
                        if let Some(kind) = iv_out.copy_path {
                            sctx.actions.push(SplitUiAction::CopyBufferPath(bid, kind));
                        }
                        if iv_out.reveal_in_project {
                            sctx.actions.push(SplitUiAction::RevealBufferInProject(bid));
                        }
                        if iv_out.reveal_in_os {
                            sctx.actions.push(SplitUiAction::RevealBufferInOs(bid));
                        }
                    }
                    let _ = ui.allocate_rect(full_r, egui::Sense::hover());
                    return;
                }
            }
        }
    }

    // Markdown document tabs (`Code | Split | Preview` switcher + live GFM preview)
    let is_markdown_tab = img_fmt_opt.is_none()
        && deps.vfs.get(bid).is_some_and(|b| {
            is_buffer_markdown_preview_eligible(bid, b, deps.image_cache, deps.syntax)
        });

    if is_markdown_tab {
        let (cached_doc_version, cached_doc) = deps
            .syntax
            .markdown_cache
            .get(&bid)
            .map_or((0, None), |(key, doc)| {
                (key.buffer_version, Some(Arc::clone(doc)))
            });
        let hdr = show_markdown_header(
            ui,
            &mut view.markdown_view,
            cached_doc.as_deref(),
            deps.keymap,
            !deps.any_modal_open,
            ui.scope_id().with(("md_tab", gid, bid.0)),
            pal,
        );
        if !deps.any_modal_open {
            if hdr.clicked_focus {
                sctx.actions.push(SplitUiAction::FocusGroup(gid));
            }
            if hdr.mode_changed {
                if view.markdown_view.mode != MarkdownViewMode::Code
                    && view.markdown_view.sync_scroll
                {
                    view.markdown_view.pending_initial_sync_from_editor = true;
                }
                ui.ctx().request_repaint();
            }
            if let Some((slug, line)) = hdr.jump_to_heading {
                view.markdown_view.pending_anchor_slug = Some(slug);
                view.markdown_view.pending_initial_sync_from_editor = false;
                if view.markdown_view.mode == MarkdownViewMode::Split
                    && view.markdown_view.sync_scroll
                {
                    let lh = editor_line_height(deps.cfg);
                    view.scroll_to_line(line, lh);
                    view.markdown_view.last_synced_editor_scroll_y = view.scroll_y;
                }
                ui.ctx().request_repaint();
            }
            if hdr.sync_scroll_enabled {
                if view.markdown_view.preview_content_height > 0.0 {
                    let lh = editor_line_height(deps.cfg).max(1.0);
                    let total_lines = deps.vfs.get(bid).map_or(1, TextBuffer::len_lines);
                    let top_line = view.top_source_line_f32(total_lines, lh);
                    let max_prev = view.markdown_view.max_preview_scroll_y();
                    let target_y = editor_line_to_preview_y(
                        top_line,
                        total_lines,
                        &view.markdown_view.block_y_anchors,
                        max_prev,
                    );
                    view.markdown_view.pending_force_preview_y = Some(target_y);
                    view.markdown_view.last_synced_editor_scroll_y = view.scroll_y;
                    view.markdown_view.last_synced_preview_scroll_y = target_y;
                    view.markdown_view.pending_initial_sync_from_editor = false;
                } else {
                    view.markdown_view.pending_initial_sync_from_editor = true;
                }
            }
        }

        match view.markdown_view.mode {
            MarkdownViewMode::Code => {
                // Fall through to standard `render_text_editor_buffer_tab`.
            }
            MarkdownViewMode::Preview => {
                let lh = editor_line_height(deps.cfg).max(1.0);
                let total_lines = deps.vfs.get(bid).map_or(1, TextBuffer::len_lines);
                if view.markdown_view.sync_scroll
                    && view.markdown_view.pending_initial_sync_from_editor
                    && view.markdown_view.preview_content_height > 0.0
                    && view.markdown_view.pending_anchor_slug.is_none()
                    && view.markdown_view.pending_force_preview_y.is_none()
                {
                    let top_line = view.top_source_line_f32(total_lines, lh);
                    let max_prev = view.markdown_view.max_preview_scroll_y();
                    let target_prev_y = editor_line_to_preview_y(
                        top_line,
                        total_lines,
                        &view.markdown_view.block_y_anchors,
                        max_prev,
                    );
                    view.markdown_view.pending_force_preview_y = Some(target_prev_y);
                    view.markdown_view.last_synced_editor_scroll_y = view.scroll_y;
                    view.markdown_view.last_synced_preview_scroll_y = target_prev_y;
                    view.markdown_view.pending_initial_sync_from_editor = false;
                }
                let empty_doc = MarkdownDocument::default();
                let doc_ref = cached_doc.as_deref().unwrap_or(&empty_doc);
                let is_read_only = deps.vfs.get(bid).is_none_or(|b| b.read_only || b.is_binary);
                let (has_file_path, in_project) = deps
                    .vfs
                    .get(bid)
                    .and_then(|b| b.path.as_deref())
                    .map_or((false, false), |p| {
                        let in_proj = deps.project_root.is_some_and(|root| {
                            crag_core::is_path_inside_git_workdir(p, root) || p.starts_with(root)
                        });
                        (true, in_proj)
                    });
                let md_out = show_markdown_preview(
                    ui,
                    doc_ref,
                    &mut view.markdown_view,
                    &MarkdownPreviewCtx {
                        id_salt: ui.scope_id().with(("md_vp", gid, bid.0)),
                        doc_version: cached_doc_version,
                        theme: pal.resolved_theme,
                        editor_font_size: deps.cfg.font_size,
                        is_read_only,
                        allow_input: !deps.any_modal_open,
                        has_file_path,
                        in_project,
                        markdown_images: &deps.image_cache.markdown_images,
                        pal,
                    },
                );
                if view.markdown_view.sync_scroll
                    && view.markdown_view.pending_initial_sync_from_editor
                    && view.markdown_view.preview_content_height > 0.0
                    && view.markdown_view.pending_anchor_slug.is_none()
                {
                    let top_line = view.top_source_line_f32(total_lines, lh);
                    let max_prev = view.markdown_view.max_preview_scroll_y();
                    let target_prev_y = editor_line_to_preview_y(
                        top_line,
                        total_lines,
                        &view.markdown_view.block_y_anchors,
                        max_prev,
                    );
                    view.markdown_view.last_synced_editor_scroll_y = view.scroll_y;
                    view.markdown_view.last_synced_preview_scroll_y = target_prev_y;
                    view.markdown_view.pending_initial_sync_from_editor = false;
                    if (target_prev_y - view.markdown_view.preview_scroll_y).abs() > 0.5 {
                        view.markdown_view.pending_force_preview_y = Some(target_prev_y);
                        ui.ctx().request_repaint();
                    }
                }
                forward_markdown_preview_outcome(
                    gid,
                    bid,
                    cached_doc_version,
                    md_out,
                    deps.any_modal_open,
                    sctx,
                );
                return;
            }
            MarkdownViewMode::Split => {
                let full_r = ui.available_rect_before_wrap();
                if full_r.width() < 20.0 || full_r.height() < 20.0 {
                    let _ = ui.allocate_rect(full_r, egui::Sense::hover());
                    return;
                }
                let ratio = view.markdown_view.split_ratio.clamp(0.15, 0.85);
                let split_x = (full_r.min.x + full_r.width() * ratio)
                    .round()
                    .clamp(full_r.min.x + 1.0, full_r.max.x - 2.0);
                let left_r = Rect::from_min_max(full_r.min, Pos2::new(split_x, full_r.max.y));
                let right_r =
                    Rect::from_min_max(Pos2::new(split_x + 1.0, full_r.min.y), full_r.max);

                let mut left_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(("md_split_code", gid, bid.0))
                        .max_rect(left_r)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                left_ui.set_clip_rect(left_r.intersect(ui.clip_rect()));
                left_ui.spacing_mut().item_spacing.y = 0.0;
                render_text_editor_buffer_tab(
                    &mut left_ui,
                    gid,
                    bid,
                    view,
                    is_active_group,
                    deps,
                    sctx,
                );

                let lh = editor_line_height(deps.cfg).max(1.0);
                let total_lines = deps.vfs.get(bid).map_or(1, TextBuffer::len_lines);
                let editor_moved =
                    (view.scroll_y - view.markdown_view.last_synced_editor_scroll_y).abs() > 0.5;
                let mut synced_from_editor_this_frame = false;
                if view.markdown_view.sync_scroll
                    && (editor_moved || view.markdown_view.pending_initial_sync_from_editor)
                    && view.markdown_view.pending_anchor_slug.is_none()
                    && view.markdown_view.pending_force_preview_y.is_none()
                {
                    if view.markdown_view.preview_content_height > 0.0 {
                        let top_line = view.top_source_line_f32(total_lines, lh);
                        let max_prev = view.markdown_view.max_preview_scroll_y();
                        let target_prev_y = editor_line_to_preview_y(
                            top_line,
                            total_lines,
                            &view.markdown_view.block_y_anchors,
                            max_prev,
                        );
                        view.markdown_view.pending_force_preview_y = Some(target_prev_y);
                        view.markdown_view.last_synced_editor_scroll_y = view.scroll_y;
                        view.markdown_view.last_synced_preview_scroll_y = target_prev_y;
                        view.markdown_view.pending_initial_sync_from_editor = false;
                        synced_from_editor_this_frame = true;
                    } else {
                        view.markdown_view.pending_initial_sync_from_editor = true;
                    }
                }

                // Draggable split divider (double-click resets to 50/50)
                let hit_half = (4.0 * pal.m.scale).round().max(4.0);
                let hit = Rect::from_min_max(
                    Pos2::new(split_x - hit_half, full_r.min.y),
                    Pos2::new(split_x + hit_half, full_r.max.y),
                );
                let sep_resp = ui.interact(
                    hit,
                    ui.scope_id().with(("md_split_div", gid, bid.0)),
                    egui::Sense::click_and_drag(),
                );
                let hot = !deps.any_modal_open && (sep_resp.hovered() || sep_resp.dragged());
                if hot {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
                if !deps.any_modal_open {
                    if sep_resp.double_clicked() {
                        view.markdown_view.split_ratio = 0.5;
                    } else if sep_resp.dragged() && full_r.width() > 40.0 {
                        if let Some(pos) = sep_resp.interact_pointer_pos() {
                            view.markdown_view.split_ratio =
                                ((pos.x - full_r.min.x) / full_r.width()).clamp(0.15, 0.85);
                        }
                    }
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(split_x + 0.5, full_r.min.y),
                        Pos2::new(split_x + 0.5, full_r.max.y),
                    ],
                    Stroke::new(
                        if hot { 3.0_f32 } else { 1.0_f32 },
                        if hot {
                            pal.tab_underline
                        } else {
                            pal.border_dark
                        },
                    ),
                );

                let mut right_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(("md_split_preview", gid, bid.0))
                        .max_rect(right_r)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                right_ui.set_clip_rect(right_r.intersect(ui.clip_rect()));
                right_ui.spacing_mut().item_spacing.y = 0.0;
                let empty_doc = MarkdownDocument::default();
                let doc_ref = cached_doc.as_deref().unwrap_or(&empty_doc);
                let is_read_only = deps.vfs.get(bid).is_none_or(|b| b.read_only || b.is_binary);
                let (has_file_path, in_project) = deps
                    .vfs
                    .get(bid)
                    .and_then(|b| b.path.as_deref())
                    .map_or((false, false), |p| {
                        let in_proj = deps.project_root.is_some_and(|root| {
                            crag_core::is_path_inside_git_workdir(p, root) || p.starts_with(root)
                        });
                        (true, in_proj)
                    });
                let md_out = show_markdown_preview(
                    &mut right_ui,
                    doc_ref,
                    &mut view.markdown_view,
                    &MarkdownPreviewCtx {
                        id_salt: ui.scope_id().with(("md_vp", gid, bid.0)),
                        doc_version: cached_doc_version,
                        theme: pal.resolved_theme,
                        editor_font_size: deps.cfg.font_size,
                        is_read_only,
                        allow_input: !deps.any_modal_open,
                        has_file_path,
                        in_project,
                        markdown_images: &deps.image_cache.markdown_images,
                        pal,
                    },
                );
                forward_markdown_preview_outcome(
                    gid,
                    bid,
                    cached_doc_version,
                    md_out,
                    deps.any_modal_open,
                    sctx,
                );

                if view.markdown_view.sync_scroll
                    && view.markdown_view.pending_initial_sync_from_editor
                    && view.markdown_view.preview_content_height > 0.0
                    && view.markdown_view.pending_anchor_slug.is_none()
                {
                    let top_line = view.top_source_line_f32(total_lines, lh);
                    let max_prev = view.markdown_view.max_preview_scroll_y();
                    let target_prev_y = editor_line_to_preview_y(
                        top_line,
                        total_lines,
                        &view.markdown_view.block_y_anchors,
                        max_prev,
                    );
                    view.markdown_view.last_synced_editor_scroll_y = view.scroll_y;
                    view.markdown_view.last_synced_preview_scroll_y = target_prev_y;
                    view.markdown_view.pending_initial_sync_from_editor = false;
                    if (target_prev_y - view.markdown_view.preview_scroll_y).abs() > 0.5 {
                        view.markdown_view.pending_force_preview_y = Some(target_prev_y);
                        ui.ctx().request_repaint();
                    }
                } else if view.markdown_view.sync_scroll
                    && !synced_from_editor_this_frame
                    && !editor_moved
                    && !view.markdown_view.pending_initial_sync_from_editor
                {
                    // Preview -> Editor reverse scroll sync (only when editor didn't initiate scroll this frame)
                    let preview_moved = (view.markdown_view.preview_scroll_y
                        - view.markdown_view.last_synced_preview_scroll_y)
                        .abs()
                        > 0.5;
                    if preview_moved {
                        let max_prev = view.markdown_view.max_preview_scroll_y();
                        let target_line = preview_y_to_editor_line(
                            view.markdown_view.preview_scroll_y,
                            total_lines,
                            &view.markdown_view.block_y_anchors,
                            max_prev,
                        );
                        let target_ed_y = view.scroll_y_for_source_line_f32(
                            target_line,
                            total_lines,
                            lh,
                            left_r.height(),
                        );
                        view.scroll_y = target_ed_y;
                        view.markdown_view.last_synced_preview_scroll_y =
                            view.markdown_view.preview_scroll_y;
                        view.markdown_view.last_synced_editor_scroll_y = target_ed_y;
                    }
                } else if !view.markdown_view.sync_scroll {
                    view.markdown_view.pending_initial_sync_from_editor = false;
                    view.markdown_view.last_synced_editor_scroll_y = view.scroll_y;
                    view.markdown_view.last_synced_preview_scroll_y =
                        view.markdown_view.preview_scroll_y;
                }

                let _ = ui.allocate_rect(full_r, egui::Sense::hover());
                return;
            }
        }
    }

    render_text_editor_buffer_tab(ui, gid, bid, view, is_active_group, deps, sctx);
}

fn forward_markdown_preview_outcome(
    gid: u64,
    bid: BufferId,
    doc_version: u64,
    md_out: crate::widgets::markdown_preview::MarkdownPreviewOutcome,
    any_modal_open: bool,
    sctx: &mut SplitRenderCtx<'_>,
) {
    if any_modal_open {
        return;
    }
    if md_out.clicked_focus {
        sctx.actions.push(SplitUiAction::FocusGroup(gid));
    }
    for action in md_out.actions {
        match action {
            MarkdownPreviewAction::ActivateLink(raw_dest) => {
                sctx.actions
                    .push(SplitUiAction::ActivateMarkdownLink { gid, bid, raw_dest });
            }
            MarkdownPreviewAction::CopyRaw(text) => {
                sctx.actions.push(SplitUiAction::CopyRaw(text));
            }
            MarkdownPreviewAction::CopyPath(kind) => {
                sctx.actions.push(SplitUiAction::CopyBufferPath(bid, kind));
            }
            MarkdownPreviewAction::RevealInProject => {
                sctx.actions.push(SplitUiAction::RevealBufferInProject(bid));
            }
            MarkdownPreviewAction::RevealInOs => {
                sctx.actions.push(SplitUiAction::RevealBufferInOs(bid));
            }
            MarkdownPreviewAction::ToggleTaskCheckbox {
                marker_byte_offset,
                marker_byte_len,
                currently_checked,
            } => {
                sctx.actions.push(SplitUiAction::ToggleMarkdownTask {
                    gid,
                    bid,
                    doc_version,
                    marker_byte_offset,
                    marker_byte_len,
                    currently_checked,
                });
            }
            MarkdownPreviewAction::JumpToSourceLine(line) => {
                sctx.actions
                    .push(SplitUiAction::JumpEditorToLine { gid, bid, line });
            }
        }
    }
}

fn render_text_editor_buffer_tab(
    ui: &mut Ui,
    gid: u64,
    bid: BufferId,
    view: &mut EditorViewState,
    is_active_group: bool,
    deps: &mut SplitCanvasDeps<'_>,
    sctx: &mut SplitRenderCtx<'_>,
) {
    let pal = sctx.pal;
    let actions = &mut sctx.actions;

    let snap: Arc<SyntaxSnapshot> =
        deps.syntax
            .syntax_cache
            .get(&bid)
            .cloned()
            .unwrap_or_else(|| {
                let buf_ref = deps.vfs.get(bid);
                let lang = buf_ref
                    .and_then(|b| deps.syntax.cached_buffer_language(bid, b))
                    .unwrap_or_else(|| deps.syntax.detect_buffer_language(buf_ref));
                let line_count = buf_ref.map_or(1, TextBuffer::len_lines);
                Arc::new(SyntaxSnapshot::empty(lang, 0, line_count))
            });
    let hunks: Arc<[crag_vcs::GutterHunk]> = deps
        .vcs
        .gutter_hunk_cache
        .get(&bid)
        .map_or_else(|| Arc::from([]), |(_, h)| Arc::clone(h));
    let blame: Arc<[crag_vcs::BlameLine]> = deps
        .vfs
        .get(bid)
        .and_then(|b| b.path.as_ref())
        .and_then(|p| deps.vcs.blame_cache.get(p))
        .cloned()
        .unwrap_or_else(|| Arc::from([]));

    let is_focused = is_active_group && deps.focus == FocusTarget::Editor && !deps.any_modal_open;
    view.log_filter.async_mode = !deps.in_memory_mode;
    match deps.vcs.staged_hunks_cache.get(&bid) {
        Some(arc) => {
            if !Arc::ptr_eq(&view.staged_hunk_ids, arc) {
                view.staged_hunk_ids = Arc::clone(arc);
            }
        }
        None => {
            if !view.staged_hunk_ids.is_empty() {
                view.staged_hunk_ids = Arc::new(HashSet::new());
            }
        }
    }

    let git_workdir = deps.vcs.git.as_ref().map(crag_vcs::GitWorkspace::workdir);
    let mut ev_out = EditorViewportOutcome::default();
    if let Some(buf) = deps.vfs.get_mut(bid) {
        let can_show_git_history = git_workdir
            .zip(buf.path.as_deref())
            .is_some_and(|(w, p)| crag_core::is_path_inside_git_workdir(p, w));
        let vp_ctx = EditorViewportContext {
            cfg: deps.cfg,
            keymap: deps.keymap,
            pal,
            snap: &snap,
            gutter_hunks: &hunks,
            blame_lines: &blame,
            diff_overlay: None,
            is_focused,
            allow_input: !deps.any_modal_open,
            compact_embed: false,
            can_show_git_history,
        };
        ev_out = show_editor_viewport(ui, ("ed_vp", gid, bid.0), buf, view, &vp_ctx);
    }

    if deps.any_modal_open {
        return;
    }

    if ev_out.toggle_follow_tail {
        actions.push(SplitUiAction::ToggleFollowTail(bid));
    }

    if ev_out.clicked_focus {
        actions.push(SplitUiAction::FocusGroup(gid));
    }
    if ev_out.edited {
        if let Some(buf) = deps.vfs.get(bid) {
            if let Some(ref p) = buf.path {
                let (l, c) = buf.char_to_line_col(view.carets.primary().head);
                deps.nav_history.record_edit(p.clone(), l, c);
            }
        }
    } else if ev_out.caret_moved {
        if let Some(buf) = deps.vfs.get(bid) {
            if let Some(ref p) = buf.path {
                let (l, c) = buf.char_to_line_col(view.carets.primary().head);
                deps.nav_history.record_visit(p.clone(), l, c);
            }
        }
    }
    if let Some(sel) = ev_out.rollback_hunk {
        actions.push(SplitUiAction::RollbackHunk(bid, sel));
    }
    if let Some(sel) = ev_out.stage_hunk {
        actions.push(SplitUiAction::StageBufferHunk(bid, sel));
    }
    if let Some(sel) = ev_out.unstage_hunk {
        actions.push(SplitUiAction::UnstageBufferHunk(bid, sel));
    }
    if ev_out.stage_file_requested {
        actions.push(SplitUiAction::StageBufferFile(bid));
    }
    if let Some(old_t) = ev_out.copy_old_text {
        actions.push(SplitUiAction::CopyRaw(old_t));
    }
    if let Some(oid) = ev_out.jump_to_commit_oid {
        actions.push(SplitUiAction::JumpCommitOid(oid));
    }
    if let Some(line_1based) = ev_out.copy_path_with_line {
        actions.push(SplitUiAction::CopyBufferPath(
            bid,
            crate::platform_shell::CopyPathKind::WithLine(line_1based),
        ));
    }
    if let Some((txt, status)) = ev_out.copy_text_with_status {
        actions.push(SplitUiAction::CopyTextWithStatus(txt, status));
    }
    if ev_out.select_all_find_matches {
        actions.push(SplitUiAction::SelectAllFindMatches(gid));
    }
    if ev_out.export_filtered_to_tab {
        if let Some(vis) = view.log_filter.visible_lines.clone() {
            if !vis.is_empty() {
                actions.push(SplitUiAction::ExportFilteredLogToTab(bid, vis));
            }
        }
    }
    if !ev_out.dispatched_actions.is_empty() {
        actions.push(SplitUiAction::DispatchActions(ev_out.dispatched_actions));
    }
}

fn render_empty_editor_watermark(
    ui: &mut Ui,
    gid: u64,
    keymap: &KeymapRegistry,
    pal: &ThemePalette,
    allow_input: bool,
    actions: &mut Vec<SplitUiAction>,
) {
    let empty_r = ui.available_rect_before_wrap();
    let bg_resp = ui.interact(
        empty_r,
        ui.scope_id().with(("empty_ed", gid)),
        egui::Sense::click(),
    );
    if allow_input && bg_resp.clicked() {
        actions.push(SplitUiAction::FocusGroup(gid));
    }
    let shortcuts: [(&str, ActionId); 6] = [
        ("Search All", ActionId::SearchAll),
        ("Go to File", ActionId::GotoFile),
        ("Find in Files", ActionId::FindInFiles),
        ("Command Palette", ActionId::CommandPalette),
        ("New File", ActionId::NewFile),
        ("Toggle Project Panel", ActionId::ToggleProjectPanel),
    ];
    let row_h = (pal.m.row_h + 8.0).round();
    let show_emblem = empty_r.height() >= 340.0 * pal.m.scale;
    let emblem_sz = (56.0 * pal.m.scale).round();
    let emblem_gap = (14.0 * pal.m.scale).round();
    let table_gap = (28.0 * pal.m.scale).round();
    let wordmark_font = (pal.m.font_lg + 5.0).round();
    let header_h = if show_emblem {
        emblem_sz + emblem_gap + wordmark_font + table_gap
    } else {
        wordmark_font + table_gap
    };
    let block_h = header_h + shortcuts.len() as f32 * row_h;
    let start_y = (empty_r.center().y - block_h * 0.5).max(empty_r.min.y + 20.0);

    let lbl_font = egui::FontId::proportional(pal.m.font_md);
    let sc_font = egui::FontId::proportional(pal.m.font_sm);
    let mut max_lbl_w = 0.0_f32;
    let mut max_pill_w = 0.0_f32;
    for (label, act) in &shortcuts {
        let lw = ui
            .painter()
            .layout_no_wrap((*label).to_string(), lbl_font.clone(), pal.text_muted)
            .size()
            .x;
        max_lbl_w = max_lbl_w.max(lw);
        let sc = keymap.shortcut_label(*act);
        let sc_txt = if sc.is_empty() { "—".to_string() } else { sc };
        let pw = ui
            .painter()
            .layout_no_wrap(sc_txt, sc_font.clone(), pal.text_accent)
            .size()
            .x
            + 16.0;
        max_pill_w = max_pill_w.max(pw);
    }
    let col_gap = (18.0 * pal.m.scale).round();
    let split_x = (empty_r.center().x + (max_lbl_w - max_pill_w) * 0.5).round();
    let table_left = split_x - col_gap * 0.5 - max_lbl_w;
    let table_w = max_lbl_w + col_gap + max_pill_w;

    let wordmark_cy = if show_emblem {
        crate::brand::paint_brand_watermark(
            ui.painter(),
            Pos2::new(empty_r.center().x, start_y + emblem_sz * 0.5),
            emblem_sz,
            pal,
        );
        start_y + emblem_sz + emblem_gap + wordmark_font * 0.5
    } else {
        start_y + wordmark_font * 0.5
    };

    crate::brand::paint_brand_wordmark(
        ui.painter(),
        Pos2::new(empty_r.center().x, wordmark_cy),
        wordmark_font,
        true,
        pal,
    );

    for (idx, (label, act)) in shortcuts.iter().enumerate() {
        let y = start_y + header_h + idx as f32 * row_h;
        let sc = keymap.shortcut_label(*act);
        let sc_txt = if sc.is_empty() { "—".to_string() } else { sc };
        let sc_g = ui
            .painter()
            .layout_no_wrap(sc_txt, sc_font.clone(), pal.text_accent);
        let pill_w = sc_g.size().x + 16.0;
        let pill_h = (sc_g.size().y + 6.0).min(row_h - 6.0);
        let row_rect = Rect::from_min_size(
            Pos2::new(table_left - 8.0, y),
            egui::vec2(table_w + 16.0, row_h),
        );
        let r_resp = ui
            .interact(
                row_rect,
                ui.scope_id().with(("empty_wm", gid, idx)),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let lbl_col = if r_resp.hovered() {
            pal.text_primary
        } else {
            pal.text_muted
        };
        ui.painter().text(
            Pos2::new(split_x - col_gap * 0.5, row_rect.center().y),
            egui::Align2::RIGHT_CENTER,
            *label,
            lbl_font.clone(),
            lbl_col,
        );
        let pill_r = Rect::from_min_size(
            Pos2::new(split_x + col_gap * 0.5, row_rect.center().y - pill_h * 0.5),
            egui::vec2(pill_w, pill_h),
        );
        ui.painter().rect_filled(
            pill_r,
            3.0,
            if r_resp.hovered() {
                pal.stripe_hover
            } else {
                pal.gutter_bg
            },
        );
        ui.painter().rect_stroke(
            pill_r,
            3.0,
            Stroke::new(
                1.0_f32,
                if r_resp.hovered() {
                    pal.tab_underline
                } else {
                    pal.border_light
                },
            ),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(
            Pos2::new(
                pill_r.center().x - sc_g.size().x * 0.5,
                pill_r.center().y - sc_g.size().y * 0.5,
            ),
            sc_g,
            Color32::TRANSPARENT,
        );
        if allow_input && r_resp.clicked() {
            actions.push(SplitUiAction::FocusGroup(gid));
            actions.push(SplitUiAction::DispatchActions(vec![*act]));
        }
    }
}

impl TextCragApp {
    fn stage_or_unstage_buffer_hunk(
        &mut self,
        bid: BufferId,
        sel: &crag_vcs::HunkSelection,
        stage: bool,
    ) {
        let buf_info = match self.workspace.vfs.get(bid).map(buffer_hunk_action_info) {
            Some(Ok(info)) => info,
            Some(Err(msg)) => {
                self.runtime.status_msg = msg;
                return;
            }
            None => None,
        };
        let (Some(git), Some(info)) = (self.vcs.git.clone(), buf_info) else {
            return;
        };
        let BufferHunkActionInfo {
            path: p,
            text: txt,
            dirty_bytes,
        } = info;
        let res = if stage {
            git.stage_hunk_selection(&p, dirty_bytes.as_deref(), sel)
        } else {
            git.unstage_hunk_selection(&p, dirty_bytes.as_deref(), sel)
        };
        match res {
            Ok(()) => {
                let staged = git.staged_hunk_ids(&p, &txt);
                self.refresh_git_state();
                self.vcs.staged_hunks_cache.insert(bid, Arc::new(staged));
                let verb = if stage { "Staged" } else { "Unstaged" };
                self.runtime.status_msg = format!("{verb} hunk in {}", p.display());
            }
            Err(e) => {
                let op = if stage { "Stage" } else { "Unstage" };
                self.runtime.status_msg = format!("{op} hunk error: {e}");
            }
        }
    }

    fn stage_or_unstage_diff_hunk(
        &mut self,
        did: DiffTabId,
        p: &Path,
        sel: &crag_vcs::HunkSelection,
        stage: bool,
    ) {
        let Some((working, diff_opts, diff_is_dirty)) = self
            .diff_merge
            .diff_tabs
            .get(&did)
            .map(|d| (d.right_buf.text(), d.diff_opts, d.is_dirty()))
        else {
            return;
        };
        let Some(git) = self.vcs.git.clone() else {
            return;
        };
        let open_buf = self
            .workspace
            .vfs
            .id_for_path(p)
            .and_then(|bid| self.workspace.vfs.get(bid));
        let vfs_is_dirty = open_buf.is_some_and(TextBuffer::is_dirty);
        let dirty_bytes = if diff_is_dirty || vfs_is_dirty {
            let (enc, eol, utf16_bom) = if let Some(b) = open_buf {
                (b.encoding, b.line_ending, b.utf16_bom)
            } else if let Ok(raw) = std::fs::read(p) {
                let configured =
                    crag_core::EditorConfigProps::resolve_for_file(p).and_then(|ec| ec.charset);
                let (decoded, enc) =
                    crag_core::FileEncoding::decode_with_fallback(&raw, configured);
                let utf16_bom = crag_core::has_utf16_bom_bytes(enc, &raw);
                let eol = crag_core::LineEnding::detect(&decoded);
                (enc, eol, utf16_bom)
            } else {
                (
                    crag_core::FileEncoding::Utf8,
                    crag_core::LineEnding::Lf,
                    true,
                )
            };
            let loss = enc.find_unrepresentable_chars(&working, 5);
            if !loss.is_lossless() {
                self.runtime.status_msg = format!(
                    "Cannot {} hunk in {} as {}: {}",
                    if stage { "stage" } else { "unstage" },
                    p.display(),
                    enc.label(),
                    loss.summary()
                );
                return;
            }
            let with_eol = match eol {
                crag_core::LineEnding::Lf => working.clone(),
                crag_core::LineEnding::CrLf => working.replace('\n', "\r\n"),
                crag_core::LineEnding::Cr => working.replace('\n', "\r"),
            };
            Some(enc.encode_with_bom(&with_eol, utf16_bom))
        } else {
            None
        };
        let res = if stage {
            git.stage_hunk_selection(p, dirty_bytes.as_deref(), sel)
        } else {
            git.unstage_hunk_selection(p, dirty_bytes.as_deref(), sel)
        };
        match res {
            Ok(()) => {
                let staged = git.staged_hunk_ids_for_diff(p, &working, diff_opts);
                self.refresh_git_state();
                if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
                    d.set_staged_hunk_ids(staged);
                }
                let verb = if stage { "Staged" } else { "Unstaged" };
                self.runtime.status_msg = format!("{verb} hunk in {}", p.display());
            }
            Err(e) => {
                let op = if stage { "Stage" } else { "Unstage" };
                self.runtime.status_msg = format!("{op} hunk error: {e}");
            }
        }
    }

    pub(super) fn apply_split_ui_action(
        &mut self,
        act: SplitUiAction,
        dispatched: &mut Vec<ActionId>,
    ) -> bool {
        match act {
            SplitUiAction::TabBar(gid, ta) => {
                let mut mutated = false;
                if let Some(idx) = ta.activate_tab {
                    self.workspace.active_group_id = gid;
                    if let Some(g) = self.workspace.splits.find_group_mut(gid) {
                        if idx < g.tabs.len() {
                            g.active_index = idx;
                            self.workspace.tab_tick += 1;
                            g.tabs[idx].last_used_tick = self.workspace.tab_tick;
                        }
                    }
                    self.panels.focus = FocusTarget::Editor;
                    mutated = true;
                }
                if let Some((from, to)) = ta.reorder_tab {
                    self.workspace.active_group_id = gid;
                    if let Some(g) = self.workspace.splits.find_group_mut(gid) {
                        g.move_tab(from, to);
                    }
                    self.panels.focus = FocusTarget::Editor;
                    mutated = true;
                }
                if let Some(idx) = ta.close_tab {
                    self.request_close_tab(gid, idx);
                    mutated = true;
                }
                if let Some(idx) = ta.close_others {
                    let indices: Vec<usize> =
                        self.workspace.splits.find_group(gid).map_or_default(|g| {
                            g.tabs
                                .iter()
                                .enumerate()
                                .filter(|&(i, _)| i != idx)
                                .map(|(i, _)| i)
                                .collect()
                        });
                    self.request_close_multiple(gid, indices);
                    mutated = true;
                }
                if let Some(idx) = ta.close_tabs_to_right {
                    self.close_tabs_on_side(gid, idx, true);
                    mutated = true;
                }
                if let Some(idx) = ta.close_tabs_to_left {
                    self.close_tabs_on_side(gid, idx, false);
                    mutated = true;
                }
                if ta.close_all {
                    self.workspace.active_group_id = gid;
                    dispatched.push(ActionId::CloseAllTabs);
                    mutated = true;
                }
                if ta.close_unmodified {
                    self.workspace.active_group_id = gid;
                    dispatched.push(ActionId::CloseUnmodifiedTabs);
                    mutated = true;
                }
                if ta.reopen_closed_tab {
                    self.workspace.active_group_id = gid;
                    dispatched.push(ActionId::ReopenClosedTab);
                    mutated = true;
                }
                if ta.new_file {
                    self.workspace.active_group_id = gid;
                    dispatched.push(ActionId::NewFile);
                    mutated = true;
                }
                if ta.split_right {
                    self.workspace.active_group_id = gid;
                    dispatched.push(ActionId::SplitRight);
                    mutated = true;
                }
                if ta.split_down {
                    self.workspace.active_group_id = gid;
                    dispatched.push(ActionId::SplitDown);
                    mutated = true;
                }
                if ta.unsplit {
                    self.workspace.active_group_id = gid;
                    dispatched.push(ActionId::Unsplit);
                    mutated = true;
                }
                if let Some((idx, kind)) = ta.copy_path {
                    if let Some(path) = self.tab_buffer_path(gid, idx) {
                        self.copy_path_to_clipboard(&path, kind);
                        mutated = true;
                    }
                }
                if let Some(idx) = ta.reveal_in_project {
                    if let Some(path) = self.tab_buffer_path(gid, idx) {
                        self.reveal_path_in_project_tree(&path);
                        mutated = true;
                    }
                }
                if let Some(idx) = ta.reveal_in_os {
                    if let Some(path) = self.tab_buffer_path(gid, idx) {
                        self.reveal_path_in_file_manager(&path);
                        mutated = true;
                    }
                }
                if let Some(idx) = ta.reload_tab {
                    if let Some(bid) = self.tab_buffer_id(gid, idx) {
                        self.reload_single_buffer_from_disk(bid);
                        mutated = true;
                    }
                }
                if let Some(idx) = ta.toggle_read_only {
                    if let Some(bid) = self.tab_buffer_id(gid, idx) {
                        if self.workspace.ephemeral_buffers.contains(&bid) {
                            self.runtime.status_msg = "Git revision buffers are read-only".into();
                        } else if let Some(b) = self.workspace.vfs.get_mut(bid) {
                            b.read_only = !b.read_only;
                            self.runtime.status_msg = if b.read_only {
                                "Marked file Read-Only".into()
                            } else {
                                "Marked file Writable".into()
                            };
                        }
                        mutated = true;
                    }
                }
                if ta.compare_file_with_editor {
                    self.workspace.active_group_id = gid;
                    dispatched.push(ActionId::CompareFileWithEditor);
                    mutated = true;
                }
                if ta.compare_with_clipboard {
                    self.workspace.active_group_id = gid;
                    dispatched.push(ActionId::CompareWithClipboard);
                    mutated = true;
                }
                if let Some(idx) = ta.git_show_diff {
                    if let Some(path) = self.tab_buffer_path(gid, idx) {
                        self.open_working_tree_diff_for_path(&path);
                        dispatched.retain(|a| *a != ActionId::CompareFiles);
                        mutated = true;
                    }
                }
                if let Some(idx) = ta.git_show_blame {
                    let path_opt = self.tab_buffer_path(gid, idx);
                    let mut turning_on = false;
                    if let Some(tab) = self
                        .workspace
                        .splits
                        .find_group_mut(gid)
                        .and_then(|g| g.tabs.get_mut(idx))
                    {
                        tab.view.show_blame = !tab.view.show_blame;
                        turning_on = tab.view.show_blame;
                    }
                    if turning_on {
                        if let Some(path) = path_opt {
                            self.request_blame_file(path);
                        }
                    }
                    mutated = true;
                }
                if let Some(idx) = ta.git_revert_file {
                    if let Some(path) = self.tab_buffer_path(gid, idx) {
                        self.request_rollback_path(&path);
                        mutated = true;
                    }
                }
                if let Some(idx) = ta.show_git_history {
                    if let Some(path) = self.tab_buffer_path(gid, idx) {
                        self.open_path_history(&path, false);
                        mutated = true;
                    }
                }
                mutated
            }
            SplitUiAction::FocusGroup(gid) => {
                let changed = self.workspace.active_group_id != gid
                    || self.panels.focus != FocusTarget::Editor;
                self.workspace.active_group_id = gid;
                self.panels.focus = FocusTarget::Editor;
                changed
            }
            SplitUiAction::ApplyDiffChanges(did, target_path, new_text) => {
                self.apply_diff_changes(did, target_path, new_text);
                true
            }
            SplitUiAction::ResolveMergeTab(mid, rel, target, resolved) => {
                self.resolve_merge_tab(mid, rel, target, resolved);
                true
            }
            SplitUiAction::ApproveResolveMergeTab(mid, rel, target, resolved) => {
                self.approve_merge_destination_and_resolve(mid, rel, target, resolved);
                true
            }
            SplitUiAction::ReviewMergeDestination(mid) => {
                self.review_merge_destination(mid);
                true
            }
            SplitUiAction::CloseMergeTab(gid, mid) => {
                if let Some(idx) = self
                    .workspace
                    .splits
                    .find_group(gid)
                    .and_then(|g| g.tabs.iter().position(|t| t.kind == TabKind::Merge(mid)))
                {
                    self.force_close_tab(gid, idx);
                }
                if self.diff_merge.cli_merge_mode {
                    self.runtime.allow_immediate_close = true;
                    self.diff_merge.pending_cli_close = true;
                }
                true
            }
            SplitUiAction::OpenFileAt(p, l, c) => {
                self.open_file_at(&p, Some(l), Some(c));
                true
            }
            SplitUiAction::StepDiffSeries(did, step) => {
                self.step_diff_series(did, step);
                true
            }
            SplitUiAction::RollbackHunk(bid, sel) => {
                self.rollback_hunk_in_buffer(bid, &sel);
                true
            }
            SplitUiAction::StageBufferHunk(bid, sel) => {
                self.stage_or_unstage_buffer_hunk(bid, &sel, true);
                true
            }
            SplitUiAction::UnstageBufferHunk(bid, sel) => {
                self.stage_or_unstage_buffer_hunk(bid, &sel, false);
                true
            }
            SplitUiAction::StageDiffHunk(did, p, sel) => {
                self.stage_or_unstage_diff_hunk(did, &p, &sel, true);
                true
            }
            SplitUiAction::UnstageDiffHunk(did, p, sel) => {
                self.stage_or_unstage_diff_hunk(did, &p, &sel, false);
                true
            }
            SplitUiAction::RollbackDiffHunk(did, p, sel) => {
                if let Some(bid) = self.workspace.vfs.id_for_path(&p) {
                    if self.workspace.vfs.has_conflict(bid) {
                        self.runtime.status_msg = format!(
                            "Revert hunk failed for {}: resolve external file conflict first",
                            p.display()
                        );
                        return true;
                    }
                    if let Some(buf) = self.workspace.vfs.get(bid) {
                        if buf.is_dirty() {
                            self.runtime.status_msg = format!(
                                "Revert hunk failed for {}: open editor has unsaved changes",
                                p.display()
                            );
                            return true;
                        }
                        if buf.had_decode_errors {
                            self.runtime.status_msg = format!(
                                "Revert hunk failed for {}: open editor decoded with errors; reload with the original encoding first",
                                p.display()
                            );
                            return true;
                        }
                    }
                }
                let diff_info = self.diff_merge.diff_tabs.get(&did).map(|d| {
                    (
                        d.is_dirty(),
                        d.left_buf.text(),
                        d.target_right_disk_snapshot.clone(),
                        d.diff_opts,
                    )
                });
                let Some((diff_dirty, head_text, expected_snap, diff_opts)) = diff_info else {
                    return false;
                };
                if diff_dirty {
                    self.runtime.status_msg = format!(
                        "Revert hunk failed for {}: diff tab has unsaved changes; apply changes first",
                        p.display()
                    );
                    return true;
                }
                if let Err(err) = crag_core::validate_disk_snapshot(&p, expected_snap.as_ref()) {
                    if matches!(err, crag_core::CheckedWriteError::ExternalChange { .. }) {
                        if let Some(bid) = self.workspace.vfs.id_for_path(&p) {
                            self.workspace.vfs.queue_conflict_from_disk(bid);
                        }
                    }
                    self.runtime.status_msg =
                        format!("Revert hunk failed for {}: {err}", p.display());
                    return true;
                }
                let raw_work = match std::fs::read(&p) {
                    Ok(b) => b,
                    Err(err) => {
                        self.runtime.status_msg =
                            format!("Revert hunk failed for {}: {err}", p.display());
                        return true;
                    }
                };
                let raw_head = self
                    .vcs
                    .git
                    .as_ref()
                    .and_then(|g| g.head_file_working_bytes(&p))
                    .unwrap_or_else(|| head_text.into_bytes());
                let work_enc_override = self
                    .workspace
                    .vfs
                    .id_for_path(&p)
                    .and_then(|bid| self.workspace.vfs.get(bid))
                    .map(|b| b.encoding)
                    .or_else(|| {
                        crag_core::EditorConfigProps::resolve_for_file(&p).and_then(|ec| ec.charset)
                    });
                let new_bytes = match crag_vcs::apply_hunk_selection_to_working_bytes_with_encoding(
                    &raw_head,
                    &raw_work,
                    work_enc_override,
                    &sel,
                ) {
                    Ok(b) => b,
                    Err(err) => {
                        self.runtime.status_msg =
                            format!("Revert hunk failed for {}: {err}", p.display());
                        return true;
                    }
                };
                let new_snap =
                    match crag_core::atomic_write_checked(&p, expected_snap.as_ref(), &new_bytes) {
                        Ok(snap) => snap,
                        Err(err) => {
                            if matches!(err, crag_core::CheckedWriteError::ExternalChange { .. }) {
                                if let Some(bid) = self.workspace.vfs.id_for_path(&p) {
                                    self.workspace.vfs.queue_conflict_from_disk(bid);
                                }
                            }
                            self.runtime.status_msg =
                                format!("Revert hunk failed for {}: {err}", p.display());
                            return true;
                        }
                    };
                if let Some(bid) = self.workspace.vfs.id_for_path(&p) {
                    let mut map = self.collect_carets_map();
                    let mut dummy = CaretSet::single(0);
                    let carets = map.get_mut(&bid).unwrap_or(&mut dummy);
                    if let Some(b) = self.workspace.vfs.get_mut(bid) {
                        let _ = b.reload_from_disk(carets);
                    }
                    self.apply_carets_map(&map);
                    self.clamp_open_carets_and_invalidate(bid);
                }
                let (decoded, _) =
                    crag_core::FileEncoding::decode_with_fallback(&new_bytes, work_enc_override);
                let rolled_text = decoded.replace("\r\n", "\n").replace('\r', "\n");
                let staged =
                    self.vcs.git.as_ref().map_or_default(|g| {
                        g.staged_hunk_ids_for_diff(&p, &rolled_text, diff_opts)
                    });
                if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
                    d.editing_unified_line = None;
                    d.right_buf
                        .replace_all_text(&rolled_text, &mut d.right_view.carets);
                    d.target_right_disk_snapshot = Some(new_snap);
                    d.mark_saved();
                    d.recompute_diff_and_folds();
                }
                self.refresh_git_state();
                if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
                    d.set_staged_hunk_ids(staged);
                }
                self.runtime.status_msg = format!("Rolled back hunk in {}", p.display());
                true
            }
            SplitUiAction::StageBufferFile(bid) => {
                if let (Some(ref git), Some(p)) = (
                    &self.vcs.git,
                    self.workspace.vfs.get(bid).and_then(|b| b.path.clone()),
                ) {
                    match git.stage_file(&p) {
                        Ok(()) => {
                            self.refresh_git_state();
                            self.runtime.status_msg = format!("Staged {}", p.display());
                            true
                        }
                        Err(err) => {
                            self.runtime.status_msg =
                                format!("Failed staging {}: {err}", p.display());
                            false
                        }
                    }
                } else {
                    false
                }
            }
            SplitUiAction::CopyRaw(txt) => {
                self.sync_clipboard_push(ClipboardPayload::plain(txt));
                false
            }
            SplitUiAction::CopyTextWithStatus(txt, status) => {
                self.copy_text_to_clipboard(txt, status);
                false
            }
            SplitUiAction::CopyBufferPath(bid, kind) => {
                if let Some(path) = self.workspace.vfs.get(bid).and_then(|b| b.path.clone()) {
                    self.copy_path_to_clipboard(&path, kind);
                }
                false
            }
            SplitUiAction::RevealBufferInProject(bid) => {
                if let Some(path) = self.workspace.vfs.get(bid).and_then(|b| b.path.clone()) {
                    self.reveal_path_in_project_tree(&path);
                    return true;
                }
                false
            }
            SplitUiAction::RevealBufferInOs(bid) => {
                if let Some(path) = self.workspace.vfs.get(bid).and_then(|b| b.path.clone()) {
                    self.reveal_path_in_file_manager(&path);
                }
                false
            }
            SplitUiAction::JumpCommitOid(oid) => {
                self.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
                self.panels.git_log_pane.active_tab =
                    crate::tool_windows::git_log_pane::GitPaneTab::Log;
                self.panels.git_log_pane.selected_oid = Some(oid.clone());
                self.refresh_git_state();
                if let Some(pos) = self
                    .panels
                    .git_log_pane
                    .rows
                    .iter()
                    .position(|r| r.oid == oid)
                {
                    self.panels.git_log_pane.selected_idx = pos;
                }
                true
            }
            SplitUiAction::SelectAllFindMatches(gid) => {
                if let Some(tab) = self
                    .workspace
                    .splits
                    .find_group_mut(gid)
                    .and_then(|g| g.active_tab_mut())
                {
                    let cs: Vec<Caret> = tab
                        .view
                        .find_bar
                        .matches
                        .iter()
                        .map(|m| Caret::selection(m.start_char, m.end_char))
                        .collect();
                    if !cs.is_empty() {
                        tab.view.carets = CaretSet::from_carets(cs, 0, false);
                        return true;
                    }
                }
                false
            }
            SplitUiAction::UpdateSplitRatio(path, ratio) => {
                self.workspace.splits.set_branch_ratio(&path, ratio);
                true
            }
            SplitUiAction::ExportFilteredLogToTab(bid, visible_lines) => {
                self.export_filtered_lines_to_new_tab(bid, &visible_lines);
                true
            }
            SplitUiAction::ToggleFollowTail(bid) => {
                self.toggle_follow_tail_for_buffer(bid);
                true
            }
            SplitUiAction::CopyImage(img) => {
                self.copy_color_image_to_clipboard(&img);
                true
            }
            SplitUiAction::ToggleMarkdownTask {
                gid,
                bid,
                doc_version,
                marker_byte_offset,
                marker_byte_len,
                currently_checked,
            } => {
                self.toggle_markdown_task_checkbox(
                    gid,
                    bid,
                    doc_version,
                    marker_byte_offset,
                    marker_byte_len,
                    currently_checked,
                );
                true
            }
            SplitUiAction::JumpEditorToLine { gid, bid, line } => {
                self.jump_markdown_editor_to_line(gid, bid, line);
                true
            }
            SplitUiAction::ActivateMarkdownLink { gid, bid, raw_dest } => {
                self.activate_markdown_link(gid, bid, &raw_dest);
                true
            }
            SplitUiAction::DispatchActions(acts) => {
                let any = !acts.is_empty();
                dispatched.extend(acts);
                any
            }
        }
    }

    pub(super) fn toggle_markdown_task_checkbox(
        &mut self,
        gid: u64,
        bid: BufferId,
        expected_version: u64,
        marker_byte_offset: usize,
        marker_byte_len: usize,
        currently_checked: bool,
    ) {
        let originating_carets = self
            .workspace
            .splits
            .find_group(gid)
            .and_then(|g| g.active_tab())
            .filter(|t| t.buffer_id() == Some(bid))
            .map(|t| t.view.carets.clone())
            .or_else(|| {
                self.workspace
                    .splits
                    .find_group(self.workspace.active_group_id)
                    .and_then(|g| g.active_tab())
                    .filter(|t| t.buffer_id() == Some(bid))
                    .map(|t| t.view.carets.clone())
            })
            .unwrap_or_else(|| CaretSet::single(0));

        let Some(edited_loc) = self.workspace.vfs.get_mut(bid).and_then(|buf| {
            if buf.read_only || buf.is_binary {
                return None;
            }
            let (start_byte, end_byte, replacement) = compute_task_checkbox_toggle_in_rope(
                &buf.rope,
                expected_version,
                buf.version,
                marker_byte_offset,
                marker_byte_len,
                currently_checked,
            )?;
            if start_byte >= end_byte || end_byte > buf.rope.len_bytes() {
                return None;
            }
            let start_char = buf.rope.byte_to_char(start_byte);
            let end_char = buf.rope.byte_to_char(end_byte);
            if start_char >= end_char || end_char > buf.rope.len_chars() {
                return None;
            }
            let removed = buf.rope.slice(start_char..end_char).to_string();
            let mut before_carets = originating_carets;
            before_carets.clamp(buf.len_chars());
            let after_carets = before_carets.clone();
            buf.apply_transaction(
                vec![TextEdit {
                    start: start_char,
                    removed,
                    inserted: replacement.to_owned(),
                }],
                before_carets,
                after_carets,
                UndoGroupKind::Atomic,
            );
            Some(buf.path.as_ref().map(|p| {
                let (l, c) = buf.char_to_line_col(start_char);
                (p.clone(), l, c)
            }))
        }) else {
            return;
        };
        if let Some((p, l, c)) = edited_loc {
            self.workspace.nav_history.record_edit(p, l, c);
        }
    }

    pub(super) fn jump_markdown_editor_to_line(&mut self, gid: u64, bid: BufferId, line: usize) {
        self.workspace.active_group_id = gid;
        self.panels.focus = FocusTarget::Editor;
        let Some((clamped_line, pos)) = self.workspace.vfs.get(bid).map(|buf| {
            let max_l = buf.len_lines().saturating_sub(1);
            let target = line.min(max_l);
            (target, buf.line_col_to_char(target, 0))
        }) else {
            return;
        };
        let lh = editor_line_height(&self.cfg);
        if let Some(group) = self.workspace.splits.find_group_mut(gid) {
            if let Some(tab) = group.active_tab_mut() {
                if tab.buffer_id() == Some(bid) {
                    if tab.view.markdown_view.mode == MarkdownViewMode::Preview {
                        tab.view.markdown_view.set_mode(MarkdownViewMode::Split);
                    }
                    let col_mode = tab.view.carets.column_mode;
                    tab.view.carets = CaretSet::from_carets(vec![Caret::point(pos)], 0, col_mode);
                    tab.view.scroll_to_line(clamped_line, lh);
                    tab.view.markdown_view.last_synced_editor_scroll_y = tab.view.scroll_y;
                    tab.view.markdown_view.pending_initial_sync_from_editor = false;
                }
            }
        }
    }

    pub(super) fn activate_markdown_link(&mut self, gid: u64, bid: BufferId, raw_dest: &str) {
        let base_dir = self.effective_markdown_base_dir(bid);
        match classify_markdown_link(
            raw_dest,
            base_dir.as_deref(),
            self.workspace.project_root.as_deref(),
        ) {
            MarkdownLinkTarget::Noop => {}
            MarkdownLinkTarget::Anchor(slug) => {
                let heading_line = self
                    .syntax
                    .markdown_cache
                    .get(&bid)
                    .and_then(|(_, doc)| doc.resolve_heading_slug(&slug).map(|(_, l)| l));
                let lh = editor_line_height(&self.cfg);
                if let Some(group) = self.workspace.splits.find_group_mut(gid) {
                    if let Some(tab) = group.active_tab_mut() {
                        if tab.buffer_id() == Some(bid) {
                            tab.view.markdown_view.pending_anchor_slug = Some(slug.clone());
                            tab.view.markdown_view.pending_initial_sync_from_editor = false;
                            if let Some(line) = heading_line {
                                if tab.view.markdown_view.mode == MarkdownViewMode::Split
                                    && tab.view.markdown_view.sync_scroll
                                {
                                    tab.view.scroll_to_line(line, lh);
                                    tab.view.markdown_view.last_synced_editor_scroll_y =
                                        tab.view.scroll_y;
                                }
                            }
                        }
                    }
                }
                if heading_line.is_none() {
                    self.runtime.status_msg = format!("Heading anchor not found: #{slug}");
                }
            }
            MarkdownLinkTarget::ExternalUrl(url) => match inspect_external_url(&url) {
                Ok(sanitized) => {
                    self.modals.close_transient_popups();
                    self.modals.pending_external_url = Some(sanitized.url);
                }
                Err(reason) => {
                    self.runtime.status_msg = format!("Blocked invalid external link: {reason}");
                }
            },
            MarkdownLinkTarget::WorkspaceFile {
                path,
                line,
                col,
                heading_slug,
            } => {
                if path.is_file() {
                    if let Some(opened_bid) = self.open_file_at_inner(&path, line, col, true, false)
                    {
                        if line.is_none() {
                            if let Some(slug) = heading_slug {
                                let b_dir = self.effective_markdown_base_dir(opened_bid);
                                let target_line =
                                    self.workspace.vfs.get(opened_bid).and_then(|b| {
                                        let parsed = parse_markdown_rope(
                                            &b.rope,
                                            b_dir.as_deref(),
                                            self.workspace.project_root.as_deref(),
                                        );
                                        parsed.resolve_heading_slug(&slug).map(|(_, l)| l)
                                    });
                                if let Some(l) = target_line {
                                    let lh = editor_line_height(&self.cfg);
                                    if let Some(pos) = self
                                        .workspace
                                        .vfs
                                        .get(opened_bid)
                                        .map(|b| b.line_col_to_char(l, 0))
                                    {
                                        if let Some(tab) = self
                                            .workspace
                                            .splits
                                            .find_group_mut(self.workspace.active_group_id)
                                            .and_then(|g| g.active_tab_mut())
                                        {
                                            if tab.buffer_id() == Some(opened_bid) {
                                                let col_mode = tab.view.carets.column_mode;
                                                tab.view.carets = CaretSet::from_carets(
                                                    vec![Caret::point(pos)],
                                                    0,
                                                    col_mode,
                                                );
                                                tab.view.scroll_to_line(l, lh);
                                                tab.view.markdown_view.pending_anchor_slug =
                                                    Some(slug);
                                                tab.view
                                                    .markdown_view
                                                    .pending_initial_sync_from_editor = false;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else if path.is_dir() {
                    self.runtime.status_msg =
                        format!("Linked path is a directory: {}", path.display());
                } else {
                    self.runtime.status_msg = format!("Linked file not found: {}", path.display());
                }
            }
            MarkdownLinkTarget::UnsupportedScheme(scheme) => {
                self.runtime.status_msg = format!("Blocked unsupported link scheme: {scheme}:");
            }
        }
    }

    pub(super) fn export_filtered_lines_to_new_tab(
        &mut self,
        src_bid: BufferId,
        visible_lines: &[usize],
    ) {
        if visible_lines.is_empty() {
            self.runtime.status_msg = "No active filter results to export".into();
            return;
        }
        let Some((src_title, exported, line_ending, encoding, indent_style, exported_count)) =
            self.workspace.vfs.get(src_bid).map(|buf| {
                let total = buf.len_lines();
                let mut out = String::with_capacity(visible_lines.len().saturating_mul(64));
                let mut count = 0usize;
                for &line_idx in visible_lines {
                    if line_idx >= total {
                        continue;
                    }
                    if count > 0 {
                        out.push('\n');
                    }
                    let line = buf.line_cow_no_nl(line_idx);
                    out.push_str(&line);
                    count += 1;
                }
                (
                    buf.title.clone(),
                    out,
                    buf.line_ending,
                    buf.encoding,
                    buf.indent_style,
                    count,
                )
            })
        else {
            return;
        };

        if exported_count == 0 {
            self.runtime.status_msg = "No active filter results to export".into();
            return;
        }

        let src_path = Path::new(&src_title);
        let new_title = match (
            src_path.file_stem().and_then(|s| s.to_str()),
            src_path.extension().and_then(|e| e.to_str()),
        ) {
            (Some(stem), Some(ext)) if !stem.is_empty() && !ext.is_empty() => {
                format!("{stem} (filtered).{ext}")
            }
            _ => format!("{src_title} (filtered).txt"),
        };

        let new_bid = self
            .workspace
            .vfs
            .new_untitled(new_title.clone(), &exported);
        if let Some(new_buf) = self.workspace.vfs.get_mut(new_bid) {
            new_buf.line_ending = line_ending;
            new_buf.encoding = encoding;
            new_buf.indent_style = indent_style;
        }
        self.open_buffer_in_active_group(new_bid);
        self.runtime.status_msg =
            format!("Exported {exported_count} filtered lines to {new_title}");
    }
}

pub(super) struct BufferHunkActionInfo {
    pub(super) path: PathBuf,
    pub(super) text: String,
    pub(super) dirty_bytes: Option<Vec<u8>>,
}

pub(super) fn buffer_hunk_action_info(
    b: &TextBuffer,
) -> Result<Option<BufferHunkActionInfo>, String> {
    let Some(path) = b.path.clone() else {
        return Ok(None);
    };
    let text = b.text();
    let dirty_bytes = if b.is_dirty() {
        let loss = b.encoding.find_unrepresentable_chars(&text, 5);
        if !loss.is_lossless() {
            return Err(format!(
                "Cannot stage/unstage hunk in {} as {}: {}",
                b.title,
                b.encoding.label(),
                loss.summary()
            ));
        }
        let with_eol = match b.line_ending {
            crag_core::LineEnding::Lf => text.clone(),
            crag_core::LineEnding::CrLf => text.replace('\n', "\r\n"),
            crag_core::LineEnding::Cr => text.replace('\n', "\r"),
        };
        Some(b.encoding.encode_with_bom(&with_eol, b.utf16_bom))
    } else {
        None
    };
    Ok(Some(BufferHunkActionInfo {
        path,
        text,
        dirty_bytes,
    }))
}
