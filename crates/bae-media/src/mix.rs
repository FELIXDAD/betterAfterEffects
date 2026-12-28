//! Stereo composition mix, shared by the preview device and file encoders.
//! A pre-comp layer's sound is its composition's mix; Time Remap and Time
//! Stretch change a layer's speed and pitch together, as in AE.
pub(crate) mod aside;
mod clips;
pub use clips::{level_at, level_curve};
mod live;
pub use live::{Held, Knob, Live};
mod loudness;
mod nested;
mod remap;
mod sinc;
use clips::{AFTER, BEFORE};
use loudness::Loudness;
use nested::Nested;
use remap::Remap;
use sinc::Sinc;

use crate::audio_fx::spectral::{self, Print};
use crate::conform::ConformedAudio;
use crate::item_sound::ItemSound;
use bae_anim::LayerTiming;
use bae_model::{PrimPath, PrimView, Stage, Time, Value, essential};
use std::path::PathBuf;
use std::sync::Arc;

use crate::audio::{footage_with_sound, imported_from, layer_footage, sample_to_time};
use crate::{AudioSource, FileAudio, MediaError};

struct Track {
    input: Input,
    kernel: Option<Sinc>,
    timing: LayerTiming,
    /// Time Remap; a kernel of its own for each speed.
    remap: Option<Remap>,
    loudness: Loudness,
    /// Until the end of the block it goes from there to `loudness`: a fader moves, and a gain
    /// that jumps crackles. Only while a block is mixed.
    glides: Option<Glide>,
    effects: crate::audio_fx::Rack,
    /// Of the thousands of clips of a sequence few are heard at a time: its file
    /// is opened shortly before and closed again.
    late: bool,
    /// Of a sequence: which clip and which track it is of. (Those of one track follow each other.)
    whose: Option<live::Whose>,
}

/// From how loud something was at the beginning of a block of so many frames.
struct Glide {
    from: Loudness,
    long: usize,
}

/// Where a layer's sound comes from.
enum Input {
    /// A footage item's file.
    File(Footage),
    /// A pre-comp layer: its composition's mix.
    Comp(Nested),
    /// Nothing: an effect makes the sound (Tone).
    Silence,
}

struct Footage {
    path: PathBuf,
    /// Opened when it is first needed.
    file: Option<FileAudio>,
    sound: ItemSound,
    joined: Vec<f32>,
    /// Only these of its channels, left and right, and them read last.
    pick: Option<[usize; 2]>,
    picked: Vec<f32>,
    /// It plays, and is opened on another thread.
    aside: Option<aside::Aside>,
    /// The part of it that has to be listened to first, in its seconds ([`Print`]).
    listens: Option<(f64, f64)>,
}

impl Footage {
    /// The sound of the item `asset`, whose file is at `path`.
    fn new(path: PathBuf, asset: &PrimView<'_>) -> Self {
        Footage {
            sound: ItemSound::of(asset),
            ..Self::at(path)
        }
    }

    /// All of the file at `path`.
    fn at(path: PathBuf) -> Self {
        Footage {
            path,
            file: None,
            sound: ItemSound::default(),
            joined: Vec::new(),
            pick: None,
            picked: Vec::new(),
            aside: None,
            listens: None,
        }
    }

    fn print_key(&self, part: (f64, f64)) -> spectral::Key {
        spectral::key(self.path.clone(), part, self.pick)
    }

    /// It is opened again when it is needed.
    fn close(&mut self) {
        self.file = None;
        self.joined = Vec::new();
        self.picked = Vec::new();
    }
}

impl Input {
    fn open(&mut self, cache: Option<&ConformedAudio>) -> Result<(), MediaError> {
        if let Input::File(footage) = self
            && footage.file.is_none()
        {
            footage.file = Some(ConformedAudio::open_source(cache, &footage.path)?);
        }
        Ok(())
    }

    /// Its file, once it is open.
    fn file(&self) -> Option<&FileAudio> {
        match self {
            Input::File(footage) => footage.file.as_ref(),
            _ => None,
        }
    }

    /// Sample frames per second, of a mix rendered at `rate`.
    fn rate(&self, rate: u32) -> f64 {
        self.file()
            .map_or(f64::from(rate), |file| f64::from(file.info().sample_rate))
    }

    fn channels(&self) -> usize {
        if matches!(self, Input::File(footage) if footage.pick.is_some()) {
            return 2;
        }
        self.file()
            .map_or(2, |file| usize::from(file.info().channels))
    }

    /// Interleaved samples from frame `start` on, fewer at the end.
    fn read(&mut self, start: u64, count: u64, rate: u32) -> Result<&[f32], MediaError> {
        match self {
            Input::File(Footage {
                file: Some(file),
                sound,
                joined,
                pick,
                picked,
                ..
            }) => {
                let channels = usize::from(file.info().channels).max(1);
                let data = sound.read(file, joined, start, count)?;
                let Some(pick) = pick else {
                    return Ok(data);
                };
                let pick = pick.map(|c| c.min(channels - 1));
                picked.clear();
                let frames = data.chunks_exact(channels);
                picked.extend(frames.flat_map(|frame| pick.map(|c| frame[c])));
                Ok(picked)
            }
            Input::Comp(mix) => mix.read(start, count, rate),
            _ => Ok(&[]),
        }
    }
}

/// Where the file of a footage item is ([`AudioMix::with_files`]).
type Place<'a> = &'a dyn Fn(&PrimView<'_>) -> Option<PathBuf>;

/// A snapshot of layer switches, trims, stretch and stereo dB automation.
/// Each instance owns independent streaming decoders.
#[derive(Default)]
pub struct AudioMix {
    cache: Option<Arc<ConformedAudio>>,
    tracks: Vec<Track>,
    /// Somebody mixes while it is heard.
    live: Option<Arc<Live>>,
    /// What was held when the last block was mixed.
    was_held: Option<live::Held>,
    /// One track by itself, before it is in the mix.
    alone: Vec<[f32; 2]>,
}

/// Whether an edit since the project version `since` may change what one
/// hears: anything but values that are only seen (a layer's transform, its
/// name, its text, a visual effect's parameters).
pub fn may_differ(stage: &Stage, since: u64) -> bool {
    const SEEN: [&str; 8] = [
        "name",
        "comment",
        "label",
        "shy",
        "locked",
        "blend_mode",
        "quality",
        "bg_color",
    ];
    let Some(mut events) = stage.changes_since(since) else {
        return true;
    };
    events.any(|event| {
        event.changes.iter().any(|change| {
            let bae_model::Change::AttrChanged { path, attr, .. } = change else {
                return true;
            };
            let seen = attr.starts_with("transform:")
                || attr.starts_with("text:")
                || SEEN.contains(&attr.as_str())
                || attr.starts_with("param:")
                    && stage
                        .prim(path)
                        .and_then(|v| v.value("match_name").and_then(Value::as_str))
                        .is_some_and(|name| !crate::audio_fx::is_audio(name));
            !seen
        })
    })
}

impl AudioMix {
    /// [`AudioMix::with_files`] of footage that is where it was imported from.
    pub fn from_stage(stage: &Stage, comp: &PrimPath) -> Self {
        Self::with_files(stage, comp, &|_| None)
    }

    /// Capture the active audio layers without doing disk I/O on the caller's
    /// thread. `place`: where a footage item's file is (one in the project
    /// itself, taken out); `None`: where it was imported from.
    pub fn with_files(stage: &Stage, comp: &PrimPath, place: Place<'_>) -> Self {
        Self::with_solo(stage, comp, place, true)
    }

    /// [`AudioMix::with_files`]; without `solo` as if no layer were soloed, in the
    /// nested comps either (Render Settings ▸ Solo Switches: All Off).
    pub fn with_solo(stage: &Stage, comp: &PrimPath, place: Place<'_>, solo: bool) -> Self {
        Self::nested(stage, comp, &[], (place, solo), &mut Vec::new())
    }

    /// [`AudioMix::with_files`] of a comp inside those of `outer`; `media`:
    /// its layers that show other media there (Essential Properties).
    fn nested(
        stage: &Stage,
        comp: &PrimPath,
        media: &[(PrimPath, PrimPath)],
        (place, solo): (Place<'_>, bool),
        outer: &mut Vec<PrimPath>,
    ) -> Self {
        // A comp in itself (a broken project) is silent there.
        if outer.contains(comp) {
            return Self::default();
        }
        let is = |t: &bae_model::PrimType| stage.prim(comp).is_some_and(|v| v.is_a(t));
        // A footage item by itself, as a source monitor plays it.
        if is(&bae_model::PrimType::ASSET) {
            return Self::from_footage(stage, comp, place);
        }
        outer.push(comp.clone());
        let sequence = is(&bae_model::PrimType::SEQUENCE);
        let mix = match sequence {
            true => Self::clips_of(stage, comp, (place, solo), outer),
            false => Self::layers_of(stage, comp, media, (place, solo), outer),
        };
        outer.pop();
        mix
    }

    fn layers_of(
        stage: &Stage,
        comp: &PrimPath,
        media: &[(PrimPath, PrimPath)],
        (place, solo): (Place<'_>, bool),
        outer: &mut Vec<PrimPath>,
    ) -> Self {
        let layers = stage.children(&comp.child("layers").expect("valid name"));
        let duration = duration_of(stage, comp);
        let flag = |layer: &PrimPath, key, default| {
            stage
                .prim(layer)
                .and_then(|v| v.value(key))
                .and_then(Value::as_bool)
                .unwrap_or(default)
        };
        let mut tracks: Vec<_> = layers
            .iter()
            .filter_map(|l| {
                if !flag(l, "audio_enabled", true) {
                    return None;
                }
                let effects = crate::audio_fx::Rack::read(stage, l);
                let shown = media.iter().find(|(at, _)| at == l).map(|(_, item)| item);
                let footage = match shown {
                    Some(item) => footage_with_sound(stage, item),
                    None => layer_footage(stage, l),
                };
                let input = if effects.generates {
                    Input::Silence
                } else if let Some(asset) = footage {
                    let file = place(&asset).or_else(|| imported_from(&asset))?;
                    Input::File(Footage::new(file, &asset))
                } else {
                    let source = match shown {
                        Some(item) => comp_item(stage, item)?,
                        None => precomp(stage, l)?,
                    };
                    // A layer further out goes first: its comp can publish media of a
                    // comp further in.
                    let inner = [media.to_vec(), essential::media_shown(stage, l)].concat();
                    let mix = Self::nested(stage, &source, &inner, (place, solo), outer);
                    if mix.is_empty() {
                        return None;
                    }
                    Input::Comp(Nested::new(mix, duration_of(stage, &source)))
                };
                let view = stage.prim(l)?;
                let levels = match view.value("audio:levels") {
                    Some(Value::Vec2(db)) => *db,
                    _ => [0.0; 2],
                };
                let automation = view
                    .attr("audio:levels")
                    .and_then(|s| bae_anim::curve_of(&view, "audio:levels", s));
                Some((
                    solo && flag(l, "solo", false),
                    Track {
                        input,
                        kernel: None,
                        timing: bae_anim::layer_timing(&view, duration),
                        remap: Remap::read(&view),
                        loudness: Loudness {
                            levels,
                            automation,
                            ..Loudness::default()
                        },
                        glides: None,
                        effects,
                        late: false,
                        whose: None,
                    },
                ))
            })
            .collect();
        if tracks.iter().any(|(solo, _)| *solo) {
            tracks.retain(|(solo, _)| *solo);
        }
        Self {
            cache: None,
            live: None,
            was_held: None,
            alone: Vec::new(),
            tracks: tracks.into_iter().map(|(_, t)| t).collect(),
        }
    }

    /// One footage item's own sound at its own time (the Footage panel's
    /// preview): source time 0 at mix time 0, full level. `place` as for
    /// [`AudioMix::with_files`].
    pub fn from_footage(stage: &Stage, asset: &PrimPath, place: Place<'_>) -> Self {
        let file = stage
            .prim(asset)
            .filter(|v| v.value("has_audio").and_then(Value::as_bool) == Some(true))
            .and_then(|v| Some(Footage::new(place(&v).or_else(|| imported_from(&v))?, &v)));
        file.map_or_else(Self::default, Self::of_footage)
    }

    /// The sound of the file at `path`, as a layer of it has it.
    #[cfg(any(windows, target_vendor = "apple"))]
    pub(crate) fn of_file(path: PathBuf) -> Self {
        Self::of_footage(Footage::at(path))
    }

    fn of_footage(file: Footage) -> Self {
        Self {
            cache: None,
            live: None,
            was_held: None,
            alone: Vec::new(),
            tracks: vec![Track {
                input: Input::File(file),
                kernel: None,
                timing: LayerTiming::default(),
                remap: None,
                loudness: Loudness::default(),
                glides: None,
                effects: crate::audio_fx::Rack::default(),
                late: false,
                whose: None,
            }],
        }
    }

    pub fn with_cache(mut self, cache: Option<Arc<ConformedAudio>>) -> Self {
        self.set_cache(cache);
        self
    }

    fn set_cache(&mut self, cache: Option<Arc<ConformedAudio>>) {
        for track in &mut self.tracks {
            if let Input::Comp(nested) = &mut track.input {
                nested.mix.set_cache(cache.clone());
            }
        }
        self.cache = cache;
    }

    /// Probe enabled sources on the preview producer, before the first seek.
    pub(crate) fn prepare_sources(&mut self, rate: u32) {
        for track in &mut self.tracks {
            track.effects.prepare(rate);
            if let Input::Comp(nested) = &mut track.input {
                nested.mix.prepare_sources(rate);
            }
            if track.late {
                if let Input::File(footage) = &mut track.input {
                    footage.aside = Some(aside::Aside::default());
                }
                continue;
            }
            if track.input.open(self.cache.as_deref()).is_err() {
                continue;
            }
            let source_rate = track.input.rate(rate);
            if track.remap.is_none() {
                let step = source_step(track.timing, source_rate, rate);
                if (step.abs() - 1.0).abs() > 1e-9 {
                    track.kernel = Some(Sinc::new((1.0 / step.abs()).min(1.0)));
                }
            }
            let at = track.timing.in_point.min(track.timing.out_point);
            let first = track.source_seconds(at) * source_rate;
            if track.input.file().is_some() {
                let _ = track.input.read(first.max(0.0) as u64, 1, rate);
            }
        }
    }

    /// A number for what it sounds like, before anything of it is rendered: the same of
    /// two snapshots, whichever thread took them when, unless an edit between them is
    /// heard.
    pub fn content(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut h = std::hash::DefaultHasher::new();
        for t in &self.tracks {
            match &t.input {
                Input::File(f) => (0, &f.path, format!("{:?}", f.sound)).hash(&mut h),
                Input::Comp(n) => (1, n.mix.content(), n.duration()).hash(&mut h),
                Input::Silence => 2.hash(&mut h),
            }
            let remap = t.remap.as_ref().map(Remap::content);
            let moves = format!("{:?} {:?}", t.timing, t.loudness);
            (moves, remap, t.effects.content()).hash(&mut h);
        }
        h.finish()
    }

    /// Whether the composition contains at least one enabled audio source.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Render a consecutive block. The start is a sample index on the composition clock.
    /// Samples retain floating-point headroom until the device or encoder boundary.
    pub fn render(
        &mut self,
        start: i64,
        rate: u32,
        out: &mut [[f32; 2]],
    ) -> Result<(), MediaError> {
        out.fill([0.0; 2]);
        if let Some(live) = self.live.clone() {
            return self.render_live(&live, start, rate, out);
        }
        for track in &mut self.tracks {
            if track.late {
                track.come_and_go(start, rate, self.cache.as_ref());
            }
            track.add(start, rate, out, self.cache.as_deref())?;
        }
        Ok(())
    }

    /// As [`AudioMix::render`], one track after the other: with what is held, and how loud each
    /// of them is.
    fn render_live(
        &mut self,
        live: &Live,
        start: i64,
        rate: u32,
        out: &mut [[f32; 2]],
    ) -> Result<(), MediaError> {
        let held = live.held();
        let before = std::mem::replace(&mut self.was_held, held.clone());
        let moved = before != held;
        let mut own = std::mem::take(&mut self.alone);
        let mut rest = &mut self.tracks[..];
        while let Some(first) = rest.first() {
            let of = first.whose.as_ref().map(|w| w.track.clone());
            let same = |t: &Track| t.whose.as_ref().map(|w| &w.track) == of.as_ref();
            let n = rest.iter().take_while(|t| same(t)).count();
            let (these, others) = std::mem::take(&mut rest).split_at_mut(n);
            rest = others;
            own.clear();
            own.resize(out.len(), [0.0; 2]);
            for track in these {
                if track.late {
                    track.come_and_go(start, rate, self.cache.as_ref());
                }
                let with = |held: &Option<live::Held>| {
                    let (held, whose) = held.as_ref().zip(track.whose.as_ref())?;
                    whose.with(held, &track.loudness)
                };
                let (now, then) = (with(&held), with(&before));
                if moved && (now.is_some() || then.is_some()) {
                    let from = then.unwrap_or_else(|| track.loudness.clone());
                    let long = out.len();
                    track.glides = Some(Glide { from, long });
                }
                let was = now.map(|now| std::mem::replace(&mut track.loudness, now));
                let added = track.add(start, rate, &mut own, self.cache.as_deref());
                track.glides = None;
                if let Some(was) = was {
                    track.loudness = was;
                }
                added?;
            }
            live.heard(of.as_ref(), &own);
            for (sum, frame) in out.iter_mut().zip(&own) {
                sum[0] += frame[0];
                sum[1] += frame[1];
            }
        }
        live.heard(None, out);
        self.alone = own;
        Ok(())
    }

    /// Somebody mixes while it is heard ([`Live`]).
    pub fn with_live(mut self, live: Arc<Live>) -> Self {
        // (One that is made while something is held goes on from there.)
        self.was_held = live.held();
        self.live = Some(live);
        self
    }
}

/// How loud a track is `i` frames into the block, at `own` of its own time and `mix` of the mix's.
fn gain(
    (loudness, glides): (&Loudness, Option<&Glide>),
    i: usize,
    own: Time,
    mix: Time,
) -> [f32; 2] {
    let now = loudness.at(own, mix);
    let Some(glide) = glides else {
        return now;
    };
    let from = glide.from.at(own, mix);
    let t = i as f32 / glide.long.max(1) as f32;
    [0, 1].map(|c| from[c] + (now[c] - from[c]) * t)
}

impl Track {
    fn add(
        &mut self,
        start: i64,
        rate: u32,
        out: &mut [[f32; 2]],
        cache: Option<&ConformedAudio>,
    ) -> Result<(), MediaError> {
        let first_at = |time: Time| {
            (i128::from(time.0) * i128::from(rate) + i128::from(Time::FLICKS_PER_SECOND) - 1)
                .div_euclid(i128::from(Time::FLICKS_PER_SECOND)) as i64
        };
        let offset = |time| (first_at(time) - start).clamp(0, out.len() as i64) as usize;
        let a = offset(self.timing.in_point.min(self.timing.out_point));
        let b = offset(self.timing.out_point.max(self.timing.in_point));
        if a >= b {
            return Ok(());
        }
        if let Input::File(footage) = &mut self.input
            && footage.is_missing()
        {
            return Ok(());
        }
        self.input.open(cache)?;
        if self.remap.is_some() {
            return self.add_remapped(start, rate, out, (a, b));
        }
        let src_rate = self.input.rate(rate);
        if self.effects.listens() {
            self.listen(rate)?;
        }
        let layer_time = |i| {
            self.timing
                .layer_time(sample_to_time(start + i as i64, rate))
        };
        let step = source_step(self.timing, src_rate, rate);
        let (head, step) = if self.effects.reverse {
            let mirror = first_at(self.timing.in_point) + first_at(self.timing.out_point) - 1;
            let time = sample_to_time(mirror - start - a as i64, rate);
            (self.timing.layer_time(time).as_seconds() * src_rate, -step)
        } else {
            (layer_time(a).as_seconds() * src_rate, step)
        };
        self.effects.begin(
            start + a as i64,
            start + b as i64,
            rate,
            (head / src_rate, step * f64::from(rate) / src_rate),
        );
        // (Some effects are late: they get what comes so much earlier.)
        let head = head + self.effects.late(rate) as f64 * step;
        let warm_up = self.effects.warm_up(rate);
        let from = head - warm_up as f64 * step;
        let tail = head + (b - a - 1) as f64 * step;
        let aligned = (step.abs() - 1.0).abs() < 1e-9 && (head - head.round()).abs() < 1e-5;
        let kernel = if matches!(self.input, Input::Silence) || aligned {
            None
        } else {
            let cutoff = (1.0 / step.abs()).min(1.0);
            if self.kernel.as_ref().is_none_or(|k| k.cutoff != cutoff) {
                self.kernel = Some(Sinc::new(cutoff));
            }
            self.kernel.as_ref()
        };
        let radius = kernel.map_or(0, |k| k.radius as u64);
        let base = (from.min(tail).max(0.0).floor() as u64).saturating_sub(radius);
        let last = from.max(tail).ceil() as u64 + radius + 1;
        let channels = self.input.channels();
        let data = if from.max(tail) >= 0. {
            self.input.read(base, last - base, rate)?
        } else {
            &[][..]
        };
        let frames = data.len() / channels;
        let gain_at = |i| {
            let time = sample_to_time(start + i as i64, rate);
            gain(
                (&self.loudness, self.glides.as_ref()),
                i,
                layer_time(i),
                time,
            )
        };
        let moves = self.loudness.moves() || self.glides.is_some();
        // What of the source is `n` samples after the first.
        let at = |n: f64| {
            let pos = head + n * step - base as f64;
            if frames == 0 || pos < -1e-5 || pos >= frames as f64 {
                [0.0; 2]
            } else if let Some(k) = kernel {
                k.sample(data, channels, pos.max(0.0))
            } else {
                let frame = (pos.round() as usize).min(frames - 1) * channels;
                [data[frame], data[frame + 1.min(channels - 1)]]
            }
        };
        for n in (1..=warm_up).rev() {
            let before = at(-(n as f64));
            self.effects.process(before, rate, || layer_time(a));
        }
        // Evaluate keyframes at short block boundaries, then ramp in linear gain.
        for offset in (a..b).step_by(32) {
            let end = (offset + 32).min(b);
            let from = gain_at(offset);
            let to = if moves { gain_at(end) } else { from };
            for (i, dst) in out[offset..end].iter_mut().enumerate() {
                let sample = at((offset + i - a) as f64);
                let sample = self
                    .effects
                    .process(sample, rate, || layer_time(offset + i));
                let t = i as f32 / (end - offset) as f32;
                for c in 0..2 {
                    dst[c] += sample[c] * (from[c] + (to[c] - from[c]) * t);
                }
            }
        }
        Ok(())
    }
}

impl Track {
    /// What the recording sounds like when nobody speaks, for the effects that need it: of all of
    /// it that is heard here.
    fn listen(&mut self, rate: u32) -> Result<(), MediaError> {
        let ends = [self.timing.in_point, self.timing.out_point].map(|t| self.source_seconds(t));
        let part = (ends[0].min(ends[1]).max(0.0), ends[0].max(ends[1]));
        let key = match &self.input {
            Input::File(footage) => Some(footage.print_key(part)),
            _ => None,
        };
        if let Some(print) = key.as_ref().and_then(Print::known) {
            self.effects.learn(&print);
            return Ok(());
        }
        let own = self.input.rate(rate);
        let channels = self.input.channels();
        let mut heard = Vec::new();
        for (from, long) in Print::moments(part) {
            let (first, many) = ((from * own) as u64, (long * own) as u64);
            heard.push(stereo(self.input.read(first, many, rate)?, channels, None));
        }
        let print = Print::of(&heard, own.round() as u32).unwrap_or_default();
        self.effects.learn(&match key {
            Some(key) => print.keep(key),
            None => Arc::new(print),
        });
        Ok(())
    }
}

/// Two of the channels of interleaved samples: the first ones, or those that are named.
fn stereo(samples: &[f32], channels: usize, pick: Option<[usize; 2]>) -> Vec<[f32; 2]> {
    let two = pick.unwrap_or([0, 1]).map(|c| c.min(channels.max(1) - 1));
    let frames = samples.chunks_exact(channels.max(1));
    frames.map(|frame| two.map(|c| frame[c])).collect()
}

fn duration_of(stage: &Stage, comp: &PrimPath) -> Time {
    if stage
        .prim(comp)
        .is_some_and(|v| v.is_a(&bae_model::PrimType::SEQUENCE))
    {
        let source = bae_edit::query::source(stage, comp);
        return source.and_then(|s| s.duration).unwrap_or(Time::MAX);
    }
    stage
        .prim(comp)
        .and_then(|v| v.value("duration"))
        .and_then(Value::as_time)
        .unwrap_or(Time::MAX)
}

/// The composition a pre-comp layer shows.
fn precomp(stage: &Stage, layer: &PrimPath) -> Option<PrimPath> {
    let view = stage.prim(layer)?;
    if view.value("kind")?.as_str()? != "pre_comp" {
        return None;
    }
    comp_item(stage, view.value("source")?.as_prim_ref()?)
}

/// `item` if it is a composition or a sequence.
fn comp_item(stage: &Stage, item: &PrimPath) -> Option<PrimPath> {
    use bae_model::PrimType;
    let view = stage.prim(item)?;
    let mixed = view.is_a(&PrimType::COMP) || view.is_a(&PrimType::SEQUENCE);
    mixed.then(|| item.clone())
}

fn source_step(timing: LayerTiming, source_rate: f64, output_rate: u32) -> f64 {
    let second = timing.start_time + Time::from_seconds(1.0);
    timing.layer_time(second).as_seconds() * source_rate / f64::from(output_rate)
}

fn db_gain(db: f64) -> f32 {
    10.0_f32.powf(db as f32 / 20.0)
}

#[test]
fn tone_on_a_silent_layer_plays_seeks_and_bypasses() {
    use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time};
    use serde_json::json;
    let mut stage = Stage::new();
    let reg = CommandRegistry::with_builtins();
    let user = AuthorId::new("user:test").unwrap();
    let run = |stage: &mut Stage, id: &str, params| {
        reg.execute(stage, &user, id, params).unwrap();
    };
    let layer = "/comp/layers/solid";
    let tone = "/comp/layers/solid/effects/tone";
    for (path, ty) in [
        ("/comp", "Comp"),
        ("/comp/layers", "Folder"),
        (layer, "Layer"),
        ("/comp/layers/solid/effects", "Folder"),
        (tone, "Effect"),
    ] {
        run(
            &mut stage,
            "prim.create",
            json!({"path":path,"prim_type":ty}),
        );
    }
    let set = |stage: &mut Stage, path: &str, key: &str, v: bae_model::Value| {
        run(stage, "attr.set", json!({"path":path,"attr":key,"value":v}));
    };
    set(
        &mut stage,
        "/comp",
        "duration",
        bae_model::Value::Time(Time::from_seconds(1.)),
    );
    set(
        &mut stage,
        tone,
        "match_name",
        bae_model::Value::String("ADBE Aud Tone".into()),
    );
    let comp = PrimPath::new("/comp").unwrap();
    let mut mix = AudioMix::from_stage(&stage, &comp);
    let mut first = [[0.; 2]; 64];
    mix.render(0, 48000, &mut first).unwrap();
    assert!(first.iter().any(|s| s[0].abs() > 0.05));
    let mut seeked = [[0.; 2]; 32];
    mix.render(18, 48000, &mut seeked).unwrap();
    for (sample, expected) in seeked.iter().zip(&first[18..50]) {
        assert!((sample[0] - expected[0]).abs() < 0.00001);
    }
    set(&mut stage, tone, "enabled", bae_model::Value::Bool(false));
    assert!(AudioMix::from_stage(&stage, &comp).is_empty());
}

/// A pre-comp layer that shows other media in its comp (an Essential
/// Property) plays that media's sound, the other layers the comp's own.
#[test]
fn replaced_media_brings_its_own_sound() {
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;
    let mut stage = Stage::new();
    let reg = CommandRegistry::with_builtins();
    let user = AuthorId::new("user:test").unwrap();
    let mut run = |id: &str, params| {
        reg.execute(&mut stage, &user, id, params).unwrap();
    };
    for comp in ["/red", "/blue", "/slot", "/main", "/plain"] {
        run("prim.create", json!({"path": comp, "prim_type": "Comp"}));
        let layers = format!("{comp}/layers");
        run(
            "prim.create",
            json!({"path": layers, "prim_type": "Folder"}),
        );
        let layer = format!("{comp}/layers/l");
        run("prim.create", json!({"path": layer, "prim_type": "Layer"}));
    }
    for (path, ty) in [
        ("/blue/layers/l/effects", "Folder"),
        ("/blue/layers/l/effects/tone", "Effect"),
        ("/slot/essential", "Folder"),
        ("/slot/essential/P", "EssentialProperty"),
    ] {
        run("prim.create", json!({"path": path, "prim_type": ty}));
    }
    let item = |path: &str| Value::PrimRef(PrimPath::new(path).unwrap());
    let kind = Value::Enum("pre_comp".into());
    for (path, attr, value) in [
        (
            "/blue/layers/l/effects/tone",
            "match_name",
            Value::String("ADBE Aud Tone".into()),
        ),
        ("/slot/layers/l", "kind", kind.clone()),
        ("/slot/layers/l", "source", item("/red")),
        ("/slot/essential/P", "target", item("/slot/layers/l")),
        (
            "/slot/essential/P",
            "target_attr",
            Value::String("source".into()),
        ),
        ("/main/layers/l", "kind", kind.clone()),
        ("/main/layers/l", "source", item("/slot")),
        ("/main/layers/l", "essential:P", item("/blue")),
        ("/plain/layers/l", "kind", kind),
        ("/plain/layers/l", "source", item("/slot")),
    ] {
        run(
            "attr.set",
            json!({"path": path, "attr": attr, "value": value}),
        );
    }
    let silent =
        |comp: &str| AudioMix::from_stage(&stage, &PrimPath::new(comp).unwrap()).is_empty();
    assert!(!silent("/main"));
    assert!(silent("/plain"));
}

/// Only the soloed layers are heard, in a nested comp its own; without solo all of
/// them, nested ones too (AE 26.2.1's export with Solo Switches at All Off).
#[test]
fn solos_count_unless_told_not_to() {
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;
    let mut stage = Stage::new();
    let reg = CommandRegistry::with_builtins();
    let user = AuthorId::new("user:test").unwrap();
    let mut run = |id: &str, params| {
        reg.execute(&mut stage, &user, id, params).unwrap();
    };
    for comp in ["/in", "/out"] {
        run("prim.create", json!({"path": comp, "prim_type": "Comp"}));
        let layers = format!("{comp}/layers");
        run(
            "prim.create",
            json!({"path": layers, "prim_type": "Folder"}),
        );
        for name in ["a", "b"] {
            let layer = format!("{comp}/layers/{name}");
            for (path, ty) in [
                (layer.clone(), "Layer"),
                (format!("{layer}/effects"), "Folder"),
                (format!("{layer}/effects/tone"), "Effect"),
            ] {
                run("prim.create", json!({"path": path, "prim_type": ty}));
            }
            let tone = Value::String("ADBE Aud Tone".into());
            for (path, attr, value) in [
                (format!("{layer}/effects/tone"), "match_name", tone),
                (layer.clone(), "solo", Value::Bool(name == "a")),
            ] {
                run(
                    "attr.set",
                    json!({"path": path, "attr": attr, "value": value}),
                );
            }
        }
    }
    let pre = "/out/layers/pre";
    run("prim.create", json!({"path": pre, "prim_type": "Layer"}));
    for (attr, value) in [
        ("kind", Value::Enum("pre_comp".into())),
        ("source", Value::PrimRef(PrimPath::new("/in").unwrap())),
        ("solo", Value::Bool(true)),
    ] {
        run(
            "attr.set",
            json!({"path": pre, "attr": attr, "value": value}),
        );
    }
    fn heard(mix: &AudioMix) -> usize {
        let of = |t: &Track| match &t.input {
            Input::Comp(nested) => heard(&nested.mix),
            _ => 1,
        };
        mix.tracks.iter().map(of).sum()
    }
    let out = PrimPath::new("/out").unwrap();
    let mix = |solo| heard(&AudioMix::with_solo(&stage, &out, &|_| None, solo));
    assert_eq!([mix(true), mix(false)], [2, 4]);
}
