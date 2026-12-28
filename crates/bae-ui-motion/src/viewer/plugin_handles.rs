//! The handles AE plug-ins draw over the picture ([`crate::effects::plugin_ui`]):
//! in the Composition panel for the selected effects of the selected layers, in
//! the Layer panel for the effect it shows.
//! A press on or near one is the plug-in's; anywhere else it is the tool's.

use std::collections::HashMap;

use bae_aex::effect::{dialog, drawn};
use bae_anim::glam::{DVec2, DVec4};
use bae_anim::{EvaluatedComp, EvaluatedLayer};
use bae_model::effect::STATE_PARAM;
use bae_model::{PrimPath, Time};
use bae_render::camera::Projection;
use bae_ui::PanelContext;
use egui::{Color32, CursorIcon, Painter, Rect, Response, Ui};

use crate::effects::plugin_ui::{Asked, Look, Own, interface};
use crate::render::{View, is_3d, layer_bounds};
use crate::session::SharedSession;
use crate::tools::Tool;

use super::effect_points::{PointsFrame, Shown};

#[derive(Default)]
pub(crate) struct PluginHandles {
    effects: HashMap<PrimPath, Own>,
}

/// How the panel shows the input of `layer`'s effects
/// ([`drawn::Over::to_comp`]); `None`: from the side.
pub(super) fn seen(layer: &EvaluatedLayer, view: &View) -> Option<[[f64; 3]; 3]> {
    let camera = view
        .camera
        .filter(|_| is_3d(layer) && !layer.effects_in_comp_space());
    let to_comp = layer.effect_to_comp();
    let m = match camera {
        Some((camera, size)) => {
            let seen = camera.view() * to_comp;
            let [x, y, o] = [seen.x_axis, seen.y_axis, seen.w_axis].map(DVec4::truncate);
            match camera.projection {
                Projection::Perspective => {
                    let lens = camera.intrinsics(size);
                    [x, y, o].map(|v| lens * v)
                }
                Projection::Orthographic { scale } => {
                    let middle = size / 2.0;
                    [
                        (scale * x.truncate()).extend(0.0),
                        (scale * y.truncate()).extend(0.0),
                        (middle + scale * o.truncate()).extend(1.0),
                    ]
                }
            }
        }
        None => {
            let flat = |v: DVec4, w| v.truncate().truncate().extend(w);
            [
                flat(to_comp.x_axis, 0.0),
                flat(to_comp.y_axis, 0.0),
                flat(to_comp.w_axis, 1.0),
            ]
        }
    };
    let [x, y, o] = m;
    let size = x.length().max(y.length()) * x.length().max(y.length()) * o.length();
    (x.cross(y).dot(o).abs() > size * 1e-9).then(|| m.map(|v| v.to_array()))
}

/// The point of the input the handles are most likely around: its middle, if
/// it is in front of the camera, else the corner that is furthest in front.
fn around(m: &[[f64; 3]; 3], (min, max): (DVec2, DVec2)) -> Option<DVec2> {
    let depth = |p: DVec2| p.x * m[0][2] + p.y * m[1][2] + m[2][2];
    let middle = (min + max) / 2.0;
    if depth(middle) > 0.0 {
        return Some(middle);
    }
    let corners = [min, max, DVec2::new(min.x, max.y), DVec2::new(max.x, min.y)];
    let first = corners
        .into_iter()
        .max_by(|a, b| depth(*a).total_cmp(&depth(*b)))?;
    // (Not the corner itself, where it may be at the camera.)
    (depth(first) > 0.0).then_some(first)
}

/// A panel with a picture.
#[derive(Clone, Copy)]
pub(crate) enum Panel<'a> {
    /// The composition.
    Comp,
    /// A layer on its own, of this composition.
    Layer(&'a EvaluatedComp),
}

/// How the panel shows `layer`; `None`: from the side, or it is behind the
/// camera. `corner`: where the panel's coordinates have that of the picture.
pub(super) fn over(
    comp: &EvaluatedComp,
    layer: &EvaluatedLayer,
    view: &View,
    panel: Panel<'_>,
    corner: egui::Vec2,
) -> Option<drawn::Over> {
    let shown = seen(layer, view)?;
    let bounds = match layer.effects_in_comp_space() {
        true => None,
        false => layer_bounds(layer),
    };
    let bounds = bounds.unwrap_or_else(|| {
        let size = DVec2::new(comp.width.into(), comp.height.into());
        (DVec2::ZERO, size)
    });
    let [x, y] = [corner.x, corner.y].map(f64::from);
    let scale = f64::from(view.scale);
    let wide = scale * f64::from(view.aspect);
    Some(match panel {
        Panel::Comp => drawn::Over {
            window: drawn::Window::Comp,
            to_comp: shown,
            middle: around(&shown, bounds)?.to_array(),
            to_frame: [wide, 0.0, 0.0, scale, x, y],
        },
        // The picture is the layer as large as it is, and goes straight to the panel;
        // the plug-in still hears where the composition has it (AE 26.2.1).
        Panel::Layer(whole) => {
            let size = DVec2::new(whole.width.into(), whole.height.into());
            let camera = Some((super::view3d::active_camera(whole, size), size));
            let there = whole
                .layer(&layer.path)
                .and_then(|l| seen(l, &View { camera, ..*view }))
                .and_then(|m| Some((m, around(&m, bounds)?)));
            let nowhere = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            let (to_comp, middle) = there.unwrap_or((nowhere, DVec2::ZERO));
            let [_, _, [left, top, _]] = shown;
            drawn::Over {
                window: drawn::Window::Layer,
                to_comp,
                middle: middle.to_array(),
                to_frame: [wide, 0.0, 0.0, scale, x + left * wide, y + top * scale],
            }
        }
    })
}

/// `of`: whose handles, in which panel. `area`: the panel's picture.
/// `taken`: another handle has the pointer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn frame(
    state: &mut PluginHandles,
    ui: &Ui,
    resp: &Response,
    area: Rect,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    (of, panel): (&Shown, Panel<'_>),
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
    let (playing, shown) = {
        let s = session.lock();
        let shown = super::view_options::shown_controls(&s).effect_controls;
        (s.is_playing(), shown)
    };
    let Shown { layers, effects } = of;
    if !shown || playing || effects.is_empty() || !dialog::any() {
        state.effects.clear();
        return out;
    }
    let Some(registries) = crate::effects::registries(cx.resources) else {
        return out;
    };
    state.effects.retain(|effect, _| effects.contains(effect));
    // AE's coordinates in the panel begin at the corner of the picture. (Not
    // between two points: what is drawn is on whole ones.)
    let corner = (view.origin - area.min).floor();
    let [left, top] = [-corner.x as i32, -corner.y as i32];
    let [width, height] = [area.width(), area.height()].map(|v| v.round() as i32);
    let area = Rect::from_min_size(area.min + corner, area.size());
    let part = view.origin - area.min;
    for layer in crate::common::layers_in(comp, layers) {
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
            let Some(over) = over(comp, layer, view, panel, part) else {
                continue;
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
                    frame: [left, top, left + width, top + height],
                    scale: ui.pixels_per_point(),
                    interface: interface(),
                    over: Some(over),
                },
            };
            let near = resp
                .hover_pos()
                .is_some_and(|p| own.is_near(p - area.min) && !taken && !out.owns);
            own.step(ui, cx, asked, near);
            if let Some(info) = own.take_info() {
                crate::effects::inform(session, info);
            }
            if own.is_never() {
                continue;
            }
            own.paint(painter, area.min, Some(over), Color32::WHITE);
            out.owns |= own.is_held();
            if (near || own.is_held()) && tool == Tool::Selection {
                out.cursor = own.icon().or(Some(CursorIcon::Move));
            }
        }
    }
    out
}
