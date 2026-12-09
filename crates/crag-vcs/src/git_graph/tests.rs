use super::*;
use crate::git_cli::{
    run_git_stdout, run_git_stdout_with_env, run_git_text, run_git_with_stdin,
    run_git_with_stdin_and_env,
};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::Path;

fn init_repo(dir: &Path) {
    run_git_stdout(dir, ["init"]).unwrap();
}

fn make_blob(dir: &Path, content: &[u8]) -> String {
    let out = run_git_with_stdin(dir, ["hash-object", "-w", "--stdin"], content).unwrap();
    String::from_utf8_lossy(&out).trim().to_string()
}

fn build_tree(dir: &Path, entries: &[(&str, &str)]) -> String {
    let mut tree_input = String::new();
    let mut sub_builders: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for (path, oid) in entries {
        if let Some((sub_dir, rest)) = path.split_once('/') {
            sub_builders
                .entry(sub_dir.to_string())
                .or_default()
                .push((rest.to_string(), (*oid).to_string()));
        } else {
            let _ = writeln!(tree_input, "100644 blob {oid}\t{path}");
        }
    }
    for (sub_dir, sub_entries) in sub_builders {
        let sub_refs: Vec<(&str, &str)> = sub_entries
            .iter()
            .map(|(p, o)| (p.as_str(), o.as_str()))
            .collect();
        let sub_oid = build_tree(dir, &sub_refs);
        let _ = writeln!(tree_input, "040000 tree {sub_oid}\t{sub_dir}");
    }
    let tree_out = run_git_with_stdin(dir, ["mktree"], tree_input.as_bytes()).unwrap();
    String::from_utf8_lossy(&tree_out).trim().to_string()
}

fn make_commit(
    dir: &Path,
    ref_name: Option<&str>,
    author: (&str, &str),
    timestamp: i64,
    message: &str,
    files: &[(&str, &str)],
    parents: &[&str],
) -> String {
    let blobs: Vec<(&str, String)> = files
        .iter()
        .map(|(path, content)| (*path, make_blob(dir, content.as_bytes())))
        .collect();
    let tree_entries: Vec<(&str, &str)> = blobs.iter().map(|(p, o)| (*p, o.as_str())).collect();
    let tree_oid = build_tree(dir, &tree_entries);

    let date = format!("@{timestamp} +0000");
    let mut args = vec!["commit-tree", tree_oid.as_str()];
    for p in parents {
        args.push("-p");
        args.push(p);
    }
    let envs = [
        ("GIT_AUTHOR_NAME", OsStr::new(author.0)),
        ("GIT_AUTHOR_EMAIL", OsStr::new(author.1)),
        ("GIT_AUTHOR_DATE", OsStr::new(&date)),
        ("GIT_COMMITTER_NAME", OsStr::new(author.0)),
        ("GIT_COMMITTER_EMAIL", OsStr::new(author.1)),
        ("GIT_COMMITTER_DATE", OsStr::new(&date)),
    ];
    let out = run_git_with_stdin_and_env(dir, &args, message.as_bytes(), &envs)
        .expect("commit-tree failed");
    let commit_oid = String::from_utf8_lossy(&out).trim().to_string();
    if let Some(r) = ref_name {
        run_git_stdout(dir, ["update-ref", r, &commit_oid]).unwrap();
    }
    commit_oid
}

#[test]
fn empty_unborn_repo_returns_empty_graph() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    let rows = build_commit_graph(dir.path(), &LogFilter::default(), 50).unwrap();
    assert!(rows.is_empty());
}

#[test]
fn octopus_merge_lane_reuse_collapse_and_ref_badges() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());

    // Construct deterministic DAG exercising:
    // - root commit, 3-parent octopus merge, interior empty-slot reuse for both
    //   new branch tips and secondary merge parents, existing-lane merge edges,
    //   pass-through edges, and trailing empty-lane trimming.
    let root = make_commit(
        dir.path(),
        None,
        ("Alice", "alice@example.com"),
        100,
        "root commit",
        &[("base.txt", "0\n")],
        &[],
    );
    let c_e = make_commit(
        dir.path(),
        None,
        ("Alice", "alice@example.com"),
        200,
        "side E",
        &[("e.txt", "e\n")],
        &[&root],
    );
    let c_c = make_commit(
        dir.path(),
        None,
        ("Bob", "bob@example.com"),
        300,
        "side C",
        &[("c.txt", "c\n")],
        &[&root],
    );
    // Merge commit A with 3 parents [root, c_e, c_c] -> reuses empty slot for c_e and links to active lane c_c!
    let c_a = make_commit(
        dir.path(),
        None,
        ("Alice", "alice@example.com"),
        930,
        "merge A",
        &[("a.txt", "a\n")],
        &[&root, &c_e, &c_c],
    );
    // Independent branch tip D -> reuses interior empty slot 1!
    let c_d = make_commit(
        dir.path(),
        None,
        ("Carol", "carol@example.com"),
        940,
        "branch D tip",
        &[("d.txt", "d\n")],
        &[&c_a],
    );
    // B has parent c_a (already in lane 0) -> collapses lane 1 to lane 0 leaving interior None!
    let c_b = make_commit(
        dir.path(),
        None,
        ("Bob", "bob@example.com"),
        950,
        "side B",
        &[("b.txt", "b\n")],
        &[&c_a],
    );
    // Top octopus merge with 3 parents [c_a, c_b, c_c]
    let top = make_commit(
        dir.path(),
        None,
        ("Alice", "alice@example.com"),
        1000,
        "octopus top",
        &[("top.txt", "top\n")],
        &[&c_a, &c_b, &c_c],
    );

    // Attach refs: HEAD -> refs/heads/main, secondary local branch on same & different commit,
    // remote branch, lightweight tag, annotated tag, and an unrelated refs/notes/commits ref.
    run_git_stdout(dir.path(), ["update-ref", "refs/heads/main", &top]).unwrap();
    run_git_stdout(dir.path(), ["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();
    run_git_stdout(dir.path(), ["update-ref", "refs/heads/alias-main", &top]).unwrap();
    run_git_stdout(dir.path(), ["update-ref", "refs/heads/branch-d", &c_d]).unwrap();
    run_git_stdout(dir.path(), ["update-ref", "refs/remotes/origin/main", &c_a]).unwrap();
    run_git_stdout(dir.path(), ["tag", "v0.1-light", &top]).unwrap();

    let tag_envs = [
        ("GIT_COMMITTER_NAME", OsStr::new("Alice")),
        ("GIT_COMMITTER_EMAIL", OsStr::new("alice@example.com")),
        ("GIT_COMMITTER_DATE", OsStr::new("@935 +0000")),
    ];
    run_git_stdout_with_env(
        dir.path(),
        ["tag", "-a", "v1.0-annotated", "-m", "Release 1.0", &c_a],
        &tag_envs,
    )
    .unwrap();

    run_git_stdout(dir.path(), ["update-ref", "refs/notes/commits", &root]).unwrap();

    let rows = build_commit_graph(dir.path(), &LogFilter::default(), 50).unwrap();
    assert_eq!(rows.len(), 7);

    // Top row is the octopus merge with 3 parents and multiple badges (Head, LocalBranch, Tag)
    assert_eq!(rows[0].oid, top);
    assert_eq!(rows[0].parents.len(), 3);
    assert!(rows[0].max_lanes >= 3);
    assert!(rows[0]
        .refs
        .iter()
        .any(|r| r.kind == RefKind::Head && r.name == "main"));
    // HEAD branch ("main") must not be duplicated as LocalBranch, while "alias-main" IS LocalBranch
    assert!(!rows[0]
        .refs
        .iter()
        .any(|r| r.kind == RefKind::LocalBranch && r.name == "main"));
    assert!(rows[0]
        .refs
        .iter()
        .any(|r| r.kind == RefKind::LocalBranch && r.name == "alias-main"));
    assert!(rows[0]
        .refs
        .iter()
        .any(|r| r.kind == RefKind::Tag && r.name == "v0.1-light"));

    // Row for c_a has RemoteBranch + annotated Tag badges
    let row_a = rows.iter().find(|r| r.oid == c_a).unwrap();
    assert!(row_a
        .refs
        .iter()
        .any(|r| r.kind == RefKind::RemoteBranch && r.name == "origin/main"));
    assert!(row_a
        .refs
        .iter()
        .any(|r| r.kind == RefKind::Tag && r.name == "v1.0-annotated"));

    // Non-branch/tag/remote ref (`refs/notes/commits`) is ignored
    let row_root = rows.iter().find(|r| r.oid == root).unwrap();
    assert!(row_root.refs.is_empty());

    // Limit truncation
    let limited = build_commit_graph(dir.path(), &LogFilter::default(), 3).unwrap();
    assert_eq!(limited.len(), 3);

    // Regression: filtering by annotated tag name peels to commit instead of failing!
    let tag_filtered = build_commit_graph(
        dir.path(),
        &LogFilter {
            branch: Some("v1.0-annotated".to_string()),
            ..LogFilter::default()
        },
        50,
    )
    .unwrap();
    assert_eq!(tag_filtered.len(), 4); // c_a, c_c, c_e, root
    assert_eq!(tag_filtered[0].oid, c_a);
}

#[test]
fn filter_by_branch_text_oid_author_and_path() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());

    let c1 = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Alice Dev", "alice@example.com"),
        100,
        "Init project\n\nDetailed body tokenXYZ",
        &[("src/alpha.rs", "fn a() {}\n")],
        &[],
    );
    let c2 = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Bob Ops", "bob@example.com"),
        200,
        "Add beta module",
        &[
            ("src/alpha.rs", "fn a() {}\n"),
            ("src/beta.rs", "fn b() {}\n"),
        ],
        &[&c1],
    );
    let c3 = make_commit(
        dir.path(),
        None,
        ("Carol QA", "carol@example.com"),
        300,
        "Feature work",
        &[
            ("src/alpha.rs", "fn a() {}\n"),
            ("docs/readme.md", "# Hi\n"),
        ],
        &[&c1],
    );
    run_git_stdout(dir.path(), ["update-ref", "refs/heads/feat", &c3]).unwrap();
    assert_ne!(c2, c3);

    // Filter branch = Some("All") and Some("") include all branches
    let all_rows = build_commit_graph(
        dir.path(),
        &LogFilter {
            branch: Some("All".to_string()),
            ..LogFilter::default()
        },
        50,
    )
    .unwrap();
    assert_eq!(all_rows.len(), 3);

    let empty_b = build_commit_graph(
        dir.path(),
        &LogFilter {
            branch: Some(String::new()),
            ..LogFilter::default()
        },
        50,
    )
    .unwrap();
    assert_eq!(empty_b.len(), 3);

    // Filter by specific branch
    let feat_rows = build_commit_graph(
        dir.path(),
        &LogFilter {
            branch: Some("feat".to_string()),
            ..LogFilter::default()
        },
        50,
    )
    .unwrap();
    assert_eq!(feat_rows.len(), 2);

    // Non-existent branch returns Err
    assert!(build_commit_graph(
        dir.path(),
        &LogFilter {
            branch: Some("does-not-exist".to_string()),
            ..LogFilter::default()
        },
        50,
    )
    .is_err());

    // Filter by text matching multiline message body (case-insensitive)
    let by_body = build_commit_graph(
        dir.path(),
        &LogFilter {
            text: "TOKENXYZ".to_string(),
            ..LogFilter::default()
        },
        50,
    )
    .unwrap();
    assert_eq!(by_body.len(), 1);
    assert_eq!(by_body[0].oid, c1);

    // Filter by OID prefix
    let short_c2: String = c2.chars().take(8).collect();
    let by_oid = build_commit_graph(
        dir.path(),
        &LogFilter {
            text: short_c2,
            ..LogFilter::default()
        },
        50,
    )
    .unwrap();
    assert_eq!(by_oid.len(), 1);
    assert_eq!(by_oid[0].oid, c2);

    // Filter by author (case-insensitive)
    let by_author = build_commit_graph(
        dir.path(),
        &LogFilter {
            author: "bob".to_string(),
            ..LogFilter::default()
        },
        50,
    )
    .unwrap();
    assert_eq!(by_author.len(), 1);
    assert_eq!(by_author[0].author, "Bob Ops");

    // Filter by path with Windows backslashes
    let by_path = build_commit_graph(
        dir.path(),
        &LogFilter {
            path: r"src\beta.rs".to_string(),
            ..LogFilter::default()
        },
        50,
    )
    .unwrap();
    assert_eq!(by_path.len(), 1);
    assert_eq!(by_path[0].oid, c2);

    // Filter by path matching root commit via single-pass `git log --name-only`
    let by_root_path = build_commit_graph(
        dir.path(),
        &LogFilter {
            path: "src/alpha.rs".to_string(),
            ..LogFilter::default()
        },
        50,
    )
    .unwrap();
    assert_eq!(by_root_path.len(), 1);
    assert_eq!(by_root_path[0].oid, c1);

    // Limit 0 returns empty cleanly
    assert!(build_commit_graph(dir.path(), &LogFilter::default(), 0)
        .unwrap()
        .is_empty());
}

#[test]
fn detached_head_badge_is_recorded() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    let c1 = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Alice", "alice@example.com"),
        100,
        "only commit",
        &[("a.txt", "1\n")],
        &[],
    );
    run_git_stdout(dir.path(), ["checkout", "--detach", &c1]).unwrap();

    let rows = build_commit_graph(dir.path(), &LogFilter::default(), 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0]
        .refs
        .iter()
        .any(|r| r.kind == RefKind::Head && r.name == "HEAD"));
}

#[test]
fn commit_touches_path_handles_missing_and_matching_paths() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    let c1 = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Alice", "alice@example.com"),
        100,
        "add file",
        &[("nested/mod.rs", "pub fn x() {}\n")],
        &[],
    );
    assert!(commit_touches_path(dir.path(), &c1, "nested/mod.rs"));
    assert!(!commit_touches_path(dir.path(), &c1, "other.rs"));
    assert!(Path::new(dir.path()).exists());
}

#[test]
fn non_commit_branch_filter_and_corrupt_objects_degrade_gracefully() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    let blob_oid = make_blob(dir.path(), b"raw blob content");
    let c1 = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Alice", "alice@example.com"),
        100,
        "c1",
        &[("a.txt", "1\n")],
        &[],
    );
    let c2 = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Alice", "alice@example.com"),
        200,
        "c2",
        &[("a.txt", "2\n")],
        &[&c1],
    );

    // Filtering by a non-commit (blob) OID fails revision peel
    assert!(build_commit_graph(
        dir.path(),
        &LogFilter {
            branch: Some(blob_oid),
            ..LogFilter::default()
        },
        10,
    )
    .is_err());

    #[allow(clippy::permissions_set_readonly_false)]
    let remove_git_object = |hex: &str| {
        let obj_path = dir
            .path()
            .join(".git")
            .join("objects")
            .join(&hex[..2])
            .join(&hex[2..]);
        let mut perms = std::fs::metadata(&obj_path).unwrap().permissions();
        perms.set_readonly(false);
        std::fs::set_permissions(&obj_path, perms).unwrap();
        std::fs::remove_file(&obj_path).unwrap();
    };

    // Remove c2's loose tree object -> commit_touches_path returns false gracefully!
    let tree_hex = run_git_text(dir.path(), ["rev-parse", &format!("{c2}^{{tree}}")])
        .unwrap()
        .trim()
        .to_string();
    remove_git_object(&tree_hex);
    assert!(!commit_touches_path(dir.path(), &c2, "a.txt"));

    // Remove c1's loose commit object -> build_commit_graph degrades gracefully without panicking.
    remove_git_object(&c1);
    let rows = build_commit_graph(dir.path(), &LogFilter::default(), 10).unwrap();
    assert!(rows.len() <= 1);
}

#[test]
fn filtered_graph_preserves_lane_topology_without_leaking_lanes() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    let mut prev = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Alice", "alice@example.com"),
        100,
        "MATCH commit 1",
        &[("a.rs", "1\n")],
        &[],
    );
    for idx in 2..=8 {
        let msg = if idx % 2 == 0 {
            format!("skip noise {idx}")
        } else {
            format!("MATCH commit {idx}")
        };
        prev = make_commit(
            dir.path(),
            Some("HEAD"),
            ("Alice", "alice@example.com"),
            100 + idx * 10,
            &msg,
            &[("a.rs", &format!("{idx}\n"))],
            &[&prev],
        );
    }

    let filtered = build_commit_graph(
        dir.path(),
        &LogFilter {
            text: "MATCH".into(),
            ..LogFilter::default()
        },
        50,
    )
    .unwrap();
    assert_eq!(filtered.len(), 4);
    for row in &filtered {
        assert_eq!(
            row.lane, 0,
            "filtered linear commits must stay on lane 0, got lane {} for {}",
            row.lane, row.summary
        );
        assert_eq!(
            row.max_lanes, 1,
            "skipped commits must not leak dangling lanes, got max_lanes={} for {}",
            row.max_lanes, row.summary
        );
    }
}

#[test]
fn path_filter_includes_merge_commit_and_non_repo_errors() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    let root = make_commit(
        dir.path(),
        None,
        ("Alice", "alice@example.com"),
        100,
        "root",
        &[("shared.txt", "base\n"), ("other.txt", "0\n")],
        &[],
    );
    let side_a = make_commit(
        dir.path(),
        None,
        ("Alice", "alice@example.com"),
        200,
        "side A edits other",
        &[("shared.txt", "base\n"), ("other.txt", "a\n")],
        &[&root],
    );
    let side_b = make_commit(
        dir.path(),
        None,
        ("Bob", "bob@example.com"),
        250,
        "side B edits shared",
        &[("shared.txt", "from_b\n"), ("other.txt", "0\n")],
        &[&root],
    );
    let merge = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Alice", "alice@example.com"),
        300,
        "merge A and B resolving shared",
        &[("shared.txt", "merged_shared\n"), ("other.txt", "a\n")],
        &[&side_a, &side_b],
    );
    run_git_stdout(dir.path(), ["update-ref", "refs/heads/main", &merge]).unwrap();

    let rows = build_commit_graph(
        dir.path(),
        &LogFilter {
            path: "shared.txt".into(),
            ..LogFilter::default()
        },
        20,
    )
    .unwrap();
    assert!(
        rows.iter().any(|r| r.oid == merge),
        "path filter must include merge commit touching shared.txt, got: {:?}",
        rows.iter().map(|r| &r.summary).collect::<Vec<_>>()
    );

    let non_repo = tempfile::tempdir().unwrap();
    assert!(build_commit_graph(non_repo.path(), &LogFilter::default(), 10).is_err());
}

#[test]
fn file_history_follows_multi_step_renames_and_reads_historical_blobs() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    let ws = crate::GitWorkspace::discover(dir.path()).unwrap();

    // Unborn repository returns empty history cleanly.
    let empty_page = ws
        .path_history(&PathHistoryQuery {
            rel_path: "a.rs".into(),
            target_kind: HistoryTargetKind::File,
            branch_scope: HistoryBranchScope::Head,
            follow_renames: true,
            limit: 50,
        })
        .unwrap();
    assert!(empty_page.entries.is_empty());
    assert!(!empty_page.has_more);

    let c1 = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Alice", "alice@example.com"),
        100,
        "add a.rs",
        &[("a.rs", "fn v1() {}\n")],
        &[],
    );
    let c2 = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Alice", "alice@example.com"),
        200,
        "rename a -> b",
        &[("b.rs", "fn v1() {}\n")],
        &[&c1],
    );
    let c3 = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Bob", "bob@example.com"),
        300,
        "edit b.rs",
        &[("b.rs", "fn v1() {}\nfn v2() {}\n")],
        &[&c2],
    );
    let c4 = make_commit(
        dir.path(),
        Some("HEAD"),
        ("Alice", "alice@example.com"),
        400,
        "rename b -> c",
        &[("c.rs", "fn v1() {}\nfn v2() {}\n// v3\n")],
        &[&c3],
    );
    run_git_stdout(dir.path(), ["update-ref", "refs/heads/main", &c4]).unwrap();

    let page = ws
        .path_history(&PathHistoryQuery {
            rel_path: "c.rs".into(),
            target_kind: HistoryTargetKind::File,
            branch_scope: HistoryBranchScope::Head,
            follow_renames: true,
            limit: 50,
        })
        .unwrap();
    assert!(!page.show_graph_lanes);
    assert!(!page.has_more);
    assert_eq!(page.entries.len(), 4);

    assert_eq!(page.entries[0].commit.oid, c4);
    assert_eq!(page.entries[0].path_at_commit, "c.rs");
    assert_eq!(page.entries[0].renamed_from.as_deref(), Some("b.rs"));
    assert_eq!(
        page.entries[0].file_status,
        Some(crate::FileVcsStatus::Renamed)
    );

    assert_eq!(page.entries[1].commit.oid, c3);
    assert_eq!(page.entries[1].path_at_commit, "b.rs");
    assert_eq!(page.entries[1].renamed_from, None);
    assert_eq!(
        page.entries[1].file_status,
        Some(crate::FileVcsStatus::Modified)
    );

    assert_eq!(page.entries[2].commit.oid, c2);
    assert_eq!(page.entries[2].path_at_commit, "b.rs");
    assert_eq!(page.entries[2].renamed_from.as_deref(), Some("a.rs"));
    assert_eq!(
        page.entries[2].file_status,
        Some(crate::FileVcsStatus::Renamed)
    );

    assert_eq!(page.entries[3].commit.oid, c1);
    assert_eq!(page.entries[3].path_at_commit, "a.rs");
    assert_eq!(page.entries[3].renamed_from, None);
    assert_eq!(
        page.entries[3].file_status,
        Some(crate::FileVcsStatus::Added)
    );

    assert_eq!(
        ws.read_file_at_commit(&c1, "a.rs").unwrap().as_deref(),
        Some("fn v1() {}\n")
    );
    assert_eq!(ws.read_file_at_commit(&c1, "c.rs").unwrap(), None);
    assert_eq!(
        ws.read_file_at_commit(&c4, "c.rs").unwrap().as_deref(),
        Some("fn v1() {}\nfn v2() {}\n// v3\n")
    );

    // Without follow_renames, only commits touching `c.rs` directly are returned.
    let no_follow = ws
        .path_history(&PathHistoryQuery {
            rel_path: "c.rs".into(),
            target_kind: HistoryTargetKind::File,
            branch_scope: HistoryBranchScope::Head,
            follow_renames: false,
            limit: 50,
        })
        .unwrap();
    assert!(no_follow.show_graph_lanes);
    assert_eq!(no_follow.entries.len(), 1);
    assert_eq!(no_follow.entries[0].commit.oid, c4);
}

#[test]
fn file_history_all_branches_and_directory_scoping_and_pagination() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    let ws = crate::GitWorkspace::discover(dir.path()).unwrap();

    let c1 = make_commit(
        dir.path(),
        None,
        ("Alice", "alice@example.com"),
        100,
        "init files",
        &[
            ("src/lib.rs", "1\n"),
            ("src_other/lib.rs", "other\n"),
            ("other/src/lib.rs", "nested_other\n"),
        ],
        &[],
    );
    let c_noise = make_commit(
        dir.path(),
        None,
        ("Alice", "alice@example.com"),
        150,
        "touch sibling dirs only",
        &[
            ("src/lib.rs", "1\n"),
            ("src_other/lib.rs", "other2\n"),
            ("other/src/lib.rs", "nested_other2\n"),
        ],
        &[&c1],
    );
    let c_main = make_commit(
        dir.path(),
        None,
        ("Alice", "alice@example.com"),
        200,
        "main edits src/lib.rs",
        &[
            ("src/lib.rs", "main2\n"),
            ("src_other/lib.rs", "other2\n"),
            ("other/src/lib.rs", "nested_other2\n"),
        ],
        &[&c_noise],
    );
    let c_feat = make_commit(
        dir.path(),
        None,
        ("Bob", "bob@example.com"),
        250,
        "feat edits src/lib.rs",
        &[
            ("src/lib.rs", "feat2\n"),
            ("src_other/lib.rs", "other2\n"),
            ("other/src/lib.rs", "nested_other2\n"),
        ],
        &[&c_noise],
    );
    let c_dir_extra = make_commit(
        dir.path(),
        None,
        ("Alice", "alice@example.com"),
        300,
        "main adds src/mod.rs",
        &[
            ("src/lib.rs", "main2\n"),
            ("src/mod.rs", "pub fn x() {}\n"),
            ("src_other/lib.rs", "other2\n"),
            ("other/src/lib.rs", "nested_other2\n"),
        ],
        &[&c_main],
    );
    run_git_stdout(dir.path(), ["update-ref", "refs/heads/main", &c_dir_extra]).unwrap();
    run_git_stdout(dir.path(), ["update-ref", "refs/heads/feat", &c_feat]).unwrap();
    run_git_stdout(dir.path(), ["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();

    // File history across All branches shows both main and feat commits with graph lanes.
    let all_file = ws
        .path_history(&PathHistoryQuery {
            rel_path: "src/lib.rs".into(),
            target_kind: HistoryTargetKind::File,
            branch_scope: HistoryBranchScope::All,
            follow_renames: true,
            limit: 50,
        })
        .unwrap();
    assert!(all_file.show_graph_lanes);
    let oids: Vec<&str> = all_file
        .entries
        .iter()
        .map(|e| e.commit.oid.as_str())
        .collect();
    assert_eq!(oids.len(), 3);
    assert!(oids.contains(&c1.as_str()));
    assert!(oids.contains(&c_main.as_str()));
    assert!(oids.contains(&c_feat.as_str()));
    assert!(!oids.contains(&c_noise.as_str()));

    // Directory history for `src` strictly excludes sibling `src_other/` and `other/src/` commit `c_noise`.
    let dir_page1 = ws
        .path_history(&PathHistoryQuery {
            rel_path: "src".into(),
            target_kind: HistoryTargetKind::Directory,
            branch_scope: HistoryBranchScope::Head,
            follow_renames: false,
            limit: 2,
        })
        .unwrap();
    assert!(dir_page1.has_more);
    assert_eq!(dir_page1.entries.len(), 2);
    assert_eq!(dir_page1.entries[0].commit.oid, c_dir_extra);
    assert_eq!(dir_page1.entries[1].commit.oid, c_main);

    let dir_full = ws
        .path_history(&PathHistoryQuery {
            rel_path: "src".into(),
            target_kind: HistoryTargetKind::Directory,
            branch_scope: HistoryBranchScope::Head,
            follow_renames: false,
            limit: 10,
        })
        .unwrap();
    assert!(!dir_full.has_more);
    assert_eq!(
        dir_full
            .entries
            .iter()
            .map(|e| e.commit.oid.as_str())
            .collect::<Vec<_>>(),
        vec![c_dir_extra.as_str(), c_main.as_str(), c1.as_str()]
    );

    // Repo root directory (`rel_path == ""`) includes all commits including `c_noise`.
    let root_dir = ws
        .path_history(&PathHistoryQuery {
            rel_path: String::new(),
            target_kind: HistoryTargetKind::Directory,
            branch_scope: HistoryBranchScope::Head,
            follow_renames: false,
            limit: 10,
        })
        .unwrap();
    assert_eq!(root_dir.entries.len(), 4);

    // Untracked / nonexistent path returns empty cleanly.
    let untracked = ws
        .path_history(&PathHistoryQuery {
            rel_path: "does_not_exist.rs".into(),
            target_kind: HistoryTargetKind::File,
            branch_scope: HistoryBranchScope::Head,
            follow_renames: true,
            limit: 10,
        })
        .unwrap();
    assert!(untracked.entries.is_empty());
    assert!(!untracked.has_more);

    // Invalid paths must be rejected.
    assert!(ws
        .path_history(&PathHistoryQuery {
            rel_path: "../escape.rs".into(),
            target_kind: HistoryTargetKind::File,
            branch_scope: HistoryBranchScope::Head,
            follow_renames: true,
            limit: 10,
        })
        .is_err());
    assert!(ws
        .path_history(&PathHistoryQuery {
            rel_path: ".git/config".into(),
            target_kind: HistoryTargetKind::File,
            branch_scope: HistoryBranchScope::Head,
            follow_renames: true,
            limit: 10,
        })
        .is_err());
    assert!(ws
        .path_history(&PathHistoryQuery {
            rel_path: String::new(),
            target_kind: HistoryTargetKind::File,
            branch_scope: HistoryBranchScope::Head,
            follow_renames: true,
            limit: 10,
        })
        .is_err());
}
