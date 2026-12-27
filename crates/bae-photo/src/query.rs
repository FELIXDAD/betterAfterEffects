//! What photo documents a project has, and what is in them.

use bae_model::{PrimPath, PrimType, PrimView, Stage, Value};
use rustc_hash::FxHashMap as HashMap;

use crate::{ADJUST, FILTERS, LAYERS, MASK, VECTOR_MASK};

fn string(view: &PrimView<'_>, attr: &str) -> Option<String> {
    view.value(attr)?.as_str().map(str::to_owned)
}

/// What is there, or what the schema says where nothing is.
fn boolean(view: &PrimView<'_>, attr: &str, or: bool) -> bool {
    match view.value(attr) {
        Some(Value::Bool(v)) => *v,
        _ => or,
    }
}

fn number(view: &PrimView<'_>, attr: &str, or: f64) -> f64 {
    match view.value(attr) {
        Some(Value::Float(v)) if v.is_finite() => *v,
        Some(Value::Int(v)) => *v as f64,
        _ => or,
    }
}

fn point(view: &PrimView<'_>, attr: &str) -> [f64; 2] {
    match view.value(attr) {
        Some(Value::Vec2(v)) if v.iter().all(|v| v.is_finite()) => *v,
        _ => [0.0; 2],
    }
}

fn is(stage: &Stage, path: &PrimPath, prim_type: &PrimType) -> bool {
    stage.prim(path).is_some_and(|v| v.is_a(prim_type))
}

/// The child `name` of `path`, if it is of that type.
fn part(stage: &Stage, path: &PrimPath, name: &str, prim_type: &PrimType) -> Option<PrimPath> {
    let child = path.child(name).ok()?;
    is(stage, &child, prim_type).then_some(child)
}

/// The photo documents of the project, wherever they are.
pub fn photos(stage: &Stage) -> Vec<PrimPath> {
    stage.prims_of(&PrimType::PHOTO).to_vec()
}

/// What the numbers of a pixel are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ColorMode {
    #[default]
    Rgb,
    Cmyk,
    Lab,
    Gray,
    /// One channel, printed with several inks.
    Duotone,
    /// One channel, numbers of a table of colors.
    Indexed,
    Bitmap,
    Multichannel,
}

impl ColorMode {
    pub const ALL: [(ColorMode, &'static str); 8] = [
        (ColorMode::Rgb, "rgb"),
        (ColorMode::Cmyk, "cmyk"),
        (ColorMode::Lab, "lab"),
        (ColorMode::Gray, "gray"),
        (ColorMode::Duotone, "duotone"),
        (ColorMode::Indexed, "indexed"),
        (ColorMode::Bitmap, "bitmap"),
        (ColorMode::Multichannel, "multichannel"),
    ];

    pub fn token(self) -> &'static str {
        let mut all = Self::ALL.iter();
        all.find(|(mode, _)| *mode == self).map_or("rgb", |m| m.1)
    }

    pub fn parse(token: &str) -> Option<Self> {
        let mut all = Self::ALL.iter();
        all.find(|(_, name)| *name == token).map(|(mode, _)| *mode)
    }

    /// The color channels of a layer, without its transparency. (Those of a multichannel
    /// document are all channels of their own: none.)
    pub fn channels(self) -> usize {
        match self {
            ColorMode::Rgb | ColorMode::Lab => 3,
            ColorMode::Cmyk => 4,
            ColorMode::Gray | ColorMode::Duotone | ColorMode::Indexed | ColorMode::Bitmap => 1,
            ColorMode::Multichannel => 0,
        }
    }

    /// White, 0–1 a channel, as in the pixels (of CMYK 1 is no ink).
    pub fn white(self) -> Vec<f64> {
        match self {
            // (128 of 255, 32768 of 65535.)
            ColorMode::Lab => vec![1.0, 0.5, 0.5],
            _ => vec![1.0; self.channels()],
        }
    }

    pub fn black(self) -> Vec<f64> {
        match self {
            ColorMode::Lab => vec![0.0, 0.5, 0.5],
            // (Of the black ink alone.)
            ColorMode::Cmyk => vec![1.0, 1.0, 1.0, 0.0],
            _ => vec![0.0; self.channels()],
        }
    }

    /// Whether there can be more than the Background.
    pub fn has_layers(self) -> bool {
        !matches!(
            self,
            ColorMode::Indexed | ColorMode::Bitmap | ColorMode::Multichannel
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhotoInfo {
    pub path: PrimPath,
    pub name: String,
    /// Of the canvas, in pixels.
    pub size: [u32; 2],
    /// Where its top left corner is, as the layers count.
    pub origin: [i32; 2],
    /// Pixels per inch.
    pub resolution: f64,
    pub mode: ColorMode,
    /// Bits a channel: 1, 8, 16 or 32.
    pub depth: u8,
}

/// The largest canvas, either way (Photoshop's).
pub const MAX_SIDE: u32 = 300_000;

pub fn photo_info(stage: &Stage, photo: &PrimPath) -> Option<PhotoInfo> {
    let view = stage.prim(photo).filter(|v| v.is_a(&PrimType::PHOTO))?;
    let side = |attr, or| number(&view, attr, or).clamp(1.0, f64::from(MAX_SIDE)) as u32;
    let mode = view.value("color:mode").and_then(Value::as_str);
    let depth = match number(&view, "color:depth", 8.0) as i64 {
        depth @ (1 | 16 | 32) => depth as u8,
        _ => 8,
    };
    Some(PhotoInfo {
        name: string(&view, "name").unwrap_or_else(|| photo.name().to_owned()),
        size: [side("width", 1920.0), side("height", 1080.0)],
        origin: whole(point(&view, "origin")),
        resolution: number(&view, "resolution", 72.0).max(1.0),
        mode: mode.and_then(ColorMode::parse).unwrap_or_default(),
        depth,
        path: photo.clone(),
    })
}

fn whole(at: [f64; 2]) -> [i32; 2] {
    at.map(|v| v.round() as i32)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayerKind {
    #[default]
    Pixels,
    Group,
    Artboard,
    Adjustment,
    Fill,
    Shape,
    Text,
    Smart,
    Frame,
}

impl LayerKind {
    /// In the order of `bae_model::schema::photo::PHOTO_KINDS`.
    pub const ALL: [LayerKind; 9] = [
        LayerKind::Pixels,
        LayerKind::Group,
        LayerKind::Artboard,
        LayerKind::Adjustment,
        LayerKind::Fill,
        LayerKind::Shape,
        LayerKind::Text,
        LayerKind::Smart,
        LayerKind::Frame,
    ];

    pub fn token(self) -> &'static str {
        bae_model::schema::photo::PHOTO_KINDS[self as usize]
    }

    pub fn parse(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.token() == token)
    }

    /// Whether it has layers in it.
    pub fn is_group(self) -> bool {
        matches!(
            self,
            LayerKind::Group | LayerKind::Artboard | LayerKind::Frame
        )
    }
}

/// A layer as the Layers panel shows it and as it blends.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub path: PrimPath,
    /// Empty: nobody gave it one. (What it is called then is for the UI to say.)
    pub name: String,
    pub kind: LayerKind,
    pub visible: bool,
    pub background: bool,
    /// 0–1.
    pub opacity: f64,
    pub fill_opacity: f64,
    /// One of `bae_model::schema::photo::PHOTO_BLEND`.
    pub blend: String,
    /// The layer whose outline it is clipped to ([`layers`]).
    pub clipped: Option<PrimPath>,
    pub mask: Option<PrimPath>,
    pub vector_mask: Option<PrimPath>,
    pub adjust: Option<PrimPath>,
    /// The first is done first.
    pub filters: Vec<PrimPath>,
}

/// The layer at `path`; what it is clipped to is not said ([`layers`]).
pub fn layer(stage: &Stage, path: &PrimPath) -> Option<Layer> {
    let view = stage.prim(path)?;
    if !view.is_a(&PrimType::PHOTO_LAYER) {
        return None;
    }
    let kind = view.value("kind").and_then(Value::as_str);
    let kind = kind.and_then(LayerKind::parse).unwrap_or_default();
    let part_ = |attr| (number(&view, attr, 100.0) / 100.0).clamp(0.0, 1.0);
    let blend = view.value("blend_mode").and_then(Value::as_str);
    let or = match kind {
        LayerKind::Group | LayerKind::Artboard => "pass_through",
        _ => "normal",
    };
    let filters = path.child(FILTERS).map(|f| stage.children(&f));
    let mut filters = filters.unwrap_or_default();
    filters.retain(|f| is(stage, f, &PrimType::EFFECT));
    Some(Layer {
        name: string(&view, "name").unwrap_or_default(),
        visible: boolean(&view, "visible", true),
        background: boolean(&view, "background", false),
        opacity: part_("transform:opacity"),
        fill_opacity: part_("fill_opacity"),
        blend: blend.unwrap_or(or).to_owned(),
        clipped: None,
        mask: part(stage, path, MASK, &PrimType::PHOTO_MASK),
        vector_mask: part(stage, path, VECTOR_MASK, &PrimType::PHOTO_PATH),
        adjust: part(stage, path, ADJUST, &PrimType::EFFECT),
        filters,
        kind,
        path: path.clone(),
    })
}

/// The layers in `within`, a photo document, a group or an artboard: the topmost first.
pub fn layers(stage: &Stage, within: &PrimPath) -> Vec<Layer> {
    let top = is(stage, within, &PrimType::PHOTO).then(|| within.child(LAYERS));
    let within = match top {
        Some(Ok(folder)) => folder,
        _ => within.clone(),
    };
    layers_in(stage, &within)
}

/// [`layers`] of the folder of a document's layers, or of a group.
pub(crate) fn layers_in(stage: &Stage, within: &PrimPath) -> Vec<Layer> {
    let mut layers = Vec::new();
    seen_in(stage, within, &mut layers);
    clip(stage, &mut layers);
    layers
}

/// What is in a group that was ungrouped is seen where the group was.
fn seen_in(stage: &Stage, within: &PrimPath, to: &mut Vec<Layer>) {
    for path in stage.children(within) {
        match is_dissolved(stage, &path) {
            true => seen_in(stage, &path, to),
            false => to.extend(layer(stage, &path)),
        }
    }
}

fn is_dissolved(stage: &Stage, path: &PrimPath) -> bool {
    let view = stage.prim(path).filter(|v| v.is_a(&PrimType::PHOTO_LAYER));
    view.is_some_and(|v| boolean(&v, "dissolved", false))
}

/// What the layer `path` is seen in, and what it is there: itself, or a group in it that was
/// ungrouped.
pub(crate) fn home(stage: &Stage, path: &PrimPath) -> (PrimPath, PrimPath) {
    let mut own = path.clone();
    loop {
        let within = own.parent().unwrap_or_else(PrimPath::root);
        if !is_dissolved(stage, &within) {
            return (within, own);
        }
        own = within;
    }
}

/// All layers of a photo document, the topmost first, what is in a group after it.
pub fn all_layers(stage: &Stage, photo: &PrimPath) -> Vec<Layer> {
    fn add(stage: &Stage, within: &PrimPath, to: &mut Vec<Layer>) {
        for layer in layers(stage, within) {
            let group = layer.kind.is_group().then(|| layer.path.clone());
            to.push(layer);
            if let Some(group) = group {
                add(stage, &group, to);
            }
        }
    }
    let mut all = Vec::new();
    add(stage, photo, &mut all);
    all
}

/// Says of each of these, the topmost first, what it is clipped to: the layer it names, if that is
/// one of them and below it. So is everything between the two, as in Photoshop a layer that is
/// moved in there. (Photoshop 27.3.1, PS-CLIP-001 to 009.)
fn clip(stage: &Stage, layers: &mut [Layer]) {
    let last = layers.len();
    // From the bottom up.
    let place = |up: usize| last - 1 - up;
    let mut at: HashMap<PrimPath, usize> = HashMap::default();
    let mut to: Vec<Option<usize>> = Vec::with_capacity(last);
    for up in 0..last {
        let path = &layers[place(up)].path;
        let named = stage.prim(path).and_then(|v| match v.value("clip_to") {
            Some(Value::PrimRef(to)) => at.get(to).copied(),
            _ => None,
        });
        to.push(named);
        at.insert(path.clone(), up);
    }
    let mut base = 0;
    while base < last {
        // What is clipped to one of the group is clipped to its lowest.
        let mut end = base;
        for up in base + 1..last {
            if to[up].is_some_and(|to| (base..=end).contains(&to)) {
                end = up;
            }
        }
        let path = layers[place(base)].path.clone();
        for up in base + 1..=end {
            layers[place(up)].clipped = Some(path.clone());
        }
        base = end + 1;
    }
}

/// The photo document `path` is, or is in.
pub fn photo_of(stage: &Stage, path: &PrimPath) -> Option<PrimPath> {
    let mut at = Some(path.clone());
    while let Some(path) = at {
        if is(stage, &path, &PrimType::PHOTO) {
            return Some(path);
        }
        at = path.parent();
    }
    None
}

/// What a layer of a comp, a clip or a smart object shows whose `source` is a photo document or
/// one of its layers.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub photo: PhotoInfo,
    /// Only this layer or group of it; none: all of it.
    pub layer: Option<PrimPath>,
    /// The part of the document: the canvas, or an artboard's.
    pub origin: [i32; 2],
    pub size: [u32; 2],
}

/// `None`: `source` is something else.
pub fn shown(stage: &Stage, source: &PrimPath) -> Option<Shown> {
    let view = stage.prim(source)?;
    let of_layer = view.is_a(&PrimType::PHOTO_LAYER);
    if !of_layer && !view.is_a(&PrimType::PHOTO) {
        return None;
    }
    let photo = photo_info(stage, &photo_of(stage, source)?)?;
    let (mut origin, mut size) = (photo.origin, photo.size);
    if view.value("kind").and_then(Value::as_str) == Some("artboard") {
        origin = whole(point(&view, "position"));
        if view.value("board:size").is_some() {
            size = point(&view, "board:size").map(|v| v.clamp(1.0, f64::from(MAX_SIDE)) as u32);
        }
    }
    Some(Shown {
        photo,
        layer: of_layer.then(|| source.clone()),
        origin,
        size,
    })
}
