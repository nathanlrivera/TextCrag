use super::{commit_whole, init_configured_repo};
use crate::error::VcsError;
use crate::git_cli::{run_git_stdout, run_git_text, run_git_with_stdin};
use crate::git_repo::history_and_remote::run_git_network;
use crate::git_repo::plumbing::status_to_enum_xy;
use crate::git_repo::{FileVcsStatus, GitWorkspace, PartialCommitFile};
use std::fs;
use std::path::PathBuf;

#[test]
fn init_repo_discover_nested_bare_and_broken_repo() {
    let (dir, ws) = init_configured_repo();
    let nested = dir.path().join("a").join("b");
    fs::create_dir_all(&nested).unwrap();

    let from_root = GitWorkspace::discover(dir.path()).unwrap();
    let from_nested = GitWorkspace::discover(&nested).unwrap();
    assert_eq!(from_root.workdir(), ws.workdir());
    assert_eq!(from_nested.workdir(), ws.workdir());

    // Bare repo has no workdir -> discover returns None
    let bare_dir = tempfile::tempdir().unwrap();
    run_git_stdout(bare_dir.path(), ["init", "--bare"]).unwrap();
    assert!(GitWorkspace::discover(bare_dir.path()).is_none());

    // Non-repo path -> discover returns None (unless TEMP itself sits inside an outer git repo)
    let non_repo = tempfile::tempdir().unwrap();
    if GitWorkspace::discover(&std::env::temp_dir()).is_none() {
        assert!(GitWorkspace::discover(non_repo.path()).is_none());
    } else {
        assert_ne!(
            GitWorkspace::discover(non_repo.path()).map(|w| w.workdir().to_path_buf()),
            Some(crag_core::canonicalize_loose(non_repo.path()))
        );
    }

    // init_repo fails when path is an existing regular file
    let file_path = non_repo.path().join("not_a_dir");
    fs::write(&file_path, "x").unwrap();
    assert!(matches!(
        GitWorkspace::init_repo(&file_path),
        Err(VcsError::Git(_))
    ));

    // Broken repo (deleted .git) gracefully degrades read-only helpers
    let broken_dir = tempfile::tempdir().unwrap();
    let broken_ws = GitWorkspace::init_repo(broken_dir.path()).unwrap();
    fs::remove_dir_all(broken_dir.path().join(".git")).unwrap();
    assert_eq!(broken_ws.current_branch(), "");
    assert!(broken_ws.file_statuses().is_empty());
    assert!(broken_ws.changed_files().is_empty());
    assert!(broken_ws.head_commit_info().is_none());
    assert!(broken_ws
        .head_file_content(&broken_dir.path().join("a.rs"))
        .is_none());
}

#[test]
fn unborn_head_statuses_staging_and_error_paths() {
    let (dir, ws) = init_configured_repo();

    let expected_default = run_git_text(dir.path(), ["symbolic-ref", "--short", "HEAD"])
        .unwrap()
        .trim()
        .to_string();
    assert_eq!(ws.current_branch(), format!("{expected_default} (unborn)"));
    assert!(ws.head_commit_info().is_none());
    assert!(ws.head_file_content(&dir.path().join("a.rs")).is_none());
    assert!(ws.outgoing_commits().is_err());

    // Commit validation error paths
    assert!(matches!(
        ws.commit_partial(&[], "   ", false),
        Err(VcsError::Message(_))
    ));
    assert!(matches!(
        ws.commit_partial(&[], "no files", false),
        Err(VcsError::Message(_))
    ));
    assert!(matches!(
        ws.commit_partial(&[], "amend unborn", true),
        Err(VcsError::Message(_))
    ));

    // Ignored file via .gitignore should not appear in changed_files / file_statuses
    fs::write(dir.path().join(".gitignore"), "*.log\n").unwrap();
    fs::write(dir.path().join("debug.log"), "ignored\n").unwrap();
    let fa = dir.path().join("a.rs");
    let fb = dir.path().join("b.rs");
    fs::write(&fa, "fn a() {}\n").unwrap();
    fs::write(&fb, "fn b() {}\n").unwrap();

    // Stage a.rs -> status becomes Added while b.rs is Untracked
    ws.stage_file(&fa).unwrap();
    // Staging a path outside the repo returns Err
    let outside = tempfile::tempdir().unwrap();
    let out_file = outside.path().join("out.rs");
    fs::write(&out_file, "x").unwrap();
    assert!(ws.stage_file(&out_file).is_err());

    let statuses = ws.file_statuses();
    assert_eq!(
        statuses.get(&crag_core::canonicalize_loose(&fa)),
        Some(&FileVcsStatus::Added)
    );
    assert_eq!(
        statuses.get(&crag_core::canonicalize_loose(&fb)),
        Some(&FileVcsStatus::Untracked)
    );
    assert!(!statuses.contains_key(&crag_core::canonicalize_loose(
        &dir.path().join("debug.log")
    )));

    let changed = ws.changed_files();
    assert!(changed
        .iter()
        .any(|c| c.rel_path == "a.rs" && c.status == FileVcsStatus::Added));
    assert!(changed
        .iter()
        .any(|c| c.rel_path == "b.rs" && c.status == FileVcsStatus::Untracked));

    // Regression: committing ONLY b.rs on an unborn repo must NOT accidentally commit staged a.rs!
    commit_whole(&ws, &["b.rs"], "Only b.rs");
    assert_eq!(ws.head_file_content(&fb).as_deref(), Some("fn b() {}\n"));
    assert_eq!(ws.head_file_content(&fa), None);
    assert!(ws.head_file_content(&out_file).is_none());
}

#[test]
fn current_branch_reports_actual_unborn_branch_name() {
    let dir = tempfile::tempdir().unwrap();
    run_git_stdout(dir.path(), ["init", "-b", "develop"]).unwrap();
    let ws = GitWorkspace::discover(dir.path()).unwrap();
    assert_eq!(ws.current_branch(), "develop (unborn)");
}

#[test]
fn run_git_with_large_stdin_does_not_deadlock() {
    let (dir, _ws) = init_configured_repo();
    let payload: Vec<u8> = (0..262_144usize).map(|i| b'a' + (i % 26) as u8).collect();
    let oid_bytes =
        run_git_with_stdin(dir.path(), ["hash-object", "-w", "--stdin"], &payload).unwrap();
    let oid = String::from_utf8_lossy(&oid_bytes).trim().to_string();
    let roundtrip = run_git_stdout(dir.path(), ["cat-file", "blob", &oid]).unwrap();
    assert_eq!(roundtrip, payload);
}

#[test]
fn status_to_enum_covers_all_variants() {
    assert_eq!(status_to_enum_xy('U', 'U'), FileVcsStatus::Conflicted);
    assert_eq!(status_to_enum_xy('A', 'A'), FileVcsStatus::Conflicted);
    assert_eq!(status_to_enum_xy('D', 'D'), FileVcsStatus::Conflicted);
    assert_eq!(status_to_enum_xy('?', '?'), FileVcsStatus::Untracked);
    assert_eq!(status_to_enum_xy('A', ' '), FileVcsStatus::Added);
    assert_eq!(status_to_enum_xy(' ', 'D'), FileVcsStatus::Deleted);
    assert_eq!(status_to_enum_xy('D', ' '), FileVcsStatus::Deleted);
    assert_eq!(status_to_enum_xy(' ', 'R'), FileVcsStatus::Renamed);
    assert_eq!(status_to_enum_xy('R', ' '), FileVcsStatus::Renamed);
    assert_eq!(status_to_enum_xy(' ', 'M'), FileVcsStatus::Modified);
    assert_eq!(status_to_enum_xy('M', ' '), FileVcsStatus::Modified);
    assert_eq!(status_to_enum_xy('!', '!'), FileVcsStatus::Ignored);
    assert_eq!(status_to_enum_xy(' ', ' '), FileVcsStatus::Clean);
}

#[test]
fn bare_repo_errors_missing_identity_and_run_git_error() {
    // Bare repo: statuses() and stage_file() fail gracefully
    let bare_dir = tempfile::tempdir().unwrap();
    run_git_stdout(bare_dir.path(), ["init", "--bare"]).unwrap();
    let bare_ws = GitWorkspace {
        workdir: crag_core::canonicalize_loose(bare_dir.path()),
    };
    assert!(bare_ws.file_statuses().is_empty());
    assert!(bare_ws.changed_files().is_empty());
    assert!(bare_ws.stage_file(&bare_dir.path().join("a.rs")).is_err());

    // Missing/empty author identity refuses to invent a fake author when committing
    let sig_dir = tempfile::tempdir().unwrap();
    let sig_ws = GitWorkspace::init_repo(sig_dir.path()).unwrap();
    run_git_stdout(sig_dir.path(), ["config", "--local", "user.name", ""]).unwrap();
    run_git_stdout(sig_dir.path(), ["config", "--local", "user.email", ""]).unwrap();
    fs::write(sig_dir.path().join("x.rs"), "x\n").unwrap();
    let sig_err = sig_ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "x.rs".into(),
                selected_hunks: None,
            }],
            "missing identity",
            false,
        )
        .unwrap_err();
    assert!(
        sig_err.to_string().contains("user.name"),
        "expected missing author identity error, got {sig_err}"
    );

    // run_git_network error when current_dir does not exist
    let missing_dir = bare_dir.path().join("does_not_exist_crag_xyz");
    let err = run_git_network(&missing_dir, &["status"]).unwrap_err();
    assert!(err.to_string().contains("Failed invoking git"));
}

#[test]
fn direct_git_head_branch_resolution_covers_born_packed_detached_and_worktree() {
    let (dir, ws) = init_configured_repo();
    let expected_default = run_git_text(dir.path(), ["symbolic-ref", "--short", "HEAD"])
        .unwrap()
        .trim()
        .to_string();
    // Unborn branch
    assert_eq!(ws.current_branch(), format!("{expected_default} (unborn)"));

    // Initial commit -> born branch
    fs::write(dir.path().join("init.txt"), "hello\n").unwrap();
    commit_whole(&ws, &["init.txt"], "Initial commit");
    assert_eq!(ws.current_branch(), expected_default);

    // Branch with slashes + packed-refs
    run_git_stdout(dir.path(), ["checkout", "-b", "feature/audit-fix"]).unwrap();
    assert_eq!(ws.current_branch(), "feature/audit-fix");
    run_git_stdout(dir.path(), ["pack-refs", "--all"]).unwrap();
    assert_eq!(ws.current_branch(), "feature/audit-fix");

    // Linked worktree (.git is a gitdir: file)
    let wt_parent = tempfile::tempdir().unwrap();
    let wt_dir = wt_parent.path().join("wt");
    let wt_str = wt_dir.to_string_lossy().into_owned();
    run_git_stdout(dir.path(), ["worktree", "add", "-b", "wt/branch", &wt_str]).unwrap();
    let wt_ws = GitWorkspace::discover(&wt_dir).unwrap();
    assert_eq!(wt_ws.current_branch(), "wt/branch");

    // Linked worktree detached HEAD
    run_git_stdout(&wt_dir, ["checkout", "--detach", "HEAD"]).unwrap();
    let wt_branch = wt_ws.current_branch();
    assert!(
        wt_branch.starts_with("HEAD@") && wt_branch.len() == 12,
        "expected detached worktree HEAD@<7>, got {wt_branch}"
    );

    // Main repo detached HEAD
    run_git_stdout(dir.path(), ["checkout", "--detach", "HEAD"]).unwrap();
    let detached = ws.current_branch();
    assert!(
        detached.starts_with("HEAD@") && detached.len() == 12,
        "expected detached HEAD@<7>, got {detached}"
    );
}

#[test]
fn working_tree_snapshot_and_changed_files_guard_large_and_binary_files_and_batch_head() {
    use crate::git_repo::MAX_CHANGED_FILE_DIFF_BYTES;

    let (dir, ws) = init_configured_repo();

    // Commit multiple tracked text files plus one tracked binary and one oversized file
    for i in 0..5 {
        fs::write(
            dir.path().join(format!("mod_{i}.txt")),
            format!("base line {i}\n"),
        )
        .unwrap();
    }
    let bin_payload = b"\x7fELF\x00\x01\x02\x03binary-content";
    fs::write(dir.path().join("tracked.bin"), bin_payload).unwrap();
    let big_bytes = vec![b'A'; (MAX_CHANGED_FILE_DIFF_BYTES as usize) + 1024];
    fs::write(dir.path().join("tracked_big.txt"), &big_bytes).unwrap();
    fs::write(dir.path().join("deleted_big.txt"), &big_bytes).unwrap();
    commit_whole(
        &ws,
        &[
            "mod_0.txt",
            "mod_1.txt",
            "mod_2.txt",
            "mod_3.txt",
            "mod_4.txt",
            "tracked.bin",
            "tracked_big.txt",
            "deleted_big.txt",
        ],
        "Base commit",
    );

    // Modify all 5 normal text files, tracked binary, and tracked oversized file; delete oversized file
    for i in 0..5 {
        fs::write(
            dir.path().join(format!("mod_{i}.txt")),
            format!("base line {i}\nupdated {i}\n"),
        )
        .unwrap();
    }
    fs::write(
        dir.path().join("tracked.bin"),
        b"\x7fELF\x00\x09\x08\x07modified-binary",
    )
    .unwrap();
    let mut big_bytes_mod = big_bytes.clone();
    big_bytes_mod.extend_from_slice(b"tail\n");
    fs::write(dir.path().join("tracked_big.txt"), &big_bytes_mod).unwrap();
    fs::remove_file(dir.path().join("deleted_big.txt")).unwrap();

    // Also add an untracked oversized file, untracked binary file, and staged new text file
    fs::write(dir.path().join("untracked_big.log"), &big_bytes).unwrap();
    fs::write(
        dir.path().join("untracked.bin"),
        b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR",
    )
    .unwrap();
    fs::write(dir.path().join("added.txt"), "brand new\n").unwrap();
    ws.stage_file(&dir.path().join("added.txt")).unwrap();

    let snap = ws.working_tree_snapshot();
    assert_eq!(snap.current_branch, ws.current_branch());
    assert_eq!(snap.file_statuses, ws.file_statuses());

    let find = |rel: &str| {
        snap.changed_files
            .iter()
            .find(|e| e.rel_path == rel)
            .unwrap()
    };

    // Untracked oversized & binary files are still listed with accurate status and empty diff payload
    let u_big = find("untracked_big.log");
    assert_eq!(u_big.status, FileVcsStatus::Untracked);
    assert!(u_big.head_text.is_empty());
    assert!(u_big.working_text.is_empty());
    assert!(u_big.hunks.is_empty());
    assert_eq!(
        snap.file_statuses.get(&crag_core::canonicalize_loose(
            &dir.path().join("untracked_big.log")
        )),
        Some(&FileVcsStatus::Untracked)
    );

    let u_bin = find("untracked.bin");
    assert_eq!(u_bin.status, FileVcsStatus::Untracked);
    assert!(u_bin.head_text.is_empty());
    assert!(u_bin.working_text.is_empty());
    assert!(u_bin.hunks.is_empty());

    // Tracked modified binary, oversized, and deleted oversized files have accurate status & empty diff
    let t_bin = find("tracked.bin");
    assert_eq!(t_bin.status, FileVcsStatus::Modified);
    assert!(!t_bin.is_staged);
    assert!(t_bin.has_unstaged);
    assert!(t_bin.head_text.is_empty());
    assert!(t_bin.working_text.is_empty());
    assert!(t_bin.hunks.is_empty());

    let t_big = find("tracked_big.txt");
    assert_eq!(t_big.status, FileVcsStatus::Modified);
    assert!(t_big.head_text.is_empty());
    assert!(t_big.working_text.is_empty());
    assert!(t_big.hunks.is_empty());

    let d_big = find("deleted_big.txt");
    assert_eq!(d_big.status, FileVcsStatus::Deleted);
    assert!(d_big.head_text.is_empty());
    assert!(d_big.working_text.is_empty());
    assert!(d_big.hunks.is_empty());

    // Sibling normal modified text files & staged added file get full batched diff payloads
    for i in 0..5 {
        let entry = find(&format!("mod_{i}.txt"));
        assert_eq!(entry.status, FileVcsStatus::Modified);
        assert_eq!(entry.head_text, format!("base line {i}\n"));
        assert_eq!(entry.working_text, format!("base line {i}\nupdated {i}\n"));
        assert!(!entry.hunks.is_empty());
    }
    let added = find("added.txt");
    assert_eq!(added.status, FileVcsStatus::Added);
    assert!(added.is_staged);
    assert!(!added.has_unstaged);
    assert_eq!(added.working_text, "brand new\n");
    assert!(!added.hunks.is_empty());
}

#[test]
fn batch_check_blob_line_parser_rejects_missing_paths_containing_blob_digits() {
    use crate::git_repo::plumbing::parse_batch_check_blob_line;

    let sha1 = "0123456789abcdef0123456789abcdef01234567";
    let sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    assert_eq!(
        parse_batch_check_blob_line(&format!("{sha1} blob 42")),
        Some((sha1, 42))
    );
    assert_eq!(
        parse_batch_check_blob_line(&format!("{sha256} blob 0")),
        Some((sha256, 0))
    );

    // Missing paths whose filename looks like `<prefix> blob <digits>`
    assert_eq!(
        parse_batch_check_blob_line("HEAD:foo blob 123 missing"),
        None
    );
    assert_eq!(
        parse_batch_check_blob_line(&format!("{sha1} blob 123 missing")),
        None
    );
    assert_eq!(parse_batch_check_blob_line("HEAD:foo ambiguous"), None);
    assert_eq!(
        parse_batch_check_blob_line(&format!("{sha1} tree 42")),
        None
    );
    assert_eq!(parse_batch_check_blob_line("shorthex blob 42"), None);
    assert_eq!(
        parse_batch_check_blob_line("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz blob 42"),
        None
    );
    assert_eq!(
        parse_batch_check_blob_line(&format!("{sha1} blob 42 extra")),
        None
    );
}

#[test]
fn staged_added_file_named_with_blob_and_digits_parses_cleanly() {
    let (dir, ws) = init_configured_repo();

    fs::write(dir.path().join("init.txt"), "hello\n").unwrap();
    commit_whole(&ws, &["init.txt"], "initial");

    let tricky = "new blob 123.txt";
    fs::write(dir.path().join(tricky), "staged line\n").unwrap();
    ws.stage_file(&dir.path().join(tricky)).unwrap();

    let changed = ws.changed_files();
    let entry = changed.iter().find(|e| e.rel_path == tricky).unwrap();
    assert_eq!(entry.status, FileVcsStatus::Added);
    assert!(entry.is_staged);
    assert!(!entry.has_unstaged);
    assert!(entry.head_text.is_empty());
    assert_eq!(entry.working_text, "staged line\n");
    assert!(!entry.hunks.is_empty());
}

const MISSING_GIT_CHILD_ENV: &str = "TEXTCRAG_TEST_VCS_MISSING_GIT";
const BAD_GIT_SPAWN_CHILD_ENV: &str = "TEXTCRAG_TEST_VCS_BAD_GIT_SPAWN";

#[test]
fn missing_git_binary_error_child() {
    if std::env::var_os(MISSING_GIT_CHILD_ENV).is_none() {
        return;
    }

    // Confirm `git` is absent from PATH
    let mut probe_cmd = std::process::Command::new("git");
    probe_cmd.arg("--version");
    crate::git_cli::apply_no_window(&mut probe_cmd);
    let probe = probe_cmd.output();
    assert!(
        matches!(probe, Err(ref e) if e.kind() == std::io::ErrorKind::NotFound),
        "expected git to be absent from PATH in child, got {probe:?}"
    );

    let dir = tempfile::tempdir().unwrap();
    let err = GitWorkspace::init_repo(dir.path()).unwrap_err();
    assert!(
        err.to_string().contains("not found in PATH"),
        "expected missing git error, got: {err}"
    );
}

#[test]
fn bad_git_binary_spawn_error_child() {
    if std::env::var_os(BAD_GIT_SPAWN_CHILD_ENV).is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let err = GitWorkspace::init_repo(dir.path()).unwrap_err();
    assert!(
        err.to_string().contains("Failed invoking git"),
        "expected spawn failure message, got: {err}"
    );
}

#[test]
fn cli_missing_and_spawn_error_paths() {
    let exe = std::env::current_exe().unwrap();

    // Spawn child with PATH excluding `git`
    let empty_path_dir = tempfile::tempdir().unwrap();
    let no_git_path = if cfg!(windows) {
        std::env::var_os("SystemRoot").map_or_else(
            || empty_path_dir.path().as_os_str().to_os_string(),
            |root| PathBuf::from(root).join("System32").into_os_string(),
        )
    } else {
        empty_path_dir.path().as_os_str().to_os_string()
    };

    let mut missing_cmd = std::process::Command::new(&exe);
    crate::git_cli::apply_no_window(&mut missing_cmd);
    let missing_out = missing_cmd
        .env("PATH", &no_git_path)
        .env(MISSING_GIT_CHILD_ENV, "1")
        .arg("--exact")
        .arg("git_repo::tests::discovery_and_status::missing_git_binary_error_child")
        .arg("--nocapture")
        .output()
        .unwrap();
    assert!(
        missing_out.status.success(),
        "missing git child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&missing_out.stdout),
        String::from_utf8_lossy(&missing_out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&missing_out.stdout).contains("1 passed"),
        "expected child test to execute, stdout: {}",
        String::from_utf8_lossy(&missing_out.stdout)
    );

    // Spawn child with a corrupt/non-executable `git` binary in PATH to cover non-NotFound spawn Err
    let bad_bin_dir = tempfile::tempdir().unwrap();
    let fake_git = if cfg!(windows) {
        bad_bin_dir.path().join("git.exe")
    } else {
        bad_bin_dir.path().join("git")
    };
    fs::write(&fake_git, b"not-a-valid-executable").unwrap();
    let mut bad_path = bad_bin_dir.path().as_os_str().to_os_string();
    if cfg!(windows) {
        if let Some(root) = std::env::var_os("SystemRoot") {
            bad_path.push(";");
            bad_path.push(PathBuf::from(root).join("System32"));
        }
    }

    let mut spawn_err_cmd = std::process::Command::new(&exe);
    crate::git_cli::apply_no_window(&mut spawn_err_cmd);
    let spawn_err_out = spawn_err_cmd
        .env("PATH", &bad_path)
        .env(BAD_GIT_SPAWN_CHILD_ENV, "1")
        .arg("--exact")
        .arg("git_repo::tests::discovery_and_status::bad_git_binary_spawn_error_child")
        .arg("--nocapture")
        .output()
        .unwrap();
    assert!(
        spawn_err_out.status.success(),
        "bad git spawn child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&spawn_err_out.stdout),
        String::from_utf8_lossy(&spawn_err_out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&spawn_err_out.stdout).contains("1 passed"),
        "expected child test to execute, stdout: {}",
        String::from_utf8_lossy(&spawn_err_out.stdout)
    );
}

#[test]
fn changed_files_detailed_finds_head_content_for_renamed_file() {
    let (dir, ws) = init_configured_repo();
    let old_f = dir.path().join("old_name.txt");
    let new_f = dir.path().join("new_name.txt");
    let orig = "line1\nline2\nline3\nline4\nline5\nline6\n";
    let edited = "line1\nline2 edited\nline3\nline4\nline5\nline6\n";
    fs::write(&old_f, orig).unwrap();
    commit_whole(&ws, &["old_name.txt"], "add old_name");

    fs::remove_file(&old_f).unwrap();
    fs::write(&new_f, edited).unwrap();
    ws.stage_file(&old_f).unwrap();
    ws.stage_file(&new_f).unwrap();

    let detailed = ws.changed_files();
    let renamed = detailed
        .iter()
        .find(|e| e.rel_path == "new_name.txt")
        .expect("renamed entry must appear");
    assert_eq!(renamed.status, FileVcsStatus::Renamed);
    assert_eq!(renamed.head_text, orig);
    assert_eq!(renamed.working_text, edited);
    assert!(!renamed.hunks.is_empty());
}
