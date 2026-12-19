//! A sublayer ("工程层"): one set of opinions, stored in one Loro document.
//!
//! # Storage layout (Loro)
//!
//! - Movable tree `prims`: one node per prim spec. Children are ordered (fractional
//!   index). Node metadata map:
//!   - `name`: prim name (string)
//!   - `spec`: `"def"` | `"over"`
//!   - `type`: prim type (string, optional)
//!   - `refs`: JSON array of [`Reference`]s (optional)
//!   - `attrs`: mergeable map, attribute name → mergeable map:
//!     - `value`: JSON of [`Value`] (optional)
//!     - `expr`: JSON of [`Expression`] (optional)
//!     - `keys`: mergeable map, time in flicks (decimal string) → JSON of [`Keyframe`]
//!
//! Every field is last-writer-wins on its own, so two people editing different
//! attributes or different keyframes of the same prim merge cleanly. Mergeable child
//! maps make concurrent creation of the same attribute converge instead of one
//! side's container replacing the other's.
//!
//! # Mirror
//!
//! Reads never touch Loro: the sublayer keeps a path-indexed mirror of all specs that
//! local ops update incrementally and remote imports rebuild.

use std::collections::BTreeMap;
use std::sync::Arc;

use loro::{
    ExportMode, Frontiers, LoroDoc, LoroMap, LoroTree, LoroValue, PeerID, TreeID, TreeParentId,
    VersionVector,
};
use rustc_hash::FxHashMap;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::attr::{AttrSpec, Expression, Keyframe};
use crate::error::{ModelError, Result, validate_attr_name};
use crate::event::Change;
use crate::ids::SublayerId;
use crate::op::Op;
use crate::path::{PrimPath, validate_name};
use crate::prim::{PrimSpec, PrimTree, PrimType, Reference, Specifier};
use crate::time::{Time, TimeRange};
use crate::value::Value;

const TREE: &str = "prims";
const K_NAME: &str = "name";
const K_SPEC: &str = "spec";
const K_TYPE: &str = "type";
const K_REFS: &str = "refs";
const K_ATTRS: &str = "attrs";
const K_VALUE: &str = "value";
const K_EXPR: &str = "expr";
const K_KEYS: &str = "keys";

/// A sublayer's prim specs at one moment ([`Sublayer::mirror`]), for
/// background readers: playback builds its stage from these instead of a
/// copy of the document.
#[derive(Clone)]
pub struct SublayerMirror {
    id: SublayerId,
    nodes: FxHashMap<TreeID, Arc<Node>>,
    by_path: FxHashMap<PrimPath, TreeID>,
    kids: FxHashMap<TreeParentId, Vec<TreeID>>,
}

impl SublayerMirror {
    /// The sublayer it is of.
    pub fn id(&self) -> &SublayerId {
        &self.id
    }
}

impl std::fmt::Debug for SublayerMirror {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SublayerMirror")
            .field("id", &self.id)
            .field("specs", &self.nodes.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
struct Node {
    path: PrimPath,
    spec: PrimSpec,
}

/// Format of [`Sublayer::export_mirror`]: change it whenever the mirror, or
/// how it is read from Loro (`rebuild`), changes, so older mirrors are not used.
const MIRROR_FORMAT: u32 = 1;

#[derive(serde::Serialize, serde::Deserialize)]
struct MirrorFile {
    format: u32,
    /// The Loro version vector (encoded) the mirror shows.
    version: Vec<u8>,
    nodes: Vec<MirrorNode>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct MirrorNode {
    peer: u64,
    counter: i32,
    path: PrimPath,
    spec: PrimSpec,
}

/// Result of applying one op.
pub(crate) struct Applied {
    pub inverse: Op,
    pub changes: Vec<Change>,
}

/// Spec writes a [`crate::Stage::transact_writing_specs_after`] left to a
/// thread of its own.
#[derive(Default)]
struct Writes {
    done: std::sync::Mutex<Option<Written>>,
    finished: std::sync::Condvar,
}

/// The document right after spec writes: its version and frontiers, and
/// the first spec that could not be written (then the document misses specs
/// the sublayer has: saving and copying it fail instead of losing them).
#[derive(Clone)]
struct Written {
    version: VersionVector,
    frontiers: Frontiers,
    error: Option<String>,
}

impl Writes {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Written>> {
        self.done
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn wait(&self) -> Written {
        let mut done = self.lock();
        loop {
            if let Some(written) = done.as_ref() {
                return written.clone();
            }
            done = self
                .finished
                .wait(done)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn get(&self) -> Option<Written> {
        self.lock().clone()
    }

    fn finish(&self, doc: &LoroDoc, error: Option<String>) {
        let mut done = self.lock();
        if done.is_none() {
            *done = Some(Written {
                version: doc.oplog_vv(),
                frontiers: doc.state_frontiers(),
                error,
            });
            self.finished.notify_all();
        }
    }
}

impl Written {
    fn result(&self) -> Result<()> {
        match &self.error {
            Some(error) => Err(ModelError::Storage(format!(
                "the project's specs were not all written: {error}"
            ))),
            None => Ok(()),
        }
    }
}

/// Specs of `jobs` into `tree`'s document, committed with `message`; `writes`
/// is done when this returns or unwinds (a waiter would wait for ever).
fn write_specs(
    doc: &LoroDoc,
    tree: &LoroTree,
    jobs: &[(TreeID, Arc<Node>)],
    message: &str,
    writes: &Writes,
) {
    struct Finish<'a>(&'a Writes, &'a LoroDoc, Option<String>);
    impl Drop for Finish<'_> {
        fn drop(&mut self) {
            let error = self
                .2
                .take()
                .or_else(|| std::thread::panicking().then(|| "a panic".to_owned()));
            self.0.finish(self.1, error);
        }
    }
    let mut finish = Finish(writes, doc, None);
    for (id, node) in jobs {
        let written = tree
            .get_meta(*id)
            .map_err(ModelError::from)
            .and_then(|meta| write_spec(&meta, node.path.name(), &node.spec));
        if let Err(error) = written
            && finish.2.is_none()
        {
            finish.2 = Some(format!("{}: {error}", node.path));
        }
    }
    doc.set_next_commit_message(message);
    doc.commit();
}

/// One sublayer: prim specs keyed by path, backed by a Loro document.
pub struct Sublayer {
    id: SublayerId,
    doc: LoroDoc,
    tree: LoroTree,
    by_path: FxHashMap<PrimPath, TreeID>,
    /// Shared with [`SublayerMirror`]s taken from it: an edit copies only the
    /// node it changes.
    nodes: FxHashMap<TreeID, Arc<Node>>,
    /// Each node's children in Loro's order (no entry: none), so reading the
    /// prim hierarchy never takes the document's lock: a background export
    /// holds it for as long as it runs, and the UI thread reads children
    /// every frame.
    kids: FxHashMap<TreeParentId, Vec<TreeID>>,
    /// Spec writes still being made on another thread (see [`Writes`]); every
    /// use of the document waits for them first.
    writes: Option<Arc<Writes>>,
    /// While set, [`Sublayer::insert_tree`] leaves the new nodes' spec writes
    /// here for [`Sublayer::write_deferred_specs`].
    deferred: Option<Vec<TreeID>>,
}

impl std::fmt::Debug for Sublayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sublayer")
            .field("id", &self.id)
            .field("specs", &self.nodes.len())
            .finish_non_exhaustive()
    }
}

impl Sublayer {
    /// An empty sublayer.
    pub fn new(id: SublayerId) -> Self {
        let doc = LoroDoc::new();
        // Commit timestamps make "the project at any time" and "when was this changed"
        // answerable from history (bae-sync). Runtime setting, so set on every load.
        doc.set_record_timestamp(true);
        let tree = doc.get_tree(TREE);
        Sublayer {
            id,
            doc,
            tree,
            by_path: FxHashMap::default(),
            nodes: FxHashMap::default(),
            kids: FxHashMap::default(),
            writes: None,
            deferred: None,
        }
    }

    /// Pin a revision now and copy its tree on the caller's background thread.
    /// While spec writes are still being made on another thread, the
    /// revision is the one right after them, and the reader waits for them
    /// (the emergency save never copies half a document).
    pub(crate) fn snapshot_reader(&self) -> impl FnOnce() -> Result<Self> + Send + use<> {
        let doc = self.doc.clone();
        let writes = self.writes.clone().filter(|w| w.get().is_none());
        let version = doc.state_frontiers();
        let id = self.id.clone();
        move || {
            let version = match writes {
                Some(writes) => {
                    let written = writes.wait();
                    written.result()?;
                    written.frontiers
                }
                None => version,
            };
            let doc = doc.fork_at(&version)?;
            let mut layer = Self {
                tree: doc.get_tree(TREE),
                doc,
                id,
                by_path: FxHashMap::default(),
                nodes: FxHashMap::default(),
                kids: FxHashMap::default(),
                writes: None,
                deferred: None,
            };
            layer.rebuild();
            Ok(layer)
        }
    }

    /// The mirror as it is now, for a background reader (playback): its
    /// prim specs are shared, so taking one costs a copy of the indexes only
    /// (25 us for a 1040-layer After Effects project), and the next edits copy
    /// just the specs they change.
    pub fn mirror(&self) -> SublayerMirror {
        SublayerMirror {
            id: self.id.clone(),
            nodes: self.nodes.clone(),
            by_path: self.by_path.clone(),
            kids: self.kids.clone(),
        }
    }

    /// A read-only sublayer of `mirror` for a background reader: its specs
    /// without a Loro document (an empty one stands in), so nothing is
    /// decoded or copied. Only for reading; [`Sublayer::set_mirror`] moves it
    /// on.
    pub fn from_mirror(mirror: SublayerMirror) -> Self {
        let doc = LoroDoc::new();
        Self {
            tree: doc.get_tree(TREE),
            doc,
            id: mirror.id,
            by_path: mirror.by_path,
            nodes: mirror.nodes,
            kids: mirror.kids,
            writes: None,
            deferred: None,
        }
    }

    /// Takes `mirror` (a later or earlier one of the same sublayer) as this
    /// read-only sublayer's specs; what changed, for listeners.
    pub fn set_mirror(&mut self, mirror: SublayerMirror) -> Vec<Change> {
        let mut changes = diff(&self.nodes, &mirror.nodes);
        // Reordered children (a move to the same path).
        for (parent, ids) in &mirror.kids {
            let old = self.kids.get(parent).map_or(&[][..], Vec::as_slice);
            if old == ids.as_slice() {
                continue;
            }
            for (i, id) in ids.iter().enumerate() {
                if old.get(i) != Some(id)
                    && old.contains(id)
                    && let Some(node) = mirror.nodes.get(id)
                {
                    changes.push(Change::PrimMoved {
                        from: node.path.clone(),
                        to: node.path.clone(),
                    });
                }
            }
        }
        self.nodes = mirror.nodes;
        self.by_path = mirror.by_path;
        self.kids = mirror.kids;
        changes
    }

    /// Load from a Loro snapshot (or any update blob).
    pub fn from_snapshot(id: SublayerId, bytes: &[u8]) -> Result<Self> {
        let mut layer = Sublayer::new(id);
        layer.doc.import(bytes)?;
        layer.rebuild();
        Ok(layer)
    }

    /// [`Sublayer::from_snapshot`] with the mirror taken from `mirror` (from
    /// [`Sublayer::export_mirror`]) when it was exported at exactly the
    /// snapshot's version, instead of read from Loro (which decodes every
    /// container: most of the time of opening a big project). Also says
    /// whether the mirror was used; a stale or unreadable one is ignored.
    pub fn from_snapshot_with_mirror(
        id: SublayerId,
        bytes: &[u8],
        mirror: Option<&[u8]>,
    ) -> Result<(Self, bool)> {
        let mut layer = Sublayer::new(id);
        layer.doc.import(bytes)?;
        let used = mirror.is_some_and(|m| layer.load_mirror(m));
        if !used {
            layer.rebuild();
        }
        Ok((layer, used))
    }

    /// Encodes the document's new operations and containers for export on a
    /// thread of its own, a few at a time: Loro keeps what it encoded, so the
    /// next save has only its tables left to write. After a big import the
    /// first export otherwise encodes everything (about 110 ms for 1040 layers,
    /// which an edit made meanwhile would wait for). Each step holds the
    /// document for well under a millisecond and none runs while an edit is
    /// open (the vendored Loro's `flush_for_export_step`).
    pub fn encode_ahead(&self) {
        use loro_internal::loro::{ExportFlushCursor, ExportFlushStep};
        use std::time::Duration;
        /// Per step (each about 0.2-0.4 ms): change blocks (an .aep import
        /// writes ~120 of thousands of operations each), or else containers.
        const BLOCKS: usize = 1;
        const CONTAINERS: usize = 256;
        /// Steps in a row it waits 1 ms for an open edit (5 s) before leaving
        /// the rest to the save.
        const PATIENCE: u32 = 5000;
        let doc = self.doc.clone();
        let writes = self.writes.clone();
        // Without a thread the next save simply encodes it.
        let _ = std::thread::Builder::new()
            .name("bae-model-encode".into())
            .spawn(move || {
                // Spec writes still being made: encoded once they are in.
                if let Some(writes) = writes {
                    writes.wait();
                }
                let mut cursor = ExportFlushCursor::default();
                let mut busy = 0;
                loop {
                    match doc
                        .inner()
                        .flush_for_export_step(&mut cursor, BLOCKS, CONTAINERS)
                    {
                        ExportFlushStep::More => {
                            busy = 0;
                            // Not just a yield: a thread waiting for the document
                            // gets it before the next step takes it again.
                            std::thread::sleep(Duration::from_micros(50));
                        }
                        ExportFlushStep::Busy if busy < PATIENCE => {
                            busy += 1;
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        _ => break,
                    }
                }
            });
    }

    /// The mirror (every spec with its tree node) and the version it shows,
    /// for [`Sublayer::from_snapshot_with_mirror`].
    pub fn export_mirror(&self) -> Vec<u8> {
        let _ = self.settle();
        let file = MirrorFile {
            format: MIRROR_FORMAT,
            version: self.doc.oplog_vv().encode(),
            nodes: self
                .nodes
                .iter()
                .map(|(id, node)| MirrorNode {
                    peer: id.peer,
                    counter: id.counter,
                    path: node.path.clone(),
                    spec: node.spec.clone(),
                })
                .collect(),
        };
        serde_json::to_vec(&file).expect("mirror serializes")
    }

    /// Takes the mirror from `bytes` if it shows this document's version.
    fn load_mirror(&mut self, bytes: &[u8]) -> bool {
        let Ok(file) = serde_json::from_slice::<MirrorFile>(bytes) else {
            return false;
        };
        // Compared as version vectors: their encoding lists peers in hash map
        // order, which differs between a document and its reloaded copy once
        // it has edits from more than one peer.
        let version = VersionVector::decode(&file.version);
        if file.format != MIRROR_FORMAT || version.ok() != Some(self.doc.oplog_vv()) {
            return false;
        }
        self.by_path.clear();
        self.nodes.clear();
        for node in file.nodes {
            let id = TreeID {
                peer: node.peer,
                counter: node.counter,
            };
            self.by_path.insert(node.path.clone(), id);
            self.nodes.insert(
                id,
                Arc::new(Node {
                    path: node.path,
                    spec: node.spec,
                }),
            );
        }
        self.read_order();
        true
    }

    pub fn id(&self) -> &SublayerId {
        &self.id
    }

    /// Number of prim specs.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn has_spec(&self, path: &PrimPath) -> bool {
        self.by_path.contains_key(path)
    }

    /// This sublayer's spec at `path`, if any.
    pub fn spec(&self, path: &PrimPath) -> Option<&PrimSpec> {
        self.spec_at(path.as_str())
    }

    /// [`Self::spec`] by the path's string (an ancestor's, without building
    /// a `PrimPath`).
    pub(crate) fn spec_at(&self, path: &str) -> Option<&PrimSpec> {
        self.by_path.get(path).map(|id| &self.nodes[id].spec)
    }

    /// Opinion about one attribute.
    pub fn attr(&self, path: &PrimPath, attr: &str) -> Option<&AttrSpec> {
        self.spec(path)?.attrs.get(attr)
    }

    /// Paths of all specs (unordered).
    pub fn paths(&self) -> impl Iterator<Item = &PrimPath> {
        self.by_path.keys()
    }

    /// Ordered child spec paths of `path` (`/` for top-level prims).
    pub fn children(&self, path: &PrimPath) -> Vec<PrimPath> {
        let Some(parent) = self.parent_id(path) else {
            return Vec::new();
        };
        self.child_ids(parent)
            .iter()
            .filter_map(|id| self.nodes.get(id).map(|n| n.path.clone()))
            .collect()
    }

    /// Position of `path` among its siblings.
    pub fn child_index(&self, path: &PrimPath) -> Option<usize> {
        let id = *self.by_path.get(path)?;
        let parent = self.parent_id(&path.parent()?)?;
        self.child_ids(parent).iter().position(|c| *c == id)
    }

    /// The spec at `path` with all descendants.
    pub fn subtree(&self, path: &PrimPath) -> Option<PrimTree> {
        let id = *self.by_path.get(path)?;
        Some(self.tree_of(id))
    }

    /// All top-level spec trees, in order.
    pub fn to_trees(&self) -> Vec<PrimTree> {
        self.child_ids(TreeParentId::Root)
            .iter()
            .map(|id| self.tree_of(*id))
            .collect()
    }

    // ---- sync interface (workstream 09) ----

    /// The underlying Loro document. Read-only use only: writing through it bypasses
    /// the mirror; apply remote data with [`crate::Stage::import_updates`].
    pub fn doc(&self) -> &LoroDoc {
        let _ = self.settle();
        &self.doc
    }

    /// Version vector of all ops known to this sublayer.
    pub fn version(&self) -> VersionVector {
        let _ = self.settle();
        self.doc.oplog_vv()
    }

    /// Whether spec writes are still being made on another thread
    /// ([`crate::Stage::transact_writing_specs_after`]): the specs are in the
    /// sublayer (and its mirror) already, its document gets them shortly.
    /// Every use of the document waits for them; this does not.
    pub fn writes_pending(&self) -> bool {
        self.writes.as_ref().is_some_and(|w| w.get().is_none())
    }

    /// The version right after the last spec writes made on another thread,
    /// once they are done (`None` before, or without any).
    pub fn written_version(&self) -> Option<VersionVector> {
        self.writes.as_ref()?.get().map(|written| written.version)
    }

    /// The document's peer and frontiers as they are, without waiting for
    /// spec writes still being made (a later version once they are done):
    /// for noticing changes from the UI thread, not for reading.
    pub fn peer_and_frontiers_now(&self) -> (PeerID, Frontiers) {
        (self.doc.peer_id(), self.doc.state_frontiers())
    }

    /// Waits for spec writes still being made on another thread; an error
    /// when some could not be written.
    fn settle(&self) -> Result<()> {
        match &self.writes {
            Some(writes) => writes.wait().result(),
            None => Ok(()),
        }
    }

    /// From now on [`Sublayer::insert_tree`] leaves the spec writes for
    /// [`Sublayer::write_deferred_specs`].
    pub(crate) fn defer_spec_writes(&mut self) {
        let _ = self.settle();
        self.deferred = Some(Vec::new());
    }

    /// Writes the specs of the nodes inserted since
    /// [`Sublayer::defer_spec_writes`] (those still there) into the document
    /// on a thread of its own, committed with `message`.
    pub(crate) fn write_deferred_specs(&mut self, message: String) {
        let Some(ids) = self.deferred.take() else {
            return;
        };
        let jobs: Vec<(TreeID, Arc<Node>)> = ids
            .into_iter()
            .filter_map(|id| Some((id, self.nodes.get(&id)?.clone())))
            .collect();
        if jobs.is_empty() {
            return;
        }
        let writes = Arc::new(Writes::default());
        let work = (
            self.doc.clone(),
            self.tree.clone(),
            jobs,
            message,
            writes.clone(),
        );
        let (send, receive) = std::sync::mpsc::channel::<Work>();
        type Work = (
            LoroDoc,
            LoroTree,
            Vec<(TreeID, Arc<Node>)>,
            String,
            Arc<Writes>,
        );
        let run = |(doc, tree, jobs, message, writes): Work| {
            write_specs(&doc, &tree, &jobs, &message, &writes);
        };
        let spawned = std::thread::Builder::new()
            .name("bae-model-specs".into())
            .spawn(move || {
                if let Ok(work) = receive.recv() {
                    run(work);
                }
            });
        // Without a thread: written now.
        match spawned {
            Ok(_) => {
                if let Err(std::sync::mpsc::SendError(work)) = send.send(work) {
                    run(work);
                }
            }
            Err(_) => run(work),
        }
        self.writes = Some(writes);
    }

    pub fn export_snapshot(&self) -> Result<Vec<u8>> {
        self.settle()?;
        self.doc
            .export(ExportMode::Snapshot)
            .map_err(|e| ModelError::Storage(e.to_string()))
    }

    /// Ops not yet seen by a peer at version `since`.
    pub fn export_updates(&self, since: &VersionVector) -> Result<Vec<u8>> {
        self.settle()?;
        self.doc
            .export(ExportMode::updates(since))
            .map_err(|e| ModelError::Storage(e.to_string()))
    }

    /// Import updates or a snapshot from a collaborator; returns what changed.
    /// Path of the prim spec stored in Loro tree node `id` (maps CRDT history to prims).
    pub fn node_path(&self, id: TreeID) -> Option<&PrimPath> {
        self.nodes.get(&id).map(|n| &n.path)
    }

    /// Loro tree node of the spec at `path`.
    pub fn node_id(&self, path: &PrimPath) -> Option<TreeID> {
        self.by_path.get(path).copied()
    }

    /// Import several update blobs, updating the mirror once.
    pub(crate) fn import_batch(&mut self, blobs: &[Vec<u8>]) -> Result<Vec<Change>> {
        self.import_with(|doc| doc.import_batch(blobs).map(drop))
    }

    pub(crate) fn import(&mut self, bytes: &[u8]) -> Result<Vec<Change>> {
        self.import_with(|doc| doc.import(bytes).map(drop))
    }

    /// Runs `import` and updates the mirror: only the specs of the prims whose
    /// contents changed are read again, unless prims were added, removed,
    /// moved or renamed (then all of them are). On a large project a full
    /// rebuild takes most of a second.
    fn import_with(
        &mut self,
        import: impl FnOnce(&LoroDoc) -> std::result::Result<(), loro::LoroError>,
    ) -> Result<Vec<Change>> {
        self.settle()?;
        // `None` once something other than a prim's own contents changed.
        let touched = std::sync::Arc::new(std::sync::Mutex::new(Some(rustc_hash::FxHashSet::<
            TreeID,
        >::default())));
        let subscription = {
            let touched = touched.clone();
            self.doc.subscribe_root(std::sync::Arc::new(
                move |event: loro::event::DiffEvent<'_>| {
                    let mut touched = touched.lock().unwrap();
                    for diff in &event.events {
                        let Some(set) = touched.as_mut() else {
                            return;
                        };
                        let node = diff.path.iter().find_map(|(_, index)| match index {
                            loro::Index::Node(id) => Some(*id),
                            _ => None,
                        });
                        match node {
                            Some(id) if !matches!(diff.diff, loro::event::Diff::Tree(_)) => {
                                set.insert(id);
                            }
                            _ => *touched = None,
                        }
                    }
                },
            ))
        };
        let imported = import(&self.doc);
        drop(subscription);
        imported?;
        let touched = touched.lock().unwrap().take();
        if let Some(changes) = touched.and_then(|ids| self.reread(ids)) {
            return Ok(changes);
        }
        let old = std::mem::take(&mut self.nodes);
        self.rebuild();
        Ok(diff(&old, &self.nodes))
    }

    /// Reads the specs of `ids` again; `None` (nothing changed) when one of
    /// them is new or renamed, which needs a rebuild.
    fn reread(&mut self, ids: rustc_hash::FxHashSet<TreeID>) -> Option<Vec<Change>> {
        let mut old = FxHashMap::default();
        let mut new = FxHashMap::default();
        for id in ids {
            let node = self.nodes.get(&id)?;
            let meta = self.tree.get_meta(id).ok()?;
            let (name, spec) = read_spec(&meta);
            if name != node.path.name() {
                return None;
            }
            let path = node.path.clone();
            old.insert(id, node.clone());
            new.insert(id, Arc::new(Node { path, spec }));
        }
        let changes = diff(&old, &new);
        self.nodes.extend(new);
        Some(changes)
    }

    pub(crate) fn commit(&self, message: &str) {
        let _ = self.settle();
        self.doc.set_next_commit_message(message);
        self.doc.commit();
    }

    // ---- ops ----

    /// Apply one op. All validation happens before anything is written, so a failed
    /// op leaves the sublayer untouched.
    pub(crate) fn apply(&mut self, op: &Op) -> Result<Applied> {
        self.settle()?;
        match op {
            Op::CreatePrim {
                path,
                specifier,
                prim_type,
                index,
            } => {
                let spec = PrimSpec {
                    specifier: *specifier,
                    prim_type: prim_type.clone(),
                    ..Default::default()
                };
                self.insert_tree(path, &spec, &[], *index)?;
                Ok(Applied {
                    inverse: Op::DeletePrim { path: path.clone() },
                    changes: vec![Change::PrimCreated { path: path.clone() }],
                })
            }
            Op::RestorePrim { path, tree, index } => {
                self.insert_tree(path, &tree.spec, &tree.children, *index)?;
                Ok(Applied {
                    inverse: Op::DeletePrim { path: path.clone() },
                    changes: vec![Change::PrimCreated { path: path.clone() }],
                })
            }
            Op::DeletePrim { path } => {
                let id = self.editable_id(path)?;
                let snapshot = self.tree_of(id);
                let index = self.child_index(path);
                let ids = self.subtree_ids(id);
                self.tree.delete(id)?;
                if let Some(parent) = path.parent().and_then(|p| self.parent_id(&p)) {
                    self.forget_child(parent, id);
                }
                for id in ids {
                    self.kids.remove(&TreeParentId::Node(id));
                    if let Some(node) = self.nodes.remove(&id) {
                        self.by_path.remove(&node.path);
                    }
                }
                Ok(Applied {
                    inverse: Op::RestorePrim {
                        path: path.clone(),
                        tree: snapshot,
                        index,
                    },
                    changes: vec![Change::PrimRemoved { path: path.clone() }],
                })
            }
            Op::MovePrim { from, to, index } => self.move_prim(from, to, *index),
            Op::SetPrimType { path, prim_type } => {
                let id = self.editable_id(path)?;
                let meta = self.tree.get_meta(id)?;
                match prim_type {
                    Some(t) => meta.insert(K_TYPE, t.as_str())?,
                    None => meta.delete(K_TYPE)?,
                }
                let node = Arc::make_mut(self.nodes.get_mut(&id).expect("mirror"));
                let old = std::mem::replace(&mut node.spec.prim_type, prim_type.clone());
                Ok(Applied {
                    inverse: Op::SetPrimType {
                        path: path.clone(),
                        prim_type: old,
                    },
                    changes: vec![Change::PrimChanged { path: path.clone() }],
                })
            }
            Op::SetSpecifier { path, specifier } => {
                let id = self.editable_id(path)?;
                self.tree.get_meta(id)?.insert(K_SPEC, specifier.as_str())?;
                let node = Arc::make_mut(self.nodes.get_mut(&id).expect("mirror"));
                let old = std::mem::replace(&mut node.spec.specifier, *specifier);
                Ok(Applied {
                    inverse: Op::SetSpecifier {
                        path: path.clone(),
                        specifier: old,
                    },
                    changes: vec![Change::Resynced { path: path.clone() }],
                })
            }
            Op::SetReferences { path, references } => {
                let id = self.editable_id(path)?;
                let meta = self.tree.get_meta(id)?;
                if references.is_empty() {
                    meta.delete(K_REFS)?;
                } else {
                    meta.insert(K_REFS, to_json(references))?;
                }
                let node = Arc::make_mut(self.nodes.get_mut(&id).expect("mirror"));
                let old = std::mem::replace(&mut node.spec.references, references.clone());
                Ok(Applied {
                    inverse: Op::SetReferences {
                        path: path.clone(),
                        references: old,
                    },
                    changes: vec![Change::Resynced { path: path.clone() }],
                })
            }
            Op::SetValue { path, attr, value } => {
                let (id, am) = self.attr_map(path, attr)?;
                set_json(&am, K_VALUE, value.as_ref())?;
                let old =
                    self.mirror_attr(id, attr, |a| std::mem::replace(&mut a.value, value.clone()));
                Ok(Applied {
                    inverse: Op::SetValue {
                        path: path.clone(),
                        attr: attr.clone(),
                        value: old,
                    },
                    changes: vec![attr_changed(path, attr, TimeRange::ALL)],
                })
            }
            Op::SetExpression {
                path,
                attr,
                expression,
            } => {
                let (id, am) = self.attr_map(path, attr)?;
                set_json(&am, K_EXPR, expression.as_ref())?;
                let old = self.mirror_attr(id, attr, |a| {
                    std::mem::replace(&mut a.expression, expression.clone())
                });
                Ok(Applied {
                    inverse: Op::SetExpression {
                        path: path.clone(),
                        attr: attr.clone(),
                        expression: old,
                    },
                    changes: vec![attr_changed(path, attr, TimeRange::ALL)],
                })
            }
            Op::SetKeyframe {
                path,
                attr,
                time,
                keyframe,
            } => {
                let (id, am) = self.attr_map(path, attr)?;
                let keys = am.ensure_mergeable_map(K_KEYS)?;
                keys.insert(&time_key(*time), to_json(keyframe))?;
                let (old, range) = self.mirror_attr(id, attr, |a| {
                    let old = a.keyframes.insert(*time, keyframe.clone());
                    (old, a.keyframe_influence(*time))
                });
                let inverse = match old {
                    Some(k) => Op::SetKeyframe {
                        path: path.clone(),
                        attr: attr.clone(),
                        time: *time,
                        keyframe: k,
                    },
                    None => Op::RemoveKeyframe {
                        path: path.clone(),
                        attr: attr.clone(),
                        time: *time,
                    },
                };
                Ok(Applied {
                    inverse,
                    changes: vec![attr_changed(path, attr, range)],
                })
            }
            Op::RemoveKeyframe { path, attr, time } => {
                let missing = || ModelError::KeyframeNotFound {
                    path: path.clone(),
                    attr: attr.clone(),
                    time: *time,
                };
                let current = self.attr(path, attr).ok_or_else(missing)?;
                if !current.keyframes.contains_key(time) {
                    return Err(missing());
                }
                let range = current.keyframe_influence(*time);
                let (id, am) = self.attr_map(path, attr)?;
                am.ensure_mergeable_map(K_KEYS)?.delete(&time_key(*time))?;
                let old = self
                    .mirror_attr(id, attr, |a| a.keyframes.remove(time))
                    .expect("checked above");
                Ok(Applied {
                    inverse: Op::SetKeyframe {
                        path: path.clone(),
                        attr: attr.clone(),
                        time: *time,
                        keyframe: old,
                    },
                    changes: vec![attr_changed(path, attr, range)],
                })
            }
            Op::SetAttr { path, attr, spec } => {
                let (id, am) = self.attr_map(path, attr)?;
                let empty = AttrSpec::default();
                let new = spec.as_ref().unwrap_or(&empty);
                write_attr(&am, new)?;
                let old = self.mirror_attr(id, attr, |a| std::mem::replace(a, new.clone()));
                Ok(Applied {
                    inverse: Op::SetAttr {
                        path: path.clone(),
                        attr: attr.clone(),
                        spec: (!old.is_empty()).then_some(old),
                    },
                    changes: vec![attr_changed(path, attr, TimeRange::ALL)],
                })
            }
        }
    }

    fn move_prim(
        &mut self,
        from: &PrimPath,
        to: &PrimPath,
        index: Option<usize>,
    ) -> Result<Applied> {
        let id = self.editable_id(from)?;
        if to.is_root() {
            return Err(ModelError::RootNotEditable);
        }
        if from.is_ancestor_of(to) {
            return Err(ModelError::CyclicMove {
                from: from.clone(),
                to: to.clone(),
            });
        }
        if from != to && self.by_path.contains_key(to) {
            return Err(ModelError::PrimExists {
                sublayer: self.id.clone(),
                path: to.clone(),
            });
        }
        let old_parent = from.parent().expect("not root");
        let new_parent_path = to.parent().expect("not root");
        let new_parent =
            self.parent_id(&new_parent_path)
                .ok_or_else(|| ModelError::PrimNotFound {
                    sublayer: self.id.clone(),
                    path: new_parent_path.clone(),
                })?;
        let old_index = self.child_index(from).expect("has parent");

        if old_parent != new_parent_path || index.is_some() {
            match index {
                Some(i) => {
                    let mut len = self.child_ids(new_parent).len();
                    if old_parent == new_parent_path {
                        len -= 1;
                    }
                    self.tree.mov_to(id, new_parent, i.min(len))?;
                }
                None => self.tree.mov(id, new_parent)?,
            }
            // Where a move puts the node is Loro's to say (fractional indexes).
            let old_parent_id = self.parent_id(&old_parent).expect("has parent");
            self.read_children(old_parent_id);
            self.read_children(new_parent);
        }
        if from.name() != to.name() {
            self.tree.get_meta(id)?.insert(K_NAME, to.name())?;
        }
        if from != to {
            for sub in self.subtree_ids(id) {
                let node = Arc::make_mut(self.nodes.get_mut(&sub).expect("mirror"));
                let new_path = node.path.reparent(from, to).expect("in subtree");
                self.by_path.remove(&node.path);
                self.by_path.insert(new_path.clone(), sub);
                node.path = new_path;
            }
        }
        Ok(Applied {
            inverse: Op::MovePrim {
                from: to.clone(),
                to: from.clone(),
                index: Some(old_index),
            },
            changes: vec![Change::PrimMoved {
                from: from.clone(),
                to: to.clone(),
            }],
        })
    }

    /// Create `path` with `spec` and recursively `children`.
    fn insert_tree(
        &mut self,
        path: &PrimPath,
        spec: &PrimSpec,
        children: &[PrimTree],
        index: Option<usize>,
    ) -> Result<()> {
        if path.is_root() {
            return Err(ModelError::RootNotEditable);
        }
        if self.by_path.contains_key(path) {
            return Err(ModelError::PrimExists {
                sublayer: self.id.clone(),
                path: path.clone(),
            });
        }
        let parent_path = path.parent().expect("not root");
        let parent = self
            .parent_id(&parent_path)
            .ok_or_else(|| ModelError::PrimNotFound {
                sublayer: self.id.clone(),
                path: parent_path,
            })?;
        for (name, a) in &spec.attrs {
            validate_attr_name(name)?;
            let _ = a;
        }
        validate_tree(children)?;

        let siblings = self.child_ids(parent).len();
        let at = index.map_or(siblings, |i| i.min(siblings));
        let id = match index {
            Some(_) => self.tree.create_at(parent, at)?,
            None => self.tree.create(parent)?,
        };
        // A new node goes exactly there (`create` appends).
        self.kids.entry(parent).or_default().insert(at, id);
        match &mut self.deferred {
            Some(deferred) => deferred.push(id),
            None => write_spec(&self.tree.get_meta(id)?, path.name(), spec)?,
        }
        self.by_path.insert(path.clone(), id);
        self.nodes.insert(
            id,
            Arc::new(Node {
                path: path.clone(),
                spec: prune(spec.clone()),
            }),
        );
        for child in children {
            let child_path = path.child_unchecked(&child.name);
            self.insert_tree(&child_path, &child.spec, &child.children, None)?;
        }
        Ok(())
    }

    // ---- helpers ----

    fn editable_id(&self, path: &PrimPath) -> Result<TreeID> {
        if path.is_root() {
            return Err(ModelError::RootNotEditable);
        }
        self.by_path
            .get(path)
            .copied()
            .ok_or_else(|| ModelError::PrimNotFound {
                sublayer: self.id.clone(),
                path: path.clone(),
            })
    }

    fn parent_id(&self, path: &PrimPath) -> Option<TreeParentId> {
        if path.is_root() {
            Some(TreeParentId::Root)
        } else {
            self.by_path.get(path).map(|id| TreeParentId::Node(*id))
        }
    }

    /// Children of `parent` in order, from the mirror.
    fn child_ids(&self, parent: TreeParentId) -> &[TreeID] {
        self.kids.get(&parent).map_or(&[], Vec::as_slice)
    }

    /// Takes `parent`'s children from Loro again.
    fn read_children(&mut self, parent: TreeParentId) {
        match self.tree.children(parent) {
            Some(ids) if !ids.is_empty() => {
                self.kids.insert(parent, ids);
            }
            _ => {
                self.kids.remove(&parent);
            }
        }
    }

    fn forget_child(&mut self, parent: TreeParentId, id: TreeID) {
        if let Some(ids) = self.kids.get_mut(&parent) {
            ids.retain(|c| *c != id);
            if ids.is_empty() {
                self.kids.remove(&parent);
            }
        }
    }

    /// Every node's children from Loro (the mirror's specs came from elsewhere).
    fn read_order(&mut self) {
        self.kids.clear();
        let mut stack = vec![TreeParentId::Root];
        while let Some(parent) = stack.pop() {
            self.read_children(parent);
            stack.extend(
                self.child_ids(parent)
                    .iter()
                    .map(|id| TreeParentId::Node(*id)),
            );
        }
    }

    fn subtree_ids(&self, id: TreeID) -> Vec<TreeID> {
        let mut out = vec![id];
        let mut i = 0;
        while i < out.len() {
            out.extend_from_slice(self.child_ids(TreeParentId::Node(out[i])));
            i += 1;
        }
        out
    }

    fn tree_of(&self, id: TreeID) -> PrimTree {
        let node = &self.nodes[&id];
        PrimTree {
            name: node.path.name().to_owned(),
            spec: node.spec.clone(),
            children: self
                .child_ids(TreeParentId::Node(id))
                .iter()
                .filter(|c| self.nodes.contains_key(c))
                .map(|c| self.tree_of(*c))
                .collect(),
        }
    }

    /// Loro map of an attribute (created on demand) after validating path and name.
    fn attr_map(&self, path: &PrimPath, attr: &str) -> Result<(TreeID, LoroMap)> {
        validate_attr_name(attr)?;
        let id = self.editable_id(path)?;
        let attrs = self.tree.get_meta(id)?.ensure_mergeable_map(K_ATTRS)?;
        Ok((id, attrs.ensure_mergeable_map(attr)?))
    }

    /// Edit the mirrored attribute, dropping it again if it ends up empty.
    fn mirror_attr<R>(&mut self, id: TreeID, attr: &str, f: impl FnOnce(&mut AttrSpec) -> R) -> R {
        let attrs = &mut Arc::make_mut(self.nodes.get_mut(&id).expect("mirror"))
            .spec
            .attrs;
        let a = attrs.entry(attr.to_owned()).or_default();
        let r = f(a);
        if a.is_empty() {
            attrs.remove(attr);
        }
        r
    }

    /// Rebuild the mirror from the Loro document.
    fn rebuild(&mut self) {
        #[cfg(test)]
        REBUILDS.with(|r| r.set(r.get() + 1));
        self.by_path.clear();
        self.nodes.clear();
        self.kids.clear();
        let mut stack: Vec<(PrimPath, TreeParentId)> = vec![(PrimPath::root(), TreeParentId::Root)];
        while let Some((parent_path, parent)) = stack.pop() {
            self.read_children(parent);
            for id in self.child_ids(parent).to_vec() {
                let Ok(meta) = self.tree.get_meta(id) else {
                    continue;
                };
                let (name, spec) = read_spec(&meta);
                let path = match parent_path.child(&name) {
                    Ok(p) if !self.by_path.contains_key(&p) => p,
                    // Concurrent creation of the same name (or a corrupt name): keep a
                    // deterministic unique path so no data is hidden.
                    _ => parent_path.child_unchecked(&format!(
                        "{}_{}_{}",
                        sanitize(&name),
                        id.peer,
                        id.counter
                    )),
                };
                self.by_path.insert(path.clone(), id);
                self.nodes.insert(
                    id,
                    Arc::new(Node {
                        path: path.clone(),
                        spec,
                    }),
                );
                stack.push((path, TreeParentId::Node(id)));
            }
        }
    }
}

fn validate_tree(children: &[PrimTree]) -> Result<()> {
    for c in children {
        validate_name(&c.name)?;
        for name in c.spec.attrs.keys() {
            validate_attr_name(name)?;
        }
        validate_tree(&c.children)?;
    }
    Ok(())
}

fn attr_changed(path: &PrimPath, attr: &str, range: TimeRange) -> Change {
    Change::AttrChanged {
        path: path.clone(),
        attr: attr.to_owned(),
        range,
    }
}

fn prune(mut spec: PrimSpec) -> PrimSpec {
    spec.attrs.retain(|_, a| !a.is_empty());
    spec
}

fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() || s.starts_with('-') {
        format!("prim{s}")
    } else {
        s
    }
}

fn time_key(t: Time) -> String {
    t.flicks().to_string()
}

fn to_json<T: Serialize + ?Sized>(v: &T) -> String {
    serde_json::to_string(v).expect("model types always serialize")
}

fn from_json<T: DeserializeOwned>(s: &str) -> Option<T> {
    serde_json::from_str(s).ok()
}

fn set_json<T: Serialize>(map: &LoroMap, key: &str, v: Option<&T>) -> Result<()> {
    match v {
        Some(v) => map.insert(key, to_json(v))?,
        None => map.delete(key)?,
    }
    Ok(())
}

fn write_spec(meta: &LoroMap, name: &str, spec: &PrimSpec) -> Result<()> {
    meta.insert(K_NAME, name)?;
    meta.insert(K_SPEC, spec.specifier.as_str())?;
    if let Some(t) = &spec.prim_type {
        meta.insert(K_TYPE, t.as_str())?;
    }
    if !spec.references.is_empty() {
        meta.insert(K_REFS, to_json(&spec.references))?;
    }
    if spec.attrs.values().any(|a| !a.is_empty()) {
        let attrs = meta.ensure_mergeable_map(K_ATTRS)?;
        for (name, a) in spec.attrs.iter().filter(|(_, a)| !a.is_empty()) {
            write_new_attr(&attrs.ensure_mergeable_map(name)?, a)?;
        }
    }
    Ok(())
}

/// [`write_attr`] into a map just made: nothing to delete or clear, and no
/// keyframe map without keyframes (a third of the operations of an import).
fn write_new_attr(am: &LoroMap, a: &AttrSpec) -> Result<()> {
    if let Some(value) = &a.value {
        am.insert(K_VALUE, to_json(value))?;
    }
    if let Some(expression) = &a.expression {
        am.insert(K_EXPR, to_json(expression))?;
    }
    if !a.keyframes.is_empty() {
        let keys = am.ensure_mergeable_map(K_KEYS)?;
        for (t, k) in &a.keyframes {
            keys.insert(&time_key(*t), to_json(k))?;
        }
    }
    Ok(())
}

fn write_attr(am: &LoroMap, a: &AttrSpec) -> Result<()> {
    set_json(am, K_VALUE, a.value.as_ref())?;
    set_json(am, K_EXPR, a.expression.as_ref())?;
    let keys = am.ensure_mergeable_map(K_KEYS)?;
    keys.clear()?;
    for (t, k) in &a.keyframes {
        keys.insert(&time_key(*t), to_json(k))?;
    }
    Ok(())
}

/// A prim's name and spec from its meta map, read in one go: the deep value
/// (attribute and keyframe maps resolved) instead of a handler per key, which
/// made opening a 1000-layer project take 400 ms.
fn read_spec(meta: &LoroMap) -> (String, PrimSpec) {
    let LoroValue::Map(m) = meta.get_deep_value() else {
        return (String::new(), PrimSpec::default());
    };
    let name = str_in(&m, K_NAME).unwrap_or_default().to_owned();
    let mut spec = PrimSpec {
        specifier: str_in(&m, K_SPEC)
            .and_then(Specifier::parse)
            .unwrap_or_default(),
        prim_type: str_in(&m, K_TYPE).map(PrimType::parse),
        references: str_in(&m, K_REFS)
            .and_then(from_json::<Vec<Reference>>)
            .unwrap_or_default(),
        ..Default::default()
    };
    if let Some(LoroValue::Map(attrs)) = m.get(K_ATTRS) {
        spec.attrs = attrs
            .iter()
            .filter_map(|(name, v)| match v {
                LoroValue::Map(am) => Some((name.clone(), read_attr(am))),
                _ => None,
            })
            .filter(|(_, a)| !a.is_empty())
            .collect();
    }
    (name, spec)
}

fn str_in<'a>(map: &'a loro::LoroMapValue, key: &str) -> Option<&'a str> {
    match map.get(key)? {
        LoroValue::String(s) => Some(s.as_str()),
        _ => None,
    }
}

fn read_attr(am: &loro::LoroMapValue) -> AttrSpec {
    let mut a = AttrSpec {
        value: str_in(am, K_VALUE).and_then(from_json::<Value>),
        expression: str_in(am, K_EXPR).and_then(from_json::<Expression>),
        keyframes: BTreeMap::new(),
    };
    if let Some(LoroValue::Map(keys)) = am.get(K_KEYS) {
        for (t, v) in keys.iter() {
            if let (Ok(t), LoroValue::String(s)) = (t.parse::<i64>(), v)
                && let Some(k) = from_json::<Keyframe>(s)
            {
                a.keyframes.insert(Time(t), k);
            }
        }
    }
    a
}

/// Changes between two mirror states (remote import).
fn diff(old: &FxHashMap<TreeID, Arc<Node>>, new: &FxHashMap<TreeID, Arc<Node>>) -> Vec<Change> {
    let mut changes = Vec::new();
    let mut moves: Vec<(PrimPath, PrimPath)> = Vec::new();
    for (id, o) in old {
        let Some(n) = new.get(id) else {
            changes.push(Change::PrimRemoved {
                path: o.path.clone(),
            });
            continue;
        };
        // Shared since a mirror was taken: nothing changed.
        if Arc::ptr_eq(o, n) {
            continue;
        }
        if o.path != n.path {
            moves.push((o.path.clone(), n.path.clone()));
        }
        if o.spec.references != n.spec.references || o.spec.specifier != n.spec.specifier {
            changes.push(Change::Resynced {
                path: n.path.clone(),
            });
        } else if o.spec.prim_type != n.spec.prim_type {
            changes.push(Change::PrimChanged {
                path: n.path.clone(),
            });
        }
        for (name, a) in &o.spec.attrs {
            if n.spec.attrs.get(name) != Some(a) {
                changes.push(attr_changed(&n.path, name, TimeRange::ALL));
            }
        }
        for name in n.spec.attrs.keys() {
            if !o.spec.attrs.contains_key(name) {
                changes.push(attr_changed(&n.path, name, TimeRange::ALL));
            }
        }
    }
    for (id, n) in new {
        if !old.contains_key(id) {
            changes.push(Change::PrimCreated {
                path: n.path.clone(),
            });
        }
    }
    // Report only the topmost of nested moves (descendants move implicitly).
    moves.sort_by_key(|(from, _)| from.depth());
    let mut reported: Vec<(PrimPath, PrimPath)> = Vec::new();
    for (from, to) in moves {
        let implied = reported
            .iter()
            .any(|(f, t)| from.reparent(f, t).as_ref() == Some(&to));
        if !implied {
            changes.push(Change::PrimMoved {
                from: from.clone(),
                to: to.clone(),
            });
            reported.push((from, to));
        }
    }
    changes
}

#[cfg(test)]
thread_local! {
    static REBUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AuthorId, CommandRegistry, Stage, StageEvent};
    use serde_json::json;

    impl Sublayer {
        /// The mirror's child order is the Loro tree's, for every node.
        fn assert_order_is_loros(&self) {
            let parents = std::iter::once(TreeParentId::Root)
                .chain(self.nodes.keys().map(|id| TreeParentId::Node(*id)));
            for parent in parents {
                let loro = self.tree.children(parent).unwrap_or_default();
                assert_eq!(self.child_ids(parent), loro.as_slice(), "{parent:?}");
            }
            for parent in self.kids.keys() {
                if let TreeParentId::Node(id) = parent {
                    assert!(self.nodes.contains_key(id), "children of a removed node");
                }
            }
        }

        fn names(&self, path: &str) -> Vec<String> {
            self.children(&PrimPath::new(path).unwrap())
                .iter()
                .map(|p| p.name().to_owned())
                .collect()
        }
    }

    /// A read-only sublayer of a mirror moves to a later mirror and reports
    /// what changed: created, removed, edited, moved and reordered prims.
    /// Specs nobody edited stay shared.
    #[test]
    fn mirrors_move_read_only_sublayers_and_report_changes() {
        let p = |s: &str| PrimPath::new(s).unwrap();
        let create = |layer: &mut Sublayer, path: &str| {
            layer
                .apply(&Op::CreatePrim {
                    path: p(path),
                    specifier: Specifier::Def,
                    prim_type: Some(PrimType::LAYER),
                    index: None,
                })
                .unwrap();
        };
        let mut live = Sublayer::new(SublayerId::root());
        for path in ["/c", "/c/a", "/c/b", "/c/gone"] {
            create(&mut live, path);
        }
        let mut copy = Sublayer::from_mirror(live.mirror());
        assert_eq!(copy.names("/c"), ["a", "b", "gone"]);
        let before = live.mirror();
        create(&mut live, "/c/new");
        live.apply(&Op::DeletePrim { path: p("/c/gone") }).unwrap();
        live.apply(&Op::SetValue {
            path: p("/c/a"),
            attr: "opacity".into(),
            value: Some(Value::Float(50.0)),
        })
        .unwrap();
        live.apply(&Op::MovePrim {
            from: p("/c/b"),
            to: p("/c/b"),
            index: Some(0),
        })
        .unwrap();
        // The snapshot taken before is untouched by the edits.
        assert!(
            before.nodes[&live.by_path[&p("/c/a")]]
                .spec
                .attrs
                .is_empty()
        );
        assert!(!live.nodes[&live.by_path[&p("/c/a")]].spec.attrs.is_empty());
        let changes = copy.set_mirror(live.mirror());
        assert_eq!(copy.names("/c"), ["b", "a", "new"]);
        let has = |want: &Change| changes.contains(want);
        assert!(
            has(&Change::PrimCreated { path: p("/c/new") }),
            "{changes:?}"
        );
        assert!(
            has(&Change::PrimRemoved { path: p("/c/gone") }),
            "{changes:?}"
        );
        assert!(
            has(&attr_changed(&p("/c/a"), "opacity", TimeRange::ALL)),
            "{changes:?}"
        );
        assert!(
            has(&Change::PrimMoved {
                from: p("/c/b"),
                to: p("/c/b")
            }),
            "{changes:?}"
        );
        assert!(
            !changes.iter().any(|c| c.path() == &p("/c")),
            "unchanged: {changes:?}"
        );
        assert!(Arc::ptr_eq(
            &copy.nodes[&copy.by_path[&p("/c")]],
            &live.nodes[&live.by_path[&p("/c")]]
        ));
    }

    /// Children come from the mirror in Loro's order after every kind of
    /// structural edit, its undo, and imports (also concurrent ones).
    #[test]
    fn child_order_is_mirrored() {
        let p = |s: &str| PrimPath::new(s).unwrap();
        let create = |layer: &mut Sublayer, path: &str, index: Option<usize>| {
            layer
                .apply(&Op::CreatePrim {
                    path: p(path),
                    specifier: Specifier::Def,
                    prim_type: Some(PrimType::LAYER),
                    index,
                })
                .unwrap();
            layer.assert_order_is_loros();
        };
        let mov = |layer: &mut Sublayer, from: &str, to: &str, index: Option<usize>| {
            let applied = layer
                .apply(&Op::MovePrim {
                    from: p(from),
                    to: p(to),
                    index,
                })
                .unwrap();
            layer.assert_order_is_loros();
            applied.inverse
        };
        let mut layer = Sublayer::new(SublayerId::root());
        for (path, index) in [
            ("/c", None),
            ("/d", None),
            ("/c/a", None),
            ("/c/b", None),
            ("/c/c", None),
            ("/c/x", Some(1)),
            ("/c/y", Some(0)),
            ("/c/z", Some(99)),
            ("/c/a/inner", None),
        ] {
            create(&mut layer, path, index);
        }
        assert_eq!(layer.names("/c"), ["y", "a", "x", "b", "c", "z"]);
        let undo = mov(&mut layer, "/c/a", "/c/a", Some(3));
        assert_eq!(layer.names("/c"), ["y", "x", "b", "a", "c", "z"]);
        mov(&mut layer, "/c/c", "/c/c", Some(0));
        mov(&mut layer, "/c/b", "/d/b", None);
        mov(&mut layer, "/c/x", "/d/x", Some(0));
        mov(&mut layer, "/c/y", "/c/w", None);
        assert_eq!(layer.names("/c"), ["c", "w", "a", "z"]);
        assert_eq!(layer.names("/d"), ["x", "b"]);
        layer.apply(&undo).unwrap();
        layer.assert_order_is_loros();
        let deleted = layer.apply(&Op::DeletePrim { path: p("/c/a") }).unwrap();
        layer.assert_order_is_loros();
        assert!(layer.names("/c/a").is_empty());
        layer.apply(&deleted.inverse).unwrap();
        layer.assert_order_is_loros();
        assert_eq!(layer.names("/c/a"), ["inner"]);
        layer.commit("edits");

        // Another peer gets all of it, then both add children to /c at once.
        let mut other = Sublayer::new(SublayerId::root());
        other
            .import(&layer.export_updates(&VersionVector::default()).unwrap())
            .unwrap();
        other.assert_order_is_loros();
        assert_eq!(other.names("/c"), layer.names("/c"));
        let (mine, theirs) = (layer.version(), other.version());
        create(&mut layer, "/c/mine", Some(1));
        create(&mut other, "/c/theirs", Some(1));
        layer.commit("mine");
        other.commit("theirs");
        layer
            .import(&other.export_updates(&theirs).unwrap())
            .unwrap();
        other.import(&layer.export_updates(&mine).unwrap()).unwrap();
        layer.assert_order_is_loros();
        other.assert_order_is_loros();
        assert_eq!(layer.names("/c"), other.names("/c"));

        // A mirror loaded from the cache takes the order from Loro.
        let (cached, used) = Sublayer::from_snapshot_with_mirror(
            SublayerId::root(),
            &layer.export_snapshot().unwrap(),
            Some(&layer.export_mirror()),
        )
        .unwrap();
        assert!(used);
        cached.assert_order_is_loros();
        assert_eq!(cached.names("/c"), layer.names("/c"));
    }

    /// A mirror exported at the snapshot's version replaces reading Loro and
    /// gives the same sublayer; one from another version is ignored.
    #[test]
    fn mirror_at_the_same_version_replaces_reading_loro() {
        let reg = CommandRegistry::with_builtins();
        let author = AuthorId::new("user:a").unwrap();
        let mut stage = Stage::new();
        let run = |stage: &mut Stage, id: &str, params| {
            reg.execute(stage, &author, id, params).unwrap();
        };
        run(
            &mut stage,
            "prim.create",
            json!({"path": "/comp", "prim_type": "Comp"}),
        );
        run(
            &mut stage,
            "prim.create",
            json!({"path": "/comp/a", "prim_type": "Layer"}),
        );
        run(
            &mut stage,
            "key.set",
            json!({"path": "/comp/a", "attr": "position", "time": 0, "keyframe": {"value": {"type": "vec2", "value": [1.0, 2.0]}}}),
        );
        let root = SublayerId::root();
        let layer = stage.sublayer(&root).unwrap();
        let (snapshot, mirror) = (layer.export_snapshot().unwrap(), layer.export_mirror());
        let rebuilds = || REBUILDS.with(|r| r.get());
        let before = rebuilds();
        let (cached, used) =
            Sublayer::from_snapshot_with_mirror(root.clone(), &snapshot, Some(&mirror)).unwrap();
        assert!(used);
        assert_eq!(rebuilds(), before, "Loro not read");
        let read = Sublayer::from_snapshot(root.clone(), &snapshot).unwrap();
        assert_eq!(cached.to_trees(), read.to_trees());
        for path in read.paths() {
            assert_eq!(cached.node_id(path), read.node_id(path));
        }

        run(
            &mut stage,
            "attr.set",
            json!({"path": "/comp/a", "attr": "opacity", "value": {"type": "float", "value": 50.0}}),
        );
        let newer = stage.sublayer(&root).unwrap().export_snapshot().unwrap();
        let (layer, used) =
            Sublayer::from_snapshot_with_mirror(root.clone(), &newer, Some(&mirror)).unwrap();
        assert!(!used, "a mirror of an older version");
        assert_eq!(
            layer
                .attr(&PrimPath::new("/comp/a").unwrap(), "opacity")
                .unwrap()
                .value,
            Some(Value::Float(50.0))
        );
        let (_, used) =
            Sublayer::from_snapshot_with_mirror(root, &newer, Some(b"not a mirror")).unwrap();
        assert!(!used);
    }

    /// A collaborator's (or the playback copy's) import of attribute and
    /// keyframe edits reads only the edited prims again; adding or renaming
    /// a prim rebuilds the mirror.
    #[test]
    fn imported_edits_reread_only_their_prims() {
        let reg = CommandRegistry::with_builtins();
        let author = AuthorId::new("user:a").unwrap();
        let run = |stage: &mut Stage, id: &str, params| {
            reg.execute(stage, &author, id, params).unwrap();
        };
        let mut a = Stage::new();
        for (path, prim_type) in [
            ("/comp", "Comp"),
            ("/comp/a", "Layer"),
            ("/comp/b", "Layer"),
        ] {
            run(
                &mut a,
                "prim.create",
                json!({"path": path, "prim_type": prim_type}),
            );
        }
        let root = SublayerId::root();
        let snapshot = a.sublayer(&root).unwrap().export_snapshot().unwrap();
        let mut b = Stage::from_sublayers(vec![
            Sublayer::from_snapshot(root.clone(), &snapshot).unwrap(),
        ])
        .unwrap();
        let sync = |a: &Stage, b: &mut Stage| -> (StageEvent, usize) {
            let since = b.sublayer(&root).unwrap().version();
            let updates = a.sublayer(&root).unwrap().export_updates(&since).unwrap();
            let before = REBUILDS.with(|r| r.get());
            let event = b.import_updates(&root, &updates).unwrap();
            (event, REBUILDS.with(|r| r.get()) - before)
        };
        let p = |s: &str| PrimPath::new(s).unwrap();

        run(
            &mut a,
            "attr.set",
            json!({"path": "/comp/a", "attr": "opacity", "value": {"type": "float", "value": 50.0}}),
        );
        let (event, rebuilds) = sync(&a, &mut b);
        assert_eq!(rebuilds, 0);
        assert!(
            matches!(&event.changes[..], [Change::AttrChanged { path, attr, .. }] if *path == p("/comp/a") && attr == "opacity")
        );
        assert_eq!(
            b.prim(&p("/comp/a")).unwrap().value("opacity"),
            Some(&Value::Float(50.0))
        );

        run(
            &mut a,
            "key.set",
            json!({"path": "/comp/b", "attr": "position", "time": 0, "keyframe": {"value": {"type": "vec2", "value": [1.0, 2.0]}}}),
        );
        run(
            &mut a,
            "attr.set",
            json!({"path": "/comp/a", "attr": "opacity", "value": {"type": "float", "value": 25.0}}),
        );
        let (event, rebuilds) = sync(&a, &mut b);
        assert_eq!(rebuilds, 0);
        assert_eq!(event.changes.len(), 2);
        assert_eq!(
            b.prim(&p("/comp/b"))
                .unwrap()
                .attr("position")
                .unwrap()
                .keyframes
                .len(),
            1
        );
        assert_eq!(
            b.prim(&p("/comp/a")).unwrap().value("opacity"),
            Some(&Value::Float(25.0))
        );

        run(
            &mut a,
            "prim.create",
            json!({"path": "/comp/c", "prim_type": "Layer"}),
        );
        assert_eq!(sync(&a, &mut b).1, 1);
        assert!(b.has_prim(&p("/comp/c")));
        run(
            &mut a,
            "prim.rename",
            json!({"path": "/comp/a", "name": "x"}),
        );
        assert_eq!(sync(&a, &mut b).1, 1);
        assert_eq!(
            b.prim(&p("/comp/x")).unwrap().value("opacity"),
            Some(&Value::Float(25.0))
        );
        assert!(!b.has_prim(&p("/comp/a")));
    }
}
