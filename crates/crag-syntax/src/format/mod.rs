//! Lossless native JSON formatting & CST navigation utilities (`Format JSON`, `Sort JSON Keys`,
//! `Minify JSON`, `JSONPath` at caret, and JSON container folding).

mod lossless;
mod navigation;

pub use lossless::{format_json, minify_json, sort_json_keys_pretty};
pub use navigation::{json_fold_range_at_byte, json_path_at_byte};

#[cfg(test)]
mod tests;
