//! Structural line editing operations: duplicate, delete, move up/down, and start new line.

use crate::buffer::TextBuffer;
use crate::caret::{Caret, CaretSet};
use crate::undo::{LineMoveBookmarkOp, TextEdit, UndoGroupKind};
use std::collections::HashMap;

/// `Ctrl+D` — Duplicate current line below (when selection empty) or duplicate selection inline.
/// Empty carets sharing the same source line duplicate that line once and move onto the copy.
pub fn duplicate_line_or_selection(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    if buf.read_only {
        return false;
    }
    let before = carets.clone();
    let orig_carets = carets.as_slice();

    struct DupEdit {
        insert_pos: usize,
        is_line_dup: bool,
        order: usize,
        inserted: String,
        inserted_chars: usize,
    }
    enum CaretTarget {
        OnDupLine {
            insert_pos: usize,
            col: usize,
            line_edit_order: usize,
        },
        InlineSel {
            end: usize,
            sel_len: usize,
            edit_order: usize,
        },
    }

    let mut dup_edits: Vec<DupEdit> = Vec::new();
    let mut line_edit_orders: HashMap<usize, usize> = HashMap::new();
    let mut targets: Vec<CaretTarget> = Vec::with_capacity(orig_carets.len());

    for c in orig_carets {
        if c.is_empty() {
            let (line, col) = buf.char_to_line_col(c.head);
            let line_text = buf.line_text_no_nl(line);
            let insert_pos = buf.rope.line_to_char(line) + buf.line_len_chars_no_nl(line);
            let line_edit_order = *line_edit_orders.entry(line).or_insert_with(|| {
                let order = dup_edits.len();
                let inserted = format!("\n{line_text}");
                let inserted_chars = inserted.chars().count();
                dup_edits.push(DupEdit {
                    insert_pos,
                    is_line_dup: true,
                    order,
                    inserted,
                    inserted_chars,
                });
                order
            });
            targets.push(CaretTarget::OnDupLine {
                insert_pos,
                col: col.min(line_text.chars().count()),
                line_edit_order,
            });
        } else {
            let (start, end) = c.range();
            let selected = buf.rope.slice(start..end).to_string();
            let sel_len = selected.chars().count();
            let edit_order = dup_edits.len();
            dup_edits.push(DupEdit {
                insert_pos: end,
                is_line_dup: false,
                order: edit_order,
                inserted: selected,
                inserted_chars: sel_len,
            });
            targets.push(CaretTarget::InlineSel {
                end,
                sel_len,
                edit_order,
            });
        }
    }

    dup_edits.sort_by_key(|e| (e.insert_pos, e.is_line_dup, e.order));
    let mut shift_by_order = vec![0usize; dup_edits.len()];
    let mut running_shift = 0usize;
    for e in &dup_edits {
        shift_by_order[e.order] = running_shift;
        running_shift += e.inserted_chars;
    }

    let mut new_carets = orig_carets.to_vec();
    for (idx, target) in targets.into_iter().enumerate() {
        match target {
            CaretTarget::OnDupLine {
                insert_pos,
                col,
                line_edit_order,
            } => {
                let shift_before = shift_by_order[line_edit_order];
                let new_pos = shift_before + insert_pos + 1 + col;
                new_carets[idx].anchor = new_pos;
                new_carets[idx].head = new_pos;
                new_carets[idx].expand_stack.clear();
            }
            CaretTarget::InlineSel {
                end,
                sel_len,
                edit_order,
            } => {
                let shift_before = shift_by_order[edit_order];
                new_carets[idx].anchor = shift_before + end;
                new_carets[idx].head = shift_before + end + sel_len;
                new_carets[idx].expand_stack.clear();
            }
        }
    }

    let edits: Vec<TextEdit> = dup_edits
        .into_iter()
        .rev()
        .map(|e| TextEdit {
            start: e.insert_pos,
            removed: String::new(),
            inserted: e.inserted,
        })
        .collect();

    let after = CaretSet::from_carets(new_carets, carets.primary_index(), carets.column_mode);
    let ok = buf.apply_transaction(edits, before, after.clone(), UndoGroupKind::Atomic);
    if ok {
        *carets = after;
    }
    ok
}

/// `Ctrl+Y` (Win/Linux) / `Cmd+Backspace` (macOS) — Delete Line at Caret without touching clipboard.
pub fn delete_line(buf: &mut TextBuffer, carets: &mut CaretSet) -> bool {
    if buf.read_only {
        return false;
    }
    let before = carets.clone();
    let total_lines = buf.rope.len_lines();

    // Collect deduplicated line ranges spanned by all carets
    let mut ranges: Vec<(usize, usize, usize)> = Vec::new(); // (start_line, end_line_incl, orig_col)
    for c in carets.as_slice() {
        let (s_line, col) = buf.char_to_line_col(c.start());
        let (mut e_line, e_col) = buf.char_to_line_col(c.end());
        if !c.is_empty() && e_col == 0 && e_line > s_line {
            e_line -= 1;
        }
        if let Some(last) = ranges.last_mut() {
            if s_line <= last.1 + 1 {
                last.1 = last.1.max(e_line);
                continue;
            }
        }
        ranges.push((s_line, e_line, col));
    }

    let mut edits = Vec::new();
    let mut new_carets = Vec::with_capacity(ranges.len());
    let mut deltas: Vec<(isize, usize, usize)> = Vec::new(); // (delta, char_start, desired_col)

    for &(s_line, e_line, col) in ranges.iter().rev() {
        let start_char = buf.rope.line_to_char(s_line);
        let end_char = if e_line + 1 < total_lines {
            buf.rope.line_to_char(e_line + 1)
        } else {
            buf.rope.len_chars()
        };
        let deleted_ends_with_nl = end_char > start_char && buf.rope.char(end_char - 1) == '\n';
        let (rm_start, rm_end) =
            if end_char == buf.rope.len_chars() && start_char > 0 && !deleted_ends_with_nl {
                (start_char - 1, end_char)
            } else {
                (start_char, end_char)
            };
        if rm_start == rm_end {
            continue;
        }
        let removed = buf.rope.slice(rm_start..rm_end).to_string();
        let delta = -(removed.chars().count() as isize);
        edits.push(TextEdit {
            start: rm_start,
            removed,
            inserted: String::new(),
        });
        deltas.push((delta, rm_start, col));
    }

    if edits.is_empty() {
        return false;
    }
    deltas.reverse();

    let ok = buf.apply_transaction(edits, before.clone(), before, UndoGroupKind::Atomic);
    if !ok {
        return false;
    }

    let mut shift: isize = 0;
    for (delta, orig_start, col) in deltas {
        let approx = (orig_start as isize + shift).max(0) as usize;
        let line = buf.rope.char_to_line(approx.min(buf.rope.len_chars()));
        let pos = buf.line_col_to_char(line, col);
        new_carets.push(Caret::point(pos));
        shift += delta;
    }
    *carets = CaretSet::from_carets(new_carets, 0, false);
    buf.undo_stack.set_last_after_carets(carets.clone());
    true
}

/// `Alt+Shift+Up` / `Alt+Shift+Down` — Move current line or selected line block up/down
/// using a localized `TextEdit` spanning only the moved lines and the adjacent swapped line.
pub fn move_lines(buf: &mut TextBuffer, carets: &mut CaretSet, up: bool) -> bool {
    if buf.read_only {
        return false;
    }
    let total_lines = buf.rope.len_lines();
    let had_trailing_nl =
        buf.rope.len_chars() > 0 && buf.rope.char(buf.rope.len_chars() - 1) == '\n';
    let logical_lines = if had_trailing_nl {
        total_lines.saturating_sub(1)
    } else {
        total_lines
    };
    if logical_lines < 2 {
        return false;
    }

    let primary = carets.primary();
    let (s_line, s_col) = buf.char_to_line_col(primary.start());
    let (orig_e_line, e_col) = buf.char_to_line_col(primary.end());
    let adjusted_e_end = !primary.is_empty() && e_col == 0 && orig_e_line > s_line;
    let e_line = if adjusted_e_end {
        orig_e_line - 1
    } else {
        orig_e_line
    };

    if s_line >= logical_lines || e_line >= logical_lines {
        return false;
    }
    if up && s_line == 0 {
        return false;
    }
    if !up && e_line + 1 >= logical_lines {
        return false;
    }

    let before = carets.clone();
    let was_empty = primary.is_empty();
    let was_reversed = primary.head < primary.anchor;

    let (span_start_line, span_end_line, new_s, new_e) = if up {
        (s_line - 1, e_line, s_line - 1, e_line - 1)
    } else {
        (s_line, e_line + 1, s_line + 1, e_line + 1)
    };

    let start_char = buf.rope.line_to_char(span_start_line);
    let end_char = buf.rope.line_to_char(span_end_line) + buf.line_len_chars_no_nl(span_end_line);
    let removed = buf.rope.slice(start_char..end_char).to_string();

    let inserted = if up {
        let block_start = buf.rope.line_to_char(s_line);
        let moved_block = buf.rope.slice(block_start..end_char);
        let above_line = buf.line_cow_no_nl(s_line - 1);
        let mut out = String::with_capacity(removed.len());
        for chunk in moved_block.chunks() {
            out.push_str(chunk);
        }
        out.push('\n');
        out.push_str(&above_line);
        out
    } else {
        let block_end = buf.rope.line_to_char(e_line) + buf.line_len_chars_no_nl(e_line);
        let moved_block = buf.rope.slice(start_char..block_end);
        let below_line = buf.line_cow_no_nl(e_line + 1);
        let mut out = String::with_capacity(removed.len());
        out.push_str(&below_line);
        out.push('\n');
        for chunk in moved_block.chunks() {
            out.push_str(chunk);
        }
        out
    };

    let edit = TextEdit {
        start: start_char,
        removed,
        inserted,
    };
    let ok = buf.apply_line_move_transaction(
        vec![edit],
        before.clone(),
        before,
        LineMoveBookmarkOp {
            start_line: s_line,
            end_line: e_line,
            moved_up: up,
        },
    );
    if !ok {
        return false;
    }
    let new_anchor = buf.line_col_to_char(new_s, s_col);
    let new_head = if was_empty {
        new_anchor
    } else if adjusted_e_end {
        if new_e + 1 < buf.rope.len_lines() {
            buf.line_col_to_char(new_e + 1, 0)
        } else {
            buf.rope.len_chars()
        }
    } else {
        buf.line_col_to_char(new_e, e_col)
    };
    let moved_caret = if was_reversed {
        Caret::selection(new_head, new_anchor)
    } else {
        Caret::selection(new_anchor, new_head)
    };
    *carets = CaretSet::from_carets(vec![moved_caret], 0, false);
    buf.undo_stack.set_last_after_carets(carets.clone());
    true
}

/// `Shift+Enter` (below) or `Ctrl+Alt+Enter` (above) — Start new indented line at every distinct
/// caret line without splitting current lines.
pub fn start_new_line(buf: &mut TextBuffer, carets: &mut CaretSet, above: bool) -> bool {
    if buf.read_only {
        return false;
    }
    let before = carets.clone();
    let max_ch = buf.rope.len_chars();
    let primary_line = buf.char_to_line_col(carets.primary().head.min(max_ch)).0;
    let mut lines: Vec<usize> = carets
        .as_slice()
        .iter()
        .map(|c| buf.char_to_line_col(c.head.min(max_ch)).0)
        .collect();
    lines.sort_unstable();
    lines.dedup();

    struct NewLinePlan {
        line: usize,
        start: usize,
        inserted: String,
        inserted_chars: usize,
        caret_rel: usize,
    }

    let mut plans = Vec::with_capacity(lines.len());
    for line in lines {
        let line_str = buf.line_text_no_nl(line);
        let indent: String = line_str
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let indent_len = indent.chars().count();
        if above {
            let start = buf.rope.line_to_char(line);
            let inserted = format!("{indent}\n");
            let inserted_chars = inserted.chars().count();
            plans.push(NewLinePlan {
                line,
                start,
                inserted,
                inserted_chars,
                caret_rel: indent_len,
            });
        } else {
            let line_end = buf.rope.line_to_char(line) + buf.line_len_chars_no_nl(line);
            let extra = if line_str.trim_end().ends_with('{') || line_str.trim_end().ends_with(':')
            {
                buf.indent_style.unit_str()
            } else {
                String::new()
            };
            let inserted = format!("\n{indent}{extra}");
            let inserted_chars = inserted.chars().count();
            plans.push(NewLinePlan {
                line,
                start: line_end,
                inserted,
                inserted_chars,
                caret_rel: inserted_chars,
            });
        }
    }

    let mut new_carets = Vec::with_capacity(plans.len());
    let mut primary_idx = 0usize;
    let mut cumulative = 0usize;
    for (idx, p) in plans.iter().enumerate() {
        if p.line == primary_line {
            primary_idx = idx;
        }
        new_carets.push(Caret::point(p.start + cumulative + p.caret_rel));
        cumulative += p.inserted_chars;
    }

    let edits: Vec<TextEdit> = plans
        .into_iter()
        .rev()
        .map(|p| TextEdit {
            start: p.start,
            removed: String::new(),
            inserted: p.inserted,
        })
        .collect();

    let after = CaretSet::from_carets(new_carets, primary_idx, carets.column_mode);
    let ok = buf.apply_transaction(edits, before, after.clone(), UndoGroupKind::Atomic);
    if ok {
        *carets = after;
    }
    ok
}
