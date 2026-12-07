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
    FontFamily::Name(Arc::from("ui_medium"))
}

/// Returns a Medium-weight proportional UI [`FontId`] at `size`.
pub(crate) fn font_ui_medium(size: f32) -> FontId {
    FontId::new(size, ui_medium_family())
}

/// Scaled layout and typography metrics driven by `AppConfig::ui_font_size` (default `15.0`),
/// producing a crisp ~14px modern UI chrome scale that adapts cleanly to 4K/HiDPI screens.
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
        let md = (ui_font_size - 1.0).clamp(11.0, 24.0).round();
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
                line_num: Color32::from_rgb(0x66, 0x6D, 0x75),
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
                text_muted: Color32::from_rgb(0x8C, 0x90, 0x96),
                text_accent: Color32::from_rgb(0x62, 0xB6, 0xB4),
                vcs_added: Color32::from_rgb(0x5B, 0xA8, 0x70),
                vcs_modified: Color32::from_rgb(0x74, 0xA9, 0xCF),
                vcs_deleted: Color32::from_rgb(0x8A, 0x8A, 0x8A),
                vcs_conflict: Color32::from_rgb(0xE8, 0x68, 0x68),
                vcs_ignored: Color32::from_rgb(0x80, 0x80, 0x80),
                diff_add_bg: Color32::from_rgba_unmultiplied(0x29, 0x44, 0x36, 175),
                diff_mod_bg: Color32::from_rgba_unmultiplied(0x2B, 0x3C, 0x55, 175),
                diff_del_bg: Color32::from_rgba_unmultiplied(0x58, 0x28, 0x2C, 185),
                diff_conflict_bg: Color32::from_rgba_unmultiplied(0x5E, 0x2B, 0x2B, 190),
                diff_inline_add: Color32::from_rgba_unmultiplied(0x44, 0x71, 0x52, 220),
                diff_inline_mod: Color32::from_rgba_unmultiplied(0x38, 0x55, 0x70, 220),
                error_color: Color32::from_rgb(0xD4, 0x4E, 0x4E),
                warn_color: Color32::from_rgb(0xCE, 0x9B, 0x2C),
                ok_green: Color32::from_rgb(0x52, 0xAD, 0x6E),
                folder_color: Color32::from_rgb(0x8F, 0x94, 0x9B),
                button_bg: Color32::from_rgb(0x2B, 0x2F, 0x36),
                button_primary_bg: Color32::from_rgb(0x2F, 0x66, 0x68),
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
                tab_hover: Color32::from_rgb(0x18, 0x1A, 0x20),
                tab_active: Color32::from_rgb(0x18, 0x1A, 0x20),
                tab_underline: Color32::from_rgb(0x5B, 0x9C, 0xF6),
                accent_soft: Color32::from_rgb(0x1A, 0x29, 0x42),
                accent_border: Color32::from_rgb(0x34, 0x57, 0x8A),
                chip_bg: Color32::from_rgb(0x16, 0x18, 0x1E),
                chip_border: Color32::from_rgb(0x26, 0x29, 0x32),
                editor_bg: Color32::from_rgb(0x11, 0x12, 0x16),
                caret_row_bg: Color32::from_rgb(0x17, 0x19, 0x1F),
                gutter_bg: Color32::from_rgb(0x11, 0x12, 0x16),
                gutter_border: Color32::from_rgb(0x1B, 0x1D, 0x23),
                line_num: Color32::from_rgb(0x4F, 0x53, 0x5E),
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
                text_muted: Color32::from_rgb(0x7C, 0x80, 0x8B),
                text_accent: Color32::from_rgb(0x5B, 0x9C, 0xF6),
                vcs_added: Color32::from_rgb(0x56, 0xB8, 0x70),
                vcs_modified: Color32::from_rgb(0x5B, 0x9C, 0xF6),
                vcs_deleted: Color32::from_rgb(0x7C, 0x80, 0x8B),
                vcs_conflict: Color32::from_rgb(0xFF, 0x6E, 0x6B),
                vcs_ignored: Color32::from_rgb(0x5B, 0x5F, 0x69),
                diff_add_bg: Color32::from_rgba_unmultiplied(0x1A, 0x39, 0x27, 185),
                diff_mod_bg: Color32::from_rgba_unmultiplied(0x1B, 0x30, 0x4B, 185),
                diff_del_bg: Color32::from_rgba_unmultiplied(0x4E, 0x1F, 0x25, 195),
                diff_conflict_bg: Color32::from_rgba_unmultiplied(0x56, 0x22, 0x26, 195),
                diff_inline_add: Color32::from_rgba_unmultiplied(0x2A, 0x63, 0x40, 225),
                diff_inline_mod: Color32::from_rgba_unmultiplied(0x28, 0x4D, 0x76, 225),
                error_color: Color32::from_rgb(0xE0, 0x52, 0x52),
                warn_color: Color32::from_rgb(0xDD, 0xA8, 0x3B),
                ok_green: Color32::from_rgb(0x56, 0xB8, 0x70),
                folder_color: Color32::from_rgb(0x7A, 0x7F, 0x8A),
                button_bg: Color32::from_rgb(0x1C, 0x1E, 0x24),
                button_primary_bg: Color32::from_rgb(0x2B, 0x62, 0xB8),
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
                tab_inactive: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                tab_hover: Color32::from_rgb(0xF4, 0xF5, 0xF8),
                tab_active: Color32::from_rgb(0xF6, 0xF7, 0xFA),
                tab_underline: Color32::from_rgb(0x25, 0x63, 0xEB),
                accent_soft: Color32::from_rgb(0xEB, 0xF2, 0xFE),
                accent_border: Color32::from_rgb(0x93, 0xB8, 0xF8),
                chip_bg: Color32::from_rgb(0xEE, 0xF0, 0xF4),
                chip_border: Color32::from_rgb(0xDC, 0xE0, 0xE7),
                editor_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                caret_row_bg: Color32::from_rgb(0xF5, 0xF7, 0xFB),
                gutter_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                gutter_border: Color32::from_rgb(0xEB, 0xED, 0xF1),
                line_num: Color32::from_rgb(0x9C, 0xA3, 0xAF),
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
                text_muted: Color32::from_rgb(0x66, 0x6C, 0x7A),
                text_accent: Color32::from_rgb(0x25, 0x63, 0xEB),
                vcs_added: Color32::from_rgb(0x15, 0x80, 0x3D),
                vcs_modified: Color32::from_rgb(0x1D, 0x4E, 0xD8),
                vcs_deleted: Color32::from_rgb(0x6B, 0x72, 0x80),
                vcs_conflict: Color32::from_rgb(0xDC, 0x26, 0x26),
                vcs_ignored: Color32::from_rgb(0x8A, 0x90, 0x99),
                diff_add_bg: Color32::from_rgba_unmultiplied(0xBE, 0xE6, 0xBE, 155),
                diff_mod_bg: Color32::from_rgba_unmultiplied(0xC2, 0xD8, 0xF2, 155),
                diff_del_bg: Color32::from_rgba_unmultiplied(0xF6, 0xC6, 0xCB, 180),
                diff_conflict_bg: Color32::from_rgba_unmultiplied(0xF5, 0xB7, 0xB1, 180),
                diff_inline_add: Color32::from_rgba_unmultiplied(0x8E, 0xD0, 0x8E, 210),
                diff_inline_mod: Color32::from_rgba_unmultiplied(0x9C, 0xC2, 0xEC, 210),
                error_color: Color32::from_rgb(0xDC, 0x26, 0x26),
                warn_color: Color32::from_rgb(0xB4, 0x53, 0x09),
                ok_green: Color32::from_rgb(0x15, 0x80, 0x3D),
                folder_color: Color32::from_rgb(0x6B, 0x72, 0x80),
                button_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                button_primary_bg: Color32::from_rgb(0x25, 0x63, 0xEB),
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
                tree_sel_focused: Color32::from_rgb(0x00, 0x55, 0xCC),
                tree_sel_unfocused: Color32::from_rgb(0x33, 0x33, 0x33),
                caret_color: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                match_brace_bg: Color32::from_rgb(0x00, 0x66, 0x44),
                search_match_bg: Color32::from_rgb(0x66, 0x55, 0x00),
                search_active_bg: Color32::from_rgb(0x00, 0x77, 0x22),
                ident_usage_bg: Color32::from_rgb(0x22, 0x33, 0x22),
                indent_guide: Color32::from_rgb(0x44, 0x44, 0x44),
                indent_guide_active: Color32::from_rgb(0xAA, 0xAA, 0xAA),
                text_primary: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                text_bright: Color32::WHITE,
                text_muted: Color32::from_rgb(0xC0, 0xC0, 0xC0),
                text_accent: Color32::from_rgb(0x1A, 0xEB, 0xFF),
                vcs_added: Color32::from_rgb(0x54, 0xFF, 0x78),
                vcs_modified: Color32::from_rgb(0x55, 0xCC, 0xFF),
                vcs_deleted: Color32::from_rgb(0xC0, 0xC0, 0xC0),
                vcs_conflict: Color32::from_rgb(0xFF, 0x55, 0x55),
                vcs_ignored: Color32::from_rgb(0x88, 0x88, 0x88),
                diff_add_bg: Color32::from_rgba_unmultiplied(0x00, 0x66, 0x22, 180),
                diff_mod_bg: Color32::from_rgba_unmultiplied(0x00, 0x44, 0x88, 180),
                diff_del_bg: Color32::from_rgba_unmultiplied(0x88, 0x11, 0x22, 200),
                diff_conflict_bg: Color32::from_rgba_unmultiplied(0x88, 0x00, 0x00, 200),
                diff_inline_add: Color32::from_rgba_unmultiplied(0x00, 0x99, 0x33, 220),
                diff_inline_mod: Color32::from_rgba_unmultiplied(0x00, 0x66, 0xCC, 220),
                error_color: Color32::from_rgb(0xFF, 0x44, 0x44),
                warn_color: Color32::from_rgb(0xFF, 0xEE, 0x33),
                ok_green: Color32::from_rgb(0x44, 0xFF, 0x66),
                folder_color: Color32::from_rgb(0xFF, 0xCC, 0x44),
                button_bg: Color32::from_rgb(0x18, 0x18, 0x18),
                button_primary_bg: Color32::from_rgb(0x00, 0x55, 0xAA),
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
        if is_sel && focused {
            if self.is_high_contrast {
                Color32::WHITE
            } else if base == self.text_primary {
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

    pub(crate) fn contrast_fg_on(bg: Color32) -> Color32 {
        let lum = (299u32 * bg.r() as u32 + 587u32 * bg.g() as u32 + 114u32 * bg.b() as u32) / 1000;
        if lum > 160 {
            Color32::from_rgb(0x14, 0x14, 0x14)
        } else {
            Color32::WHITE
        }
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

/// Paints a non-interactive translucent backdrop scrim on `Order::Middle` behind floating
/// `Order::Foreground` modals and the Command Palette without creating stateful `Area` layers.
pub(crate) fn paint_modal_scrim(ctx: &egui::Context, id_salt: &str, pal: &ThemePalette) {
    let screen = ctx.screen_rect();
    let layer = egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new(("textcrag_scrim", id_salt)),
    );
    ctx.layer_painter(layer)
        .rect_filled(screen, 0.0, pal.scrim_bg);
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

/// Measures the total horizontal pixel width required by [`paint_shortcut_keycaps`].
pub(crate) fn measure_shortcut_keycaps_width(
    painter: &egui::Painter,
    shortcut: &str,
    pal: &ThemePalette,
) -> f32 {
    let parts: Vec<&str> = shortcut.split('+').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return 0.0;
    }
    let font = FontId::monospace((pal.m.font_xs - 0.5).max(10.5));
    let is_macos = cfg!(target_os = "macos");
    let gap = 4.0_f32;
    let pad_x = 6.0_f32;
    let mut total = 0.0_f32;
    for (idx, part) in parts.iter().enumerate() {
        let label = display_keycap_token(part, is_macos);
        let g = painter.layout_no_wrap(label.to_string(), font.clone(), pal.text_muted);
        total += (g.size().x + pad_x * 2.0).max(20.0);
        if idx + 1 < parts.len() {
            total += gap;
        }
    }
    total
}

/// Paints right-aligned recessed keyboard shortcut keycap pills (splitting `+` chords like `Ctrl+P`
/// into individual `4px`-rounded badges) and returns the leftmost `x` occupied.
pub(crate) fn paint_shortcut_keycaps(
    painter: &egui::Painter,
    right_x: f32,
    center_y: f32,
    shortcut: &str,
    pal: &ThemePalette,
) -> f32 {
    if shortcut.is_empty() {
        return right_x;
    }
    let parts: Vec<&str> = shortcut.split('+').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return right_x;
    }
    let font = FontId::monospace((pal.m.font_xs - 0.5).max(10.5));
    let is_macos = cfg!(target_os = "macos");
    let mut cursor_x = right_x;
    let gap = 4.0_f32;
    let pad_x = 6.0_f32;
    for part in parts.iter().rev() {
        let label = display_keycap_token(part, is_macos);
        let g = painter.layout_no_wrap(label.to_string(), font.clone(), pal.text_muted);
        let cap_w = (g.size().x + pad_x * 2.0).max(20.0);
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
        cursor_x = r.min.x - gap;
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
    let font = if primary {
        font_ui_medium(pal.m.font_sm)
    } else {
        FontId::proportional(pal.m.font_sm)
    };
    let text_col = if primary {
        Color32::WHITE
    } else {
        pal.text_primary
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_col);
    let min_w = (galley.size().x + (32.0 * pal.m.scale).round()).max((88.0 * pal.m.scale).round());
    let btn_h = (pal.m.row_h + 4.0).round();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(min_w, btn_h), egui::Sense::click());
    let fill = if primary {
        if resp.hovered() {
            pal.tab_underline
        } else {
            pal.button_primary_bg
        }
    } else if resp.hovered() {
        pal.stripe_hover
    } else {
        pal.surface_raised
    };
    let stroke = if primary {
        Stroke::new(1.0_f32, pal.accent_border)
    } else if resp.hovered() {
        Stroke::new(1.0_f32, pal.tab_underline)
    } else {
        Stroke::new(1.0_f32, pal.border_control)
    };
    let rad = f32::from(pal.control_radius);
    ui.painter().rect_filled(rect, rad, fill);
    paint_top_inner_highlight(ui.painter(), rect, rad, pal);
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
pub(crate) fn embedded_font_definitions() -> FontDefinitions {
    static BASE_FONTS: std::sync::OnceLock<FontDefinitions> = std::sync::OnceLock::new();
    BASE_FONTS
        .get_or_init(|| {
            let mut fonts = FontDefinitions::empty();

            // Proportional UI font: bundled IBM Plex Sans Regular.
            let ui_font =
                FontData::from_static(include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"))
                    .tweak(egui::FontTweak {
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
                FontData::from_static(include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf"))
                    .tweak(egui::FontTweak {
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
                FontData::from_static(include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"))
                    .tweak(egui::FontTweak {
                        y_offset_factor: -0.035,
                        ..egui::FontTweak::default()
                    });
            fonts
                .font_data
                .insert("ibm_plex_mono".to_owned(), Arc::new(mono_font));

            // Cross-platform geometric & technical symbol fallback.
            fonts.font_data.insert(
                "noto_sans_symbols_2".to_owned(),
                Arc::new(FontData::from_static(include_bytes!(
                    "../assets/fonts/NotoSansSymbols2-Regular.ttf"
                ))),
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

/// Applies `TextCrag` flat chrome styling, `HiDPI` `UiMetrics` typography,
/// and theme palette colors globally (Basalt Monolith, Graphite Slate, Limestone Light, High Contrast).
pub(crate) fn apply_app_theme(ctx: &egui::Context, cfg: &AppConfig) -> ThemePalette {
    sync_app_fonts(ctx, &cfg.editor_font_family);
    let pal = ThemePalette::for_theme(cfg.theme, cfg.ui_font_size);
    let style_key: (u8, u32, u32) = (
        cfg.theme as u8,
        (cfg.ui_font_size * 10.0).round() as u32,
        (ctx.pixels_per_point() * 100.0).round() as u32,
    );
    let key_id = egui::Id::new("textcrag_theme_style_key");
    if ctx.data(|d| d.get_temp::<(u8, u32, u32)>(key_id) == Some(style_key)) {
        return pal;
    }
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
    vis.menu_corner_radius = CornerRadius::same(pal.control_radius + 2);
    vis.window_stroke = Stroke::new(1.0_f32, pal.border_control);
    vis.window_shadow = shadow;
    vis.popup_shadow = shadow;
    vis.selection.bg_fill = pal.selection_bg;
    vis.selection.stroke = Stroke::new(1.0_f32, pal.tab_underline);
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
    ctx.set_style(style);
    ctx.data_mut(|d| d.insert_temp(key_id, style_key));

    // Sync the native OS window frame / Windows titlebar to match the active dark or light theme
    let sys_theme = if pal.is_light {
        egui::SystemTheme::Light
    } else {
        egui::SystemTheme::Dark
    };
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(sys_theme));
    pal
}
