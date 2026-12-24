//! What moves a picture as a whole, from features followed through a shot
//! (Warp Stabilizer): the motion most of them share, and what each part of the
//! picture adds to it. Things that move by themselves are left out, however
//! large: a feature counts for as much as it went with the picture so far.
use crate::camera_track::{Sample, math::linear};
use bae_anim::glam::DVec2;
use bae_model::effect::stabilizer::CELLS;
use std::collections::HashMap;

/// What a feature nobody knows yet counts for, how that grows with every frame
/// it goes with the picture, and shrinks with every one it does not: a thing that
/// once went its own way is not taken for the picture when the two meet for a
/// moment.
const NEW: f64 = 0.5;
const GAIN: f64 = 1.3;
const LEFT: f64 = 0.5;
const LEAST: f64 = 1e-3;
/// How far around it a new one looks, in half the picture's longer side.
const NEAR: f64 = 0.1;
/// Motions of two features each that are tried on all the others.
const TRIES: u32 = 120;
/// How many features a part of the picture needs to have its own way.
const FEW: f64 = 3.;

pub struct PictureMotion {
    size: DVec2,
    seen: HashMap<u32, Seen>,
}
#[derive(Clone, Copy)]
struct Seen {
    at: DVec2,
    trust: f64,
}
struct Pair {
    id: u32,
    /// In half the picture's longer side, from its middle.
    at: DVec2,
    to: DVec2,
    trust: f64,
}

/// The view of a plane from a camera that turned and moved:
/// `(p + [a, d] + [[b, c], [e, f]] p) / (1 + [g, h] p)`.
#[derive(Clone, Copy, Default)]
struct View([f64; 8]);
impl View {
    fn of(&self, p: DVec2) -> DVec2 {
        let [a, b, c, d, e, f, g, h] = self.0;
        let there = p + DVec2::new(a + b * p.x + c * p.y, d + e * p.x + f * p.y);
        there / (1. + g * p.x + h * p.y).max(0.1)
    }
    /// Takes one feature, or two far enough apart, along.
    fn through(one: &Pair, two: &Pair) -> Self {
        let (from, to) = (two.at - one.at, two.to - one.to);
        let turn = if from.length() > 0.2 {
            // As complex numbers: the turn and zoom from `from` to `to`.
            DVec2::new(from.dot(to), from.perp_dot(to)) / from.length_squared() - DVec2::X
        } else {
            DVec2::ZERO
        };
        let shift = one.to - one.at - turned(turn, one.at);
        Self([shift.x, turn.x, -turn.y, shift.y, turn.y, turn.x, 0., 0.])
    }
    /// The best for `pairs`, each with its weight. What few features do not
    /// tell stays plain.
    fn best<'a>(pairs: impl Iterator<Item = (&'a Pair, f64)>) -> Option<Self> {
        let mut m = [[0.; 8]; 8];
        let mut r = [0.; 8];
        for (i, row) in m.iter_mut().enumerate() {
            row[i] = [1e-9, 0.01, 0.01, 1e-9, 0.01, 0.01, 0.05, 0.05][i];
        }
        for (pair, w) in pairs {
            let (p, q) = (pair.at, pair.to);
            let rows = [
                (
                    [1., p.x, p.y, 0., 0., 0., -p.x * q.x, -p.y * q.x],
                    q.x - p.x,
                ),
                (
                    [0., 0., 0., 1., p.x, p.y, -p.x * q.y, -p.y * q.y],
                    q.y - p.y,
                ),
            ];
            for (row, value) in rows {
                for i in 0..8 {
                    for j in 0..8 {
                        m[i][j] += w * row[i] * row[j];
                    }
                    r[i] += w * row[i] * value;
                }
            }
        }
        linear(m, r).map(Self)
    }
}
fn turned(turn: DVec2, p: DVec2) -> DVec2 {
    DVec2::new(turn.x * p.x - turn.y * p.y, turn.y * p.x + turn.x * p.y)
}

impl PictureMotion {
    /// Of pictures of `size`; features' places count from the middle.
    pub fn new(size: [u32; 2]) -> Self {
        Self {
            size: DVec2::new(f64::from(size[0]), f64::from(size[1])),
            seen: HashMap::new(),
        }
    }

    /// How the picture moved in the middle of each of three by three equal
    /// parts, in pixels, since the frame before. Nothing where no feature
    /// tells (a cut, a blank frame).
    pub fn step(&mut self, samples: &[Sample]) -> [DVec2; CELLS] {
        let half = self.size.max_element() * 0.5;
        let pairs: Vec<Pair> = samples
            .iter()
            .filter_map(|s| {
                let seen = self.seen.get(&s.id)?;
                Some(Pair {
                    id: s.id,
                    at: seen.at,
                    to: s.xy() / half,
                    trust: seen.trust,
                })
            })
            .collect();
        let view = shared(&pairs);
        let mut seen: HashMap<u32, Seen> = samples
            .iter()
            .map(|s| {
                let at = s.xy() / half;
                (s.id, Seen { at, trust: NEW })
            })
            .collect();
        let Some((view, slack)) = view else {
            self.seen = seen;
            self.introduce(&pairs);
            return [DVec2::ZERO; CELLS];
        };
        // Parts nearer to the camera, or bent by its shutter, move differently.
        let part = self.size / half / 3.;
        let mut own = [(DVec2::ZERO, FEW); CELLS];
        for pair in &pairs {
            let off = pair.to - view.of(pair.at);
            let known = seen.get_mut(&pair.id).expect("seen now");
            let like = near(off, slack);
            if like == 0. {
                known.trust = (pair.trust * LEFT).max(LEAST);
                continue;
            }
            known.trust = (pair.trust * GAIN).min(1.);
            let at = (pair.at / part).clamp(DVec2::NEG_ONE, DVec2::ONE);
            for (i, (sum, weights)) in own.iter_mut().enumerate() {
                let far = (at - middle(i)).abs();
                let w = pair.trust * like * (1. - far.x).max(0.) * (1. - far.y).max(0.);
                *sum += off * w;
                *weights += w;
            }
        }
        self.seen = seen;
        self.introduce(&pairs);
        std::array::from_fn(|i| {
            let at = middle(i) * part;
            let (sum, weights) = own[i];
            (view.of(at) - at + sum / weights) * half
        })
    }
}
impl PictureMotion {
    /// The features not in `known` yet count for as much as those around them:
    /// one that shows up on a thing belongs to it.
    fn introduce(&mut self, known: &[Pair]) {
        let around: Vec<Seen> = known.iter().map(|p| self.seen[&p.id]).collect();
        for pair in known {
            self.seen.remove(&pair.id);
        }
        for new in self.seen.values_mut() {
            let (mut sum, mut weights) = (1e-3, 1e-3);
            for old in &around {
                let far = old.at.distance_squared(new.at) / (NEAR * NEAR);
                let w = 1. / (1. + far * far);
                sum += w * old.trust;
                weights += w;
            }
            new.trust = (NEW * sum / weights).max(LEAST);
        }
        self.seen.extend(known.iter().map(|p| p.id).zip(around));
    }
}
/// The middle of a part, in parts from the picture's.
fn middle(cell: usize) -> DVec2 {
    DVec2::new((cell % 3) as f64, (cell / 3) as f64) - 1.
}
/// 1 where it belongs, 0 from `slack` on.
fn near(off: DVec2, slack: f64) -> f64 {
    (1. - off.length_squared() / (slack * slack))
        .max(0.)
        .powi(2)
}

/// The motion most of the known features share, and how far off it one may be
/// to go with it.
fn shared(pairs: &[Pair]) -> Option<(View, f64)> {
    // A pixel and a half of 1920, and more the faster it goes: what is near to
    // the camera and what is far part then.
    let slack = |view: &View| (1.5 + 0.12 * 960. * view.of(DVec2::ZERO).length()) / 960.;
    let mut random = 1_u32;
    let mut pick = || {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        pairs.get(((u64::from(random) * pairs.len() as u64) >> 32) as usize)
    };
    let mut best = (0., View::default());
    for _ in 0..TRIES {
        let view = View::through(pick()?, pick()?);
        // No lens yet: what it bends is still off by some.
        let slack = 2. * slack(&view);
        let score = pairs
            .iter()
            .map(|p| p.trust * near(p.to - view.of(p.at), slack))
            .sum();
        if score > best.0 {
            best = (score, view);
        }
    }
    let mut view = best.1;
    for round in 0..6 {
        let most = slack(&view);
        let slack = match round {
            0 => 2. * most,
            1 | 2 => most,
            // Down to what the features themselves are off by.
            _ => {
                let mut off: Vec<_> = pairs
                    .iter()
                    .map(|p| (p.to - view.of(p.at)).length())
                    .filter(|off| *off < most)
                    .collect();
                off.sort_by(f64::total_cmp);
                let usual = off.get(off.len() / 2).copied().unwrap_or(most);
                (4.5 * usual).clamp(0.5 / 960., most)
            }
        };
        let weights = pairs
            .iter()
            .map(|p| (p, p.trust * near(p.to - view.of(p.at), slack)));
        view = View::best(weights)?;
    }
    let slack = slack(&view);
    Some((view, slack))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [u32; 2] = [1920, 1080];
    /// Features every 80 pixels of the picture, those `thing` covers aside.
    fn plate(
        frame: u32,
        thing: impl Fn(DVec2) -> bool,
        view: impl Fn(DVec2) -> DVec2,
    ) -> Vec<Sample> {
        let mut out = Vec::new();
        // Wider than the picture: they come in as it moves.
        for (i, y) in (-20..20).enumerate() {
            for (j, x) in (-30..30).enumerate() {
                let at = view(DVec2::new(f64::from(x), f64::from(y)) * 80. + 7.);
                // Each off by its own tenth of a pixel, a new one every frame.
                let id = (i * 60 + j) as u32;
                let off = DVec2::from_angle(f64::from(id * 7 + frame * 13)) * 0.1;
                if at.x.abs() < 960. && at.y.abs() < 540. && !thing(at) {
                    let pixel = (at + off).as_vec2().to_array();
                    out.push(Sample { id, pixel });
                }
            }
        }
        out
    }
    /// Where what is in the middle of `cell` of frame `t - 1` goes.
    fn moved(cell: usize, was: impl Fn(DVec2) -> DVec2, is: impl Fn(DVec2) -> DVec2) -> DVec2 {
        let at = middle(cell) * DVec2::new(640., 360.);
        // Turned and moved: undone by its transpose.
        let start = was(DVec2::ZERO);
        let (x, y) = (was(DVec2::X) - start, was(DVec2::Y) - start);
        let off = at - start;
        is(DVec2::new(off.dot(x), off.dot(y))) - at
    }

    #[test]
    fn a_thing_that_covers_most_of_the_picture_does_not_move_it() {
        let view = |t: u32| {
            let t = f64::from(t);
            let turn = DVec2::from_angle(0.01 * (t / 5.).sin());
            move |p: DVec2| {
                turn.rotate(p) + DVec2::new(40. * (t / 6.).sin() * 5., 30. * (t / 4.).cos())
            }
        };
        let mut motion = PictureMotion::new(SIZE);
        for t in 0..60 {
            // 1300 pixels wide and as high as the picture, it comes in from the
            // left, for a while about as fast as the picture itself.
            let left = -960. - 1300. + 35. * f64::from(t);
            let covers = move |p: DVec2| p.x >= left && p.x < left + 1300.;
            let mut samples = plate(t, covers, view(t));
            for k in 0..220 {
                let on = DVec2::new(f64::from(k % 20) * 65. + 5., f64::from(k / 20) * 98. - 530.);
                let at = on + DVec2::new(left, 0.);
                if at.x.abs() < 960. {
                    let pixel = at.as_vec2().to_array();
                    samples.push(Sample {
                        id: 10_000 + k as u32,
                        pixel,
                    });
                }
            }
            let step = motion.step(&samples);
            if t == 0 {
                assert_eq!(step, [DVec2::ZERO; CELLS]);
                continue;
            }
            for (cell, step) in step.into_iter().enumerate() {
                let off = step - moved(cell, view(t - 1), view(t));
                assert!(off.length() < 1.3, "frame {t}, part {cell}: off by {off}");
            }
        }
    }

    #[test]
    fn a_part_nearer_to_the_camera_moves_its_own_way() {
        let mut motion = PictureMotion::new(SIZE);
        // The lowest third passes two pixels a frame faster.
        let view = |t: u32| {
            move |p: DVec2| {
                let faster = if p.y > 180. { 14. } else { 12. };
                p + DVec2::new(faster * f64::from(t), 0.)
            }
        };
        for t in 0..12 {
            let step = motion.step(&plate(t, |_| false, view(t)));
            if t > 4 {
                assert!((step[1].x - 12.).abs() < 0.5, "{step:?}");
                assert!((step[7].x - 14.).abs() < 0.5, "{step:?}");
            }
        }
    }

    #[test]
    fn a_cut_stands_still_and_one_feature_is_enough_to_go_on() {
        let mut motion = PictureMotion::new(SIZE);
        let one = |id, x| [Sample { id, pixel: [x, 5.] }];
        assert_eq!(motion.step(&one(1, 10.)), [DVec2::ZERO; CELLS]);
        let step = motion.step(&one(1, 13.));
        assert!(
            step.iter().all(|s| (*s - DVec2::X * 3.).length() < 0.1),
            "{step:?}"
        );
        assert_eq!(motion.step(&one(2, 300.)), [DVec2::ZERO; CELLS]);
        assert_eq!(motion.step(&[]), [DVec2::ZERO; CELLS]);
    }
}
