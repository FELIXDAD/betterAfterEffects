//! What is done to paths along a line that is drawn over them: the eraser, the knife, the path
//! eraser and the smooth tool. The lines are in the drawing.

use bae_model::outline::{Anchor, Contour, Outline};
use bae_vector::content::MergeMode;
use bae_vector::kurbo::{self, Affine, BezPath, Point, Rect, Shape as _, Vec2};
use serde::Deserialize;

use super::art::{copies, delete};
use super::order::in_order;
use super::pathfinder::{NOTHING, area, merged, new_outline, outline_of, parts};
use super::paths::{moved, paths_of};
use super::points::write;
use super::*;
use crate::stretch::{beside, piece, stretches, without};
use crate::{fit, place, query, shape};

/// The gap a knife leaves, in points: nobody sees it, and the outlines beside it do not touch.
const HAIR: f64 = 1e-3;

/// The paths of a drawing that are seen and not locked, topmost first: what the eraser and the
/// knife work on when nothing is selected. Not those that clip, and none of live groups.
pub fn loose(stage: &Stage, drawing: &PrimPath) -> Vec<PrimPath> {
    fn go(stage: &Stage, art: &PrimPath, out: &mut Vec<PrimPath>) {
        let Some(view) = stage.prim(art) else { return };
        let is = |attr: &str, value: bool| view.value(attr) == Some(&Value::Bool(value));
        if is("visible", false) || is("locked", true) || is("guide", true) || is("clips", true) {
            return;
        }
        if view.is_a(&PrimType::ART_PATH) {
            out.push(art.clone());
        } else if view.value("live:kind").is_none() {
            for inside in query::artwork(stage, art) {
                go(stage, &inside, out);
            }
        }
    }
    let mut out = Vec::new();
    for layer in query::layers(stage, drawing) {
        go(stage, &layer, &mut out);
    }
    out
}

fn half() -> f64 {
    0.5
}

fn line_of(points: &[[f64; 2]], error: f64) -> Result<Contour, CommandError> {
    let all: Vec<Point> = points.iter().map(|at| place::point(*at)).collect();
    if all.is_empty() || !all.iter().all(|p| p.is_finite()) || error.is_nan() || error <= 0.0 {
        return Err(fail("a line has points, and how near to them it goes"));
    }
    Ok(match points {
        // (A straight one.)
        [_, _] => Contour {
            anchors: points.iter().copied().map(Anchor::corner).collect(),
            closed: false,
        },
        _ => fit::along(&all, error, false),
    })
}

fn bez(contour: Contour) -> BezPath {
    place::bez_path(&Outline::new(vec![contour]))
}

/// It is an area: closed, or painted within.
fn is_area(stage: &Stage, path: &PrimPath) -> bool {
    let Some(view) = stage.prim(path) else {
        return false;
    };
    let outline = shape::outline(&view).unwrap_or_default();
    let fill = |what: &str| view.value(&format!("fill:{what}")).and_then(Value::as_str);
    outline.contours.iter().any(|c| c.closed) || fill("kind").is_some_and(|kind| kind != "none")
}

/// `path` is these parts now, each a path of its own; none, and it is gone.
fn leave(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    parts: Vec<Vec<Contour>>,
    out: &mut Vec<PrimPath>,
) -> Result<(), CommandError> {
    let mut parts = parts.into_iter();
    let Some(first) = parts.next() else {
        return delete(tx, path);
    };
    for part in parts {
        let new = copies(tx, std::slice::from_ref(path), vec![new_name("path")])?;
        write(tx, &new[0], part)?;
        out.extend(new);
    }
    write(tx, path, first)?;
    out.push(path.clone());
    Ok(())
}

/// The parts of an area of the drawing as outlines of `path`.
fn own_parts(stage: &Stage, path: &PrimPath, area: &BezPath) -> Vec<Vec<Contour>> {
    let own = place::in_drawing(stage, path).inverse();
    let of = |part: BezPath| new_outline(&(own * part)).contours;
    parts(area).into_iter().map(of).collect()
}

pub struct EraseArt;

#[derive(Deserialize, JsonSchema)]
pub struct EraseArtParams {
    /// Paths; of groups and layers those in them.
    pub objects: Vec<PrimPath>,
    #[serde(flatten)]
    pub way: SweptParams,
}

/// What a round or flat brush goes over.
#[derive(Deserialize, JsonSchema)]
pub struct SweptParams {
    /// Its way over the drawing.
    #[serde(default)]
    pub points: Vec<[f64; 2]>,
    /// Instead of a way: all in this rectangle, `[left, top, right, bottom]`.
    #[serde(default)]
    pub area: Option<[f64; 4]>,
    /// How wide it is, in points.
    #[serde(default = "SweptParams::ten")]
    pub size: f64,
    /// Percent of the size it is high.
    #[serde(default = "SweptParams::round")]
    pub roundness: f64,
    /// Degrees it is turned, against the clock.
    #[serde(default)]
    pub angle: f64,
    /// How far its way may be from the points, in points.
    #[serde(default = "half")]
    pub error: f64,
}

impl SweptParams {
    fn ten() -> f64 {
        10.0
    }

    fn round() -> f64 {
        100.0
    }

    /// All that it goes over.
    pub(super) fn covers(&self) -> Result<BezPath, CommandError> {
        if let Some([x0, y0, x1, y1]) = self.area {
            let area = Rect::new(x0, y0, x1, y1).abs();
            if !area.is_finite() || area.area() <= 0.0 {
                return Err(fail("a rectangle has a width and a height"));
            }
            return Ok(area.to_path(0.1));
        }
        let size = self.size;
        let fine = [size, self.roundness, self.angle];
        if !fine.iter().all(|v| v.is_finite()) || size <= 0.0 {
            return Err(fail("a brush has a size"));
        }
        let flat = (self.roundness / 100.0).clamp(0.01, 1.0);
        let nib = Affine::rotate(-self.angle.to_radians()) * Affine::scale_non_uniform(1.0, flat);
        let line = line_of(&self.points, self.error)?;
        // (As if it was round.)
        let line = moved(&line, nib.inverse());
        let round = match line.anchors.as_slice() {
            [] => return Err(fail("a line has points")),
            [only] => kurbo::Circle::new(place::point(only.at), size / 2.0).to_path(1e-3),
            _ => {
                let pen = kurbo::Stroke::new(size)
                    .with_caps(kurbo::Cap::Round)
                    .with_join(kurbo::Join::Round);
                let round = kurbo::stroke(bez(line), &pen, &Default::default(), 0.01);
                bae_vector::operators::uncrossed(&round, false).unwrap_or(round)
            }
        };
        Ok(nib * round)
    }
}

impl Command for EraseArt {
    type Params = EraseArtParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.erase";
    const TITLE: &'static str = "Erase";
    const DESCRIPTION: &'static str = "Take away what a round or flat eraser goes over in paths of a drawing. Of closed and filled ones the area goes, the outline follows the eraser; open lines are cut. What falls apart is several paths then. Returns what is left of those it touched.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let gone = p.way.covers()?;
        let around = gone.bounding_box();
        let mut paths = Vec::new();
        for path in paths_of(tx.stage(), &p.objects)? {
            if is_area(tx.stage(), &path) {
                let (outline, _) = outline_of(tx.stage(), &path)?;
                if !outline.bounding_box().overlaps(around)
                    || area(&merged(&outline, &gone, MergeMode::Intersect)) <= NOTHING
                {
                    continue;
                }
                let left = merged(&outline, &gone, MergeMode::Subtract);
                let left = own_parts(tx.stage(), &path, &left);
                leave(tx, &path, left, &mut paths)?;
                continue;
            }
            let to = place::in_drawing(tx.stage(), &path);
            let covered = |at: Point| around.contains(at) && gone.winding(at) != 0;
            let step = (around.size().min_side() / 8.0).clamp(0.01, 2.0);
            along(tx, &path, to, step, covered, &mut paths)?;
        }
        Ok(ArtOutput { paths })
    }
}

/// Takes the stretches of the contours of a path where `is` holds away; `to`: it comes to the
/// drawing by that. Those that end in one place there stay where they were.
fn along(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    to: Affine,
    step: f64,
    is: impl Fn(Point) -> bool,
    paths: &mut Vec<PrimPath>,
) -> Result<(), CommandError> {
    let view = tx.stage().require_prim(path)?;
    let outline = shape::outline(&view).unwrap_or_default();
    let mut left = Vec::new();
    let mut touched = false;
    for contour in &outline.contours {
        let there = moved(contour, to);
        let gone = stretches(&there, step, &is);
        touched |= !gone.is_empty();
        left.extend(without(contour, &gone));
    }
    if !touched {
        return Ok(());
    }
    // (A compound path stays one.)
    let parts = match outline.contours.len() > 1 && !left.is_empty() {
        true => vec![left],
        false => left.into_iter().map(|contour| vec![contour]).collect(),
    };
    leave(tx, path, parts, paths)
}

pub struct KnifeArt;

#[derive(Deserialize, JsonSchema)]
pub struct KnifeArtParams {
    /// Paths; of groups and layers those in them. Open ones without a fill stay as they are.
    pub objects: Vec<PrimPath>,
    /// The way of the knife over the drawing; two of them: straight from one to the other.
    pub points: Vec<[f64; 2]>,
    /// How far its way may be from the points, in points.
    #[serde(default = "half")]
    pub error: f64,
}

/// The parts of the knife's way that go from edge to edge through an area: where it begins or ends
/// inside nothing is cut.
fn cuts(area: &BezPath, line: &Contour) -> Vec<Contour> {
    let around = area.bounding_box();
    let whole = line.anchors.len() as f64 - 1.0;
    let step = (around.size().max_side() / 400.0).max(0.01);
    let inside = |at: Point| around.contains(at) && area.winding(at) != 0;
    let through = stretches(line, step, inside).into_iter();
    let through = through.filter(|(from, to)| *from > 0.0 && *to < whole);
    // (A bit farther at both ends, that it goes through.)
    through
        .map(|(from, to)| piece(line, (from - 1e-3).max(0.0), (to + 1e-3).min(whole)))
        .collect()
}

/// Those of `objects` that a knife with this way cuts.
pub fn knifed(
    stage: &Stage,
    objects: &[PrimPath],
    points: &[[f64; 2]],
    error: f64,
) -> Vec<PrimPath> {
    let Ok(line) = line_of(points, error) else {
        return Vec::new();
    };
    let paths = paths_of(stage, objects).unwrap_or_default().into_iter();
    let is_cut = |path: &PrimPath| {
        let outline = is_area(stage, path).then(|| outline_of(stage, path).ok());
        outline
            .flatten()
            .is_some_and(|(o, _)| !cuts(&o, &line).is_empty())
    };
    paths.filter(is_cut).collect()
}

impl Command for KnifeArt {
    type Params = KnifeArtParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.knife";
    const TITLE: &'static str = "Knife";
    const DESCRIPTION: &'static str = "Cut closed and filled paths of a drawing along a line drawn over them: each piece is a closed path then, painted as it was. Only where the line goes through from edge to edge. Returns the pieces.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let line = line_of(&p.points, p.error)?;
        let mut paths = Vec::new();
        for path in paths_of(tx.stage(), &p.objects)? {
            if !is_area(tx.stage(), &path) {
                continue;
            }
            let (outline, _) = outline_of(tx.stage(), &path)?;
            let cuts = cuts(&outline, &line);
            if cuts.is_empty() {
                continue;
            }
            let pen = kurbo::Stroke::new(HAIR).with_caps(kurbo::Cap::Butt);
            let gap = |cut| kurbo::stroke(bez(cut), &pen, &Default::default(), HAIR / 10.0);
            let left = cuts.into_iter().map(gap).fold(outline, |left, gap| {
                merged(&left, &gap, MergeMode::Subtract)
            });
            let left = own_parts(tx.stage(), &path, &left);
            leave(tx, &path, left, &mut paths)?;
        }
        Ok(ArtOutput { paths })
    }
}

pub struct ErasePath;

#[derive(Deserialize, JsonSchema)]
pub struct ErasePathParams {
    /// Paths; of groups and layers those in them.
    pub objects: Vec<PrimPath>,
    /// A line along them.
    pub points: Vec<[f64; 2]>,
    /// How near to it counts, in points.
    pub reach: f64,
}

/// The points of a line, and how near to it counts.
fn near(points: &[[f64; 2]], reach: f64) -> Result<Vec<Point>, CommandError> {
    let line: Vec<Point> = points.iter().map(|at| place::point(*at)).collect();
    let fine = line.iter().all(|p| p.is_finite()) && reach > 0.0 && reach.is_finite();
    match line.is_empty() || !fine {
        true => Err(fail("a line has points, and how near to it counts")),
        false => Ok(line),
    }
}

impl Command for ErasePath {
    type Params = ErasePathParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.erase_path";
    const TITLE: &'static str = "Erase Path";
    const DESCRIPTION: &'static str = "Take away the stretches of paths of a drawing that a line drawn along them goes over: closed ones are open then, open ones may fall into two. Returns what is left of those it touched.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let line = near(&p.points, p.reach)?;
        let mut paths = Vec::new();
        for path in paths_of(tx.stage(), &p.objects)? {
            let to = place::in_drawing(tx.stage(), &path);
            let is = |at: Point| beside(&line, at) <= p.reach;
            along(tx, &path, to, p.reach / 4.0, is, &mut paths)?;
        }
        Ok(ArtOutput { paths })
    }
}

pub struct SmoothPath;

#[derive(Deserialize, JsonSchema)]
pub struct SmoothPathParams {
    /// Paths; of groups and layers those in them.
    pub objects: Vec<PrimPath>,
    /// A line along them.
    pub points: Vec<[f64; 2]>,
    /// How near to it counts, in points.
    pub reach: f64,
    /// How far the smooth line may be from what the path is evened out to, in points.
    pub error: f64,
}

/// Points along an open line, `step` from each other.
fn even(contour: &Contour, step: f64) -> Vec<Point> {
    let mut fine: Vec<Point> = Vec::new();
    kurbo::flatten(bez(contour.clone()), step / 20.0, |el| {
        fine.extend(el.end_point());
    });
    let long: f64 = fine.windows(2).map(|p| p[0].distance(p[1])).sum();
    let count = (long / step).ceil().clamp(2.0, 20_000.0);
    let step = long / count;
    let Some(first) = fine.first().copied() else {
        return Vec::new();
    };
    let (mut out, mut before) = (vec![first], 0.0);
    for pair in fine.windows(2) {
        let wide = pair[0].distance(pair[1]);
        while out.len() as f64 <= count && out.len() as f64 * step <= before + wide {
            let t = (out.len() as f64 * step - before) / wide.max(1e-300);
            out.push(pair[0].lerp(pair[1], t));
        }
        before += wide;
    }
    if out.len() as f64 <= count {
        out.extend(fine.last());
    }
    out
}

/// Each point is the middle of those around it. Of an open line the ends stay; a closed one ends
/// where it begins.
fn evened(points: &[Point], wide: usize, closed: bool) -> Vec<Point> {
    let count = points.len() - usize::from(closed);
    let one = |i: usize| {
        let wide = match closed {
            true => wide.min(count / 6),
            false => wide.min(i).min(count - 1 - i),
        };
        let (mut sum, mut all) = (Vec2::ZERO, 0.0);
        for k in 0..=2 * wide {
            let weight = 1.0 + wide.min(k).min(2 * wide - k) as f64;
            let at = match closed {
                true => (i + count + k - wide) % count,
                false => i + k - wide,
            };
            sum += points[at].to_vec2() * weight;
            all += weight;
        }
        (sum / all).to_point()
    };
    let mut out: Vec<Point> = (0..count).map(one).collect();
    if closed {
        out.extend(out.first().copied());
    }
    out
}

/// `then` goes on where `first` ends: one anchor there, smooth if it all but is.
fn weld(first: &mut Vec<Anchor>, then: Vec<Anchor>) {
    let mut then = then.into_iter();
    if let Some(last) = first.last_mut()
        && let Some(next) = then.next()
    {
        last.out = next.out;
        turn_smooth(last);
    }
    first.extend(then);
}

fn turn_smooth(anchor: &mut Anchor) {
    let of = |h: [f64; 2]| Vec2::new(h[0], h[1]);
    let (into, out) = (of(anchor.into), of(anchor.out));
    let long = into.hypot() * out.hypot();
    anchor.smooth = long > 0.0 && into.dot(out) < -0.9 * long;
    if anchor.smooth {
        let way = (out / out.hypot() - into / into.hypot()).normalize();
        let (a, b) = (way * -into.hypot(), way * out.hypot());
        (anchor.into, anchor.out) = ([a.x, a.y], [b.x, b.y]);
    }
}

/// `contour` with these stretches of it smooth.
fn smoothed(contour: &Contour, of: &[(f64, f64)], reach: f64, error: f64) -> Contour {
    let step = reach / 8.0;
    let fitted = |from: f64, to: f64, closed: bool| {
        let points = evened(&even(&piece(contour, from, to), step), 12, closed);
        fit::along(&points, error, closed)
    };
    let whole = contour.anchors.len() as f64 - f64::from(u8::from(!contour.closed));
    if let ([(from, to)], true) = (of, contour.closed)
        && to - from >= whole
    {
        return fitted(0.0, whole, true);
    }
    let kept = without(contour, of);
    let mut kept = kept.into_iter();
    let mut anchors: Vec<Anchor> = Vec::new();
    let mut end = 0.0;
    for (from, to) in of {
        // (What comes first of an open one is before the first stretch.)
        if !contour.closed
            && *from - end > 1e-6
            && let Some(kept) = kept.next()
        {
            weld(&mut anchors, kept.anchors);
        }
        weld(&mut anchors, fitted(*from, *to, false).anchors);
        end = *to;
        if contour.closed
            && let Some(kept) = kept.next()
        {
            weld(&mut anchors, kept.anchors);
        }
    }
    for rest in kept {
        weld(&mut anchors, rest.anchors);
    }
    if contour.closed
        && anchors.len() > 2
        && let Some(last) = anchors.pop()
    {
        // (It is where the first one is.)
        anchors[0].into = last.into;
        turn_smooth(&mut anchors[0]);
    }
    Contour {
        anchors,
        closed: contour.closed,
    }
}

impl Command for SmoothPath {
    type Params = SmoothPathParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.smooth_path";
    const TITLE: &'static str = "Smooth Path";
    const DESCRIPTION: &'static str = "Make the stretches of paths of a drawing smooth that a line drawn along them goes over: fewer anchors, softer corners. Returns those it changed.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let line = near(&p.points, p.reach)?;
        if p.error.is_nan() || p.error <= 0.0 {
            return Err(fail("how far it may be is more than nothing"));
        }
        let mut paths = Vec::new();
        for path in paths_of(tx.stage(), &p.objects)? {
            let to = place::in_drawing(tx.stage(), &path);
            if to.determinant().abs() < 1e-12 {
                continue;
            }
            let view = tx.stage().require_prim(&path)?;
            let mut outline = shape::outline(&view).unwrap_or_default();
            let mut touched = false;
            for contour in &mut outline.contours {
                let there = moved(contour, to);
                let is = |at: Point| beside(&line, at) <= p.reach;
                let mut of = stretches(&there, p.reach / 4.0, is);
                of.retain(|(from, to)| to - from > 1e-6);
                if of.is_empty() {
                    continue;
                }
                let new = smoothed(&there, &of, p.reach, p.error);
                *contour = moved(&new, to.inverse());
                touched = true;
            }
            if touched {
                write(tx, &path, outline.contours)?;
                paths.push(path);
            }
        }
        Ok(ArtOutput {
            paths: in_order(tx.stage(), paths),
        })
    }
}
