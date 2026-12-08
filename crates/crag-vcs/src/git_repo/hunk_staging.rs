//! Whole-file and per-hunk staging/unstaging, staged-hunk detection, and raw-byte hunk patching.

use super::plumbing::{
    clean_working_bytes_for_git, decode_blob_text, is_bare_repo, read_head_blob, read_index_blob,
    read_raw_head_blob, read_raw_index_blob, resolve_head_rel_for_staged_path,
    restore_path_to_head_in_index, write_raw_blob_to_index, write_staged_text_to_index,
};
use super::GitWorkspace;
use crate::diff_engine::{
    apply_selected_hunks, compute_diff_with_options, decode_normalized_blob_for_hunk,
    dominant_raw_eol, join_lines_like, line_has_raw_eol, normalize_lf, splice_raw_lines,
    split_lines_preserve_empty, split_raw_line_eol, split_raw_lines, DiffHighlightMode, DiffHunk,
    DiffIgnoreMode, DiffOptions, HunkKind, HunkSelection,
};
use crate::error::{VcsError, VcsResult};
use crate::git_cli::run_git_stdout;
use crate::merge3::merge_non_overlapping_blobs;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

fn strip_utf8_bom(bytes: &[u8]) -> (&[u8], bool) {
    match bytes.strip_prefix(UTF8_BOM) {
        Some(rest) => (rest, true),
        None => (bytes, false),
    }
}

fn prepend_utf8_bom_if(bytes: Vec<u8>, has_bom: bool) -> Vec<u8> {
    if !has_bom {
        return bytes;
    }
    let mut out = Vec::with_capacity(UTF8_BOM.len() + bytes.len());
    out.extend_from_slice(UTF8_BOM);
    out.extend_from_slice(&bytes);
    out
}

impl GitWorkspace {
    pub fn stage_file(&self, abs_path: &Path) -> VcsResult<()> {
        if !self.is_valid_worktree() || is_bare_repo(&self.workdir) {
            return Err(VcsError::from("Cannot stage files in a bare repository"));
        }
        let rel = self
            .to_rel_path(abs_path)
            .ok_or_else(|| VcsError::from("Path is outside Git repository"))?;
        if abs_path.exists() {
            run_git_stdout(&self.workdir, ["--literal-pathspecs", "add", "--", &rel])?;
        } else {
            run_git_stdout(
                &self.workdir,
                [
                    "--literal-pathspecs",
                    "update-index",
                    "--force-remove",
                    "--",
                    &rel,
                ],
            )?;
        }
        Ok(())
    }

    pub fn unstage_file(&self, abs_path: &Path) -> VcsResult<()> {
        if !self.is_valid_worktree() || is_bare_repo(&self.workdir) {
            return Err(VcsError::from("Cannot unstage files in a bare repository"));
        }
        let rel = self
            .to_rel_path(abs_path)
            .ok_or_else(|| VcsError::from("Path is outside Git repository"))?;
        restore_path_to_head_in_index(&self.workdir, &rel)
    }

    /// Returns the set of `HEAD vs Working` hunk IDs (matching [`crate::compute_diff`] and
    /// [`crate::compute_gutter_hunks`]) that are currently staged in `.git/index`.
    pub fn staged_hunk_ids(&self, abs_path: &Path, working_text: &str) -> HashSet<usize> {
        self.staged_hunk_ids_for_diff(abs_path, working_text, DiffOptions::default())
    }

    /// Returns the set of `HEAD vs Working` hunk IDs matching `compute_diff_with_options` with
    /// `diff_opts` that are currently staged in `.git/index`.
    pub fn staged_hunk_ids_for_diff(
        &self,
        abs_path: &Path,
        working_text: &str,
        diff_opts: DiffOptions,
    ) -> HashSet<usize> {
        let mut out = HashSet::new();
        if !self.is_valid_worktree() {
            return out;
        }
        let Some(rel) = self.to_rel_path(abs_path) else {
            return out;
        };
        let Some(index_text) = read_index_blob(&self.workdir, &rel) else {
            return out;
        };
        let head_rel = resolve_head_rel_for_staged_path(&self.workdir, &rel);
        let head_text = read_head_blob(&self.workdir, &head_rel).unwrap_or_default();
        let wt_norm = normalize_lf(working_text);
        let diff_head_wt = compute_diff_with_options(&head_text, &wt_norm, diff_opts);
        if index_text == wt_norm.as_ref() {
            for &idx in &diff_head_wt.changed_indices {
                out.insert(diff_head_wt.hunks[idx].id);
            }
            return out;
        }
        if index_text == head_text {
            return out;
        }

        let head_lines = split_lines_preserve_empty(&head_text);
        let index_lines = split_lines_preserve_empty(&index_text);
        let diff_idx_wt = compute_diff_with_options(&index_text, &wt_norm, diff_opts);
        for &idx in &diff_head_wt.changed_indices {
            let h = &diff_head_wt.hunks[idx];
            let has_unstaged_overlap = diff_idx_wt.changed_indices.iter().any(|&u_idx| {
                let u = &diff_idx_wt.hunks[u_idx];
                if h.right_start < h.right_end {
                    u.right_start < h.right_end && u.right_end > h.right_start
                } else {
                    // Pure deletion at `pos = h.right_start`: unstaged only if index still carries
                    // deleted lines at `pos` (exact `Removed`, strictly enclosing edit, or an
                    // adjacent `Modified` hunk whose index side still holds excess/deleted lines).
                    let pos = h.right_start;
                    match u.kind {
                        HunkKind::Removed => u.right_start == pos,
                        HunkKind::Added => u.right_start < pos && pos < u.right_end,
                        HunkKind::Modified => {
                            if u.right_start < pos && pos < u.right_end {
                                true
                            } else if u.right_start == pos || u.right_end == pos {
                                let idx_len = u.left_end.saturating_sub(u.left_start);
                                let wt_len = u.right_end.saturating_sub(u.right_start);
                                if idx_len > wt_len {
                                    true
                                } else {
                                    let del_lines = &head_lines[h.left_start..h.left_end];
                                    let idx_slice = &index_lines[u.left_start..u.left_end];
                                    if u.right_start == pos {
                                        slice_matches_prefix(idx_slice, del_lines, diff_opts.ignore)
                                    } else {
                                        slice_matches_suffix(idx_slice, del_lines, diff_opts.ignore)
                                    }
                                }
                            } else {
                                false
                            }
                        }
                        HunkKind::Unchanged => false,
                    }
                }
            });
            if !has_unstaged_overlap {
                out.insert(h.id);
            }
        }
        out
    }

    /// Stages a single explicit `HunkSelection` into `.git/index`, preserving raw bytes outside
    /// the selected change (encoding, line endings, and EOF newline state) and rejecting stale or
    /// conflicting index states without mutating `.git/index`.
    pub fn stage_hunk_selection(
        &self,
        abs_path: &Path,
        working_bytes_override: Option<&[u8]>,
        sel: &HunkSelection,
    ) -> VcsResult<()> {
        self.apply_hunk_selection_to_index(abs_path, working_bytes_override, sel, true)
    }

    /// Unstages a single explicit `HunkSelection` from `.git/index`, preserving raw bytes outside
    /// the selected change and rejecting stale or conflicting index states without mutating `.git/index`.
    pub fn unstage_hunk_selection(
        &self,
        abs_path: &Path,
        working_bytes_override: Option<&[u8]>,
        sel: &HunkSelection,
    ) -> VcsResult<()> {
        self.apply_hunk_selection_to_index(abs_path, working_bytes_override, sel, false)
    }

    fn apply_hunk_selection_to_index(
        &self,
        abs_path: &Path,
        working_bytes_override: Option<&[u8]>,
        sel: &HunkSelection,
        stage: bool,
    ) -> VcsResult<()> {
        if !self.is_valid_worktree() {
            return Err(VcsError::from("Not a valid Git repository"));
        }
        let rel = self
            .to_rel_path(abs_path)
            .ok_or_else(|| VcsError::from("Path is outside Git repository"))?;

        let head_rel = resolve_head_rel_for_staged_path(&self.workdir, &rel);
        let raw_head = read_raw_head_blob(&self.workdir, &head_rel);
        let head_bytes = raw_head.as_deref().unwrap_or(&[]);
        let raw_index = read_raw_index_blob(&self.workdir, &rel);
        let index_bytes = raw_index.as_deref().unwrap_or(head_bytes);
        let raw_work_bytes = resolve_working_bytes_for_hunk(abs_path, working_bytes_override)?;
        let work_blob_bytes = clean_working_bytes_for_git(&self.workdir, &rel, &raw_work_bytes)?;

        let updated_bytes = apply_hunk_selection_to_index_bytes(
            head_bytes,
            index_bytes,
            &work_blob_bytes,
            sel,
            stage,
        )
        .map_err(VcsError::Message)?;

        if !stage
            && head_rel == rel
            && raw_head
                .as_deref()
                .is_some_and(|hb| hb == updated_bytes.as_slice())
        {
            return restore_path_to_head_in_index(&self.workdir, &rel);
        }
        write_raw_blob_to_index(&self.workdir, None, &rel, &updated_bytes)
    }

    /// Stages a single `HEAD vs Working` hunk (`hunk_id`) into `.git/index` without modifying
    /// the working tree or discarding unrelated edits already present only in `.git/index`.
    pub fn stage_hunk(&self, abs_path: &Path, working_text: &str, hunk_id: usize) -> VcsResult<()> {
        self.apply_hunk_to_index(abs_path, working_text, hunk_id, true)
    }

    /// Unstages a single `HEAD vs Working` hunk (`hunk_id`) from `.git/index` while keeping
    /// the working tree and unrelated index-only edits intact.
    pub fn unstage_hunk(
        &self,
        abs_path: &Path,
        working_text: &str,
        hunk_id: usize,
    ) -> VcsResult<()> {
        self.apply_hunk_to_index(abs_path, working_text, hunk_id, false)
    }

    fn apply_hunk_to_index(
        &self,
        abs_path: &Path,
        working_text: &str,
        hunk_id: usize,
        stage: bool,
    ) -> VcsResult<()> {
        if !self.is_valid_worktree() {
            return Err(VcsError::from("Not a valid Git repository"));
        }
        let rel = self
            .to_rel_path(abs_path)
            .ok_or_else(|| VcsError::from("Path is outside Git repository"))?;

        let head_rel = resolve_head_rel_for_staged_path(&self.workdir, &rel);
        let raw_head = read_raw_head_blob(&self.workdir, &head_rel);
        let head_bytes = raw_head.as_deref().unwrap_or(&[]);
        let head_text = decode_blob_text(head_bytes);
        let wt_norm = normalize_lf(working_text);
        let disk_bytes = fs::read(abs_path).ok();
        let disk_matches = disk_bytes
            .as_deref()
            .is_some_and(|b| decode_blob_text(b) == wt_norm.as_ref());

        let diff_head_wt = compute_diff_with_options(
            &head_text,
            &wt_norm,
            DiffOptions {
                ignore: DiffIgnoreMode::DoNotIgnore,
                highlight: DiffHighlightMode::DoNotHighlight,
            },
        );
        let Some(target_hunk) = diff_head_wt
            .hunks
            .iter()
            .find(|h| h.kind != HunkKind::Unchanged && h.id == hunk_id)
        else {
            return Ok(());
        };
        let sel = HunkSelection::from_diff_hunk(&head_text, &wt_norm, target_hunk);
        if disk_matches {
            if let Some(ref db) = disk_bytes {
                return self.apply_hunk_selection_to_index(abs_path, Some(db), &sel, stage);
            }
        }

        let raw_index = read_raw_index_blob(&self.workdir, &rel);
        let index_text = raw_index
            .as_deref()
            .map_or_else(|| head_text.clone(), decode_blob_text);
        let new_index_text = if stage {
            let mut single_set = HashSet::new();
            single_set.insert(hunk_id);
            let single_hunk = apply_selected_hunks(&head_text, &wt_norm, &single_set);
            if index_text == head_text {
                single_hunk
            } else if let Some(merged) =
                merge_non_overlapping_blobs(&head_text, &index_text, &single_hunk)
            {
                merged
            } else {
                apply_head_hunk_override_to_index(
                    &head_text,
                    &index_text,
                    Some(&wt_norm),
                    target_hunk,
                )
            }
        } else {
            let updated =
                apply_head_hunk_override_to_index(&head_text, &index_text, None, target_hunk);
            if updated == head_text {
                return restore_path_to_head_in_index(&self.workdir, &rel);
            }
            updated
        };

        write_staged_text_to_index(
            &self.workdir,
            &rel,
            new_index_text,
            raw_index.as_deref().or(raw_head.as_deref()),
            working_text,
        )
    }
}

fn lines_equal_for_ignore(a: &str, b: &str, mode: DiffIgnoreMode) -> bool {
    match mode {
        DiffIgnoreMode::DoNotIgnore => a == b,
        DiffIgnoreMode::TrimWhitespaces => a.trim() == b.trim(),
        DiffIgnoreMode::IgnoreWhitespaces | DiffIgnoreMode::IgnoreWhitespacesAndEmptyLines => a
            .chars()
            .filter(|c| !c.is_whitespace())
            .eq(b.chars().filter(|c| !c.is_whitespace())),
    }
}

fn slice_matches_prefix(haystack: &[&str], prefix: &[&str], mode: DiffIgnoreMode) -> bool {
    !prefix.is_empty()
        && haystack.len() >= prefix.len()
        && haystack
            .iter()
            .zip(prefix.iter())
            .all(|(a, b)| lines_equal_for_ignore(a, b, mode))
}

fn slice_matches_suffix(haystack: &[&str], suffix: &[&str], mode: DiffIgnoreMode) -> bool {
    !suffix.is_empty()
        && haystack.len() >= suffix.len()
        && haystack[haystack.len() - suffix.len()..]
            .iter()
            .zip(suffix.iter())
            .all(|(a, b)| lines_equal_for_ignore(a, b, mode))
}

fn head_ranges_overlap(a_start: usize, a_end: usize, b_start: usize, b_end: usize) -> bool {
    if a_start == a_end && b_start == b_end {
        a_start == b_start
    } else if a_start == a_end {
        a_start >= b_start && a_start <= b_end
    } else if b_start == b_end {
        b_start >= a_start && b_start <= a_end
    } else {
        a_start < b_end && b_start < a_end
    }
}

/// Applies (`wt_opt = Some`) or reverts (`wt_opt = None`) a single `HEAD`-coordinate hunk against
/// `index_text` while preserving all non-overlapping `HEAD -> INDEX` edits verbatim.
fn apply_head_hunk_override_to_index(
    head_text: &str,
    index_text: &str,
    wt_opt: Option<&str>,
    target_hunk: &DiffHunk,
) -> String {
    let head_lines = split_lines_preserve_empty(head_text);
    let idx_lines = split_lines_preserve_empty(index_text);
    let wt_lines = wt_opt.map(split_lines_preserve_empty);

    let diff_head_idx = compute_diff_with_options(
        head_text,
        index_text,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::DoNotHighlight,
        },
    );

    let mut edits: Vec<(usize, usize, &[&str])> = Vec::new();
    for h in &diff_head_idx.hunks {
        if h.kind == HunkKind::Unchanged {
            continue;
        }
        if head_ranges_overlap(
            h.left_start,
            h.left_end,
            target_hunk.left_start,
            target_hunk.left_end,
        ) {
            continue;
        }
        edits.push((
            h.left_start,
            h.left_end,
            &idx_lines[h.right_start..h.right_end],
        ));
    }
    if let Some(ref wlines) = wt_lines {
        edits.push((
            target_hunk.left_start,
            target_hunk.left_end,
            &wlines[target_hunk.right_start..target_hunk.right_end],
        ));
    }
    edits.sort_by_key(|(s, e, _)| (*s, *e));

    let mut out: Vec<&str> = Vec::with_capacity(idx_lines.len().max(head_lines.len()));
    let mut cur = 0usize;
    for (ls, le, repl) in edits {
        let ls = ls.min(head_lines.len());
        let le = le.min(head_lines.len()).max(ls);
        if ls > cur {
            out.extend_from_slice(&head_lines[cur..ls]);
        }
        out.extend_from_slice(repl);
        cur = le.max(cur);
    }
    if cur < head_lines.len() {
        out.extend_from_slice(&head_lines[cur..]);
    }
    let nl_ref = wt_opt
        .filter(|w| !w.is_empty())
        .or_else(|| (!index_text.is_empty()).then_some(index_text))
        .unwrap_or(head_text);
    join_lines_like(nl_ref, &out)
}

fn find_unique_raw_subslice(haystack: &[&[u8]], needle: &[&[u8]]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    let mut found = None;
    for pos in 0..=haystack.len() - needle.len() {
        if &haystack[pos..pos + needle.len()] == needle {
            if found.is_some() {
                return None;
            }
            found = Some(pos);
        }
    }
    found
}

fn raw_changed_ops(head_raw: &[&[u8]], index_raw: &[&[u8]]) -> Vec<(usize, usize, usize, usize)> {
    let diff_ops = similar::capture_diff_slices(similar::Algorithm::Patience, head_raw, index_raw);
    let mut ops = Vec::new();
    for op in diff_ops {
        match op {
            similar::DiffOp::Equal { .. } => {}
            similar::DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => ops.push((old_index, old_index + old_len, new_index, new_index)),
            similar::DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => ops.push((old_index, old_index, new_index, new_index + new_len)),
            similar::DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => ops.push((
                old_index,
                old_index + old_len,
                new_index,
                new_index + new_len,
            )),
        }
    }
    ops
}

fn check_compatible_hunk_encodings(
    a: &[u8],
    b: &[u8],
    label_a: &str,
    label_b: &str,
) -> Result<(), String> {
    if a.is_empty() || b.is_empty() {
        return Ok(());
    }
    let (_, enc_a) = crag_core::FileEncoding::decode_auto(a);
    let (_, enc_b) = crag_core::FileEncoding::decode_auto(b);
    if enc_a == enc_b {
        return Ok(());
    }
    let non_ascii_a = a.iter().any(|&byte| byte >= 0x80);
    let non_ascii_b = b.iter().any(|&byte| byte >= 0x80);
    match (enc_a, enc_b) {
        // Pure-ASCII slices are byte-identical in UTF-8 and Windows-1252.
        (crag_core::FileEncoding::Utf8, crag_core::FileEncoding::Windows1252)
            if !non_ascii_a =>
        {
            Ok(())
        }
        (crag_core::FileEncoding::Windows1252, crag_core::FileEncoding::Utf8)
            if !non_ascii_b =>
        {
            Ok(())
        }
        _ => Err(format!(
            "Cannot apply partial hunk: file encoding changed between {label_a} ({}) and {label_b} ({}); stage the entire file instead",
            enc_a.label(),
            enc_b.label()
        )),
    }
}

pub(crate) fn apply_hunk_selection_to_index_bytes(
    head_bytes: &[u8],
    index_bytes: &[u8],
    work_bytes: &[u8],
    sel: &HunkSelection,
    stage: bool,
) -> Result<Vec<u8>, String> {
    if (!head_bytes.is_empty() && crag_core::is_likely_binary(head_bytes))
        || (!index_bytes.is_empty() && crag_core::is_likely_binary(index_bytes))
        || (!work_bytes.is_empty() && crag_core::is_likely_binary(work_bytes))
    {
        return Err("Partial hunk selection is not supported for binary files".to_string());
    }
    check_compatible_hunk_encodings(head_bytes, work_bytes, "HEAD", "working tree")?;
    check_compatible_hunk_encodings(head_bytes, index_bytes, "HEAD", "index")?;
    check_compatible_hunk_encodings(index_bytes, work_bytes, "index", "working tree")?;
    let head_text = decode_normalized_blob_for_hunk(head_bytes)?;
    let work_text = decode_normalized_blob_for_hunk(work_bytes)?;
    sel.validate_against_texts(&head_text, &work_text)?;

    let (head_body, head_has_bom) = strip_utf8_bom(head_bytes);
    let (index_body, index_has_bom) = strip_utf8_bom(index_bytes);
    let (work_body, work_has_bom) = strip_utf8_bom(work_bytes);
    let output_has_bom = if !index_bytes.is_empty() {
        index_has_bom
    } else if !head_bytes.is_empty() {
        head_has_bom
    } else {
        work_has_bom
    };

    let head_raw = split_raw_lines(head_body);
    let index_raw = split_raw_lines(index_body);
    let work_raw = split_raw_lines(work_body);
    let head_norm = split_lines_preserve_empty(&head_text);
    let work_norm = split_lines_preserve_empty(&work_text);
    if head_raw.len() != head_norm.len() || work_raw.len() != work_norm.len() {
        return Err("Cannot apply hunk faithfully: raw line structure mismatch".to_string());
    }
    if sel.left_end > head_raw.len() || sel.right_end > work_raw.len() {
        return Err("Stale hunk selection: raw line bounds exceeded".to_string());
    }

    let ops = raw_changed_ops(&head_raw, &index_raw);
    let overlapping: Vec<(usize, usize, usize, usize)> = ops
        .iter()
        .copied()
        .filter(|&(ls, le, _, _)| head_ranges_overlap(ls, le, sel.left_start, sel.left_end))
        .collect();

    let head_slice = &head_raw[sel.left_start..sel.left_end];
    let work_slice = &work_raw[sel.right_start..sel.right_end];

    let finish = |spliced: Vec<u8>| {
        let keep_bom = output_has_bom && !(spliced.is_empty() && !stage && head_bytes.is_empty());
        prepend_utf8_bom_if(spliced, keep_bom)
    };

    if stage {
        if let Some(&(h_ls, h_le, i_rs, i_re)) = overlapping.first() {
            if overlapping.len() == 1 && h_ls == sel.left_start && h_le == sel.left_end {
                if &index_raw[i_rs..i_re] == work_slice {
                    return Ok(index_bytes.to_vec());
                }
                return Ok(finish(splice_raw_lines(
                    &index_raw,
                    i_rs,
                    i_re,
                    &work_raw,
                    sel.right_start,
                    sel.right_end,
                )));
            }
            return Err(
                "Cannot apply hunk faithfully: conflicting changes already exist in index"
                    .to_string(),
            );
        }
        let mut delta: isize = 0;
        for &(ls, le, rs, re) in &ops {
            if le <= sel.left_start && (le < sel.left_start || ls < sel.left_start) {
                delta += (re - rs) as isize - (le - ls) as isize;
            }
        }
        let idx_s = (sel.left_start as isize + delta)
            .try_into()
            .map_err(|_| "Cannot apply hunk faithfully: index line offset underflow".to_string())?;
        let idx_e = (sel.left_end as isize + delta)
            .try_into()
            .map_err(|_| "Cannot apply hunk faithfully: index line offset underflow".to_string())?;
        if idx_e > index_raw.len() || &index_raw[idx_s..idx_e] != head_slice {
            return Err(
                "Cannot apply hunk faithfully: target range in index does not match HEAD"
                    .to_string(),
            );
        }
        return Ok(finish(splice_raw_lines(
            &index_raw,
            idx_s,
            idx_e,
            &work_raw,
            sel.right_start,
            sel.right_end,
        )));
    }

    // Unstage (`stage == false`)
    if overlapping.is_empty() {
        return Ok(index_bytes.to_vec());
    }
    if overlapping.len() > 1 {
        return Err(
            "Cannot unstage hunk faithfully: multiple conflicting hunks in index".to_string(),
        );
    }
    let (h_ls, h_le, i_rs, i_re) = overlapping[0];
    let (idx_s, idx_e) = if h_ls == sel.left_start && h_le == sel.left_end {
        if &index_raw[i_rs..i_re] != work_slice {
            return Err(
                "Cannot unstage hunk faithfully: index bytes do not match selected change"
                    .to_string(),
            );
        }
        (i_rs, i_re)
    } else if h_ls <= sel.left_start && sel.left_end <= h_le && !work_slice.is_empty() {
        let idx_slice = &index_raw[i_rs..i_re];
        if sel.left_start == h_ls && idx_slice.starts_with(work_slice) {
            (i_rs, i_rs + work_slice.len())
        } else if sel.left_end == h_le && idx_slice.ends_with(work_slice) {
            (i_re - work_slice.len(), i_re)
        } else if let Some(off) = find_unique_raw_subslice(idx_slice, work_slice) {
            (i_rs + off, i_rs + off + work_slice.len())
        } else {
            return Err(
                "Cannot unstage hunk faithfully: conflicting changes in staged region".to_string(),
            );
        }
    } else {
        return Err(
            "Cannot unstage hunk faithfully: overlapping staged changes differ from selection"
                .to_string(),
        );
    };

    let mut spliced = splice_raw_lines(
        &index_raw,
        idx_s,
        idx_e,
        &head_raw,
        sel.left_start,
        sel.left_end,
    );
    // Unstaging an EOF-append hunk after an under-terminated HEAD line leaves the separator EOL
    // attached to the preceding line unless we restore HEAD's missing EOF EOL.
    if sel.left_start == sel.left_end
        && sel.left_end == head_raw.len()
        && idx_e == index_raw.len()
        && idx_s > 0
        && sel.left_start > 0
        && !line_has_raw_eol(head_raw[sel.left_start - 1])
        && split_raw_line_eol(index_raw[idx_s - 1]).0 == head_raw[sel.left_start - 1]
    {
        let eol_len = split_raw_line_eol(&spliced).1.len();
        spliced.truncate(spliced.len().saturating_sub(eol_len));
    }
    Ok(finish(spliced))
}

pub(super) fn build_selected_hunks_raw_bytes(
    head_bytes: &[u8],
    work_bytes: &[u8],
    selected_hunk_ids: &HashSet<usize>,
) -> VcsResult<Vec<u8>> {
    if crag_core::is_likely_binary(work_bytes)
        || (!head_bytes.is_empty() && crag_core::is_likely_binary(head_bytes))
    {
        return Err(VcsError::from(
            "Partial hunk selection is not supported for binary files",
        ));
    }
    check_compatible_hunk_encodings(head_bytes, work_bytes, "HEAD", "working tree")
        .map_err(VcsError::Message)?;
    let head_text = decode_normalized_blob_for_hunk(head_bytes).map_err(VcsError::Message)?;
    let work_text = decode_normalized_blob_for_hunk(work_bytes).map_err(VcsError::Message)?;
    let (head_body, head_has_bom) = strip_utf8_bom(head_bytes);
    let (work_body, work_has_bom) = strip_utf8_bom(work_bytes);
    let output_has_bom = if !head_bytes.is_empty() {
        head_has_bom
    } else {
        work_has_bom
    };
    let head_raw = split_raw_lines(head_body);
    let work_raw = split_raw_lines(work_body);
    let head_norm = split_lines_preserve_empty(&head_text);
    let work_norm = split_lines_preserve_empty(&work_text);
    if head_raw.len() != head_norm.len() || work_raw.len() != work_norm.len() {
        return Err(VcsError::from(
            "Cannot apply partial hunk faithfully: raw line structure mismatch",
        ));
    }

    let diff = compute_diff_with_options(
        &head_text,
        &work_text,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::DoNotHighlight,
        },
    );
    let eol = dominant_raw_eol(if head_raw.is_empty() {
        &work_raw
    } else {
        &head_raw
    });
    let mut out = Vec::new();
    for h in &diff.hunks {
        if h.kind != HunkKind::Unchanged && selected_hunk_ids.contains(&h.id) {
            for &line in &work_raw[h.right_start..h.right_end] {
                if !out.is_empty() && !line_has_raw_eol(&out) {
                    out.extend_from_slice(eol);
                }
                out.extend_from_slice(line);
            }
        } else {
            for &line in &head_raw[h.left_start..h.left_end] {
                if !out.is_empty() && !line_has_raw_eol(&out) {
                    out.extend_from_slice(eol);
                }
                out.extend_from_slice(line);
            }
        }
    }
    let keep_bom = output_has_bom && (!out.is_empty() || head_has_bom);
    Ok(prepend_utf8_bom_if(out, keep_bom))
}

fn resolve_working_bytes_for_hunk(
    abs_path: &Path,
    working_bytes_override: Option<&[u8]>,
) -> VcsResult<Vec<u8>> {
    if let Some(b) = working_bytes_override {
        return Ok(b.to_vec());
    }
    if abs_path.exists() {
        return fs::read(abs_path)
            .map_err(|e| VcsError::Message(format!("Failed reading working file: {e}")));
    }
    Ok(Vec::new())
}
