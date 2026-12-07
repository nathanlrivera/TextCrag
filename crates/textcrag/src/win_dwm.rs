//! Platform-specific Windows DWM transition helpers used to suppress the startup
//! expand-to-maximize animation when launching an already-maximized window.

/// Extracts the raw Win32 `HWND` from an `eframe` [`eframe::CreationContext`], if available.
#[cfg(target_os = "windows")]
pub(crate) fn extract_win32_hwnd(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match cc.window_handle() {
        Ok(handle) => match handle.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
            _ => None,
        },
        Err(_) => None,
    }
}

/// Extracts the raw Win32 `HWND` from an `eframe` [`eframe::CreationContext`], if available.
#[cfg(not(target_os = "windows"))]
pub(crate) fn extract_win32_hwnd(_cc: &eframe::CreationContext<'_>) -> Option<isize> {
    None
}

/// Toggles `DWMWA_TRANSITIONS_FORCEDISABLED` on a Win32 `HWND` so the window snaps
/// immediately to its maximized state at startup instead of playing DWM's zoom animation.
#[cfg(target_os = "windows")]
pub(crate) fn set_dwm_transitions_disabled(hwnd: isize, disabled: bool) {
    const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;

    if hwnd == 0 {
        return;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const i32,
            cb_attribute: u32,
        ) -> i32;
    }

    let val: i32 = i32::from(disabled);
    // SAFETY: `DwmSetWindowAttribute` is a standard Win32 DWM API; `val` is a valid 4-byte
    // `BOOL` (`i32`) stack value outliving the call, and an invalid `HWND` simply returns an
    // `HRESULT` error code without undefined behavior.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            std::ptr::addr_of!(val),
            4,
        );
    }
}

/// No-op on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
pub(crate) fn set_dwm_transitions_disabled(hwnd: isize, disabled: bool) {
    let _ = (hwnd, disabled);
}

/// Attaches the parent process console on Windows (`windows_subsystem = "windows"`) when
/// `STD_OUTPUT_HANDLE` or `STD_ERROR_HANDLE` is not already redirected to a pipe or file, allowing
/// CLI flags such as `--help`, `--version`, `--install-git-tools`, `--self-test`, and CLI error
/// messages to print cleanly in interactive terminals.
#[cfg(target_os = "windows")]
pub(crate) fn attach_parent_console_if_needed() {
    const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
    const STD_ERROR_HANDLE: u32 = (-12i32) as u32;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(n_std_handle: u32) -> isize;
        fn AttachConsole(dw_process_id: u32) -> i32;
    }

    // SAFETY: Standard Win32 kernel32 console handle query and optional parent-console attach.
    unsafe {
        let out_handle = GetStdHandle(STD_OUTPUT_HANDLE);
        let err_handle = GetStdHandle(STD_ERROR_HANDLE);
        if out_handle == 0
            || out_handle == INVALID_HANDLE_VALUE
            || err_handle == 0
            || err_handle == INVALID_HANDLE_VALUE
        {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// No-op on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
pub(crate) fn attach_parent_console_if_needed() {}
