//! AE's property value dialogs: Layer ▸ Transform ▸ Anchor Point…, Position…
//! (Cmd/Ctrl+Shift+P), Scale…, Orientation… (Cmd/Ctrl+Alt+Shift+R), Rotation…
//! (Cmd/Ctrl+Shift+R) and Opacity… (Cmd/Ctrl+Shift+O), and the keyframe menu's
//! Edit Value… for those properties. The dialog shows the first target's value
//! at the current time (or the keyframe's time); OK sets it on every target in
//! one undo step (`attr.set_many`: a keyframe where the property is animated).

use bae_anim::glam::DVec3;
use bae_model::{PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_ui::dialog::{self, Outcome};
use bae_ui::theme::color;
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use serde_json::json;

use super::fields;
use bae_ui::widgets::menu_dropdown;

/// Which transform property the dialog edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    AnchorPoint,
    Position,
    Scale,
    Orientation,
    Rotation,
    Opacity,
}

impl Kind {
    /// The kind for a Layer ▸ Transform item's `attr` parameter.
    pub fn from_param(attr: &str) -> Option<Kind> {
        Some(match attr {
            "anchor_point" => Kind::AnchorPoint,
            "position" => Kind::Position,
            "scale" => Kind::Scale,
            "orientation" => Kind::Orientation,
            "rotation" => Kind::Rotation,
            "opacity" => Kind::Opacity,
            _ => return None,
        })
    }

    /// The kind that edits a keyframe of `attr` (Edit Value…), and the rotation
    /// axis it is.
    pub fn of_attr(attr: &str) -> Option<Kind> {
        Some(match attr {
            "transform:anchor_point" => Kind::AnchorPoint,
            "transform:position" => Kind::Position,
            "transform:scale" => Kind::Scale,
            "transform:orientation" => Kind::Orientation,
            "transform:rotation" | "transform:rotation_x" | "transform:rotation_y" => {
                Kind::Rotation
            }
            "transform:opacity" => Kind::Opacity,
            _ => return None,
        })
    }

    fn title(self) -> &'static str {
        match self {
            Kind::AnchorPoint => "Anchor Point",
            Kind::Position => "Position",
            Kind::Scale => "Scale",
            Kind::Orientation => "Orientation",
            Kind::Rotation => "Rotation",
            Kind::Opacity => "Opacity",
        }
    }

    fn attr(self) -> &'static str {
        match self {
            Kind::AnchorPoint => "transform:anchor_point",
            Kind::Position => "transform:position",
            Kind::Scale => "transform:scale",
            Kind::Orientation => "transform:orientation",
            Kind::Rotation => "transform:rotation",
            Kind::Opacity => "transform:opacity",
        }
    }

    /// The Units menu (AE: Anchor Point in source terms, Position in comp
    /// terms, Scale in percent of the source or pixels).
    fn units(self) -> &'static [Unit] {
        match self {
            Kind::AnchorPoint => &[
                Unit::Pixels,
                Unit::Inches,
                Unit::Millimeters,
                Unit::OfSource,
            ],
            Kind::Position => &[Unit::Pixels, Unit::Inches, Unit::Millimeters, Unit::OfComp],
            Kind::Scale => &[
                Unit::Pixels,
                Unit::Inches,
                Unit::Millimeters,
                Unit::OfSource,
                Unit::OfComp,
            ],
            _ => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Pixels,
    Inches,
    Millimeters,
    OfSource,
    OfComp,
}

impl Unit {
    fn name(self) -> &'static str {
        match self {
            Unit::Pixels => "pixels",
            Unit::Inches => "inches",
            Unit::Millimeters => "millimeters",
            Unit::OfSource => "% of source",
            Unit::OfComp => "% of composition",
        }
    }

    /// The unit after a value ("960 px").
    fn suffix(self) -> &'static str {
        match self {
            Unit::Pixels => "px",
            Unit::Inches => "in",
            Unit::Millimeters => "mm",
            Unit::OfSource | Unit::OfComp => "%",
        }
    }
}

/// Scale ▸ Preserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Preserve {
    None,
    Xy,
    Xyz,
}

/// One layer the dialog sets, with the key time (layer time) to set it at.
#[derive(Clone, Debug)]
struct Target {
    layer: PrimPath,
    time: Time,
    /// Position in separate X / Y / Z properties.
    separate: bool,
}

/// The open value dialog.
#[derive(Clone, Debug)]
pub struct TransformValue {
    kind: Kind,
    targets: Vec<Target>,
    three_d: bool,
    /// Rotation attributes the rows edit (X, Y, Z for a 3D layer).
    axes: Vec<&'static str>,
    /// The values in pixels / percent / degrees (rotations: one per axis).
    values: [f64; 3],
    unit: Unit,
    preserve: Preserve,
    include_par: bool,
    /// The first value opens edited (AE); Preview: the project shows the
    /// values while the dialog is open.
    first: bool,
    preview: bool,
    live: super::live::LivePreview,
    /// Source size of the first target (pixels), comp size and pixel aspect.
    source: [f64; 2],
    comp: [f64; 2],
    par: f64,
}

impl TransformValue {
    /// The dialog for `layers` at comp time `now` (Layer ▸ Transform), or for
    /// one keyframe of `attr` (`layers` = its layer, `now` its comp time).
    pub(crate) fn new(
        stage: &Stage,
        comp: &PrimPath,
        layers: &[PrimPath],
        now: Time,
        kind: Kind,
        key_attr: Option<&str>,
    ) -> Option<Self> {
        let info = query::comp_info(stage, comp)?;
        let eval = bae_anim::Evaluator::new()
            .evaluate_comp(stage, comp, now)
            .ok()?;
        let first = eval.layers.iter().find(|l| layers.contains(&l.path))?;
        let three_d = first.switches.three_d;
        if kind == Kind::Orientation && !three_d {
            return None;
        }
        let t = first.transform;
        let size = crate::render::layer_bounds(first)
            .map_or([f64::from(info.width), f64::from(info.height)], |(a, b)| {
                [b.x - a.x, b.y - a.y]
            });
        let axes: Vec<&'static str> = match key_attr {
            Some("transform:rotation_x") => vec!["transform:rotation_x"],
            Some("transform:rotation_y") => vec!["transform:rotation_y"],
            Some(_) => vec!["transform:rotation"],
            None if three_d => vec![
                "transform:rotation_x",
                "transform:rotation_y",
                "transform:rotation",
            ],
            None => vec!["transform:rotation"],
        };
        let v3 = |v: DVec3| [v.x, v.y, v.z];
        let values = match kind {
            Kind::AnchorPoint => v3(t.anchor_point),
            Kind::Position => v3(t.position),
            Kind::Scale => v3(t.scale),
            Kind::Orientation => v3(t.orientation),
            Kind::Rotation => {
                let of = |a: &str| match a {
                    "transform:rotation_x" => t.rotation.x,
                    "transform:rotation_y" => t.rotation.y,
                    _ => t.rotation.z,
                };
                let mut r = [0.0; 3];
                for (i, a) in axes.iter().enumerate() {
                    r[i] = of(a);
                }
                r
            }
            Kind::Opacity => [t.opacity, 0.0, 0.0],
        };
        let targets = layers
            .iter()
            .filter(|l| !query::is_locked(stage, l))
            .map(|l| Target {
                layer: l.clone(),
                time: query::to_key_time(stage, l, now),
                separate: stage
                    .prim(l)
                    .and_then(|v| query::static_value(&v, "transform:separate_dimensions"))
                    .and_then(|v| v.as_bool())
                    == Some(true),
            })
            .collect::<Vec<_>>();
        if targets.is_empty() {
            return None;
        }
        let mut dialog = TransformValue {
            kind,
            targets,
            three_d,
            axes,
            values,
            unit: if kind == Kind::Scale {
                Unit::OfSource
            } else {
                kind.units().first().copied().unwrap_or(Unit::Pixels)
            },
            // AE: Scale keeps the aspect ratio (the link on).
            preserve: if three_d { Preserve::Xyz } else { Preserve::Xy },
            include_par: false,
            first: true,
            preview: true,
            live: Default::default(),
            source: size,
            comp: [f64::from(info.width), f64::from(info.height)],
            par: info.pixel_aspect,
        };
        dialog.live = super::live::LivePreview::opened_with(dialog.commands(stage));
        Some(dialog)
    }

    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let id = Id::new("bae-ui-motion.transform-value");
        let shown = dialog::window(ctx, id, tr(self.kind.title()), |ui| self.body(ui, id));
        let commands = self.commands(cx.stage);
        let open = match shown {
            Some(Outcome::Ok) => {
                self.live.finish(cx, commands);
                return false;
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        };
        if open && self.preview {
            self.live.show(cx, commands);
        } else {
            self.live.revert(cx);
        }
        open
    }

    /// The command the values come to (none when no target changes).
    fn commands(&self, stage: &Stage) -> super::live::Commands {
        let edits = self.edits(stage);
        if edits.is_empty() {
            Vec::new()
        } else {
            vec![("attr.set_many", json!({ "edits": edits }))]
        }
    }

    /// Pixels per unit on axis `i` (0 = x, 1 = y; z uses pixels).
    fn per_unit(&self, i: usize) -> f64 {
        match self.unit {
            Unit::Pixels => 1.0,
            Unit::Inches => 72.0,
            Unit::Millimeters => 72.0 / 25.4,
            Unit::OfSource if i < 2 => self.source[i].max(1e-9) / 100.0,
            Unit::OfComp if i < 2 => self.comp[i].max(1e-9) / 100.0,
            _ => 1.0,
        }
    }

    /// What one percent of Scale is on axis `i` in the dialog's unit.
    fn scale_unit(&self, i: usize) -> f64 {
        if i > 1 {
            return 1.0;
        }
        match self.unit {
            Unit::OfSource => 1.0,
            Unit::Pixels => self.scale_px(i),
            Unit::Inches => self.scale_px(i) / 72.0,
            Unit::Millimeters => self.scale_px(i) * 25.4 / 72.0,
            Unit::OfComp => self.scale_px(i) * 100.0 / self.comp[i].max(1e-9),
        }
    }

    /// Scale in pixels: the source size times the scale (and the comp's pixel
    /// aspect ratio across with Include Pixel Aspect Ratio).
    fn scale_px(&self, i: usize) -> f64 {
        let par = if i == 0 && self.include_par {
            self.par
        } else {
            1.0
        };
        self.source.get(i).copied().unwrap_or(100.0) * par / 100.0
    }

    fn body(&mut self, ui: &mut Ui, id: Id) -> Outcome {
        fields::rows(ui);
        ui.set_width(match self.kind {
            Kind::Scale => 251.0,
            _ => fields::value_width(ui),
        });
        let mut first_value = std::mem::take(&mut self.first);
        let first = &mut first_value;
        let n = if self.three_d { 3 } else { 2 };
        // The unit after a value; pixels where the unit is of an area.
        let unit = |i: usize, other: &str| match i {
            0 | 1 => format!(" {}", tr(self.unit.suffix())),
            _ => other.to_owned(),
        };
        let units = [unit(0, ""), unit(1, ""), unit(2, "")];
        match self.kind {
            Kind::AnchorPoint | Kind::Position => {
                let pixels = format!(" {}", tr("px"));
                for (i, label) in ["X:", "Y:", "Z:"].into_iter().enumerate().take(n) {
                    let k = self.per_unit(i);
                    let unit = if i < 2 { &units[i] } else { &pixels };
                    let mut shown = self.values[i] / k;
                    let (range, name) = (-1e6..=1e6, tr(&label[..1]));
                    dialog::row(ui, 48.0, tr(label), |ui| {
                        if fields::value(ui, &mut shown, range, 2, unit, name, first, 86.0)
                            .changed()
                        {
                            self.values[i] = shown * k;
                        }
                    });
                }
                self.units_row(ui, id, 55.0, 86.0);
            }
            Kind::Scale => {
                let old = self.values;
                let labels = ["Width:", "Height:", "Depth:"];
                let more = ["Units:", "Preserve:"];
                let all: Vec<&str> = labels.iter().chain(&more).map(|l| tr(l)).collect();
                let column = dialog::widest(ui, &all).max(27.0);
                let top = ui.cursor().top();
                for (i, label) in labels.into_iter().enumerate().take(n) {
                    let k = self.scale_unit(i);
                    let mut shown = self.values[i] * k;
                    let unit = if i < 2 { &units[i] } else { " %" };
                    let (range, name) = (-1e6..=1e6, tr(label.trim_end_matches(':')));
                    if i == 1 {
                        // Room for the link (AE: the rows 48 pt apart).
                        ui.add_space(12.0);
                    }
                    dialog::row(ui, column, tr(label), |ui| {
                        if fields::value(ui, &mut shown, range, 2, unit, name, first, 102.0)
                            .changed()
                        {
                            self.values[i] = shown / k.max(1e-9);
                        }
                        // AE: the scale in percent of the source beside it.
                        ui.add_space(8.0);
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(50.0, 24.0), egui::Sense::hover());
                        let text = format!("{:.1}", self.values[i]);
                        let (at, font) = (rect.left_center(), bae_ui::theme::body());
                        let align = egui::Align2::LEFT_CENTER;
                        ui.painter().text(at, align, text, font, color::TEXT);
                        ui.label("%");
                    });
                }
                self.link(ui, column, top + 28.0);
                // Preserve the aspect ratio: the other values follow the one
                // that changed.
                let n_keep = match self.preserve {
                    Preserve::None => 0,
                    Preserve::Xy => 2,
                    Preserve::Xyz => 3,
                };
                if let Some(c) = (0..n_keep).find(|i| self.values[*i] != old[*i])
                    && old[c].abs() > 1e-9
                {
                    let f = self.values[c] / old[c];
                    for i in (0..n_keep).filter(|i| *i != c) {
                        self.values[i] = old[i] * f;
                    }
                }
                let width = ui.available_width() - column - dialog::LABEL_GAP;
                self.units_row(ui, id, column, width);
                self.preserve_row(ui, id, column, width);
                // Pixels across depend on the pixel aspect ratio. AE keeps the
                // row for it.
                dialog::line(ui, dialog::CONTROL_H, |ui| {
                    if self.unit == Unit::Pixels {
                        dialog::at_x(ui, column + dialog::LABEL_GAP);
                        let label = tr("Include Pixel Aspect Ratio");
                        bae_ui::widgets::checkbox(ui, &mut self.include_par, label);
                    }
                });
            }
            Kind::Orientation => {
                for (i, label) in ["X:", "Y:", "Z:"].into_iter().enumerate() {
                    let value = &mut self.values[i];
                    dialog::row(ui, 48.0, tr(label), |ui| {
                        fields::value(ui, value, -1e6..=1e6, 2, "°", label, first, 86.0);
                    });
                }
            }
            Kind::Rotation => self.rotation(ui, first),
            Kind::Opacity => {
                let label = format!("{}:", tr("Opacity"));
                let column = dialog::widest(ui, &[&label]).max(61.0);
                let value = &mut self.values[0];
                dialog::row(ui, column, &label, |ui| {
                    fields::value(ui, value, 0.0..=100.0, 2, "", tr("Opacity"), first, 100.0);
                });
            }
        }
        fields::preview_and_buttons(ui, &mut self.preview, true)
    }

    /// The link between Width and Height (Preserve), and what the percents at
    /// the right are of, halfway between the two rows.
    fn link(&mut self, ui: &mut Ui, column: f32, top: f32) {
        let left = ui.min_rect().left();
        let at = |x: f32, w: f32| {
            egui::Rect::from_min_size(egui::pos2(left + x, top), egui::vec2(w, 16.0))
        };
        let linked = self.preserve != Preserve::None;
        let mut link = ui.new_child(egui::UiBuilder::new().max_rect(at(column + 12.0, 16.0)));
        if bae_ui::icons::button(&mut link, bae_ui::icons::Icon::Link, 16.0, linked)
            .on_hover_text(tr("Constrain Proportions"))
            .clicked()
        {
            self.preserve = match (linked, self.three_d) {
                (true, _) => Preserve::None,
                (false, true) => Preserve::Xyz,
                (false, false) => Preserve::Xy,
            };
        }
        let text = tr("of source");
        let right = dialog::widest(ui, &[text]);
        let align = egui::Align2::RIGHT_CENTER;
        let end = (column + 188.0 + right.max(24.0)).min(ui.min_rect().width());
        let end = at(end, 0.0).left_top() + egui::vec2(0.0, 8.0);
        ui.painter()
            .text(end, align, text, bae_ui::theme::body(), color::TEXT);
    }

    /// AE: "Revolutions: 0 x" above "+ Degrees: 30", whole turns and the rest.
    fn rotation(&mut self, ui: &mut Ui, first: &mut bool) {
        let labels = [tr("Revolutions:"), tr("+ Degrees:")];
        let column = dialog::widest(ui, &labels).max(70.0);
        for (i, attr) in self.axes.clone().into_iter().enumerate() {
            let v = self.values[i];
            let mut turns = (v / 360.0).trunc();
            let mut degrees = v - turns * 360.0;
            if self.axes.len() > 1 {
                ui.label(match attr {
                    "transform:rotation_x" => "X",
                    "transform:rotation_y" => "Y",
                    _ => "Z",
                });
            }
            // AE opens + Degrees edited.
            let a = dialog::row(ui, column, labels[0], |ui| {
                let label = tr("Revolutions");
                fields::value(ui, &mut turns, -1e5..=1e5, 0, " x", label, &mut false, 82.0)
            });
            let b = dialog::row(ui, column, labels[1], |ui| {
                fields::value(
                    ui,
                    &mut degrees,
                    -1e6..=1e6,
                    2,
                    "",
                    tr("Degrees"),
                    first,
                    82.0,
                )
            });
            if a.changed() || b.changed() {
                self.values[i] = turns * 360.0 + degrees;
            }
        }
        dialog::line(ui, 20.0, |ui| {
            let text = tr("(positive is clockwise)");
            let space = ui.available_width() - dialog::widest(ui, &[text]);
            dialog::at_x(ui, (space / 2.0).max(0.0));
            ui.label(text);
        });
    }

    fn preserve_row(&mut self, ui: &mut Ui, id: Id, column: f32, width: f32) {
        let all: &[Preserve] = if self.three_d {
            &[Preserve::None, Preserve::Xy, Preserve::Xyz]
        } else {
            &[Preserve::None, Preserve::Xy]
        };
        let name = |p: Preserve| match p {
            Preserve::None => tr("None"),
            Preserve::Xy => tr("Current Aspect Ratio (xy)"),
            Preserve::Xyz => tr("Current Aspect Ratio (xyz)"),
        };
        let items: Vec<Option<String>> = all.iter().map(|p| Some(name(*p).to_owned())).collect();
        let (id, shown) = (id.with("preserve"), name(self.preserve));
        dialog::row(ui, column, tr("Preserve:"), |ui| {
            if let Some(i) = menu_dropdown(ui, id, shown, &items, width, tr("Preserve")) {
                self.preserve = all[i];
            }
        });
    }

    /// The Units menu, `width` pt wide or as its names need.
    fn units_row(&mut self, ui: &mut Ui, id: Id, column: f32, width: f32) {
        let all = self.kind.units();
        let names: Vec<&str> = all.iter().map(|u| tr(u.name())).collect();
        let items: Vec<Option<String>> = names.iter().map(|n| Some((*n).to_owned())).collect();
        let shown = tr(self.unit.name());
        let width = bae_ui::form::dropdown_width(ui, &[shown]).max(width);
        dialog::row(ui, column, tr("Units:"), |ui| {
            let id = id.with("units");
            if let Some(i) = menu_dropdown(ui, id, shown, &items, width, tr("Units")) {
                self.unit = all[i];
            }
        });
    }

    /// `attr.set_many` edits that set the value on every target.
    fn edits(&self, stage: &Stage) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        let v = self.values;
        for t in &self.targets {
            let mut push = |attr: &str, value: Value| {
                out.push(json!({"path": t.layer, "attr": attr, "time": t.time, "value": value}));
            };
            let current = |attr: &str| query::sample_attr(stage, &t.layer, attr, t.time);
            // A vector property in its own shape (2D layers keep their Z).
            let vector = |attr: &str, n: usize| match current(attr) {
                Some(Value::Vec2(_)) => Value::Vec2([v[0], v[1]]),
                Some(Value::Vec3(old)) => {
                    let z = if n == 3 { v[2] } else { old[2] };
                    Value::Vec3([v[0], v[1], z])
                }
                _ => Value::Vec3([v[0], v[1], v[2]]),
            };
            let n = if self.three_d { 3 } else { 2 };
            match self.kind {
                Kind::Position if t.separate => {
                    let attrs = [
                        "transform:position_x",
                        "transform:position_y",
                        "transform:position_z",
                    ];
                    for (i, a) in attrs.into_iter().enumerate().take(n) {
                        push(a, Value::Float(v[i]));
                    }
                }
                Kind::AnchorPoint | Kind::Position | Kind::Scale => {
                    push(self.kind.attr(), vector(self.kind.attr(), n));
                }
                Kind::Orientation => push(self.kind.attr(), Value::Vec3(v)),
                Kind::Rotation => {
                    for (i, a) in self.axes.iter().enumerate() {
                        push(a, Value::Float(v[i]));
                    }
                }
                Kind::Opacity => push(self.kind.attr(), Value::Float(v[0].clamp(0.0, 100.0))),
            }
        }
        out
    }
}

/// English strings of the dialogs (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Anchor Point",
    "Position",
    "Scale",
    "Orientation",
    "Rotation",
    "Opacity",
    "X:",
    "Y:",
    "Z:",
    "Units:",
    "Units",
    "pixels",
    "inches",
    "millimeters",
    "% of source",
    "% of composition",
    "Width:",
    "Height:",
    "Depth:",
    "Width",
    "Height",
    "Depth",
    "px",
    "Preserve:",
    "Preserve",
    "None",
    "Current Aspect Ratio (xy)",
    "Current Aspect Ratio (xyz)",
    "Include Pixel Aspect Ratio",
    "Revolutions:",
    "Revolutions",
    "+ Degrees:",
    "Degrees",
    "(positive is clockwise)",
];
