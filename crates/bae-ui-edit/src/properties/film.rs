//! What Properties shows of clips that are no graphics: where their picture is, how it is cropped
//! and how loud they are.

use bae_anim::Evaluator;
use bae_edit::Timeline;
use bae_edit::query::{self, Clip, TrackKind};
use bae_model::{PrimPath, Stage, Time, Value as Of};
use bae_ui_panels::table::{Cell, Is, Row, Value};

use super::place::Placed;
use super::same;
use crate::monitor::handles::Change;
use crate::session::EditSession;
use crate::templates::Published;

const UNIFORM: &str = "transform:uniform_scale";
const LEVEL: &str = "audio:level";
const CROPS: [(&str, &str); 4] = [
    ("crop_left", "crop:left"),
    ("crop_top", "crop:top"),
    ("crop_right", "crop:right"),
    ("crop_bottom", "crop:bottom"),
];
/// What is silent, in dB, on a control that has to end somewhere.
const SILENT: f64 = -96.0;

#[derive(Clone, Debug, PartialEq)]
struct Picture {
    placed: Placed,
    uniform: bool,
    crop: [f64; 4],
}

#[derive(Clone, Debug, PartialEq)]
struct Sound {
    clip: PrimPath,
    time: Time,
    level: f64,
}

/// The clips that are selected, as they are at the playhead.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Films {
    /// Each with its name and whether it is on.
    clips: Vec<(PrimPath, String, bool)>,
    pictures: Vec<Picture>,
    sounds: Vec<Sound>,
    /// What the only picture publishes, if it is a template.
    pub template: Option<Published>,
}

/// The clips that are selected; captions are none of them.
pub(super) fn chosen<'t>(session: &EditSession, t: &'t Timeline) -> Vec<(&'t Clip, TrackKind)> {
    let mut all: Vec<_> = (session.selected.iter())
        .filter_map(|c| t.clip(c))
        .map(|(track, c)| (c, t.tracks[track].info.kind))
        .filter(|(_, kind)| *kind != TrackKind::Caption)
        .collect();
    all.sort_unstable_by(|a, b| a.0.path.cmp(&b.0.path));
    all
}

impl Films {
    pub fn of(
        stage: &Stage,
        eval: &mut Evaluator,
        t: &Timeline,
        all: &[(&Clip, TrackKind)],
        now: Time,
    ) -> Self {
        let mut out = Films::default();
        let frame = t.sequence.frame_rate.frame_duration();
        let half = |size: [u32; 2]| size.map(|n| f64::from(n) / 2.0);
        for (clip, kind) in all {
            let Some(view) = stage.prim(&clip.path) else {
                continue;
            };
            let place = clip.place;
            // (Before it begins and after it has ended it is as at its ends.)
            let last = (place.end() - frame).max(place.start());
            let time = place.clip_time(now.clamp(place.start(), last));
            let on = view.value("enabled").and_then(Of::as_bool);
            let name = crate::name_of(stage, clip.source.as_ref().unwrap_or(&clip.path));
            out.clips.push((clip.path.clone(), name, on != Some(false)));
            if *kind == TrackKind::Audio {
                let fixed = view.value(LEVEL).and_then(Of::as_f64).unwrap_or(0.0);
                let level = bae_media::mix::level_at(&view, LEVEL, time).unwrap_or(fixed);
                out.sounds.push(Sound {
                    clip: clip.path.clone(),
                    time,
                    level: level.max(SILENT),
                });
                continue;
            }
            let whole = t.sequence.size;
            let own = clip.source.as_ref().and_then(|s| query::size(stage, s));
            let own = own.map_or(whole, |(size, _)| size);
            let middles = [half(whole), half(own)];
            let placed = Placed::clip(stage, eval, (&clip.path, time), middles);
            let crop = CROPS.map(|(_, attr)| {
                let own = eval.evaluate_attribute(stage, &clip.path, attr, time);
                own.ok().and_then(|v| v.as_f64()).unwrap_or(0.0)
            });
            let uniform = view.value(UNIFORM).and_then(Of::as_bool);
            out.pictures.push(Picture {
                placed,
                uniform: uniform != Some(false),
                crop,
            });
        }
        let mut all = all.iter().filter(|(_, kind)| *kind != TrackKind::Audio);
        if let (Some((clip, _)), None) = (all.next(), all.next())
            && let Some(own) = out.pictures.first()
        {
            out.template = Published::of(stage, eval, clip, own.placed.time);
        }
        out
    }

    pub fn len(&self) -> usize {
        self.clips.len()
    }

    pub fn row(&self, i: usize) -> Row {
        let (path, name, on) = &self.clips[i];
        Row {
            id: path.to_string(),
            cells: vec![Cell::On(*on), name.clone().into()],
            ..Row::default()
        }
    }

    pub fn has_picture(&self) -> bool {
        !self.pictures.is_empty()
    }

    /// What a control says.
    pub fn now(&self, id: &str) -> Is {
        if id == "volume" {
            return same(self.sounds.iter().map(|s| Value::Number(s.level)));
        }
        let crop = CROPS.iter().position(|(own, _)| *own == id);
        same(self.pictures.iter().filter_map(|p| match (id, crop) {
            ("uniform", _) => Some(Value::On(p.uniform)),
            (_, Some(side)) => Some(Value::Number(p.crop[side])),
            _ => p.placed.now(id),
        }))
    }

    /// What is another value when a control gets one.
    pub fn meant(&self, id: &str, value: &Value) -> Vec<Change> {
        if id == "volume" {
            let Some(level) = value.number() else {
                return Vec::new();
            };
            let level = if level <= SILENT {
                f64::NEG_INFINITY
            } else {
                level
            };
            let one = |s: &Sound| (s.clip.clone(), LEVEL, s.time, Of::Float(level));
            return self.sounds.iter().map(one).collect();
        }
        let crop = CROPS.iter().find(|(own, _)| *own == id);
        let one = |p: &Picture| {
            let of = |attr: &'static str, value: Of| {
                Some((p.placed.path.clone(), attr, p.placed.time, value))
            };
            match (id, crop, value) {
                ("uniform", _, Value::On(on)) => of(UNIFORM, Of::Bool(*on)),
                (_, Some(&(_, attr)), value) => of(attr, Of::Float(value.number()?)),
                _ => p.placed.meant(id, value, p.uniform),
            }
        };
        self.pictures.iter().filter_map(one).collect()
    }
}
