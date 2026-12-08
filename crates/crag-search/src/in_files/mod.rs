//! Parallel `Find in Files` (`Ctrl+Shift+F`) & `Replace in Files` (`Ctrl+Shift+R`) engine
//! with Scopes, comma-separated positive/negative File Masks (`*.cs, !*.Designer.cs`),
//! lexical context filtering, and open-buffer overlay.

mod mask;
mod replace;
mod scope;

#[cfg(test)]
mod tests;

pub use mask::{FileMaskError, FileMaskFilter};
pub use replace::{compute_replace_in_files, MultiFileReplaceOutcome};
pub use scope::SearchScope;

use crate::in_file::{
    advance_cursor, build_regex, match_satisfies_context_filter, LexicalContextFilter,
    SearchOptions,
};
use crag_core::{canonicalize_loose, is_likely_binary, FileEncoding};
use crag_lang::{LanguageId, SyntaxSnapshot};
use rayon::prelude::*;
use regex::Regex;
use scope::{collect_scope_files, normalize_scope_path};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_SEARCHABLE_FILE_BYTES: u64 = 4 * 1024 * 1024;
const SEARCH_BATCH_SIZE: usize = 64;

#[derive(Debug, Clone, Default)]
pub struct SearchInFilesReport {
    pub matches: Vec<FileSearchMatch>,
    pub skipped_oversized_files: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct FileSearchMatch {
    pub path: PathBuf,
    pub rel_path: String,
    pub line: usize,
    pub end_line: usize,
    pub col_start: usize,
    pub col_end: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub line_preview: String,
    pub matched_text: String,
    pub source_hash: Option<u64>,
}

pub(super) fn content_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in s.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[derive(Debug, Clone)]
pub enum SearchInFilesError {
    Regex(regex::Error),
    InvalidMask(FileMaskError),
}

impl std::fmt::Display for SearchInFilesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Regex(err) => write!(f, "Regex error: {err}"),
            Self::InvalidMask(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for SearchInFilesError {}

impl From<regex::Error> for SearchInFilesError {
    fn from(value: regex::Error) -> Self {
        Self::Regex(value)
    }
}

impl From<FileMaskError> for SearchInFilesError {
    fn from(value: FileMaskError) -> Self {
        Self::InvalidMask(value)
    }
}

/// Callback used to analyze a document when lexical context filtering is active.
pub type DocAnalyzer = fn(LanguageId, &str, u64) -> SyntaxSnapshot;

/// Execution controls for [`search_in_files_cancellable`].
pub struct SearchRunControls<'a> {
    pub max_matches: usize,
    pub cancel: &'a AtomicBool,
    pub analyze_doc: Option<DocAnalyzer>,
}

struct FileSearchContext<'a> {
    re: &'a Regex,
    opts: &'a SearchOptions,
    canon_open: &'a HashMap<PathBuf, &'a str>,
    cancel: &'a AtomicBool,
    analyze_doc: Option<DocAnalyzer>,
}

fn search_single_file(
    path: &Path,
    rel_path: &str,
    ctx: &FileSearchContext<'_>,
    max_file_matches: usize,
) -> (Vec<FileSearchMatch>, bool) {
    let mut local = Vec::new();
    if ctx.cancel.load(Ordering::Relaxed) || max_file_matches == 0 {
        return (local, false);
    }

    let text: Cow<'_, str> = if let Some(&mem) = ctx.canon_open.get(path) {
        crag_core::normalize_to_lf(mem)
    } else {
        let Ok(meta) = fs::metadata(path) else {
            return (local, false);
        };
        if meta.len() > MAX_SEARCHABLE_FILE_BYTES {
            return (local, true);
        }
        let Ok(bytes) = fs::read(path) else {
            return (local, false);
        };
        if is_likely_binary(&bytes) {
            return (local, false);
        }
        let (s, _) = FileEncoding::decode_auto(&bytes);
        Cow::Owned(crag_core::normalize_to_lf(&s).into_owned())
    };

    let mut iter = ctx.re.find_iter(&text).peekable();
    if iter.peek().is_none() {
        return (local, false);
    }

    let snap = if ctx.opts.context_filter != LexicalContextFilter::Anywhere {
        let lang = LanguageId::detect(Some(path), text.lines().next().unwrap_or(""));
        ctx.analyze_doc.map(|f| f(lang, &text, 0))
    } else {
        None
    };

    let text_hash = content_hash(&text);
    let mut cur_byte = 0usize;
    let mut cur_char = 0usize;
    let mut cur_line = 0usize;
    let mut line_start_char = 0usize;
    let mut cur_line_start_byte = 0usize;
    let mut cur_line_end_byte = text.find('\n').unwrap_or(text.len());

    for m in iter {
        if ctx.cancel.load(Ordering::Relaxed) {
            local.clear();
            return (local, false);
        }
        if m.start() == m.end()
            && (!ctx.opts.use_regex || (m.start() == text.len() && text.ends_with('\n')))
        {
            continue;
        }
        advance_cursor(
            &text,
            cur_byte,
            m.start(),
            &mut cur_char,
            &mut cur_line,
            &mut line_start_char,
        );
        cur_byte = m.start();
        let start_char = cur_char;
        let start_line = cur_line;
        let start_line_start_char = line_start_char;
        let col_start = start_char - start_line_start_char;

        advance_cursor(
            &text,
            cur_byte,
            m.end(),
            &mut cur_char,
            &mut cur_line,
            &mut line_start_char,
        );
        cur_byte = m.end();
        let end_char = cur_char;

        if let Some(ref sn) = snap {
            if !match_satisfies_context_filter(
                &text,
                m.start(),
                m.end(),
                start_line,
                col_start,
                sn,
                ctx.opts.context_filter,
            ) {
                continue;
            }
        }

        if m.start() > cur_line_end_byte {
            cur_line_start_byte = text[..m.start()].rfind('\n').map_or(0, |idx| idx + 1);
            cur_line_end_byte = text[m.start()..]
                .find('\n')
                .map_or(text.len(), |off| m.start() + off);
        }
        let line_slice = &text[cur_line_start_byte..cur_line_end_byte];
        let end_line = cur_line;
        let col_end = end_char - line_start_char;

        local.push(FileSearchMatch {
            path: path.to_path_buf(),
            rel_path: rel_path.to_string(),
            line: start_line,
            end_line,
            col_start,
            col_end,
            byte_start: m.start(),
            byte_end: m.end(),
            line_preview: line_slice.trim().chars().take(160).collect(),
            matched_text: m.as_str().to_string(),
            source_hash: Some(text_hash),
        });
        if local.len() >= max_file_matches {
            break;
        }
    }
    (local, false)
}

pub fn search_in_files(
    scope: &SearchScope,
    project_root: Option<&Path>,
    file_mask: &str,
    opts: &SearchOptions,
    open_buffers: &HashMap<PathBuf, String>,
    max_matches: usize,
    analyze_doc: Option<DocAnalyzer>,
) -> Result<Vec<FileSearchMatch>, SearchInFilesError> {
    search_in_files_report(
        scope,
        project_root,
        file_mask,
        opts,
        open_buffers,
        max_matches,
        analyze_doc,
    )
    .map(|r| r.matches)
}

pub fn search_in_files_report(
    scope: &SearchScope,
    project_root: Option<&Path>,
    file_mask: &str,
    opts: &SearchOptions,
    open_buffers: &HashMap<PathBuf, String>,
    max_matches: usize,
    analyze_doc: Option<DocAnalyzer>,
) -> Result<SearchInFilesReport, SearchInFilesError> {
    let never_cancel = AtomicBool::new(false);
    search_in_files_cancellable_report(
        scope,
        project_root,
        file_mask,
        opts,
        open_buffers,
        &SearchRunControls {
            max_matches,
            cancel: &never_cancel,
            analyze_doc,
        },
    )
}

/// Parallel, cancellable project-wide search supporting multiline regexes (`\n`),
/// non-UTF-8 text encodings, binary-file skipping, and workspace-relative file masks.
pub fn search_in_files_cancellable(
    scope: &SearchScope,
    project_root: Option<&Path>,
    file_mask: &str,
    opts: &SearchOptions,
    open_buffers: &HashMap<PathBuf, String>,
    controls: &SearchRunControls<'_>,
) -> Result<Vec<FileSearchMatch>, SearchInFilesError> {
    search_in_files_cancellable_report(scope, project_root, file_mask, opts, open_buffers, controls)
        .map(|r| r.matches)
}

/// Parallel, cancellable project-wide search returning both matches and any closed files
/// skipped for exceeding [`MAX_SEARCHABLE_FILE_BYTES`].
pub fn search_in_files_cancellable_report(
    scope: &SearchScope,
    project_root: Option<&Path>,
    file_mask: &str,
    opts: &SearchOptions,
    open_buffers: &HashMap<PathBuf, String>,
    controls: &SearchRunControls<'_>,
) -> Result<SearchInFilesReport, SearchInFilesError> {
    let max_matches = controls.max_matches;
    let cancel = controls.cancel;
    let analyze_doc = controls.analyze_doc;
    let mask = FileMaskFilter::parse(file_mask)?;
    if opts.query.is_empty() || max_matches == 0 || cancel.load(Ordering::Relaxed) {
        return Ok(SearchInFilesReport::default());
    }
    let re = build_regex(opts)?;
    let canon_root = project_root.map(canonicalize_loose);
    let canon_open: HashMap<PathBuf, &str> = open_buffers
        .iter()
        .map(|(p, txt)| (normalize_scope_path(p, canon_root.as_deref()), txt.as_str()))
        .collect();
    let candidate_files =
        collect_scope_files(scope, canon_root.as_deref(), &canon_open, &mask, cancel);
    if cancel.load(Ordering::Relaxed) {
        return Ok(SearchInFilesReport::default());
    }

    let mut sorted_candidates: Vec<(PathBuf, String)> = candidate_files
        .into_iter()
        .map(|path| {
            let rel_path = canon_root
                .as_deref()
                .and_then(|r| path.strip_prefix(r).ok())
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            (path, rel_path)
        })
        .collect();
    sorted_candidates.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

    let ctx = FileSearchContext {
        re: &re,
        opts,
        canon_open: &canon_open,
        cancel,
        analyze_doc,
    };

    let mut matches: Vec<FileSearchMatch> = Vec::new();
    let mut skipped_oversized_files: Vec<String> = Vec::new();
    for batch in sorted_candidates.chunks(SEARCH_BATCH_SIZE) {
        if cancel.load(Ordering::Relaxed) || matches.len() >= max_matches {
            break;
        }
        let remaining = max_matches - matches.len();
        let batch_results: Vec<(String, Vec<FileSearchMatch>, bool)> = batch
            .par_iter()
            .map(|(path, rel_path)| {
                let (m, skipped_oversized) = search_single_file(path, rel_path, &ctx, remaining);
                (rel_path.clone(), m, skipped_oversized)
            })
            .collect();

        if cancel.load(Ordering::Relaxed) {
            return Ok(SearchInFilesReport::default());
        }

        for (rel_path, mut file_matches, skipped_oversized) in batch_results {
            if skipped_oversized {
                skipped_oversized_files.push(rel_path);
            }
            if matches.len() >= max_matches {
                continue;
            }
            let take = max_matches - matches.len();
            if file_matches.len() > take {
                file_matches.truncate(take);
            }
            matches.append(&mut file_matches);
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return Ok(SearchInFilesReport::default());
    }

    matches.sort_by(|a, b| {
        a.rel_path
            .cmp(&b.rel_path)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.col_start.cmp(&b.col_start))
    });
    matches.truncate(max_matches);
    skipped_oversized_files.sort();
    skipped_oversized_files.dedup();
    Ok(SearchInFilesReport {
        matches,
        skipped_oversized_files,
    })
}
