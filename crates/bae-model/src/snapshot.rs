//! Captures immutable project versions for background rendering: each
//! sublayer's mirror (its prim specs, shared with the live sublayer, so
//! taking it copies only the indexes) with the document's version. A
//! background renderer builds its stage straight from the mirrors and moves
//! it to a later snapshot by swapping them in; no copy of a Loro document is
//! made or read. (Restoring from copies of the documents took 0.3-1.4 s after
//! opening a 1040-layer After Effects project, and playback waited for it.)

use loro::{Frontiers, PeerID};

use crate::{Stage, StageEvent, Sublayer, SublayerId, SublayerMirror};

/// A project as it was, for a thread of its own: taken in no time, whatever its size.
pub struct StageSnapshot {
    /// The stage's: one built from this is a copy of it as it was, and what the interface worked
    /// out for the stage is right for the copy, too.
    revision: u64,
    layers: Vec<Layer>,
    external: Vec<(String, Self)>,
}

/// One sublayer of a [`StageSnapshot`].
struct Layer {
    id: SublayerId,
    /// Which document it is (a project opened again has another one).
    peer: PeerID,
    /// The version of the document the mirror shows, and the dialog's preview
    /// it shows on top.
    version: (Frontiers, Option<u64>),
    mirror: SublayerMirror,
}

impl std::fmt::Debug for StageSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StageSnapshot")
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl StageSnapshot {
    /// The project as it is now.
    pub fn take(stage: &Stage) -> Self {
        Self {
            revision: stage.revision(),
            layers: stage
                .sublayers()
                .map(|layer| {
                    let doc = layer.doc();
                    Layer {
                        id: layer.id().clone(),
                        peer: doc.peer_id(),
                        version: (doc.state_frontiers(), layer.preview_edition()),
                        mirror: layer.mirror(),
                    }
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
    pub fn disk_revision(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut state = std::collections::hash_map::DefaultHasher::new();
        for layer in &self.layers {
            layer.id.hash(&mut state);
            let (version, preview) = &layer.version;
            // A preview's frames are not the project's (its number never
            // comes again).
            if let Some(preview) = preview {
                preview.hash(&mut state);
            }
            let mut ids: Vec<_> = version.iter().map(|id| (id.peer, id.counter)).collect();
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
    pub fn same_version(&self, other: &Self) -> bool {
        self.same_documents(other)
            && self
                .layers
                .iter()
                .zip(&other.layers)
                .all(|(a, b)| a.version == b.version)
    }

    /// The same sublayers of the same documents (any versions), and the same
    /// versions of the projects they reference.
    fn same_documents(&self, other: &Self) -> bool {
        self.layers.len() == other.layers.len()
            && self.external.len() == other.external.len()
            && self
                .layers
                .iter()
                .zip(&other.layers)
                .all(|(a, b)| a.id == b.id && a.peer == b.peer)
            && self
                .external
                .iter()
                .zip(&other.external)
                .all(|(a, b)| a.0 == b.0 && a.1.same_version(&b.1))
    }

    /// Brings `stage`, restored from `base`, to this snapshot's version: the
    /// mirrors of the sublayers that changed are swapped in, and what changed
    /// in them is published. `Ok(None)` when that cannot be done (other
    /// documents); after an error `stage` must be restored again.
    pub fn update(
        &self,
        base: &Self,
        stage: &mut Stage,
    ) -> Result<Option<Vec<StageEvent>>, String> {
        if !self.same_documents(base) {
            return Ok(None);
        }
        let mut events = Vec::new();
        for (layer, old) in self.layers.iter().zip(&base.layers) {
            if layer.version != old.version {
                events.push(
                    stage
                        .set_mirror(layer.mirror.clone())
                        .map_err(|e| e.to_string())?,
                );
            }
        }
        stage.is_copy_of(self.revision);
        Ok(Some(events))
    }

    /// The stage at this snapshot's version, built from its mirrors (and the
    /// projects it references from theirs).
    pub fn restore(&self) -> Result<Stage, String> {
        let layers = self
            .layers
            .iter()
            .map(|layer| Sublayer::from_mirror(layer.mirror.clone()))
            .collect();
        let mut stage = Stage::from_sublayers(layers).map_err(|e| e.to_string())?;
        for (name, project) in &self.external {
            stage.attach_project(name.clone(), project.restore()?);
        }
        stage.is_copy_of(self.revision);
        Ok(stage)
    }
}
