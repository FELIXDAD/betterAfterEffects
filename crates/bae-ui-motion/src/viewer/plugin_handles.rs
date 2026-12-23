//! The handles AE plug-ins draw over the picture in the Composition panel, for
//! the selected effects of the selected layers ([`crate::effects::plugin_ui`]).
//! A press on or near one is the plug-in's; anywhere else it is the tool's.

use std::collections::HashMap;

use bae_aex::effect::{dialog, drawn};
use bae_anim::glam::{DVec2, DVec3};
use bae_anim::{EvaluatedComp, EvaluatedLayer};
use bae_model::effect::STATE_PARAM;
use bae_model::{PrimPath, Time};
use bae_ui::PanelContext;
use egui::{Color32, CursorIcon, Painter, Rect, Response, Ui};

use crate::effects::plugin_ui::{Asked, Look, Own, interface};
use crate::render::{View, layer_bounds};
use crate::session::SharedSession;
use crate::tools::Tool;

use super::effect_points::{PointsFrame, in_comp};

#[derive(Default)]
pub(crate) struct PluginHandles {
    effects: HashMap<PrimPath, Own>,
}

/// How the composition shows the input of `layer`'s effects
/// ([`drawn::Over::to_comp`]), from where the corners of a square in it are.
pub(super) fn seen(layer: &EvaluatedLayer, view: &View) -> Option<[[f64; 3]; 3]> {
    const SIDE: f64 = 100.0;
    let at = |x: f64, y: f64| in_comp(layer, view, DVec3::new(x * SIDE, y * SIDE, 0.0));
    let [o, x, xy, y] = [at(0.0, 0.0)?, at(1.0, 0.0)?, at(1.0, 1.0)?, at(0.0, 1.0)?];
    // Where parallel sides meet: nowhere, without a camera.
    let (a, b, c) = (x - xy, y - xy, o - x + xy - y);
    let det = a.perp_dot(b);
    if det.abs() < 1e-9 {
        // Seen from the side.
        return None;
    }
    let (g, h) = (c.perp_dot(b) / det, a.perp_dot(c) / det);
    let (right, down) = (x - o + g * x, y - o + h * y);
    let side = |v: DVec2, w: f64| [v.x / SIDE, v.y / SIDE, w / SIDE];
    Some([side(right, g), side(down, h), [o.x, o.y, 1.0]])
}

/// `area`: the panel's picture. `taken`: another handle has the pointer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn frame(
    state: &mut PluginHandles,
    ui: &Ui,
    resp: &Response,
    area: Rect,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    comp: &EvaluatedComp,
    view: &View,
    tool: Tool,
    painter: &Painter,
    now: Time,
    taken: bool,
) -> PointsFrame {
    let mut out = PointsFrame {
        owns: false,
        cursor: None,
    };
    let (layers, effects, playing, shown) = {
        let s = session.lock();
        let shown = super::view_options::shown_controls(&s).effect_controls;
        (
            s.selected_layers.clone(),
            s.selected_effects.clone(),
            s.is_playing(),
            shown,
        )
    };
    if !shown || playing || effects.is_empty() || !dialog::any() {
        state.effects.clear();
        return out;
    }
    let Some(registries) = crate::effects::registries(cx.resources) else {
        return out;
    };
    state.effects.retain(|effect, _| effects.contains(effect));
    let (scale, aspect) = (f64::from(view.scale), f64::from(view.aspect));
    let corner = view.origin - area.min;
    let to_frame = [
        scale * aspect,
        0.0,
        0.0,
        scale,
        f64::from(corner.x),
        f64::from(corner.y),
    ];
    for layer in crate::common::layers_in(comp, &layers) {
        for effect in layer.effects.iter().filter(|e| e.enabled) {
            if !effects.contains(&effect.path) {
                continue;
            }
            let Some(def) = registries.def(&effect.match_name) else {
                continue;
            };
            if def.plugin.is_none()
                || !dialog::registered(&def).is_some_and(|fx| fx.may_draw_handles())
            {
                continue;
            }
            // (Partly behind the camera.)
            let Some(to_comp) = seen(layer, view) else {
                continue;
            };
            let bounds = match layer.effects_in_comp_space() {
                true => None,
                false => layer_bounds(layer),
            };
            let middle = match bounds {
                Some((min, max)) => (min + max) / 2.0,
                None => DVec2::new(comp.width.into(), comp.height.into()) / 2.0,
            };
            let over = drawn::Over {
                to_comp,
                middle: middle.to_array(),
                to_frame,
            };
            let own = state.effects.entry(effect.path.clone()).or_default();
            let asked = Asked {
                effect: &effect.path,
                param: drawn::HANDLES,
                now,
                playing: false,
                enabled: tool == Tool::Selection || own.is_held(),
                visible: true,
                hover: resp.hover_pos().filter(|_| tool == Tool::Selection),
                rect: area,
                look: Look {
                    values: def
                        .params
                        .iter()
                        .map(|p| p.id)
                        .chain([STATE_PARAM])
                        .map(|id| effect.param(id).cloned())
                        .collect(),
                    size: [area.width(), area.height()].map(|v| v.round() as i32),
                    scale: ui.pixels_per_point(),
                    interface: interface(),
                    over: Some(over),
                },
            };
            let near = resp
                .hover_pos()
                .is_some_and(|p| own.is_near(p - area.min) && !taken && !out.owns);
            own.step(ui, cx, asked, near);
            if own.is_never() {
                continue;
            }
            own.paint(painter, area.min, Some(over), Color32::WHITE);
            out.owns |= own.is_held();
            if (near || own.is_held()) && tool == Tool::Selection {
                out.cursor = Some(CursorIcon::Move);
            }
        }
    }
    out
}
