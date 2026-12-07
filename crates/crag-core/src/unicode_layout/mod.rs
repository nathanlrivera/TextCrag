//! Unified Unicode grapheme stepping (`UAX #29`), East Asian Wide / Emoji display cell widths
//! (`UAX #11`), true tab-stop alignment, and word-boundary soft-wrap line segmentation.

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

#[cfg(test)]
mod tests;

/// Returns the number of visual columns needed to advance from `vcol` to the next `tab_width` stop.
#[inline]
pub fn tab_advance(vcol: usize, tab_width: usize) -> usize {
    let tw = tab_width.max(1);
    tw - (vcol % tw)
}

#[inline]
fn is_printable_ascii(s: &str) -> bool {
    s.bytes().all(|b| (0x20..0x7F).contains(&b))
}

/// Returns the terminal/monospace display cell width (`0`, `1`, or `2`) of a single Unicode scalar.
pub(crate) fn char_display_width(ch: char) -> usize {
    let cp = ch as u32;
    if ch.is_control() {
        return 0;
    }
    // Fast path for printable ASCII
    if cp < 0x7F {
        return 1;
    }
    // Zero-width combining marks, format controls, variation selectors, and skin-tone modifiers
    if matches!(
        cp,
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0591..=0x05BD
            | 0x05BF
            | 0x05C1..=0x05C2
            | 0x05C4..=0x05C5
            | 0x05C7
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0670
            | 0x06D6..=0x06DC
            | 0x06DF..=0x06E4
            | 0x06E7..=0x06E8
            | 0x06EA..=0x06ED
            | 0x0711
            | 0x0730..=0x074A
            | 0x0900..=0x0902
            | 0x093C
            | 0x0941..=0x0948
            | 0x094D
            | 0x0951..=0x0957
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0xFEFF
            | 0x1F3FB..=0x1F3FF
            | 0xE0100..=0xE01EF
    ) {
        return 0;
    }
    // East Asian Wide / Fullwidth (UAX #11) and default-emoji presentation blocks
    if matches!(
        cp,
        0x1100..=0x115F
            | 0x231A..=0x231B
            | 0x2329..=0x232A
            | 0x23E9..=0x23F3
            | 0x23F8..=0x23FA
            | 0x25FD..=0x25FE
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267F
            | 0x2693
            | 0x26A1
            | 0x26AA..=0x26AB
            | 0x26BD..=0x26BE
            | 0x26C4..=0x26C5
            | 0x26CE
            | 0x26D4
            | 0x26EA
            | 0x26F2..=0x26F3
            | 0x26F5
            | 0x26FA
            | 0x26FD
            | 0x2705
            | 0x270A..=0x270B
            | 0x2728
            | 0x274C
            | 0x274E
            | 0x2753..=0x2755
            | 0x2757
            | 0x2795..=0x2797
            | 0x27B0
            | 0x27BF
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0xA4CF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6B
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F000..=0x1FAFF
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    ) {
        return 2;
    }
    1
}

/// Returns the visual cell width of a single extended grapheme cluster starting at `vcol`.
pub(crate) fn grapheme_display_width(grapheme: &str, vcol: usize, tab_width: usize) -> usize {
    if grapheme == "\t" {
        return tab_advance(vcol, tab_width);
    }
    if grapheme.is_ascii() {
        return grapheme.chars().next().map_or(0, char_display_width);
    }
    if grapheme.contains('\u{200D}') || grapheme.contains('\u{FE0F}') {
        return 2;
    }
    if let Some(first) = grapheme.chars().next() {
        let cp = first as u32;
        if (0x1F1E6..=0x1F1FF).contains(&cp) {
            return 2;
        }
    }
    for ch in grapheme.chars() {
        let w = char_display_width(ch);
        if w > 0 {
            return w;
        }
    }
    0
}

/// Maps a 0-based char column within `line` (without trailing `\n`) to its 0-based visual column.
pub fn char_col_to_visual_col(line: &str, char_col: usize, tab_width: usize) -> usize {
    if is_printable_ascii(line) {
        return char_col.min(line.len());
    }
    let mut c_idx = 0usize;
    let mut vcol = 0usize;
    for g in line.graphemes(true) {
        let g_chars = g.chars().count();
        if char_col <= c_idx || char_col < c_idx + g_chars {
            return vcol;
        }
        vcol += grapheme_display_width(g, vcol, tab_width);
        c_idx += g_chars;
    }
    vcol
}

/// Maps a 0-based visual column within `line` (without trailing `\n`) to the nearest char column.
pub fn visual_col_to_char_col(line: &str, target_vcol: usize, tab_width: usize) -> usize {
    if is_printable_ascii(line) {
        return target_vcol.min(line.len());
    }
    let mut c_idx = 0usize;
    let mut vcol = 0usize;
    for g in line.graphemes(true) {
        let g_chars = g.chars().count();
        let w = grapheme_display_width(g, vcol, tab_width);
        let v_end = vcol + w;
        if target_vcol < v_end {
            if target_vcol.saturating_sub(vcol) < v_end.saturating_sub(target_vcol) {
                return c_idx;
            }
            return c_idx + g_chars;
        }
        vcol = v_end;
        c_idx += g_chars;
    }
    c_idx
}

/// Iterates extended grapheme clusters in `s` starting at visual column `start_vcol`,
/// invoking `f(grapheme, grapheme_start_vcol, display_width)` for each cluster and returning
/// the resulting visual column after the last cluster.
pub fn for_each_grapheme_cell(
    s: &str,
    start_vcol: usize,
    tab_width: usize,
    mut f: impl FnMut(&str, usize, usize),
) -> usize {
    let mut vcol = start_vcol;
    for g in s.graphemes(true) {
        let w = grapheme_display_width(g, vcol, tab_width);
        f(g, vcol, w);
        vcol += w;
    }
    vcol
}

/// Returns the total visual cell width of `line` (without trailing `\n`).
pub fn visual_line_width(line: &str, tab_width: usize) -> usize {
    if is_printable_ascii(line) {
        return line.len();
    }
    let mut vcol = 0usize;
    for g in line.graphemes(true) {
        vcol += grapheme_display_width(g, vcol, tab_width);
    }
    vcol
}

/// Maps a UTF-8 byte offset within `line` to its 0-based visual column.
pub fn byte_offset_to_visual_col(line: &str, byte_idx: usize, tab_width: usize) -> usize {
    let clamped = byte_idx.min(line.len());
    if is_printable_ascii(line) {
        return clamped;
    }
    let mut vcol = 0usize;
    for (b, g) in line.grapheme_indices(true) {
        if b >= clamped {
            break;
        }
        vcol += grapheme_display_width(g, vcol, tab_width);
    }
    vcol
}

/// Steps backward by one extended grapheme cluster from `char_idx` in `rope` (`O(1)` bounded window).
pub fn prev_grapheme_char_idx(rope: &Rope, char_idx: usize) -> usize {
    let pos = char_idx.min(rope.len_chars());
    if pos == 0 {
        return 0;
    }
    let ch = rope.char(pos - 1);
    if ch == '\n' {
        return pos - 1;
    }
    // UAX #29 fast path: any non-CR ASCII char preceded by BOF or another ASCII char is a standalone grapheme.
    if ch.is_ascii() && ch != '\r' && (pos == 1 || rope.char(pos - 2).is_ascii()) {
        return pos - 1;
    }
    let line_idx = rope.char_to_line(pos - 1);
    let line_start = rope.line_to_char(line_idx);
    let win_start = line_start.max(pos.saturating_sub(256));
    let slice = rope.slice(win_start..pos).to_string();
    let step = slice
        .graphemes(true)
        .next_back()
        .map_or(1, |g| g.chars().count().max(1));
    pos.saturating_sub(step)
}

/// Steps forward by one extended grapheme cluster from `char_idx` in `rope` (`O(1)` bounded window).
pub(crate) fn next_grapheme_char_idx(rope: &Rope, char_idx: usize) -> usize {
    let len = rope.len_chars();
    let pos = char_idx.min(len);
    if pos >= len {
        return len;
    }
    let ch = rope.char(pos);
    if ch == '\n' {
        return pos + 1;
    }
    // UAX #29 fast path: any non-CR ASCII char followed by EOF or another ASCII char is a standalone grapheme.
    if ch.is_ascii() && ch != '\r' && (pos + 1 >= len || rope.char(pos + 1).is_ascii()) {
        return pos + 1;
    }
    let line_idx = rope.char_to_line(pos);
    let line_start = rope.line_to_char(line_idx);
    let line = rope.line(line_idx);
    let mut line_len = line.len_chars();
    if line_len > 0 && line.char(line_len - 1) == '\n' {
        line_len -= 1;
    }
    let line_end = (line_start + line_len).min(len);
    if pos >= line_end {
        return (pos + 1).min(len);
    }
    let win_end = line_end.min(pos + 256);
    let slice = rope.slice(pos..win_end).to_string();
    let step = slice
        .graphemes(true)
        .next()
        .map_or(1, |g| g.chars().count().max(1));
    (pos + step).min(len)
}

/// A single wrapped visual segment of a logical buffer line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrappedSegment {
    pub start_char: usize,
    pub end_char: usize,
    pub start_byte: usize,
    pub end_byte: usize,
    pub visual_width: usize,
}

#[inline]
fn is_wrap_break_grapheme(g: &str) -> bool {
    matches!(g, " " | "\t" | "-" | "/" | ",")
}

/// Wraps a logical line (without trailing `\n`) into visual segments of at most `max_vcols` cells,
/// breaking at word/whitespace/punctuation boundaries when possible and force-breaking long tokens
/// at grapheme boundaries otherwise.
pub fn wrap_line_segments(line: &str, max_vcols: usize, tab_width: usize) -> Vec<WrappedSegment> {
    let limit = max_vcols.max(8);
    if line.is_empty() {
        return vec![WrappedSegment {
            start_char: 0,
            end_char: 0,
            start_byte: 0,
            end_byte: 0,
            visual_width: 0,
        }];
    }
    if is_printable_ascii(line) && line.len() <= limit {
        return vec![WrappedSegment {
            start_char: 0,
            end_char: line.len(),
            start_byte: 0,
            end_byte: line.len(),
            visual_width: line.len(),
        }];
    }

    let mut out = Vec::new();
    let mut seg_start_char = 0usize;
    let mut seg_start_byte = 0usize;
    let mut seg_vcol = 0usize;
    let mut c_idx = 0usize;
    // (break_char_idx, break_byte_idx, visual_width_up_to_break)
    let mut last_break: Option<(usize, usize, usize)> = None;

    for (b_idx, g) in line.grapheme_indices(true) {
        let g_chars = g.chars().count();
        let mut w = grapheme_display_width(g, seg_vcol, tab_width);

        if seg_vcol > 0 && seg_vcol + w > limit {
            if let Some((bc, bb, bv)) = last_break {
                if bc > seg_start_char {
                    out.push(WrappedSegment {
                        start_char: seg_start_char,
                        end_char: bc,
                        start_byte: seg_start_byte,
                        end_byte: bb,
                        visual_width: bv,
                    });
                    seg_start_char = bc;
                    seg_start_byte = bb;
                    seg_vcol = visual_line_width(&line[bb..b_idx], tab_width);
                    last_break = None;
                    w = grapheme_display_width(g, seg_vcol, tab_width);
                }
            }
            // If still overflowing after word break (or no break candidate), force-break before `g`.
            if seg_vcol > 0 && seg_vcol + w > limit {
                out.push(WrappedSegment {
                    start_char: seg_start_char,
                    end_char: c_idx,
                    start_byte: seg_start_byte,
                    end_byte: b_idx,
                    visual_width: seg_vcol,
                });
                seg_start_char = c_idx;
                seg_start_byte = b_idx;
                seg_vcol = 0;
                last_break = None;
                w = grapheme_display_width(g, 0, tab_width);
            }
        }

        seg_vcol += w;
        c_idx += g_chars;
        let b_end = b_idx + g.len();
        if is_wrap_break_grapheme(g) && seg_vcol > 0 {
            last_break = Some((c_idx, b_end, seg_vcol));
        }
    }

    if out.is_empty() || seg_start_byte < line.len() {
        out.push(WrappedSegment {
            start_char: seg_start_char,
            end_char: c_idx,
            start_byte: seg_start_byte,
            end_byte: line.len(),
            visual_width: seg_vcol,
        });
    }

    out
}
