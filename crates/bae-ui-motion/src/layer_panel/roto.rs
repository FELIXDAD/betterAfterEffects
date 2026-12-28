use super::*;
use crate::tools::{Tool, cursor};
use crate::vision_bake::{self, Status};
use bae_anim::{EvaluatedEffect, EvaluatedLayer};
use bae_ui::cursor::Sign;
use bae_ui::widgets::HotNumber;
use bae_ui::{Icon, color_picker, dialog};
use bae_vision::{FROZEN, ROTO, SPAN, STROKES};
use serde_json::json;

/// Height of the propagation span under the time ruler (AE 26: 13 pt).
pub(super) const TRACK_H: f32 = 15.0;

struct StrokeInput {
    layer: PrimPath,
    time: Time,
    radius: f64,
    background: bool,
    tool: Tool,
    new_base: bool,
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
    overlay: [f32; 3],
    boundary_opacity: f32,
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
            boundary_opacity: 100.,
            overlay: [1., 0., 0.],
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
        let (color, opacity) = if self.mode == MatteMode::Overlay {
            (self.overlay, self.opacity)
        } else {
            (self.color, self.boundary_opacity)
        };
        let [r, g, b] = color.map(f64::from);
        params.insert(
            key(bae_vision::VIEW_COLOR),
            Value::Color([r, g, b, f64::from(opacity / 100.0).clamp(0.0, 1.0)]),
        );
        params.insert(
            key(bae_vision::XRAY),
            Value::Bool(self.xray && self.mode != MatteMode::Alpha),
        );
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
    shown_effect: Option<PrimPath>,
    stroke: Option<StrokeInput>,
    ring: Option<(egui::Pos2, f32, Color32)>,
    dragging: Option<(PrimPath, Time, bool)>,
    pending_base: Option<(PrimPath, Time)>,
    run: Option<Run>,
    play: bool,
    can_play: bool,
    menu_span: Option<(PrimPath, Time)>,
    progress: Option<(PrimPath, u64, Time, Time)>,
    /// Cmd/Ctrl-drag (AE): the brush size, from this centre.
    sizing: Option<egui::Pos2>,
    message: String,
    /// Why a press just now drew nothing, and until when that is shown.
    refused: Option<(String, f64)>,
    /// The strokes the picture does not show yet, and when the first was let go.
    drying: Vec<StrokeInput>,
    dried_from: f64,
}

/// How long the reason of a press that drew nothing stays.
const REFUSED_SECONDS: f64 = 5.0;
/// How long the matte may take before the panel says that it computes.
const QUIET_SECONDS: f64 = 0.25;
impl Brush {
    /// Open the matte on first viewing a layer (including a reopened
    /// frozen one). Leave an explicit View popup choice alone afterwards.
    pub fn select_preview(&mut self, effect: Option<&PrimPath>, roto_tool: bool) -> bool {
        let changed = self.shown_effect.as_ref() != effect;
        if changed {
            self.shown_effect = effect.cloned();
            self.message.clear();
            self.refused = None;
            self.pending_base = None;
            self.dragging = None;
            self.menu_span = None;
            self.stop();
        }
        changed || roto_tool
    }
    /// Why the last press drew nothing.
    #[cfg(test)]
    pub fn refused(&self) -> Option<&str> {
        self.refused.as_ref().map(|(why, _)| why.as_str())
    }
    pub fn cancel_stroke(&mut self) {
        self.stroke = None;
        self.ring = None;
        self.sizing = None;
    }
    /// The ink of the strokes, the brush's ring, and what the panel has to say
    /// over the picture. `ready`: the picture shows the project as it is now,
    /// so it has all the strokes in it.
    pub fn cursor(&mut self, ui: &Ui, area: Rect, view: &View, min: DVec2, ready: bool) {
        let painter = ui.painter_at(area);
        let now = ui.input(|i| i.time);
        // (The command of a stroke runs after the frame it ended in.)
        if ready && now > self.dried_from {
            self.drying.clear();
        }
        for s in self.drying.iter().chain(&self.stroke) {
            let c = ink(s.tool, s.background);
            let r = (s.radius as f32 * view.scale).max(1.);
            let mut last = None;
            for point in &s.points {
                let p = view.to_screen(DVec2::from(*point) - min);
                if let Some(a) = last {
                    painter.line_segment([a, p], Stroke::new(2. * r, c));
                }
                painter.circle_filled(p, r, c);
                last = Some(p);
            }
        }
        let slow = !self.drying.is_empty() && now - self.dried_from > QUIET_SECONDS;
        if !self.drying.is_empty() {
            ui.ctx().request_repaint();
        }
        self.refused.take_if(|(_, until)| now > *until);
        let says = self.refused.as_ref().map(|(why, _)| why.as_str());
        if let Some(text) = says.or(slow.then(|| tr("Computing the matte…"))) {
            banner(&painter, area, text);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
        if let Some((p, r, c)) = self.ring {
            let sign = match c {
                Color32::WHITE => None,
                Color32::RED => Some(Sign::Minus),
                _ => Some(Sign::Plus),
            };
            if self.sizing.is_some() {
                // (Around where the drag began, not at the pointer.)
                painter.circle_stroke(p, r, Stroke::new(1.5, c));
            } else {
                cursor::brush(ui, &painter, p, r, c, sign);
            }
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
        tool: Tool,
    ) {
        let fx = layer.effects.iter().find(|e| e.match_name == ROTO);
        let refine = tool == Tool::RefineEdge;
        let new_base = self
            .pending_base
            .as_ref()
            .is_some_and(|(l, t)| *l == layer.path && *t == layer.layer_time);
        if !new_base {
            self.pending_base = None;
        }
        let bg = ui.input(|i| i.modifiers.alt);
        let locked = fx.and_then(|e| lock_reason(cx, e));
        let has_base = fx.is_some_and(|e| {
            bae_vision::spans(e.param(SPAN), e.param(STROKES))
                .iter()
                .any(|s| s.contains(layer.layer_time))
        });
        self.drying
            .retain(|s| s.layer == layer.path && s.time == layer.layer_time);
        let refused = cannot_edit(cx, layer)
            .or_else(|| locked.map(|reason| tr(reason).to_owned()))
            .or_else(|| {
                let first = (bg || refine) && (!has_base || new_base);
                first.then(|| tr(foreground_first(bg)).to_owned())
            });
        if let Some(reason) = refused {
            self.cancel_stroke();
            let resp = ui.interact(area, ui.id().with("roto_blocked"), Sense::click_and_drag());
            // A hover text comes late, and not at all to who draws at once.
            if resp.is_pointer_button_down_on() {
                let until = ui.input(|i| i.time) + REFUSED_SECONDS;
                self.refused = Some((reason.clone(), until));
            }
            resp.on_hover_cursor(egui::CursorIcon::NotAllowed)
                .on_hover_text(reason);
            return;
        }
        if self
            .stroke
            .as_ref()
            .is_some_and(|s| s.layer != layer.path || s.time != layer.layer_time || s.tool != tool)
        {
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
        if response.is_pointer_button_down_on() {
            self.refused = None;
            self.stop();
            common::session(cx.resources).lock().stop();
        }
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
        self.ring = response
            .hover_pos()
            .map(|p| (p, (radius as f32 * view.scale).max(1.), ink(tool, bg)));
        let loc = |p| (view.to_comp(p) + min).to_array();
        if (response.drag_started_by(egui::PointerButton::Primary)
            || response.clicked_by(egui::PointerButton::Primary))
            && let Some(p) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())
            && !ui.input(|i| i.modifiers.command)
        {
            self.stroke = Some(StrokeInput {
                layer: layer.path.clone(),
                time: layer.layer_time,
                radius,
                background: bg,
                tool,
                new_base,
                points: vec![loc(p)],
            });
        }
        let Some(s) = self.stroke.as_mut() else {
            return;
        };
        for p in bae_ui::clicks::passed(ui.ctx(), egui::PointerButton::Primary) {
            add_point(&mut s.points, loc(p), s.radius, false);
        }
        if let Some(p) = response.interact_pointer_pos()
            && !ui.input(|i| i.pointer.primary_down())
        {
            add_point(&mut s.points, loc(p), s.radius, true);
        }
        if ui.input(|i| i.pointer.primary_down()) {
            self.run = None;
            ui.ctx().request_repaint();
        } else {
            cx.invoke_with(
                "roto.stroke",
                json!({
                    "layer": s.layer, "time": s.time, "radius": s.radius,
                    "background": s.background, "refine": s.tool==Tool::RefineEdge, "points": s.points,
                    "manual":s.tool==Tool::SelectionBrush,"quick":s.tool==Tool::QuickSelection,"new_base":s.new_base
                }),
            );
            if s.tool == Tool::RefineEdge && !s.background {
                self.view.xray = true;
            }
            self.pending_base = None;
            if self.drying.is_empty() {
                self.dried_from = ui.input(|i| i.time);
            }
            self.drying.extend(self.stroke.take());
            ui.ctx().request_repaint();
        }
    }
}

/// Why nothing can be drawn on `layer`, whatever its matte is like.
fn cannot_edit(cx: &PanelContext<'_>, layer: &EvaluatedLayer) -> Option<String> {
    use bae_ui::read_only::{LAYER_LOCKED, READ_ONLY};
    if bae_ui::ProjectReadOnly::of(cx.resources) {
        return Some(tr(READ_ONLY).to_owned());
    }
    if query::is_locked(cx.stage, &layer.path) {
        let name = query::display_name_of(cx.stage, &layer.path);
        return Some(tr(LAYER_LOCKED).replace("{name}", &name));
    }
    let shows = bae_motion::roto::bounds(cx.stage, &layer.path)
        .is_some_and(|b| (b.lo..=b.hi).contains(&layer.layer_time));
    (!shows).then(|| tr(OUTSIDE).to_owned())
}

const OUTSIDE: &str =
    "The layer does not show at the current time. Move the current-time indicator onto it.";

/// The first stroke must mark the subject.
fn foreground_first(background: bool) -> &'static str {
    if !background {
        "Mark foreground first: draw on the subject with the Object Matte tool."
    } else if cfg!(target_os = "macos") {
        "Mark foreground first: draw on the subject without Option."
    } else {
        "Mark foreground first: draw on the subject without Alt."
    }
}

/// A line of text over the lower edge of the picture.
fn banner(painter: &egui::Painter, area: Rect, text: &str) {
    let bar = Rect::from_min_max(pos2(area.left(), area.bottom() - 20.), area.max);
    painter.rect_filled(bar, 0., Color32::from_rgb(62, 65, 109));
    painter.text(
        bar.left_center() + vec2(6., 0.),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(12.),
        Color32::WHITE,
    );
}

fn ink(tool: Tool, background: bool) -> Color32 {
    if background {
        Color32::RED
    } else if tool == Tool::RefineEdge {
        Color32::LIGHT_BLUE
    } else {
        Color32::GREEN
    }
}

fn lock_reason(cx: &PanelContext<'_>, fx: &EvaluatedEffect) -> Option<&'static str> {
    if fx.param(FROZEN).and_then(Value::as_prim_ref).is_some() {
        Some("Object Matte propagation is frozen. Unfreeze to update.")
    } else if cx
        .resources
        .get::<vision_bake::Jobs>()
        .is_some_and(|jobs| jobs.freezing(&fx.path))
    {
        Some("Freezing Object Matte. Cancel to edit.")
    } else {
        None
    }
}

mod span;
use span::Run;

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
        for (mode, icon, tip, k) in [
            (MatteMode::Alpha, Icon::MatteAlpha, "Toggle Alpha @0", '4'),
            (
                MatteMode::Boundary,
                Icon::MatteBoundary,
                "Toggle Alpha Boundary @0",
                '5',
            ),
            (
                MatteMode::Overlay,
                Icon::MatteOverlay,
                "Toggle Alpha Overlay @0",
                '6',
            ),
        ] {
            let tip = tr(tip).replace("@0", &key(k));
            if super::bar::icon(ui, icon, &tip, true, self.view.mode == mode) {
                self.view.toggle(mode);
            }
        }
        let tip = tr("Toggle Refine Edge X-ray @0").replace("@0", &key('X'));
        if super::bar::icon(ui, Icon::RefineEdge, &tip, true, self.view.xray) {
            self.view.xray = !self.view.xray;
        }
        let shown = matches!(self.view.mode, MatteMode::Boundary | MatteMode::Overlay);
        let (color, opacity) = if self.view.mode == MatteMode::Overlay {
            (&mut self.view.overlay, &mut self.view.opacity)
        } else {
            (&mut self.view.color, &mut self.view.boundary_opacity)
        };
        ui.add_space(6.0);
        dialog::enabled_ui(ui, shown, |ui| {
            let name = tr("Alpha Boundary/Overlay Color");
            let [r, g, b] = *color;
            let mut rgba = [r, g, b, 1.0].map(f64::from);
            let id = ui.id().with("matte_color");
            let size = vec2(14.0, 14.0);
            let picked = color_picker::color_button(ui, id, &mut rgba, size, name, name);
            if let color_picker::ColorEdit::Commit([r, g, b, _]) = picked {
                *color = [r, g, b].map(|v| v as f32);
            }
            ui.add_space(6.0);
            let name = tr("Alpha Boundary/Overlay Opacity");
            let mut percent = f64::from(*opacity);
            ui.add(
                HotNumber::new(&mut percent)
                    .label(name)
                    .range(0.0..=100.0)
                    .suffix(" %"),
            )
            .on_hover_text(name);
            *opacity = percent as _;
        });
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
