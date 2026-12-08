//! Platform-specific Windows Win32 & DWM helpers: `HWND` extraction, startup maximize
//! transition suppression, Windows 11 DWM dark-mode / titlebar / border tinting, and
//! parent-console attachment for CLI output under `windows_subsystem = "windows"`.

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

#[cfg(target_os = "windows")]
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: isize,
        dw_attribute: u32,
        pv_attribute: *const std::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
}

/// Toggles `DWMWA_TRANSITIONS_FORCEDISABLED` on a Win32 `HWND` so the window snaps
/// immediately to its maximized state at startup instead of playing DWM's zoom animation.
#[cfg(target_os = "windows")]
pub(crate) fn set_dwm_transitions_disabled(hwnd: isize, disabled: bool) {
    const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;

    if hwnd == 0 {
        return;
    }

    let val: i32 = i32::from(disabled);
    // SAFETY: `DwmSetWindowAttribute` is a standard Win32 DWM API; `val` is a valid 4-byte
    // `BOOL` (`i32`) stack value outliving the call, and an invalid `HWND` simply returns an
    // `HRESULT` error code without undefined behavior.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            std::ptr::addr_of!(val).cast(),
            4,
        );
    }
}

/// No-op on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
pub(crate) fn set_dwm_transitions_disabled(hwnd: isize, disabled: bool) {
    let _ = (hwnd, disabled);
}

/// Syncs Windows 11 DWM immersive dark mode, native titlebar caption color, and window border
/// color with `TextCrag`'s active shell surface so the OS titlebar blends seamlessly into the app.
/// Silently ignored on Windows 10 builds where caption/border tinting attributes are unavailable.
#[cfg(target_os = "windows")]
pub(crate) fn sync_dwm_window_colors(
    hwnd: isize,
    caption_rgb: [u8; 3],
    border_rgb: [u8; 3],
    dark_mode: bool,
) {
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;

    if hwnd == 0 {
        return;
    }

    let dark_val: u32 = u32::from(dark_mode);
    let caption_colorref: u32 = u32::from(caption_rgb[0])
        | (u32::from(caption_rgb[1]) << 8)
        | (u32::from(caption_rgb[2]) << 16);
    let border_colorref: u32 = u32::from(border_rgb[0])
        | (u32::from(border_rgb[1]) << 8)
        | (u32::from(border_rgb[2]) << 16);

    // SAFETY: Standard Win32 DWM attributes taking a 4-byte `BOOL`/`COLORREF` (`u32`) stack value
    // outliving the call; unsupported attributes or invalid HWNDs return an ignored HRESULT.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::addr_of!(dark_val).cast(),
            4,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            std::ptr::addr_of!(caption_colorref).cast(),
            4,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            std::ptr::addr_of!(border_colorref).cast(),
            4,
        );
    }
}

/// No-op on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
pub(crate) fn sync_dwm_window_colors(
    hwnd: isize,
    caption_rgb: [u8; 3],
    border_rgb: [u8; 3],
    dark_mode: bool,
) {
    let _ = (hwnd, caption_rgb, border_rgb, dark_mode);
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
        fn SetStdHandle(n_std_handle: u32, h_handle: isize) -> i32;
        fn AttachConsole(dw_process_id: u32) -> i32;
    }

    // SAFETY: Standard Win32 kernel32 console handle query and optional parent-console attach.
    unsafe {
        let out_handle = GetStdHandle(STD_OUTPUT_HANDLE);
        let err_handle = GetStdHandle(STD_ERROR_HANDLE);
        let out_valid = out_handle != 0 && out_handle != INVALID_HANDLE_VALUE;
        let err_valid = err_handle != 0 && err_handle != INVALID_HANDLE_VALUE;
        if (!out_valid || !err_valid) && AttachConsole(ATTACH_PARENT_PROCESS) != 0 {
            if out_valid {
                let _ = SetStdHandle(STD_OUTPUT_HANDLE, out_handle);
            }
            if err_valid {
                let _ = SetStdHandle(STD_ERROR_HANDLE, err_handle);
            }
        }
    }
}

/// No-op on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
pub(crate) fn attach_parent_console_if_needed() {}
