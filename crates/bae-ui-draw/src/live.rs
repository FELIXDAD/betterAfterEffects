//! The numbers of live shapes in the Transform panel: corners of rectangles, sides of polygons,
//! points of stars, the angles of a pie.

use bae_model::{PREVIEW, PrimPath, Stage, Value};
use bae_ui::PanelContext;
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui::theme::color;
use bae_ui::widgets::{self, HotNumber, NumberKeys};
use bae_ui_panels::table::{Step, Unit};
use egui::{PointerButton, Ui};
use serde_json::{Map, Value as Json, json};

use crate::i18n::tr;

/// A number of a shape, how it is called, and where it can go.
struct Field {
    attrs: &'static [&'static str],
    name: &'static str,
    range: [f64; 2],
    unit: &'static str,
    whole: bool,
}

const fn field(attrs: &'static [&'static str], name: &'static str, unit: &'static str) -> Field {
    Field {
        attrs,
        name,
        range: [0.0, 16_383.0],
        unit,
        whole: false,
    }
}

const ALL: &[&str] = &["corner_1", "corner_2", "corner_3", "corner_4"];
/// As they lie: the lower left one is the last.
const CORNERS: [Field; 4] = [
    field(&["corner_1"], "Top Left:", "length"),
    field(&["corner_2"], "Top Right:", "length"),
    field(&["corner_4"], "Bottom Left:", "length"),
    field(&["corner_3"], "Bottom Right:", "length"),
];
const LINKED: [Field; 4] = [
    field(ALL, "Top Left:", "length"),
    field(ALL, "Top Right:", "length"),
    field(ALL, "Bottom Left:", "length"),
    field(ALL, "Bottom Right:", "length"),
];
const SIDES: Field = Field {
    range: [3.0, 1000.0],
    whole: true,
    ..field(&["sides"], "Sides:", "")
};
const POINTS: Field = Field {
    name: "Points:",
    ..SIDES
};
const INNER: Field = Field {
    range: [0.0, 100.0],
    ..field(&["inner"], "Inner Radius:", "percent")
};
const START: Field = Field {
    range: [0.0, 360.0],
    ..field(&["pie_start"], "Start Angle:", "angle")
};
const END: Field = Field {
    range: [0.0, 360.0],
    ..field(&["pie_end"], "End Angle:", "angle")
};

const KINDS: [(&str, &str); 3] = [
    ("round", "Round"),
    ("inverted_round", "Inverted Round"),
    ("chamfer", "Chamfer"),
];

#[derive(Debug, Default)]
pub struct Live {
    /// All four corners go together.
    apart: bool,
    shown: Option<Json>,
}

/// What all of `paths` are. `None`: not the same, or not live.
fn kind(stage: &Stage, paths: &[PrimPath]) -> Option<String> {
    let mut all = paths.iter().map(|p| {
        let view = stage.prim(p)?;
        let kind = view.value("shape:kind")?.as_str()?;
        (kind != "none").then(|| kind.to_owned())
    });
    let first = all.next()??;
    all.all(|k| k.as_ref() == Some(&first)).then_some(first)
}

/// What all have there. `None`: not the same.
fn value(stage: &Stage, paths: &[PrimPath], attr: &str, or: &Value) -> Option<Value> {
    let attr = format!("shape:{attr}");
    let mut all = paths.iter().map(|p| {
        let view = stage.prim(p);
        let value = view.and_then(|v| v.static_value(&attr));
        value.unwrap_or_else(|| or.clone())
    });
    let first = all.next()?;
    all.all(|v| v == first).then_some(first)
}

impl Live {
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        paths: &[PrimPath],
        unit: impl Fn(&str) -> Unit,
    ) {
        let kind = kind(cx.stage, paths);
        let (title, fields): (_, &[Field]) = match kind.as_deref() {
            Some("rectangle") if self.apart => ("Rectangle Properties:", &CORNERS),
            Some("rectangle") => ("Rectangle Properties:", &LINKED),
            Some("ellipse") => ("Ellipse Properties:", &[START, END]),
            Some("polygon") => ("Polygon Properties:", &[SIDES]),
            Some("star") => ("Star Properties:", &[POINTS, INNER]),
            _ => {
                ui.vertical_centered(|ui| {
                    ui.add_space(4.0);
                    ui.colored_label(color::TEXT_DIM, tr("No Shape Properties"));
                });
                return;
            }
        };
        ui.label(tr(title));
        let is_box = kind.as_deref() == Some("rectangle");
        for pair in fields.chunks(2) {
            ui.horizontal(|ui| {
                for field in pair {
                    self.field(ui, cx, paths, field, unit(field.unit));
                }
            });
        }
        if !is_box {
            return;
        }
        ui.horizontal(|ui| {
            let mut linked = !self.apart;
            if widgets::checkbox(ui, &mut linked, tr("Link Corner Radius Values")).changed() {
                self.apart = !linked;
            }
        });
        // (One kind for all of them.)
        let round = Value::Enum("round".into());
        let now = value(cx.stage, paths, "corner_kind_1", &round);
        let now = now.as_ref().and_then(Value::as_str).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(tr("Corner Type:"));
            for (id, name) in KINDS {
                if widgets::radio(ui, now == id, tr(name)).clicked() && now != id {
                    let set = (1..=4).map(|n| {
                        let value = json!(Value::Enum(id.into()));
                        (format!("corner_kind_{n}"), value)
                    });
                    self.run(cx, paths, set.collect(), Step::Done);
                }
            }
        });
    }

    fn field(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        paths: &[PrimPath],
        field: &Field,
        unit: Unit,
    ) {
        let first = field.attrs[0];
        let or = match first {
            "sides" => Value::Int(6),
            "inner" => Value::Float(50.0),
            _ => Value::Float(0.0),
        };
        let all = field.attrs.iter();
        let all: Vec<Option<Value>> = all.map(|a| value(cx.stage, paths, a, &or)).collect();
        let is = all[0].as_ref().and_then(Value::as_f64);
        let mixed = is.is_none() || all.iter().any(|v| *v != all[0]);
        let key = ui.id().with(("live", field.name));
        let dragged: Option<f64> = ui.data(|d| d.get_temp(key));
        let mut number = dragged.unwrap_or(is.unwrap_or(0.0) * unit.times);
        ui.label(tr(field.name));
        let hot = HotNumber::new(&mut number)
            .range(field.range[0] * unit.times..=field.range[1] * unit.times)
            .decimals(if field.whole { 0 } else { 2 })
            .suffix(unit.sign)
            .field_width(58.0)
            .keys(NumberKeys::Illustrator)
            .mixed(mixed)
            .label(tr(field.name));
        let response = ui.add(hot);
        let set = |number: f64| -> Map<String, Json> {
            let value = match field.whole {
                true => Value::Int(number.round() as i64),
                false => Value::Float(number / unit.times),
            };
            let one = |a: &&str| ((*a).to_owned(), json!(value));
            field.attrs.iter().map(one).collect()
        };
        if response.drag_stopped_by(PointerButton::Primary) {
            ui.data_mut(|d| d.remove::<f64>(key));
            self.run(cx, paths, set(number), Step::Done);
        } else if response.dragged_by(PointerButton::Primary) {
            ui.data_mut(|d| d.insert_temp(key, number));
            self.run(cx, paths, set(number), Step::Going);
        } else if response.changed() {
            self.run(cx, paths, set(number), Step::Done);
        }
    }

    fn run(
        &mut self,
        cx: &mut PanelContext<'_>,
        paths: &[PrimPath],
        set: Map<String, Json>,
        step: Step,
    ) {
        let params = json!({"objects": paths, "set": set});
        if step == Step::Going && self.shown.as_ref() == Some(&params) {
            return;
        }
        if self.shown.take().is_some() {
            cx.invoke(REVERT_PREVIEW);
        }
        let mut does = params.clone();
        if step == Step::Going {
            does[PREVIEW] = true.into();
            self.shown = Some(params);
        }
        cx.invoke_with("art.set_shape", does);
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("No Shape Properties", "无形状属性"),
    ("Shape Properties", "形状属性"),
    ("Rectangle Properties:", "矩形属性："),
    ("Ellipse Properties:", "椭圆属性："),
    ("Polygon Properties:", "多边形属性："),
    ("Star Properties:", "星形属性："),
    ("Top Left:", "左上："),
    ("Top Right:", "右上："),
    ("Bottom Left:", "左下："),
    ("Bottom Right:", "右下："),
    ("Sides:", "边数："),
    ("Points:", "角点数："),
    ("Inner Radius:", "内径："),
    ("Start Angle:", "起始角度："),
    ("End Angle:", "结束角度："),
    ("Link Corner Radius Values", "链接圆角半径值"),
    ("Corner Type:", "边角类型："),
    ("Round", "圆角"),
    ("Inverted Round", "反向圆角"),
    ("Chamfer", "倒角"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};

    #[test]
    fn corners_get_round_together() {
        let mut desk = Desk::new(vec![
            rectangle([0.0, 0.0, 60.0, 40.0], &[]),
            rectangle([90.0, 0.0, 60.0, 40.0], &[]),
        ]);
        let paths = desk.objects.clone();
        assert_eq!(kind(&desk.stage, &paths).as_deref(), Some("rectangle"));
        let mut live = Live::default();
        let set = |r: f64| -> Map<String, Json> {
            let one = |a: &&str| ((*a).to_owned(), json!(Value::Float(r)));
            ALL.iter().map(one).collect()
        };
        for (r, step) in [(5.0, Step::Going), (8.0, Step::Going), (9.0, Step::Done)] {
            desk.go(|cx| live.run(cx, &paths, set(r), step));
            let is = value(&desk.stage, &paths, "corner_3", &Value::Float(0.0));
            assert_eq!(is, Some(Value::Float(r)));
        }
        desk.undo();
        let is = value(&desk.stage, &paths, "corner_3", &Value::Float(0.0));
        assert_eq!(is, Some(Value::Float(0.0)));
    }
}
