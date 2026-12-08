//! Line offset indexing, incremental UTF-8 column cursors, multi-line span projection,
//! and strictly-disjoint per-line span normalization.

use crag_core::ropey::Rope;
use crag_lang::{HighlightSpan, TokenKind};
use std::collections::BinaryHeap;

pub(crate) fn compute_line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct LineColCursor {
    line_idx: usize,
    byte_idx: usize,
    char_col: usize,
}

fn cursor_col_for_byte(
    text: &str,
    line_idx: usize,
    l_start: usize,
    target_byte: usize,
    cursor: &mut LineColCursor,
) -> usize {
    if cursor.line_idx != line_idx || target_byte < cursor.byte_idx || cursor.byte_idx < l_start {
        cursor.line_idx = line_idx;
        cursor.byte_idx = l_start;
        cursor.char_col = 0;
    }
    if target_byte > cursor.byte_idx {
        let delta = &text[cursor.byte_idx..target_byte];
        cursor.char_col += if delta.is_ascii() {
            delta.len()
        } else {
            delta.chars().count()
        };
        cursor.byte_idx = target_byte;
    }
    cursor.char_col
}

pub(super) fn push_multiline_span_with_cursor(
    text: &str,
    line_starts: &[usize],
    start_byte: usize,
    end_byte: usize,
    kind: TokenKind,
    lines_out: &mut [Vec<HighlightSpan>],
    cursor: &mut LineColCursor,
) {
    if start_byte >= end_byte || end_byte > text.len() {
        return;
    }
    let start_line = match line_starts.binary_search(&start_byte) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };
    let end_line = match line_starts.binary_search(&end_byte.saturating_sub(1)) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };

    for line_idx in start_line..=end_line {
        if line_idx >= lines_out.len() {
            break;
        }
        let l_start = line_starts[line_idx];
        let mut l_end = if line_idx + 1 < line_starts.len() {
            line_starts[line_idx + 1].saturating_sub(1)
        } else {
            text.len()
        };
        if l_end > l_start && text.as_bytes().get(l_end - 1) == Some(&b'\r') {
            l_end -= 1;
        }
        let mut s_b = start_byte.max(l_start).min(l_end);
        while s_b > l_start && !text.is_char_boundary(s_b) {
            s_b -= 1;
        }
        let mut e_b = end_byte.max(l_start).min(l_end);
        while e_b > s_b && !text.is_char_boundary(e_b) {
            e_b -= 1;
        }
        if e_b <= s_b {
            continue;
        }
        let start_col = cursor_col_for_byte(text, line_idx, l_start, s_b, cursor);
        let end_col = cursor_col_for_byte(text, line_idx, l_start, e_b, cursor);
        if end_col > start_col {
            lines_out[line_idx].push(HighlightSpan {
                start_col,
                end_col,
                kind,
            });
        }
    }
}

pub(super) fn push_multiline_span_rope_offset(
    rope: &Rope,
    start_byte: usize,
    end_byte: usize,
    kind: TokenKind,
    line_offset: usize,
    lines_out: &mut [Vec<HighlightSpan>],
) {
    let total_bytes = rope.len_bytes();
    if start_byte >= end_byte || end_byte > total_bytes {
        return;
    }
    let start_line = rope.byte_to_line(start_byte);
    let end_line = rope.byte_to_line(end_byte.saturating_sub(1));
    let line_count = rope.len_lines();

    for line_idx in start_line.max(line_offset)..=end_line {
        let out_idx = line_idx - line_offset;
        if out_idx >= lines_out.len() || line_idx >= line_count {
            break;
        }
        let l_start_byte = rope.line_to_byte(line_idx);
        let l_next_byte = if line_idx + 1 < line_count {
            rope.line_to_byte(line_idx + 1)
        } else {
            total_bytes
        };
        let mut l_end_byte = l_next_byte;
        if line_idx + 1 < line_count && l_end_byte > l_start_byte {
            let b_last = rope.byte(l_end_byte - 1);
            if l_end_byte - l_start_byte >= 3
                && rope.byte(l_end_byte - 3) == 0xE2
                && rope.byte(l_end_byte - 2) == 0x80
                && matches!(b_last, 0xA8 | 0xA9)
            {
                l_end_byte -= 3;
            } else if l_end_byte - l_start_byte >= 2
                && rope.byte(l_end_byte - 2) == 0xC2
                && b_last == 0x85
            {
                l_end_byte -= 2;
            } else if b_last == b'\n' {
                l_end_byte -= 1;
                if l_end_byte > l_start_byte && rope.byte(l_end_byte - 1) == b'\r' {
                    l_end_byte -= 1;
                }
            } else if matches!(b_last, b'\r' | 0x0B | 0x0C) {
                l_end_byte -= 1;
            }
        }
        let s_b = start_byte.max(l_start_byte).min(l_end_byte);
        let e_b = end_byte.max(l_start_byte).min(l_end_byte);
        if e_b <= s_b {
            continue;
        }
        let l_start_char = rope.line_to_char(line_idx);
        let s_char = rope.byte_to_char(s_b);
        let e_char = rope.byte_to_char(e_b);
        let start_col = s_char.saturating_sub(l_start_char);
        let end_col = e_char.saturating_sub(l_start_char);
        if end_col > start_col {
            lines_out[out_idx].push(HighlightSpan {
                start_col,
                end_col,
                kind,
            });
        }
    }
}

pub(super) fn push_multiline_span_rope(
    rope: &Rope,
    start_byte: usize,
    end_byte: usize,
    kind: TokenKind,
    lines_out: &mut [Vec<HighlightSpan>],
) {
    push_multiline_span_rope_offset(rope, start_byte, end_byte, kind, 0, lines_out);
}

#[cfg(test)]
pub(super) fn push_multiline_span(
    text: &str,
    line_starts: &[usize],
    start_byte: usize,
    end_byte: usize,
    kind: TokenKind,
    lines_out: &mut [Vec<HighlightSpan>],
) {
    let mut cursor = LineColCursor::default();
    push_multiline_span_with_cursor(
        text,
        line_starts,
        start_byte,
        end_byte,
        kind,
        lines_out,
        &mut cursor,
    );
}

fn span_priority(kind: TokenKind) -> u8 {
    match kind {
        TokenKind::Normal
        | TokenKind::Heading
        | TokenKind::CsvCol0
        | TokenKind::CsvCol1
        | TokenKind::CsvCol2
        | TokenKind::CsvCol3
        | TokenKind::CsvCol4
        | TokenKind::CsvCol5
        | TokenKind::LogWarn
        | TokenKind::LogInfo => 0,
        TokenKind::Error => 1,
        TokenKind::Variable => 2,
        TokenKind::Punctuation => 3,
        TokenKind::Operator => 4,
        TokenKind::String => 5,
        TokenKind::Field => 6,
        TokenKind::Parameter => 7,
        TokenKind::Type | TokenKind::Class => 8,
        TokenKind::Constant | TokenKind::Number => 9,
        TokenKind::FunctionCall => 10,
        TokenKind::Method => 11,
        TokenKind::FunctionDecl => 12,
        TokenKind::Boolean => 13,
        TokenKind::Keyword | TokenKind::ControlKeyword => 14,
        TokenKind::Tag | TokenKind::Attribute | TokenKind::Annotation | TokenKind::Macro => 15,
        TokenKind::JsonKey => 16,
        TokenKind::Comment => 17,
        TokenKind::DocComment => 18,
        TokenKind::StringEscape => 19,
    }
}

/// Normalizes a single line's spans into strictly disjoint, sorted, non-empty runs
/// (`w[0].end_col <= w[1].start_col`).
///
/// When spans overlap (e.g., an atomic `String` enclosing anonymous quote `Punctuation` and
/// inner `StringEscape` sequences), higher-priority tokens win and split enclosing lower-priority
/// runs so `SyntaxSnapshot::token_at` binary search and renderer runs are always exact.
pub(crate) fn normalize_line_spans(spans: &mut Vec<HighlightSpan>) {
    spans.retain(|s| s.start_col < s.end_col);
    if spans.len() <= 1 {
        return;
    }
    if spans.windows(2).all(|w| w[0].end_col <= w[1].start_col) {
        return;
    }

    spans.sort_by_key(|s| (s.start_col, s.end_col));
    if spans.windows(2).all(|w| w[0].end_col <= w[1].start_col) {
        return;
    }

    let mut out: Vec<HighlightSpan> = Vec::with_capacity(spans.len());
    let mut pts: Vec<usize> = Vec::new();
    let mut i = 0;

    while i < spans.len() {
        let mut cluster_end = spans[i].end_col;
        let mut j = i + 1;
        while j < spans.len() && spans[j].start_col < cluster_end {
            cluster_end = cluster_end.max(spans[j].end_col);
            j += 1;
        }

        if j == i + 1 {
            out.push(spans[i]);
        } else {
            let cluster = &spans[i..j];
            pts.clear();
            for s in cluster {
                pts.push(s.start_col);
                pts.push(s.end_col);
            }
            pts.sort_unstable();
            pts.dedup();

            let mut k = 0usize;
            let mut heap: BinaryHeap<ActiveSpan> = BinaryHeap::with_capacity(cluster.len());
            for seg in pts.windows(2) {
                let seg_start = seg[0];
                let seg_end = seg[1];
                while k < cluster.len() && cluster[k].start_col <= seg_start {
                    let s = cluster[k];
                    heap.push(ActiveSpan {
                        len: s.end_col - s.start_col,
                        prio: span_priority(s.kind),
                        cluster_idx: k,
                        end_col: s.end_col,
                        kind: s.kind,
                    });
                    k += 1;
                }
                while let Some(&top) = heap.peek() {
                    if top.end_col <= seg_start {
                        heap.pop();
                    } else {
                        break;
                    }
                }
                if let Some(w) = heap.peek() {
                    if let Some(prev) = out.last_mut() {
                        if prev.end_col == seg_start && prev.kind == w.kind {
                            prev.end_col = seg_end;
                            continue;
                        }
                    }
                    out.push(HighlightSpan {
                        start_col: seg_start,
                        end_col: seg_end,
                        kind: w.kind,
                    });
                }
            }
        }
        i = j;
    }

    *spans = out;
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct ActiveSpan {
    len: usize,
    prio: u8,
    cluster_idx: usize,
    end_col: usize,
    kind: TokenKind,
}

impl Ord for ActiveSpan {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other
            .len
            .cmp(&self.len)
            .then_with(|| self.prio.cmp(&other.prio))
            .then_with(|| self.cluster_idx.cmp(&other.cluster_idx))
    }
}

impl PartialOrd for ActiveSpan {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
