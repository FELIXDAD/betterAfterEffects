//! The line on a clip that says how opaque or how loud it is, with its keyframes, and what the pen
//! and the pointer do to it. Where it is was worked out from what came of dragging it
//! (PR-TOOLS-188 to 203): all of it lies between two margins, what is even in it is what is even
//! between two keyframes ([`bae_edit::level`]), and 15 dB is as high as 100 %. From which height
//! of a track on it is there, and its colour, were not measured.

use bae_anim::{AttrOverride, Curve};
use bae_edit::Timeline;
use bae_edit::level;
use bae_edit::query::{Clip, TrackKind};
use bae_model::{AttrSpec, Keyframe, PrimPath, Stage, Time, Value};
use bae_ui::theme::color as colors;
use egui::{Color32, Modifiers, Painter, Pos2, Rangef, Rect, Shape, Stroke, pos2, vec2};
use serde_json::json;

use super::scale::{Rows, Scale};
use crate::habits::Hold;
use crate::session::{EditSession, Shows};

/// From the upper edge of a clip to where the line is highest: 23 pixels at one and a half a point.
const TOP: f32 = 23.0 / 1.5;
/// Lower tracks have none.
const LEAST: f32 = 56.0;
/// How far over and below the line it is taken, and how far beside a keyframe.
const NEAR: Rangef = Rangef {
    min: -4.7,
    max: 7.3,
};
const BESIDE: f32 = 6.7;
/// The loudest it can be.
const MOST: f64 = 15.0;
/// With Ctrl it goes so slowly.
const FINE: f32 = 0.15;

const INK: Color32 = Color32::from_rgb(0xb0, 0xb0, 0xb0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    Opacity,
    Level,
}

impl Line {
    fn of(kind: TrackKind, shows: Shows) -> Option<Self> {
        match kind {
            TrackKind::Video => shows.video_keys.then_some(Line::Opacity),
            TrackKind::Audio => shows.audio_keys.then_some(Line::Level),
            _ => None,
        }
    }

    pub fn attr(self) -> &'static str {
        match self {
            Line::Opacity => "transform:opacity",
            Line::Level => "audio:level",
        }
    }

    /// From the lower edge to where it is lowest. (That of the sound came out a little longer.)
    fn bottom(self) -> f32 {
        match self {
            Line::Opacity => 13.0 / 1.5,
            Line::Level => 8.52,
        }
    }

    fn usual(self) -> f64 {
        match self {
            Line::Opacity => 100.0,
            Line::Level => 0.0,
        }
    }

    /// What goes evenly from keyframe to keyframe, as a part of the way down.
    fn down_of(self, even: f64) -> f32 {
        let down = match self {
            Line::Opacity => 1.0 - even / 100.0,
            Line::Level => {
                let most = level::even(MOST);
                (most - even) / (most + 1.0)
            }
        };
        down.clamp(0.0, 1.0) as f32
    }

    fn down(self, value: f64) -> f32 {
        self.down_of(match self {
            Line::Opacity => value,
            Line::Level => level::even(value),
        })
    }

    fn value(self, down: f32) -> f64 {
        let down = f64::from(down.clamp(0.0, 1.0));
        match self {
            Line::Opacity => (1.0 - down) * 100.0,
            Line::Level => {
                let most = level::even(MOST);
                level::decibels(most - down * (most + 1.0))
            }
        }
    }

    fn curve(self, stage: &Stage, clip: &PrimPath, spec: &AttrSpec) -> Option<Curve> {
        let view = stage.prim(clip)?;
        match self {
            Line::Opacity => bae_anim::curve_of(&view, self.attr(), spec),
            Line::Level => bae_media::mix::level_curve(&view, self.attr(), spec),
        }
    }

    /// What it says beside the pointer.
    fn said(self, value: f64) -> String {
        match self {
            Line::Opacity => format!("{:.0}", value),
            Line::Level if value == f64::NEG_INFINITY => "-∞ dB".to_owned(),
            Line::Level => format!("{value:.1} dB"),
        }
    }
}

/// The line of a clip as it is drawn: its keyframes, or one value.
struct Lies {
    line: Line,
    spec: AttrSpec,
    curve: Option<Curve>,
    /// The margins taken off.
    area: Rect,
}

impl Lies {
    fn of(
        stage: &Stage,
        session: &EditSession,
        (clip, kind): (&Clip, TrackKind),
        rect: Rect,
    ) -> Option<Self> {
        let line = Line::of(kind, session.shows).filter(|_| rect.height() >= LEAST)?;
        // (It shows how fast it goes instead.)
        if kind == TrackKind::Video && session.speeds.shown.contains(&clip.path) {
            return None;
        }
        let bent = session.bent.as_ref();
        let bent = bent.filter(|b| b.prim == clip.path && b.attr == line.attr());
        let spec = match bent {
            Some(bent) => bent.spec.clone(),
            None => {
                let view = stage.prim(&clip.path)?;
                view.attr(line.attr()).cloned().unwrap_or_default()
            }
        };
        Some(Lies {
            line,
            curve: line.curve(stage, &clip.path, &spec),
            spec,
            area: Rect::from_x_y_ranges(
                rect.x_range(),
                rect.top() + TOP..=rect.bottom() - line.bottom(),
            ),
        })
    }

    /// The height of it at a time of the clip.
    fn y(&self, own: Time) -> f32 {
        let down = match &self.curve {
            Some(curve) => self.line.down_of(curve.sample(own).as_f64().unwrap_or(0.0)),
            None => self.line.down(self.fixed()),
        };
        egui::lerp(self.area.y_range(), down)
    }

    fn fixed(&self) -> f64 {
        let own = self.spec.value.as_ref().and_then(Value::as_f64);
        own.unwrap_or(self.line.usual())
    }

    fn value(&self, own: Time) -> f64 {
        match (&self.curve, self.line) {
            (None, _) => self.fixed(),
            (Some(curve), line) => {
                let even = curve.sample(own).as_f64().unwrap_or(0.0);
                match line {
                    Line::Opacity => even,
                    Line::Level => level::decibels(even),
                }
            }
        }
    }

    fn draw(&self, p: &Painter, scale: &Scale, clip: &Clip, selected: Option<Time>) {
        let x = Rangef::new(
            scale.x(clip.place.start()).max(scale.area.left()),
            scale.x(clip.place.end()).min(scale.area.right()),
        );
        if x.span() < 2.0 {
            return;
        }
        let own = |x: f32| clip.place.clip_time(scale.time(x));
        let line = Stroke::new(1.0, INK);
        if self.spec.keyframes.is_empty() || self.curve.is_none() {
            let y = self.y(Time::ZERO);
            p.hline(x, y, line);
            return;
        }
        let keys = self.spec.keyframes.keys();
        let keys: Vec<(Time, f32)> = keys
            .map(|t| (*t, scale.x(clip.place.time_of(*t))))
            .collect();
        let steps = (x.span() / 4.0).ceil().max(1.0) as usize;
        let mut all: Vec<f32> = (0..=steps)
            .map(|i| egui::lerp(x, i as f32 / steps as f32))
            .chain(keys.iter().map(|k| k.1).filter(|k| x.contains(*k)))
            .collect();
        all.sort_by(f32::total_cmp);
        let points = all.into_iter().map(|x| pos2(x, self.y(own(x))));
        p.add(Shape::line(points.collect(), line));
        for (t, at) in keys {
            // (Those of the parts that are cut off are not there.)
            if !x.expand(4.0).contains(at) || !clip.place.contains(clip.place.time_of(t)) {
                continue;
            }
            let at = pos2(at, self.y(t));
            let ink = if selected == Some(t) {
                colors::ACCENT
            } else {
                INK
            };
            // Four points wide and a little higher, with a dark edge.
            let diamond = |x: f32, y: f32| {
                let all = [vec2(-x, 0.0), vec2(0.0, -y), vec2(x, 0.0), vec2(0.0, y)];
                all.map(|v| at + v).to_vec()
            };
            let none = Stroke::NONE;
            p.add(Shape::convex_polygon(
                diamond(4.0, 4.7),
                Color32::BLACK,
                none,
            ));
            p.add(Shape::convex_polygon(diamond(2.7, 3.4), ink, none));
        }
    }
}

/// All that are seen.
pub(super) fn draw(
    p: &Painter,
    (stage, session): (&Stage, &EditSession),
    t: &Timeline,
    (scale, rows): (&Scale, &Rows),
) {
    for row in rows.seen() {
        let Some(track) = t.tracks.get(row.track) else {
            continue;
        };
        if row.rect.height() < LEAST {
            continue;
        }
        let p = p.with_clip_rect(rows.around(row).intersect(p.clip_rect()));
        let clips = track.clips();
        let first = clips.partition_point(|c| c.place.end() <= scale.from);
        for clip in clips[first..]
            .iter()
            .take_while(|c| c.place.start() < scale.until())
        {
            let of = (clip, track.info.kind);
            let Some(lies) = Lies::of(stage, session, of, row.rect) else {
                continue;
            };
            let key = session.key.as_ref();
            let key = key.filter(|(c, attr, _)| *c == clip.path && *attr == lies.line.attr());
            lies.draw(&p, scale, clip, key.map(|k| k.2));
        }
    }
}

/// What of a line is under the pointer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct On {
    pub clip: PrimPath,
    pub line: Line,
    /// The keyframe there, in the clip's time.
    pub key: Option<Time>,
    /// The clip's time there, and what the line says then.
    pub own: Time,
    pub value: f64,
    /// It has keyframes.
    pub keyed: bool,
    /// How high all of it is, in points.
    pub high: f32,
}

pub(super) fn at(
    (stage, session): (&Stage, &EditSession),
    t: &Timeline,
    (scale, rows): (&Scale, &Rows),
    at: Pos2,
) -> Option<On> {
    let row = rows.at(at.y)?;
    let track = &t.tracks[row.track];
    let time = scale.time(at.x);
    let clips = track.clips().iter();
    let mut near = clips.filter(|c| {
        let x = Rangef::new(scale.x(c.place.start()), scale.x(c.place.end()));
        x.contains(at.x)
    });
    let clip = near.next()?;
    let lies = Lies::of(stage, session, (clip, track.info.kind), row.rect)?;
    let own = clip.place.clip_time(time);
    let keys = lies.spec.keyframes.keys();
    let key = keys.copied().find(|key| {
        let x = scale.x(clip.place.time_of(*key));
        (x - at.x).abs() <= BESIDE && NEAR.contains(at.y - lies.y(*key))
    });
    if key.is_none() && !NEAR.contains(at.y - lies.y(own)) {
        return None;
    }
    let own = key.unwrap_or(own);
    Some(On {
        clip: clip.path.clone(),
        line: lies.line,
        key,
        own,
        value: lies.value(own),
        keyed: !lies.spec.keyframes.is_empty(),
        high: lies.area.height(),
    })
}

/// A line that is held: where the pointer was last, and how far it went.
#[derive(Clone, Debug)]
pub(crate) struct Bending {
    pub on: On,
    last: Pos2,
    by: egui::Vec2,
    start: Pos2,
    /// Its time and its value now, and what is said of them; nothing before it moved.
    pub now: Option<(Time, f64, String)>,
}

impl Bending {
    pub fn new(on: On, at: Pos2) -> Self {
        Bending {
            on,
            last: at,
            by: vec2(0.0, 0.0),
            start: at,
            now: None,
        }
    }

    /// What writes it down.
    pub fn command(&self) -> Option<(&'static str, serde_json::Value)> {
        let (time, value, _) = self.now.as_ref()?;
        let (path, attr) = (&self.on.clip, self.on.line.attr());
        let value = json!(Value::Float(*value));
        Some(match self.on.key {
            Some(key) => {
                let key = json!({"path": path, "attr": attr, "time": key});
                let edit = json!({"key": key, "time": time, "value": value});
                ("key.edit", json!({ "edits": [edit] }))
            }
            None => {
                let edit = json!({"path": path, "attr": attr, "time": time, "value": value});
                ("attr.set_many", json!({ "edits": [edit] }))
            }
        })
    }

    /// With Shift only its time changes, with Alt or Ctrl only its value, with Ctrl slowly
    /// (PR-TOOLS-195 to 197; by how much slower is not exact).
    pub fn to(
        &mut self,
        (stage, t): (&Stage, &Timeline),
        scale: &Scale,
        now: Pos2,
        keys: Modifiers,
    ) -> Option<AttrOverride> {
        let on = &self.on;
        let place = t.clip(&on.clip)?.1.place;
        let whole = now - self.start;
        let moved = now - self.last;
        self.last = now;
        self.by = match () {
            () if Hold::Shift.on(keys) => vec2(whole.x, 0.0),
            () if Hold::Alt.on(keys) => vec2(self.by.x, whole.y),
            () if Hold::Command.on(keys) => self.by + vec2(0.0, moved.y * FINE),
            () => whole,
        };
        let value = match self.by.y {
            0.0 => on.value,
            by => on
                .line
                .value(on.line.down(on.value) + by / on.high.max(1.0)),
        };
        let view = stage.prim(&on.clip)?;
        let mut spec = view.attr(on.line.attr()).cloned().unwrap_or_default();
        let (mut time, mut said) = (on.own, on.line.said(value));
        if let Some(key) = on.key {
            let first = place.start();
            let at = place.time_of(key) + scale.long(self.by.x);
            let at = at.clamp(first, place.end());
            time = place.clip_time(at);
            let own = spec.keyframes.remove(&key)?;
            let new = Keyframe {
                value: Value::Float(value),
                ..own
            };
            spec.keyframes.insert(time, new);
            let rate = t.sequence.frame_rate;
            let when = crate::timecode::timecode(rate, at + t.sequence.start_timecode);
            said = match () {
                () if Hold::Shift.on(keys) => when,
                () if Hold::Alt.on(keys) || Hold::Command.on(keys) => said,
                () => format!("{when}  {said}"),
            };
        } else {
            spec.value = Some(Value::Float(value));
        }
        let bent = AttrOverride {
            prim: on.clip.clone(),
            attr: on.line.attr().to_owned(),
            spec,
        };
        self.now = Some((time, value, said));
        Some(bent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At one and a half pixels a point, from where the line of 0 dB and of 100 % was.
    #[test]
    fn it_lies_where_it_was_measured() {
        let high = |line: Line| 96.0 / 1.5 - TOP - line.bottom();
        let after = |line: Line, from: f64, pixels: f32| {
            line.value(line.down(from) + pixels / 1.5 / high(line))
        };
        let near = |a: f64, b: f64, by: f64| assert!((a - b).abs() < by, "{a} {b}");
        near(after(Line::Opacity, 100.0, 21.0), 65.0, 0.01);
        near(after(Line::Opacity, 100.0, 12.0), 80.0, 0.01);
        near(after(Line::Level, 0.0, 21.0), -14.915, 0.05);
        near(after(Line::Level, 0.0, 12.0), -7.1, 0.05);
        // 0 dB is 44 pixels below the edge of the clip, 100 % is 23.
        near(
            f64::from(TOP + Line::Level.down(0.0) * high(Line::Level)) * 1.5,
            44.0,
            0.5,
        );
        near(
            f64::from(TOP + Line::Opacity.down(100.0) * high(Line::Opacity)) * 1.5,
            23.0,
            0.5,
        );
        assert_eq!(Line::Level.value(1.0), f64::NEG_INFINITY);
        near(Line::Level.value(0.0), MOST, 1e-6);
    }
}
