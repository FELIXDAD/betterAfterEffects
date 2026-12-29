//! What a tile of the screen takes, one step after the other: for the graphics card, which puts
//! documents together as [`Plan::tile`] does. A picture is on top of a pile; what comes goes on
//! that one.
//!
//! Seen from afar (`level`) a pixel is `2^level` of the document's a side, and each layer's
//! pixels are made smaller before they are put together, not after.

use super::*;

/// How high the pile may be.
pub const PILE: usize = 8;

/// How a picture goes on the one below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub mode: Mode,
    /// Of the eight special modes: less than all of the fill. Else 1.
    pub fill: f32,
    pub opacity: f32,
    /// As much as the mask says, too, which was made just before.
    pub masked: bool,
}

/// Pixels of a layer or a mask, somewhere.
#[derive(Clone, Debug)]
pub struct Part {
    /// Whose they are.
    pub of: PrimPath,
    pub tiles: Arc<Tiles>,
    /// Which tile of them, at this level, from where they begin.
    pub tile: [i32; 2],
    /// Where its corner is in the picture.
    pub corner: [i32; 2],
    /// Of a mask with soft edges.
    pub soft: Option<Soft>,
}

/// What pixels are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Layer,
    Mask(Option<Soft>),
}

#[derive(Clone, Debug)]
pub enum Step {
    /// A new picture on the pile, all of it this color.
    Push([f32; 4]),
    /// The top one once more.
    Again,
    /// Pixels on the top one.
    Pixels(Part, Look),
    /// The top one is there wholly for what is clipped to it, until [`Step::Edge`].
    Whole,
    /// The top one is as much there again as it was.
    Edge,
    /// Nothing of the top one is outside: from and to, in the picture.
    Crop([i32; 2], [i32; 2]),
    /// The top one goes on the one below.
    Pop(Look),
    /// The top one is there instead of the one below, as much as is said.
    Mix(Look),
    /// The mask for what comes next: what there is outside of its parts.
    Mask(f32),
    MaskPart(Part),
    /// It counts this much only.
    MaskEnds(f32),
}

/// Where pixels are that a stroke leaves, which are in no layer yet: tiles at this level.
pub type Inked<'i> = &'i dyn Fn(&PrimPath, [i32; 2]) -> bool;

struct Steps<'s> {
    level: u32,
    /// Its first pixel, at this level.
    at: [i32; 2],
    levels: f32,
    inked: Inked<'s>,
    out: Vec<Step>,
    /// How high the pile is, and how high it was at most.
    pile: usize,
    most: usize,
}

impl Plan {
    /// The steps for a tile of the screen; `at`: its column and row, at this level. `None`: the
    /// graphics card cannot do it as yet, or too much is in each other.
    pub fn steps(&self, at: [i32; 2], level: u32, inked: Inked<'_>) -> Option<Vec<Step>> {
        let mut steps = Steps {
            level,
            at: at.map(|v| v * i32::from(SIDE)),
            levels: self.levels(),
            inked,
            out: Vec::new(),
            pile: 1,
            most: 1,
        };
        self.layers.iter().for_each(|node| steps.node(node));
        (steps.most <= PILE).then_some(steps.out)
    }
}

/// Where something of the document is at this level.
fn nearer(at: i32, level: u32) -> i32 {
    let half = (1 << level) >> 1;
    (at + half) >> level
}

/// The tiles of the document that one at this level is made of, and where each is in it.
pub fn inside(tile: [i32; 2], level: u32) -> impl Iterator<Item = ([i32; 2], [usize; 2])> {
    let n = 1i32 << level;
    let [x, y] = tile;
    (0..n)
        .flat_map(move |j| (0..n).map(move |i| ([x * n + i, y * n + j], [i as usize, j as usize])))
}

/// What a tile of `tiles` at this level is made of: the same for the same pixels. `None`: nothing
/// is there.
pub fn key(tiles: &Tiles, kind: Kind, tile: [i32; 2], level: u32) -> Option<u64> {
    let mut hasher = rustc_hash::FxHasher::default();
    if let Kind::Mask(Some(soft)) = kind {
        soft.hash(&mut hasher);
        let near = around(tile, soft.seen(level).ring());
        let near = near.map(|at| key(tiles, Kind::Mask(None), at, level));
        let mut some = false;
        near.for_each(|key| {
            some |= key.is_some();
            key.hash(&mut hasher);
        });
        return some.then(|| hasher.finish());
    }
    let mut some = false;
    for (at, place) in inside(tile, level) {
        for part in tiles.stack(at) {
            place.hash(&mut hasher);
            match part.content {
                Content::Block(name) => {
                    some = true;
                    name.hash(&mut hasher);
                }
                Content::Nothing => 1u8.hash(&mut hasher),
                Content::Beneath => 2u8.hash(&mut hasher),
            }
        }
    }
    (level, tiles.format().bytes, tiles.format().channels).hash(&mut hasher);
    some.then(|| hasher.finish())
}

impl Steps<'_> {
    fn push(&mut self, step: Step) {
        self.pile += 1;
        self.most = self.most.max(self.pile);
        self.out.push(step);
    }

    fn pop(&mut self, step: Step) {
        self.pile -= 1;
        self.out.push(step);
    }

    /// The parts of `placed` that are in the picture and have something in them.
    fn parts(&self, placed: &Placed) -> Vec<Part> {
        let at = placed.at.map(|v| nearer(v, self.level));
        let ring = placed.soft.map_or(0, |soft| soft.seen(self.level).ring());
        let there = |tile: &[i32; 2]| {
            let all = around(*tile, ring).flat_map(|tile| inside(tile, self.level));
            let mut all = all.flat_map(|(at, _)| placed.tiles.stack(at));
            all.any(|part| matches!(part.content, Content::Block(_)))
                || (self.inked)(&placed.of, *tile)
        };
        let parts = parts(at, self.at).filter(|(tile, _)| there(tile));
        parts
            .map(|(tile, corner)| Part {
                of: placed.of.clone(),
                tiles: placed.tiles.clone(),
                soft: placed.soft,
                tile,
                corner,
            })
            .collect()
    }

    /// `true`: there is one.
    fn mask(&mut self, mask: Option<&Mask>) -> bool {
        let Some(mask) = mask else { return false };
        self.out.push(Step::Mask(mask.outside));
        if let Some(placed) = &mask.pixels {
            let parts = self.parts(placed);
            self.out.extend(parts.into_iter().map(Step::MaskPart));
        }
        if mask.density < 1.0 {
            self.out.push(Step::MaskEnds(mask.density));
        }
        true
    }

    fn node(&mut self, node: &Node) {
        // (What has nothing in this tile takes nothing.)
        if !self.is_there(node) {
            return;
        }
        let opacity = node.opacity;
        if let (What::Group(layers), Mode::PassThrough) = (&node.what, node.mode)
            && node.clipped.is_empty()
        {
            if node.mask.is_none() && opacity >= 1.0 {
                return layers.iter().for_each(|n| self.node(n));
            }
            self.push(Step::Again);
            layers.iter().for_each(|n| self.node(n));
            let look = Look {
                mode: Mode::Normal,
                fill: 1.0,
                opacity,
                masked: self.mask(node.mask.as_ref()),
            };
            return self.pop(Step::Mix(look));
        }
        let mode = match node.mode {
            Mode::PassThrough => Mode::Normal,
            mode => mode,
        };
        let (fill, opacity) = match mode.is_special(self.levels) {
            true => (node.fill, opacity),
            false => (1.0, opacity * node.fill),
        };
        let look = |masked| Look {
            mode,
            fill,
            opacity,
            masked,
        };
        let as_it_is = Look {
            mode: Mode::Normal,
            fill: 1.0,
            opacity: 1.0,
            masked: false,
        };
        match &node.what {
            What::Pixels(placed) => {
                let parts = self.parts(placed);
                if node.clipped.is_empty() {
                    let look = look(self.mask(node.mask.as_ref()));
                    let steps = parts.into_iter().map(|part| Step::Pixels(part, look));
                    return self.out.extend(steps);
                }
                self.push(Step::Push([0.0; 4]));
                let steps = parts.into_iter().map(|part| Step::Pixels(part, as_it_is));
                self.out.extend(steps);
            }
            What::Group(layers) => {
                self.push(Step::Push([0.0; 4]));
                layers.iter().for_each(|n| self.node(n));
            }
            What::Board {
                at,
                size,
                ground,
                layers,
            } => {
                self.push(Step::Push(ground.unwrap_or_default()));
                layers.iter().for_each(|n| self.node(n));
                let side = |i: usize, v: i32| nearer(v, self.level) - self.at[i];
                let from = [0, 1].map(|i| side(i, at[i]));
                let to = [0, 1].map(|i| side(i, at[i].saturating_add(size[i] as i32)));
                self.out.push(Step::Crop(from, to));
            }
        }
        for clipped in &node.clipped {
            self.out.push(Step::Whole);
            self.node(clipped);
            self.out.push(Step::Edge);
        }
        let look = look(self.mask(node.mask.as_ref()));
        self.pop(Step::Pop(look));
    }

    fn is_there(&self, node: &Node) -> bool {
        match &node.what {
            What::Pixels(placed) => !self.parts(placed).is_empty(),
            What::Group(layers) => layers.iter().any(|n| self.is_there(n)),
            What::Board {
                at,
                size,
                ground,
                layers,
            } => {
                let side = i64::from(SIDE) << self.level;
                let inside = |i: usize| {
                    let from = (i64::from(self.at[i]) << self.level) - i64::from(at[i]);
                    from < i64::from(size[i]) && from + side > 0
                };
                inside(0)
                    && inside(1)
                    && (ground.is_some() || layers.iter().any(|n| self.is_there(n)))
            }
        }
    }
}

/// How a channel is written for the graphics card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Byte,
    Word,
    /// Half a float.
    Half,
}

/// A tile of the pixels of a layer or a mask for the graphics card: straight RGBA, a mask's in
/// the first.
pub fn load(
    tiles: &Tiles,
    mode: ColorMode,
    kind: Kind,
    tile: [i32; 2],
    level: u32,
    channel: Channel,
    blocks: &mut dyn Source,
) -> (Vec<u8>, Vec<BlockName>) {
    if let Kind::Mask(Some(soft)) = kind {
        let edge = soft.seen(level);
        let mut missing = Vec::new();
        let made = soft.tile(&edge, tile, |at| {
            key(tiles, Kind::Mask(None), at, level)?;
            let hard = Kind::Mask(None);
            let (bytes, lacks) = load(tiles, mode, hard, at, level, Channel::Half, blocks);
            missing.extend(lacks);
            let half = |at: &[u8]| f32::from(half::f16::from_le_bytes([at[0], at[1]]));
            // (Where a part of it is nothing there is some of what is outside.)
            let one = |p: &[u8; 8]| {
                let there = half(&p[6..8]);
                half(&p[..2]) * there + soft.ground * (1.0 - there)
            };
            Some(bytes.as_chunks::<8>().0.iter().map(one).collect())
        });
        missing.sort_unstable();
        missing.dedup();
        let out = made.into_iter().map(|v| [v, 0.0, 0.0, 1.0]);
        return (written(out, channel), missing);
    }
    let is_mask = matches!(kind, Kind::Mask(_));
    let format = tiles.format();
    let bytes = usize::from(format.bytes);
    let size = usize::from(format.channels) * bytes;
    let mut lacks = Lacks::default();
    let mut out: Vec<[f32; 4]> = Vec::new();
    let every = 1usize << level;
    let small = SIDE_ / every;
    let one = |pixel: &[u8]| -> Pixel {
        match is_mask {
            true => [self::level(pixel), 0.0, 0.0, 1.0],
            false => color(pixel, mode, bytes),
        }
    };
    if level == 0 {
        let laid = laid(tiles, tile, !is_mask, blocks, &mut lacks);
        // (As it is stored: nothing is lost on the way.)
        if let Some(laid) = &laid
            && !is_mask
            && mode == ColorMode::Rgb
            && matches!((bytes, channel), (1, Channel::Byte) | (2, Channel::Word))
        {
            return (laid.to_vec(), lacks.missing);
        }
        out = match &laid {
            Some(laid) => laid.chunks_exact(size).map(one).collect(),
            None => vec![[0.0; 4]; PIXELS],
        };
    } else {
        out.resize(PIXELS, [0.0; 4]);
        // (Of large squares sixteen pixels are enough.)
        let step = (every / 4).max(1);
        let count = (every / step).pow(2) as f32;
        let mut less = |at: [i32; 2]| -> Option<Vec<Pixel>> {
            let laid = laid(tiles, at, !is_mask, blocks, &mut lacks)?;
            let of = |i: usize| {
                let [x, y] = [i % small, i / small];
                let mut sum = [0.0f32; 4];
                for row in (0..every).step_by(step) {
                    for column in (0..every).step_by(step) {
                        let p = (y * every + row) * SIDE_ + x * every + column;
                        let pixel = one(&laid[p * size..(p + 1) * size]);
                        (0..4).for_each(|c| sum[c] += pixel[c]);
                    }
                }
                sum.map(|v| v / count)
            };
            Some((0..small * small).map(of).collect())
        };
        let mut put = |[i, j]: [usize; 2], less: &mut dyn Iterator<Item = Pixel>| {
            for y in 0..small {
                let to = (j * small + y) * SIDE_ + i * small;
                out[to..to + small]
                    .iter_mut()
                    .zip(&mut *less)
                    .for_each(|(to, p)| *to = p);
            }
        };
        // From afar a tile is of very many: each that has been made small is known so.
        let key = |at: [i32; 2]| match tiles.stack(at) {
            [one] if level >= smalls::FROM => match one.content {
                Content::Block(name) => Some((name, level, mode, is_mask)),
                _ => None,
            },
            _ => None,
        };
        let known = smalls::known(inside(tile, level).map(|(at, _)| key(at)));
        let mut new = Vec::new();
        for ((at, to), known) in inside(tile, level).zip(known) {
            if let Some(known) = known {
                put(to, &mut known.iter().map(|p| p.map(f32::from)));
                continue;
            }
            let Some(less) = less(at) else {
                continue;
            };
            put(to, &mut less.iter().copied());
            if let Some(key) = key(at) {
                let half = less.iter().map(|p| p.map(half::f16::from_f32));
                new.push((key, half.collect()));
            }
        }
        smalls::keep(new);
    }
    let straight = |p: Pixel| match p[3] > 0.0 {
        true => [p[0] / p[3], p[1] / p[3], p[2] / p[3], p[3]],
        false => [0.0; 4],
    };
    let bytes = written(out.into_iter().map(straight), channel);
    (bytes, lacks.missing)
}

/// How much of a tile of a layer, whose pixels begin at `at`, is selected: in the first channel.
pub fn load_selected(
    selection: &crate::select::Selection,
    at: [i32; 2],
    tile: [i32; 2],
    level: u32,
    channel: Channel,
) -> Vec<u8> {
    let every = 1usize << level;
    let small = SIDE_ / every;
    let mut out = vec![[0.0, 0.0, 0.0, 1.0]; PIXELS];
    for (tile, [i, j]) in inside(tile, level) {
        if selection.is_whole(tile, at) {
            for y in 0..small {
                let to = (j * small + y) * SIDE_ + i * small;
                out[to..to + small].iter_mut().for_each(|p| p[0] = 1.0);
            }
            continue;
        }
        let Some(ink) = selection.ink(tile, at) else {
            continue;
        };
        for y in 0..small {
            for x in 0..small {
                let row = |row: usize| {
                    let from = (y * every + row) * SIDE_ + x * every;
                    ink[from..from + every]
                        .iter()
                        .map(|v| f32::from(*v))
                        .sum::<f32>()
                };
                let sum: f32 = (0..every).map(row).sum();
                let to = (j * small + y) * SIDE_ + i * small + x;
                out[to][0] = sum / ((every * every) as f32 * 65535.0);
            }
        }
    }
    written(out.into_iter(), channel)
}

fn written(out: impl Iterator<Item = Pixel>, channel: Channel) -> Vec<u8> {
    let one = |v: f32| v.clamp(0.0, 1.0);
    match channel {
        Channel::Byte => out
            .flat_map(|p| p.map(|v| (one(v) * 255.0 + 0.5) as u8))
            .collect(),
        Channel::Word => out
            .flat_map(|p| p.map(|v| ((one(v) * 65535.0 + 0.5) as u16).to_le_bytes()))
            .flatten()
            .collect(),
        Channel::Half => out
            .flat_map(|p| p.map(|v| half::f16::from_f32(v).to_le_bytes()))
            .flatten()
            .collect(),
    }
}

/// Blocks made small, as they are seen from afar, where one tile of the screen is of hundreds or
/// thousands: after a stroke only those it changed are read again.
mod smalls {
    use super::*;
    use half::f16;
    use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

    /// At this level there are 256 in a tile of the screen; one takes 2 KB, and less farther away.
    pub const FROM: u32 = 4;
    /// Bytes.
    const MOST: usize = 32 << 20;

    pub type Key = (BlockName, u32, ColorMode, bool);
    pub type Small = Arc<[[f16; 4]]>;

    #[derive(Default)]
    struct Smalls {
        all: rustc_hash::FxHashMap<Key, (Small, u64)>,
        bytes: usize,
        /// How often it was asked: those that were not for the longest time go first.
        asked: u64,
    }

    impl Smalls {
        fn known(&mut self, key: Key) -> Option<Small> {
            let (small, asked) = self.all.get_mut(&key)?;
            *asked = self.asked;
            Some(small.clone())
        }

        fn keep(&mut self, new: Vec<(Key, Small)>) {
            for (key, small) in new {
                self.bytes += size(&small);
                if let Some((was, _)) = self.all.insert(key, (small, self.asked)) {
                    self.bytes -= size(&was);
                }
            }
            if self.bytes > MOST {
                let mut ages: Vec<u64> = self.all.values().map(|(_, asked)| *asked).collect();
                let middle = ages.len() / 2;
                let middle = *ages.select_nth_unstable(middle).1;
                self.all.retain(|_, (_, asked)| *asked > middle);
                self.bytes = self.all.values().map(|(small, _)| size(small)).sum();
            }
        }
    }

    fn size(small: &Small) -> usize {
        // (With what it takes to find it.)
        small.len() * size_of::<[f16; 4]>() + 64
    }

    fn all() -> MutexGuard<'static, Smalls> {
        static ALL: LazyLock<Mutex<Smalls>> = LazyLock::new(Mutex::default);
        ALL.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn known(keys: impl Iterator<Item = Option<Key>>) -> Vec<Option<Small>> {
        let mut all = all();
        all.asked += 1;
        keys.map(|key| all.known(key?)).collect()
    }

    pub fn keep(new: Vec<(Key, Small)>) {
        if !new.is_empty() {
            all().keep(new);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn those_nobody_asks_for_go_first_and_it_stays_small() {
            let name = |n: u32| format!("{n:032x}").parse::<BlockName>().unwrap();
            let key = |n: u32| (name(n), FROM, ColorMode::Rgb, false);
            let small = || Small::from(vec![[f16::ONE; 4]; 256]);
            let count = (MOST / size(&small())) as u32;
            let mut all = Smalls::default();
            all.keep((0..count).map(|n| (key(n), small())).collect());
            all.asked += 1;
            assert!(all.known(key(7)).is_some());
            all.keep((count..count + 9).map(|n| (key(n), small())).collect());
            let there = [7, 8, count + 3].map(|n| all.known(key(n)).is_some());
            assert_eq!(there, [true, false, true]);
            assert_eq!(all.bytes, 10 * size(&small()));
        }
    }
}
