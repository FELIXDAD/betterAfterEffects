//! Layer panel (AE's Layer viewer): one layer on its own, in its own space.
//! Double-clicking a layer's bar in the Timeline opens it (a pre-comp layer
//! opens its composition instead); Window ▸ Layer opens the selected layer.
//! The View popup chooses what the panel shows and edits: nothing, the masks,
//! or one effect. With Render on, the picture includes the effects up to the
//! chosen one; paint is drawn on the Paint effect. The time ruler under the
//! picture is the layer's: its in and out points (drag an end to trim the
//! layer; the { and } buttons set them to the current time) and the current
//! time, with AE's In, Out and Duration readouts. The picture zooms and pans
//! like the Composition viewer: the bar's magnification popup, the mouse
//! wheel or a pinch around the pointer, trackpad scrolling, the Hand tool,
//! Space-drag or a middle drag, and Zoom tool clicks.
//!
//! The Brush, Clone Stamp and Eraser paint here: a drag becomes one stroke on
//! the layer's Paint effect (`paint.add_stroke`, one undo step) with the Paint
//! and Brushes panels' settings; Alt/Option-click sets the Clone Stamp source.

mod liquify;
pub(crate) mod roto;

use bae_anim::EvaluatedComp;
use bae_anim::glam::{DMat4, DVec2};
use bae_model::{PrimPath, Time, Value};
use bae_motion::query::{self, CompInfo};
use bae_ui::Accessible as _;
use bae_ui::theme::{self, color};
use bae_ui::{Panel, PanelContext, TabInfo, tr, widgets};
use egui::{Color32, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::common::{self, EvalCache};
use crate::gpu_preview::GpuPreview;
use crate::render::{self, Affine, View};
use crate::session::SharedSession;

/// What the View popup shows (AE: None, Masks, then each effect).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Show {
    #[default]
    Nothing,
    Masks,
    /// The effect at this index (in the layer's effect order).
    Effect(usize),
}

#[derive(Default)]
pub struct LayerPanel {
    /// AE's viewer lock: the layer a locked panel keeps showing.
    locked: bool,
    pinned: Option<PrimPath>,
    pub(crate) roto: roto::Brush,
    display: crate::source_view_menu::SourceView,
    tracks: crate::tracker::overlay::Overlay,
    eval: EvalCache,
    gpu: Option<GpuPreview>,
    gpu_tried: bool,
    pub(crate) show: Show,
    /// Render: the picture includes the effects up to the shown one.
    pub(crate) render: bool,
    /// The stroke being painted: layer pixels, when it started.
    stroke: Option<(Vec<DVec2>, std::time::Instant)>,
    /// Puppet tools: pins added, selected and dragged here too (AE).
    puppet: crate::viewer::puppet_tool::PuppetState,
    /// Clone Stamp: the source point (Alt/Option-click), effect input pixels.
    clone_point: Option<DVec2>,
    /// The stroke being painted continues the previous one (Shift-drag).
    continuing: bool,
    /// The stroke being painted is Ctrl/Cmd+Shift's temporary Eraser, Last
    /// Stroke Only (AE).
    erasing_last: bool,
    /// The Brush's Alt/Option-click eyedropper: the comp point and the
    /// square's side (1, or 4 with Ctrl/Cmd) waiting for the reading.
    sampling: Option<([f64; 2], u32)>,
    /// Clone Stamp Alt/Option+Shift-drag moving the source: where it started
    /// (layer pixels) and the offset then.
    source_drag: Option<(DVec2, DVec2)>,
    /// Ctrl/Cmd-drag sizing the brush: where it started (screen) and whether
    /// it still sets the diameter (else the hardness, once Ctrl is let go).
    sizing: Option<(egui::Pos2, bool)>,
    /// The picture drawn this frame: its texture and screen rect (the Clone
    /// Source Overlay draws it again).
    picture_drawn: Option<(egui::TextureId, Rect)>,
    /// Liquify: the mesh being brushed, the pointer's last position (layer
    /// pixels).
    liquify: liquify::Editor,
    /// An end of the layer being dragged on the ruler: the in point (`true`)
    /// or the out point, and where it would go.
    trim: Option<(bool, Time)>,
    /// Rulers, guides and their drags (Choose Grid and Guide Options).
    rulers: crate::viewer::guides::Rulers,
    /// Magnification (1 = 100 %); `None` = Fit up to 100 %.
    pub(crate) zoom: Option<f32>,
    /// Legacy magnification: the part of a wheel notch not yet stepped.
    wheel_rest: f32,
    /// The picture's offset from centred, in points.
    pub(crate) pan: egui::Vec2,
}

/// The newest stroke of `layer`'s Paint effect if it was made with `tool`
/// (`brush`, `clone`, `eraser`).
fn last_stroke(
    stage: &bae_model::Stage,
    layer: &PrimPath,
    tool: &serde_json::Value,
) -> Option<PrimPath> {
    let effect = bae_motion::effect::effects_of(stage, layer)
        .into_iter()
        .find(|e| {
            stage
                .prim(e)
                .and_then(|v| query::static_value(&v, "match_name"))
                .and_then(|m| m.as_str().map(str::to_owned))
                .as_deref()
                == Some(bae_motion::paint::PAINT)
        })?;
    let last = bae_motion::paint::strokes_of(stage, &effect).pop()?;
    let made = stage
        .prim(&last)
        .and_then(|v| query::static_value(&v, "tool"))
        .and_then(|t| t.as_str().map(str::to_owned));
    (made.as_deref() == tool.as_str()).then_some(last)
}

/// Asks the Composition viewer to edit `layer`'s text, all of it selected.
/// `false` when nobody can (the project may only be read, the layer is
/// locked): the status bar says why.
pub(crate) fn edit_text(cx: &mut PanelContext<'_>, layer: &PrimPath) -> bool {
    use bae_ui::read_only::{LAYER_LOCKED, READ_ONLY};
    if bae_ui::ProjectReadOnly::of(cx.resources) {
        cx.notice(tr(READ_ONLY));
        return false;
    }
    if query::is_locked(cx.stage, layer) {
        let name = query::display_name_of(cx.stage, layer);
        cx.notice(tr(LAYER_LOCKED).replace("{name}", &name));
        return false;
    }
    let tools = crate::tools::shared(cx.resources);
    let mut t = tools.lock();
    t.edit_text_request = Some(layer.clone());
    t.edit_text_select_all = true;
    true
}

/// Resolve a timeline or Composition viewer double-click with AE's Composition preferences.
pub(crate) fn open_clicked(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    layer: &PrimPath,
    alt: bool,
    tool: crate::tools::Tool,
    eval: &mut EvalCache,
) {
    // AE: a camera or light has no Layer panel; double-clicking it opens its
    // Camera Settings or Light Settings.
    if camera_or_light(cx.stage, layer) {
        crate::dialogs::layer_settings(cx, session, layer);
        return;
    }
    let prefs = crate::prefs::current(cx.resources);
    let paint =
        tool.is_layer_paint() && prefs.bool("composition.double_click_paint_roto_opens_layer");
    // AE: a text layer is edited in the Composition panel, all its text
    // selected.
    if !paint && query::layer_kind(cx.stage, layer).as_deref() == Some("text") {
        if edit_text(cx, layer) {
            cx.open_panel("composition");
        }
        return;
    }
    if !paint {
        if let Some(source) = query::precomp_source(cx.stage, layer) {
            if (prefs.str("composition.double_click_comp_layer") == "source_comp_panel") != alt {
                let mut s = session.lock();
                if prefs.bool("composition.synchronize_time_all_related_items")
                    && let Some(info) = query::comp_info(cx.stage, &source)
                {
                    let now = s.active_time();
                    let remap = cx
                        .stage
                        .prim(layer)
                        .and_then(|p| query::static_value(&p, "time_remap_enabled"))
                        .and_then(|v| v.as_bool())
                        == Some(true);
                    let time = if remap {
                        eval.get(cx.stage)
                            .evaluate_attribute(cx.stage, layer, "time_remap", now)
                            .ok()
                            .and_then(|v| {
                                v.as_time().or_else(|| v.as_f64().map(Time::from_seconds))
                            })
                    } else {
                        None
                    };
                    s.set_time(
                        &info,
                        time.unwrap_or_else(|| {
                            query::layer_timing(cx.stage, layer).layer_time(now)
                        }),
                    );
                }
                // The Composition Navigator's path runs through the comp it
                // was opened from.
                match query::owning_comp(cx.stage, layer) {
                    Some(parent) => s.open_from(&parent, &source),
                    None => s.open_comp(&source),
                }
                drop(s);
                cx.open_panel("composition");
                cx.open_panel("timeline");
                return;
            }
        } else if (prefs.str("composition.double_click_footage_layer") == "source_footage_panel")
            != alt
            && matches!(
                query::layer_kind(cx.stage, layer).as_deref(),
                Some("footage" | "audio")
            )
            && let Some(asset) = cx
                .stage
                .prim(layer)
                .and_then(|p| p.value("source")?.as_prim_ref().cloned())
        {
            session.lock().footage_view = Some(asset);
            cx.open_panel("footage");
            return;
        }
    }
    session.lock().layer_panel = Some(layer.clone());
    cx.open_panel("layer");
}

fn camera_or_light(stage: &bae_model::Stage, layer: &PrimPath) -> bool {
    matches!(
        query::layer_kind(stage, layer).as_deref(),
        Some("camera" | "light")
    )
}

/// The layer the panel shows: the one opened last (a double-click or Open
/// Layer). AE: "Layer (none)" until then, whatever is selected.
fn shown_layer(session: &SharedSession) -> Option<PrimPath> {
    session.lock().layer_panel.clone()
}

/// `layer` alone in a comp the size of its bounds, at the origin, with its
/// first `effects` effects and no masks, matte or parent; and where its bounds
/// start in layer space.
pub(crate) fn alone(
    comp: &EvaluatedComp,
    layer: &PrimPath,
    effects: usize,
) -> Option<(EvaluatedComp, DVec2)> {
    isolated(comp, layer, effects, false)
}

/// Source analysis and mask editing use local bounds. Effect tools see
/// exactly the canvas their effect reads, even before its first stroke.
pub(crate) fn isolated(
    comp: &EvaluatedComp,
    layer: &PrimPath,
    effects: usize,
    effect_view: bool,
) -> Option<(EvaluatedComp, DVec2)> {
    let mut l = comp.layer(layer)?.clone();
    let placed = effect_view && bae_model::effect::effects_in_comp_space(l.kind.as_str());
    let (min, max) = if placed {
        l.layer_styles = None;
        render::effect_bounds(comp, &l)?
    } else {
        let bounds = render::layer_bounds(&l)?;
        l.world_matrix = DMat4::from_translation((-bounds.0).extend(0.0));
        l.switches.three_d = false;
        l.masks.clear();
        bounds
    };
    let size = (max - min).max(DVec2::ONE);
    l.parent = None;
    l.local_matrix = l.world_matrix;
    l.opacity = 1.0;
    l.visible = true;
    l.active = true;
    l.blend_mode = "normal".into();
    l.track_matte = Default::default();
    l.track_matte_layer = None;
    l.switches.solo = false;
    l.switches.adjustment = false;
    l.switches.motion_blur = false;
    l.effects.truncate(effects);
    let mut out = comp.clone();
    out.width = size.x.ceil() as u32;
    out.height = size.y.ceil() as u32;
    let baked: Vec<_> = l
        .effects
        .iter()
        .filter_map(|e| e.param(bae_vision::FROZEN)?.as_prim_ref())
        .filter_map(|path| comp.layer(path).cloned())
        .map(|mut matte| {
            matte.visible = false;
            matte
        })
        .collect();
    out.layers = vec![l];
    out.layers.extend(baked);
    out.camera = None;
    if out.layers[0].switches.three_d
        && let Some(camera) = comp.camera.and_then(|i| comp.layers.get(i))
    {
        out.camera = Some(out.layers.len());
        out.layers.push(camera.clone());
    }
    out.bg_color = [0.0, 0.0, 0.0, 0.0];
    Some((out, min))
}

impl Panel for LayerPanel {
    fn menu(&mut self, ui: &mut Ui, _: &mut PanelContext<'_>) {
        self.display.menu(ui);
    }

    /// / (AE: Zoom to 100%): the layer at 100%, centred.
    fn tool_scopes(&self, resources: &bae_app::Resources) -> &'static [&'static str] {
        if crate::tools::shared(resources).current().group() == crate::tools::Group::Roto {
            &["paint_tool"]
        } else {
            crate::paint_panels::tool_scopes(resources)
        }
    }

    fn on_action(&mut self, action: &bae_ui::Invocation, cx: &mut PanelContext<'_>) -> bool {
        if action.id == crate::actions::ids::PLAY && self.roto.toggle_play() {
            return true;
        }
        if action.id == crate::paint_panels::ids::STEP
            && crate::tools::shared(cx.resources).current().group() == crate::tools::Group::Roto
        {
            self.roto.stop();
            let session = common::session(cx.resources);
            if let Some(info) = common::active_comp(cx.stage, &session) {
                let mut s = session.lock();
                let sign = action
                    .params
                    .get("frames")
                    .and_then(|f| f.as_i64())
                    .unwrap_or(1)
                    .signum();
                let at = s.time(&info.path) + Time(info.frame_duration().0 * sign);
                s.stop();
                s.set_time(&info, at);
            }
            return true;
        }
        if action.id == crate::viewer::ZOOM_100 {
            self.zoom = Some(1.0);
            self.pan = egui::Vec2::ZERO;
            return true;
        }
        // Object Matte views: Alt/Option+4, 5, 6 and X (AE's CItem shortcuts).
        if action.id == crate::viewer::display::SHOW_CHANNEL {
            let channel = action.params.get("channel").and_then(|v| v.as_str());
            return channel.is_some_and(|c| self.roto.view.shortcut(c));
        }
        if action.id == crate::viewer::display::XRAY {
            self.roto.view.xray = !self.roto.view.xray;
            return true;
        }
        // J / K also stop at the Object Matte span's ends and base frames.
        let next = action.id == crate::actions::ids::NEXT_KEY;
        if (next || action.id == crate::actions::ids::PREV_KEY) && !self.roto.stops.is_empty() {
            let session = common::session(cx.resources);
            if let Some(info) = common::active_comp(cx.stage, &session) {
                let mut s = session.lock();
                crate::actions::jump_to_key_with(cx.stage, &mut s, &info, next, &self.roto.stops);
                return true;
            }
        }
        false
    }

    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        let session = common::session(cx.resources);
        match self.layer(&session) {
            Some(l) if cx.stage.prim(&l).is_some() => {
                common::related_tab(cx, "Layer", &l, &query::display_name_of(cx.stage, &l))
            }
            // AE: "Layer (none)" when empty.
            _ => TabInfo::new(format!("{} {}", tr("Layer"), tr("(none)"))),
        }
        .viewer()
        .locked(self.locked)
    }

    fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        session.lock().sync(cx.stage);
        if !self.locked {
            self.pinned = None;
        } else if self.pinned.is_none() {
            self.pinned = shown_layer(&session);
        }
        let full = ui.available_rect_before_wrap();
        let bar_h = 28.0;
        let ruler_h = 22.0;
        use crate::tools::Group;
        let group = crate::tools::shared(cx.resources).current().group();
        let roto_tool = group == Group::Roto;
        self.roto.stops.clear();
        ui.allocate_rect(full, Sense::hover());
        let info = common::active_comp(cx.stage, &session);
        let layer = self.layer(&session).filter(|l| cx.stage.prim(l).is_some());
        let (Some(info), Some(layer)) = (info, layer) else {
            self.roto.stop();
            self.roto.cancel_stroke();
            // AE 26 offers the empty Composition panel's buttons and tip here.
            crate::viewer::start::show(ui, full, cx, &session);
            return;
        };
        let time = session.lock().time(&info.path);

        let eval = crate::viewer::live_evaluator(&mut self.eval, cx, &session);
        if let Some(g) = &self.gpu
            && !eval
                .image_samples()
                .is_some_and(|s| std::sync::Arc::ptr_eq(s, g.samples()))
        {
            eval.set_image_samples(Some(g.samples().clone()));
        }
        let Ok(comp) = eval.evaluate_comp(cx.stage, &info.path, time) else {
            return;
        };
        let Some(evaluated) = comp.layer(&layer) else {
            return;
        };
        let roto_index = evaluated
            .effects
            .iter()
            .position(|e| e.match_name == bae_vision::ROTO);
        let span_h = if roto_index.is_some() { 44.0 } else { 0.0 };
        let area = Rect::from_min_max(
            full.min,
            pos2(full.right(), full.bottom() - bar_h - ruler_h - span_h),
        );
        let ruler = Rect::from_min_max(
            pos2(full.left(), area.bottom()),
            pos2(full.right(), area.bottom() + ruler_h),
        );
        let bar = Rect::from_min_max(pos2(full.left(), ruler.bottom() + span_h), full.max);
        // Choose Grid and Guide Options: this viewer's own; guides belong to
        // the layer's source item.
        let item = self.layer(&session).and_then(|l| {
            cx.stage
                .prim(&l)
                .and_then(|v| v.value("source").and_then(|v| v.as_prim_ref()).cloned())
        });
        let mut opts =
            crate::viewer::guides::source_view(cx.resources, cx.panel.as_str(), item.as_ref());
        let (rulers, area) = crate::viewer::guides::layout(area, opts.rulers);
        ui.painter()
            .rect_filled(area, 0.0, self.display.background(ui));
        if self
            .roto
            .select_preview(roto_index.map(|i| &evaluated.effects[i].path), roto_tool)
            && let Some(i) = roto_index
        {
            self.show = Show::Effect(i);
        }
        if let Some(effect) = session.lock().open_liquify.take()
            && let Some(index) = evaluated.effects.iter().position(|e| e.path == effect)
        {
            self.show = Show::Effect(index);
            self.render = true;
        }
        let effects = match (self.show, self.render) {
            (Show::Effect(i), true) => i + 1,
            _ => 0,
        };
        let effect_view = matches!(self.show, Show::Effect(_))
            || matches!(
                group,
                Group::Brush | Group::CloneStamp | Group::Eraser | Group::Roto | Group::Puppet
            );
        if let Some((mut one, min)) = isolated(&comp, &layer, effects, effect_view) {
            if let (Show::Effect(index), true) = (self.show, self.render)
                && let Some(e) = one.layers[0].effects.get_mut(index)
            {
                liquify::Editor::preview_overlay(e);
            }
            // Object Matte shown: the panel's matte view (Alpha shows the
            // alpha channel).
            let matte_shown = matches!((self.show, self.render), (Show::Effect(i), true) if Some(i) == roto_index);
            if matte_shown
                && let Some(e) = roto_index.and_then(|i| one.layers[0].effects.get_mut(i))
            {
                self.roto.view.apply(e);
            }
            if let Some(g) = self.gpu.as_mut() {
                g.display.channel = if matte_shown && self.roto.view.mode == roto::MatteMode::Alpha
                {
                    4
                } else {
                    0
                };
            }
            let source = cx
                .stage
                .prim(&evaluated.path)
                .and_then(|l| l.value("source").and_then(|v| v.as_prim_ref()).cloned());
            let aspect = self.display.aspect(cx.stage, source.as_ref());
            let size = vec2(one.width as f32 * aspect, one.height as f32);
            let panning = self.navigate(ui, cx, area, size);
            let (mut view, _) = self.view(area, size, ui.ctx().pixels_per_point());
            view.aspect = aspect;
            if !panning && roto_tool {
                let tool = crate::tools::shared(cx.resources);
                self.roto
                    .paint(ui, cx, area, &view, min, evaluated, tool.current());
            } else {
                self.roto.cancel_stroke();
            }
            self.picture(ui, cx, area, &one, min, evaluated, &view, panning);
            let frame = render::comp_rect(&view, one.width, one.height);
            let clip = ui.painter_at(area);
            crate::viewer::guides::paint_overlays(
                cx.resources,
                &clip,
                &clip,
                frame,
                view.scale,
                &opts,
            );
            let selection =
                crate::tools::shared(cx.resources).current() == crate::tools::Tool::Selection;
            let guide_busy = crate::viewer::guides::frame(
                &mut self.rulers,
                ui,
                cx,
                item.as_ref(),
                &view,
                area,
                rulers,
                &opts,
                selection && !roto_tool && !panning,
            );
            self.roto.cursor(ui, area, &view, min);
            // Space pans whatever the tool (AE); a paint tool paints, a
            // Puppet tool places pins, otherwise a shown Liquify effect brushes.
            if !roto_tool
                && !panning
                && !guide_busy
                && !self.paint(ui, cx, area, &view, min, evaluated)
                && !self.puppet(ui, cx, &session, area, &view, &comp, &layer, time)
                && let Show::Effect(index) = self.show
                && let Some(fx) = evaluated.effects.get(index)
                && fx.match_name == bae_effects::effects::liquify::MATCH_NAME
            {
                self.liquify.show(
                    ui, cx, &session, area, &view, min, &comp, evaluated, fx, time,
                );
            }
        }
        self.liquify.update(ui, cx, &session);
        if let Some(i) = roto_index {
            self.roto.span(
                ui,
                cx,
                &session,
                Rect::from_min_max(ruler.left_bottom(), bar.right_top()),
                evaluated,
                &evaluated.effects[i],
                &info,
                time,
                self.gpu
                    .as_ref()
                    .is_none_or(|g| !g.preparing && !g.waiting_for_samples()),
            );
        } else {
            self.roto.stop();
        }
        let in_out = (evaluated.timing.in_point, evaluated.timing.out_point);
        if let Some(edit) = self.time_ruler(ui, &session, &info, ruler, time, in_out) {
            trim(cx, &layer, edit);
        }
        let names: Vec<String> = evaluated
            .effects
            .iter()
            .map(|e| query::display_name_of(cx.stage, &e.path))
            .collect();
        let before = opts;
        if let Some(edit) = self.bar(ui, bar, &info, time, &names, in_out, &mut opts) {
            trim(cx, &layer, edit);
        }
        if opts != before {
            crate::viewer::guides::set_source_view(cx.resources, cx.panel.as_str(), opts);
        }
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(serde_json::json!({ "render": self.render, "display": self.display }))
    }
}

impl LayerPanel {
    /// The layer shown: the one the panel is locked to, else the one opened
    /// last.
    fn layer(&self, session: &SharedSession) -> Option<PrimPath> {
        self.pinned
            .clone()
            .filter(|_| self.locked)
            .or_else(|| shown_layer(session))
    }

    pub fn new(state: Option<&serde_json::Value>) -> Self {
        LayerPanel {
            display: state
                .and_then(|v| serde_json::from_value(v["display"].clone()).ok())
                .unwrap_or_default(),
            render: state
                .and_then(|s| s.get("render"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            ..LayerPanel::default()
        }
    }

    /// The picture's view of a `size` layer in `area`, and the magnification
    /// (AE: Fit up to 100 % until zoomed).
    fn view(&self, area: Rect, size: egui::Vec2, ppp: f32) -> (View, f32) {
        let fit = ((area.width() - 24.0) / size.x)
            .min((area.height() - 24.0) / size.y)
            .max(0.01)
            .min(1.0 / ppp);
        let scale = self.zoom.map_or(fit, |m| m / ppp);
        let view = View {
            origin: area.center() - size * scale / 2.0 + self.pan,
            aspect: 1.0,
            scale,
            point: 6.0,
            camera: None,
        };
        (view, scale * ppp)
    }

    /// Zoom by `factor` keeping the layer point under `around` in place.
    fn zoom_by(&mut self, factor: f32, around: egui::Pos2, area: Rect, size: egui::Vec2, ppp: f32) {
        let (view, mag) = self.view(area, size, ppp);
        let at = view.to_comp(around);
        self.zoom = Some((mag * factor).clamp(0.02, 32.0));
        let (moved, _) = self.view(area, size, ppp);
        self.pan += around - moved.to_screen(at);
    }

    /// Return true while a pinch or Space takes the pointer away from the tool.
    fn navigate(&mut self, ui: &Ui, cx: &PanelContext<'_>, area: Rect, size: egui::Vec2) -> bool {
        let ppp = ui.ctx().pixels_per_point();
        let resp = ui.interact(
            area,
            ui.id().with("layer_navigate"),
            Sense::click_and_drag(),
        );
        if let Some(touch) = crate::viewer::touch_pinch(&resp) {
            if touch.zoom_delta != 1.0 {
                self.zoom_by(touch.zoom_delta, touch.center_pos, area, size, ppp);
            }
            return true;
        }
        // The viewer's wheel rules (#571): one shared reading.
        if let Some(pointer) = crate::viewer::wheel_pos(ui, &resp, area) {
            let m = crate::viewer::Magnification::of(cx.resources);
            let w = crate::viewer::wheel(ui, m);
            let around = if m.follows_pointer(w.alt) {
                pointer
            } else {
                area.center()
            };
            if cfg!(target_os = "macos") && crate::viewer::smart_zoom(ui.ctx()) {
                if self.zoom.is_some() {
                    self.zoom = None;
                    self.pan = egui::Vec2::ZERO;
                } else {
                    let (_, mag) = self.view(area, size, ppp);
                    self.zoom_by((1.0 / mag).max(2.0), pointer, area, size, ppp);
                }
            } else if w.pinch != 1.0 {
                self.zoom_by(w.pinch, pointer, area, size, ppp);
            } else if w.notches != 0.0 {
                let (_, mag) = self.view(area, size, ppp);
                let to = m.wheel_zoom(mag, w.notches, w.rate, &mut self.wheel_rest);
                if to != mag {
                    self.zoom_by(to / mag, around, area, size, ppp);
                }
            }
            self.pan += w.pan;
        }
        let tool = crate::tools::shared(cx.resources).lock().current();
        let space = ui.input(|i| i.key_down(egui::Key::Space)) && !ui.ctx().text_edit_focused();
        let hand = tool == crate::tools::Tool::Hand || space;
        let middle = crate::viewer::middle_drag(ui, ui.id().with("layer_middle"), area);
        self.pan += crate::viewer::hand_pan(ui, middle);
        if hand && resp.dragged_by(egui::PointerButton::Primary) {
            self.pan += crate::viewer::hand_pan(ui, resp.drag_delta());
        }
        if tool == crate::tools::Tool::Zoom
            && !space
            && resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let (_, mag) = self.view(area, size, ppp);
            let out = ui.input(|i| i.modifiers.alt);
            // The viewer's steps: powers of two (#570).
            let next = crate::viewer::next_step(mag, !out);
            if let Some(m) = next {
                self.zoom_by(m / mag, p, area, size, ppp);
            }
        }
        space
    }

    /// The layer's picture, fitted in `area`, and the masks in Masks view.
    #[allow(clippy::too_many_arguments)]
    fn picture(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        area: Rect,
        one: &EvaluatedComp,
        min: DVec2,
        layer: &bae_anim::EvaluatedLayer,
        view: &View,
        panning: bool,
    ) {
        let frame = render::comp_rect(view, one.width, one.height);
        let painter = ui.painter_at(area);
        if self.display.grid {
            crate::viewer::checkerboard(&painter, frame.intersect(area), cx.resources);
        }
        if self.gpu.is_none() && !self.gpu_tried {
            self.gpu_tried = true;
            self.gpu = GpuPreview::new(cx.resources, ui.ctx());
        }
        let image = self
            .gpu
            .as_mut()
            .and_then(|g| g.frame(cx.resources, cx.stage, one, [1; 2], None, false));
        if self
            .gpu
            .as_ref()
            .is_some_and(GpuPreview::waiting_for_samples)
        {
            ui.ctx().request_repaint();
        }
        self.picture_drawn = None;
        if let Some(img) = image {
            let r = img.rect;
            let at = |x: i32, y: i32| view.to_screen(DVec2::new(f64::from(x), f64::from(y)));
            let rect = Rect::from_min_max(at(r.x0, r.y0), at(r.x1, r.y1));
            painter.image(
                egui::TextureId::User(img.handle),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            self.picture_drawn = Some((egui::TextureId::User(img.handle), rect));
        } else {
            let mut shapes = Vec::new();
            let to_screen = |p: DVec2| view.to_screen(p);
            render::paint_comp(
                one,
                &painter,
                &to_screen,
                Affine::new(DMat4::IDENTITY),
                1.0,
                f64::from(view.scale),
                &mut shapes,
            );
            painter.extend(shapes);
        }
        painter.rect_stroke(
            frame,
            0.0,
            Stroke::new(1.0, Color32::from_gray(90)),
            egui::StrokeKind::Outside,
        );
        let tool = crate::tools::shared(cx.resources).lock().current();
        let busy = panning || matches!(tool, crate::tools::Tool::Hand | crate::tools::Tool::Zoom);
        self.tracks.draw(
            ui,
            cx,
            area,
            view,
            min,
            &layer.path,
            busy,
            |painter, lens, source, scale| {
                let to_screen = |v: DVec2| {
                    lens.center()
                        + egui::vec2(
                            (v.x - source.x) as f32 * view.aspect,
                            (v.y - source.y) as f32,
                        ) * scale
                };
                painter.rect_filled(lens, 0., Color32::from_gray(35));
                if let Some(img) = image {
                    let r = img.rect;
                    let rect = Rect::from_min_max(
                        to_screen(DVec2::new(f64::from(r.x0), f64::from(r.y0))),
                        to_screen(DVec2::new(f64::from(r.x1), f64::from(r.y1))),
                    );
                    painter.image(
                        egui::TextureId::User(img.handle),
                        rect,
                        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                        Color32::WHITE,
                    );
                } else {
                    let mut shapes = Vec::new();
                    render::paint_comp(
                        one,
                        painter,
                        &to_screen,
                        Affine::new(DMat4::IDENTITY),
                        1.0,
                        f64::from(scale),
                        &mut shapes,
                    );
                    painter.extend(shapes);
                }
            },
        );
        if self.show == Show::Masks {
            let to_panel = crate::viewer::mask_matrix(one, &one.layers[0], None);
            for m in &layer.masks {
                let stroke = Stroke::new(1.0, crate::viewer::mask_color(cx.stage, &m.path));
                painter.extend(crate::viewer::path_shapes(
                    &m.shape, &to_panel, view, stroke,
                ));
            }
        }
    }

    /// The Puppet tools on the shown layer: its pins in effect space (the
    /// picture's), added, selected and dragged as in the Composition viewer;
    /// `false` when no Puppet tool is active.
    #[allow(clippy::too_many_arguments)]
    fn puppet(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        area: Rect,
        view: &View,
        comp: &EvaluatedComp,
        layer: &PrimPath,
        time: Time,
    ) -> bool {
        let tool = crate::tools::shared(cx.resources).lock().current();
        if crate::viewer::puppet_tool::pin_type(tool).is_none() {
            return false;
        }
        // The layer alone with all its effects (the pins), placed as in the
        // picture.
        let Some((with_pins, _)) = isolated(comp, layer, usize::MAX, true) else {
            return true;
        };
        let resp = ui.interact(area, ui.id().with("puppet"), Sense::click_and_drag());
        let painter = ui.painter_at(area);
        crate::viewer::puppet_tool::frame(
            &mut self.puppet,
            ui,
            &resp,
            cx,
            session,
            &with_pins,
            view,
            tool,
            &painter,
            time,
            std::slice::from_ref(layer),
        );
        true
    }

    /// The paint tools: drag to paint a stroke; Alt/Option-click with the
    /// Clone Stamp sets its source, with the Brush picks its color (AE).
    /// `false` when no paint tool is active.
    fn paint(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        area: Rect,
        view: &View,
        min: DVec2,
        layer: &bae_anim::EvaluatedLayer,
    ) -> bool {
        use crate::tools::Tool;
        let shared = crate::tools::shared(cx.resources);
        let (tool, p) = {
            let t = shared.lock();
            (t.current(), t.options.paint.clone())
        };
        if !matches!(tool, Tool::Brush | Tool::CloneStamp | Tool::Eraser) {
            self.stroke = None;
            return false;
        }
        let resp = ui.interact(area, ui.id().with("paint"), Sense::click_and_drag());
        let to_layer = |pos: egui::Pos2| view.to_comp(pos) + min;
        let to_screen = |q: DVec2| view.to_screen(q - min);
        let (alt, command, shift) =
            ui.input(|i| (i.modifiers.alt, i.modifiers.command, i.modifiers.shift));
        if tool == Tool::CloneStamp
            && alt
            && !shift
            && resp.clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            self.clone_point = Some(to_layer(pos));
            return true;
        }
        // AE: Alt/Option makes the Brush an eyedropper for the foreground
        // color (with Ctrl/Cmd, the average of 4 × 4 pixels).
        if tool == Tool::Brush
            && alt
            && resp.clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let p = view.to_comp(pos);
            self.sampling = Some(([p.x, p.y], if command { 4 } else { 1 }));
        }
        if let Some((p, n)) = self.sampling
            && let Some(g) = self.gpu.as_mut()
            && let Some(c) = g.sample(p, n, ui.ctx())
        {
            self.sampling = None;
            let f = |v: u8| f64::from(v) / 255.0;
            shared.lock().options.paint.foreground = [f(c[0]), f(c[1]), f(c[2])];
        }
        if tool == Tool::Brush && alt {
            if let Some(pos) = resp.hover_pos() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                ui.painter_at(area).circle_stroke(
                    pos,
                    4.0,
                    Stroke::new(1.0, Color32::from_gray(220)),
                );
            }
            return true;
        }
        if resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
        {
            if tool == Tool::CloneStamp && alt && shift {
                // AE: Alt/Option+Shift-drag moves the clone source.
                let offset = match self.clone_point.take() {
                    Some(c) => c - to_layer(pos),
                    None => DVec2::from_array(p.clone_offset),
                };
                self.source_drag = Some((to_layer(pos), offset));
            } else if command && shift {
                // AE: Ctrl/Cmd+Shift-drag erases with Last Stroke Only.
                self.stroke = Some((vec![to_layer(pos)], std::time::Instant::now()));
                self.erasing_last = true;
            } else if command {
                self.sizing = Some((pos, true));
            } else {
                self.stroke = Some((vec![to_layer(pos)], std::time::Instant::now()));
                self.continuing = shift;
            }
        }
        if let Some((start, offset)) = self.source_drag {
            if let Some(pos) = resp.interact_pointer_pos() {
                let o = offset - (to_layer(pos) - start);
                shared.lock().options.paint.clone_offset = [o.x, o.y];
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.source_drag = None;
            }
        }
        // The options as they are now (the source drag above moves it).
        let p = shared.lock().options.paint.clone();
        // Ctrl/Cmd-drag (AE): the brush's diameter; let go of Ctrl and keep
        // dragging for its hardness. Only the settings change.
        if let Some((centre, diameter)) = &mut self.sizing {
            let painter = ui.painter_at(area);
            let scale = f64::from(view.scale).max(1e-6);
            let (d, h) = {
                let mut t = shared.lock();
                let o = &mut t.options.paint;
                if let Some(pos) = resp.interact_pointer_pos() {
                    let dist = f64::from(pos.distance(*centre));
                    if *diameter && command {
                        o.diameter = (2.0 * dist / scale).clamp(1.0, 2500.0);
                    } else {
                        *diameter = false;
                        let r = (o.diameter / 2.0 * scale).max(1.0);
                        o.hardness = (100.0 * dist / r).clamp(0.0, 100.0);
                    }
                }
                (o.diameter, o.hardness)
            };
            let r = (d / 2.0 * scale) as f32;
            painter.circle_stroke(
                *centre,
                r.max(1.0),
                Stroke::new(1.0, Color32::from_gray(220)),
            );
            painter.circle_stroke(
                *centre,
                (r * (h / 100.0) as f32).max(1.0),
                Stroke::new(1.0, Color32::from_gray(140)),
            );
            if !ui.input(|i| i.pointer.primary_down()) {
                self.sizing = None;
            }
            return true;
        }
        if let Some((points, _)) = &mut self.stroke
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let q = to_layer(pos);
            if points.last().is_none_or(|l| l.distance(q) >= 1.0) {
                points.push(q);
            }
        }
        // The brush outline at the pointer, the stroke so far.
        let painter = ui.painter_at(area);
        let radius = (p.diameter / 2.0) as f32 * view.scale;
        // Clone Source Overlay: the source over the layer, lined up with the
        // pointer (AE).
        // Alt/Option+Shift shows it while held (AE).
        if tool == Tool::CloneStamp
            && (p.clone_overlay || alt && shift || self.source_drag.is_some())
            && let (Some((texture, rect)), Some(pos)) = (self.picture_drawn, resp.hover_pos())
        {
            let offset = match self.clone_point {
                Some(c) => c - to_layer(pos),
                None => DVec2::from_array(p.clone_offset),
            };
            let shift = -vec2(offset.x as f32, offset.y as f32) * view.scale;
            let alpha = (p.overlay_opacity / 100.0).clamp(0.0, 1.0) as f32;
            painter.image(
                texture,
                rect.translate(shift),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE.gamma_multiply(alpha),
            );
        }
        if let Some(pos) = resp.hover_pos() {
            painter.circle_stroke(
                pos,
                radius.max(1.0),
                Stroke::new(1.0, Color32::from_gray(200)),
            );
        }
        if let Some(c) = self.clone_point.filter(|_| tool == Tool::CloneStamp) {
            let s = to_screen(c);
            painter.line_segment(
                [s - vec2(6.0, 0.0), s + vec2(6.0, 0.0)],
                Stroke::new(1.0, color::ACCENT),
            );
            painter.line_segment(
                [s - vec2(0.0, 6.0), s + vec2(0.0, 6.0)],
                Stroke::new(1.0, color::ACCENT),
            );
        }
        if let Some((points, _)) = &self.stroke {
            let to = |v: f64| (v.clamp(0.0, 1.0) * 255.0) as u8;
            let c = match tool {
                Tool::Brush if !self.erasing_last => Color32::from_rgb(
                    to(p.foreground[0]),
                    to(p.foreground[1]),
                    to(p.foreground[2]),
                ),
                _ => Color32::from_white_alpha(120),
            };
            let line: Vec<egui::Pos2> = points.iter().map(|q| to_screen(*q)).collect();
            painter.add(egui::Shape::line(
                line,
                Stroke::new((2.0 * radius).max(1.0), c),
            ));
        }
        if !ui.input(|i| i.pointer.primary_down())
            && let Some((points, started)) = self.stroke.take()
        {
            let temporary = std::mem::take(&mut self.erasing_last);
            let (tool, erase) = if temporary {
                (Tool::Eraser, "last_stroke")
            } else {
                (tool, p.erase.as_str())
            };
            let first = points[0];
            let offset = match (tool, self.clone_point) {
                (Tool::CloneStamp, Some(c)) => {
                    let o = c - first;
                    // Aligned: later strokes keep this offset.
                    if p.aligned {
                        self.clone_point = None;
                        shared.lock().options.paint.clone_offset = [o.x, o.y];
                    }
                    o
                }
                _ => DVec2::from_array(p.clone_offset),
            };
            let flicks = |s: f64| Time::from_seconds(s).0;
            let params = serde_json::json!({
                "layer": layer.path,
                "tool": match tool { Tool::CloneStamp => "clone", Tool::Eraser => "eraser", _ => "brush" },
                "points": points.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>(),
                "time": layer.layer_time.0,
                "duration": p.duration,
                "frames": p.frames,
                "draw_time": flicks(started.elapsed().as_secs_f64()),
                "color": [p.foreground[0], p.foreground[1], p.foreground[2], 1.0],
                "diameter": p.diameter,
                "angle": p.angle,
                "hardness": p.hardness,
                "roundness": p.roundness,
                "spacing": p.spacing,
                "opacity": p.opacity,
                "flow": p.flow,
                "channels": p.channels,
                "mode": p.mode,
                "erase": (tool == Tool::Eraser).then_some(erase),
                "clone_source": p.clone_source,
                "clone_offset": [offset.x, offset.y],
                "clone_time_shift": flicks(p.clone_time_shift),
                "clone_lock_time": p.lock_source_time,
                "clone_time": flicks(p.clone_source_time),
            });
            // Shift-drag continues the previous stroke of the same tool.
            match self
                .continuing
                .then(|| last_stroke(cx.stage, &layer.path, &params["tool"]))
                .flatten()
            {
                Some(last) => cx.invoke_with(
                    "paint.extend_stroke",
                    serde_json::json!({ "stroke": last, "points": params["points"] }),
                ),
                None => cx.invoke_with("paint.add_stroke", params),
            }
            self.continuing = false;
            // AE shows the Paint effect once there is paint.
            let paint = layer
                .effects
                .iter()
                .position(|e| e.match_name == "ADBE Paint")
                .unwrap_or(layer.effects.len());
            self.show = Show::Effect(paint);
        }
        true
    }

    /// The bar under the ruler; returns a trim the { or } button asked for.
    #[allow(clippy::too_many_arguments)]
    fn bar(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        info: &CompInfo,
        time: Time,
        effects: &[String],
        (in_point, out_point): (Time, Time),
        opts: &mut crate::viewer::guides::ViewOptions,
    ) -> Option<Trim> {
        ui.painter().rect_filled(bar, 0.0, color::PANEL);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar.shrink2(vec2(6.0, 4.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 6.0;
        // Magnification (as in the Composition viewer).
        let mags = crate::viewer::MAGNIFICATIONS;
        let mut labels: Vec<String> = vec![tr("Fit").to_owned()];
        labels.extend(mags.iter().map(|(_, label)| (*label).to_owned()));
        let items: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut sel = match self.zoom {
            None => 0,
            Some(z) => mags
                .iter()
                .position(|(m, _)| (m - z).abs() < 1e-3)
                .map_or(usize::MAX, |i| i + 1),
        };
        if widgets::dropdown(ui, "layer_mag", &mut sel, &items, 74.0)
            .on_hover_text(tr("Magnification"))
            .changed()
        {
            self.pan = egui::Vec2::ZERO;
            self.zoom = (sel > 0).then(|| mags[sel - 1].0);
        }
        if let Some(z) = self
            .zoom
            .filter(|z| !mags.iter().any(|(m, _)| (m - z).abs() < 1e-3))
        {
            ui.label(
                egui::RichText::new(format!("{:.1}%", z * 100.0))
                    .font(theme::small())
                    .color(color::TEXT),
            );
        }
        // Choose grid and guide options (as in the Composition viewer).
        crate::viewer::guides::options_button(ui, opts, false);
        ui.label(
            egui::RichText::new(tr("View:"))
                .font(theme::small())
                .color(color::TEXT),
        );
        let mut labels = vec![tr("None").to_owned(), tr("Masks").to_owned()];
        labels.extend(effects.iter().cloned());
        let items: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut i = match self.show {
            Show::Nothing => 0,
            Show::Masks => 1,
            Show::Effect(k) => (k + 2).min(items.len() - 1),
        };
        if widgets::dropdown(ui, "layer_view", &mut i, &items, 110.0).changed() {
            self.show = match i {
                0 => Show::Nothing,
                1 => Show::Masks,
                k => Show::Effect(k - 2),
            };
        }
        widgets::checkbox(ui, &mut self.render, tr("Render"));
        ui.label(
            egui::RichText::new(common::timecode(info, time))
                .font(theme::body())
                .color(color::ACCENT),
        );
        // Set In / Out Point to Current Time, each with its time, then the
        // duration (the out point is exclusive; AE shows the last frame).
        let mut out = None;
        let frame = info.frame_duration();
        let last = |out_point: Time, in_point: Time| {
            if out_point > in_point + frame {
                out_point - frame
            } else {
                in_point
            }
        };
        let (shown_in, shown_out) = match self.trim {
            Some((true, t)) => (t, last(out_point, t)),
            Some((false, t)) => (in_point, last(t, in_point)),
            None => (in_point, last(out_point, in_point)),
        };
        let readout = |ui: &mut Ui, text: String| {
            ui.label(
                egui::RichText::new(text)
                    .font(theme::small())
                    .color(color::TEXT),
            );
        };
        for (glyph, tip, edit, shown) in [
            (
                "{",
                "Set In Point to Current Time",
                Trim::In(time),
                shown_in,
            ),
            (
                "}",
                "Set Out Point to Current Time",
                Trim::Out(time + frame),
                shown_out,
            ),
        ] {
            if ui
                .add(egui::Button::new(egui::RichText::new(glyph).font(theme::body())).small())
                .labeled(egui::WidgetType::Button, tr(tip))
                .on_hover_text(tr(tip))
                .clicked()
            {
                out = Some(edit);
            }
            readout(ui, common::timecode(info, shown));
        }
        readout(
            ui,
            format!("Δ {}", common::timecode(info, shown_out + frame - shown_in)),
        );
        out
    }
}

/// A trim the ruler or a button asks for (comp time; the out point exclusive).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Trim {
    In(Time),
    Out(Time),
}

/// Trim the layer (one `layer.trim`, one undo step).
fn trim(cx: &mut PanelContext<'_>, layer: &PrimPath, edit: Trim) {
    let t = query::layer_timing(cx.stage, layer);
    let params = match edit {
        Trim::In(at) if at < t.out_point && at != t.in_point => {
            serde_json::json!({"layers": [layer], "in_point": at})
        }
        Trim::Out(at) if at > t.in_point && at != t.out_point => {
            serde_json::json!({"layers": [layer], "out_point": at})
        }
        _ => return,
    };
    cx.invoke_with("layer.trim", params);
}

/// Pick distance for the ruler's in and out ends.
const END_PICK: f32 = 5.0;

impl LayerPanel {
    /// The layer's time ruler: the comp's duration, the layer's span between
    /// its in and out points, the current time. Clicking or dragging moves the
    /// time; dragging an end of the span trims the layer (on release).
    fn time_ruler(
        &mut self,
        ui: &Ui,
        session: &SharedSession,
        info: &CompInfo,
        rect: Rect,
        time: Time,
        (in_point, out_point): (Time, Time),
    ) -> Option<Trim> {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, color::PANEL);
        let track = rect.shrink2(vec2(10.0, 6.0));
        let total = info.duration.as_seconds().max(1e-6);
        let x = |t: Time| track.left() + (t.as_seconds() / total) as f32 * track.width();
        let frame = info.frame_duration().as_seconds().max(1e-9);
        let time_at = |px: f32| {
            let f = f64::from(((px - track.left()) / track.width()).clamp(0.0, 1.0));
            Time::from_seconds((f * total / frame).round() * frame)
        };
        let (a, b) = match self.trim {
            Some((true, t)) => (t, out_point),
            Some((false, t)) => (in_point, t),
            None => (in_point, out_point),
        };
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        painter.rect_filled(track, 2.0, Color32::from_gray(55));
        painter.rect_filled(
            Rect::from_min_max(pos2(x(a), track.top()), pos2(x(b), track.bottom())),
            2.0,
            Color32::from_gray(110),
        );
        // The ends: brackets the pointer can grab.
        for t in [a, b] {
            painter.line_segment(
                [
                    pos2(x(t), track.top() - 2.0),
                    pos2(x(t), track.bottom() + 2.0),
                ],
                Stroke::new(2.0, Color32::from_gray(170)),
            );
        }
        let cti = x(time);
        painter.line_segment(
            [pos2(cti, rect.top()), pos2(cti, rect.bottom())],
            Stroke::new(1.5, color::ACCENT),
        );
        let resp = ui.interact(rect, ui.id().with("layer_ruler"), Sense::click_and_drag());
        let near = |p: egui::Pos2, t: Time| (p.x - x(t)).abs() <= END_PICK;
        if let Some(p) = resp.hover_pos()
            && (self.trim.is_some() || near(p, in_point) || near(p, out_point))
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        // Where the press began (egui reports the drag a few points later).
        if resp.drag_started()
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
        {
            if near(p, in_point) {
                self.trim = Some((true, in_point));
            } else if near(p, out_point) {
                self.trim = Some((false, out_point));
            }
        }
        if let Some((is_in, _)) = self.trim {
            if let Some(p) = resp.interact_pointer_pos() {
                self.trim = Some((is_in, time_at(p.x)));
            }
            if resp.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                let edit = self
                    .trim
                    .take()
                    .map(|(is_in, t)| if is_in { Trim::In(t) } else { Trim::Out(t) });
                return edit;
            }
            return None;
        }
        if (resp.clicked() || resp.dragged())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let mut s = session.lock();
            s.stop();
            s.set_time(info, time_at(p.x));
        }
        None
    }
}

/// Registers this module's panel (`MotionUiModule::build`).
pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
    crate::vision_bake::register(app);
    crate::register_panel(
        app,
        "layer",
        bae_ui::PanelKind::new("Layer", |spawn| Box::new(LayerPanel::new(spawn.state))),
    );
}

/// Chinese (AE's zh_CN dictionary).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Refine Edge Canvas", "调整边缘画布"),
    ("Object Matte Canvas", "对象遮罩画布"),
    // AE 26 (LayerItemButtonBar/Tooltip/FreezeRotoBrush).
    (
        "Cache and lock Object Matte propagation",
        "缓存和锁定对象遮罩传播",
    ),
    ("Freeze", "冻结"),
    // AE's verb (LayerWindow/WarningBanner/RotoBrushIsFrozen: “请解冻以更新”).
    ("Unfreeze", "解冻"),
    ("Propagation Span", "传播范围"),
    ("Mark foreground first", "请先标记前景"),
    (
        "Object Matte propagation is frozen. Unfreeze to update.",
        "对象遮罩传播已冻结。请解冻以更新。",
    ),
    (
        "Freezing Object Matte. Cancel to edit.",
        "正在冻结对象遮罩。取消冻结后可继续编辑。",
    ),
    (
        "Unfreeze to edit strokes and spans",
        "解冻以编辑笔触和传播范围",
    ),
    ("Edit Propagation Span", "编辑传播范围"),
    ("Remove Span", "移除范围"),
    ("New Base Frame", "新建基准帧"),
    (
        "Draw a foreground stroke to start a new span.",
        "绘制前景笔触以开始新范围。",
    ),
    ("Propagate Backward", "向后传播"),
    ("Propagate Forward", "向前传播"),
    ("Propagate Both Directions", "从基准帧双向传播"),
    ("Stop Propagation", "停止传播"),
    ("Previous Frame (1)", "上一帧 (1)"),
    ("Next Frame (2)", "下一帧 (2)"),
    (
        "Drag either end to resize. Arrows point away from the base frame.",
        "拖动两端可修改传播范围。箭头指示从基准帧向外传播的方向。",
    ),
    // AE 26: ItemButtonBar/ChannelPopup and LayerItemButtonBar/Tooltip.
    ("Alpha Boundary", "Alpha 边界"),
    ("Alpha Overlay", "Alpha 叠加"),
    ("Refine Edge X-ray", "调整边缘 X 射线"),
    ("Toggle Alpha @0", "切换 Alpha @0"),
    ("Toggle Alpha Boundary @0", "切换 Alpha 边界 @0"),
    ("Toggle Alpha Overlay @0", "切换 Alpha 叠加 @0"),
    ("Toggle Refine Edge X-ray @0", "切换调整边缘 X 射线“@0”"),
    ("Alpha Boundary/Overlay Color", "Alpha 边界/叠加颜色"),
    ("Alpha Boundary/Overlay Opacity", "Alpha 边界/叠加不透明度"),
    ("Frozen Matte", "冻结遮罩"),
    ("Set In Point to Current Time", "将入点设置为当前时间"),
    ("Set Out Point to Current Time", "将出点设置为当前时间"),
];
