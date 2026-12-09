//! Multi-caret text editing, Smart Keys, navigation, clipboard operations, and line manipulation engine.

mod clipboard_ops;
mod lines;
mod multicaret;
mod navigation;
mod transforms;
mod typing;

#[cfg(test)]
mod tests;

#[cfg(test)]
use clipboard_ops::json_escape_string;
#[cfg(test)]
pub(crate) use clipboard_ops::paste_payload;
pub use clipboard_ops::{copy_payload, cut_payload, enclosing_string_on_line, paste_payload_smart};
pub use lines::{delete_line, duplicate_line_or_selection, move_lines, start_new_line};
pub use multicaret::{
    add_next_occurrence, rectangular_select, select_all_occurrences, unselect_occurrence,
};
pub use navigation::{
    enclosing_block_bounds, enclosing_block_bounds_filtered, matching_brace_pos,
    matching_brace_pos_filtered, move_carets,
};
pub use transforms::{
    convert_indents_to_spaces, convert_indents_to_tabs, delete_duplicate_lines, indent_or_unindent,
    reverse_lines, sort_lines_asc, sort_lines_desc, toggle_case, toggle_line_comment,
};
pub use typing::{
    backspace, delete_forward, delete_to_line_start, delete_word_backward, delete_word_forward,
    insert_newline_smart, insert_text,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveDir {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
    PageUp(usize),
    PageDown(usize),
}
