mod cache_filter_and_regressions;
mod modals_and_file_ops;
mod tree_and_navigation;

use super::*;
use crate::test_support;
use crag_core::{KeymapPreset, KeymapRegistry};
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

pub(super) fn test_keymap() -> &'static KeymapRegistry {
    static KEYMAP: OnceLock<KeymapRegistry> = OnceLock::new();
    KEYMAP.get_or_init(|| KeymapRegistry::from_preset(KeymapPreset::Standard, &HashMap::new()))
}

pub(super) struct TestTempDir(PathBuf);

impl TestTempDir {
    pub(super) fn new(prefix: &str) -> Self {
        static CTR: AtomicU64 = AtomicU64::new(0);
        let n = CTR.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("textcrag_ptree_{prefix}_{pid}_{n}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestTempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn find_text_pos(full: &egui::FullOutput, needle: &str) -> Option<Pos2> {
    test_support::find_text_pos(full, needle)
}

pub(super) fn raw_with(events: Vec<egui::Event>) -> egui::RawInput {
    test_support::raw_input_sized(500.0, 600.0, events)
}

pub(super) fn click_at(
    pos: Pos2,
    button: egui::PointerButton,
    modifiers: egui::Modifiers,
) -> Vec<egui::Event> {
    if modifiers == egui::Modifiers::NONE {
        return match button {
            egui::PointerButton::Primary => test_support::click_at(pos),
            egui::PointerButton::Secondary => test_support::right_click_at(pos),
            _ => vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    modifiers,
                },
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: false,
                    modifiers,
                },
            ],
        };
    }
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers,
        },
        egui::Event::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers,
        },
    ]
}

pub(super) fn key_event(key: Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    vec![test_support::key_ev(key, modifiers)]
}

pub(super) fn run_tree_frame(
    egui_ctx: &egui::Context,
    raw: egui::RawInput,
    st: &mut ProjectTreeState,
    tree_ctx: &ProjectTreeContext<'_>,
) -> (egui::FullOutput, ProjectTreeOutcome) {
    test_support::run_frame_ui(egui_ctx, raw, |ui| {
        let mut outcome = ProjectTreeOutcome::default();
        egui::CentralPanel::default().show(ui, |ui| {
            outcome = st.show(ui, tree_ctx);
        });
        outcome
    })
}
