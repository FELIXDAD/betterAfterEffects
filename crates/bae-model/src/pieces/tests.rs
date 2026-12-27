use super::*;
use crate::outline::{Anchor, Contour, Outline};

const SQUARE: [[f64; 2]; 4] = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];

fn outline(points: &[[f64; 2]]) -> Outline {
    Outline::new(vec![Contour {
        closed: true,
        anchors: points.iter().map(|p| Anchor::corner(*p)).collect(),
    }])
}

fn points(o: &Outline) -> Vec<[f64; 2]> {
    o.anchors().map(|a| a.at).collect()
}

fn at(o: &mut Outline, i: usize) -> &mut Anchor {
    &mut o.contours[0].anchors[i]
}

fn ids<P: Pieces>(value: &P) -> Vec<PieceId> {
    let rows = value.rows();
    rows.iter()
        .flat_map(|(_, p)| p)
        .map(|(id, _)| *id)
        .collect()
}

/// Somebody who has the project open: the editions that reached them.
#[derive(Clone, Debug)]
struct Site<P: Pieces> {
    name: u64,
    all: Vec<Edition<P>>,
    /// Those that they know somebody took away.
    taken: Vec<Stamp>,
    /// All that they wrote.
    written: usize,
}

fn first<P: Pieces>(value: &P) -> Edition<P> {
    edit(&[], value, 9).new
}

impl<P: Pieces> Site<P> {
    fn new(name: u64, first: &Edition<P>) -> Self {
        Site {
            name,
            all: vec![first.clone()],
            taken: Vec::new(),
            written: 0,
        }
    }

    fn value(&self) -> P {
        merge(&self.all).unwrap().0.value()
    }

    fn write(&mut self, change: impl FnOnce(&mut P)) {
        let mut to = self.value();
        change(&mut to);
        self.set(&to);
    }

    fn set(&mut self, to: &P) {
        let written = edit(&self.all, to, self.name);
        let bytes = encode(&written.new);
        self.written += bytes.len();
        // (As it is read again.)
        assert_eq!(decode(&bytes).as_ref(), Some(&written.new));
        self.taken.extend(&written.taken);
        self.all.push(written.new);
        self.all.retain(|e| !written.taken.contains(&e.by));
        let now = self.value();
        assert_eq!((&now, ids(&now)), (&written.value, ids(&written.value)));
    }

    /// What `other` has reaches them.
    fn hears(&mut self, other: &Site<P>) {
        self.taken.extend(&other.taken);
        for edition in &other.all {
            if !self.all.iter().any(|e| e.by == edition.by) {
                self.all.push(edition.clone());
            }
        }
        let taken = &self.taken;
        self.all.retain(|e| !taken.contains(&e.by));
    }
}

fn all_hear<P: Pieces>(sites: &mut [Site<P>], from: usize) {
    let heard = sites[from].clone();
    sites.iter_mut().for_each(|s| s.hears(&heard));
}

/// Whatever three people did at once, and in whatever order it comes together, also when who did it
/// is not there any more: everybody has the same.
fn together<P: Pieces>(start: &P, edits: [&dyn Fn(&mut P); 3]) -> P {
    let first = first(start);
    let mut sites = [1, 2, 3].map(|name| Site::new(name, &first));
    for (site, edit) in sites.iter_mut().zip(edits) {
        site.write(edit);
    }
    let mut results = Vec::new();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        // They are all gone; somebody else finds what they left, one after the other.
        let mut late = Site::new(7, &first);
        for i in order {
            late.hears(&sites[i]);
        }
        results.push(late.value());
        // Or they meet one after the other themselves.
        let mut here = sites.clone();
        order.iter().for_each(|i| all_hear(&mut here, *i));
        results.extend(here.iter().map(Site::value));
        // Who goes on is heard by all.
        let same = here[order[0]].value();
        here[order[0]].set(&same);
        all_hear(&mut here, order[0]);
        assert!(
            here.iter()
                .all(|s| s.value() == same && ids(&s.value()) == ids(&same))
        );
    }
    let first = results[0].clone();
    assert!(results.iter().all(|r| *r == first && ids(r) == ids(&first)));
    first
}

#[test]
fn different_anchors_that_three_people_move_all_stay_moved() {
    let all = together(
        &outline(&SQUARE),
        [
            &|o| at(o, 0).at = [-5.0, -5.0],
            &|o| at(o, 1).at = [15.0, 0.0],
            &|o| at(o, 2).out = [3.0, 0.0],
        ],
    );
    let expected = [[-5.0, -5.0], [15.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
    assert_eq!(points(&all), expected);
    assert_eq!(all.contours[0].anchors[2].out, [3.0, 0.0]);
}

#[test]
fn anchors_are_added_and_deleted_at_once() {
    let square = outline(&SQUARE);
    let add = |o: &mut Outline, i: usize, p: [f64; 2]| {
        o.contours[0].anchors.insert(i, Anchor::corner(p));
    };
    let remove = |o: &mut Outline, i: usize| {
        o.contours[0].anchors.remove(i);
    };
    let all = together(
        &square,
        [&|o| add(o, 1, [5.0, -1.0]), &|o| remove(o, 2), &|o| {
            add(o, 4, [-1.0, 5.0])
        }],
    );
    let expected = [
        [0.0, 0.0],
        [5.0, -1.0],
        [10.0, 0.0],
        [0.0, 10.0],
        [-1.0, 5.0],
    ];
    assert_eq!(points(&all), expected);
    // Deleted by one and moved by another it stays; opened by a third it is open.
    let all = together(
        &square,
        [&|o| remove(o, 0), &|o| at(o, 0).at = [1.0, 1.0], &|o| {
            o.contours[0].closed = false
        }],
    );
    assert_eq!(points(&all).len(), 4);
    assert!(points(&all).contains(&[1.0, 1.0]));
    assert!(!all.contours[0].closed);
    // Deleted by two.
    let all = together(&square, [&|o| remove(o, 3), &|o| remove(o, 3), &|_| {}]);
    assert_eq!(points(&all), SQUARE[..3]);
}

/// The same one: who was last, for everybody.
#[test]
fn an_anchor_two_people_move_is_where_one_of_them_has_it() {
    let move_to = |o: &mut Outline, x: f64| at(o, 0).at = [x, 0.0];
    let square = outline(&SQUARE);
    let all = together(
        &square,
        [&|o| move_to(o, 1.0), &|o| move_to(o, 2.0), &|_| {}],
    );
    assert_eq!(points(&all)[0], [2.0, 0.0]);
    let first = first(&square);
    let (mut a, mut b) = (Site::new(5, &first), Site::new(1, &first));
    a.write(|o| move_to(o, 1.0));
    b.hears(&a);
    b.write(|o| move_to(o, 2.0));
    a.hears(&b);
    assert_eq!(points(&a.value())[0], [2.0, 0.0]);
    assert_eq!(a.all.len(), 1);
}

/// Another outline in its place: what others did to the old one is not put into it, and is not
/// lost either, also when somebody goes on.
#[test]
fn a_value_that_began_anew_keeps_what_did_not_fit() {
    let (square, circle) = (
        outline(&SQUARE),
        outline(&[[0.0, 5.0], [5.0, 0.0], [10.0, 5.0]]),
    );
    let all = together(
        &square,
        [
            &|o| *o = circle.clone(),
            &|o| at(o, 1).at = [15.0, 0.0],
            &|_| {},
        ],
    );
    assert_eq!(all, circle);
    let first = first(&square);
    let (mut a, mut b) = (Site::new(1, &first), Site::new(2, &first));
    a.write(|o| *o = circle.clone());
    b.write(|o| at(o, 1).at = [15.0, 0.0]);
    a.hears(&b);
    for _ in 0..2 {
        assert_eq!(merge(&a.all).unwrap().1, 1);
        let began = merge(&a.all).unwrap().0.began;
        let left = a.all.iter().find(|e| e.began != began).unwrap();
        assert_eq!(points(&left.value())[1], [15.0, 0.0]);
        a.write(|o| at(o, 0).smooth = true);
        a.write(|o| *o = square.clone());
    }
}

// ---------------------------------------------------------------- large values

fn traced(count: usize) -> Outline {
    let anchor = |i: usize| {
        let a = i as f64 * 0.37;
        Anchor {
            at: [i as f64 + 3.0 * a.sin(), 200.0 + 40.0 * (a * 0.13).cos()],
            into: [-0.5 * a.cos(), -0.31],
            out: [0.5 * a.cos(), 0.31],
            smooth: true,
            id: PieceId::default(),
        }
    };
    Outline::new(vec![Contour {
        closed: true,
        anchors: (0..count).map(anchor).collect(),
    }])
}

/// Who edits a large outline writes what they changed.
#[test]
fn a_large_value_is_written_in_parts() {
    let first = first(&traced(3000));
    let whole = encode(&first).len();
    assert!(whole < 78_000, "{whole}");
    let mut site = Site::new(1, &first);
    site.write(|o| at(o, 1500).at[0] += 1.0);
    assert!(site.written < 120, "{}", site.written);
    assert_eq!(site.all.len(), 2);
    // The same anchor a hundred times.
    for _ in 0..100 {
        site.write(|o| at(o, 1500).at[1] += 0.25);
    }
    assert!(site.written < 12_000, "{}", site.written);
    assert_eq!(site.all.len(), 2);
    // Each time another one, and some go and some come.
    site.written = 0;
    for i in 0..90 {
        site.write(|o| match i % 3 {
            0 => drop(o.contours[0].anchors.remove(i * 7)),
            1 => o.contours[0]
                .anchors
                .insert(i * 11, Anchor::corner([0.5, i as f64])),
            _ => at(o, i * 31).at[0] -= 0.125,
        });
        assert!(site.all.len() < 10, "{}", site.all.len());
    }
    assert!(site.written < whole, "{}", site.written);
    assert_eq!(site.value().contours.len(), 1);
    // Most of it: whole again.
    site.write(|o| {
        o.contours[0]
            .anchors
            .iter_mut()
            .for_each(|a| a.at[1] += 1.0)
    });
    assert_eq!(site.all.len(), 1);
}

/// What three people do to a large outline, in parts, comes together as well.
#[test]
fn parts_of_several_people_come_together() {
    let big = traced(400);
    let all = together(
        &big,
        [
            &|o| at(o, 10).at = [0.0, 0.0],
            &|o| {
                o.contours[0].anchors.remove(20);
                o.contours[0].anchors.insert(10, Anchor::corner([1.0, 1.0]));
            },
            &|o| o.contours[0].anchors.insert(11, Anchor::corner([2.0, 2.0])),
        ],
    );
    assert_eq!((all.contours.len(), points(&all).len()), (1, 401));
    assert_eq!(points(&all)[10..13], [[1.0, 1.0], [0.0, 0.0], [2.0, 2.0]]);
}

/// Three people edit for a while, each hearing of the others only now and then.
fn for_a_while(seed: u64, start: &Outline) {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut next = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 20) as usize % below.max(1)
    };
    let first = first(start);
    let mut sites = [1, 2, 3].map(|name| Site::new(name, &first));
    let mut undo: Vec<(usize, Change<Outline>)> = Vec::new();
    for _ in 0..12 {
        let who = next(3);
        match next(5) {
            0 => {
                let other = sites[next(3)].clone();
                sites[who].hears(&other);
                continue;
            }
            1 => {
                let last = undo.iter().rposition(|(by, _)| *by == who);
                if let Some(i) = last {
                    let change = undo.remove(i).1.inverse();
                    let to = change.on(&sites[who].value());
                    sites[who].set(&to);
                }
                continue;
            }
            _ => {}
        }
        let (what, place, by) = (next(12), next(9999), next(50) as f64);
        let before = sites[who].value();
        sites[who].write(|o| {
            let count = o.contours.len();
            let Some(contour) = o.contours.get_mut(place % count.max(1)) else {
                return *o = outline(&SQUARE);
            };
            let i = place % contour.anchors.len().max(1);
            match what {
                0 => contour.closed = !contour.closed,
                1 => contour.anchors.reverse(),
                2 | 3 => contour.anchors.insert(i, Anchor::corner([by, 1.0])),
                4 | 5 if contour.anchors.len() > 1 => drop(contour.anchors.remove(i)),
                6 if i > 0 => {
                    let anchors = contour.anchors.split_off(i);
                    let closed = false;
                    o.contours.push(Contour { closed, anchors });
                }
                7 if by < 3.0 => *o = outline(&[[by, by], [9.0, 9.0]]),
                _ => contour.anchors[i].at = [by, by],
            }
        });
        undo.push((who, Change::between(&before, &sites[who].value())));
    }
    for from in [0, 1, 2, 0, 1] {
        all_hear(&mut sites, from);
    }
    let end = sites[0].value();
    for site in &sites[1..] {
        assert_eq!(site.value(), end, "seed {seed}");
        assert_eq!(ids(&site.value()), ids(&end), "seed {seed}");
    }
}

#[test]
fn whatever_is_done_all_end_with_the_same() {
    (1..=300).for_each(|seed| for_a_while(seed, &outline(&SQUARE)));
    (1..=100).for_each(|seed| for_a_while(seed, &traced(200)));
}

// ---------------------------------------------------------------- taking back

#[test]
fn an_undo_leaves_what_others_did_since() {
    let from = first(&outline(&SQUARE)).value();
    let mut to = from.clone();
    at(&mut to, 0).at = [-5.0, 0.0];
    to.contours[0].anchors.remove(3);
    let undo = Change::between(&from, &to).inverse();
    let mut later = to.clone();
    at(&mut later, 1).at = [20.0, 0.0];
    let expected = [[0.0, 0.0], [20.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
    assert_eq!(points(&undo.on(&later)), expected);
    // Somebody else moved the same anchor: theirs.
    at(&mut later, 0).at = [-9.0, 0.0];
    assert_eq!(points(&undo.on(&later))[0], [-9.0, 0.0]);
    assert_eq!(undo.on(&to), from);
    assert_eq!(undo.inverse().on(&from), to);
    // Opened, and closed again.
    let mut open = from.clone();
    open.contours[0].closed = false;
    let undo = Change::between(&from, &open).inverse();
    let mut later = open.clone();
    at(&mut later, 2).at = [11.0, 11.0];
    let back = undo.on(&later);
    assert!(back.contours[0].closed);
    assert_eq!(points(&back)[2], [11.0, 11.0]);
}

/// Those beside a deleted one can be gone as well: they all come back into the same contour, in
/// their order, whatever others deleted meanwhile.
#[test]
fn an_undo_brings_back_many_beside_each_other() {
    let from = first(&traced(12)).value();
    for (at, count) in [(0, 3), (0, 11), (4, 5), (9, 3), (1, 1), (0, 12)] {
        let mut to = from.clone();
        to.contours[0].anchors.drain(at..at + count);
        let undo = Change::between(&from, &to).inverse();
        assert_eq!(undo.on(&to), from, "{at} {count}");
        // One that stayed is gone, too.
        if to.contours[0].anchors.len() > 1 {
            let mut later = to.clone();
            let gone = later.contours[0].anchors.remove(0);
            let back = undo.on(&later);
            let mut expected = points(&from);
            expected.retain(|p| *p != gone.at);
            assert_eq!(back.contours.len(), 1, "{at} {count}");
            assert_eq!(points(&back), expected, "{at} {count}");
        }
    }
}

/// An undo of a large outline's anchor has that anchor, not two outlines.
#[test]
fn an_undo_is_as_large_as_what_was_changed() {
    let from = first(&traced(10_000)).value();
    let mut to = from.clone();
    at(&mut to, 77).at = [0.0, 0.0];
    let undo = Change::between(&from, &to);
    assert!(undo.whole.is_none());
    assert_eq!(
        (undo.changed.len(), undo.added.len(), undo.removed.len()),
        (1, 0, 0)
    );
}

// ---------------------------------------------------------------- bytes

#[test]
fn bytes_are_few_and_damaged_ones_are_refused() {
    let anchors = (0..12).map(|i| {
        let a = f64::from(i) * std::f64::consts::TAU / 12.0;
        Anchor {
            at: [15.0 * a.cos(), 12.0 * a.sin()],
            into: [2.5 * a.sin(), -2.5 * a.cos()],
            out: [-2.5 * a.sin(), 2.5 * a.cos()],
            smooth: true,
            id: PieceId::default(),
        }
    });
    let closed = true;
    let anchors: Vec<Anchor> = anchors.collect();
    let round = Outline::new(vec![Contour { closed, anchors }]);
    let edition = edit(&[], &round, 0x1234_5678_9ABC_DEF0).new;
    let bytes = encode(&edition);
    assert!(bytes.len() < 320, "{}", bytes.len());
    for (kept, given) in edition.value().anchors().zip(round.anchors()) {
        assert!((kept.at[0] - given.at[0]).abs() <= 0.5e-6);
    }
    for end in 0..bytes.len() {
        assert_eq!(decode::<Outline>(&bytes[..end]), None);
    }
    for i in 0..bytes.len() {
        for bit in [1, 16, 128] {
            let mut damaged = bytes.clone();
            damaged[i] ^= bit;
            let _ = decode::<Outline>(&damaged);
        }
    }
}

// ---------------------------------------------------------------- not only anchors

/// Letters, each with the number of its style: a text will be kept like this.
#[derive(Clone, Debug, PartialEq)]
struct Letters(Vec<(PieceId, (char, u8))>);

impl Pieces for Letters {
    const KIND: u8 = 200;
    type Piece = (char, u8);
    type Row = ();

    fn rows(&self) -> Rows<Self> {
        vec![((), self.0.clone())]
    }
    fn from_rows(rows: Rows<Self>) -> Self {
        Letters(rows.into_iter().flat_map(|(_, all)| all).collect())
    }
    fn kept(piece: &(char, u8)) -> (char, u8) {
        *piece
    }
    fn write_row(_: &(), _: &mut Writer) {}
    fn read_row(_: &mut Reader<'_>) -> Option<()> {
        Some(())
    }
    fn write_pieces<'p>(pieces: impl Iterator<Item = &'p (char, u8)>, to: &mut Writer) {
        for (letter, style) in pieces {
            to.number(u32::from(*letter).into());
            to.byte(*style);
        }
    }
    fn read_pieces(count: usize, from: &mut Reader<'_>) -> Option<Vec<(char, u8)>> {
        let one = |_| {
            let letter = char::from_u32(from.number()?.try_into().ok()?)?;
            Some((letter, from.byte()?))
        };
        (0..count).map(one).collect()
    }
}

#[test]
fn letters_that_several_people_write_all_stay() {
    let letters = |text: &str| -> Vec<(PieceId, (char, u8))> {
        let all = text.chars().map(|c| (PieceId::default(), (c, 0)));
        all.collect()
    };
    let start = Letters(letters("今天开会"));
    let all = together(
        &start,
        [
            &|t| drop(t.0.splice(2..2, letters("下午"))),
            &|t| t.0[2..].iter_mut().for_each(|(_, (_, style))| *style = 1),
            &|t| t.0.extend(letters("，带电脑")),
        ],
    );
    let text: String = all.0.iter().map(|(_, (c, _))| *c).collect();
    assert_eq!(text, "今天下午开会，带电脑");
    let bold: String = all.0.iter().filter(|l| l.1.1 == 1).map(|l| l.1.0).collect();
    assert_eq!(bold, "开会");
}
