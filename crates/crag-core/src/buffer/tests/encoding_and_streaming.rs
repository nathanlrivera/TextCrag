use super::super::*;

#[test]
fn line_ending_methods_and_detection() {
    assert_eq!(LineEnding::Lf.as_str(), "\n");
    assert_eq!(LineEnding::CrLf.as_str(), "\r\n");
    assert_eq!(LineEnding::Cr.as_str(), "\r");
    assert_eq!(LineEnding::Lf.label(), "LF");
    assert_eq!(LineEnding::CrLf.label(), "CRLF");
    assert_eq!(LineEnding::Cr.label(), "CR");

    assert_eq!(LineEnding::detect("a\nb\nc\n"), LineEnding::Lf);
    assert_eq!(LineEnding::detect("a\r\nb\r\n"), LineEnding::CrLf);
    assert_eq!(LineEnding::detect("a\rb\rc\r"), LineEnding::Cr);
    // Tie between CRLF and LF favors LF (`crlf > lf` is false)
    assert_eq!(LineEnding::detect("a\r\nb\nc"), LineEnding::Lf);
    // Tie between CRLF and CR favors CRLF (`crlf >= cr`)
    assert_eq!(LineEnding::detect("a\r\nb\rc"), LineEnding::CrLf);
    // No newlines falls back to platform default
    let expected_default = if cfg!(windows) {
        LineEnding::CrLf
    } else {
        LineEnding::Lf
    };
    assert_eq!(LineEnding::detect("single line"), expected_default);
    assert_eq!(LineEnding::detect(""), expected_default);

    // normalize_to_lf covers fast path and mixed \r\r\n
    assert_eq!(normalize_to_lf("plain\nline"), "plain\nline");
    assert_eq!(normalize_to_lf("a\r\nb\rc\r\r\nd"), "a\nb\nc\n\nd");
}

#[test]
fn file_encoding_roundtrips_labels_and_auto_detection() {
    assert_eq!(FileEncoding::all().len(), 11);
    assert_eq!(FileEncoding::Utf8.label(), "UTF-8");
    assert_eq!(FileEncoding::Utf8Bom.label(), "UTF-8 BOM");
    assert_eq!(FileEncoding::Utf16Le.label(), "UTF-16 LE");
    assert_eq!(FileEncoding::Utf16Be.label(), "UTF-16 BE");
    assert_eq!(FileEncoding::Windows1252.label(), "Windows-1252");
    assert_eq!(FileEncoding::Iso8859_1.label(), "ISO-8859-1");
    assert_eq!(FileEncoding::Windows1251.label(), "Windows-1251");
    assert_eq!(FileEncoding::ShiftJis.label(), "Shift_JIS");
    assert_eq!(FileEncoding::Gb18030.label(), "GB18030");
    assert_eq!(FileEncoding::EucKr.label(), "EUC-KR");
    assert_eq!(FileEncoding::Big5.label(), "Big5");

    let unicode_sample = "Hello, café 🦀 日本語\nLine 2";
    for enc in [
        FileEncoding::Utf8,
        FileEncoding::Utf8Bom,
        FileEncoding::Utf16Le,
        FileEncoding::Utf16Be,
    ] {
        let bytes = enc.encode(unicode_sample);
        let (decoded_auto, detected) = FileEncoding::decode_auto(&bytes);
        assert_eq!(detected, enc);
        assert_eq!(decoded_auto, unicode_sample);
        assert_eq!(enc.decode_with(&bytes), unicode_sample);
    }

    // Utf8 decode_with strips BOM if present
    let bom_bytes = FileEncoding::Utf8Bom.encode("bom text");
    assert_eq!(FileEncoding::Utf8.decode_with(&bom_bytes), "bom text");

    // Windows-1252 roundtrip & auto-detection fallback on invalid UTF-8 bytes
    let win_sample = "Price: €10 — café";
    let win_bytes = FileEncoding::Windows1252.encode(win_sample);
    let (decoded_auto, detected) = FileEncoding::decode_auto(&win_bytes);
    assert_eq!(detected, FileEncoding::Windows1252);
    assert_eq!(decoded_auto, win_sample);
    assert_eq!(
        FileEncoding::Windows1252.decode_with(&win_bytes),
        win_sample
    );

    // ISO-8859-1 roundtrip for Latin-1 range and `?` fallback for > 0xFF
    let latin_sample = "café naïve £10";
    let latin_bytes = FileEncoding::Iso8859_1.encode(latin_sample);
    assert_eq!(
        FileEncoding::Iso8859_1.decode_with(&latin_bytes),
        latin_sample
    );
    let lossy = FileEncoding::Iso8859_1.encode("A🦀B");
    assert_eq!(lossy, b"A?B");

    // International legacy encodings roundtrip cleanly
    let cases = [
        (FileEncoding::Windows1251, "Привет, мир!"),
        (FileEncoding::ShiftJis, "こんにちは世界"),
        (FileEncoding::Gb18030, "你好，世界！"),
        (FileEncoding::EucKr, "안녕하세요 세계"),
        (FileEncoding::Big5, "繁體中文測試"),
    ];
    for (enc, sample) in cases {
        let bytes = enc.encode(sample);
        assert_eq!(
            enc.decode_with(&bytes),
            sample,
            "roundtrip failed for {enc:?}"
        );
    }
}

#[test]
fn indent_style_detection_and_formatting() {
    assert_eq!(IndentStyle::default(), IndentStyle::Spaces(4));
    assert_eq!(IndentStyle::Spaces(0).width(), 1);
    assert_eq!(IndentStyle::Tabs(0).width(), 1);
    assert_eq!(IndentStyle::Spaces(2).unit_str(), "  ");
    assert_eq!(IndentStyle::Spaces(0).unit_str(), " ");
    assert_eq!(IndentStyle::Tabs(4).unit_str(), "\t");
    assert_eq!(IndentStyle::Spaces(2).label(), "2 spaces");
    assert_eq!(IndentStyle::Tabs(8).label(), "Tab (8)");

    assert_eq!(
        IndentStyle::detect("\tline1\n\tline2\n    space\n"),
        IndentStyle::Tabs(4)
    );
    assert_eq!(
        IndentStyle::detect("  a\n  b\n    c\n"),
        IndentStyle::Spaces(2)
    );
    assert_eq!(
        IndentStyle::detect("    a\n    b\n  c\n"),
        IndentStyle::Spaces(4)
    );
    assert_eq!(IndentStyle::detect("no indent\n"), IndentStyle::Spaces(4));
}

#[test]
fn large_file_threshold_and_buffered_stream_from_file() {
    // In-memory large buffer flag
    let big_str = "a".repeat(LARGE_FILE_THRESHOLD_BYTES as usize);
    let mem_buf = TextBuffer::from_str(BufferId(1), "big.txt", &big_str);
    assert!(mem_buf.is_large_file);

    // Disk file >= LARGE_FILE_THRESHOLD_BYTES exercises chunked buffered streaming in from_file
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("huge.log");
    let payload = vec![b'x'; LARGE_FILE_THRESHOLD_BYTES as usize];
    fs::write(&path, &payload).unwrap();

    let disk_buf = TextBuffer::from_file(BufferId(2), &path).unwrap();
    assert!(disk_buf.is_large_file);
    assert_eq!(disk_buf.len_chars(), LARGE_FILE_THRESHOLD_BYTES as usize);
    assert_eq!(disk_buf.disk_len, LARGE_FILE_THRESHOLD_BYTES);
}

#[test]
fn line_cow_no_nl_borrows_single_chunk_and_handles_multichunk() {
    let short = TextBuffer::from_str(BufferId(1), "s.txt", "alpha\nbeta");
    assert!(matches!(short.line_cow_no_nl(0), Cow::Borrowed("alpha")));
    assert!(matches!(short.line_cow_no_nl(1), Cow::Borrowed("beta")));
    assert!(matches!(short.line_cow_no_nl(99), Cow::Borrowed("")));

    // A long line (> 4KB) spans multiple rope chunks and strips trailing '\n' cleanly
    let long_line = "x".repeat(4096);
    let long_text = format!("{long_line}\ntail");
    let long_buf = TextBuffer::from_str(BufferId(2), "l.txt", &long_text);
    assert_eq!(long_buf.line_cow_no_nl(0).as_ref(), long_line.as_str());
    assert_eq!(long_buf.line_cow_no_nl(1).as_ref(), "tail");
}

#[test]
fn binary_detection_hex_preview_atomic_write_and_save_auto_preserves_caret_line() {
    // NUL byte triggers binary detection, while UTF-16 LE/BE BOM is exempted
    assert!(is_likely_binary(b"\x7fELF\x00\x01\x02"));
    assert!(!is_likely_binary(b"plain utf-8 text\n"));
    let utf16_le = FileEncoding::Utf16Le.encode("hello");
    let utf16_be = FileEncoding::Utf16Be.encode("hello");
    assert!(!is_likely_binary(&utf16_le));
    assert!(!is_likely_binary(&utf16_be));

    let tmp = tempfile::tempdir().unwrap();
    let bin_path = tmp.path().join("blob.bin");
    fs::write(&bin_path, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();

    let mut bin_buf = TextBuffer::from_file(BufferId(10), &bin_path).unwrap();
    assert!(bin_buf.is_binary);
    assert!(bin_buf.read_only);
    assert!(bin_buf.text().contains("00000000: 89 50 4E 47"));
    assert!(bin_buf.text().contains("|.PNG"));
    // Large binary preview includes the truncation footer
    let big_preview = format_binary_hex_preview(&vec![0u8; 4096], 8192);
    assert!(big_preview.contains("read-only binary preview"));
    let mut carets = CaretSet::single(0);
    assert_eq!(
        bin_buf
            .save(TrimWhitespaceMode::None, false, &mut carets)
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    // Explicit reload_with_encoding switches out of binary preview mode
    bin_buf
        .reload_with_encoding(FileEncoding::Iso8859_1, &mut carets)
        .unwrap();
    assert!(!bin_buf.is_binary);

    // Atomic write leaves no sibling .textcrag-tmp-* files
    let doc_path = tmp.path().join("doc.txt");
    atomic_write_file(&doc_path, b"first   \nsecond   \n").unwrap();
    let leftovers: Vec<_> = fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains(".textcrag-tmp-"))
        .collect();
    assert!(leftovers.is_empty());

    // save_auto does NOT trim trailing whitespace on lines with active carets,
    // while trimming other modified lines
    let mut doc = TextBuffer::from_file(BufferId(11), &doc_path).unwrap();
    doc.modified_lines.insert(0);
    doc.modified_lines.insert(1);
    let mut auto_carets = CaretSet::single(8); // end of line 0 ("first   ")
    doc.save_auto(TrimWhitespaceMode::ModifiedLines, false, &mut auto_carets)
        .unwrap();
    assert_eq!(doc.text(), "first   \nsecond\n");
    assert_eq!(fs::read_to_string(&doc_path).unwrap(), "first   \nsecond\n");
}

#[test]
fn streaming_rope_loader_handles_chunk_boundary_crlf_utf8_utf16_and_win1252() {
    // Place `\r\n` and a 4-byte emoji `🚀` right across the 256 KiB chunk boundary
    let mut raw = vec![b'a'; 256 * 1024 - 1];
    raw.extend_from_slice(b"\r\n"); // `\r` at 262143, `\n` at 262144
    raw.extend_from_slice(&vec![b'b'; 256 * 1024 - 3]);
    raw.extend_from_slice("🚀日本語\r\ntail\r\n".as_bytes());

    let (rope, enc, le, _) = stream_bytes_into_rope(&raw);
    assert_eq!(enc, FileEncoding::Utf8);
    assert_eq!(le, LineEnding::CrLf);
    let expected = normalize_to_lf(&FileEncoding::decode_auto(&raw).0).into_owned();
    assert_eq!(rope.to_string(), expected);

    // UTF-16LE BOM streaming roundtrip
    let u16_bytes = FileEncoding::Utf16Le.encode("line1\r\n日本語\r\n");
    let (u16_rope, u16_enc, u16_le, _) = stream_bytes_into_rope(&u16_bytes);
    assert_eq!(u16_enc, FileEncoding::Utf16Le);
    assert_eq!(u16_le, LineEnding::CrLf);
    assert_eq!(u16_rope.to_string(), "line1\n日本語\n");

    // Windows-1252 fallback on invalid UTF-8 byte beyond the first chunk
    let mut w1252 = vec![b'x'; 256 * 1024 + 5];
    w1252.push(0xE9); // 'é' in Windows-1252, invalid UTF-8
    w1252.extend_from_slice(b"\n");
    let (w_rope, w_enc, w_le, _) = stream_bytes_into_rope(&w1252);
    assert_eq!(w_enc, FileEncoding::Windows1252);
    assert_eq!(w_le, LineEnding::Lf);
    assert!(w_rope.to_string().ends_with("é\n"));
}

#[test]
fn unrepresentable_encoding_detection_replacement_and_save_guard() {
    // Unicode encodings are always lossless
    assert!(FileEncoding::Utf8
        .find_unrepresentable_chars("café € 日本語 🧗", 5)
        .is_lossless());
    assert_eq!(
        FileEncoding::Utf8.replace_unrepresentable_with_qmark("café €"),
        "café €"
    );

    // ISO-8859-1 supports é (U+00E9) but NOT € (U+20AC)
    let iso_loss = FileEncoding::Iso8859_1.find_unrepresentable_chars("café €", 5);
    assert_eq!(iso_loss.count, 1);
    assert_eq!(iso_loss.samples.len(), 1);
    assert_eq!(iso_loss.samples[0].ch, '€');
    assert_eq!(iso_loss.samples[0].line, 1);
    assert_eq!(iso_loss.samples[0].col, 6);
    assert_eq!(
        FileEncoding::Iso8859_1.replace_unrepresentable_with_qmark("café €"),
        "café ?"
    );

    // Windows-1252 supports € (0x80) but NOT Japanese characters
    let w1252_loss = FileEncoding::Windows1252.find_unrepresentable_chars("café €\n日本語", 2);
    assert_eq!(w1252_loss.count, 3);
    assert_eq!(w1252_loss.samples.len(), 2);
    assert_eq!(w1252_loss.samples[0].ch, '日');
    assert_eq!(w1252_loss.samples[0].line, 2);
    assert_eq!(w1252_loss.samples[0].col, 1);
    assert_eq!(w1252_loss.samples[1].ch, '本');
    assert_eq!(
        FileEncoding::Windows1252.replace_unrepresentable_with_qmark("café €\n日本語"),
        "café €\n???"
    );
    assert!(FileEncoding::Windows1252
        .find_unrepresentable_chars("café €\n???", 5)
        .is_lossless());

    // Shift_JIS supports 日本語 and €? Wait: check emoji 🧗 is unrepresentable in Shift_JIS
    let sjis_loss = FileEncoding::ShiftJis.find_unrepresentable_chars("日本語 🧗", 5);
    assert_eq!(sjis_loss.count, 1);
    assert_eq!(sjis_loss.samples[0].ch, '🧗');
    assert_eq!(
        FileEncoding::ShiftJis.replace_unrepresentable_with_qmark("日本語 🧗"),
        "日本語 ?"
    );

    // TextBuffer::save rejects lossy save with InvalidData and leaves disk untouched
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("latin1.txt");
    fs::write(&p, "café €").unwrap();
    let mut buf = TextBuffer::from_file(BufferId(44), &p).unwrap();
    buf.convert_encoding(FileEncoding::Iso8859_1);
    let mut carets = CaretSet::single(0);
    let err = buf
        .save(TrimWhitespaceMode::None, false, &mut carets)
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        fs::read(&p).unwrap(),
        "café €".as_bytes(),
        "failed lossy save must leave original file on disk intact"
    );
    assert!(buf.is_dirty());
}

#[test]
fn large_file_chunk_boundary_encoding_bom_crlf_and_late_binary_detection() {
    let tmp = tempfile::tempdir().unwrap();
    let chunk = 256 * 1024;

    // 1. Multi-byte UTF-8 + CRLF split directly across 256 KiB read chunk boundary
    let utf8_path = tmp.path().join("chunk_utf8_crlf.txt");
    let mut utf8_bytes = Vec::with_capacity(chunk * 2 + 64);
    utf8_bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]); // UTF-8 BOM
    while utf8_bytes.len() < chunk - 1 {
        utf8_bytes.push(b'a');
    }
    // 4-byte emoji "🦀" spans bytes [chunk-1 .. chunk+3]
    utf8_bytes.extend_from_slice("🦀".as_bytes());
    while utf8_bytes.len() < chunk * 2 - 1 {
        utf8_bytes.push(b'b');
    }
    // CRLF split right across second 256 KiB boundary
    utf8_bytes.extend_from_slice(b"\r\nTAIL_LINE\r\n");
    fs::write(&utf8_path, &utf8_bytes).unwrap();

    let buf = TextBuffer::from_file(BufferId(700), &utf8_path).unwrap();
    assert!(!buf.is_binary);
    assert_eq!(buf.encoding, FileEncoding::Utf8Bom);
    assert_eq!(buf.line_ending, LineEnding::CrLf);
    let txt = buf.text();
    assert!(txt.contains("🦀"));
    assert!(txt.ends_with("\nTAIL_LINE\n"));
    assert!(!txt.contains('\r'));

    // 2. NUL byte within initial 8 KiB probe of a >= 2 MiB file triggers binary detection cleanly
    let bin_path = tmp.path().join("large_binary.bin");
    let mut bin_bytes = vec![b'x'; 2 * 1024 * 1024 + 64];
    bin_bytes[4096] = 0x00;
    fs::write(&bin_path, &bin_bytes).unwrap();
    let bin_buf = TextBuffer::from_file(BufferId(701), &bin_path).unwrap();
    assert!(bin_buf.is_binary);
    assert!(!bin_buf.is_large_file);
    assert!(bin_buf.read_only);
    assert!(bin_buf.disk_len >= LARGE_FILE_THRESHOLD_BYTES);
    assert!(bin_buf.text().contains("read-only binary preview"));

    // 3. Windows-1252 fallback across > 256 KiB chunks with 0x80 euro sign past boundary
    let win_path = tmp.path().join("chunk_win1252.txt");
    let mut win_bytes = vec![b'w'; chunk + 10];
    win_bytes.push(0x80);
    win_bytes.extend_from_slice(b" end\n");
    fs::write(&win_path, &win_bytes).unwrap();
    let win_buf = TextBuffer::from_file(BufferId(702), &win_path).unwrap();
    assert_eq!(win_buf.encoding, FileEncoding::Windows1252);
    assert!(win_buf.text().contains("€ end"));
}

#[test]
fn normalize_to_lf_borrows_when_no_cr_and_normalizes_mixed_eols() {
    let lf_only = "alpha\nbeta\ngamma";
    assert!(matches!(normalize_to_lf(lf_only), Cow::Borrowed(s) if s == lf_only));
    let mixed = "a\r\nb\rc\nd\r\n";
    assert_eq!(normalize_to_lf(mixed).as_ref(), "a\nb\nc\nd\n");
}

#[test]
fn hash128_is_chunk_invariant_distinguishes_trailing_nul_and_avalanches() {
    use super::super::streaming::Hash128;

    let hash_slice = |data: &[u8]| -> u128 {
        let mut h = Hash128::new();
        h.update(data);
        h.finish()
    };

    // 1. Streaming chunk boundaries must produce identical 128-bit hashes
    let payload: Vec<u8> = (0..137u8).collect();
    let whole = hash_slice(&payload);
    for chunk_sz in [1usize, 3, 7, 8, 13, 64] {
        let mut h = Hash128::new();
        for chunk in payload.chunks(chunk_sz) {
            h.update(chunk);
        }
        assert_eq!(h.finish(), whole, "chunk size {chunk_sz} diverged");
    }

    // 2. Trailing NUL padding must not collide
    assert_ne!(hash_slice(b"abc"), hash_slice(b"abc\0"));
    assert_ne!(hash_slice(b""), hash_slice(b"\0"));

    // 3. Single-bit flip in input avalanches across both 64-bit lanes
    let base = vec![0x42u8; 64];
    let h_base = hash_slice(&base);
    let base_hi = (h_base >> 64) as u64;
    let base_lo = h_base as u64;

    for byte_idx in [0usize, 7, 31, 63] {
        let mut flipped = base.clone();
        flipped[byte_idx] ^= 0x01;
        let h_flip = hash_slice(&flipped);
        let hi_diff = ((h_flip >> 64) as u64 ^ base_hi).count_ones();
        let lo_diff = (h_flip as u64 ^ base_lo).count_ones();
        assert!(
            hi_diff >= 12 && lo_diff >= 12,
            "weak avalanche at byte {byte_idx}: hi_diff={hi_diff}, lo_diff={lo_diff}"
        );
    }
}
