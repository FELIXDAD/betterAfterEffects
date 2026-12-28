//! What the 3D Camera Tracker measured, as a project keeps it.
//!
//! [`SOLUTION`] is JSON that every version of BAE reads: the cameras and the
//! points in space. Up to 0.2.3 it held the measured positions too, and the
//! marks to draw were hold keyframes of their own. Now the positions are packed
//! once in [`measured_attr`], what is drawn is worked out from them, and
//! [`LINK`] says which solution they belong to: an older version that analyzes
//! the shot again replaces the solution but knows nothing of the link.
//!
//! The evaluator gives [`DISPLAY_POINTS`] a token of the frame ([`marks`] reads
//! it), so unpacking happens on a thread of its own; only pictures drawn on
//! other threads than the window's wait for it.
use bae_model::effect::camera_tracks::{DISPLAY_POINTS, Shot, TrackPoint};
use bae_model::{AttrSpec, Bytes, Keyframe, PrimView, Time, Value};
use glam::{DAffine2, DQuat, DVec2, DVec3};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, OnceLock, Weak};

/// The reconstruction, as JSON.
pub const SOLUTION: &str = "tracker:solution";
/// The [`Link`], as JSON.
pub const LINK: &str = "tracker:points";
/// Each recording's positions have an attribute of their own, so that two
/// analyses at once never leave one's link beside the other's positions.
pub const MEASURED: &str = "tracker:measured:";

pub fn measured_attr(id: &str) -> String {
    format!("{MEASURED}{id}")
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub id: u32,
    pub pixel: [f32; 2],
}
impl Sample {
    pub fn xy(self) -> DVec2 {
        DVec2::new(self.pixel[0] as f64, self.pixel[1] as f64)
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Pose {
    pub center: [f64; 3],
    pub rotation: [f64; 4],
    pub zoom: f64,
}
impl Pose {
    /// A camera at the origin that looks along +Z.
    pub fn new(zoom: f64) -> Self {
        Self {
            center: [0.; 3],
            rotation: DQuat::IDENTITY.to_array(),
            zoom,
        }
    }
    pub fn quat(self) -> DQuat {
        DQuat::from_array(self.rotation)
    }
    pub fn position(self) -> DVec3 {
        DVec3::from_array(self.center)
    }
    /// Pixel relative to the optical centre.
    pub fn pixel(self, world: DVec3) -> Option<DVec2> {
        let p = self.quat().conjugate() * (world - self.position());
        (p.z > 1e-6).then(|| p.truncate() * (self.zoom / p.z))
    }
    /// How far in front of the camera a point is, in the solver's units.
    pub fn depth(self, world: DVec3) -> f64 {
        (self.quat().conjugate() * (world - self.position())).z
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Landmark {
    pub world: [f64; 3],
    pub error: f64,
}
impl Landmark {
    pub fn place(&self) -> DVec3 {
        DVec3::from_array(self.world)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Frame {
    pub time: Time,
    /// Maps composition pixels back to the analyzed layer for overlays and export.
    pub layer_from_comp: [f64; 6],
    pub camera: Pose,
    /// Empty when they are packed ([`Link::measured`]).
    #[serde(with = "rows")]
    pub samples: Vec<Sample>,
}
/// What a shot was solved as (the effect's "Method Used").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    #[default]
    Typical,
    Flat,
    Tripod,
}

/// A solution's samples in its JSON: twelve bytes each, in base64. Projects
/// older than that have them as plain JSON.
mod rows {
    use super::Sample;
    use bae_model::base64_bytes;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(samples: &[Sample], s: S) -> Result<S::Ok, S::Error> {
        let rows = samples.iter().flat_map(|s| {
            let [x, y] = s.pixel.map(f32::to_le_bytes);
            [s.id.to_le_bytes(), x, y]
        });
        base64_bytes::serialize(rows.collect::<Vec<_>>().as_flattened(), s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Sample>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Samples {
            Packed(String),
            Plain(Vec<Sample>),
        }
        let text = match Samples::deserialize(d)? {
            Samples::Packed(text) => text,
            Samples::Plain(samples) => return Ok(samples),
        };
        let bytes = base64_bytes::decode(&text).map_err(D::Error::custom)?;
        let rows = bytes.as_chunks::<4>().0.as_chunks::<3>().0;
        let samples = rows.iter().map(|&[id, x, y]| Sample {
            id: u32::from_le_bytes(id),
            pixel: [x, y].map(f32::from_le_bytes),
        });
        Ok(samples.collect())
    }
}

/// The frame whose camera gives the solver's world its place in the
/// composition: the key frames are 30 frames apart, a flat scene is solved from
/// its first and last frames.
pub fn key_frame(method: Method, frames: usize) -> usize {
    match method {
        Method::Flat => 0,
        _ => frames.saturating_sub(2) / 30 * 30,
    }
}
/// Composition pixels in one unit of the solver: from the key frame to the last
/// one the camera moves by the composition's height (AE 26.2).
pub fn unit(
    height: f64,
    method: Method,
    frames: &[Frame],
    points: &BTreeMap<u32, Landmark>,
) -> f64 {
    let camera = frames[key_frame(method, frames.len())].camera;
    let end = frames[frames.len() - 1].camera;
    let depths = points.values().map(|p| camera.depth(p.place()));
    let mut depths: Vec<_> = depths.filter(|z| *z > 1e-6).collect();
    let middle = depths.len() / 2;
    let depth = if depths.is_empty() {
        camera.zoom
    } else {
        *depths.select_nth_unstable_by(middle, f64::total_cmp).1
    };
    let moved = camera.position().distance(end.position());
    if moved > 0.01 * depth {
        height / moved
    } else {
        camera.zoom / depth
    }
}

/// Points someone deleted since they were measured.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Removed {
    pub ids: Vec<u32>,
    /// Only in that frame (Delete Points Across Time is off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<u32>,
}
/// Which solution the measurements belong to, and when they are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    /// The [`check`] of the solution.
    pub solution: String,
    /// The [`check`] of the packed positions, which names their attribute.
    /// None: the solution has them itself (an older project, points deleted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<String>,
    /// The first frame, in composition time, and how the next ones follow:
    /// `[step, times]`.
    pub first: i64,
    pub steps: Vec<[i64; 2]>,
    /// The layer's start time and stretch then.
    pub start: i64,
    pub stretch: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<Removed>,
}
impl Link {
    pub fn read(value: Option<&Value>) -> Option<Self> {
        serde_json::from_str(value?.as_str()?).ok()
    }
    pub fn value(&self) -> Value {
        Value::String(serde_json::to_string(self).expect("numbers and names"))
    }
    /// The first frame and the steps of `times`.
    pub fn grid(times: impl IntoIterator<Item = Time>) -> (i64, Vec<[i64; 2]>) {
        let mut times = times.into_iter().map(|t| t.0);
        let first = times.next().unwrap_or_default();
        let (mut last, mut steps) = (first, Vec::<[i64; 2]>::new());
        for t in times {
            let step = t - last;
            last = t;
            match steps.last_mut() {
                Some([s, n]) if *s == step => *n += 1,
                _ => steps.push([step, 1]),
            }
        }
        (first, steps)
    }
    /// The frames' times in the layer.
    fn times(&self) -> impl Iterator<Item = Time> + '_ {
        let then = crate::time::LayerTiming {
            start_time: Time(self.start),
            stretch: self.stretch,
            ..Default::default()
        };
        // A damaged link must not ask for more frames than a project can have.
        let steps = self.steps.iter();
        let steps = steps.flat_map(|&[s, n]| std::iter::repeat_n(s, n.clamp(0, 1 << 24) as usize));
        let after = steps.scan(self.first, |t, step| {
            *t += step;
            Some(*t)
        });
        std::iter::once(self.first)
            .chain(after)
            .map(move |t| then.layer_time(Time(t)))
    }
    pub fn frames(&self) -> usize {
        1 + self
            .steps
            .iter()
            .map(|s| s[1].max(0) as usize)
            .sum::<usize>()
    }
    /// When the first keyframe of it is, in the layer.
    pub fn first_shown(&self) -> Time {
        let (first, last) = (self.times().next(), self.times().last());
        first.min(last).unwrap_or_default()
    }
}
/// What tells `bytes` from others: their length and CRC-32.
pub fn check(bytes: &[u8]) -> String {
    let mut crc = flate2::Crc::new();
    crc.update(bytes);
    format!("{:x}-{:08x}", bytes.len(), crc.sum())
}

/// The measured positions of every frame.
#[derive(Debug, Default, PartialEq)]
pub struct Samples {
    /// Where each frame's end.
    ends: Vec<u32>,
    all: Vec<Sample>,
}
impl Samples {
    pub fn new<'a>(frames: impl IntoIterator<Item = &'a [Sample]>) -> Self {
        let mut samples = Self::default();
        for f in frames {
            samples.all.extend_from_slice(f);
            samples.ends.push(samples.all.len() as u32);
        }
        samples
    }
    pub fn frames(&self) -> usize {
        self.ends.len()
    }
    pub fn frame(&self, i: usize) -> &[Sample] {
        let start = i.checked_sub(1).map_or(0, |i| self.ends[i]);
        &self.all[start as usize..self.ends[i] as usize]
    }

    /// Exactly these numbers, small: the ids as steps, each track's coordinates
    /// as how far their bits are from where the last two frames point, their
    /// bytes sorted by weight, deflated. Runs on the analysis' thread.
    pub fn pack(&self) -> Vec<u8> {
        let mut head = vec![FORMAT];
        put(&mut head, self.frames() as u32);
        for i in 0..self.frames() {
            let frame = self.frame(i);
            put(&mut head, frame.len() as u32);
            let mut last = 0;
            for s in frame {
                put(&mut head, fold(s.id.wrapping_sub(last) as i32));
                last = s.id;
            }
        }
        let count = self.all.len();
        let mut planes = vec![0; count * 8];
        let mut tracks = Tracks::default();
        for (n, s) in self.all.iter().enumerate() {
            let bits = s.pixel.map(|v| v.to_bits() as i32);
            let way = tracks.way(s.id);
            for (axis, (v, guess)) in bits.into_iter().zip(way.guess()).enumerate() {
                let bytes = fold(v.wrapping_sub(guess)).to_le_bytes();
                for (k, byte) in bytes.into_iter().enumerate() {
                    planes[(axis * 4 + k) * count + n] = byte;
                }
            }
            way.push(bits);
        }
        let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
        out.write_all(&head).expect("into memory");
        out.write_all(&planes).expect("into memory");
        out.finish().expect("into memory")
    }
    /// None when `bytes` are damaged or of a newer version.
    pub fn unpack(bytes: &[u8]) -> Option<Self> {
        let mut raw = Vec::new();
        let read = flate2::read::ZlibDecoder::new(bytes).read_to_end(&mut raw);
        read.ok()?;
        let mut head = raw.split_first().filter(|(v, _)| **v == FORMAT)?.1;
        let frames = take(&mut head)? as usize;
        let (mut ids, mut ends) = (Vec::new(), Vec::new());
        for _ in 0..frames {
            let mut last = 0u32;
            for _ in 0..take(&mut head)? {
                last = last.wrapping_add(unfold(take(&mut head)?) as u32);
                ids.push(last);
            }
            ends.push(ids.len() as u32);
        }
        let count = ids.len();
        if head.len() != count * 8 {
            return None;
        }
        let mut tracks = Tracks::default();
        let samples = ids.into_iter().enumerate().map(|(n, id)| {
            let way = tracks.way(id);
            let guess = way.guess();
            let bits: [i32; 2] = std::array::from_fn(|axis| {
                let byte = |k| head[(axis * 4 + k) * count + n];
                let off = u32::from_le_bytes(std::array::from_fn(byte));
                guess[axis].wrapping_add(unfold(off))
            });
            way.push(bits);
            let pixel = bits.map(|v| f32::from_bits(v as u32));
            Sample { id, pixel }
        });
        Some(Self {
            all: samples.collect(),
            ends,
        })
    }
}
/// The first byte of [`Samples::pack`].
const FORMAT: u8 = 1;
/// Small numbers of either sign as small ones without.
fn fold(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}
fn unfold(v: u32) -> i32 {
    (v >> 1) as i32 ^ -((v & 1) as i32)
}
/// Seven bits a byte, the lowest first.
fn put(out: &mut Vec<u8>, mut v: u32) {
    while v > 127 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}
fn take(from: &mut &[u8]) -> Option<u32> {
    let mut v = 0u32;
    for shift in (0..32).step_by(7) {
        let (&byte, rest) = from.split_first()?;
        *from = rest;
        v |= u32::from(byte & 127) << shift;
        if byte < 128 {
            return Some(v);
        }
    }
    None
}
/// The bits of each track's last coordinates.
#[derive(Default)]
struct Tracks(FxHashMap<u32, Way>);
#[derive(Default)]
struct Way {
    seen: u8,
    last: [[i32; 2]; 2],
}
impl Tracks {
    fn way(&mut self, id: u32) -> &mut Way {
        self.0.entry(id).or_default()
    }
}
impl Way {
    fn guess(&self) -> [i32; 2] {
        let [last, before] = self.last;
        std::array::from_fn(|i| match self.seen {
            0 => 0,
            1 => last[i],
            _ => last[i].wrapping_add(last[i].wrapping_sub(before[i])),
        })
    }
    fn push(&mut self, bits: [i32; 2]) {
        self.last = [bits, self.last[0]];
        self.seen = (self.seen + 1).min(2);
    }
}

/// What is needed of a [`SOLUTION`] here.
#[derive(Deserialize)]
struct Solved {
    size: [u32; 2],
    #[serde(default)]
    method: Method,
    frames: Vec<Frame>,
    points: BTreeMap<u32, Landmark>,
}
/// A recording ready to be drawn.
#[derive(Debug)]
pub struct Points {
    frames: Vec<(DAffine2, Pose)>,
    places: FxHashMap<u32, DVec3>,
    samples: Arc<Samples>,
    everywhere: FxHashSet<u32>,
    once: FxHashSet<(u32, u32)>,
    /// The middle of the composition.
    half: DVec2,
    unit: f64,
    /// AE: the marks of the nearest points are full size, the others' as much
    /// smaller as they are farther.
    near: f64,
}
impl Points {
    fn read(solution: &[u8], measured: Option<Arc<Samples>>, removed: &[Removed]) -> Option<Self> {
        let mut solved: Solved = serde_json::from_slice(solution).ok()?;
        let samples = measured.unwrap_or_else(|| {
            let frames = solved.frames.iter().map(|f| f.samples.as_slice());
            Arc::new(Samples::new(frames))
        });
        if solved.frames.is_empty() || samples.frames() != solved.frames.len() {
            return None;
        }
        let (mut everywhere, mut once) = (FxHashSet::default(), FxHashSet::default());
        for r in removed {
            match r.frame {
                None => everywhere.extend(&r.ids),
                Some(frame) => once.extend(r.ids.iter().map(|id| (frame, *id))),
            }
        }
        solved.points.retain(|id, _| !everywhere.contains(id));
        let size = DVec2::new(f64::from(solved.size[0]), f64::from(solved.size[1]));
        let unit = unit(size.y, solved.method, &solved.frames, &solved.points);
        let frames = solved.frames.iter();
        let mut points = Self {
            frames: frames
                .map(|f| (DAffine2::from_cols_array(&f.layer_from_comp), f.camera))
                .collect(),
            places: solved
                .points
                .iter()
                .map(|(id, p)| (*id, p.place()))
                .collect(),
            samples,
            everywhere,
            once,
            half: size * 0.5,
            unit,
            near: 1.,
        };
        let frames = 0..points.frames.len();
        let mut depths: Vec<_> = frames
            .flat_map(|i| points.samples(i).map(move |s| (i, s)))
            .filter_map(|(i, s)| points.depth(i, s))
            .collect();
        if !depths.is_empty() {
            let near = depths.len() / 10;
            points.near = *depths.select_nth_unstable_by(near, f64::total_cmp).1;
        }
        Some(points)
    }
    /// What was measured in a frame, without what was deleted.
    pub fn samples(&self, frame: usize) -> impl Iterator<Item = Sample> + '_ {
        let samples = self.samples.frame(frame).iter().copied();
        samples.filter(move |s| {
            !self.everywhere.contains(&s.id) && !self.once.contains(&(frame as u32, s.id))
        })
    }
    /// In composition pixels; None for a measurement without a solved point.
    fn depth(&self, frame: usize, s: Sample) -> Option<f64> {
        let z = self.frames[frame].1.depth(*self.places.get(&s.id)?);
        (z > 1e-6).then_some(z * self.unit)
    }
    /// The marks of a frame.
    fn marks(&self, frame: usize) -> Marks {
        let (layer, camera) = self.frames[frame];
        let mark = |s: Sample| {
            let xy = s.xy() + self.half;
            let (projected, depth) = self
                .depth(frame, s)
                .and_then(|z| Some((camera.pixel(self.places[&s.id])? + self.half, z)))
                .unwrap_or((xy, -1.));
            TrackPoint {
                id: s.id,
                source: layer.transform_point2(xy).as_vec2().to_array(),
                projected: layer.transform_point2(projected).as_vec2().to_array(),
                depth: depth as f32,
            }
        };
        Marks {
            shot: Shot {
                zoom: camera.zoom as f32,
                near: self.near as f32,
            },
            points: self.samples(frame).map(mark).collect(),
        }
    }
}

/// A recording, read once on a thread of its own.
pub struct Recorded {
    /// Of the link and the positions it was read from.
    key: u64,
    /// Of the link alone, which names the positions by their check.
    named: u64,
    link: Link,
    sources: Mutex<(Bytes, Option<Bytes>)>,
    points: OnceLock<Option<Points>>,
}
impl std::fmt::Debug for Recorded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recorded")
            .field("link", &self.link)
            .finish()
    }
}
impl Recorded {
    /// Waits until they are read, or reads them. None: they are damaged, or
    /// gone; the cameras still are what they were.
    pub fn points(&self) -> Option<&Points> {
        let read = || {
            let (solution, measured) = std::mem::take(&mut *self.sources.lock().unwrap());
            let measured = match &self.link.measured {
                Some(id) => Some(samples(id, &measured?)?),
                None => None,
            };
            Points::read(&solution, measured, &self.link.removed)
        };
        self.points.get_or_init(read).as_ref()
    }
    /// Whether they turned out damaged; false while they are being read.
    pub fn damaged(&self) -> bool {
        matches!(self.points.get(), Some(None))
    }
    fn whole(&self) -> bool {
        matches!(self.points.get(), Some(Some(_)))
    }
    pub fn link(&self) -> &Link {
        &self.link
    }
}
/// The positions called `id`: deleting points reads the rest again, which are
/// in memory.
fn samples(id: &str, packed: &[u8]) -> Option<Arc<Samples>> {
    static READ: Mutex<Vec<(String, Weak<Samples>)>> = Mutex::new(Vec::new());
    let known = |read: &[(String, Weak<Samples>)]| {
        let found = read.iter().find(|(i, _)| i == id)?;
        found.1.upgrade()
    };
    if let Some(samples) = known(&READ.lock().unwrap()) {
        return Some(samples);
    }
    if check(packed) != id {
        return None;
    }
    let samples = Arc::new(Samples::unpack(packed)?);
    let mut read = READ.lock().unwrap();
    read.retain(|(i, s)| i != id && s.strong_count() > 0);
    read.push((id.to_owned(), Arc::downgrade(&samples)));
    Some(samples)
}

/// Recordings read lately, the last one first. Whoever shows one holds it.
static KNOWN: Mutex<Vec<Arc<Recorded>>> = Mutex::new(Vec::new());
/// Kept though nothing shows them: a frame may still be on its way to be drawn.
const SPARE: usize = 4;

fn hashed(of: &(impl Hash + ?Sized)) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}
/// The recording of an effect: None when there is none, or when it is not of
/// the solution the effect has (an older version analyzed it again and keeps
/// its measurements in the solution).
pub fn recorded(effect: &PrimView<'_>) -> Option<Arc<Recorded>> {
    let text = effect.value(LINK)?.as_str()?;
    let Some(Value::Bytes(solution)) = effect.value(SOLUTION) else {
        return None;
    };
    let named = hashed(text);
    let link = Link::read(effect.value(LINK))?;
    if link.solution != check(solution) {
        return None;
    }
    let measured = link.measured.as_deref().map(measured_attr);
    let measured = match measured.and_then(|attr| effect.value(&attr)) {
        Some(Value::Bytes(packed)) => Some(packed),
        _ => None,
    };
    let find = |fits: &dyn Fn(&Recorded) -> bool| {
        let mut known = KNOWN.lock().unwrap();
        let i = known.iter().position(|r| fits(r))?;
        known[..=i].rotate_right(1);
        Some(known[0].clone())
    };
    // Read and found whole: these are the positions the link names. (Checking
    // them takes milliseconds for a long shot, too long for each edit.)
    if measured.is_some()
        && let Some(whole) = find(&|r| r.named == named && r.whole())
    {
        return Some(whole);
    }
    // Positions that arrive later (someone else's), or damaged ones, are another
    // recording.
    let key = hashed(&(named, measured.map(|m| check(m))));
    if let Some(same) = find(&|r| r.key == key) {
        return Some(same);
    }
    let recorded = Arc::new(Recorded {
        key,
        named,
        link,
        sources: Mutex::new((solution.clone(), measured.cloned())),
        points: OnceLock::new(),
    });
    let mut known = KNOWN.lock().unwrap();
    let mut spare = 0;
    known.retain(|r| {
        spare += usize::from(Arc::strong_count(r) == 1);
        Arc::strong_count(r) > 1 || spare < SPARE
    });
    known.insert(0, recorded.clone());
    drop(known);
    let reads = recorded.clone();
    let started = std::thread::Builder::new()
        .name("track-points".into())
        .spawn(move || {
            reads.points();
        });
    // Without a thread whoever needs them first reads them.
    drop(started);
    Some(recorded)
}

/// The keyframes [`DISPLAY_POINTS`] evaluates from: a token per frame.
pub(crate) fn keyframes(recorded: &Recorded) -> AttrSpec {
    let mut spec = AttrSpec::default();
    for (i, t) in recorded.link.times().enumerate() {
        let token = [
            TOKEN,
            recorded.key as u32,
            (recorded.key >> 32) as u32,
            i as u32,
        ];
        let bytes = token.map(u32::to_le_bytes).as_flattened().to_vec();
        spec.keyframes
            .insert(t, Keyframe::hold(Value::Bytes(bytes.into())));
    }
    spec
}
const TOKEN: u32 = u32::MAX - 1;

/// What the tracker shows in a frame.
pub struct Marks {
    pub shot: Shot,
    pub points: Vec<TrackPoint>,
}
/// They are still being read.
#[derive(Debug)]
pub struct Reading;
/// The marks an effect's evaluated [`DISPLAY_POINTS`] stands for. A picture
/// waits for them; the window asks again.
pub fn marks(value: Option<&Value>, wait: bool) -> Result<Option<Marks>, Reading> {
    let Some(Value::Bytes(rows)) = value else {
        return Ok(None);
    };
    let words = rows.as_chunks::<4>().0;
    if let &[token, a, b, frame] = words
        && u32::from_le_bytes(token) == TOKEN
    {
        let [low, high, frame] = [a, b, frame].map(u32::from_le_bytes);
        let key = u64::from(high) << 32 | u64::from(low);
        let known = KNOWN.lock().unwrap();
        let recorded = known.iter().find(|r| r.key == key).cloned();
        drop(known);
        let Some(recorded) = recorded else {
            return Ok(None);
        };
        if !wait && recorded.points.get().is_none() {
            return Err(Reading);
        }
        let points = recorded.points();
        let frame = frame as usize;
        return Ok(points
            .filter(|p| frame < p.frames.len())
            .map(|p| p.marks(frame)));
    }
    let (shot, points) = TrackPoint::read(rows);
    let points: Vec<_> = points.collect();
    Ok((!points.is_empty()).then_some(Marks { shot, points }))
}
/// The id [`DISPLAY_POINTS`] has among an effect's parameters.
pub(crate) fn display_param() -> String {
    format!("{DISPLAY_POINTS:04}")
}
