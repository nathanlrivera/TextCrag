//! Native macOS desktop integration: system menu bar (`NSApp.mainMenu`), unified
//! `NSWindow` Dark/Light appearance, dirty-document close-button dot, and window zoom.
//!
//! Pure menu/title logic lives in [`model`] so it compiles and unit-tests cleanly on all
//! platforms; `AppKit` FFI is isolated inside `bridge` under `#[cfg(target_os = "macos")]`.

#[cfg(target_os = "macos")]
mod bridge;
mod model;

#[cfg(test)]
mod tests;

#[cfg(target_os = "macos")]
pub(crate) use model::build_macos_menu_bar_spec;
pub(crate) use model::{format_macos_window_title, MacMenuCommand, MacMenuSyncKey};

use crag_core::KeymapRegistry;

/// Runtime owner for the native macOS global menu bar (`NSApp.mainMenu`).
///
/// On non-macOS targets (or in headless tests), this is a zero-cost inert holder.
#[derive(Default)]
pub(crate) struct MacMenuHost {
    #[cfg(target_os = "macos")]
    bridge: Option<bridge::MacMenuBridge>,
    last_key: Option<MacMenuSyncKey>,
}

impl MacMenuHost {
    /// Initializes the live macOS `AppKit` menu bar bridge on macOS GUI launches.
    #[cfg(target_os = "macos")]
    pub(crate) fn activate(&mut self, egui_ctx: egui::Context) {
        self.bridge = bridge::MacMenuBridge::new(egui_ctx);
        self.last_key = None;
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn activate(&mut self, _egui_ctx: egui::Context) {}

    /// Synchronizes `NSApp.mainMenu` whenever [`MacMenuSyncKey`] changes.
    pub(crate) fn sync(&mut self, key: MacMenuSyncKey, keymap: &KeymapRegistry) {
        if self.last_key.as_ref() == Some(&key) {
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(ref br) = self.bridge {
            let menus = build_macos_menu_bar_spec(&key, keymap);
            br.apply_menu_bar(&menus);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = keymap;
        self.last_key = Some(key);
    }

    /// Drains any pending commands clicked in the native macOS menu bar.
    pub(crate) fn drain_commands(&self, out: &mut Vec<MacMenuCommand>) {
        #[cfg(target_os = "macos")]
        if let Some(ref br) = self.bridge {
            br.drain_commands(out);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = out;
    }
}

/// Extracts the raw macOS `NSWindow` pointer from an `eframe` [`eframe::CreationContext`].
#[cfg(target_os = "macos")]
pub(crate) fn extract_macos_window(cc: &eframe::CreationContext<'_>) -> Option<usize> {
    bridge::extract_macos_window_impl(cc)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn extract_macos_window(_cc: &eframe::CreationContext<'_>) -> Option<usize> {
    None
}

/// Syncs `NSWindow` dark/light `NSAppearance`, background color, and transparent unified titlebar.
#[cfg(target_os = "macos")]
pub(crate) fn sync_macos_window_appearance(ns_window_ptr: usize, bg_rgb: [u8; 3], dark_mode: bool) {
    bridge::sync_macos_window_appearance_impl(ns_window_ptr, bg_rgb, dark_mode);
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn sync_macos_window_appearance(
    _ns_window_ptr: usize,
    _bg_rgb: [u8; 3],
    _dark_mode: bool,
) {
}

/// Syncs the native macOS dirty-document indicator dot inside the red close traffic light.
#[cfg(target_os = "macos")]
pub(crate) fn sync_macos_document_edited(ns_window_ptr: usize, edited: bool) {
    bridge::sync_macos_document_edited_impl(ns_window_ptr, edited);
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn sync_macos_document_edited(_ns_window_ptr: usize, _edited: bool) {}

/// Performs native macOS window zoom (double-click on unified titlebar).
#[cfg(target_os = "macos")]
pub(crate) fn perform_macos_window_zoom(ns_window_ptr: usize) {
    bridge::perform_macos_window_zoom_impl(ns_window_ptr);
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn perform_macos_window_zoom(_ns_window_ptr: usize) {}
