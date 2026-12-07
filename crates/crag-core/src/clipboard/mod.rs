//! Clipboard payload supporting plain text, whole-line copy/cut, and 1:1 multi-caret paste.

use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardPayload {
    pub text: String,
    /// When copied with multiple carets, holds 1 entry per caret for 1:1 multi-caret paste.
    pub per_caret_lines: Vec<String>,
    /// True when copied/cut with an empty selection (whole-line paste inserts above caret line).
    pub is_whole_line: bool,
}

impl ClipboardPayload {
    pub fn plain(text: String) -> Self {
        Self {
            text,
            per_caret_lines: Vec::new(),
            is_whole_line: false,
        }
    }

    pub fn whole_line(line: String) -> Self {
        Self {
            text: line,
            per_caret_lines: Vec::new(),
            is_whole_line: true,
        }
    }
}
