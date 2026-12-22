//! Where After Effects 26.2.1 reads its gradient noise (the one behind
//! `noise()`) for what wiggles by itself: the text Wiggly Selector and the
//! shape operators Wiggle Paths and Wiggle Transform. Worked out from the
//! values AE gives for each setting, which agree to their last digits
//! (docs/spec/ae/text.md, AE-TXT-075; docs/spec/ae/shapes.md, AE-SHP-038 and
//! 039).

use crate::expr::noise::lattice;
use crate::text_select::Place;

/// Seconds AE adds to the layer time.
const TIME_START: f64 = 0.761234;
/// Between two dimensions, across the noise.
const DIMENSIONS_APART: f64 = 0.395_710_498_2;
/// Along the noise's space axis, the first unit; along its seed axis, seed 0.
const SPACE_START: f64 = 0.47512;
const SEED_START: f64 = 0.17312;
/// Between two Random Seeds.
const SEED_STEP: f64 = 0.135_275_895_188_236_43;

/// The noise for x, y and z at a place in it: `time` moves on with time,
/// `space` from one unit (character, copy, vertex) to the next, `seed` with
/// the random seed. `apart` is between the dimensions along `space`. Mostly
/// within ±1, now and then up to about ±1.4.
pub fn noise(time: f64, space: f64, seed: f64, apart: f64) -> [f64; 3] {
    [
        lattice([time, space, seed]),
        lattice([seed, time, space + apart]),
        lattice([seed, space + 2.0 * apart, time]),
    ]
}

/// Along the noise's time axis: Wiggles/Second at the layer time `seconds`,
/// and the Temporal Phase in degrees.
pub fn time(seconds: f64, per_second: f64, phase: f64) -> f64 {
    (seconds + TIME_START) * per_second + phase / 360.0
}

/// How far apart Correlation (percent) puts two neighboring units.
pub fn unit_step(correlation: f64) -> f64 {
    let apart = 1.0 - (correlation / 100.0).clamp(0.0, 1.0);
    if apart <= 0.5 {
        apart
    } else {
        0.5 + (apart - 0.5) * 5.5468
    }
}

/// A Wiggly Selector at one time.
#[derive(Clone, Copy, Debug)]
pub struct Selector {
    /// Layer time, seconds.
    pub seconds: f64,
    pub per_second: f64,
    /// Percent.
    pub correlation: f64,
    /// Degrees.
    pub temporal_phase: f64,
    pub spatial_phase: f64,
    pub random_seed: f64,
    pub place: Place,
}

impl Selector {
    /// The noise of each of `count` units, per dimension.
    pub fn units(&self, count: usize) -> impl Iterator<Item = [f64; 3]> + use<> {
        // Seed 0 is each selector's own, by its place in the layer: as if
        // the seeds went on there, 2500 for each animator.
        let (start, seed) = match self.random_seed.round() {
            seed if seed != 0.0 => ([0.0, 0.0], seed),
            _ => (
                [0.56423, 0.15423],
                (1_769_968 + 2500 * self.place.animator + self.place.selector) as f64,
            ),
        };
        let time = time(self.seconds, self.per_second, self.temporal_phase) + start[0];
        let space = SPACE_START + self.spatial_phase / 360.0 + start[1];
        let step = unit_step(self.correlation);
        let seed = SEED_START + seed * SEED_STEP;
        (0..count).map(move |i| noise(time, space + i as f64 * step, seed, DIMENSIONS_APART))
    }
}

/// The number AE makes of the way into a group (it wraps).
fn group_number(groups: &[usize]) -> u32 {
    groups.iter().fold(1_128_400, |number: u32, &group| {
        number
            .wrapping_add(group as u32)
            .wrapping_mul(2500)
            .wrapping_add(670_300)
    })
}

/// A Wiggle Paths or Wiggle Transform at one time, with its place in the
/// layer (every index from 0).
#[derive(Clone, Copy, Debug)]
pub struct Operator<'a> {
    /// Layer time, seconds.
    pub seconds: f64,
    pub per_second: f64,
    /// Percent.
    pub correlation: f64,
    /// Degrees.
    pub temporal_phase: f64,
    pub spatial_phase: f64,
    pub random_seed: f64,
    /// The layer in its comp; only Random Seed 0 depends on it.
    pub layer: usize,
    /// The groups around it, outermost first, each by its index in the one
    /// around it (every item counts, turned off or not).
    pub groups: &'a [usize],
    /// Its own index in its group; only Random Seed 0 depends on it.
    pub index: usize,
}

impl Operator<'_> {
    /// Wiggle Transform on the path item at `index` of the group that
    /// `groups` lead to (as in [`Operator`]; it may be inside the operator's
    /// own): x and y. `copies`: which copy of it, by the Repeaters above, the
    /// first one first; none without them.
    /// Anchor Point, Position and Scale take both, Rotation x; the path turns
    /// and scales about the anchor, all in its own space, before its groups
    /// and the Repeaters place it.
    pub fn transform(&self, groups: &[usize], index: usize, copies: &[usize]) -> [f64; 2] {
        let number = group_number(groups)
            .wrapping_add(index as u32)
            .wrapping_add(self.seed());
        let (mut unit, mut start) = (1u32, 1u32);
        for &copy in copies {
            start = start.wrapping_mul(1873);
            unit = unit.wrapping_mul(copy as u32 + 1).wrapping_add(start);
        }
        let [x, y, _] = self.noise(number, unit);
        [x, y]
    }

    /// Wiggle Paths' vertex number `vertex` of a path, the added ones
    /// (Detail) included: how far to its left it goes, in half Sizes.
    /// `copies` as in [`Self::transform`]; how AE numbers the copies of more
    /// than one Repeater is not known, only the last one counts here.
    pub fn vertex(&self, vertex: usize, copies: &[usize]) -> f64 {
        let number = self
            .seed()
            .wrapping_add(copies.last().map_or(1, |&copy| 2566 * (copy as u32 + 26)));
        self.noise(number, 3 * vertex as u32)[2]
    }

    /// Random Seed, or its own number for 0.
    fn seed(&self) -> u32 {
        match self.random_seed.round() as u32 {
            0 => group_number(self.groups).wrapping_add(self.index as u32),
            seed => seed,
        }
    }

    fn noise(&self, number: u32, unit: u32) -> [f64; 3] {
        let own = self.random_seed.round() == 0.0;
        let mut u = time(self.seconds, self.per_second, self.temporal_phase)
            + f64::from(number.wrapping_mul(number)) * 2.307_058_718_381_817_4e-5;
        // AE keeps Correlation in single precision, which shows at the high
        // units of copies.
        let step = unit_step(f64::from(self.correlation as f32));
        let mut v = SPACE_START + self.spatial_phase / 360.0 + f64::from(unit) * step;
        if own {
            u += 0.15423 + 0.39812 * self.layer as f64;
            v += 0.56423 + 1.20816 * self.layer as f64;
        }
        let w = SEED_START + f64::from(number) * SEED_STEP;
        noise(u, v, w, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STILL: Operator<'_> = Operator {
        seconds: 0.0,
        per_second: 0.0,
        correlation: 100.0,
        temporal_phase: 666.0,
        spatial_phase: 0.0,
        random_seed: 0.0,
        layer: 0,
        groups: &[0],
        index: 1,
    };

    /// Where AE 26.2.1 moved a path (Wiggle Transform, Position; Wiggle
    /// Paths on a straight line, left of it) at places all over a layer.
    #[test]
    fn shape_operators_are_aes() {
        let near = |got: f64, ae: f64, what: &str| {
            assert!((got - ae).abs() < 1e-6, "{what}: {got} vs {ae}");
        };
        let place = |layer, groups, index, random_seed| Operator {
            layer,
            groups,
            index,
            random_seed,
            ..STILL
        };
        for (o, x, y) in [
            (place(0, &[0], 1, 0.0), -0.12464801, 0.63065259),
            (place(1, &[1], 2, 0.0), -0.02909796, -0.12868472),
            (place(0, &[0, 0], 1, 0.0), 0.03042111, -0.1511151),
            (place(0, &[2], 1, 2.0), -0.39458804, 0.3149848),
            (place(0, &[], 1, 1.0), 0.64995239, 0.15609529),
        ] {
            let [gx, gy] = o.transform(o.groups, 0, &[]);
            near(gx, x, &format!("{o:?} x"));
            near(gy, y, &format!("{o:?} y"));
        }
        for (o, left) in [
            (place(0, &[0], 1, 0.0), 0.51372113),
            (place(4, &[0], 1, 0.0), -0.34920142),
            (place(1, &[1], 2, 0.0), 0.1956667),
            (place(0, &[0, 0, 0], 1, 0.0), -0.3865412),
            (place(0, &[], 2, 0.0), -0.03504441),
            (place(0, &[0], 1, 2.0), 0.28949219),
        ] {
            near(o.vertex(0, &[]), left, &format!("{o:?}"));
        }
        // Two a second.
        let running = Operator {
            seconds: 0.63,
            per_second: 2.0,
            temporal_phase: 0.0,
            random_seed: 1.0,
            ..STILL
        };
        near(running.transform(&[0], 0, &[])[0], -0.29692447, "transform");
        near(running.vertex(0, &[]), -0.10216024, "paths");
        // A group's second path; a Repeater's second and third copy.
        let one = |correlation, temporal_phase| Operator {
            correlation,
            temporal_phase,
            random_seed: 1.0,
            ..STILL
        };
        let [x, y] = one(75.0, 226.8).transform(&[0], 1, &[]);
        near(x, 0.2062666, "second path");
        near(y, -0.2305918, "second path");
        let x = one(63.7, 252.0).transform(&[0], 0, &[1])[0];
        near(x, -0.20624805, "copy");
        near(one(100.0, 252.0).vertex(0, &[2]), 0.42656445, "copy");
        // A path in a group inside the operator's, on seed 1 and on 0.
        let inside = |random_seed| Operator {
            random_seed,
            ..one(50.0, 252.0)
        };
        near(
            inside(1.0).transform(&[0, 0], 0, &[])[0],
            0.32429898,
            "a group inside",
        );
        near(
            inside(0.0).transform(&[0, 0], 0, &[])[0],
            -0.84450757,
            "a group inside, seed 0",
        );
    }

    /// Where AE 26.2.1 moved copies of a path under one to three Repeaters
    /// (Wiggle Transform, Position).
    #[test]
    fn copies_of_copies_are_aes() {
        for (correlation, copies, x, y) in [
            (50.0, &[0][..], 0.3355654, -0.3967326),
            (99.9, &[1], -0.5481870, 0.0029932),
            (99.0, &[0, 0], 1.0674850, 0.9043003),
            (50.0, &[2, 0], 0.9570264, -0.2233942),
            (50.0, &[0, 2], -0.2829346, -0.2062207),
            (99.9, &[1, 1], -0.1755713, 0.6611475),
            (50.0, &[2, 1], -0.3272046, 0.8226538),
            (99.0, &[0, 0, 1], 0.0764697, -0.0526855),
            (50.0, &[1, 1, 1], 0.5469238, 0.2986426),
        ] {
            let o = Operator {
                correlation,
                temporal_phase: 0.0,
                random_seed: 1.0,
                ..STILL
            };
            let [gx, gy] = o.transform(&[], 0, copies);
            assert!(
                (gx - x).abs() < 1e-5 && (gy - y).abs() < 1e-5,
                "{correlation} % {copies:?}: {gx} {gy} vs {x} {y}"
            );
        }
    }
}
