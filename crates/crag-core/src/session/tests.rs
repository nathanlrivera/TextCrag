use super::*;

#[test]
fn session_state_roundtrip_and_corrupt_or_version_mismatch_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("nested").join("session.json");

    let state = SessionState {
        version: SESSION_SCHEMA_VERSION,
        project_root: Some(tmp.path().to_path_buf()),
        active_group_id: 2,
        splits: SessionSplitNode::Branch {
            horizontal: true,
            ratio: 0.35,
            left: Box::new(SessionSplitNode::Leaf(SessionTabGroup {
                id: 1,
                active_index: 0,
                tabs: vec![SessionTab {
                    session_buf_id: 10,
                    carets: vec![(3, 7)],
                    primary_caret: 0,
                    scroll_y: 42.0,
                    scroll_x: 0.0,
                    collapsed_folds: vec![2, 9],
                }],
            })),
            right: Box::new(SessionSplitNode::Leaf(SessionTabGroup {
                id: 2,
                active_index: 0,
                tabs: vec![SessionTab {
                    session_buf_id: 11,
                    carets: vec![(0, 0), (5, 5)],
                    primary_caret: 1,
                    scroll_y: 0.0,
                    scroll_x: 12.0,
                    collapsed_folds: vec![],
                }],
            })),
        },
        buffers: vec![
            SessionBuffer {
                session_buf_id: 10,
                path: Some(tmp.path().join("main.rs")),
                title: "main.rs".into(),
                dirty_text: Some("fn edited() {}\n".into()),
                disk_baseline: Some(SessionDiskBaseline::from_snapshot(
                    &DiskSnapshot::from_bytes_and_meta(b"fn orig() {}\n", None),
                )),
                encoding: FileEncoding::Utf8,
                utf16_bom: true,
                line_ending: LineEnding::Lf,
                indent_style: IndentStyle::Spaces(4),
                language_override: None,
                read_only: false,
            },
            SessionBuffer {
                session_buf_id: 11,
                path: None,
                title: "Untitled-1".into(),
                dirty_text: Some("{\"a\":1}".into()),
                disk_baseline: None,
                encoding: FileEncoding::Utf8Bom,
                utf16_bom: true,
                line_ending: LineEnding::CrLf,
                indent_style: IndentStyle::Tabs(4),
                language_override: Some("JSON".into()),
                read_only: false,
            },
        ],
    };

    state.save_to_path(&path).unwrap();
    let loaded = SessionState::load_from_path(&path).expect("valid session");
    assert_eq!(loaded, state);

    // Corrupt JSON returns None and backs up corrupt session file
    let corrupt_path = tmp.path().join("corrupt.json");
    fs::write(&corrupt_path, "{broken").unwrap();
    assert!(SessionState::load_from_path(&corrupt_path).is_none());
    assert_eq!(
        fs::read_to_string(corrupt_path.with_extension("json.corrupt.bak")).unwrap(),
        "{broken"
    );

    // Unsupported version returns None
    let mut bad_ver = state;
    bad_ver.version = 999;
    let ver_path = tmp.path().join("bad_ver.json");
    bad_ver.save_to_path(&ver_path).unwrap();
    assert!(SessionState::load_from_path(&ver_path).is_none());

    // Missing file returns None
    assert!(SessionState::load_from_path(&tmp.path().join("missing.json")).is_none());

    // Legacy session JSON without `disk_baseline` still deserializes cleanly with `None`
    let legacy_json = serde_json::json!({
        "version": SESSION_SCHEMA_VERSION,
        "project_root": null,
        "active_group_id": 1,
        "splits": { "Leaf": { "id": 1, "active_index": 0, "tabs": [] } },
        "buffers": [{
            "session_buf_id": 1,
            "path": tmp.path().join("old.rs"),
            "title": "old.rs",
            "dirty_text": "draft",
            "encoding": "Utf8",
            "line_ending": "Lf",
            "indent_style": { "Spaces": 4 },
            "language_override": null,
            "read_only": false
        }]
    });
    let legacy_path = tmp.path().join("legacy.json");
    fs::write(
        &legacy_path,
        serde_json::to_vec_pretty(&legacy_json).unwrap(),
    )
    .unwrap();
    let parsed_legacy = SessionState::load_from_path(&legacy_path).expect("legacy session");
    assert_eq!(parsed_legacy.buffers[0].disk_baseline, None);
}

#[test]
fn default_path_ends_with_session_json() {
    if let Some(path) = SessionState::default_path() {
        assert!(path.ends_with("session.json"));
    }
}

const PORTABLE_SESSION_CHILD_ENV: &str = "TEXTCRAG_TEST_PORTABLE_SESSION_CHILD";

#[test]
fn portable_session_save_and_load_default_child() {
    if std::env::var_os(PORTABLE_SESSION_CHILD_ENV).is_none() {
        return;
    }

    let exe = std::env::current_exe().unwrap();
    let expected_dir = exe.parent().unwrap().join("portable_data");
    let expected_path = expected_dir.join("session.json");

    assert_eq!(SessionState::default_path(), Some(expected_path.clone()));
    assert!(
        SessionState::load_default().is_none(),
        "fresh portable dir should not have a session.json yet"
    );

    let state = SessionState {
        version: SESSION_SCHEMA_VERSION,
        project_root: None,
        active_group_id: 1,
        splits: SessionSplitNode::Leaf(SessionTabGroup {
            id: 1,
            active_index: 0,
            tabs: vec![SessionTab {
                session_buf_id: 1,
                carets: vec![(0, 2)],
                primary_caret: 0,
                scroll_y: 8.0,
                scroll_x: 0.0,
                collapsed_folds: vec![],
            }],
        }),
        buffers: vec![SessionBuffer {
            session_buf_id: 1,
            path: None,
            title: "Scratch.txt".into(),
            dirty_text: Some("hello portable".into()),
            disk_baseline: None,
            encoding: FileEncoding::Utf8,
            utf16_bom: true,
            line_ending: LineEnding::Lf,
            indent_style: IndentStyle::Spaces(4),
            language_override: None,
            read_only: false,
        }],
    };

    state.save_default().unwrap();
    assert!(expected_path.is_file());
    let reloaded = SessionState::load_default().expect("saved portable session");
    assert_eq!(reloaded, state);
}

#[test]
fn save_default_and_load_default_roundtrip_in_isolated_portable_dir() {
    let exe = std::env::current_exe().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let child_exe = tmp.path().join(exe.file_name().unwrap());
    fs::copy(&exe, &child_exe).unwrap();
    fs::write(tmp.path().join("textcrag.portable"), "").unwrap();

    let mut cmd = std::process::Command::new(&child_exe);
    crate::apply_no_window(&mut cmd);
    let output = cmd
        .env(PORTABLE_SESSION_CHILD_ENV, "1")
        .arg("--exact")
        .arg("session::tests::portable_session_save_and_load_default_child")
        .arg("--nocapture")
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "portable session child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
