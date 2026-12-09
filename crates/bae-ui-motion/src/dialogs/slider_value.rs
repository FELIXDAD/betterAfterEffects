//! Edit Value… on an effect's slider (AE 26.2: the right-click menu of its
//! name or value in Effect Controls or the Timeline): the dialog titled with
//! the property's name shows the value with a slider, the slider's range for
//! this effect (Slider Range, editable) and the values the property accepts
//! (Value Range). OK sets the value (a keyframe where it is animated) and the
//! range in one undo step.

use bae_model::effect::{EffectParamDef, ParamKind, param_attr};
use bae_model::{PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_ui::dialog::{self, Outcome};
use bae_ui::theme::color;
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};
use serde_json::json;

use super::fields;

/// The open slider value dialog.
#[derive(Clone, Debug)]
pub struct SliderValue {
    effect: PrimPath,
    id: u32,
    title: String,
    /// Key time of the edit.
    time: Time,
    value: f64,
    /// The slider's ends; `own`: as the effect had them when opened.
    range: [f64; 2],
    own: [f64; 2],
    valid: [f64; 2],
    decimals: usize,
    integer: bool,
    /// The value opens edited (AE).
    first: bool,
}

impl SliderValue {
    pub(crate) fn new(
        stage: &Stage,
        effect: &PrimPath,
        param: &EffectParamDef,
        title: String,
        now: Time,
    ) -> Option<Self> {
        let ParamKind::Slider {
            valid_min,
            valid_max,
            precision,
            integer,
            ..
        } = param.kind
        else {
            return None;
        };
        let attr = param_attr(param.id);
        let value = crate::common::current_value(
            &mut bae_anim::Evaluator::new(),
            stage,
            effect,
            &attr,
            now,
        )
        .and_then(|v| v.as_f64())?;
        let range = crate::effects::slider_range(stage, effect, param)?;
        Some(SliderValue {
            effect: effect.clone(),
            id: param.id,
            title,
            time: query::to_key_time(stage, effect, now),
            value,
            range,
            own: range,
            valid: [valid_min, valid_max],
            decimals: usize::from(precision),
            integer,
            first: true,
        })
    }

    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let id = Id::new("bae-ui-motion.slider-value");
        let title = self.title.clone();
        match dialog::window(ctx, id, &title, |ui| self.body(ui, id)) {
            Some(Outcome::Ok) => {
                cx.invoke_with("attr.set_many", json!({ "edits": self.edits() }));
                false
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    fn body(&mut self, ui: &mut Ui, id: Id) -> Outcome {
        ui.set_min_width(320.0);
        let [lo, hi] = self.valid;
        let mut first = std::mem::take(&mut self.first);
        // AE centres the value row.
        let label = ui
            .painter()
            .layout_no_wrap(tr("Value:").to_owned(), bae_ui::theme::body(), color::TEXT)
            .size()
            .x;
        ui.horizontal(|ui| {
            ui.add_space(((ui.available_width() - label - 80.0) / 2.0).max(0.0));
            ui.label(tr("Value:"));
            fields::value(
                ui,
                &mut self.value,
                lo..=hi,
                self.decimals,
                "",
                tr("Value"),
                &mut first,
            );
        });
        let [min, max] = self.range;
        let (track, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), egui::Sense::hover());
        bae_ui::widgets::ae_slider(ui, track, &mut self.value, min..=max, &self.title);
        egui::Grid::new(id.with("ranges"))
            .num_columns(4)
            .spacing([8.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr("Slider Range:"));
                fields::value(
                    ui,
                    &mut self.range[0],
                    lo..=hi,
                    self.decimals,
                    "",
                    tr("Slider Range"),
                    &mut false,
                );
                ui.label(tr("to:"));
                fields::value(
                    ui,
                    &mut self.range[1],
                    lo..=hi,
                    self.decimals,
                    "",
                    tr("Slider Range"),
                    &mut false,
                );
                ui.end_row();
                let text = |v: f64| egui::RichText::new(format!("{v:.2}")).color(color::TEXT);
                ui.label(tr("Value Range:"));
                ui.label(text(lo));
                ui.label(tr("to:"));
                ui.label(text(hi));
                ui.end_row();
            });
        ui.add_space(6.0);
        dialog::buttons(ui, true)
    }

    #[cfg(test)]
    pub(crate) fn set_for_test(&mut self, value: f64, range: [f64; 2]) {
        self.value = value;
        self.range = range;
    }

    /// The value (whole for an integer slider) and, when changed, the range.
    pub(crate) fn edits(&self) -> Vec<serde_json::Value> {
        let [lo, hi] = self.valid;
        let v = self.value.clamp(lo, hi);
        let value = if self.integer {
            Value::Int(v.round() as i64)
        } else {
            Value::Float(v)
        };
        let path = &self.effect;
        let mut edits = vec![
            json!({"path": path, "attr": param_attr(self.id), "time": self.time, "value": value}),
        ];
        let [a, b] = self.range;
        let range = [a.min(b), a.max(b)];
        if range != self.own && range[0] < range[1] {
            edits.push(json!({
                "path": path,
                "attr": bae_motion::effect::slider_range_attr(self.id),
                "time": self.time,
                "value": Value::Vec2(range),
            }));
        }
        edits
    }
}

/// English strings of the dialog (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Value:",
    "Value",
    "Slider Range:",
    "Slider Range",
    "to:",
    "Value Range:",
];
