//! Cross-platform OS file-manager reveal, terminal launcher, and shared path-copy kind.

use std::path::{Path, PathBuf};

/// Variant of path string requested by copy-path context menu items across panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyPathKind {
    Absolute,
    Relative,
    FileName,
    WithLine(usize),
}

/// Platform-appropriate label for revealing a file or folder in the OS file manager.
pub(crate) const fn reveal_in_os_label() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Reveal in File Explorer"
    }
    #[cfg(target_os = "macos")]
    {
        "Reveal in Finder"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "Open Containing Folder"
    }
}

/// Validates that a path string is non-empty and free of embedded NUL bytes.
fn validate_shell_path(path: &Path) -> Result<String, String> {
    if path.as_os_str().is_empty() {
        return Err("Cannot open an empty path".to_string());
    }
    let normalized = crag_core::format_copy_absolute_path(path);
    if normalized.is_empty() {
        return Err("Cannot open an empty path".to_string());
    }
    if normalized.contains('\0') {
        return Err("Path contains an embedded NUL byte".to_string());
    }
    Ok(normalized)
}

/// Builds the raw Windows `explorer.exe` `/select,"<path>"` argument, rejecting quotes and NULs.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn windows_explorer_select_raw_arg(path_str: &str) -> Result<String, String> {
    if path_str.is_empty() {
        return Err("Cannot reveal an empty path".to_string());
    }
    if path_str.contains('\0') {
        return Err("Path contains an embedded NUL byte".to_string());
    }
    if path_str.contains('"') {
        return Err("Path contains a double-quote character".to_string());
    }
    Ok(format!("/select,\"{path_str}\""))
}

/// Resolves the directory to open in a terminal for a file or folder path.
pub(crate) fn resolve_terminal_dir(path: &Path) -> Result<PathBuf, String> {
    let validated = validate_shell_path(path)?;
    let norm = PathBuf::from(validated);
    if norm.is_dir() {
        return Ok(norm);
    }
    match norm.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(parent) => Ok(parent.to_path_buf()),
        None => Err(format!(
            "Cannot determine containing folder for {}",
            norm.display()
        )),
    }
}

fn apply_no_window(_cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        _cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Reveals `path` in the host OS file manager (Windows Explorer, macOS Finder, or `xdg-open`).
pub(crate) fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
    let display_path = validate_shell_path(path)?;
    let norm_path = Path::new(&display_path);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("explorer.exe");
        apply_no_window(&mut cmd);
        if norm_path.is_dir() {
            cmd.arg(&display_path);
        } else {
            let raw = windows_explorer_select_raw_arg(&display_path)?;
            cmd.raw_arg(raw);
        }
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open File Explorer: {e}"))
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        apply_no_window(&mut cmd);
        cmd.arg("-R").arg(norm_path);
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to reveal in Finder: {e}"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let dir = if norm_path.is_dir() {
            norm_path.to_path_buf()
        } else {
            resolve_terminal_dir(norm_path)?
        };
        let mut cmd = std::process::Command::new("xdg-open");
        apply_no_window(&mut cmd);
        cmd.arg(dir);
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open containing folder: {e}"))
    }
}

#[cfg(target_os = "windows")]
fn launch_powershell_in_dir(dir: &Path) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut std::ffi::c_void,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
    }

    const SW_SHOWNORMAL: i32 = 1;
    let to_wide = |s: &OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
    let op = to_wide(OsStr::new("open"));
    let file = to_wide(OsStr::new("powershell.exe"));
    let params = to_wide(OsStr::new("-NoExit"));
    let dir_wide = to_wide(dir.as_os_str());
    // SAFETY: All wide string pointers are NUL-terminated and live for the duration of the call;
    // `hwnd` is null (desktop owner) and `ShellExecuteW` does not retain pointers after returning.
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            dir_wide.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    if res > 32 {
        Ok(())
    } else {
        Err(format!(
            "Failed to open PowerShell in {} (code {res})",
            dir.display()
        ))
    }
}

/// Opens a terminal window rooted at `path` (or its parent directory when `path` is a file).
pub(crate) fn open_in_terminal(path: &Path) -> Result<(), String> {
    let dir = resolve_terminal_dir(path)?;

    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("wt.exe");
        apply_no_window(&mut cmd);
        cmd.arg("-d").arg(&dir);
        match cmd.spawn() {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => launch_powershell_in_dir(&dir),
            Err(e) => Err(format!("Failed to open Terminal: {e}")),
        }
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        apply_no_window(&mut cmd);
        cmd.arg("-a").arg("Terminal").arg(dir);
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open Terminal: {e}"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let mut candidates: Vec<String> = Vec::new();
        if let Ok(term) = std::env::var("TERMINAL") {
            let trimmed = term.trim();
            if !trimmed.is_empty() {
                candidates.push(trimmed.to_string());
            }
        }
        for bin in [
            "x-terminal-emulator",
            "gnome-terminal",
            "konsole",
            "xfce4-terminal",
            "alacritty",
            "kitty",
            "wezterm",
            "xterm",
        ] {
            if !candidates.iter().any(|c| c == bin) {
                candidates.push(bin.to_string());
            }
        }
        for bin in candidates {
            let mut cmd = std::process::Command::new(bin);
            apply_no_window(&mut cmd);
            cmd.current_dir(&dir);
            if cmd.spawn().is_ok() {
                return Ok(());
            }
        }
        Err("No supported terminal emulator found".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_label_matches_platform() {
        let label = reveal_in_os_label();
        if cfg!(target_os = "windows") {
            assert_eq!(label, "Reveal in File Explorer");
        } else if cfg!(target_os = "macos") {
            assert_eq!(label, "Reveal in Finder");
        } else {
            assert_eq!(label, "Open Containing Folder");
        }
    }

    #[test]
    fn windows_explorer_select_arg_handles_spaces_commas_and_rejects_bad_chars() {
        assert_eq!(
            windows_explorer_select_raw_arg(r"C:\My Repo\a,b\file.rs").expect("valid path"),
            r#"/select,"C:\My Repo\a,b\file.rs""#
        );
        assert!(windows_explorer_select_raw_arg("").is_err());
        assert!(windows_explorer_select_raw_arg("bad\"quote.rs").is_err());
        assert!(windows_explorer_select_raw_arg("bad\0nul.rs").is_err());
    }

    #[test]
    fn resolve_terminal_dir_returns_dir_or_file_parent() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = tmp.path().join("sub");
        std::fs::create_dir_all(&dir).expect("mkdir");
        let file = dir.join("hello.rs");
        std::fs::write(&file, "fn main() {}\n").expect("write");

        let from_dir = resolve_terminal_dir(&dir).expect("dir resolves");
        assert_eq!(
            from_dir,
            PathBuf::from(crag_core::format_copy_absolute_path(&dir))
        );

        let from_file = resolve_terminal_dir(&file).expect("file resolves to parent");
        assert_eq!(
            from_file,
            PathBuf::from(crag_core::format_copy_absolute_path(&dir))
        );

        assert!(resolve_terminal_dir(Path::new("")).is_err());
    }
}
