//! A document as it is seen: its layers one on the other, a tile at a time.
//!
//! [`Plan::of`] takes what the project says at one moment; the pictures are made from that on any
//! thread. Pixels, groups, clipping, masks, opacity, fill and all blending modes. What is not
//! drawn yet is said ([`Plan::lacks`]).

use std::hash::{Hash as _, Hasher as _};
use std::sync::Arc;

use bae_blocks::Record;
use bae_model::document::Take;
use bae_model::psd::PixelMask;
use bae_model::tiles::Content;
use bae_model::{BlockName, PrimPath, Stage, TileFormat, Tiles, Value};

use crate::STYLES;
use crate::blend::{self, Mode};
use crate::query::{self, ColorMode, Layer, LayerKind, PhotoInfo};
use crate::soft::{Edge, Piece};
use crate::stack::{self, Stroke};
use crate::tiles::{self, SIDE};

pub mod steps;

const SIDE_: usize = SIDE as usize;
const PIXELS: usize = SIDE_ * SIDE_;

/// Red, green, blue, times how much is there, and that.
type Pixel = [f32; 4];

/// Something that is not drawn as Photoshop does.
#[derive(Clone, Debug, PartialEq)]
pub struct Lack {
    /// The layer, or the document.
    pub of: PrimPath,
    pub what: Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Missing {
    /// The whole layer: a text, a shape.
    Layer(LayerKind),
    /// Drop Shadow, Stroke and so on, and what goes with them (Blend Interior Effects as Group).
    Styles,
    SmartFilters,
    VectorMask,
    Knockout,
    BlendIf,
    /// The channels that the layer leaves as they are.
    Channels,
    /// Blend Clipped Layers as Group is off.
    ClippedAlone,
    /// What is outside a frame is seen, too.
    FrameEdge,
    /// CMYK and Lab: put together in RGB, not ink by ink. The colors are others.
    ColorMode(ColorMode),
    /// 32 bits: linear colors, shown as if they were the screen's.
    Linear,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub info: PhotoInfo,
    /// The lowest first.
    layers: Vec<Node>,
    lacks: Vec<Lack>,
}

#[derive(Clone, Debug)]
struct Node {
    what: What,
    mode: Mode,
    opacity: f32,
    fill: f32,
    mask: Option<Mask>,
    /// What is clipped to it, the lowest first.
    clipped: Vec<Node>,
}

#[derive(Clone, Debug)]
enum What {
    Pixels(Placed),
    Group(Vec<Node>),
    /// An artboard: what is outside is not seen.
    Board {
        at: [i32; 2],
        size: [u32; 2],
        ground: Option<Pixel>,
        layers: Vec<Node>,
    },
}

#[derive(Clone, Debug)]
struct Placed {
    /// The layer or the mask whose they are.
    of: PrimPath,
    tiles: Arc<Tiles>,
    at: [i32; 2],
    soft: Option<Soft>,
}

/// How soft the edges of a mask are, and what it is where it has no pixels: there is some of that
/// in its edges, and in tiles beside its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Soft {
    /// Pixels.
    pub by: f32,
    /// 0–1.
    pub ground: f32,
}

impl Soft {
    /// Of pixels that stand for `2^level` each way.
    fn seen(self, level: u32) -> Edge {
        Edge::new(f64::from(self.by) / f64::from(1u32 << level))
    }

    fn hash(self, to: &mut rustc_hash::FxHasher) {
        (self.by.to_bits(), self.ground.to_bits()).hash(to);
    }

    /// The tile at `at` by `edge`, 0–1. `of`: a tile as it is stored; none: nothing is there.
    fn tile(
        self,
        edge: &Edge,
        at: [i32; 2],
        mut of: impl FnMut([i32; 2]) -> Option<Vec<f32>>,
    ) -> Vec<f32> {
        let near = around(at, edge.ring()).filter_map(|at| Some((at, edge.means(&of(at)?))));
        let near: rustc_hash::FxHashMap<[i32; 2], Vec<f32>> = near.collect();
        let grid = edge.grid(at, self.ground, |at| Some(Piece::Some(near.get(&at)?)));
        edge.pixels(&grid, |v| v)
    }
}

/// A tile and those around it.
fn around([x, y]: [i32; 2], ring: i32) -> impl Iterator<Item = [i32; 2]> {
    (y - ring..=y + ring).flat_map(move |y| (x - ring..=x + ring).map(move |x| [x, y]))
}

#[derive(Clone, Debug)]
struct Mask {
    pixels: Option<Placed>,
    /// Where it has no pixels, 0–1.
    outside: f32,
    density: f32,
    /// It hides what it shows. (No document says that: who shows a layer does.)
    inverted: bool,
}

/// Gives blocks that are there now; those that are not are looked for by whoever has them.
pub trait Source {
    fn block(&mut self, name: BlockName) -> Option<Arc<Record>>;
}

impl<F: FnMut(BlockName) -> Option<Arc<Record>>> Source for F {
    fn block(&mut self, name: BlockName) -> Option<Arc<Record>> {
        self(name)
    }
}

/// A tile of the picture.
#[derive(Clone, Debug)]
pub struct Picture {
    /// Row by row, straight, 8 bits: red, green, blue, how much is there.
    pub rgba: Vec<u8>,
    /// Blocks that were not there: it is without them, or with strokes that lie on the wrong
    /// thing. It is right once they come.
    pub missing: Vec<BlockName>,
    /// Blocks that are there and do not fit the layer: it is without them for good.
    pub unfit: Vec<BlockName>,
}

/// [`Picture`] before it was rounded.
#[derive(Clone, Debug)]
pub struct Floats {
    /// Row by row: red, green, blue, times how much is there, and that.
    pub pixels: Vec<[f32; 4]>,
    pub missing: Vec<BlockName>,
    pub unfit: Vec<BlockName>,
}

impl Plan {
    pub fn of(stage: &Stage, photo: &PrimPath) -> Option<Self> {
        let info = query::photo_info(stage, photo)?;
        let mut lacks = Vec::new();
        let mut of_all = |what| {
            let of = photo.clone();
            lacks.push(Lack { of, what });
        };
        if matches!(info.mode, ColorMode::Cmyk | ColorMode::Lab) {
            of_all(Missing::ColorMode(info.mode));
        }
        if info.depth == 32 {
            of_all(Missing::Linear);
        }
        let layers = nodes(stage, &info, query::layers(stage, photo), &mut lacks);
        Some(Plan {
            info,
            layers,
            lacks,
        })
    }

    /// Of `photo` only `layer`, on nothing, also if it is hidden; without what is clipped to it.
    /// ([`Take::Content`]: its opacity is left out, too.) What cannot be drawn is said, and nothing
    /// is there.
    /// `mask`: instead of what the document says of it.
    pub fn of_layer(
        stage: &Stage,
        photo: &PrimPath,
        layer: &PrimPath,
        take: Take,
        mask: PixelMask,
    ) -> Option<Self> {
        let info = query::photo_info(stage, photo)?;
        let mut lacks = Vec::new();
        let layer = Layer {
            visible: true,
            ..query::layer(stage, layer)?
        };
        let own_mask = layer.mask.clone();
        let mut node = node(stage, &info, layer, &mut lacks).map(|node| match take {
            Take::Look => Node {
                mode: Mode::Normal,
                ..node
            },
            Take::Content => Node {
                mode: Mode::Normal,
                opacity: 1.0,
                fill: 1.0,
                ..node
            },
        });
        if let Some(node) = &mut node {
            match mask {
                PixelMask::AsSaved => {}
                PixelMask::Disabled => node.mask = None,
                PixelMask::Channel { inverted, density }
                | PixelMask::Group {
                    inverted, density, ..
                } => {
                    node.mask = own_mask.and_then(|path| {
                        Some(Mask {
                            density: f32::from(density) / 65535.0,
                            inverted,
                            ..pixels_of_mask(stage, &path, info.depth)?
                        })
                    });
                }
            }
        }
        Some(Plan {
            info,
            layers: node.into_iter().collect(),
            lacks,
        })
    }

    /// Nothing is outside of this, from and to, as the layers count. `None`: nothing is there.
    pub fn bounds(&self) -> Option<[[i32; 2]; 2]> {
        self.layers.iter().filter_map(Node::bounds).reduce(both)
    }

    /// The same with other pixels on the layer, or the mask, `of`: a stroke that is not over yet.
    /// `false`: it is not to be seen.
    pub fn put(&mut self, of: &PrimPath, tiles: Arc<Tiles>) -> bool {
        self.layers.iter_mut().any(|n| n.put(of, &tiles))
    }

    /// The values of a channel less one; 0: as many as one likes ([`blend::blend`]).
    pub fn levels(&self) -> f32 {
        match self.info.depth {
            32 => 0.0,
            16 => 65535.0,
            _ => 255.0,
        }
    }

    pub fn lacks(&self) -> &[Lack] {
        &self.lacks
    }

    /// Whether anything is in this tile, and a number that is another one when something of it
    /// changes: only layers with something there count. (The same for as long as the program
    /// runs.)
    pub fn stamp(&self, at: [i32; 2]) -> Option<u64> {
        self.stamp_from(at.map(|v| v * i32::from(SIDE)))
    }

    /// The same of the picture whose corner is at this pixel of the document.
    pub fn stamp_from(&self, corner: [i32; 2]) -> Option<u64> {
        let mut hasher = rustc_hash::FxHasher::default();
        stamps(&self.layers, corner, &mut hasher).then(|| hasher.finish())
    }

    /// The tile whose first pixel is `at` × 256, as the layers count.
    pub fn tile(&self, at: [i32; 2], blocks: &mut dyn Source) -> Picture {
        self.tile_from(at.map(|v| v * i32::from(SIDE)), blocks)
    }

    /// The picture whose corner is at this pixel of the document.
    pub fn tile_from(&self, corner: [i32; 2], blocks: &mut dyn Source) -> Picture {
        let Floats {
            pixels,
            missing,
            unfit,
        } = self.floats_from(corner, blocks);
        let mut rgba = Vec::with_capacity(PIXELS * 4);
        for [r, g, b, a] in pixels {
            let by = if a > 0.0 { 255.0 / a } else { 0.0 };
            // (Rounds, and what is out of range is at its end.)
            rgba.extend([r * by, g * by, b * by, a * 255.0].map(|v| (v + 0.5) as u8));
        }
        Picture {
            rgba,
            missing,
            unfit,
        }
    }

    /// The same as exactly as it was put together.
    pub fn floats_from(&self, corner: [i32; 2], blocks: &mut dyn Source) -> Floats {
        let mut draw = Draw {
            at: corner,
            blocks,
            lacks: Lacks::default(),
            info: &self.info,
            levels: self.levels(),
        };
        let mut pixels = vec![[0.0; 4]; PIXELS];
        self.layers.iter().for_each(|n| draw.node(n, &mut pixels));
        Floats {
            pixels,
            missing: draw.lacks.missing,
            unfit: draw.lacks.unfit,
        }
    }
}

/// `format`: of its pixels while it has none.
fn placed(stage: &Stage, path: &PrimPath, format: TileFormat) -> Option<Placed> {
    let view = stage.prim(path)?;
    let tiles = match view.value("pixels") {
        Some(Value::Tiles(tiles)) => tiles.clone(),
        _ => Arc::new(Tiles::new(format)),
    };
    let at = match view.value("position") {
        Some(Value::Vec2(v)) if v.iter().all(|v| v.is_finite()) => v.map(|v| v.round() as i32),
        _ => [0; 2],
    };
    let of = path.clone();
    Some(Placed {
        of,
        tiles,
        at,
        soft: None,
    })
}

fn mask(stage: &Stage, path: &PrimPath, depth: u8) -> Option<Mask> {
    let off = stage.prim(path)?.value("enabled") == Some(&Value::Bool(false));
    (!off).then(|| pixels_of_mask(stage, path, depth)).flatten()
}

/// Also of one that is off.
fn pixels_of_mask(stage: &Stage, path: &PrimPath, depth: u8) -> Option<Mask> {
    let view = stage.prim(path)?;
    let is = |attr: &str| view.value(attr) != Some(&Value::Bool(false));
    let density = match view.value("density") {
        Some(Value::Float(v)) => (*v as f32 / 100.0).clamp(0.0, 1.0),
        _ => 1.0,
    };
    let by = match view.value("feather") {
        Some(Value::Float(v)) if v.is_finite() => (*v as f32).min(1000.0),
        _ => 0.0,
    };
    let outside = if is("outside") { 1.0 } else { 0.0 };
    Some(Mask {
        pixels: placed(stage, path, tiles::mask_format(depth)).map(|pixels| Placed {
            soft: (by > 0.0).then_some(Soft {
                by,
                ground: outside,
            }),
            ..pixels
        }),
        outside,
        density,
        inverted: false,
    })
}

/// `layers`: the topmost first.
fn nodes(stage: &Stage, info: &PhotoInfo, layers: Vec<Layer>, lacks: &mut Vec<Lack>) -> Vec<Node> {
    let mut out: Vec<(PrimPath, Option<Node>)> = Vec::new();
    for layer in layers.into_iter().rev() {
        let path = layer.path.clone();
        let clipped = layer.clipped.clone();
        // (Hidden: what is clipped to it is not seen either.)
        let node = layer
            .visible
            .then(|| node(stage, info, layer, lacks))
            .flatten();
        match clipped {
            Some(base) => {
                let base = out.iter_mut().rev().find(|(path, _)| *path == base);
                if let (Some((_, Some(base))), Some(node)) = (base, node) {
                    base.clipped.push(node);
                }
            }
            None => out.push((path, node)),
        }
    }
    out.into_iter().filter_map(|(_, node)| node).collect()
}

/// Whether it has a style that is on.
fn has_styles(stage: &Stage, layer: &PrimPath) -> bool {
    let styles = layer.child(STYLES).map(|f| stage.children(&f));
    let on = |style: &PrimPath| {
        let view = stage.prim(style);
        view.is_some_and(|v| v.value("enabled") != Some(&Value::Bool(false)))
    };
    styles.is_ok_and(|all| all.iter().any(on))
}

/// What of a layer is not drawn, beside its kind.
fn lacking(stage: &Stage, layer: &Layer, lacks: &mut Vec<Lack>) {
    let Some(view) = stage.prim(&layer.path) else {
        return;
    };
    let says = |attr: &str| match view.value(attr) {
        Some(Value::FloatList(v)) => !v.is_empty(),
        v => v
            .and_then(Value::as_str)
            .is_some_and(|s| !matches!(s, "" | "none")),
    };
    let alone = view.value("blend:clipped") == Some(&Value::Bool(false));
    let on = |part: &Option<PrimPath>| {
        let view = part.as_ref().and_then(|p| stage.prim(p));
        view.filter(|v| v.value("enabled") != Some(&Value::Bool(false)))
    };
    for (what, there) in [
        (Missing::Styles, has_styles(stage, &layer.path)),
        (Missing::SmartFilters, !layer.filters.is_empty()),
        (Missing::VectorMask, on(&layer.vector_mask).is_some()),
        (Missing::Knockout, says("knockout")),
        (Missing::BlendIf, says("blend:if")),
        (Missing::Channels, says("blend:channels")),
        (Missing::ClippedAlone, alone),
        (Missing::FrameEdge, layer.kind == LayerKind::Frame),
    ] {
        if there {
            let of = layer.path.clone();
            lacks.push(Lack { of, what });
        }
    }
}

fn node(stage: &Stage, info: &PhotoInfo, layer: Layer, lacks: &mut Vec<Lack>) -> Option<Node> {
    lacking(stage, &layer, lacks);
    let mode = Mode::parse(&layer.blend).unwrap_or_default();
    let what = match layer.kind {
        // (A text, a shape, a smart object: as whoever wrote the file saw it, as long as nothing
        // here can draw it anew.)
        LayerKind::Text | LayerKind::Shape | LayerKind::Smart | LayerKind::Fill
            if query::has_pixels(stage, &layer.path) =>
        {
            let format = tiles::format(info.mode, info.depth);
            What::Pixels(placed(stage, &layer.path, format)?)
        }
        LayerKind::Pixels => {
            let format = tiles::format(info.mode, info.depth);
            What::Pixels(placed(stage, &layer.path, format)?)
        }
        LayerKind::Group | LayerKind::Frame => {
            What::Group(nodes(stage, info, query::layers(stage, &layer.path), lacks))
        }
        LayerKind::Artboard => {
            let shown = query::shown(stage, &layer.path)?;
            let view = stage.prim(&layer.path)?;
            let ground = view.value("board:background").and_then(Value::as_str);
            What::Board {
                at: shown.origin,
                size: shown.size,
                ground: match ground.unwrap_or("white") {
                    "white" => Some([1.0; 4]),
                    "black" => Some([0.0, 0.0, 0.0, 1.0]),
                    "color" => match view.value("board:color") {
                        Some(Value::Color(c)) => Some(c.map(|v| v as f32)),
                        _ => Some([1.0; 4]),
                    },
                    _ => None,
                },
                layers: nodes(stage, info, query::layers(stage, &layer.path), lacks),
            }
        }
        kind => {
            lacks.push(Lack {
                of: layer.path,
                what: Missing::Layer(kind),
            });
            return None;
        }
    };
    Some(Node {
        what,
        mode,
        opacity: layer.opacity as f32,
        fill: layer.fill_opacity as f32,
        mask: layer.mask.and_then(|path| mask(stage, &path, info.depth)),
        clipped: Vec::new(),
    })
}

/// The tiles of what begins at `at` that are in the picture's tile that begins at `from`, and
/// where.
fn parts(at: [i32; 2], from: [i32; 2]) -> impl Iterator<Item = ([i32; 2], [i32; 2])> {
    let side = i32::from(SIDE);
    let first = [0, 1].map(|i| (from[i] - at[i]).div_euclid(side));
    let more = [0, 1].map(|i| i32::from((from[i] - at[i]).rem_euclid(side) != 0));
    (0..=more[1]).flat_map(move |y| {
        (0..=more[0]).map(move |x| {
            let tile = [first[0] + x, first[1] + y];
            let corner = [0, 1].map(|i| tile[i] * side + at[i] - from[i]);
            (tile, corner)
        })
    })
}

impl Placed {
    /// Whether anything is there.
    fn stamp(&self, from: [i32; 2], to: &mut rustc_hash::FxHasher) -> bool {
        let mut some = false;
        let ring = self.soft.map_or(0, |soft| {
            soft.hash(to);
            soft.seen(0).ring()
        });
        let all = parts(self.at, from).flat_map(|(tile, corner)| {
            let side = i32::from(SIDE);
            let away = move |at: [i32; 2]| [0, 1].map(|i| corner[i] + (at[i] - tile[i]) * side);
            around(tile, ring).map(move |at| (at, away(at)))
        });
        for (tile, corner) in all {
            for part in self.tiles.stack(tile) {
                (tile, corner).hash(to);
                match part.content {
                    Content::Block(name) => {
                        some = true;
                        name.hash(to);
                    }
                    Content::Nothing => 1u8.hash(to),
                    Content::Beneath => 2u8.hash(to),
                }
            }
        }
        some
    }
}

/// Whether any of `nodes` has something in the picture that begins at `from`; of each that has,
/// its stamp.
fn stamps(nodes: &[Node], from: [i32; 2], to: &mut rustc_hash::FxHasher) -> bool {
    let mut some = false;
    for stamp in nodes.iter().filter_map(|n| n.stamp(from)) {
        stamp.hash(to);
        some = true;
    }
    some
}

/// What holds both.
fn both([a, b]: [[i32; 2]; 2], [c, d]: [[i32; 2]; 2]) -> [[i32; 2]; 2] {
    let of = |f: fn(i32, i32) -> i32, a: [i32; 2], b: [i32; 2]| [f(a[0], b[0]), f(a[1], b[1])];
    [of(i32::min, a, c), of(i32::max, b, d)]
}

impl Node {
    /// Nothing of it is outside.
    fn bounds(&self) -> Option<[[i32; 2]; 2]> {
        let side = i32::from(SIDE);
        match &self.what {
            What::Pixels(placed) => {
                let tiles = placed.tiles.places().filter_map(|t| t.first());
                let of = tiles.map(|t| {
                    let from = [0, 1].map(|i| t.at[i] * side + placed.at[i]);
                    [from, from.map(|v| v + side)]
                });
                of.reduce(both)
            }
            What::Group(layers) => layers.iter().filter_map(Node::bounds).reduce(both),
            What::Board { at, size, .. } => {
                Some([*at, [0, 1].map(|i| at[i].saturating_add_unsigned(size[i]))])
            }
        }
    }

    fn put(&mut self, of: &PrimPath, tiles: &Arc<Tiles>) -> bool {
        let mask = self.mask.as_mut().and_then(|m| m.pixels.as_mut());
        let own = match &mut self.what {
            What::Pixels(placed) => Some(placed),
            _ => None,
        };
        for placed in [own, mask].into_iter().flatten() {
            if placed.of == *of {
                placed.tiles = tiles.clone();
                return true;
            }
        }
        let within = match &mut self.what {
            What::Group(layers) | What::Board { layers, .. } => &mut layers[..],
            What::Pixels(_) => &mut [],
        };
        let mut more = within.iter_mut().chain(&mut self.clipped);
        more.any(|n| n.put(of, tiles))
    }

    /// `None`: nothing of it is there, whatever is set.
    fn stamp(&self, from: [i32; 2]) -> Option<u64> {
        let mut hasher = rustc_hash::FxHasher::default();
        let to = &mut hasher;
        (self.mode as u8, self.opacity.to_bits(), self.fill.to_bits()).hash(to);
        let some = match &self.what {
            What::Pixels(placed) => placed.stamp(from, to),
            What::Group(layers) => stamps(layers, from, to),
            What::Board {
                at: board,
                size,
                ground,
                layers,
            } => {
                let is_in = |i: usize| {
                    let from = i64::from(from[i]) - i64::from(board[i]);
                    from < i64::from(size[i]) && from + i64::from(SIDE) > 0
                };
                if !is_in(0) || !is_in(1) {
                    return None;
                }
                (board, size).hash(to);
                ground.map(|g| g.map(f32::to_bits)).hash(to);
                stamps(layers, from, to) || ground.is_some()
            }
        };
        if !some {
            return None;
        }
        // (Where one ends and the next begins.)
        0xffu8.hash(to);
        if let Some(mask) = &self.mask {
            (mask.outside.to_bits(), mask.density.to_bits()).hash(to);
            mask.inverted.hash(to);
            if let Some(pixels) = &mask.pixels {
                pixels.stamp(from, to);
            }
        }
        stamps(&self.clipped, from, to);
        Some(hasher.finish())
    }
}

struct Draw<'d> {
    /// Its first pixel.
    at: [i32; 2],
    blocks: &'d mut dyn Source,
    lacks: Lacks,
    info: &'d PhotoInfo,
    levels: f32,
}

impl Draw<'_> {
    /// `node` on what is in `out`.
    fn node(&mut self, node: &Node, out: &mut [Pixel]) {
        let mask = node.mask.as_ref().map(|mask| self.mask(mask));
        let opacity = node.opacity;
        if let (What::Group(layers), Mode::PassThrough) = (&node.what, node.mode)
            && node.clipped.is_empty()
        {
            if mask.is_none() && opacity >= 1.0 {
                return layers.iter().for_each(|n| self.node(n, out));
            }
            let before = out.to_vec();
            layers.iter().for_each(|n| self.node(n, out));
            for (i, (out, was)) in out.iter_mut().zip(before).enumerate() {
                let part = opacity * mask.as_ref().map_or(1.0, |m| m[i]);
                for c in 0..4 {
                    out[c] = was[c] + (out[c] - was[c]) * part;
                }
            }
            return;
        }
        let mode = match node.mode {
            Mode::PassThrough => Mode::Normal,
            mode => mode,
        };
        // (Fill is opacity, but for the eight special modes.)
        let (fill, opacity) = match mode.is_special(self.levels) {
            true => (node.fill, opacity),
            false => (1.0, opacity * node.fill),
        };
        // A layer by itself goes from its bytes to where it is seen: a picture of its own in
        // between would be sixteen times as much to write and to read.
        if let What::Pixels(placed) = &node.what
            && node.clipped.is_empty()
            && mode != Mode::Dissolve
            && self.info.mode == ColorMode::Rgb
            && placed.tiles.format().bytes < 4
        {
            let blends = Blends {
                mode,
                fill,
                opacity,
                levels: self.levels,
            };
            return self.direct(placed, mask.as_deref(), &blends, out);
        }
        let mut own = match &node.what {
            What::Pixels(placed) => self.pixels(placed),
            What::Group(layers) => {
                let mut own = vec![[0.0; 4]; PIXELS];
                layers.iter().for_each(|n| self.node(n, &mut own));
                own
            }
            What::Board {
                at,
                size,
                ground,
                layers,
            } => {
                let mut own = vec![ground.unwrap_or_default(); PIXELS];
                layers.iter().for_each(|n| self.node(n, &mut own));
                let inside = |i: usize, along: usize| {
                    let p = self.at[along] + i as i32 - at[along];
                    p >= 0 && (p as u32) < size[along]
                };
                for (i, pixel) in own.iter_mut().enumerate() {
                    if !inside(i % SIDE_, 0) || !inside(i / SIDE_, 1) {
                        *pixel = [0.0; 4];
                    }
                }
                own
            }
        };
        // What is clipped to it colors it, and is only where it is.
        for clipped in &node.clipped {
            let edge: Vec<f32> = own.iter().map(|p| p[3]).collect();
            // (On all of it as if it were there wholly; then as much as there is.)
            for pixel in &mut own {
                if pixel[3] > 0.0 {
                    let by = 1.0 / pixel[3];
                    *pixel = [pixel[0] * by, pixel[1] * by, pixel[2] * by, 1.0];
                }
            }
            self.node(clipped, &mut own);
            for (pixel, edge) in own.iter_mut().zip(edge) {
                *pixel = match pixel[3] > 0.0 {
                    true => pixel.map(|v| v / pixel[3] * edge),
                    false => [0.0; 4],
                };
            }
        }
        if mode == Mode::Normal {
            return match &mask {
                None => over(out, own.into_iter(), std::iter::repeat(opacity)),
                Some(mask) => over(out, own.into_iter(), mask.iter().map(|m| opacity * m)),
            };
        }
        for (i, (out, own)) in out.iter_mut().zip(own).enumerate() {
            if own[3] <= 0.0 {
                continue;
            }
            let part = opacity * mask.as_ref().map_or(1.0, |m| m[i]);
            if mode == Mode::Dissolve {
                let at = [
                    self.at[0] + (i % SIDE_) as i32,
                    self.at[1] + (i / SIDE_) as i32,
                ];
                if own[3] * part > noise(at) {
                    *out = own.map(|v| v / own[3]);
                }
                continue;
            }
            *out = on(*out, own, mode, fill, part, self.levels);
        }
    }

    fn direct(
        &mut self,
        placed: &Placed,
        mask: Option<&[f32]>,
        blends: &Blends,
        out: &mut [Pixel],
    ) {
        for (tile, corner) in parts(placed.at, self.at) {
            let Some(bytes) = laid(&placed.tiles, tile, true, self.blocks, &mut self.lacks) else {
                continue;
            };
            let bytes = &*bytes;
            let deep = placed.tiles.format().bytes == 2;
            each_line(corner, |from, to| {
                let mask = mask.map(|m| &m[to..to + from.len()]);
                let out = &mut out[to..to + from.len()];
                match deep {
                    false => {
                        let line = &bytes[from.start * 4..from.end * 4];
                        let line = line.as_chunks::<4>().0.iter().map(rgb8);
                        blends.line(line, mask, out);
                    }
                    true => {
                        let line = &bytes[from.start * 8..from.end * 8];
                        let line = line.as_chunks::<8>().0.iter().map(rgb16);
                        blends.line(line, mask, out);
                    }
                }
            });
        }
    }

    fn pixels(&mut self, placed: &Placed) -> Vec<Pixel> {
        let mut out = vec![[0.0; 4]; PIXELS];
        for (tile, corner) in parts(placed.at, self.at) {
            let Some(bytes) = laid(&placed.tiles, tile, true, self.blocks, &mut self.lacks) else {
                continue;
            };
            let format = placed.tiles.format();
            let size = usize::from(format.channels) * usize::from(format.bytes);
            let (mode, depth) = (self.info.mode, format.bytes);
            each_line(corner, |from, to| {
                let line = &bytes[from.start * size..from.end * size];
                let out = &mut out[to..to + from.len()];
                for (pixel, out) in line.chunks_exact(size).zip(out) {
                    *out = color(pixel, mode, usize::from(depth));
                }
            });
        }
        out
    }

    fn mask(&mut self, mask: &Mask) -> Vec<f32> {
        let mut out = vec![mask.outside; PIXELS];
        if let Some(placed) = &mask.pixels {
            let size = usize::from(placed.tiles.format().bytes);
            let edge = placed.soft.map(|soft| (soft, soft.seen(0)));
            for (tile, corner) in parts(placed.at, self.at) {
                if let Some((soft, edge)) = &edge {
                    let mut soft = soft.tile(edge, tile, |at| {
                        let laid = laid(&placed.tiles, at, false, self.blocks, &mut self.lacks)?;
                        Some(laid.chunks_exact(size).map(level).collect())
                    });
                    // (As a mask of so many bits has it.)
                    if size < 4 {
                        let most = if size == 1 { 255.0 } else { 65535.0 };
                        let near = |v: &mut f32| *v = (*v * most + 0.5).floor() / most;
                        soft.iter_mut().for_each(near);
                    }
                    each_line(corner, |from, to| {
                        out[to..to + from.len()].copy_from_slice(&soft[from]);
                    });
                    continue;
                }
                let Some(bytes) = laid(&placed.tiles, tile, false, self.blocks, &mut self.lacks)
                else {
                    continue;
                };
                each_line(corner, |from, to| {
                    let line = &bytes[from.start * size..from.end * size];
                    for (v, out) in line.chunks_exact(size).zip(&mut out[to..]) {
                        *out = level(v);
                    }
                });
            }
        }
        if mask.inverted {
            out.iter_mut().for_each(|v| *v = 1.0 - *v);
        }
        if mask.density < 1.0 {
            for v in &mut out {
                *v = 1.0 - mask.density * (1.0 - *v);
            }
        }
        out
    }
}

/// What of a picture could not be had.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Lacks {
    /// [`Picture::missing`].
    pub missing: Vec<BlockName>,
    /// [`Picture::unfit`].
    pub unfit: Vec<BlockName>,
}

/// The pixels of a place.
pub(crate) enum Laid {
    /// Of one block, as nearly always.
    One(Arc<Record>),
    All(Vec<u8>),
}

impl std::ops::Deref for Laid {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Laid::One(record) => &record.pixels,
            Laid::All(pixels) => pixels,
        }
    }
}

/// What is in a place, all strokes on each other. `None`: nothing.
pub(crate) fn laid(
    tiles: &Tiles,
    at: [i32; 2],
    alpha: bool,
    blocks: &mut dyn Source,
    lacks: &mut Lacks,
) -> Option<Laid> {
    let mut records: Vec<(BlockName, Arc<Record>)> = Vec::new();
    for tile in tiles.stack(at) {
        match tile.content {
            Content::Block(name) => match blocks.block(name) {
                Some(record) if record.format == tiles.format() => records.push((name, record)),
                Some(_) => lacks.unfit.push(name),
                None => lacks.missing.push(name),
            },
            Content::Nothing => records.clear(),
            Content::Beneath => {}
        }
    }
    if records.len() == 1 {
        return records.pop().map(|(_, one)| Laid::One(one));
    }
    // What each was painted on, where that is not what is there: without it a stroke lies as
    // if there had been nothing.
    let mut under: Vec<Option<Arc<Record>>> = Vec::with_capacity(records.len());
    let (mut there, mut as_it_is) = (None, true);
    for (name, record) in &records {
        let on_this = as_it_is && record.was.is_some() && record.was == there;
        as_it_is = there.is_none() || on_this || record.cover.is_none();
        there = Some(*name);
        under.push(match record.was {
            Some(was) if !as_it_is => match blocks.block(was) {
                Some(on) if on.format == record.format => Some(on),
                Some(_) => {
                    lacks.unfit.push(was);
                    None
                }
                None => {
                    lacks.missing.push(was);
                    None
                }
            },
            _ => None,
        });
    }
    let strokes = records.iter().zip(&under);
    let strokes: Vec<Stroke<'_>> = strokes
        .map(|((_, left), on)| Stroke {
            left,
            on: on.as_deref(),
        })
        .collect();
    stack::lay(&strokes, alpha).map(Laid::All)
}

/// Which pixels of a tile whose corner is there go where in the picture's: line by line.
fn each_line(corner: [i32; 2], mut put: impl FnMut(std::ops::Range<usize>, usize)) {
    let range = |c: i32| (c.max(0) as usize)..((c + i32::from(SIDE)).min(i32::from(SIDE)) as usize);
    let across = range(corner[0]);
    if across.is_empty() {
        return;
    }
    let first = (across.start as i32 - corner[0]) as usize;
    for y in range(corner[1]) {
        let from = (y as i32 - corner[1]) as usize * SIDE_ + first;
        put(from..from + across.len(), y * SIDE_ + across.start);
    }
}

/// Times how much of it is there.
#[inline(always)]
fn rgb8(pixel: &[u8; 4]) -> Pixel {
    let [r, g, b, a] = pixel.map(|v| f32::from(v) * (1.0 / 255.0));
    [r * a, g * a, b * a, a]
}

#[inline(always)]
fn rgb16(pixel: &[u8; 8]) -> Pixel {
    let at = |c: usize| f32::from(u16::from_le_bytes([pixel[c * 2], pixel[c * 2 + 1]]));
    let [r, g, b, a] = [0, 1, 2, 3].map(|c| at(c) * (1.0 / 65535.0));
    [r * a, g * a, b * a, a]
}

/// Whether a layer of pixels has anything at a pixel of the document (its mask does not count).
pub fn is_at(stage: &Stage, layer: &PrimPath, at: [i32; 2], blocks: &mut dyn Source) -> bool {
    let Some(view) = stage.prim(layer) else {
        return false;
    };
    let Some(Value::Tiles(tiles)) = view.value("pixels") else {
        return false;
    };
    let begin = match view.value("position") {
        Some(Value::Vec2(v)) => v.map(|v| v.round() as i32),
        _ => [0; 2],
    };
    let side = i32::from(SIDE);
    let own = [0, 1].map(|i| at[i] - begin[i]);
    let tile = own.map(|v| v.div_euclid(side));
    let Some(laid) = laid(tiles, tile, true, blocks, &mut Lacks::default()) else {
        return false;
    };
    let format = tiles.format();
    let (bytes, channels) = (usize::from(format.bytes), usize::from(format.channels));
    let pixel = (own[1].rem_euclid(side) * side + own[0].rem_euclid(side)) as usize;
    let alpha = &laid[((pixel + 1) * channels - 1) * bytes..][..bytes];
    alpha.iter().any(|v| *v != 0)
}

/// How a layer is on what is below.
struct Blends {
    mode: Mode,
    fill: f32,
    opacity: f32,
    levels: f32,
}

impl Blends {
    fn line(&self, own: impl Iterator<Item = Pixel>, mask: Option<&[f32]>, out: &mut [Pixel]) {
        let on = |out: &mut Pixel, own: Pixel, part: f32| {
            if own[3] > 0.0 {
                *out = on(*out, own, self.mode, self.fill, part, self.levels);
            }
        };
        match (self.mode, mask) {
            (Mode::Normal, None) => over(out, own, std::iter::repeat(self.opacity)),
            (Mode::Normal, Some(mask)) => over(out, own, mask.iter().map(|m| self.opacity * m)),
            (_, None) => {
                (out.iter_mut().zip(own)).for_each(|(out, own)| on(out, own, self.opacity))
            }
            (_, Some(mask)) => (out.iter_mut().zip(own).zip(mask))
                .for_each(|((out, own), m)| on(out, own, self.opacity * m)),
        }
    }
}

/// `own` on `out`, Normal, as much of each pixel as `parts` say.
#[inline(always)]
fn over(out: &mut [Pixel], own: impl Iterator<Item = Pixel>, parts: impl Iterator<Item = f32>) {
    for ((out, own), part) in out.iter_mut().zip(own).zip(parts) {
        let left = 1.0 - own[3] * part;
        for c in 0..4 {
            out[c] = own[c] * part + out[c] * left;
        }
    }
}

/// `own` on `there`, `part` of it.
fn on(there: Pixel, own: Pixel, mode: Mode, fill: f32, part: f32, levels: f32) -> Pixel {
    let (a, ab) = (own[3] * part, there[3]);
    let straight = |p: Pixel| {
        let by = if p[3] > 0.0 { 1.0 / p[3] } else { 0.0 };
        [p[0] * by, p[1] * by, p[2] * by]
    };
    let (b, s) = (straight(there), straight(own));
    let mixed = match fill < 1.0 {
        true => blend::blend_filled(mode, b, s, fill, levels),
        false => blend::blend(mode, b, s, levels),
    };
    // Where nothing is below there is only its own color.
    let alone = a * fill * (1.0 - ab);
    let mut out = [0.0; 4];
    for c in 0..3 {
        out[c] = alone * s[c] + a * ab * mixed[c] + (1.0 - a) * there[c];
    }
    out[3] = ab + alone;
    out
}

fn level(bytes: &[u8]) -> f32 {
    match *bytes {
        [v] => f32::from(v) / 255.0,
        [a, b] => f32::from(u16::from_le_bytes([a, b])) / 65535.0,
        [a, b, c, d] => f32::from_le_bytes([a, b, c, d]),
        _ => 0.0,
    }
}

/// A pixel of the document for the screen. (Without the document's profile as yet: RGB as it is,
/// the others by the plain formulas.)
pub(crate) fn color(pixel: &[u8], mode: ColorMode, bytes: usize) -> Pixel {
    let at = |c: usize| pixel.get(c * bytes..(c + 1) * bytes).map_or(0.0, level);
    let a = at(pixel.len() / bytes - 1);
    let [r, g, b] = match mode {
        ColorMode::Cmyk => [at(0) * at(3), at(1) * at(3), at(2) * at(3)],
        ColorMode::Lab => lab(at(0) * 100.0, at(1) * 255.0 - 128.0, at(2) * 255.0 - 128.0),
        ColorMode::Rgb => [at(0), at(1), at(2)],
        _ => [at(0); 3],
    };
    [r * a, g * a, b * a, a]
}

/// Lab of D50 as sRGB.
fn lab(l: f32, a: f32, b: f32) -> [f32; 3] {
    let y = (l + 16.0) / 116.0;
    let back = |t: f32| match t > 6.0 / 29.0 {
        true => t * t * t,
        false => 3.0 * (6.0f32 / 29.0).powi(2) * (t - 4.0 / 29.0),
    };
    let x = back(y + a / 500.0) * 0.9643;
    let z = back(y - b / 200.0) * 0.8251;
    let y = back(y);
    let rows = [
        [3.1339, -1.6169, -0.4906],
        [-0.9785, 1.9160, 0.0333],
        [0.0720, -0.2290, 1.4057],
    ];
    rows.map(|[rx, ry, rz]| {
        let v = (rx * x + ry * y + rz * z).clamp(0.0, 1.0);
        match v <= 0.003_130_8 {
            true => v * 12.92,
            false => 1.055 * v.powf(1.0 / 2.4) - 0.055,
        }
    })
}

/// 0–1, the same for a pixel each time.
fn noise(at: [i32; 2]) -> f32 {
    let mut h = (at[0] as u32).wrapping_mul(0x9e37_79b9) ^ (at[1] as u32).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    ((h ^ (h >> 16)) >> 8) as f32 / 16_777_216.0
}
