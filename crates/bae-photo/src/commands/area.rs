//! What is done with all that is selected: filled, cleared, kept as a channel or a mask. And
//! layers moved.

use super::paint::{Canvas, PaintOutput, blocks, canvas, not_here};
use super::*;
use crate::blend::Mode;
use crate::brush::Area;
use crate::paint::{self, NotHere, Paint, Stroke};
use crate::query::PhotoInfo;
use crate::select::{Part, Selection, Shape};
use crate::{CHANNELS, tiles};
use bae_blocks::{Blocks, Record};
use bae_model::tiles::Content;
use bae_model::{TileFormat, Tiles};
use rayon::prelude::*;
use std::sync::Arc;

/// The canvas of a document, as its layers count.
pub(super) fn canvas_of(info: &PhotoInfo) -> Area {
    Area {
        from: info.origin,
        to: [0, 1].map(|i| info.origin[i].saturating_add(info.size[i] as i32)),
    }
}

pub(super) fn photo_of(stage: &Stage, path: &PrimPath) -> Result<PhotoInfo, CommandError> {
    let photo = query::photo_of(stage, path);
    let info = photo.and_then(|p| query::photo_info(stage, &p));
    info.ok_or_else(|| fail(format!("{path} is in no photo document")))
}

/// Nothing said is the whole canvas.
fn selected(
    parts: Option<Vec<Part>>,
    info: &PhotoInfo,
    blocks: &Blocks,
) -> Result<Arc<Selection>, CommandError> {
    let parts = parts.unwrap_or_else(|| {
        vec![Part {
            shape: Shape::All,
            how: Default::default(),
            feather: 0.0,
            hard: false,
        }]
    });
    let selection = Selection::of(&parts, canvas_of(info), blocks)?;
    match selection.is_empty() {
        true => Err(fail("nothing is selected")),
        false => Ok(selection),
    }
}

/// `stroke` wherever something is selected, as much as is.
fn cover(
    canvas: &Canvas,
    blocks: &Blocks,
    selection: &Selection,
    stroke: &Stroke,
) -> Result<Vec<([i32; 2], Content)>, CommandError> {
    let (format, alpha) = (canvas.format, canvas.alpha);
    // All of a tile in one color, or nothing of it, is the same one everywhere.
    let whole = match &stroke.paint {
        _ if stroke.opacity < 1.0 || !alpha || stroke.keeps_alpha => None,
        Paint::Nothing => Some(Content::Nothing),
        Paint::Color(color, Mode::Normal) => {
            let color: Vec<f64> = color.iter().map(|v| f64::from(*v)).collect();
            Some(Content::Block(tiles::of_one(blocks, format, &color)?))
        }
        Paint::Color(..) => None,
    };
    let ground = stroke.ground(blocks, format);
    let one = |at: [i32; 2]| -> Result<Option<([i32; 2], Content)>, NotHere> {
        if let Some(whole) = &whole
            && selection.is_whole(at, canvas.at)
        {
            let there = !canvas.tiles.stack(at).is_empty();
            let same = matches!(whole, Content::Nothing) && !there;
            return Ok((!same).then_some((at, *whole)));
        }
        let Some(ink) = selection.ink(at, canvas.at) else {
            return Ok(None);
        };
        let made = paint::on(blocks, &canvas.tiles, at, &ink, stroke, &ground, alpha)?;
        Ok(made.map(|record| (at, Content::Block(blocks.put(record)))))
    };
    let places = selection.places(canvas.at);
    let made: Vec<_> = places.into_par_iter().map(one).collect();
    let mut missing = Vec::new();
    let mut out = Vec::with_capacity(made.len());
    for made in made {
        match made {
            Ok(made) => out.extend(made),
            Err(NotHere(names)) => missing.extend(names),
        }
    }
    match missing.is_empty() {
        true => Ok(out),
        false => Err(not_here(NotHere(missing))),
    }
}

pub struct Fill(pub OpenBlocks);

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct FillParams {
    /// A layer of pixels, or a mask.
    pub to: PrimPath,
    /// 0–1, as many as the color mode has channels (CMYK: 1 is no ink); of a mask one. Default
    /// black.
    #[serde(default)]
    pub color: Option<Vec<f64>>,
    /// Parts one after the other (default the whole canvas).
    #[serde(default)]
    pub selection: Option<Vec<Part>>,
    /// Percent (default 100).
    #[serde(default)]
    pub opacity: Option<f64>,
    /// How it blends with what is on the layer (default normal). RGB and gray only.
    #[serde(default)]
    pub blend_mode: Option<String>,
    /// What is transparent stays so, also where the layer does not say it (Preserve Transparency).
    #[serde(default)]
    pub keep_transparency: bool,
}

impl Command for Fill {
    type Params = FillParams;
    type Output = PaintOutput;
    const ID: &'static str = "photo.fill";
    const TITLE: &'static str = "Fill";
    const DESCRIPTION: &'static str = "Fill what is selected, or the whole canvas, with a color on a pixel layer or a mask of a photo document.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<PaintOutput, CommandError> {
        let blocks = blocks(&self.0)?;
        let canvas = canvas(tx.stage(), &p.to)?;
        let selection = selected(p.selection, &photo_of(tx.stage(), &p.to)?, &blocks)?;
        let stroke = Stroke {
            paint: canvas.color(p.color.as_deref(), p.blend_mode.as_deref())?,
            opacity: (p.opacity.unwrap_or(100.0) / 100.0).clamp(0.0, 1.0) as f32,
            keeps_alpha: canvas.keeps_alpha || p.keep_transparency && canvas.alpha,
            on_white: canvas.on_white,
        };
        let new = cover(&canvas, &blocks, &selection, &stroke)?;
        canvas.put(tx, new)
    }
}

pub struct Clear(pub OpenBlocks);

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct ClearParams {
    /// Layers of pixels, or masks.
    pub layers: Vec<PrimPath>,
    /// Parts one after the other (default the whole canvas).
    #[serde(default)]
    pub selection: Option<Vec<Part>>,
    /// What there is instead where nothing can be transparent: on a Background, on a mask, where
    /// transparency is locked. As `photo.fill` has it (default white).
    #[serde(default)]
    pub color: Option<Vec<f64>>,
}

impl Command for Clear {
    type Params = ClearParams;
    type Output = PaintOutput;
    const ID: &'static str = "photo.clear";
    const TITLE: &'static str = "Clear";
    const DESCRIPTION: &'static str = "Take away the pixels that are selected, or all that are on the canvas, from pixel layers of a photo document.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<PaintOutput, CommandError> {
        let blocks = blocks(&self.0)?;
        let first = p.layers.first().ok_or_else(|| fail("no layer is named"))?;
        let selection = selected(p.selection, &photo_of(tx.stage(), first)?, &blocks)?;
        let mut tiles = 0;
        for layer in &p.layers {
            let canvas = canvas(tx.stage(), layer)?;
            let paint = match canvas.alpha && !canvas.keeps_alpha {
                true => Paint::Nothing,
                false => {
                    let white = match canvas.alpha {
                        true => canvas.mode.white(),
                        false => vec![1.0],
                    };
                    canvas.color(Some(p.color.as_deref().unwrap_or(&white)), None)?
                }
            };
            let stroke = Stroke {
                paint,
                opacity: 1.0,
                keeps_alpha: canvas.keeps_alpha,
                on_white: canvas.on_white,
            };
            let new = cover(&canvas, &blocks, &selection, &stroke)?;
            tiles += canvas.put(tx, new)?.tiles;
        }
        Ok(PaintOutput { tiles })
    }
}

/// What is selected, as the pixels of a mask or a channel.
pub(super) fn as_mask(
    selection: &Selection,
    depth: u8,
    blocks: &Blocks,
) -> Result<Tiles, CommandError> {
    blocks.room().map_err(fail)?;
    let format: TileFormat = tiles::mask_format(depth);
    let one = |at: [i32; 2]| {
        let ink = selection.ink(at, [0; 2])?;
        let mut pixels = Vec::with_capacity(ink.len() * usize::from(format.bytes));
        for v in ink {
            tiles::level(format, f64::from(v) / 65535.0, &mut pixels);
        }
        let record = Record::new(format, pixels)?;
        Some((at, Content::Block(blocks.put(record))))
    };
    let made: Vec<_> = selection
        .places([0; 2])
        .into_par_iter()
        .filter_map(one)
        .collect();
    let mut tiles = Tiles::new(format);
    tiles.put(made);
    Ok(tiles)
}

pub struct SaveSelection(pub OpenBlocks);

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct SaveSelectionParams {
    pub photo: PrimPath,
    pub selection: Vec<Part>,
    /// A channel whose pixels it becomes (default a new one, on top).
    #[serde(default)]
    pub channel: Option<PrimPath>,
    /// Of a new one (default the next free “Alpha N”).
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ChannelOutput {
    pub path: PrimPath,
}

impl Command for SaveSelection {
    type Params = SaveSelectionParams;
    type Output = ChannelOutput;
    const ID: &'static str = "photo.save_selection";
    const TITLE: &'static str = "Save Selection";
    const DESCRIPTION: &'static str =
        "Keep a selection of a photo document as a channel, or put it in one that is there.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<ChannelOutput, CommandError> {
        let blocks = blocks(&self.0)?;
        let info = query::photo_info(tx.stage(), &p.photo);
        let info = info.ok_or_else(|| fail(format!("{} is not a photo document", p.photo)))?;
        let selection = selected(Some(p.selection), &info, &blocks)?;
        let pixels = as_mask(&selection, info.depth, &blocks)?;
        let folder = child(&p.photo, CHANNELS)?;
        let path = match p.channel {
            Some(channel) => {
                let view = tx.stage().require_prim(&channel)?;
                if !view.is_a(&PrimType::PHOTO_CHANNEL) || channel.parent() != Some(folder) {
                    return Err(fail(format!("{channel} is no channel of {}", p.photo)));
                }
                channel
            }
            None => {
                ensure_folder(tx, &folder)?;
                let taken: Vec<String> = (tx.stage().prim(&folder).into_iter())
                    .flat_map(|v| v.children())
                    .filter_map(|c| {
                        tx.stage()
                            .prim(&c)?
                            .value("name")?
                            .as_str()
                            .map(str::to_owned)
                    })
                    .collect();
                let name = p.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
                    let mut names = (1..).map(|n| format!("Alpha {n}"));
                    names.find(|n| !taken.contains(n)).unwrap_or_default()
                });
                let path = child(&folder, &new_name("channel"))?;
                create(tx, &path, PrimType::PHOTO_CHANNEL, None)?;
                set(tx, &path, "name", Value::String(name))?;
                path
            }
        };
        set(tx, &path, "position", Value::Vec2([0.0; 2]))?;
        set(tx, &path, "pixels", Value::Tiles(pixels.into()))?;
        Ok(ChannelOutput { path })
    }
}

pub struct MoveLayers;

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct MoveLayersParams {
    pub layers: Vec<PrimPath>,
    /// Pixels to the right and down.
    pub by: [i32; 2],
}

impl Command for MoveLayers {
    type Params = MoveLayersParams;
    type Output = ();
    const ID: &'static str = "photo.move";
    const TITLE: &'static str = "Move";
    const DESCRIPTION: &'static str = "Move layers of a photo document by whole pixels: groups with what is in them, masks that are linked, and the layers that are linked with these.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let mut layers = p.layers.clone();
        // (Those that are linked with them go, too.)
        for path in &p.layers {
            let link = |path: &PrimPath| {
                let link = tx.stage().prim(path)?.value("link")?.as_str()?.to_owned();
                (!link.is_empty()).then_some(link)
            };
            if let (Some(link_of), Some(photo)) = (link(path), query::photo_of(tx.stage(), path)) {
                let all = query::all_layers(tx.stage(), &photo).into_iter();
                let linked = all.filter(|l| link(&l.path).as_ref() == Some(&link_of));
                layers.extend(linked.map(|l| l.path));
            }
        }
        layers.sort();
        layers.dedup();
        for path in outermost(&layers) {
            move_one(tx, &path, p.by)?;
        }
        Ok(())
    }
}

fn move_one(tx: &mut Transaction<'_>, path: &PrimPath, by: [i32; 2]) -> Result<(), CommandError> {
    let layer = require_layer(tx.stage(), path)?;
    if layer.background {
        return Err(fail("the Background stays where it is"));
    }
    if is_locked(tx.stage(), path, "lock:position") {
        return Err(fail(format!("the position of {path} is locked")));
    }
    if tx.stage().prim(&child(path, crate::VECTOR_MASK)?).is_some() {
        return Err(fail("layers with a vector mask cannot be moved yet"));
    }
    match layer.kind {
        LayerKind::Pixels | LayerKind::Artboard => shift(tx, path, "position", by)?,
        LayerKind::Text | LayerKind::Shape | LayerKind::Smart | LayerKind::Frame => {
            shift(tx, path, "transform:position", by)?;
        }
        LayerKind::Group | LayerKind::Adjustment | LayerKind::Fill => {}
    }
    if let Some(mask) = &layer.mask
        && tx
            .stage()
            .prim(mask)
            .and_then(|v| v.value("linked").cloned())
            != Some(Value::Bool(false))
    {
        shift(tx, mask, "position", by)?;
    }
    for inner in query::layers(tx.stage(), path) {
        move_one(tx, &inner.path, by)?;
    }
    Ok(())
}

fn shift(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    attr: &str,
    by: [i32; 2],
) -> Result<(), CommandError> {
    let was = match tx.stage().prim(path).and_then(|v| v.value(attr).cloned()) {
        Some(Value::Vec2(v)) => v,
        _ => [0.0; 2],
    };
    let now = [0, 1].map(|i| was[i] + f64::from(by[i]));
    set(tx, path, attr, Value::Vec2(now))
}

pub struct SetCanvas(pub OpenBlocks);

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct SetCanvasParams {
    pub photo: PrimPath,
    /// Width and height, pixels.
    pub size: [u32; 2],
    /// Where the canvas's corner is now, from where it was: right and down (default: the middle
    /// stays in the middle).
    #[serde(default)]
    pub corner: Option<[i32; 2]>,
    /// What a Background has where there was no canvas (default white), as `photo.fill`'s.
    #[serde(default)]
    pub color: Option<Vec<f64>>,
}

impl Command for SetCanvas {
    type Params = SetCanvasParams;
    type Output = ();
    const ID: &'static str = "photo.set_canvas";
    const TITLE: &'static str = "Canvas Size";
    const DESCRIPTION: &'static str = "Make the canvas of a photo document larger or smaller, or crop it. The layers stay as they are, with what is outside.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let info = query::photo_info(tx.stage(), &p.photo);
        let info = info.ok_or_else(|| fail(format!("{} is not a photo document", p.photo)))?;
        if p.size.iter().any(|v| !(1..=query::MAX_SIDE).contains(v)) {
            let most = query::MAX_SIDE;
            return Err(fail(format!("a side is from 1 to {most} pixels")));
        }
        let middle = [0, 1].map(|i| (info.size[i] as i32 - p.size[i] as i32).div_euclid(2));
        let corner = p.corner.unwrap_or(middle);
        let origin = [0, 1].map(|i| info.origin[i].saturating_add(corner[i]));
        set(tx, &p.photo, "origin", Value::Vec2(origin.map(f64::from)))?;
        set(tx, &p.photo, "width", Value::Int(p.size[0].into()))?;
        set(tx, &p.photo, "height", Value::Int(p.size[1].into()))?;
        // A Background is everywhere.
        let layers = query::layers(tx.stage(), &p.photo);
        let Some(ground) = layers.into_iter().find(|l| l.background) else {
            return Ok(());
        };
        let now = photo_of(tx.stage(), &p.photo)?;
        let blocks = blocks(&self.0)?;
        let was = canvas_of(&info);
        let was = [was.from[0], was.from[1], was.to[0], was.to[1]].map(f64::from);
        let part = |shape, how| Part {
            shape,
            how,
            feather: 0.0,
            hard: false,
        };
        use crate::select::How;
        let more = [
            part(Shape::All, How::Add),
            part(Shape::Rectangle(was), How::Subtract),
        ];
        let more = Selection::of(&more, canvas_of(&now), &blocks)?;
        if more.is_empty() {
            return Ok(());
        }
        let canvas = canvas(tx.stage(), &ground.path)?;
        let white = canvas.mode.white();
        let stroke = Stroke {
            paint: canvas.color(Some(p.color.as_deref().unwrap_or(&white)), None)?,
            opacity: 1.0,
            keeps_alpha: false,
            on_white: false,
        };
        let new = cover(&canvas, &blocks, &more, &stroke)?;
        canvas.put(tx, new)?;
        Ok(())
    }
}
