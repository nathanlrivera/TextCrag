//! `TextCrag` UI Theme & Styling:
//! Basalt Monolith (default), Graphite Slate, Limestone Light, WCAG High Contrast,
//! `HiDPI` `UiMetrics`, Inverted-L surface & hairline tokens, and IBM Plex font weight hierarchy.

use crag_core::{AppConfig, ThemeKind};
use crag_vcs::FileVcsStatus;
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect, Shadow,
    Stroke, Style, TextStyle, Visuals,
};
use std::sync::Arc;

/// Named `egui::FontFamily` for `IBM Plex Sans Medium` (500 weight) used on active tabs,
/// panel/dialog headings, selected rows, and primary CTA buttons.
pub(crate) fn ui_medium_family() -> FontFamily {
    static UI_MEDIUM_FAMILY: std::sync::OnceLock<Arc<str>> = std::sync::OnceLock::new();
    FontFamily::Name(Arc::clone(
        UI_MEDIUM_FAMILY.get_or_init(|| Arc::from("ui_medium")),
    ))
}

/// Returns a Medium-weight proportional UI [`FontId`] at `size`.
pub(crate) fn font_ui_medium(size: f32) -> FontId {
    FontId::new(size, ui_medium_family())
}

/// Scaled layout and typography metrics driven by `AppConfig::ui_font_size` (default `14.0`),
/// producing a crisp 14px modern UI chrome scale that adapts cleanly to 4K/HiDPI screens.
#[derive(Debug, Clone, Copy)]
pub(crate) struct UiMetrics {
    pub(crate) scale: f32,
    pub(crate) font_xs: f32,
    pub(crate) font_sm: f32,
    pub(crate) font_md: f32,
    pub(crate) font_lg: f32,
    pub(crate) menu_bar_h: f32,
    pub(crate) nav_bar_h: f32,
    pub(crate) status_bar_h: f32,
    pub(crate) stripe_w: f32,
    pub(crate) header_h: f32,
    pub(crate) tab_h: f32,
    pub(crate) row_h: f32,
    pub(crate) icon_sz: f32,
}

impl UiMetrics {
    pub(crate) fn from_ui_font_size(ui_font_size: f32) -> Self {
        let md = ui_font_size.clamp(11.0, 24.0).round();
        let scale = (md / 14.0).clamp(0.8, 1.75);
        Self {
            scale,
            font_xs: (md - 2.5).max(11.0),
            font_sm: (md - 1.5).max(11.5),
            font_md: md,
            font_lg: md + 2.0,
            menu_bar_h: (34.0 * scale).round().max(30.0),
            nav_bar_h: (30.0 * scale).round().max(26.0),
            status_bar_h: (30.0 * scale).round().max(26.0),
            stripe_w: (44.0 * scale).round().max(38.0),
            header_h: (36.0 * scale).round().max(32.0),
            tab_h: (36.0 * scale).round().max(32.0),
            row_h: (28.0 * scale).round().max(24.0),
            icon_sz: (15.0 * scale).round().clamp(13.0, 22.0),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ThemePalette {
    pub(crate) is_light: bool,
    pub(crate) is_high_contrast: bool,
    pub(crate) m: UiMetrics,
    /// Deepest outer Inverted-L shell surface (OS titlebar, menu bar, breadcrumbs, rail, sidebar).
    pub(crate) shell_bg: Color32,
    pub(crate) chrome_bg: Color32,
    pub(crate) panel_bg: Color32,
    /// Elevated control / input / subtle card fill.
    pub(crate) surface_raised: Color32,
    /// Floating surface fill (Command Palette, Find overlay, modals, dropdown menus).
    pub(crate) popup_bg: Color32,
    pub(crate) header_unfocused: Color32,
    pub(crate) header_focused: Color32,
    pub(crate) border_dark: Color32,
    pub(crate) border_light: Color32,
    /// Subtle 1px structural divider & inset canvas hairline.
    pub(crate) border_hairline: Color32,
    /// Quiet interactive control border (buttons, inputs, dropdowns).
    pub(crate) border_control: Color32,
    /// Subtle 1px top inner specular edge on elevated surfaces & buttons.
    pub(crate) inner_highlight: Color32,
    /// Backdrop scrim behind floating Command Palette & modal dialogs.
    pub(crate) scrim_bg: Color32,
    pub(crate) stripe_bg: Color32,
    pub(crate) stripe_hover: Color32,
    pub(crate) rail_pill_active: Color32,
    pub(crate) rail_badge_bg: Color32,
    pub(crate) rail_badge_fg: Color32,
    pub(crate) tab_inactive: Color32,
    pub(crate) tab_hover: Color32,
    pub(crate) tab_active: Color32,
    pub(crate) tab_underline: Color32, // Primary accent / active tab indicator bar
    pub(crate) accent_soft: Color32,
    pub(crate) accent_border: Color32,
    pub(crate) chip_bg: Color32,
    pub(crate) chip_border: Color32,
    pub(crate) editor_bg: Color32,
    pub(crate) caret_row_bg: Color32,
    pub(crate) gutter_bg: Color32,
    pub(crate) gutter_border: Color32,
    pub(crate) line_num: Color32,
    pub(crate) line_num_active: Color32,
    pub(crate) selection_bg: Color32,
    pub(crate) tree_sel_focused: Color32,
    pub(crate) tree_sel_unfocused: Color32,
    pub(crate) caret_color: Color32,
    pub(crate) match_brace_bg: Color32,
    pub(crate) search_match_bg: Color32,
    pub(crate) search_active_bg: Color32,
    pub(crate) ident_usage_bg: Color32,
    pub(crate) indent_guide: Color32,
    pub(crate) indent_guide_active: Color32,
    pub(crate) text_primary: Color32,
    pub(crate) text_bright: Color32,
    pub(crate) text_muted: Color32,
    pub(crate) text_accent: Color32,
    pub(crate) vcs_added: Color32,
    pub(crate) vcs_modified: Color32,
    pub(crate) vcs_deleted: Color32,
    pub(crate) vcs_conflict: Color32,
    pub(crate) vcs_ignored: Color32,
    pub(crate) diff_add_bg: Color32,
    pub(crate) diff_mod_bg: Color32,
    pub(crate) diff_del_bg: Color32,
    pub(crate) diff_conflict_bg: Color32,
    pub(crate) diff_inline_add: Color32,
    pub(crate) diff_inline_mod: Color32,
    pub(crate) error_color: Color32,
    pub(crate) warn_color: Color32,
    pub(crate) ok_green: Color32,
    pub(crate) folder_color: Color32,
    pub(crate) button_bg: Color32,
    pub(crate) button_primary_bg: Color32,
    pub(crate) button_primary_hover_bg: Color32,
    pub(crate) inset_radius: f32,
    pub(crate) inset_gap: f32,
    pub(crate) control_radius: u8,
    pub(crate) popup_radius: u8,
    pub(crate) dwm_caption_rgb: [u8; 3],
    pub(crate) dwm_border_rgb: [u8; 3],
}

impl ThemePalette {
    pub(crate) fn for_theme(theme: ThemeKind, ui_font_size: f32) -> Self {
        let m = UiMetrics::from_ui_font_size(ui_font_size);
        match theme {
            ThemeKind::GraphiteSlate => Self {
                is_light: false,
                is_high_contrast: false,
                m,
                shell_bg: Color32::from_rgb(0x1D, 0x20, 0x24),
                chrome_bg: Color32::from_rgb(0x1D, 0x20, 0x24),
                panel_bg: Color32::from_rgb(0x1D, 0x20, 0x24),
                surface_raised: Color32::from_rgb(0x2B, 0x2F, 0x36),
                popup_bg: Color32::from_rgb(0x23, 0x26, 0x2B),
                header_unfocused: Color32::from_rgb(0x1D, 0x20, 0x24),
                header_focused: Color32::from_rgb(0x27, 0x2B, 0x31),
                border_dark: Color32::from_rgb(0x2F, 0x33, 0x3B),
                border_light: Color32::from_rgb(0x3B, 0x40, 0x49),
                border_hairline: Color32::from_rgb(0x2F, 0x33, 0x3B),
                border_control: Color32::from_rgb(0x3B, 0x40, 0x49),
                inner_highlight: Color32::from_rgb(0x38, 0x3D, 0x46),
                scrim_bg: Color32::from_black_alpha(120),
                stripe_bg: Color32::from_rgb(0x1D, 0x20, 0x24),
                stripe_hover: Color32::from_rgb(0x2B, 0x2F, 0x36),
                rail_pill_active: Color32::from_rgb(0x30, 0x35, 0x3D),
                rail_badge_bg: Color32::from_rgb(0x2D, 0x31, 0x38),
                rail_badge_fg: Color32::from_rgb(0xB4, 0xBA, 0xC1),
                tab_inactive: Color32::from_rgb(0x24, 0x27, 0x2B),
                tab_hover: Color32::from_rgb(0x2A, 0x2E, 0x34),
                tab_active: Color32::from_rgb(0x2D, 0x31, 0x38),
                tab_underline: Color32::from_rgb(0x4F, 0xA3, 0xA5),
                accent_soft: Color32::from_rgb(0x24, 0x39, 0x3B),
                accent_border: Color32::from_rgb(0x39, 0x67, 0x69),
                chip_bg: Color32::from_rgb(0x28, 0x2C, 0x32),
                chip_border: Color32::from_rgb(0x37, 0x3C, 0x45),
                editor_bg: Color32::from_rgb(0x24, 0x27, 0x2B),
                caret_row_bg: Color32::from_rgb(0x2A, 0x2E, 0x34),
                gutter_bg: Color32::from_rgb(0x24, 0x27, 0x2B),
                gutter_border: Color32::from_rgb(0x2E, 0x32, 0x39),
                line_num: Color32::from_rgb(0x7C, 0x84, 0x8E),
                line_num_active: Color32::from_rgb(0xB8, 0xBE, 0xC6),
                selection_bg: Color32::from_rgb(0x30, 0x52, 0x5A),
                tree_sel_focused: Color32::from_rgb(0x32, 0x37, 0x40),
                tree_sel_unfocused: Color32::from_rgb(0x27, 0x2B, 0x31),
                caret_color: Color32::from_rgb(0xE3, 0xD3, 0xB5),
                match_brace_bg: Color32::from_rgb(0x31, 0x4A, 0x52),
                search_match_bg: Color32::from_rgb(0x2B, 0x54, 0x40),
                search_active_bg: Color32::from_rgb(0x1F, 0x61, 0x38),
                ident_usage_bg: Color32::from_rgb(0x2E, 0x3D, 0x4A),
                indent_guide: Color32::from_rgb(0x2E, 0x32, 0x39),
                indent_guide_active: Color32::from_rgb(0x44, 0x4A, 0x54),
                text_primary: Color32::from_rgb(0xCA, 0xCD, 0xD1),
                text_bright: Color32::from_rgb(0xF3, 0xF5, 0xF7),
                text_muted: Color32::from_rgb(0x98, 0x9C, 0xA3),
                text_accent: Color32::from_rgb(0x62, 0xB6, 0xB4),
                vcs_added: Color32::from_rgb(0x6C, 0xC2, 0x82),
                vcs_modified: Color32::from_rgb(0x74, 0xA9, 0xCF),
                vcs_deleted: Color32::from_rgb(0x9D, 0xA1, 0xA8),
                vcs_conflict: Color32::from_rgb(0xF4, 0x7B, 0x7B),
                vcs_ignored: Color32::from_rgb(0x80, 0x80, 0x80),
                diff_add_bg: Color32::from_rgba_unmultiplied(0x29, 0x44, 0x36, 175),
                diff_mod_bg: Color32::from_rgba_unmultiplied(0x2B, 0x3C, 0x55, 175),
                diff_del_bg: Color32::from_rgba_unmultiplied(0x58, 0x28, 0x2C, 185),
                diff_conflict_bg: Color32::from_rgba_unmultiplied(0x5E, 0x2B, 0x2B, 190),
                diff_inline_add: Color32::from_rgba_unmultiplied(0x2E, 0x5A, 0x3C, 220),
                diff_inline_mod: Color32::from_rgba_unmultiplied(0x38, 0x55, 0x70, 220),
                error_color: Color32::from_rgb(0xF4, 0x7B, 0x7B),
                warn_color: Color32::from_rgb(0xCE, 0x9B, 0x2C),
                ok_green: Color32::from_rgb(0x6C, 0xC2, 0x82),
                folder_color: Color32::from_rgb(0x8F, 0x94, 0x9B),
                button_bg: Color32::from_rgb(0x2B, 0x2F, 0x36),
                button_primary_bg: Color32::from_rgb(0x2F, 0x66, 0x68),
                button_primary_hover_bg: Color32::from_rgb(0x3A, 0x7C, 0x7E),
                inset_radius: 8.0,
                inset_gap: 8.0,
                control_radius: 6,
                popup_radius: 10,
                dwm_caption_rgb: [0x1D, 0x20, 0x24],
                dwm_border_rgb: [0x32, 0x36, 0x3C],
            },
            ThemeKind::BasaltMonolith => Self {
                is_light: false,
                is_high_contrast: false,
                m,
                shell_bg: Color32::from_rgb(0x0B, 0x0C, 0x0E),
                chrome_bg: Color32::from_rgb(0x0B, 0x0C, 0x0E),
                panel_bg: Color32::from_rgb(0x0B, 0x0C, 0x0E),
                surface_raised: Color32::from_rgb(0x1C, 0x1E, 0x24),
                popup_bg: Color32::from_rgb(0x14, 0x16, 0x1B),
                header_unfocused: Color32::from_rgb(0x0B, 0x0C, 0x0E),
                header_focused: Color32::from_rgb(0x17, 0x19, 0x1F),
                border_dark: Color32::from_rgb(0x1E, 0x20, 0x26),
                border_light: Color32::from_rgb(0x28, 0x2B, 0x33),
                border_hairline: Color32::from_rgb(0x1E, 0x20, 0x26),
                border_control: Color32::from_rgb(0x28, 0x2B, 0x33),
                inner_highlight: Color32::from_rgb(0x28, 0x2B, 0x34),
                scrim_bg: Color32::from_black_alpha(132),
                stripe_bg: Color32::from_rgb(0x0B, 0x0C, 0x0E),
                stripe_hover: Color32::from_rgb(0x1A, 0x1C, 0x22),
                rail_pill_active: Color32::from_rgb(0x1C, 0x1E, 0x25),
                rail_badge_bg: Color32::from_rgb(0x19, 0x1B, 0x21),
                rail_badge_fg: Color32::from_rgb(0x9A, 0x9F, 0xA8),
                tab_inactive: Color32::from_rgb(0x11, 0x12, 0x16),
                tab_hover: Color32::from_rgb(0x16, 0x18, 0x1E),
                tab_active: Color32::from_rgb(0x1C, 0x1F, 0x26),
                tab_underline: Color32::from_rgb(0x5B, 0x9C, 0xF6),
                accent_soft: Color32::from_rgb(0x1A, 0x29, 0x42),
                accent_border: Color32::from_rgb(0x34, 0x57, 0x8A),
                chip_bg: Color32::from_rgb(0x16, 0x18, 0x1E),
                chip_border: Color32::from_rgb(0x26, 0x29, 0x32),
                editor_bg: Color32::from_rgb(0x11, 0x12, 0x16),
                caret_row_bg: Color32::from_rgb(0x17, 0x19, 0x1F),
                gutter_bg: Color32::from_rgb(0x11, 0x12, 0x16),
                gutter_border: Color32::from_rgb(0x1B, 0x1D, 0x23),
                line_num: Color32::from_rgb(0x6D, 0x72, 0x80),
                line_num_active: Color32::from_rgb(0xC8, 0xCC, 0xD4),
                selection_bg: Color32::from_rgb(0x1F, 0x36, 0x54),
                tree_sel_focused: Color32::from_rgb(0x1F, 0x22, 0x2A),
                tree_sel_unfocused: Color32::from_rgb(0x16, 0x18, 0x1E),
                caret_color: Color32::from_rgb(0xE6, 0xF1, 0xFF),
                match_brace_bg: Color32::from_rgb(0x23, 0x38, 0x47),
                search_match_bg: Color32::from_rgb(0x21, 0x45, 0x33),
                search_active_bg: Color32::from_rgb(0x1C, 0x63, 0x3A),
                ident_usage_bg: Color32::from_rgb(0x1E, 0x29, 0x3A),
                indent_guide: Color32::from_rgb(0x1B, 0x1D, 0x23),
                indent_guide_active: Color32::from_rgb(0x2E, 0x32, 0x3C),
                text_primary: Color32::from_rgb(0xD4, 0xD6, 0xDC),
                text_bright: Color32::from_rgb(0xF4, 0xF5, 0xF7),
                text_muted: Color32::from_rgb(0x87, 0x8B, 0x96),
                text_accent: Color32::from_rgb(0x5B, 0x9C, 0xF6),
                vcs_added: Color32::from_rgb(0x56, 0xB8, 0x70),
                vcs_modified: Color32::from_rgb(0x5B, 0x9C, 0xF6),
                vcs_deleted: Color32::from_rgb(0x87, 0x8B, 0x96),
                vcs_conflict: Color32::from_rgb(0xFF, 0x6E, 0x6B),
                vcs_ignored: Color32::from_rgb(0x5B, 0x5F, 0x69),
                diff_add_bg: Color32::from_rgba_unmultiplied(0x1A, 0x39, 0x27, 185),
                diff_mod_bg: Color32::from_rgba_unmultiplied(0x1B, 0x30, 0x4B, 185),
                diff_del_bg: Color32::from_rgba_unmultiplied(0x4E, 0x1F, 0x25, 195),
                diff_conflict_bg: Color32::from_rgba_unmultiplied(0x56, 0x22, 0x26, 195),
                diff_inline_add: Color32::from_rgba_unmultiplied(0x2A, 0x63, 0x40, 225),
                diff_inline_mod: Color32::from_rgba_unmultiplied(0x28, 0x4D, 0x76, 225),
                error_color: Color32::from_rgb(0xFF, 0x6E, 0x6B),
                warn_color: Color32::from_rgb(0xDD, 0xA8, 0x3B),
                ok_green: Color32::from_rgb(0x56, 0xB8, 0x70),
                folder_color: Color32::from_rgb(0x7A, 0x7F, 0x8A),
                button_bg: Color32::from_rgb(0x1C, 0x1E, 0x24),
                button_primary_bg: Color32::from_rgb(0x2B, 0x62, 0xB8),
                button_primary_hover_bg: Color32::from_rgb(0x36, 0x72, 0xCF),
                inset_radius: 8.0,
                inset_gap: 8.0,
                control_radius: 6,
                popup_radius: 10,
                dwm_caption_rgb: [0x0B, 0x0C, 0x0E],
                dwm_border_rgb: [0x24, 0x26, 0x2D],
            },
            ThemeKind::LimestoneLight => Self {
                is_light: true,
                is_high_contrast: false,
                m,
                shell_bg: Color32::from_rgb(0xF3, 0xF4, 0xF6),
                chrome_bg: Color32::from_rgb(0xF3, 0xF4, 0xF6),
                panel_bg: Color32::from_rgb(0xF3, 0xF4, 0xF6),
                surface_raised: Color32::from_rgb(0xF7, 0xF8, 0xFA),
                popup_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                header_unfocused: Color32::from_rgb(0xF3, 0xF4, 0xF6),
                header_focused: Color32::from_rgb(0xEA, 0xEC, 0xF0),
                border_dark: Color32::from_rgb(0xE2, 0xE5, 0xEA),
                border_light: Color32::from_rgb(0xD4, 0xD8, 0xE0),
                border_hairline: Color32::from_rgb(0xE2, 0xE5, 0xEA),
                border_control: Color32::from_rgb(0xD4, 0xD8, 0xE0),
                inner_highlight: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                scrim_bg: Color32::from_rgba_unmultiplied(15, 23, 42, 56),
                stripe_bg: Color32::from_rgb(0xF3, 0xF4, 0xF6),
                stripe_hover: Color32::from_rgb(0xEA, 0xEC, 0xF0),
                rail_pill_active: Color32::from_rgb(0xE3, 0xE6, 0xEC),
                rail_badge_bg: Color32::from_rgb(0xE4, 0xE6, 0xEB),
                rail_badge_fg: Color32::from_rgb(0x4B, 0x55, 0x63),
                tab_inactive: Color32::from_rgb(0xEC, 0xEE, 0xF2),
                tab_hover: Color32::from_rgb(0xF3, 0xF5, 0xF8),
                tab_active: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                tab_underline: Color32::from_rgb(0x25, 0x63, 0xEB),
                accent_soft: Color32::from_rgb(0xEB, 0xF2, 0xFE),
                accent_border: Color32::from_rgb(0x93, 0xB8, 0xF8),
                chip_bg: Color32::from_rgb(0xEE, 0xF0, 0xF4),
                chip_border: Color32::from_rgb(0xDC, 0xE0, 0xE7),
                editor_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                caret_row_bg: Color32::from_rgb(0xF5, 0xF7, 0xFB),
                gutter_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                gutter_border: Color32::from_rgb(0xEB, 0xED, 0xF1),
                line_num: Color32::from_rgb(0x76, 0x7E, 0x8C),
                line_num_active: Color32::from_rgb(0x1F, 0x29, 0x37),
                selection_bg: Color32::from_rgb(0xC2, 0xDC, 0xFF),
                tree_sel_focused: Color32::from_rgb(0xE5, 0xE8, 0xEE),
                tree_sel_unfocused: Color32::from_rgb(0xEE, 0xF0, 0xF4),
                caret_color: Color32::from_rgb(0x11, 0x13, 0x18),
                match_brace_bg: Color32::from_rgb(0xD5, 0xEE, 0xE6),
                search_match_bg: Color32::from_rgb(0xFF, 0xF0, 0x99),
                search_active_bg: Color32::from_rgb(0xF7, 0xBE, 0x5C),
                ident_usage_bg: Color32::from_rgb(0xE8, 0xF0, 0xFA),
                indent_guide: Color32::from_rgb(0xEC, 0xEE, 0xF2),
                indent_guide_active: Color32::from_rgb(0xCB, 0xD0, 0xD9),
                text_primary: Color32::from_rgb(0x26, 0x29, 0x32),
                text_bright: Color32::from_rgb(0x11, 0x13, 0x18),
                text_muted: Color32::from_rgb(0x5E, 0x64, 0x72),
                text_accent: Color32::from_rgb(0x1D, 0x4E, 0xD8),
                vcs_added: Color32::from_rgb(0x14, 0x72, 0x36),
                vcs_modified: Color32::from_rgb(0x1D, 0x4E, 0xD8),
                vcs_deleted: Color32::from_rgb(0x57, 0x5D, 0x6B),
                vcs_conflict: Color32::from_rgb(0xB9, 0x1C, 0x1C),
                vcs_ignored: Color32::from_rgb(0x8A, 0x90, 0x99),
                diff_add_bg: Color32::from_rgb(0xDC, 0xF5, 0xE2),
                diff_mod_bg: Color32::from_rgb(0xDD, 0xEB, 0xFB),
                diff_del_bg: Color32::from_rgb(0xFC, 0xE2, 0xE5),
                diff_conflict_bg: Color32::from_rgb(0xFD, 0xD8, 0xDB),
                diff_inline_add: Color32::from_rgb(0xAB, 0xE6, 0xBA),
                diff_inline_mod: Color32::from_rgb(0xB4, 0xD4, 0xFA),
                error_color: Color32::from_rgb(0xB9, 0x1C, 0x1C),
                warn_color: Color32::from_rgb(0x9E, 0x47, 0x07),
                ok_green: Color32::from_rgb(0x14, 0x72, 0x36),
                folder_color: Color32::from_rgb(0x6B, 0x72, 0x80),
                button_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                button_primary_bg: Color32::from_rgb(0x25, 0x63, 0xEB),
                button_primary_hover_bg: Color32::from_rgb(0x1D, 0x4E, 0xD8),
                inset_radius: 8.0,
                inset_gap: 8.0,
                control_radius: 6,
                popup_radius: 10,
                dwm_caption_rgb: [0xF3, 0xF4, 0xF6],
                dwm_border_rgb: [0xDC, 0xDF, 0xE5],
            },
            ThemeKind::HighContrast => Self {
                is_light: false,
                is_high_contrast: true,
                m,
                shell_bg: Color32::from_rgb(0x00, 0x00, 0x00),
                chrome_bg: Color32::from_rgb(0x00, 0x00, 0x00),
                panel_bg: Color32::from_rgb(0x08, 0x08, 0x08),
                surface_raised: Color32::from_rgb(0x14, 0x14, 0x14),
                popup_bg: Color32::from_rgb(0x08, 0x08, 0x08),
                header_unfocused: Color32::from_rgb(0x10, 0x10, 0x10),
                header_focused: Color32::from_rgb(0x00, 0x40, 0x80),
                border_dark: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                border_light: Color32::from_rgb(0xB0, 0xB0, 0xB0),
                border_hairline: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                border_control: Color32::from_rgb(0xB0, 0xB0, 0xB0),
                inner_highlight: Color32::TRANSPARENT,
                scrim_bg: Color32::from_black_alpha(160),
                stripe_bg: Color32::from_rgb(0x00, 0x00, 0x00),
                stripe_hover: Color32::from_rgb(0x20, 0x20, 0x20),
                rail_pill_active: Color32::from_rgb(0x00, 0x40, 0x80),
                rail_badge_bg: Color32::from_rgb(0x00, 0x55, 0xAA),
                rail_badge_fg: Color32::WHITE,
                tab_inactive: Color32::from_rgb(0x00, 0x00, 0x00),
                tab_hover: Color32::from_rgb(0x22, 0x22, 0x22),
                tab_active: Color32::from_rgb(0x18, 0x18, 0x18),
                tab_underline: Color32::from_rgb(0x1A, 0xEB, 0xFF),
                accent_soft: Color32::from_rgb(0x00, 0x40, 0x80),
                accent_border: Color32::from_rgb(0x1A, 0xEB, 0xFF),
                chip_bg: Color32::from_rgb(0x18, 0x18, 0x18),
                chip_border: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                editor_bg: Color32::from_rgb(0x00, 0x00, 0x00),
                caret_row_bg: Color32::from_rgb(0x16, 0x16, 0x16),
                gutter_bg: Color32::from_rgb(0x06, 0x06, 0x06),
                gutter_border: Color32::from_rgb(0x88, 0x88, 0x88),
                line_num: Color32::from_rgb(0xB0, 0xB0, 0xB0),
                line_num_active: Color32::from_rgb(0xFF, 0xFF, 0x00),
                selection_bg: Color32::from_rgb(0x00, 0x55, 0xAA),
                tree_sel_focused: Color32::from_rgb(0x00, 0x44, 0x8E),
                tree_sel_unfocused: Color32::from_rgb(0x33, 0x33, 0x33),
                caret_color: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                match_brace_bg: Color32::from_rgb(0x00, 0x66, 0x44),
                search_match_bg: Color32::from_rgb(0x66, 0x55, 0x00),
                search_active_bg: Color32::from_rgb(0x00, 0x5A, 0x1A),
                ident_usage_bg: Color32::from_rgb(0x22, 0x33, 0x22),
                indent_guide: Color32::from_rgb(0x44, 0x44, 0x44),
                indent_guide_active: Color32::from_rgb(0xAA, 0xAA, 0xAA),
                text_primary: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                text_bright: Color32::WHITE,
                text_muted: Color32::from_rgb(0xC8, 0xC8, 0xC8),
                text_accent: Color32::from_rgb(0x1A, 0xEB, 0xFF),
                vcs_added: Color32::from_rgb(0x54, 0xFF, 0x78),
                vcs_modified: Color32::from_rgb(0x55, 0xCC, 0xFF),
                vcs_deleted: Color32::from_rgb(0xC8, 0xC8, 0xC8),
                vcs_conflict: Color32::from_rgb(0xFF, 0x8A, 0x8A),
                vcs_ignored: Color32::from_rgb(0xAE, 0xAE, 0xAE),
                diff_add_bg: Color32::from_rgba_unmultiplied(0x00, 0x66, 0x22, 180),
                diff_mod_bg: Color32::from_rgba_unmultiplied(0x00, 0x44, 0x88, 180),
                diff_del_bg: Color32::from_rgba_unmultiplied(0x88, 0x11, 0x22, 200),
                diff_conflict_bg: Color32::from_rgba_unmultiplied(0x88, 0x00, 0x00, 200),
                diff_inline_add: Color32::from_rgba_unmultiplied(0x00, 0x60, 0x20, 220),
                diff_inline_mod: Color32::from_rgba_unmultiplied(0x00, 0x4A, 0x9E, 220),
                error_color: Color32::from_rgb(0xFF, 0x8A, 0x8A),
                warn_color: Color32::from_rgb(0xFF, 0xEE, 0x33),
                ok_green: Color32::from_rgb(0x44, 0xFF, 0x66),
                folder_color: Color32::from_rgb(0xFF, 0xCC, 0x44),
                button_bg: Color32::from_rgb(0x18, 0x18, 0x18),
                button_primary_bg: Color32::from_rgb(0x00, 0x55, 0xAA),
                button_primary_hover_bg: Color32::from_rgb(0x1A, 0xEB, 0xFF),
                inset_radius: 0.0,
                inset_gap: 0.0,
                control_radius: 3,
                popup_radius: 4,
                dwm_caption_rgb: [0x00, 0x00, 0x00],
                dwm_border_rgb: [0xFF, 0xFF, 0xFF],
            },
        }
    }

    /// Diffuse elevation shadow for floating surfaces (Command Palette, Find overlay, modals, menus).
    pub(crate) fn popup_shadow(&self) -> Shadow {
        if self.is_high_contrast {
            Shadow::NONE
        } else if self.is_light {
            Shadow {
                offset: [0, 10],
                blur: 28,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(15, 23, 42, 42),
            }
        } else {
            Shadow {
                offset: [0, 12],
                blur: 32,
                spread: 0,
                color: Color32::from_black_alpha(150),
            }
        }
    }

    pub(crate) fn row_fg(&self, is_sel: bool, focused: bool, base: Color32) -> Color32 {
        if is_sel && self.is_high_contrast {
            Color32::WHITE
        } else if is_sel && focused {
            if base == self.text_primary {
                self.text_bright
            } else {
                base
            }
        } else {
            base
        }
    }

    pub(crate) fn row_muted_fg(&self, is_sel: bool, focused: bool) -> Color32 {
        if is_sel && focused {
            if self.is_high_contrast {
                Color32::from_gray(228)
            } else {
                self.text_primary
            }
        } else {
            self.text_muted
        }
    }

    pub(crate) fn header_fg(&self, focused: bool) -> Color32 {
        if focused {
            self.text_bright
        } else {
            self.text_primary
        }
    }

    pub(crate) fn header_icon_fg(&self, focused: bool, hovered: bool) -> Color32 {
        if hovered {
            self.text_bright
        } else if focused {
            self.text_primary
        } else {
            self.text_muted
        }
    }

    /// WCAG 2.1 relative luminance (`0.0` black ..= `1.0` white).
    pub(crate) fn relative_luminance(c: Color32) -> f32 {
        fn channel(v: u8) -> f32 {
            let s = f32::from(v) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
    }

    #[cfg(test)]
    pub(crate) fn contrast_ratio(a: Color32, b: Color32) -> f32 {
        let la = Self::relative_luminance(a);
        let lb = Self::relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// Selects a high-contrast foreground (`#000000` or `#FFFFFF`) guaranteed to pass
    /// WCAG AA (>= 4.5:1) against any opaque background color `bg`.
    pub(crate) fn contrast_fg_on(bg: Color32) -> Color32 {
        if Self::relative_luminance(bg) > 0.1833 {
            Color32::BLACK
        } else {
            Color32::WHITE
        }
    }

    /// Primary button hover fill preserving WCAG AA contrast (>= 4.5:1, and AAA >= 7:1 in High Contrast)
    /// against [`ThemePalette::contrast_fg_on`].
    pub(crate) fn button_primary_hover_bg(&self) -> Color32 {
        self.button_primary_hover_bg
    }

    pub(crate) fn vcs_color(&self, status: FileVcsStatus) -> Color32 {
        match status {
            FileVcsStatus::Clean => self.text_primary,
            FileVcsStatus::Modified | FileVcsStatus::Renamed => self.vcs_modified,
            FileVcsStatus::Added | FileVcsStatus::Untracked => self.vcs_added,
            FileVcsStatus::Deleted => self.vcs_deleted,
            FileVcsStatus::Conflicted => self.vcs_conflict,
            FileVcsStatus::Ignored => self.vcs_ignored,
        }
    }

    pub(crate) fn graph_lane_color(idx: usize) -> Color32 {
        const LANES: [Color32; 8] = [
            Color32::from_rgb(0x54, 0x99, 0xE0), // Glacier blue
            Color32::from_rgb(0x58, 0xB0, 0x74), // Emerald
            Color32::from_rgb(0xDE, 0x87, 0x42), // Amber
            Color32::from_rgb(0xA6, 0x7E, 0xD4), // Amethyst
            Color32::from_rgb(0xE0, 0xB8, 0x53), // Ochre
            Color32::from_rgb(0x4A, 0xB5, 0xB0), // Seafoam
            Color32::from_rgb(0xD9, 0x68, 0x74), // Rose
            Color32::from_rgb(0x8E, 0xA2, 0xE6), // Periwinkle
        ];
        LANES[idx % LANES.len()]
    }
}

/// Canonical editor line height shared across `EditorViewport`, diff/merge views,
/// and `scroll_to_line` jumps.
pub(crate) fn editor_line_height(cfg: &AppConfig) -> f32 {
    let font_size = cfg.font_size.clamp(9.0, 32.0);
    (font_size * cfg.line_spacing).round().max(font_size + 2.0)
}

/// Paints a unified selection or hover background pill for list/tree rows,
/// using full-bleed sharp rectangles in High Contrast mode and inset rounded pills otherwise.
pub(crate) fn paint_list_row_bg(
    painter: &egui::Painter,
    rect: Rect,
    inset: egui::Vec2,
    selected: bool,
    focused: bool,
    hovered: bool,
    pal: &ThemePalette,
) {
    let fill = if selected {
        if focused {
            pal.tree_sel_focused
        } else {
            pal.tree_sel_unfocused
        }
    } else if hovered {
        pal.stripe_hover
    } else {
        return;
    };
    let (pill, rad) = if pal.is_high_contrast {
        (rect, CornerRadius::ZERO)
    } else {
        (rect.shrink2(inset), CornerRadius::same(pal.control_radius))
    };
    painter.rect_filled(pill, rad, fill);
}

const DEFERRED_MODAL_SCRIM_PASS_KEY: &str = "textcrag_deferred_modal_scrim_pass";
const FRAME_MODAL_SCRIM_LAYER_KEY: &str = "textcrag_frame_modal_scrim_layer";
const APP_MODAL_OPEN_PASS_KEY: &str = "textcrag_app_modal_open_pass";
const EGUI_CONTEXT_MENU_ID: &str = "__egui::context_menu";
const OPEN_DROPDOWN_BAR_IDS_KEY: &str = "textcrag_open_dropdown_bar_ids";
const OVERLAY_OPEN_AT_FRAME_START_KEY: &str = "textcrag_overlay_open_at_frame_start";

fn bar_open_menu_layer(ctx: &egui::Context, bar_id: egui::Id) -> Option<egui::LayerId> {
    ctx.data(|d| {
        d.get_temp::<egui::menu::BarState>(bar_id)
            .and_then(|state| {
                state
                    .as_ref()
                    .map(|root| egui::LayerId::new(egui::Order::Foreground, root.id.with("__menu")))
            })
    })
}

fn any_tracked_dropdown_open(ctx: &egui::Context) -> bool {
    let tracked = ctx
        .data(|d| d.get_temp::<Vec<egui::Id>>(egui::Id::new(OPEN_DROPDOWN_BAR_IDS_KEY)))
        .unwrap_or_default();
    tracked
        .into_iter()
        .any(|bar_id| bar_open_menu_layer(ctx, bar_id).is_some())
}

/// Immediately clears any open `egui` context menu and any tracked background dropdown menu
/// (including orphaned menus whose owning widget is no longer mounted).
pub(crate) fn close_open_context_and_dropdown_menus(ctx: &egui::Context) {
    let tracked = ctx
        .data(|d| d.get_temp::<Vec<egui::Id>>(egui::Id::new(OPEN_DROPDOWN_BAR_IDS_KEY)))
        .unwrap_or_default();
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::new(EGUI_CONTEXT_MENU_ID),
            egui::menu::BarState::default(),
        );
        for bar_id in tracked {
            d.insert_temp(bar_id, egui::menu::BarState::default());
        }
        d.insert_temp(
            egui::Id::new(OPEN_DROPDOWN_BAR_IDS_KEY),
            Vec::<egui::Id>::new(),
        );
    });
}

/// Surrenders any active `egui` widget focus and stops IME text input.
pub(crate) fn clear_egui_focus(ctx: &egui::Context) {
    ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
        m.stop_text_input();
    });
}

/// Marks the current `egui` pass as managed by `TextCragApp::render_frame`, deferring
/// `Memory::set_modal_layer` until end-of-frame so closing a modal immediately clears
/// `top_modal_layer` for the very next frame, and publishing whether an app modal is open
/// on this pass for Frame-1 background click/popup isolation.
pub(crate) fn begin_app_modal_layer_frame(ctx: &egui::Context, modal_open_at_start: bool) {
    let pass = ctx.cumulative_pass_nr();
    let overlay_open_at_start = ctx.memory(egui::Memory::any_popup_open)
        || ctx.is_context_menu_open()
        || any_tracked_dropdown_open(ctx);
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new(DEFERRED_MODAL_SCRIM_PASS_KEY), pass);
        d.insert_temp(
            egui::Id::new(APP_MODAL_OPEN_PASS_KEY),
            (pass, modal_open_at_start),
        );
        d.insert_temp(
            egui::Id::new(OVERLAY_OPEN_AT_FRAME_START_KEY),
            (pass, overlay_open_at_start),
        );
        d.insert_temp(
            egui::Id::new(FRAME_MODAL_SCRIM_LAYER_KEY),
            None::<(u64, egui::LayerId)>,
        );
    });
}

/// Marks the current `egui` pass as having an active app modal (used when a modal opens
/// mid-frame, e.g. from a tool-window header button or shortcut).
pub(crate) fn mark_app_modal_open_this_pass(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new(APP_MODAL_OPEN_PASS_KEY), (pass, true));
    });
}

/// Returns `true` when an app modal is open on the current `egui` pass (including Modal Frame 1
/// before `top_modal_layer` activates and after a modal opens mid-frame).
pub(crate) fn app_modal_open_this_pass(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<(u64, bool)>(egui::Id::new(APP_MODAL_OPEN_PASS_KEY)))
        .is_some_and(|(recorded_pass, open)| recorded_pass == pass && open)
}

/// Returns `true` when an app modal is open on the current pass and `ui` belongs to a background
/// layer strictly below `Order::Foreground`, blocking background clicks/menus/viewports while
/// keeping widgets inside the foreground modal itself (e.g. `FindInFilesDialog` preview) active.
pub(crate) fn background_blocked_by_modal(ui: &egui::Ui) -> bool {
    app_modal_open_this_pass(ui.ctx()) && ui.layer_id().order < egui::Order::Foreground
}

/// Updates tracked non-modal dropdown menu bar state from `egui::menu::BarState` right after a
/// `menu_button` / `menu_custom_button` finishes rendering (so clicking an item that calls
/// `ui.close_menu()` immediately untracks it, while an open menu is visible to every keyboard
/// handler on subsequent passes regardless of render order).
pub(crate) fn track_dropdown_menu_bar(ui: &egui::Ui) {
    let bar_id = ui.id();
    let is_open = bar_open_menu_layer(ui.ctx(), bar_id).is_some();
    ui.ctx().data_mut(|d| {
        let mut bars = d
            .get_temp::<Vec<egui::Id>>(egui::Id::new(OPEN_DROPDOWN_BAR_IDS_KEY))
            .unwrap_or_default();
        if is_open {
            if !bars.contains(&bar_id) {
                bars.push(bar_id);
            }
        } else {
            bars.retain(|&id| id != bar_id);
        }
        d.insert_temp(egui::Id::new(OPEN_DROPDOWN_BAR_IDS_KEY), bars);
    });
}

/// Returns `true` when any `egui` popup (`ComboBox` / `popup_below_widget`), context menu, or
/// tracked non-modal dropdown menu is currently open — or was open at the start of this pass and
/// is being dismissed by `Escape` on this pass — so background keyboard handlers and shortcuts
/// never mutate buffers or cascade `Escape` underneath an open overlay.
pub(crate) fn any_overlay_menu_or_popup_open(ctx: &egui::Context) -> bool {
    if ctx.memory(egui::Memory::any_popup_open)
        || ctx.is_context_menu_open()
        || any_tracked_dropdown_open(ctx)
    {
        return true;
    }
    let pass = ctx.cumulative_pass_nr();
    let overlay_at_start = ctx
        .data(|d| d.get_temp::<(u64, bool)>(egui::Id::new(OVERLAY_OPEN_AT_FRAME_START_KEY)))
        .is_some_and(|(recorded_pass, open)| recorded_pass == pass && open);
    overlay_at_start && ctx.input(|i| i.key_pressed(egui::Key::Escape))
}

/// Finalizes the app-managed modal layer at the end of `TextCragApp::render_frame`.
/// Registers the painted scrim as `egui`'s modal layer iff a modal remains open; otherwise
/// leaves `top_modal_layer` unset for the next frame and clears stale focus if a modal closed.
pub(crate) fn finish_app_modal_layer_frame(
    ctx: &egui::Context,
    modal_open_at_start: bool,
    modal_open_now: bool,
) {
    let pass = ctx.cumulative_pass_nr();
    let scrim_this_pass = ctx
        .data(|d| {
            d.get_temp::<Option<(u64, egui::LayerId)>>(egui::Id::new(FRAME_MODAL_SCRIM_LAYER_KEY))
        })
        .flatten()
        .and_then(|(recorded_pass, lid)| (recorded_pass == pass).then_some(lid));
    if modal_open_now {
        if let Some(scrim_layer) = scrim_this_pass {
            ctx.memory_mut(|m| m.set_modal_layer(scrim_layer));
        }
    } else if modal_open_at_start || scrim_this_pass.is_some() {
        clear_egui_focus(ctx);
        ctx.request_repaint();
    }
    // Reap orphaned `Memory::popup` entries (e.g., if a tab switch, panel hide, or FindBar close
    // unmounted the owning `popup_below_widget` / `ComboBox` before it could call `close_popup`).
    let open_popup_layer = ctx.memory(|m| {
        m.any_popup_open().then(|| {
            m.areas()
                .visible_layer_ids()
                .into_iter()
                .find(|lid| lid.order == egui::Order::Foreground && m.is_popup_open(lid.id))
        })
    });
    if let Some(layer_opt) = open_popup_layer {
        let rendered_this_pass = layer_opt
            .is_some_and(|lid| ctx.graphics(|g| g.get(lid).is_some_and(|pl| !pl.is_empty())));
        if !rendered_this_pass {
            ctx.memory_mut(egui::Memory::close_popup);
        }
    }
    // Reap orphaned `egui` context menus (e.g., if the owning tab closed, panel hid, or a
    // virtualized `show_rows` row scrolled out of view) so `is_context_menu_open()` never stays
    // stuck `true` and deadlocks keyboard input.
    if let Some(ctx_menu_layer) = bar_open_menu_layer(ctx, egui::Id::new(EGUI_CONTEXT_MENU_ID)) {
        let rendered_this_pass =
            ctx.graphics(|g| g.get(ctx_menu_layer).is_some_and(|pl| !pl.is_empty()));
        if !rendered_this_pass {
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new(EGUI_CONTEXT_MENU_ID),
                    egui::menu::BarState::default(),
                );
            });
        }
    }
    // Reap orphaned tracked non-modal dropdown menus whose owning toolbar/tab/panel unmounted.
    let tracked_bars = ctx
        .data(|d| d.get_temp::<Vec<egui::Id>>(egui::Id::new(OPEN_DROPDOWN_BAR_IDS_KEY)))
        .unwrap_or_default();
    if !tracked_bars.is_empty() {
        let mut still_open = Vec::with_capacity(tracked_bars.len());
        let mut stale_bars = Vec::new();
        for bar_id in tracked_bars {
            if let Some(menu_layer) = bar_open_menu_layer(ctx, bar_id) {
                let rendered_this_pass =
                    ctx.graphics(|g| g.get(menu_layer).is_some_and(|pl| !pl.is_empty()));
                if rendered_this_pass {
                    still_open.push(bar_id);
                } else {
                    stale_bars.push(bar_id);
                }
            }
        }
        ctx.data_mut(|d| {
            for bar_id in stale_bars {
                d.insert_temp(bar_id, egui::menu::BarState::default());
            }
            d.insert_temp(egui::Id::new(OPEN_DROPDOWN_BAR_IDS_KEY), still_open);
        });
    }
}

/// Paints an interactive translucent backdrop scrim on `Order::Middle` behind floating
/// `Order::Foreground` modals and the Command Palette, absorbing background pointer clicks
/// and locking keyboard focus / `Tab` traversal out of underlying layers.
pub(crate) fn paint_modal_scrim(ctx: &egui::Context, id_salt: &str, pal: &ThemePalette) {
    let screen = ctx.screen_rect();
    let resp = egui::Area::new(egui::Id::new(("textcrag_scrim", id_salt)))
        .order(egui::Order::Middle)
        .fade_in(false)
        .fixed_pos(screen.min)
        .movable(false)
        .sense(egui::Sense::hover())
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, _) =
                ui.allocate_exact_size(screen.size(), egui::Sense::CLICK | egui::Sense::DRAG);
            ui.painter().rect_filled(rect, 0.0, pal.scrim_bg);
        });
    let scrim_layer = resp.response.layer_id;
    ctx.move_to_top(scrim_layer);
    let pass = ctx.cumulative_pass_nr();
    let deferred =
        ctx.data(|d| d.get_temp::<u64>(egui::Id::new(DEFERRED_MODAL_SCRIM_PASS_KEY))) == Some(pass);
    if deferred {
        mark_app_modal_open_this_pass(ctx);
    }
    let mut newly_modal = false;
    ctx.memory_mut(|m| {
        if m.top_modal_layer() != Some(scrim_layer) {
            newly_modal = true;
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
            m.stop_text_input();
            m.close_popup();
        }
        if !deferred {
            m.set_modal_layer(scrim_layer);
        }
    });
    if newly_modal {
        close_open_context_and_dropdown_menus(ctx);
    }
    if deferred {
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new(FRAME_MODAL_SCRIM_LAYER_KEY),
                Some((pass, scrim_layer)),
            );
        });
    }
}

/// Pins a modal's own open `ComboBox` popups and optional explicit child submenu layer directly
/// above `modal_layer` via `egui::Context::set_sublayer`, preventing same-frame `move_to_top`
/// ties from occluding dropdowns without disturbing unrelated `Order::Foreground` layers.
pub(crate) fn keep_popups_above_modal(
    ctx: &egui::Context,
    modal_layer: egui::LayerId,
    explicit_child_layer: Option<egui::LayerId>,
) {
    if let Some(child) = explicit_child_layer {
        if child.order == modal_layer.order && child != modal_layer {
            ctx.set_sublayer(modal_layer, child);
        }
    }
    if !ctx.memory(egui::Memory::any_popup_open) {
        return;
    }
    let popup_layers: Vec<egui::LayerId> = ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|lid| {
                lid.order == modal_layer.order && *lid != modal_layer && m.is_popup_open(lid.id)
            })
            .collect()
    });
    for lid in popup_layers {
        ctx.set_sublayer(modal_layer, lid);
    }
}

/// Paints a subtle 1px top inner specular edge inside an elevated button or card.
pub(crate) fn paint_top_inner_highlight(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    pal: &ThemePalette,
) {
    if pal.inner_highlight == Color32::TRANSPARENT || rect.width() < radius * 2.0 + 4.0 {
        return;
    }
    let inset = (radius * 0.65).max(2.0);
    let y = rect.min.y + 1.0;
    painter.line_segment(
        [
            Pos2::new(rect.min.x + inset, y),
            Pos2::new(rect.max.x - inset, y),
        ],
        Stroke::new(1.0_f32, pal.inner_highlight),
    );
}

/// Formats a single shortcut chord token for keycap badge rendering, using native
/// Apple symbols (`⌘`, `⌥`, `⌃`, `⇧`, `⌫`, `⌦`, `⏎`, `⇥`, `⎋`, arrows) on macOS.
fn display_keycap_token(part: &str, is_macos: bool) -> &str {
    if !is_macos {
        return part;
    }
    match part {
        "Cmd" => "⌘",
        "Alt" | "Option" => "⌥",
        "Ctrl" => "⌃",
        "Shift" => "⇧",
        "Backspace" => "⌫",
        "Delete" => "⌦",
        "Enter" => "⏎",
        "Tab" => "⇥",
        "Esc" | "Escape" => "⎋",
        "Up" => "↑",
        "Down" => "↓",
        "Left" => "←",
        "Right" => "→",
        _ => part,
    }
}

const KEYCAP_GAP: f32 = 4.0;
const KEYCAP_PAD_X: f32 = 6.0;
const KEYCAP_CHORD_SEP: &str = "·";
const KEYCAP_CHORD_GAP: f32 = 5.0;

/// Splits a single shortcut chord on `+` while preserving a literal `+` key
/// (e.g., `"Cmd+Alt++"` -> `["Cmd", "Alt", "+"]`, `"+"` -> `["+"]`).
fn parse_shortcut_chord_tokens(raw: &str) -> Vec<&str> {
    let chord = raw.trim();
    if chord.is_empty() {
        return Vec::new();
    }
    if chord == "+" {
        return vec!["+"];
    }
    let (prefix, trailing_plus) = if let Some(before_last) = chord.strip_suffix('+') {
        if let Some(stripped) = before_last.trim_end().strip_suffix('+') {
            (stripped, true)
        } else {
            (chord, false)
        }
    } else {
        (chord, false)
    };
    let mut tokens: Vec<&str> = prefix
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if trailing_plus {
        tokens.push("+");
    }
    tokens
}

/// Splits multi-chord shortcut labels (joined by `"; "`) into formatted per-chord keycap tokens.
fn format_shortcut_keycap_chords(shortcut: &str, is_macos: bool) -> Vec<Vec<&str>> {
    shortcut
        .split(';')
        .map(|raw| {
            parse_shortcut_chord_tokens(raw)
                .into_iter()
                .map(|tok| display_keycap_token(tok, is_macos))
                .collect::<Vec<_>>()
        })
        .filter(|tokens| !tokens.is_empty())
        .collect()
}

/// Measures the total horizontal pixel width required by [`paint_shortcut_keycaps`].
pub(crate) fn measure_shortcut_keycaps_width(
    painter: &egui::Painter,
    shortcut: &str,
    pal: &ThemePalette,
) -> f32 {
    let chords = format_shortcut_keycap_chords(shortcut, cfg!(target_os = "macos"));
    if chords.is_empty() {
        return 0.0;
    }
    let font = FontId::monospace((pal.m.font_xs - 0.5).max(10.5));
    let sep_w = if chords.len() > 1 {
        painter
            .layout_no_wrap(KEYCAP_CHORD_SEP.to_owned(), font.clone(), pal.text_muted)
            .size()
            .x
    } else {
        0.0
    };
    let mut total = 0.0_f32;
    for (c_idx, chord) in chords.iter().enumerate() {
        for (t_idx, label) in chord.iter().enumerate() {
            let g = painter.layout_no_wrap((*label).to_owned(), font.clone(), pal.text_muted);
            total += (g.size().x + KEYCAP_PAD_X * 2.0).max(20.0);
            if t_idx + 1 < chord.len() {
                total += KEYCAP_GAP;
            }
        }
        if c_idx + 1 < chords.len() {
            total += KEYCAP_CHORD_GAP + sep_w + KEYCAP_CHORD_GAP;
        }
    }
    total
}

/// Paints right-aligned recessed keyboard shortcut keycap pills (splitting `"; "` multi-chords
/// with a `·` separator painted in `sep_color` and preserving literal `+` keys like `Cmd+Alt++`),
/// returning the leftmost `x` occupied.
pub(crate) fn paint_shortcut_keycaps(
    painter: &egui::Painter,
    right_x: f32,
    center_y: f32,
    shortcut: &str,
    sep_color: Color32,
    pal: &ThemePalette,
) -> f32 {
    if shortcut.is_empty() {
        return right_x;
    }
    let chords = format_shortcut_keycap_chords(shortcut, cfg!(target_os = "macos"));
    if chords.is_empty() {
        return right_x;
    }
    let font = FontId::monospace((pal.m.font_xs - 0.5).max(10.5));
    let mut cursor_x = right_x;
    for (c_idx, chord) in chords.iter().enumerate().rev() {
        for (t_idx, label) in chord.iter().enumerate().rev() {
            let g = painter.layout_no_wrap((*label).to_owned(), font.clone(), pal.text_muted);
            let cap_w = (g.size().x + KEYCAP_PAD_X * 2.0).max(20.0);
            let cap_h = (g.size().y + 5.0).max(18.0);
            let r = Rect::from_min_size(
                Pos2::new(cursor_x - cap_w, (center_y - cap_h * 0.5).round()),
                egui::vec2(cap_w, cap_h),
            );
            painter.rect_filled(r, CornerRadius::same(4), pal.chip_bg);
            painter.rect_stroke(
                r,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, pal.chip_border),
                egui::StrokeKind::Inside,
            );
            painter.galley(
                Pos2::new(
                    (r.center().x - g.size().x * 0.5).round(),
                    (r.center().y - g.size().y * 0.5).round(),
                ),
                g,
                Color32::TRANSPARENT,
            );
            cursor_x = if t_idx > 0 {
                r.min.x - KEYCAP_GAP
            } else {
                r.min.x
            };
        }
        if c_idx > 0 {
            let sep_g =
                painter.layout_no_wrap(KEYCAP_CHORD_SEP.to_owned(), font.clone(), sep_color);
            let sep_w = sep_g.size().x;
            cursor_x -= KEYCAP_CHORD_GAP + sep_w;
            painter.galley(
                Pos2::new(cursor_x.round(), (center_y - sep_g.size().y * 0.5).round()),
                sep_g,
                Color32::TRANSPARENT,
            );
            cursor_x -= KEYCAP_CHORD_GAP;
        }
    }
    cursor_x
}

/// Renders a crisp bordered dialog push button (`OK`, `Cancel`, `Commit`, `Refactor`).
pub(crate) fn dialog_button(
    ui: &mut egui::Ui,
    label: &str,
    primary: bool,
    pal: &ThemePalette,
) -> egui::Response {
    let enabled = ui.is_enabled();
    let font = if primary {
        font_ui_medium(pal.m.font_sm)
    } else {
        FontId::proportional(pal.m.font_sm)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let min_w = (galley.size().x + (32.0 * pal.m.scale).round()).max((88.0 * pal.m.scale).round());
    let btn_h = (pal.m.row_h + 4.0).round();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(min_w, btn_h), egui::Sense::click());
    let hovered = enabled && resp.hovered();
    let fill = if !enabled {
        pal.chrome_bg
    } else if primary {
        if hovered {
            pal.button_primary_hover_bg()
        } else {
            pal.button_primary_bg
        }
    } else if hovered {
        pal.stripe_hover
    } else {
        pal.surface_raised
    };
    let text_col = if !enabled {
        pal.text_muted
    } else if primary {
        ThemePalette::contrast_fg_on(fill)
    } else if hovered {
        pal.text_bright
    } else {
        pal.text_primary
    };
    let stroke = if !enabled {
        Stroke::new(1.0_f32, pal.border_hairline)
    } else if primary {
        Stroke::new(1.0_f32, pal.accent_border)
    } else if hovered {
        Stroke::new(1.0_f32, pal.tab_underline)
    } else {
        Stroke::new(1.0_f32, pal.border_control)
    };
    let rad = f32::from(pal.control_radius);
    ui.painter().rect_filled(rect, rad, fill);
    if enabled {
        paint_top_inner_highlight(ui.painter(), rect, rad, pal);
    }
    ui.painter()
        .rect_stroke(rect, rad, stroke, egui::StrokeKind::Inside);
    ui.painter().galley(
        Pos2::new(
            (rect.center().x - galley.size().x * 0.5).round(),
            (rect.center().y - galley.size().y * 0.5).round(),
        ),
        galley,
        text_col,
    );
    resp
}

/// Renders a crisp compact inline/toolbar toggle or action button.
pub(crate) fn compact_button(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    pal: &ThemePalette,
) -> egui::Response {
    let enabled = ui.is_enabled();
    let font = if active {
        font_ui_medium(pal.m.font_sm)
    } else {
        FontId::proportional(pal.m.font_sm)
    };
    let text_col = if !enabled {
        pal.text_muted
    } else if active {
        if pal.is_high_contrast {
            Color32::WHITE
        } else {
            pal.text_accent
        }
    } else {
        pal.text_primary
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_col);
    let h = pal.m.row_h.max(26.0);
    let w = (galley.size().x + (18.0 * pal.m.scale).round()).max(h);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    let fill = if !enabled {
        pal.chrome_bg
    } else if active {
        pal.accent_soft
    } else if resp.hovered() {
        pal.stripe_hover
    } else {
        pal.surface_raised
    };
    let stroke = if !enabled {
        Stroke::new(1.0_f32, pal.border_hairline)
    } else if active {
        Stroke::new(1.0_f32, pal.accent_border)
    } else if resp.hovered() {
        Stroke::new(1.0_f32, pal.tab_underline)
    } else {
        Stroke::new(1.0_f32, pal.border_control)
    };
    let rad = f32::from(pal.control_radius);
    ui.painter().rect_filled(rect, rad, fill);
    if enabled && !active {
        paint_top_inner_highlight(ui.painter(), rect, rad, pal);
    }
    ui.painter()
        .rect_stroke(rect, rad, stroke, egui::StrokeKind::Inside);
    ui.painter().galley(
        Pos2::new(
            (rect.center().x - galley.size().x * 0.5).round(),
            (rect.center().y - galley.size().y * 0.5).round(),
        ),
        galley,
        Color32::TRANSPARENT,
    );
    resp
}

/// Display label for the built-in embedded code font in Settings.
pub(crate) const BUILTIN_EDITOR_FONT_LABEL: &str = "IBM Plex Mono (Built-in)";

/// Builds the verified cross-platform set of 5 embedded fonts:
/// `IBM Plex Sans` (Regular + Medium proportional UI), `IBM Plex Mono` (built-in default code font),
/// `Noto Sans Symbols 2` (geometric & technical symbols), and `Noto Emoji` (monochrome emoji).
pub(crate) const IBM_PLEX_SANS_REGULAR_BYTES: &[u8] =
    include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf");
pub(crate) const IBM_PLEX_SANS_MEDIUM_BYTES: &[u8] =
    include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf");
pub(crate) const IBM_PLEX_MONO_REGULAR_BYTES: &[u8] =
    include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf");
pub(crate) const NOTO_SANS_SYMBOLS_2_BYTES: &[u8] =
    include_bytes!("../assets/fonts/NotoSansSymbols2-Regular.ttf");

pub(crate) fn embedded_font_definitions() -> FontDefinitions {
    static BASE_FONTS: std::sync::OnceLock<FontDefinitions> = std::sync::OnceLock::new();
    BASE_FONTS
        .get_or_init(|| {
            let mut fonts = FontDefinitions::empty();

            // Proportional UI font: bundled IBM Plex Sans Regular.
            let ui_font =
                FontData::from_static(IBM_PLEX_SANS_REGULAR_BYTES).tweak(egui::FontTweak {
                    scale: 1.0,
                    y_offset_factor: 0.0,
                    y_offset: 0.0,
                    baseline_offset_factor: 0.0,
                });
            fonts
                .font_data
                .insert("ibm_plex_sans".to_owned(), Arc::new(ui_font));

            // Proportional UI Medium weight: bundled IBM Plex Sans Medium (500 weight).
            let ui_medium_font =
                FontData::from_static(IBM_PLEX_SANS_MEDIUM_BYTES).tweak(egui::FontTweak {
                    scale: 1.0,
                    y_offset_factor: 0.0,
                    y_offset: 0.0,
                    baseline_offset_factor: 0.0,
                });
            fonts
                .font_data
                .insert("ibm_plex_sans_medium".to_owned(), Arc::new(ui_medium_font));

            // Default monospace code font: bundled IBM Plex Mono.
            // IBM Plex Mono has taller internal leading above caps (0.327 em vs 0.275 em descent),
            // so -0.035 centers cap height optically inside row boxes while keeping descenders inside.
            let mono_font =
                FontData::from_static(IBM_PLEX_MONO_REGULAR_BYTES).tweak(egui::FontTweak {
                    y_offset_factor: -0.035,
                    ..egui::FontTweak::default()
                });
            fonts
                .font_data
                .insert("ibm_plex_mono".to_owned(), Arc::new(mono_font));

            // Cross-platform geometric & technical symbol fallback.
            fonts.font_data.insert(
                "noto_sans_symbols_2".to_owned(),
                Arc::new(FontData::from_static(NOTO_SANS_SYMBOLS_2_BYTES)),
            );

            // Cross-platform monochrome emoji fallback.
            fonts.font_data.insert(
                "noto_emoji".to_owned(),
                Arc::new(
                    FontData::from_static(include_bytes!("../assets/fonts/NotoEmoji-Regular.ttf"))
                        .tweak(egui::FontTweak {
                            scale: 0.81,
                            ..egui::FontTweak::default()
                        }),
                ),
            );

            fonts.families.insert(
                FontFamily::Proportional,
                vec![
                    "ibm_plex_sans".to_owned(),
                    "noto_sans_symbols_2".to_owned(),
                    "noto_emoji".to_owned(),
                ],
            );
            fonts.families.insert(
                ui_medium_family(),
                vec![
                    "ibm_plex_sans_medium".to_owned(),
                    "ibm_plex_sans".to_owned(),
                    "noto_sans_symbols_2".to_owned(),
                    "noto_emoji".to_owned(),
                ],
            );
            fonts.families.insert(
                FontFamily::Monospace,
                vec![
                    "ibm_plex_mono".to_owned(),
                    "noto_sans_symbols_2".to_owned(),
                    "noto_emoji".to_owned(),
                ],
            );

            fonts
        })
        .clone()
}

#[derive(Debug, Clone)]
struct SystemMonoFace {
    family: String,
    source: fontdb::Source,
    index: u32,
}

fn system_mono_faces() -> &'static [SystemMonoFace] {
    static FACES: std::sync::OnceLock<Vec<SystemMonoFace>> = std::sync::OnceLock::new();
    FACES
        .get_or_init(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();

            type MonoFaceScore = (bool, bool, i32, u32);
            let mut best_by_key: std::collections::HashMap<
                String,
                (MonoFaceScore, SystemMonoFace),
            > = std::collections::HashMap::new();

            for face in db.faces() {
                if !face.monospaced {
                    continue;
                }
                let Some(raw_name) = face.families.first().map(|(n, _)| n.trim()) else {
                    continue;
                };
                if raw_name.is_empty() || raw_name.starts_with('.') {
                    continue;
                }
                let score = (
                    face.style != fontdb::Style::Normal,
                    face.stretch != fontdb::Stretch::Normal,
                    (i32::from(face.weight.0) - 400).abs(),
                    face.index,
                );
                let key = raw_name.to_ascii_lowercase();
                let replace = best_by_key
                    .get(&key)
                    .is_none_or(|(prev_score, _)| score < *prev_score);
                if replace {
                    best_by_key.insert(
                        key,
                        (
                            score,
                            SystemMonoFace {
                                family: raw_name.to_owned(),
                                source: face.source.clone(),
                                index: face.index,
                            },
                        ),
                    );
                }
            }

            let mut list: Vec<SystemMonoFace> = best_by_key.into_values().map(|(_, f)| f).collect();
            list.sort_by(|a, b| {
                a.family
                    .to_ascii_lowercase()
                    .cmp(&b.family.to_ascii_lowercase())
                    .then_with(|| a.family.cmp(&b.family))
            });
            list
        })
        .as_slice()
}

/// Returns the sorted list of installed Regular system monospace font families discovered via `fontdb`.
pub(crate) fn available_system_mono_fonts() -> Vec<String> {
    system_mono_faces()
        .iter()
        .map(|f| f.family.clone())
        .collect()
}

fn load_system_mono_font_data(family: &str) -> Option<FontData> {
    let trimmed = family.trim();
    if trimmed.is_empty() {
        return None;
    }
    let face = system_mono_faces()
        .iter()
        .find(|f| f.family.eq_ignore_ascii_case(trimmed))?;
    let bytes: Vec<u8> = match &face.source {
        fontdb::Source::File(path) => std::fs::read(path).ok()?,
        fontdb::Source::Binary(data) | fontdb::Source::SharedFile(_, data) => {
            data.as_ref().as_ref().to_vec()
        }
    };
    if bytes.is_empty() {
        return None;
    }
    let mut data = FontData::from_owned(bytes);
    data.index = face.index;
    // Consolas has a top-heavy cap box (0.104 em top vs 0.257 em bottom), so +0.075 centers
    // it optically inside its own cell.
    if trimmed.eq_ignore_ascii_case("consolas") {
        data = data.tweak(egui::FontTweak {
            y_offset_factor: 0.075,
            ..egui::FontTweak::default()
        });
    }
    Some(data)
}

fn load_fallback_font_file(
    path: &std::path::Path,
    index: u32,
    scale: f32,
) -> Option<Arc<FontData>> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let mut data = FontData::from_owned(bytes);
    data.index = index;
    if (scale - 1.0).abs() > f32::EPSILON {
        data = data.tweak(egui::FontTweak {
            scale,
            ..egui::FontTweak::default()
        });
    }
    Some(Arc::new(data))
}

fn load_first_fallback_font(
    candidates: &[(std::path::PathBuf, u32)],
    scale: f32,
) -> Option<Arc<FontData>> {
    for (path, index) in candidates {
        if let Some(font) = load_fallback_font_file(path, *index, scale) {
            return Some(font);
        }
    }
    None
}

/// Discovers and caches OS CJK and modern emoji fallback fonts once per process using direct
/// system font paths (avoiding expensive full `fontdb` scans on startup) so non-Latin scripts
/// such as Japanese (`日本語`) and modern Unicode emoji (`🧗`) render cleanly alongside the
/// embedded `IBM Plex` + `Noto` stack.
fn system_unicode_fallback_fonts() -> &'static [(String, Arc<FontData>)] {
    static FALLBACKS: std::sync::OnceLock<Vec<(String, Arc<FontData>)>> =
        std::sync::OnceLock::new();
    FALLBACKS
        .get_or_init(|| {
            let mut out = Vec::new();

            #[cfg(target_os = "windows")]
            {
                let fonts_dir = std::env::var_os("SystemRoot")
                    .or_else(|| std::env::var_os("WINDIR"))
                    .map_or_else(
                        || std::path::PathBuf::from(r"C:\Windows\Fonts"),
                        |root| std::path::PathBuf::from(root).join("Fonts"),
                    );
                let jp = [
                    (fonts_dir.join("YuGothR.ttc"), 0),
                    (fonts_dir.join("YuGothM.ttc"), 0),
                    (fonts_dir.join("meiryo.ttc"), 0),
                    (fonts_dir.join("msgothic.ttc"), 0),
                ];
                if let Some(f) = load_first_fallback_font(&jp, 1.0) {
                    out.push(("sys_cjk_jp".to_owned(), f));
                }
                let sc = [
                    (fonts_dir.join("msyh.ttc"), 0),
                    (fonts_dir.join("simsun.ttc"), 0),
                    (fonts_dir.join("msjh.ttc"), 0),
                ];
                if let Some(f) = load_first_fallback_font(&sc, 1.0) {
                    out.push(("sys_cjk_sc".to_owned(), f));
                }
                let kr = [
                    (fonts_dir.join("malgun.ttf"), 0),
                    (fonts_dir.join("gulim.ttc"), 0),
                ];
                if let Some(f) = load_first_fallback_font(&kr, 1.0) {
                    out.push(("sys_cjk_kr".to_owned(), f));
                }
                let emoji = [
                    (fonts_dir.join("seguiemj.ttf"), 0),
                    (fonts_dir.join("seguisym.ttf"), 0),
                ];
                if let Some(f) = load_first_fallback_font(&emoji, 0.85) {
                    out.push(("sys_emoji".to_owned(), f));
                }
            }

            #[cfg(target_os = "macos")]
            {
                let jp = [
                    (
                        std::path::PathBuf::from("/System/Library/Fonts/Hiragino Sans GB.ttc"),
                        0,
                    ),
                    (
                        std::path::PathBuf::from("/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc"),
                        0,
                    ),
                    (
                        std::path::PathBuf::from("/System/Library/Fonts/PingFang.ttc"),
                        0,
                    ),
                ];
                if let Some(f) = load_first_fallback_font(&jp, 1.0) {
                    out.push(("sys_cjk_jp".to_owned(), f));
                }
                let kr = [(
                    std::path::PathBuf::from("/System/Library/Fonts/AppleSDGothicNeo.ttc"),
                    0,
                )];
                if let Some(f) = load_first_fallback_font(&kr, 1.0) {
                    out.push(("sys_cjk_kr".to_owned(), f));
                }
                let sym = [(
                    std::path::PathBuf::from("/System/Library/Fonts/Apple Symbols.ttf"),
                    0,
                )];
                if let Some(f) = load_first_fallback_font(&sym, 1.0) {
                    out.push(("sys_apple_symbols".to_owned(), f));
                }
            }

            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            {
                let cjk = [
                    (
                        std::path::PathBuf::from(
                            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                        ),
                        0,
                    ),
                    (
                        std::path::PathBuf::from(
                            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                        ),
                        0,
                    ),
                    (
                        std::path::PathBuf::from(
                            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
                        ),
                        0,
                    ),
                    (
                        std::path::PathBuf::from("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc"),
                        0,
                    ),
                    (
                        std::path::PathBuf::from(
                            "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
                        ),
                        0,
                    ),
                ];
                if let Some(f) = load_first_fallback_font(&cjk, 1.0) {
                    out.push(("sys_cjk_jp".to_owned(), f));
                }
                let emoji = [
                    (
                        std::path::PathBuf::from(
                            "/usr/share/fonts/truetype/ancient-scripts/Symbola_hint.ttf",
                        ),
                        0,
                    ),
                    (
                        std::path::PathBuf::from(
                            "/usr/share/fonts/truetype/ancient-scripts/Symbola.ttf",
                        ),
                        0,
                    ),
                ];
                if let Some(f) = load_first_fallback_font(&emoji, 0.85) {
                    out.push(("sys_emoji".to_owned(), f));
                }
            }

            out
        })
        .as_slice()
}

fn append_system_unicode_fallbacks(fonts: &mut FontDefinitions) {
    let fallbacks = system_unicode_fallback_fonts();
    if fallbacks.is_empty() {
        return;
    }
    for (name, data) in fallbacks {
        fonts.font_data.insert(name.clone(), Arc::clone(data));
    }
    for family in [
        FontFamily::Proportional,
        ui_medium_family(),
        FontFamily::Monospace,
    ] {
        if let Some(list) = fonts.families.get_mut(&family) {
            for (name, _) in fallbacks {
                if !list.iter().any(|existing| existing == name) {
                    list.push(name.clone());
                }
            }
        }
    }
}

/// Builds `FontDefinitions` for the app, optionally overriding the primary `Monospace` code font
/// with an installed system monospace family while preserving embedded symbols/emoji and OS
/// CJK/Unicode fallback chains. Returns `(definitions, used_custom_font)`.
pub(crate) fn build_app_font_definitions(editor_font_family: &str) -> (FontDefinitions, bool) {
    let mut fonts = embedded_font_definitions();
    let trimmed = editor_font_family.trim();
    let used_custom = if trimmed.is_empty() {
        false
    } else if let Some(data) = load_system_mono_font_data(trimmed) {
        fonts
            .font_data
            .insert("user_editor_mono".to_owned(), Arc::new(data));
        fonts.families.insert(
            FontFamily::Monospace,
            vec![
                "user_editor_mono".to_owned(),
                "ibm_plex_mono".to_owned(),
                "noto_sans_symbols_2".to_owned(),
                "noto_emoji".to_owned(),
            ],
        );
        true
    } else {
        false
    };
    append_system_unicode_fallbacks(&mut fonts);
    (fonts, used_custom)
}

/// Synchronizes `egui`'s active font stack with `editor_font_family`, caching the applied key
/// on `ctx` so unchanged frames are an O(1) no-op and changes apply live without restart.
pub(crate) fn sync_app_fonts(ctx: &egui::Context, editor_font_family: &str) {
    let trimmed = editor_font_family.trim();
    let font_key_id = egui::Id::new("textcrag_editor_font_key");
    if ctx.data(|d| d.get_temp::<String>(font_key_id).as_deref() == Some(trimmed)) {
        return;
    }
    let (fonts, _) = build_app_font_definitions(trimmed);
    ctx.set_fonts(fonts);
    ctx.data_mut(|d| d.insert_temp(font_key_id, trimmed.to_owned()));
}

#[cfg(test)]
pub(crate) fn test_egui_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    sync_app_fonts(&ctx, "");
    ctx
}

/// Installs the embedded `IBM Plex Sans` + `IBM Plex Mono` + Noto font stack along with cached
/// OS CJK and modern emoji fallback fonts into `egui`.
pub(crate) fn install_app_fonts(ctx: &egui::Context) {
    sync_app_fonts(ctx, "");
}

/// Applies `TextCrag` Inverted-L chrome styling, `HiDPI` `UiMetrics` typography,
/// and theme palette colors globally (Basalt Monolith, Graphite Slate, Limestone Light, High Contrast).
pub(crate) fn apply_app_theme(ctx: &egui::Context, cfg: &AppConfig) -> ThemePalette {
    sync_app_fonts(ctx, &cfg.editor_font_family);
    let pal = ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);
    let egui_theme = if pal.is_light {
        egui::Theme::Light
    } else {
        egui::Theme::Dark
    };
    let theme_pref = egui::ThemePreference::from(egui_theme);
    let style_key: (u8, u32) = (cfg.theme as u8, (cfg.ui_font_size * 10.0).round() as u32);
    let key_id = egui::Id::new("textcrag_theme_style_key");
    if ctx.options(|opt| opt.theme_preference == theme_pref)
        && ctx.data(|d| d.get_temp::<(u8, u32)>(key_id) == Some(style_key))
    {
        return pal;
    }
    ctx.set_theme(egui_theme);
    let mut style: Style = (*ctx.style()).clone();

    style.text_styles = [
        (TextStyle::Heading, font_ui_medium(pal.m.font_lg)),
        (TextStyle::Body, FontId::proportional(pal.m.font_md)),
        (TextStyle::Button, FontId::proportional(pal.m.font_md)),
        (TextStyle::Small, FontId::proportional(pal.m.font_sm)),
        (
            TextStyle::Monospace,
            FontId::monospace((pal.m.font_md - 1.0).max(11.5)),
        ),
    ]
    .into();

    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(14);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.menu_margin = egui::Margin::symmetric(4, 6);
    style.spacing.menu_spacing = 4.0;
    style.spacing.indent = (18.0 * pal.m.scale).round();
    style.spacing.interact_size = egui::vec2(28.0, (pal.m.row_h - 2.0).max(24.0));
    // Dialogs & popups snap open instantaneously at 100% opacity (no ghosted fade-in)
    style.animation_time = 0.0;

    let mut vis = if cfg.theme == ThemeKind::LimestoneLight {
        Visuals::light()
    } else {
        Visuals::dark()
    };

    // Keep standard egui widgets (including 14x14 checkboxes) at 4px radius so checkboxes
    // stay crisp rounded-squares rather than circles; custom pills/cards use `control_radius` (6px).
    let ctrl_rad = CornerRadius::same(if pal.is_high_contrast { 3 } else { 4 });
    let pop_rad = CornerRadius::same(pal.popup_radius);
    let shadow = pal.popup_shadow();

    vis.panel_fill = pal.shell_bg;
    vis.window_fill = pal.popup_bg;
    vis.extreme_bg_color = pal.editor_bg;
    vis.faint_bg_color = pal.caret_row_bg;
    vis.window_corner_radius = pop_rad;
    vis.menu_corner_radius = CornerRadius::same((pal.control_radius + 2).min(pal.popup_radius));
    vis.window_stroke = Stroke::new(1.0_f32, pal.border_control);
    vis.window_shadow = shadow;
    vis.popup_shadow = shadow;
    vis.selection.bg_fill = pal.selection_bg;
    vis.selection.stroke = Stroke::new(1.0_f32, pal.tab_underline);
    vis.hyperlink_color = pal.text_accent;
    vis.override_text_color = Some(pal.text_primary);

    // Noninteractive separators / frames
    vis.widgets.noninteractive.bg_fill = pal.shell_bg;
    vis.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.border_hairline);
    vis.widgets.noninteractive.corner_radius = CornerRadius::same(0);
    vis.widgets.noninteractive.expansion = 0.0;

    // Hairline controls: subtle elevated fill & low-contrast translucent stroke
    vis.widgets.inactive.bg_fill = pal.surface_raised;
    vis.widgets.inactive.weak_bg_fill = pal.surface_raised;
    vis.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.border_control);
    vis.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    vis.widgets.inactive.corner_radius = ctrl_rad;
    vis.widgets.inactive.expansion = 0.0;

    // Crisp hover feedback (no outward expansion that clips against ScrollArea / child clip rects)
    vis.widgets.hovered.bg_fill = pal.stripe_hover;
    vis.widgets.hovered.weak_bg_fill = pal.stripe_hover;
    vis.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, pal.tab_underline);
    vis.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, pal.text_bright);
    vis.widgets.hovered.corner_radius = ctrl_rad;
    vis.widgets.hovered.expansion = 0.0;

    // Active / pressed state
    vis.widgets.active.bg_fill = pal.accent_soft;
    vis.widgets.active.weak_bg_fill = pal.accent_soft;
    vis.widgets.active.bg_stroke = Stroke::new(1.0_f32, pal.tab_underline);
    vis.widgets.active.fg_stroke = Stroke::new(
        1.0_f32,
        if pal.is_high_contrast {
            Color32::WHITE
        } else {
            pal.text_bright
        },
    );
    vis.widgets.active.corner_radius = ctrl_rad;
    vis.widgets.active.expansion = 0.0;

    // Open menu / combobox / active header highlight (quiet surface lift + accent border)
    vis.widgets.open.bg_fill = pal.header_focused;
    vis.widgets.open.weak_bg_fill = pal.tree_sel_focused;
    vis.widgets.open.bg_stroke = Stroke::new(1.0_f32, pal.tab_underline);
    vis.widgets.open.fg_stroke = Stroke::new(1.0_f32, pal.header_fg(true));
    vis.widgets.open.corner_radius = ctrl_rad;
    vis.widgets.open.expansion = 0.0;

    style.visuals = vis;
    let style = Arc::new(style);
    ctx.set_style_of(egui::Theme::Dark, Arc::clone(&style));
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.data_mut(|d| d.insert_temp(key_id, style_key));

    // Sync the native OS window frame / Windows titlebar only when the active theme changes,
    // avoiding redundant `SetTheme` / `SetWindowTheme` calls on DPI or UI font size changes.
    let theme_key = cfg.theme as u8;
    let native_theme_id = egui::Id::new("textcrag_native_theme_key");
    if ctx.data(|d| d.get_temp::<u8>(native_theme_id) != Some(theme_key)) {
        let sys_theme = if pal.is_light {
            egui::SystemTheme::Light
        } else {
            egui::SystemTheme::Dark
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(sys_theme));
        ctx.data_mut(|d| d.insert_temp(native_theme_id, theme_key));
    }
    pal
}

#[cfg(test)]
mod tests {
    use super::*;
    use crag_core::{ActionId, KeymapPreset, KeymapRegistry};
    use std::collections::HashMap;

    #[test]
    fn ui_medium_family_reuses_cached_arc_without_reallocating() {
        let a = ui_medium_family();
        let b = ui_medium_family();
        match (a, b) {
            (FontFamily::Name(na), FontFamily::Name(nb)) => {
                assert!(
                    Arc::ptr_eq(&na, &nb),
                    "ui_medium_family must reuse cached Arc"
                );
                assert_eq!(&*na, "ui_medium");
            }
            other => panic!("expected named ui_medium font family, got {other:?}"),
        }
    }

    #[test]
    fn ui_metrics_covers_11_to_24_without_dead_zone_and_matches_default_14() {
        let mut prev_md = 0.0_f32;
        for sz in 11..=24 {
            let m = UiMetrics::from_ui_font_size(sz as f32);
            assert_eq!(m.font_md, sz as f32);
            assert!(
                m.font_md > prev_md,
                "UiMetrics font_md must strictly increase across 11..=24"
            );
            prev_md = m.font_md;
        }
        let default_m = UiMetrics::from_ui_font_size(AppConfig::default().ui_font_size);
        assert_eq!(default_m.font_md, 14.0);
        assert!((default_m.scale - 1.0).abs() < f32::EPSILON);
        let max_m = UiMetrics::from_ui_font_size(24.0);
        assert_eq!(max_m.font_md, 24.0);
        assert!(max_m.scale > 1.7);
    }

    #[test]
    fn shortcut_keycaps_preserve_plus_and_split_multi_chords_macos_and_non_macos() {
        assert_eq!(format_shortcut_keycap_chords("+", false), vec![vec!["+"]]);
        assert_eq!(format_shortcut_keycap_chords("+", true), vec![vec!["+"]]);
        assert_eq!(
            format_shortcut_keycap_chords("Cmd+Shift++", true),
            vec![vec!["⌘", "⇧", "+"]]
        );
        assert_eq!(
            format_shortcut_keycap_chords("", false),
            Vec::<Vec<&str>>::new()
        );

        let overrides = HashMap::new();
        let std_mac =
            KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, true, &overrides);
        let std_win =
            KeymapRegistry::from_preset_for_platform(KeymapPreset::Standard, false, &overrides);

        // ZoomInUi: literal `+` preserved on both platforms
        assert_eq!(
            format_shortcut_keycap_chords(&std_mac.shortcut_label(ActionId::ZoomInUi), true),
            vec![vec!["⌥", "⌘", "+"]]
        );
        assert_eq!(
            format_shortcut_keycap_chords(&std_win.shortcut_label(ActionId::ZoomInUi), false),
            vec![vec!["Ctrl", "Alt", "+"]]
        );

        // ExpandRegion: literal `+` preserved on both platforms
        assert_eq!(
            format_shortcut_keycap_chords(&std_mac.shortcut_label(ActionId::ExpandRegion), true),
            vec![vec!["⌘", "+"]]
        );
        assert_eq!(
            format_shortcut_keycap_chords(&std_win.shortcut_label(ActionId::ExpandRegion), false),
            vec![vec!["Ctrl", "+"]]
        );

        // Redo: multi-chord `; ` split cleanly without fusing tokens
        assert_eq!(
            format_shortcut_keycap_chords(&std_mac.shortcut_label(ActionId::Redo), true),
            vec![vec!["⌘", "⇧", "Z"], vec!["⌘", "Y"]]
        );
        assert_eq!(
            format_shortcut_keycap_chords(&std_win.shortcut_label(ActionId::Redo), false),
            vec![vec!["Ctrl", "Y"], vec!["Ctrl", "Shift", "Z"]]
        );

        // ToggleProjectPanel: multi-chord `; ` split cleanly on both platforms
        assert_eq!(
            format_shortcut_keycap_chords(
                &std_mac.shortcut_label(ActionId::ToggleProjectPanel),
                true
            ),
            vec![vec!["⌘", "B"], vec!["⌘", "1"]]
        );
        assert_eq!(
            format_shortcut_keycap_chords(
                &std_win.shortcut_label(ActionId::ToggleProjectPanel),
                false
            ),
            vec![vec!["Ctrl", "B"], vec!["Alt", "1"]]
        );

        // NextTab: multi-chord on macOS, single chord on non-macOS
        assert_eq!(
            format_shortcut_keycap_chords(&std_mac.shortcut_label(ActionId::NextTab), true),
            vec![vec!["⌘", "⇧", "]"], vec!["⌘", "PageDown"]]
        );
        assert_eq!(
            format_shortcut_keycap_chords(&std_win.shortcut_label(ActionId::NextTab), false),
            vec![vec!["Ctrl", "PageDown"]]
        );

        // Verify measure_shortcut_keycaps_width matches paint_shortcut_keycaps span exactly
        let ctx = test_egui_ctx();
        let pal = ThemePalette::for_theme(ThemeKind::BasaltMonolith, 14.0);
        let samples = [
            std_mac.shortcut_label(ActionId::ZoomInUi),
            std_win.shortcut_label(ActionId::ExpandRegion),
            std_mac.shortcut_label(ActionId::Redo),
            std_win.shortcut_label(ActionId::ToggleProjectPanel),
            std_mac.shortcut_label(ActionId::NextTab),
        ];
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for sc in &samples {
                    let measured = measure_shortcut_keycaps_width(ui.painter(), sc, &pal);
                    assert!(measured > 0.0, "expected positive width for {sc}");
                    let right_x = 400.0;
                    let left_x = paint_shortcut_keycaps(
                        ui.painter(),
                        right_x,
                        20.0,
                        sc,
                        pal.text_muted,
                        &pal,
                    );
                    assert!(
                        ((right_x - left_x) - measured).abs() < 0.01,
                        "painted span ({}) must match measured width ({measured}) for {sc}",
                        right_x - left_x
                    );
                }
            });
        });
    }

    #[test]
    fn wcag_theme_contrast_tab_distinction_and_hc_radii_invariants() {
        for &theme in ThemeKind::all() {
            let pal = ThemePalette::for_theme(theme, 14.0);
            let min_primary = if pal.is_high_contrast { 7.0 } else { 4.5 };

            let norm_bg = pal.button_primary_bg;
            let norm_fg = ThemePalette::contrast_fg_on(norm_bg);
            let norm_cr = ThemePalette::contrast_ratio(norm_fg, norm_bg);
            assert!(
                norm_cr >= min_primary,
                "{theme:?} primary button normal contrast {norm_cr:.2} < {min_primary}"
            );

            let hover_bg = pal.button_primary_hover_bg();
            let hover_fg = ThemePalette::contrast_fg_on(hover_bg);
            let hover_cr = ThemePalette::contrast_ratio(hover_fg, hover_bg);
            assert!(
                hover_cr >= min_primary,
                "{theme:?} primary button hover contrast {hover_cr:.2} < {min_primary}"
            );

            assert_ne!(
                pal.tab_hover, pal.tab_active,
                "{theme:?} tab_hover must be visually distinct from tab_active"
            );

            let line_num_cr = ThemePalette::contrast_ratio(pal.line_num, pal.gutter_bg);
            assert!(
                line_num_cr >= 3.8,
                "{theme:?} line_num contrast {line_num_cr:.2} too low"
            );
        }

        let light = ThemePalette::for_theme(ThemeKind::LimestoneLight, 14.0);
        assert_ne!(light.tab_inactive, light.editor_bg);
        assert_eq!(light.tab_active, light.editor_bg);

        // Verify HighContrast menu_corner_radius never exceeds popup_radius
        let ctx = test_egui_ctx();
        let hc_cfg = AppConfig {
            theme: ThemeKind::HighContrast,
            ..Default::default()
        };
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let pal = apply_app_theme(ctx, &hc_cfg);
            let menu_r = ctx.style().visuals.menu_corner_radius;
            assert!(
                menu_r.nw <= pal.popup_radius
                    && menu_r.ne <= pal.popup_radius
                    && menu_r.sw <= pal.popup_radius
                    && menu_r.se <= pal.popup_radius,
                "HighContrast menu_corner_radius {menu_r:?} exceeds popup_radius {}",
                pal.popup_radius
            );
        });
    }

    #[test]
    fn dialog_button_respects_disabled_state_and_hc_hover_contrast() {
        let ctx = test_egui_ctx();
        let pal = ThemePalette::for_theme(ThemeKind::HighContrast, 14.0);
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 200.0));
        let mut btn_rect = Rect::NOTHING;

        // First frame: render enabled primary + disabled primary buttons
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    btn_rect = dialog_button(ui, "OK", true, &pal).rect;
                    ui.add_enabled_ui(false, |ui| {
                        let _ = dialog_button(ui, "Disabled", true, &pal);
                    });
                });
            },
        );
        // Hover over enabled primary button in HighContrast -> text must be dark on cyan fill
        let out_hover = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(btn_rect.center())],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = dialog_button(ui, "OK", true, &pal);
                    ui.add_enabled_ui(false, |ui| {
                        let _ = dialog_button(ui, "Disabled", true, &pal);
                    });
                });
            },
        );
        assert!(out.shapes.len() > 2);
        let ok_color = out_hover.shapes.iter().find_map(|cs| {
            fn walk(s: &egui::Shape, needle: &str) -> Option<Color32> {
                match s {
                    egui::Shape::Text(ts) if ts.galley.text() == needle => Some(ts.fallback_color),
                    egui::Shape::Vec(v) => v.iter().find_map(|c| walk(c, needle)),
                    _ => None,
                }
            }
            walk(&cs.shape, "OK")
        });
        assert_eq!(
            ok_color,
            Some(Color32::BLACK),
            "HighContrast primary hover must render dark text on bright cyan fill"
        );
        let disabled_color = out_hover.shapes.iter().find_map(|cs| {
            fn walk(s: &egui::Shape, needle: &str) -> Option<Color32> {
                match s {
                    egui::Shape::Text(ts) if ts.galley.text() == needle => Some(ts.fallback_color),
                    egui::Shape::Vec(v) => v.iter().find_map(|c| walk(c, needle)),
                    _ => None,
                }
            }
            walk(&cs.shape, "Disabled")
        });
        assert_ne!(
            disabled_color,
            Some(Color32::WHITE),
            "Disabled dialog_button must not render full-brightness primary text"
        );
        assert_ne!(
            disabled_color,
            Some(Color32::BLACK),
            "Disabled dialog_button must not render active inverted text"
        );
        assert!(
            disabled_color.is_some_and(|c| c.r() < 200 && c.g() < 200 && c.b() < 200),
            "Disabled dialog_button must render muted text, got {disabled_color:?}"
        );
    }

    #[test]
    fn exhaustive_wcag_aa_and_high_contrast_aaa_token_pairs() {
        for &theme in ThemeKind::all() {
            let pal = ThemePalette::for_theme(theme, 14.0);
            let min_req = if pal.is_high_contrast { 7.0 } else { 4.5 };

            let painted_surfaces: [(&str, Color32); 6] = [
                ("panel_bg", pal.panel_bg),
                ("chrome_bg", pal.chrome_bg),
                ("editor_bg", pal.editor_bg),
                ("popup_bg", pal.popup_bg),
                ("chip_bg", pal.chip_bg),
                ("stripe_hover", pal.stripe_hover),
            ];
            let semantic_fgs: [(&str, Color32); 9] = [
                ("text_primary", pal.text_primary),
                ("text_accent", pal.text_accent),
                ("vcs_added", pal.vcs_added),
                ("vcs_modified", pal.vcs_modified),
                ("vcs_deleted", pal.vcs_deleted),
                ("vcs_conflict", pal.vcs_conflict),
                ("error_color", pal.error_color),
                ("warn_color", pal.warn_color),
                ("ok_green", pal.ok_green),
            ];
            for (fg_name, fg) in semantic_fgs {
                for (bg_name, bg) in painted_surfaces {
                    let cr = ThemePalette::contrast_ratio(fg, bg);
                    assert!(
                        cr >= min_req,
                        "{theme:?}: {fg_name} on {bg_name} contrast {cr:.2} < {min_req:.1}"
                    );
                }
                let row_sel_fg = pal.row_fg(true, true, fg);
                let sel_cr = ThemePalette::contrast_ratio(row_sel_fg, pal.tree_sel_focused);
                assert!(
                    sel_cr >= min_req,
                    "{theme:?}: row_fg({fg_name}) on tree_sel_focused contrast {sel_cr:.2} < {min_req:.1}"
                );
                let row_unfocused_fg = pal.row_fg(true, false, fg);
                let unfoc_cr =
                    ThemePalette::contrast_ratio(row_unfocused_fg, pal.tree_sel_unfocused);
                assert!(
                    unfoc_cr >= min_req,
                    "{theme:?}: row_fg({fg_name}, unfocused) on tree_sel_unfocused contrast {unfoc_cr:.2} < {min_req:.1}"
                );
            }

            for (bg_name, bg) in [
                ("panel_bg", pal.panel_bg),
                ("chrome_bg", pal.chrome_bg),
                ("editor_bg", pal.editor_bg),
                ("popup_bg", pal.popup_bg),
                ("chip_bg", pal.chip_bg),
                ("stripe_hover", pal.stripe_hover),
                ("tree_sel_unfocused", pal.tree_sel_unfocused),
            ] {
                let cr = ThemePalette::contrast_ratio(pal.text_muted, bg);
                assert!(
                    cr >= min_req,
                    "{theme:?}: text_muted on {bg_name} contrast {cr:.2} < {min_req:.1}"
                );
            }

            // Popup header title & hint (`paint_popup_header`)
            let popup_hdr_bg = if pal.is_high_contrast {
                pal.header_focused
            } else {
                pal.popup_bg
            };
            let popup_hdr_hint = if pal.is_high_contrast {
                pal.row_muted_fg(true, true)
            } else {
                pal.text_muted
            };
            let hdr_title_cr = ThemePalette::contrast_ratio(pal.header_fg(true), popup_hdr_bg);
            assert!(
                hdr_title_cr >= min_req,
                "{theme:?}: popup header title contrast {hdr_title_cr:.2} < {min_req:.1}"
            );
            let hdr_hint_cr = ThemePalette::contrast_ratio(popup_hdr_hint, popup_hdr_bg);
            assert!(
                hdr_hint_cr >= min_req,
                "{theme:?}: popup header hint contrast {hdr_hint_cr:.2} < {min_req:.1}"
            );

            // High Contrast vcs_ignored on panel_bg / stripe_hover / tree_sel_unfocused,
            // Keymap rebind "(none)" label on header_focused, and 3-way merge Ignore button fill.
            if pal.is_high_contrast {
                for (bg_name, bg, fg) in [
                    ("panel_bg", pal.panel_bg, pal.vcs_ignored),
                    ("stripe_hover", pal.stripe_hover, pal.vcs_ignored),
                    (
                        "tree_sel_unfocused",
                        pal.tree_sel_unfocused,
                        pal.row_fg(true, false, pal.vcs_ignored),
                    ),
                ] {
                    let ignored_cr = ThemePalette::contrast_ratio(fg, bg);
                    assert!(
                        ignored_cr >= min_req,
                        "{theme:?}: vcs_ignored on {bg_name} contrast {ignored_cr:.2} < {min_req:.1}"
                    );
                }
                let rebind_none_cr =
                    ThemePalette::contrast_ratio(pal.row_muted_fg(true, true), pal.header_focused);
                assert!(
                    rebind_none_cr >= min_req,
                    "{theme:?}: keymap rebind (none) on header_focused contrast {rebind_none_cr:.2} < {min_req:.1}"
                );
                let ign_btn_fg = ThemePalette::contrast_fg_on(pal.surface_raised);
                let ign_btn_cr = ThemePalette::contrast_ratio(ign_btn_fg, pal.surface_raised);
                assert!(
                    ign_btn_cr >= min_req,
                    "{theme:?}: contrast_fg_on(surface_raised) contrast {ign_btn_cr:.2} < {min_req:.1}"
                );
            }

            // Quick Filter no-match chip (`QuickFilterState::paint_chip`), multi-chord keycap
            // separator on selected SearchAll rows, hyperlinks on popup_bg, and composited editor
            // highlight fills (`search_active_bg`, `diff_inline_add`, `diff_inline_mod`).
            let qf_no_match_bg = if pal.is_high_contrast {
                pal.popup_bg
            } else {
                pal.header_focused
            };
            let qf_cr = ThemePalette::contrast_ratio(pal.error_color, qf_no_match_bg);
            assert!(
                qf_cr >= min_req,
                "{theme:?}: QuickFilter no-match chip contrast {qf_cr:.2} < {min_req:.1}"
            );
            let sep_sel_cr =
                ThemePalette::contrast_ratio(pal.row_muted_fg(true, true), pal.tree_sel_focused);
            assert!(
                sep_sel_cr >= min_req,
                "{theme:?}: multi-chord separator on tree_sel_focused contrast {sep_sel_cr:.2} < {min_req:.1}"
            );
            let link_cr = ThemePalette::contrast_ratio(pal.text_accent, pal.popup_bg);
            assert!(
                link_cr >= min_req,
                "{theme:?}: hyperlink text_accent on popup_bg contrast {link_cr:.2} < {min_req:.1}"
            );

            // `Color32` stores premultiplied sRGB channels blended via `GL_ONE, GL_ONE_MINUS_SRC_ALPHA`
            // (`bg.blend(fg)`), matching `egui_glow` pixel output exactly.
            let max_rgb_delta = |a: Color32, b: Color32| -> u8 {
                a.r()
                    .abs_diff(b.r())
                    .max(a.g().abs_diff(b.g()))
                    .max(a.b().abs_diff(b.b()))
            };
            let add_line_bg = pal.editor_bg.blend(pal.diff_add_bg);
            let mod_line_bg = pal.editor_bg.blend(pal.diff_mod_bg);
            let del_line_bg = pal.editor_bg.blend(pal.diff_del_bg);
            let conflict_line_bg = pal.editor_bg.blend(pal.diff_conflict_bg);
            for (name, bg) in [
                ("diff_add_bg", add_line_bg),
                ("diff_mod_bg", mod_line_bg),
                ("diff_del_bg", del_line_bg),
                ("diff_conflict_bg", conflict_line_bg),
            ] {
                let delta = max_rgb_delta(bg, pal.editor_bg);
                assert!(
                    delta >= 18,
                    "{theme:?}: blended {name} ({bg:?}) is too close to editor_bg ({:?}) (max delta {delta} < 18)",
                    pal.editor_bg
                );
            }
            for (name, inline_bg, line_bg) in [
                (
                    "diff_inline_add",
                    add_line_bg.blend(pal.diff_inline_add),
                    add_line_bg,
                ),
                (
                    "diff_inline_mod",
                    mod_line_bg.blend(pal.diff_inline_mod),
                    mod_line_bg,
                ),
            ] {
                let delta = max_rgb_delta(inline_bg, line_bg);
                assert!(
                    delta >= 14,
                    "{theme:?}: blended {name} ({inline_bg:?}) is too close to line bg ({line_bg:?}) (max delta {delta} < 14)"
                );
            }
            for (hl_name, hl_bg) in [
                (
                    "search_active_bg",
                    pal.editor_bg.blend(pal.search_active_bg),
                ),
                ("search_match_bg", pal.editor_bg.blend(pal.search_match_bg)),
                (
                    "diff_inline_add_over_editor",
                    pal.editor_bg.blend(pal.diff_inline_add),
                ),
                (
                    "diff_inline_add_over_line",
                    add_line_bg.blend(pal.diff_inline_add),
                ),
                (
                    "diff_inline_mod_over_editor",
                    pal.editor_bg.blend(pal.diff_inline_mod),
                ),
                (
                    "diff_inline_mod_over_line",
                    mod_line_bg.blend(pal.diff_inline_mod),
                ),
            ] {
                let cr = ThemePalette::contrast_ratio(pal.text_primary, hl_bg);
                assert!(
                    cr >= min_req,
                    "{theme:?}: text_primary over {hl_name} ({hl_bg:?}) contrast {cr:.2} < {min_req:.1}"
                );
            }

            let contrast_bg_tokens: [(&str, Color32); 6] = [
                ("tree_sel_focused", pal.tree_sel_focused),
                ("button_primary_bg", pal.button_primary_bg),
                ("button_primary_hover_bg", pal.button_primary_hover_bg()),
                ("ok_green", pal.ok_green),
                ("vcs_added", pal.vcs_added),
                ("error_color", pal.error_color),
            ];
            for (bg_name, bg) in contrast_bg_tokens {
                let fg = ThemePalette::contrast_fg_on(bg);
                let cr = ThemePalette::contrast_ratio(fg, bg);
                assert!(
                    cr >= min_req,
                    "{theme:?}: contrast_fg_on({bg_name}) contrast {cr:.2} < {min_req:.1}"
                );
            }

            let muted_on_sel =
                ThemePalette::contrast_ratio(pal.row_muted_fg(true, true), pal.tree_sel_focused);
            assert!(
                muted_on_sel >= min_req,
                "{theme:?}: row_muted_fg on tree_sel_focused contrast {muted_on_sel:.2} < {min_req:.1}"
            );
        }
    }

    #[test]
    fn keep_popups_above_modal_breaks_same_frame_move_to_top_ties_without_raising_unrelated() {
        let ctx = test_egui_ctx();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0));
        let modal_id = egui::Id::new("test_z_modal");
        let popup_id = egui::Id::new("test_z_combo_popup");
        let submenu_id = egui::Id::new("test_z_explicit_submenu");
        let unrelated_id = egui::Id::new("test_z_unrelated_fg");

        let mut modal_layer = egui::LayerId::new(egui::Order::Foreground, modal_id);
        let mut popup_layer = egui::LayerId::new(egui::Order::Foreground, popup_id);
        let mut submenu_layer = egui::LayerId::new(egui::Order::Foreground, submenu_id);
        let mut unrelated_layer = egui::LayerId::new(egui::Order::Foreground, unrelated_id);

        // Frame 1: register all four Foreground layers and force modal_layer onto the top
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                ctx.memory_mut(|m| m.open_popup(popup_id));
                unrelated_layer = egui::Area::new(unrelated_id)
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .fixed_pos(Pos2::new(10.0, 10.0))
                    .show(ctx, |ui| ui.label("unrelated"))
                    .response
                    .layer_id;
                popup_layer = egui::Area::new(popup_id)
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .fixed_pos(Pos2::new(60.0, 60.0))
                    .show(ctx, |ui| ui.label("combo popup"))
                    .response
                    .layer_id;
                submenu_layer = egui::Area::new(submenu_id)
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .fixed_pos(Pos2::new(90.0, 90.0))
                    .show(ctx, |ui| ui.label("submenu"))
                    .response
                    .layer_id;
                modal_layer = egui::Area::new(modal_id)
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .fixed_pos(Pos2::new(40.0, 40.0))
                    .show(ctx, |ui| ui.label("modal"))
                    .response
                    .layer_id;
                ctx.move_to_top(modal_layer);
            },
        );

        // Frame 2: simulate same-frame move_to_top tie (modal was already on top, and both
        // modal and popup call move_to_top on the same frame). set_sublayer must still place
        // both the open ComboBox popup and explicit submenu strictly above modal_layer while
        // leaving unrelated_layer strictly below modal_layer.
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                ctx.memory_mut(|m| m.open_popup(popup_id));
                let _ = egui::Area::new(unrelated_id)
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .fixed_pos(Pos2::new(40.0, 40.0))
                    .show(ctx, |ui| ui.label("unrelated"));
                let _ = egui::Area::new(popup_id)
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .fixed_pos(Pos2::new(40.0, 40.0))
                    .show(ctx, |ui| ui.label("combo popup"));
                let _ = egui::Area::new(submenu_id)
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .fixed_pos(Pos2::new(40.0, 40.0))
                    .show(ctx, |ui| ui.label("submenu"));
                let _ = egui::Area::new(modal_id)
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .fixed_pos(Pos2::new(40.0, 40.0))
                    .show(ctx, |ui| ui.label("modal"));

                ctx.move_to_top(modal_layer);
                ctx.move_to_top(popup_layer);
                keep_popups_above_modal(ctx, modal_layer, Some(submenu_layer));
            },
        );

        let shape_index_of = |needle: &str| -> usize {
            fn contains_text(shape: &egui::Shape, needle: &str) -> bool {
                match shape {
                    egui::Shape::Text(ts) => ts.galley.text() == needle,
                    egui::Shape::Vec(v) => v.iter().any(|c| contains_text(c, needle)),
                    _ => false,
                }
            }
            out.shapes
                .iter()
                .position(|cs| contains_text(&cs.shape, needle))
                .unwrap_or_else(|| panic!("label '{needle}' missing from rendered shapes"))
        };
        let modal_idx = shape_index_of("modal");
        let popup_idx = shape_index_of("combo popup");
        let submenu_idx = shape_index_of("submenu");
        let unrelated_idx = shape_index_of("unrelated");

        assert!(
            popup_idx > modal_idx,
            "open ComboBox popup ({popup_idx}) must paint strictly above modal ({modal_idx}) despite same-frame move_to_top tie"
        );
        assert!(
            submenu_idx > modal_idx,
            "explicit submenu ({submenu_idx}) must paint strictly above modal ({modal_idx})"
        );
        assert!(
            unrelated_idx < modal_idx,
            "unrelated Foreground layer ({unrelated_idx}) must NOT be raised above modal ({modal_idx})"
        );
        let top_hit = ctx.layer_id_at(Pos2::new(48.0, 48.0));
        assert!(
            top_hit == Some(popup_layer) || top_hit == Some(submenu_layer),
            "hit-testing overlapping point must land on popup/submenu above modal, got {top_hit:?}"
        );
    }
}
