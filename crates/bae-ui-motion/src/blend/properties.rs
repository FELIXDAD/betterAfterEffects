//! Icon tabs and the Transform panel: three rounded number cells per row.

use super::{scene, text, theme, widgets};
use crate::common;
use bae_model::{PrimPath, Time, Value};
use bae_motion::query;
use bae_ui::{Panel, PanelContext, PanelKind};
use egui::{Align2, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};

const TABS: &[&str] = &[
    "Render",
    "Output",
    "View Layer",
    "Scene",
    "World",
    "Object",
    "Modifiers",
    "Material",
];

pub fn kind() -> PanelKind {
    PanelKind::new("Properties", |_| Box::new(Properties::default()))
}

struct Properties {
    eval: common::EvalCache,
    tab: usize,
    open: bool,
}

impl Default for Properties {
    fn default() -> Self {
        Self {
            eval: common::EvalCache::default(),
            tab: 5,
            open: true,
        }
    }
}

impl Panel for Properties {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let rect = ui.max_rect();
        widgets::fill(ui, rect, theme::PROPS);
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), theme::HEADER));
        widgets::fill(ui, header, theme::HEADER_BG);
        let mark = Rect::from_min_size(header.min + vec2(4.0, 3.0), vec2(20.0, 20.0));
        if widgets::editor_mark(ui, "properties", mark).clicked() {
            widgets::unfinished(cx);
        }
        widgets::text_at(
            ui,
            header.left_center() + vec2(28.0, 0.0),
            Align2::LEFT_CENTER,
            &text("Properties"),
            theme::TEXT,
        );
        let tabs = Rect::from_min_max(
            pos2(rect.left(), header.bottom()),
            pos2(rect.left() + theme::PROPS_TAB, rect.bottom()),
        );
        widgets::fill(ui, tabs, theme::HEADER_BG);
        tab_column(ui, cx, tabs, &mut self.tab);
        let body = Rect::from_min_max(pos2(tabs.right(), header.bottom()), rect.max);
        let session = common::session(cx.resources);
        let (layer, time) = {
            let s = session.lock();
            (s.selected_layers.first().cloned(), s.active_time())
        };
        let content = body;
        let mut col =
            ui.new_child(egui::UiBuilder::new().max_rect(content.shrink2(vec2(4.0, 2.0))));
        if self.tab == 4 || self.tab == 0 {
            let comp = session.lock().active_comp.clone();
            if let Some(comp) = comp {
                let tab = self.tab;
                let properties: &[Field<'_>] = if tab == 4 {
                    &[
                        (
                            "World color",
                            "cycles:world",
                            Value::Color([0.19, 0.21, 0.25, 1.]),
                            None,
                        ),
                        (
                            "Transparent",
                            "cycles:transparent",
                            Value::Bool(false),
                            None,
                        ),
                    ]
                } else {
                    &[
                        (
                            "Rendered · Cycles",
                            "cycles:enabled",
                            Value::Bool(false),
                            None,
                        ),
                        (
                            "Samples",
                            "cycles:samples",
                            Value::Float(32.),
                            Some((1., 4096.)),
                        ),
                    ]
                };
                self.fields(&mut col, cx, &comp, time, properties);
            }
            return;
        }
        if self.tab != 5 && self.tab != 7 {
            widgets::text_at(
                &col,
                content.left_top() + vec2(8.0, 16.0),
                Align2::LEFT_TOP,
                &text("Not implemented yet."),
                theme::TEXT_DIM,
            );
            return;
        }
        let Some(layer) = layer else {
            widgets::text_at(
                &col,
                content.left_top() + vec2(8.0, 16.0),
                Align2::LEFT_TOP,
                &text("Select an object"),
                theme::TEXT_DIM,
            );
            return;
        };
        let name = scene::object_label(&query::display_name_of(cx.stage, &layer));
        widgets::text_at(
            &col,
            col.cursor().min + vec2(4.0, 8.0),
            Align2::LEFT_TOP,
            &name,
            theme::TEXT,
        );
        col.add_space(18.0);
        let kind = query::layer_kind(cx.stage, &layer);
        if let Some(asset) = cx
            .stage
            .prim(&layer)
            .and_then(|v| v.value("source")?.as_prim_ref().cloned())
            && let Some(view) = cx.stage.prim(&asset)
            && view.value("cycles:package").and_then(Value::as_bool) == Some(true)
        {
            use bae_render::model;
            let mut colors = [[0.5, 0.5, 0.5, 1.]; 2];
            let files = crate::import::asset_files(common::project_place(cx.resources).as_deref());
            if let Ok(Some(path)) = files.file(&view)
                && let model::State::Ready(model) =
                    model::get_file(&model::ModelFile::of(&view, path), false)
            {
                for material in &model.materials {
                    if let Some(slot) = material.paint_slot {
                        for (out, v) in colors[slot][..3].iter_mut().zip(material.base_color) {
                            *out = f64::from(egui::ecolor::gamma_from_linear(v));
                        }
                    }
                }
            }
            self.fields(
                &mut col,
                cx,
                &asset,
                time,
                &[
                    (
                        "Body paint",
                        model::PAINT_ATTRS[0],
                        Value::Color(colors[0]),
                        None,
                    ),
                    (
                        "Roof paint",
                        model::PAINT_ATTRS[1],
                        Value::Color(colors[1]),
                        None,
                    ),
                ],
            );
            if self.tab == 7 {
                egui::ScrollArea::vertical().show(&mut col, |ui| { crate::toon::panel(ui, cx, &layer, time); });
                return;
            }
        }
        if self.tab == 7 || kind.as_deref() == Some("light") {
            if kind.as_deref() == Some("light") {
                self.fields(
                    &mut col,
                    cx,
                    &layer,
                    time,
                    &[
                        ("Light color", "light:color", Value::Color([1.; 4]), None),
                        (
                            "Intensity",
                            "light:intensity",
                            Value::Float(100.),
                            Some((0., 100000.)),
                        ),
                        ("Area light", "cycles:area", Value::Bool(false), None),
                        (
                            "Width",
                            "cycles:width",
                            Value::Float(4.),
                            Some((0.01, 1000.)),
                        ),
                        (
                            "Height",
                            "cycles:height",
                            Value::Float(3.),
                            Some((0.01, 1000.)),
                        ),
                    ],
                );
            } else if kind.as_deref() == Some("mesh") {
                self.fields(
                    &mut col,
                    cx,
                    &layer,
                    time,
                    &[
                        (
                            "Base color",
                            "mesh:base_color",
                            Value::Color([0.8, 0.8, 0.8, 1.]),
                            None,
                        ),
                        (
                            "Metallic",
                            "mesh:metallic",
                            Value::Float(30.),
                            Some((0., 100.)),
                        ),
                        (
                            "Roughness",
                            "mesh:roughness",
                            Value::Float(30.),
                            Some((0., 100.)),
                        ),
                        (
                            "Transmission",
                            "cycles:transmission",
                            Value::Float(0.),
                            Some((0., 1.)),
                        ),
                        (
                            "Emission",
                            "mesh:emission_color",
                            Value::Color([1.; 4]),
                            None,
                        ),
                        (
                            "Strength",
                            "mesh:emission_intensity",
                            Value::Float(0.),
                            Some((0., 100000.)),
                        ),
                    ],
                );
            }
            if self.tab == 7 {
                egui::ScrollArea::vertical().show(&mut col, |ui| {
                    crate::toon::panel(ui, cx, &layer, time);
                });
                return;
            }
        }
        let open = section(&mut col, &text("Transform"), &mut self.open);
        if !open {
            return;
        }
        for (label, attr, speed) in [
            ("Location", "transform:position", 0.5),
            ("Rotation", "transform:orientation", 0.25),
            ("Scale", "transform:scale", 0.25),
        ] {
            let value = read_vec3(&mut self.eval, cx, &layer, attr, time);
            let mut values = value.unwrap_or([0.0, 0.0, 0.0]);
            if let Some(edit) = vec3_row(&mut col, &text(label), &mut values, speed) {
                common::apply_edit(cx, &session, &layer, attr, time, edit);
            }
        }
    }
}

type Field<'a> = (&'a str, &'a str, Value, Option<(f64, f64)>);
impl Properties {
    fn fields(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        path: &PrimPath,
        time: Time,
        fields: &[Field<'_>],
    ) {
        let session = common::session(cx.resources);
        for (label, attr, fallback, range) in fields {
            let value = session
                .lock()
                .preview_value(path, attr)
                .cloned()
                .or_else(|| {
                    common::current_value(self.eval.get(cx.stage), cx.stage, path, attr, time)
                })
                .unwrap_or_else(|| fallback.clone());
            let id = ui.id().with((path, attr));
            let label = text(label);
            let edit = ui
                .horizontal(|ui| {
                    let width = (ui.available_width() * 0.43).min(120.);
                    ui.allocate_ui_with_layout(
                        vec2(width, 20.),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.small(&label);
                        },
                    );
                    common::value_editor(ui, id, attr, &value, 1, &label, false, *range)
                })
                .inner;
            if *attr == "cycles:enabled"
                && let common::Edit::Commit(Value::Bool(on)) = &edit
            {
                super::cycles::select(ui, cx, *on);
            } else if bae_render::model::PAINT_ATTRS.contains(attr)
                && let common::Edit::Commit(value) = &edit
            {
                session.lock().scrub = None;
                cx.invoke_with(
                    "attr.set",
                    serde_json::json!({"path":path,"attr":attr,"value":value}),
                );
            } else {
                common::apply_edit(cx, &session, path, attr, time, edit);
            }
        }
    }
}

fn tab_column(ui: &Ui, cx: &mut PanelContext<'_>, rect: Rect, tab: &mut usize) {
    let mut y = rect.top() + 4.0;
    for (i, name) in TABS.iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.left() + 2.0, y), vec2(rect.width() - 4.0, 28.0));
        let resp = ui.interact(r, ui.id().with(("prop-tab", i)), Sense::click());
        if *tab == i {
            ui.painter().rect_filled(r, 4.0, theme::TAB_ON);
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(r, 4.0, Color32::from_white_alpha(16));
        }
        draw_tab(ui, r, i);
        if resp.hovered() {
            resp.clone().on_hover_text(text(name));
        }
        if resp.clicked() {
            *tab = i;
            if !matches!(i, 0 | 4 | 5 | 7) {
                widgets::unfinished(cx);
            }
        }
        y += 30.0;
    }
}

fn draw_tab(ui: &Ui, r: Rect, index: usize) {
    let p = ui.painter();
    let c = r.center();
    let color = theme::TEXT_DIM;
    match index {
        0 => {
            p.circle_stroke(c, 6.0, Stroke::new(1.2, color));
        }
        1 => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(10.0, 12.0)),
                1.0,
                Stroke::new(1.2, color),
                egui::StrokeKind::Inside,
            );
        }
        2 | 3 => {
            p.line_segment(
                [c + vec2(-6.0, -4.0), c + vec2(6.0, -4.0)],
                Stroke::new(1.2, color),
            );
            p.line_segment(
                [c + vec2(-6.0, 0.0), c + vec2(6.0, 0.0)],
                Stroke::new(1.2, color),
            );
            p.line_segment(
                [c + vec2(-6.0, 4.0), c + vec2(4.0, 4.0)],
                Stroke::new(1.2, color),
            );
        }
        4 => {
            p.circle_filled(c, 5.0, Color32::from_rgb(90, 140, 180));
        }
        5 => {
            p.circle_stroke(c + vec2(0.0, 2.0), 4.0, Stroke::new(1.2, color));
            p.line_segment(
                [c + vec2(-3.0, -2.0), c + vec2(0.0, -7.0)],
                Stroke::new(1.2, color),
            );
            p.line_segment(
                [c + vec2(3.0, -2.0), c + vec2(0.0, -7.0)],
                Stroke::new(1.2, color),
            );
        }
        6 => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(12.0, 8.0)),
                1.0,
                Stroke::new(1.2, color),
                egui::StrokeKind::Inside,
            );
        }
        _ => {
            p.circle_filled(c, 6.0, Color32::from_rgb(180, 90, 70));
        }
    }
}

fn section(ui: &mut Ui, title: &str, open: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    ui.painter().rect_filled(rect, 0.0, theme::HEADER_BG);
    widgets::triangle(ui, rect.left_center() + vec2(10.0, 0.0), *open, theme::TEXT);
    widgets::text_at(
        ui,
        rect.left_center() + vec2(20.0, 0.0),
        Align2::LEFT_CENTER,
        title,
        theme::TEXT,
    );
    if resp.clicked() {
        *open = !*open;
    }
    *open
}

fn read_vec3(
    eval: &mut common::EvalCache,
    cx: &PanelContext<'_>,
    layer: &PrimPath,
    attr: &str,
    time: Time,
) -> Option<[f64; 3]> {
    let value = common::current_value(eval.get(cx.stage), cx.stage, layer, attr, time)?;
    match value {
        Value::Vec3(v) => Some(v),
        _ => None,
    }
}

fn vec3_row(ui: &mut Ui, label: &str, values: &mut [f64; 3], speed: f64) -> Option<common::Edit> {
    ui.add_space(4.0);
    widgets::text_at(
        ui,
        ui.cursor().min + vec2(4.0, 2.0),
        Align2::LEFT_TOP,
        label,
        theme::TEXT_DIM,
    );
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let width = ((ui.available_width() - 6.0) / 3.0).max(36.0);
        let letters = ["X", "Y", "Z"];
        let colors = [theme::AXIS_X, theme::AXIS_Y, theme::AXIS_Z];
        let mut edit = None;
        for i in 0..3 {
            if let Some(live) =
                widgets::num_cell(ui, &mut values[i], letters[i], colors[i], width, speed, 3)
            {
                let v = Value::Vec3(*values);
                edit = Some(if live {
                    common::Edit::Live(v)
                } else {
                    common::Edit::Commit(v)
                });
            }
        }
        edit
    })
    .inner
}
