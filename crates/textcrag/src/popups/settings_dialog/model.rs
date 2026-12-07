//! Pure domain models for [`super::SettingsDialog`]:
//! - [`SettingsDraft`]: snapshot diffing, validation, rollback, and section search filtering
//! - [`KeymapConflictChecker`]: conflict detection, action filtering, and rebind/unbind/reset helpers

use super::SettingsSection;
use crag_core::{all_actions, ActionId, ActionMeta, AppConfig, KeyChord, KeymapRegistry};

/// Returns `true` if `text` matches a normalized lowercase search filter `query_lower`.
pub(super) fn matches_filter(query_lower: &str, text: &str) -> bool {
    query_lower.is_empty() || text.to_ascii_lowercase().contains(query_lower)
}

/// Pure settings draft helper handling dirty-checking, rollback without clobbering
/// live window/session state, and section search resolution.
pub(super) struct SettingsDraft;

impl SettingsDraft {
    /// Compares all user-editable settings fields between two [`AppConfig`] snapshots.
    pub(super) fn configs_equal(a: &AppConfig, b: &AppConfig) -> bool {
        a.auto_save_on_focus_loss == b.auto_save_on_focus_loss
            && a.auto_save_idle_enabled == b.auto_save_idle_enabled
            && a.auto_save_idle_secs == b.auto_save_idle_secs
            && a.trim_trailing_whitespace == b.trim_trailing_whitespace
            && a.ensure_final_newline == b.ensure_final_newline
            && a.confirm_exit == b.confirm_exit
            && a.reopen_last_project == b.reopen_last_project
            && a.theme == b.theme
            && a.show_navigation_bar == b.show_navigation_bar
            && a.show_status_bar == b.show_status_bar
            && a.compact_folders == b.compact_folders
            && a.always_select_open_file == b.always_select_open_file
            && a.open_files_single_click == b.open_files_single_click
            && a.tab_limit == b.tab_limit
            && a.show_modified_asterisk == b.show_modified_asterisk
            && a.editor_font_family == b.editor_font_family
            && a.font_size.to_bits() == b.font_size.to_bits()
            && a.ui_font_size.to_bits() == b.ui_font_size.to_bits()
            && a.line_spacing.to_bits() == b.line_spacing.to_bits()
            && a.show_line_numbers == b.show_line_numbers
            && a.show_indent_guides == b.show_indent_guides
            && a.show_whitespaces == b.show_whitespaces
            && a.soft_wrap == b.soft_wrap
            && a.hard_wrap_column == b.hard_wrap_column
            && a.show_hard_wrap_guide == b.show_hard_wrap_guide
            && a.smart_keys == b.smart_keys
            && a.subword_navigation == b.subword_navigation
            && a.highlight_identifier_under_caret == b.highlight_identifier_under_caret
            && a.keymap_preset == b.keymap_preset
            && a.custom_shortcuts == b.custom_shortcuts
            && a.recent_projects == b.recent_projects
    }

    /// Returns `true` when `current` diverges from `backup`.
    pub(super) fn is_dirty(backup: Option<&AppConfig>, current: &AppConfig) -> bool {
        backup.is_some_and(|b| !Self::configs_equal(b, current))
    }

    /// Restores `backup` into `cfg` while preserving runtime window geometry, recent projects,
    /// and onboarding flags, and rebuilds `keymap` from the restored settings.
    pub(super) fn restore_backup(
        backup: AppConfig,
        cfg: &mut AppConfig,
        keymap: &mut KeymapRegistry,
    ) {
        let win_max = cfg.window_maximized;
        let win_w = cfg.window_width;
        let win_h = cfg.window_height;
        let last_proj = cfg.last_project.clone();
        let last_closed = cfg.last_project_closed;
        let recent = cfg.recent_projects.clone();
        let onboarded = cfg.keymap_onboarded;
        *cfg = backup;
        cfg.window_maximized = win_max;
        cfg.window_width = win_w;
        cfg.window_height = win_h;
        cfg.last_project = last_proj;
        cfg.last_project_closed = last_closed;
        cfg.recent_projects = recent;
        cfg.keymap_onboarded = onboarded;
        *keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    }

    /// Resolves which section should be focused when the sidebar search query changes.
    /// Keeps `current` if it already matches `query_lower`, otherwise jumps to the first match.
    pub(super) fn resolve_search_section(
        current: SettingsSection,
        query_lower: &str,
    ) -> Option<SettingsSection> {
        if query_lower.is_empty() || current.search_keywords().contains(query_lower) {
            return None;
        }
        SettingsSection::all()
            .iter()
            .copied()
            .find(|s| s.search_keywords().contains(query_lower))
    }
}

/// Pure keymap conflict checker, action filter, and shortcut mutation helper.
pub(super) struct KeymapConflictChecker;

impl KeymapConflictChecker {
    /// Returns names of other actions currently bound to `chord`.
    pub(super) fn conflicting_action_names(
        keymap: &KeymapRegistry,
        target: ActionId,
        chord: KeyChord,
    ) -> Vec<&'static str> {
        keymap
            .find_by_chord(chord)
            .into_iter()
            .filter(|&other| other != target)
            .filter_map(|other| all_actions().iter().find(|m| m.id == other).map(|m| m.name))
            .collect()
    }

    /// Formats a human-readable conflict notice when rebinding `target` to `chord`, or `None`.
    pub(super) fn conflict_notice(
        keymap: &KeymapRegistry,
        target: ActionId,
        chord: KeyChord,
    ) -> Option<String> {
        let conflicts = Self::conflicting_action_names(keymap, target, chord);
        if conflicts.is_empty() {
            None
        } else {
            Some(format!(
                "Replaced shortcut '{}' (previously bound to {})",
                chord.display(),
                conflicts.join(", ")
            ))
        }
    }

    /// Rebinds `target` to `chord`, updating `cfg` and rebuilding `keymap`, and returning
    /// any conflict notice describing displaced bindings.
    pub(super) fn rebind_action(
        cfg: &mut AppConfig,
        keymap: &mut KeymapRegistry,
        target: ActionId,
        chord: KeyChord,
    ) -> Option<String> {
        let notice = Self::conflict_notice(keymap, target, chord);
        cfg.custom_shortcuts
            .insert(format!("{target:?}"), chord.display());
        *keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
        notice
    }

    /// Explicitly unbinds `target` by recording an empty custom override and rebuilding `keymap`.
    pub(super) fn unbind_action(
        cfg: &mut AppConfig,
        keymap: &mut KeymapRegistry,
        target: ActionId,
    ) {
        cfg.custom_shortcuts
            .insert(format!("{target:?}"), String::new());
        *keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    }

    /// Removes any custom override for `target` and rebuilds `keymap`.
    pub(super) fn reset_action(cfg: &mut AppConfig, keymap: &mut KeymapRegistry, target: ActionId) {
        cfg.custom_shortcuts.remove(&format!("{target:?}"));
        *keymap = KeymapRegistry::from_preset(cfg.keymap_preset, &cfg.custom_shortcuts);
    }

    /// Computes the active text filter for the Keymap action table from the dedicated keymap
    /// filter box and the sidebar search query.
    pub(super) fn effective_filter(keymap_filter: &str, sidebar_query: &str) -> String {
        let km = keymap_filter.trim();
        if !km.is_empty() {
            return km.to_ascii_lowercase();
        }
        let sb = sidebar_query.trim().to_ascii_lowercase();
        if !sb.is_empty() && !"keymap shortcuts preset".contains(sb.as_str()) {
            sb
        } else {
            String::new()
        }
    }

    /// Returns the filtered slice of action metadata visible in the Keymap table.
    pub(super) fn filtered_actions(
        keymap: &KeymapRegistry,
        found_shortcut: Option<KeyChord>,
        eff_filter: &str,
    ) -> Vec<&'static ActionMeta> {
        let found_actions = found_shortcut.map(|c| keymap.find_by_chord(c));
        all_actions()
            .iter()
            .filter(|meta| {
                if found_actions
                    .as_ref()
                    .is_some_and(|fa| !fa.contains(&meta.id))
                {
                    return false;
                }
                eff_filter.is_empty()
                    || meta.name.to_ascii_lowercase().contains(eff_filter)
                    || meta.category.to_ascii_lowercase().contains(eff_filter)
            })
            .collect()
    }
}
