//! Pure ranking, result building, and cache-key logic for [`super::SearchAllState`].

use super::{SearchAllTab, SearchResultItem};
use crag_core::{all_actions, ActionId, AppConfig, KeymapPreset, KeymapRegistry, ThemeKind};
use crag_syntax::{fuzzy_match, parse_goto_suffix, WorkspaceIndex};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Cache key capturing every input that affects the ranked result list, including `project_root`
/// so switching projects never serves stale relative paths when open/recent counts match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SearchAllCacheKey {
    pub(super) tab: SearchAllTab,
    pub(super) query: String,
    pub(super) index_epoch: u64,
    pub(super) recent_hash: u64,
    pub(super) project_root: Option<PathBuf>,
    pub(super) toggle_bits: u32,
}

#[derive(Debug)]
pub(super) struct CachedSearchResults {
    pub(super) key: SearchAllCacheKey,
    pub(super) items: Vec<SearchResultItem>,
}

/// Pure ranking & cache-key builder decoupled from `egui`.
pub(super) struct SearchAllIndex;

impl SearchAllIndex {
    pub(super) fn cache_key(
        tab: SearchAllTab,
        query: &str,
        index: &WorkspaceIndex,
        recent_files: &[PathBuf],
        project_root: Option<&Path>,
        cfg: &AppConfig,
    ) -> SearchAllCacheKey {
        SearchAllCacheKey {
            tab,
            query: query.to_owned(),
            index_epoch: index.epoch(),
            recent_hash: Self::hash_recent_files(recent_files),
            project_root: project_root.map(Path::to_path_buf),
            toggle_bits: Self::config_toggle_bits(cfg),
        }
    }

    pub(super) fn hash_recent_files(recent: &[PathBuf]) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        for p in recent.iter().take(40) {
            for b in p.to_string_lossy().bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            h ^= 0xff;
        }
        h
    }

    pub(super) fn config_toggle_bits(cfg: &AppConfig) -> u32 {
        let flags = [
            cfg.auto_save_on_focus_loss || cfg.auto_save_idle_enabled,
            cfg.show_whitespaces,
            cfg.soft_wrap,
            cfg.subword_navigation,
            cfg.show_line_numbers,
            cfg.show_indent_guides,
            cfg.show_hard_wrap_guide,
            cfg.show_navigation_bar,
            cfg.show_status_bar,
            cfg.compact_folders,
            cfg.open_files_single_click,
        ];
        let mut bits = 0u32;
        for (i, &on) in flags.iter().enumerate() {
            if on {
                bits |= 1u32 << i;
            }
        }
        bits |= ((cfg.theme as u32) & 0x3) << 16;
        bits |= ((cfg.keymap_preset as u32) & 0x3) << 18;
        let mut custom_mix = cfg.custom_shortcuts.len() as u32;
        for (k, v) in &cfg.custom_shortcuts {
            let mut h = 0x811c_9dc5_u32;
            for b in k.bytes().chain(std::iter::once(0)).chain(v.bytes()) {
                h ^= u32::from(b);
                h = h.wrapping_mul(0x0100_0193);
            }
            custom_mix = custom_mix.wrapping_add(h);
        }
        bits |= (custom_mix & 0x0FFF) << 20;
        bits
    }

    pub(super) fn toggle_value_for(id: ActionId, cfg: &AppConfig) -> bool {
        match id {
            ActionId::ToggleAutoSave => cfg.auto_save_on_focus_loss || cfg.auto_save_idle_enabled,
            ActionId::ToggleShowWhitespaces => cfg.show_whitespaces,
            ActionId::ToggleSoftWrap => cfg.soft_wrap,
            ActionId::ToggleSubwordNavigation => cfg.subword_navigation,
            ActionId::ToggleIndentGuides => cfg.show_indent_guides,
            ActionId::ToggleNavigationBar => cfg.show_navigation_bar,
            ActionId::ToggleStatusBar => cfg.show_status_bar,
            ActionId::ToggleLineNumbers => cfg.show_line_numbers,
            _ => false,
        }
    }

    pub(super) fn build_results(
        tab: SearchAllTab,
        raw_query: &str,
        index: &WorkspaceIndex,
        recent_files: &[PathBuf],
        project_root: Option<&Path>,
        keymap: &KeymapRegistry,
        cfg: &AppConfig,
    ) -> Vec<SearchResultItem> {
        let trimmed = raw_query.trim();
        if let Some(rest) = trimmed.strip_prefix(':') {
            let parts: Vec<&str> = rest.split(':').collect();
            let line_1 = parts
                .first()
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(1)
                .max(1);
            let col_1 = parts
                .get(1)
                .and_then(|s| s.trim().parse::<usize>().ok())
                .map(|c| c.max(1));
            let display = match col_1 {
                Some(c) => format!("Go to Line {line_1}, Column {c}"),
                None => format!("Go to Line {line_1}"),
            };
            return vec![SearchResultItem::GotoLine {
                line_0: line_1.saturating_sub(1),
                col_0: col_1.unwrap_or(1).saturating_sub(1),
                display,
            }];
        }

        // `>` prefix routes straight to Actions & Settings (Themes / Keymaps) regardless of active tab
        let (effective_tab, effective_raw) = if let Some(rest) = trimmed.strip_prefix('>') {
            (SearchAllTab::Actions, rest.trim())
        } else {
            (tab, raw_query)
        };

        let (query, line_1, col_1) = parse_goto_suffix(effective_raw);
        let mut out = Vec::new();
        let per_bucket = if effective_tab == SearchAllTab::All {
            10
        } else {
            40
        };

        if matches!(effective_tab, SearchAllTab::All | SearchAllTab::Files) {
            let mut seen = HashSet::new();
            let mut added = 0usize;
            if query.is_empty() {
                let canon_root = project_root.map(crag_core::canonicalize_loose);
                for p in recent_files {
                    if added >= per_bucket {
                        break;
                    }
                    let canon = crag_core::canonicalize_loose(p);
                    if !seen.insert(canon.clone()) {
                        continue;
                    }
                    let display = p.file_name().map_or_else(
                        || p.to_string_lossy().into_owned(),
                        |s| s.to_string_lossy().into_owned(),
                    );
                    let sub = canon_root
                        .as_deref()
                        .and_then(|root| canon.strip_prefix(root).ok())
                        .map_or_else(
                            || p.display().to_string(),
                            |rel| rel.to_string_lossy().replace('\\', "/"),
                        );
                    out.push(SearchResultItem::File {
                        path: p.clone(),
                        display,
                        sub,
                        line: line_1,
                        col: col_1,
                    });
                    added += 1;
                }
            }
            if added < per_bucket {
                for (f, _) in index.search_files(query, per_bucket) {
                    if added >= per_bucket {
                        break;
                    }
                    let canon = crag_core::canonicalize_loose(&f.path);
                    if !seen.insert(canon) {
                        continue;
                    }
                    out.push(SearchResultItem::File {
                        path: f.path,
                        display: f.file_name,
                        sub: f.rel_path,
                        line: line_1,
                        col: col_1,
                    });
                    added += 1;
                }
            }
        }
        if matches!(effective_tab, SearchAllTab::All | SearchAllTab::Actions) {
            let mut matched: Vec<(i32, SearchResultItem)> = all_actions()
                .iter()
                .filter_map(|m| {
                    let fm =
                        fuzzy_match(query, m.name).or_else(|| fuzzy_match(query, m.category))?;
                    let toggle = if m.is_toggle {
                        Some(Self::toggle_value_for(m.id, cfg))
                    } else {
                        None
                    };
                    Some((
                        fm.score,
                        SearchResultItem::Action {
                            id: m.id,
                            display: m.name.to_string(),
                            shortcut: keymap.shortcut_label(m.id),
                            category: m.category,
                            toggle_state: toggle,
                        },
                    ))
                })
                .collect();

            // Direct Theme & Keymap switchers inside the unified command palette
            for &theme in ThemeKind::all() {
                let label = format!("Theme: {}", theme.label());
                if let Some(fm) = fuzzy_match(query, &label) {
                    matched.push((
                        fm.score,
                        SearchResultItem::SetTheme {
                            theme,
                            display: label,
                            active: cfg.theme == theme,
                        },
                    ));
                }
            }
            for &preset in KeymapPreset::all() {
                let label = format!("Keymap: {}", preset.label());
                if let Some(fm) = fuzzy_match(query, &label) {
                    matched.push((
                        fm.score,
                        SearchResultItem::SetKeymap {
                            preset,
                            display: label,
                            active: cfg.keymap_preset == preset,
                        },
                    ));
                }
            }

            matched.sort_by_key(|a| std::cmp::Reverse(a.0));
            matched.truncate(per_bucket);
            out.extend(matched.into_iter().map(|(_, item)| item));
        }

        out
    }
}
