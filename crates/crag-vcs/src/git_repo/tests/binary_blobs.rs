use super::{commit_whole, init_configured_repo};
use crate::git_cli::run_git_stdout;
use crate::git_repo::FileVcsStatus;
use std::fs;

fn sample_binary_png_v1() -> Vec<u8> {
    // Authentic PNG header (`\x89PNG\r\n\x1a\n`) plus embedded NUL and high bytes to catch any
    // lossy UTF-8 decoding or CRLF normalization bugs.
    vec![
        0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n', 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
        b'D', b'R', 0x00, 0x00, 0x00, 0x10, 0xFF, 0xFE, 0x00, 0x01,
    ]
}

fn sample_binary_png_v2() -> Vec<u8> {
    vec![
        0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n', 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
        b'D', b'R', 0x00, 0x00, 0x00, 0x20, 0xAA, 0xBB, 0x00, 0x02, 0xCC,
    ]
}

#[test]
fn raw_binary_blob_helpers_preserve_exact_bytes_across_add_modify_rename_delete() {
    let (dir, ws) = init_configured_repo();
    let v1 = sample_binary_png_v1();
    let v2 = sample_binary_png_v2();

    let img_path = dir.path().join("logo.png");
    fs::write(&img_path, &v1).unwrap();
    let oid_add = commit_whole(&ws, &["logo.png"], "add binary png");

    // 1. Added commit diff: old=None, new=Some(v1)
    let add_diff = ws
        .commit_file_raw_diff_details(&oid_add, "logo.png")
        .unwrap();
    assert_eq!(add_diff.status, FileVcsStatus::Added);
    assert_eq!(add_diff.old_bytes, None);
    assert_eq!(add_diff.new_bytes.as_deref(), Some(v1.as_slice()));
    assert_eq!(
        ws.read_raw_file_at_commit(&oid_add, "logo.png")
            .unwrap()
            .as_deref(),
        Some(v1.as_slice())
    );
    assert_eq!(
        ws.head_file_raw_bytes(&img_path).as_deref(),
        Some(v1.as_slice())
    );

    // 2. Modified commit diff: old=Some(v1), new=Some(v2)
    fs::write(&img_path, &v2).unwrap();
    let oid_mod = commit_whole(&ws, &["logo.png"], "modify binary png");
    let mod_diff = ws
        .commit_file_raw_diff_details(&oid_mod, "logo.png")
        .unwrap();
    assert_eq!(mod_diff.status, FileVcsStatus::Modified);
    assert_eq!(mod_diff.old_bytes.as_deref(), Some(v1.as_slice()));
    assert_eq!(mod_diff.new_bytes.as_deref(), Some(v2.as_slice()));

    // 3. Staged rename resolves HEAD raw bytes and original HEAD path before commit
    let renamed_path = dir.path().join("brand.png");
    run_git_stdout(dir.path(), ["mv", "logo.png", "brand.png"]).unwrap();
    assert_eq!(
        ws.head_file_raw_bytes(&renamed_path).as_deref(),
        Some(v2.as_slice())
    );
    assert_eq!(
        ws.head_file_raw_bytes_with_path(&renamed_path),
        Some(("logo.png".to_string(), v2.clone()))
    );
    run_git_stdout(dir.path(), ["commit", "-m", "rename png"]).unwrap();
    assert_eq!(
        ws.head_file_raw_bytes_with_path(&renamed_path),
        Some(("brand.png".to_string(), v2.clone()))
    );

    // Text commit diff & read_file_at_commit delegation stays exact for UTF-8 files
    let txt_path = dir.path().join("notes.txt");
    fs::write(&txt_path, "line1\n").unwrap();
    let oid_txt1 = commit_whole(&ws, &["notes.txt"], "add notes");
    fs::write(&txt_path, "line1\nline2\n").unwrap();
    let oid_txt2 = commit_whole(&ws, &["notes.txt"], "edit notes");
    let txt_diff = ws.commit_file_diff_details(&oid_txt2, "notes.txt").unwrap();
    assert_eq!(txt_diff.old_text, "line1\n");
    assert_eq!(txt_diff.new_text, "line1\nline2\n");
    assert_eq!(
        ws.read_file_at_commit(&oid_txt1, "notes.txt").unwrap(),
        Some("line1\n".to_string())
    );

    // 4. Deleted commit diff: old=Some(v2), new=None
    run_git_stdout(dir.path(), ["rm", "brand.png"]).unwrap();
    run_git_stdout(dir.path(), ["commit", "-m", "delete png"]).unwrap();
    let oid_del = super::head_oid(dir.path());
    let del_diff = ws
        .commit_file_raw_diff_details(&oid_del, "brand.png")
        .unwrap();
    assert_eq!(del_diff.status, FileVcsStatus::Deleted);
    assert_eq!(del_diff.old_bytes.as_deref(), Some(v2.as_slice()));
    assert_eq!(del_diff.new_bytes, None);
    assert_eq!(
        ws.read_raw_file_at_commit(&oid_del, "brand.png").unwrap(),
        None
    );
}
