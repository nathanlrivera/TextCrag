use super::harness::*;
use crate::app::workers::{
    load_consistent_push_preview_with, CommitOutcome, GitResult, PushPreviewData,
};
use crate::app::*;
use crag_core::{ActionId, KeymapPreset};
use crag_vcs::CommitGraphRow;
use egui::{Event, Key, Modifiers, Pos2};
use std::process::Command;
use std::time::{Duration, Instant};

fn try_git(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    crate::test_support::apply_no_window(&mut cmd);
    let out = cmd
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .expect("spawn git");
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

fn run_git(cwd: &Path, args: &[&str]) -> String {
    try_git(cwd, args)
        .unwrap_or_else(|err| panic!("git {args:?} failed in {}: {err}", cwd.display()))
}

fn is_msys_sandbox_block(bare_dir: &Path, err: &str) -> bool {
    err.contains("NtCreateDirectoryObject")
        || (cfg!(windows)
            && bare_dir.is_dir()
            && err.contains("Could not read from remote repository"))
}

fn find_vseps_near_y(out: &egui::FullOutput, col: egui::Color32, y: f32) -> Vec<f32> {
    fn walk(shape: &egui::Shape, col: egui::Color32, y: f32, xs: &mut Vec<f32>) {
        match shape {
            egui::Shape::LineSegment { points, stroke } => {
                if stroke.color == col
                    && (points[0].x - points[1].x).abs() < 0.5
                    && (points[1].y - points[0].y).abs() >= 10.0
                    && (f32::midpoint(points[0].y, points[1].y) - y).abs() < 8.0
                {
                    xs.push(points[0].x);
                }
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    walk(s, col, y, xs);
                }
            }
            _ => {}
        }
    }
    let mut xs = Vec::new();
    for cs in &out.shapes {
        walk(&cs.shape, col, y, &mut xs);
    }
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < 1.0);
    xs
}

fn sample_commit_row(oid: &str, summary: &str) -> CommitGraphRow {
    CommitGraphRow {
        oid: oid.to_string(),
        short_oid: oid.chars().take(7).collect(),
        parents: vec![],
        author: "Dev".to_string(),
        email: "dev@example.com".to_string(),
        timestamp: 1_700_000_000,
        summary: summary.to_string(),
        message: summary.to_string(),
        refs: vec![],
        lane: 0,
        max_lanes: 1,
        edges: vec![],
        color_idx: 0,
    }
}

#[test]
fn git_remote_sync_toolbars_and_status_bar_end_to_end() {
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    let branch = ws.current_branch();

    let bare_dir = tempfile::tempdir().unwrap();
    run_git(bare_dir.path(), &["init", "--bare"]);
    let bare_str = bare_dir.path().to_string_lossy().into_owned();
    run_git(dir.path(), &["remote", "add", "origin", &bare_str]);

    // Explicitly track whether real bare-remote transport ran or the Windows AppContainer fallback
    // (which avoids MSYS2 sh.exe and verifies Fetch -> NetworkFinished -> refresh propagation).
    enum TransportMode {
        BareRemote,
        LocalUpstreamRefFallback { next_oid: String },
    }
    let mode = match try_git(dir.path(), &["push", "-u", "origin", &branch]) {
        Ok(_) => {
            for i in 1..=2 {
                let f = dir.path().join(format!("local_{i}.txt"));
                std::fs::write(&f, format!("local {i}\n")).unwrap();
                run_git(dir.path(), &["add", &format!("local_{i}.txt")]);
                run_git(dir.path(), &["commit", "-m", &format!("local commit {i}")]);
            }
            let peer_dir = tempfile::tempdir().unwrap();
            let peer_str = peer_dir.path().to_string_lossy().into_owned();
            run_git(dir.path(), &["clone", &bare_str, &peer_str]);
            run_git(peer_dir.path(), &["config", "user.name", "Peer"]);
            run_git(
                peer_dir.path(),
                &["config", "user.email", "peer@example.com"],
            );
            std::fs::write(peer_dir.path().join("remote_1.txt"), "remote 1\n").unwrap();
            run_git(peer_dir.path(), &["add", "remote_1.txt"]);
            run_git(peer_dir.path(), &["commit", "-m", "remote commit 1"]);
            run_git(peer_dir.path(), &["push", "origin", &branch]);
            TransportMode::BareRemote
        }
        Err(err) if is_msys_sandbox_block(bare_dir.path(), &err) => {
            run_git(dir.path(), &["remote", "remove", "origin"]);
            let base_oid = run_git(dir.path(), &["rev-parse", "HEAD"])
                .trim()
                .to_string();
            run_git(dir.path(), &["branch", "upstream-ref", &base_oid]);
            run_git(dir.path(), &["checkout", "-b", "remote-stage", &base_oid]);
            std::fs::write(dir.path().join("remote_1.txt"), "remote 1\n").unwrap();
            run_git(dir.path(), &["add", "remote_1.txt"]);
            run_git(dir.path(), &["commit", "-m", "remote commit 1"]);
            let next_oid = run_git(dir.path(), &["rev-parse", "HEAD"])
                .trim()
                .to_string();
            run_git(dir.path(), &["checkout", &branch]);
            run_git(dir.path(), &["branch", "-D", "remote-stage"]);
            run_git(
                dir.path(),
                &["branch", "--set-upstream-to=upstream-ref", &branch],
            );
            for i in 1..=2 {
                let f = dir.path().join(format!("local_{i}.txt"));
                std::fs::write(&f, format!("local {i}\n")).unwrap();
                run_git(dir.path(), &["add", &format!("local_{i}.txt")]);
                run_git(dir.path(), &["commit", "-m", &format!("local commit {i}")]);
            }
            TransportMode::LocalUpstreamRefFallback { next_oid }
        }
        Err(err) => panic!("unexpected git push -u failure: {err}"),
    };

    std::fs::write(&main_rs, "fn main() {\n    println!(\"dirty\");\n}\n").unwrap();

    let cfg = AppConfig {
        keymap_onboarded: true,
        auto_save_on_focus_loss: false,
        auto_save_idle_enabled: false,
        ..Default::default()
    };
    let pal = ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.left_panel_width = 400.0;
    app.panels.open_bottom_tw = Some(ToolWindowId::GitLog);
    app.panels.bottom_panel_height = 240.0;
    assert_eq!(app.vcs.cached_ahead_behind, (2, 0));

    let ctx = make_ctx();
    let (w, h) = (1400.0, 900.0);
    let _ = run_frame(&ctx, &mut app, make_raw(w, h));
    let frame = run_frame(&ctx, &mut app, make_raw(w, h));

    let git_r = find_text_rect_where(&frame, "Git:", |r| r.min.y > h - 38.0).expect("Git pill");
    assert!(
        find_text_rect_where(&frame, "2", |r| r.min.y > h - 38.0 && r.min.x > git_r.max.x)
            .is_some(),
        "Status bar must show numeric ahead badge 2 beside Push vector icon"
    );
    assert!(
        find_text_rect_where(&frame, "↓", |r| r.min.y > h - 38.0).is_none()
            && find_text_rect_where(&frame, "↑", |r| r.min.y > h - 38.0).is_none(),
        "Status bar must not duplicate Unicode arrow glyphs beside vector icons"
    );

    let btn_w = pal.m.row_h.max((pal.m.icon_sz + 12.0).round());
    let ref_r = find_text_rect_where(&frame, "Refresh", |r| r.min.x < 420.0 && r.min.y < 240.0)
        .expect("Commit toolbar Refresh label");
    let commit_sep = find_vseps_near_y(&frame, pal.border_dark, ref_r.center().y)
        .into_iter()
        .find(|&x| x > ref_r.max.x)
        .expect("Separator after Commit Refresh");
    let c_fetch = Pos2::new(commit_sep + 4.0 + btn_w * 0.5, ref_r.center().y);
    let c_pull = Pos2::new(c_fetch.x + btn_w + 4.0, ref_r.center().y);
    let c_push = Pos2::new(c_pull.x + btn_w + 4.0, ref_r.center().y);

    match &mode {
        TransportMode::BareRemote => {}
        TransportMode::LocalUpstreamRefFallback { next_oid } => {
            run_git(
                dir.path(),
                &["update-ref", "refs/heads/upstream-ref", next_oid],
            );
        }
    }
    let _ = send_click(&ctx, &mut app, c_fetch, w, h);
    let after_fetch = run_frame(&ctx, &mut app, make_raw(w, h));
    assert_eq!(app.vcs.cached_ahead_behind, (2, 1));
    if matches!(mode, TransportMode::BareRemote) {
        let fetched_oid = run_git(dir.path(), &["rev-parse", &format!("origin/{branch}")]);
        assert!(!fetched_oid.trim().is_empty());
    }
    let git_r2 =
        find_text_rect_where(&after_fetch, "Git:", |r| r.min.y > h - 38.0).expect("Git pill");
    let sb_down = find_text_rect_where(&after_fetch, "1", |r| {
        r.min.y > h - 38.0 && r.min.x > git_r2.max.x
    })
    .expect("Status bar behind badge 1");
    let sb_up = find_text_rect_where(&after_fetch, "2", |r| {
        r.min.y > h - 38.0 && r.min.x > sb_down.max.x
    })
    .expect("Status bar ahead badge 2");

    // Click Commit toolbar Pull -> opens UpdateProjectDialog.
    let _ = send_click(&ctx, &mut app, c_pull, w, h);
    assert!(app.modals.update_dialog.open);
    let _ = send_click(&ctx, &mut app, c_push, w, h);
    assert!(!app.modals.push_dialog.open);
    app.modals.update_dialog.open = false;
    let _ = run_frame(&ctx, &mut app, make_raw(w, h));

    // Click Commit toolbar Push -> opens PushDialog with loaded preview matching HEAD.
    let _ = send_click(&ctx, &mut app, c_push, w, h);
    assert!(app.modals.push_dialog.open);
    assert!(!app.modals.push_dialog.loading);
    assert_eq!(app.modals.push_dialog.outgoing.len(), 2);
    assert!(app.modals.push_dialog.head_oid.is_some());
    app.modals.push_dialog.open = false;
    let frame2 = run_frame(&ctx, &mut app, make_raw(w, h));

    // Click Git Log toolbar Pull & Push.
    let fp_r = find_text_rect_where(&frame2, "Filter path", |r| r.min.y > h - 340.0)
        .expect("Git Log Filter path hint");
    let log_sep = find_vseps_near_y(&frame2, pal.border_dark, fp_r.center().y)
        .into_iter()
        .last()
        .expect("Separator left of Git Log Refresh");
    let g_push = Pos2::new(log_sep - 4.0 - btn_w * 0.5, fp_r.center().y);
    let g_pull = Pos2::new(g_push.x - btn_w - 4.0, fp_r.center().y);

    let _ = send_click(&ctx, &mut app, g_pull, w, h);
    assert!(app.modals.update_dialog.open);
    app.modals.update_dialog.open = false;
    let _ = run_frame(&ctx, &mut app, make_raw(w, h));

    let _ = send_click(&ctx, &mut app, g_push, w, h);
    assert!(app.modals.push_dialog.open);
    app.modals.push_dialog.open = false;
    let _ = run_frame(&ctx, &mut app, make_raw(w, h));

    // Click status bar numeric badges directly.
    let _ = send_click(&ctx, &mut app, sb_down.center(), w, h);
    assert!(app.modals.update_dialog.open);
    app.modals.update_dialog.open = false;
    let _ = run_frame(&ctx, &mut app, make_raw(w, h));

    let _ = send_click(&ctx, &mut app, sb_up.center(), w, h);
    assert!(app.modals.push_dialog.open);
    app.modals.push_dialog.open = false;
    let _ = run_frame(&ctx, &mut app, make_raw(w, h));

    // In-flight guard blocks dialogs & toolbar/status-bar clicks.
    app.workers.set_git_network_in_flight_for_test(true);
    app.execute_action(&ctx, ActionId::GitPull);
    assert!(!app.modals.update_dialog.open);
    assert!(app.runtime.status_msg.contains("in progress"));
    app.execute_action(&ctx, ActionId::GitPush);
    assert!(!app.modals.push_dialog.open);
    app.workers.set_git_network_in_flight_for_test(false);

    // Custom keyboard shortcut dispatch: binding GitFetch to Ctrl+D triggers Fetch without opening a diff tab.
    app.panels.commit_pane.selected_rel = Some("src/main.rs".into());
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    let mut overrides = HashMap::new();
    overrides.insert("GitFetch".into(), "Ctrl+D".into());
    overrides.insert("CompareFiles".into(), "Ctrl+Alt+Shift+D".into());
    app.keymap = KeymapRegistry::from_preset(KeymapPreset::Standard, &overrides);
    app.diff_merge.diff_tabs.clear();
    app.workers.set_sync_mode(false);
    let mut r_key = make_raw(w, h);
    r_key.events.push(Event::Key {
        key: Key::D,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::CTRL,
    });
    let _ = run_frame(&ctx, &mut app, r_key);
    assert!(
        app.diff_merge.diff_tabs.is_empty(),
        "Pressing Ctrl+D when rebound to GitFetch must not also open a Diff tab"
    );
    assert!(
        app.workers.is_git_network_in_flight() || app.runtime.status_msg.contains("Fetch"),
        "Remapped Ctrl+D must dispatch GitFetch, status={:?}",
        app.runtime.status_msg
    );
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(!app.workers.is_git_network_in_flight());
    drop(mode);
}

#[test]
fn git_sync_lifecycle_branch_poll_stale_preview_modal_deferral_and_worker_recovery() {
    let (dir, main_rs, _lib_rs, ws) = make_git_project();
    let branch = ws.current_branch();
    let base_oid = run_git(dir.path(), &["rev-parse", "HEAD"])
        .trim()
        .to_string();
    run_git(dir.path(), &["branch", "upstream-ref", &base_oid]);
    run_git(
        dir.path(),
        &["branch", "--set-upstream-to=upstream-ref", &branch],
    );

    let cfg = AppConfig {
        keymap_onboarded: true,
        auto_save_on_focus_loss: false,
        auto_save_idle_enabled: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    // No disk-backed buffers open -> once initial egui/startup settle frames finish,
    // the idle repaint timer must still schedule the ~5s branch poll.
    let ctx = make_ctx();
    let mut delay = Duration::ZERO;
    for _ in 0..8 {
        let out_idle = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
        delay = out_idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        if delay > Duration::ZERO {
            break;
        }
    }
    assert!(
        delay > Duration::ZERO && delay <= Duration::from_secs(6),
        "Idle Git repo with zero open buffers must schedule branch poll timer, got {delay:?}"
    );

    // Branch poll propagates divergence directly without calling refresh_git_state.
    std::fs::write(dir.path().join("ahead.txt"), "a\n").unwrap();
    run_git(dir.path(), &["add", "ahead.txt"]);
    run_git(dir.path(), &["commit", "-m", "ahead 1"]);
    app.request_git_branch_poll();
    assert_eq!(app.vcs.cached_ahead_behind, (1, 0));

    // Stale BranchPolled from an older refresh_gen is rejected after refresh_git_state bumps refresh_gen.
    let old_refresh = app.workers.git_refresh_gen();
    let repo_gen = app.workers.git_repo_gen();
    app.workers.bump_git_refresh_gen();
    app.apply_git_result(GitResult::BranchPolled {
        refresh_gen: old_refresh,
        repo_gen,
        branch: "stale-branch".into(),
        ahead_behind: (99, 99),
        repo_valid: true,
        status_ok: true,
    });
    assert_eq!(app.vcs.cached_branch.as_deref(), Some(branch.as_str()));
    assert_eq!(app.vcs.cached_ahead_behind, (1, 0));

    // Overdue branch poll timer is suppressed while a branch poll is already in flight (no 20Hz spam).
    app.workers.set_branch_poll_in_flight_for_test(true);
    app.runtime.last_branch_poll = Instant::now() - Duration::from_secs(60);
    let mut in_flight_delay = Duration::ZERO;
    for _ in 0..6 {
        let out_if = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
        in_flight_delay = out_if.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        if in_flight_delay > Duration::from_secs(1) {
            break;
        }
    }
    assert!(
        in_flight_delay > Duration::from_secs(1),
        "Idle repo with branch poll already in flight must not schedule 50ms overdue repaints, got {in_flight_delay:?}"
    );
    app.workers.set_branch_poll_in_flight_for_test(false);

    // Transient branch poll failure preserves attached repo, cached metadata, and user commit draft.
    app.panels.commit_pane.message = "WIP commit draft".into();
    app.apply_git_result(GitResult::BranchPolled {
        refresh_gen: app.workers.git_refresh_gen(),
        repo_gen: app.workers.git_repo_gen(),
        branch: String::new(),
        ahead_behind: (0, 0),
        repo_valid: true,
        status_ok: false,
    });
    assert!(app.vcs.git.is_some());
    assert_eq!(app.vcs.cached_branch.as_deref(), Some(branch.as_str()));
    assert_eq!(app.vcs.cached_ahead_behind, (1, 0));
    assert_eq!(app.panels.commit_pane.message, "WIP commit draft");

    // Stale PushPreview rejection & clearing old outgoing list while loading.
    app.workers.set_sync_mode(false);
    app.modals.push_dialog.outgoing = vec![sample_commit_row("aaaaaaa", "old branch commit")];
    app.open_push_dialog();
    assert!(app.modals.push_dialog.open);
    assert!(app.modals.push_dialog.loading);
    assert!(
        app.modals.push_dialog.outgoing.is_empty(),
        "open_push_dialog must clear previous branch outgoing preview immediately"
    );
    let cur_preview_gen = app.modals.push_dialog.preview_gen;
    app.apply_git_result(GitResult::PushPreviewLoaded {
        repo_gen: app.workers.git_repo_gen(),
        preview_gen: cur_preview_gen.saturating_sub(1),
        result: Ok(PushPreviewData {
            branch: "branch-a".into(),
            head_oid: "1111111".into(),
            destination: None,
            publish_destination: None,
            has_upstream: false,
            outgoing: vec![sample_commit_row("1111111", "stale commit")],
        }),
    });
    assert!(app.modals.push_dialog.loading);
    assert!(app.modals.push_dialog.outgoing.is_empty());
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(!app.modals.push_dialog.loading);
    assert!(app.modals.push_dialog.destination.is_some());
    assert!(app.modals.push_dialog.can_confirm());
    assert_eq!(app.modals.push_dialog.outgoing.len(), 1);

    // Failed Push preview keeps Push button rendered (visually disabled) and blocks confirmation.
    app.apply_git_result(GitResult::PushPreviewLoaded {
        repo_gen: app.workers.git_repo_gen(),
        preview_gen: app.modals.push_dialog.preview_gen,
        result: Err("git status failed transiently".into()),
    });
    assert!(!app.modals.push_dialog.loading);
    assert!(app.modals.push_dialog.preview_failed);
    assert!(!app.modals.push_dialog.can_confirm());
    assert!(app.modals.push_dialog.head_oid.is_none());
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let out_push_err = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let push_btn_pos = crate::test_support::find_exact_pos(&out_push_err, "Push")
        .expect("Disabled Push button must remain visible when Push preview fails");
    let _ = send_click(&ctx, &mut app, push_btn_pos, 1200.0, 800.0);
    assert!(
        app.modals.push_dialog.open,
        "Clicking disabled Push after preview failure must not confirm or close PushDialog"
    );
    assert!(
        !app.workers.is_git_network_in_flight(),
        "Clicking disabled Push after preview failure must not start a Push network job"
    );
    app.modals.push_dialog.open = false;

    // Preview helper unit checks: failed status, failed outgoing, unborn, detached, HEAD@topic, inconsistent retry.
    let mk_st = |br: &str, oid: Option<&str>, detached: bool| crag_vcs::HeadBranchStatus {
        branch: br.into(),
        head_oid: oid.map(str::to_string),
        ahead_behind: (0, 0),
        detached,
        valid_worktree: true,
    };
    assert!(load_consistent_push_preview_with(
        || Err("boom".into()),
        || Ok(crag_vcs::PushPreviewInfo::default())
    )
    .is_err());
    assert!(load_consistent_push_preview_with(
        || Ok(mk_st("main", Some("aaa"), false)),
        || Err("fail".into())
    )
    .is_err());
    assert!(load_consistent_push_preview_with(
        || Ok(mk_st("main (unborn)", None, false)),
        || Ok(crag_vcs::PushPreviewInfo::default())
    )
    .is_err());
    assert!(load_consistent_push_preview_with(
        || Ok(mk_st("HEAD@1234567", Some("1234567"), true)),
        || Ok(crag_vcs::PushPreviewInfo::default())
    )
    .is_err());
    let head_at_branch = load_consistent_push_preview_with(
        || Ok(mk_st("HEAD@topic", Some("abcdef1"), false)),
        || Ok(crag_vcs::PushPreviewInfo::default()),
    )
    .expect("Valid local branch named HEAD@topic must not be rejected as detached");
    assert_eq!(head_at_branch.branch, "HEAD@topic");
    let mut seq = [
        mk_st("main", Some("111"), false),
        mk_st("main", Some("222"), false),
        mk_st("main", Some("333"), false),
    ]
    .into_iter();
    assert!(load_consistent_push_preview_with(
        || Ok(seq.next().unwrap()),
        || Ok(crag_vcs::PushPreviewInfo::default())
    )
    .is_err());

    // Commit & Push continuation defers while another modal is open instead of stacking dialogs.
    app.workers.set_sync_mode(true);
    app.modals.update_dialog.open = true;
    app.apply_git_result(GitResult::CommitFinished {
        repo_gen: app.workers.git_repo_gen(),
        amend: false,
        also_push: true,
        outcome: CommitOutcome::Committed("abcdef123456".into()),
    });
    assert!(app.modals.update_dialog.open);
    assert!(!app.modals.push_dialog.open);
    assert!(app.modals.pending_push_dialog_after_commit);
    // Closing UpdateProjectDialog drains the deferred Push dialog on the next frame.
    app.modals.update_dialog.open = false;
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(!app.modals.pending_push_dialog_after_commit);
    assert!(app.modals.push_dialog.open);
    app.modals.push_dialog.open = false;

    // Successful Fetch and Push do NOT reload clean open buffers; Pull DOES.
    app.open_file_at(&main_rs, Some(0), Some(0));
    let bid = app.active_buffer_id().unwrap();
    let before_text = app.workspace.vfs.get(bid).unwrap().text();
    let disk_updated = format!("{before_text}// external edit after open\n");
    std::fs::write(&main_rs, &disk_updated).unwrap();
    // Keep last_fs_poll fresh so only NetworkFinished could trigger a reload here.
    app.runtime.last_fs_poll = Instant::now();
    for op in ["Fetch", "Push"] {
        app.apply_git_result(GitResult::NetworkFinished {
            repo_gen: app.workers.git_repo_gen(),
            op,
            result: Ok(String::new()),
        });
        assert_eq!(
            app.workspace.vfs.get(bid).unwrap().text(),
            before_text,
            "Successful {op} must not reload clean editor buffers from disk"
        );
    }
    app.apply_git_result(GitResult::NetworkFinished {
        repo_gen: app.workers.git_repo_gen(),
        op: "Pull",
        result: Ok(String::new()),
    });
    assert_eq!(
        app.workspace.vfs.get(bid).unwrap().text(),
        disk_updated,
        "Successful Pull must reload clean editor buffers from disk"
    );

    // Cross-repo busy note names originating repo when repo_gen changes, and stale completion is discarded.
    let origin_gen = app.workers.git_repo_gen();
    app.workers
        .set_git_network_in_flight_origin_for_test(origin_gen, "OriginRepo");
    assert_eq!(
        app.workers.git_network_busy_note().as_deref(),
        Some("Git network operation in progress")
    );
    app.workers.bump_git_repo_gen();
    assert_eq!(
        app.workers.git_network_busy_note().as_deref(),
        Some("Git network operation in progress (OriginRepo)")
    );
    app.runtime.status_msg = "RepoB ready".into();
    app.apply_git_result(GitResult::NetworkFinished {
        repo_gen: origin_gen,
        op: "Fetch",
        result: Err("stale error from OriginRepo".into()),
    });
    assert_eq!(app.runtime.status_msg, "RepoB ready");
    assert!(
        !app.modals.git_error_dialog.open,
        "Stale network error from previous repo must not open Git Error dialog"
    );
    app.workers.set_git_network_in_flight_for_test(false);

    // Disconnected Git worker: auto-respawns when spawn succeeds, surfaces error & clears progress on failure.
    app.workers.set_sync_mode(false);
    app.workers.break_git_worker_channel_for_test(true);
    app.request_git_fetch();
    assert!(!app.workers.is_git_network_in_flight());
    assert!(
        app.runtime.status_msg.contains("unavailable"),
        "Expected worker unavailable error, got {:?}",
        app.runtime.status_msg
    );
    // Opening Push dialog when worker respawn fails leaves Push fail-closed.
    app.open_push_dialog();
    assert!(app.modals.push_dialog.open);
    assert!(!app.modals.push_dialog.loading);
    assert!(app.modals.push_dialog.preview_failed);
    assert!(!app.modals.push_dialog.can_confirm());
    app.modals.push_dialog.open = false;

    app.workers.break_git_worker_channel_for_test(false);
    app.request_git_fetch();
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(!app.workers.is_git_network_in_flight());

    // Post-submission worker crash clears busy tracking, fails loading PushDialog, and surfaces error.
    app.workers.set_git_network_in_flight_for_test(true);
    app.modals.push_dialog.begin_loading(branch.clone(), 99);
    app.workers.simulate_post_submit_git_worker_crash_for_test();
    app.drain_background_results();
    assert!(!app.workers.is_git_network_in_flight());
    assert!(!app.modals.push_dialog.loading);
    assert!(app.modals.push_dialog.preview_failed);
    assert!(!app.modals.push_dialog.can_confirm());
    assert!(
        app.runtime.status_msg.contains("terminated unexpectedly"),
        "Expected crash error in status_msg, got {:?}",
        app.runtime.status_msg
    );
    app.modals.push_dialog.open = false;
    // Subsequent submission spawns a fresh worker cleanly (also drain the follow-up RefreshState).
    app.request_git_fetch();
    for _ in 0..4 {
        assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
        app.drain_background_results();
    }
    assert!(!app.workers.is_git_network_in_flight());

    // Non-network submit racing ahead of drain after worker crash still reconciles network busy tracking.
    app.runtime.status_msg.clear();
    app.workers.set_git_network_in_flight_for_test(true);
    app.workers.simulate_post_submit_git_worker_crash_for_test();
    app.request_git_branch_poll();
    assert!(
        !app.workers.is_git_network_in_flight(),
        "Evicting a dead worker during a non-network submit must clear orphaned network_in_flight_count"
    );
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    app.drain_background_results();
    assert!(
        app.runtime.status_msg.contains("terminated unexpectedly"),
        "Queued WorkerDisconnected must surface after non-network respawn, got {:?}",
        app.runtime.status_msg
    );

    // End-to-end remapped Ctrl+Enter -> GitFetch with genuine Tab focus on the enabled Commit button
    // dispatches Fetch without synthesizing a button click or creating an unintended commit.
    app.workers.set_sync_mode(true);
    let head_before_ctrl_enter = run_git(dir.path(), &["rev-parse", "HEAD"]);
    std::fs::write(&main_rs, "fn main() { /* uncommitted */ }\n").unwrap();
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    app.refresh_git_state();
    app.panels.commit_pane.message = "Must not commit on remapped Ctrl+Enter".into();
    let commit_enter_str = if cfg!(target_os = "macos") {
        "Cmd+Enter"
    } else {
        "Ctrl+Enter"
    };
    let commit_enter_mods = if cfg!(target_os = "macos") {
        Modifiers::MAC_CMD
    } else {
        Modifiers::CTRL
    };
    let mut ce_overrides = HashMap::new();
    ce_overrides.insert("GitFetch".into(), commit_enter_str.into());
    app.keymap = KeymapRegistry::from_preset(KeymapPreset::Standard, &ce_overrides);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let out_ce0 = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let mut ce_texts = Vec::new();
    crate::test_support::collect_text_rects(&out_ce0.shapes, &mut ce_texts);
    let msg_pos = ce_texts
        .iter()
        .find(|(t, r)| t.contains("Must not commit on remapped Ctrl+Enter") && r.max.x < 500.0)
        .map(|(_, r)| r.center())
        .expect("Commit message box text");
    let commit_btn_pos = ce_texts
        .iter()
        .filter(|(t, r)| t.trim() == "Commit" && r.center().y > 400.0)
        .max_by(|a, b| a.1.center().y.total_cmp(&b.1.center().y))
        .map(|(_, r)| r.center())
        .expect("Enabled Commit button near bottom of Commit pane");
    let _ = send_click(&ctx, &mut app, msg_pos, 1200.0, 800.0);
    let msg_focus_id = ctx
        .memory(egui::Memory::focused)
        .expect("Commit message box must hold focus after click");
    let mut r_tab = make_raw(1200.0, 800.0);
    r_tab.events.push(Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_tab);
    let commit_btn_id = ctx
        .memory(egui::Memory::focused)
        .expect("Tab from Commit message box must move focus to the enabled Commit button");
    assert_ne!(commit_btn_id, msg_focus_id);
    assert!(
        egui::text_edit::TextEditState::load(&ctx, commit_btn_id).is_none(),
        "Focused Commit button must be a non-text button widget, not a TextEdit"
    );
    let commit_btn_resp = ctx
        .read_response(commit_btn_id)
        .expect("Focused Commit button response");
    assert!(
        commit_btn_resp.rect.contains(commit_btn_pos),
        "Tab from Commit message box must focus the enabled Commit button at {commit_btn_pos:?}, got {:?}",
        commit_btn_resp.rect
    );
    app.runtime.status_msg.clear();
    app.workers.set_sync_mode(false);
    let mut r_ce = make_raw(1200.0, 800.0);
    r_ce.events = vec![
        Event::ModifiersChanged(commit_enter_mods),
        Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: commit_enter_mods,
        },
    ];
    let _ = run_frame(&ctx, &mut app, r_ce);
    for _ in 0..4 {
        assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
        app.drain_background_results();
    }
    assert_eq!(
        run_git(dir.path(), &["rev-parse", "HEAD"]),
        head_before_ctrl_enter,
        "Remapped Ctrl+Enter -> GitFetch must not create an unintended commit even when Commit button is focused"
    );
    assert!(
        app.runtime.status_msg.contains("Fetch"),
        "Remapped Ctrl+Enter must dispatch GitFetch, status={:?}",
        app.runtime.status_msg
    );
    assert_eq!(
        ctx.memory(egui::Memory::focused),
        Some(commit_btn_id),
        "Consuming mapped Ctrl+Enter must preserve keyboard focus on the Commit button"
    );
    let mut se_overrides = HashMap::new();
    se_overrides.insert("GitFetch".into(), "Shift+Enter".into());
    app.keymap = KeymapRegistry::from_preset(KeymapPreset::Standard, &se_overrides);
    app.runtime.status_msg.clear();
    let mut r_se = make_raw(1200.0, 800.0);
    r_se.events = vec![
        Event::ModifiersChanged(Modifiers::SHIFT),
        Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        },
    ];
    let _ = run_frame(&ctx, &mut app, r_se);
    for _ in 0..4 {
        assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
        app.drain_background_results();
    }
    assert_eq!(
        run_git(dir.path(), &["rev-parse", "HEAD"]),
        head_before_ctrl_enter,
        "Remapped Shift+Enter -> GitFetch must not click the Tab-focused Commit button"
    );
    assert!(
        app.runtime.status_msg.contains("Fetch"),
        "Remapped Shift+Enter must dispatch GitFetch on a Tab-focused button, status={:?}",
        app.runtime.status_msg
    );

    // Remapped Shift+Space -> GitFetch with editor focus suppresses accompanying Event::Text(" ").
    app.open_file_at(&main_rs, Some(0), Some(0));
    let ed_bid = app.active_buffer_id().expect("open main.rs buffer");
    let ed_text_before = app.workspace.vfs.get(ed_bid).unwrap().text();
    let ed_dirty_before = app.workspace.vfs.get(ed_bid).unwrap().is_dirty();
    crate::theme::clear_egui_focus(&ctx);
    app.panels.focus = FocusTarget::Editor;
    let mut ss_overrides = HashMap::new();
    ss_overrides.insert("GitFetch".into(), "Shift+Space".into());
    app.keymap = KeymapRegistry::from_preset(KeymapPreset::Standard, &ss_overrides);
    app.runtime.status_msg.clear();
    let mut r_ss = make_raw(1200.0, 800.0);
    r_ss.events = vec![
        Event::ModifiersChanged(Modifiers::SHIFT),
        Event::Key {
            key: Key::Space,
            physical_key: Some(Key::Space),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        },
        Event::Text(" ".into()),
    ];
    let _ = run_frame(&ctx, &mut app, r_ss);
    for _ in 0..4 {
        assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
        app.drain_background_results();
    }
    assert!(
        app.runtime.status_msg.contains("Fetch"),
        "Remapped Shift+Space must dispatch GitFetch, status={:?}",
        app.runtime.status_msg
    );
    assert_eq!(
        app.workspace.vfs.get(ed_bid).unwrap().text(),
        ed_text_before,
        "Remapped Shift+Space -> GitFetch must not insert a stray space into the editor buffer"
    );
    assert_eq!(
        app.workspace.vfs.get(ed_bid).unwrap().is_dirty(),
        ed_dirty_before
    );

    // Commit submission shortcut label reflects default, remapped Enter, and unavailable states
    // via KeyChord::display() without ever advertising the Ctrl+K / Cmd+K panel-toggle binding.
    let expected_default_sc = if cfg!(target_os = "macos") {
        "Cmd+Enter"
    } else {
        "Ctrl+Enter"
    };
    let km_default = KeymapRegistry::from_preset(KeymapPreset::Standard, &HashMap::new());
    assert_eq!(
        crate::input::default_commit_enter_shortcut_label(&km_default).as_deref(),
        Some(expected_default_sc),
        "Default commit submission label must be the Enter chord, never Ctrl+K/Cmd+K"
    );
    let mut gc_remap = HashMap::new();
    gc_remap.insert("GitCommit".into(), "Alt+Enter".into());
    let km_gc_remap = KeymapRegistry::from_preset(KeymapPreset::Standard, &gc_remap);
    assert_eq!(
        crate::input::default_commit_enter_shortcut_label(&km_gc_remap).as_deref(),
        Some("Alt+Enter")
    );
    let mut gc_taken = HashMap::new();
    gc_taken.insert("GitFetch".into(), expected_default_sc.into());
    let km_gc_taken = KeymapRegistry::from_preset(KeymapPreset::Standard, &gc_taken);
    assert_eq!(
        crate::input::default_commit_enter_shortcut_label(&km_gc_taken),
        None
    );

    // Default keymap Shift+Enter (StartNewLineBelow) on a Tab-focused Commit button must neither
    // click the Commit button nor modify the background editor buffer.
    app.keymap = km_default;
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.focus = FocusTarget::ToolWindow(ToolWindowId::Commit);
    let out_def0 = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let mut def_texts = Vec::new();
    crate::test_support::collect_text_rects(&out_def0.shapes, &mut def_texts);
    let def_msg_pos = def_texts
        .iter()
        .find(|(t, r)| t.contains("Must not commit on remapped Ctrl+Enter") && r.max.x < 500.0)
        .map(|(_, r)| r.center())
        .expect("Commit message box text for default Shift+Enter check");
    let _ = send_click(&ctx, &mut app, def_msg_pos, 1200.0, 800.0);
    let mut r_def_tab = make_raw(1200.0, 800.0);
    r_def_tab.events.push(Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    let _ = run_frame(&ctx, &mut app, r_def_tab);
    let def_btn_id = ctx
        .memory(egui::Memory::focused)
        .expect("Tab must focus Commit button");
    assert!(egui::text_edit::TextEditState::load(&ctx, def_btn_id).is_none());
    let mut r_def_se = make_raw(1200.0, 800.0);
    r_def_se.events = vec![
        Event::ModifiersChanged(Modifiers::SHIFT),
        Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        },
        Event::Text("\n".into()),
    ];
    let _ = run_frame(&ctx, &mut app, r_def_se);
    for _ in 0..4 {
        assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
        app.drain_background_results();
    }
    assert_eq!(
        run_git(dir.path(), &["rev-parse", "HEAD"]),
        head_before_ctrl_enter,
        "Default Shift+Enter on Tab-focused Commit button must not synthesize a commit click"
    );
    assert_eq!(
        app.workspace.vfs.get(ed_bid).unwrap().text(),
        ed_text_before,
        "Default Shift+Enter (StartNewLineBelow) on Tab-focused Commit button must not edit background buffer"
    );
    assert_eq!(
        app.workspace.vfs.get(ed_bid).unwrap().is_dirty(),
        ed_dirty_before
    );

    // Pinning amend_target_oid on Amend activation prevents silently retargeting an in-progress
    // amend of commit A onto commit B (both across a failed lookup and after successful recovery)
    // and across a direct successful replacement B -> C until the user explicitly unchecks and
    // re-enables Amend, while preserving both drafts across rendered frames.
    let make_snap = |app: &TextCragApp,
                     head_oid: &str,
                     head_commit: Option<(String, String)>,
                     head_commit_ok: bool| {
        GitResult::StateRefreshed(Box::new(workers::GitStateSnapshot {
            refresh_gen: app.workers.git_refresh_gen(),
            repo_gen: app.workers.git_repo_gen(),
            repo_valid: true,
            status_ok: true,
            current_branch: branch.clone(),
            ahead_behind: (1, 0),
            vcs_statuses: HashMap::new(),
            head_oid: Some(head_oid.into()),
            head_commit,
            head_commit_ok,
            is_merging: false,
            is_cherry_picking: false,
            is_reverting: false,
            has_unresolved_conflicts: false,
            changed_files: vec![crag_vcs::ChangedFileEntry {
                rel_path: "src/main.rs".into(),
                abs_path: main_rs.clone(),
                status: FileVcsStatus::Modified,
                is_staged: true,
                has_unstaged: false,
                head_text: String::new(),
                working_text: String::new(),
                hunks: Vec::new(),
            }],
            head_diff_updates: Vec::new(),
            head_image_diff_updates: Vec::new(),
            head_diff_staged: Vec::new(),
            branches: None,
            commit_graph_rows: None,
            selected_commit_oid: None,
            selected_commit_files: None,
        }))
    };
    let oid_a = "aaaaaaa111111111111111111111111111111111";
    let oid_b = "bbbbbbb222222222222222222222222222222222";
    let oid_c = "ccccccc333333333333333333333333333333333";
    app.workers.set_sync_mode(true);
    app.panels.open_left_tw = Some(ToolWindowId::Commit);
    app.panels.commit_pane.amend = false;
    app.panels.commit_pane.amend_target_oid = None;
    app.panels.commit_pane.head_oid = Some(oid_a.into());
    app.panels.commit_pane.head_commit = Some(("aaaaaaa".into(), "commit A".into()));
    app.panels.commit_pane.head_commit_unverified = false;
    app.panels.commit_pane.message = "Original draft before A".into();
    app.panels.commit_pane.set_amend(true);
    assert_eq!(
        app.panels.commit_pane.amend_target_oid.as_deref(),
        Some(oid_a)
    );
    app.panels.commit_pane.message = "Amend commit A".into();
    app.panels
        .commit_pane
        .checked_files
        .insert("src/main.rs".into());
    assert!(app.panels.commit_pane.can_commit());

    // 1. Failed HEAD lookup after external advance A -> B.
    let snap_b_fail = make_snap(&app, oid_b, None, false);
    app.apply_git_result(snap_b_fail);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.panels.commit_pane.amend);
    assert!(
        app.panels.commit_pane.head_commit.is_none(),
        "Stale commit A metadata must be cleared when HEAD changed to unverified commit B"
    );
    assert!(app.panels.commit_pane.head_commit_unverified);
    assert!(app.panels.commit_pane.is_amend_target_stale());
    assert!(
        !app.panels.commit_pane.can_commit(),
        "Amend must be disabled while HEAD commit metadata is unverified (even with checked files)"
    );
    assert_eq!(app.panels.commit_pane.message, "Amend commit A");
    assert_eq!(
        app.panels.commit_pane.pre_amend_draft.as_deref(),
        Some("Original draft before A")
    );
    app.runtime.status_msg.clear();
    app.request_git_commit(vec![], HashSet::new(), "Amend commit A".into(), true, false);
    assert!(
        app.runtime.status_msg.contains("Amend blocked"),
        "request_git_commit must block unverified/stale amend, status={:?}",
        app.runtime.status_msg
    );
    assert_eq!(
        run_git(dir.path(), &["rev-parse", "HEAD"]),
        head_before_ctrl_enter
    );

    // 2. Successful recovery refresh for B keeps A pinned and still blocks Amend.
    let snap_b_ok = make_snap(
        &app,
        oid_b,
        Some(("bbbbbbb".into(), "commit B".into())),
        true,
    );
    app.apply_git_result(snap_b_ok);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.panels.commit_pane.amend);
    assert!(!app.panels.commit_pane.head_commit_unverified);
    assert!(app.panels.commit_pane.is_amend_target_stale());
    assert!(
        !app.panels.commit_pane.can_commit(),
        "Successful recovery refresh for B must keep stale Amend of A blocked"
    );
    assert_eq!(app.panels.commit_pane.message, "Amend commit A");
    assert_eq!(
        app.panels.commit_pane.pre_amend_draft.as_deref(),
        Some("Original draft before A")
    );
    app.runtime.status_msg.clear();
    app.request_git_commit(vec![], HashSet::new(), "Amend commit A".into(), true, false);
    assert!(
        app.runtime
            .status_msg
            .contains("Amend blocked: HEAD changed"),
        "request_git_commit must block stale amend after B recovery, status={:?}",
        app.runtime.status_msg
    );
    assert_eq!(
        run_git(dir.path(), &["rev-parse", "HEAD"]),
        head_before_ctrl_enter
    );

    // 3. Explicit uncheck + re-enable pins B; direct successful refresh B -> C blocks Amend.
    app.panels.commit_pane.set_amend(false);
    assert_eq!(
        app.panels.commit_pane.message, "Amend commit A",
        "Unchecking a stale Amend must preserve the edited draft"
    );
    app.panels.commit_pane.message = "Original draft before B".into();
    app.panels.commit_pane.set_amend(true);
    assert_eq!(
        app.panels.commit_pane.amend_target_oid.as_deref(),
        Some(oid_b)
    );
    app.panels.commit_pane.message = "Amend commit B".into();
    assert!(!app.panels.commit_pane.is_amend_target_stale());
    assert!(app.panels.commit_pane.can_commit());
    let snap_c_ok = make_snap(
        &app,
        oid_c,
        Some(("ccccccc".into(), "commit C".into())),
        true,
    );
    app.apply_git_result(snap_c_ok);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert!(app.panels.commit_pane.amend);
    assert!(app.panels.commit_pane.is_amend_target_stale());
    assert!(
        !app.panels.commit_pane.can_commit(),
        "Direct successful HEAD replacement B -> C must block Amend of B"
    );
    assert_eq!(app.panels.commit_pane.message, "Amend commit B");
    assert_eq!(
        app.panels.commit_pane.pre_amend_draft.as_deref(),
        Some("Original draft before B")
    );
    app.runtime.status_msg.clear();
    app.request_git_commit(vec![], HashSet::new(), "Amend commit B".into(), true, false);
    assert!(
        app.runtime
            .status_msg
            .contains("Amend blocked: HEAD changed"),
        "request_git_commit must block stale amend after direct B -> C refresh, status={:?}",
        app.runtime.status_msg
    );
    assert_eq!(
        run_git(dir.path(), &["rev-parse", "HEAD"]),
        head_before_ctrl_enter
    );

    // Removed `.git` detaches `app.vcs.git`, clears cached PushDialog destination bytes, and
    // preserves BOTH message and pre_amend_draft across subsequent rendered Commit pane frames
    // (normalize_amend_state must not wipe pre_amend_draft).
    app.workers.set_sync_mode(true);
    let sample_dest = crag_vcs::PushDestination {
        remote: "origin".into(),
        remote_ref: format!("refs/heads/{branch}"),
        push_urls: vec![b"https://user:s3cr3t@example.com/repo.git".to_vec()],
    };
    app.modals.push_dialog.open = true;
    app.modals.push_dialog.branch = branch.clone();
    app.modals.push_dialog.head_oid = Some(oid_c.into());
    app.modals.push_dialog.destination = Some(sample_dest.clone());
    app.modals.push_dialog.preview_gen = 7;
    app.panels.commit_pane.amend = true;
    app.panels.commit_pane.message = "Keep my amended draft".into();
    app.panels.commit_pane.pre_amend_draft = Some("Keep my original draft".into());
    let moved_git = dir.path().join("dot_git_removed");
    std::fs::rename(dir.path().join(".git"), &moved_git).unwrap();
    app.refresh_git_state();
    assert!(app.vcs.git.is_none());
    assert!(app.vcs.cached_branch.is_none());
    assert_eq!(app.vcs.cached_ahead_behind, (0, 0));
    assert!(!app.modals.push_dialog.open);
    assert!(app.modals.push_dialog.head_oid.is_none());
    assert!(app.modals.push_dialog.destination.is_none());
    assert_eq!(app.modals.push_dialog.preview_gen, 0);
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    let _ = run_frame(&ctx, &mut app, make_raw(1200.0, 800.0));
    assert_eq!(app.panels.commit_pane.message, "Keep my amended draft");
    assert_eq!(
        app.panels.commit_pane.pre_amend_draft.as_deref(),
        Some("Keep my original draft")
    );

    // CloseProject also clears PushDialog destination, head_oid, branch, and preview_gen.
    app.modals.push_dialog.open = true;
    app.modals.push_dialog.branch = branch;
    app.modals.push_dialog.head_oid = Some(oid_c.into());
    app.modals.push_dialog.destination = Some(sample_dest);
    app.modals.push_dialog.preview_gen = 9;
    app.execute_action(&ctx, ActionId::CloseProject);
    assert!(!app.modals.push_dialog.open);
    assert!(app.modals.push_dialog.branch.is_empty());
    assert!(app.modals.push_dialog.head_oid.is_none());
    assert!(app.modals.push_dialog.destination.is_none());
    assert_eq!(app.modals.push_dialog.preview_gen, 0);
}
