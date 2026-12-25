//! Versions (`docs/spec/sync.md` §5): named checkpoints, read-only views of any
//! version, per-prim differences with authors, and rollback. Differences and
//! rollback match prims by Loro tree node, not by path (`crate::identity`).
//!
//! Every sublayer's Loro document keeps its full history, so a version of the
//! project is just one version vector per sublayer ([`ProjectVersion`]). Named
//! versions live in their own small Loro document ([`History`],
//! [`DocKey::History`]) that syncs like a sublayer. Automatic snapshots
//! ([`AutoSnapshots`]) are checkpoints of kind [`CheckpointKind::Auto`] in the
//! same document, thinned out by a [`Retention`] policy.

use bae_model::ColdSort as _;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use bae_model::loro::{
    ContainerID, ContainerTrait, ExportMode, Frontiers, ID, LoroDoc, LoroMap, LoroMapValue,
    LoroValue, TreeID, ValueOrContainer, VersionVector,
};
use bae_model::{
    AE_ID, AttrName, AttrSpec, AuthorId, Edit, ModelError, Op, PrimPath, PrimSpec, PrimTree,
    PrimType, Reference, Specifier, Stage, StageEvent, Sublayer, SublayerId, Transaction,
};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::branch::{BranchId, Line};
use crate::docs::{DocSet, Imported};
use crate::error::SyncError;
use crate::identity::{Matching, NodeIndex, suffixed};
use crate::lines::Lines;
use crate::ops::Walker;
use crate::protocol::DocKey;

mod auto;

pub use auto::{AutoSnapshotStats, AutoSnapshots, Retention, RetentionTier, auto_snapshot_name};

/// File name of the history document inside a `.bae` directory.
pub const HISTORY_FILE: &str = "history.loro";

const CHECKPOINTS: &str = "checkpoints";
/// Root map: branch ID → branch (`docs/spec/sync.md` §5.7).
const BRANCHES: &str = "branches";
/// Root map: merge ID → merge record.
const MERGES: &str = "merges";
/// Root map: the stack and path mappings someone sharing the project last
/// published ([`History::layout`]).
const LAYOUT: &str = "layout";
/// Root map: author ID → the name they go by, each written by its author
/// ([`History::names`]).
const NAMES: &str = "names";
/// Root map: sublayer ID → where its creator put it in the stack, for a
/// sublayer made while the project was shared ([`History::placements`]).
const PLACEMENTS: &str = "placements";
const K_PATH_MAPPINGS: &str = "path_mappings";
const K_FROM: &str = "from";
const K_FROM_CHECKPOINT: &str = "from_checkpoint";
const K_BASE: &str = "base";
const K_SOURCE: &str = "source";
const K_TARGET: &str = "target";
const K_AT: &str = "at";
const K_BEFORE: &str = "before";
const K_NAME: &str = "name";
const K_NOTE: &str = "note";
const K_AUTHOR: &str = "author";
const K_CREATED: &str = "created";
const K_STACK: &str = "stack";
const K_VERSIONS: &str = "versions";
/// Absent on named versions (and on everything older clients wrote).
const K_KIND: &str = "kind";
/// Automatic snapshots: the name they were created with. A different `name`
/// (or a note) means someone renamed it, possibly on a client that predates
/// kinds, so it counts as named from then on.
const K_AUTO_NAME: &str = "auto_name";
/// Automatic snapshots: ID of the automatic snapshot its creator had seen last
/// (`""`: none). Snapshots with the same `prev` were made concurrently.
const K_PREV: &str = "prev";
const KIND_AUTO: &str = "auto";

/// A version of the whole project: one version vector per sublayer. Sublayers
/// that are not listed are empty at this version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectVersion {
    pub sublayers: BTreeMap<SublayerId, VersionVector>,
}

impl ProjectVersion {
    /// The stage as it is now.
    pub fn current(stage: &Stage) -> Self {
        ProjectVersion {
            sublayers: stage
                .sublayers()
                .map(|s| (s.id().clone(), s.version()))
                .collect(),
        }
    }

    /// Version of one sublayer (empty if not listed).
    pub fn get(&self, id: &SublayerId) -> VersionVector {
        self.sublayers.get(id).cloned().unwrap_or_default()
    }

    /// JSON form for tools and commands: sublayer → (Loro peer ID as a decimal
    /// string → number of that peer's ops).
    pub fn to_json(&self) -> VersionJson {
        self.sublayers
            .iter()
            .map(|(id, vv)| {
                let peers = vv
                    .iter()
                    .map(|(peer, counter)| (peer.to_string(), *counter))
                    .collect();
                (id.to_string(), peers)
            })
            .collect()
    }

    /// Whether every op of `other` is in this version too (sublayers `other`
    /// does not list are empty there, so they are always included).
    pub fn includes(&self, other: &ProjectVersion) -> bool {
        other
            .sublayers
            .iter()
            .all(|(id, vv)| match self.sublayers.get(id) {
                Some(mine) => mine.includes_vv(vv),
                None => vv.is_empty(),
            })
    }

    pub fn from_json(json: &VersionJson) -> Result<Self, SyncError> {
        let mut sublayers = BTreeMap::new();
        for (id, peers) in json {
            let id = SublayerId::new(id).map_err(|_| SyncError::InvalidDocKey(id.clone()))?;
            let mut vv = VersionVector::new();
            for (peer, counter) in peers {
                let peer: u64 = peer
                    .parse()
                    .map_err(|_| SyncError::Decode(format!("bad peer ID {peer:?}")))?;
                vv.insert(peer, *counter);
            }
            sublayers.insert(id, vv);
        }
        Ok(ProjectVersion { sublayers })
    }
}

/// JSON form of a [`ProjectVersion`]: sublayer → (peer ID → op count).
pub type VersionJson = BTreeMap<String, BTreeMap<String, i32>>;

/// Identifies a named version: a time-ordered UUID (v7) in hex.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CheckpointId(pub String);

impl CheckpointId {
    /// A new time-ordered ID.
    fn new() -> Self {
        CheckpointId(uuid::Uuid::now_v7().simple().to_string())
    }
}

impl std::fmt::Display for CheckpointId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What made a checkpoint.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CheckpointKind {
    /// Named by someone. Also an automatic snapshot someone renamed, and every
    /// checkpoint written by a client that predates kinds.
    Named,
    /// Made by [`AutoSnapshots`]; pruned by its [`Retention`]. Its `name` is
    /// only a fallback for older clients: show it as a localized label with
    /// `created_ms` in local time.
    Auto,
    /// A kind written by a newer client; treated like a named version (never
    /// pruned).
    Other(String),
}

/// A named version ("给客户的第 1 版") or an automatic snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub id: CheckpointId,
    /// The line it is a version of.
    pub line: Line,
    pub kind: CheckpointKind,
    pub name: String,
    pub note: String,
    pub author: AuthorId,
    /// Unix milliseconds.
    pub created_ms: i64,
    /// Layer stack (strongest first) when the checkpoint was made.
    pub layer_stack: Vec<SublayerId>,
    pub version: ProjectVersion,
}

impl Checkpoint {
    /// Made by [`AutoSnapshots`] (and not renamed since).
    pub fn is_auto(&self) -> bool {
        self.kind == CheckpointKind::Auto
    }

    /// Undo label for going back to this checkpoint: `revert to <name>`, and
    /// for an automatic snapshot `revert to automatic snapshot <UTC time>`
    /// rather than its fallback name, which is only for older clients.
    pub fn revert_label(&self) -> String {
        match self.kind {
            CheckpointKind::Auto => format!(
                "revert to automatic snapshot {} UTC",
                auto::format_minutes(self.created_ms, 0)
            ),
            _ => format!("revert to {}", self.name),
        }
    }
}

/// A branch (`docs/spec/sync.md` §5.7). Its documents are its source line's,
/// forked at `base`; its own versions are [`Checkpoint`]s with its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub id: BranchId,
    pub name: String,
    pub note: String,
    pub author: AuthorId,
    /// Unix milliseconds.
    pub created_ms: i64,
    /// The line it was forked from.
    pub from: Line,
    /// The version it was forked at, when it was made from one.
    pub from_checkpoint: Option<CheckpointId>,
    /// `from`'s version at the fork.
    pub base: ProjectVersion,
    /// Its layer stack, strongest first.
    pub layer_stack: Vec<SublayerId>,
}

/// One merge of a line into another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRecord {
    pub source: Line,
    pub target: Line,
    pub author: AuthorId,
    /// Unix milliseconds.
    pub at_ms: i64,
    /// The named version made on `target` right before (undoing the merge
    /// goes back to it).
    pub before: CheckpointId,
}

/// Project history: named versions, stored in one Loro document that syncs like
/// a sublayer ([`DocKey::History`]) and is saved as `history.loro`.
///
/// Concurrent checkpoints from several people never conflict (each has its own
/// ID); concurrent renames of the same named version are last-writer-wins.
/// Keeping an automatic snapshot (renaming it) writes a new named version, so
/// two people keeping the same snapshot concurrently get two.
#[derive(Debug)]
pub struct History {
    doc: LoroDoc,
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl History {
    pub fn new() -> Self {
        let doc = LoroDoc::new();
        doc.set_record_timestamp(true);
        History { doc }
    }

    pub fn from_snapshot(bytes: &[u8]) -> Result<Self, SyncError> {
        let h = History::new();
        h.doc.import(bytes)?;
        Ok(h)
    }

    /// Load `history.loro` from the project at `project`, its file or a
    /// `.bae` directory (empty history if missing).
    pub fn load(project: impl AsRef<Path>) -> Result<Self, SyncError> {
        let project = project.as_ref();
        let read = bae_model::project::ProjectDocs::open(project)
            .and_then(|mut docs| docs.read(HISTORY_FILE))
            .map_err(|e| crate::dir::file_error(project, e))?;
        match read {
            Some(bytes) => Self::from_snapshot(&bytes),
            None => Ok(History::new()),
        }
    }

    /// Save as `history.loro` in the project at `project`: its file, or a
    /// `.bae` directory (temporary file + rename).
    pub fn save(&self, project: impl AsRef<Path>) -> Result<(), SyncError> {
        if project.as_ref().is_file() {
            let side = bae_model::SideDocs {
                index: (HISTORY_FILE.into(), self.doc.clone()),
                docs: Vec::new(),
                folder: None,
            };
            return bae_model::project::write_side_docs(project.as_ref(), &side)
                .map_err(|e| crate::dir::file_error(project.as_ref(), e));
        }
        let path = project.as_ref().join(HISTORY_FILE);
        let tmp = project.as_ref().join(format!(
            "{HISTORY_FILE}.tmp-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let bytes = self.export_snapshot()?;
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&bytes)?;
            bae_model::durable::sync_file(&f)?;
            drop(f);
            fs::rename(&tmp, &path)
        };
        write().map_err(|e| {
            let _ = fs::remove_file(&tmp);
            SyncError::io(&path)(e)
        })
    }

    /// The underlying document (read-only use).
    pub fn doc(&self) -> &LoroDoc {
        &self.doc
    }

    /// The project's layout as someone sharing it last published it
    /// ([`set_layout`](Self::set_layout)); `None` if nobody did (a project
    /// shared only by older builds, which do not know it).
    pub fn layout(&self) -> Option<Layout> {
        let LoroValue::Map(m) = self.doc.get_map(LAYOUT).get_deep_value() else {
            return None;
        };
        m.get(K_STACK)?;
        let path_mappings = match m.get(K_PATH_MAPPINGS) {
            Some(LoroValue::String(s)) => serde_json::from_str(s).unwrap_or_default(),
            _ => Vec::new(),
        };
        Some(Layout {
            layer_stack: read_stack(m.get(K_STACK)),
            path_mappings,
        })
    }

    /// Publish `layout` as the project's (spec 2.5; last writer wins). Like a
    /// version, not a command: not undone by Edit ▸ Undo. Returns whether it
    /// changed anything. Older builds keep the map as it is and never read
    /// it.
    pub fn set_layout(&mut self, author: &AuthorId, layout: &Layout) -> Result<bool, SyncError> {
        if self.layout().as_ref() == Some(layout) {
            return Ok(false);
        }
        let map = self.doc.get_map(LAYOUT);
        map.insert(K_STACK, stack_json(&layout.layer_stack))?;
        let mappings = serde_json::to_string(&layout.path_mappings).expect("strings");
        map.insert(K_PATH_MAPPINGS, mappings)?;
        map.insert(K_AUTHOR, author.as_str())?;
        map.insert(K_AT, now_ms())?;
        self.commit(author, "layout.set");
        Ok(true)
    }

    /// The names people go by (their preferences' name for collaborators),
    /// by author: each wrote their own ([`set_name`](Self::set_name)) while
    /// sharing the project, so others see it also once they are gone (the
    /// version history, an offline merge). Empty for a history only older
    /// builds wrote, which do not know the map.
    pub fn names(&self) -> BTreeMap<AuthorId, String> {
        let LoroValue::Map(m) = self.doc.get_map(NAMES).get_deep_value() else {
            return BTreeMap::new();
        };
        m.iter()
            .filter_map(|(author, name)| match name {
                LoroValue::String(name) if !name.is_empty() => {
                    Some((AuthorId::new(author).ok()?, name.to_string()))
                }
                _ => None,
            })
            .collect()
    }

    /// The name `author` goes by ([`names`](Self::names)).
    pub fn name_of(&self, author: &AuthorId) -> Option<String> {
        match self.doc.get_map(NAMES).get(author.as_str())? {
            ValueOrContainer::Value(LoroValue::String(name)) if !name.is_empty() => {
                Some(name.to_string())
            }
            _ => None,
        }
    }

    /// Record the name `author` goes by (trimmed; `None` or empty: none,
    /// they show by their account name), only theirs, and only if it
    /// differs from what is recorded: last writer wins. Like a version, not
    /// a command: not undone by Edit ▸ Undo. Returns whether it changed
    /// anything. Older builds keep the map as it is and never read it.
    pub fn set_name(&mut self, author: &AuthorId, name: Option<&str>) -> Result<bool, SyncError> {
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        if self.name_of(author).as_deref() == name {
            return Ok(false);
        }
        let map = self.doc.get_map(NAMES);
        match name {
            Some(name) => map.insert(author.as_str(), name)?,
            None => map.delete(author.as_str())?,
        }
        self.commit(author, "name.set");
        Ok(true)
    }

    /// Where the sublayers made while the project was shared went in their
    /// creators' stacks ([`place`](Self::place), spec 2.5). Empty for a
    /// history only older builds wrote, which do not know the map.
    pub fn placements(&self) -> Placements {
        let LoroValue::Map(m) = self.doc.get_map(PLACEMENTS).get_deep_value() else {
            return Placements::new();
        };
        m.iter()
            .filter_map(|(id, value)| {
                let LoroValue::String(json) = value else {
                    return None;
                };
                Some((SublayerId::new(id).ok()?, Placement::parse(json)?))
            })
            .collect()
    }

    /// Record where `id`, a sublayer made here, is in our stack: right under
    /// `above` (`None`: at the top), right over `below` (`None`: at the
    /// bottom), numbered after every placement recorded so far. Only once
    /// per sublayer: returns `false` (and writes nothing) if it has a place
    /// already. Like a version, not a command: not undone by Edit ▸ Undo.
    /// Older builds keep the map as it is and never read it.
    pub fn place(
        &mut self,
        author: &AuthorId,
        id: &SublayerId,
        above: Option<&SublayerId>,
        below: Option<&SublayerId>,
    ) -> Result<bool, SyncError> {
        let placements = self.placements();
        if placements.contains_key(id) {
            return Ok(false);
        }
        let placement = Placement {
            above: above.cloned(),
            below: below.cloned(),
            seq: placements.values().map(|p| p.seq).max().unwrap_or(0) + 1,
        };
        self.doc
            .get_map(PLACEMENTS)
            .insert(id.as_str(), placement.json())?;
        self.commit(author, "sublayer.place");
        Ok(true)
    }

    pub fn version(&self) -> VersionVector {
        self.doc.oplog_vv()
    }

    pub fn export_snapshot(&self) -> Result<Vec<u8>, SyncError> {
        Ok(self.doc.export(ExportMode::Snapshot)?)
    }

    pub fn export_updates(&self, since: &VersionVector) -> Result<Vec<u8>, SyncError> {
        Ok(self.doc.export(ExportMode::updates(since))?)
    }

    pub fn import(&mut self, bytes: &[u8]) -> Result<(), SyncError> {
        self.doc.import(bytes)?;
        Ok(())
    }

    /// The checkpoints of `line`: the root map for the main line, the
    /// branch's own map for a branch (older clients only see the root one).
    fn checkpoints_map(&self, line: &Line) -> Result<LoroMap, SyncError> {
        match line {
            Line::Main => Ok(self.doc.get_map(CHECKPOINTS)),
            Line::Branch(id) => child_map(&self.branch_map(id)?, CHECKPOINTS)
                .ok_or_else(|| SyncError::UnknownBranch(id.to_string())),
        }
    }

    fn branch_map(&self, id: &BranchId) -> Result<LoroMap, SyncError> {
        child_map(&self.doc.get_map(BRANCHES), id.as_str())
            .ok_or_else(|| SyncError::UnknownBranch(id.to_string()))
    }

    /// Every line: the main line, then the branches (oldest first).
    pub fn lines(&self) -> Vec<Line> {
        let mut lines = vec![Line::Main];
        lines.extend(self.branches().into_iter().map(|b| Line::Branch(b.id)));
        lines
    }

    pub(crate) fn commit(&self, author: &AuthorId, label: &str) {
        let msg = serde_json::json!({ "author": author, "label": label }).to_string();
        self.doc.set_next_commit_message(&msg);
        self.doc.commit();
    }

    /// Name the current version of `stage`, the documents of `line`.
    pub fn create_checkpoint(
        &mut self,
        line: &Line,
        stage: &Stage,
        author: &AuthorId,
        name: &str,
        note: &str,
    ) -> Result<Checkpoint, SyncError> {
        let cp = Checkpoint {
            id: CheckpointId::new(),
            line: line.clone(),
            kind: CheckpointKind::Named,
            name: name.to_owned(),
            note: note.to_owned(),
            author: author.clone(),
            created_ms: now_ms(),
            layer_stack: stage.layer_stack().to_vec(),
            version: ProjectVersion::current(stage),
        };
        self.write_checkpoint(&cp)?;
        self.commit(author, "checkpoint.create");
        Ok(cp)
    }

    /// Write an automatic snapshot of `version` (not committed: see
    /// [`AutoSnapshots`], whose public methods take `&mut History`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_auto_snapshot(
        &self,
        line: &Line,
        stage: &Stage,
        author: &AuthorId,
        created_ms: i64,
        name: String,
        version: ProjectVersion,
        prev: Option<&CheckpointId>,
    ) -> Result<Checkpoint, SyncError> {
        let cp = Checkpoint {
            id: CheckpointId::new(),
            line: line.clone(),
            kind: CheckpointKind::Auto,
            name,
            note: String::new(),
            author: author.clone(),
            created_ms,
            layer_stack: stage.layer_stack().to_vec(),
            version,
        };
        let map = self.write_checkpoint(&cp)?;
        map.insert(K_KIND, KIND_AUTO)?;
        map.insert(K_AUTO_NAME, cp.name.as_str())?;
        map.insert(K_PREV, prev.map_or("", |p| p.0.as_str()))?;
        Ok(cp)
    }

    fn write_checkpoint(&self, cp: &Checkpoint) -> Result<LoroMap, SyncError> {
        let map = self
            .checkpoints_map(&cp.line)?
            .insert_container(&cp.id.0, LoroMap::new())?;
        map.insert(K_NAME, cp.name.as_str())?;
        map.insert(K_NOTE, cp.note.as_str())?;
        map.insert(K_AUTHOR, cp.author.as_str())?;
        map.insert(K_CREATED, cp.created_ms)?;
        map.insert(K_STACK, stack_json(&cp.layer_stack))?;
        write_version(&map, K_VERSIONS, &cp.version)?;
        Ok(map)
    }

    /// Delete checkpoints of `line` (not committed); returns how many existed.
    pub(crate) fn remove_checkpoints(
        &self,
        line: &Line,
        ids: &[CheckpointId],
    ) -> Result<usize, SyncError> {
        let Ok(map) = self.checkpoints_map(line) else {
            return Ok(0);
        };
        let mut n = 0;
        for id in ids {
            if map.get(&id.0).is_some() {
                map.delete(&id.0)?;
                n += 1;
            }
        }
        Ok(n)
    }

    /// All checkpoints of `line` (named versions and automatic snapshots),
    /// oldest first.
    pub fn checkpoints(&self, line: &Line) -> Vec<Checkpoint> {
        self.entries(line).into_iter().map(|(cp, _)| cp).collect()
    }

    /// Named versions of `line` only (everything that is not an automatic
    /// snapshot), oldest first.
    pub fn named_checkpoints(&self, line: &Line) -> Vec<Checkpoint> {
        self.checkpoints_where(line, |c| !c.is_auto())
    }

    /// Automatic snapshots of `line` only, oldest first.
    pub fn auto_snapshots(&self, line: &Line) -> Vec<Checkpoint> {
        self.checkpoints_where(line, Checkpoint::is_auto)
    }

    /// The checkpoints of `line` `keep` accepts, oldest first.
    pub fn checkpoints_where(
        &self,
        line: &Line,
        mut keep: impl FnMut(&Checkpoint) -> bool,
    ) -> Vec<Checkpoint> {
        let mut out = self.checkpoints(line);
        out.retain(|c| keep(c));
        out
    }

    /// Every checkpoint of `line` with its `prev` (automatic snapshots),
    /// oldest first.
    pub(crate) fn entries(&self, line: &Line) -> Vec<(Checkpoint, Option<CheckpointId>)> {
        let Ok(map) = self.checkpoints_map(line) else {
            return Vec::new();
        };
        let LoroValue::Map(all) = map.get_deep_value() else {
            return Vec::new();
        };
        let mut out: Vec<_> = all
            .iter()
            .filter_map(|(id, v)| parse_entry(line, id, v))
            .collect();
        out.cold_sort_by(|(a, _), (b, _)| (a.created_ms, &a.id).cmp(&(b.created_ms, &b.id)));
        out
    }

    /// For each of `ids`: the op that wrote its entry and the history
    /// document's version at that op (the op included), so the entries of
    /// checkpoints written by someone who already had another one are known to
    /// be later. An entry written in the open (uncommitted) change comes after
    /// everything in the document. Missing for entries that are not there or
    /// whose op is not in the readable history.
    pub(crate) fn written<'a>(
        &self,
        line: &Line,
        ids: impl IntoIterator<Item = &'a CheckpointId>,
    ) -> FxHashMap<CheckpointId, (ID, VersionVector)> {
        let mut out = FxHashMap::default();
        let Ok(map) = self.checkpoints_map(line) else {
            return out;
        };
        let all = self.doc.oplog_vv();
        for id in ids {
            let Some(ValueOrContainer::Container(c)) = map.get(&id.0) else {
                continue;
            };
            let ContainerID::Normal { peer, counter, .. } = c.id() else {
                continue;
            };
            let op = ID::new(peer, counter);
            let past = if all.includes_id(op) {
                match self.doc.try_frontiers_to_vv(&Frontiers::from_id(op)) {
                    Ok(Some(vv)) => vv,
                    _ => continue,
                }
            } else if peer == self.doc.peer_id() {
                let mut vv = all.clone();
                vv.insert(peer, counter + 1);
                vv
            } else {
                continue;
            };
            out.insert(id.clone(), (op, past));
        }
        out
    }

    /// A checkpoint of any line.
    pub fn checkpoint(&self, id: &CheckpointId) -> Option<Checkpoint> {
        let (line, _, entry) = self.find(id)?;
        parse_entry(&line, &id.0, &entry.get_deep_value()).map(|(cp, _)| cp)
    }

    /// The line a checkpoint is on, its line's checkpoints map, and its entry.
    fn find(&self, id: &CheckpointId) -> Option<(Line, LoroMap, LoroMap)> {
        self.lines().into_iter().find_map(|line| {
            let map = self.checkpoints_map(&line).ok()?;
            let entry = child_map(&map, &id.0)?;
            Some((line, map, entry))
        })
    }

    /// Rename a checkpoint and optionally change its note; returns its ID,
    /// which changes when it was an automatic snapshot ([`Checkpoint::kind`]
    /// `Auto`; one an older client renamed is a named version already and is
    /// renamed in place).
    ///
    /// Renaming an automatic snapshot keeps it (the history panel's "keep this
    /// snapshot"): it is written again as a named version under a new ID, with
    /// the same fields (author, time, layer stack, version), and the automatic
    /// snapshot is deleted in the same commit. A client pruning the automatic
    /// snapshot concurrently cannot delete the copy, which it has never seen;
    /// edits inside the old entry would be lost, because deleting a key wins
    /// over concurrent edits inside it. Renames by clients that predate kinds
    /// edit the entry in place, so they are still lost to a concurrent prune.
    pub fn rename_checkpoint(
        &mut self,
        id: &CheckpointId,
        author: &AuthorId,
        name: &str,
        note: Option<&str>,
    ) -> Result<CheckpointId, SyncError> {
        let unknown = || SyncError::UnknownCheckpoint(id.0.clone());
        let (line, checkpoints, mut map) = self.find(id).ok_or_else(unknown)?;
        let fields = map.get_deep_value();
        let (cp, _) = parse_entry(&line, &id.0, &fields).ok_or_else(unknown)?;
        let mut new_id = id.clone();
        if cp.is_auto() {
            let LoroValue::Map(fields) = fields else {
                return Err(unknown());
            };
            new_id = CheckpointId::new();
            let copy = checkpoints.insert_container(&new_id.0, LoroMap::new())?;
            for (key, value) in fields.iter() {
                if ![K_KIND, K_AUTO_NAME, K_PREV].contains(&key.as_str()) {
                    copy_value(&copy, key, value)?;
                }
            }
            checkpoints.delete(&id.0)?;
            map = copy;
        } else if map.get(K_KIND).is_some() && cp.kind == CheckpointKind::Named {
            // An automatic snapshot an older client renamed (or gave a note):
            // a named version already, renamed in place. Without the automatic
            // keys it stays one whatever its name becomes.
            for key in [K_KIND, K_AUTO_NAME, K_PREV] {
                if map.get(key).is_some() {
                    map.delete(key)?;
                }
            }
        }
        map.insert(K_NAME, name)?;
        if let Some(note) = note {
            map.insert(K_NOTE, note)?;
        }
        self.commit(author, "checkpoint.rename");
        Ok(new_id)
    }

    /// Remove a checkpoint (the project history itself is untouched).
    pub fn delete_checkpoint(
        &mut self,
        id: &CheckpointId,
        author: &AuthorId,
    ) -> Result<bool, SyncError> {
        let Some((_, map, _)) = self.find(id) else {
            return Ok(false);
        };
        map.delete(&id.0)?;
        self.commit(author, "checkpoint.delete");
        Ok(true)
    }

    // ---- branches ----

    /// A new branch of `from`, forked at `base` (its documents are made with
    /// [`crate::fork`]). Concurrent branches never conflict (each has its own
    /// ID).
    #[allow(clippy::too_many_arguments)]
    pub fn create_branch(
        &mut self,
        author: &AuthorId,
        name: &str,
        note: &str,
        from: &Line,
        from_checkpoint: Option<&CheckpointId>,
        base: &ProjectVersion,
        layer_stack: &[SublayerId],
    ) -> Result<Branch, SyncError> {
        let branch = Branch {
            id: BranchId::new(),
            name: name.to_owned(),
            note: note.to_owned(),
            author: author.clone(),
            created_ms: now_ms(),
            from: from.clone(),
            from_checkpoint: from_checkpoint.cloned(),
            base: base.clone(),
            layer_stack: layer_stack.to_vec(),
        };
        let map = self
            .doc
            .get_map(BRANCHES)
            .insert_container(branch.id.as_str(), LoroMap::new())?;
        map.insert(K_NAME, name)?;
        map.insert(K_NOTE, note)?;
        map.insert(K_AUTHOR, author.as_str())?;
        map.insert(K_CREATED, branch.created_ms)?;
        map.insert(K_FROM, from.key())?;
        if let Some(cp) = from_checkpoint {
            map.insert(K_FROM_CHECKPOINT, cp.0.as_str())?;
        }
        write_version(&map, K_BASE, base)?;
        map.insert(K_STACK, stack_json(layer_stack))?;
        map.insert_container(CHECKPOINTS, LoroMap::new())?;
        self.commit(author, "branch.create");
        Ok(branch)
    }

    /// Every branch, oldest first.
    pub fn branches(&self) -> Vec<Branch> {
        let LoroValue::Map(all) = self.doc.get_map(BRANCHES).get_deep_value() else {
            return Vec::new();
        };
        let mut out: Vec<Branch> = all
            .iter()
            .filter_map(|(id, v)| parse_branch(id, v))
            .collect();
        out.cold_sort_by(|a, b| (a.created_ms, &a.id).cmp(&(b.created_ms, &b.id)));
        out
    }

    /// Whether branch `id` was deleted ([`delete_branch`](Self::delete_branch),
    /// by anyone, here or elsewhere): its entry was there and is gone. One
    /// this history has not heard of yet is not: its documents may arrive
    /// before its entry does (spec 5.7). Branch IDs are never reused, so a
    /// deleted branch stays deleted.
    pub fn is_deleted_branch(&self, id: &BranchId) -> bool {
        deleted_branch(&self.doc, id)
    }

    pub fn branch(&self, id: &BranchId) -> Option<Branch> {
        parse_branch(id.as_str(), &self.branch_map(id).ok()?.get_deep_value())
    }

    /// Rename a branch and optionally change its note (last writer wins).
    pub fn rename_branch(
        &mut self,
        id: &BranchId,
        author: &AuthorId,
        name: &str,
        note: Option<&str>,
    ) -> Result<(), SyncError> {
        let map = self.branch_map(id)?;
        map.insert(K_NAME, name)?;
        if let Some(note) = note {
            map.insert(K_NOTE, note)?;
        }
        self.commit(author, "branch.rename");
        Ok(())
    }

    /// The branch's layer stack changed (a sublayer added or removed on it).
    pub fn set_branch_stack(
        &mut self,
        id: &BranchId,
        author: &AuthorId,
        layer_stack: &[SublayerId],
    ) -> Result<(), SyncError> {
        self.branch_map(id)?
            .insert(K_STACK, stack_json(layer_stack))?;
        self.commit(author, "branch.stack");
        Ok(())
    }

    /// Delete a branch with its versions; its documents stop syncing.
    pub fn delete_branch(&mut self, id: &BranchId, author: &AuthorId) -> Result<bool, SyncError> {
        let map = self.doc.get_map(BRANCHES);
        if map.get(id.as_str()).is_none() {
            return Ok(false);
        }
        map.delete(id.as_str())?;
        self.commit(author, "branch.delete");
        Ok(true)
    }

    /// Note that `source` was merged into `target`, `before` being the named
    /// version made on `target` right before.
    pub fn record_merge(
        &mut self,
        author: &AuthorId,
        source: &Line,
        target: &Line,
        before: &CheckpointId,
    ) -> Result<MergeRecord, SyncError> {
        let record = MergeRecord {
            source: source.clone(),
            target: target.clone(),
            author: author.clone(),
            at_ms: now_ms(),
            before: before.clone(),
        };
        let map = self
            .doc
            .get_map(MERGES)
            .insert_container(&CheckpointId::new().0, LoroMap::new())?;
        map.insert(K_SOURCE, source.key())?;
        map.insert(K_TARGET, target.key())?;
        map.insert(K_AUTHOR, author.as_str())?;
        map.insert(K_AT, record.at_ms)?;
        map.insert(K_BEFORE, before.0.as_str())?;
        self.commit(author, "branch.merge");
        Ok(record)
    }

    /// Every merge, oldest first.
    pub fn merges(&self) -> Vec<MergeRecord> {
        let LoroValue::Map(all) = self.doc.get_map(MERGES).get_deep_value() else {
            return Vec::new();
        };
        let mut out: Vec<MergeRecord> = all.values().filter_map(parse_merge).collect();
        out.cold_sort_by_key(|m| m.at_ms);
        out
    }

    /// Read-only view of the project at a named version.
    pub fn view(&self, stage: &Stage, id: &CheckpointId) -> Result<VersionView, SyncError> {
        let cp = self
            .checkpoint(id)
            .ok_or_else(|| SyncError::UnknownCheckpoint(id.0.clone()))?;
        view_at(stage, &cp.version, Some(&cp.layer_stack))
    }

    /// Put the project (or part of it) back to a named version, as one new
    /// undoable step (see [`revert`]).
    pub fn revert_to(
        &self,
        stage: &mut Stage,
        author: &AuthorId,
        id: &CheckpointId,
        scope: &RevertScope,
    ) -> Result<StageEvent, SyncError> {
        let cp = self
            .checkpoint(id)
            .ok_or_else(|| SyncError::UnknownCheckpoint(id.0.clone()))?;
        revert(stage, author, &cp.revert_label(), &cp.version, scope)
    }

    /// Per-prim differences from one named version to another (`None`: to the
    /// current stage).
    pub fn diff(
        &self,
        stage: &Stage,
        from: &CheckpointId,
        to: Option<&CheckpointId>,
    ) -> Result<Vec<PrimDiff>, SyncError> {
        let get = |id: &CheckpointId| {
            self.checkpoint(id)
                .map(|c| c.version)
                .ok_or_else(|| SyncError::UnknownCheckpoint(id.0.clone()))
        };
        let from = get(from)?;
        let to = match to {
            Some(id) => get(id)?,
            None => ProjectVersion::current(stage),
        };
        diff(stage, &from, &to)
    }
}

/// Write `value` (as read with `get_deep_value`) under `key`, maps as map
/// containers.
fn copy_value(map: &LoroMap, key: &str, value: &LoroValue) -> Result<(), SyncError> {
    match value {
        LoroValue::Map(fields) => {
            let child = map.insert_container(key, LoroMap::new())?;
            for (k, v) in fields.iter() {
                copy_value(&child, k, v)?;
            }
        }
        other => {
            map.insert(key, other.clone())?;
        }
    }
    Ok(())
}

/// The map container under `key`, if there is one.
fn child_map(map: &LoroMap, key: &str) -> Option<LoroMap> {
    match map.get(key)? {
        ValueOrContainer::Container(c) => c.into_map().ok(),
        ValueOrContainer::Value(_) => None,
    }
}

/// `version` as a map container under `key`: sublayer → encoded vector.
fn write_version(map: &LoroMap, key: &str, version: &ProjectVersion) -> Result<(), SyncError> {
    let versions = map.insert_container(key, LoroMap::new())?;
    for (id, vv) in &version.sublayers {
        versions.insert(id.as_str(), vv.encode())?;
    }
    Ok(())
}

fn read_version(v: Option<&LoroValue>) -> ProjectVersion {
    let mut sublayers = BTreeMap::new();
    if let Some(LoroValue::Map(vs)) = v {
        for (k, v) in vs.iter() {
            if let (Ok(id), LoroValue::Binary(b)) = (SublayerId::new(k), v)
                && let Ok(vv) = VersionVector::decode(b)
            {
                sublayers.insert(id, vv);
            }
        }
    }
    ProjectVersion { sublayers }
}

fn stack_json(stack: &[SublayerId]) -> String {
    let ids: Vec<&str> = stack.iter().map(SublayerId::as_str).collect();
    serde_json::to_string(&ids).expect("strings")
}

fn read_stack(v: Option<&LoroValue>) -> Vec<SublayerId> {
    match v {
        Some(LoroValue::String(s)) => serde_json::from_str::<Vec<String>>(s)
            .unwrap_or_default()
            .iter()
            .filter_map(|s| SublayerId::new(s).ok())
            .collect(),
        _ => Vec::new(),
    }
}

fn read_string(m: &LoroMapValue, k: &str) -> Option<String> {
    match m.get(k) {
        Some(LoroValue::String(s)) => Some(s.to_string()),
        _ => None,
    }
}

fn read_author(m: &LoroMapValue) -> AuthorId {
    read_string(m, K_AUTHOR)
        .and_then(|a| AuthorId::new(&a).ok())
        .unwrap_or_else(AuthorId::system)
}

fn read_i64(m: &LoroMapValue, k: &str) -> i64 {
    match m.get(k) {
        Some(LoroValue::I64(n)) => *n,
        _ => 0,
    }
}

fn parse_branch(id: &str, v: &LoroValue) -> Option<Branch> {
    let LoroValue::Map(m) = v else {
        return None;
    };
    Some(Branch {
        id: BranchId::parse(id).ok()?,
        name: read_string(m, K_NAME).unwrap_or_default(),
        note: read_string(m, K_NOTE).unwrap_or_default(),
        author: read_author(m),
        created_ms: read_i64(m, K_CREATED),
        from: Line::from_key(&read_string(m, K_FROM).unwrap_or_default())?,
        from_checkpoint: read_string(m, K_FROM_CHECKPOINT).map(CheckpointId),
        base: read_version(m.get(K_BASE)),
        layer_stack: read_stack(m.get(K_STACK)),
    })
}

fn parse_merge(v: &LoroValue) -> Option<MergeRecord> {
    let LoroValue::Map(m) = v else {
        return None;
    };
    Some(MergeRecord {
        source: Line::from_key(&read_string(m, K_SOURCE)?)?,
        target: Line::from_key(&read_string(m, K_TARGET)?)?,
        author: read_author(m),
        at_ms: read_i64(m, K_AT),
        before: CheckpointId(read_string(m, K_BEFORE)?),
    })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// A checkpoint of `line` and, for automatic snapshots, its `prev`.
fn parse_entry(line: &Line, id: &str, v: &LoroValue) -> Option<(Checkpoint, Option<CheckpointId>)> {
    let LoroValue::Map(m) = v else {
        return None;
    };
    let string = |k: &str| read_string(m, k);
    let name = string(K_NAME).unwrap_or_default();
    let note = string(K_NOTE).unwrap_or_default();
    let (kind, prev) = match string(K_KIND).as_deref() {
        None => (CheckpointKind::Named, None),
        Some(KIND_AUTO) if note.is_empty() && string(K_AUTO_NAME).as_ref() == Some(&name) => {
            let prev = string(K_PREV).filter(|p| !p.is_empty()).map(CheckpointId);
            (CheckpointKind::Auto, prev)
        }
        // Renamed (or given a note) by a client that predates kinds.
        Some(KIND_AUTO) => (CheckpointKind::Named, None),
        Some(other) => (CheckpointKind::Other(other.to_owned()), None),
    };
    let cp = Checkpoint {
        id: CheckpointId(id.to_owned()),
        line: line.clone(),
        kind,
        name,
        note,
        author: read_author(m),
        created_ms: read_i64(m, K_CREATED),
        layer_stack: read_stack(m.get(K_STACK)),
        version: read_version(m.get(K_VERSIONS)),
    };
    Some((cp, prev))
}

// ---- read-only views ----

/// The project at some version. Read-only: only `&Stage` is handed out.
#[derive(Debug)]
pub struct VersionView {
    stage: Stage,
    version: ProjectVersion,
    missing: Vec<SublayerId>,
}

impl VersionView {
    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    pub fn version(&self) -> &ProjectVersion {
        &self.version
    }

    /// Sublayers of that version's stack that are no longer in the project, so
    /// they could not be shown.
    pub fn missing(&self) -> &[SublayerId] {
        &self.missing
    }
}

/// Build a read-only stage at `version`. `layer_stack` (strongest first) defaults
/// to the current stack. Cross-project references are not attached.
pub fn view_at(
    stage: &Stage,
    version: &ProjectVersion,
    layer_stack: Option<&[SublayerId]>,
) -> Result<VersionView, SyncError> {
    let stack = layer_stack.unwrap_or(stage.layer_stack());
    let mut layers = Vec::new();
    let mut missing = Vec::new();
    for id in stack {
        match stage.sublayer(id) {
            Some(live) => layers.push(layer_at(live, &version.get(id))?.into_owned()?),
            None => missing.push(id.clone()),
        }
    }
    if layers.is_empty() {
        return Err(SyncError::VersionNotAvailable(
            stack.first().cloned().unwrap_or_else(SublayerId::root),
        ));
    }
    Ok(VersionView {
        stage: Stage::from_sublayers(layers)?,
        version: version.clone(),
        missing,
    })
}

/// A sublayer at some version: the live one if the version is current.
pub(crate) enum LayerAt<'a> {
    Live(&'a Sublayer),
    /// Boxed: a `Sublayer` is large next to the other variants.
    Past(Box<Sublayer>),
    /// Made ahead of time ([`prepare_past_layers`]).
    Prepared(Arc<Sublayer>),
}

impl LayerAt<'_> {
    pub(crate) fn get(&self) -> &Sublayer {
        match self {
            LayerAt::Live(s) => s,
            LayerAt::Past(s) => s,
            LayerAt::Prepared(s) => s,
        }
    }

    pub(crate) fn into_owned(self) -> Result<Sublayer, SyncError> {
        match self {
            LayerAt::Past(s) => Ok(*s),
            LayerAt::Live(s) => Ok(Sublayer::from_snapshot(
                s.id().clone(),
                &s.export_snapshot()?,
            )?),
            LayerAt::Prepared(s) => Ok(Sublayer::from_snapshot(
                s.id().clone(),
                &s.export_snapshot()?,
            )?),
        }
    }
}

pub(crate) fn layer_at<'a>(
    live: &'a Sublayer,
    vv: &VersionVector,
) -> Result<LayerAt<'a>, SyncError> {
    let doc = live.doc();
    let now = doc.oplog_vv();
    if *vv == now {
        return Ok(LayerAt::Live(live));
    }
    if vv.is_empty() {
        return Ok(LayerAt::Past(Box::new(Sublayer::new(live.id().clone()))));
    }
    if !now.includes_vv(vv) {
        // A collaborator's version whose ops have not arrived here yet.
        return Err(SyncError::VersionNotAvailable(live.id().clone()));
    }
    if let Some(past) = prepared(live.id(), vv) {
        return Ok(LayerAt::Prepared(past));
    }
    REPLAYED.with(|n| n.set(n.get() + 1));
    Ok(LayerAt::Past(Box::new(past_layer(live.id(), doc, vv)?)))
}

/// `doc`, the sublayer `id`, as it was at `vv` (which it includes): its
/// history replayed back to there, which takes seconds on a project shared
/// for a while.
fn past_layer(id: &SublayerId, doc: &LoroDoc, vv: &VersionVector) -> Result<Sublayer, SyncError> {
    let frontiers = doc.vv_to_frontiers(vv);
    let bytes = doc.export(ExportMode::SnapshotAt {
        version: Cow::Owned(frontiers),
    })?;
    Ok(Sublayer::from_snapshot(id.clone(), &bytes)?)
}

// ---- past layers made ahead ----
//
// Going back to a version needs each sublayer as it was then: its history
// replayed back to there, which takes seconds on a project shared for a
// while. It is done on threads of their own, never on the caller's (the
// app's UI thread): for the newest named versions ahead of time
// ([`prepare_past_layers`]), for any other rollback when it is asked for
// ([`prepare_revert`]). [`layer_at`] takes what they made.

/// A sublayer as it was at a version, made (or being made) on another
/// thread.
struct Prepared {
    layer: SublayerId,
    version: VersionVector,
    /// `None` while it is being made.
    past: Option<Arc<Sublayer>>,
    /// Wanted by the last [`prepare_past_layers`] call.
    ahead: bool,
    /// [`PreparedRevert`]s holding it.
    holders: usize,
}

/// What [`prepare_past_layers`] and [`prepare_revert`] made or are making.
static PREPARED: Mutex<Vec<Prepared>> = Mutex::new(Vec::new());

fn prepared_list() -> std::sync::MutexGuard<'static, Vec<Prepared>> {
    PREPARED.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    /// Sublayers [`layer_at`] replayed back to a version itself on this
    /// thread ([`replays_on_this_thread`]).
    static REPLAYED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many times this thread replayed a sublayer's history back to a
/// version itself (instead of taking it from [`prepare_revert`] or
/// [`prepare_past_layers`]): tests check that the app's UI thread never
/// does.
#[doc(hidden)]
pub fn replays_on_this_thread() -> u64 {
    REPLAYED.with(std::cell::Cell::get)
}

fn prepared(layer: &SublayerId, version: &VersionVector) -> Option<Arc<Sublayer>> {
    prepared_list()
        .iter()
        .find(|p| p.layer == *layer && p.version == *version)
        .and_then(|p| p.past.clone())
}

/// One sublayer to make: its live document (a handle: copied on the worker)
/// and the version.
type Job = (SublayerId, LoroDoc, VersionVector);

/// Registers `(layer, version)` in `list`; returns whether it has to be made.
fn want(
    list: &mut Vec<Prepared>,
    layer: &SublayerId,
    version: &VersionVector,
    ahead: bool,
    hold: bool,
) -> bool {
    if let Some(p) = list
        .iter_mut()
        .find(|p| p.layer == *layer && p.version == *version)
    {
        p.ahead |= ahead;
        p.holders += usize::from(hold);
        return false;
    }
    list.push(Prepared {
        layer: layer.clone(),
        version: version.clone(),
        past: None,
        ahead,
        holders: usize::from(hold),
    });
    true
}

/// Makes `jobs` on a thread of its own, one after another, each from a copy
/// of the live sublayer taken while the app edits on
/// ([`bae_model::copy_in_steps`]), so replaying it blocks nobody. A sublayer that is not wanted any more by the time its
/// turn comes is skipped. `done` runs when all are made (or failed).
fn make(jobs: Vec<Job>, done: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("bae-sync-past-layers".into())
        .spawn(move || {
            for (id, doc, vv) in jobs {
                let wanted = prepared_list()
                    .iter()
                    .any(|p| p.layer == id && p.version == vv && p.past.is_none());
                if !wanted {
                    continue;
                }
                let copy = bae_model::copy_in_steps(&doc);
                let made =
                    (copy.map_err(SyncError::from)).and_then(|doc| past_layer(&id, &doc, &vv));
                let mut list = prepared_list();
                let slot = list.iter().position(|p| p.layer == id && p.version == vv);
                match (made, slot) {
                    (Ok(past), Some(i)) => list[i].past = Some(Arc::new(past)),
                    // Not made: `layer_at` replays it as before.
                    (Err(_), Some(i)) => {
                        list.remove(i);
                    }
                    // Not wanted any more.
                    (_, None) => {}
                }
            }
            done();
        });
    if spawned.is_err() {
        prepared_list().retain(|p| p.past.is_some());
    }
}

/// The sublayers of `stage` a rollback to `version` replays: each one it
/// has now whose version then is not nothing (a sublayer added since goes
/// back to empty, made without replaying). Also those at their version now:
/// the user may edit them before the rollback is applied.
fn jobs_for(stage: &Stage, version: &ProjectVersion) -> Vec<(SublayerId, LoroDoc, VersionVector)> {
    version
        .sublayers
        .iter()
        .filter_map(|(id, vv)| {
            let live = stage.sublayer(id)?;
            (!vv.is_empty() && live.doc().oplog_vv().includes_vv(vv))
                .then(|| (id.clone(), live.doc().clone(), vv.clone()))
        })
        .collect()
}

/// Makes, on a thread of its own, each sublayer of `stage` as it was at
/// each of `versions` (the newest named versions, which Restore Version
/// and Restore Layer most often go back to), so a rollback to one of them
/// is ready at once (#1248). What was made for versions not asked for any
/// more, and that no [`PreparedRevert`] holds, is dropped (the memory of a
/// whole project per version). Returns at once.
pub fn prepare_past_layers(stage: &Stage, versions: &[ProjectVersion]) {
    let mut jobs = Vec::new();
    {
        let mut list = prepared_list();
        for p in list.iter_mut() {
            p.ahead = false;
        }
        for version in versions {
            for (id, doc, vv) in jobs_for(stage, version) {
                if want(&mut list, &id, &vv, true, false) {
                    jobs.push((id, doc, vv));
                }
            }
        }
        list.retain(|p| p.ahead || p.holders > 0);
    }
    if !jobs.is_empty() {
        make(jobs, || {});
    }
}

/// A rollback's sublayers as they were at its version, being made on a
/// thread of its own ([`prepare_revert`]). While it is held, [`revert`],
/// [`History::revert_to`] and the `version.revert` command take them from
/// there instead of replaying history on the caller's thread; once it is
/// ready they apply at once, to the project as it is then (edits made
/// meanwhile are kept, as with any rollback). Dropping it cancels.
pub struct PreparedRevert {
    version: ProjectVersion,
    keys: Vec<(SublayerId, VersionVector)>,
    state: Arc<RevertState>,
}

#[derive(Default)]
struct RevertState {
    ready: Mutex<bool>,
    changed: std::sync::Condvar,
    /// Run once when ready ([`PreparedRevert::on_ready`]).
    callbacks: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
}

impl RevertState {
    fn finish(&self) {
        *self.ready.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.changed.notify_all();
        let callbacks =
            std::mem::take(&mut *self.callbacks.lock().unwrap_or_else(|e| e.into_inner()));
        for f in callbacks {
            f();
        }
    }
}

/// Starts making what a rollback of `stage` to `version` needs (each
/// sublayer as it was then) on a thread of its own, and returns at once:
/// the work on the caller's thread is taking handles of the sublayers. Use
/// it for every rollback the app's UI thread asks for (Restore Version,
/// Restore Layer, going back to before a step of the activity log):
///
/// ```ignore
/// let pending = bae_sync::history::prepare_revert(&stage, &to);
/// pending.on_ready(move || wake_the_ui());   // or poll `is_ready()`
/// // later, on the UI thread, once `pending.is_ready()`:
/// let event = bae_sync::history::revert(&mut stage, &author, label, pending.version(), &scope)?;
/// drop(pending); // or drop it before it is ready to cancel
/// ```
///
/// Keep `pending` alive until the rollback is applied: it holds what was
/// made. A version whose operations have not all arrived here yet is not
/// made ([`revert`] then fails with `VersionNotAvailable`, as before).
pub fn prepare_revert(stage: &Stage, version: &ProjectVersion) -> PreparedRevert {
    let state = Arc::new(RevertState::default());
    let mut keys = Vec::new();
    let mut jobs = Vec::new();
    {
        let mut list = prepared_list();
        for (id, doc, vv) in jobs_for(stage, version) {
            keys.push((id.clone(), vv.clone()));
            if want(&mut list, &id, &vv, false, true) {
                jobs.push((id, doc, vv));
            }
        }
    }
    let pending = PreparedRevert {
        version: version.clone(),
        keys,
        state: state.clone(),
    };
    // Also what another rollback or `prepare_past_layers` is still making.
    let waiting = pending.missing();
    if jobs.is_empty() && !waiting {
        state.finish();
    } else {
        let keys = pending.keys.clone();
        let watcher = state.clone();
        make(jobs, move || {
            // Made by another worker: wait for it too.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
            while std::time::Instant::now() < deadline
                && keys.iter().any(|(id, vv)| {
                    prepared_list()
                        .iter()
                        .any(|p| p.layer == *id && p.version == *vv && p.past.is_none())
                })
            {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            watcher.finish();
        });
    }
    pending
}

impl PreparedRevert {
    /// The version it goes back to.
    pub fn version(&self) -> &ProjectVersion {
        &self.version
    }

    /// Whether a sublayer it needs is still being made.
    fn missing(&self) -> bool {
        let list = prepared_list();
        self.keys.iter().any(|(id, vv)| {
            list.iter()
                .any(|p| p.layer == *id && p.version == *vv && p.past.is_none())
        })
    }

    /// Everything is made (or could not be: the rollback then replays
    /// that sublayer, as before).
    pub fn is_ready(&self) -> bool {
        *self.state.ready.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until it is ready, at most `timeout`; whether it is. Not on a
    /// UI thread.
    pub fn wait(&self, timeout: std::time::Duration) -> bool {
        let ready = self.state.ready.lock().unwrap_or_else(|e| e.into_inner());
        let (ready, _) = self
            .state
            .changed
            .wait_timeout_while(ready, timeout, |ready| !*ready)
            .unwrap_or_else(|e| e.into_inner());
        *ready
    }

    /// Runs `f` once it is ready (at once if it is; else on the worker's
    /// thread): wake the UI with it.
    pub fn on_ready(&self, f: impl FnOnce() + Send + 'static) {
        {
            let mut callbacks = self
                .state
                .callbacks
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if !self.is_ready() {
                callbacks.push(Box::new(f));
                return;
            }
        }
        f();
    }
}

impl Drop for PreparedRevert {
    /// Cancels: what only it held is dropped (a worker still making it
    /// skips it).
    fn drop(&mut self) {
        let mut list = prepared_list();
        for (id, vv) in &self.keys {
            if let Some(p) = list.iter_mut().find(|p| p.layer == *id && p.version == *vv) {
                p.holders = p.holders.saturating_sub(1);
            }
        }
        list.retain(|p| p.ahead || p.holders > 0);
    }
}

/// Tests: waits until everything asked for is made.
#[doc(hidden)]
pub fn wait_for_past_layers(timeout: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if prepared_list().iter().all(|p| p.past.is_some()) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

// ---- differences ----

/// How a prim spec differs between two versions of one sublayer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrimChange {
    Added,
    Removed,
    Modified,
    /// Moved or renamed (and possibly modified: see `attrs` / `fields`).
    Moved {
        from: PrimPath,
    },
}

/// One prim spec that differs between two versions, and who changed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrimDiff {
    pub sublayer: SublayerId,
    /// Path at the newer version (the older one for `Removed`).
    pub path: PrimPath,
    pub change: PrimChange,
    /// Attributes whose opinion (value, keyframes or expression) differs.
    pub attrs: Vec<String>,
    /// Other differing fields: `type`, `specifier`, `references`.
    pub fields: Vec<&'static str>,
    /// Authors of the commits between the versions that touched this prim.
    pub authors: Vec<AuthorId>,
    /// Unix seconds of the latest such commit (0 if unknown).
    pub last_changed: i64,
}

/// Per-prim differences between two project versions, for every sublayer of the
/// current stack, strongest sublayer first, paths sorted.
pub fn diff(
    stage: &Stage,
    from: &ProjectVersion,
    to: &ProjectVersion,
) -> Result<Vec<PrimDiff>, SyncError> {
    let mut out = Vec::new();
    for id in stage.layer_stack() {
        let live = stage.sublayer(id).expect("in stack");
        let (vf, vt) = (from.get(id), to.get(id));
        if vf == vt {
            continue;
        }
        let a = layer_at(live, &vf)?;
        let b = layer_at(live, &vt)?;
        let touched = node_authors(live.doc(), &vf, &vt);
        out.extend(diff_layers(id, a.get(), b.get(), &touched));
    }
    Ok(out)
}

#[derive(Default)]
struct Touch {
    authors: BTreeSet<AuthorId>,
    last: i64,
}

/// Differences of one sublayer between versions `a` (older) and `b`, matching
/// prims by tree node ([`Matching`]), never by path.
fn diff_layers(
    id: &SublayerId,
    a: &Sublayer,
    b: &Sublayer,
    touched: &FxHashMap<TreeID, Touch>,
) -> Vec<PrimDiff> {
    let (old, new) = (NodeIndex::new(a), NodeIndex::new(b));
    let m = Matching::new(&old, &new);
    let mut out = Vec::new();
    for (node, n) in new.iter() {
        let (change, before) = match m.old_of(node) {
            Some(o) => {
                let was = old.get(o).expect("matched");
                let change = if m.moved(&old, &new, node) {
                    PrimChange::Moved {
                        from: was.path.clone(),
                    }
                } else {
                    PrimChange::Modified
                };
                (change, Some((o, was.spec)))
            }
            None => (PrimChange::Added, None),
        };
        let (attrs, fields) = match before {
            Some((_, spec)) => spec_diff(spec, n.spec),
            None => (listed(n.spec.attrs.keys()), Vec::new()),
        };
        if change == PrimChange::Modified && attrs.is_empty() && fields.is_empty() {
            continue;
        }
        let (authors, last_changed) = who(touched, [before.map(|(o, _)| o), Some(node)]);
        out.push(PrimDiff {
            sublayer: id.clone(),
            path: n.path.clone(),
            change,
            attrs,
            fields,
            authors,
            last_changed,
        });
    }
    for (node, was) in old.iter() {
        if m.new_of(node).is_some() {
            continue;
        }
        let (authors, last_changed) = who(touched, [Some(node), None]);
        out.push(PrimDiff {
            sublayer: id.clone(),
            path: was.path.clone(),
            change: PrimChange::Removed,
            attrs: listed(was.spec.attrs.keys()),
            fields: Vec::new(),
            authors,
            last_changed,
        });
    }
    // By path; where a removed prim's path is now another prim's, that one first.
    let removed = |d: &PrimDiff| d.change == PrimChange::Removed;
    out.cold_sort_by(|x, y| x.path.cmp(&y.path).then(removed(x).cmp(&removed(y))));
    out
}

/// Attribute names a diff reports: the layer's AE id is bookkeeping the model
/// writes on its own, not an edit anyone made.
fn listed<'a>(names: impl Iterator<Item = &'a AttrName>) -> Vec<String> {
    names
        .filter(|n| **n != AE_ID)
        .map(|n| n.to_string())
        .collect()
}

fn spec_diff(a: &PrimSpec, b: &PrimSpec) -> (Vec<String>, Vec<&'static str>) {
    let names: BTreeSet<&AttrName> = a.attrs.keys().chain(b.attrs.keys()).collect();
    let attrs = listed(
        names
            .into_iter()
            .filter(|n| a.attrs.get(n) != b.attrs.get(n)),
    );
    let mut fields = Vec::new();
    if a.prim_type != b.prim_type {
        fields.push("type");
    }
    if a.specifier != b.specifier {
        fields.push("specifier");
    }
    if a.references != b.references {
        fields.push("references");
    }
    (attrs, fields)
}

fn who(touched: &FxHashMap<TreeID, Touch>, nodes: [Option<TreeID>; 2]) -> (Vec<AuthorId>, i64) {
    let mut authors = BTreeSet::new();
    let mut last = 0;
    for n in nodes.into_iter().flatten() {
        if let Some(t) = touched.get(&n) {
            authors.extend(t.authors.iter().cloned());
            last = last.max(t.last);
        }
    }
    (authors.into_iter().collect(), last)
}

/// For every tree node (prim spec) touched by ops between `a` and `b` (either
/// direction): the commit authors (`{"author", "label"}` messages written by
/// `Stage::transact`) and the latest commit time.
fn node_authors(doc: &LoroDoc, a: &VersionVector, b: &VersionVector) -> FxHashMap<TreeID, Touch> {
    let mut out: FxHashMap<TreeID, Touch> = FxHashMap::default();
    let mut walker = Walker::live_only(doc);
    let spans: Vec<_> = b.sub_iter(a).chain(a.sub_iter(b)).collect();
    for span in spans {
        walker.walk(span, |op| {
            let t = out.entry(op.target.node()).or_default();
            if let Some(a) = op.author {
                t.authors.insert(a.clone());
            }
            t.last = t.last.max(op.timestamp);
        });
    }
    out
}

// ---- rollback ----

/// What [`revert`] restores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RevertScope {
    /// Every sublayer of the current stack.
    Project,
    /// One sublayer.
    Sublayer(SublayerId),
    /// One prim and its descendants, in every sublayer: the prim at this path
    /// now (in this client's mirror), wherever it was then; if there is none,
    /// or it did not exist then, what was at this path then.
    Prim(PrimPath),
}

/// Put (part of) the project back the way it was at `to`, as one new undoable
/// step by `author`: history is never rewritten, collaborators receive the
/// rollback like any other edit, and undo takes it back.
///
/// Prims are matched by tree node, not by path (`crate::identity`). Prims that
/// did not exist then are deleted, prims that existed are restored with their
/// whole subtree, and differing types, specifiers, references and attribute
/// opinions are set back. A prim that was moved or renamed since is deleted and
/// restored where it was. If a remaining sibling already has a restored prim's
/// name, the restored prim gets its collision suffix, `<name>_<peer>_<counter>`
/// (the name a mirror rebuild shows it under), which keeps it the same prim for
/// later differences and rollbacks. `RevertScope::Prim` names the prim at that
/// path now, followed to wherever it was at `to`; if there is none, or it did
/// not exist then, whatever was at that path then. Not restored: sibling order
/// of prims that exist in both versions, and sublayers no longer in the stack.
/// A sublayer that did not exist at `to` is emptied.
///
/// `RevertScope::Prim` and moved prims: a prim of the scope that was moved
/// out of it since (`/A/p` moved to `/C/p`) is deleted where it is now and
/// restored where it was, and its whole current subtree goes with the
/// delete. Children created under it since, which now live outside the scope
/// (`/C/p/new`), are deleted and not restored (they did not exist at `to`);
/// undo brings them back. For the whole project that is the version as it
/// was; for one prim it touches more than the path suggests. A prim whose
/// parent is gone and outside the scope, with no prim at the parent's old
/// path either, cannot be restored: [`SyncError::RevertParentGone`] names
/// the top-most missing ancestor to roll back first, and nothing changes.
pub fn revert(
    stage: &mut Stage,
    author: &AuthorId,
    label: &str,
    to: &ProjectVersion,
    scope: &RevertScope,
) -> Result<StageEvent, SyncError> {
    let plan = revert_edits(stage, to, scope)?;
    // Like undo, a rollback restores locked layers too.
    let (_, event) = stage.transact(author, label, |tx| {
        tx.allow_locked(|tx| plan.apply(tx))?;
        Ok::<_, SyncError>(())
    })?;
    Ok(event)
}

/// The edits [`revert`] applies (also used by the `version.revert` command).
pub(crate) fn revert_edits(
    stage: &Stage,
    to: &ProjectVersion,
    scope: &RevertScope,
) -> Result<RevertPlan, SyncError> {
    let mut steps = Vec::new();
    for id in stage.layer_stack() {
        if matches!(scope, RevertScope::Sublayer(s) if s != id) {
            continue;
        }
        let live = stage.sublayer(id).expect("in stack");
        let past = layer_at(live, &to.get(id))?;
        for step in revert_steps(live, past.get(), scope) {
            if let Step::Restore {
                parent: Parent::Gone { path, parent },
                ..
            } = &step
            {
                return Err(SyncError::RevertParentGone {
                    sublayer: id.clone(),
                    path: path.clone(),
                    revert: top_missing(live, parent),
                });
            }
            steps.push((id.clone(), step));
        }
    }
    Ok(RevertPlan(steps))
}

/// The edits of a rollback, by tree node. Each becomes an [`Op`] only right
/// before it is applied, with the paths of the mirror at that moment.
pub(crate) struct RevertPlan(Vec<(SublayerId, Step)>);

impl RevertPlan {
    /// Apply every edit; returns the ops applied, in order.
    pub(crate) fn apply(self, tx: &mut Transaction<'_>) -> Result<Vec<Edit>, ModelError> {
        tx.restoring(|tx| {
            let mut applied = Vec::new();
            for (layer, step) in self.0 {
                let live = tx
                    .stage()
                    .sublayer(&layer)
                    .ok_or_else(|| ModelError::UnknownSublayer(layer.clone()))?;
                if let Some(op) = step.op(&layer, live)? {
                    applied.push(Edit::new(layer.clone(), op.clone()));
                    tx.apply_to(&layer, op)?;
                }
            }
            Ok(applied)
        })
    }
}

enum Step {
    Delete(TreeID),
    /// Re-create a prim of the old version (named `tree.name`) under `parent`.
    Restore {
        parent: Parent,
        tree: PrimTree,
        index: Option<usize>,
    },
    Set(TreeID, Field),
}

enum Parent {
    Top,
    Node(TreeID),
    /// The old parent (at old path `parent`) is gone, is not restored
    /// (outside the scope) and no prim has its old path: the prim (old path
    /// `path`) cannot be restored ([`SyncError::RevertParentGone`], found
    /// before anything is applied).
    Gone {
        path: PrimPath,
        parent: PrimPath,
    },
}

enum Field {
    Specifier(Specifier),
    Type(Option<PrimType>),
    References(Vec<Reference>),
    Attr(String, Option<AttrSpec>),
}

impl Step {
    fn op(self, layer: &SublayerId, live: &Sublayer) -> Result<Option<Op>, ModelError> {
        let path = |n: TreeID| live.node_path(n).cloned();
        Ok(match self {
            Step::Delete(n) => path(n).map(|path| Op::DeletePrim { path }),
            Step::Set(n, field) => path(n).map(|path| field.op(path)),
            Step::Restore {
                parent,
                tree,
                index,
            } => {
                let missing = |path: PrimPath| ModelError::PrimNotFound {
                    sublayer: layer.clone(),
                    path,
                };
                let at = match parent {
                    Parent::Top => PrimPath::root(),
                    Parent::Node(n) => path(n).ok_or_else(|| missing(PrimPath::root()))?,
                    Parent::Gone { parent, .. } => return Err(missing(parent)),
                };
                // The name was chosen free of every remaining sibling's raw
                // name; a mirror name can still take it only by an unlikely
                // literal match with a collision suffix.
                let name = &tree.name;
                let mut path = at.child(name)?;
                let mut n = 2;
                while live.has_spec(&path) {
                    path = at.child(&format!("{name}_{n}"))?;
                    n += 1;
                }
                Some(Op::RestorePrim { path, tree, index })
            }
        })
    }
}

impl Field {
    fn op(self, path: PrimPath) -> Op {
        match self {
            Field::Specifier(specifier) => Op::SetSpecifier { path, specifier },
            Field::Type(prim_type) => Op::SetPrimType { path, prim_type },
            Field::References(references) => Op::SetReferences { path, references },
            Field::Attr(attr, spec) => Op::SetAttr { path, attr, spec },
        }
    }
}

/// Edits that turn `live` into `past` within `scope`.
///
/// The scope is decided by node too. A prim is in it if its node at either
/// version is: now, the subtree at the scope's path; then, the subtree of the
/// counterpart of the prim now at that path, or, if that prim has none, the
/// subtree at that path in the past version. So a prim moved into or out of the
/// scope is both deleted and restored, never only one of the two. A prim that
/// existed then and has to be deleted with an ancestor is restored where it was,
/// and a live prim whose past node is restored with an ancestor is deleted, so
/// nothing is lost or doubled.
fn revert_steps(live: &Sublayer, past: &Sublayer, scope: &RevertScope) -> Vec<Step> {
    let (now, then) = (NodeIndex::new(live), NodeIndex::new(past));
    let m = Matching::new(&then, &now);
    let root = match scope {
        RevertScope::Prim(path) => Some(path),
        // Other sublayers are skipped by the caller.
        RevertScope::Project | RevertScope::Sublayer(_) => None,
    };
    let anchor = root.and_then(|r| live.node_id(r)).and_then(|l| m.old_of(l));
    let now_in = |l: TreeID| root.is_none_or(|r| r.is_prefix_of(now.get(l).expect("listed").path));
    let then_in = |q: TreeID| match (root, anchor) {
        (None, _) => true,
        (Some(_), Some(a)) => then.is_within(q, a),
        (Some(r), None) => r.is_prefix_of(then.get(q).expect("listed").path),
    };
    let live_in_scope = |l: TreeID| now_in(l) || m.old_of(l).is_some_and(then_in);
    let past_in_scope = |q: TreeID| then_in(q) || m.new_of(q).is_some_and(now_in);
    let (live_order, past_order) = (now.pre_order(), then.pre_order());

    // Live prims to delete because their past node is restored with an
    // ancestor (they were moved out of it since); found below, then planned
    // again.
    let mut forced: FxHashSet<TreeID> = FxHashSet::default();
    loop {
        let mut steps = Vec::new();

        // Delete what did not exist then, or was elsewhere (top-most only: the
        // subtree goes with it). `gone`: deleted, explicitly or with an ancestor.
        let mut gone: FxHashSet<TreeID> = FxHashSet::default();
        for &node in &live_order {
            let n = now.get(node).expect("listed");
            if n.parent.is_some_and(|p| gone.contains(&p)) {
                gone.insert(node);
            } else if forced.contains(&node)
                || (live_in_scope(node) && (m.old_of(node).is_none() || m.moved(&then, &now, node)))
            {
                steps.push(Step::Delete(node));
                gone.insert(node);
            }
        }

        // Restore what existed then and is gone or elsewhere now (top-most
        // only, with its whole subtree), parents first and siblings in order,
        // under the parent's node at its current path, at its old position.
        let mut restored: FxHashSet<TreeID> = FxHashSet::default();
        let mut taken: FxHashMap<Option<TreeID>, FxHashSet<String>> = FxHashMap::default();
        let mut replan = false;
        for &node in &past_order {
            let n = then.get(node).expect("listed");
            let remains = m.new_of(node).filter(|l| !gone.contains(l));
            if n.parent.is_some_and(|p| restored.contains(&p)) {
                restored.insert(node);
                if let Some(l) = remains {
                    replan |= forced.insert(l);
                }
                continue;
            }
            let stays = remains.is_some_and(|l| !m.moved(&then, &now, l));
            let deleted = m.new_of(node).is_some_and(|l| gone.contains(&l));
            if stays || !(deleted || past_in_scope(node)) {
                continue;
            }
            // The parent's live node (`Some(None)`: top level), if it remains;
            // else, the parent being gone and outside the scope, the prim now
            // at the parent's old path.
            let old_parent = n.path.parent().unwrap_or_else(PrimPath::root);
            let live_parent = match n.parent {
                None => Some(None),
                Some(p) => m.new_of(p).filter(|l| !gone.contains(l)).map(Some),
            }
            .or_else(|| {
                let l = live.node_id(&old_parent)?;
                (now.contains(l) && !gone.contains(&l)).then_some(Some(l))
            });
            let (parent, name) = match live_parent {
                Some(key) => {
                    let names = taken.entry(key).or_insert_with(|| {
                        now.children(key)
                            .iter()
                            .filter(|c| !gone.contains(*c))
                            .filter_map(|c| now.get(*c))
                            .map(|c| c.name.to_owned())
                            .collect()
                    });
                    let name = restore_name(n.name, node, names);
                    (key.map_or(Parent::Top, Parent::Node), name)
                }
                None => (
                    Parent::Gone {
                        path: n.path.clone(),
                        parent: old_parent,
                    },
                    n.name.to_owned(),
                ),
            };
            steps.push(Step::Restore {
                parent,
                tree: restore_tree(&then, node, name),
                index: Some(n.index),
            });
            restored.insert(node);
        }
        if replan {
            continue;
        }

        // Set back what differs on prims that stay.
        for &node in &live_order {
            if gone.contains(&node) || !live_in_scope(node) {
                continue;
            }
            let Some(was) = m.old_of(node).and_then(|o| then.get(o)) else {
                continue;
            };
            let (now, then) = (now.get(node).expect("listed").spec, was.spec);
            if now.specifier != then.specifier {
                steps.push(Step::Set(node, Field::Specifier(then.specifier)));
            }
            if now.prim_type != then.prim_type {
                steps.push(Step::Set(node, Field::Type(then.prim_type.clone())));
            }
            if now.references != then.references {
                steps.push(Step::Set(node, Field::References(then.references.clone())));
            }
            let names: BTreeSet<&AttrName> = now.attrs.keys().chain(then.attrs.keys()).collect();
            for name in names {
                let old = then.attrs.get(name);
                if now.attrs.get(name) != old {
                    steps.push(Step::Set(node, Field::Attr(name.to_string(), old.cloned())));
                }
            }
        }
        return steps;
    }
}

/// The top-most ancestor-or-self of `path` (a path at the old version) with no
/// prim at its path in `live` now: what to roll back first so that a prim
/// under `path` has somewhere to go.
fn top_missing(live: &Sublayer, path: &PrimPath) -> PrimPath {
    let mut top = path.clone();
    while let Some(up) = top.parent() {
        if up.is_root() || live.node_id(&up).is_some() {
            break;
        }
        top = up;
    }
    top
}

/// The name a restored prim (old node `id`, raw name `name`) gets among
/// siblings named `taken`: its raw name, or, if a sibling has that, the name
/// with its own collision suffix. That is the name a mirror rebuild shows it
/// under, and it ties the new node to the old one (`crate::identity`, rule (a)).
/// The result is added to `taken`.
pub(crate) fn restore_name(name: &str, id: TreeID, taken: &mut FxHashSet<String>) -> String {
    let mut out = name.to_owned();
    if taken.contains(&out) {
        // Only a literal name can already be the suffixed one.
        let base = suffixed(name, id);
        out = base.clone();
        let mut n = 2;
        while taken.contains(&out) {
            out = format!("{base}_{n}");
            n += 1;
        }
    }
    taken.insert(out.clone());
    out
}

/// The subtree of `node`, named `name`, as it is re-created: children keep
/// their raw names ([`restore_name`] among themselves).
fn restore_tree(index: &NodeIndex<'_>, node: TreeID, name: String) -> PrimTree {
    let mut names = FxHashSet::default();
    PrimTree {
        name,
        spec: index.get(node).expect("listed").spec.clone(),
        children: index
            .children(Some(node))
            .iter()
            .map(|c| {
                let name = restore_name(index.get(*c).expect("listed").name, *c, &mut names);
                restore_tree(index, *c, name)
            })
            .collect(),
    }
}

/// [`History::is_deleted_branch`] on a history document as it is synced
/// (the hub keeps `@history` as a plain document, [`crate::MemDocs`]).
pub(crate) fn deleted_branch(history: &LoroDoc, id: &BranchId) -> bool {
    let map = history.get_map(BRANCHES);
    map.get(id.as_str()).is_none() && map.get_last_editor(id.as_str()).is_some()
}

/// How a project's sublayers are stacked and its paths mapped, as someone
/// sharing it published it ([`History::layout`], spec 2.5): `project.json`
/// holds them, which a hub does not have, so someone joining through one
/// starts from this.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// Sublayer IDs, strongest first.
    pub layer_stack: Vec<SublayerId>,
    pub path_mappings: Vec<bae_model::PathMapping>,
}

/// Where someone put a sublayer they made while the project was shared
/// ([`History::place`], spec 2.5): the stack order is not synced, so the
/// others put it by this ([`crate::add_arriving_sublayers`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// The sublayer right above it in its creator's stack; `None`: it was
    /// at the top.
    pub above: Option<SublayerId>,
    /// The sublayer right below it; `None`: it was at the bottom.
    pub below: Option<SublayerId>,
    /// One more than every placement its creator had seen when it was
    /// recorded (a Lamport clock): a sublayer placed knowing of another
    /// numbers after it. With the ID, it orders sublayers placed at the same
    /// spot at the same time.
    pub seq: u64,
}

/// [`Placement`]s by sublayer ([`History::placements`]).
pub type Placements = BTreeMap<SublayerId, Placement>;

impl Placement {
    /// Stored as a JSON object (one value: a sublayer's place is written
    /// whole, last writer wins).
    fn json(&self) -> String {
        let mut o = serde_json::Map::new();
        if let Some(above) = &self.above {
            o.insert("above".into(), above.as_str().into());
        }
        if let Some(below) = &self.below {
            o.insert("below".into(), below.as_str().into());
        }
        o.insert("seq".into(), self.seq.into());
        serde_json::Value::Object(o).to_string()
    }

    fn parse(json: &str) -> Option<Placement> {
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let id = |k: &str| v.get(k)?.as_str().and_then(|s| SublayerId::new(s).ok());
        Some(Placement {
            above: id("above"),
            below: id("below"),
            seq: v.get("seq")?.as_u64()?,
        })
    }
}

// ---- syncing the history document ----

/// The stage's sublayers plus the history document, as one [`DocSet`] for a
/// [`crate::SyncSession`]; with [`ProjectDocs::with_lines`], every branch too.
#[derive(Debug)]
pub struct ProjectDocs<'a> {
    pub stage: &'a mut Stage,
    pub history: &'a mut History,
    /// The line in `stage` and the idle ones.
    lines: Option<(&'a Line, &'a mut Lines)>,
}

/// Where a document is.
enum Route<'k> {
    History,
    /// A sublayer of the stage.
    Stage(&'k SublayerId),
    Idle(Line, &'k SublayerId),
    /// Another line's, without [`Lines`].
    Elsewhere,
}

impl<'a> ProjectDocs<'a> {
    /// The main line's stage and the history (no branches).
    pub fn new(stage: &'a mut Stage, history: &'a mut History) -> Self {
        ProjectDocs {
            stage,
            history,
            lines: None,
        }
    }

    /// `stage` holds the documents of `line`; `lines` the other lines'.
    pub fn with_lines(
        stage: &'a mut Stage,
        history: &'a mut History,
        line: &'a Line,
        lines: &'a mut Lines,
    ) -> Self {
        ProjectDocs {
            stage,
            history,
            lines: Some((line, lines)),
        }
    }

    fn active(&self) -> &Line {
        self.lines.as_ref().map_or(&Line::Main, |(l, _)| l)
    }

    fn route<'k>(&self, doc: &'k DocKey) -> Route<'k> {
        match doc.line_sublayer() {
            None => Route::History,
            Some((line, id)) if line == *self.active() => Route::Stage(id),
            Some((line, id)) if self.lines.is_some() => Route::Idle(line, id),
            Some(_) => Route::Elsewhere,
        }
    }

    fn lines(&self) -> &Lines {
        self.lines.as_ref().map(|(_, l)| &**l).expect("routed idle")
    }

    fn lines_mut(&mut self) -> &mut Lines {
        self.lines
            .as_mut()
            .map(|(_, l)| &mut **l)
            .expect("routed idle")
    }

    fn layer(&self, doc: &DocKey, id: &SublayerId) -> Result<&Sublayer, SyncError> {
        self.stage
            .sublayer(id)
            .ok_or_else(|| SyncError::InvalidDocKey(doc.to_string()))
    }
}

impl DocSet for ProjectDocs<'_> {
    fn retired(&self, doc: &DocKey) -> bool {
        matches!(doc.line_sublayer(), Some((Line::Branch(id), _)) if self.history.is_deleted_branch(&id))
    }

    fn doc_keys(&self) -> Vec<DocKey> {
        let active = self.active();
        let mut keys: Vec<DocKey> = self
            .stage
            .layer_stack()
            .iter()
            .map(|id| DocKey::in_line(active, id))
            .collect();
        if let Some((_, lines)) = &self.lines {
            keys.extend(lines.keys().map(|(line, id)| DocKey::in_line(line, &id)));
        }
        keys.push(DocKey::History);
        keys
    }

    fn version(&self, doc: &DocKey) -> Option<VersionVector> {
        match self.route(doc) {
            Route::History => Some(self.history.version()),
            Route::Stage(id) => Some(self.stage.sublayer(id)?.version()),
            Route::Idle(line, id) => self.lines().version(&line, id),
            Route::Elsewhere => None,
        }
    }

    fn export_updates(&self, doc: &DocKey, since: &VersionVector) -> Result<Vec<u8>, SyncError> {
        match self.route(doc) {
            Route::History => self.history.export_updates(since),
            Route::Stage(id) => Ok(self.layer(doc, id)?.export_updates(since)?),
            Route::Idle(line, id) => self.lines().export(&line, id, ExportMode::updates(since)),
            Route::Elsewhere => Err(SyncError::InvalidDocKey(doc.to_string())),
        }
    }

    fn export_snapshot(&self, doc: &DocKey) -> Result<Vec<u8>, SyncError> {
        match self.route(doc) {
            Route::History => self.history.export_snapshot(),
            Route::Stage(id) => Ok(self.layer(doc, id)?.export_snapshot()?),
            Route::Idle(line, id) => self.lines().export(&line, id, ExportMode::Snapshot),
            Route::Elsewhere => Err(SyncError::InvalidDocKey(doc.to_string())),
        }
    }

    fn document(&self, doc: &DocKey) -> Option<LoroDoc> {
        match self.route(doc) {
            Route::History => Some(self.history.doc.clone()),
            Route::Stage(id) => Some(self.stage.sublayer(id)?.doc().clone()),
            Route::Idle(line, id) => self.lines().document(&line, id).cloned(),
            Route::Elsewhere => None,
        }
    }

    fn import(&mut self, doc: &DocKey, data: &[u8]) -> Result<Imported, SyncError> {
        match self.route(doc) {
            Route::History => {
                self.history.import(data)?;
                Ok(Imported::Done(None))
            }
            Route::Stage(id) if self.stage.sublayer(id).is_some() => {
                Ok(Imported::Done(Some(self.stage.import_updates(id, data)?)))
            }
            Route::Idle(line, id) => self.lines_mut().import(&line, id, &[data.to_vec()]),
            Route::Stage(_) | Route::Elsewhere => Ok(Imported::UnknownDoc),
        }
    }

    fn import_batch(
        &mut self,
        doc: &DocKey,
        batch: &[(VersionVector, Vec<u8>)],
    ) -> Result<Imported, SyncError> {
        let blobs: Vec<Vec<u8>> = batch.iter().map(|(_, d)| d.clone()).collect();
        match self.route(doc) {
            Route::History => {
                self.history.doc.import_batch(&blobs)?;
                Ok(Imported::Done(None::<StageEvent>))
            }
            Route::Stage(id) if self.stage.sublayer(id).is_some() => Ok(Imported::Done(Some(
                self.stage.import_updates_batch(id, &blobs)?,
            ))),
            Route::Idle(line, id) => self.lines_mut().import(&line, id, &blobs),
            Route::Stage(_) | Route::Elsewhere => Ok(Imported::UnknownDoc),
        }
    }
}

#[cfg(test)]
mod prepared_tests {
    use super::*;
    use bae_model::{Op, PrimType, Specifier, Value};

    fn p(s: &str) -> PrimPath {
        PrimPath::new(s).unwrap()
    }

    fn edit(stage: &mut Stage, op: Op) {
        let who = AuthorId::new("user:alice").unwrap();
        stage
            .transact(&who, "edit", |tx| tx.apply(op).map(|_| ()))
            .unwrap();
    }

    fn layer(path: &str) -> Op {
        Op::CreatePrim {
            path: p(path),
            specifier: Specifier::Def,
            prim_type: Some(PrimType::new("Layer")),
            index: None,
        }
    }

    fn opacity(path: &str, v: f64) -> Op {
        Op::SetValue {
            path: p(path),
            attr: "opacity".into(),
            value: Some(Value::Float(v)),
        }
    }

    /// A rollback prepared on another thread (`prepare_revert`): applied
    /// once ready with nothing replayed on the caller's thread, to the
    /// project as it is then; dropping the handle cancels it.
    #[test]
    fn a_prepared_revert_replays_nothing_and_keeps_later_edits() {
        let root = SublayerId::root();
        let mut stage = Stage::from_sublayers(vec![Sublayer::new(root.clone())]).unwrap();
        for path in ["/comps", "/comps/main", "/comps/main/layers"] {
            edit(&mut stage, layer(path));
        }
        for i in 0..10 {
            edit(&mut stage, layer(&format!("/comps/main/layers/l{i}")));
            edit(
                &mut stage,
                opacity(&format!("/comps/main/layers/l{i}"), 50.0),
            );
        }
        let version = ProjectVersion::current(&stage);
        for i in 0..10 {
            edit(
                &mut stage,
                opacity(&format!("/comps/main/layers/l{i}"), 90.0),
            );
        }
        let pending = prepare_revert(&stage, &version);
        // Edited while it is being made.
        edit(&mut stage, layer("/comps/main/layers/new"));
        assert!(pending.wait(std::time::Duration::from_secs(30)));
        let before = replays_on_this_thread();
        let who = AuthorId::new("user:bob").unwrap();
        let event = revert(
            &mut stage,
            &who,
            "back",
            pending.version(),
            &RevertScope::Prim(p("/comps/main/layers/l2")),
        )
        .unwrap();
        assert!(!event.is_empty());
        assert_eq!(
            replays_on_this_thread(),
            before,
            "replayed on the caller's thread"
        );
        let value = |s: &Stage, path: &str| s.prim(&p(path)).unwrap().value("opacity").cloned();
        assert_eq!(
            value(&stage, "/comps/main/layers/l2"),
            Some(Value::Float(50.0))
        );
        assert_eq!(
            value(&stage, "/comps/main/layers/l3"),
            Some(Value::Float(90.0))
        );
        assert!(stage.prim(&p("/comps/main/layers/new")).is_some());
        // The whole project too, with the same prepared version.
        revert(
            &mut stage,
            &who,
            "back",
            pending.version(),
            &RevertScope::Project,
        )
        .unwrap();
        assert_eq!(replays_on_this_thread(), before);
        assert!(stage.prim(&p("/comps/main/layers/new")).is_none());
        drop(pending);
        assert!(
            prepared(&root, version.sublayers.get(&root).unwrap()).is_none(),
            "cancelled"
        );
    }

    /// A named version made ahead on another thread: restoring a layer to
    /// it replays nothing on the caller's thread (the app's), and restores
    /// the same as replaying there (#1248).
    #[test]
    fn restoring_a_layer_to_a_version_made_ahead_replays_nothing() {
        let root = SublayerId::root();
        let mut stage = Stage::from_sublayers(vec![Sublayer::new(root.clone())]).unwrap();
        for path in ["/comps", "/comps/main", "/comps/main/layers"] {
            edit(&mut stage, layer(path));
        }
        for i in 0..20 {
            edit(&mut stage, layer(&format!("/comps/main/layers/l{i}")));
            edit(
                &mut stage,
                opacity(&format!("/comps/main/layers/l{i}"), 50.0),
            );
        }
        let version = ProjectVersion::current(&stage);
        // Edited since: changed, and one deleted.
        for i in 0..20 {
            edit(
                &mut stage,
                opacity(&format!("/comps/main/layers/l{i}"), 90.0),
            );
        }
        edit(
            &mut stage,
            Op::DeletePrim {
                path: p("/comps/main/layers/l3"),
            },
        );
        let who = AuthorId::new("user:bob").unwrap();
        let back = |stage: &mut Stage| {
            revert(
                stage,
                &who,
                "restore layer",
                &version,
                &RevertScope::Prim(p("/comps/main/layers/l3")),
            )
            .unwrap()
        };

        // Without it made ahead: replayed here.
        let mut replayed = Stage::from_sublayers(vec![
            Sublayer::from_snapshot(
                root.clone(),
                &stage.sublayer(&root).unwrap().export_snapshot().unwrap(),
            )
            .unwrap(),
        ])
        .unwrap();
        REPLAYED.with(|n| n.set(0));
        back(&mut replayed);
        assert_eq!(REPLAYED.with(std::cell::Cell::get), 1);

        prepare_past_layers(&stage, std::slice::from_ref(&version));
        assert!(wait_for_past_layers(std::time::Duration::from_secs(30)));
        REPLAYED.with(|n| n.set(0));
        assert!(!back(&mut stage).is_empty());
        assert_eq!(
            REPLAYED.with(std::cell::Cell::get),
            0,
            "replayed on the caller's thread"
        );
        let restored = stage.prim(&p("/comps/main/layers/l3")).expect("restored");
        assert_eq!(restored.value("opacity"), Some(&Value::Float(50.0)));
        // Only that layer: the others keep their edits.
        assert_eq!(
            stage
                .prim(&p("/comps/main/layers/l4"))
                .unwrap()
                .value("opacity"),
            Some(&Value::Float(90.0))
        );
        assert_eq!(
            bae_model::export_flattened_json(&stage),
            bae_model::export_flattened_json(&replayed)
        );
    }
}
