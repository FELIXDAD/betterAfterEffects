//! Layers' sound for plug-ins that listen to it (PF_CHECKOUT_LAYER_AUDIO). A runner
//! says what its plug-in asks for; BAE reads it and the frame is drawn again. Later
//! frames come with what they are likely to ask for.

use bae_aex_host::ipc::{FrameTime, LayerDetail, Pcm, RunnerError, Sound, SoundAsk};
use bae_model::PrimPath;
use bae_render::effect::EffectParams;

/// More than these the plug-in does not get (AE 26.2.1): BAE does not read them.
const MOST_SAMPLES: i64 = 1 << 25;

/// A frame is drawn again this often at most, each time with more sound.
pub(crate) const MOST_ROUNDS: usize = 8;

/// What a plug-in's effects asked for lately.
#[derive(Default)]
pub(crate) struct Listening(Vec<Asked>);

struct Asked {
    effect: PrimPath,
    ask: SoundAsk,
    at: FrameTime,
    /// Another frame asks for the same around its time (`true`), as effects that move
    /// to the sound do, or for the same of the layer (`false`). `None`: not known yet.
    moves: Option<bool>,
}

impl Asked {
    /// What it asks for at frame `now`, if it moves and if it does not.
    fn both(&self, now: FrameTime) -> [SoundAsk; 2] {
        let start = self.ask.start + shift(self.at, now, self.ask.scale);
        [SoundAsk { start, ..self.ask }, self.ask]
    }
}

impl Listening {
    /// Whether `effect` listens at all.
    pub fn any(&self, effect: &PrimPath) -> bool {
        self.0.iter().any(|a| a.effect == *effect)
    }

    /// `effect` asked for `asks`, which nobody expected, at frame `now`.
    pub fn note(&mut self, effect: &PrimPath, asks: &[SoundAsk], now: FrameTime) {
        let form = |a: &SoundAsk| (a.param, a.duration, a.scale, a.rate);
        // (What was expected of one like it was wrong.)
        self.0.retain(|old| {
            old.effect != *effect
                || old.at == now
                || !asks.iter().any(|a| form(a) == form(&old.ask))
        });
        self.0.extend(asks.iter().map(|ask| Asked {
            effect: effect.clone(),
            ask: *ask,
            at: now,
            moves: None,
        }));
        // Few of each effect, and of effects that are gone.
        let mut many = self.0.iter().filter(|a| a.effect == *effect).count();
        self.0.retain(|a| {
            let old = many > 4 && a.effect == *effect;
            many -= usize::from(old);
            !old
        });
        let many = self.0.len().saturating_sub(256);
        self.0.drain(..many);
    }

    /// What `effect` likely asks for at frame `now`.
    pub fn at(&self, effect: &PrimPath, now: FrameTime) -> Vec<SoundAsk> {
        let mut out: Vec<SoundAsk> = Vec::new();
        for asked in self.0.iter().filter(|a| a.effect == *effect) {
            let [moved, same] = asked.both(now);
            let expected = match asked.moves {
                Some(true) => [moved; 2],
                Some(false) => [same; 2],
                None => [moved, same],
            };
            for ask in expected {
                if !out.contains(&ask) {
                    out.push(ask);
                }
            }
        }
        out
    }

    /// Of what was expected ([`Self::at`]) `effect` did not ask for `these`: not sent
    /// again.
    pub fn unheard(&mut self, effect: &PrimPath, these: &[SoundAsk], now: FrameTime) {
        self.0.retain_mut(|asked| {
            if asked.effect != *effect {
                return true;
            }
            let [moved, same] = asked.both(now).map(|a| !these.contains(&a));
            match asked.moves {
                Some(true) => moved,
                Some(false) => same,
                None => {
                    if moved != same {
                        asked.moves = Some(moved);
                    }
                    moved || same
                }
            }
        });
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
/// (`layer_of`); `again`: whether the frame may be planned again for what a comp sounds
/// like, which it does not know (it is silent otherwise). AE (26.2.1) goes by the layers' places in time only: the sound is there
/// before the in point, when it is muted, and as loud as in the file. A stretched layer
/// does not sound slower: there is less of it, and nothing (fewer than no samples) of one
/// that is played backwards. A comp sounds as its own layers' places, levels and switches
/// have it.
pub(crate) fn listen(
    params: &EffectParams<'_>,
    asks: &[SoundAsk],
    layer_of: impl Fn(u32) -> Option<PrimPath>,
    again: impl Fn() -> bool,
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
            let source = facts.source.as_ref();
            let file = source.and_then(|s| s.sound.as_ref());
            let comp = layer.comp_sound.as_ref();
            if comp.is_none() && source.is_some_and(|s| s.kind == "comp") {
                if again() {
                    return Err(RunnerError::NeedsSounds(Vec::new()));
                }
                tracing::warn!("{}: what this comp sounds like is not known", layer.path);
            }
            if file.is_some() || comp.is_some() {
                let start = ask.start as f64 / f64::from(ask.scale.max(1));
                let at = own.start_time.as_seconds() + start * own.time_scale;
                let from = (at - layer.start_time.as_seconds()) / layer.time_scale;
                let long = ask.duration as f64 / f64::from(ask.scale.max(1));
                let count = long / layer.time_scale * f64::from(ask.rate);
                // (But for what floats lose of a whole number.)
                samples = (count + 1e-6_f64.copysign(count)) as i64;
                let count = samples.clamp(0, MOST_SAMPLES) as usize;
                let heard = match (file, comp) {
                    (Some(file), _) => file.read(from, count, ask.rate),
                    // AE has none of a comp's when it is asked from before its beginning.
                    (None, Some(comp)) if from >= 0.0 => comp.read(from, count, ask.rate),
                    _ => Ok(Vec::new()),
                };
                pcm = heard.unwrap_or_else(|e| {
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

    /// A comp whose sound never comes: the frame is planned again for it once, and drawn
    /// with silence then.
    #[test]
    fn a_comp_without_its_sound_is_silent_the_second_time() {
        use bae_render::effect::{LayerDetail, LayerFacts, SourceFacts};
        let path = |p: &str| PrimPath::new(p).unwrap();
        let (own, comp) = (path("/comps/a/layers/own"), path("/comps/a/layers/comp"));
        let solid = || bae_render::LayerContent::Solid {
            color: [1.0; 4],
            width: 8,
            height: 8,
        };
        let mut scene = bae_render::RenderComp::new(path("/comps/a"), 8, 8);
        scene.layers = [&own, &comp]
            .map(|p| bae_render::RenderLayer::new(p.clone(), solid()))
            .into();
        let mut layers = bae_render::graph::scene_layers(&scene, None, LayerDetail::Placement);
        for l in &mut layers {
            let source = SourceFacts {
                path: path("/comps/inner"),
                ae_id: 3,
                kind: "comp",
                name: String::new(),
                size: [8; 2],
                duration: bae_model::Time::ONE_SECOND,
                frame_rate: bae_model::FrameRate::FPS_30,
                pixel_aspect: 1.0,
                has_video: true,
                has_audio: false,
                sound: None,
                label: 0,
                comment: String::new(),
            };
            l.facts = Some(std::sync::Arc::new(LayerFacts {
                source: Some(source),
                ..LayerFacts::default()
            }));
        }
        let effect = bae_render::RenderEffect {
            path: path("/comps/a/layers/own/effects/x"),
            effect: "x".into(),
            enabled: true,
            params: Vec::new(),
        };
        let params = EffectParams {
            comp_layers: &layers,
            ..EffectParams::new(&effect)
        };
        let drawn = std::cell::Cell::new(0);
        let draw = || {
            drawn.set(drawn.get() + 1);
            let first = drawn.get() == 1;
            listen(&params, &[ask(0)], |_| Some(comp.clone()), || first)
        };
        assert!(matches!(draw(), Err(RunnerError::NeedsSounds(asks)) if asks.is_empty()));
        let sounds = draw().unwrap();
        assert!(sounds[0].pcm.0.is_empty() && sounds[0].samples > 0);
        assert_eq!(drawn.get(), 2);
    }

    /// The next frame's sound is expected around it, or where it was, until one of them
    /// turns out to be right; what is not asked for any more is not sent.
    #[test]
    fn the_next_frame_is_expected_to_ask_alike() {
        let effect = PrimPath::new("/comp/layers/a/effects/b").unwrap();
        let other = PrimPath::new("/comp/layers/a/effects/c").unwrap();
        let mut l = Listening::default();
        assert!(!l.any(&effect) && l.at(&effect, at(0)).is_empty());
        l.note(&effect, &[ask(-2002)], at(0));
        assert!(l.any(&effect) && !l.any(&other));
        assert_eq!(l.at(&effect, at(0)), [ask(-2002)]);
        assert_eq!(l.at(&effect, at(3003)), [ask(1001), ask(-2002)]);
        l.unheard(&effect, &[ask(-2002)], at(3003));
        assert_eq!(l.at(&effect, at(4004)), [ask(2002)]);
        // Neither: what it asks now counts.
        l.note(&effect, &[ask(777)], at(3003));
        l.unheard(&effect, &[ask(1001)], at(3003));
        assert_eq!(l.at(&effect, at(3003)), [ask(777)]);
        // Two of one frame are both expected.
        l.note(&effect, &[ask(888)], at(3003));
        assert_eq!(l.at(&effect, at(3003)), [ask(777), ask(888)]);
        l.unheard(&effect, &[ask(1778), ask(1889)], at(4004));
        assert_eq!(l.at(&effect, at(5005)), [ask(777), ask(888)]);
        l.unheard(&effect, &[ask(777), ask(888)], at(5005));
        assert!(!l.any(&effect));
        assert_eq!(shift(at(0), at(1001), 24), 1);
    }
}
