//! Conflict-marker (`<<<<<<<` / `|||||||` / `=======` / `>>>>>>>`) parser for [`ThreeWayDocument`].

use super::{MergeRegion, MergeRegionKind, MergeResolution, ThreeWayDocument};
use crate::diff_engine::{join_lines_like, normalize_lf, split_lines_preserve_empty};
use crag_core::{FileEncoding, LineEnding};

impl ThreeWayDocument {
    /// Builds a 3-way merge model from raw bytes containing Git conflict markers,
    /// preserving the detected file encoding.
    pub fn from_conflict_marker_bytes(raw: &[u8]) -> Self {
        let (decoded, enc) = FileEncoding::decode_auto(raw);
        let mut doc = Self::from_conflict_markers(&decoded);
        doc.encoding = enc;
        doc
    }

    /// Parses standard Git 2-way (`<<<<<<<` / `=======` / `>>>>>>>`) and `diff3`
    /// (`<<<<<<<` / `|||||||` / `=======` / `>>>>>>>`) conflict markers directly into regions
    /// so marked conflict blocks are never misclassified as clean.
    ///
    /// If a conflict marker block is unclosed at EOF, its buffered raw lines are flushed as
    /// unchanged text so no content is silently dropped.
    pub fn from_conflict_markers(conflicted: &str) -> Self {
        let line_ending = LineEnding::detect(conflicted);
        let norm = normalize_lf(conflicted);
        let mut ours_all: Vec<String> = Vec::new();
        let mut theirs_all: Vec<String> = Vec::new();
        let mut regions: Vec<MergeRegion> = Vec::new();

        enum Mode {
            Normal,
            Ours,
            Base,
            Theirs,
        }
        let mut mode = Mode::Normal;
        let mut cur_unchanged: Vec<String> = Vec::new();
        let mut cur_raw: Vec<String> = Vec::new();
        let mut cur_ours: Vec<String> = Vec::new();
        let mut cur_base: Vec<String> = Vec::new();
        let mut cur_theirs: Vec<String> = Vec::new();
        let mut next_id = 0usize;

        let flush_unchanged = |unchanged: &mut Vec<String>,
                               ours_all: &mut Vec<String>,
                               theirs_all: &mut Vec<String>,
                               regions: &mut Vec<MergeRegion>,
                               next_id: &mut usize| {
            if unchanged.is_empty() {
                return;
            }
            let seg = std::mem::take(unchanged);
            let l0 = ours_all.len();
            let r0 = theirs_all.len();
            ours_all.extend(seg.iter().cloned());
            theirs_all.extend(seg.iter().cloned());
            regions.push(MergeRegion {
                id: *next_id,
                kind: MergeRegionKind::Unchanged,
                resolution: MergeResolution::AcceptedLeft,
                base_lines: seg.clone(),
                ours_lines: seg.clone(),
                theirs_lines: seg,
                left_range: (l0, ours_all.len()),
                center_range: (0, 0),
                right_range: (r0, theirs_all.len()),
            });
            *next_id += 1;
        };

        for line in split_lines_preserve_empty(&norm) {
            if matches!(mode, Mode::Normal) && line.starts_with("<<<<<<<") {
                flush_unchanged(
                    &mut cur_unchanged,
                    &mut ours_all,
                    &mut theirs_all,
                    &mut regions,
                    &mut next_id,
                );
                cur_raw.clear();
                cur_raw.push(line.to_string());
                cur_ours.clear();
                cur_base.clear();
                cur_theirs.clear();
                mode = Mode::Ours;
            } else if matches!(mode, Mode::Ours) && line.starts_with("|||||||") {
                cur_raw.push(line.to_string());
                mode = Mode::Base;
            } else if matches!(mode, Mode::Ours | Mode::Base)
                && line.trim_end_matches('\r') == "======="
            {
                cur_raw.push(line.to_string());
                mode = Mode::Theirs;
            } else if matches!(mode, Mode::Theirs) && line.starts_with(">>>>>>>") {
                let l0 = ours_all.len();
                let r0 = theirs_all.len();
                let o_seg = std::mem::take(&mut cur_ours);
                let b_seg = std::mem::take(&mut cur_base);
                let t_seg = std::mem::take(&mut cur_theirs);
                cur_raw.clear();
                ours_all.extend(o_seg.iter().cloned());
                theirs_all.extend(t_seg.iter().cloned());
                regions.push(MergeRegion {
                    id: next_id,
                    kind: MergeRegionKind::Conflict,
                    resolution: MergeResolution::Pending,
                    base_lines: b_seg,
                    ours_lines: o_seg,
                    theirs_lines: t_seg,
                    left_range: (l0, ours_all.len()),
                    center_range: (0, 0),
                    right_range: (r0, theirs_all.len()),
                });
                next_id += 1;
                mode = Mode::Normal;
            } else {
                match mode {
                    Mode::Normal => cur_unchanged.push(line.to_string()),
                    Mode::Ours => {
                        cur_raw.push(line.to_string());
                        cur_ours.push(line.to_string());
                    }
                    Mode::Base => {
                        cur_raw.push(line.to_string());
                        cur_base.push(line.to_string());
                    }
                    Mode::Theirs => {
                        cur_raw.push(line.to_string());
                        cur_theirs.push(line.to_string());
                    }
                }
            }
        }
        if !matches!(mode, Mode::Normal) {
            cur_unchanged.append(&mut cur_raw);
        }
        flush_unchanged(
            &mut cur_unchanged,
            &mut ours_all,
            &mut theirs_all,
            &mut regions,
            &mut next_id,
        );

        let left_ours = join_lines_like(&norm, &ours_all);
        let right_theirs = join_lines_like(&norm, &theirs_all);
        let mut doc = Self {
            left_ours,
            center_result: String::new(),
            right_theirs,
            line_ending,
            encoding: FileEncoding::Utf8,
            regions,
        };
        doc.rebuild_center();
        doc
    }
}
