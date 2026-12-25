//! [`DocSet`]: the documents a [`crate::SyncSession`] synchronizes.

use bae_model::ColdSort as _;
use std::collections::{BTreeMap, BTreeSet};

use bae_model::loro::{ExportMode, LoroDoc, VersionVector};
use bae_model::{Stage, StageEvent, Sublayer, SublayerId};

use crate::error::SyncError;
use crate::history::Placements;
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
    /// The Loro document of `doc` (a handle to it), for a snapshot exported on
    /// another thread while it is edited ([`crate::Transport::send_snapshot_of`]).
    /// The default, `None`: only [`export_snapshot`](Self::export_snapshot).
    fn document(&self, doc: &DocKey) -> Option<LoroDoc> {
        let _ = doc;
        None
    }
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

    fn document(&self, doc: &DocKey) -> Option<LoroDoc> {
        Some(self.sublayer(doc.as_sublayer()?)?.doc().clone())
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
/// yet when its creator recorded no place for it (an older build made it;
/// spec 2.5: the stack order is not synced, [`add_arriving_sublayers`]). An
/// agent's proposal layer (`agent/…`,
/// [`bae_model::SublayerId::is_agent_proposal`]) goes at the strongest end,
/// where the agent's own machine puts it, so its proposal shows as it does
/// there; among the proposal layers at that end, by ID, so that machines
/// that get several end with the same order. Any other goes at the weakest
/// end.
pub fn arriving_sublayer_index(stage: &Stage, id: &SublayerId) -> usize {
    arriving_index(stage.layer_stack(), id)
}

fn arriving_index(stack: &[SublayerId], id: &SublayerId) -> usize {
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
pub fn arriving_sublayer_index_in(stage: &Stage, id: &SublayerId, order: &[SublayerId]) -> usize {
    arriving_index_in(stage.layer_stack(), id, order)
}

fn arriving_index_in(stack: &[SublayerId], id: &SublayerId, order: &[SublayerId]) -> usize {
    let rank = |s: &SublayerId| order.iter().position(|o| o == s);
    let Some(own) = rank(id) else {
        return arriving_index(stack, id);
    };
    if let Some(i) = stack.iter().position(|s| rank(s).is_some_and(|r| r > own)) {
        return i;
    }
    match stack.iter().rposition(|s| rank(s).is_some_and(|r| r < own)) {
        Some(i) => i + 1,
        None => arriving_index(stack, id),
    }
}

/// Where `id` goes in `stack` by the place its creator recorded
/// ([`crate::Placement`]): right under the sublayer that was above it (at
/// the top if none was), past the sublayers there placed after it; if that
/// one is not here, right over the one that was below it, the same way.
/// `None`: no place recorded, or neither of the two is here.
///
/// Placed after it means a higher `(seq, ID)`: one placed knowing of it (a
/// higher seq), or placed at the same spot at the same time. Every machine
/// with the same stack that gets the same sublayers, in any order, ends
/// with the same stack, and the creator's is that stack: its sublayer was
/// numbered after every one it knew of (the insertion rule of a replicated
/// growable array). Sublayers with no place recorded rank before all others.
fn placed_index(stack: &[SublayerId], id: &SublayerId, placements: &Placements) -> Option<usize> {
    let place = placements.get(id)?;
    let own = (place.seq, id);
    let later = |s: &SublayerId| placements.get(s).is_some_and(|p| (p.seq, s) > own);
    let at = |s: &SublayerId| stack.iter().position(|o| o == s);
    let under = match &place.above {
        None => Some(0),
        Some(above) => at(above).map(|i| i + 1),
    };
    if let Some(mut i) = under {
        while i < stack.len() && later(&stack[i]) {
            i += 1;
        }
        return Some(i);
    }
    let mut i = match &place.below {
        None => stack.len(),
        Some(below) => at(below)?,
    };
    while i > 0 && later(&stack[i - 1]) {
        i -= 1;
    }
    Some(i)
}

/// The places to record ([`crate::History::place`], spec 2.5) for the
/// sublayers of `stack` that were made here and have none yet (`made`),
/// strongest first, to record in that order: each under the sublayer right
/// above it in `stack` and over the nearest one below it that is not among
/// them. Returns `(sublayer, above, below)`.
pub fn places_to_record(
    stack: &[SublayerId],
    made: impl Fn(&SublayerId) -> bool,
) -> Vec<(SublayerId, Option<SublayerId>, Option<SublayerId>)> {
    stack
        .iter()
        .enumerate()
        .filter(|(_, id)| made(id))
        .map(|(i, id)| {
            let above = i.checked_sub(1).map(|j| stack[j].clone());
            let below = stack[i + 1..].iter().find(|s| !made(s)).cloned();
            (id.clone(), above, below)
        })
        .collect()
}

/// What [`add_arriving_sublayers`] did.
#[derive(Debug, Default)]
pub struct Arrivals {
    /// Sublayers added to the stack.
    pub added: Vec<SublayerId>,
    /// The stack changed (sublayers added, or one placed again).
    pub changed: bool,
    /// Sublayers the stage would not take (an ID it refuses next to the
    /// ones it has), with why.
    pub refused: Vec<(SublayerId, SyncError)>,
}

/// Add the sublayers `arrived` (others made them; those `stage` has are
/// left alone) to the stack where they go (spec 2.5): where `followed`, the
/// layout taken when joining through a hub, puts them if it lists them;
/// else where their creators recorded putting them (`placements`,
/// [`placed_index`]), in the order they were placed; else by
/// [`arriving_sublayer_index`]. Those with no place recorded yet are noted
/// in `unplaced`: the history may come after the sublayer, and once their
/// place is here a later call moves them there.
pub fn add_arriving_sublayers(
    stage: &mut Stage,
    arrived: &[SublayerId],
    unplaced: &mut BTreeSet<SublayerId>,
    placements: &Placements,
    followed: Option<&[SublayerId]>,
) -> Arrivals {
    unplaced.retain(|id| stage.sublayer(id).is_some());
    let ready: BTreeSet<SublayerId> = unplaced
        .iter()
        .filter(|id| placements.contains_key(*id))
        .cloned()
        .collect();
    unplaced.retain(|id| !ready.contains(id));
    let mut coming: Vec<SublayerId> = arrived
        .iter()
        .filter(|id| stage.sublayer(id).is_none())
        .chain(&ready)
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut out = Arrivals::default();
    if coming.is_empty() {
        return out;
    }
    // A sublayer placed knowing of another (by its creator's numbering)
    // goes after it; those with no place last.
    coming
        .cold_sort_by_cached_key(|id| (placements.get(id).map_or(u64::MAX, |p| p.seq), id.clone()));
    let before = stage.layer_stack().to_vec();
    let mut order: Vec<SublayerId> = before
        .iter()
        .filter(|id| !ready.contains(*id))
        .cloned()
        .collect();
    for id in coming {
        let at = match followed.filter(|o| o.contains(&id)) {
            Some(followed) => arriving_index_in(&order, &id, followed),
            None => placed_index(&order, &id, placements).unwrap_or_else(|| {
                if !placements.contains_key(&id) {
                    unplaced.insert(id.clone());
                }
                arriving_index(&order, &id)
            }),
        };
        order.insert(at, id);
    }
    let mut i = 0;
    for id in order {
        let done = if stage.sublayer(&id).is_none() {
            stage
                .insert_sublayer(Sublayer::new(id.clone()), i)
                .map(|_| out.added.push(id.clone()))
        } else if stage.layer_stack().get(i) != Some(&id) {
            stage.move_sublayer(&id, i).map(drop)
        } else {
            Ok(())
        };
        match done {
            Ok(()) => i += 1,
            Err(error) => {
                unplaced.remove(&id);
                out.refused.push((id, error.into()));
            }
        }
    }
    out.changed = stage.layer_stack() != before;
    out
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
    top.cold_sort();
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

    fn ids(stack: &[&str]) -> Vec<SublayerId> {
        stack.iter().map(|s| SublayerId::new(s).unwrap()).collect()
    }

    fn names(stage: &Stage) -> Vec<&str> {
        stage.layer_stack().iter().map(SublayerId::as_str).collect()
    }

    /// Someone made a sublayer here: record its place, as the app does
    /// before its next pump.
    fn make(stage: &mut Stage, history: &mut crate::History, id: &str, at: usize) {
        let id = SublayerId::new(id).unwrap();
        stage.create_sublayer(id.clone(), at).unwrap();
        let who = bae_model::AuthorId::new("user:test").unwrap();
        let places = super::places_to_record(stage.layer_stack(), |s| *s == id);
        for (id, above, below) in places {
            assert!(
                history
                    .place(&who, &id, above.as_ref(), below.as_ref())
                    .unwrap()
            );
        }
    }

    /// The sublayers someone made, as they come to `stage`.
    fn arrive(stage: &mut Stage, history: &crate::History, layers: &[&str]) {
        let mut unplaced = std::collections::BTreeSet::new();
        let out = super::add_arriving_sublayers(
            stage,
            &ids(layers),
            &mut unplaced,
            &history.placements(),
            None,
        );
        assert!(out.refused.is_empty() && unplaced.is_empty());
    }

    /// A sublayer made while shared goes where its creator has it: under
    /// the one above it there (on top if none was), else over the one below
    /// it; with neither here, by the usual rule. Several made at once are
    /// recorded strongest first, each under the one above it.
    #[test]
    fn a_recorded_place_puts_the_sublayer_where_its_creator_has_it() {
        let places = super::places_to_record(&ids(&["y", "x", "a", "z", "root"]), |s| {
            ["x", "y", "z"].contains(&s.as_str())
        });
        let id = |s: &str| SublayerId::new(s).unwrap();
        assert_eq!(
            places,
            [
                (id("y"), None, Some(id("a"))),
                (id("x"), Some(id("y")), Some(id("a"))),
                (id("z"), Some(id("a")), Some(id("root"))),
            ]
        );

        let mut history = crate::History::new();
        let mut alice = stage(&["notes", "root"]);
        make(&mut alice, &mut history, "top", 0);
        make(&mut alice, &mut history, "mid", 2);
        make(&mut alice, &mut history, "low", 4);
        make(&mut alice, &mut history, "agent/claude", 0);
        assert_eq!(
            names(&alice),
            ["agent/claude", "top", "notes", "mid", "root", "low"]
        );
        // The usual rule would put the first three at the bottom.
        let mut bob = stage(&["notes", "root"]);
        arrive(&mut bob, &history, &["low", "mid", "agent/claude", "top"]);
        assert_eq!(names(&bob), names(&alice));

        // The sublayer that was above it is gone here: over the one below.
        let mut carol = stage(&["notes", "root"]);
        arrive(&mut carol, &history, &["top"]);
        carol.remove_sublayer(&id("notes")).unwrap();
        arrive(&mut carol, &history, &["mid"]);
        assert_eq!(names(&carol), ["top", "mid", "root"]);
        // Neither is: the usual rule.
        let mut dave = stage(&["other"]);
        arrive(&mut dave, &history, &["mid"]);
        assert_eq!(names(&dave), ["other", "mid"]);
    }

    /// Two people each make sublayers at the same time, at the same spot and
    /// elsewhere; a third makes none. However the sublayers reach each of
    /// them (together, one by one, one person's first), all three end with
    /// the same stack, the one both makers have once they got the other's.
    #[test]
    fn sublayers_made_at_once_end_in_the_same_order_everywhere() {
        let base = ["notes", "root"];
        let mut alices = crate::History::new();
        let mut alice = stage(&base);
        make(&mut alice, &mut alices, "x", 0);
        make(&mut alice, &mut alices, "z", 2);
        let mut bobs = crate::History::new();
        let mut bob = stage(&base);
        make(&mut bob, &mut bobs, "y", 0);
        make(&mut bob, &mut bobs, "w", 1);
        let mut history = crate::History::new();
        for h in [&alices, &bobs] {
            history.import(&h.export_snapshot().unwrap()).unwrap();
        }
        arrive(&mut alice, &history, &["y", "w"]);
        arrive(&mut bob, &history, &["z"]);
        arrive(&mut bob, &history, &["x"]);
        assert_eq!(names(&alice), names(&bob));
        assert_eq!(names(&alice), ["y", "w", "x", "notes", "z", "root"]);
        for batches in [
            vec![vec!["x", "z", "y", "w"]],
            vec![vec!["x"], vec!["z"], vec!["y"], vec!["w"]],
            vec![vec!["y", "w"], vec!["x", "z"]],
            vec![vec!["y"], vec!["x"], vec!["w"], vec!["z"]],
        ] {
            let mut carol = stage(&base);
            for batch in batches {
                arrive(&mut carol, &history, &batch);
            }
            assert_eq!(names(&carol), names(&alice));
        }
    }

    /// A sublayer can come before the history that says where it goes: it
    /// goes by the usual rule, and where its creator has it once the
    /// history is here. Others' that never get a place stay.
    #[test]
    fn a_sublayer_whose_place_comes_later_moves_there() {
        let mut history = crate::History::new();
        let mut alice = stage(&["notes", "root"]);
        make(&mut alice, &mut history, "x", 0);
        let mut bob = stage(&["notes", "root"]);
        let mut unplaced = std::collections::BTreeSet::new();
        let out = super::add_arriving_sublayers(
            &mut bob,
            &ids(&["x", "old"]),
            &mut unplaced,
            &crate::Placements::new(),
            None,
        );
        assert!(out.changed);
        assert_eq!(out.added, ids(&["old", "x"]));
        assert_eq!(names(&bob), ["notes", "root", "old", "x"]);
        assert_eq!(unplaced, ids(&["old", "x"]).into_iter().collect());

        let out = super::add_arriving_sublayers(
            &mut bob,
            &[],
            &mut unplaced,
            &history.placements(),
            None,
        );
        assert!(out.changed && out.added.is_empty());
        assert_eq!(names(&bob), ["x", "notes", "root", "old"]);
        assert_eq!(unplaced, ids(&["old"]).into_iter().collect());
        let out = super::add_arriving_sublayers(
            &mut bob,
            &[],
            &mut unplaced,
            &history.placements(),
            None,
        );
        assert!(!out.changed);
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
