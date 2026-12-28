//! Object ▸ Shape: a path becomes a live shape, and a live shape a path. Object ▸ Transform ▸ Reset
//! Bounding Box: how an object is turned goes into its anchors. Object ▸ Create Trim Marks.

use bae_model::outline::{Anchor, Contour};
use bae_vector::kurbo::{Affine, Point, Rect, Vec2};
use serde::Deserialize;

use super::art::add;
use super::order::home;
use super::pathfinder::look_of;
use super::paths::{contours, moved, paths_of};
use super::points::write;
use super::*;
use crate::place::{self, Placed};
use crate::query;

/// Objects of a drawing.
#[derive(Deserialize, JsonSchema)]
pub struct ReshapeParams {
    /// Of groups and layers all in them.
    pub objects: Vec<PrimPath>,
}

/// Has the fills and strokes of `path` be where they were: what they are said in is another than
/// when `look` was read.
fn keep_look(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    look: &super::pathfinder::Look,
) -> Result<(), CommandError> {
    let to = place::in_drawing(tx.stage(), path);
    for (attr, value) in look.at(to) {
        if look.set.get(&attr) != Some(&value) {
            set(tx, path, &attr, value)?;
        }
    }
    Ok(())
}

// ----------------------------------------------------------------

/// A live shape: what kind, how large, where its middle is and how far it is turned.
#[derive(Clone, Debug, PartialEq)]
struct Shape {
    kind: &'static str,
    size: [f64; 2],
    middle: Point,
    /// Radians.
    turned: f64,
    sides: usize,
}

/// How far a handle is out for a quarter of a circle, of its radius.
const ROUND: f64 = 0.552_284_75;

/// The live shape that `contour` looks like. `None`: it is none of them.
fn shape_of(contour: &Contour) -> Option<Shape> {
    let all = &contour.anchors;
    let at: Vec<Point> = all.iter().map(|a| Point::new(a.at[0], a.at[1])).collect();
    let sum = at.iter().fold(Vec2::ZERO, |sum, p| sum + p.to_vec2());
    let middle = (sum / at.len().max(1) as f64).to_point();
    let far = at.iter().map(|p| p.distance(middle)).fold(0.0, f64::max);
    if far < 1e-6 {
        return None;
    }
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-4 * far;
    let plain = |a: &Anchor| {
        [a.into, a.out]
            .iter()
            .all(|h| h[0].hypot(h[1]) <= 1e-6 * far)
    };
    let shape = |kind, size: [f64; 2], turned: f64, sides| {
        Some(Shape {
            kind,
            size,
            middle,
            turned,
            sides,
        })
    };
    // Between -45 and 45 degrees, wide and high change places for that.
    let upright = |way: Vec2, size: [f64; 2]| {
        let quarter = std::f64::consts::FRAC_PI_2;
        let turns = (way.atan2() / quarter).round();
        let size = match turns as i64 % 2 {
            0 => size,
            _ => [size[1], size[0]],
        };
        (way.atan2() - turns * quarter, size)
    };
    if !contour.closed {
        let [a, b] = at.as_slice() else { return None };
        let by = *b - *a;
        return all
            .iter()
            .all(plain)
            .then(|| shape("line", [by.x, by.y], 0.0, 0))?;
    }
    if at.len() < 3 {
        return None;
    }
    if at.len() == 4 && all.iter().all(plain) {
        let sides = [at[1] - at[0], at[2] - at[1], at[3] - at[2], at[0] - at[3]];
        let square = near(sides[0].dot(sides[1]) / far, 0.0);
        let pairs = near((sides[0] + sides[2]).hypot(), 0.0);
        if !square || !pairs {
            return None;
        }
        let (turned, size) = upright(sides[0], [sides[0].hypot(), sides[1].hypot()]);
        return shape("rectangle", size, turned, 0);
    }
    if at.len() == 4 {
        // An anchor at the end of each of its axes, a handle along the other one.
        let axes = [at[0] - middle, at[1] - middle];
        let mut fits = near(axes[0].dot(axes[1]) / far, 0.0)
            && near((at[2] - middle + axes[0]).hypot(), 0.0)
            && near((at[3] - middle + axes[1]).hypot(), 0.0);
        for (i, anchor) in all.iter().enumerate() {
            let next = at[(i + 1) % 4] - middle;
            let out = Vec2::new(anchor.out[0], anchor.out[1]);
            let into = Vec2::new(anchor.into[0], anchor.into[1]);
            fits &= near((out - next * ROUND).hypot(), 0.0);
            fits &= near((into + next * ROUND).hypot(), 0.0);
        }
        if !fits {
            return None;
        }
        let size = [axes[0].hypot() * 2.0, axes[1].hypot() * 2.0];
        let (turned, size) = upright(axes[0], size);
        return shape("ellipse", size, turned, 0);
    }
    // As far from the middle, and from each other.
    let count = at.len();
    let side = at[0].distance(at[1]);
    let even = (0..count).all(|i| {
        near(at[i].distance(middle), far) && near(at[i].distance(at[(i + 1) % count]), side)
    });
    let once = near(
        side,
        2.0 * far * (std::f64::consts::PI / count as f64).sin(),
    );
    if !even || !once || !all.iter().all(plain) {
        return None;
    }
    // (It has a corner at the top when it is not turned.)
    let step = std::f64::consts::TAU / count as f64;
    let from_top = (at[0] - middle).atan2() + std::f64::consts::FRAC_PI_2;
    let turned = from_top - (from_top / step).round() * step;
    shape("polygon", [far * 2.0; 2], turned, count)
}

pub struct ConvertToShape;

impl Command for ConvertToShape {
    type Params = ReshapeParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.to_shape";
    const TITLE: &'static str = "Convert to Shape";
    const DESCRIPTION: &'static str = "Make live shapes of paths of a drawing that look like one: a rectangle, an ellipse, a line, a regular polygon. Others stay as they are. Returns those that are one now.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut paths = Vec::new();
        for path in paths_of(tx.stage(), &p.objects)? {
            let view = tx.stage().require_prim(&path)?;
            let live = view.value("shape:kind").and_then(Value::as_str);
            if live.is_some_and(|kind| kind != "none") {
                continue;
            }
            let all = contours(tx.stage(), &path)?;
            let [contour] = all.as_slice() else { continue };
            let Some(shape) = shape_of(contour) else {
                continue;
            };
            let look = look_of(tx.stage(), &path)?;
            let own = Placed::of(&tx.stage().require_prim(&path)?).matrix();
            if own.determinant() == 0.0 {
                continue;
            }
            set(tx, &path, "shape:kind", Value::Enum(shape.kind.into()))?;
            set(tx, &path, "shape:size", Value::Vec2(shape.size))?;
            if shape.sides > 0 {
                set(tx, &path, "shape:sides", Value::Int(shape.sides as i64))?;
            }
            tx.clear_attr(&path, "path")?;
            let to = Affine::translate(shape.middle.to_vec2()) * Affine::rotate(shape.turned);
            shift(tx, &path, own * to * own.inverse())?;
            keep_look(tx, &path, &look)?;
            paths.push(path);
        }
        match paths.is_empty() {
            true => Err(fail("none of them looks like a shape")),
            false => Ok(ArtOutput { paths }),
        }
    }
}

pub struct ExpandShape;

impl Command for ExpandShape {
    type Params = ReshapeParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.expand_shape";
    const TITLE: &'static str = "Expand Shape";
    const DESCRIPTION: &'static str = "Make paths with anchors of live shapes of a drawing: they look the same, and have no numbers any more. Returns those that were one.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut paths = Vec::new();
        for path in paths_of(tx.stage(), &p.objects)? {
            let view = tx.stage().require_prim(&path)?;
            let live = view.value("shape:kind").and_then(Value::as_str);
            if live.is_none_or(|kind| kind == "none") {
                continue;
            }
            let all = contours(tx.stage(), &path)?;
            write(tx, &path, all)?;
            paths.push(path);
        }
        match paths.is_empty() {
            true => Err(fail("none of them is a live shape")),
            false => Ok(ArtOutput { paths }),
        }
    }
}

// ----------------------------------------------------------------

pub struct ResetBox;

#[derive(Deserialize, JsonSchema)]
pub struct ResetBoxParams {
    /// Paths and groups; of other objects none is changed.
    pub objects: Vec<PrimPath>,
}

impl Command for ResetBox {
    type Params = ResetBoxParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.reset_box";
    const TITLE: &'static str = "Reset Bounding Box";
    const DESCRIPTION: &'static str = "Have the box around paths and groups of a drawing be upright again: how they are turned, slanted and scaled is in their anchors, or in what is in them, then. They look the same. Returns those it changed.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut paths = Vec::new();
        for object in outermost(&p.objects) {
            require_art(tx.stage(), &object)?;
            let view = tx.stage().require_prim(&object)?;
            let was = Placed::of(&view);
            let plain = Placed {
                scale: [100.0; 2],
                rotation: 0.0,
                skew: 0.0,
                ..was
            };
            if was == plain {
                continue;
            }
            if view.is_a(&PrimType::ART_PATH) {
                let look = look_of(tx.stage(), &object)?;
                let to = plain.matrix().inverse() * was.matrix();
                let all = contours(tx.stage(), &object)?;
                write(tx, &object, all.iter().map(|c| moved(c, to)).collect())?;
                put(tx, &object, &was, &plain)?;
                keep_look(tx, &object, &look)?;
            } else if view.is_a(&PrimType::ART_GROUP) {
                let to = plain.matrix().inverse() * was.matrix();
                for inside in query::artwork(tx.stage(), &object) {
                    super::blend::shift_in(tx, &object, &inside, to)?;
                }
                put(tx, &object, &was, &plain)?;
            } else {
                continue;
            }
            paths.push(object);
        }
        Ok(ArtOutput { paths })
    }
}

fn put(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
    was: &Placed,
    now: &Placed,
) -> Result<(), CommandError> {
    let mut changes = now.changes(was).into_iter();
    changes.try_for_each(|(attr, value)| set(tx, art, attr, value))
}

// ----------------------------------------------------------------

/// How far a mark is from the artwork, how long and how thick it is, in points. (Not measured yet.)
const BESIDE: f64 = 9.0;
const LONG: f64 = 18.0;
const THICK: f64 = 0.3;

pub struct TrimMarks;

#[derive(Deserialize, JsonSchema)]
pub struct TrimMarksParams {
    /// Objects of a drawing: the marks are around all of them.
    pub objects: Vec<PrimPath>,
    /// Last segment of the path of their group (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for TrimMarks {
    type Params = TrimMarksParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.trim_marks";
    const TITLE: &'static str = "Create Trim Marks";
    const DESCRIPTION: &'static str = "Draw the eight lines around objects of a drawing that say where it is to be cut: a group above them. Returns it.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut all: Option<Rect> = None;
        for object in &p.objects {
            require_art(tx.stage(), object)?;
            let parent = object.parent().unwrap_or_else(PrimPath::root);
            let to = place::in_drawing(tx.stage(), &parent);
            if let Some(is) = place::bounds(tx.stage(), object, to) {
                all = Some(all.map_or(is, |all| all.union(is)));
            }
        }
        let (Some(area), Some(first)) = (all, p.objects.first()) else {
            return Err(fail("there is nothing to put marks around"));
        };
        let mut lines = Vec::new();
        for (x, out_x) in [(area.x0, -1.0), (area.x1, 1.0)] {
            for (y, out_y) in [(area.y0, -1.0), (area.y1, 1.0)] {
                let far = [BESIDE, BESIDE + LONG];
                lines.push(far.map(|v| Point::new(x + out_x * v, y)));
                lines.push(far.map(|v| Point::new(x, y + out_y * v)));
            }
        }
        let (within, above) = home(tx.stage(), first);
        let back = place::in_drawing(tx.stage(), &within).inverse();
        let line = |ends: [Point; 2]| {
            let ends = ends.map(|p| back * p);
            let set = [
                ("stroke:kind", Value::Enum("color".into())),
                ("stroke:color", Value::Color([0.0, 0.0, 0.0, 1.0])),
                ("stroke:width", Value::Float(THICK)),
            ];
            NewArt {
                kind: NewKind::Path {
                    outline: bae_model::outline::Outline::new(vec![Contour {
                        closed: false,
                        anchors: ends.map(|p| Anchor::corner([p.x, p.y])).to_vec(),
                    }]),
                },
                name: None,
                set: set.map(|(attr, v)| (attr.to_owned(), v)).into(),
                mask: None,
                effects: Vec::new(),
            }
        };
        let group = NewArt {
            kind: NewKind::Group {
                objects: lines.into_iter().map(line).collect(),
            },
            name: None,
            set: BTreeMap::new(),
            mask: None,
            effects: Vec::new(),
        };
        let siblings = tx.stage().children(&within);
        let index = siblings.iter().position(|c| *c == above).unwrap_or(0);
        let path = match p.prim {
            Some(prim) => super::art::add_as(tx, &within, index, group, Some(prim))?,
            None => add(tx, &within, index, group)?,
        };
        Ok(ArtOutput { paths: vec![path] })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(contour: &Contour) -> Option<Shape> {
        shape_of(contour)
    }

    fn live(kind: &str, size: [f64; 2], sides: u32) -> Contour {
        let numbers = crate::shape::Numbers {
            size,
            sides,
            inner: 50.0,
            ..Default::default()
        };
        crate::shape::of(kind, &numbers).unwrap().contours[0].clone()
    }

    /// Each live shape is found again, moved and turned.
    #[test]
    fn shapes_are_found_by_their_anchors() {
        let to = Affine::translate((30.0, -7.0)) * Affine::rotate(0.3);
        for (kind, size, sides) in [
            ("rectangle", [40.0, 20.0], 0),
            ("rectangle", [20.0, 20.0], 0),
            ("ellipse", [40.0, 20.0], 0),
            ("polygon", [50.0, 50.0], 5),
            ("polygon", [50.0, 50.0], 6),
        ] {
            let contour = moved(&live(kind, size, sides), to);
            let shape = is(&contour).unwrap_or_else(|| panic!("{kind}"));
            assert_eq!((shape.kind, shape.sides), (kind, sides as usize));
            let off = [0, 1].map(|i| (shape.size[i] - size[i]).abs());
            assert!(off.iter().all(|v| *v < 1e-3), "{kind}: {shape:?}");
            assert!((shape.turned - 0.3).abs() < 1e-6, "{kind}: {shape:?}");
            assert!(shape.middle.distance(Point::new(30.0, -7.0)) < 1e-3);
        }
        let line = live("line", [30.0, 10.0], 0);
        assert_eq!(is(&line).unwrap().size, [30.0, 10.0]);
        // Neither of these is one.
        assert_eq!(is(&live("star", [50.0, 50.0], 5)), None);
        let mut kite = live("rectangle", [40.0, 20.0], 0);
        kite.anchors[0].at[0] -= 3.0;
        assert_eq!(is(&kite), None);
    }
}
