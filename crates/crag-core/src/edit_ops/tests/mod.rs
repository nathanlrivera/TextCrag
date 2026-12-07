mod clipboard;
mod lines_and_transforms;
mod typing_and_nav;

use crate::buffer::{BufferId, TextBuffer};

pub(super) fn buf(text: &str) -> TextBuffer {
    TextBuffer::from_str(BufferId(1), "test.rs", text)
}
