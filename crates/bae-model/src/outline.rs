//! The outline of a path or compound path of a drawing. Several people can edit one at once: it is
//! kept as [`crate::pieces`] says, anchor by anchor.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::pieces::{PieceId, Pieces, Reader, Rows, Writer};

/// Contours of anchors, in points.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<ContourJson>", into = "Vec<ContourJson>")]
pub struct Outline {
    pub contours: Vec<Contour>,
    /// How many people's edits of it are not in it: it was replaced by another while they made
    /// them. They are still in the project ([`crate::Sublayer::left_out`]).
    pub left_out: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contour {
    pub closed: bool,
    pub anchors: Vec<Anchor>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Anchor {
    pub at: [f64; 2],
    /// Its handles, from it.
    pub into: [f64; 2],
    pub out: [f64; 2],
    /// Its handles stay in one line.
    pub smooth: bool,
    /// Whoever moves an anchor keeps this; a new one has the default.
    pub id: PieceId,
}

/// Two are equal that are drawn the same.
impl PartialEq for Anchor {
    fn eq(&self, other: &Self) -> bool {
        (self.at, self.into, self.out, self.smooth)
            == (other.at, other.into, other.out, other.smooth)
    }
}

impl Anchor {
    pub fn corner(at: [f64; 2]) -> Self {
        Anchor {
            at,
            ..Self::default()
        }
    }
}

impl Outline {
    pub fn new(contours: Vec<Contour>) -> Self {
        Outline {
            contours,
            left_out: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.contours.iter().all(|c| c.anchors.is_empty())
    }

    pub fn anchors(&self) -> impl Iterator<Item = &Anchor> {
        self.contours.iter().flat_map(|c| &c.anchors)
    }
}

// ---------------------------------------------------------------- as JSON

/// An anchor is `[x, y]`, `[x, y, in x, in y, out x, out y]` or that and 1 if it is smooth.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ContourJson {
    #[serde(default)]
    pub closed: bool,
    pub anchors: Vec<Vec<f64>>,
}

impl From<Outline> for Vec<ContourJson> {
    fn from(outline: Outline) -> Self {
        let anchor = |a: &Anchor| {
            let mut all = vec![a.at[0], a.at[1]];
            if a.smooth || a.into != [0.0; 2] || a.out != [0.0; 2] {
                all.extend(a.into.into_iter().chain(a.out));
            }
            if a.smooth {
                all.push(1.0);
            }
            all
        };
        let one = |c: &Contour| ContourJson {
            closed: c.closed,
            anchors: c.anchors.iter().map(anchor).collect(),
        };
        outline.contours.iter().map(one).collect()
    }
}

impl From<Vec<ContourJson>> for Outline {
    fn from(all: Vec<ContourJson>) -> Self {
        let anchor = |v: &Vec<f64>| {
            let two = |i: usize| [i, i + 1].map(|i| v.get(i).copied().unwrap_or(0.0));
            Anchor {
                at: two(0),
                into: two(2),
                out: two(4),
                smooth: v.get(6).is_some_and(|v| *v != 0.0),
                id: PieceId::default(),
            }
        };
        let one = |c: ContourJson| Contour {
            closed: c.closed,
            anchors: c.anchors.iter().map(anchor).collect(),
        };
        Outline::new(all.into_iter().map(one).collect())
    }
}

// ---------------------------------------------------------------- as pieces

/// Coordinates are kept to this part of a point.
const STEPS: f64 = 1e6;
const FARTHEST: f64 = 1e9;

fn steps(v: f64) -> i64 {
    if v.is_nan() {
        return 0;
    }
    (v.clamp(-FARTHEST, FARTHEST) * STEPS).round() as i64
}

impl Pieces for Outline {
    const KIND: u8 = 1;
    type Piece = Anchor;
    /// Whether the contour is closed.
    type Row = bool;

    fn rows(&self) -> Rows<Self> {
        let one = |c: &Contour| (c.closed, c.anchors.iter().map(|a| (a.id, *a)).collect());
        self.contours.iter().map(one).collect()
    }

    fn from_rows(rows: Rows<Self>) -> Self {
        let one = |(closed, anchors): (bool, Vec<(PieceId, Anchor)>)| Contour {
            closed,
            anchors: anchors
                .into_iter()
                .map(|(id, a)| Anchor { id, ..a })
                .collect(),
        };
        Outline::new(rows.into_iter().map(one).collect())
    }

    fn kept(anchor: &Anchor) -> Anchor {
        let kept = |p: [f64; 2]| p.map(|v| steps(v) as f64 / STEPS);
        Anchor {
            at: kept(anchor.at),
            into: kept(anchor.into),
            out: kept(anchor.out),
            ..*anchor
        }
    }

    fn write_row(closed: &bool, to: &mut Writer) {
        to.byte(u8::from(*closed));
    }

    fn read_row(from: &mut Reader<'_>) -> Option<bool> {
        Some(from.byte()? != 0)
    }

    /// Each from the one before it.
    fn write_pieces<'p>(anchors: impl Iterator<Item = &'p Anchor>, to: &mut Writer) {
        let mut last = [0; 2];
        for a in anchors {
            let [has_in, has_out] = [a.into, a.out].map(|h| h.map(steps) != [0; 2]);
            to.byte(u8::from(a.smooth) | u8::from(has_in) << 1 | u8::from(has_out) << 2);
            let at = a.at.map(steps);
            (0..2).for_each(|i| to.signed(at[i] - last[i]));
            last = at;
            for (handle, _) in [(a.into, has_in), (a.out, has_out)].iter().filter(|h| h.1) {
                handle.iter().for_each(|v| to.signed(steps(*v)));
            }
        }
    }

    fn read_pieces(count: usize, from: &mut Reader<'_>) -> Option<Vec<Anchor>> {
        let mut last = [0i64; 2];
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let flags = from.byte()?;
            for at in &mut last {
                *at = at.checked_add(from.signed()?)?;
            }
            let mut handle = |bit: u8| match flags & bit {
                0 => Some([0.0; 2]),
                _ => Some([from.signed()? as f64 / STEPS, from.signed()? as f64 / STEPS]),
            };
            let (into, out_) = (handle(2)?, handle(4)?);
            out.push(Anchor {
                at: last.map(|v| v as f64 / STEPS),
                into,
                out: out_,
                smooth: flags & 1 != 0,
                id: PieceId::default(),
            });
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_is_readable() {
        let mut anchors = [[0.0, 0.0], [10.0, 0.0]].map(Anchor::corner).to_vec();
        anchors[1].into = [-1.0, 0.5];
        anchors[1].smooth = true;
        let closed = true;
        let o = Outline::new(vec![Contour { closed, anchors }]);
        let json = serde_json::to_string(&o).unwrap();
        let expected = r#"[{"closed":true,"anchors":[[0.0,0.0],[10.0,0.0,-1.0,0.5,0.0,0.0,1.0]]}]"#;
        assert_eq!(json, expected);
        assert_eq!(serde_json::from_str::<Outline>(&json).unwrap(), o);
    }
}
