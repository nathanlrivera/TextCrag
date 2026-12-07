use super::*;

#[test]
fn tab_stops_and_cjk_emoji_display_widths() {
    assert_eq!(tab_advance(0, 4), 4);
    assert_eq!(tab_advance(1, 4), 3);
    assert_eq!(tab_advance(3, 4), 1);
    assert_eq!(tab_advance(4, 4), 4);
    assert_eq!(tab_advance(5, 4), 3);
    assert_eq!(tab_advance(0, 0), 1);

    assert_eq!(char_display_width('a'), 1);
    assert_eq!(char_display_width('\u{0301}'), 0);
    assert_eq!(char_display_width('日'), 2);
    assert_eq!(char_display_width('本'), 2);
    assert_eq!(char_display_width('語'), 2);
    assert_eq!(char_display_width('🚀'), 2);

    // Grapheme clusters: combining accent = 1, ZWJ family = 2, VS16 heart = 2, tab = stop advance
    assert_eq!(grapheme_display_width("e\u{0301}", 0, 4), 1);
    assert_eq!(
        grapheme_display_width("👨\u{200D}👩\u{200D}👧\u{200D}👦", 0, 4),
        2
    );
    assert_eq!(grapheme_display_width("❤\u{FE0F}", 0, 4), 2);
    assert_eq!(grapheme_display_width("\t", 2, 4), 2);
}

#[test]
fn char_and_visual_column_roundtrips_tabs_cjk_and_emoji() {
    // Tabbed line: "\tab" -> '\t' at vcol 0..4, 'a' at 4..5, 'b' at 5..6
    let tabbed = "\tab";
    assert_eq!(char_col_to_visual_col(tabbed, 0, 4), 0);
    assert_eq!(char_col_to_visual_col(tabbed, 1, 4), 4);
    assert_eq!(char_col_to_visual_col(tabbed, 2, 4), 5);
    assert_eq!(char_col_to_visual_col(tabbed, 3, 4), 6);
    assert_eq!(visual_line_width(tabbed, 4), 6);

    // Click inside first half of tab (vcol 1) -> char 0; second half (vcol 2..3) -> char 1
    assert_eq!(visual_col_to_char_col(tabbed, 0, 4), 0);
    assert_eq!(visual_col_to_char_col(tabbed, 1, 4), 0);
    assert_eq!(visual_col_to_char_col(tabbed, 2, 4), 1);
    assert_eq!(visual_col_to_char_col(tabbed, 4, 4), 1);
    assert_eq!(visual_col_to_char_col(tabbed, 5, 4), 2);
    assert_eq!(visual_col_to_char_col(tabbed, 20, 4), 3);

    // Mixed ASCII + CJK + combining accent + emoji
    let mixed = "a日e\u{0301}🚀z";
    // chars: 'a'(0), '日'(1), 'e'(2), '\u{0301}'(3), '🚀'(4), 'z'(5)
    // vcols: 'a'[0..1], '日'[1..3], 'é'[3..4], '🚀'[4..6], 'z'[6..7]
    assert_eq!(char_col_to_visual_col(mixed, 0, 4), 0);
    assert_eq!(char_col_to_visual_col(mixed, 1, 4), 1);
    assert_eq!(char_col_to_visual_col(mixed, 2, 4), 3);
    assert_eq!(char_col_to_visual_col(mixed, 4, 4), 4);
    assert_eq!(char_col_to_visual_col(mixed, 5, 4), 6);
    assert_eq!(char_col_to_visual_col(mixed, 6, 4), 7);
    assert_eq!(visual_col_to_char_col(mixed, 1, 4), 1); // left half of '日'
    assert_eq!(visual_col_to_char_col(mixed, 2, 4), 2); // right half of '日'
    assert_eq!(visual_col_to_char_col(mixed, 3, 4), 2); // 'é'
    assert_eq!(visual_col_to_char_col(mixed, 4, 4), 4); // left half of '🚀'
    assert_eq!(visual_col_to_char_col(mixed, 5, 4), 5); // right half of '🚀'
    assert_eq!(
        byte_offset_to_visual_col(mixed, mixed.find('z').unwrap(), 4),
        6
    );
}

#[test]
fn grapheme_stepping_on_rope_respects_zwj_combining_and_newlines() {
    let text = "a👨\u{200D}👩\u{200D}👧\u{200D}👦e\u{0301}\nb";
    let rope = Rope::from_str(text);
    // 'a'(0), family(1..8 -> 7 scalars), 'é'(8..10 -> 2 scalars), '\n'(10), 'b'(11)
    assert_eq!(next_grapheme_char_idx(&rope, 0), 1);
    assert_eq!(next_grapheme_char_idx(&rope, 1), 8);
    assert_eq!(next_grapheme_char_idx(&rope, 8), 10);
    assert_eq!(next_grapheme_char_idx(&rope, 10), 11);
    assert_eq!(next_grapheme_char_idx(&rope, 11), 12);
    assert_eq!(next_grapheme_char_idx(&rope, 12), 12);

    assert_eq!(prev_grapheme_char_idx(&rope, 12), 11);
    assert_eq!(prev_grapheme_char_idx(&rope, 11), 10);
    assert_eq!(prev_grapheme_char_idx(&rope, 10), 8);
    assert_eq!(prev_grapheme_char_idx(&rope, 8), 1);
    assert_eq!(prev_grapheme_char_idx(&rope, 1), 0);
    assert_eq!(prev_grapheme_char_idx(&rope, 0), 0);
}

#[test]
fn wrap_line_segments_handles_words_forced_breaks_tabs_and_cjk() {
    // Empty & short ASCII fast paths
    let empty = wrap_line_segments("", 20, 4);
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0].visual_width, 0);

    let short = wrap_line_segments("hello world", 20, 4);
    assert_eq!(short.len(), 1);
    assert_eq!(
        &"hello world"[short[0].start_byte..short[0].end_byte],
        "hello world"
    );

    // Word-boundary wrap
    let prose = "alpha beta gamma delta";
    let segs = wrap_line_segments(prose, 12, 4);
    assert_eq!(segs.len(), 2);
    assert_eq!(&prose[segs[0].start_byte..segs[0].end_byte], "alpha beta ");
    assert_eq!(&prose[segs[1].start_byte..segs[1].end_byte], "gamma delta");
    assert!(segs.iter().all(|s| s.visual_width <= 12));

    // Forced mid-token wrap for unbroken string
    let long_tok = "abcdefghijklmnop";
    let fsegs = wrap_line_segments(long_tok, 8, 4);
    assert_eq!(fsegs.len(), 2);
    assert_eq!(
        &long_tok[fsegs[0].start_byte..fsegs[0].end_byte],
        "abcdefgh"
    );
    assert_eq!(
        &long_tok[fsegs[1].start_byte..fsegs[1].end_byte],
        "ijklmnop"
    );

    // CJK wide chars (2 cells each -> max 4 CJK chars per 8-cell row)
    let cjk = "日本語テスト";
    let csegs = wrap_line_segments(cjk, 8, 4);
    assert_eq!(csegs.len(), 2);
    assert_eq!(&cjk[csegs[0].start_byte..csegs[0].end_byte], "日本語テ");
    assert_eq!(&cjk[csegs[1].start_byte..csegs[1].end_byte], "スト");

    // Tabbed line wrap
    let tabbed = "\t\tabcdefgh";
    let tsegs = wrap_line_segments(tabbed, 10, 4);
    assert_eq!(tsegs.len(), 2);
    assert!(tsegs.iter().all(|s| s.visual_width <= 10));
}

#[test]
fn ascii_control_chars_do_not_desync_width_columns_or_wrapping() {
    let ansi = "\x1B[31mhi\x1B[0m";
    // 11 bytes total, 2 ESC (0x1B) control characters of width 0 -> visual width 9
    assert_eq!(visual_line_width(ansi, 4), 9);
    assert_eq!(char_col_to_visual_col(ansi, 5, 4), 4);
    assert_eq!(byte_offset_to_visual_col(ansi, 5, 4), 4);
    assert_eq!(visual_col_to_char_col(ansi, 4, 4), 5);

    let segs = wrap_line_segments(ansi, 80, 4);
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].visual_width, 9);
    assert_eq!(segs[0].end_char, 11);

    // ASCII fast path in prev/next grapheme stepping preserves combining marks and ASCII boundaries
    let rope = Rope::from_str("ab\ncd\u{0301}ef");
    assert_eq!(next_grapheme_char_idx(&rope, 0), 1);
    assert_eq!(prev_grapheme_char_idx(&rope, 2), 1);
    // 'd' followed by combining acute accent U+0301 must step as a single 2-char grapheme
    assert_eq!(next_grapheme_char_idx(&rope, 4), 6);
    assert_eq!(prev_grapheme_char_idx(&rope, 6), 4);
}
