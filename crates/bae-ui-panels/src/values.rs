//! Values of properties in panels: numbers to drag and type, angles, vectors, colors,
//! switches; what an editor did ([`Edit`]); and the value a drag shows before its command runs
//! ([`Scrub`]).

use std::time::Instant;

use bae_model::{PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_ui::Accessible as _;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::theme::color;
use bae_ui::tr;
use bae_ui::widgets::{self, HotNumber};
use egui::{Color32, Id, Ui};

/// Chinese of this module.
pub const ZH: &[(&str, &str)] = &[("Revolutions", "圈数"), ("Degrees", "度")];

/// Unit drawn after a value.
fn suffix(attr: &str) -> &'static str {
    match attr {
        "transform:scale"
        | "transform:opacity"
        | "opacity"
        | "roundness"
        | "inner_roundness"
        | "outer_roundness"
        | "text:grouping_alignment"
        | "gradient_scale"
        | "wiggle_transform:scale"
        | "taper:start_length"
        | "taper:end_length"
        | "taper:start_width"
        | "taper:end_width"
        | "taper:start_ease"
        | "taper:end_ease"
        | "wave:amount" => "%",
        "transform:rotation"
        | "transform:rotation_x"
        | "transform:rotation_y"
        | "transform:orientation"
        | "rotation"
        | "transform:skew"
        | "transform:skew_axis"
        | "gradient_rotation"
        | "wiggle_transform:rotation"
        | "wave:phase" => "°",
        _ => "",
    }
}

fn decimals(attr: &str) -> usize {
    match attr {
        "transform:opacity" | "opacity" | "points" => 0,
        _ => 1,
    }
}

/// What a value editor did this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    None,
    /// A value is being typed: nothing changes yet, but the user is editing
    /// it (others on a shared project see so).
    Typing,
    /// Being dragged: preview only.
    Live(Value),
    /// Finished: run the command.
    Commit(Value),
    /// Given up: what was previewed is gone.
    Cancel,
}

/// The color swatch of a property in the Timeline and in Effect Controls.
const SWATCH: egui::Vec2 = egui::Vec2::new(32.0, 14.0);

enum Num {
    None,
    Typing,
    Live(f64),
    Commit(f64),
}

/// Moves the cursor of a left-to-right row to `x` (no-op when past it).
pub fn goto(ui: &mut Ui, x: f32) {
    let gap = x - ui.cursor().left();
    if gap > 0.0 {
        ui.add_space(gap);
    }
}

/// The least and greatest number of `attr` of the prim at `path`.
pub fn value_range(stage: &Stage, path: &PrimPath, attr: &str) -> Option<(f64, f64)> {
    bae_anim::value_range(&stage.prim(path)?, attr)
}

/// How a value editor draws its numbers.
#[derive(Clone, Copy, Debug, Default)]
pub struct NumStyle {
    /// Each number in a field this wide with the gray underline, the next
    /// one `step` on from the first (AE 26's Properties panel).
    pub field: Option<(f32, f32)>,
    /// Whole values without decimals ("960", "100%", "0x+0°").
    pub trim: bool,
    /// Components (bit 0 = X …) that differ across the edited properties:
    /// shown as "–" (AE 26's Properties panel with several layers or
    /// shapes selected).
    pub mixed: u8,
    /// Scale's or Size's Constrain Proportions chain is off: the components
    /// change on their own.
    pub unlinked: bool,
    /// The least and greatest number that can be entered
    /// ([`bae_anim::value_range`]).
    pub range: Option<(f64, f64)>,
}

/// A hot number whose scrubbed value is kept until the drag ends (one command per drag).
#[allow(clippy::too_many_arguments)]
fn number(
    ui: &mut Ui,
    id: Id,
    model: f64,
    attr: &str,
    suffix: &str,
    name: &str,
    tint: Color32,
    style: NumStyle,
) -> Num {
    let key = id.with("scrub");
    let mut v = ui.data(|d| d.get_temp::<f64>(key)).unwrap_or(model);
    let places = decimals(attr);
    // AE's Properties panel drops a whole value's decimals ("960", "100%").
    let mixed = style.mixed & 1 != 0;
    let display = |x: f64| {
        if mixed {
            "–".to_owned()
        } else {
            trimmed(x, places)
        }
    };
    let parse = |t: &str| widgets::eval(t);
    let resp = ui
        .push_id(id, |ui| {
            let mut hot = HotNumber::new(&mut v)
                .tint(tint)
                .decimals(places)
                .speed(if attr.ends_with("opacity") { 1.0 } else { 0.5 })
                .suffix(suffix)
                .label(name);
            if style.trim || mixed {
                hot = hot.text(&display, &parse);
            }
            if let Some((min, max)) = style.range {
                hot = hot.range(min..=max);
            }
            if let Some((width, _)) = style.field {
                hot = hot.field_width(width);
            }
            ui.add(hot)
        })
        .inner;
    if resp.drag_stopped_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.remove::<f64>(key));
        return Num::Commit(v);
    }
    if resp.dragged_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.insert_temp(key, v));
        return Num::Live(v);
    }
    if resp.changed() {
        return Num::Commit(v);
    }
    if resp.has_focus() {
        return Num::Typing;
    }
    Num::None
}

/// `style` for component `i` of a vector: its own mixed bit.
fn component(style: NumStyle, i: usize) -> NumStyle {
    NumStyle {
        mixed: (style.mixed >> i) & 1,
        ..style
    }
}

/// Values an enabled expression drives are red (AE).
pub const EXPRESSION_VALUE: Color32 = Color32::from_rgb(0xe0, 0x5a, 0x5a);

/// Editor for one property value (hot numbers, color swatch, checkbox, text).
/// `dims` limits vector components (2 for 2D layers). `name` is what screen
/// readers call the property ("Layer “Solid 1” · Position"); components get
/// X / Y / Z after it (issue #128).
#[allow(clippy::too_many_arguments)]
pub fn value_editor(
    ui: &mut Ui,
    id: Id,
    attr: &str,
    value: &Value,
    dims: usize,
    name: &str,
    expression: bool,
    range: Option<(f64, f64)>,
) -> Edit {
    value_editor_styled(
        ui,
        id,
        attr,
        value,
        dims,
        name,
        expression,
        NumStyle {
            range,
            ..NumStyle::default()
        },
    )
}

/// [`value_editor`] drawing its numbers in `style`; in fields, the
/// components start at the cursor, each `step` on from the last, and
/// rotation's "0x+0°" shares one field.
#[allow(clippy::too_many_arguments)]
pub fn value_editor_styled(
    ui: &mut Ui,
    id: Id,
    attr: &str,
    value: &Value,
    dims: usize,
    name: &str,
    expression: bool,
    style: NumStyle,
) -> Edit {
    let start = ui.cursor().left();
    let column = |ui: &mut Ui, i: usize| {
        if let Some((_, step)) = style.field {
            let gap = start + step * i as f32 - ui.cursor().left();
            if gap > 0.0 {
                ui.add_space(gap);
            }
        }
    };
    let fields = style.field.is_some();
    let tint = if expression {
        EXPRESSION_VALUE
    } else {
        color::ACCENT
    };
    let axis = |i: usize| bae_ui::a11y::context(&[name, ["X", "Y", "Z"][i.min(2)]]);
    let mut out = Edit::None;
    let mut apply = |n: Num, f: &dyn Fn(f64) -> Value| match n {
        Num::None => {}
        Num::Typing => {
            if out == Edit::None {
                out = Edit::Typing;
            }
        }
        Num::Live(v) => out = Edit::Live(f(v)),
        Num::Commit(v) => out = Edit::Commit(f(v)),
    };
    ui.spacing_mut().item_spacing.x = 4.0;
    match value {
        Value::Float(v)
            if attr.ends_with("rotation")
                || attr.ends_with("rotation_x")
                || attr.ends_with("rotation_y")
                || attr.ends_with("skew_axis") =>
        {
            // AE shows rotation as revolutions + degrees: 1x+30.0°.
            let revs = (v / 360.0).trunc();
            let deg = v - revs * 360.0;
            // In fields: "0x+0°" over one underline (AE's Properties panel).
            let plain = NumStyle {
                field: None,
                mixed: style.mixed & 1,
                ..style
            };
            let x0 = ui.cursor().left();
            if fields {
                ui.spacing_mut().item_spacing.x = 0.0;
            }
            let n = number(
                ui,
                id.with(0),
                revs,
                "points",
                "x+",
                &bae_ui::a11y::context(&[name, tr("Revolutions")]),
                tint,
                plain,
            );
            apply(n, &|r| Value::Float(r.trunc() * 360.0 + deg));
            if fields {
                // The numbers' insets would read as a space: "0x+0°" (AE).
                ui.add_space(-3.0);
            }
            let n = number(
                ui,
                id.with(1),
                deg,
                attr,
                "°",
                &bae_ui::a11y::context(&[name, tr("Degrees")]),
                tint,
                plain,
            );
            apply(n, &|d| Value::Float(revs * 360.0 + d));
            if let Some((width, _)) = style.field {
                let r = ui.min_rect();
                let right = (x0 + width + 14.0).max(ui.cursor().left());
                ui.painter().hline(
                    x0..=right,
                    r.center().y + 8.5,
                    egui::Stroke::new(1.0, color::UNDERLINE),
                );
                ui.add_space((right - ui.cursor().left()).max(0.0));
            }
        }
        Value::Float(v) => {
            let n = number(ui, id, *v, attr, suffix(attr), name, tint, style);
            apply(n, &|x| Value::Float(x));
        }
        Value::Int(v) => {
            let n = number(ui, id, *v as f64, "points", "", name, tint, style);
            apply(n, &|x| Value::Int(x.round() as i64));
        }
        Value::Vec2(v) | Value::Vec3([v @ .., _])
            if matches!(value, Value::Vec2(_)) || dims == 2 =>
        {
            let v = [v[0], v[1]];
            let z = match value {
                Value::Vec3(a) => Some(a[2]),
                _ => None,
            };
            let linked = (attr.ends_with("scale") || attr == "size") && !style.unlinked;
            for i in 0..2 {
                column(ui, i);
                let n = number(
                    ui,
                    id.with(i),
                    v[i],
                    attr,
                    if i == 1 || fields { suffix(attr) } else { "" },
                    &axis(i),
                    tint,
                    component(style, i),
                );
                apply(n, &|x| {
                    let mut w = v;
                    if linked && v[i] != 0.0 {
                        let f = x / v[i];
                        w = [v[0] * f, v[1] * f];
                    }
                    w[i] = x;
                    match z {
                        Some(z) => Value::Vec3([
                            w[0],
                            w[1],
                            if linked && v[i] != 0.0 {
                                z * x / v[i]
                            } else {
                                z
                            },
                        ]),
                        None => Value::Vec2(w),
                    }
                });
                if i == 0 && !fields {
                    ui.label(",");
                }
            }
        }
        Value::Vec3(v) => {
            let v = *v;
            let linked = attr.ends_with("scale") && !style.unlinked;
            // Orientation: each angle with its degree sign, 0.0°,0.0°,0.0° (AE).
            let each = attr.ends_with("orientation");
            for i in 0..3 {
                column(ui, i);
                let n = number(
                    ui,
                    id.with(i),
                    v[i],
                    attr,
                    if i == 2 || fields || each {
                        suffix(attr)
                    } else {
                        ""
                    },
                    &axis(i),
                    tint,
                    component(style, i),
                );
                apply(n, &|x| {
                    let mut w = v;
                    if linked && v[i] != 0.0 {
                        let f = x / v[i];
                        w = [v[0] * f, v[1] * f, v[2] * f];
                    }
                    w[i] = x;
                    Value::Vec3(w)
                });
                if i < 2 && !fields {
                    ui.label(",");
                }
            }
        }
        Value::Color(c) => {
            // AE: the swatch opens the Color Picker, the eyedropper beside it
            // takes a color from the window.
            let edit = color_picker::color_button(ui, id, &mut c.clone(), SWATCH, name, name);
            match edit {
                ColorEdit::Live(c) => out = Edit::Live(Value::Color(c)),
                ColorEdit::Commit(c) => out = Edit::Commit(Value::Color(c)),
                ColorEdit::Cancel => out = Edit::Cancel,
                ColorEdit::None => {}
            }
            if let Some([r, g, b]) = color_picker::eyedropper_button(ui, id.with("dropper")) {
                out = Edit::Commit(Value::Color([r, g, b, c[3]]));
            }
        }
        Value::Bool(b) => {
            let mut b2 = *b;
            if widgets::checkbox(ui, &mut b2, "")
                .labeled_toggle(egui::WidgetType::Checkbox, name, b2)
                .changed()
            {
                out = Edit::Commit(Value::Bool(b2));
            }
        }
        Value::TextDocument(doc) => {
            let key = id.with("text");
            let mut text = ui
                .data(|d| d.get_temp::<String>(key))
                .unwrap_or_else(|| doc.text.clone());
            let resp = ui
                .add(
                    egui::TextEdit::singleline(&mut text)
                        .desired_width(160.0)
                        .text_color(color::TEXT_STRONG),
                )
                .labeled(egui::WidgetType::TextEdit, name);
            if resp.changed() {
                ui.data_mut(|d| d.insert_temp(key, text.clone()));
            }
            if resp.lost_focus() {
                ui.data_mut(|d| d.remove::<String>(key));
                if text != doc.text {
                    let mut d = (**doc).clone();
                    d.set_text(&text);
                    out = Edit::Commit(Value::TextDocument(Box::new(d)));
                }
            }
        }
        Value::Enum(s) | Value::String(s) => {
            ui.label(egui::RichText::new(s).color(color::TEXT_DIM));
        }
        _ => {}
    }
    out
}

/// `v` with up to `decimals` places and no trailing zeros (“72”, “86.4”).
pub fn trimmed(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

/// `base` moved by `to - from`, as far as `range` goes (numbers and vectors;
/// other values become `to`).
pub fn offset(base: &Value, from: &Value, to: &Value, range: Option<(f64, f64)>) -> Value {
    let (min, max) = range.unwrap_or((f64::MIN, f64::MAX));
    let moved = |b: f64, f: f64, t: f64| (b + (t - f)).clamp(min, max);
    match (base, from, to) {
        (Value::Float(b), Value::Float(f), Value::Float(t)) => Value::Float(moved(*b, *f, *t)),
        (Value::Int(b), Value::Int(f), Value::Int(t)) => {
            Value::Int(moved(*b as f64, *f as f64, *t as f64).round() as i64)
        }
        (Value::Vec2(b), Value::Vec2(f), Value::Vec2(t)) => {
            Value::Vec2(std::array::from_fn(|i| moved(b[i], f[i], t[i])))
        }
        (Value::Vec3(b), Value::Vec3(f), Value::Vec3(t)) => {
            Value::Vec3(std::array::from_fn(|i| moved(b[i], f[i], t[i])))
        }
        _ => to.clone(),
    }
}

/// A value being dragged in a panel, previewed by the viewer before the command runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Scrub {
    pub auto_key: bool,
    pub path: PrimPath,
    pub attr: String,
    pub value: Value,
    /// The same property on the other selected layers (or selected across
    /// layers), changing with it: path and its value.
    pub peers: Vec<(PrimPath, Value)>,
    /// Comp time of the drag (a keyframe there when the property is animated).
    pub time: Time,
    /// The drag ended and its command was sent: still shown until it runs
    /// (the stage revision then changes), so the panels never flash the old
    /// value. With the revision it was sent at.
    pub committed: Option<(u64, Instant)>,
}

impl Scrub {
    /// Every prim the drag changes, with its value.
    pub fn targets(&self) -> impl Iterator<Item = (&PrimPath, &Value)> {
        std::iter::once((&self.path, &self.value)).chain(self.peers.iter().map(|(p, v)| (p, v)))
    }

    /// What the evaluators show while the drag lasts: each target's attribute
    /// as the commit will leave it ([`bae_motion::keys::specs_with_edits`]).
    pub fn overrides(&self, stage: &Stage) -> Vec<bae_anim::AttrOverride> {
        let edits = self.targets().filter(|(p, _)| stage.has_prim(p));
        let edits = edits.map(|(p, v)| bae_motion::keys::ValueEdit {
            path: p.clone(),
            attr: self.attr.clone(),
            time: query::to_key_time(stage, p, self.time),
            value: v.clone(),
        });
        bae_motion::keys::specs_with_edits(stage, edits.collect(), self.auto_key)
            .into_iter()
            .map(|(prim, attr, spec)| bae_anim::AttrOverride { prim, attr, spec })
            .collect()
    }

    /// The previewed value of `attr` of `path`, if the drag changes it.
    pub fn value_for(&self, path: &PrimPath, attr: &str) -> Option<&Value> {
        if self.attr != attr {
            return None;
        }
        self.targets().find(|(p, _)| *p == path).map(|(_, v)| v)
    }
}
