use super::*;

#[test]
fn token_kind_predicates_and_rgb_across_all_themes() {
    let all_tokens = [
        TokenKind::Normal,
        TokenKind::Keyword,
        TokenKind::ControlKeyword,
        TokenKind::Type,
        TokenKind::Class,
        TokenKind::FunctionDecl,
        TokenKind::FunctionCall,
        TokenKind::Method,
        TokenKind::Macro,
        TokenKind::Annotation,
        TokenKind::Field,
        TokenKind::Constant,
        TokenKind::Parameter,
        TokenKind::Variable,
        TokenKind::String,
        TokenKind::StringEscape,
        TokenKind::Number,
        TokenKind::Boolean,
        TokenKind::Operator,
        TokenKind::Punctuation,
        TokenKind::Tag,
        TokenKind::Attribute,
        TokenKind::Comment,
        TokenKind::DocComment,
        TokenKind::Heading,
        TokenKind::JsonKey,
        TokenKind::Error,
        TokenKind::CsvCol0,
        TokenKind::CsvCol1,
        TokenKind::CsvCol2,
        TokenKind::CsvCol3,
        TokenKind::CsvCol4,
        TokenKind::CsvCol5,
        TokenKind::LogWarn,
        TokenKind::LogInfo,
    ];
    let themes = [
        ThemeKind::GraphiteSlate,
        ThemeKind::BasaltMonolith,
        ThemeKind::LimestoneLight,
        ThemeKind::HighContrast,
    ];

    for tok in all_tokens {
        assert_eq!(
            tok.is_comment(),
            matches!(tok, TokenKind::Comment | TokenKind::DocComment)
        );
        assert_eq!(
            tok.is_string(),
            matches!(tok, TokenKind::String | TokenKind::StringEscape)
        );
        for theme in themes {
            let rgb = tok.rgb(theme);
            // Ensure every token returns a valid RGB triple
            assert_eq!(rgb.len(), 3);
        }
    }
}

#[test]
fn syntax_snapshot_token_at() {
    let mut snap = SyntaxSnapshot::empty(LanguageId::Rust, 1, 2);
    Arc::make_mut(&mut snap.lines[0]).push(HighlightSpan {
        start_col: 4,
        end_col: 10,
        kind: TokenKind::Keyword,
    });

    assert_eq!(snap.token_at(0, 4), TokenKind::Keyword);
    assert_eq!(snap.token_at(0, 10), TokenKind::Normal);
    assert_eq!(snap.token_at(99, 0), TokenKind::Normal);
    assert_eq!(size_of::<AstRange>(), 8);

    // Multi-span binary search edge cases
    Arc::make_mut(&mut snap.lines[1]).push(HighlightSpan {
        start_col: 0,
        end_col: 3,
        kind: TokenKind::Type,
    });
    Arc::make_mut(&mut snap.lines[1]).push(HighlightSpan {
        start_col: 5,
        end_col: 8,
        kind: TokenKind::Number,
    });
    Arc::make_mut(&mut snap.lines[1]).push(HighlightSpan {
        start_col: 8,
        end_col: 12,
        kind: TokenKind::String,
    });
    assert_eq!(snap.token_at(1, 0), TokenKind::Type);
    assert_eq!(snap.token_at(1, 2), TokenKind::Type);
    assert_eq!(snap.token_at(1, 3), TokenKind::Normal);
    assert_eq!(snap.token_at(1, 4), TokenKind::Normal);
    assert_eq!(snap.token_at(1, 5), TokenKind::Number);
    assert_eq!(snap.token_at(1, 8), TokenKind::String);
    assert_eq!(snap.token_at(1, 11), TokenKind::String);
    assert_eq!(snap.token_at(1, 12), TokenKind::Normal);
}

#[test]
fn extract_region_folds_all_syntaxes_and_mixed_case() {
    let src = "\
#region Outer
// Region Helpers
let a = 1;
// endregion
<!-- region Setup -->
<div/>
<!-- endregion -->
# region
x = 1
# endregion
#endregion
";
    let mut folds = Vec::new();
    extract_region_folds(src, &mut folds);
    assert_eq!(folds.len(), 4);
    assert_eq!(folds[0].placeholder, "Helpers");
    assert_eq!((folds[0].start_line, folds[0].end_line), (1, 3));
    assert_eq!(folds[1].placeholder, "Setup");
    assert_eq!((folds[1].start_line, folds[1].end_line), (4, 6));
    assert_eq!(folds[2].placeholder, "region...");
    assert_eq!((folds[2].start_line, folds[2].end_line), (7, 9));
    assert_eq!(folds[3].placeholder, "Outer");
    assert_eq!((folds[3].start_line, folds[3].end_line), (0, 10));
}

#[test]
fn region_folds_require_word_boundary_and_handle_crlf() {
    let false_positives = "\
// regional config
let x = 1;
// endregional
#region_internal
let y = 2;
#endregion_internal
";
    let mut folds = Vec::new();
    extract_region_folds(false_positives, &mut folds);
    assert!(
        folds.is_empty(),
        "expected no folds for non-boundary words, got {folds:?}"
    );

    let crlf = "// region Win\r\nlet a = 1;\r\n// endregion\r\n";
    let mut crlf_folds = Vec::new();
    extract_region_folds(crlf, &mut crlf_folds);
    assert_eq!(crlf_folds.len(), 1);
    assert_eq!(crlf_folds[0].placeholder, "Win");
    assert_eq!((crlf_folds[0].start_line, crlf_folds[0].end_line), (0, 2));

    let rope = crag_core::ropey::Rope::from_str(crlf);
    let mut rope_folds = Vec::new();
    extract_region_folds_from_rope(&rope, &mut rope_folds);
    assert_eq!(rope_folds, crlf_folds);
}
