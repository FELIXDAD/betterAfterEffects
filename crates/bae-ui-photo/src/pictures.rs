//! The pictures the canvas shows: tiles of a document, put together on other threads
//! ([`bae_photo::compose`]). One is made again when something of it changed, and the one before
//! stays until then. Seen from afar a tile is many of the document's in one.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use crate::canvas::bounds;
use crate::painting::{Painted, Records};
use bae_blocks::{Blocks, OpenBlocks};
use bae_model::{BlockName, PrimPath, Stage};
use bae_photo::compose::{Lack, Plan};
use bae_photo::query::PhotoInfo;
use bae_photo::tiles::SIDE;
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::Point;
use egui::{ColorImage, Rect, TextureHandle, TextureId, TextureOptions, Ui};

/// So many tiles are handed to the graphics card in a frame at most.
const UPLOADS: usize = 24;
/// So many are being made at a time.
const MAKING: usize = 24;
/// Of the smallest pictures a tile has 256 >> 6 pixels a side.
pub const FARTHEST: u32 = 6;

/// A tile of the screen: how far it is seen from, and where it is, counted in its own size.
pub type Key = (u32, [i32; 2]);

struct Tile {
    stamp: u64,
    texture: TextureHandle,
    /// Blocks were not there when it was made. `true`: some of them are by now.
    without: Option<Arc<AtomicBool>>,
    /// The how manieth it was to be made.
    turn: u64,
}

pub struct Made {
    pub photo: PrimPath,
    pub key: Key,
    pub stamp: u64,
    pub turn: u64,
    pub picture: Vec<u8>,
    pub missing: Vec<BlockName>,
}

/// Of the document in front.
pub struct Pictures {
    photo: Option<PrimPath>,
    /// With what is `painted`.
    plan: Option<Arc<Plan>>,
    /// Strokes that are not in the project yet.
    painted: Vec<Painted>,
    /// How far off it was seen last.
    level: u32,
    /// At which revision of the project `plan` is.
    revision: u64,
    tiles: HashMap<Key, Tile>,
    /// What `plan` says of each that was seen. `None`: nothing is there.
    stamps: HashMap<Key, Option<u64>>,
    making: HashSet<Key>,
    turn: u64,
    made: (mpsc::Sender<Made>, mpsc::Receiver<Made>),
}

impl Default for Pictures {
    fn default() -> Self {
        Pictures {
            photo: None,
            plan: None,
            painted: Vec::new(),
            level: 0,
            revision: 0,
            tiles: HashMap::new(),
            stamps: HashMap::new(),
            making: HashSet::new(),
            turn: 0,
            made: mpsc::channel(),
        }
    }
}

impl Pictures {
    /// The document as it is now.
    pub fn look(&mut self, stage: &Stage, info: &PhotoInfo) {
        if self.photo.as_ref() != Some(&info.path) {
            self.photo = Some(info.path.clone());
            self.plan = None;
            self.tiles.clear();
            self.making.clear();
        }
        let revision = stage.revision();
        if self.plan.is_none() || self.revision != revision {
            let plan = Plan::of(stage, &info.path).map(|mut plan| {
                for painted in &self.painted {
                    plan.put(&painted.to, painted.tiles.clone());
                }
                plan
            });
            self.plan = plan.map(Arc::new);
            self.revision = revision;
            self.stamps.clear();
        }
    }

    /// `now`: what is on the layer or the mask `to` before the project has it. `None`: the project
    /// has it.
    pub fn painted(&mut self, to: &PrimPath, now: Option<Painted>) {
        self.painted.retain(|p| p.to != *to);
        match (&mut self.plan, &now) {
            (Some(plan), Some(now)) => {
                Arc::make_mut(plan).put(to, now.tiles.clone());
                // (Those of the distance it is seen from come with their pictures.)
                let level = self.level;
                self.stamps.retain(|key, _| key.0 == level);
            }
            _ => self.plan = None,
        }
        self.painted.extend(now);
    }

    /// The document that is shown, and from how far.
    pub fn seen(&self) -> Option<(PrimPath, Arc<Plan>, u32)> {
        Some((self.photo.clone()?, self.plan.clone()?, self.level))
    }

    /// The color of a pixel of the document; `None`: nothing is there.
    pub fn color_at(&self, blocks: &Blocks, [x, y]: [i32; 2]) -> Option<[f64; 3]> {
        let side = i32::from(SIDE);
        let key = (0, [x.div_euclid(side), y.div_euclid(side)]);
        let records: Vec<&Records> = self.painted.iter().map(|p| &*p.records).collect();
        let (picture, _) = picture(self.plan.as_ref()?, blocks, &records, key);
        let at = (y.rem_euclid(side) * side + x.rem_euclid(side)) as usize * 4;
        let [r, g, b, a] = *picture.get(at..at + 4)?.as_array()?;
        (a > 0).then(|| [r, g, b].map(|v| f64::from(v) / 255.0))
    }

    /// Takes in what was made, and has made what is seen in `area` and is another one now.
    pub fn make(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        info: &PhotoInfo,
        screen: Screen,
        area: Rect,
    ) {
        let blocks = cx.resources.get::<OpenBlocks>().and_then(OpenBlocks::get);
        let made: Vec<Made> = self.made.1.try_iter().take(UPLOADS).collect();
        for made in made {
            self.making.remove(&made.key);
            self.take(ui, blocks.as_ref(), made);
            // (There may be more than are taken now.)
            ui.ctx().request_repaint();
        }
        let (Some(plan), Some(blocks)) = (self.plan.clone(), blocks) else {
            return;
        };
        let level = level(screen.zoom * f64::from(ui.pixels_per_point()));
        self.level = level;
        let records: Vec<Arc<Records>> = self.painted.iter().map(|p| p.records.clone()).collect();
        let seen = seen(info, screen, area, level);
        let there: HashSet<[i32; 2]> = seen.iter().copied().collect();
        self.tiles
            .retain(|key, _| key.0 != level || there.contains(&key.1));
        let mut wanted: Vec<(u64, Key, u64)> = Vec::new();
        for at in &seen {
            let key = (level, *at);
            let known = self.stamps.entry(key);
            let Some(stamp) = *known.or_insert_with(|| stamp(&plan, key)) else {
                self.tiles.remove(&key);
                continue;
            };
            let turn = match self.tiles.get(&key) {
                Some(tile) if tile.is_right(stamp) => continue,
                Some(tile) => tile.turn,
                None => 0,
            };
            if !self.making.contains(&key) {
                wanted.push((turn, key, stamp));
            }
        }
        // Those that waited longest first: while something is dragged the ones in the middle are
        // others again before the ones at the edge were made once.
        wanted.sort_by_key(|(turn, ..)| *turn);
        let room = MAKING.saturating_sub(self.making.len());
        for (_, key, stamp) in wanted.into_iter().take(room) {
            self.making.insert(key);
            self.turn += 1;
            let turn = self.turn;
            let job = (plan.clone(), blocks.clone(), self.made.0.clone());
            let (photo, ctx) = (info.path.clone(), ui.ctx().clone());
            let records = records.clone();
            // (The others are asked for when one of these is done: that paints again.)
            rayon::spawn(move || {
                let (plan, blocks, done) = job;
                let records: Vec<&Records> = records.iter().map(|r| &**r).collect();
                let (picture, missing) = picture(&plan, &blocks, &records, key);
                let _ = done.send(Made {
                    photo,
                    key,
                    stamp,
                    turn,
                    picture,
                    missing,
                });
                ctx.request_repaint();
            });
        }
        // Those of another distance go once all of this one are there.
        let whole = seen.iter().all(|at| {
            let key = (level, *at);
            self.tiles.contains_key(&key) || self.stamps.get(&key) == Some(&None)
        });
        if whole {
            self.tiles.retain(|key, _| key.0 == level);
        }
    }

    /// Tiles that somebody else made of [`Pictures::seen`].
    pub fn put(&mut self, ui: &Ui, blocks: &Blocks, made: Vec<Made>) {
        for mut made in made {
            if made.key.0 != self.level || Some(&made.photo) != self.photo.as_ref() {
                continue;
            }
            // (Asked again: the document may be another one by now.)
            self.stamps.remove(&made.key);
            self.turn += 1;
            made.turn = self.turn;
            self.take(ui, Some(blocks), made);
        }
    }

    fn take(&mut self, ui: &Ui, blocks: Option<&Blocks>, made: Made) {
        if Some(&made.photo) != self.photo.as_ref() {
            return;
        }
        // (One that was begun before a stroke, and the stroke was faster.)
        let wanted = self.stamps.get(&made.key).copied().flatten();
        let there = self.tiles.get(&made.key).map(|tile| tile.stamp);
        if there.is_some() && there == wanted && wanted != Some(made.stamp) {
            return;
        }
        let without = (!made.missing.is_empty()).then(|| {
            let there = Arc::new(AtomicBool::new(false));
            let (ctx, some) = (ui.ctx().clone(), there.clone());
            let ready = move || {
                some.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            };
            if let Some(blocks) = blocks {
                blocks.want(&made.missing, ready);
            }
            there
        });
        let side = usize::from(SIDE);
        let image = ColorImage::from_rgba_unmultiplied([side, side], &made.picture);
        let options = TextureOptions {
            magnification: match made.key.0 {
                0 => egui::TextureFilter::Nearest,
                _ => egui::TextureFilter::Linear,
            },
            ..TextureOptions::LINEAR
        };
        let texture = match self.tiles.remove(&made.key) {
            Some(mut tile) => {
                tile.texture.set(image, options);
                tile.texture
            }
            None => ui.ctx().load_texture("photo", image, options),
        };
        let tile = Tile {
            stamp: made.stamp,
            texture,
            without,
            turn: made.turn,
        };
        self.tiles.insert(made.key, tile);
    }

    /// What is there to be shown, the farther ones first: closer ones cover them.
    pub fn all(&self) -> Vec<(Key, TextureId)> {
        let all = self.tiles.iter();
        let mut all: Vec<_> = all.map(|(key, tile)| (*key, tile.texture.id())).collect();
        all.sort_unstable_by_key(|(key, _)| std::cmp::Reverse(key.0));
        all
    }

    /// Where nothing is, as far as anybody looked.
    pub fn empty(&self) -> impl Iterator<Item = Key> {
        let all = self.stamps.iter();
        all.filter(|(_, stamp)| stamp.is_none())
            .map(|(key, _)| *key)
    }

    /// What of the document is not drawn, or not as it will be.
    pub fn lacks(&self) -> &[Lack] {
        self.plan.as_ref().map_or(&[], |plan| plan.lacks())
    }

    /// Somebody else draws: what was made for that is not needed.
    pub fn rest(&mut self) {
        self.tiles.clear();
    }

    /// Some of what is seen is not on this computer, or cannot be read.
    pub fn waits(&self) -> bool {
        self.tiles.values().any(|tile| tile.without.is_some())
    }

    #[cfg(test)]
    pub fn made_so_far(&self) -> u64 {
        self.turn
    }
}

impl Tile {
    fn is_right(&self, stamp: u64) -> bool {
        let there = |some: &Arc<AtomicBool>| some.load(Ordering::Relaxed);
        self.stamp == stamp && !self.without.as_ref().is_some_and(there)
    }
}

/// How often two pixels become one before it is as small as on the screen. (`scale`: pixels of
/// the screen to one of the document.)
pub fn level(scale: f64) -> u32 {
    let mut level = 0;
    let mut scale = scale;
    while scale <= 0.5 && level < FARTHEST {
        scale *= 2.0;
        level += 1;
    }
    level
}

/// The tiles of the canvas that are in `area`, the ones in the middle first.
pub fn seen(info: &PhotoInfo, screen: Screen, area: Rect, level: u32) -> Vec<[i32; 2]> {
    let corners = [
        area.left_top(),
        area.right_top(),
        area.right_bottom(),
        area.left_bottom(),
    ];
    let corners = corners.map(|p| screen.point_at(p));
    let [x0, y0, x1, y1] = bounds(info);
    let least = |f: fn(&Point) -> f64| corners.iter().map(f).fold(f64::MAX, f64::min);
    let most = |f: fn(&Point) -> f64| corners.iter().map(f).fold(f64::MIN, f64::max);
    let side = f64::from(SIDE) * f64::from(1u32 << level);
    let range = |from: f64, to: f64| ((from / side).floor() as i32)..((to / side).ceil() as i32);
    let across = range(least(|p| p.x).max(x0), most(|p| p.x).min(x1));
    let down = range(least(|p| p.y).max(y0), most(|p| p.y).min(y1));
    let mut all: Vec<[i32; 2]> = down
        .flat_map(|y| across.clone().map(move |x| [x, y]))
        .collect();
    let middle = screen.point_at(area.center());
    let far = |at: &[i32; 2]| {
        let [x, y] = at.map(|v| (f64::from(v) + 0.5) * side);
        ((x - middle.x).powi(2) + (y - middle.y).powi(2)) as i64
    };
    all.sort_by_cached_key(far);
    all
}

/// The tiles of the document that one of the screen has.
fn inside((level, [x, y]): Key) -> impl Iterator<Item = ([i32; 2], [usize; 2])> {
    let n = 1i32 << level;
    (0..n)
        .flat_map(move |j| (0..n).map(move |i| ([x * n + i, y * n + j], [i as usize, j as usize])))
}

pub fn stamp(plan: &Plan, key: Key) -> Option<u64> {
    let all = inside(key).filter_map(|(at, _)| plan.stamp(at));
    all.reduce(|a, b| a.rotate_left(5).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ b)
}

/// The picture of a tile of the screen, straight RGBA. `records`: blocks that are in no store.
pub fn picture(
    plan: &Plan,
    blocks: &Blocks,
    records: &[&Records],
    key: Key,
) -> (Vec<u8>, Vec<BlockName>) {
    let mut missing = Vec::new();
    let mut find = |name: BlockName| {
        let own = records.iter().find_map(|r| r.get(&name).cloned());
        own.or_else(|| blocks.read(name).ok())
    };
    if key.0 == 0 {
        let picture = plan.tile(key.1, &mut find);
        return (picture.rgba, picture.missing);
    }
    let side = usize::from(SIDE);
    let every = 1usize << key.0;
    let small = side / every;
    let mut out = vec![0; side * side * 4];
    for (at, [i, j]) in inside(key) {
        if plan.stamp(at).is_none() {
            continue;
        }
        let picture = plan.tile(at, &mut find);
        missing.extend(picture.missing);
        for y in 0..small {
            for x in 0..small {
                let pixel = mean(&picture.rgba, [x * every, y * every], every);
                let to = ((j * small + y) * side + i * small + x) * 4;
                out[to..to + 4].copy_from_slice(&pixel);
            }
        }
    }
    (out, missing)
}

/// Of a square of pixels: colors count as much as there is of them.
fn mean(rgba: &[u8], from: [usize; 2], every: usize) -> [u8; 4] {
    let side = usize::from(SIDE);
    let mut sum = [0u32; 4];
    // (Of large squares sixteen pixels are enough.)
    let step = (every / 4).max(1);
    let mut count = 0;
    for y in (from[1]..from[1] + every).step_by(step) {
        for x in (from[0]..from[0] + every).step_by(step) {
            let p = &rgba[(y * side + x) * 4..][..4];
            let a = u32::from(p[3]);
            for c in 0..3 {
                sum[c] += u32::from(p[c]) * a;
            }
            sum[3] += a;
            count += 1;
        }
    }
    match sum[3] {
        0 => [0; 4],
        a => {
            let [r, g, b, _] = sum.map(|v| ((v + a / 2) / a) as u8);
            [r, g, b, ((a + count / 2) / count) as u8]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_count_as_much_as_there_is_of_them() {
        let mut rgba = vec![0; usize::from(SIDE) * usize::from(SIDE) * 4];
        rgba[..4].copy_from_slice(&[200, 100, 0, 255]);
        assert_eq!(mean(&rgba, [0, 0], 2), [200, 100, 0, 64]);
        assert_eq!(mean(&rgba, [2, 0], 2), [0; 4]);
    }
}
