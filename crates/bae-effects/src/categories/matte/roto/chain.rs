//! Object Matte from frame to frame: every frame's matte comes from the one
//! before it, on the way from the base frame. The mattes are kept, so that a
//! frame next to a known one costs one step, and a stroke only undoes the
//! frames after it.
use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    sync::Arc,
    time::{Duration, Instant},
};

use bae_gpu::{GpuContext, wgpu};
use bae_model::{PrimPath, Time, Value};
use bae_render::{EffectParams, GpuImage, RenderPurpose};
use bae_vision::{SEGMENT_LEN, STROKES, Span, segments};
use parking_lot::Mutex;
use rustc_hash::FxHasher;

use super::cut::{self, Grid, Mark, Seed, Space};

/// GPU memory for kept mattes: 260 frames of a 16:9 layer.
const BUDGET: u64 = 256 << 20;
/// Of a long span the mattes of every so many frames stay when others have to
/// go: any frame is at most that many steps from a known one.
const MILESTONE: usize = 16;
/// Edits a layer's mattes are kept through side by side (a render of an
/// older state while the project goes on changing).
const CHAINS: usize = 3;
/// Frames' pictures one render asks for at most, in bytes and in number; the
/// user interface's thread stops sooner ([`Mattes::pace`]).
const PICTURES: u64 = 256 << 20;
const FRAMES: u64 = 8;
/// What one turn on the user interface's thread should take: the window
/// answers in between.
const TURN: [Duration; 2] = [Duration::from_millis(12), Duration::from_millis(24)];
/// Another Object Matte in the same frame is planned sooner than this.
const SAME_TURN: Duration = Duration::from_millis(8);

/// Frames whose pictures are remembered to be asked for: those a preview plans
/// ahead, of every Object Matte in them.
const ASKED: usize = 256;

/// Times in a row a way is started over because the picture has changed.
const DOUBTS: u32 = 3;

/// A frame's strokes on the way from the base.
struct Group<'a> {
    time: Time,
    strokes: Vec<(&'a [f64; SEGMENT_LEN], f64, bool)>,
    /// Of all strokes up to here.
    hash: u64,
}

/// What the strokes and the span say about one frame.
pub(super) struct Route<'a> {
    base: Time,
    groups: Vec<Group<'a>>,
    /// Layer times from the base frame to this one.
    frames: Vec<Time>,
    /// Two times this close (flicks) are one frame.
    same: u64,
}

impl<'a> Route<'a> {
    pub fn new(p: &'a EffectParams<'_>, span: Span) -> Self {
        let modes = match p.value(bae_vision::STROKE_MODES) {
            Some(Value::FloatList(v)) => v.as_slice(),
            _ => &[],
        };
        let away = |t: Time| t.0.abs_diff(span.base.0);
        let plain = segments(p.value(STROKES))
            .iter()
            .enumerate()
            .map(|(i, s)| (s, modes.get(i).copied().unwrap_or(0.), false));
        let edge = segments(p.value(bae_vision::EDGE_STROKES))
            .iter()
            .map(|s| (s, 0., true));
        let mut strokes: Vec<_> = plain
            .chain(edge)
            .filter(|(s, ..)| span.reaches(Time(s[0] as i64), p.time))
            .collect();
        // The order of drawing on one frame, of the way between frames.
        strokes.sort_by_key(|(s, ..)| away(Time(s[0] as i64)));
        let mut h = FxHasher::default();
        let groups: Vec<_> = strokes
            .chunk_by(|a, b| a.0[0] == b.0[0])
            .map(|group| {
                for (s, mode, edge) in group {
                    s.map(f64::to_bits).hash(&mut h);
                    (mode.to_bits(), edge).hash(&mut h);
                }
                Group {
                    time: Time(group[0].0[0] as i64),
                    strokes: group.to_vec(),
                    hash: h.finish(),
                }
            })
            .collect();
        let step = p.time_step.0 as f64 / p.layer_time_scale.abs().max(1e-6);
        let step = step.max(1.);
        let distance = away(p.time) as f64;
        let sign = if p.time < span.base { -1. } else { 1. };
        let count = (distance / step - 0.01).ceil().max(0.) as u64;
        let mut frames: Vec<Time> = (0..count)
            .map(|k| Time(span.base.0 + (sign * k as f64 * step).round() as i64))
            .collect();
        frames.push(p.time);
        // A stroke between two frames (another frame rate when it was drawn).
        for g in &groups {
            let at = frames.partition_point(|t| away(*t) < away(g.time));
            let near =
                |t: Option<&Time>| t.is_some_and(|t| (t.0.abs_diff(g.time.0) as f64) < step * 0.01);
            if !near(frames.get(at)) && !near(at.checked_sub(1).and_then(|i| frames.get(i))) {
                frames.insert(at, g.time);
            }
        }
        Self {
            base: span.base,
            groups,
            frames,
            same: (step * 0.01) as u64,
        }
    }

    /// The strokes `t`'s matte comes from.
    fn reach(&self, t: Time) -> usize {
        let far = t.0.abs_diff(self.base.0) + self.same;
        self.groups
            .partition_point(|g| g.time.0.abs_diff(self.base.0) <= far)
    }

    /// Stands for all strokes `t`'s matte comes from.
    fn hash(&self, t: Time) -> u64 {
        self.reach(t)
            .checked_sub(1)
            .map_or(0, |i| self.groups[i].hash)
    }

    /// The strokes drawn on `t` in render pixels, joined.
    pub fn seeds(&self, t: Time, grid: f64) -> Vec<Seed> {
        let before = match self.frames.iter().rposition(|f| *f == t) {
            Some(0) | None => 0,
            Some(i) => self.reach(self.frames[i - 1]),
        };
        let mut seeds = Vec::new();
        for g in &self.groups[before..self.reach(t)] {
            for (s, mode, edge) in &g.strokes {
                let adds = s[1] > 0.;
                let mark = match (*edge, *mode == 1., adds) {
                    (true, _, true) => Mark::Refined,
                    (true, _, false) => Mark::Smoothed,
                    (_, true, true) => Mark::Painted,
                    (_, true, false) => Mark::Erased,
                    (_, _, true) => Mark::Foreground,
                    (_, _, false) => Mark::Background,
                };
                seeds.push(Seed {
                    ends: [s[2], s[3], s[4], s[5]].map(|v| (v / grid) as f32),
                    radius: (s[1].abs() / grid) as f32,
                    mark,
                    quick: *mode == 2.,
                });
            }
        }
        cut::merge(&mut seeds);
        seeds
    }
}

/// A frame's matte.
#[derive(Clone)]
pub(super) struct Kept {
    /// None: nothing is selected yet on the way here.
    pub matte: Option<wgpu::Buffer>,
    /// The frame it shows: an earlier one where the layer had no picture.
    pub shown: Time,
    /// The strokes behind it.
    strokes: u64,
    /// Frames from the base.
    place: usize,
    /// The picture it was made from, as the frame's own and as one asked for
    /// (the renderer identifies the two differently).
    pictures: [Option<u64>; 2],
    used: u64,
}

struct Chain {
    id: u64,
    /// The project states it is right for, the latest last.
    documents: Vec<u64>,
    frames: BTreeMap<i64, Kept>,
}

/// The mattes of one effect on one grid, from one base frame.
struct Track {
    effect: PrimPath,
    key: u64,
    /// The latest last.
    chains: Vec<Chain>,
    /// Times in a row a picture was not the one known.
    doubts: u32,
}

#[derive(Default)]
struct Store {
    device: Option<Arc<GpuContext>>,
    tracks: Vec<Track>,
    spare: Vec<Space>,
    bytes: u64,
    clock: u64,
    /// Frames asked for by [`super::Roto::layer_dependencies`], by effect
    /// and time.
    asked: Vec<(PrimPath, Time, Vec<Time>)>,
    /// The latest turn on the user interface's thread, and how many frames
    /// more than one it goes through ([`Mattes::pace`]).
    turn: Option<Instant>,
    more: u64,
}

/// Whether a picture is still the one a matte was made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Known {
    /// Another one, or none any more.
    Not,
    /// Taken for it.
    Likely,
    Surely,
}

/// The mattes of every Object Matte.
#[derive(Default)]
pub(super) struct Mattes(Mutex<Store>);

/// What one render does.
pub(super) struct Plan {
    /// The kept matte it goes on from, and its chain.
    pub from: Option<(Kept, u64)>,
    /// The frames to go through, in order.
    pub frames: Vec<Time>,
    /// The last of them is the frame rendered.
    pub whole: bool,
}

fn size(kept: &Kept) -> u64 {
    kept.matte.as_ref().map_or(0, |m| m.size())
}

impl Store {
    fn track(&mut self, p: &EffectParams<'_>, key: u64) -> Option<&mut Track> {
        self.tracks
            .iter_mut()
            .find(|t| t.key == key && t.effect == p.effect.path)
    }

    fn chain(&mut self, id: u64) -> Option<&mut Chain> {
        self.tracks
            .iter_mut()
            .flat_map(|t| &mut t.chains)
            .find(|c| c.id == id)
    }

    /// An empty chain for the project's state.
    fn start(&mut self, p: &EffectParams<'_>, key: u64) -> u64 {
        self.clock += 1;
        let id = self.clock;
        if self.track(p, key).is_none() {
            self.tracks.push(Track {
                effect: p.effect.path.clone(),
                key,
                chains: Vec::new(),
                doubts: 0,
            });
        }
        let mut gone = 0;
        if let Some(track) = self.track(p, key) {
            for chain in &mut track.chains {
                chain.documents.retain(|d| *d != p.document);
            }
            if track.chains.len() >= CHAINS {
                gone = track.chains.remove(0).frames.values().map(size).sum();
            }
            track.chains.push(Chain {
                id,
                documents: vec![p.document],
                frames: BTreeMap::new(),
            });
        }
        self.bytes -= gone;
        id
    }

    /// Makes room: the mattes not used for longest go first, those of
    /// milestones ([`MILESTONE`]) last while they take up less than half.
    fn trim(&mut self, budget: u64) {
        while self.bytes > budget {
            let frames = || {
                self.tracks.iter().enumerate().flat_map(|(t, track)| {
                    let chains = track.chains.iter().enumerate();
                    chains.flat_map(move |(c, chain)| {
                        // (What was right before an edit is not worth it.)
                        let latest = c + 1 == track.chains.len();
                        chain.frames.iter().map(move |(k, f)| {
                            let milestone = latest && f.place.is_multiple_of(MILESTONE);
                            (milestone, f, (t, c, *k))
                        })
                    })
                })
            };
            let milestones: u64 = frames().filter(|f| f.0).map(|f| size(f.1)).sum();
            let hold = milestones <= budget / 2;
            let oldest = frames().map(|(m, f, at)| (m && hold, f.used, at)).min();
            let Some((.., (t, c, k))) = oldest else { return };
            if let Some(f) = self.tracks[t].chains[c].frames.remove(&k) {
                self.bytes -= size(&f);
            }
            self.tracks[t].chains.retain(|c| !c.frames.is_empty());
            self.tracks.retain(|t| !t.chains.is_empty());
        }
    }
}

impl Mattes {
    /// Before a frame is planned: the user interface's thread goes through as
    /// many frames a turn as the GPU has done by the next one, but no more
    /// (its own drawing waits behind them).
    pub fn pace(&self) {
        if !bae_render::is_interactive_thread() {
            return;
        }
        let mut store = self.0.lock();
        let now = Instant::now();
        let took = store.turn.map_or(Duration::MAX, |t| now - t);
        if took < SAME_TURN {
            return;
        }
        store.turn = Some(now);
        if took < TURN[0] {
            store.more = (store.more + 1).min(FRAMES - 1);
        } else if took > TURN[1] && took < Duration::from_secs(1) {
            // (Longer: nothing was on its way.)
            store.more /= 2;
        }
    }

    /// The way to this frame from what is kept. `key` stands for the grid
    /// and the settings the mattes depend on.
    pub fn plan(&self, p: &EffectParams<'_>, route: &Route<'_>, key: u64) -> Plan {
        let mut store = self.0.lock();
        store.clock += 1;
        let clock = store.clock;
        let from = store.track(p, key).and_then(|track| {
            // An edit elsewhere in the project leaves the mattes right. A
            // preview takes that for granted until the picture says
            // otherwise ([`Self::agrees`]); a final render does not. Where
            // there was no picture nothing would say so.
            let known = track
                .chains
                .iter()
                .any(|c| c.documents.contains(&p.document));
            let lenient = !known && p.purpose == RenderPurpose::Preview;
            let (i, _, chain) = track
                .chains
                .iter_mut()
                .enumerate()
                .filter(|(_, c)| lenient || c.documents.contains(&p.document))
                .filter_map(|(n, chain)| {
                    let i = route.frames.iter().rposition(|t| {
                        chain.frames.get(&t.0).is_some_and(|kept| {
                            kept.strokes == route.hash(*t)
                                && (known || kept.matte.is_some() && kept.shown == *t)
                        })
                    })?;
                    Some((i, n, chain))
                })
                .max_by_key(|(i, n, _)| (*i, *n))?;
            let kept = chain.frames.get_mut(&route.frames[i].0)?;
            kept.used = clock;
            Some((i, (kept.clone(), chain.id)))
        });
        let most = if bae_render::is_interactive_thread() {
            1 + store.more
        } else {
            FRAMES
        };
        drop(store);
        let start = from.as_ref().map_or(0, |(i, _)| i + 1);
        let [w, h] = p.layer_bounds.size().map(f64::from);
        let picture = (w * h * p.scale * p.scale) as u64 * 8;
        let most = (PICTURES / picture.max(1)).max(2).min(most) as usize;
        let end = (start + most).min(route.frames.len());
        Plan {
            from: from.map(|f| f.1),
            frames: route.frames[start..end].to_vec(),
            whole: end == route.frames.len(),
        }
    }

    /// The frames whose pictures `plan` needs. They are remembered, so that a
    /// picture that did not come can be told from one not asked for.
    pub fn ask(&self, p: &EffectParams<'_>, route: &Route<'_>, plan: Plan) -> Vec<Time> {
        let mut store = self.0.lock();
        let on = !plan.frames.is_empty();
        let from = plan
            .from
            .filter(|(kept, _)| on && kept.matte.is_some())
            .map(|(kept, _)| kept.shown);
        let mut times: Vec<Time> = from.into_iter().chain(plan.frames).collect();
        if let [.., before, _] = route.frames[..]
            && times.len() > 2
        {
            // A preview plans some frames ahead: the frame before is done by
            // the time this one is drawn, when it is on its way.
            let on_its_way = |store: &Store, time| {
                let mut asked = store.asked.iter();
                asked.any(|(path, t, _)| *t == time && *path == p.effect.path)
            };
            if on_its_way(&store, before) && !on_its_way(&store, p.time) {
                times = vec![before, p.time];
            } else if !times.contains(&before) {
                times.push(before);
            }
        }
        // The time before, too: another renderer may be about to draw it.
        let mut same = store
            .asked
            .iter()
            .enumerate()
            .filter(|(_, (path, t, _))| *t == p.time && *path == p.effect.path)
            .map(|(i, _)| i);
        if let (Some(first), Some(_)) = (same.next(), same.next()) {
            store.asked.remove(first);
        }
        if store.asked.len() >= ASKED {
            store.asked.remove(0);
        }
        store
            .asked
            .push((p.effect.path.clone(), p.time, times.clone()));
        times
    }

    /// Whether the frame drawn for sure asked for the picture at `time`.
    pub fn asked(&self, p: &EffectParams<'_>, time: Time) -> bool {
        let store = self.0.lock();
        let mut lists = store
            .asked
            .iter()
            .filter(|(path, t, _)| *t == p.time && *path == p.effect.path)
            .peekable();
        lists.peek().is_some() && lists.all(|(.., times)| times.contains(&time))
    }

    /// Whether the picture a kept matte was made from is still that one (none:
    /// it is gone). When it is not, the mattes on this way are of another
    /// state of the project.
    pub fn agrees(
        &self,
        p: &EffectParams<'_>,
        key: u64,
        (kept, chain): &(Kept, u64),
        picture: Option<&GpuImage>,
    ) -> Known {
        let role = usize::from(kept.shown != p.time);
        let now = picture.and_then(GpuImage::content_key);
        let mut same = match (kept.pictures[role], now) {
            (Some(a), Some(b)) if a == b => Known::Surely,
            (Some(_), Some(_)) => Known::Not,
            _ if picture.is_some() => Known::Likely,
            _ => Known::Not,
        };
        let mut store = self.0.lock();
        // A picture that is another one every time does not start it all over
        // for ever.
        if let Some(track) = store.track(p, key) {
            track.doubts = match same {
                Known::Not => track.doubts + 1,
                _ => 0,
            };
            if track.doubts > DOUBTS {
                same = Known::Likely;
            }
        }
        if same == Known::Not {
            store.start(p, key);
        } else if let Some(chain) = store.chain(*chain) {
            if let Some(kept) = chain.frames.get_mut(&kept.shown.0) {
                kept.pictures[role] = now;
            }
            if !chain.documents.contains(&p.document) {
                if chain.documents.len() >= 16 {
                    chain.documents.remove(0);
                }
                chain.documents.push(p.document);
            } else if kept.pictures[role].is_none() {
                // Only the other way to identify it was known.
                same = Known::Surely;
            }
        }
        same
    }

    /// Keeps the mattes a render came through, on from `chain`. They are
    /// submitted.
    pub fn keep(
        &self,
        gpu: &Arc<GpuContext>,
        p: &EffectParams<'_>,
        (route, key): (&Route<'_>, u64),
        chain: Option<u64>,
        frames: Vec<(Time, Kept)>,
        (mut space, looked): (Space, Option<Time>),
    ) {
        let mut store = self.0.lock();
        if !store.device.as_ref().is_some_and(|d| Arc::ptr_eq(d, gpu)) {
            // Another device (the old one was lost): nothing kept is usable.
            let clock = store.clock;
            *store = Store {
                device: Some(gpu.clone()),
                clock,
                ..Store::default()
            };
        }
        let known = |store: &mut Store| {
            store.track(p, key).and_then(|t| {
                t.chains
                    .iter()
                    .find(|c| c.documents.contains(&p.document))
                    .map(|c| c.id)
            })
        };
        let id = chain
            .filter(|id| store.chain(*id).is_some())
            .or_else(|| known(&mut store));
        if frames.is_empty() && id.is_none() {
            return;
        }
        let id = id.unwrap_or_else(|| store.start(p, key));
        space.looked = looked.map(|t| (id, t));
        // One for the viewer, one for a render beside it.
        if store.spare.len() >= 2 {
            store.spare.remove(0);
        }
        store.spare.push(space);
        store.clock += 1;
        let clock = store.clock;
        let (mut more, mut less) = (0, 0);
        if let Some(chain) = store.chain(id) {
            for (time, mut kept) in frames {
                kept.strokes = route.hash(time);
                kept.place = route.frames.iter().position(|t| *t == time).unwrap_or(0);
                kept.used = clock;
                more += size(&kept);
                less += chain.frames.insert(time.0, kept).as_ref().map_or(0, size);
            }
        }
        store.bytes = store.bytes + more - less;
        store.trim(std::env::var("LAB_BUDGET").map_or(BUDGET, |v| v.parse::<u64>().unwrap() << 20));
    }

    /// A workspace an earlier render left, best the one that has looked at the
    /// frame gone on from.
    pub fn spare(
        &self,
        gpu: &Arc<GpuContext>,
        grid: &Grid,
        from: Option<(u64, Time)>,
    ) -> Option<Space> {
        let mut store = self.0.lock();
        if !store.device.as_ref().is_some_and(|d| Arc::ptr_eq(d, gpu)) {
            return None;
        }
        let fits = |s: &Space| s.fits(grid);
        let mut spare = store.spare.iter();
        let at = spare
            .position(|s| fits(s) && from.is_some() && s.looked == from)
            .or_else(|| store.spare.iter().position(fits))?;
        Some(store.spare.swap_remove(at))
    }
}

impl Kept {
    /// `own`: the picture is that of the frame rendered.
    pub fn new(matte: Option<wgpu::Buffer>, shown: Time, picture: Option<u64>, own: bool) -> Self {
        let mut pictures = [None; 2];
        pictures[usize::from(!own)] = picture;
        Self {
            matte,
            shown,
            pictures,
            strokes: 0,
            place: 0,
            used: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A span longer than there is room for: the frames gone through last
    /// stay, and before them every 16th.
    #[test]
    fn milestones_of_a_long_span_stay() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let matte = gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 16,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let mut store = Store {
            tracks: vec![Track {
                effect: PrimPath::new("/comps/main/layers/clip/effects/roto").unwrap(),
                key: 0,
                chains: vec![Chain {
                    id: 1,
                    documents: vec![0],
                    frames: BTreeMap::new(),
                }],
                doubts: 0,
            }],
            ..Store::default()
        };
        let mut left = |last: usize| {
            for place in store.tracks[0].chains[0].frames.len()..=last {
                let kept = Kept {
                    place,
                    used: place as u64,
                    ..Kept::new(Some(matte.clone()), Time::ZERO, None, true)
                };
                store.bytes += size(&kept);
                store.tracks[0].chains[0].frames.insert(place as i64, kept);
                store.trim(20 * 16);
            }
            let chain = &store.tracks[0].chains[0];
            chain.frames.keys().copied().collect::<Vec<_>>()
        };
        assert_eq!(left(19), (0..20).collect::<Vec<_>>(), "all fit");
        let long = left(99);
        assert_eq!(long[..6], [0, 16, 32, 48, 64, 80]);
        assert_eq!(long[6..], (86..100).collect::<Vec<_>>());
    }
}
