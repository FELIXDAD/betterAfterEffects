//! Anchors and pieces of paths are deleted: what Delete does with the direct selection tool.

use super::art::{copies, delete};
use super::*;
use crate::shape;
use bae_model::outline::{Contour, Outline};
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
