//! Anchors and pieces of paths are deleted: what Delete does with the direct selection tool.

use super::art::{copies, delete};
use super::*;
use crate::shape;
use bae_model::outline::{Anchor, Contour, Outline};
use serde::Deserialize;
use std::collections::HashSet;

/// Contours and anchors are counted from 0; a piece is called by the anchor it begins at.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct PointsOf {
    pub path: PrimPath,
    /// `[contour, anchor]`: they go with the pieces at both sides of them.
    #[serde(default)]
    pub anchors: Vec<[usize; 2]>,
    #[serde(default)]
    pub pieces: Vec<[usize; 2]>,
}

pub struct DeletePoints;

#[derive(Deserialize, JsonSchema)]
pub struct DeletePointsParams {
    pub points: Vec<PointsOf>,
    /// These go as a whole.
    #[serde(default)]
    pub objects: Vec<PrimPath>,
    /// Last segments of the paths of what is cut off, in this order (default random ones):
    /// whoever asks knows where they will be. ([`DeletePoints::cut_off`] says how many.)
    #[serde(default)]
    pub prims: Vec<String>,
}

impl Command for DeletePoints {
    type Params = DeletePointsParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.delete_points";
    const TITLE: &'static str = "Delete Artwork";
    const DESCRIPTION: &'static str = "Delete some anchors (with the pieces beside them) and pieces of paths of a drawing. What is left of an outline is open; where it falls apart each part is a path of its own, but for a compound path, which keeps all its parts. Returns what is left.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut prims = p.prims.into_iter();
        let mut paths = Vec::new();
        let objects = outermost(&p.objects);
        for of in &p.points {
            // (What is in one of those goes with it.)
            if objects.iter().any(|o| o.is_prefix_of(&of.path)) {
                continue;
            }
            require_art(tx.stage(), &of.path)?;
            let view = tx.stage().require_prim(&of.path)?;
            if !view.is_a(&PrimType::ART_PATH) {
                return Err(fail(format!("{} is not a path", of.path)));
            }
            let outline = shape::outline(&view).unwrap_or_default();
            check(&outline.contours, of)?;
            let (parts, compound) = left(&outline, of);
            if parts.is_empty() {
                delete(tx, &of.path)?;
                continue;
            }
            if compound {
                write(tx, &of.path, parts)?;
                paths.push(of.path.clone());
                continue;
            }
            // The last one stays what it is; the others are above it, the first at the top.
            let count = parts.len() - 1;
            for (i, part) in parts.into_iter().enumerate() {
                let path = match i == count {
                    true => of.path.clone(),
                    false => {
                        let name = prims.next().unwrap_or_else(|| new_name("path"));
                        copies(tx, std::slice::from_ref(&of.path), vec![name])?.remove(0)
                    }
                };
                write(tx, &path, vec![part])?;
                paths.push(path);
            }
        }
        for object in &objects {
            require_art(tx.stage(), object)?;
            delete(tx, object)?;
        }
        Ok(ArtOutput { paths })
    }
}

impl DeletePoints {
    /// How many paths are new when `of` is deleted from `outline`.
    pub fn cut_off(outline: &Outline, of: &PointsOf) -> usize {
        match left(outline, of) {
            (parts, false) => parts.len().saturating_sub(1),
            _ => 0,
        }
    }
}

pub(super) fn check(contours: &[Contour], of: &PointsOf) -> Result<(), CommandError> {
    let there = |[c, a]: &[usize; 2]| {
        let contour = contours.get(*c);
        contour.is_some_and(|c| *a < c.anchors.len())
    };
    match of.anchors.iter().chain(&of.pieces).find(|at| !there(at)) {
        Some([c, a]) => Err(fail(format!("the path has no anchor {a} in a contour {c}"))),
        None => Ok(()),
    }
}

/// Another outline for it; a live shape is none any more.
pub(super) fn write(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    contours: Vec<Contour>,
) -> Result<(), CommandError> {
    let outline = Value::Outline(Arc::new(Outline::new(contours)));
    set(tx, path, "path", outline)?;
    let live = tx.stage().require_prim(path)?;
    let live = live.value("shape:kind").and_then(Value::as_str);
    if live.is_some_and(|kind| kind != "none") {
        set(tx, path, "shape:kind", Value::Enum("none".into()))?;
    }
    Ok(())
}

/// The contours that are left, and whether they are parts of a compound path.
fn left(outline: &Outline, of: &PointsOf) -> (Vec<Contour>, bool) {
    let [anchors, pieces] =
        [&of.anchors, &of.pieces].map(|all| all.iter().copied().collect::<HashSet<[usize; 2]>>());
    let contours = outline.contours.iter().enumerate();
    let parts = contours.flat_map(|(c, contour)| {
        let is_in = |all: &HashSet<[usize; 2]>| -> Vec<bool> {
            let there = |a| all.contains(&[c, a]);
            (0..contour.anchors.len()).map(there).collect()
        };
        parts(contour, &is_in(&anchors), &is_in(&pieces))
    });
    (parts.collect(), outline.contours.len() > 1)
}

/// As measured in Illustrator 30.4: from the first cut on around, handles stay.
fn parts(contour: &Contour, gone: &[bool], cut: &[bool]) -> Vec<Contour> {
    let count = contour.anchors.len();
    let pieces = if contour.closed {
        count
    } else {
        count.saturating_sub(1)
    };
    let is_cut = |a: usize| a < pieces && (cut[a] || gone[a] || gone[(a + 1) % count]);
    let first = (0..count).find(|a| is_cut(*a));
    if first.is_none() && !gone.contains(&true) {
        return vec![contour.clone()];
    }
    let start = match (contour.closed, first) {
        (true, Some(first)) => first + 1,
        _ => 0,
    };
    let mut out = Vec::new();
    let mut now = Vec::new();
    for a in (0..count).map(|i| (start + i) % count) {
        if !gone[a] {
            now.push(contour.anchors[a]);
        }
        if (is_cut(a) || gone[a]) && !now.is_empty() {
            out.push(std::mem::take(&mut now));
        }
    }
    out.push(now);
    let open = |anchors: Vec<_>| Contour {
        anchors,
        closed: false,
    };
    out.into_iter()
        .filter(|a| !a.is_empty())
        .map(open)
        .collect()
}

pub struct CutPath;

#[derive(Deserialize, JsonSchema)]
pub struct CutPathParams {
    pub path: PrimPath,
    /// Counted from 0, both.
    #[serde(default)]
    pub contour: usize,
    pub anchor: usize,
    /// In the piece that begins at the anchor, 0 to 1 (default at the anchor itself).
    #[serde(default)]
    pub t: Option<f64>,
    /// The last segment of the path of what is cut off (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for CutPath {
    type Params = CutPathParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.cut_path";
    const TITLE: &'static str = "Cut Path";
    const DESCRIPTION: &'static str = "Cut a path of a drawing at an anchor or within a piece, as with scissors: a closed one is open then, an open one falls into two. Both ends stay where they are. Returns the paths there are then, the new one first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        require_art(tx.stage(), &p.path)?;
        let view = tx.stage().require_prim(&p.path)?;
        let mut outline = shape::outline(&view).unwrap_or_default();
        let none = || fail(format!("{} has no such anchor", p.path));
        let contour = outline.contours.get(p.contour).ok_or_else(none)?;
        if p.anchor >= contour.anchors.len() {
            return Err(none());
        }
        if p.t.is_some_and(|t| !(0.0..=1.0).contains(&t)) {
            return Err(fail("t is a place within a piece: 0 to 1".to_owned()));
        }
        let parts = cut(contour, p.anchor, p.t).ok_or_else(none)?;
        let mut paths = Vec::new();
        let compound = outline.contours.len() > 1;
        match (parts, compound) {
            // (A part of a compound path stays one.)
            (parts, true) => {
                outline.contours.splice(p.contour..=p.contour, parts);
                write(tx, &p.path, outline.contours)?;
            }
            (mut parts, _) => {
                let rest = parts.pop().ok_or_else(none)?;
                for part in parts {
                    let name = p.prim.clone().unwrap_or_else(|| new_name("path"));
                    let new = copies(tx, std::slice::from_ref(&p.path), vec![name])?;
                    write(tx, &new[0], vec![part])?;
                    paths.extend(new);
                }
                write(tx, &p.path, vec![rest])?;
            }
        }
        paths.push(p.path);
        Ok(ArtOutput { paths })
    }
}

/// `contour` with another anchor at `t` in the piece that begins at `anchor`, which is as it was.
pub fn split(contour: &Contour, anchor: usize, t: f64) -> Option<Contour> {
    let count = contour.anchors.len();
    let next = match anchor + 1 {
        next if next < count => next,
        next if next == count && contour.closed => 0,
        _ => return None,
    };
    let mut out = contour.clone();
    let (a, b) = (*contour.anchors.get(anchor)?, contour.anchors[next]);
    let add = |a: [f64; 2], b: [f64; 2]| [a[0] + b[0], a[1] + b[1]];
    let mix = |a: [f64; 2], b: [f64; 2]| [0, 1].map(|k| a[k] + (b[k] - a[k]) * t);
    let from = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
    let straight = a.out == [0.0; 2] && b.into == [0.0; 2];
    let new = if straight {
        Anchor::corner(mix(a.at, b.at))
    } else {
        let (c1, c2) = (add(a.at, a.out), add(b.at, b.into));
        let (l1, m, r2) = (mix(a.at, c1), mix(c1, c2), mix(c2, b.at));
        let (l2, r1) = (mix(l1, m), mix(m, r2));
        let at = mix(l2, r1);
        out.anchors[anchor].out = from(l1, a.at);
        out.anchors[next].into = from(r2, b.at);
        Anchor {
            at,
            into: from(l2, at),
            out: from(r1, at),
            smooth: true,
            ..Anchor::default()
        }
    };
    out.anchors.insert(anchor + 1, new);
    Some(out)
}

/// What is left when it is cut there. `None`: there is nothing to cut (the end of an open one).
fn cut(contour: &Contour, anchor: usize, t: Option<f64>) -> Option<Vec<Contour>> {
    let (contour, at) = match t.filter(|t| *t > 1e-6 && *t < 1.0 - 1e-6) {
        Some(t) => (split(contour, anchor, t)?, anchor + 1),
        None => {
            // (The end of a piece is the next anchor.)
            let next = usize::from(t.is_some_and(|t| t > 0.5));
            (
                contour.clone(),
                (anchor + next) % contour.anchors.len().max(1),
            )
        }
    };
    let count = contour.anchors.len();
    let end = |mut a: Anchor, out: bool| {
        if out {
            a.out = [0.0; 2];
        } else {
            a.into = [0.0; 2];
        }
        a.smooth = false;
        a
    };
    let open = |anchors: Vec<Anchor>| Contour {
        anchors,
        closed: false,
    };
    let here = *contour.anchors.get(at)?;
    if contour.closed {
        let mut around: Vec<Anchor> = (0..count)
            .map(|i| contour.anchors[(at + i) % count])
            .collect();
        around[0] = end(around[0], false);
        // (Another one there: it has a name of its own.)
        around.push(Anchor {
            id: Default::default(),
            ..end(here, true)
        });
        return Some(vec![open(around)]);
    }
    if at == 0 || at + 1 >= count {
        return None;
    }
    let mut first = contour.anchors[..=at].to_vec();
    let mut then = contour.anchors[at..].to_vec();
    first[at] = end(first[at], true);
    then[0] = Anchor {
        id: Default::default(),
        ..end(then[0], false)
    };
    Some(vec![open(then), open(first)])
}
