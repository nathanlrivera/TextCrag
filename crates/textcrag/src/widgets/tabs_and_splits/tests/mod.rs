use super::*;
use crate::popups::diff_and_merge::{DiffPaneSpec, DiffTabSpec};
use egui::{Event, Modifiers, PointerButton, Pos2, Rect};

mod tab_bar_ui;
mod tree_and_lru;

fn make_diff(title: &str, dirty: bool) -> DiffTabState {
    let mut d = DiffTabState::new(DiffTabSpec {
        dedup_key: None,
        tab_title: title.to_string(),
        tooltip: "Compare A vs B".to_string(),
        left: DiffPaneSpec {
            label: "Left".to_string(),
            text: "a\nb\n",
            editable: true,
        },
        right: DiffPaneSpec {
            label: "Right".to_string(),
            text: "a\nc\n",
            editable: true,
        },
        target_right_path: if dirty {
            Some(PathBuf::from("src/diff_target.rs"))
        } else {
            None
        },
    });
    if dirty {
        d.right_buf.version += 1;
    }
    d
}

fn find_text_rect(shapes: &[egui::epaint::ClippedShape], target: &str) -> Option<Rect> {
    let mut items = Vec::new();
    crate::test_support::collect_text_rects(shapes, &mut items);
    items
        .into_iter()
        .find(|(text, _)| text == target)
        .map(|(_, rect)| rect)
}

fn click_btn(pos: Pos2, button: PointerButton, modifiers: Modifiers) -> Vec<Event> {
    if button == PointerButton::Primary && modifiers == Modifiers::NONE {
        return crate::test_support::click_at(pos);
    }
    if button == PointerButton::Secondary && modifiers == Modifiers::NONE {
        return crate::test_support::right_click_at(pos);
    }
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers,
        },
        Event::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers,
        },
    ]
}
