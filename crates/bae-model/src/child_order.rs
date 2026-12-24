//! An opinion changing sublayers does not move the prim. Each Loro tree
//! orders only its own children, so it cannot express a sibling between two
//! children of another tree. Keep that interleaving only while it is needed.
//! No sibling specs or attributes are authored just to reserve a position.
use crate::{Change, Op, PrimPath, Result, Stage, Sublayer, SublayerId, Transaction};
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;
use std::sync::Arc;

const PREFIX: &str = "child_order ";
fn key(parent: &PrimPath) -> String {
    format!("{PREFIX}{parent}")
}

/// Decoded once on write or load, shared with playback. The usual case
/// (no interleaved parents) needs no allocation or parsing in Stage::children.
#[derive(Clone, Default)]
pub(crate) struct Orders(BTreeMap<PrimPath, Arc<[String]>>);

impl Orders {
    pub(crate) fn update(&mut self, key: &str, value: Option<&str>) -> Option<Change> {
        let path = PrimPath::new(key.strip_prefix(PREFIX)?).ok()?;
        match value.and_then(|s| serde_json::from_str::<Vec<String>>(s).ok()) {
            Some(names) => {
                self.0.insert(path.clone(), names.into());
            }
            None => {
                self.0.remove(&path);
            }
        }
        Some(Change::Resynced { path })
    }

    pub(crate) fn changes(&self, after: &Self) -> Vec<Change> {
        self.0
            .keys()
            .chain(after.0.keys().filter(|k| !self.0.contains_key(*k)))
            .filter(|k| self.0.get(*k) != after.0.get(*k))
            .map(|path| Change::Resynced { path: path.clone() })
            .collect()
    }

    /// Whether the children of `parent` have another order than their own.
    pub(crate) fn has(&self, parent: &PrimPath) -> bool {
        self.0.contains_key(parent)
    }

    pub(crate) fn compose(&self, parent: &PrimPath, paths: &mut [PrimPath]) {
        if let Some(order) = self.0.get(parent) {
            arrange(paths, order);
        }
    }
}

/// Order just the named slots. A missing name cannot create a prim, and
/// children added since this order was recorded retain their native slots.
fn arrange(paths: &mut [PrimPath], order: &[String]) {
    let rank: FxHashMap<_, _> = order
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();
    let mut known: Vec<_> = paths
        .iter()
        .filter_map(|p| Some((*rank.get(p.name())?, p.clone())))
        .collect();
    if known.is_sorted_by_key(|v| v.0) {
        return;
    }
    known.sort_unstable_by_key(|v| v.0);
    let mut sorted = known.into_iter();
    for p in paths {
        if rank.contains_key(p.name()) {
            *p = sorted.next().expect("one entry per known child").1;
        }
    }
}

#[derive(Default)]
pub(crate) struct Transfers(BTreeMap<(SublayerId, PrimPath), Vec<String>>);

impl Transfers {
    /// Capture a parent once, before even an ancestor `over` of an attribute
    /// transfer can become the first occurrence of that name in composition.
    pub(crate) fn remember(&mut self, stage: &Stage, to: &SublayerId, path: &PrimPath) {
        let Some(parent) = path.parent() else { return };
        self.0
            .entry((to.clone(), parent.clone()))
            .or_insert_with(|| {
                stage
                    .children(&parent)
                    .iter()
                    .map(|c| c.name().to_owned())
                    .collect()
            });
    }

    // Keep the order attached to its parent on rename. A rejection can
    // remove a whole proposal subtree in one op, or just a single sibling.
    // Reproject affected parents so removed names cannot affect later reuse.
    fn maintain(&mut self, tx: &Transaction<'_>) {
        if !tx
            .changes()
            .iter()
            .any(|c| matches!(c, Change::PrimRemoved { .. } | Change::PrimMoved { .. }))
        {
            return;
        }
        for layer in tx
            .stage()
            .sublayers()
            .filter(|l| !l.orders.0.is_empty() && tx.may_write(l.id()))
        {
            for (parent, order) in &layer.orders.0 {
                let mut at = parent.clone();
                let mut names = order.clone();
                let mut changed = false;
                for change in tx.changes() {
                    match change {
                        Change::PrimRemoved { path }
                            if path.is_prefix_of(&at) || path.parent().as_ref() == Some(&at) =>
                        {
                            changed = true
                        }
                        Change::PrimMoved { from, to } if from != to => {
                            if let Some(new) = at.reparent(from, to) {
                                at = new;
                                changed = true;
                            } else if from.parent().as_ref() == Some(&at) {
                                changed = true;
                                if to.parent().as_ref() == Some(&at)
                                    && let Some(i) = names.iter().position(|s| s == from.name())
                                {
                                    Arc::make_mut(&mut names)[i] = to.name().to_owned();
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if changed {
                    if at != *parent {
                        self.0
                            .insert((layer.id().clone(), parent.clone()), Vec::new());
                    }
                    if at.is_root() || layer.has_spec(&at) {
                        self.0
                            .entry((layer.id().clone(), at))
                            .or_insert_with(|| names.to_vec());
                    } else {
                        // Rejected or accepted, all of it. What it kept in order
                        // may be others' still: the weakest keeps it now.
                        let rest = tx.stage().sublayers().filter(|l| l.has_spec(&at));
                        if let Some(heir) = rest.filter(|l| tx.may_write(l.id())).last() {
                            let heir = (heir.id().clone(), at.clone());
                            self.0.entry(heir).or_insert_with(|| names.to_vec());
                        }
                        self.0.insert((layer.id().clone(), at), Vec::new());
                    }
                }
            }
        }
    }

    pub(crate) fn finish(mut self, tx: &mut Transaction<'_>) -> Result<()> {
        self.maintain(tx);
        for ((id, parent), order) in self.0 {
            let Some(layer) = tx.stage().sublayer(&id) else {
                continue;
            };
            // Match the local tree as well. In particular, after the last
            // accept the ordinary Loro order stands entirely on its own.
            let mut children = layer.children(&parent);
            let mut desired = children.clone();
            arrange(&mut desired, &order);
            for (i, path) in desired.into_iter().enumerate() {
                if children[i] == path {
                    continue;
                }
                let offset = children[i..]
                    .iter()
                    .position(|p| *p == path)
                    .expect("permutation");
                children[i..=i + offset].rotate_right(1);
                tx.apply_to(
                    &id,
                    Op::MovePrim {
                        from: path.clone(),
                        to: path,
                        index: Some(i),
                    },
                )?;
            }
            let natural = tx.stage().children_without_order(&parent, &id);
            let mut desired = natural.clone();
            arrange(&mut desired, &order);
            let value = (natural != desired).then(|| {
                serde_json::to_string(&desired.iter().map(PrimPath::name).collect::<Vec<_>>())
                    .expect("child names")
            });
            let key = key(&parent);
            if tx.stage().sublayer(&id).and_then(|s| s.meta(&key)) != value.as_deref() {
                tx.apply_to(&id, Op::SetMeta { key, value })?;
            }
        }
        Ok(())
    }
}

/// Where a new prim goes among its siblings ([`Transaction::place_child`]).
#[derive(Clone, Copy, Debug)]
pub enum Place<'a> {
    /// At this position among all of them.
    At(usize),
    Above(&'a PrimPath),
    Below(&'a PrimPath),
    Last,
}

impl Transaction<'_> {
    /// Record the intended composed order alongside the individual trees'
    /// moves. Local indices alone cannot express a move past a proposed item.
    pub fn order_children(&mut self, parent: &PrimPath, children: &[PrimPath]) {
        for owner in self.order_owners(parent) {
            self.transfers.0.insert(
                (owner, parent.clone()),
                children.iter().map(|c| c.name().to_owned()).collect(),
            );
        }
    }

    /// Puts `path`, just created or moved, among all its siblings, also those
    /// other sublayers add: the index of an op counts only its own sublayer's,
    /// and those of a stronger one come last. Does nothing while no other
    /// sublayer has children there.
    pub fn place_child(&mut self, path: &PrimPath, place: Place<'_>) {
        let Some(parent) = path.parent() else { return };
        let own = |l: &Sublayer| l.id() == self.target() && !l.orders.0.contains_key(&parent);
        let woven = |l: &Sublayer| !own(l) && l.has_children(&parent);
        if !self.stage().sublayers().any(woven) {
            return;
        }
        for owner in self.order_owners(&parent) {
            let key = (owner, parent.clone());
            if !self.transfers.0.contains_key(&key) {
                let now = self.stage().children(&parent);
                let now = now.iter().map(|c| c.name().to_owned()).collect();
                self.transfers.0.insert(key.clone(), now);
            }
            let names = self.transfers.0.get_mut(&key).expect("just there");
            names.retain(|n| n != path.name());
            let of = |p: &PrimPath| names.iter().position(|n| n == p.name());
            let at = match place {
                Place::At(i) => Some(i),
                Place::Above(p) => of(p).or(Some(0)),
                Place::Below(p) => of(p).map(|i| i + 1),
                Place::Last => None,
            };
            let at = at.map_or(names.len(), |i| i.min(names.len()));
            names.insert(at, path.name().to_owned());
        }
    }

    /// `path` is not there any more, which the orders to record may still name.
    pub(crate) fn forget_place(&mut self, path: &PrimPath) {
        for ((_, parent), names) in &mut self.transfers.0 {
            if path.parent().as_ref() == Some(parent) {
                names.retain(|n| n != path.name());
            }
        }
    }

    /// The sublayers that keep the order of the children of `parent`.
    fn order_owners(&self, parent: &PrimPath) -> Vec<SublayerId> {
        let mut owners: Vec<_> = self
            .stage()
            .sublayers()
            .filter(|l| l.orders.0.contains_key(parent) && self.may_write(l.id()))
            .map(|l| l.id().clone())
            .collect();
        if owners.is_empty()
            && self.stage().layer_stack().len() > 1
            && self
                .stage()
                .sublayer(self.target())
                .is_some_and(|s| parent.is_root() || s.has_spec(parent))
        {
            owners.push(self.target().clone());
        }
        owners
    }
}
