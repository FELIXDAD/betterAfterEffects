//! Parts of footage as items of their own (Make Subclip): they show what all of it does, at the
//! same times. How the windows look was recorded (PR-SUBCLIP-101, PR-EDIT-SUBCLIP-101), what they
//! do was not.

use bae_model::{
    Command, CommandError, FrameRate, PrimPath, PrimType, Stage, Time, Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::commands::{child, free_name, yes};
use crate::query;
use crate::write::{clear, create, set};

const OF: &str = "subclip:of";
const FROM: &str = "subclip:in";
const TO: &str = "subclip:out";
const RESTRICT: &str = "subclip:restrict";

#[derive(Debug, Serialize)]
pub struct Part {
    pub item: PrimPath,
}

pub struct MakePart;

#[derive(Deserialize, JsonSchema)]
pub struct MakeParams {
    /// Footage, a comp, a sequence, or a part of one of them.
    pub source: PrimPath,
    /// From where to where, in the time of all of the source; what is left out is where it
    /// begins or ends.
    pub from: Option<Time>,
    pub to: Option<Time>,
    /// The source's name when left out.
    pub name: Option<String>,
    /// The folder it goes into; beside the source when left out.
    pub parent: Option<PrimPath>,
    /// Clips of it cannot be made longer than it is.
    #[serde(default = "yes")]
    pub restrict: bool,
}

/// From where to where: on frames of the source, one of them at least, and within it.
fn range(
    long: Time,
    rate: Option<FrameRate>,
    (from, to): (Time, Time),
) -> Result<(Time, Time), CommandError> {
    let rate = rate.unwrap_or(FrameRate::FPS_25);
    let on = |t: Time| crate::nearest_frame(rate, t);
    // (The end of all of it need not be on a frame.)
    let to = if to >= long { long } else { on(to) };
    let from = on(from.max(Time::ZERO));
    if from >= to {
        return Err(CommandError::Failed(
            "The end of a subclip has to be after its start".into(),
        ));
    }
    Ok((from, to))
}

impl Command for MakePart {
    type Params = MakeParams;
    type Output = Part;
    const ID: &'static str = "subclip.create";
    const TITLE: &'static str = "Make Subclip";
    const DESCRIPTION: &'static str = "A part of footage, a comp or a sequence as an item of its own, at the same times. Clips of it show that part, and with `restrict` they cannot be made longer than it is.";

    fn run(&self, tx: &mut Transaction<'_>, p: MakeParams) -> Result<Part, CommandError> {
        let fail = |why: String| Err(CommandError::Failed(why));
        let stage = tx.stage();
        let Some(source) = query::source(stage, &p.source) else {
            return fail(format!("{} cannot be a clip", p.source));
        };
        let Some(long) = source.duration else {
            return fail(format!("{} has no length, and so no parts", p.source));
        };
        let own = source.part.unwrap_or((Time::ZERO, long));
        let ends = (p.from.unwrap_or(own.0), p.to.unwrap_or(own.1));
        let (from, to) = range(long, source.frame_rate, ends)?;
        let whole = query::whole(stage, &p.source);
        let label = query::label_of(stage, &p.source);
        let name = p.name.map(|n| n.trim().to_owned());
        let name = name.filter(|n| !n.is_empty()).or_else(|| {
            let view = stage.prim(&p.source)?;
            Some(view.value("name")?.as_str()?.to_owned())
        });
        let name = name.unwrap_or_else(|| p.source.name().to_owned());
        let parent = p.parent.or_else(|| p.source.parent());
        let parent = parent.unwrap_or_else(PrimPath::root);
        let item = child(&parent, &free_name(tx, &parent, &name))?;
        create(tx, &item, PrimType::ASSET, None)?;
        set(tx, &item, "name", Value::String(name))?;
        set(tx, &item, "kind", Value::Enum("subclip".into()))?;
        if label > 0 {
            set(tx, &item, "label", Value::Int(label as i64))?;
        }
        set(tx, &item, OF, Value::PrimRef(whole))?;
        write(tx, &item, (from, to), p.restrict)?;
        Ok(Part { item })
    }
}

fn write(
    tx: &mut Transaction<'_>,
    item: &PrimPath,
    (from, to): (Time, Time),
    restrict: bool,
) -> Result<(), CommandError> {
    set(tx, item, FROM, Value::Time(from))?;
    set(tx, item, TO, Value::Time(to))?;
    set(tx, item, RESTRICT, Value::Bool(restrict))
}

pub struct EditPart;

#[derive(Deserialize, JsonSchema)]
pub struct EditParams {
    /// The subclip.
    pub item: PrimPath,
    /// As in `subclip.create`; what is left out stays what it is.
    pub from: Option<Time>,
    pub to: Option<Time>,
    pub restrict: Option<bool>,
    /// It is no part any more, but all of the footage, a second time.
    #[serde(default)]
    pub to_source: bool,
}

/// From where to where the clips show something of `item`, all sequences together.
pub fn used(stage: &Stage, item: &PrimPath) -> Option<(Time, Time)> {
    let sequences = stage.prims_of(&PrimType::SEQUENCE);
    let sequences = sequences.iter();
    let tracks = sequences.flat_map(|s| query::tracks(stage, s));
    let clips = tracks.flat_map(|t| query::clips(stage, &t.path));
    let own = clips.filter(|c| c.source.as_ref() == Some(item));
    // (What is remapped or holds a frame has no ends that this says.)
    let own = own.filter(|c| !c.remapped && c.hold.is_none());
    let ends = own.map(|c| {
        let ends = [c.place.start(), c.place.end()].map(|t| c.place.clip_time(t));
        (ends[0].min(ends[1]), ends[0].max(ends[1]))
    });
    ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

impl Command for EditPart {
    type Params = EditParams;
    type Output = Part;
    const ID: &'static str = "subclip.edit";
    const TITLE: &'static str = "Edit Subclip";
    const DESCRIPTION: &'static str = "Another start and end for a subclip, or (`to_source`) all of its footage in its place. One that clips cannot go beyond cannot become shorter than what they show.";

    fn run(&self, tx: &mut Transaction<'_>, p: EditParams) -> Result<Part, CommandError> {
        let fail = |why: String| Err(CommandError::Failed(why));
        let stage = tx.stage();
        let whole = query::whole(stage, &p.item);
        let source = query::source(stage, &p.item).filter(|_| whole != p.item);
        let Some(source) = source else {
            return fail(format!("{} is not a subclip", p.item));
        };
        if p.to_source {
            return as_whole(tx, &p.item, &whole).map(|()| Part { item: p.item });
        }
        let long = source.duration.unwrap_or(Time::MAX);
        let own = source.part.unwrap_or((Time::ZERO, long));
        let ends = (p.from.unwrap_or(own.0), p.to.unwrap_or(own.1));
        let (from, to) = range(long, source.frame_rate, ends)?;
        let restrict = p.restrict.unwrap_or(source.bound);
        // (Of another rate a clip can end within a frame.)
        let frame = source.frame_rate.unwrap_or(FrameRate::FPS_25);
        let frame = frame.frame_duration();
        if restrict
            && let Some((first, last)) = used(stage, &p.item)
            && (first + frame <= from || last - frame >= to)
        {
            return fail("Clips in sequences show more of the subclip than that".into());
        }
        write(tx, &p.item, (from, to), restrict)?;
        Ok(Part { item: p.item })
    }
}

/// `item` says of itself what `whole` does; its own are its name and its label.
fn as_whole(
    tx: &mut Transaction<'_>,
    item: &PrimPath,
    whole: &PrimPath,
) -> Result<(), CommandError> {
    let view = tx.stage().require_prim(whole)?;
    if !view.is_a(&PrimType::ASSET) {
        return Err(CommandError::Failed(
            "Only a subclip of footage can be a source clip".into(),
        ));
    }
    let names = view.attr_names().into_iter();
    let names = names.filter(|n| !matches!(*n, "name" | "label"));
    let all = names.filter_map(|n| Some((n.to_owned(), view.value(n)?.clone())));
    let all: Vec<(String, Value)> = all.collect();
    for attr in [OF, FROM, TO, RESTRICT, "kind"] {
        clear(tx, item, attr)?;
    }
    for (attr, value) in all {
        set(tx, item, &attr, value)?;
    }
    Ok(())
}
