//! The water of Wave World: how high it is on a grid, a ninetieth of a second after another.
//!
//! What AE 26.2.1 does, from pictures of single producers step by step: shallow water whose
//! waves are as fast as it is deep, moved along the rows and then down the columns, each
//! solved at once with where the water is going (so no speed is too high). A producer presses
//! on the water; nothing is added to it.
use rustc_hash::FxHasher;
use std::hash::Hasher;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Steps a second, whatever the comp's frames are.
pub(super) const RATE: f64 = 90.;
/// How far a wave gets in a step, in the grid's columns, for each of them, at Wave Speed 1
/// where the water is 1 deep.
const PACE: f64 = 0.00435;
/// How much a producer presses with Amplitude 1: a bar; a ring of a tenth of the layer.
const PRESS: f64 = 0.625;
/// A state is kept this often for going back to.
const MILESTONE: u32 = 450;
/// What is kept at most.
const MOST_BYTES: usize = 48 << 20;
/// How many steps it takes until what comes up a slope is as usual, and no more does: about
/// what keeps the water as calm as AE's for minutes.
const SETTLES: f32 = 2000.;
/// How long the waves are worked on where nothing may wait for them.
const PATIENCE: f64 = 0.012;

/// One of the two producers, in nodes of the grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Producer {
    pub bar: bool,
    pub at: [f64; 2],
    /// Width and height or length, as parts of the grid's width, times its nodes.
    pub reach: [f64; 2],
    /// In radians.
    pub angle: f64,
    pub amplitude: f64,
    /// Times a second.
    pub frequency: f64,
    /// In radians.
    pub phase: f64,
}

/// What a step goes by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Weather {
    pub speed: f64,
    pub damping: f64,
    pub producers: [Producer; 2],
    /// Where the ground is, seen from the water's level: `ground[0] + ground[1] * grey`.
    pub ground: [f64; 2],
}

/// The grid: its nodes, with one spare column or row where waves go out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Grid {
    pub columns: usize,
    pub rows: usize,
    /// Left, top, right, bottom: waves go out there, and nothing comes back.
    pub open: [bool; 4],
}

impl Grid {
    pub fn size(&self) -> [usize; 2] {
        let spare = |i| usize::from(self.open[i]);
        [
            self.columns + spare(0) + spare(2),
            self.rows + spare(1) + spare(3),
        ]
    }
}

/// How the water is after a whole number of steps.
#[derive(Clone)]
struct Water {
    step: u32,
    /// Of everything that led to it.
    history: u64,
    height: Vec<f32>,
    /// How fast it rises, by what runs along the rows and the columns; and how much faster
    /// it got last.
    rises: [Vec<f32>; 2],
    faster: [Vec<f32>; 2],
    /// What comes up its slopes, the mean of the last seconds.
    climbs: [Vec<f32>; 2],
}

/// The water of the last pictures.
#[derive(Default)]
pub(super) struct Waters {
    kept: Mutex<Vec<Arc<Water>>>,
}

fn hash(seed: u64, words: impl IntoIterator<Item = u64>) -> u64 {
    let mut h = FxHasher::default();
    h.write_u64(seed);
    words.into_iter().for_each(|w| h.write_u64(w));
    h.finish()
}

impl Weather {
    fn hash(&self) -> u64 {
        let producers = self.producers.iter().flat_map(|p| {
            [
                f64::from(u8::from(p.bar)),
                p.at[0],
                p.at[1],
                p.reach[0],
                p.reach[1],
                p.angle,
                p.amplitude,
                p.frequency,
                p.phase,
            ]
        });
        let all = [self.speed, self.damping, self.ground[0], self.ground[1]];
        hash(0, all.into_iter().chain(producers).map(f64::to_bits))
    }
}

impl Producer {
    /// How it presses on every node, the mean over the node's cell.
    fn shape(&self, [nx, ny]: [usize; 2]) -> Vec<f32> {
        const PARTS: usize = 8;
        let mut out = vec![0f32; nx * ny];
        // (A smaller one would be between the nodes.)
        let [a, b] = match self.bar {
            true => [0.5 * self.reach[0], 0.15 * self.reach[1]],
            false => self.reach.map(|v| v.max(0.2)),
        };
        if a <= 0. || b <= 0. {
            return out;
        }
        let part = match self.bar {
            true => PRESS,
            // The wider, the less.
            false => PRESS * 0.1 * nx as f64 / (a * b).sqrt(),
        };
        // (A ring is half a node further up and left, counted from a cell's corner.)
        let [cx, cy] = match self.bar {
            true => self.at,
            false => self.at.map(|v| v - 0.44),
        };
        let far = if self.bar { a.hypot(b) } else { 1.5 * a.max(b) } + 1.;
        let span = |c: f64, n: usize| {
            let within = |v: f64| v.clamp(0., n as f64) as usize;
            within(c - far)..within(c + far + 2.)
        };
        let (sin, cos) = self.angle.sin_cos();
        let aside = |k: usize| (k as f64 + 0.5) / PARTS as f64 - 0.5;
        for y in span(cy, ny) {
            for x in span(cx, nx) {
                let mut sum = 0.;
                for i in 0..PARTS * PARTS {
                    let dx = x as f64 + aside(i % PARTS) - cx;
                    let dy = y as f64 + aside(i / PARTS) - cy;
                    let u = (dx * cos + dy * sin) / a;
                    let v = (dy * cos - dx * sin) / b;
                    if !self.bar {
                        let off = u.hypot(v) - 1.;
                        if off.abs() <= 0.5 {
                            sum += (-9. * off * off).exp();
                        }
                    } else if u.abs() < 1. && v.abs() < 1. {
                        let quarter = std::f64::consts::FRAC_PI_2;
                        sum += (quarter * u).cos() * (quarter * v).cos();
                    }
                }
                out[y * nx + x] = (part * sum / (PARTS * PARTS) as f64) as f32;
            }
        }
        out
    }
}

/// What a step works with.
struct Basin<'a> {
    grid: Grid,
    /// How light the ground is on every node; none: no picture of it.
    grey: Option<&'a [f32]>,
    /// The ground, and of what.
    ground: Vec<f32>,
    ground_of: Option<[f64; 2]>,
    shapes: [(Option<Producer>, Vec<f32>); 2],
    presses: Vec<f32>,
    before: Vec<f32>,
    /// From the node before to this one: how much goes for how steep it is.
    runs: Vec<f32>,
    flows: Vec<f32>,
    passed: Vec<f32>,
    solved: Vec<f32>,
}

impl<'a> Basin<'a> {
    fn new(grid: Grid, grey: Option<&'a [f32]>) -> Self {
        let [nx, ny] = grid.size();
        // (With room for the node after the last, of a row or of a column.)
        let more = || vec![0f32; nx * ny + nx];
        Self {
            grid,
            grey,
            ground: vec![0.; nx * ny],
            ground_of: None,
            shapes: Default::default(),
            presses: vec![0.; nx * ny],
            before: Vec::new(),
            runs: more(),
            flows: more(),
            passed: more(),
            solved: more(),
        }
    }

    fn settle(&mut self, weather: &Weather) {
        if self.ground_of != Some(weather.ground) {
            self.ground_of = Some(weather.ground);
            let [low, high] = weather.ground;
            for (i, z) in self.ground.iter_mut().enumerate() {
                let grey = self.grey.map_or(0., |grey| f64::from(grey[i]));
                *z = (low + high * grey) as f32;
            }
        }
        for (shape, producer) in self.shapes.iter_mut().zip(&weather.producers) {
            // (The same whatever these are.)
            let of = Producer {
                amplitude: 1.,
                frequency: 0.,
                phase: 0.,
                ..*producer
            };
            if producer.amplitude != 0. && shape.0 != Some(of) {
                *shape = (Some(of), of.shape(self.grid.size()));
            }
        }
    }

    /// How the producers press at `t`.
    fn press(&mut self, weather: &Weather, t: f64) {
        self.presses.fill(0.);
        for ((_, shape), p) in self.shapes.iter().zip(&weather.producers) {
            let turned = std::f64::consts::TAU * p.frequency * t + p.phase;
            let now = (p.amplitude * p.amplitude * turned.cos()) as f32;
            if p.amplitude != 0. && now != 0. {
                let all = self.presses.iter_mut().zip(shape);
                all.for_each(|(press, shape)| *press += now * shape);
            }
        }
    }

    /// The step of `water` that begins at `t`, or `part` of it.
    fn step(&mut self, water: &mut Water, weather: &Weather, t: f64, part: f64) {
        self.settle(weather);
        let pace = |speed: f64| {
            let nodes = PACE * (self.grid.columns + 2) as f64 * speed;
            (nodes * nodes) as f32
        };
        // (Without an end to what comes up a slope fast waves get ever higher, which AE's
        // do not.)
        let climbs = pace(weather.speed.min(3.5));
        let pace = pace(weather.speed);
        let keeps = (1. - 0.05 * weather.damping) as f32;
        // (Where waves pass a node in about a step the other way of going on swings itself
        // up; AE's water stays calm.)
        let deepest = self.ground.iter().fold(0f32, |deep, z| deep.max(-z));
        let calm = pace * deepest > 0.4;
        self.before.clone_from(&water.height);
        for along in 0..2 {
            // (AE has the producers half a step on for what runs down the columns.)
            self.press(weather, t + 0.5 * along as f64 / RATE);
            self.pass(water, along, [pace, climbs], keeps, part as f32, calm);
        }
        self.leave(water, pace);
        self.level(water);
        water.step += 1;
    }

    /// There is as much water as there was: what is too much is taken from wherever it moves.
    fn level(&self, water: &mut Water) {
        const MOVES: f32 = 0.002;
        let moves = |h: f32, z: f32| h > z && (h - z.max(0.)).abs() > MOVES;
        let mut much = 0.;
        let mut count = 0;
        for (h, z) in water.height.iter().zip(&self.ground) {
            much += f64::from(h - z.max(0.));
            count += usize::from(moves(*h, *z));
        }
        if count > 0 {
            let each = (much / count as f64) as f32;
            for (h, z) in water.height.iter_mut().zip(&self.ground) {
                if moves(*h, *z) {
                    *h = (*h - each).max(*z);
                }
            }
        }
    }

    /// What runs along the rows, or down the columns.
    fn pass(
        &mut self,
        water: &mut Water,
        along: usize,
        [pace, climbs]: [f32; 2],
        keeps: f32,
        part: f32,
        calm: bool,
    ) {
        let [nx, ny] = self.grid.size();
        let n = nx * ny;
        let next = if along == 0 { 1 } else { nx };
        let height = &mut water.height;
        let rises = &mut water.rises[along];
        let faster = &mut water.faster[along];
        let usual = &mut water.climbs[along];
        let (ground, presses) = (&self.ground, &self.presses);
        self.runs.fill(0.);
        self.flows.fill(0.);
        for i in 0..n - next {
            if along == 0 && i % nx == nx - 1 {
                continue;
            }
            let j = i + next;
            let level = |i: usize| height[i] - presses[i];
            let steep = level(j) - level(i);
            let deep = |i: usize| (height[i] - ground[i]).max(0.);
            let (here, there) = (deep(i), deep(j));
            // Nothing runs out of a dry place.
            let from = if steep > 0. { there } else { here };
            if from > 0. {
                let runs = pace * 0.5 * (here + there);
                self.runs[j] = runs;
                self.flows[j] = runs
                    * match calm {
                        true => part * steep,
                        false => steep + rises[j] - rises[i],
                    };
            }
        }
        // (Rows and columns alike are solved in the order of the grid, and back.)
        let (runs, flows) = (&self.runs, &self.flows);
        for i in 0..n {
            let (before, after) = (runs[i], runs[i + next]);
            let whole = 1. + after + before * (1. - self.passed[i]);
            self.passed[i + next] = after / whole;
            let had = if calm { rises[i] } else { 0. };
            // (In AE more water comes up a slope towards where it is pulled than goes from
            // there. `level` puts that right.)
            let more = if before > 0. && after > 0. {
                let (a, b) = (i - next, i + next);
                // (Not up a slope much steeper than the pull.)
                let pull = presses[b] - presses[a];
                let most = 2. * pull.abs();
                let slope = (height[b] - height[a]).clamp(-most, most);
                let more = 0.125 * climbs * slope * pull;
                usual[i] += part / SETTLES * (more - usual[i]);
                (more - usual[i]) * if calm { part } else { 1. }
            } else {
                0.
            };
            let gets = had + more + flows[i + next] - flows[i] + before * self.solved[i];
            self.solved[i + next] = gets / whole;
        }
        // (`solved` is shifted by one: how much faster a node rises, or how fast where `calm`.)
        let last = if along == 0 { 0.5 } else { 0. };
        for i in (0..n).rev() {
            let after = if runs[i + next] == 0. {
                0.
            } else {
                self.flows[i + next]
            };
            let gets = self.solved[i + next] + self.passed[i + next] * after;
            // (Read by the node before.)
            self.flows[i] = gets;
            if calm {
                rises[i] = gets * keeps;
                faster[i] = 0.;
            } else {
                rises[i] = (rises[i] + 0.5 * part * (faster[i] + gets)) * keeps;
                faster[i] = gets;
            }
            height[i] = (height[i] + rises[i] + last * faster[i]).max(ground[i]);
        }
    }

    /// Where the sides are open the outermost nodes take what comes as it goes on.
    fn leave(&self, water: &mut Water, pace: f32) {
        let [nx, ny] = self.grid.size();
        for (side, open) in self.grid.open.into_iter().enumerate() {
            if !open {
                continue;
            }
            let (count, first, next, inward) = match side {
                0 => (ny, 0, nx, 1isize),
                1 => (nx, 0, 1, nx as isize),
                2 => (ny, nx - 1, nx, -1),
                _ => (nx, nx * (ny - 1), 1, -(nx as isize)),
            };
            for k in 0..count {
                let i = first + k * next;
                let j = i.wrapping_add_signed(inward);
                let fast = (pace * (-self.ground[i]).max(0.)).sqrt();
                let goes = (fast - 1.) / (fast + 1.);
                let height = self.before[j] + goes * (water.height[j] - self.before[i]);
                water.height[i] = height.max(self.ground[i]);
                for of in [&mut water.rises, &mut water.faster] {
                    of.iter_mut().for_each(|v| v[i] = 0.);
                }
            }
        }
    }
}

/// How high the water is, and the ground, on every node of the grid.
pub(super) struct Level {
    pub height: Vec<f32>,
    pub ground: Vec<f32>,
}

impl Waters {
    /// The water `t` seconds after it was still. `weather` tells what a step goes by, `grey`
    /// how light the ground is, `patient` whether this may take as long as it takes: where
    /// not, `None` says that there is more to do.
    pub fn at(
        &self,
        grid: Grid,
        grey: Option<&[f32]>,
        t: f64,
        weather: &dyn Fn(u32) -> Weather,
        changes: bool,
        patient: bool,
    ) -> Option<Level> {
        let started = Instant::now();
        let [nx, ny] = grid.size();
        let n = nx * ny;
        // Every whole step, then one that may be in part.
        let steps = (t * RATE - 1e-6).ceil().max(0.);
        let steps = steps.min(f64::from(u32::MAX / 2)) as u32;
        let whole = steps.saturating_sub(1);
        let always = weather(0);
        let of = |k: u32| if changes { weather(k) } else { always };
        let open = grid.open.map(u64::from);
        let shape = [grid.columns as u64, grid.rows as u64]
            .into_iter()
            .chain(open);
        let greys = grey.into_iter().flatten().map(|v| u64::from(v.to_bits()));
        let begin = hash(u64::from(grey.is_some()), shape.chain(greys));
        let mut histories = Vec::with_capacity(whole as usize + 1);
        let mut history = begin;
        let mut one = always.hash();
        for k in 0..=whole {
            histories.push(history);
            if changes {
                one = of(k).hash();
            }
            history = hash(history, [one]);
        }
        let known = |w: &&Arc<Water>| histories.get(w.step as usize) == Some(&w.history);
        let nearest = {
            let kept = self.kept.lock().unwrap();
            kept.iter().filter(known).max_by_key(|w| w.step).cloned()
        };
        let mut basin = Basin::new(grid, grey);
        let mut water = match nearest {
            Some(water) => (*water).clone(),
            None => {
                basin.settle(&always);
                let still = || [vec![0.; n], vec![0.; n]];
                Water {
                    step: 0,
                    history: begin,
                    height: basin.ground.iter().map(|z| z.max(0.)).collect(),
                    rises: still(),
                    faster: still(),
                    climbs: still(),
                }
            }
        };
        while water.step < whole {
            let k = water.step;
            basin.step(&mut water, &of(k), f64::from(k) / RATE, 1.);
            water.history = histories[water.step as usize];
            if water.step.is_multiple_of(MILESTONE) {
                self.keep(&water);
            }
            if !patient && started.elapsed().as_secs_f64() > PATIENCE {
                self.keep(&water);
                return None;
            }
        }
        self.keep(&water);
        if steps > 0 {
            let part = t * RATE - f64::from(whole);
            let k = water.step;
            basin.step(&mut water, &of(k), f64::from(k) / RATE, part);
        }
        basin.settle(&of(whole));
        Some(Level {
            height: water.height,
            ground: basin.ground,
        })
    }

    fn keep(&self, water: &Water) {
        let mut kept = self.kept.lock().unwrap();
        if let Some(i) = kept
            .iter()
            .position(|w| w.history == water.history && w.step == water.step)
        {
            let this = kept.remove(i);
            kept.push(this);
            return;
        }
        kept.push(Arc::new(water.clone()));
        // Of those between the milestones only the last few.
        let between = |w: &Arc<Water>| !w.step.is_multiple_of(MILESTONE);
        if kept.iter().filter(|w| between(w)).count() > 8
            && let Some(i) = kept.iter().position(between)
        {
            kept.remove(i);
        }
        let bytes = |w: &Arc<Water>| w.height.len() * 7 * size_of::<f32>();
        while kept.len() > 1 && kept.iter().map(bytes).sum::<usize>() > MOST_BYTES {
            kept.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weather(amplitude: f64, frequency: f64) -> Weather {
        let still = Producer {
            bar: false,
            at: [0.; 2],
            reach: [1.; 2],
            angle: 0.,
            amplitude: 0.,
            frequency: 0.,
            phase: 0.,
        };
        // A ring of a tenth of a layer of 200 by 200 in its middle, on 40 nodes.
        let ring = Producer {
            at: [21.; 2],
            reach: [4.2; 2],
            amplitude,
            frequency,
            ..still
        };
        Weather {
            speed: 1.,
            damping: 0.,
            producers: [ring, still],
            ground: [-1., 1.25],
        }
    }

    const OPEN: Grid = Grid {
        columns: 40,
        rows: 40,
        open: [true; 4],
    };

    fn at(waters: &Waters, grid: Grid, steps: f64, weather: Weather) -> Level {
        let of = |_| weather;
        waters
            .at(grid, None, steps / RATE, &of, false, true)
            .unwrap()
    }

    /// Heights in thousandths, to the right from the middle, of a ring that begins to press
    /// (AE 26.2.1, by its height map ten times over, each time another tenth of it).
    #[test]
    fn waves_run_as_in_ae() {
        let ae = [
            (
                36.7,
                [
                    263., 269., 198., 86., -36., -77., -14., 39., 44., 30., -4., -29., -28., -16.,
                ],
            ),
            (
                41.7,
                [
                    209., 208., 206., 119., -35., -105., -34., 32., 42., 42., 24., -8., -28., -26.,
                ],
            ),
        ];
        for (steps, ae) in ae {
            let level = at(&Waters::default(), OPEN, steps, weather(0.5, 1.));
            let ours: Vec<f64> = (0..ae.len())
                .map(|i| f64::from(level.height[20 * 42 + 20 + i]) * 1e3)
                .collect();
            for (a, b) in ae.iter().zip(&ours) {
                assert!((a - b).abs() < 14., "{steps}: AE {ae:?}, this {ours:?}");
            }
        }
    }

    #[test]
    fn water_is_the_same_whichever_way_a_time_is_reached() {
        let one = weather(0.8, 1.5);
        let once = at(&Waters::default(), OPEN, 700.4, one);
        let waters = Waters::default();
        for steps in [900.2, 30., 500.7, 650.1, 700.4] {
            let level = at(&waters, OPEN, steps, one);
            if steps == 700.4 {
                assert_eq!(level.height, once.height);
            }
        }
        // Nor does it matter that nothing waits for it.
        let hasty = Waters::default();
        let of = |_| one;
        let asked =
            std::iter::repeat_with(|| hasty.at(OPEN, None, 700.4 / RATE, &of, false, false));
        let level = asked.take(10_000).flatten().next().unwrap();
        assert_eq!(level.height, once.height);
    }

    #[test]
    fn waves_leave_or_come_back() {
        let moves = |open| {
            // (It presses for a moment only.)
            let of = |k| weather(if k < 9 { 2. } else { 0. }, 0.);
            let grid = Grid { open, ..OPEN };
            let level = Waters::default().at(grid, None, 12., &of, true, true);
            let height = level.unwrap().height;
            // (How it moves, not how high all of it is.)
            let mean = height.iter().sum::<f32>() / height.len() as f32;
            height.iter().map(|h| (h - mean).abs()).sum::<f32>()
        };
        let (gone, back) = (moves([true; 4]), moves([false; 4]));
        assert!(gone * 10. < back, "{gone} {back}");
    }

    /// AE's water stays calm however fast it is and however many nodes there are.
    #[test]
    fn nothing_blows_up() {
        for (columns, speed, amplitude) in
            [(40, 10., 1.), (120, 5., 0.7), (12, 10., 5.), (40, 1., 5.)]
        {
            let grid = Grid {
                columns,
                rows: 30,
                open: [true, false, true, false],
            };
            let mut one = weather(amplitude, 2.);
            one.speed = speed;
            // (A tenth of the layer.)
            one.producers[0].reach = [0.1 * (columns + 2) as f64; 2];
            let level = at(&Waters::default(), grid, 1500.3, one);
            let most = level.height.iter().fold(0f32, |m, h| m.max(h.abs()));
            // (Eight times as high as the producer pulls.)
            let enough = 5. * (amplitude * amplitude) as f32;
            assert!(most < enough, "{columns} {speed}: {most}");
        }
    }
}
