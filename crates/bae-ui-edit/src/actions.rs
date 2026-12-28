//! What keys, menus and buttons of the workspace do that is no command of `bae-edit`: the
//! tool, the playhead, the selection, how the timeline is looked at; and the commands on
//! what is selected.

use std::collections::BTreeSet;

use bae_app::AppBuilder;
use bae_edit::query::{self, Clip, TrackKind};
use bae_edit::{Edge, Fit, Timeline, Trim, points_of, three_points, wants_fit};
use bae_model::{PrimPath, Stage, Time};
use bae_ui::action::ids;
use bae_ui::{ActionHandler, ActionInfo, CommandVariant, Invocation, PanelContext};
use serde_json::{Value, json};

use crate::arrange;
use crate::captions;
use crate::dialogs;
use crate::dialogs::modify;
use crate::effects;
use crate::export;
use crate::habits::Habits;
use crate::markers;
use crate::media;
use crate::monitor::{self, COMPARE, cut_of};
use crate::prefs;
use crate::project;
use crate::session::{Deck, EditSession, Points, SharedEdit, Tool};
use crate::steps;
use crate::subclips;
use crate::sync;
use crate::templates;
use crate::timeline::speeds::without_point;
use crate::timeline::{HIGH, LARGE, LOW, ROW, fit, look_at};
use crate::took::Took;

pub(crate) const TOOL: &str = "edit.tool";
pub(crate) const GO: &str = "edit.go";
pub(crate) const STEP: &str = "edit.step";
pub(crate) const PLAY: &str = "edit.play";
const SHUTTLE: &str = "edit.shuttle";
pub(crate) const PLAY_MARKED: &str = "edit.play_in_to_out";
pub(crate) const LOOP: &str = "edit.loop";
pub(crate) const MARK: &str = "edit.mark";
const CLEAR_MARKS: &str = "edit.clear_marks";
pub(crate) const IMPORT: &str = "edit.import";
pub(crate) const INSERT: &str = "edit.insert";
pub(crate) const OVERWRITE: &str = "edit.overwrite";
pub(crate) const MARKER: &str = "edit.marker";
const TRANSITION: &str = "edit.transition";
const TARGET: &str = "edit.target";
const PATCH: &str = "edit.patch";
const HEIGHT: &str = "edit.track_height";
const ZOOM_IN: &str = "edit.zoom_in";
const ZOOM_OUT: &str = "edit.zoom_out";
const ZOOM_FIT: &str = "edit.zoom_fit";
const SNAP: &str = "edit.snap";
pub(crate) const SELECT_ALL: &str = "edit.select_all";
pub(crate) const DESELECT: &str = "edit.deselect_all";
const SELECT_HERE: &str = "edit.select_at_playhead";
const SELECT_NEXT: &str = "edit.select_next";
pub(crate) const CLEAR: &str = "edit.clear";
const GAP: &str = "edit.go_to_gap";
const CLOSE_GAP: &str = "edit.close_gap";
const RIPPLE_DELETE: &str = "edit.ripple_delete";
pub(crate) const CUT: &str = "edit.cut";
pub(crate) const COPY: &str = "edit.copy";
pub(crate) const PASTE: &str = "edit.paste";
const ENABLE: &str = "edit.enable";
const ADD_EDIT: &str = "edit.add_edit";
const LINK: &str = "edit.link";
const GROUP: &str = "edit.group";
const TRIM: &str = "edit.trim";
const TRIM_BY: &str = "edit.trim_by";
const TRIM_TYPE: &str = "edit.trim_type";
const SHOW: &str = "timeline.show";
/// Where problems are told.
const ISSUES: &str = "https://github.com/FELIXDAD/betterAfterEffects/issues/new";
/// `{"what": "logs" | "feedback"}`: what helps when something goes wrong.
const HELP: &str = "edit.help";
/// Which line a clip shows: `{"of": "speed" | "opacity"}`.
pub(crate) const CLIP_LINE: &str = "edit.clip_line";
const JOIN: &str = "edit.join";
const LIFT: &str = "edit.lift";
const TO_PLAYHEAD: &str = "edit.trim_to_playhead";
const EXTEND: &str = "edit.extend_edit";
const MATCH_FRAME: &str = "edit.match_frame";
pub(crate) const NEW_BIN: &str = "edit.new_bin";
/// What is selected in the project once more, or as a sequence.
pub(crate) const DUPLICATE: &str = "edit.duplicate";
pub(crate) const SEQUENCE_OF: &str = "edit.sequence_from_clip";
/// Out of the project with what nothing uses, or with what is there more than once.
pub(crate) const CLEAN: &str = "edit.clean";
const LINKED: &str = "edit.linked";
const MARKERS_ALONG: &str = "edit.markers_along";
const FOLLOW: &str = "edit.follow";
const SELECT_LABEL: &str = "edit.select_label_group";
const SELECT_MATCHING: &str = "edit.select_matching";
pub(crate) const CLIP_SET: &str = "edit.clip_set";
const REVEAL: &str = "edit.reveal";
const NUDGE: &str = "edit.nudge";
const NEST: &str = "edit.nest";
/// What is selected in the project onto the tracks, as the window says.
pub(crate) const AUTOMATE: &str = "edit.automate";
/// A multi-camera clip shows another camera; all of them are seen; what is chosen while it plays
/// cuts; it is one or not; it is the footage of the one it shows.
pub(crate) const CAMERA: &str = "edit.camera";
const CAMERAS: &str = "edit.multicam_view";
/// What was rendered shows again what it was made of.
const RESTORE: &str = "edit.restore_rendered";
const RECORDS: &str = "edit.multicam_record";
const MULTICAM: &str = "edit.multicam_on";
const FLATTEN: &str = "edit.flatten";
const HOLD: &str = "edit.hold_frame";
/// The selected clips become a comp, shown in their place.
pub(crate) const TO_COMP: &str = "edit.to_comp";
/// What a clip shows is opened where such things are made.
pub(crate) const OPEN_ORIGINAL: &str = "edit.open_original";
/// How a picture that is not as large as the sequence is in it.
pub(crate) const FIT_FRAME: &str = "edit.fit_frame";
const REPLACE: &str = "edit.replace";
const SUBSEQUENCE: &str = "edit.subsequence";
/// Text in the sequence.
const GRAPHIC: &str = "edit.graphic";
/// How long a segment is that goes in.
const HELD: Time = Time(2 * Time::FLICKS_PER_SECOND);

/// What [`CLIP_SET`] gives an attribute: one of its words, or a number.
pub(crate) fn set_to(params: &Value) -> bae_model::Value {
    match &params["to"] {
        Value::Number(n) => bae_model::Value::Int(n.as_i64().unwrap_or(0)),
        to => bae_model::Value::Enum(to.as_str().unwrap_or_default().to_owned()),
    }
}

pub(crate) fn register(app: &mut AppBuilder, habits: &Habits) {
    let owner = app.current_owner();
    app.registry::<ActionInfo>().batch(|tx| {
        for (id, title) in habits.actions {
            let known = tx.register(owner.clone(), *id, ActionInfo::new(*title));
            debug_assert!(known.is_ok(), "{id}");
        }
    });
    app.registry::<CommandVariant>().batch(|tx| {
        for (n, (command, params, title)) in habits.doings().enumerate() {
            let id = format!("{command}.{n}");
            let known = tx.register(
                owner.clone(),
                id,
                CommandVariant::new(command, params, title),
            );
            debug_assert!(known.is_ok(), "{title}");
        }
    });
}

fn queue() -> egui::Id {
    egui::Id::new("bae-ui-edit.later")
}

/// Runs a command when the panel has drawn: from where there is no context for it.
pub(crate) fn later(ctx: &egui::Context, id: &str, params: Value) {
    let one = (id.to_owned(), params);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<(String, Value)>>(queue())
            .push(one);
    });
}

pub(crate) fn flush(ctx: &egui::Context, cx: &mut PanelContext<'_>) {
    let all = ctx
        .data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<Vec<(String, Value)>>(queue())));
    for (id, params) in all {
        cx.invoke_with(&id, params);
    }
}

/// The same wherever one is: also in panels that know nothing of these.
pub(crate) struct Everywhere(pub SharedEdit);

impl ActionHandler for Everywhere {
    fn actions(&self) -> Vec<String> {
        let all = self.0.lock().habits.actions;
        all.iter().map(|(id, _)| (*id).to_owned()).collect()
    }

    fn workspace(&self) -> Option<&str> {
        Some(self.0.lock().habits.workspace.0)
    }

    fn handle(&self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        run(&self.0, action, cx)
    }
}

/// Does `action` if it is one of these. `false`: it is not.
pub(crate) fn run(shared: &SharedEdit, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
    let mut session = shared.lock();
    let habits = session.habits;
    if !habits.actions.iter().any(|(id, _)| *id == action.id) {
        return false;
    }
    if action.id == IMPORT {
        // (The window that asks waits for the user: nothing is held meanwhile.)
        drop(session);
        project::ask(shared, cx);
        return true;
    }
    if action.id == NEW_BIN {
        drop(session);
        project::new_bin(shared, cx, action.params["with"] == "selection");
        return true;
    }
    if let DUPLICATE | SEQUENCE_OF | CLEAN = action.id.as_str() {
        session.sync(cx.stage);
        project::run(&mut session, cx, &action.id, &action.params);
        return true;
    }
    if let subclips::MAKE | subclips::EDIT = action.id.as_str() {
        session.sync(cx.stage);
        subclips::run(&mut session, cx, &action.id);
        return true;
    }
    if let sync::MULTICAM | sync::SYNCHRONIZE = action.id.as_str() {
        drop(session);
        sync::run(shared, cx, &action.id, &action.params);
        return true;
    }
    if let media::LINK | media::REPLACE = action.id.as_str() {
        drop(session);
        media::run(shared, cx, &action.id);
        return true;
    }
    if action.id == media::FIND {
        session.sync(cx.stage);
        media::find(&mut session, cx, &action.params);
        return true;
    }
    if let export::FRAME
    | export::PROXIES
    | export::SHOTS
    | export::RENDER
    | export::EXTRACT
    | export::TRACK = action.id.as_str()
    {
        drop(session);
        export::other(shared, cx, &action.id, &action.params);
        return true;
    }
    if action.id == templates::USE {
        drop(session);
        templates::run(shared, cx);
        return true;
    }
    if let prefs::OPEN | prefs::SET = action.id.as_str() {
        match action.id == prefs::OPEN {
            true => prefs::open(&mut session.page_of_prefs, cx, &action.params),
            false => prefs::set(cx, &action.params),
        }
        return true;
    }
    if let modify::MODIFY | modify::MODIFIED = action.id.as_str() {
        session.sync(cx.stage);
        match action.id == modify::MODIFY {
            true => modify::open(&mut session, cx, &action.params),
            false => modify::apply(cx, &action.params),
        }
        return true;
    }
    if action.id == HELP {
        drop(session);
        match action.params.get("what").and_then(Value::as_str) {
            Some("logs") => match cx.resources.get::<bae_platform::AppDirs>() {
                Some(dirs) => bae_platform::open(&dirs.logs),
                None => cx.notice("There are no log files."),
            },
            _ => bae_platform::open(std::path::Path::new(ISSUES)),
        }
        return true;
    }
    if action.id == effects::SAVE_PRESET {
        session.sync(cx.stage);
        effects::save_preset(&session, &action.params, cx);
        return true;
    }
    if action.id == arrange::ARRANGE {
        session.sync(cx.stage);
        arrange::run(&mut session, cx, &action.params);
        return true;
    }
    if action.id == AUTOMATE {
        session.sync(cx.stage);
        project::automate(&mut session, cx, &action.params);
        return true;
    }
    if action.id == export::EXCHANGE {
        drop(session);
        export::exchange(shared, cx, &action.params);
        return true;
    }
    if action.id == captions::CAPTION {
        drop(session);
        captions::run(shared, cx, &action.params);
        return true;
    }
    session.sync(cx.stage);
    if steps::run(&mut session, cx, &action.id, &action.params) {
        return true;
    }
    let params = &action.params;
    let word = |key: &str| params.get(key).and_then(Value::as_str);
    let number = |key: &str| params.get(key).and_then(Value::as_i64).unwrap_or(0);
    if let Some(what) = action.id.strip_prefix("monitor.") {
        if what == "channel" {
            // (One picture again: these are modes of one list.)
            (session.cameras, session.compare) = (false, None);
        }
        if !session.show.set(&action.id, monitor::to(params)) {
            monitor::change_guides(&session, cx, what, params);
        }
        return true;
    }
    let Some(sequence) = session.active.clone() else {
        return true;
    };
    let chosen = session.chosen();
    let frame = session
        .timeline()
        .map(|t| t.sequence.frame_rate.frame_duration());
    match action.id.as_str() {
        TOOL => {
            if let Some(tool) = word("tool").and_then(Tool::of) {
                session.tool = tool;
            }
        }
        GO => {
            let end = session.timeline().map(|t| t.duration());
            let every = params.get("all").and_then(Value::as_bool) == Some(true);
            let to = match word("to") {
                Some("start") => Some(Time::ZERO),
                Some("end") => end,
                Some("previous") => session.next_edit(true, every),
                Some("in") => session.marked().map(|r| r.start),
                // (On the last frame of it.)
                Some("out") => session
                    .marked()
                    .map(|r| (r.end - frame.unwrap_or_default()).max(r.start)),
                // Of what is selected, its last frame too (PR-TIMELINE-090 to 096).
                Some(what @ ("clip_start" | "clip_end")) => {
                    let t = session.timeline();
                    let own = chosen.iter().filter_map(|c| Some(t?.clip(c)?.1.place));
                    match what {
                        "clip_start" => own.map(|p| p.start()).min(),
                        _ => own.map(|p| p.end() - frame.unwrap_or_default()).max(),
                    }
                }
                _ => session.next_edit(false, every),
            };
            if let Some(to) = to {
                session.go_to(to);
            }
        }
        GAP => {
            // To where one begins (PR-TIMELINE-163 to 168).
            let now = session.playhead();
            let targets = session.targets();
            let on_track = params.get("track").and_then(Value::as_bool) == Some(true);
            let gaps = session.timeline().map(|t| {
                t.gaps(|t| !on_track || targets.is_empty() || targets.contains(&t.info.path))
            });
            let starts = gaps.into_iter().flatten().map(|g| g.start);
            let to = match word("to") {
                Some("previous") => starts.filter(|t| *t < now).max(),
                _ => starts.filter(|t| *t > now).min(),
            };
            if let Some(to) = to {
                session.go_to(to);
            }
        }
        CLOSE_GAP => cx.invoke_with("gap.close", session.along(json!({ "sequence": sequence }))),
        STEP => {
            let many = session.prefs.number("many") as i64;
            session.step(number("frames") + number("many") * many);
        }
        PLAY => match session.plays() {
            Some(_) => session.stop(),
            None => session.play(1.0),
        },
        // (A key that is held comes again and again: only the first time counts.)
        SHUTTLE if session.held[(number("by").signum() + 1) as usize] => {}
        SHUTTLE if session.held[1] => session.creep(number("by") > 0),
        SHUTTLE => {
            // Each press one step further that way; back through once against it.
            let (forwards, back) = habits.shuttle;
            let back = back.iter().rev().map(|s| -s);
            let speeds: Vec<f64> = back.chain(forwards.iter().copied()).collect();
            let known = |s| speeds.iter().position(|x| *x == s);
            let (by, now) = (number("by"), session.plays().and_then(known));
            let to = match (by, now) {
                (0, _) => None,
                (_, None) => Some(if by > 0 { 1.0 } else { -1.0 }),
                (_, Some(i)) => {
                    let next = i.saturating_add_signed(by.signum() as isize);
                    speeds.get(next).copied()
                }
            };
            match to.or_else(|| session.plays().filter(|_| by != 0)) {
                Some(speed) if Some(speed) != session.plays() => session.play(speed),
                Some(_) => {}
                None => session.stop(),
            }
        }
        PLAY_MARKED => session.play_marked(),
        LOOP => session.repeat = !session.repeat,
        MARK | CLEAR_MARKS => {
            let (from, to) = session.marks();
            let now = session.playhead();
            let after = now + frame.unwrap_or_default();
            let what = word("what");
            // The frame at the playhead is the last one of it; an end on the wrong side of
            // the other takes that away.
            let new = match (action.id == MARK, what) {
                // What all of them have, where the playhead is (PR-TIMELINE-099, 106, 111, 123, 124).
                (true, Some("clip")) => {
                    let all = session.aimed(false).into_iter().flatten();
                    let here = all.map(|(_, c)| c.place).filter(|p| p.contains(now));
                    let here: Vec<_> = here.collect();
                    if here.is_empty() {
                        return true;
                    }
                    let from = here.iter().map(|p| p.start()).max();
                    (from, here.iter().map(|p| p.end()).min())
                }
                (true, Some("selection")) if chosen.is_empty() => {
                    cx.notice("No clip is selected.");
                    return true;
                }
                (true, Some("selection")) => {
                    let t = session.timeline();
                    let own = chosen.iter().filter_map(|c| Some(t?.clip(c)?.1.place));
                    let own: Vec<_> = own.collect();
                    let from = own.iter().map(|p| p.start()).min();
                    (from, own.iter().map(|p| p.end()).max())
                }
                (true, Some("in")) => (Some(now), to.filter(|to| *to > now)),
                (true, _) => (from.filter(|from| *from < after), Some(after)),
                (false, Some("in")) => (None, to),
                (false, Some("out")) => (from, None),
                (false, _) => (None, None),
            };
            if session.deck == Deck::Source {
                session.mark(new);
                return true;
            }
            let params = json!({"sequence": sequence, "from": new.0, "to": new.1});
            cx.invoke_with("sequence.mark", params);
        }
        ZOOM_IN | ZOOM_OUT => {
            // (Twice as large, the playhead in the middle as far as that goes: PR-TIMELINE-270 to
            // 274.)
            let times = if action.id == ZOOM_IN { 2.0 } else { 0.5 };
            if let Some(view) = session.view() {
                look_at(view, view.scale * times, view.playhead);
            }
        }
        ZOOM_FIT => {
            let long = session.timeline().map_or(Time::ZERO, |t| t.duration());
            if let Some(view) = session.view() {
                // (Pressed again it goes back; where it was zoomed since, it fits again:
                // PR-TIMELINE-275.)
                let (now, before) = ((view.scale, view.from), view.before_fit.take());
                fit(view, long, view.wide);
                match before {
                    Some(before) if now == (view.scale, view.from) => {
                        (view.scale, view.from) = before;
                    }
                    _ => view.before_fit = Some(now),
                }
            }
        }
        SNAP => session.snap = !session.snap,
        SHOW => {
            let what = word("what").unwrap_or_default();
            if let Some(on) = crate::timeline::shown(&mut session.shows, what) {
                *on = !*on;
            }
        }
        CLIP_LINE => {
            let speed = word("of") == Some("speed");
            for clip in chosen {
                match speed {
                    true => session.speeds.shown.insert(clip),
                    false => session.speeds.shown.remove(&clip),
                };
            }
        }
        CLEAR if session.speeds.point.is_some() => {
            if let Some(done) = without_point(cx.stage, &mut session) {
                cx.invoke_with(&done.id, done.params);
            }
        }
        SELECT_ALL => {
            session.selected = session.free().map(|(_, c)| c.path.clone()).collect();
        }
        DESELECT => {
            session.pick_fade(None);
        }
        SELECT_HERE => {
            let now = session.playhead();
            let free = |t: &bae_edit::Timeline, track: usize| !t.tracks[track].info.locked;
            let t = session.timeline();
            let all = session.aimed(false).into_iter().flatten();
            let here = all
                .filter(|(track, c)| c.place.contains(now) && t.is_some_and(|t| free(t, *track)));
            session.selected = here.map(|(_, c)| c.path.clone()).collect();
        }
        SELECT_NEXT => {
            // To where it begins; the one before is not the one the playhead is in, unless that
            // begins there (PR-TIMELINE-087 to 089, 108 and 116).
            let now = session.playhead();
            let all = || session.aimed(false).into_iter().flatten().map(|(_, c)| c);
            let to = match word("to") {
                Some("previous") => {
                    let here = all().filter(|c| c.place.contains(now));
                    let from = here.map(|c| c.place.start()).min().unwrap_or(now);
                    let before = all().filter(|c| c.place.end() <= from);
                    before.map(|c| c.place.start()).max()
                }
                _ => all().map(|c| c.place.start()).filter(|t| *t > now).min(),
            };
            let Some(to) = to else { return true };
            let there = all().filter(|c| c.place.start() == to);
            let there: Vec<_> = there.map(|c| c.path.clone()).collect();
            session.pick_fade(None);
            for clip in there {
                let with = session.with_all(&clip, false);
                session.selected.extend(with);
            }
            session.go_to(to);
        }
        SELECT_LABEL => {
            if let Some(t) = session.timeline() {
                let label = |c: &Clip| bae_edit::query::label(cx.stage, c);
                let own = chosen.iter().filter_map(|c| Some(label(t.clip(c)?.1)));
                let own: std::collections::HashSet<_> = own.collect();
                let all = t.tracks.iter().flat_map(|t| t.clips());
                let same = all.filter(|c| own.contains(&label(c)));
                session.selected = same.map(|c| c.path.clone()).collect();
            }
        }
        SELECT_MATCHING => {
            // (All that show the same source, whatever part of it: PR-PROJECT-171, 174 and 176.)
            if let Some(t) = session.timeline() {
                let of = |c: &PrimPath| t.clip(c)?.1.source.as_ref();
                let own: std::collections::HashSet<_> = chosen.iter().filter_map(of).collect();
                let is = |c: &&Clip| c.source.as_ref().is_some_and(|s| own.contains(s));
                let all = t.tracks.iter().flat_map(|t| t.clips()).filter(is);
                session.selected = all.map(|c| c.path.clone()).collect();
            }
        }
        INSERT | OVERWRITE => {
            let mode = match action.id == INSERT {
                true => "insert",
                false => "overwrite",
            };
            place(&mut session, mode, cx);
        }
        TRANSITION => {
            // (Both are one step to undo: PR-TIMELINE-295.)
            let group = bae_model::UndoGroup::new();
            for (sound, of) in [(false, "video"), (true, "audio")] {
                if word("of").is_some_and(|w| w != of) {
                    continue;
                }
                let ends = effects::meant(&session, sound, word("of").is_some());
                // (Both are asked for: what there is of them is enough.)
                if ends.is_empty() && word("of").is_none() {
                    continue;
                }
                let name = &session.fades[usize::from(sound)];
                let align = bae_edit::Align::Center;
                let long = session.fade_long(sound);
                effects::put_transition(name, &ends, long, (align, group), cx);
            }
        }
        MARKER => markers::run(&mut session, word("what").unwrap_or("add"), cx),
        TARGET | PATCH | HEIGHT => {
            let half = match word("of") {
                Some("video") => Some(0),
                Some("audio") => Some(1),
                _ => None,
            };
            tracks(&mut session, &action.id, half, number("by"));
        }
        CLEAR if let Some((clip, attr, at)) = session.key.take() => {
            let key = json!({"path": clip, "attr": attr, "time": at});
            cx.invoke_with("key.delete", json!({ "keys": [key] }));
        }
        CLEAR | RIPPLE_DELETE if session.fade().is_some() => {
            let gone: Vec<_> = session.fade().into_iter().collect();
            cx.invoke_with("transition.remove", json!({ "transitions": gone }));
        }
        CLEAR | RIPPLE_DELETE if let Some((track, gap)) = session.gap() => {
            let track = session
                .timeline()
                .map(|t| t.tracks[track].info.path.clone());
            let params = json!({"sequence": sequence, "track": track, "at": gap.start});
            cx.invoke_with("gap.close", session.along(params));
        }
        CLEAR | RIPPLE_DELETE if chosen.is_empty() => cx.notice("No clip is selected."),
        CLEAR | RIPPLE_DELETE => {
            let ripple = action.id == RIPPLE_DELETE;
            // (What is linked is selected with it: a picture alone goes alone, PR-TIMELINE-161.)
            let params = json!({"clips": chosen, "ripple": ripple, "linked": false});
            cx.invoke_with("clip.delete", session.along(params));
            // (To where they began, and there it stays when that is undone: PR-TIMELINE-303 to 306.)
            let began = session.timeline().and_then(|t| {
                let all = chosen.iter().filter_map(|c| Some(t.clip(c)?.1));
                all.map(|c| c.place.start()).min()
            });
            if let Some(began) = began.filter(|_| ripple) {
                session.go_to(began);
            }
        }
        CUT | COPY if let Some((clip, attr, at)) = session.key.clone() => {
            let keys = [bae_motion::KeyRef::new(clip, attr, at)];
            let t = session.timeline();
            session.took = t.and_then(|t| Took::keys(cx.stage, t, &keys));
            if action.id == CUT {
                session.key = None;
                cx.invoke_with("key.delete", json!({ "keys": keys }));
            }
        }
        CUT | COPY | ENABLE if chosen.is_empty() => cx.notice("No clip is selected."),
        CUT | COPY => {
            let t = session.timeline();
            let kept = t.map(|t| bae_edit::copied(cx.stage, t, &chosen));
            session.copied = kept.unwrap_or_default();
            session.took = None;
            if action.id == CUT {
                let params = json!({"clips": chosen, "linked": false});
                cx.invoke_with("clip.delete", params);
            }
        }
        PASTE if session.took.is_some() && chosen.is_empty() => {
            cx.notice("No clip is selected.");
        }
        PASTE if let Some(took) = &session.took => {
            // (Onto what is selected; the clips that were copied before are not meant any more.)
            let now = session.playhead();
            let t = session.timeline();
            let all = t.map(|t| took.on(cx.stage, t, &chosen, now, &session.effects));
            let all = all.unwrap_or_default();
            if all.is_empty() {
                cx.notice("The selected clips have nothing it could go to.");
            }
            for one in all {
                cx.invoke_with(&one.id, one.params);
            }
        }
        PASTE if session.copied.is_empty() => cx.notice("Nothing was copied."),
        PASTE => {
            // From the lowest track that is targeted on, else from the first.
            let targets = session.targets();
            let t = session.timeline();
            let lowest = |kind: TrackKind| {
                let mut own = t?.tracks.iter().map(|t| &t.info).filter(|i| i.kind == kind);
                let on = own.clone().find(|i| targets.contains(&i.path));
                on.or_else(|| own.next()).map(|i| i.path.clone())
            };
            let kinds = [TrackKind::Video, TrackKind::Audio, TrackKind::Caption];
            let [video, audio, caption] = kinds.map(lowest);
            let at = session.playhead();
            let insert = params.get("insert").and_then(Value::as_bool) == Some(true);
            let ends = session.copied.iter().map(|c| c.after + c.duration());
            let long = ends.max().unwrap_or_default();
            let params = json!({
                "sequence": sequence, "at": at, "clips": session.copied,
                "video": video, "audio": audio, "caption": caption,
                "mode": if insert { "insert" } else { "overwrite" },
            });
            cx.invoke_with("clip.paste", session.along(params));
            session.pasted(at, at + long);
            session.go_to(at + long);
        }
        ENABLE => {
            // All of them, unless all are.
            let t = session.timeline();
            let on = t.is_some_and(|t| {
                let mut all = chosen.iter().filter_map(|c| t.clip(c));
                all.any(|(_, c)| !c.enabled)
            });
            let value = json!(bae_model::Value::Bool(on));
            let one = |c| json!({"path": c, "attr": "enabled", "time": Time::ZERO, "value": value});
            let edits: Vec<_> = chosen.iter().map(one).collect();
            cx.invoke_with("attr.set_many", json!({ "edits": edits }));
        }
        ADD_EDIT => {
            // Of what is selected, else on the tracks that are targeted, and there alone; where
            // none is, on all of them (PR-TIMELINE-036, 109 and 117).
            let at = session.playhead();
            let mut params = json!({"sequence": sequence, "at": at, "linked": false});
            let every = action.params.get("all").and_then(Value::as_bool);
            if every != Some(true) {
                let mut tracks: BTreeSet<_> = match chosen.is_empty() {
                    true => session.targets().into_iter().collect(),
                    false => chosen.iter().filter_map(|c| c.parent()).collect(),
                };
                if !tracks.is_empty() {
                    let all = session.timeline().into_iter().flat_map(|t| &t.tracks);
                    let locked = all.filter(|t| t.info.locked);
                    locked.for_each(|t| _ = tracks.remove(&t.info.path));
                    params["tracks"] = json!(tracks);
                }
            }
            cx.invoke_with("clip.razor", params);
        }
        LINK if chosen.is_empty() => cx.notice("No clip is selected."),
        LINK => {
            let t = session.timeline();
            let on = t.is_some_and(|t| chosen.iter().any(|c| t.linked(c).len() < 2));
            let on = params.get("on").and_then(Value::as_bool).unwrap_or(on);
            cx.invoke_with("clip.link", json!({"clips": chosen, "on": on}));
        }
        LINKED => session.linked = !session.linked,
        MARKERS_ALONG => session.markers_along = !session.markers_along,
        FOLLOW => {
            session.follows = !session.follows;
            session.follow();
        }
        CLIP_SET | REVEAL if chosen.is_empty() => cx.notice("No clip is selected."),
        CLIP_SET => {
            let value = json!(set_to(params));
            let attr = &params["attr"];
            let one = |c| json!({"path": c, "attr": attr, "time": Time::ZERO, "value": value});
            let edits: Vec<_> = chosen.iter().map(one).collect();
            cx.invoke_with("attr.set_many", json!({ "edits": edits }));
        }
        REVEAL => {
            let t = session.timeline();
            let source = |c: &bae_model::PrimPath| t?.clip(c)?.1.source.clone();
            session.reveal = chosen.iter().find_map(source);
            cx.open_panel("edit_project");
        }
        NUDGE if chosen.is_empty() => cx.notice("No clip is selected."),
        NUDGE if number("up") == 0 => {
            // (Only what is selected: PR-TIMELINE-185.)
            let by = Time(frame.map_or(0, |f| f.0) * number("frames"));
            let params = json!({"clips": chosen, "by": by, "linked": false});
            cx.invoke_with("clip.move", params);
        }
        NUDGE => {
            // Up is up on the screen, for sounds too; the half that has no track there stays
            // (PR-TIMELINE-179 and 180).
            session.moves();
            let Some(t) = session.timeline() else {
                return true;
            };
            let group = bae_model::UndoGroup::new();
            let up = number("up");
            for (kind, up) in [(TrackKind::Video, up), (TrackKind::Audio, -up)] {
                let info = |c: &bae_model::PrimPath| Some(&t.tracks[t.clip(c)?.0].info);
                let own = |c: &&bae_model::PrimPath| info(c).is_some_and(|i| i.kind == kind);
                let own: Vec<_> = chosen.iter().filter(own).collect();
                let there = |c: &&bae_model::PrimPath| {
                    let to = info(c).map(|i| i.number as i64 + up);
                    let mut all = t.tracks.iter().map(|t| &t.info);
                    all.any(|i| i.kind == kind && Some(i.number as i64) == to && !i.locked)
                };
                if own.is_empty() || !own.iter().all(there) {
                    continue;
                }
                let mut params = json!({"clips": own, "up": up, "linked": false});
                params[bae_model::UNDO_GROUP] = json!(group);
                cx.invoke_with("clip.move", params);
            }
        }
        LIFT | TO_PLAYHEAD => {
            // From the in to the out point; or from the cut before the playhead to it, from it to
            // the next one. On the tracks that are targeted, on all where none is.
            let now = session.playhead();
            let lifts = action.id == LIFT;
            let marks = session.marks();
            let range = match (lifts, word("side")) {
                (true, _) => match marks {
                    (None, None) => None,
                    _ => session.marked().map(|r| (r.start, r.end)),
                },
                (_, Some("head")) => {
                    let all = session
                        .aimed(false)
                        .into_iter()
                        .flatten()
                        .map(|(_, c)| c.place);
                    let over = all.filter(|p| p.start() < now && now < p.end());
                    over.map(|p| p.start()).max().map(|from| (from, now))
                }
                _ => {
                    let all = session
                        .aimed(false)
                        .into_iter()
                        .flatten()
                        .map(|(_, c)| c.place);
                    let over = all.filter(|p| p.start() <= now && now < p.end());
                    over.map(|p| p.end()).min().map(|to| (now, to))
                }
            };
            let Some((from, to)) = range else {
                if lifts {
                    cx.notice("There are no in and out points.");
                }
                return true;
            };
            let mut tracks = session.targets();
            if tracks.is_empty() {
                let all = session.timeline().into_iter().flat_map(|t| &t.tracks);
                tracks = all.map(|t| t.info.path.clone()).collect();
            }
            let close = params.get("close").and_then(Value::as_bool) == Some(true);
            let params = json!({
                "sequence": sequence, "from": from, "to": to, "tracks": tracks,
                "close": close, "clear_marks": lifts,
            });
            cx.invoke_with("sequence.remove_range", session.along(params));
            // (What was before it is there now.)
            if lifts || (close && from < now) {
                session.go_to(from);
            }
        }
        EXTEND => {
            // The cut that is selected, or the one before or behind the playhead, comes to it.
            let now = session.playhead();
            let back = match word("to") {
                Some("previous") => Some(true),
                Some("next") => Some(false),
                _ => None,
            };
            if let Some(back) = back {
                let Some(cut) = session.next_edit(back, false) else {
                    return true;
                };
                let points = points_at(&session, cut);
                session.pick_fade(None);
                session.points = points;
            }
            let points = session.points.clone();
            let cut = session.timeline().zip(points.as_ref());
            let cut = cut.and_then(|(t, points)| cut_of(t, points));
            let Some((cut, points)) = cut.zip(points) else {
                cx.notice("No edit point is selected.");
                return true;
            };
            if cut != now {
                match blocked(&session, cx.stage, &points, now - cut) {
                    Some(why) => cx.notice(why),
                    None => cx.invoke_with("clip.trim", session.along(trim(&points, now - cut))),
                }
            }
        }
        MATCH_FRAME if word("to") == Some("sequence") => {
            // The next place after the playhead where the picture of the source monitor is in the
            // sequence, else the first (PR-SOURCE-MONITOR-328 and 329).
            let source = session.source.clone();
            let looked = source.map(|s| {
                let source = s.lock();
                (source.active.clone(), source.playhead())
            });
            let Some((Some(item), at)) = looked else {
                return true;
            };
            let frame = frame.unwrap_or_default();
            let all = session.timeline().into_iter().flat_map(|t| t.clips());
            let own = all
                .filter(|(_, c)| c.source.as_ref() == Some(&item))
                .map(|(_, c)| c.place);
            let there = own.filter(|p| {
                let (from, to) = p.source_range(frame);
                from <= at && at < to
            });
            let there: Vec<_> = there.map(|p| p.time_of(at)).collect();
            let now = session.playhead();
            let next = there.iter().filter(|t| **t > now).min();
            match next.or(there.iter().min()) {
                Some(to) => session.go_to(*to),
                None => cx.notice("What is in the source monitor is not in the sequence."),
            }
        }
        MATCH_FRAME => {
            // What the highest targeted track shows at the playhead, in the source monitor.
            let now = session.playhead();
            let all = session.aimed(false).into_iter().flatten();
            let here = all.filter(|(_, c)| c.place.contains(now));
            let kind = |t: usize| Some(session.timeline()?.tracks[t].info.kind);
            let best = here.max_by_key(|(t, _)| (kind(*t) == Some(TrackKind::Video), *t));
            let (Some((_, clip)), Some(source)) = (best, session.source.clone()) else {
                return true;
            };
            if let Some(item) = &clip.source {
                let mut source = source.lock();
                source.show(item);
                let frame = frame.unwrap_or_default();
                let (from, to) = clip.place.source_range(frame);
                source.mark((Some(from), Some(to)));
                source.look_at(clip.shows(now, frame));
                cx.open_panel("edit_source");
            }
        }
        TRIM if session.trims.is_some() => session.trims = None,
        TRIM => {
            // The cut nearest to the playhead, with the playhead on it (PR-PROGRAM-MONITOR-601).
            let now = session.playhead();
            let far = |t: &Time| (*t - now).0.abs();
            let all = session
                .aimed(false)
                .into_iter()
                .flatten()
                .map(|(_, c)| c.place);
            let ends = all.flat_map(|p| [p.start(), p.end()]);
            let Some(cut) = ends.min_by_key(far) else {
                return true;
            };
            let points = points_at(&session, cut);
            session.pick_fade(None);
            session.points = points;
            session.trims = Some(cut);
            session.go_to(cut);
            cx.open_panel("edit_program");
        }
        TRIM_TYPE => {
            // Regular, ripple, roll, and again. (That there is such a key is known; in which
            // order, and which side is left after rolling, was not measured.)
            let points = session.points.clone();
            let cut = session.timeline().zip(points.as_ref());
            let cut = cut.and_then(|(t, points)| cut_of(t, points));
            let (Some(points), Some(cut)) = (points, cut) else {
                cx.notice("No edit point is selected.");
                return true;
            };
            let tracks: BTreeSet<_> = points.ends.iter().filter_map(|e| e.0.parent()).collect();
            let all = session.timeline().into_iter().flat_map(|t| t.clips());
            let all = all.filter(|(_, c)| c.path.parent().is_some_and(|p| tracks.contains(&p)));
            let both = all.flat_map(|(_, c)| {
                let own = [(c.place.end(), Edge::Out), (c.place.start(), Edge::In)];
                let here = own.into_iter().filter(|(at, _)| *at == cut);
                here.map(|(_, edge)| (c.path.clone(), edge))
            });
            let both: Vec<_> = both.collect();
            let has = |edge| both.iter().any(|e| e.1 == edge);
            session.points = Some(match points.how {
                Trim::Ripple if has(Edge::In) && has(Edge::Out) => Points {
                    ends: both,
                    how: Trim::Roll,
                },
                Trim::Roll => Points {
                    ends: both.into_iter().filter(|e| e.1 == Edge::Out).collect(),
                    how: Trim::Regular,
                },
                Trim::Ripple => Points {
                    how: Trim::Regular,
                    ..points
                },
                _ => Points {
                    how: Trim::Ripple,
                    ..points
                },
            });
        }
        JOIN => {
            let Some(points) = &session.points else {
                cx.notice("No edit point is selected.");
                return true;
            };
            let ends = trim(points, Time::ZERO)["ends"].clone();
            cx.invoke_with("clip.join", json!({ "ends": ends }));
        }
        TRIM_BY => {
            let Some(points) = session.points.clone() else {
                cx.notice("No edit point is selected.");
                return true;
            };
            let many = session.prefs.number("large_frames") as i64;
            let by = number("by") + number("many") * many;
            let by = Time(frame.map_or(0, |f| f.0) * by);
            if let Some(why) = blocked(&session, cx.stage, &points, by) {
                cx.notice(why);
                return true;
            }
            cx.invoke_with("clip.trim", session.along(trim(&points, by)));
            session.follows_cut = session.trims.is_some();
        }
        GROUP if chosen.is_empty() => cx.notice("No clip is selected."),
        GROUP => {
            let on = params.get("on").and_then(Value::as_bool).unwrap_or(true);
            cx.invoke_with("clip.group", json!({"clips": chosen, "on": on}));
        }
        HOLD => {
            // Of what is selected, else on the tracks that are targeted, as in Add Edit (that was
            // not measured).
            let at = session.playhead();
            let Some(t) = session.timeline() else {
                return true;
            };
            let here = |(track, clip): &(usize, &Clip)| {
                let info = &t.tracks[*track].info;
                info.kind == TrackKind::Video && !info.locked && clip.place.contains(at)
            };
            let own: Vec<_> = match chosen.is_empty() {
                true => session
                    .aimed(false)
                    .into_iter()
                    .flatten()
                    .filter(here)
                    .collect(),
                false => chosen
                    .iter()
                    .filter_map(|c| t.clip(c))
                    .filter(here)
                    .collect(),
            };
            if own.is_empty() {
                cx.notice("There is no picture at the playhead to hold.");
                return true;
            }
            let own: Vec<_> = own.into_iter().map(|(_, c)| &c.path).collect();
            let mut own = json!({"clips": own, "at": at});
            if params.get("insert").and_then(Value::as_bool) == Some(true) {
                own["insert"] = json!(HELD);
            }
            cx.invoke_with("clip.hold_frame", session.along(own));
        }
        FIT_FRAME => {
            let Some(t) = session.timeline() else {
                return true;
            };
            let own = pictures(t, &chosen);
            if own.is_empty() {
                cx.notice("No picture is selected.");
                return true;
            }
            let edits = fitted(
                cx.stage,
                t,
                &own,
                word("how").unwrap_or("fit"),
                session.playhead(),
            );
            cx.invoke_with("attr.set_many", json!({ "edits": edits }));
        }
        REPLACE if chosen.is_empty() => cx.notice("No clip is selected."),
        REPLACE => match other(&session, word("from").unwrap_or("source"), cx.stage) {
            Ok((source, shows, at)) => {
                let params = json!({
                    "clips": chosen, "linked": false, "source": source, "shows": shows, "at": at,
                });
                cx.invoke_with("clip.replace", params);
            }
            Err(why) => cx.notice(why),
        },
        SUBSEQUENCE => {
            // What is selected, else what the targeted tracks have from the in to the out point.
            let Some(t) = session.timeline() else {
                return true;
            };
            let range = session.marked().filter(|_| chosen.is_empty());
            let own: Vec<_> = match &range {
                Some(r) => {
                    let all = session.aimed(false).into_iter().flatten().map(|(_, c)| c);
                    let there = |c: &&Clip| c.place.start() < r.end && c.place.end() > r.start;
                    all.filter(there).map(|c| c.path.clone()).collect()
                }
                None => chosen,
            };
            if own.is_empty() {
                cx.notice("There is no clip a new sequence could be made of.");
                return true;
            }
            let all = cx.stage.prims_of(&bae_model::PrimType::SEQUENCE);
            let known: Vec<_> = all.iter().map(|p| crate::name_of(cx.stage, p)).collect();
            let name = |n: usize| format!("{}_Sub_{n:02}", t.sequence.name);
            let name = (1..).map(name).find(|n| !known.contains(n));
            let mut params = json!({"clips": own, "name": name});
            if let Some(r) = range {
                params["range"] = json!([r.start, r.end]);
            }
            cx.invoke_with("sequence.from_clips", params);
        }
        TO_COMP => {
            let own = session.timeline().map(|t| pictures(t, &chosen));
            let own: Vec<_> = own.iter().flatten().map(|c| c.path.clone()).collect();
            if own.is_empty() {
                cx.notice("No picture is selected.");
                return true;
            }
            session.awaits_comp(cx.stage);
            cx.invoke_with("comp.from_clips", json!({ "clips": own }));
        }
        GRAPHIC => {
            // Into the graphic that is selected, else into a new one above all that is there.
            let own = session.timeline().map(|t| {
                let own = chosen.iter().filter_map(|c| t.clip(c)).map(|(_, c)| c);
                let is = |c: &&Clip| {
                    let source = c.source.as_ref();
                    source.is_some_and(|s| bae_motion::graphics::is_graphic(cx.stage, s))
                };
                own.filter(is).map(|c| c.path.clone()).next()
            });
            let own = own.flatten();
            let at = session.playhead();
            if own.is_none() {
                session.pasted(at, at + bae_motion::graphics::USUAL);
            }
            session.layers.clear();
            let mut params = json!({"sequence": sequence, "at": at, "clip": own});
            if let Some(kind @ ("rectangle" | "ellipse" | "polygon")) = word("what") {
                params["kind"] = json!(kind);
                cx.invoke_with("graphic.add_shape", params);
                return true;
            }
            params["text"] = json!(bae_ui::tr("New text layer"));
            params["vertical"] = json!(word("what") == Some("vertical_text"));
            cx.invoke_with("graphic.add_text", params);
        }
        OPEN_ORIGINAL => {
            let now = session.playhead();
            let own = session.timeline().map(|t| pictures(t, &chosen));
            let own = own.iter().flatten().find(|c| shows_comp(cx.stage, c));
            let Some((comp, clip)) = own.and_then(|c| Some((c.source.clone()?, *c))) else {
                cx.notice("Only a BAE composition can be opened so far.");
                return true;
            };
            // (At the picture under the playhead.)
            let at = clip
                .place
                .contains(now)
                .then(|| clip.shows(now, frame.unwrap_or_default()));
            let at = at.unwrap_or_else(|| clip.source_at(clip.place.start()));
            cx.invoke_with(ids::SHOW, json!({"path": comp, "time": at}));
        }
        RESTORE => {
            let own = session.timeline().map(|t| pictures(t, &chosen));
            let own: Vec<_> = own.iter().flatten().map(|c| c.path.clone()).collect();
            cx.invoke_with("clip.restore_rendered", json!({ "clips": own }));
        }
        CAMERAS => {
            session.cameras = !session.cameras;
            session.compare = None;
        }
        COMPARE => {
            let was = session.compare;
            session.compare = match (was, word("what")) {
                (Some(_), None) => None,
                (was, what) => Some(was.unwrap_or_default().told(what.unwrap_or_default())),
            };
            session.cameras = false;
        }
        RECORDS => session.records = !session.records,
        CAMERA => {
            let plays = session.plays().is_some();
            let cut = params.get("cut").and_then(Value::as_bool).unwrap_or(false);
            if plays && cut && !session.records {
                return true;
            }
            let at = session.playhead();
            // Of those at the playhead one that is selected, else the uppermost.
            let clip = session.timeline().and_then(|t| {
                let here = t.frame_at(at).video;
                let all = || here.iter().rev().map(|i| i.clip);
                let is = |c: &&Clip| c.camera.is_some();
                let own = all().filter(is).find(|c| chosen.contains(&c.path));
                own.or_else(|| all().find(is)).map(|c| c.path.clone())
            });
            let Some(clip) = clip else {
                cx.notice("No multi-camera clip is here.");
                return true;
            };
            let at = cut.then_some(at);
            let params = json!({"clips": [clip], "camera": number("to"), "at": at});
            cx.invoke_with("multicam.switch", params);
        }
        MULTICAM | FLATTEN => {
            // Those that show one, or that could.
            let t = session.timeline();
            let own = chosen.iter().filter_map(|c| Some(t?.clip(c)?.1));
            let is_one = |c: &&Clip| {
                let source = c.source.as_ref();
                source.is_some_and(|s| bae_edit::query::is_sequence(cx.stage, s))
            };
            let own: Vec<&Clip> = own.filter(is_one).collect();
            let clips: Vec<&PrimPath> = own.iter().map(|c| &c.path).collect();
            if clips.is_empty() {
                cx.notice("No multi-camera clip is selected.");
            } else if action.id == FLATTEN {
                cx.invoke_with("multicam.flatten", json!({ "clips": clips }));
            } else {
                let on = own.iter().any(|c| c.camera.is_none());
                let value = json!(bae_model::Value::Bool(on));
                let one =
                    |c| json!({"path": c, "attr": "multicam", "time": Time::ZERO, "value": value});
                let edits: Vec<_> = clips.into_iter().map(one).collect();
                cx.invoke_with("attr.set_many", json!({ "edits": edits }));
            }
        }
        NEST if chosen.is_empty() => cx.notice("No clip is selected."),
        NEST => {
            let known = cx.stage.prims_of(&bae_model::PrimType::SEQUENCE).len();
            let name = format!("{} {:02}", bae_ui::tr("Nested Sequence"), known);
            let params = json!({"clips": chosen, "name": name, "linked": false});
            cx.invoke_with("clip.nest", params);
        }
        _ => {}
    }
    true
}

/// Whether a clip shows a comp.
pub(crate) fn shows_comp(stage: &bae_model::Stage, clip: &Clip) -> bool {
    let of = clip.source.as_ref().and_then(|s| stage.prim(s));
    of.is_some_and(|v| v.is_a(&bae_model::PrimType::COMP))
}

/// Those of `clips` that are pictures.
fn pictures<'t>(t: &'t Timeline, clips: &[PrimPath]) -> Vec<&'t Clip> {
    let own = clips.iter().filter_map(|c| t.clip(c));
    let own = own.filter(|(track, _)| t.tracks[*track].info.kind == TrackKind::Video);
    own.map(|(_, c)| c).collect()
}

/// Whether a picture is as large as the frame by itself (Scale to Frame Size).
pub(crate) fn is_fitted(stage: &Stage, clip: &Clip) -> bool {
    let view = stage.prim(&clip.path);
    let fit = view.as_ref().and_then(|v| v.value("fit")?.as_str());
    fit == Some("scale_to_frame")
}

/// What makes pictures as large as the frame: `scale` by themselves, so that their scale stays
/// 100 %, or not any more where all are; `fit` and `fill` with their scale, so that nothing of
/// them or nothing of the frame is left out.
fn fitted(stage: &Stage, t: &Timeline, clips: &[&Clip], how: &str, now: Time) -> Vec<Value> {
    let edit = |clip: &Clip, attr: &str, at: Time, value: bae_model::Value| json!({"path": clip.path, "attr": attr, "time": at, "value": value});
    let word = |on: bool| if on { "scale_to_frame" } else { "none" };
    let word = |on: bool| bae_model::Value::Enum(word(on).to_owned());
    if how == "scale" {
        let on = !clips.iter().all(|c| is_fitted(stage, c));
        let one = |c: &&Clip| edit(c, "fit", Time::ZERO, word(on));
        return clips.iter().map(one).collect();
    }
    let mut out = Vec::new();
    for clip in clips {
        let size = clip.source.as_ref().and_then(|s| query::size(stage, s));
        let Some(size) = size else { continue };
        if is_fitted(stage, clip) {
            out.push(edit(clip, "fit", Time::ZERO, word(false)));
        }
        let by = query::fits(size, &t.sequence, how == "fill") * 100.0;
        let at = clip
            .place
            .clip_time(now.clamp(clip.place.start(), clip.place.end()));
        let scale = bae_model::Value::Vec2([by; 2]);
        out.push(edit(clip, "transform:scale", at, scale));
    }
    out
}

/// What comes in the place of the clips that are selected: a source, a time of it, and when that
/// is (at their beginning, where nothing is said).
fn other(
    session: &EditSession,
    from: &str,
    stage: &Stage,
) -> Result<(PrimPath, Time, Option<Time>), &'static str> {
    let source = session.source.as_ref().map(|s| s.lock());
    if from == "bin" {
        let item = session
            .items
            .iter()
            .find(|i| query::source(stage, i).is_some());
        let item = item.ok_or("No clip is selected in the project panel.")?;
        let marked = source.and_then(|s| s.marks_of(item).0);
        let begins = || Some(query::source(stage, item)?.part?.0);
        let from = marked.or_else(begins).unwrap_or_default();
        return Ok((item.clone(), from, None));
    }
    let open = source.and_then(|s| Some((s.active.clone()?, s.marks().0, s.playhead())));
    let (item, marked, now) = open.ok_or("Nothing is open in the source monitor.")?;
    Ok(match from {
        "source_frame" => (item, now, Some(session.playhead())),
        _ => (item, marked.unwrap_or_default(), None),
    })
}

/// All that begins or ends at `cut` on the targeted tracks, selected: it rolls where both do.
fn points_at(session: &EditSession, cut: Time) -> Option<Points> {
    let all = session.aimed(false)?.map(|(_, c)| c);
    let ends = all.flat_map(|c| {
        let own = [(c.place.end(), Edge::Out), (c.place.start(), Edge::In)];
        let here = own.into_iter().filter(|(at, _)| *at == cut);
        here.map(|(_, edge)| (c.path.clone(), edge))
    });
    let ends: Vec<_> = ends.collect();
    let has = |edge| ends.iter().any(|e| e.1 == edge);
    let how = match has(Edge::In) && has(Edge::Out) {
        true => Trim::Roll,
        false => Trim::Regular,
    };
    (!ends.is_empty()).then_some(Points { ends, how })
}

/// Of the two sides that roll one says it all.
fn sides(points: &Points) -> impl Iterator<Item = &(PrimPath, Edge)> {
    let rolls = points.how == Trim::Roll && points.ends.iter().any(|e| e.1 == Edge::Out);
    let ends = points.ends.iter();
    ends.filter(move |e| !rolls || e.1 == Edge::Out)
}

/// Why ends do not move at all: another clip is there, or the source has no more
/// (PR-TIMELINE-247 to 249). `None`: they move, as far as it goes; how Premiere does that where
/// it goes a part of the way was not measured.
fn blocked(
    session: &EditSession,
    stage: &bae_model::Stage,
    points: &Points,
    by: Time,
) -> Option<String> {
    let t = session.timeline()?;
    let ends: Vec<_> = sides(points).cloned().collect();
    let goes = bae_edit::Draft::new(stage, t).trim(&ends, false, by, points.how, true);
    if by == Time::ZERO || goes.is_ok_and(|goes| goes != Time::ZERO) {
        return None;
    }
    let later = by > Time::ZERO;
    let longer = |edge: Edge| (edge == Edge::Out) == later;
    let meets = |(clip, edge): &(PrimPath, Edge)| {
        let Some((track, own)) = t.clip(clip).filter(|_| longer(*edge)) else {
            return false;
        };
        t.tracks[track].clips().iter().any(|c| match edge {
            Edge::Out => c.place.start() == own.place.end(),
            Edge::In => c.place.end() == own.place.start(),
        })
    };
    let met = ends
        .iter()
        .find(|&e| points.how == Trim::Regular && meets(e));
    let first = met.or(ends.first())?;
    let info = &t.tracks[t.clip(&first.0)?.0].info;
    let letter = if info.kind == TrackKind::Audio {
        'A'
    } else {
        'V'
    };
    let why = match (met, longer(first.1)) {
        (Some(_), _) => "The trim is blocked on {track}: another clip is there.",
        (None, true) => "The trim is blocked on {track}: the source has no more.",
        (None, false) => "The trim is blocked on {track}.",
    };
    Some(bae_ui::tr(why).replace("{track}", &format!("{letter}{}", info.number)))
}

/// What `clip.trim` is told to have the selected ends go `by` later.
fn trim(points: &Points, by: Time) -> Value {
    let ends = sides(points).map(|(clip, edge)| {
        let edge = if *edge == Edge::In { "in" } else { "out" };
        json!({ "clip": clip, "edge": edge })
    });
    let ends: Vec<_> = ends.collect();
    let mode = match points.how {
        Trim::Ripple => "ripple",
        Trim::Roll => "roll",
        _ => "regular",
    };
    json!({"ends": ends, "by": by, "mode": mode, "linked": false})
}

/// What the keys do to the tracks: whether they are targets, whether a source goes to them, and
/// how high they are.
fn tracks(session: &mut EditSession, what: &str, half: Option<usize>, by: i64) {
    let kinds = [TrackKind::Video, TrackKind::Audio];
    let kind = half.map(|half| kinds[half]);
    let Some(t) = session.timeline().cloned() else {
        return;
    };
    let Some(view) = session.view() else { return };
    match what {
        TARGET => {
            // All of them; where all are, none.
            let own = t.tracks.iter().map(|t| &t.info);
            let is = |t: &&bae_edit::query::TrackInfo| kind.is_none_or(|kind| t.kind == kind);
            let own: Vec<_> = own.filter(is).collect();
            let on = own.iter().all(|t| view.targeted(t));
            let turned = own.into_iter().filter(|t| view.targeted(t) == on);
            for track in turned.collect::<Vec<_>>() {
                view.turn(&track.path);
            }
        }
        PATCH => {
            let own = match half {
                Some(half) => &mut view.patch[half..=half],
                None => &mut view.patch[..],
            };
            let on = own.iter().all(|p| p.off);
            for patch in own {
                patch.off = !on;
            }
        }
        // All of them, each as high as the others.
        _ if half.is_none() => {
            view.high.clear();
            view.zoom = [if by > 0 { LARGE } else { LOW } / ROW; 2];
        }
        _ => {
            if let Some(zoom) = half.and_then(|half| view.zoom.get_mut(half)) {
                *zoom = (*zoom * 1.25_f32.powi(by as i32)).clamp(LOW / ROW, HIGH / ROW);
            }
        }
    }
}

/// Those that move through time and mark it: a source monitor has its own.
const OWN: [&str; 11] = [
    export::FRAME,
    subclips::MAKE,
    MARKER,
    GO,
    STEP,
    PLAY,
    SHUTTLE,
    PLAY_MARKED,
    LOOP,
    MARK,
    CLEAR_MARKS,
];

/// [`run`] where the source monitor is in front.
pub(crate) fn run_in_source(
    source: &SharedEdit,
    program: &SharedEdit,
    action: &Invocation,
    cx: &mut PanelContext<'_>,
) -> bool {
    let own = OWN.contains(&action.id.as_str()) || action.id.starts_with("monitor.");
    run(if own { source } else { program }, action, cx)
}

/// Why what the source monitor shows is not put into the sequence.
pub(crate) enum No {
    /// There are four points, and they do not agree: the user says which one gives way.
    Fits,
    Says(String),
}

/// What puts what the source monitor shows into the sequence, by the in and out points of both,
/// and where it ends there.
pub(crate) fn placing(
    session: &EditSession,
    mode: &str,
    fit: Option<Fit>,
    stage: &Stage,
) -> Result<(Value, Time), No> {
    let says = |why: &str| No::Says(why.to_owned());
    let source = session.source.clone();
    let source = source.ok_or_else(|| says("Nothing is open in the source monitor."))?;
    let mut source = source.lock();
    source.sync(stage);
    let item = source.active.clone();
    let item = item.filter(|_| session.timeline().is_some());
    let item = item.ok_or_else(|| says("Nothing is open in the source monitor."))?;
    let of = query::source(stage, &item).ok_or_else(|| says("No clip is selected."))?;
    let (own, there) = (source.marks_of(&item), session.marks());
    if fit.is_none() && wants_fit(own, there) {
        return Err(No::Fits);
    }
    let (own, end) = points_of(&of, own);
    // (What has no length is as long as it is in the monitor.)
    let rate = session.timeline().map(|t| t.sequence.frame_rate);
    let rate = rate.unwrap_or(bae_model::FrameRate::FPS_25);
    let end = end.or_else(|| session.prefs.ends(stage, &item, (own.0, None), rate).1);
    let long = end.or_else(|| source.timeline().map(|t| t.duration()));
    let points = three_points(own, long, there, session.playhead(), fit);
    let points = points.map_err(|why| No::Says(why.0))?;
    let [video, audio] = session.patched();
    if video.is_none() && audio.is_none() {
        return Err(says("No track is patched to the source."));
    }
    let mut params = json!({
        "source": item, "source_in": points.source_in, "source_out": points.source_out,
        "at": points.at, "mode": mode, "clear_marks": there != (None, None),
        "video": video, "audio": audio,
    });
    if fit == Some(Fit::ChangeSpeed) {
        (params["until"], params["fit"]) = (json!(points.end), json!(fit));
    }
    Ok((params, points.end))
}

fn place(session: &mut EditSession, mode: &'static str, cx: &mut PanelContext<'_>) {
    match placing(session, mode, None, cx.stage) {
        Ok((params, end)) => {
            cx.invoke_with("clip.place", session.along(params));
            // On to where it ends, for the next one.
            session.go_to(end);
        }
        Err(No::Fits) => {
            session.fits = Some(mode);
            cx.invoke(dialogs::FIT);
        }
        Err(No::Says(why)) => cx.notice(&why),
    }
}
