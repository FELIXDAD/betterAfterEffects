//! Align and distribute.

use bae_model::{Command, CommandError, PrimPath, Stage, Transaction};
use bae_vector::kurbo::{Affine, Rect};
use schemars::JsonSchema;
use serde::Deserialize;

use super::art::outermost;
use super::{fail, finite, require_art, set};
use crate::place::{self, Placed};
use crate::query;

/// The buttons of the Align panel.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AlignHow {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
    /// Their left edges are as far from each other.
    DistributeLeft,
    DistributeCenter,
    DistributeRight,
    DistributeTop,
    DistributeMiddle,
    DistributeBottom,
    /// The spaces between them are as wide.
    SpaceAcross,
    SpaceDown,
}

impl AlignHow {
    /// 0: across, 1: down.
    fn axis(self) -> usize {
        use AlignHow::*;
        match self {
            Left | Center | Right => 0,
            DistributeLeft | DistributeCenter | DistributeRight | SpaceAcross => 0,
            _ => 1,
        }
    }

    /// Which of an object's edges counts: 0 the first, 1 the last.
    fn edge(self) -> f64 {
        use AlignHow::*;
        match self {
            Left | Top | DistributeLeft | DistributeTop | SpaceAcross | SpaceDown => 0.0,
            Center | Middle | DistributeCenter | DistributeMiddle => 0.5,
            Right | Bottom | DistributeRight | DistributeBottom => 1.0,
        }
    }
}

pub struct AlignArt;

#[derive(Deserialize, JsonSchema)]
pub struct AlignArtParams {
    pub objects: Vec<PrimPath>,
    pub how: AlignHow,
    /// An artboard, or one of `objects` (the key object, which stays where it is); default all of
    /// them together.
    #[serde(default)]
    pub to: Option<PrimPath>,
    /// Points between them, for `space_across` and `space_down` with a key object.
    #[serde(default)]
    pub spacing: Option<f64>,
}

impl Command for AlignArt {
    type Params = AlignArtParams;
    type Output = ();
    const ID: &'static str = "art.align";
    const TITLE: &'static str = "Align Objects";
    const DESCRIPTION: &'static str = "Line up the edges or middles of objects of a drawing, or spread them evenly: with each other, with one of them that stays (to: its path) or on an artboard (to: its path).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let objects = outermost(&p.objects);
        finite("the spacing", &[p.spacing.unwrap_or(0.0)])?;
        let mut places = Vec::with_capacity(objects.len());
        for object in &objects {
            require_art(tx.stage(), object)?;
            places.push(
                area(tx.stage(), object)
                    .ok_or_else(|| fail(format!("it is not known how large {object} is")))?,
            );
        }
        let key =
            p.to.as_ref()
                .and_then(|to| objects.iter().position(|o| o == to));
        let board = match (&p.to, key) {
            (Some(to), None) => {
                let board = query::artboard_info(tx.stage(), to);
                let board = board.ok_or_else(|| {
                    fail(format!("{to} is not an artboard or one of the objects"))
                })?;
                let [x, y] = board.origin;
                Some(Rect::new(x, y, x + board.size[0], y + board.size[1]))
            }
            _ => None,
        };
        let axis = p.how.axis();
        let ends = |r: &Rect| match axis {
            0 => (r.x0, r.x1),
            _ => (r.y0, r.y1),
        };
        let each: Vec<(f64, f64)> = places.iter().map(ends).collect();
        let moves = moves(&each, p.how, board.as_ref().map(ends), key, p.spacing);
        for (object, by) in objects.iter().zip(moves) {
            if by.abs() < 1e-9 {
                continue;
            }
            let mut far = [0.0; 2];
            far[axis] = by;
            let within = object.parent().map(|p| place::in_drawing(tx.stage(), &p));
            let within = within.unwrap_or(Affine::IDENTITY);
            let by = within.inverse() * Affine::translate((far[0], far[1])) * within;
            let was = Placed::of(&tx.stage().require_prim(object)?);
            for (attr, value) in was.after(by).changes(&was) {
                set(tx, object, attr, value)?;
            }
        }
        Ok(())
    }
}

fn area(stage: &Stage, object: &PrimPath) -> Option<Rect> {
    let within = object.parent().map(|p| place::in_drawing(stage, &p));
    place::bounds(stage, object, within.unwrap_or(Affine::IDENTITY))
}

/// How far each goes, of which `each` says where it begins and ends.
fn moves(
    each: &[(f64, f64)],
    how: AlignHow,
    board: Option<(f64, f64)>,
    key: Option<usize>,
    spacing: Option<f64>,
) -> Vec<f64> {
    use AlignHow::*;
    let f = how.edge();
    let at = |(from, to): (f64, f64)| from + (to - from) * f;
    let all = each
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |all, one| {
            (all.0.min(one.0), all.1.max(one.1))
        });
    let mut out = vec![0.0; each.len()];
    let mut order: Vec<usize> = (0..each.len()).collect();
    match how {
        Left | Center | Right | Top | Middle | Bottom => {
            let to = match key.map(|k| each[k]).or(board) {
                Some(one) => at(one),
                // (Middles go to where they are on average, as in Illustrator.)
                None if f == 0.5 => {
                    each.iter().map(|one| at(*one)).sum::<f64>() / each.len().max(1) as f64
                }
                None => at(all),
            };
            for (by, one) in out.iter_mut().zip(each) {
                *by = to - at(*one);
            }
        }
        SpaceAcross | SpaceDown => {
            order.sort_by(|a, b| each[*a].0.total_cmp(&each[*b].0));
            let sizes: f64 = each.iter().map(|(from, to)| to - from).sum();
            let within = board.unwrap_or(all);
            let gap = match spacing {
                Some(spacing) => spacing,
                None if each.len() < 2 => return out,
                None => (within.1 - within.0 - sizes) / (each.len() - 1) as f64,
            };
            let mut next = within.0;
            for i in &order {
                out[*i] = next - each[*i].0;
                next += each[*i].1 - each[*i].0 + gap;
            }
        }
        _ => {
            if each.len() < 2 {
                return out;
            }
            order.sort_by(|a, b| at(each[*a]).total_cmp(&at(each[*b])));
            let (first, last) = (each[order[0]], each[order[order.len() - 1]]);
            let (from, to) = match board {
                // (On an artboard the outer ones touch its edges.)
                Some((from, to)) => (
                    from + (first.1 - first.0) * f,
                    to - (last.1 - last.0) * (1.0 - f),
                ),
                None => (at(first), at(last)),
            };
            let step = (to - from) / (each.len() - 1) as f64;
            for (n, i) in order.iter().enumerate() {
                out[*i] = from + step * n as f64 - at(each[*i]);
            }
        }
    }
    // The key object stays, and the others go with it.
    if let Some(key) = key {
        let by = out[key];
        out.iter_mut().for_each(|v| *v -= by);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const THREE: [(f64, f64); 3] = [(0.0, 10.0), (30.0, 60.0), (12.0, 20.0)];
    const DOWN: [(f64, f64); 3] = [(100.0, 130.0), (140.0, 160.0), (190.0, 198.0)];

    /// Measured: three rectangles in Illustrator 30.4, each button of the panel.
    #[test]
    fn it_is_as_in_illustrator() {
        use AlignHow::*;
        for (how, moved) in [
            (Left, [0.0, -30.0, -12.0]),
            (Center, [17.0, -23.0, 6.0]),
            (Right, [50.0, 0.0, 40.0]),
            (Top, [0.0, -40.0, -90.0]),
            (Middle, [38.0, 3.0, -41.0]),
            (Bottom, [68.0, 38.0, 0.0]),
            (DistributeTop, [0.0, 5.0, 0.0]),
            (DistributeMiddle, [0.0, 4.5, 0.0]),
            (DistributeBottom, [0.0, 4.0, 0.0]),
            (DistributeLeft, [0.0, 0.0, 3.0]),
            (DistributeCenter, [0.0, 0.0, 9.0]),
            (DistributeRight, [0.0, 0.0, 15.0]),
            (SpaceDown, [0.0, 10.0, 0.0]),
            (SpaceAcross, [0.0, 0.0, 4.0]),
        ] {
            let each = if how.axis() == 0 { THREE } else { DOWN };
            assert_eq!(moves(&each, how, None, None, None), moved, "{how:?}");
        }
    }

    #[test]
    fn a_key_object_stays_and_an_artboard_has_room() {
        let by = |how, board, key, spacing| moves(&THREE, how, board, key, spacing);
        let left = by(AlignHow::Left, None, Some(1), None);
        assert_eq!(left, [30.0, 0.0, 18.0]);
        let space = by(AlignHow::SpaceAcross, None, Some(1), Some(5.0));
        assert_eq!(space, [2.0, 0.0, 5.0]);
        let board = Some((0.0, 100.0));
        assert_eq!(by(AlignHow::Center, board, None, None), [45.0, 5.0, 34.0]);
        let right = by(AlignHow::DistributeRight, board, None, None);
        assert_eq!(right, [0.0, 40.0, 35.0]);
        let one = moves(&THREE[..1], AlignHow::SpaceDown, None, None, None);
        assert_eq!(one, [0.0]);
    }
}
