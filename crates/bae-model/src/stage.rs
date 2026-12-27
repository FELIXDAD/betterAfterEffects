//! The stage: sublayers composed by strength, transactions, undo and events.

use std::any::{Any, TypeId};
use std::collections::VecDeque;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::compose::PrimView;
use crate::error::{ModelError, Result};
use crate::event::{Change, EditNote, EventOrigin, StageEvent};
use crate::ids::{AuthorId, SublayerId};
use crate::kept::{Ids, Kept};
use crate::op::{Edit, Op};
use crate::path::PrimPath;
use crate::prim::{PrimSpec, PrimType, Specifier};
use crate::proposal_meta;
use crate::sublayer::{Revert, Sublayer};
use crate::value::Value;

/// Default maximum of undo steps kept per author ([`Stage::set_undo_limit`]).
pub const DEFAULT_UNDO_LIMIT: usize = 1000;

/// The switches of a locked layer that still change (AE 26.2.1: those that say
/// how it is drawn; not collapse, adjustment, 3D and what makes the layer).
pub fn editable_on_locked_layer(attr: &str) -> bool {
    matches!(
        attr,
        "locked"
            | "enabled"
            | "audio_enabled"
            | "solo"
            | "shy"
            | "label"
            | "quality"
            | "sampling"
            | "effects_enabled"
            | "motion_blur"
            | "frame_blending"
    )
}

/// Sublayer IDs that differ only in case or Unicode normalization form map to
/// the same files on macOS/Windows ([`SublayerId::file_key`]).
fn same_file_name(a: &SublayerId, b: &SublayerId) -> bool {
    a.same_file_as(b)
}

/// Handle returned by [`Stage::subscribe`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SubscriptionId(u64);

// `Sync` so that `&Stage` can be shared across threads for parallel evaluation
// (bae-anim / bae-render); callbacks are only ever called through `&mut Stage`.
type Subscriber = Box<dyn FnMut(&StageEvent) + Send + Sync>;

#[derive(Debug)]
struct UndoEntry {
    label: String,
    /// Edits that revert the step, in the order they must be applied.
    edits: Vec<(SublayerId, Revert)>,
    /// The group of the transactions that made it ([`Transaction::join_undo_group`]).
    group: Option<UndoGroup>,
    /// It changed nothing in the project ([`Stage::push_own_step`]).
    own: Option<OwnStep>,
}

/// What a program changed that is not in the project but is undone among the steps that are: the
/// selection in a photo document. It is the author's alone: not saved, not sent to anybody. It is
/// dropped when no undo or redo leads to it any more.
#[derive(Clone)]
pub struct OwnStep(pub std::sync::Arc<dyn std::any::Any + Send + Sync>);

impl std::fmt::Debug for OwnStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OwnStep")
    }
}

/// Joins transactions into one undo step: a transaction in a group is merged
/// into its author's last step when that step is of the same group and nothing
/// else was done since. A script that waits for a dialog, a file picker or a
/// render between its parts is one run in several transactions, undone in one.
/// It travels in a command's parameters as a number ([`crate::UNDO_GROUP`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct UndoGroup(u64);

impl UndoGroup {
    /// A group no other has the id of.
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        UndoGroup(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for UndoGroup {
    fn default() -> Self {
        Self::new()
    }
}

/// Events and total changes kept for [`Stage::changes_since`].
const JOURNAL_EVENTS: usize = 64;
const JOURNAL_CHANGES: usize = 4096;

/// An open project: a stack of sublayers composed strongest-first.
///
/// For every prim path, each sublayer may hold a spec; for every attribute the
/// strongest sublayer with an opinion wins. A prim exists on the stage when at least
/// one sublayer has a `def` spec for it and its parent exists.
pub struct Stage {
    revision: u64,
    changes: OnceLock<VecDeque<(u64, StageEvent)>>,
    pub(crate) sublayers: FxHashMap<SublayerId, Sublayer>,
    /// Strongest first.
    pub(crate) stack: Vec<SublayerId>,
    /// Other projects that cross-project references resolve against, by the
    /// `Reference::project` key.
    pub(crate) externals: FxHashMap<String, Stage>,
    /// Same-project references `(referencing prim, target prim)`, rebuilt lazily
    /// after structural changes; used to report changes at referencing paths.
    pub(crate) ref_index: Option<Vec<(PrimPath, PrimPath)>>,
    /// Steps so far that may have changed which prims there are, what they
    /// are or their AE ids ([`changes_numbers`]).
    pub(crate) settled: u64,
    /// What the step under way changed of that.
    pub(crate) step: Vec<Change>,
    pub(crate) kept: std::sync::Mutex<Kept>,
    /// New layers get their numbers from a look at the whole project, to compare with.
    #[cfg(test)]
    pub(crate) looks_anew: bool,
    edit_target: SublayerId,
    undo: FxHashMap<AuthorId, Vec<UndoEntry>>,
    redo: FxHashMap<AuthorId, Vec<UndoEntry>>,
    /// Undo steps kept per author (AE: Preferences > General > Levels of Undo).
    undo_limit: usize,
    subscribers: Vec<(SubscriptionId, Subscriber)>,
    next_subscription: u64,
    /// A preview is shown ([`Stage::preview`]).
    previewing: bool,
    /// [`Stage::set_names_apart`].
    names_apart: bool,
    /// [`Stage::locks_lifted`].
    locks_lifted: bool,
    /// [`Stage::in_step`].
    in_step: bool,
}

impl std::fmt::Debug for Stage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stage")
            .field("stack", &self.stack)
            .field("edit_target", &self.edit_target)
            .finish_non_exhaustive()
    }
}

impl Default for Stage {
    fn default() -> Self {
        Self::new()
    }
}

static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);

impl Stage {
    /// Identifies this exact composed document state, including after project replacement. Two
    /// stages have the same only when one is a copy of the other as it is ([`Self::reading_copy`]).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Inside a step ([`Self::transact`]): what it did so far is on the stage, but not yet in its
    /// [`Self::revision`], and can still be taken back.
    pub fn in_step(&self) -> bool {
        self.in_step
    }

    /// Notes that this stage, built from the mirrors of one that was at `revision` (and with the
    /// same projects attached), is what that one was.
    pub fn is_copy_of(&mut self, revision: u64) {
        self.revision = revision;
    }

    /// Pin this composed stage, including linked projects. Call the returned
    /// reader on a worker to materialize it without serializing the project on the UI thread.
    /// The stage can be edited on while it does (not by the thread that reads).
    pub fn snapshot_reader(&self) -> Box<dyn FnOnce() -> Result<Self> + Send> {
        self.reader(true)
    }

    /// [`Stage::snapshot_reader`] for after a crash: whoever edited the stage may
    /// have stopped in the middle of it and is not waited for.
    pub fn crash_reader(&self) -> Box<dyn FnOnce() -> Result<Self> + Send> {
        self.reader(false)
    }

    fn reader(&self, aside: bool) -> Box<dyn FnOnce() -> Result<Self> + Send> {
        let layers: Vec<_> = self
            .stack
            .iter()
            .map(|id| self.sublayers[id].snapshot_reader(aside))
            .collect();
        let linked: Vec<_> = self
            .externals
            .iter()
            .map(|(k, v)| (k.clone(), v.reader(aside)))
            .collect();
        Box::new(move || {
            let mut stage = Self::from_sublayers(
                layers
                    .into_iter()
                    .map(|read| read())
                    .collect::<Result<_>>()?,
            )?;
            for (name, read) in linked {
                stage.externals.insert(name, read()?);
            }
            Ok(stage)
        })
    }

    /// Changes since a previously observed version. A new project or an older
    /// version outside the bounded journal requires rebuilding the consumer.
    /// Tracking starts on the first read, so unopened projects pay no event-copy cost.
    pub fn changes_since(&self, revision: u64) -> Option<impl Iterator<Item = &StageEvent>> {
        let entries = self.changes.get_or_init(VecDeque::new);
        let from = if revision == self.revision {
            entries.len()
        } else {
            entries
                .iter()
                .position(|(previous, _)| *previous == revision)?
        };
        Some(entries.iter().skip(from).map(|(_, event)| event))
    }

    /// Whether what was worked out at `revision` still holds: no change since
    /// then `matters` to it. Kept by this, what looks at every layer of a comp
    /// is not done again on every step of a drag.
    pub fn holds_since(&self, revision: u64, mut matters: impl FnMut(&Change) -> bool) -> bool {
        // (The journal starts here, the first time.)
        self.changes_since(revision)
            .is_some_and(|mut events| !events.any(|e| e.changes.iter().any(&mut matters)))
    }

    /// A stage with one empty `root` sublayer as the edit target.
    pub fn new() -> Self {
        Self::from_sublayers(vec![Sublayer::new(SublayerId::root())]).expect("one sublayer")
    }

    /// The project as it is now, only for reading, for another thread: the
    /// prims are shared ([`Sublayer::mirror`]), nothing is decoded, and edits
    /// here go on meanwhile.
    pub fn reading_copy(&self) -> Self {
        let layers = self.sublayers().map(|l| Sublayer::from_mirror(l.mirror()));
        let mut copy = Self::from_sublayers(layers.collect()).expect("they are a stage's");
        let attached = self.externals.iter();
        copy.externals = attached
            .map(|(key, stage)| (key.clone(), stage.reading_copy()))
            .collect();
        if !self.in_step {
            copy.is_copy_of(self.revision);
        }
        copy
    }

    /// A stage over loaded sublayers, strongest first. The weakest one becomes the
    /// edit target.
    pub fn from_sublayers(sublayers: Vec<Sublayer>) -> Result<Self> {
        let stack: Vec<SublayerId> = sublayers.iter().map(|s| s.id().clone()).collect();
        let edit_target = stack
            .last()
            .cloned()
            .ok_or(ModelError::NotInStack(SublayerId::root()))?;
        let mut map: FxHashMap<SublayerId, Sublayer> = FxHashMap::default();
        for s in sublayers {
            let id = s.id().clone();
            if let Some(existing) = map.keys().find(|k| same_file_name(k, &id)) {
                return Err(ModelError::SublayerExists(existing.clone()));
            }
            map.insert(id, s);
        }
        Ok(Stage {
            changes: OnceLock::new(),
            revision: NEXT_REVISION.fetch_add(1, Ordering::Relaxed),
            sublayers: map,
            stack,
            edit_target,
            undo: FxHashMap::default(),
            redo: FxHashMap::default(),
            undo_limit: DEFAULT_UNDO_LIMIT,
            subscribers: Vec::new(),
            next_subscription: 0,
            previewing: false,
            names_apart: false,
            locks_lifted: false,
            in_step: false,
            externals: FxHashMap::default(),
            ref_index: None,
            settled: 0,
            step: Vec::new(),
            kept: Default::default(),
            #[cfg(test)]
            looks_anew: false,
        })
    }

    /// Whether others may be making prims in the same places at the same
    /// time: new prims then get names nobody else gives ([`Stage::name_tag`]).
    pub fn set_names_apart(&mut self, apart: bool) {
        self.names_apart = apart;
    }

    /// Whether others may be writing in this project now
    /// ([`Self::set_names_apart`]). What they are writing under a prim that is
    /// deleted at that moment is gone with it.
    pub fn others_may_write(&self) -> bool {
        self.names_apart
    }

    /// What the names of new prims end in while others edit the project too
    /// ([`Stage::set_names_apart`]): of two prims of one name one is moved to
    /// another path when they meet, away from what refers to it by its path.
    /// Not what people see, that is the `name` attribute.
    pub fn name_tag(&self) -> Option<String> {
        const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        if !self.names_apart {
            return None;
        }
        let mut peer = self.sublayers.get(&self.edit_target)?.doc().peer_id();
        let digit = |_| {
            let digit = DIGITS[(peer % 36) as usize];
            peer /= 36;
            char::from(digit)
        };
        Some((0..4).map(digit).collect())
    }

    /// Undo steps kept per author (at least 1); older steps are dropped now and
    /// from then on.
    pub fn set_undo_limit(&mut self, limit: usize) {
        self.undo_limit = limit.max(1);
        for stack in self.undo.values_mut().chain(self.redo.values_mut()) {
            let extra = stack.len().saturating_sub(self.undo_limit);
            stack.drain(..extra);
        }
    }

    /// Forgets every undo and redo step (AE Edit ▸ Purge ▸ Undo); the stage
    /// itself does not change.
    pub fn clear_undo(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// Undo steps kept per author.
    pub fn undo_limit(&self) -> usize {
        self.undo_limit
    }

    // ---- layer stack ----

    /// Sublayer IDs, strongest first.
    pub fn layer_stack(&self) -> &[SublayerId] {
        &self.stack
    }

    pub fn sublayer(&self, id: &SublayerId) -> Option<&Sublayer> {
        self.sublayers.get(id)
    }

    /// Sublayers, strongest first.
    pub fn sublayers(&self) -> impl Iterator<Item = &Sublayer> {
        self.stack.iter().map(|id| &self.sublayers[id])
    }

    pub fn edit_target(&self) -> &SublayerId {
        &self.edit_target
    }

    pub fn set_edit_target(&mut self, id: &SublayerId) -> Result<()> {
        self.check_in_stack(id)?;
        self.edit_target = id.clone();
        Ok(())
    }

    /// Add an empty sublayer at `index` in the stack (0 = strongest). Refused
    /// when it would share its files with one the stage has
    /// ([`ModelError::SublayerExists`], naming that one) or when part of its ID
    /// names a device on Windows ([`ModelError::DeviceName`]); sublayers made
    /// elsewhere ([`Stage::insert_sublayer`]) are only checked for the first.
    pub fn create_sublayer(&mut self, id: SublayerId, index: usize) -> Result<StageEvent> {
        if let Some(part) = id.device_name_part() {
            return Err(ModelError::DeviceName {
                part: part.to_owned(),
                id,
            });
        }
        self.insert_sublayer(Sublayer::new(id), index)
    }

    /// The sublayer of the stage whose files `id`'s would be: `id` itself, or
    /// one whose ID differs only in case or Unicode normalization form
    /// ([`SublayerId::file_key`]).
    pub fn sublayer_sharing_files(&self, id: &SublayerId) -> Option<&SublayerId> {
        if let Some((k, _)) = self.sublayers.get_key_value(id) {
            return Some(k);
        }
        let key = id.file_key();
        self.sublayers.keys().find(|k| k.file_key() == key)
    }

    /// Add a loaded sublayer at `index` in the stack (0 = strongest).
    pub fn insert_sublayer(&mut self, sublayer: Sublayer, index: usize) -> Result<StageEvent> {
        self.end_preview();
        let id = sublayer.id().clone();
        if let Some(existing) = self.sublayer_sharing_files(&id) {
            return Err(ModelError::SublayerExists(existing.clone()));
        }
        self.sublayers.insert(id.clone(), sublayer);
        self.stack.insert(index.min(self.stack.len()), id.clone());
        Ok(self.stack_event(id))
    }

    /// Remove a sublayer from the stack. The last remaining sublayer cannot be removed.
    pub fn remove_sublayer(&mut self, id: &SublayerId) -> Result<(Sublayer, StageEvent)> {
        self.end_preview();
        self.check_in_stack(id)?;
        if self.stack.len() == 1 {
            return Err(ModelError::NotInStack(id.clone()));
        }
        self.stack.retain(|s| s != id);
        if &self.edit_target == id {
            self.edit_target = self.stack.last().expect("non-empty").clone();
        }
        let layer = self.sublayers.remove(id).expect("in stack");
        Ok((layer, self.stack_event(id.clone())))
    }

    /// Move a sublayer to `index` in the stack (0 = strongest).
    pub fn move_sublayer(&mut self, id: &SublayerId, index: usize) -> Result<StageEvent> {
        self.end_preview();
        self.check_in_stack(id)?;
        self.stack.retain(|s| s != id);
        self.stack.insert(index.min(self.stack.len()), id.clone());
        Ok(self.stack_event(id.clone()))
    }

    fn check_in_stack(&self, id: &SublayerId) -> Result<()> {
        if self.sublayers.contains_key(id) {
            Ok(())
        } else {
            Err(ModelError::UnknownSublayer(id.clone()))
        }
    }

    fn stack_event(&mut self, id: SublayerId) -> StageEvent {
        let event = StageEvent {
            origin: EventOrigin::Stack,
            author: None,
            sublayers: vec![id],
            changes: vec![Change::Resynced {
                path: PrimPath::root(),
            }],
            notes: Vec::new(),
        };
        self.publish(event)
    }

    // ---- events ----

    /// Call `f` after every committed change. Callbacks run synchronously on the
    /// thread that changed the stage; keep them cheap (queue work elsewhere).
    pub fn subscribe(
        &mut self,
        f: impl FnMut(&StageEvent) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let id = SubscriptionId(self.next_subscription);
        self.next_subscription += 1;
        self.subscribers.push((id, Box::new(f)));
        id
    }

    pub fn unsubscribe(&mut self, id: SubscriptionId) -> bool {
        let before = self.subscribers.len();
        self.subscribers.retain(|(s, _)| *s != id);
        before != self.subscribers.len()
    }

    /// Add changes seen through references, notify subscribers, return the event.
    pub(crate) fn publish(&mut self, mut event: StageEvent) -> StageEvent {
        if event.is_empty() {
            return event;
        }
        if event
            .changes
            .iter()
            .any(|c| !matches!(c, Change::AttrChanged { .. }))
        {
            self.ref_index = None;
        }
        if event.changes.iter().any(changes_numbers) {
            self.keep_up(&event.changes);
        }
        self.expand_through_references(&mut event);
        if let Some(entries) = self.changes.get_mut() {
            // Bounded by events and by changes, so a bulk import or paste is not
            // kept twice; consumers older than the journal rebuild.
            if event.changes.len() > JOURNAL_CHANGES {
                entries.clear();
            } else {
                entries.push_back((self.revision, event.clone()));
                let mut total: usize = entries.iter().map(|(_, e)| e.changes.len()).sum();
                while entries.len() > JOURNAL_EVENTS || total > JOURNAL_CHANGES {
                    let (_, dropped) = entries.pop_front().expect("over the bound");
                    total -= dropped.changes.len();
                }
            }
        }
        self.revision = NEXT_REVISION.fetch_add(1, Ordering::Relaxed);
        for (_, f) in &mut self.subscribers {
            f(&event);
        }
        event
    }

    // ---- layer lock ----

    /// The layer `path` belongs to (itself for a layer prim).
    pub fn layer_of(&self, path: &PrimPath) -> Option<PrimPath> {
        std::iter::once(path.clone())
            .chain(path.ancestors())
            .find(|p| !p.is_root() && self.prim(p).is_some_and(|v| v.is_a(&PrimType::LAYER)))
    }

    /// The layer's Lock switch is on.
    pub fn is_layer_locked(&self, layer: &PrimPath) -> bool {
        self.prim(layer)
            .and_then(|v| v.value("locked"))
            .and_then(|v| v.as_bool())
            == Some(true)
    }

    /// Inside [`Transaction::lift_locks`]: commands do not ask for locks.
    pub fn locks_lifted(&self) -> bool {
        self.locks_lifted
    }

    // ---- editing ----

    /// Run `f` as one undoable step by `author`. Edits go to the edit target unless
    /// the transaction targets another sublayer. If `f` fails, everything it applied
    /// is reverted and no event is emitted.
    pub fn transact<R, E>(
        &mut self,
        author: &AuthorId,
        label: &str,
        f: impl FnOnce(&mut Transaction<'_>) -> std::result::Result<R, E>,
    ) -> std::result::Result<(R, StageEvent), E>
    where
        E: From<ModelError>,
    {
        self.end_preview();
        self.transact_inner(author, label, None, f)
    }

    /// Shows what `f` would change without changing the project: a dialog's
    /// live preview. The documents stay as they are, so nothing of it is
    /// saved, synced to others or undone, until [`Stage::end_preview`] takes
    /// it back. Another call adds to the preview. A real step, undo, redo or
    /// import takes it back first; whoever previews shows it again.
    pub fn preview<R, E>(
        &mut self,
        author: &AuthorId,
        allow: &dyn Fn(&SublayerId) -> bool,
        f: impl FnOnce(&mut Transaction<'_>) -> std::result::Result<R, E>,
    ) -> std::result::Result<(R, StageEvent), E>
    where
        E: From<ModelError>,
    {
        if !self.previewing {
            self.previewing = true;
            for layer in self.sublayers.values_mut() {
                layer.begin_preview();
            }
        }
        self.transact_inner(author, "", Some(allow), f)
    }

    /// Whether a preview is shown.
    pub fn has_preview(&self) -> bool {
        self.previewing
    }

    /// Shows the project itself again; `None` without a preview.
    pub fn end_preview(&mut self) -> Option<StageEvent> {
        if !std::mem::take(&mut self.previewing) {
            return None;
        }
        let mut changes = Vec::new();
        let mut touched = Vec::new();
        for id in &self.stack {
            let layer = self.sublayers.get_mut(id).expect("in stack");
            let back = layer.end_preview();
            if !back.is_empty() {
                touched.push(id.clone());
                changes.extend(back);
            }
        }
        Some(self.publish(StageEvent {
            origin: EventOrigin::Preview,
            author: None,
            sublayers: touched,
            changes,
            notes: Vec::new(),
        }))
    }

    /// The project as it is now in new documents: nothing that was changed or
    /// deleted before, nor who did what when, is in them. `edit` may change
    /// each top-level prim (with everything in it) on its way. For a copy that
    /// goes to somebody else: it no longer syncs with this one.
    pub fn without_history(
        &self,
        author: &AuthorId,
        edit: &mut dyn FnMut(&mut crate::prim::PrimTree),
    ) -> Result<Self> {
        let layers = self.stack.iter().map(|id| Sublayer::new(id.clone()));
        let mut out = Stage::from_sublayers(layers.collect())?;
        for id in &self.stack {
            let layer = &self.sublayers[id];
            out.set_edit_target(id)?;
            out.transact(author, "copy", |tx| {
                for mut tree in layer.to_trees() {
                    edit(&mut tree);
                    let path = PrimPath::root().child(&tree.name)?;
                    tx.apply(Op::RestorePrim {
                        path,
                        tree,
                        index: None,
                    })?;
                }
                for (key, value) in layer.meta_with_prefix("") {
                    tx.apply(Op::SetMeta {
                        key: key.to_owned(),
                        value: Some(value.to_owned()),
                    })?;
                }
                Ok::<_, ModelError>(())
            })?;
        }
        out.set_edit_target(&self.edit_target)?;
        Ok(out)
    }

    /// [`Stage::transact`] with a write guard: every op on, new sublayer named, or
    /// edit-target switch to a sublayer for which `allow` returns false fails with
    /// [`ModelError::WriteDenied`] *before* anything is written, so a refused
    /// transaction leaves no trace in that sublayer's history. Used for agent
    /// permissions (`bae-agent`) and locked sublayers.
    pub fn transact_guarded<R, E>(
        &mut self,
        author: &AuthorId,
        label: &str,
        allow: &dyn Fn(&SublayerId) -> bool,
        f: impl FnOnce(&mut Transaction<'_>) -> std::result::Result<R, E>,
    ) -> std::result::Result<(R, StageEvent), E>
    where
        E: From<ModelError>,
    {
        self.end_preview();
        self.transact_inner(author, label, Some(allow), f)
    }

    fn transact_inner<R, E>(
        &mut self,
        author: &AuthorId,
        label: &str,
        guard: Option<&dyn Fn(&SublayerId) -> bool>,
        f: impl FnOnce(&mut Transaction<'_>) -> std::result::Result<R, E>,
    ) -> std::result::Result<(R, StageEvent), E>
    where
        E: From<ModelError>,
    {
        let target = self.edit_target.clone();
        self.in_step = true;
        let mut tx = Transaction {
            stage: self,
            target,
            takes_over: author.is_user(),
            claimed: FxHashSet::default(),
            notes: Vec::new(),
            inverse: Vec::new(),
            restored_whole: FxHashSet::default(),
            changes: Vec::new(),
            touched: Vec::new(),
            guard,
            locked_at_start: FxHashMap::default(),
            allow_locked: false,
            undo_group: None,
            undo_label: None,
            memo: FxHashMap::default(),
            restored: Vec::new(),
            restoring: false,
            existed: Vec::new(),
            next_ae_id: None,
            transfers: Default::default(),
        };
        let done = f(&mut tx).and_then(|r| {
            // The step's own work, also on a locked layer it made.
            tx.allow_locked(|tx| {
                std::mem::take(&mut tx.transfers).finish(tx)?;
                tx.number_new()
            })?;
            Ok(r)
        });
        match done {
            Ok(r) => {
                let Transaction {
                    inverse,
                    changes,
                    touched,
                    undo_group,
                    undo_label,
                    notes,
                    ..
                } = tx;
                self.in_step = false;
                if self.previewing {
                    let event = self.publish(StageEvent {
                        origin: EventOrigin::Preview,
                        author: Some(author.clone()),
                        sublayers: touched,
                        changes,
                        notes: Vec::new(),
                    });
                    return Ok((r, event));
                }
                let label = undo_label.as_deref().unwrap_or(label);
                let event = self.finish(
                    author,
                    label,
                    inverse,
                    changes,
                    touched,
                    EventOrigin::Local,
                    undo_group.map(|g| (g, undo_label.is_some())),
                    notes,
                );
                Ok((r, event))
            }
            Err(e) => {
                let Transaction {
                    inverse, touched, ..
                } = tx;
                let mut back = std::mem::take(&mut self.step);
                for (sublayer, edit) in inverse.into_iter().rev() {
                    if let Some(layer) = self.sublayers.get_mut(&sublayer)
                        && let Ok((_, changed)) = layer.revert(&edit, None)
                    {
                        back.extend(changed);
                    }
                }
                if !back.is_empty() {
                    self.keep_up(&back);
                }
                self.ref_index = None;
                if !self.previewing {
                    self.commit_layers(&touched, author, &format!("rollback: {label}"), &[]);
                }
                self.in_step = false;
                Err(e)
            }
        }
    }

    /// Apply raw edits as one undoable step (agents, scripts, importers).
    pub fn apply_edits(
        &mut self,
        author: &AuthorId,
        label: &str,
        edits: Vec<Edit>,
    ) -> Result<StageEvent> {
        self.transact(author, label, |tx| {
            for e in edits {
                tx.apply_to(&e.sublayer, e.op)?;
            }
            Ok::<_, ModelError>(())
        })
        .map(|(_, ev)| ev)
    }

    /// An undo step for `author` that this stage did not make as a transaction:
    /// `edits` revert it (in order), e.g. what puts the project back from a
    /// merge imported from another line (`bae-sync`). Undo and redo treat it
    /// like any other step; the redo stack is cleared as by a new step. Without
    /// `edits` (a merge that brought nothing) there is nothing to undo.
    pub fn push_undo(&mut self, author: &AuthorId, label: &str, edits: Vec<Edit>) {
        if edits.is_empty() {
            self.redo.remove(author);
            return;
        }
        let stack = self.undo.entry(author.clone()).or_default();
        let edits = edits.into_iter().map(|e| (e.sublayer, e.op.into()));
        stack.push(UndoEntry {
            label: label.to_owned(),
            edits: edits.collect(),
            group: None,
            own: None,
        });
        if stack.len() > self.undo_limit {
            stack.remove(0);
        }
        self.redo.remove(author);
    }

    /// A step for `author` that changed nothing in the project; the program that made it takes it
    /// back ([`Stage::undo_with`]). As with any new step there is nothing to do again after it.
    pub fn push_own_step(&mut self, author: &AuthorId, label: &str, step: OwnStep) {
        self.end_preview();
        self.redo.remove(author);
        let stack = self.undo.entry(author.clone()).or_default();
        stack.push(UndoEntry {
            label: label.to_owned(),
            edits: Vec::new(),
            group: None,
            own: Some(step),
        });
        if stack.len() > self.undo_limit {
            stack.remove(0);
        }
    }

    /// `group`: the transaction's undo group and whether it named the step.
    #[allow(clippy::too_many_arguments)]
    fn finish(
        &mut self,
        author: &AuthorId,
        label: &str,
        inverse: Vec<(SublayerId, Revert)>,
        mut changes: Vec<Change>,
        touched: Vec<SublayerId>,
        origin: EventOrigin,
        group: Option<(UndoGroup, bool)>,
        notes: Vec<EditNote>,
    ) -> StageEvent {
        self.commit_layers(&touched, author, label, &changes);
        for id in &touched {
            if let Some(layer) = self.sublayers.get_mut(id) {
                changes.extend(layer.settle_names());
            }
        }
        if !inverse.is_empty() {
            let mut entry = UndoEntry {
                label: label.to_owned(),
                edits: inverse.into_iter().rev().collect(),
                group: group.map(|(g, _)| g),
                own: None,
            };
            let (push, clear) = match origin {
                EventOrigin::Undo => (&mut self.redo, None),
                EventOrigin::Redo => (&mut self.undo, None),
                _ => (&mut self.undo, Some(&mut self.redo)),
            };
            let stack = push.entry(author.clone()).or_default();
            match stack.last_mut() {
                // The group's earlier step: revert this transaction's edits
                // first, then the earlier ones. The step keeps its name unless
                // this transaction named it.
                Some(last) if entry.group.is_some() && last.group == entry.group => {
                    entry.edits.append(&mut last.edits);
                    last.edits = entry.edits;
                    if group.is_some_and(|(_, named)| named) {
                        last.label = entry.label;
                    }
                }
                _ => stack.push(entry),
            }
            if stack.len() > self.undo_limit {
                stack.remove(0);
            }
            if let Some(redo) = clear {
                redo.remove(author);
            }
        }
        self.publish(StageEvent {
            origin,
            author: Some(author.clone()),
            sublayers: touched,
            changes,
            notes,
        })
    }

    /// Commit the step's edits in each sublayer it touched. Loro merges a
    /// person's consecutive commits with the same message into one change;
    /// `at` (a hash of what `changes` touched) keeps that to steps on the
    /// same properties (the steps of a drag), so other steps stay commits of
    /// their own in the history (Window ▸ Activity Log lists each).
    fn commit_layers(
        &self,
        touched: &[SublayerId],
        author: &AuthorId,
        label: &str,
        changes: &[Change],
    ) {
        if touched.is_empty() {
            return;
        }
        let at = {
            use std::hash::{Hash, Hasher};
            let mut h = rustc_hash::FxHasher::default();
            for c in changes {
                match c {
                    Change::AttrChanged { path, attr, .. } => {
                        (0u8, path, attr.as_str()).hash(&mut h)
                    }
                    Change::PrimMoved { from, to } => (1u8, from, to.as_str()).hash(&mut h),
                    other => (2u8, other.path(), "").hash(&mut h),
                }
            }
            format!("{:x}", h.finish())
        };
        let message = serde_json::json!({ "author": author, "label": label, "at": at }).to_string();
        for id in touched {
            if let Some(layer) = self.sublayers.get(id) {
                layer.commit(&message);
            }
        }
    }

    /// All that an undo or a redo of anybody may do: what it needs is still needed (blocks of
    /// pixels: `docs/spec/blocks.md`).
    pub fn undo_ops(&self) -> impl Iterator<Item = &Op> {
        let steps = self.undo.values().chain(self.redo.values()).flatten();
        steps.flat_map(|step| step.edits.iter().map(|(_, revert)| &revert.op))
    }

    /// Undo `author`'s most recent step (other authors' changes are untouched).
    /// Edits that no longer apply (e.g. a collaborator deleted the prim) are skipped, and so are
    /// steps of a program's own ([`Stage::push_own_step`]).
    pub fn undo(&mut self, author: &AuthorId) -> Option<StageEvent> {
        self.undo_with(author, &mut |_| false)
    }

    pub fn redo(&mut self, author: &AuthorId) -> Option<StageEvent> {
        self.redo_with(author, &mut |_| false)
    }

    /// [`Stage::undo`] for the program that has steps of its own: `own` takes one back, and is
    /// then the step that was undone. If it says `false` (what it is about is gone, or it is as it
    /// was already) the step before it is undone, too.
    pub fn undo_with(
        &mut self,
        author: &AuthorId,
        own: &mut dyn FnMut(&OwnStep) -> bool,
    ) -> Option<StageEvent> {
        self.replay(author, true, own)
    }

    /// [`Stage::undo_with`], to do it again.
    pub fn redo_with(
        &mut self,
        author: &AuthorId,
        own: &mut dyn FnMut(&OwnStep) -> bool,
    ) -> Option<StageEvent> {
        self.replay(author, false, own)
    }

    /// Takes back all `author` did in `group` and leaves no step of it, to undo or to redo: for
    /// work of many transactions that fails before its last one. What the author did between
    /// them stays, with its steps. `None`: nothing of the group is there.
    pub fn take_back(&mut self, author: &AuthorId, group: UndoGroup) -> Option<StageEvent> {
        self.end_preview();
        // (What the user undid of it meanwhile is not to be redone.)
        if let Some(undone) = self.redo.get_mut(author) {
            undone.retain(|s| s.group != Some(group));
        }
        let steps = self.undo.get_mut(author)?;
        let ours: Vec<UndoEntry> = steps.extract_if(.., |s| s.group == Some(group)).collect();
        let label = ours.first()?.label.clone();
        let edits = ours.into_iter().rev().flat_map(|s| s.edits);
        let (_, changes, touched) = self.revert(edits);
        let (origin, none) = (EventOrigin::Undo, Vec::new());
        Some(self.finish(
            author,
            &label,
            none,
            changes,
            touched,
            origin,
            None,
            Vec::new(),
        ))
    }

    pub fn can_undo(&self, author: &AuthorId) -> bool {
        self.undo.get(author).is_some_and(|s| !s.is_empty())
    }

    pub fn can_redo(&self, author: &AuthorId) -> bool {
        self.redo.get(author).is_some_and(|s| !s.is_empty())
    }

    /// What `author` did, step by step: the labels of what can be undone, the oldest first, and of
    /// what was undone and can be done again, the next one first.
    pub fn steps(&self, author: &AuthorId) -> [Vec<&str>; 2] {
        let done = self.undo.get(author).into_iter().flatten();
        let undone = self.redo.get(author).into_iter().flatten().rev();
        [
            done.map(|step| step.label.as_str()).collect(),
            undone.map(|step| step.label.as_str()).collect(),
        ]
    }

    /// Label of the step [`Stage::undo`] would revert.
    pub fn undo_label(&self, author: &AuthorId) -> Option<&str> {
        self.undo.get(author)?.last().map(|e| e.label.as_str())
    }

    pub fn redo_label(&self, author: &AuthorId) -> Option<&str> {
        self.redo.get(author)?.last().map(|e| e.label.as_str())
    }

    fn replay(
        &mut self,
        author: &AuthorId,
        undo: bool,
        own: &mut dyn FnMut(&OwnStep) -> bool,
    ) -> Option<StageEvent> {
        self.end_preview();
        let origin = if undo {
            EventOrigin::Undo
        } else {
            EventOrigin::Redo
        };
        let (from, to) = match undo {
            true => (&mut self.undo, &mut self.redo),
            false => (&mut self.redo, &mut self.undo),
        };
        let entry = loop {
            let entry = from.get_mut(author)?.pop()?;
            let Some(step) = entry.own.clone() else {
                break entry;
            };
            to.entry(author.clone()).or_default().push(entry);
            if own(&step) {
                return Some(self.publish(StageEvent {
                    origin,
                    author: Some(author.clone()),
                    sublayers: Vec::new(),
                    changes: Vec::new(),
                    notes: Vec::new(),
                }));
            }
        };
        let (inverse, changes, touched) = self.revert(entry.edits);
        Some(self.finish(
            author,
            &entry.label,
            inverse,
            changes,
            touched,
            origin,
            entry.group.map(|group| (group, true)),
            Vec::new(),
        ))
    }

    /// Applies `edits`, those that still can be: what reverts them, what changed, and where.
    #[allow(clippy::type_complexity)]
    fn revert(
        &mut self,
        edits: impl IntoIterator<Item = (SublayerId, Revert)>,
    ) -> (Vec<(SublayerId, Revert)>, Vec<Change>, Vec<SublayerId>) {
        let mut inverse = Vec::new();
        let mut changes = Vec::new();
        let mut touched: Vec<SublayerId> = Vec::new();
        let mut emptied = FxHashMap::<SublayerId, FxHashSet<PrimPath>>::default();
        for (sublayer, edit) in edits {
            let Some(layer) = self.sublayers.get_mut(&sublayer) else {
                continue;
            };
            let emptied = (self.names_apart).then(|| emptied.entry(sublayer.clone()).or_default());
            if let Ok((back, changed)) = layer.revert(&edit, emptied) {
                changes.extend(changed);
                if !touched.contains(&sublayer) {
                    touched.push(sublayer.clone());
                }
                inverse.push((sublayer, back));
            }
        }
        (inverse, changes, touched)
    }

    // ---- sync ----

    /// Two people made the way to something at once, and whoever's goes by
    /// another name closed the project before they could join them (see
    /// [`Stage::join_left_twins`]).
    pub fn has_twins(&self) -> bool {
        self.sublayers.values().any(Sublayer::has_twins)
    }

    /// Joins folders, and opinions on a prim, that there are twice in a
    /// sublayer: until then what is in one of them is in no comp and on no
    /// layer. Their makers' computers do that when they get the other's; this
    /// is for a while later, by anybody who may edit. Several may do it at once.
    pub fn join_left_twins(&mut self) -> Option<StageEvent> {
        self.end_preview();
        let (mut changes, mut sublayers) = (Vec::new(), Vec::new());
        for id in self.layer_stack().to_vec() {
            let layer = self.sublayers.get_mut(&id).expect("in the stack");
            let joined = layer.join_left_twins();
            if !joined.is_empty() {
                sublayers.push(id);
                changes.extend(joined);
            }
        }
        (!changes.is_empty()).then(|| {
            self.publish(StageEvent {
                origin: EventOrigin::Remote,
                author: None,
                sublayers,
                changes,
                notes: Vec::new(),
            })
        })
    }

    /// Import updates (or a snapshot) for one sublayer from a collaborator.
    /// Import several update blobs for one sublayer in one go: the mirror is rebuilt
    /// once and one event is emitted (use this for bursts of small hub updates).
    pub fn import_updates_batch(
        &mut self,
        sublayer: &SublayerId,
        blobs: &[Vec<u8>],
    ) -> Result<StageEvent> {
        self.end_preview();
        let layer = self
            .sublayers
            .get_mut(sublayer)
            .ok_or_else(|| ModelError::UnknownSublayer(sublayer.clone()))?;
        let changes = layer.import_batch(blobs)?;
        Ok(self.publish(StageEvent {
            origin: EventOrigin::Remote,
            author: None,
            sublayers: vec![sublayer.clone()],
            changes,
            notes: Vec::new(),
        }))
    }

    /// Moves a stage built from mirrors ([`crate::Sublayer::from_mirror`],
    /// a background reader's) to `mirror`, a later or earlier mirror of the
    /// same sublayer, and publishes what changed.
    pub fn set_mirror(&mut self, mirror: crate::SublayerMirror) -> Result<StageEvent> {
        self.end_preview();
        let sublayer = mirror.id().clone();
        let layer = self
            .sublayers
            .get_mut(&sublayer)
            .ok_or_else(|| ModelError::UnknownSublayer(sublayer.clone()))?;
        let changes = layer.set_mirror(mirror);
        Ok(self.publish(StageEvent {
            origin: EventOrigin::Remote,
            author: None,
            sublayers: vec![sublayer],
            changes,
            notes: Vec::new(),
        }))
    }

    pub fn import_updates(&mut self, sublayer: &SublayerId, bytes: &[u8]) -> Result<StageEvent> {
        self.end_preview();
        let layer = self
            .sublayers
            .get_mut(sublayer)
            .ok_or_else(|| ModelError::UnknownSublayer(sublayer.clone()))?;
        let changes = layer.import(bytes)?;
        Ok(self.publish(StageEvent {
            origin: EventOrigin::Remote,
            author: None,
            sublayers: vec![sublayer.clone()],
            changes,
            notes: Vec::new(),
        }))
    }
}

/// An open, undoable step. Created by [`Stage::transact`].
pub struct Transaction<'s> {
    pub(crate) transfers: crate::child_order::Transfers,
    stage: &'s mut Stage,
    target: SublayerId,
    inverse: Vec<(SublayerId, Revert)>,
    /// The attributes `inverse` puts back whole, as they were before the step: whatever the
    /// step does to one of them after that needs no going back of its own. (Only since prims
    /// were last made, moved or taken away: `inverse` finds them by where they are.)
    restored_whole: FxHashSet<(SublayerId, PrimPath, String)>,
    changes: Vec<Change>,
    touched: Vec<SublayerId>,
    guard: Option<&'s dyn Fn(&SublayerId) -> bool>,
    /// Lock state of each layer when the transaction first touched it.
    locked_at_start: FxHashMap<PrimPath, bool>,
    /// Inside [`Transaction::allow_locked`].
    allow_locked: bool,
    /// [`Transaction::join_undo_group`].
    undo_group: Option<UndoGroup>,
    /// [`Transaction::set_undo_label`].
    undo_label: Option<String>,
    /// [`Transaction::memo`].
    memo: FxHashMap<TypeId, Box<dyn Any>>,
    /// Prims made inside [`Transaction::restoring`].
    restored: Vec<PrimPath>,
    /// Inside [`Transaction::restoring`].
    restoring: bool,
    /// Prims a create op of this step wrote a spec for while the project
    /// already had them: an `over` (the parents a sublayer needs for a new
    /// child), or a sublayer's opinion on another's prim. Not made here, so
    /// not numbered ([`Transaction::number_new`]).
    existed: Vec<PrimPath>,
    /// The AE id the next prim made in this step gets (read from the
    /// project when the step makes its first).
    next_ae_id: Option<i64>,
    /// A person's step: their edits of attributes an agent's proposal
    /// decides take those attributes over ([`Transaction::apply`]).
    takes_over: bool,
    /// Attributes this step already looked at for that.
    claimed: FxHashSet<(PrimPath, String)>,
    /// [`StageEvent::notes`].
    notes: Vec<EditNote>,
}

/// The AE ids of layers and project items by path ([`Stage::ae_ids`]).
pub type AeIds = std::sync::Arc<FxHashMap<PrimPath, i64>>;

/// The attribute holding the AE id of a layer or a project item (comp,
/// folder, footage): `Layer.id`, `Item.id`, AEGP's layer and item ids, one
/// count over the project as in AE. Only what BAE shows outside (scripts,
/// plug-ins, .aep files) uses it; BAE itself refers to prims by path.
pub const AE_ID: &str = "ae_id";

/// Whether `change` may change which prims get AE ids, or an id
/// ([`Stage::ae_ids`]): not that some other attribute was set, as by every
/// step of a drag.
pub(crate) fn changes_numbers(change: &Change) -> bool {
    !matches!(change, Change::AttrChanged { attr, .. } if attr != AE_ID)
}

impl Stage {
    /// The AE id of layer or project item `path` as scripts and plug-ins see
    /// it ([`Stage::ae_ids`]).
    pub fn ae_id(&self, path: &PrimPath) -> Option<i64> {
        self.ae_ids().get(path).copied()
    }

    /// The id scripts and plug-ins know prim `path` by: its AE id
    /// ([`Stage::ae_id`]), or for a prim without one (made before BAE
    /// numbered them, composed in from a reference, or not a layer or
    /// item) a hash of its node (its path without one) in AE's 31 bits,
    /// the same through renames and moves.
    pub fn persistent_id(&self, path: &PrimPath) -> i64 {
        if let Some(id) = self.ae_id(path) {
            return id;
        }
        fn mix(mut z: u64) -> u64 {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
        let seed = match self.sublayers().find_map(|s| s.node_id(path)) {
            Some(node) => node.peer ^ mix(u64::from(node.counter as u32)),
            None => path.as_str().bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3)
            }),
        };
        ((mix(seed) >> 33) as i64).max(1)
    }

    /// Whether `path` gets an AE id: a layer, or a project item (a comp,
    /// folder or footage not inside a comp or layer, and not one of the
    /// model's top-level containers `/comps` and `/assets`).
    pub(crate) fn numbered(&self, path: &PrimPath, view: &PrimView<'_>) -> bool {
        if view.is_a(&PrimType::LAYER) {
            return true;
        }
        let item = view.is_a(&PrimType::COMP)
            || view.is_a(&PrimType::FOLDER)
            || view.is_a(&PrimType::ASSET);
        let container =
            path.parent().is_some_and(|p| p.is_root()) && matches!(path.name(), "comps" | "assets");
        if !item || container {
            return false;
        }
        let mut up = path.parent();
        while let Some(p) = up {
            if self
                .prim(&p)
                .is_some_and(|a| a.is_a(&PrimType::COMP) || a.is_a(&PrimType::LAYER))
            {
                return false;
            }
            up = p.parent();
        }
        true
    }

    /// The largest id of the prims not at or below `created` and which of `new`, those that are,
    /// have one of theirs, from a look at the whole project.
    #[cfg(test)]
    fn others_anew(&self, created: &[PrimPath], new: &[PrimPath]) -> (i64, Vec<bool>) {
        let numbered = (self.traverse().into_iter())
            .filter(|p| self.prim(p).is_some_and(|v| self.numbered(p, &v)));
        let (found, old): (Vec<_>, Vec<_>) =
            numbered.partition(|p| created.iter().any(|c| c.is_prefix_of(p)));
        assert_eq!(found, new);
        let id = |p: &PrimPath| match self.prim(p)?.value(AE_ID) {
            Some(Value::Int(id)) if *id > 0 => Some(*id),
            _ => None,
        };
        // (With one that two have, the second shows the next after the largest.)
        let own = |p: &&PrimPath| self.sublayers().any(|s| s.node_id(p).is_some());
        let ids: Vec<i64> = old.iter().filter(own).filter_map(id).collect();
        let used: FxHashSet<i64> = ids.iter().copied().collect();
        let last = used
            .iter()
            .max()
            .map_or(0, |last| last + (ids.len() - used.len()) as i64);
        let taken = |p: &PrimPath| id(p).is_some_and(|id| used.contains(&id));
        let taken = new.iter().map(taken).collect();
        (last, taken)
    }

    /// What gets a number of prim `top` and what is in it, in [`Stage::traverse`]'s order.
    pub(crate) fn numbered_in(&self, top: &PrimPath) -> Vec<PrimPath> {
        let mut out = Vec::new();
        // The layer or comp looked at last. In one of them only layers have a number; most of
        // what there is is the contents of layers.
        let mut holder: Option<PrimPath> = None;
        for path in self.subtree(top) {
            let layer = match self.type_of(&path) {
                Some(t) if *t == PrimType::LAYER => true,
                Some(t) if [PrimType::COMP, PrimType::FOLDER, PrimType::ASSET].contains(t) => false,
                _ => continue,
            };
            let held = holder.as_ref().is_some_and(|h| h.is_ancestor_of(&path));
            if layer || !held && self.prim(&path).is_some_and(|v| self.numbered(&path, &v)) {
                out.push(path.clone());
            }
            if !held && (layer || self.type_of(&path) == Some(&PrimType::COMP)) {
                holder = Some(path);
            }
        }
        out
    }
}

impl Transaction<'_> {
    /// AE's ids: each layer or project item this step made without an
    /// [`AE_ID`], or with one another has (a copy), gets the next one,
    /// counted over the project's layers and items as AE counts them. An id
    /// stays with its prim.
    fn number_new(&mut self) -> Result<()> {
        let restored = |p: &PrimPath| self.restored.iter().any(|r| r == p || r.is_ancestor_of(p));
        // What came into the project in this step: a spec for a prim it
        // already had (an `over` for a new child's parents, in an agent's
        // proposal say) is not new, and neither is anything under it (#1249).
        let created: Vec<PrimPath> = self
            .changes
            .iter()
            .filter_map(|c| match c {
                Change::PrimCreated { path } if !restored(path) && !self.existed.contains(path) => {
                    Some(path.clone())
                }
                _ => None,
            })
            .collect();
        let stage = &*self.stage;
        let made: FxHashMap<&str, &PrimPath> = created.iter().map(|p| (p.as_str(), p)).collect();
        // Those not in another of them. Most of what steps make has no number, like the contents
        // of a layer.
        let tops = made.values().copied().filter(|p| {
            let mut above = p.self_and_ancestors().skip(1);
            !above.any(|a| made.contains_key(a)) && !stage.numbered_in(p).is_empty()
        });
        let tops: Vec<&PrimPath> = tops.collect();
        if tops.is_empty() {
            return Ok(());
        }
        let id_of = |p: &PrimPath| {
            stage
                .prim(p)
                .and_then(|v| match v.value(AE_ID) {
                    Some(Value::Int(id)) => Some(*id),
                    _ => None,
                })
                .filter(|id| *id > 0)
        };
        // Only prims made where this step writes (not ones it composes in
        // from another sublayer or a reference).
        let here = |p: &PrimPath| {
            stage
                .sublayers
                .get(&self.target)
                .is_some_and(|s| s.node_id(p).is_some())
        };
        // The new ones, the largest id of the others and which of the new ones have one of theirs:
        // a copy, whichever of the two Loro takes for the older. Only at what this step changed:
        // of many steps that add layers each costs what it adds, however many there are.
        let new = stage.numbered_under(&tops);
        let others = |ids: &Ids| {
            let is_new: FxHashSet<&PrimPath> = new.iter().collect();
            let taken = |p: &PrimPath| id_of(p).is_some_and(|id| ids.others_have(id, &is_new));
            let taken: Vec<bool> = new.iter().map(taken).collect();
            (ids.last_without(&is_new), taken)
        };
        let others = stage.ask_ids(others);
        #[cfg(test)]
        let others = match stage.looks_anew {
            true => stage.others_anew(&created, &new),
            false => others,
        };
        let (mut next, taken) = others;
        let mut used = FxHashSet::default();
        let mut assign = Vec::new();
        for (path, taken) in new.into_iter().zip(taken) {
            match id_of(&path) {
                Some(id) if !taken && used.insert(id) => next = next.max(id),
                _ if here(&path) => assign.push(path),
                _ => {}
            }
        }
        self.number(assign.into_iter().zip(next + 1..).collect())
    }

    fn number(&mut self, assign: Vec<(PrimPath, i64)>) -> Result<()> {
        for (path, id) in assign {
            self.apply(Op::SetValue {
                path,
                attr: AE_ID.into(),
                value: Some(Value::Int(id)),
            })?;
        }
        Ok(())
    }
}

impl Transaction<'_> {
    /// Read access to the stage, including this transaction's edits so far.
    pub fn stage(&self) -> &Stage {
        self.stage
    }

    /// Make this transaction part of `group`: when it commits right after
    /// another of the group by the same author (nothing else done in between),
    /// both are one undo step ([`UndoGroup`]).
    pub fn join_undo_group(&mut self, group: UndoGroup) {
        self.undo_group = Some(group);
    }

    /// Name the undo step (instead of the label the transaction started
    /// with); in a group, the name of the whole step.
    pub fn set_undo_label(&mut self, label: impl Into<String>) {
        self.undo_label = Some(label.into());
    }

    /// This transaction's changes so far, oldest first.
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// [`Transaction::changes`] from `from` on as the event it publishes will
    /// list them: with the changes prims that reference them see. Evaluators
    /// that draw the transaction's stage invalidate with them.
    pub fn changes_through_references(&mut self, from: usize) -> Vec<Change> {
        let mut event = StageEvent {
            origin: EventOrigin::Local,
            author: None,
            sublayers: Vec::new(),
            changes: self.changes[from..].to_vec(),
            notes: Vec::new(),
        };
        if event
            .changes
            .iter()
            .any(|c| !matches!(c, Change::AttrChanged { .. }))
        {
            self.stage.ref_index = None;
        }
        self.stage.expand_through_references(&mut event);
        event.changes
    }

    /// A value commands keep for later commands of this transaction, one per
    /// type: an index they bring up to date from [`Transaction::changes`].
    /// Layer stack edits change composition without changes and drop them all.
    pub fn memo<T: Default + 'static>(&mut self) -> &mut T {
        self.memo
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::<T>::default())
            .downcast_mut()
            .expect("stored by its type")
    }

    /// Sublayer that [`Transaction::apply`] writes to.
    pub fn target(&self) -> &SublayerId {
        &self.target
    }

    /// Apply an op to the target sublayer.
    ///
    /// A person's edit of an attribute (its value, keyframes or expression)
    /// that an agent's proposal decides takes the attribute over first
    /// ([`Transaction::take_over`]): what they edit is what they see.
    ///
    /// The first edit of an attribute in an agent's proposal records what
    /// the proposal covers there ([`crate::proposal_meta`]), for accepting it
    /// later.
    pub fn apply(&mut self, op: Op) -> Result<()> {
        let target = self.target.clone();
        self.apply_edit_to(&target, op)
    }

    /// [`Transaction::apply`] into `target` instead of the edit target: an
    /// edit made there, so it takes over what agents' proposals above
    /// `target` decide (and records fingerprints when `target` is one).
    pub fn apply_edit_to(&mut self, target: &SublayerId, op: Op) -> Result<()> {
        let target = target.clone();
        let op = self.within_limits(&target, op);
        if let Some((path, attr)) = edited_attr(&op)
            && (self.takes_over || target.is_agent_proposal())
            && self.claimed.insert((path.clone(), attr.to_owned()))
        {
            let (path, attr) = (path.clone(), attr.to_owned());
            if self.takes_over {
                self.take_over(&target, &path, &attr)?;
            }
            if target.is_agent_proposal() {
                self.record_cover(&target, &path, &attr)?;
            }
        }
        self.apply_to(&target, op)
    }

    /// When `proposal` has no opinion on `path`.`attr` yet: the fingerprint
    /// of what it is about to cover. Covering nothing (a prim the agent made)
    /// needs none: accept then counts any value there as changed anyway.
    fn record_cover(&mut self, proposal: &SublayerId, path: &PrimPath, attr: &str) -> Result<()> {
        if self
            .stage
            .sublayer(proposal)
            .is_none_or(|l| l.attr(path, attr).is_some())
        {
            return Ok(());
        }
        let Some(covered) = proposal_meta::covered(self.stage, proposal, path, attr) else {
            return self.forget_cover(proposal, path, attr);
        };
        let fingerprint = proposal_meta::fingerprint(Some(covered));
        self.apply_to(
            proposal,
            Op::SetMeta {
                key: proposal_meta::key(proposal_meta::COVER, path, attr),
                value: Some(fingerprint),
            },
        )
    }

    /// Removes `proposal`'s fingerprint of `path`.`attr`, if it has one.
    pub fn forget_cover(
        &mut self,
        proposal: &SublayerId,
        path: &PrimPath,
        attr: &str,
    ) -> Result<()> {
        let key = proposal_meta::key(proposal_meta::COVER, path, attr);
        if self
            .stage
            .sublayer(proposal)
            .is_some_and(|l| l.meta(&key).is_some())
        {
            self.apply_to(proposal, Op::SetMeta { key, value: None })?;
        }
        Ok(())
    }

    /// Something to tell the step's author ([`StageEvent::notes`]).
    pub fn note(&mut self, note: EditNote) {
        self.notes.push(note);
    }

    /// [`Self::note`], if it was not said yet.
    pub(crate) fn note_once(&mut self, note: EditNote) {
        if !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }

    /// Before a person edits `attr` of `path` in `target`: when sublayers
    /// stronger than `target` decide it and all of them are agents'
    /// proposals, the strongest proposal's opinion (what the person sees)
    /// moves into `target`, the proposals' opinions about it go, and the
    /// edit then applies on it, all in this step (undo puts both back). A
    /// stronger sublayer that is not a proposal (a colleague's) is left
    /// alone: the edit stays hidden under it, and the step says so.
    fn take_over(&mut self, target: &SublayerId, path: &PrimPath, attr: &str) -> Result<()> {
        let stack = self.stage.layer_stack();
        let Some(at) = stack.iter().position(|s| s == target) else {
            return Ok(());
        };
        let deciding: Vec<SublayerId> = stack[..at]
            .iter()
            .filter(|id| {
                self.stage
                    .sublayers
                    .get(*id)
                    .and_then(|l| l.spec(path))
                    .is_some_and(|spec| spec.attrs.contains_key(attr))
            })
            .cloned()
            .collect();
        let Some(strongest) = deciding.first().cloned() else {
            return Ok(());
        };
        if let Some(by) = deciding
            .iter()
            .find(|id| !id.is_agent_proposal() || !self.may_write(id))
        {
            self.notes.push(EditNote::Hidden {
                path: path.clone(),
                attr: attr.to_owned(),
                by: by.clone(),
            });
            return Ok(());
        }
        let spec = self
            .stage
            .sublayers
            .get(&strongest)
            .and_then(|l| l.spec(path))
            .and_then(|spec| spec.attrs.get(attr))
            .cloned();
        self.ensure_spec_in(target, path)?;
        self.apply_to(
            target,
            Op::SetAttr {
                path: path.clone(),
                attr: attr.to_owned(),
                spec,
            },
        )?;
        for proposal in &deciding {
            self.apply_to(
                proposal,
                Op::SetAttr {
                    path: path.clone(),
                    attr: attr.to_owned(),
                    spec: None,
                },
            )?;
            self.prune_empty_specs(proposal, path)?;
            self.forget_cover(proposal, path, attr)?;
        }
        self.notes.push(EditNote::TakenOver {
            path: path.clone(),
            attr: attr.to_owned(),
            proposal: strongest,
        });
        Ok(())
    }

    /// Clears `attr` of `path` in the edit target. For a person also what agents
    /// propose there, when nothing else decides it: turned off, it is off.
    pub fn clear_attr(&mut self, path: &PrimPath, attr: &str) -> Result<()> {
        let has = |tx: &Self, id: &SublayerId| {
            let layer = tx.stage.sublayers.get(id);
            layer.is_some_and(|l| l.attr(path, attr).is_some())
        };
        let mut holders = Vec::new();
        if self.takes_over {
            let above = self.stage.layer_stack().iter();
            holders = above
                .take_while(|id| **id != self.target)
                .filter(|id| has(self, id))
                .cloned()
                .collect();
            let may = |id: &SublayerId| id.is_agent_proposal() && self.may_write(id);
            if !holders.iter().all(may) {
                holders.clear();
            }
        }
        for proposal in &holders {
            self.forget_cover(proposal, path, attr)?;
            self.notes.push(EditNote::TakenOver {
                path: path.clone(),
                attr: attr.to_owned(),
                proposal: proposal.clone(),
            });
        }
        let target = self.target.clone();
        holders.extend(has(self, &target).then_some(target));
        for id in &holders {
            let (path, attr) = (path.clone(), attr.to_owned());
            let spec = None;
            self.apply_to(id, Op::SetAttr { path, attr, spec })?;
        }
        for id in &holders {
            if *id != self.target {
                self.prune_empty_specs(id, path)?;
            }
        }
        Ok(())
    }

    /// Delete `path` and then its ancestors from `sublayer` while they are
    /// empty `over` specs without children. Not while others may be writing
    /// under them ([`Stage::others_may_write`]): empty ones do no harm.
    pub fn prune_empty_specs(&mut self, sublayer: &SublayerId, path: &PrimPath) -> Result<()> {
        if self.stage.others_may_write() {
            return Ok(());
        }
        let mut cur = Some(path.clone());
        while let Some(p) = cur {
            if !self.prune_empty_spec(sublayer, &p)? {
                break;
            }
            cur = p.parent();
        }
        Ok(())
    }

    /// Delete `path` from `sublayer` if it is an empty `over` spec without
    /// children, and say whether it was.
    pub fn prune_empty_spec(&mut self, sublayer: &SublayerId, path: &PrimPath) -> Result<bool> {
        let empty = !path.is_root()
            && self.stage.sublayer(sublayer).is_some_and(|s| {
                s.spec(path).is_some_and(PrimSpec::says_nothing) && s.children(path).is_empty()
            });
        if empty {
            self.apply_to(sublayer, Op::DeletePrim { path: path.clone() })?;
        }
        Ok(empty)
    }

    /// Whether the transaction's write guard (if any) allows writing `sublayer`.
    pub fn may_write(&self, sublayer: &SublayerId) -> bool {
        self.guard.is_none_or(|allow| allow(sublayer))
    }

    fn check_write(&self, sublayer: &SublayerId) -> Result<()> {
        if self.may_write(sublayer) {
            Ok(())
        } else {
            Err(ModelError::WriteDenied(sublayer.clone()))
        }
    }

    /// Run `f` with the layer lock check off: for consequences of an edit
    /// elsewhere that AE also applies to locked layers (deleting a parent
    /// unparents its locked children and keeps them in place). Never for
    /// edits the caller asked for on the locked layer itself.
    pub fn allow_locked<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.allow_locked, true);
        let r = f(self);
        self.allow_locked = before;
        r
    }

    /// Run `f` as a user's script edits: a locked layer takes the edits of
    /// it too, also those a command refuses by itself ([`Stage::locks_lifted`]).
    /// After Effects' scripts change locked layers (AE 26.2.1).
    pub fn lift_locks<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.stage.locks_lifted, true);
        let r = self.allow_locked(f);
        self.stage.locks_lifted = before;
        r
    }

    /// The edits are a user's, not an assistant's.
    pub fn by_user(&self) -> bool {
        self.takes_over
    }

    /// Run `f` to bring back content as it was at an earlier version: the
    /// layers it makes keep the AE ids they had then, even one another layer
    /// has taken since ([`Stage::ae_ids`] tells them apart), so the result is
    /// that version again.
    pub fn restoring<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let from = self.changes.len();
        let before = std::mem::replace(&mut self.restoring, true);
        let r = f(self);
        self.restoring = before;
        let made = self.changes[from..].iter().filter_map(|c| match c {
            Change::PrimCreated { path } => Some(path.clone()),
            _ => None,
        });
        self.restored.extend(made);
        r
    }

    /// Inside [`Transaction::allow_locked`].
    pub fn locks_allowed(&self) -> bool {
        self.allow_locked
    }

    /// Every transaction (commands, agents, scripts) refuses ops on a layer
    /// that was locked when the transaction first touched it and still is:
    /// the layer itself, its properties, keyframes and children. Allowed: the
    /// layer's lock and its static timeline switches, and pure reorders (another layer moved
    /// past it). Undo / redo replay history directly and are not checked.
    fn check_locks(&mut self, op: &Op) -> Result<()> {
        if self.allow_locked {
            return Ok(());
        }
        let paths: Vec<&PrimPath> = match op {
            Op::MovePrim { from, to, .. } if from == to => return Ok(()),
            Op::MovePrim { from, to, .. } => vec![from, to],
            // An `over` with no type changes nothing by itself; it only makes
            // room for the edits that follow (which are checked).
            Op::CreatePrim {
                specifier: Specifier::Over,
                prim_type: None,
                ..
            } => return Ok(()),
            other => vec![other.path()],
        };
        for path in paths {
            let Some(layer) = self.stage.layer_of(path) else {
                continue;
            };
            let locked_now = self.stage.is_layer_locked(&layer);
            let locked_at_start = *self
                .locked_at_start
                .entry(layer.clone())
                .or_insert(locked_now);
            if !(locked_at_start && locked_now) {
                continue;
            }
            let switch_edit = path == &layer
                && match op {
                    Op::SetValue {
                        attr,
                        value:
                            Some(
                                crate::Value::Bool(_)
                                | crate::Value::Enum(_)
                                | crate::Value::Int(_),
                            ),
                        ..
                    } => editable_on_locked_layer(attr),
                    Op::SetValue { attr, .. }
                    | Op::SetAttr { attr, .. }
                    | Op::SetKeyframe { attr, .. }
                    | Op::RemoveKeyframe { attr, .. }
                    | Op::SetExpression { attr, .. } => attr == "locked",
                    _ => false,
                };
            if !switch_edit {
                let name = self
                    .stage
                    .prim(&layer)
                    .and_then(|v| v.value("name").and_then(|n| n.as_str().map(str::to_owned)))
                    .unwrap_or_else(|| layer.name().to_owned());
                return Err(ModelError::LayerLocked { layer, name });
            }
        }
        // A layer made in this transaction (new, pasted, duplicated, undone
        // delete) was not locked when it started, even if it arrives locked.
        if let Op::CreatePrim { path, .. } | Op::RestorePrim { path, .. } = op {
            self.locked_at_start.insert(path.clone(), false);
        }
        Ok(())
    }

    /// Apply an op to a specific sublayer.
    pub fn apply_to(&mut self, sublayer: &SublayerId, op: Op) -> Result<()> {
        self.check_write(sublayer)?;
        self.check_locks(&op)?;
        if let Op::CreatePrim { path, .. } | Op::RestorePrim { path, .. } = &op
            && self.stage.has_prim(path)
        {
            self.existed.push(path.clone());
        }
        let layer = self
            .stage
            .sublayers
            .get_mut(sublayer)
            .ok_or_else(|| ModelError::UnknownSublayer(sublayer.clone()))?;
        let (revert, changes) = layer.apply_edit(&op)?;
        self.stage.note_change(&changes);
        let whole = match &op {
            Op::SetValue { path, attr, .. }
            | Op::EditPieces { path, attr, .. }
            | Op::SetExpression { path, attr, .. }
            | Op::SetKeyframe { path, attr, .. }
            | Op::RemoveKeyframe { path, attr, .. }
            | Op::SetAttr { path, attr, .. } => {
                Some((sublayer.clone(), path.clone(), attr.clone()))
            }
            _ => {
                self.restored_whole.clear();
                None
            }
        };
        // (A script that sets 400 keyframes had the 399 states between them, each with all
        // keyframes, in its undo step.)
        if !whole
            .as_ref()
            .is_some_and(|w| self.restored_whole.contains(w))
        {
            self.inverse.push((sublayer.clone(), revert));
            if let Some(whole) = whole.filter(|_| matches!(op, Op::SetAttr { .. })) {
                self.restored_whole.insert(whole);
            }
        }
        self.changes.extend(changes);
        if !self.touched.contains(sublayer) {
            self.touched.push(sublayer.clone());
        }
        if let Op::CreatePrim { path, .. } = &op
            && sublayer == &self.target
            && !self.restoring
            && !self.existed.contains(path)
        {
            self.number_made(path)?;
        }
        Ok(())
    }

    /// A layer or project item just made here gets its AE id at once, as in
    /// AE: what a script reads of it in the same step stays its id.
    /// ([`Transaction::number_new`] still settles copies when the step ends.)
    fn number_made(&mut self, path: &PrimPath) -> Result<()> {
        let stage = &*self.stage;
        let Some(view) = stage.prim(path) else {
            return Ok(());
        };
        if !stage.numbered(path, &view) || view.value(AE_ID).is_some() {
            return Ok(());
        }
        let id = match self.next_ae_id {
            Some(id) => id,
            None => stage.ask_ids(Ids::last) + 1,
        };
        self.next_ae_id = Some(id + 1);
        self.apply(Op::SetValue {
            path: path.clone(),
            attr: AE_ID.into(),
            value: Some(Value::Int(id)),
        })
    }

    /// A transfer may also change the weakest occurrence of a name when
    /// both sides already have a spec (for example after taking over an attr).
    pub(crate) fn preserve_position(&mut self, sublayer: &SublayerId, path: &PrimPath) {
        self.transfers.remember(self.stage, sublayer, path);
    }

    /// Make sure `sublayer` has a spec at `path`, creating `over` specs for it and any
    /// missing ancestors (USD `CreatePrimInLayer`).
    pub fn ensure_spec_in(&mut self, sublayer: &SublayerId, path: &PrimPath) -> Result<()> {
        if path.is_root() {
            return Ok(());
        }
        let layer = self
            .stage
            .sublayer(sublayer)
            .ok_or_else(|| ModelError::UnknownSublayer(sublayer.clone()))?;
        if layer.has_spec(path) {
            return Ok(());
        }
        let mut missing: Vec<PrimPath> = std::iter::once(path.clone())
            .chain(path.ancestors().filter(|p| !p.is_root()))
            .take_while(|p| !layer.has_spec(p))
            .collect();
        missing.reverse();
        for p in missing {
            if self.stage.has_prim(&p) {
                self.preserve_position(sublayer, &p);
            }
            self.apply_to(
                sublayer,
                Op::CreatePrim {
                    path: p,
                    specifier: Specifier::Over,
                    prim_type: None,
                    index: None,
                },
            )?;
        }
        Ok(())
    }

    /// [`Transaction::ensure_spec_in`] for the target sublayer.
    pub fn ensure_spec(&mut self, path: &PrimPath) -> Result<()> {
        let target = self.target.clone();
        self.ensure_spec_in(&target, path)
    }

    /// Add a sublayer to the stack. Not undoable (layer stack edits are not part of
    /// any sublayer); the stack change is emitted as a separate event.
    pub fn create_sublayer(&mut self, id: SublayerId, index: usize) -> Result<()> {
        self.check_write(&id)?;
        if self.stage.previewing {
            // A sublayer is a document: a preview makes none.
            return Err(ModelError::WriteDenied(id));
        }
        self.memo.clear();
        self.stage.create_sublayer(id, index).map(|_| ())
    }

    /// Change the stage's edit target (session state, not undoable).
    pub fn set_edit_target(&mut self, id: &SublayerId) -> Result<()> {
        self.check_write(id)?;
        self.memo.clear();
        self.stage.set_edit_target(id)?;
        self.target = id.clone();
        Ok(())
    }
}

/// The attribute an op edits (value, keyframes, expression, or the whole
/// opinion). Clearing an opinion (`SetAttr` without a spec) is not editing
/// one: it shows what is below.
fn edited_attr(op: &Op) -> Option<(&PrimPath, &str)> {
    match op {
        Op::SetValue { path, attr, .. }
        | Op::EditPieces { path, attr, .. }
        | Op::SetKeyframe { path, attr, .. }
        | Op::RemoveKeyframe { path, attr, .. }
        | Op::SetExpression { path, attr, .. }
        | Op::SetAttr {
            path,
            attr,
            spec: Some(_),
        } => Some((path, attr)),
        _ => None,
    }
}
