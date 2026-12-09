//! Shared search-scope, open-buffer collection, and read-only syntax-highlighted
//! `EditorViewport` preview helpers used by both `Find in Files` and the pinned `Find` panel.

use crate::theme::{editor_line_height, ThemePalette};
use crate::widgets::editor_viewport::{
    show_editor_viewport, EditorViewState, EditorViewportContext,
};
use crag_core::{
    canonicalize_loose, AppConfig, BufferId, Caret, CaretSet, KeymapRegistry, WorkspaceVfs,
};
use crag_search::{FileSearchMatch, SearchScope};
use crag_syntax::{analyze_document, LanguageId, SyntaxSnapshot};
use egui::Ui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Cached `(path, language, buffer_version, syntax_snapshot)` entry for read-only match previews.
pub(crate) type PreviewSyntaxCache = (PathBuf, LanguageId, u64, Arc<SyntaxSnapshot>);

/// Identity key `(path, start_line, start_col, end_line, end_col)` of the currently previewed match.
pub(crate) type PreviewKey = (PathBuf, usize, usize, usize, usize);

/// Scope tab shared by `Find in Files` and pinned `Find` panel re-runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FindInFilesScopeTab {
    #[default]
    InProject,
    Directory,
    OpenFiles,
    VcsChanged,
}

/// Context passed to [`render_find_preview`] describing active editor config, keymap, and palette.
pub(crate) struct FindPreviewContext<'a> {
    pub(crate) cfg: &'a AppConfig,
    pub(crate) keymap: &'a KeymapRegistry,
    pub(crate) pal: &'a ThemePalette,
}

/// Persistent state for a read-only syntax-highlighted match preview pane.
#[derive(Debug, Default)]
pub(crate) struct FindPreviewState {
    pub(crate) view: EditorViewState,
    pub(crate) last_key: Option<PreviewKey>,
    pub(crate) cached_canon_path: Option<PathBuf>,
    pub(crate) buf_id: Option<BufferId>,
    pub(crate) syntax_cache: Option<PreviewSyntaxCache>,
}

impl FindPreviewState {
    /// Forces the next render to re-resolve and scroll to the active match.
    pub(crate) fn invalidate(&mut self) {
        self.last_key = None;
        self.cached_canon_path = None;
    }

    /// Drops the preview buffer reference, match key, and cached syntax snapshot so
    /// unreferenced preview buffers can be garbage-collected from [`WorkspaceVfs`].
    pub(crate) fn clear_preview_buffer(&mut self) {
        self.buf_id = None;
        self.last_key = None;
        self.cached_canon_path = None;
        self.syntax_cache = None;
    }
}

/// Builds a [`SearchScope`] from the active scope tab and workspace inputs.
pub(crate) fn build_search_scope(
    scope_tab: FindInFilesScopeTab,
    project_root: Option<&Path>,
    dir_input: &str,
    recursive: bool,
    vcs_changed: &HashSet<PathBuf>,
) -> SearchScope {
    match scope_tab {
        FindInFilesScopeTab::InProject => {
            if let Some(root) = project_root {
                SearchScope::InProject(root.to_path_buf())
            } else {
                SearchScope::OpenFiles
            }
        }
        FindInFilesScopeTab::Directory => SearchScope::Directory {
            path: PathBuf::from(dir_input),
            recursive,
        },
        FindInFilesScopeTab::OpenFiles => SearchScope::OpenFiles,
        FindInFilesScopeTab::VcsChanged => SearchScope::VcsChangedFiles(vcs_changed.clone()),
    }
}

/// Collects canonicalized open buffer texts from `vfs`, optionally restricted to `open_buffer_ids`.
pub(crate) fn collect_open_map(
    vfs: &WorkspaceVfs,
    open_buffer_ids: Option<&HashSet<BufferId>>,
) -> HashMap<PathBuf, String> {
    vfs.iter()
        .filter(|(bid, _)| open_buffer_ids.is_none_or(|ids| ids.contains(bid)))
        .filter_map(|(_, buf)| {
            buf.path
                .clone()
                .map(|p| (canonicalize_loose(&p), buf.text()))
        })
        .collect()
}

/// Renders a read-only syntax-highlighted `EditorViewport` preview for `sel_match`.
/// Returns `true` if the preview buffer rendered, or `false` when the target file could not be loaded.
pub(crate) fn render_find_preview(
    ui: &mut Ui,
    id_salt: &str,
    sel_match: &FileSearchMatch,
    state: &mut FindPreviewState,
    vfs: &mut WorkspaceVfs,
    pctx: &FindPreviewContext<'_>,
) -> bool {
    let key: PreviewKey = (
        sel_match.path.clone(),
        sel_match.line,
        sel_match.col_start,
        sel_match.end_line,
        sel_match.col_end,
    );
    let key_changed = state.last_key.as_ref() != Some(&key);
    let canon_path = if key_changed {
        let c = canonicalize_loose(&sel_match.path);
        state.cached_canon_path = Some(c.clone());
        c
    } else if let Some(ref cached) = state.cached_canon_path {
        cached.clone()
    } else {
        let c = canonicalize_loose(&sel_match.path);
        state.cached_canon_path = Some(c.clone());
        c
    };
    let had_evicted_buf = state.buf_id.is_some_and(|bid| {
        vfs.get(bid)
            .is_none_or(|b| b.path.as_deref() != Some(canon_path.as_path()))
    });
    let reopened_in_vfs = vfs
        .id_for_canonical_path(&canon_path)
        .is_some_and(|live_id| Some(live_id) != state.buf_id);

    if key_changed || had_evicted_buf || reopened_in_vfs {
        if let Ok(bid) = vfs.open_file(&sel_match.path) {
            state.buf_id = Some(bid);
            state.last_key = Some(key);
            if let Some(buf) = vfs.get(bid) {
                let s = buf.line_col_to_char(sel_match.line, sel_match.col_start);
                let e = buf.line_col_to_char(sel_match.end_line, sel_match.col_end);
                state.view.carets = CaretSet::from_carets(vec![Caret::selection(s, e)], 0, false);
                state
                    .view
                    .scroll_to_line(sel_match.line, editor_line_height(pctx.cfg));
            }
        } else {
            state.buf_id = None;
            state.last_key = Some(key);
        }
    }

    let Some(bid) = state.buf_id else {
        return false;
    };
    let Some(buf) = vfs.get_mut(bid) else {
        return false;
    };

    let first_line = buf.line_cow_no_nl(0);
    let lang = LanguageId::detect(buf.path.as_deref(), &first_line);
    let preview_path = buf.path.as_deref().unwrap_or(&sel_match.path);
    let snap = match &state.syntax_cache {
        Some((cached_path, cached_lang, cached_ver, cached_snap))
            if cached_path.as_path() == preview_path
                && *cached_lang == lang
                && *cached_ver == buf.version =>
        {
            Arc::clone(cached_snap)
        }
        _ => {
            let fresh = Arc::new(analyze_document(lang, &buf.text(), buf.version));
            state.syntax_cache = Some((
                preview_path.to_path_buf(),
                lang,
                buf.version,
                Arc::clone(&fresh),
            ));
            fresh
        }
    };
    let vp_ctx = EditorViewportContext {
        cfg: pctx.cfg,
        keymap: pctx.keymap,
        pal: pctx.pal,
        snap: &snap,
        gutter_hunks: &[],
        blame_lines: &[],
        diff_overlay: None,
        is_focused: false,
        allow_input: false,
        compact_embed: true,
        can_show_git_history: false,
    };
    let _ = show_editor_viewport(ui, id_salt, buf, &mut state.view, &vp_ctx);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_preview_scope_open_map_and_clear_buffer() {
        let root = PathBuf::from("/workspace");
        let mut vcs = HashSet::new();
        vcs.insert(PathBuf::from("/workspace/changed.rs"));

        assert!(matches!(
            build_search_scope(FindInFilesScopeTab::InProject, Some(&root), "", true, &vcs),
            SearchScope::InProject(p) if p == root
        ));
        assert!(matches!(
            build_search_scope(FindInFilesScopeTab::InProject, None, "", true, &vcs),
            SearchScope::OpenFiles
        ));
        assert!(matches!(
            build_search_scope(FindInFilesScopeTab::Directory, Some(&root), "/sub", false, &vcs),
            SearchScope::Directory { path, recursive: false } if path == Path::new("/sub")
        ));
        assert!(matches!(
            build_search_scope(FindInFilesScopeTab::OpenFiles, Some(&root), "", true, &vcs),
            SearchScope::OpenFiles
        ));
        assert!(matches!(
            build_search_scope(FindInFilesScopeTab::VcsChanged, Some(&root), "", true, &vcs),
            SearchScope::VcsChangedFiles(set) if set.contains(&PathBuf::from("/workspace/changed.rs"))
        ));

        let mut vfs = WorkspaceVfs::default();
        let b1 = vfs.new_untitled("a.rs", "let a = 1;");
        if let Some(buf) = vfs.get_mut(b1) {
            buf.path = Some(PathBuf::from("/workspace/a.rs"));
        }
        let b2 = vfs.new_untitled("b.rs", "let b = 2;");
        if let Some(buf) = vfs.get_mut(b2) {
            buf.path = Some(PathBuf::from("/workspace/b.rs"));
        }
        let all_open = collect_open_map(&vfs, None);
        assert_eq!(all_open.len(), 2);
        let mut only_b1 = HashSet::new();
        only_b1.insert(b1);
        let filtered = collect_open_map(&vfs, Some(&only_b1));
        assert_eq!(filtered.len(), 1);

        let mut preview = FindPreviewState {
            buf_id: Some(b1),
            last_key: Some((PathBuf::from("/workspace/a.rs"), 0, 0, 0, 3)),
            syntax_cache: Some((
                PathBuf::from("/workspace/a.rs"),
                LanguageId::Rust,
                1,
                Arc::new(analyze_document(LanguageId::Rust, "let a = 1;", 1)),
            )),
            ..FindPreviewState::default()
        };
        preview.invalidate();
        assert!(preview.last_key.is_none());
        assert!(preview.buf_id.is_some());
        preview.clear_preview_buffer();
        assert!(preview.buf_id.is_none());
        assert!(preview.last_key.is_none());
        assert!(preview.syntax_cache.is_none());
    }
}
