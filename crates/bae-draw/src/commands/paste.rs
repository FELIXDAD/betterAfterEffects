//! Edit ▸ Paste: artwork that was copied, or cut, comes into a drawing.

use bae_model::PrimTree;
use bae_vector::kurbo::{Affine, Rect};
use serde::Deserialize;

use super::art::{index_above, renamed};
use super::order::in_order;
use super::*;
use crate::place::{self, Placed};
use crate::query;

/// An object with all that is in it, as it was when it was copied.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Copied {
    pub art: PrimTree,
    /// From the coordinates of what it was in to the drawing's: a, b, c, d, e, f.
    pub within: [f64; 6],
}

/// Copies of `objects`, topmost first; and what they cover in the drawing, if that is known.
pub fn copied(stage: &Stage, objects: &[PrimPath]) -> (Vec<Copied>, Option<Rect>) {
    let objects = in_order(stage, outermost(objects));
    let mut area: Option<Rect> = None;
    let one = |path: PrimPath| {
        let within = path.parent().map(|p| place::in_drawing(stage, &p));
        let within = within.unwrap_or(Affine::IDENTITY);
        // (A text needs its fonts for what it covers: its place does.)
        let at = || {
            let at = within * place::point(Placed::of(&stage.prim(&path)?).position);
            Some(Rect::from_points(at, at))
        };
        if let Some(is) = place::bounds(stage, &path, within).or_else(at) {
            area = Some(area.map_or(is, |a| a.union(is)));
        }
        Copied {
            art: PrimTree::of(stage, &path),
            within: within.as_coeffs(),
        }
    };
    let all = objects.into_iter().map(one).collect();
    (all, area)
}

pub struct PasteArt;

#[derive(Deserialize, JsonSchema)]
pub struct PasteArtParams {
    /// A layer of a drawing, or a group.
    pub within: PrimPath,
    /// Directly above this one in it (default on top).
    #[serde(default)]
    pub above: Option<PrimPath>,
    /// At the back of it.
    #[serde(default)]
    pub back: bool,
    /// Topmost first.
    pub art: Vec<Copied>,
    /// Points, right and down, from where they were.
    #[serde(default, rename = "move")]
    pub by: [f64; 2],
    /// Last segments of the new paths, in the order of `art` (default random ones).
    #[serde(default)]
    pub prims: Vec<String>,
}

impl Command for PasteArt {
    type Params = PasteArtParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.paste";
    const TITLE: &'static str = "Paste";
    const DESCRIPTION: &'static str = "Put copies of objects into a layer or group of a drawing, where they were in theirs or moved. Returns the new objects, topmost first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        require_art(tx.stage(), &p.within)?;
        finite("the move", &p.by)?;
        let within = tx.stage().require_prim(&p.within)?;
        if !within.is_a(&PrimType::ART_LAYER) && !within.is_a(&PrimType::ART_GROUP) {
            return Err(fail(format!("{} is no layer and no group", p.within)));
        }
        let first = match p.back {
            true => tx.stage().children(&p.within).len(),
            false => index_above(tx.stage(), &p.within, p.above.as_ref())?,
        };
        let to = place::in_drawing(tx.stage(), &p.within).inverse()
            * Affine::translate(place::point(p.by).to_vec2());
        let mut names = p.prims.into_iter();
        let mut paths = Vec::with_capacity(p.art.len());
        for (index, Copied { art, within }) in (first..).zip(p.art) {
            let kind = art.spec.prim_type.as_ref();
            if !kind.is_some_and(|k| query::is_artwork(k) && *k != PrimType::ART_LAYER) {
                return Err(fail(format!("{} is not an object of a drawing", art.name)));
            }
            let mut tree = renamed(art, names.next());
            // (Alone it clips nothing, and would its whole layer.)
            tree.spec.attrs.remove("clips");
            let path = child(&p.within, &tree.name)?;
            if tx.stage().has_prim(&path) {
                return Err(fail(format!("{path} is there already")));
            }
            tx.ensure_spec(&p.within)?;
            tx.apply(Op::RestorePrim {
                path: path.clone(),
                tree,
                index: Some(index),
            })?;
            tx.place_child(&path, Place::At(index));
            let was = Placed::of(&tx.stage().require_prim(&path)?);
            for (attr, value) in was.after(to * Affine::new(within)).changes(&was) {
                set(tx, &path, attr, value)?;
            }
            paths.push(path);
        }
        Ok(ArtOutput { paths })
    }
}
