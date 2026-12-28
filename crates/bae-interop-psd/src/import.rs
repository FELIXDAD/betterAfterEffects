//! Metadata passed from the file-reading worker to the undoable import command.
use crate::{
    format::{
        self, BlendMode, LayerNode, LayerRecord, PsdFile, VersionedDescriptor,
        descriptor::Value as DValue, path::VectorMaskBlock,
    },
    layer_key,
    styles::Patterns,
};
use bae_model::{
    BezierPath, TextDocument, Value,
    psd::{LayerKey, NO_LAYER},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Document {
    pub size: [u32; 2],
    pub merged: bool,
    /// Bottom to top, as stored by Photoshop.
    pub layers: Vec<Layer>,
    /// The file as it was before it changed, where that is known: which layer an item is
    /// that only has its place in that one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Before>,
}
/// What an item shows of the file as it was.
#[derive(Clone, Copy, Debug)]
pub struct Was<'a> {
    pub key: LayerKey,
    pub name: Option<&'a str>,
    /// Unless it has the canvas's.
    pub size: Option<[u32; 2]>,
    /// The ids of the file `key` is a place in ([`Before::ids`]).
    pub before: &'a [Option<u32>],
    /// The layers are where they were, as far as their names say ([`Document::in_place`]).
    pub in_place: bool,
}

impl<'a> Was<'a> {
    pub fn new(key: LayerKey, name: Option<&'a str>) -> Self {
        Self {
            key,
            name,
            size: None,
            before: &[],
            in_place: false,
        }
    }
}

/// A file's layers at an earlier time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Before {
    /// When it was written, in milliseconds since 1970.
    pub time: i64,
    /// Photoshop's ids of its layer records, in their order.
    pub ids: Vec<Option<u32>>,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Layer {
    pub key: LayerKey,
    /// Its place among the file's layer records, which [`LayerKey::Index`] names it by.
    #[serde(default)]
    pub index: Option<u32>,
    pub name: String,
    pub origin: [i32; 2],
    pub size: [u32; 2],
    pub visible: bool,
    pub opacity: f64,
    pub pixel_mask: Option<(bool, bool, f64)>,
    pub blend: String,
    pub clipped: bool,
    pub children: Option<Vec<Layer>>,
    pub text: Option<(TextDocument, [f64; 2])>,
    pub masks: Vec<Mask>,
    pub styles: BTreeMap<u32, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Mask {
    pub shape: BezierPath,
    pub mode: String,
    pub inverted: bool,
}

/// The layer styles of layer `key` (`bae_model::layer_styles`); none where it has
/// none or is not there.
pub fn styles(file: &PsdFile, key: LayerKey) -> BTreeMap<u32, Value> {
    crate::resolve(file, key)
        .and_then(|layer| crate::styles::read(layer, file, &Patterns::default()))
        .unwrap_or_default()
}

pub fn describe(file: &PsdFile) -> format::Result<Document> {
    let size = [file.header.width, file.header.height];
    let mut layers = Vec::new();
    let patterns = Patterns::default();
    for node in file.layer_tree_max_depth(128) {
        layers.push(describe_node(file, &node, size, &patterns)?);
    }
    Ok(Document {
        size,
        merged: file.has_real_merged_data() != Some(false),
        layers,
        before: None,
    })
}

/// Photoshop's ids of `file`'s layer records, in their order ([`Before::ids`]).
pub fn ids(file: &PsdFile) -> Vec<Option<u32>> {
    file.layers().iter().map(LayerRecord::layer_id).collect()
}

impl Document {
    pub fn leaves(&self) -> Vec<&Layer> {
        fn visit<'a>(layers: &'a [Layer], out: &mut Vec<&'a Layer>) {
            for l in layers.iter().rev() {
                if let Some(children) = &l.children {
                    visit(children, out)
                } else {
                    out.push(l)
                }
            }
        }
        let mut leaves = Vec::new();
        visit(&self.layers, &mut leaves);
        leaves
    }
    /// The layer an item is. Photoshop's ids survive renaming and stacking changes. Older files,
    /// and all layers of an After Effects project, only have their places: those say which one
    /// it is where nothing moved, or by the ids of the file as it was.
    pub fn replacement(&self, was: &Was<'_>) -> Option<LayerKey> {
        let layers = self.leaves();
        let place = match was.key {
            LayerKey::Index(place) => Some(place),
            LayerKey::Id(_) => None,
        };
        let there = |l: &Layer| place.is_some_and(|place| l.index == Some(place));
        let id = match place {
            None => Some(was.key),
            Some(place) => {
                let id = was.before.get(place as usize).copied().flatten();
                id.map(LayerKey::Id)
            }
        };
        if let Some(id) = id
            && layers.iter().any(|l| l.key == id)
        {
            return Some(id);
        }
        if was.in_place
            && id.is_none()
            && let Some(same) = layers.iter().find(|l| there(l))
        {
            return Some(same.key);
        }
        let named: Vec<_> = (layers.into_iter())
            .filter(|l| Some(l.name.as_str()) == was.name)
            .collect();
        if let [one] = named[..] {
            // (Not one that was there before, beside it: this one was deleted.)
            let another = matches!(one.key, LayerKey::Id(id) if was.before.contains(&Some(id)));
            return (!another).then_some(one.key);
        }
        // Several of one name. One Photoshop had an id for is none of them; of the others
        // some moved, and which they are their sizes say.
        if id.is_some() {
            return None;
        }
        let alike = |l: &Layer| was.size.is_none_or(|size| l.size == size);
        let mut alike_ones = named.iter().filter(|l| alike(l));
        let only = alike_ones.next().filter(|_| alike_ones.next().is_none());
        let same = named.iter().find(|l| there(l) && alike(l)).or(only);
        same.map(|l| l.key)
    }
    /// Whether each of `items`, which are layers of the file as it was, has its name at its place:
    /// then none was moved, added below others or taken away, whatever was painted.
    pub fn in_place<'a>(
        &self,
        items: impl IntoIterator<Item = (LayerKey, Option<&'a str>)>,
    ) -> bool {
        let layers = self.leaves();
        items.into_iter().all(|(key, name)| match (key, name) {
            // (One that was gone before has no place.)
            (LayerKey::Index(NO_LAYER) | LayerKey::Id(_), _) | (_, None) => true,
            (LayerKey::Index(place), Some(name)) => {
                (layers.iter()).any(|l| l.index == Some(place) && l.name == name)
            }
        })
    }
    pub fn find(&self, key: LayerKey) -> Option<&Layer> {
        self.leaves().into_iter().find(|l| l.key == key)
    }
}

fn describe_node(
    file: &PsdFile,
    node: &LayerNode,
    size: [u32; 2],
    patterns: &Patterns,
) -> format::Result<Layer> {
    let index = node.index();
    let rec = &file.layers()[index];
    let (w, h) = rec.rect.size()?;
    let mut children: Option<Vec<Layer>> = None;
    if node.is_group() {
        children = Some(
            node.children()
                .iter()
                .map(|n| describe_node(file, n, size, patterns))
                .collect::<format::Result<_>>()?,
        );
    }
    let mode = rec
        .section_divider()
        .and_then(|d| d.blend_mode)
        .unwrap_or(rec.blend_mode);
    let masks = vector_masks(rec, size)?;
    let styles = crate::styles::read(rec, file, patterns)?;
    let text = read_text(rec).filter(|_| masks.is_empty() && rec.layer_mask().is_none());
    let mut origin = [rec.rect.left, rec.rect.top];
    let mut extent = [w.max(1) as u32, h.max(1) as u32];
    if let Some(kids) = &children
        && let Some(first) = kids.first()
    {
        origin = first.origin;
        let mut end = [i64::MIN; 2];
        for layer in kids {
            for i in 0..2 {
                origin[i] = origin[i].min(layer.origin[i]);
                end[i] = end[i].max(i64::from(layer.origin[i]) + i64::from(layer.size[i]));
            }
        }
        for i in 0..2 {
            extent[i] = u32::try_from(end[i] - i64::from(origin[i]))
                .map_err(|_| format::PsdError::LimitExceeded("group bounds"))?;
        }
    }
    Ok(Layer {
        key: layer_key(rec, index),
        index: u32::try_from(index).ok(),
        name: rec.name(),
        origin,
        size: extent,
        visible: rec.is_visible(),
        opacity: f64::from(rec.opacity) * 100. / 255.,
        pixel_mask: crate::raster_mask(rec).map(|m| {
            (
                m.flags & 2 == 0,
                m.flags & 4 != 0,
                f64::from(m.density) * 100. / 255.,
            )
        }),
        blend: token(mode).into(),
        clipped: rec.clipping != 0,
        children,
        text,
        masks,
        styles,
    })
}

fn token(mode: BlendMode) -> &'static str {
    use BlendMode::*;
    match mode {
        PassThrough | Normal | Unknown(_) => "normal",
        Dissolve => "dissolve",
        Darken => "darken",
        Multiply => "multiply",
        ColorBurn => "color_burn",
        LinearBurn => "linear_burn",
        DarkerColor => "darker_color",
        Lighten => "lighten",
        Screen => "screen",
        ColorDodge => "color_dodge",
        LinearDodge => "linear_dodge",
        LighterColor => "lighter_color",
        Overlay => "overlay",
        SoftLight => "soft_light",
        HardLight => "hard_light",
        VividLight => "vivid_light",
        LinearLight => "linear_light",
        PinLight => "pin_light",
        HardMix => "hard_mix",
        Difference => "difference",
        Exclusion => "exclusion",
        Subtract => "subtract",
        Divide => "divide",
        Hue => "hue",
        Saturation => "saturation",
        Color => "color",
        Luminosity => "luminosity",
    }
}

fn vector_masks(rec: &LayerRecord, size: [u32; 2]) -> format::Result<Vec<Mask>> {
    let Some(block) = rec.block(b"vmsk").or_else(|| rec.block(b"vsms")) else {
        return Ok(vec![]);
    };
    let mask = VectorMaskBlock::from_bytes(&block.data)?;
    Ok(mask
        .path
        .subpaths()
        .into_iter()
        .filter(|p| p.knots.len() >= 2)
        .map(|path| {
            let mut shape = BezierPath {
                closed: path.closed,
                ..Default::default()
            };
            let px = |(x, y): (f64, f64)| [x * f64::from(size[0]), y * f64::from(size[1])];
            for k in path.knots {
                let pos = px(k.anchor);
                let tangent = |p| {
                    let p = px(p);
                    [p[0] - pos[0], p[1] - pos[1]]
                };
                shape.vertices.push(pos);
                shape.in_tangents.push(tangent(k.pre));
                shape.out_tangents.push(tangent(k.post));
            }
            let mode = if mask.flags & 4 != 0 || !shape.closed {
                "none"
            } else {
                match path.operation {
                    2 => "subtract",
                    3 => "intersect",
                    0 => "difference",
                    _ => "add",
                }
            };
            Mask {
                shape,
                mode: mode.into(),
                inverted: mask.flags & 1 != 0,
            }
        })
        .collect())
}

fn read_text(rec: &LayerRecord) -> Option<(TextDocument, [f64; 2])> {
    use effectcraft_psd::engine_data::{self, EValue};
    let bytes = &rec.block(b"TySh")?.data;
    let mut t = [0.; 6];
    for (i, chunk) in bytes.get(2..50)?.as_chunks::<8>().0.iter().enumerate() {
        t[i] = f64::from_be_bytes(*chunk);
    }
    if t[..4] != [1., 0., 0., 1.] {
        return None;
    }
    let (text, used) = VersionedDescriptor::parse_prefix(bytes.get(52..)?).ok()?;
    let (warp, _) = VersionedDescriptor::parse_prefix(bytes.get(52 + used + 2..)?).ok()?;
    if let Some(DValue::Enumerated { value, .. }) = warp.descriptor.get("warpStyle")
        && !value.is("warpNone")
    {
        return None;
    }
    let DValue::Text(content) = text.descriptor.get("Txt ")? else {
        return None;
    };
    let DValue::RawData(data) = text.descriptor.get("EngineData")? else {
        return None;
    };
    let engine = engine_data::parse(data);
    let style = engine_data::text_style(&engine);
    if style.box_text
        || matches!(engine.path("EngineDict/StyleRun/RunArray"),Some(EValue::Array(runs)) if runs.len()>1)
    {
        return None;
    }
    let mut doc = TextDocument::new(
        content
            .to_string_lossy()
            .trim_end_matches('\r')
            .replace('\r', "\n"),
        style.font?,
        style.size?,
    );
    if let Some([r, g, b]) = style.color {
        doc.style.fill_color = [r, g, b, 1.];
    }
    doc.paragraph.justification = match style.justification {
        Some(1) => "right",
        Some(2) => "center",
        _ => "left",
    }
    .into();
    doc.style.leading = style.leading;
    doc.style.tracking = style.tracking.unwrap_or_default();
    doc.style.faux_bold = style.faux_bold;
    doc.style.faux_italic = style.faux_italic;
    Some((doc, [t[4], t[5]]))
}
