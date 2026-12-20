use super::harness::*;
use crate::app::workers::{GitJob, GitResult, GitSubmitOutcome};
use crate::app::*;
use crag_core::ActionId;
use crag_vcs::{PushDestination, PushOptions};
use egui::{Event, Key, Modifiers, Pos2, Rect, Vec2};
use std::process::Command;
use std::time::Duration;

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

fn count_fullscreen_scrims(out: &egui::FullOutput, screen: Rect, scrim_bg: egui::Color32) -> usize {
    fn walk(shape: &egui::Shape, screen: Rect, scrim_bg: egui::Color32, count: &mut usize) {
        match shape {
            egui::Shape::Rect(r) => {
                if r.fill == scrim_bg
                    && (r.rect.width() - screen.width()).abs() < 2.0
                    && (r.rect.height() - screen.height()).abs() < 2.0
                {
                    *count += 1;
                }
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    walk(s, screen, scrim_bg, count);
                }
            }
            _ => {}
        }
    }
    let mut count = 0;
    for cs in &out.shapes {
        walk(&cs.shape, screen, scrim_bg, &mut count);
    }
    count
}

fn count_foreground_layers(ctx: &egui::Context) -> usize {
    ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|lid| lid.order == egui::Order::Foreground)
            .count()
    })
}

#[test]
fn untracked_branch_push_dialog_auto_checks_upstream_publishes_and_resets_force() {
    let (dir, _main_rs, _lib_rs, ws) = make_git_project();
    let branch = ws.current_branch();
    let bare_dir = tempfile::tempdir().unwrap();
    run_git(bare_dir.path(), &["init", "--bare"]);
    let bare_url = bare_dir.path().to_string_lossy().into_owned();
    run_git(dir.path(), &["remote", "add", "origin", &bare_url]);

    let cfg = AppConfig {
        keymap_onboarded: true,
        auto_save_on_focus_loss: false,
        auto_save_idle_enabled: false,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    let ctx = make_ctx();

    app.open_push_dialog();
    assert!(app.modals.push_dialog.open);
    assert!(!app.modals.push_dialog.has_upstream);
    assert!(
        app.modals.push_dialog.set_upstream,
        "Untracked branch with origin remote must auto-check 'Set upstream (-u)'"
    );
    assert!(app.modals.push_dialog.destination.is_none());
    assert_eq!(
        app.modals
            .push_dialog
            .effective_destination()
            .map(|d| (d.remote.as_str(), d.short_branch())),
        Some(("origin", branch.as_str()))
    );
    assert!(app.modals.push_dialog.can_confirm());

    // Toggle force_with_lease on and confirm Push via UI.
    app.modals.push_dialog.force_with_lease = true;
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert!(click_label(&ctx, &mut app, "Push", 1280.0, 800.0));
    assert!(!app.modals.push_dialog.open);
    assert!(
        !app.modals.push_dialog.force_with_lease,
        "force_with_lease must reset to unchecked after Push completes"
    );

    // If MSYS2 local transport succeeded (not sandbox-blocked), verify upstream tracking was written.
    if !app.modals.git_error_dialog.open {
        let tracked = run_git(
            dir.path(),
            &["config", "--get", &format!("branch.{branch}.remote")],
        );
        assert_eq!(tracked.trim(), "origin");
        let merge_ref = run_git(
            dir.path(),
            &["config", "--get", &format!("branch.{branch}.merge")],
        );
        assert_eq!(merge_ref.trim(), format!("refs/heads/{branch}"));
    } else if is_msys_sandbox_block(bare_dir.path(), &app.modals.git_error_dialog.details) {
        app.modals.git_error_dialog.clear();
    } else {
        panic!(
            "unexpected Push error publishing untracked branch: {}",
            app.modals.git_error_dialog.details
        );
    }
}

#[test]
fn in_flight_git_network_deduplicates_sync_and_async_triggers() {
    let (dir, _main_rs, _lib_rs, ws) = make_git_project();
    let cfg = AppConfig {
        keymap_onboarded: true,
        ..Default::default()
    };
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    let ctx = make_ctx();

    // 1. Sync-mode busy guard rejects duplicate Fetch/Pull/Push submissions.
    app.workers.set_git_network_in_flight_for_test(true);
    let fetch_res = app.workers.submit_git_checked(GitJob::Fetch {
        repo_gen: app.workers.git_repo_gen(),
        git: ws.clone(),
    });
    assert!(matches!(fetch_res, GitSubmitOutcome::Busy));
    let pull_res = app.workers.submit_git_checked(GitJob::Pull {
        repo_gen: app.workers.git_repo_gen(),
        git: ws.clone(),
        rebase: false,
    });
    assert!(matches!(pull_res, GitSubmitOutcome::Busy));
    let push_res = app.workers.submit_git_checked(GitJob::Push {
        repo_gen: app.workers.git_repo_gen(),
        git: ws.clone(),
        expected_branch: None,
        expected_head_oid: None,
        expected_destination: None,
        options: PushOptions::default(),
    });
    assert!(matches!(push_res, GitSubmitOutcome::Busy));

    app.runtime.status_msg.clear();
    app.request_git_fetch();
    assert!(app.runtime.status_msg.contains("in progress"));
    app.runtime.status_msg.clear();
    app.request_git_pull(false);
    assert!(app.runtime.status_msg.contains("in progress"));
    app.runtime.status_msg.clear();
    app.request_git_push();
    assert!(app.runtime.status_msg.contains("in progress"));
    app.runtime.status_msg.clear();
    app.execute_action(&ctx, ActionId::GitPull);
    assert!(!app.modals.update_dialog.open);
    assert!(app.runtime.status_msg.contains("in progress"));
    app.runtime.status_msg.clear();
    app.execute_action(&ctx, ActionId::GitPush);
    assert!(!app.modals.push_dialog.open);
    assert!(app.runtime.status_msg.contains("in progress"));
    app.workers.set_git_network_in_flight_for_test(false);

    // 2. Async mode emits exactly ONE NetworkFinished result when Fetch/Pull/Push fire back-to-back.
    app.workers.set_sync_mode(false);
    app.request_git_fetch();
    assert!(app.workers.is_git_network_in_flight());
    app.request_git_pull(false);
    assert!(app.runtime.status_msg.contains("in progress"));
    app.request_git_push();
    assert!(app.runtime.status_msg.contains("in progress"));
    assert!(app.workers.wait_until_idle(Duration::from_secs(20)));
    let results = app.workers.drain_git_results();
    let net_count = results
        .iter()
        .filter(|r| matches!(r, GitResult::NetworkFinished { .. }))
        .count();
    assert_eq!(
        net_count, 1,
        "Only one Git network operation may execute at a time"
    );
    assert!(!app.workers.is_git_network_in_flight());
}

#[test]
fn git_error_dialog_integrates_with_modal_isolation_clipboard_close_project_and_settings() {
    let (dir, main_rs, _lib_rs, _ws) = make_git_project();
    let cfg = AppConfig {
        keymap_onboarded: true,
        auto_save_on_focus_loss: false,
        auto_save_idle_enabled: false,
        ..Default::default()
    };
    let pal = ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
    let mut app = TextCragApp::new_with_config(cfg, None, None, None, true);
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.open_file_at(&main_rs, Some(0), Some(0));
    let ctx = make_ctx();

    // 1. Failed Fetch/Pull/Push set concise single-line status_msg and open Git Error dialog with full output.
    let multi_err = "fatal: unable to access 'https://example.com/repo.git/'\nline 2: connection timed out\nline 3: check proxy settings";
    for op in ["Fetch", "Pull", "Push"] {
        app.apply_git_result(GitResult::NetworkFinished {
            repo_gen: app.workers.git_repo_gen(),
            op,
            result: Err(multi_err.into()),
        });
        assert_eq!(
            app.runtime.status_msg,
            format!("{op} error: fatal: unable to access 'https://example.com/repo.git/'")
        );
        assert!(app.modals.git_error_dialog.open);
        assert_eq!(app.modals.git_error_dialog.operation, op);
        assert_eq!(app.modals.git_error_dialog.details, multi_err);
        assert!(
            app.any_modal_open(),
            "any_modal_open() must include git_error_dialog.open"
        );
    }

    // 2. Copy Error copies full multi-line output to clipboard without closing; Escape dismisses.
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert!(click_label(&ctx, &mut app, "Copy Error", 1280.0, 800.0));
    assert_eq!(
        app.runtime.last_clipboard.as_ref().map(|p| p.text.as_str()),
        Some(multi_err)
    );
    assert!(app.modals.git_error_dialog.open);

    let send_esc = |app: &mut TextCragApp| {
        let mut r = make_raw(1280.0, 800.0);
        r.events.push(Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        let _ = run_frame(&ctx, app, r);
    };
    send_esc(&mut app);
    assert!(!app.modals.git_error_dialog.open);
    assert!(!app.any_modal_open());

    // 3. Background network error arriving while SettingsDialog is open renders 1 scrim / 1 Foreground
    //    layer and preserves SettingsDialog.backup_cfg after dismissing Git Error.
    let orig_soft_wrap = app.cfg.soft_wrap;
    app.modals.settings_dialog.open = true;
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    app.cfg.soft_wrap = !orig_soft_wrap;
    app.apply_git_result(GitResult::NetworkFinished {
        repo_gen: app.workers.git_repo_gen(),
        op: "Fetch",
        result: Err("fatal: remote hung up\ndetails line".into()),
    });
    let _ = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    let f_stacked = run_frame(&ctx, &mut app, make_raw(1280.0, 800.0));
    assert!(find_text_rect(&f_stacked, "Git Fetch failed").is_some());
    assert_eq!(
        count_fullscreen_scrims(&f_stacked, screen, pal.scrim_bg),
        1,
        "Git Error dialog over SettingsDialog must paint exactly 1 scrim"
    );
    assert_eq!(
        count_foreground_layers(&ctx),
        1,
        "Git Error dialog over SettingsDialog must render exactly 1 Foreground layer"
    );
    assert!(app.modals.settings_dialog.was_open);
    send_esc(&mut app);
    assert!(!app.modals.git_error_dialog.open);
    assert!(app.modals.settings_dialog.open);
    send_esc(&mut app);
    assert!(!app.modals.settings_dialog.open);
    assert_eq!(
        app.cfg.soft_wrap, orig_soft_wrap,
        "Cancelling Settings after dismissing Git Error must still restore backup_cfg"
    );

    // 4. CloseProject clears git_error_dialog and push_dialog option flags/destinations.
    app.modals.git_error_dialog.show_error("Push", "boom");
    app.modals.push_dialog.open = true;
    app.modals.push_dialog.publish_destination = Some(PushDestination {
        remote: "origin".into(),
        remote_ref: "refs/heads/main".into(),
        push_urls: vec![b"/virtual/origin.git".to_vec()],
    });
    app.modals.push_dialog.set_upstream = true;
    app.modals.push_dialog.push_tags = true;
    app.modals.push_dialog.force_with_lease = true;
    app.execute_action(&ctx, ActionId::CloseProject);
    assert!(!app.modals.git_error_dialog.open);
    assert!(app.modals.git_error_dialog.details.is_empty());
    assert!(!app.modals.push_dialog.open);
    assert!(app.modals.push_dialog.publish_destination.is_none());
    assert!(!app.modals.push_dialog.set_upstream);
    assert!(!app.modals.push_dialog.push_tags);
    assert!(!app.modals.push_dialog.force_with_lease);

    // 5. Detached missing `.git` also clears git_error_dialog and push_dialog force flag.
    app.open_project_folder(dir.path().to_path_buf(), true);
    app.modals.git_error_dialog.show_error("Pull", "err");
    app.modals.push_dialog.force_with_lease = true;
    std::fs::rename(dir.path().join(".git"), dir.path().join("git_removed")).unwrap();
    app.refresh_git_state();
    assert!(!app.modals.git_error_dialog.open);
    assert!(!app.modals.push_dialog.force_with_lease);
}
