#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]
//! `TextCrag` — "Rock-solid text editing."
//! Native Rust editor with project navigation, structural editing, and an integrated Git workflow.

mod app;
mod brand;
mod input;
mod macos_native;
mod platform_shell;
mod popups;
mod self_test;
mod system_theme;
mod theme;
mod tool_windows;
mod widgets;
mod win_dwm;

#[cfg(test)]
mod readme_screenshots;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;

use app::{init_app_context, TextCragApp};
use crag_vcs::{GitWorkspace, ThreeWayDocument};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Embedded target/version provenance marker verified by `scripts/package_release.py`.
const BUILD_PROVENANCE_MARKER: &str = concat!(
    "TEXTCRAG_BUILD_PROVENANCE:version=",
    env!("CARGO_PKG_VERSION"),
    ";target=",
    env!("TEXTCRAG_BUILD_TARGET"),
    "\0"
);

#[derive(Debug, Clone, PartialEq, Eq)]
struct CliTarget {
    path: PathBuf,
    line: Option<usize>,
    col: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliInvocation {
    SelfTest,
    PrintVersion,
    PrintHelp,
    InstallGitTools,
    UninstallGitTools,
    UsageError(String),
    DiffFiles(PathBuf, PathBuf),
    MergeFiles {
        base: PathBuf,
        local: PathBuf,
        remote: PathBuf,
        merged: PathBuf,
    },
    OpenTargets(Vec<CliTarget>),
}

fn parse_cli_goto_suffix(input: &str) -> (&str, Option<usize>, Option<usize>) {
    if let Some((prefix, last)) = input.rsplit_once(':') {
        if !last.is_empty() && last.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(last_num) = last.parse::<usize>() {
                if let Some((base, mid)) = prefix.rsplit_once(':') {
                    if !mid.is_empty() && mid.chars().all(|c| c.is_ascii_digit()) {
                        if let Ok(line_num) = mid.parse::<usize>() {
                            return (base, Some(line_num), Some(last_num));
                        }
                    }
                }
                return (prefix, Some(last_num), None);
            }
        }
    }
    (input, None, None)
}

fn parse_cli_target(raw: &str) -> CliTarget {
    let (path_part, l1, c1) = parse_cli_goto_suffix(raw);
    CliTarget {
        path: PathBuf::from(path_part),
        line: l1.map(|l| l.saturating_sub(1)),
        col: c1.map(|c| c.saturating_sub(1)),
    }
}

fn parse_cli_target_os(raw: &OsStr) -> CliTarget {
    if let Some(s) = raw.to_str() {
        parse_cli_target(s)
    } else {
        CliTarget {
            path: PathBuf::from(raw),
            line: None,
            col: None,
        }
    }
}

/// Filters out macOS `LaunchServices` process serial number arguments (`-psn_*`)
/// passed when launching an `.app` bundle, while preserving any arguments after `--`.
fn strip_macos_launch_args_os(args: &[OsString], is_macos: bool) -> Vec<OsString> {
    if !is_macos {
        return args.to_vec();
    }
    let mut out = Vec::with_capacity(args.len());
    let mut after_double_dash = false;
    for arg in args {
        let as_str = arg.to_str();
        if !after_double_dash && as_str == Some("--") {
            after_double_dash = true;
            out.push(arg.clone());
            continue;
        }
        if !after_double_dash && as_str.is_some_and(|s| s.starts_with("-psn_")) {
            continue;
        }
        out.push(arg.clone());
    }
    out
}

#[cfg(test)]
fn strip_macos_launch_args(args: &[String], is_macos: bool) -> Vec<String> {
    let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
    strip_macos_launch_args_os(&os_args, is_macos)
        .into_iter()
        .map(|o| o.to_string_lossy().into_owned())
        .collect()
}

fn parse_cli_invocation_os(args: &[OsString]) -> CliInvocation {
    let Some(first) = args.first() else {
        return CliInvocation::OpenTargets(Vec::new());
    };
    match first.to_str() {
        Some("--help" | "-h") => CliInvocation::PrintHelp,
        Some("--version" | "-V") => CliInvocation::PrintVersion,
        Some("--self-test") => CliInvocation::SelfTest,
        Some("--install-git-tools") => CliInvocation::InstallGitTools,
        Some("--uninstall-git-tools") => CliInvocation::UninstallGitTools,
        Some(flag @ ("diff" | "--diff" | "-d")) => {
            if args.len() == 2 && matches!(args[1].to_str(), Some("--help" | "-h")) {
                CliInvocation::PrintHelp
            } else if args.get(1).and_then(|s| s.to_str()) == Some("--") && args.len() == 4 {
                CliInvocation::DiffFiles(PathBuf::from(&args[2]), PathBuf::from(&args[3]))
            } else if args.len() == 3 && args.get(1).and_then(|s| s.to_str()) != Some("--") {
                CliInvocation::DiffFiles(PathBuf::from(&args[1]), PathBuf::from(&args[2]))
            } else {
                CliInvocation::UsageError(format!(
                    "`{flag}` expects 2 file paths: textcrag diff <LOCAL> <REMOTE> (run `textcrag --help` for usage)"
                ))
            }
        }
        Some(flag @ ("merge" | "--merge" | "-m")) => {
            if args.len() == 2 && matches!(args[1].to_str(), Some("--help" | "-h")) {
                CliInvocation::PrintHelp
            } else if args.get(1).and_then(|s| s.to_str()) == Some("--") && args.len() == 6 {
                CliInvocation::MergeFiles {
                    base: PathBuf::from(&args[2]),
                    local: PathBuf::from(&args[3]),
                    remote: PathBuf::from(&args[4]),
                    merged: PathBuf::from(&args[5]),
                }
            } else if args.len() == 5 && args.get(1).and_then(|s| s.to_str()) != Some("--") {
                CliInvocation::MergeFiles {
                    base: PathBuf::from(&args[1]),
                    local: PathBuf::from(&args[2]),
                    remote: PathBuf::from(&args[3]),
                    merged: PathBuf::from(&args[4]),
                }
            } else {
                CliInvocation::UsageError(format!(
                    "`{flag}` expects 4 file paths: textcrag merge <BASE> <LOCAL> <REMOTE> <MERGED> (run `textcrag --help` for usage)"
                ))
            }
        }
        Some("--") => CliInvocation::OpenTargets(
            args[1..].iter().map(|a| parse_cli_target_os(a)).collect(),
        ),
        Some(other) if other.starts_with('-') => CliInvocation::UsageError(format!(
            "unknown option `{other}` (run `textcrag --help` for usage, or `textcrag -- {other}` to open a file)"
        )),
        _ => CliInvocation::OpenTargets(args.iter().map(|a| parse_cli_target_os(a)).collect()),
    }
}

#[cfg(test)]
fn parse_cli_invocation(args: &[String]) -> CliInvocation {
    let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
    parse_cli_invocation_os(&os_args)
}

fn cli_help_text() -> String {
    format!(
        "{name} {version} — {tagline}\n\n\
         Usage:\n  \
           textcrag [PATH[:LINE[:COL]]...]                    Open file(s), directory, or project at line/column\n  \
           textcrag -- <PATH[:LINE[:COL]]...>                 Treat all following arguments as paths\n  \
           textcrag diff <LOCAL> <REMOTE>                     Open 2-way diff view (also: --diff, -d)\n  \
           textcrag merge <BASE> <LOCAL> <REMOTE> <MERGED>    Open 3-way merge resolver (also: --merge, -m)\n  \
           textcrag --install-git-tools                       Register TextCrag as global git difftool & mergetool\n  \
           textcrag --uninstall-git-tools                     Remove TextCrag global git difftool & mergetool config\n  \
           textcrag --self-test                               Run headless UI/layout self-test diagnostics\n  \
           textcrag --version                                 Print version (also: -V)\n  \
           textcrag --help                                    Print CLI usage help (also: -h)",
        name = brand::APP_NAME,
        version = brand::APP_VERSION,
        tagline = brand::APP_TAGLINE,
    )
}

fn is_windows_style_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let has_drive =
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    has_drive || raw.starts_with(r"\\") || (cfg!(windows) && !raw.starts_with('/'))
}

fn escape_sh_double_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '\\' | '"' | '$' | '`') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Builds the exact `git config --global` command argument vectors that register `TextCrag`
/// as both `git difftool` and `git mergetool` (with `trustExitCode = true`).
fn install_git_tools_commands(exe_path: &Path) -> Vec<Vec<String>> {
    let raw = exe_path.to_string_lossy();
    let normalized = if is_windows_style_path(&raw) {
        raw.replace('\\', "/")
    } else {
        raw.into_owned()
    };
    let exe_escaped = escape_sh_double_quoted(&normalized);
    let diff_cmd = format!("\"{exe_escaped}\" diff \"$LOCAL\" \"$REMOTE\"");
    let merge_cmd = format!("\"{exe_escaped}\" merge \"$BASE\" \"$LOCAL\" \"$REMOTE\" \"$MERGED\"");
    vec![
        vec![
            "config".into(),
            "--global".into(),
            "diff.tool".into(),
            "textcrag".into(),
        ],
        vec![
            "config".into(),
            "--global".into(),
            "difftool.textcrag.cmd".into(),
            diff_cmd,
        ],
        vec![
            "config".into(),
            "--global".into(),
            "difftool.prompt".into(),
            "false".into(),
        ],
        vec![
            "config".into(),
            "--global".into(),
            "merge.tool".into(),
            "textcrag".into(),
        ],
        vec![
            "config".into(),
            "--global".into(),
            "mergetool.textcrag.cmd".into(),
            merge_cmd,
        ],
        vec![
            "config".into(),
            "--global".into(),
            "mergetool.textcrag.trustExitCode".into(),
            "true".into(),
        ],
        vec![
            "config".into(),
            "--global".into(),
            "mergetool.prompt".into(),
            "false".into(),
        ],
    ]
}

fn git_command(args: &[String]) -> Result<std::process::Output, String> {
    let mut cmd = std::process::Command::new("git");
    cmd.args(args).env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output()
        .map_err(|e| format!("Failed to invoke git ({}): {e}", args.join(" ")))
}

fn read_global_git_config(key: &str) -> Option<String> {
    let args = [
        "config".into(),
        "--global".into(),
        "--get".into(),
        key.into(),
    ];
    let out = git_command(&args).ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn has_global_git_config_regexp(pattern: &str) -> bool {
    let args = [
        "config".into(),
        "--global".into(),
        "--get-regexp".into(),
        pattern.into(),
    ];
    git_command(&args).is_ok_and(|out| out.status.success())
}

fn plan_install_git_tools_actions(
    exe_path: &Path,
    existing: &std::collections::HashMap<String, String>,
) -> (Vec<Vec<String>>, Vec<String>) {
    let mut cmds_to_run = Vec::new();
    let mut report = Vec::new();
    for cmd in install_git_tools_commands(exe_path) {
        let key = &cmd[2];
        let val = &cmd[3];
        if matches!(key.as_str(), "difftool.prompt" | "mergetool.prompt") {
            if let Some(prev) = existing.get(key) {
                report.push(format!("  kept existing {key} = {prev}"));
                continue;
            }
        }
        if let Some(prev) = existing.get(key) {
            if prev == val {
                report.push(format!("  set {key} = {val} (unchanged)"));
            } else {
                report.push(format!(
                    "  set {key} = {val} (replaced previous value: {prev})"
                ));
            }
        } else {
            report.push(format!("  set {key} = {val}"));
        }
        cmds_to_run.push(cmd);
    }
    (cmds_to_run, report)
}

fn uninstall_git_tools_commands(
    current_diff_tool: Option<&str>,
    current_merge_tool: Option<&str>,
    has_diff_section: bool,
    has_merge_section: bool,
) -> Vec<Vec<String>> {
    let mut cmds = Vec::new();
    if has_diff_section {
        cmds.push(vec![
            "config".into(),
            "--global".into(),
            "--remove-section".into(),
            "difftool.textcrag".into(),
        ]);
    }
    if has_merge_section {
        cmds.push(vec![
            "config".into(),
            "--global".into(),
            "--remove-section".into(),
            "mergetool.textcrag".into(),
        ]);
    }
    if current_diff_tool == Some("textcrag") {
        cmds.push(vec![
            "config".into(),
            "--global".into(),
            "--unset".into(),
            "diff.tool".into(),
        ]);
    }
    if current_merge_tool == Some("textcrag") {
        cmds.push(vec![
            "config".into(),
            "--global".into(),
            "--unset".into(),
            "merge.tool".into(),
        ]);
    }
    cmds
}

fn run_git_config_commands(cmds: &[Vec<String>]) -> Result<(), String> {
    for args in cmds {
        let out = git_command(args)?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("git {} failed: {}", args.join(" "), stderr.trim()));
        }
    }
    Ok(())
}

fn run_install_git_tools() -> Result<String, String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("Failed to determine TextCrag executable path: {e}"))?;
    let keys = [
        "diff.tool",
        "difftool.textcrag.cmd",
        "difftool.prompt",
        "merge.tool",
        "mergetool.textcrag.cmd",
        "mergetool.textcrag.trustExitCode",
        "mergetool.prompt",
    ];
    let mut existing = std::collections::HashMap::new();
    for key in keys {
        if let Some(val) = read_global_git_config(key) {
            existing.insert(key.to_string(), val);
        }
    }
    let (cmds, report) = plan_install_git_tools_actions(&exe, &existing);
    run_git_config_commands(&cmds)?;
    Ok(format!(
        "Configured global Git difftool & mergetool for {}:\n{}\nRun `textcrag --uninstall-git-tools` to remove.",
        exe.display(),
        report.join("\n")
    ))
}

fn run_uninstall_git_tools() -> Result<String, String> {
    let diff_tool = read_global_git_config("diff.tool");
    let merge_tool = read_global_git_config("merge.tool");
    let has_diff_section = has_global_git_config_regexp(r"^difftool\.textcrag\.");
    let has_merge_section = has_global_git_config_regexp(r"^mergetool\.textcrag\.");
    let cmds = uninstall_git_tools_commands(
        diff_tool.as_deref(),
        merge_tool.as_deref(),
        has_diff_section,
        has_merge_section,
    );
    if cmds.is_empty() {
        return Ok("No global TextCrag Git difftool/mergetool configuration found.".into());
    }
    run_git_config_commands(&cmds)?;
    let removed: Vec<String> = cmds
        .iter()
        .map(|args| format!("  {} {}", args[2], args[3]))
        .collect();
    Ok(format!(
        "Removed global TextCrag Git difftool/mergetool configuration:\n{}",
        removed.join("\n")
    ))
}

/// Reads a 3-way merge stage file as raw bytes, treating `/dev/null`, `NUL`, or missing paths as `None`.
fn read_merge_stage_bytes(path: &Path) -> Option<Vec<u8>> {
    let raw = path.to_string_lossy();
    if raw == "/dev/null"
        || raw.eq_ignore_ascii_case("nul")
        || raw.eq_ignore_ascii_case("\\\\.\\nul")
    {
        return None;
    }
    match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            eprintln!(
                "Warning: could not read merge stage {}: {err}",
                path.display()
            );
            None
        }
    }
}

fn window_init_params(cfg: &crag_core::AppConfig) -> (f32, f32, bool) {
    (
        cfg.window_width.clamp(640.0, 7680.0),
        cfg.window_height.clamp(420.0, 4320.0),
        cfg.window_maximized,
    )
}

/// Returns the enclosing `<App>.app/Contents` directory when `exe_path` has the
/// canonical macOS bundle executable layout (`<App>.app/Contents/MacOS/<bin>`).
#[cfg(any(target_os = "macos", test))]
fn macos_app_bundle_contents_dir(exe_path: &Path) -> Option<&Path> {
    let macos_dir = exe_path.parent()?;
    if macos_dir.file_name().and_then(|n| n.to_str()) != Some("MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name().and_then(|n| n.to_str()) != Some("Contents") {
        return None;
    }
    let bundle_dir = contents_dir.parent()?;
    let is_app_dir = bundle_dir
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
    is_app_dir.then_some(contents_dir)
}

/// Returns `true` when `exe_path` (after resolving symlinks) resides inside a valid
/// macOS `.app` bundle (`<App>.app/Contents/MacOS/<bin>` with an existing `Contents/Info.plist`).
#[cfg(any(target_os = "macos", test))]
fn is_running_from_macos_app_bundle(exe_path: &Path) -> bool {
    let resolved = std::fs::canonicalize(exe_path).unwrap_or_else(|_| exe_path.to_path_buf());
    macos_app_bundle_contents_dir(&resolved)
        .is_some_and(|contents_dir| contents_dir.join("Info.plist").is_file())
}

fn build_root_viewport(init_w: f32, init_h: f32, init_maximized: bool) -> egui::ViewportBuilder {
    let builder = egui::ViewportBuilder::default()
        .with_title(brand::APP_WINDOW_TITLE)
        .with_maximized(init_maximized);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(brand::app_window_icon());
    #[cfg(target_os = "macos")]
    let builder = {
        let bundled = std::env::current_exe()
            .ok()
            .is_some_and(|exe| is_running_from_macos_app_bundle(&exe));
        let builder = builder
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false);
        if bundled {
            // Pass `IconData::default()` (eframe's explicit "keep bundle icon" sentinel) so
            // `eframe` neither injects its default `"e"` icon nor calls `setApplicationIconImage:`,
            // letting macOS render `Contents/Resources/TextCrag.icns` natively at exact HIG size.
            builder.with_icon(egui::IconData::default())
        } else {
            builder.with_icon(brand::app_macos_dock_icon())
        }
    };
    if init_maximized {
        // Omit `inner_size` when starting maximized so `egui-winit`'s
        // `apply_viewport_builder_to_window` does not call `request_inner_size`
        // after `winit` maximizes the window (which otherwise temporarily restores
        // the window to `[init_w, init_h]` and triggers a visible expand animation).
        builder
    } else {
        builder.with_inner_size([init_w, init_h])
    }
}

fn cli_parent_dir(primary: &Path, fallback: &Path) -> Option<PathBuf> {
    primary
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| fallback.parent().filter(|p| !p.as_os_str().is_empty()))
        .map(Path::to_path_buf)
        .or_else(|| std::env::current_dir().ok())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum GuiInvocation {
    DiffFiles(PathBuf, PathBuf),
    MergeFiles {
        base: PathBuf,
        local: PathBuf,
        remote: PathBuf,
        merged: PathBuf,
    },
    OpenTargets(Vec<CliTarget>),
}

impl TryFrom<CliInvocation> for GuiInvocation {
    type Error = ();

    fn try_from(inv: CliInvocation) -> Result<Self, Self::Error> {
        match inv {
            CliInvocation::DiffFiles(left, right) => Ok(Self::DiffFiles(left, right)),
            CliInvocation::MergeFiles {
                base,
                local,
                remote,
                merged,
            } => Ok(Self::MergeFiles {
                base,
                local,
                remote,
                merged,
            }),
            CliInvocation::OpenTargets(targets) => Ok(Self::OpenTargets(targets)),
            CliInvocation::SelfTest
            | CliInvocation::PrintVersion
            | CliInvocation::PrintHelp
            | CliInvocation::InstallGitTools
            | CliInvocation::UninstallGitTools
            | CliInvocation::UsageError(_) => Err(()),
        }
    }
}

fn build_app_from_gui_invocation(
    invocation: GuiInvocation,
    startup_cfg: crag_core::AppConfig,
    in_memory_mode: bool,
) -> TextCragApp {
    let init_maximized = startup_cfg.window_maximized;
    match invocation {
        GuiInvocation::DiffFiles(left, right) => {
            let mut cfg = startup_cfg;
            cfg.keymap_onboarded = true;
            cfg.reopen_last_project = false;
            cfg.last_project_closed = true;
            let mut app = TextCragApp::new_with_config(cfg, None, None, None, in_memory_mode);
            app.set_ephemeral_cli_mode(true);
            app.set_restore_saved_size_on_unmaximize(init_maximized);
            app.hide_left_tool_window();
            if let Some(parent) = cli_parent_dir(&right, &left) {
                if let Some(gw) = GitWorkspace::discover(&parent) {
                    app.attach_discovered_git(gw);
                }
            }
            app.open_compare_files(&left, &right);
            app
        }
        GuiInvocation::MergeFiles {
            base,
            local,
            remote,
            merged,
        } => {
            let mut cfg = startup_cfg;
            cfg.keymap_onboarded = true;
            cfg.reopen_last_project = false;
            cfg.last_project_closed = true;
            let mut app = TextCragApp::new_with_config(cfg, None, None, None, in_memory_mode);
            app.set_ephemeral_cli_mode(true);
            app.set_restore_saved_size_on_unmaximize(init_maximized);
            app.hide_left_tool_window();
            if let Some(parent) = cli_parent_dir(&merged, &local) {
                if let Some(gw) = GitWorkspace::discover(&parent) {
                    app.attach_discovered_git(gw);
                }
            }
            let base_opt = read_merge_stage_bytes(&base);
            let local_opt = read_merge_stage_bytes(&local);
            let remote_opt = read_merge_stage_bytes(&remote);
            let doc = ThreeWayDocument::from_three_stage_bytes(
                base_opt.as_deref(),
                local_opt.as_deref(),
                remote_opt.as_deref(),
            );
            let label = merged.file_name().map_or_else(
                || merged.display().to_string(),
                |s| s.to_string_lossy().into_owned(),
            );
            app.configure_cli_merge_session();
            app.open_merge_tab(label, doc, Some(merged));
            app
        }
        GuiInvocation::OpenTargets(targets) => {
            let mut iter = targets.into_iter();
            let first = iter.next();
            let (initial_target, initial_line, initial_col) = match first {
                Some(t) => (Some(t.path), t.line, t.col),
                None => (None, None, None),
            };
            let mut app = TextCragApp::new_with_config(
                startup_cfg,
                initial_target,
                initial_line,
                initial_col,
                in_memory_mode,
            );
            for target in iter {
                app.open_additional_cli_target(&target.path, target.line, target.col);
            }
            app.set_restore_saved_size_on_unmaximize(init_maximized);
            app
        }
    }
}

#[cfg(test)]
fn build_app_from_invocation(
    invocation: CliInvocation,
    startup_cfg: crag_core::AppConfig,
    in_memory_mode: bool,
) -> TextCragApp {
    let gui = GuiInvocation::try_from(invocation)
        .expect("build_app_from_invocation requires a GUI invocation");
    build_app_from_gui_invocation(gui, startup_cfg, in_memory_mode)
}

fn main() {
    std::hint::black_box(BUILD_PROVENANCE_MARKER);
    let raw_args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let args = strip_macos_launch_args_os(&raw_args, cfg!(target_os = "macos"));
    let invocation = parse_cli_invocation_os(&args);

    let gui_invocation = match invocation {
        CliInvocation::SelfTest => {
            win_dwm::attach_parent_console_if_needed();
            match self_test::run_headless_self_test() {
                Ok(msg) => {
                    println!("{msg}");
                    return;
                }
                Err(err) => {
                    eprintln!("SELF_TEST_FAILED: {err}");
                    std::process::exit(1);
                }
            }
        }
        CliInvocation::PrintVersion => {
            win_dwm::attach_parent_console_if_needed();
            println!("{} {}", brand::APP_NAME, brand::APP_VERSION);
            return;
        }
        CliInvocation::PrintHelp => {
            win_dwm::attach_parent_console_if_needed();
            println!("{}", cli_help_text());
            return;
        }
        CliInvocation::InstallGitTools => {
            win_dwm::attach_parent_console_if_needed();
            match run_install_git_tools() {
                Ok(msg) => {
                    println!("{msg}");
                    return;
                }
                Err(err) => {
                    eprintln!("{err}");
                    std::process::exit(1);
                }
            }
        }
        CliInvocation::UninstallGitTools => {
            win_dwm::attach_parent_console_if_needed();
            match run_uninstall_git_tools() {
                Ok(msg) => {
                    println!("{msg}");
                    return;
                }
                Err(err) => {
                    eprintln!("{err}");
                    std::process::exit(1);
                }
            }
        }
        CliInvocation::UsageError(msg) => {
            win_dwm::attach_parent_console_if_needed();
            eprintln!("error: {msg}");
            std::process::exit(2);
        }
        CliInvocation::DiffFiles(left, right) => GuiInvocation::DiffFiles(left, right),
        CliInvocation::MergeFiles {
            base,
            local,
            remote,
            merged,
        } => GuiInvocation::MergeFiles {
            base,
            local,
            remote,
            merged,
        },
        CliInvocation::OpenTargets(targets) => GuiInvocation::OpenTargets(targets),
    };

    let is_cli_merge = matches!(gui_invocation, GuiInvocation::MergeFiles { .. });
    let cli_merge_resolved_flag = Arc::new(AtomicBool::new(false));
    let cli_merge_flag_for_app = Arc::clone(&cli_merge_resolved_flag);

    let startup_cfg = crag_core::AppConfig::load();
    let (init_w, init_h, init_maximized) = window_init_params(&startup_cfg);

    let native_options = eframe::NativeOptions {
        viewport: build_root_viewport(init_w, init_h, init_maximized),
        persist_window: false,
        ..eframe::NativeOptions::default()
    };

    if let Err(err) = eframe::run_native(
        brand::APP_NAME,
        native_options,
        Box::new(move |cc| {
            init_app_context(&cc.egui_ctx);
            let hwnd = win_dwm::extract_win32_hwnd(cc);
            if let Some(h) = hwnd {
                win_dwm::install_dpi_drag_subclass(h);
                if init_maximized {
                    win_dwm::set_dwm_transitions_disabled(h, true);
                }
            }
            let mut app = build_app_from_gui_invocation(gui_invocation, startup_cfg, false);
            if is_cli_merge {
                app.set_cli_merge_resolved(cli_merge_flag_for_app);
            }
            app.set_native_hwnd(hwnd);
            #[cfg(target_os = "macos")]
            {
                let ns_win = macos_native::extract_macos_window(cc);
                app.enable_macos_native_chrome(cc.egui_ctx.clone(), ns_win);
            }
            let initial_system_theme = system_theme::detect_system_color_scheme();
            app.set_system_color_scheme(initial_system_theme);
            app.start_system_theme_watcher(cc.egui_ctx.clone());
            theme::apply_app_theme(&cc.egui_ctx, &app.cfg, app.runtime.system_color_scheme);
            Ok(Box::new(app))
        }),
    ) {
        win_dwm::attach_parent_console_if_needed();
        eprintln!("{} startup error: {err}", brand::APP_NAME);
        std::process::exit(1);
    }

    if is_cli_merge && !cli_merge_resolved_flag.load(Ordering::Acquire) {
        std::process::exit(1);
    }
}
