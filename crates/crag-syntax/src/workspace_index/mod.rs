//! Non-blocking Workspace File Index powering Search All
//! and `Ctrl+Shift+N` (Go to File) without reading file contents during directory walks.

use crate::fuzzy::{fuzzy_match, FuzzyMatch};
use crag_lang::LanguageId;
use ignore::WalkBuilder;
use parking_lot::RwLock;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const MAX_INDEXED_FILES: usize = 250_000;

#[derive(Debug, Clone)]
pub struct IndexedFile {
    pub path: PathBuf,
    pub rel_path: String,
    pub file_name: String,
    pub language: LanguageId,
}

#[derive(Debug, Default)]
struct IndexData {
    root: Option<PathBuf>,
    canonical_root: Option<PathBuf>,
    files: Arc<Vec<IndexedFile>>,
    indexing: bool,
    epoch: u64,
}

#[derive(Clone, Default)]
pub struct WorkspaceIndex {
    inner: Arc<RwLock<IndexData>>,
    generation: Arc<AtomicU64>,
}

impl WorkspaceIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_indexing(&self) -> bool {
        self.inner.read().indexing
    }

    pub fn epoch(&self) -> u64 {
        self.inner.read().epoch
    }

    pub fn file_count(&self) -> usize {
        self.inner.read().files.len()
    }

    #[cfg(test)]
    pub(crate) fn all_files(&self) -> Vec<IndexedFile> {
        self.inner.read().files.as_ref().clone()
    }

    /// Spawns a non-blocking background thread to walk & index file paths using `ignore`.
    pub fn rebuild_async(&self, root: PathBuf) {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let canonical_root = canonicalize_best_effort(&root);
        {
            let mut w = self.inner.write();
            w.root = Some(root.clone());
            w.canonical_root = Some(canonical_root);
            w.indexing = true;
        }
        let shared = self.clone();
        std::thread::spawn(move || {
            shared.rebuild_with_gen(&root, Some(gen));
        });
    }

    /// Synchronously walks and indexes `root` (also used by tests and `--self-test`).
    pub fn rebuild_sync(&self, root: &Path) {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.rebuild_with_gen(root, Some(gen));
    }

    fn rebuild_with_gen(&self, root: &Path, expected_gen: Option<u64>) {
        let mut files: Vec<IndexedFile> = Vec::new();
        let walker = WalkBuilder::new(root)
            .hidden(false)
            .git_ignore(true)
            .git_global(true)
            .filter_entry(|e| {
                if e.depth() == 0 {
                    return true;
                }
                let name = e.file_name().to_string_lossy();
                if name == ".git" || name == "node_modules" {
                    return false;
                }
                if e.depth() == 1 && name == "target" {
                    return false;
                }
                true
            })
            .build();

        for entry in walker.flatten() {
            if let Some(gen) = expected_gen {
                if self.generation.load(Ordering::SeqCst) != gen {
                    return;
                }
            }
            if entry.file_type().is_some_and(|t| t.is_file()) {
                files.push(index_single_path(root, entry.path()));
                if files.len() >= MAX_INDEXED_FILES {
                    break;
                }
            }
        }

        let canonical_root = canonicalize_best_effort(root);
        let mut w = self.inner.write();
        if let Some(gen) = expected_gen {
            if self.generation.load(Ordering::SeqCst) != gen {
                return;
            }
        }
        w.root = Some(root.to_path_buf());
        w.canonical_root = Some(canonical_root);
        w.files = Arc::new(files);
        w.indexing = false;
        w.epoch = w.epoch.wrapping_add(1);
    }

    /// Incrementally updates a single file path in the index, or removes it if deleted.
    ///
    /// Enforces workspace root containment, ignore rules (`.git`, `node_modules`, depth-1 `target`),
    /// and `MAX_INDEXED_FILES`, and only bumps `epoch` when the index is actually mutated.
    pub fn update_file(&self, path: &Path) {
        let (root, canonical_root) = {
            let r = self.inner.read();
            match (r.root.clone(), r.canonical_root.clone()) {
                (Some(root), Some(croot)) => (root, croot),
                _ => return,
            }
        };

        let canon_path = canonicalize_best_effort(path);
        let Ok(rel) = canon_path.strip_prefix(&canonical_root) else {
            return;
        };
        let normalized_path = root.join(rel);

        if !path.is_file() || is_ignored_rel_path(rel) {
            let mut w = self.inner.write();
            if w.root.as_deref() != Some(root.as_path()) {
                return;
            }
            if let Some(removed_pos) = w
                .files
                .iter()
                .position(|x| x.path == normalized_path || x.path == path)
            {
                Arc::make_mut(&mut w.files).remove(removed_pos);
                w.epoch = w.epoch.wrapping_add(1);
            }
            return;
        }

        let f = index_single_path(&root, &normalized_path);
        let mut w = self.inner.write();
        if w.root.as_deref() != Some(root.as_path()) {
            return;
        }
        if let Some(existing_pos) = w
            .files
            .iter()
            .position(|x| x.path == normalized_path || x.path == path)
        {
            Arc::make_mut(&mut w.files)[existing_pos] = f;
            w.epoch = w.epoch.wrapping_add(1);
        } else if w.files.len() < MAX_INDEXED_FILES {
            Arc::make_mut(&mut w.files).push(f);
            w.epoch = w.epoch.wrapping_add(1);
        }
    }

    pub fn search_files(&self, query: &str, limit: usize) -> Vec<(IndexedFile, FuzzyMatch)> {
        if limit == 0 {
            return Vec::new();
        }
        let files = Arc::clone(&self.inner.read().files);
        let mut matches: Vec<(usize, FuzzyMatch)> = files
            .iter()
            .enumerate()
            .filter_map(|(idx, f)| {
                let fm = fuzzy_match(query, &f.file_name)
                    .map(|mut m| {
                        m.score += 120;
                        m
                    })
                    .or_else(|| fuzzy_match(query, &f.rel_path));
                fm.map(|m| (idx, m))
            })
            .collect();
        let cmp = |a: &(usize, FuzzyMatch), b: &(usize, FuzzyMatch)| {
            b.1.score
                .cmp(&a.1.score)
                .then_with(|| files[a.0].rel_path.cmp(&files[b.0].rel_path))
        };
        if matches.len() > limit {
            matches.select_nth_unstable_by(limit, cmp);
            matches.truncate(limit);
        }
        matches.sort_by(cmp);
        matches
            .into_iter()
            .map(|(idx, m)| (files[idx].clone(), m))
            .collect()
    }
}

fn canonicalize_best_effort(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if let Ok(canon_parent) = std::fs::canonicalize(parent) {
            return canon_parent.join(name);
        }
    }
    path.to_path_buf()
}

fn is_ignored_rel_path(rel: &Path) -> bool {
    for (idx, comp) in rel.components().enumerate() {
        if let Component::Normal(os) = comp {
            let name = os.to_string_lossy();
            if name == ".git" || name == "node_modules" {
                return true;
            }
            if idx == 0 && name == "target" {
                return true;
            }
        }
    }
    false
}

fn index_single_path(root: &Path, path: &Path) -> IndexedFile {
    let rel_path = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    let file_name = path
        .file_name()
        .map_or_else(|| rel_path.clone(), |s| s.to_string_lossy().into_owned());
    let language = LanguageId::detect(Some(path), "");

    IndexedFile {
        path: path.to_path_buf(),
        rel_path,
        file_name,
        language,
    }
}

#[cfg(test)]
mod tests;
