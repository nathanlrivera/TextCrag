//! Line endings, text encodings, indentation styles, binary detection, and LF normalization.

use encoding_rs::{
    CoderResult, EncoderResult, Encoding, BIG5, EUC_KR, GB18030, SHIFT_JIS, UTF_16BE, UTF_16LE,
    UTF_8, WINDOWS_1251, WINDOWS_1252,
};
use ropey::Rope;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineEnding {
    Lf,
    CrLf,
    Cr,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
            LineEnding::Cr => "\r",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LineEnding::Lf => "LF",
            LineEnding::CrLf => "CRLF",
            LineEnding::Cr => "CR",
        }
    }

    pub fn detect(text: &str) -> Self {
        let mut crlf = 0usize;
        let mut lf = 0usize;
        let mut cr = 0usize;
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\r' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    crlf += 1;
                    i += 2;
                    continue;
                }
                cr += 1;
            } else if bytes[i] == b'\n' {
                lf += 1;
            }
            i += 1;
        }
        if crlf > lf && crlf >= cr {
            LineEnding::CrLf
        } else if cr > lf && cr > crlf {
            LineEnding::Cr
        } else if lf > 0 {
            LineEnding::Lf
        } else if cfg!(windows) {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        }
    }
}

/// Location and value of a character that cannot be represented in a target [`FileEncoding`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnrepresentableChar {
    pub ch: char,
    /// 1-based line number.
    pub line: usize,
    /// 1-based column number (in Unicode scalar values).
    pub col: usize,
}

/// Summary of characters that cannot be encoded losslessly in a target [`FileEncoding`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EncodingLossReport {
    pub count: usize,
    pub samples: Vec<UnrepresentableChar>,
}

impl EncodingLossReport {
    pub fn is_lossless(&self) -> bool {
        self.count == 0
    }

    pub fn summary(&self) -> String {
        if self.samples.is_empty() {
            return format!("{} unrepresentable character(s)", self.count);
        }
        let sample_list: Vec<String> = self
            .samples
            .iter()
            .map(|s| {
                let cp = s.ch as u32;
                format!("'{}' (U+{cp:04X} at {}:{})", s.ch, s.line, s.col)
            })
            .collect();
        let more = self.count.saturating_sub(self.samples.len());
        if more > 0 {
            format!(
                "{} unrepresentable character(s), including {} (+{more} more)",
                self.count,
                sample_list.join(", ")
            )
        } else {
            format!(
                "{} unrepresentable character(s): {}",
                self.count,
                sample_list.join(", ")
            )
        }
    }
}

fn advance_line_col(slice: &str, line: &mut usize, col: &mut usize) {
    for c in slice.chars() {
        if c == '\n' {
            *line += 1;
            *col = 1;
        } else {
            *col += 1;
        }
    }
}

fn for_each_eol_segment(rope: &Rope, line_ending: LineEnding, mut f: impl FnMut(&str)) {
    let eol = line_ending.as_str();
    for chunk in rope.chunks() {
        if chunk.is_empty() {
            continue;
        }
        if line_ending == LineEnding::Lf || !chunk.as_bytes().contains(&b'\n') {
            f(chunk);
            continue;
        }
        let mut seg_start = 0usize;
        for (idx, b) in chunk.bytes().enumerate() {
            if b == b'\n' {
                if idx > seg_start {
                    f(&chunk[seg_start..idx]);
                }
                f(eol);
                seg_start = idx + 1;
            }
        }
        if seg_start < chunk.len() {
            f(&chunk[seg_start..]);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1252,
    Iso8859_1,
    Windows1251,
    ShiftJis,
    Gb18030,
    EucKr,
    Big5,
}

impl FileEncoding {
    pub fn label(self) -> &'static str {
        match self {
            FileEncoding::Utf8 => "UTF-8",
            FileEncoding::Utf8Bom => "UTF-8 BOM",
            FileEncoding::Utf16Le => "UTF-16 LE",
            FileEncoding::Utf16Be => "UTF-16 BE",
            FileEncoding::Windows1252 => "Windows-1252",
            FileEncoding::Iso8859_1 => "ISO-8859-1",
            FileEncoding::Windows1251 => "Windows-1251",
            FileEncoding::ShiftJis => "Shift_JIS",
            FileEncoding::Gb18030 => "GB18030",
            FileEncoding::EucKr => "EUC-KR",
            FileEncoding::Big5 => "Big5",
        }
    }

    pub fn all() -> &'static [FileEncoding] {
        &[
            FileEncoding::Utf8,
            FileEncoding::Utf8Bom,
            FileEncoding::Utf16Le,
            FileEncoding::Utf16Be,
            FileEncoding::Windows1252,
            FileEncoding::Iso8859_1,
            FileEncoding::Windows1251,
            FileEncoding::ShiftJis,
            FileEncoding::Gb18030,
            FileEncoding::EucKr,
            FileEncoding::Big5,
        ]
    }

    pub fn decode_auto(bytes: &[u8]) -> (String, FileEncoding) {
        let (decoded, enc, _) = Self::decode_auto_with_errors(bytes);
        (decoded, enc)
    }

    /// Auto-detects encoding from BOM or valid UTF-8 and decodes `bytes`, returning
    /// `(decoded_text, detected_encoding, had_decode_errors)`.
    pub fn decode_auto_with_errors(bytes: &[u8]) -> (String, FileEncoding, bool) {
        if let Some(payload) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
            let (cow, had_errors) = UTF_8.decode_without_bom_handling(payload);
            return (cow.into_owned(), FileEncoding::Utf8Bom, had_errors);
        }
        if let Some(payload) = bytes.strip_prefix(&[0xFF, 0xFE]) {
            let (cow, had_errors) = UTF_16LE.decode_without_bom_handling(payload);
            return (cow.into_owned(), FileEncoding::Utf16Le, had_errors);
        }
        if let Some(payload) = bytes.strip_prefix(&[0xFE, 0xFF]) {
            let (cow, had_errors) = UTF_16BE.decode_without_bom_handling(payload);
            return (cow.into_owned(), FileEncoding::Utf16Be, had_errors);
        }
        match std::str::from_utf8(bytes) {
            Ok(s) => (s.to_owned(), FileEncoding::Utf8, false),
            Err(_) => {
                let (cow, had_errors) = WINDOWS_1252.decode_without_bom_handling(bytes);
                (cow.into_owned(), FileEncoding::Windows1252, had_errors)
            }
        }
    }

    pub fn decode_with_fallback(
        bytes: &[u8],
        configured: Option<FileEncoding>,
    ) -> (String, FileEncoding) {
        if bytes.starts_with(&[0xEF, 0xBB, 0xBF])
            || bytes.starts_with(&[0xFF, 0xFE])
            || bytes.starts_with(&[0xFE, 0xFF])
        {
            return Self::decode_auto(bytes);
        }
        if let Some(enc) = configured {
            return (enc.decode_with(bytes), enc);
        }
        Self::decode_auto(bytes)
    }

    pub fn decode_with(self, bytes: &[u8]) -> String {
        match self {
            FileEncoding::Utf8 | FileEncoding::Utf8Bom => {
                let slice = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
                UTF_8.decode_without_bom_handling(slice).0.into_owned()
            }
            FileEncoding::Utf16Le => {
                let slice = bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes);
                UTF_16LE.decode_without_bom_handling(slice).0.into_owned()
            }
            FileEncoding::Utf16Be => {
                let slice = bytes.strip_prefix(&[0xFE, 0xFF]).unwrap_or(bytes);
                UTF_16BE.decode_without_bom_handling(slice).0.into_owned()
            }
            FileEncoding::Windows1252 => WINDOWS_1252
                .decode_without_bom_handling(bytes)
                .0
                .into_owned(),
            FileEncoding::Iso8859_1 => bytes.iter().map(|&b| b as char).collect(),
            FileEncoding::Windows1251 => WINDOWS_1251
                .decode_without_bom_handling(bytes)
                .0
                .into_owned(),
            FileEncoding::ShiftJis => SHIFT_JIS.decode_without_bom_handling(bytes).0.into_owned(),
            FileEncoding::Gb18030 => GB18030.decode_without_bom_handling(bytes).0.into_owned(),
            FileEncoding::EucKr => EUC_KR.decode_without_bom_handling(bytes).0.into_owned(),
            FileEncoding::Big5 => BIG5.decode_without_bom_handling(bytes).0.into_owned(),
        }
    }

    /// Decodes `bytes` using `self` without stripping a leading BOM, returning
    /// `(decoded_text, had_decode_errors)`.
    pub fn decode_without_bom_with_errors(self, bytes: &[u8]) -> (String, bool) {
        match self {
            FileEncoding::Utf8 | FileEncoding::Utf8Bom => {
                let (cow, had_errors) = UTF_8.decode_without_bom_handling(bytes);
                (cow.into_owned(), had_errors)
            }
            FileEncoding::Utf16Le => {
                let (cow, had_errors) = UTF_16LE.decode_without_bom_handling(bytes);
                (cow.into_owned(), had_errors)
            }
            FileEncoding::Utf16Be => {
                let (cow, had_errors) = UTF_16BE.decode_without_bom_handling(bytes);
                (cow.into_owned(), had_errors)
            }
            FileEncoding::Iso8859_1 => (bytes.iter().map(|&b| b as char).collect(), false),
            other => {
                if let Some(enc) = other.encoding_rs_table() {
                    let (cow, had_errors) = enc.decode_without_bom_handling(bytes);
                    (cow.into_owned(), had_errors)
                } else {
                    (other.decode_with(bytes), false)
                }
            }
        }
    }

    pub fn encode(self, text: &str) -> Vec<u8> {
        self.encode_with_bom(text, true)
    }

    pub fn encode_with_bom(self, text: &str, include_utf16_bom: bool) -> Vec<u8> {
        match self {
            FileEncoding::Utf8 => text.as_bytes().to_vec(),
            FileEncoding::Utf8Bom => {
                let mut out = Vec::with_capacity(text.len() + 3);
                out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
                out.extend_from_slice(text.as_bytes());
                out
            }
            FileEncoding::Utf16Le => {
                let mut out =
                    Vec::with_capacity(text.len() * 2 + usize::from(include_utf16_bom) * 2);
                if include_utf16_bom {
                    out.extend_from_slice(&[0xFF, 0xFE]);
                }
                for u in text.encode_utf16() {
                    out.extend_from_slice(&u.to_le_bytes());
                }
                out
            }
            FileEncoding::Utf16Be => {
                let mut out =
                    Vec::with_capacity(text.len() * 2 + usize::from(include_utf16_bom) * 2);
                if include_utf16_bom {
                    out.extend_from_slice(&[0xFE, 0xFF]);
                }
                for u in text.encode_utf16() {
                    out.extend_from_slice(&u.to_be_bytes());
                }
                out
            }
            FileEncoding::Windows1252 => WINDOWS_1252.encode(text).0.into_owned(),
            FileEncoding::Iso8859_1 => text
                .chars()
                .map(|c| if (c as u32) <= 0xFF { c as u8 } else { b'?' })
                .collect(),
            FileEncoding::Windows1251 => WINDOWS_1251.encode(text).0.into_owned(),
            FileEncoding::ShiftJis => SHIFT_JIS.encode(text).0.into_owned(),
            FileEncoding::Gb18030 => GB18030.encode(text).0.into_owned(),
            FileEncoding::EucKr => EUC_KR.encode(text).0.into_owned(),
            FileEncoding::Big5 => BIG5.encode(text).0.into_owned(),
        }
    }

    /// Streams `rope` directly into encoded bytes with `line_ending` conversion and optional BOM,
    /// avoiding full-file `rope.to_string()` and `.replace()` intermediate allocations.
    pub(super) fn encode_rope_with_bom(
        self,
        rope: &Rope,
        line_ending: LineEnding,
        include_utf16_bom: bool,
    ) -> Vec<u8> {
        let extra_eol = if line_ending == LineEnding::CrLf {
            rope.len_lines()
        } else {
            0
        };
        let byte_est = rope.len_bytes().saturating_add(extra_eol);

        match self {
            FileEncoding::Utf8 => {
                let mut out = Vec::with_capacity(byte_est);
                for_each_eol_segment(rope, line_ending, |seg| {
                    out.extend_from_slice(seg.as_bytes());
                });
                out
            }
            FileEncoding::Utf8Bom => {
                let mut out = Vec::with_capacity(byte_est + 3);
                out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
                for_each_eol_segment(rope, line_ending, |seg| {
                    out.extend_from_slice(seg.as_bytes());
                });
                out
            }
            FileEncoding::Utf16Le => {
                let mut out = Vec::with_capacity(
                    byte_est.saturating_mul(2) + usize::from(include_utf16_bom) * 2,
                );
                if include_utf16_bom {
                    out.extend_from_slice(&[0xFF, 0xFE]);
                }
                for_each_eol_segment(rope, line_ending, |seg| {
                    for u in seg.encode_utf16() {
                        out.extend_from_slice(&u.to_le_bytes());
                    }
                });
                out
            }
            FileEncoding::Utf16Be => {
                let mut out = Vec::with_capacity(
                    byte_est.saturating_mul(2) + usize::from(include_utf16_bom) * 2,
                );
                if include_utf16_bom {
                    out.extend_from_slice(&[0xFE, 0xFF]);
                }
                for_each_eol_segment(rope, line_ending, |seg| {
                    for u in seg.encode_utf16() {
                        out.extend_from_slice(&u.to_be_bytes());
                    }
                });
                out
            }
            FileEncoding::Iso8859_1 => {
                let mut out = Vec::with_capacity(byte_est);
                for_each_eol_segment(rope, line_ending, |seg| {
                    for c in seg.chars() {
                        out.push(if (c as u32) <= 0xFF { c as u8 } else { b'?' });
                    }
                });
                out
            }
            other => {
                let Some(enc) = other.encoding_rs_table() else {
                    return Vec::new();
                };
                let mut out = Vec::with_capacity(byte_est);
                let mut encoder = enc.new_encoder();
                let mut dst = [0u8; 8192];
                for_each_eol_segment(rope, line_ending, |seg| {
                    let mut off = 0usize;
                    while off < seg.len() {
                        let (res, read, written, _) =
                            encoder.encode_from_utf8(&seg[off..], &mut dst, false);
                        out.extend_from_slice(&dst[..written]);
                        off += read;
                        match res {
                            CoderResult::InputEmpty => break,
                            CoderResult::OutputFull => continue,
                        }
                    }
                });
                loop {
                    let (res, _, written, _) = encoder.encode_from_utf8("", &mut dst, true);
                    out.extend_from_slice(&dst[..written]);
                    match res {
                        CoderResult::InputEmpty => break,
                        CoderResult::OutputFull => continue,
                    }
                }
                out
            }
        }
    }

    pub fn is_unicode(self) -> bool {
        matches!(
            self,
            FileEncoding::Utf8
                | FileEncoding::Utf8Bom
                | FileEncoding::Utf16Le
                | FileEncoding::Utf16Be
        )
    }

    pub(super) fn encoding_rs_table(self) -> Option<&'static Encoding> {
        match self {
            FileEncoding::Windows1252 => Some(WINDOWS_1252),
            FileEncoding::Windows1251 => Some(WINDOWS_1251),
            FileEncoding::ShiftJis => Some(SHIFT_JIS),
            FileEncoding::Gb18030 => Some(GB18030),
            FileEncoding::EucKr => Some(EUC_KR),
            FileEncoding::Big5 => Some(BIG5),
            FileEncoding::Utf8
            | FileEncoding::Utf8Bom
            | FileEncoding::Utf16Le
            | FileEncoding::Utf16Be
            | FileEncoding::Iso8859_1 => None,
        }
    }

    /// Scans `text` for characters that cannot be represented losslessly in `self`,
    /// recording up to `max_samples` 1-based `(line, col)` sample locations.
    pub fn find_unrepresentable_chars(self, text: &str, max_samples: usize) -> EncodingLossReport {
        self.find_unrepresentable_chars_in_chunks(std::iter::once(text), max_samples)
    }

    /// Scans UTF-8 chunks (such as `Rope::chunks()`) for characters unrepresentable in `self`
    /// without allocating a contiguous full-file `String`.
    pub(super) fn find_unrepresentable_chars_in_chunks<'a>(
        self,
        chunks: impl Iterator<Item = &'a str>,
        max_samples: usize,
    ) -> EncodingLossReport {
        if self.is_unicode() {
            return EncodingLossReport::default();
        }
        let mut report = EncodingLossReport::default();
        let mut line = 1usize;
        let mut col = 1usize;

        if self == FileEncoding::Iso8859_1 {
            for chunk in chunks {
                for ch in chunk.chars() {
                    if (ch as u32) > 0xFF {
                        report.count += 1;
                        if report.samples.len() < max_samples {
                            report.samples.push(UnrepresentableChar { ch, line, col });
                        }
                    }
                    if ch == '\n' {
                        line += 1;
                        col = 1;
                    } else {
                        col += 1;
                    }
                }
            }
            return report;
        }

        let Some(enc) = self.encoding_rs_table() else {
            return report;
        };
        let mut encoder = enc.new_encoder();
        let mut dst = [0u8; 4096];
        for chunk in chunks {
            let mut offset = 0usize;
            while offset < chunk.len() {
                let (res, read, _) =
                    encoder.encode_from_utf8_without_replacement(&chunk[offset..], &mut dst, false);
                match res {
                    EncoderResult::InputEmpty => {
                        advance_line_col(&chunk[offset..offset + read], &mut line, &mut col);
                        break;
                    }
                    EncoderResult::OutputFull => {
                        advance_line_col(&chunk[offset..offset + read], &mut line, &mut col);
                        offset += read;
                    }
                    EncoderResult::Unmappable(ch) => {
                        let ch_len = ch.len_utf8();
                        let prefix_end = offset + read.saturating_sub(ch_len);
                        advance_line_col(&chunk[offset..prefix_end], &mut line, &mut col);
                        report.count += 1;
                        if report.samples.len() < max_samples {
                            report.samples.push(UnrepresentableChar { ch, line, col });
                        }
                        if ch == '\n' {
                            line += 1;
                            col = 1;
                        } else {
                            col += 1;
                        }
                        offset += read;
                    }
                }
            }
        }
        let _ = encoder.encode_from_utf8_without_replacement("", &mut dst, true);
        report
    }

    /// Returns a copy of `text` with every character unrepresentable in `self` replaced by `'?'`.
    pub fn replace_unrepresentable_with_qmark(self, text: &str) -> String {
        if self.is_unicode() {
            return text.to_owned();
        }
        if self == FileEncoding::Iso8859_1 {
            return text
                .chars()
                .map(|c| if (c as u32) <= 0xFF { c } else { '?' })
                .collect();
        }
        let Some(enc) = self.encoding_rs_table() else {
            return text.to_owned();
        };
        let mut out = String::with_capacity(text.len());
        let mut encoder = enc.new_encoder();
        let mut dst = [0u8; 4096];
        let mut offset = 0usize;
        while offset < text.len() {
            let (res, read, _) =
                encoder.encode_from_utf8_without_replacement(&text[offset..], &mut dst, true);
            match res {
                EncoderResult::InputEmpty => {
                    out.push_str(&text[offset..offset + read]);
                    break;
                }
                EncoderResult::OutputFull => {
                    out.push_str(&text[offset..offset + read]);
                    offset += read;
                }
                EncoderResult::Unmappable(ch) => {
                    let ch_len = ch.len_utf8();
                    let prefix_end = offset + read.saturating_sub(ch_len);
                    out.push_str(&text[offset..prefix_end]);
                    out.push('?');
                    offset += read;
                }
            }
        }
        out
    }
}

/// Returns `true` if `bytes` begins with the matching UTF-16 BOM for `encoding`
/// (or `true` for non-UTF-16 encodings where UTF-16 BOM does not apply).
pub fn has_utf16_bom_bytes(encoding: FileEncoding, bytes: &[u8]) -> bool {
    match encoding {
        FileEncoding::Utf16Le => bytes.starts_with(&[0xFF, 0xFE]),
        FileEncoding::Utf16Be => bytes.starts_with(&[0xFE, 0xFF]),
        _ => true,
    }
}

/// Detects likely binary files by checking for a `NUL` byte (`0x00`) within the first 8 KiB,
/// while exempting UTF-16 LE/BE BOM streams where zero bytes are part of valid code units.
pub fn is_likely_binary(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return false;
    }
    let probe = &bytes[..bytes.len().min(8192)];
    probe.contains(&0x00)
}

/// Formats up to the first 4 KiB of a binary file as a safe read-only hex + ASCII preview.
pub(super) fn format_binary_hex_preview(bytes: &[u8], total_len: u64) -> String {
    const MAX_PREVIEW_BYTES: usize = 4096;
    let slice = &bytes[..bytes.len().min(MAX_PREVIEW_BYTES)];
    let mut out = String::with_capacity(slice.len() * 4 + 128);
    for (row_idx, chunk) in slice.chunks(16).enumerate() {
        let offset = row_idx * 16;
        let _ = write!(out, "{offset:08X}: ");
        for i in 0..16 {
            if let Some(&b) = chunk.get(i) {
                let _ = write!(out, "{b:02X} ");
            } else {
                out.push_str("   ");
            }
            if i == 7 {
                out.push(' ');
            }
        }
        out.push_str(" |");
        for &b in chunk {
            if b.is_ascii_graphic() || b == b' ' {
                out.push(b as char);
            } else {
                out.push('.');
            }
        }
        out.push_str("|\n");
    }
    if total_len > MAX_PREVIEW_BYTES as u64 {
        let _ = writeln!(
            out,
            "\n... showing first {MAX_PREVIEW_BYTES} of {total_len} bytes (read-only binary preview)"
        );
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndentStyle {
    Spaces(u8),
    Tabs(u8),
}

impl Default for IndentStyle {
    fn default() -> Self {
        IndentStyle::Spaces(4)
    }
}

impl IndentStyle {
    pub fn width(self) -> usize {
        match self {
            IndentStyle::Spaces(n) | IndentStyle::Tabs(n) => (n.max(1)) as usize,
        }
    }

    pub fn unit_str(self) -> String {
        match self {
            IndentStyle::Spaces(n) => " ".repeat(n.max(1) as usize),
            IndentStyle::Tabs(_) => "\t".to_string(),
        }
    }

    pub fn label(self) -> String {
        match self {
            IndentStyle::Spaces(n) => format!("{n} spaces"),
            IndentStyle::Tabs(n) => format!("Tab ({n})"),
        }
    }

    pub fn detect(text: &str) -> Self {
        let mut tabs = 0usize;
        let mut two = 0usize;
        let mut four = 0usize;
        for line in text.lines().take(200) {
            if line.starts_with('\t') {
                tabs += 1;
            } else if line.starts_with("    ") {
                four += 1;
            } else if line.starts_with("  ") && !line.starts_with("   ") {
                two += 1;
            }
        }
        if tabs > four && tabs > two {
            IndentStyle::Tabs(4)
        } else if two > four {
            IndentStyle::Spaces(2)
        } else {
            IndentStyle::Spaces(4)
        }
    }
}

/// Normalizes `\r\n` and standalone `\r` line endings to `\n` in a single pass,
/// returning `Cow::Borrowed` without allocating when `text` contains no `\r`.
pub fn normalize_to_lf(text: &str) -> Cow<'_, str> {
    if !text.as_bytes().contains(&b'\r') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            if i > seg_start {
                out.push_str(&text[seg_start..i]);
            }
            out.push('\n');
            i += if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                2
            } else {
                1
            };
            seg_start = i;
        } else {
            i += 1;
        }
    }
    if seg_start < bytes.len() {
        out.push_str(&text[seg_start..]);
    }
    Cow::Owned(out)
}
