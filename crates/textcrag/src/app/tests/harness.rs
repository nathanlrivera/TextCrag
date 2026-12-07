//! Shared headless `egui`, temp-dir, and Git-project test builders for `app::tests`,
//! wrapping [`crate::test_support`].

use crate::app::TextCragApp;
use crate::test_support;
use crag_core::{CaretSet, TextBuffer};
use crag_vcs::{GitWorkspace, PartialCommitFile, ThreeWayDocument};
use egui::{Key, Pos2, Rect};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

thread_local! {
    static CLICK_TIME_OFFSET: Cell<f64> = const { Cell::new(0.0) };
}

pub(super) fn make_ctx() -> egui::Context {
    test_support::make_ctx()
}

pub(super) fn make_raw(w: f32, h: f32) -> egui::RawInput {
    let mut raw = test_support::raw_input_sized(w, h, Vec::new());
    let offset = CLICK_TIME_OFFSET.with(Cell::get);
    if let Some(ref mut t) = raw.time {
        *t += offset;
    }
    raw
}

pub(super) fn run_frame(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    raw: egui::RawInput,
) -> egui::FullOutput {
    let (out, ()) = test_support::run_frame(ctx, raw, |c| app.render_frame(c));
    out
}

pub(super) fn collect_text_rects(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    let clipped = egui::epaint::ClippedShape {
        clip_rect: Rect::EVERYTHING,
        shape: shape.clone(),
    };
    test_support::collect_text_rects(&[clipped], out);
}

pub(super) fn find_text_rect(out: &egui::FullOutput, needle: &str) -> Option<Rect> {
    test_support::find_text_rect(out, needle)
}

pub(super) fn send_click(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    pos: Pos2,
    w: f32,
    h: f32,
) -> egui::FullOutput {
    send_button_click(ctx, app, pos, egui::PointerButton::Primary, w, h)
}

pub(super) fn send_right_click(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    pos: Pos2,
    w: f32,
    h: f32,
) -> egui::FullOutput {
    send_button_click(ctx, app, pos, egui::PointerButton::Secondary, w, h)
}

pub(super) fn send_button_click(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    pos: Pos2,
    button: egui::PointerButton,
    w: f32,
    h: f32,
) -> egui::FullOutput {
    CLICK_TIME_OFFSET.with(|c| c.set(c.get() + 0.40));
    let mut r1 = make_raw(w, h);
    r1.events.push(egui::Event::PointerMoved(pos));
    let _ = run_frame(ctx, app, r1);

    let mut r2 = make_raw(w, h);
    r2.events.push(egui::Event::PointerMoved(pos));
    r2.events.push(egui::Event::PointerButton {
        pos,
        button,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(ctx, app, r2);

    let mut r3 = make_raw(w, h);
    r3.events.push(egui::Event::PointerMoved(pos));
    r3.events.push(egui::Event::PointerButton {
        pos,
        button,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(ctx, app, r3);

    let mut r4 = make_raw(w, h);
    r4.events.push(egui::Event::PointerMoved(pos));
    run_frame(ctx, app, r4)
}

pub(super) fn hover_in(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    prev_out: &egui::FullOutput,
    label: &str,
    w: f32,
    h: f32,
) -> Option<egui::FullOutput> {
    let rect = find_text_rect(prev_out, label)?;
    let mut last = None;
    for _ in 0..3 {
        let mut r = make_raw(w, h);
        r.events.push(egui::Event::PointerMoved(rect.center()));
        last = Some(run_frame(ctx, app, r));
    }
    last
}

pub(super) fn click_in(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    prev_out: &egui::FullOutput,
    label: &str,
    w: f32,
    h: f32,
) -> Option<egui::FullOutput> {
    let rect = find_text_rect(prev_out, label)?;
    Some(send_click(ctx, app, rect.center(), w, h))
}

pub(super) fn right_click_label_left(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    label: &str,
    max_x: f32,
    w: f32,
    h: f32,
) -> Option<egui::FullOutput> {
    let _ = run_frame(ctx, app, make_raw(w, h));
    let out = run_frame(ctx, app, make_raw(w, h));
    let mut items = Vec::new();
    test_support::collect_text_rects(&out.shapes, &mut items);
    let rect = items
        .iter()
        .find(|(t, r)| t.contains(label) && r.min.x < max_x)
        .map(|(_, r)| *r)?;
    Some(send_right_click(ctx, app, rect.center(), w, h))
}

pub(super) fn right_click_label(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    label: &str,
    w: f32,
    h: f32,
) -> Option<egui::FullOutput> {
    let _ = run_frame(ctx, app, make_raw(w, h));
    let out = run_frame(ctx, app, make_raw(w, h));
    let rect = find_text_rect(&out, label)?;
    Some(send_right_click(ctx, app, rect.center(), w, h))
}

pub(super) fn send_double_click(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    pos: Pos2,
    w: f32,
    h: f32,
) {
    for _ in 0..2 {
        let mut r1 = make_raw(w, h);
        r1.events.push(egui::Event::PointerMoved(pos));
        r1.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = run_frame(ctx, app, r1);
        let mut r2 = make_raw(w, h);
        r2.events.push(egui::Event::PointerMoved(pos));
        r2.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = run_frame(ctx, app, r2);
    }
}

pub(super) fn send_drag(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    from: Pos2,
    to: Pos2,
    w: f32,
    h: f32,
) {
    let mut r1 = make_raw(w, h);
    r1.events.push(egui::Event::PointerMoved(from));
    let _ = run_frame(ctx, app, r1);
    let mut r2 = make_raw(w, h);
    r2.events.push(egui::Event::PointerMoved(from));
    r2.events.push(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(ctx, app, r2);
    let mut r3 = make_raw(w, h);
    r3.events.push(egui::Event::PointerMoved(to));
    let _ = run_frame(ctx, app, r3);
    let mut r4 = make_raw(w, h);
    r4.events.push(egui::Event::PointerMoved(to));
    r4.events.push(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = run_frame(ctx, app, r4);
}

pub(super) fn send_key(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    key: Key,
    modifiers: egui::Modifiers,
    w: f32,
    h: f32,
) -> egui::FullOutput {
    let mut r = make_raw(w, h);
    r.modifiers = modifiers;
    r.events.push(test_support::key_ev(key, modifiers));
    run_frame(ctx, app, r)
}

pub(super) fn click_label(
    ctx: &egui::Context,
    app: &mut TextCragApp,
    label: &str,
    w: f32,
    h: f32,
) -> bool {
    let _ = run_frame(ctx, app, make_raw(w, h));
    let out = run_frame(ctx, app, make_raw(w, h));
    if let Some(rect) = find_text_rect(&out, label) {
        let _ = send_click(ctx, app, rect.center(), w, h);
        true
    } else {
        false
    }
}

pub(super) fn find_text_rect_where(
    out: &egui::FullOutput,
    needle: &str,
    pred: impl Fn(Rect) -> bool,
) -> Option<Rect> {
    let mut items = Vec::new();
    test_support::collect_text_rects(&out.shapes, &mut items);
    items
        .iter()
        .rev()
        .find(|(t, r)| t.trim() == needle && pred(*r))
        .or_else(|| {
            items
                .iter()
                .rev()
                .find(|(t, r)| t.contains(needle) && pred(*r))
        })
        .map(|(_, r)| *r)
}

fn collect_line_segments(shape: &egui::Shape, out: &mut Vec<[Pos2; 2]>) {
    match shape {
        egui::Shape::LineSegment { points, .. } => out.push(*points),
        egui::Shape::Vec(v) => {
            for s in v {
                collect_line_segments(s, out);
            }
        }
        _ => {}
    }
}

pub(super) fn find_vertical_split_divider_y(
    out: &egui::FullOutput,
    min_x: f32,
    min_y: f32,
    max_y: f32,
) -> Option<f32> {
    let mut segs = Vec::new();
    for cs in &out.shapes {
        collect_line_segments(&cs.shape, &mut segs);
    }
    segs.into_iter()
        .find(|[a, b]| {
            (a.y - b.y).abs() < 0.5
                && (b.x - a.x).abs() > 400.0
                && a.x.min(b.x) >= min_x - 2.0
                && a.y > min_y
                && a.y < max_y
        })
        .map(|[a, _]| a.y)
}

pub(super) struct TestTempDir(PathBuf);

impl TestTempDir {
    pub(super) fn new() -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let p =
            std::env::temp_dir().join(format!("textcrag_app_test_{}_{}", std::process::id(), id));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn buf_prepend(buf: &mut TextBuffer, prefix: &str) {
    let mut cs = CaretSet::single(0);
    let new_txt = format!("{}{}", prefix, buf.text());
    buf.replace_all_text(&new_txt, &mut cs);
}

pub(super) fn git_cmd() -> std::process::Command {
    test_support::git_cmd()
}

pub(super) fn make_git_project() -> (TestTempDir, PathBuf, PathBuf, GitWorkspace) {
    let dir = TestTempDir::new();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    let main_rs = src.join("main.rs");
    let lib_rs = src.join("lib.rs");
    std::fs::write(
        &main_rs,
        "fn helper() {\n    let x = 1;\n    let y = 2;\n}\n\nfn main() {\n    helper();\n    alpha_fn();\n}\n",
    )
    .unwrap();
    std::fs::write(
        &lib_rs,
        "pub fn alpha_fn() -> i32 {\n    42\n}\n\npub fn dup_name() {}\n",
    )
    .unwrap();
    let ws = GitWorkspace::init_repo(dir.path()).unwrap();
    let git_cfg_path = dir.path().join(".git").join("config");
    let mut git_cfg = std::fs::read_to_string(&git_cfg_path).unwrap();
    git_cfg.push_str(
        "\n[user]\n\tname = Crag Tester\n\temail = tester@textcrag.local\n[commit]\n\tgpgsign = false\n[core]\n\tautocrlf = false\n",
    );
    std::fs::write(&git_cfg_path, git_cfg).unwrap();
    ws.commit_partial(
        &[
            PartialCommitFile {
                rel_path: "src/main.rs".into(),
                selected_hunks: None,
            },
            PartialCommitFile {
                rel_path: "src/lib.rs".into(),
                selected_hunks: None,
            },
        ],
        "Initial commit",
        false,
    )
    .unwrap();
    (dir, main_rs, lib_rs, ws)
}

pub(super) fn make_conflict_three_way_doc() -> ThreeWayDocument {
    ThreeWayDocument::from_three_blobs(
        "line 1\ncommon\nline 3\n",
        "line 1\nours_change\nline 3\n",
        "line 1\ntheirs_change\nline 3\n",
    )
}

pub(super) fn lock_path_unreadable(path: &Path) -> Box<dyn FnOnce()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let handle = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(path)
            .unwrap();
        Box::new(move || drop(handle))
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let orig = std::fs::metadata(path).unwrap().permissions();
        let mut locked = orig.clone();
        locked.set_mode(0o000);
        std::fs::set_permissions(path, locked).unwrap();
        let p = path.to_path_buf();
        Box::new(move || {
            let _ = std::fs::set_permissions(&p, orig);
        })
    }
}
