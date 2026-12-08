use super::*;
use crate::tests::mock_analyze_document;
use crag_core::LineEnding;
use std::collections::HashSet;

fn run_search(
    scope: &SearchScope,
    project_root: Option<&Path>,
    file_mask: &str,
    opts: &SearchOptions,
    open_buffers: &HashMap<PathBuf, String>,
    max_matches: usize,
) -> Result<Vec<FileSearchMatch>, SearchInFilesError> {
    search_in_files(
        scope,
        project_root,
        file_mask,
        opts,
        open_buffers,
        max_matches,
        Some(mock_analyze_document),
    )
}

#[test]
fn file_mask_filter_positive_negative_and_empty() {
    let empty = FileMaskFilter::parse("  , ; ").unwrap();
    assert!(empty.matches(Path::new("anything.rs")));

    let mask = FileMaskFilter::parse("*.rs; *.toml, !*test*, !*.min.js").unwrap();
    assert!(mask.matches(Path::new("src/main.rs")));
    assert!(mask.matches(Path::new("Cargo.toml")));
    assert!(!mask.matches(Path::new("src/my_test.rs")));
    assert!(!mask.matches(Path::new("dist/app.min.js")));
    assert!(!mask.matches(Path::new("README.md")));

    // Negative-only mask allows everything else
    let neg_only = FileMaskFilter::parse("!*.log").unwrap();
    assert!(neg_only.matches(Path::new("src/lib.rs")));
    assert!(!neg_only.matches(Path::new("app.log")));
}

#[test]
fn search_in_files_empty_query_and_invalid_regex() {
    let tmp = tempfile::tempdir().unwrap();
    let open = HashMap::new();
    let res = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &SearchOptions::default(),
        &open,
        100,
    )
    .unwrap();
    assert!(res.is_empty());

    let bad = SearchOptions {
        query: "(".into(),
        use_regex: true,
        ..Default::default()
    };
    assert!(run_search(&SearchScope::OpenFiles, None, "", &bad, &open, 100).is_err());
}

#[test]
fn search_in_files_directory_recursive_vs_non_recursive_and_skipped_files() {
    let tmp = tempfile::tempdir().unwrap();
    let sub = tmp.path().join("sub");
    let target_dir = tmp.path().join("target");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&target_dir).unwrap();

    let top_file = tmp.path().join("top.rs");
    let nested_file = sub.join("nested.rs");
    let bin_file = tmp.path().join("bin.rs");
    let invalid_utf8 = tmp.path().join("bad.rs");
    let ignored_target = target_dir.join("gen.rs");
    let no_match_file = tmp.path().join("other.rs");
    let oversized_file = tmp.path().join("huge.rs");

    fs::write(&top_file, "fn needle() {}\r\n").unwrap();
    fs::write(&nested_file, "fn needle() {}\n").unwrap();
    fs::write(&bin_file, b"\x00\x01needle\x02").unwrap();
    fs::write(
        &invalid_utf8,
        [0xFF, 0xFE, b'n', b'e', b'e', b'd', b'l', b'e'],
    )
    .unwrap();
    fs::write(&ignored_target, "fn needle() {}\n").unwrap();
    fs::write(&no_match_file, "fn haystack() {}\n").unwrap();
    let mut huge = vec![b'a'; 4 * 1024 * 1024 + 16];
    huge[0..6].copy_from_slice(b"needle");
    fs::write(&oversized_file, &huge).unwrap();

    let opts = SearchOptions {
        query: "needle".into(),
        ..Default::default()
    };
    let open = HashMap::new();

    // Non-recursive directory scope only hits top.rs (skips sub, binary, non-utf8, target)
    let non_rec = run_search(
        &SearchScope::Directory {
            path: tmp.path().to_path_buf(),
            recursive: false,
        },
        Some(tmp.path()),
        "*.rs",
        &opts,
        &open,
        100,
    )
    .unwrap();
    assert_eq!(non_rec.len(), 1);
    assert_eq!(non_rec[0].rel_path, "top.rs");

    // Recursive directory scope hits both top.rs and sub/nested.rs
    let rec = run_search(
        &SearchScope::Directory {
            path: tmp.path().to_path_buf(),
            recursive: true,
        },
        Some(tmp.path()),
        "*.rs",
        &opts,
        &open,
        100,
    )
    .unwrap();
    assert_eq!(rec.len(), 2);
    assert_eq!(rec[0].rel_path, "sub/nested.rs");
    assert_eq!(rec[1].rel_path, "top.rs");
}

#[test]
fn search_in_files_open_files_vcs_scope_overlay_and_context_filters() {
    let tmp = tempfile::tempdir().unwrap();
    let disk_file = tmp.path().join("a.rs");
    let vcs_file = tmp.path().join("b.rs");
    let missing_file = tmp.path().join("missing.rs");
    fs::write(&disk_file, "let x = 1; // disk_only\n").unwrap();
    fs::write(&vcs_file, "let tok = \"tok\"; // tok\n").unwrap();

    // Open-buffer overlay replaces disk text for a.rs
    let mut open = HashMap::new();
    open.insert(disk_file.clone(), "let tok = 1;\n".to_string());

    let opts_any = SearchOptions {
        query: "tok".into(),
        ..Default::default()
    };
    let open_hits = run_search(
        &SearchScope::OpenFiles,
        Some(tmp.path()),
        "*.rs",
        &opts_any,
        &open,
        100,
    )
    .unwrap();
    assert_eq!(open_hits.len(), 1);
    assert_eq!(open_hits[0].path, canonicalize_loose(&disk_file));

    // VCS scope filters missing files and supports lexical context filters
    let mut vcs_set = HashSet::new();
    vcs_set.insert(vcs_file);
    vcs_set.insert(missing_file);

    for (filter, expected) in [
        (LexicalContextFilter::InComments, 1),
        (LexicalContextFilter::InStrings, 1),
        (LexicalContextFilter::ExceptComments, 2),
        (LexicalContextFilter::ExceptStrings, 2),
    ] {
        let opts = SearchOptions {
            query: "tok".into(),
            context_filter: filter,
            ..Default::default()
        };
        let hits = run_search(
            &SearchScope::VcsChangedFiles(vcs_set.clone()),
            Some(tmp.path()),
            "*.rs",
            &opts,
            &HashMap::new(),
            100,
        )
        .unwrap();
        assert_eq!(hits.len(), expected, "filter={filter:?}");
    }
}

#[test]
fn search_in_files_per_file_cap_and_zero_length_regex() {
    let tmp = tempfile::tempdir().unwrap();
    let big = tmp.path().join("many.txt");
    let content = "hit\n".repeat(600);
    fs::write(&big, &content).unwrap();

    let opts = SearchOptions {
        query: "hit".into(),
        ..Default::default()
    };
    let hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &HashMap::new(),
        10_000,
    )
    .unwrap();
    // Regression test: per-file search honors max_matches without silently capping at 500
    assert_eq!(hits.len(), 600);

    // Zero-length regex matches (`^`) are preserved (one per line, skipping trailing EOF after `\n`)
    let zero_opts = SearchOptions {
        query: "^".into(),
        use_regex: true,
        ..Default::default()
    };
    let zero_hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &zero_opts,
        &HashMap::new(),
        100,
    )
    .unwrap();
    assert_eq!(zero_hits.len(), 100);
    assert_eq!(zero_hits[0].line, 0);
    assert_eq!(zero_hits[0].col_start, 0);
    assert_eq!(zero_hits[0].col_end, 0);
    assert_eq!(zero_hits[1].line, 1);
}

#[test]
fn compute_replace_in_files_exclusions_open_buffers_and_context_regex() {
    let tmp = tempfile::tempdir().unwrap();
    let f1 = tmp.path().join("f1.txt");
    let f2 = tmp.path().join("f2.txt");
    fs::write(&f1, "foobar foobar\n").unwrap();
    fs::write(&f2, "disk text\n").unwrap();

    let mut open = HashMap::new();
    open.insert(f2.clone(), "foobar\n".to_string());

    let opts = SearchOptions {
        query: r"\B(oo)\B".into(),
        use_regex: true,
        ..Default::default()
    };
    let hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "*.txt",
        &opts,
        &open,
        100,
    )
    .unwrap();
    assert_eq!(hits.len(), 3);

    // Exclude index 0 (first match in f1.txt)
    let mut excluded = HashSet::new();
    excluded.insert(0);

    let outcomes = compute_replace_in_files(&hits, &excluded, &opts, "[$1]", &open).unwrap();
    assert_eq!(outcomes.len(), 2);
    assert_eq!(outcomes[0].path, canonicalize_loose(&f1));
    assert_eq!(outcomes[0].replacements, 1);
    assert_eq!(outcomes[0].after_text, "foobar f[oo]bar\n");
    assert_eq!(outcomes[1].path, canonicalize_loose(&f2));
    assert_eq!(outcomes[1].replacements, 1);
    assert_eq!(outcomes[1].after_text, "f[oo]bar\n");

    // Missing file in matches is skipped gracefully
    let missing = vec![FileSearchMatch {
        path: tmp.path().join("gone.txt"),
        rel_path: "gone.txt".into(),
        line: 0,
        end_line: 0,
        col_start: 0,
        col_end: 2,
        byte_start: 0,
        byte_end: 2,
        line_preview: String::new(),
        matched_text: "oo".into(),
        source_hash: None,
    }];
    let none =
        compute_replace_in_files(&missing, &HashSet::new(), &opts, "x", &HashMap::new()).unwrap();
    assert!(none.is_empty());
}

#[test]
fn multiline_regex_path_masks_cancellation_and_encoding_preserving_replace() {
    let tmp = tempfile::tempdir().unwrap();
    let src_dir = tmp.path().join("src");
    let tests_dir = tmp.path().join("tests");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&tests_dir).unwrap();

    // CRLF file in src/
    let crlf_file = src_dir.join("main.rs");
    fs::write(&crlf_file, "foo\r\nbar\r\nbaz\r\n").unwrap();

    // UTF-16LE + CRLF file in src/
    let utf16_file = src_dir.join("wide.rs");
    let wide_bytes = FileEncoding::Utf16Le.encode("foo\r\nbar\r\n");
    fs::write(&utf16_file, &wide_bytes).unwrap();

    // Excluded by path mask `src/*.rs`
    let test_file = tests_dir.join("main.rs");
    fs::write(&test_file, "foo\nbar\n").unwrap();

    let opts = SearchOptions {
        query: r"foo\nbar".into(),
        use_regex: true,
        ..Default::default()
    };
    let open = HashMap::new();

    // Workspace-relative path mask matches only src/*.rs (both CRLF UTF-8 and UTF-16LE!)
    let hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "src/*.rs",
        &opts,
        &open,
        100,
    )
    .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].rel_path, "src/main.rs");
    assert_eq!(hits[0].line, 0);
    assert_eq!(hits[0].matched_text, "foo\nbar");
    assert_eq!(hits[1].rel_path, "src/wide.rs");
    assert_eq!(hits[1].matched_text, "foo\nbar");

    // Pre-cancelled search returns empty immediately
    let cancelled = AtomicBool::new(true);
    let aborted = search_in_files_cancellable(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "src/*.rs",
        &opts,
        &open,
        &SearchRunControls {
            max_matches: 100,
            cancel: &cancelled,
            analyze_doc: Some(mock_analyze_document),
        },
    )
    .unwrap();
    assert!(aborted.is_empty());

    // Multi-file replace preserves CRLF and UTF-16LE when serialized
    let outcomes =
        compute_replace_in_files(&hits, &HashSet::new(), &opts, "REPLACED", &open).unwrap();
    assert_eq!(outcomes.len(), 2);
    let main_out = outcomes
        .iter()
        .find(|o| o.path == canonicalize_loose(&crlf_file))
        .unwrap();
    assert_eq!(main_out.line_ending, LineEnding::CrLf);
    assert_eq!(main_out.encoding, FileEncoding::Utf8);
    assert_eq!(main_out.serialize_after_bytes(), b"REPLACED\r\nbaz\r\n");

    let wide_out = outcomes
        .iter()
        .find(|o| o.path == canonicalize_loose(&utf16_file))
        .unwrap();
    assert_eq!(wide_out.line_ending, LineEnding::CrLf);
    assert_eq!(wide_out.encoding, FileEncoding::Utf16Le);
    let wide_serialized = wide_out.serialize_after_bytes();
    assert!(wide_serialized.starts_with(&[0xFF, 0xFE]));
    let (redecoded, reenc) = FileEncoding::decode_auto(&wide_serialized);
    assert_eq!(reenc, FileEncoding::Utf16Le);
    assert_eq!(redecoded, "REPLACED\r\n");
}

#[test]
fn project_search_stale_matches_lexical_filter_and_mixed_eol_regressions() {
    let tmp = tempfile::tempdir().unwrap();

    // Bug 01: Stale matches after an external edit are skipped instead of corrupting unrelated text
    let stale_f = tmp.path().join("stale.txt");
    fs::write(&stale_f, "alpha target\nfooter\n").unwrap();
    let opts = SearchOptions {
        query: "target".into(),
        ..Default::default()
    };
    let hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "stale.txt",
        &opts,
        &HashMap::new(),
        100,
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].source_hash.is_some());
    fs::write(&stale_f, "CHANGED_PREFIX alpha target\nfooter\n").unwrap();
    let outcomes =
        compute_replace_in_files(&hits, &HashSet::new(), &opts, "NEW", &HashMap::new()).unwrap();
    assert_eq!(outcomes.len(), 1);
    assert!(outcomes[0].stale_skipped);
    assert_eq!(outcomes[0].replacements, 0);

    // Bug 02: Comments-only project search rejects multiline regex crossing into executable code
    let code_f = tmp.path().join("sample.rs");
    fs::write(&code_f, "// comment\nlet secret = 1;\n").unwrap();
    let cmt_opts = SearchOptions {
        query: r"comment\nlet secret".into(),
        use_regex: true,
        context_filter: LexicalContextFilter::InComments,
        ..Default::default()
    };
    let cmt_hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "sample.rs",
        &cmt_opts,
        &HashMap::new(),
        100,
    )
    .unwrap();
    assert!(
        cmt_hits.is_empty(),
        "InComments must reject multiline match crossing into code"
    );

    // Bug 17: Replacing one word in a closed mixed-EOL file preserves unrelated line endings
    let mixed_f = tmp.path().join("mixed.txt");
    fs::write(&mixed_f, "one\r\ntwo old\r\nthree\nfour\n").unwrap();
    let word_opts = SearchOptions {
        query: "old".into(),
        ..Default::default()
    };
    let mixed_hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "mixed.txt",
        &word_opts,
        &HashMap::new(),
        100,
    )
    .unwrap();
    let mixed_out = compute_replace_in_files(
        &mixed_hits,
        &HashSet::new(),
        &word_opts,
        "new",
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(mixed_out.len(), 1);
    assert_eq!(
        mixed_out[0].serialize_after_bytes(),
        b"one\r\ntwo new\r\nthree\nfour\n"
    );

    // Bug 18 & Bug 20 & Bug 21: >500 uncapped matches, zero-width `^` replace, and multiline end_line
    let many_f = tmp.path().join("many650.txt");
    fs::write(&many_f, "tok\n".repeat(650)).unwrap();
    let many_opts = SearchOptions {
        query: "tok".into(),
        ..Default::default()
    };
    let many_hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "many650.txt",
        &many_opts,
        &HashMap::new(),
        usize::MAX,
    )
    .unwrap();
    assert_eq!(many_hits.len(), 650);

    let anchor_f = tmp.path().join("anchor.txt");
    fs::write(&anchor_f, "first\nsecond\n").unwrap();
    let anchor_opts = SearchOptions {
        query: "^".into(),
        use_regex: true,
        ..Default::default()
    };
    let anchor_hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "anchor.txt",
        &anchor_opts,
        &HashMap::new(),
        100,
    )
    .unwrap();
    assert_eq!(anchor_hits.len(), 2);
    let anchor_out = compute_replace_in_files(
        &anchor_hits,
        &HashSet::new(),
        &anchor_opts,
        "> ",
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(anchor_out[0].after_text, "> first\n> second\n");

    let ml_opts = SearchOptions {
        query: r"first\nsec".into(),
        use_regex: true,
        ..Default::default()
    };
    let ml_hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "anchor.txt",
        &ml_opts,
        &HashMap::new(),
        100,
    )
    .unwrap();
    assert_eq!(ml_hits.len(), 1);
    assert_eq!(ml_hits[0].line, 0);
    assert_eq!(ml_hits[0].end_line, 1);
    assert_eq!(ml_hits[0].col_end, 3);
}

#[test]
fn invalid_file_masks_and_directory_dot_with_case_alias_open_buffer_lookup() {
    for bad_mask in ["[", "![", "!", "*.rs, [", "*.rs, !["] {
        let err = FileMaskFilter::parse(bad_mask).unwrap_err();
        assert!(!err.to_string().is_empty());
        let search_err = run_search(
            &SearchScope::OpenFiles,
            None,
            bad_mask,
            &SearchOptions {
                query: String::new(),
                ..Default::default()
            },
            &HashMap::new(),
            100,
        )
        .unwrap_err();
        assert!(matches!(search_err, SearchInFilesError::InvalidMask(_)));
    }

    let tmp = tempfile::tempdir().unwrap();
    let sub = tmp.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    let file = tmp.path().join("target.rs");
    fs::write(&file, "let needle = 1;\n").unwrap();

    // Portable relative-segment alias (`sub/../target.rs` and `sub/..` project root)
    let rel_alias_file = sub.join("..").join("target.rs");
    let rel_alias_root = sub.join("..");
    let opts = SearchOptions {
        query: "needle".into(),
        ..Default::default()
    };
    let mut open_rel = HashMap::new();
    open_rel.insert(
        rel_alias_file,
        "let needle = 1;\n// PORTABLE_DRAFT\n".into(),
    );
    let hits_rel = run_search(
        &SearchScope::Directory {
            path: PathBuf::from("."),
            recursive: true,
        },
        Some(&rel_alias_root),
        "*.rs",
        &opts,
        &open_rel,
        100,
    )
    .unwrap();
    assert_eq!(hits_rel.len(), 1);
    let outcomes_rel =
        compute_replace_in_files(&hits_rel, &HashSet::new(), &opts, "replaced", &open_rel).unwrap();
    assert_eq!(outcomes_rel.len(), 1);
    assert_eq!(
        outcomes_rel[0].after_text,
        "let replaced = 1;\n// PORTABLE_DRAFT\n"
    );
    assert!(outcomes_rel[0].disk_snapshot.is_none());

    // Case-only alias when the fixture filesystem resolves both spellings to the same file
    let flip_case = |p: &Path| -> PathBuf {
        let flipped: String = p
            .to_string_lossy()
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() {
                    c.to_ascii_uppercase()
                } else if c.is_ascii_uppercase() {
                    c.to_ascii_lowercase()
                } else {
                    c
                }
            })
            .collect();
        PathBuf::from(flipped)
    };
    let aliased_file = flip_case(&file);
    let case_insensitive_fs = aliased_file != file
        && fs::canonicalize(&file).ok().is_some()
        && fs::canonicalize(&file).ok() == fs::canonicalize(&aliased_file).ok();
    if case_insensitive_fs {
        let mut open = HashMap::new();
        open.insert(aliased_file, "let needle = 1;\n// UNRELATED_DRAFT\n".into());
        let hits = run_search(
            &SearchScope::Directory {
                path: PathBuf::from("."),
                recursive: true,
            },
            Some(&flip_case(tmp.path())),
            "*.rs",
            &opts,
            &open,
            100,
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        let outcomes =
            compute_replace_in_files(&hits, &HashSet::new(), &opts, "replaced", &open).unwrap();
        assert_eq!(outcomes.len(), 1);
        assert_eq!(
            outcomes[0].after_text,
            "let replaced = 1;\n// UNRELATED_DRAFT\n"
        );
        assert!(outcomes[0].disk_snapshot.is_none());
    }
}

#[test]
fn walk_dir_filtered_allows_depth0_and_nested_target_while_skipping_root_target_and_vcs_dirs() {
    let tmp = tempfile::tempdir().unwrap();
    let root_target = tmp.path().join("target");
    let nested_target = tmp.path().join("src").join("target");
    let node_mods = tmp.path().join("node_modules");
    let nested_node_mods = tmp.path().join("web").join("node_modules");
    let git_dir = tmp.path().join(".git");
    fs::create_dir_all(&root_target).unwrap();
    fs::create_dir_all(&nested_target).unwrap();
    fs::create_dir_all(&node_mods).unwrap();
    fs::create_dir_all(&nested_node_mods).unwrap();
    fs::create_dir_all(&git_dir).unwrap();

    fs::write(root_target.join("build.rs"), "needle\n").unwrap();
    fs::write(nested_target.join("mod.rs"), "needle\n").unwrap();
    fs::write(node_mods.join("pkg.js"), "needle\n").unwrap();
    fs::write(nested_node_mods.join("dep.js"), "needle\n").unwrap();
    fs::write(git_dir.join("config"), "needle\n").unwrap();

    let opts = SearchOptions {
        query: "needle".into(),
        ..Default::default()
    };
    let open = HashMap::new();

    // Searching from project root skips depth-1 `target`, `.git`, and all `node_modules`,
    // while keeping `src/target/mod.rs` (depth 2).
    let project_hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &open,
        100,
    )
    .unwrap();
    assert_eq!(project_hits.len(), 1);
    assert_eq!(project_hits[0].rel_path, "src/target/mod.rs");

    // Searching a root directory literally named `target` succeeds (depth 0 allowed).
    let target_root_hits = run_search(
        &SearchScope::Directory {
            path: root_target.clone(),
            recursive: true,
        },
        Some(&root_target),
        "",
        &opts,
        &open,
        100,
    )
    .unwrap();
    assert_eq!(target_root_hits.len(), 1);
    assert_eq!(target_root_hits[0].rel_path, "build.rs");

    // Searching a root directory literally named `node_modules` also succeeds (depth 0 allowed).
    let nm_root_hits = run_search(
        &SearchScope::Directory {
            path: node_mods.clone(),
            recursive: true,
        },
        Some(&node_mods),
        "",
        &opts,
        &open,
        100,
    )
    .unwrap();
    assert_eq!(nm_root_hits.len(), 1);
    assert_eq!(nm_root_hits[0].rel_path, "pkg.js");
}

#[test]
fn file_mask_filter_case_sensitivity_matches_platform() {
    let pos = FileMaskFilter::parse("*.rs").unwrap();
    assert!(pos.matches(Path::new("main.rs")));
    assert_eq!(pos.matches(Path::new("MAIN.RS")), cfg!(windows));

    let neg = FileMaskFilter::parse("!*.min.js").unwrap();
    assert!(!neg.matches(Path::new("app.min.js")));
    assert_eq!(neg.matches(Path::new("APP.MIN.JS")), !cfg!(windows));
}

#[test]
fn search_and_replace_in_files_normalizes_crlf_open_buffers() {
    let tmp = tempfile::tempdir().unwrap();
    let crlf_path = tmp.path().join("open_crlf.rs");
    let cr_path = tmp.path().join("open_cr.rs");

    let mut open = HashMap::new();
    open.insert(crlf_path.clone(), "foo\r\nbar\r\nbaz\r\n".to_string());
    open.insert(cr_path.clone(), "foo\rbar\r".to_string());

    let opts = SearchOptions {
        query: r"foo\nbar".into(),
        use_regex: true,
        ..Default::default()
    };

    let hits = run_search(
        &SearchScope::OpenFiles,
        Some(tmp.path()),
        "*.rs",
        &opts,
        &open,
        100,
    )
    .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].rel_path, "open_cr.rs");
    assert_eq!(hits[0].matched_text, "foo\nbar");
    assert_eq!(hits[1].rel_path, "open_crlf.rs");
    assert_eq!(hits[1].matched_text, "foo\nbar");

    let outcomes =
        compute_replace_in_files(&hits, &HashSet::new(), &opts, "REPLACED", &open).unwrap();
    assert_eq!(outcomes.len(), 2);
    let crlf_out = outcomes
        .iter()
        .find(|o| o.path == canonicalize_loose(&crlf_path))
        .unwrap();
    assert!(!crlf_out.stale_skipped);
    assert_eq!(crlf_out.after_text, "REPLACED\nbaz\n");
    assert_eq!(crlf_out.serialize_after_bytes(), b"REPLACED\r\nbaz\r\n");
}

#[test]
fn search_in_files_deterministic_max_matches_across_batches() {
    let tmp = tempfile::tempdir().unwrap();
    for i in 0..80 {
        let p = tmp.path().join(format!("file_{i:02}.txt"));
        fs::write(&p, "hit one\nhit two\n").unwrap();
    }

    let opts = SearchOptions {
        query: "hit".into(),
        ..Default::default()
    };
    let hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "*.txt",
        &opts,
        &HashMap::new(),
        25,
    )
    .unwrap();
    assert_eq!(hits.len(), 25);
    assert_eq!(hits[0].rel_path, "file_00.txt");
    assert_eq!(hits[0].line, 0);
    assert_eq!(hits[1].rel_path, "file_00.txt");
    assert_eq!(hits[1].line, 1);
    assert_eq!(hits[24].rel_path, "file_12.txt");
    assert_eq!(hits[24].line, 0);
}

#[test]
fn compute_replace_in_files_skips_malformed_utf8_bom_and_utf16_files() {
    let tmp = tempfile::tempdir().unwrap();
    let utf8_bom_bad = tmp.path().join("bad_utf8_bom.txt");
    let utf16_le_odd = tmp.path().join("bad_utf16le_odd.txt");
    let utf16_le_surrogate = tmp.path().join("bad_utf16le_surr.txt");
    let utf16_be_surrogate = tmp.path().join("bad_utf16be_surr.txt");

    let utf8_bom_bytes = b"\xEF\xBB\xBFhello\n\xFF\n".to_vec();
    let mut utf16_le_odd_bytes = FileEncoding::Utf16Le.encode_with_bom("hello\n", true);
    utf16_le_odd_bytes.push(0x41);
    let mut utf16_le_surr_bytes = FileEncoding::Utf16Le.encode_with_bom("hello\n", true);
    utf16_le_surr_bytes.extend_from_slice(&[0x00, 0xD8]);
    let mut utf16_be_surr_bytes = FileEncoding::Utf16Be.encode_with_bom("hello\n", true);
    utf16_be_surr_bytes.extend_from_slice(&[0xD8, 0x00]);

    fs::write(&utf8_bom_bad, &utf8_bom_bytes).unwrap();
    fs::write(&utf16_le_odd, &utf16_le_odd_bytes).unwrap();
    fs::write(&utf16_le_surrogate, &utf16_le_surr_bytes).unwrap();
    fs::write(&utf16_be_surrogate, &utf16_be_surr_bytes).unwrap();

    let opts = SearchOptions {
        query: "hello".into(),
        ..Default::default()
    };
    let open = HashMap::new();
    let hits = run_search(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "*.txt",
        &opts,
        &open,
        100,
    )
    .unwrap();
    assert_eq!(hits.len(), 4);

    let outcomes = compute_replace_in_files(&hits, &HashSet::new(), &opts, "world", &open).unwrap();
    assert_eq!(outcomes.len(), 4);
    for out in &outcomes {
        assert!(
            out.decode_error_skipped,
            "expected decode_error_skipped for {}",
            out.path.display()
        );
        assert_eq!(out.replacements, 0);
        assert!(!out.stale_skipped);
    }

    let bom_out = outcomes
        .iter()
        .find(|o| o.path == canonicalize_loose(&utf8_bom_bad))
        .unwrap();
    assert_eq!(bom_out.encoding, FileEncoding::Utf8Bom);
}

#[test]
fn search_in_files_report_surfaces_oversized_closed_files_and_searches_when_open() {
    let tmp = tempfile::tempdir().unwrap();
    let oversized_path = tmp.path().join("huge.log");
    let mut big = vec![b'x'; MAX_SEARCHABLE_FILE_BYTES as usize + 64];
    big[0..6].copy_from_slice(b"needle");
    fs::write(&oversized_path, &big).unwrap();

    let opts = SearchOptions {
        query: "needle".into(),
        ..Default::default()
    };

    // Closed oversized file is skipped and surfaced in skipped_oversized_files.
    let closed_report = search_in_files_report(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &HashMap::new(),
        100,
        None,
    )
    .unwrap();
    assert!(closed_report.matches.is_empty());
    assert_eq!(
        closed_report.skipped_oversized_files,
        vec!["huge.log".to_string()]
    );

    // When open in open_buffers, the exact same file is searched without skipping.
    let mut open = HashMap::new();
    open.insert(oversized_path, String::from_utf8(big).unwrap());
    let open_report = search_in_files_report(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &open,
        100,
        None,
    )
    .unwrap();
    assert_eq!(open_report.matches.len(), 1);
    assert!(open_report.skipped_oversized_files.is_empty());
}

#[test]
fn replace_in_files_skips_unrepresentable_chars_in_windows1252_instead_of_html_entities() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("legacy.txt");
    // Windows-1252 file with `café` (`0xE9`) and `->`
    fs::write(&path, b"caf\xE9 -> ok\n").unwrap();

    let opts = SearchOptions {
        query: "->".into(),
        ..Default::default()
    };
    let report = search_in_files_report(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &HashMap::new(),
        100,
        None,
    )
    .unwrap();
    let outcomes = compute_replace_in_files(
        &report.matches,
        &HashSet::new(),
        &opts,
        "→",
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(outcomes.len(), 1);
    assert!(outcomes[0].unrepresentable_skipped);
    assert_eq!(outcomes[0].replacements, 0);
}

#[test]
fn replace_in_files_normalizes_crlf_replacement_to_lf_without_double_cr() {
    let tmp = tempfile::tempdir().unwrap();
    let lf_path = tmp.path().join("lf.txt");
    let crlf_path = tmp.path().join("crlf.txt");
    fs::write(&lf_path, "hit_a\n").unwrap();
    fs::write(&crlf_path, "hit_b\r\n").unwrap();

    let opts = SearchOptions {
        query: "hit_[ab]".into(),
        use_regex: true,
        ..Default::default()
    };
    let report = search_in_files_report(
        &SearchScope::InProject(tmp.path().to_path_buf()),
        Some(tmp.path()),
        "",
        &opts,
        &HashMap::new(),
        100,
        None,
    )
    .unwrap();
    assert_eq!(report.matches.len(), 2);

    let outcomes = compute_replace_in_files(
        &report.matches,
        &HashSet::new(),
        &opts,
        "one\r\ntwo",
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(outcomes.len(), 2);
    for out in &outcomes {
        assert!(
            !out.after_text.contains('\r'),
            "after_text for {:?} must stay LF-normalized: {:?}",
            out.path,
            out.after_text
        );
        let raw = out.serialize_after_bytes();
        let text = String::from_utf8(raw).unwrap();
        assert!(!text.contains("\r\r\n"), "double CR detected in {text:?}");
        if out.path.ends_with("lf.txt") {
            assert_eq!(text, "one\ntwo\n");
        } else {
            assert_eq!(text, "one\r\ntwo\r\n");
        }
    }
}
