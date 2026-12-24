//! The particles of Particle Playground, one frame of the comp after another.
//!
//! What AE 26.2.1 does, from pictures of single particles step by step: in every frame new
//! ones are born, burst, get what a map gives them, are pushed, and move. Lengths are in the
//! layer's pixels, from its corner.
use super::history::{Course, History, hash};
use super::near::Places;
use super::pictures::Cells;

/// How strongly the ground pulls, in heights of the layer: what friction goes by.
const PULL: f32 = 9.8;
/// What a mapped slope of 1 adds to a speed, and as a force.
const SLOPE: f32 = 100.;
/// How many there may be: no more are born then.
pub(super) const MOST: usize = 1_000_000;
const MILESTONE: u32 = 100;

/// Which particles something is for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Affects {
    /// By where they come from: [`Source`].
    pub from: u8,
    /// In seconds; below 0: younger than that.
    pub older: f64,
    pub feather: f64,
}

/// Where a particle comes from, as a bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Cannon = 1,
    Grid = 2,
    Layer = 4,
    Particle = 8,
}

/// What a channel of a map is for: from `low` where it is black to `high`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Channel {
    /// The choice in AE's menu, from 1: nothing.
    pub what: i64,
    pub how: i64,
    pub low: f64,
    pub high: f64,
}

/// What a step goes by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rules {
    pub cannon: Cannon,
    pub grid: Grid,
    /// The new radius, how fast they fly apart, and for the particles, which.
    pub layer: [f64; 2],
    pub burst: [f64; 2],
    pub bursts: Affects,
    /// How strong, how much by chance, where to.
    pub gravity: [f64; 3],
    pub falls: Affects,
    pub repel: f64,
    pub reach: f64,
    pub repels: Affects,
    pub repelled: Affects,
    pub walled: Affects,
    pub given: Affects,
    pub gives: [Channel; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cannon {
    pub at: [f64; 2],
    pub barrel: f64,
    /// In a second.
    pub rate: f64,
    pub direction: f64,
    pub spread: f64,
    pub speed: f64,
    pub speeds: f64,
    pub color: [f64; 3],
    pub radius: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Grid {
    pub at: [f64; 2],
    pub size: [f64; 2],
    pub count: [u32; 2],
    pub color: [f64; 3],
    pub radius: f64,
}

/// A picture of the layer's size, or its own.
#[derive(Clone, Debug)]
pub(super) struct Map {
    pub size: [usize; 2],
    pub cells: Cells,
}

/// What stays the same.
#[derive(Clone, Default)]
pub(super) struct Field {
    /// The layer's.
    pub size: [f32; 2],
    /// Seconds of a step.
    pub step: f64,
    /// The layer that is blown apart, and how large it is.
    pub blown: Option<(Map, [f32; 2])>,
    pub bursts: Option<Map>,
    pub falls: Option<Map>,
    pub repels: Option<Map>,
    pub repelled: Option<Map>,
    pub gives: Option<Map>,
    /// The edges of the wall.
    pub wall: Vec<[[f32; 2]; 2]>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Particle {
    pub at: [f32; 2],
    speed: [f32; 2],
    /// Straight.
    pub color: [f32; 4],
    radius: f32,
    pub scale: [f32; 2],
    grows: f32,
    /// In degrees, and in a second.
    pub angle: f32,
    spin: f32,
    torque: f32,
    mass: f32,
    /// In seconds.
    life: f32,
    force: [f32; 2],
    /// While it moves, and while it stands.
    friction: [f32; 2],
    born: u32,
    from: Source,
    id: u32,
}

impl Particle {
    fn new(at: [f32; 2], color: [f32; 4], radius: f32, from: Source, born: u32, id: u32) -> Self {
        Self {
            at,
            speed: [0.; 2],
            color,
            radius,
            scale: [1.; 2],
            grows: 0.,
            angle: 0.,
            spin: 0.,
            torque: 0.,
            mass: 1.,
            life: f32::INFINITY,
            force: [0.; 2],
            friction: [0.; 2],
            born,
            from,
            id,
        }
    }

    pub fn from(&self) -> Source {
        self.from
    }

    pub fn radius(&self) -> f32 {
        self.radius
    }

    /// Half as wide and as high as it is.
    pub fn half(&self) -> [f32; 2] {
        self.scale.map(|v| self.radius * v)
    }
}

#[derive(Clone, Default)]
pub(super) struct Swarm {
    /// The oldest first, those of the grid after the cannon's.
    pub particles: Vec<Particle>,
    /// How many came, and how many the cannon was to shoot.
    born: u32,
    due: f64,
    shot: f64,
    /// How many there was no room for ([`MOST`]). (Of a layer blown apart, and of what
    /// bursts, only that there were any.)
    pub left_out: u64,
}

/// The particles of the last pictures.
#[derive(Default)]
pub(super) struct Swarms(History<Swarm>);

/// One of the chances that particle `id` takes: from 0 to 1.
fn chance(id: u32, which: u32) -> f32 {
    let mut h = 0x3c6e_f372 ^ id.wrapping_mul(0x85eb_ca6b);
    h ^= which.wrapping_mul(0xc2b2_ae35);
    for m in [0x2127_599b, 0x880d_3ed9] {
        h = (h ^ (h >> 15)).wrapping_mul(m);
    }
    ((h ^ (h >> 16)) >> 8) as f32 / (1 << 24) as f32
}

/// `much` of the way from `from` to `to`; all of it wherever that is far away.
pub(super) fn towards_part(from: f32, to: f32, much: f32) -> f32 {
    match much < 1. && from.is_finite() {
        true => from + (to - from) * much,
        false => to,
    }
}

/// `[x, y]` of `much` towards `degrees`, 0 being up.
fn towards(degrees: f32, much: f32) -> [f32; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [sin * much, -cos * much]
}

impl Affects {
    fn numbers(&self) -> [f64; 3] {
        [f64::from(self.from), self.older, self.feather]
    }

    /// How much it is for one from there of that age, in seconds.
    pub fn weight(&self, from: Source, age: f64) -> f32 {
        if self.from & from as u8 == 0 {
            return 0.;
        }
        if self.older == 0. {
            return 1.;
        }
        // (A step's time is no exact number.)
        let past = match self.older > 0. {
            true => age - self.older,
            false => -self.older - age,
        } + 1e-6;
        match self.feather > 0. {
            true => (0.5 + past / self.feather).clamp(0., 1.) as f32,
            false => f32::from(u8::from(past >= 0.)),
        }
    }
}

impl Rules {
    fn hash(&self) -> u64 {
        let (c, g) = (&self.cannon, &self.grid);
        let cannon = [
            c.barrel,
            c.rate,
            c.direction,
            c.spread,
            c.speed,
            c.speeds,
            c.radius,
        ];
        let affects = [
            self.bursts,
            self.falls,
            self.repels,
            self.repelled,
            self.walled,
            self.given,
        ];
        let gives = (self.gives.iter()).flat_map(|c| [c.what as f64, c.how as f64, c.low, c.high]);
        let all = (c.at.into_iter().chain(c.color).chain(cannon))
            .chain(g.at)
            .chain(g.size)
            .chain(g.count.map(f64::from))
            .chain(g.color)
            .chain([g.radius, self.repel, self.reach])
            .chain(self.layer)
            .chain(self.burst)
            .chain(self.gravity)
            .chain(affects.iter().flat_map(Affects::numbers))
            .chain(gives);
        hash(0, all.map(f64::to_bits))
    }
}

impl Map {
    fn cell(&self, x: isize, y: isize) -> [f32; 4] {
        let [w, h] = self.size;
        let within = |v: isize, n: usize| v.clamp(0, n as isize - 1) as usize;
        self.cells[within(y, h) * w + within(x, w)]
    }

    /// What one `2 * half` wide at `at` covers of it, where it is as large as a layer of
    /// `size`: the mean, in whole levels of 8 bits. `None`: it is beside the layer.
    pub fn below(&self, at: [f32; 2], half: f32, size: [f32; 2]) -> Option<[f32; 4]> {
        if (0..2).any(|k| !(0. ..size[k]).contains(&at[k])) {
            return None;
        }
        // (AE has it half a pixel further on.)
        let half = half.max(0.5);
        let corner = |side: f32| [0, 1].map(|k| (at[k] + 0.5 + side * half).clamp(0., size[k]));
        let color = self.mean(corner(-1.), corner(1.), size);
        Some(color.map(|v| (v.clamp(0., 1.) * 255. + 0.5).floor() / 255.))
    }

    /// How light it is there, and nothing beside it.
    pub fn light(&self, p: &Particle, size: [f32; 2]) -> f32 {
        let c = self.below(p.at, p.radius, size).unwrap_or_default();
        0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
    }

    /// How much more of channel `i` the pixel after the one at `at` has, across and down.
    fn lean(&self, at: [f32; 2], i: usize, size: [f32; 2]) -> [f32; 2] {
        let scale = [0, 1].map(|k| self.size[k] as f32 / size[k]);
        let [x, y] = [0, 1].map(|k| ((at[k] + 0.5).floor() * scale[k]) as isize);
        let level = |x, y| (self.cell(x, y)[i].clamp(0., 1.) * 255. + 0.5).floor() / 255.;
        let here = level(x, y);
        [
            (level(x + 1, y) - here) * scale[0],
            (level(x, y + 1) - here) * scale[1],
        ]
    }

    /// The mean colour, premultiplied, of what is between the corners, of a layer of `size`.
    fn mean(&self, low: [f32; 2], high: [f32; 2], size: [f32; 2]) -> [f32; 4] {
        let span = |k: usize| {
            let scale = self.size[k] as f32 / size[k];
            [low[k] * scale, high[k] * scale]
        };
        // How much of each way there is something of it, and how much of each cell; of many
        // at most some 16 cells, evenly.
        let way = |k: usize| {
            let [from, to] = span(k);
            let end = self.size[k] as f32;
            let (low, high) = (from.clamp(0., end), to.clamp(0., end));
            let (first, last) = (low as isize, high.ceil() as isize);
            let covers = move |i: isize| ((i + 1) as f32).min(high) - (i as f32).max(low);
            let cells = (first..last).step_by(((last - first) / 16).max(1) as usize);
            let there = (high - low) / (to - from).max(1e-9);
            (cells.map(move |i| (i, covers(i))), there)
        };
        let ((rows, down), (columns, across)) = (way(1), way(0));
        let (mut sum, mut all) = ([0.; 4], 0.);
        for (y, high) in rows {
            for (x, wide) in columns.clone() {
                let (part, c) = (wide * high, self.cell(x, y));
                (0..4).for_each(|i| sum[i] += part * c[i]);
                all += part;
            }
        }
        sum.map(|v| v / all.max(1e-9) * across * down)
    }
}

/// The corners of the squares, `2 * half` wide, that `size` is cut into: as many as cover it,
/// in its middle.
fn pieces(size: [f32; 2], half: f32) -> impl Iterator<Item = [f32; 2]> {
    let count = size.map(|v| (v / (2. * half) - 1e-3).ceil().max(1.) as u32);
    let from = [0, 1].map(|k| 0.5 * size[k] - half * count[k] as f32);
    let one = move |i: u32| {
        let place = [i % count[0], i / count[0]];
        [0, 1].map(|k| from[k] + 2. * half * place[k] as f32)
    };
    (0..count[0].saturating_mul(count[1])).map(one)
}

/// How far on the way from `from` to `to` they cross `edge`.
fn crossing(from: [f32; 2], to: [f32; 2], edge: &[[f32; 2]; 2]) -> Option<f32> {
    let less = |a: [f32; 2], b: [f32; 2]| [a[0] - b[0], a[1] - b[1]];
    let cross = |a: [f32; 2], b: [f32; 2]| a[0] * b[1] - a[1] * b[0];
    let (way, along, there) = (less(to, from), less(edge[1], edge[0]), less(edge[0], from));
    let much = cross(way, along);
    if much == 0. {
        return None;
    }
    let (t, on) = (cross(there, along) / much, cross(there, way) / much);
    (t > 0. && t <= 1. && (0. ..=1.).contains(&on)).then_some(t)
}

impl Field {
    /// How much `affects` is for `p` in step `k`, with the picture that says where.
    fn weight(&self, affects: &Affects, map: Option<&Map>, p: &Particle, k: u32) -> f32 {
        let weight = affects.weight(p.from, self.age(p, k));
        match map {
            Some(map) if weight > 0. => weight * map.light(p, self.size),
            _ => weight,
        }
    }

    /// In seconds.
    pub fn age(&self, p: &Particle, k: u32) -> f64 {
        f64::from(k - p.born) * self.step
    }

    /// Those of the cannon in step `k`; `next`: the cannon a step later.
    fn shoot(&self, swarm: &mut Swarm, c: &Cannon, next: &Cannon, k: u32) {
        swarm.due += c.rate.max(0.) * self.step;
        let count = (swarm.due.round() - swarm.shot).max(0.);
        swarm.shot += count;
        if c.radius <= 0. {
            return;
        }
        let step = self.step as f32;
        for i in 0..count as usize {
            if swarm.particles.len() >= MOST {
                swarm.left_out += count as u64 - i as u64;
                return;
            }
            swarm.born = swarm.born.wrapping_add(1);
            let id = swarm.born;
            // (They come one after another until the next step: from where the cannon is then,
            // and as fast as it shoots now. The first are ahead of the last.)
            let part = i as f64 / count;
            let then = |now: f64, next: f64| (now + (next - now) * part) as f32;
            let from = [0, 1].map(|k| then(c.at[k], next.at[k]));
            let aside = |which: u32| match c.barrel < 0. {
                true => c.barrel as f32 * (chance(id, which) + chance(id, which + 1) - 1.),
                false => c.barrel as f32 * (2. * chance(id, which) - 1.),
            };
            let at = [from[0] + aside(0), from[1] + aside(2)];
            let direction = then(c.direction, next.direction);
            let direction = direction + c.spread as f32 * (chance(id, 4) - 0.5);
            let speed = c.speed as f32 + c.speeds as f32 * (chance(id, 5) - 0.5);
            let [r, g, b] = c.color.map(|v| v as f32);
            let radius = c.radius as f32;
            let mut p = Particle::new(at, [r, g, b, 1.], radius, Source::Cannon, k, id);
            p.speed = towards(direction, speed);
            let ahead = step * (1. - (i as f32 + 1.) / count as f32);
            (0..2).for_each(|k| p.at[k] += p.speed[k] * ahead);
            swarm.particles.push(p);
        }
    }

    /// Those that come all at once.
    fn put(&self, swarm: &mut Swarm, rules: &Rules, k: u32) {
        let g = &rules.grid;
        let count = u64::from(g.count[0]) * u64::from(g.count[1]);
        if g.radius > 0. && swarm.particles.len() as u64 + count > MOST as u64 {
            swarm.left_out += count;
        } else if g.radius > 0. {
            let [r, gr, b] = g.color.map(|v| v as f32);
            for i in 0..count as u32 {
                let place = [i % g.count[0], i / g.count[0]];
                let at = [0, 1].map(|k| {
                    let part = (f64::from(place[k]) + 0.5) / f64::from(g.count[k]) - 0.5;
                    (g.at[k] + part * g.size[k]) as f32
                });
                swarm.born = swarm.born.wrapping_add(1);
                let (id, radius) = (swarm.born, g.radius as f32);
                let one = Particle::new(at, [r, gr, b, 1.], radius, Source::Grid, k, id);
                swarm.particles.push(one);
            }
        }
        let [radius, apart] = rules.layer.map(|v| v as f32);
        // (As with particles: only what is four times as large is blown apart.)
        if let Some((map, size)) = &self.blown
            && radius > 0.
            && 4. * radius <= size[0].min(size[1])
        {
            for low in pieces(*size, radius) {
                if swarm.particles.len() >= MOST {
                    swarm.left_out += 1;
                    return;
                }
                let color = map.mean(low, low.map(|v| v + 2. * radius), *size);
                if color[3] <= 0. {
                    continue;
                }
                let at = [0, 1].map(|k| low[k] + radius + 0.5 * (self.size[k] - size[k]));
                swarm.born = swarm.born.wrapping_add(1);
                let (id, from) = (swarm.born, Source::Layer);
                let mut p = Particle::new(at, straight(color), radius, from, k, id);
                p.speed = [6, 7].map(|which| apart * (chance(id, which) - 0.5));
                swarm.particles.push(p);
            }
        }
    }

    /// Those that burst give way to smaller ones.
    fn burst(&self, swarm: &mut Swarm, rules: &Rules, k: u32) {
        let radius = rules.burst[0].abs() as f32;
        let apart = rules.burst[1] as f32;
        if radius <= 0. {
            return;
        }
        let bursts = |p: &Particle| {
            // (Where a map or an age says how much, that is how likely it is in a step.)
            2. * radius <= p.radius
                && chance(p.id, 16 + k) < self.weight(&rules.bursts, self.bursts.as_ref(), p, k)
        };
        if !swarm.particles.iter().any(bursts) {
            return;
        }
        let mut all = Vec::with_capacity(swarm.particles.len());
        let mut born = swarm.born;
        for p in &swarm.particles {
            let bursts = bursts(p);
            if !bursts || all.len() >= MOST {
                swarm.left_out += u64::from(bursts);
                all.push(*p);
                continue;
            }
            let side = 2. * p.radius;
            for low in pieces([side; 2], radius) {
                born = born.wrapping_add(1);
                let covers = low.map(|v| (v + 2. * radius).min(side) - v.max(0.));
                let mut piece = Particle {
                    at: [0, 1].map(|k| p.at[k] + low[k] + radius - p.radius),
                    radius,
                    from: Source::Particle,
                    born: k,
                    id: born,
                    ..*p
                };
                piece.color[3] *= covers[0] * covers[1] / (4. * radius * radius);
                let speeds = [6, 7].map(|which| apart * (chance(born, which) - 0.5));
                (0..2).for_each(|k| piece.speed[k] += speeds[k]);
                all.push(piece);
            }
        }
        swarm.born = born;
        swarm.particles = all;
    }

    /// What pushes each of them, as if it weighed 1; but for what the ground pulls.
    fn forces(&self, swarm: &Swarm, rules: &Rules, k: u32, places: &mut Places) -> Vec<[f32; 2]> {
        let mut forces = vec![[0.; 2]; swarm.particles.len()];
        let (all, high) = (&swarm.particles, self.size[1]);
        let [strong, by_chance, degrees] = rules.gravity.map(|v| v as f32);
        if strong != 0. || by_chance != 0. {
            let down = towards(degrees, 1.);
            for (p, force) in all.iter().zip(&mut forces) {
                let much = self.weight(&rules.falls, self.falls.as_ref(), p, k);
                if much > 0. {
                    let more = by_chance * PULL * high * (2. * chance(p.id, !k) - 1.);
                    let pull = much * p.mass * (strong + more);
                    *force = down.map(|v| v * pull);
                }
            }
        }
        let (repel, reach) = (rules.repel as f32 * high, rules.reach.max(0.) as f32);
        if repel == 0. || rules.repels.from & 15 == 0 || rules.repelled.from & 15 == 0 {
            return forces;
        }
        let largest = all.iter().fold(0f32, |m, p| m.max(p.radius));
        places.fill(all.iter().map(|p| (p.at, 0.5 * (reach + largest))));
        let repels: Vec<f32> = (all.iter())
            .map(|p| self.weight(&rules.repels, self.repels.as_ref(), p, k))
            .collect();
        let repelled: Vec<f32> = (all.iter())
            .map(|p| self.weight(&rules.repelled, self.repelled.as_ref(), p, k))
            .collect();
        let (repel, most) = (repel * places.times(), (reach + largest).powi(2));
        places.pairs(|i, j| {
            let away = [0, 1].map(|k| all[i].at[k] - all[j].at[k]);
            let square = away[0] * away[0] + away[1] * away[1];
            if square <= 0. || square >= most {
                return;
            }
            let far = square.sqrt();
            for (to, by, sign) in [(i, j, 1.), (j, i, -1.)] {
                let near = 1. - far / (reach + all[by].radius);
                if near > 0. {
                    let much = sign * repel * near * repels[by] * repelled[to] / far;
                    (0..2).for_each(|k| forces[to][k] += much * away[k]);
                }
            }
        });
        forces
    }

    /// What the map gives `p`, for as long as nothing else does; and how it leans there.
    fn give(&self, p: &mut Particle, rules: &Rules, k: u32) -> [f32; 2] {
        let mut leans = [0.; 2];
        let Some(map) = &self.gives else {
            return leans;
        };
        let much = rules.given.weight(p.from, self.age(p, k));
        let Some(color) = map.below(p.at, p.radius, self.size).filter(|_| much > 0.) else {
            return leans;
        };
        for (i, channel) in rules.gives.iter().enumerate() {
            let (low, high) = (channel.low as f32, channel.high as f32);
            let value = |c: f32| low + (high - low) * c;
            let given = value(color[i]);
            let set = |v: &mut f32| *v = towards_part(*v, given, much);
            match channel.what {
                n @ 2..=4 => set(&mut p.color[n as usize - 2]),
                5 => set(&mut p.friction[0]),
                6 => set(&mut p.friction[1]),
                7 => set(&mut p.angle),
                8 => set(&mut p.spin),
                9 => set(&mut p.torque),
                10 => p.scale.iter_mut().for_each(set),
                11 => set(&mut p.scale[0]),
                12 => set(&mut p.scale[1]),
                13 => set(&mut p.at[0]),
                14 => set(&mut p.at[1]),
                16 => set(&mut p.speed[0]),
                17 => set(&mut p.speed[1]),
                19 => set(&mut p.force[0]),
                20 => set(&mut p.force[1]),
                21 => set(&mut p.color[3]),
                22 => set(&mut p.mass),
                23 => set(&mut p.life),
                27 => set(&mut p.grows),
                what @ (15 | 18) => {
                    let more = map.lean(p.at, i, self.size);
                    for k in 0..2 {
                        let lean = SLOPE * much * value(0.5 - 0.5 * more[k]);
                        match what {
                            15 => p.speed[k] += lean,
                            _ => leans[k] += lean,
                        }
                    }
                }
                // (Letters, their size, and which frame of a layer: not of dots.)
                _ => {}
            }
        }
        p.mass = p.mass.max(1e-3);
        leans
    }

    /// `p` a step later.
    fn go(&self, p: &mut Particle, force: [f32; 2], wall: bool) {
        let step = self.step as f32;
        let pull = PULL * self.size[1];
        let mut force = [0, 1].map(|k| force[k] + p.force[k]);
        let fast = p.speed[0].hypot(p.speed[1]);
        if fast == 0. {
            if force[0].hypot(force[1]) <= p.friction[1] * pull * p.mass {
                force = [0.; 2];
            }
        } else if p.friction[0] > 0. {
            let less = (1. - p.friction[0] * pull * step / fast).max(0.);
            p.speed = p.speed.map(|v| v * less);
        }
        let before = p.speed;
        (0..2).for_each(|k| p.speed[k] += force[k] / p.mass * step);
        if wall {
            self.bounce(p, before);
        }
        (0..2).for_each(|k| p.at[k] += p.speed[k] * step);
        // (It turns as hard as a ball of its size and weight.)
        let hard = 0.4 * p.mass * (p.radius / self.size[1]).powi(2);
        p.spin += p.torque / hard.max(1e-9) * step;
        p.angle += p.spin * step;
        p.scale = p.scale.map(|v| (v + p.grows * step).max(0.));
    }

    /// Turns `p` back where it would get to the wall: with the speed that it had `before`.
    fn bounce(&self, p: &mut Particle, before: [f32; 2]) {
        let step = self.step as f32;
        let fast = p.speed[0].hypot(p.speed[1]);
        if fast <= 0. {
            return;
        }
        let far = step + p.radius / fast;
        let to = [0, 1].map(|k| p.at[k] + p.speed[k] * far);
        let hits = self
            .wall
            .iter()
            .filter_map(|e| Some((crossing(p.at, to, e)?, e)));
        let Some((_, edge)) = hits.min_by(|a, b| a.0.total_cmp(&b.0)) else {
            return;
        };
        let along = [0, 1].map(|k| edge[1][k] - edge[0][k]);
        let square = along[0] * along[0] + along[1] * along[1];
        let much = 2. * (before[0] * along[0] + before[1] * along[1]) / square;
        p.speed = [0, 1].map(|k| much * along[k] - before[k]);
        // From then on it turns as if it rolled along the wall, half as fast.
        let (into, rolls) = (
            along[0] * before[1] - along[1] * before[0],
            along[0] * before[0] + along[1] * before[1],
        );
        let turns = rolls / (2. * p.radius * square.sqrt());
        p.spin = (turns * into.signum()).to_degrees();
    }

    fn step(&self, swarm: &mut Swarm, rules: &Rules, next: &Cannon, k: u32, places: &mut Places) {
        self.shoot(swarm, &rules.cannon, next, k);
        self.put(swarm, rules, k);
        self.burst(swarm, rules, k);
        let forces = self.forces(swarm, rules, k, places);
        for (p, force) in swarm.particles.iter_mut().zip(forces) {
            let leans = self.give(p, rules, k);
            let wall = !self.wall.is_empty() && rules.walled.weight(p.from, self.age(p, k)) > 0.;
            self.go(p, [0, 1].map(|k| force[k] + leans[k]), wall);
        }
        // (What is this far away does not come back.)
        let far = self.size.map(|v| 20. * v.max(100.));
        swarm.particles.retain(|p| {
            let alive = self.age(p, k) < f64::from(p.life);
            alive && (0..2).all(|k| p.at[k].abs() <= far[k])
        });
    }
}

/// Premultiplied to straight.
fn straight([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    let all = a.max(1e-6);
    [r / all, g / all, b / all, a]
}

/// How many steps begin in the first `t` seconds, with the first at 0.
pub(super) fn steps(t: f64, step: f64) -> u32 {
    ((t / step + 1e-4).floor().max(0.) + 1.).min(f64::from(u32::MAX / 2)) as u32
}

impl Swarms {
    /// The particles after `steps` steps. `rules` tells what a step goes by; `of` is of what
    /// `field` holds; `patient`: whether this may take as long as it takes. Where not, `None`
    /// says that there is more to do.
    pub fn at(
        &self,
        field: &Field,
        of: u64,
        steps: u32,
        rules: &dyn Fn(u32) -> Rules,
        changes: bool,
        patient: bool,
    ) -> Option<Swarm> {
        let always = rules(0);
        let rules = |k: u32| if changes { rules(k) } else { always };
        let edges = field.wall.iter().flatten().flatten();
        let edges = edges.map(|v| u64::from(v.to_bits()));
        let size = field.size.map(|v| u64::from(v.to_bits()));
        let same = [of, field.step.to_bits()].into_iter().chain(size);
        let course = Course {
            begin: hash(1, same.chain(edges)),
            weather: &|k| {
                let next = rules(k + 1).cannon;
                let then = [next.at[0], next.at[1], next.direction];
                hash(rules(k).hash(), then.map(f64::to_bits))
            },
            changes,
            patient,
            milestone: MILESTONE,
        };
        let mut places = Places::default();
        self.0.at(
            &course,
            steps,
            Swarm::default,
            |swarm, k| {
                let now = rules(k);
                let next = rules(k + 1).cannon;
                field.step(swarm, &now, &next, k, &mut places);
            },
            |swarm| swarm.particles.len() * size_of::<Particle>(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Affects = Affects {
        from: 15,
        older: 0.,
        feather: 0.,
    };

    /// Nothing happens on a layer of 640 by 360.
    fn rules() -> Rules {
        Rules {
            cannon: Cannon {
                at: [320., 180.],
                barrel: 0.,
                rate: 0.,
                direction: 0.,
                spread: 0.,
                speed: 0.,
                speeds: 0.,
                color: [1., 0., 0.],
                radius: 3.,
            },
            grid: Grid {
                at: [320., 180.],
                size: [40., 100.],
                count: [0, 1],
                color: [1., 0., 0.],
                radius: 3.,
            },
            layer: [0.; 2],
            burst: [0.; 2],
            bursts: ALL,
            gravity: [0., 0., 180.],
            falls: ALL,
            repel: 0.,
            reach: 0.,
            repels: ALL,
            repelled: ALL,
            walled: ALL,
            given: ALL,
            gives: [Channel::default(); 3],
        }
    }

    /// A layer of 640 by 360 in a comp of 25 frames a second.
    fn field() -> Field {
        Field {
            size: [640., 360.],
            step: 0.04,
            ..Default::default()
        }
    }

    /// The same colour all over.
    fn even(v: f32) -> Option<Map> {
        Some(Map {
            size: [2, 2],
            cells: vec![[v, v, v, 1.]; 4].into(),
        })
    }

    /// The particles after `steps`, going by `now` in the first step and by `then`.
    fn after(field: &Field, now: Rules, then: Rules, steps: u32) -> Vec<Particle> {
        let of = |k| if k == 0 { now } else { then };
        let swarm = Swarms::default().at(field, 0, steps, &of, true, true);
        swarm.unwrap().particles
    }

    fn near(name: &str, ours: f32, ae: f32, by: f32) {
        assert!((ours - ae).abs() <= by, "{name}: AE {ae}, this {ours}");
    }

    /// The numbers are where AE 26.2.1 has the middles of the dots.
    #[test]
    fn the_cannon_shoots_as_in_ae() {
        let mut r = rules();
        (r.cannon.rate, r.cannon.speed) = (10., 130.);
        for (gravity, ae) in [
            (0., [117.6, 128., 143.6, 154., 169.6]),
            (120., [132.58, 138.56, 148.99, 156.88, 170.18]),
        ] {
            r.gravity[0] = gravity;
            let all = after(&field(), r, r, steps(0.5, 0.04));
            assert_eq!(all.len(), 5);
            for (p, ae) in all.iter().zip(ae) {
                near("up", p.at[1], ae, 0.02);
                near("aside", p.at[0], 320., 0.001);
            }
        }
        // Two of a step are half a step apart.
        (r.gravity[0], r.cannon.rate, r.cannon.speed) = (0., 50., 300.);
        let all = after(&field(), r, r, 1);
        assert_eq!(
            all.iter().map(|p| p.at[1]).collect::<Vec<_>>(),
            [162., 168.]
        );
    }

    /// One dot that something holds up: how far it came.
    #[test]
    fn friction_and_mass_are_as_in_ae() {
        let given = |what, low, channel: usize| {
            let mut r = rules();
            r.gives[channel] = Channel {
                what,
                how: 1,
                low,
                high: low,
            };
            r
        };
        let with = Field {
            gives: even(0.5),
            ..field()
        };
        let falls = |mut r: Rules, steps| {
            r.gravity[0] = 100.;
            let mut now = r;
            now.grid.count = [1, 1];
            after(&with, now, r, steps)[0].at
        };
        for (friction, ae) in [(0.001, 54.33), (0.003, 50.65), (0.01, 37.82), (0.03, 4.16)] {
            near(
                "falls",
                falls(given(5, friction, 0), 26)[1] - 180.,
                ae,
                0.03,
            );
        }
        for (friction, ae) in [(0.01, 56.16), (0.03, 0.)] {
            near(
                "stands",
                falls(given(6, friction, 0), 26)[1] - 180.,
                ae,
                0.03,
            );
        }
        for (friction, ae) in [(0.003, 125.7), (0.03, 104.99), (0.1, 52.73), (0.3, 15.07)] {
            let r = given(5, friction, 0);
            let mut now = r;
            (now.cannon.rate, now.cannon.speed) = (25., 200.);
            let at = after(&with, now, r, 16)[0].at;
            near("slides", 180. - at[1], ae, 0.05);
        }
        // Twice as heavy, and pushed aside.
        let mut r = given(22, 2., 0);
        r.gives[1] = given(19, 50., 1).gives[1];
        let at = falls(r, 13);
        near("pushed", at[0] - 320., 3.64, 0.01);
        near("heavy", at[1] - 180., 13.52, 0.01);
        // One that lives half a second is gone then.
        for (steps, there) in [(12, 1), (13, 0)] {
            let r = given(23, 0.48, 0);
            let mut now = r;
            now.grid.count = [1, 1];
            assert_eq!(after(&with, now, r, steps).len(), there);
        }
        // What leans on an even map has the middle of its values.
        let mut r = given(15, 0., 0);
        r.gives[0].high = 1.;
        let mut now = r;
        now.grid.count = [1, 1];
        near("leans", after(&with, now, r, 1)[0].at[0] - 320., 2., 0.001);
        // Turned at 30 degrees a second, and faster and faster.
        for (what, steps, ae) in [(8, 1, 1.2), (8, 21, 25.2), (9, 1, 17.28), (9, 6, 362.9)] {
            let r = given(what, 30., 0);
            let mut now = r;
            (now.grid.count, now.grid.radius) = ([1, 1], 30.);
            near("turns", after(&with, now, r, steps)[0].angle, ae, 0.05);
        }
    }

    /// Where a map puts particles, and how fast one goes where it leans, on AE 26.2.1's.
    #[test]
    fn maps_are_read_as_in_ae() {
        let map = |level: &dyn Fn(usize, usize) -> usize| {
            let at = |i: usize| level(i % 640, i / 640) as f32 / 255.;
            let cells = (0..640 * 360).map(|i| [at(i), at(i), at(i), 1.]).collect();
            Some(Map {
                size: [640, 360],
                cells,
            })
        };
        let given = |what, high: f64, steps, from: [f64; 2], map: Option<Map>| {
            let mut r = rules();
            r.gives[0] = Channel {
                what,
                how: 1,
                low: if what == 15 { -high } else { 0. },
                high,
            };
            let mut now = r;
            now.grid = Grid {
                at: from,
                count: [1, 1],
                radius: 4.,
                ..r.grid
            };
            let with = Field {
                gives: map,
                ..field()
            };
            after(&with, now, r, steps)[0].at
        };
        let ramp = |x: usize, _: usize| (x * 2 + 1) * 255 / 1280;
        let squares = |x: usize, y: usize| (x / 40 + y / 40) % 2 * 160;
        for (from, ae) in [(40., 40.16), (200., 198.27), (280., 278.59), (600., 599.84)] {
            let at = given(13, 640., 13, [from, 180.], map(&ramp));
            near("a ramp", at[0], ae, 0.01);
        }
        for (down, ae) in [(36., 376.5), (108., 0.)] {
            near(
                "squares",
                given(13, 640., 13, [40., down], map(&squares))[0],
                ae,
                0.05,
            );
        }
        for (from, ae) in [(40., 0.), (200., -0.33), (440., 0.)] {
            let at = given(15, 1., 6, [from, 180.], map(&ramp));
            near("leans", at[0] - from as f32, ae, 0.005);
        }
    }

    /// Two that push each other: how far apart they are.
    #[test]
    fn particles_repel_as_in_ae() {
        let mut r = rules();
        (r.repel, r.reach) = (20., 50.);
        let mut now = r;
        now.grid.count = [2, 1];
        for (steps, ae) in [(1, 34.35), (2, 56.8), (3, 79.25), (6, 146.62)] {
            let all = after(&field(), now, r, steps);
            near("apart", all[1].at[0] - all[0].at[0], ae, 0.05);
        }
        // Beyond their reach nothing happens.
        now.reach = 10.;
        let all = after(&field(), now, now, 1);
        near("far", all[1].at[0] - all[0].at[0], 20., 0.001);
        // A large one reaches further: from the cannon, beside one of the grid.
        let mut r = rules();
        (r.repel, r.reach) = (2., 30.);
        let mut now = r;
        (now.cannon.rate, now.cannon.radius) = (25., 10.);
        (now.grid.count, now.grid.at, now.grid.radius) = ([1, 1], [340., 180.], 2.);
        let all = after(&field(), now, r, 2);
        near("the large", all[0].at[0], 318.74, 0.01);
        near("the small", all[1].at[0], 341.7, 0.01);
    }

    #[test]
    fn walls_turn_particles_back_as_in_ae() {
        let around = |corners: &[[f32; 2]]| {
            let edge = |i: usize| [corners[i], corners[(i + 1) % corners.len()]];
            (0..corners.len()).map(edge).collect::<Vec<_>>()
        };
        let square = around(&[[220., 100.], [420., 100.], [420., 260.], [220., 260.]]);
        let slanted = around(&[[250., 60.], [420., 100.], [380., 300.], [220., 260.]]);
        // (How far a square is turned shows up to a quarter.)
        for (wall, direction, speed, gravity, steps, ae, turned) in [
            (&square, 30., 200., 0., 16, [384., 138.43], 79.),
            (&square, 30., 200., 0., 26, [408., 207.71], 1.),
            (&square, 30., 200., 0., 51, [308., 131.5], 20.),
            (&square, 0., 100., 200., 38, [320., 249.12], 0.),
            (&square, 0., 100., 200., 51, [320., 176.32], 0.),
            (&slanted, 90., 200., 0., 26, [281.85, 130.77], 60.),
            (&slanted, 90., 200., 0., 51, [404.16, 99.89], 32.),
            (&slanted, 20., 200., 0., 51, [375.32, 168.98], 25.),
        ] {
            let mut r = rules();
            (r.cannon.direction, r.gravity[0]) = (direction, gravity);
            let mut now = r;
            (now.cannon.rate, now.cannon.speed) = (25., speed);
            let with = Field {
                wall: wall.clone(),
                ..field()
            };
            let p = after(&with, now, r, steps)[0];
            near("across", p.at[0], ae[0], 0.03);
            near("down", p.at[1], ae[1], 0.03);
            let off = (p.angle - turned + 45.).rem_euclid(90.) - 45.;
            near("turned", off, 0., 1.5);
        }
    }

    /// A particle gives way to as many as cover it, only where they are half as large.
    #[test]
    fn particles_burst_as_in_ae() {
        let count = |radius| {
            let mut r = rules();
            r.burst = [radius, 0.];
            let mut now = r;
            (now.grid.count, now.grid.radius) = ([1, 1], 30.);
            after(&field(), now, r, 2)
        };
        for (radius, ae) in [(5., 36), (7., 25), (14., 9), (15., 4), (15.5, 1), (29., 1)] {
            let all = count(radius);
            assert_eq!(all.len(), ae, "{radius}");
            // All of them together are as much as it was.
            let much = |p: &Particle| p.color[3] * 4. * p.radius * p.radius;
            near("much", all.iter().map(much).sum(), 3600., 1.);
        }
    }

    #[test]
    fn particles_are_the_same_whichever_way_a_time_is_reached() {
        let mut r = rules();
        (r.cannon.rate, r.cannon.speed, r.cannon.spread) = (60., 130., 20.);
        (r.cannon.speeds, r.gravity, r.repel, r.reach) = (20., [120., 0.01, 180.], 0.1, 10.);
        let field = field();
        let places = |swarm: Swarm| -> Vec<_> {
            (swarm.particles.iter())
                .map(|p| (p.id, p.at.map(f32::to_bits)))
                .collect()
        };
        let at =
            |swarms: &Swarms, steps, patient| swarms.at(&field, 0, steps, &|_| r, false, patient);
        let once = places(at(&Swarms::default(), 230, true).unwrap());
        assert!(once.len() > 300);
        let swarms = Swarms::default();
        for steps in [250, 20, 130, 230] {
            let there = places(at(&swarms, steps, true).unwrap());
            assert!(steps != 230 || there == once);
        }
        // Where the frame is given up it ends at once, and goes on from there later.
        let left = Swarms::default();
        let asked = std::sync::atomic::AtomicU32::new(0);
        let wanted = move || asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 100;
        let given_up = || at(&left, 230, true).is_none();
        assert!(bae_render::effect::with_frame_wanted(
            std::sync::Arc::new(wanted),
            given_up
        ));
        assert!(places(at(&left, 230, true).unwrap()) == once);
        let hasty = Swarms::default();
        let asked = std::iter::repeat_with(|| at(&hasty, 230, false));
        assert!(places(asked.take(10_000).flatten().next().unwrap()) == once);
    }
}
