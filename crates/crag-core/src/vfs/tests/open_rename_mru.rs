use super::super::*;
use super::make_dirty;
use crate::config::AppConfig;
use crate::path_utils::strip_windows_verbatim_prefix;
use notify::{Event, EventKind};
use std::fs;

#[test]
fn open_dedup_untitled_queries_and_missing_file_error() {
    let tmp = tempfile::tempdir().unwrap();
    let f1 = tmp.path().join("a.txt");
    let f2 = tmp.path().join("b.txt");
    fs::write(&f1, "alpha").unwrap();
    fs::write(&f2, "beta").unwrap();

    let mut vfs = WorkspaceVfs::default();
    let u_id = vfs.new_untitled("Untitled-1", "scratch");
    assert_eq!(vfs.get(u_id).unwrap().text(), "scratch");

    let id1 = vfs.open_file(&f1).unwrap();
    let id2 = vfs.open_file(&f2).unwrap();
    assert_ne!(id1, id2);
    // Re-opening f1 returns same BufferId and floats f1 to front of recent_files
    assert_eq!(vfs.open_file(&f1).unwrap(), id1);
    assert_eq!(vfs.id_for_path(&f1), Some(id1));
    assert_eq!(vfs.recent_files()[0], canonicalize_loose(&f1));
    assert_eq!(vfs.recent_files()[1], canonicalize_loose(&f2));

    assert_eq!(vfs.all_ids().len(), 3);
    assert_eq!(vfs.iter().count(), 3);

    // Missing file returns Err
    assert!(vfs.open_file(&tmp.path().join("missing.txt")).is_err());
}

#[test]
fn closed_tabs_mru_cap_and_recent_files_cap() {
    let mut vfs = WorkspaceVfs::new();
    assert_eq!(vfs.pop_closed_tab(), None);

    // Push 60 closed tabs -> capped at 50, LIFO pop
    for i in 0..60 {
        vfs.record_closed_path(PathBuf::from(format!("tab-{i}.txt")));
    }
    // Re-recording an older path moves it to the top (most recently closed)
    vfs.record_closed_path(PathBuf::from("tab-15.txt"));
    assert_eq!(vfs.pop_closed_tab(), Some(PathBuf::from("tab-15.txt")));
    assert_eq!(vfs.pop_closed_tab(), Some(PathBuf::from("tab-59.txt")));

    let mut remaining = 0;
    while vfs.pop_closed_tab().is_some() {
        remaining += 1;
    }
    assert_eq!(remaining, 48);

    // Recent files capped at 100
    for i in 0..120 {
        vfs.touch_recent(PathBuf::from(format!("recent-{i}.txt")));
    }
    assert_eq!(vfs.recent_files().len(), 100);
    assert_eq!(vfs.recent_files()[0], PathBuf::from("recent-119.txt"));
    assert_eq!(vfs.recent_files()[99], PathBuf::from("recent-20.txt"));
}

#[test]
fn rename_path_after_disk_rename_updates_buffer_recent_closed_and_conflicts() {
    let tmp = tempfile::tempdir().unwrap();
    let old_p = tmp.path().join("old.rs");
    let new_p = tmp.path().join("new.rs");
    fs::write(&old_p, "fn old() {}\n").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let id = vfs.open_file(&old_p).unwrap();
    let old_c = canonicalize_loose(&old_p);
    vfs.record_closed_path(old_c);
    // Pre-populate new_p in recent_files to verify dedup on rename
    vfs.touch_recent(canonicalize_loose(&new_p));
    // Create a conflict on old_p
    make_dirty(vfs.get_mut(id).unwrap(), "// dirty\n");
    fs::write(&old_p, "fn external() {}\n").unwrap();
    vfs.fs_tx.send(old_p.clone()).unwrap();
    let mut carets = HashMap::new();
    vfs.poll_external_changes(&mut carets);
    assert_eq!(vfs.conflicts().len(), 1);

    // Rename on disk BEFORE calling vfs.rename_path (tests canonicalize_loose parent fallback!)
    fs::rename(&old_p, &new_p).unwrap();
    vfs.rename_path(&old_p, &new_p);

    let new_c = canonicalize_loose(&new_p);
    assert_eq!(vfs.id_for_path(&old_p), None);
    assert_eq!(vfs.id_for_path(&new_p), Some(id));
    assert_eq!(vfs.get(id).unwrap().path.as_deref(), Some(new_c.as_path()));
    assert_eq!(vfs.get(id).unwrap().title, "new.rs");
    // Recent files deduplicated
    assert_eq!(
        vfs.recent_files().iter().filter(|p| **p == new_c).count(),
        1
    );
    assert_eq!(vfs.pop_closed_tab(), Some(new_c.clone()));
    assert_eq!(vfs.conflicts()[0].path, new_c);
    vfs.dismiss_conflict(id);
    assert!(vfs.conflicts().is_empty());
}

#[test]
fn rename_untracked_and_root_fallback_and_nonmatching_closed_and_conflicts() {
    let tmp = tempfile::tempdir().unwrap();
    let f1 = tmp.path().join("f1.rs");
    let f2 = tmp.path().join("f2.rs");
    fs::write(&f1, "a").unwrap();
    fs::write(&f2, "b").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let id1 = vfs.open_file(&f1).unwrap();
    let id2 = vfs.open_file(&f2).unwrap();

    let other_closed = canonicalize_loose(&f2);
    vfs.record_closed_path(other_closed.clone());

    // Queue a conflict on f2 so rename of f1 leaves f2's conflict untouched
    make_dirty(vfs.get_mut(id2).unwrap(), "_dirty");
    fs::write(&f2, "external_f2").unwrap();
    vfs.fs_tx.send(f2).unwrap();
    let mut carets = HashMap::new();
    vfs.poll_external_changes(&mut carets);
    assert_eq!(vfs.conflicts().len(), 1);

    // Rename an untracked path (not in path_to_id)
    vfs.rename_path(
        &tmp.path().join("not_open.rs"),
        &tmp.path().join("still_not_open.rs"),
    );

    // Rename f1 to a path without file_name (root `/`) -> keeps previous title
    vfs.rename_path(&f1, Path::new("/"));
    assert_eq!(vfs.get(id1).unwrap().title, "f1.rs");
    // Unrelated closed_tabs and conflicts remain intact
    assert_eq!(vfs.pop_closed_tab(), Some(other_closed));
    assert_eq!(vfs.conflicts()[0].buffer_id, id2);
}

#[test]
fn unc_verbatim_stripping_watch_filter_remove_buffer_and_save_buffer_as() {
    // Windows verbatim prefix stripping preserves UNC \\server\share paths
    assert_eq!(
        strip_windows_verbatim_prefix(r"\\?\UNC\wsl.localhost\Ubuntu\home\a.rs"),
        PathBuf::from(r"\\wsl.localhost\Ubuntu\home\a.rs")
    );
    assert_eq!(
        strip_windows_verbatim_prefix(r"\\?\C:\Projects\TextCrag\lib.rs"),
        PathBuf::from(r"C:\Projects\TextCrag\lib.rs")
    );
    assert_eq!(
        strip_windows_verbatim_prefix(r"C:\plain\path.rs"),
        PathBuf::from(r"C:\plain\path.rs")
    );

    // Ignored watcher directories (.git, target, node_modules) are filtered out
    assert!(is_ignored_watch_path(Path::new("/repo/.git/index")));
    assert!(is_ignored_watch_path(Path::new("/repo/target/debug/app")));
    assert!(is_ignored_watch_path(Path::new(
        "/repo/node_modules/pkg/a.js"
    )));
    assert!(!is_ignored_watch_path(Path::new("/repo/src/main.rs")));
    assert!(!is_ignored_watch_path_under(
        Some(Path::new("/Users/dev/target/app")),
        Path::new("/Users/dev/target/app/src/main.rs")
    ));
    assert!(is_ignored_watch_path_under(
        Some(Path::new("/Users/dev/target/app")),
        Path::new("/Users/dev/target/app/target/debug/bin")
    ));

    let (tx, rx) = unbounded();
    let ignored_ev = Event::new(EventKind::Modify(notify::event::ModifyKind::Any))
        .add_path(PathBuf::from("/repo/target/debug/app.exe"));
    handle_fs_event(Ok(ignored_ev), &tx);
    assert!(rx.try_recv().is_err());

    // save_buffer_as & remove_buffer maintain path_to_id and buffer map
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("saved_as.rs");
    let mut vfs = WorkspaceVfs::new();
    let uid = vfs.new_untitled("Untitled", "fn main() {}");
    let mut carets = CaretSet::single(0);
    let cfg = AppConfig {
        ensure_final_newline: false,
        ..Default::default()
    };

    let ev = vfs
        .save_buffer_as(uid, dest.clone(), &cfg, &mut carets)
        .unwrap();
    assert_eq!(ev.buffer_id, uid);
    assert_eq!(vfs.id_for_path(&dest), Some(uid));
    assert_eq!(fs::read_to_string(&dest).unwrap(), "fn main() {}");

    // remove_buffer cleans up both buffers and path_to_id
    assert!(vfs.remove_buffer(uid).is_some());
    assert!(vfs.get(uid).is_none());
    assert_eq!(vfs.id_for_path(&dest), None);
}

#[test]
fn rename_directory_remaps_open_descendants_without_affecting_siblings() {
    let tmp = tempfile::tempdir().unwrap();
    let dir_dest = tmp.path().join("dest");
    let dir_nested = dir_dest.join("nested");
    let dir_sibling = tmp.path().join("dest2");
    fs::create_dir_all(&dir_nested).unwrap();
    fs::create_dir_all(&dir_sibling).unwrap();

    let f_top = dir_dest.join("relocated.txt");
    let f_deep = dir_nested.join("deep.txt");
    let f_closed = dir_dest.join("closed.txt");
    let f_sib = dir_sibling.join("keep.txt");
    fs::write(&f_top, "top_v1").unwrap();
    fs::write(&f_deep, "deep_v1").unwrap();
    fs::write(&f_closed, "closed_v1").unwrap();
    fs::write(&f_sib, "sib_v1").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let id_top = vfs.open_file(&f_top).unwrap();
    let id_deep = vfs.open_file(&f_deep).unwrap();
    let id_sib = vfs.open_file(&f_sib).unwrap();
    make_dirty(vfs.get_mut(id_top).unwrap(), "_unsaved");
    vfs.record_closed_path(canonicalize_loose(&f_closed));
    vfs.conflicts.push(BufferConflict {
        buffer_id: id_top,
        path: canonicalize_loose(&f_top),
        disk_text: "ext".into(),
        disk_snapshot: DiskSnapshot::from_bytes_and_meta(b"top_v1", None),
    });

    let dir_renamed = tmp.path().join("renamed-dest");
    fs::rename(&dir_dest, &dir_renamed).unwrap();
    vfs.rename_path(&dir_dest, &dir_renamed);

    let new_top = canonicalize_loose(&dir_renamed.join("relocated.txt"));
    let new_deep = canonicalize_loose(&dir_renamed.join("nested").join("deep.txt"));
    let new_closed = canonicalize_loose(&dir_renamed.join("closed.txt"));
    let canon_sib = canonicalize_loose(&f_sib);

    assert_eq!(vfs.id_for_path(&f_top), None);
    assert_eq!(vfs.id_for_path(&new_top), Some(id_top));
    assert_eq!(vfs.id_for_path(&new_deep), Some(id_deep));
    assert_eq!(vfs.id_for_path(&canon_sib), Some(id_sib));
    assert_eq!(
        vfs.get(id_top).unwrap().path.as_deref(),
        Some(new_top.as_path())
    );
    assert_eq!(
        vfs.get(id_deep).unwrap().path.as_deref(),
        Some(new_deep.as_path())
    );
    assert_eq!(
        vfs.get(id_sib).unwrap().path.as_deref(),
        Some(canon_sib.as_path())
    );
    assert!(vfs.get(id_top).unwrap().is_dirty());
    assert!(vfs.recent_files().contains(&new_top));
    assert!(vfs.recent_files().contains(&new_deep));
    assert_eq!(vfs.conflicts()[0].path, new_top);
    assert_eq!(vfs.pop_closed_tab().as_deref(), Some(new_closed.as_path()));

    // Dismissing the queued conflict allows saving the dirty descendant to renamed-dest
    // without recreating old dest
    vfs.dismiss_conflict(id_top);
    let cfg = AppConfig {
        ensure_final_newline: false,
        ..Default::default()
    };
    let mut carets = CaretSet::single(0);
    vfs.save_buffer(id_top, &cfg, &mut carets, "Save", false)
        .unwrap();
    assert!(!dir_dest.exists());
    assert_eq!(
        fs::read_to_string(dir_renamed.join("relocated.txt")).unwrap(),
        "top_v1_unsaved"
    );
}

#[test]
fn rename_path_clears_displaced_conflicts_and_id_for_canonical_path_matches() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src.txt");
    let dst = tmp.path().join("dst.txt");
    fs::write(&src, "src_v1\n").unwrap();
    fs::write(&dst, "dst_v1\n").unwrap();

    let mut vfs = WorkspaceVfs::new();
    let id_src = vfs.open_file(&src).unwrap();
    let id_dst = vfs.open_file(&dst).unwrap();

    let canon_dst = canonicalize_loose(&dst);
    assert_eq!(vfs.id_for_canonical_path(&canon_dst), Some(id_dst));

    // Queue an active conflict on `dst` (which is clean and will be evicted on displacement).
    fs::write(&dst, "dst_external\n").unwrap();
    vfs.queue_conflict_from_disk(id_dst);
    assert!(vfs.has_conflict(id_dst));

    vfs.rename_path(&src, &dst);
    assert_eq!(vfs.id_for_canonical_path(&canon_dst), Some(id_src));
    assert!(!vfs.has_conflict(id_dst));
    assert!(!vfs.has_dismissed_conflict(id_dst));
    assert!(vfs.conflicts().is_empty());
}
