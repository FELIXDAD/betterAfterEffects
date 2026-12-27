//! An edit, whatever file it came from: sequences of tracks of clips, with
//! transitions, markers and keyframes. The Premiere, Final Cut Pro XML and
//! OpenTimelineIO readers all make this, and everything made of an edit (a
//! comp now, the edit workspace later) starts from it, so it keeps what the
//! file says rather than what a comp can show.
//!
//! - Times are [`Time`]s (flicks). A clip's place is sequence time; what it
//!   shows ([`Clip::source_in`], its keys and markers) is source time, 0 at
//!   the first frame of the media.
//! - Points are fractions of a frame, as Premiere keeps them: a position of
//!   the sequence's, an anchor point, mask or effect point of the picture's.
//!   Their speeds are of the same fractions.
//! - Percent, degrees and dB are as the applications show them.
//! - `raw`: what the file has of something, as it is there, where not all of
//!   it is understood ([`crate::prproj`] says how). It is for writing it back.

use bae_model::{FrameRate, Time};

/// Everything a timeline file holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timeline {
    pub name: String,
    pub sources: Vec<Source>,
    pub sequences: Vec<Sequence>,
    /// What could not be read, of the file as a whole.
    pub notes: Vec<Note>,
}

impl Timeline {
    /// The sequences no other one of the file shows: what an editor works in.
    pub fn top_sequences(&self) -> Vec<usize> {
        let nested = |i: usize| {
            self.sequences
                .iter()
                .enumerate()
                .any(|(outer, s)| outer != i && s.clips().any(|c| self.nested_in(c) == Some(i)))
        };
        (0..self.sequences.len()).filter(|i| !nested(*i)).collect()
    }

    /// Premiere and its files count the in and out point of a clip that runs
    /// backwards from the end of what it shows; here they are the source's.
    /// The same step leads there and back.
    pub(crate) fn turn_backwards(&mut self) {
        let long = self.sources.iter().map(|s| match s.kind {
            SourceKind::Sequence(i) => self.sequences.get(i).map(Sequence::duration),
            SourceKind::Media => s.duration,
            _ => None,
        });
        let long: Vec<Option<Time>> = long.collect();
        for t in self
            .sequences
            .iter_mut()
            .flat_map(|s| s.video.iter_mut().chain(&mut s.audio))
        {
            for c in t.clips.iter_mut().filter(|c| c.reverse) {
                if let Some(long) = c.source.and_then(|i| *long.get(i)?) {
                    (c.source_in, c.source_out) = (long - c.source_out, long - c.source_in);
                }
            }
        }
    }

    /// The sequence a clip shows, if it is a nested one.
    pub fn nested_in(&self, clip: &Clip) -> Option<usize> {
        match self.sources.get(clip.source?)?.kind {
            SourceKind::Sequence(i) => Some(i),
            _ => None,
        }
    }
}

/// Something that could not be read or has no counterpart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// What: an effect, a transition, a setting.
    pub what: String,
    /// What happened to it.
    pub detail: &'static str,
}

impl Note {
    pub fn new(what: impl Into<String>, detail: &'static str) -> Self {
        Note {
            what: what.into(),
            detail,
        }
    }
}

/// One item of the project panel that clips show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    pub name: String,
    /// The bins it is in, outermost first.
    pub bins: Vec<String>,
    pub kind: SourceKind,
    /// Where the file was, as the project has it.
    pub path: Option<String>,
    /// The same, from the project's folder.
    pub relative: Option<String>,
    pub size: Option<(u32, u32)>,
    pub pixel_aspect: Option<f64>,
    pub frame_rate: Option<FrameRate>,
    pub duration: Option<Time>,
    pub has_video: bool,
    pub has_audio: bool,
    /// Whether the picture has transparency, when the file says.
    pub alpha: Option<bool>,
    /// The timecode of the first frame.
    pub start_timecode: Time,
    pub markers: Vec<Marker>,
    pub raw: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum SourceKind {
    /// Footage with a length.
    #[default]
    Media,
    /// A picture that lasts as long as it is asked to.
    Still,
    /// One color, 0–1.
    Color([f64; 3]),
    /// Nothing to see, but effects on it apply.
    Transparent,
    /// Its effects apply to what is below.
    Adjustment,
    /// Another sequence of [`Timeline::sequences`].
    Sequence(usize),
    /// A comp of an After Effects project (Dynamic Link); `path` is the
    /// project's. Its id there is 0 when the file does not say.
    AeComp { comp: String, id: u32 },
    /// Made by the editing application (bars, a counting leader, titles and
    /// graphics, captions), with its name for it.
    Generated(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sequence {
    pub name: String,
    pub bins: Vec<String>,
    pub size: (u32, u32),
    pub pixel_aspect: f64,
    pub frame_rate: FrameRate,
    /// The timecode the sequence starts at.
    pub start_timecode: Time,
    pub mark_in: Option<Time>,
    pub mark_out: Option<Time>,
    /// The work area of its timeline.
    pub work_in: Option<Time>,
    pub work_out: Option<Time>,
    /// Samples a second.
    pub audio_rate: Option<u32>,
    /// The bottom one (V1) first.
    pub video: Vec<Track>,
    pub audio: Vec<Track>,
    /// Captions: when each is there, and all else in `raw` of its track.
    pub captions: Vec<Track>,
    pub markers: Vec<Marker>,
    /// A multi-camera source sequence.
    pub multicam: bool,
    pub notes: Vec<Note>,
    /// The effects of the sequence itself.
    pub raw: Option<String>,
}

impl Default for Sequence {
    fn default() -> Self {
        Sequence {
            name: String::new(),
            bins: Vec::new(),
            size: (1920, 1080),
            pixel_aspect: 1.0,
            frame_rate: FrameRate::FPS_24,
            start_timecode: Time::ZERO,
            mark_in: None,
            mark_out: None,
            work_in: None,
            work_out: None,
            audio_rate: None,
            video: Vec::new(),
            audio: Vec::new(),
            captions: Vec::new(),
            markers: Vec::new(),
            multicam: false,
            notes: Vec::new(),
            raw: None,
        }
    }
}

impl Sequence {
    pub fn tracks(&self) -> impl Iterator<Item = &Track> {
        self.video.iter().chain(&self.audio)
    }

    pub fn clips(&self) -> impl Iterator<Item = &Clip> {
        self.tracks().flat_map(|t| &t.clips)
    }

    /// Where its last clip ends.
    pub fn duration(&self) -> Time {
        self.clips().map(|c| c.end).max().unwrap_or(Time::ZERO)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub name: String,
    /// Shown or heard: the eye, or not muted.
    pub enabled: bool,
    pub locked: bool,
    /// It moves along when others ripple.
    pub sync_lock: bool,
    /// The track's fader, dB (audio).
    pub level: Param,
    /// By start time.
    pub clips: Vec<Clip>,
    pub transitions: Vec<Transition>,
    pub notes: Vec<Note>,
    /// The effects of the whole track; of captions the track.
    pub raw: Option<String>,
}

impl Default for Track {
    fn default() -> Self {
        Track {
            name: String::new(),
            enabled: true,
            locked: false,
            sync_lock: true,
            level: Param::default(),
            clips: Vec::new(),
            transitions: Vec::new(),
            notes: Vec::new(),
            raw: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    /// Into [`Timeline::sources`].
    pub source: Option<usize>,
    pub start: Time,
    pub end: Time,
    /// The source time at `start`, and the one just past `end` (backwards:
    /// the last and the first).
    pub source_in: Time,
    pub source_out: Time,
    /// 1 is as it was shot.
    pub speed: f64,
    pub reverse: bool,
    /// Time Remapping: the clip's time (from `source_in` on, at `speed`) →
    /// source time. Empty when it is off.
    pub remap: Vec<RemapKey>,
    pub enabled: bool,
    /// Drawn to fill the sequence's frame at a scale of 100 %.
    pub scale_to_frame: bool,
    pub motion: Motion,
    /// Percent.
    pub opacity: Param,
    /// BAE's token (`multiply`); empty for Normal.
    pub blend_mode: &'static str,
    /// The masks of the clip's opacity.
    pub masks: Vec<Mask>,
    /// dB, both channels.
    pub level: Param,
    /// dB on top of it: Premiere's Audio Gain.
    pub gain: f64,
    /// Each channel's own level on top of it, dB.
    pub channel_levels: [Param; 2],
    /// In the order they apply.
    pub effects: Vec<Effect>,
    /// Which picture track of a multi-camera source it shows.
    pub camera: Option<usize>,
    pub frame_blending: FrameBlending,
    pub markers: Vec<Marker>,
    /// The channels of the source a sound clip plays; none: all, or the file
    /// does not say.
    pub channels: Vec<u32>,
    /// Clips with the same number are linked (picture and sound).
    pub link: Option<u32>,
    pub notes: Vec<Note>,
}

impl Default for Clip {
    fn default() -> Self {
        Clip {
            name: String::new(),
            source: None,
            start: Time::ZERO,
            end: Time::ZERO,
            source_in: Time::ZERO,
            source_out: Time::ZERO,
            speed: 1.0,
            reverse: false,
            remap: Vec::new(),
            enabled: true,
            scale_to_frame: false,
            motion: Motion::default(),
            opacity: Param::default(),
            blend_mode: "",
            masks: Vec::new(),
            level: Param::default(),
            gain: 0.0,
            channel_levels: Default::default(),
            effects: Vec::new(),
            camera: None,
            frame_blending: FrameBlending::Off,
            markers: Vec::new(),
            channels: Vec::new(),
            link: None,
            notes: Vec::new(),
        }
    }
}

impl Clip {
    /// Its level and gain together.
    pub fn loudness(&self) -> Param {
        if self.gain == 0.0 {
            return self.level.clone();
        }
        if self.level.is_default() {
            return Param::of(Value::Number(self.gain));
        }
        let more = |v: &Value| Value::Number(v.number().unwrap_or(0.0) + self.gain);
        self.level.clone().map(1.0, more)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameBlending {
    #[default]
    Off,
    Blend,
    OpticalFlow,
}

/// The clip's fixed Motion effect.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Motion {
    pub position: Param,
    pub anchor: Param,
    /// Percent; the height's when `scale_width` has its own.
    pub scale: Param,
    pub scale_width: Option<Param>,
    /// Degrees.
    pub rotation: Param,
    /// Percent cut off the left, top, right and bottom.
    pub crop: [Param; 4],
    pub anti_flicker: Param,
}

/// A value, or its keys. Neither: the application's default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Param {
    pub value: Option<Value>,
    pub keys: Vec<Key>,
}

impl Param {
    pub fn of(value: Value) -> Self {
        Param {
            value: Some(value),
            keys: Vec::new(),
        }
    }

    pub fn is_default(&self) -> bool {
        self.value.is_none() && self.keys.is_empty()
    }

    /// It, unless it is `usual` all the time.
    pub fn unless(self, usual: f64) -> Self {
        let same = |v: &Value| v.number().is_some_and(|n| (n - usual).abs() < 1e-6);
        let still = self.keys.iter().all(|k| same(&k.value));
        if still && self.value.as_ref().is_none_or(same) {
            return Param::default();
        }
        self
    }

    /// Every value of it changed (`rate`: how their speeds change with them).
    pub fn map(mut self, rate: f64, f: impl Fn(&Value) -> Value) -> Self {
        self.value = self.value.as_ref().map(&f);
        for k in &mut self.keys {
            k.value = f(&k.value);
            k.ease_in.speed *= rate;
            k.ease_out.speed *= rate;
        }
        self
    }

    /// Of a point in fractions of `size`: its tangents and speeds, which are
    /// still in pixels, as well.
    pub(crate) fn in_fractions(&mut self, size: [f64; 2]) {
        for t in self
            .keys
            .iter_mut()
            .flat_map(|k| [&mut k.spatial_in, &mut k.spatial_out])
        {
            *t = [t[0] / size[0], t[1] / size[1]];
        }
        for i in 0..self.keys.len() {
            let [a, b] = [false, true].map(|out| stretch(&self.keys, i, out, size));
            self.keys[i].ease_in.speed /= a;
            self.keys[i].ease_out.speed /= b;
        }
    }

    /// Its number, when it has no keys.
    pub fn number(&self) -> Option<f64> {
        if self.keys.is_empty() {
            self.value.as_ref()?.number()
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Bool(bool),
    /// The entry of a menu, the first one 0.
    Choice(i64),
    Point([f64; 2]),
    /// Red, green, blue, alpha, 0–1.
    Color([f64; 4]),
    Path(Path),
    Text(String),
}

impl Value {
    pub fn number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            Value::Choice(n) => Some(*n as f64),
            Value::Bool(b) => Some(f64::from(*b)),
            _ => None,
        }
    }

    pub fn point(&self) -> Option<[f64; 2]> {
        match self {
            Value::Point(p) => Some(*p),
            _ => None,
        }
    }
}

/// A closed or open path; tangents from their vertex.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub closed: bool,
    /// Vertex, in tangent, out tangent.
    pub points: Vec<[[f64; 2]; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub time: Time,
    pub value: Value,
    pub interp_in: Interp,
    pub interp_out: Interp,
    pub ease_in: Ease,
    pub ease_out: Ease,
    /// Of a point's path, from the point.
    pub spatial_in: [f64; 2],
    pub spatial_out: [f64; 2],
    /// Not in the file: put between two of a volume, where a straight line of
    /// dB would leave that of its amplitudes.
    pub added: bool,
}

impl Key {
    /// A linear key.
    pub fn linear(time: Time, value: Value) -> Self {
        Key {
            time,
            value,
            interp_in: Interp::Linear,
            interp_out: Interp::Linear,
            ease_in: Ease::default(),
            ease_out: Ease::default(),
            spatial_in: [0.0; 2],
            spatial_out: [0.0; 2],
            added: false,
        }
    }
}

/// How much longer a step at key `i` of a point is with the picture's `size`
/// than in fractions of it: what its speed there is multiplied by. It depends
/// on the way the path leaves the key (`out`) or arrives at it.
pub(crate) fn stretch(keys: &[Key], i: usize, out: bool, size: [f64; 2]) -> f64 {
    let at = |k: &Key| k.value.point().unwrap_or_default();
    let less = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
    let k = &keys[i];
    let own = if out { k.spatial_out } else { k.spatial_in };
    let other = if out { Some(i + 1) } else { i.checked_sub(1) };
    let other = other.and_then(|i| keys.get(i));
    let bent = other.map(|o| {
        let t = if out { o.spatial_in } else { o.spatial_out };
        let [x, y] = less(at(o), at(k));
        [x + t[0], y + t[1]]
    });
    let ways = [Some(own), bent, other.map(|o| less(at(o), at(k)))];
    let way = ways.into_iter().flatten().find(|w| w[0].hypot(w[1]) > 1e-9);
    way.map_or(size[1], |[x, y]| {
        (x * size[0]).hypot(y * size[1]) / x.hypot(y)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interp {
    Linear,
    Bezier,
    Hold,
}

/// The value's change per second at a key (a point's: along its path, in
/// fractions of the frame), and how far it reaches to the next one, 0–1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ease {
    pub speed: f64,
    pub influence: f64,
}

impl Default for Ease {
    fn default() -> Self {
        Ease {
            speed: 0.0,
            influence: 1.0 / 6.0,
        }
    }
}

/// A key of Time Remapping. From a key with `ramp` on, the speed changes
/// evenly until the next one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemapKey {
    pub time: Time,
    pub source: Time,
    pub ramp: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mask {
    pub name: String,
    pub inverted: bool,
    pub path: Param,
    /// Pixels.
    pub feather: Param,
    /// Percent.
    pub opacity: Param,
    /// Pixels.
    pub expansion: Param,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effect {
    /// As the application names it inside (`AE.ADBE Gaussian Blur 2`).
    pub match_name: String,
    /// As it shows it.
    pub name: String,
    pub enabled: bool,
    pub params: Vec<EffectParam>,
    pub masks: Vec<Mask>,
    pub raw: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectParam {
    /// Its place among the effect's parameters, the first one 0.
    pub index: usize,
    /// Its number in the effect; not in files After Effects writes.
    pub id: Option<u32>,
    pub name: String,
    pub param: Param,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    /// As the application names it inside; empty when the file does not say.
    pub match_name: String,
    pub start: Time,
    pub end: Time,
    pub kind: TransitionKind,
    /// As the application names it.
    pub name: String,
    /// A clip goes out in it, one comes in.
    pub outgoing: bool,
    pub incoming: bool,
    /// How slowly it starts and ends, 0–1 (0: evenly).
    pub ease: (f64, f64),
    /// How far it is at its start and at its end, in percent.
    pub percent: (f64, f64),
    pub reverse: bool,
    /// Where it comes from, a bit for every side as Premiere has them (`transitions::Known`);
    /// 0 where the file does not say.
    pub direction: u32,
    /// How wide the line between the two pictures is, in pixels.
    pub border: f64,
    pub params: Vec<EffectParam>,
    pub raw: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionKind {
    CrossDissolve,
    /// Another dissolve: the same in and out, other colors on the way.
    OtherDissolve,
    DipToBlack,
    DipToWhite,
    /// Of sound: evenly in volume, in power, or in dB.
    ConstantGain,
    ConstantPower,
    ExponentialFade,
    /// One BAE has nothing for.
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marker {
    pub time: Time,
    pub duration: Time,
    pub name: String,
    pub comment: String,
    pub chapter: bool,
    pub url: String,
    /// Red, green, blue, 0–255.
    pub color: Option<[u8; 3]>,
}
