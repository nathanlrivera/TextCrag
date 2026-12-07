//! 3-Way Merge Conflict Resolver engine:
//! (*Local / Yours* | *Editable Result* | *Remote / Theirs*) with 1-click
//! `Apply Non-Conflicting Changes` and per-region accept/ignore resolution.

mod markers;
mod non_overlapping;

pub use non_overlapping::merge_non_overlapping_blobs;

use crate::diff_engine::{join_lines_like, normalize_lf, split_lines_preserve_empty};
use crag_core::{FileEncoding, LineEnding};
use similar::{Algorithm, DiffOp, TextDiff};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeRegionKind {
    Unchanged,
    CleanOurs,
    CleanTheirs,
    CleanBothSame,
    Conflict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeResolution {
    Pending,
    AcceptedLeft,
    AcceptedRight,
    AcceptedLeftThenRight,
    AcceptedRightThenLeft,
    Ignored,
}

#[derive(Debug, Clone)]
pub struct MergeRegion {
    pub id: usize,
    pub kind: MergeRegionKind,
    pub resolution: MergeResolution,
    pub base_lines: Vec<String>,
    pub ours_lines: Vec<String>,
    pub theirs_lines: Vec<String>,
    pub left_range: (usize, usize),
    pub center_range: (usize, usize),
    pub right_range: (usize, usize),
}

#[derive(Debug, Clone)]
pub struct ThreeWayDocument {
    pub left_ours: String,
    pub center_result: String,
    pub right_theirs: String,
    pub line_ending: LineEnding,
    pub encoding: FileEncoding,
    pub regions: Vec<MergeRegion>,
}

impl ThreeWayDocument {
    /// Builds a 3-way merge model directly from `(base, ours, theirs)` blobs.
    pub fn from_three_blobs(base: &str, ours: &str, theirs: &str) -> Self {
        Self::from_three_stages(Some(base), Some(ours), Some(theirs))
    }

    /// Builds a 3-way merge model from raw stage-1 (`base`), stage-2 (`ours`), and stage-3 (`theirs`)
    /// byte slices, auto-detecting and preserving non-UTF-8 text encodings (e.g. Windows-1252, UTF-16).
    pub fn from_three_stage_bytes(
        base: Option<&[u8]>,
        ours: Option<&[u8]>,
        theirs: Option<&[u8]>,
    ) -> Self {
        let decode_opt = |bytes: Option<&[u8]>| -> Option<(String, FileEncoding)> {
            bytes.map(FileEncoding::decode_auto)
        };
        let b_dec = decode_opt(base);
        let o_dec = decode_opt(ours);
        let t_dec = decode_opt(theirs);

        let encoding = [
            o_dec.as_ref().map(|(_, e)| *e),
            t_dec.as_ref().map(|(_, e)| *e),
            b_dec.as_ref().map(|(_, e)| *e),
        ]
        .into_iter()
        .flatten()
        .find(|&e| e != FileEncoding::Utf8)
        .unwrap_or(FileEncoding::Utf8);

        let mut doc = Self::from_three_stages(
            b_dec.as_ref().map(|(s, _)| s.as_str()),
            o_dec.as_ref().map(|(s, _)| s.as_str()),
            t_dec.as_ref().map(|(s, _)| s.as_str()),
        );
        doc.encoding = encoding;
        doc
    }

    /// Builds a 3-way merge model from optional stage-1 (`base`), stage-2 (`ours`), and stage-3 (`theirs`)
    /// blobs, preserving line endings and ensuring delete-vs-modify conflicts are never misclassified as clean.
    pub fn from_three_stages(base: Option<&str>, ours: Option<&str>, theirs: Option<&str>) -> Self {
        let le_sample = ours.or(theirs).or(base).unwrap_or("");
        let line_ending = LineEnding::detect(le_sample);

        let base_lf = normalize_lf(base.unwrap_or("")).into_owned();
        let ours_lf = normalize_lf(ours.unwrap_or("")).into_owned();
        let theirs_lf = normalize_lf(theirs.unwrap_or("")).into_owned();

        let b_lines: Vec<String> = split_lines_preserve_empty(&base_lf)
            .into_iter()
            .map(str::to_string)
            .collect();
        let o_lines: Vec<String> = split_lines_preserve_empty(&ours_lf)
            .into_iter()
            .map(str::to_string)
            .collect();
        let t_lines: Vec<String> = split_lines_preserve_empty(&theirs_lf)
            .into_iter()
            .map(str::to_string)
            .collect();

        // Collect edit ops relative to `base` from both sides.
        let b_refs: Vec<&str> = b_lines.iter().map(String::as_str).collect();
        let o_refs: Vec<&str> = o_lines.iter().map(String::as_str).collect();
        let t_refs: Vec<&str> = t_lines.iter().map(String::as_str).collect();

        let o_changes = collect_base_edits(&b_refs, &o_refs);
        let t_changes = collect_base_edits(&b_refs, &t_refs);

        // Partition `base` into synchronized intervals.
        let mut regions = Vec::new();
        let mut b_pos = 0usize;
        let mut o_pos = 0usize;
        let mut t_pos = 0usize;
        let mut oi = 0usize;
        let mut ti = 0usize;
        let mut id = 0usize;

        while oi < o_changes.len() || ti < t_changes.len() {
            let next_o = o_changes.get(oi).map_or(usize::MAX, |c| c.base_start);
            let next_t = t_changes.get(ti).map_or(usize::MAX, |c| c.base_start);
            let next_start = next_o.min(next_t);

            // Emit unchanged region before next change.
            if next_start > b_pos {
                let len = next_start - b_pos;
                let seg = b_lines[b_pos..next_start].to_vec();
                regions.push(MergeRegion {
                    id,
                    kind: MergeRegionKind::Unchanged,
                    resolution: MergeResolution::AcceptedLeft,
                    base_lines: seg.clone(),
                    ours_lines: seg.clone(),
                    theirs_lines: seg,
                    left_range: (o_pos, o_pos + len),
                    center_range: (0, 0),
                    right_range: (t_pos, t_pos + len),
                });
                id += 1;
                b_pos += len;
                o_pos += len;
                t_pos += len;
            }

            // Expand overlapping window across both sides.
            let mut win_end = next_start;
            let mut has_o = false;
            let mut has_t = false;
            let mut o_end_pos = o_pos;
            let mut t_end_pos = t_pos;

            loop {
                let mut grew = false;
                while oi < o_changes.len() && o_changes[oi].base_start <= win_end {
                    let c = &o_changes[oi];
                    win_end = win_end.max(c.base_end);
                    o_end_pos = c.side_end;
                    has_o = true;
                    oi += 1;
                    grew = true;
                }
                while ti < t_changes.len() && t_changes[ti].base_start <= win_end {
                    let c = &t_changes[ti];
                    win_end = win_end.max(c.base_end);
                    t_end_pos = c.side_end;
                    has_t = true;
                    ti += 1;
                    grew = true;
                }
                if !grew {
                    break;
                }
            }

            // Sync trailing base lines if one side didn't reach `win_end`.
            if has_o {
                let last_o_base_end = o_changes[oi - 1].base_end;
                if win_end > last_o_base_end {
                    o_end_pos += win_end - last_o_base_end;
                }
            } else {
                o_end_pos = o_pos + (win_end - b_pos);
            }
            if has_t {
                let last_t_base_end = t_changes[ti - 1].base_end;
                if win_end > last_t_base_end {
                    t_end_pos += win_end - last_t_base_end;
                }
            } else {
                t_end_pos = t_pos + (win_end - b_pos);
            }

            let base_seg = b_lines[b_pos..win_end.min(b_lines.len())].to_vec();
            let ours_seg = o_lines[o_pos..o_end_pos.min(o_lines.len())].to_vec();
            let theirs_seg = t_lines[t_pos..t_end_pos.min(t_lines.len())].to_vec();

            let kind = match (has_o, has_t) {
                (true, false) => MergeRegionKind::CleanOurs,
                (false, true) => MergeRegionKind::CleanTheirs,
                (true, true) if ours_seg == theirs_seg => MergeRegionKind::CleanBothSame,
                (true, true) => MergeRegionKind::Conflict,
                (false, false) => MergeRegionKind::Unchanged,
            };

            regions.push(MergeRegion {
                id,
                kind,
                resolution: if kind == MergeRegionKind::Unchanged {
                    MergeResolution::AcceptedLeft
                } else {
                    MergeResolution::Pending
                },
                base_lines: base_seg,
                ours_lines: ours_seg,
                theirs_lines: theirs_seg,
                left_range: (o_pos, o_end_pos.min(o_lines.len())),
                center_range: (0, 0),
                right_range: (t_pos, t_end_pos.min(t_lines.len())),
            });
            id += 1;
            b_pos = win_end;
            o_pos = o_end_pos.min(o_lines.len());
            t_pos = t_end_pos.min(t_lines.len());
        }

        // Trailing unchanged lines.
        if b_pos < b_lines.len() {
            let seg = b_lines[b_pos..].to_vec();
            let len = seg.len();
            regions.push(MergeRegion {
                id,
                kind: MergeRegionKind::Unchanged,
                resolution: MergeResolution::AcceptedLeft,
                base_lines: seg.clone(),
                ours_lines: seg.clone(),
                theirs_lines: seg,
                left_range: (o_pos, (o_pos + len).min(o_lines.len())),
                center_range: (0, 0),
                right_range: (t_pos, (t_pos + len).min(t_lines.len())),
            });
        }

        // Delete-vs-modify (one side deleted the file while the other side retained/modified it):
        // never misclassify as clean even when ancestor was empty or edits didn't overlap.
        let delete_vs_modify = base.is_some() && (ours.is_none() ^ theirs.is_none());
        let has_conflict = regions.iter().any(|r| r.kind == MergeRegionKind::Conflict);
        if delete_vs_modify && !has_conflict {
            regions = vec![MergeRegion {
                id: 0,
                kind: MergeRegionKind::Conflict,
                resolution: MergeResolution::Pending,
                base_lines: b_lines,
                ours_lines: o_lines.clone(),
                theirs_lines: t_lines.clone(),
                left_range: (0, o_lines.len()),
                center_range: (0, 0),
                right_range: (0, t_lines.len()),
            }];
        }

        let mut doc = Self {
            left_ours: ours_lf,
            center_result: String::new(),
            right_theirs: theirs_lf,
            line_ending,
            encoding: FileEncoding::Utf8,
            regions,
        };
        doc.rebuild_center();
        doc
    }

    /// Formats `text_lf` using the detected [`Self::line_ending`] so saving preserves `CRLF` vs `LF`.
    pub fn formatted_result(&self, text_lf: &str) -> String {
        let normalized = normalize_lf(text_lf);
        match self.line_ending {
            LineEnding::CrLf => normalized.replace('\n', "\r\n"),
            LineEnding::Cr => normalized.replace('\n', "\r"),
            LineEnding::Lf => normalized.into_owned(),
        }
    }

    /// Formats and encodes `text_lf` using both [`Self::line_ending`] and [`Self::encoding`].
    pub fn encode_resolved(&self, text_lf: &str) -> Vec<u8> {
        let formatted = self.formatted_result(text_lf);
        self.encoding.encode(&formatted)
    }

    /// Synchronizes `center_result` and every region's `center_range` with manual edits made in
    /// the editable center pane so subsequent hunk resolutions splice only their own target range
    /// without discarding unrelated manual edits.
    pub fn sync_center_from_text(&mut self, current_center: &str) {
        let current_lf = normalize_lf(current_center);
        if current_lf.as_ref() == self.center_result {
            return;
        }
        let old_lines = split_lines_preserve_empty(&self.center_result);
        let new_lines = split_lines_preserve_empty(&current_lf);
        let diff = TextDiff::configure()
            .algorithm(Algorithm::Patience)
            .diff_slices(&old_lines, &new_lines);
        let ops: Vec<DiffOp> = diff.ops().to_vec();
        let new_len = new_lines.len();

        let mut prev_end = 0usize;
        for r in &mut self.regions {
            let (os, oe) = r.center_range;
            let (mut ns, mut ne) = remap_center_range(&ops, os, oe, new_len);
            ns = ns.clamp(prev_end, new_len);
            ne = ne.clamp(ns, new_len);
            r.center_range = (ns, ne);
            prev_end = ne;
        }
        self.center_result = current_lf.into_owned();
    }

    /// Resolves all non-conflicting changes automatically (`CleanOurs`, `CleanTheirs`, `CleanBothSame`),
    /// splicing all resolved regions in a single pass so manual edits elsewhere in `center_result`
    /// remain intact.
    pub fn apply_non_conflicting_changes(&mut self) -> usize {
        let mut applied_indices = Vec::new();
        for (idx, r) in self.regions.iter_mut().enumerate() {
            if r.resolution == MergeResolution::Pending {
                match r.kind {
                    MergeRegionKind::CleanOurs | MergeRegionKind::CleanBothSame => {
                        r.resolution = MergeResolution::AcceptedLeft;
                        applied_indices.push(idx);
                    }
                    MergeRegionKind::CleanTheirs => {
                        r.resolution = MergeResolution::AcceptedRight;
                        applied_indices.push(idx);
                    }
                    MergeRegionKind::Unchanged | MergeRegionKind::Conflict => {}
                }
            }
        }
        let count = applied_indices.len();
        self.splice_regions_in_center(&applied_indices);
        count
    }

    pub fn resolve_region(&mut self, region_id: usize, resolution: MergeResolution) -> bool {
        if let Some(idx) = self.regions.iter().position(|r| r.id == region_id) {
            self.regions[idx].resolution = resolution;
            self.splice_regions_in_center(&[idx]);
            true
        } else {
            false
        }
    }

    fn splice_regions_in_center(&mut self, region_indices: &[usize]) {
        if region_indices.is_empty() {
            return;
        }
        let old_lines = split_lines_preserve_empty(&self.center_result);
        let mut new_lines: Vec<&str> = Vec::with_capacity(old_lines.len());
        let mut new_ranges: Vec<(usize, usize)> = Vec::with_capacity(self.regions.len());
        let mut cursor = 0usize;
        let mut delta: isize = 0;
        let mut next_target = 0usize;

        for (idx, region) in self.regions.iter().enumerate() {
            let (raw_s, raw_e) = region.center_range;
            if region_indices.get(next_target) == Some(&idx) {
                next_target += 1;
                let s = raw_s.min(old_lines.len()).max(cursor);
                let e = raw_e.min(old_lines.len()).max(s);
                new_lines.extend_from_slice(&old_lines[cursor..s]);
                let new_start = new_lines.len();
                push_region_resolved_lines(region, &mut new_lines);
                let new_end = new_lines.len();
                new_ranges.push((new_start, new_end));
                delta += (new_end - new_start) as isize - (e - s) as isize;
                cursor = e;
            } else {
                new_ranges.push((
                    (raw_s as isize + delta).max(0) as usize,
                    (raw_e as isize + delta).max(0) as usize,
                ));
            }
        }
        new_lines.extend_from_slice(&old_lines[cursor..]);

        let nl_ref = if !self.center_result.is_empty() {
            self.center_result.as_str()
        } else if !self.left_ours.is_empty() {
            self.left_ours.as_str()
        } else {
            self.right_theirs.as_str()
        };
        let updated = join_lines_like(nl_ref, &new_lines);
        self.center_result = updated;
        for (region, range) in self.regions.iter_mut().zip(new_ranges) {
            region.center_range = range;
        }
    }

    pub fn unresolved_conflict_count(&self) -> usize {
        self.regions
            .iter()
            .filter(|r| {
                r.kind == MergeRegionKind::Conflict && r.resolution == MergeResolution::Pending
            })
            .count()
    }

    pub fn pending_change_count(&self) -> usize {
        self.regions
            .iter()
            .filter(|r| {
                r.kind != MergeRegionKind::Unchanged && r.resolution == MergeResolution::Pending
            })
            .count()
    }

    pub fn rebuild_center(&mut self) {
        let mut center_lines: Vec<&str> = Vec::new();
        let mut new_ranges: Vec<(usize, usize)> = Vec::with_capacity(self.regions.len());
        for r in &self.regions {
            let start = center_lines.len();
            push_region_resolved_lines(r, &mut center_lines);
            let end = center_lines.len();
            new_ranges.push((start, end));
        }
        let nl_ref = if self.left_ours.is_empty() {
            &self.right_theirs
        } else {
            &self.left_ours
        };
        let joined = join_lines_like(nl_ref, &center_lines);
        self.center_result = joined;
        for (r, range) in self.regions.iter_mut().zip(new_ranges) {
            r.center_range = range;
        }
    }
}

struct BaseEdit {
    base_start: usize,
    base_end: usize,
    side_end: usize,
}

fn push_region_resolved_lines<'a>(r: &'a MergeRegion, out: &mut Vec<&'a str>) {
    match r.resolution {
        MergeResolution::Pending | MergeResolution::Ignored => {
            out.extend(r.base_lines.iter().map(String::as_str));
        }
        MergeResolution::AcceptedLeft => {
            out.extend(r.ours_lines.iter().map(String::as_str));
        }
        MergeResolution::AcceptedRight => {
            out.extend(r.theirs_lines.iter().map(String::as_str));
        }
        MergeResolution::AcceptedLeftThenRight => {
            out.extend(r.ours_lines.iter().map(String::as_str));
            out.extend(r.theirs_lines.iter().map(String::as_str));
        }
        MergeResolution::AcceptedRightThenLeft => {
            out.extend(r.theirs_lines.iter().map(String::as_str));
            out.extend(r.ours_lines.iter().map(String::as_str));
        }
    }
}

fn remap_center_range(ops: &[DiffOp], os: usize, oe: usize, new_len: usize) -> (usize, usize) {
    if os == oe {
        let mut mapped = 0usize;
        for op in ops {
            match *op {
                DiffOp::Equal {
                    old_index,
                    new_index,
                    len,
                } => {
                    if os <= old_index + len {
                        let p = new_index + os.saturating_sub(old_index);
                        return (p.min(new_len), p.min(new_len));
                    }
                    mapped = new_index + len;
                }
                DiffOp::Delete {
                    old_index,
                    old_len,
                    new_index,
                } => {
                    if os <= old_index + old_len {
                        let p = new_index.min(new_len);
                        return (p, p);
                    }
                    mapped = new_index;
                }
                DiffOp::Replace {
                    old_index,
                    old_len,
                    new_index,
                    new_len: rn,
                } => {
                    if os <= old_index + old_len {
                        let p = if os == old_index {
                            new_index
                        } else {
                            new_index + rn
                        }
                        .min(new_len);
                        return (p, p);
                    }
                    mapped = new_index + rn;
                }
                DiffOp::Insert {
                    old_index,
                    new_index,
                    new_len: rn,
                } => {
                    if os == old_index {
                        let p = new_index.min(new_len);
                        return (p, p);
                    }
                    mapped = new_index + rn;
                }
            }
        }
        let p = mapped.min(new_len);
        return (p, p);
    }

    let mut ns = None;
    let mut ne = None;
    let last_old = oe - 1;
    for op in ops {
        match *op {
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                if ns.is_none() && os >= old_index && os < old_index + len {
                    ns = Some(new_index + (os - old_index));
                }
                if last_old >= old_index && last_old < old_index + len {
                    ne = Some(new_index + (oe - old_index));
                }
            }
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len: rn,
            } => {
                if ns.is_none() && os >= old_index && os < old_index + old_len {
                    ns = Some(new_index);
                }
                if last_old >= old_index && last_old < old_index + old_len {
                    ne = Some(new_index + rn);
                }
            }
            DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => {
                if ns.is_none() && os >= old_index && os < old_index + old_len {
                    ns = Some(new_index);
                }
                if last_old >= old_index && last_old < old_index + old_len {
                    ne = Some(new_index);
                }
            }
            DiffOp::Insert { .. } => {}
        }
    }
    let s = ns.unwrap_or(new_len).min(new_len);
    let e = ne.unwrap_or(s).max(s).min(new_len);
    (s, e)
}

fn collect_base_edits(base: &[&str], side: &[&str]) -> Vec<BaseEdit> {
    let diff = TextDiff::configure()
        .algorithm(Algorithm::Patience)
        .diff_slices(base, side);
    let mut out = Vec::new();
    for op in diff.ops() {
        match *op {
            DiffOp::Equal { .. } => {}
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => {
                out.push(BaseEdit {
                    base_start: old_index,
                    base_end: old_index,
                    side_end: new_index + new_len,
                });
            }
            DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => {
                out.push(BaseEdit {
                    base_start: old_index,
                    base_end: old_index + old_len,
                    side_end: new_index,
                });
            }
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                out.push(BaseEdit {
                    base_start: old_index,
                    base_end: old_index + old_len,
                    side_end: new_index + new_len,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
