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
    /// The same with what is printed around them.
    WithBleed(Vec<PrimPath>),
    /// One page as large as these objects are together; without any, as all artwork is.
    Objects(Vec<PrimPath>),
}

/// A page to be drawn: what is on it, from its top left corner on, and its size in points.
#[derive(Clone, Debug, Default)]
pub struct DrawnPage {
    pub name: String,
    pub scene: VectorScene,
    pub size: [f64; 2],
    /// Its top left corner in the drawing.
    pub at: [f64; 2],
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

/// Left, top, right and bottom.
fn bleed(stage: &Stage, drawing: &PrimPath) -> [f64; 4] {
    let view = stage.prim(drawing);
    ["left", "top", "right", "bottom"].map(|side| {
        let value = view
            .as_ref()
            .and_then(|v| v.value(&format!("bleed_{side}"))?.as_f64());
        value.unwrap_or(0.0)
    })
}

/// From the coordinates `path` is in to the drawing's.
fn within(stage: &Stage, path: &PrimPath) -> Affine {
    let parent = path.parent().map(|p| place::in_drawing(stage, &p));
    parent.unwrap_or(Affine::IDENTITY)
}

fn pages(painter: &Painter<'_>, stage: &Stage, drawing: &PrimPath, what: &Pages) -> Vec<Page> {
    let layers = query::layers(stage, drawing);
    match what {
        Pages::Artboards(boards) | Pages::WithBleed(boards) => {
            let bleed = match what {
                Pages::WithBleed(_) => bleed(stage, drawing),
                _ => [0.0; 4],
            };
            let boards = boards.iter().filter_map(|b| query::artboard_info(stage, b));
            let page = |board: query::ArtboardInfo| Page {
                name: board.name,
                area: {
                    let ([x, y], [w, h]) = (board.origin, board.size);
                    let [left, top, right, bottom] = bleed;
                    Rect::new(x - left, y - top, x + w + right, y + h + bottom)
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
            at: [page.area.x0, page.area.y0],
        }
    };
    let all = pages(&painter, stage, drawing, what).into_iter();
    all.map(page).collect()
}

#[cfg(feature = "render")]
impl DrawnPage {
    /// It on `size` pixels, `scale` for a point, made without a graphics card: rows of red, green,
    /// blue and opacity. `ground`: what is under it; `None`: nothing.
    pub fn pixels(&self, scale: f64, size: [u32; 2], ground: Option<[u8; 3]>) -> Vec<u8> {
        raster(&self.scene, Affine::scale(scale), size, |part| {
            for pixel in part {
                *pixel = settled(*pixel, ground);
            }
        })
    }
}

/// `scene` drawn on `size` pixels by `to`, without a graphics card: premultiplied.
#[cfg(feature = "render")]
pub(crate) fn premultiplied(scene: &VectorScene, to: Affine, size: [u32; 2]) -> Vec<u8> {
    raster(scene, to, size, |_| {})
}

/// The same, each part of it as `finish` leaves it.
#[cfg(feature = "render")]
fn raster(
    scene: &VectorScene,
    to: Affine,
    size: [u32; 2],
    finish: impl Fn(&mut [[u8; 4]]) + Sync,
) -> Vec<u8> {
    let [wide, high] = size;
    let row = wide as usize * 4;
    let mut out = vec![0; row * high as usize];
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    // (Each part goes through all of the scene.)
    let rows = (high as usize).div_ceil(threads.min(8)).max(64);
    std::thread::scope(|all| {
        for (i, part) in out.chunks_mut(rows * row).enumerate() {
            let finish = &finish;
            all.spawn(move || {
                let tall = part.len() / row;
                let to = Affine::translate((0.0, -((i * rows) as f64))) * to;
                let (w, h) = (wide as u16, tall as u16);
                let mut ctx = vello_cpu::RenderContext::new(w, h);
                bae_vector::render::draw_cpu(&mut ctx, scene, to);
                ctx.flush();
                let mut pixels = vello_cpu::Pixmap::new(w, h);
                ctx.render(&mut pixels, &mut vello_cpu::Resources::new());
                part.copy_from_slice(pixels.data_as_u8_slice());
                finish(part.as_chunks_mut::<4>().0);
            });
        }
    });
    out
}

/// A premultiplied pixel as files have them.
#[cfg(feature = "render")]
fn settled([r, g, b, a]: [u8; 4], ground: Option<[u8; 3]>) -> [u8; 4] {
    let color = [r, g, b].map(u32::from);
    let part = u32::from(a);
    match ground {
        Some(ground) => {
            let under = |i: usize| color[i] + (u32::from(ground[i]) * (255 - part) + 127) / 255;
            let [r, g, b] = [0, 1, 2].map(|i| under(i).min(255) as u8);
            [r, g, b, 255]
        }
        None if part == 0 => [0; 4],
        None => {
            let [r, g, b] = color.map(|c| ((c * 255 + part / 2) / part).min(255) as u8);
            [r, g, b, a]
        }
    }
}

#[cfg(all(test, feature = "render"))]
mod tests {
    use super::*;

    /// Half of a color over nothing, and over white.
    #[test]
    fn pixels_are_as_files_have_them() {
        assert_eq!(settled([64, 0, 128, 128], None), [128, 0, 255, 128]);
        let white = settled([64, 0, 128, 128], Some([255; 3]));
        assert_eq!(white, [191, 127, 255, 255]);
        assert_eq!(settled([0; 4], None), [0; 4]);
    }
}
