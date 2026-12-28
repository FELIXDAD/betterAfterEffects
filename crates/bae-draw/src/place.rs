//! Where artwork is: from its own coordinates to those of what it is in, and to the drawing's.

use bae_model::outline::Outline;
use bae_model::{PrimPath, PrimType, PrimView, Stage, Value};
use bae_vector::content::GroupTransform;
use bae_vector::kurbo::{Affine, BezPath, Point, Rect, Shape as _, Vec2};

use crate::blend::outlined;
use crate::letters::Installed;
use crate::made::Made;
use crate::repeat::Repeat;
use crate::scene::{Painter, place_item};
use crate::{query, shape};

pub(crate) const POSITION: &str = "transform:position";
const ANCHOR: &str = "transform:anchor_point";
const SCALE: &str = "transform:scale";
const ROTATION: &str = "transform:rotation";
const SKEW: &str = "transform:skew";

/// The numbers of a transform, as they are kept.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub position: [f64; 2],
    pub anchor: [f64; 2],
    /// Percent.
    pub scale: [f64; 2],
    /// Degrees.
    pub rotation: f64,
    pub skew: f64,
}

impl Placed {
    pub fn of(view: &PrimView<'_>) -> Self {
        let two = |attr: &str, or: [f64; 2]| match view.value(attr) {
            Some(Value::Vec2(v)) => *v,
            _ => or,
        };
        let one = |attr: &str| view.value(attr).and_then(Value::as_f64).unwrap_or(0.0);
        Placed {
            position: two(POSITION, [0.0; 2]),
            anchor: two(ANCHOR, [0.0; 2]),
            scale: two(SCALE, [100.0; 2]),
            rotation: one(ROTATION),
            skew: one(SKEW),
        }
    }

    pub fn matrix(&self) -> Affine {
        GroupTransform {
            anchor_point: self.anchor,
            position: self.position,
            scale: self.scale,
            rotation: self.rotation,
            skew: self.skew,
            ..GroupTransform::default()
        }
        .matrix()
    }

    /// Where it is after `by` was done to it, in the coordinates of what it is in. Only what `by`
    /// changes is another number: who moves something does not touch how it is turned.
    pub fn after(&self, by: Affine) -> Self {
        let [a, b, c, d, ..] = by.as_coeffs();
        let position = by * point(self.position);
        let mut out = Placed {
            position: settled(position.to_vec2(), self.position),
            ..*self
        };
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * (1.0 + a.abs());
        if near(a, 1.0) && near(b, 0.0) && near(c, 0.0) && near(d, 1.0) {
            return out;
        }
        let larger = a.hypot(b);
        if near(a, d) && near(b, -c) && larger > 0.0 {
            // Turned, and as much larger in every direction.
            out.rotation = turned(self.rotation + b.atan2(a).to_degrees(), self.rotation);
            if !near(larger, 1.0) {
                out.scale = self.scale.map(|v| rounded(v * larger));
            }
            return out;
        }
        let [a, b, c, d, ..] = (by * self.matrix()).as_coeffs();
        let (x, y) = (Vec2::new(a, b), Vec2::new(c, d));
        let wide = x.hypot();
        if wide < 1e-12 {
            out.scale = [0.0, rounded(y.hypot() * 100.0)];
            return out;
        }
        let along = x / wide;
        let (across, high) = (along.dot(y), along.cross(y));
        out.rotation = turned(along.y.atan2(along.x).to_degrees(), self.rotation);
        out.scale = [wide, high].map(|v| rounded(v * 100.0));
        out.skew = match high.abs() < 1e-12 {
            true => 0.0,
            false => rounded(-(across / high).atan().to_degrees()),
        };
        out
    }

    /// What is another number in `self` than in `was`.
    pub fn changes(&self, was: &Placed) -> Vec<(&'static str, Value)> {
        let mut out = Vec::new();
        let mut two = |attr, now: [f64; 2], was: [f64; 2]| {
            if now != was {
                out.push((attr, Value::Vec2(now)));
            }
        };
        two(POSITION, self.position, was.position);
        two(ANCHOR, self.anchor, was.anchor);
        two(SCALE, self.scale, was.scale);
        let mut one = |attr, now: f64, was: f64| {
            if now != was {
                out.push((attr, Value::Float(now)));
            }
        };
        one(ROTATION, self.rotation, was.rotation);
        one(SKEW, self.skew, was.skew);
        out
    }
}

pub(crate) fn point([x, y]: [f64; 2]) -> Point {
    Point::new(x, y)
}

/// To a billionth: what is worked out there and back is the same number.
fn rounded(v: f64) -> f64 {
    let near = (v * 1e9).round() / 1e9;
    if near.is_finite() { near + 0.0 } else { v }
}

/// `now`, or `was` if that is not more than a rounding away.
fn settled(now: Vec2, was: [f64; 2]) -> [f64; 2] {
    let one = |now: f64, was: f64| match (now - was).abs() < 1e-9 {
        true => was,
        false => rounded(now),
    };
    [one(now.x, was[0]), one(now.y, was[1])]
}

/// Degrees from -180 to 180, unless it is as before.
fn turned(now: f64, was: f64) -> f64 {
    let by = rounded((now - was).rem_euclid(360.0));
    if by == 0.0 || by == 360.0 {
        return was;
    }
    let now = rounded(now.rem_euclid(360.0));
    if now > 180.0 {
        rounded(now - 360.0)
    } else {
        now
    }
}

/// From the coordinates of `art` to its drawing's.
pub fn in_drawing(stage: &Stage, art: &PrimPath) -> Affine {
    let mut out = Affine::IDENTITY;
    let mut at = Some(art.clone());
    while let Some(path) = at {
        let Some(view) = stage.prim(&path) else { break };
        // (An opacity mask and a symbol have none.)
        if view.is_a(&PrimType::DRAWING) {
            break;
        }
        if view.prim_type().is_some_and(query::is_artwork) {
            out = Placed::of(&view).matrix() * out;
        }
        at = path.parent();
    }
    out
}

/// From the coordinates of `path` to those of `within`, which it is in.
pub(crate) fn up_to(stage: &Stage, path: &PrimPath, within: &PrimPath) -> Affine {
    let mut out = Affine::IDENTITY;
    let mut at = Some(path.clone());
    while let Some(path) = at.filter(|p| p != within) {
        if let Some(view) = stage.prim(&path) {
            out = Placed::of(&view).matrix() * out;
        }
        at = path.parent();
    }
    out
}

/// The outline as it is drawn.
pub fn bez_path(outline: &Outline) -> BezPath {
    let mut out = BezPath::new();
    for contour in &outline.contours {
        let anchors = &contour.anchors;
        let Some(first) = anchors.first() else {
            continue;
        };
        let point = |p: [f64; 2], by: [f64; 2]| point([p[0] + by[0], p[1] + by[1]]);
        out.move_to(point(first.at, [0.0; 2]));
        let next = anchors.iter().skip(1);
        let next = next.chain(contour.closed.then_some(first));
        for (a, b) in anchors.iter().zip(next) {
            if a.out == [0.0; 2] && b.into == [0.0; 2] {
                out.line_to(point(b.at, [0.0; 2]));
            } else {
                let end = point(b.at, [0.0; 2]);
                out.curve_to(point(a.at, a.out), point(b.at, b.into), end);
            }
        }
        if contour.closed {
            out.close_path();
        }
    }
    out
}

/// What `art` covers, without its strokes and effects, after `by`. `None`: nothing, or not known
/// here (a text needs its fonts).
pub fn bounds(stage: &Stage, art: &PrimPath, by: Affine) -> Option<Rect> {
    let own = Placed::of(&stage.prim(art)?).matrix();
    bounds_with(stage, art, by * own)
}

/// [`bounds`] with `by` in place of where `art` is itself.
pub fn bounds_with(stage: &Stage, art: &PrimPath, by: Affine) -> Option<Rect> {
    let view = stage.prim(art)?;
    let prim_type = view.prim_type()?;
    if *prim_type == PrimType::ART_PATH {
        let path = bez_path(&shape::outline(&view)?);
        return (!path.is_empty()).then(|| (by * path).bounding_box());
    }
    if *prim_type == PrimType::ART_TEXT {
        let at = by * Point::ZERO;
        return Some(Rect::from_points(at, at));
    }
    if *prim_type == PrimType::ART_IMAGE {
        let source = view.value("source")?.as_prim_ref()?;
        let source = stage.prim(source)?;
        let pixels = |attr: &str| source.value(attr).and_then(Value::as_f64);
        let size = Rect::new(0.0, 0.0, pixels("width")?, pixels("height")?);
        return Some(by.transform_rect_bbox(size));
    }
    let within = query::artwork(stage, art);
    let all = |by: Affine| {
        let one = |inner: &PrimPath| match inner.parent() {
            Some(parent) if parent != *art => bounds(stage, inner, by * up_to(stage, &parent, art)),
            _ => bounds(stage, inner, by),
        };
        within.iter().filter_map(one).reduce(|a, b| a.union(b))
    };
    match Made::of(&view) {
        Some(Made::Repeat(repeat)) => {
            let inside = all(Affine::IDENTITY)?;
            if let Some(area) = repeat.clip(inside) {
                return Some(by.transform_rect_bbox(area));
            }
            let around = matches!(repeat, Repeat::Radial { .. });
            let one = |to: Affine| match around {
                true => all(by * to),
                false => Some((by * to).transform_rect_bbox(inside)),
            };
            let places = repeat.places(inside).into_iter();
            places.filter_map(one).reduce(|a, b| a.union(b))
        }
        Some(Made::Envelope(_)) => {
            let drawing = query::drawing_of(stage, art)?;
            let painter = Painter::new(stage, &drawing, &Installed);
            let mut items = painter.envelope(art);
            items.iter_mut().for_each(|item| place_item(item, by));
            outlined(&items)
        }
        // (A blend goes no farther than its objects, and the line they lie on.)
        Some(Made::Blend(_) | Made::LivePaint(_)) | None => all(by),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Affine, b: Affine) -> bool {
        let all = a.as_coeffs().into_iter().zip(b.as_coeffs());
        all.into_iter().all(|(a, b)| (a - b).abs() < 1e-6)
    }

    #[test]
    fn what_is_done_to_it_changes_its_own_number() {
        let was = Placed {
            position: [100.0, 50.0],
            anchor: [3.0, 4.0],
            scale: [120.0, 80.0],
            rotation: 30.0,
            skew: 10.0,
        };
        let attrs = |by: Affine| -> Vec<&str> {
            let now = was.after(by);
            assert!(close(now.matrix(), by * was.matrix()), "{now:?}");
            now.changes(&was)
                .into_iter()
                .map(|(attr, _)| attr)
                .collect()
        };
        let own = Point::new(100.0, 50.0);
        assert_eq!(attrs(Affine::translate((5.0, 0.0))), [POSITION]);
        assert_eq!(attrs(Affine::rotate_about(0.4, own)), [ROTATION]);
        assert_eq!(attrs(Affine::scale_about(2.0, own)), [SCALE]);
        let far = Affine::rotate_about(1.0, (0.0, 0.0));
        assert_eq!(attrs(far), [POSITION, ROTATION]);
        // Wider only, of something that is turned.
        let wider = Affine::translate(own.to_vec2())
            * Affine::scale_non_uniform(2.0, 1.0)
            * Affine::translate(-own.to_vec2());
        assert_eq!(attrs(wider), [SCALE, ROTATION, SKEW]);
        let mirrored = Affine::scale_non_uniform(-1.0, 1.0);
        assert_eq!(attrs(mirrored).first(), Some(&POSITION));
        // There and back.
        let there = Affine::rotate_about(0.7, (20.0, -9.0));
        let back = was.after(there).after(there.inverse());
        assert!(close(back.matrix(), was.matrix()));
        let turned = was.after(Affine::rotate_about(std::f64::consts::PI, own));
        assert_eq!(
            turned.after(Affine::rotate_about(std::f64::consts::PI, own)),
            was
        );
    }
}
