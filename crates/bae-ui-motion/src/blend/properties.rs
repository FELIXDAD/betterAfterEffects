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
        if self.tab == 7 {
            egui::ScrollArea::vertical().show(&mut col, |ui| {
                if !layer
                    .as_ref()
                    .is_some_and(|path| crate::toon::panel(ui, cx, path, time))
                {
                    ui.label(text("Select a mesh or a model"));
                }
            });
            return;
        }
        if self.tab != 5 {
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
            if i != 5 && i != 7 {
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
