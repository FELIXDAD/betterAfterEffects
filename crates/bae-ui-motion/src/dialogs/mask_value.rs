//! Layer ▸ Mask ▸ Mask Shape… (Cmd/Ctrl+Shift+M), Mask Feather…
//! (Cmd/Ctrl+Shift+F), Mask Opacity… and Mask Expansion…: AE's mask value
//! dialogs. They show the first target mask's value now; OK sets every target
//! (Mask Shape: the first) in one undo step, a keyframe where the property is
//! animated.

use bae_model::{BezierPath, PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_ui::dialog::{self, Outcome};
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use serde_json::json;

use super::fields;
use bae_ui::widgets::menu_dropdown;

/// Which mask property the dialog edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Shape,
    ShapePath,
    Feather,
    Opacity,
    Expansion,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Shape => "Mask Shape",
            Kind::ShapePath => "Path",
            Kind::Feather => "Mask Feather",
            Kind::Opacity => "Mask Opacity",
            Kind::Expansion => "Mask Expansion",
        }
    }
}

/// Mask Shape ▸ Units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Pixels,
    Inches,
    Millimeters,
    OfSource,
}

const UNITS: [Unit; 4] = [
    Unit::Pixels,
    Unit::Inches,
    Unit::Millimeters,
    Unit::OfSource,
];

impl Unit {
    fn name(self) -> &'static str {
        match self {
            Unit::Pixels => "pixels",
            Unit::Inches => "inches",
            Unit::Millimeters => "millimeters",
            Unit::OfSource => "% of source",
        }
    }
}

/// The open mask value dialog.
#[derive(Clone, Debug)]
pub struct MaskValue {
    kind: Kind,
    /// Target masks and their key times.
    masks: Vec<(PrimPath, Time)>,
    /// Feather: horizontal, vertical; Opacity / Expansion: the value.
    values: [f64; 2],
    /// Mask Feather ▸ Lock: both directions together.
    lock: bool,
    /// Mask Shape: the bounding box (left, top, right, bottom) in pixels, the
    /// path it had, the layer's size for % of source.
    bbox: [f64; 4],
    path: Option<BezierPath>,
    source: [f64; 2],
    unit: Unit,
    reset: bool,
    ellipse: bool,
    /// The first value opens edited (AE); Preview: the project shows the
    /// values while the dialog is open (Mask Opacity, Mask Expansion).
    first: bool,
    preview: bool,
    live: super::live::LivePreview,
}

impl MaskValue {
    pub(crate) fn new(
        stage: &Stage,
        comp: &PrimPath,
        masks: &[PrimPath],
        now: Time,
        kind: Kind,
    ) -> Option<Self> {
        let first = masks.first()?;
        let masks: Vec<(PrimPath, Time)> = if matches!(kind, Kind::Shape | Kind::ShapePath) {
            vec![(first.clone(), query::to_key_time(stage, first, now))]
        } else {
            masks
                .iter()
                .map(|m| (m.clone(), query::to_key_time(stage, m, now)))
                .collect()
        };
        let sample = |attr: &str| query::sample_attr(stage, first, attr, masks[0].1);
        let num = |attr: &str, d: f64| sample(attr).and_then(|v| v.as_f64()).unwrap_or(d);
        let values = match kind {
            Kind::Feather => match sample("feather") {
                Some(Value::Vec2(v)) => v,
                _ => [0.0, 0.0],
            },
            Kind::Opacity => [num("opacity", 100.0), 0.0],
            Kind::Expansion => [num("expansion", 0.0), 0.0],
            Kind::Shape | Kind::ShapePath => [0.0, 0.0],
        };
        let path = match sample("path") {
            Some(Value::Bezier(p)) => Some(std::sync::Arc::unwrap_or_clone(p)),
            _ => None,
        };
        let layer = query::owning_layer(stage, first)?;
        let lb = crate::masks::layer_box(stage, comp, &layer, now);
        let bbox = path.as_ref().and_then(crate::masks::bounds).unwrap_or(lb);
        let mut dialog = MaskValue {
            kind,
            masks,
            values,
            lock: values[0] == values[1],
            bbox,
            path,
            source: [lb[2] - lb[0], lb[3] - lb[1]],
            unit: Unit::Pixels,
            reset: false,
            ellipse: false,
            first: true,
            preview: true,
            live: Default::default(),
        };
        dialog.live = super::live::LivePreview::opened_with(dialog.commands());
        Some(dialog)
    }

    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let id = Id::new("bae-ui-motion.mask-value");
        let shown = dialog::window(ctx, id, tr(self.kind.title()), |ui| self.body(ui, id));
        let commands = self.commands();
        let open = match shown {
            Some(Outcome::Ok) => {
                self.live.finish(cx, commands);
                return false;
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        };
        // AE: Mask Opacity and Mask Expansion have Preview.
        if open && self.preview && matches!(self.kind, Kind::Opacity | Kind::Expansion) {
            self.live.show(cx, commands);
        } else {
            self.live.revert(cx);
        }
        open
    }

    /// The command the values come to (none when no mask changes).
    fn commands(&self) -> super::live::Commands {
        let edits = self.edits();
        if edits.is_empty() {
            Vec::new()
        } else {
            vec![("attr.set_many", json!({ "edits": edits }))]
        }
    }

    /// Pixels per Mask Shape unit across (`x`) or down.
    fn per_unit(&self, x: bool) -> f64 {
        match self.unit {
            Unit::Pixels => 1.0,
            Unit::Inches => 72.0,
            Unit::Millimeters => 72.0 / 25.4,
            Unit::OfSource => {
                let s = if x { self.source[0] } else { self.source[1] };
                s.max(1e-9) / 100.0
            }
        }
    }

    /// The unit after a value ("100 px").
    fn suffix(&self) -> &'static str {
        match self.unit {
            Unit::Pixels => "px",
            Unit::Inches => "in",
            Unit::Millimeters => "mm",
            Unit::OfSource => "%",
        }
    }

    fn body(&mut self, ui: &mut Ui, id: Id) -> Outcome {
        fields::rows(ui);
        let mut first_value = std::mem::take(&mut self.first);
        let first = &mut first_value;
        // AE: Mask Feather and Mask Shape have no Preview.
        let mut preview = false;
        match self.kind {
            Kind::Feather => {
                ui.set_width(260.0);
                let old = self.values;
                let labels = ["Horizontal:", "Vertical:"];
                let column = dialog::widest(ui, &labels.map(tr)).max(27.0);
                let unit = format!(" {}", tr("px"));
                for (label, value) in labels.into_iter().zip(&mut self.values) {
                    let name = tr(label.trim_end_matches(':'));
                    dialog::row(ui, column, tr(label), |ui| {
                        fields::value(ui, value, 0.0..=32000.0, 1, &unit, name, first, 82.0);
                    });
                }
                if self.lock {
                    if self.values[0] != old[0] {
                        self.values[1] = self.values[0];
                    } else if self.values[1] != old[1] {
                        self.values[0] = self.values[1];
                    }
                }
                // Under the values (AE).
                ui.add_space(-5.0);
                dialog::line(ui, dialog::CONTROL_H, |ui| {
                    dialog::at_x(ui, column + 12.0);
                    bae_ui::widgets::checkbox(ui, &mut self.lock, tr("Lock"));
                });
            }
            Kind::Opacity | Kind::Expansion => {
                ui.set_width(fields::value_width(ui));
                let (name, range, at, width) = match self.kind {
                    Kind::Opacity => (tr("Opacity"), 0.0..=100.0, 61.0, 100.0_f32),
                    _ => (tr("Expansion"), -32000.0..=32000.0, 38.0, 122.0),
                };
                let label = format!("{name}:");
                let column = dialog::widest(ui, &[&label]).max(at);
                let width = width.min(ui.available_width() - column - dialog::LABEL_GAP);
                let value = &mut self.values[0];
                dialog::row(ui, column, &label, |ui| {
                    fields::value(ui, value, range, 1, "", name, first, width);
                });
                if self.kind == Kind::Expansion {
                    ui.add_space(8.0);
                }
                preview = true;
            }
            Kind::Shape | Kind::ShapePath => {
                ui.set_width(285.0);
                dialog::group(ui, tr("Bounding Box"), |ui| {
                    self.bounding_box(ui, id, first)
                });
                dialog::group(ui, tr("Shape"), |ui| self.reset_row(ui, id));
            }
        }
        if preview {
            fields::preview_and_buttons(ui, &mut self.preview, true)
        } else {
            fields::buttons(ui, true)
        }
    }

    /// AE: Top above, Left and Right on one row, Bottom below, then Units.
    fn bounding_box(&mut self, ui: &mut Ui, id: Id, first: &mut bool) {
        const FIELD: f32 = 77.0;
        const GAP: f32 = dialog::LABEL_GAP;
        let unit = format!(" {}", tr(self.suffix()));
        let labels = ["Left:", "Top:", "Right:", "Bottom:"];
        let shown = labels.map(tr);
        let width = shown.map(|label| dialog::widest(ui, &[label]));
        let mut side = |ui: &mut Ui, i: usize, right: f32, first: &mut bool| {
            let k = self.per_unit(i.is_multiple_of(2));
            let mut value = self.bbox[i] / k;
            dialog::label_to(ui, right, shown[i]);
            dialog::at_x(ui, right + GAP);
            let (range, name) = (-1e6..=1e6, tr(labels[i].trim_end_matches(':')));
            if fields::value(ui, &mut value, range, 1, &unit, name, first, FIELD).changed() {
                self.bbox[i] = value * k;
            }
        };
        // The labels end where AE's do unless they are longer: Left and Units
        // in one column, Right after Left's field, the others in the middle.
        let left = width[0].max(dialog::widest(ui, &[tr("Units:")])).max(62.0);
        let right = (left + GAP + FIELD + 8.0 + width[2]).max(182.0);
        let middle = |label: f32| (ui.available_width() - label - GAP - FIELD) / 2.0 + label;
        let (top, bottom) = (middle(width[1]), middle(width[3]));
        ui.add_space(1.0);
        dialog::line(ui, dialog::CONTROL_H, |ui| side(ui, 1, top, &mut false));
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            side(ui, 0, left, first);
            side(ui, 2, right, &mut false);
        });
        dialog::line(ui, dialog::CONTROL_H, |ui| side(ui, 3, bottom, &mut false));
        let items: Vec<Option<String>> = UNITS
            .iter()
            .map(|u| Some(tr(u.name()).to_owned()))
            .collect();
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::label_to(ui, left, tr("Units:"));
            dialog::at_x(ui, left + GAP);
            let (id, shown) = (id.with("units"), tr(self.unit.name()));
            if let Some(i) = menu_dropdown(ui, id, shown, &items, 160.0, tr("Units")) {
                self.unit = UNITS[i];
            }
        });
    }

    fn reset_row(&mut self, ui: &mut Ui, id: Id) {
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            dialog::at_x(ui, 16.0);
            bae_ui::widgets::checkbox(ui, &mut self.reset, tr("Reset To:"));
            // AE keeps the shape menu enabled; choosing one does not tick
            // Reset To.
            let names = [tr("Rectangle"), tr("Ellipse")];
            let items = names.map(|name| Some(name.to_owned()));
            ui.add_space(5.0);
            dialog::at_x(ui, 88.0);
            let (id, shown) = (id.with("reset-to"), names[usize::from(self.ellipse)]);
            if let Some(i) = menu_dropdown(ui, id, shown, &items, 160.0, tr("Reset To")) {
                self.ellipse = i == 1;
            }
        });
    }

    /// The new mask path: Reset To's rectangle / ellipse in the box, else the
    /// old path moved and scaled from its box into the new one.
    fn shape_path(&self) -> Option<BezierPath> {
        let [l, t, r, b] = self.bbox;
        if self.reset {
            let fit = [l.min(r), t.min(b), l.max(r), t.max(b)];
            return Some(if self.ellipse {
                crate::masks::ellipse_path(fit)
            } else {
                crate::masks::rect_path(fit)
            });
        }
        let mut p = self.path.clone()?;
        let [ol, ot, or, ob] = crate::masks::bounds(&p)?;
        let sx = if (or - ol).abs() > 1e-9 {
            (r - l) / (or - ol)
        } else {
            1.0
        };
        let sy = if (ob - ot).abs() > 1e-9 {
            (b - t) / (ob - ot)
        } else {
            1.0
        };
        for v in &mut p.vertices {
            *v = [l + (v[0] - ol) * sx, t + (v[1] - ot) * sy];
        }
        for tan in p.in_tangents.iter_mut().chain(p.out_tangents.iter_mut()) {
            *tan = [tan[0] * sx, tan[1] * sy];
        }
        Some(p)
    }

    fn edits(&self) -> Vec<serde_json::Value> {
        let (attr, value) = match self.kind {
            Kind::Feather => ("feather", Value::Vec2(self.values)),
            Kind::Opacity => ("opacity", Value::Float(self.values[0].clamp(0.0, 100.0))),
            Kind::Expansion => ("expansion", Value::Float(self.values[0])),
            Kind::Shape | Kind::ShapePath => match self.shape_path() {
                Some(p) => ("path", Value::Bezier(p.into())),
                None => return Vec::new(),
            },
        };
        self.masks
            .iter()
            .map(|(m, time)| json!({"path": m, "attr": attr, "time": time, "value": value}))
            .collect()
    }
}

/// English strings of the dialogs (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Mask Shape",
    "Mask Feather",
    "Mask Opacity",
    "Mask Expansion",
    "Horizontal:",
    "Vertical:",
    "Horizontal",
    "Vertical",
    "px",
    "Lock",
    "Opacity",
    "Expansion",
    "Bounding Box",
    "Top:",
    "Left:",
    "Right:",
    "Bottom:",
    "Top",
    "Left",
    "Right",
    "Bottom",
    "Units:",
    "Units",
    "pixels",
    "inches",
    "millimeters",
    "% of source",
    "Shape",
    "Reset To:",
    "Rectangle",
    "Ellipse",
];
