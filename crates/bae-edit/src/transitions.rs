//! Transitions: where one goes when it is put on an end of a clip, how long it can be there, and
//! the commands for them (`docs/spec/pr/edit-model.md`, section 6).

use std::collections::BTreeMap;

use bae_model::{Command, CommandError, PrimPath, PrimType, Stage, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::commands::{TrimEnd, child, sequence_with};
use crate::draft::{Edge, Refused, refuse};
use crate::place::{Place, nearest_frame};
use crate::query::{self, Clip, TRANSITION_IN, TRANSITION_OUT};
use crate::timeline::Timeline;
use crate::write::{create, delete, set};

/// How a transition lies over a cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Center,
    /// It begins at the cut.
    Start,
    /// It ends there.
    End,
}

/// What is done where a clip has too little of its source beyond the cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WhenShort {
    /// Its last frame, or its first, is shown again.
    #[default]
    Repeat,
    /// The transition is as short as there is something to show.
    Shorten,
}

/// A transition as it is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wish {
    pub long: Time,
    pub align: Align,
    pub when_short: WhenShort,
    /// Of this clip alone, also where another one follows.
    pub own: bool,
    /// It is a new one: where another one is in its way it stays a frame away from that
    /// (PR-TIMELINE-063).
    pub new: bool,
}

/// Where a transition goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    /// The clip it belongs to, and whether it is where that comes in.
    pub clip: PrimPath,
    pub comes: bool,
    /// Both clips of the cut are part of it.
    pub both: bool,
    pub before: Time,
    pub after: Time,
    /// Frames are shown again: there is not enough of a source.
    pub repeats: bool,
}

/// How much more of its source a clip has before it begins and after it ends, in the time of the
/// sequence.
fn spare(stage: &Stage, clip: &Clip) -> (Time, Time) {
    let source = clip.source.as_ref().and_then(|s| query::source(stage, s));
    let runs = clip.remapped == clip.course.is_some() && clip.hold.is_none();
    let own = clip.course.as_ref().map(|c| c.reach());
    let reach = own.or_else(|| source?.reach());
    let Some((first, last)) = reach.filter(|_| runs) else {
        return (Time::MAX, Time::MAX);
    };
    let place: &Place = &clip.place;
    let ends = [place.time_of(first), place.time_of(last)];
    let (from, to) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
    let some = |t: Time| t.max(Time::ZERO);
    (some(place.start() - from), some(to - place.end()))
}

/// Where a transition goes that is put on `edge` of `clip`: over the cut where another clip is
/// right beside it, else on that end alone.
pub fn lay(
    stage: &Stage,
    t: &Timeline,
    clip: &PrimPath,
    edge: Edge,
    wish: &Wish,
) -> Result<Laid, Refused> {
    let Some((track, own)) = t.clip(clip) else {
        return refuse(format!("{clip} is not a clip of the sequence"));
    };
    let clips = t.tracks[track].clips();
    let rate = t.sequence.frame_rate;
    let frames = rate.time_to_frame(wish.long).max(1);
    let cut = match edge {
        Edge::In => own.place.start(),
        Edge::Out => own.place.end(),
    };
    let beside = clips.iter().find(|c| match edge {
        Edge::In => c.place.end() == cut,
        Edge::Out => c.place.start() == cut,
    });
    let beside = beside.filter(|c| !wish.own && c.path != own.path);
    let long = rate.frame_to_time(frames);
    let Some(beside) = beside else {
        let comes = edge == Edge::In;
        let long = long.min(own.place.duration() - taken(clips, own, comes));
        if long <= Time::ZERO {
            return refuse("the clip has no room for a transition there");
        }
        let nothing = Time::ZERO;
        return Ok(Laid {
            clip: own.path.clone(),
            comes,
            both: false,
            before: if comes { nothing } else { long },
            after: if comes { long } else { nothing },
            repeats: false,
        });
    };
    let (goes, comes) = match edge {
        Edge::In => (beside, own),
        Edge::Out => (own, beside),
    };
    let half = rate.frame_to_time(frames / 2);
    let (before, after) = match wish.align {
        Align::Center => (half, long - half),
        Align::Start => (Time::ZERO, long),
        Align::End => (long, Time::ZERO),
    };
    // Not further than the clips go, nor into a transition at their other ends.
    let room = |clip: &Clip, comes: bool, wanted: Time| {
        let other = taken(clips, clip, comes);
        let left = clip.place.duration() - other;
        let apart = wish.new && other > Time::ZERO && wanted > left;
        wanted.min(if apart {
            left - rate.frame_duration()
        } else {
            left
        })
    };
    let mut before = room(goes, false, before);
    let mut after = room(comes, true, after);
    let ((spare_before, _), (_, spare_after)) = (spare(stage, comes), spare(stage, goes));
    let mut repeats = before > spare_before || after > spare_after;
    if wish.when_short == WhenShort::Shorten {
        let on_frame = |t: Time| rate.frame_to_time(rate.time_to_frame(t));
        before = before.min(on_frame(spare_before.min(before)));
        after = after.min(on_frame(spare_after.min(after)));
        repeats = false;
    }
    if before.max(Time::ZERO) + after.max(Time::ZERO) <= Time::ZERO {
        return refuse(
            "there is nothing of the sources beyond the cut, and no room for a transition",
        );
    }
    Ok(Laid {
        clip: comes.path.clone(),
        comes: true,
        both: true,
        before: before.max(Time::ZERO),
        after: after.max(Time::ZERO),
        repeats,
    })
}

/// `transition` when its ends go `by` further from the cut (nearer, where it is negative): both the
/// same way (PR-TIMELINE-056 and 057), and only as far as both have room, for they do not push the
/// next transition away (PR-TIMELINE-064 and 065). One that is all on one side of the cut has only
/// one end that goes. `None`: nothing changes.
pub fn grown(t: &Timeline, transition: &PrimPath, by: Time) -> Option<Laid> {
    let (track, own) = t.clip(&transition.parent()?)?;
    let comes = transition.name() == TRANSITION_IN;
    let is = match comes {
        true => own.transition_in.as_ref()?,
        false => own.transition_out.as_ref()?,
    };
    let clips = t.tracks[track].clips();
    let before = match comes {
        true => clips.iter().find(|c| c.place.end() == own.place.start()),
        false => Some(own),
    };
    let after = comes.then_some(own);
    let room = |c: Option<&Clip>, comes: bool| {
        c.map_or(Time::ZERO, |c| c.place.duration() - taken(clips, c, comes))
    };
    let none = Time::ZERO;
    let (has_before, has_after) = (is.before > none, is.after > none);
    // (How far each end can go out, and how far in.)
    let out = [
        has_before.then(|| room(before, false) - is.before),
        has_after.then(|| room(after, true) - is.after),
    ];
    let most = out.into_iter().flatten().min()?.max(none);
    let long = is.before + is.after;
    let frame = t.sequence.frame_rate.frame_duration();
    // (A frame of it stays.)
    let least = match has_before && has_after {
        true if is.before == is.after => is.before - frame,
        true => is.before.min(is.after),
        false => long - frame,
    };
    let by = nearest_frame(t.sequence.frame_rate, by).clamp(-least.max(none), most);
    (by != none).then(|| Laid {
        clip: own.path.clone(),
        comes,
        both: is.both,
        before: if has_before { is.before + by } else { none },
        after: if has_after { is.after + by } else { none },
        repeats: false,
    })
}

impl Timeline {
    /// The same with a transition that is another way.
    pub fn with_transition(&self, laid: &Laid) -> Self {
        let Some((track, clip)) = self.place_of(&laid.clip) else {
            return self.clone();
        };
        let mut clips = self.tracks[track].clips().to_vec();
        let own = match laid.comes {
            true => &mut clips[clip].transition_in,
            false => &mut clips[clip].transition_out,
        };
        if let Some(own) = own {
            (own.before, own.after, own.both) = (laid.before, laid.after, laid.both);
        }
        self.with_tracks(BTreeMap::from([(track, clips)]))
    }
}

/// How much of a clip a transition at its other end has: where it goes, seen from where it
/// `comes`.
fn taken(clips: &[Clip], clip: &Clip, comes: bool) -> Time {
    let none = Time::ZERO;
    if !comes {
        return clip.transition_in.as_ref().map_or(none, |t| t.after);
    }
    let next = clips.iter().find(|c| c.place.start() == clip.place.end());
    let next = next.and_then(|c| c.transition_in.as_ref());
    let over = next.filter(|t| t.both).map(|t| t.before);
    let own = clip.transition_out.as_ref().map(|t| t.before);
    over.or(own).unwrap_or(none)
}

pub struct AddTransition;

#[derive(Deserialize, JsonSchema)]
pub struct AddTransitionParams {
    /// The ends of clips it goes on. Two that touch have one transition together.
    pub ends: Vec<TrimEnd>,
    /// Premiere's name of it, without `AE.` in front: `AE_Impact_Dissolve`, `Constant Power`.
    pub match_name: String,
    pub duration: Time,
    #[serde(default)]
    pub align: Align,
    #[serde(default)]
    pub when_short: WhenShort,
    /// On the clip's own end alone, also where another one follows.
    #[serde(default)]
    pub own: bool,
    /// Its settings, by `param:NNNN`.
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
}

#[derive(Debug, Serialize)]
pub struct Transitions {
    pub transitions: Vec<PrimPath>,
}

impl Command for AddTransition {
    type Params = AddTransitionParams;
    type Output = Transitions;
    const ID: &'static str = "transition.add";
    const TITLE: &'static str = "Apply Transition";
    const DESCRIPTION: &'static str = "Put a transition on ends of clips: over the cut where two clips touch, else on that end alone. One that is there already is replaced.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: AddTransitionParams,
    ) -> Result<Transitions, CommandError> {
        let wish = Wish {
            long: p.duration,
            align: p.align,
            when_short: p.when_short,
            own: p.own,
            new: true,
        };
        let mut out: Vec<PrimPath> = Vec::new();
        for end in &p.ends {
            let t = sequence_with(tx.stage(), &end.clip)?;
            let laid = lay(tx.stage(), &t, &end.clip, end.edge.into(), &wish)?;
            // (Asked for on both sides of a cut it is one.)
            if out.contains(&home(&laid)?) {
                continue;
            }
            let path = write(tx, &t, &laid)?;
            let name = Value::String(p.match_name.clone());
            set(tx, &path, "match_name", name)?;
            for (attr, value) in &p.values {
                set(tx, &path, attr, value.clone())?;
            }
            out.push(path);
        }
        if out.is_empty() {
            return Err(CommandError::Failed("no end of a clip was given".into()));
        }
        Ok(Transitions { transitions: out })
    }
}

/// Where the prim of it is.
fn home(laid: &Laid) -> Result<PrimPath, CommandError> {
    let name = if laid.comes {
        TRANSITION_IN
    } else {
        TRANSITION_OUT
    };
    child(&laid.clip, name)
}

/// Makes the prim, instead of what was there.
fn write(tx: &mut Transaction<'_>, t: &Timeline, laid: &Laid) -> Result<PrimPath, CommandError> {
    let (track, clip) = t.clip(&laid.clip).expect("it was laid on a clip");
    if t.tracks[track].info.locked {
        return Err(CommandError::Failed("the track is locked".into()));
    }
    let path = home(laid)?;
    let mut old = vec![path.clone()];
    if laid.both {
        // (The clip before it has none of its own there any more.)
        let clips = t.tracks[track].clips().iter();
        let mut before = clips.filter(|c| c.place.end() == clip.place.start());
        if let Some(before) = before.next() {
            old.push(child(&before.path, TRANSITION_OUT)?);
        }
    }
    for old in old
        .iter()
        .filter(|p| tx.stage().has_prim(p))
        .cloned()
        .collect::<Vec<_>>()
    {
        delete(tx, &old)?;
    }
    create(tx, &path, PrimType::TRANSITION, None)?;
    lengths(tx, &path, laid)?;
    Ok(path)
}

fn lengths(tx: &mut Transaction<'_>, path: &PrimPath, laid: &Laid) -> Result<(), CommandError> {
    set(tx, path, "before", Value::Time(laid.before))?;
    set(tx, path, "after", Value::Time(laid.after))?;
    let sides = if laid.both { "both" } else { "own" };
    set(tx, path, "sides", Value::Enum(sides.into()))
}

pub struct SetTransition;

/// What is left out stays as it is.
#[derive(Deserialize, JsonSchema)]
pub struct SetTransitionParams {
    pub transition: PrimPath,
    pub duration: Option<Time>,
    pub align: Option<Align>,
    #[serde(default)]
    pub when_short: WhenShort,
    /// Both of its ends go this much further from the cut, or nearer (negative), as far as both
    /// have room.
    pub grow: Option<Time>,
    /// In percent, how far it is where it begins and where it ends.
    pub start_percent: Option<f64>,
    pub end_percent: Option<f64>,
    pub reverse: Option<bool>,
    /// Its settings, by `param:NNNN`.
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
}

impl Command for SetTransition {
    type Params = SetTransitionParams;
    type Output = ();
    const ID: &'static str = "transition.set";
    const TITLE: &'static str = "Transition Settings";
    const DESCRIPTION: &'static str =
        "Change a transition: how long it is, where it lies over the cut, and its settings.";

    fn run(&self, tx: &mut Transaction<'_>, p: SetTransitionParams) -> Result<(), CommandError> {
        let path = &p.transition;
        let clip = clip_of(tx.stage(), path)?;
        let t = sequence_with(tx.stage(), &clip)?;
        let comes = path.name() == TRANSITION_IN;
        if p.duration.is_some() || p.align.is_some() {
            let (_, own) = t.clip(&clip).expect("the sequence of the clip");
            let own = if comes {
                &own.transition_in
            } else {
                &own.transition_out
            };
            let own = own.as_ref().expect("it is a transition of it");
            let align = p.align.unwrap_or(match (own.before, own.after) {
                (Time::ZERO, _) => Align::Start,
                (_, Time::ZERO) => Align::End,
                _ => Align::Center,
            });
            let wish = Wish {
                long: p.duration.unwrap_or(own.before + own.after),
                align,
                when_short: p.when_short,
                own: !own.both,
                new: false,
            };
            // (Without itself: it does not stand in its own way.)
            let edge = if comes { Edge::In } else { Edge::Out };
            let laid = lay(tx.stage(), &t, &clip, edge, &wish)?;
            lengths(tx, path, &laid)?;
        }
        if let Some(laid) = p.grow.and_then(|by| grown(&t, path, by)) {
            lengths(tx, path, &laid)?;
        }
        let percent = |v: f64| Value::Float(v.clamp(0.0, 100.0));
        for (attr, value) in [
            ("start_percent", p.start_percent.map(percent)),
            ("end_percent", p.end_percent.map(percent)),
            ("reverse", p.reverse.map(Value::Bool)),
        ] {
            if let Some(value) = value {
                set(tx, path, attr, value)?;
            }
        }
        for (attr, value) in p.values {
            set(tx, path, &attr, value)?;
        }
        Ok(())
    }
}

pub struct RemoveTransitions;

#[derive(Deserialize, JsonSchema)]
pub struct RemoveTransitionsParams {
    pub transitions: Vec<PrimPath>,
}

impl Command for RemoveTransitions {
    type Params = RemoveTransitionsParams;
    type Output = ();
    const ID: &'static str = "transition.remove";
    const TITLE: &'static str = "Clear Transitions";
    const DESCRIPTION: &'static str =
        "Take transitions off their clips; the clips stay as they are.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: RemoveTransitionsParams,
    ) -> Result<(), CommandError> {
        for path in &p.transitions {
            let clip = clip_of(tx.stage(), path)?;
            let t = sequence_with(tx.stage(), &clip)?;
            if t.clip(&clip).is_some_and(|(i, _)| t.tracks[i].info.locked) {
                return Err(CommandError::Failed("the track is locked".into()));
            }
            delete(tx, path)?;
        }
        Ok(())
    }
}

/// The clip a transition is of.
fn clip_of(stage: &Stage, path: &PrimPath) -> Result<PrimPath, CommandError> {
    let is = stage
        .prim(path)
        .is_some_and(|v| v.is_a(&PrimType::TRANSITION));
    let clip = path.parent().filter(|_| is);
    clip.ok_or_else(|| CommandError::Failed(format!("{path} is not a transition")))
}
