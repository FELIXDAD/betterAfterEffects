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
        self.first.clear();
        let slots = (2 * self.at.len()).next_power_of_two();
        self.first.resize(slots, NONE);
        self.cells.clear();
        self.next.clear();
        for i in 0..self.at.len() {
            let level = self.levels[i].max(self.widest - FINER);
            let cell = Self::cell(self.at[i], level);
            let slot = self.slot(level, cell);
            self.levels[i] = level;
            self.cells.push(cell);
            self.next.push(self.first[slot]);
            self.first[slot] = i as u32;
            self.used |= 1 << (self.widest - level);
        }
    }

    /// Those in `cell`.
    fn within(&self, level: i32, cell: [i32; 2], mut each: impl FnMut(usize)) {
        let mut j = self.first[self.slot(level, cell)];
        while j != NONE {
            let other = j as usize;
            if self.levels[other] == level && self.cells[other] == cell {
                each(other);
            }
            j = self.next[other];
        }
    }

    /// Every pair that may touch, once.
    pub fn pairs(&self, mut each: impl FnMut(usize, usize)) {
        for (i, (at, own)) in self.at.iter().zip(&self.levels).enumerate() {
            for up in (0..=self.widest - own).filter(|up| self.used & (1 << up) != 0) {
                let level = self.widest - up;
                let [x, y] = Self::cell(*at, level);
                for k in 0..9 {
                    self.within(level, [x + k % 3 - 1, y + k / 3 - 1], |j| {
                        if level != *own || j > i {
                            each(i, j);
                        }
                    });
                }
            }
        }
    }

    /// Those that one at `at`, twice `half` wide, may touch.
    pub fn beside(&self, at: [f32; 2], half: f32, mut each: impl FnMut(usize)) {
        for up in (0..=FINER).filter(|up| self.used & (1 << up) != 0) {
            let level = self.widest - up;
            let far = half + 0.5 * (level as f32).exp2();
            let [low, high] = [-far, far].map(|d| Self::cell(at.map(|v| v + d), level));
            for y in low[1]..=high[1] {
                for x in low[0]..=high[0] {
                    self.within(level, [x, y], &mut each);
                }
            }
        }
    }
}
