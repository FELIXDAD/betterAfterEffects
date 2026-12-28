//! Small pictures of layers and objects, for the Layers panel, and of symbols, brushes and graphic
//! styles. They are made on another thread once nothing has changed for a moment, and again only
//! where something looks otherwise.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_draw::scene::Painter;
use bae_interop_ai::export::{DrawnPage, Pages, drawn};
use bae_model::{PrimPath, PrimType};
use bae_ui::PanelContext;
use bae_ui::files::ProjectFile;
use egui::{ColorImage, TextureHandle, TextureOptions, Ui};
use parking_lot::Mutex;

use crate::canvas::sources::CanvasSources;

/// Nothing is made until the project is as it is for so long.
const CALM: Duration = Duration::from_millis(250);
/// More than these are not kept.
const MOST: usize = 2000;

#[derive(Clone, Default)]
pub struct Previews(Arc<Mutex<All>>);

#[derive(Default)]
struct All {
    pictures: HashMap<PrimPath, Kept>,
    /// The state of the project that is shown, and since when.
    revision: u64,
    since: Option<Instant>,
    /// Those of which nobody knows yet how they look now.
    asked: Vec<PrimPath>,
    busy: bool,
    /// The files that were read stay with it: with the project they are of.
    sources: Option<CanvasSources>,
}

#[derive(Default)]
struct Kept {
    picture: Option<TextureHandle>,
    /// What is drawn in it.
    hash: u64,
    /// The last state of the project it was looked at, or asked for in.
    seen: Option<u64>,
}

impl Previews {
    /// The picture of `art`, maybe one of a moment ago. Asked for whenever it is drawn.
    pub fn get(&self, cx: &PanelContext<'_>, art: &PrimPath) -> Option<TextureHandle> {
        let mut all = self.0.lock();
        let revision = cx.stage.revision();
        if all.revision != revision || all.since.is_none() {
            (all.revision, all.since) = (revision, Some(Instant::now()));
            all.asked.clear();
        }
        let kept = all.pictures.entry(art.clone()).or_default();
        let picture = kept.picture.clone();
        if kept.seen != Some(revision) {
            kept.seen = Some(revision);
            all.asked.push(art.clone());
        }
        picture
    }

    /// Has those made that were asked for, `side` points large; once a frame, after them.
    pub fn make(&self, ui: &Ui, cx: &PanelContext<'_>, drawing: &PrimPath, side: f32) {
        let mut all = self.0.lock();
        if all.asked.is_empty() || all.busy {
            return;
        }
        let ctx = ui.ctx().clone();
        let calm = all.since.map_or(CALM, |since| since.elapsed());
        if calm < CALM {
            ctx.request_repaint_after(CALM - calm);
            return;
        }
        all.busy = true;
        let asked = std::mem::take(&mut all.asked);
        let project = cx.resources.get::<ProjectFile>().cloned();
        let sources = all.sources.take();
        let sources = sources.unwrap_or_else(|| CanvasSources::new(project.unwrap_or_default()));
        let known: HashMap<PrimPath, u64> = asked
            .iter()
            .filter_map(|art| Some((art.clone(), all.pictures.get(art)?.hash)))
            .collect();
        drop(all);
        let (stage, drawing) = (cx.stage.reading_copy(), drawing.clone());
        let most = f64::from(side * ctx.pixels_per_point());
        let own = self.0.clone();
        let work = move || {
            bae_gpu::warm_up::lower_priority();
            for art in asked {
                let is = |t: &PrimType| stage.prim(&art).is_some_and(|v| v.is_a(t));
                let is_sample = is(&PrimType::BRUSH) || is(&PrimType::GRAPHIC_STYLE);
                let page = if is_sample {
                    let painter = Painter::new(&stage, &drawing, &sources);
                    let sample = match is(&PrimType::BRUSH) {
                        true => painter.brush_sample(&art),
                        false => painter.style_sample(&art),
                    };
                    sample.map(|(scene, size)| DrawnPage {
                        name: String::new(),
                        scene,
                        size,
                        at: [0.0; 2],
                    })
                } else {
                    // (A symbol is what is in it, and so is a mask.)
                    let inside = is(&PrimType::SYMBOL) || is(&PrimType::ART_MASK);
                    let of = match inside {
                        true => bae_draw::query::artwork(&stage, &art),
                        false => vec![art.clone()],
                    };
                    if of.is_empty() {
                        continue;
                    }
                    drawn(&stage, &drawing, &sources, &Pages::Objects(of)).pop()
                };
                let hash = page
                    .as_ref()
                    .map_or(0, |page| page.scene.content_hash() | 1);
                if known.get(&art) == Some(&hash) {
                    continue;
                }
                let picture = page.map(|page| {
                    let scale = most / page.size[0].max(page.size[1]).max(1e-3);
                    let size = page.size.map(|v| (v * scale).round().max(1.0) as u32);
                    // (Illustrator has them on light grey: most are dark.)
                    let ground = is_sample.then_some([227; 3]);
                    let pixels = page.pixels(scale, size, ground);
                    let size = size.map(|v| v as usize);
                    let image = ColorImage::from_rgba_unmultiplied(size, &pixels);
                    ctx.load_texture("artwork", image, TextureOptions::LINEAR)
                });
                let mut all = own.lock();
                if let Some(kept) = all.pictures.get_mut(&art) {
                    (kept.picture, kept.hash) = (picture, hash);
                }
            }
            let mut all = own.lock();
            all.busy = false;
            all.sources = Some(sources);
            let revision = all.revision;
            if all.pictures.len() > MOST {
                all.pictures.retain(|_, kept| kept.seen == Some(revision));
            }
            drop(all);
            ctx.request_repaint();
        };
        let spawned = std::thread::Builder::new()
            .name("bae-draw-previews".into())
            .spawn(work);
        if let Err(e) = spawned {
            tracing::warn!("pictures of layers: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use bae_model::Value;

    /// Made once nothing changes, kept while it looks the same, and made again when it does not.
    #[test]
    fn a_picture_is_made_when_all_is_calm() {
        let red = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", Value::Color([1.0, 0.0, 0.0, 1.0])),
        ];
        let mut desk = Desk::new(vec![rectangle([0.0, 0.0, 40.0, 20.0], &red)]);
        let art = desk.objects[0].clone();
        let previews = Previews::default();
        let ctx = egui::Context::default();
        let drawing = desk.drawing.clone();
        let look = |desk: &mut Desk| {
            let mut picture = None;
            let input = egui::RawInput::default();
            let mut out = ctx.run_ui(input, |ui| {
                desk.go(|cx| {
                    picture = previews.get(cx, &art);
                    previews.make(ui, cx, &drawing, 20.0);
                });
            });
            out.textures_delta.clear();
            picture
        };
        let wait = |desk: &mut Desk, was: Option<egui::TextureId>| {
            for _ in 0..200 {
                let now = look(desk).map(|p| (p.id(), p.size()));
                if now.is_some_and(|(id, _)| Some(id) != was) {
                    return now;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            None
        };
        assert!(look(&mut desk).is_none());
        let (first, size) = wait(&mut desk, None).unwrap();
        assert_eq!(size, [20, 10]);
        // Another name is another state of the project, and the same picture.
        let name = serde_json::json!({"objects": [art], "name": "other"});
        desk.go(|cx| cx.invoke_with("art.update", name));
        look(&mut desk);
        std::thread::sleep(CALM + Duration::from_millis(50));
        look(&mut desk);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(look(&mut desk).map(|p| p.id()), Some(first));
        let wide = serde_json::json!({"objects": [art], "scale": [50.0, 100.0]});
        desk.go(|cx| cx.invoke_with("art.transform", wide));
        let (_, size) = wait(&mut desk, Some(first)).unwrap();
        assert_eq!(size, [20, 20]);
    }
}
