use super::{commit_whole, head_oid, init_configured_repo};
use crate::git_cli::{run_git_raw, run_git_stdout, run_git_text};
use crate::git_repo::history_and_remote::{
    build_push_args, format_network_error, run_git_network, PushTarget,
};
use crate::git_repo::{GitWorkspace, PushDestination, PushOptions};
use std::fs;
use std::path::Path;

fn is_msys_sandbox_block(bare_dir: &Path, err: &str) -> bool {
    err.contains("NtCreateDirectoryObject")
        || (cfg!(windows)
            && bare_dir.is_dir()
            && err.contains("Could not read from remote repository"))
}

#[test]
fn build_push_args_covers_all_flag_combinations_with_and_without_target() {
    let target = PushTarget {
        remote: "origin",
        refspec: "refs/heads/feat:refs/heads/feat".to_string(),
    };
    let cases = [
        (false, false, false, &["push"][..]),
        (true, false, false, &["push", "-u"][..]),
        (false, true, false, &["push", "--tags"][..]),
        (false, false, true, &["push", "--force-with-lease"][..]),
        (true, true, false, &["push", "-u", "--tags"][..]),
        (true, false, true, &["push", "-u", "--force-with-lease"][..]),
        (
            false,
            true,
            true,
            &["push", "--tags", "--force-with-lease"][..],
        ),
        (
            true,
            true,
            true,
            &["push", "-u", "--tags", "--force-with-lease"][..],
        ),
    ];

    for (set_upstream, push_tags, force_with_lease, expected_prefix) in cases {
        let opts = PushOptions {
            set_upstream,
            push_tags,
            force_with_lease,
        };
        assert_eq!(build_push_args(opts, None), expected_prefix);

        let mut expected_with_target: Vec<String> =
            expected_prefix.iter().map(|s| (*s).to_string()).collect();
        expected_with_target.extend([
            "--".to_string(),
            "origin".to_string(),
            "refs/heads/feat:refs/heads/feat".to_string(),
        ]);
        assert_eq!(build_push_args(opts, Some(&target)), expected_with_target);
    }
}

#[test]
fn format_and_run_git_network_preserve_full_cli_error_output() {
    let (dir, _ws) = init_configured_repo();
    // Obtain a real non-zero ExitStatus portably from git itself.
    let status = run_git_raw(
        dir.path(),
        ["rev-parse", "--verify", "-q", "refs/heads/missing-ref"],
        None,
    )
    .unwrap()
    .status;
    assert!(!status.success());

    assert_eq!(
        format_network_error(status, b"stdout line 1\n", b"stderr line 1\n"),
        "stderr line 1\nstdout line 1"
    );
    assert_eq!(
        format_network_error(status, b"", b"fatal: bad ref\nhint: fix it\n"),
        "fatal: bad ref\nhint: fix it"
    );
    assert_eq!(
        format_network_error(status, b"CONFLICT (content): file.txt\n", b"   \n"),
        "CONFLICT (content): file.txt"
    );
    assert_eq!(
        format_network_error(status, b"", b""),
        format!("git exited with status {status}")
    );

    // Real git command exiting non-zero with empty stdout and stderr reports exit status.
    let err = run_git_network(
        dir.path(),
        ["rev-parse", "--verify", "-q", "refs/heads/missing-ref"],
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("git exited with status"),
        "expected exit status fallback for silent failure, got: {err}"
    );
}

#[test]
fn push_preview_info_and_origin_publish_destination_handle_tracking_states() {
    let (dir, ws) = init_configured_repo();
    fs::write(dir.path().join("a.txt"), "v1\n").unwrap();
    let base_oid = commit_whole(&ws, &["a.txt"], "init");
    let main_branch = ws.current_branch();

    // 1. Untracked branch with NO `origin` remote -> configured = None, publish = None.
    let info_no_remote = ws.push_preview_info().unwrap();
    assert!(!info_no_remote.has_upstream);
    assert!(info_no_remote.configured_destination.is_none());
    assert!(info_no_remote.publish_destination.is_none());
    assert_eq!(info_no_remote.outgoing.len(), 1);
    assert!(ws
        .resolve_origin_publish_destination(&main_branch)
        .unwrap()
        .is_none());

    // 2. Untracked branch WITH `origin` remote -> configured = None, publish = origin/<branch>.
    run_git_stdout(
        dir.path(),
        ["remote", "add", "origin", "/virtual/origin-a.git"],
    )
    .unwrap();
    let info_origin = ws.push_preview_info().unwrap();
    assert!(!info_origin.has_upstream);
    assert!(info_origin.configured_destination.is_none());
    assert_eq!(
        info_origin.publish_destination,
        Some(PushDestination {
            remote: "origin".into(),
            remote_ref: format!("refs/heads/{main_branch}"),
            push_urls: vec![b"/virtual/origin-a.git".to_vec()],
        })
    );
    assert_eq!(info_origin.outgoing.len(), 1);

    // 3. Checked push with `set_upstream: false` fails closed on untracked branch;
    //    `set_upstream: true` rejects retargeted origin pushurl, changed branch, and changed OID.
    let origin_dest = info_origin.publish_destination.clone().unwrap();
    let err_no_u = ws
        .push_checked_to_with_options(
            Some(&main_branch),
            Some(&base_oid),
            Some(&origin_dest),
            PushOptions::default(),
        )
        .unwrap_err()
        .to_string();
    assert!(
        err_no_u.contains("no configured upstream"),
        "expected fail-closed error when set_upstream=false, got: {err_no_u}"
    );
    let err_wrong_br = ws
        .push_checked_to_with_options(
            Some("other-branch"),
            Some(&base_oid),
            Some(&origin_dest),
            PushOptions {
                set_upstream: true,
                ..PushOptions::default()
            },
        )
        .unwrap_err()
        .to_string();
    assert!(err_wrong_br.contains("current branch changed"));
    let err_wrong_oid = ws
        .push_checked_to_with_options(
            Some(&main_branch),
            Some("0000000000000000000000000000000000000000"),
            Some(&origin_dest),
            PushOptions {
                set_upstream: true,
                ..PushOptions::default()
            },
        )
        .unwrap_err()
        .to_string();
    assert!(err_wrong_oid.contains("HEAD changed"));

    run_git_stdout(
        dir.path(),
        [
            "config",
            "--local",
            "remote.origin.pushurl",
            "/virtual/origin-evil.git",
        ],
    )
    .unwrap();
    let err_retargeted = ws
        .push_checked_to_with_options(
            Some(&main_branch),
            Some(&base_oid),
            Some(&origin_dest),
            PushOptions {
                set_upstream: true,
                ..PushOptions::default()
            },
        )
        .unwrap_err()
        .to_string();
    assert!(
        err_retargeted.contains("push destination changed"),
        "expected origin pushurl TOCTOU rejection with set_upstream=true, got: {err_retargeted}"
    );
    run_git_stdout(
        dir.path(),
        ["config", "--local", "--unset", "remote.origin.pushurl"],
    )
    .unwrap();

    // 4. Triangular `remote.pushDefault=fork` without upstream -> has_upstream=false, configured=fork.
    run_git_stdout(dir.path(), ["remote", "add", "fork", "/virtual/fork.git"]).unwrap();
    run_git_stdout(
        dir.path(),
        ["config", "--local", "remote.pushDefault", "fork"],
    )
    .unwrap();
    let info_tri = ws.push_preview_info().unwrap();
    assert!(!info_tri.has_upstream);
    assert_eq!(
        info_tri.configured_destination,
        Some(PushDestination {
            remote: "fork".into(),
            remote_ref: format!("refs/heads/{main_branch}"),
            push_urls: vec![b"/virtual/fork.git".to_vec()],
        })
    );
    assert!(info_tri.publish_destination.is_none());
    run_git_stdout(
        dir.path(),
        ["config", "--local", "--unset", "remote.pushDefault"],
    )
    .unwrap();

    // 5. Tracked branch -> has_upstream=true, configured=origin/<branch>, publish=None.
    let head_ref = format!("refs/heads/{main_branch}");
    run_git_stdout(
        dir.path(),
        [
            "config",
            "--local",
            &format!("branch.{main_branch}.remote"),
            "origin",
        ],
    )
    .unwrap();
    run_git_stdout(
        dir.path(),
        [
            "config",
            "--local",
            &format!("branch.{main_branch}.merge"),
            &head_ref,
        ],
    )
    .unwrap();
    run_git_stdout(
        dir.path(),
        [
            "update-ref",
            &format!("refs/remotes/origin/{main_branch}"),
            &base_oid,
        ],
    )
    .unwrap();
    let info_tracked = ws.push_preview_info().unwrap();
    assert!(info_tracked.has_upstream);
    assert_eq!(info_tracked.configured_destination, Some(origin_dest));
    assert!(info_tracked.publish_destination.is_none());
    assert!(info_tracked.outgoing.is_empty());

    // 6. Untracked branch with set_upstream=true and NO origin configured aborts cleanly.
    let (no_orig_dir, no_orig_ws) = init_configured_repo();
    fs::write(no_orig_dir.path().join("x.txt"), "x\n").unwrap();
    let x_oid = commit_whole(&no_orig_ws, &["x.txt"], "x");
    let x_br = no_orig_ws.current_branch();
    let err_missing_origin = no_orig_ws
        .push_checked_to_with_options(
            Some(&x_br),
            Some(&x_oid),
            None,
            PushOptions {
                set_upstream: true,
                ..PushOptions::default()
            },
        )
        .unwrap_err()
        .to_string();
    assert!(err_missing_origin.contains("remote 'origin' is not configured"));
}

#[test]
fn bare_remote_publish_upstream_push_tags_and_force_with_lease() {
    let bare_dir = tempfile::tempdir().unwrap();
    run_git_stdout(bare_dir.path(), ["init", "--bare"]).unwrap();
    let bare_url = bare_dir.path().to_string_lossy().to_string();

    let (dir_a, ws_a) = init_configured_repo();
    fs::write(dir_a.path().join("a.txt"), "v1\n").unwrap();
    let c1 = commit_whole(&ws_a, &["a.txt"], "initial");
    let main_branch = ws_a.current_branch();
    run_git_stdout(dir_a.path(), ["remote", "add", "origin", &bare_url]).unwrap();

    // 1. Publish untracked main branch with `-u` via checked push path.
    let info_main = ws_a.push_preview_info().unwrap();
    assert!(!info_main.has_upstream);
    let pub_dest = info_main.publish_destination.unwrap();
    if let Err(e) = ws_a.push_checked_to_with_options(
        Some(&main_branch),
        Some(&c1),
        Some(&pub_dest),
        PushOptions {
            set_upstream: true,
            push_tags: false,
            force_with_lease: false,
        },
    ) {
        if is_msys_sandbox_block(bare_dir.path(), &e.to_string()) {
            return;
        }
        panic!("unexpected publish push failure: {e}");
    }
    let tracked_remote = run_git_text(
        dir_a.path(),
        ["config", "--get", &format!("branch.{main_branch}.remote")],
    )
    .unwrap();
    let tracked_merge = run_git_text(
        dir_a.path(),
        ["config", "--get", &format!("branch.{main_branch}.merge")],
    )
    .unwrap();
    assert_eq!(tracked_remote.trim(), "origin");
    assert_eq!(tracked_merge.trim(), format!("refs/heads/{main_branch}"));
    assert!(ws_a.push_preview_info().unwrap().has_upstream);

    // 2. Push tags with `--tags`.
    ws_a.create_tag("v1.0.0", &c1).unwrap();
    let main_dest = ws_a
        .resolve_push_destination(&main_branch)
        .unwrap()
        .unwrap();
    ws_a.push_checked_to_with_options(
        Some(&main_branch),
        Some(&c1),
        Some(&main_dest),
        PushOptions {
            set_upstream: false,
            push_tags: true,
            force_with_lease: false,
        },
    )
    .unwrap();
    let bare_tag = run_git_text(bare_dir.path(), ["tag", "-l", "v1.0.0"]).unwrap();
    assert_eq!(bare_tag.trim(), "v1.0.0");

    // 3. Safe force-push with `--force-with-lease`: amend pushed commit -> normal push fails,
    //    `--force-with-lease` succeeds when lease matches.
    fs::write(dir_a.path().join("a.txt"), "v1-amended\n").unwrap();
    let c1_amended = run_git_text(dir_a.path(), ["commit", "-a", "--amend", "-m", "amended"])
        .map(|_| head_oid(dir_a.path()))
        .unwrap();
    assert_ne!(c1_amended, c1);
    assert!(ws_a
        .push_checked_to_with_options(
            Some(&main_branch),
            Some(&c1_amended),
            Some(&main_dest),
            PushOptions::default(),
        )
        .is_err());
    ws_a.push_checked_to_with_options(
        Some(&main_branch),
        Some(&c1_amended),
        Some(&main_dest),
        PushOptions {
            set_upstream: false,
            push_tags: false,
            force_with_lease: true,
        },
    )
    .unwrap();
    let bare_main = run_git_text(
        bare_dir.path(),
        ["rev-parse", &format!("refs/heads/{main_branch}")],
    )
    .unwrap();
    assert_eq!(bare_main.trim(), c1_amended);

    // 4. Stale lease guard: peer advances remote without local fetch -> `--force-with-lease` fails.
    let dir_b = tempfile::tempdir().unwrap();
    run_git_stdout(
        bare_dir.path(),
        ["clone", &bare_url, &dir_b.path().to_string_lossy()],
    )
    .unwrap();
    let ws_b = GitWorkspace::discover(dir_b.path()).unwrap();
    ws_b.set_local_test_identity("Peer", "peer@textcrag.local")
        .unwrap();
    fs::write(dir_b.path().join("peer.txt"), "peer\n").unwrap();
    let peer_oid = commit_whole(&ws_b, &["peer.txt"], "peer advance");
    run_git_stdout(dir_b.path(), ["push", "origin", &main_branch]).unwrap();

    fs::write(dir_a.path().join("a.txt"), "v1-stale-force\n").unwrap();
    run_git_stdout(
        dir_a.path(),
        ["commit", "-a", "--amend", "-m", "stale force"],
    )
    .unwrap();
    let stale_oid = head_oid(dir_a.path());
    let lease_err = ws_a
        .push_checked_to_with_options(
            Some(&main_branch),
            Some(&stale_oid),
            Some(&main_dest),
            PushOptions {
                force_with_lease: true,
                ..PushOptions::default()
            },
        )
        .unwrap_err()
        .to_string();
    assert!(
        lease_err.contains("stale info") || lease_err.contains("rejected"),
        "expected force-with-lease rejection when remote advanced, got: {lease_err}"
    );
    let bare_after_reject = run_git_text(
        bare_dir.path(),
        ["rev-parse", &format!("refs/heads/{main_branch}")],
    )
    .unwrap();
    assert_eq!(bare_after_reject.trim(), peer_oid);

    // 5. Combined `-u --tags --force-with-lease` on a brand new untracked branch with a tag.
    ws_a.create_branch("feat/publish-all", None, true).unwrap();
    fs::write(dir_a.path().join("feat.txt"), "feat\n").unwrap();
    let feat_oid = commit_whole(&ws_a, &["feat.txt"], "feat commit");
    ws_a.create_tag("v2.0.0-feat", &feat_oid).unwrap();
    let feat_info = ws_a.push_preview_info().unwrap();
    assert!(!feat_info.has_upstream);
    let feat_pub = feat_info.publish_destination.unwrap();
    ws_a.push_checked_to_with_options(
        Some("feat/publish-all"),
        Some(&feat_oid),
        Some(&feat_pub),
        PushOptions {
            set_upstream: true,
            push_tags: true,
            force_with_lease: true,
        },
    )
    .unwrap();
    assert_eq!(
        run_git_text(
            dir_a.path(),
            ["config", "--get", "branch.feat/publish-all.merge"]
        )
        .unwrap()
        .trim(),
        "refs/heads/feat/publish-all"
    );
    assert_eq!(
        run_git_text(bare_dir.path(), ["tag", "-l", "v2.0.0-feat"])
            .unwrap()
            .trim(),
        "v2.0.0-feat"
    );
}
