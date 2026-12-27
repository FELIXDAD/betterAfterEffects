//! AE's Gradient Editor: a Gradient Fill's or Gradient Stroke's Colors, opened
//! by "Edit Gradient..." in the Timeline or the gradient swatch in the
//! Properties panel.
//!
//! Opacity stops sit over the ramp, color stops under it. Click over or under
//! the ramp to add one, drag one to move it, drag it away from the ramp or
//! press Delete to remove it (two of each kind stay). The diamonds beside the
//! selected stop are the midpoints of its gaps, where the blend is half way:
//! drag one, or type its Location (5 %–95 % of the gap). The picker under the
//! ramp edits the selected color stop. While Preview is on the comp shows the
//! edit; OK sets every target in one undo step (a keyframe where Colors is
//! animated), Cancel drops it.

use bae_model::gradient::{GradientColors, MIDPOINT_RANGE};
use bae_model::{PrimPath, PrimType, Stage, Time, Value};
use bae_motion::query;
use bae_ui::color_picker;
use bae_ui::dialog::{self, Outcome};
use bae_ui::theme::{self, color};
use bae_ui::{Accessible as _, PanelContext, tr};
use bae_ui_panels::gradient::{Ramp, Sel, type_button};
use egui::{Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::json;

/// The open Gradient Editor.
#[derive(Clone, Debug)]
pub struct GradientEditor {
    /// Target gradient items and their key times.
    targets: Vec<(PrimPath, Time)>,
    /// The gradient, and what of it is selected.
    pub(crate) ramp: Ramp,
    pub(crate) radial: bool,
    /// The first target stores midpoints (its keyframes are in that layout).
    with_midpoints: bool,
    preview: bool,
    /// What the comp shows (Preview).
    previewed: Option<(Vec<f64>, bool)>,
}

/// Size of the controls under the title bar, and their insets (AE's).
const W: f32 = 490.0;
const H: f32 = 424.0;
const INSET: egui::Margin = egui::Margin {
    left: 13,
    right: 13,
    top: 14,
    bottom: 20,
};
/// The ramp, from the top left of the controls.
const RAMP: Rect = Rect::from_min_max(pos2(6.0, 51.0), pos2(406.0, 77.0));
/// Gradient Fills and Gradient Strokes among `items`.
pub(crate) fn gradients(stage: &Stage, items: &[PrimPath]) -> Vec<PrimPath> {
    items
        .iter()
        .filter(|p| {
            stage
                .prim(p)
                .and_then(|v| v.prim_type().cloned())
                .is_some_and(|t| t == PrimType::GRADIENT_FILL || t == PrimType::GRADIENT_STROKE)
        })
        .cloned()
        .collect()
}

/// A gradient item's colors at key time `t`.
pub(crate) fn colors_of(stage: &Stage, item: &PrimPath, t: Time) -> GradientColors {
    let list = match query::sample_attr(stage, item, "colors", t) {
        Some(Value::FloatList(l)) => l,
        _ => Vec::new(),
    };
    let count = |attr: &str, d: f64| {
        stage
            .prim(item)
            .and_then(|v| query::static_value(&v, attr))
            .and_then(|v| v.as_f64())
            .unwrap_or(d)
            .max(0.0) as usize
    };
    GradientColors::parse(
        &list,
        count("color_stops", 2.0),
        count("opacity_stops", 0.0),
    )
}

impl GradientEditor {
    /// The editor for the gradient items among `items` at comp time `now`,
    /// showing the first one's gradient.
    pub(crate) fn new(stage: &Stage, items: &[PrimPath], now: Time) -> Option<Self> {
        let targets: Vec<(PrimPath, Time)> = gradients(stage, items)
            .into_iter()
            .map(|p| {
                let t = query::to_key_time(stage, &p, now);
                (p, t)
            })
            .collect();
        let (first, t) = targets.first()?;
        let view = stage.prim(first)?;
        let radial = query::static_value(&view, "gradient_type")
            .is_some_and(|v| v.as_str() == Some("radial"));
        let with_midpoints = query::static_value(&view, "opacity_stops")
            .and_then(|v| v.as_f64())
            .is_some_and(|n| n > 0.0);
        let mut g = colors_of(stage, first, *t);
        // AE keeps two stops of each kind at least.
        let defaults = GradientColors::default();
        if g.colors.len() < 2 {
            let c = g.colors.first().map_or([1.0; 3], |c| c.1);
            g.colors = vec![(0.0, c), (1.0, c)];
            g.color_mids = vec![0.5];
        }
        if g.alphas.len() < 2 {
            let a = g.alphas.first().map_or(1.0, |a| a.1);
            g.alphas = vec![(0.0, a), (1.0, a)];
            g.alpha_mids = defaults.alpha_mids;
        }
        Some(GradientEditor {
            targets,
            ramp: Ramp::new(g),
            radial,
            with_midpoints,
            preview: true,
            previewed: None,
        })
    }

    /// The colors list to store and its number of opacity stops (0: AE's
    /// flat layout, kept while there are no midpoints to store).
    pub(crate) fn list(&self) -> (Vec<f64>, usize) {
        if self.with_midpoints || self.ramp.g.has_midpoints() {
            self.ramp.g.to_list()
        } else {
            (self.ramp.g.flat(), 0)
        }
    }

    fn kind(&self) -> &'static str {
        if self.radial { "radial" } else { "linear" }
    }

    /// The values OK sets on every target.
    fn values(&self) -> [(&'static str, Value); 4] {
        let (list, opacity_stops) = self.list();
        [
            ("colors", Value::FloatList(list)),
            ("color_stops", Value::Int(self.ramp.g.colors.len() as i64)),
            ("opacity_stops", Value::Int(opacity_stops as i64)),
            ("gradient_type", Value::Enum(self.kind().into())),
        ]
    }

    /// Edits OK makes: what differs from each target's gradient.
    pub(crate) fn edits(&self, stage: &Stage) -> Vec<serde_json::Value> {
        let values = self.values();
        let mut out = Vec::new();
        for (path, time) in &self.targets {
            let Some(view) = stage.prim(path) else {
                continue;
            };
            for (attr, value) in &values {
                let old = if *attr == "colors" {
                    query::sample_attr(stage, path, attr, *time)
                } else {
                    query::static_value(&view, attr)
                };
                if old.as_ref() != Some(value) {
                    out.push(json!({"path": path, "attr": attr, "time": time, "value": value}));
                }
            }
        }
        out
    }

    /// The comp shows the edit (Preview on) or the project (off).
    fn update_preview(&mut self, cx: &PanelContext<'_>) {
        let session = crate::common::session(cx.resources);
        let shown = (self.list().0, self.radial);
        if !self.preview {
            if self.previewed.take().is_some() {
                clear_preview(&session);
            }
            return;
        }
        if self.previewed.as_ref() == Some(&shown) {
            return;
        }
        let stage = cx.stage;
        let values = self.values();
        let mut specs = Vec::new();
        for (path, time) in &self.targets {
            for (attr, value) in &values {
                specs.push(bae_anim::AttrOverride {
                    prim: path.clone(),
                    attr: (*attr).into(),
                    spec: bae_motion::keys::spec_with_value_at(
                        stage,
                        path,
                        attr,
                        *time,
                        value.clone(),
                        false,
                    ),
                });
            }
        }
        session.lock().key_preview = Some(crate::session::KeyPreview {
            owner: "gradient",
            specs,
            committed: None,
        });
        self.previewed = Some(shown);
    }

    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let id = Id::new("bae-ui-motion.gradient-editor");
        let shown = dialog::window_inset(ctx, id, tr("Gradient Editor"), INSET, |ui| {
            self.body(ui, id)
        });
        let session = crate::common::session(cx.resources);
        match shown {
            Some(Outcome::Ok) => {
                let edits = self.edits(cx.stage);
                if edits.is_empty() {
                    clear_preview(&session);
                } else {
                    cx.invoke_with("attr.set_many", json!({ "edits": edits }));
                    if let Some(k) = session
                        .lock()
                        .key_preview
                        .as_mut()
                        .filter(|k| k.owner == "gradient")
                    {
                        k.committed = Some((cx.stage.revision(), std::time::Instant::now()));
                    }
                }
                false
            }
            Some(Outcome::Cancel) => {
                clear_preview(&session);
                false
            }
            Some(Outcome::None) => {
                self.update_preview(cx);
                true
            }
            None => {
                let keep = !dialog::closed_by_title_bar(ctx, id);
                if !keep {
                    clear_preview(&session);
                }
                keep
            }
        }
    }

    fn body(&mut self, ui: &mut Ui, id: Id) -> Outcome {
        let (area, _) = ui.allocate_exact_size(vec2(W, H), Sense::hover());
        let o = area.min.to_vec2();
        let place =
            |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(pos2(x, y) + o, vec2(w, h));
        let mut out = Outcome::None;

        // Linear / Radial and the type's name.
        for (i, radial) in [false, true].into_iter().enumerate() {
            let r = place(i as f32 * 36.0, 0.0, 22.0, 22.0);
            let name = if radial {
                "Radial Gradient"
            } else {
                "Linear Gradient"
            };
            let resp = ui
                .interact(r, id.with(("type", i)), Sense::click())
                .labeled_toggle(
                    egui::WidgetType::RadioButton,
                    tr(name),
                    self.radial == radial,
                )
                .on_hover_text(tr(name));
            if resp.clicked() {
                self.radial = radial;
            }
            type_button(ui, r, radial, self.radial == radial, resp.hovered());
        }
        let name = if self.radial {
            "Radial Gradient"
        } else {
            "Linear Gradient"
        };
        ui.painter().text(
            place(71.0, 0.0, 0.0, 22.0).left_center(),
            egui::Align2::LEFT_CENTER,
            tr(name),
            theme::body(),
            color::TEXT,
        );

        // OK / Cancel stacked at the top right.
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(place(W - 64.0, 0.0, 64.0, 60.0)),
            |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.vertical(|ui| {
                    if dialog::pill_width(ui, tr("OK"), true, true, 64.0).clicked() {
                        out = Outcome::Ok;
                    }
                    if dialog::pill_width(ui, tr("Cancel"), false, true, 64.0).clicked() {
                        out = Outcome::Cancel;
                    }
                });
            },
        );

        let ramp = RAMP.translate(area.min.to_vec2());
        self.ramp.stops(ui, id.with("stops"), ramp);

        // Opacity, Location, Delete.
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(place(0.0, 108.0, 412.0, 24.0)),
            |ui| {
                dialog::line(ui, 24.0, |ui| self.stop_fields(ui));
            },
        );
        ui.painter().hline(
            area.left()..=area.left() + 412.0,
            area.top() + 143.5,
            Stroke::new(1.0, color::DIVIDER),
        );

        // Eyedropper and Preview to the right of the picker.
        let color_sel = match self.ramp.sel {
            Sel::Color(i) => Some(i),
            _ => None,
        };
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(place(426.0, 134.0, 24.0, 24.0)),
            |ui| {
                dialog::enabled_ui(ui, color_sel.is_some(), |ui| {
                    if let Some(rgb) = color_picker::eyedropper_button(ui, id.with("dropper"))
                        && let Some(i) = color_sel
                    {
                        self.ramp.g.colors[i].1 = rgb;
                    }
                });
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(place(426.0, 172.0, 64.0, 22.0)),
            |ui| {
                bae_ui::widgets::checkbox(ui, &mut self.preview, tr("Preview"));
            },
        );

        // The picker for the selected color stop (dimmed for an opacity stop).
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(place(6.0, 163.0, 412.0, 262.0)),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                let i = color_sel.unwrap_or(0).min(self.ramp.g.colors.len() - 1);
                let mut rgb = self.ramp.g.colors[i].1;
                let changed =
                    color_picker::embedded(ui, id.with("picker"), &mut rgb, color_sel.is_some());
                if changed && color_sel.is_some() {
                    self.ramp.g.colors[i].1 = rgb;
                }
            },
        );

        let keys = dialog::keys(ui.ctx(), true);
        if out == Outcome::None { keys } else { out }
    }
    /// Opacity: [ ] %   Location: [ ] %   Delete
    fn stop_fields(&mut self, ui: &mut Ui) {
        // AE: blue hot numbers ("0 %"), the opacity greyed unless an opacity
        // stop is selected.
        let hot = |ui: &mut Ui, v: &mut f64, range: std::ops::RangeInclusive<f64>, name: &str| {
            ui.add(
                bae_ui::widgets::HotNumber::new(v)
                    .range(range)
                    .suffix(" %")
                    .label(name),
            )
            .changed()
        };
        dialog::label_to(ui, 40.0, tr("Opacity:"));
        ui.add_space(10.0);
        if let Sel::Opacity(i) = self.ramp.sel {
            let mut v = (self.ramp.g.alphas[i].1 * 100.0).round();
            if hot(ui, &mut v, 0.0..=100.0, tr("Opacity")) {
                self.ramp.g.alphas[i].1 = (v / 100.0).clamp(0.0, 1.0);
            }
        } else {
            dialog::enabled_ui(ui, false, |ui| ui.label("– %"));
        }
        dialog::at_x(ui, 110.0);
        dialog::label_to(ui, 167.0, tr("Location:"));
        ui.add_space(10.0);
        let range = match self.ramp.sel {
            Sel::ColorMid(_) | Sel::OpacityMid(_) => {
                MIDPOINT_RANGE.0 * 100.0..=MIDPOINT_RANGE.1 * 100.0
            }
            _ => 0.0..=100.0,
        };
        let mut loc = (self.ramp.location() * 100.0).round();
        if hot(ui, &mut loc, range, tr("Location")) {
            self.ramp.set_location(loc / 100.0);
        }
        dialog::at_x(ui, 250.0);
        dialog::enabled_ui(ui, self.ramp.can_delete(), |ui| {
            if dialog::button(ui, tr("Delete"), 0.0).clicked() {
                self.ramp.delete();
            }
        });
    }
}

/// Drop the editor's live preview.
fn clear_preview(session: &crate::session::SharedSession) {
    let mut s = session.lock();
    if s.key_preview
        .as_ref()
        .is_some_and(|k| k.owner == "gradient")
    {
        s.key_preview = None;
    }
}

/// English strings of the dialog (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Gradient Editor",
    "Opacity:",
    "Opacity",
    "Location:",
    "Location",
    "Delete",
    "Preview",
    "Click to add stop",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(g: GradientColors) -> GradientEditor {
        GradientEditor {
            targets: Vec::new(),
            ramp: Ramp::new(g),
            radial: false,
            with_midpoints: false,
            preview: true,
            previewed: None,
        }
    }

    /// (How stops and midpoints move: `bae_ui_panels::gradient`.)
    #[test]
    fn a_midpoint_that_moved_is_stored_after_the_opacity_stops() {
        let mut ed = editor(GradientColors::default());
        // No midpoint moved: AE's flat layout.
        assert_eq!(ed.list(), (GradientColors::default().flat(), 0));
        ed.ramp.add(true, 0.5);
        ed.ramp.sel = Sel::ColorMid(1);
        ed.ramp.set_location(0.25);
        let (list, opacity) = ed.list();
        assert_eq!(opacity, 2);
        assert_eq!(&list[list.len() - 3..], [0.5, 0.25, 0.5]);
    }
}
