//! Cross-file Navigation History (`Ctrl+Alt+Left/Right`) and Go to Last Edit (`Ctrl+Shift+Backspace`).

use crate::path_utils::{canonicalize_loose, remap_renamed_path};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavLocation {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Default, Clone)]
pub struct NavHistory {
    entries: VecDeque<NavLocation>,
    cursor: usize,
    edit_locations: VecDeque<NavLocation>,
    edit_cursor: usize,
}

impl NavHistory {
    pub fn record_visit(&mut self, path: PathBuf, line: usize, col: usize) {
        let loc = NavLocation { path, line, col };

        // Coalesce moves within 3 lines of current entry in same file
        if let Some(cur) = self.entries.get_mut(self.cursor) {
            if cur.path == loc.path && cur.line.abs_diff(loc.line) <= 3 {
                cur.line = loc.line;
                cur.col = loc.col;
                return;
            }
        }

        if !self.entries.is_empty() && self.cursor + 1 < self.entries.len() {
            self.entries.truncate(self.cursor + 1);
        }
        self.entries.push_back(loc);
        if self.entries.len() > 200 {
            self.entries.pop_front();
        }
        self.cursor = self.entries.len().saturating_sub(1);
    }

    pub fn record_edit(&mut self, path: PathBuf, line: usize, col: usize) {
        let loc = NavLocation { path, line, col };
        if let Some(last) = self.edit_locations.back_mut() {
            if last.path == loc.path && last.line.abs_diff(loc.line) <= 2 {
                last.line = loc.line;
                last.col = loc.col;
                self.edit_cursor = self.edit_locations.len();
                return;
            }
        }
        self.edit_locations.push_back(loc);
        if self.edit_locations.len() > 100 {
            self.edit_locations.pop_front();
        }
        self.edit_cursor = self.edit_locations.len();
    }

    pub fn back(&mut self) -> Option<NavLocation> {
        if self.cursor == 0 || self.entries.is_empty() {
            return None;
        }
        self.cursor -= 1;
        self.entries.get(self.cursor).cloned()
    }

    pub fn forward(&mut self) -> Option<NavLocation> {
        if self.cursor + 1 >= self.entries.len() {
            return None;
        }
        self.cursor += 1;
        self.entries.get(self.cursor).cloned()
    }

    pub fn last_edit_location(&mut self) -> Option<NavLocation> {
        if self.edit_locations.is_empty() {
            return None;
        }
        if self.edit_cursor == 0 {
            self.edit_cursor = self.edit_locations.len();
        }
        self.edit_cursor -= 1;
        self.edit_locations.get(self.edit_cursor).cloned()
    }

    /// Remaps stored visit and edit locations matching `old_path` or nested underneath it to `new_path`.
    pub fn rename_path(&mut self, old_path: &Path, new_path: &Path) {
        let old_c = canonicalize_loose(old_path);
        let new_c = canonicalize_loose(new_path);
        let remap = |p: &mut PathBuf| {
            if let Some(mapped) = remap_renamed_path(p, &old_c, &new_c)
                .or_else(|| remap_renamed_path(&canonicalize_loose(p), &old_c, &new_c))
            {
                *p = mapped;
            }
        };
        for loc in &mut self.entries {
            remap(&mut loc.path);
        }
        for loc in &mut self.edit_locations {
            remap(&mut loc.path);
        }
    }
}
