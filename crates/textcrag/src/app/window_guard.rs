//! Pure, `egui`-independent state-transition and predicate helpers for window DPI
//! settling, maximize/unmaximize geometry tracking, focus-loss auto-save debouncing,
//! and dirty-tab/exit close guards.

use crate::widgets::tabs_and_splits::{EditorTab, TabKind};
use crag_core::{AppConfig, BufferId, TextBuffer};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Number of frames to pause panel/window geometry persistence after a cross-monitor DPI change.
pub(super) const DPI_SETTLE_FRAME_COUNT: u8 = 3;

/// Debounce delay before running focus-loss auto-save so OS drag/snap flickers do not stall UI.
pub(super) const FOCUS_LOSS_AUTOSAVE_DEBOUNCE: Duration = Duration::from_millis(250);

/// Result of advancing the cross-monitor DPI settle state machine by one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DpiStepOutcome {
    /// `true` while panels and window geometry should ignore transient resize events.
    pub(super) in_transition: bool,
    /// `true` on the exact frame the transition finishes and `dpi_epoch` advances.
    pub(super) settled_now: bool,
    /// `true` when the UI loop should schedule an immediate repaint.
    pub(super) request_repaint: bool,
}

/// Advances cross-monitor DPI settle tracking for a single frame.
pub(super) fn step_dpi_transition(
    last_ppp: &mut f32,
    settle_frames: &mut u8,
    dpi_epoch: &mut u32,
    cur_ppp: f32,
) -> DpiStepOutcome {
    let mut request_repaint = false;
    if *last_ppp == 0.0 {
        *last_ppp = cur_ppp;
    } else if (cur_ppp - *last_ppp).abs() > 0.01 {
        *last_ppp = cur_ppp;
        *settle_frames = DPI_SETTLE_FRAME_COUNT;
        request_repaint = true;
    }

    if *settle_frames > 0 {
        *settle_frames -= 1;
        request_repaint = true;
        let settled_now = *settle_frames == 0;
        if settled_now {
            *dpi_epoch = dpi_epoch.wrapping_add(1);
        }
        DpiStepOutcome {
            in_transition: true,
            settled_now,
            request_repaint,
        }
    } else {
        DpiStepOutcome {
            in_transition: false,
            settled_now: false,
            request_repaint,
        }
    }
}

/// Returns `true` when window maximize/size persistence and unmaximize restore commands may run.
pub(super) fn should_sync_window_geometry(
    in_dpi_transition: bool,
    in_size_move: bool,
    fullscreen: bool,
) -> bool {
    !in_dpi_transition && !in_size_move && !fullscreen
}

/// Side effects requested after updating persisted window maximize/size state from viewport metrics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct WindowGeometryUpdate {
    pub(super) save_config: bool,
    pub(super) restore_inner_size: Option<(f32, f32)>,
}

/// Updates `cfg.window_maximized`, `cfg.window_width`, and `cfg.window_height` from OS viewport
/// metrics, returning whether config should be saved or an unmaximized size restore issued.
pub(super) fn update_window_geometry_state(
    cfg: &mut AppConfig,
    restore_saved_size_on_unmaximize: &mut bool,
    minimized: bool,
    maximized: Option<bool>,
    inner_size: Option<(f32, f32)>,
) -> WindowGeometryUpdate {
    let mut out = WindowGeometryUpdate {
        save_config: false,
        restore_inner_size: None,
    };
    if minimized {
        return out;
    }
    let Some(max_now) = maximized else {
        return out;
    };
    let was_maximized = cfg.window_maximized;
    if max_now != was_maximized {
        cfg.window_maximized = max_now;
        out.save_config = true;
    }
    if !max_now {
        if was_maximized && std::mem::take(restore_saved_size_on_unmaximize) {
            out.restore_inner_size = Some((
                cfg.window_width.clamp(640.0, 7680.0),
                cfg.window_height.clamp(420.0, 4320.0),
            ));
        } else if let Some((w, h)) = inner_size {
            if w >= 480.0 && h >= 320.0 {
                cfg.window_width = w.round();
                cfg.window_height = h.round();
            }
        }
    }
    out
}

/// Decision emitted by [`evaluate_focus_loss_autosave`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FocusLossAutoSaveAction {
    None,
    SaveNow,
    WaitRepaint(Duration),
}

/// Updates debounced focus-loss tracking and decides whether to auto-save now or wait.
pub(super) fn evaluate_focus_loss_autosave(
    was_focused: &mut bool,
    focus_lost_since: &mut Option<Instant>,
    focused_now: bool,
    in_dpi_transition: bool,
    enabled: bool,
    now: Instant,
) -> FocusLossAutoSaveAction {
    if focused_now {
        *focus_lost_since = None;
    } else if *was_focused {
        *focus_lost_since = Some(now);
    }
    *was_focused = focused_now;

    if in_dpi_transition || !enabled {
        return FocusLossAutoSaveAction::None;
    }
    if let Some(lost_at) = *focus_lost_since {
        if now.saturating_duration_since(lost_at) >= FOCUS_LOSS_AUTOSAVE_DEBOUNCE {
            *focus_lost_since = None;
            FocusLossAutoSaveAction::SaveNow
        } else {
            FocusLossAutoSaveAction::WaitRepaint(Duration::from_millis(260))
        }
    } else {
        FocusLossAutoSaveAction::None
    }
}

/// Returns `true` when closing the window must show an exit confirmation modal.
pub(super) fn should_prompt_on_exit(
    has_dirty_buffers: bool,
    has_dirty_diff_or_merge: bool,
    confirm_exit: bool,
) -> bool {
    has_dirty_buffers || has_dirty_diff_or_merge || confirm_exit
}

/// Returns `true` if `buf` has unsaved text edits that must be protected from silent discard.
pub(super) fn buffer_is_dirty_for_close(buf: &TextBuffer) -> bool {
    buf.is_dirty() && !buf.is_binary
}

/// Returns `true` if `buf` can be silently auto-saved before closing its last tab or exiting.
pub(super) fn buffer_eligible_for_close_autosave(buf: &TextBuffer, has_conflict: bool) -> bool {
    !has_conflict && buf.is_dirty() && !buf.is_binary && !buf.read_only && buf.path.is_some()
}

/// Counts how many tabs in `tabs[indices]` reference each [`BufferId`].
pub(super) fn collect_closing_buffer_counts(
    tabs: &[EditorTab],
    indices: &[usize],
) -> HashMap<BufferId, usize> {
    let mut counts = HashMap::new();
    for &idx in indices {
        if let Some(TabKind::Buffer(bid)) = tabs.get(idx).map(|t| t.kind) {
            *counts.entry(bid).or_insert(0) += 1;
        }
    }
    counts
}

/// Returns `true` when closing `closing_count` tabs removes the final open view of a dirty buffer.
pub(super) fn is_last_dirty_buffer_reference(
    total_open_tabs: usize,
    closing_count: usize,
    buf: Option<&TextBuffer>,
) -> bool {
    total_open_tabs <= closing_count && buf.is_some_and(buffer_is_dirty_for_close)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmaximized_to_zoomed_persists_maximized_and_preserves_normal_dimensions() {
        let mut cfg = AppConfig {
            window_maximized: false,
            window_width: 1280.0,
            window_height: 760.0,
            ..AppConfig::default()
        };
        let mut restore_flag = false;

        // Transitioning into macOS zoom (`maximized == Some(true)`) records `window_maximized = true`
        // and requests a config save without overwriting the normal unmaximized dimensions.
        let zoomed = update_window_geometry_state(
            &mut cfg,
            &mut restore_flag,
            false,
            Some(true),
            Some((2560.0, 1415.0)),
        );
        assert_eq!(
            zoomed,
            WindowGeometryUpdate {
                save_config: true,
                restore_inner_size: None,
            }
        );
        assert!(cfg.window_maximized);
        assert_eq!((cfg.window_width, cfg.window_height), (1280.0, 760.0));

        // Subsequent zoomed frames stay no-ops and preserve saved normal dimensions.
        let steady_zoomed = update_window_geometry_state(
            &mut cfg,
            &mut restore_flag,
            false,
            Some(true),
            Some((2560.0, 1415.0)),
        );
        assert_eq!(
            steady_zoomed,
            WindowGeometryUpdate {
                save_config: false,
                restore_inner_size: None,
            }
        );
        assert_eq!((cfg.window_width, cfg.window_height), (1280.0, 760.0));

        // Un-zooming clears `window_maximized`, persists config, and records normal unmaximized size.
        let unzoomed = update_window_geometry_state(
            &mut cfg,
            &mut restore_flag,
            false,
            Some(false),
            Some((1320.0, 810.0)),
        );
        assert_eq!(
            unzoomed,
            WindowGeometryUpdate {
                save_config: true,
                restore_inner_size: None,
            }
        );
        assert!(!cfg.window_maximized);
        assert_eq!((cfg.window_width, cfg.window_height), (1320.0, 810.0));
    }

    #[test]
    fn launched_maximized_to_unzoomed_restores_saved_dimensions_and_ignores_minimized() {
        let mut cfg = AppConfig {
            window_maximized: true,
            window_width: 1360.0,
            window_height: 820.0,
            ..AppConfig::default()
        };
        let mut restore_flag = true;

        // Staying zoomed after launch preserves the pending restore flag and saved dimensions.
        let still_zoomed = update_window_geometry_state(
            &mut cfg,
            &mut restore_flag,
            false,
            Some(true),
            Some((2560.0, 1415.0)),
        );
        assert_eq!(
            still_zoomed,
            WindowGeometryUpdate {
                save_config: false,
                restore_inner_size: None,
            }
        );
        assert!(cfg.window_maximized);
        assert!(restore_flag);
        assert_eq!((cfg.window_width, cfg.window_height), (1360.0, 820.0));

        // Miniaturizing while launched-maximized must not clear maximized state or restore flag.
        let miniaturized = update_window_geometry_state(
            &mut cfg,
            &mut restore_flag,
            true,
            Some(false),
            Some((2560.0, 1415.0)),
        );
        assert_eq!(
            miniaturized,
            WindowGeometryUpdate {
                save_config: false,
                restore_inner_size: None,
            }
        );
        assert!(cfg.window_maximized);
        assert!(restore_flag);

        // Un-zooming clears `window_maximized`, requests config save, restores the saved normal
        // size instead of overwriting with the transient un-zoomed inner size, and clears the flag.
        let unzoomed = update_window_geometry_state(
            &mut cfg,
            &mut restore_flag,
            false,
            Some(false),
            Some((2400.0, 1300.0)),
        );
        assert_eq!(
            unzoomed,
            WindowGeometryUpdate {
                save_config: true,
                restore_inner_size: Some((1360.0, 820.0)),
            }
        );
        assert!(!cfg.window_maximized);
        assert!(!restore_flag);
        assert_eq!((cfg.window_width, cfg.window_height), (1360.0, 820.0));
    }

    #[test]
    fn window_geometry_sync_pauses_during_drag_dpi_transition_and_fullscreen() {
        assert!(should_sync_window_geometry(false, false, false));
        assert!(!should_sync_window_geometry(true, false, false));
        assert!(!should_sync_window_geometry(false, true, false));
        assert!(!should_sync_window_geometry(false, false, true));
        assert!(!should_sync_window_geometry(true, true, true));
    }
}
