//! Unified syntax snapshot types: highlight spans, color swatches, folds, structure outline,
//! syntax diagnostics, and AST ranges.

use crate::language::LanguageId;
use crag_core::ThemeKind;
use std::sync::{Arc, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    Normal,
    Keyword,
    ControlKeyword,
    Type,
    Class,
    FunctionDecl,
    FunctionCall,
    Method,
    Macro,
    Annotation,
    Field,
    Constant,
    Parameter,
    Variable,
    String,
    StringEscape,
    Number,
    Boolean,
    Operator,
    Punctuation,
    Tag,
    Attribute,
    Comment,
    DocComment,
    Heading,
    JsonKey,
    Error,
    // CSV rainbow columns & Log severities
    CsvCol0,
    CsvCol1,
    CsvCol2,
    CsvCol3,
    CsvCol4,
    CsvCol5,
    LogWarn,
    LogInfo,
}

impl TokenKind {
    pub fn is_comment(self) -> bool {
        matches!(self, TokenKind::Comment | TokenKind::DocComment)
    }

    pub fn is_string(self) -> bool {
        matches!(self, TokenKind::String | TokenKind::StringEscape)
    }

    /// Syntax token RGB colors for Basalt Monolith, Graphite Slate, Limestone Light, and High Contrast.
    pub fn rgb(self, theme: ThemeKind) -> [u8; 3] {
        match theme {
            ThemeKind::GraphiteSlate => match self {
                TokenKind::Normal
                | TokenKind::Variable
                | TokenKind::Parameter
                | TokenKind::FunctionCall
                | TokenKind::Method
                | TokenKind::Operator
                | TokenKind::Punctuation
                | TokenKind::CsvCol0 => [196, 200, 204], // #C4C8CC graphite
                // "Warm mineral": rose keywords, steel-cyan types, sand functions,
                // clay macros, lavender-gray fields, sage strings, copper numbers.
                TokenKind::Keyword
                | TokenKind::ControlKeyword
                | TokenKind::Boolean
                | TokenKind::StringEscape
                | TokenKind::CsvCol5 => [205, 142, 170], // #CD8EAA dusty rose
                TokenKind::Type | TokenKind::Class => [124, 190, 204], // #7CBECC steel-cyan
                TokenKind::FunctionDecl | TokenKind::Heading | TokenKind::CsvCol3 => {
                    [226, 201, 150] // #E2C996 sand
                }
                TokenKind::Macro | TokenKind::Annotation => [196, 160, 120], // #C4A078 clay
                TokenKind::Field
                | TokenKind::Constant
                | TokenKind::JsonKey
                | TokenKind::CsvCol4 => [170, 164, 204], // #AAA4CC lavender-gray
                TokenKind::String | TokenKind::CsvCol1 => [150, 184, 138],   // #96B88A sage
                TokenKind::Number | TokenKind::CsvCol2 => [214, 150, 108],   // #D6966C copper
                TokenKind::Tag => [220, 170, 130],                           // #DCAA82
                TokenKind::Attribute => [176, 182, 190],                     // #B0B6BE
                TokenKind::Comment => [126, 132, 128],                       // #7E8480
                TokenKind::DocComment => [140, 150, 120],                    // #8C9678
                TokenKind::Error => [240, 110, 110],
                TokenKind::LogWarn => [214, 170, 80],
                TokenKind::LogInfo => [130, 176, 150],
            },
            ThemeKind::BasaltMonolith => match self {
                TokenKind::Normal
                | TokenKind::Variable
                | TokenKind::Parameter
                | TokenKind::CsvCol0 => [226, 228, 233], // #E2E4E9 neutral off-white
                TokenKind::Keyword
                | TokenKind::ControlKeyword
                | TokenKind::Boolean
                | TokenKind::Tag
                | TokenKind::Heading
                | TokenKind::CsvCol2
                | TokenKind::LogInfo => [108, 178, 247], // #6CB2F7
                TokenKind::Type | TokenKind::Class | TokenKind::CsvCol5 => [126, 214, 206], // #7ED6CE
                TokenKind::FunctionDecl | TokenKind::StringEscape | TokenKind::CsvCol3 => {
                    [240, 198, 116] // #F0C674
                }
                TokenKind::FunctionCall | TokenKind::Method => [165, 208, 255], // #A5D0FF
                TokenKind::Macro | TokenKind::Annotation => [224, 159, 90],     // #E09F5A
                TokenKind::Field
                | TokenKind::Constant
                | TokenKind::JsonKey
                | TokenKind::Attribute
                | TokenKind::CsvCol4 => [184, 162, 232], // #B8A2E8
                TokenKind::String | TokenKind::CsvCol1 => [142, 201, 148],      // #8EC994
                TokenKind::Number => [125, 196, 228],                           // #7DC4E4
                TokenKind::Operator | TokenKind::Punctuation => [154, 159, 168], // #9A9FA8 neutral
                TokenKind::Comment => [104, 107, 116],                          // #686B74 neutral
                TokenKind::DocComment => [122, 168, 142],                       // #7AA88E
                TokenKind::Error => [255, 110, 107],                            // #FF6E6B
                TokenKind::LogWarn => [224, 175, 62],
            },
            ThemeKind::LimestoneLight => match self {
                TokenKind::Normal
                | TokenKind::Variable
                | TokenKind::Parameter
                | TokenKind::FunctionCall
                | TokenKind::Method
                | TokenKind::Operator
                | TokenKind::Punctuation
                | TokenKind::CsvCol0 => [8, 8, 8],
                TokenKind::Keyword
                | TokenKind::ControlKeyword
                | TokenKind::Boolean
                | TokenKind::StringEscape
                | TokenKind::Tag
                | TokenKind::Heading => [18, 68, 168],
                TokenKind::Type
                | TokenKind::Class
                | TokenKind::FunctionDecl
                | TokenKind::CsvCol5 => [14, 108, 132],
                TokenKind::Macro | TokenKind::Annotation => [148, 118, 18],
                TokenKind::Field
                | TokenKind::Constant
                | TokenKind::JsonKey
                | TokenKind::CsvCol3 => [124, 34, 150],
                TokenKind::String | TokenKind::CsvCol1 | TokenKind::LogInfo => [20, 122, 46],
                TokenKind::Number | TokenKind::Attribute | TokenKind::CsvCol2 => [28, 92, 208],
                TokenKind::Comment => [130, 134, 140],
                TokenKind::DocComment => [92, 124, 96],
                TokenKind::Error => [214, 39, 40],
                TokenKind::CsvCol4 => [148, 96, 18],
                TokenKind::LogWarn => [176, 120, 0],
            },
            ThemeKind::HighContrast => match self {
                TokenKind::Normal
                | TokenKind::Variable
                | TokenKind::Parameter
                | TokenKind::CsvCol0 => [255, 255, 255],
                TokenKind::Keyword
                | TokenKind::ControlKeyword
                | TokenKind::Boolean
                | TokenKind::CsvCol5 => [255, 155, 66],
                TokenKind::Type | TokenKind::Class => [110, 231, 255],
                TokenKind::FunctionDecl | TokenKind::Heading | TokenKind::CsvCol3 => {
                    [255, 230, 109]
                }
                TokenKind::FunctionCall | TokenKind::Method => [230, 230, 255],
                TokenKind::Macro | TokenKind::Annotation => [255, 255, 90],
                TokenKind::Field
                | TokenKind::Constant
                | TokenKind::JsonKey
                | TokenKind::CsvCol4 => [237, 134, 255],
                TokenKind::String | TokenKind::CsvCol1 | TokenKind::LogInfo => [110, 255, 130],
                TokenKind::StringEscape => [255, 180, 90],
                TokenKind::Number | TokenKind::CsvCol2 => [100, 200, 255],
                TokenKind::Operator | TokenKind::Punctuation => [235, 235, 235],
                TokenKind::Tag => [255, 220, 90],
                TokenKind::Attribute => [170, 255, 170],
                TokenKind::Comment | TokenKind::DocComment => [160, 210, 160],
                TokenKind::Error => [255, 90, 90],
                TokenKind::LogWarn => [255, 220, 60],
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighlightSpan {
    /// 0-based char column start on line.
    pub start_col: usize,
    /// 0-based char column end (exclusive) on line.
    pub end_col: usize,
    pub kind: TokenKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldKind {
    Block,
    Imports,
    Comment,
    Region,
    CustomSelection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldRegion {
    pub start_line: usize,
    pub end_line: usize,
    pub kind: FoldKind,
    pub placeholder: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AstRange {
    pub start_byte: u32,
    pub end_byte: u32,
}

#[derive(Debug, Clone)]
pub struct SyntaxSnapshot {
    pub language: LanguageId,
    pub buffer_version: u64,
    pub is_analyzed: bool,
    pub lines: Vec<Arc<Vec<HighlightSpan>>>,
    pub folds: Vec<FoldRegion>,
    pub ast_ranges: Vec<AstRange>,
}

impl SyntaxSnapshot {
    /// Returns a shared empty line span buffer to avoid per-line heap allocations.
    pub fn empty_line() -> Arc<Vec<HighlightSpan>> {
        static EMPTY: OnceLock<Arc<Vec<HighlightSpan>>> = OnceLock::new();
        Arc::clone(EMPTY.get_or_init(|| Arc::new(Vec::new())))
    }

    pub fn empty(language: LanguageId, buffer_version: u64, line_count: usize) -> Self {
        Self {
            language,
            buffer_version,
            is_analyzed: false,
            lines: vec![Self::empty_line(); line_count.max(1)],
            folds: Vec::new(),
            ast_ranges: Vec::new(),
        }
    }

    pub fn is_valid_for_version(&self, buffer_version: u64) -> bool {
        self.is_analyzed && self.buffer_version == buffer_version
    }

    pub fn token_at(&self, line: usize, col: usize) -> TokenKind {
        let Some(spans) = self.lines.get(line) else {
            return TokenKind::Normal;
        };
        let idx = spans.partition_point(|s| s.end_col <= col);
        if let Some(s) = spans.get(idx) {
            if col >= s.start_col && col < s.end_col {
                return s.kind;
            }
        }
        TokenKind::Normal
    }
}

fn strip_keyword_with_boundary<'a>(s: &'a str, kw: &str) -> Option<&'a str> {
    if s.len() < kw.len() || !s.is_char_boundary(kw.len()) {
        return None;
    }
    if !s[..kw.len()].eq_ignore_ascii_case(kw) {
        return None;
    }
    let rest = &s[kw.len()..];
    match rest.chars().next() {
        None => Some(rest),
        Some(c) if !(c.is_alphanumeric() || c == '_') => Some(rest),
        Some(_) => None,
    }
}

/// Custom `#region` / `#endregion` marker parsed from a single source line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegionMarkerKind {
    Start(String),
    End,
}

/// Parses a single source line for `#region` / `#endregion`, `// region` / `// endregion`,
/// or `<!-- region -->` / `<!-- endregion -->` markers.
pub fn parse_region_marker_line(line: &str) -> Option<RegionMarkerKind> {
    let t = line.trim();
    let (is_html_comment, after_prefix) = if let Some(rest) = t.strip_prefix("<!--") {
        (true, rest.trim_start())
    } else if let Some(rest) = t.strip_prefix("//") {
        (false, rest.trim_start())
    } else {
        let rest = t.strip_prefix('#')?;
        (false, rest.trim_start())
    };

    if let Some(mut stripped) = strip_keyword_with_boundary(after_prefix, "region") {
        if is_html_comment {
            stripped = stripped.trim_end().strip_suffix("-->").unwrap_or(stripped);
        }
        let title = stripped.trim().to_string();
        Some(RegionMarkerKind::Start(if title.is_empty() {
            "region...".into()
        } else {
            title
        }))
    } else if strip_keyword_with_boundary(after_prefix, "endregion").is_some() {
        Some(RegionMarkerKind::End)
    } else {
        None
    }
}

/// Pairs sorted `(line_index, RegionMarkerKind)` markers into [`FoldRegion`] entries.
pub fn build_region_folds_from_markers(
    markers: &[(usize, RegionMarkerKind)],
    out: &mut Vec<FoldRegion>,
) {
    let mut stack: Vec<(usize, &str)> = Vec::new();
    for (line_idx, kind) in markers {
        match kind {
            RegionMarkerKind::Start(label) => stack.push((*line_idx, label.as_str())),
            RegionMarkerKind::End => {
                if let Some((start_line, label)) = stack.pop() {
                    if *line_idx > start_line {
                        out.push(FoldRegion {
                            start_line,
                            end_line: *line_idx,
                            kind: FoldKind::Region,
                            placeholder: label.to_string(),
                        });
                    }
                }
            }
        }
    }
}

fn scan_region_fold_line(
    idx: usize,
    line: &str,
    stack: &mut Vec<(usize, String)>,
    out: &mut Vec<FoldRegion>,
) {
    match parse_region_marker_line(line) {
        Some(RegionMarkerKind::Start(label)) => stack.push((idx, label)),
        Some(RegionMarkerKind::End) => {
            if let Some((start_line, label)) = stack.pop() {
                if idx > start_line {
                    out.push(FoldRegion {
                        start_line,
                        end_line: idx,
                        kind: FoldKind::Region,
                        placeholder: label,
                    });
                }
            }
        }
        None => {}
    }
}

/// Scans `#region` / `#endregion` and `// region` / `// endregion` custom markers across any language.
pub fn extract_region_folds(text: &str, out: &mut Vec<FoldRegion>) {
    let mut stack: Vec<(usize, String)> = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        scan_region_fold_line(idx, line, &mut stack, out);
    }
}

/// Scans `#region` / `#endregion` custom markers directly from a [`crag_core::ropey::Rope`]
/// without allocating a full-file `String`.
pub fn extract_region_folds_from_rope(rope: &crag_core::ropey::Rope, out: &mut Vec<FoldRegion>) {
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut scratch = String::new();
    for (idx, line) in rope.lines().enumerate() {
        if let Some(s) = line.as_str() {
            scan_region_fold_line(idx, s, &mut stack, out);
        } else {
            scratch.clear();
            for chunk in line.chunks() {
                scratch.push_str(chunk);
            }
            scan_region_fold_line(idx, &scratch, &mut stack, out);
        }
    }
}

#[cfg(test)]
mod tests;
