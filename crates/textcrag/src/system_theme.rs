//! Cross-platform OS dark/light theme detection and live change watching backed by `dark-light`.

use crag_core::SystemColorScheme;
use crossbeam_channel::{unbounded, Receiver};
use std::thread;

fn map_dark_light_mode(mode: dark_light::Mode) -> Option<SystemColorScheme> {
    match mode {
        dark_light::Mode::Dark => Some(SystemColorScheme::Dark),
        dark_light::Mode::Light => Some(SystemColorScheme::Light),
        dark_light::Mode::Unspecified => None,
    }
}

/// Detects the current operating system dark/light preference, returning `None` when unspecified
/// or unavailable (e.g., headless environments or missing desktop portal).
pub(crate) fn detect_system_color_scheme() -> Option<SystemColorScheme> {
    dark_light::detect().ok().and_then(map_dark_light_mode)
}

/// Background listener forwarding OS color-scheme transitions to the UI thread and waking `egui`.
///
/// The internal thread owns `dark_light::Watcher` and exits once the channel receiver is dropped
/// and the OS emits a subsequent event (or when the process exits), so dropping this handle never
/// blocks application shutdown.
pub(crate) struct SystemThemeWatcher {
    rx: Receiver<Option<SystemColorScheme>>,
}

impl SystemThemeWatcher {
    /// Starts watching OS theme changes on a background thread and requests an `egui` repaint on
    /// each transition. Returns `None` if the watcher thread cannot be spawned.
    pub(crate) fn start(ctx: egui::Context) -> Option<Self> {
        let (tx, rx) = unbounded();
        let spawned = thread::Builder::new()
            .name("textcrag-system-theme".into())
            .spawn(move || {
                let Ok(watcher) = dark_light::subscribe() else {
                    return;
                };
                for mode in watcher.iter() {
                    if tx.send(map_dark_light_mode(mode)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        spawned.ok().map(|_| Self { rx })
    }

    #[cfg(test)]
    pub(crate) fn from_receiver(rx: Receiver<Option<SystemColorScheme>>) -> Self {
        Self { rx }
    }

    /// Drains all queued OS theme updates and returns the most recent one, if any arrived.
    pub(crate) fn poll_latest(&self) -> Option<Option<SystemColorScheme>> {
        let mut latest = None;
        while let Ok(scheme) = self.rx.try_recv() {
            latest = Some(scheme);
        }
        latest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_dark_light_mode_maps_all_variants() {
        assert_eq!(
            map_dark_light_mode(dark_light::Mode::Dark),
            Some(SystemColorScheme::Dark)
        );
        assert_eq!(
            map_dark_light_mode(dark_light::Mode::Light),
            Some(SystemColorScheme::Light)
        );
        assert_eq!(map_dark_light_mode(dark_light::Mode::Unspecified), None);
    }

    #[test]
    fn watcher_poll_latest_coalesces_queued_updates() {
        let (tx, rx) = unbounded();
        let watcher = SystemThemeWatcher::from_receiver(rx);
        assert_eq!(watcher.poll_latest(), None);

        tx.send(Some(SystemColorScheme::Dark)).unwrap();
        tx.send(Some(SystemColorScheme::Light)).unwrap();
        tx.send(None).unwrap();
        assert_eq!(watcher.poll_latest(), Some(None));
        assert_eq!(watcher.poll_latest(), None);

        tx.send(Some(SystemColorScheme::Light)).unwrap();
        drop(tx);
        assert_eq!(watcher.poll_latest(), Some(Some(SystemColorScheme::Light)));
        assert_eq!(watcher.poll_latest(), None);
    }
}
