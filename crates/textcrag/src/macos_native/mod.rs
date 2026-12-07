//! Native macOS desktop integration: system menu bar (`NSApp.mainMenu`), unified
//! `NSWindow` Dark/Light appearance, dirty-document close-button dot, title sync,
//! and native titlebar double-click behavior.
//!
//! Pure menu/title/gating logic lives in [`model`] so it compiles and unit-tests cleanly on all
//! platforms; `AppKit` FFI is isolated inside `bridge` under `#[cfg(target_os = "macos")]`.

#[cfg(target_os = "macos")]
mod bridge;
mod model;

#[cfg(test)]
mod tests;

#[cfg(target_os = "macos")]
pub(crate) use bridge::{extract_macos_window, is_primary_mouse_button_down, MacWindowHandle};
pub(crate) use model::format_macos_window_title;
#[cfg(any(target_os = "macos", test))]
pub(crate) use model::{
    macos_window_title_matches, should_dispatch_macos_menu_command, MacMenuCommand, MacMenuSyncView,
};

#[cfg(any(target_os = "macos", test))]
use crag_core::KeymapRegistry;
#[cfg(any(target_os = "macos", test))]
use model::{build_macos_menu_bar_spec, MacMenuSyncKey};

/// Runtime owner for the native macOS global menu bar (`NSApp.mainMenu`).
#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
pub(crate) struct MacMenuHost {
    #[cfg(target_os = "macos")]
    bridge: Option<bridge::MacMenuBridge>,
    last_key: Option<MacMenuSyncKey>,
    #[cfg(test)]
    shortcut_recording_state: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    queued_test_commands: Vec<MacMenuCommand>,
    #[cfg(test)]
    sync_apply_count: usize,
}

#[cfg(any(target_os = "macos", test))]
impl MacMenuHost {
    /// Initializes the live macOS `AppKit` menu bar bridge on macOS GUI launches.
    ///
    /// Returns `true` only when `AppKit` bridge initialization succeeded (main thread available).
    #[cfg(target_os = "macos")]
    pub(crate) fn activate(&mut self, egui_ctx: egui::Context) -> bool {
        self.bridge = bridge::MacMenuBridge::new(egui_ctx);
        self.last_key = None;
        self.bridge.is_some()
    }

    /// Synchronizes `NSApp.mainMenu` only when `view` differs from the last applied key.
    ///
    /// Borrows `&[PathBuf]` during comparison so steady-state frames incur zero clones.
    /// Returns `true` when the menu specification was rebuilt.
    pub(crate) fn sync_if_changed(
        &mut self,
        view: MacMenuSyncView<'_>,
        keymap: &KeymapRegistry,
    ) -> bool {
        if self
            .last_key
            .as_ref()
            .is_some_and(|k| k.matches_view(&view))
        {
            return false;
        }
        let key = MacMenuSyncKey::from_view(view);
        let menus = build_macos_menu_bar_spec(&key, keymap);
        #[cfg(target_os = "macos")]
        if let Some(ref br) = self.bridge {
            br.apply_menu_bar(&menus);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = menus;
        #[cfg(test)]
        {
            self.sync_apply_count += 1;
        }
        self.last_key = Some(key);
        true
    }

    /// Toggles whether `SettingsDialog` is currently recording a shortcut chord so reserved
    /// macOS menu chords (`Cmd+Q`, `Cmd+H`, `Opt+Cmd+H`, `Cmd+M`, `Ctrl+Cmd+F`) pass through
    /// to `egui` without rebuilding `NSMenu`.
    pub(crate) fn set_shortcut_recording(&self, recording: bool) {
        #[cfg(test)]
        self.shortcut_recording_state
            .store(recording, std::sync::atomic::Ordering::Relaxed);
        #[cfg(target_os = "macos")]
        if let Some(ref br) = self.bridge {
            br.set_shortcut_recording(recording);
        }
    }

    /// Drains any pending commands clicked in the native macOS menu bar.
    pub(crate) fn drain_commands(&mut self, out: &mut Vec<MacMenuCommand>) {
        #[cfg(test)]
        out.append(&mut self.queued_test_commands);
        #[cfg(target_os = "macos")]
        if let Some(ref br) = self.bridge {
            br.drain_commands(out);
        }
    }

    #[cfg(test)]
    pub(crate) fn is_shortcut_recording(&self) -> bool {
        self.shortcut_recording_state
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn push_test_command(&mut self, cmd: MacMenuCommand) {
        self.queued_test_commands.push(cmd);
    }

    #[cfg(test)]
    pub(crate) fn sync_apply_count(&self) -> usize {
        self.sync_apply_count
    }

    #[cfg(test)]
    pub(crate) fn invalidate(&mut self) {
        self.last_key = None;
    }
}
