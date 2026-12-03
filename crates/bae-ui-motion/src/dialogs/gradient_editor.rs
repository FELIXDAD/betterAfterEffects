//! AE's Gradient Editor: a Gradient Fill's or Gradient Stroke's Colors, opened
//! by "Edit Gradient..." in the Timeline or the gradient swatch in the
//! Properties panel.
//!
//! Opacity stops sit over the ramp, color stops under it. Click over or under
//! the ramp to add one, drag one to move it, drag it away from the ramp or
//! press Delete to remove it (two of each kind stay). The picker under the
//! ramp edits the selected color stop. While Preview is on the comp shows the
//! edit; OK sets every target in one undo step (a keyframe where Colors is
//! animated), Cancel drops it.

use bae_model::{PrimPath, PrimType, Stage, Time, Value};
use bae_motion::query;
use bae_ui::color_picker;
use bae_ui::dialog::{self, Outcome};
use bae_ui::theme::{self, color};
use bae_ui::{Accessible as _, PanelContext, tr};
use egui::{Color32, Id, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::json;

/// A color stop: location 0–1, RGB 0–1.
pub(crate) type ColorStop = (f64, [f64; 3]);
/// An opacity stop: location 0–1, opacity 0–1.
pub(crate) type OpacityStop = (f64, f64);

/// The selected stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sel {
    Color(usize),
    Opacity(usize),
}

/// A stop being dragged; `off`: pulled away from the ramp (removed on
/// release).
#[derive(Clone, Copy, Debug)]
struct Drag {
    off: bool,
}

/// The open Gradient Editor.
#[derive(Clone, Debug)]
pub struct GradientEditor {
    /// Target gradient items and their key times.
    targets: Vec<(PrimPath, Time)>,
    /// Color stops: location 0–1, RGB 0–1 (in the order they were made).
    pub(crate) colors: Vec<(f64, [f64; 3])>,
    /// Opacity stops: location 0–1, opacity 0–1.
    pub(crate) alphas: Vec<(f64, f64)>,
    pub(crate) radial: bool,
    pub(crate) sel: Sel,
    preview: bool,
    drag: Option<Drag>,
    /// What the comp shows (Preview).
    previewed: Option<(Vec<f64>, bool)>,
}

/// Size of the controls under the title bar.
const W: f32 = 490.0;
const H: f32 = 424.0;
/// The ramp, from the top left of the controls.
const RAMP: Rect = Rect::from_min_max(pos2(6.0, 51.0), pos2(406.0, 77.0));
/// Half the width of a stop.
const STOP_HALF: f32 = 6.0;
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

/// Color and opacity stops of an AE colors list (`[pos, r, g, b]` per color
/// stop, then `[pos, alpha]` per opacity stop); white to black, opaque, when
/// there are none (a new gradient).
pub(crate) fn parse(list: &[f64], color_stops: usize) -> (Vec<ColorStop>, Vec<OpacityStop>) {
    let n = color_stops.min(list.len() / 4);
    let mut colors: Vec<(f64, [f64; 3])> = list[..n * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| (c[0], [c[1], c[2], c[3]]))
        .collect();
    let mut alphas: Vec<(f64, f64)> = list[n * 4..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| (c[0], c[1]))
        .collect();
    match colors.len() {
        0 => colors = vec![(0.0, [1.0; 3]), (1.0, [0.0; 3])],
        1 => colors.push((1.0, colors[0].1)),
        _ => {}
    }
    match alphas.len() {
        0 => alphas = vec![(0.0, 1.0), (1.0, 1.0)],
        1 => alphas.push((1.0, alphas[0].1)),
        _ => {}
    }
    (colors, alphas)
}

/// The value of `stops` at `t` (linear between neighbours, the end value
/// past the ends).
fn at<T: Copy>(stops: &[(f64, T)], t: f64, lerp: impl Fn(T, T, f64) -> T) -> T {
    let mut sorted = stops.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    if t <= sorted[0].0 {
        return sorted[0].1;
    }
    for w in sorted.windows(2) {
        let ((p0, v0), (p1, v1)) = (w[0], w[1]);
        if t <= p1 {
            let u = if p1 > p0 { (t - p0) / (p1 - p0) } else { 1.0 };
            return lerp(v0, v1, u);
        }
    }
    sorted[sorted.len() - 1].1
}

fn mix3(a: [f64; 3], b: [f64; 3], u: f64) -> [f64; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * u)
}

fn rgba(rgb: [f64; 3], a: f64) -> Color32 {
    let [r, g, b] = color_picker::to_8bit(rgb);
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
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
        let list = match query::sample_attr(stage, first, "colors", *t) {
            Some(Value::FloatList(l)) => l,
            _ => Vec::new(),
        };
        let n = query::static_value(&view, "color_stops")
            .and_then(|v| v.as_f64())
            .unwrap_or(2.0)
            .max(0.0) as usize;
        let radial = query::static_value(&view, "gradient_type")
            .is_some_and(|v| v.as_str() == Some("radial"));
        let (colors, alphas) = parse(&list, n);
        Some(GradientEditor {
            targets,
            colors,
            alphas,
            radial,
            sel: Sel::Color(0),
            preview: true,
            drag: None,
            previewed: None,
        })
    }

    /// The colors list in AE's layout, stops in location order.
    pub(crate) fn list(&self) -> Vec<f64> {
        let mut colors = self.colors.clone();
        colors.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut alphas = self.alphas.clone();
        alphas.sort_by(|a, b| a.0.total_cmp(&b.0));
        colors
            .iter()
            .flat_map(|(p, c)| [*p, c[0], c[1], c[2]])
            .chain(alphas.iter().flat_map(|(p, a)| [*p, *a]))
            .collect()
    }

    fn kind(&self) -> &'static str {
        if self.radial { "radial" } else { "linear" }
    }

    /// Edits OK makes: what differs from each target's gradient.
    pub(crate) fn edits(&self, stage: &Stage) -> Vec<serde_json::Value> {
        let list = Value::FloatList(self.list());
        let n = Value::Int(self.colors.len() as i64);
        let kind = Value::Enum(self.kind().into());
        let mut out = Vec::new();
        for (path, time) in &self.targets {
            let Some(view) = stage.prim(path) else {
                continue;
            };
            let old = [
                query::sample_attr(stage, path, "colors", *time),
                query::static_value(&view, "color_stops"),
                query::static_value(&view, "gradient_type"),
            ];
            for ((attr, value), old) in [
                ("colors", &list),
                ("color_stops", &n),
                ("gradient_type", &kind),
            ]
            .into_iter()
            .zip(old)
            {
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
        let shown = (self.list(), self.radial);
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
        let mut specs = Vec::new();
        for (path, time) in &self.targets {
            for (attr, value) in [
                ("colors", Value::FloatList(shown.0.clone())),
                ("color_stops", Value::Int(self.colors.len() as i64)),
                ("gradient_type", Value::Enum(self.kind().into())),
            ] {
                specs.push(bae_anim::AttrOverride {
                    prim: path.clone(),
                    attr: attr.into(),
                    spec: bae_motion::keys::spec_with_value_at(
                        stage, path, attr, *time, value, false,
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
        let shown = dialog::window(ctx, id, tr("Gradient Editor"), |ui| self.body(ui, id));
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
                    if dialog::pill(ui, tr("OK"), true, true).clicked() {
                        out = Outcome::Ok;
                    }
                    if dialog::pill(ui, tr("Cancel"), false, true).clicked() {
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
            Sel::Opacity(_) => None,
        };
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(place(426.0, 134.0, 24.0, 24.0)),
            |ui| {
                dialog::enabled_ui(ui, color_sel.is_some(), |ui| {
                    if let Some(rgb) = color_picker::eyedropper_button(ui, id.with("dropper"))
                        && let Some(i) = color_sel
                    {
                        self.colors[i].1 = rgb;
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
                let i = color_sel.unwrap_or(0).min(self.colors.len() - 1);
                let mut rgb = self.colors[i].1;
                let changed =
                    color_picker::embedded(ui, id.with("picker"), &mut rgb, color_sel.is_some());
                if changed && color_sel.is_some() {
                    self.colors[i].1 = rgb;
                }
            },
        );

        let keys = dialog::keys(ui.ctx(), true);
        if out == Outcome::None { keys } else { out }
    }

    /// Opacity: [ ] %   Location: [ ] %   Delete
    fn stop_fields(&mut self, ui: &mut Ui) {
        // AE: blue hot numbers ("0 %"), the opacity greyed for a color stop.
        let hot = |ui: &mut Ui, v: &mut f64, name: &str| {
            ui.add(
                bae_ui::widgets::HotNumber::new(v)
                    .range(0.0..=100.0)
                    .suffix(" %")
                    .label(name),
            )
            .changed()
        };
        dialog::label_to(ui, 40.0, tr("Opacity:"));
        ui.add_space(10.0);
        match self.sel {
            Sel::Opacity(i) => {
                let mut v = (self.alphas[i].1 * 100.0).round();
                if hot(ui, &mut v, tr("Opacity")) {
                    self.alphas[i].1 = (v / 100.0).clamp(0.0, 1.0);
                }
            }
            Sel::Color(_) => {
                dialog::enabled_ui(ui, false, |ui| ui.label("– %"));
            }
        }
        dialog::at_x(ui, 110.0);
        dialog::label_to(ui, 167.0, tr("Location:"));
        ui.add_space(10.0);
        let mut loc = (self.location() * 100.0).round();
        if hot(ui, &mut loc, tr("Location")) {
            self.set_location(loc / 100.0);
        }
        dialog::at_x(ui, 250.0);
        let can_delete = match self.sel {
            Sel::Color(_) => self.colors.len() > 2,
            Sel::Opacity(_) => self.alphas.len() > 2,
        };
        dialog::enabled_ui(ui, can_delete, |ui| {
            if dialog::button(ui, tr("Delete"), 0.0).clicked() {
                self.delete();
            }
        });
    }

    fn location(&self) -> f64 {
        match self.sel {
            Sel::Color(i) => self.colors[i].0,
            Sel::Opacity(i) => self.alphas[i].0,
        }
    }

    fn set_location(&mut self, t: f64) {
        let t = t.clamp(0.0, 1.0);
        match self.sel {
            Sel::Color(i) => self.colors[i].0 = t,
            Sel::Opacity(i) => self.alphas[i].0 = t,
        }
    }

    /// Remove the selected stop (two of each kind stay) and select its
    /// neighbour.
    pub(crate) fn delete(&mut self) {
        match self.sel {
            Sel::Color(i) if self.colors.len() > 2 => {
                self.colors.remove(i);
                self.sel = Sel::Color(i.saturating_sub(1));
            }
            Sel::Opacity(i) if self.alphas.len() > 2 => {
                self.alphas.remove(i);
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
            let c = at(&self.colors, t, mix3);
            self.colors.push((t, c));
            self.sel = Sel::Color(self.colors.len() - 1);
        } else {
            let a = at(&self.alphas, t, |a, b, u| a + (b - a) * u);
            self.alphas.push((t, a));
            self.sel = Sel::Opacity(self.alphas.len() - 1);
        }
    }

    /// The ramp with its stops: pick, add, drag and pull off stops.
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
            let near = |stops: &mut dyn Iterator<Item = f64>| {
                stops
                    .enumerate()
                    .map(|(i, t)| (i, (x_of(t) - p.x).abs()))
                    .filter(|(_, d)| *d <= STOP_HALF + 1.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i)
            };
            let found = if color {
                near(&mut self.colors.iter().map(|c| c.0)).map(Sel::Color)
            } else {
                near(&mut self.alphas.iter().map(|a| a.0)).map(Sel::Opacity)
            };
            match found {
                Some(sel) => self.sel = sel,
                None => self.add(color, t_of(p.x)),
            }
            self.drag = Some(Drag { off: false });
        }
        if let (Some(drag), Some(p)) = (self.drag.as_mut(), pointer)
            && resp.dragged()
        {
            let away = match self.sel {
                Sel::Color(_) => p.y - ramp.bottom(),
                Sel::Opacity(_) => ramp.top() - p.y,
            };
            let can_go = match self.sel {
                Sel::Color(_) => self.colors.len() > 2,
                Sel::Opacity(_) => self.alphas.len() > 2,
            };
            drag.off = can_go && away > PULL_OFF;
            let t = t_of(p.x);
            match self.sel {
                Sel::Color(i) => self.colors[i].0 = t,
                Sel::Opacity(i) => self.alphas[i].0 = t,
            }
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
        for (i, (t, a)) in self.alphas.iter().enumerate() {
            let sel = self.sel == Sel::Opacity(i);
            if sel && pulled {
                continue;
            }
            let g = ((1.0 - a) * 255.0).round().clamp(0.0, 255.0) as u8;
            stop_marker(p, x_of(*t), ramp.top(), false, Color32::from_gray(g), sel);
        }
        for (i, (t, c)) in self.colors.iter().enumerate() {
            let sel = self.sel == Sel::Color(i);
            if sel && pulled {
                continue;
            }
            stop_marker(p, x_of(*t), ramp.bottom(), true, rgba(*c, 1.0), sel);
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
        p.rect_filled(ramp, 0.0, Color32::WHITE);
        for r in 0..rows {
            for c in (r % 2..cols).step_by(2) {
                let cell = Rect::from_min_size(
                    ramp.min + vec2(c as f32 * CHECK, r as f32 * CHECK),
                    vec2(CHECK, CHECK),
                )
                .intersect(ramp);
                p.rect_filled(cell, 0.0, Color32::from_gray(0xcc));
            }
        }
        let mut ts: Vec<f64> = [0.0, 1.0]
            .into_iter()
            .chain(self.colors.iter().map(|c| c.0))
            .chain(self.alphas.iter().map(|a| a.0))
            .map(|t| t.clamp(0.0, 1.0))
            .collect();
        ts.sort_by(f64::total_cmp);
        ts.dedup();
        let mut mesh = egui::Mesh::default();
        for t in ts {
            let c = rgba(
                at(&self.colors, t, mix3),
                at(&self.alphas, t, |a, b, u| a + (b - a) * u),
            );
            let x = ramp.left() + t as f32 * ramp.width();
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(pos2(x, ramp.top()), c);
            mesh.colored_vertex(pos2(x, ramp.bottom()), c);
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
    p.rect_filled(body.shrink(2.0), 0.0, fill);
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

    #[test]
    fn stops_read_and_write_in_aes_layout() {
        // Two color stops (white, red), three opacity stops.
        let list = [
            0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.5, 0.25, 1.0, 1.0,
        ];
        let (colors, alphas) = parse(&list, 2);
        assert_eq!(colors, [(0.0, [1.0; 3]), (1.0, [1.0, 0.0, 0.0])]);
        assert_eq!(alphas, [(0.0, 1.0), (0.5, 0.25), (1.0, 1.0)]);
        // A new gradient: white to black, opaque.
        let (colors, alphas) = parse(&[], 2);
        assert_eq!(colors, [(0.0, [1.0; 3]), (1.0, [0.0; 3])]);
        assert_eq!(alphas, [(0.0, 1.0), (1.0, 1.0)]);
        let mut ed = GradientEditor {
            targets: Vec::new(),
            colors,
            alphas,
            radial: false,
            sel: Sel::Color(0),
            preview: true,
            drag: None,
            previewed: None,
        };
        // A stop added in the middle takes the gradient's color there and is
        // written in location order.
        ed.add(true, 0.5);
        assert_eq!(ed.colors[2], (0.5, [0.5; 3]));
        assert_eq!(ed.sel, Sel::Color(2));
        assert_eq!(
            ed.list(),
            [
                0.0, 1.0, 1.0, 1.0, 0.5, 0.5, 0.5, 0.5, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0
            ]
        );
        // Delete keeps two of each kind.
        ed.delete();
        ed.delete();
        assert_eq!(ed.colors.len(), 2);
        ed.sel = Sel::Opacity(0);
        ed.delete();
        assert_eq!(ed.alphas.len(), 2);
    }
}
