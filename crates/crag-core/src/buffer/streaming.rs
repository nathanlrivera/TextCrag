//! Streaming file reader into a LF-normalized `Rope` with 128-bit content hashing,
//! BOM / encoding detection, line-ending counting, and indentation sampling.

use super::encoding::{
    format_binary_hex_preview, is_likely_binary, FileEncoding, IndentStyle, LineEnding,
};
use encoding_rs::{
    CoderResult, Encoding, BIG5, EUC_KR, GB18030, SHIFT_JIS, UTF_16BE, UTF_16LE, UTF_8,
    WINDOWS_1251, WINDOWS_1252,
};
use ropey::{Rope, RopeBuilder};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

const STREAM_CHUNK_BYTES: usize = 256 * 1024;
const INDENT_SAMPLE_CAP: usize = 16 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct Hash128 {
    h1: u64,
    h2: u64,
    buf: [u8; 8],
    buf_len: usize,
    total_len: u64,
}

impl Default for Hash128 {
    fn default() -> Self {
        Self::new()
    }
}

impl Hash128 {
    pub const fn new() -> Self {
        Self {
            h1: 0xcbf2_9ce4_8422_2325,
            h2: 0x9e37_79b9_7f4a_7c15,
            buf: [0u8; 8],
            buf_len: 0,
            total_len: 0,
        }
    }

    #[inline]
    const fn fmix64(mut k: u64) -> u64 {
        k ^= k >> 33;
        k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
        k ^= k >> 33;
        k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        k ^ (k >> 33)
    }

    #[inline]
    fn mix_word(&mut self, word: u64) {
        self.h1 ^= word;
        self.h1 = self.h1.wrapping_mul(0x0100_0000_01b3_0001).rotate_left(13);
        self.h1 = self.h1.wrapping_add(self.h2);
        self.h2 = self.h2.wrapping_add(word ^ 0x517c_c1b7_2722_0a95);
        self.h2 = self.h2.wrapping_mul(0xbf58_476d_1ce4_e5b9).rotate_right(17);
        self.h2 ^= self.h1;
    }

    pub fn update(&mut self, mut bytes: &[u8]) {
        self.total_len = self.total_len.wrapping_add(bytes.len() as u64);
        if self.buf_len > 0 {
            let take = (8 - self.buf_len).min(bytes.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&bytes[..take]);
            self.buf_len += take;
            bytes = &bytes[take..];
            if self.buf_len == 8 {
                let word = u64::from_le_bytes(self.buf);
                self.buf_len = 0;
                self.mix_word(word);
            }
        }
        let (chunks, rem) = bytes.as_chunks::<8>();
        for &chunk in chunks {
            self.mix_word(u64::from_le_bytes(chunk));
        }
        if !rem.is_empty() {
            self.buf[..rem.len()].copy_from_slice(rem);
            self.buf_len = rem.len();
        }
    }

    pub fn update_u64(&mut self, value: u64) {
        self.update(&value.to_le_bytes());
    }

    pub fn update_len_prefixed(&mut self, bytes: &[u8]) {
        self.update_u64(bytes.len() as u64);
        self.update(bytes);
    }

    pub fn update_str(&mut self, s: &str) {
        self.update_len_prefixed(s.as_bytes());
    }

    pub fn finish(mut self) -> u128 {
        if self.buf_len > 0 {
            for b in self.buf_len..8 {
                self.buf[b] = 0;
            }
            let word = u64::from_le_bytes(self.buf);
            self.mix_word(word);
        }
        self.mix_word(self.total_len ^ ((self.buf_len as u64) << 56));
        let mut h1 = Self::fmix64(self.h1 ^ self.h2);
        let mut h2 = Self::fmix64(self.h2.wrapping_add(h1));
        h1 = Self::fmix64(h1 ^ h2);
        h2 = Self::fmix64(h2 ^ h1);
        ((h1 as u128) << 64) | (h2 as u128)
    }
}

pub(super) struct SampleTracker {
    pub(super) hasher: Hash128,
    pub(super) total_len: u64,
}

impl SampleTracker {
    pub(super) fn new() -> Self {
        Self {
            hasher: Hash128::new(),
            total_len: 0,
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.hasher.update(bytes);
        self.total_len += bytes.len() as u64;
    }
}

pub(super) struct StreamedFileDetails {
    pub(super) rope: Rope,
    pub(super) encoding: FileEncoding,
    pub(super) has_utf16_le_bom: bool,
    pub(super) has_utf16_be_bom: bool,
    pub(super) line_ending: LineEnding,
    pub(super) indent_style: IndentStyle,
    pub(super) is_binary: bool,
    pub(super) had_decode_errors: bool,
    pub(super) bytes_len: u64,
    pub(super) content_hash: u128,
}

#[derive(Default)]
struct StreamStats {
    crlf: usize,
    lf: usize,
    cr: usize,
    indent_sample: String,
}

impl StreamStats {
    fn finish_line_ending(&self) -> LineEnding {
        if self.crlf > self.lf && self.crlf >= self.cr {
            LineEnding::CrLf
        } else if self.cr > self.lf && self.cr > self.crlf {
            LineEnding::Cr
        } else if self.lf > 0 {
            LineEnding::Lf
        } else if cfg!(windows) {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        }
    }

    fn record_sample(&mut self, normalized_chunk: &str) {
        if self.indent_sample.len() >= INDENT_SAMPLE_CAP || normalized_chunk.is_empty() {
            return;
        }
        let remaining = INDENT_SAMPLE_CAP - self.indent_sample.len();
        if normalized_chunk.len() <= remaining {
            self.indent_sample.push_str(normalized_chunk);
        } else {
            let mut end = remaining;
            while end > 0 && !normalized_chunk.is_char_boundary(end) {
                end -= 1;
            }
            self.indent_sample.push_str(&normalized_chunk[..end]);
        }
    }
}

fn append_normalized_chunk(
    builder: &mut RopeBuilder,
    mut chunk: &str,
    pending_cr: &mut bool,
    stats: &mut StreamStats,
    scratch: &mut String,
) {
    if *pending_cr {
        if let Some(rest) = chunk.strip_prefix('\n') {
            stats.crlf += 1;
            builder.append("\n");
            stats.record_sample("\n");
            chunk = rest;
        } else {
            stats.cr += 1;
            builder.append("\n");
            stats.record_sample("\n");
        }
        *pending_cr = false;
    }
    if chunk.is_empty() {
        return;
    }
    if let Some(without_cr) = chunk.strip_suffix('\r') {
        *pending_cr = true;
        chunk = without_cr;
    }
    if chunk.is_empty() {
        return;
    }
    if !chunk.as_bytes().contains(&b'\r') {
        stats.lf += chunk.as_bytes().iter().filter(|&&b| b == b'\n').count();
        stats.record_sample(chunk);
        builder.append(chunk);
        return;
    }

    scratch.clear();
    scratch.reserve(chunk.len());
    let bytes = chunk.as_bytes();
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            if i > seg_start {
                scratch.push_str(&chunk[seg_start..i]);
            }
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                stats.crlf += 1;
                i += 2;
            } else {
                stats.cr += 1;
                i += 1;
            }
            scratch.push('\n');
            seg_start = i;
        } else {
            if bytes[i] == b'\n' {
                stats.lf += 1;
            }
            i += 1;
        }
    }
    if seg_start < bytes.len() {
        scratch.push_str(&chunk[seg_start..]);
    }
    stats.record_sample(scratch);
    builder.append(scratch);
}

#[cfg(test)]
fn stream_with_decoder(
    payload: &[u8],
    encoding: &'static Encoding,
) -> (Rope, LineEnding, IndentStyle) {
    let mut decoder = encoding.new_decoder_without_bom_handling();
    let mut builder = RopeBuilder::new();
    let mut decode_buf = String::with_capacity(STREAM_CHUNK_BYTES);
    let mut norm_scratch = String::new();
    let mut pending_cr = false;
    let mut stats = StreamStats::default();

    let mut offset = 0usize;
    loop {
        let end = (offset + STREAM_CHUNK_BYTES).min(payload.len());
        let is_last = end == payload.len();
        let mut slice_off = offset;
        loop {
            decode_buf.clear();
            let (res, read, _) =
                decoder.decode_to_string(&payload[slice_off..end], &mut decode_buf, is_last);
            slice_off += read;
            if !decode_buf.is_empty() {
                append_normalized_chunk(
                    &mut builder,
                    &decode_buf,
                    &mut pending_cr,
                    &mut stats,
                    &mut norm_scratch,
                );
            }
            match res {
                CoderResult::InputEmpty => break,
                CoderResult::OutputFull => continue,
            }
        }
        offset = end;
        if offset >= payload.len() {
            break;
        }
    }
    if pending_cr {
        stats.cr += 1;
        builder.append("\n");
        stats.record_sample("\n");
    }
    let le = stats.finish_line_ending();
    let indent = IndentStyle::detect(&stats.indent_sample);
    (builder.finish(), le, indent)
}

/// Streams raw file bytes (in tests) into a normalized LF [`Rope`] in 256 KiB chunks.
#[cfg(test)]
pub(super) fn stream_bytes_into_rope(
    bytes: &[u8],
) -> (Rope, FileEncoding, LineEnding, IndentStyle) {
    if let Some(payload) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let (rope, le, indent) = stream_with_decoder(payload, UTF_8);
        return (rope, FileEncoding::Utf8Bom, le, indent);
    }
    if let Some(payload) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (rope, le, indent) = stream_with_decoder(payload, UTF_16LE);
        return (rope, FileEncoding::Utf16Le, le, indent);
    }
    if let Some(payload) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (rope, le, indent) = stream_with_decoder(payload, UTF_16BE);
        return (rope, FileEncoding::Utf16Be, le, indent);
    }

    // Fast zero-copy UTF-8 streaming pass; falls back to Windows-1252 on any invalid UTF-8 byte.
    let mut builder = RopeBuilder::new();
    let mut norm_scratch = String::new();
    let mut pending_cr = false;
    let mut stats = StreamStats::default();
    let mut pos = 0usize;
    let mut valid_utf8 = true;

    while pos < bytes.len() {
        let end = (pos + STREAM_CHUNK_BYTES).min(bytes.len());
        let slice = &bytes[pos..end];
        match std::str::from_utf8(slice) {
            Ok(s) => {
                append_normalized_chunk(
                    &mut builder,
                    s,
                    &mut pending_cr,
                    &mut stats,
                    &mut norm_scratch,
                );
                pos = end;
            }
            Err(err) => {
                let valid = err.valid_up_to();
                if err.error_len().is_none() && end < bytes.len() && valid > 0 {
                    if let Ok(prefix) = std::str::from_utf8(&slice[..valid]) {
                        append_normalized_chunk(
                            &mut builder,
                            prefix,
                            &mut pending_cr,
                            &mut stats,
                            &mut norm_scratch,
                        );
                    }
                    pos += valid;
                } else {
                    valid_utf8 = false;
                    break;
                }
            }
        }
    }

    if valid_utf8 {
        if pending_cr {
            stats.cr += 1;
            builder.append("\n");
            stats.record_sample("\n");
        }
        let le = stats.finish_line_ending();
        let indent = IndentStyle::detect(&stats.indent_sample);
        return (builder.finish(), FileEncoding::Utf8, le, indent);
    }

    let (rope, le, indent) = stream_with_decoder(bytes, WINDOWS_1252);
    (rope, FileEncoding::Windows1252, le, indent)
}

fn stream_reader_with_decoder(
    file: &mut File,
    read_buf: &mut [u8],
    initial_filled: usize,
    bom_skip: usize,
    encoding: &'static Encoding,
    tracker: &mut SampleTracker,
) -> io::Result<(Rope, LineEnding, IndentStyle, bool)> {
    let mut decoder = encoding.new_decoder_without_bom_handling();
    let mut builder = RopeBuilder::new();
    let mut decode_buf = String::with_capacity(read_buf.len().min(STREAM_CHUNK_BYTES));
    let mut norm_scratch = String::new();
    let mut pending_cr = false;
    let mut had_decode_errors = false;
    let mut stats = StreamStats::default();

    let mut process_chunk = |chunk: &[u8]| {
        let mut off = 0usize;
        while off < chunk.len() {
            decode_buf.clear();
            let (res, read, had_errors) =
                decoder.decode_to_string(&chunk[off..], &mut decode_buf, false);
            if had_errors {
                had_decode_errors = true;
            }
            off += read;
            if !decode_buf.is_empty() {
                append_normalized_chunk(
                    &mut builder,
                    &decode_buf,
                    &mut pending_cr,
                    &mut stats,
                    &mut norm_scratch,
                );
            }
            match res {
                CoderResult::InputEmpty => break,
                CoderResult::OutputFull => continue,
            }
        }
    };

    if initial_filled > 0 {
        let start = bom_skip.min(initial_filled);
        if start < initial_filled {
            process_chunk(&read_buf[start..initial_filled]);
        }
    }

    loop {
        let n = file.read(read_buf)?;
        if n == 0 {
            break;
        }
        tracker.push(&read_buf[..n]);
        process_chunk(&read_buf[..n]);
    }

    loop {
        decode_buf.clear();
        let (res, _, had_errors) = decoder.decode_to_string(&[], &mut decode_buf, true);
        if had_errors {
            had_decode_errors = true;
        }
        if !decode_buf.is_empty() {
            append_normalized_chunk(
                &mut builder,
                &decode_buf,
                &mut pending_cr,
                &mut stats,
                &mut norm_scratch,
            );
        }
        match res {
            CoderResult::InputEmpty => break,
            CoderResult::OutputFull => continue,
        }
    }

    if pending_cr {
        stats.cr += 1;
        builder.append("\n");
        stats.record_sample("\n");
    }
    let le = stats.finish_line_ending();
    let indent = IndentStyle::detect(&stats.indent_sample);
    Ok((builder.finish(), le, indent, had_decode_errors))
}

fn stream_reader_iso8859_1(
    file: &mut File,
    read_buf: &mut [u8],
    initial_filled: usize,
    tracker: &mut SampleTracker,
) -> io::Result<(Rope, LineEnding, IndentStyle)> {
    let mut builder = RopeBuilder::new();
    let mut norm_scratch = String::new();
    let mut decoded_chunk = String::with_capacity(read_buf.len().min(STREAM_CHUNK_BYTES));
    let mut pending_cr = false;
    let mut stats = StreamStats::default();

    let mut process_chunk = |chunk: &[u8]| {
        decoded_chunk.clear();
        decoded_chunk.reserve(chunk.len());
        for &b in chunk {
            decoded_chunk.push(b as char);
        }
        append_normalized_chunk(
            &mut builder,
            &decoded_chunk,
            &mut pending_cr,
            &mut stats,
            &mut norm_scratch,
        );
    };

    if initial_filled > 0 {
        process_chunk(&read_buf[..initial_filled]);
    }
    loop {
        let n = file.read(read_buf)?;
        if n == 0 {
            break;
        }
        tracker.push(&read_buf[..n]);
        process_chunk(&read_buf[..n]);
    }
    if pending_cr {
        stats.cr += 1;
        builder.append("\n");
        stats.record_sample("\n");
    }
    let le = stats.finish_line_ending();
    let indent = IndentStyle::detect(&stats.indent_sample);
    Ok((builder.finish(), le, indent))
}

fn stream_reader_utf8_with_fallback(
    file: &mut File,
    read_buf: &mut [u8],
    initial_filled: usize,
    tracker: &mut SampleTracker,
) -> io::Result<(Rope, FileEncoding, LineEnding, IndentStyle, bool)> {
    let mut builder = RopeBuilder::new();
    let mut norm_scratch = String::new();
    let mut pending_cr = false;
    let mut stats = StreamStats::default();
    let mut filled = initial_filled;
    let mut eof = false;
    let mut valid_utf8 = true;

    loop {
        if filled == 0 && eof {
            break;
        }
        let mut carry = 0usize;
        if filled > 0 {
            match std::str::from_utf8(&read_buf[..filled]) {
                Ok(s) => {
                    append_normalized_chunk(
                        &mut builder,
                        s,
                        &mut pending_cr,
                        &mut stats,
                        &mut norm_scratch,
                    );
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    if err.error_len().is_none() && !eof {
                        if valid > 0 {
                            if let Ok(prefix) = std::str::from_utf8(&read_buf[..valid]) {
                                append_normalized_chunk(
                                    &mut builder,
                                    prefix,
                                    &mut pending_cr,
                                    &mut stats,
                                    &mut norm_scratch,
                                );
                            }
                        }
                        carry = filled - valid;
                        read_buf.copy_within(valid..filled, 0);
                    } else {
                        valid_utf8 = false;
                        break;
                    }
                }
            }
        }
        if eof {
            break;
        }
        let n = file.read(&mut read_buf[carry..])?;
        if n == 0 {
            eof = true;
            filled = carry;
        } else {
            tracker.push(&read_buf[carry..carry + n]);
            filled = carry + n;
        }
    }

    if valid_utf8 {
        if pending_cr {
            stats.cr += 1;
            builder.append("\n");
            stats.record_sample("\n");
        }
        let le = stats.finish_line_ending();
        let indent = IndentStyle::detect(&stats.indent_sample);
        return Ok((builder.finish(), FileEncoding::Utf8, le, indent, false));
    }

    drop(builder);
    file.seek(SeekFrom::Start(0))?;
    *tracker = SampleTracker::new();
    let (rope, le, indent, had_decode_errors) =
        stream_reader_with_decoder(file, read_buf, 0, 0, WINDOWS_1252, tracker)?;
    Ok((
        rope,
        FileEncoding::Windows1252,
        le,
        indent,
        had_decode_errors,
    ))
}

fn stream_with_explicit_encoding(
    file: &mut File,
    read_buf: &mut [u8],
    initial_filled: usize,
    encoding: FileEncoding,
    tracker: &mut SampleTracker,
) -> io::Result<(Rope, LineEnding, IndentStyle, bool)> {
    let head = &read_buf[..initial_filled];
    match encoding {
        FileEncoding::Utf8 | FileEncoding::Utf8Bom => {
            let skip = if head.starts_with(&[0xEF, 0xBB, 0xBF]) {
                3
            } else {
                0
            };
            stream_reader_with_decoder(file, read_buf, initial_filled, skip, UTF_8, tracker)
        }
        FileEncoding::Utf16Le => {
            let skip = if head.starts_with(&[0xFF, 0xFE]) {
                2
            } else {
                0
            };
            stream_reader_with_decoder(file, read_buf, initial_filled, skip, UTF_16LE, tracker)
        }
        FileEncoding::Utf16Be => {
            let skip = if head.starts_with(&[0xFE, 0xFF]) {
                2
            } else {
                0
            };
            stream_reader_with_decoder(file, read_buf, initial_filled, skip, UTF_16BE, tracker)
        }
        FileEncoding::Iso8859_1 => {
            let (rope, le, indent) =
                stream_reader_iso8859_1(file, read_buf, initial_filled, tracker)?;
            Ok((rope, le, indent, false))
        }
        FileEncoding::Windows1252 => {
            stream_reader_with_decoder(file, read_buf, initial_filled, 0, WINDOWS_1252, tracker)
        }
        FileEncoding::Windows1251 => {
            stream_reader_with_decoder(file, read_buf, initial_filled, 0, WINDOWS_1251, tracker)
        }
        FileEncoding::ShiftJis => {
            stream_reader_with_decoder(file, read_buf, initial_filled, 0, SHIFT_JIS, tracker)
        }
        FileEncoding::Gb18030 => {
            stream_reader_with_decoder(file, read_buf, initial_filled, 0, GB18030, tracker)
        }
        FileEncoding::EucKr => {
            stream_reader_with_decoder(file, read_buf, initial_filled, 0, EUC_KR, tracker)
        }
        FileEncoding::Big5 => {
            stream_reader_with_decoder(file, read_buf, initial_filled, 0, BIG5, tracker)
        }
    }
}

pub(super) fn stream_file_into_rope(
    file: &mut File,
    file_len: u64,
    configured_charset: Option<FileEncoding>,
    force_encoding: bool,
) -> io::Result<StreamedFileDetails> {
    let cap = (file_len as usize).clamp(8192, STREAM_CHUNK_BYTES);
    let mut read_buf = vec![0u8; cap];
    let mut filled = 0usize;
    let probe_target = 8192.min(read_buf.len());
    while filled < probe_target {
        let n = file.read(&mut read_buf[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }

    let head_probe = &read_buf[..filled];
    let has_utf16_le_bom = head_probe.starts_with(&[0xFF, 0xFE]);
    let has_utf16_be_bom = head_probe.starts_with(&[0xFE, 0xFF]);
    let has_utf8_bom = head_probe.starts_with(&[0xEF, 0xBB, 0xBF]);
    let allow_nul_for_utf16 = matches!(
        configured_charset,
        Some(FileEncoding::Utf16Le | FileEncoding::Utf16Be)
    );
    if !force_encoding && !allow_nul_for_utf16 && is_likely_binary(head_probe) {
        let preview = format_binary_hex_preview(head_probe, file_len.max(filled as u64));
        return Ok(StreamedFileDetails {
            rope: Rope::from_str(&preview),
            encoding: FileEncoding::Utf8,
            has_utf16_le_bom: false,
            has_utf16_be_bom: false,
            line_ending: LineEnding::Lf,
            indent_style: IndentStyle::Spaces(4),
            is_binary: true,
            had_decode_errors: false,
            bytes_len: file_len,
            content_hash: 0,
        });
    }

    let mut tracker = SampleTracker::new();
    tracker.push(head_probe);

    let (rope, encoding, line_ending, indent_style, had_decode_errors) =
        if let Some(enc) = configured_charset {
            let bom_overrides_charset = !force_encoding
                && ((has_utf16_le_bom && enc != FileEncoding::Utf16Le)
                    || (has_utf16_be_bom && enc != FileEncoding::Utf16Be));
            if bom_overrides_charset {
                if has_utf16_le_bom {
                    let (r, le, ind, lossy) = stream_reader_with_decoder(
                        file,
                        &mut read_buf,
                        filled,
                        2,
                        UTF_16LE,
                        &mut tracker,
                    )?;
                    (r, FileEncoding::Utf16Le, le, ind, lossy)
                } else {
                    let (r, le, ind, lossy) = stream_reader_with_decoder(
                        file,
                        &mut read_buf,
                        filled,
                        2,
                        UTF_16BE,
                        &mut tracker,
                    )?;
                    (r, FileEncoding::Utf16Be, le, ind, lossy)
                }
            } else {
                let (r, le, ind, lossy) =
                    stream_with_explicit_encoding(file, &mut read_buf, filled, enc, &mut tracker)?;
                (r, enc, le, ind, lossy)
            }
        } else if has_utf8_bom {
            let (r, le, ind, lossy) =
                stream_reader_with_decoder(file, &mut read_buf, filled, 3, UTF_8, &mut tracker)?;
            (r, FileEncoding::Utf8Bom, le, ind, lossy)
        } else if has_utf16_le_bom {
            let (r, le, ind, lossy) =
                stream_reader_with_decoder(file, &mut read_buf, filled, 2, UTF_16LE, &mut tracker)?;
            (r, FileEncoding::Utf16Le, le, ind, lossy)
        } else if has_utf16_be_bom {
            let (r, le, ind, lossy) =
                stream_reader_with_decoder(file, &mut read_buf, filled, 2, UTF_16BE, &mut tracker)?;
            (r, FileEncoding::Utf16Be, le, ind, lossy)
        } else {
            stream_reader_utf8_with_fallback(file, &mut read_buf, filled, &mut tracker)?
        };

    let bytes_len = tracker.total_len;
    let content_hash = tracker.hasher.finish();
    Ok(StreamedFileDetails {
        rope,
        encoding,
        has_utf16_le_bom,
        has_utf16_be_bom,
        line_ending,
        indent_style,
        is_binary: false,
        had_decode_errors,
        bytes_len,
        content_hash,
    })
}
