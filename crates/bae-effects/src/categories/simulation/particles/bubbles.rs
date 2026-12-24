//! The bubbles of Foam: where they are, a thirtieth of a second after another.
//!
//! What AE 26.2.1 does, from pictures of one, two and hundreds of them: each is slowed down by
//! what it swims in, and pushed by those that it touches. Lengths are in widths of the layer,
//! from its middle, before Zoom.
use super::history::{Course, History, hash};

/// Steps a second, whatever the comp's frames are.
pub(super) const RATE: f64 = 30.;
/// Half as wide as a bubble of Size 1 is.
const HALF: f32 = 1. / 30.;
/// How fast Initial Speed 1 and Wind Speed 1 are.
pub(super) const SPEED: f64 = 0.12;
/// How fast a bubble may be either way, at most, by chance alone.
const RESTLESS: f32 = 0.111;
/// How much of the wind's speed a bubble takes on in a second with Viscosity 1.
const DRAG: f32 = 1.2;
/// How far from the mean chance goes, with a Size Variance of 1.
const DEVIATION: f32 = 0.885;
/// What the same is of the lifespan.
const LIVES: f32 = 0.125;
/// How much Turbulence 1 changes a speed in a step.
const TURBULENCE: f32 = 0.017;
/// How strongly two bubbles push each other with Repulsion 1.
const PUSH: f32 = 2.087;
/// Where that ends, as a part of where they only just touch.
const REST: f32 = 0.885;
/// How much two that touch slow each other with Repulsion 1 and Stickiness 1, and how that
/// grows with their size.
const STICK: f32 = 40.3;
const LARGER: f32 = 0.876;
/// How much what pushes a bubble, what slows it and what Turbulence does strain it: one of
/// Size 1 and Strength 1 pops at 1.
const STRAINS: [f32; 3] = [2., 2., 3.];
/// How fast one that pops draws those that touch it, with Pop Velocity 1.
const POP: f32 = 0.0145;
/// How much Flow Map Steepness 1 pushes where the map goes from black to white in a width.
const FLOW: f32 = 0.056;
/// How the shape swings: times a second, in radians.
const SWING: f32 = 6.;
/// How much what slows a bubble changes its shape, and turns it.
const SQUEEZE: f32 = 200.;
const TURN: f32 = 250.;
const MILESTONE: u32 = 150;

/// What a step goes by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Weather {
    /// The producer: its middle, how far it reaches, and how it is turned.
    pub at: [f64; 2],
    pub reach: [f64; 2],
    pub angle: f64,
    /// Bubbles in a step.
    pub rate: f64,
    pub size: f64,
    pub variance: f64,
    /// How much of its size a bubble grows in a step.
    pub growth: f64,
    /// In steps.
    pub life: f64,
    pub strength: f64,
    /// Of new ones, in a second.
    pub speed: [f64; 2],
    pub wind: [f64; 2],
    pub turbulence: f64,
    pub wobble: f64,
    pub repulsion: f64,
    pub pop: f64,
    pub viscosity: f64,
    pub stickiness: f64,
    /// Half as wide as the square outside which there are none.
    pub universe: f64,
    pub steepness: f64,
    /// What `[x, y]` times this and half of the map more is a place on the flow map.
    pub map: [f64; 2],
    /// In how many parts a step is made.
    pub parts: u32,
}

/// The flow map: how light its cells are.
pub(super) struct Flow<'a> {
    pub size: [usize; 2],
    pub light: &'a [f32],
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Bubble {
    pub at: [f32; 2],
    /// How far it came with the last step.
    pub came: [f32; 2],
    pub speed: [f32; 2],
    /// Half as wide as it is when it is grown.
    pub half: f32,
    /// How much of that there is.
    pub grown: f32,
    /// In steps; below 0: gone.
    left: f32,
    /// How much longer than wide it is, seen from itself, and how that changes.
    pub long: f32,
    longer: f32,
    /// In radians, and in a second.
    pub turn: f32,
    pub spin: f32,
    id: u32,
    /// It is gone, but for those beside it.
    pub popped: bool,
}

#[derive(Clone, Default)]
pub(super) struct Crowd {
    pub bubbles: Vec<Bubble>,
    born: u32,
}

/// The bubbles of the last pictures.
#[derive(Default)]
pub(super) struct Foams(History<Crowd>);

/// One of the chances that bubble `id` takes: from 0 to 1.
fn chance(seed: u32, id: u32, which: u32) -> f32 {
    let mut h = seed.wrapping_mul(0x9e37_79b9) ^ id.wrapping_mul(0x85eb_ca6b);
    h ^= which.wrapping_mul(0xc2b2_ae35);
    for m in [0x2127_599b, 0x880d_3ed9] {
        h = (h ^ (h >> 15)).wrapping_mul(m);
    }
    ((h ^ (h >> 16)) >> 8) as f32 / (1 << 24) as f32
}

/// The same around 0, most of it near: [`DEVIATION`].
fn deviation(seed: u32, id: u32, which: u32) -> f32 {
    let sum: f32 = (0..4).map(|k| chance(seed, id, 4 * which + k)).sum();
    DEVIATION * 3f32.sqrt() * (sum - 2.)
}

impl Weather {
    fn hash(&self) -> u64 {
        let all = [
            self.at[0],
            self.at[1],
            self.reach[0],
            self.reach[1],
            self.angle,
            self.rate,
            self.size,
            self.variance,
            self.growth,
            self.life,
            self.strength,
            self.speed[0],
            self.speed[1],
            self.wind[0],
            self.wind[1],
            self.turbulence,
            self.wobble,
            self.repulsion,
            self.pop,
            self.viscosity,
            self.stickiness,
            self.universe,
            self.steepness,
            self.map[0],
            self.map[1],
        ];
        hash(u64::from(self.parts), all.map(f64::to_bits))
    }
}

impl Flow<'_> {
    /// How the light changes at `uv`, from one edge of the map to the other.
    fn slope(&self, uv: [f32; 2]) -> [f32; 2] {
        if uv.iter().any(|v| !(0. ..=1.).contains(v)) {
            return [0.; 2];
        }
        let [w, h] = self.size;
        let cell = |v: f32, n: usize| {
            let v = (v * n as f32 - 0.5).clamp(0., (n - 1) as f32);
            let first = (v as usize).min(n.saturating_sub(2));
            (first, v - first as f32)
        };
        let ((x, dx), (y, dy)) = (cell(uv[0], w), cell(uv[1], h));
        let at = |i: usize, j: usize| self.light[(y + j).min(h - 1) * w + (x + i).min(w - 1)];
        let (left, right) = (at(1, 0) - at(0, 0), at(1, 1) - at(0, 1));
        let (up, down) = (at(0, 1) - at(0, 0), at(1, 1) - at(1, 0));
        [
            (left + (right - left) * dy) * w as f32,
            (up + (down - up) * dx) * h as f32,
        ]
    }
}

/// What a bubble gets from those that it touches.
#[derive(Clone, Copy, Default)]
struct Push {
    force: [f32; 2],
    /// The same, if it were as heavy as it is large.
    press: [f32; 2],
    /// How much they slow it, and to which speed, times that.
    slows: f32,
    towards: [f32; 2],
    /// What those that popped add to its speed.
    draws: [f32; 2],
}

/// Where the bubbles are, in squares as wide as they are or up to twice that.
#[derive(Default)]
struct Places {
    /// How wide the squares of each are: `2^n`.
    levels: Vec<i32>,
    cells: Vec<[i32; 2]>,
    first: Vec<u32>,
    next: Vec<u32>,
    /// Which widths there are, from the widest.
    used: u32,
    widest: i32,
}

const NONE: u32 = u32::MAX;
/// How much finer than the widest the squares get.
const FINER: i32 = 5;

impl Places {
    fn slot(&self, level: i32, [x, y]: [i32; 2]) -> usize {
        let h = (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
        let h = (h ^ (level as u32).wrapping_mul(0xc2b2_ae35)).wrapping_mul(0x27d4_eb2f);
        (h >> 8) as usize & (self.first.len() - 1)
    }

    fn cell(at: [f32; 2], level: i32) -> [i32; 2] {
        at.map(|v| (v * (-level as f32).exp2()).floor() as i32)
    }

    fn fill(&mut self, bubbles: &[Bubble]) {
        let level = |b: &Bubble| (2. * b.half).max(1e-6).log2().ceil() as i32;
        self.widest = bubbles.iter().map(level).max().unwrap_or(0);
        self.used = 0;
        self.first.clear();
        let slots = (2 * bubbles.len()).next_power_of_two();
        self.first.resize(slots, NONE);
        self.levels.clear();
        self.cells.clear();
        self.next.clear();
        for (i, b) in bubbles.iter().enumerate() {
            let level = level(b).max(self.widest - FINER);
            let cell = Self::cell(b.at, level);
            let slot = self.slot(level, cell);
            self.levels.push(level);
            self.cells.push(cell);
            self.next.push(self.first[slot]);
            self.first[slot] = i as u32;
            self.used |= 1 << (self.widest - level);
        }
    }

    /// Every pair that may touch, once.
    fn pairs(&self, bubbles: &[Bubble], mut each: impl FnMut(usize, usize)) {
        for (i, b) in bubbles.iter().enumerate() {
            for up in 0..=self.widest - self.levels[i] {
                let level = self.widest - up;
                if self.used & (1 << up) == 0 {
                    continue;
                }
                let [x, y] = Self::cell(b.at, level);
                for k in 0..9 {
                    let cell = [x + k % 3 - 1, y + k / 3 - 1];
                    let mut j = self.first[self.slot(level, cell)];
                    while j != NONE {
                        let other = j as usize;
                        let once = level != self.levels[i] || other > i;
                        if once && self.levels[other] == level && self.cells[other] == cell {
                            each(i, other);
                        }
                        j = self.next[other];
                    }
                }
            }
        }
    }

    /// Those that `b` may touch.
    fn beside(&self, b: &Bubble, mut each: impl FnMut(usize)) {
        for up in (0..32).filter(|up| self.used & (1 << up) != 0) {
            let level = self.widest - up;
            let far = b.half + 0.5 * (level as f32).exp2();
            let [low, high] = [-far, far].map(|d| Self::cell(b.at.map(|v| v + d), level));
            for y in low[1]..=high[1] {
                for x in low[0]..=high[0] {
                    let mut j = self.first[self.slot(level, [x, y])];
                    while j != NONE {
                        let other = j as usize;
                        if self.levels[other] == level && self.cells[other] == [x, y] {
                            each(other);
                        }
                        j = self.next[other];
                    }
                }
            }
        }
    }
}

/// How strongly two that touch push and slow each other.
struct Touch {
    push: f32,
    slow: f32,
}

impl Touch {
    fn of(w: &Weather) -> Self {
        Self {
            push: PUSH * w.repulsion as f32,
            slow: STICK * (w.repulsion * w.stickiness) as f32,
        }
    }

    /// From `b` to `a`; `None`: they do not touch.
    fn between(a: &Bubble, b: &Bubble) -> Option<([f32; 2], f32, f32)> {
        let away = [a.at[0] - b.at[0], a.at[1] - b.at[1]];
        let square = away[0] * away[0] + away[1] * away[1];
        let touch = a.half + b.half;
        (square < touch * touch && square > 0.).then(|| (away, square.sqrt(), touch))
    }

    /// Adds to `push` what `a` gets from `b`, `much` times.
    fn add(&self, push: &mut Push, a: &Bubble, b: &Bubble, much: f32) {
        let Some((away, far, touch)) = Self::between(a, b) else {
            return;
        };
        let part = far / touch;
        // (The larger it is, the less it moves.)
        let share = b.half / touch;
        let force = much * self.push * part * (1. - part / REST).max(0.) / far;
        let slows = match self.slow > 0. {
            true => much * self.slow * part * part * touch.powf(LARGER) * share,
            false => 0.,
        };
        push.slows += slows;
        for k in 0..2 {
            push.force[k] += force * share * away[k];
            push.press[k] += force * away[k];
            push.towards[k] += slows * b.speed[k];
        }
    }
}

/// What the steps work with.
struct Water<'a> {
    seed: u32,
    flow: Option<&'a Flow<'a>>,
    places: Places,
    pushes: Vec<Push>,
}

impl Water<'_> {
    /// What every bubble gets from those beside it.
    fn push(&mut self, bubbles: &[Bubble], w: &Weather) {
        self.pushes.clear();
        self.pushes.resize(bubbles.len(), Push::default());
        let pops = w.pop > 0. && bubbles.iter().any(|b| b.popped);
        if w.repulsion <= 0. && !pops {
            return;
        }
        let touch = Touch::of(w);
        let draws = POP * w.pop as f32;
        let pushes = &mut self.pushes;
        self.places.fill(bubbles);
        self.places.pairs(bubbles, |i, j| {
            let (a, b) = (&bubbles[i], &bubbles[j]);
            match (a.popped, b.popped) {
                (false, false) => {
                    touch.add(&mut pushes[i], a, b, 1.);
                    touch.add(&mut pushes[j], b, a, 1.);
                }
                (true, true) => {}
                (gone, _) => {
                    let (to, a, b) = if gone { (j, b, a) } else { (i, a, b) };
                    if let Some((away, _, touch)) = Touch::between(a, b) {
                        for k in 0..2 {
                            pushes[to].draws[k] -= draws * away[k] / touch;
                        }
                    }
                }
            }
        });
    }

    /// Those that this is too much for pop, one after another: the others have it easier then.
    fn pop(&mut self, bubbles: &mut [Bubble], w: &Weather, kicks: &[[f32; 2]]) {
        let touch = Touch::of(w);
        let [pushes, slows, kick] = STRAINS;
        for i in 0..bubbles.len() {
            let (b, push) = (&bubbles[i], &self.pushes[i]);
            if b.popped {
                continue;
            }
            let strain = [0, 1].map(|k| {
                pushes * push.press[k]
                    + slows * (slowed(b, w, k) + push.draws[k] * RATE as f32)
                    + kick * kicks[i][k] * RATE as f32
            });
            if b.half / HALF * strain[0].hypot(strain[1]) <= w.strength as f32 {
                continue;
            }
            bubbles[i].popped = true;
            if w.repulsion > 0. {
                let b = bubbles[i];
                self.places.beside(&b, |j| {
                    if j != i && !bubbles[j].popped {
                        touch.add(&mut self.pushes[j], &bubbles[j], &b, -1.);
                    }
                });
            }
        }
    }

    fn step(&mut self, crowd: &mut Crowd, w: &Weather, step: u32) {
        let parts = w.parts.max(1);
        let part = 1. / (RATE as f32 * parts as f32);
        for k in 0..parts {
            let turn = step * parts + k;
            let kick = |b: &Bubble, which| {
                let c = chance(self.seed ^ 0x5bd1_e995, b.id, 8 * turn + which);
                // (An even chance deviates by a third of its reach's square.)
                TURBULENCE * w.turbulence as f32 * 3f32.sqrt() * (2. * c - 1.)
            };
            let kicks: Vec<_> = match w.turbulence > 0. {
                true => (crowd.bubbles.iter())
                    .map(|b| [kick(b, 0), kick(b, 1)])
                    .collect(),
                false => vec![[0.; 2]; crowd.bubbles.len()],
            };
            self.push(&crowd.bubbles, w);
            let before: Vec<bool> = crowd.bubbles.iter().map(|b| b.popped).collect();
            self.pop(&mut crowd.bubbles, w, &kicks);
            let even = (parts as f32).sqrt().recip();
            for (i, b) in crowd.bubbles.iter_mut().enumerate() {
                if k == 0 {
                    b.came = [0.; 2];
                }
                if before[i] {
                    b.left = -1.;
                } else if !b.popped {
                    go(
                        b,
                        w,
                        &self.pushes[i],
                        self.flow,
                        kicks[i].map(|v| v * even),
                        part,
                    );
                }
            }
            let edge = w.universe as f32;
            let within = |b: &Bubble| b.at.iter().all(|v| v.abs() <= edge);
            crowd.bubbles.retain(|b| b.left >= 0. && within(b));
        }
        for b in &mut crowd.bubbles {
            b.grown = (b.grown + w.growth as f32).min(1.);
            b.left = (b.left - 1.).max(0.);
            b.popped |= b.left <= 0.;
        }
        // (Less than one in a step comes now and then.)
        let more = w.rate.max(0.) + f64::from(chance(!self.seed, step, 0));
        for _ in 0..more as u32 {
            crowd.born += 1;
            crowd.bubbles.extend(self.born(crowd.born, w));
        }
    }

    fn born(&self, id: u32, w: &Weather) -> Option<Bubble> {
        let chance = |which| chance(self.seed, id, which);
        let (sin, cos) = w.angle.sin_cos();
        let around = f64::from(chance(0)) * std::f64::consts::TAU;
        let out = f64::from(chance(1)).sqrt();
        let x = around.cos() * out * w.reach[0];
        let y = around.sin() * out * w.reach[1];
        let at = [
            (w.at[0] + x * cos - y * sin) as f32,
            (w.at[1] + x * sin + y * cos) as f32,
        ];
        let moves = |k: usize| w.speed[k] as f32 + RESTLESS * (2. * chance(2 + k as u32) - 1.);
        let half = HALF * w.size as f32;
        let half = half * (1. + w.variance as f32 * deviation(self.seed, id, 1));
        let life = w.life as f32 * (1. + LIVES * deviation(self.seed, id, 2));
        // (With Strength 0 none is ever seen.)
        (half > 0. && life > 1. && w.strength > 0.).then_some(Bubble {
            at,
            came: [0.; 2],
            speed: [moves(0), moves(1)],
            half,
            grown: w.growth.min(1.) as f32,
            left: life - 1.,
            long: 0.,
            longer: 0.,
            turn: 0.,
            spin: 0.,
            id,
            popped: false,
        })
    }
}

/// How much what it swims in changes the speed of `b` in a second.
fn slowed(b: &Bubble, w: &Weather, k: usize) -> f32 {
    DRAG * w.viscosity as f32 * (w.wind[k] as f32 - b.speed[k])
}

/// `b` after `part` seconds.
fn go(
    b: &mut Bubble,
    w: &Weather,
    push: &Push,
    flow: Option<&Flow<'_>>,
    kicks: [f32; 2],
    part: f32,
) {
    let size = |[x, y]: [f32; 2]| x.hypot(y);
    let slows = [0, 1].map(|k| slowed(b, w, k));
    let slopes = match flow {
        Some(flow) if w.steepness > 0. => {
            let map = w.map.map(|v| v as f32);
            let slope = flow.slope([0, 1].map(|k| b.at[k] * map[k] + 0.5));
            [0, 1].map(|k| -FLOW * w.steepness as f32 * slope[k] * map[k])
        }
        _ => [0.; 2],
    };
    for k in 0..2 {
        let more = push.force[k] + slows[k] + slopes[k] + push.towards[k];
        let speed = (b.speed[k] + part * more) / (1. + part * push.slows);
        b.speed[k] = speed + kicks[k] + push.draws[k];
        b.at[k] += part * b.speed[k];
        b.came[k] += part * b.speed[k];
    }

    // What slows it presses on it: it gets wide across that, swings back, and turns.
    let most = (w.wobble / (1. + 0.5 * w.wobble)) as f32;
    if most <= 0. {
        return;
    }
    let (sin, cos) = b.turn.sin_cos();
    let along = [
        slows[0] * cos + slows[1] * sin,
        slows[1] * cos - slows[0] * sin,
    ];
    let more = SQUEEZE * (along[0].abs() - along[1].abs()) - SWING * SWING * b.long;
    b.longer += part * more;
    b.long += part * b.longer;
    if b.long.abs() > most {
        (b.long, b.longer) = (b.long.clamp(-most, most), 0.);
    }
    let strong = size(slows);
    if strong > 0. {
        let turns = 2. * along[0] * along[1] / strong;
        b.spin = (b.spin + part * TURN * b.long * turns).clamp(-6., 6.);
    }
    b.turn += part * b.spin;
}

/// How many steps begin in the first `t` seconds.
pub(super) fn steps(t: f64) -> u32 {
    let steps = (t * RATE - 1e-6).ceil();
    steps.clamp(0., f64::from(u32::MAX / 2)) as u32
}

impl Foams {
    /// The bubbles `t` seconds after there were none. `weather` tells what a step goes by;
    /// `patient` whether this may take as long as it takes: where not, `None` says that there
    /// is more to do.
    pub fn at(
        &self,
        seed: u32,
        flow: Option<&Flow<'_>>,
        t: f64,
        weather: &dyn Fn(u32) -> Weather,
        changes: bool,
        patient: bool,
    ) -> Option<Crowd> {
        let steps = steps(t);
        let always = weather(0);
        let of = |k: u32| if changes { weather(k) } else { always };
        let light = flow.map(|f| {
            let size = f.size.map(|n| n as u64).into_iter();
            size.chain(f.light.iter().map(|v| u64::from(v.to_bits())))
        });
        let course = Course {
            begin: hash(u64::from(seed), light.into_iter().flatten()),
            weather: &|k| of(k).hash(),
            changes,
            patient,
            milestone: MILESTONE,
        };
        let mut water = Water {
            seed,
            flow,
            places: Places::default(),
            pushes: Vec::new(),
        };
        self.0.at(
            &course,
            steps,
            Crowd::default,
            |crowd, k| water.step(crowd, &of(k), k),
            |crowd| crowd.bubbles.len() * size_of::<Bubble>(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn still() -> Weather {
        Weather {
            at: [0.; 2],
            reach: [0.; 2],
            angle: 0.,
            rate: 0.,
            size: 1.,
            variance: 0.,
            growth: 1.,
            life: 1000.,
            strength: 100.,
            speed: [0.; 2],
            wind: [0.; 2],
            turbulence: 0.,
            wobble: 0.,
            repulsion: 1.,
            pop: 0.,
            viscosity: 0.,
            stickiness: 0.,
            universe: 50.,
            steepness: 0.,
            map: [1.; 2],
            parts: 1,
        }
    }

    fn all(w: Weather, bubbles: Vec<Bubble>, steps: u32) -> Crowd {
        let mut water = Water {
            seed: 7,
            flow: None,
            places: Places::default(),
            pushes: Vec::new(),
        };
        let mut crowd = Crowd {
            bubbles,
            ..Default::default()
        };
        (0..steps).for_each(|k| water.step(&mut crowd, &w, k));
        crowd
    }

    /// How far apart two are, in the pixels of a layer 1280 wide, that are born together and
    /// go apart by a 21st of a width in a second.
    fn apart(w: Weather, steps: u32) -> f64 {
        let one = |speed| Bubble {
            at: [0.; 2],
            came: [0.; 2],
            speed: [speed, 0.],
            half: HALF * w.size as f32,
            grown: 1.,
            left: 1e6,
            long: 0.,
            longer: 0.,
            turn: 0.,
            spin: 0.,
            id: 0,
            popped: false,
        };
        let crowd = all(w, vec![one(0.0235), one(-0.0235)], steps);
        let [a, b] = [0, 1].map(|i| crowd.bubbles[i].at[0]);
        1280. * f64::from(a - b)
    }

    /// Two bubbles on top of each other, by AE 26.2.1's circles.
    #[test]
    fn two_bubbles_push_and_stick_as_in_ae() {
        let large = |stickiness| Weather {
            size: 4.,
            stickiness,
            ..still()
        };
        let slow = |size, repulsion, stickiness| Weather {
            size,
            repulsion,
            stickiness,
            viscosity: 4.,
            ..still()
        };
        for (w, ae) in [
            (
                large(0.),
                vec![(20, 65.), (28, 129.), (36, 230.), (58, 589.)],
            ),
            (
                large(1.),
                vec![(20, 64.), (32, 154.), (44, 233.), (58, 267.)],
            ),
            (
                large(4.),
                vec![(20, 61.), (32, 120.), (44, 153.), (58, 176.)],
            ),
            (
                slow(2., 1., 0.75),
                vec![(29, 42.), (44, 89.), (65, 137.), (104, 153.)],
            ),
            (
                slow(2., 0.3, 0.75),
                vec![(29, 16.5), (65, 40.), (104, 82.5)],
            ),
            (
                slow(0.4, 1., 0.75),
                vec![(8, 15.), (13, 32.), (29, 40.5), (104, 41.3)],
            ),
            (slow(0.4, 1., 4.), vec![(13, 30.), (29, 32.), (104, 33.)]),
        ] {
            for (steps, ae) in ae {
                let ours = apart(w, steps);
                let near = (ours - ae).abs() < 3. + 0.06 * ae;
                assert!(near, "{w:?} after {steps}: AE {ae}, this {ours}");
            }
        }
    }

    /// How far from the producer the nearest tenth, half and all but a tenth of a crowd are,
    /// in the pixels of a layer 1280 wide: the mean of a few, with AE 26.2.1's.
    #[test]
    fn crowds_spread_as_in_ae() {
        let crowd = |repulsion, stickiness| Weather {
            size: 0.4,
            repulsion,
            stickiness,
            viscosity: 1.,
            ..still()
        };
        // (A hundred in a step, or ten in each of thirty.)
        for (w, rate, for_steps, steps, ae) in [
            (crowd(0.5, 0.75), 100., 1, 15, [64., 142., 193.]),
            (crowd(1., 0.75), 100., 1, 15, [69., 164., 267.]),
            (crowd(0.5, 0.75), 10., 30, 90, [226., 288., 342.]),
            (crowd(1., 0.75), 10., 30, 90, [281., 340., 401.]),
            (crowd(0.1, 0.75), 10., 30, 90, [127., 183., 232.]),
            (crowd(0.5, 0.75), 10., 30, 240, [245., 300., 356.]),
        ] {
            let of = |k| Weather {
                rate: if k < for_steps { rate } else { 0. },
                ..w
            };
            let mut ours = [0.; 3];
            for seed in 0..3 {
                let t = f64::from(steps) / RATE;
                let all = Foams::default().at(seed, None, t, &of, true, true).unwrap();
                let size = |b: &Bubble| 1280. * b.at[0].hypot(b.at[1]);
                let mut far: Vec<f32> = all.bubbles.iter().map(size).collect();
                far.sort_by(f32::total_cmp);
                for (mean, part) in ours.iter_mut().zip([0.1, 0.5, 0.9]) {
                    *mean += far[(part * far.len() as f64) as usize] / 3.;
                }
            }
            let near = ae.iter().zip(ours).all(|(a, b)| (a - b).abs() < 0.2 * a);
            assert!(near, "{w:?}: AE {ae:?}, this {ours:?}");
        }
    }

    /// Bubbles that are too weak for a crowd pop, and only those.
    #[test]
    fn weak_bubbles_pop_in_a_crowd() {
        let left = |strength, rate| {
            let of = |k| Weather {
                rate: if k < 30 { rate } else { 0. },
                size: 0.4,
                strength,
                viscosity: 1.,
                stickiness: 0.75,
                repulsion: 0.5,
                ..still()
            };
            let all = Foams::default().at(3, None, 3., &of, true, true).unwrap();
            all.bubbles.len()
        };
        assert_eq!(left(0., 10.), 0);
        // AE 26.2.1: 5 of 300; all of them.
        assert!((1..20).contains(&left(1., 10.)), "{}", left(1., 10.));
        assert_eq!(left(10., 10.), 300);
        // Alone none does.
        assert!(left(1., 0.1) > 0);
    }

    #[test]
    fn bubbles_are_the_same_whichever_way_a_time_is_reached() {
        let w = Weather {
            rate: 3.,
            size: 0.5,
            variance: 0.5,
            life: 60.,
            pop: 3.,
            viscosity: 0.1,
            stickiness: 0.75,
            turbulence: 0.5,
            wobble: 0.05,
            universe: 0.5,
            ..still()
        };
        let places = |crowd: Crowd| -> Vec<_> {
            let bubbles = crowd.bubbles.into_iter();
            bubbles.map(|b| (b.id, b.at.map(f32::to_bits))).collect()
        };
        let at = |foams: &Foams, t, patient| foams.at(1, None, t, &|_| w, false, patient);
        let once = places(at(&Foams::default(), 11., true).unwrap());
        assert!(once.len() > 50);
        let foams = Foams::default();
        for t in [12., 1., 8., 11.] {
            let there = places(at(&foams, t, true).unwrap());
            assert!(t != 11. || there == once);
        }
        let hasty = Foams::default();
        let asked = std::iter::repeat_with(|| at(&hasty, 11., false));
        assert!(places(asked.take(10_000).flatten().next().unwrap()) == once);
    }
}
