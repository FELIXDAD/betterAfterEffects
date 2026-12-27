//! The Lumetri Color panel: the effect of that name on the clips that are selected, in groups as
//! Premiere has them (`docs/reference/pr/interaction/lumetri-color.md`). A clip without one gets
//! it with the first value. What the numbers do is the effect's (`bae-effects`), and its wheels
//! and curves are those of Effect Controls (`bae-ui-panels`).

use std::cell::RefCell;
use std::time::Instant;

use bae_anim::Evaluator;
use bae_edit::query::{Clip, TrackKind};
use bae_model::effect::param_attr;
use bae_model::{PrimPath, Stage, Time, UNDO_GROUP, UndoGroup, Value as Of};
use bae_motion::effect::effects_of;
use bae_ui::PanelContext;
use bae_ui_panels::effect_controls::lumetri::{AREA_INSET, area, reset_targets};
use bae_ui_panels::table::{Is, Part, Row, Side, Step, Value};
use bae_ui_panels::values::{Edit, Scrub};
use egui::Ui;
use serde_json::json;

use crate::session::SharedEdit;
use crate::still;

pub(crate) const PANEL: &str = "pr.lumetri_color";
const EFFECT: &str = "ADBE Lumetri";
/// The button of Basic Correction's Reset.
const RESET: u32 = 17;

/// The controls that are one parameter of the effect.
const PARAMS: &[(&str, u32)] = &[
    ("basic", 3),
    ("temperature", 7),
    ("tint", 8),
    ("basic_saturation", 20),
    ("exposure", 11),
    ("contrast", 12),
    ("highlights", 13),
    ("shadows", 14),
    ("whites", 15),
    ("blacks", 16),
    ("creative", 23),
    ("look_intensity", 26),
    ("faded_film", 28),
    ("sharpen", 29),
    ("vibrance", 30),
    ("saturation", 31),
    ("tint_balance", 33),
    ("curves", 37),
    ("wheels", 46),
    ("hsl", 68),
    ("key_shown", 74),
    ("key_view", 75),
    ("denoise", 81),
    ("blur", 82),
    ("hsl_temperature", 86),
    ("hsl_tint", 87),
    ("hsl_contrast", 88),
    ("hsl_sharpen", 89),
    ("hsl_saturation", 90),
    ("vignette", 50),
    ("vignette_amount", 51),
    ("vignette_midpoint", 52),
    ("vignette_roundness", 53),
    ("vignette_feather", 54),
];
/// Those with controls of their own: wheels, curves and the ranges of the key.
const AREAS: &[(&str, u32)] = &[
    ("tint_wheels", 32),
    ("rgb_curves", 39),
    ("hue_sat", 42),
    ("hue_hue", 106),
    ("hue_luma", 108),
    ("luma_sat", 110),
    ("sat_sat", 112),
    ("color_wheels", 47),
    ("key_ranges", 73),
    ("correction_wheels", 85),
];
/// What is shown of the key, in the order of the effect's menu.
const VIEWS: [&str; 3] = ["gray", "black", "white"];

/// A picture that is selected, and its Lumetri.
#[derive(Clone, Debug, PartialEq)]
struct Graded {
    clip: PrimPath,
    effect: Option<PrimPath>,
    /// The clip's time at the playhead: that of its keyframes.
    at: Time,
}

pub(crate) struct Lumetri {
    session: SharedEdit,
    eval: RefCell<Evaluator>,
    /// The clips got the effect while something is dragged: one step to undo with the value.
    group: Option<UndoGroup>,
    /// The version of the project for which that was asked: once is enough.
    asked: Option<u64>,
}

fn known(all: &[(&str, u32)], id: &str) -> Option<u32> {
    all.iter().find(|(own, _)| *own == id).map(|(_, p)| *p)
}

fn usual(param: u32) -> Option<Of> {
    let def = bae_effects::get(EFFECT)?.def();
    def.param(param)?.default.clone()
}

/// What a control shows of a parameter.
fn shown(id: &str, value: &Of) -> Option<Value> {
    Some(match value {
        Of::Bool(on) => Value::On(*on),
        Of::Int(n) if id == "key_view" => {
            let view = VIEWS.get((*n - 1).max(0) as usize)?;
            Value::Text((*view).to_owned())
        }
        value => Value::Number(value.as_f64()?),
    })
}

/// The value of a parameter a control means.
fn meant(value: &Value) -> Option<Of> {
    Some(match value {
        Value::On(on) => Of::Bool(*on),
        Value::Number(n) => Of::Float(*n),
        Value::Text(view) => Of::Int(VIEWS.iter().position(|v| v == view)? as i64 + 1),
        Value::Color(_) => return None,
    })
}

impl Lumetri {
    pub fn new(session: SharedEdit) -> Self {
        Lumetri {
            session,
            eval: RefCell::new(Evaluator::new()),
            group: None,
            asked: None,
        }
    }

    fn graded(&self, stage: &Stage) -> Vec<Graded> {
        let session = self.session.lock();
        let Some(t) = session.timeline() else {
            return Vec::new();
        };
        let now = session.playhead();
        let chosen = session.chosen();
        let own = chosen.iter().filter_map(|c| t.clip(c));
        let own = own.filter(|(track, _)| t.tracks[*track].info.kind == TrackKind::Video);
        let one = |(_, clip): (usize, &Clip)| {
            let effects = effects_of(stage, &clip.path).into_iter();
            let is = |e: &PrimPath| {
                let view = stage.prim(e);
                view.is_some_and(|v| v.value("match_name").and_then(Of::as_str) == Some(EFFECT))
            };
            Graded {
                effect: { effects }.find(is),
                at: clip.place.clip_time(now),
                clip: clip.path.clone(),
            }
        };
        own.map(one).collect()
    }

    /// A parameter of a clip: what is dragged, what the project has, or what it is at first.
    fn value(&self, stage: &Stage, of: &Graded, param: u32) -> Option<Of> {
        let Some(effect) = &of.effect else {
            return usual(param);
        };
        let attr = param_attr(param);
        let dragged = {
            let session = self.session.lock();
            let scrub = session.scrub.as_ref();
            scrub.and_then(|s| s.value_for(effect, &attr).cloned())
        };
        let said = || {
            let there = stage.prim(effect).is_some_and(|v| v.attr(&attr).is_some());
            let mut eval = self.eval.borrow_mut();
            let own = || eval.evaluate_attribute(stage, effect, &attr, of.at).ok();
            there.then(own).flatten()
        };
        dragged.or_else(said).or_else(|| usual(param))
    }

    /// Gives parameters values, on all the clips that are selected.
    fn write(&mut self, cx: &mut PanelContext<'_>, edits: Vec<(u32, Of)>, step: Step) {
        let all = self.graded(cx.stage);
        if step == Step::Back {
            self.session.lock().scrub = None;
            (self.group, self.asked) = (None, None);
            return;
        }
        let group = self.group.get_or_insert_with(UndoGroup::new).to_owned();
        let bare = all.iter().filter(|g| g.effect.is_none());
        let bare: Vec<&PrimPath> = bare.map(|g| &g.clip).collect();
        let asked = self.asked.replace(cx.stage.revision());
        if !bare.is_empty() && asked != Some(cx.stage.revision()) {
            let values = edits.iter().map(|(id, v)| (param_attr(*id), json!(v)));
            let values: serde_json::Map<_, _> = values.collect();
            let params = json!({
                "layers": bare, "match_name": EFFECT, "values": values, (UNDO_GROUP): group,
            });
            cx.invoke_with("effect.apply", params);
        }
        let own = all.iter().filter_map(|g| Some((g.effect.clone()?, g.at)));
        let own: Vec<(PrimPath, Time)> = own.collect();
        let mut sent = None;
        if step == Step::Done {
            let edits = own.iter().flat_map(|(effect, at)| {
                edits.iter().map(move |(id, value)| {
                    json!({"path": effect, "attr": param_attr(*id), "time": at, "value": value})
                })
            });
            let edits: Vec<_> = edits.collect();
            if !edits.is_empty() {
                let params = json!({ "edits": edits, (UNDO_GROUP): group });
                cx.invoke_with("attr.set_many", params);
                sent = Some((cx.stage.revision(), Instant::now()));
            }
            (self.group, self.asked) = (None, None);
        }
        // (While it is dragged it shows; of several at once the first.)
        let (Some((first, rest)), Some((id, value))) = (own.split_first(), edits.first()) else {
            return;
        };
        self.session.lock().scrub = Some(Scrub {
            auto_key: false,
            path: first.0.clone(),
            attr: param_attr(*id),
            value: value.clone(),
            peers: rest
                .iter()
                .map(|(p, _)| (p.clone(), value.clone()))
                .collect(),
            time: first.1,
            committed: sent,
        });
    }
}

impl Side for Lumetri {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        let all = self.graded(cx.stage);
        let button = || match all.iter().any(|g| g.effect.is_some()) {
            true => Is::Now(Value::On(false)),
            false => Is::Idle(None),
        };
        if matches!(control.id, "reset_basic" | "clear_effect") {
            return button();
        }
        let Some(param) = known(PARAMS, control.id) else {
            return Is::NotDone;
        };
        let now = |g: &Graded| shown(control.id, &self.value(cx.stage, g, param)?);
        let Some(first) = all.first().and_then(now) else {
            let usual = usual(param).and_then(|v| shown(control.id, &v));
            return Is::Idle(usual);
        };
        match all[1..].iter().all(|g| now(g).as_ref() == Some(&first)) {
            true => Is::Now(first),
            false => Is::Mixed,
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Value, step: Step) {
        if control.id == "clear_effect" {
            let own = self.graded(cx.stage).into_iter();
            let own: Vec<_> = own.filter_map(|g| g.effect).collect();
            cx.invoke_with("effect.remove", json!({ "effects": own }));
            return;
        }
        if let Some((param, value)) = known(PARAMS, control.id).zip(meant(&value)) {
            self.write(cx, vec![(param, value)], step);
        }
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        if control.id == "reset_basic" {
            let all = reset_targets(RESET).iter();
            let all = all.filter_map(|id| Some((*id, usual(*id)?)));
            self.write(cx, all.collect(), Step::Done);
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        let Some(param) = known(AREAS, part.id) else {
            let habits = self.session.lock().habits;
            return still::own(ui, habits, part);
        };
        let all = self.graded(cx.stage);
        let first = all.first().cloned();
        let read = |id: u32| match &first {
            Some(first) => self.value(cx.stage, first, id),
            None => usual(id),
        };
        // (They are drawn for the rows of Effect Controls: beside the names, which are above them
        // here.)
        let at = ui.max_rect();
        let place = at.with_min_x(at.left() - AREA_INSET + 8.0);
        let build = egui::UiBuilder::new().max_rect(place);
        let mut inside = ui.new_child(build);
        if first.is_none() {
            inside.disable();
        }
        inside.set_clip_rect(ui.clip_rect());
        let edits = area(&mut inside, ui.id().with(part.id), param, &read);
        ui.advance_cursor_after_rect(inside.min_rect());
        let mut done = Vec::new();
        for (id, edit) in edits {
            match edit {
                Edit::None | Edit::Typing => {}
                Edit::Cancel => self.write(cx, Vec::new(), Step::Back),
                Edit::Live(value) => self.write(cx, vec![(id, value)], Step::Going),
                Edit::Commit(value) => done.push((id, value)),
            }
        }
        if !done.is_empty() {
            self.write(cx, done, Step::Done);
        }
        true
    }

    fn rows(&self, _: &PanelContext<'_>, part: &Part) -> usize {
        still::rows(part).len()
    }

    fn row(&self, _: &PanelContext<'_>, part: &Part, i: usize) -> Row {
        still::rows(part).swap_remove(i)
    }
}

/// The parameters are there that the panel is of.
#[cfg(test)]
pub(crate) fn wrong() -> Vec<String> {
    let def = bae_effects::get(EFFECT).unwrap().def();
    let window = crate::windows::table(PANEL);
    let mut wrong = Vec::new();
    for (id, param) in PARAMS.iter().chain(AREAS) {
        if window.part(id).is_none() {
            wrong.push(format!("no control {id}"));
        }
        if def.param(*param).is_none() {
            wrong.push(format!("no parameter {param}"));
        }
    }
    for (id, param) in PARAMS {
        let usual = def.param(*param).and_then(|p| p.default.clone());
        if usual.as_ref().and_then(|v| shown(id, v)).is_none() {
            wrong.push(format!("{id}: {usual:?}"));
        }
    }
    wrong
}
