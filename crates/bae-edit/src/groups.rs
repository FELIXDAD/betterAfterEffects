//! Clips that are chosen together though nothing links them, and what is linked but no longer
//! together in time.

use std::collections::{BTreeMap, HashMap, HashSet};

use bae_model::{Command, CommandError, PrimPath, Stage, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::commands::sequence_with;
use crate::query::{Clip, TrackKind};
use crate::timeline::Timeline;
use crate::write::set;

impl Timeline {
    /// The clip and those of its group, by their tracks.
    pub fn grouped(&self, path: &PrimPath) -> Vec<(usize, &Clip)> {
        match self.clip(path) {
            None => Vec::new(),
            Some(own) => match &own.1.group {
                None => vec![own],
                group => self.clips().filter(|(_, c)| c.group == *group).collect(),
            },
        }
    }

    /// By how many frames what is linked is no longer in sync: a picture against its sound, a
    /// sound against its picture. Those that are in sync are not in it.
    pub fn out_of_sync(&self) -> HashMap<PrimPath, i64> {
        // Of each link where the beginning of the source would be: the picture's, the sound's.
        let mut links: HashMap<&str, [Option<(&Clip, bae_model::Time)>; 2]> = HashMap::new();
        let half = |track: usize| match self.tracks[track].info.kind {
            TrackKind::Video => Some(0),
            TrackKind::Audio => Some(1),
            _ => None,
        };
        let zero = |c: &Clip| c.place.time_of(bae_model::Time::ZERO);
        let linked = |c: &&(usize, &Clip)| c.1.link.is_some() && !c.1.remapped;
        for (track, clip) in self.clips().filter(|c| linked(&c)) {
            let (Some(link), Some(half)) = (&clip.link, half(track)) else {
                continue;
            };
            links.entry(link).or_default()[half].get_or_insert((clip, zero(clip)));
        }
        let rate = self.sequence.frame_rate;
        let mut out = HashMap::new();
        for (track, clip) in self.clips().filter(|c| linked(&c)) {
            let (Some(link), Some(half)) = (&clip.link, half(track)) else {
                continue;
            };
            let Some((other, at)) = links.get(link.as_str()).and_then(|l| l[1 - half]) else {
                continue;
            };
            let same = other.source == clip.source
                && other.place.speed == clip.place.speed
                && other.place.reverse == clip.place.reverse;
            let off = (zero(clip) - at).0 as f64 / rate.frame_duration().0 as f64;
            if same && off.round() != 0.0 {
                out.insert(clip.path.clone(), off.round() as i64);
            }
        }
        out
    }
}

/// Groups nothing in the sequence has.
struct Fresh {
    used: HashSet<String>,
    tag: String,
}

impl Fresh {
    fn of(stage: &Stage, t: &Timeline) -> Self {
        let tag = stage.name_tag().map(|t| format!("_{t}"));
        Fresh {
            used: t.clips().filter_map(|(_, c)| c.group.clone()).collect(),
            tag: tag.unwrap_or_default(),
        }
    }

    fn next(&mut self) -> String {
        let mut all = (1..).map(|n| format!("group_{n}{}", self.tag));
        let new = all.find(|g| !self.used.contains(g)).expect("one of them");
        self.used.insert(new.clone());
        new
    }
}

/// Clips that are copies are a group among themselves, not with what they were copied from.
pub(crate) fn regroup(tx: &mut Transaction<'_>, clips: &[PrimPath]) -> Result<(), CommandError> {
    let Some(first) = clips.first() else {
        return Ok(());
    };
    let t = sequence_with(tx.stage(), first)?;
    let mut fresh = Fresh::of(tx.stage(), &t);
    let mut new: BTreeMap<&str, String> = BTreeMap::new();
    for path in clips {
        let group = t.clip(path).and_then(|(_, c)| c.group.as_deref());
        if let Some(group) = group {
            let group = new.entry(group).or_insert_with(|| fresh.next());
            set(tx, path, "group", Value::String(group.clone()))?;
        }
    }
    Ok(())
}

pub struct GroupClips;

#[derive(Deserialize, JsonSchema)]
pub struct GroupParams {
    pub clips: Vec<PrimPath>,
    /// false: take their groups apart.
    pub on: bool,
}

impl Command for GroupClips {
    type Params = GroupParams;
    type Output = ();
    const ID: &'static str = "clip.group";
    const TITLE: &'static str = "Group / Ungroup";
    const DESCRIPTION: &'static str = "Group clips, so that they are chosen and moved together whatever they are linked with, or take their groups apart.";

    fn run(&self, tx: &mut Transaction<'_>, p: GroupParams) -> Result<(), CommandError> {
        let failed = |why: &str| CommandError::Failed(why.into());
        let first = p.clips.first().ok_or_else(|| failed("no clip"))?;
        let t = sequence_with(tx.stage(), first)?;
        let (all, group): (Vec<_>, _) = match p.on {
            true => {
                let all = p.clips.iter().filter_map(|c| t.clip(c));
                (all.collect(), Fresh::of(tx.stage(), &t).next())
            }
            false => {
                let own = p.clips.iter().filter_map(|c| t.clip(c)?.1.group.as_deref());
                let own: HashSet<&str> = own.collect();
                let of = |c: &Clip| c.group.as_deref().is_some_and(|g| own.contains(g));
                (t.clips().filter(|(_, c)| of(c)).collect(), String::new())
            }
        };
        if all.iter().any(|(track, _)| t.tracks[*track].info.locked) {
            return Err(failed("the track is locked"));
        }
        for (_, clip) in all {
            set(tx, &clip.path, "group", Value::String(group.clone()))?;
        }
        Ok(())
    }
}
