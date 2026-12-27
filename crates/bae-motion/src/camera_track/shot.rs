//! From measured tracks to cameras: which frames to build on, where to start,
//! and growing from there until every frame has its camera.
use super::{
    Landmark, Measurements, Method, Pose, Settings, Trouble,
    bundle::{self, Free, Track, Zoom},
    geometry::{self, Pair},
};
use bae_anim::glam::{DVec2, DVec3};
use rayon::prelude::*;
use std::collections::BTreeMap;

/// Frames solved together at most; the others follow from the points.
const KEYS: usize = 80;
/// Tracks per frame, spread over the picture, that settle where the cameras
/// are; all of them then settle the last bit.
const MANY: usize = 150;
/// Starts worth more than a first look.
const HOPEFUL: usize = 4;
/// Cameras that fewer of the measurements agree with are made up: in shots they were
/// right in it was 42 % and more, in a crowd before a standing camera 27 %.
const FAIR: f64 = 1. / 3.;
/// Where not even half agree, the points have to be seen from this far apart, in degrees.
const APART: f64 = 0.6;

pub(super) struct Shot {
    pub ids: Vec<u32>,
    pub tracks: Vec<Track>,
    /// Per frame, the tracks seen, in order.
    frames: Vec<Vec<(u32, DVec2)>>,
    /// Longest side of the picture.
    long: f64,
    /// Pixels a good measurement may be off.
    slack: f64,
    zoom: Option<f64>,
    each: bool,
    /// The gain too small to go on for.
    enough: f64,
}

/// Cameras and points so far.
#[derive(Clone)]
pub(super) struct Solved {
    pub cameras: Vec<Option<Pose>>,
    pub points: Vec<Option<DVec3>>,
    pub method: Method,
    anchor: usize,
}
/// The methods of one shot: what each has given so far.
struct Ways<'a> {
    shot: &'a Shot,
    keys: &'a [usize],
    cancelled: Check<'a>,
    /// Where a moving camera could start.
    starts: Option<Result<Vec<Start>, Trouble>>,
    moving: Option<Result<Solved, Trouble>>,
    pan: Option<Result<Solved, Trouble>>,
}

impl<'a> Ways<'a> {
    fn new(shot: &'a Shot, keys: &'a [usize], cancelled: Check<'a>) -> Self {
        Self {
            shot,
            keys,
            cancelled,
            starts: None,
            moving: None,
            pan: None,
        }
    }

    /// Which to try first, second and third: Detect Automatically.
    fn order(&mut self) -> [Method; 3] {
        let (shot, keys, cancelled) = (self.shot, self.keys, self.cancelled);
        let (pan, starts) = rayon::join(
            || shot.tripod(keys, false, cancelled),
            || shot.look(keys, false, cancelled),
        );
        let off = pan.as_ref().map(|p| shot.misfit(p, keys));
        let turned = match (&pan, off) {
            (Ok(pan), Ok(off)) => {
                if off < 0.2 * shot.slack || starts.as_ref().is_ok_and(|s| shot.explains(pan, s)) {
                    self.starts = Some(starts);
                    true
                } else {
                    let moving = starts.and_then(|s| shot.moving(keys, s, cancelled));
                    let turns = |m| shot.turns(off, shot.misfit(m, keys));
                    let turned = moving.as_ref().map_or(true, turns);
                    self.moving = Some(moving);
                    turned
                }
            }
            _ => {
                self.starts = Some(starts);
                false
            }
        };
        self.pan = Some(pan);
        match turned {
            true => [Method::Tripod, Method::Typical, Method::Flat],
            false => [Method::Typical, Method::Tripod, Method::Flat],
        }
    }

    /// The shot by `method`; `auto`: nobody said that it is one.
    fn solve(&mut self, method: Method, auto: bool) -> Result<Solved, Trouble> {
        let (shot, keys, cancelled) = (self.shot, self.keys, self.cancelled);
        let look = |flat| shot.look(keys, flat, cancelled);
        match method {
            Method::Tripod => {
                (self.pan.take()).unwrap_or_else(|| shot.tripod(keys, !auto, cancelled))
            }
            Method::Typical => self.moving.take().unwrap_or_else(|| {
                let starts = self.starts.take().unwrap_or_else(|| look(false));
                shot.moving(keys, starts?, cancelled)
            }),
            Method::Flat => shot.moving(keys, look(true)?, cancelled),
        }
    }
}

/// A few frames reconstructed.
#[derive(Clone)]
struct Start {
    error: f64,
    solved: Solved,
    /// Which key frame they started at.
    from: usize,
    few: Vec<usize>,
    /// The frames to go on with.
    near: Vec<usize>,
}
type Check<'a> = &'a (dyn Fn() -> bool + Sync);
type Exported = (Vec<Pose>, BTreeMap<u32, Landmark>, f64);

impl Shot {
    pub fn new(measured: &[Measurements], size: [u32; 2], zoom: Option<f64>, each: bool) -> Self {
        let mut at = BTreeMap::new();
        let mut ids = Vec::new();
        let mut tracks: Vec<Track> = Vec::new();
        let frames = measured
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let mut seen: Vec<_> = f
                    .samples
                    .iter()
                    .map(|s| {
                        let t = *at.entry(s.id).or_insert_with(|| {
                            ids.push(s.id);
                            tracks.push(Track::default());
                            ids.len() - 1
                        });
                        tracks[t].seen.push((i as u32, s.xy()));
                        (t as u32, s.xy())
                    })
                    .collect();
                seen.sort_by_key(|(t, _)| *t);
                seen
            })
            .collect();
        let long = f64::from(size[0].max(size[1]));
        Self {
            ids,
            tracks,
            frames,
            long,
            slack: (long / 1200.).max(1.),
            zoom,
            each,
            enough: 1e-4,
        }
    }

    /// Whether two frames in a row have next to nothing in common.
    pub fn cut(&self) -> bool {
        (1..self.frames.len()).any(|f| self.shared(f - 1, f).len() < 6)
    }

    /// Cameras relative to the first, and the points that fit, with how far
    /// off they are on average.
    pub fn export(&self, solved: Solved) -> Result<Exported, Trouble> {
        let method = solved.method;
        let mut cameras: Vec<Pose> = solved
            .cameras
            .into_iter()
            .collect::<Option<_>>()
            .ok_or(Trouble::Links)?;
        let origin = cameras[0];
        // No camera layer can be made of it.
        if origin.zoom < crate::camera::MIN_ZOOM {
            return Err(Trouble::Wide);
        }
        let inverse = origin.quat().conjugate();
        for c in &mut cameras {
            c.center = (inverse * (c.position() - origin.position())).to_array();
            c.rotation = (inverse * c.quat()).normalize().to_array();
        }
        let mut points = BTreeMap::new();
        let mut found = vec![0; cameras.len()];
        let mut apart = Vec::new();
        let (mut sum, mut count) = (0., 0);
        for ((track, point), &id) in self.tracks.iter().zip(&solved.points).zip(&self.ids) {
            let Some(point) = *point else { continue };
            let world = inverse * (point - origin.position());
            let (mut off, mut near) = (0., 0);
            for &(f, xy) in &track.seen {
                if let Some(e) = cameras[f as usize]
                    .pixel(world)
                    .map(|p| p.distance(xy))
                    .filter(|e| *e < 4. * self.slack)
                {
                    off += e;
                    near += 1;
                    found[f as usize] += 1;
                }
            }
            if near < 2 || near * 2 < track.seen.len() {
                continue;
            }
            sum += off;
            count += near;
            if let [(first, _), .., (last, _)] = track.seen[..] {
                let [a, b] = [first, last].map(|f| world - cameras[f as usize].position());
                apart.push(a.angle_between(b).to_degrees());
            }
            points.insert(
                id,
                Landmark {
                    world: world.to_array(),
                    error: off / near as f64,
                },
            );
        }
        let worst = (0..found.len()).min_by_key(|f| found[*f]).unwrap_or(0);
        if points.len() < 6 || found[worst] < 6 {
            return Err(Trouble::Lost {
                frame: worst,
                near: found[worst],
                seen: self.frames[worst].len(),
            });
        }
        let share = count as f64 / self.frames.iter().map(Vec::len).sum::<usize>() as f64;
        if share < FAIR || (method != Method::Tripod && share < 0.5 && median(apart) < APART) {
            return Err(Trouble::Few(share));
        }
        Ok((cameras, points, sum / count as f64))
    }

    /// The tracks two frames share.
    fn shared(&self, a: usize, b: usize) -> Vec<(u32, Pair)> {
        let (a, b) = (&self.frames[a], &self.frames[b]);
        let mut out = Vec::with_capacity(a.len().min(b.len()));
        let mut j = 0;
        for &(t, x) in a {
            while j < b.len() && b[j].0 < t {
                j += 1;
            }
            if j < b.len() && b[j].0 == t {
                out.push((t, (x, b[j].1)));
            }
        }
        out
    }

    /// Frames far enough apart to tell something new, near enough to share
    /// most of their tracks.
    fn keys(&self) -> Vec<usize> {
        let n = self.frames.len();
        let mut apart = 0.03 * self.long;
        loop {
            let mut keys = vec![0];
            for f in 1..n {
                let last = keys[keys.len() - 1];
                let shared = self.shared(last, f);
                let share = shared.len() as f64 / self.frames[last].len().max(1) as f64;
                let moved = median(shared.iter().map(|(_, (a, b))| a.distance(*b)));
                if f == n - 1 || f - last >= n.div_ceil(12) || share < 0.6 || moved > apart {
                    keys.push(f);
                }
            }
            if keys.len() <= KEYS || apart > self.long {
                return keys;
            }
            apart *= 1.4;
        }
    }

    fn zoom_mode(&self) -> Zoom {
        match (self.zoom, self.each) {
            (Some(_), _) => Zoom::Fixed,
            (None, true) => Zoom::Each,
            (None, false) => Zoom::Shared,
        }
    }

    /// The longest tracks, enough of them in each of the frames `keys`, and
    /// which they are here.
    fn thin(&self, keys: &[usize]) -> Option<(Self, Vec<usize>)> {
        if keys.iter().all(|&k| self.frames[k].len() <= MANY * 5 / 4) {
            return None;
        }
        let mut key = vec![usize::MAX; self.frames.len()];
        for (i, &k) in keys.iter().enumerate() {
            key[k] = i;
        }
        // Which of the key frames saw a track, and in which part of the picture:
        // four by three in a wide one.
        let seen = |t: usize| {
            let places = self.tracks[t].seen.iter().map(|(f, xy)| {
                let part = ((*xy / self.long + 0.5) * 4.).clamp(DVec2::ZERO, DVec2::splat(3.));
                (key[*f as usize], part.x as usize + 4 * part.y as usize)
            });
            places.filter(|(k, _)| *k != usize::MAX)
        };
        let mut order: Vec<usize> = (0..self.tracks.len()).collect();
        order.sort_by_cached_key(|&t| std::cmp::Reverse(seen(t).count()));
        let mut count = vec![[0; 16]; keys.len()];
        let mut which = Vec::new();
        for t in order {
            if seen(t).any(|(k, part)| count[k][part] < MANY / 12) {
                seen(t).for_each(|(k, part)| count[k][part] += 1);
                which.push(t);
            }
        }
        which.sort_unstable();
        let mut at = vec![u32::MAX; self.tracks.len()];
        for (i, &t) in which.iter().enumerate() {
            at[t] = i as u32;
        }
        let kept = |frame: &Vec<(u32, DVec2)>| {
            let all = frame.iter().map(|&(t, xy)| (at[t as usize], xy));
            all.filter(|(t, _)| *t != u32::MAX).collect()
        };
        let thin = Self {
            ids: which.iter().map(|&t| self.ids[t]).collect(),
            tracks: which.iter().map(|&t| self.tracks[t].clone()).collect(),
            frames: self.frames.iter().map(kept).collect(),
            enough: 1e-3,
            ..*self
        };
        Some((thin, which))
    }

    /// The cameras by the method `settings` names. Detect Automatically takes the method
    /// that explains the shot best, and the others in turn while one gives nothing.
    pub fn solve(
        &self,
        settings: Settings,
        cancelled: Check<'_>,
    ) -> Result<(Method, Exported), Vec<(Method, Trouble)>> {
        let first = settings.first_method();
        let keys = self.keys();
        let flat = |&k: &usize| {
            let at: Vec<Pair> = self.frames[k].iter().map(|(_, xy)| (*xy, *xy)).collect();
            !geometry::spread(&at, self.long)
        };
        if keys.iter().filter(|k| flat(k)).count() * 2 > keys.len() {
            return Err(vec![(first, Trouble::Features)]);
        }
        let thin = self.thin(&keys);
        let few = thin.as_ref().map_or(self, |(few, _)| few);
        let whole = |solved: Solved| -> Result<(Method, Exported), Trouble> {
            let mut solved = solved;
            if let Some((_, which)) = &thin {
                let mut points = vec![None; self.tracks.len()];
                for (point, &t) in solved.points.iter().zip(which) {
                    points[t] = *point;
                }
                solved.points = points;
                self.place(&mut solved, 0.3);
                self.prune(&mut solved, &keys);
                self.adjust(&mut solved, &keys, (5, self.enough), cancelled);
            }
            if cancelled() {
                return Err(Trouble::Stopped);
            }
            self.finish(&mut solved, &keys, cancelled)?;
            Ok((solved.method, self.export(solved)?))
        };
        let mut ways = Ways::new(few, &keys, cancelled);
        let order = match settings.method {
            1 => ways.order().to_vec(),
            _ => vec![first],
        };
        let mut tried = Vec::new();
        for method in order {
            match ways.solve(method, settings.method == 1).and_then(&whole) {
                Ok(solved) => return Ok(solved),
                Err(Trouble::Stopped) => return Err(vec![(method, Trouble::Stopped)]),
                Err(trouble) => tried.push((method, trouble)),
            }
        }
        Err(tried)
    }

    /// Mean distance of the measurements from what `solved` says, no single
    /// one counting more than a few pixels.
    fn misfit(&self, solved: &Solved, keys: &[usize]) -> f64 {
        let most = 4. * self.slack;
        let (mut sum, mut count) = (0., 0);
        for &k in keys {
            let Some(camera) = solved.cameras[k] else {
                continue;
            };
            for &(t, xy) in &self.frames[k] {
                if self.tracks[t as usize].seen.len() < 3 {
                    continue;
                }
                sum += solved.points[t as usize]
                    .and_then(|p| camera.pixel(p))
                    .map_or(most, |p| p.distance(xy).min(most));
                count += 1;
            }
        }
        sum / f64::from(count.max(1))
    }

    // ------------------------------------------------------------- tripods

    /// Unless `sure`, only for a shot a turning camera could have made.
    fn tripod(&self, keys: &[usize], sure: bool, cancelled: Check<'_>) -> Result<Solved, Trouble> {
        // Widely spaced frames tell the focal length.
        let mut pairs = Vec::new();
        for (i, &a) in keys.iter().enumerate() {
            let mut best: Option<Vec<Pair>> = None;
            for &b in &keys[i + 1..] {
                let shared = self.shared(a, b);
                if shared.len() < 6.max(self.frames[a].len() / 4) {
                    break;
                }
                best = Some(shared.into_iter().map(|(_, p)| p).collect());
            }
            pairs.extend(best);
        }
        let spread = |p: &Vec<Pair>| median(p.iter().map(|(a, b)| a.distance(*b)));
        pairs.sort_by(|a, b| spread(b).total_cmp(&spread(a)));
        pairs.truncate(8);
        if pairs.is_empty() {
            return Err(Trouble::Links);
        }
        let cost = |f: f64| {
            let sum: f64 = pairs
                .iter()
                .map(|p| geometry::turned(p, f, self.slack, self.each).1)
                .sum();
            sum / pairs.len() as f64
        };
        let zoom = self.zoom.unwrap_or_else(|| {
            let at = |i: i32| self.long * (f64::from(i) * 0.06).exp();
            // Between equals, a common lens.
            (-20..=36)
                .map(|i| (cost(at(i)) + 2e-4 * f64::from(i.abs()), at(i)))
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .expect("focal lengths")
                .1
        });
        let off = cost(zoom);
        if !sure && off > 2.5 * self.slack {
            return Err(Trouble::Off(off));
        }
        let middle = (0..keys.len())
            .max_by_key(|&i| (self.frames[keys[i]].len(), i.min(keys.len() - 1 - i)))
            .expect("keys");
        let mut solved = Solved {
            cameras: vec![None; self.frames.len()],
            points: vec![None; self.tracks.len()],
            method: Method::Tripod,
            anchor: keys[middle],
        };
        solved.cameras[keys[middle]] = Some(Pose::new(zoom));
        self.place(&mut solved, 0.);
        self.grow(&mut solved, keys, middle, true, cancelled)?;
        Ok(solved)
    }

    // ------------------------------------------------------- moving cameras

    /// Reconstructs a few frames here and there, in several ways each: the
    /// best fits first.
    fn look(
        &self,
        keys: &[usize],
        flat: bool,
        cancelled: Check<'_>,
    ) -> Result<Vec<Start>, Trouble> {
        // Start where many tracks show much depth.
        let mut starts = Vec::new();
        for i in 0..keys.len() {
            for j in i + 1..keys.len() {
                let shared = self.shared(keys[i], keys[j]);
                if shared.len() < 8.max(self.frames[keys[i]].len() / 4) {
                    break;
                }
                let pairs: Vec<_> = shared.iter().map(|(_, p)| *p).collect();
                if !geometry::spread(&pairs, self.long) {
                    continue;
                }
                let zoom = self.zoom.unwrap_or(self.long);
                let depth = geometry::turned(&pairs, zoom, 0.02 * self.long, false).1;
                starts.push((shared.len() as f64 * depth, i, j));
            }
        }
        if starts.is_empty() {
            return Err(Trouble::Features);
        }
        starts.sort_by(|a, b| b.0.total_cmp(&a.0));
        // One start per stretch of the shot.
        let mut apart: Vec<(usize, usize)> = Vec::new();
        for (_, i, j) in starts {
            if apart
                .iter()
                .all(|&(a, b)| a.abs_diff(i) + b.abs_diff(j) > 2)
            {
                apart.push((i, j));
                if apart.len() == 4 {
                    break;
                }
            }
        }
        let mut starts: Vec<_> = apart
            .par_iter()
            .flat_map(|&(i, j)| self.starts(keys, i, j, flat, cancelled))
            .collect();
        starts.sort_by(|a, b| a.error.total_cmp(&b.error));
        Ok(starts)
    }

    /// Whether a camera that only turns, `pan` off, does as well as one that
    /// moves.
    fn turns(&self, pan: f64, moving: f64) -> bool {
        pan < 1.25 * moving + 0.03 * self.slack
    }
    /// The same wherever `starts` were made: that is where depth would show.
    fn explains(&self, pan: &Solved, starts: &[Start]) -> bool {
        starts.iter().enumerate().all(|(i, start)| {
            starts[..i].iter().any(|better| better.few == start.few)
                || self.turns(self.misfit(pan, &start.few), start.error)
        })
    }

    fn moving(
        &self,
        keys: &[usize],
        mut starts: Vec<Start>,
        cancelled: Check<'_>,
    ) -> Result<Solved, Trouble> {
        // A few frames tell which could be right; more, which is.
        starts.truncate(HOPEFUL);
        let mut grown: Vec<_> = starts
            .into_par_iter()
            .filter_map(|mut start| {
                let from = start.near.binary_search(&keys[start.from]).expect("start");
                self.grow(&mut start.solved, &start.near, from, true, cancelled)
                    .ok()?;
                start.error = self.misfit(&start.solved, &start.near);
                Some(start)
            })
            .collect();
        if cancelled() {
            return Err(Trouble::Stopped);
        }
        grown.sort_by(|a, b| a.error.total_cmp(&b.error));
        // The next best where the best leads nowhere.
        let mut trouble = None;
        for Start {
            mut solved, from, ..
        } in grown
        {
            let grown = self.grow(&mut solved, keys, from, true, cancelled);
            match grown.and_then(|()| self.fair(&solved, keys)) {
                Ok(()) => return Ok(solved),
                Err(Trouble::Stopped) => return Err(Trouble::Stopped),
                Err(e) => trouble = trouble.or(Some(e)),
            }
        }
        Err(trouble.unwrap_or(Trouble::Depth))
    }

    /// Whether enough of what the frames `keys` measured is where `solved` sees it.
    fn fair(&self, solved: &Solved, keys: &[usize]) -> Result<(), Trouble> {
        let (mut near, mut all) = (0, 0);
        for &k in keys {
            let Some(camera) = solved.cameras[k] else {
                continue;
            };
            all += self.frames[k].len();
            let fits = |&&(t, xy): &&(u32, DVec2)| {
                let seen = solved.points[t as usize].and_then(|p| camera.pixel(p));
                seen.is_some_and(|p| p.distance(xy) < 4. * self.slack)
            };
            near += self.frames[k].iter().filter(fits).count();
        }
        let share = near as f64 / all.max(1) as f64;
        if share < FAIR {
            return Err(Trouble::Few(share));
        }
        Ok(())
    }

    /// Reconstructions of a few frames around two, from several focal lengths:
    /// how badly each fits, and the frames to go on with.
    fn starts(
        &self,
        keys: &[usize],
        i: usize,
        j: usize,
        flat: bool,
        cancelled: Check<'_>,
    ) -> Vec<Start> {
        let (a, b) = (keys[i], keys[j]);
        let shared: Vec<Pair> = self.shared(a, b).into_iter().map(|(_, p)| p).collect();
        let plane = geometry::homography(&shared, self.long, self.slack);
        let planar = plane.len() >= 6 && plane.len() * 10 >= shared.len() * 8;
        let epipolar = (!flat && shared.len() >= 8)
            .then(|| geometry::fundamental(&shared, self.long, self.slack))
            .flatten();
        let zooms = match self.zoom {
            Some(z) => vec![z],
            None => [0.6, 0.9, 1.3, 1.9, 3.].map(|z| z * self.long).to_vec(),
        };
        let method = if flat || planar {
            Method::Flat
        } else {
            Method::Typical
        };
        // The frames between, and as many around.
        let reach = (j - i).max(3);
        let near: Vec<usize> = {
            let lo = i.saturating_sub(reach / 2);
            let hi = (j + reach / 2).min(keys.len() - 1);
            let step = (hi - lo).div_ceil(7).max(1);
            let mut near: Vec<_> = (lo..=hi).step_by(step).chain([i, j]).collect();
            near.sort_unstable();
            near.dedup();
            near.into_iter().map(|k| keys[k]).collect()
        };
        // At least three: two do not tell the focal length.
        let mut few: Vec<_> = near
            .iter()
            .copied()
            .filter(|f| (a..=b).contains(f))
            .collect();
        if few.len() < 3 {
            few.clone_from(&near);
        }
        let from = few.binary_search(&a).expect("start");
        let from_zoom = |zoom: f64| {
            let mut out = Vec::new();
            let mut poses = Vec::new();
            if let Some(f) = epipolar {
                poses.extend(geometry::from_epipolar(
                    f, &shared, self.long, zoom, self.slack,
                ));
            }
            if planar || flat {
                poses.extend(geometry::from_plane(&plane, self.long, zoom));
            }
            for pose in poses {
                let mut solved = Solved {
                    cameras: vec![None; self.frames.len()],
                    points: vec![None; self.tracks.len()],
                    method,
                    anchor: a,
                };
                solved.cameras[a] = Some(Pose::new(zoom));
                solved.cameras[b] = Some(pose);
                self.place(&mut solved, 0.);
                if self.grow(&mut solved, &few, from, false, cancelled).is_ok() {
                    out.push(Start {
                        error: self.misfit(&solved, &few),
                        solved,
                        from: i,
                        few: few.clone(),
                        near: near.clone(),
                    });
                }
            }
            out
        };
        zooms.into_par_iter().flat_map(from_zoom).collect()
    }

    // -------------------------------------------------------------- growing

    /// Gives the frames `keys` their cameras, outwards from `keys[from]`;
    /// unless `full`, only as well as telling right from wrong takes.
    fn grow(
        &self,
        solved: &mut Solved,
        keys: &[usize],
        from: usize,
        full: bool,
        cancelled: Check<'_>,
    ) -> Result<(), Trouble> {
        let mut known = keys
            .iter()
            .filter(|&&k| solved.cameras[k].is_some())
            .count();
        let mut due = (known + 2).max(4);
        let after = keys[from..].iter().zip(keys[from..].iter().skip(1));
        let before = keys[..=from]
            .iter()
            .rev()
            .zip(keys[..=from].iter().rev().skip(1));
        // Both directions in turns, so both ends rest on the same middle.
        let (mut after, mut before) = (after, before);
        loop {
            let next = [after.next(), before.next()];
            if next == [None; 2] {
                break;
            }
            for (&near, &k) in next.into_iter().flatten() {
                if cancelled() {
                    return Err(Trouble::Stopped);
                }
                if solved.cameras[k].is_some() {
                    continue;
                }
                let start = |solved: &Solved| solved.cameras[near].ok_or(Trouble::Links);
                let camera = match self.resect(solved, k, start(solved)?) {
                    // What each camera is off by adds up towards the ends of a
                    // shot, and is only put right now and then.
                    Err(Trouble::Lost { .. }) if full => {
                        self.adjust(solved, keys, (8, 1e-3), cancelled);
                        self.place(solved, 1.5);
                        due = known * 3 / 2 + 1;
                        self.resect(solved, k, start(solved)?)?
                    }
                    found => found?,
                };
                solved.cameras[k] = Some(camera);
                known += 1;
                self.place(solved, 1.5);
                if known >= due {
                    self.adjust(solved, keys, (4, 3e-3), cancelled);
                    self.place(solved, 1.5);
                    due = known * 3 / 2 + 1;
                }
            }
        }
        self.place(solved, 0.3);
        if !full {
            self.adjust(solved, keys, (4, 1e-2), cancelled);
            return Ok(());
        }
        self.adjust(solved, keys, (25, 1e-2), cancelled);
        // Points a wrong camera kept out, or that slid: once more.
        self.place(solved, 0.3);
        self.prune(solved, keys);
        self.adjust(solved, keys, (15, self.enough), cancelled);
        Ok(())
    }

    fn resect(&self, solved: &Solved, frame: usize, start: Pose) -> Result<Pose, Trouble> {
        let seen: Vec<_> = self.frames[frame]
            .iter()
            .filter_map(|&(t, xy)| Some((solved.points[t as usize]?, xy)))
            .collect();
        if seen.len() < 6 {
            return Err(Trouble::Links);
        }
        let free = Free {
            position: solved.method != Method::Tripod,
            zoom: if self.each && self.zoom.is_none() {
                Zoom::Each
            } else {
                Zoom::Fixed
            },
            anchor: 0,
        };
        let pose = geometry::resect(start, &seen, free, self.slack);
        let near = seen
            .iter()
            .filter(|(p, xy)| {
                pose.pixel(*p)
                    .is_some_and(|v| v.distance(*xy) < 4. * self.slack)
            })
            .count();
        if near < 6 || near * 4 < seen.len() {
            let seen = seen.len();
            return Err(Trouble::Lost { frame, near, seen });
        }
        Ok(pose)
    }

    /// Gives points to tracks seen from directions at least `degrees` apart.
    fn place(&self, solved: &mut Solved, degrees: f64) {
        let near = (degrees.to_radians()).cos();
        let Solved {
            cameras,
            points,
            method,
            ..
        } = solved;
        let found = |track: &Track| {
            let mut rays = track
                .seen
                .iter()
                .filter_map(|&(f, xy)| Some((cameras[f as usize]?, xy)));
            if *method == Method::Tripod {
                return rays.next().map(|(c, xy)| ray(c, xy));
            }
            let rays: Vec<_> = rays.collect();
            if rays.len() < 2 {
                return None;
            }
            let (first, last) = (rays[0], rays[rays.len() - 1]);
            let wide = |a: (Pose, DVec2), b: (Pose, DVec2)| ray(a.0, a.1).dot(ray(b.0, b.1)) < near;
            if degrees > 0.
                && !wide(first, last)
                && !wide(first, rays[rays.len() / 2])
                && !wide(rays[rays.len() / 2], last)
            {
                return None;
            }
            let p = geometry::triangulate(rays.iter().copied())?;
            let fits = rays
                .iter()
                .filter(|(c, xy)| {
                    c.pixel(p)
                        .is_some_and(|v| v.distance(*xy) < 3. * self.slack)
                })
                .count();
            (fits >= 2 && fits * 3 >= rays.len() * 2).then_some(p)
        };
        self.tracks
            .par_iter()
            .with_min_len(100)
            .zip(points)
            .filter(|(_, point)| point.is_none())
            .for_each(|(track, point)| *point = found(track));
    }

    /// Bundle adjustment of the frames `keys` that have a camera.
    fn adjust(
        &self,
        solved: &mut Solved,
        keys: &[usize],
        rounds: (usize, f64),
        cancelled: Check<'_>,
    ) {
        let known: Vec<usize> = keys
            .iter()
            .copied()
            .filter(|&k| solved.cameras[k].is_some())
            .collect();
        let mut at = vec![u32::MAX; self.frames.len()];
        for (i, &k) in known.iter().enumerate() {
            at[k] = i as u32;
        }
        let mut cameras: Vec<_> = known
            .iter()
            .map(|&k| solved.cameras[k].expect("known"))
            .collect();
        let mut which = Vec::new();
        let mut tracks = Vec::new();
        let mut points = Vec::new();
        for (t, track) in self.tracks.iter().enumerate() {
            let Some(p) = solved.points[t] else { continue };
            let seen: Vec<_> = track
                .seen
                .iter()
                .filter(|(f, _)| at[*f as usize] != u32::MAX)
                .map(|&(f, xy)| (at[f as usize], xy))
                .collect();
            if seen.len() >= 2 {
                which.push(t);
                tracks.push(Track { seen });
                points.push(p);
            }
        }
        let error = median(tracks.iter().zip(&points).flat_map(|(t, p)| {
            t.seen
                .iter()
                .filter_map(|&(c, xy)| Some(cameras[c as usize].pixel(*p)?.distance(xy)))
        }));
        // Good measurements agree to a fraction of a pixel, blurred ones do
        // not: what counts as off follows the shot.
        let scale = (2. * error).clamp(0.25 * self.slack, 2. * self.slack);
        let free = Free {
            position: solved.method != Method::Tripod,
            // Two views do not tell the zoom from the depth.
            zoom: if known.len() < 3 {
                Zoom::Fixed
            } else {
                self.zoom_mode()
            },
            anchor: at[solved.anchor] as usize,
        };
        bundle::adjust(
            &mut cameras,
            &mut points,
            &tracks,
            free,
            scale,
            rounds,
            cancelled,
        );
        for (&k, c) in known.iter().zip(&cameras) {
            solved.cameras[k] = Some(*c);
        }
        for (&t, p) in which.iter().zip(&points) {
            solved.points[t] = Some(*p);
        }
    }

    /// Drops points most of whose track lies elsewhere.
    fn prune(&self, solved: &mut Solved, keys: &[usize]) {
        let mut key = vec![false; self.frames.len()];
        for &k in keys {
            key[k] = true;
        }
        for (track, point) in self.tracks.iter().zip(&mut solved.points) {
            let Some(p) = *point else { continue };
            let (mut near, mut all) = (0, 0);
            for &(f, xy) in track.seen.iter().filter(|(f, _)| key[*f as usize]) {
                let Some(c) = solved.cameras[f as usize] else {
                    continue;
                };
                all += 1;
                near += usize::from(c.pixel(p).is_some_and(|v| v.distance(xy) < 3. * self.slack));
            }
            if near < 2 || near * 2 < all {
                *point = None;
            }
        }
    }

    /// The frames between the solved ones, and the points only they saw.
    fn finish(
        &self,
        solved: &mut Solved,
        keys: &[usize],
        cancelled: Check<'_>,
    ) -> Result<(), Trouble> {
        // The first and the last frame are keys.
        let gaps: Vec<_> = keys.windows(2).map(|k| k[0] + 1..k[1]).collect();
        for _ in 0..2 {
            let known = &*solved;
            let between = |gap: std::ops::Range<usize>| {
                let mut last = known.cameras[gap.start - 1].ok_or(Trouble::Links)?;
                gap.map(|f| {
                    if cancelled() {
                        return Err(Trouble::Stopped);
                    }
                    last = self.resect(known, f, known.cameras[f].unwrap_or(last))?;
                    Ok((f, last))
                })
                .collect::<Result<Vec<_>, Trouble>>()
            };
            let found: Vec<_> = gaps
                .par_iter()
                .cloned()
                .map(between)
                .collect::<Result<_, _>>()?;
            for (f, camera) in found.into_iter().flatten() {
                solved.cameras[f] = Some(camera);
            }
            // All measurements of a point, not only those of the keys.
            let Solved {
                cameras, points, ..
            } = &mut *solved;
            self.tracks
                .par_iter()
                .with_min_len(100)
                .zip(points)
                .for_each(|(track, point)| {
                    if let Some(p) = point {
                        *p = geometry::settle(*p, cameras, &track.seen, 0.5 * self.slack);
                    }
                });
            self.place(solved, 0.3);
        }
        Ok(())
    }
}

pub(super) fn median(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut values: Vec<f64> = values.into_iter().collect();
    if values.is_empty() {
        return 0.;
    }
    let mid = values.len() / 2;
    *values.select_nth_unstable_by(mid, f64::total_cmp).1
}

/// Direction in the world of a pixel relative to the optical centre.
fn ray(pose: Pose, xy: DVec2) -> DVec3 {
    (pose.quat() * xy.extend(pose.zoom)).normalize()
}
