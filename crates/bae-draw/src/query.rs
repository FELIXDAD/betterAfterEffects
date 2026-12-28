//! What drawings a project has, and what is in them.

use bae_model::{PrimPath, PrimType, PrimView, Stage, Value};

use crate::{ARTBOARDS, LAYERS, MASK};

fn string(view: &PrimView<'_>, attr: &str) -> Option<String> {
    view.value(attr)?.as_str().map(str::to_owned)
}

fn point(view: &PrimView<'_>, attr: &str) -> Option<[f64; 2]> {
    match view.value(attr)? {
        Value::Vec2(v) => Some(*v),
        _ => None,
    }
}

fn is(stage: &Stage, path: &PrimPath, prim_type: &PrimType) -> bool {
    stage.prim(path).is_some_and(|v| v.is_a(prim_type))
}

/// The children of a type in one of a drawing's folders.
fn all(stage: &Stage, drawing: &PrimPath, folder: &str, prim_type: &PrimType) -> Vec<PrimPath> {
    let Ok(folder) = drawing.child(folder) else {
        return Vec::new();
    };
    let mut all = stage.children(&folder);
    all.retain(|p| is(stage, p, prim_type));
    all
}

/// The symbols of a drawing, in the order of its Symbols panel.
pub fn symbols(stage: &Stage, drawing: &PrimPath) -> Vec<PrimPath> {
    all(stage, drawing, crate::SYMBOLS, &PrimType::SYMBOL)
}

/// The graphic styles, in the order of their panel.
pub fn styles(stage: &Stage, drawing: &PrimPath) -> Vec<PrimPath> {
    all(stage, drawing, crate::STYLES, &PrimType::GRAPHIC_STYLE)
}

pub fn is_symbol(stage: &Stage, path: &PrimPath) -> bool {
    is(stage, path, &PrimType::SYMBOL)
}

/// Whether it has artwork that is in no layer, and can be worked on alone: a symbol, or a pattern.
pub fn is_apart(stage: &Stage, path: &PrimPath) -> bool {
    is_symbol(stage, path) || is(stage, path, &PrimType::PATTERN)
}

/// The drawings of the project, wherever they are.
pub fn drawings(stage: &Stage) -> Vec<PrimPath> {
    stage.prims_of(&PrimType::DRAWING).to_vec()
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawingInfo {
    pub path: PrimPath,
    pub name: String,
    /// Its colors are inks (`fill:ink`).
    pub cmyk: bool,
}

pub fn drawing_info(stage: &Stage, drawing: &PrimPath) -> Option<DrawingInfo> {
    let view = stage.prim(drawing).filter(|v| v.is_a(&PrimType::DRAWING))?;
    let mode = view.value("color:mode").and_then(Value::as_str);
    Some(DrawingInfo {
        name: string(&view, "name").unwrap_or_else(|| drawing.name().to_owned()),
        cmyk: mode == Some("cmyk"),
        path: drawing.clone(),
    })
}

/// What its rulers and panels count in: `pt`, `mm` …
pub fn units(stage: &Stage, drawing: &PrimPath) -> String {
    let units = stage.prim(drawing).and_then(|v| string(&v, "units"));
    units.unwrap_or_else(|| "pt".to_owned())
}

/// The artboards in the order of the Artboards panel.
pub fn artboards(stage: &Stage, drawing: &PrimPath) -> Vec<PrimPath> {
    all(stage, drawing, ARTBOARDS, &PrimType::ARTBOARD)
}

/// In points; one is a pixel of a comp.
#[derive(Clone, Debug, PartialEq)]
pub struct ArtboardInfo {
    pub path: PrimPath,
    pub name: String,
    /// Its top left corner in the drawing.
    pub origin: [f64; 2],
    pub size: [f64; 2],
}

pub fn artboard_info(stage: &Stage, artboard: &PrimPath) -> Option<ArtboardInfo> {
    let view = stage.prim(artboard);
    let view = view.filter(|v| v.is_a(&PrimType::ARTBOARD))?;
    Some(ArtboardInfo {
        name: string(&view, "name").unwrap_or_else(|| artboard.name().to_owned()),
        origin: point(&view, "origin").unwrap_or_default(),
        size: point(&view, "size").unwrap_or([1920.0, 1080.0]),
        path: artboard.clone(),
    })
}

/// The top layers, topmost first.
pub fn layers(stage: &Stage, drawing: &PrimPath) -> Vec<PrimPath> {
    all(stage, drawing, LAYERS, &PrimType::ART_LAYER)
}

/// Where artwork is looked for: the layers of a drawing, or `of` itself, which is a part of one.
pub fn roots(stage: &Stage, of: &PrimPath) -> Vec<PrimPath> {
    match is(stage, of, &PrimType::DRAWING) {
        true => layers(stage, of),
        false => vec![of.clone()],
    }
}

/// What is in a layer, group, symbol, pattern or mask, topmost first: artwork, and layers in a
/// layer. A group that was ungrouped is not there; what is in it all the same is, in its place.
pub fn artwork(stage: &Stage, within: &PrimPath) -> Vec<PrimPath> {
    let mut out = Vec::new();
    for path in stage.children(within) {
        let Some(view) = stage.prim(&path) else {
            continue;
        };
        if view.value("dissolved") == Some(&Value::Bool(true)) {
            out.extend(artwork(stage, &path));
        } else if view.prim_type().is_some_and(is_artwork) {
            out.push(path);
        }
    }
    out
}

/// Whether what is in a group is there only to be seen: something of an .ai file that BAI does not
/// make itself. The objects of a blend or a repeat that it makes are edited as any others.
pub fn is_only_shown(group: &PrimView<'_>) -> bool {
    let live = group.value("live:kind").and_then(Value::as_str);
    live.is_some_and(|kind| kind != "none") && crate::made::Made::of(group).is_none()
}

/// Whether prims of this type are drawn where they are. (Not a mask or an effect.)
pub fn is_artwork(prim_type: &PrimType) -> bool {
    [
        PrimType::ART_PATH,
        PrimType::ART_GROUP,
        PrimType::ART_LAYER,
        PrimType::ART_TEXT,
        PrimType::ART_IMAGE,
        PrimType::ART_INSTANCE,
        PrimType::ART_MESH,
    ]
    .contains(prim_type)
}

/// The opacity mask of `art`.
pub fn mask(stage: &Stage, art: &PrimPath) -> Option<PrimPath> {
    let mask = art.child(MASK).ok()?;
    is(stage, &mask, &PrimType::ART_MASK).then_some(mask)
}

pub fn is_mask(stage: &Stage, path: &PrimPath) -> bool {
    is(stage, path, &PrimType::ART_MASK)
}

/// The drawing `path` is, or is in.
pub fn drawing_of(stage: &Stage, path: &PrimPath) -> Option<PrimPath> {
    let mut at = Some(path.clone());
    while let Some(path) = at {
        if is(stage, &path, &PrimType::DRAWING) {
            return Some(path);
        }
        at = path.parent();
    }
    None
}

/// What a layer of a comp or a clip shows whose `source` is a drawing, one of its artboards or
/// one of its layers.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub drawing: PrimPath,
    /// It is as large as this, and shows nothing beyond it.
    pub artboard: ArtboardInfo,
    /// Only this layer of the drawing; none: all of it.
    pub layer: Option<PrimPath>,
}

/// `None`: `source` is something else. `artboard` (`art:board` of who shows it): which of them, if
/// `source` does not say it itself; else, and where that is gone, the first one.
pub fn shown(stage: &Stage, source: &PrimPath, artboard: Option<&PrimPath>) -> Option<Shown> {
    let shown = bae_model::document::shown(stage, source, artboard)?;
    let layer = is(stage, source, &PrimType::ART_LAYER).then(|| source.clone());
    Some(Shown {
        artboard: artboard_info(stage, &shown.board)?,
        drawing: shown.drawing,
        layer,
    })
}
