//! Recursive Editor Splits (`SplitRight`, `SplitDown`, `Unsplit`, `ChangeOrientation`)
//! and Editor Tabs (1.5px active bottom indicator bar, 3px in High Contrast, VCS colors,
//! Pin icon, LRU tab limit eviction, `Alt+Click ×` Close Others, `Middle-Click` Close, Tab Placement `None`..`Top`).

use crate::app::{CachedBufferLanguage, ImageCacheState};
use crate::platform_shell::{reveal_in_os_label, CopyPathKind};
use crate::popups::diff_and_merge::{DiffTabState, MergeTabState};
use crate::theme::{font_ui_medium, ThemePalette};
use crate::widgets::editor_viewport::EditorViewState;
use crate::widgets::icons::{paint_file_icon, paint_icon, paint_image_file_icon, UiIcon};
use crate::widgets::image_viewer::{detect_image_format_from_path, ImageFormatKind};
use crate::widgets::menu_and_bars::{menu_row, menu_separator, menu_submenu};
use crag_core::{BufferId, TextBuffer, WorkspaceVfs};
use crag_syntax::LanguageId;
use crag_vcs::FileVcsStatus;
use egui::{FontId, PointerButton, Pos2, Rect, Sense, Stroke, Ui};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(test)]
thread_local! {
    static TAB_BAR_LINE0_DETECT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn tab_bar_line0_detect_calls() -> usize {
    TAB_BAR_LINE0_DETECT_CALLS.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct DiffTabId(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct MergeTabId(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TabKind {
    Buffer(BufferId),
    Diff(DiffTabId),
    Merge(MergeTabId),
}

#[derive(Debug, Clone)]
pub(crate) struct EditorTab {
    pub(crate) kind: TabKind,
    pub(crate) last_used_tick: u64,
    pub(crate) view: EditorViewState,
}

impl EditorTab {
    pub(crate) fn buffer_id(&self) -> Option<BufferId> {
        match self.kind {
            TabKind::Buffer(id) => Some(id),
            TabKind::Diff(_) | TabKind::Merge(_) => None,
        }
    }

    pub(crate) fn diff_id(&self) -> Option<DiffTabId> {
        match self.kind {
            TabKind::Diff(id) => Some(id),
            TabKind::Buffer(_) | TabKind::Merge(_) => None,
        }
    }

    pub(crate) fn merge_id(&self) -> Option<MergeTabId> {
        match self.kind {
            TabKind::Merge(id) => Some(id),
            TabKind::Buffer(_) | TabKind::Diff(_) => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct TabGroup {
    pub(crate) id: u64,
    pub(crate) tabs: Vec<EditorTab>,
    pub(crate) active_index: usize,
}

impl TabGroup {
    pub(crate) fn new(id: u64) -> Self {
        Self {
            id,
            tabs: Vec::new(),
            active_index: 0,
        }
    }

    pub(crate) fn active_tab(&self) -> Option<&EditorTab> {
        self.tabs.get(self.active_index)
    }

    pub(crate) fn active_tab_mut(&mut self) -> Option<&mut EditorTab> {
        self.tabs.get_mut(self.active_index)
    }

    /// Opens or focuses any [`TabKind`] (buffer, diff, or merge) in this group,
    /// updating `last_used_tick` and enforcing the LRU unmodified tab limit.
    pub(crate) fn open_or_focus_item(
        &mut self,
        target: TabKind,
        tick: u64,
        tab_limit: usize,
        vfs: &WorkspaceVfs,
        diff_tabs: &HashMap<DiffTabId, DiffTabState>,
        merge_tabs: &HashMap<MergeTabId, MergeTabState>,
    ) {
        if let Some(pos) = self.tabs.iter().position(|t| t.kind == target) {
            self.active_index = pos;
            self.tabs[pos].last_used_tick = tick;
            return;
        }
        self.tabs.push(EditorTab {
            kind: target,
            last_used_tick: tick,
            view: EditorViewState::default(),
        });
        self.active_index = self.tabs.len() - 1;
        self.enforce_tab_limit(tab_limit, vfs, diff_tabs, merge_tabs);
    }

    pub(crate) fn open_or_focus(
        &mut self,
        buffer_id: BufferId,
        tick: u64,
        tab_limit: usize,
        vfs: &WorkspaceVfs,
        diff_tabs: &HashMap<DiffTabId, DiffTabState>,
        merge_tabs: &HashMap<MergeTabId, MergeTabState>,
    ) {
        self.open_or_focus_item(
            TabKind::Buffer(buffer_id),
            tick,
            tab_limit,
            vfs,
            diff_tabs,
            merge_tabs,
        );
    }

    pub(crate) fn open_or_focus_diff(
        &mut self,
        diff_id: DiffTabId,
        tick: u64,
        tab_limit: usize,
        vfs: &WorkspaceVfs,
        diff_tabs: &HashMap<DiffTabId, DiffTabState>,
        merge_tabs: &HashMap<MergeTabId, MergeTabState>,
    ) {
        self.open_or_focus_item(
            TabKind::Diff(diff_id),
            tick,
            tab_limit,
            vfs,
            diff_tabs,
            merge_tabs,
        );
    }

    pub(crate) fn open_or_focus_merge(
        &mut self,
        merge_id: MergeTabId,
        tick: u64,
        tab_limit: usize,
        vfs: &WorkspaceVfs,
        diff_tabs: &HashMap<DiffTabId, DiffTabState>,
        merge_tabs: &HashMap<MergeTabId, MergeTabState>,
    ) {
        self.open_or_focus_item(
            TabKind::Merge(merge_id),
            tick,
            tab_limit,
            vfs,
            diff_tabs,
            merge_tabs,
        );
    }

    /// Evicts least-recently-used unmodified tabs when exceeding `tab_limit`.
    pub(crate) fn enforce_tab_limit(
        &mut self,
        tab_limit: usize,
        vfs: &WorkspaceVfs,
        diff_tabs: &HashMap<DiffTabId, DiffTabState>,
        merge_tabs: &HashMap<MergeTabId, MergeTabState>,
    ) {
        let limit = tab_limit.max(1);
        while self.tabs.len() > limit {
            let candidate = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(i, t)| {
                    let clean = match t.kind {
                        TabKind::Buffer(bid) => vfs.get(bid).is_none_or(|b| !b.is_dirty()),
                        TabKind::Diff(did) => diff_tabs.get(&did).is_none_or(|d| !d.is_dirty()),
                        TabKind::Merge(mid) => merge_tabs
                            .get(&mid)
                            .is_none_or(|m| !m.is_dirty() && m.unresolved_count() == 0),
                    };
                    *i != self.active_index && clean
                })
                .min_by_key(|(_, t)| t.last_used_tick)
                .map(|(i, _)| i);
            let Some(rm) = candidate else {
                break;
            };
            self.tabs.remove(rm);
            if self.active_index > rm {
                self.active_index -= 1;
            }
        }
    }

    pub(crate) fn close_index(&mut self, idx: usize) -> Option<TabKind> {
        if idx >= self.tabs.len() {
            return None;
        }
        let removed = self.tabs.remove(idx);
        if idx < self.active_index {
            self.active_index -= 1;
        } else if self.active_index >= self.tabs.len() {
            self.active_index = self.tabs.len().saturating_sub(1);
        }
        Some(removed.kind)
    }

    #[cfg(test)]
    pub(crate) fn close_others(&mut self, keep_idx: usize) -> Vec<TabKind> {
        if keep_idx >= self.tabs.len() {
            return Vec::new();
        }
        let keep_kind = self.tabs[keep_idx].kind;
        let mut closed = Vec::new();
        self.tabs.retain(|t| {
            if t.kind == keep_kind {
                true
            } else {
                closed.push(t.kind);
                false
            }
        });
        self.active_index = self
            .tabs
            .iter()
            .position(|t| t.kind == keep_kind)
            .unwrap_or(0);
        closed
    }

    pub(crate) fn close_unmodified(
        &mut self,
        vfs: &WorkspaceVfs,
        diff_tabs: &HashMap<DiffTabId, DiffTabState>,
        merge_tabs: &HashMap<MergeTabId, MergeTabState>,
    ) -> Vec<TabKind> {
        let prev_active = self.active_tab().map(|t| t.kind);
        let mut closed = Vec::new();
        self.tabs.retain(|t| {
            let dirty = match t.kind {
                TabKind::Buffer(bid) => vfs.get(bid).is_some_and(TextBuffer::is_dirty),
                TabKind::Diff(did) => diff_tabs.get(&did).is_some_and(DiffTabState::is_dirty),
                TabKind::Merge(mid) => merge_tabs
                    .get(&mid)
                    .is_some_and(|m| m.is_dirty() || m.unresolved_count() > 0),
            };
            if dirty {
                true
            } else {
                closed.push(t.kind);
                false
            }
        });
        if let Some(prev_kind) = prev_active {
            if let Some(pos) = self.tabs.iter().position(|t| t.kind == prev_kind) {
                self.active_index = pos;
                return closed;
            }
        }
        if self.active_index >= self.tabs.len() {
            self.active_index = self.tabs.len().saturating_sub(1);
        }
        closed
    }

    /// Reorders the tab at `from` to index `to`, keeping the active tab focused.
    pub(crate) fn move_tab(&mut self, from: usize, to: usize) {
        let len = self.tabs.len();
        if from >= len || len <= 1 {
            return;
        }
        let clamped_to = to.min(len - 1);
        if from == clamped_to {
            return;
        }
        let active_kind = self.active_tab().map(|t| t.kind);
        let tab = self.tabs.remove(from);
        self.tabs.insert(clamped_to, tab);
        if let Some(kind) = active_kind {
            self.active_index = self
                .tabs
                .iter()
                .position(|t| t.kind == kind)
                .unwrap_or(clamped_to);
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum SplitNode {
    Leaf(TabGroup),
    Branch {
        /// `true` = Side-by-side (Split Right), `false` = Top/Bottom (Split Down).
        horizontal: bool,
        ratio: f32,
        left: Box<SplitNode>,
        right: Box<SplitNode>,
    },
}

impl SplitNode {
    pub(crate) fn find_group(&self, group_id: u64) -> Option<&TabGroup> {
        match self {
            SplitNode::Leaf(g) => {
                if g.id == group_id {
                    Some(g)
                } else {
                    None
                }
            }
            SplitNode::Branch { left, right, .. } => left
                .find_group(group_id)
                .or_else(|| right.find_group(group_id)),
        }
    }

    pub(crate) fn find_group_mut(&mut self, group_id: u64) -> Option<&mut TabGroup> {
        match self {
            SplitNode::Leaf(g) => {
                if g.id == group_id {
                    Some(g)
                } else {
                    None
                }
            }
            SplitNode::Branch { left, right, .. } => {
                if let Some(g) = left.find_group_mut(group_id) {
                    Some(g)
                } else {
                    right.find_group_mut(group_id)
                }
            }
        }
    }

    pub(crate) fn group_ids(&self, out: &mut Vec<u64>) {
        match self {
            SplitNode::Leaf(g) => out.push(g.id),
            SplitNode::Branch { left, right, .. } => {
                left.group_ids(out);
                right.group_ids(out);
            }
        }
    }

    pub(crate) fn split_group(
        &mut self,
        target_id: u64,
        new_group_id: u64,
        horizontal: bool,
    ) -> bool {
        match self {
            SplitNode::Leaf(g) if g.id == target_id => {
                let mut new_g = TabGroup::new(new_group_id);
                if let Some(active) = g.active_tab().cloned() {
                    new_g.tabs.push(active);
                    new_g.active_index = 0;
                }
                let left_leaf = SplitNode::Leaf(g.clone());
                let right_leaf = SplitNode::Leaf(new_g);
                *self = SplitNode::Branch {
                    horizontal,
                    ratio: 0.5,
                    left: Box::new(left_leaf),
                    right: Box::new(right_leaf),
                };
                true
            }
            SplitNode::Leaf(_) => false,
            SplitNode::Branch { left, right, .. } => {
                left.split_group(target_id, new_group_id, horizontal)
                    || right.split_group(target_id, new_group_id, horizontal)
            }
        }
    }

    pub(crate) fn first_group_id(&self) -> u64 {
        match self {
            SplitNode::Leaf(g) => g.id,
            SplitNode::Branch { left, .. } => left.first_group_id(),
        }
    }

    pub(crate) fn sibling_group_id(&self, target_id: u64) -> Option<u64> {
        match self {
            SplitNode::Leaf(_) => None,
            SplitNode::Branch { left, right, .. } => {
                if matches!(left.as_ref(), SplitNode::Leaf(g) if g.id == target_id) {
                    return Some(right.first_group_id());
                }
                if matches!(right.as_ref(), SplitNode::Leaf(g) if g.id == target_id) {
                    return Some(left.first_group_id());
                }
                left.sibling_group_id(target_id)
                    .or_else(|| right.sibling_group_id(target_id))
            }
        }
    }

    pub(crate) fn unsplit_group(&mut self, target_id: u64) -> bool {
        match self {
            SplitNode::Leaf(_) => false,
            SplitNode::Branch { left, right, .. } => {
                if matches!(left.as_ref(), SplitNode::Leaf(g) if g.id == target_id) {
                    *self = (**right).clone();
                    return true;
                }
                if matches!(right.as_ref(), SplitNode::Leaf(g) if g.id == target_id) {
                    *self = (**left).clone();
                    return true;
                }
                left.unsplit_group(target_id) || right.unsplit_group(target_id)
            }
        }
    }

    /// Updates a specific split branch's ratio by walking a boolean left(`false`)/right(`true`) path.
    pub(crate) fn set_branch_ratio(&mut self, path: &[bool], new_ratio: f32) {
        match (self, path.split_first()) {
            (SplitNode::Branch { ratio, .. }, None) => {
                *ratio = new_ratio.clamp(0.15, 0.85);
            }
            (SplitNode::Branch { left, right, .. }, Some((&go_right, rest))) => {
                if go_right {
                    right.set_branch_ratio(rest, new_ratio);
                } else {
                    left.set_branch_ratio(rest, new_ratio);
                }
            }
            _ => {}
        }
    }

    fn contains_kind(&self, kind: TabKind) -> bool {
        match self {
            SplitNode::Leaf(g) => g.tabs.iter().any(|t| t.kind == kind),
            SplitNode::Branch { left, right, .. } => {
                left.contains_kind(kind) || right.contains_kind(kind)
            }
        }
    }

    fn find_group_with_kind(&self, kind: TabKind) -> Option<u64> {
        match self {
            SplitNode::Leaf(g) => {
                if g.tabs.iter().any(|t| t.kind == kind) {
                    Some(g.id)
                } else {
                    None
                }
            }
            SplitNode::Branch { left, right, .. } => left
                .find_group_with_kind(kind)
                .or_else(|| right.find_group_with_kind(kind)),
        }
    }

    pub(crate) fn contains_buffer(&self, bid: BufferId) -> bool {
        self.contains_kind(TabKind::Buffer(bid))
    }

    pub(crate) fn count_tabs_for_kind(&self, kind: TabKind) -> usize {
        match self {
            SplitNode::Leaf(g) => g.tabs.iter().filter(|t| t.kind == kind).count(),
            SplitNode::Branch { left, right, .. } => {
                left.count_tabs_for_kind(kind) + right.count_tabs_for_kind(kind)
            }
        }
    }

    pub(crate) fn count_tabs_for_buffer(&self, bid: BufferId) -> usize {
        self.count_tabs_for_kind(TabKind::Buffer(bid))
    }

    pub(crate) fn contains_diff_tab(&self, did: DiffTabId) -> bool {
        self.contains_kind(TabKind::Diff(did))
    }

    pub(crate) fn find_group_with_buffer(&self, bid: BufferId) -> Option<u64> {
        self.find_group_with_kind(TabKind::Buffer(bid))
    }

    pub(crate) fn find_group_with_diff(&self, did: DiffTabId) -> Option<u64> {
        self.find_group_with_kind(TabKind::Diff(did))
    }

    pub(crate) fn contains_merge_tab(&self, mid: MergeTabId) -> bool {
        self.contains_kind(TabKind::Merge(mid))
    }

    pub(crate) fn find_group_with_merge(&self, mid: MergeTabId) -> Option<u64> {
        self.find_group_with_kind(TabKind::Merge(mid))
    }
}

/// Pure horizontal scroll-into-view calculation for the active tab span `[act_min, act_max]`.
pub(crate) fn compute_tab_strip_scroll_offset(
    act_min: f32,
    act_max: f32,
    total_w: f32,
    viewport_w: f32,
    cur_offset: f32,
) -> f32 {
    let vw = viewport_w.max(1.0);
    let max_scroll = (total_w - vw).max(0.0);
    let mut desired = cur_offset.clamp(0.0, max_scroll);
    if act_max > desired + vw {
        desired = (act_max - vw).min(max_scroll);
    }
    if act_min < desired {
        desired = act_min.max(0.0);
    }
    desired
}

/// Resolves the dynamic `CloseTab` shortcut label for tab context menus when a keymap is supplied,
/// returning an empty string rather than a stale hardcoded shortcut when none is available.
pub(crate) fn close_tab_shortcut_label(keymap: Option<&crag_core::KeymapRegistry>) -> String {
    keymap.map_or_default(|km| km.shortcut_label(crag_core::ActionId::CloseTab))
}

/// Platform-appropriate modifier-click hint for closing all other tabs from a tab's `×` button.
pub(crate) fn close_others_click_hint(is_macos: bool) -> &'static str {
    if is_macos {
        "Option+Click ×"
    } else {
        "Alt+Click ×"
    }
}

/// Computes top-corner rounding for an individual tab cell so only tabs flush with the outer
/// top-left or top-right corner of the tab strip inherit the inset card radius.
pub(crate) fn compute_tab_corner_radius(
    tab_rect: Rect,
    strip_rect: Rect,
    is_top_left: bool,
    is_top_right: bool,
    inset_radius: f32,
) -> egui::CornerRadius {
    if inset_radius <= 0.0 {
        return egui::CornerRadius::ZERO;
    }
    let rad = (inset_radius as u8).saturating_sub(1);
    egui::CornerRadius {
        nw: if is_top_left && tab_rect.min.x <= strip_rect.min.x + 1.0 {
            rad
        } else {
            0
        },
        ne: if is_top_right && tab_rect.max.x >= strip_rect.max.x - 1.0 {
            rad
        } else {
            0
        },
        sw: 0,
        se: 0,
    }
}

#[derive(Debug, Default)]
pub(crate) struct TabBarAction {
    pub(crate) activate_tab: Option<usize>,
    pub(crate) close_tab: Option<usize>,
    pub(crate) close_others: Option<usize>,
    pub(crate) close_tabs_to_right: Option<usize>,
    pub(crate) close_tabs_to_left: Option<usize>,
    pub(crate) close_all: bool,
    pub(crate) close_unmodified: bool,
    pub(crate) reopen_closed_tab: bool,
    pub(crate) new_file: bool,
    pub(crate) reorder_tab: Option<(usize, usize)>,
    pub(crate) split_right: bool,
    pub(crate) split_down: bool,
    pub(crate) unsplit: bool,
    pub(crate) copy_path: Option<(usize, CopyPathKind)>,
    pub(crate) reveal_in_project: Option<usize>,
    pub(crate) reveal_in_os: Option<usize>,
    pub(crate) reload_tab: Option<usize>,
    pub(crate) toggle_read_only: Option<usize>,
    pub(crate) compare_file_with_editor: bool,
    pub(crate) compare_with_clipboard: bool,
    pub(crate) git_show_diff: Option<usize>,
    pub(crate) git_show_blame: Option<usize>,
    pub(crate) git_revert_file: Option<usize>,
    pub(crate) show_git_history: Option<usize>,
}

/// Borrowed inputs for rendering an editor tab strip.
pub(crate) struct TabBarContext<'a> {
    pub(crate) group: &'a TabGroup,
    pub(crate) is_active_group: bool,
    pub(crate) is_top_left: bool,
    pub(crate) is_top_right: bool,
    pub(crate) show_dirty_asterisk: bool,
    pub(crate) vfs: &'a WorkspaceVfs,
    pub(crate) image_cache: Option<&'a ImageCacheState>,
    pub(crate) cached_languages: &'a HashMap<BufferId, CachedBufferLanguage>,
    pub(crate) diff_tabs: &'a HashMap<DiffTabId, DiffTabState>,
    pub(crate) merge_tabs: &'a HashMap<MergeTabId, MergeTabState>,
    pub(crate) vcs_statuses: &'a HashMap<PathBuf, FileVcsStatus>,
    pub(crate) project_root: Option<&'a Path>,
    pub(crate) git_workdir: Option<&'a Path>,
    pub(crate) has_splits: bool,
    pub(crate) can_reopen_closed_tab: bool,
    pub(crate) keymap: Option<&'a crag_core::KeymapRegistry>,
    pub(crate) pal: &'a ThemePalette,
}

/// Renders the Editor Tab Strip with a 1.5px active bottom indicator bar (3px in High Contrast).
pub(crate) fn show_tab_bar(ui: &mut Ui, ctx: &TabBarContext<'_>) -> TabBarAction {
    let group = ctx.group;
    let is_active_group = ctx.is_active_group;
    let show_dirty_asterisk = ctx.show_dirty_asterisk;
    let vfs = ctx.vfs;
    let cached_languages = ctx.cached_languages;
    let diff_tabs = ctx.diff_tabs;
    let merge_tabs = ctx.merge_tabs;
    let vcs_statuses = ctx.vcs_statuses;
    let pal = ctx.pal;

    let mut act = TabBarAction::default();
    if group.tabs.is_empty() {
        return act;
    }

    let strip_bg = pal.tab_inactive;

    struct PreparedTab {
        idx: usize,
        is_active: bool,
        is_dirty: bool,
        text_col: egui::Color32,
        tab_lang: Option<LanguageId>,
        image_is_svg: Option<bool>,
        tooltip_opt: Option<String>,
        is_diff_tab: bool,
        has_file_path: bool,
        is_in_project: bool,
        is_read_only: bool,
        vcs_status: FileVcsStatus,
        can_show_git_history: bool,
        galley: Arc<egui::Galley>,
        tab_w: f32,
    }

    egui::Frame::NONE
        .fill(egui::Color32::TRANSPARENT)
        .show(ui, |ui| {
            let strip_r = ui.max_rect();
            if pal.inset_gap <= 0.0 || strip_bg != pal.editor_bg {
                let card_rad = if pal.inset_radius > 0.0 {
                    (pal.inset_radius as u8).saturating_sub(1)
                } else {
                    0
                };
                let strip_corner = egui::CornerRadius {
                    nw: if ctx.is_top_left { card_rad } else { 0 },
                    ne: if ctx.is_top_right { card_rad } else { 0 },
                    sw: 0,
                    se: 0,
                };
                ui.painter().rect_filled(strip_r, strip_corner, strip_bg);
            }
            ui.painter().line_segment(
                [
                    Pos2::new(strip_r.min.x, strip_r.max.y - 0.5),
                    Pos2::new(strip_r.max.x, strip_r.max.y - 0.5),
                ],
                Stroke::new(1.0_f32, pal.border_hairline),
            );

            let icon_sz = pal.m.icon_sz;
            let close_sz = (icon_sz + 2.0).round();
            let tab_h = pal.m.tab_h;
            let font_regular = FontId::proportional(pal.m.font_sm);
            let font_active = font_ui_medium(pal.m.font_sm);
            let mut prepared: Vec<PreparedTab> = Vec::with_capacity(group.tabs.len());
            let mut total_w = 0.0_f32;
            let mut active_x_range: Option<(f32, f32)> = None;
            let mut active_key: Option<(usize, TabKind, u64)> = None;

            for (idx, tab) in group.tabs.iter().enumerate() {
                let is_active = idx == group.active_index;
                let (
                    mut label,
                    is_dirty,
                    text_col,
                    tab_lang,
                    image_is_svg,
                    tooltip_opt,
                    is_diff_tab,
                    has_file_path,
                    is_in_project,
                    is_read_only,
                    vcs_status,
                    can_show_git_history,
                ) =
                    match tab.kind {
                        TabKind::Buffer(bid) => {
                            let Some(buf) = vfs.get(bid) else { continue };
                            let eff_path =
                                buf.path.as_deref().unwrap_or_else(|| Path::new(&buf.title));
                            let image_is_svg = ctx
                                .image_cache
                                .and_then(|ic| ic.detect_buffer_image_format(bid, buf))
                                .or_else(|| detect_image_format_from_path(eff_path))
                                .map(ImageFormatKind::is_svg);
                            let lang = buf
                                .language_override
                                .as_deref()
                                .and_then(LanguageId::from_display_name)
                                .or_else(|| LanguageId::detect_from_path(eff_path))
                                .or_else(|| {
                                    cached_languages
                                        .get(&bid)
                                        .filter(|c| c.matches(buf))
                                        .map(|c| c.language)
                                })
                                .unwrap_or_else(|| {
                                    #[cfg(test)]
                                    TAB_BAR_LINE0_DETECT_CALLS.with(|c| c.set(c.get() + 1));
                                    let first_line = buf.line_cow_no_nl(0);
                                    LanguageId::detect(None, &first_line)
                                });
                            let vcs = buf
                                .path
                                .as_ref()
                                .and_then(|p| vcs_statuses.get(p))
                                .copied()
                                .unwrap_or(FileVcsStatus::Clean);
                            let dirty = show_dirty_asterisk && buf.is_dirty();
                            let col = if vcs != FileVcsStatus::Clean {
                                pal.vcs_color(vcs)
                            } else if is_active && is_active_group {
                                pal.text_bright
                            } else {
                                pal.text_muted
                            };
                            let has_file_path = buf.path.is_some();
                            let is_in_project = ctx
                                .project_root
                                .zip(buf.path.as_deref())
                                .is_some_and(|(root, p)| {
                                    crag_core::is_path_inside_git_workdir(p, root)
                                        || p.starts_with(root)
                                });
                            let can_history = ctx.git_workdir.zip(buf.path.as_deref()).is_some_and(
                                |(workdir, p)| crag_core::is_path_inside_git_workdir(p, workdir),
                            );
                            (
                                buf.title.clone(),
                                dirty,
                                col,
                                Some(lang),
                                image_is_svg,
                                None::<String>,
                                false,
                                has_file_path,
                                is_in_project,
                                buf.read_only,
                                vcs,
                                can_history,
                            )
                        }
                        TabKind::Diff(did) => {
                            let Some(diff) = diff_tabs.get(&did) else {
                                continue;
                            };
                            let dirty = show_dirty_asterisk && diff.is_dirty();
                            let col = if is_active && is_active_group {
                                pal.text_bright
                            } else {
                                pal.text_muted
                            };
                            (
                                diff.tab_title.clone(),
                                dirty,
                                col,
                                None,
                                None,
                                Some(diff.tooltip.clone()),
                                true,
                                false,
                                false,
                                false,
                                FileVcsStatus::Clean,
                                false,
                            )
                        }
                        TabKind::Merge(mid) => {
                            let Some(merge) = merge_tabs.get(&mid) else {
                                continue;
                            };
                            let dirty = show_dirty_asterisk
                                && (merge.is_dirty() || merge.unresolved_count() > 0);
                            let col = if merge.unresolved_count() > 0 {
                                pal.vcs_conflict
                            } else if is_active && is_active_group {
                                pal.text_bright
                            } else {
                                pal.text_muted
                            };
                            (
                                merge.tab_title.clone(),
                                dirty,
                                col,
                                None,
                                None,
                                Some(merge.tooltip.clone()),
                                true,
                                false,
                                false,
                                false,
                                FileVcsStatus::Clean,
                                false,
                            )
                        }
                    };
                if label.is_empty() {
                    label = "Diff".into();
                }
                let font = if is_active {
                    font_active.clone()
                } else {
                    font_regular.clone()
                };
                let galley = ui.painter().layout_no_wrap(label, font, text_col);
                let hc_dot_extra = if pal.is_high_contrast && is_dirty {
                    10.0
                } else {
                    0.0
                };
                let tab_w = (16.0
                    + icon_sz
                    + 8.0
                    + galley.size().x
                    + 12.0
                    + hc_dot_extra
                    + close_sz
                    + 10.0)
                    .max(126.0);
                let x_min = total_w;
                let x_max = total_w + tab_w;
                total_w = x_max;
                if is_active {
                    active_x_range = Some((x_min, x_max));
                    active_key = Some((idx, tab.kind, tab.last_used_tick));
                }
                prepared.push(PreparedTab {
                    idx,
                    is_active,
                    is_dirty,
                    text_col,
                    tab_lang,
                    image_is_svg,
                    tooltip_opt,
                    is_diff_tab,
                    has_file_path,
                    is_in_project,
                    is_read_only,
                    vcs_status,
                    can_show_git_history,
                    galley,
                    tab_w,
                });
            }

            let scroll_salt = ("htabs", group.id);
            let scroll_area_id = ui.make_persistent_id(scroll_salt);
            let last_active_id = egui::Id::unique(("htabs_last_active", group.id));
            let prev_active: Option<(usize, TabKind, u64)> = ui
                .ctx()
                .data(|d| d.get_temp::<Option<(usize, TabKind, u64)>>(last_active_id))
                .flatten();
            let mut override_scroll_x: Option<f32> = None;
            if active_key != prev_active {
                if let Some((act_min, act_max)) = active_x_range {
                    let viewport_w = ui.available_width();
                    let cur_offset = egui::scroll_area::State::load(ui.ctx(), scroll_area_id)
                        .map_or(0.0, |s| s.clamped_offset().x);
                    override_scroll_x = Some(compute_tab_strip_scroll_offset(
                        act_min, act_max, total_w, viewport_w, cur_offset,
                    ));
                }
                ui.ctx()
                    .data_mut(|d| d.insert_temp(last_active_id, active_key));
            }

            let mut scroll_area = egui::ScrollArea::horizontal()
                .id_salt(scroll_salt)
                .animated(false);
            if let Some(ox) = override_scroll_x {
                scroll_area = scroll_area.horizontal_scroll_offset(ox);
            }
            scroll_area.show(ui, |ui| {
                let drag_key = egui::Id::unique(("tab_drag", group.id));
                let mut dragging_idx: Option<usize> = ui.ctx().data(|d| d.get_temp(drag_key));
                let mut tab_rects: Vec<(usize, Rect)> = Vec::with_capacity(prepared.len());

                let tab_count = group.tabs.len();
                let render_tabs = |ui: &mut Ui| {
                    for ptab in prepared {
                        let idx = ptab.idx;
                        let is_active = ptab.is_active;
                        let is_dirty = ptab.is_dirty;
                        let text_col = ptab.text_col;
                        let tab_lang = ptab.tab_lang;
                        let image_is_svg = ptab.image_is_svg;
                        let tooltip_opt = ptab.tooltip_opt;
                        let is_diff_tab = ptab.is_diff_tab;
                        let has_file_path = ptab.has_file_path;
                        let is_in_project = ptab.is_in_project;
                        let is_read_only = ptab.is_read_only;
                        let vcs_status = ptab.vcs_status;
                        let can_show_git_history = ptab.can_show_git_history;
                        let galley = ptab.galley;
                        let tab_w = ptab.tab_w;
                        let (rect, resp) = ui
                            .allocate_exact_size(egui::vec2(tab_w, tab_h), Sense::click_and_drag());
                        tab_rects.push((idx, rect));

                        let close_rect = Rect::from_min_size(
                            Pos2::new(
                                rect.max.x - close_sz - 10.0,
                                rect.center().y - close_sz * 0.5,
                            ),
                            egui::vec2(close_sz, close_sz),
                        );
                        let close_resp = ui.interact(
                            close_rect,
                            ui.scope_id().with(("tab_x", group.id, idx)),
                            Sense::click(),
                        );
                        let tab_hovered = resp.hovered() || close_resp.hovered();

                        let bg = if dragging_idx == Some(idx) {
                            pal.tab_hover
                        } else if is_active {
                            pal.tab_active
                        } else if tab_hovered {
                            pal.tab_hover
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let tab_corner = compute_tab_corner_radius(
                            rect,
                            strip_r,
                            ctx.is_top_left,
                            ctx.is_top_right,
                            pal.inset_radius,
                        );
                        if bg != egui::Color32::TRANSPARENT {
                            ui.painter().rect_filled(rect, tab_corner, bg);
                        }
                        if pal.is_high_contrast {
                            ui.painter().line_segment(
                                [
                                    Pos2::new(rect.max.x - 0.5, rect.min.y),
                                    Pos2::new(rect.max.x - 0.5, rect.max.y),
                                ],
                                Stroke::new(1.0_f32, pal.border_dark),
                            );
                        }

                        // Refined 1.5px Glacier Blue active bottom bar (3px full-width in HighContrast)
                        if is_active {
                            let underline_col = if is_active_group {
                                pal.tab_underline
                            } else {
                                pal.border_control
                            };
                            let (inset_x, bar_h) = if pal.is_high_contrast {
                                (0.0, 3.0)
                            } else {
                                (8.0, 1.5)
                            };
                            let bar_rect = Rect::from_min_max(
                                Pos2::new(rect.min.x + inset_x, rect.max.y - bar_h),
                                Pos2::new(
                                    (rect.max.x - inset_x).max(rect.min.x + inset_x + 4.0),
                                    rect.max.y,
                                ),
                            );
                            ui.painter().rect_filled(
                                bar_rect,
                                egui::CornerRadius::same(1),
                                underline_col,
                            );
                        } else {
                            ui.painter().line_segment(
                                [
                                    Pos2::new(rect.min.x, rect.max.y - 0.5),
                                    Pos2::new(rect.max.x, rect.max.y - 0.5),
                                ],
                                Stroke::new(1.0_f32, pal.border_hairline),
                            );
                        }

                        // Tab icon: DiffArrows for Diff tabs, image or folded-corner filetype icon for Buffer tabs
                        let ic_center =
                            Pos2::new(rect.min.x + 16.0 + icon_sz * 0.5, rect.center().y);
                        if let Some(is_svg) = image_is_svg {
                            paint_image_file_icon(ui.painter(), ic_center, icon_sz, is_svg, pal);
                        } else if let Some(lang) = tab_lang {
                            paint_file_icon(ui.painter(), ic_center, icon_sz, lang, pal);
                        } else {
                            paint_icon(
                                ui.painter(),
                                ic_center,
                                (icon_sz - 1.0).max(13.0),
                                UiIcon::DiffArrows,
                                pal.text_accent,
                            );
                        }

                        let text_x = ic_center.x + icon_sz * 0.5 + 8.0;

                        // Tab title
                        ui.painter().galley(
                            Pos2::new(text_x, (rect.center().y - galley.size().y * 0.5).round()),
                            galley,
                            text_col,
                        );

                        // Close `×` vector button (`Alt+Click ×` closes all OTHER tabs!)
                        // Shows a clean 6px Glacier Blue dirty dot when modified and not hovered,
                        // while keeping `×` permanently visible beside the dirty dot in High Contrast.
                        if close_resp.hovered() {
                            ui.painter().rect_filled(
                                close_rect,
                                egui::CornerRadius::same(4),
                                pal.stripe_hover,
                            );
                        }
                        if pal.is_high_contrast {
                            if is_dirty {
                                ui.painter().circle_filled(
                                    Pos2::new(close_rect.min.x - 6.0, close_rect.center().y),
                                    3.0,
                                    pal.tab_underline,
                                );
                            }
                            let x_col = if close_resp.hovered() || is_active || tab_hovered {
                                pal.text_bright
                            } else {
                                pal.text_primary
                            };
                            paint_icon(
                                ui.painter(),
                                close_rect.center(),
                                (icon_sz - 4.0).max(11.0),
                                UiIcon::Close,
                                x_col,
                            );
                        } else if is_dirty && !tab_hovered {
                            ui.painter()
                                .circle_filled(close_rect.center(), 3.0, pal.tab_underline);
                        } else if tab_hovered || (is_active && !is_dirty) {
                            let x_col = if close_resp.hovered() {
                                pal.text_bright
                            } else if is_active || tab_hovered {
                                pal.text_muted
                            } else {
                                pal.text_muted.gamma_multiply(0.72)
                            };
                            paint_icon(
                                ui.painter(),
                                close_rect.center(),
                                (icon_sz - 4.0).max(11.0),
                                UiIcon::Close,
                                x_col,
                            );
                        }

                        let resp = if let Some(ref tip) = tooltip_opt {
                            resp.on_hover_text(tip)
                        } else {
                            resp
                        };

                        if resp.drag_started_by(PointerButton::Primary) && !close_resp.hovered() {
                            dragging_idx = Some(idx);
                            ui.ctx().data_mut(|d| d.insert_temp(drag_key, idx));
                        }

                        if close_resp.clicked() {
                            if ui.input(|i| i.modifiers.alt) {
                                act.close_others = Some(idx);
                            } else {
                                act.close_tab = Some(idx);
                            }
                        } else if resp.clicked_by(PointerButton::Middle) {
                            act.close_tab = Some(idx);
                        } else if resp.clicked() {
                            act.activate_tab = Some(idx);
                        }

                        // Right-Click Tab Context Menu
                        let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());
                        resp.context_menu(|ui| {
                            if modal_open {
                                ui.close();
                                return;
                            }
                            let close_sc = close_tab_shortcut_label(ctx.keymap);
                            if menu_row(ui, None, "Close", &close_sc, pal) {
                                act.close_tab = Some(idx);
                                ui.close();
                            }
                            if menu_row(
                                ui,
                                None,
                                "Close Other Tabs",
                                close_others_click_hint(cfg!(target_os = "macos")),
                                pal,
                            ) {
                                act.close_others = Some(idx);
                                ui.close();
                            }
                            if menu_row(ui, None, "Close All Tabs", "", pal) {
                                act.close_all = true;
                                ui.close();
                            }
                            if menu_row(ui, None, "Close Saved Tabs", "", pal) {
                                act.close_unmodified = true;
                                ui.close();
                            }
                            if tab_count > 1 || ctx.can_reopen_closed_tab {
                                menu_submenu(ui, "More Tabs", pal, |ui| {
                                    if idx + 1 < tab_count
                                        && menu_row(ui, None, "Close Tabs to the Right", "", pal)
                                    {
                                        act.close_tabs_to_right = Some(idx);
                                        ui.close();
                                    }
                                    if idx > 0
                                        && menu_row(ui, None, "Close Tabs to the Left", "", pal)
                                    {
                                        act.close_tabs_to_left = Some(idx);
                                        ui.close();
                                    }
                                    if ctx.can_reopen_closed_tab {
                                        let reopen_sc = ctx.keymap.map_or_default(|km| {
                                            km.shortcut_label(crag_core::ActionId::ReopenClosedTab)
                                        });
                                        if menu_row(ui, None, "Reopen Closed Tab", &reopen_sc, pal)
                                        {
                                            act.reopen_closed_tab = true;
                                            ui.close();
                                        }
                                    }
                                });
                            }
                            if has_file_path {
                                menu_separator(ui, pal);
                                if menu_row(ui, None, "Copy Path", "", pal) {
                                    act.copy_path = Some((idx, CopyPathKind::Absolute));
                                    ui.close();
                                }
                                if menu_row(ui, None, "Copy Relative Path", "", pal) {
                                    act.copy_path = Some((idx, CopyPathKind::Relative));
                                    ui.close();
                                }
                                menu_submenu(ui, "File", pal, |ui| {
                                    if menu_row(ui, None, "Copy File Name", "", pal) {
                                        act.copy_path = Some((idx, CopyPathKind::FileName));
                                        ui.close();
                                    }
                                    menu_separator(ui, pal);
                                    if is_in_project
                                        && menu_row(ui, None, "Reveal in Project Panel", "", pal)
                                    {
                                        act.reveal_in_project = Some(idx);
                                        ui.close();
                                    }
                                    if menu_row(ui, None, reveal_in_os_label(), "", pal) {
                                        act.reveal_in_os = Some(idx);
                                        ui.close();
                                    }
                                    if !is_diff_tab {
                                        menu_separator(ui, pal);
                                        if menu_row(ui, None, "Reload from Disk", "", pal) {
                                            act.reload_tab = Some(idx);
                                            ui.close();
                                        }
                                        if menu_row(ui, Some(is_read_only), "Read-Only", "", pal) {
                                            act.toggle_read_only = Some(idx);
                                            ui.close();
                                        }
                                    }
                                });
                            }
                            menu_separator(ui, pal);
                            if menu_row(ui, None, "Split Right", "", pal) {
                                act.activate_tab = Some(idx);
                                act.split_right = true;
                                ui.close();
                            }
                            if menu_row(ui, None, "Split Down", "", pal) {
                                act.activate_tab = Some(idx);
                                act.split_down = true;
                                ui.close();
                            }
                            if ctx.has_splits && menu_row(ui, None, "Merge Splits", "", pal) {
                                act.activate_tab = Some(idx);
                                act.unsplit = true;
                                ui.close();
                            }
                            if !is_diff_tab {
                                menu_separator(ui, pal);
                                if menu_row(ui, None, "Compare File with Editor...", "", pal) {
                                    act.activate_tab = Some(idx);
                                    act.compare_file_with_editor = true;
                                    ui.close();
                                }
                                if menu_row(ui, None, "Compare with Clipboard", "", pal) {
                                    act.activate_tab = Some(idx);
                                    act.compare_with_clipboard = true;
                                    ui.close();
                                }
                                if can_show_git_history {
                                    let history_sc = ctx.keymap.map_or_default(|km| {
                                        km.shortcut_label(crag_core::ActionId::GitShowHistory)
                                    });
                                    let has_wt_changes = !matches!(
                                        vcs_status,
                                        FileVcsStatus::Clean | FileVcsStatus::Untracked
                                    );
                                    menu_separator(ui, pal);
                                    if menu_row(ui, None, "Show Git History", &history_sc, pal) {
                                        act.show_git_history = Some(idx);
                                        ui.close();
                                    }
                                    menu_submenu(ui, "Git", pal, |ui| {
                                        if has_wt_changes
                                            && menu_row(ui, None, "Show Git Diff", "", pal)
                                        {
                                            act.git_show_diff = Some(idx);
                                            ui.close();
                                        }
                                        if menu_row(ui, None, "Show Git Blame", "", pal) {
                                            act.git_show_blame = Some(idx);
                                            ui.close();
                                        }
                                        if has_wt_changes
                                            && menu_row(ui, None, "Revert File...", "", pal)
                                        {
                                            act.git_revert_file = Some(idx);
                                            ui.close();
                                        }
                                    });
                                }
                            }
                        });
                    }
                };

                let mut bg_new_file = false;
                let mut bg_reopen_closed_tab = false;
                let mut bg_close_unmodified = false;
                let mut bg_close_all = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    render_tabs(ui);
                    let rem_w = ui.available_width();
                    if rem_w > 4.0 {
                        let (_bg_r, bg_resp) =
                            ui.allocate_exact_size(egui::vec2(rem_w, tab_h), Sense::click());
                        let modal_open = crate::theme::app_modal_open_this_pass(ui.ctx());
                        bg_resp.context_menu(|ui| {
                            if modal_open {
                                ui.close();
                                return;
                            }
                            let new_sc = ctx.keymap.map_or_default(|km| {
                                km.shortcut_label(crag_core::ActionId::NewFile)
                            });
                            if menu_row(ui, None, "New File", &new_sc, pal) {
                                bg_new_file = true;
                                ui.close();
                            }
                            if ctx.can_reopen_closed_tab {
                                let reopen_sc = ctx.keymap.map_or_default(|km| {
                                    km.shortcut_label(crag_core::ActionId::ReopenClosedTab)
                                });
                                if menu_row(ui, None, "Reopen Closed Tab", &reopen_sc, pal) {
                                    bg_reopen_closed_tab = true;
                                    ui.close();
                                }
                            }
                            menu_separator(ui, pal);
                            if menu_row(ui, None, "Close Saved Tabs", "", pal) {
                                bg_close_unmodified = true;
                                ui.close();
                            }
                            if menu_row(ui, None, "Close All Tabs", "", pal) {
                                bg_close_all = true;
                                ui.close();
                            }
                        });
                    }
                });
                if bg_new_file {
                    act.new_file = true;
                }
                if bg_reopen_closed_tab {
                    act.reopen_closed_tab = true;
                }
                if bg_close_unmodified {
                    act.close_unmodified = true;
                }
                if bg_close_all {
                    act.close_all = true;
                }

                // Tab drag-and-drop visual indicator & drop commit
                if let Some(from) = dragging_idx {
                    if from < group.tabs.len() && !tab_rects.is_empty() {
                        let pointer_pos = ui.input(|i| i.pointer.latest_pos());
                        let primary_down = ui.input(|i| i.pointer.primary_down());
                        let mut target = from;
                        let mut indicator: Option<(Pos2, Pos2)> = None;
                        if let Some(pos) = pointer_pos {
                            for &(idx, r) in &tab_rects {
                                if pos.x < r.center().x {
                                    target = if from < idx {
                                        idx.saturating_sub(1)
                                    } else {
                                        idx
                                    };
                                    indicator = Some((
                                        Pos2::new(r.min.x, r.min.y),
                                        Pos2::new(r.min.x, r.max.y),
                                    ));
                                    break;
                                }
                                target = idx;
                                indicator = Some((
                                    Pos2::new(r.max.x, r.min.y),
                                    Pos2::new(r.max.x, r.max.y),
                                ));
                            }
                        }
                        if primary_down {
                            if let Some((a, b)) = indicator {
                                ui.painter()
                                    .line_segment([a, b], Stroke::new(2.0_f32, pal.tab_underline));
                            }
                        } else {
                            ui.ctx().data_mut(|d| d.remove_temp::<usize>(drag_key));
                            if target != from {
                                act.reorder_tab = Some((from, target));
                            }
                        }
                    } else {
                        ui.ctx().data_mut(|d| d.remove_temp::<usize>(drag_key));
                    }
                }
            });
        });

    act
}
