//! Stereo composition mix, shared by the preview device and file encoders.
//! A pre-comp layer's sound is its composition's mix; Time Remap and Time
//! Stretch change a layer's speed and pitch together, as in AE.
mod ahead;
mod clips;
pub use clips::{level_at, level_curve};
mod live;
pub use live::{Held, Knob, Live};
mod loudness;
mod nested;
pub(crate) mod opening;
mod remap;
mod sinc;
use loudness::Loudness;
use nested::Nested;
use remap::Remap;
use sinc::Sinc;

use crate::conform::ConformedAudio;
use crate::item_sound::{ItemSound, Samples};
use bae_anim::LayerTiming;
use bae_model::{PrimPath, PrimView, Stage, Time, Value, essential};
use std::path::PathBuf;
use std::sync::Arc;

use crate::audio::{footage_with_sound, imported_from, layer_footage, sample_to_time};
use crate::{AudioInfo, AudioSource, FileAudio, MediaError};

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
    /// is closed again after that ([`opening`]).
    late: bool,
    goes: Goes,
    /// Of a sequence: which clip and which track it is of. (Those of one track follow each other.)
    whose: Option<live::Whose>,
}

/// How it goes with the file of a track.
#[derive(Clone, Copy, Default)]
struct Goes {
    /// It could not be read: where it plays it is left out.
    failed: bool,
    /// It was read since it was opened.
    heard: bool,
    /// It should be heard and is not there yet; that was said.
    waits: bool,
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
    file: Option<Open>,
    /// Somebody opens it: what comes of that is waiting in [`opening::Opened`], or will be.
    asked: bool,
    sound: ItemSound,
    joined: Vec<f32>,
    /// Only these of its channels, left and right, and them read last.
    pick: Option<[usize; 2]>,
    picked: Vec<f32>,
}

/// An open file.
enum Open {
    /// Decoded as it is mixed: into a file, that is as good.
    Here(Box<FileAudio>),
    /// Decoded by threads, for what plays.
    Ahead(ahead::Ahead),
}

impl Open {
    fn info(&self) -> &AudioInfo {
        match self {
            Open::Here(file) => AudioSource::info(&**file),
            Open::Ahead(file) => Samples::info(file),
        }
    }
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
            asked: false,
            sound: ItemSound::default(),
            joined: Vec::new(),
            pick: None,
            picked: Vec::new(),
        }
    }

    /// It is opened again when it is needed.
    fn close(&mut self) {
        self.file = None;
        self.joined = Vec::new();
        self.picked = Vec::new();
    }
}

impl Input {
    /// `false`: it plays, and the file is on its way. Nothing waits for that here.
    fn open(&mut self, files: Files<'_>) -> Result<bool, MediaError> {
        let Input::File(footage) = self else {
            return Ok(true);
        };
        if footage.file.is_some() {
            return Ok(true);
        }
        let file = match files.opened.take(&footage.path) {
            Some(came) => {
                footage.asked = false;
                came?
            }
            None if footage.asked && files.threads.is_some() => return Ok(false),
            None => ConformedAudio::open_source(files.cache, &footage.path)?,
        };
        footage.file = Some(match files.threads {
            Some(threads) => Open::Ahead(ahead::Ahead::new(file, threads)),
            None => Open::Here(Box::new(file)),
        });
        Ok(true)
    }

    /// Its file, once it is open.
    fn file(&self) -> Option<&Open> {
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
                let data = match file {
                    Open::Here(file) => sound.read(&mut **file, joined, start, count)?,
                    Open::Ahead(file) => sound.read(file, joined, start, count)?,
                };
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

/// Which switches of the layers count in a mix (Render Settings ▸ Solo Switches, Guide
/// Layers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switches {
    /// Else it is as if no layer were soloed, in the nested comps either.
    pub solo: bool,
    /// The comp's own guide layers are heard, as in a preview. Those of the comps in it
    /// never are (AE 26.2.1).
    pub guides: bool,
}

impl Switches {
    /// What one hears of the comp one is in.
    pub const PREVIEW: Self = Self {
        solo: true,
        guides: true,
    };
    /// What another comp hears of it.
    pub const NESTED: Self = Self {
        solo: true,
        guides: false,
    };
}

/// A snapshot of layer switches, trims, stretch and stereo dB automation.
/// Each instance owns independent streaming decoders.
#[derive(Default)]
pub struct AudioMix {
    cache: Option<Arc<ConformedAudio>>,
    /// Files opened ahead of their time, those of the mixes in it, too.
    opened: Arc<opening::Opened>,
    /// It plays: files are decoded ahead, and one that cannot be read is silent
    /// instead of all of it.
    threads: Option<Arc<ahead::Threads>>,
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
        Self::with_switches(stage, comp, place, Switches::PREVIEW)
    }

    /// [`AudioMix::with_files`], the layers' switches used as `switches` says.
    pub fn with_switches(
        stage: &Stage,
        comp: &PrimPath,
        place: Place<'_>,
        switches: Switches,
    ) -> Self {
        Self::nested(stage, comp, &[], (place, switches), &mut Vec::new())
    }

    /// [`AudioMix::with_files`] of a comp inside those of `outer`; `media`:
    /// its layers that show other media there (Essential Properties).
    fn nested(
        stage: &Stage,
        comp: &PrimPath,
        media: &[(PrimPath, PrimPath)],
        (place, switches): (Place<'_>, Switches),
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
            true => Self::clips_of(stage, comp, (place, switches), outer),
            false => Self::layers_of(stage, comp, media, (place, switches), outer),
        };
        outer.pop();
        mix
    }

    fn layers_of(
        stage: &Stage,
        comp: &PrimPath,
        media: &[(PrimPath, PrimPath)],
        (place, switches): (Place<'_>, Switches),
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
                    let within = Switches {
                        guides: false,
                        ..switches
                    };
                    let mix = Self::nested(stage, &source, &inner, (place, within), outer);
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
                    (
                        switches.solo && flag(l, "solo", false),
                        flag(l, "guide", false),
                    ),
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
                        goes: Goes::default(),
                        whose: None,
                    },
                ))
            })
            .collect();
        if tracks.iter().any(|((solo, _), _)| *solo) {
            tracks.retain(|((solo, _), _)| *solo);
        }
        // (A soloed guide layer silences the others all the same.)
        tracks.retain(|((_, guide), _)| switches.guides || !guide);
        Self {
            tracks: tracks.into_iter().map(|(_, t)| t).collect(),
            ..Self::default()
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
            tracks: vec![Track {
                input: Input::File(file),
                kernel: None,
                timing: LayerTiming::default(),
                remap: None,
                loudness: Loudness::default(),
                glides: None,
                effects: crate::audio_fx::Rack::default(),
                late: false,
                goes: Goes::default(),
                whose: None,
            }],
            ..Self::default()
        }
    }

    pub fn with_cache(mut self, cache: Option<Arc<ConformedAudio>>) -> Self {
        self.set_cache(cache);
        self
    }

    fn set_cache(&mut self, cache: Option<Arc<ConformedAudio>>) {
        self.share(cache, self.opened.clone(), self.threads.clone());
    }

    /// The mixes in it have what it has.
    fn share(
        &mut self,
        cache: Option<Arc<ConformedAudio>>,
        opened: Arc<opening::Opened>,
        threads: Option<Arc<ahead::Threads>>,
    ) {
        for track in &mut self.tracks {
            if let Input::Comp(nested) = &mut track.input {
                let (cache, opened) = (cache.clone(), opened.clone());
                nested.mix.share(cache, opened, threads.clone());
            }
        }
        (self.cache, self.opened, self.threads) = (cache, opened, threads);
    }

    /// For the preview's producer, before the first seek: what does not need the files.
    pub(crate) fn prepare(&mut self, rate: u32) {
        let threads = Some(ahead::Threads::new());
        self.share(self.cache.clone(), self.opened.clone(), threads);
        self.prepare_effects(rate);
    }

    fn prepare_effects(&mut self, rate: u32) {
        for track in &mut self.tracks {
            track.effects.prepare(rate);
            if let Input::Comp(nested) = &mut track.input {
                nested.mix.prepare_effects(rate);
            }
        }
    }

    /// It is played again, from another place: what could not be read then may be there now.
    pub(crate) fn try_again(&mut self) {
        for track in &mut self.tracks {
            track.goes.failed = false;
            if let Input::Comp(nested) = &mut track.input {
                nested.mix.try_again();
            }
        }
    }

    /// Somebody may change it while it is heard: then little of it waits for the device.
    pub(crate) fn is_mixed(&self) -> bool {
        self.live.is_some()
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
        let files = Files {
            cache: self.cache.as_deref(),
            opened: &self.opened,
            threads: self.threads.as_ref(),
        };
        for track in &mut self.tracks {
            track.play(start, rate, out, files)?;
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
        let files = Files {
            cache: self.cache.as_deref(),
            opened: &self.opened,
            threads: self.threads.as_ref(),
        };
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
                let added = track.play(start, rate, &mut own, files);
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

/// Where a mix gets its files from.
#[derive(Clone, Copy)]
struct Files<'a> {
    cache: Option<&'a ConformedAudio>,
    opened: &'a opening::Opened,
    threads: Option<&'a Arc<ahead::Threads>>,
}

impl Track {
    /// Adds it to `out`. Where it plays, one that cannot be read is left out from then on and the
    /// others play on. (It would be tried again for every block.)
    fn play(
        &mut self,
        start: i64,
        rate: u32,
        out: &mut [[f32; 2]],
        files: Files<'_>,
    ) -> Result<(), MediaError> {
        if self.late && self.goes.heard {
            self.leave(sample_to_time(start, rate), files.opened);
        }
        if self.goes.failed {
            return Ok(());
        }
        match self.add(start, rate, out, files) {
            Err(error) if files.threads.is_some() => {
                self.goes.failed = true;
                tracing::warn!(%error, "a sound of the preview cannot be read and is left out");
                Ok(())
            }
            done => done,
        }
    }

    fn add(
        &mut self,
        start: i64,
        rate: u32,
        out: &mut [[f32; 2]],
        files: Files<'_>,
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
        if !self.input.open(files)? {
            if !std::mem::replace(&mut self.goes.waits, true)
                && let Input::File(footage) = &self.input
            {
                tracing::warn!("silent until it is open: {}", footage.path.display());
            }
            return Ok(());
        }
        (self.goes.heard, self.goes.waits) = (true, false);
        if self.remap.is_some() {
            return self.add_remapped(start, rate, out, (a, b));
        }
        let src_rate = self.input.rate(rate);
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
        let base = (head.min(tail).max(0.0).floor() as u64).saturating_sub(radius);
        let last = head.max(tail).ceil() as u64 + radius + 1;
        let channels = self.input.channels();
        let data = if head.max(tail) >= 0. {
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
        // Evaluate keyframes at short block boundaries, then ramp in linear gain.
        for offset in (a..b).step_by(32) {
            let end = (offset + 32).min(b);
            let from = gain_at(offset);
            let to = if moves { gain_at(end) } else { from };
            for (i, dst) in out[offset..end].iter_mut().enumerate() {
                let pos = head + (offset + i - a) as f64 * step - base as f64;
                let sample = if frames == 0 || pos < -1e-5 || pos >= frames as f64 {
                    [0.0; 2]
                } else if let Some(k) = kernel {
                    k.sample(data, channels, pos.max(0.0))
                } else {
                    let frame = (pos.round() as usize).min(frames - 1) * channels;
                    [data[frame], data[frame + 1.min(channels - 1)]]
                };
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

/// The comps "/in" and "/out", each of two layers with a tone, a and b; "/in" is in "/out",
/// as its layer pre. With the switches `on` (layer, attribute).
#[cfg(test)]
fn tones(on: &[(&str, &str)]) -> Stage {
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;
    let mut stage = Stage::new();
    let reg = CommandRegistry::with_builtins();
    let user = AuthorId::new("user:test").unwrap();
    let mut run = |id: &str, params| {
        reg.execute(&mut stage, &user, id, params).unwrap();
    };
    let set = |path: &str, attr: &str, value| json!({"path": path, "attr": attr, "value": value});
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
            let effect = format!("{layer}/effects/tone");
            run("attr.set", set(&effect, "match_name", tone));
        }
    }
    let pre = "/out/layers/pre";
    run("prim.create", json!({"path": pre, "prim_type": "Layer"}));
    let shown = Value::PrimRef(PrimPath::new("/in").unwrap());
    run("attr.set", set(pre, "kind", Value::Enum("pre_comp".into())));
    run("attr.set", set(pre, "source", shown));
    for (layer, attr) in on {
        run("attr.set", set(layer, attr, Value::Bool(true)));
    }
    stage
}

/// How many tones are heard in "/out".
#[cfg(test)]
fn heard(stage: &Stage, switches: Switches) -> usize {
    fn count(mix: &AudioMix) -> usize {
        let of = |t: &Track| match &t.input {
            Input::Comp(nested) => count(&nested.mix),
            _ => 1,
        };
        mix.tracks.iter().map(of).sum()
    }
    let out = PrimPath::new("/out").unwrap();
    count(&AudioMix::with_switches(stage, &out, &|_| None, switches))
}

/// Only the soloed layers are heard, in a nested comp its own; without solo all of
/// them, nested ones too (AE 26.2.1's export with Solo Switches at All Off).
#[test]
fn solos_count_unless_told_not_to() {
    let stage = tones(&["/in/layers/a", "/out/layers/a", "/out/layers/pre"].map(|l| (l, "solo")));
    let with = |solo| {
        let switches = Switches {
            solo,
            ..Switches::PREVIEW
        };
        heard(&stage, switches)
    };
    assert_eq!([with(true), with(false)], [2, 4]);
}

/// Like the picture of a guide layer (AE 26.2.1, exports of sound): heard in its own comp
/// only, in an export with Guide Layers at Current Settings alone. Soloed, it silences the
/// others where it is not heard itself.
#[test]
fn guide_layers_are_heard_in_their_own_comp_only() {
    let both = |on: &[(&str, &str)]| {
        let stage = tones(on);
        [Switches::PREVIEW, Switches::NESTED].map(|s| heard(&stage, s))
    };
    assert_eq!(both(&[]), [4, 4]);
    assert_eq!(both(&[("/out/layers/a", "guide")]), [4, 3]);
    assert_eq!(both(&[("/in/layers/a", "guide")]), [3, 3]);
    assert_eq!(both(&[("/out/layers/pre", "guide")]), [4, 2]);
    let soloed = [("/out/layers/a", "guide"), ("/out/layers/a", "solo")];
    assert_eq!(both(&soloed), [1, 0]);
}
