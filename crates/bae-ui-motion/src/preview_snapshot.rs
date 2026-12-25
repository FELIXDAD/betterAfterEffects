//! Captures immutable project versions for background rendering: each
//! sublayer's mirror (its prim specs, shared with the live sublayer, so
//! taking it copies only the indexes) with the document's version. A
//! background renderer builds its stage straight from the mirrors and moves
//! it to a later snapshot by swapping them in; no copy of a Loro document is
//! made or read. (Restoring from copies of the documents took 0.3-1.4 s after
//! opening a 1040-layer After Effects project, and playback waited for it.)

use bae_model::loro::{Frontiers, PeerID};
use bae_model::{Stage, Sublayer, SublayerId, SublayerMirror};

pub(crate) struct PreviewSnapshot {
    /// The stage's: one built from this is a copy of it as it was, and what the interface worked
    /// out for the stage is right for the copy, too ([`bae_anim::Evaluator`]).
    revision: u64,
    layers: Vec<Layer>,
    external: Vec<(String, Self)>,
}

/// One sublayer of a [`PreviewSnapshot`].
struct Layer {
    id: SublayerId,
    /// Which document it is (a project opened again has another one).
    peer: PeerID,
    /// The version of the document the mirror shows, and the dialog's preview
    /// it shows on top.
    version: (Frontiers, Option<u64>),
    mirror: SublayerMirror,
}

impl PreviewSnapshot {
    pub(crate) fn take(stage: &Stage) -> Self {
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
    pub(crate) fn disk_revision(&self) -> u64 {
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
    pub(crate) fn same_version(&self, other: &Self) -> bool {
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
    pub(crate) fn update(
        &self,
        base: &Self,
        stage: &mut Stage,
    ) -> Result<Option<Vec<bae_model::StageEvent>>, String> {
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
    pub(crate) fn restore(&self) -> Result<Stage, String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::PrimPath;

    fn stage_with_comp() -> (Stage, bae_model::CommandRegistry, PrimPath) {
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
        (stage, reg, comp)
    }

    fn rename(reg: &bae_model::CommandRegistry, stage: &mut Stage, comp: &PrimPath, name: &str) {
        let author = bae_model::AuthorId::new("user:test").unwrap();
        reg.execute(
            stage,
            &author,
            "attr.set",
            serde_json::json!({"path": comp, "attr": "name",
                               "value": {"type": "string", "value": name}}),
        )
        .unwrap();
    }

    /// Each snapshot restores its own version, also after later edits, and a
    /// restored stage moves to another snapshot's version by taking its
    /// mirrors, publishing what changed.
    #[test]
    fn snapshots_restore_and_update_their_own_versions() {
        let (mut stage, reg, comp) = stage_with_comp();
        let name = |stage: &Stage| bae_motion::query::display_name_of(stage, &comp);
        let first = PreviewSnapshot::take(&stage);
        assert_eq!(name(&first.restore().unwrap()), "A");
        rename(&reg, &mut stage, &comp, "B");
        let second = PreviewSnapshot::take(&stage);
        rename(&reg, &mut stage, &comp, "C");
        assert_eq!(name(&second.restore().unwrap()), "B");
        assert_eq!(name(&first.restore().unwrap()), "A");
        let third = PreviewSnapshot::take(&stage);
        assert_eq!(name(&third.restore().unwrap()), "C");
        assert!(third.same_version(&PreviewSnapshot::take(&stage)));
        assert!(!second.same_version(&third));
        let mut restored = first.restore().unwrap();
        let events = third.update(&first, &mut restored).unwrap().unwrap();
        assert_eq!(name(&restored), "C");
        assert!(events.iter().any(|e| e.touches(&comp)));
        // And back.
        first.update(&third, &mut restored).unwrap().unwrap();
        assert_eq!(name(&restored), "A");
    }

    /// A dialog's preview is a version of its own, for the renderer and for
    /// the frames kept on disk; afterwards the project's own is back.
    #[test]
    fn a_preview_is_its_own_version() {
        let (mut stage, reg, comp) = stage_with_comp();
        let name = |stage: &Stage| bae_motion::query::display_name_of(stage, &comp);
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let preview = |stage: &mut Stage, name: &str| {
            let mut params = serde_json::json!({"path": comp, "attr": "name",
                               "value": {"type": "string", "value": name}});
            params[bae_model::PREVIEW] = true.into();
            reg.execute(stage, &author, "attr.set", params).unwrap();
            PreviewSnapshot::take(stage)
        };
        let project = PreviewSnapshot::take(&stage);
        let first = preview(&mut stage, "P");
        let second = preview(&mut stage, "Q");
        let disk = [&project, &first, &second].map(PreviewSnapshot::disk_revision);
        assert!(disk[0] != disk[1] && disk[1] != disk[2] && disk[0] != disk[2]);
        let mut restored = project.restore().unwrap();
        for (from, to, shown) in [(&project, &first, "P"), (&first, &second, "Q")] {
            assert!(!to.same_version(from));
            to.update(from, &mut restored).unwrap().unwrap();
            assert_eq!(name(&restored), shown);
        }
        stage.end_preview().unwrap();
        let after = PreviewSnapshot::take(&stage);
        assert!(after.same_version(&project));
        assert_eq!(after.disk_revision(), disk[0]);
        after.update(&second, &mut restored).unwrap().unwrap();
        assert_eq!(name(&restored), "A");
    }

    /// A restored stage reads the snapshot's specs without a copy of the
    /// document, and edits made to the live stage afterwards do not reach it.
    #[test]
    fn restored_stages_share_specs_but_not_edits() {
        let (mut stage, reg, comp) = stage_with_comp();
        let snapshot = PreviewSnapshot::take(&stage);
        let restored = snapshot.restore().unwrap();
        let id = &snapshot.layers[0].id;
        assert_eq!(restored.sublayer(id).unwrap().doc().len_ops(), 0, "no copy");
        rename(&reg, &mut stage, &comp, "B");
        assert_eq!(bae_motion::query::display_name_of(&restored, &comp), "A");
        assert_eq!(bae_motion::query::display_name_of(&stage, &comp), "B");
    }
}
