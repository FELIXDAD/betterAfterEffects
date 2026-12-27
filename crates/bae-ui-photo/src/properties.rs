//! The Properties panel: of the document while nothing or the Background is selected, else of what
//! is. What each shows is written in `windows/panels-properties.txt`.

use bae_photo::query::{self, LayerKind, PhotoInfo};
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui::{Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value, Window};
use egui::Ui;
use serde_json::json;

use crate::state::{self, SharedPhoto};
use crate::windows;

pub const PROPERTIES: &str = "ps.properties";

pub struct Properties(Of);

struct Of {
    state: SharedPhoto,
    /// The document in front.
    photo: Option<PhotoInfo>,
}

impl Properties {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        Properties(Of {
            state: state::of(spawn.resources),
            photo: None,
        })
    }

    fn window(&mut self, cx: &PanelContext<'_>) -> Option<&'static Window> {
        let (photo, layers) = {
            let mut state = self.0.state.lock();
            (state.photo(cx.stage), state.layers(cx.stage))
        };
        self.0.photo = photo.and_then(|p| query::photo_info(cx.stage, &p));
        let layers: Vec<_> = layers
            .iter()
            .filter_map(|l| query::layer(cx.stage, l))
            .collect();
        let tables = windows::tables();
        let of = match &layers[..] {
            [one] if one.background => PROPERTIES,
            [one] => match one.kind {
                LayerKind::Pixels => "ps.properties_pixel",
                LayerKind::Artboard => "ps.properties_artboard",
                LayerKind::Shape => "ps.properties_shape",
                LayerKind::Text => "ps.properties_type",
                LayerKind::Smart => "ps.properties_smart_object",
                _ => PROPERTIES,
            },
            [] => PROPERTIES,
            _ => "ps.properties_multi",
        };
        tables.get(of).or_else(|| tables.get(PROPERTIES))
    }
}

impl Panel for Properties {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        let window = windows::tables().get(PROPERTIES);
        TabInfo::new(window.map_or("Properties", |w| w.title.get()))
    }

    // Covers in part: `ps:panel/static.properties`: of the document its size, resolution, mode and rulers; of layers the controls are there and do nothing yet
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        if let Some(window) = self.window(cx) {
            ui.push_id(window.id, |ui| table::show(ui, cx, window, &mut self.0));
        }
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        if let Some(window) = self.window(cx) {
            table::menu(ui, cx, window, &mut self.0);
        }
    }
}

impl Side for Of {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let known = [
            "canvas_w",
            "canvas_h",
            "canvas_x",
            "canvas_y",
            "resolution",
            "mode",
            "depth",
            "rulers",
        ];
        if !known.contains(&control.id) {
            return Is::NotDone;
        }
        let Some(photo) = &self.photo else {
            return Is::Idle(None);
        };
        // (Those that are grey: no command changes them yet.)
        let number = |v: f64| Is::Idle(Some(Value::Number(v)));
        match control.id {
            "canvas_w" => number(photo.size[0].into()),
            "canvas_h" => number(photo.size[1].into()),
            "canvas_x" => number(photo.origin[0].into()),
            "canvas_y" => number(photo.origin[1].into()),
            "mode" => Is::Idle(Some(Value::Text(photo.mode.token().to_owned()))),
            "depth" => Is::Idle(Some(Value::Text(photo.depth.to_string()))),
            "rulers" => Is::Now(Value::On(self.state.lock().rulers)),
            _ => Is::Now(Value::Number(photo.resolution)),
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Value, step: Step) {
        if let ("rulers", Value::On(on)) = (control.id, &value) {
            self.state.lock().rulers = *on;
            return;
        }
        let Some(photo) = self.photo.as_ref().filter(|_| control.id == "resolution") else {
            return;
        };
        if step == Step::Back {
            return cx.invoke(REVERT_PREVIEW);
        }
        let mut params = json!({"photo": photo.path, "resolution": value.json()});
        if step == Step::Going {
            params[bae_model::PREVIEW] = true.into();
        }
        cx.invoke_with("photo.update", params);
    }

    fn unit(&self, _: &PanelContext<'_>, name: &str) -> Unit {
        windows::unit(name)
    }
}
