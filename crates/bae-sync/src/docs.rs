//! [`DocSet`]: the documents a [`crate::SyncSession`] synchronizes.

use std::collections::BTreeMap;

use bae_model::loro::{ExportMode, LoroDoc, VersionVector};
use bae_model::{Stage, StageEvent};

use crate::error::SyncError;
use crate::protocol::DocKey;

/// Outcome of [`DocSet::import`].
#[derive(Debug)]
pub enum Imported {
    /// The set does not hold this document; the session buffers the data until it
    /// does (e.g. a sublayer a collaborator created that is not in the local stack
    /// yet).
    UnknownDoc,
    /// Imported. Stage documents report what changed.
    Done(Option<StageEvent>),
}

/// A set of Loro documents keyed by [`DocKey`] that a session can read versions
/// from, export from and import into.
///
/// Implemented for [`Stage`] (its sublayers), [`MemDocs`] (plain documents, used by
/// the hub relay) and by [`crate::history`] wrappers that add the history document.
pub trait DocSet {
    /// Keys of the documents this set synchronizes.
    fn doc_keys(&self) -> Vec<DocKey>;
    /// Version of `doc`, or `None` if the set does not hold it.
    fn version(&self, doc: &DocKey) -> Option<VersionVector>;
    /// Ops of `doc` not in `since`.
    fn export_updates(&self, doc: &DocKey, since: &VersionVector) -> Result<Vec<u8>, SyncError>;
    /// Full snapshot of `doc`, history included.
    fn export_snapshot(&self, doc: &DocKey) -> Result<Vec<u8>, SyncError>;
    /// Import updates or a snapshot of `doc`.
    fn import(&mut self, doc: &DocKey, data: &[u8]) -> Result<Imported, SyncError>;

    /// Whether `doc` is gone for good: a deleted branch's document (spec
    /// 5.7; branch IDs are never reused). A session does not offer, import
    /// or count it, and tells the transport to forget it once the remote
    /// lists it ([`crate::Transport::forget`]). The default: none is.
    fn retired(&self, doc: &DocKey) -> bool {
        let _ = doc;
        false
    }

    /// Import several payloads of `doc` at once; each comes with its version (the
    /// sender had every op up to it). The default imports them one by one,
    /// skipping payloads the document already contains, and merges the events.
    /// Implementations override it when one batch is cheaper (one mirror rebuild).
    fn import_batch(
        &mut self,
        doc: &DocKey,
        batch: &[(VersionVector, Vec<u8>)],
    ) -> Result<Imported, SyncError> {
        let mut merged: Option<StageEvent> = None;
        for (version, data) in batch {
            if self
                .version(doc)
                .is_some_and(|have| have.includes_vv(version))
            {
                continue;
            }
            match self.import(doc, data)? {
                Imported::UnknownDoc => return Ok(Imported::UnknownDoc),
                Imported::Done(Some(ev)) => match &mut merged {
                    Some(m) => m.changes.extend(ev.changes),
                    None => merged = Some(ev),
                },
                Imported::Done(None) => {}
            }
        }
        Ok(Imported::Done(merged))
    }
}

impl DocSet for Stage {
    fn doc_keys(&self) -> Vec<DocKey> {
        self.layer_stack().iter().map(DocKey::sublayer).collect()
    }

    fn version(&self, doc: &DocKey) -> Option<VersionVector> {
        Some(self.sublayer(doc.as_sublayer()?)?.version())
    }

    fn export_updates(&self, doc: &DocKey, since: &VersionVector) -> Result<Vec<u8>, SyncError> {
        Ok(stage_layer(self, doc)?.export_updates(since)?)
    }

    fn export_snapshot(&self, doc: &DocKey) -> Result<Vec<u8>, SyncError> {
        Ok(stage_layer(self, doc)?.export_snapshot()?)
    }

    fn import(&mut self, doc: &DocKey, data: &[u8]) -> Result<Imported, SyncError> {
        match doc.as_sublayer() {
            Some(id) if self.sublayer(id).is_some() => {
                Ok(Imported::Done(Some(self.import_updates(id, data)?)))
            }
            _ => Ok(Imported::UnknownDoc),
        }
    }

    /// One Loro batch import, one mirror rebuild, one event.
    fn import_batch(
        &mut self,
        doc: &DocKey,
        batch: &[(VersionVector, Vec<u8>)],
    ) -> Result<Imported, SyncError> {
        match doc.as_sublayer() {
            Some(id) if self.sublayer(id).is_some() => {
                let blobs: Vec<Vec<u8>> = batch.iter().map(|(_, d)| d.clone()).collect();
                Ok(Imported::Done(Some(self.import_updates_batch(id, &blobs)?)))
            }
            _ => Ok(Imported::UnknownDoc),
        }
    }
}

/// Where a sublayer someone else made goes in a stack that does not have it
/// yet (spec 2.5: the stack order is not synced). An agent's proposal layer
/// (`agent/…`, [`bae_model::SublayerId::is_agent_proposal`]) goes at the
/// strongest end, where the agent's own machine puts it, so its proposal
/// shows as it does there; among the proposal layers at that end, by ID, so
/// that machines that get several end with the same order. Any other goes
/// at the weakest end.
pub fn arriving_sublayer_index(stage: &Stage, id: &bae_model::SublayerId) -> usize {
    let stack = stage.layer_stack();
    if !id.is_agent_proposal() {
        return stack.len();
    }
    stack
        .iter()
        .take_while(|s| s.is_agent_proposal() && s.as_str() < id.as_str())
        .count()
}

/// [`arriving_sublayer_index`] in a project that follows a published layout
/// ([`crate::Layout`], someone who joined through a hub): a sublayer `order`
/// lists goes where `order` puts it among the sublayers there (before the
/// first it ranks after, else after the last it ranks before); one it does
/// not list, by the usual rule.
pub fn arriving_sublayer_index_in(
    stage: &Stage,
    id: &bae_model::SublayerId,
    order: &[bae_model::SublayerId],
) -> usize {
    let rank = |s: &bae_model::SublayerId| order.iter().position(|o| o == s);
    let Some(own) = rank(id) else {
        return arriving_sublayer_index(stage, id);
    };
    let stack = stage.layer_stack();
    if let Some(i) = stack.iter().position(|s| rank(s).is_some_and(|r| r > own)) {
        return i;
    }
    match stack.iter().rposition(|s| rank(s).is_some_and(|r| r < own)) {
        Some(i) => i + 1,
        None => arriving_sublayer_index(stage, id),
    }
}

/// Stack `stage`'s sublayers as `order` does: those it lists in its order,
/// those it does not where a sublayer that arrives goes (proposal layers on
/// top by ID, others at the bottom, in their order). Returns whether the
/// order changed.
pub fn follow_layout(
    stage: &mut Stage,
    order: &[bae_model::SublayerId],
) -> Result<bool, SyncError> {
    let current = stage.layer_stack().to_vec();
    let listed = order.iter().filter(|id| current.contains(id));
    let mut top: Vec<&bae_model::SublayerId> = current
        .iter()
        .filter(|id| !order.contains(id) && id.is_agent_proposal())
        .collect();
    top.sort();
    let bottom = current
        .iter()
        .filter(|id| !order.contains(id) && !id.is_agent_proposal());
    let wanted: Vec<bae_model::SublayerId> = top
        .into_iter()
        .chain(listed)
        .chain(bottom)
        .cloned()
        .collect();
    if wanted == current {
        return Ok(false);
    }
    for (i, id) in wanted.iter().enumerate() {
        stage.move_sublayer(id, i)?;
    }
    Ok(true)
}

fn stage_layer<'s>(stage: &'s Stage, doc: &DocKey) -> Result<&'s bae_model::Sublayer, SyncError> {
    doc.as_sublayer()
        .and_then(|id| stage.sublayer(id))
        .ok_or_else(|| SyncError::InvalidDocKey(doc.to_string()))
}

/// Plain Loro documents, created on demand for every key that arrives. The hub
/// relay stores the project this way; it never needs the prim mirror.
#[derive(Debug, Default)]
pub struct MemDocs {
    docs: BTreeMap<DocKey, LoroDoc>,
}

impl MemDocs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, doc: &DocKey) -> Option<&LoroDoc> {
        self.docs.get(doc)
    }

    /// Load a document from a snapshot (e.g. the hub's persisted state).
    pub fn load(&mut self, doc: DocKey, snapshot: &[u8]) -> Result<(), SyncError> {
        self.entry(doc).import(snapshot)?;
        Ok(())
    }

    fn entry(&mut self, doc: DocKey) -> &LoroDoc {
        self.docs.entry(doc).or_default()
    }

    /// Drop the documents of branches the history (`@history`, when held)
    /// says were deleted; they are not made again on import either
    /// ([`DocSet::retired`]). Returns those dropped. The relay calls it
    /// after each pump.
    pub fn drop_retired(&mut self) -> Vec<DocKey> {
        let retired: Vec<DocKey> = self
            .docs
            .keys()
            .filter(|doc| self.retired(doc))
            .cloned()
            .collect();
        for doc in &retired {
            self.docs.remove(doc);
        }
        retired
    }
}

impl DocSet for MemDocs {
    fn doc_keys(&self) -> Vec<DocKey> {
        self.docs.keys().cloned().collect()
    }

    fn version(&self, doc: &DocKey) -> Option<VersionVector> {
        Some(self.docs.get(doc)?.oplog_vv())
    }

    fn export_updates(&self, doc: &DocKey, since: &VersionVector) -> Result<Vec<u8>, SyncError> {
        let d = self
            .docs
            .get(doc)
            .ok_or_else(|| SyncError::InvalidDocKey(doc.to_string()))?;
        Ok(d.export(ExportMode::updates(since))?)
    }

    fn export_snapshot(&self, doc: &DocKey) -> Result<Vec<u8>, SyncError> {
        let d = self
            .docs
            .get(doc)
            .ok_or_else(|| SyncError::InvalidDocKey(doc.to_string()))?;
        Ok(d.export(ExportMode::Snapshot)?)
    }

    fn import(&mut self, doc: &DocKey, data: &[u8]) -> Result<Imported, SyncError> {
        if !self.retired(doc) {
            self.entry(doc.clone()).import(data)?;
        }
        Ok(Imported::Done(None))
    }

    fn retired(&self, doc: &DocKey) -> bool {
        match (doc.line_sublayer(), self.docs.get(&DocKey::History)) {
            (Some((crate::Line::Branch(id), _)), Some(history)) => {
                crate::history::deleted_branch(history, &id)
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use bae_model::{Stage, Sublayer, SublayerId};

    use super::arriving_sublayer_index;

    fn stage(ids: &[&str]) -> Stage {
        Stage::from_sublayers(
            ids.iter()
                .map(|id| Sublayer::new(SublayerId::new(id).unwrap()))
                .collect(),
        )
        .unwrap()
    }

    fn at(stack: &[&str], id: &str) -> usize {
        arriving_sublayer_index(&stage(stack), &SublayerId::new(id).unwrap())
    }

    /// Placed by a published layout: where it puts the sublayer among those
    /// there; one it does not list by the usual rule. Following it reorders
    /// what is there.
    #[test]
    fn a_published_layout_places_and_orders_sublayers() {
        let order: Vec<SublayerId> = ["notes", "agent/claude", "root"]
            .iter()
            .map(|s| SublayerId::new(s).unwrap())
            .collect();
        let at = |stack: &[&str], id: &str| {
            super::arriving_sublayer_index_in(&stage(stack), &SublayerId::new(id).unwrap(), &order)
        };
        assert_eq!(at(&["root"], "notes"), 0);
        assert_eq!(at(&["root"], "agent/claude"), 0);
        assert_eq!(at(&["agent/claude", "root"], "notes"), 0);
        assert_eq!(at(&["notes", "root"], "agent/claude"), 1);
        assert_eq!(at(&["notes", "agent/claude"], "root"), 2);
        assert_eq!(at(&["root"], "extra"), 1);
        let mut s = stage(&["agent/zed", "root", "agent/claude", "extra", "notes"]);
        assert!(super::follow_layout(&mut s, &order).unwrap());
        let got: Vec<&str> = s.layer_stack().iter().map(SublayerId::as_str).collect();
        assert_eq!(got, ["agent/zed", "notes", "agent/claude", "root", "extra"]);
        assert!(!super::follow_layout(&mut s, &order).unwrap());
    }

    /// A proposal layer at the strongest end, among the others by ID; any
    /// other sublayer at the weakest end. Two machines that each made one
    /// proposal layer and got the other's end with the same order.
    #[test]
    fn proposal_layers_arrive_on_top_by_id_others_below() {
        assert_eq!(at(&["root"], "agent/claude"), 0);
        assert_eq!(at(&["root"], "notes"), 1);
        assert_eq!(at(&["agent/b", "root"], "agent/a"), 0);
        assert_eq!(at(&["agent/a", "root"], "agent/b"), 1);
        assert_eq!(at(&["agent/a", "agent/c", "root"], "agent/b"), 1);
        assert_eq!(at(&["agent/a", "root"], "notes"), 2);
        // A proposal layer below another layer (moved there by someone)
        // does not count: the new one still goes on top.
        assert_eq!(at(&["root", "agent/a"], "agent/b"), 0);
        for (here, there) in [("agent/a", "agent/b"), ("agent/b", "agent/a")] {
            let mut s = stage(&[here, "root"]);
            let id = SublayerId::new(there).unwrap();
            let i = arriving_sublayer_index(&s, &id);
            s.insert_sublayer(Sublayer::new(id), i).unwrap();
            let order: Vec<&str> = s.layer_stack().iter().map(SublayerId::as_str).collect();
            assert_eq!(order, ["agent/a", "agent/b", "root"]);
        }
    }
}
