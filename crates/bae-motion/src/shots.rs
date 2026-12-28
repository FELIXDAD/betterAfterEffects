//! What is done with a clip where its film goes from one shot to the next (Scene Edit Detection of
//! the edit workspace): it is cut there, marked, or its shots become subclips in a bin. What
//! Premiere calls them was not measured.

use bae_edit::Timeline;
use bae_edit::commands::{Razor, RazorParams};
use bae_edit::{MakeParams, MakePart, query};
use bae_model::{Command, CommandError, PrimPath, Time, Transaction};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::comp::CreateFolder;
use crate::markers::AddMarker;
use crate::util::fail;

pub struct ApplyShots;

#[derive(Deserialize, JsonSchema)]
pub struct ApplyShotsParams {
    pub clip: PrimPath,
    /// Where a shot begins, in the time of the clip's source.
    pub times: Vec<Time>,
    /// The clip is cut there, and what it is linked with.
    #[serde(default)]
    pub cut: bool,
    /// Its source is marked there.
    #[serde(default)]
    pub markers: bool,
    /// The name of a new bin, with a subclip for each shot.
    pub bin: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Shots {
    /// How many there are in the clip.
    pub shots: usize,
}

impl Command for ApplyShots {
    type Params = ApplyShotsParams;
    type Output = Shots;
    const ID: &'static str = "clip.apply_scene_edits";
    const TITLE: &'static str = "Apply Detections";
    const DESCRIPTION: &'static str = "Cut a clip where its film goes from one shot to the next, mark its source there, or make a bin with a subclip of each shot. One undo step.";

    fn run(&self, tx: &mut Transaction<'_>, p: ApplyShotsParams) -> Result<Shots, CommandError> {
        let nothing = || fail(format!("{} is not a clip of footage", p.clip));
        let sequence = query::sequence_of(tx.stage(), &p.clip).ok_or_else(nothing)?;
        let t = Timeline::read(tx.stage(), &sequence).ok_or_else(nothing)?;
        let (track, clip) = t.clip(&p.clip).ok_or_else(nothing)?;
        let source = clip.source.clone().ok_or_else(nothing)?;
        let place = clip.place;
        let ends = [place.start(), place.end()].map(|t| place.clip_time(t));
        let (first, last) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
        let mut times = p.times;
        times.retain(|t| *t > first && *t < last);
        times.sort_unstable();
        times.dedup();
        if let Some(name) = &p.bin {
            let parent = source.parent().filter(|p| !p.is_root());
            let folder = json!({ "name": name, "parent": parent });
            let folder = CreateFolder.run(tx, params(folder)?)?.path;
            let called = crate::query::display_name_of(tx.stage(), &source);
            let mut all = vec![first];
            all.extend(&times);
            all.push(last);
            for (i, shot) in all.windows(2).enumerate() {
                let part = MakeParams {
                    source: source.clone(),
                    from: Some(shot[0]),
                    to: Some(shot[1]),
                    name: Some(format!("{called} {:02}", i + 1)),
                    parent: Some(folder.clone()),
                    restrict: true,
                };
                MakePart.run(tx, part)?;
            }
        }
        if p.markers {
            let owner = query::marked(tx.stage(), &source);
            for time in &times {
                AddMarker.run(tx, params(json!({ "owner": owner, "time": time }))?)?;
            }
        }
        if p.cut {
            let rate = t.sequence.frame_rate;
            for time in &times {
                let at = bae_edit::nearest_frame(rate, place.time_of(*time));
                if at <= place.start() || at >= place.end() {
                    continue;
                }
                let cut = RazorParams {
                    sequence: sequence.clone(),
                    at,
                    tracks: Some(vec![t.tracks[track].info.path.clone()]),
                    linked: true,
                };
                Razor.run(tx, cut)?;
            }
        }
        Ok(Shots {
            shots: times.len() + 1,
        })
    }
}

fn params<T: serde::de::DeserializeOwned>(params: serde_json::Value) -> Result<T, CommandError> {
    serde_json::from_value(params).map_err(|e| fail(e.to_string()))
}
