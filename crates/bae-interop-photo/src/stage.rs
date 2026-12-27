//! A document of the project out of a [`Doc`], and the other way.

use std::collections::BTreeMap;

use bae_blocks::Blocks;
use bae_model::making::{child, create, ensure_folder, fail, new_name, set};
use bae_model::tiles::Content;
use bae_model::{BlockName, CommandError, PrimPath, PrimType, Stage, Tiles, Transaction, Value};
use bae_photo::query::{self, LayerKind};
use bae_photo::{LAYERS, MASK, PHOTOS, tiles};

use crate::{Doc, Layer, Looks, Mask, Pixels};

const LOCKS: [(u32, &str); 5] = [
    (1, "lock:transparency"),
    (2, "lock:pixels"),
    (4, "lock:position"),
    (8, "lock:artboard"),
    (1 << 31, "locked"),
];

/// The numbers of links that no file had.
const NEW_LINKS: u16 = 0x4000;

/// A new document. `of`: the fingerprint of the file it is of; what is not changed is copied from
/// there when it is written. Fast: all that takes long is done.
pub fn put(
    tx: &mut Transaction<'_>,
    doc: &Doc,
    name: &str,
    of: Option<&str>,
) -> Result<PrimPath, CommandError> {
    let folder = PrimPath::new(PHOTOS).map_err(bae_model::ModelError::from)?;
    ensure_folder(tx, &folder)?;
    let photo = child(&folder, &new_name("photo"))?;
    create(tx, &photo, PrimType::PHOTO, None)?;
    set(tx, &photo, "name", Value::String(name.to_owned()))?;
    set(tx, &photo, "width", Value::Int(doc.size[0].into()))?;
    set(tx, &photo, "height", Value::Int(doc.size[1].into()))?;
    set(
        tx,
        &photo,
        "color:mode",
        Value::Enum(doc.mode.token().into()),
    )?;
    set(tx, &photo, "color:depth", Value::Int(doc.depth.into()))?;
    set(tx, &photo, "resolution", Value::Float(doc.resolution))?;
    if let Some(of) = of {
        set(tx, &photo, "psd:of", Value::String(of.to_owned()))?;
    }
    let layers = child(&photo, LAYERS)?;
    create(tx, &layers, PrimType::FOLDER, None)?;
    put_layers(tx, doc, &layers, &doc.layers, of)?;
    Ok(photo)
}

fn put_layers(
    tx: &mut Transaction<'_>,
    doc: &Doc,
    within: &PrimPath,
    layers: &[Layer],
    of: Option<&str>,
) -> Result<(), CommandError> {
    // From below: what is clipped names what it is clipped to.
    let mut base: Option<PrimPath> = None;
    for layer in layers.iter().rev() {
        let path = child(within, &new_name("layer"))?;
        create(tx, &path, PrimType::PHOTO_LAYER, Some(0))?;
        put_layer(tx, doc, &path, layer, of)?;
        match &base {
            Some(base) if layer.looks.clipped => {
                set(tx, &path, "clip_to", Value::PrimRef(base.clone()))?;
            }
            _ => base = Some(path.clone()),
        }
        put_layers(tx, doc, &path, &layer.layers, of)?;
    }
    Ok(())
}

fn put_layer(
    tx: &mut Transaction<'_>,
    doc: &Doc,
    path: &PrimPath,
    layer: &Layer,
    of: Option<&str>,
) -> Result<(), CommandError> {
    let (looks, plain) = (&layer.looks, Looks::default());
    set(tx, path, "name", Value::String(layer.name.clone()))?;
    if layer.kind != LayerKind::Pixels {
        set(tx, path, "kind", Value::Enum(layer.kind.token().into()))?;
    }
    if let (Some(of), Some(id)) = (of, layer.id) {
        set(tx, path, "psd:of", Value::String(format!("{of}:{id}")))?;
    }
    for (attr, is, usual) in [
        ("visible", looks.visible, plain.visible),
        ("background", looks.background, plain.background),
        ("blend:interior", looks.interior, plain.interior),
        (
            "blend:clipped",
            looks.clipped_as_group,
            plain.clipped_as_group,
        ),
        ("blend:shapes", looks.shapes, plain.shapes),
        ("blend:mask_hides", looks.mask_hides, plain.mask_hides),
        (
            "blend:vector_mask_hides",
            looks.vector_mask_hides,
            plain.vector_mask_hides,
        ),
    ] {
        if is != usual {
            set(tx, path, attr, Value::Bool(is))?;
        }
    }
    for (bit, attr) in LOCKS {
        if looks.locks & bit != 0 {
            set(tx, path, attr, Value::Bool(true))?;
        }
    }
    for (attr, v) in [
        ("transform:opacity", looks.opacity),
        ("fill_opacity", looks.fill),
    ] {
        if v < 255 {
            set(tx, path, attr, Value::Float(f64::from(v) * 100.0 / 255.0))?;
        }
    }
    if looks.blend != plain.blend {
        set(
            tx,
            path,
            "blend_mode",
            Value::Enum(looks.blend.as_str().into()),
        )?;
    }
    if looks.label > 0 {
        set(tx, path, "label", Value::Int(looks.label.into()))?;
    }
    if looks.knockout > 0 {
        let how = if looks.knockout == 1 {
            "shallow"
        } else {
            "deep"
        };
        set(tx, path, "knockout", Value::Enum(how.into()))?;
    }
    if !looks.keeps.is_empty() {
        let names = channels(doc);
        let keeps = looks.keeps.iter().filter_map(|n| names.get(*n as usize));
        let keeps: Vec<&str> = keeps.copied().collect();
        set(tx, path, "blend:channels", Value::String(keeps.join(" ")))?;
    }
    if let Some(ranges) = &looks.blend_if {
        let ranges = ranges.iter().map(|v| f64::from(*v) / 255.0).collect();
        set(tx, path, "blend:if", Value::FloatList(ranges))?;
    }
    if looks.link > 0 {
        set(
            tx,
            path,
            "link",
            Value::String(format!("psd{}", looks.link)),
        )?;
    }
    if let Some([left, top, right, bottom]) = layer.board {
        set(
            tx,
            path,
            "position",
            Value::Vec2([left, top].map(f64::from)),
        )?;
        let size = [right - left, bottom - top].map(f64::from);
        set(tx, path, "board:size", Value::Vec2(size))?;
    }
    if let Some(pixels) = &layer.pixels {
        put_pixels(tx, path, pixels, tiles::format(doc.mode, doc.depth))?;
    }
    if let Some(mask) = &layer.mask {
        let path = child(path, MASK)?;
        create(tx, &path, PrimType::PHOTO_MASK, Some(0))?;
        for (attr, is) in [
            ("outside", mask.outside),
            ("enabled", mask.enabled),
            ("linked", mask.linked),
        ] {
            if !is {
                set(tx, &path, attr, Value::Bool(false))?;
            }
        }
        if mask.density < 255 {
            let density = f64::from(mask.density) * 100.0 / 255.0;
            set(tx, &path, "density", Value::Float(density))?;
        }
        if mask.feather > 0.0 {
            set(tx, &path, "feather", Value::Float(mask.feather))?;
        }
        put_pixels(tx, &path, &mask.pixels, tiles::mask_format(doc.depth))?;
    }
    Ok(())
}

fn put_pixels(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    pixels: &Pixels,
    format: bae_model::TileFormat,
) -> Result<(), CommandError> {
    let mut tiles = Tiles::new(format);
    let all = pixels.tiles.iter();
    tiles.put(all.map(|(at, name)| (*at, Content::Block(*name))));
    set(tx, path, "position", Value::Vec2(pixels.at.map(f64::from)))?;
    set(tx, path, "pixels", Value::Tiles(tiles.into()))
}

/// What the channels are called in `blend:channels`, in the order of a file.
fn channels(doc: &Doc) -> &'static [&'static str] {
    use bae_photo::query::ColorMode;
    match doc.mode {
        ColorMode::Cmyk => &["c", "m", "y", "k"],
        ColorMode::Lab => &["l", "a", "b"],
        ColorMode::Rgb => &["r", "g", "b"],
        _ => &["k"],
    }
}

/// The document as it is now. Where several people painted at the same time their strokes are put
/// together. It fails while pixels are on their way.
pub fn see(stage: &Stage, photo: &PrimPath, blocks: &Blocks) -> Result<Doc, CommandError> {
    let info = query::photo_info(stage, photo);
    let info = info.ok_or_else(|| fail(format!("{photo} is not a photo document")))?;
    let mut doc = Doc {
        size: info.size,
        mode: info.mode,
        depth: info.depth,
        resolution: info.resolution,
        layers: Vec::new(),
    };
    let of = text(stage, photo, "psd:of");
    let mut see = See {
        stage,
        blocks,
        doc: &doc,
        of,
        origin: info.origin,
        links: BTreeMap::new(),
    };
    let layers = see.layers(photo)?;
    doc.layers = layers;
    Ok(doc)
}

fn text(stage: &Stage, path: &PrimPath, attr: &str) -> Option<String> {
    let view = stage.prim(path)?;
    Some(view.value(attr)?.as_str()?.to_owned())
}

struct See<'s> {
    stage: &'s Stage,
    blocks: &'s Blocks,
    doc: &'s Doc,
    /// The file it is of.
    of: Option<String>,
    /// Where the canvas begins.
    origin: [i32; 2],
    /// The numbers of links by what the project calls them.
    links: BTreeMap<String, u16>,
}

impl See<'_> {
    fn layers(&mut self, within: &PrimPath) -> Result<Vec<Layer>, CommandError> {
        let layers = query::layers(self.stage, within).into_iter();
        layers.map(|layer| self.layer(layer)).collect()
    }

    fn is(&self, path: &PrimPath, attr: &str, usual: bool) -> bool {
        match self.stage.prim(path).and_then(|v| v.value(attr).cloned()) {
            Some(Value::Bool(v)) => v,
            _ => usual,
        }
    }

    fn number(&self, path: &PrimPath, attr: &str, usual: f64) -> f64 {
        match self.stage.prim(path).and_then(|v| v.value(attr).cloned()) {
            Some(Value::Float(v)) => v,
            Some(Value::Int(v)) => v as f64,
            _ => usual,
        }
    }

    fn point(&self, path: &PrimPath, attr: &str) -> [i32; 2] {
        match self.stage.prim(path).and_then(|v| v.value(attr).cloned()) {
            Some(Value::Vec2(v)) => v.map(|v| v.round() as i32),
            _ => [0; 2],
        }
    }

    fn layer(&mut self, layer: query::Layer) -> Result<Layer, CommandError> {
        let path = &layer.path;
        let id = text(self.stage, path, "psd:of").and_then(|own| {
            let (of, id) = own.rsplit_once(':')?;
            (Some(of) == self.of.as_deref()).then(|| id.parse().ok())?
        });
        let level = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
        let names = channels(self.doc);
        let keeps = text(self.stage, path, "blend:channels").unwrap_or_default();
        let mut keeps: Vec<u32> = (keeps.split_whitespace())
            .filter_map(|name| Some(names.iter().position(|n| *n == name)? as u32))
            .collect();
        keeps.sort_unstable();
        let link = text(self.stage, path, "link").filter(|l| !l.is_empty());
        let link = link.map_or(0, |link| {
            // (Those of the file keep their numbers: else all of it would be changed.)
            let own = link.strip_prefix("psd").and_then(|n| n.parse::<u16>().ok());
            let next = NEW_LINKS + self.links.len() as u16;
            own.unwrap_or_else(|| *self.links.entry(link).or_insert(next))
        });
        let blend_if = match self
            .stage
            .prim(path)
            .and_then(|v| v.value("blend:if").cloned())
        {
            Some(Value::FloatList(all)) if !all.is_empty() => {
                Some(all.iter().map(|v| level(*v)).collect())
            }
            _ => None,
        };
        let looks = Looks {
            visible: layer.visible,
            background: layer.background,
            clipped: layer.clipped.is_some(),
            opacity: level(layer.opacity),
            fill: level(layer.fill_opacity),
            blend: layer.blend.clone(),
            label: self.number(path, "label", 0.0) as u16,
            locks: LOCKS
                .iter()
                .filter(|(_, attr)| self.is(path, attr, false))
                .fold(0, |all, (bit, _)| all | bit),
            knockout: match text(self.stage, path, "knockout").as_deref() {
                Some("shallow") => 1,
                Some("deep") => 2,
                _ => 0,
            },
            interior: self.is(path, "blend:interior", false),
            clipped_as_group: self.is(path, "blend:clipped", true),
            shapes: self.is(path, "blend:shapes", true),
            mask_hides: self.is(path, "blend:mask_hides", false),
            vector_mask_hides: self.is(path, "blend:vector_mask_hides", false),
            keeps,
            blend_if,
            link,
        };
        let board = (layer.kind == LayerKind::Artboard).then(|| {
            let [left, top] = self.point(path, "position");
            let [left, top] = [left - self.origin[0], top - self.origin[1]];
            let [wide, high] = self.point(path, "board:size");
            [left, top, left + wide, top + high]
        });
        let mask = match &layer.mask {
            Some(mask) => Some(Mask {
                pixels: self.pixels(mask, false)?.unwrap_or_default(),
                outside: self.is(mask, "outside", true),
                enabled: self.is(mask, "enabled", true),
                linked: self.is(mask, "linked", true),
                density: level(self.number(mask, "density", 100.0) / 100.0),
                feather: self.number(mask, "feather", 0.0),
            }),
            None => None,
        };
        let pixels = match layer.kind {
            LayerKind::Group | LayerKind::Artboard => None,
            _ => self.pixels(path, true)?,
        };
        Ok(Layer {
            id,
            kind: layer.kind,
            name: layer.name.clone(),
            looks,
            pixels,
            mask,
            board,
            layers: match layer.kind.is_group() {
                true => self.layers(path)?,
                false => Vec::new(),
            },
        })
    }

    fn pixels(&self, path: &PrimPath, alpha: bool) -> Result<Option<Pixels>, CommandError> {
        let Some(view) = self.stage.prim(path) else {
            return Ok(None);
        };
        let Some(Value::Tiles(tiles)) = view.value("pixels").cloned() else {
            return Ok(None);
        };
        let at = self.point(path, "position");
        let mut out = Pixels {
            at: [0, 1].map(|i| at[i] - self.origin[i]),
            tiles: BTreeMap::new(),
        };
        for place in tiles.places() {
            let Some(at) = place.first().map(|tile| tile.at) else {
                continue;
            };
            let name = bae_photo::paint::flat(self.blocks, &tiles, at, alpha);
            let name: Option<BlockName> = name.map_err(|missing| {
                let count = missing.0.len();
                fail(format!("{count} pieces of the picture are not here yet"))
            })?;
            out.tiles.extend(name.map(|name| (at, name)));
        }
        Ok(Some(out))
    }
}
