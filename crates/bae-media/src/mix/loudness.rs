//! How loud a layer or a clip is from moment to moment.

use bae_anim::Curve;
use bae_model::{Time, Value};

use super::db_gain;

#[derive(Clone, Debug, Default)]
pub(super) struct Loudness {
    /// dB, left and right.
    pub levels: [f64; 2],
    /// The same with keyframes, in the layer's time; then instead of `levels`.
    pub automation: Option<Curve>,
    /// Of a clip its own, in its time, and its track's, in the sequence's, as
    /// [`bae_edit::level`] has them: both sides, and on top of `levels`.
    pub clip: Option<Curve>,
    pub track: Option<Curve>,
    pub fades: Vec<Fade>,
}

/// The sound comes or goes between two times of the mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fade {
    pub from: Time,
    pub to: Time,
    pub comes: bool,
    pub shape: Shape,
}

/// Premiere's three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    Gain,
    Power,
    Exponential,
}

impl Shape {
    pub fn of(match_name: &str) -> Self {
        match match_name {
            "Constant Gain" => Shape::Gain,
            "Exponential Fade" => Shape::Exponential,
            _ => Shape::Power,
        }
    }
}

impl Fade {
    fn at(&self, t: Time) -> f32 {
        let long = (self.to - self.from).0.max(1) as f64;
        let part = ((t - self.from).0 as f64 / long).clamp(0.0, 1.0);
        let part = if self.comes { part } else { 1.0 - part };
        let amplitude = match self.shape {
            Shape::Gain => part,
            Shape::Power => (part * std::f64::consts::FRAC_PI_2).sin(),
            Shape::Exponential => part * part,
        };
        amplitude as f32
    }
}

impl Loudness {
    /// It is not the same all along.
    pub fn moves(&self) -> bool {
        let curves = [&self.automation, &self.clip, &self.track];
        curves.iter().any(|c| c.is_some()) || !self.fades.is_empty()
    }

    /// The gain of the left and the right side at `own`, the layer's time, which
    /// is `mix` in the mix.
    pub fn at(&self, own: Time, mix: Time) -> [f32; 2] {
        let base = match self.automation.as_ref().map(|c| c.sample(own)) {
            Some(Value::Vec2(db)) => db.map(db_gain),
            _ => self.levels.map(db_gain),
        };
        let curve = |c: &Option<Curve>, t| {
            let v = c.as_ref().and_then(|c| c.sample(t).as_f64());
            v.map_or(1.0, |v| db_gain(bae_edit::level::decibels(v)))
        };
        let fades: f32 = self.fades.iter().map(|f| f.at(mix)).product();
        let more = curve(&self.clip, own) * curve(&self.track, mix) * fades;
        base.map(|gain| gain * more)
    }
}
