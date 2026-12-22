//! The handles AE plug-ins draw over the picture in the Composition panel, for
//! the selected effects of the selected layers ([`crate::effects::plugin_ui`]).
//! A press on or near one is the plug-in's; anywhere else it is the tool's.

use std::collections::HashMap;

use bae_aex::effect::{dialog, drawn};
use bae_anim::EvaluatedComp;
use bae_model::{PrimPath, Time};
use bae_ui::PanelContext;
use egui::{Color32, CursorIcon, Painter, Rect, Response, Ui};

use crate::effects::plugin_ui::{Asked, Look, Own, interface};
use crate::render::View;
use crate::session::SharedSession;
use crate::tools::Tool;

use super::effect_points::PointsFrame;

#[derive(Default)]
pub(crate) struct PluginHandles {
    effects: HashMap<PrimPath, Own>,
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
            let m = layer.effect_to_comp().to_cols_array_2d();
            let over = drawn::Over {
                to_comp: [m[0][0], m[0][1], m[1][0], m[1][1], m[3][0], m[3][1]],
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
                        .map(|p| effect.param(p.id).cloned())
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
