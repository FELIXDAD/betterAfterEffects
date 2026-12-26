//! The Properties panel: where the selected objects are, how large, and what they are painted with.
//!
//! A number that is dragged and a color that is picked only show (`live_preview`) until they are
//! let go of: that is one command.

use crate::i18n::tr;
use bae_draw::look;
use bae_model::{PREVIEW, PrimPath, Value};
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::theme::{self, color};
use bae_ui::widgets::HotNumber;
use bae_ui::{Panel, PanelContext, PanelSpawn};
use egui::{Ui, vec2};
use serde_json::{Value as Json, json};

use crate::canvas::select::Frame;
use crate::state::{self, SharedDraw};

const LABEL: f32 = 72.0;
const NUMBER: f32 = 64.0;

pub struct Properties {
    state: SharedDraw,
    /// The command that is being shown.
    shown: Option<Json>,
}

/// What a control did in this frame.
enum Did<T> {
    Nothing,
    Shows(T),
    Sets(T),
    Cancels,
}

impl Properties {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        Properties {
            state: state::of(spawn.resources),
            shown: None,
        }
    }

    /// Runs or shows `command` with what a control did.
    fn run<T>(
        &mut self,
        cx: &mut PanelContext<'_>,
        did: Did<T>,
        command: &str,
        params: impl Fn(T) -> Json,
    ) {
        match did {
            Did::Nothing => {}
            Did::Shows(value) => {
                let params = params(value);
                if self.shown.as_ref() == Some(&params) {
                    return;
                }
                if self.shown.is_some() {
                    cx.invoke(REVERT_PREVIEW);
                }
                let mut shown = params.clone();
                shown[PREVIEW] = true.into();
                cx.invoke_with(command, shown);
                self.shown = Some(params);
            }
            Did::Sets(value) => {
                self.shown = None;
                cx.invoke_with(command, params(value));
            }
            Did::Cancels => {
                if self.shown.take().is_some() {
                    cx.invoke(REVERT_PREVIEW);
                }
            }
        }
    }

    fn place(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, selection: &[PrimPath]) {
        let Some(frame) = Frame::of(cx.stage, selection) else {
            return;
        };
        let middle = frame.to * frame.area.center();
        let size = [frame.area.width(), frame.area.height()];
        heading(ui, tr("Transform"));
        ui.horizontal(|ui| {
            for (k, name) in ["X", "Y"].into_iter().enumerate() {
                let was = [middle.x, middle.y][k];
                let did = number(ui, name, was, " pt", 1.0, f64::NEG_INFINITY);
                self.run(cx, did, "art.transform", |now| {
                    let mut by = [0.0; 2];
                    by[k] = now - was;
                    json!({"objects": selection, "move": by})
                });
            }
        });
        ui.horizontal(|ui| {
            for (k, name) in ["W", "H"].into_iter().enumerate() {
                let was = size[k];
                let did = number(ui, name, was, " pt", 1.0, 0.001);
                self.run(cx, did, "art.transform", |now| {
                    let mut scale = [100.0; 2];
                    scale[k] = if was > 0.0 { now / was * 100.0 } else { 100.0 };
                    json!({
                        "objects": selection,
                        "about": [middle.x, middle.y],
                        "scale": scale,
                        "scale_axis": frame.turned,
                    })
                });
            }
        });
        ui.horizontal(|ui| {
            let was = frame.turned;
            let did = number(ui, tr("Rotate"), was, "°", 1.0, f64::NEG_INFINITY);
            self.run(cx, did, "art.transform", |now| {
                let about = [middle.x, middle.y];
                json!({"objects": selection, "about": about, "rotate": now - was})
            });
        });
    }

    fn look(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, selection: &[PrimPath]) {
        let Some(view) = selection.first().and_then(|o| cx.stage.prim(o)) else {
            return;
        };
        let number_of =
            |attr: &str, or: f64| view.value(attr).and_then(Value::as_f64).unwrap_or(or);
        let kind = |item: &str| {
            let kind = view.value(&look::attr(item, "kind"));
            kind.and_then(Value::as_str).unwrap_or("none").to_owned()
        };
        let color_of = |item: &str| match view.value(&look::attr(item, "color")) {
            Some(Value::Color(c)) => *c,
            _ => [0.0, 0.0, 0.0, 1.0],
        };
        let set = |set: Json| json!({"objects": selection, "set": set});
        heading(ui, tr("Appearance"));
        for (item, name) in [("fill", tr("Fill")), ("stroke", tr("Stroke"))] {
            let kind = kind(item);
            let mut rgba = color_of(item);
            ui.horizontal(|ui| {
                label(ui, name);
                let says = match kind.as_str() {
                    "none" => format!("{name} · {}", tr("None")),
                    _ => name.to_owned(),
                };
                let size = vec2(26.0, 18.0);
                let did = match color_picker::color_button(ui, item, &mut rgba, size, name, &says) {
                    ColorEdit::None => Did::Nothing,
                    ColorEdit::Live(c) => Did::Shows(c),
                    ColorEdit::Commit(c) => Did::Sets(c),
                    ColorEdit::Cancel => Did::Cancels,
                };
                self.run(cx, did, "art.set_look", |c| {
                    set(json!({
                        look::attr(item, "kind"): {"type": "enum", "value": "color"},
                        look::attr(item, "color"): {"type": "color", "value": c},
                    }))
                });
                let is = match kind.as_str() {
                    "none" => tr("None"),
                    "gradient" => tr("Gradient"),
                    "pattern" => tr("Pattern"),
                    "swatch" => tr("Swatch"),
                    _ => "",
                };
                if !is.is_empty() {
                    ui.colored_label(color::TEXT_DIM, is);
                } else {
                    let none = ui
                        .small_button(tr("None"))
                        .on_hover_text(tr("No fill or stroke"));
                    if none.clicked() {
                        let none = json!({"type": "enum", "value": "none"});
                        cx.invoke_with(
                            "art.set_look",
                            set(json!({look::attr(item, "kind"): none})),
                        );
                    }
                }
                if item == "stroke" && kind != "none" {
                    let was = number_of("stroke:width", 1.0);
                    let did = number(ui, "", was, " pt", 0.1, 0.0);
                    self.run(cx, did, "art.set_look", |now| {
                        set(json!({"stroke:width": {"type": "float", "value": now}}))
                    });
                }
            });
        }
        ui.horizontal(|ui| {
            let was = number_of("transform:opacity", 100.0);
            let did = number(ui, tr("Opacity"), was, " %", 1.0, 0.0);
            self.run(cx, did, "art.set_look", |now| {
                let now = now.min(100.0);
                set(json!({"transform:opacity": {"type": "float", "value": now}}))
            });
        });
    }
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new(text)
            .color(color::TEXT_STRONG)
            .font(theme::body()),
    );
    ui.add_space(2.0);
}

fn label(ui: &mut Ui, text: &str) {
    let size = vec2(LABEL, ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(LABEL);
            ui.colored_label(color::TEXT, text);
        },
    );
}

/// A number with its name before it.
fn number(ui: &mut Ui, name: &str, was: f64, unit: &str, speed: f64, least: f64) -> Did<f64> {
    if !name.is_empty() {
        match name.chars().count() {
            1 => _ = ui.colored_label(color::TEXT, name),
            _ => label(ui, name),
        }
    }
    let key = ui.id().with(("draw.number", name, unit));
    // (While it is dragged the project shows the new value; the drag goes on from its own.)
    let dragged: Option<f64> = ui.data(|d| d.get_temp(key));
    let mut now = dragged.unwrap_or(was);
    let trimmed = |v: f64| {
        let text = format!("{v:.3}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if text == "-0" { "0" } else { text }.to_owned()
    };
    let hot = HotNumber::new(&mut now)
        .speed(speed)
        .decimals(3)
        .suffix(unit)
        .range(least..=f64::INFINITY)
        .field_width(NUMBER)
        .text(&trimmed, &bae_ui::widgets::eval)
        .label(if name.is_empty() { tr("Weight") } else { name });
    let response = ui.add(hot);
    let primary = egui::PointerButton::Primary;
    if response.drag_stopped_by(primary) {
        ui.data_mut(|d| d.remove::<f64>(key));
        return Did::Sets(now);
    }
    if response.dragged_by(primary) {
        ui.data_mut(|d| d.insert_temp(key, now));
        return if now == was {
            Did::Nothing
        } else {
            Did::Shows(now)
        };
    }
    match response.changed() && now != was {
        true => Did::Sets(now),
        false => Did::Nothing,
    }
}

impl Panel for Properties {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let selection = self.state.lock().selection(cx.stage);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.add_space(6.0);
                let what = match selection.len() {
                    0 => tr("No Selection").to_owned(),
                    1 => crate::layers::name_of(cx.stage, &selection[0]),
                    n => tr("{n} objects").replace("{n}", &n.to_string()),
                };
                ui.label(egui::RichText::new(what).color(color::TEXT_STRONG));
                if !selection.is_empty() {
                    self.place(ui, cx, &selection);
                    self.look(ui, cx, &selection);
                }
            });
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Transform", "变换"),
    ("Rotate", "旋转"),
    ("Appearance", "外观"),
    ("Fill", "填色"),
    ("Stroke", "描边"),
    ("Weight", "粗细"),
    ("Opacity", "不透明度"),
    ("None", "无"),
    ("Gradient", "渐变"),
    ("Pattern", "图案"),
    ("Swatch", "色板"),
    ("No fill or stroke", "不填色，或不描边"),
    ("No Selection", "未选择对象"),
    ("{n} objects", "{n} 个对象"),
];
