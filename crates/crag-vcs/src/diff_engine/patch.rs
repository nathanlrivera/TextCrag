//! Line- and raw-byte-level hunk patching, rollback, and line splitting/joining helpers.

use super::{
    compute_diff_with_options, DiffHighlightMode, DiffHunk, DiffIgnoreMode, DiffOptions, HunkKind,
    HunkSelection,
};
use std::collections::HashSet;

pub(crate) use crag_core::normalize_to_lf as normalize_lf;

fn apply_hunk_lines(
    source: &str,
    target: &str,
    src_range: (usize, usize),
    dst_range: (usize, usize),
    append: bool,
) -> String {
    let src_lines = split_lines_preserve_empty(source);
    let mut dst_lines = split_lines_preserve_empty(target);
    let ss = src_range.0.min(src_lines.len());
    let se = src_range.1.min(src_lines.len()).max(ss);
    let replacement = &src_lines[ss..se];

    if append {
        let insert_at = dst_range.1.min(dst_lines.len());
        dst_lines.splice(insert_at..insert_at, replacement.iter().copied());
    } else {
        let ds = dst_range.0.min(dst_lines.len());
        let de = dst_range.1.min(dst_lines.len()).max(ds);
        dst_lines.splice(ds..de, replacement.iter().copied());
    }
    let nl_ref = if target.is_empty() { source } else { target };
    join_lines_like(nl_ref, &dst_lines)
}

/// Applies `hunk` from left -> right (replacing right's range with left's lines) or appends if `append == true`.
pub fn apply_hunk_left_to_right(left: &str, right: &str, hunk: &DiffHunk, append: bool) -> String {
    apply_hunk_lines(
        left,
        right,
        (hunk.left_start, hunk.left_end),
        (hunk.right_start, hunk.right_end),
        append,
    )
}

/// Applies `hunk` from right -> left (or appends if `append == true`).
pub fn apply_hunk_right_to_left(left: &str, right: &str, hunk: &DiffHunk, append: bool) -> String {
    apply_hunk_lines(
        right,
        left,
        (hunk.right_start, hunk.right_end),
        (hunk.left_start, hunk.left_end),
        append,
    )
}

/// `Ctrl+Alt+Z` — Rolls back a single gutter hunk in `current_text` back to `head_text`.
#[cfg(test)]
pub(crate) fn rollback_gutter_hunk(
    head_text: &str,
    current_text: &str,
    hunk_id: usize,
) -> Option<String> {
    let diff = compute_diff_with_options(
        head_text,
        current_text,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::DoNotHighlight,
        },
    );
    let hunk = diff.hunks.iter().find(|h| h.id == hunk_id)?;
    Some(apply_hunk_left_to_right(
        head_text,
        current_text,
        hunk,
        false,
    ))
}

/// Constructs the exact partial-staged file content by taking `base_text` (HEAD) and applying
/// ONLY the diff hunks whose `id` is in `selected_hunk_ids` from `working_text`.
pub(crate) fn apply_selected_hunks(
    base_text: &str,
    working_text: &str,
    selected_hunk_ids: &HashSet<usize>,
) -> String {
    let base_lines = split_lines_preserve_empty(base_text);
    let work_lines = split_lines_preserve_empty(working_text);
    let diff = compute_diff_with_options(
        base_text,
        working_text,
        DiffOptions {
            ignore: DiffIgnoreMode::DoNotIgnore,
            highlight: DiffHighlightMode::DoNotHighlight,
        },
    );

    let mut out: Vec<&str> = Vec::with_capacity(work_lines.len());
    for h in &diff.hunks {
        if h.kind != HunkKind::Unchanged && selected_hunk_ids.contains(&h.id) {
            out.extend_from_slice(&work_lines[h.right_start..h.right_end]);
        } else {
            out.extend_from_slice(&base_lines[h.left_start..h.left_end]);
        }
    }
    let nl_ref = if working_text.is_empty() {
        base_text
    } else {
        working_text
    };
    join_lines_like(nl_ref, &out)
}

pub(crate) fn split_raw_lines(bytes: &[u8]) -> Vec<&[u8]> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
            } else {
                i += 1;
            }
            lines.push(&bytes[start..i]);
            start = i;
        } else if bytes[i] == b'\n' {
            i += 1;
            lines.push(&bytes[start..i]);
            start = i;
        } else {
            i += 1;
        }
    }
    if start < bytes.len() {
        lines.push(&bytes[start..]);
    }
    lines
}

pub(crate) fn line_has_raw_eol(line: &[u8]) -> bool {
    line.ends_with(b"\n") || line.ends_with(b"\r")
}

pub(crate) fn dominant_raw_eol(lines: &[&[u8]]) -> &'static [u8] {
    let mut crlf = 0usize;
    let mut lf = 0usize;
    let mut cr = 0usize;
    for &l in lines {
        if l.ends_with(b"\r\n") {
            crlf += 1;
        } else if l.ends_with(b"\n") {
            lf += 1;
        } else if l.ends_with(b"\r") {
            cr += 1;
        }
    }
    if crlf > lf && crlf >= cr {
        b"\r\n"
    } else if cr > lf && cr > crlf {
        b"\r"
    } else {
        b"\n"
    }
}

pub(crate) fn splice_raw_lines(
    dst: &[&[u8]],
    dst_start: usize,
    dst_end: usize,
    src: &[&[u8]],
    src_start: usize,
    src_end: usize,
) -> Vec<u8> {
    let ds = dst_start.min(dst.len());
    let de = dst_end.min(dst.len()).max(ds);
    let ss = src_start.min(src.len());
    let se = src_end.min(src.len()).max(ss);
    let eol = dominant_raw_eol(if dst.is_empty() { src } else { dst });

    let mut out = Vec::new();
    for &line in &dst[..ds] {
        out.extend_from_slice(line);
    }
    if ss < se {
        // When appending after an EOF line that had no trailing EOL, add line separator first.
        if ds == dst.len() && ds > 0 && !line_has_raw_eol(dst[ds - 1]) {
            out.extend_from_slice(eol);
        }
        for (idx, &line) in src[ss..se].iter().enumerate() {
            let is_last_inserted = idx + 1 == se - ss;
            if is_last_inserted && de < dst.len() && !line_has_raw_eol(line) {
                out.extend_from_slice(line);
                out.extend_from_slice(eol);
            } else {
                out.extend_from_slice(line);
            }
        }
    }
    for &line in &dst[de..] {
        out.extend_from_slice(line);
    }
    out
}

pub(crate) fn split_raw_line_eol(line: &[u8]) -> (&[u8], &[u8]) {
    if let Some(s) = line.strip_suffix(b"\r\n") {
        (s, b"\r\n")
    } else if let Some(s) = line.strip_suffix(b"\n") {
        (s, b"\n")
    } else if let Some(s) = line.strip_suffix(b"\r") {
        (s, b"\r")
    } else {
        (line, b"")
    }
}

pub(crate) fn decode_normalized_blob_for_hunk(bytes: &[u8]) -> Result<String, String> {
    let (text, _, _) = decode_blob_for_hunk(bytes, None)?;
    Ok(text)
}

fn decode_blob_for_hunk(
    bytes: &[u8],
    encoding_override: Option<crag_core::FileEncoding>,
) -> Result<(String, crag_core::FileEncoding, bool), String> {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Err(format!(
            "Raw hunk patching is unsupported for {} encoding",
            crag_core::FileEncoding::Utf16Le.label()
        ));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Err(format!(
            "Raw hunk patching is unsupported for {} encoding",
            crag_core::FileEncoding::Utf16Be.label()
        ));
    }
    if let Some(enc) = encoding_override {
        if matches!(
            enc,
            crag_core::FileEncoding::Utf16Le | crag_core::FileEncoding::Utf16Be
        ) {
            return Err(format!(
                "Raw hunk patching is unsupported for {} encoding",
                enc.label()
            ));
        }
    }

    let (text, enc, had_errors) = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let (decoded, err) = crag_core::FileEncoding::Utf8Bom.decode_without_bom_with_errors(rest);
        (decoded, crag_core::FileEncoding::Utf8Bom, err)
    } else if let Some(enc) = encoding_override {
        let (decoded, err) = enc.decode_without_bom_with_errors(bytes);
        (decoded, enc, err)
    } else if let Ok(valid) = std::str::from_utf8(bytes) {
        (valid.to_owned(), crag_core::FileEncoding::Utf8, false)
    } else {
        let (decoded, err) =
            crag_core::FileEncoding::Windows1252.decode_without_bom_with_errors(bytes);
        (decoded, crag_core::FileEncoding::Windows1252, err)
    };

    let normalized = normalize_lf(&text).into_owned();
    Ok((normalized, enc, had_errors))
}

#[cfg(test)]
pub(crate) fn apply_hunk_selection_to_working_bytes(
    head_bytes: &[u8],
    working_bytes: &[u8],
    sel: &HunkSelection,
) -> Result<Vec<u8>, String> {
    apply_hunk_selection_to_working_bytes_with_encoding(head_bytes, working_bytes, None, sel)
}

/// Applies `sel` from `head_bytes` onto `working_bytes` using the worktree's encoding
/// (`working_encoding` when specified, otherwise auto-detected), transcoding hunk lines
/// faithfully and rejecting before writing if any character cannot be represented or decoded.
pub fn apply_hunk_selection_to_working_bytes_with_encoding(
    head_bytes: &[u8],
    working_bytes: &[u8],
    working_encoding: Option<crag_core::FileEncoding>,
    sel: &HunkSelection,
) -> Result<Vec<u8>, String> {
    let (head_text, head_enc, _) = decode_blob_for_hunk(head_bytes, None)?;
    let (working_text, work_enc, work_had_errors) =
        decode_blob_for_hunk(working_bytes, working_encoding)?;
    if work_had_errors {
        return Err(format!(
            "Cannot revert hunk faithfully: working file contains invalid {} byte sequence(s)",
            work_enc.label()
        ));
    }
    sel.validate_against_texts(&head_text, &working_text)?;

    let (head_body, head_has_utf8_bom) = match head_bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => (rest, true),
        None => (head_bytes, false),
    };
    let (work_body, work_has_utf8_bom) = match working_bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => (rest, true),
        None => (working_bytes, false),
    };

    let head_raw = split_raw_lines(head_body);
    let work_raw = split_raw_lines(work_body);
    let head_norm = split_lines_preserve_empty(&head_text);
    let work_norm = split_lines_preserve_empty(&working_text);
    if head_raw.len() != head_norm.len() || work_raw.len() != work_norm.len() {
        return Err("Cannot apply hunk faithfully: raw line structure mismatch".to_string());
    }
    if sel.left_end > head_raw.len() || sel.right_end > work_raw.len() {
        return Err("Stale hunk selection: raw line bounds exceeded".to_string());
    }

    let (target_enc, output_has_utf8_bom) = if working_bytes.is_empty() {
        working_encoding.map_or((head_enc, head_has_utf8_bom), |enc| {
            (enc, enc == crag_core::FileEncoding::Utf8Bom)
        })
    } else {
        (work_enc, work_has_utf8_bom)
    };
    let same_body_encoding = head_enc == target_enc
        || matches!(
            (head_enc, target_enc),
            (
                crag_core::FileEncoding::Utf8,
                crag_core::FileEncoding::Utf8Bom
            ) | (
                crag_core::FileEncoding::Utf8Bom,
                crag_core::FileEncoding::Utf8
            )
        );

    // If the working file is uniformly CRLF while the HEAD source bytes have no CRLF lines
    // (e.g. an LF object blob or normalized fallback), normalize spliced HEAD lines to CRLF
    // so reverting a hunk never injects bare LF into a CRLF checkout.
    let work_is_pure_crlf = work_raw.iter().any(|l| l.ends_with(b"\r\n"))
        && !work_raw
            .iter()
            .any(|l| l.ends_with(b"\n") && !l.ends_with(b"\r\n"));
    let head_has_crlf = head_raw.iter().any(|l| l.ends_with(b"\r\n"));

    let mut prepared_hunk: Vec<Vec<u8>> = Vec::with_capacity(sel.left_end - sel.left_start);
    for &line in &head_raw[sel.left_start..sel.left_end] {
        let (content, raw_eol) = split_raw_line_eol(line);
        let out_eol = if work_is_pure_crlf && !head_has_crlf && raw_eol == b"\n" {
            b"\r\n".as_slice()
        } else {
            raw_eol
        };
        let encoded_content: Vec<u8> = if same_body_encoding {
            if matches!(
                target_enc,
                crag_core::FileEncoding::Utf8 | crag_core::FileEncoding::Utf8Bom
            ) && std::str::from_utf8(content).is_err()
            {
                return Err(
                    "Cannot revert hunk faithfully: HEAD contains invalid UTF-8 byte sequence(s)"
                        .to_string(),
                );
            }
            content.to_vec()
        } else {
            let (decoded_line, had_err) = head_enc.decode_without_bom_with_errors(content);
            if had_err {
                return Err(format!(
                    "Cannot revert hunk faithfully: HEAD contains invalid {} byte sequence(s)",
                    head_enc.label()
                ));
            }
            let loss = target_enc.find_unrepresentable_chars(&decoded_line, 3);
            if !loss.is_lossless() {
                return Err(format!(
                    "Cannot revert hunk faithfully into {}: {}",
                    target_enc.label(),
                    loss.summary()
                ));
            }
            match target_enc {
                crag_core::FileEncoding::Utf8 | crag_core::FileEncoding::Utf8Bom => {
                    decoded_line.into_bytes()
                }
                other => other.encode_with_bom(&decoded_line, false),
            }
        };
        let mut out_line = Vec::with_capacity(encoded_content.len() + out_eol.len());
        out_line.extend_from_slice(&encoded_content);
        out_line.extend_from_slice(out_eol);
        prepared_hunk.push(out_line);
    }

    let prepared_slices: Vec<&[u8]> = prepared_hunk.iter().map(Vec::as_slice).collect();
    let spliced = splice_raw_lines(
        &work_raw,
        sel.right_start,
        sel.right_end,
        &prepared_slices,
        0,
        prepared_slices.len(),
    );
    if output_has_utf8_bom {
        let mut with_bom = Vec::with_capacity(3 + spliced.len());
        with_bom.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        with_bom.extend_from_slice(&spliced);
        Ok(with_bom)
    } else {
        Ok(spliced)
    }
}

pub fn rollback_hunk_selection_text(
    head_text: &str,
    current_text: &str,
    sel: &HunkSelection,
) -> Result<String, String> {
    sel.validate_against_texts(head_text, current_text)?;
    let head_lines = split_lines_preserve_empty(head_text);
    let mut current_lines = split_lines_preserve_empty(current_text);
    current_lines.splice(
        sel.right_start..sel.right_end,
        head_lines[sel.left_start..sel.left_end].iter().copied(),
    );
    let nl_ref = if current_text.is_empty() {
        head_text
    } else {
        current_text
    };
    Ok(join_lines_like(nl_ref, &current_lines))
}

pub(crate) fn split_lines_preserve_empty(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let stripped = text.strip_suffix('\n').unwrap_or(text);
    stripped.split('\n').collect()
}

pub(crate) fn join_lines_like<S: AsRef<str>>(reference: &str, lines: &[S]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let total_len: usize = lines
        .iter()
        .map(|s| s.as_ref().len())
        .sum::<usize>()
        .saturating_add(lines.len());
    let mut joined = String::with_capacity(total_len);
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            joined.push('\n');
        }
        joined.push_str(line.as_ref());
    }
    if reference.ends_with('\n') {
        joined.push('\n');
    }
    joined
}
