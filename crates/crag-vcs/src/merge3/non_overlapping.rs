//! Strict non-overlapping 3-way line merge helper.

use similar::{Algorithm, DiffOp, TextDiff};

#[derive(Clone, Copy)]
struct SideEdit {
    b_start: usize,
    b_end: usize,
    s_start: usize,
    s_end: usize,
}

fn split_keep_nl(s: &str) -> Vec<&str> {
    if s.is_empty() {
        Vec::new()
    } else {
        s.split_inclusive('\n').collect()
    }
}

fn collect_side_edits(b_lines: &[&str], side: &[&str]) -> Vec<SideEdit> {
    let diff = TextDiff::configure()
        .algorithm(Algorithm::Patience)
        .diff_slices(b_lines, side);
    let mut edits = Vec::new();
    for op in diff.ops() {
        match *op {
            DiffOp::Equal { .. } => {}
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => edits.push(SideEdit {
                b_start: old_index,
                b_end: old_index,
                s_start: new_index,
                s_end: new_index + new_len,
            }),
            DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => edits.push(SideEdit {
                b_start: old_index,
                b_end: old_index + old_len,
                s_start: new_index,
                s_end: new_index,
            }),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => edits.push(SideEdit {
                b_start: old_index,
                b_end: old_index + old_len,
                s_start: new_index,
                s_end: new_index + new_len,
            }),
        }
    }
    edits
}

fn edits_overlap(a: SideEdit, b: SideEdit) -> bool {
    let (first, second) = if a.b_start <= b.b_start {
        (a, b)
    } else {
        (b, a)
    };
    second.b_start < first.b_end
        || (first.b_start == first.b_end && first.b_start == second.b_start)
        || (second.b_start == second.b_end && second.b_start == first.b_end)
}

/// Attempts a strict non-overlapping 3-way line merge of `ours` and `theirs` against `base`.
///
/// Adjacent non-empty line edits (for example line 1 vs line 2 in a 2-line file) are merged
/// cleanly. Identical overlapping edits are kept once. Returns `None` if any edits conflict
/// (overlapping base ranges, or an insertion touching another edit's boundary).
pub fn merge_non_overlapping_blobs(base: &str, ours: &str, theirs: &str) -> Option<String> {
    if ours == base {
        return Some(theirs.to_string());
    }
    if theirs == base || ours == theirs {
        return Some(ours.to_string());
    }

    let b_lines = split_keep_nl(base);
    let o_lines = split_keep_nl(ours);
    let t_lines = split_keep_nl(theirs);

    let o_edits = collect_side_edits(&b_lines, &o_lines);
    let t_edits = collect_side_edits(&b_lines, &t_lines);

    let mut out = String::with_capacity(base.len().max(ours.len()).max(theirs.len()));
    let mut b_pos = 0usize;
    let mut oi = 0usize;
    let mut ti = 0usize;

    while oi < o_edits.len() || ti < t_edits.len() {
        match (o_edits.get(oi).copied(), t_edits.get(ti).copied()) {
            (Some(oe), Some(te)) if edits_overlap(oe, te) => {
                if oe.b_start == te.b_start
                    && oe.b_end == te.b_end
                    && o_lines[oe.s_start..oe.s_end] == t_lines[te.s_start..te.s_end]
                {
                    for s in &b_lines[b_pos..oe.b_start] {
                        out.push_str(s);
                    }
                    for s in &o_lines[oe.s_start..oe.s_end] {
                        out.push_str(s);
                    }
                    b_pos = oe.b_end;
                    oi += 1;
                    ti += 1;
                } else {
                    return None;
                }
            }
            (Some(oe), Some(te)) if oe.b_start < te.b_start => {
                for s in &b_lines[b_pos..oe.b_start] {
                    out.push_str(s);
                }
                for s in &o_lines[oe.s_start..oe.s_end] {
                    out.push_str(s);
                }
                b_pos = oe.b_end;
                oi += 1;
            }
            (_, Some(te)) => {
                for s in &b_lines[b_pos..te.b_start] {
                    out.push_str(s);
                }
                for s in &t_lines[te.s_start..te.s_end] {
                    out.push_str(s);
                }
                b_pos = te.b_end;
                ti += 1;
            }
            (Some(oe), None) => {
                for s in &b_lines[b_pos..oe.b_start] {
                    out.push_str(s);
                }
                for s in &o_lines[oe.s_start..oe.s_end] {
                    out.push_str(s);
                }
                b_pos = oe.b_end;
                oi += 1;
            }
            (None, None) => break,
        }
    }

    for s in &b_lines[b_pos..] {
        out.push_str(s);
    }
    Some(out)
}
