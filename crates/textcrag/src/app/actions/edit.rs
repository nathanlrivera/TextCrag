//! Editing, clipboard, selection, JSON/line transform, folding, bookmark,
//! and find/replace command handlers plus multi-file replace execution.

use super::{format_multi_file_replace_status, line_comment_prefix_for_buffer, TextViewOp};
use crate::app::TextCragApp;
use crate::widgets::editor_viewport::{editor_line_height, jump_find_match};
use crag_core::edit_ops::{
    add_next_occurrence, convert_indents_to_spaces, convert_indents_to_tabs, copy_payload,
    cut_payload, delete_duplicate_lines, delete_line, duplicate_line_or_selection,
    enclosing_string_on_line, move_lines, paste_payload_smart, reverse_lines,
    select_all_occurrences, sort_lines_asc, sort_lines_desc, start_new_line, toggle_case,
    toggle_line_comment, unselect_occurrence,
};
use crag_core::{word_range_at, ActionId, BufferId, Caret, CaretSet, ClipboardPayload};
use crag_search::compute_replace_in_files;
use crag_syntax::{
    format_json, json_fold_range_at_byte, json_path_at_byte, minify_json, sort_json_keys_pretty,
    FoldKind, FoldRegion,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

impl TextCragApp {
    pub(super) fn execute_edit_action(&mut self, action: ActionId) {
        match action {
            ActionId::Undo => {
                self.with_active_text_view(TextViewOp::HistoryMutation, |buf, view, _, _| {
                    buf.undo(&mut view.carets);
                });
            }
            ActionId::Redo => {
                self.with_active_text_view(TextViewOp::HistoryMutation, |buf, view, _, _| {
                    buf.redo(&mut view.carets);
                });
            }
            ActionId::Cut => {
                let mut cut_p = None;
                self.with_active_text_view(TextViewOp::BufferEdit, |buf, view, _, _| {
                    cut_p = cut_payload(buf, &mut view.carets);
                });
                if let Some(p) = cut_p {
                    self.sync_clipboard_push(p);
                }
            }
            ActionId::Copy => {
                if let Some(img) = self.active_pure_image_preview_frame() {
                    self.copy_color_image_to_clipboard(&img);
                    return;
                }
                let mut copied = None;
                self.with_active_text_view(TextViewOp::ReadOnly, |buf, view, _, _| {
                    copied = Some(copy_payload(buf, &view.carets));
                });
                if let Some(p) = copied {
                    self.sync_clipboard_push(p);
                }
            }
            ActionId::Paste => {
                if let Some(p) = self.current_clipboard_payload() {
                    self.with_active_text_view(TextViewOp::BufferEdit, |buf, view, _, _| {
                        let head = view.carets.primary().head;
                        let inside_dq = enclosing_string_on_line(buf, head)
                            .is_some_and(|(s, e, q)| q == '"' && head > s && head <= e);
                        paste_payload_smart(buf, &mut view.carets, &p, false, inside_dq);
                    });
                }
            }
            ActionId::CopyPathReference => {
                let path_str = self.active_buffer_id().and_then(|bid| {
                    let buf = self.workspace.vfs.get(bid)?;
                    if let Some(ref p) = buf.path {
                        Some(crag_core::format_copy_relative_path(
                            p,
                            self.workspace.project_root.as_deref(),
                        ))
                    } else {
                        Some(buf.title.clone())
                    }
                });
                if let Some(path_str) = path_str {
                    self.sync_clipboard_push(ClipboardPayload::plain(path_str.clone()));
                    self.runtime.status_msg = format!("Copied path: {path_str}");
                }
            }
            ActionId::CopyAbsolutePath => {
                let target = self.active_buffer_id().and_then(|bid| {
                    let buf = self.workspace.vfs.get(bid)?;
                    buf.path.clone()
                });
                if let Some(p) = target {
                    self.copy_path_to_clipboard(&p, crate::platform_shell::CopyPathKind::Absolute);
                } else if let Some(title) = self
                    .active_buffer_id()
                    .and_then(|bid| self.workspace.vfs.get(bid))
                    .map(|b| b.title.clone())
                {
                    let msg = format!("Copied path: {title}");
                    self.copy_text_to_clipboard(title, msg);
                }
            }
            ActionId::CopyFileName => {
                let info = self.active_buffer_id().and_then(|bid| {
                    let buf = self.workspace.vfs.get(bid)?;
                    Some((buf.path.clone(), buf.title.clone()))
                });
                if let Some((path_opt, title)) = info {
                    if let Some(p) = path_opt {
                        self.copy_path_to_clipboard(
                            &p,
                            crate::platform_shell::CopyPathKind::FileName,
                        );
                    } else {
                        let msg = format!("Copied file name: {title}");
                        self.copy_text_to_clipboard(title, msg);
                    }
                }
            }
            ActionId::CopyPathWithLine => {
                let info = self.active_buffer_id().and_then(|bid| {
                    let buf = self.workspace.vfs.get(bid)?;
                    let p = buf.path.clone()?;
                    let line_1based = self
                        .workspace
                        .splits
                        .find_group(self.workspace.active_group_id)
                        .and_then(|g| g.active_tab())
                        .filter(|t| t.buffer_id() == Some(bid))
                        .map_or(1, |t| {
                            buf.char_to_line_col(t.view.carets.primary().head).0 + 1
                        });
                    Some((p, line_1based))
                });
                if let Some((p, line_1based)) = info {
                    self.copy_path_to_clipboard(
                        &p,
                        crate::platform_shell::CopyPathKind::WithLine(line_1based),
                    );
                }
            }
            ActionId::SelectAll => {
                self.with_active_text_view(TextViewOp::ReadOnly, |buf, view, _, _| {
                    let col_mode = view.carets.column_mode;
                    view.carets = CaretSet::from_carets(
                        vec![Caret::selection(0, buf.len_chars())],
                        0,
                        col_mode,
                    );
                });
            }
            ActionId::DuplicateLineOrSelection => {
                self.with_active_text_view(TextViewOp::BufferEdit, |buf, view, _, _| {
                    duplicate_line_or_selection(buf, &mut view.carets);
                });
            }
            ActionId::DeleteLine => {
                self.with_active_text_view(TextViewOp::BufferEdit, |buf, view, _, _| {
                    delete_line(buf, &mut view.carets);
                });
            }
            ActionId::MoveLineUp => {
                self.with_active_text_view(TextViewOp::BufferEdit, |buf, view, _, _| {
                    move_lines(buf, &mut view.carets, true);
                });
            }
            ActionId::MoveLineDown => {
                self.with_active_text_view(TextViewOp::BufferEdit, |buf, view, _, _| {
                    move_lines(buf, &mut view.carets, false);
                });
            }
            ActionId::StartNewLineBelow => {
                self.with_active_text_view(TextViewOp::BufferEdit, |buf, view, _, _| {
                    start_new_line(buf, &mut view.carets, false);
                });
            }
            ActionId::ToggleCase => {
                self.with_active_text_view(TextViewOp::BufferEdit, |buf, view, _, _| {
                    toggle_case(buf, &mut view.carets);
                });
            }
            ActionId::ToggleLineComment => {
                self.with_active_text_view(TextViewOp::BufferEdit, |buf, view, lang, _| {
                    let prefix =
                        line_comment_prefix_for_buffer(buf.path.as_deref(), &buf.title, lang);
                    toggle_line_comment(buf, &mut view.carets, prefix);
                });
            }
            ActionId::SortLinesAsc => self.with_active_text_editor(|buf, tab, _, _| {
                sort_lines_asc(buf, &mut tab.view.carets);
            }),
            ActionId::SortLinesDesc => self.with_active_text_editor(|buf, tab, _, _| {
                sort_lines_desc(buf, &mut tab.view.carets);
            }),
            ActionId::DeleteDuplicateLines => self.with_active_text_editor(|buf, tab, _, _| {
                delete_duplicate_lines(buf, &mut tab.view.carets);
            }),
            ActionId::ReverseLines => self.with_active_text_editor(|buf, tab, _, _| {
                reverse_lines(buf, &mut tab.view.carets);
            }),
            ActionId::ConvertIndentsToSpaces => self.with_active_text_editor(|buf, tab, _, _| {
                convert_indents_to_spaces(buf, &mut tab.view.carets);
            }),
            ActionId::ConvertIndentsToTabs => self.with_active_text_editor(|buf, tab, _, _| {
                convert_indents_to_tabs(buf, &mut tab.view.carets);
            }),
            ActionId::AddNextOccurrence => self.with_active_text_editor(|buf, tab, _, _| {
                add_next_occurrence(buf, &mut tab.view.carets);
            }),
            ActionId::UnselectOccurrence => self.with_active_text_editor(|_, tab, _, _| {
                unselect_occurrence(&mut tab.view.carets);
            }),
            ActionId::SelectAllOccurrences => self.with_active_text_editor(|buf, tab, _, _| {
                select_all_occurrences(buf, &mut tab.view.carets);
            }),
            ActionId::ToggleColumnSelectionMode => self.with_active_text_editor(|_, tab, _, _| {
                tab.view.carets.column_mode = !tab.view.carets.column_mode;
            }),
            ActionId::CollapseRegion => {
                if self.is_active_buffer_pure_preview() {
                    return;
                }
                if let Some(bid) = self.active_buffer_id() {
                    self.ensure_syntax_fresh(bid);
                    let folds = self
                        .syntax
                        .syntax_cache
                        .get(&bid)
                        .map_or_default(|s| s.folds.clone());
                    self.with_active_editor(|buf, tab, _, _| {
                        let (line, _) = buf.char_to_line_col(tab.view.carets.primary().head);
                        if let Some(f) = folds
                            .iter()
                            .filter(|f| f.start_line <= line && line <= f.end_line)
                            .min_by_key(|f| f.end_line - f.start_line)
                        {
                            tab.view.collapsed_folds.insert(f.start_line);
                        }
                    });
                }
            }
            ActionId::ExpandRegion => {
                if self.is_active_buffer_pure_preview() {
                    return;
                }
                if let Some(bid) = self.active_buffer_id() {
                    self.ensure_syntax_fresh(bid);
                    let folds = self
                        .syntax
                        .syntax_cache
                        .get(&bid)
                        .map_or_default(|s| s.folds.clone());
                    self.with_active_editor(|buf, tab, _, _| {
                        let (line, _) = buf.char_to_line_col(tab.view.carets.primary().head);
                        if !tab.view.collapsed_folds.remove(&line) {
                            if let Some(f) = folds
                                .iter()
                                .filter(|f| {
                                    f.start_line <= line
                                        && line <= f.end_line
                                        && tab.view.collapsed_folds.contains(&f.start_line)
                                })
                                .min_by_key(|f| f.end_line - f.start_line)
                            {
                                tab.view.collapsed_folds.remove(&f.start_line);
                            }
                        }
                    });
                }
            }
            ActionId::CollapseAll => {
                if self.is_active_buffer_pure_preview() {
                    return;
                }
                if let Some(bid) = self.active_buffer_id() {
                    self.ensure_syntax_fresh(bid);
                    let folds = self
                        .syntax
                        .syntax_cache
                        .get(&bid)
                        .map_or_default(|s| s.folds.clone());
                    self.with_active_editor(|_, tab, _, _| {
                        for f in &folds {
                            tab.view.collapsed_folds.insert(f.start_line);
                        }
                    });
                }
            }
            ActionId::ExpandAll => self.with_active_text_editor(|_, tab, _, _| {
                tab.view.collapsed_folds.clear();
            }),
            ActionId::FormatJson => {
                self.run_json_transform_action(
                    "Formatted JSON",
                    "JSON is already formatted",
                    "Current buffer is not valid JSON",
                    format_json,
                );
            }
            ActionId::MinifyJson => {
                self.run_json_transform_action(
                    "Minified JSON",
                    "JSON is already minified",
                    "Current buffer is not valid JSON",
                    |txt, _| minify_json(txt),
                );
            }
            ActionId::SortJsonKeys => {
                self.run_json_transform_action(
                    "Sorted JSON keys alphabetically",
                    "Current buffer is not valid JSON (or already sorted)",
                    "Current buffer is not valid JSON (or already sorted)",
                    sort_json_keys_pretty,
                );
            }
            ActionId::CopyJsonPath => {
                if self.is_active_buffer_pure_preview() {
                    return;
                }
                let mut path_res = None;
                self.with_active_editor(|buf, tab, _, _| {
                    let char_off = tab.view.carets.primary().head.min(buf.rope.len_chars());
                    let byte_off = buf.rope.char_to_byte(char_off);
                    path_res = json_path_at_byte(&buf.text(), byte_off);
                });
                if let Some(path) = path_res {
                    self.sync_clipboard_push(ClipboardPayload::plain(path.clone()));
                    self.runtime.status_msg = format!("Copied JSON path: {path}");
                } else {
                    self.runtime.status_msg = "Current buffer is not valid JSON".into();
                }
            }
            ActionId::FoldJsonAtCaret => {
                if self.is_active_buffer_pure_preview() {
                    return;
                }
                if let Some(bid) = self.active_buffer_id() {
                    self.ensure_syntax_fresh(bid);
                    let snap_folds = self
                        .syntax
                        .syntax_cache
                        .get(&bid)
                        .map_or_default(|s| s.folds.clone());
                    let mut status = None;
                    self.with_active_editor(|buf, tab, _, _| {
                        let char_off = tab.view.carets.primary().head.min(buf.rope.len_chars());
                        let (caret_line, _) = buf.char_to_line_col(char_off);
                        if tab.view.collapsed_folds.remove(&caret_line) {
                            status = Some(format!(
                                "Unfolded JSON container at line {}",
                                caret_line + 1
                            ));
                            return;
                        }
                        let byte_off = buf.rope.char_to_byte(char_off);
                        let Some((start_line, end_line)) =
                            json_fold_range_at_byte(&buf.text(), byte_off)
                        else {
                            status = Some("No foldable JSON container at caret".to_string());
                            return;
                        };
                        if tab.view.collapsed_folds.remove(&start_line) {
                            status = Some(format!(
                                "Unfolded JSON container (lines {}-{})",
                                start_line + 1,
                                end_line + 1
                            ));
                        } else {
                            let has_fold = snap_folds.iter().any(|f| f.start_line == start_line)
                                || tab
                                    .view
                                    .custom_folds
                                    .iter()
                                    .any(|f| f.start_line == start_line);
                            let start_txt = buf.line_cow_no_nl(start_line).into_owned();
                            if !has_fold {
                                let placeholder =
                                    if start_txt.contains('[') && !start_txt.contains('{') {
                                        "[...]".to_string()
                                    } else {
                                        "{...}".to_string()
                                    };
                                tab.view.custom_folds.push(FoldRegion {
                                    start_line,
                                    end_line,
                                    kind: FoldKind::Block,
                                    placeholder,
                                });
                            }
                            tab.view.collapsed_folds.insert(start_line);
                            if caret_line > start_line && caret_line <= end_line {
                                let first_non_ws =
                                    start_txt.chars().take_while(|c| c.is_whitespace()).count();
                                let head_pos = buf.line_col_to_char(start_line, first_non_ws);
                                let col_mode = tab.view.carets.column_mode;
                                tab.view.carets = CaretSet::from_carets(
                                    vec![Caret::point(head_pos)],
                                    0,
                                    col_mode,
                                );
                            }
                            status = Some(format!(
                                "Folded JSON container (lines {}-{})",
                                start_line + 1,
                                end_line + 1
                            ));
                        }
                    });
                    if let Some(msg) = status {
                        self.runtime.status_msg = msg;
                    }
                }
            }
            ActionId::ToggleBookmark => {
                if self.is_active_buffer_pure_preview() {
                    return;
                }
                let mut msg = None;
                self.with_active_editor(|buf, tab, _, _| {
                    let (line, _) = buf.char_to_line_col(tab.view.carets.primary().head);
                    let added = buf.toggle_bookmark(line);
                    msg = Some(if added {
                        format!("Bookmarked line {}", line + 1)
                    } else {
                        format!("Removed bookmark on line {}", line + 1)
                    });
                });
                if let Some(m) = msg {
                    self.runtime.status_msg = m;
                }
            }
            ActionId::NextBookmark | ActionId::PrevBookmark => {
                if self.is_active_buffer_pure_preview() {
                    return;
                }
                let fwd = action == ActionId::NextBookmark;
                let lh = editor_line_height(&self.cfg);
                let mut msg = None;
                let mut visited: Option<(PathBuf, usize)> = None;
                self.with_active_editor(|buf, tab, _, _| {
                    let (cur_line, _) = buf.char_to_line_col(tab.view.carets.primary().head);
                    let target = if fwd {
                        buf.next_bookmark(cur_line)
                    } else {
                        buf.prev_bookmark(cur_line)
                    };
                    if let Some(target_line) = target {
                        let pos = buf.line_col_to_char(target_line, 0);
                        let col_mode = tab.view.carets.column_mode;
                        tab.view.carets =
                            CaretSet::from_carets(vec![Caret::point(pos)], 0, col_mode);
                        tab.view.scroll_to_line(target_line, lh);
                        let count = buf.bookmarks.len();
                        let rank = buf
                            .bookmarks
                            .iter()
                            .position(|&l| l == target_line)
                            .unwrap_or(0);
                        msg = Some(format!(
                            "Bookmark {}/{} (line {})",
                            rank + 1,
                            count,
                            target_line + 1
                        ));
                        if let Some(ref p) = buf.path {
                            visited = Some((p.clone(), target_line));
                        }
                    } else {
                        msg = Some("No bookmarks in current file".into());
                    }
                });
                if let Some((p, line)) = visited {
                    self.workspace.nav_history.record_visit(p, line, 0);
                }
                if let Some(m) = msg {
                    self.runtime.status_msg = m;
                }
            }
            ActionId::ClearBookmarks => {
                if self.is_active_buffer_pure_preview() {
                    return;
                }
                let mut cleared = None;
                self.with_active_editor(|buf, _, _, _| {
                    cleared = Some(buf.clear_bookmarks());
                });
                if let Some(n) = cleared {
                    self.runtime.status_msg = if n == 0 {
                        "No bookmarks in current file".into()
                    } else if n == 1 {
                        "Cleared 1 bookmark".into()
                    } else {
                        format!("Cleared {n} bookmarks")
                    };
                }
            }
            ActionId::FindInFile | ActionId::ReplaceInFile => {
                self.ensure_active_code_editor_visible();
                if self.is_active_buffer_pure_image_preview() {
                    return;
                }
                let replace = action == ActionId::ReplaceInFile;
                let bid_opt = self.active_buffer_id();
                if let Some(bid) = bid_opt {
                    self.ensure_syntax_fresh(bid);
                    let snap = self.syntax.syntax_cache.get(&bid).cloned();
                    self.with_active_editor(|buf, tab, _, _| {
                        tab.view.find_bar.open = true;
                        tab.view.find_bar.replace_mode = replace;
                        tab.view.find_bar.request_focus_query = true;
                        let p = tab.view.carets.primary();
                        if !p.is_empty() {
                            let (s, e) = p.range();
                            let sel = buf.rope.slice(s..e).to_string();
                            if sel.contains('\n') {
                                tab.view.find_bar.opts.in_selection = Some((s, e));
                            } else {
                                tab.view.find_bar.opts.query = sel;
                                tab.view.find_bar.opts.in_selection = None;
                            }
                        } else {
                            tab.view.find_bar.opts.in_selection = None;
                        }
                        tab.view.find_bar.recompute(buf, snap.as_deref());
                    });
                }
            }
            ActionId::FindNext | ActionId::FindPrev => {
                let fwd = action == ActionId::FindNext;
                let lh = editor_line_height(&self.cfg);
                self.with_active_text_editor(|buf, tab, _, _| {
                    jump_find_match(buf, &mut tab.view, fwd, lh);
                });
            }
            ActionId::FindInFiles | ActionId::ReplaceInFiles => {
                let mut init_q = None;
                self.with_active_text_editor(|buf, tab, _, _| {
                    let p = tab.view.carets.primary();
                    if !p.is_empty() {
                        let (s, e) = p.range();
                        init_q = Some(buf.rope.slice(s..e).to_string());
                    } else if let Some((ws, we)) = word_range_at(&buf.rope, p.head) {
                        init_q = Some(buf.rope.slice(ws..we).to_string());
                    }
                });
                let root = self.workspace.project_root.clone();
                self.close_transient_popups();
                self.modals.find_in_files.trigger(
                    action == ActionId::ReplaceInFiles,
                    init_q,
                    root.as_deref(),
                );
            }
            ActionId::ExportFilteredLinesToNewTab => {
                if self.is_active_buffer_pure_preview() {
                    return;
                }
                let mut export_req: Option<(BufferId, Arc<Vec<usize>>)> = None;
                self.with_active_editor(|buf, tab, _, _| {
                    if !tab.view.log_filter.opts.query.is_empty()
                        && tab.view.log_filter.visible_lines.is_none()
                        && !tab.view.log_filter.is_filtering
                    {
                        let prev_async = tab.view.log_filter.async_mode;
                        tab.view.log_filter.async_mode = false;
                        tab.view.log_filter.sync_if_dirty(buf);
                        tab.view.log_filter.async_mode = prev_async;
                    }
                    if let Some(vis) = tab.view.log_filter.visible_lines.clone() {
                        if !vis.is_empty() {
                            export_req = Some((buf.id, vis));
                        }
                    }
                });
                if let Some((bid, vis)) = export_req {
                    self.export_filtered_lines_to_new_tab(bid, &vis);
                } else {
                    self.runtime.status_msg = "No active filter results to export".into();
                }
            }
            _ => {}
        }
    }

    pub(in crate::app) fn execute_multi_file_replace(
        &mut self,
        matches: &[crag_search::FileSearchMatch],
        excluded: &HashSet<usize>,
        opts: &crag_search::SearchOptions,
        replacement: &str,
    ) {
        let open_map: HashMap<PathBuf, String> = self
            .workspace
            .vfs
            .iter()
            .filter(|(bid, _)| self.workspace.splits.contains_buffer(**bid))
            .filter_map(|(_, b)| {
                b.path
                    .as_deref()
                    .map(|p| (crag_core::canonicalize_loose(p), b.text()))
            })
            .collect();
        match compute_replace_in_files(matches, excluded, opts, replacement, &open_map) {
            Ok(outcomes) => {
                let mut replaced_occ = 0usize;
                let mut replaced_files = 0usize;
                let mut unsaved_open_files = 0usize;
                let mut skipped: Vec<String> = Vec::new();
                let auto_save = self.auto_save_enabled();
                let mut carets_map = self.collect_carets_map();
                let mut carets_dirty = false;
                let mut modified_open_bids: Vec<BufferId> = Vec::new();

                for o in outcomes {
                    let display_name = o.path.file_name().map_or_else(
                        || o.path.display().to_string(),
                        |s| s.to_string_lossy().into_owned(),
                    );
                    if o.stale_skipped {
                        skipped.push(format!("{display_name} (modified since search)"));
                        continue;
                    }
                    if o.decode_error_skipped {
                        skipped.push(format!(
                            "{display_name} (invalid {} byte sequence)",
                            o.encoding.label()
                        ));
                        continue;
                    }
                    if o.unrepresentable_skipped {
                        skipped.push(format!(
                            "{display_name} (cannot encode in {})",
                            o.encoding.label()
                        ));
                        continue;
                    }
                    if let Some(bid) = self
                        .workspace
                        .vfs
                        .id_for_path(&o.path)
                        .filter(|&bid| self.workspace.splits.contains_buffer(bid))
                    {
                        let Some((is_binary, read_only, was_dirty, encoding)) = self
                            .workspace
                            .vfs
                            .get(bid)
                            .map(|b| (b.is_binary, b.read_only, b.is_dirty(), b.encoding))
                        else {
                            continue;
                        };
                        if is_binary {
                            skipped.push(format!("{display_name} (binary file)"));
                            continue;
                        }
                        if read_only {
                            skipped.push(format!("{display_name} (read-only)"));
                            continue;
                        }
                        if was_dirty && !auto_save {
                            let mut dummy = CaretSet::single(0);
                            let carets = carets_map.get_mut(&bid).unwrap_or(&mut dummy);
                            let applied = self
                                .workspace
                                .vfs
                                .get_mut(bid)
                                .is_some_and(|buf| buf.replace_all_text(&o.after_text, carets));
                            carets_dirty = true;
                            modified_open_bids.push(bid);
                            if applied {
                                replaced_occ += o.replacements;
                                replaced_files += 1;
                                unsaved_open_files += 1;
                            }
                            continue;
                        }

                        if self.workspace.vfs.has_conflict(bid) {
                            skipped.push(format!("{display_name} (external change conflict)"));
                            continue;
                        }
                        if !encoding
                            .find_unrepresentable_chars(&o.after_text, 1)
                            .is_lossless()
                        {
                            skipped.push(format!(
                                "{display_name} (cannot encode in {})",
                                encoding.label()
                            ));
                            continue;
                        }
                        if std::fs::metadata(&o.path).is_ok_and(|m| m.permissions().readonly()) {
                            skipped.push(format!("{display_name} (read-only on disk)"));
                            continue;
                        }

                        let mut dummy = CaretSet::single(0);
                        let carets = carets_map.get_mut(&bid).unwrap_or(&mut dummy);
                        let save_res = if let Some(buf) = self.workspace.vfs.get_mut(bid) {
                            if buf.replace_all_text(&o.after_text, carets) {
                                match buf.save(
                                    self.cfg.trim_trailing_whitespace,
                                    self.cfg.ensure_final_newline,
                                    carets,
                                ) {
                                    Ok(_) => Some(Ok(())),
                                    Err(err) => {
                                        let _ = buf.undo(carets);
                                        Some(Err(err))
                                    }
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        carets_dirty = true;
                        modified_open_bids.push(bid);
                        match save_res {
                            Some(Ok(())) => {
                                replaced_occ += o.replacements;
                                replaced_files += 1;
                            }
                            Some(Err(err)) => {
                                if crag_core::is_disk_conflict_error(&err) {
                                    self.workspace.vfs.queue_conflict_from_disk(bid);
                                }
                                skipped.push(format!("{display_name} ({err})"));
                            }
                            None => {}
                        }
                    } else {
                        if std::fs::metadata(&o.path).is_ok_and(|m| m.permissions().readonly()) {
                            skipped.push(format!("{display_name} (read-only on disk)"));
                            continue;
                        }
                        if !o
                            .encoding
                            .find_unrepresentable_chars(&o.after_text, 1)
                            .is_lossless()
                        {
                            skipped.push(format!(
                                "{display_name} (cannot encode in {})",
                                o.encoding.label()
                            ));
                            continue;
                        }
                        match crag_core::atomic_write_checked(
                            &o.path,
                            o.disk_snapshot.as_ref(),
                            &o.serialize_after_bytes(),
                        ) {
                            Ok(_) => {
                                if let Some(preview_bid) = self
                                    .workspace
                                    .vfs
                                    .id_for_path(&o.path)
                                    .filter(|&bid| !self.workspace.splits.contains_buffer(bid))
                                {
                                    self.evict_buffer_and_caches(preview_bid);
                                }
                                replaced_occ += o.replacements;
                                replaced_files += 1;
                            }
                            Err(err) => {
                                skipped.push(format!("{display_name} ({err})"));
                            }
                        }
                    }
                }

                if carets_dirty {
                    self.apply_carets_map(&carets_map);
                }
                for bid in modified_open_bids {
                    self.clamp_open_carets_and_invalidate(bid);
                }

                skipped.sort();
                self.refresh_git_state();
                self.runtime.status_msg = format_multi_file_replace_status(
                    replaced_occ,
                    replaced_files,
                    unsaved_open_files,
                    &skipped,
                );
            }
            Err(e) => {
                self.runtime.status_msg = format!("Replace in Files error: {e}");
            }
        }
    }
}
