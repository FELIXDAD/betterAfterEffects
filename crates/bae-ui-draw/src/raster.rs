//! Object ▸ Rasterize: what is selected becomes a picture of itself. It is drawn on another thread,
//! into a file beside the project, and takes the place of the objects when it is there.
// Covers in part: `ai:menu/Rasterize 8 menu item`: RGB and grey, no inks and no bitmaps, no clipping mask; not compared with Illustrator in a window yet

use bae_draw::commands::in_order;
use bae_interop_ai::export::{DrawnPage, Pages, drawn};
use bae_model::PrimPath;
use bae_ui::files::ProjectFile;
use bae_ui::{Invocation, PanelContext};
use serde_json::{Map, Value as Json, json};

use crate::canvas::sources::CanvasSources;
use crate::export::{MOST, png};
use crate::i18n::tr;
use crate::open::{aside, folder};
use crate::state;

const DIALOG: &str = "ai.rasterize";
/// What the table says that OK runs; what that is; and what the thread has done then.
pub const ASKED: &str = "art.rasterize";
pub const RUN: &str = "draw.rasterize";
pub const PUT: &str = "draw.put_raster";

pub fn is_missing(window: &str, control: &str) -> bool {
    window == DIALOG && ["antialias", "clip", "spot"].contains(&control)
}

pub fn has_choice(window: &str, control: &str, choice: &str) -> bool {
    window != DIALOG || control != "space" || ["rgb", "gray"].contains(&choice)
}

pub fn runs(values: Map<String, Json>, selection: &[PrimPath]) -> Option<Invocation> {
    let mut params = Json::Object(values);
    params["objects"] = json!(selection);
    (!selection.is_empty()).then(|| Invocation::with_params(RUN, params))
}

/// [`RUN`].
pub fn start(cx: &mut PanelContext<'_>, params: &Json) {
    let objects = params.get("objects").cloned().unwrap_or_default();
    let Ok(objects) = serde_json::from_value::<Vec<PrimPath>>(objects) else {
        return;
    };
    let objects = in_order(cx.stage, objects);
    let shared = state::of(cx.resources);
    let drawing = shared.lock().drawing(cx.stage);
    let within = objects.first().and_then(PrimPath::parent);
    let (Some(drawing), Some(within)) = (drawing, within) else {
        return;
    };
    let text = |id: &str| params.get(id).and_then(Json::as_str).unwrap_or_default();
    let number = |id: &str| params.get(id).and_then(Json::as_f64);
    let ppi = match text("ppi") {
        "other" => number("other_ppi").unwrap_or(300.0),
        "document" => {
            let view = cx.stage.prim(&drawing);
            let own = view.and_then(|v| v.value("raster:resolution")?.as_f64());
            own.unwrap_or(300.0)
        }
        ppi => ppi.parse().unwrap_or(300.0),
    };
    let ground = (text("background") == "white").then_some([255; 3]);
    let (gray, around) = (text("space") == "gray", number("around").unwrap_or(0.0));
    let project = cx.resources.get::<ProjectFile>().cloned();
    let path = project.as_ref().and_then(ProjectFile::get);
    let into = folder(path.as_deref(), std::path::Path::new("Rasterized"));
    let stage = cx.stage.reading_copy();
    aside(cx.resources, "rasterize", move |actions| {
        let sources = CanvasSources::new(project.unwrap_or_default());
        let pages = Pages::Objects(objects.clone());
        let Some(page) = drawn(&stage, &drawing, &sources, &pages).pop() else {
            return Ok(());
        };
        let wrong = |e: String| tr("It could not be rasterized: {why}").replace("{why}", &e);
        let made = made(page, ppi / 72.0, ground, gray, around).map_err(wrong)?;
        let picture = png(&made.pixels, made.size, ppi).map_err(|e| wrong(e.to_string()))?;
        std::fs::create_dir_all(&into).map_err(|e| wrong(e.to_string()))?;
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&picture, &mut hash);
        let name = format!("{:016x}.png", std::hash::Hasher::finish(&hash));
        let file = into.join(name);
        std::fs::write(&file, picture).map_err(|e| wrong(e.to_string()))?;
        let picture = json!({
            "file": file,
            "at": made.at,
            "size": made.size.map(|v| f64::from(v) * 72.0 / ppi),
            "pixels": made.size,
        });
        let params = json!({"within": within, "pictures": [picture], "instead_of": objects});
        actions.send(Invocation::with_params(PUT, params));
        Ok(())
    });
}

struct Made {
    pixels: Vec<u8>,
    size: [u32; 2],
    at: [f64; 2],
}

/// `page` with `around` more points on each side, `scale` pixels a point.
fn made(
    mut page: DrawnPage,
    scale: f64,
    ground: Option<[u8; 3]>,
    gray: bool,
    around: f64,
) -> Result<Made, String> {
    if around > 0.0 {
        let by = bae_vector::kurbo::Affine::translate((around, around));
        page.scene
            .items
            .iter_mut()
            .for_each(|item| bae_draw::scene::place_item(item, by));
        page.size = page.size.map(|v| v + 2.0 * around);
        page.at = page.at.map(|v| v - around);
    }
    let size = page.size.map(|v| (v * scale - 1e-6).ceil().max(1.0));
    let sides = size.iter().all(|v| *v <= f64::from(u16::MAX));
    if !sides || size[0] * size[1] > MOST {
        return Err(tr("it would be too large; choose a lower resolution").to_owned());
    }
    let size = size.map(|v| v as u32);
    let mut pixels = page.pixels(scale, size, ground);
    if gray {
        for [r, g, b, _] in pixels.as_chunks_mut::<4>().0 {
            let light = 0.299 * f64::from(*r) + 0.587 * f64::from(*g) + 0.114 * f64::from(*b);
            let light = light.round() as u8;
            (*r, *g, *b) = (light, light, light);
        }
    }
    Ok(Made {
        pixels,
        size,
        at: page.at,
    })
}

/// [`PUT`].
pub fn put(cx: &mut PanelContext<'_>, params: &Json) {
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    state.select(Vec::new());
    state.select_new_after(cx.stage);
    cx.invoke_with("art.place", params.clone());
}

pub const ZH: &[(&str, &str)] = &[("It could not be rasterized: {why}", "栅格化没有成功：{why}")];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use bae_draw::query;
    use bae_model::Value;

    #[test]
    fn a_picture_takes_the_place_of_objects() {
        let red = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", Value::Color([1.0, 0.0, 0.0, 1.0])),
        ];
        let mut desk = Desk::new(vec![
            rectangle([100.0, 100.0, 10.0, 10.0], &[]),
            rectangle([20.0, 30.0, 40.0, 20.0], &red),
            rectangle([200.0, 100.0, 10.0, 10.0], &[]),
        ]);
        let art = desk.objects[1].clone();
        let sources = CanvasSources::default();
        let pages = Pages::Objects(vec![art.clone()]);
        let page = drawn(&desk.stage, &desk.drawing, &sources, &pages).remove(0);
        let made = made(page, 2.0, None, true, 1.0).unwrap();
        assert_eq!((made.size, made.at), ([84, 44], [19.0, 29.0]));
        let pixel = |x: usize, y: usize| &made.pixels[(y * 84 + x) * 4..][..4];
        assert_eq!(
            (pixel(0, 0), pixel(40, 20)),
            (&[0, 0, 0, 0][..], &[76, 76, 76, 255][..])
        );
        let file = std::env::temp_dir().join(format!("bai-raster-{}.png", std::process::id()));
        std::fs::write(&file, png(&made.pixels, made.size, 144.0).unwrap()).unwrap();
        let layer = art.parent().unwrap();
        let picture = json!({"file": file, "at": made.at, "size": [42, 22], "pixels": made.size});
        let params = json!({"within": layer, "pictures": [picture], "instead_of": [art]});
        desk.go(|cx| put(cx, &params));
        let all = query::artwork(&desk.stage, &layer);
        assert_eq!((all.len(), desk.stage.has_prim(&art)), (3, false));
        // It lies between the two others, and is selected.
        assert_eq!((&all[0], &all[2]), (&desk.objects[0], &desk.objects[2]));
        assert_eq!(desk.state.lock().selection(&desk.stage), [all[1].clone()]);
        desk.undo();
        assert_eq!(query::artwork(&desk.stage, &layer), desk.objects);
        let _ = std::fs::remove_file(file);
    }
}
