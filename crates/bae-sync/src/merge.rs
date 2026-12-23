//! Merging one line into another (`docs/spec/sync.md` §5.7).
//!
//! The lines share their history up to the fork, so the merge itself is a
//! Loro import of the source's ops into the target. Where both changed the
//! same element since they last met, Loro's order (Lamport) would pick the
//! value, which looks random to people; the merge decides instead (`Prefer`)
//! and writes the decision as one more commit, made after both sides' ops so
//! it wins. All of it is worked out on a copy of the target off the stage
//! thread ([`prepare_merge`]); [`apply_merge`] only imports the result.

use bae_model::loro::{TreeID, TreeParentId, VersionVector};
use bae_model::{AttrSpec, AuthorId, Edit, ModelError, Op, PrimPath, Stage, Sublayer, SublayerId};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::branch::Line;
use crate::conflicts::{Element, ElementValue};
use crate::error::SyncError;
use crate::history::{
    History, MergeRecord, PrimDiff, ProjectVersion, RevertScope, diff, layer_at, revert_edits,
};
use crate::lines::fork;
use crate::ops::{self, Target, Walker};

/// Which side's change stays where both changed the same thing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Prefer {
    /// The line being merged in (what merging it means).
    #[default]
    Source,
    /// The line merged into.
    Target,
}

/// Which side stays where: `prefer`, except the conflicts `each` names
/// (the merge dialog's choice per conflict).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MergeChoices {
    pub prefer: Prefer,
    pub each: Vec<(ConflictId, Prefer)>,
}

impl MergeChoices {
    /// The side `id` keeps.
    pub fn of(&self, id: &ConflictId) -> Prefer {
        self.each
            .iter()
            .find_map(|(c, p)| (c == id).then_some(*p))
            .unwrap_or(self.prefer)
    }
}

impl From<Prefer> for MergeChoices {
    fn from(prefer: Prefer) -> Self {
        MergeChoices {
            prefer,
            each: Vec::new(),
        }
    }
}

/// Names a conflict from one preview of a merge to the next.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConflictId {
    pub sublayer: SublayerId,
    pub node: TreeID,
    /// The element of a value conflict (`None`: the prim's place, or its
    /// deletion).
    pub element: Option<(String, Element)>,
}

/// What both lines changed in one prim since they last met.
#[derive(Clone, Debug, PartialEq)]
pub enum ConflictKind {
    /// The same element of an attribute (static value, expression, the
    /// keyframe at one time); `None` where that side removed it.
    Value {
        attr: String,
        element: Element,
        source: Option<Box<ElementValue>>,
        target: Option<Box<ElementValue>>,
    },
    /// Moved or renamed it to different places (paths on each side).
    Moved { source: PrimPath, target: PrimPath },
    /// The target deleted it; the source changed it or something in it.
    RemovedOnTarget,
    /// The source deleted it; the target changed it or something in it.
    RemovedOnSource,
}

/// One conflict and how the merge settled it.
#[derive(Clone, Debug, PartialEq)]
pub struct MergeConflict {
    pub sublayer: SublayerId,
    pub node: TreeID,
    /// Where the prim is after the merge (a prim that stays deleted: where
    /// it was on the side that kept it).
    pub path: PrimPath,
    pub kind: ConflictKind,
    pub kept: Prefer,
    pub source_authors: Vec<AuthorId>,
    pub target_authors: Vec<AuthorId>,
}

impl MergeConflict {
    pub fn id(&self) -> ConflictId {
        ConflictId {
            sublayer: self.sublayer.clone(),
            node: self.node,
            element: match &self.kind {
                ConflictKind::Value { attr, element, .. } => Some((attr.clone(), *element)),
                _ => None,
            },
        }
    }
}

/// What a merge does to the target.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MergeReport {
    /// Per-prim changes to the target ([`diff`] from before to after), with
    /// the people who made them on the source (the merger for settled
    /// conflicts).
    pub changes: Vec<PrimDiff>,
    pub conflicts: Vec<MergeConflict>,
    /// Sublayers of the source the target gets.
    pub added_sublayers: Vec<SublayerId>,
    /// Sublayers of the target the source does not have: they stay.
    pub kept_sublayers: Vec<SublayerId>,
}

/// A merge worked out by [`prepare_merge`], for [`apply_merge`].
#[derive(Debug)]
pub struct PreparedMerge {
    pub report: MergeReport,
    source: Line,
    label: String,
    /// What the target lacks, per sublayer: the source's ops and the settling
    /// commit.
    updates: Vec<(SublayerId, Vec<u8>)>,
    /// New sublayers (snapshots) and their places in the target's stack.
    added: Vec<(usize, SublayerId, Vec<u8>)>,
    /// What puts the target back as it was (the undo step).
    undo: Vec<Edit>,
}

impl PreparedMerge {
    /// The source has nothing the target lacks.
    pub fn is_empty(&self) -> bool {
        self.updates.is_empty() && self.added.is_empty()
    }
}

/// Work out merging `source` (the documents of line `source_line`) into
/// `target`: both are copies pinned for this (`Stage::snapshot_reader`,
/// [`crate::Lines::snapshot_reader`]), so this can run on any thread. Settles
/// conflicts by `choices` (a [`Prefer`] for all), as `author`'s commit
/// labelled `label`.
pub fn prepare_merge(
    source: &Stage,
    source_line: &Line,
    target: &Stage,
    choices: impl Into<MergeChoices>,
    author: &AuthorId,
    label: &str,
) -> Result<PreparedMerge, SyncError> {
    let choices = choices.into();
    let before = ProjectVersion::current(target);
    let mut merged = fork(target, &before, target.layer_stack())?;
    let mut report = MergeReport {
        kept_sublayers: target
            .layer_stack()
            .iter()
            .filter(|id| source.sublayer(id).is_none())
            .cloned()
            .collect(),
        ..MergeReport::default()
    };
    let mut plans = Vec::new();
    for id in source.layer_stack() {
        let theirs = source.sublayer(id).expect("in stack");
        match target.sublayer(id) {
            Some(ours) => {
                let have = ours.version();
                if have.includes_vv(&theirs.version()) {
                    continue;
                }
                merged.import_updates(id, &theirs.export_updates(&have)?)?;
                plans.push(plan_layer(id, theirs, ours, &merged, &choices)?);
            }
            None => {
                let index = place_in(merged.layer_stack(), source.layer_stack(), id);
                merged.insert_sublayer(
                    Sublayer::from_snapshot(id.clone(), &theirs.export_snapshot()?)?,
                    index,
                )?;
                report.added_sublayers.push(id.clone());
            }
        }
    }
    let theirs = ProjectVersion::current(source);
    let mut restores = Vec::new();
    for plan in &plans {
        for (path, kind) in &plan.restores {
            let to = if *kind == Prefer::Source {
                &theirs
            } else {
                &before
            };
            restores.push(restore_plan(&merged, &plan.sublayer, path, to)?);
        }
    }
    let settle = !plans.iter().all(LayerPlan::is_empty);
    if settle {
        merged.transact(author, label, |tx| {
            tx.allow_locked(|tx| {
                for plan in restores {
                    plan.apply(tx)?;
                }
                for plan in &plans {
                    plan.settle(tx)?;
                }
                Ok::<_, ModelError>(())
            })
        })?;
    }
    report.conflicts = plans.into_iter().flat_map(|p| p.conflicts).collect();
    for c in &mut report.conflicts {
        if let Some(path) = merged
            .sublayer(&c.sublayer)
            .and_then(|l| l.node_path(c.node))
        {
            c.path = path.clone();
        }
    }
    report.changes = diff(&merged, &before, &ProjectVersion::current(&merged))?;

    let mut updates = Vec::new();
    for id in target.layer_stack() {
        let have = before.get(id);
        let layer = merged.sublayer(id).expect("forked");
        if !have.includes_vv(&layer.version()) {
            updates.push((id.clone(), layer.export_updates(&have)?));
        }
    }
    // In stack order, so inserting each at its final place works.
    let mut added = Vec::new();
    for id in &report.added_sublayers {
        let at = merged
            .layer_stack()
            .iter()
            .position(|s| s == id)
            .expect("added");
        let layer = merged.sublayer(id).expect("added");
        added.push((at, id.clone(), layer.export_snapshot()?));
    }

    // The undo step: on a copy of the result, put the target back as it was.
    let mut probe = fork(
        &merged,
        &ProjectVersion::current(&merged),
        merged.layer_stack(),
    )?;
    let back = revert_edits(&probe, &before, &RevertScope::Project)?;
    let (undo, _) = probe.transact(author, label, |tx| tx.allow_locked(|tx| back.apply(tx)))?;

    Ok(PreparedMerge {
        report,
        source: source_line.clone(),
        label: label.to_owned(),
        updates,
        added,
        undo,
    })
}

/// Merge into `target`, the documents of `line` being edited: a named version
/// `before_name` first (going back to it undoes the merge), then the import
/// (like a collaborator's edits, outside the undo stack), and an undo step
/// for `author` that puts the target back, so the next Undo undoes the merge.
pub fn apply_merge(
    target: &mut Stage,
    line: &Line,
    history: &mut History,
    prepared: PreparedMerge,
    author: &AuthorId,
    before_name: &str,
) -> Result<MergeRecord, SyncError> {
    let before = history.create_checkpoint(line, target, author, before_name, "")?;
    for (id, bytes) in &prepared.updates {
        target.import_updates(id, bytes)?;
    }
    for (index, id, bytes) in &prepared.added {
        target.insert_sublayer(Sublayer::from_snapshot(id.clone(), bytes)?, *index)?;
    }
    if !prepared.added.is_empty()
        && let Line::Branch(b) = line
    {
        history.set_branch_stack(b, author, target.layer_stack())?;
    }
    target.push_undo(author, &prepared.label, prepared.undo);
    history.record_merge(author, &prepared.source, line, &before.id)
}

/// Where `id` goes in `stack`: after the sublayers that come before it in
/// `order` and are in `stack`.
fn place_in(stack: &[SublayerId], order: &[SublayerId], id: &SublayerId) -> usize {
    let at = order.iter().position(|s| s == id).expect("listed");
    order[..at].iter().filter(|s| stack.contains(s)).count()
}

/// The rollback that brings back one prim (or the ancestor that has to come
/// back first) as it is at `to`.
fn restore_plan(
    merged: &Stage,
    sublayer: &SublayerId,
    path: &PrimPath,
    to: &ProjectVersion,
) -> Result<crate::history::RevertPlan, SyncError> {
    let mut path = path.clone();
    loop {
        match revert_edits(merged, to, &RevertScope::Prim(path.clone())) {
            Err(SyncError::RevertParentGone {
                sublayer: s,
                revert,
                ..
            }) if s == *sublayer => path = revert,
            other => return other,
        }
    }
}

/// One side's changes to a sublayer since the lines last met.
#[derive(Default)]
struct Side {
    elements: FxHashMap<(TreeID, String, Element), Vec<AuthorId>>,
    moved: FxHashMap<TreeID, Vec<AuthorId>>,
    deleted: FxHashMap<TreeID, Vec<AuthorId>>,
    /// Prims with any change (created children count for the parent).
    touched: FxHashMap<TreeID, Vec<AuthorId>>,
}

impl Side {
    fn read(layer: &Sublayer, since: &VersionVector) -> Side {
        let mut side = Side::default();
        let mut walker = Walker::new(layer.doc());
        for span in layer.version().sub_iter(since) {
            walker.walk(span, |op| {
                if op.rollback {
                    return;
                }
                match op.target {
                    Target::Element {
                        node,
                        attr,
                        element,
                        ..
                    } => add(
                        &mut side.elements,
                        (node, attr.to_owned(), element),
                        op.author,
                    ),
                    Target::Move(n) => add(&mut side.moved, n, op.author),
                    // A rename in place writes only the name.
                    Target::Other(n) if op.key.is_some_and(|(_, k)| k == ops::K_NAME) => {
                        add(&mut side.moved, n, op.author)
                    }
                    Target::Delete(n) => add(&mut side.deleted, n, op.author),
                    Target::Create(_, Some(parent)) => add(&mut side.touched, parent, op.author),
                    _ => {}
                }
                add(&mut side.touched, op.target.node(), op.author);
            });
        }
        side
    }
}

/// How one sublayer settles.
struct LayerPlan {
    sublayer: SublayerId,
    conflicts: Vec<MergeConflict>,
    /// Prims deleted on one side that come back: the path on the side that
    /// kept it, and which side that is.
    restores: Vec<(PrimPath, Prefer)>,
    /// Elements to set: node, attribute, element, value.
    values: Vec<(TreeID, String, Element, Option<ElementValue>)>,
    /// Prims to move: node, new parent, name.
    moves: Vec<(TreeID, TreeParentId, String)>,
}

impl LayerPlan {
    fn is_empty(&self) -> bool {
        self.restores.is_empty() && self.values.is_empty() && self.moves.is_empty()
    }

    fn settle(&self, tx: &mut bae_model::Transaction<'_>) -> Result<(), ModelError> {
        let id = &self.sublayer;
        for (node, attr, element, value) in &self.values {
            let Some(path) = tx
                .stage()
                .sublayer(id)
                .and_then(|l| l.node_path(*node))
                .cloned()
            else {
                continue;
            };
            tx.apply_to(id, set_element(path, attr, element, value.clone()))?;
        }
        for (node, parent, name) in &self.moves {
            let layer = tx.stage().sublayer(id).expect("in stack");
            let (Some(from), Some(parent)) = (
                layer.node_path(*node).cloned(),
                match parent {
                    TreeParentId::Node(p) => layer.node_path(*p).cloned(),
                    _ => Some(PrimPath::root()),
                },
            ) else {
                continue;
            };
            let Ok(to) = parent.child(name) else { continue };
            if to != from && layer.node_id(&to).is_none() {
                tx.apply_to(
                    id,
                    Op::MovePrim {
                        from,
                        to,
                        index: None,
                    },
                )?;
            }
        }
        Ok(())
    }
}

fn set_element(path: PrimPath, attr: &str, element: &Element, value: Option<ElementValue>) -> Op {
    let attr = attr.to_owned();
    match (element, value) {
        (Element::Value, Some(ElementValue::Value(v))) => Op::SetValue {
            path,
            attr,
            value: Some(v),
        },
        (Element::Value, _) => Op::SetValue {
            path,
            attr,
            value: None,
        },
        (Element::Expression, Some(ElementValue::Expression(e))) => Op::SetExpression {
            path,
            attr,
            expression: Some(e),
        },
        (Element::Expression, _) => Op::SetExpression {
            path,
            attr,
            expression: None,
        },
        (Element::Keyframe(time), Some(ElementValue::Keyframe(k))) => Op::SetKeyframe {
            path,
            attr,
            time: *time,
            keyframe: k,
        },
        (Element::Keyframe(time), _) => Op::RemoveKeyframe {
            path,
            attr,
            time: *time,
        },
    }
}

/// `element` of `attr` on `node` in `layer` (`None`: no such prim, opinion
/// or element).
fn element_of(
    layer: &Sublayer,
    node: TreeID,
    attr: &str,
    element: &Element,
) -> Option<ElementValue> {
    let path = layer.node_path(node)?;
    layer
        .attr(path, attr)
        .and_then(|spec: &AttrSpec| element.get(spec))
}

/// The three-way result: what the side that changed it made it, or `prefer`'s
/// when both changed it differently (then also `true`: a conflict).
fn decide<T: PartialEq + Clone>(common: &T, source: &T, target: &T, prefer: Prefer) -> (T, bool) {
    if source == target || source == common {
        (target.clone(), false)
    } else if target == common {
        (source.clone(), false)
    } else {
        let kept = match prefer {
            Prefer::Source => source.clone(),
            Prefer::Target => target.clone(),
        };
        (kept, true)
    }
}

/// Note `author` as one of the people behind `key`.
fn add<K: std::hash::Hash + Eq>(
    map: &mut FxHashMap<K, Vec<AuthorId>>,
    key: K,
    author: Option<&AuthorId>,
) {
    let v = map.entry(key).or_default();
    if let Some(a) = author
        && !v.contains(a)
    {
        v.push(a.clone());
    }
}

/// What to settle in one sublayer `merged` (the target with the source's ops
/// imported): every element, place or deletion both sides touched gets the
/// three-way result, conflicts the side `choices` keeps.
fn plan_layer(
    id: &SublayerId,
    source: &Sublayer,
    target: &Sublayer,
    merged: &Stage,
    choices: &MergeChoices,
) -> Result<LayerPlan, SyncError> {
    let common_vv = source.version().intersection(&target.version());
    let theirs = Side::read(source, &common_vv);
    let ours = Side::read(target, &common_vv);
    let mut plan = LayerPlan {
        sublayer: id.clone(),
        conflicts: Vec::new(),
        restores: Vec::new(),
        values: Vec::new(),
        moves: Vec::new(),
    };
    let result = merged.sublayer(id).expect("in stack");
    let both_elements: Vec<_> = theirs
        .elements
        .keys()
        .filter(|k| ours.elements.contains_key(*k))
        .cloned()
        .collect();
    let both_moved: Vec<TreeID> = theirs
        .moved
        .keys()
        .filter(|n| ours.moved.contains_key(*n))
        .copied()
        .collect();
    if both_elements.is_empty()
        && both_moved.is_empty()
        && theirs.deleted.is_empty()
        && ours.deleted.is_empty()
    {
        return Ok(plan);
    }
    let common = layer_at(source, &common_vv)?;
    let common = common.get();
    let authors = |side: &Side, k: &(TreeID, String, Element)| side.elements[k].clone();

    for key in both_elements {
        let (node, attr, element) = &key;
        if source.node_path(*node).is_none() || target.node_path(*node).is_none() {
            continue;
        }
        let c = element_of(common, *node, attr, element);
        let s = element_of(source, *node, attr, element);
        let t = element_of(target, *node, attr, element);
        let prefer = choices.of(&ConflictId {
            sublayer: id.clone(),
            node: *node,
            element: Some((attr.clone(), *element)),
        });
        let (want, conflict) = decide(&c, &s, &t, prefer);
        if element_of(result, *node, attr, element) != want {
            plan.values
                .push((*node, attr.clone(), *element, want.clone()));
        }
        if conflict {
            plan.conflicts.push(MergeConflict {
                sublayer: id.clone(),
                node: *node,
                path: target
                    .node_path(*node)
                    .cloned()
                    .unwrap_or_else(PrimPath::root),
                kind: ConflictKind::Value {
                    attr: attr.clone(),
                    element: *element,
                    source: s.map(Box::new),
                    target: t.map(Box::new),
                },
                kept: prefer,
                source_authors: authors(&theirs, &key),
                target_authors: authors(&ours, &key),
            });
        }
    }

    for node in both_moved {
        let (Some(s), Some(t), Some(c)) = (
            ops::place(source.doc(), node),
            ops::place(target.doc(), node),
            ops::place(common.doc(), node),
        ) else {
            continue;
        };
        let prefer = choices.of(&ConflictId {
            sublayer: id.clone(),
            node,
            element: None,
        });
        let (want, conflict) = decide(&c, &s, &t, prefer);
        if ops::place(result.doc(), node).as_ref() != Some(&want) {
            plan.moves.push((node, want.0, want.1));
        }
        if conflict {
            plan.conflicts.push(MergeConflict {
                sublayer: id.clone(),
                node,
                path: target
                    .node_path(node)
                    .cloned()
                    .unwrap_or_else(PrimPath::root),
                kind: ConflictKind::Moved {
                    source: source
                        .node_path(node)
                        .cloned()
                        .unwrap_or_else(PrimPath::root),
                    target: target
                        .node_path(node)
                        .cloned()
                        .unwrap_or_else(PrimPath::root),
                },
                kept: prefer,
                source_authors: theirs.moved[&node].clone(),
                target_authors: ours.moved[&node].clone(),
            });
        }
    }

    // Deleted on one side, changed (in it) on the other.
    for (deleted, changed, keeper, gone_on, kind) in [
        (
            &ours.deleted,
            &theirs,
            source,
            Prefer::Target,
            ConflictKind::RemovedOnTarget,
        ),
        (
            &theirs.deleted,
            &ours,
            target,
            Prefer::Source,
            ConflictKind::RemovedOnSource,
        ),
    ] {
        let roots: FxHashSet<TreeID> = deleted
            .keys()
            .filter(|n| keeper.node_path(**n).is_some() && result.node_path(**n).is_none())
            .copied()
            .collect();
        if roots.is_empty() {
            continue;
        }
        let mut hit: FxHashMap<TreeID, Vec<AuthorId>> = FxHashMap::default();
        for (node, by) in &changed.touched {
            ops::for_each_ancestor(keeper.doc(), *node, |a| {
                if roots.contains(&a) {
                    let v = hit.entry(a).or_default();
                    for x in by {
                        if !v.contains(x) {
                            v.push(x.clone());
                        }
                    }
                }
            });
        }
        // The outermost deleted prims only (one restore brings the rest).
        let outer: Vec<TreeID> = hit
            .keys()
            .filter(|n| {
                let mut nested = false;
                ops::for_each_ancestor(keeper.doc(), **n, |a| {
                    nested |= a != **n && hit.contains_key(&a)
                });
                !nested
            })
            .copied()
            .collect();
        for node in outer {
            let path = keeper.node_path(node).cloned().expect("kept");
            let deleted_by = deleted[&node].clone();
            let changed_by = hit[&node].clone();
            let (source_authors, target_authors) = if gone_on == Prefer::Target {
                (changed_by, deleted_by)
            } else {
                (deleted_by, changed_by)
            };
            let prefer = choices.of(&ConflictId {
                sublayer: id.clone(),
                node,
                element: None,
            });
            // The side that kept it wins when it is the preferred one.
            let keep_side = if gone_on == Prefer::Target {
                Prefer::Source
            } else {
                Prefer::Target
            };
            if prefer == keep_side {
                plan.restores.push((path.clone(), keep_side));
            }
            plan.conflicts.push(MergeConflict {
                sublayer: id.clone(),
                node,
                path,
                kind: kind.clone(),
                kept: prefer,
                source_authors,
                target_authors,
            });
        }
    }
    Ok(plan)
}
