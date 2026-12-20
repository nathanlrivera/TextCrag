mod helpers_and_caches;
mod three_way_merge;
mod two_way_diff;
mod two_way_diff_hunks_and_folds;
mod unified_inline_edits;

pub(super) use crate::test_support::{
    click_at as click_evs, collect_text_rects as collect_texts, find_exact_pos as find_exact,
    find_text_pos as find_text, key_ev, make_ctx, raw_input_sized,
};
use crate::theme::ThemePalette;
use crag_core::{KeymapPreset, KeymapRegistry, ThemeKind};
use egui::{Color32, Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use std::collections::HashMap;
use std::sync::OnceLock;

pub(super) fn test_pal() -> ThemePalette {
    ThemePalette::for_theme(ThemeKind::BasaltMonolith, 15.0)
}

pub(super) fn render_ctx<'a>(
    tab_id: u64,
    group_id: u64,
    is_focused: bool,
    cfg: &'a crag_core::AppConfig,
    keymap: &'a KeymapRegistry,
    pal: &'a ThemePalette,
) -> super::DiffTabRenderCtx<'a> {
    super::DiffTabRenderCtx {
        tab_id,
        group_id,
        is_focused,
        cfg,
        keymap,
        pal,
    }
}

pub(super) fn test_keymap() -> &'static KeymapRegistry {
    static KEYMAP: OnceLock<KeymapRegistry> = OnceLock::new();
    KEYMAP.get_or_init(|| KeymapRegistry::from_preset(KeymapPreset::Standard, &HashMap::new()))
}

pub(super) fn raw(events: Vec<Event>, w: f32, h: f32) -> RawInput {
    raw_input_sized(w, h, events)
}

pub(super) fn settle<R>(
    ctx: &egui::Context,
    w: f32,
    h: f32,
    mut f: impl FnMut(&mut egui::Ui) -> R,
) -> (egui::FullOutput, R) {
    let _ = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], w, h), |ui| {
        let _ = f(ui);
    }));
    let mut res = None;
    let full = crate::test_support::discard_textures(ctx.run_ui(raw(vec![], w, h), |ui| {
        res = Some(f(ui));
    }));
    (full, res.unwrap())
}

pub(super) fn ctrl_click_evs(pos: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::CTRL,
        },
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::CTRL,
        },
    ]
}

pub(super) fn collect_small_square_rects_with_fill(
    shapes: &[egui::epaint::ClippedShape],
    fill: Color32,
) -> Vec<Rect> {
    fn visit(s: &egui::Shape, fill: Color32, out: &mut Vec<Rect>) {
        match s {
            egui::Shape::Rect(rs) => {
                let sz = rs.rect.size();
                if sz.x >= 13.0 && sz.x <= 26.0 && (sz.x - sz.y).abs() <= 1.5 && rs.fill == fill {
                    out.push(rs.rect);
                }
            }
            egui::Shape::Vec(v) => {
                for x in v {
                    visit(x, fill, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for cs in shapes {
        visit(&cs.shape, fill, &mut out);
    }
    out
}

pub(super) fn has_rect_fill(shapes: &[egui::epaint::ClippedShape], target: Color32) -> bool {
    fn visit(s: &egui::Shape, target: Color32) -> bool {
        match s {
            egui::Shape::Rect(rs) => rs.fill == target,
            egui::Shape::Vec(v) => v.iter().any(|x| visit(x, target)),
            _ => false,
        }
    }
    shapes.iter().any(|cs| visit(&cs.shape, target))
}
