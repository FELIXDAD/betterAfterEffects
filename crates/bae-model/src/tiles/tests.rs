use std::collections::BTreeSet;

use super::*;

const FORMAT: TileFormat = TileFormat {
    side: 256,
    channels: 4,
    bytes: 1,
};

fn name(n: u32) -> BlockName {
    let mut out = [0; 16];
    out[..4].copy_from_slice(&n.to_le_bytes());
    BlockName(out)
}

fn block(n: u32) -> Content {
    Content::Block(name(n))
}

/// A square of `side` tiles with the blocks 1000, 1001 …
fn square(side: i32) -> Tiles {
    let places = (0..side).flat_map(|y| (0..side).map(move |x| [x, y]));
    let mut tiles = Tiles::new(FORMAT);
    tiles.put(places.zip(1000..).map(|(at, n)| (at, block(n))));
    tiles
}

/// Somebody who has the project open: the editions that reached them.
#[derive(Clone, Debug)]
struct Site {
    name: u64,
    all: Vec<Edition>,
    /// Those that they know somebody took away.
    taken: BTreeSet<Stamp>,
    /// Bytes of what they wrote last.
    written: usize,
    undo: Vec<TilesChange>,
}

impl Site {
    fn new(name: u64, first: &Tiles) -> Self {
        Site {
            name,
            all: vec![edit(&[], first, 9).new],
            taken: BTreeSet::new(),
            written: 0,
            undo: Vec::new(),
        }
    }

    fn value(&self) -> Tiles {
        merge(&self.all).unwrap().0.value()
    }

    fn set(&mut self, to: &Tiles) {
        let written = edit(&self.all, to, self.name);
        let bytes = encode(&written.new);
        self.written = bytes.len();
        // (As it is read again.)
        assert_eq!(decode(&bytes).as_ref(), Some(&written.new));
        self.taken.extend(&written.taken);
        self.all.push(written.new);
        self.all.retain(|e| !written.taken.contains(&e.by));
        let left_out = written.value.left_out;
        assert_eq!(
            Tiles {
                left_out: 0,
                ..written.value
            },
            self.value()
        );
        assert_eq!(merge(&self.all).unwrap().1, left_out);
    }

    fn paint(&mut self, places: &[([i32; 2], u32)]) {
        let was = self.value();
        let mut to = was.clone();
        to.put(places.iter().map(|(at, n)| (*at, block(*n))));
        self.set(&to);
        // (As a sublayer does: the change that takes it back.)
        self.undo.extend(TilesChange::between(&self.value(), &was));
    }

    fn undo(&mut self) {
        let change = self.undo.pop().unwrap();
        let was = self.value();
        self.set(&change.on(&was));
    }

    /// What `other` has reaches them.
    fn hears(&mut self, other: &Site) {
        self.taken.extend(&other.taken);
        for edition in &other.all {
            if !self.all.iter().any(|e| e.by == edition.by) {
                self.all.push(edition.clone());
            }
        }
        self.all.retain(|e| !self.taken.contains(&e.by));
    }

    /// The blocks in a place, the lowest first: `~` before one that is the ground.
    fn at(&self, at: [i32; 2]) -> String {
        let value = self.value();
        let one = |t: &Tile| {
            let what = match t.content {
                Content::Block(name) => {
                    u32::from_le_bytes(name.0[..4].try_into().unwrap()).to_string()
                }
                Content::Nothing => "-".to_owned(),
                Content::Beneath => "_".to_owned(),
            };
            format!("{}{what}", if t.ground { "~" } else { "" })
        };
        value.at(at).iter().map(one).collect::<Vec<_>>().join(" ")
    }
}

/// Everybody hears of everything.
fn meet(sites: &mut [Site]) {
    for _ in 0..2 {
        for i in 0..sites.len() {
            for j in 0..sites.len() {
                let other = sites[j].clone();
                sites[i].hears(&other);
            }
        }
    }
    let [first, rest @ ..] = &*sites else { return };
    for site in rest {
        assert_eq!(site.value(), first.value());
    }
}

fn two(side: i32) -> [Site; 2] {
    [Site::new(1, &square(side)), Site::new(2, &square(side))]
}

#[test]
fn strokes_in_different_places_are_both_there() {
    // (Few tiles, written whole; and many, written in parts.)
    for side in [3, 40] {
        let [mut a, mut b] = two(side);
        a.paint(&[([0, 0], 1), ([1, 0], 2)]);
        b.paint(&[([2, 2], 3)]);
        a.paint(&[([1, 0], 4)]);
        meet(&mut [a.clone(), b.clone()]);
        a.hears(&b);
        let there = [[0, 0], [1, 0], [2, 2], [2, 0]].map(|at| a.at(at));
        assert_eq!(there, ["1", "4", "3", "1002"], "{side}");
        assert_eq!(a.value().places().count() as i32, side * side);
    }
}

#[test]
fn of_two_strokes_in_the_same_place_both_are_there_until_somebody_paints_on_them() {
    for side in [3, 40] {
        let [mut a, mut b] = two(side);
        a.paint(&[([1, 1], 1)]);
        a.paint(&[([1, 1], 2)]);
        b.paint(&[([1, 1], 7)]);
        let mut all = [a, b];
        meet(&mut all);
        // The first of b's is older than the second of a's.
        assert_eq!(all[0].at([1, 1]), "7 2", "{side}");
        all[1].paint(&[([1, 1], 8)]);
        meet(&mut all);
        assert_eq!(all[0].at([1, 1]), "8");
        assert_eq!(all[0].value().at([500, 500]), []);
    }
}

#[test]
fn a_stroke_is_taken_back_and_done_again_under_somebody_elses() {
    for side in [3, 40] {
        let [mut a, mut b] = two(side);
        a.paint(&[([0, 0], 1), ([1, 0], 2)]);
        b.hears(&a);
        b.paint(&[([1, 0], 7)]);
        a.hears(&b);
        assert_eq!(a.at([1, 0]), "7");
        let done = a.undo.clone();
        a.undo();
        // Where nobody else was, it is as before; else theirs lies on what was before.
        assert_eq!([a.at([0, 0]), a.at([1, 0])], ["~1000", "~1001 7"], "{side}");
        let again = done[0].clone();
        assert_eq!(again.0.len(), 2);
        // And while they paint on: both of theirs, on what was before.
        let [mut a, mut b] = two(side);
        a.paint(&[([1, 0], 2)]);
        b.hears(&a);
        a.undo();
        b.paint(&[([1, 0], 7)]);
        let mut all = [a, b];
        meet(&mut all);
        assert_eq!(all[0].at([1, 0]), "~1001 7", "{side}");
    }
}

#[test]
fn a_first_stroke_taken_back_leaves_nothing() {
    let mut a = Site::new(1, &Tiles::new(FORMAT));
    let mut b = a.clone();
    b.name = 2;
    a.paint(&[([3, -2], 1), ([4, -2], 2)]);
    b.hears(&a);
    b.paint(&[([4, -2], 7)]);
    a.hears(&b);
    a.undo();
    assert_eq!([a.at([3, -2]), a.at([4, -2])], ["", "~_ 7"]);
    assert_eq!(a.value().blocks().collect::<Vec<_>>(), [name(7)]);
}

#[test]
fn what_is_made_anew_takes_the_place_of_all_and_the_rest_is_left() {
    let [mut a, mut b] = two(3);
    a.paint(&[([0, 0], 1)]);
    b.paint(&[([2, 2], 7)]);
    let mut other = Tiles::new(TileFormat {
        channels: 5,
        ..FORMAT
    });
    other.put([([0, 0], block(50))]);
    a.set(&other);
    let mut all = [a, b];
    meet(&mut all);
    assert_eq!(all[1].value().format().channels, 5);
    assert_eq!([all[1].at([0, 0]), all[1].at([2, 2])], ["50", ""]);
    let left = left_out(&all[1].all);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].value().at([2, 2])[0].content, block(7));
}

/// However long somebody paints: what a stroke writes, and how many editions there are.
#[test]
fn a_thousand_strokes_do_not_pile_up() {
    // A layer of 10240 × 10240, strokes of twelve tiles.
    let mut a = Site::new(1, &square(40));
    let mut rng = Rng(7);
    let (mut most, mut all, mut editions) = (0, 0, 0);
    for n in 0..1000 {
        let (x, y) = (rng.below(37) as i32, rng.below(38) as i32);
        let places: Vec<_> = (0..12)
            .map(|i| ([x + i % 4, y + i / 4], n * 12 + i as u32))
            .collect();
        a.paint(&places);
        editions = editions.max(a.all.len());
        all += a.written;
        most = most.max(a.written);
    }
    // One with all of them: 22 bytes a tile.
    assert!(most < 1600 * 23, "{most}");
    assert!(editions <= 8, "{editions}");
    // (Twelve tiles are 250 bytes.)
    assert!(all / 1000 < 2600, "{}", all / 1000);
    assert_eq!(a.value().len(), 1600);
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

/// Three computers paint, take back and hear of each other in any order, some of it late: in the
/// end they all have the same, and nothing is there that somebody replaced who had seen it.
#[test]
fn whatever_happens_everybody_has_the_same() {
    for seed in 0..400 {
        let mut rng = Rng(seed);
        let side = if seed % 2 == 0 { 4 } else { 12 };
        let mut sites: Vec<Site> = (1..=3).map(|n| Site::new(n, &square(side))).collect();
        for step in 0..60 {
            let who = rng.below(3) as usize;
            match rng.below(10) {
                0..=4 => {
                    let count = 1 + rng.below(4);
                    let places: Vec<_> = (0..count)
                        .map(|i| {
                            let at = [0, 1].map(|_| rng.below(side as u64) as i32);
                            (at, step * 10 + i as u32)
                        })
                        .collect();
                    sites[who].paint(&places);
                }
                5 | 6 if !sites[who].undo.is_empty() => sites[who].undo(),
                _ => {
                    let other = sites[rng.below(3) as usize].clone();
                    sites[who].hears(&other);
                }
            }
        }
        meet(&mut sites);
        // Whoever paints on a place then is the only one there.
        sites[0].paint(&[([1, 1], 9999)]);
        meet(&mut sites);
        assert_eq!(sites[2].at([1, 1]), "9999", "{seed}");
    }
}

#[test]
fn what_is_damaged_or_later_is_not_read() {
    let bytes = encode(&edit(&[], &square(9), 5).new);
    assert!(decode(&bytes).is_some());
    for end in 0..bytes.len() {
        assert_eq!(decode(&bytes[..end]), None, "{end}");
    }
    let later = [&[FORMAT_BYTE + 1], &bytes[1..]].concat();
    assert_eq!(decode(&later), None);
    let mut rng = Rng(3);
    for _ in 0..2000 {
        let mut bad = bytes.clone();
        let at = rng.below(bad.len() as u64) as usize;
        bad[at] ^= 1 << rng.below(8);
        // (Read or not: it does not hang or panic.)
        let _ = decode(&bad).map(|e| merge(&[e]).is_some());
    }
}

const FORMAT_BYTE: u8 = super::FORMAT;

#[test]
fn as_json_and_back() {
    let mut tiles = Tiles::new(FORMAT);
    tiles.put([([1, 0], block(258)), ([0, 0], Content::Nothing)]);
    let json = serde_json::to_string(&tiles).unwrap();
    assert_eq!(
        json,
        r#"{"format":[256,4,1],"tiles":[[0,0,null],[1,0,"02010000000000000000000000000000"]]}"#
    );
    assert_eq!(serde_json::from_str::<Tiles>(&json).unwrap(), tiles);
    assert_eq!("0201".parse::<BlockName>(), Err(NotAName));
}
