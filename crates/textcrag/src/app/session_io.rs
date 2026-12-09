//! Hot-Exit workspace session capture, persistence, and restoration for [`TextCragApp`].
//!
//! Pure tree-serialization and metadata helpers are separated from UI state orchestration
//! so they can be unit-tested independently of `egui`.

use super::TextCragApp;
use crate::widgets::editor_viewport::EditorViewState;
use crate::widgets::tabs_and_splits::{EditorTab, SplitNode, TabGroup, TabKind};
use crag_core::{
    BufferId, Caret, CaretSet, Hash128, SessionBuffer, SessionDiskBaseline, SessionSplitNode,
    SessionState, SessionTab, SessionTabGroup, TextBuffer, WorkspaceVfs, SESSION_SCHEMA_VERSION,
};
use std::collections::{HashMap, HashSet};

/// Serializes a split tree and its referenced open buffers into a Hot-Exit payload.
#[cfg(test)]
pub(super) fn serialize_split_tree(
    node: &SplitNode,
    vfs: &WorkspaceVfs,
) -> (SessionSplitNode, Vec<SessionBuffer>) {
    let empty = HashSet::new();
    serialize_split_tree_with_options(node, vfs, false, &empty)
}

/// Serializes a split tree and its referenced open buffers into a Hot-Exit payload,
/// optionally stripping unsaved edits and untitled drafts when discarding on exit,
/// and skipping transient/ephemeral buffers in `excluded_buffers`.
pub(super) fn serialize_split_tree_with_options(
    node: &SplitNode,
    vfs: &WorkspaceVfs,
    discard_dirty: bool,
    excluded_buffers: &HashSet<BufferId>,
) -> (SessionSplitNode, Vec<SessionBuffer>) {
    let mut id_map: HashMap<BufferId, u64> = HashMap::new();
    let mut buffers: Vec<SessionBuffer> = Vec::new();
    let mut next_sbid = 1u64;

    fn serialize_node(
        node: &SplitNode,
        vfs: &WorkspaceVfs,
        discard_dirty: bool,
        excluded_buffers: &HashSet<BufferId>,
        id_map: &mut HashMap<BufferId, u64>,
        buffers: &mut Vec<SessionBuffer>,
        next_sbid: &mut u64,
    ) -> SessionSplitNode {
        match node {
            SplitNode::Leaf(g) => {
                let mut tabs = Vec::new();
                let mut new_active = 0usize;
                for (idx, t) in g.tabs.iter().enumerate() {
                    let Some(bid) = t.buffer_id() else {
                        continue;
                    };
                    if excluded_buffers.contains(&bid) {
                        continue;
                    }
                    let Some(buf) = vfs.get(bid) else {
                        continue;
                    };
                    if discard_dirty && buf.path.is_none() {
                        continue;
                    }
                    let sbid = *id_map.entry(bid).or_insert_with(|| {
                        let assigned = *next_sbid;
                        *next_sbid += 1;
                        let dirty_text = if !discard_dirty && (buf.path.is_none() || buf.is_dirty())
                        {
                            Some(buf.text())
                        } else {
                            None
                        };
                        let disk_baseline =
                            if !discard_dirty && buf.path.is_some() && buf.is_dirty() {
                                buf.disk_snapshot
                                    .as_ref()
                                    .map(SessionDiskBaseline::from_snapshot)
                            } else {
                                None
                            };
                        buffers.push(SessionBuffer {
                            session_buf_id: assigned,
                            path: buf.path.clone(),
                            title: buf.title.clone(),
                            dirty_text,
                            disk_baseline,
                            encoding: buf.encoding,
                            utf16_bom: buf.utf16_bom,
                            line_ending: buf.line_ending,
                            indent_style: buf.indent_style,
                            language_override: buf.language_override.clone(),
                            read_only: buf.read_only,
                        });
                        assigned
                    });
                    if idx == g.active_index {
                        new_active = tabs.len();
                    }
                    let mut collapsed_folds: Vec<usize> =
                        t.view.collapsed_folds.iter().copied().collect();
                    collapsed_folds.sort_unstable();
                    tabs.push(SessionTab {
                        session_buf_id: sbid,
                        carets: t
                            .view
                            .carets
                            .as_slice()
                            .iter()
                            .map(|c| (c.anchor, c.head))
                            .collect(),
                        primary_caret: t.view.carets.primary_index(),
                        scroll_y: t.view.scroll_y,
                        scroll_x: t.view.scroll_x,
                        collapsed_folds,
                    });
                }
                SessionSplitNode::Leaf(SessionTabGroup {
                    id: g.id,
                    active_index: new_active.min(tabs.len().saturating_sub(1)),
                    tabs,
                })
            }
            SplitNode::Branch {
                horizontal,
                ratio,
                left,
                right,
            } => SessionSplitNode::Branch {
                horizontal: *horizontal,
                ratio: *ratio,
                left: Box::new(serialize_node(
                    left,
                    vfs,
                    discard_dirty,
                    excluded_buffers,
                    id_map,
                    buffers,
                    next_sbid,
                )),
                right: Box::new(serialize_node(
                    right,
                    vfs,
                    discard_dirty,
                    excluded_buffers,
                    id_map,
                    buffers,
                    next_sbid,
                )),
            },
        }
    }

    let splits = serialize_node(
        node,
        vfs,
        discard_dirty,
        excluded_buffers,
        &mut id_map,
        &mut buffers,
        &mut next_sbid,
    );
    (splits, buffers)
}

/// Deserializes a Hot-Exit split tree using `sbid_to_bid`, clamping carets, scroll offsets,
/// split ratios, and active tab indices. Returns `(splits, max_group_id, next_tick)`.
pub(super) fn deserialize_split_tree(
    snode: SessionSplitNode,
    vfs: &WorkspaceVfs,
    sbid_to_bid: &HashMap<u64, BufferId>,
    start_tick: u64,
) -> (SplitNode, u64, u64) {
    let mut max_gid = 1u64;
    let mut tick = start_tick;

    fn deserialize_node(
        snode: SessionSplitNode,
        vfs: &WorkspaceVfs,
        sbid_to_bid: &HashMap<u64, BufferId>,
        max_gid: &mut u64,
        tick: &mut u64,
    ) -> SplitNode {
        match snode {
            SessionSplitNode::Leaf(sg) => {
                *max_gid = (*max_gid).max(sg.id);
                let mut group = TabGroup::new(sg.id);
                for st in sg.tabs {
                    let Some(&bid) = sbid_to_bid.get(&st.session_buf_id) else {
                        continue;
                    };
                    let max_ch = vfs.get(bid).map_or(0, TextBuffer::len_chars);
                    let mut carets = if st.carets.is_empty() {
                        CaretSet::single(0)
                    } else {
                        let list: Vec<Caret> = st
                            .carets
                            .into_iter()
                            .map(|(a, h)| Caret::selection(a.min(max_ch), h.min(max_ch)))
                            .collect();
                        CaretSet::from_carets(list, st.primary_caret, false)
                    };
                    carets.clamp(max_ch);
                    let mut view = EditorViewState::default();
                    view.carets = carets;
                    view.scroll_y = st.scroll_y.max(0.0);
                    view.scroll_x = st.scroll_x.max(0.0);
                    view.collapsed_folds = st.collapsed_folds.into_iter().collect();
                    view.carets.clamp(max_ch);
                    *tick += 1;
                    group.tabs.push(EditorTab {
                        kind: TabKind::Buffer(bid),
                        last_used_tick: *tick,
                        view,
                    });
                }
                group.active_index = sg.active_index.min(group.tabs.len().saturating_sub(1));
                SplitNode::Leaf(group)
            }
            SessionSplitNode::Branch {
                horizontal,
                ratio,
                left,
                right,
            } => SplitNode::Branch {
                horizontal,
                ratio: ratio.clamp(0.15, 0.85),
                left: Box::new(deserialize_node(*left, vfs, sbid_to_bid, max_gid, tick)),
                right: Box::new(deserialize_node(*right, vfs, sbid_to_bid, max_gid, tick)),
            },
        }
    }

    let splits = deserialize_node(snode, vfs, sbid_to_bid, &mut max_gid, &mut tick);
    (splits, max_gid, tick)
}

/// Resolves which split group should become active after restoring `splits`.
pub(super) fn resolve_restored_active_group(
    splits: &SplitNode,
    requested_active_group_id: u64,
) -> Option<u64> {
    if splits.find_group(requested_active_group_id).is_some() {
        Some(requested_active_group_id)
    } else {
        let mut ids = Vec::new();
        splits.group_ids(&mut ids);
        ids.first().copied()
    }
}

/// Returns `true` when `session` contains a project root or at least one buffer to restore.
pub(super) fn session_has_restorable_state(session: &SessionState) -> bool {
    session.project_root.is_some() || !session.buffers.is_empty()
}

/// Copies persisted buffer metadata (`encoding`, `line_ending`, `indent_style`,
/// `language_override`, `read_only`) onto an untitled or recovered buffer.
pub(super) fn apply_restored_buffer_metadata(buf: &mut TextBuffer, sb: &SessionBuffer) {
    buf.encoding = sb.encoding;
    buf.utf16_bom = sb.utf16_bom;
    buf.line_ending = sb.line_ending;
    buf.indent_style = sb.indent_style;
    buf.language_override = sb.language_override.clone();
    buf.read_only = sb.read_only;
}

impl TextCragApp {
    /// Captures the current workspace splits, tabs, carets, scroll positions, folds,
    /// language overrides, and any dirty/untitled buffer contents for Hot-Exit persistence.
    #[cfg(test)]
    pub(crate) fn capture_session(&self) -> SessionState {
        self.capture_session_with_options(false)
    }

    pub(crate) fn capture_session_with_options(&self, discard_dirty: bool) -> SessionState {
        let (splits, buffers) = serialize_split_tree_with_options(
            &self.workspace.splits,
            &self.workspace.vfs,
            discard_dirty,
            &self.workspace.ephemeral_buffers,
        );
        SessionState {
            version: SESSION_SCHEMA_VERSION,
            project_root: self.workspace.project_root.clone(),
            active_group_id: self.workspace.active_group_id,
            splits,
            buffers,
        }
    }

    /// Restores a previously captured Hot-Exit [`SessionState`] into this app instance.
    pub(crate) fn restore_session(&mut self, session: SessionState) {
        if let Some(root) = session.project_root.filter(|p| p.is_dir()) {
            self.open_project_folder(root, false);
        }

        let mut sbid_to_bid: HashMap<u64, BufferId> = HashMap::new();
        for sb in session.buffers {
            let bid_opt = if let Some(ref path) = sb.path {
                match self.workspace.vfs.open_file(path) {
                    Ok(bid) => {
                        let is_binary_now =
                            self.workspace.vfs.get(bid).is_some_and(|b| b.is_binary);
                        if is_binary_now {
                            if let Some(ref dirty) = sb.dirty_text {
                                self.workspace.vfs.remove_buffer(bid);
                                let rec_bid = self
                                    .workspace
                                    .vfs
                                    .new_untitled(format!("{} (Recovered)", sb.title), dirty);
                                if let Some(buf) = self.workspace.vfs.get_mut(rec_bid) {
                                    apply_restored_buffer_metadata(buf, &sb);
                                }
                                Some(rec_bid)
                            } else {
                                Some(bid)
                            }
                        } else {
                            let mut queue_conflict = false;
                            if let Some(buf) = self.workspace.vfs.get_mut(bid) {
                                let cur_disk_snap = buf.disk_snapshot.clone();
                                let disk_read_only = buf.read_only;
                                if let Some(ref dirty) = sb.dirty_text {
                                    buf.read_only = false;
                                    let mut cs = CaretSet::single(0);
                                    let _ = buf.replace_all_text(dirty, &mut cs);
                                    if sb.encoding != buf.saved_encoding
                                        || sb.utf16_bom != buf.utf16_bom
                                    {
                                        buf.utf16_bom = sb.utf16_bom;
                                    }
                                    buf.encoding = sb.encoding;
                                    buf.line_ending = sb.line_ending;
                                    buf.indent_style = sb.indent_style;
                                    if let Some(saved_snap) = sb
                                        .disk_baseline
                                        .as_ref()
                                        .and_then(SessionDiskBaseline::to_snapshot)
                                    {
                                        let matches = cur_disk_snap
                                            .as_ref()
                                            .is_some_and(|cur| saved_snap.matches_current(cur));
                                        if !matches && buf.is_dirty() {
                                            buf.set_disk_snapshot(Some(saved_snap));
                                            queue_conflict = true;
                                        }
                                    } else if buf.is_dirty() {
                                        // Legacy session without a saved disk baseline: refuse silent
                                        // overwrite and surface the current disk contents as a conflict.
                                        buf.set_disk_snapshot(None);
                                        queue_conflict = true;
                                    }
                                }
                                buf.language_override = sb.language_override.clone();
                                buf.read_only = disk_read_only || sb.read_only;
                            }
                            if queue_conflict {
                                let _ = self.workspace.vfs.queue_conflict_from_disk(bid);
                            }
                            Some(bid)
                        }
                    }
                    Err(_) => {
                        if let Some(ref dirty) = sb.dirty_text {
                            let bid = self.workspace.vfs.new_untitled(sb.title.clone(), dirty);
                            if let Some(buf) = self.workspace.vfs.get_mut(bid) {
                                apply_restored_buffer_metadata(buf, &sb);
                            }
                            Some(bid)
                        } else {
                            None
                        }
                    }
                }
            } else {
                let text = sb.dirty_text.as_deref().unwrap_or("");
                let bid = self.workspace.vfs.new_untitled(sb.title.clone(), text);
                if let Some(buf) = self.workspace.vfs.get_mut(bid) {
                    apply_restored_buffer_metadata(buf, &sb);
                }
                Some(bid)
            };
            if let Some(bid) = bid_opt {
                sbid_to_bid.insert(sb.session_buf_id, bid);
                self.request_syntax_refresh(bid);
            }
        }

        let (splits, max_gid, tick) = deserialize_split_tree(
            session.splits,
            &self.workspace.vfs,
            &sbid_to_bid,
            self.workspace.tab_tick,
        );
        self.workspace.splits = splits;
        self.workspace.tab_tick = tick;
        self.workspace.next_group_id = max_gid + 1;
        if let Some(active_gid) =
            resolve_restored_active_group(&self.workspace.splits, session.active_group_id)
        {
            self.workspace.active_group_id = active_gid;
        }
        self.gc_unused_buffers();
    }

    /// Computes a deterministic 128-bit fingerprint of all state serialized by `capture_session`
    /// without cloning buffer contents or allocating intermediate vectors.
    pub(super) fn session_fingerprint(&self) -> u128 {
        fn mix_opt_str(h: &mut Hash128, s: Option<&str>) {
            match s {
                Some(v) => {
                    h.update_u64(1);
                    h.update_str(v);
                }
                None => h.update_u64(0),
            }
        }

        fn mix_opt_path(h: &mut Hash128, p: Option<&std::path::Path>) {
            match p {
                Some(v) => {
                    h.update_u64(1);
                    h.update_len_prefixed(v.as_os_str().as_encoded_bytes());
                }
                None => h.update_u64(0),
            }
        }

        fn hash_node(
            node: &SplitNode,
            vfs: &WorkspaceVfs,
            excluded_buffers: &HashSet<BufferId>,
            id_map: &mut HashMap<BufferId, u64>,
            next_sbid: &mut u64,
            h: &mut Hash128,
        ) {
            match node {
                SplitNode::Leaf(g) => {
                    h.update_u64(1);
                    h.update_u64(g.id);
                    let mut valid_count = 0usize;
                    let mut new_active = 0usize;
                    for (idx, t) in g.tabs.iter().enumerate() {
                        let Some(bid) = t.buffer_id() else {
                            continue;
                        };
                        if excluded_buffers.contains(&bid) {
                            continue;
                        }
                        let Some(buf) = vfs.get(bid) else {
                            continue;
                        };
                        if idx == g.active_index {
                            new_active = valid_count;
                        }
                        valid_count += 1;

                        let is_new = !id_map.contains_key(&bid);
                        let sbid = *id_map.entry(bid).or_insert_with(|| {
                            let assigned = *next_sbid;
                            *next_sbid += 1;
                            assigned
                        });
                        if is_new {
                            h.update_u64(sbid);
                            mix_opt_path(h, buf.path.as_deref());
                            h.update_str(&buf.title);
                            let has_text = buf.path.is_none() || buf.is_dirty();
                            h.update_u64(u64::from(has_text));
                            if has_text {
                                h.update_u64(buf.version);
                            }
                            if buf.path.is_some() && buf.is_dirty() {
                                if let Some(snap) = buf.disk_snapshot.as_ref() {
                                    h.update_u64(1);
                                    h.update_u64(snap.len);
                                    h.update_u64((snap.content_hash >> 64) as u64);
                                    h.update_u64(snap.content_hash as u64);
                                } else {
                                    h.update_u64(0);
                                }
                            }
                            h.update_u64(buf.encoding as u64);
                            h.update_u64(u64::from(buf.utf16_bom));
                            h.update_u64(buf.line_ending as u64);
                            match buf.indent_style {
                                crag_core::IndentStyle::Tabs(n) => {
                                    h.update_u64(0);
                                    h.update_u64(u64::from(n));
                                }
                                crag_core::IndentStyle::Spaces(n) => {
                                    h.update_u64(1);
                                    h.update_u64(n as u64);
                                }
                            }
                            mix_opt_str(h, buf.language_override.as_deref());
                            h.update_u64(u64::from(buf.read_only));
                        }

                        h.update_u64(sbid);
                        let carets = t.view.carets.as_slice();
                        h.update_u64(carets.len() as u64);
                        h.update_u64(t.view.carets.primary_index() as u64);
                        for c in carets {
                            h.update_u64(c.anchor as u64);
                            h.update_u64(c.head as u64);
                        }
                        h.update_u64(u64::from(t.view.scroll_y.to_bits()));
                        h.update_u64(u64::from(t.view.scroll_x.to_bits()));
                        let mut folds: Vec<usize> =
                            t.view.collapsed_folds.iter().copied().collect();
                        folds.sort_unstable();
                        h.update_u64(folds.len() as u64);
                        for f in folds {
                            h.update_u64(f as u64);
                        }
                    }
                    h.update_u64(new_active.min(valid_count.saturating_sub(1)) as u64);
                }
                SplitNode::Branch {
                    horizontal,
                    ratio,
                    left,
                    right,
                } => {
                    h.update_u64(2);
                    h.update_u64(u64::from(*horizontal));
                    h.update_u64(u64::from(ratio.to_bits()));
                    hash_node(left, vfs, excluded_buffers, id_map, next_sbid, h);
                    hash_node(right, vfs, excluded_buffers, id_map, next_sbid, h);
                }
            }
        }

        let mut h = Hash128::new();
        h.update_u64(u64::from(SESSION_SCHEMA_VERSION));
        mix_opt_path(&mut h, self.workspace.project_root.as_deref());
        h.update_u64(self.workspace.active_group_id);
        let mut id_map = HashMap::new();
        let mut next_sbid = 1u64;
        hash_node(
            &self.workspace.splits,
            &self.workspace.vfs,
            &self.workspace.ephemeral_buffers,
            &mut id_map,
            &mut next_sbid,
            &mut h,
        );
        h.finish()
    }

    pub(crate) fn save_session(&mut self) -> bool {
        if self.runtime.in_memory_mode || self.runtime.ephemeral_cli_mode {
            return false;
        }
        let discard_dirty = self.runtime.discard_dirty_on_exit;
        let fp = self.session_fingerprint();
        if !discard_dirty && self.runtime.last_saved_session_fingerprint == Some(fp) {
            return false;
        }
        let session = self.capture_session_with_options(discard_dirty);
        #[cfg(test)]
        if let Some(ref dir) = self.runtime.test_persistence_dir {
            if session.save_to_path(&dir.join("session.json")).is_ok() {
                self.runtime.last_saved_session_fingerprint = Some(fp);
                return true;
            }
            return false;
        }
        if session.save_default().is_ok() {
            self.runtime.last_saved_session_fingerprint = Some(fp);
            return true;
        }
        false
    }

    pub(super) fn try_restore_default_session(&mut self) -> bool {
        let Some(session) = SessionState::load_default() else {
            return false;
        };
        if !session_has_restorable_state(&session) {
            return false;
        }
        self.restore_session(session);
        true
    }
}
