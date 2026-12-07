use super::*;
use egui::{Event, Pos2};

mod menu_bar;
mod nav_bar;
mod status_bar;

fn find_text_center(shapes: &[egui::epaint::ClippedShape], target: &str) -> Option<Pos2> {
    let mut items = Vec::new();
    crate::test_support::collect_text_rects(shapes, &mut items);
    items
        .into_iter()
        .rev()
        .find(|(text, _)| text == target)
        .map(|(_, rect)| rect.center())
}

fn collect_all_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    let mut items = Vec::new();
    crate::test_support::collect_text_rects(shapes, &mut items);
    items.into_iter().map(|(text, _)| text).collect()
}

fn click_at(pos: Pos2) -> Vec<Event> {
    crate::test_support::click_at(pos)
}
