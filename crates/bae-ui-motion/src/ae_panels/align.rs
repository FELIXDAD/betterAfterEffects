//! The Align panel (AE: Window > Align): "Align Layers to:" Selection or
//! Composition, six align buttons and six distribute buttons. Each click moves
//! the selected 2D layers by their bounds in one undo step (keyframed positions
//! get a key at the current time, as dragging in the viewer).

use bae_anim::EvaluatedComp;
use bae_anim::glam::{DMat4, DVec2};
use bae_model::PrimPath;
use bae_ui::dialog;
use bae_ui::icons::{self, Icon};
use bae_ui::{Panel, PanelContext, tr};
pub use bae_ui_panels::arrange::{Bounds, Edge, align_offsets, distribute_offsets};
use egui::{Align2, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::common::{self, EvalCache};
use crate::render::{Affine, layer_bounds};
use crate::viewer::transform::{Kind, TransformDrag};

/// What layers are aligned to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlignTo {
    /// The selected layers' bounds (needs two layers).
    #[default]
    Selection,
    Composition,
}

/// AE's buttons: (edge, icon, tooltip).
const ALIGN: [(Edge, Icon, &str); 6] = [
    (Edge::Left, Icon::AlignLeft, "Align Left"),
    (Edge::HCenter, Icon::AlignCenter, "Align Horizontally"),
    (Edge::Right, Icon::AlignRight, "Align Right"),
    (Edge::Top, Icon::AlignTop, "Align Top"),
    (Edge::VCenter, Icon::AlignMiddle, "Align Vertically"),
    (Edge::Bottom, Icon::AlignBottom, "Align Bottom"),
];
const DISTRIBUTE: [(Edge, Icon, &str); 6] = [
    (Edge::Top, Icon::DistributeTopEdge, "Distribute Top"),
    (
        Edge::VCenter,
        Icon::DistributeVerticalCenter,
        "Distribute Vertically",
    ),
    (
        Edge::Bottom,
        Icon::DistributeBottomEdge,
        "Distribute Bottom",
    ),
    (Edge::Left, Icon::DistributeLeftEdge, "Distribute Left"),
    (
        Edge::HCenter,
        Icon::DistributeHorizontalCenter,
        "Distribute Horizontally",
    ),
    (Edge::Right, Icon::DistributeRightEdge, "Distribute Right"),
];

/// The Align panel.
#[derive(Default)]
pub struct AlignPanel {
    to: AlignTo,
    eval: EvalCache,
}

impl AlignPanel {
    pub fn from_state(state: Option<&serde_json::Value>) -> Self {
        AlignPanel {
            to: state
                .and_then(|s| s.get("to"))
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default(),
            eval: EvalCache::default(),
        }
    }
}

/// What a click asks for.
enum Op {
    Align(Edge),
    Distribute(Edge),
}

impl Panel for AlignPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        let info = common::active_comp(cx.stage, &session);
        let selected: Vec<PrimPath> = info.as_ref().map_or(Vec::new(), |i| {
            let order = bae_motion::query::comp_layers(cx.stage, &i.path);
            session
                .lock()
                .selected_layers
                .iter()
                .filter(|l| order.contains(l))
                .cloned()
                .collect()
        });
        // AE: Selection needs two layers; with one, layers align to the comp.
        let to = if selected.len() < 2 {
            AlignTo::Composition
        } else {
            self.to
        };
        let mut op = None;
        // AE 26: the texts and the icons start 6 pt from the panel's edge.
        ui.add_space(3.0);
        dialog::line(ui, 24.0, |ui| {
            dialog::at_x(ui, LEFT);
            ui.label(tr("Align Layers to:"));
            ui.add_space(7.0);
            let current = match to {
                AlignTo::Selection => tr("Selection"),
                AlignTo::Composition => tr("Composition"),
            };
            let resp = combo(ui, current, 106.0);
            let resp = resp.on_hover_text(tr("Align Options"));
            egui::Popup::menu(&resp)
                .id(ui.id().with("align_to"))
                .show(|ui| {
                    ui.add_enabled_ui(selected.len() >= 2, |ui| {
                        if ui
                            .selectable_label(to == AlignTo::Selection, tr("Selection"))
                            .clicked()
                        {
                            self.to = AlignTo::Selection;
                        }
                    });
                    if ui
                        .selectable_label(to == AlignTo::Composition, tr("Composition"))
                        .clicked()
                    {
                        self.to = AlignTo::Composition;
                    }
                });
        });
        ui.add_space(6.0);
        let can_align = !selected.is_empty() && (to == AlignTo::Composition || selected.len() >= 2);
        dialog::enabled_ui(ui, can_align, |ui| {
            dialog::line(ui, 24.0, |ui| {
                dialog::at_x(ui, LEFT - 2.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                for (edge, icon, tip) in ALIGN {
                    if icon_button(ui, icon, tr(tip)).clicked() {
                        op = Some(Op::Align(edge));
                    }
                }
            });
        });
        ui.add_space(4.0);
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(
            r.left() + LEFT..=r.left() + 200.0,
            r.top(),
            Stroke::new(1.0, bae_ui::theme::color::DIVIDER),
        );
        ui.add_space(8.0);
        dialog::line(ui, 18.0, |ui| {
            dialog::at_x(ui, LEFT);
            ui.label(tr("Distribute Layers:"));
        });
        ui.add_space(2.0);
        dialog::enabled_ui(ui, selected.len() >= 3, |ui| {
            dialog::line(ui, 24.0, |ui| {
                dialog::at_x(ui, LEFT - 2.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                for (edge, icon, tip) in DISTRIBUTE {
                    if icon_button(ui, icon, tr(tip)).clicked() {
                        op = Some(Op::Distribute(edge));
                    }
                }
            });
        });
        if let (Some(op), Some(info)) = (op, info) {
            let time = session.lock().time(&info.path);
            let Ok(comp) = self
                .eval
                .get(cx.stage)
                .evaluate_comp(cx.stage, &info.path, time)
            else {
                return;
            };
            let comp_size = (f64::from(info.width), f64::from(info.height));
            let edits = move_edits(cx.stage, &comp, &selected, time, |bounds| match op {
                Op::Align(edge) => align_offsets(
                    bounds,
                    edge,
                    (to == AlignTo::Composition).then_some(comp_size),
                ),
                Op::Distribute(edge) => distribute_offsets(bounds, edge),
            });
            if !edits.is_empty() {
                cx.invoke_with("attr.set_many", json!({ "edits": edits }));
            }
        }
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(json!({ "to": self.to }))
    }
}

/// The value edits moving `layers` (2D, unlocked, with bounds) by the offsets
/// `offsets` computes from their bounds, as one `attr.set_many`.
fn move_edits(
    stage: &bae_model::Stage,
    comp: &EvaluatedComp,
    layers: &[PrimPath],
    time: bae_model::Time,
    offsets: impl FnOnce(&[Bounds]) -> Vec<DVec2>,
) -> Vec<serde_json::Value> {
    let outer = Affine::new(DMat4::IDENTITY);
    let mut paths = Vec::new();
    let mut bounds = Vec::new();
    for l in comp.layers.iter().filter(|l| layers.contains(&l.path)) {
        // AE cannot align 3D layers; locked layers do not move.
        if l.switches.three_d || bae_motion::query::is_locked(stage, &l.path) {
            continue;
        }
        let Some((min, max)) = layer_bounds(l) else {
            continue;
        };
        let xf = outer.then(&l.world_matrix);
        let corners =
            [min, DVec2::new(max.x, min.y), max, DVec2::new(min.x, max.y)].map(|p| xf.apply(p));
        let lo = corners
            .iter()
            .fold(DVec2::splat(f64::INFINITY), |a, p| a.min(*p));
        let hi = corners
            .iter()
            .fold(DVec2::splat(f64::NEG_INFINITY), |a, p| a.max(*p));
        paths.push(l.path.clone());
        bounds.push(Bounds { min: lo, max: hi });
    }
    let mut edits = Vec::new();
    for (path, d) in paths.iter().zip(offsets(&bounds)) {
        if d.length_squared() < 1e-12 {
            continue;
        }
        let mut drag = TransformDrag::new(
            stage,
            comp,
            std::slice::from_ref(path),
            Kind::Move { start: DVec2::ZERO },
        );
        drag.update(d, false, None);
        edits.extend(drag.commit(stage, time));
    }
    edits
}

/// Where the panel's texts, icons and line start.
const LEFT: f32 = 6.0;

/// A dark menu field (AE's dropdown).
fn combo(ui: &mut Ui, current: &str, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
    use bae_ui::a11y::Accessible as _;
    let resp = resp.labeled_value(egui::WidgetType::ComboBox, tr("Align Layers to:"), current);
    let p = ui.painter();
    let ink = bae_ui::widgets::field_frame(p, rect, resp.hovered(), ui.is_enabled());
    p.text(
        pos2(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        current,
        bae_ui::theme::body(),
        ink,
    );
    icons::paint(
        p,
        Rect::from_center_size(pos2(rect.right() - 12.0, rect.center().y), vec2(14.0, 14.0)),
        Icon::ChevronDown,
        ink,
    );
    resp
}

/// One of the panel's icon buttons with its AE tooltip.
fn icon_button(ui: &mut Ui, icon: Icon, tip: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 24.0), Sense::click());
    use bae_ui::a11y::Accessible as _;
    let resp = resp
        .labeled(egui::WidgetType::Button, tip)
        .on_hover_text(tip);
    let p = bae_ui::widgets::unfaded(ui);
    if enabled && resp.hovered() {
        p.rect_filled(rect, 3.0, bae_ui::theme::color::HOVER);
    }
    let c = if enabled {
        bae_ui::theme::color::ICON
    } else {
        bae_ui::widgets::DISABLED_INK
    };
    icons::paint(
        &p,
        Rect::from_center_size(rect.center(), vec2(18.0, 18.0)),
        icon,
        c,
    );
    resp
}
