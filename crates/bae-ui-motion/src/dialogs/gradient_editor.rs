//! AE's Gradient Editor: a Gradient Fill's or Gradient Stroke's Colors, opened
//! by "Edit Gradient..." in the Timeline or the gradient swatch in the
//! Properties panel; the one new shapes get, by the toolbar's swatches; and
//! those of a layer style (Gradient Overlay, the glows), which has no Linear /
//! Radial here: its Style is a property of its own.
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
use egui::{Color32, Id, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::json;

/// What is selected: a stop or the midpoint of a gap (between stop `i` and
/// `i + 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sel {
    Color(usize),
    Opacity(usize),
    ColorMid(usize),
    OpacityMid(usize),
}

impl Sel {
    /// On the color row (under the ramp).
    fn color(self) -> bool {
        matches!(self, Sel::Color(_) | Sel::ColorMid(_))
    }
}

/// A stop or midpoint being dragged; `off`: a stop pulled away from the
/// ramp (removed on release).
#[derive(Clone, Copy, Debug)]
struct Drag {
    off: bool,
}

/// The open Gradient Editor.
#[derive(Clone, Debug)]
pub struct GradientEditor {
    /// Target gradient items and their key times.
    targets: Vec<(PrimPath, Time)>,
    /// No item: the fill (or, `true`, the stroke) of the shapes drawn next.
    tool: Option<bool>,
    /// The attribute of a layer style's gradient the targets are, if they are.
    style: Option<String>,
    /// The gradient, stops in location order.
    pub(crate) g: GradientColors,
    pub(crate) radial: bool,
    pub(crate) sel: Sel,
    /// The first target stores midpoints (its keyframes are in that layout).
    with_midpoints: bool,
    preview: bool,
    drag: Option<Drag>,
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
/// Half the width of a stop.
const STOP_HALF: f32 = 6.0;
/// Half the size of a midpoint's diamond, and its center's distance from
/// the ramp.
const DIAMOND: f32 = 3.5;
const DIAMOND_GAP: f32 = 7.0;
/// How far a stop is pulled off the ramp to remove it.
const PULL_OFF: f32 = 40.0;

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

fn rgba(rgb: [f64; 3], a: f64) -> Color32 {
    let [r, g, b] = color_picker::to_8bit(rgb);
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Locations of `stops`.
fn locations<T>(stops: &[(f64, T)]) -> Vec<f64> {
    stops.iter().map(|s| s.0).collect()
}

/// Sort `stops` by location; returns where the stop at `i` went.
fn resort<T: Copy>(stops: &mut [(f64, T)], i: usize) -> usize {
    let mut order: Vec<usize> = (0..stops.len()).collect();
    order.sort_by(|a, b| stops[*a].0.total_cmp(&stops[*b].0));
    let copy = stops.to_vec();
    for (k, o) in order.iter().enumerate() {
        stops[k] = copy[*o];
    }
    order.iter().position(|o| *o == i).unwrap_or(i)
}

/// Insert a stop at `t` with `value` into sorted `stops`, splitting its gap
/// into two even ones; returns its index.
fn insert<T: Copy>(stops: &mut Vec<(f64, T)>, mids: &mut Vec<f64>, t: f64, value: T) -> usize {
    let k = stops.iter().position(|s| s.0 > t).unwrap_or(stops.len());
    stops.insert(k, (t, value));
    if k == 0 {
        mids.insert(0, 0.5);
    } else if k == stops.len() - 1 {
        mids.push(0.5);
    } else {
        mids[k - 1] = 0.5;
        mids.insert(k, 0.5);
    }
    k
}

/// Remove stop `i` from `stops`, joining its gaps into one even one.
fn remove<T>(stops: &mut Vec<(f64, T)>, mids: &mut Vec<f64>, i: usize) {
    stops.remove(i);
    if mids.is_empty() {
        return;
    }
    if i == 0 {
        mids.remove(0);
    } else if i >= mids.len() {
        mids.pop();
    } else {
        mids.remove(i);
        mids[i - 1] = 0.5;
    }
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
            tool: None,
            style: None,
            g,
            radial,
            sel: Sel::Color(0),
            with_midpoints,
            preview: true,
            drag: None,
            previewed: None,
        })
    }

    /// The editor for the gradient of the shapes drawn next.
    pub(crate) fn of_tool(paint: &crate::tools::Paint, stroke: bool) -> Self {
        GradientEditor {
            targets: Vec::new(),
            tool: Some(stroke),
            style: None,
            g: paint.gradient(),
            radial: paint.kind == crate::tools::PaintKind::RadialGradient,
            sel: Sel::Color(0),
            with_midpoints: true,
            preview: false,
            drag: None,
            previewed: None,
        }
    }

    /// The editor for the gradient `attr` of the layer styles `items` at comp
    /// time `now`, showing the first one's.
    pub(crate) fn of_style(
        stage: &Stage,
        items: &[PrimPath],
        attr: &str,
        now: Time,
    ) -> Option<Self> {
        let targets: Vec<_> = items
            .iter()
            .map(|p| (p.clone(), query::to_key_time(stage, p, now)))
            .collect();
        let (first, t) = targets.first()?;
        let list = match query::sample_attr(stage, first, attr, *t) {
            Some(Value::FloatList(list)) => list,
            // Never changed: AE's white to black.
            _ => Vec::new(),
        };
        Some(GradientEditor {
            g: GradientColors::from_style(&list),
            targets,
            style: Some(attr.to_owned()),
            tool: None,
            radial: false,
            sel: Sel::Color(0),
            with_midpoints: true,
            preview: true,
            drag: None,
            previewed: None,
        })
    }

    /// The colors list to store and its number of opacity stops (0: AE's
    /// flat layout, kept while there are no midpoints to store).
    pub(crate) fn list(&self) -> (Vec<f64>, usize) {
        if self.with_midpoints || self.g.has_midpoints() {
            self.g.to_list()
        } else {
            (self.g.flat(), 0)
        }
    }

    fn kind(&self) -> &'static str {
        if self.radial { "radial" } else { "linear" }
    }

    /// The values OK sets on every target.
    fn values(&self) -> Vec<(&str, Value)> {
        if let Some(attr) = &self.style {
            return vec![(attr.as_str(), Value::FloatList(self.g.to_style()))];
        }
        let (list, opacity_stops) = self.list();
        vec![
            ("colors", Value::FloatList(list)),
            ("color_stops", Value::Int(self.g.colors.len() as i64)),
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
                let old = if *attr == "colors" || self.style.is_some() {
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
            Some(Outcome::Ok) if self.tool.is_some() => {
                let tools = crate::tools::shared(cx.resources);
                let options = &mut tools.lock().options;
                let paint = match self.tool {
                    Some(true) => &mut options.stroke,
                    _ => &mut options.fill,
                };
                paint.set_gradient(&self.g, self.radial);
                false
            }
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
            if self.style.is_some() {
                break;
            }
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
        let name = match (&self.style, self.radial) {
            (Some(_), _) => "Gradient",
            (_, true) => "Radial Gradient",
            _ => "Linear Gradient",
        };
        ui.painter().text(
            place(
                if self.style.is_some() { 0.0 } else { 71.0 },
                0.0,
                0.0,
                22.0,
            )
            .left_center(),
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

        self.stops(ui, id, area.min);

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
        let color_sel = match self.sel {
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
                        self.g.colors[i].1 = rgb;
                    }
                });
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(place(426.0, 172.0, 64.0, 22.0)),
            |ui| {
                // Nothing is drawn yet with a tool's.
                if self.tool.is_none() {
                    bae_ui::widgets::checkbox(ui, &mut self.preview, tr("Preview"));
                }
            },
        );

        // The picker for the selected color stop (dimmed for an opacity stop).
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(place(6.0, 163.0, 412.0, 262.0)),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                let i = color_sel.unwrap_or(0).min(self.g.colors.len() - 1);
                let mut rgb = self.g.colors[i].1;
                let changed =
                    color_picker::embedded(ui, id.with("picker"), &mut rgb, color_sel.is_some());
                if changed && color_sel.is_some() {
                    self.g.colors[i].1 = rgb;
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
        if let Sel::Opacity(i) = self.sel {
            let mut v = (self.g.alphas[i].1 * 100.0).round();
            if hot(ui, &mut v, 0.0..=100.0, tr("Opacity")) {
                self.g.alphas[i].1 = (v / 100.0).clamp(0.0, 1.0);
            }
        } else {
            dialog::enabled_ui(ui, false, |ui| ui.label("– %"));
        }
        dialog::at_x(ui, 110.0);
        dialog::label_to(ui, 167.0, tr("Location:"));
        ui.add_space(10.0);
        let range = match self.sel {
            Sel::ColorMid(_) | Sel::OpacityMid(_) => {
                MIDPOINT_RANGE.0 * 100.0..=MIDPOINT_RANGE.1 * 100.0
            }
            _ => 0.0..=100.0,
        };
        let mut loc = (self.location() * 100.0).round();
        if hot(ui, &mut loc, range, tr("Location")) {
            self.set_location(loc / 100.0);
        }
        dialog::at_x(ui, 250.0);
        dialog::enabled_ui(ui, self.can_delete(), |ui| {
            if dialog::button(ui, tr("Delete"), 0.0).clicked() {
                self.delete();
            }
        });
    }

    /// The selected stop's location or the selected midpoint (0–1 of its
    /// gap).
    pub(crate) fn location(&self) -> f64 {
        match self.sel {
            Sel::Color(i) => self.g.colors[i].0,
            Sel::Opacity(i) => self.g.alphas[i].0,
            Sel::ColorMid(i) => self.g.color_mids[i],
            Sel::OpacityMid(i) => self.g.alpha_mids[i],
        }
    }

    /// Move the selected stop or midpoint (stops stay in location order).
    pub(crate) fn set_location(&mut self, t: f64) {
        let mid = t.clamp(MIDPOINT_RANGE.0, MIDPOINT_RANGE.1);
        let t = t.clamp(0.0, 1.0);
        match self.sel {
            Sel::Color(i) => {
                self.g.colors[i].0 = t;
                self.sel = Sel::Color(resort(&mut self.g.colors, i));
            }
            Sel::Opacity(i) => {
                self.g.alphas[i].0 = t;
                self.sel = Sel::Opacity(resort(&mut self.g.alphas, i));
            }
            Sel::ColorMid(i) => self.g.color_mids[i] = mid,
            Sel::OpacityMid(i) => self.g.alpha_mids[i] = mid,
        }
    }

    fn can_delete(&self) -> bool {
        match self.sel {
            Sel::Color(_) => self.g.colors.len() > 2,
            Sel::Opacity(_) => self.g.alphas.len() > 2,
            Sel::ColorMid(_) | Sel::OpacityMid(_) => false,
        }
    }

    /// Remove the selected stop (two of each kind stay) and select its
    /// neighbour.
    pub(crate) fn delete(&mut self) {
        if !self.can_delete() {
            return;
        }
        match self.sel {
            Sel::Color(i) => {
                remove(&mut self.g.colors, &mut self.g.color_mids, i);
                self.sel = Sel::Color(i.saturating_sub(1));
            }
            Sel::Opacity(i) => {
                remove(&mut self.g.alphas, &mut self.g.alpha_mids, i);
                self.sel = Sel::Opacity(i.saturating_sub(1));
            }
            _ => {}
        }
    }

    /// Add a stop of the kind at location `t` with the gradient's value there
    /// and select it.
    pub(crate) fn add(&mut self, color: bool, t: f64) {
        let t = t.clamp(0.0, 1.0);
        if color {
            let c = self.g.color_at(t);
            let k = insert(&mut self.g.colors, &mut self.g.color_mids, t, c);
            self.sel = Sel::Color(k);
        } else {
            let a = self.g.alpha_at(t);
            let k = insert(&mut self.g.alphas, &mut self.g.alpha_mids, t, a);
            self.sel = Sel::Opacity(k);
        }
    }

    /// The gaps whose midpoints show: those beside the selected stop, or the
    /// selected midpoint's; on the color row or not.
    fn shown_mids(&self) -> (bool, Vec<usize>) {
        let beside = |i: usize, n: usize| -> Vec<usize> {
            [i.checked_sub(1), (i + 1 < n).then_some(i)]
                .into_iter()
                .flatten()
                .collect()
        };
        match self.sel {
            Sel::Color(i) => (true, beside(i, self.g.colors.len())),
            Sel::Opacity(i) => (false, beside(i, self.g.alphas.len())),
            Sel::ColorMid(i) => (true, vec![i]),
            Sel::OpacityMid(i) => (false, vec![i]),
        }
    }

    /// Where gap `i`'s midpoint is, as a location.
    fn mid_location(&self, color: bool, i: usize) -> f64 {
        let (ts, mids) = if color {
            (locations(&self.g.colors), &self.g.color_mids)
        } else {
            (locations(&self.g.alphas), &self.g.alpha_mids)
        };
        let m = mids.get(i).copied().unwrap_or(0.5);
        ts[i] + (ts[i + 1] - ts[i]) * m
    }

    /// The ramp with its stops: pick, add, drag and pull off stops, drag
    /// midpoints.
    fn stops(&mut self, ui: &Ui, id: Id, origin: Pos2) {
        let ramp = RAMP.translate(origin.to_vec2());
        let x_of = |t: f64| ramp.left() + t as f32 * ramp.width();
        let t_of = |x: f32| ((x - ramp.left()) / ramp.width()).clamp(0.0, 1.0) as f64;
        let hit = Rect::from_min_max(
            pos2(ramp.left() - STOP_HALF - 2.0, ramp.top() - 16.0),
            pos2(ramp.right() + STOP_HALF + 2.0, ramp.bottom() + 18.0),
        );
        let resp = ui.interact(hit, id.with("stops"), Sense::click_and_drag());
        let (pressed, released, pointer) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.interact_pos(),
            )
        });
        if pressed
            && resp.hovered()
            && let Some(p) = pointer
            && !ramp.y_range().contains(p.y)
        {
            let color = p.y > ramp.bottom();
            let nearest = |ts: &[f64], within: f32| {
                ts.iter()
                    .enumerate()
                    .map(|(i, t)| (i, (x_of(*t) - p.x).abs()))
                    .filter(|(_, d)| *d <= within)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i)
            };
            let stops = if color {
                locations(&self.g.colors)
            } else {
                locations(&self.g.alphas)
            };
            let (mid_row, gaps) = self.shown_mids();
            let mids: Vec<f64> = gaps
                .iter()
                .map(|g| self.mid_location(mid_row, *g))
                .collect();
            let found = nearest(&stops, STOP_HALF + 1.0)
                .map(|i| {
                    if color {
                        Sel::Color(i)
                    } else {
                        Sel::Opacity(i)
                    }
                })
                .or_else(|| {
                    (mid_row == color)
                        .then(|| nearest(&mids, DIAMOND + 2.0))
                        .flatten()
                        .map(|k| {
                            if color {
                                Sel::ColorMid(gaps[k])
                            } else {
                                Sel::OpacityMid(gaps[k])
                            }
                        })
                });
            match found {
                Some(sel) => self.sel = sel,
                None => self.add(color, t_of(p.x)),
            }
            self.drag = Some(Drag { off: false });
        }
        if let (Some(mut drag), Some(p)) = (self.drag, pointer)
            && resp.dragged()
        {
            match self.sel {
                Sel::Color(_) | Sel::Opacity(_) => {
                    let away = if self.sel.color() {
                        p.y - ramp.bottom()
                    } else {
                        ramp.top() - p.y
                    };
                    drag.off = self.can_delete() && away > PULL_OFF;
                    self.set_location(t_of(p.x));
                }
                Sel::ColorMid(i) | Sel::OpacityMid(i) => {
                    let ts = if self.sel.color() {
                        locations(&self.g.colors)
                    } else {
                        locations(&self.g.alphas)
                    };
                    let (x0, x1) = (x_of(ts[i]), x_of(ts[i + 1]));
                    if x1 - x0 > 1.0 {
                        self.set_location(((p.x - x0) / (x1 - x0)) as f64);
                    }
                }
            }
            self.drag = Some(drag);
        }
        if released
            && let Some(drag) = self.drag.take()
            && drag.off
        {
            self.delete();
        }
        let resp = resp.labeled(egui::WidgetType::Other, tr("Click to add stop"));
        if self.drag.is_none() {
            resp.on_hover_text(tr("Click to add stop"));
        }
        self.paint_ramp(ui, ramp);
        let pulled = self.drag.is_some_and(|d| d.off);
        let p = ui.painter();
        for (i, (t, a)) in self.g.alphas.iter().enumerate() {
            let sel = self.sel == Sel::Opacity(i);
            if sel && pulled {
                continue;
            }
            let g = ((1.0 - a) * 255.0).round().clamp(0.0, 255.0) as u8;
            stop_marker(p, x_of(*t), ramp.top(), false, Color32::from_gray(g), sel);
        }
        for (i, (t, c)) in self.g.colors.iter().enumerate() {
            let sel = self.sel == Sel::Color(i);
            if sel && pulled {
                continue;
            }
            stop_marker(p, x_of(*t), ramp.bottom(), true, rgba(*c, 1.0), sel);
        }
        if !pulled {
            let (color, gaps) = self.shown_mids();
            let y = if color {
                ramp.bottom() + DIAMOND_GAP
            } else {
                ramp.top() - DIAMOND_GAP
            };
            for g in gaps {
                let selected = matches!(
                    (self.sel, color),
                    (Sel::ColorMid(i), true) | (Sel::OpacityMid(i), false) if i == g
                );
                diamond(p, pos2(x_of(self.mid_location(color, g)), y), selected);
            }
        }
    }

    /// The gradient over a checkerboard (what shows through transparency).
    fn paint_ramp(&self, ui: &Ui, ramp: Rect) {
        let p = ui.painter();
        const CHECK: f32 = 6.0;
        let (cols, rows) = (
            (ramp.width() / CHECK).ceil() as usize,
            (ramp.height() / CHECK).ceil() as usize,
        );
        // The gradient's own colors, whatever the skin.
        theme::paint_true_color(p, ramp, Color32::WHITE);
        for r in 0..rows {
            for c in (r % 2..cols).step_by(2) {
                let cell = Rect::from_min_size(
                    ramp.min + vec2(c as f32 * CHECK, r as f32 * CHECK),
                    vec2(CHECK, CHECK),
                )
                .intersect(ramp);
                theme::paint_true_color(p, cell, Color32::from_gray(0xcc));
            }
        }
        let mut ts = self.g.ramp_positions(31);
        ts.insert(0, 0.0);
        ts.push(1.0);
        ts.dedup();
        let mut mesh = theme::true_color_mesh(p.ctx());
        for t in ts {
            let c = rgba(self.g.color_at(t), self.g.alpha_at(t));
            let x = ramp.left() + t as f32 * ramp.width();
            let base = mesh.vertices.len() as u32;
            for y in [ramp.top(), ramp.bottom()] {
                mesh.vertices.push(theme::true_color_vertex(pos2(x, y), c));
            }
            if base > 0 {
                mesh.add_triangle(base - 2, base - 1, base);
                mesh.add_triangle(base - 1, base, base + 1);
            }
        }
        p.add(mesh);
        p.rect_stroke(
            ramp,
            0.0,
            Stroke::new(1.0, color::DIVIDER),
            egui::StrokeKind::Outside,
        );
    }
}

/// A stop: a square filled with its color (opacity: grey, black opaque)
/// pointing at the ramp edge `edge` from above (opacity) or below (color),
/// outlined in blue when selected.
fn stop_marker(p: &egui::Painter, x: f32, edge: f32, below: bool, fill: Color32, selected: bool) {
    let dir = if below { 1.0 } else { -1.0 };
    let tip = pos2(x, edge + dir * 1.0);
    let neck = edge + dir * 5.0;
    let body = Rect::from_x_y_ranges(
        x - STOP_HALF..=x + STOP_HALF,
        if below {
            neck..=neck + 10.0
        } else {
            neck - 10.0..=neck
        },
    );
    let outline = if selected {
        color::ACCENT
    } else {
        Color32::from_gray(0xd0)
    };
    let shape = vec![
        tip,
        pos2(body.right(), neck),
        if below {
            body.right_bottom()
        } else {
            body.right_top()
        },
        if below {
            body.left_bottom()
        } else {
            body.left_top()
        },
        pos2(body.left(), neck),
    ];
    p.add(egui::Shape::convex_polygon(shape, outline, Stroke::NONE));
    theme::paint_true_color(p, body.shrink(2.0), fill);
}

/// A midpoint: AE's hollow diamond, filled when selected.
fn diamond(p: &egui::Painter, c: Pos2, selected: bool) {
    let pts = vec![
        c + vec2(0.0, -DIAMOND),
        c + vec2(DIAMOND, 0.0),
        c + vec2(0.0, DIAMOND),
        c + vec2(-DIAMOND, 0.0),
    ];
    let ink = Color32::from_gray(0xd0);
    let fill = if selected { ink } else { Color32::TRANSPARENT };
    p.add(egui::Shape::convex_polygon(
        pts,
        fill,
        Stroke::new(1.0, ink),
    ));
}

/// The Linear / Radial Gradient button: a small ramp of its kind.
fn type_button(ui: &Ui, r: Rect, radial: bool, on: bool, hovered: bool) {
    let p = ui.painter();
    let bg = match (on, hovered) {
        (true, _) => Color32::from_gray(0x4a),
        (false, true) => Color32::from_gray(0x33),
        (false, false) => Color32::TRANSPARENT,
    };
    p.rect_filled(r, 3.0, bg);
    let inner = Rect::from_center_size(r.center(), vec2(14.0, 10.0));
    if radial {
        p.rect_filled(inner, 1.0, Color32::from_gray(0x30));
        for k in (1..=5).rev() {
            let f = k as f32 / 5.0;
            let g = (0xe0 as f32 - f * 0xb0 as f32) as u8;
            p.circle_filled(inner.center(), 4.5 * f, Color32::from_gray(g));
        }
    } else {
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(inner.left_top(), Color32::from_gray(0xe0));
        mesh.colored_vertex(inner.left_bottom(), Color32::from_gray(0xe0));
        mesh.colored_vertex(inner.right_top(), Color32::from_gray(0x30));
        mesh.colored_vertex(inner.right_bottom(), Color32::from_gray(0x30));
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
        p.add(mesh);
    }
    p.rect_stroke(
        inner,
        1.0,
        Stroke::new(1.0, color::ICON),
        egui::StrokeKind::Outside,
    );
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
            tool: None,
            g,
            radial: false,
            sel: Sel::Color(0),
            with_midpoints: false,
            style: None,
            preview: true,
            drag: None,
            previewed: None,
        }
    }

    #[test]
    fn stops_and_midpoints_edit_like_ae() {
        let mut ed = editor(GradientColors::default());
        // No midpoint moved: AE's flat layout.
        assert_eq!(ed.list(), (GradientColors::default().flat(), 0));
        // A stop added in the middle takes the gradient's color there; its
        // two gaps are even.
        ed.add(true, 0.5);
        assert_eq!(ed.g.colors[1], (0.5, [0.5; 3]));
        assert_eq!(ed.sel, Sel::Color(1));
        assert_eq!(ed.g.color_mids, [0.5, 0.5]);
        // Its midpoints show beside it; one moved to 25 % is stored after
        // the opacity stops.
        assert_eq!(ed.shown_mids(), (true, vec![0, 1]));
        ed.sel = Sel::ColorMid(1);
        ed.set_location(0.25);
        assert_eq!(ed.location(), 0.25);
        let (list, opacity) = ed.list();
        assert_eq!(opacity, 2);
        assert_eq!(&list[list.len() - 3..], [0.5, 0.25, 0.5]);
        // Midpoints stay in 5 %–95 %.
        ed.set_location(1.0);
        assert_eq!(ed.location(), MIDPOINT_RANGE.1);
        // A stop dragged past another stays selected; stops stay in order.
        ed.sel = Sel::Color(0);
        ed.set_location(0.75);
        assert_eq!(ed.sel, Sel::Color(1));
        assert_eq!(locations(&ed.g.colors), [0.5, 0.75, 1.0]);
        // Delete joins the gaps into an even one and keeps two of each kind.
        ed.delete();
        assert_eq!((ed.g.colors.len(), ed.g.color_mids.len()), (2, 1));
        ed.delete();
        assert_eq!(ed.g.colors.len(), 2);
        ed.sel = Sel::Opacity(0);
        ed.delete();
        assert_eq!(ed.g.alphas.len(), 2);
    }
}
