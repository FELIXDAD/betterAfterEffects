//! What a layer of a comp or a clip shows whose `source` is a drawing (of the Illustrator
//! workspace), one of its artboards or one of its layers: an artboard, and nothing beyond it. Or
//! a photo document (of the Photoshop workspace), one of its layers or groups ([`photo`]).

use crate::{PrimPath, PrimType, PrimView, Stage, Value};

/// Of who shows a drawing or one of its layers: which artboard. None, and where that is gone: the
/// first one.
pub const BOARD: &str = "art:board";

/// The folder of a drawing its artboards are in.
pub const BOARDS: &str = "artboards";

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub drawing: PrimPath,
    pub board: PrimPath,
    /// Its top left corner in the drawing, and its size; a point is a pixel.
    pub origin: [f64; 2],
    pub size: [f64; 2],
}

fn point(view: &PrimView<'_>, attr: &str) -> Option<[f64; 2]> {
    match view.value(attr)? {
        Value::Vec2(v) => Some(*v),
        _ => None,
    }
}

/// The drawing, a board or just the named subtree of artwork.
pub fn is_art(view: &PrimView<'_>) -> bool {
    view.prim_type().is_some_and(|kind| {
        [
            PrimType::DRAWING,
            PrimType::ARTBOARD,
            PrimType::ART_LAYER,
            PrimType::ART_GROUP,
            PrimType::ART_PATH,
            PrimType::ART_TEXT,
            PrimType::ART_IMAGE,
            PrimType::ART_INSTANCE,
            PrimType::ART_MESH,
        ]
        .contains(kind)
    })
}

/// Whether a project item can be shown as its own still image.
pub fn is_still(view: &PrimView<'_>) -> bool {
    view.is_a(&PrimType::PHOTO) || view.is_a(&PrimType::PHOTO_LAYER) || is_art(view)
}

/// `None`: `source` is something else. `board`: [`BOARD`] of who shows it.
pub fn shown(stage: &Stage, source: &PrimPath, board: Option<&PrimPath>) -> Option<Shown> {
    let view = stage.prim(source)?;
    if !is_art(&view) {
        return None;
    }
    let is = |path: &PrimPath, kind: &PrimType| stage.prim(path).is_some_and(|v| v.is_a(kind));
    let mut drawing = Some(source.clone());
    while let Some(path) = &drawing
        && !is(path, &PrimType::DRAWING)
    {
        drawing = path.parent();
    }
    let drawing = drawing?;
    let mut boards = stage.children(&drawing.child(BOARDS).ok()?);
    boards.retain(|b| is(b, &PrimType::ARTBOARD));
    let own = view.is_a(&PrimType::ARTBOARD).then_some(source);
    let board = own.or(board).filter(|b| boards.contains(b));
    let board = board.or(boards.first())?.clone();
    let view = stage.prim(&board)?;
    Some(Shown {
        origin: point(&view, "origin").unwrap_or_default(),
        size: point(&view, "size").unwrap_or([1920.0, 1080.0]),
        drawing,
        board,
    })
}

/// Of who shows a layer of a photo document: what of it ([`Take`]).
pub const TAKE: &str = "photo:take";

/// The values of [`TAKE`].
pub const TAKES: &[&str] = &["look", "content"];

/// What of a layer of a photo document is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Take {
    /// As it is seen there: with its mask, its styles and its opacity.
    #[default]
    Look,
    /// Its pixels as far as its mask lets them, also those beyond the canvas: what After Effects
    /// has of a layer. Who shows them does the rest.
    Content,
}

impl Take {
    pub fn of(view: &PrimView<'_>) -> Self {
        match view.value(TAKE).and_then(Value::as_str) {
            Some("content") => Take::Content,
            _ => Take::Look,
        }
    }
}

/// Of who shows a photo document or a layer of it: where its own corner is in the document, and
/// how large it is (none: the canvas). A layer that was imported at its own size has effects, masks
/// and an anchor point which count from there.
pub const CORNER: &str = "photo:corner";
pub const SIZE: &str = "photo:size";

/// The largest canvas of a photo document, either way (Photoshop's).
pub const MAX_CANVAS: u32 = 300_000;

/// What is shown of a photo document.
#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    pub photo: PrimPath,
    /// Only this layer or group of it; none: all of it.
    pub layer: Option<PrimPath>,
    /// The part of the document: the canvas, or that of the artboard which is shown.
    pub origin: [i32; 2],
    pub size: [u32; 2],
}

impl Photo {
    /// As `who` shows it ([`CORNER`], [`SIZE`]).
    pub fn seen_by(mut self, who: &PrimView<'_>) -> Self {
        if let Some(corner) = point(who, CORNER) {
            self.origin = whole(corner);
        }
        if let Some(size) = point(who, SIZE) {
            self.size = size.map(side);
        }
        self
    }
}

fn whole(v: [f64; 2]) -> [i32; 2] {
    match v.iter().all(|v| v.is_finite()) {
        true => v.map(|v| v.round() as i32),
        false => [0; 2],
    }
}

fn side(v: f64) -> u32 {
    match v.is_finite() {
        true => v.clamp(1.0, f64::from(MAX_CANVAS)) as u32,
        false => 1,
    }
}

/// `None`: `source` is something else.
pub fn photo(stage: &Stage, source: &PrimPath) -> Option<Photo> {
    let view = stage.prim(source)?;
    let of_layer = view.is_a(&PrimType::PHOTO_LAYER);
    if !of_layer && !view.is_a(&PrimType::PHOTO) {
        return None;
    }
    let is = |path: &PrimPath| (stage.prim(path)).is_some_and(|v| v.is_a(&PrimType::PHOTO));
    let photo = std::iter::successors(Some(source.clone()), PrimPath::parent).find(is)?;
    let of = stage.prim(&photo)?;
    let number = |attr: &str, or: f64| match of.value(attr) {
        Some(Value::Float(v)) if v.is_finite() => *v,
        Some(Value::Int(v)) => *v as f64,
        _ => or,
    };
    let mut origin = whole(point(&of, "origin").unwrap_or_default());
    let mut size = [
        side(number("width", 1920.0)),
        side(number("height", 1080.0)),
    ];
    if view.value("kind").and_then(Value::as_str) == Some("artboard") {
        origin = whole(point(&view, "position").unwrap_or_default());
        if let Some(own) = point(&view, "board:size") {
            size = own.map(side);
        }
    }
    Some(Photo {
        photo,
        layer: of_layer.then(|| source.clone()),
        origin,
        size,
    })
}

/// The size of the still that `item` is, where it is a drawing, a photo document or a part of one.
pub fn still(stage: &Stage, item: &PrimPath) -> Option<[f64; 2]> {
    let drawing = || Some(shown(stage, item, None)?.size);
    drawing().or_else(|| Some(photo(stage, item)?.size.map(f64::from)))
}
