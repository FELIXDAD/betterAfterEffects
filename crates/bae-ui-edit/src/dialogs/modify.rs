//! Modify Clip: which channels of a sound its clips play, what is made of the file (rate, pixels,
//! what is transparent), and the timecode it begins with. Only what is another one afterwards is
//! written, all in one step. How the window opens is in the reference; what several items have
//! in common was not measured: it is about the first of them, and written to all.

use bae_edit::query::{self, TrackKind};
use bae_edit::{Timeline, query::Clip};
use bae_model::{FrameRate, PrimPath, PrimType, Stage, Time, UNDO_GROUP, UndoGroup, Value as Of};
use bae_ui::{Invocation, PanelContext, tr};
use bae_ui_panels::table::{Cell, Listed, Part, Row, Value, Values};
use serde_json::{Value as Json, json};

use super::Said;
use crate::session::EditSession;
use crate::timecode::{timecode, typed};

pub(crate) const MODIFY: &str = "edit.modify";
pub(crate) const MODIFIED: &str = "edit.modified";
pub(crate) const WINDOW: &str = "pr.modify";

const FIRST_FRAME: &str = "timecode:start_frame";

/// Which channel of the file is on the left and which on the right, as values of the dialog.
const SIDES: [&str; 2] = ["left", "right"];

/// What the window is about while it is open.
#[derive(Default)]
pub(super) struct About {
    items: Vec<PrimPath>,
    /// The sounds that are selected.
    clips: Vec<PrimPath>,
    rate: Option<FrameRate>,
    /// How far into the item the source monitor is.
    now: Time,
    first: Values,
}

/// Opens the window at one of its pages, if there is something it could be about.
pub(crate) fn open(session: &mut EditSession, cx: &mut PanelContext<'_>, params: &Json) {
    let in_project = cx.panel.kind() == "edit_project";
    let items = crate::media::meant(session, cx.stage, in_project);
    if items.is_empty() {
        return cx.notice("No footage is selected.");
    }
    let page = params["page"].as_f64().unwrap_or(0.0);
    session.modifies = Some((page, items));
    cx.invoke(WINDOW);
}

fn channels(stage: &Stage, clip: &PrimPath) -> [f64; 2] {
    match stage
        .prim(clip)
        .and_then(|v| v.value("source_channels").cloned())
    {
        Some(Of::FloatList(all)) if !all.is_empty() => [all[0], *all.get(1).unwrap_or(&all[0])],
        _ => [0.0, 1.0],
    }
}

impl About {
    pub fn opens(&mut self, stage: &Stage, session: &mut EditSession, values: &mut Values) {
        let Some((page, items)) = session.modifies.take() else {
            return;
        };
        let Some(view) = items.first().and_then(|i| stage.prim(i)) else {
            return;
        };
        let item = items[0].clone();
        let source = session.source.as_ref().map(|s| s.lock());
        let open = source.filter(|s| s.active.as_ref() == Some(&item));
        self.now = open.map_or(Time::ZERO, |s| s.playhead());
        let own = |c: &&PrimPath| {
            let t = session.timeline();
            t.is_some_and(|t| t.clip(c).is_some_and(|(i, _)| is_sound(t, i)))
        };
        let chosen = session.chosen();
        self.clips = chosen.iter().filter(own).cloned().collect();
        let rate = match view.value("frame_rate") {
            Some(Of::FrameRate(rate)) => Some(*rate),
            _ => None,
        };
        self.rate = rate;
        let text = |v: &str| Value::Text(v.to_owned());
        let word = |attr: &str| view.value(attr).and_then(Of::as_str).unwrap_or_default();
        let assumed = view.value(bae_model::asset::attrs::FRAME_RATE).is_some();
        let aspect = view.value("pixel_aspect").and_then(Of::as_f64);
        let aspect = aspect.unwrap_or(1.0);
        let alpha = word("alpha_mode");
        let inverted = view.value("invert_alpha").and_then(Of::as_bool);
        let [left, right] = match self.clips.first() {
            Some(clip) => channels(stage, clip),
            None => [0.0, 1.0],
        };
        let start = Timeline::read(stage, &item).map(|t| t.sequence.start_timecode);
        let shown = rate.unwrap_or(FrameRate::FPS_25);
        values.extend([
            ("page", Value::Number(page)),
            (
                "format",
                text(if left == right { "mono" } else { "stereo" }),
            ),
            (SIDES[0], Value::Number(left)),
            (SIDES[1], Value::Number(right)),
            ("rate_from", text(if assumed { "assume" } else { "file" })),
            (
                "rate",
                Value::Number((shown.as_f64() * 1000.0).round() / 1000.0),
            ),
            (
                "pixels_from",
                text(if aspect == 1.0 { "file" } else { "conform" }),
            ),
            ("ignore_alpha", Value::On(alpha == "ignore")),
            ("premultiplied", Value::On(alpha == "premultiplied")),
            ("invert_alpha", Value::On(inverted == Some(true))),
            (
                "timecode",
                Value::Text(timecode(shown, start.unwrap_or_default())),
            ),
            ("set_at", text("beginning")),
        ]);
        self.items = items;
        self.first = values.clone();
    }

    /// What goes into [`MODIFIED`].
    pub fn runs(&self, said: &Said<'_>) -> Option<Json> {
        if self.items.is_empty() {
            return None;
        }
        let new = |id: &str| self.first.get(id).map(Value::json).as_ref() != said.0.get(id);
        let mut footage = json!({});
        if new("rate_from") || new("rate") {
            match said.text("rate_from") {
                "assume" => footage["frame_rate"] = json!(said.number("rate").max(1.0)),
                _ => footage["use_file_frame_rate"] = json!(true),
            }
        }
        if new("pixels_from") {
            footage["pixel_aspect"] = json!(1.0);
        }
        if new("ignore_alpha") || new("premultiplied") {
            footage["alpha_mode"] = json!(match () {
                () if said.on("ignore_alpha") => "ignore",
                () if said.on("premultiplied") => "premultiplied",
                () => "straight",
            });
        }
        if new("invert_alpha") {
            footage["invert_alpha"] = json!(said.on("invert_alpha"));
        }
        let mut out = json!({"items": self.items, "footage": footage});
        if new("timecode") || said.text("set_at") == "current" {
            let rate = self.rate?;
            let first = typed(rate, said.text("timecode"), Time::ZERO, Time::ZERO)?;
            let first = match said.text("set_at") {
                "current" => first - self.now,
                _ => first,
            };
            out["first_frame"] = json!(rate.time_to_frame(first.max(Time::ZERO)));
        }
        if new("format") || SIDES.iter().any(|side| new(side)) {
            let [left, right] = SIDES.map(|side| said.number(side));
            out["channels"] = match said.text("format") {
                "mono" => json!([left]),
                _ => json!([left, right]),
            };
            out["clips"] = json!(self.clips);
            out["matching"] = json!(said.on("matching"));
        }
        Some(out)
    }
}

fn is_sound(t: &Timeline, track: usize) -> bool {
    t.tracks[track].info.kind == TrackKind::Audio
}

/// The list of what is heard on which side.
pub(super) fn is_matrix(part: &Part) -> bool {
    part.id == "matrix"
}

fn is_mono(values: &Values) -> bool {
    values.get("format").and_then(Value::text) == Some("mono")
}

pub(super) fn rows(values: &Values) -> usize {
    if is_mono(values) { 1 } else { 2 }
}

pub(super) fn row(i: usize, values: &Values) -> Row {
    let own = values.get(SIDES[i.min(1)]).and_then(Value::number);
    let own = own.unwrap_or(i as f64);
    let name = match (is_mono(values), i) {
        (true, _) => "Mono",
        (_, 0) => "Left",
        _ => "Right",
    };
    Row {
        id: SIDES[i.min(1)].to_owned(),
        cells: vec![tr(name).into(), Cell::On(own == 0.0), Cell::On(own == 1.0)],
        ..Row::default()
    }
}

/// (A side always has one: what is turned on is it, and nothing is turned off.)
pub(super) fn listed(did: &Listed, values: &mut Values) {
    if let Listed::Switch {
        row,
        column,
        on: true,
    } = did
        && let Some(side) = SIDES.into_iter().find(|side| side == row)
    {
        let channel = if *column == "r" { 1.0 } else { 0.0 };
        values.insert(side, Value::Number(channel));
    }
}

/// Every sound that plays one of these, in all sequences.
fn matching(stage: &Stage, items: &[PrimPath]) -> Vec<PrimPath> {
    let sequences = stage.prims_of(&PrimType::SEQUENCE);
    let all = sequences.iter().filter_map(|s| Timeline::read(stage, s));
    let own = all.flat_map(|t| {
        let is = |c: &Clip| {
            let source = c.source.as_ref();
            source.is_some_and(|s| items.contains(&query::whole(stage, s)))
        };
        let sounds = t.clips().filter(|(i, c)| is_sound(&t, *i) && is(c));
        sounds.map(|(_, c)| c.path.clone()).collect::<Vec<_>>()
    });
    own.collect()
}

/// Writes what the window said.
pub(crate) fn apply(cx: &mut PanelContext<'_>, params: &Json) {
    let paths = |key: &str| -> Vec<PrimPath> {
        let all = params[key].as_array().into_iter().flatten();
        let all = all.filter_map(|p| PrimPath::new(p.as_str()?).ok());
        all.collect()
    };
    let items = paths("items");
    let mut all = Vec::new();
    if params["footage"].as_object().is_some_and(|o| !o.is_empty()) {
        let mut footage = params["footage"].clone();
        footage["items"] = json!(items);
        all.push(Invocation::with_params("footage.interpret", footage));
    }
    let mut edits = Vec::new();
    let mut edit = |path: &PrimPath, attr: &str, value: Of| {
        edits.push(json!({"path": path, "attr": attr, "time": Time::ZERO, "value": value}));
    };
    if let Some(first) = params["first_frame"].as_i64() {
        for item in &items {
            edit(item, FIRST_FRAME, Of::Int(first));
        }
    }
    if let Some(own) = params["channels"].as_array() {
        let own: Vec<f64> = own.iter().filter_map(Json::as_f64).collect();
        let clips = match params["matching"] == json!(true) {
            true => matching(cx.stage, &items),
            false => paths("clips"),
        };
        for clip in &clips {
            edit(clip, "source_channels", Of::FloatList(own.clone()));
        }
    }
    if !edits.is_empty() {
        let params = json!({ "edits": edits });
        all.push(Invocation::with_params("attr.set_many", params));
    }
    let group = UndoGroup::new();
    for mut inv in all {
        inv.params[UNDO_GROUP] = json!(group);
        cx.invoke_with(&inv.id, inv.params);
    }
}
