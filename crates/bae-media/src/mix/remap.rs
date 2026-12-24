//! Time Remap on sound: the speed changes from moment to moment, and the
//! pitch with it (AE). A held frame is silent.

use bae_anim::Curve;
use bae_model::{PrimView, Time, Value};

use super::sinc::Sinc;
use super::{Track, db_gain};
use crate::MediaError;
use crate::audio::sample_to_time;

/// The speed is even within this many samples.
const STEP: usize = 32;
/// Faster than this (a jump between held keyframes) is no sound any more.
const FASTEST: f64 = 64.0;
/// Below this speed it fades out: nothing of it is left to hear.
const SLOWEST: f64 = 0.01;
/// Sample frames read at once at most.
const SPAN: f64 = 65_536.0;

pub(super) struct Remap {
    curve: Option<Curve>,
    fixed: f64,
    /// Where the source ends for it ([`bae_anim::assumed_end`]).
    end: f64,
    /// Low-pass kernels by speed, in quarter octaves above normal.
    kernels: Vec<(i32, Sinc)>,
}

fn seconds(value: &Value) -> Option<f64> {
    match value {
        Value::Time(t) => Some(t.as_seconds()),
        other => other.as_f64(),
    }
}

impl Remap {
    /// The layer's, when Time Remapping is on. Its keyframes; an expression
    /// on it moves only the picture.
    pub fn read(layer: &PrimView<'_>) -> Option<Self> {
        if layer.value("time_remap_enabled").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        let curve = layer
            .attr("time_remap")
            .and_then(|a| bae_anim::curve_of(layer, "time_remap", a));
        let fixed = layer.value("time_remap").and_then(seconds);
        if curve.is_none() && fixed.is_none() {
            return None;
        }
        Some(Self {
            curve,
            fixed: fixed.unwrap_or(0.0),
            end: bae_anim::assumed_end(layer).map_or(f64::INFINITY, Time::as_seconds),
            kernels: Vec::new(),
        })
    }

    /// What it is, for [`super::AudioMix::content`].
    pub fn content(&self) -> String {
        format!("{:?} {} {}", self.curve, self.fixed, self.end)
    }

    /// Seconds into the source at `layer_time`.
    pub fn at(&self, layer_time: Time) -> f64 {
        let value = self.curve.as_ref().map(|c| c.sample(layer_time));
        let at = value.as_ref().and_then(seconds).unwrap_or(self.fixed);
        at.min(self.end)
    }

    /// The kernel for a source read `speed` frames a sample.
    fn kernel(&mut self, speed: f64) -> &Sinc {
        let octave = (speed.max(1.0).log2() * 4.0).ceil() as i32;
        let i = match self.kernels.iter().position(|(o, _)| *o == octave) {
            Some(i) => i,
            None => {
                let cutoff = 2.0_f64.powf(-f64::from(octave) / 4.0);
                self.kernels.push((octave, Sinc::new(cutoff)));
                self.kernels.len() - 1
            }
        };
        &self.kernels[i].1
    }
}

impl Track {
    /// Seconds into the source at comp time `time`.
    pub(super) fn source_seconds(&self, time: Time) -> f64 {
        let layer = self.timing.layer_time(time);
        let remap = self.remap.as_ref();
        remap.map_or_else(|| layer.as_seconds(), |r| r.at(layer))
    }

    /// [`Track::add`] with Time Remap on, for the samples `a..b` of `out`.
    pub(super) fn add_remapped(
        &mut self,
        start: i64,
        rate: u32,
        out: &mut [[f32; 2]],
        (a, b): (usize, usize),
    ) -> Result<(), MediaError> {
        let src_rate = self.input.rate(rate);
        let time = |i: usize| sample_to_time(start + i as i64, rate);
        // Audio ▸ Backwards plays the layer from its out point.
        let ends = (
            self.timing.in_point.0.wrapping_add(self.timing.out_point.0),
            self.effects.reverse,
        );
        let heard = |i: usize| match ends {
            (sum, true) => Time(sum.wrapping_sub(time(i).0)),
            _ => time(i),
        };
        let nodes: Vec<usize> = (a..b).step_by(STEP).chain([b]).collect();
        let at: Vec<f64> = nodes
            .iter()
            .map(|&i| self.source_seconds(heard(i)) * src_rate)
            .collect();
        let speed = |n: usize| (at[n + 1] - at[n]) / (nodes[n + 1] - nodes[n]) as f64;
        self.effects.begin(
            start + a as i64,
            start + b as i64,
            rate,
            (at[0] / src_rate, speed(0) * f64::from(rate) / src_rate),
        );
        let channels = self.input.channels();
        let mut remap = self.remap.take().expect("only with Time Remap");
        let audible = |n: usize| (SLOWEST * 0.1..=FASTEST).contains(&speed(n).abs());
        let mut n = 0;
        let mut result = Ok(());
        while n + 1 < nodes.len() {
            // As far as one read reaches.
            let mut to = n + 1;
            let (mut lo, mut hi) = (at[n].min(at[to]), at[n].max(at[to]));
            while audible(n) && to + 1 < nodes.len() && audible(to) {
                let (l, h) = (lo.min(at[to + 1]), hi.max(at[to + 1]));
                if h - l > SPAN {
                    break;
                }
                (lo, hi, to) = (l, h, to + 1);
            }
            let fastest = (n..to).map(|n| speed(n).abs()).fold(1.0, f64::max);
            let reach = if audible(n) {
                remap.kernel(fastest).reach() as f64
            } else {
                0.0
            };
            let base = (lo - reach).floor().max(0.0);
            let read = if audible(n) && hi >= 0.0 {
                let count = (hi + reach).ceil() - base + 2.0;
                self.input.read(base as u64, count as u64, rate)
            } else {
                Ok(&[][..])
            };
            let data = match read {
                Ok(data) => data,
                Err(error) => {
                    result = Err(error);
                    break;
                }
            };
            let frames = (data.len() / channels) as f64;
            for n in n..to {
                let (first, end) = (nodes[n], nodes[n + 1]);
                let step = speed(n);
                let kernel = remap.kernel(step.abs());
                let fade = (step.abs() / SLOWEST).min(1.0) as f32;
                let gain = |i: usize| match self
                    .automation
                    .as_ref()
                    .map(|c| c.sample(self.timing.layer_time(time(i))))
                {
                    Some(Value::Vec2(db)) => db.map(db_gain),
                    _ => self.levels.map(db_gain),
                };
                let (from, till) = (gain(first), gain(end));
                for (i, dst) in out[first..end].iter_mut().enumerate() {
                    let pos = at[n] + i as f64 * step - base;
                    let sample = if data.is_empty() || pos < 0.0 || pos >= frames {
                        [0.0; 2]
                    } else {
                        kernel.sample(data, channels, pos).map(|s| s * fade)
                    };
                    let layer_time = || self.timing.layer_time(time(first + i));
                    let sample = self.effects.process(sample, rate, layer_time);
                    let t = i as f32 / (end - first) as f32;
                    for c in 0..2 {
                        dst[c] += sample[c] * (from[c] + (till[c] - from[c]) * t);
                    }
                }
            }
            n = to;
        }
        self.remap = Some(remap);
        result
    }
}
