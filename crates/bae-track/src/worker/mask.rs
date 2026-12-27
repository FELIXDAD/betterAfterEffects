//! Track Mask (AE: Animation ▸ Track Mask, the Tracker panel's Method and
//! Track Selected Masks): the image inside each selected mask is laid over every
//! other frame by the transform the chosen method allows, and the mask path moves
//! with it. It is compared with the frame the mask was made on, not with the one
//! before: what each step is off by would add up, and what was hidden for a while
//! would be gone for good.

use super::*;
use crate::align::{Cells, Fit, Freedom, Picture, Piece, bounds, growth, point};
use crate::shrink::Area;
use bae_anim::glam::DMat3;
use bae_model::BezierPath;
use std::collections::VecDeque;

/// AE's two face-tracking Methods, after the others in its popup; BAE lists
/// them greyed (they need a face landmark model).
pub const FACE_METHODS: [&str; 2] = [
    "Face Tracking (Outline Only)",
    "Face Tracking (Detailed Features)",
];

/// The Tracker panel's Method for masks (AE's order; AE's two face-tracking
/// methods are not offered).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MaskMethod {
    Position,
    PositionRotation,
    #[default]
    PositionScaleRotation,
    PositionScaleRotationSkew,
    Perspective,
}

impl MaskMethod {
    pub const ALL: [(MaskMethod, &'static str); 5] = [
        (MaskMethod::Position, "Position"),
        (MaskMethod::PositionRotation, "Position & Rotation"),
        (
            MaskMethod::PositionScaleRotation,
            "Position, Scale & Rotation",
        ),
        (
            MaskMethod::PositionScaleRotationSkew,
            "Position, Scale, Rotation & Skew",
        ),
        (MaskMethod::Perspective, "Perspective"),
    ];

    fn freedom(self) -> Freedom {
        match self {
            MaskMethod::Position => Freedom::Move,
            MaskMethod::PositionRotation => Freedom::Turn,
            MaskMethod::PositionScaleRotation => Freedom::Scale,
            MaskMethod::PositionScaleRotationSkew => Freedom::Skew,
            MaskMethod::Perspective => Freedom::Perspective,
        }
    }
}

/// The `attr.set_many` edits that key the tracked mask paths.
pub fn keys(
    stage: &Stage,
    frames: &[(Time, Vec<(PrimPath, BezierPath)>)],
) -> Vec<serde_json::Value> {
    frames
        .iter()
        .flat_map(|(t, paths)| {
            paths.iter().map(move |(m, path)| {
                serde_json::json!({"path": m, "attr": "path", "time": query::to_key_time(stage, m, *t),
                       "value": Value::Bezier(path.clone().into())})
            })
        })
        .collect()
}

/// Adds a frame to those found, or puts it in the place of the one there was.
pub fn keep(
    frames: &mut Vec<(Time, Vec<(PrimPath, BezierPath)>)>,
    time: Time,
    paths: Vec<(PrimPath, BezierPath)>,
) {
    match frames.iter().rposition(|(t, _)| *t == time) {
        Some(i) => frames[i].1 = paths,
        None => frames.push((time, paths)),
    }
}

/// `path` moved by `warp`: its vertices, and its tangent handles as points.
fn moved(path: &BezierPath, warp: &DMat3) -> BezierPath {
    let mut out = path.clone();
    for (i, v) in path.vertices.iter().enumerate() {
        let v = DVec2::from(*v);
        let nv = point(warp, v);
        out.vertices[i] = nv.to_array();
        if let Some(t) = path.in_tangents.get(i) {
            out.in_tangents[i] = (point(warp, v + DVec2::from(*t)) - nv).to_array();
        }
        if let Some(t) = path.out_tangents.get(i) {
            out.out_tangents[i] = (point(warp, v + DVec2::from(*t)) - nv).to_array();
        }
    }
    out
}

/// Points along `path`, closed.
fn outline(path: &BezierPath) -> Vec<DVec2> {
    let n = path.vertices.len();
    let mut points = Vec::new();
    for i in 0..n {
        let next = (i + 1) % n;
        let [a, d] = [i, next].map(|i| DVec2::from(path.vertices[i]));
        let out = path.out_tangents.get(i).copied().unwrap_or_default();
        let back = path.in_tangents.get(next).copied().unwrap_or_default();
        points.push(a);
        if out == [0.0; 2] && back == [0.0; 2] {
            continue;
        }
        let (b, c) = (a + DVec2::from(out), d + DVec2::from(back));
        points.extend((1..8).map(|k| {
            let t = f64::from(k) / 8.0;
            let u = 1.0 - t;
            a * (u * u * u) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * (t * t * t)
        }));
    }
    points
}

/// What a mask is compared with.
struct Anchor {
    piece: Piece,
    /// From where the mask began to where it was in this picture.
    began: DMat3,
}

/// A mask underway.
struct Followed {
    path: BezierPath,
    outline: Vec<DVec2>,
    freedom: Freedom,
    first: Anchor,
    /// A later picture, where it no longer looks as it did in the first.
    later: Option<Anchor>,
    /// The picture it was last seen in.
    last: Picture,
    /// The share of its tiles that fit there, and lately, since it is compared with what it
    /// is now.
    share: f64,
    usual: Option<f64>,
    /// Frames in a row in which it moved as one with what little of it is recognized.
    calm: u32,
    /// Frames since it was first compared with the later picture.
    since: u32,
    /// From where it began to where it is.
    moved: DMat3,
    /// How far its middle goes in a frame, and went in the last ones.
    velocity: DVec2,
    way: VecDeque<DVec2>,
    /// Frames since it was last seen.
    lost: u32,
}

/// Where a mask is in a frame.
struct Place {
    moved: DMat3,
    /// How alike it is to what it is compared with, 0 to 100; 0: it is not seen, and
    /// goes on as it went.
    sure: f64,
}

/// Less alike than this, or with fewer of its tiles in place, a mask is not recognized;
/// with fewer still where those are more alike.
const KNOWN: [[f64; 2]; 2] = [[0.75, 0.35], [0.82, 0.25]];
/// The same where it would have jumped: a plain place looks like many others.
const JUMPED: [[f64; 2]; 1] = [[0.88, 0.6]];
/// The same for all of it moving on as one from the frame before.
const WHOLE: [[f64; 2]; 1] = [[0.9, 0.75]];
/// The same for the picture it began in being good for it again.
const BACK: [[f64; 2]; 1] = [[0.85, CLEAR]];
/// After so many frames of that in a row nothing passes in front of it: it has changed.
const CALM: u32 = 6;
/// Below this it has changed: from then on it is compared with what it looks like now.
const CHANGED: f64 = 0.9;
/// With fewer of its tiles in place, something may be in front of it.
const CLEAR: f64 = 0.7;
/// How far off a mask is looked for at most, in pixels, when it was not seen for long.
const FAR: f64 = 200.0;

impl Followed {
    fn new(path: &BezierPath, freedom: Freedom, picture: Picture) -> Option<Self> {
        let outline = outline(path);
        let first = Anchor {
            piece: Piece::new(&picture, &outline, 0, freedom)?,
            began: DMat3::IDENTITY,
        };
        Some(Self {
            path: path.clone(),
            outline,
            freedom,
            first,
            later: None,
            last: picture,
            share: 1.0,
            usual: None,
            calm: 0,
            since: 0,
            moved: DMat3::IDENTITY,
            velocity: DVec2::ZERO,
            way: VecDeque::new(),
            lost: 0,
        })
    }

    fn middle(&self) -> DVec2 {
        let (lo, hi) = bounds(&self.outline);
        (lo + hi) * 0.5
    }

    fn outline_at(&self, moved: &DMat3) -> Vec<DVec2> {
        self.outline.iter().map(|p| point(moved, *p)).collect()
    }

    /// The longer side of what it takes up by `moved`.
    fn long(&self, moved: &DMat3) -> f64 {
        let (lo, hi) = bounds(&self.outline_at(moved));
        (hi - lo).max_element()
    }

    /// Where it should be in the next frame, and how far from there it may be.
    fn expected(&self) -> (DMat3, f64) {
        let mut way = self.velocity;
        if self.lost > 0 && !self.way.is_empty() {
            way = self.way.iter().sum::<DVec2>() / self.way.len() as f64;
        }
        let moved = DMat3::from_translation(way) * self.moved;
        let near = 0.25 * self.long(&moved) + 24.0;
        let far = near + 12.0 * f64::from(self.lost);
        (moved, far.min(FAR.max(near)))
    }

    /// How far from each other the two put its middle.
    fn apart(&self, a: &DMat3, b: &DMat3) -> f64 {
        point(a, self.middle()).distance(point(b, self.middle()))
    }

    /// Whether `fit` is the mask, which was expected at `expected`.
    fn is_it(&self, fit: &Fit, expected: &DMat3) -> bool {
        let lost = f64::from(self.lost);
        let far = self.apart(&fit.warp, expected);
        let jumped = far > 0.08 * self.long(expected) + 4.0 + 3.0 * lost;
        let grown = growth(&fit.warp, self.middle()) / growth(&self.moved, self.middle());
        let most = 1.0 / (0.85 - 0.02 * lost).max(0.3);
        let least: &[_] = if jumped { &JUMPED } else { &KNOWN };
        alike(fit, least) && (1.0 / most..most).contains(&grown)
    }

    /// What to compare it with from now on: it as `picture` shows it by `moved`, but for
    /// what is `without`.
    fn anchor(&self, picture: &Picture, moved: DMat3, without: Cells) -> Option<Anchor> {
        Some(Anchor {
            piece: Piece::new(picture, &self.outline_at(&moved), without, self.freedom)?,
            began: moved,
        })
    }

    /// Whether less and less of it fits: something comes in front of it. Where it changes,
    /// about as much of it fits from frame to frame.
    fn covered(&self, share: f64) -> bool {
        self.usual.is_some_and(|usual| share < usual - 0.15)
    }

    /// Looks for it in `picture`. With what did not move with it since the frame before,
    /// where that was looked at.
    fn find(
        &mut self,
        picture: &Picture,
        expected: DMat3,
        reach: f64,
    ) -> Option<(Fit, Option<Cells>)> {
        let now = self.later.as_ref().unwrap_or(&self.first);
        let look = |from: DMat3| {
            let fit = now.look(picture, from, None);
            fit.filter(|fit| self.is_it(fit, &expected))
        };
        let mut near = look(expected);
        let long = self.long(&expected);
        let before = (self.lost == 0).then(|| self.anchor(&self.last, self.moved, 0));
        if let Some(before) = before.flatten() {
            let slack = 0.01 * long + 1.0;
            let far = |a: &Fit, b: &DMat3| self.apart(&a.warp, b);
            let whole = |fit: &Fit| alike(fit, &WHOLE);
            // (What comes in front of it covers more of it from frame to frame.)
            let steady =
                self.share >= CLEAR || (self.calm >= CALM / 2 && !self.covered(self.share));
            let mut step = None;
            let mut since = None;
            if let Some(found) = &mut near {
                if found.share >= CLEAR && far(found, &expected) < 0.02 * long + 1.5 {
                    self.calm = 0;
                    return Some((*found, None));
                }
                // Little of it is as it was, or it went another way: is that how it moved
                // since the frame before?
                since = before.look(picture, found.warp, None);
                let same = |since: &Option<Fit>, found: &Fit| {
                    (since.as_ref()).is_some_and(|s| whole(s) && far(s, &found.warp) < slack)
                };
                if !same(&since, found) {
                    // It may have slipped to a place that looks much the same.
                    let moved = before.look(picture, expected, None);
                    let moved = moved.filter(|m| whole(m) && far(m, &found.warp) >= slack);
                    if let Some(moved) = moved {
                        let good = |fit: &Fit| fit.alike * fit.share;
                        let again = look(moved.warp).filter(|fit| {
                            far(fit, &moved.warp) < far(found, &moved.warp)
                                && good(fit) > 0.8 * good(found)
                        });
                        if let Some(again) = again {
                            (*found, since) = (again, Some(moved));
                        } else if steady && far(&moved, &found.warp) > 3.0 * slack {
                            step = Some(moved);
                        }
                    }
                }
                let same = found.share < CLEAR && same(&since, found) && !self.covered(found.share);
                self.calm = if same { self.calm + 1 } else { 0 };
            } else if steady {
                step = [None, Some(reach)]
                    .into_iter()
                    .filter_map(|reach| before.look(picture, expected, reach))
                    .find(whole)
                    .filter(|fit| far(fit, &expected) < 0.04 * long + 3.0);
            }
            if let Some(fit) = step {
                self.later = self.anchor(&self.last, self.moved, fit.unfit);
                (self.calm, self.since, self.usual) = (0, 0, None);
                let alike = 0.9 * fit.alike;
                return Some((Fit { alike, ..fit }, None));
            }
            if let Some(near) = near {
                return Some((near, since.map(|fit| fit.unfit)));
            }
        }
        // It jumped, or it comes back from behind something.
        let now = self.later.as_ref().unwrap_or(&self.first);
        let others = [Some(now), self.later.as_ref().map(|_| &self.first)];
        let others = others.into_iter().flatten();
        let others = others.filter_map(|a| a.look(picture, expected, Some(reach)));
        near.into_iter()
            .chain(others.filter(|fit| self.is_it(fit, &expected)))
            .max_by(|a, b| (a.alike * a.share).total_cmp(&(b.alike * b.share)))
            .map(|fit| (fit, None))
    }

    /// It as it began, where `picture` shows it so again where `fit` says it is.
    fn back(&self, picture: &Picture, fit: &Fit) -> Option<Fit> {
        let first = self.first.look(picture, fit.warp, None)?;
        let near = self.apart(&first.warp, &fit.warp) < 0.04 * self.long(&fit.warp) + 3.0;
        (near && alike(&first, &BACK)).then_some(first)
    }

    /// Where it is in the next frame, by what `picture` shows around where it should be.
    fn follow(&mut self, picture: Option<Picture>) -> Place {
        let (expected, reach) = self.expected();
        let seen = picture.and_then(|picture| {
            let (fit, apart) = self.find(&picture, expected, reach)?;
            Some((fit, apart, picture))
        });
        let Some((mut fit, apart, picture)) = seen else {
            self.moved = expected;
            self.calm = 0;
            self.lost += 1;
            return Place {
                moved: expected,
                sure: 0.0,
            };
        };
        self.since += 1;
        if self.later.is_some()
            && self.since.is_multiple_of(4)
            && let Some(first) = self.back(&picture, &fit)
        {
            fit = first;
            self.later = None;
            (self.calm, self.usual) = (0, None);
        } else if (fit.alike < CHANGED && fit.share > CLEAR) || self.calm >= CALM {
            // What does not move with it does not become a part of it.
            let apart = apart.or_else(|| {
                let before = self.anchor(&self.last, self.moved, 0)?;
                Some(before.look(&picture, fit.warp, None)?.unfit)
            });
            if let Some(anchor) = self.anchor(&picture, fit.warp, apart.unwrap_or(0)) {
                self.later = Some(anchor);
            }
            (self.calm, self.since, self.usual) = (0, 0, None);
        }
        let middle = self.middle();
        let way = point(&fit.warp, middle) - point(&self.moved, middle);
        let faster = way / f64::from(1 + self.lost) - self.velocity;
        // One jump does not make it fast.
        self.velocity += faster.clamp_length_max(0.08 * self.long(&fit.warp) + 4.0);
        self.way.push_back(self.velocity);
        if self.way.len() > 8 {
            self.way.pop_front();
        }
        self.moved = fit.warp;
        self.lost = 0;
        let usual = self.usual.unwrap_or(fit.share);
        self.usual = Some(usual + 0.25 * (fit.share - usual));
        (self.last, self.share) = (picture, fit.share);
        Place {
            moved: fit.warp,
            sure: 100.0 * fit.alike.min(1.0) * (fit.share / CLEAR).min(1.0),
        }
    }
}

impl Anchor {
    /// Lays it over `picture`, from `expected` on or, with `reach`, from the likeliest
    /// place within it.
    fn look(&self, picture: &Picture, expected: DMat3, reach: Option<f64>) -> Option<Fit> {
        let mut guess = expected * self.began.inverse();
        if let Some(reach) = reach {
            guess = self.piece.find(picture, guess, reach);
        }
        let mut fit = self.piece.align(picture, guess)?;
        fit.warp *= self.began;
        Some(fit)
    }
}

/// Whether it is as much alike, with as much of it in place, as one of `least` asks for.
fn alike(fit: &Fit, least: &[[f64; 2]]) -> bool {
    let enough = |[alike, share]: &[f64; 2]| fit.alike > *alike && fit.share > *share;
    least.iter().any(enough)
}

impl Analysis<'_> {
    /// The brightness of `image` around where `outline` is by `moved`, `reach` pixels
    /// farther; `None` where that is outside the picture.
    fn around(
        &self,
        image: &Image,
        outline: &[DVec2],
        moved: DMat3,
        reach: f64,
    ) -> Result<Option<Picture>, String> {
        let there: Vec<_> = outline.iter().map(|p| point(&moved, *p)).collect();
        let ((lo, hi), (from, to)) = (bounds(&there), bounds(outline));
        let factor = crate::align::pixel(to - from, growth(&moved, (from + to) * 0.5));
        let size = [image.texture().width(), image.texture().height()].map(|n| n / factor);
        let wide = f64::from(factor);
        let last = DVec2::new(f64::from(size[0]), f64::from(size[1]));
        let lo = ((lo - image.origin - reach) / wide).floor();
        let hi = ((hi - image.origin + reach) / wide).ceil();
        let (lo, hi) = (lo.clamp(DVec2::ZERO, last), hi.clamp(DVec2::ZERO, last));
        let [corner, size] = [lo, hi - lo].map(|v| v.as_uvec2());
        if size.min_element() < 2 {
            return Ok(None);
        }
        let area = Area {
            corner: (corner * factor).to_array(),
            size: size.to_array(),
            factor,
            field: image.field,
        };
        let light = (self.gpu.shrink).read(&self.gpu.gpu, image.texture(), area)?;
        let corner = image.origin + lo * wide;
        let size = size.to_array().map(|n| n as usize);
        Ok(Picture::new(corner, wide, size, light))
    }

    /// Follows `masks` (path at the start frame each) from the start frame in
    /// the analysis direction; `emit` gets every frame's paths, the start's
    /// first, and how sure they are. A frame it was not seen in comes again when
    /// it was found behind it.
    pub fn track_masks(
        &self,
        masks: &[(PrimPath, BezierPath)],
        method: MaskMethod,
        picture: &mut impl FnMut(Time) -> Result<Image, String>,
        mut emit: impl FnMut(Time, Vec<(PrimPath, BezierPath)>, f64) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut t = self.start;
        let shown = |t: Time| t >= self.lo && t < self.hi;
        if !shown(t) || !shown(t + self.stride) {
            return Err("No frame in this direction".into());
        }
        let image = picture(t)?;
        let mut followed = Vec::new();
        for (_, path) in masks {
            let around = self.around(&image, &outline(path), DMat3::IDENTITY, 8.0)?;
            let mask = around.and_then(|p| Followed::new(path, method.freedom(), p));
            followed.push(mask.ok_or("The mask is outside the picture")?);
        }
        drop(image);
        emit(t, masks.to_vec(), 100.)?;
        // The frames since all masks were last seen, and where they were taken to be.
        let mut unsure: Vec<(Time, Vec<Place>)> = Vec::new();
        let mut last: Vec<DMat3> = followed.iter().map(|m| m.moved).collect();
        let paths = |followed: &[Followed], places: &[DMat3]| {
            let of = masks.iter().zip(followed).zip(places);
            of.map(|(((name, _), mask), place)| (name.clone(), moved(&mask.path, place)))
                .collect::<Vec<_>>()
        };
        while !self.stop.load(Ordering::Relaxed) {
            let next = t + self.stride;
            if !shown(next) {
                break;
            }
            let image = picture(next)?;
            let mut places = Vec::new();
            for mask in &mut followed {
                let (expected, reach) = mask.expected();
                let around = self.around(&image, &mask.outline, expected, reach)?;
                places.push(mask.follow(around));
            }
            let sure = places.iter().map(|p| p.sure).fold(100.0, f64::min);
            let now: Vec<DMat3> = places.iter().map(|p| p.moved).collect();
            if sure > 0.0 {
                // Between where it was seen before and where it is now.
                let count = unsure.len() + 1;
                for (i, (time, places)) in unsure.drain(..).enumerate() {
                    let part = (i + 1) as f64 / count as f64;
                    let between =
                        |((place, from), to): ((&Place, &DMat3), &DMat3)| match place.sure > 0.0 {
                            true => place.moved,
                            false => *from * (1.0 - part) + *to * part,
                        };
                    let places: Vec<DMat3> =
                        places.iter().zip(&last).zip(&now).map(between).collect();
                    emit(time, paths(&followed, &places), 0.0)?;
                }
                last.clone_from(&now);
            } else {
                unsure.push((next, places));
            }
            emit(next, paths(&followed, &now), sure)?;
            t = next;
            if self.single {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
