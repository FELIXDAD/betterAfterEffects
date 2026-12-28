//! Another source for clips that stay where they are.

use bae_model::{
    AttrSpec, Command, CommandError, Op, PrimPath, Time, Transaction, Value, document::BOARD,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::attributes::Times;
use crate::commands::{Edited, first, sequence_with, yes};
use crate::draft::Draft;
use crate::place::Place;
use crate::query::{self, Clip, TrackKind};
use crate::write::{clear, place, set};

pub struct ReplaceSource;

#[derive(Deserialize, JsonSchema)]
pub struct ReplaceParams {
    /// The pictures among them show the source's picture, the sounds its sound. Those it has
    /// nothing for stay as they are.
    pub clips: Vec<PrimPath>,
    pub source: PrimPath,
    /// This time of the source is where a clip begins, or at `at` in the sequence.
    #[serde(default)]
    pub shows: Time,
    pub at: Option<Time>,
    #[serde(default = "yes")]
    pub linked: bool,
}

/// What says something about the old source alone.
const OF_ITS_SOURCE: &[&str] = &[
    "name",
    BOARD,
    "source_channels",
    "multicam",
    "multicam:angle",
    "multicam:audio_angle",
    "frame_hold",
    "frame_hold:time",
    "time:remap_enabled",
    "time:remap",
    "rendered:original",
    "rendered:from",
];

impl Command for ReplaceSource {
    type Params = ReplaceParams;
    type Output = Edited;
    const ID: &'static str = "clip.replace";
    const TITLE: &'static str = "Replace With Clip";
    const DESCRIPTION: &'static str = "Let clips of a sequence show another source: where they are, how long and how fast stays, and so do their attributes and effects, with their keyframes at the same times of the sequence.";

    fn run(&self, tx: &mut Transaction<'_>, p: ReplaceParams) -> Result<Edited, CommandError> {
        let fail = |why: String| Err(CommandError::Failed(why));
        let t = sequence_with(tx.stage(), first(&p.clips)?)?;
        let Some(new) = query::source(tx.stage(), &p.source) else {
            return fail(format!("{} cannot be a clip", p.source));
        };
        if query::shows(tx.stage(), &p.source, &t.sequence.path) {
            return fail("A sequence cannot be in itself".to_owned());
        }
        let chosen = Draft::new(tx.stage(), &t).chosen(&p.clips, p.linked)?;
        let own = chosen
            .into_iter()
            .filter(|at| match t.tracks[at.0].info.kind {
                TrackKind::Video => new.picture,
                TrackKind::Audio => new.sound,
                _ => false,
            });
        let own: Vec<&Clip> = own.map(|at| t.clip_at(at)).collect();
        if own.is_empty() {
            return fail("The source has nothing these clips could show".to_owned());
        }
        for clip in &own {
            replace(tx, clip, &p, t.sequence.frame_rate.frame_duration())?;
        }
        Ok(Edited {
            clips: own.into_iter().map(|c| c.path.clone()).collect(),
            by: None,
        })
    }
}

fn replace(
    tx: &mut Transaction<'_>,
    clip: &Clip,
    p: &ReplaceParams,
    frame: Time,
) -> Result<(), CommandError> {
    let old = &clip.place;
    let (start, end) = (old.start(), old.end());
    let at = p.at.unwrap_or(start);
    let at = Time(at.0.div_euclid(frame.0.max(1)) * frame.0);
    let new = Place {
        anchor: at,
        anchor_source: p.shows,
        head: start - at,
        tail: end - at,
        ..*old
    };
    let size = |tx: &Transaction<'_>, of: &PrimPath| Some(query::size(tx.stage(), of)?.0);
    let sizes = clip.source.as_ref().and_then(|was| size(tx, was));
    let sizes = sizes.zip(size(tx, &p.source));
    for attr in OF_ITS_SOURCE {
        clear(tx, &clip.path, attr)?;
    }
    set(tx, &clip.path, "source", Value::PrimRef(p.source.clone()))?;
    place(tx, &clip.path, &new, old)?;
    let times = Times::shift(old.clip_time(start), new.clip_time(start));
    if !times.is_none() {
        keys(tx, &clip.path, times)?;
    }
    // The anchor point is in pixels of the source: at the same part of the new one.
    if let Some((was, is)) = sizes.filter(|(was, is)| was != is) {
        let by = [0, 1].map(|i| f64::from(is[i]) / f64::from(was[i]));
        let attr = "transform:anchor_point";
        let view = tx.stage().prim(&clip.path);
        let spec = view.and_then(|v| v.attr(attr).cloned());
        if let Some(mut spec) = spec {
            spec.scale_points(by);
            write(tx, &clip.path, attr, spec)?;
        }
    }
    Ok(())
}

fn write(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    attr: &str,
    spec: AttrSpec,
) -> Result<(), CommandError> {
    tx.ensure_spec(path)?;
    let (path, attr, spec) = (path.clone(), attr.to_owned(), Some(spec));
    tx.apply(Op::SetAttr { path, attr, spec })?;
    Ok(())
}

/// The keyframes of a clip, its effects and its masks go along with its time.
fn keys(tx: &mut Transaction<'_>, path: &PrimPath, times: Times) -> Result<(), CommandError> {
    let view = tx.stage().prim(path);
    let keyed: Vec<(String, AttrSpec)> = view.map_or_else(Vec::new, |view| {
        let all = view.attr_names().into_iter();
        let all = all.filter_map(|n| Some((n.to_owned(), view.attr(n)?)));
        all.filter(|(_, spec)| !spec.keyframes.is_empty())
            .map(|(n, spec)| (n, times.spec(spec)))
            .collect()
    });
    for (attr, spec) in keyed {
        write(tx, path, &attr, spec)?;
    }
    for child in tx.stage().children(path) {
        keys(tx, &child, times)?;
    }
    Ok(())
}
