//! What is under the pointer, and in a frame that is drawn around things.

use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_vector::kurbo::{Affine, ParamCurveNearest as _, Point, Rect, Shape as _};
use bae_vector::scene::DrawItem;

use crate::blend::Blend;
use crate::units::{Unit, Units};
use crate::{place, query, shape};

/// The topmost object at `at` that can be worked on; `reach`: how far beside an outline is still
/// on it. What is only an outline is hit on that, what is filled everywhere, as in Illustrator.
pub fn at(units: &Units, stage: &Stage, at: Point, reach: f64) -> Option<PrimPath> {
    if let Some(root) = units.root() {
        let leaf = leaf(units, stage, at, reach)?;
        return Some(whole_in(stage, &leaf, root));
    }
    let around = Rect::from_center_size(at, (2.0 * reach, 2.0 * reach));
    let near = units.within(around);
    let hit = |i: &u32| {
        let unit = &units.list()[*i as usize];
        is_hit(stage, unit, at, reach) && !is_locked(stage, &unit.path)
    };
    let found = near.iter().rev().find(|i| hit(i))?;
    Some(whole(stage, &units.list()[*found as usize].path))
}

/// The topmost path, text or picture there itself, in whatever groups it is: what the direct and
/// the group selection tool hit.
pub fn leaf(units: &Units, stage: &Stage, at: Point, reach: f64) -> Option<PrimPath> {
    let around = Rect::from_center_size(at, (2.0 * reach, 2.0 * reach));
    let near = units.within(around);
    let mut hit = near.iter().rev().filter_map(|i| {
        let unit = &units.list()[*i as usize];
        if !is_hit(stage, unit, at, reach) || is_locked(stage, &unit.path) {
            return None;
        }
        // (A group that is seen as a whole is one piece of the canvas.)
        inside(stage, &unit.path, at, reach)
    });
    hit.next()
}

fn inside(stage: &Stage, art: &PrimPath, at: Point, reach: f64) -> Option<PrimPath> {
    let view = stage.prim(art)?;
    let is = |attr: &str, value: bool| view.value(attr) == Some(&Value::Bool(value));
    if is("visible", false) || is("locked", true) || is("guide", true) {
        return None;
    }
    if view.is_a(&PrimType::ART_GROUP) && !query::is_only_shown(&view) {
        let all = query::artwork(stage, art);
        let found = all.iter().find_map(|a| inside(stage, a, at, reach));
        // (A step of a blend is no object of its own: it is the blend.)
        let is_blend = Blend::of(&view).is_some();
        return found.or_else(|| is_blend.then(|| art.clone()));
    }
    if !view.is_a(&PrimType::ART_PATH) {
        return Some(art.clone());
    }
    let own = place::in_drawing(stage, art) * place::bez_path(&shape::outline(&view)?);
    let kind = view.value("fill:kind").and_then(Value::as_str);
    let filled = kind.is_some_and(|k| k != "none") && own.winding(at) != 0;
    let wide = match view.value("stroke:kind").and_then(Value::as_str) {
        Some("none") | None => 0.0,
        _ => view
            .value("stroke:width")
            .and_then(Value::as_f64)
            .unwrap_or(1.0),
    };
    (filled || self::near(&own, at, reach.max(wide / 2.0))).then(|| art.clone())
}

/// All that `frame` touches, topmost first.
pub fn within(units: &Units, stage: &Stage, frame: Rect) -> Vec<PrimPath> {
    let mut out: Vec<PrimPath> = Vec::new();
    if let Some(root) = units.root() {
        for leaf in leaves_within(units, stage, frame) {
            let whole = whole_in(stage, &leaf, root);
            if !out.contains(&whole) {
                out.push(whole);
            }
        }
        return out;
    }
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

/// The paths, texts and pictures `frame` touches, in whatever groups they are.
pub fn leaves_within(units: &Units, stage: &Stage, frame: Rect) -> Vec<PrimPath> {
    let mut out = Vec::new();
    for i in units.within(frame).iter().rev() {
        let unit = &units.list()[*i as usize];
        if !is_locked(stage, &unit.path) && touches(&unit.scene.items, frame) {
            inside_frame(stage, &unit.path, frame, &mut out);
        }
    }
    out
}

fn inside_frame(stage: &Stage, art: &PrimPath, frame: Rect, out: &mut Vec<PrimPath>) {
    let Some(view) = stage.prim(art) else { return };
    let is = |attr: &str, value: bool| view.value(attr) == Some(&Value::Bool(value));
    if is("visible", false) || is("locked", true) || is("guide", true) {
        return;
    }
    if view.is_a(&PrimType::ART_GROUP) && !query::is_only_shown(&view) {
        for inside in query::artwork(stage, art) {
            inside_frame(stage, &inside, frame, out);
        }
        return;
    }
    if view.is_a(&PrimType::ART_PATH) {
        let Some(outline) = shape::outline(&view) else {
            return;
        };
        let own = place::in_drawing(stage, art) * place::bez_path(&outline);
        let kind = view.value("fill:kind").and_then(Value::as_str);
        if !touches_path(&own, kind.is_some_and(|k| k != "none"), frame) {
            return;
        }
    }
    if !out.contains(art) {
        out.push(art.clone());
    }
}

/// The outermost group `art` is in: that is what one click selects.
pub fn whole(stage: &Stage, art: &PrimPath) -> PrimPath {
    whole_in(stage, art, &PrimPath::root())
}

/// The same while only `root` is worked on: what is directly in that.
pub fn whole_in(stage: &Stage, art: &PrimPath, root: &PrimPath) -> PrimPath {
    let mut out = art.clone();
    if art == root {
        return out;
    }
    for path in art.ancestors() {
        if path == *root {
            break;
        }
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

/// A text is hit anywhere in its lines, also between its letters (Illustrator has a preference for
/// that: Type Object Selection by Path Only, off).
fn is_hit(stage: &Stage, unit: &Unit, at: Point, reach: f64) -> bool {
    let view = stage.prim(&unit.path);
    match view.is_some_and(|v| v.is_a(&PrimType::ART_TEXT)) {
        true => unit.bounds.inflate(reach, reach).contains(at),
        false => hits(&unit.scene.items, at, reach),
    }
}

/// Whether it, or a group or layer it is in, is locked.
pub fn is_locked(stage: &Stage, art: &PrimPath) -> bool {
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
        touches_path(&(to * path), filled, frame)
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

fn touches_path(path: &bae_vector::kurbo::BezPath, filled: bool, frame: Rect) -> bool {
    let all = path.bounding_box();
    if frame.contains(Point::new(all.x0, all.y0)) && frame.contains(Point::new(all.x1, all.y1)) {
        return true;
    }
    if !all.overlaps(frame) {
        return false;
    }
    let corner = filled && path.winding(frame.center()) != 0;
    corner || path.segments().any(|s| crosses(&s, frame))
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
