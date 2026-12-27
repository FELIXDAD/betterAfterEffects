//! Painting: a stroke of a brush, and pixels that somebody made already.

use super::*;
use crate::blend::Mode;
use crate::brush::{Area, Brush, Dab, Ink, Point, Tip, Way};
use crate::paint::{self, Ground, NotHere, Paint, Stroke};
use crate::query::ColorMode;
use crate::select::{Part, Selection};
use crate::tiles;
use bae_blocks::{Blocks, Record};
use bae_model::tiles::Content;
use bae_model::{BlockName, TileFormat, Tiles};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::sync::Arc;

/// Where something is painted.
pub(super) struct Canvas {
    path: PrimPath,
    pub format: TileFormat,
    /// Its last channel says how much there is of the others.
    pub alpha: bool,
    pub mode: ColorMode,
    /// Where its pixels begin, in the document.
    pub at: [i32; 2],
    /// What of it is in the document.
    within: Area,
    /// What is transparent stays so.
    pub keeps_alpha: bool,
    /// Where nobody painted yet it is white.
    pub on_white: bool,
    pub tiles: Tiles,
}

pub(super) fn canvas(stage: &Stage, to: &PrimPath) -> Result<Canvas, CommandError> {
    let view = stage.require_prim(to)?;
    let photo = query::photo_of(stage, to);
    let info = photo.and_then(|p| query::photo_info(stage, &p));
    let info = info.ok_or_else(|| fail(format!("{to} is in no photo document")))?;
    let is = |attr: &str| view.value(attr) == Some(&Value::Bool(true));
    let (format, alpha) = if view.is_a(&PrimType::PHOTO_LAYER) {
        let layer = require_layer(stage, to)?;
        if layer.kind != LayerKind::Pixels {
            return Err(fail(format!("{to} has no pixels of its own")));
        }
        if is("lock:pixels") {
            return Err(fail(format!("the pixels of {to} are locked")));
        }
        (tiles::format(info.mode, info.depth), true)
    } else if view.is_a(&PrimType::PHOTO_MASK) || view.is_a(&PrimType::PHOTO_CHANNEL) {
        if let Some(layer) = to.parent().filter(|_| view.is_a(&PrimType::PHOTO_MASK)) {
            require_layer(stage, &layer)?;
        }
        (tiles::mask_format(info.depth), false)
    } else {
        return Err(fail(format!("nothing can be painted on {to}")));
    };
    let at = match view.value("position") {
        Some(Value::Vec2(v)) if v.iter().all(|v| v.is_finite()) => v.map(|v| v.round() as i32),
        _ => [0; 2],
    };
    let from = [0, 1].map(|i| info.origin[i] - at[i]);
    Ok(Canvas {
        format,
        alpha,
        mode: info.mode,
        at,
        within: Area {
            from,
            to: [0, 1].map(|i| from[i].saturating_add(info.size[i] as i32)),
        },
        keeps_alpha: is("lock:transparency") || is("background"),
        on_white: view.is_a(&PrimType::PHOTO_MASK)
            && view.value("outside") != Some(&Value::Bool(false)),
        tiles: match view.value("pixels") {
            Some(Value::Tiles(tiles)) if tiles.format() == format => (**tiles).clone(),
            _ => Tiles::new(format),
        },
        path: to.clone(),
    })
}

pub(super) fn blocks(open: &OpenBlocks) -> Result<Blocks, CommandError> {
    let blocks = open.get();
    let blocks = blocks.ok_or_else(|| fail("there is no place for pixels"))?;
    blocks.room().map_err(fail)?;
    Ok(blocks)
}

impl Canvas {
    /// `color` (default black) as it is written here, and how it blends (default Normal).
    pub fn color(&self, color: Option<&[f64]>, mode: Option<&str>) -> Result<Paint, CommandError> {
        let colors = usize::from(self.format.channels) - usize::from(self.alpha);
        let color = match color {
            Some(color) => color.to_vec(),
            None if self.alpha => self.mode.black(),
            None => vec![0.0],
        };
        if color.len() != colors || !color.iter().all(|v| v.is_finite()) {
            let had = color.len();
            return Err(fail(format!(
                "a color here has {colors} numbers, not {had}"
            )));
        }
        let mode = match mode {
            Some(token) => {
                let mode = Mode::parse(token);
                mode.ok_or_else(|| fail(format!("there is no blend mode `{token}`")))?
            }
            None => Mode::Normal,
        };
        let blends = !self.alpha || matches!(self.mode, ColorMode::Rgb | ColorMode::Gray);
        if mode != Mode::Normal && !blends {
            return Err(fail("brushes blend in RGB and gray documents only"));
        }
        let color = color.iter().map(|v| v.clamp(0.0, 1.0) as f32).collect();
        Ok(Paint::Color(color, mode))
    }

    pub fn put(
        mut self,
        tx: &mut Transaction<'_>,
        new: Vec<([i32; 2], Content)>,
    ) -> Result<PaintOutput, CommandError> {
        let count = new.len();
        if count > 0 {
            self.tiles.put(new);
            set(tx, &self.path, "pixels", Value::Tiles(self.tiles.into()))?;
        }
        Ok(PaintOutput { tiles: count })
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PaintOutput {
    /// So many tiles of 256 × 256 pixels were changed.
    pub tiles: usize,
}

pub struct PaintStroke(pub OpenBlocks);

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct StrokeParams {
    /// A layer of pixels, or a mask.
    pub to: PrimPath,
    /// Where the brush goes, in pixels of the document: x, y and how much a pen is pressed (0–1,
    /// default 1). One point is one print.
    pub points: Vec<Vec<f64>>,
    #[serde(default)]
    pub brush: Brush,
    /// 0–1, as many as the color mode has channels (CMYK: 1 is no ink); of a mask one. Default
    /// black.
    #[serde(default)]
    pub color: Option<Vec<f64>>,
    /// Percent: what the stroke covers at most, however often it goes somewhere (default 100).
    #[serde(default)]
    pub opacity: Option<f64>,
    /// How it blends with what is on the layer (default normal). RGB and gray only.
    #[serde(default)]
    pub blend_mode: Option<String>,
    /// The eraser: what it goes over is transparent. On a Background and where transparency is
    /// locked it paints `color`.
    #[serde(default)]
    pub erase: bool,
    /// It paints there only: parts one after the other (default everywhere).
    #[serde(default)]
    pub selection: Option<Vec<Part>>,
}

/// How a stroke covers, for `canvas`.
fn paint_of(canvas: &Canvas, p: &StrokeParams) -> Result<Paint, CommandError> {
    if p.erase && canvas.alpha && !canvas.keeps_alpha {
        return Ok(Paint::Nothing);
    }
    let mode = p.blend_mode.as_deref().filter(|_| !p.erase);
    canvas.color(p.color.as_deref(), mode)
}

impl Command for PaintStroke {
    type Params = StrokeParams;
    type Output = PaintOutput;
    const ID: &'static str = "photo.stroke";
    const TITLE: &'static str = "Brush Stroke";
    const DESCRIPTION: &'static str = "Paint a stroke of a round brush on a pixel layer or a mask of a photo document, or erase with it.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<PaintOutput, CommandError> {
        let blocks = blocks(&self.0)?;
        let mut painter = Painter::begin(tx.stage(), blocks, &p)?;
        let mut points = Vec::with_capacity(p.points.len());
        for point in &p.points {
            let (at, pressure) = match point[..] {
                [x, y] => ([x, y], 1.0),
                [x, y, pressure] => ([x, y], pressure),
                _ => return Err(fail("a point is x, y and how much the pen is pressed")),
            };
            if !at.iter().all(|v| v.is_finite()) || !pressure.is_finite() {
                return Err(fail("a point is not a number"));
            }
            points.push(Point { at, pressure });
        }
        painter.go(&points).map_err(not_here)?;
        let new = painter.end();
        canvas(tx.stage(), &p.to)?.put(tx, new)
    }
}

pub(super) fn not_here(NotHere(names): NotHere) -> CommandError {
    let count = names.len();
    fail(format!(
        "{count} pieces of the picture are not here yet: nothing was painted"
    ))
}

/// Where a stroke prints, for whoever shows it on the way: in the pixels of the layer.
#[derive(Clone, Debug)]
pub struct Prints {
    way: Way,
    /// Where these begin, in the document.
    at: [i32; 2],
}

impl Prints {
    /// The pointer is at `to` now, in pixels of the document.
    pub fn go(&mut self, to: Point) -> Vec<Dab> {
        self.way.go(Point {
            at: [0, 1].map(|i| to.at[i] - f64::from(self.at[i])),
            pressure: to.pressure,
        })
    }
}

/// A stroke while it is painted: whoever shows it on the way and whoever stores it have the same.
pub struct Painter {
    blocks: Blocks,
    canvas: Canvas,
    stroke: Stroke,
    ground: Ground,
    prints: Prints,
    tip: Tip,
    ink: Ink,
    /// It paints there only.
    only: Option<Arc<Selection>>,
    /// What came of it so far, by the places.
    made: FxHashMap<[i32; 2], (BlockName, Arc<Record>)>,
}

impl Painter {
    /// `p` without its points. It fails where nothing can be painted.
    pub fn begin(stage: &Stage, blocks: Blocks, p: &StrokeParams) -> Result<Self, CommandError> {
        let canvas = canvas(stage, &p.to)?;
        if !(1.0..=crate::brush::MAX_SIZE).contains(&p.brush.size) {
            return Err(fail("a brush is from 1 to 5000 pixels across"));
        }
        let stroke = Stroke {
            paint: paint_of(&canvas, p)?,
            opacity: (p.opacity.unwrap_or(100.0) / 100.0).clamp(0.0, 1.0) as f32,
            keeps_alpha: canvas.keeps_alpha,
            on_white: canvas.on_white,
        };
        let only = match &p.selection {
            Some(parts) => {
                let info = super::area::photo_of(stage, &p.to)?;
                let whole = super::area::canvas_of(&info);
                Some(Selection::of(parts, whole, &blocks)?)
            }
            None => None,
        };
        Ok(Painter {
            ground: stroke.ground(&blocks, canvas.format),
            prints: Prints {
                way: Way::new(p.brush),
                at: canvas.at,
            },
            tip: Tip::of(&p.brush),
            ink: Ink::new(Tip::of(&p.brush), canvas.within),
            made: FxHashMap::default(),
            only,
            blocks,
            canvas,
            stroke,
        })
    }

    /// What is painted on.
    pub fn to(&self) -> &PrimPath {
        &self.canvas.path
    }

    /// Of a stroke that has not begun.
    pub fn prints(&self) -> Prints {
        self.prints.clone()
    }

    pub fn tip(&self) -> Tip {
        self.tip
    }

    pub fn stroke(&self) -> &Stroke {
        &self.stroke
    }

    /// The color it leaves, as the screen shows it: red, green, blue, or how light on a mask.
    pub fn color(&self) -> [f32; 3] {
        let Paint::Color(color, _) = &self.stroke.paint else {
            return [0.0; 3];
        };
        if !self.canvas.alpha {
            return [color[0]; 3];
        }
        let all = color.iter().chain(&[1.0]);
        let bytes: Vec<u8> = all.flat_map(|v| v.to_le_bytes()).collect();
        let [r, g, b, _] = crate::compose::color(&bytes, self.canvas.mode, 4);
        [r, g, b]
    }

    /// Where it paints, if not everywhere; and where the layer's pixels begin.
    pub fn only(&self) -> Option<(&Arc<Selection>, [i32; 2])> {
        Some((self.only.as_ref()?, self.canvas.at))
    }

    /// The canvas in the layer's pixels.
    pub fn within(&self) -> Area {
        self.canvas.within
    }

    /// The brush goes on to `points`, in pixels of the document. The areas of the document that
    /// change: of each tile where it begins.
    pub fn go(&mut self, points: &[Point]) -> Result<Vec<[i32; 2]>, NotHere> {
        let at = self.canvas.at;
        let mut dabs = Vec::new();
        for point in points {
            dabs.extend(self.prints.go(*point));
        }
        let changed = self.ink.print(&dabs);
        let one = |at: &[i32; 2]| {
            let mut ink = std::borrow::Cow::from(self.ink.at(*at).unwrap_or_default());
            if let Some(only) = &self.only {
                let Some(only) = only.ink(*at, self.canvas.at) else {
                    return Ok(None);
                };
                for (ink, only) in ink.to_mut().iter_mut().zip(only) {
                    *ink = (u32::from(*ink) * u32::from(only) / 65535) as u16;
                }
            }
            let (tiles, alpha) = (&self.canvas.tiles, self.canvas.alpha);
            let made = paint::on(
                &self.blocks,
                tiles,
                *at,
                &ink,
                &self.stroke,
                &self.ground,
                alpha,
            );
            made.map(|made| made.map(|record| (*at, (record.name(), Arc::new(record)))))
        };
        let made: Vec<_> = changed.par_iter().map(one).collect();
        let mut missing = Vec::new();
        for made in made {
            match made {
                Ok(made) => self.made.extend(made),
                Err(NotHere(names)) => missing.extend(names),
            }
        }
        if !missing.is_empty() {
            return Err(NotHere(missing));
        }
        let corner = |tile: [i32; 2]| [0, 1].map(|i| tile[i] * i32::from(tiles::SIDE) + at[i]);
        Ok(changed.into_iter().map(corner).collect())
    }

    /// The pixels as they are with the stroke so far.
    pub fn tiles(&self) -> Tiles {
        let mut tiles = self.canvas.tiles.clone();
        let made = self.made.iter();
        tiles.put(made.map(|(at, (name, _))| (*at, Content::Block(*name))));
        tiles
    }

    /// The blocks of [`Painter::tiles`] that are in no store yet.
    pub fn records(&self) -> FxHashMap<BlockName, Arc<Record>> {
        self.made.values().cloned().collect()
    }

    /// The stroke before is not in the project yet: this one, which has not begun, goes on top.
    /// `tiles`: [`Painter::tiles`] of that one; its blocks are in the store.
    pub fn go_on(&mut self, tiles: Tiles) {
        if tiles.format() == self.canvas.format {
            self.canvas.tiles = tiles;
        }
    }

    /// It is over: what [`PutPixels`] is to put there, which is in the store now.
    pub fn end(self) -> Vec<([i32; 2], Content)> {
        let mut new: Vec<_> = self.made.into_iter().collect();
        new.sort_unstable_by_key(|([x, y], _)| [*y, *x]);
        let put = |(at, (_, record)): ([i32; 2], (BlockName, Arc<Record>))| {
            let record = Arc::unwrap_or_clone(record);
            (at, Content::Block(self.blocks.put(record)))
        };
        new.into_par_iter().map(put).collect()
    }
}

pub struct PutPixels(pub OpenBlocks);

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct PutTile {
    /// Column and row, from where the layer's pixels begin.
    pub at: [i32; 2],
    /// The name of the block (32 hexadecimal digits), which is in the store already; nothing: the
    /// place is empty.
    #[serde(default)]
    pub block: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct PutPixelsParams {
    /// A layer of pixels, or a mask.
    pub to: PrimPath,
    pub tiles: Vec<PutTile>,
    /// What was done, for the undo: “Brush Tool” (default: Paint).
    #[serde(default)]
    pub step: Option<String>,
}

impl Command for PutPixels {
    type Params = PutPixelsParams;
    type Output = PaintOutput;
    const ID: &'static str = "photo.put_pixels";
    const TITLE: &'static str = "Paint";
    const DESCRIPTION: &'static str = "Put pixels that were made already, as blocks, on a layer or a mask of a photo document: a stroke that was painted, the result of a filter.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<PaintOutput, CommandError> {
        let canvas = canvas(tx.stage(), &p.to)?;
        let blocks = blocks(&self.0)?;
        let mut new = Vec::with_capacity(p.tiles.len());
        for tile in &p.tiles {
            let content = match &tile.block {
                None => Content::Nothing,
                Some(name) => {
                    let known = name.parse::<BlockName>().ok();
                    let known = known.and_then(|name| Some((name, blocks.get(name)?)));
                    let (name, record) =
                        known.ok_or_else(|| fail(format!("there is no block {name}")))?;
                    if record.format != canvas.format {
                        return Err(fail(format!("the block {name} does not fit {}", p.to)));
                    }
                    Content::Block(name)
                }
            };
            new.push((tile.at, content));
        }
        if let Some(step) = p.step {
            tx.set_undo_label(step);
        }
        canvas.put(tx, new)
    }
}
