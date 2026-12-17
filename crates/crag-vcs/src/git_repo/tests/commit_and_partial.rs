use super::{commit_parent_count, commit_whole, hash_blob, head_oid, init_configured_repo};
use crate::error::VcsError;
use crate::git_cli::{resolve_git_dir, run_git_stdout, run_git_text};
use crate::git_repo::plumbing::{
    read_raw_head_blob, read_raw_index_blob, set_before_amend_cas_publish_hook,
    set_before_amend_spawn_hook, set_before_live_index_publish_hook,
};
use crate::git_repo::{FileVcsStatus, GitWorkspace, PartialCommitFile};
use std::collections::HashSet;
use std::fs;

#[test]
fn partial_commit_crlf_preservation_deletions_and_commit_diffs() {
    let (dir, ws) = init_configured_repo();
    let sub = dir.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    let nested = sub.join("crlf.txt");
    fs::write(&nested, "one\r\ntwo\r\nthree\r\nfour\r\n").unwrap();

    let c1 = commit_whole(&ws, &["sub/crlf.txt"], "Initial CRLF");

    // Directory path in HEAD is a Tree object, not a Blob -> head_file_content & read_raw_head_blob return None
    assert!(ws.head_file_content(&sub).is_none());
    assert!(read_raw_head_blob(dir.path(), "sub").is_none());

    // Partial hunk commit on a non-UTF-8 binary file returns Err
    let bin_f = dir.path().join("bad_utf8.bin");
    fs::write(&bin_f, [0xFF_u8, 0xFE, 0x00, 0x80]).unwrap();
    assert!(ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "bad_utf8.bin".into(),
                selected_hunks: Some(HashSet::new()),
            }],
            "Should fail reading non-utf8 for partial hunks",
            false,
        )
        .is_err());
    fs::remove_file(&bin_f).unwrap();

    // Partial hunk commit on CRLF file preserves CRLF bytes when core.autocrlf = false
    fs::write(&nested, "ONE\r\ntwo\r\nthree\r\nFOUR\r\n").unwrap();
    let changed = ws.changed_files();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].hunks.len(), 2);
    let mut first_hunk = HashSet::new();
    first_hunk.insert(changed[0].hunks[0].id);
    let c2 = ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: r"sub\crlf.txt".to_string(),
                selected_hunks: Some(first_hunk),
            }],
            "Partial CRLF hunk 1",
            false,
        )
        .unwrap();

    // Raw blob in HEAD must have CRLF preserved
    let raw_blob = read_raw_head_blob(dir.path(), r"sub\crlf.txt").unwrap();
    assert_eq!(raw_blob, b"ONE\r\ntwo\r\nthree\r\nfour\r\n");

    // Partial hunk commit on a brand-new untracked CRLF file (raw_head == None)
    let new_f = dir.path().join("new_crlf.txt");
    fs::write(&new_f, "alpha\r\nbeta\r\n").unwrap();
    let changed2 = ws.changed_files();
    let new_entry = changed2
        .iter()
        .find(|e| e.rel_path == "new_crlf.txt")
        .unwrap();
    let new_hunks: HashSet<usize> = new_entry.hunks.iter().map(|h| h.id).collect();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "new_crlf.txt".into(),
            selected_hunks: Some(new_hunks),
        }],
        "Partial untracked CRLF",
        false,
    )
    .unwrap();
    assert_eq!(
        read_raw_head_blob(dir.path(), "new_crlf.txt").unwrap(),
        b"alpha\r\nbeta\r\n"
    );

    // Delete sub/crlf.txt from disk
    fs::remove_file(&nested).unwrap();
    // Regression: selected_hunks = Some(empty) on a deleted file stages nothing and keeps HEAD version
    assert!(ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "sub/crlf.txt".into(),
                selected_hunks: Some(HashSet::new()),
            }],
            "Keep deleted file when 0 hunks checked",
            false,
        )
        .is_err());
    assert!(ws.head_file_content(&nested).is_some());

    // Now commit deletion with selected_hunks: None
    let c_del = commit_whole(&ws, &["sub/crlf.txt"], "Delete sub/crlf.txt");
    assert!(ws.head_file_content(&nested).is_none());

    // commit_changed_files and commit_file_diff across Added / Modified / Deleted
    let files_c1 = ws.commit_changed_files(&c1).unwrap();
    assert_eq!(
        files_c1,
        vec![("sub/crlf.txt".to_string(), FileVcsStatus::Added)]
    );
    let (old1, new1) = ws.commit_file_diff(&c1, r"sub\crlf.txt").unwrap();
    assert_eq!(old1, "");
    assert!(new1.contains("one\ntwo"));

    let files_c2 = ws.commit_changed_files(&c2).unwrap();
    assert_eq!(
        files_c2,
        vec![("sub/crlf.txt".to_string(), FileVcsStatus::Modified)]
    );
    let (old2, new2) = ws.commit_file_diff(&c2, "sub/crlf.txt").unwrap();
    assert!(old2.contains("one"));
    assert!(new2.contains("ONE"));

    let files_del = ws.commit_changed_files(&c_del).unwrap();
    assert_eq!(
        files_del,
        vec![("sub/crlf.txt".to_string(), FileVcsStatus::Deleted)]
    );
    let (old_d, new_d) = ws.commit_file_diff(&c_del, "sub/crlf.txt").unwrap();
    assert!(old_d.contains("ONE"));
    assert_eq!(new_d, "");

    // Error paths for invalid OIDs
    assert!(ws.commit_changed_files("not-an-oid").is_err());
    assert!(ws.commit_file_diff("not-an-oid", "sub/crlf.txt").is_err());
}

#[test]
fn commit_partial_autocrlf_true_invalid_paths_locks_and_rename_detection() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("orig.rs");
    fs::write(&f, "line1\r\nline2\r\nline3\r\n").unwrap();
    commit_whole(&ws, &["orig.rs"], "initial");
    let main_branch = ws.current_branch();

    // 1. core.autocrlf = true skips CRLF re-conversion during partial hunk commit
    run_git_stdout(dir.path(), ["config", "--local", "core.autocrlf", "true"]).unwrap();
    fs::write(&f, "LINE1\r\nline2\r\nline3\r\n").unwrap();
    let changed = ws.changed_files();
    let mut hset = HashSet::new();
    hset.insert(changed[0].hunks[0].id);
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "orig.rs".into(),
            selected_hunks: Some(hset),
        }],
        "partial with autocrlf=true",
        false,
    )
    .unwrap();
    run_git_stdout(dir.path(), ["config", "--local", "core.autocrlf", "false"]).unwrap();

    // 2. Illegal index path `.git/HEAD` fails both whole-file add and partial cacheinfo
    assert!(ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: ".git/HEAD".into(),
                selected_hunks: None,
            }],
            "bad add_path",
            false,
        )
        .is_err());
    assert!(ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: ".git/HEAD".into(),
                selected_hunks: Some(HashSet::new()),
            }],
            "bad cacheinfo",
            false,
        )
        .is_err());

    // 3. Locked branch ref causes amend and commit to return Err cleanly
    let ref_lock = dir
        .path()
        .join(".git")
        .join("refs")
        .join("heads")
        .join(format!("{main_branch}.lock"));
    fs::write(&ref_lock, "").unwrap();
    assert!(ws.commit_partial(&[], "locked amend", true).is_err());
    fs::write(&f, "LINE1_MOD\r\nline2\r\nline3\r\n").unwrap();
    assert!(ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "orig.rs".into(),
                selected_hunks: None,
            }],
            "locked commit",
            false,
        )
        .is_err());
    fs::remove_file(&ref_lock).unwrap();

    // 4. MERGE_HEAD containing a corrupt non-commit (blob) OID is rejected cleanly by git commit
    let blob_oid = hash_blob(dir.path(), b"not a commit");
    fs::write(
        dir.path().join(".git").join("MERGE_HEAD"),
        format!("{blob_oid}\n"),
    )
    .unwrap();
    assert!(ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "orig.rs".into(),
                selected_hunks: None,
            }],
            "commit with corrupt MERGE_HEAD",
            false,
        )
        .is_err());
    let _ = fs::remove_file(dir.path().join(".git").join("MERGE_HEAD"));
    commit_whole(&ws, &["orig.rs"], "clean commit after clearing MERGE_HEAD");

    // 5. Rename file and verify commit_changed_files reports FileVcsStatus::Renamed!
    let renamed = dir.path().join("renamed.rs");
    fs::rename(&f, &renamed).unwrap();
    let c_ren = commit_whole(&ws, &["orig.rs", "renamed.rs"], "rename orig to renamed");
    let ren_files = ws.commit_changed_files(&c_ren).unwrap();
    assert_eq!(
        ren_files,
        vec![("renamed.rs".to_string(), FileVcsStatus::Renamed)]
    );
}

#[test]
fn commit_amend_merge_and_cherry_pick_via_git_cli() {
    let (dir, ws) = init_configured_repo();
    let amend_unborn = ws
        .commit_partial(&[], "cannot amend unborn", true)
        .unwrap_err();
    assert!(amend_unborn.to_string().contains("No previous commit"));

    let f = dir.path().join("shared.txt");
    fs::write(&f, "line1\nline2\nline3\n").unwrap();
    let c1 = commit_whole(&ws, &["shared.txt"], "cli initial");
    let main_branch = ws.current_branch();
    assert_eq!(ws.head_commit_info().unwrap().1, "cli initial");

    fs::write(&f, "line1\nline2_v2\nline3\n").unwrap();
    let c2 = commit_whole(&ws, &["shared.txt"], "cli second");
    assert_ne!(c1, c2);

    // Amend updates message & tree while preserving single parent
    fs::write(&f, "line1\nline2_amended\nline3\n").unwrap();
    let c2_amended = ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "shared.txt".into(),
                selected_hunks: None,
            }],
            "cli amended",
            true,
        )
        .unwrap();
    assert_ne!(c2_amended, c2);
    assert_eq!(ws.head_commit_info().unwrap().1, "cli amended");
    assert_eq!(commit_parent_count(dir.path(), &c2_amended), 1);

    // Merge conflict resolution commit records both parents & cleans MERGE state
    ws.create_branch("feat-merge", None, true).unwrap();
    fs::write(&f, "line1\ntheirs\nline3\n").unwrap();
    commit_whole(&ws, &["shared.txt"], "theirs change");

    ws.checkout_branch(&main_branch).unwrap();
    fs::write(&f, "line1\nours\nline3\n").unwrap();
    commit_whole(&ws, &["shared.txt"], "ours change");

    let conflicts = ws.merge_branch("feat-merge").unwrap();
    assert_eq!(conflicts, vec!["shared.txt".to_string()]);
    assert!(ws
        .changed_files()
        .iter()
        .any(|c| c.rel_path == "shared.txt" && c.status == FileVcsStatus::Conflicted));
    ws.mark_conflict_resolved("shared.txt", "line1\nours+theirs\nline3\n")
        .unwrap();
    let merge_oid = commit_whole(&ws, &["shared.txt"], "cli merge commit");
    assert!(!ws.is_merging());
    assert_eq!(commit_parent_count(dir.path(), &merge_oid), 2);

    // Cherry-pick stages changes without committing, then commit_whole finishes cleanly
    ws.create_branch("side-cp", None, true).unwrap();
    let side_f = dir.path().join("cp.txt");
    fs::write(&side_f, "cherry picked\n").unwrap();
    let c_cp = commit_whole(&ws, &["cp.txt"], "side cp commit");

    ws.checkout_branch(&main_branch).unwrap();
    ws.cherry_pick_commit(&c_cp).unwrap();
    assert_eq!(fs::read_to_string(&side_f).unwrap(), "cherry picked\n");
    commit_whole(&ws, &["cp.txt"], "cli finish cherry-pick");
    assert!(ws.changed_files().is_empty());
}

#[test]
fn merge_completion_rejects_partial_selection_and_commits_full_resolved_tree() {
    let (dir, ws) = init_configured_repo();
    let f_shared = dir.path().join("shared.txt");
    let f_incoming = dir.path().join("incoming.txt");
    fs::write(&f_shared, "line1\nbase\nline3\n").unwrap();
    commit_whole(&ws, &["shared.txt"], "base commit");
    let main_br = ws.current_branch();

    ws.create_branch("feature-merge", None, true).unwrap();
    fs::write(&f_shared, "line1\ntheirs\nline3\n").unwrap();
    fs::write(&f_incoming, "incoming content\n").unwrap();
    commit_whole(&ws, &["shared.txt", "incoming.txt"], "feature changes");

    ws.checkout_branch(&main_br).unwrap();
    fs::write(&f_shared, "line1\nours\nline3\n").unwrap();
    commit_whole(&ws, &["shared.txt"], "ours edit");

    let conflicts = ws.merge_branch("feature-merge").unwrap();
    assert_eq!(conflicts, vec!["shared.txt".to_string()]);
    assert!(ws.is_merging());
    assert!(f_incoming.exists());

    ws.mark_conflict_resolved("shared.txt", "line1\nours+theirs\nline3\n")
        .unwrap();
    assert!(!ws.has_unresolved_conflicts());

    // Omitting incoming.txt (partial file selection) must be rejected by backend
    let partial_omit = ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "shared.txt".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "Reject partial merge",
        false,
    );
    assert!(partial_omit.is_err());
    assert!(ws.is_merging());

    // Partial hunk selection must also be rejected
    let partial_hunk = ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "shared.txt".into(),
            selected_hunks: Some(HashSet::from([0])),
        }],
        &HashSet::new(),
        "Reject partial hunk merge",
        false,
    );
    assert!(partial_hunk.is_err());
    assert!(ws.is_merging());

    // Finalizing merge commits full resolved index
    let merge_oid = ws
        .commit_selected(&[], &HashSet::new(), "Finish full merge", false)
        .unwrap();
    assert!(!ws.is_merging());

    assert_eq!(commit_parent_count(dir.path(), &merge_oid), 2);
    let shared_blob = run_git_stdout(
        dir.path(),
        ["cat-file", "blob", &format!("{merge_oid}:shared.txt")],
    )
    .unwrap();
    assert_eq!(shared_blob, b"line1\nours+theirs\nline3\n");
    let incoming_blob = run_git_stdout(
        dir.path(),
        ["cat-file", "blob", &format!("{merge_oid}:incoming.txt")],
    )
    .unwrap();
    assert_eq!(incoming_blob, b"incoming content\n");

    // Verify index matches committed tree cleanly (0 pending statuses)
    assert!(ws.changed_files().is_empty());

    // Verify partial selection still works normally for ordinary commits
    fs::write(&f_shared, "line1\nours+theirs\nline3\nextra\n").unwrap();
    fs::write(&f_incoming, "incoming updated\n").unwrap();
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "incoming.txt".into(),
            selected_hunks: None,
        }],
        "Ordinary partial commit",
        false,
    )
    .unwrap();
    let remaining = ws.changed_files();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].rel_path, "shared.txt");
}

#[test]
fn partial_commit_preserves_index_on_failure_unchecked_renames_and_literal_pathspecs() {
    let (dir, ws) = init_configured_repo();
    let f_un = dir.path().join("unchecked.txt");
    let f_rel = dir.path().join("unrelated.txt");
    let f_old = dir.path().join("old_name.txt");
    let f_br = dir.path().join("[a].txt");
    let f_pl = dir.path().join("a.txt");
    let f_ign = dir.path().join("ignored.txt");

    fs::write(&f_un, "head_u\n").unwrap();
    fs::write(&f_rel, "rel_v0\n").unwrap();
    fs::write(&f_old, "rename body\n").unwrap();
    fs::write(&f_br, "br head\n").unwrap();
    fs::write(&f_pl, "plain head\n").unwrap();
    fs::write(dir.path().join(".gitignore"), "ignored.txt\n").unwrap();
    commit_whole(
        &ws,
        &[
            "unchecked.txt",
            "unrelated.txt",
            "old_name.txt",
            "[a].txt",
            "a.txt",
            ".gitignore",
        ],
        "base commit",
    );

    // 1. Failed preparation (staging gitignored file) preserves unchecked staged-only draft & HEAD
    fs::write(&f_un, "staged_only_draft\n").unwrap();
    ws.stage_file(&f_un).unwrap();
    fs::write(&f_un, "working_tree_different\n").unwrap();
    let staged_blob_before = read_raw_index_blob(dir.path(), "unchecked.txt").unwrap();
    let head_before = run_git_text(dir.path(), ["rev-parse", "HEAD"]).unwrap();

    fs::write(&f_ign, "cannot add ignored\n").unwrap();
    let err = ws
        .commit_selected(
            &[PartialCommitFile {
                rel_path: "ignored.txt".into(),
                selected_hunks: None,
            }],
            &HashSet::new(),
            "should fail",
            false,
        )
        .unwrap_err();
    assert!(!err.to_string().is_empty());
    assert_eq!(
        run_git_text(dir.path(), ["rev-parse", "HEAD"]).unwrap(),
        head_before
    );
    assert_eq!(
        read_raw_index_blob(dir.path(), "unchecked.txt").unwrap(),
        staged_blob_before
    );
    ws.unstage_file(&f_un).unwrap();
    fs::write(&f_un, "head_u\n").unwrap();

    // 2. Unchecked staged rename survives commit of unrelated file; commit tree keeps old_name.txt
    run_git_stdout(dir.path(), ["mv", "old_name.txt", "new_name.txt"]).unwrap();
    fs::write(&f_rel, "rel_v1\n").unwrap();
    ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "unrelated.txt".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "commit unrelated only",
        false,
    )
    .unwrap();

    let tree_files = String::from_utf8_lossy(
        &run_git_stdout(dir.path(), ["ls-tree", "-r", "--name-only", "-z", "HEAD"]).unwrap(),
    )
    .into_owned();
    let tree_set: HashSet<&str> = tree_files.split('\0').filter(|s| !s.is_empty()).collect();
    assert!(tree_set.contains("old_name.txt"));
    assert!(!tree_set.contains("new_name.txt"));
    assert_eq!(
        read_raw_head_blob(dir.path(), "unrelated.txt").as_deref(),
        Some(b"rel_v1\n".as_slice())
    );
    assert_eq!(
        read_raw_head_blob(dir.path(), "old_name.txt").as_deref(),
        Some(b"rename body\n".as_slice())
    );
    let porcelain_bytes = run_git_stdout(
        dir.path(),
        [
            "-c",
            "core.quotepath=false",
            "status",
            "--porcelain=v1",
            "-z",
        ],
    )
    .unwrap();
    assert!(
        porcelain_bytes
            .windows(b"R  new_name.txt\0old_name.txt\0".len())
            .any(|w| w == b"R  new_name.txt\0old_name.txt\0"),
        "unchecked staged rename must remain fully staged in live index"
    );

    // 3. Literal pathspecs: `[a].txt` must not match `a.txt` in Stage File or Commit Selected
    fs::write(&f_br, "br work\n").unwrap();
    fs::write(&f_pl, "plain work\n").unwrap();
    ws.stage_file(&f_br).unwrap();
    assert_eq!(
        read_raw_index_blob(dir.path(), "[a].txt").as_deref(),
        Some(b"br work\n".as_slice())
    );
    assert_eq!(
        read_raw_index_blob(dir.path(), "a.txt").as_deref(),
        Some(b"plain head\n".as_slice())
    );
    ws.unstage_file(&f_br).unwrap();

    ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "[a].txt".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "commit literal bracket file",
        false,
    )
    .unwrap();
    assert_eq!(
        read_raw_head_blob(dir.path(), "[a].txt").as_deref(),
        Some(b"br work\n".as_slice())
    );
    assert_eq!(
        read_raw_head_blob(dir.path(), "a.txt").as_deref(),
        Some(b"plain head\n".as_slice())
    );
    assert_eq!(
        read_raw_index_blob(dir.path(), "a.txt").as_deref(),
        Some(b"plain head\n".as_slice())
    );
    assert_eq!(fs::read(&f_pl).unwrap(), b"plain work\n");
}

#[test]
fn partial_commit_respects_existing_live_index_lock_without_advancing_head() {
    let (dir, ws) = init_configured_repo();
    let f_sel = dir.path().join("selected.txt");
    let f_un = dir.path().join("unchecked.txt");
    fs::write(&f_sel, "sel v0\n").unwrap();
    fs::write(&f_un, "un v0\n").unwrap();
    commit_whole(&ws, &["selected.txt", "unchecked.txt"], "base");

    fs::write(&f_un, "un staged\n").unwrap();
    ws.stage_file(&f_un).unwrap();
    fs::write(&f_sel, "sel v1\n").unwrap();

    let head_before = head_oid(dir.path());
    let live_index = dir.path().join(".git").join("index");
    let index_bytes_before = fs::read(&live_index).unwrap();
    let lock_path = dir.path().join(".git").join("index.lock");
    let lock_sentinel = b"foreign-lock-owner\n";
    fs::write(&lock_path, lock_sentinel).unwrap();

    let err = ws
        .commit_selected(
            &[PartialCommitFile {
                rel_path: "selected.txt".into(),
                selected_hunks: None,
            }],
            &HashSet::new(),
            "blocked by foreign index lock",
            false,
        )
        .unwrap_err();
    assert!(
        !matches!(err, VcsError::CommitIndexSyncFailed { .. }),
        "lock contention must abort BEFORE advancing HEAD, got: {err:?}"
    );
    assert_eq!(head_oid(dir.path()), head_before);
    assert_eq!(fs::read(&live_index).unwrap(), index_bytes_before);
    assert!(
        lock_path.exists(),
        "existing foreign index.lock must stay intact"
    );
    assert_eq!(fs::read(&lock_path).unwrap(), lock_sentinel);
}

#[test]
fn partial_commit_updated_submodule_preserves_gitlink_and_unchecked_entries() {
    let (dir, ws) = init_configured_repo();
    fs::write(dir.path().join("root.txt"), "root base\n").unwrap();
    fs::write(dir.path().join("old_u.txt"), "rename body\n").unwrap();
    fs::write(dir.path().join("keep_staged.txt"), "keep v0\n").unwrap();
    commit_whole(&ws, &["root.txt", "old_u.txt", "keep_staged.txt"], "base");

    // Initialize an embedded submodule repository inside `submod/` using native `git.exe`
    // commands (no `sh.exe` transport helpers) and register its `160000` gitlink in HEAD.
    let super_sub = dir.path().join("submod");
    fs::create_dir_all(&super_sub).unwrap();
    let sub_ws = GitWorkspace::init_repo(&super_sub).unwrap();
    sub_ws
        .set_local_test_identity("Crag Tester", "tester@textcrag.local")
        .unwrap();
    fs::write(super_sub.join("lib.txt"), "sub v1\n").unwrap();
    let sub_v1 = commit_whole(&sub_ws, &["lib.txt"], "sub v1");

    let gitmodules_path = dir.path().join(".gitmodules");
    fs::write(
        &gitmodules_path,
        "[submodule \"submod\"]\n\tpath = submod\n\turl = ./submod\n",
    )
    .unwrap();
    run_git_stdout(dir.path(), ["add", ".gitmodules"]).unwrap();
    run_git_stdout(
        dir.path(),
        [
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sub_v1},submod"),
        ],
    )
    .unwrap();
    run_git_stdout(dir.path(), ["commit", "-m", "add submodule"]).unwrap();

    // Verify base gitlink OID in HEAD
    let base_tree = run_git_text(dir.path(), ["ls-tree", "HEAD", "--", "submod"]).unwrap();
    assert!(
        base_tree.contains(&format!("160000 commit {sub_v1}\tsubmod")),
        "expected sub_v1 gitlink in base commit, got: {base_tree}"
    );

    // Stage an unchecked rename and an unchecked modification
    run_git_stdout(dir.path(), ["mv", "old_u.txt", "new_u.txt"]).unwrap();
    fs::write(dir.path().join("keep_staged.txt"), "keep staged draft\n").unwrap();
    ws.stage_file(&dir.path().join("keep_staged.txt")).unwrap();

    // Advance submodule to sub_v2 inside superproject checkout
    fs::write(super_sub.join("lib.txt"), "sub v2\n").unwrap();
    let sub_v2 = commit_whole(&sub_ws, &["lib.txt"], "sub v2");
    assert_ne!(sub_v1, sub_v2);

    ws.commit_selected(
        &[PartialCommitFile {
            rel_path: "submod".into(),
            selected_hunks: None,
        }],
        &HashSet::new(),
        "bump submodule",
        false,
    )
    .unwrap();

    let head_tree = run_git_text(dir.path(), ["ls-tree", "HEAD", "--", "submod"]).unwrap();
    assert_eq!(head_tree.trim(), format!("160000 commit {sub_v2}\tsubmod"));

    let idx_stage = run_git_text(dir.path(), ["ls-files", "--stage", "--", "submod"]).unwrap();
    assert_eq!(idx_stage.trim(), format!("160000 {sub_v2} 0\tsubmod"));

    let status = run_git_text(dir.path(), ["status", "--porcelain=v1"]).unwrap();
    assert!(
        !status.lines().any(|l| l.contains("submod")),
        "submodule must be clean after commit with no staged deletion, got:\n{status}"
    );
    assert!(
        status.contains("R  old_u.txt -> new_u.txt"),
        "unchecked staged rename must stay staged, got:\n{status}"
    );
    assert!(
        status.contains("M  keep_staged.txt"),
        "unchecked staged file must stay staged, got:\n{status}"
    );
}

#[test]
fn partial_commit_reports_commit_oid_and_recovery_when_live_index_publish_fails_after_head_advance()
{
    let (dir, ws) = init_configured_repo();
    let f_sel = dir.path().join("selected.txt");
    fs::write(&f_sel, "v0\n").unwrap();
    commit_whole(&ws, &["selected.txt"], "base");

    let head_before = head_oid(dir.path());
    fs::write(&f_sel, "v1\n").unwrap();

    set_before_live_index_publish_hook(Some(Box::new(|_live, _lock| {
        Err(VcsError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "injected publish failure",
        )))
    })));

    let err = ws
        .commit_selected(
            &[PartialCommitFile {
                rel_path: "selected.txt".into(),
                selected_hunks: None,
            }],
            &HashSet::new(),
            "post-head publish fail",
            false,
        )
        .unwrap_err();

    let head_after = head_oid(dir.path());
    assert_ne!(head_after, head_before);
    match &err {
        VcsError::CommitIndexSyncFailed {
            commit_oid,
            recovery,
            detail,
        } => {
            assert_eq!(commit_oid, &head_after);
            assert!(recovery.contains("git reset --mixed HEAD"));
            assert!(detail.contains("injected publish failure"));
        }
        other => panic!("expected CommitIndexSyncFailed, got: {other:?}"),
    }
    let rendered = err.to_string();
    assert!(rendered.contains(&head_after));
    assert!(rendered.contains("do not retry commit"));
}

#[test]
fn partial_commit_and_amend_reject_conflicted_cherry_pick_preserving_state() {
    let (dir, ws) = init_configured_repo();
    let conflict_f = dir.path().join("conflict.txt");
    let unrelated_f = dir.path().join("unrelated.txt");
    fs::write(&conflict_f, "base\n").unwrap();
    fs::write(&unrelated_f, "u0\n").unwrap();
    commit_whole(&ws, &["conflict.txt", "unrelated.txt"], "base");
    let main_branch = ws.current_branch();

    ws.create_branch("side", None, true).unwrap();
    fs::write(&conflict_f, "side_change\n").unwrap();
    let side_oid = commit_whole(&ws, &["conflict.txt"], "side change");

    ws.checkout_branch(&main_branch).unwrap();
    fs::write(&conflict_f, "main_change\n").unwrap();
    commit_whole(&ws, &["conflict.txt"], "main change");

    // Trigger a conflicted cherry-pick so CHERRY_PICK_HEAD and unmerged entries exist without MERGE_HEAD.
    let cp = crate::git_cli::run_git_raw(dir.path(), ["cherry-pick", &side_oid], None).unwrap();
    assert!(!cp.status.success());
    assert!(!ws.is_merging());
    assert!(ws.has_unresolved_conflicts());
    let cherry_pick_head = dir.path().join(".git").join("CHERRY_PICK_HEAD");
    assert!(cherry_pick_head.is_file());

    // Modify an unrelated file and record baseline repo state.
    fs::write(&unrelated_f, "u1\n").unwrap();
    let head_before = head_oid(dir.path());
    let cp_head_before = fs::read_to_string(&cherry_pick_head).unwrap();
    let unmerged_before = run_git_stdout(
        dir.path(),
        ["-c", "core.quotepath=false", "ls-files", "-u", "-z"],
    )
    .unwrap();
    assert!(!unmerged_before.is_empty());

    let err = ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "unrelated.txt".into(),
                selected_hunks: None,
            }],
            "Should not commit unrelated file during conflicted cherry-pick",
            false,
        )
        .unwrap_err();
    assert!(err.to_string().contains("conflict"));

    let amend_err = ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "unrelated.txt".into(),
                selected_hunks: None,
            }],
            "Should not amend during conflicted cherry-pick",
            true,
        )
        .unwrap_err();
    assert!(amend_err.to_string().contains("conflict"));

    assert_eq!(head_oid(dir.path()), head_before);
    assert!(cherry_pick_head.is_file());
    assert_eq!(
        fs::read_to_string(&cherry_pick_head).unwrap(),
        cp_head_before
    );
    let unmerged_after = run_git_stdout(
        dir.path(),
        ["-c", "core.quotepath=false", "ls-files", "-u", "-z"],
    )
    .unwrap();
    assert_eq!(unmerged_after, unmerged_before);
}

#[test]
fn merge_commit_shows_added_file_relative_to_first_parent() {
    let (dir, ws) = init_configured_repo();
    let base_f = dir.path().join("base.txt");
    fs::write(&base_f, "base\n").unwrap();
    commit_whole(&ws, &["base.txt"], "base commit");
    let main_branch = ws.current_branch();

    // Create a topic branch that adds a new file.
    ws.create_branch("topic", None, true).unwrap();
    let added_f = dir.path().join("docs").join("merged_feature.rs");
    fs::create_dir_all(added_f.parent().unwrap()).unwrap();
    let expected_content = "pub fn merged() -> i32 {\n    42\n}\n";
    fs::write(&added_f, expected_content).unwrap();
    commit_whole(&ws, &["docs/merged_feature.rs"], "add merged feature");

    // Advance main so merge creates a real 2-parent merge commit (--no-ff).
    ws.checkout_branch(&main_branch).unwrap();
    fs::write(&base_f, "base\nmain line\n").unwrap();
    commit_whole(&ws, &["base.txt"], "main progress");

    run_git_stdout(dir.path(), ["merge", "--no-ff", "--no-edit", "topic"]).unwrap();
    let merge_oid = head_oid(dir.path());
    assert_eq!(commit_parent_count(dir.path(), &merge_oid), 2);

    let changed = ws.commit_changed_files(&merge_oid).unwrap();
    assert_eq!(
        changed,
        vec![("docs/merged_feature.rs".to_string(), FileVcsStatus::Added)],
        "2-parent merge commit must list file added relative to first parent"
    );

    let details = ws
        .commit_file_diff_details(&merge_oid, "docs/merged_feature.rs")
        .unwrap();
    assert!(details.is_merge_first_parent);
    assert_eq!(details.status, FileVcsStatus::Added);
    assert_eq!(details.old_path, None);
    assert_eq!(details.old_text, "");
    assert_eq!(details.new_text, expected_content);
}

#[test]
fn staged_cherry_pick_resolution_rejects_partial_selection_and_commits_full_index() {
    let (dir, ws) = init_configured_repo();
    let conflict_f = dir.path().join("conflict.txt");
    let unrelated_f = dir.path().join("unrelated.txt");
    fs::write(&conflict_f, "base\n").unwrap();
    fs::write(&unrelated_f, "u0\n").unwrap();
    commit_whole(&ws, &["conflict.txt", "unrelated.txt"], "base");
    let main_branch = ws.current_branch();

    ws.create_branch("side", None, true).unwrap();
    fs::write(&conflict_f, "side_change\n").unwrap();
    let side_oid = commit_whole(&ws, &["conflict.txt"], "side change");

    ws.checkout_branch(&main_branch).unwrap();
    fs::write(&conflict_f, "main_change\n").unwrap();
    commit_whole(&ws, &["conflict.txt"], "main change");

    // Trigger a conflicted cherry-pick so CHERRY_PICK_HEAD exists, then resolve & stage conflict.txt
    // so the live index has NO unmerged entries while CHERRY_PICK_HEAD is still active.
    let cp = crate::git_cli::run_git_raw(dir.path(), ["cherry-pick", &side_oid], None).unwrap();
    assert!(!cp.status.success());
    assert!(!ws.is_merging());
    assert!(ws.is_cherry_picking());
    assert!(ws.has_unresolved_conflicts());

    ws.mark_conflict_resolved("conflict.txt", "resolved_cherry_pick\n")
        .unwrap();
    assert!(!ws.has_unresolved_conflicts());
    assert!(ws.is_cherry_picking());

    let cherry_pick_head = dir.path().join(".git").join("CHERRY_PICK_HEAD");
    assert!(cherry_pick_head.is_file());
    let cp_head_before = fs::read_to_string(&cherry_pick_head).unwrap();

    // Edit an unrelated file in the working tree (unstaged).
    fs::write(&unrelated_f, "u1_unstaged\n").unwrap();
    let head_before = head_oid(dir.path());

    // 1. Selecting only the unrelated file must be rejected without changing HEAD or CHERRY_PICK_HEAD.
    let err_unrelated = ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "unrelated.txt".into(),
                selected_hunks: None,
            }],
            "Should not commit unrelated file during cherry-pick",
            false,
        )
        .unwrap_err();
    assert!(err_unrelated.to_string().contains("cherry-pick"));
    assert_eq!(head_oid(dir.path()), head_before);
    assert!(cherry_pick_head.is_file());
    assert_eq!(
        fs::read_to_string(&cherry_pick_head).unwrap(),
        cp_head_before
    );
    assert_eq!(
        ws.index_file_content(&conflict_f).as_deref(),
        Some("resolved_cherry_pick\n")
    );

    // 2. Mixing an unstaged unrelated file with the staged resolution must also be rejected.
    let err_mixed = ws
        .commit_partial(
            &[
                PartialCommitFile {
                    rel_path: "conflict.txt".into(),
                    selected_hunks: None,
                },
                PartialCommitFile {
                    rel_path: "unrelated.txt".into(),
                    selected_hunks: None,
                },
            ],
            "Should not include unstaged unrelated file",
            false,
        )
        .unwrap_err();
    assert!(err_mixed.to_string().contains("cherry-pick"));
    assert_eq!(head_oid(dir.path()), head_before);
    assert!(cherry_pick_head.is_file());

    // 3. Amend and hunk-level selection must be rejected during an active cherry-pick.
    let err_amend = ws
        .commit_partial(&[], "Should not amend cherry-pick", true)
        .unwrap_err();
    assert!(err_amend.to_string().contains("cherry-pick"));
    let err_hunk = ws
        .commit_partial(
            &[PartialCommitFile {
                rel_path: "conflict.txt".into(),
                selected_hunks: Some(HashSet::from([0])),
            }],
            "Should not hunk-commit cherry-pick",
            false,
        )
        .unwrap_err();
    assert!(err_hunk.to_string().contains("cherry-pick"));
    assert_eq!(head_oid(dir.path()), head_before);
    assert!(cherry_pick_head.is_file());

    // 4. Native whole-index commit completes the cherry-pick, clears CHERRY_PICK_HEAD,
    // commits the staged conflict resolution, and leaves unrelated.txt unstaged.
    let new_oid = ws
        .commit_partial(&[], "Complete cherry-pick resolution", false)
        .unwrap();
    assert_ne!(new_oid, head_before);
    assert!(!ws.is_cherry_picking());
    assert!(!cherry_pick_head.is_file());
    assert_eq!(
        ws.head_file_content(&conflict_f).as_deref(),
        Some("resolved_cherry_pick\n")
    );
    assert_eq!(ws.head_file_content(&unrelated_f).as_deref(), Some("u0\n"));
    assert_eq!(fs::read_to_string(&unrelated_f).unwrap(), "u1_unstaged\n");
}

#[test]
fn validate_repo_rel_path_blocks_traversal_control_bytes_and_ntfs_dotgit_variants() {
    use crate::git_repo::plumbing::validate_repo_rel_path;

    for bad in [
        "",
        "../secret",
        "a/../b",
        "a\x00b",
        "a\nb",
        ".git",
        ".git/config",
        ".git.",
        ".GIT ",
        "a/.git./config",
        ".. ",
        "..",
        "/abs/path",
        "C:\\foo",
    ] {
        assert!(
            validate_repo_rel_path(bad).is_err(),
            "expected invalid path rejection for {bad:?}"
        );
    }

    assert_eq!(validate_repo_rel_path(".gitignore").unwrap(), ".gitignore");
    assert_eq!(
        validate_repo_rel_path("src\\main.rs").unwrap(),
        "src/main.rs"
    );
}

#[test]
fn load_three_way_conflict_and_commit_selected_reject_unsafe_paths() {
    let (dir, ws) = init_configured_repo();
    let f = dir.path().join("base.txt");
    fs::write(&f, "base\n").unwrap();
    commit_whole(&ws, &["base.txt"], "base");

    assert!(ws.load_three_way_conflict("../secret").is_err());
    assert!(ws.load_three_way_conflict(".git./config").is_err());

    let bad_commit = ws.commit_partial(
        &[PartialCommitFile {
            rel_path: ".git./config".into(),
            selected_hunks: None,
        }],
        "unsafe path",
        false,
    );
    assert!(bad_commit.is_err());
}

#[test]
fn staged_rename_hunk_staging_and_partial_commit_use_orig_head_blob() {
    use crate::diff_engine::{compute_diff, HunkKind};
    use std::fmt::Write as _;

    let (dir, ws) = init_configured_repo();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    let mut orig = String::new();
    for i in 0..16 {
        let _ = writeln!(orig, "line_{i:02}_common");
    }
    fs::write(&a, &orig).unwrap();
    commit_whole(&ws, &["a.txt"], "initial a");

    // Stage rename `a.txt -> b.txt`.
    run_git_text(dir.path(), ["mv", "a.txt", "b.txt"]).unwrap();

    // Edit two separated hunks in `b.txt` while keeping overall rename similarity high.
    let mut edited = orig.clone();
    edited = edited.replacen("line_00_common", "line_00_hunk0", 1);
    edited = edited.replacen("line_15_common", "line_15_hunk1", 1);
    fs::write(&b, &edited).unwrap();

    let head_blob_a = ws.head_file_content(&b).unwrap_or_else(|| orig.clone());
    let diff = compute_diff(&head_blob_a, &edited);
    let changed_ids: Vec<usize> = diff
        .hunks
        .iter()
        .filter(|h| h.kind != HunkKind::Unchanged)
        .map(|h| h.id)
        .collect();
    assert_eq!(changed_ids.len(), 2);

    // 1. stage_hunk / staged_hunk_ids / unstage_hunk on staged rename must preserve `b.txt`.
    ws.stage_hunk(&b, &edited, changed_ids[0]).unwrap();
    let staged_ids = ws.staged_hunk_ids(&b, &edited);
    assert!(staged_ids.contains(&changed_ids[0]));
    assert!(!staged_ids.contains(&changed_ids[1]));

    ws.unstage_hunk(&b, &edited, changed_ids[0]).unwrap();
    assert!(ws.staged_hunk_ids(&b, &edited).is_empty());
    let idx_after_unstage =
        crate::git_repo::plumbing::read_index_blob(dir.path(), "b.txt").unwrap();
    assert_eq!(idx_after_unstage, orig);

    // 2. Partial commit of only hunk 0 must commit `b.txt` with hunk 0 applied (not 0 bytes!)
    //    while deleting `a.txt` and leaving hunk 1 unstaged.
    ws.commit_partial(
        &[PartialCommitFile {
            rel_path: "b.txt".into(),
            selected_hunks: Some(std::iter::once(changed_ids[0]).collect()),
        }],
        "partial rename commit",
        false,
    )
    .unwrap();
    let committed_b = run_git_text(dir.path(), ["show", "HEAD:b.txt"]).unwrap();
    assert!(committed_b.contains("line_00_hunk0"));
    assert!(committed_b.contains("line_15_common"));
    assert!(!committed_b.contains("line_15_hunk1"));
    assert!(run_git_text(dir.path(), ["cat-file", "-e", "HEAD:a.txt"]).is_err());

    let after_snap = ws.working_tree_snapshot();
    assert_eq!(after_snap.changed_files.len(), 1);
    assert_eq!(after_snap.changed_files[0].rel_path, "b.txt");
}

#[test]
fn amend_atomic_cas_blocks_concurrent_head_changes_and_preserves_index_and_worktree() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let has_leftover_amend_dir = |workdir: &std::path::Path| -> bool {
        let gdir = resolve_git_dir(workdir).unwrap();
        fs::read_dir(&gdir).unwrap().any(|e| {
            e.ok()
                .and_then(|ent| ent.file_name().into_string().ok())
                .is_some_and(|n| n.starts_with("textcrag-amend-gitdir-"))
        })
    };

    let (dir, ws) = init_configured_repo();
    fs::write(dir.path().join("a.txt"), "v1\n").unwrap();
    let base = commit_whole(&ws, &["a.txt"], "base");
    fs::write(dir.path().join("a.txt"), "v2\n").unwrap();
    let c1 = commit_whole(&ws, &["a.txt"], "commit 1");
    let orig_author = run_git_text(dir.path(), ["log", "-1", "--format=%an <%ae>"])
        .unwrap()
        .trim()
        .to_string();
    let branch_ref = run_git_text(dir.path(), ["symbolic-ref", "HEAD"])
        .unwrap()
        .trim()
        .to_string();

    // 1. Happy-path attached-branch amend preserves unselected staged entry, parent, author, reflog.
    fs::write(dir.path().join("keep.txt"), "staged-keep\n").unwrap();
    run_git_stdout(dir.path(), ["add", "keep.txt"]).unwrap();
    fs::write(dir.path().join("a.txt"), "v2-amended\n").unwrap();
    let c1_amended = ws
        .commit_selected_checked(
            &[PartialCommitFile {
                rel_path: "a.txt".into(),
                selected_hunks: None,
            }],
            &HashSet::new(),
            "commit 1 amended",
            true,
            Some(&c1),
        )
        .unwrap();
    assert_ne!(c1_amended, c1);
    assert_eq!(head_oid(dir.path()), c1_amended);
    assert_eq!(
        run_git_text(dir.path(), ["rev-parse", "HEAD^"])
            .unwrap()
            .trim(),
        base
    );
    assert_eq!(
        run_git_text(dir.path(), ["log", "-1", "--format=%an <%ae>"])
            .unwrap()
            .trim(),
        orig_author
    );
    assert_eq!(
        run_git_text(dir.path(), ["show", "HEAD:a.txt"]).unwrap(),
        "v2-amended\n"
    );
    assert!(run_git_text(dir.path(), ["reflog", "-n", "1"])
        .unwrap()
        .contains("commit (amend): commit 1 amended"));
    assert_eq!(
        read_raw_index_blob(dir.path(), "keep.txt").as_deref(),
        Some(b"staged-keep\n".as_slice())
    );
    assert!(!has_leftover_amend_dir(dir.path()));

    // Prepare detached commit objects c2 and c3 with distinct trees without disturbing `.git/index`.
    let make_tree = |content: &[u8]| -> String {
        let blob = crate::git_cli::run_git_with_stdin(
            dir.path(),
            ["hash-object", "-w", "--stdin"],
            content,
        )
        .unwrap();
        let blob_oid = String::from_utf8_lossy(&blob).trim().to_string();
        let entry = format!("100644 blob {blob_oid}\ta.txt\n");
        let tree =
            crate::git_cli::run_git_with_stdin(dir.path(), ["mktree"], entry.as_bytes()).unwrap();
        String::from_utf8_lossy(&tree).trim().to_string()
    };
    let c2_tree = make_tree(b"v-c2\n");
    let c3_tree = make_tree(b"v-c3\n");
    let c2 = run_git_text(
        dir.path(),
        ["commit-tree", &c2_tree, "-p", &c1_amended, "-m", "c2"],
    )
    .unwrap()
    .trim()
    .to_string();
    let c3 = run_git_text(dir.path(), ["commit-tree", &c3_tree, "-p", &c2, "-m", "c3"])
        .unwrap()
        .trim()
        .to_string();

    // 2. Concurrent HEAD change after initial validation + index prep (before commit spawn).
    let spawn_fired = Arc::new(AtomicBool::new(false));
    let spawn_fired_cb = Arc::clone(&spawn_fired);
    let br_cb = branch_ref.clone();
    let c1a_cb = c1_amended.clone();
    let c2_cb = c2.clone();
    set_before_amend_spawn_hook(Some(Box::new(move |wd| {
        spawn_fired_cb.store(true, Ordering::SeqCst);
        run_git_stdout(wd, ["update-ref", &br_cb, &c2_cb, &c1a_cb])?;
        Ok(())
    })));
    let err_spawn = ws
        .commit_selected_checked(
            &[],
            &HashSet::new(),
            "stale spawn amend",
            true,
            Some(&c1_amended),
        )
        .unwrap_err()
        .to_string();
    set_before_amend_spawn_hook(None);
    assert!(
        spawn_fired.load(Ordering::SeqCst),
        "spawn hook did not fire: {err_spawn}"
    );
    assert!(
        err_spawn.contains("Amend aborted: HEAD changed"),
        "expected pre-spawn amend abort, got: {err_spawn}"
    );
    assert_eq!(head_oid(dir.path()), c2);
    assert_eq!(
        read_raw_index_blob(dir.path(), "keep.txt").as_deref(),
        Some(b"staged-keep\n".as_slice())
    );

    // 3a. Concurrent HEAD advance AFTER isolated `git commit --amend` ran (before atomic CAS).
    let cas_fired = Arc::new(AtomicBool::new(false));
    let cas_fired_cb = Arc::clone(&cas_fired);
    let br_cb = branch_ref.clone();
    let c2_cb = c2.clone();
    let c3_cb = c3.clone();
    set_before_amend_cas_publish_hook(Some(Box::new(move |wd| {
        cas_fired_cb.store(true, Ordering::SeqCst);
        run_git_stdout(wd, ["update-ref", &br_cb, &c3_cb, &c2_cb])?;
        Ok(())
    })));
    let err_cas = ws
        .commit_selected_checked(&[], &HashSet::new(), "stale cas amend", true, Some(&c2))
        .unwrap_err()
        .to_string();
    set_before_amend_cas_publish_hook(None);
    assert!(
        cas_fired.load(Ordering::SeqCst),
        "cas hook did not fire: {err_cas}"
    );
    assert!(
        err_cas.contains("Amend aborted: HEAD changed"),
        "expected CAS amend abort on concurrent advance, got: {err_cas}"
    );
    assert_eq!(head_oid(dir.path()), c3);
    assert_eq!(
        read_raw_index_blob(dir.path(), "keep.txt").as_deref(),
        Some(b"staged-keep\n".as_slice())
    );
    assert!(!has_leftover_amend_dir(dir.path()));

    // 3b. Concurrent symbolic-ref switch to another branch pointing at the SAME c3 OID.
    run_git_stdout(dir.path(), ["update-ref", "refs/heads/other-same-oid", &c3]).unwrap();
    let sym_fired = Arc::new(AtomicBool::new(false));
    let sym_fired_cb = Arc::clone(&sym_fired);
    set_before_amend_cas_publish_hook(Some(Box::new(move |wd| {
        sym_fired_cb.store(true, Ordering::SeqCst);
        run_git_stdout(wd, ["symbolic-ref", "HEAD", "refs/heads/other-same-oid"])?;
        Ok(())
    })));
    let err_sym = ws
        .commit_selected_checked(&[], &HashSet::new(), "stale symref amend", true, Some(&c3))
        .unwrap_err()
        .to_string();
    set_before_amend_cas_publish_hook(None);
    assert!(
        sym_fired.load(Ordering::SeqCst),
        "sym hook did not fire: {err_sym}"
    );
    assert!(
        err_sym.contains("Amend aborted: HEAD changed"),
        "expected CAS amend abort on symbolic-ref switch, got: {err_sym}"
    );
    assert_eq!(
        run_git_text(dir.path(), ["symbolic-ref", "HEAD"])
            .unwrap()
            .trim(),
        "refs/heads/other-same-oid"
    );
    assert_eq!(
        run_git_text(dir.path(), ["rev-parse", &branch_ref])
            .unwrap()
            .trim(),
        c3
    );
    assert_eq!(
        run_git_text(dir.path(), ["rev-parse", "refs/heads/other-same-oid"])
            .unwrap()
            .trim(),
        c3
    );

    // 4. Happy-path detached HEAD amend keeps HEAD detached and updates HEAD OID.
    run_git_stdout(dir.path(), ["update-ref", "--no-deref", "HEAD", &c3]).unwrap();
    let det_amended = ws
        .commit_selected_checked(&[], &HashSet::new(), "detached amended", true, Some(&c3))
        .unwrap();
    assert_ne!(det_amended, c3);
    assert_eq!(head_oid(dir.path()), det_amended);
    assert!(
        !crate::git_cli::run_git_raw(dir.path(), ["symbolic-ref", "-q", "HEAD"], None)
            .unwrap()
            .status
            .success()
    );
    assert!(!has_leftover_amend_dir(dir.path()));

    // 5. Happy-path amend inside a linked `git worktree` resolves commondir and cleans up.
    let wt_parent = tempfile::tempdir().unwrap();
    let wt_path = wt_parent.path().join("wt");
    run_git_stdout(
        dir.path(),
        [
            "worktree",
            "add",
            wt_path.to_str().unwrap(),
            "-b",
            "wt-amend",
            &c3,
        ],
    )
    .unwrap();
    let wt_ws = GitWorkspace {
        workdir: crag_core::canonicalize_loose(&wt_path),
    };
    let wt_amended = wt_ws
        .commit_selected_checked(&[], &HashSet::new(), "worktree amended", true, Some(&c3))
        .unwrap();
    assert_ne!(wt_amended, c3);
    assert_eq!(head_oid(&wt_path), wt_amended);
    assert!(!has_leftover_amend_dir(&wt_path));
    let _ = run_git_stdout(
        dir.path(),
        ["worktree", "remove", "--force", wt_path.to_str().unwrap()],
    );
}
