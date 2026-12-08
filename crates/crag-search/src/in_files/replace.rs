//! Multi-file replace computation with stale-content protection and original EOL/encoding preservation.

use super::{content_hash, FileSearchMatch};
use crate::in_file::{build_regex, expand_replacement, SearchOptions};
use crag_core::{canonicalize_loose, is_likely_binary, DiskSnapshot, FileEncoding, LineEnding};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read as _;
use std::path::PathBuf;

fn normalize_with_raw_map(raw: &str) -> (String, Vec<usize>) {
    let mut norm = String::with_capacity(raw.len());
    let mut map = Vec::with_capacity(raw.len() + 1);
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            map.push(i);
            norm.push('\n');
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
            } else {
                i += 1;
            }
        } else {
            let ch = raw[i..].chars().next().unwrap_or('\0');
            let len = ch.len_utf8();
            for b in 0..len {
                map.push(i + b);
            }
            norm.push(ch);
            i += len;
        }
    }
    map.push(bytes.len());
    (norm, map)
}

fn apply_line_ending_to_replacement(expanded: &str, le: LineEnding) -> Cow<'_, str> {
    if le == LineEnding::Lf || !expanded.contains('\n') {
        return Cow::Borrowed(expanded);
    }
    let mut out = String::with_capacity(expanded.len() + 8);
    let mut prev_cr = false;
    for ch in expanded.chars() {
        if ch == '\n' && !prev_cr {
            out.push_str(le.as_str());
        } else {
            out.push(ch);
        }
        prev_cr = ch == '\r';
    }
    Cow::Owned(out)
}

#[derive(Debug, Clone)]
pub struct MultiFileReplaceOutcome {
    pub path: PathBuf,
    pub after_text: String,
    pub(crate) after_raw_text: Option<String>,
    pub replacements: usize,
    pub(crate) line_ending: LineEnding,
    pub encoding: FileEncoding,
    pub stale_skipped: bool,
    pub decode_error_skipped: bool,
    pub unrepresentable_skipped: bool,
    pub disk_snapshot: Option<DiskSnapshot>,
}

impl MultiFileReplaceOutcome {
    /// Serializes `after_text` using the file's original line ending and text encoding.
    pub fn serialize_after_bytes(&self) -> Vec<u8> {
        if let Some(ref raw) = self.after_raw_text {
            return self.encoding.encode(raw);
        }
        let with_le: Cow<'_, str> = if self.line_ending == LineEnding::Lf {
            Cow::Borrowed(self.after_text.as_str())
        } else {
            Cow::Owned(self.after_text.replace('\n', self.line_ending.as_str()))
        };
        self.encoding.encode(&with_le)
    }
}

/// Replaces non-excluded matches across files, returning per-file replacement outcomes so the caller
/// can update open VFS buffers and write disk files.
pub fn compute_replace_in_files(
    matches: &[FileSearchMatch],
    excluded_indices: &HashSet<usize>,
    opts: &SearchOptions,
    replacement: &str,
    open_buffers: &HashMap<PathBuf, String>,
) -> Result<Vec<MultiFileReplaceOutcome>, regex::Error> {
    let re = build_regex(opts)?;
    let canon_open: HashMap<PathBuf, &str> = open_buffers
        .iter()
        .map(|(p, txt)| (canonicalize_loose(p), txt.as_str()))
        .collect();
    let mut by_file: HashMap<PathBuf, Vec<&FileSearchMatch>> = HashMap::new();
    for (idx, m) in matches.iter().enumerate() {
        if !excluded_indices.contains(&idx) {
            by_file
                .entry(canonicalize_loose(&m.path))
                .or_default()
                .push(m);
        }
    }

    let mut outcomes = Vec::new();
    for (path, mut file_matches) in by_file {
        let (before_text, raw_state, line_ending, encoding, disk_snapshot) = if let Some(&mem) =
            canon_open.get(&path)
        {
            let le = LineEnding::detect(mem);
            let (normalized, raw_map) = if mem.contains('\r') {
                let (n, map) = normalize_with_raw_map(mem);
                (n, Some((mem.to_string(), map)))
            } else {
                (mem.to_string(), None)
            };
            (normalized, raw_map, le, FileEncoding::Utf8, None)
        } else {
            let Ok(mut file) = fs::File::open(&path) else {
                continue;
            };
            let meta = file.metadata().ok();
            let mut bytes = Vec::new();
            if file.read_to_end(&mut bytes).is_err() {
                continue;
            }
            let snap = Some(DiskSnapshot::from_bytes_and_meta(&bytes, meta.as_ref()));
            if is_likely_binary(&bytes) {
                continue;
            }
            let (decoded, enc, had_decode_errors) = FileEncoding::decode_auto_with_errors(&bytes);
            let le = LineEnding::detect(&decoded);
            if had_decode_errors {
                outcomes.push(MultiFileReplaceOutcome {
                    path,
                    after_text: String::new(),
                    after_raw_text: None,
                    replacements: 0,
                    line_ending: le,
                    encoding: enc,
                    stale_skipped: false,
                    decode_error_skipped: true,
                    unrepresentable_skipped: false,
                    disk_snapshot: snap,
                });
                continue;
            }
            let (normalized, raw_map) = if decoded.contains('\r') {
                let (n, map) = normalize_with_raw_map(&decoded);
                (n, Some((decoded, map)))
            } else {
                (decoded, None)
            };
            (normalized, raw_map, le, enc, snap)
        };

        let current_hash = content_hash(&before_text);
        if file_matches
            .iter()
            .any(|m| m.source_hash.is_some_and(|h| h != current_hash))
        {
            outcomes.push(MultiFileReplaceOutcome {
                path,
                after_text: before_text,
                after_raw_text: None,
                replacements: 0,
                line_ending,
                encoding,
                stale_skipped: true,
                decode_error_skipped: false,
                unrepresentable_skipped: false,
                disk_snapshot,
            });
            continue;
        }

        file_matches.sort_by(|a, b| {
            b.byte_start
                .cmp(&a.byte_start)
                .then_with(|| b.byte_end.cmp(&a.byte_end))
        });
        let mut after_text = before_text.clone();
        let mut raw_pair = raw_state;
        let mut count = 0usize;
        let mut stale_mismatch = false;
        let mut last_applied_start = usize::MAX;
        for m in file_matches {
            if m.byte_end > last_applied_start && last_applied_start != usize::MAX {
                continue;
            }
            if m.byte_end <= before_text.len()
                && m.byte_start <= m.byte_end
                && before_text.is_char_boundary(m.byte_start)
                && before_text.is_char_boundary(m.byte_end)
            {
                let slice = &before_text[m.byte_start..m.byte_end];
                if slice != m.matched_text {
                    stale_mismatch = true;
                    continue;
                }
                let caps = if opts.use_regex {
                    let c = re.captures_at(&before_text, m.byte_start);
                    if !c
                        .as_ref()
                        .and_then(|c| c.get(0))
                        .is_some_and(|g| g.start() == m.byte_start && g.end() == m.byte_end)
                    {
                        stale_mismatch = true;
                        continue;
                    }
                    c
                } else {
                    None
                };
                let raw_expanded = expand_replacement(
                    slice,
                    caps.as_ref(),
                    replacement,
                    opts.use_regex,
                    opts.preserve_case,
                );
                let expanded = crag_core::normalize_to_lf(&raw_expanded);
                after_text.replace_range(m.byte_start..m.byte_end, &expanded);
                if let Some((ref mut raw_text, ref raw_map)) = raw_pair {
                    if let (Some(&rs), Some(&re_idx)) =
                        (raw_map.get(m.byte_start), raw_map.get(m.byte_end))
                    {
                        if rs <= re_idx
                            && re_idx <= raw_text.len()
                            && raw_text.is_char_boundary(rs)
                            && raw_text.is_char_boundary(re_idx)
                        {
                            let raw_expanded =
                                apply_line_ending_to_replacement(&expanded, line_ending);
                            raw_text.replace_range(rs..re_idx, &raw_expanded);
                        }
                    }
                }
                last_applied_start = m.byte_start;
                count += 1;
            } else {
                stale_mismatch = true;
            }
        }
        if count > 0 && after_text != before_text {
            if !encoding.is_unicode()
                && !encoding
                    .find_unrepresentable_chars(&after_text, 1)
                    .is_lossless()
            {
                outcomes.push(MultiFileReplaceOutcome {
                    path,
                    after_text: before_text,
                    after_raw_text: None,
                    replacements: 0,
                    line_ending,
                    encoding,
                    stale_skipped: false,
                    decode_error_skipped: false,
                    unrepresentable_skipped: true,
                    disk_snapshot,
                });
            } else {
                outcomes.push(MultiFileReplaceOutcome {
                    path,
                    after_text,
                    after_raw_text: raw_pair.map(|(raw, _)| raw),
                    replacements: count,
                    line_ending,
                    encoding,
                    stale_skipped: false,
                    decode_error_skipped: false,
                    unrepresentable_skipped: false,
                    disk_snapshot,
                });
            }
        } else if stale_mismatch && count == 0 {
            outcomes.push(MultiFileReplaceOutcome {
                path,
                after_text: before_text,
                after_raw_text: None,
                replacements: 0,
                line_ending,
                encoding,
                stale_skipped: true,
                decode_error_skipped: false,
                unrepresentable_skipped: false,
                disk_snapshot,
            });
        }
    }
    outcomes.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(outcomes)
}
