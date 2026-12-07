//! Diff tab lifecycle, file comparison workflows, 3-way merge resolution,
//! path remapping, and diff file-series navigation for [`TextCragApp`].

mod diff;
pub(super) mod helpers;
mod merge;

use super::TextCragApp;
use std::path::Path;

impl TextCragApp {
    pub(super) fn snapshot_target_text(&self, path: &Path) -> Option<String> {
        if let Some(bid) = self.workspace.vfs.id_for_path(path) {
            if let Some(b) = self.workspace.vfs.get(bid) {
                return Some(b.text());
            }
        }
        std::fs::read(path).ok().map(|raw| {
            let configured =
                crag_core::EditorConfigProps::resolve_for_file(path).and_then(|p| p.charset);
            let (decoded, _) = crag_core::FileEncoding::decode_with_fallback(&raw, configured);
            decoded.replace("\r\n", "\n").replace('\r', "\n")
        })
    }

    pub(super) fn read_text_auto_lf(path: &Path) -> String {
        std::fs::read(path).map_or_default(|raw| {
            let (decoded, _) = crag_core::FileEncoding::decode_auto(&raw);
            decoded.replace("\r\n", "\n").replace('\r', "\n")
        })
    }
}
