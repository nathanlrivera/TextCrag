//! Platform-specific Windows Win32 & DWM helpers: `HWND` extraction, startup maximize
//! transition suppression, Win32 per-monitor DPI drag guard (`WM_DPICHANGED` /
//! `WM_WINDOWPOSCHANGING`), Windows 11 DWM dark-mode / titlebar / border tinting, and
//! parent-console attachment for CLI output under `windows_subsystem = "windows"`.

/// Win32-compatible `RECT` layout (`left`, `top`, `right`, `bottom`).
#[cfg(any(target_os = "windows", test))]
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WinRect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

#[cfg(any(target_os = "windows", test))]
impl WinRect {
    /// Returns `true` when `right > left` and `bottom > top` (negative multi-monitor coordinates are valid).
    pub(crate) const fn is_valid(self) -> bool {
        self.right > self.left && self.bottom > self.top
    }

    pub(crate) const fn width(self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    pub(crate) const fn height(self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }
}

#[cfg(any(target_os = "windows", test))]
pub(crate) const SWP_NOSIZE: u32 = 0x0001;
#[cfg(any(target_os = "windows", test))]
pub(crate) const SWP_NOMOVE: u32 = 0x0002;

/// Pure state machine tracking Win32 modal drag/resize loops (`WM_ENTERSIZEMOVE`..`WM_EXITSIZEMOVE`)
/// and the OS-suggested rectangle across `WM_DPICHANGED` -> `WM_WINDOWPOSCHANGING`.
#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DpiDragGuardState {
    pub(crate) in_size_move: bool,
    pub(crate) pending_dpi_suggested_rect: Option<WinRect>,
}

#[cfg(any(target_os = "windows", test))]
impl DpiDragGuardState {
    pub(crate) fn on_enter_size_move(&mut self) {
        self.in_size_move = true;
    }

    pub(crate) fn on_exit_size_move(&mut self) {
        self.in_size_move = false;
    }

    /// Captures Windows' `WM_DPICHANGED` suggested rectangle (unless maximized or invalid),
    /// returning the prior pending rectangle so nested DPI notifications can restore cleanly.
    pub(crate) fn begin_dpi_change(
        &mut self,
        suggested: Option<WinRect>,
        is_maximized: bool,
    ) -> Option<WinRect> {
        let next = if is_maximized {
            None
        } else {
            suggested.filter(|r| r.is_valid())
        };
        std::mem::replace(&mut self.pending_dpi_suggested_rect, next)
    }

    pub(crate) fn end_dpi_change(&mut self, previous: Option<WinRect>) {
        self.pending_dpi_suggested_rect = previous;
    }

    /// Replaces `winit`'s computed move/resize coordinates with the OS-suggested `WM_DPICHANGED`
    /// rectangle during `WM_WINDOWPOSCHANGING` so `winit 0.30.13`'s `MonitorFromWindow` nudge loop
    /// cannot bounce the window back across monitor boundaries.
    pub(crate) fn apply_pending_dpi_rect(
        &mut self,
        x: &mut i32,
        y: &mut i32,
        cx: &mut i32,
        cy: &mut i32,
        flags: u32,
    ) -> bool {
        if (flags & (SWP_NOSIZE | SWP_NOMOVE)) != 0 {
            return false;
        }
        let Some(rect) = self.pending_dpi_suggested_rect.take() else {
            return false;
        };
        if !rect.is_valid() {
            return false;
        }
        *x = rect.left;
        *y = rect.top;
        *cx = rect.width();
        *cy = rect.height();
        true
    }
}

#[cfg(target_os = "windows")]
mod dpi_hook {
    use super::{DpiDragGuardState, WinRect};
    use std::cell::RefCell;
    use std::collections::HashMap;

    const GWLP_WNDPROC: i32 = -4;
    const WM_WINDOWPOSCHANGING: u32 = 0x0046;
    const WM_NCDESTROY: u32 = 0x0082;
    const WM_ENTERSIZEMOVE: u32 = 0x0231;
    const WM_EXITSIZEMOVE: u32 = 0x0232;
    const WM_DPICHANGED: u32 = 0x02E0;

    #[repr(C)]
    struct WindowPos {
        hwnd: isize,
        hwnd_insert_after: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    }

    struct WindowHookEntry {
        prev_wndproc: isize,
        guard: DpiDragGuardState,
    }

    struct DpiScopeGuard {
        hwnd: isize,
        previous: Option<WinRect>,
    }

    impl Drop for DpiScopeGuard {
        fn drop(&mut self) {
            let previous = self.previous;
            with_guard_mut(self.hwnd, |g| g.end_dpi_change(previous));
        }
    }

    thread_local! {
        static DPI_HOOKS: RefCell<HashMap<isize, WindowHookEntry>> = RefCell::new(HashMap::new());
    }

    #[link(name = "user32")]
    extern "system" {
        fn CallWindowProcW(
            lp_prev_wnd_func: isize,
            hwnd: isize,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> isize;
        fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn IsZoomed(hwnd: isize) -> i32;
        #[cfg(target_pointer_width = "64")]
        fn GetWindowLongPtrW(hwnd: isize, n_index: i32) -> isize;
        #[cfg(target_pointer_width = "64")]
        fn SetWindowLongPtrW(hwnd: isize, n_index: i32, dw_new_long: isize) -> isize;
        #[cfg(target_pointer_width = "32")]
        fn GetWindowLongW(hwnd: isize, n_index: i32) -> i32;
        #[cfg(target_pointer_width = "32")]
        fn SetWindowLongW(hwnd: isize, n_index: i32, dw_new_long: i32) -> i32;
    }

    unsafe fn get_window_long_ptr(hwnd: isize, n_index: i32) -> isize {
        #[cfg(target_pointer_width = "64")]
        {
            // SAFETY: Caller ensures `hwnd` and `n_index` are valid for `GetWindowLongPtrW`.
            unsafe { GetWindowLongPtrW(hwnd, n_index) }
        }
        #[cfg(target_pointer_width = "32")]
        {
            // SAFETY: Caller ensures `hwnd` and `n_index` are valid for `GetWindowLongW`.
            unsafe { GetWindowLongW(hwnd, n_index) as isize }
        }
    }

    unsafe fn set_window_long_ptr(hwnd: isize, n_index: i32, new_val: isize) -> isize {
        #[cfg(target_pointer_width = "64")]
        {
            // SAFETY: Caller ensures `hwnd`, `n_index`, and `new_val` are valid for `SetWindowLongPtrW`.
            unsafe { SetWindowLongPtrW(hwnd, n_index, new_val) }
        }
        #[cfg(target_pointer_width = "32")]
        {
            // SAFETY: Caller ensures `hwnd`, `n_index`, and `new_val` are valid for `SetWindowLongW`.
            unsafe { SetWindowLongW(hwnd, n_index, new_val as i32) as isize }
        }
    }

    fn hook_proc_addr() -> isize {
        let f: unsafe extern "system" fn(isize, u32, usize, isize) -> isize = dpi_drag_wndproc;
        f as *const () as isize
    }

    fn prev_wndproc_for(hwnd: isize) -> Option<isize> {
        DPI_HOOKS
            .try_with(|hooks| {
                hooks
                    .try_borrow()
                    .ok()
                    .and_then(|map| map.get(&hwnd).map(|e| e.prev_wndproc))
            })
            .ok()
            .flatten()
    }

    fn with_guard_mut<R>(hwnd: isize, f: impl FnOnce(&mut DpiDragGuardState) -> R) -> Option<R> {
        DPI_HOOKS
            .try_with(|hooks| {
                hooks
                    .try_borrow_mut()
                    .ok()
                    .and_then(|mut map| map.get_mut(&hwnd).map(|e| f(&mut e.guard)))
            })
            .ok()
            .flatten()
    }

    fn remove_hook_entry(hwnd: isize) -> Option<isize> {
        DPI_HOOKS
            .try_with(|hooks| {
                hooks
                    .try_borrow_mut()
                    .ok()
                    .and_then(|mut map| map.remove(&hwnd).map(|e| e.prev_wndproc))
            })
            .ok()
            .flatten()
    }

    unsafe extern "system" fn dpi_drag_wndproc(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        if msg == WM_NCDESTROY {
            let prev = remove_hook_entry(hwnd);
            if let Some(prev_wndproc) = prev {
                // SAFETY: `hwnd` is being destroyed (`WM_NCDESTROY`); restore `GWLP_WNDPROC` if our
                // proc is still installed at the head, then chain `WM_NCDESTROY` to `prev_wndproc`.
                unsafe {
                    if get_window_long_ptr(hwnd, GWLP_WNDPROC) == hook_proc_addr() {
                        let _ = set_window_long_ptr(hwnd, GWLP_WNDPROC, prev_wndproc);
                    }
                    return CallWindowProcW(prev_wndproc, hwnd, msg, wparam, lparam);
                }
            }
            // SAFETY: No recorded previous `WNDPROC`; forward to `DefWindowProcW`.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }

        let Some(prev_wndproc) = prev_wndproc_for(hwnd) else {
            // SAFETY: `hwnd` has no active hook entry; forward to `DefWindowProcW`.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        };

        match msg {
            WM_ENTERSIZEMOVE => {
                with_guard_mut(hwnd, DpiDragGuardState::on_enter_size_move);
                // SAFETY: `prev_wndproc` is the non-null original `WNDPROC` recorded on install.
                unsafe { CallWindowProcW(prev_wndproc, hwnd, msg, wparam, lparam) }
            }
            WM_EXITSIZEMOVE => {
                with_guard_mut(hwnd, DpiDragGuardState::on_exit_size_move);
                // SAFETY: `prev_wndproc` is the non-null original `WNDPROC` recorded on install.
                unsafe { CallWindowProcW(prev_wndproc, hwnd, msg, wparam, lparam) }
            }
            WM_DPICHANGED => {
                let suggested = if lparam != 0 {
                    // SAFETY: `WM_DPICHANGED` passes a valid `*const RECT` (`WinRect`) in `lparam`.
                    Some(unsafe { *(lparam as *const WinRect) })
                } else {
                    None
                };
                // SAFETY: `IsZoomed` is a read-only Win32 query on a valid `HWND`.
                let is_maximized = unsafe { IsZoomed(hwnd) != 0 };
                let previous =
                    with_guard_mut(hwnd, |g| g.begin_dpi_change(suggested, is_maximized)).flatten();
                let _scope = DpiScopeGuard { hwnd, previous };
                // SAFETY: `prev_wndproc` is the non-null original `WNDPROC` recorded on install.
                unsafe { CallWindowProcW(prev_wndproc, hwnd, msg, wparam, lparam) }
            }
            WM_WINDOWPOSCHANGING => {
                if lparam != 0 {
                    // SAFETY: `WM_WINDOWPOSCHANGING` passes a valid `*mut WINDOWPOS` in `lparam`.
                    let wp = unsafe { &mut *(lparam as *mut WindowPos) };
                    with_guard_mut(hwnd, |g| {
                        g.apply_pending_dpi_rect(
                            &mut wp.x, &mut wp.y, &mut wp.cx, &mut wp.cy, wp.flags,
                        );
                    });
                }
                // SAFETY: `prev_wndproc` is the non-null original `WNDPROC` recorded on install.
                unsafe { CallWindowProcW(prev_wndproc, hwnd, msg, wparam, lparam) }
            }
            _ => {
                // SAFETY: `prev_wndproc` is the non-null original `WNDPROC` recorded on install.
                unsafe { CallWindowProcW(prev_wndproc, hwnd, msg, wparam, lparam) }
            }
        }
    }

    pub(super) fn install(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        let already_installed = DPI_HOOKS
            .try_with(|hooks| hooks.try_borrow().is_ok_and(|map| map.contains_key(&hwnd)))
            .unwrap_or(false);
        if already_installed {
            return;
        }

        let hook_addr = hook_proc_addr();
        // SAFETY: `hwnd` is non-zero; reading `GWLP_WNDPROC` checks for an active `WNDPROC`.
        let current_proc = unsafe { get_window_long_ptr(hwnd, GWLP_WNDPROC) };
        if current_proc == 0 || current_proc == hook_addr {
            return;
        }

        // SAFETY: Subclassing `hwnd` with `dpi_drag_wndproc`, preserving the previous `WNDPROC`.
        let prev_wndproc = unsafe { set_window_long_ptr(hwnd, GWLP_WNDPROC, hook_addr) };
        if prev_wndproc == 0 || prev_wndproc == hook_addr {
            return;
        }

        let inserted = DPI_HOOKS
            .try_with(|hooks| {
                if let Ok(mut map) = hooks.try_borrow_mut() {
                    map.insert(
                        hwnd,
                        WindowHookEntry {
                            prev_wndproc,
                            guard: DpiDragGuardState::default(),
                        },
                    );
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if !inserted {
            // SAFETY: Restore `prev_wndproc` if recording the hook entry failed.
            unsafe {
                let _ = set_window_long_ptr(hwnd, GWLP_WNDPROC, prev_wndproc);
            }
        }
    }

    pub(super) fn is_in_size_move(hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        DPI_HOOKS
            .try_with(|hooks| {
                hooks
                    .try_borrow()
                    .ok()
                    .and_then(|map| map.get(&hwnd).map(|e| e.guard.in_size_move))
                    .unwrap_or(false)
            })
            .unwrap_or(false)
    }

    #[cfg(test)]
    pub(super) fn has_hook_entry(hwnd: isize) -> bool {
        DPI_HOOKS
            .try_with(|hooks| {
                hooks
                    .try_borrow()
                    .ok()
                    .is_some_and(|map| map.contains_key(&hwnd))
            })
            .unwrap_or(false)
    }
}

/// Installs the Win32 `GWLP_WNDPROC` subclass guarding `WM_DPICHANGED` -> `WM_WINDOWPOSCHANGING`
/// against `winit 0.30.13`'s cross-monitor nudge loop and tracking `WM_ENTERSIZEMOVE`/`WM_EXITSIZEMOVE`.
#[cfg(target_os = "windows")]
pub(crate) fn install_dpi_drag_subclass(hwnd: isize) {
    dpi_hook::install(hwnd);
}

/// No-op on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
pub(crate) fn install_dpi_drag_subclass(hwnd: isize) {
    let _ = hwnd;
}

/// Returns `true` while the Win32 `HWND` is inside an OS modal move/resize loop
/// (`WM_ENTERSIZEMOVE`..`WM_EXITSIZEMOVE`).
#[cfg(target_os = "windows")]
pub(crate) fn is_window_in_size_move(hwnd: isize) -> bool {
    dpi_hook::is_in_size_move(hwnd)
}

/// Always `false` on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
pub(crate) fn is_window_in_size_move(hwnd: isize) -> bool {
    let _ = hwnd;
    false
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win_rect_validation_and_dimensions_support_negative_monitors() {
        let neg_monitor = WinRect {
            left: -1920,
            top: -200,
            right: -640,
            bottom: 880,
        };
        assert!(neg_monitor.is_valid());
        assert_eq!(neg_monitor.width(), 1280);
        assert_eq!(neg_monitor.height(), 1080);

        let zero_width = WinRect {
            left: 100,
            top: 100,
            right: 100,
            bottom: 500,
        };
        assert!(!zero_width.is_valid());

        let inverted_height = WinRect {
            left: 0,
            top: 300,
            right: 800,
            bottom: 200,
        };
        assert!(!inverted_height.is_valid());
    }

    #[test]
    fn dpi_drag_guard_rewrites_suggested_rect_once_and_ignores_partial_swp_flags() {
        let mut guard = DpiDragGuardState::default();
        let suggested = WinRect {
            left: -1200,
            top: 40,
            right: 0,
            bottom: 840,
        };
        assert_eq!(guard.begin_dpi_change(Some(suggested), false), None);

        // Partial `SetWindowPos` flags (`SWP_NOMOVE` / `SWP_NOSIZE`) must neither rewrite nor consume.
        let (mut x, mut y, mut cx, mut cy) = (10, 20, 300, 400);
        assert!(!guard.apply_pending_dpi_rect(&mut x, &mut y, &mut cx, &mut cy, SWP_NOMOVE));
        assert_eq!((x, y, cx, cy), (10, 20, 300, 400));
        assert!(!guard.apply_pending_dpi_rect(&mut x, &mut y, &mut cx, &mut cy, SWP_NOSIZE));
        assert_eq!((x, y, cx, cy), (10, 20, 300, 400));

        // Full move+resize (`SWP_NOZORDER | SWP_NOACTIVATE`) applies `suggested` and consumes it.
        assert!(guard.apply_pending_dpi_rect(&mut x, &mut y, &mut cx, &mut cy, 0x0014));
        assert_eq!((x, y, cx, cy), (-1200, 40, 1200, 800));

        // Subsequent `WM_WINDOWPOSCHANGING` must pass through untouched.
        let (mut x2, mut y2, mut cx2, mut cy2) = (50, 60, 700, 500);
        assert!(!guard.apply_pending_dpi_rect(&mut x2, &mut y2, &mut cx2, &mut cy2, 0x0014));
        assert_eq!((x2, y2, cx2, cy2), (50, 60, 700, 500));
    }

    #[test]
    fn dpi_drag_guard_ignores_maximized_and_invalid_rects_and_restores_nested_scopes() {
        let mut guard = DpiDragGuardState::default();
        guard.on_enter_size_move();
        assert!(guard.in_size_move);

        let outer = WinRect {
            left: 100,
            top: 100,
            right: 1100,
            bottom: 800,
        };
        assert_eq!(guard.begin_dpi_change(Some(outer), false), None);

        // Nested `WM_DPICHANGED` saves `outer` and replaces with `inner`.
        let inner = WinRect {
            left: 200,
            top: 150,
            right: 1400,
            bottom: 950,
        };
        let prev = guard.begin_dpi_change(Some(inner), false);
        assert_eq!(prev, Some(outer));

        let (mut x, mut y, mut cx, mut cy) = (0, 0, 10, 10);
        assert!(guard.apply_pending_dpi_rect(&mut x, &mut y, &mut cx, &mut cy, 0));
        assert_eq!((x, y, cx, cy), (200, 150, 1200, 800));

        // Scope cleanup restores `outer`, and outer early-return cleanup clears pending state.
        guard.end_dpi_change(prev);
        assert_eq!(guard.pending_dpi_suggested_rect, Some(outer));
        guard.end_dpi_change(None);
        assert_eq!(guard.pending_dpi_suggested_rect, None);

        // Maximized and invalid rects clear any pending rect rather than overriding.
        assert_eq!(guard.begin_dpi_change(Some(outer), true), None);
        assert_eq!(guard.pending_dpi_suggested_rect, None);

        let invalid = WinRect {
            left: 500,
            top: 100,
            right: 400,
            bottom: 300,
        };
        assert_eq!(guard.begin_dpi_change(Some(invalid), false), None);
        assert_eq!(guard.pending_dpi_suggested_rect, None);

        guard.on_exit_size_move();
        assert!(!guard.in_size_move);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn win32_subclass_overrides_winit_dpi_nudge_with_suggested_rect() {
        use std::cell::RefCell;
        use std::ptr;

        const WM_WINDOWPOSCHANGING: u32 = 0x0046;
        const WM_ENTERSIZEMOVE: u32 = 0x0231;
        const WM_EXITSIZEMOVE: u32 = 0x0232;
        const WM_DPICHANGED: u32 = 0x02E0;
        const SWP_NOZORDER: u32 = 0x0004;
        const SWP_NOACTIVATE: u32 = 0x0010;
        const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;

        #[repr(C)]
        struct TestWindowPos {
            hwnd: isize,
            hwnd_insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        }

        #[repr(C)]
        struct TestWndClassW {
            style: u32,
            lpfn_wnd_proc: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
            cb_cls_extra: i32,
            cb_wnd_extra: i32,
            h_instance: isize,
            h_icon: isize,
            h_cursor: isize,
            hbr_background: isize,
            lpsz_menu_name: *const u16,
            lpsz_class_name: *const u16,
        }

        #[derive(Default)]
        struct MockWindowLog {
            saw_dpi_changed: bool,
            seen_pos_changes: Vec<(i32, i32, i32, i32)>,
        }

        thread_local! {
            static MOCK_LOG: RefCell<MockWindowLog> = RefCell::new(MockWindowLog::default());
        }

        #[link(name = "kernel32")]
        extern "system" {
            fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
        }

        #[link(name = "user32")]
        extern "system" {
            fn RegisterClassW(lp_wnd_class: *const TestWndClassW) -> u16;
            fn UnregisterClassW(lp_class_name: *const u16, h_instance: isize) -> i32;
            fn CreateWindowExW(
                dw_ex_style: u32,
                lp_class_name: *const u16,
                lp_window_name: *const u16,
                dw_style: u32,
                x: i32,
                y: i32,
                n_width: i32,
                n_height: i32,
                hwnd_parent: isize,
                h_menu: isize,
                h_instance: isize,
                lp_param: *const std::ffi::c_void,
            ) -> isize;
            fn DestroyWindow(hwnd: isize) -> i32;
            fn SendMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
            fn SetWindowPos(
                hwnd: isize,
                hwnd_insert_after: isize,
                x: i32,
                y: i32,
                cx: i32,
                cy: i32,
                flags: u32,
            ) -> i32;
            fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        }

        unsafe extern "system" fn mock_winit_wndproc(
            hwnd: isize,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> isize {
            match msg {
                WM_DPICHANGED => {
                    MOCK_LOG.with(|log| log.borrow_mut().saw_dpi_changed = true);
                    // Simulate `winit 0.30.13` computing a wrong nudged/rescaled outer rect.
                    // SAFETY: `hwnd` is a valid test window handle created on this thread.
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            0,
                            -50,
                            -60,
                            777,
                            666,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                    0
                }
                WM_WINDOWPOSCHANGING => {
                    if lparam != 0 {
                        // SAFETY: Win32 `WM_WINDOWPOSCHANGING` provides a valid `*const WINDOWPOS`.
                        let wp = unsafe { &*(lparam as *const TestWindowPos) };
                        MOCK_LOG.with(|log| {
                            log.borrow_mut()
                                .seen_pos_changes
                                .push((wp.x, wp.y, wp.cx, wp.cy));
                        });
                    }
                    // SAFETY: Forwarding to `DefWindowProcW` for default `WINDOWPOS` handling.
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
                _ => {
                    // SAFETY: Forwarding unhandled messages to `DefWindowProcW`.
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
        }

        struct WindowCleanup {
            hwnd: isize,
            class_name: Vec<u16>,
            h_instance: isize,
        }

        impl Drop for WindowCleanup {
            fn drop(&mut self) {
                // SAFETY: Test-owned `HWND` and window class cleanup.
                unsafe {
                    if self.hwnd != 0 {
                        let _ = DestroyWindow(self.hwnd);
                    }
                    let _ = UnregisterClassW(self.class_name.as_ptr(), self.h_instance);
                }
            }
        }

        MOCK_LOG.with(|log| *log.borrow_mut() = MockWindowLog::default());

        let class_name: Vec<u16> = format!("TextCragDpiHookTest_{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "DpiHookTest\0".encode_utf16().collect();

        // SAFETY: Null module handle queries the current executable `HINSTANCE`.
        let h_instance = unsafe { GetModuleHandleW(ptr::null()) };
        assert_ne!(h_instance, 0);

        let wc = TestWndClassW {
            style: 0,
            lpfn_wnd_proc: mock_winit_wndproc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: 0,
            h_cursor: 0,
            hbr_background: 0,
            lpsz_menu_name: ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
        };

        // SAFETY: `wc` lives on stack with valid null-terminated `lpsz_class_name`.
        let atom = unsafe { RegisterClassW(&wc) };
        assert_ne!(atom, 0);

        // SAFETY: Creating a hidden test window owned by this thread.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                800,
                600,
                0,
                0,
                h_instance,
                ptr::null(),
            )
        };
        assert_ne!(hwnd, 0);
        let mut cleanup = WindowCleanup {
            hwnd,
            class_name,
            h_instance,
        };

        install_dpi_drag_subclass(hwnd);
        install_dpi_drag_subclass(hwnd);
        assert!(dpi_hook::has_hook_entry(hwnd));
        assert!(!is_window_in_size_move(hwnd));

        // SAFETY: Sending synchronous `WM_ENTERSIZEMOVE` to test move-loop state tracking.
        unsafe {
            let _ = SendMessageW(hwnd, WM_ENTERSIZEMOVE, 0, 0);
        }
        assert!(is_window_in_size_move(hwnd));

        MOCK_LOG.with(|log| log.borrow_mut().seen_pos_changes.clear());
        let suggested = WinRect {
            left: -1280,
            top: 40,
            right: -80,
            bottom: 840,
        };
        // SAFETY: `suggested` is a valid stack `WinRect` passed as `WM_DPICHANGED`'s `lParam`.
        unsafe {
            let _ = SendMessageW(
                hwnd,
                WM_DPICHANGED,
                (96usize << 16) | 96usize,
                std::ptr::addr_of!(suggested) as isize,
            );
        }

        MOCK_LOG.with(|log| {
            let log = log.borrow();
            assert!(log.saw_dpi_changed);
            assert!(
                log.seen_pos_changes.contains(&(-1280, 40, 1200, 800)),
                "Expected suggested rect (-1280, 40, 1200, 800), got {:?}",
                log.seen_pos_changes
            );
            assert!(
                !log.seen_pos_changes.contains(&(-50, -60, 777, 666)),
                "Bogus winit rect leaked past subclass: {:?}",
                log.seen_pos_changes
            );
        });

        // Subsequent unrelated `SetWindowPos` must pass through untouched.
        MOCK_LOG.with(|log| log.borrow_mut().seen_pos_changes.clear());
        // SAFETY: Valid `SetWindowPos` on our test `HWND`.
        unsafe {
            let _ = SetWindowPos(hwnd, 0, 220, 140, 910, 620, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        MOCK_LOG.with(|log| {
            let log = log.borrow();
            assert!(
                log.seen_pos_changes.contains(&(220, 140, 910, 620)),
                "Expected unrelated SetWindowPos to remain untouched, got {:?}",
                log.seen_pos_changes
            );
        });

        // SAFETY: Sending synchronous `WM_EXITSIZEMOVE` to test move-loop exit tracking.
        unsafe {
            let _ = SendMessageW(hwnd, WM_EXITSIZEMOVE, 0, 0);
        }
        assert!(!is_window_in_size_move(hwnd));

        // Destroying the window fires `WM_NCDESTROY` and cleans up `DPI_HOOKS`.
        let destroyed_hwnd = cleanup.hwnd;
        cleanup.hwnd = 0;
        // SAFETY: Explicitly destroying the test window to assert `WM_NCDESTROY` cleanup.
        unsafe {
            let _ = DestroyWindow(destroyed_hwnd);
        }
        assert!(!dpi_hook::has_hook_entry(destroyed_hwnd));
    }
}
