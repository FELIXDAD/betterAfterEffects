//! What is under the pointer, and in a frame that is drawn around things.

use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_vector::kurbo::{Affine, ParamCurveNearest as _, Point, Rect, Shape as _};
use bae_vector::scene::DrawItem;

use crate::query;
use crate::units::Units;

/// The topmost object at `at` that can be worked on; `reach`: how far beside an outline is still
/// on it. What is only an outline is hit on that, what is filled everywhere, as in Illustrator.
pub fn at(units: &Units, stage: &Stage, at: Point, reach: f64) -> Option<PrimPath> {
    let around = Rect::from_center_size(at, (2.0 * reach, 2.0 * reach));
    let near = units.within(around);
    let hit = |i: &u32| {
        let unit = &units.list()[*i as usize];
        hits(&unit.scene.items, at, reach) && !is_locked(stage, &unit.path)
    };
    let found = near.iter().rev().find(|i| hit(i))?;
    Some(whole(stage, &units.list()[*found as usize].path))
}

/// All that `frame` touches, topmost first.
pub fn within(units: &Units, stage: &Stage, frame: Rect) -> Vec<PrimPath> {
    let mut out: Vec<PrimPath> = Vec::new();
    for i in units.within(frame).iter().rev() {
        let unit = &units.list()[*i as usize];
        if is_locked(stage, &unit.path) || !touches(&unit.scene.items, frame) {
            continue;
        }
        let whole = whole(stage, &unit.path);
        if out.last() != Some(&whole) && !out.contains(&whole) {
            out.push(whole);
        }
    }
    out
}

/// The outermost group `art` is in: that is what one click selects.
pub fn whole(stage: &Stage, art: &PrimPath) -> PrimPath {
    let mut out = art.clone();
    for path in art.ancestors() {
        let Some(view) = stage.prim(&path) else { break };
        if !view.is_a(&PrimType::ART_GROUP) {
            break;
        }
        if view.value("dissolved") != Some(&Value::Bool(true)) {
            out = path;
        }
    }
    out
}

fn is_locked(stage: &Stage, art: &PrimPath) -> bool {
    let is = |path: &PrimPath| {
        let view = stage.prim(path)?;
        view.prim_type()
            .is_some_and(query::is_artwork)
            .then(|| view.value("locked") == Some(&Value::Bool(true)))
    };
    let mut at = Some(art.clone());
    while let Some(path) = at {
        match is(&path) {
            Some(true) => return true,
            Some(false) => at = path.parent(),
            None => return false,
        }
    }
    false
}

fn hits(items: &[DrawItem], at: Point, reach: f64) -> bool {
    let local = |to: Affine| (to.determinant() != 0.0).then(|| to.inverse() * at);
    items.iter().rev().any(|item| match item {
        DrawItem::Fill(f) => local(f.transform).is_some_and(|p| {
            let inside = match f.rule {
                bae_vector::FillRule::NonZero => f.path.winding(p) != 0,
                bae_vector::FillRule::EvenOdd => f.path.winding(p) % 2 != 0,
            };
            inside || near(&f.path, p, reach)
        }),
        DrawItem::Stroke(s) => {
            local(s.transform).is_some_and(|p| near(&s.path, p, reach.max(s.style.width / 2.0)))
        }
        DrawItem::Image(i) => local(i.transform).is_some_and(|p| {
            let [w, h] = i.picture.size().map(f64::from);
            Rect::new(0.0, 0.0, w, h).contains(p)
        }),
        DrawItem::Layer(l) => {
            let clip = l.clip.as_ref();
            let cut =
                clip.is_none_or(|c| local(c.transform).is_some_and(|p| c.path.winding(p) != 0));
            cut && hits(&l.items, at, reach)
        }
    })
}

fn near(path: &bae_vector::kurbo::BezPath, at: Point, reach: f64) -> bool {
    if !path.control_box().inflate(reach, reach).contains(at) {
        return false;
    }
    path.segments()
        .any(|s| s.nearest(at, 0.01 * reach.max(0.1)).distance_sq <= reach * reach)
}

/// Whether an outline of them goes through `frame`, or it is inside of a filled one.
fn touches(items: &[DrawItem], frame: Rect) -> bool {
    let path = |path: &bae_vector::kurbo::BezPath, to: Affine, filled: bool| {
        let path = to * path;
        let all = path.bounding_box();
        if frame.contains(Point::new(all.x0, all.y0)) && frame.contains(Point::new(all.x1, all.y1))
        {
            return true;
        }
        if !all.overlaps(frame) {
            return false;
        }
        let corner = filled && path.winding(frame.center()) != 0;
        corner || path.segments().any(|s| crosses(&s, frame))
    };
    items.iter().any(|item| match item {
        DrawItem::Fill(f) => path(&f.path, f.transform, true),
        DrawItem::Stroke(s) => path(&s.path, s.transform, false),
        DrawItem::Image(i) => {
            let [w, h] = i.picture.size().map(f64::from);
            path(&Rect::new(0.0, 0.0, w, h).to_path(0.1), i.transform, true)
        }
        DrawItem::Layer(l) => {
            let clip = l.clip.as_ref();
            clip.is_none_or(|c| path(&c.path, c.transform, true)) && touches(&l.items, frame)
        }
    })
}

/// Whether a piece of an outline goes through `frame`: cut in halves until it is clear.
fn crosses(segment: &bae_vector::kurbo::PathSeg, frame: Rect) -> bool {
    use bae_vector::kurbo::ParamCurve as _;
    let mut open = vec![(*segment, 0)];
    while let Some((s, deep)) = open.pop() {
        let all = s.bounding_box();
        let inside =
            |p: Point| frame.x0 <= p.x && p.x <= frame.x1 && frame.y0 <= p.y && p.y <= frame.y1;
        if inside(s.start()) || inside(s.end()) {
            return true;
        }
        let apart =
            all.x1 < frame.x0 || all.x0 > frame.x1 || all.y1 < frame.y0 || all.y0 > frame.y1;
        if apart || deep > 16 {
            continue;
        }
        let (a, b) = s.subdivide();
        open.extend([(a, deep + 1), (b, deep + 1)]);
    }
    false
}
