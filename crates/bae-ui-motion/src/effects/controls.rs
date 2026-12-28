//! Effect Controls (F3) of a layer: what the panel the workspaces share
//! ([`bae_ui_panels::effect_controls`]) asks the motion workspace. Edits run the same commands as
//! the timeline (`attr.set_at`, `attr.set_animated`; one undo step per drag).

use std::sync::Arc;

use bae_model::{EffectDef, PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_render::probe::Histogram;
use bae_ui::{PanelContext, tr};
pub(crate) use bae_ui_panels::effect_controls::ControlsState;
use bae_ui_panels::effect_controls::{
    At, Controls, ControlsSide, GREYED_TEXT, GUTTER, Look, OwnRow, Part, ROW_H, STEP, Shown,
    ae_row, value_x,
};
#[cfg(test)]
pub(crate) use bae_ui_panels::effect_controls::{
    GroupEdit, group_edit, row_param, short_of_memory, stored_edit, stored_shown,
};
use bae_ui_panels::effects::EffectDrag;
use egui::{Color32, Modifiers, Rect, Response, Ui, vec2};

use crate::common::{self, Edit, EvalCache, goto};
use crate::session::SharedSession;

/// What a panel of effect controls asks about layers.
pub(crate) struct LayerControls<'a> {
    pub session: &'a SharedSession,
    pub eval: &'a mut EvalCache,
}

/// Draws the effects of `layer` at comp time `now`. `false`: it has none.
pub(crate) fn show(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    eval: &mut EvalCache,
    state: &mut ControlsState,
    layer: &PrimPath,
    now: Time,
) -> bool {
    let registries = super::registries(cx.resources);
    let effects = bae_motion::effect::effects_of(cx.stage, layer);
    let all = effects
        .into_iter()
        .map(|effect| Controls::effect(cx.stage, effect, registries.as_ref()))
        .collect();
    let shown = Shown {
        owner: layer.clone(),
        now,
        parts: vec![Part { title: None, all }],
    };
    let mut side = LayerControls { session, eval };
    bae_ui_panels::effect_controls::show(ui, cx, &mut side, state, &shown)
}

impl ControlsSide for LayerControls<'_> {
    fn value(&mut self, stage: &Stage, prim: &PrimPath, attr: &str, now: Time) -> Option<Value> {
        common::current_value(self.eval.get(stage), stage, prim, attr, now)
    }

    fn preview(&self, prim: &PrimPath, attr: &str) -> Option<Value> {
        self.session.lock().preview_value(prim, attr).cloned()
    }

    fn edit(
        &mut self,
        cx: &mut PanelContext<'_>,
        prim: &PrimPath,
        attr: &str,
        now: Time,
        edit: Edit,
    ) {
        common::apply_edit(cx, self.session, prim, attr, now, edit);
    }

    fn let_go(&mut self) {
        self.session.lock().scrub = None;
    }

    fn is_selected(&self, of: &Controls) -> bool {
        self.session.lock().selected_effects.contains(&of.prim)
    }

    fn click(&mut self, cx: &mut PanelContext<'_>, of: &Controls, modifiers: Modifiers) {
        let mut session = self.session.lock();
        session.click_effect(cx.stage, &of.prim, modifiers);
    }

    fn dragged(&self, stage: &Stage, effect: &PrimPath) -> EffectDrag {
        super::dragged(stage, self.session, effect)
    }

    fn name(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        at: At<'_>,
        rect: Rect,
        (text, ink): (&str, Color32),
        response: &Response,
    ) {
        // AE: double-clicking a property name reveals it in the Timeline.
        if bae_ui::clicks::double_clicked(response) {
            crate::essential_graphics::reveal(cx, self.session, at.prim, at.attr);
        }
        response.context_menu(|ui| {
            crate::timeline::menus::property_menu(
                ui,
                cx,
                self.session,
                at.prim,
                at.attr,
                at.now,
                crate::timeline::menus::MenuPlace::EffectControls,
            );
        });
        // A stronger sublayer decides the value: a marker at the end of
        // the name column.
        crate::origin::name_with_marker(ui, rect, text, ink, cx, at.prim, at.attr);
    }

    fn no_name(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, at: At<'_>, rect: Rect) {
        crate::presence::property_row(ui, cx, at.prim, at.attr, rect);
        let marks = crate::origin::Marks::of(cx, at.prim, at.attr);
        if !marks.is_empty() {
            let (r, _) = ui.allocate_exact_size(rect.size(), egui::Sense::hover());
            marks.paint_at_end(ui, r, at.prim, at.attr);
        }
    }

    fn row(&mut self, _: &mut Ui, cx: &mut PanelContext<'_>, at: At<'_>, row: &Response, _: Rect) {
        // An expression pick whip dragged from the Timeline.
        if let Some(whip) = row.dnd_release_payload::<crate::expr::Whip>() {
            let eval = self.eval.get(cx.stage);
            crate::expr::link(cx, eval, &whip, at.prim, Some(at.attr), at.now);
        }
    }

    fn header(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, of: &Controls, _: Rect) {
        if of.match_name == bae_motion::camera_track::MATCH_NAME {
            crate::tracker::camera::update(ui, cx, &of.prim);
        }
    }

    fn above(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, of: &Controls) {
        if of.match_name == bae_model::effect::stabilizer::MATCH_NAME {
            crate::tracker::stabilizer::controls(ui, cx, &of.prim);
        }
    }

    fn own_row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        row: OwnRow<'_>,
        look: &Look,
    ) -> bool {
        use bae_effects::effects::liquify;
        match row.def.match_name.as_str() {
            bae_motion::camera_track::MATCH_NAME => camera_rows(ui, cx, row, look),
            liquify::MATCH_NAME if row.param.id == liquify::TOOL => {
                self.liquify_tools(ui, cx, &row.of.prim);
                true
            }
            _ => false,
        }
    }

    fn own_value(
        &mut self,
        ui: &mut Ui,
        _: &mut PanelContext<'_>,
        row: OwnRow<'_>,
        value: Option<&Value>,
    ) -> Option<Edit> {
        let (name, id) = (&row.def.match_name, row.param.id);
        super::exr::control(ui, self.session, &row.of.prim, name, id, value, row.now)
    }

    fn is_off(&self, stage: &Stage, of: &PrimPath, def: &EffectDef, param: u32) -> bool {
        def.match_name == bae_motion::camera_track::MATCH_NAME
            && param == 414
            && bae_motion::camera_track::Settings::read(stage, of).shot != 4
    }

    fn histogram(
        &mut self,
        ui: &Ui,
        stage: &Stage,
        effect: &PrimPath,
        newest: Option<Time>,
    ) -> Option<Arc<Histogram>> {
        let frame = ui.ctx().cumulative_frame_nr();
        let mut s = self.session.lock();
        s.histogram_wanted = Some((effect.clone(), frame));
        if let Some(now) = newest {
            // (One asked for before can still come.)
            let of = (effect.clone(), now, stage.revision());
            if s.histogram_stamp.as_ref() != Some(&of) {
                return None;
            }
        }
        s.histogram.clone().filter(|h| h.effect == *effect)
    }

    fn forget_histogram(&mut self) {
        let mut s = self.session.lock();
        s.histogram = None;
        s.histogram_stamp = None;
    }

    fn is_placing(&self, effect: &PrimPath, id: u32) -> Option<bool> {
        let session = self.session.lock();
        let pick = session.point_pick.as_ref();
        Some(pick.is_some_and(|(e, i)| e == effect && *i == id))
    }

    fn place(&mut self, effect: &PrimPath, id: u32, on: bool) {
        self.session.lock().point_pick = on.then(|| (effect.clone(), id));
    }

    fn layers(&self, stage: &Stage, effect: &PrimPath) -> Vec<(PrimPath, String)> {
        super::layer_choices(stage, effect)
    }

    fn inform(&mut self, info: bae_aex::effect::drawn::Info) {
        super::inform(self.session, info);
    }

    fn click_empty(&mut self) {
        self.session.lock().select_effects(Vec::new());
    }

    fn saves_preset(&self, stage: &Stage) -> Option<(&'static str, bool)> {
        let can = crate::presets::save::can_save(stage, self.session);
        Some((crate::actions::ids::SAVE_PRESET, can))
    }

    fn put_preset(
        &mut self,
        cx: &mut PanelContext<'_>,
        effect: &PrimPath,
        _: Time,
        preset: &crate::presets::PresetSource,
    ) {
        crate::presets::apply_onto(cx, effect, preset);
    }

    fn lut(
        &mut self,
        cx: &mut PanelContext<'_>,
        effect: &PrimPath,
        slot: bae_effects::LumetriLut,
        choice: Option<i64>,
    ) {
        match choice {
            Some(choice) => super::lut::commit(cx, effect, slot, choice, None),
            None => cx.invoke_with(
                super::lut::BROWSE,
                serde_json::json!({"path": effect, "menu": slot.parameters()[0]}),
            ),
        }
    }

    fn is_playing(&self) -> bool {
        self.session.lock().is_playing()
    }

    fn sample_rate(&self) -> u32 {
        let session = self.session.lock();
        session
            .output
            .as_ref()
            .map_or(48_000, |output| output.sample_rate())
    }
}

impl LayerControls<'_> {
    /// Liquify's tools: a click opens the layer with it.
    fn liquify_tools(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, effect: &PrimPath) {
        let selected = self.session.lock().liquify_tool;
        let labels = if super::chinese() {
            &[
                "变形",
                "湍流",
                "顺时针旋转",
                "逆时针旋转",
                "褶皱",
                "膨胀",
                "移动像素",
                "反射",
                "仿制",
                "重建",
            ]
        } else {
            bae_effects::effects::liquify::TOOLS
        };
        ui.horizontal_wrapped(|ui| {
            for (index, name) in labels.iter().enumerate() {
                if ui.selectable_label(index == selected, *name).clicked()
                    && let Some(layer) = super::layer_of(effect)
                {
                    let mut s = self.session.lock();
                    crate::tools::shared(cx.resources)
                        .lock()
                        .set(crate::tools::Tool::Selection);
                    s.liquify_tool = index;
                    s.layer_panel = Some(layer);
                    s.open_liquify = Some(effect.clone());
                    cx.open_panel("layer");
                }
            }
        });
    }
}

/// The rows of the 3D Camera Tracker's analysis: what it does, and AE's
/// Analyze, Cancel and Create Camera buttons.
fn camera_rows(ui: &mut Ui, cx: &mut PanelContext<'_>, of: OwnRow<'_>, look: &Look) -> bool {
    use crate::tracker::camera::{ANALYZE, CANCEL, CREATE_CAMERA, RESULT, press, rows};
    let (effect, param) = (&of.of.prim, of.param.id);
    if !matches!(param, ANALYZE | CANCEL | CREATE_CAMERA | RESULT) {
        return false;
    }
    for row in rows(cx, effect, param) {
        ae_row(ui, look, |ui, left| {
            goto(ui, left + 27.0 + STEP * of.depth.saturating_sub(1) as f32);
            let end = left + value_x(ui, look) - 4.0;
            let Some((caption, enabled)) = row.button else {
                ui.label(row.text);
                return;
            };
            let size = vec2((end - ui.cursor().left()).max(0.0), ROW_H);
            let text = egui::RichText::new(&row.text).color(GREYED_TEXT);
            let label = egui::Label::new(text).truncate().halign(egui::Align::Min);
            ui.allocate_ui(size, |ui| ui.add(label));
            goto(ui, left + value_x(ui, look));
            let width = (ui.max_rect().right() - GUTTER - 5.0 - ui.cursor().left()).max(60.0);
            let button = egui::Button::new(tr(caption))
                .min_size(vec2(width, ROW_H - 2.0))
                .fill(Color32::from_gray(if enabled { 88 } else { 50 }))
                .corner_radius(ROW_H / 2.0);
            if ui.add_enabled(enabled, button).clicked() {
                press(ui.ctx(), cx, effect, param, of.now);
            }
        });
    }
    true
}
