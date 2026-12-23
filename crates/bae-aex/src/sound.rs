//! Layers' sound for plug-ins that listen to it (PF_CHECKOUT_LAYER_AUDIO). A runner
//! says what its plug-in asks for; BAE reads it and the frame is drawn again. Later
//! frames come with what they are likely to ask for.

use bae_aex_host::ipc::{FrameTime, LayerDetail, Pcm, RunnerError, Sound, SoundAsk};
use bae_model::PrimPath;
use bae_render::effect::EffectParams;

/// A frame is drawn again this often at most, each time with more sound.
pub(crate) const MOST_ROUNDS: usize = 8;

/// What a plug-in asked for lately, and at which frame.
#[derive(Default)]
pub(crate) struct Listening(Vec<(SoundAsk, FrameTime)>);

impl Listening {
    /// Whether the plug-in listens at all.
    pub fn any(&self) -> bool {
        !self.0.is_empty()
    }

    /// It asked for `asks`, which nobody expected, at frame `now`.
    pub fn note(&mut self, asks: &[SoundAsk], now: FrameTime) {
        let form = |a: &SoundAsk| (a.param, a.duration, a.scale, a.rate);
        // (What was expected of one like it was wrong.)
        self.0
            .retain(|(old, at)| *at == now || !asks.iter().any(|a| form(a) == form(old)));
        self.0.extend(asks.iter().map(|a| (*a, now)));
        let many = self.0.len().saturating_sub(4);
        self.0.drain(..many);
    }

    /// What it likely asks for at frame `now`: the same around that time, as effects
    /// that move to the sound do, or the same of the layer.
    pub fn at(&self, now: FrameTime) -> Vec<SoundAsk> {
        let mut out: Vec<SoundAsk> = Vec::new();
        for (ask, then) in &self.0 {
            let moved = SoundAsk {
                start: ask.start + shift(*then, now, ask.scale),
                ..*ask
            };
            for a in [moved, *ask] {
                if !out.contains(&a) {
                    out.push(a);
                }
            }
        }
        out
    }
}

/// From frame `then` to frame `now`, in parts of a second.
fn shift(then: FrameTime, now: FrameTime, parts: u32) -> i64 {
    let (a, b) = (i128::from(then.scale.max(1)), i128::from(now.scale.max(1)));
    let apart = i128::from(now.time) * a - i128::from(then.time) * b;
    let whole = a * b;
    ((apart * i128::from(parts) * 2 + whole).div_euclid(whole * 2)) as i64
}

/// The sounds `asks` of the effect's layer and the ones its parameters are set to
/// (`layer_of`). AE (26.2.1) goes by the layers' places in time only: the sound is there
/// before the in point, when it is muted, and as loud as in the file. A stretched layer
/// does not sound slower: there is less of it, and nothing (fewer than no samples) of one
/// that is played backwards.
pub(crate) fn listen(
    params: &EffectParams<'_>,
    asks: &[SoundAsk],
    layer_of: impl Fn(u32) -> Option<PrimPath>,
) -> Result<Vec<Sound>, RunnerError> {
    let own = params.effect.path.parent().and_then(|p| p.parent());
    let find = |path: &PrimPath| params.comp_layers.iter().find(|l| l.path == *path);
    let own_layer = own.as_ref().and_then(find);
    let mut out = Vec::new();
    for ask in asks {
        let path = match ask.param {
            0 => own.clone(),
            index => layer_of(index),
        };
        let layer = path.as_ref().and_then(find);
        let (mut pcm, mut samples) = (Vec::new(), ask.samples());
        if let (Some(own), Some(layer)) = (own_layer, layer) {
            let Some(facts) = &layer.facts else {
                return Err(RunnerError::NeedsLayers(LayerDetail::Facts));
            };
            let sound = facts.source.as_ref().and_then(|s| s.sound.as_ref());
            if let Some(sound) = sound {
                let start = ask.start as f64 / f64::from(ask.scale.max(1));
                let at = own.start_time.as_seconds() + start * own.time_scale;
                let from = (at - layer.start_time.as_seconds()) / layer.time_scale;
                let long = ask.duration as f64 / f64::from(ask.scale.max(1));
                let count = long / layer.time_scale * f64::from(ask.rate);
                // (But for what floats lose of a whole number.)
                samples = (count + 1e-6_f64.copysign(count)) as i64;
                pcm = sound
                    .read(from, samples.max(0) as usize, ask.rate)
                    .unwrap_or_else(|e| {
                        tracing::warn!("{e}");
                        Vec::new()
                    });
            }
        }
        out.push(Sound {
            ask: *ask,
            samples,
            pcm: Pcm(pcm),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: i32) -> FrameTime {
        FrameTime {
            time,
            step: 1001,
            scale: 30_000,
        }
    }

    fn ask(start: i64) -> SoundAsk {
        SoundAsk {
            param: 2,
            start,
            duration: 5005,
            scale: 30_000,
            rate: 44_100,
        }
    }

    /// The next frame's sound is expected around it, or where it was.
    #[test]
    fn the_next_frame_is_expected_to_ask_alike() {
        let mut l = Listening::default();
        assert!(!l.any() && l.at(at(0)).is_empty());
        l.note(&[ask(-2002)], at(0));
        assert_eq!(l.at(at(0)), [ask(-2002)]);
        assert_eq!(l.at(at(3003)), [ask(1001), ask(-2002)]);
        // Neither: what it asks now counts.
        l.note(&[ask(777)], at(3003));
        assert_eq!(l.at(at(3003)), [ask(777)]);
        // Two of one frame are both expected.
        l.note(&[ask(888)], at(3003));
        assert_eq!(l.at(at(3003)), [ask(777), ask(888)]);
        assert_eq!(shift(at(0), at(1001), 24), 1);
    }
}
