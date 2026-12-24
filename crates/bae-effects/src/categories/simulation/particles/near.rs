//! Which of many round things may touch each other.

/// Where they are, in squares as wide as they are or up to twice that.
#[derive(Default)]
pub(super) struct Places {
    at: Vec<[f32; 2]>,
    /// How wide the squares of each are: `2^n`.
    levels: Vec<i32>,
    cells: Vec<[i32; 2]>,
    first: Vec<u32>,
    next: Vec<u32>,
    /// Which widths there are, from the widest.
    used: u32,
    widest: i32,
    /// Of how many pairs one is looked at.
    every: u32,
}

const NONE: u32 = u32::MAX;
/// How much finer than the widest the squares get.
const FINER: i32 = 5;
/// About how many pairs are looked at. Where there are more, as with hundreds of thousands in
/// one place, one of so many stands for the others: a step must not take minutes.
const MOST_PAIRS: u64 = 8_000_000;

impl Places {
    /// Where the list of `cell` begins, of those that `part` is left of when their numbers
    /// are divided by [`Self::every`].
    fn slot(&self, level: i32, [x, y]: [i32; 2], part: u32) -> usize {
        let h = (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
        let h = h ^ part.wrapping_mul(0x1b87_3593);
        let h = (h ^ (level as u32).wrapping_mul(0xc2b2_ae35)).wrapping_mul(0x27d4_eb2f);
        (h >> 8) as usize & (self.first.len() - 1)
    }

    fn cell(at: [f32; 2], level: i32) -> [i32; 2] {
        at.map(|v| (v * (-level as f32).exp2()).floor() as i32)
    }

    /// Where each is, and half as wide as it is.
    pub fn fill(&mut self, all: impl Iterator<Item = ([f32; 2], f32)>) {
        self.at.clear();
        self.levels.clear();
        for (at, half) in all {
            self.at.push(at);
            self.levels.push((2. * half).max(1e-6).log2().ceil() as i32);
        }
        self.widest = self.levels.iter().copied().max().unwrap_or(0);
        self.used = 0;
        self.cells.clear();
        for (at, level) in self.at.iter().zip(&mut self.levels) {
            *level = (*level).max(self.widest - FINER);
            self.cells.push(Self::cell(*at, *level));
            self.used |= 1 << (self.widest - *level);
        }
        self.every = 1;
        self.link();
        let count = self.at.len() as u64;
        if count * count / 2 > MOST_PAIRS {
            let pairs = self.near();
            if pairs > MOST_PAIRS {
                self.every = pairs.div_ceil(MOST_PAIRS) as u32;
                self.link();
            }
        }
    }

    /// Puts everything on the list of its cell.
    fn link(&mut self) {
        self.first.clear();
        let slots = (2 * self.at.len()).next_power_of_two();
        self.first.resize(slots, NONE);
        self.next.clear();
        for i in 0..self.at.len() {
            let part = i as u32 % self.every;
            let slot = self.slot(self.levels[i], self.cells[i], part);
            self.next.push(self.first[slot]);
            self.first[slot] = i as u32;
        }
    }

    /// About how many pairs may touch.
    fn near(&self) -> u64 {
        let mut sizes = vec![0u32; self.first.len()];
        for (level, cell) in self.levels.iter().zip(&self.cells) {
            sizes[self.slot(*level, *cell, 0)] += 1;
        }
        let mut twice = 0;
        for (at, own) in self.at.iter().zip(&self.levels) {
            for level in self.coarser(*own) {
                let all = Self::around(*at, level).map(|c| sizes[self.slot(level, c, 0)]);
                let sum = all.map(u64::from).sum::<u64>();
                twice += if level == *own { sum } else { 2 * sum };
            }
        }
        twice / 2
    }

    /// How many pairs each one that is looked at stands for.
    pub fn times(&self) -> f32 {
        self.every as f32
    }

    /// The widths that there are from `own` on.
    fn coarser(&self, own: i32) -> impl Iterator<Item = i32> + use<> {
        let (used, widest) = (self.used, self.widest);
        (0..=widest - own)
            .filter(move |up| used & (1 << up) != 0)
            .map(move |up| widest - up)
    }

    /// The cell of `at` and those beside it.
    fn around(at: [f32; 2], level: i32) -> impl Iterator<Item = [i32; 2]> {
        let [x, y] = Self::cell(at, level);
        (0..9).map(move |k| [x + k % 3 - 1, y + k / 3 - 1])
    }

    /// Those in `cell` that make a pair with number `i`.
    fn within(&self, i: usize, level: i32, cell: [i32; 2], mut each: impl FnMut(usize)) {
        // (Two whose numbers add up to a multiple.)
        let part = (self.every - i as u32 % self.every) % self.every;
        let mut j = self.first[self.slot(level, cell, part)];
        while j != NONE {
            let other = j as usize;
            let pair = self.every == 1 || j % self.every == part;
            if pair && self.levels[other] == level && self.cells[other] == cell {
                each(other);
            }
            j = self.next[other];
        }
    }

    /// Every pair that may touch, once; of very many, some ([`Self::times`]).
    pub fn pairs(&self, mut each: impl FnMut(usize, usize)) {
        for (i, (at, own)) in self.at.iter().zip(&self.levels).enumerate() {
            for level in self.coarser(*own) {
                for cell in Self::around(*at, level) {
                    self.within(i, level, cell, |j| {
                        if level != *own || j > i {
                            each(i, j);
                        }
                    });
                }
            }
        }
    }

    /// Those that make a pair with number `i`, which is at `at` and twice `half` wide.
    pub fn beside(&self, i: usize, at: [f32; 2], half: f32, mut each: impl FnMut(usize)) {
        for level in self.coarser(self.widest - FINER) {
            let far = half + 0.5 * (level as f32).exp2();
            let [low, high] = [-far, far].map(|d| Self::cell(at.map(|v| v + d), level));
            for y in low[1]..=high[1] {
                for x in low[0]..=high[0] {
                    self.within(i, level, [x, y], &mut each);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spread over a square `wide` across, each a tenth wide.
    fn some(count: usize, wide: f32) -> Vec<([f32; 2], f32)> {
        let part = |i: usize, by: f32| wide * (i as f32 * by).fract();
        (0..count)
            .map(|i| ([part(i, 0.618_034), part(i, 0.754_877)], 0.05))
            .collect()
    }

    #[test]
    fn every_pair_is_there_once_unless_there_are_too_many() {
        let all = some(2000, 1.);
        let mut places = Places::default();
        places.fill(all.iter().copied());
        let mut seen = std::collections::HashSet::new();
        places.pairs(|i, j| assert!(seen.insert((i.min(j), i.max(j)))));
        assert_eq!(places.times(), 1.);
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                let [a, b] = [all[i].0, all[j].0];
                let near = (a[0] - b[0]).hypot(a[1] - b[1]) < 0.1;
                assert!(!near || seen.contains(&(i, j)));
            }
        }
    }

    /// Two hundred thousand in one place: about as many pairs as there are to be, and each
    /// one gets about as much as from all of the others.
    #[test]
    fn very_many_in_one_place_take_no_longer() {
        let all = some(200_000, 0.05);
        let mut places = Places::default();
        places.fill(all.iter().copied());
        let (mut pairs, mut each) = (0u64, vec![0u32; all.len()]);
        places.pairs(|i, j| {
            pairs += 1;
            each[i] += 1;
            each[j] += 1;
        });
        assert!((MOST_PAIRS / 2..2 * MOST_PAIRS).contains(&pairs), "{pairs}");
        for n in each {
            let much = f64::from(n) * f64::from(places.times()) / all.len() as f64;
            assert!((0.7..1.3).contains(&much), "{much}");
        }
    }
}
