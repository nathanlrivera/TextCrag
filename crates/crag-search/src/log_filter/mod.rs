//! Parallel live regex / literal log filter over a [`crag_core::ropey::Rope`].
//!
//! Scans lines across Rayon chunks with zero-copy `RopeSlice::as_str` borrows,
//! supports inverted matching (`!`) and merged `±N` surrounding context lines.

#[cfg(test)]
mod tests;

use crag_core::ropey::Rope;
use rayon::prelude::*;
use regex::{Regex, RegexBuilder};
use std::sync::atomic::{AtomicBool, Ordering};

const CHUNK_LINES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LogFilterOptions {
    pub query: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub invert: bool,
    pub context_lines: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFilterResult {
    /// Sorted, deduplicated 0-based buffer line indices to display (matches + merged `±context_lines`).
    pub visible_lines: Vec<usize>,
    /// Total number of direct matching lines (before context expansion).
    pub match_count: usize,
    /// Sorted 0-based buffer line indices that directly satisfied the filter predicate.
    pub matched_lines: Vec<usize>,
}

enum LineMatcher<'a> {
    LiteralCaseSensitive(&'a str),
    Compiled(Regex),
}

impl LineMatcher<'_> {
    #[inline]
    fn is_match(&self, line: &str) -> bool {
        match self {
            Self::LiteralCaseSensitive(q) => line.contains(q),
            Self::Compiled(re) => re.is_match(line),
        }
    }
}

/// Evaluates `opts` against every line of `rope` in parallel across 4096-line Rayon chunks.
///
/// Returns `Err(msg)` if `opts.regex` is enabled and `opts.query` fails to compile.
pub fn filter_rope_lines(rope: &Rope, opts: &LogFilterOptions) -> Result<LogFilterResult, String> {
    let never_cancel = AtomicBool::new(false);
    Ok(
        filter_rope_lines_cancellable(rope, opts, &never_cancel)?.unwrap_or(LogFilterResult {
            visible_lines: Vec::new(),
            match_count: 0,
            matched_lines: Vec::new(),
        }),
    )
}

/// Cancellable variant of [`filter_rope_lines`] for background log filter workers.
///
/// Periodically polls `cancel`; returns `Ok(None)` promptly if cancelled before completion,
/// `Ok(Some(res))` on completion, or `Err(msg)` if `opts.regex` fails to compile.
pub fn filter_rope_lines_cancellable(
    rope: &Rope,
    opts: &LogFilterOptions,
    cancel: &AtomicBool,
) -> Result<Option<LogFilterResult>, String> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }

    let total_lines = rope.len_lines();
    if opts.query.is_empty() {
        return Ok(Some(LogFilterResult {
            visible_lines: (0..total_lines).collect(),
            match_count: total_lines,
            matched_lines: Vec::new(),
        }));
    }

    let matcher = if opts.regex {
        let re = RegexBuilder::new(&opts.query)
            .case_insensitive(!opts.case_sensitive)
            .build()
            .map_err(|e| e.to_string())?;
        LineMatcher::Compiled(re)
    } else if opts.case_sensitive {
        LineMatcher::LiteralCaseSensitive(&opts.query)
    } else {
        let escaped = regex::escape(&opts.query);
        let re = RegexBuilder::new(&escaped)
            .case_insensitive(true)
            .build()
            .map_err(|e| e.to_string())?;
        LineMatcher::Compiled(re)
    };

    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }

    let chunk_count = total_lines.div_ceil(CHUNK_LINES);
    let chunk_matches: Vec<Vec<usize>> = (0..chunk_count)
        .into_par_iter()
        .map(|chunk_idx| {
            if cancel.load(Ordering::Relaxed) {
                return Vec::new();
            }
            let start = chunk_idx * CHUNK_LINES;
            let end = (start + CHUNK_LINES).min(total_lines);
            let mut hits = Vec::new();
            let mut scratch = String::new();
            for (offset, slice) in rope.lines_at(start).take(end - start).enumerate() {
                if (offset & 511) == 0 && cancel.load(Ordering::Relaxed) {
                    return Vec::new();
                }
                let line_str = if let Some(s) = slice.as_str() {
                    s.trim_end_matches(['\n', '\r'])
                } else {
                    scratch.clear();
                    for chunk in slice.chunks() {
                        scratch.push_str(chunk);
                    }
                    scratch.trim_end_matches(['\n', '\r'])
                };
                if matcher.is_match(line_str) ^ opts.invert {
                    hits.push(start + offset);
                }
            }
            hits
        })
        .collect();

    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }

    let total_hits: usize = chunk_matches.iter().map(Vec::len).sum();
    let mut matched_lines = Vec::with_capacity(total_hits);
    for mut chunk in chunk_matches {
        matched_lines.append(&mut chunk);
    }
    let match_count = matched_lines.len();

    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }

    let visible_lines = if opts.context_lines == 0 || matched_lines.is_empty() {
        matched_lines.clone()
    } else {
        let max_line = total_lines.saturating_sub(1);
        let mut vis = Vec::with_capacity(matched_lines.len());
        let mut cur_start = matched_lines[0].saturating_sub(opts.context_lines);
        let mut cur_end = matched_lines[0]
            .saturating_add(opts.context_lines)
            .min(max_line);
        for &m in &matched_lines[1..] {
            let s = m.saturating_sub(opts.context_lines);
            let e = m.saturating_add(opts.context_lines).min(max_line);
            if s <= cur_end.saturating_add(1) {
                cur_end = cur_end.max(e);
            } else {
                vis.extend(cur_start..=cur_end);
                cur_start = s;
                cur_end = e;
            }
        }
        vis.extend(cur_start..=cur_end);
        vis
    };

    Ok(Some(LogFilterResult {
        visible_lines,
        match_count,
        matched_lines,
    }))
}
