//! Central [`ActionId`] command dispatch broken into cohesive domain submodules
//! (`file`, `edit`, `view_nav`, `git`) plus shared pure helpers.

mod edit;
mod file;
mod git;
mod view_nav;

use super::TextCragApp;
use crate::widgets::tabs_and_splits::{EditorTab, TabKind};
use crag_core::edit_ops::{enclosing_block_bounds_filtered, matching_brace_pos_filtered};
use crag_core::{ActionId, AppConfig, Caret, CaretSet, IndentStyle, TextBuffer};
use crag_syntax::{LanguageId, SyntaxSnapshot};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Resolves the initial directory for file dialogs and directory creation modals:
/// prefers the active file's parent directory, falling back to the open project root.
pub(in crate::app) fn resolve_start_dir(
    active_file_path: Option<&Path>,
    project_root: Option<&Path>,
) -> Option<PathBuf> {
    active_file_path
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .or_else(|| project_root.map(Path::to_path_buf))
}

/// Categorizes commands routed through [`TextCragApp::with_active_text_view`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TextViewOp {
    /// Read-only inspection or selection (`Copy`, `SelectAll`): honors the last-clicked diff pane.
    ReadOnly,
    /// History mutation (`Undo`, `Redo`): targets an editable diff pane without recording a nav edit.
    HistoryMutation,
    /// Buffer edit (`Cut`, `Paste`, line transforms): targets an editable diff pane and records a nav edit.
    BufferEdit,
}

/// Outcome of applying a whole-buffer JSON transform (`FormatJson`, `MinifyJson`, `SortJsonKeys`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) enum JsonTransformOutcome {
    Applied,
    Unchanged,
    Invalid,
    ReadOnly(String),
    Binary(String),
}

/// Applies a pure JSON text transform to `buf` while enforcing binary/read-only guards.
pub(in crate::app) fn apply_json_transform<F>(
    buf: &mut TextBuffer,
    carets: &mut CaretSet,
    transform: F,
) -> JsonTransformOutcome
where
    F: FnOnce(&str, IndentStyle) -> Option<String>,
{
    if buf.is_binary {
        JsonTransformOutcome::Binary(buf.title.clone())
    } else if buf.read_only {
        JsonTransformOutcome::ReadOnly(buf.title.clone())
    } else if let Some(transformed) = transform(&buf.text(), buf.indent_style) {
        if buf.replace_all_text(&transformed, carets) {
            JsonTransformOutcome::Applied
        } else {
            JsonTransformOutcome::Unchanged
        }
    } else {
        JsonTransformOutcome::Invalid
    }
}

/// Formats the status-bar message for a [`JsonTransformOutcome`].
pub(in crate::app) fn format_json_transform_status(
    outcome: &JsonTransformOutcome,
    applied_msg: &'static str,
    unchanged_msg: &'static str,
    invalid_msg: &'static str,
) -> String {
    match outcome {
        JsonTransformOutcome::Applied => applied_msg.into(),
        JsonTransformOutcome::Unchanged => unchanged_msg.into(),
        JsonTransformOutcome::Invalid => invalid_msg.into(),
        JsonTransformOutcome::ReadOnly(title) => format!("{title} is read-only"),
        JsonTransformOutcome::Binary(title) => format!("{title} is a read-only binary preview"),
    }
}

/// Structural code-navigation target sharing syntax-aware comment/string filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum CodeNavTarget {
    MatchingBrace,
    BlockStart,
    BlockEnd,
}

/// Computes the destination character offset for brace or enclosing-block navigation,
/// ignoring delimiter tokens inside comments and string literals when syntax info is available.
pub(in crate::app) fn compute_code_nav_pos(
    buf: &TextBuffer,
    head: usize,
    snap: Option<&SyntaxSnapshot>,
    target: CodeNavTarget,
) -> Option<usize> {
    let is_code = |pos: usize| {
        snap.is_none_or(|sn| {
            let (l, c) = buf.char_to_line_col(pos);
            let tok = sn.token_at(l, c);
            !tok.is_comment() && !tok.is_string()
        })
    };
    match target {
        CodeNavTarget::MatchingBrace => matching_brace_pos_filtered(buf, head, is_code),
        CodeNavTarget::BlockStart => {
            enclosing_block_bounds_filtered(buf, head, is_code).map(|(start, _)| start)
        }
        CodeNavTarget::BlockEnd => {
            enclosing_block_bounds_filtered(buf, head, is_code).map(|(_, end)| end)
        }
    }
}

/// Resolves the line-comment prefix for a buffer, honoring `//` for `.jsonc`/`.json5` and
/// `go.mod`/`go.work`, and `#` for hash-commented config files (`.gitignore`, `.env`, `hosts`).
pub(in crate::app) fn line_comment_prefix_for_buffer(
    path: Option<&Path>,
    title: &str,
    lang: LanguageId,
) -> &'static str {
    let eff_path = path.unwrap_or_else(|| Path::new(title));
    if let Some(name) = eff_path.file_name().and_then(|n| n.to_str()) {
        let lower = name.to_ascii_lowercase();
        if matches!(lower.as_str(), "go.mod" | "go.work") {
            return "//";
        }
        if matches!(
            lower.as_str(),
            ".gitignore" | ".dockerignore" | "hosts" | ".env"
        ) || lower.starts_with(".env.")
        {
            return "#";
        }
    }
    let is_jsonc = eff_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jsonc") || e.eq_ignore_ascii_case("json5"));
    if is_jsonc {
        "//"
    } else {
        lang.comments().line
    }
}

/// Formats the summary banner after a multi-file Replace in Files operation.
pub(in crate::app) fn format_multi_file_replace_status(
    replaced_occ: usize,
    replaced_files: usize,
    unsaved_open_files: usize,
    skipped: &[String],
) -> String {
    let mut msg = format!("Replaced {replaced_occ} occurrence(s) across {replaced_files} file(s)");
    if unsaved_open_files > 0 {
        let _ = write!(
            msg,
            " ({unsaved_open_files} dirty open file(s) updated in memory, not saved)"
        );
    }
    if !skipped.is_empty() {
        let shown: Vec<&str> = skipped.iter().take(3).map(String::as_str).collect();
        let extra = skipped.len().saturating_sub(3);
        if extra > 0 {
            let _ = write!(
                msg,
                "; skipped {} file(s): {} (+{extra} more)",
                skipped.len(),
                shown.join(", ")
            );
        } else {
            let _ = write!(
                msg,
                "; skipped {} file(s): {}",
                skipped.len(),
                shown.join(", ")
            );
        }
    }
    msg
}

impl TextCragApp {
    /// Central dispatcher for all editor [`ActionId`] commands.
    pub(crate) fn execute_action(&mut self, ctx: &egui::Context, action: ActionId) {
        use ActionId::{
            AboutTextCrag, AddNextOccurrence, ClearBookmarks, CloseAllTabs, CloseOtherTabs,
            CloseProject, CloseTab, CloseTabsToLeft, CloseTabsToRight, CloseUnmodifiedTabs,
            CollapseAll, CollapseRegion, CommandPalette, CompareFileWithEditor, CompareFiles,
            CompareWithClipboard, ConvertIndentsToSpaces, ConvertIndentsToTabs, Copy,
            CopyAbsolutePath, CopyFileName, CopyJsonPath, CopyPathReference, CopyPathWithLine, Cut,
            DeleteDuplicateLines, DeleteLine, DuplicateLineOrSelection, ExitApp, ExpandAll,
            ExpandRegion, ExportFilteredLinesToNewTab, FindInFile, FindInFiles, FindNext, FindPrev,
            FocusEditor, FocusNextSplit, FoldJsonAtCaret, FormatJson, GitBranchesPopup, GitCommit,
            GitFetch, GitInitRepo, GitPull, GitPush, GitRevertLines, GitShowBlame, GitShowHistory,
            GitStashChanges, GitUnstashChanges, GotoFile, GotoLine, LastEditLocation, MinifyJson,
            MoveLineDown, MoveLineUp, MoveToCodeBlockEnd, MoveToCodeBlockStart,
            MoveToMatchingBrace, NavigateBack, NavigateForward, NewDirectory, NewFile,
            NextBookmark, NextTab, NextVcsChange, OpenFile, OpenFolder, OpenInTerminal,
            OpenKeymapReference, Paste, PrevBookmark, PrevTab, PrevVcsChange, Redo,
            ReloadAllFromDisk, ReopenClosedTab, ReplaceInFile, ReplaceInFiles, ResetUiZoom,
            RevealInFileManager, RevealInProject, ReverseLines, Save, SaveAll, SaveAs, SearchAll,
            SelectAll, SelectAllOccurrences, Settings, SortJsonKeys, SortLinesAsc, SortLinesDesc,
            SplitDown, SplitRight, StartNewLineBelow, ToggleActiveFileReadOnly, ToggleAutoSave,
            ToggleBookmark, ToggleCase, ToggleColumnSelectionMode, ToggleCommitPanel,
            ToggleFindPanel, ToggleFollowTail, ToggleGitPanel, ToggleIndentGuides,
            ToggleLineComment, ToggleLineNumbers, ToggleMarkdownPreview, ToggleNavigationBar,
            ToggleProjectPanel, ToggleShowWhitespaces, ToggleSoftWrap, ToggleStatusBar, Undo,
            UnselectOccurrence, Unsplit, ZoomInUi, ZoomOutUi,
        };

        match action {
            NewFile | NewDirectory | OpenFile | OpenFolder | CloseProject | Save | SaveAs
            | SaveAll | ReloadAllFromDisk | RevealInFileManager | OpenInTerminal | ExitApp => {
                self.execute_file_action(ctx, action);
            }

            Undo
            | Redo
            | Cut
            | Copy
            | Paste
            | CopyPathReference
            | CopyAbsolutePath
            | CopyFileName
            | CopyPathWithLine
            | SelectAll
            | DuplicateLineOrSelection
            | DeleteLine
            | MoveLineUp
            | MoveLineDown
            | StartNewLineBelow
            | ToggleCase
            | ToggleLineComment
            | SortLinesAsc
            | SortLinesDesc
            | DeleteDuplicateLines
            | ReverseLines
            | ConvertIndentsToSpaces
            | ConvertIndentsToTabs
            | AddNextOccurrence
            | UnselectOccurrence
            | SelectAllOccurrences
            | ToggleColumnSelectionMode
            | CollapseRegion
            | ExpandRegion
            | CollapseAll
            | ExpandAll
            | FormatJson
            | MinifyJson
            | SortJsonKeys
            | CopyJsonPath
            | FoldJsonAtCaret
            | ToggleBookmark
            | NextBookmark
            | PrevBookmark
            | ClearBookmarks
            | FindInFile
            | ReplaceInFile
            | FindNext
            | FindPrev
            | FindInFiles
            | ReplaceInFiles
            | ExportFilteredLinesToNewTab => {
                self.execute_edit_action(action);
            }

            NextTab
            | PrevTab
            | CloseTab
            | CloseOtherTabs
            | CloseTabsToRight
            | CloseTabsToLeft
            | CloseAllTabs
            | CloseUnmodifiedTabs
            | ReopenClosedTab
            | SplitRight
            | SplitDown
            | Unsplit
            | FocusNextSplit
            | SearchAll
            | CommandPalette
            | GotoFile
            | GotoLine
            | NavigateBack
            | NavigateForward
            | LastEditLocation
            | RevealInProject
            | MoveToMatchingBrace
            | MoveToCodeBlockStart
            | MoveToCodeBlockEnd
            | Settings
            | OpenKeymapReference
            | AboutTextCrag
            | ToggleProjectPanel
            | ToggleFindPanel
            | ToggleGitPanel
            | ToggleCommitPanel
            | FocusEditor
            | ToggleAutoSave
            | ToggleShowWhitespaces
            | ToggleSoftWrap
            | ToggleIndentGuides
            | ToggleNavigationBar
            | ToggleFollowTail
            | ToggleMarkdownPreview
            | ToggleActiveFileReadOnly
            | ToggleStatusBar
            | ToggleLineNumbers
            | ZoomInUi
            | ZoomOutUi
            | ResetUiZoom => {
                self.execute_view_nav_action(action);
            }

            GitCommit
            | GitPush
            | GitPull
            | GitFetch
            | GitBranchesPopup
            | GitRevertLines
            | NextVcsChange
            | PrevVcsChange
            | GitShowBlame
            | GitShowHistory
            | GitStashChanges
            | GitUnstashChanges
            | GitInitRepo
            | CompareFiles
            | CompareFileWithEditor
            | CompareWithClipboard => {
                self.execute_git_action(action);
            }
        }
    }

    pub(in crate::app) fn active_start_dir(&self) -> Option<PathBuf> {
        let active_path = self
            .active_buffer_id()
            .and_then(|bid| self.workspace.vfs.get(bid))
            .and_then(|b| b.path.as_deref());
        resolve_start_dir(active_path, self.workspace.project_root.as_deref())
    }

    pub(super) fn run_json_transform_action<F>(
        &mut self,
        applied_msg: &'static str,
        unchanged_msg: &'static str,
        invalid_msg: &'static str,
        transform: F,
    ) where
        F: FnOnce(&str, IndentStyle) -> Option<String>,
    {
        if self.is_active_buffer_pure_preview() {
            return;
        }
        let mut outcome = JsonTransformOutcome::Invalid;
        self.with_active_editor(|buf, tab, _, _| {
            outcome = apply_json_transform(buf, &mut tab.view.carets, transform);
        });
        self.runtime.status_msg =
            format_json_transform_status(&outcome, applied_msg, unchanged_msg, invalid_msg);
    }

    pub(super) fn navigate_code_structure(&mut self, target: CodeNavTarget) {
        if self.is_active_buffer_pure_preview() {
            return;
        }
        if let Some(bid) = self.active_buffer_id() {
            self.ensure_syntax_fresh(bid);
            let snap = self.syntax.syntax_cache.get(&bid).cloned();
            self.with_active_editor(|buf, tab, _, _| {
                let head = tab.view.carets.primary().head;
                if let Some(pos) = compute_code_nav_pos(buf, head, snap.as_deref(), target) {
                    let col_mode = tab.view.carets.column_mode;
                    tab.view.carets = CaretSet::from_carets(vec![Caret::point(pos)], 0, col_mode);
                }
            });
        }
    }

    pub(in crate::app) fn do_split(&mut self, horizontal: bool) {
        let new_id = self.workspace.next_group_id;
        self.workspace.next_group_id += 1;
        if self
            .workspace
            .splits
            .split_group(self.workspace.active_group_id, new_id, horizontal)
        {
            self.workspace.active_group_id = new_id;
        }
    }

    pub(super) fn active_pure_image_preview_frame(
        &self,
    ) -> Option<std::sync::Arc<egui::ColorImage>> {
        let tab = self
            .workspace
            .splits
            .find_group(self.workspace.active_group_id)
            .and_then(|g| g.active_tab())?;
        let bid = tab.buffer_id()?;
        let buf = self.workspace.vfs.get(bid)?;
        let fmt = self
            .workspace
            .image_cache
            .detect_buffer_image_format(bid, buf)?;
        let pure_preview = if fmt.is_svg() {
            tab.view.image_view.svg_mode == crate::widgets::image_viewer::SvgViewMode::Preview
        } else {
            !tab.view.image_view.show_hex_fallback
        };
        if !pure_preview {
            return None;
        }
        let entry = self.workspace.image_cache.entries.get(&bid)?;
        let crate::widgets::image_viewer::ImageLoadState::Ready(ref asset) = entry.state else {
            return None;
        };
        asset
            .frame_image(tab.view.image_view.current_frame)
            .cloned()
    }

    pub(super) fn is_active_buffer_pure_image_preview(&self) -> bool {
        let Some(tab) = self
            .workspace
            .splits
            .find_group(self.workspace.active_group_id)
            .and_then(|g| g.active_tab())
        else {
            return false;
        };
        let Some(bid) = tab.buffer_id() else {
            return false;
        };
        let Some(buf) = self.workspace.vfs.get(bid) else {
            return false;
        };
        let Some(fmt) = self
            .workspace
            .image_cache
            .detect_buffer_image_format(bid, buf)
        else {
            return false;
        };
        if fmt.is_svg() {
            tab.view.image_view.svg_mode == crate::widgets::image_viewer::SvgViewMode::Preview
        } else {
            !tab.view.image_view.show_hex_fallback
        }
    }

    pub(crate) fn is_buffer_markdown_preview_eligible(&self, buf_id: crag_core::BufferId) -> bool {
        self.workspace.vfs.get(buf_id).is_some_and(|b| {
            super::state::is_buffer_markdown_preview_eligible(
                buf_id,
                b,
                &self.workspace.image_cache,
                &self.syntax,
            )
        })
    }

    pub(super) fn is_active_tab_markdown_preview_visible(&self) -> bool {
        let Some(tab) = self
            .workspace
            .splits
            .find_group(self.workspace.active_group_id)
            .and_then(|g| g.active_tab())
        else {
            return false;
        };
        let Some(bid) = tab.buffer_id() else {
            return false;
        };
        self.is_buffer_markdown_preview_eligible(bid) && tab.view.markdown_view.is_preview_visible()
    }

    pub(super) fn is_active_buffer_pure_markdown_preview(&self) -> bool {
        let Some(tab) = self
            .workspace
            .splits
            .find_group(self.workspace.active_group_id)
            .and_then(|g| g.active_tab())
        else {
            return false;
        };
        let Some(bid) = tab.buffer_id() else {
            return false;
        };
        self.is_buffer_markdown_preview_eligible(bid)
            && tab.view.markdown_view.mode
                == crate::widgets::markdown_preview::MarkdownViewMode::Preview
    }

    pub(super) fn is_active_buffer_pure_preview(&self) -> bool {
        self.is_active_buffer_pure_image_preview() || self.is_active_buffer_pure_markdown_preview()
    }

    pub(super) fn ensure_active_code_editor_visible(&mut self) {
        if self.is_active_buffer_pure_markdown_preview() {
            if let Some(tab) = self
                .workspace
                .splits
                .find_group_mut(self.workspace.active_group_id)
                .and_then(|g| g.active_tab_mut())
            {
                tab.view
                    .markdown_view
                    .set_mode(crate::widgets::markdown_preview::MarkdownViewMode::Split);
                if tab.view.markdown_view.sync_scroll {
                    tab.view.markdown_view.pending_initial_sync_from_editor = true;
                }
            }
            return;
        }
        let is_svg = self.active_buffer_id().is_some_and(|bid| {
            self.workspace.vfs.get(bid).is_some_and(|b| {
                self.workspace
                    .image_cache
                    .detect_buffer_image_format(bid, b)
                    .is_some_and(crate::widgets::image_viewer::ImageFormatKind::is_svg)
            })
        });
        if !is_svg {
            return;
        }
        if let Some(tab) = self
            .workspace
            .splits
            .find_group_mut(self.workspace.active_group_id)
            .and_then(|g| g.active_tab_mut())
        {
            if tab.view.image_view.svg_mode == crate::widgets::image_viewer::SvgViewMode::Preview {
                tab.view.image_view.svg_mode = crate::widgets::image_viewer::SvgViewMode::Code;
            }
        }
    }

    pub(super) fn with_active_text_view<F>(&mut self, op: TextViewOp, f: F)
    where
        F: FnOnce(
            &mut TextBuffer,
            &mut crate::widgets::editor_viewport::EditorViewState,
            LanguageId,
            &AppConfig,
        ),
    {
        let active_kind = self
            .workspace
            .splits
            .find_group(self.workspace.active_group_id)
            .and_then(|g| g.active_tab())
            .map(|t| t.kind);
        match active_kind {
            Some(TabKind::Buffer(_)) => {
                if self.is_active_buffer_pure_image_preview() {
                    return;
                }
                if self.is_active_buffer_pure_markdown_preview()
                    && op != TextViewOp::HistoryMutation
                {
                    return;
                }
                self.with_active_editor_inner(
                    op == TextViewOp::BufferEdit,
                    |buf, tab, lang, cfg| {
                        f(buf, &mut tab.view, lang, cfg);
                    },
                );
            }
            Some(TabKind::Merge(mid)) => {
                if let Some(m) = self.diff_merge.merge_tabs.get_mut(&mid) {
                    let lang_path = m
                        .center_buf
                        .path
                        .as_deref()
                        .unwrap_or_else(|| Path::new(&m.rel_path));
                    let lang =
                        LanguageId::detect(Some(lang_path), &m.center_buf.line_text_no_nl(0));
                    f(&mut m.center_buf, &mut m.center_view, lang, &self.cfg);
                    m.center_view.carets.clamp(m.center_buf.len_chars());
                }
            }
            Some(TabKind::Diff(did)) => {
                if let Some(d) = self.diff_merge.diff_tabs.get_mut(&did) {
                    if d.editing_unified_line.is_some() || d.is_visual_image_diff_active() {
                        return;
                    }
                    let mutates_buffer = op != TextViewOp::ReadOnly;
                    let target_right = d.effective_target_is_right(mutates_buffer);
                    let (buf, view) = if target_right {
                        (&mut d.right_buf, &mut d.right_view)
                    } else {
                        (&mut d.left_buf, &mut d.left_view)
                    };
                    let before_ver = buf.version;
                    let lang_path = buf
                        .path
                        .as_deref()
                        .or(d.syntax_path_hint.as_deref())
                        .unwrap_or_else(|| Path::new(&buf.title));
                    let lang = LanguageId::detect(Some(lang_path), &buf.line_text_no_nl(0));
                    f(buf, view, lang, &self.cfg);
                    view.carets.clamp(buf.len_chars());
                    if buf.version != before_ver {
                        d.active_pane_right = target_right;
                        d.recompute_diff_and_folds();
                    }
                }
            }
            None => {}
        }
    }

    /// Runs `f` on the active buffer tab only when a text editor is visible (blocks mutating
    /// or text-only actions while displaying a pure raster image or SVG `Preview` mode).
    pub(super) fn with_active_text_editor<F>(&mut self, f: F)
    where
        F: FnOnce(&mut TextBuffer, &mut EditorTab, LanguageId, &AppConfig),
    {
        if self.is_active_buffer_pure_preview() {
            return;
        }
        self.with_active_editor_inner(true, f);
    }

    pub(in crate::app) fn with_active_editor<F>(&mut self, f: F)
    where
        F: FnOnce(&mut TextBuffer, &mut EditorTab, LanguageId, &AppConfig),
    {
        self.with_active_editor_inner(true, f);
    }

    pub(in crate::app) fn with_active_editor_inner<F>(&mut self, record_edit: bool, f: F)
    where
        F: FnOnce(&mut TextBuffer, &mut EditorTab, LanguageId, &AppConfig),
    {
        let Some(g) = self
            .workspace
            .splits
            .find_group_mut(self.workspace.active_group_id)
        else {
            return;
        };
        let Some(tab) = g.active_tab_mut() else {
            return;
        };
        let Some(bid) = tab.buffer_id() else { return };
        let Some(buf) = self.workspace.vfs.get_mut(bid) else {
            return;
        };
        let before_ver = buf.version;
        let lang_path = buf.path.as_deref().unwrap_or_else(|| Path::new(&buf.title));
        let lang = buf
            .language_override
            .as_deref()
            .and_then(LanguageId::from_display_name)
            .unwrap_or_else(|| LanguageId::detect(Some(lang_path), &buf.line_text_no_nl(0)));
        f(buf, tab, lang, &self.cfg);
        let edited_loc = if record_edit && buf.version != before_ver {
            buf.path.as_ref().map(|p| {
                let (l, c) = buf.char_to_line_col(tab.view.carets.primary().head);
                (p.clone(), l, c)
            })
        } else {
            None
        };
        if let Some((p, l, c)) = edited_loc {
            self.workspace.nav_history.record_edit(p, l, c);
        }
    }
}
