//! The Image Trace panel, and Object ▸ Image Trace: a picture becomes paths.
// Covers in part: `ai:panel/Adobe Vectorize Panel`, `ai:menu/Adobe Vectorize Panel`: Trace makes paths at once, there is no live tracing and no preview; no strokes, no Snap Curves to Lines, no palettes of the document; which areas there are is not compared with Illustrator

use std::collections::HashMap;

use bae_draw::commands::new_name;
use bae_model::{AssetFile, AssetResolver, PrimPath, PrimType, Stage, Value};
use bae_ui::files::ProjectFile;
use bae_ui::{PanelContext, PanelSpawn};
use bae_ui_panels::table::{Is, Part, Side, Step, Value as Shown, Window};
use serde_json::{Value as Json, json};

use crate::i18n::tr;
use crate::state::{self, DrawState, SharedDraw};

pub const TRACE: &str = "ai.vectorize";
const COMMAND: &str = "art.trace";

pub const ZH: &[(&str, &str)] = &[
    (
        "Select a placed picture to trace it",
        "请选中一张置入的图片再描摹",
    ),
    (
        "The file of the picture is not where it was",
        "找不到这张图片的文件",
    ),
];

/// What a preset is: mode, colors, threshold, paths, corners, noise, without white.
type Preset = (&'static str, f64, f64, [f64; 3], bool);

const PRESETS: &[(&str, Preset)] = &[
    ("default", ("bw", 6.0, 128.0, [50.0, 75.0, 25.0], false)),
    (
        "high_photo",
        ("color", 30.0, 128.0, [70.0, 75.0, 5.0], false),
    ),
    (
        "low_photo",
        ("color", 16.0, 128.0, [50.0, 50.0, 20.0], false),
    ),
    ("3_colors", ("color", 3.0, 128.0, [50.0, 75.0, 25.0], false)),
    ("6_colors", ("color", 6.0, 128.0, [50.0, 75.0, 25.0], false)),
    (
        "16_colors",
        ("color", 16.0, 128.0, [50.0, 75.0, 25.0], false),
    ),
    ("shades", ("gray", 16.0, 128.0, [50.0, 75.0, 25.0], false)),
    ("logo", ("bw", 6.0, 128.0, [60.0, 85.0, 20.0], false)),
    ("sketched", ("bw", 6.0, 160.0, [60.0, 60.0, 10.0], true)),
    ("silhouettes", ("bw", 6.0, 200.0, [35.0, 60.0, 60.0], true)),
];

/// The buttons above the presets.
const BUTTONS: &[(&str, &str)] = &[
    ("auto_color", "6_colors"),
    ("high_color", "high_photo"),
    ("low_color", "low_photo"),
    ("grayscale", "shades"),
    ("black_white", "default"),
];

/// The picture that is traced: the first one that is selected.
fn picture(stage: &Stage, selection: &[PrimPath]) -> Option<PrimPath> {
    let is = |art: &&PrimPath| {
        let view = stage.prim(art);
        view.is_some_and(|v| v.is_a(&PrimType::ART_IMAGE))
    };
    selection.iter().find(is).cloned()
}

fn start(cx: &mut PanelContext<'_>, state: &mut DrawState, values: &HashMap<&'static str, Shown>) {
    let selection = state.selection(cx.stage);
    let say = |cx: &mut PanelContext<'_>, text: &str| cx.notice(tr(text));
    let Some(image) = picture(cx.stage, &selection) else {
        return say(cx, "Select a placed picture to trace it");
    };
    let view = cx.stage.prim(&image);
    let asset = view.and_then(|v| v.value("source").and_then(Value::as_prim_ref).cloned());
    let file = asset.and_then(|asset| AssetFile::from_prim(&cx.stage.prim(&asset)?));
    let project = cx.resources.get::<ProjectFile>().and_then(|p| p.get());
    let base = project.and_then(|p| Some(p.parent()?.to_owned()));
    let found = file.and_then(|file| {
        let found = AssetResolver::new(base, Vec::new()).resolve_recorded(&file);
        found.path().map(|p| p.to_owned())
    });
    let Some(file) = found else {
        return say(cx, "The file of the picture is not where it was");
    };
    let name = new_name("traced");
    let of = |id: &str| values.get(id).map_or(Json::Null, Shown::json);
    let mut params = json!({"image": image, "file": file, "prim": name});
    for (id, key) in [
        ("mode", "mode"),
        ("threshold", "threshold"),
        ("colors", "colors"),
        ("paths", "paths"),
        ("corners", "corners"),
        ("noise", "noise"),
        ("ignore_color", "ignore_white"),
    ] {
        let value = of(id);
        if !value.is_null() {
            params[key] = value;
        }
    }
    state.select_after(cx.stage, vec![name]);
    cx.invoke_with(COMMAND, params);
}

/// Object ▸ Image Trace ▸ Make and Expand: as the panel begins.
pub fn act(cx: &mut PanelContext<'_>, state: &mut DrawState) {
    start(cx, state, &HashMap::new());
}

pub struct TracePanel {
    state: SharedDraw,
    values: HashMap<&'static str, Shown>,
}

impl TracePanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        let mut values = HashMap::new();
        window.each(&mut |part| {
            values.extend(part.is.clone().map(|is| (part.id, is)));
        });
        let mut panel = TracePanel {
            state: state::of(spawn.resources),
            values,
        };
        panel.preset("default");
        panel
    }

    fn preset(&mut self, name: &str) {
        let Some((id, preset)) = PRESETS.iter().find(|(id, _)| *id == name) else {
            return;
        };
        let (mode, colors, threshold, [paths, corners, noise], white) = *preset;
        let values = &mut self.values;
        values.insert("preset", Shown::Text((*id).to_owned()));
        values.insert("mode", Shown::Text(mode.to_owned()));
        values.insert("ignore_color", Shown::On(white));
        for (id, value) in [
            ("colors", colors),
            ("threshold", threshold),
            ("paths", paths),
            ("corners", corners),
            ("noise", noise),
        ] {
            values.insert(id, Shown::Number(value));
        }
    }
}

const OWN: &[&str] = &[
    "preset",
    "mode",
    "colors",
    "threshold",
    "paths",
    "corners",
    "noise",
    "ignore_color",
];

impl Side for TracePanel {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let is_button = control.id == "trace" || BUTTONS.iter().any(|(id, _)| *id == control.id);
        if is_button {
            return Is::Now(Shown::On(false));
        }
        match self
            .values
            .get(control.id)
            .filter(|_| OWN.contains(&control.id))
        {
            Some(value) => Is::Now(value.clone()),
            None => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, control: &Part, value: Shown, _: Step) {
        if let ("preset", Some(name)) = (control.id, value.text()) {
            return self.preset(name);
        }
        self.values.insert(control.id, value);
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        if control.id == "trace" {
            let state = self.state.clone();
            start(cx, &mut state.lock(), &self.values);
        } else if let Some((_, preset)) = BUTTONS.iter().find(|(id, _)| *id == control.id) {
            self.preset(preset);
        }
    }

    fn has_choice(&self, part: &Part, choice: &str) -> bool {
        part.id != "preset" || PRESETS.iter().any(|(id, _)| *id == choice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Desk;

    /// A black square on white becomes two paths in the place of the picture.
    #[test]
    fn a_picture_becomes_paths() {
        let name = format!("bai-trace-{}.png", std::process::id());
        let file = std::env::temp_dir().join(name);
        let writer = std::fs::File::create(&file).unwrap();
        let mut encoder = png::Encoder::new(writer, 40, 30);
        encoder.set_color(png::ColorType::Grayscale);
        let ink = |i: usize| {
            let (x, y) = (i % 40, i / 40);
            let dark = (10..30).contains(&x) && (5..25).contains(&y);
            if dark { 0 } else { 255 }
        };
        let pixels: Vec<u8> = (0..40 * 30).map(ink).collect();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();

        let mut desk = Desk::new(Vec::new());
        assert!(desk.go(|cx| crate::objects::act("draw.trace_make_expand", cx)));
        let layer = bae_draw::query::layers(&desk.stage, &desk.drawing).remove(0);
        // Twice as large as it is.
        let picture = json!({"file": file, "at": [100, 50], "size": [80, 60]});
        let place = json!({"within": layer, "pictures": [picture]});
        desk.go(|cx| cx.invoke_with("art.place", place));
        let image = bae_draw::query::artwork(&desk.stage, &layer);
        desk.state.lock().select(image);
        assert!(desk.go(|cx| crate::objects::act("draw.trace_make_expand", cx)));
        let made = desk.state.lock().selection(&desk.stage);
        assert_eq!(made.len(), 1, "it is selected");
        assert_eq!(bae_draw::query::artwork(&desk.stage, &layer), made);
        let paths = bae_draw::query::artwork(&desk.stage, &made[0]);
        assert_eq!(paths.len(), 2);
        let to = bae_draw::place::in_drawing(&desk.stage, &made[0]);
        let is = bae_draw::place::bounds(&desk.stage, &paths[0], to).unwrap();
        let off = [is.x0 - 120.0, is.y0 - 60.0, is.x1 - 160.0, is.y1 - 100.0];
        assert!(off.iter().all(|v| v.abs() < 1.0), "{is:?}");
        let _ = std::fs::remove_file(file);
    }
}
