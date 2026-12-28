//! Effect Controls: what is fixed on the selected clip (Motion, Opacity, Time Remapping, and the
//! three of its sound) and the effects it was given, with the keyframes of each row beside them.
//! The rows are those every workspace has (`bae_ui_panels::effect_controls`); here is what a clip
//! has, and what a change of it does. Where things are was measured
//! (`docs/reference/pr/interaction/effect-controls.md`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_anim::Evaluator;
use bae_edit::Timeline;
use bae_edit::matte::TRACK_MATTE;
use bae_edit::query::{Clip, TrackKind};
use bae_edit::ramp::Ramp;
use bae_model::effect::{ParamFlags, ParamKind};
use bae_model::{EffectDef, EffectParamDef, PrimPath, Stage, Time, TimeRange, Value};
use bae_motion::KeyRef;
use bae_motion::effect::effects_of;
use bae_ui::theme::{self, color as colors};
use bae_ui::{Invocation, Panel, PanelContext, tr};
use bae_ui_panels::effect_controls::{
    At, Controls, ControlsSide, ControlsState, Do, FIXED, Look, OwnRow, Part, Shown, do_it,
};
use bae_ui_panels::effects::{EffectDrag, EffectRegistries, registries};
use bae_ui_panels::key_lanes::{Did, KeyAt, KeyLanes, LaneKey, Span};
use bae_ui_panels::values::{self, Edit, Scrub};
use egui::{Align2, CursorIcon, Modifiers, Rangef, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use serde_json::json;

use crate::actions;
use crate::effects::{Lists, put_effect, put_preset};
use crate::export::{MOVES, TRACK};
use crate::monitor::masks;
use crate::session::{EditSession, SharedEdit, Tool};
use crate::timecode;
use crate::timeline::speeds;
use crate::took::{self, Took};
use crate::windows::{self, State};

/// Above the rows: whose they are, and the ruler. Below them: the time and the bar.
const TOP: f32 = 32.0;
const BELOW: f32 = 26.0;
/// How much of the panel's width is the rows', at first and at least.
const SPLIT: f32 = 0.74;
const LEAST: f32 = 200.0;
/// What is silent, in dB, on a control that has to end somewhere.
const SILENT: f64 = -96.0;

const SCALE: &str = "transform:scale";
const UNIFORM: &str = "transform:uniform_scale";
const BLEND: &str = "blend_mode";
const LEVEL: &str = "audio:level";
/// How fast it goes at the playhead, also where that changes on the way (Time Remapping).
const SPEED: &str = "speed";
/// Of what is fixed: the numbers of its parameters are of all of it together.
const HEIGHT: u32 = 2;
const WIDTH: u32 = 3;
/// The controls of a mask, and three of its parameters.
const MASK: &str = "mask";
const MASK_PATH: u32 = 71;
const MASK_FEATHER: u32 = 72;
const MASK_INVERTED: u32 = 75;

pub(crate) struct ControlsPanel {
    session: SharedEdit,
    lists: Lists,
    state: ControlsState,
    lanes: KeyLanes,
    eval: Evaluator,
    split: f32,
}

impl ControlsPanel {
    pub fn new(session: SharedEdit, lists: Lists) -> Self {
        ControlsPanel {
            session,
            lists,
            state: ControlsState::default(),
            lanes: KeyLanes::default(),
            eval: Evaluator::new(),
            split: SPLIT,
        }
    }
}

/// The clips it shows: the picture and the sound of what is selected. `None`: nothing, or more
/// than one of a kind.
fn shown(session: &EditSession) -> Option<[Option<Clip>; 2]> {
    let t = session.timeline()?;
    let mut out = [None, None];
    for path in &session.selected {
        let (track, clip) = t.clip(path)?;
        let half = match t.tracks[track].info.kind {
            TrackKind::Audio => 1,
            // (What a caption has is in Properties.)
            TrackKind::Caption => continue,
            _ => 0,
        };
        if out[half].replace(clip.clone()).is_some() {
            return None;
        }
    }
    out.iter().any(Option::is_some).then_some(out)
}

fn param(
    id: u32,
    name: &str,
    attr: &str,
    kind: ParamKind,
    default: Option<Value>,
) -> EffectParamDef {
    EffectParamDef {
        id,
        name: name.to_owned(),
        match_name: Some(attr.to_owned()),
        kind,
        default,
        flags: ParamFlags::default(),
    }
}

fn slider((from, to): (f64, f64), precision: u8, display: &str) -> ParamKind {
    ParamKind::Slider {
        valid_min: from,
        valid_max: to,
        slider_min: from.max(-1000.0),
        slider_max: to.min(1000.0),
        precision,
        integer: false,
        display: display.to_owned(),
    }
}

fn fixed(match_name: &str, name: &str, params: Vec<EffectParamDef>) -> Arc<EffectDef> {
    Arc::new(EffectDef {
        match_name: match_name.to_owned(),
        name: name.to_owned(),
        category: FIXED.to_owned(),
        plugin: None,
        params,
        thread_safe: true,
        gpu: false,
    })
}

/// What is not there yet: its row is gray.
fn later(mut param: EffectParamDef) -> EffectParamDef {
    param.flags.disabled = true;
    param.flags.cannot_animate = true;
    param
}

/// What every picture has. `middle` of the sequence and of the source.
fn of_picture(session: &EditSession, middle: [[f64; 2]; 2], uniform: bool) -> Vec<Arc<EffectDef>> {
    let float = |v: f64| Some(Value::Float(v));
    let crop = |id, name: &str, attr: &str| {
        param(
            id,
            name,
            attr,
            slider((0.0, 100.0), 1, "percent"),
            float(0.0),
        )
    };
    let point = |id, name: &str, attr: &str, at: [f64; 2]| {
        param(id, name, attr, ParamKind::Point, Some(Value::Vec2(at)))
    };
    let scale = |id, name: &str| {
        let kind = slider((-100_000.0, 100_000.0), 1, "none");
        param(id, name, SCALE, kind, Some(Value::Vec2([100.0, 100.0])))
    };
    let mut width = scale(WIDTH, "Scale Width");
    width.flags.disabled = uniform;
    let kind = ParamKind::Checkbox;
    let mut checkbox = param(4, "Uniform Scale", UNIFORM, kind, Some(Value::Bool(true)));
    checkbox.flags.cannot_animate = true;
    let motion = vec![
        point(1, "Position", "transform:position", middle[0]),
        scale(HEIGHT, if uniform { "Scale" } else { "Scale Height" }),
        width,
        checkbox,
        param(
            5,
            "Rotation",
            "transform:rotation",
            ParamKind::Angle,
            float(0.0),
        ),
        point(6, "Anchor Point", "transform:anchor_point", middle[1]),
        param(
            7,
            "Anti-flicker Filter",
            "transform:anti_flicker",
            slider((0.0, 1.0), 2, "none"),
            float(0.0),
        ),
        crop(8, "Crop Left", "crop:left"),
        crop(9, "Crop Top", "crop:top"),
        crop(10, "Crop Right", "crop:right"),
        crop(11, "Crop Bottom", "crop:bottom"),
    ];
    let blends = session.habits.blends.iter();
    let options = blends.map(|(_, name)| tr(name).to_owned()).collect();
    let opacity = vec![
        param(
            21,
            "Opacity",
            "transform:opacity",
            slider((0.0, 100.0), 1, "percent"),
            float(100.0),
        ),
        {
            let kind = ParamKind::Popup { options };
            let mut blend = param(22, "Blend Mode", BLEND, kind, Some(Value::Int(1)));
            blend.flags.cannot_animate = true;
            blend
        },
    ];
    let kind = slider(bae_edit::ramp::SPEEDS, 2, "percent");
    let mut speed = param(31, "Speed", SPEED, kind, float(100.0));
    // (Where it changes is made on the line of the clip.)
    speed.flags.cannot_animate = true;
    vec![
        fixed("motion", "Motion", motion),
        fixed("opacity", "Opacity", opacity),
        fixed("time", "Time Remapping", vec![speed]),
    ]
}

/// What every sound has.
fn of_sound() -> Vec<Arc<EffectDef>> {
    let db = || slider((SILENT, 15.0), 1, "none");
    let pan = slider((-100.0, 100.0), 1, "none");
    let float = |v: f64| Some(Value::Float(v));
    vec![
        fixed(
            "volume",
            "Volume",
            vec![param(41, "Level", LEVEL, db(), float(0.0))],
        ),
        fixed(
            "channels",
            "Channel Volume",
            vec![
                later(param(51, "Left", "audio:left", db(), float(0.0))),
                later(param(52, "Right", "audio:right", db(), float(0.0))),
            ],
        ),
        fixed(
            "panner",
            "Panner",
            vec![param(61, "Balance", "audio:pan", pan, float(0.0))],
        ),
    ]
}

/// The attributes of a clip that a group of its controls has: `motion`, `opacity`, `time`,
/// `volume`, `channel_volume` and `panner`.
pub(crate) fn attrs_of(session: &EditSession, group: &str) -> Vec<String> {
    let group = match group {
        "time" => {
            return ["time:remap_enabled", "time:remap"]
                .map(str::to_owned)
                .into();
        }
        "channel_volume" => "channels",
        group => group,
    };
    let all = of_picture(session, [[0.0; 2]; 2], true);
    let all = all.into_iter().chain(of_sound());
    let own = all.filter(|def| def.match_name == group);
    let own = own
        .flat_map(|def| def.params.clone())
        .filter_map(|p| p.match_name);
    let own: std::collections::BTreeSet<String> = own.collect();
    own.into_iter().collect()
}

/// The clip `prim` is, or is of.
fn clip_of<'t>(t: &'t Timeline, prim: &PrimPath) -> Option<&'t Clip> {
    let above = std::iter::successors(Some(prim.clone()), PrimPath::parent);
    above.take(4).find_map(|p| t.clip(&p)).map(|(_, clip)| clip)
}

/// What the rows ask.
struct Side<'a> {
    session: &'a mut EditSession,
    timeline: Arc<Timeline>,
    eval: &'a mut Evaluator,
    lanes: &'a mut KeyLanes,
    span: Span,
    beside: f32,
}

impl Side<'_> {
    fn is_clip(&self, prim: &PrimPath) -> bool {
        self.timeline.clip(prim).is_some()
    }

    /// How loud a clip is is heard as soon as it is said here, before the project has it.
    fn is_heard(&mut self, prim: &PrimPath, attr: &str, value: &Value) -> bool {
        let knob = match attr {
            LEVEL => bae_media::mix::Knob::Level,
            "audio:pan" => bae_media::mix::Knob::Balance,
            _ => return false,
        };
        let (true, Some(value)) = (self.is_clip(prim), value.as_f64()) else {
            return false;
        };
        let of = prim.clone();
        let held = bae_media::mix::Held { of, knob, value };
        self.session.transport.hold(held);
        true
    }

    fn laid(&self, prim: &PrimPath) -> Option<bae_edit::Place> {
        clip_of(&self.timeline, prim).map(|c| c.place)
    }

    /// `attr` as the project has it. `own`: in the clip's own time.
    fn stored(&mut self, stage: &Stage, prim: &PrimPath, attr: &str, own: Time) -> Option<Value> {
        if attr == SPEED
            && let Some((_, clip)) = self.timeline.clip(prim)
        {
            let course = clip.course.as_ref();
            let way = course.map_or(1.0, |c| c.speed_at(own));
            return Some(Value::Float(way * clip.place.speed));
        }
        let value = self.eval.evaluate_attribute(stage, prim, attr, own).ok();
        match (attr, value) {
            (BLEND, value) => {
                let is = |(token, _): &&(&str, &str)| {
                    value.as_ref().and_then(Value::as_str) == Some(token)
                };
                let all = self.session.habits.blends.iter();
                let at = all.clone().position(|b| is(&b)).unwrap_or(0);
                Some(Value::Int(at as i64 + 1))
            }
            (LEVEL, Some(Value::Float(db))) => {
                // (Between keyframes it goes as it is heard.)
                let view = stage.prim(prim);
                let heard = view.and_then(|v| bae_media::mix::level_at(&v, attr, own));
                Some(Value::Float(heard.unwrap_or(db).max(SILENT)))
            }
            (_, value) => value,
        }
    }

    /// The part of a clip that is at the playhead goes at `percent`.
    fn goes(&mut self, cx: &mut PanelContext<'_>, prim: &PrimPath, percent: f64) {
        let now = self.session.playhead();
        let clip = self.timeline.clip(prim).map(|(_, clip)| clip);
        let Some(clip) = clip else { return };
        let Some((mut ramp, _)) = speeds::ramp_of(cx.stage, clip) else {
            return cx.notice("The speed of this clip is set with Speed/Duration only.");
        };
        let now = now.clamp(clip.place.start(), clip.place.end());
        let part = ramp.part_at(clip.source_at(now));
        ramp.speeds[part] = percent / clip.place.speed;
        let done = speeds::set(clip, &ramp);
        cx.invoke_with(&done.id, done.params);
    }

    /// What is written for what a control says.
    fn meant(&self, attr: &str, value: Value) -> Value {
        match (attr, &value) {
            (BLEND, Value::Int(n)) => {
                let one = self.session.habits.blends.get((*n - 1).max(0) as usize);
                Value::Enum(one.map_or("normal", |(token, _)| token).to_owned())
            }
            (LEVEL, Value::Float(db)) if *db <= SILENT => Value::Float(f64::NEG_INFINITY),
            _ => value,
        }
    }
}

impl ControlsSide for Side<'_> {
    fn look(&self) -> Look {
        Look {
            row: 21.0,
            line: 0.0,
            value_x: |width| (width / 2.0 + 4.0).round(),
            beside: self.beside,
            key_buttons: true,
            reset_buttons: true,
            starts_closed: true,
            // (The scroll bar is beyond the little timeline.)
            right: 6.0,
            well: 140.0,
        }
    }

    fn value(&mut self, stage: &Stage, prim: &PrimPath, attr: &str, now: Time) -> Option<Value> {
        let own = self.key_time(stage, prim, now);
        self.stored(stage, prim, attr, own)
    }

    fn preview(&self, prim: &PrimPath, attr: &str) -> Option<Value> {
        let value = self.session.scrub.as_ref()?.value_for(prim, attr)?.clone();
        Some(match (attr, &value) {
            (LEVEL, Value::Float(db)) => Value::Float(db.max(SILENT)),
            (BLEND, Value::Enum(token)) => {
                let mut all = self.session.habits.blends.iter();
                Value::Int(all.position(|(t, _)| t == token).unwrap_or(0) as i64 + 1)
            }
            _ => value,
        })
    }

    fn key_time(&self, _: &Stage, prim: &PrimPath, now: Time) -> Time {
        self.laid(prim).map_or(now, |p| p.clip_time(now))
    }

    fn edit(
        &mut self,
        cx: &mut PanelContext<'_>,
        prim: &PrimPath,
        attr: &str,
        now: Time,
        edit: Edit,
    ) {
        let own = self.key_time(cx.stage, prim, now);
        let (value, committed) = match edit {
            Edit::None | Edit::Typing => return,
            Edit::Cancel => {
                self.session.transport.take_back();
                return self.session.scrub = None;
            }
            Edit::Live(value) => {
                let value = self.meant(attr, value);
                self.is_heard(prim, attr, &value);
                (value, None)
            }
            Edit::Commit(value) => {
                let value = self.meant(attr, value);
                if self.is_heard(prim, attr, &value) {
                    self.session.transport.let_go();
                }
                match value.as_f64() {
                    Some(percent) if attr == SPEED => self.goes(cx, prim, percent),
                    _ => {
                        let params =
                            json!({"path": prim, "attr": attr, "time": own, "value": value});
                        cx.invoke_with("attr.set_at", params);
                    }
                }
                (value, Some((cx.stage.revision(), Instant::now())))
            }
        };
        self.session.scrub = Some(Scrub {
            auto_key: false,
            path: prim.clone(),
            attr: attr.to_owned(),
            value,
            peers: Vec::new(),
            time: own,
            committed,
        });
    }

    fn let_go(&mut self) {
        self.session.scrub = None;
    }

    fn act(&mut self, cx: &mut PanelContext<'_>, act: Do<'_>) {
        let is_fixed = |of: &Controls| {
            let def = of.def.as_deref();
            def.is_some_and(bae_ui_panels::effect_controls::is_fixed)
        };
        match act {
            Do::ToKey { at, forward } => {
                let own = self.key_time(cx.stage, at.prim, at.now);
                let view = cx.stage.prim(at.prim);
                let spec = view.as_ref().and_then(|v| v.attr(at.attr));
                let mut keys = spec.into_iter().flat_map(|s| s.keyframes.keys().copied());
                let to = match forward {
                    true => keys.find(|k| *k > own),
                    false => keys.take_while(|k| *k < own).last(),
                };
                if let (Some(to), Some(place)) = (to, self.laid(at.prim)) {
                    self.session.go_to(place.time_of(to));
                }
                return;
            }
            // What was never said has to be to have a first keyframe.
            Do::Animate { at, on: true } => {
                let own = self.key_time(cx.stage, at.prim, at.now);
                let view = cx.stage.prim(at.prim);
                let said = view.as_ref().is_some_and(|v| v.attr(at.attr).is_some());
                let value = self.stored(cx.stage, at.prim, at.attr, own);
                if let Some(value) = value.or_else(|| self.middle(at.attr)).filter(|_| !said) {
                    let params = json!({
                        "path": at.prim, "attr": at.attr, "time": own, "value": value,
                        "auto_key": true,
                    });
                    return cx.invoke_with("attr.set_at", params);
                }
            }
            Do::Enable { of, .. } if is_fixed(of) => return cx.notice(tr("Not made yet")),
            // (All of it as fast as it was shot; how it changed on the way is gone.)
            Do::Reset { of, .. } if of.match_name == "time" => {
                if let Some((_, clip)) = self.timeline.clip(&of.prim) {
                    let ramp = Ramp::even(100.0 / clip.place.speed);
                    let done = speeds::set(clip, &ramp);
                    cx.invoke_with(&done.id, done.params);
                }
                return;
            }
            Do::ResetValue { at, .. } if at.attr == SPEED => {
                return self.goes(cx, at.prim, 100.0);
            }
            Do::Reset { of, now } if is_fixed(of) => {
                let own = self.key_time(cx.stage, &of.prim, now);
                let params = of.def.iter().flat_map(|def| &def.params);
                let edits = params.filter(|p| !p.flags.disabled).filter_map(|p| {
                    let attr = p.match_name.as_deref()?;
                    let value = self.meant(attr, p.default.clone()?);
                    Some(json!({"path": of.prim, "attr": attr, "time": own, "value": value}))
                });
                let edits: Vec<_> = edits.collect();
                return cx.invoke_with("attr.reset_many", json!({ "edits": edits }));
            }
            // What is the clip's own goes back to not being said, one value too.
            Do::ResetValue { at, to } if self.is_clip(at.prim) => {
                let own = self.key_time(cx.stage, at.prim, at.now);
                let value = self.meant(at.attr, to.clone());
                let edit = json!({"path": at.prim, "attr": at.attr, "time": own, "value": value});
                return cx.invoke_with("attr.reset_many", json!({ "edits": [edit] }));
            }
            _ => {}
        }
        let key = match &act {
            Do::Animate { at, .. } | Do::Key { at, .. } | Do::ResetValue { at, .. } => {
                self.key_time(cx.stage, at.prim, at.now)
            }
            Do::Reset { of, now } => self.key_time(cx.stage, &of.prim, *now),
            _ => Time::ZERO,
        };
        do_it(cx, key, act);
    }

    fn is_selected(&self, of: &Controls) -> bool {
        self.session.effects.contains(&of.prim)
    }

    fn click(&mut self, _: &mut PanelContext<'_>, of: &Controls, modifiers: Modifiers) {
        let more = self.session.habits.held.more.on(modifiers) || modifiers.command;
        let all = &mut self.session.effects;
        let at = all.iter().position(|e| *e == of.prim);
        match (more, at) {
            (true, Some(i)) => {
                all.remove(i);
            }
            (true, None) => all.push(of.prim.clone()),
            (false, _) => *all = vec![of.prim.clone()],
        }
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        at: At<'_>,
        _: &Response,
        beside: Rect,
    ) {
        let (Some(place), Some(view)) = (self.laid(at.prim), cx.stage.prim(at.prim)) else {
            return;
        };
        let keys = view.attr(at.attr).into_iter().flat_map(|s| &s.keyframes);
        let keys = keys.map(|(time, key)| LaneKey {
            id: KeyAt {
                path: at.prim.clone(),
                attr: at.attr.to_owned(),
                time: *time,
            },
            at: place.time_of(*time),
            key,
        });
        let rect = Rect::from_x_y_ranges(self.span.x, beside.y_range());
        for key in self.lanes.row(ui, rect, &self.span, keys) {
            let habits = self.session.habits;
            let shown = egui::Popup::context_menu(&key).show(|ui| {
                let keys: Vec<KeyRef> = self.lanes.selected().iter().map(KeyRef::from).collect();
                took::menu(ui, cx, habits, &keys, self.session.took.is_some())
            });
            if let Some(done) = shown.and_then(|r| r.inner) {
                cx.invoke_with(&done.id, done.params);
            }
        }
    }

    fn header(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, of: &Controls, beside: Rect) {
        // The masks: three ways to draw one. Below the header there is no row for them
        // (PR-EFFECT-CONTROLS-101); where they are was not measured.
        let is_fixed = of
            .def
            .as_deref()
            .is_some_and(bae_ui_panels::effect_controls::is_fixed);
        let of_clip = matches!(of.match_name.as_str(), "motion" | "opacity");
        let clip = clip_of(&self.timeline, &of.prim).map(|c| c.path.clone());
        let track = clip.as_ref().and_then(|c| Some(self.timeline.clip(c)?.0));
        let picture = track.is_some_and(|i| {
            let info = &self.timeline.tracks[i].info;
            info.kind == TrackKind::Video
        });
        let Some(clip) = clip.filter(|_| picture && (of_clip || !is_fixed)) else {
            return;
        };
        let left = ui.max_rect().left() + (self.look().value_x)(ui.max_rect().width());
        let row = beside.with_min_x(left);
        let all = [
            (bae_ui::Icon::Ellipse, "Create ellipse mask"),
            (bae_ui::Icon::Rectangle, "Create 4-point polygon mask"),
            (bae_ui::Icon::Pen, "Free draw bezier"),
        ];
        for (i, (icon, title)) in all.into_iter().enumerate() {
            let at = pos2(row.left() + 7.0 + 14.0 * i as f32, row.center().y);
            let cell = Rect::from_center_size(at, vec2(13.0, 13.0));
            let id = ui.id().with(("mask", &of.prim, &of.match_name, i));
            let r = ui.interact(cell, id, Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr(title)));
            let ink = match r.hovered() {
                true => colors::TEXT_STRONG,
                false => colors::ICON,
            };
            bae_ui::icons::paint(ui.painter(), cell, icon, ink);
            if !r.on_hover_text(tr(title)).clicked() {
                continue;
            }
            let effect = (!is_fixed).then(|| of.prim.clone());
            if i == 2 {
                // (That one is drawn in the monitor.)
                self.session.mask_for = effect;
                self.session.tool = Tool::PenMask;
                continue;
            }
            let source = clip_of(&self.timeline, &clip).and_then(|c| c.source.clone());
            let size = source.and_then(|s| bae_edit::query::size(cx.stage, &s));
            let size = size.map_or(self.timeline.sequence.size, |(size, _)| size);
            let path = masks::usual(i == 0, size.map(f64::from));
            masks::create(cx, self.session, (&clip, effect.as_ref()), &path);
        }
    }

    fn own_value(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        row: OwnRow<'_>,
        value: Option<&Value>,
    ) -> Option<Edit> {
        if row.def.match_name == MASK && row.param.id == MASK_PATH {
            self.tracking(ui, cx, &row.of.prim);
            return Some(Edit::None);
        }
        // A mask's feather is the same both ways.
        if let (MASK_FEATHER, "feather", Some(Value::Vec2([both, _]))) = (
            row.param.id,
            row.param.match_name.as_deref().unwrap_or_default(),
            value,
        ) {
            let id = ui.id().with(("feather", &row.of.prim));
            let (name, range) = (tr(&row.param.name), Some((0.0, 32_000.0)));
            let one = Value::Float(*both);
            let with = |v: Value| Value::Vec2([v.as_f64().unwrap_or(*both).max(0.0); 2]);
            let edit = values::value_editor(ui, id, "feather", &one, 1, name, false, range);
            return Some(match edit {
                Edit::Live(v) => Edit::Live(with(v)),
                Edit::Commit(v) => Edit::Commit(with(v)),
                other => other,
            });
        }
        // One number of the two a scale has, or both at once.
        let (HEIGHT | WIDTH, Some(Value::Vec2(both))) = (row.param.id, value) else {
            return None;
        };
        let uniform = !row
            .def
            .params
            .iter()
            .any(|p| p.id == WIDTH && !p.flags.disabled);
        let side = usize::from(row.param.id == HEIGHT);
        let id = ui.id().with(("scale", row.param.id));
        let name = tr(&row.param.name).to_owned();
        let one = Value::Float(both[side]);
        let range = Some((-100_000.0, 100_000.0));
        let edit = values::value_editor(ui, id, "scale", &one, 1, &name, false, range);
        let with = |v: Value| {
            let v = v.as_f64().unwrap_or(both[side]);
            let mut new = *both;
            match uniform {
                true => new = [v, v],
                false => new[side] = v,
            }
            Value::Vec2(new)
        };
        Some(match edit {
            Edit::Live(v) => Edit::Live(with(v)),
            Edit::Commit(v) => Edit::Commit(with(v)),
            other => other,
        })
    }

    fn is_playing(&self) -> bool {
        self.session.plays().is_some()
    }
}

impl Side<'_> {
    /// What makes a mask go along with what is inside it: both ways, by one frame or as far as
    /// the clip goes, and how it may move.
    fn tracking(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, mask: &PrimPath) {
        use bae_ui::Icon;
        let button = |ui: &mut Ui, icon: Icon, title: &'static str| {
            let r = bae_ui::icons::button(ui, icon, 16.0, false);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr(title)));
            r.on_hover_text(tr(title))
        };
        ui.spacing_mut().item_spacing.x = 2.0;
        for (icon, title, back, one) in [
            (
                Icon::PrevFrame,
                "Track selected mask backward 1 frame",
                true,
                true,
            ),
            (
                Icon::PlayBackward,
                "Track selected mask backward",
                true,
                false,
            ),
            (Icon::Play, "Track selected mask forward", false, false),
            (
                Icon::NextFrame,
                "Track selected mask forward 1 frame",
                false,
                true,
            ),
        ] {
            if button(ui, icon, title).clicked() {
                let params = json!({"mask": mask, "back": back, "one": one});
                cx.invoke_with(TRACK, params);
            }
        }
        let method = button(ui, Icon::Settings, "Tracking Method");
        let now = self.session.mask_moves;
        let state = |_: &str, what: &serde_json::Value| State {
            on: MOVES
                .iter()
                .any(|(name, moves)| what["method"] == *name && *moves == now),
            ..State::default()
        };
        let habits = self.session.habits;
        let done = egui::Popup::menu(&method)
            .show(|ui| windows::menu(ui, cx, (habits, "mask_tracking"), &state));
        if let Some(done) = done.and_then(|r| r.inner) {
            cx.invoke_with(&done.id, done.params);
        }
    }

    /// Where a picture is that nobody moved.
    fn middle(&self, attr: &str) -> Option<Value> {
        let size = self.timeline.sequence.size;
        let of = |s: [u32; 2]| Value::Vec2(s.map(|n| f64::from(n) / 2.0));
        (attr == "transform:position").then(|| of(size))
    }
}

/// What a mask has. (Two of a kind never lie in one prim: the numbers are only of itself.)
fn of_mask(name: &str) -> Arc<EffectDef> {
    let float = |v: f64| Some(Value::Float(v));
    let mut inverted = param(
        MASK_INVERTED,
        "Inverted",
        "inverted",
        ParamKind::Checkbox,
        Some(Value::Bool(false)),
    );
    inverted.flags.cannot_animate = true;
    let feather = slider((0.0, 32_000.0), 1, "none");
    fixed(
        MASK,
        name,
        vec![
            param(
                MASK_PATH,
                "Mask Path",
                "path",
                ParamKind::ArbitraryData,
                None,
            ),
            param(
                MASK_FEATHER,
                "Mask Feather",
                "feather",
                feather,
                Some(Value::Vec2([0.0; 2])),
            ),
            param(
                73,
                "Mask Opacity",
                "opacity",
                slider((0.0, 100.0), 1, "percent"),
                float(100.0),
            ),
            param(
                74,
                "Mask Expansion",
                "expansion",
                slider((-32_000.0, 32_000.0), 1, "none"),
                float(0.0),
            ),
            inverted,
        ],
    )
}

/// The masks of a clip go under what they are of: an effect, or its opacity.
fn with_masks(stage: &Stage, clip: &PrimPath, all: &mut [Controls]) {
    let Ok(folder) = clip.child("masks") else {
        return;
    };
    let of = |effect: &PrimPath| {
        let view = stage.prim(effect)?;
        let own = view.value(bae_model::effect::MASK_ATTR)?;
        own.as_prim_ref().cloned()
    };
    let limited: Vec<_> = all.iter().map(|c| of(&c.prim)).collect();
    for mask in stage.children(&folder) {
        let view = stage.prim(&mask);
        let name = view.as_ref().and_then(|v| v.value("name")?.as_str());
        let name = name.unwrap_or("Mask").to_owned();
        let own = limited.iter().position(|m| m.as_ref() == Some(&mask));
        let own = own.or_else(|| all.iter().position(|c| c.match_name == "opacity"));
        if let Some(i) = own {
            all[i].inside.push(Controls {
                match_name: MASK.to_owned(),
                def: Some(of_mask(&name)),
                enabled: true,
                inside: Vec::new(),
                prim: mask,
            });
        }
    }
}

/// Track Matte Key's menu has the tracks of pictures there are.
fn with_tracks(session: &EditSession, def: &EffectDef) -> Arc<EffectDef> {
    let tracks = session.timeline().into_iter().flat_map(|t| &t.tracks);
    let tracks = tracks
        .map(|t| &t.info)
        .filter(|i| i.kind == TrackKind::Video);
    let named = |i: &bae_edit::query::TrackInfo| match i.name.is_empty() {
        true => format!("{} {}", tr("Video"), i.number),
        false => i.name.clone(),
    };
    let all = std::iter::once(tr("None").to_owned()).chain(tracks.map(named));
    let mut def = def.clone();
    if let Some(param) = def.params.first_mut() {
        param.kind = ParamKind::Popup {
            options: all.collect(),
        };
    }
    Arc::new(def)
}

/// What the panel shows of these clips.
fn parts(
    stage: &Stage,
    session: &EditSession,
    known: Option<&EffectRegistries>,
    clips: &[Option<Clip>; 2],
) -> Vec<Part> {
    let size = session.timeline().map_or([1920, 1080], |t| t.sequence.size);
    let half = |s: [u32; 2]| s.map(|n| f64::from(n) / 2.0);
    let all = clips.iter().enumerate().filter_map(|(sound, clip)| {
        let clip = clip.as_ref()?;
        let view = stage.prim(&clip.path)?;
        let uniform = view.value(UNIFORM).and_then(Value::as_bool);
        let source = clip.source.as_ref();
        let own = source.and_then(|s| bae_edit::query::size(stage, s));
        let own = own.map_or(size, |(size, _)| size);
        let defs = match sound {
            0 => of_picture(session, [half(size), half(own)], uniform.unwrap_or(true)),
            _ => of_sound(),
        };
        let fixed = defs.into_iter().map(|def| Controls {
            prim: clip.path.clone(),
            match_name: def.match_name.clone(),
            def: Some(def),
            enabled: true,
            inside: Vec::new(),
        });
        let effects = effects_of(stage, &clip.path).into_iter();
        let effects = effects.map(|e| Controls::effect(stage, e, known));
        let mut all: Vec<Controls> = fixed.chain(effects).collect();
        for of in all.iter_mut().filter(|c| c.match_name == TRACK_MATTE) {
            of.def = of.def.take().map(|def| with_tracks(session, &def));
        }
        with_masks(stage, &clip.path, &mut all);
        Some(Part {
            title: Some(tr(["Video", "Audio"][sound]).to_owned()),
            all,
        })
    });
    all.collect()
}

impl Panel for ControlsPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let shared = self.session.clone();
        let mut guard = shared.lock();
        let session = &mut *guard;
        session.tick(cx.stage, cx.resources, ui.ctx());
        let whole = ui.available_rect_before_wrap();
        ui.painter().rect_filled(whole, 0.0, colors::PANEL);
        let (Some(clips), Some(t)) = (shown(session), session.timeline().cloned()) else {
            let text = match session.selected.is_empty() {
                true => "No clip is selected.",
                false => "Several clips are selected.",
            };
            ui.centered_and_justified(|ui| ui.weak(tr(text)));
            return;
        };
        let first = clips.iter().flatten().next().expect("one of them").clone();
        session.effects.retain(|e| cx.stage.has_prim(e));

        // The rows, a line that can be dragged, and the little timeline.
        let at = (whole.width() * self.split).clamp(LEAST, (whole.width() - 40.0).max(LEAST));
        let edge = whole.left() + at.round();
        let line = Rect::from_x_y_ranges(edge - 3.0..=edge + 1.0, whole.y_range());
        let r = ui.interact(line, ui.id().with("divider"), Sense::drag());
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if r.dragged() {
            self.split = ((at + r.drag_delta().x) / whole.width()).clamp(0.2, 0.95);
        }
        let all = clips.iter().flatten();
        let span = Span {
            whole: TimeRange {
                // (A sound may begin before its picture, and end after it.)
                start: all
                    .clone()
                    .map(|c| c.place.start())
                    .min()
                    .unwrap_or_default(),
                end: all.map(|c| c.place.end()).max().unwrap_or_default(),
            },
            now: session.playhead(),
            rate: t.sequence.frame_rate,
            zero: t.sequence.start_timecode,
            x: Rangef::new(edge + 8.0, (whole.right() - 22.0).max(edge + 9.0)),
        };

        self.names(ui, cx, &first, &t, whole.with_max_x(edge));
        let ruler = Rect::from_x_y_ranges(span.x, whole.top() + 4.0..=whole.top() + TOP);
        self.lanes.ruler(ui, ruler, &span);
        let rows = Rect::from_min_max(
            pos2(whole.left(), whole.top() + TOP),
            pos2(
                whole.right(),
                (whole.bottom() - BELOW).max(whole.top() + TOP),
            ),
        );
        let known = registries(cx.resources);
        let shown = Shown {
            owner: first.path.clone(),
            now: session.playhead(),
            parts: parts(cx.stage, session, known.as_ref(), &clips),
        };
        let build = egui::UiBuilder::new().max_rect(rows);
        ui.scope_builder(build, |ui| {
            ui.set_clip_rect(rows.intersect(ui.clip_rect()));
            egui::ScrollArea::vertical()
                .id_salt("controls")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let mut side = Side {
                        beside: ui.max_rect().right() - edge,
                        session: &mut *session,
                        timeline: t.clone(),
                        eval: &mut self.eval,
                        lanes: &mut self.lanes,
                        span,
                    };
                    let state = &mut self.state;
                    bae_ui_panels::effect_controls::show(ui, cx, &mut side, state, &shown);
                });
        });
        self.drops(ui, cx, session, rows);

        let p = ui.painter();
        let thin = Stroke::new(1.0, colors::SEPARATOR);
        p.vline(edge, whole.y_range(), thin);
        p.hline(whole.x_range(), rows.top(), thin);
        p.hline(whole.x_range(), rows.bottom(), thin);
        let low = Rect::from_x_y_ranges(whole.x_range(), rows.bottom()..=whole.bottom());
        let time = timecode::timecode(t.sequence.frame_rate, span.now + span.zero);
        let place = pos2(low.left() + 18.0, low.center().y);
        p.text(
            place,
            Align2::LEFT_CENTER,
            time,
            theme::font(12.0),
            colors::ACCENT,
        );
        let bar = Rect::from_x_y_ranges(
            span.x.min - 6.0..=span.x.max + 6.0,
            low.center().y - 6.0..=low.center().y + 6.0,
        );
        let beside = Rect::from_x_y_ranges(span.x, rows.y_range());
        match self.lanes.finish(ui, beside, bar, &span) {
            Some(Did::Went(to)) => session.go_to(to),
            Some(Did::Moved(keys, by)) => {
                // (On the ruler it is the sequence's time, the keyframes are in their clip's, and
                // the picture may be faster than its sound.)
                let mut moved: BTreeMap<Time, Vec<_>> = BTreeMap::new();
                for key in keys {
                    let Some(clip) = clip_of(&t, &key.path) else {
                        continue;
                    };
                    let own = |t| clip.place.clip_time(t);
                    let start = clip.place.start();
                    let delta = own(start + by) - own(start);
                    moved.entry(delta).or_default().push(key);
                }
                // (However many commands that is, it is one thing to undo.)
                let group = bae_model::UndoGroup::new();
                for (delta, keys) in moved {
                    let mut params = json!({"keys": keys, "delta": delta});
                    params[bae_model::UNDO_GROUP] = json!(group);
                    cx.invoke_with("key.move", params);
                }
            }
            None => {}
        }
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let (habits, some) = {
            let session = self.session.lock();
            let effects = took::only_effects(cx.stage, &session.effects);
            (session.habits, !effects.is_empty())
        };
        let own = |line: &str| {
            matches!(line, "effect_remove" | "save_preset").then_some(State {
                off: !some,
                on: false,
            })
        };
        let state = |_: &str, _: &serde_json::Value| State::default();
        let done = windows::menu_with(ui, cx, (habits, "panel_controls"), &state, &own);
        match done {
            Some(done) if done.line == "effect_remove" => {
                self.on_action(&Invocation::new(actions::CLEAR), cx);
            }
            Some(done) => {
                if let Some(does) = done.does {
                    cx.invoke_with(&does.id, does.params);
                }
            }
            None => {}
        }
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let id = action.id.as_str();
        if matches!(id, actions::CUT | actions::COPY) {
            let keys: Vec<KeyRef> = self.lanes.selected().iter().map(KeyRef::from).collect();
            let mut session = self.session.lock();
            let effects = took::only_effects(cx.stage, &session.effects);
            let took = session.timeline().and_then(|t| match keys.is_empty() {
                true => Took::effects(cx.stage, t, &effects),
                false => Took::keys(cx.stage, t, &keys),
            });
            if took.is_some() {
                session.took = took;
                drop(session);
                // (What is cut is copied and cleared.)
                return id == actions::COPY || self.on_action(&Invocation::new(actions::CLEAR), cx);
            }
        }
        if action.id == actions::CLEAR {
            let keys: Vec<_> = self.lanes.selected().iter().cloned().collect();
            if !keys.is_empty() {
                cx.invoke_with("key.delete", json!({ "keys": keys }));
                self.lanes.select(Default::default());
                return true;
            }
            let effects = std::mem::take(&mut self.session.lock().effects);
            let mask = effects.iter().rev().find(|p| {
                let view = cx.stage.prim(p);
                view.is_some_and(|v| v.is_a(&bae_model::PrimType::MASK))
            });
            let mask = mask.cloned();
            let is = |p: &PrimPath| {
                let view = cx.stage.prim(p);
                view.is_some_and(|v| v.is_a(&bae_model::PrimType::EFFECT))
            };
            let effects: Vec<_> = effects.into_iter().filter(is).collect();
            if !effects.is_empty() {
                cx.invoke_with("effect.remove", json!({ "effects": effects }));
                return true;
            }
            if let Some(mask) = mask {
                cx.invoke_with("prim.delete", json!({ "path": mask }));
                return true;
            }
        }
        actions::run(&self.session, action, cx)
    }
}

impl ControlsPanel {
    /// Whose controls they are: the source's (all clips of it), and this one's in the sequence.
    fn names(&self, ui: &Ui, cx: &PanelContext<'_>, clip: &Clip, t: &Timeline, at: Rect) {
        let p = ui.painter_at(at);
        let source = clip.source.as_ref();
        let own = match clip.name.is_empty() {
            false => clip.name.clone(),
            true => source.map_or_else(String::new, |s| crate::name_of(cx.stage, s)),
        };
        let y = at.top() + 22.0;
        let font = theme::font(12.0);
        let source = format!("{} · {own}", tr("Source"));
        let place = pos2(at.left() + 28.0, y);
        let r = p.text(
            place,
            Align2::LEFT_CENTER,
            source,
            font.clone(),
            colors::TEXT_DISABLED,
        );
        let hover = ui.interact(r, ui.id().with("of the source"), Sense::hover());
        hover.on_hover_text(tr("Not made yet"));
        let text = format!("{} · {own}", t.sequence.name);
        let place = pos2(r.right() + 28.0, y);
        let r = p.text(place, Align2::LEFT_CENTER, text, font, colors::TEXT_STRONG);
        let line = Stroke::new(1.0, colors::TEXT_STRONG);
        p.hline(r.x_range(), at.top() + TOP - 1.5, line);
    }

    /// An effect from the Effects panel is let go over the rows: the clip has it then.
    fn drops(&self, ui: &Ui, cx: &mut PanelContext<'_>, session: &EditSession, at: Rect) {
        let Some(drag) = egui::DragAndDrop::payload::<EffectDrag>(ui.ctx()) else {
            return;
        };
        if !matches!(&*drag, EffectDrag::Effect(_) | EffectDrag::Preset(..)) {
            return;
        }
        if !ui.rect_contains_pointer(at) {
            return;
        }
        let line = Stroke::new(2.0, colors::ACCENT);
        let p = ui.painter();
        p.rect_stroke(at.shrink(1.0), 0.0, line, egui::StrokeKind::Inside);
        bae_ui::drag::accept(ui.ctx());
        if ui.input(|i| i.pointer.any_released()) {
            let clips = session.chosen();
            match &*drag {
                EffectDrag::Effect(name) => put_effect(&self.lists, name, session, &clips, cx),
                EffectDrag::Preset(_, parts) => put_preset(session, parts, &clips, cx),
                _ => {}
            }
        }
    }
}

/// Whether what a drag left on the screen is in the project now.
pub(crate) fn arrived(scrub: &Scrub, revision: u64) -> bool {
    let sent = scrub.committed.as_ref();
    sent.is_some_and(|(at, when)| *at != revision || when.elapsed() > Duration::from_secs(1))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use bae_model::{AuthorId, CommandRegistry};
    use bae_ui::PanelId;
    use bae_ui::panel::PanelRequests;

    use super::*;

    fn s(n: f64) -> Time {
        Time::from_seconds(n)
    }

    /// A clip from 2 s on that shows its source from 1 s on, selected.
    fn cut() -> (Stage, EditSession, PrimPath) {
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let mut commands = CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        let mut run = |id: &str, params: serde_json::Value| {
            let done = commands.execute(&mut stage, &author, id, params);
            done.unwrap_or_else(|e| panic!("{id}: {e}")).output
        };
        run(
            "prim.create",
            json!({"path": "/film", "prim_type": "Asset"}),
        );
        let long = json!({"type": "time", "value": s(20.0)});
        run(
            "attr.set",
            json!({"path": "/film", "attr": "duration", "value": long}),
        );
        let rate = json!({"num": 25, "den": 1});
        let made = run(
            "sequence.create",
            json!({"name": "Cut", "frame_rate": rate}),
        );
        let track = made["video_tracks"][0].clone();
        let placed = run(
            "clip.place",
            json!({
                "source": "/film", "at": s(2.0), "source_in": s(1.0), "source_out": s(5.0),
                "video": track,
            }),
        );
        let clip = PrimPath::new(placed["clips"][0].as_str().unwrap()).unwrap();
        let mut session = EditSession::default();
        session.sync(&stage);
        session.selected.insert(clip.clone());
        (stage, session, clip)
    }

    /// All that is fixed on a clip is told apart by its numbers; every blend mode is one the
    /// project knows.
    #[test]
    fn what_is_fixed_is_told_apart() {
        let session = EditSession::default();
        let mut ids = HashSet::new();
        let all = [of_picture(&session, [[0.0; 2]; 2], true), of_sound()];
        for param in all.iter().flatten().flat_map(|def| &def.params) {
            assert!(ids.insert(param.id), "{}", param.name);
            assert!(param.match_name.is_some());
        }
        for (token, _) in session.habits.blends {
            assert!(bae_model::schema::BLEND_MODES.contains(token), "{token}");
        }
    }

    /// A value is changed in the clip's own time, and what is dragged shows before it is written.
    #[test]
    fn values_are_changed_in_the_clip() {
        let (stage, mut session, clip) = cut();
        let (mut eval, mut lanes) = (Evaluator::new(), KeyLanes::default());
        let timeline = session.timeline().unwrap().clone();
        let span = Span {
            whole: TimeRange {
                start: s(2.0),
                end: s(6.0),
            },
            now: s(3.0),
            rate: timeline.sequence.frame_rate,
            zero: Time::ZERO,
            x: Rangef::new(0.0, 100.0),
        };
        let mut side = Side {
            session: &mut session,
            timeline,
            eval: &mut eval,
            lanes: &mut lanes,
            span,
            beside: 100.0,
        };
        let resources = bae_app::Resources::default();
        let author = AuthorId::new("user:test").unwrap();
        let (id, mut requests) = (
            PanelId::from("edit_effect_controls"),
            PanelRequests::default(),
        );
        let mut cx = PanelContext::new(&id, "", &stage, &author, &resources, &mut requests);
        let now = s(3.0);
        let opacity = "transform:opacity";
        let first = side.value(&stage, &clip, opacity, now);
        assert_eq!(first, Some(Value::Float(100.0)));
        assert_eq!(side.value(&stage, &clip, BLEND, now), Some(Value::Int(1)));
        side.edit(&mut cx, &clip, opacity, now, Edit::Live(Value::Float(40.0)));
        assert_eq!(side.preview(&clip, opacity), Some(Value::Float(40.0)));
        side.edit(
            &mut cx,
            &clip,
            opacity,
            now,
            Edit::Commit(Value::Float(50.0)),
        );
        side.edit(&mut cx, &clip, BLEND, now, Edit::Commit(Value::Int(4)));
        // Where nobody said where it is, the first keyframe is in the middle.
        let at = At {
            prim: &clip,
            attr: "transform:position",
            now,
        };
        side.act(&mut cx, Do::Animate { at, on: true });
        assert_eq!(session.held_back(&stage).len(), 1);
        let said: Vec<_> = requests
            .invocations
            .iter()
            .map(|i| (i.id.as_str(), &i.params))
            .collect();
        let is = |i: usize, attr: &str, value: Value| {
            let (id, params) = said[i];
            assert_eq!(id, "attr.set_at");
            assert_eq!(params["attr"], attr);
            assert_eq!(params["time"], json!(s(2.0)));
            assert_eq!(params["value"], json!(value));
        };
        is(0, opacity, Value::Float(50.0));
        is(1, BLEND, Value::Enum("multiply".into()));
        is(2, "transform:position", Value::Vec2([960.0, 540.0]));
        assert_eq!(said[2].1["auto_key"], true);
    }

    /// Drawn with all of it open: every control has an ID of its own, or a click goes to the
    /// wrong one.
    #[test]
    fn no_control_is_there_twice() {
        let (stage, session, clip) = cut();
        let (shared, _) = SharedEdit::both();
        {
            let mut own = shared.lock();
            own.sync(&stage);
            own.selected = session.selected.clone();
            assert!(own.selected.contains(&clip));
        }
        let mut app = bae_app::AppBuilder::new();
        app.add_module(crate::EditUiModule);
        let lists = Lists {
            effects: app.registry(),
            transitions: app.registry(),
            defs: app.registry(),
            infos: app.registry(),
        };
        let mut panel = ControlsPanel::new(shared, lists);
        let ctx = bae_ui::testing::ctx_with_fonts();
        let resources = bae_app::Resources::default();
        let author = AuthorId::new("user:test").unwrap();
        let id = PanelId::from("edit_effect_controls");
        for wide in [900.0, 420.0] {
            for pass in 0..3 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(wide, 1200.0),
                    )),
                    ..Default::default()
                };
                let mut requests = PanelRequests::default();
                let mut out = ctx.run_ui(raw, |ui| {
                    let mut cx =
                        PanelContext::new(&id, "", &stage, &author, &resources, &mut requests);
                    panel.ui(ui, &mut cx);
                });
                out.textures_delta.clear();
                if pass > 0 {
                    assert_eq!(bae_ui::testing::clashes(&out), Vec::<String>::new());
                }
            }
        }
    }

    /// An effect only clips have shows its parameters and is reset, though no registry has it.
    #[test]
    fn effects_only_clips_have_are_known() {
        let (mut stage, mut session, clip) = cut();
        let app = &mut bae_app::AppBuilder::new();
        let known = EffectRegistries {
            defs: app.registry(),
            infos: app.registry(),
        };
        let mut commands = CommandRegistry::new();
        bae_motion::effect::register_effect_commands(&mut commands, known.defs.clone());
        let author = AuthorId::new("user:test").unwrap();
        for name in bae_interop_edit::AS_PREMIERE {
            let def = known.def(name).expect(name);
            let applied = json!({"match_name": name, "layers": [clip], "definition": def});
            let done = commands.execute(&mut stage, &author, "effect.apply", applied);
            let effect = done.expect(name).output["effects"][0].clone();
            session.sync(&stage);
            let clips = shown(&session).unwrap();
            let all = parts(&stage, &session, Some(&known), &clips);
            let of = all[0].all.iter().find(|c| c.match_name == name).unwrap();
            assert_eq!(json!(of.prim), effect);
            assert!(!of.def.as_ref().unwrap().params.is_empty(), "{name}");

            let resources = bae_app::Resources::default();
            let id = PanelId::from("edit_effect_controls");
            let mut requests = PanelRequests::default();
            let mut cx = PanelContext::new(&id, "", &stage, &author, &resources, &mut requests);
            let reset = Do::Reset {
                of,
                now: Time::ZERO,
            };
            bae_ui_panels::effect_controls::do_it(&mut cx, Time::ZERO, reset);
            let asked = requests.invocations.remove(0);
            let done = commands.execute(&mut stage, &author, asked.id.as_str(), asked.params);
            done.unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    /// What is reset is not said any more: the clip is in the middle of whatever size the sequence
    /// has. With keyframes the usual value is one of them.
    #[test]
    fn what_is_reset_follows_the_sequence() {
        let (mut stage, _, clip) = cut();
        let mut commands = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut commands);
        let author = AuthorId::new("user:test").unwrap();
        let position = "transform:position";
        let middle = Value::Vec2([960.0, 540.0]);
        let edit =
            |value: &Value| json!({"path": clip, "attr": position, "time": s(2.0), "value": value});
        let run = |stage: &mut Stage, id: &str, params: serde_json::Value| {
            commands.execute(stage, &author, id, params).unwrap();
        };
        let away = json!({"edits": [edit(&Value::Vec2([10.0, 20.0]))]});
        run(&mut stage, "attr.set_many", away.clone());
        run(
            &mut stage,
            "attr.reset_many",
            json!({"edits": [edit(&middle)]}),
        );
        assert!(stage.prim(&clip).unwrap().attr(position).is_none());
        let keyed = json!({"path": clip, "attr": position, "animated": true, "time": s(1.0)});
        run(&mut stage, "attr.set_many", away);
        run(&mut stage, "attr.set_animated", keyed);
        run(
            &mut stage,
            "attr.reset_many",
            json!({"edits": [edit(&middle)]}),
        );
        let view = stage.prim(&clip).unwrap();
        let keys = &view.attr(position).unwrap().keyframes;
        assert_eq!(keys.get(&s(2.0)).map(|k| &k.value), Some(&middle));
        assert_eq!(keys.len(), 2);
    }

    /// One picture and one sound are shown together, two of a kind are not.
    #[test]
    fn one_clip_of_a_kind_is_shown() {
        let (stage, session, clip) = cut();
        let clips = shown(&session).unwrap();
        assert_eq!(clips[0].as_ref().map(|c| &c.path), Some(&clip));
        let parts = parts(&stage, &session, None, &clips);
        assert_eq!(parts.len(), 1);
        let names: Vec<_> = parts[0].all.iter().map(|c| c.match_name.as_str()).collect();
        assert_eq!(names, ["motion", "opacity", "time"]);
        assert!(shown(&EditSession::default()).is_none());
    }
}
