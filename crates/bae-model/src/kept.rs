//! What takes a look at every prim of the project, kept from step to step: the
//! prims of the types a project itself is made of, and the AE ids. When
//! somebody pastes a thousand layers they come in over dozens of steps, and
//! each of them looked at all the others several times.
use std::collections::BTreeSet;
use std::sync::{Arc, MutexGuard, PoisonError};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::event::Change;
use crate::path::PrimPath;
use crate::prim::PrimType;
use crate::stage::{AE_ID, AeIds, Stage, changes_numbers};
use crate::value::Value;

/// The types [`Stage::prims_of`] keeps: few prims in a project of many layers.
const TYPES: [PrimType; 3] = [PrimType::PROJECT, PrimType::COMP, PrimType::ASSET];

#[derive(Default)]
pub(crate) struct Kept {
    /// The `structure` of the stage it is of.
    at: u64,
    prims: Option<Prims>,
    ids: Option<Ids>,
}

impl Stage {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.at != self.structure {
            *kept = Kept {
                at: self.structure,
                ..Kept::default()
            };
        }
        kept
    }

    /// The prims of type `t`, in [`Stage::traverse`]'s order. Asking again
    /// costs nothing while none comes, goes or moves; the same list then.
    pub fn prims_of(&self, t: &PrimType) -> Arc<[PrimPath]> {
        let Some(i) = TYPES.iter().position(|kept| kept == t) else {
            let mut all = self.traverse();
            all.retain(|p| self.type_of(p) == Some(t));
            return all.into();
        };
        let mut kept = self.kept();
        kept.prims.get_or_insert_with(|| Prims::find(self)).of[i].clone()
    }

    /// The AE ids of layers and project items as scripts and plug-ins see
    /// them: the stored [`AE_ID`], except where prims made on two machines
    /// at once carry the same one after a merge. Then the prim whose node
    /// is older (node counter, then peer) keeps it, and the others take
    /// the ids after the largest, in that order: the same on every
    /// machine, with no edit.
    pub fn ae_ids(&self) -> AeIds {
        let mut kept = self.kept();
        let ids = kept.ids.get_or_insert_with(|| Ids::find(self));
        ids.shown.clone()
    }

    /// [`Stage::ae_ids`] in the middle of a step, when what is there changes
    /// with every edit.
    pub(crate) fn resolve_ae_ids(&self) -> AeIds {
        Ids::find(self).shown
    }

    /// [`Stage::ae_ids`] as they were before the step under way, where they are kept.
    pub(crate) fn settled_ae_ids(&self) -> Option<AeIds> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let ids = kept.ids.as_ref().filter(|_| kept.at == self.settled);
        ids.map(|ids| ids.shown.clone())
    }

    /// The step that changed `changes` is done: what is kept now is of the
    /// stage as it is.
    pub(crate) fn keep_up(&mut self, changes: &[Change]) {
        self.structure += 1;
        let settled = std::mem::replace(&mut self.settled, self.structure);
        let kept = self.kept.get_mut().unwrap_or_else(PoisonError::into_inner);
        let mut kept = std::mem::take(kept);
        // What a prim refers to shows under it, too: from the start then.
        if kept.at != settled || self.may_refer() {
            return;
        }
        let made = changes.iter().filter_map(|c| match c {
            Change::PrimCreated { path } => Some(path.as_str()),
            _ => None,
        });
        let made: FxHashSet<&str> = made.collect();
        // (Looked at with the prim it is in.)
        let with_its_parent = |c: &Change| {
            matches!(c, Change::PrimCreated { path }
                if path.self_and_ancestors().nth(1).is_some_and(|p| made.contains(p)))
        };
        let changes: Vec<&Change> = (changes.iter())
            .filter(|c| changes_numbers(c) && !with_its_parent(c))
            .collect();
        kept.prims = kept.prims.filter(|prims| prims.hold(self, &changes));
        if let Some(ids) = &mut kept.ids {
            ids.follow(self, &changes);
        }
        kept.at = self.structure;
        self.kept = kept.into();
    }
}

struct Prims {
    /// Of each of [`TYPES`].
    of: [Arc<[PrimPath]>; TYPES.len()],
    /// They and what they are in.
    within: FxHashSet<PrimPath>,
}

impl Prims {
    fn find(stage: &Stage) -> Self {
        let mut of = TYPES.map(|_| Vec::new());
        let mut within = FxHashSet::default();
        for path in stage.traverse() {
            let is = stage.type_of(&path);
            let Some(i) = TYPES.iter().position(|t| Some(t) == is) else {
                continue;
            };
            for above in std::iter::once(path.clone()).chain(path.ancestors()) {
                if !within.insert(above) {
                    break;
                }
            }
            of[i].push(path);
        }
        Self {
            of: of.map(Into::into),
            within,
        }
    }

    /// Whether they are the same after `changes`: none of them was where
    /// something changed, and none is there now.
    fn hold(&self, stage: &Stage, changes: &[&Change]) -> bool {
        changes.iter().all(|change| {
            if matches!(change, Change::AttrChanged { .. }) {
                return true;
            }
            let was = match change {
                Change::PrimMoved { from, .. } => from,
                _ => change.path(),
            };
            !self.within.contains(was)
                && !self.within.contains(change.path())
                && stage.subtree(change.path()).iter().all(|p| {
                    let is = stage.type_of(p);
                    !TYPES.iter().any(|t| Some(t) == is)
                })
        })
    }
}

/// A stored id, the prim's node (counter, then peer: the older first) and the
/// prim.
type Stored = (i64, (i32, u64), PrimPath);

#[derive(Default)]
struct Ids {
    by_id: BTreeSet<Stored>,
    by_path: FxHashMap<PrimPath, (i64, (i32, u64))>,
    /// Ids more than one prim has.
    doubled: BTreeSet<i64>,
    /// The prims that show another id than they have, for that.
    again: Vec<PrimPath>,
    shown: AeIds,
}

impl Ids {
    fn find(stage: &Stage) -> Self {
        let mut ids = Self::default();
        for path in stage.traverse() {
            ids.add(stage, path);
        }
        ids.tell_apart();
        ids
    }

    fn follow(&mut self, stage: &Stage, changes: &[&Change]) {
        // Everything at and below these was, or may have been, something else.
        let mut gone: FxHashSet<&str> = FxHashSet::default();
        for change in changes {
            match change {
                Change::PrimCreated { .. } | Change::AttrChanged { .. } => {}
                Change::PrimMoved { from, to } => gone.extend([from.as_str(), to.as_str()]),
                other => _ = gone.insert(other.path().as_str()),
            }
        }
        if !gone.is_empty() {
            let root = gone.contains(PrimPath::root().as_str());
            let is_gone = |p: &&PrimPath| root || p.self_and_ancestors().any(|a| gone.contains(a));
            let paths: Vec<PrimPath> = self.by_path.keys().filter(is_gone).cloned().collect();
            for path in paths {
                self.remove(&path);
            }
        }
        for change in changes {
            match change {
                Change::AttrChanged { path, .. } => {
                    self.remove(path);
                    if stage.has_prim(path) {
                        self.add(stage, path.clone());
                    }
                }
                // (One removed may still be there from another sublayer.)
                other => {
                    for path in stage.subtree(other.path()) {
                        self.add(stage, path);
                    }
                }
            }
        }
        self.tell_apart();
    }

    fn add(&mut self, stage: &Stage, path: PrimPath) {
        let Some(prim) = stage.prim(&path) else {
            return;
        };
        let id = match prim.value(AE_ID) {
            Some(Value::Int(id)) if *id > 0 => *id,
            _ => return self.remove(&path),
        };
        if !stage.numbered(&path, &prim) {
            return self.remove(&path);
        }
        let Some(node) = stage.sublayers().find_map(|s| s.node_id(&path)) else {
            return self.remove(&path);
        };
        let node = (node.counter, node.peer);
        if self.by_path.get(&path) == Some(&(id, node)) {
            return;
        }
        self.remove(&path);
        self.by_path.insert(path.clone(), (id, node));
        self.by_id.insert((id, node, path.clone()));
        self.recount(id);
        Arc::make_mut(&mut self.shown).insert(path, id);
    }

    fn remove(&mut self, path: &PrimPath) {
        if let Some((id, node)) = self.by_path.remove(path) {
            self.by_id.remove(&(id, node, path.clone()));
            self.recount(id);
            Arc::make_mut(&mut self.shown).remove(path);
        }
    }

    fn with(&self, id: i64) -> impl Iterator<Item = &Stored> {
        let first = (id, (i32::MIN, 0), PrimPath::root());
        self.by_id.range(first..).take_while(move |s| s.0 == id)
    }

    fn recount(&mut self, id: i64) {
        let twice = self.with(id).nth(1).is_some();
        match twice {
            true => self.doubled.insert(id),
            false => self.doubled.remove(&id),
        };
    }

    /// Gives the prims with an id that an older one has the next ones.
    fn tell_apart(&mut self) {
        if self.doubled.is_empty() && self.again.is_empty() {
            return;
        }
        let doubled = self.doubled.iter();
        let mut again: Vec<Stored> = doubled
            .flat_map(|id| self.with(*id).skip(1).cloned())
            .collect();
        again.sort_by_key(|s| s.1);
        let shown = Arc::make_mut(&mut self.shown);
        for path in std::mem::take(&mut self.again) {
            if let Some((id, _)) = self.by_path.get(&path) {
                shown.insert(path, *id);
            }
        }
        let last = self.by_id.last().map_or(0, |s| s.0);
        for ((.., path), id) in again.iter().zip(last + 1..) {
            shown.insert(path.clone(), id);
        }
        self.again = again.into_iter().map(|s| s.2).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prim::{PrimTree, Reference, Specifier};
    use crate::{AuthorId, ModelError, Op, Sublayer, SublayerId};

    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
            (self.0 >> 33) as usize % n
        }

        fn of<'a, T>(&mut self, all: &'a [T]) -> Option<&'a T> {
            (!all.is_empty()).then(|| &all[self.below(all.len())])
        }
    }

    fn p(s: &str) -> PrimPath {
        PrimPath::new(s).unwrap()
    }

    fn create(path: &str, t: &PrimType) -> Op {
        Op::CreatePrim {
            path: p(path),
            specifier: Specifier::Def,
            prim_type: Some(t.clone()),
            index: None,
        }
    }

    fn project() -> Stage {
        let mut stage = Stage::new();
        stage
            .transact(&AuthorId::new("user:a").unwrap(), "start", |tx| {
                for (path, t) in [
                    ("/project", PrimType::PROJECT),
                    ("/comps", PrimType::FOLDER),
                    ("/assets", PrimType::FOLDER),
                    ("/comps/a", PrimType::COMP),
                    ("/comps/a/layers", PrimType::FOLDER),
                ] {
                    tx.apply(create(path, &t))?;
                }
                Ok::<_, ModelError>(())
            })
            .unwrap();
        stage
    }

    /// A random step of `author`; it may well be refused.
    fn step(stage: &mut Stage, author: &AuthorId, dice: &mut Dice, made: &mut usize) {
        let all = stage.traverse();
        let of = |t: &PrimType| -> Vec<PrimPath> {
            let is = |p: &&PrimPath| stage.prim(p).unwrap().is_a(t);
            all.iter().filter(is).cloned().collect()
        };
        let (comps, layers) = (of(&PrimType::COMP), of(&PrimType::LAYER));
        let mut ops = Vec::new();
        *made += 1;
        let n = *made;
        match dice.below(16) {
            0..=4 => {
                let Some(comp) = dice.of(&comps) else { return };
                for i in 0..=dice.below(4) {
                    let layer = format!("{comp}/layers/{}{n}_{i}", author.as_str().len());
                    ops.push(create(&layer, &PrimType::LAYER));
                    if dice.below(3) == 0 {
                        ops.push(create(&format!("{layer}/masks"), &PrimType::FOLDER));
                        ops.push(create(&format!("{layer}/masks/m"), &PrimType::MASK));
                    }
                }
            }
            5 => {
                let comp = format!("/comps/c{n}");
                ops.push(create(&comp, &PrimType::COMP));
                ops.push(create(&format!("{comp}/layers"), &PrimType::FOLDER));
            }
            6 => ops.push(create(&format!("/assets/i{n}"), &PrimType::ASSET)),
            7 | 8 => match dice.of(&layers) {
                Some(l) => ops.push(Op::DeletePrim { path: l.clone() }),
                None => return,
            },
            9 => match dice.of(&all) {
                Some(any) => ops.push(Op::DeletePrim { path: any.clone() }),
                None => return,
            },
            10 => {
                let (Some(l), Some(c)) = (dice.of(&layers), dice.of(&comps)) else {
                    return;
                };
                let name = match dice.below(2) {
                    0 => l.name().to_owned(),
                    _ => format!("r{n}"),
                };
                ops.push(Op::MovePrim {
                    from: l.clone(),
                    to: p(&format!("{c}/layers/{name}")),
                    index: Some(dice.below(3)),
                });
            }
            11 => {
                let Some(any) = dice.of(&all) else { return };
                ops.push(Op::SetValue {
                    path: any.clone(),
                    attr: AE_ID.into(),
                    value: [None, Some(Value::Int(dice.below(9) as i64))][dice.below(2)].clone(),
                });
            }
            12 => {
                let Some(any) = dice.of(&all) else { return };
                let t = [PrimType::LAYER, PrimType::COMP, PrimType::FOLDER][dice.below(3)].clone();
                ops.push(Op::SetPrimType {
                    path: any.clone(),
                    prim_type: Some(t),
                });
            }
            13 => {
                let Some(any) = dice.of(&all) else { return };
                ops.push(Op::SetSpecifier {
                    path: any.clone(),
                    specifier: [Specifier::Over, Specifier::Def][dice.below(2)],
                });
            }
            14 => return drop(stage.undo(author)),
            _ => return drop(stage.redo(author)),
        }
        let fails = dice.below(12) == 0;
        let _ = stage.transact(author, "step", |tx| {
            for op in ops {
                tx.apply(op)?;
                if fails {
                    tx.stage().ae_ids();
                }
            }
            match fails {
                true => Err(ModelError::RootNotEditable),
                false => Ok(()),
            }
        });
    }

    /// What is kept is what is found from the start, and a stage without
    /// references is composed as one that looks for them.
    fn check(stage: &Stage) {
        let fresh = stage.reading_copy();
        assert_eq!(stage.ae_ids(), fresh.ae_ids());
        let all = fresh.traverse();
        for t in TYPES.iter().chain([&PrimType::LAYER]) {
            let is = |p: &&PrimPath| fresh.prim(p).unwrap().is_a(t);
            let found: Vec<&PrimPath> = all.iter().filter(is).collect();
            assert_eq!(stage.prims_of(t).iter().collect::<Vec<_>>(), found);
            assert_eq!(fresh.prims_of(t), stage.prims_of(t));
        }
        let mut looks = fresh;
        for layer in looks.sublayers.values_mut() {
            layer.look_for_references();
        }
        assert_eq!(looks.traverse(), all);
        let specs = stage.sublayers().flat_map(Sublayer::paths);
        for path in specs.chain([&PrimPath::root()]) {
            assert_eq!(stage.children(path), looks.children(path), "{path}");
            assert_eq!(stage.has_prim(path), looks.has_prim(path), "{path}");
            for t in [&PrimType::LAYER, &PrimType::FOLDER] {
                let of_type = stage.children_of_type(path, t);
                let mut children = looks.children(path);
                children.retain(|c| looks.prim(c).is_some_and(|v| v.is_a(t)));
                assert_eq!(of_type, children, "{path}");
                assert_eq!(looks.children_of_type(path, t), children, "{path}");
            }
            let say = |s: &Stage| -> Vec<_> {
                let all = s.opinions(path).into_iter();
                all.map(|o| (o.sublayer().clone(), o.path, o.spec.clone()))
                    .collect()
            };
            assert_eq!(say(stage), say(&looks), "{path}");
        }
    }

    fn send(from: &Stage, to: &mut Stage, id: &SublayerId) {
        let has = to.sublayer(id).unwrap().version();
        let update = from.sublayer(id).unwrap().export_updates(&has).unwrap();
        to.import_updates_batch(id, &[update]).unwrap();
    }

    /// Two people edit a project of two sublayers at once, undo, fail and send
    /// each other what they did, all or by the piece.
    #[test]
    fn what_is_kept_is_what_is_there() {
        let root = SublayerId::root();
        let over = SublayerId::new("agents/a").unwrap();
        for seed in 0..if cfg!(debug_assertions) { 60 } else { 400 } {
            let mut dice = Dice(seed * 7919 + 1);
            let mut a = project();
            a.create_sublayer(over.clone(), 0).unwrap();
            let copy = |id: &SublayerId, a: &Stage| {
                let bytes = a.sublayer(id).unwrap().export_snapshot().unwrap();
                Sublayer::from_snapshot(id.clone(), &bytes).unwrap()
            };
            let layers = vec![copy(&over, &a), copy(&root, &a)];
            let mut b = Stage::from_sublayers(layers).unwrap();
            let me = AuthorId::new("user:a").unwrap();
            let other = AuthorId::new("user:bob").unwrap();
            let mut made = 0;
            for _ in 0..30 {
                check(&a);
                a.set_edit_target([&root, &root, &over][dice.below(3)])
                    .unwrap();
                match dice.below(5) {
                    0 | 1 => {
                        // The same step where nothing is known from before gives the same ids.
                        let target = a.edit_target().clone();
                        let mut fresh =
                            Stage::from_sublayers(vec![copy(&over, &a), copy(&root, &a)]).unwrap();
                        fresh.set_edit_target(&target).unwrap();
                        let (mut again, mut made_again) = (Dice(dice.0), made);
                        let undoes = Dice(dice.0).below(16) >= 14;
                        step(&mut a, &me, &mut dice, &mut made);
                        if !undoes {
                            step(&mut fresh, &me, &mut again, &mut made_again);
                            let ids = |s: &Stage| -> Vec<_> {
                                let id = |p: &PrimPath| s.prim(p)?.value(AE_ID).cloned();
                                let all = s.traverse().into_iter();
                                all.map(|p| (id(&p), p)).collect()
                            };
                            assert_eq!(ids(&a), ids(&fresh));
                        }
                    }
                    2 | 3 => step(&mut b, &other, &mut dice, &mut made),
                    _ => {
                        let id = [&root, &over][dice.below(2)];
                        send(&b, &mut a, id);
                        send(&a, &mut b, id);
                    }
                }
            }
            check(&a);
            check(&b);
            // One reference, and all of it is looked at again.
            let from = p("/comps/x");
            let refers = a.transact(&me, "refer", |tx| {
                tx.set_edit_target(&root)?;
                tx.apply(create(from.as_str(), &PrimType::COMP))?;
                tx.apply(Op::SetReferences {
                    path: from.clone(),
                    references: vec![Reference {
                        project: None,
                        prim: p("/comps/a"),
                    }],
                })
            });
            if refers.is_ok() {
                assert!(a.may_refer());
                check(&a);
                step(&mut a, &me, &mut dice, &mut made);
                check(&a);
            }
        }
    }

    /// Layers that come cost what they are: what is found is the same list
    /// after they came, not one like it.
    #[test]
    fn layers_that_come_leave_the_lists_of_comps_and_items() {
        let mut stage = project();
        let (comps, _) = (stage.prims_of(&PrimType::COMP), stage.ae_ids());
        let me = AuthorId::new("user:a").unwrap();
        let tree = PrimTree {
            name: "l".into(),
            spec: crate::PrimSpec {
                prim_type: Some(PrimType::LAYER),
                ..Default::default()
            },
            children: Vec::new(),
        };
        let paste = |tx: &mut crate::Transaction<'_>| {
            tx.apply(Op::RestorePrim {
                path: p("/comps/a/layers/l"),
                tree,
                index: None,
            })
        };
        stage.transact(&me, "paste", paste).unwrap();
        assert!(Arc::ptr_eq(&comps, &stage.prims_of(&PrimType::COMP)));
        stage.undo(&me).unwrap();
        assert!(Arc::ptr_eq(&comps, &stage.prims_of(&PrimType::COMP)));
        check(&stage);
    }
}
