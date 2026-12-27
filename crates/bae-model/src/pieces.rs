//! Values of many pieces that several people can change at once: the anchors of an outline
//! ([`crate::outline`]), and whatever else is [`Pieces`] (`docs/spec/draw-model.md` §7).
//!
//! Who edits such a value writes an edition of their own and takes away the ones they have seen;
//! one that somebody else wrote meanwhile stays beside it. So there is one edition nearly always,
//! and whoever reads more of them makes one of them ([`merge`]): of each piece what was changed
//! last. What comes out depends on which editions there are and on nothing else: not on who read
//! them first, or in what order they came, or whether who wrote one is still there.
//!
//! All that was ever written stays in a project's history. So of a large value an edition has only
//! what was changed ([`Edition::part`]), beside the one that has all; a few of these are made one
//! as they grow, and in the end all of it is written again.

use std::cmp::Reverse;
use std::fmt::Debug;

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

/// What the keys of editions begin with in an attribute's map.
pub const KEY: &str = "p:";

/// A value of many pieces in rows: the anchors of contours, the letters of a text.
pub trait Pieces: Clone + Debug + PartialEq {
    /// Tells its editions from those of others.
    const KIND: u8;
    /// Of two people who change the same one, one is last.
    type Piece: Clone + Debug + PartialEq;
    /// What a row has beside its pieces.
    type Row: Clone + Debug + PartialEq;

    fn rows(&self) -> Rows<Self>;
    fn from_rows(rows: Rows<Self>) -> Self;
    /// `piece` as it is read again after it was written.
    fn kept(piece: &Self::Piece) -> Self::Piece;

    fn write_row(row: &Self::Row, to: &mut Writer);
    fn read_row(from: &mut Reader<'_>) -> Option<Self::Row>;
    fn write_pieces<'p>(pieces: impl Iterator<Item = &'p Self::Piece>, to: &mut Writer)
    where
        Self: 'p;
    fn read_pieces(count: usize, from: &mut Reader<'_>) -> Option<Vec<Self::Piece>>;
}

pub type Rows<P> = Vec<(<P as Pieces>::Row, Vec<(PieceId, <P as Pieces>::Piece)>)>;

/// What a piece is known by while it is edited: which write made it, and its number in that. The
/// default: none has yet. Whoever changes a piece keeps this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PieceId {
    by: Stamp,
    n: u32,
}

/// Which write: later ones are greater, and of two at the same time one, for everybody the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Stamp {
    /// One more than any its author had seen.
    pub edit: u32,
    /// Where it was made: a number of the program's that has the project open.
    pub site: u64,
}

/// A piece with its last change.
#[derive(Clone, Debug, PartialEq)]
struct Known<P: Pieces> {
    id: PieceId,
    last: Stamp,
    piece: P::Piece,
}

/// A value as somebody wrote it, with what others need to put theirs together with it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Edition<P: Pieces> {
    pub by: Stamp,
    /// The write that all of it is from: one that kept no piece of what was there began anew.
    pub began: Stamp,
    /// The last write that changed the order of the pieces that were there, or a row.
    arranged: Stamp,
    /// It has only what was changed, and what that is beside.
    part: bool,
    rows: Vec<(P::Row, Vec<Known<P>>)>,
    /// The pieces deleted since it began, each with the last change of it that was seen.
    gone: Vec<(PieceId, Stamp)>,
}

impl<P: Pieces> Edition<P> {
    pub fn value(&self) -> P {
        let pieces = |known: &[Known<P>]| -> Vec<_> {
            let pieces = known.iter().map(|k| (k.id, k.piece.clone()));
            pieces.collect()
        };
        let rows = self.rows.iter().map(|(row, k)| (row.clone(), pieces(k)));
        P::from_rows(rows.collect())
    }

    fn pieces(&self) -> impl Iterator<Item = &Known<P>> {
        self.rows.iter().flat_map(|(_, known)| known)
    }

    fn len(&self) -> usize {
        self.rows.iter().map(|(_, known)| known.len()).sum()
    }

    /// Its rows, by which of `these` are in them.
    fn arrangement(&self, these: &HashSet<PieceId>) -> Vec<(&P::Row, Vec<PieceId>)> {
        let some = |known: &[Known<P>]| -> Vec<PieceId> {
            let ids = known.iter().map(|k| k.id);
            ids.filter(|id| these.contains(id)).collect()
        };
        let rows = self.rows.iter().map(|(row, known)| (row, some(known)));
        rows.filter(|(_, ids)| !ids.is_empty()).collect()
    }
}

// ---------------------------------------------------------------- reading

/// All editions as one, and how many of them could not be put together with the others: the value
/// began anew while they were edited.
pub(crate) fn merge<P: Pieces>(all: &[Edition<P>]) -> Option<(Edition<P>, usize)> {
    let began = all.iter().map(|e| e.began).max()?;
    let mut same: Vec<&Edition<P>> = all.iter().filter(|e| e.began == began).collect();
    let left_out = all.len() - same.len();
    // Whole ones first; parts in the order they were made: one is beside what an earlier one added.
    same.sort_by_key(|e| match e.part {
        false => (false, Reverse((e.arranged, e.by)), Stamp::default()),
        true => (true, Reverse(Default::default()), e.by),
    });
    let mut out = same[0].clone();
    for other in &same[1..] {
        put(&mut out, other);
    }
    Some((out, left_out))
}

/// The editions that [`merge`] leaves out.
pub(crate) fn left_out<P: Pieces>(all: &[Edition<P>]) -> Vec<&Edition<P>> {
    let began = all.iter().map(|e| e.began).max();
    let left = all.iter().filter(|e| Some(e.began) != began);
    left.collect()
}

/// Puts `other` into `all`.
fn put<P: Pieces>(all: &mut Edition<P>, other: &Edition<P>) {
    all.by = all.by.max(other.by);
    let mut gone: HashMap<PieceId, Stamp> = all.gone.iter().copied().collect();
    for (id, seen) in &other.gone {
        let last = gone.entry(*id).or_insert(*seen);
        *last = (*last).max(*seen);
    }
    let theirs: HashMap<PieceId, &Known<P>> = other.pieces().map(|k| (k.id, k)).collect();
    let mut here: HashSet<PieceId> = HashSet::default();
    for (_, pieces) in &mut all.rows {
        pieces.retain_mut(|known| {
            // As it was last.
            if let Some(there) = theirs.get(&known.id)
                && there.last > known.last
            {
                *known = (*there).clone();
            }
            // Deleted, unless it was changed since.
            let stays = gone.get(&known.id).is_none_or(|seen| *seen < known.last);
            if stays {
                here.insert(known.id);
            }
            stays
        });
    }
    // What is only there: new, or changed there while it was deleted here.
    for (row, pieces) in &other.rows {
        let mut before: Option<PieceId> = None;
        let mut new: Vec<Known<P>> = Vec::new();
        for known in pieces {
            if here.contains(&known.id) {
                if !new.is_empty() {
                    let beside = Beside::Before(known.id);
                    insert(&mut all.rows, std::mem::take(&mut new), beside);
                }
                before = Some(known.id);
            } else if gone.get(&known.id).is_none_or(|seen| *seen < known.last) {
                here.insert(known.id);
                match before {
                    Some(at) => {
                        insert(&mut all.rows, vec![known.clone()], Beside::After(at));
                        before = Some(known.id);
                    }
                    None => new.push(known.clone()),
                }
            }
        }
        if !new.is_empty() {
            all.rows.push((row.clone(), new));
        }
    }
    all.rows.retain(|(_, pieces)| !pieces.is_empty());
    // (In an order that is the same for everybody.)
    let mut seen = HashSet::default();
    let ids = all.gone.iter().chain(&other.gone).map(|(id, _)| *id);
    let ids: Vec<PieceId> = ids
        .filter(|id| !here.contains(id) && seen.insert(*id))
        .collect();
    all.gone = ids.into_iter().map(|id| (id, gone[&id])).collect();
}

enum Beside {
    Before(PieceId),
    After(PieceId),
}

fn insert<P: Pieces>(rows: &mut [(P::Row, Vec<Known<P>>)], new: Vec<Known<P>>, beside: Beside) {
    let (Beside::Before(id) | Beside::After(id)) = beside;
    for (_, pieces) in rows {
        if let Some(at) = pieces.iter().position(|k| k.id == id) {
            let at = at + usize::from(matches!(beside, Beside::After(_)));
            pieces.splice(at..at, new);
            return;
        }
    }
}

// ---------------------------------------------------------------- writing

/// Up to so many pieces an edition has all of them.
const FEW: usize = 64;
/// So many pieces on either side say where a new one is: it is found again if some are deleted at
/// the same time.
const BESIDE: usize = 2;

/// What an edit writes.
pub(crate) struct Written<P: Pieces> {
    /// How many others there are that did not fit.
    pub left_out: usize,
    pub new: Edition<P>,
    /// The editions that has, too: they go.
    pub taken: Vec<Stamp>,
    /// The value as it is now, its pieces with their ids.
    pub value: P,
}

/// What `site` writes to make `to` of what `had` is.
pub(crate) fn edit<P: Pieces>(had: &[Edition<P>], to: &P, site: u64) -> Written<P> {
    let now = merge(had).map(|(now, _)| now);
    let began = now.as_ref().map(|now| now.began);
    let last = had.iter().map(|e| e.by.edit).max().unwrap_or(0);
    let by = Stamp {
        edit: last.saturating_add(1),
        site,
    };
    let known: HashMap<PieceId, &Known<P>> = match &now {
        Some(now) => now.pieces().map(|k| (k.id, k)).collect(),
        None => HashMap::default(),
    };
    let rows = to.rows();
    let ids = || rows.iter().flat_map(|(_, pieces)| pieces).map(|(id, _)| id);
    let anew = !ids().any(|id| known.contains_key(id));
    let was_gone: HashSet<PieceId> = match &now {
        Some(now) => now.gone.iter().map(|(id, _)| *id).collect(),
        None => HashSet::default(),
    };
    let mut used = HashSet::default();
    let mut n = 0;
    let mut own = |(id, piece): (PieceId, P::Piece)| {
        let piece = P::kept(&piece);
        let first = id != PieceId::default() && used.insert(id);
        if let Some(was) = known.get(&id).filter(|_| first) {
            let last = if was.piece == piece { was.last } else { by };
            return Known { id, last, piece };
        }
        // (A deleted one comes back as itself, and so does a value that was deleted whole: an
        // undo.)
        let id = match first && (now.is_none() || was_gone.contains(&id)) {
            true => id,
            false => {
                let id = PieceId { by, n };
                n += 1;
                id
            }
        };
        let last = by;
        Known { id, last, piece }
    };
    let rows = rows.into_iter().map(|(row, pieces)| {
        let pieces = pieces.into_iter().map(&mut own).collect();
        (row, pieces)
    });
    let mut whole = Edition {
        by,
        began: by,
        arranged: by,
        part: false,
        rows: rows.collect(),
        gone: Vec::new(),
    };
    if let Some(now) = now.as_ref().filter(|_| !anew) {
        let here: HashSet<PieceId> = whole.pieces().map(|k| k.id).collect();
        whole.began = now.began;
        let deleted = now.pieces().filter(|k| !here.contains(&k.id));
        let deleted = deleted.map(|k| (k.id, k.last));
        let before = now.gone.iter().filter(|(id, _)| !here.contains(id));
        whole.gone = before.copied().chain(deleted).collect();
        let mut stay = here;
        stay.retain(|id| known.contains_key(id));
        if whole.arrangement(&stay) == now.arrangement(&stay) {
            whole.arranged = now.arranged;
        }
    }
    let value = whole.value();
    let left_out = had.iter().filter(|e| Some(e.began) != began).count();
    if let Some((new, taken)) = part_of(&whole, had) {
        return Written {
            new,
            taken,
            value,
            left_out,
        };
    }
    Written {
        // (One that did not fit stays, for somebody to look at.)
        taken: (had.iter().filter(|e| Some(e.began) == began))
            .map(|e| e.by)
            .collect(),
        new: whole,
        value,
        left_out,
    }
}

/// `whole`, just written over `had`, as what was changed alone; and which of `had` that has, too.
/// `None`: it is to be written whole.
fn part_of<P: Pieces>(whole: &Edition<P>, had: &[Edition<P>]) -> Option<(Edition<P>, Vec<Stamp>)> {
    let had: Vec<_> = had.iter().filter(|e| e.began == whole.began).collect();
    let full: Vec<_> = had.iter().filter(|e| !e.part).collect();
    if whole.arranged == whole.by || full.is_empty() || whole.len() <= FEW {
        return None;
    }
    let mut ids: HashSet<PieceId> = whole
        .pieces()
        .filter(|k| k.last == whole.by)
        .map(|k| k.id)
        .collect();
    let deleted =
        |e: &Edition<P>| -> HashSet<PieceId> { e.gone.iter().map(|(id, _)| *id).collect() };
    // What the parts had that are taken away. Each time as much is written again as was new, or
    // less than twice: few parts, and little written.
    let mut parts: Vec<_> = had.iter().filter(|e| e.part).collect();
    parts.sort_by_key(|e| (e.len() + e.gone.len(), e.by));
    let known_gone: HashSet<PieceId> = had.iter().flat_map(|e| deleted(e)).collect();
    // Those that whoever reads a part finds in place.
    let base = full.iter().flat_map(|e| e.pieces()).map(|k| k.id);
    let base: HashSet<PieceId> = base.filter(|id| !known_gone.contains(id)).collect();
    let mut gone: HashSet<PieceId> = deleted(whole);
    gone.retain(|id| !known_gone.contains(id));
    let mut taken = Vec::new();
    for part in parts {
        // (A new piece has a few others with it, which do not count.)
        if part.len() + part.gone.len() > 2 * (ids.len() + gone.len()) + 4 * BESIDE {
            break;
        }
        ids.extend(part.pieces().map(|k| k.id));
        gone.extend(deleted(part));
        taken.push(part.by);
    }
    if (ids.len() + gone.len()) * 4 > whole.len() {
        return None;
    }
    let mut rows: Vec<(P::Row, Vec<Known<P>>)> = Vec::new();
    for (row, pieces) in &whole.rows {
        // Those, and what new ones are beside.
        let mut wanted = vec![false; pieces.len()];
        for (i, known) in pieces.iter().enumerate() {
            if !ids.contains(&known.id) {
                continue;
            }
            let around = if base.contains(&known.id) { 0 } else { BESIDE };
            let end = pieces.len().min(i + around + 1);
            wanted[i.saturating_sub(around)..end].fill(true);
        }
        let mut last = None;
        for (i, known) in pieces.iter().enumerate().filter(|(i, _)| wanted[*i]) {
            if last.is_none_or(|last| last + 1 != i) {
                rows.push((row.clone(), Vec::new()));
            }
            last = Some(i);
            if let Some((_, pieces)) = rows.last_mut() {
                pieces.push(known.clone());
            }
        }
    }
    let part = Edition {
        part: true,
        rows,
        gone: (whole.gone.iter().filter(|(id, _)| gone.contains(id)))
            .copied()
            .collect(),
        ..whole.clone()
    };
    Some((part, taken))
}

// ---------------------------------------------------------------- taking back

/// What an edit changed, to take it back after others went on.
#[derive(Clone, Debug, PartialEq)]
pub struct Change<P: Pieces> {
    /// What each was and is.
    changed: Vec<(PieceId, P::Piece, P::Piece)>,
    removed: Vec<Placed<P>>,
    added: Vec<Placed<P>>,
    /// Another order, or other rows, or all of it: what it was and is.
    whole: Option<Box<(P, P)>>,
}

/// A piece and where it is.
#[derive(Clone, Debug, PartialEq)]
struct Placed<P: Pieces> {
    id: PieceId,
    piece: P::Piece,
    row: P::Row,
    /// The nearest first.
    before: Vec<PieceId>,
    after: Vec<PieceId>,
}

impl<P: Pieces> Change<P> {
    pub fn between(from: &P, to: &P) -> Self {
        let (was, is) = (from.rows(), to.rows());
        let ids = |rows: &Rows<P>| -> HashMap<PieceId, P::Piece> {
            let pieces = rows.iter().flat_map(|(_, pieces)| pieces);
            pieces.cloned().collect()
        };
        let (before, after) = (ids(&was), ids(&is));
        let arrangement = |rows: &Rows<P>| -> Vec<(P::Row, Vec<PieceId>)> {
            let one = |(row, pieces): &(P::Row, Vec<(PieceId, P::Piece)>)| {
                let ids = pieces.iter().map(|(id, _)| *id);
                let both = |id: &PieceId| before.contains_key(id) && after.contains_key(id);
                let ids: Vec<_> = ids.filter(both).collect();
                (!ids.is_empty()).then(|| (row.clone(), ids))
            };
            rows.iter().filter_map(one).collect()
        };
        let mut out = Change {
            changed: Vec::new(),
            removed: Vec::new(),
            added: Vec::new(),
            whole: None,
        };
        let both = arrangement(&was);
        if both.is_empty() || both != arrangement(&is) {
            out.whole = Some(Box::new((from.clone(), to.clone())));
            return out;
        }
        for (_, pieces) in &was {
            for (id, piece) in pieces {
                if let Some(now) = after.get(id).filter(|now| *now != piece) {
                    out.changed.push((*id, piece.clone(), now.clone()));
                }
            }
        }
        let only = |rows: &Rows<P>, other: &HashMap<PieceId, P::Piece>| {
            let mut out = Vec::new();
            for (row, pieces) in rows {
                for (i, (id, piece)) in pieces.iter().enumerate() {
                    if !other.contains_key(id) {
                        let ids = |some: &[(PieceId, P::Piece)]| -> Vec<PieceId> {
                            some.iter().map(|(id, _)| *id).collect()
                        };
                        let mut before = ids(&pieces[i.saturating_sub(BESIDE)..i]);
                        before.reverse();
                        out.push(Placed {
                            id: *id,
                            piece: piece.clone(),
                            row: row.clone(),
                            before,
                            after: ids(&pieces[i + 1..pieces.len().min(i + 1 + BESIDE)]),
                        });
                    }
                }
            }
            out
        };
        out.removed = only(&was, &after);
        out.added = only(&is, &before);
        out
    }

    pub fn inverse(&self) -> Self {
        let change = self.clone();
        let turned = |(id, was, is)| (id, is, was);
        Change {
            changed: change.changed.into_iter().map(turned).collect(),
            removed: change.added,
            added: change.removed,
            whole: change.whole.map(|w| Box::new((w.1, w.0))),
        }
    }

    /// `now` with this done to it. A piece that others changed since stays as they have it.
    pub fn on(&self, now: &P) -> P {
        if let Some(whole) = &self.whole {
            let (from, to) = &**whole;
            // (With the ids: as it was.)
            if now.rows() == from.rows() {
                return to.clone();
            }
            return pieces_of(from, to).on_pieces(now, Some((from, to)));
        }
        self.on_pieces(now, None)
    }

    /// `rows`: what the rows were and are to be.
    fn on_pieces(&self, now: &P, rows: Option<(&P, &P)>) -> P {
        let mut out = now.rows();
        let changed: HashMap<PieceId, (&P::Piece, &P::Piece)> = self
            .changed
            .iter()
            .map(|(id, was, is)| (*id, (was, is)))
            .collect();
        let removed: HashMap<PieceId, &P::Piece> =
            self.removed.iter().map(|p| (p.id, &p.piece)).collect();
        let mut here = HashSet::default();
        for (_, pieces) in &mut out {
            pieces.retain_mut(|(id, piece)| {
                if let Some((was, is)) = changed.get(id)
                    && *was == piece
                {
                    *piece = (*is).clone();
                }
                let stays = removed.get(id).is_none_or(|was| *was != piece);
                if stays {
                    here.insert(*id);
                }
                stays
            });
        }
        let mut left: Vec<&Placed<P>> = self.added.iter().collect();
        left.retain(|placed| here.insert(placed.id));
        // What is beside something that is there first: that is then there for the others. (Now
        // from the first on, now from the last.)
        while !left.is_empty() {
            let count = left.len();
            left.retain(|placed| !place(&mut out, placed));
            left.reverse();
            if left.len() == count {
                // Nothing of theirs is there: they are a row of their own.
                let first = left.iter().position(|p| p.before.is_empty()).unwrap_or(0);
                let first = left.remove(first);
                let new = (first.id, first.piece.clone());
                out.push((first.row.clone(), vec![new]));
            }
        }
        // A row that nobody else changed.
        if let Some((from, to)) = rows {
            let row_of = |rows: &Rows<P>, id: PieceId| {
                let has = |(_, pieces): &&(P::Row, Vec<(PieceId, P::Piece)>)| {
                    pieces.iter().any(|(there, _)| *there == id)
                };
                rows.iter().find(has).map(|(row, _)| row.clone())
            };
            let (was, is) = (from.rows(), to.rows());
            for (row, pieces) in &mut out {
                let known = pieces.iter().find_map(|(id, _)| {
                    let (was, is) = (row_of(&was, *id)?, row_of(&is, *id)?);
                    Some((was, is))
                });
                if let Some((was, is)) = known
                    && was == *row
                {
                    *row = is;
                }
            }
        }
        out.retain(|(_, pieces)| !pieces.is_empty());
        P::from_rows(out)
    }
}

/// Where a piece goes in `rows`: beside the nearest that was beside it.
fn place_of<P: Pieces>(rows: &Rows<P>, placed: &Placed<P>) -> Option<(usize, usize)> {
    let find = |id: &PieceId| {
        rows.iter().enumerate().find_map(|(row, (_, pieces))| {
            Some((row, pieces.iter().position(|(there, _)| there == id)?))
        })
    };
    let after = placed.before.iter().find_map(find).map(|(r, i)| (r, i + 1));
    after.or_else(|| placed.after.iter().find_map(find))
}

/// Puts it there. `false`: nothing that was beside it is there.
fn place<P: Pieces>(rows: &mut Rows<P>, placed: &Placed<P>) -> bool {
    let at = place_of(rows, placed);
    if let Some((row, i)) = at {
        rows[row].1.insert(i, (placed.id, placed.piece.clone()));
    }
    at.is_some()
}

/// [`Change::between`] without the order and the rows.
fn pieces_of<P: Pieces>(from: &P, to: &P) -> Change<P> {
    let one_row = |value: &P| {
        let mut rows = value.rows();
        let row = rows.first().map(|(row, _)| row.clone());
        let all: Vec<_> = rows.drain(..).flat_map(|(_, pieces)| pieces).collect();
        (row, all)
    };
    let ((row, was), (_, is)) = (one_row(from), one_row(to));
    let ids = |all: &[(PieceId, P::Piece)]| -> HashMap<PieceId, P::Piece> {
        all.iter().cloned().collect()
    };
    let (before, after) = (ids(&was), ids(&is));
    let changed = was.iter().filter_map(|(id, piece)| {
        let now = after.get(id).filter(|now| *now != piece)?;
        Some((*id, piece.clone(), now.clone()))
    });
    let only =
        |all: &[(PieceId, P::Piece)], other: &HashMap<PieceId, P::Piece>| -> Vec<Placed<P>> {
            let Some(row) = &row else { return Vec::new() };
            let new = all
                .iter()
                .enumerate()
                .filter(|(_, (id, _))| !other.contains_key(id));
            let place = |(i, (id, piece)): (usize, &(PieceId, P::Piece))| Placed {
                id: *id,
                piece: piece.clone(),
                row: row.clone(),
                before: i.checked_sub(1).map(|i| all[i].0).into_iter().collect(),
                after: all.get(i + 1).map(|(id, _)| *id).into_iter().collect(),
            };
            new.map(place).collect()
        };
    Change {
        changed: changed.collect(),
        removed: only(&was, &after),
        added: only(&is, &before),
        whole: None,
    }
}

// ---------------------------------------------------------------- as bytes

const FORMAT: u8 = 1;

/// Numbers in as few bytes as they need.
#[derive(Debug, Default)]
pub struct Writer {
    out: Vec<u8>,
    sites: Vec<u64>,
}

impl Writer {
    /// That knows the numbers of these programs, which [`Writer::stamp`] then writes in a byte.
    pub(crate) fn of(sites: impl Iterator<Item = u64>) -> Self {
        let mut w = Writer::default();
        for site in sites {
            if w.sites.last() != Some(&site) && !w.sites.contains(&site) {
                w.sites.push(site);
            }
        }
        w
    }

    pub(crate) fn write_sites(&mut self) {
        self.number(self.sites.len() as u64);
        for site in self.sites.clone() {
            self.out.extend(site.to_le_bytes());
        }
    }

    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        self.out.extend(bytes);
    }

    pub(crate) fn done(self) -> Vec<u8> {
        self.out
    }

    pub fn byte(&mut self, v: u8) {
        self.out.push(v);
    }

    pub fn number(&mut self, mut v: u64) {
        while v >= 128 {
            self.out.push(v as u8 | 128);
            v >>= 7;
        }
        self.out.push(v as u8);
    }

    pub fn signed(&mut self, v: i64) {
        self.number(((v << 1) ^ (v >> 63)) as u64);
    }

    pub(crate) fn stamp(&mut self, stamp: Stamp) {
        self.number(stamp.edit.into());
        let site = self.sites.iter().position(|s| *s == stamp.site);
        self.number(site.expect("collected before") as u64);
    }

    fn id(&mut self, id: PieceId) {
        self.stamp(id.by);
        self.number(id.n.into());
    }

    /// How many in a row follow from the first one, and that.
    fn runs<T: std::marker::Copy>(
        &mut self,
        all: &[T],
        follows: impl Fn(T, T, usize) -> bool,
        write: impl Fn(&mut Self, T),
    ) {
        let mut rest = all;
        while let Some(first) = rest.first() {
            let run = (1..rest.len()).find(|i| !follows(*first, rest[*i], *i));
            let run = run.unwrap_or(rest.len());
            self.number(run as u64);
            write(self, *first);
            rest = &rest[run..];
        }
    }
}

pub(crate) fn encode<P: Pieces>(edition: &Edition<P>) -> Vec<u8> {
    let stamps = [edition.by, edition.began, edition.arranged].into_iter();
    let stamps = stamps.chain(edition.pieces().flat_map(|k| [k.id.by, k.last]));
    let gone = edition.gone.iter().flat_map(|(id, last)| [id.by, *last]);
    let mut w = Writer::of(stamps.chain(gone).map(|s| s.site));
    w.byte(P::KIND);
    w.byte(FORMAT);
    w.write_sites();
    for stamp in [edition.by, edition.began, edition.arranged] {
        w.stamp(stamp);
    }
    w.byte(edition.part.into());
    w.number(edition.rows.len() as u64);
    for (row, pieces) in &edition.rows {
        w.number(pieces.len() as u64);
        P::write_row(row, &mut w);
        P::write_pieces(pieces.iter().map(|k| &k.piece), &mut w);
    }
    let ids: Vec<PieceId> = edition.pieces().map(|k| k.id).collect();
    let next = |a: PieceId, b: PieceId, by: usize| {
        let by = u32::try_from(by).ok();
        a.by == b.by && by.and_then(|by| a.n.checked_add(by)) == Some(b.n)
    };
    w.runs(&ids, next, Writer::id);
    let changes: Vec<Stamp> = edition.pieces().map(|k| k.last).collect();
    w.runs(&changes, |a, b, _| a == b, Writer::stamp);
    w.number(edition.gone.len() as u64);
    for (id, last) in &edition.gone {
        w.id(*id);
        w.stamp(*last);
    }
    w.out
}

#[derive(Debug)]
pub struct Reader<'b> {
    rest: &'b [u8],
    sites: Vec<u64>,
}

impl<'b> Reader<'b> {
    pub(crate) fn of(bytes: &'b [u8]) -> Self {
        Reader {
            rest: bytes,
            sites: Vec::new(),
        }
    }

    pub(crate) fn read_sites(&mut self) -> Option<()> {
        for _ in 0..self.count()? {
            let site = self.chunk()?;
            self.sites.push(u64::from_le_bytes(site));
        }
        Some(())
    }

    pub(crate) fn chunk<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (chunk, rest) = self.rest.split_first_chunk::<N>()?;
        self.rest = rest;
        Some(*chunk)
    }

    pub fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.rest.split_first()?;
        self.rest = rest;
        Some(*first)
    }

    pub fn number(&mut self) -> Option<u64> {
        let mut out = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            out |= u64::from(byte & 127) << shift;
            if byte < 128 {
                return Some(out);
            }
        }
        None
    }

    pub fn signed(&mut self) -> Option<i64> {
        let v = self.number()?;
        Some((v >> 1) as i64 ^ -((v & 1) as i64))
    }

    fn small(&mut self) -> Option<u32> {
        self.number()?.try_into().ok()
    }

    /// Of things that take a byte each at least: a damaged number is not believed.
    pub(crate) fn count(&mut self) -> Option<usize> {
        let count = usize::try_from(self.number()?).ok()?;
        (count <= self.rest.len()).then_some(count)
    }

    pub(crate) fn stamp(&mut self) -> Option<Stamp> {
        let edit = self.small()?;
        let site = usize::try_from(self.number()?).ok()?;
        let site = *self.sites.get(site)?;
        Some(Stamp { edit, site })
    }

    fn id(&mut self) -> Option<PieceId> {
        let (by, n) = (self.stamp()?, self.small()?);
        Some(PieceId { by, n })
    }
}

/// `None`: it is of something else, or damaged, or of a later version.
pub(crate) fn decode<P: Pieces>(bytes: &[u8]) -> Option<Edition<P>> {
    let mut r = Reader::of(bytes);
    if [r.byte()?, r.byte()?] != [P::KIND, FORMAT] {
        return None;
    }
    r.read_sites()?;
    let [by, began, arranged] = [r.stamp()?, r.stamp()?, r.stamp()?];
    let part = r.byte()? != 0;
    let mut rows = Vec::new();
    let mut all = 0;
    for _ in 0..r.count()? {
        let count = r.count()?;
        let row = P::read_row(&mut r)?;
        let pieces = P::read_pieces(count, &mut r)?;
        let known = pieces.into_iter().map(|piece| Known {
            id: PieceId::default(),
            last: by,
            piece,
        });
        rows.push((row, known.collect::<Vec<Known<P>>>()));
        all += count;
    }
    let mut ids = Vec::with_capacity(all);
    while ids.len() < all {
        let (run, id) = (r.small()?, r.id()?);
        if run == 0 || run as usize > all - ids.len() {
            return None;
        }
        for i in 0..run {
            let n = id.n.checked_add(i)?;
            ids.push(PieceId { n, ..id });
        }
    }
    let mut changes = Vec::with_capacity(all);
    while changes.len() < all {
        let (run, last) = (r.small()? as usize, r.stamp()?);
        if run == 0 || run > all - changes.len() {
            return None;
        }
        changes.resize(changes.len() + run, last);
    }
    let known = rows.iter_mut().flat_map(|(_, pieces)| pieces);
    for (known, (id, last)) in known.zip(ids.into_iter().zip(changes)) {
        (known.id, known.last) = (id, last);
    }
    let mut gone = Vec::new();
    for _ in 0..r.count()? {
        gone.push((r.id()?, r.stamp()?));
    }
    Some(Edition {
        by,
        began,
        arranged,
        part,
        rows,
        gone,
    })
}

#[cfg(test)]
mod tests;
