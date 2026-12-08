//! Multi-caret and rectangular selection state.

use crate::undo::TextEdit;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caret {
    /// Active caret position (char offset in Rope).
    pub head: usize,
    /// Selection anchor (equals `head` when there is no selection).
    pub anchor: usize,
    /// Preferred visual column preserved when moving vertically across shorter lines.
    pub preferred_col: Option<usize>,
    /// Exact selection history stack for `Ctrl+W` / `Ctrl+Shift+W` Extend/Shrink Selection.
    #[serde(skip)]
    pub expand_stack: Vec<(usize, usize)>,
}

impl Caret {
    pub fn point(pos: usize) -> Self {
        Self {
            head: pos,
            anchor: pos,
            preferred_col: None,
            expand_stack: Vec::new(),
        }
    }

    pub fn selection(anchor: usize, head: usize) -> Self {
        Self {
            head,
            anchor,
            preferred_col: None,
            expand_stack: Vec::new(),
        }
    }

    #[inline]
    pub fn start(&self) -> usize {
        self.head.min(self.anchor)
    }

    #[inline]
    pub fn end(&self) -> usize {
        self.head.max(self.anchor)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.head == self.anchor
    }

    #[inline]
    pub fn range(&self) -> (usize, usize) {
        (self.start(), self.end())
    }

    pub fn collapse_to(&mut self, pos: usize) {
        self.head = pos;
        self.anchor = pos;
        self.expand_stack.clear();
    }

    pub fn set_head(&mut self, pos: usize, extend: bool) {
        self.head = pos;
        if !extend {
            self.anchor = pos;
        }
        self.expand_stack.clear();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "RawCaretSet")]
pub struct CaretSet {
    carets: Vec<Caret>,
    primary: usize,
    pub column_mode: bool,
}

#[derive(Deserialize)]
struct RawCaretSet {
    carets: Vec<Caret>,
    primary: usize,
    column_mode: bool,
}

impl From<RawCaretSet> for CaretSet {
    fn from(raw: RawCaretSet) -> Self {
        Self::from_carets(raw.carets, raw.primary, raw.column_mode)
    }
}

impl Default for CaretSet {
    fn default() -> Self {
        Self::single(0)
    }
}

impl CaretSet {
    pub fn single(pos: usize) -> Self {
        Self {
            carets: vec![Caret::point(pos)],
            primary: 0,
            column_mode: false,
        }
    }

    pub fn from_carets(carets: Vec<Caret>, primary: usize, column_mode: bool) -> Self {
        let mut set = if carets.is_empty() {
            Self::single(0)
        } else {
            Self {
                carets,
                primary,
                column_mode,
            }
        };
        set.normalize();
        set
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.carets.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.carets.is_empty()
    }

    #[inline]
    pub fn is_multi(&self) -> bool {
        self.carets.len() > 1
    }

    #[inline]
    pub fn primary_index(&self) -> usize {
        self.primary.min(self.carets.len().saturating_sub(1))
    }

    #[inline]
    pub fn primary(&self) -> &Caret {
        &self.carets[self.primary_index()]
    }

    #[inline]
    pub fn primary_mut(&mut self) -> &mut Caret {
        let idx = self.primary_index();
        &mut self.carets[idx]
    }

    #[inline]
    pub fn as_slice(&self) -> &[Caret] {
        &self.carets
    }

    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [Caret] {
        &mut self.carets
    }

    pub fn collapse_to_primary(&mut self) {
        let p = self.primary().clone();
        self.carets.clear();
        self.carets.push(p);
        self.primary = 0;
    }

    pub fn add_caret(&mut self, caret: Caret, make_primary: bool) {
        self.carets.push(caret);
        if make_primary {
            self.primary = self.carets.len() - 1;
        }
        self.normalize();
    }

    /// Toggles a caret at `pos` (`Alt+Shift+Click`): removes existing caret at `pos` if >1 exist, else adds it.
    pub fn toggle_caret_at(&mut self, pos: usize) {
        if self.carets.len() > 1 {
            if let Some(idx) = self
                .carets
                .iter()
                .position(|c| c.head == pos && c.anchor == pos)
            {
                self.carets.remove(idx);
                if idx < self.primary {
                    self.primary -= 1;
                } else if self.primary >= self.carets.len() {
                    self.primary = self.carets.len() - 1;
                }
                return;
            }
        }
        self.add_caret(Caret::point(pos), true);
    }

    pub fn remove_last_added(&mut self) -> bool {
        if self.carets.len() <= 1 {
            return false;
        }
        let idx = self.primary_index();
        self.carets.remove(idx);
        self.primary = self.carets.len().saturating_sub(1);
        true
    }

    pub fn clamp(&mut self, max_char: usize) {
        for c in &mut self.carets {
            c.head = c.head.min(max_char);
            c.anchor = c.anchor.min(max_char);
        }
        self.normalize();
    }

    /// Sorts carets by start offset and merges overlapping or duplicate carets while tracking `primary`.
    pub fn normalize(&mut self) {
        if self.carets.is_empty() {
            self.carets.push(Caret::point(0));
            self.primary = 0;
            return;
        }
        let primary_idx = self.primary_index();
        let mut tagged: Vec<(Caret, bool)> = self
            .carets
            .drain(..)
            .enumerate()
            .map(|(i, c)| (c, i == primary_idx))
            .collect();

        tagged.sort_by_key(|(c, _)| (c.start(), c.end()));

        let mut merged: Vec<(Caret, bool)> = Vec::with_capacity(tagged.len());
        for (c, is_primary) in tagged {
            if let Some((last, last_primary)) = merged.last_mut() {
                let overlaps = if last.is_empty() && c.is_empty() {
                    last.head == c.head
                } else if last.is_empty() {
                    last.head >= c.start() && last.head <= c.end()
                } else if c.is_empty() {
                    c.head >= last.start() && c.head <= last.end()
                } else {
                    c.start() < last.end()
                };

                if overlaps {
                    let start = last.start().min(c.start());
                    let end = last.end().max(c.end());
                    let forward = if c.is_empty() {
                        last.head >= last.anchor
                    } else {
                        c.head >= c.anchor
                    };
                    last.anchor = if forward { start } else { end };
                    last.head = if forward { end } else { start };
                    *last_primary |= is_primary;
                    continue;
                }
            }
            merged.push((c, is_primary));
        }

        self.primary = merged
            .iter()
            .position(|(_, is_p)| *is_p)
            .unwrap_or(merged.len().saturating_sub(1));
        self.carets = merged.into_iter().map(|(c, _)| c).collect();
    }
}

struct AscCaretEdit {
    start: usize,
    rm: usize,
    ins: usize,
    cum_delta_before: isize,
}

/// Adjusts every caret in `carets` for a list of non-overlapping edits ordered from largest
/// `start` to smallest `start`.
pub(crate) fn adjust_carets_for_reverse_edits(carets: &mut CaretSet, edits: &[TextEdit]) {
    if edits.is_empty() || carets.is_empty() {
        return;
    }
    let fallback = |carets: &mut CaretSet| {
        for e in edits {
            let ins = e.inserted.chars().count();
            let rm = e.removed.chars().count();
            for c in carets.as_mut_slice() {
                if ins >= rm {
                    let d = ins - rm;
                    let empty = c.is_empty();
                    if c.head > e.start || (empty && c.head == e.start) {
                        c.head += d;
                    }
                    if c.anchor > e.start || (empty && c.anchor == e.start) {
                        c.anchor += d;
                    }
                } else {
                    let d = rm - ins;
                    if c.head > e.start {
                        c.head = c.head.saturating_sub(d.min(c.head - e.start));
                    }
                    if c.anchor > e.start {
                        c.anchor = c.anchor.saturating_sub(d.min(c.anchor - e.start));
                    }
                }
            }
        }
        carets.normalize();
    };
    if edits.len() <= 4 || carets.len() <= 4 {
        fallback(carets);
        return;
    }

    let mut asc = Vec::with_capacity(edits.len());
    let mut cum_delta: isize = 0;
    let mut prev_start: Option<usize> = None;
    let mut prev_end: Option<usize> = None;
    for e in edits.iter().rev() {
        let rm = e.removed.chars().count();
        let ins = e.inserted.chars().count();
        if prev_start.is_some_and(|ps| e.start <= ps) || prev_end.is_some_and(|pe| e.start < pe) {
            fallback(carets);
            return;
        }
        asc.push(AscCaretEdit {
            start: e.start,
            rm,
            ins,
            cum_delta_before: cum_delta,
        });
        prev_start = Some(e.start);
        prev_end = Some(e.start + rm);
        cum_delta += ins as isize - rm as isize;
    }

    let total_delta = cum_delta;
    let shift_pos = |pos: usize, empty_caret: bool| -> usize {
        let idx = asc.partition_point(|e| e.start < pos);
        if let Some(prev_idx) = idx.checked_sub(1) {
            let prev = &asc[prev_idx];
            if pos < prev.start + prev.rm {
                let local = if prev.ins >= prev.rm {
                    pos + (prev.ins - prev.rm)
                } else {
                    pos.saturating_sub((prev.rm - prev.ins).min(pos - prev.start))
                };
                return (local as isize + prev.cum_delta_before).max(0) as usize;
            }
        }
        if let Some(at) = asc.get(idx) {
            let extra = if at.start == pos && empty_caret && at.ins >= at.rm {
                (at.ins - at.rm) as isize
            } else {
                0
            };
            ((pos as isize) + at.cum_delta_before + extra).max(0) as usize
        } else {
            ((pos as isize) + total_delta).max(0) as usize
        }
    };

    for c in carets.as_mut_slice() {
        let empty = c.is_empty();
        c.head = shift_pos(c.head, empty);
        c.anchor = shift_pos(c.anchor, empty);
    }
    carets.normalize();
}
