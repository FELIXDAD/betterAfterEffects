//! A document whose history was read for merging in steps
//! (`prepare_to_merge_step`, vendor/loro-internal/BAE-PATCH.md 9), with edits and
//! imports between the steps, merges as one that reads it when it has to.

use std::sync::{Arc, Mutex};

use loro::{ExportMode, LoroDoc, TreeID, TreeParentId};
use loro_internal::loro::ExportFlushStep;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn doc(peer: u64) -> LoroDoc {
    let doc = LoroDoc::new();
    doc.set_peer_id(peer).unwrap();
    doc.get_tree("prims").enable_fractional_index(0);
    doc
}

/// Prims made, moved, deleted, values set, in the order `rng` says.
fn edit(doc: &LoroDoc, rng: &mut Rng) {
    let tree = doc.get_tree("prims");
    let mut nodes: Vec<TreeID> = tree.nodes();
    nodes.retain(|n| !tree.is_node_deleted(n).unwrap());
    nodes.sort();
    for _ in 0..=rng.below(3) {
        let pick = (!nodes.is_empty()).then(|| nodes[rng.below(nodes.len())]);
        let parent = match pick {
            Some(node) if rng.below(3) > 0 => TreeParentId::Node(node),
            _ => TreeParentId::Root,
        };
        match (rng.below(10), pick) {
            (0..=3, _) | (_, None) => nodes.push(tree.create(parent).unwrap()),
            // (Not into itself.)
            (4..=5, Some(node)) => drop(tree.mov(node, parent)),
            (6, Some(node)) => {
                tree.delete(node).unwrap();
                nodes.retain(|n| tree.is_node_deleted(n) == Ok(false));
            }
            (_, Some(node)) => {
                let meta = tree.get_meta(node).unwrap();
                let attr = ["opacity", "name", "x"][rng.below(3)];
                let map = meta.ensure_mergeable_map("attrs").unwrap();
                map.insert(attr, rng.below(100) as i64).unwrap();
            }
        }
    }
    doc.commit();
}

#[test]
fn preparing_in_steps_merges_the_same() {
    let mut prepared_first = 0;
    for seed in 1..=60 {
        // One person's document twice, only `stepped` prepares; another's.
        let (stepped, plain, other) = (doc(5), doc(5), doc([3, 9][seed as usize % 2]));
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15u64.wrapping_mul(seed));
        for _ in 0..rng.below(30) {
            let at = Rng(rng.0).0;
            edit(&stepped, &mut Rng(at));
            edit(&plain, &mut Rng(at));
            rng.below(2);
        }
        let all = stepped.export(ExportMode::Snapshot).unwrap();
        other.import(&all).unwrap();
        let heard = [&stepped, &plain].map(|doc| {
            let log = Arc::new(Mutex::new(Vec::new()));
            let into = log.clone();
            let sub = doc.subscribe_root(Arc::new(move |e| {
                into.lock().unwrap().push(format!("{:?}", e.events));
            }));
            (log, sub)
        });
        let mut done = false;
        for _ in 0..25 {
            for _ in 0..rng.below(4) {
                let step = stepped
                    .inner()
                    .prepare_to_merge_step(1 + rng.below(2), 1 + rng.below(9));
                assert_ne!(step, ExportFlushStep::Busy);
                done |= step == ExportFlushStep::Done;
            }
            match rng.below(5) {
                0..=1 => {
                    let at = rng.0;
                    edit(&stepped, &mut Rng(at));
                    edit(&plain, &mut Rng(at));
                    rng.below(2);
                }
                2 => edit(&other, &mut rng),
                3 => {
                    let update = stepped.export(ExportMode::updates(&other.oplog_vv()));
                    other.import(&update.unwrap()).unwrap();
                }
                _ => {
                    let update = other.export(ExportMode::updates(&stepped.oplog_vv()));
                    let update = update.unwrap();
                    prepared_first += usize::from(done);
                    stepped.import(&update).unwrap();
                    plain.import(&update).unwrap();
                }
            }
            let what = format!("seed {seed}");
            assert_eq!(stepped.get_deep_value(), plain.get_deep_value(), "{what}");
            let [a, b] = [&heard[0], &heard[1]].map(|(log, _)| log.lock().unwrap().join("\n"));
            assert_eq!(a, b, "{what}");
        }
        let bytes = |doc: &LoroDoc| doc.export(ExportMode::all_updates()).unwrap();
        assert_eq!(bytes(&stepped), bytes(&plain), "seed {seed}");
    }
    assert!(prepared_first > 50, "{prepared_first}");
}
