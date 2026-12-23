//! Trees several people edit at once come out as if all of it was read at once,
//! and what listeners are told is what happened
//! (vendor/loro-internal/BAE-PATCH.md 8).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use loro::EventTriggerKind;
use loro::event::Diff;
use loro::{ExportMode, IdSpan, LoroDoc, Subscription, TreeExternalDiff, TreeID, TreeParentId};

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 9) % n.max(1) as u64) as usize
    }
}

/// The tree as whoever follows the events of imports has it.
#[derive(Default)]
struct Told(HashMap<TreeParentId, Vec<TreeID>>);

impl Told {
    fn remove(&mut self, from: TreeParentId, index: usize, node: TreeID) {
        assert_eq!(self.0.get_mut(&from).unwrap().remove(index), node);
    }

    fn forget(&mut self, node: TreeID) {
        for child in self.0.remove(&TreeParentId::Node(node)).unwrap_or_default() {
            self.forget(child);
        }
    }

    fn hear(&mut self, node: TreeID, what: &TreeExternalDiff) {
        match *what {
            TreeExternalDiff::Create { parent, index, .. } => {
                self.0.entry(parent).or_default().insert(index, node);
            }
            TreeExternalDiff::Move {
                parent,
                index,
                old_parent,
                old_index,
                ..
            } => {
                self.remove(old_parent, old_index, node);
                self.0.entry(parent).or_default().insert(index, node);
            }
            TreeExternalDiff::Delete {
                old_parent,
                old_index,
            } => {
                self.remove(old_parent, old_index, node);
                self.forget(node);
            }
        }
    }
}

fn doc(peer: u64) -> LoroDoc {
    let doc = LoroDoc::new();
    doc.set_peer_id(peer).unwrap();
    doc.get_tree("prims").enable_fractional_index(0);
    doc
}

/// All that `other` has and `doc` does not.
fn hear_all(doc: &LoroDoc, other: &LoroDoc) {
    let known = doc.oplog_vv();
    let update = other.export(ExportMode::updates(&known));
    doc.import(&update.unwrap()).unwrap();
}

struct Person {
    doc: LoroDoc,
    told: Arc<Mutex<Told>>,
    _heard: Subscription,
}

impl Person {
    fn new(peer: u64) -> Self {
        let doc = doc(peer);
        let told = Arc::new(Mutex::new(Told::default()));
        let into = told.clone();
        let heard = doc.subscribe_root(Arc::new(move |e| {
            if e.triggered_by != EventTriggerKind::Import {
                return;
            }
            for diff in &e.events {
                if let Diff::Tree(tree) = &diff.diff {
                    if std::env::var_os("TREE_MERGE_LOG").is_some() {
                        eprintln!("{peer}: {:#?}", tree.diff);
                    }
                    let mut told = into.lock().unwrap();
                    tree.diff
                        .iter()
                        .for_each(|d| told.hear(d.target, &d.action));
                }
            }
        }));
        Person {
            doc,
            told,
            _heard: heard,
        }
    }

    /// Nodes made, moved (with `moves`), deleted, values set.
    fn edit(&self, rng: &mut Rng, moves: bool) {
        let tree = self.doc.get_tree("prims");
        let alive = |node: &TreeID| tree.is_node_deleted(node) == Ok(false);
        let mut nodes: Vec<TreeID> = tree.nodes();
        nodes.retain(alive);
        nodes.sort();
        for _ in 0..=rng.below(6) {
            let pick = (!nodes.is_empty()).then(|| nodes[rng.below(nodes.len())]);
            let parent = match pick {
                Some(node) if rng.below(3) > 0 => TreeParentId::Node(node),
                _ => TreeParentId::Root,
            };
            let place = rng.below(tree.children_num(parent).unwrap_or(0) + 1);
            match (rng.below(12), pick) {
                (0..=4, _) | (_, None) => nodes.push(tree.create_at(parent, place).unwrap()),
                // (Not into itself, nor behind the last one.)
                (5..=6, Some(node)) if moves => drop(tree.mov_to(node, parent, place)),
                (7, Some(node)) => {
                    tree.delete(node).unwrap();
                    nodes.retain(alive);
                }
                (_, Some(node)) => {
                    let meta = tree.get_meta(node).unwrap();
                    let attr = ["opacity", "name", "x"][rng.below(3)];
                    let map = meta.ensure_mergeable_map("attrs").unwrap();
                    map.insert(attr, rng.below(1000) as i64).unwrap();
                }
            }
        }
        self.doc.commit();
        *self.told.lock().unwrap() = Told(self.now());
    }

    fn now(&self) -> HashMap<TreeParentId, Vec<TreeID>> {
        let tree = self.doc.get_tree("prims");
        let (mut all, mut open) = (HashMap::new(), vec![TreeParentId::Root]);
        while let Some(parent) = open.pop() {
            let children = tree.children(parent).unwrap_or_default();
            open.extend(children.iter().copied().map(TreeParentId::Node));
            if !children.is_empty() {
                all.insert(parent, children);
            }
        }
        all
    }

    /// What `other` has and this one does not, or a part of it.
    fn hear_of(&self, other: &Person, rng: &mut Rng) {
        let (mine, theirs) = (self.doc.oplog_vv(), other.doc.oplog_vv());
        let some = rng.below(2) == 0;
        let spans: Vec<IdSpan> = (theirs.iter())
            .filter_map(|(peer, end)| {
                let start = mine.get(peer).copied().unwrap_or(0);
                let more = (end - start).max(0) as usize;
                let more = if some { rng.below(more + 1) } else { more };
                (more > 0).then(|| IdSpan::new(*peer, start, start + more as i32))
            })
            .collect();
        let update = other.doc.export(ExportMode::updates_in_range(spans));
        self.doc.import(&update.unwrap()).unwrap();
    }

    fn check(&self, what: &str) {
        // Anew, in one go.
        let fresh = LoroDoc::new();
        let all = self.doc.export(ExportMode::all_updates());
        fresh.import(&all.unwrap()).unwrap();
        assert_eq!(self.doc.oplog_vv(), fresh.oplog_vv(), "{what}");
        let value = |doc: &LoroDoc| doc.get_tree("prims").get_value_with_meta();
        assert_eq!(value(&self.doc), value(&fresh), "{what}");
        let mut told = self.told.lock().unwrap().0.clone();
        told.retain(|_, children| !children.is_empty());
        assert_eq!(told, self.now(), "{what}");
    }
}

#[test]
fn trees_edited_at_once_come_out_the_same() {
    let seeds = std::env::var("TREE_MERGE_SEEDS").map_or(120, |n| n.parse().unwrap());
    for seed in 1..=seeds {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15u64.wrapping_mul(seed));
        let people = [7, 3, 9, 5].map(Person::new);
        let moves = seed % 3 == 0;
        for step in 0..60 {
            let i = rng.below(4);
            match rng.below(5) {
                0..=2 => people[i].edit(&mut rng, moves),
                _ => {
                    let from = (i + 1 + rng.below(3)) % 4;
                    people[i].hear_of(&people[from], &mut rng);
                    people[i].check(&format!("seed {seed} step {step}"));
                }
            }
        }
        // Everybody hears everything: all have the same.
        for _ in 0..2 {
            for i in 0..4 {
                for from in 0..4 {
                    if i != from {
                        hear_all(&people[i].doc, &people[from].doc);
                    }
                }
            }
        }
        for one in &people {
            one.check(&format!("seed {seed} at the end"));
            assert_eq!(one.doc.get_deep_value(), people[0].doc.get_deep_value());
            one.doc.check_state_correctness_slow();
        }
    }
}

/// One edit made before somebody else added hundreds of nodes arrives after them.
#[test]
#[ignore = "timing"]
fn a_late_edit() {
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.;
    for n in [1000, 3000] {
        let add = |doc: &LoroDoc, n: usize| {
            let tree = doc.get_tree("prims");
            for i in 0..n {
                let node = tree.create_at(TreeParentId::Root, 0).unwrap();
                let meta = tree.get_meta(node).unwrap();
                let attrs = meta.ensure_mergeable_map("attrs").unwrap();
                for name in ["name", "kind", "source", "in_point", "out_point", "size"] {
                    let attr = attrs.ensure_mergeable_map(name).unwrap();
                    attr.insert("value", i as i64).unwrap();
                }
            }
            doc.commit();
        };
        let people = [1, 2, 3].map(doc);
        add(&people[0], n);
        let all = people[0].export(ExportMode::Snapshot).unwrap();
        people[1].import(&all).unwrap();
        people[2].import(&all).unwrap();
        for what in [
            "a value and a node",
            "a node",
            "5 nodes",
            "a value",
            "a move",
        ] {
            // The third adds 300, the second does something meanwhile.
            add(&people[2], 300);
            let doc = &people[1];
            let tree = doc.get_tree("prims");
            let first = tree.children(TreeParentId::Root).unwrap()[5];
            if what.contains("value") {
                let meta = tree.get_meta(first).unwrap();
                let attrs = meta.ensure_mergeable_map("attrs").unwrap();
                attrs.insert("opacity", 5).unwrap();
            }
            match what {
                "5 nodes" => add(doc, 5),
                "a move" => drop(tree.mov_to(first, TreeParentId::Root, 9)),
                "a value" => {}
                _ => add(doc, 1),
            }
            doc.commit();
            let one = &people[0];
            hear_all(one, &people[2]);
            let t = Instant::now();
            hear_all(one, &people[1]);
            println!("LATE n={n} {what}: {:.2} ms", ms(t));
            hear_all(&people[1], one);
            hear_all(&people[2], one);
        }
    }
}
