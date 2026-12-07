use super::*;
use std::fs;
use std::time::{Duration, Instant};

#[test]
fn rebuild_sync_update_file_delete_and_search_files() {
    let tmp = tempfile::tempdir().unwrap();
    let sub = tmp.path().join("src");
    let nested_target = sub.join("com").join("acme").join("target");
    let root_target = tmp.path().join("target");
    fs::create_dir_all(&nested_target).unwrap();
    fs::create_dir_all(&root_target).unwrap();

    let a_rs = sub.join("alpha.rs");
    let b_py = sub.join("beta.py");
    let nested_java = nested_target.join("Deploy.java");
    let log_file = tmp.path().join("notes.log");
    let ignored = root_target.join("gen.rs");

    fs::write(&a_rs, "pub struct AlphaWidget {}\n").unwrap();
    fs::write(&b_py, "class Outer:\n    pass\n").unwrap();
    fs::write(&nested_java, "class Deploy {}\n").unwrap();
    fs::write(&log_file, "2026 INFO hello\n").unwrap();
    fs::write(&ignored, "pub struct Ignored {}\n").unwrap();

    let idx = WorkspaceIndex::new();
    // update_file before any root is set is a safe no-op
    idx.update_file(&a_rs);
    assert_eq!(idx.file_count(), 0);
    assert!(!idx.is_indexing());

    idx.rebuild_sync(tmp.path());
    let epoch_after_rebuild = idx.epoch();
    assert!(epoch_after_rebuild >= 1);
    // root target/ ignored, nested src/com/acme/target/Deploy.java preserved!
    assert_eq!(idx.file_count(), 4);
    assert_eq!(idx.all_files().len(), 4);
    assert_eq!(idx.search_files("Deploy", 5).len(), 1);
    assert!(idx.search_files("gen.rs", 5).is_empty());

    // search_files limit == 0 and partial selection truncation
    assert!(idx.search_files("a", 0).is_empty());
    assert_eq!(idx.search_files("", 1).len(), 1);

    // search_files matches both filename (boosted) and relative path
    let f_name = idx.search_files("alpha", 10);
    assert_eq!(f_name.len(), 1);
    assert_eq!(f_name[0].0.file_name, "alpha.rs");
    let f_rel = idx.search_files("src/beta", 10);
    assert_eq!(f_rel.len(), 1);
    assert_eq!(f_rel[0].0.rel_path, "src/beta.py");

    // Incremental update_file adds a new file
    let c_ts = sub.join("gamma.ts");
    fs::write(&c_ts, "export const x = 1;\n").unwrap();
    idx.update_file(&c_ts);
    let epoch_after_update = idx.epoch();
    assert!(epoch_after_update > epoch_after_rebuild);
    assert_eq!(idx.file_count(), 5);
    assert_eq!(idx.search_files("gamma", 5).len(), 1);

    // Deleting a file and calling update_file removes it while keeping others valid
    fs::remove_file(&a_rs).unwrap();
    idx.update_file(&a_rs);
    assert!(idx.epoch() > epoch_after_update);
    assert_eq!(idx.file_count(), 4);
    assert!(idx.search_files("alpha.rs", 5).is_empty());
}

#[test]
fn rebuild_async_completes_and_indexes_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("async_mod.rs");
    fs::write(&file, "pub fn async_hello() {}\n").unwrap();

    let idx = WorkspaceIndex::new();
    idx.rebuild_async(tmp.path().to_path_buf());
    let deadline = Instant::now() + Duration::from_secs(5);
    while idx.is_indexing() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!idx.is_indexing());
    assert_eq!(idx.file_count(), 1);
    assert_eq!(idx.search_files("async_mod", 5).len(), 1);
}

#[test]
fn update_file_enforces_root_containment_ignores_and_epoch_mutability_and_target_root() {
    let outer = tempfile::tempdir().unwrap();
    // Workspace root literally named `target` must still be indexed (depth 0 guard)
    let ws_root = outer.path().join("target");
    let git_dir = ws_root.join(".git");
    let nm_dir = ws_root.join("node_modules").join("pkg");
    let depth1_target = ws_root.join("target");
    fs::create_dir_all(&git_dir).unwrap();
    fs::create_dir_all(&nm_dir).unwrap();
    fs::create_dir_all(&depth1_target).unwrap();

    let kept = ws_root.join("main.rs");
    let outside = outer.path().join("outside.rs");
    let git_file = git_dir.join("HEAD");
    let nm_file = nm_dir.join("index.js");
    let ignored_target = depth1_target.join("build.rs");

    fs::write(&kept, "fn main() {}\n").unwrap();
    fs::write(&outside, "fn outside() {}\n").unwrap();
    fs::write(&git_file, "ref: refs/heads/main\n").unwrap();
    fs::write(&nm_file, "export {};\n").unwrap();
    fs::write(&ignored_target, "fn gen() {}\n").unwrap();

    let idx = WorkspaceIndex::new();
    idx.rebuild_sync(&ws_root);
    assert_eq!(idx.file_count(), 1);
    assert_eq!(idx.search_files("main.rs", 5).len(), 1);
    let epoch0 = idx.epoch();

    // Outside workspace root -> ignored, epoch unchanged
    idx.update_file(&outside);
    assert_eq!(idx.file_count(), 1);
    assert_eq!(idx.epoch(), epoch0);

    // Ignored directories (.git, node_modules, depth-1 target) -> ignored, epoch unchanged
    idx.update_file(&git_file);
    idx.update_file(&nm_file);
    idx.update_file(&ignored_target);
    assert_eq!(idx.file_count(), 1);
    assert_eq!(idx.epoch(), epoch0);

    // Nonexistent path not in index -> no-op, epoch unchanged
    idx.update_file(&ws_root.join("missing.rs"));
    assert_eq!(idx.file_count(), 1);
    assert_eq!(idx.epoch(), epoch0);
}
