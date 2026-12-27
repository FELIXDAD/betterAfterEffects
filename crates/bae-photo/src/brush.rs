//! Round brushes: the way of the pointer as prints of a tip, and the ink that these leave.
//!
//! The prints are worked out once, here ([`Way`]). Whoever shows a stroke while it is painted and
//! whoever stores it print the same ones; what is stored is made by [`Ink`], on the processor, and
//! is the same to the last bit on every computer (`docs/spec/photo-model.md` §6): only sums,
//! products, quotients and roots.
//!
//! The numbers are those measured of Photoshop 27.3.1
//! (`docs/reference/ps/interaction/brush-profile.md`).

use rayon::prelude::*;
use rustc_hash::FxHashMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::tiles::SIDE;

const SIDE_: usize = SIDE as usize;
const PIXELS: usize = SIDE_ * SIDE_;

/// A round brush as it is set.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct Brush {
    /// Pixels across.
    pub size: f64,
    /// Percent: how far from the middle it begins to fade.
    pub hardness: f64,
    /// Percent of the size, from one print to the next.
    pub spacing: f64,
    /// Percent: how much ink a print leaves.
    pub flow: f64,
    /// Percent: how high it is when it is one across.
    pub roundness: f64,
    /// Degrees, counterclockwise.
    pub angle: f64,
    /// A pen that is pressed less paints thinner.
    pub pressure_size: bool,
    /// A pen that is pressed less covers less.
    pub pressure_opacity: bool,
}

impl Default for Brush {
    fn default() -> Self {
        Brush {
            size: 13.0,
            hardness: 100.0,
            spacing: 25.0,
            flow: 100.0,
            roundness: 100.0,
            angle: 0.0,
            pressure_size: false,
            pressure_opacity: false,
        }
    }
}

/// The largest brush, across.
pub const MAX_SIZE: f64 = 5000.0;

/// Where the pointer was, in pixels, and how much it was pressed, 0–1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: [f64; 2],
    pub pressure: f64,
}

/// A print of the tip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dab {
    pub at: [f32; 2],
    pub radius: f32,
    /// How much of the ink that is still missing it leaves in its middle.
    pub flow: f32,
    /// There is never more ink than this from it.
    pub most: f32,
}

/// The shape of a tip, all but its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tip {
    /// Radii from the middle that are all ink.
    pub core: f32,
    /// Beyond them there is 10^-(r / fade)² left.
    pub fade: f32,
    /// Where it ends: more than one radius, as its size is where a tenth is left.
    pub reach: f32,
    pub roundness: f32,
    /// Cosine and sine of the angle.
    pub turn: [f32; 2],
}

/// Of hardness 0, 10, 20 … 100 percent: core and fade.
const TIPS: [[f32; 2]; 11] = [
    [0.0, 1.0],
    [0.158, 0.867],
    [0.303, 0.740],
    [0.434, 0.621],
    [0.553, 0.509],
    [0.658, 0.406],
    [0.750, 0.310],
    [0.830, 0.222],
    [0.896, 0.142],
    [0.9495, 0.0703],
    [1.0, 0.0],
];

/// Half of it on either side of the rim is where a hard tip fades, in pixels.
const RIM: f32 = 0.9;

impl Tip {
    pub fn of(brush: &Brush) -> Self {
        let hardness = (brush.hardness / 10.0).clamp(0.0, 10.0) as f32;
        let below = (hardness as usize).min(9);
        let part = hardness - below as f32;
        let [core, fade] = [0, 1].map(|i| {
            let [a, b] = [TIPS[below][i], TIPS[below + 1][i]];
            a + (b - a) * part
        });
        let angle = brush.angle.to_radians();
        Tip {
            core,
            fade,
            reach: 1.648 - 0.0648 * hardness,
            roundness: (brush.roundness / 100.0).clamp(0.01, 1.0) as f32,
            turn: [angle.cos() as f32, angle.sin() as f32],
        }
    }

    /// How far from its middle a print of this radius leaves ink, in pixels.
    pub fn reaches(&self, radius: f32) -> f32 {
        self.reach * radius + RIM
    }

    /// The fade is less than a pixel wide: the rim is smoothed instead. Where that is.
    pub fn rim(&self, radius: f32) -> Option<f32> {
        // (Of what was measured a brush of 100 pixels is 99.2 across, one of 500 is 496.8.)
        (self.fade * radius < RIM).then(|| radius - (0.1 + 0.0059 * radius).min(1.6))
    }
}

/// The prints that a pointer leaves on its way.
#[derive(Clone, Debug)]
pub struct Way {
    brush: Brush,
    last: Option<Point>,
    /// From the last point to the next print.
    left: f64,
}

impl Way {
    pub fn new(brush: Brush) -> Self {
        Way {
            brush,
            last: None,
            left: 0.0,
        }
    }

    fn dab(&self, at: Point) -> Dab {
        let b = &self.brush;
        let pressure = at.pressure.clamp(0.0, 1.0);
        let by = |on: bool| if on { pressure } else { 1.0 };
        let size = b.size.clamp(1.0, MAX_SIZE) * by(b.pressure_size);
        // (In 255 steps, as measured.)
        let flow = (b.flow / 100.0 * 255.0).round().clamp(1.0, 255.0) / 255.0;
        Dab {
            at: at.at.map(|v| v as f32),
            radius: (size / 2.0).max(0.25) as f32,
            flow: flow as f32,
            most: by(b.pressure_opacity) as f32,
        }
    }

    /// The pointer is at `to` now: what it printed since the last point.
    pub fn go(&mut self, to: Point) -> Vec<Dab> {
        let Some(from) = self.last.replace(to) else {
            self.left = self.step(to);
            return vec![self.dab(to)];
        };
        let way = [to.at[0] - from.at[0], to.at[1] - from.at[1]];
        let length = (way[0] * way[0] + way[1] * way[1]).sqrt();
        let mut dabs = Vec::new();
        while self.left <= length && length > 0.0 {
            let t = self.left / length;
            let at = Point {
                at: [from.at[0] + way[0] * t, from.at[1] + way[1] * t],
                pressure: from.pressure + (to.pressure - from.pressure) * t,
            };
            dabs.push(self.dab(at));
            self.left += self.step(at);
        }
        self.left -= length;
        dabs
    }

    /// From a print there to the next one.
    fn step(&self, at: Point) -> f64 {
        let across = f64::from(self.dab(at).radius) * 2.0;
        (across * self.brush.spacing.clamp(1.0, 1000.0) / 100.0).max(0.25)
    }
}

/// Pixels from (inclusive) and to (exclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub from: [i32; 2],
    pub to: [i32; 2],
}

impl Area {
    pub fn and(self, other: Area) -> Area {
        Area {
            from: [0, 1].map(|i| self.from[i].max(other.from[i])),
            to: [0, 1].map(|i| self.to[i].min(other.to[i])),
        }
    }

    fn is_empty(self) -> bool {
        (0..2).any(|i| self.from[i] >= self.to[i])
    }
}

/// The ink of one stroke, 0 to 65535 a pixel, in tiles.
#[derive(Clone, Debug)]
pub struct Ink {
    tip: Tip,
    /// Nothing is painted outside.
    within: Area,
    tiles: FxHashMap<[i32; 2], Box<[u16]>>,
}

impl Ink {
    /// `within`: the canvas, as the prints count.
    pub fn new(tip: Tip, within: Area) -> Self {
        Ink {
            tip,
            within,
            tiles: FxHashMap::default(),
        }
    }

    /// The tiles with ink in them, in no order.
    pub fn tiles(&self) -> impl Iterator<Item = ([i32; 2], &[u16])> {
        self.tiles.iter().map(|(at, ink)| (*at, &**ink))
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn at(&self, at: [i32; 2]) -> Option<&[u16]> {
        self.tiles.get(&at).map(|ink| &**ink)
    }

    /// The pixels where `dab` may leave ink.
    pub fn area(&self, dab: &Dab) -> Area {
        let r = self.tip.reaches(dab.radius);
        let end = |v: f32| v.clamp(-1e9, 1e9) as i32;
        let own = Area {
            from: dab.at.map(|v| end((v - r).floor())),
            to: dab.at.map(|v| end((v + r).ceil())),
        };
        own.and(self.within)
    }

    /// The tiles where it changed.
    pub fn print(&mut self, dabs: &[Dab]) -> Vec<[i32; 2]> {
        let side = i32::from(SIDE);
        // Which of them touch which tile.
        let mut work: FxHashMap<[i32; 2], Vec<(Dab, Area)>> = FxHashMap::default();
        for dab in dabs {
            let area = self.area(dab);
            if area.is_empty() {
                continue;
            }
            let ends = |i: usize| area.from[i].div_euclid(side)..=(area.to[i] - 1).div_euclid(side);
            for y in ends(1) {
                for x in ends(0) {
                    work.entry([x, y]).or_default().push((*dab, area));
                }
            }
        }
        let mut work: Vec<_> = work
            .into_iter()
            .map(|(at, dabs)| {
                let ink = self.tiles.remove(&at);
                let ink = ink.unwrap_or_else(|| vec![0; PIXELS].into_boxed_slice());
                (at, dabs, ink)
            })
            .collect();
        let tip = self.tip;
        work.par_iter_mut()
            .for_each(|(at, dabs, ink)| print(&tip, *at, dabs, ink));
        let changed = work.iter().map(|(at, ..)| *at).collect();
        let done = work.into_iter().map(|(at, _, ink)| (at, ink));
        self.tiles.extend(done);
        changed
    }
}

/// The prints of `dabs`, one after the other, on the tile at `at`.
fn print(tip: &Tip, at: [i32; 2], dabs: &[(Dab, Area)], ink: &mut [u16]) {
    let side = i32::from(SIDE);
    let corner = at.map(|v| v * side);
    for (dab, area) in dabs {
        let range = |i: usize| {
            let from = (area.from[i] - corner[i]).clamp(0, side) as usize;
            from..(area.to[i] - corner[i]).clamp(0, side) as usize
        };
        let columns = range(0);
        if columns.is_empty() {
            continue;
        }
        for y in range(1) {
            // The middle of the first pixel, from that of the print.
            let from = [
                (corner[0] + columns.start as i32) as f32 + 0.5 - dab.at[0],
                (corner[1] + y as i32) as f32 + 0.5 - dab.at[1],
            ];
            let line = &mut ink[y * SIDE_..][..SIDE_][columns.clone()];
            match tip.rim(dab.radius) {
                Some(rim) => hard(tip, dab, rim, from, line),
                None => soft(tip, dab, from, line),
            }
        }
    }
}

/// How `from` and a step to the right count when the tip is a circle, a radius being `one`.
fn turned(tip: &Tip, from: [f32; 2], one: f32) -> ([f32; 2], [f32; 2]) {
    let [cos, sin] = tip.turn;
    let across = 1.0 / one;
    let down = across / tip.roundness;
    (
        [
            (from[0] * cos - from[1] * sin) * across,
            (from[0] * sin + from[1] * cos) * down,
        ],
        [cos * across, sin * down],
    )
}

#[inline(always)]
fn more(ink: &mut u16, part: f32, dab: &Dab) {
    let c = f32::from(*ink) / 65535.0;
    let missing = (dab.most - c).max(0.0);
    // (Within what 16 bits hold: `as` would look for more than that.)
    *ink = ((c + missing * part * dab.flow) * 65535.0 + 0.5) as i32 as u16;
}

#[inline(never)]
fn soft(tip: &Tip, dab: &Dab, from: [f32; 2], line: &mut [u16]) {
    let (from, step) = turned(tip, from, dab.radius);
    let fades = 1.0 / tip.fade;
    let end = tip.reach * tip.reach;
    for (i, ink) in line.iter_mut().enumerate() {
        let i = i as i32 as f32;
        let (x, y) = (from[0] + step[0] * i, from[1] + step[1] * i);
        let r2 = x * x + y * y;
        let out = (r2.sqrt() - tip.core).max(0.0) * fades;
        // (Never less than 2^-100.)
        let part = power_of_2((-std::f32::consts::LOG2_10 * (out * out)).max(-100.0));
        let part = if r2 < end { part } else { 0.0 };
        more(ink, part, dab);
    }
}

#[inline(never)]
fn hard(tip: &Tip, dab: &Dab, rim: f32, from: [f32; 2], line: &mut [u16]) {
    let (from, step) = turned(tip, from, 1.0);
    for (i, ink) in line.iter_mut().enumerate() {
        let i = i as i32 as f32;
        let (x, y) = (from[0] + step[0] * i, from[1] + step[1] * i);
        let out = (x * x + y * y).sqrt() - rim;
        let t = ((RIM - out) / (2.0 * RIM)).clamp(0.0, 1.0);
        more(ink, t * t * (3.0 - 2.0 * t), dab);
    }
}

/// 2^x for x from -100 to 0, the same to the last bit on every computer.
#[inline(always)]
fn power_of_2(x: f32) -> f32 {
    let whole = (x - 0.5) as i32;
    let f = x - whole as f32;
    // (2^f for f from -0.5 to 0.5.)
    let p = 1.0
        + f * (std::f32::consts::LN_2 + f * (0.240_226_5 + f * (0.055_504_1 + f * 0.009_618_1)));
    p * f32::from_bits(((whole + 127) << 23) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFERENCE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/reference/ps/interaction/"
    );

    fn everywhere() -> Area {
        Area {
            from: [-100_000; 2],
            to: [100_000; 2],
        }
    }

    fn at(ink: &Ink, x: i32, y: i32) -> f64 {
        let side = i32::from(SIDE);
        let tile = ink.tiles.get(&[x.div_euclid(side), y.div_euclid(side)]);
        let i = y.rem_euclid(side) * side + x.rem_euclid(side);
        tile.map_or(0.0, |t| f64::from(t[i as usize]) / 65535.0)
    }

    fn rows(file: &str) -> Vec<Vec<f64>> {
        let text = std::fs::read_to_string(format!("{REFERENCE}{file}")).unwrap();
        let row = |line: &str| line.split(',').map(|v| v.parse().unwrap()).collect();
        text.lines().skip(1).map(row).collect()
    }

    fn painted(brush: Brush, way: &[[f64; 2]]) -> Ink {
        let mut ink = Ink::new(Tip::of(&brush), everywhere());
        let mut pointer = Way::new(brush);
        for at in way {
            let dabs = pointer.go(Point {
                at: *at,
                pressure: 1.0,
            });
            ink.print(&dabs);
        }
        ink
    }

    /// One print of a brush of 500 pixels: every pixel from its middle to the right.
    #[test]
    fn a_print_is_as_soft_as_photoshops() {
        let all = rows("brush-hardness.csv");
        for (i, hardness) in (0..=100).step_by(10).enumerate() {
            let brush = Brush {
                size: 500.0,
                hardness: f64::from(hardness),
                ..Brush::default()
            };
            let ink = painted(brush, &[[0.5, 0.5]]);
            let mut worst = (0.0, 0.0);
            for row in &all {
                let want = 1.0 - row[i + 1] / 65535.0;
                let d = (at(&ink, row[0] as i32, 0) - want).abs();
                if d > worst.0 {
                    worst = (d, row[0]);
                }
            }
            // (The rim of a hard one is a pixel wide and may lie half of one elsewhere.)
            let most = if hardness == 100 { 0.06 } else { 0.004 };
            assert!(worst.0 < most, "{hardness}%: {worst:?}");
        }
    }

    /// Lines of four times the size, 25% of it from print to print, a tenth of the ink in each:
    /// 16 bits, along their middle.
    #[test]
    fn a_line_has_as_much_ink_as_photoshops() {
        let all = rows("brush-line.csv");
        for size in [100.0, 500.0] {
            for hardness in [0.0, 25.0, 50.0, 75.0, 100.0] {
                let brush = Brush {
                    size,
                    hardness,
                    flow: 10.0,
                    ..Brush::default()
                };
                let ink = painted(brush, &[[0.5, 0.5], [size * 4.0 + 0.5, 0.5]]);
                let own = |row: &&Vec<f64>| row[..3] == [16.0, size, hardness];
                let mut worst = (0.0, 0.0);
                for row in all.iter().filter(own) {
                    let want = 1.0 - row[4] / 65535.0;
                    let d = (at(&ink, row[3] as i32, 0) - want).abs();
                    if d > worst.0 {
                        worst = (d, row[3]);
                    }
                }
                assert!(worst.0 < 0.012, "{size} {hardness}%: {worst:?}");
            }
        }
    }

    /// However the way is cut up into points, the prints are the same.
    #[test]
    fn the_prints_do_not_depend_on_how_often_the_pointer_is_asked() {
        let brush = Brush {
            size: 40.0,
            spacing: 10.0,
            pressure_size: true,
            ..Brush::default()
        };
        let to = |t: f64| Point {
            at: [300.0 * t, 120.0 * t],
            pressure: 0.2 + 0.8 * t,
        };
        let dabs = |steps: i32| {
            let mut way = Way::new(brush);
            let points = (0..=steps).map(|i| to(f64::from(i) / f64::from(steps)));
            points.flat_map(|p| way.go(p)).collect::<Vec<_>>()
        };
        let (few, many) = (dabs(3), dabs(300));
        assert_eq!(few.len(), many.len());
        for (a, b) in few.iter().zip(&many) {
            assert!((a.at[0] - b.at[0]).abs() < 0.01 && (a.radius - b.radius).abs() < 0.01);
        }
        // Thin where it is pressed less.
        assert!(few[0].radius < 5.0 && few.last().unwrap().radius > 18.0);
    }

    #[test]
    fn nothing_is_painted_outside_the_canvas() {
        let brush = Brush {
            size: 300.0,
            hardness: 0.0,
            ..Brush::default()
        };
        let canvas = Area {
            from: [0, 0],
            to: [120, 90],
        };
        let mut ink = Ink::new(Tip::of(&brush), canvas);
        let mut way = Way::new(brush);
        ink.print(&way.go(Point {
            at: [100.0, 80.0],
            pressure: 1.0,
        }));
        assert_eq!(ink.tiles.len(), 1);
        assert!(at(&ink, 119, 89) > 0.9 && at(&ink, 0, 0) > 0.0);
        assert!(at(&ink, 120, 80) == 0.0 && at(&ink, 100, 90) == 0.0);
        ink.print(&way.go(Point {
            at: [900.0, 900.0],
            pressure: 1.0,
        }));
        assert_eq!(ink.tiles.len(), 1);
    }

    /// Flat and turned: it is as long as its size one way and a fifth of it the other.
    #[test]
    fn a_tip_can_be_flat_and_turned() {
        let brush = Brush {
            size: 100.0,
            roundness: 20.0,
            angle: 90.0,
            ..Brush::default()
        };
        let ink = painted(brush, &[[0.5, 0.5]]);
        assert!(at(&ink, 0, 45) > 0.99 && at(&ink, 0, -45) > 0.99);
        assert!(at(&ink, 7, 0) > 0.99 && at(&ink, 13, 0) == 0.0);
    }

    /// A pen that is hardly pressed covers little, however often it goes there.
    #[test]
    fn pressure_says_how_much_is_covered_at_most() {
        let brush = Brush {
            size: 60.0,
            pressure_opacity: true,
            ..Brush::default()
        };
        let mut ink = Ink::new(Tip::of(&brush), everywhere());
        let mut way = Way::new(brush);
        for x in [0.0, 200.0, 0.0, 200.0] {
            ink.print(&way.go(Point {
                at: [x, 0.0],
                pressure: 0.3,
            }));
        }
        assert!((at(&ink, 100, 0) - 0.3).abs() < 1e-3);
    }
}
