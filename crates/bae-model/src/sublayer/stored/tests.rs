use std::cell::Cell;
use std::mem::ManuallyDrop;
use std::ops::Bound::Unbounded;
use std::panic::{AssertUnwindSafe, catch_unwind};

use loro_internal::kv_store::MemKvStore;

use super::*;
use crate::attr::Interpolation;

thread_local! {
    /// [`containers`] gives none, so all is read one by one.
    pub(super) static ONE_BY_ONE: Cell<bool> = const { Cell::new(false) };
    /// How often [`read_specs`] had them all.
    pub(super) static IN_ONE_PASS: Cell<usize> = const { Cell::new(0) };
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
        (self.0 >> 33) as usize % n
    }

    fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.roll(of.len())]
    }
}

const ATTRS: [&str; 5] = ["name", "param:number_1", "param:number_12", "图层", "keys"];

/// An edit; some are refused.
fn edit(layer: &mut Sublayer, dice: &mut Dice) {
    let paths: Vec<PrimPath> = layer.by_path.keys().cloned().collect();
    let mut paths: Vec<_> = paths.into_iter().chain([PrimPath::root()]).collect();
    paths.sort_unstable();
    let path = dice.one(&paths).clone();
    let attr = (*dice.one(&ATTRS)).to_owned();
    let time = Time(dice.roll(4) as i64 - 1);
    let value = match dice.roll(4) {
        0 => Value::Float(dice.roll(9) as f64),
        1 => Value::String("a \"b\" > c / d \\ 图".repeat(dice.roll(30))),
        2 => Value::Vec3([1.0, dice.roll(9) as f64, 0.5]),
        _ => Value::Bool(true),
    };
    let new = |dice: &mut Dice| path.child(dice.one(&["a", "b", "Solid_1", "层"])).unwrap();
    let op = match dice.roll(16) {
        0..=4 => Op::CreatePrim {
            path: new(dice),
            specifier: *dice.one(&[Specifier::Def, Specifier::Over]),
            prim_type: (dice.roll(3) > 0).then_some(PrimType::LAYER),
            index: (dice.roll(3) == 0).then_some(0),
        },
        5 if dice.roll(3) == 0 => Op::DeletePrim { path },
        6 => Op::MovePrim {
            from: dice.one(&paths).clone(),
            to: new(dice),
            index: None,
        },
        7 => Op::SetReferences {
            references: vec![
                Reference {
                    project: None,
                    prim: path.clone()
                };
                dice.roll(3)
            ],
            path,
        },
        8..=10 => Op::SetKeyframe {
            path,
            attr,
            time,
            keyframe: Keyframe {
                interp_in: *dice.one(&[Interpolation::Linear, Interpolation::Hold]),
                ..Keyframe::linear(value)
            },
        },
        11 => Op::RemoveKeyframe { path, attr, time },
        12 => Op::SetExpression {
            path,
            attr,
            expression: (dice.roll(3) > 0).then(|| Expression::new("time > 1")),
        },
        13 => Op::SetAttr {
            path,
            attr,
            spec: None,
        },
        _ => Op::SetValue {
            path,
            attr,
            value: (dice.roll(5) > 0).then_some(value),
        },
    };
    _ = layer.apply_edit(&op);
}

/// What BAE does not write, but could read.
fn odd_edit(layer: &Sublayer, dice: &mut Dice) {
    let ids: Vec<TreeID> = layer.nodes.keys().copied().collect();
    let Some(id) = ids.iter().max() else { return };
    let meta = layer.tree.get_meta(*id).unwrap();
    let attrs = meta.ensure_mergeable_map(K_ATTRS).unwrap();
    let name = *dice.one(&["a>b", "a/b", "a\\sb", "\\>", ">", "", "a\0b"]);
    match dice.roll(6) {
        0 => _ = meta.delete(K_ATTRS),
        1 => _ = meta.insert("other", dice.roll(5) as i64),
        2 => _ = attrs.insert(name, "not a map"),
        3 => _ = attrs.delete(name),
        4 => {
            _ = meta
                .ensure_mergeable_map(name)
                .map(|m| m.insert(K_VALUE, "1"))
        }
        _ => {
            // (Not where there is something else.)
            let Ok(attr) = attrs.ensure_mergeable_map(name) else {
                return;
            };
            let value = to_json(&Value::Float(dice.roll(9) as f64));
            attr.insert(K_VALUE, value).unwrap();
            attr.insert("other", LoroValue::Null).unwrap();
            let keys = attr.ensure_mergeable_map(K_KEYS).unwrap();
            let key = to_json(&Keyframe::linear(Value::Float(1.0)));
            let time = *dice.one(&["5", "-3", "none"]);
            keys.insert(time, if dice.roll(4) > 0 { &key } else { "?" })
                .unwrap();
        }
    }
    layer.doc.commit();
}

/// What a project shows.
#[derive(Debug, PartialEq)]
struct Shown {
    prims: BTreeMap<TreeID, (PrimPath, PrimSpec)>,
    order: BTreeMap<String, Vec<TreeID>>,
    twins: BTreeSet<TreeID>,
    may_refer: bool,
    meta: BTreeMap<String, String>,
}

/// Opens `bytes` as [`Sublayer::from_snapshot`] does; or why it does not open.
fn open(bytes: &[u8]) -> std::result::Result<Shown, String> {
    let mut layer = Sublayer::new(SublayerId::root());
    let read = catch_unwind(AssertUnwindSafe(|| {
        layer.doc.import(bytes).map_err(|e| e.to_string())?;
        layer.rebuild();
        Ok::<_, String>(())
    }));
    let Ok(read) = read else {
        // (Its locks are poisoned: at its end it would panic again.)
        _ = ManuallyDrop::new(layer);
        return Err("it panicked".into());
    };
    read?;
    let order = layer.kids.iter().filter(|(_, kids)| !kids.is_empty());
    let prims = layer.nodes.iter();
    Ok(Shown {
        prims: prims
            .map(|(id, node)| (*id, (node.path.clone(), node.spec.clone())))
            .collect(),
        order: order
            .map(|(of, kids)| (format!("{of:?}"), kids.clone()))
            .collect(),
        twins: layer.twins.iter().copied().collect(),
        may_refer: layer.may_refer,
        meta: layer.meta.clone(),
    })
}

/// [`open`], which does the same when it reads the prims one by one; and whether it read them in
/// one pass.
#[track_caller]
fn both_ways(bytes: &[u8], what: &str) -> (std::result::Result<Shown, String>, bool) {
    ONE_BY_ONE.set(true);
    let one_by_one = open(bytes);
    ONE_BY_ONE.set(false);
    let passes = IN_ONE_PASS.get();
    let opened = open(bytes);
    assert!(
        opened == one_by_one,
        "{what}: {opened:?}\n\none by one: {one_by_one:?}"
    );
    (opened, IN_ONE_PASS.get() > passes)
}

#[test]
fn prims_read_in_one_pass_are_those_read_one_by_one() {
    let (mut most, mut deleted, mut beside) = (0, 0, 0);
    for seed in 1..=24 {
        let mut dice = Dice(seed);
        let mut layer = Sublayer::new(SublayerId::root());
        for _ in 0..4 {
            // (Somebody else has it, too.)
            let theirs = layer.export_snapshot().unwrap();
            let mut theirs = Sublayer::from_snapshot(SublayerId::root(), &theirs).unwrap();
            for _ in 0..60 {
                edit(&mut layer, &mut dice);
                edit(&mut theirs, &mut dice);
                if seed % 3 == 0 && dice.roll(4) == 0 {
                    odd_edit(&theirs, &mut dice);
                }
            }
            let theirs = theirs.export_updates(&layer.version()).unwrap();
            layer.import(&theirs).unwrap();
            let bytes = layer.export_snapshot().unwrap();
            let (opened, in_one_pass) = both_ways(&bytes, &format!("seed {seed}"));
            assert!(in_one_pass, "seed {seed}");
            let prims = opened.unwrap().prims.len();
            most = most.max(prims);

            let doc = LoroDoc::new();
            doc.import(&bytes).unwrap();
            let stored = containers(&doc).unwrap();
            beside += usize::from(stored.size() >= SMALL);
            let all = read_specs(Some(stored), || ()).unwrap();
            deleted += all.len().saturating_sub(prims);
        }
    }
    assert!(
        most > 20 && deleted > 0 && (1..96).contains(&beside),
        "{most} prims, {deleted} deleted ones, {beside} times on more threads"
    );
}

/// After an edit, and with something in it that is written another way, they are read one by one.
#[test]
fn what_is_not_stored_is_read_one_by_one() {
    let mut dice = Dice(7);
    let mut layer = Sublayer::new(SublayerId::root());
    (0..80).for_each(|_| edit(&mut layer, &mut dice));
    let (before, in_one_pass) = both_ways(&layer.export_snapshot().unwrap(), "a snapshot");
    assert!(in_one_pass);

    // (These are changes still to be stored.)
    let all = layer.export_updates(&VersionVector::default()).unwrap();
    let (updates, in_one_pass) = both_ways(&all, "updates");
    assert!(updates == before && !in_one_pass);

    // A map as Loro's own way is to put one into another, not BAE's.
    let id = *layer.nodes.keys().next().unwrap();
    let meta = layer.tree.get_meta(id).unwrap();
    meta.insert_container("other", LoroMap::new()).unwrap();
    layer.doc.commit();
    let (odd, in_one_pass) = both_ways(&layer.export_snapshot().unwrap(), "another map");
    assert!(odd == before && !in_one_pass);
}

/// What the released versions wrote (`.bin`) opens as they open it (`.json`), in one pass. BAE
/// 0.1.1 and older had no [`META`]. (Edits of two people, with undone ones; made by the model of
/// each version.)
#[test]
fn projects_of_older_versions_open_as_they_were() {
    macro_rules! written_by {
        ($version:literal) => {
            (
                $version,
                &include_bytes!(concat!("tests/bae-", $version, ".bin"))[..],
                include_str!(concat!("tests/bae-", $version, ".json")),
            )
        };
    }
    for (version, bytes, shown) in [
        written_by!("0.0.1"),
        written_by!("0.1.1"),
        written_by!("0.2.2"),
    ] {
        let (opened, in_one_pass) = both_ways(bytes, version);
        assert!(in_one_pass, "{version}");
        assert!(opened.unwrap().prims.len() > 30, "{version}");
        let layer = Sublayer::from_snapshot(SublayerId::root(), bytes).unwrap();
        let shown: Vec<PrimTree> = serde_json::from_str(shown).unwrap();
        assert_eq!(layer.to_trees(), shown, "{version}");
    }
}

/// xxHash (32 bits), which Loro has for what it writes.
fn checksum(data: &[u8]) -> u32 {
    const P: [u32; 5] = [
        0x9e37_79b1,
        0x85eb_ca77,
        0xc2b2_ae3d,
        0x27d4_eb2f,
        0x1656_67b1,
    ];
    let (blocks, rest) = data.as_chunks::<16>();
    let (words, rest) = rest.as_chunks::<4>();
    let seed = u32::from_le_bytes(*b"LORO");
    let mut four = [P[0].wrapping_add(P[1]), P[1], 0, P[0].wrapping_neg()];
    four = four.map(|n| n.wrapping_add(seed));
    for block in blocks {
        for (n, word) in four.iter_mut().zip(block.as_chunks().0) {
            *n = n.wrapping_add(u32::from_le_bytes(*word).wrapping_mul(P[1]));
            *n = n.rotate_left(13).wrapping_mul(P[0]);
        }
    }
    let mut h = if data.len() < 16 {
        seed.wrapping_add(P[4])
    } else {
        let turned = four.iter().zip([1, 7, 12, 18]);
        turned.fold(0, |h: u32, (n, by)| h.wrapping_add(n.rotate_left(by)))
    };
    h = h.wrapping_add(data.len() as u32);
    for word in words {
        h = h.wrapping_add(u32::from_le_bytes(*word).wrapping_mul(P[2]));
        h = h.rotate_left(17).wrapping_mul(P[3]);
    }
    for b in rest {
        h = h.wrapping_add(u32::from(*b).wrapping_mul(P[4]));
        h = h.rotate_left(11).wrapping_mul(P[0]);
    }
    h = (h ^ (h >> 15)).wrapping_mul(P[1]);
    h = (h ^ (h >> 13)).wrapping_mul(P[2]);
    h ^ (h >> 16)
}

/// `bytes` with the checksum of the whole made right.
fn checked(mut bytes: Vec<u8>) -> Vec<u8> {
    let sum = checksum(&bytes[20..]);
    bytes[16..20].copy_from_slice(&sum.to_le_bytes());
    bytes
}

/// The containers a snapshot holds, and where they are in it.
fn state(bytes: &[u8]) -> (MemKvStore, std::ops::Range<usize>) {
    // (Magic number, checksum and kind; the history and its length; the length of the state.)
    let len = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let start = 22 + 4 + len(22) + 4;
    let range = start..start + len(start - 4);
    let mut state = MemKvStore::new(Default::default());
    state
        .import_all(bytes[range.clone()].to_vec().into())
        .unwrap();
    (state, range)
}

/// `bytes` with `value` in the container `key`, and all checksums right.
fn with_container(bytes: &[u8], key: &[u8], value: Vec<u8>) -> Vec<u8> {
    let (mut state, at) = state(bytes);
    state.set(key, value.into());
    let state = state.export_all();
    let len = (state.len() as u32).to_le_bytes();
    checked([&bytes[..at.start - 4], &len, &state, &bytes[at.end..]].concat())
}

/// A damaged file opens, or does not, just as when its prims are read one by one.
#[test]
fn damaged_projects_open_or_fail_as_one_by_one() {
    let mut dice = Dice(11);
    let mut layer = Sublayer::new(SublayerId::root());
    (0..400).for_each(|_| edit(&mut layer, &mut dice));
    let bytes = layer.export_snapshot().unwrap();
    assert_eq!(checked(bytes.clone()), bytes);
    let (whole, in_one_pass) = both_ways(&bytes, "whole");
    assert!(in_one_pass);

    for _ in 0..40 {
        // Cut off, or with another byte somewhere: the checksum tells. (Twelve bytes are unused.)
        let at = dice.roll(bytes.len());
        let mut other = bytes.clone();
        other[at] ^= 1 << dice.roll(8);
        assert!(both_ways(&bytes[..at], "cut off").0.is_err());
        let opened = both_ways(&other, "another byte").0;
        assert!(opened.is_err() || (opened == whole && (4..16).contains(&at)));
        // Each part has one, too, for when that of the whole is right.
        _ = both_ways(&checked(other), "another byte, with a checksum");
    }

    // Nothing tells of what is wrong in a container if all are right.
    let containers: Vec<_> = state(&bytes).0.scan(Unbounded, Unbounded).collect();
    let (mut in_one_pass, mut one_by_one, mut failed) = (0, 0, 0);
    for _ in 0..200 {
        let (key, value) = dice.one(&containers);
        let mut value = value.to_vec();
        let at = dice.roll(value.len());
        match dice.roll(3) {
            0 => value.truncate(at),
            _ => value[at] ^= 1 << dice.roll(8),
        }
        let what = format!("container {key:?}, byte {at}: {value:?}");
        match both_ways(&with_container(&bytes, key, value), &what) {
            (Ok(_), true) => in_one_pass += 1,
            (Ok(_), false) => one_by_one += 1,
            (Err(_), _) => failed += 1,
        }
    }
    assert!(
        in_one_pass > 0 && one_by_one > 0 && failed > 0,
        "{in_one_pass} opened in one pass, {one_by_one} one by one, {failed} not"
    );
}
