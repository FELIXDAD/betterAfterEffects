//! Going back from the Activity Log (spec 5.8): the project put back the way
//! it was before an entry ([`go_back`]), or one entry taken back alone
//! ([`undo_one`]). Either is one new edit by whoever does it: history is not
//! rewritten, collaborators receive it like any other edit, undo takes it
//! back, and it is listed in the activity itself (its label starts with
//! [`GO_BACK_LABEL`] or [`UNDO_ONE_LABEL`]).

use bae_model::ColdSort as _;
use std::collections::BTreeMap;

use bae_model::loro::{Counter, ID, IdSpan, Lamport, LoroDoc, TreeID, VersionVector};
use bae_model::{AuthorId, ModelError, Op, PrimPath, Stage, StageEvent, Sublayer, SublayerId};
use rustc_hash::FxHashSet;

use super::{Activity, Entry, What};
use crate::SyncError;
use crate::history::{ProjectVersion, RevertScope, layer_at, restore_name, revert};
use crate::ops::{Target, Walker};

/// Start of the label of [`go_back`]: `go back to before “<what>”`, what
/// the entry did as the person going back read it.
pub const GO_BACK_LABEL: &str = "go back to before ";
/// Start of the label of [`undo_one`]: `undo one edit “<what>”`.
pub const UNDO_ONE_LABEL: &str = "undo one edit ";

/// Whether a commit label is one of going back or taking one entry back.
pub fn is_going_back(label: Option<&str>) -> bool {
    label.is_some_and(|l| l.starts_with(GO_BACK_LABEL) || l.starts_with(UNDO_ONE_LABEL))
}

impl Activity {
    /// The project as it was before `entry` (read by [`Activity::update`]
    /// from this `stage`): in each sublayer, the ops older (by Lamport time)
    /// than its first edit listed at or after the entry's first one.
    ///
    /// Every edit listed from the entry on is left out, and nothing an op
    /// left in depends on is (a Lamport cut is closed under causality). An
    /// edit made at the same time somewhere else, offline or not yet
    /// received when the entry was made, can be newer by Lamport time than
    /// an edit listed after it: it is left out too.
    pub fn before(&self, stage: &Stage, entry: &Entry) -> ProjectVersion {
        let key = (entry.first_at, entry.first.1, entry.first.0);
        let mut cut: BTreeMap<&SublayerId, Lamport> = BTreeMap::new();
        for c in &self.commits {
            if (c.at, c.lamport, c.id) >= key {
                let l = cut.entry(&c.sublayer).or_insert(c.lamport);
                *l = (*l).min(c.lamport);
            }
        }
        let sublayers = stage
            .layer_stack()
            .iter()
            .map(|id| {
                let layer = stage.sublayer(id).expect("in stack");
                let vv = match cut.get(id) {
                    Some(&l) => older_than(layer.doc(), l),
                    None => layer.version(),
                };
                (id.clone(), vv)
            })
            .collect();
        ProjectVersion { sublayers }
    }

    /// The entry (of [`Activity::entries`]) whose first edit is the op
    /// `first` of `sublayer`.
    pub fn find(&mut self, sublayer: &SublayerId, first: ID) -> Option<Entry> {
        self.entries()
            .into_iter()
            .find(|e| e.sublayer == *sublayer && e.first.0 == first)
    }
}

/// The ops of `doc` older than Lamport time `lamport`.
fn older_than(doc: &LoroDoc, lamport: Lamport) -> VersionVector {
    let mut vv = VersionVector::new();
    for (&peer, &end) in doc.oplog_vv().iter() {
        let mut at: Counter = 0;
        while at < end {
            let Some(change) = doc.get_change(ID::new(peer, at)) else {
                break;
            };
            let start = change.id.counter;
            let len = Counter::try_from(change.len).unwrap_or(Counter::MAX);
            // A change's ops have consecutive Lamport times from its own.
            let room =
                Counter::try_from(lamport.saturating_sub(change.lamport)).unwrap_or(Counter::MAX);
            if room < len {
                at = start + room;
                break;
            }
            at = start + len;
        }
        if at > 0 {
            vv.insert(peer, at);
        }
    }
    vv
}

/// Put the whole project back the way it was before `entry`
/// ([`Activity::before`]), as one undoable edit by `author` labeled `label`
/// (it starts with [`GO_BACK_LABEL`]). `activity` has read `stage`.
pub fn go_back(
    stage: &mut Stage,
    author: &AuthorId,
    label: &str,
    activity: &Activity,
    entry: &Entry,
) -> Result<StageEvent, SyncError> {
    let to = activity.before(stage, entry);
    revert(stage, author, label, &to, &RevertScope::Project)
}

/// The version [`go_back`] (`only`: [`undo_one`]) of `entry` goes back to,
/// for `crate::history::prepare_revert` to make on another thread first:
/// the project before the entry, or the entry's sublayer as its author saw
/// it right before it. `activity` has read `stage`.
pub fn rollback_version(
    stage: &Stage,
    activity: &Activity,
    entry: &Entry,
    only: bool,
) -> Result<ProjectVersion, SyncError> {
    if !only {
        return Ok(activity.before(stage, entry));
    }
    let live = stage
        .sublayer(&entry.sublayer)
        .ok_or_else(|| ModelError::UnknownSublayer(entry.sublayer.clone()))?;
    let seen = seen_before(live.doc(), entry)?;
    Ok(ProjectVersion {
        sublayers: [(entry.sublayer.clone(), seen)].into(),
    })
}

/// What `entry`'s author saw right before it, in its sublayer.
fn seen_before(doc: &LoroDoc, entry: &Entry) -> Result<VersionVector, SyncError> {
    let first = doc
        .get_change(entry.first.0)
        .ok_or_else(|| SyncError::VersionNotAvailable(entry.sublayer.clone()))?;
    Ok(doc.frontiers_to_vv(&first.deps).unwrap_or_default())
}

/// Whether [`undo_one`] takes `entry` back alone: properties of one prim
/// changed, prims made or prims deleted. A move or other edits of a prim
/// only go back with everything after them ([`go_back`]).
pub fn can_undo_one(entry: &Entry) -> bool {
    matches!(
        entry.what,
        What::Changed { .. }
            | What::ChangedSeveral { .. }
            | What::Created { .. }
            | What::Deleted { .. }
    )
}

/// The entries after `entry` in `entries` (newest first, as
/// [`Activity::entries`] lists them) that [`undo_one`] of it overwrites:
/// later changes of the properties it changed, or later edits of the prims
/// it made and of anything in them (they are deleted with them).
pub fn overwritten<'e>(stage: &Stage, entries: &'e [Entry], entry: &Entry) -> Vec<&'e Entry> {
    let Some(at) = entries
        .iter()
        .position(|e| e.sublayer == entry.sublayer && e.first.0 == entry.first.0)
    else {
        return Vec::new();
    };
    let later = entries[..at]
        .iter()
        .filter(|e| e.sublayer == entry.sublayer);
    match &entry.what {
        What::Changed { node, attr, .. } => later
            .filter(|e| changes(e, *node, std::slice::from_ref(attr)))
            .collect(),
        What::ChangedSeveral { node, attrs } => {
            later.filter(|e| changes(e, *node, attrs)).collect()
        }
        What::Created { .. } => {
            let Some(live) = stage.sublayer(&entry.sublayer) else {
                return Vec::new();
            };
            let made: Vec<PrimPath> = made_and_deleted(live.doc(), entry)
                .0
                .into_iter()
                .filter_map(|n| live.node_path(n).cloned())
                .collect();
            later
                .filter(|e| {
                    live.node_path(e.what.node())
                        .is_some_and(|p| made.iter().any(|m| m.is_prefix_of(p)))
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Whether entry `e` changes one of `attrs` of `node`.
fn changes(e: &Entry, node: TreeID, attrs: &[String]) -> bool {
    match &e.what {
        What::Changed { node: n, attr, .. } => *n == node && attrs.contains(attr),
        What::ChangedSeveral { node: n, attrs: a } => {
            *n == node && a.iter().any(|x| attrs.contains(x))
        }
        _ => false,
    }
}

/// Take back `entry` alone ([`can_undo_one`]), as one undoable edit by
/// `author` labeled `label` (it starts with [`UNDO_ONE_LABEL`]), in the
/// entry's sublayer only: the properties it changed get the opinions they
/// had right before it (later changes of them are overwritten:
/// [`overwritten`]); the prims it made are deleted; the prims it deleted are
/// restored where they were, with everything that was in them (a sibling
/// with the name since: the restored one gets its collision suffix).
pub fn undo_one(
    stage: &mut Stage,
    author: &AuthorId,
    label: &str,
    entry: &Entry,
) -> Result<StageEvent, SyncError> {
    let ops = undo_ops(stage, entry)?;
    let sublayer = entry.sublayer.clone();
    // Like undo, it restores locked layers too.
    let (_, event) = stage.transact(author, label, |tx| {
        tx.allow_locked(|tx| {
            tx.restoring(|tx| {
                for op in ops {
                    tx.apply_to(&sublayer, op)?;
                }
                Ok::<_, ModelError>(())
            })
        })?;
        Ok::<_, SyncError>(())
    })?;
    Ok(event)
}

/// The ops of [`undo_one`].
fn undo_ops(stage: &Stage, entry: &Entry) -> Result<Vec<Op>, SyncError> {
    let live = stage
        .sublayer(&entry.sublayer)
        .ok_or_else(|| ModelError::UnknownSublayer(entry.sublayer.clone()))?;
    let doc = live.doc();
    let seen = seen_before(doc, entry)?;
    let past = layer_at(live, &seen)?;
    let past = past.get();
    let mut ops = Vec::new();
    match &entry.what {
        What::Changed { node, attr, .. } => {
            set_back(live, past, *node, std::slice::from_ref(attr), &mut ops)?;
        }
        What::ChangedSeveral { node, attrs } => set_back(live, past, *node, attrs, &mut ops)?,
        What::Created { .. } => {
            let mut paths: Vec<PrimPath> = made_and_deleted(doc, entry)
                .0
                .into_iter()
                .filter_map(|n| live.node_path(n).cloned())
                .collect();
            paths.cold_sort();
            let mut gone: Vec<PrimPath> = Vec::new();
            for path in paths {
                if !gone.iter().any(|g| g.is_prefix_of(&path)) {
                    ops.push(Op::DeletePrim { path: path.clone() });
                    gone.push(path);
                }
            }
        }
        What::Deleted { .. } => restore(live, past, &made_and_deleted(doc, entry).1, &mut ops)?,
        What::Moved { .. } | What::Edited { .. } => return Err(SyncError::CannotUndoOne),
    }
    Ok(ops)
}

/// `attrs` of `node` set back to their opinions in `past`.
fn set_back(
    live: &Sublayer,
    past: &Sublayer,
    node: TreeID,
    attrs: &[String],
    ops: &mut Vec<Op>,
) -> Result<(), SyncError> {
    let now = live
        .node_path(node)
        .cloned()
        .ok_or(SyncError::UndoTargetGone)?;
    let then = past.node_path(node);
    for attr in attrs {
        let spec = then.and_then(|p| past.attr(p, attr)).cloned();
        if live.attr(&now, attr) != spec.as_ref() {
            ops.push(Op::SetAttr {
                path: now.clone(),
                attr: attr.clone(),
                spec,
            });
        }
    }
    Ok(())
}

/// The deleted prims `deleted` restored from `past` where they were: the
/// top-most ones (the rest come with them), each under its parent's prim
/// now, at its old position.
fn restore(
    live: &Sublayer,
    past: &Sublayer,
    deleted: &[TreeID],
    ops: &mut Vec<Op>,
) -> Result<(), SyncError> {
    let mut tops: Vec<(PrimPath, TreeID)> = deleted
        .iter()
        .filter_map(|&n| Some((past.node_path(n)?.clone(), n)))
        .collect();
    tops.cold_sort();
    let mut kept: Vec<(PrimPath, TreeID)> = Vec::new();
    for (path, node) in tops {
        if !kept.iter().any(|(k, _)| k.is_prefix_of(&path)) && live.node_path(node).is_none() {
            kept.push((path, node));
        }
    }
    let mut taken: BTreeMap<PrimPath, FxHashSet<String>> = BTreeMap::new();
    for (old, node) in kept {
        let old_parent = old.parent().unwrap_or_else(PrimPath::root);
        let parent = if old_parent.is_root() {
            PrimPath::root()
        } else {
            past.node_id(&old_parent)
                .and_then(|p| live.node_path(p).cloned())
                .ok_or(SyncError::UndoParentGone)?
        };
        let names = taken.entry(parent.clone()).or_insert_with(|| {
            live.children(&parent)
                .iter()
                .map(|c| c.name().to_owned())
                .collect()
        });
        let name = restore_name(old.name(), node, names);
        let Some(tree) = past.subtree(&old) else {
            continue;
        };
        ops.push(Op::RestorePrim {
            path: parent.child(&name).map_err(ModelError::from)?,
            tree,
            index: past.child_index(&old),
        });
    }
    Ok(())
}

/// The prims `entry`'s edits made and deleted (tree nodes, in order).
fn made_and_deleted(doc: &LoroDoc, entry: &Entry) -> (Vec<TreeID>, Vec<TreeID>) {
    let (mut made, mut deleted): (Vec<(TreeID, Option<TreeID>)>, Vec<TreeID>) =
        (Vec::new(), Vec::new());
    let mut walker = Walker::new(doc);
    for &(peer, start, end) in &entry.spans {
        walker.walk(IdSpan::new(peer, start, end), |op| match op.target {
            Target::Create(n, parent) => made.push((n, parent)),
            Target::Delete(n) => deleted.push(n),
            _ => {}
        });
    }
    let top = made
        .iter()
        .filter(|(_, p)| !p.is_some_and(|p| made.iter().any(|(n, _)| *n == p)))
        .map(|(n, _)| *n)
        .collect();
    (top, deleted)
}
