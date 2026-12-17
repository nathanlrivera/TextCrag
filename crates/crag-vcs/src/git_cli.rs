//! Subprocess wrappers for invoking the host `git` CLI consistently across platforms.

use crate::error::{GitCliError, VcsError, VcsResult};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub(crate) fn apply_no_window(_cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        _cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

fn format_spawn_error(workdir: &Path, subcommand: &str, err: &std::io::Error) -> VcsError {
    if err.kind() == std::io::ErrorKind::NotFound && workdir.is_dir() {
        VcsError::Message(
            "Git executable (`git`) not found in PATH. Install Git to use repository features."
                .to_string(),
        )
    } else if subcommand.is_empty() {
        VcsError::Message(format!("Failed invoking git: {err}"))
    } else {
        VcsError::Message(format!("Failed invoking git {subcommand}: {err}"))
    }
}

fn subcommand_label<I, S>(args: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut skip_next = false;
    for arg in args {
        let s = arg.as_ref().to_string_lossy();
        if skip_next {
            skip_next = false;
            continue;
        }
        if s == "-c" || s == "-C" {
            skip_next = true;
            continue;
        }
        if !s.starts_with('-') {
            return s.into_owned();
        }
    }
    String::new()
}

pub(crate) fn run_git_raw<I, S>(
    workdir: &Path,
    args: I,
    stdin_bytes: Option<&[u8]>,
) -> VcsResult<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    run_git_raw_with_env(workdir, args, stdin_bytes, &[])
}

/// Resolves the `.git` directory or `gitdir:` gitfile target directly under `workdir`, without
/// walking up to ancestor directories.
pub(crate) fn resolve_git_dir(workdir: &Path) -> Option<PathBuf> {
    let dot_git = workdir.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    if dot_git.is_file() {
        let content = fs::read_to_string(&dot_git).ok()?;
        let line = content.lines().find(|l| !l.trim().is_empty())?;
        let raw = line.trim().strip_prefix("gitdir:")?.trim();
        if raw.is_empty() {
            return None;
        }
        let path = PathBuf::from(raw);
        let resolved = if path.is_absolute() {
            path
        } else {
            workdir.join(path)
        };
        if resolved.is_dir() {
            return Some(resolved);
        }
    }
    None
}

fn os_arg_eq(prefix: &str, path: &Path) -> OsString {
    let mut s = OsString::from(prefix);
    s.push(path.as_os_str());
    s
}

/// Returns `--git-dir` (and `--work-tree` for non-bare worktrees) flags that pin a `git`
/// subprocess strictly to `workdir`, preventing ancestor-directory discovery even if `.git` is
/// removed between validation and process spawn.
pub(crate) fn repo_pin_args(workdir: &Path) -> Vec<OsString> {
    if let Some(git_dir) = resolve_git_dir(workdir) {
        return vec![
            os_arg_eq("--git-dir=", &git_dir),
            os_arg_eq("--work-tree=", workdir),
        ];
    }
    let dot_git = workdir.join(".git");
    if !dot_git.exists() && workdir.join("HEAD").is_file() && workdir.join("objects").is_dir() {
        return vec![os_arg_eq("--git-dir=", workdir)];
    }
    vec![
        os_arg_eq("--git-dir=", &dot_git),
        os_arg_eq("--work-tree=", workdir),
    ]
}

enum RepoPin<'a> {
    None,
    Workdir,
    ExplicitGitDir(&'a Path),
}

fn run_git_raw_inner<I, S>(
    workdir: &Path,
    args: I,
    stdin_bytes: Option<&[u8]>,
    envs: &[(&str, &OsStr)],
    pin: RepoPin<'_>,
) -> VcsResult<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args_vec: Vec<OsString> = args
        .into_iter()
        .map(|s| s.as_ref().to_os_string())
        .collect();
    let label = subcommand_label(&args_vec);

    let mut cmd = Command::new("git");
    apply_no_window(&mut cmd);
    cmd.current_dir(workdir).env("GIT_TERMINAL_PROMPT", "0");
    match pin {
        RepoPin::Workdir if label != "init" && label != "clone" => {
            cmd.args(repo_pin_args(workdir));
        }
        RepoPin::ExplicitGitDir(git_dir) => {
            cmd.arg(os_arg_eq("--git-dir=", git_dir))
                .arg(os_arg_eq("--work-tree=", workdir));
        }
        _ => {}
    }
    cmd.args(&args_vec)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for &(k, v) in envs {
        cmd.env(k, v);
    }
    if stdin_bytes.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format_spawn_error(workdir, &label, &e))?;

    std::thread::scope(|s| {
        if let Some(bytes) = stdin_bytes {
            if let Some(mut stdin) = child.stdin.take() {
                s.spawn(move || {
                    let _ = stdin.write_all(bytes);
                });
            }
        }
        child
            .wait_with_output()
            .map_err(|e| VcsError::Message(format!("Failed waiting for git {label}: {e}")))
    })
}

pub(crate) fn run_git_raw_with_env<I, S>(
    workdir: &Path,
    args: I,
    stdin_bytes: Option<&[u8]>,
    envs: &[(&str, &OsStr)],
) -> VcsResult<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    run_git_raw_inner(workdir, args, stdin_bytes, envs, RepoPin::Workdir)
}

/// Runs `git` pinned to an explicit `--git-dir` and `--work-tree=workdir` (used for isolated
/// amend commits so the live repository's `HEAD` and branch refs are only updated via atomic CAS).
pub(crate) fn run_git_raw_with_git_dir<I, S>(
    workdir: &Path,
    git_dir: &Path,
    args: I,
    stdin_bytes: Option<&[u8]>,
    envs: &[(&str, &OsStr)],
) -> VcsResult<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    run_git_raw_inner(
        workdir,
        args,
        stdin_bytes,
        envs,
        RepoPin::ExplicitGitDir(git_dir),
    )
}

/// Runs `git` without `--git-dir` pinning (used exclusively by `discover` and `init_repo`).
pub(crate) fn run_git_unscoped_stdout<I, S>(workdir: &Path, args: I) -> VcsResult<Vec<u8>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = run_git_raw_inner(workdir, args, None, &[], RepoPin::None)?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(VcsError::Git(extract_cli_error(&output)))
    }
}

/// Runs `git` without `--git-dir` pinning and returns UTF-8 text (used exclusively by `discover`).
pub(crate) fn run_git_unscoped_text<I, S>(workdir: &Path, args: I) -> VcsResult<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let bytes = run_git_unscoped_stdout(workdir, args)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn extract_cli_error(output: &Output) -> GitCliError {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if !stderr.is_empty() { stderr } else { stdout };
    GitCliError(if detail.is_empty() {
        format!("git exited with status {}", output.status)
    } else {
        detail
    })
}

pub(crate) fn run_git_stdout<I, S>(workdir: &Path, args: I) -> VcsResult<Vec<u8>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    run_git_stdout_with_env(workdir, args, &[])
}

pub(crate) fn run_git_stdout_with_env<I, S>(
    workdir: &Path,
    args: I,
    envs: &[(&str, &OsStr)],
) -> VcsResult<Vec<u8>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = run_git_raw_with_env(workdir, args, None, envs)?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(VcsError::Git(extract_cli_error(&output)))
    }
}

pub(crate) fn run_git_text<I, S>(workdir: &Path, args: I) -> VcsResult<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let bytes = run_git_stdout(workdir, args)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn run_git_with_stdin<I, S>(
    workdir: &Path,
    args: I,
    stdin_bytes: &[u8],
) -> VcsResult<Vec<u8>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    run_git_with_stdin_and_env(workdir, args, stdin_bytes, &[])
}

pub(crate) fn run_git_with_stdin_and_env<I, S>(
    workdir: &Path,
    args: I,
    stdin_bytes: &[u8],
    envs: &[(&str, &OsStr)],
) -> VcsResult<Vec<u8>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = run_git_raw_with_env(workdir, args, Some(stdin_bytes), envs)?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(VcsError::Git(extract_cli_error(&output)))
    }
}

pub(crate) fn git_path(workdir: &Path, rel: &str) -> VcsResult<PathBuf> {
    let out = run_git_text(workdir, ["rev-parse", "--git-path", rel])?;
    let trimmed = out.trim();
    let p = Path::new(trimmed);
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        workdir.join(p)
    })
}
