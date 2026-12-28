//! Time Remapping as an editor sees it: how fast a clip goes, and where in its source that
//! changes, at once or by and by. The project has it as After Effects does (`time:remap`): which
//! time of the source shows at which of the clip's own.
//!
//! [`Ramp`] is what the user sets, [`Course`] where that brings the source at every moment.

use std::collections::BTreeMap;

use bae_model::{
    AttrSpec, Command, CommandError, Ease, Interpolation, Keyframe, Op, PrimPath, Time,
    Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::attributes::unlocked;
use crate::commands::{edit_with, sequence_with};
use crate::draft::{Refused, refuse};
use crate::place::{Place, nearest_frame};
use crate::query::{self, TrackKind};

const ENABLED: &str = "time:remap_enabled";
const REMAP: &str = "time:remap";

/// The slowest and the fastest it can be told to go, in percent.
pub const SPEEDS: (f64, f64) = (1.0, 10_000.0);

/// Where the speed changes: from one time of the source to another evenly, or at once where both
/// are the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Point {
    pub from: Time,
    pub to: Time,
}

/// How fast it goes before, between and behind the points: one more than there are of them.
/// 1: a second of the source in a second of the clip's own time.
#[derive(Clone, Debug, PartialEq)]
pub struct Ramp {
    pub speeds: Vec<f64>,
    pub points: Vec<Point>,
}

/// A part of the way: `long` of the clip's time, `far` of the source's, at the speed `from`,
/// `to` at its end, evenly changing. (Times in flicks.)
#[derive(Clone, Copy, Debug, PartialEq)]
struct Leg {
    own: f64,
    source: f64,
    long: f64,
    far: f64,
    from: f64,
    to: f64,
    /// It is a point's, also where both speeds are the same.
    bends: bool,
}

/// Which time of the source shows when.
#[derive(Clone, Debug, PartialEq)]
pub struct Course(Vec<Leg>);

impl Leg {
    fn gains(&self) -> f64 {
        (self.to - self.from) / self.long.max(1.0)
    }

    /// How far the source is `own` after the beginning.
    fn went(&self, own: f64) -> f64 {
        self.from * own + self.gains() * own * own / 2.0
    }

    /// The other way round.
    fn took(&self, source: f64) -> f64 {
        let root = self.from * self.from + 2.0 * self.gains() * source;
        let sum = self.from + root.max(0.0).sqrt();
        if sum > 0.0 { 2.0 * source / sum } else { 0.0 }
    }

    fn ends(&self) -> (f64, f64) {
        (self.own + self.long, self.source + self.far)
    }
}

fn time(flicks: f64) -> Time {
    Time(flicks.round() as i64)
}

impl Course {
    /// What keyframes of `time:remap` say. Between two that do not go evenly from one speed to
    /// another, as those of After Effects need not, it is taken as one speed.
    pub fn read(spec: &AttrSpec) -> Option<Self> {
        let keys = spec.keyframes.iter().map(|(t, k)| {
            let source = match k.value {
                Value::Time(source) => source,
                // (Seconds, where another program's timeline was read.)
                Value::Float(source) => Time::from_seconds(source),
                _ => return None,
            };
            Some((t.0 as f64, source.0 as f64, k))
        });
        let keys: Vec<_> = keys.collect::<Option<_>>()?;
        let legs = keys.windows(2).map(|two| {
            let ((own, source, a), (end, last, b)) = (two[0], two[1]);
            let long = end - own;
            let even = (last - source) / long;
            let speed = |of: &[Ease]| of.first().map_or(0.0, |e| e.speed);
            let bends =
                a.interp_out == Interpolation::Bezier || b.interp_in == Interpolation::Bezier;
            let (from, to) = (speed(&a.ease_out), speed(&b.ease_in));
            // (A tenth of a millisecond is nothing to be seen.)
            let near = ((from + to) / 2.0 * long - (last - source)).abs() < 70_560.0;
            let bends = bends && near;
            let (from, to) = match bends {
                _ if a.interp_out == Interpolation::Hold => (0.0, 0.0),
                true => (from, to),
                false => (even, even),
            };
            Leg {
                own,
                source,
                long,
                far: last - source,
                from,
                to,
                bends,
            }
        });
        let legs: Vec<Leg> = legs.collect();
        (!legs.is_empty()).then_some(Course(legs))
    }

    /// The time of the source at `own` of the clip; before the first and behind the last keyframe
    /// it stands still.
    pub fn source_at(&self, own: Time) -> Time {
        let own = own.0 as f64;
        let first = &self.0[0];
        if own <= first.own {
            return time(first.source);
        }
        let leg = self.0.iter().rev().find(|l| l.own <= own).unwrap_or(first);
        time(leg.source + leg.went((own - leg.own).min(leg.long)))
    }

    /// When a time of the source shows; one there is not, as if it went on as it does there.
    pub fn own_at(&self, source: Time) -> Time {
        let source = source.0 as f64;
        let first = &self.0[0];
        let leg = self.0.iter().rev().find(|l| l.source <= source);
        let leg = leg.unwrap_or(first);
        let (end, last) = leg.ends();
        time(if source < leg.source {
            leg.own - (leg.source - source) / leg.from.max(1e-6)
        } else if source > last {
            end + (source - last) / leg.to.max(1e-6)
        } else {
            leg.own + leg.took(source - leg.source)
        })
    }

    /// How fast it goes at `own` of the clip.
    pub fn speed_at(&self, own: Time) -> f64 {
        let own = own.0 as f64;
        let first = &self.0[0];
        let leg = self.0.iter().rev().find(|l| l.own <= own).unwrap_or(first);
        leg.from + leg.gains() * (own - leg.own).clamp(0.0, leg.long)
    }

    /// From when to when of the clip there is something of the source.
    pub fn reach(&self) -> (Time, Time) {
        let last = self.0.last().expect("there is one").ends();
        (time(self.0[0].own), time(last.0))
    }

    #[must_use]
    fn later(mut self, by: f64) -> Self {
        self.0.iter_mut().for_each(|l| l.own += by);
        self
    }

    /// What the user set. `None`: it was not set so.
    pub fn ramp(&self) -> Option<Ramp> {
        let mut out = Ramp {
            speeds: Vec::new(),
            points: Vec::new(),
        };
        // The speed the last part ended with, unless that one was even.
        let mut open = None;
        for leg in &self.0 {
            if !(leg.from > 0.0 && leg.to > 0.0) {
                return None;
            }
            let at = time(leg.source);
            if !leg.bends {
                if open.take().is_none() && !out.speeds.is_empty() {
                    out.points.push(Point { from: at, to: at });
                }
                out.speeds.push(leg.from);
                continue;
            }
            if let Some(speed) = open.replace(leg.to) {
                out.speeds.push(speed);
            } else if out.speeds.is_empty() {
                out.speeds.push(leg.from);
            }
            let to = time(leg.ends().1);
            out.points.push(Point { from: at, to });
        }
        out.speeds.extend(open);
        (out.speeds.len() == out.points.len() + 1).then_some(out)
    }

    /// The keyframes of `time:remap` for it.
    fn keys(&self) -> BTreeMap<Time, Keyframe> {
        let mut out: BTreeMap<Time, Keyframe> = BTreeMap::new();
        let ease = |speed: f64| {
            vec![Ease {
                speed,
                influence: Ease::DEFAULT_INFLUENCE,
            }]
        };
        let new = |source: f64| Keyframe::linear(Value::Time(time(source)));
        for leg in &self.0 {
            let (end, last) = leg.ends();
            let bends = leg.bends;
            let first = out.entry(time(leg.own));
            let first = first.or_insert_with(|| new(leg.source));
            if bends {
                first.interp_out = Interpolation::Bezier;
                first.ease_out = ease(leg.from);
            }
            let mut key = new(last);
            if bends {
                key.interp_in = Interpolation::Bezier;
                key.ease_in = ease(leg.to);
            }
            out.insert(time(end), key);
        }
        out
    }
}

impl Ramp {
    /// All of it at one speed.
    pub fn even(speed: f64) -> Self {
        Ramp {
            speeds: vec![speed],
            points: Vec::new(),
        }
    }

    /// Whether it can be: the points one after another within `reach`, all speeds more than
    /// nothing.
    fn check(&self, reach: (Time, Time)) -> Result<(), Refused> {
        let mut before = reach.0;
        for p in &self.points {
            if !(before <= p.from && p.from <= p.to && p.to <= reach.1) {
                return refuse("the points are not one after another in the source");
            }
            before = p.to;
        }
        if self.speeds.len() != self.points.len() + 1 {
            return refuse("there has to be one speed more than there are points");
        }
        if !self.speeds.iter().all(|s| s.is_finite() && *s > 0.0) {
            return refuse("the speed has to be more than 0");
        }
        Ok(())
    }

    /// The way through a source that goes from `reach.0` to `reach.1`.
    fn course(&self, reach: (Time, Time)) -> Course {
        let mut legs: Vec<Leg> = Vec::new();
        let (mut own, mut source) = (0.0, reach.0.0 as f64);
        let mut go = |to: Time, from: f64, until: f64, bends: bool| {
            let far = to.0 as f64 - source;
            if far <= 0.0 {
                return;
            }
            let long = 2.0 * far / (from + until);
            legs.push(Leg {
                own,
                source,
                long,
                far,
                from,
                to: until,
                bends,
            });
            own += long;
            source += far;
        };
        for (i, p) in self.points.iter().enumerate() {
            let (before, after) = (self.speeds[i], self.speeds[i + 1]);
            go(p.from, before, before, false);
            go(p.to, before, after, true);
        }
        let last = self.speeds[self.points.len()];
        go(reach.1, last, last, false);
        Course(legs)
    }

    /// The part of even speed `source` is in, or is nearest to.
    pub fn part_at(&self, source: Time) -> usize {
        let middle = |p: &Point| Time((p.from.0 + p.to.0) / 2);
        self.points.iter().filter(|p| middle(p) <= source).count()
    }

    /// The speed may change at `source` too, which it does not yet. Which point that is; `None`:
    /// there is one, or it changes there already.
    pub fn split(&mut self, source: Time) -> Option<usize> {
        if self
            .points
            .iter()
            .any(|p| (p.from..=p.to).contains(&source))
        {
            return None;
        }
        let i = self.part_at(source);
        let at = Point {
            from: source,
            to: source,
        };
        self.points.insert(i, at);
        self.speeds.insert(i, self.speeds[i]);
        Some(i)
    }

    /// Without a point: what is behind it goes as what is before it.
    pub fn join(&mut self, point: usize) {
        if point < self.points.len() {
            self.points.remove(point);
            self.speeds.remove(point + 1);
        }
    }

    /// How far a point can go to either side.
    pub fn room(&self, point: usize, reach: (Time, Time)) -> (Time, Time) {
        let before = point.checked_sub(1).and_then(|i| self.points.get(i));
        let after = self.points.get(point + 1);
        (
            before.map_or(reach.0, |p| p.to),
            after.map_or(reach.1, |p| p.from),
        )
    }
}

pub struct SetRamp;

#[derive(Deserialize, JsonSchema)]
pub struct RampParams {
    /// A picture on a video track; its sound stays as it is.
    pub clip: PrimPath,
    /// Percent, before, between and behind the points.
    pub speeds: Vec<f64>,
    /// Where they change, in the time of the source. None: it has one speed.
    #[serde(default)]
    pub points: Vec<Point>,
    /// What follows moves along; otherwise a clip that gets longer ends where the next one
    /// begins.
    #[serde(default)]
    pub ripple: bool,
    #[serde(default = "yes")]
    pub sync_lock: bool,
    /// The markers of the sequence go along (Ripple Sequence Markers).
    #[serde(default = "yes")]
    pub markers: bool,
}

fn yes() -> bool {
    true
}

impl Command for SetRamp {
    type Params = RampParams;
    type Output = ();
    const ID: &'static str = "clip.set_ramp";
    const TITLE: &'static str = "Time Remapping";
    const DESCRIPTION: &'static str = "Let the picture of a clip go at several speeds, changing at points of its source at once or by and by. It shows the same part of its source from the same start on, and gets shorter or longer.";

    fn run(&self, tx: &mut Transaction<'_>, p: RampParams) -> Result<(), CommandError> {
        let fail = |why: &str| CommandError::Failed(why.to_owned());
        let t = sequence_with(tx.stage(), &p.clip)?;
        let (track, clip) = t
            .clip(&p.clip)
            .ok_or_else(|| fail("there is no such clip"))?;
        let info = &t.tracks[track].info;
        unlocked(info)?;
        if info.kind != TrackKind::Video {
            return Err(fail("only pictures can change their speed on the way"));
        }
        if clip.place.reverse || clip.hold.is_some() {
            return Err(fail(
                "a clip that runs backwards or stands still cannot change its speed on the way yet",
            ));
        }
        let source = clip.source.as_ref();
        let source = source.and_then(|s| query::source(tx.stage(), s));
        let reach = source.and_then(|s| s.reach());
        let Some(reach) = reach.filter(|(first, last)| first < last) else {
            return Err(fail("a still has no speed"));
        };
        let (place, rate) = (clip.place, t.sequence.frame_rate);
        let ramp = Ramp {
            speeds: p.speeds.iter().map(|s| s / place.speed).collect(),
            points: p.points,
        };
        ramp.check(reach)?;
        // It begins with the same picture as before, and ends with the same.
        let ends = [place.start(), place.end()].map(|t| place.clip_time(t));
        let shown = match &clip.course {
            Some(course) => ends.map(|own| course.source_at(own)),
            None => ends,
        };
        let frame = rate.frame_duration();
        let until = |long: f64| {
            let end = nearest_frame(rate, place.start() + time(long));
            end.max(place.start() + frame)
        };
        let remap = match ramp.points.is_empty() {
            true => None,
            false => {
                let course = ramp.course(reach);
                let by = ends[0] - course.own_at(shown[0]);
                Some(course.later(by.0 as f64))
            }
        };
        let new = match &remap {
            Some(course) => {
                let own = course.own_at(shown[1]) - ends[0];
                place.until(until(own.0 as f64 * 100.0 / place.speed))
            }
            None => {
                let speed = ramp.speeds[0] * place.speed;
                let long = (shown[1] - shown[0]).0 as f64 * 100.0 / speed;
                Place {
                    anchor: place.start(),
                    anchor_source: shown[0],
                    head: Time::ZERO,
                    tail: until(long) - place.start(),
                    speed,
                    reverse: false,
                }
            }
        };
        edit_with(tx, &p.clip, p.markers, |draft| {
            draft.replace_place(&p.clip, new, p.ripple, p.sync_lock)
        })?;
        tx.ensure_spec(&p.clip)?;
        let on = Value::Bool(remap.is_some());
        let spec = remap.map(|course| AttrSpec {
            keyframes: course.keys(),
            ..AttrSpec::default()
        });
        tx.apply(Op::SetValue {
            path: p.clip.clone(),
            attr: ENABLED.to_owned(),
            value: Some(on),
        })?;
        tx.apply(Op::SetAttr {
            path: p.clip,
            attr: REMAP.to_owned(),
            spec,
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: f64) -> Time {
        Time::from_seconds(n)
    }

    fn near(a: Time, b: f64) -> bool {
        (a.as_seconds() - b).abs() < 1e-6
    }

    /// Four seconds as they are, two in which it gets four times as fast, the rest so.
    fn ramp() -> (Ramp, (Time, Time)) {
        let point = Point {
            from: s(4.0),
            to: s(9.0),
        };
        let ramp = Ramp {
            speeds: vec![1.0, 4.0],
            points: vec![point],
        };
        (ramp, (Time::ZERO, s(17.0)))
    }

    #[test]
    fn it_gets_faster_by_and_by() {
        let (ramp, reach) = ramp();
        assert!(ramp.check(reach).is_ok());
        let course = ramp.course(reach);
        // Five seconds of the source at two and a half times its speed are two.
        assert_eq!(course.reach().0, Time::ZERO);
        assert!(near(course.reach().1, 8.0), "{:?}", course.reach());
        for (own, source, speed) in [
            (0.0, 0.0, 1.0),
            (3.0, 3.0, 1.0),
            (4.0, 4.0, 1.0),
            // (In the middle of it: 4 + 1 + 3/2/2.)
            (5.0, 5.75, 2.5),
            (6.0, 9.0, 4.0),
            (7.0, 13.0, 4.0),
            (8.0, 17.0, 4.0),
        ] {
            assert!(near(course.source_at(s(own)), source), "{own}");
            assert!(near(course.own_at(s(source)), own), "{source}");
            assert!((course.speed_at(s(own)) - speed).abs() < 1e-6, "{own}");
        }
        // Behind the source it stands still; what is not there would come later.
        assert!(near(course.source_at(s(9.0)), 17.0));
        assert!(near(course.own_at(s(21.0)), 9.0));
        assert!(near(course.own_at(s(-1.0)), -1.0));
    }

    /// What is written says the same when it is read again.
    #[test]
    fn it_is_known_again() {
        let (mut ramp, reach) = ramp();
        for change in 0..4 {
            match change {
                1 => assert_eq!(ramp.split(s(12.0)), Some(1)),
                2 => ramp.speeds[2] = 0.5,
                3 => ramp.join(0),
                _ => {}
            }
            let course = ramp.course(reach).later(s(2.0).0 as f64);
            let spec = AttrSpec {
                keyframes: course.keys(),
                ..AttrSpec::default()
            };
            let read = Course::read(&spec).unwrap();
            for n in 0..40 {
                let t = s(1.0 + f64::from(n) / 4.0);
                let (a, b) = (course.source_at(t), read.source_at(t));
                assert!((a - b).0.abs() < 8, "{change} {t:?}: {a:?} {b:?}");
            }
            let again = read.ramp().unwrap();
            assert_eq!(again.points, ramp.points, "{change}");
            for (a, b) in again.speeds.iter().zip(&ramp.speeds) {
                assert!((a - b).abs() < 1e-5, "{change}");
            }
        }
        // (Without the first point the rest goes on as it was before it.)
        assert_eq!(ramp.speeds, [1.0, 0.5]);
        assert_eq!(ramp.split(s(12.0)), None);
    }

    /// Three seconds as they are, two by and by to twice that speed, as Premiere's projects are
    /// read.
    #[test]
    fn one_from_another_program_is_known() {
        let key = |source: f64| Keyframe::linear(Value::Float(source));
        let ease = |speed: f64| {
            vec![Ease {
                speed,
                influence: Ease::DEFAULT_INFLUENCE,
            }]
        };
        let (mut from, mut to) = (key(3.0), key(6.0));
        (from.interp_out, from.ease_out) = (Interpolation::Bezier, ease(1.0));
        (to.interp_in, to.ease_in) = (Interpolation::Bezier, ease(2.0));
        let keys = [(0.0, key(0.0)), (3.0, from), (5.0, to), (6.0, key(8.0))];
        let spec = AttrSpec {
            keyframes: keys.map(|(t, k)| (s(t), k)).into_iter().collect(),
            ..AttrSpec::default()
        };
        let ramp = Course::read(&spec).unwrap().ramp().unwrap();
        let point = Point {
            from: s(3.0),
            to: s(6.0),
        };
        assert_eq!(ramp.points, [point]);
        assert!((ramp.speeds[0] - 1.0).abs() < 1e-6 && (ramp.speeds[1] - 2.0).abs() < 1e-6);
    }

    #[test]
    fn it_is_refused_where_it_cannot_be() {
        let (ramp, reach) = ramp();
        let with = |change: &dyn Fn(&mut Ramp)| {
            let mut own = ramp.clone();
            change(&mut own);
            own.check(reach).is_ok()
        };
        assert!(with(&|_| {}));
        assert!(!with(&|r| r.speeds[0] = 0.0));
        assert!(!with(&|r| r.speeds.push(1.0)));
        assert!(!with(&|r| r.points[0].to = s(18.0)));
        assert!(!with(&|r| r.points[0].from = s(9.5)));
        assert_eq!(ramp.room(0, reach), reach);
    }
}
