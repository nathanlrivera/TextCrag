//! View toggles, zoom, split/tab management, code & history navigation,
//! tool-window focus/toggle, and popup command handlers.

use super::CodeNavTarget;
use crate::app::{FocusTarget, TextCragApp};
use crate::popups::search_all::SearchAllTab;
use crate::popups::settings_dialog::SettingsSection;
use crate::widgets::stripe::ToolWindowId;
use crate::widgets::tabs_and_splits::TabKind;
use crag_core::ActionId;
use std::collections::HashMap;

impl TextCragApp {
    pub(super) fn execute_view_nav_action(&mut self, action: ActionId) {
        match action {
            // ── Tabs & splits ───────────────────────────────────────────────
            ActionId::NextTab => {
                self.workspace.tab_tick += 1;
                let tick = self.workspace.tab_tick;
                if let Some(g) = self
                    .workspace
                    .splits
                    .find_group_mut(self.workspace.active_group_id)
                {
                    if !g.tabs.is_empty() {
                        g.active_index = (g.active_index + 1) % g.tabs.len();
                        g.tabs[g.active_index].last_used_tick = tick;
                    }
                }
            }
            ActionId::PrevTab => {
                self.workspace.tab_tick += 1;
                let tick = self.workspace.tab_tick;
                if let Some(g) = self
                    .workspace
                    .splits
                    .find_group_mut(self.workspace.active_group_id)
                {
                    if !g.tabs.is_empty() {
                        g.active_index = (g.active_index + g.tabs.len() - 1) % g.tabs.len();
                        g.tabs[g.active_index].last_used_tick = tick;
                    }
                }
            }
            ActionId::CloseTab => {
                let target = self
                    .workspace
                    .splits
                    .find_group(self.workspace.active_group_id)
                    .filter(|g| !g.tabs.is_empty())
                    .map(|g| g.active_index);
                if let Some(idx) = target {
                    self.request_close_tab(self.workspace.active_group_id, idx);
                }
            }
            ActionId::CloseOtherTabs => {
                let indices: Vec<usize> = self
                    .workspace
                    .splits
                    .find_group(self.workspace.active_group_id)
                    .map_or_default(|g| {
                        g.tabs
                            .iter()
                            .enumerate()
                            .filter(|&(i, _)| i != g.active_index)
                            .map(|(i, _)| i)
                            .collect()
                    });
                self.request_close_multiple(self.workspace.active_group_id, indices);
            }
            ActionId::CloseTabsToRight => {
                let active_idx = self
                    .workspace
                    .splits
                    .find_group(self.workspace.active_group_id)
                    .map(|g| g.active_index);
                if let Some(idx) = active_idx {
                    self.close_tabs_on_side(self.workspace.active_group_id, idx, true);
                }
            }
            ActionId::CloseTabsToLeft => {
                let active_idx = self
                    .workspace
                    .splits
                    .find_group(self.workspace.active_group_id)
                    .map(|g| g.active_index);
                if let Some(idx) = active_idx {
                    self.close_tabs_on_side(self.workspace.active_group_id, idx, false);
                }
            }
            ActionId::CloseAllTabs => {
                let indices: Vec<usize> = self
                    .workspace
                    .splits
                    .find_group(self.workspace.active_group_id)
                    .map_or_default(|g| (0..g.tabs.len()).collect());
                self.request_close_multiple(self.workspace.active_group_id, indices);
            }
            ActionId::CloseUnmodifiedTabs => {
                let mut closed_entries = Vec::new();
                if let Some(g) = self
                    .workspace
                    .splits
                    .find_group_mut(self.workspace.active_group_id)
                {
                    let pre_heads: HashMap<TabKind, usize> = g
                        .tabs
                        .iter()
                        .map(|t| (t.kind, t.view.carets.primary().head))
                        .collect();
                    let closed = g.close_unmodified(
                        &self.workspace.vfs,
                        &self.diff_merge.diff_tabs,
                        &self.diff_merge.merge_tabs,
                    );
                    for kind in closed {
                        closed_entries.push((kind, pre_heads.get(&kind).copied()));
                    }
                }
                for (kind, head) in closed_entries {
                    self.record_closed_tab_kind(kind, head);
                }
                self.gc_unused_diff_tabs();
                self.gc_unused_merge_tabs();
                self.gc_unused_buffers();
            }
            ActionId::ReopenClosedTab => {
                if let Some(p) = self.workspace.vfs.pop_closed_tab() {
                    let lc = self
                        .workspace
                        .closed_tab_carets
                        .remove(&crag_core::canonicalize_loose(&p));
                    self.open_file_at(&p, lc.map(|(l, _)| l), lc.map(|(_, c)| c));
                }
            }
            ActionId::SplitRight => self.do_split(true),
            ActionId::SplitDown => self.do_split(false),
            ActionId::Unsplit => {
                let target = self.workspace.active_group_id;
                let survivor_gid = self.workspace.splits.sibling_group_id(target);
                let mut preserved_dirty_tabs = Vec::new();
                let mut preserved_active_kind: Option<TabKind> = None;
                if let Some(g) = self.workspace.splits.find_group(target) {
                    let active_kind = g.active_tab().map(|t| t.kind);
                    for tab in &g.tabs {
                        let is_exclusive_dirty = match tab.kind {
                            TabKind::Buffer(bid) => {
                                self.workspace.splits.count_tabs_for_buffer(bid) <= 1
                                    && self
                                        .workspace
                                        .vfs
                                        .get(bid)
                                        .is_some_and(|b| b.is_dirty() && !b.is_binary)
                            }
                            TabKind::Diff(did) => {
                                self.workspace.splits.count_tabs_for_kind(tab.kind) <= 1
                                    && self.diff_merge.diff_tabs.get(&did).is_some_and(
                                        crate::popups::diff_and_merge::DiffTabState::is_dirty,
                                    )
                            }
                            TabKind::Merge(mid) => {
                                self.workspace.splits.count_tabs_for_kind(tab.kind) <= 1
                                    && self.diff_merge.merge_tabs.get(&mid).is_some_and(
                                        crate::popups::diff_and_merge::MergeTabState::is_dirty,
                                    )
                            }
                        };
                        if is_exclusive_dirty {
                            if active_kind == Some(tab.kind) {
                                preserved_active_kind = Some(tab.kind);
                            }
                            preserved_dirty_tabs.push(tab.clone());
                        }
                    }
                }
                if self.workspace.splits.unsplit_group(target) {
                    let mut ids = Vec::new();
                    self.workspace.splits.group_ids(&mut ids);
                    let dest_gid = survivor_gid
                        .filter(|id| ids.contains(id))
                        .or_else(|| ids.first().copied());
                    if let Some(dest) = dest_gid {
                        self.workspace.active_group_id = dest;
                        if !preserved_dirty_tabs.is_empty() {
                            self.workspace.tab_tick += 1;
                            let tick = self.workspace.tab_tick;
                            if let Some(g) = self.workspace.splits.find_group_mut(dest) {
                                let mut focus_idx = None;
                                for mut tab in preserved_dirty_tabs {
                                    tab.last_used_tick = tick;
                                    let kind = tab.kind;
                                    if let Some(pos) = g.tabs.iter().position(|t| t.kind == kind) {
                                        if preserved_active_kind == Some(kind) {
                                            focus_idx = Some(pos);
                                        }
                                    } else {
                                        g.tabs.push(tab);
                                        if preserved_active_kind == Some(kind) {
                                            focus_idx = Some(g.tabs.len() - 1);
                                        }
                                    }
                                }
                                if let Some(idx) = focus_idx {
                                    g.active_index = idx;
                                }
                            }
                        }
                    }
                    self.gc_unused_diff_tabs();
                    self.gc_unused_merge_tabs();
                    self.gc_unused_buffers();
                }
            }
            ActionId::FocusNextSplit => {
                let mut ids = Vec::new();
                self.workspace.splits.group_ids(&mut ids);
                if let Some(pos) = ids
                    .iter()
                    .position(|&id| id == self.workspace.active_group_id)
                {
                    self.workspace.active_group_id = ids[(pos + 1) % ids.len()];
                }
            }

            // ── Navigation & popups ─────────────────────────────────────────
            ActionId::SearchAll => {
                if !self.modals.search_all.open {
                    self.close_transient_popups();
                }
                self.modals.search_all.open_with(SearchAllTab::All);
            }
            ActionId::CommandPalette => {
                if !self.modals.search_all.open {
                    self.close_transient_popups();
                }
                self.modals.search_all.open_with(SearchAllTab::Actions);
            }
            ActionId::GotoFile => {
                if !self.modals.search_all.open {
                    self.close_transient_popups();
                }
                self.modals.search_all.open_with(SearchAllTab::Files);
            }
            ActionId::GotoLine => {
                self.ensure_active_code_editor_visible();
                if self.is_active_buffer_pure_image_preview() {
                    return;
                }
                let mut lc = (1, 1);
                self.with_active_editor(|buf, tab, _, _| {
                    let (l, c) = buf.char_to_line_col(tab.view.carets.primary().head);
                    lc = (l + 1, c + 1);
                });
                if !self.modals.search_all.open {
                    self.close_transient_popups();
                }
                self.modals.search_all.open_goto_line(lc.0, lc.1);
            }
            ActionId::NavigateBack => {
                if let Some(loc) = self.workspace.nav_history.back() {
                    let _ = self.open_file_at_inner(
                        &loc.path,
                        Some(loc.line),
                        Some(loc.col),
                        false,
                        false,
                    );
                }
            }
            ActionId::NavigateForward => {
                if let Some(loc) = self.workspace.nav_history.forward() {
                    let _ = self.open_file_at_inner(
                        &loc.path,
                        Some(loc.line),
                        Some(loc.col),
                        false,
                        false,
                    );
                }
            }
            ActionId::LastEditLocation => {
                if let Some(loc) = self.workspace.nav_history.last_edit_location() {
                    self.open_file_at(&loc.path, Some(loc.line), Some(loc.col));
                }
            }
            ActionId::RevealInProject => {
                let target = self
                    .active_buffer_id()
                    .and_then(|bid| self.workspace.vfs.get(bid))
                    .and_then(|b| b.path.clone());
                if let Some(path) = target {
                    self.reveal_path_in_project_tree(&path);
                } else {
                    self.runtime.status_msg = "Active tab has no file on disk to reveal".into();
                }
            }
            ActionId::MoveToMatchingBrace => {
                self.navigate_code_structure(CodeNavTarget::MatchingBrace);
            }
            ActionId::MoveToCodeBlockStart => {
                self.navigate_code_structure(CodeNavTarget::BlockStart);
            }
            ActionId::MoveToCodeBlockEnd => {
                self.navigate_code_structure(CodeNavTarget::BlockEnd);
            }
            ActionId::Settings => {
                self.close_transient_popups();
                self.modals.settings_dialog.open = true;
            }
            ActionId::OpenKeymapReference => {
                self.close_transient_popups();
                self.modals.settings_dialog.section = SettingsSection::Keymap;
                self.modals.settings_dialog.open = true;
            }
            ActionId::AboutTextCrag => {
                self.close_transient_popups();
                self.modals.about_dialog.open = true;
            }

            // ── Tool windows, view toggles & zoom ───────────────────────────
            ActionId::ToggleProjectPanel => self.toggle_tool_window(ToolWindowId::Project),
            ActionId::ToggleFindPanel => self.toggle_tool_window(ToolWindowId::Find),
            ActionId::ToggleGitPanel => self.toggle_tool_window(ToolWindowId::GitLog),
            ActionId::ToggleCommitPanel => self.toggle_tool_window(ToolWindowId::Commit),
            ActionId::FocusEditor => {
                self.panels.focus = FocusTarget::Editor;
            }
            ActionId::ToggleAutoSave => {
                let on = !(self.cfg.auto_save_on_focus_loss || self.cfg.auto_save_idle_enabled);
                self.cfg.auto_save_on_focus_loss = on;
                self.cfg.auto_save_idle_enabled = on;
                if !on {
                    self.runtime.deferred_tail_autosave.clear();
                }
                self.save_config();
            }
            ActionId::ToggleShowWhitespaces => {
                self.cfg.show_whitespaces = !self.cfg.show_whitespaces;
                self.save_config();
            }
            ActionId::ToggleSoftWrap => {
                self.cfg.soft_wrap = !self.cfg.soft_wrap;
                self.save_config();
            }
            ActionId::ToggleIndentGuides => {
                self.cfg.show_indent_guides = !self.cfg.show_indent_guides;
                self.save_config();
            }
            ActionId::ToggleNavigationBar => {
                self.cfg.show_navigation_bar = !self.cfg.show_navigation_bar;
                self.save_config();
            }
            ActionId::ToggleFollowTail => {
                if let Some(bid) = self.active_buffer_id() {
                    self.toggle_follow_tail_for_buffer(bid);
                }
            }
            ActionId::ToggleMarkdownPreview => {
                let is_md = self
                    .active_buffer_id()
                    .is_some_and(|bid| self.is_buffer_markdown_preview_eligible(bid));
                if !is_md {
                    self.runtime.status_msg =
                        "Markdown preview is only available for Markdown files".into();
                } else if let Some(tab) = self
                    .workspace
                    .splits
                    .find_group_mut(self.workspace.active_group_id)
                    .and_then(|g| g.active_tab_mut())
                {
                    let next = tab.view.markdown_view.toggle_mode();
                    if next != crate::widgets::markdown_preview::MarkdownViewMode::Code
                        && tab.view.markdown_view.sync_scroll
                    {
                        tab.view.markdown_view.pending_initial_sync_from_editor = true;
                    }
                    self.runtime.status_msg = match next {
                        crate::widgets::markdown_preview::MarkdownViewMode::Code => {
                            "Markdown Preview: Off (Code)".into()
                        }
                        crate::widgets::markdown_preview::MarkdownViewMode::Split => {
                            "Markdown Preview: Split".into()
                        }
                        crate::widgets::markdown_preview::MarkdownViewMode::Preview => {
                            "Markdown Preview: Preview".into()
                        }
                    };
                }
            }
            ActionId::ToggleActiveFileReadOnly => {
                if let Some(bid) = self.active_buffer_id() {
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
                }
            }
            ActionId::ToggleStatusBar => {
                self.cfg.show_status_bar = !self.cfg.show_status_bar;
                self.save_config();
            }
            ActionId::ToggleLineNumbers => {
                self.cfg.show_line_numbers = !self.cfg.show_line_numbers;
                self.save_config();
            }
            ActionId::ZoomInUi => {
                self.cfg.ui_font_size = (self.cfg.ui_font_size + 1.0).min(24.0);
                self.save_config();
                self.runtime.status_msg = format!("UI Font Size: {:.0} px", self.cfg.ui_font_size);
            }
            ActionId::ZoomOutUi => {
                self.cfg.ui_font_size = (self.cfg.ui_font_size - 1.0).max(11.0);
                self.save_config();
                self.runtime.status_msg = format!("UI Font Size: {:.0} px", self.cfg.ui_font_size);
            }
            ActionId::ResetUiZoom => {
                self.cfg.ui_font_size = 14.0;
                self.save_config();
                self.runtime.status_msg = "Reset UI Font Size to 14 px".into();
            }
            _ => {}
        }
    }
}
