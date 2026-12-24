//! Effect point controls (AE): the Point / 3D Point parameters of the selected
//! effects of the selected layers drawn as crosshairs in the layer's label
//! color; the Selection tool drags them (one undo step per drag).

use bae_anim::glam::{DMat4, DVec2, DVec3};
use bae_anim::{EvaluatedComp, EvaluatedLayer};
use bae_model::effect::{ParamKind, param_attr};
use bae_model::{PrimPath, Time, Value};
use bae_motion::query;
use bae_ui::PanelContext;
use bae_ui::theme;
use egui::{Color32, CursorIcon, Painter, Pos2, Response, Stroke, Ui, vec2};

use crate::common::{self, Edit};
use crate::render::{View, is_3d};
use crate::session::SharedSession;
use crate::tools::Tool;

use super::prefs::ViewerPrefs;

/// Pointer distance (points) that grabs a crosshair.
const HIT: f32 = 6.0;

/// A crosshair being dragged.
pub(crate) struct PointDrag {
    effect: PrimPath,
    id: u32,
    /// A 3D point's z (kept while dragging in x / y).
    z: Option<f64>,
    plane: Plane,
}

/// The input of a layer's effects, in the composition.
#[derive(Clone, Copy)]
struct Plane {
    to_comp: DMat4,
    /// It is seen through the camera.
    three_d: bool,
}

impl Plane {
    fn of(layer: &EvaluatedLayer) -> Self {
        Plane {
            to_comp: layer.effect_to_comp(),
            three_d: is_3d(layer) && !layer.effects_in_comp_space(),
        }
    }

    /// The point `z` deep in it that shows at `at`.
    fn under(&self, view: &View, at: Pos2, z: f64) -> Option<DVec3> {
        let p = view.to_comp(at);
        let inverse = self.to_comp.inverse();
        let Some((camera, size)) = view.camera.filter(|_| self.three_d) else {
            return Some(inverse.transform_point3(p.extend(0.0)));
        };
        let (origin, dir) = super::gizmo3d::ray(&camera, size, p);
        let origin = inverse.transform_point3(origin);
        let dir = inverse.transform_vector3(dir);
        let distance = (z - origin.z) / dir.z;
        (distance.is_finite() && distance >= 0.0).then(|| origin + distance * dir)
    }
}

/// Where the point `p` of the input of `layer`'s effects is in the composition;
/// `None` behind the camera.
pub(super) fn in_comp(layer: &EvaluatedLayer, view: &View, p: DVec3) -> Option<DVec2> {
    let plane = Plane::of(layer);
    let world = plane.to_comp.transform_point3(p);
    match view.camera.filter(|_| plane.three_d) {
        Some((camera, size)) => camera.project(world, size),
        None => Some(world.truncate()),
    }
}

/// Whose controls a panel draws over its picture, and where the pointer moves
/// them.
pub(crate) struct Shown {
    /// The layers,
    pub layers: Vec<PrimPath>,
    /// and their effects.
    pub effects: Vec<PrimPath>,
}

impl Shown {
    /// The Composition panel's: the selected ones.
    pub(crate) fn selected(session: &SharedSession) -> Self {
        let s = session.lock();
        Shown {
            layers: s.selected_layers.clone(),
            effects: s.selected_effects.clone(),
        }
    }
}

#[derive(Default)]
pub(crate) struct EffectPoints {
    drag: Option<PointDrag>,
}

struct Handle {
    effect: PrimPath,
    id: u32,
    z: Option<f64>,
    plane: Plane,
    pos: Pos2,
    color: Color32,
}

/// What the frame did: whether it owns the pointer (the Selection tool must
/// not also move the layer) and the cursor to show.
pub(crate) struct PointsFrame {
    pub owns: bool,
    pub cursor: Option<CursorIcon>,
}

fn handles(
    cx: &PanelContext<'_>,
    shown: &Shown,
    comp: &EvaluatedComp,
    view: &View,
    prefs: &ViewerPrefs,
) -> Vec<Handle> {
    let Shown { layers, effects } = shown;
    if effects.is_empty() {
        return Vec::new();
    }
    let Some(registries) = crate::effects::registries(cx.resources) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for layer in crate::common::layers_in(comp, layers) {
        let label = cx
            .stage
            .prim(&layer.path)
            .and_then(|v| query::static_value(&v, "label"))
            .and_then(|v| v.as_f64())
            .map_or(8, |v| v as usize);
        let color = prefs.handle_color(theme::label_color(label));
        for e in layer.effects.iter().filter(|e| effects.contains(&e.path)) {
            let Some(def) = registries.def(&e.match_name) else {
                continue;
            };
            for param in &def.params {
                if param.flags.hidden
                    || !matches!(param.kind, ParamKind::Point | ParamKind::Point3d)
                {
                    continue;
                }
                let default;
                let point = match e.param(param.id) {
                    Some(value) => Some(value),
                    None => {
                        default =
                            bae_motion::effect::instance_default(cx.stage, &layer.path, param);
                        default.as_ref()
                    }
                };
                let (x, y, z) = match point {
                    Some(Value::Vec2([x, y])) => (*x, *y, None),
                    Some(Value::Vec3([x, y, z])) => (*x, *y, Some(*z)),
                    _ => continue,
                };
                let Some(at) = in_comp(layer, view, DVec3::new(x, y, z.unwrap_or(0.0))) else {
                    continue;
                };
                out.push(Handle {
                    effect: e.path.clone(),
                    id: param.id,
                    z,
                    plane: Plane::of(layer),
                    pos: view.to_screen(at),
                    color,
                });
            }
        }
    }
    out
}

/// AE's effect point: a small circle with a cross, over a dark halo.
fn paint(painter: &Painter, pos: Pos2, color: Color32) {
    let r = 4.5;
    let arm = 5.0;
    for (width, c) in [(3.0, Color32::from_black_alpha(140)), (1.0, color)] {
        let s = Stroke::new(width, c);
        painter.circle_stroke(pos, r, s);
        painter.line_segment([pos - vec2(arm, 0.0), pos + vec2(arm, 0.0)], s);
        painter.line_segment([pos - vec2(0.0, arm), pos + vec2(0.0, arm)], s);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn frame(
    state: &mut EffectPoints,
    ui: &Ui,
    resp: &Response,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    shown: &Shown,
    comp: &EvaluatedComp,
    view: &View,
    tool: Tool,
    painter: &Painter,
    prefs: &ViewerPrefs,
    now: Time,
) -> PointsFrame {
    // View Options ▸ Effect Controls off: no crosshairs, nothing to drag.
    if !super::view_options::shown_controls(&session.lock()).effect_controls {
        state.drag = None;
        return PointsFrame {
            owns: false,
            cursor: None,
        };
    }
    if let Some(hit) = place_point(ui, resp, cx, session, comp, view, now) {
        return hit;
    }
    if tool == Tool::Selection
        && let Some(hit) = crypto_pick(ui, resp, cx, session, shown, comp, view, now)
    {
        return hit;
    }
    let handles = handles(cx, shown, comp, view, prefs);
    for h in &handles {
        paint(painter, h.pos, h.color);
    }
    let mut out = PointsFrame {
        owns: state.drag.is_some(),
        cursor: None,
    };
    if tool != Tool::Selection {
        state.drag = None;
        return out;
    }
    let near = |p: Pos2| {
        handles
            .iter()
            .filter(|h| h.pos.distance(p) <= HIT)
            .min_by(|a, b| a.pos.distance(p).total_cmp(&b.pos.distance(p)))
    };
    if state.drag.is_none() {
        let pressed = ui.input(|i| i.pointer.primary_pressed());
        let origin = ui.input(|i| i.pointer.press_origin());
        if let Some(h) = origin.filter(|_| resp.hovered()).and_then(near)
            && (pressed || resp.drag_started_by(egui::PointerButton::Primary))
        {
            state.drag = Some(PointDrag {
                effect: h.effect.clone(),
                id: h.id,
                z: h.z,
                plane: h.plane,
            });
        }
    }
    if let Some(d) = &state.drag {
        out.owns = true;
        out.cursor = Some(CursorIcon::Move);
        let attr = param_attr(d.id);
        let released = !ui.input(|i| i.pointer.primary_down());
        let at = resp.interact_pointer_pos().or(resp.hover_pos());
        let under = at.and_then(|p| d.plane.under(view, p, d.z.unwrap_or(0.0)));
        let value = under.map(|l| match d.z {
            Some(z) => Value::Vec3([l.x, l.y, z]),
            None => Value::Vec2([l.x, l.y]),
        });
        let moved = resp.dragged() || resp.drag_stopped();
        match (value, released) {
            (Some(v), true) if moved => {
                common::apply_edit(cx, session, &d.effect, &attr, now, Edit::Commit(v));
            }
            (Some(v), false) if moved => {
                common::apply_edit(cx, session, &d.effect, &attr, now, Edit::Live(v));
            }
            _ => {}
        }
        if released {
            state.drag = None;
        }
    } else if let Some(p) = resp.hover_pos()
        && near(p).is_some()
    {
        out.cursor = Some(CursorIcon::Move);
    }
    out
}

/// A Point parameter's crosshair button is on (Effect Controls): the next
/// click puts the point under the pointer (in effect input space); Escape
/// turns it off.
fn place_point(
    ui: &Ui,
    resp: &Response,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    comp: &EvaluatedComp,
    view: &View,
    now: Time,
) -> Option<PointsFrame> {
    let (effect, id) = session.lock().point_pick.clone()?;
    let (layer, instance) = comp
        .layers
        .iter()
        .find_map(|l| l.effects.iter().find(|e| e.path == effect).map(|e| (l, e)))?;
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        session.lock().point_pick = None;
        return None;
    }
    if let Some(p) = resp.hover_pos()
        && ui.input(|i| i.pointer.primary_pressed())
        && let z = match instance.param(id) {
            Some(Value::Vec3([_, _, z])) => *z,
            _ => 0.0,
        }
        && let Some(l) = Plane::of(layer).under(view, p, z)
    {
        let value = match instance.param(id) {
            Some(Value::Vec3([_, _, z])) => Value::Vec3([l.x, l.y, *z]),
            _ => Value::Vec2([l.x, l.y]),
        };
        common::apply_edit(
            cx,
            session,
            &effect,
            &param_attr(id),
            now,
            Edit::Commit(value),
        );
        session.lock().point_pick = None;
    }
    Some(PointsFrame {
        owns: true,
        cursor: Some(CursorIcon::Crosshair),
    })
}

/// Pick the first-ranked ID from the displayed frame, then store that ID in
/// the effect. A moving object keeps its matte when the playhead advances.
#[allow(clippy::too_many_arguments)]
fn crypto_pick(
    ui: &Ui,
    resp: &Response,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    shown: &Shown,
    comp: &EvaluatedComp,
    view: &View,
    now: Time,
) -> Option<PointsFrame> {
    use bae_effects::exr_controls::{self, CryptoSelection};
    let pos = resp.hover_pos()?;
    let frame = session.lock().channel_frame.clone()?;
    if frame.comp != comp.path || frame.time != now {
        return None;
    }
    for layer in crate::common::layers_in(comp, &shown.layers) {
        let Some(info) = frame.layers.get(&layer.path) else {
            continue;
        };
        let Some(effect) = layer.effects.iter().find(|e| {
            e.enabled && e.match_name == "Cryptomatte" && shown.effects.contains(&e.path)
        }) else {
            continue;
        };
        let mut sel: CryptoSelection = exr_controls::read(effect.param(1));
        let group = if sel.layer.is_empty() {
            info.crypto.first()
        } else {
            info.crypto.iter().find(|l| l.name == sel.layer)
        }?;
        if ui.input(|i| i.pointer.primary_pressed()) {
            let Some(q) = Plane::of(layer).under(view, pos, 0.0) else {
                continue;
            };
            if q.is_finite()
                && let Some(id) = info.pick(group, [q.x.floor() as i32, q.y.floor() as i32])
            {
                sel.layer = group.name.clone();
                let modifiers = ui.input(|i| i.modifiers);
                if modifiers.alt {
                    sel.objects.remove(&id);
                } else {
                    if !modifiers.shift {
                        sel.objects.clear();
                    }
                    sel.objects.insert(id);
                }
                common::apply_edit(
                    cx,
                    session,
                    &effect.path,
                    &param_attr(1),
                    now,
                    Edit::Commit(exr_controls::value(&sel)),
                );
                ui.ctx().request_repaint();
            }
        }
        return Some(PointsFrame {
            owns: true,
            cursor: Some(CursorIcon::Crosshair),
        });
    }
    None
}
