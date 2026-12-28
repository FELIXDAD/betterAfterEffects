//! Follows what is inside an outline from frame to frame, for a mask that is to stay on it: the
//! places in it that can be told from what is around them are looked for in the next frame
//! (Lucas and Kanade's way, from coarse to fine), and how all of them moved together is how the
//! outline moves. On the processor, in small grey pictures.

use crate::{CpuFrame, FrameRequest, MediaError, MediaSource};

/// How an outline may move.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Moves {
    Position,
    PositionRotation,
    #[default]
    PositionScaleRotation,
}

/// Turned, made larger and moved: `x` becomes `a x - b y + x0`, `y` becomes `b x + a y + y0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Similar {
    pub a: f64,
    pub b: f64,
    pub by: [f64; 2],
}

impl Similar {
    pub const NONE: Similar = Similar {
        a: 1.0,
        b: 0.0,
        by: [0.0; 2],
    };

    pub fn point(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.turn([x, y]);
        [x + self.by[0], y + self.by[1]]
    }

    /// Of a direction: it is not moved.
    pub fn turn(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [self.a * x - self.b * y, self.b * x + self.a * y]
    }

    /// This, and `next` after it.
    #[must_use]
    fn and(&self, next: &Similar) -> Similar {
        let [a, b] = next.turn([self.a, self.b]);
        Similar {
            a,
            b,
            by: next.point(self.by),
        }
    }

    /// What takes the first of each two nearest to the second. `None`: too few to tell.
    fn of(pairs: &[Pair], moves: Moves) -> Option<Self> {
        let n = pairs.len() as f64;
        if pairs.is_empty() || (moves != Moves::Position && pairs.len() < 3) {
            return None;
        }
        let mean = |i: usize, of: &dyn Fn(&Pair) -> [f64; 2]| {
            pairs.iter().map(|p| of(p)[i]).sum::<f64>() / n
        };
        let from = [0, 1].map(|i| mean(i, &|p| p.0));
        let to = [0, 1].map(|i| mean(i, &|p| p.1));
        let (mut dot, mut cross, mut size) = (0.0, 0.0, 0.0);
        for (p, q) in pairs {
            let [x, y] = [p[0] - from[0], p[1] - from[1]];
            let [u, v] = [q[0] - to[0], q[1] - to[1]];
            dot += x * u + y * v;
            cross += x * v - y * u;
            size += x * x + y * y;
        }
        let long = dot.hypot(cross);
        let (a, b) = match moves {
            Moves::Position => (1.0, 0.0),
            _ if size < 1e-9 || long < 1e-9 => (1.0, 0.0),
            Moves::PositionRotation => (dot / long, cross / long),
            Moves::PositionScaleRotation => (dot / size, cross / size),
        };
        let turned = Similar { a, b, by: [0.0; 2] }.turn(from);
        Some(Similar {
            a,
            b,
            by: [to[0] - turned[0], to[1] - turned[1]],
        })
    }
}

/// Where a place was, and where it is.
type Pair = ([f64; 2], [f64; 2]);

/// How light a picture is.
#[derive(Clone, Debug)]
struct Grey {
    wide: usize,
    high: usize,
    light: Vec<f32>,
}

impl Grey {
    /// `frame` with `by` of its pixels as one, on each side.
    fn of(frame: &CpuFrame, by: u32) -> Self {
        let (wide, high) = ((frame.width / by).max(2), (frame.height / by).max(2));
        // (Four of them say enough of a large one.)
        let inside = if by == 1 { 1 } else { 2 };
        let light = |x: u32, y: u32| {
            let mut sum = 0.0;
            for j in 0..inside {
                for i in 0..inside {
                    let at = |n: u32, k: u32, most: u32| (n * by + k * by / 2).min(most - 1);
                    let [r, g, b, _] =
                        frame.pixel_f32(at(x, i, frame.width), at(y, j, frame.height));
                    sum += 0.3 * r + 0.59 * g + 0.11 * b;
                }
            }
            sum / (inside * inside) as f32
        };
        let all = (0..high).flat_map(|y| (0..wide).map(move |x| (x, y)));
        Grey {
            light: all.map(|(x, y)| light(x, y)).collect(),
            wide: wide as usize,
            high: high as usize,
        }
    }

    /// Between its pixels too; beyond its edge it is as there.
    fn at(&self, x: f64, y: f64) -> f64 {
        let x = x.clamp(0.0, self.wide as f64 - 1.001);
        let y = y.clamp(0.0, self.high as f64 - 1.001);
        let (i, j) = (x as usize, y as usize);
        let (f, g) = (x - i as f64, y - j as f64);
        let o = j * self.wide + i;
        let p = |o: usize| f64::from(self.light[o]);
        let above = p(o) * (1.0 - f) + p(o + 1) * f;
        let below = p(o + self.wide) * (1.0 - f) + p(o + self.wide + 1) * f;
        above * (1.0 - g) + below * g
    }

    fn half(&self) -> Self {
        let (wide, high) = (self.wide / 2, self.high / 2);
        let one = |x: usize, y: usize| {
            let o = 2 * y * self.wide + 2 * x;
            let all = [o, o + 1, o + self.wide, o + self.wide + 1];
            all.map(|o| self.light[o]).iter().sum::<f32>() / 4.0
        };
        let all = (0..high).flat_map(|y| (0..wide).map(move |x| (x, y)));
        Grey {
            light: all.map(|(x, y)| one(x, y)).collect(),
            wide,
            high,
        }
    }

    /// Itself, half as large, and half of that.
    fn sizes(self) -> Vec<Self> {
        let mut out = vec![self];
        while out.len() < 3 && out[out.len() - 1].wide.min(out[out.len() - 1].high) >= 32 {
            out.push(out[out.len() - 1].half());
        }
        out
    }
}

/// How far around a place one looks.
const AROUND: i32 = 6;
/// So many places on each side of the outline's rectangle are tried, and so many followed.
const TRIED: usize = 9;
const FOLLOWED: usize = 24;

/// How it gets lighter around a place: across, down, and both.
struct Slopes {
    across: f64,
    both: f64,
    down: f64,
    /// Where, how it gets lighter there, and how light it is.
    all: Vec<([f64; 2], [f64; 2], f64)>,
}

impl Slopes {
    fn of(g: &Grey, [x, y]: [f64; 2]) -> Self {
        let side = (2 * AROUND + 1) as usize;
        let mut out = Slopes {
            across: 0.0,
            both: 0.0,
            down: 0.0,
            all: Vec::with_capacity(side * side),
        };
        for j in -AROUND..=AROUND {
            for i in -AROUND..=AROUND {
                let (i, j) = (f64::from(i), f64::from(j));
                let (u, v) = (x + i, y + j);
                let across = (g.at(u + 1.0, v) - g.at(u - 1.0, v)) / 2.0;
                let down = (g.at(u, v + 1.0) - g.at(u, v - 1.0)) / 2.0;
                out.across += across * across;
                out.both += across * down;
                out.down += down * down;
                out.all.push(([i, j], [across, down], g.at(u, v)));
            }
        }
        out
    }

    /// How well a place can be told from those beside it, whichever way it goes.
    fn clear(&self) -> f64 {
        let half = (self.across - self.down) / 2.0;
        (self.across + self.down) / 2.0 - half.hypot(self.both)
    }
}

/// Where what is at `p` in the first picture is in the second.
fn found(first: &[Grey], second: &[Grey], p: [f64; 2]) -> [f64; 2] {
    let mut by = [0.0; 2];
    for (level, (a, b)) in first.iter().zip(second).enumerate().rev() {
        let small = f64::from(1 << level);
        let at = p.map(|n| n / small);
        by = by.map(|n| n * 2.0);
        let slopes = Slopes::of(a, at);
        let whole = slopes.across * slopes.down - slopes.both * slopes.both;
        if whole < 1e-9 {
            continue;
        }
        for _ in 0..12 {
            let (mut x, mut y) = (0.0, 0.0);
            for (beside, slope, light) in &slopes.all {
                let there = b.at(at[0] + beside[0] + by[0], at[1] + beside[1] + by[1]);
                x += (light - there) * slope[0];
                y += (light - there) * slope[1];
            }
            let more = [
                (slopes.down * x - slopes.both * y) / whole,
                (slopes.across * y - slopes.both * x) / whole,
            ];
            by = [by[0] + more[0], by[1] + more[1]];
            if more[0].hypot(more[1]) < 0.01 {
                break;
            }
        }
    }
    [p[0] + by[0], p[1] + by[1]]
}

fn far(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn is_inside(outline: &[[f64; 2]], [x, y]: [f64; 2]) -> bool {
    let mut inside = false;
    let mut before = outline[outline.len() - 1];
    for &p in outline {
        let crosses = (p[1] > y) != (before[1] > y);
        if crosses && x < (before[0] - p[0]) * (y - p[1]) / (before[1] - p[1]) + p[0] {
            inside = !inside;
        }
        before = p;
    }
    inside
}

/// The rectangle around an outline: its corner and its size.
fn around(outline: &[[f64; 2]]) -> ([f64; 2], [f64; 2]) {
    let end = |i: usize, better: fn(f64, f64) -> f64, from: f64| {
        outline.iter().map(|p| p[i]).fold(from, better)
    };
    let least = [0, 1].map(|i| end(i, f64::min, f64::INFINITY));
    let most = [0, 1].map(|i| end(i, f64::max, f64::NEG_INFINITY));
    (least, [most[0] - least[0], most[1] - least[1]])
}

/// The places inside an outline that can be found again.
fn places(g: &Grey, outline: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let (corner, size) = around(outline);
    let part = |i: usize, n: usize| corner[i] + size[i] * (n as f64 + 0.5) / TRIED as f64;
    let mut all = Vec::new();
    for j in 0..TRIED {
        for i in 0..TRIED {
            let p = [part(0, i), part(1, j)];
            if is_inside(outline, p) {
                all.push((Slopes::of(g, p).clear(), p));
            }
        }
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let least = all.first().map_or(0.0, |best| best.0 * 0.02).max(1e-4);
    let good = all
        .into_iter()
        .take(FOLLOWED)
        .filter(|(clear, _)| *clear > least);
    good.map(|(_, p)| p).collect()
}

/// An outline that is followed: where it is in the last picture.
struct Follower {
    last: Vec<Grey>,
    outline: Vec<[f64; 2]>,
    moves: Moves,
}

impl Follower {
    fn new(first: Grey, outline: Vec<[f64; 2]>, moves: Moves) -> Self {
        Follower {
            last: first.sizes(),
            outline,
            moves,
        }
    }

    /// How it moved to the next picture. `None`: it is not to be found there.
    fn next(&mut self, picture: Grey) -> Option<Similar> {
        let now = picture.sizes();
        let all = places(&self.last[0], &self.outline).into_iter();
        // (What is not found on the way back was another place.)
        let pairs = all.filter_map(|p| {
            let q = found(&self.last, &now, p);
            let back = found(&now, &self.last, q);
            (far(back, p) < 0.7).then_some((p, q))
        });
        let mut pairs: Vec<Pair> = pairs.collect();
        let mut moved = Similar::of(&pairs, self.moves)?;
        for _ in 0..4 {
            // Those that went another way than most belong to something else.
            let off = |(p, q): &Pair| far(moved.point(*p), *q);
            let mut all: Vec<f64> = pairs.iter().map(off).collect();
            all.sort_by(f64::total_cmp);
            let most = (2.5 * all[all.len() / 2]).max(0.3);
            let with: Vec<Pair> = pairs.iter().filter(|p| off(p) <= most).copied().collect();
            let done = with.len() == pairs.len();
            pairs = with;
            moved = Similar::of(&pairs, self.moves)?;
            if done {
                break;
            }
        }
        for p in &mut self.outline {
            *p = moved.point(*p);
        }
        self.last = now;
        Some(moved)
    }
}

/// How an outline moves from the first of `frames` to each of the others, in pixels of `source`;
/// until it is not found any more, or `goes_on`, which is told how many were looked at, says no.
pub fn follow(
    source: &mut dyn MediaSource,
    frames: impl IntoIterator<Item = i64>,
    outline: &[[f64; 2]],
    moves: Moves,
    mut goes_on: impl FnMut(usize) -> bool,
) -> Result<Vec<Similar>, MediaError> {
    let mut out = Vec::new();
    if outline.len() < 3 {
        return Ok(out);
    }
    let mut frames = frames.into_iter();
    let mut read = |i: i64| source.decode_cpu(&FrameRequest::new(i).straight());
    let Some(first) = frames.next() else {
        return Ok(out);
    };
    let first = read(first)?;
    // Small, but the outline has forty pixels left on each side.
    let (_, size) = around(outline);
    let most = (size[0].min(size[1]) / 40.0).max(1.0) as u32;
    let by = (first.width.max(first.height) / 960).clamp(1, most.max(1));
    let large = f64::from(by);
    let small = outline.iter().map(|p| p.map(|n| n / large)).collect();
    let mut follower = Follower::new(Grey::of(&first, by), small, moves);
    let mut moved = Similar::NONE;
    for (n, i) in frames.enumerate() {
        if !goes_on(n + 1) {
            break;
        }
        let Some(next) = follower.next(Grey::of(&read(i)?, by)) else {
            break;
        };
        moved = moved.and(&next);
        out.push(Similar {
            by: moved.by.map(|n| n * large),
            ..moved
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: usize = 240;
    const HIGH: usize = 136;

    /// Something with a pattern over something with another: the first lies where `at` puts it.
    fn picture(at: &Similar) -> Grey {
        const WAVES: [[f64; 4]; 9] = [
            [0.31, 0.17, 0.4, 0.9],
            [-0.22, 0.41, 2.1, 0.7],
            [0.52, 0.09, 1.3, 0.5],
            [-0.08, 0.33, 4.4, 1.0],
            [0.14, -0.26, 3.2, 0.8],
            [0.44, 0.38, 5.1, 0.4],
            [-0.37, 0.12, 0.9, 0.6],
            [0.19, 0.55, 2.7, 0.5],
            [0.06, 0.11, 1.8, 0.9],
        ];
        let pattern = |x: f64, y: f64| {
            let all = WAVES.map(|[u, v, from, much]| much * (u * x + v * y + from).sin());
            0.5 + 0.08 * all.iter().sum::<f64>()
        };
        let behind =
            |x: f64, y: f64| 0.5 + 0.3 * (0.21 * x + 0.13 * y).sin() * (0.17 * y - 0.05 * x).sin();
        let size = at.a * at.a + at.b * at.b;
        let one = |i: usize| {
            let (x, y) = ((i % WIDE) as f64, (i / WIDE) as f64);
            let (u, v) = (x - at.by[0], y - at.by[1]);
            let own = [(at.a * u + at.b * v) / size, (at.a * v - at.b * u) / size];
            let inside = (60.0..=120.0).contains(&own[0]) && (40.0..=90.0).contains(&own[1]);
            (if inside {
                pattern(own[0], own[1])
            } else {
                behind(x, y)
            }) as f32
        };
        Grey {
            wide: WIDE,
            high: HIGH,
            light: (0..WIDE * HIGH).map(one).collect(),
        }
    }

    const OUTLINE: [[f64; 2]; 4] = [[60.0, 40.0], [120.0, 40.0], [120.0, 90.0], [60.0, 90.0]];

    /// Three pixels across, a little down, one and a half degrees and a hundredth larger a frame,
    /// around its middle.
    fn moving(n: f64) -> Similar {
        let (size, turn) = (1.0 + 0.01 * n, (1.5 * n).to_radians());
        let (a, b) = (size * turn.cos(), size * turn.sin());
        let (x, y) = (90.0, 65.0);
        Similar {
            a,
            b,
            by: [x - a * x + b * y + 3.0 * n, y - b * x - a * y + 1.2 * n],
        }
    }

    #[test]
    fn it_stays_on_what_moves_and_turns() {
        let mut follower = Follower::new(picture(&moving(0.0)), OUTLINE.to_vec(), Moves::default());
        let mut moved = Similar::NONE;
        for n in 1..=10 {
            let at = moving(f64::from(n));
            moved = moved.and(&follower.next(picture(&at)).unwrap());
            for (p, own) in OUTLINE.iter().zip(&follower.outline) {
                let off = far(at.point(*p), *own);
                assert!(off < 1.0, "frame {n}: {off}");
                assert!(far(moved.point(*p), *own) < 1e-6);
            }
        }
        // Where it is allowed to move only, it does not turn; where only to turn, not grow.
        let step = |moves| {
            let mut one = Follower::new(picture(&moving(0.0)), OUTLINE.to_vec(), moves);
            one.next(picture(&moving(1.0))).unwrap()
        };
        let only = step(Moves::Position);
        assert_eq!((only.a, only.b), (1.0, 0.0));
        let turned = step(Moves::PositionRotation);
        assert!((turned.a.hypot(turned.b) - 1.0).abs() < 1e-9 && turned.b > 0.01);
    }

    #[test]
    fn what_has_no_marks_is_not_followed() {
        let grey = || Grey {
            wide: WIDE,
            high: HIGH,
            light: vec![0.5; WIDE * HIGH],
        };
        let mut follower = Follower::new(grey(), OUTLINE.to_vec(), Moves::default());
        assert_eq!(follower.next(grey()), None);
    }

    /// Three pictures of the pattern, eight times as large: it goes 16 pixels across and 8 down
    /// from one to the next.
    struct Film(Vec<i64>);

    impl MediaSource for Film {
        fn info(&self) -> &crate::MediaInfo {
            unreachable!("nobody asks")
        }

        fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError> {
            const LARGER: usize = 8;
            self.0.push(request.index);
            let n = request.index as f64;
            let small = picture(&Similar {
                by: [2.0 * n, n],
                ..Similar::NONE
            });
            let (wide, high) = (WIDE * LARGER, HIGH * LARGER);
            let light = (0..wide * high).flat_map(|i| {
                let (x, y) = (i % wide / LARGER, i / wide / LARGER);
                let v = (small.light[y * WIDE + x] * 255.0).round() as u8;
                [v, v, v, 255]
            });
            Ok(CpuFrame {
                width: wide as u32,
                height: high as u32,
                format: crate::PixelFormat::Rgba8,
                data: light.collect(),
                alpha: crate::AlphaMode::Opaque,
                color: crate::ColorInfo::srgb(),
                pixel_aspect: crate::PixelAspect::SQUARE,
            })
        }
    }

    #[test]
    fn a_film_is_followed_in_its_own_pixels() {
        let outline = OUTLINE.map(|p| p.map(|n| n * 8.0));
        let mut film = Film(Vec::new());
        let mut seen = Vec::new();
        let went = follow(&mut film, 0..3, &outline, Moves::default(), |n| {
            seen.push(n);
            true
        });
        let went = went.unwrap();
        assert_eq!((film.0, seen, went.len()), (vec![0, 1, 2], vec![1, 2], 2));
        for (moved, n) in went.iter().zip([1.0, 2.0]) {
            for p in outline {
                let off = far(moved.point(p), [p[0] + 16.0 * n, p[1] + 8.0 * n]);
                assert!(off < 0.5, "{moved:?}: {off}");
            }
        }
        // Backwards, and stopped after the first: what was found until then is kept.
        let mut film = Film(Vec::new());
        let went = follow(&mut film, [2, 1, 0], &outline, Moves::Position, |n| n < 2);
        let went = went.unwrap();
        assert_eq!((film.0, went.len()), (vec![2, 1], 1));
        assert!(went[0].by[0] < 0.0);
    }

    #[test]
    fn one_after_the_other_is_both() {
        let (a, b) = (moving(3.0), moving(5.0));
        let p = [71.0, 12.0];
        assert!(far(a.and(&b).point(p), b.point(a.point(p))) < 1e-9);
        assert_eq!(Similar::NONE.and(&a), a);
    }
}
