//! A drawing as other programs read it: its artboards, or some of its artwork, on pages.

use bae_draw::query;
use bae_draw::scene::{self, Painter, Sources};
use bae_draw::{commands::in_order, place};
use bae_model::{PrimPath, Stage, Value};
use bae_vector::VectorScene;
use bae_vector::kurbo::{Affine, Rect};

use crate::doc::{AiDocument, AiLayer, Artboard};
use crate::flat;

/// What of a drawing is on the pages.
#[derive(Clone, Debug, PartialEq)]
pub enum Pages {
    /// A page for each of these artboards.
    Artboards(Vec<PrimPath>),
    /// One page as large as these objects are together; without any, as all artwork is.
    Objects(Vec<PrimPath>),
}

/// A page to be drawn: what is on it, from its top left corner on, and its size in points.
#[derive(Clone, Debug, Default)]
pub struct DrawnPage {
    pub name: String,
    pub scene: VectorScene,
    pub size: [f64; 2],
}

struct Page {
    name: String,
    area: Rect,
    /// Topmost first.
    objects: Vec<PrimPath>,
}

fn name_of(stage: &Stage, path: &PrimPath) -> String {
    let view = stage.prim(path);
    let name = view.as_ref().and_then(|v| v.value("name")?.as_str());
    name.unwrap_or_default().to_owned()
}

/// From the coordinates `path` is in to the drawing's.
fn within(stage: &Stage, path: &PrimPath) -> Affine {
    let parent = path.parent().map(|p| place::in_drawing(stage, &p));
    parent.unwrap_or(Affine::IDENTITY)
}

fn pages(painter: &Painter<'_>, stage: &Stage, drawing: &PrimPath, what: &Pages) -> Vec<Page> {
    let layers = query::layers(stage, drawing);
    match what {
        Pages::Artboards(boards) => {
            let boards = boards.iter().filter_map(|b| query::artboard_info(stage, b));
            let page = |board: query::ArtboardInfo| Page {
                name: board.name,
                area: {
                    let ([x, y], [w, h]) = (board.origin, board.size);
                    Rect::new(x, y, x + w, y + h)
                },
                objects: layers.clone(),
            };
            boards.map(page).collect()
        }
        Pages::Objects(objects) => {
            let objects = match objects.is_empty() {
                true => layers,
                false => in_order(stage, objects.clone()),
            };
            let one = |o: &PrimPath| scene::bounds(&painter.art(o, within(stage, o)));
            let area = objects.iter().filter_map(one).reduce(|a, b| a.union(b));
            // (Nothing that is seen is no page.)
            area.into_iter()
                .map(|area| Page {
                    name: String::new(),
                    area,
                    objects: objects.clone(),
                })
                .collect()
        }
    }
}

/// The pages as a document for the writers of PDF and SVG. Texts are the outlines of their letters.
pub fn document(
    stage: &Stage,
    drawing: &PrimPath,
    sources: &dyn Sources,
    what: &Pages,
) -> AiDocument {
    let painter = Painter::new(stage, drawing, sources);
    let board = |page: Page| {
        let to = Affine::translate(-page.area.origin().to_vec2());
        let layer = |path: &PrimPath| {
            let view = stage.prim(path)?;
            let is = |attr: &str, on: bool| match view.value(attr) {
                Some(Value::Bool(is)) => *is,
                _ => on,
            };
            let mut layer = AiLayer::new(name_of(stage, path));
            (layer.visible, layer.locked) = (is("visible", true), is("locked", false));
            let items = painter.art(path, to * within(stage, path));
            layer.items = flat::objects(&items, Default::default());
            Some(layer)
        };
        Artboard {
            name: page.name,
            origin: [page.area.x0, page.area.y0],
            size: [page.area.width(), page.area.height()],
            layers: page.objects.iter().filter_map(layer).collect(),
        }
    };
    let all = pages(&painter, stage, drawing, what).into_iter();
    AiDocument {
        name: name_of(stage, drawing),
        artboards: all.map(board).collect(),
        ..AiDocument::default()
    }
}

/// The pages to be drawn as pictures.
pub fn drawn(
    stage: &Stage,
    drawing: &PrimPath,
    sources: &dyn Sources,
    what: &Pages,
) -> Vec<DrawnPage> {
    let painter = Painter::new(stage, drawing, sources);
    let page = |page: Page| {
        let to = Affine::translate(-page.area.origin().to_vec2());
        let below = page.objects.iter().rev();
        let items = below.flat_map(|o| painter.art(o, to * within(stage, o)));
        DrawnPage {
            name: page.name,
            scene: VectorScene {
                items: items.collect(),
            },
            size: [page.area.width(), page.area.height()],
        }
    };
    let all = pages(&painter, stage, drawing, what).into_iter();
    all.map(page).collect()
}
