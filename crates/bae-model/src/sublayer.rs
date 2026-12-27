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
//! - Map `meta`: the sublayer's own metadata ([`Sublayer::meta`]), key → string.
//!   Includes sparse sibling orders and proposal bookkeeping. Older builds (before
//!   it existed) ignore it, as Loro ignores any root container a reader does
//!   not ask for.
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

use crate::ColdSort as _;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use loro::{
    ExportMode, ID, LoroDoc, LoroMap, LoroTree, LoroValue, TreeID, TreeParentId, ValueOrContainer,
    VersionVector,
};
use loro_internal::loro::{ExportFlushCursor, ExportFlushStep};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::attr::{AttrSpec, Expression, Keyframe};
use crate::child_order::Orders;
use crate::error::{ModelError, Result, validate_attr_name};
use crate::event::Change;
use crate::ids::SublayerId;
use crate::op::{Op, PiecesChange};
use crate::path::{PrimPath, validate_name};
use crate::prim::{PrimSpec, PrimTree, PrimType, Reference, Specifier};
use crate::time::{Time, TimeRange};
use crate::value::Value;

mod editions;
mod stored;

const TREE: &str = "prims";
const K_NAME: &str = "name";
const K_SPEC: &str = "spec";
const K_TYPE: &str = "type";
const K_REFS: &str = "refs";
const K_ATTRS: &str = "attrs";
const K_VALUE: &str = "value";
const K_EXPR: &str = "expr";
const K_KEYS: &str = "keys";
const META: &str = "meta";

/// A sublayer's prim specs at one moment ([`Sublayer::mirror`]), for
/// background readers: playback builds its stage from these instead of a
/// copy of the document.
#[derive(Clone)]
pub struct SublayerMirror {
    orders: Orders,
    id: SublayerId,
    nodes: FxHashMap<TreeID, Arc<Node>>,
    by_path: FxHashMap<PrimPath, TreeID>,
    kids: FxHashMap<TreeParentId, Vec<TreeID>>,
    may_refer: bool,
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

/// Result of applying one op.
pub(crate) struct Applied {
    pub inverse: Op,
    pub changes: Vec<Change>,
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
    /// The `meta` map, mirrored for the same reason.
    meta: BTreeMap<String, String>,
    pub(crate) orders: Orders,
    /// A spec with references was in `nodes` since it was read as a whole.
    /// Without one, which is most projects, composing looks for none.
    may_refer: bool,
    /// Prims this client deleted, so an import cannot bring them back by a
    /// side effect (see [`Sublayer::keep_own_deletes`]).
    own_deletes: OwnDeletes,
    /// Prims that go by another name because a sibling has theirs
    /// ([`child_path`]), some of which may not any more
    /// ([`Sublayer::join_twins`]).
    twins: FxHashSet<TreeID>,
    /// Parents this step took children from or reordered: a sibling left may
    /// have waited for the name ([`Sublayer::settle_names`]).
    loosened: FxHashSet<TreeParentId>,
    reborn: Reborn,
    /// Set while the mirror shows a preview ([`Sublayer::begin_preview`]).
    preview: Option<Box<Preview>>,
}

/// An open preview: edits change only the mirror, so the document (what is
/// saved, synced and undone) stays as it was.
struct Preview {
    /// The document's mirror and `meta` map.
    mirror: SublayerMirror,
    meta: BTreeMap<String, String>,
    /// Which preview the mirror shows (`None`: nothing changed yet).
    edition: Option<u64>,
    /// Counter of the last prim made in the preview.
    created: i32,
}

/// Peer of the tree nodes a preview makes; they never reach a document.
const PREVIEW_PEER: u64 = u64::MAX - 1;

/// A number no other edition has, in this process or (as good as) another.
fn next_edition() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    static NEXT: std::sync::OnceLock<AtomicU64> = std::sync::OnceLock::new();
    NEXT.get_or_init(|| {
        let random = std::collections::hash_map::RandomState::new();
        AtomicU64::new(random.build_hasher().finish())
    })
    .fetch_add(1, Ordering::Relaxed)
}

/// A delete this client made: the op, and the parent the node was in.
#[derive(Clone, Copy)]
struct OwnDelete {
    op: ID,
    parent: TreeParentId,
}

/// The latest [`OwnDeletes::KEEP`] deletes this client made since the
/// sublayer was loaded, by node.
#[derive(Default)]
struct OwnDeletes {
    by_node: FxHashMap<TreeID, OwnDelete>,
    /// Oldest first, to forget the oldest.
    order: std::collections::VecDeque<TreeID>,
}

impl OwnDeletes {
    /// A move racing a delete arrives within the sync delay, or when an
    /// offline client reconnects; older deletes are let go to bound memory.
    const KEEP: usize = 16_384;

    fn remember(&mut self, node: TreeID, delete: OwnDelete) {
        if self.by_node.insert(node, delete).is_none() {
            self.order.push_back(node);
        }
        while self.order.len() > Self::KEEP {
            if let Some(old) = self.order.pop_front() {
                self.by_node.remove(&old);
            }
        }
    }
}

/// Prims undo put back are other nodes than before: which is which, for the
/// steps from before.
#[derive(Default)]
struct Reborn {
    /// The node a prim was at first, to the one it is.
    now: FxHashMap<TreeID, TreeID>,
    /// And back.
    first: FxHashMap<TreeID, TreeID>,
}

impl Reborn {
    fn first(&self, id: TreeID) -> TreeID {
        self.first.get(&id).copied().unwrap_or(id)
    }

    fn now(&self, id: TreeID) -> TreeID {
        self.now.get(&id).copied().unwrap_or(id)
    }

    /// `first` ([`Reborn::first`]) is `id` from now on.
    fn note(&mut self, first: TreeID, id: TreeID) {
        if let Some(before) = self.now.insert(first, id) {
            self.first.remove(&before);
        }
        self.first.insert(id, first);
    }
}

/// An op that reverts another, and the prims it is about. Its paths are those
/// of the time it was made: when it is applied, somebody else's prim may have
/// one of them (two people make the same name at once, and the later sibling
/// goes by another; [`child_path`]).
#[derive(Clone, Debug)]
pub(crate) struct Revert {
    pub op: Op,
    /// The prim the op changes.
    node: Option<TreeID>,
    /// The one it puts something into (`None`: the root).
    parent: Option<TreeID>,
    /// Those it brings back ([`Sublayer::subtree_ids`]).
    nodes: Vec<TreeID>,
}

impl From<Op> for Revert {
    /// By its paths alone.
    fn from(op: Op) -> Self {
        Revert {
            op,
            node: None,
            parent: None,
            nodes: Vec::new(),
        }
    }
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
            meta: BTreeMap::new(),
            orders: Orders::default(),
            may_refer: false,
            own_deletes: OwnDeletes::default(),
            twins: FxHashSet::default(),
            loosened: FxHashSet::default(),
            reborn: Reborn::default(),
            preview: None,
        }
    }

    /// Pin a revision now and copy its tree on the caller's background thread.
    /// `aside`: edits go on meanwhile ([`copy_in_steps`]); it waits for the one
    /// that is open.
    pub(crate) fn snapshot_reader(
        &self,
        aside: bool,
    ) -> impl FnOnce() -> Result<Self> + Send + use<> {
        let doc = self.doc.clone();
        let version = doc.state_frontiers();
        let id = self.id.clone();
        move || {
            // Going back from what was edited since happens in the copy: in
            // `doc` it held up the next edit (150 ms with 1000 layers).
            let doc = match aside {
                true => copy_in_steps(&doc)?,
                false => doc,
            };
            let doc = match aside && doc.state_frontiers() == version {
                true => doc,
                false => doc.fork_at(&version)?,
            };
            let mut layer = Self {
                tree: doc.get_tree(TREE),
                doc,
                id,
                by_path: FxHashMap::default(),
                nodes: FxHashMap::default(),
                kids: FxHashMap::default(),
                meta: BTreeMap::new(),
                orders: Orders::default(),
                may_refer: false,
                own_deletes: OwnDeletes::default(),
                twins: FxHashSet::default(),
                loosened: FxHashSet::default(),
                reborn: Reborn::default(),
                preview: None,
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
            orders: self.orders.clone(),
            id: self.id.clone(),
            nodes: self.nodes.clone(),
            by_path: self.by_path.clone(),
            kids: self.kids.clone(),
            may_refer: self.may_refer,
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
            orders: mirror.orders,
            may_refer: mirror.may_refer,
            meta: BTreeMap::new(),
            own_deletes: OwnDeletes::default(),
            twins: FxHashSet::default(),
            loosened: FxHashSet::default(),
            reborn: Reborn::default(),
            preview: None,
        }
    }

    /// From here on edits change only what the sublayer shows, not its
    /// document, until [`Sublayer::end_preview`].
    pub(crate) fn begin_preview(&mut self) {
        if self.preview.is_none() {
            self.preview = Some(Box::new(Preview {
                mirror: self.mirror(),
                meta: self.meta.clone(),
                edition: None,
                created: 0,
            }));
        }
    }

    /// Shows the document again; what that changed.
    pub(crate) fn end_preview(&mut self) -> Vec<Change> {
        match self.preview.take() {
            Some(preview) if preview.edition.is_some() => {
                self.meta = preview.meta;
                self.set_mirror(preview.mirror)
            }
            _ => Vec::new(),
        }
    }

    /// Set while the sublayer shows something else than its document: a
    /// number that no other preview has.
    pub fn preview_edition(&self) -> Option<u64> {
        self.preview.as_ref()?.edition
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
        changes.extend(self.orders.changes(&mirror.orders));
        self.orders = mirror.orders;
        self.may_refer = mirror.may_refer;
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

    /// Encodes the document's new operations and containers for export on a
    /// thread of its own, a few at a time: Loro keeps what it encoded, so the
    /// next save has only its tables left to write. After a big import the
    /// first export otherwise encodes everything (about 110 ms for 1040 layers,
    /// which an edit made meanwhile would wait for). Each step holds the
    /// document for well under a millisecond and none runs while an edit is
    /// open (the vendored Loro's `flush_for_export_step`).
    pub fn encode_ahead(&self) {
        let doc = self.doc.clone();
        // Without a thread the next save simply encodes it.
        let _ = std::thread::Builder::new()
            .name("bae-model-encode".into())
            .spawn(move || encode_in_steps(&doc));
    }

    /// Reads the document's history for merging, on a thread of its own, a
    /// little at a time: the first import of changes made beside this client's
    /// own needs who set each value and every move of a prim so far, and
    /// otherwise reads it all while the UI waits (13 ms for 1000 layers).
    /// For when somebody else has the project open. Costs memory, so not
    /// before; nothing if it was done or no longer matters.
    pub fn merge_ahead(&self) {
        let doc = self.doc.clone();
        // Without a thread the first merge reads it.
        let _ = std::thread::Builder::new()
            .name("bae-model-merge".into())
            .spawn(move || prepare_to_merge(&doc));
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

    /// Paths of the specs with an opinion about `attr` (unordered).
    pub(crate) fn paths_with(&self, attr: &str) -> impl Iterator<Item = &PrimPath> {
        let says = self.nodes.iter();
        let says = says.filter(move |(_, node)| node.spec.attrs.contains_key(attr));
        let shown = says.filter(|(id, node)| self.by_path.get(&node.path) == Some(*id));
        shown.map(|(_, node)| &node.path)
    }

    /// Whether a prim may have references; none has if not.
    pub(crate) fn may_refer(&self) -> bool {
        self.may_refer
    }

    /// Composed as if a prim had references.
    #[cfg(test)]
    pub(crate) fn look_for_references(&mut self) {
        self.may_refer = true;
    }

    /// The children of `path` with a `def` here (those of one type), in this
    /// sublayer's order.
    pub(crate) fn defined_children<'a>(
        &'a self,
        path: &PrimPath,
        of: Option<&'a PrimType>,
    ) -> impl Iterator<Item = &'a PrimPath> + use<'a> {
        let kids = self.parent_id(path).map_or(&[][..], |p| self.child_ids(p));
        let nodes = kids.iter().filter_map(|id| self.nodes.get(id));
        nodes
            .filter(|n| n.spec.specifier == Specifier::Def)
            .filter(move |n| of.is_none_or(|t| n.spec.prim_type.as_ref() == Some(t)))
            .map(|n| &n.path)
    }

    /// Parent-first traversal in the tree's authored sibling order, including
    /// `under` itself. Unlike `paths`, this is suitable for transferring specs.
    pub fn ordered_paths(&self, under: Option<&PrimPath>) -> Vec<PrimPath> {
        let mut paths = match under {
            Some(p) if !p.is_root() => self.has_spec(p).then(|| p.clone()).into_iter().collect(),
            _ => self.children(&PrimPath::root()),
        };
        let mut i = 0;
        while i < paths.len() {
            paths.extend(self.children(&paths[i]));
            i += 1;
        }
        paths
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

    pub(crate) fn has_children(&self, path: &PrimPath) -> bool {
        (self.parent_id(path)).is_some_and(|parent| !self.child_ids(parent).is_empty())
    }

    /// Position of `path` among its siblings.
    pub fn child_index(&self, path: &PrimPath) -> Option<usize> {
        let id = *self.by_path.get(path)?;
        let parent = self.parent_id(&path.parent()?)?;
        self.child_ids(parent).iter().position(|c| *c == id)
    }

    /// The child of `parent` at `place`.
    pub(crate) fn child_at(&self, parent: &PrimPath, place: usize) -> Option<&PrimPath> {
        let id = self.child_ids(self.parent_id(parent)?).get(place)?;
        self.nodes.get(id).map(|n| &n.path)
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
        &self.doc
    }

    /// Version vector of all ops known to this sublayer.
    pub fn version(&self) -> VersionVector {
        self.doc.oplog_vv()
    }

    pub fn export_snapshot(&self) -> Result<Vec<u8>> {
        self.doc
            .export(ExportMode::Snapshot)
            .map_err(|e| ModelError::Storage(e.to_string()))
    }

    /// Ops not yet seen by a peer at version `since`.
    pub fn export_updates(&self, since: &VersionVector) -> Result<Vec<u8>> {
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

    /// An entry of the sublayer's own metadata (the Loro map `meta`): what
    /// belongs to the sublayer rather than to a prim. Written with [`Op::SetMeta`].
    pub fn meta(&self, key: &str) -> Option<&str> {
        self.meta.get(key).map(String::as_str)
    }

    /// The metadata entries whose keys start with `prefix`, in key order.
    pub fn meta_with_prefix<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.meta
            .range::<str, _>((
                std::ops::Bound::Included(prefix),
                std::ops::Bound::Unbounded,
            ))
            .take_while(move |(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.as_str(), v.as_str()))
    }

    fn read_meta(&mut self) {
        self.orders = Orders::default();
        self.meta.clear();
        if let LoroValue::Map(all) = self.doc.get_map(META).get_value() {
            for (k, v) in all.iter() {
                if let LoroValue::String(v) = v {
                    self.orders.update(k, Some(v));
                    self.meta.insert(k.clone(), v.to_string());
                }
            }
        }
    }

    /// Import several update blobs, updating the mirror once.
    pub(crate) fn import_batch(&mut self, blobs: &[Vec<u8>]) -> Result<Vec<Change>> {
        // As one update, if they are updates: `LoroDoc::import_batch` checks the
        // document out, and goes through its whole history the first time (27 ms
        // with 3000 layers).
        let joined = match blobs {
            [_, _, ..] => loro_internal::encoding::join_updates(blobs),
            _ => None,
        };
        self.import_with(|doc| match joined.map(|one| doc.import(&one)) {
            Some(Ok(_)) => Ok(()),
            // (It imports those it can when one is refused.)
            _ => doc.import_batch(blobs).map(drop),
        })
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
        // `None` once something this mirror does not know changed.
        let touched = Arc::new(std::sync::Mutex::new(Some(Touched::default())));
        let meta = loro::ContainerID::new_root(META, loro::ContainerType::Map);
        let meta_changed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // Nodes the import added or brought back, when one of them may be
        // one this client deleted.
        let watch_revived = !self.own_deletes.by_node.is_empty();
        let revived = Arc::new(std::sync::Mutex::new(Vec::<TreeID>::new()));
        let subscription = {
            let touched = touched.clone();
            let meta_changed = meta_changed.clone();
            let revived = revived.clone();
            self.doc.subscribe_root(std::sync::Arc::new(
                move |event: loro::event::DiffEvent<'_>| {
                    let mut touched = touched.lock().unwrap();
                    for diff in &event.events {
                        if *diff.target == meta {
                            meta_changed.store(true, std::sync::atomic::Ordering::Relaxed);
                            continue;
                        }
                        if watch_revived && let loro::event::Diff::Tree(tree) = &diff.diff {
                            revived
                                .lock()
                                .unwrap()
                                .extend(tree.diff.iter().filter_map(|d| {
                                    matches!(d.action, loro::TreeExternalDiff::Create { .. })
                                        .then_some(d.target)
                                }));
                        }
                        let Some(set) = touched.as_mut() else {
                            continue;
                        };
                        if let loro::event::Diff::Tree(tree) = &diff.diff {
                            tree.diff.iter().for_each(|d| set.tree(d));
                            continue;
                        }
                        let mut path = diff.path.iter().map(|(_, index)| index);
                        let node = path.find_map(|index| match index {
                            loro::Index::Node(id) => Some(*id),
                            _ => None,
                        });
                        match node {
                            Some(id) => set.node(id, path, &diff.diff),
                            None => *touched = None,
                        }
                    }
                },
            ))
        };
        let imported = import(&self.doc);
        drop(subscription);
        imported?;
        let revived = std::mem::take(&mut *revived.lock().unwrap());
        self.keep_own_deletes(&revived);
        let orders = meta_changed
            .load(std::sync::atomic::Ordering::Relaxed)
            .then(|| self.orders.clone());
        let touched = touched.lock().unwrap().take();
        let mut changes = match touched {
            Some(touched) if !self.nodes.is_empty() => {
                if orders.is_some() {
                    self.read_meta();
                }
                self.reread(touched)
            }
            _ => {
                let old = std::mem::take(&mut self.nodes);
                self.rebuild();
                diff(&old, &self.nodes)
            }
        };
        if let Some(old) = orders {
            changes.extend(old.changes(&self.orders));
        }
        self.join_twins(&mut changes);
        Ok(changes)
    }

    /// Two people who put the first of something into the same place at once
    /// (a mask on a layer, a solid in the project) each made the folder for
    /// it. Likewise their agents, whose first proposals each made the way to
    /// what they are about, or both changed one layer; or one accepted a
    /// proposed layer that the other changed. Whoever's now goes by another
    /// name ([`child_path`]), where nothing looks, moves what is in it into the
    /// other and leaves it empty ([`Self::leave_empty`]).
    fn join_twins(&mut self, changes: &mut Vec<Change>) {
        let me = self.doc.peer_id();
        let mine: Vec<TreeID> = self.twins.extract_if(|id| id.peer == me).collect();
        self.join(mine, changes);
    }

    /// Some twins may be left whose makers did not join them: they closed the
    /// project before they saw the other's.
    pub(crate) fn has_twins(&self) -> bool {
        self.twins.iter().any(|id| {
            let path = self.node_path(*id);
            path.is_some_and(|path| !self.is_spent(path))
        })
    }

    /// There is nothing in it ([`Self::leave_empty`]), or only the like.
    fn is_spent(&self, path: &PrimPath) -> bool {
        self.spec(path).is_none_or(PrimSpec::says_nothing)
            && self.children(path).iter().all(|c| self.is_spent(c))
    }

    /// [`Self::join_twins`] for anybody's.
    pub(crate) fn join_left_twins(&mut self) -> Vec<Change> {
        let mut changes = Vec::new();
        let left = self.twins.drain().collect();
        self.join(left, &mut changes);
        changes
    }

    fn join(&mut self, mut twins: Vec<TreeID>, changes: &mut Vec<Change>) {
        // Everybody in the same order.
        twins.sort_unstable();
        for id in twins {
            let Some(from) = self.node_path(id).cloned() else {
                continue;
            };
            if !named_apart(from.name(), id) || self.is_spent(&from) {
                continue;
            }
            let name = from.name().strip_suffix(&apart(id));
            let (Some(name), Some(parent)) = (name, from.parent()) else {
                continue;
            };
            let into = parent.child_unchecked(name);
            if !self.is_the_same(&from, &into) {
                continue;
            }
            self.pour(&from, &into, changes);
            // It does not get the name when the other is deleted: a new folder
            // could not be made there.
            if self.is_spent(&from)
                && let Ok(meta) = self.tree.get_meta(id)
                && read_spec(&meta).0 != from.name()
                && let Err(error) = meta.insert(K_NAME, from.name())
            {
                tracing::warn!("{from}: {error}");
            }
            // Of the step that made the folder.
            let made = self.doc.get_change(id.id());
            if let Some(message) = made.and_then(|c| c.message) {
                self.doc.set_next_commit_message(&message);
            }
            self.doc.commit();
        }
    }

    /// Two folders, or one of them only says something about what the other is:
    /// an edit of a proposed layer that somebody else accepted by then, say.
    fn is_the_same(&self, one: &PrimPath, other: &PrimPath) -> bool {
        let (Some(one), Some(other)) = (self.spec(one), self.spec(other)) else {
            return false;
        };
        let folder = |s: &PrimSpec| s.prim_type.as_ref() == Some(&PrimType::FOLDER);
        only_says(one) || only_says(other) || folder(one) && folder(other)
    }

    /// Moves what is in `from` into `into`, the same one ([`Self::is_the_same`]),
    /// and what is in what both have likewise, and leaves `from` empty. An
    /// attribute both have stays as it is.
    fn pour(&mut self, from: &PrimPath, into: &PrimPath, changes: &mut Vec<Change>) {
        if let (Some(is), Some(says)) = (self.spec(from), self.spec(into))
            && only_says(says)
            && !only_says(is)
        {
            let (path, is) = (into.clone(), is.clone());
            for op in [
                Op::SetSpecifier {
                    path: path.clone(),
                    specifier: is.specifier,
                },
                Op::SetPrimType {
                    path: path.clone(),
                    prim_type: is.prim_type,
                },
                Op::SetReferences {
                    path,
                    references: is.references,
                },
            ] {
                if let Ok(applied) = self.apply(&op) {
                    changes.extend(applied.changes);
                }
            }
        }
        let attrs = |path: &PrimPath| self.spec(path).map(|s| s.attrs.clone()).unwrap_or_default();
        let has = attrs(into);
        for (attr, spec) in attrs(from) {
            if has.contains_key(&attr) {
                continue;
            }
            let op = Op::SetAttr {
                path: into.clone(),
                attr: attr.into(),
                spec: Some(spec),
            };
            if let Ok(applied) = self.apply(&op) {
                changes.extend(applied.changes);
            }
        }
        for child in self.children(from) {
            if self.is_spent(&child) {
                continue;
            }
            let to = into.child_unchecked(child.name());
            if self.is_the_same(&child, &to) {
                self.pour(&child, &to, changes);
                continue;
            }
            let op = Op::MovePrim {
                from: child,
                to: self.free_path(&to, None, None),
                index: None,
            };
            if let Ok(applied) = self.apply(&op) {
                changes.extend(applied.changes);
            }
        }
        if self.children(from).iter().all(|c| self.is_spent(c)) {
            self.leave_empty(from, changes);
        }
    }

    /// Takes away what `path`, whose content is elsewhere now, says itself. It
    /// stays, as an `over` that says nothing and nobody sees: a program that
    /// has not seen the other yet (`bae mcp` sees it when it saves, hours
    /// later perhaps) may put more into it, and that would be gone with it.
    /// As it is, whoever gets that moves it over, too ([`Self::join`]).
    fn leave_empty(&mut self, path: &PrimPath, changes: &mut Vec<Change>) {
        let Some(spec) = self.spec(path) else {
            return;
        };
        let mut ops: Vec<Op> = spec
            .attrs
            .keys()
            .map(|attr| Op::SetAttr {
                path: path.clone(),
                attr: attr.to_string(),
                spec: None,
            })
            .collect();
        if !spec.references.is_empty() {
            ops.push(Op::SetReferences {
                path: path.clone(),
                references: Vec::new(),
            });
        }
        if spec.prim_type.is_some() {
            ops.push(Op::SetPrimType {
                path: path.clone(),
                prim_type: None,
            });
        }
        if spec.specifier != Specifier::Over {
            ops.push(Op::SetSpecifier {
                path: path.clone(),
                specifier: Specifier::Over,
            });
        }
        for op in ops {
            if let Ok(applied) = self.apply(&op) {
                changes.extend(applied.changes);
            }
        }
    }

    /// Deletes again the prims this client deleted that an import brought
    /// back with a move made without knowing the delete, in the parent they
    /// were deleted from (#1244). Loro's tree is last writer wins, a move
    /// included, and a move need not be anyone's intent: inserting between
    /// two siblings that share a position (two clients inserted at the same
    /// place at once) moves the later ones to new positions. Such a move, or
    /// a reorder, does not undo a delete. Left as Loro merged them: a
    /// prim moved into another parent (the move wins, `RemovalUndone` in the
    /// offline summary of bae-sync) and one brought back by someone who had
    /// seen the delete (a version restore). The repeated delete is a new op
    /// with the first one's commit message (author and step), sent like any
    /// local edit; it reaches every client, so all agree.
    fn keep_own_deletes(&mut self, revived: &[TreeID]) {
        if revived.is_empty() {
            return;
        }
        let me = self.doc.peer_id();
        for &node in revived {
            let Some(own) = self.own_deletes.by_node.get(&node).copied() else {
                continue;
            };
            let Some(by) = self.tree.get_last_move_id(&node) else {
                continue;
            };
            let saw_delete = by.peer == me
                || self
                    .doc
                    .get_change(by)
                    .and_then(|c| self.doc.frontiers_to_vv(&c.deps))
                    .is_some_and(|vv| vv.includes_id(own.op));
            if saw_delete || self.tree.parent(node) != Some(own.parent) {
                continue;
            }
            let message = self.doc.get_change(own.op).and_then(|c| c.message);
            if self.tree.delete(node).is_err() {
                continue;
            }
            if let Some(op) = self.tree.get_last_move_id(&node) {
                self.own_deletes.remember(node, OwnDelete { op, ..own });
            }
            if let Some(m) = message {
                self.doc.set_next_commit_message(&m);
            }
            self.doc.commit();
        }
    }

    /// Reads again what an import touched, and only that: in a project of a
    /// thousand layers one more layer costs as much as in an empty one. The
    /// mirror is then what [`Self::rebuild`] would make it.
    fn reread(&mut self, touched: Touched) -> Vec<Change> {
        // The prims concerned, as they were.
        let mut old: FxHashMap<TreeID, Arc<Node>> = FxHashMap::default();
        // Children that left a parent, and those that came to one.
        let mut left = Vec::new();
        let mut came = FxHashSet::default();
        let mut shuffled = FxHashSet::default();
        let mut parents = touched.parents;
        for &parent in &parents {
            let before = self.kids.remove(&parent).unwrap_or_default();
            // (A deleted one still has its children, for whoever undoes that.)
            if match parent {
                TreeParentId::Root => true,
                TreeParentId::Node(id) => self.tree.is_node_deleted(&id).is_ok_and(|d| !d),
                _ => false,
            } {
                self.read_children(parent);
            }
            // Mostly some came and the others are as they were.
            let mut others = before.iter().peekable();
            let now = self.child_ids(parent).iter().copied();
            let more: Vec<TreeID> = now.filter(|id| others.next_if_eq(&id).is_none()).collect();
            if others.peek().is_none() {
                came.extend(more);
                continue;
            }
            let was: FxHashSet<TreeID> = before.iter().copied().collect();
            let is: FxHashSet<TreeID> = self.child_ids(parent).iter().copied().collect();
            came.extend(is.difference(&was).copied());
            let stayed = before.iter().filter(|id| is.contains(id));
            if stayed.ne(self.child_ids(parent).iter().filter(|id| was.contains(id))) {
                shuffled.insert(parent);
            }
            left.extend(before.into_iter().filter(|id| !is.contains(id)));
        }
        while let Some(id) = left.pop() {
            if came.contains(&id) {
                continue;
            }
            left.extend(
                self.kids
                    .remove(&TreeParentId::Node(id))
                    .unwrap_or_default(),
            );
            if let Some(node) = self.nodes.remove(&id) {
                old.insert(id, node);
            }
        }
        // (A new prim is read when its place is.)
        let mut names: FxHashMap<TreeID, String> = FxHashMap::default();
        for id in touched.nodes.iter().filter(|(_, attrs)| attrs.is_none()) {
            let id = *id.0;
            let (Some(node), Ok(meta)) = (self.nodes.get_mut(&id), self.tree.get_meta(id)) else {
                continue;
            };
            let (name, spec) = read_spec(&meta);
            self.may_refer |= !spec.references.is_empty();
            if name != node.path.name() {
                parents.extend(self.tree.parent(id));
                names.insert(id, name);
            }
            let path = node.path.clone();
            old.insert(id, std::mem::replace(node, Arc::new(Node { path, spec })));
        }
        // The paths below each of the parents, and below each prim that has
        // another path by that. A prim both apply to is right after the last.
        let mut new = FxHashSet::default();
        for parent in parents {
            let path = match parent {
                TreeParentId::Root => PrimPath::root(),
                TreeParentId::Node(id) => match self.nodes.get(&id) {
                    Some(node) => node.path.clone(),
                    None => continue,
                },
                _ => continue,
            };
            // The rest of its children keep their paths, if they can.
            let some = self.children_if(&path, parent, |id| {
                came.contains(&id) || names.contains_key(&id)
            });
            let mut stack = vec![(path, parent, some)];
            while let Some((parent_path, parent, some)) = stack.pop() {
                let placed = some
                    .and_then(|some| self.place(&parent_path, &some, &names, true))
                    .or_else(|| self.place(&parent_path, self.child_ids(parent), &names, false));
                for (id, path, read) in placed.unwrap_or_default() {
                    if named_apart(path.name(), id) {
                        self.twins.insert(id);
                    }
                    match (self.nodes.get_mut(&id), read) {
                        (Some(node), _) if node.path == path => continue,
                        (Some(node), _) => {
                            if !new.contains(&id) {
                                old.entry(id).or_insert_with(|| node.clone());
                            }
                            Arc::make_mut(node).path = path.clone();
                        }
                        (None, spec) => {
                            let spec = spec.expect("read with its name");
                            self.may_refer |= !spec.references.is_empty();
                            let path = path.clone();
                            self.nodes.insert(id, Arc::new(Node { path, spec }));
                            new.insert(id);
                            self.read_children(TreeParentId::Node(id));
                        }
                    }
                    stack.push((path, TreeParentId::Node(id), None));
                }
            }
        }
        // Of the others only the attributes that changed are read: whoever
        // pastes a thousand layers gives each its number at the end.
        let mut changes = Vec::new();
        for (id, attrs) in touched.nodes {
            let Some(attrs) = attrs.filter(|_| !new.contains(&id)) else {
                continue;
            };
            let (Some(node), Ok(meta)) = (self.nodes.get_mut(&id), self.tree.get_meta(id)) else {
                continue;
            };
            let all = match meta.get(K_ATTRS) {
                Some(ValueOrContainer::Container(loro::Container::Map(all))) => Some(all),
                _ => None,
            };
            let node = Arc::make_mut(node);
            for name in attrs {
                let now = all.as_ref().and_then(|all| all.get(&name));
                let now = now.and_then(|attr| match attr.get_deep_value() {
                    LoroValue::Map(attr) => Some(read_attr(&attr)).filter(|a| !a.is_empty()),
                    _ => None,
                });
                let was = match &now {
                    Some(now) => node.spec.attrs.insert(name.as_str().into(), now.clone()),
                    None => node.spec.attrs.remove(&name),
                };
                // (One that has another place is compared as a whole below.)
                if was != now && !old.contains_key(&id) {
                    match was {
                        Some(was) => {
                            diff_attr(&node.path, &name, &was, now.as_ref(), &mut changes);
                        }
                        None => changes.push(attr_changed(&node.path, &name, TimeRange::ALL)),
                    }
                }
            }
        }
        for (id, node) in &old {
            if self.by_path.get(&node.path) == Some(id) {
                self.by_path.remove(&node.path);
            }
        }
        let concerned = old.keys().chain(&new);
        let now: FxHashMap<TreeID, Arc<Node>> = concerned
            .filter_map(|id| Some((*id, self.nodes.get(id)?.clone())))
            .collect();
        for (id, node) in &now {
            self.by_path.insert(node.path.clone(), *id);
        }
        changes.extend(diff(&old, &now));
        for (id, parent) in touched.reordered {
            if let Some(node) = self.nodes.get(&id)
                && shuffled.contains(&parent)
            {
                let path = node.path.clone();
                changes.push(Change::PrimMoved {
                    from: path.clone(),
                    to: path,
                });
            }
        }
        changes
    }

    pub(crate) fn commit(&self, message: &str) {
        self.doc.set_next_commit_message(message);
        self.doc.commit();
    }

    // ---- ops ----

    /// [`Self::apply`], its inverse knowing which prims it is about.
    pub(crate) fn apply_edit(&mut self, op: &Op) -> Result<(Revert, Vec<Change>)> {
        let mut nodes = Vec::new();
        if let Op::DeletePrim { path } = op
            && let Some(id) = self.by_path.get(path)
        {
            nodes = self.subtree_ids(*id);
            for id in &mut nodes {
                *id = self.reborn.first(*id);
            }
        }
        let Applied { inverse, changes } = self.apply(op)?;
        let node = |path: &PrimPath| self.by_path.get(path).map(|id| self.reborn.first(*id));
        let into = |path: &PrimPath| node(&path.parent()?);
        let (node, parent) = match &inverse {
            Op::RestorePrim { path, .. } => (None, into(path)),
            Op::MovePrim { from, to, .. } => (node(from), into(to)),
            Op::SetMeta { .. } => (None, None),
            other => (node(other.path()), None),
        };
        let revert = Revert {
            op: inverse,
            node,
            parent,
            nodes,
        };
        Ok((revert, changes))
    }

    /// Applies an edit of an undo step to the prims it was made for, whatever
    /// their paths are by now. `emptied`: the parents of the prims the step has
    /// taken away so far, while others may be adding to them (else `None`).
    pub(crate) fn revert(
        &mut self,
        revert: &Revert,
        emptied: Option<&mut FxHashSet<PrimPath>>,
    ) -> Result<(Revert, Vec<Change>)> {
        let op = self.aimed(revert)?;
        // A folder made for the first of something stays for what others have
        // put into it since, or are putting into it: that would go with it. So
        // does the way to what a proposal is about.
        if let Op::DeletePrim { path } = &op
            && let Some(id) = self.by_path.get(path)
        {
            let spec = &self.nodes[id].spec;
            let is_folder = spec.prim_type == Some(PrimType::FOLDER);
            let made_for_it = emptied.as_ref().is_some_and(|e| e.contains(path));
            let theirs = |within: &TreeID| within.peer != self.doc.peer_id();
            let stays = is_folder && made_for_it
                || (is_folder || spec.specifier == Specifier::Over)
                    && self.subtree_ids(*id).iter().any(theirs);
            if let (Some(emptied), Some(parent)) = (emptied, path.parent()) {
                emptied.insert(parent);
            }
            if stays {
                return Err(ModelError::PrimExists {
                    sublayer: self.id.clone(),
                    path: path.clone(),
                });
            }
        }
        let (mut back, changes) = self.apply_edit(&op)?;
        if let Op::RestorePrim { path, .. } = &op
            && let Some(id) = self.by_path.get(path)
        {
            let ids = self.subtree_ids(*id);
            if ids.len() == revert.nodes.len() {
                for (first, id) in revert.nodes.iter().zip(ids) {
                    self.reborn.note(*first, id);
                }
            }
            // It takes away what it was at first, too: the steps in between
            // may bring it back once more.
            back.node = back.node.map(|id| self.reborn.first(id));
        }
        Ok((back, changes))
    }

    /// The op of `revert` with the paths its prims have now.
    fn aimed(&self, revert: &Revert) -> Result<Op> {
        let now = |first: TreeID| self.node_path(self.reborn.now(first));
        let mut op = revert.op.clone();
        // A prim that is gone may be back as another node (whoever deleted it
        // undid that), so its path is still tried, but not to delete there.
        if let (Op::DeletePrim { path }, Some(first)) = (&op, revert.node)
            && now(first).is_none()
        {
            return Err(ModelError::PrimNotFound {
                sublayer: self.id.clone(),
                path: path.clone(),
            });
        }
        let is = revert.node.and_then(now);
        match &mut op {
            Op::CreatePrim { .. } | Op::SetMeta { .. } => {}
            Op::RestorePrim { path, .. } => {
                *path = self.free_path(path, revert.parent.and_then(now), None);
            }
            Op::MovePrim { from, to, .. } => {
                let renames = from.name() != to.name();
                if let Some(is) = is {
                    *from = is.clone();
                }
                if !renames && let Some(parent) = to.parent() {
                    *to = parent.child_unchecked(from.name());
                }
                *to = self.free_path(to, revert.parent.and_then(now), Some(from));
            }
            Op::DeletePrim { path }
            | Op::SetPrimType { path, .. }
            | Op::SetSpecifier { path, .. }
            | Op::SetValue { path, .. }
            | Op::EditPieces { path, .. }
            | Op::SetKeyframe { path, .. }
            | Op::RemoveKeyframe { path, .. }
            | Op::SetExpression { path, .. }
            | Op::SetAttr { path, .. }
            | Op::SetReferences { path, .. } => {
                if let Some(is) = is {
                    *path = is.clone();
                }
            }
        }
        Ok(op)
    }

    /// `path`, or if `parent` is elsewhere by now the same name there; another
    /// name if a prim other than `own` has it.
    fn free_path(
        &self,
        path: &PrimPath,
        parent: Option<&PrimPath>,
        own: Option<&PrimPath>,
    ) -> PrimPath {
        let Some(parent) = parent.cloned().or_else(|| path.parent()) else {
            return path.clone();
        };
        let name = path.name();
        let taken = |path: &PrimPath| own != Some(path) && self.by_path.contains_key(path);
        let mut free = parent.child_unchecked(name);
        let mut i = 2;
        while taken(&free) {
            free = parent.child_unchecked(&format!("{name}_{i}"));
            i += 1;
        }
        free
    }

    /// Gives the prims next to those this step took away or reordered the
    /// names others see them by: of siblings with one name the first has it,
    /// and each other one goes by a name of its own only as long as it is not
    /// the first ([`child_path`]). What that changed.
    pub(crate) fn settle_names(&mut self) -> Vec<Change> {
        let mut parents = std::mem::take(&mut self.loosened);
        parents.retain(|parent| {
            self.child_ids(*parent).iter().any(|id| {
                let node = self.nodes.get(id);
                node.is_some_and(|node| named_apart(node.path.name(), *id))
            })
        });
        if parents.is_empty() {
            return Vec::new();
        }
        self.reread(Touched {
            parents,
            ..Touched::default()
        })
    }

    /// Apply one op. All validation happens before anything is written, so a failed
    /// op leaves the sublayer untouched.
    pub(crate) fn apply(&mut self, op: &Op) -> Result<Applied> {
        let live = self.preview.is_none();
        if let Some(preview) = &mut self.preview {
            preview.edition = Some(next_edition());
        }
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
                if live {
                    let parent = self.tree.parent(id);
                    self.tree.delete(id)?;
                    if let (Some(parent), Some(op)) = (parent, self.tree.get_last_move_id(&id)) {
                        self.own_deletes.remember(id, OwnDelete { op, parent });
                    }
                }
                if let Some(parent) = path.parent().and_then(|p| self.parent_id(&p)) {
                    self.forget_child(parent, id);
                    if live {
                        self.loosened.insert(parent);
                    }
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
                if live {
                    let meta = self.tree.get_meta(id)?;
                    match prim_type {
                        Some(t) => meta.insert(K_TYPE, t.as_str())?,
                        None => meta.delete(K_TYPE)?,
                    }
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
                if live {
                    self.tree.get_meta(id)?.insert(K_SPEC, specifier.as_str())?;
                }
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
                if live {
                    let meta = self.tree.get_meta(id)?;
                    if references.is_empty() {
                        meta.delete(K_REFS)?;
                    } else {
                        meta.insert(K_REFS, to_json(references))?;
                    }
                }
                self.may_refer |= !references.is_empty();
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
            Op::SetValue { path, attr, value } => self.set_value(path, attr, value.clone()),
            Op::EditPieces { path, attr, change } => {
                let now = self.attr(path, attr).and_then(|a| a.value.as_ref());
                match editions::changed(now, change) {
                    Some(value) => self.set_value(path, attr, Some(value)),
                    // (Somebody took it away, or made something else of it.)
                    None => Err(ModelError::PrimNotFound {
                        sublayer: self.id.clone(),
                        path: path.clone(),
                    }),
                }
            }
            Op::SetExpression {
                path,
                attr,
                expression,
            } => {
                let id =
                    self.edit_attr(path, attr, |am| set_json(am, K_EXPR, expression.as_ref()))?;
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
                let id = self.edit_attr(path, attr, |am| {
                    let keys = am.ensure_mergeable_map(K_KEYS)?;
                    Ok(keys.insert(&time_key(*time), to_json(keyframe))?)
                })?;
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
                let id = self.edit_attr(path, attr, |am| {
                    let keys = am.ensure_mergeable_map(K_KEYS)?;
                    Ok(keys.delete(&time_key(*time))?)
                })?;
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
                let empty = AttrSpec::default();
                let mut new = spec.clone().unwrap_or_default();
                let had = self.attr(path, attr).unwrap_or(&empty);
                let site = self.doc.peer_id();
                let id = self.edit_attr(path, attr, |am| write_attr(am, had, &mut new, site))?;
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
            Op::SetMeta { key, value } => {
                if live {
                    let map = self.doc.get_map(META);
                    match value {
                        Some(v) => map.insert(key, v.as_str())?,
                        None => map.delete(key)?,
                    }
                }
                let old = match value {
                    Some(v) => self.meta.insert(key.clone(), v.clone()),
                    None => self.meta.remove(key),
                };
                Ok(Applied {
                    inverse: Op::SetMeta {
                        key: key.clone(),
                        value: old,
                    },
                    changes: self
                        .orders
                        .update(key, value.as_deref())
                        .into_iter()
                        .collect(),
                })
            }
        }
    }

    fn set_value(
        &mut self,
        path: &PrimPath,
        attr: &str,
        mut value: Option<Value>,
    ) -> Result<Applied> {
        let of_pieces = editions::is_of_pieces(value.as_ref());
        let was = self.attr(path, attr).and_then(|a| a.value.as_ref());
        let was = editions::is_of_pieces(was);
        let site = self.doc.peer_id();
        let id = self.edit_attr(path, attr, |am| match &mut value {
            Some(value) if of_pieces => editions::write(am, value, site),
            value => {
                if was {
                    editions::clear(am)?;
                }
                set_json(am, K_VALUE, value.as_ref())
            }
        })?;
        let new = value.clone();
        let old = self.mirror_attr(id, attr, |a| std::mem::replace(&mut a.value, value));
        let (path, attr) = (path.clone(), attr.to_owned());
        let changes = vec![attr_changed(&path, &attr, TimeRange::ALL)];
        let inverse = match editions::change(new.as_ref(), old.as_ref()) {
            Some(change) => Op::EditPieces { path, attr, change },
            None => Op::SetValue {
                path,
                attr,
                value: old,
            },
        };
        Ok(Applied { inverse, changes })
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

        let live = self.preview.is_none();
        if old_parent != new_parent_path || index.is_some() {
            let mut len = self.child_ids(new_parent).len();
            if old_parent == new_parent_path {
                len -= 1;
            }
            let old_parent_id = self.parent_id(&old_parent).expect("has parent");
            if live {
                match index {
                    Some(i) => self.tree.mov_to(id, new_parent, i.min(len))?,
                    None => self.tree.mov(id, new_parent)?,
                }
                // Where a move puts the node is Loro's to say (fractional indexes).
                self.read_children(old_parent_id);
                self.read_children(new_parent);
            } else {
                self.forget_child(old_parent_id, id);
                let at = index.map_or(len, |i| i.min(len));
                self.kids.entry(new_parent).or_default().insert(at, id);
            }
        }
        if live && from.name() != to.name() {
            self.tree.get_meta(id)?.insert(K_NAME, to.name())?;
        }
        if live {
            self.loosened.extend(self.parent_id(&old_parent));
            self.loosened.insert(new_parent);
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
        let id = match (&mut self.preview, index) {
            (Some(preview), _) => {
                preview.created += 1;
                TreeID::new(PREVIEW_PEER, preview.created)
            }
            (None, Some(_)) => self.tree.create_at(parent, at)?,
            (None, None) => self.tree.create(parent)?,
        };
        // A new node goes exactly there (`create` appends).
        self.kids.entry(parent).or_default().insert(at, id);
        let mut spec = prune(spec.clone());
        let site = self.doc.peer_id();
        editions::settle(&mut spec, site);
        if self.preview.is_none() {
            let meta = self.tree.get_meta(id)?;
            write_spec(&meta, path.name(), &spec, site)?;
        }
        self.by_path.insert(path.clone(), id);
        self.may_refer |= !spec.references.is_empty();
        self.nodes.insert(
            id,
            Arc::new(Node {
                path: path.clone(),
                spec,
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

    /// The children of `parent` (at `path`) that `may` have another path than
    /// before the import, and those not read yet. `None`: all may, as the
    /// parent has another one itself, or one of them has a name made up
    /// because of a sibling's.
    fn children_if(
        &self,
        path: &PrimPath,
        parent: TreeParentId,
        may: impl Fn(TreeID) -> bool,
    ) -> Option<Vec<TreeID>> {
        if let TreeParentId::Node(id) = parent
            && self.by_path.get(path) != Some(&id)
        {
            return None;
        }
        let mut some = Vec::new();
        for &id in self.child_ids(parent) {
            match self.nodes.get(&id) {
                Some(node) if !may(id) => {
                    if named_apart(node.path.name(), id) {
                        return None;
                    }
                }
                _ => some.push(id),
            }
        }
        Some(some)
    }

    /// The paths of `ids` below `parent`, siblings in their order, and the spec
    /// of each that is not in the mirror yet. `names`: those that have a new
    /// one. `None` if they are `some` of the siblings and another has one of
    /// the paths: which of the two gets it depends on the order of all.
    fn place(
        &self,
        parent: &PrimPath,
        ids: &[TreeID],
        names: &FxHashMap<TreeID, String>,
        some: bool,
    ) -> Option<Vec<(TreeID, PrimPath, Option<PrimSpec>)>> {
        let mut taken = FxHashSet::default();
        let mut placed = Vec::with_capacity(ids.len());
        for &id in ids {
            let mut read = None;
            let node = self.nodes.get(&id);
            let name = match node {
                Some(node) if !named_apart(node.path.name(), id) => {
                    let renamed = names.get(&id).cloned();
                    renamed.unwrap_or_else(|| node.path.name().to_owned())
                }
                _ => {
                    let Ok(meta) = self.tree.get_meta(id) else {
                        continue;
                    };
                    let (name, spec) = read_spec(&meta);
                    read = node.is_none().then_some(spec);
                    name
                }
            };
            let path = child_path(parent, &name, id, |p| taken.contains(p));
            if some && self.by_path.get(&path).is_some_and(|other| *other != id) {
                return None;
            }
            taken.insert(path.clone());
            placed.push((id, path, read));
        }
        Some(placed)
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

    /// Validates path and name of an attribute and writes to its Loro map
    /// (created on demand; a preview writes to none).
    fn edit_attr(
        &self,
        path: &PrimPath,
        attr: &str,
        write: impl FnOnce(&LoroMap) -> Result<()>,
    ) -> Result<TreeID> {
        validate_attr_name(attr)?;
        let id = self.editable_id(path)?;
        if self.preview.is_none() {
            let attrs = self.tree.get_meta(id)?.ensure_mergeable_map(K_ATTRS)?;
            write(&attrs.ensure_mergeable_map(attr)?)?;
        }
        Ok(id)
    }

    /// Edit the mirrored attribute, dropping it again if it ends up empty.
    fn mirror_attr<R>(&mut self, id: TreeID, attr: &str, f: impl FnOnce(&mut AttrSpec) -> R) -> R {
        let attrs = &mut Arc::make_mut(self.nodes.get_mut(&id).expect("mirror"))
            .spec
            .attrs;
        let a = attrs.entry(attr.into()).or_default();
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
        self.twins.clear();
        self.may_refer = false;
        let stored = stored::containers(&self.doc);
        self.read_meta();
        let mut specs = stored::read_specs(stored, || self.read_order());
        let mut stack: Vec<(PrimPath, TreeParentId)> = vec![(PrimPath::root(), TreeParentId::Root)];
        while let Some((parent_path, parent)) = stack.pop() {
            for id in self.child_ids(parent).to_vec() {
                let (name, spec) = match &mut specs {
                    // (One nobody wrote to has no map.)
                    Some(specs) => specs.remove(&id).unwrap_or_default(),
                    None => match self.tree.get_meta(id) {
                        Ok(meta) => read_spec(&meta),
                        Err(_) => continue,
                    },
                };
                let path = child_path(&parent_path, &name, id, |p| self.by_path.contains_key(p));
                if named_apart(path.name(), id) {
                    self.twins.insert(id);
                }
                self.may_refer |= !spec.references.is_empty();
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

/// What an import changed.
#[derive(Default)]
struct Touched {
    /// Prims whose contents did: these attributes, or (`None`) anything.
    nodes: FxHashMap<TreeID, Option<BTreeSet<String>>>,
    /// Those whose children did.
    parents: FxHashSet<TreeParentId>,
    /// Prims with another place among the same siblings, or only another
    /// position in Loro for the same place.
    reordered: Vec<(TreeID, TreeParentId)>,
}

impl Touched {
    /// `diff` is of what is at `path` in the prim `id`.
    fn node<'a>(
        &mut self,
        id: TreeID,
        mut path: impl Iterator<Item = &'a loro::Index>,
        diff: &loro::event::Diff<'_>,
    ) {
        use loro::{Index::Key, event::Diff::Map};
        let attrs: Option<BTreeSet<String>> = match (path.next(), path.next(), diff) {
            (Some(Key(at)), Some(Key(name)), _) if **at == *K_ATTRS => {
                Some(BTreeSet::from([name.to_string()]))
            }
            (Some(Key(at)), None, Map(all)) if **at == *K_ATTRS => {
                Some(all.updated.keys().map(|name| name.to_string()).collect())
            }
            _ => None,
        };
        let known = self
            .nodes
            .entry(id)
            .or_insert_with(|| Some(BTreeSet::new()));
        *known = known.take().zip(attrs).map(|(mut known, more)| {
            known.extend(more);
            known
        });
    }

    fn tree(&mut self, diff: &loro::TreeDiffItem) {
        use loro::TreeExternalDiff::{Create, Delete, Move};
        match diff.action {
            Create { parent, .. } => self.parents.extend([parent]),
            Move {
                parent, old_parent, ..
            } => {
                self.parents.extend([parent, old_parent]);
                if parent == old_parent {
                    self.reordered.push((diff.target, parent));
                }
            }
            Delete { old_parent, .. } => self.parents.extend([old_parent]),
        }
    }
}

/// The path of the node `id`, called `name`, under `parent`. Two clients may
/// have created the same name at once (or it is damaged): the later sibling
/// gets one of its own, the same everywhere, so that no data is hidden.
fn child_path(
    parent: &PrimPath,
    name: &str,
    id: TreeID,
    taken: impl Fn(&PrimPath) -> bool,
) -> PrimPath {
    match parent.child(name) {
        Ok(path) if !taken(&path) => path,
        _ => parent.child_unchecked(&format!("{}{}", sanitize(name), apart(id))),
    }
}

/// Nothing but opinions on a prim that is made elsewhere.
fn only_says(spec: &PrimSpec) -> bool {
    spec.specifier == Specifier::Over && spec.prim_type.is_none() && spec.references.is_empty()
}

fn apart(id: TreeID) -> String {
    format!("_{}_{}", id.peer, id.counter)
}

/// `name` may be one [`child_path`] made up for the node `id`.
fn named_apart(name: &str, id: TreeID) -> bool {
    // (Asked of a thousand siblings: most are told by the last number.)
    let number = name.rsplit_once('_').and_then(|(_, n)| n.parse().ok());
    number == Some(id.counter) && name.ends_with(&apart(id))
}

/// Waits (5 s at most) for the edit another thread is in the middle of: an
/// export commits it as it is by then, half a step, and nobody's.
pub(crate) fn wait_for_edit(doc: &LoroDoc) {
    for _ in 0..5000 {
        let step = doc
            .inner()
            .flush_for_export_step(&mut ExportFlushCursor::default(), 1, 1);
        if !matches!(step, ExportFlushStep::Busy) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// [`Sublayer::encode_ahead`] on this thread (not the one that edits).
fn encode_in_steps(doc: &LoroDoc) {
    /// Per step (each about 0.2-0.4 ms): change blocks (an .aep import
    /// writes ~120 of thousands of operations each), or else containers.
    const BLOCKS: usize = 1;
    const CONTAINERS: usize = 256;
    let mut cursor = ExportFlushCursor::default();
    in_steps(|| {
        doc.inner()
            .flush_for_export_step(&mut cursor, BLOCKS, CONTAINERS)
    });
}

/// [`Sublayer::merge_ahead`] on this thread (not the one that edits).
fn prepare_to_merge(doc: &LoroDoc) {
    /// Per step (each well under a millisecond): change blocks, or else
    /// operations on the tree.
    const BLOCKS: usize = 1;
    const OPS: usize = 256;
    in_steps(|| doc.inner().prepare_to_merge_step(BLOCKS, OPS));
}

/// Takes `step`s of work on a document that another thread edits.
fn in_steps(mut step: impl FnMut() -> ExportFlushStep) {
    use std::time::Duration;
    /// Steps in a row it waits 1 ms for an open edit (5 s) before leaving
    /// the rest to whoever needs it.
    const PATIENCE: u32 = 5000;
    let mut busy = 0;
    loop {
        match step() {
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
}

/// A snapshot of `doc` made on a thread of its own while it is edited on
/// another: encoded in small steps ([`Sublayer::encode_ahead`]), and its
/// tables written without holding it, so an edit never waits for long. With
/// the version it holds.
pub fn export_in_steps(doc: &LoroDoc) -> Result<(Vec<u8>, VersionVector)> {
    let storage = |e: loro::LoroEncodeError| ModelError::Storage(e.to_string());
    // Again when an edit was open between the last step and the export.
    for _ in 0..16 {
        encode_in_steps(doc);
        if let Some(done) = doc.inner().export_snapshot_aside().map_err(storage)? {
            return Ok(done);
        }
    }
    wait_for_edit(doc);
    let bytes = doc.export(ExportMode::Snapshot).map_err(storage)?;
    let version = LoroDoc::decode_import_blob_meta(&bytes, false)?.partial_end_vv;
    Ok((bytes, version))
}

/// A document of its own with all `doc` has, made on a thread of its own while
/// `doc` is edited on another ([`export_in_steps`]).
pub fn copy_in_steps(doc: &LoroDoc) -> Result<LoroDoc> {
    let (bytes, _) = export_in_steps(doc)?;
    let copy = LoroDoc::new();
    copy.set_record_timestamp(true);
    copy.import(&bytes)?;
    Ok(copy)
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

fn write_spec(meta: &LoroMap, name: &str, spec: &PrimSpec, site: u64) -> Result<()> {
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
            write_new_attr(&attrs.ensure_mergeable_map(name)?, a, site)?;
        }
    }
    Ok(())
}

/// [`write_attr`] into a map just made: nothing to delete or clear, and no
/// keyframe map without keyframes (a third of the operations of an import).
fn write_new_attr(am: &LoroMap, a: &AttrSpec, site: u64) -> Result<()> {
    if editions::is_of_pieces(a.value.as_ref()) {
        a.value
            .clone()
            .map_or(Ok(()), |mut v| editions::write(am, &mut v, site))?;
    } else if let Some(value) = &a.value {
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

/// Makes `new` of the attribute in `am`, which is `had` now. Only what is another is written:
/// all that was ever written stays in the project's history, and with every keyframe written
/// again for each edit of one, a script that sets 400 of them made 37 MB of one property. It
/// also leaves alone what somebody else is changing at the same time.
fn write_attr(am: &LoroMap, had: &AttrSpec, new: &mut AttrSpec, site: u64) -> Result<()> {
    let there = |key: &str| am.get(key).is_some();
    if let Some(value) = new
        .value
        .as_mut()
        .filter(|v| editions::is_of_pieces(Some(v)))
    {
        editions::write(am, value, site)?;
    } else {
        if editions::is_of_pieces(had.value.as_ref()) {
            editions::clear(am)?;
        }
        if new.value.is_some() || there(K_VALUE) {
            set_json(am, K_VALUE, new.value.as_ref())?;
        }
    }
    if new.expression.is_some() || there(K_EXPR) {
        set_json(am, K_EXPR, new.expression.as_ref())?;
    }
    let keys = am.ensure_mergeable_map(K_KEYS)?;
    // (By what the map has: also what this version cannot read goes.)
    let gone: Vec<_> = (keys.keys())
        .filter(|key| {
            let time = key.parse().map(Time);
            !time.is_ok_and(|t| new.keyframes.contains_key(&t) && time_key(t) == **key)
        })
        .collect();
    for key in gone {
        keys.delete(&key)?;
    }
    for (time, key) in &new.keyframes {
        if had.keyframes.get(time) != Some(key) {
            keys.insert(&time_key(*time), to_json(key))?;
        }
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
    let mut spec = spec_without_attrs(&|key| str_in(&m, key));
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

/// A prim's spec without its attributes; `text`: what its meta map says.
fn spec_without_attrs<'a>(text: &dyn Fn(&str) -> Option<&'a str>) -> PrimSpec {
    PrimSpec {
        specifier: text(K_SPEC).and_then(Specifier::parse).unwrap_or_default(),
        prim_type: text(K_TYPE).map(PrimType::parse),
        references: text(K_REFS)
            .and_then(from_json::<Vec<Reference>>)
            .unwrap_or_default(),
        ..Default::default()
    }
}

/// An attribute without its keyframes; `text`: what its map says.
fn attr_without_keys<'a>(text: &dyn Fn(&str) -> Option<&'a str>) -> AttrSpec {
    AttrSpec {
        value: text(K_VALUE).and_then(from_json::<Value>),
        expression: text(K_EXPR).and_then(from_json::<Expression>),
        keyframes: BTreeMap::new(),
    }
}

/// A keyframe as the map of them has it.
fn read_key(time: &str, key: &str) -> Option<(Time, Keyframe)> {
    Some((Time(time.parse().ok()?), from_json(key)?))
}

fn str_in<'a>(map: &'a loro::LoroMapValue, key: &str) -> Option<&'a str> {
    match map.get(key)? {
        LoroValue::String(s) => Some(s.as_str()),
        _ => None,
    }
}

fn read_attr(am: &loro::LoroMapValue) -> AttrSpec {
    let mut a = attr_without_keys(&|key| str_in(am, key));
    let texts = am.iter().filter_map(|(key, value)| match value {
        LoroValue::String(text) => Some((key.as_str(), text.as_str())),
        _ => None,
    });
    a.value = editions::read(texts).or(a.value);
    if let Some(LoroValue::Map(keys)) = am.get(K_KEYS) {
        let keys = keys.iter().filter_map(|(time, key)| match key {
            LoroValue::String(key) => read_key(time, key),
            _ => None,
        });
        a.keyframes.extend(keys);
    }
    a
}

/// Match local SetKeyframe/RemoveKeyframe events. Consult both neighbours
/// on each side of an import: deleted keys only exist in the old curve.
fn diff_attr(
    path: &PrimPath,
    name: &str,
    old: &AttrSpec,
    new: Option<&AttrSpec>,
    out: &mut Vec<Change>,
) {
    let Some(new) = new.filter(|n| n.value == old.value && n.expression == old.expression) else {
        out.push(attr_changed(path, name, TimeRange::ALL));
        return;
    };
    let mut spans = Vec::new();
    for (before, after) in [(old, new), (new, old)] {
        for (time, key) in &before.keyframes {
            if after.keyframes.get(time) != Some(key) {
                spans.push(before.keyframe_influence(*time));
            }
        }
    }
    spans.sort_unstable_by_key(|r| r.start);
    let mut pending: Option<TimeRange> = None;
    for span in spans {
        if let Some(r) = pending.as_mut()
            && span.start <= r.end
        {
            r.end = r.end.max(span.end);
        } else if let Some(r) = pending.replace(span) {
            out.push(attr_changed(path, name, r));
        }
    }
    if let Some(r) = pending {
        out.push(attr_changed(path, name, r));
    }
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
                diff_attr(&n.path, name, a, n.spec.attrs.get(name), &mut changes);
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
    moves.cold_sort_by_key(|(from, _)| from.depth());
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

    #[test]
    fn remote_keys_preserve_the_gaps_between_edited_sections() {
        let mut writer = Sublayer::new(SublayerId::root());
        let path = PrimPath::new("/layer").unwrap();
        writer
            .apply(&Op::CreatePrim {
                path: path.clone(),
                specifier: Specifier::Def,
                prim_type: Some(PrimType::LAYER),
                index: None,
            })
            .unwrap();
        let key = |t, v| Op::SetKeyframe {
            path: path.clone(),
            attr: "opacity".into(),
            time: Time(t),
            keyframe: Keyframe::linear(Value::Float(v)),
        };
        for i in 0..=8 {
            writer.apply(&key(i * 10, 1.)).unwrap();
        }
        writer.commit("curve");
        let mut reader =
            Sublayer::from_snapshot(SublayerId::root(), &writer.export_snapshot().unwrap())
                .unwrap();
        writer.apply(&key(10, 2.)).unwrap();
        writer
            .apply(&Op::RemoveKeyframe {
                path: path.clone(),
                attr: "opacity".into(),
                time: Time(70),
            })
            .unwrap();
        writer.commit("edit");
        let changes = reader
            .import(&writer.export_updates(&reader.version()).unwrap())
            .unwrap();
        assert_eq!(
            changes,
            vec![
                attr_changed(&path, "opacity", TimeRange::new(Time(0), Time(21))),
                attr_changed(&path, "opacity", TimeRange::new(Time(60), Time(81))),
            ]
        );
    }
    use crate::{AuthorId, CommandRegistry, Stage, StageEvent};
    use serde_json::json;

    impl Sublayer {
        /// The mirror's child order is the Loro tree's, for every node.
        fn assert_order_is_loros(&self) {
            let refers = |n: &Arc<Node>| !n.spec.references.is_empty();
            assert!(self.may_refer || !self.nodes.values().any(refers));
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
    }

    /// A collaborator's (or the playback copy's) import of attribute and
    /// keyframe edits, or one that adds or renames a prim, reads only those
    /// prims again.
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
        assert_eq!(sync(&a, &mut b).1, 0);
        assert!(b.has_prim(&p("/comp/c")));
        run(
            &mut a,
            "prim.rename",
            json!({"path": "/comp/a", "name": "x"}),
        );
        assert_eq!(sync(&a, &mut b).1, 0);
        assert_eq!(
            b.prim(&p("/comp/x")).unwrap().value("opacity"),
            Some(&Value::Float(25.0))
        );
        assert!(!b.has_prim(&p("/comp/a")));
    }

    /// A property written whole again and again, each time with one keyframe more or another
    /// value of one, has each keyframe in the history as often as it changed.
    #[test]
    fn an_attribute_written_whole_adds_only_what_changed() {
        let mut layer = Sublayer::new(SublayerId::root());
        let path = PrimPath::new("/a").unwrap();
        let make = Op::CreatePrim {
            path: path.clone(),
            specifier: Specifier::Def,
            prim_type: None,
            index: None,
        };
        layer.apply(&make).unwrap();
        let mut spec = AttrSpec::default();
        let write = |layer: &mut Sublayer, spec: &AttrSpec| {
            let before = layer.doc.len_ops();
            let op = Op::SetAttr {
                path: path.clone(),
                attr: "opacity".into(),
                spec: (!spec.is_empty()).then(|| spec.clone()),
            };
            layer.apply(&op).unwrap();
            layer.commit("edit");
            layer.doc.len_ops() - before
        };
        let key = |v: f64| Keyframe::linear(Value::Float(v));
        for n in 0..200 {
            spec.keyframes.insert(Time(n), key(n as f64));
            let written = write(&mut layer, &spec);
            // (The first makes the maps.)
            assert!(written == 1 || n == 0 && written < 6, "{n}: {written}");
        }
        assert_eq!(write(&mut layer, &spec), 0);
        spec.keyframes.insert(Time(70), key(-1.0));
        spec.keyframes.remove(&Time(71));
        assert_eq!(write(&mut layer, &spec), 2);
        spec.value = Some(Value::Float(3.0));
        assert_eq!(write(&mut layer, &spec), 1);
        let read = |layer: &Sublayer| {
            let snapshot = layer.export_snapshot().unwrap();
            let read = Sublayer::from_snapshot(SublayerId::root(), &snapshot).unwrap();
            read.attr(&path, "opacity").cloned()
        };
        assert_eq!(read(&layer).as_ref(), Some(&spec));
        // All of it gone again.
        write(&mut layer, &AttrSpec::default());
        assert_eq!(read(&layer), None);
    }

    /// Three people make, delete, move, rename, reorder and edit prims, with
    /// names that meet, and get each other's edits now and then: every import
    /// leaves the mirror a rebuild would make, and says all that changed.
    #[test]
    fn imports_leave_the_mirror_a_rebuild_makes() {
        let mut seed = 1u64;
        let mut next = move |n: usize| {
            seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        let order = |layer: &Sublayer| -> BTreeMap<PrimPath, Vec<PrimPath>> {
            let parents = layer.paths().cloned().chain([PrimPath::root()]);
            parents.map(|p| (p.clone(), layer.children(&p))).collect()
        };
        for _ in 0..120 {
            let mut all: Vec<Sublayer> =
                (0..3).map(|_| Sublayer::new(SublayerId::root())).collect();
            for _ in 0..80 {
                let layer = &mut all[next(3)];
                let mut paths: Vec<PrimPath> = layer.paths().cloned().collect();
                paths.sort();
                paths.push(PrimPath::root());
                let mut any = || paths[next(paths.len())].clone();
                let (path, under) = (any(), any());
                let to = under.child_unchecked(["a", "b", "c"][next(3)]);
                let index = Some(next(4));
                let attr = ["opacity", "scale"][next(2)].to_owned();
                let value = Value::Float(next(9) as f64);
                // (Refused ones, too deep or onto themselves, change nothing.)
                let _ = layer.apply(&match next(12) {
                    0 => Op::DeletePrim { path },
                    1 | 2 => Op::MovePrim {
                        from: path,
                        to,
                        index,
                    },
                    3 => Op::MovePrim {
                        from: path.clone(),
                        to: path,
                        index,
                    },
                    4 => Op::SetValue {
                        path,
                        attr,
                        value: Some(value),
                    },
                    5 => Op::SetValue {
                        path,
                        attr,
                        value: None,
                    },
                    6 => Op::SetKeyframe {
                        path,
                        attr,
                        time: Time(next(3) as i64),
                        keyframe: Keyframe::linear(value),
                    },
                    7 => {
                        let mut spec = AttrSpec {
                            value: (next(3) == 0).then_some(value),
                            ..Default::default()
                        };
                        for time in 0..next(4) {
                            let key = Keyframe::linear(Value::Float(next(5) as f64));
                            spec.keyframes.insert(Time(time as i64), key);
                        }
                        let spec = (!spec.is_empty()).then_some(spec);
                        Op::SetAttr { path, attr, spec }
                    }
                    8 => Op::SetPrimType {
                        path,
                        prim_type: [None, Some(PrimType::COMP)][next(2)].clone(),
                    },
                    _ => Op::CreatePrim {
                        path: to,
                        specifier: Specifier::Def,
                        prim_type: Some(PrimType::LAYER),
                        index,
                    },
                });
                layer.commit("edit");
                if next(4) != 0 {
                    continue;
                }
                // What some of them have, at once: partly the same edits.
                let to = next(3);
                let since = all[to].version();
                let from: Vec<usize> = (0..next(4)).map(|_| next(3)).collect();
                let updates: Vec<_> = from
                    .iter()
                    .map(|from| all[*from].export_updates(&since).unwrap())
                    .collect();
                let layer = &mut all[to];
                let snapshot = layer.export_snapshot().unwrap();
                let copy = || Sublayer::from_snapshot(SublayerId::root(), &snapshot).unwrap();
                let (mut one_by_one, mut at_once) = (copy(), copy());
                for update in &updates {
                    one_by_one.import(update).unwrap();
                }
                at_once.import_batch(&updates).unwrap();
                assert_eq!(at_once.version(), one_by_one.version());
                assert_eq!(at_once.to_trees(), one_by_one.to_trees());
                // (A name made up because of a sibling stays after an edit
                // here takes that one away, until its siblings are read.)
                layer.rebuild();
                let (before, was) = (layer.nodes.clone(), order(layer));
                let changes = layer.import_batch(&updates).unwrap();
                layer.assert_order_is_loros();
                let snapshot = layer.export_snapshot().unwrap();
                let read = Sublayer::from_snapshot(SublayerId::root(), &snapshot).unwrap();
                assert_eq!(layer.by_path, read.by_path);
                assert_eq!(layer.to_trees(), read.to_trees());
                let said = |c: &Change| changes.contains(c);
                let missing = |c: &Change| !said(c);
                let silent: Vec<Change> = diff(&before, &layer.nodes);
                let silent: Vec<Change> = silent.into_iter().filter(missing).collect();
                assert!(silent.is_empty(), "{silent:?} not in {changes:?}");
                for (parent, was) in was {
                    let now = layer.children(&parent);
                    let kept: Vec<_> = was.iter().filter(|p| now.contains(p)).collect();
                    let same: Vec<_> = now.iter().filter(|p| was.contains(p)).collect();
                    assert!(
                        kept == same
                            || changes
                                .iter()
                                .any(|c| c.path().parent().as_ref() == Some(&parent)),
                        "the new order of {parent} not in {changes:?}"
                    );
                }
            }
        }
    }

    /// The sublayer's metadata is saved, loaded and synced like its prims,
    /// undoes through its inverse, and a collaborator's import of it reads no
    /// prim again.
    #[test]
    fn metadata_is_saved_loaded_synced_and_undone() {
        let p = |s: &str| PrimPath::new(s).unwrap();
        let mut layer = Sublayer::new(SublayerId::root());
        layer
            .apply(&Op::CreatePrim {
                path: p("/c"),
                specifier: Specifier::Def,
                prim_type: Some(PrimType::LAYER),
                index: None,
            })
            .unwrap();
        layer.commit("make");
        let mut copy =
            Sublayer::from_snapshot(SublayerId::root(), &layer.export_snapshot().unwrap()).unwrap();
        let synced = layer.version();
        let set = layer
            .apply(&Op::SetMeta {
                key: "cover x /c".into(),
                value: Some("1234".into()),
            })
            .unwrap();
        layer.commit("meta");
        assert_eq!(layer.meta("cover x /c"), Some("1234"));
        assert!(set.changes.is_empty());

        let snapshot = layer.export_snapshot().unwrap();
        let read = Sublayer::from_snapshot(SublayerId::root(), &snapshot).unwrap();
        assert_eq!(read.meta("cover x /c"), Some("1234"));
        let before = REBUILDS.with(|r| r.get());
        let changes = copy
            .import(&layer.export_updates(&synced).unwrap())
            .unwrap();
        assert!(changes.is_empty(), "{changes:?}");
        assert_eq!(REBUILDS.with(|r| r.get()), before, "prims not read again");
        assert_eq!(copy.meta("cover x /c"), Some("1234"));

        layer.apply(&set.inverse).unwrap();
        assert_eq!(layer.meta("cover x /c"), None);
        assert_eq!(layer.meta_with_prefix("cover ").count(), 0);
    }

    /// What a build that predates a root container does with it, as builds
    /// before `meta` do with `meta`: it loads the prims as if it were not
    /// there, and keeps it through its own edits and saves.
    #[test]
    fn a_root_container_this_build_does_not_know_is_kept_and_ignored() {
        let p = |s: &str| PrimPath::new(s).unwrap();
        let mut layer = Sublayer::new(SublayerId::root());
        layer
            .apply(&Op::CreatePrim {
                path: p("/c"),
                specifier: Specifier::Def,
                prim_type: Some(PrimType::LAYER),
                index: None,
            })
            .unwrap();
        layer.commit("make");
        let plain = layer.to_trees();
        // A later build's container.
        layer.doc().get_map("later").insert("k", "v").unwrap();
        layer.doc().get_map("later").insert("n", 2).unwrap();
        layer.commit("later");

        let mut read =
            Sublayer::from_snapshot(SublayerId::root(), &layer.export_snapshot().unwrap()).unwrap();
        assert_eq!(read.to_trees(), plain);
        read.apply(&Op::SetValue {
            path: p("/c"),
            attr: "opacity".into(),
            value: Some(Value::Float(50.0)),
        })
        .unwrap();
        read.commit("edit");
        let saved = read.export_snapshot().unwrap();
        let doc = LoroDoc::new();
        doc.import(&saved).unwrap();
        let later = doc.get_map("later");
        assert_eq!(
            later.get("k").and_then(|v| v.into_value().ok()),
            Some("v".into())
        );
        assert_eq!(
            later.get("n").and_then(|v| v.into_value().ok()),
            Some(2.into())
        );
        let reread = Sublayer::from_snapshot(SublayerId::root(), &saved).unwrap();
        assert_eq!(
            reread.attr(&p("/c"), "opacity").unwrap().value,
            Some(Value::Float(50.0))
        );
    }
}
