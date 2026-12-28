//! The free transform tool with a corner that goes its own way: what was a rectangle has any four
//! corners then. Anchors and their handles go where these are in it; nothing gets more anchors.

use bae_model::outline::{Anchor, Contour};
use bae_vector::kurbo::{Affine, Point, Vec2};
use serde::Deserialize;

use super::paths::{contours, moved, paths_of};
use super::points::write;
use super::*;
use crate::place;

pub struct DistortArt;

#[derive(Deserialize, JsonSchema)]
pub struct DistortArtParams {
    /// Paths; of groups and layers those in them. Texts and pictures stay as they are.
    pub objects: Vec<PrimPath>,
    /// The corners of the box around them in the drawing: left top, right top, right bottom, left
    /// bottom of it, which can be turned.
    pub from: [[f64; 2]; 4],
    /// Where these go.
    pub to: [[f64; 2]; 4],
}

/// Where a point goes, by how far across and down it is in the box.
struct Quad {
    /// From the drawing to 0 to 1 across and down.
    own: Affine,
    to: [Vec2; 4],
}

impl Quad {
    /// `None`: the box covers nothing.
    fn new(p: &DistortArtParams) -> Option<Self> {
        let [a, b, _, d] = p.from.map(place::point);
        let (across, down) = (b - a, d - a);
        let own = Affine::new([across.x, across.y, down.x, down.y, a.x, a.y]);
        (own.determinant().abs() > 1e-9).then(|| Quad {
            own: own.inverse(),
            to: p.to.map(|at| place::point(at).to_vec2()),
        })
    }

    fn at(&self, p: Point) -> Point {
        let Point { x: u, y: v } = self.own * p;
        let [a, b, c, d] = self.to;
        let (top, bottom) = (a.lerp(b, u), d.lerp(c, u));
        top.lerp(bottom, v).to_point()
    }

    fn contour(&self, contour: &Contour) -> Contour {
        let one = |anchor: &Anchor| {
            let at = place::point(anchor.at);
            let now = self.at(at);
            let handle = |by: [f64; 2]| match by {
                [0.0, 0.0] => by,
                [x, y] => {
                    let to = self.at(at + Vec2::new(x, y)) - now;
                    [to.x, to.y]
                }
            };
            let (into, out) = (handle(anchor.into), handle(anchor.out));
            let long = into[0].hypot(into[1]) * out[0].hypot(out[1]);
            let line = into[0] * out[0] + into[1] * out[1] < -0.999_999 * long;
            Anchor {
                at: [now.x, now.y],
                into,
                out,
                // (Its handles are in one line still, or not.)
                smooth: anchor.smooth && (long == 0.0 || line),
                ..*anchor
            }
        };
        Contour {
            closed: contour.closed,
            anchors: contour.anchors.iter().map(one).collect(),
        }
    }
}

impl Command for DistortArt {
    type Params = DistortArtParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.distort";
    const TITLE: &'static str = "Free Distort";
    const DESCRIPTION: &'static str = "Move the four corners of the box around paths of a drawing, each where it is wanted, and all in it along: a slant, a perspective, anything between. Returns the paths.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        finite("a corner", p.from.as_flattened())?;
        finite("a corner", p.to.as_flattened())?;
        let quad = Quad::new(&p).ok_or_else(|| fail("the box around them covers nothing"))?;
        let mut paths = Vec::new();
        for path in paths_of(tx.stage(), &p.objects)? {
            let to = place::in_drawing(tx.stage(), &path);
            if to.determinant() == 0.0 {
                continue;
            }
            let (all, back) = (contours(tx.stage(), &path)?, to.inverse());
            let new = all
                .iter()
                .map(|c| moved(&quad.contour(&moved(c, to)), back));
            write(tx, &path, new.collect())?;
            paths.push(path);
        }
        match paths.is_empty() {
            true => Err(fail("there is no path in it")),
            false => Ok(ArtOutput { paths }),
        }
    }
}
