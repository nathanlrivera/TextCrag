//! Editor viewport keyboard input handling and right-click context menu.

use super::layout::{SoftWrapLayout, VisibleLines};
use super::{EditorViewState, EditorViewportContext, EditorViewportOutcome};
use crate::platform_shell::reveal_in_os_label;
use crate::widgets::menu_and_bars::{menu_row, menu_separator, menu_submenu};
use crag_core::edit_ops::{
    backspace, delete_forward, delete_to_line_start, delete_word_backward, delete_word_forward,
    indent_or_unindent, insert_newline_smart, insert_text, move_carets, MoveDir,
};
use crag_core::{
    char_col_to_visual_col, prev_grapheme_char_idx, visual_col_to_char_col, ActionId, AppConfig,
    CaretSet, KeyChord, KeyCode, KeyContext, KeymapRegistry, Modifiers, TextBuffer,
};
use crag_syntax::LanguageId;
use egui::{Event, ImeEvent, Key, Ui};

pub(super) struct EditorKeyboardCtx<'a> {
    pub(super) cfg: &'a AppConfig,
    pub(super) keymap: &'a KeymapRegistry,
    pub(super) viewport_h: f32,
    pub(super) line_height: f32,
    pub(super) visible_lines: &'a VisibleLines,
    pub(super) wrap_layout: Option<&'a SoftWrapLayout>,
    pub(super) tab_width: usize,
    pub(super) skip_escape: bool,
}

fn is_filtered_or_folded(visible_lines: &VisibleLines) -> bool {
    !matches!(visible_lines, VisibleLines::Unfolded(_))
}

fn safe_byte_slice(s: &str, start: usize, end: usize) -> &str {
    let mut st = start.min(s.len());
    while st > 0 && !s.is_char_boundary(st) {
        st -= 1;
    }
    let mut en = end.min(s.len());
    while en > st && !s.is_char_boundary(en) {
        en -= 1;
    }
    if en < st {
        en = st;
    }
    &s[st..en]
}

fn move_carets_visual_vertical(
    buf: &TextBuffer,
    carets: &mut CaretSet,
    delta: isize,
    extend: bool,
    visible_lines: &VisibleLines,
    wrap_layout: Option<&SoftWrapLayout>,
    tab_width: usize,
) {
    if let Some(wrap) = wrap_layout {
        if wrap.rows.is_empty() {
            return;
        }
        let max_row = wrap.rows.len() - 1;
        for c in carets.as_mut_slice() {
            if !extend && c.anchor != c.head {
                c.head = if delta < 0 { c.start() } else { c.end() };
            }
            let (line, col) = buf.char_to_line_col(c.head);
            let cur_row = wrap.row_for_line_col(line, col).min(max_row);
            let cur_vcol = if let Some(drow) = wrap.rows.get(cur_row) {
                if drow.line_idx == line {
                    let line_cow = buf.line_cow_no_nl(line);
                    let seg_str = safe_byte_slice(&line_cow, drow.start_byte, drow.end_byte);
                    char_col_to_visual_col(seg_str, col.saturating_sub(drow.start_char), tab_width)
                } else {
                    0
                }
            } else {
                0
            };
            let pref = c.preferred_col.unwrap_or(cur_vcol);
            let target_i = if wrap.rows[cur_row].line_idx == line {
                cur_row as isize + delta
            } else {
                let ins = wrap.row_lines.partition_point(|&l| l < line) as isize;
                if delta > 0 {
                    ins + (delta - 1)
                } else {
                    ins + delta
                }
            };
            if target_i < 0 {
                let first_line = wrap.rows[0].line_idx;
                c.head = buf.line_col_to_char(first_line, 0);
                c.preferred_col = None;
            } else if target_i > max_row as isize {
                let last_row = wrap.rows[max_row];
                c.head = buf.line_col_to_char(last_row.line_idx, last_row.end_char);
                c.preferred_col = None;
            } else {
                let tdrow = wrap.rows[target_i as usize];
                let tline_cow = buf.line_cow_no_nl(tdrow.line_idx);
                let tseg_str = safe_byte_slice(&tline_cow, tdrow.start_byte, tdrow.end_byte);
                let local_char = visual_col_to_char_col(tseg_str, pref, tab_width);
                let mut new_col = tdrow.start_char + local_char;
                if !tdrow.is_last_seg
                    && new_col >= tdrow.end_char
                    && tdrow.end_char > tdrow.start_char
                {
                    let end_abs = buf.line_col_to_char(tdrow.line_idx, tdrow.end_char);
                    let prev_abs = prev_grapheme_char_idx(&buf.rope, end_abs);
                    let (_, prev_col) = buf.char_to_line_col(prev_abs);
                    new_col = prev_col.max(tdrow.start_char);
                } else {
                    new_col = new_col.min(tdrow.end_char);
                }
                c.head = buf.line_col_to_char(tdrow.line_idx, new_col);
                c.preferred_col = Some(pref);
            }
            if !extend {
                c.anchor = c.head;
            }
        }
        carets.normalize();
        return;
    }

    if is_filtered_or_folded(visible_lines) {
        if visible_lines.is_empty() {
            return;
        }
        let max_row = visible_lines.len() - 1;
        for c in carets.as_mut_slice() {
            if !extend && c.anchor != c.head {
                c.head = if delta < 0 { c.start() } else { c.end() };
            }
            let (line, col) = buf.char_to_line_col(c.head);
            let line_cow = buf.line_cow_no_nl(line);
            let cur_vcol = char_col_to_visual_col(&line_cow, col, tab_width);
            let pref = c.preferred_col.unwrap_or(cur_vcol);
            let target_i = if let Some(cur_row) = visible_lines.line_to_row(line) {
                cur_row as isize + delta
            } else {
                let ins = visible_lines.line_to_row_or_insert(line) as isize;
                if delta > 0 {
                    ins + (delta - 1)
                } else {
                    ins + delta
                }
            };
            if target_i < 0 {
                if let Some(first_l) = visible_lines.row_to_line(0) {
                    c.head = buf.line_col_to_char(first_l, 0);
                }
                c.preferred_col = None;
            } else if target_i > max_row as isize {
                if let Some(last_l) = visible_lines.row_to_line(max_row) {
                    let len = buf.line_len_chars_no_nl(last_l);
                    c.head = buf.line_col_to_char(last_l, len);
                }
                c.preferred_col = None;
            } else if let Some(target_line) = visible_lines.row_to_line(target_i as usize) {
                let tline_cow = buf.line_cow_no_nl(target_line);
                let new_col = visual_col_to_char_col(&tline_cow, pref, tab_width);
                c.head = buf.line_col_to_char(target_line, new_col);
                c.preferred_col = Some(pref);
            }
            if !extend {
                c.anchor = c.head;
            }
        }
        carets.normalize();
        return;
    }

    let dir = match delta {
        -1 => MoveDir::Up,
        1 => MoveDir::Down,
        d if d < 0 => MoveDir::PageUp(d.unsigned_abs()),
        d => MoveDir::PageDown(d.unsigned_abs()),
    };
    move_carets(buf, carets, dir, extend);
}

fn snap_carets_to_visible_lines(
    buf: &TextBuffer,
    carets: &mut CaretSet,
    moving_right: bool,
    extend: bool,
    visible_lines: &VisibleLines,
) {
    if !is_filtered_or_folded(visible_lines) || visible_lines.is_empty() {
        return;
    }
    let mut changed = false;
    for c in carets.as_mut_slice() {
        let (line, _) = buf.char_to_line_col(c.head);
        if visible_lines.line_to_row(line).is_some() {
            continue;
        }
        let ins = visible_lines.line_to_row_or_insert(line);
        if moving_right {
            if let Some(next_l) = visible_lines.row_to_line(ins) {
                c.head = buf.line_col_to_char(next_l, 0);
            } else if let Some(last_l) = visible_lines.row_to_line(visible_lines.len() - 1) {
                let len = buf.line_len_chars_no_nl(last_l);
                c.head = buf.line_col_to_char(last_l, len);
            }
        } else if ins > 0 {
            if let Some(prev_l) = visible_lines.row_to_line(ins - 1) {
                let len = buf.line_len_chars_no_nl(prev_l);
                c.head = buf.line_col_to_char(prev_l, len);
            }
        } else if let Some(first_l) = visible_lines.row_to_line(0) {
            c.head = buf.line_col_to_char(first_l, 0);
        }
        if !extend {
            c.anchor = c.head;
        }
        c.preferred_col = None;
        changed = true;
    }
    if changed {
        carets.normalize();
    }
}

fn move_carets_doc_boundary(
    buf: &TextBuffer,
    carets: &mut CaretSet,
    to_end: bool,
    extend: bool,
    visible_lines: &VisibleLines,
) {
    if is_filtered_or_folded(visible_lines) {
        if visible_lines.is_empty() {
            return;
        }
        let target_line = if to_end {
            visible_lines.row_to_line(visible_lines.len() - 1)
        } else {
            visible_lines.row_to_line(0)
        };
        if let Some(line) = target_line {
            let col = if to_end {
                buf.line_len_chars_no_nl(line)
            } else {
                0
            };
            let target = buf.line_col_to_char(line, col);
            for c in carets.as_mut_slice() {
                c.head = target;
                if !extend {
                    c.anchor = target;
                }
                c.preferred_col = None;
            }
            carets.normalize();
        }
    } else {
        let dir = if to_end {
            MoveDir::DocEnd
        } else {
            MoveDir::DocStart
        };
        move_carets(buf, carets, dir, extend);
    }
}

/// Returns `true` when modifier state represents a command/shortcut chord rather than text entry.
/// Preserves Windows/Linux `AltGr` (`ctrl && alt`) and macOS Option (`alt`) character composition.
fn modifiers_block_text_input_for_platform(mods: egui::Modifiers, is_macos: bool) -> bool {
    mods.mac_cmd || (mods.ctrl && !mods.alt) || (!is_macos && mods.alt && !mods.ctrl)
}

pub(super) fn handle_editor_keyboard(
    ctx: &egui::Context,
    kctx: &EditorKeyboardCtx<'_>,
    buf: &mut TextBuffer,
    view: &mut EditorViewState,
    outcome: &mut EditorViewportOutcome,
) {
    handle_editor_keyboard_for_platform(ctx, kctx, buf, view, outcome, cfg!(target_os = "macos"));
}

pub(super) fn handle_editor_keyboard_for_platform(
    ctx: &egui::Context,
    kctx: &EditorKeyboardCtx<'_>,
    buf: &mut TextBuffer,
    view: &mut EditorViewState,
    outcome: &mut EditorViewportOutcome,
    is_macos: bool,
) {
    let cfg = kctx.cfg;
    let page_lines = ((kctx.viewport_h / kctx.line_height).floor() as usize).max(5);

    ctx.input(|input| {
        let frame_blocks_text = modifiers_block_text_input_for_platform(input.modifiers, is_macos);
        let mut skip_next_text = false;

        for ev in &input.events {
            match ev {
                Event::Ime(ime) => match ime {
                    ImeEvent::Preedit { text, .. } => {
                        view.ime_preedit = if text.is_empty() {
                            None
                        } else {
                            Some(text.clone())
                        };
                    }
                    ImeEvent::Commit(s) => {
                        view.ime_preedit = None;
                        if !s.is_empty() && insert_text(buf, &mut view.carets, s, false) {
                            outcome.edited = true;
                            outcome.caret_moved = true;
                        }
                    }
                    _ => {}
                },
                Event::Text(txt) => {
                    let blocked = frame_blocks_text || skip_next_text;
                    skip_next_text = false;
                    if blocked {
                        continue;
                    }
                    view.ime_preedit = None;
                    if !txt.chars().all(char::is_control)
                        && insert_text(buf, &mut view.carets, txt, cfg.smart_keys)
                    {
                        outcome.edited = true;
                        outcome.caret_moved = true;
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    let modifiers = *modifiers;
                    skip_next_text = modifiers_block_text_input_for_platform(modifiers, is_macos);
                    let pure_nav = !modifiers.alt && !modifiers.mac_cmd;
                    match *key {
                        Key::ArrowLeft
                            if (!is_macos && pure_nav)
                                || (is_macos
                                    && !modifiers.ctrl
                                    && !(modifiers.alt && modifiers.mac_cmd)) =>
                        {
                            let dir = if is_macos {
                                if modifiers.mac_cmd {
                                    MoveDir::LineStart
                                } else if modifiers.alt {
                                    MoveDir::WordLeft
                                } else {
                                    MoveDir::Left
                                }
                            } else if modifiers.ctrl {
                                MoveDir::WordLeft
                            } else {
                                MoveDir::Left
                            };
                            move_carets(buf, &mut view.carets, dir, modifiers.shift);
                            snap_carets_to_visible_lines(
                                buf,
                                &mut view.carets,
                                false,
                                modifiers.shift,
                                kctx.visible_lines,
                            );
                            outcome.caret_moved = true;
                        }
                        Key::ArrowRight
                            if (!is_macos && pure_nav)
                                || (is_macos
                                    && !modifiers.ctrl
                                    && !(modifiers.alt && modifiers.mac_cmd)) =>
                        {
                            let dir = if is_macos {
                                if modifiers.mac_cmd {
                                    MoveDir::LineEnd
                                } else if modifiers.alt {
                                    MoveDir::WordRight
                                } else {
                                    MoveDir::Right
                                }
                            } else if modifiers.ctrl {
                                MoveDir::WordRight
                            } else {
                                MoveDir::Right
                            };
                            move_carets(buf, &mut view.carets, dir, modifiers.shift);
                            snap_carets_to_visible_lines(
                                buf,
                                &mut view.carets,
                                true,
                                modifiers.shift,
                                kctx.visible_lines,
                            );
                            outcome.caret_moved = true;
                        }
                        Key::ArrowUp
                            if is_macos
                                && modifiers.mac_cmd
                                && !modifiers.ctrl
                                && !modifiers.alt =>
                        {
                            move_carets_doc_boundary(
                                buf,
                                &mut view.carets,
                                false,
                                modifiers.shift,
                                kctx.visible_lines,
                            );
                            outcome.caret_moved = true;
                        }
                        Key::ArrowUp if !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd => {
                            move_carets_visual_vertical(
                                buf,
                                &mut view.carets,
                                -1,
                                modifiers.shift,
                                kctx.visible_lines,
                                kctx.wrap_layout,
                                kctx.tab_width,
                            );
                            outcome.caret_moved = true;
                        }
                        Key::ArrowDown
                            if is_macos
                                && modifiers.mac_cmd
                                && !modifiers.ctrl
                                && !modifiers.alt =>
                        {
                            move_carets_doc_boundary(
                                buf,
                                &mut view.carets,
                                true,
                                modifiers.shift,
                                kctx.visible_lines,
                            );
                            outcome.caret_moved = true;
                        }
                        Key::ArrowDown
                            if !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd =>
                        {
                            move_carets_visual_vertical(
                                buf,
                                &mut view.carets,
                                1,
                                modifiers.shift,
                                kctx.visible_lines,
                                kctx.wrap_layout,
                                kctx.tab_width,
                            );
                            outcome.caret_moved = true;
                        }
                        Key::Home if !modifiers.alt && (is_macos || !modifiers.mac_cmd) => {
                            if modifiers.ctrl || (is_macos && modifiers.mac_cmd) {
                                move_carets_doc_boundary(
                                    buf,
                                    &mut view.carets,
                                    false,
                                    modifiers.shift,
                                    kctx.visible_lines,
                                );
                            } else {
                                move_carets(
                                    buf,
                                    &mut view.carets,
                                    MoveDir::LineStart,
                                    modifiers.shift,
                                );
                            }
                            outcome.caret_moved = true;
                        }
                        Key::End if !modifiers.alt && (is_macos || !modifiers.mac_cmd) => {
                            if modifiers.ctrl || (is_macos && modifiers.mac_cmd) {
                                move_carets_doc_boundary(
                                    buf,
                                    &mut view.carets,
                                    true,
                                    modifiers.shift,
                                    kctx.visible_lines,
                                );
                            } else {
                                move_carets(
                                    buf,
                                    &mut view.carets,
                                    MoveDir::LineEnd,
                                    modifiers.shift,
                                );
                            }
                            outcome.caret_moved = true;
                        }
                        Key::PageUp if pure_nav && !modifiers.ctrl => {
                            move_carets_visual_vertical(
                                buf,
                                &mut view.carets,
                                -(page_lines as isize),
                                modifiers.shift,
                                kctx.visible_lines,
                                kctx.wrap_layout,
                                kctx.tab_width,
                            );
                            outcome.caret_moved = true;
                        }
                        Key::PageDown if pure_nav && !modifiers.ctrl => {
                            move_carets_visual_vertical(
                                buf,
                                &mut view.carets,
                                page_lines as isize,
                                modifiers.shift,
                                kctx.visible_lines,
                                kctx.wrap_layout,
                                kctx.tab_width,
                            );
                            outcome.caret_moved = true;
                        }
                        Key::Enter
                            if !modifiers.ctrl
                                && !modifiers.alt
                                && !modifiers.shift
                                && !modifiers.mac_cmd =>
                        {
                            if insert_newline_smart(buf, &mut view.carets) {
                                outcome.edited = true;
                                outcome.caret_moved = true;
                            }
                        }
                        Key::Tab if !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd => {
                            if indent_or_unindent(buf, &mut view.carets, modifiers.shift) {
                                outcome.edited = true;
                                outcome.caret_moved = true;
                            }
                        }
                        Key::Backspace
                            if !modifiers.shift
                                && ((!is_macos && !modifiers.alt && !modifiers.mac_cmd)
                                    || (is_macos
                                        && !modifiers.ctrl
                                        && !(modifiers.alt && modifiers.mac_cmd)
                                        && !(modifiers.mac_cmd
                                            && kctx
                                                .keymap
                                                .lookup_in_context(
                                                    KeyContext::Editor,
                                                    KeyChord::new(
                                                        Modifiers::CMD,
                                                        KeyCode::Backspace,
                                                    ),
                                                )
                                                .is_some()))) =>
                        {
                            let ok = if is_macos {
                                if modifiers.mac_cmd {
                                    delete_to_line_start(buf, &mut view.carets)
                                } else if modifiers.alt {
                                    delete_word_backward(buf, &mut view.carets)
                                } else {
                                    backspace(buf, &mut view.carets, cfg.smart_keys)
                                }
                            } else if modifiers.ctrl {
                                delete_word_backward(buf, &mut view.carets)
                            } else {
                                backspace(buf, &mut view.carets, cfg.smart_keys)
                            };
                            if ok {
                                outcome.edited = true;
                                outcome.caret_moved = true;
                            }
                        }
                        Key::Delete
                            if !modifiers.shift
                                && !modifiers.mac_cmd
                                && ((!is_macos && !modifiers.alt)
                                    || (is_macos && !modifiers.ctrl)) =>
                        {
                            let ok = if is_macos {
                                if modifiers.alt {
                                    delete_word_forward(buf, &mut view.carets)
                                } else {
                                    delete_forward(buf, &mut view.carets)
                                }
                            } else if modifiers.ctrl {
                                delete_word_forward(buf, &mut view.carets)
                            } else {
                                delete_forward(buf, &mut view.carets)
                            };
                            if ok {
                                outcome.edited = true;
                                outcome.caret_moved = true;
                            }
                        }
                        Key::Escape
                            if !kctx.skip_escape
                                && !modifiers.shift
                                && !modifiers.ctrl
                                && !modifiers.alt =>
                        {
                            if view.ime_preedit.is_some() {
                                view.ime_preedit = None;
                            } else if view.active_vcs_popup_hunk.is_some() {
                                view.active_vcs_popup_hunk = None;
                            } else if view.carets.is_multi() {
                                view.carets.collapse_to_primary();
                            } else if view.find_bar.open {
                                view.find_bar.open = false;
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    });

    if outcome.caret_moved {
        view.ensure_caret_visible_in_view(
            buf,
            kctx.visible_lines,
            kctx.viewport_h,
            kctx.line_height,
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditorContextZone {
    TextArea,
    LineGutter(usize),
}

pub(super) fn show_editor_context_menu(
    resp: &egui::Response,
    view: &EditorViewState,
    has_file_path: bool,
    zone: EditorContextZone,
    ctx_data: &EditorViewportContext<'_>,
    outcome: &mut EditorViewportOutcome,
) {
    let pal = ctx_data.pal;
    let col_mode = view.carets.column_mode;
    let modal_open = crate::theme::app_modal_open_this_pass(&resp.ctx)
        && resp.layer_id.order < egui::Order::Foreground;

    resp.context_menu(|ui| {
        if modal_open {
            ui.close();
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let keymap = ctx_data.keymap;
        let emit =
            |ui: &mut Ui, chk: Option<bool>, lbl: &str, act: ActionId, out: &mut Vec<ActionId>| {
                let sc = keymap.shortcut_label(act);
                if menu_row(ui, chk, lbl, &sc, pal) {
                    out.push(act);
                    ui.close();
                }
            };
        if let EditorContextZone::LineGutter(line_idx) = zone {
            let bm_sc = keymap.shortcut_label(ActionId::ToggleBookmark);
            if menu_row(ui, None, "Toggle Bookmark", &bm_sc, pal) {
                outcome.toggle_bookmark_line = Some(line_idx);
                ui.close();
            }
            emit(
                ui,
                None,
                "Clear Bookmarks in File",
                ActionId::ClearBookmarks,
                &mut outcome.dispatched_actions,
            );
            if has_file_path && menu_row(ui, None, "Copy Path with Line", "", pal) {
                outcome.copy_path_with_line = Some(line_idx + 1);
                ui.close();
            }
            menu_separator(ui, pal);
            emit(
                ui,
                Some(ctx_data.cfg.show_line_numbers),
                "Show Line Numbers",
                ActionId::ToggleLineNumbers,
                &mut outcome.dispatched_actions,
            );
            emit(
                ui,
                Some(view.show_blame),
                "Show Blame",
                ActionId::GitShowBlame,
                &mut outcome.dispatched_actions,
            );
            emit(
                ui,
                Some(ctx_data.cfg.soft_wrap),
                "Soft-Wrap",
                ActionId::ToggleSoftWrap,
                &mut outcome.dispatched_actions,
            );
            return;
        }

        let out = &mut outcome.dispatched_actions;
        emit(ui, None, "Undo", ActionId::Undo, out);
        emit(ui, None, "Redo", ActionId::Redo, out);
        menu_separator(ui, pal);
        emit(ui, None, "Cut", ActionId::Cut, out);
        emit(ui, None, "Copy", ActionId::Copy, out);
        emit(ui, None, "Paste", ActionId::Paste, out);
        emit(ui, None, "Select All", ActionId::SelectAll, out);
        menu_separator(ui, pal);
        emit(
            ui,
            None,
            "Copy Relative Path",
            ActionId::CopyPathReference,
            out,
        );
        menu_submenu(ui, "Copy Path / Reference", pal, |ui| {
            emit(ui, None, "Copy Path", ActionId::CopyAbsolutePath, out);
            emit(
                ui,
                None,
                "Copy Relative Path",
                ActionId::CopyPathReference,
                out,
            );
            if has_file_path {
                emit(
                    ui,
                    None,
                    "Copy Path with Line",
                    ActionId::CopyPathWithLine,
                    out,
                );
            }
            emit(ui, None, "Copy File Name", ActionId::CopyFileName, out);
        });
        menu_separator(ui, pal);
        emit(ui, None, "Find...", ActionId::FindInFile, out);
        emit(ui, None, "Find in Files...", ActionId::FindInFiles, out);
        menu_separator(ui, pal);
        emit(
            ui,
            None,
            "Toggle Line Comment",
            ActionId::ToggleLineComment,
            out,
        );
        emit(
            ui,
            None,
            "Duplicate Line or Selection",
            ActionId::DuplicateLineOrSelection,
            out,
        );
        menu_submenu(ui, "Transform", pal, |ui| {
            emit(ui, None, "Toggle Case", ActionId::ToggleCase, out);
            menu_separator(ui, pal);
            emit(ui, None, "Sort Lines (A-Z)", ActionId::SortLinesAsc, out);
            emit(ui, None, "Sort Lines (Z-A)", ActionId::SortLinesDesc, out);
            emit(ui, None, "Reverse Lines", ActionId::ReverseLines, out);
            emit(
                ui,
                None,
                "Delete Duplicate Lines",
                ActionId::DeleteDuplicateLines,
                out,
            );
            menu_separator(ui, pal);
            emit(
                ui,
                None,
                "Convert Indents to Spaces",
                ActionId::ConvertIndentsToSpaces,
                out,
            );
            emit(
                ui,
                None,
                "Convert Indents to Tabs",
                ActionId::ConvertIndentsToTabs,
                out,
            );
        });
        emit(
            ui,
            Some(col_mode),
            "Column Selection Mode",
            ActionId::ToggleColumnSelectionMode,
            out,
        );
        menu_submenu(ui, "Folding", pal, |ui| {
            emit(ui, None, "Collapse Region", ActionId::CollapseRegion, out);
            emit(ui, None, "Expand Region", ActionId::ExpandRegion, out);
            emit(ui, None, "Collapse All", ActionId::CollapseAll, out);
            emit(ui, None, "Expand All", ActionId::ExpandAll, out);
        });
        menu_separator(ui, pal);
        menu_submenu(ui, "Go To", pal, |ui| {
            emit(ui, None, "Line:Column...", ActionId::GotoLine, out);
            emit(
                ui,
                None,
                "Matching Brace",
                ActionId::MoveToMatchingBrace,
                out,
            );
            menu_separator(ui, pal);
            emit(ui, None, "Toggle Bookmark", ActionId::ToggleBookmark, out);
            emit(ui, None, "Next Bookmark", ActionId::NextBookmark, out);
            emit(ui, None, "Previous Bookmark", ActionId::PrevBookmark, out);
            emit(
                ui,
                None,
                "Clear Bookmarks in File",
                ActionId::ClearBookmarks,
                out,
            );
            if has_file_path {
                menu_separator(ui, pal);
                emit(
                    ui,
                    None,
                    "Reveal in Project Panel",
                    ActionId::RevealInProject,
                    out,
                );
                emit(
                    ui,
                    None,
                    reveal_in_os_label(),
                    ActionId::RevealInFileManager,
                    out,
                );
            }
        });
        if ctx_data.snap.language == LanguageId::Json {
            emit(ui, None, "Format JSON", ActionId::FormatJson, out);
            menu_submenu(ui, "JSON", pal, |ui| {
                emit(ui, None, "Sort JSON Keys", ActionId::SortJsonKeys, out);
                emit(ui, None, "Minify JSON", ActionId::MinifyJson, out);
                menu_separator(ui, pal);
                emit(ui, None, "Copy JSON Path", ActionId::CopyJsonPath, out);
                emit(
                    ui,
                    None,
                    "Fold / Unfold JSON Container",
                    ActionId::FoldJsonAtCaret,
                    out,
                );
            });
        } else if ctx_data.snap.language == LanguageId::Markdown {
            emit(
                ui,
                None,
                "Toggle Markdown Preview",
                ActionId::ToggleMarkdownPreview,
                out,
            );
        }
        menu_separator(ui, pal);
        menu_submenu(ui, "Git", pal, |ui| {
            emit(ui, None, "Show Diff", ActionId::CompareFiles, out);
            emit(ui, None, "Revert Lines", ActionId::GitRevertLines, out);
            emit(ui, None, "Show Blame", ActionId::GitShowBlame, out);
            if ctx_data.can_show_git_history {
                emit(ui, None, "Show History", ActionId::GitShowHistory, out);
            }
        });
        emit(
            ui,
            None,
            "Compare with Clipboard",
            ActionId::CompareWithClipboard,
            out,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::super::layout::{SoftWrapCacheKey, SoftWrapLayout, VisibleLines};
    use super::{move_carets_visual_vertical, safe_byte_slice};
    use crag_core::{BufferId, CaretSet, TextBuffer};

    #[test]
    fn safe_byte_slice_and_visual_vertical_handle_stale_utf8_wrap() {
        assert_eq!(safe_byte_slice("a😀b", 2, 10), "😀b");
        assert_eq!(safe_byte_slice("a😀b", 2, 3), "");
        assert_eq!(safe_byte_slice("a😀b", 0, 4), "a");

        let buf = TextBuffer::from_str(BufferId(940), "utf8_wrap.txt", "a😀b\ncd\n");
        let vis = VisibleLines::Unfolded(2);
        let mut stale = SoftWrapLayout::build(
            &buf,
            &vis,
            SoftWrapCacheKey {
                buf_version: buf.version,
                wrap_cols: 80,
                tab_width: 4,
                total_lines: 2,
                collapsed_count: 0,
                collapsed_hash: 0,
                custom_folds_count: 0,
                custom_folds_hash: 0,
                snap_folds_count: 0,
                snap_folds_hash: 0,
                filter_gen: 0,
            },
        );
        // Simulate stale wrap byte bounds splitting inside the 4-byte emoji (bytes 1..5).
        stale.rows[0].start_byte = 2;
        stale.rows[0].end_byte = 4;

        let mut carets = CaretSet::single(1);
        move_carets_visual_vertical(&buf, &mut carets, 1, false, &vis, Some(&stale), 4);
        let (line, _) = buf.char_to_line_col(carets.primary().head);
        assert_eq!(line, 1);
    }
}
