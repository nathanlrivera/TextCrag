use super::{commit_parent_count, commit_whole, hash_blob, head_oid, init_configured_repo};
use crate::git_cli::{run_git_stdout, run_git_text};
use crate::git_graph::LogFilter;
use crate::git_repo::history_and_remote::{format_blame_date_utc, run_git_network};
use crate::git_repo::{FileVcsStatus, GitResetMode, GitWorkspace};
use crate::merge3::{MergeRegionKind, MergeResolution};
use std::collections::HashSet;
use std::fs;

#[test]
fn branches_tags_checkout_rename_delete_and_errors() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("f.txt");
    fs::write(&f, "v1\n").unwrap();
    let c1 = commit_whole(&ws, &["f.txt"], "c1");
    let main_branch = ws.current_branch();

    fs::write(&f, "v2\n").unwrap();
    let c2 = commit_whole(&ws, &["f.txt"], "c2");

    // Create branch from explicit OID without checkout
    ws.create_branch("from-c1", Some(&c1), false).unwrap();
    assert_eq!(ws.current_branch(), main_branch);

    // Create branch from HEAD with checkout
    ws.create_branch("feat", None, true).unwrap();
    assert_eq!(ws.current_branch(), "feat");

    // Error paths: duplicate name, invalid name, invalid from_oid
    assert!(ws.create_branch("feat", None, false).is_err());
    assert!(ws.create_branch("bad..name", None, false).is_err());
    assert!(ws.create_branch("x", Some("not-a-hex"), false).is_err());

    // Rename branch & error on missing branch
    ws.rename_branch("from-c1", "base-c1").unwrap();
    assert!(ws.rename_branch("missing", "y").is_err());

    // list_branches puts HEAD first, then alphabetical
    let branches = ws.list_branches().unwrap();
    assert!(branches[0].is_head);
    assert_eq!(branches[0].name, "feat");
    assert!(branches.iter().any(|b| b.name == "base-c1" && !b.is_remote));

    // Delete current HEAD branch fails; deleting non-HEAD branch succeeds
    assert!(ws.delete_branch("feat").is_err());
    assert!(ws.delete_branch("nonexistent").is_err());
    ws.delete_branch("base-c1").unwrap();

    // Lightweight tag + duplicate/invalid oid errors
    ws.create_tag("v1.0", &c1).unwrap();
    assert!(ws.create_tag("v1.0", &c1).is_err());
    assert!(ws.create_tag("v-bad", "zzzz").is_err());

    // Annotated tag checkout detaches cleanly (regression: peels tag object to commit!)
    run_git_stdout(
        dir.path(),
        ["tag", "-a", "v2.0-ann", "-m", "Release 2.0", &c2],
    )
    .unwrap();
    ws.checkout_branch("v2.0-ann").unwrap();
    assert!(ws.current_branch().starts_with("HEAD@"));
    assert!(ws.checkout_branch("no-such-branch").is_err());

    // checkout_revision detaches to c1
    ws.checkout_revision(&c1).unwrap();
    assert_eq!(ws.current_branch(), format!("HEAD@{}", &c1[..7]));
    assert_eq!(fs::read_to_string(&f).unwrap(), "v1\n");
    assert!(ws.checkout_revision("bad-oid").is_err());

    // Switch back to local branch
    ws.checkout_branch(&main_branch).unwrap();
    assert_eq!(ws.current_branch(), main_branch);
}

#[test]
fn merge_up_to_date_fast_forward_clean_and_conflict_resolution() {
    let (dir, ws) = init_configured_repo();
    let sub = dir.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    let f_shared = sub.join("shared.txt");
    let f_other = dir.path().join("other.txt");
    fs::write(&f_shared, "line1\nline2\nline3\n").unwrap();
    fs::write(&f_other, "o1\n").unwrap();
    commit_whole(&ws, &["sub/shared.txt", "other.txt"], "base");
    let main_branch = ws.current_branch();

    // 1. Up-to-date merge
    ws.create_branch("ff-branch", None, true).unwrap();
    fs::write(&f_other, "o1\no2\n").unwrap();
    commit_whole(&ws, &["other.txt"], "ff commit");
    assert!(ws.merge_branch(&main_branch).unwrap().is_empty());

    // 2. Fast-forward merge on main
    ws.checkout_branch(&main_branch).unwrap();
    assert!(ws.merge_branch("ff-branch").unwrap().is_empty());
    assert_eq!(fs::read_to_string(&f_other).unwrap(), "o1\no2\n");

    // 3. Clean 3-way merge commit (non-conflicting changes on different files)
    ws.create_branch("clean-feat", None, true).unwrap();
    let f_feat = dir.path().join("feat.txt");
    fs::write(&f_feat, "feat\n").unwrap();
    commit_whole(&ws, &["feat.txt"], "add feat.txt");

    ws.checkout_branch(&main_branch).unwrap();
    fs::write(&f_other, "o1\no2\no3\n").unwrap();
    commit_whole(&ws, &["other.txt"], "update other.txt on main");

    let clean_conflicts = ws.merge_branch("clean-feat").unwrap();
    assert!(clean_conflicts.is_empty());
    assert!(f_feat.exists());
    let graph = ws.commit_graph(&LogFilter::default(), 10).unwrap();
    assert_eq!(graph[0].parents.len(), 2);

    // 4. True merge conflict -> load_three_way_conflict -> mark_conflict_resolved -> merge commit
    ws.create_branch("conflict-feat", None, true).unwrap();
    fs::write(&f_shared, "line1\ntheirs_change\nline3\n").unwrap();
    commit_whole(&ws, &["sub/shared.txt"], "theirs edit");

    ws.checkout_branch(&main_branch).unwrap();
    fs::write(&f_shared, "line1\nours_change\nline3\n").unwrap();
    commit_whole(&ws, &["sub/shared.txt"], "ours edit");

    let conflicts = ws.merge_branch("conflict-feat").unwrap();
    assert_eq!(conflicts, vec!["sub/shared.txt".to_string()]);
    assert_eq!(
        ws.file_statuses()
            .get(&crag_core::canonicalize_loose(&f_shared)),
        Some(&FileVcsStatus::Conflicted)
    );

    // Load via Windows backslash path (regression!) directly from Git index stages
    let mut doc = ws.load_three_way_conflict(r"sub\shared.txt").unwrap();
    assert_eq!(doc.unresolved_conflict_count(), 1);
    let cid = doc
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap()
        .id;
    doc.resolve_region(cid, MergeResolution::AcceptedLeftThenRight);
    assert_eq!(doc.unresolved_conflict_count(), 0);

    ws.mark_conflict_resolved(r"sub\shared.txt", &doc.center_result)
        .unwrap();

    // Regression: commit_partial after conflict resolution records BOTH parents & cleans MERGE state!
    let merge_oid = commit_whole(&ws, &["sub/shared.txt"], "Resolve merge conflict");
    assert!(!ws.is_merging());
    assert_eq!(commit_parent_count(dir.path(), &merge_oid), 2);

    // 5. Fallback path of load_three_way_conflict (file with conflict markers, no index conflict)
    let marker_file = dir.path().join("markers.txt");
    fs::write(
        &marker_file,
        "a\n<<<<<<< HEAD\nleft\n=======\nright\n>>>>>>> branch\nb\n",
    )
    .unwrap();
    let fallback_doc = ws.load_three_way_conflict("markers.txt").unwrap();
    assert_eq!(fallback_doc.unresolved_conflict_count(), 1);
    assert!(ws.load_three_way_conflict("does_not_exist.txt").is_err());

    // Error path: merge nonexistent branch
    assert!(ws.merge_branch("no-such-branch").is_err());
}

#[test]
fn mark_conflict_resolved_rejects_case_variant_dot_git_paths() {
    let (dir, ws) = init_configured_repo();
    let git_config_path = dir.path().join(".git").join("config");
    let config_before = fs::read(&git_config_path).unwrap();

    for bad_path in [
        ".git/config",
        ".GIT/config",
        ".Git\\hooks\\pre-commit",
        "nested/.GIT/index",
        "../outside.txt",
        "C:drive_rel.txt",
    ] {
        let err = ws
            .mark_conflict_resolved_bytes_checked(bad_path, b"malicious\n", None)
            .unwrap_err();
        assert!(
            err.to_string().contains("Invalid repository-relative path"),
            "expected path validation error for `{bad_path}`, got: {err}"
        );
    }

    assert_eq!(
        fs::read(&git_config_path).unwrap(),
        config_before,
        ".git/config must remain untouched"
    );
}

#[test]
fn blame_utc_date_formatting_handles_epoch_leap_negative_and_out_of_range() {
    assert_eq!(format_blame_date_utc(0), "1970-01-01");
    assert_eq!(format_blame_date_utc(1_700_000_000), "2023-11-14");
    assert_eq!(format_blame_date_utc(1_709_164_800), "2024-02-29");
    assert_eq!(format_blame_date_utc(951_782_400), "2000-02-29");
    assert_eq!(format_blame_date_utc(-86_400), "1969-12-31");
    assert_eq!(format_blame_date_utc(-1), "1969-12-31");
    assert_eq!(format_blame_date_utc(i64::MIN), "");
    assert_eq!(format_blame_date_utc(i64::MAX), "");
}

#[test]
fn cherry_pick_revert_reset_stash_and_blame() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("code.rs");
    fs::write(&f, "line1\nline2\nline3\n").unwrap();
    let c1 = commit_whole(&ws, &["code.rs"], "first commit");
    let main_branch = ws.current_branch();

    // Side branch adds side.txt so we can cherry-pick it
    ws.create_branch("side", None, true).unwrap();
    let side_f = dir.path().join("side.txt");
    fs::write(&side_f, "from side\n").unwrap();
    let c_side = commit_whole(&ws, &["side.txt"], "add side file");

    // Switch back to main, modify code.rs line2 -> blame has 2 commits & 3 hunks (hits summary_cache!)
    ws.checkout_branch(&main_branch).unwrap();
    fs::write(&f, "line1\nline2_mod\nline3\n").unwrap();
    let c2 = commit_whole(&ws, &["code.rs"], "second commit");

    let blame = ws.blame_file(&f).unwrap();
    assert_eq!(blame.len(), 3);
    assert_eq!(blame[0].summary, "first commit");
    assert_eq!(blame[1].summary, "second commit");
    assert_eq!(blame[2].summary, "first commit");
    for bl in &blame {
        let bytes = bl.date_str.as_bytes();
        assert_eq!(
            bytes.len(),
            10,
            "expected YYYY-MM-DD blame date, got {:?}",
            bl.date_str
        );
        assert!(
            bytes[4] == b'-'
                && bytes[7] == b'-'
                && bytes
                    .iter()
                    .enumerate()
                    .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit()),
            "malformed blame date {:?}",
            bl.date_str
        );
    }
    assert!(ws.blame_file(&dir.path().join("untracked.rs")).is_err());
    let outside = tempfile::tempdir().unwrap();
    assert!(ws.blame_file(&outside.path().join("x.rs")).is_err());

    // Cherry-pick c_side onto main
    ws.cherry_pick_commit(&c_side).unwrap();
    assert_eq!(fs::read_to_string(&side_f).unwrap(), "from side\n");
    assert!(ws.cherry_pick_commit("bad-oid").is_err());

    // Clean working tree before revert test
    ws.reset_to_commit(&c2, GitResetMode::Hard).unwrap();
    assert!(!side_f.exists());

    // Revert c2
    ws.revert_commit(&c2).unwrap();
    assert_eq!(fs::read_to_string(&f).unwrap(), "line1\nline2\nline3\n");
    assert!(ws.revert_commit("bad-oid").is_err());

    // Reset Soft, Mixed, Hard + error
    ws.reset_to_commit(&c2, GitResetMode::Hard).unwrap();
    ws.reset_to_commit(&c1, GitResetMode::Soft).unwrap();
    assert_eq!(ws.head_commit_info().unwrap().1, "first commit");
    ws.reset_to_commit(&c2, GitResetMode::Hard).unwrap();
    ws.reset_to_commit(&c1, GitResetMode::Mixed).unwrap();
    assert_eq!(fs::read_to_string(&f).unwrap(), "line1\nline2_mod\nline3\n");
    ws.reset_to_commit(&c2, GitResetMode::Hard).unwrap();
    assert!(ws.reset_to_commit("bad-oid", GitResetMode::Hard).is_err());

    // Stash save (2 stashes), list, drop, pop, and error paths
    assert!(ws.stash_save("clean fails").is_err());
    fs::write(&f, "wip1\n").unwrap();
    ws.stash_save("first wip").unwrap();
    fs::write(&f, "wip2\n").unwrap();
    ws.stash_save("second wip").unwrap();

    let stashes = ws.stash_list().unwrap();
    assert_eq!(stashes.len(), 2);
    assert!(stashes[0].message.contains("second wip"));
    assert!(stashes[1].message.contains("first wip"));

    // Drop top stash (wip2), pop remaining stash (wip1)
    ws.stash_drop(0).unwrap();
    assert_eq!(ws.stash_list().unwrap().len(), 1);
    ws.stash_pop(0).unwrap();
    assert_eq!(fs::read_to_string(&f).unwrap(), "wip1\n");
    assert!(ws.stash_list().unwrap().is_empty());

    // Out-of-range stash drop/pop errors
    assert!(ws.stash_drop(5).is_err());
    assert!(ws.stash_pop(5).is_err());
}

#[test]
fn local_bare_remote_push_fetch_pull_rebase_and_outgoing_commits() {
    let bare_dir = tempfile::tempdir().unwrap();
    run_git_stdout(bare_dir.path(), ["init", "--bare"]).unwrap();
    let bare_url = bare_dir.path().to_string_lossy().to_string();

    // Repo A: initialize, make initial commit, check network commands with no remote
    let (dir_a, ws_a) = init_configured_repo();
    let fa = dir_a.path().join("a.txt");
    fs::write(&fa, "v1\n").unwrap();
    let c1 = commit_whole(&ws_a, &["a.txt"], "initial commit");
    let branch = ws_a.current_branch();

    // No upstream yet -> outgoing_commits lists all local commits
    assert_eq!(ws_a.outgoing_commits().unwrap().len(), 1);
    // With no remote configured: fetch succeeds (empty output), push/pull return Err
    assert!(ws_a.fetch().is_ok());
    assert!(ws_a.push().is_err());
    assert!(ws_a.pull(false).is_err());
    assert!(ws_a.pull(true).is_err());
    // Direct run_git_network Ok path with non-empty stdout
    let rev_out = run_git_network(dir_a.path(), &["rev-parse", "--short", "HEAD"]).unwrap();
    assert!(!rev_out.trim().is_empty());

    // Detached HEAD -> outgoing_commits returns Err
    ws_a.checkout_revision(&c1).unwrap();
    assert!(ws_a.outgoing_commits().is_err());
    ws_a.checkout_branch(&branch).unwrap();

    // Helper: Windows AppContainer sandboxes can block MSYS2 sh.exe used by git-for-windows
    // local transport (`NtCreateDirectoryObject`).
    let is_msys_sandbox_block = |msg: &str| {
        msg.contains("NtCreateDirectoryObject")
            || (cfg!(windows)
                && bare_dir.path().is_dir()
                && msg.contains("Could not read from remote repository"))
    };

    // Wire Repo A to local bare remote via git CLI
    let upstream_name = format!("origin/{branch}");
    run_git_stdout(dir_a.path(), ["remote", "add", "origin", &bare_url]).unwrap();
    match ws_a.push() {
        Err(ref e) if is_msys_sandbox_block(&e.to_string()) => {
            // Skip local-transport steps only if MSYS2 sh.exe is blocked by AppContainer sandbox.
            return;
        }
        Ok(_) | Err(_) => {
            // `push` before setting upstream fails unless `-u` / refspec is used on first push.
        }
    }
    if let Err(e) = run_git_stdout(
        dir_a.path(),
        ["push", "-u", "origin", &format!("refs/heads/{branch}")],
    ) {
        if is_msys_sandbox_block(&e.to_string()) {
            return;
        }
        panic!("unexpected initial git push -u failure: {e}");
    }
    assert!(ws_a.outgoing_commits().unwrap().is_empty());

    // Clone bare remote into Repo B
    let dir_b = tempfile::tempdir().unwrap();
    run_git_stdout(
        bare_dir.path(),
        [
            "clone",
            "-c",
            "core.autocrlf=false",
            &bare_url,
            &dir_b.path().to_string_lossy(),
        ],
    )
    .unwrap();
    let ws_b = GitWorkspace::discover(dir_b.path()).unwrap();
    ws_b.set_local_test_identity("Crag Peer", "peer@textcrag.local")
        .unwrap();
    ws_b.checkout_branch(&branch).unwrap();
    run_git_stdout(
        dir_b.path(),
        ["branch", "--set-upstream-to", &upstream_name, &branch],
    )
    .unwrap();

    // Repo A commits v2 -> outgoing_commits == 1 -> push to bare remote
    fs::write(&fa, "v1\nv2\n").unwrap();
    commit_whole(&ws_a, &["a.txt"], "commit v2");
    let outgoing_a = ws_a.outgoing_commits().unwrap();
    assert_eq!(outgoing_a.len(), 1);
    assert_eq!(outgoing_a[0].summary, "commit v2");

    ws_a.push().unwrap();
    assert!(ws_a.outgoing_commits().unwrap().is_empty());

    // Repo B fetches -> list_branches shows remote branch & behind == 1
    ws_b.fetch().unwrap();
    let branches_b = ws_b.list_branches().unwrap();
    let head_b = branches_b.iter().find(|b| b.is_head).unwrap();
    assert_eq!(head_b.behind, 1);
    assert_eq!(head_b.ahead, 0);
    assert_eq!(head_b.upstream.as_deref(), Some(upstream_name.as_str()));
    assert!(branches_b.iter().any(|b| b.is_remote));

    // Repo B pulls (merge mode) -> receives v2
    ws_b.pull(false).unwrap();
    assert_eq!(
        fs::read_to_string(dir_b.path().join("a.txt")).unwrap(),
        "v1\nv2\n"
    );

    // Diverge: Repo A pushes v3, Repo B makes non-conflicting local commit on b.txt
    fs::write(&fa, "v1\nv2\nv3\n").unwrap();
    commit_whole(&ws_a, &["a.txt"], "commit v3");
    ws_a.push().unwrap();

    let fb = dir_b.path().join("b.txt");
    fs::write(&fb, "peer work\n").unwrap();
    commit_whole(&ws_b, &["b.txt"], "peer local commit");

    ws_b.fetch().unwrap();
    let branches_div = ws_b.list_branches().unwrap();
    let head_div = branches_div.iter().find(|b| b.is_head).unwrap();
    assert_eq!(head_div.ahead, 1);
    assert_eq!(head_div.behind, 1);
    assert_eq!(ws_b.outgoing_commits().unwrap().len(), 1);

    // Repo B pulls with --rebase
    ws_b.pull(true).unwrap();
    assert_eq!(
        fs::read_to_string(dir_b.path().join("a.txt")).unwrap(),
        "v1\nv2\nv3\n"
    );
    assert_eq!(fs::read_to_string(&fb).unwrap(), "peer work\n");
    ws_b.push().unwrap();
    assert!(ws_b.outgoing_commits().unwrap().is_empty());
}

#[test]
fn branch_checkout_merge_cherrypick_revert_reset_error_branches() {
    // create_branch on unborn repo returns Err
    let (_unborn_dir, unborn_ws) = init_configured_repo();
    assert!(unborn_ws.create_branch("b", None, false).is_err());

    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("shared.txt");
    fs::write(&f, "base\n").unwrap();
    let c1 = commit_whole(&ws, &["shared.txt"], "base");
    let main_branch = ws.current_branch();

    // rename_branch to invalid name fails
    assert!(ws.rename_branch(&main_branch, "bad..name").is_err());

    // Create feature branch modifying shared.txt
    ws.create_branch("feat", None, true).unwrap();
    fs::write(&f, "feat_v2\n").unwrap();
    commit_whole(&ws, &["shared.txt"], "feat edit");

    // Switch to main and make a dirty modification -> checkout_branch and fast-forward merge fail
    ws.checkout_branch(&main_branch).unwrap();
    fs::write(&f, "dirty_uncommitted\n").unwrap();
    assert!(ws.checkout_branch("feat").is_err());
    assert!(ws.merge_branch("feat").is_err());
    // Restore clean working tree
    ws.reset_to_commit(&c1, GitResetMode::Hard).unwrap();

    // Fast-forward merge fails if branch ref lock exists
    let ref_lock = dir
        .path()
        .join(".git")
        .join("refs")
        .join("heads")
        .join(format!("{main_branch}.lock"));
    fs::write(&ref_lock, "").unwrap();
    assert!(ws.merge_branch("feat").is_err());
    fs::remove_file(&ref_lock).unwrap();
    ws.reset_to_commit(&c1, GitResetMode::Hard).unwrap();

    // Non-commit object OIDs: checkout_branch(&tree_oid), checkout_revision(&blob_oid),
    // reset_to_commit(&blob_oid), merge_branch("bad-blob-ref")
    let tree_hex = run_git_text(dir.path(), ["rev-parse", &format!("{c1}^{{tree}}")])
        .unwrap()
        .trim()
        .to_string();
    let blob_hex = hash_blob(dir.path(), b"plain blob");
    fs::write(
        dir.path()
            .join(".git")
            .join("refs")
            .join("heads")
            .join("bad-blob-ref"),
        format!("{blob_hex}\n"),
    )
    .unwrap();
    assert!(ws.checkout_branch(&tree_hex).is_err());
    assert!(ws.checkout_revision(&blob_hex).is_err());
    assert!(ws.reset_to_commit(&blob_hex, GitResetMode::Soft).is_err());
    assert!(ws.merge_branch("bad-blob-ref").is_err());

    // Diverge main on a separate file so 3-way merge is triggered
    let other = dir.path().join("other.txt");
    fs::write(&other, "main_other\n").unwrap();
    let c_main = commit_whole(&ws, &["other.txt"], "main other");

    // Dirty working tree on shared.txt causes 3-way merge to fail
    fs::write(&f, "dirty_blocks_merge\n").unwrap();
    assert!(ws.merge_branch("feat").is_err());
    ws.reset_to_commit(&c_main, GitResetMode::Hard).unwrap();

    // Locked ref during clean 3-way merge causes merge commit creation to fail
    fs::write(&ref_lock, "").unwrap();
    assert!(ws.merge_branch("feat").is_err());
    fs::remove_file(&ref_lock).unwrap();
    let _ = fs::remove_file(dir.path().join(".git").join("MERGE_HEAD"));
    let _ = fs::remove_file(dir.path().join(".git").join("MERGE_MSG"));
    ws.reset_to_commit(&c_main, GitResetMode::Hard).unwrap();

    // Clean 3-way merge produces a 2-parent merge commit; cherry-pick & revert fail on merge commit
    assert!(ws.merge_branch("feat").unwrap().is_empty());
    let merge_oid = head_oid(dir.path());
    assert!(ws.cherry_pick_commit(&merge_oid).is_err());
    assert!(ws.revert_commit(&merge_oid).is_err());

    // Active conflict on shared.txt while loading a DIFFERENT file exercises non-matching
    // conflict loop iteration in load_three_way_conflict + mark_conflict_resolved error path
    ws.create_branch("conf-b", None, true).unwrap();
    fs::write(&f, "theirs_line\n").unwrap();
    commit_whole(&ws, &["shared.txt"], "theirs");
    ws.checkout_branch(&main_branch).unwrap();
    fs::write(&f, "ours_line\n").unwrap();
    commit_whole(&ws, &["shared.txt"], "ours");
    assert_eq!(
        ws.merge_branch("conf-b").unwrap(),
        vec!["shared.txt".to_string()]
    );

    let marker_f = dir.path().join("other_markers.txt");
    fs::write(&marker_f, "<<<<<<< HEAD\na\n=======\nb\n>>>>>>> x\n").unwrap();
    let other_doc = ws.load_three_way_conflict("other_markers.txt").unwrap();
    assert_eq!(other_doc.unresolved_conflict_count(), 1);
    assert!(ws.mark_conflict_resolved(".git/crag_dummy", "x").is_err());
}

#[test]
fn git_stage_hunk_merge_win1252_rename_and_blame_regressions() {
    let (dir, ws) = init_configured_repo();

    // Bug 03: Stage Hunk & Unstage Hunk preserve unrelated edits present only in .git/index
    let f = dir.path().join("hunks.txt");
    fs::write(&f, "a\nb\nc\nd\ne\n").unwrap();
    commit_whole(&ws, &["hunks.txt"], "base hunks");
    // Stage an index-only edit on line 0
    fs::write(&f, "A_INDEX_ONLY\nb\nc\nd\ne\n").unwrap();
    ws.stage_file(&f).unwrap();
    // Revert line 0 in working tree and edit line 4
    let wt_text = "a\nb\nc\nd\nE_WORK\n";
    fs::write(&f, wt_text).unwrap();
    let entry = ws
        .changed_files()
        .into_iter()
        .find(|e| e.rel_path == "hunks.txt")
        .unwrap();
    let h_id = entry.hunks[0].id;
    ws.stage_hunk(&f, wt_text, h_id).unwrap();
    assert_eq!(
        ws.index_file_content(&f).as_deref(),
        Some("A_INDEX_ONLY\nb\nc\nd\nE_WORK\n"),
        "stage_hunk must preserve index-only line 0 edit"
    );
    ws.unstage_hunk(&f, wt_text, h_id).unwrap();
    assert_eq!(
        ws.index_file_content(&f).as_deref(),
        Some("A_INDEX_ONLY\nb\nc\nd\ne\n"),
        "unstage_hunk must preserve index-only line 0 edit"
    );
    ws.unstage_file(&f).unwrap();
    fs::write(&f, "a\nb\nc\nd\ne\n").unwrap();

    // Bug 24: Windows-1252 commit diff decodes distinct bytes instead of U+FFFD "No differences"
    let w_file = dir.path().join("cp1252.txt");
    fs::write(&w_file, b"price: \x80\n").unwrap(); // € in Windows-1252
    commit_whole(&ws, &["cp1252.txt"], "win1252 euro");
    fs::write(&w_file, b"price: \xE9\n").unwrap(); // é in Windows-1252
    let w_oid = commit_whole(&ws, &["cp1252.txt"], "win1252 e-acute");
    let (old_w, new_w) = ws.commit_file_diff(&w_oid, "cp1252.txt").unwrap();
    assert_eq!(old_w, "price: €\n");
    assert_eq!(new_w, "price: é\n");
    assert_ne!(old_w, new_w);

    // Bug 25: Byte-identical rename reports old_path and equal old_text == new_text
    let old_ren = dir.path().join("before.txt");
    let new_ren = dir.path().join("after.txt");
    fs::write(&old_ren, "same body\nline 2\n").unwrap();
    commit_whole(&ws, &["before.txt"], "add before.txt");
    fs::rename(&old_ren, &new_ren).unwrap();
    let ren_oid = commit_whole(&ws, &["before.txt", "after.txt"], "rename file");
    let ren_diff = ws.commit_file_diff_details(&ren_oid, "after.txt").unwrap();
    assert_eq!(ren_diff.status, FileVcsStatus::Renamed);
    assert_eq!(ren_diff.old_path.as_deref(), Some("before.txt"));
    assert_eq!(ren_diff.old_text, "same body\nline 2\n");
    assert_eq!(ren_diff.new_text, "same body\nline 2\n");

    // Bug 26: Git Blame projects HEAD blame onto modified working tree lines
    let blame_f = dir.path().join("blame.txt");
    fs::write(&blame_f, "committed1\ncommitted2\n").unwrap();
    commit_whole(&ws, &["blame.txt"], "blame base");
    let blame_lines = ws
        .blame_file_with_text(&blame_f, "inserted_top\ncommitted1\nedited2\n")
        .unwrap();
    assert_eq!(blame_lines.len(), 3);
    assert_eq!(blame_lines[0].author, "Not Committed Yet");
    assert!(blame_lines[0].oid.is_empty());
    assert_eq!(blame_lines[1].author, "Crag Tester");
    assert!(!blame_lines[1].oid.is_empty());
    assert_eq!(blame_lines[1].line_1based, 2);
    assert_eq!(blame_lines[2].author, "Not Committed Yet");
    assert!(blame_lines[2].oid.is_empty());

    // Bug 04 & Bug 23: Windows-1252 merge preserves encoding AND committing a resolved merge with
    // empty staged diff (choosing ours) succeeds with 2 parents!
    let main_br = ws.current_branch();
    let m_file = dir.path().join("merge1252.txt");
    fs::write(&m_file, b"caf\xE9 base\n").unwrap();
    commit_whole(&ws, &["merge1252.txt"], "base 1252");

    ws.create_branch("other1252", None, true).unwrap();
    fs::write(&m_file, b"caf\xE9 \x80 theirs\n").unwrap();
    commit_whole(&ws, &["merge1252.txt"], "theirs 1252");

    ws.checkout_branch(&main_br).unwrap();
    fs::write(&m_file, b"caf\xE9 \x80 ours\n").unwrap();
    commit_whole(&ws, &["merge1252.txt"], "ours 1252");

    let conflicts = ws.merge_branch("other1252").unwrap();
    assert_eq!(conflicts, vec!["merge1252.txt".to_string()]);
    assert!(ws.is_merging());
    assert!(ws.has_unresolved_conflicts());

    let doc = ws.load_three_way_conflict("merge1252.txt").unwrap();
    assert_eq!(doc.encoding, crag_core::FileEncoding::Windows1252);
    assert_eq!(doc.left_ours, "café € ours\n");
    assert_eq!(doc.right_theirs, "café € theirs\n");
    // Choose ours -> matches HEAD byte-for-byte (empty staged diff!)
    let bytes = doc.encode_resolved(&doc.left_ours);
    assert_eq!(bytes, b"caf\xE9 \x80 ours\n");
    ws.mark_conflict_resolved_bytes("merge1252.txt", &bytes)
        .unwrap();
    assert!(ws.is_merging());
    assert!(!ws.has_unresolved_conflicts());
    assert_eq!(fs::read(&m_file).unwrap(), b"caf\xE9 \x80 ours\n");

    // Empty selections commit must succeed during merge!
    let merge_oid = ws
        .commit_selected(&[], &HashSet::new(), "Merge other1252 keeping ours", false)
        .unwrap();
    assert!(!ws.is_merging());
    assert_eq!(commit_parent_count(dir.path(), &merge_oid), 2);
}

#[test]
fn stash_drop_by_oid_targets_confirmed_stash_after_concurrent_push() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("file.txt");
    fs::write(&f, "base\n").unwrap();
    commit_whole(&ws, &["file.txt"], "base");

    // Stash A (originally stash@{0})
    fs::write(&f, "change A\n").unwrap();
    let oid_a = ws.stash_save("stash-A").unwrap();

    // Another process pushes Stash B (shifts A to stash@{1}, B becomes stash@{0})
    fs::write(&f, "change B\n").unwrap();
    let oid_b = ws.stash_save("stash-B").unwrap();

    let before = ws.stash_list().unwrap();
    assert_eq!(before.len(), 2);
    assert_eq!(before[0].oid, oid_b);
    assert_eq!(before[1].oid, oid_a);

    // Drop by confirmed OID A must remove stash-A and keep stash-B intact
    ws.stash_drop_by_oid(&oid_a).unwrap();
    let after = ws.stash_list().unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].oid, oid_b);
    assert!(after[0].message.contains("stash-B"));

    // Attempting to drop the already-gone OID A again must fail without dropping stash-B
    assert!(ws.stash_drop_by_oid(&oid_a).is_err());
    let still = ws.stash_list().unwrap();
    assert_eq!(still.len(), 1);
    assert_eq!(still[0].oid, oid_b);
}

#[test]
fn checkout_branch_handles_dash_prefixed_names_safely_and_switches_local() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("file.txt");
    fs::write(&f, "initial\n").unwrap();
    commit_whole(&ws, &["file.txt"], "init");

    let main_branch = ws.current_branch();
    ws.create_branch("feature-x", None, true).unwrap();
    assert_eq!(ws.current_branch(), "feature-x");
    ws.checkout_branch(&main_branch).unwrap();
    assert_eq!(ws.current_branch(), main_branch);
    ws.checkout_branch("feature-x").unwrap();
    assert_eq!(ws.current_branch(), "feature-x");

    // Option-like branch name must not pass `--force` flag to `git checkout` or mutate dirty worktree.
    fs::write(&f, "dirty local work\n").unwrap();
    assert!(ws.checkout_branch("--force").is_err());
    assert_eq!(fs::read_to_string(&f).unwrap(), "dirty local work\n");
}

#[test]
fn stash_pop_by_oid_handles_non_ascii_invalid_oid_without_panicking() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("file.txt");
    fs::write(&f, "initial\n").unwrap();
    commit_whole(&ws, &["file.txt"], "init");

    assert!(ws.stash_pop_by_oid("🦀🔥invalid_oid").is_err());
}
