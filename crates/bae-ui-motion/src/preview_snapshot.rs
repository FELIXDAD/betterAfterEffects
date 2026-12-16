//! Captures immutable project versions for background rendering. Only document
//! handles and frontiers cross the UI thread. Rebuilding the read model happens
//! on the worker, including the stages reached by cross-project references.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bae_model::loro::{ExportMode, Frontiers, LoroDoc, PeerID};
use bae_model::{Stage, Sublayer, SublayerId};

/// Background copies of the project documents.
///
/// A whole-state export reads every container of the document while holding
/// its lock, and the UI thread writes to the same document: an edit committed
/// meanwhile waits for it (seconds on a large project). Restoring through
/// replicas takes only the operations added since the last restore from the
/// live document (a short read) and exports the state from the replica,
/// which nothing else touches. A new replica is filled the same way, a range
/// of operations at a time ([`copy_up_to`]).
///
/// A document of up to [`Replicas::copy_ops`] operations has no replica: each
/// restore copies it ([`copy_up_to`]) and builds its stage over the copy,
/// which takes a third of the time of a replica's state export and the build
/// from it (240 against 675 ms for a 1040-layer After Effects project) and
/// keeps no second copy of every project in memory.
pub(crate) struct Replicas {
    /// Each replica and when a restore last used it.
    docs: HashMap<(SublayerId, PeerID), (LoroDoc, Instant)>,
    /// Documents with at most this many operations are copied for each
    /// restore instead of kept as a replica.
    copy_ops: usize,
}

impl Default for Replicas {
    fn default() -> Self {
        Self {
            docs: HashMap::new(),
            copy_ops: COPY_OPS,
        }
    }
}

/// Operations a restore copies rather than keeping a replica: a copy applies
/// about 1.5 million a second, a replica's state export costs the same at a
/// few hundred thousand.
const COPY_OPS: usize = 1_000_000;

/// A sublayer's document for a restored stage.
enum LayerCopy {
    /// A copy of the document up to the version, with its history.
    Doc(LoroDoc),
    /// Its state at the version.
    State(Vec<u8>),
}

/// How long the replica of a document no restore uses is kept (another
/// window's project, or a closed one).
const KEEP: Duration = Duration::from_secs(600);

static SHARED: LazyLock<Mutex<Replicas>> = LazyLock::new(Mutex::default);

impl Replicas {
    /// The replicas all background renderers share. With one each, the live
    /// preview's first restore (the first drag after opening) exported the
    /// whole project from the live document, and the drag's commit waited
    /// for it.
    pub(crate) fn shared() -> MutexGuard<'static, Replicas> {
        SHARED.lock().unwrap()
    }

    /// `live` at `version` for a restored stage: a copy of a small document,
    /// else the state exported from the replica of `live`.
    fn state(
        &mut self,
        id: &SublayerId,
        live: &LoroDoc,
        version: &Frontiers,
    ) -> Result<LayerCopy, String> {
        if live.len_ops() <= self.copy_ops
            && let Some(copy) = copy_up_to(live, version)
        {
            return Ok(LayerCopy::Doc(copy));
        }
        self.replica_state(id, live, version).map(LayerCopy::State)
    }

    /// The state of `live` at `version`, exported from the replica of `live`.
    fn replica_state(
        &mut self,
        id: &SublayerId,
        live: &LoroDoc,
        version: &Frontiers,
    ) -> Result<Vec<u8>, String> {
        let key = (id.clone(), live.peer_id());
        let at = || ExportMode::StateOnly(Some(std::borrow::Cow::Borrowed(version)));
        let synced = self.docs.get_mut(&key).is_some_and(|(replica, used)| {
            *used = Instant::now();
            live.export(ExportMode::updates(&replica.oplog_vv()))
                .is_ok_and(|ops| replica.import(&ops).is_ok())
        });
        if !synced {
            // First restore of this document (or the replica fell out of
            // step): copy it up to the asked version.
            if let Some(replica) = copy_up_to(live, version) {
                let bytes = replica.export(at()).map_err(|e| e.to_string())?;
                self.docs.insert(key.clone(), (replica, Instant::now()));
                return Ok(bytes);
            }
            let bytes = live.export(at()).map_err(|e| e.to_string())?;
            let replica = LoroDoc::new();
            replica.import(&bytes).map_err(|e| e.to_string())?;
            self.docs.insert(key.clone(), (replica, Instant::now()));
            return Ok(bytes);
        }
        let (replica, _) = &self.docs[&key];
        match replica.export(at()) {
            Ok(bytes) => Ok(bytes),
            Err(_) => {
                self.docs.remove(&key);
                live.export(at()).map_err(|e| e.to_string())
            }
        }
    }
}

/// A new document with `live`'s operations up to `version`, copied a range
/// at a time: each range holds `live` for a millisecond or two, none is read
/// while an edit is open on it (the vendored Loro's
/// `export_updates_in_range_if_idle`), so the UI thread never waits for the
/// copy. The state export a replica used to start from held the document for
/// as long as it encoded every container: after opening a 1040-layer After
/// Effects project the first edit waited 460-590 ms for it. `None` when it
/// cannot be done that way (a shallow document, or edits kept open for
/// seconds): then the caller exports the state.
fn copy_up_to(live: &LoroDoc, version: &Frontiers) -> Option<LoroDoc> {
    use bae_model::loro::IdSpan;
    /// Operations per range.
    const OPS: i32 = 8192;
    /// Waits of 1 ms for an open edit, in a row, before giving up.
    const PATIENCE: u32 = 5000;
    if live.is_shallow() {
        return None;
    }
    let vv = live.frontiers_to_vv(version)?;
    let replica = LoroDoc::new();
    for (peer, end) in vv.iter() {
        let mut start = 0;
        while start < *end {
            let stop = start.saturating_add(OPS).min(*end);
            let span = IdSpan::new(*peer, start, stop);
            let mut busy = 0;
            let bytes = loop {
                if let Some(bytes) = live.inner().export_updates_in_range_if_idle(&[span]) {
                    break bytes;
                }
                busy += 1;
                if busy == PATIENCE {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(1));
            };
            replica.import(&bytes).ok()?;
            start = stop;
        }
    }
    (replica.state_frontiers() == *version).then_some(replica)
}

pub(crate) struct PreviewSnapshot {
    layers: Vec<(SublayerId, LoroDoc, Frontiers)>,
    external: Vec<(String, Self)>,
}

impl PreviewSnapshot {
    pub(crate) fn take(stage: &Stage) -> Self {
        Self {
            layers: stage
                .sublayers()
                .map(|layer| {
                    let doc = layer.doc();
                    (layer.id().clone(), doc.clone(), doc.state_frontiers())
                })
                .collect(),
            external: stage
                .attached_projects()
                .map(|key| {
                    (
                        key.to_owned(),
                        Self::take(stage.attached_project(key).unwrap()),
                    )
                })
                .collect(),
        }
    }

    /// Stable across reopening the same project. Includes linked project versions.
    pub(crate) fn disk_revision(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut state = std::collections::hash_map::DefaultHasher::new();
        for (id, _, frontiers) in &self.layers {
            id.hash(&mut state);
            let mut ids: Vec<_> = frontiers.iter().map(|id| (id.peer, id.counter)).collect();
            ids.sort_unstable();
            ids.hash(&mut state);
        }
        for (name, project) in &self.external {
            name.hash(&mut state);
            project.disk_revision().hash(&mut state);
        }
        state.finish()
    }

    /// Whether `other` holds the same versions of the same documents: a
    /// stage restored from one is the other's too.
    pub(crate) fn same_version(&self, other: &Self) -> bool {
        self.layers.len() == other.layers.len()
            && self.external.len() == other.external.len()
            && self
                .layers
                .iter()
                .zip(&other.layers)
                .all(|(a, b)| a.0 == b.0 && a.1.peer_id() == b.1.peer_id() && a.2 == b.2)
            && self
                .external
                .iter()
                .zip(&other.external)
                .all(|(a, b)| a.0 == b.0 && a.1.same_version(&b.1))
    }

    /// Brings `stage`, restored from `base`, to this snapshot's version by
    /// importing only the operations in between: on a large project a
    /// restore takes seconds, an edit's operations milliseconds. `Ok(None)`
    /// when that cannot be done (other documents, or not a later version);
    /// after an error `stage` must be restored again.
    pub(crate) fn update(
        &self,
        base: &Self,
        stage: &mut Stage,
    ) -> Result<Option<Vec<bae_model::StageEvent>>, String> {
        use bae_model::loro::IdSpan;
        let same_docs = self.layers.len() == base.layers.len()
            && self.external.len() == base.external.len()
            && self
                .layers
                .iter()
                .zip(&base.layers)
                .all(|(a, b)| a.0 == b.0 && a.1.peer_id() == b.1.peer_id())
            && self
                .external
                .iter()
                .zip(&base.external)
                .all(|(a, b)| a.0 == b.0 && a.1.same_version(&b.1));
        if !same_docs {
            return Ok(None);
        }
        let mut updates = Vec::new();
        for ((id, live, to), (_, _, from)) in self.layers.iter().zip(&base.layers) {
            if to == from {
                continue;
            }
            let (Some(to_vv), Some(from_vv)) =
                (live.frontiers_to_vv(to), live.frontiers_to_vv(from))
            else {
                return Ok(None);
            };
            if !matches!(from_vv.partial_cmp(&to_vv), Some(std::cmp::Ordering::Less)) {
                return Ok(None);
            }
            let spans: Vec<IdSpan> = to_vv
                .iter()
                .filter_map(|(peer, end)| {
                    let start = from_vv.get(peer).copied().unwrap_or(0);
                    (*end > start).then(|| IdSpan::new(*peer, start, *end))
                })
                .collect();
            let bytes = live
                .export(ExportMode::updates_in_range(spans))
                .map_err(|e| e.to_string())?;
            updates.push((id, to, bytes));
        }
        let mut events = Vec::with_capacity(updates.len());
        for (id, to, bytes) in updates {
            events.push(
                stage
                    .import_updates(id, &bytes)
                    .map_err(|e| e.to_string())?,
            );
            let reached = stage.sublayer(id).map(|l| l.doc().state_frontiers());
            if reached.as_ref() != Some(to) {
                return Err(format!("{id:?} did not reach the snapshot's version"));
            }
        }
        Ok(Some(events))
    }

    /// The stage at this snapshot's version, through the shared
    /// [`Replicas`]: after the first restore, the live documents are only
    /// asked for new operations. The replicas stay locked only while the
    /// states are read, not while the stage is built from them (seconds on
    /// a large project), so two renderers restoring at once barely wait.
    pub(crate) fn restore(&self) -> Result<Stage, String> {
        let states = self.states_with(&mut Replicas::shared())?;
        states.build()
    }

    /// [`Self::restore`] through other replicas.
    #[cfg(test)]
    pub(crate) fn restore_with(&self, replicas: &mut Replicas) -> Result<Stage, String> {
        self.states_with(replicas)?.build()
    }

    fn states_with(&self, replicas: &mut Replicas) -> Result<States, String> {
        let mut used = Vec::new();
        let states = self.states(replicas, &mut used);
        // Documents of closed projects.
        replicas
            .docs
            .retain(|key, (_, at)| used.contains(key) || at.elapsed() < KEEP);
        states
    }

    fn states(
        &self,
        replicas: &mut Replicas,
        used: &mut Vec<(SublayerId, PeerID)>,
    ) -> Result<States, String> {
        let layers = self
            .layers
            .iter()
            .map(|(id, doc, version)| {
                used.push((id.clone(), doc.peer_id()));
                Ok((id.clone(), replicas.state(id, doc, version)?))
            })
            .collect::<Result<_, String>>()?;
        let external = self
            .external
            .iter()
            .map(|(name, project)| Ok((name.clone(), project.states(replicas, used)?)))
            .collect::<Result<_, String>>()?;
        Ok(States { layers, external })
    }
}

/// The exported states of a snapshot's documents and of the projects it
/// references.
struct States {
    layers: Vec<(SublayerId, LayerCopy)>,
    external: Vec<(String, States)>,
}

impl States {
    fn build(self) -> Result<Stage, String> {
        let layers = self
            .layers
            .into_iter()
            .map(|(id, copy)| match copy {
                LayerCopy::Doc(doc) => Ok(Sublayer::from_doc(id, doc)),
                LayerCopy::State(bytes) => {
                    Sublayer::from_snapshot(id, &bytes).map_err(|e| e.to_string())
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut stage = Stage::from_sublayers(layers).map_err(|e| e.to_string())?;
        for (name, project) in self.external {
            stage.attach_project(name, project.build()?);
        }
        Ok(stage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::PrimPath;

    /// Restoring through replicas gives each snapshot's own version: after
    /// later edits, also for a snapshot taken before them.
    #[test]
    fn replicas_restore_each_snapshot_version() {
        let mut stage = Stage::new();
        let mut reg = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let comp = reg
            .execute(
                &mut stage,
                &author,
                "comp.create",
                serde_json::json!({"name": "A"}),
            )
            .unwrap()
            .output;
        let comp = PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
        let rename = |stage: &mut Stage, name: &str| {
            reg.execute(
                stage,
                &author,
                "attr.set",
                serde_json::json!({"path": comp, "attr": "name",
                                   "value": {"type": "string", "value": name}}),
            )
            .unwrap();
        };
        let name = |stage: &Stage| bae_motion::query::display_name_of(stage, &comp);
        // Through replicas, whatever the size.
        let mut replicas = Replicas {
            copy_ops: 0,
            ..Replicas::default()
        };
        let first = PreviewSnapshot::take(&stage);
        assert_eq!(name(&first.restore_with(&mut replicas).unwrap()), "A");
        rename(&mut stage, "B");
        let second = PreviewSnapshot::take(&stage);
        rename(&mut stage, "C");
        assert_eq!(name(&second.restore_with(&mut replicas).unwrap()), "B");
        assert_eq!(name(&first.restore_with(&mut replicas).unwrap()), "A");
        let third = PreviewSnapshot::take(&stage);
        assert_eq!(name(&third.restore_with(&mut replicas).unwrap()), "C");
        assert_eq!(name(&third.restore().unwrap()), "C");
        assert!(third.same_version(&PreviewSnapshot::take(&stage)));
        assert!(!second.same_version(&third));
        // From the first version to the third by importing what was added.
        let mut restored = first.restore().unwrap();
        let events = third.update(&first, &mut restored).unwrap().unwrap();
        assert_eq!(name(&restored), "C");
        assert!(events.iter().any(|e| e.touches(&comp)));
        assert!(
            first.update(&third, &mut restored).unwrap().is_none(),
            "not a later version"
        );
    }

    /// A small document is copied for each restore, a range at a time, and
    /// keeps no replica; the restored stage has a document of its own.
    #[test]
    fn small_documents_are_copied_for_each_restore() {
        let mut stage = Stage::new();
        let mut reg = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let author = bae_model::AuthorId::new("user:test").unwrap();
        reg.execute(
            &mut stage,
            &author,
            "comp.create",
            serde_json::json!({"name": "A"}),
        )
        .unwrap();
        let snapshot = PreviewSnapshot::take(&stage);
        let mut replicas = Replicas::default();
        let restored = snapshot.restore_with(&mut replicas).unwrap();
        assert!(replicas.docs.is_empty());
        let (id, live, version) = &snapshot.layers[0];
        let copy = restored.sublayer(id).unwrap().doc();
        assert_eq!(&copy.state_frontiers(), version);
        assert_ne!(copy.peer_id(), live.peer_id(), "a document of its own");
        assert_eq!(
            bae_motion::query::comps(&restored).len(),
            bae_motion::query::comps(&stage).len()
        );
    }
}
