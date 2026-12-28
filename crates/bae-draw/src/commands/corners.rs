//! Corners of paths are made round.

use std::sync::Arc;

use super::*;
use crate::corners::{self, Kind};
use crate::shape;
use serde::Deserialize;

pub struct RoundCorners;

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
pub struct CornerOf {
    /// Contours and anchors are counted from 0; of a corner that is round already the anchor at
    /// which its curve begins.
    pub contour: usize,
    pub anchor: usize,
    /// Of the circle, in points; 0: it is sharp.
    pub radius: f64,
}

#[derive(Deserialize, JsonSchema)]
pub struct RoundCornersParams {
    pub path: PrimPath,
    /// None: all corners it has, by `radius`.
    #[serde(default)]
    pub corners: Vec<CornerOf>,
    #[serde(default)]
    pub radius: f64,
    /// `round`, `inverted_round` or `chamfer`.
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RoundCornersOutput {
    /// `[contour, anchor]` of those that are there for the corners now.
    pub anchors: Vec<[usize; 2]>,
}

impl Command for RoundCorners {
    type Params = RoundCornersParams;
    type Output = RoundCornersOutput;
    const ID: &'static str = "art.round_corners";
    const TITLE: &'static str = "Round Corners";
    const DESCRIPTION: &'static str = "Give corners of a path of a drawing a radius: sharp ones and those that a part of a circle rounds already. A circle that does not fit is made smaller. A live shape becomes an ordinary path; for a rectangle that is to stay one use art.set_shape.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<RoundCornersOutput, CommandError> {
        require_art(tx.stage(), &p.path)?;
        let kind = match p.kind.as_deref() {
            None => Kind::Round,
            Some(token) => Kind::ALL
                .into_iter()
                .find(|k| k.token() == token)
                .ok_or_else(|| fail(format!("there is no corner {token}")))?,
        };
        let radii = p.corners.iter().map(|c| c.radius).chain([p.radius]);
        finite("a radius", &radii.collect::<Vec<_>>())?;
        let view = tx.stage().require_prim(&p.path)?;
        if !view.is_a(&PrimType::ART_PATH) {
            return Err(fail(format!("{} is not a path", p.path)));
        }
        let outline = shape::outline(&view).unwrap_or_default();
        let mut all = corners::all(&outline);
        if p.corners.is_empty() {
            all.iter_mut().for_each(|c| c.radius = p.radius.max(0.0));
        } else {
            all.retain_mut(|corner| {
                let at = (corner.contour, corner.anchor);
                let own = p.corners.iter().find(|c| (c.contour, c.anchor) == at);
                if let Some(own) = own {
                    corner.radius = own.radius.max(0.0);
                }
                own.is_some()
            });
        }
        if all.is_empty() {
            return Err(fail("there is no such corner"));
        }
        let (now, anchors) = corners::made(&outline, &all, kind);
        set(tx, &p.path, "path", Value::Outline(Arc::new(now)))?;
        let live = tx.stage().require_prim(&p.path)?;
        let live = live.value("shape:kind").and_then(Value::as_str);
        if live.is_some_and(|kind| kind != "none") {
            set(tx, &p.path, "shape:kind", Value::Enum("none".into()))?;
        }
        Ok(RoundCornersOutput {
            anchors: anchors.into_iter().map(|(c, a)| [c, a]).collect(),
        })
    }
}
