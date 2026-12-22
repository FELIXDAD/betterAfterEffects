//! Camera Settings: AE's Layer > New > Camera (Cmd/Ctrl+Alt+Shift+C) and the
//! Camera Settings of a selected camera (Layer Settings, Cmd/Ctrl+Shift+Y).
//!
//! Only Zoom, Focus Distance and Aperture are stored (pixels); Preset, Angle of
//! View, Film Size, Focal Length and F-Stop are derived with AE's lens math
//! (`bae_motion::camera::lens`). New: OK runs `layer.create` with the settings;
//! edit: OK runs one `camera.set_settings` with what changed, at the current
//! time.

use bae_model::{PrimPath, Stage, Time};
use bae_motion::camera::lens::{self, Measure};
use bae_motion::query;
use bae_ui::dialog::{self, Outcome};
use bae_ui::theme::color;
use bae_ui::{PanelContext, tr};
use egui::{Color32, Id, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, vec2};
use serde_json::json;

use super::SharedDialogs;
use super::fields;
use super::live::{Commands, LivePreview};
use crate::session::SharedSession;
use bae_ui::widgets::menu_dropdown;

/// Display units of Film Size and Focal Length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilmUnits {
    Pixels,
    Inches,
    #[default]
    Millimeters,
}

/// The stored camera settings.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraValues {
    pub name: String,
    /// one_node or two_node.
    pub camera_type: String,
    pub zoom: f64,
    pub depth_of_field: bool,
    pub focus_distance: f64,
    pub aperture: f64,
    pub blur_level: f64,
}

/// What New Camera remembers (AE keeps the last camera's lens and options).
#[derive(Clone, Debug, Default)]
pub struct CameraSettingsMemory {
    pub values: Option<CameraValues>,
    pub film_h: Option<f64>,
    pub lock_to_zoom: Option<bool>,
    pub units: FilmUnits,
    pub measure: Measure,
}

#[derive(Clone, Debug, PartialEq)]
enum Target {
    New,
    Edit {
        layer: PrimPath,
        initial: Box<CameraValues>,
        /// Comp time of the edit (keyframed properties get a key there).
        time: Time,
    },
}

/// The open Camera Settings dialog.
#[derive(Clone, Debug)]
pub struct CameraSettings {
    target: Target,
    pub values: CameraValues,
    /// The comp's width and height (the lens math's dimensions).
    size: (u32, u32),
    /// Film size measured on the comp width, in mm (36 for the presets).
    film_h: f64,
    pub lock_to_zoom: bool,
    pub units: FilmUnits,
    pub measure: Measure,
    name_focused: bool,
    /// Edit: Preview (on when the dialog opens, AE) and what it shows.
    pub preview: bool,
    live: LivePreview,
}

impl CameraSettings {
    /// Layer > New > Camera in the active comp.
    pub(crate) fn new_camera(
        stage: &Stage,
        session: &SharedSession,
        memory: &CameraSettingsMemory,
    ) -> Option<Self> {
        let comp = crate::common::active_comp(stage, session)?;
        let size = (comp.width, comp.height);
        let w = f64::from(comp.width);
        let zoom = lens::zoom(50.0, lens::FILM_SIZE, w);
        let mut values = memory.values.clone().unwrap_or(CameraValues {
            name: String::new(),
            camera_type: "two_node".into(),
            zoom,
            depth_of_field: false,
            focus_distance: zoom,
            aperture: lens::DEFAULT_APERTURE,
            blur_level: 100.0,
        });
        let folder = query::layers_folder(&comp.path);
        values.name = crate::common::numbered(stage, session, &folder, "Camera");
        Some(CameraSettings {
            target: Target::New,
            values,
            size,
            film_h: memory.film_h.unwrap_or(lens::FILM_SIZE),
            lock_to_zoom: memory.lock_to_zoom.unwrap_or(true),
            units: memory.units,
            measure: memory.measure,
            name_focused: false,
            preview: false,
            live: LivePreview::default(),
        })
    }

    /// Camera Settings of a camera layer, with its values at the current time.
    pub(crate) fn edit(stage: &Stage, session: &SharedSession, layer: &PrimPath) -> Option<Self> {
        if query::layer_kind(stage, layer).as_deref() != Some("camera") {
            return None;
        }
        let comp_path = query::owning_comp(stage, layer)?;
        let comp = query::comp_info(stage, &comp_path)?;
        let time = session.lock().time(&comp_path);
        let at = query::to_key_time(stage, layer, time);
        let num = |a: &str, d: f64| {
            query::sample_attr(stage, layer, a, at)
                .and_then(|v| v.as_f64())
                .unwrap_or(d)
        };
        let w = f64::from(comp.width);
        let zoom = num("camera:zoom", lens::zoom(50.0, lens::FILM_SIZE, w));
        let view = stage.prim(layer)?;
        let values = CameraValues {
            name: query::display_name(&view),
            camera_type: match query::static_value(&view, "camera:type") {
                Some(bae_model::Value::Enum(t)) => t,
                _ => "two_node".into(),
            },
            zoom,
            depth_of_field: query::sample_attr(stage, layer, "camera:depth_of_field", at)
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            focus_distance: num("camera:focus_distance", zoom),
            aperture: num("camera:aperture", lens::DEFAULT_APERTURE),
            blur_level: num("camera:blur_level", 100.0),
        };
        Some(CameraSettings {
            target: Target::Edit {
                layer: layer.clone(),
                initial: Box::new(values.clone()),
                time,
            },
            lock_to_zoom: (values.focus_distance - values.zoom).abs() < 1e-6,
            values,
            size: (comp.width, comp.height),
            film_h: lens::FILM_SIZE,
            units: FilmUnits::default(),
            measure: Measure::default(),
            name_focused: false,
            preview: true,
            live: LivePreview::default(),
        })
    }

    pub fn is_new(&self) -> bool {
        matches!(self.target, Target::New)
    }

    /// Draw the dialog; returns whether it stays open.
    pub(crate) fn ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        dialogs: &SharedDialogs,
    ) -> bool {
        let id = Id::new("bae-ui-motion.camera-settings");
        let shown = dialog::window(ctx, id, tr("Camera Settings"), |ui| self.body(ui, id));
        let outcome = match shown {
            Some(o) => o,
            None if dialog::closed_by_title_bar(ctx, id) => Outcome::Cancel,
            None => Outcome::None,
        };
        match outcome {
            Outcome::None => {
                if self.preview && !self.is_new() {
                    self.live.show(cx, self.edit_commands());
                } else {
                    self.live.revert(cx);
                }
                true
            }
            Outcome::Cancel => {
                self.live.revert(cx);
                false
            }
            Outcome::Ok => {
                self.commit(cx, session, dialogs);
                false
            }
        }
    }

    /// Edit: the command that sets what changed, at the dialog's time.
    fn edit_commands(&self) -> Commands {
        let Target::Edit {
            layer,
            initial,
            time,
        } = &self.target
        else {
            return Vec::new();
        };
        let v = &self.values;
        let mut params = changed(&Self::settings(v), &Self::settings(initial));
        let name = v.name.trim();
        if name != initial.name.trim() && !name.is_empty() {
            params["name"] = json!(name);
        }
        if params.as_object().is_none_or(|m| m.is_empty()) {
            return Vec::new();
        }
        params["layer"] = json!(layer);
        params["time"] = json!(time);
        vec![("camera.set_settings", params)]
    }

    fn settings(v: &CameraValues) -> serde_json::Value {
        json!({
            "camera_type": v.camera_type,
            "zoom": v.zoom,
            "depth_of_field": v.depth_of_field,
            "focus_distance": v.focus_distance,
            "aperture": v.aperture,
            "blur_level": v.blur_level,
        })
    }

    fn commit(
        &mut self,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        dialogs: &SharedDialogs,
    ) {
        let v = &self.values;
        let name = v.name.trim().to_owned();
        match &self.target {
            Target::New => {
                crate::common::new_layer(
                    cx,
                    session,
                    bae_model::LayerKind::Camera,
                    json!({ "name": name, "camera": Self::settings(v) }),
                );
                let mut d = dialogs.lock();
                d.camera.values = Some(v.clone());
                d.camera.film_h = Some(self.film_h);
                d.camera.lock_to_zoom = Some(self.lock_to_zoom);
                d.camera.units = self.units;
                d.camera.measure = self.measure;
            }
            Target::Edit { .. } => {
                let commands = self.edit_commands();
                self.live.finish(cx, commands);
            }
        }
    }

    fn body(&mut self, ui: &mut Ui, id: Id) -> Outcome {
        dialog::tall(ui);
        let (panel, _) = ui.allocate_exact_size(PANEL, Sense::hover());
        // Whole points, so the 1 pt lines stay crisp wherever the window is.
        let origin = panel.min.round();
        let at = move |x: f32, y: f32| origin + vec2(x - 20.0, y - 52.0);
        ui.painter().rect_stroke(
            Rect::from_min_size(origin, PANEL),
            4.0,
            Stroke::new(1.0, PANEL_BORDER),
            egui::StrokeKind::Inside,
        );
        diagram(ui.painter(), &at);
        let (w, h) = self.size;
        let dim = lens::dim(w, h, self.measure);
        let wf = f64::from(w);
        // Every length is shown in the chosen units at 72 pixels per inch (AE:
        // a 3555.56 px zoom reads 1254.32 mm); film size and focal length are
        // millimeters of film.
        let per_px = match self.units {
            FilmUnits::Pixels => 1.0,
            FilmUnits::Inches => 1.0 / 72.0,
            FilmUnits::Millimeters => 25.4 / 72.0,
        };
        let short = match self.units {
            FilmUnits::Pixels => tr("px"),
            FilmUnits::Inches => tr("in"),
            FilmUnits::Millimeters => tr("mm"),
        };
        let per_mm = per_px * 72.0 / 25.4;
        let lock = self.lock_to_zoom;
        let v = &mut self.values;
        let set_zoom = |v: &mut CameraValues, z: f64| {
            v.zoom = z.max(1.0);
            if lock {
                v.focus_distance = v.zoom;
            }
        };
        let painter = ui.painter().clone();
        let label = |x: f32, y: f32, text: &str, enabled: bool| {
            painter.text(
                at(x, y),
                egui::Align2::RIGHT_CENTER,
                text,
                bae_ui::theme::body(),
                if enabled {
                    color::TEXT
                } else {
                    dialog::TEXT_DISABLED
                },
            );
        };
        label(155.0, 77.0, tr("Type:"), true);
        place(ui, at(161.0, 77.0), 150.0, |ui| {
            let types = [
                ("one_node", "One-Node Camera"),
                ("two_node", "Two-Node Camera"),
            ];
            let items: Vec<Option<String>> =
                types.iter().map(|(_, n)| Some(tr(n).to_owned())).collect();
            let current = types
                .iter()
                .position(|(t, _)| *t == v.camera_type)
                .unwrap_or(1);
            if let Some(i) = menu_dropdown(
                ui,
                id.with("type"),
                tr(types[current].1),
                &items,
                150.0,
                tr("Type"),
            ) {
                v.camera_type = types[i].0.into();
            }
        });
        label(417.0, 77.0, tr("Name:"), true);
        place(ui, at(423.0, 77.0), 186.0, |ui| {
            fields::name_field(
                ui,
                id.with("name"),
                &mut v.name,
                186.0,
                tr("Name"),
                &mut self.name_focused,
            );
        });
        // Lens: focal length and film size (mm) on the comp width.
        let focal = lens::focal(v.zoom, self.film_h, wf);
        let preset = (self.film_h == lens::FILM_SIZE)
            .then(|| {
                lens::PRESETS
                    .iter()
                    .position(|(_, f)| (focal - f).abs() < 0.005)
            })
            .flatten();
        label(418.0, 108.0, tr("Preset:"), true);
        place(ui, at(425.0, 108.0), 190.0, |ui| {
            let mut items: Vec<Option<String>> = vec![Some(tr("Custom").to_owned()), None];
            items.extend(lens::PRESETS.iter().map(|(n, _)| Some((*n).to_owned())));
            let label =
                preset.map_or_else(|| tr("Custom").to_owned(), |i| lens::PRESETS[i].0.into());
            if let Some(i) =
                menu_dropdown(ui, id.with("preset"), &label, &items, 120.0, tr("Preset"))
                && i >= 2
            {
                // AE: a preset always goes back to 36 mm film.
                self.film_h = lens::FILM_SIZE;
                set_zoom(v, lens::zoom(lens::PRESETS[i - 2].1, lens::FILM_SIZE, wf));
            }
            ui.add_space(8.0);
            // Saving and deleting presets are not implemented yet: greyed.
            super::comp_settings::preset_buttons(ui);
        });
        let measured_film = self.film_h * dim / wf;
        // The values set into the diagram: "Label: value unit", the value at
        // AE's x.
        label(467.0, 160.5, tr("Zoom:"), true);
        place(ui, at(474.0, 160.5), 120.0, |ui| {
            let mut z = v.zoom * per_px;
            if hot(ui, &mut z, per_px..=1.0e6, 2, short, tr("Zoom")).changed() {
                set_zoom(v, z / per_px);
            }
        });
        label(187.0, 239.0, tr("Film Size:"), true);
        place(ui, at(194.0, 239.0), 100.0, |ui| {
            let mut f = measured_film * per_mm;
            if hot(ui, &mut f, 0.01..=1.0e5, 2, short, tr("Film Size")).changed() {
                // The focal length stays; the zoom follows the film.
                let film_h = (f / per_mm) * wf / dim;
                set_zoom(v, lens::zoom(focal, film_h, wf));
                self.film_h = film_h;
            }
        });
        label(499.0, 239.0, tr("Angle of View:"), true);
        place(ui, at(506.0, 239.0), 80.0, |ui| {
            let mut aov = lens::angle_of_view(v.zoom, dim);
            if hot(ui, &mut aov, 0.01..=179.99, 2, "°", tr("Angle of View")).changed() {
                set_zoom(v, lens::zoom_from_angle(aov, dim));
            }
        });
        for (y, text) in [
            (233.0, tr("Comp Size").to_owned()),
            (248.0, format!("{:.2} {short}", dim * per_px)),
        ] {
            painter.text(
                at(642.0, y),
                egui::Align2::CENTER_CENTER,
                text,
                bae_ui::theme::body(),
                color::TEXT,
            );
        }
        label(227.0, 327.0, tr("Focal Length:"), true);
        place(ui, at(234.0, 327.0), 76.0, |ui| {
            let mut f = focal * per_mm;
            if hot(ui, &mut f, 0.01..=1.0e6, 2, short, tr("Focal Length")).changed() {
                set_zoom(v, lens::zoom(f / per_mm, self.film_h, wf));
            }
        });
        place(ui, at(357.0, 308.0), 200.0, |ui| {
            bae_ui::widgets::checkbox(ui, &mut v.depth_of_field, tr("Enable Depth of Field"));
        });
        let dof = v.depth_of_field;
        // Lock to Zoom stays available with depth of field off (AE).
        let focus_on = dof && !self.lock_to_zoom;
        label(467.0, 327.0, tr("Focus Distance:"), focus_on);
        place(ui, at(474.0, 327.0), 100.0, |ui| {
            ui.add_enabled_ui(focus_on, |ui| {
                let mut f = v.focus_distance * per_px;
                if hot(ui, &mut f, 0.0..=1.0e6, 2, short, tr("Focus Distance")).changed() {
                    v.focus_distance = f / per_px;
                }
            });
        });
        place(ui, at(389.0, 347.0), 160.0, |ui| {
            if bae_ui::widgets::checkbox(ui, &mut self.lock_to_zoom, tr("Lock to Zoom")).changed()
                && self.lock_to_zoom
            {
                v.focus_distance = v.zoom;
            }
        });
        label(467.0, 366.0, tr("Aperture:"), dof);
        place(ui, at(474.0, 366.0), 120.0, |ui| {
            ui.add_enabled_ui(dof, |ui| {
                let mut a = v.aperture * per_px;
                if hot(ui, &mut a, 0.0..=1.0e6, 2, short, tr("Aperture")).changed() {
                    v.aperture = a / per_px;
                }
            });
        });
        label(467.0, 387.0, tr("F-Stop:"), dof);
        place(ui, at(474.0, 387.0), 120.0, |ui| {
            ui.add_enabled_ui(dof, |ui| {
                let mut s = if v.aperture > 0.0 {
                    lens::f_stop(focal, v.aperture)
                } else {
                    0.0
                };
                if hot(ui, &mut s, 0.01..=1.0e6, 1, "", tr("F-Stop")).changed() {
                    v.aperture = lens::aperture(focal, s);
                }
            });
        });
        label(467.0, 408.0, tr("Blur Level:"), dof);
        place(ui, at(474.0, 408.0), 120.0, |ui| {
            ui.add_enabled_ui(dof, |ui| {
                let mut b = v.blur_level;
                if hot(ui, &mut b, 0.0..=10000.0, 1, "%", tr("Blur Level")).changed() {
                    v.blur_level = b;
                }
            });
        });
        label(181.0, 382.0, tr("Units:"), true);
        place(ui, at(188.0, 382.0), 122.0, |ui| {
            let all = [
                (FilmUnits::Pixels, "pixels"),
                (FilmUnits::Inches, "inches"),
                (FilmUnits::Millimeters, "millimeters"),
            ];
            let items: Vec<Option<String>> =
                all.iter().map(|(_, n)| Some(tr(n).to_owned())).collect();
            let current = all.iter().position(|(u, _)| *u == self.units).unwrap_or(2);
            if let Some(i) = menu_dropdown(
                ui,
                id.with("units"),
                tr(all[current].1),
                &items,
                140.0,
                tr("Units"),
            ) {
                self.units = all[i].0;
            }
        });
        label(181.0, 410.0, tr("Measure Film Size:"), true);
        place(ui, at(188.0, 410.0), 122.0, |ui| {
            let all = [
                (Measure::Horizontally, "Horizontally"),
                (Measure::Vertically, "Vertically"),
                (Measure::Diagonally, "Diagonally"),
            ];
            let items: Vec<Option<String>> =
                all.iter().map(|(_, n)| Some(tr(n).to_owned())).collect();
            let current = all
                .iter()
                .position(|(m, _)| *m == self.measure)
                .unwrap_or(0);
            // The zoom stays; film size and angle of view are re-expressed.
            if let Some(i) = menu_dropdown(
                ui,
                id.with("measure"),
                tr(all[current].1),
                &items,
                122.0,
                tr("Measure Film Size"),
            ) {
                self.measure = all[i].0;
            }
        });
        ui.add_space(14.0);
        let ok_enabled = !self.values.name.trim().is_empty();
        let mut out = Outcome::None;
        ui.horizontal(|ui| {
            // New: AE 25+'s camera matching the viewer's current view (BAE's
            // viewer has no 3D views yet: greyed). Edit: Preview.
            if self.is_new() {
                ui.add_enabled_ui(false, |ui| {
                    let mut from_view = false;
                    bae_ui::widgets::checkbox(
                        ui,
                        &mut from_view,
                        tr("Create Camera From Current View"),
                    );
                });
            } else {
                bae_ui::widgets::checkbox(ui, &mut self.preview, tr("Preview"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                out = dialog::buttons(ui, ok_enabled);
            });
        });
        out
    }
}

/// The panel AE draws its camera diagram in, inside the dialog's margins (AE
/// 26's window is 730 × 499 pt; the panel's top left is at (20, 52) there, and
/// every position below is measured in that window).
const PANEL: egui::Vec2 = vec2(690.0, 388.0);
const PANEL_BORDER: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
/// The camera and the hollow measure arrows.
const INK: Color32 = Color32::from_rgb(0x8d, 0x8d, 0x8d);
/// The rays, the lens axis and the measure ticks.
const RAY: Color32 = Color32::from_rgb(0xb0, 0xb0, 0xb0);

/// A value set into the diagram: hot text sized to the number, no underline,
/// grey while disabled (AE), then its unit.
fn hot(
    ui: &mut Ui,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    decimals: usize,
    unit: &str,
    label: &str,
) -> egui::Response {
    let tint = if ui.is_enabled() {
        color::ACCENT
    } else {
        color::TEXT
    };
    let r = ui.add(
        bae_ui::widgets::HotNumber::new(value)
            .range(range)
            .decimals(decimals)
            .tint(tint)
            .label(label),
    );
    if !unit.is_empty() {
        ui.label(egui::RichText::new(unit).color(color::TEXT));
    }
    r
}

/// Controls in a row `width` pt wide whose left edge is at `left`'s x, centered
/// on its y.
fn place(ui: &mut Ui, left: Pos2, width: f32, add: impl FnOnce(&mut Ui)) {
    let rect = Rect::from_min_size(left - vec2(0.0, 11.0), vec2(width, 22.0));
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing = vec2(4.0, 0.0);
    add(&mut child);
}

/// AE's camera diagram: the camera with its film plane, the rays through the
/// lens to the comp, and the measure arrows the values sit on.
fn diagram(p: &egui::Painter, at: &dyn Fn(f32, f32) -> Pos2) {
    let ink = Stroke::new(1.0, INK);
    let ray = Stroke::new(1.0, RAY);
    let seg = |a: (f32, f32), b: (f32, f32)| {
        p.line_segment([at(a.0, a.1), at(b.0, b.1)], ray);
    };
    // The body: two reels on top, the lens in front.
    let (r, cy, lx, rx, top) = (46.0_f32, 146.0_f32, 121.7_f32, 206.3_f32, 183.0_f32);
    let mid = (lx + rx) / 2.0;
    let foot = (r * r - (top - cy).powi(2)).sqrt();
    let cusp = cy - (r * r - (mid - lx).powi(2)).sqrt();
    let mut outline: Vec<Pos2> = [
        (lx - foot, top),
        (66.0, top),
        (66.0, 291.0),
        (262.0, 291.0),
        (262.0, 260.0),
        (270.0, 260.0),
        (270.0, 265.0),
        (319.0, 265.0),
        (319.0, 260.0),
        (328.0, 260.0),
        (328.0, 267.0),
        (334.0, 271.0),
        (344.0, 271.0),
        (344.0, 202.0),
        (334.0, 202.0),
        (328.0, 206.0),
        (328.0, 213.0),
        (319.0, 213.0),
        (319.0, 208.0),
        (270.0, 208.0),
        (270.0, 213.0),
        (262.0, 213.0),
        (262.0, top),
    ]
    .iter()
    .map(|&(x, y)| at(x, y))
    .collect();
    let mut arc = |cx: f32, from: f32, to: f32| {
        const STEPS: usize = 40;
        for i in 0..=STEPS {
            let a = from + (to - from) * i as f32 / STEPS as f32;
            outline.push(at(cx + r * a.cos(), cy + r * a.sin()));
        }
    };
    // Up the front reel to the cusp, then over the back reel to the body.
    arc(rx, (top - cy).atan2(foot), (cusp - cy).atan2(mid - rx));
    arc(
        lx,
        (cusp - cy).atan2(mid - lx),
        (top - cy).atan2(-foot) - std::f32::consts::TAU,
    );
    let body = Stroke::new(2.0, INK);
    p.add(egui::Shape::closed_line(outline, body));
    p.add(egui::Shape::closed_line(
        vec![at(164.0, 165.0), at(177.5, 183.5), at(150.5, 183.5)],
        body,
    ));
    // Film plane, lens axis and comp plane, open where the arrows are.
    let axis = (310.5, 236.0);
    seg((102.5, 191.0), (102.5, 220.0));
    seg((102.5, 252.0), (102.5, 280.0));
    seg((310.5, 152.0), (310.5, 224.0));
    seg((310.5, 247.0), (310.5, 336.0));
    seg((606.5, 178.0), (606.5, 219.0));
    seg((606.5, 256.0), (606.5, 294.0));
    // Rays from the film through the lens to the comp.
    for (a, b) in [
        ((103.0, 191.0), axis),
        ((103.0, 280.0), axis),
        (axis, (605.0, 178.0)),
        (axis, (605.0, 294.0)),
    ] {
        seg(a, b);
    }
    p.circle(at(axis.0, axis.1), 3.5, dialog::DIALOG_BG, ray);
    p.circle_filled(at(axis.0, axis.1), 1.0, RAY);
    // The focus plane, dashed.
    let mut y = 186.0;
    while y < 288.5 {
        seg((574.5, y), (574.5, (y + 10.0).min(288.5)));
        y += 13.0;
    }
    // Ticks at the measured ends.
    for (a, b) in [
        ((73.0, 190.5), (97.0, 190.5)),
        ((73.0, 281.0), (97.0, 281.0)),
        ((624.0, 178.5), (648.0, 178.5)),
        ((624.0, 294.0), (648.0, 294.0)),
        ((606.5, 152.0), (606.5, 168.0)),
        ((102.5, 317.0), (102.5, 337.0)),
        ((574.5, 319.0), (574.5, 335.0)),
    ] {
        seg(a, b);
    }
    // Hollow arrows: Zoom, Focal Length and Focus Distance (both ways), Film
    // Size, Angle of View and Comp Size (up and down, open between).
    let both = |a: (f32, f32), b: (f32, f32)| {
        p.add(egui::Shape::closed_line(
            hollow_arrow(at(a.0, a.1), at(b.0, b.1), 9.0, 13.0, 15.0, true),
            ink,
        ));
    };
    both((312.0, 160.5), (605.0, 160.5));
    both((103.5, 327.0), (310.0, 327.0));
    both((311.0, 327.0), (574.0, 327.0));
    for (x, up, down, head) in [
        (85.5, (220.5, 191.5), (250.5, 280.5), 6.0),
        (492.5, (223.5, 203.0), (248.5, 269.5), 6.5),
        (636.5, (220.0, 180.0), (259.5, 292.5), 7.0),
    ] {
        for (tail, tip) in [up, down] {
            p.add(egui::Shape::closed_line(
                hollow_arrow(at(x, tail), at(x, tip), 4.5, head, 8.0, false),
                ink,
            ));
        }
    }
}

/// The outline of a hollow arrow from `tail` to `tip`: a shaft `shaft` pt to
/// each side of the line, a head `head` pt to each side and `len` long, at
/// both ends when `both`.
fn hollow_arrow(tail: Pos2, tip: Pos2, shaft: f32, head: f32, len: f32, both: bool) -> Vec<Pos2> {
    let d = (tip - tail).normalized();
    let n = d.rot90();
    let back = tip - d * len;
    let mut out = vec![
        back + n * shaft,
        back + n * head,
        tip,
        back - n * head,
        back - n * shaft,
    ];
    if both {
        let front = tail + d * len;
        out.extend([
            front - n * shaft,
            front - n * head,
            tail,
            front + n * head,
            front + n * shaft,
        ]);
    } else {
        out.extend([tail - n * shaft, tail + n * shaft]);
    }
    out
}

/// The entries of `new` that differ from `old` (both JSON objects).
pub(crate) fn changed(new: &serde_json::Value, old: &serde_json::Value) -> serde_json::Value {
    let mut out = json!({});
    if let (Some(n), Some(o)) = (new.as_object(), old.as_object()) {
        for (k, v) in n {
            if o.get(k) != Some(v) {
                out[k] = v.clone();
            }
        }
    }
    out
}

/// English strings of Camera Settings (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Camera Settings",
    "Camera Settings...",
    "Camera...",
    "Type:",
    "Type",
    "One-Node Camera",
    "Two-Node Camera",
    "Name:",
    "Preset:",
    "Custom",
    "Zoom:",
    "Zoom",
    "pixels",
    "Angle of View:",
    "Angle of View",
    "Enable Depth of Field",
    "Focus Distance:",
    "Focus Distance",
    "Lock to Zoom",
    "Aperture:",
    "Aperture",
    "F-Stop:",
    "F-Stop",
    "Blur Level:",
    "Blur Level",
    "Comp Size",
    "Create Camera From Current View",
    "Film Size:",
    "Film Size",
    "Focal Length:",
    "Focal Length",
    "Units:",
    "inches",
    "millimeters",
    "Measure Film Size:",
    "Measure Film Size",
    "Horizontally",
    "Vertically",
    "Diagonally",
    "Preview",
    "px",
    "in",
    "mm",
];
