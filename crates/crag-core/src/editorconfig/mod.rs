//! Hierarchical `.editorconfig` parser and resolver.

use crate::buffer::{FileEncoding, IndentStyle, LineEnding};
use globset::GlobBuilder;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorConfigProps {
    pub indent_style_raw: Option<String>,
    pub indent_size: Option<u8>,
    indent_size_is_tab: bool,
    pub tab_width: Option<u8>,
    pub end_of_line: Option<LineEnding>,
    pub charset: Option<FileEncoding>,
    pub trim_trailing_whitespace: Option<bool>,
    pub insert_final_newline: Option<bool>,
}

impl EditorConfigProps {
    pub fn indent_style(&self) -> Option<IndentStyle> {
        let effective_indent_size = if self.indent_size_is_tab {
            self.tab_width
        } else {
            self.indent_size
        };
        let size = effective_indent_size.or(self.tab_width).unwrap_or(4);
        match self.indent_style_raw.as_deref() {
            Some("tab") => Some(IndentStyle::Tabs(self.tab_width.unwrap_or(size))),
            Some("space") => Some(IndentStyle::Spaces(size)),
            None if effective_indent_size.or(self.tab_width).is_some() => {
                Some(IndentStyle::Spaces(size))
            }
            _ => None,
        }
    }

    pub fn resolve_for_file(file_path: &Path) -> Option<Self> {
        if file_path.as_os_str().is_empty() {
            return None;
        }
        let abs_path = if file_path.is_absolute() {
            file_path.to_path_buf()
        } else if let Ok(cwd) = std::env::current_dir() {
            cwd.join(file_path)
        } else {
            file_path.to_path_buf()
        };
        let mut config_files: Vec<(PathBuf, String)> = Vec::new();
        let mut cur = abs_path.parent();
        while let Some(dir) = cur {
            let candidate = dir.join(".editorconfig");
            if candidate.is_file() {
                let Ok(text) = fs::read_to_string(&candidate) else {
                    break;
                };
                let is_root = is_root_editorconfig(&text);
                config_files.push((candidate, text));
                if is_root {
                    break;
                }
            }
            cur = dir.parent();
        }
        if config_files.is_empty() {
            return None;
        }

        // Apply from outermost directory to innermost so closer `.editorconfig` overrides parents
        config_files.reverse();
        let mut props = EditorConfigProps::default();
        let mut matched_any = false;

        for (cfg_path, content) in config_files {
            let cfg_dir = cfg_path.parent().unwrap_or_else(|| Path::new(""));
            let rel = abs_path
                .strip_prefix(cfg_dir)
                .unwrap_or(&abs_path)
                .to_string_lossy()
                .replace('\\', "/");
            if apply_editorconfig_text(&content, &rel, &mut props) {
                matched_any = true;
            }
        }

        if matched_any {
            Some(props)
        } else {
            None
        }
    }
}

fn is_root_editorconfig(text: &str) -> bool {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
            continue;
        }
        if t.starts_with('[') {
            break;
        }
        if let Some((k, v)) = t.split_once('=') {
            if k.trim().eq_ignore_ascii_case("root") && v.trim().eq_ignore_ascii_case("true") {
                return true;
            }
        }
    }
    false
}

fn expand_editorconfig_doublestar(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() + 4);
    let bytes = pattern.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let at_seg_start = i == 0 || bytes[i - 1] == b'/';
        if at_seg_start
            && bytes[i..].starts_with(b"**")
            && i + 2 < bytes.len()
            && bytes[i + 2] != b'/'
        {
            out.push_str("**/*");
            i += 2;
        } else {
            let ch = pattern[i..].chars().next().unwrap_or_default();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn section_matches(section: &str, rel_path: &str) -> bool {
    let raw = if section.contains('/') {
        section.trim_start_matches('/').to_string()
    } else {
        format!("**/{section}")
    };
    let pattern = expand_editorconfig_doublestar(&raw);
    let Ok(glob) = GlobBuilder::new(&pattern).literal_separator(true).build() else {
        return false;
    };
    let matcher = glob.compile_matcher();
    matcher.is_match(rel_path)
}

fn apply_editorconfig_text(text: &str, rel_path: &str, props: &mut EditorConfigProps) -> bool {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut in_matching_section = false;
    let mut matched = false;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() > 2 {
            let section = &line[1..line.len() - 1];
            in_matching_section = section_matches(section, rel_path);
            if in_matching_section {
                matched = true;
            }
            continue;
        }
        if !in_matching_section {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_ascii_lowercase();
            match key.as_str() {
                "indent_style" => match val.as_str() {
                    "tab" | "space" => props.indent_style_raw = Some(val),
                    "unset" => props.indent_style_raw = None,
                    _ => {}
                },
                "indent_size" => {
                    if val == "unset" {
                        props.indent_size = None;
                        props.indent_size_is_tab = false;
                    } else if val == "tab" {
                        props.indent_size = props.tab_width;
                        props.indent_size_is_tab = true;
                    } else if let Ok(n) = val.parse::<u8>() {
                        props.indent_size = Some(n.clamp(1, 16));
                        props.indent_size_is_tab = false;
                    }
                }
                "tab_width" => {
                    if val == "unset" {
                        props.tab_width = None;
                    } else if let Ok(n) = val.parse::<u8>() {
                        props.tab_width = Some(n.clamp(1, 16));
                    }
                    if props.indent_size_is_tab {
                        props.indent_size = props.tab_width;
                    }
                }
                "end_of_line" => match val.as_str() {
                    "lf" => props.end_of_line = Some(LineEnding::Lf),
                    "crlf" => props.end_of_line = Some(LineEnding::CrLf),
                    "cr" => props.end_of_line = Some(LineEnding::Cr),
                    "unset" => props.end_of_line = None,
                    _ => {}
                },
                "charset" => match val.as_str() {
                    "utf-8" => props.charset = Some(FileEncoding::Utf8),
                    "utf-8-bom" => props.charset = Some(FileEncoding::Utf8Bom),
                    "utf-16le" => props.charset = Some(FileEncoding::Utf16Le),
                    "utf-16be" => props.charset = Some(FileEncoding::Utf16Be),
                    "latin1" => props.charset = Some(FileEncoding::Iso8859_1),
                    "unset" => props.charset = None,
                    _ => {}
                },
                "trim_trailing_whitespace" => match val.as_str() {
                    "true" => props.trim_trailing_whitespace = Some(true),
                    "false" => props.trim_trailing_whitespace = Some(false),
                    "unset" => props.trim_trailing_whitespace = None,
                    _ => {}
                },
                "insert_final_newline" => match val.as_str() {
                    "true" => props.insert_final_newline = Some(true),
                    "false" => props.insert_final_newline = Some(false),
                    "unset" => props.insert_final_newline = None,
                    _ => {}
                },
                _ => {}
            }
        }
    }
    matched
}
