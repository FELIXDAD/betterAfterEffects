//! The line on a clip that says how fast it goes (Time Remapping): dragged up a part of it goes
//! faster, down slower; the pen or Ctrl makes a point where the speed changes, the halves of which
//! are pulled apart for a change by and by. How high which speed is, and what the handles look
//! like, was not measured.

use std::collections::HashSet;
use std::time::Instant;

use bae_edit::Timeline;
use bae_edit::query::{self, Clip, TrackKind};
use bae_edit::ramp::{Point, Ramp, SPEEDS};
use bae_model::{PrimPath, Stage, Time};
use bae_ui::Invocation;
use bae_ui::theme::color as colors;
use egui::{Color32, Modifiers, Painter, Pos2, Rangef, Rect, Shape, Stroke, pos2, vec2};
use serde_json::json;

use super::scale::{Rows, Scale};
use crate::habits::Hold;
use crate::session::EditSession;

/// From the upper and the lower edge of a clip to the fastest and the slowest.
const TOP: f32 = 27.0;
const BELOW: f32 = 8.0;
/// Lower tracks have none.
const LEAST: f32 = 56.0;
/// How far beside the line it is taken.
const NEAR: f32 = 5.0;
/// A half of a point: how wide and high it is, and where, from the upper edge on.
const HANDLE: egui::Vec2 = vec2(5.0, 9.0);
const HANDLE_TOP: f32 = 15.0;
/// With Ctrl it goes so slowly.
const FINE: f32 = 0.15;

const INK: Color32 = Color32::from_rgb(0xb0, 0xb0, 0xb0);

/// What the session knows of these lines.
#[derive(Clone, Debug, Default)]
pub(crate) struct Speeds {
    /// The clips that show theirs instead of how opaque they are.
    pub shown: HashSet<PrimPath>,
    /// The point that is selected.
    pub point: Option<(PrimPath, usize)>,
    /// How it is while it is dragged, until the project has it: a change of it is behind that.
    now: Option<(PrimPath, Ramp, Option<(u64, Instant)>)>,
}

impl Speeds {
    /// What was let go is there, or was refused: `over` says so.
    pub fn sync(&mut self, over: impl Fn((u64, Instant)) -> bool) {
        let sent = self.now.as_ref().and_then(|n| n.2);
        if sent.is_some_and(over) {
            self.now = None;
        }
    }

    pub fn drop_now(&mut self) {
        self.now = None;
    }

    pub fn sent(&mut self, revision: u64) {
        if let Some(now) = &mut self.now {
            now.2 = Some((revision, Instant::now()));
        }
    }
}

/// How a clip goes now, and from where to where its source is. `None`: it has none, or its time
/// is remapped so that no line says it.
pub(crate) fn ramp_of(stage: &Stage, clip: &Clip) -> Option<(Ramp, (Time, Time))> {
    if clip.place.reverse || clip.hold.is_some() || clip.remapped != clip.course.is_some() {
        return None;
    }
    let reach = query::source(stage, clip.source.as_ref()?)?.reach()?;
    let ramp = match &clip.course {
        Some(course) => course.ramp()?,
        None => Ramp::even(1.0),
    };
    Some((ramp, reach))
}

/// What sets it.
pub(crate) fn set(clip: &Clip, ramp: &Ramp) -> Invocation {
    let by = clip.place.speed;
    let speeds: Vec<f64> = ramp.speeds.iter().map(|s| s * by).collect();
    let params = json!({"clip": clip.path, "speeds": speeds, "points": ramp.points});
    Invocation::with_params("clip.set_ramp", params)
}

/// Without the point that is selected.
pub(crate) fn without_point(stage: &Stage, session: &mut EditSession) -> Option<Invocation> {
    let (path, point) = session.speeds.point.take()?;
    let (_, clip) = session.timeline()?.clip(&path)?;
    let (mut ramp, _) = ramp_of(stage, clip)?;
    ramp.points.get(point)?;
    ramp.join(point);
    Some(set(clip, &ramp))
}

/// How far up of all there is a speed is: 100 % in the middle.
fn up_of(percent: f64) -> f32 {
    (percent / (percent + 100.0)) as f32
}

fn percent_of(up: f32) -> f64 {
    let up = f64::from(up.clamp(0.001, 0.999));
    (100.0 * up / (1.0 - up)).clamp(SPEEDS.0, SPEEDS.1)
}

/// The line of a clip as it is drawn.
struct Lies<'t> {
    clip: &'t Clip,
    ramp: Ramp,
    reach: (Time, Time),
    rect: Rect,
}

impl<'t> Lies<'t> {
    fn of(stage: &Stage, session: &EditSession, clip: &'t Clip, rect: Rect) -> Option<Self> {
        if rect.height() < LEAST || !session.speeds.shown.contains(&clip.path) {
            return None;
        }
        let (own, reach) = ramp_of(stage, clip)?;
        let now = session.speeds.now.as_ref();
        let now = now.filter(|n| n.0 == clip.path).map(|n| n.1.clone());
        Some(Lies {
            clip,
            ramp: now.unwrap_or(own),
            reach,
            rect,
        })
    }

    fn high(&self) -> Rangef {
        Rangef::new(self.rect.top() + TOP, self.rect.bottom() - BELOW)
    }

    /// Where a part of the line is.
    fn y(&self, part: usize) -> f32 {
        let up = up_of(self.ramp.speeds[part] * self.clip.place.speed);
        egui::lerp(self.high(), 1.0 - up)
    }

    /// Where a time of the source is, as the clip is laid now.
    fn x(&self, scale: &Scale, source: Time) -> f32 {
        let own = match &self.clip.course {
            Some(course) => course.own_at(source),
            None => source,
        };
        scale.x(self.clip.place.time_of(own))
    }

    fn across(&self, scale: &Scale) -> Rangef {
        let place = &self.clip.place;
        Rangef::new(scale.x(place.start()), scale.x(place.end()))
    }

    /// The left and the right half of a point.
    fn halves(&self, scale: &Scale, point: &Point) -> [Rect; 2] {
        let top = self.rect.top() + HANDLE_TOP;
        let (a, b) = (self.x(scale, point.from), self.x(scale, point.to));
        [
            Rect::from_min_size(pos2(a - HANDLE.x, top), HANDLE),
            Rect::from_min_size(pos2(b, top), HANDLE),
        ]
    }

    fn draw(&self, p: &Painter, scale: &Scale, selected: Option<usize>) {
        let across = self.across(scale);
        if across.span() < 2.0 {
            return;
        }
        let p = p.with_clip_rect(p.clip_rect().intersect(self.rect.with_min_x(across.min)));
        let p = p.with_clip_rect(p.clip_rect().intersect(self.rect.with_max_x(across.max)));
        // As fast as it was shot.
        let usual = egui::lerp(self.high(), 0.5);
        let thin = Stroke::new(1.0, INK.gamma_multiply(0.35));
        p.extend(Shape::dashed_line(
            &[pos2(across.min, usual), pos2(across.max, usual)],
            thin,
            2.0,
            4.0,
        ));
        let line = Stroke::new(1.0, INK);
        let mut at = pos2(across.min, self.y(0));
        for (i, point) in self.ramp.points.iter().enumerate() {
            let (a, b) = (self.x(scale, point.from), self.x(scale, point.to));
            let (before, after) = (self.y(i), self.y(i + 1));
            p.line_segment([at, pos2(a, before)], line);
            p.line_segment([pos2(a, before), pos2(b, after)], line);
            at = pos2(b, after);
            let ink = match selected == Some(i) {
                true => colors::ACCENT,
                false => INK,
            };
            let halves = self.halves(scale, point);
            let between = Rect::from_min_max(halves[0].right_top(), halves[1].left_bottom());
            p.rect_filled(between, 0.0, ink.gamma_multiply(0.4));
            for (half, way) in halves.into_iter().zip([-1.0, 1.0]) {
                // A flag whose pole is where the change begins, or ends.
                let pole = if way < 0.0 { half.right() } else { half.left() };
                let points = [
                    (0.0, 0.0),
                    (way * HANDLE.x, 0.0),
                    (way * HANDLE.x, HANDLE.y * 0.6),
                    (0.0, HANDLE.y),
                ];
                let points = points.map(|(x, y)| pos2(pole + x, half.top() + y)).to_vec();
                let edge = Stroke::new(1.0, Color32::from_gray(20));
                p.add(Shape::convex_polygon(points, ink, edge));
            }
        }
        p.line_segment([at, pos2(across.max, at.y)], line);
    }
}

/// All that are seen.
pub(super) fn draw(
    p: &Painter,
    (stage, session): (&Stage, &EditSession),
    t: &Timeline,
    (scale, rows): (&Scale, &Rows),
) {
    if session.speeds.shown.is_empty() {
        return;
    }
    for row in rows.seen() {
        let Some(track) = t.tracks.get(row.track) else {
            continue;
        };
        let p = p.with_clip_rect(rows.around(row).intersect(p.clip_rect()));
        let seen = |c: &&Clip| c.place.end() > scale.from && c.place.start() < scale.until();
        for clip in track.clips().iter().filter(seen) {
            if let Some(lies) = Lies::of(stage, session, clip, row.rect) {
                let point = session.speeds.point.as_ref();
                let point = point.filter(|(c, _)| *c == clip.path).map(|p| p.1);
                lies.draw(&p, scale, point);
            }
        }
    }
}

/// A part of the line, or a half of a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Line(usize),
    Left(usize),
    Right(usize),
}

/// What of a line is under the pointer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct On {
    pub clip: PrimPath,
    pub part: Part,
    /// The time of the source there.
    pub source: Time,
    ramp: Ramp,
    reach: (Time, Time),
    /// Where all of it is.
    high: Rangef,
}

pub(super) fn at(
    (stage, session): (&Stage, &EditSession),
    t: &Timeline,
    (scale, rows): (&Scale, &Rows),
    at: Pos2,
) -> Option<On> {
    if session.speeds.shown.is_empty() {
        return None;
    }
    let row = rows.at(at.y)?;
    let track = &t.tracks[row.track];
    if track.info.kind != TrackKind::Video || track.info.locked {
        return None;
    }
    let time = scale.time(at.x);
    let clip = track.clips().iter().find(|c| c.place.contains(time))?;
    let lies = Lies::of(stage, session, clip, row.rect)?;
    let points = lies.ramp.points.iter().enumerate();
    let half = points.rev().find_map(|(i, point)| {
        let [left, right] = lies.halves(scale, point);
        let near = |r: Rect| r.expand2(vec2(1.0, 3.0)).contains(at);
        match (near(left), near(right)) {
            (true, _) => Some(Part::Left(i)),
            (_, true) => Some(Part::Right(i)),
            _ => None,
        }
    });
    let source = clip.source_at(time);
    let part = half.or_else(|| {
        let part = lies.ramp.part_at(source);
        ((lies.y(part) - at.y).abs() <= NEAR).then_some(Part::Line(part))
    })?;
    Some(On {
        clip: clip.path.clone(),
        part,
        source,
        high: lies.high(),
        reach: lies.reach,
        ramp: lies.ramp,
    })
}

impl On {
    /// A point right there; which one, and what makes it.
    pub fn split(&self, clip: &Clip) -> Option<(usize, Invocation)> {
        let mut ramp = self.ramp.clone();
        let point = ramp.split(self.source)?;
        Some((point, set(clip, &ramp)))
    }
}

/// A line or a half of a point that is held.
#[derive(Clone, Debug)]
pub(crate) struct Bend {
    pub on: On,
    start: Pos2,
    last: f32,
    by: f32,
    /// How it is now, and what is said of it; nothing before it moved.
    pub now: Option<(Ramp, String)>,
}

impl Bend {
    pub fn new(on: On, at: Pos2) -> Self {
        Bend {
            on,
            start: at,
            last: at.y,
            by: 0.0,
            now: None,
        }
    }

    pub fn moved(&self, now: Pos2) -> bool {
        self.now.is_some() || (now - self.start).length() >= 1.5
    }

    /// With Shift in steps of five percent, with Ctrl slowly; a point with Alt as a whole.
    pub fn to(
        &mut self,
        session: &mut EditSession,
        t: &Timeline,
        scale: &Scale,
        now: Pos2,
        keys: Modifiers,
    ) {
        let on = &self.on;
        let Some((_, clip)) = t.clip(&on.clip) else {
            return;
        };
        let fine = if Hold::Command.on(keys) { FINE } else { 1.0 };
        self.by += (now.y - self.last) * fine;
        self.last = now.y;
        let mut ramp = on.ramp.clone();
        let speed = clip.place.speed;
        let said = |percent: f64| format!("{}%", (percent * 10.0).round() / 10.0);
        let text = match on.part {
            Part::Line(i) => {
                let up = up_of(ramp.speeds[i] * speed) - self.by / on.high.span().max(1.0);
                let step = if Hold::Shift.on(keys) { 5.0 } else { 1.0 };
                let percent = percent_of(up) / step;
                let percent = (percent.round() * step).max(SPEEDS.0);
                ramp.speeds[i] = percent / speed;
                said(percent)
            }
            Part::Left(i) | Part::Right(i) => {
                let source = clip.source_at(scale.time(now.x));
                let (least, most) = ramp.room(i, on.reach);
                let source = source.clamp(least, most);
                let point = &mut ramp.points[i];
                match on.part {
                    _ if Hold::Alt.on(keys) => {
                        let long = point.to - point.from;
                        let from = (source - Time(long.0 / 2)).clamp(least, most - long);
                        (point.from, point.to) = (from, from + long);
                    }
                    Part::Left(_) => point.from = source.min(point.to),
                    _ => point.to = source.max(point.from),
                }
                let ends = [i, i + 1].map(|i| said(ramp.speeds[i] * speed));
                format!("{} → {}", ends[0], ends[1])
            }
        };
        session.speeds.now = Some((on.clip.clone(), ramp.clone(), None));
        self.now = Some((ramp, text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hundred_percent_is_in_the_middle() {
        assert_eq!(up_of(100.0), 0.5);
        for percent in [1.0, 25.0, 50.0, 100.0, 400.0, 5_000.0] {
            let again = percent_of(up_of(percent));
            assert!(
                (again - percent).abs() < percent * 0.02,
                "{percent} {again}"
            );
        }
        assert!(up_of(50.0) < up_of(100.0) && up_of(100.0) < up_of(200.0));
    }
}
