use super::*;

#[test]
fn glob_patterns_star_doublestar_braces_brackets_and_slash_anchor() {
    // Unanchored patterns match at root and nested paths
    assert!(section_matches("*", "main.rs"));
    assert!(section_matches("*", "src/main.rs"));
    assert!(section_matches("*.{rs,toml}", "Cargo.toml"));
    assert!(section_matches("*.{rs,toml}", "src/lib.rs"));
    assert!(!section_matches("*.{rs,toml}", "src/lib.py"));

    // Character class [abc] and negated [!abc]
    assert!(section_matches("file[1-3].txt", "file2.txt"));
    assert!(section_matches("file[1-3].txt", "dir/file3.txt"));
    assert!(!section_matches("file[1-3].txt", "file9.txt"));
    assert!(section_matches("file[!0-9].txt", "filea.txt"));
    assert!(!section_matches("file[!0-9].txt", "file5.txt"));

    // Anchored pattern with `/` must NOT let `*` cross directory separators
    assert!(section_matches("lib/*.js", "lib/app.js"));
    assert!(section_matches("/lib/*.js", "lib/app.js"));
    assert!(!section_matches("lib/*.js", "lib/sub/app.js"));
    assert!(!section_matches("lib/*.js", "other/lib/app.js"));

    // `**` crosses directory separators
    assert!(section_matches("lib/**/*.js", "lib/app.js"));
    assert!(section_matches("lib/**/*.js", "lib/sub/deep/app.js"));

    // Invalid glob pattern returns false gracefully without panicking
    assert!(!section_matches("[unclosed", "a.txt"));
}

#[test]
fn all_properties_parsed_clamped_and_unset() {
    let mut props = EditorConfigProps::default();
    assert_eq!(props.indent_style(), None);

    let cfg = r#"
# comment line
; semicolon comment
[*.rs]
indent_style = tab
tab_width = 8
indent_size = tab
end_of_line = crlf
charset = utf-8-bom
trim_trailing_whitespace = true
insert_final_newline = false
unknown_key = foo
"#;
    assert!(apply_editorconfig_text(cfg, "src/main.rs", &mut props));
    assert_eq!(props.indent_style(), Some(IndentStyle::Tabs(8)));
    assert_eq!(props.indent_size, Some(8));
    assert_eq!(props.tab_width, Some(8));
    assert_eq!(props.end_of_line, Some(LineEnding::CrLf));
    assert_eq!(props.charset, Some(FileEncoding::Utf8Bom));
    assert_eq!(props.trim_trailing_whitespace, Some(true));
    assert_eq!(props.insert_final_newline, Some(false));

    // Clamping & alternate enum values
    let cfg2 = r#"
[*.rs]
indent_style = space
indent_size = 99
tab_width = 0
end_of_line = cr
charset = utf-16le
trim_trailing_whitespace = false
insert_final_newline = true
"#;
    assert!(apply_editorconfig_text(cfg2, "src/main.rs", &mut props));
    assert_eq!(props.indent_size, Some(16));
    assert_eq!(props.tab_width, Some(1));
    assert_eq!(props.indent_style(), Some(IndentStyle::Spaces(16)));
    assert_eq!(props.end_of_line, Some(LineEnding::Cr));
    assert_eq!(props.charset, Some(FileEncoding::Utf16Le));
    assert_eq!(props.trim_trailing_whitespace, Some(false));
    assert_eq!(props.insert_final_newline, Some(true));

    // UTF-16BE and latin1 charsets + invalid values ignored
    let cfg3 = "[*.rs]\ncharset = utf-16be\nend_of_line = bogus\nindent_style = bogus\ntrim_trailing_whitespace = maybe\ninsert_final_newline = maybe\n";
    assert!(apply_editorconfig_text(cfg3, "main.rs", &mut props));
    assert_eq!(props.charset, Some(FileEncoding::Utf16Be));
    assert_eq!(props.end_of_line, Some(LineEnding::Cr));

    let cfg4 = "[*.rs]\ncharset = latin1\n";
    assert!(apply_editorconfig_text(cfg4, "main.rs", &mut props));
    assert_eq!(props.charset, Some(FileEncoding::Iso8859_1));

    let cfg5 = "[*.rs]\ncharset = utf-8\ncharset = invalid\n";
    assert!(apply_editorconfig_text(cfg5, "main.rs", &mut props));
    assert_eq!(props.charset, Some(FileEncoding::Utf8));

    // Unset clears inherited properties
    let unset_cfg = r#"
[*.rs]
indent_style = unset
indent_size = unset
tab_width = unset
end_of_line = unset
charset = unset
trim_trailing_whitespace = unset
insert_final_newline = unset
"#;
    assert!(apply_editorconfig_text(unset_cfg, "main.rs", &mut props));
    assert_eq!(props, EditorConfigProps::default());
    assert_eq!(props.indent_style(), None);

    // indent_size alone implies Spaces(n)
    props.indent_size = Some(2);
    assert_eq!(props.indent_style(), Some(IndentStyle::Spaces(2)));
}

#[test]
fn root_true_stops_parent_traversal_and_handles_utf8_bom() {
    let tmp = tempfile::tempdir().unwrap();
    let outer = tmp.path();
    let inner = outer.join("proj");
    let sub = inner.join("src");
    fs::create_dir_all(&sub).unwrap();

    // Outer .editorconfig sets tab indentation & crlf
    fs::write(
        outer.join(".editorconfig"),
        "root = true\n[*]\nindent_style = tab\nend_of_line = crlf\n",
    )
    .unwrap();

    // Inner .editorconfig has UTF-8 BOM and root = true -> must stop before outer!
    fs::write(
        inner.join(".editorconfig"),
        "\u{FEFF}# header comment\nroot = true\n[*.rs]\nindent_size = 3\n",
    )
    .unwrap();

    let rs = sub.join("lib.rs");
    fs::write(&rs, "fn x() {}\n").unwrap();

    let props = EditorConfigProps::resolve_for_file(&rs).unwrap();
    assert_eq!(props.indent_style(), Some(IndentStyle::Spaces(3)));
    // end_of_line from outer must NOT leak past inner root = true
    assert_eq!(props.end_of_line, None);

    // Non-matching file returns None when no section matches
    let md = sub.join("README.md");
    fs::write(&md, "# hi\n").unwrap();
    assert_eq!(EditorConfigProps::resolve_for_file(&md), None);
}

#[test]
fn child_overrides_parent_without_root_and_no_config_returns_none() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().join("p");
    let child = parent.join("c");
    fs::create_dir_all(&child).unwrap();

    // Path with no parent hits empty config_files early return
    assert_eq!(EditorConfigProps::resolve_for_file(Path::new("")), None);

    // Isolate with root = true at tmp root with no matching section for .xyz
    fs::write(
        tmp.path().join(".editorconfig"),
        "root = true\n[*.only]\nindent_size = 2\n",
    )
    .unwrap();
    let orphan = tmp.path().join("orphan.xyz");
    assert_eq!(EditorConfigProps::resolve_for_file(&orphan), None);

    // Parent sets utf-8 + lf + 4 spaces; child (without root=true) overrides indent_size = 2
    fs::write(
        parent.join(".editorconfig"),
        "root = true\n[*]\nindent_style = space\nindent_size = 4\nend_of_line = lf\n",
    )
    .unwrap();
    fs::write(
        child.join(".editorconfig"),
        "; child overrides\n[*.ts]\nindent_size = 2\n",
    )
    .unwrap();

    let ts = child.join("app.ts");
    let props = EditorConfigProps::resolve_for_file(&ts).unwrap();
    assert_eq!(props.indent_style(), Some(IndentStyle::Spaces(2)));
    assert_eq!(props.end_of_line, Some(LineEnding::Lf));
    assert!(!is_root_editorconfig("[*]\nroot = true\n"));
    assert!(is_root_editorconfig(
        "\u{FEFF}; c\n# c2\n\nROOT = TRUE\n[*]"
    ));
}

#[test]
fn indent_size_tab_declared_before_tab_width_resolves_correctly() {
    let mut props = EditorConfigProps::default();
    let cfg = r#"
[*.go]
indent_style = space
indent_size = tab
tab_width = 2
"#;
    assert!(apply_editorconfig_text(cfg, "main.go", &mut props));
    assert_eq!(props.tab_width, Some(2));
    assert_eq!(props.indent_size, Some(2));
    assert_eq!(props.indent_style(), Some(IndentStyle::Spaces(2)));

    let mut props2 = EditorConfigProps::default();
    let cfg2 = r#"
[*.py]
indent_size = tab
tab_width = 6
"#;
    assert!(apply_editorconfig_text(cfg2, "app.py", &mut props2));
    assert_eq!(props2.indent_style(), Some(IndentStyle::Spaces(6)));
}
