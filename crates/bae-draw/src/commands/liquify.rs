//! What the warp, twirl, pucker, bloat, scallop, crystallize and wrinkle tools do, and the blob
//! brush.

use bae_model::outline::Outline;
use bae_vector::content::MergeMode;
use bae_vector::kurbo::{Point, Shape as _};
use bae_vector::operators;
use serde::Deserialize;

use super::by_hand::{SweptParams, loose};
use super::order::in_order;
use super::pathfinder::{merged, new_outline, outline_of};
use super::paths::{contours, moved, paths_of};
use super::points::write;
use super::*;
use crate::liquify::{Brush, Soft, Stay};
use crate::{place, query};

pub struct PushArt;

#[derive(Deserialize, JsonSchema)]
pub struct PushArtParams {
    /// Paths; of groups and layers those in them.
    pub objects: Vec<PrimPath>,
    #[serde(default)]
    pub brush: Brush,
    /// Where the brush was in the drawing, one place after the other, and for how many seconds:
    /// `[x, y, seconds]`.
    pub way: Vec<[f64; 3]>,
}

impl Command for PushArt {
    type Params = PushArtParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.push";
    const TITLE: &'static str = "Liquify";
    const DESCRIPTION: &'static str = "Push the outlines of paths of a drawing about with a round brush that goes over them: along with it, around its middle, to it or away from it, or into folds and points. Returns the paths that are others then.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        finite("the way of the brush", &p.way.concat())?;
        let mut paths = Vec::new();
        for path in paths_of(tx.stage(), &p.objects)? {
            let to = place::in_drawing(tx.stage(), &path);
            if to.determinant() == 0.0 {
                continue;
            }
            let own = contours(tx.stage(), &path)?;
            let there = Outline::new(own.iter().map(|c| moved(c, to)).collect());
            let mut soft = Soft::new(&there);
            let mut last = None;
            for [x, y, time] in &p.way {
                let at = Point::new(*x, *y);
                let stay = Stay {
                    at,
                    time: time.clamp(0.0, 1.0),
                };
                soft.push(&p.brush, last.unwrap_or(at), stay);
                last = Some(at);
            }
            if !soft.is_touched() {
                continue;
            }
            let back = to.inverse();
            let new = soft.outline(&p.brush);
            // (A contour it was not near is the very same one.)
            let one = |(i, contour): (usize, &bae_model::outline::Contour)| {
                let same = there.contours.get(i) == Some(contour);
                match own.get(i).filter(|_| same) {
                    Some(own) => own.clone(),
                    None => moved(contour, back),
                }
            };
            let new = new.contours.iter().enumerate().map(one).collect();
            write(tx, &path, new)?;
            paths.push(path);
        }
        Ok(ArtOutput { paths })
    }
}

pub struct BlobArt;

#[derive(Deserialize, JsonSchema)]
pub struct BlobArtParams {
    /// The layer, group or symbol it goes into, on top.
    pub within: PrimPath,
    /// The brush: where it went, and its size, roundness and angle.
    #[serde(flatten)]
    pub way: SweptParams,
    /// What it is painted with: `fill:kind`, `fill:color` …
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
    /// It becomes one with those paths it touches that are painted like it: these alone, or
    /// without them all of the drawing.
    #[serde(default)]
    pub merge: Option<Vec<PrimPath>>,
    /// Last segment of its path (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for BlobArt {
    type Params = BlobArtParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.blob";
    const TITLE: &'static str = "Blob Brush";
    const DESCRIPTION: &'static str = "Draw an area as wide as a round or flat brush along a line in a drawing. It becomes one with paths of the same fill and without a stroke that it touches. Returns it.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        require_home(tx.stage(), &p.within)?;
        let mut area = p.way.covers()?;
        let drawing = query::drawing_of(tx.stage(), &p.within);
        let near = match p.merge {
            Some(all) => paths_of(tx.stage(), &all)?,
            None => drawing.map_or(Vec::new(), |d| loose(tx.stage(), &d)),
        };
        let mut gone = Vec::new();
        for path in near {
            if !is_alike(tx.stage(), &path, &p.set) {
                continue;
            }
            let (outline, _) = outline_of(tx.stage(), &path)?;
            let touch = outline.bounding_box().overlaps(area.bounding_box());
            let both = || merged(&outline, &area, MergeMode::Intersect).area().abs();
            if touch && both() > 1e-6 {
                area = operators::merge(&[outline, area], MergeMode::Add);
                gone.push(path);
            }
        }
        // It lies where the topmost of them did.
        let gone = in_order(tx.stage(), gone);
        let (within, index) = match gone.first() {
            Some(first) => {
                let (within, above) = super::order::home(tx.stage(), first);
                let all = tx.stage().children(&within);
                let at = all.iter().position(|c| *c == above).unwrap_or(0);
                (within, at)
            }
            None => (p.within, 0),
        };
        let back = place::in_drawing(tx.stage(), &within).inverse();
        let new = NewArt {
            kind: NewKind::Path {
                outline: new_outline(&(back * area)),
            },
            name: None,
            set: p.set,
            mask: None,
            effects: Vec::new(),
        };
        let path = super::art::add_as(tx, &within, index, new, p.prim)?;
        for old in &gone {
            super::art::delete(tx, old)?;
        }
        Ok(ArtOutput { paths: vec![path] })
    }
}

/// Whether a path is painted with the fill in `set` and nothing else.
fn is_alike(stage: &Stage, path: &PrimPath, set: &BTreeMap<String, Value>) -> bool {
    let Some(view) = stage.prim(path) else {
        return false;
    };
    let stroke = view.value("stroke:kind").and_then(Value::as_str);
    let plain = stroke.is_none_or(|kind| kind == "none")
        && crate::look::items(&view).len() <= 2
        && crate::effects::of(stage, path).is_empty();
    let same = |attr: &str| view.value(attr) == set.get(attr);
    plain
        && [
            "fill:kind",
            "fill:color",
            "fill:ink",
            "fill:swatch",
            "transform:opacity",
        ]
        .iter()
        .all(|attr| same(attr))
}
