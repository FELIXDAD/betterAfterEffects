//! The pieces that overlapping paths make, joined to one or taken away: the Shape Builder.

use std::collections::BTreeMap;

use super::art::{add_as, delete};
use super::order::{home, in_order};
use super::pathfinder::{
    NOTHING, PathfinderHow, area, look_of, merged, new_outline, new_path, outline_of, parts, pieces,
};
use super::*;
use crate::place;
use crate::query;
use bae_vector::content::MergeMode;
use bae_vector::kurbo::{BezPath, Shape as _};
use bae_vector::operators;
use serde::Deserialize;

/// The paths in `objects`, the topmost first, with their outlines in the drawing.
fn outlines(stage: &Stage, objects: &[PrimPath]) -> Result<Vec<(PrimPath, BezPath)>, CommandError> {
    let mut leaves = Vec::new();
    let mut open = in_order(stage, outermost(objects));
    open.reverse();
    while let Some(art) = open.pop() {
        let view = stage.require_prim(&art)?;
        if view.is_a(&PrimType::ART_PATH) {
            leaves.push(art);
        } else {
            open.extend(query::artwork(stage, &art).into_iter().rev());
        }
    }
    let one = |leaf: PrimPath| outline_of(stage, &leaf).map(|(path, _)| (leaf, path));
    leaves.into_iter().map(one).collect()
}

/// Every piece that the outlines of `objects` make, in the drawing: what lies under the pointer is
/// one of them.
pub fn faces(stage: &Stage, objects: &[PrimPath]) -> Vec<BezPath> {
    let all = outlines(stage, objects).unwrap_or_default();
    let mut all: Vec<BezPath> = all.into_iter().map(|(_, path)| path).collect();
    all.reverse();
    all.retain(|path| area(path) > NOTHING);
    if all.is_empty() {
        return Vec::new();
    }
    let none = vec![None; all.len()];
    let pieces = pieces(&all, &none, PathfinderHow::Divide).into_iter();
    pieces.flat_map(|piece| parts(&piece.path)).collect()
}

pub struct BuildShape;

#[derive(Deserialize, JsonSchema)]
pub struct BuildShapeParams {
    /// Overlapping paths, and groups of them.
    pub objects: Vec<PrimPath>,
    /// Points of the drawing: the pieces they are in are joined.
    pub points: Vec<[f64; 2]>,
    /// The pieces are taken away instead.
    #[serde(default)]
    pub remove: bool,
    /// What the new path is painted with, as far as it is not to be painted as the topmost of those
    /// it is of.
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
    /// The last segment of the path of the new one (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for BuildShape {
    type Params = BuildShapeParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.build_shape";
    const TITLE: &'static str = "Shape Builder";
    const DESCRIPTION: &'static str = "Join some of the pieces that overlapping paths of a drawing make to one new path, or take them away: what is left of the paths stays as it is. A piece is said by a point in it. Returns the new path, then those that are left.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let objects = outermost(&p.objects);
        objects
            .iter()
            .try_for_each(|o| require_art(tx.stage(), o))?;
        let all = outlines(tx.stage(), &objects)?;
        let points: Vec<_> = p.points.iter().map(|at| place::point(*at)).collect();
        let mut chosen = faces(tx.stage(), &objects);
        chosen.retain(|face| points.iter().any(|at| face.winding(*at) != 0));
        if chosen.is_empty() {
            return Err(fail("no piece of the paths is there"));
        }
        let new = operators::merge(&chosen, MergeMode::Add);
        let mut paths = Vec::new();
        // The topmost of those that are in it says how it is painted, and where it goes.
        let is_in = |path: &BezPath| area(&merged(path, &new, MergeMode::Intersect)) > NOTHING;
        let of = all.iter().find(|(_, path)| is_in(path));
        if let Some((of, _)) = of.filter(|_| !p.remove) {
            let (within, above) = home(tx.stage(), of);
            let to = place::in_drawing(tx.stage(), &within);
            let look = look_of(tx.stage(), of)?;
            let mut art = new_path(&new, to, Some(&look), false);
            art.set.extend(p.set);
            let children = tx.stage().children(&within);
            let index = children.iter().position(|c| *c == above).unwrap_or(0);
            let prim = p.prim.unwrap_or_else(|| new_name("path"));
            paths.push(add_as(tx, &within, index, art, Some(prim))?);
        }
        for (path, was) in &all {
            if !is_in(was) {
                paths.push(path.clone());
                continue;
            }
            let rest = merged(was, &new, MergeMode::Subtract);
            // (What is thinner than a hair is a rounding.)
            let rest: Vec<BezPath> = parts(&rest);
            if rest.is_empty() {
                delete(tx, path)?;
                continue;
            }
            let own = place::in_drawing(tx.stage(), path).inverse();
            let whole = rest
                .iter()
                .flat_map(|part| part.iter())
                .collect::<BezPath>();
            let outline = Value::Outline(Arc::new(new_outline(&(own * whole))));
            set(tx, path, "path", outline)?;
            let live = tx.stage().require_prim(path)?;
            let live = live.value("shape:kind").and_then(Value::as_str);
            if live.is_some_and(|kind| kind != "none") {
                set(tx, path, "shape:kind", Value::Enum("none".into()))?;
            }
            paths.push(path.clone());
        }
        Ok(ArtOutput { paths })
    }
}
