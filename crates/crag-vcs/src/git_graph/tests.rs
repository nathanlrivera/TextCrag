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

fn make_commit(
    dir: &Path,
    ref_name: Option<&str>,
    author: (&str, &str),
    timestamp: i64,
    message: &str,
    files: &[(&str, &str)],
    parents: &[&str],
) -> String {
    let mut root_entries: Vec<String> = Vec::new();
    let mut sub_builders: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for (path, content) in files {
        let blob_oid = make_blob(dir, content.as_bytes());
        if let Some((sub_dir, file)) = path.split_once('/') {
            sub_builders
                .entry(sub_dir.to_string())
                .or_default()
                .push((file.to_string(), blob_oid));
        } else {
            root_entries.push(format!("100644 blob {blob_oid}\t{path}\n"));
        }
    }
    for (sub_dir, entries) in sub_builders {
        let mut sub_input = String::new();
        for (file, blob_oid) in entries {
            let _ = writeln!(sub_input, "100644 blob {blob_oid}\t{file}");
        }
        let sub_out = run_git_with_stdin(dir, ["mktree"], sub_input.as_bytes()).unwrap();
        let sub_oid = String::from_utf8_lossy(&sub_out).trim().to_string();
        root_entries.push(format!("040000 tree {sub_oid}\t{sub_dir}\n"));
    }
    let tree_input = root_entries.concat();
    let tree_out = run_git_with_stdin(dir, ["mktree"], tree_input.as_bytes()).unwrap();
    let tree_oid = String::from_utf8_lossy(&tree_out).trim().to_string();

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
