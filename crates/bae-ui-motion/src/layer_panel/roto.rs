use super::*;
use crate::tools::Tool;
use crate::vision_bake::{self, Status};
use bae_anim::{EvaluatedEffect, EvaluatedLayer};
use bae_vision::{FROZEN, ROTO, SPAN, STROKES};
use serde_json::json;

struct StrokeInput {
    layer: PrimPath,
    time: Time,
    radius: f64,
    background: bool,
    refine: bool,
    points: Vec<[f64; 2]>,
}

/// How the Layer panel shows the matte (AE's Layer panel buttons and
/// Alt/Option+4, 5, 6 and X): one of Alpha, Alpha Boundary and Alpha
/// Overlay, or none (the matted layer), plus Refine Edge X-ray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MatteView {
    pub mode: MatteMode,
    pub xray: bool,
    /// Alpha Boundary / Overlay colour (straight RGB).
    pub color: [f32; 3],
    /// Alpha Overlay opacity, percent.
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MatteMode {
    Matte,
    Alpha,
    Boundary,
    Overlay,
}

impl Default for MatteView {
    /// AE opens Object Matte showing the Alpha Boundary in magenta.
    fn default() -> Self {
        Self {
            mode: MatteMode::Boundary,
            xray: false,
            color: [1.0, 0.0, 1.0],
            opacity: 50.0,
        }
    }
}

impl MatteView {
    /// A Toggle button or shortcut: that mode, or back to the matte.
    pub fn toggle(&mut self, mode: MatteMode) {
        self.mode = if self.mode == mode {
            MatteMode::Matte
        } else {
            mode
        };
    }

    /// The view as the previewed effect's internal parameters (never stored).
    pub fn apply(&self, effect: &mut EvaluatedEffect) {
        let key = |id: u32| format!("{id:04}");
        let mode = match self.mode {
            MatteMode::Boundary => bae_vision::VIEW_BOUNDARY,
            MatteMode::Overlay => bae_vision::VIEW_OVERLAY,
            _ => 0,
        };
        let params = std::sync::Arc::make_mut(&mut effect.params);
        params.insert(key(bae_vision::VIEW), Value::Int(mode));
        let [r, g, b] = self.color.map(f64::from);
        params.insert(
            key(bae_vision::VIEW_COLOR),
            Value::Color([r, g, b, f64::from(self.opacity / 100.0).clamp(0.0, 1.0)]),
        );
        params.insert(key(bae_vision::XRAY), Value::Bool(self.xray));
    }

    /// A show-channel shortcut's channel (`alpha`, `alpha_boundary`,
    /// `alpha_overlay`); `false` for the others.
    pub fn shortcut(&mut self, channel: &str) -> bool {
        match channel {
            "alpha" => self.toggle(MatteMode::Alpha),
            "alpha_boundary" => self.toggle(MatteMode::Boundary),
            "alpha_overlay" => self.toggle(MatteMode::Overlay),
            _ => return false,
        }
        true
    }
}

#[derive(Default)]
pub(crate) struct Brush {
    pub view: MatteView,
    /// J / K stops (comp times) while the span shows: its start and end and
    /// the base frames.
    pub stops: Vec<Time>,
    stroke: Option<StrokeInput>,
    ring: Option<(egui::Pos2, f32, Color32)>,
    dragging: Option<(PrimPath, usize)>,
    /// Cmd/Ctrl-drag (AE): the brush size, from this centre.
    sizing: Option<egui::Pos2>,
    message: String,
}
impl Brush {
    pub fn cancel_stroke(&mut self) {
        self.stroke = None;
        self.ring = None;
        self.sizing = None;
    }
    pub fn cursor(&self, ui: &Ui, area: Rect) {
        if let Some((p, r, c)) = self.ring {
            ui.painter_at(area).circle_stroke(p, r, Stroke::new(1.5, c));
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        area: Rect,
        view: &View,
        min: DVec2,
        layer: &EvaluatedLayer,
        preview: &mut EvaluatedLayer,
        tool: Tool,
    ) {
        let fx = layer.effects.iter().find(|e| e.match_name == ROTO);
        let refine = tool == Tool::RefineEdge;
        if (refine && fx.is_none())
            || fx.is_some_and(|e| e.param(FROZEN).and_then(Value::as_prim_ref).is_some())
        {
            self.cancel_stroke();
            return;
        }
        if self.stroke.as_ref().is_some_and(|s| {
            s.layer != layer.path || s.time != layer.layer_time || s.refine != refine
        }) {
            self.cancel_stroke();
        }
        let radius = crate::tools::shared(cx.resources)
            .lock()
            .options
            .paint
            .diameter
            .max(1.)
            * 0.5;
        let response = ui
            .interact(
                area,
                ui.id().with(("roto", layer.path.as_str())),
                Sense::click_and_drag(),
            )
            .labeled(
                egui::WidgetType::Other,
                tr(if refine {
                    "Refine Edge Canvas"
                } else {
                    "Object Matte Canvas"
                }),
            );
        let bg = ui.input(|i| i.modifiers.alt);
        // Cmd/Ctrl-drag: the brush's diameter (AE), no stroke.
        if response.drag_started_by(egui::PointerButton::Primary)
            && ui.input(|i| i.modifiers.command)
        {
            self.sizing = ui.input(|i| i.pointer.press_origin());
        }
        if let Some(centre) = self.sizing {
            if let Some(p) = response.interact_pointer_pos() {
                let d = (2.0 * f64::from(p.distance(centre)) / f64::from(view.scale).max(1e-6))
                    .clamp(1.0, 2500.0);
                crate::tools::shared(cx.resources)
                    .lock()
                    .options
                    .paint
                    .diameter = d;
                self.ring = Some((centre, (d * 0.5) as f32 * view.scale, Color32::WHITE));
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.sizing = None;
            }
            return;
        }
        self.ring = response.hover_pos().map(|p| {
            (
                p,
                (radius as f32 * view.scale).max(1.),
                if refine {
                    Color32::LIGHT_BLUE
                } else if bg {
                    Color32::RED
                } else {
                    Color32::GREEN
                },
            )
        });
        let loc = |p| (view.to_comp(p) + min).to_array();
        if (response.drag_started_by(egui::PointerButton::Primary)
            || response.clicked_by(egui::PointerButton::Primary))
            && let Some(p) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())
            && (!bg || fx.is_some())
        {
            self.stroke = Some(StrokeInput {
                layer: layer.path.clone(),
                time: layer.layer_time,
                radius,
                background: bg,
                refine,
                points: vec![loc(p)],
            });
        }
        let Some(s) = self.stroke.as_mut() else {
            return;
        };
        if let Some(p) = response.interact_pointer_pos() {
            let last = !ui.input(|i| i.pointer.primary_down());
            add_point(&mut s.points, loc(p), s.radius, last);
        }
        if ui.input(|i| i.pointer.primary_down()) {
            let index = preview
                .effects
                .iter()
                .position(|e| e.match_name == ROTO)
                .unwrap_or_else(|| {
                    let path = layer
                        .path
                        .child("effects")
                        .and_then(|p| p.child("RotoBrush"))
                        .expect("valid effect path");
                    preview.effects.push(EvaluatedEffect {
                        path,
                        match_name: ROTO.into(),
                        enabled: true,
                        params: Default::default(),
                        children: Vec::new(),
                        mask: None,
                    });
                    preview.effects.len() - 1
                });
            let value = std::sync::Arc::make_mut(&mut preview.effects[index].params)
                .entry(format!(
                    "{:04}",
                    if s.refine {
                        bae_vision::EDGE_STROKES
                    } else {
                        STROKES
                    }
                ))
                .or_insert_with(|| Value::FloatList(Vec::new()));
            if let Value::FloatList(data) = value {
                bae_vision::append_stroke(
                    data,
                    s.time,
                    if s.background { -s.radius } else { s.radius },
                    &s.points,
                );
            }
            ui.ctx().request_repaint();
        } else {
            cx.invoke_with(
                "roto.stroke",
                json!({
                    "layer": s.layer, "time": s.time, "radius": s.radius,
                    "background": s.background, "refine": s.refine, "points": s.points
                }),
            );
            self.stroke = None;
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn span(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        rect: Rect,
        layer: &EvaluatedLayer,
        fx: &EvaluatedEffect,
        info: &CompInfo,
        time: Time,
    ) {
        let timing = query::layer_timing(cx.stage, &layer.path);
        let t0 = timing.layer_time(timing.in_point);
        let t1 = timing.layer_time(timing.out_point);
        let lo = t0.min(t1);
        let hi = t0.max(t1);
        let span = bae_vision::span(fx.param(SPAN)).unwrap_or([lo, hi]);
        let frozen = fx.param(FROZEN).and_then(Value::as_prim_ref).is_some();
        self.stops = span
            .into_iter()
            .chain(
                bae_vision::segments(fx.param(STROKES))
                    .iter()
                    .map(|s| Time(s[0] as i64)),
            )
            .map(|t| timing.comp_time(t))
            .collect();
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        self.view_buttons(&mut child);
        // Nothing to freeze before the first stroke.
        let strokes = !bae_vision::segments(fx.param(bae_vision::STROKES)).is_empty();
        // The freeze runs on whether this panel is shown or not.
        let status = cx
            .resources
            .get::<vision_bake::Jobs>()
            .and_then(|jobs| jobs.status(&fx.path));
        if let Some(Status::Failed(e)) = &status {
            self.message.clone_from(e);
        }
        if let Some(Status::Running { done, frames }) = status {
            child.label(format!("{done} / {frames}"));
        } else if child
            .add_enabled(
                frozen || strokes,
                egui::Button::new(tr(if frozen { "Unfreeze" } else { "Freeze" })),
            )
            .on_hover_text(tr("Cache and lock Object Matte propagation"))
            .clicked()
        {
            self.message.clear();
            if frozen {
                cx.invoke_with("roto.freeze", json!({"effect":fx.path}));
            } else {
                let [a, b] = span.map(|t| timing.comp_time(t));
                match vision_bake::start(
                    cx,
                    ui.ctx(),
                    layer.path.clone(),
                    vision_bake::Mode::Freeze(fx.path.clone()),
                    [a.min(b), a.max(b)],
                ) {
                    Ok(()) => {}
                    Err(e) => self.message = e,
                }
            }
        }
        if !self.message.is_empty() {
            child.label(&self.message);
        }
        child.label(tr("Propagation Span"));
        let (r, response) = child.allocate_exact_size(
            vec2(child.available_width().max(1.), 18.),
            Sense::click_and_drag(),
        );
        let r = r.shrink2(vec2(4., 4.));
        let width = (hi.0 - lo.0).max(1) as f64;
        let x = |t: Time| r.left() + (t.0 - lo.0) as f32 / width as f32 * r.width();
        let paint = child.painter();
        paint.rect_filled(r, 1., color::PANEL);
        paint.rect_filled(
            Rect::from_min_max(pos2(x(span[0]), r.top()), pos2(x(span[1]), r.bottom())),
            1.,
            if frozen {
                Color32::GRAY
            } else {
                Color32::DARK_GREEN
            },
        );
        for s in bae_vision::segments(fx.param(STROKES)).chunk_by(|a, b| a[0] == b[0]) {
            let x = x(Time(s[0][0] as i64));
            paint.vline(x, r.y_range(), Stroke::new(2., Color32::YELLOW));
        }
        paint.vline(
            x(layer.layer_time),
            r.y_range(),
            Stroke::new(1.5, color::ACCENT),
        );
        if frozen {
            return;
        }
        if response.drag_started()
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
        {
            self.dragging = Some((
                fx.path.clone(),
                usize::from((p.x - x(span[1])).abs() < (p.x - x(span[0])).abs()),
            ));
        }
        if let Some((path, end)) = &self.dragging
            && *path == fx.path
            && let Some(p) = response.interact_pointer_pos()
        {
            let at = Time(
                lo.0 + (width * f64::from(((p.x - r.left()) / r.width().max(1.)).clamp(0., 1.)))
                    as i64,
            );
            let at = timing
                .layer_time(info.frame_rate.snap(timing.comp_time(at)))
                .clamp(lo, hi);
            let mut v = span;
            v[*end] = if *end == 0 {
                at.min(span[1])
            } else {
                at.max(span[0])
            };
            let value = Value::Vec2(v.map(|t| t.0 as f64));
            let edit = if response.drag_stopped() {
                self.dragging = None;
                common::Edit::Commit(value)
            } else {
                common::Edit::Live(value)
            };
            common::apply_edit(
                cx,
                session,
                &fx.path,
                &bae_model::effect::param_attr(SPAN),
                time,
                edit,
            );
            ui.ctx().request_repaint();
        }
    }
}

impl Brush {
    /// AE's Layer panel buttons for Object Matte: Toggle Alpha, Alpha
    /// Boundary, Alpha Overlay and Refine Edge X-ray, then the boundary /
    /// overlay colour and opacity.
    fn view_buttons(&mut self, ui: &mut Ui) {
        let key = |k: char| {
            if cfg!(target_os = "macos") {
                format!("(\u{2325}{k})")
            } else {
                format!("(Alt+{k})")
            }
        };
        for (mode, label, tip, k) in [
            (MatteMode::Alpha, "Alpha", "Toggle Alpha @0", '4'),
            (
                MatteMode::Boundary,
                "Alpha Boundary",
                "Toggle Alpha Boundary @0",
                '5',
            ),
            (
                MatteMode::Overlay,
                "Alpha Overlay",
                "Toggle Alpha Overlay @0",
                '6',
            ),
        ] {
            let tip = tr(tip).replace("@0", &key(k));
            if ui
                .selectable_label(self.view.mode == mode, tr(label))
                .on_hover_text(&tip)
                .labeled(egui::WidgetType::Button, &tip)
                .clicked()
            {
                self.view.toggle(mode);
            }
        }
        let tip = tr("Toggle Refine Edge X-ray @0").replace("@0", &key('X'));
        if ui
            .selectable_label(self.view.xray, tr("Refine Edge X-ray"))
            .on_hover_text(&tip)
            .labeled(egui::WidgetType::Button, &tip)
            .clicked()
        {
            self.view.xray = !self.view.xray;
        }
        egui::color_picker::color_edit_button_rgb(ui, &mut self.view.color)
            .on_hover_text(tr("Alpha Boundary/Overlay Color"));
        ui.add(
            egui::DragValue::new(&mut self.view.opacity)
                .range(0.0..=100.0)
                .suffix(" %"),
        )
        .on_hover_text(tr("Alpha Boundary/Overlay Opacity"));
    }
}

/// Adds the pointer's position to a stroke being drawn. Each segment is a
/// capsule of the brush radius, so points closer than a quarter of the radius
/// change nothing visible, but every 32 points cost the effect another pass
/// over the layer on every frame, and they all go into the project. The
/// stroke's last point (`last`: the button is up) only needs to have moved.
fn add_point(points: &mut Vec<[f64; 2]>, next: [f64; 2], radius: f64, last: bool) {
    let spacing = if last {
        1.
    } else {
        (radius.abs() / 4.).max(1.)
    };
    if points
        .last()
        .is_none_or(|q| DVec2::from(*q).distance(DVec2::from(next)) >= spacing)
    {
        points.push(next);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn strokes_keep_points_a_quarter_radius_apart() {
        let mut points = vec![[0., 0.]];
        for x in 1..=40 {
            super::add_point(&mut points, [f64::from(x), 0.], 20., false);
        }
        // 40 px at one pixel per frame with a 20 px brush: every 5 px.
        assert_eq!(points.len(), 9);
        assert_eq!(points.last(), Some(&[40., 0.]));
        super::add_point(&mut points, [42., 0.], 20., true);
        assert_eq!(points.last(), Some(&[42., 0.]), "the end of the stroke");
        // A small brush still takes every pixel.
        let mut small = vec![[0., 0.]];
        super::add_point(&mut small, [1., 0.], 2., false);
        assert_eq!(small.len(), 2);
    }
}
