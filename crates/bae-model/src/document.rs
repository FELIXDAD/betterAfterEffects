//! What a layer of a comp or a clip shows whose `source` is a drawing (of the Illustrator
//! workspace), one of its artboards or one of its layers: an artboard, and nothing beyond it.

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

/// `None`: `source` is something else. `board`: [`BOARD`] of who shows it.
pub fn shown(stage: &Stage, source: &PrimPath, board: Option<&PrimPath>) -> Option<Shown> {
    let view = stage.prim(source)?;
    let kinds = [PrimType::DRAWING, PrimType::ARTBOARD, PrimType::ART_LAYER];
    if !kinds.iter().any(|t| view.is_a(t)) {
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
