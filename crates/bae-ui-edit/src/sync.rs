//! What was recorded at the same time laid over each other: Create Multi-Camera Source Sequence
//! and Synchronize Clips. The same moment in all of them is found by where they begin or end, by
//! their timecodes, by their first markers or by what they sound like. How the windows open is
//! PR-MULTI-CAMERA-101; what comes of them was not measured.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_edit::query::{self, TrackKind};
use bae_media::align;
use bae_media::conform::ConformedAudio;
use bae_model::{AssetFile, PrimPath, Stage, Time, UNDO_GROUP, UndoGroup};
use bae_render::AssetFiles;
use bae_ui::action::ids::NOTICE;
use bae_ui::files::ProjectFile;
use bae_ui::{Actions, Invocation, PanelContext, tr};
use serde_json::{Value as Json, json};

use crate::session::{EditSession, SharedEdit};

/// From the windows, with what they say.
pub(crate) const MULTICAM: &str = "edit.multicam";
pub(crate) const SYNCHRONIZE: &str = "edit.synchronize";
pub(crate) const MULTICAM_WINDOW: &str = "pr.multicam";
pub(crate) const SYNCHRONIZE_WINDOW: &str = "pr.synchronize";

/// Something that was recorded, and from where to where it is meant.
#[derive(Clone, Debug, PartialEq)]
struct Take {
    source: PrimPath,
    ends: (Time, Time),
}

/// The footage that is selected in the project, for a camera each, in the order it was selected.
fn takes(session: &EditSession, stage: &Stage) -> Vec<Take> {
    let marks = |item: &PrimPath| {
        let source = session.source.as_ref().map(|s| s.lock().marks_of(item));
        source.unwrap_or_default()
    };
    let own = session.items.iter().filter_map(|item| {
        let of = query::source(stage, item)?;
        let all = of.duration.map(|long| (Time::ZERO, long));
        let (first, last) = of.part.or(all)?;
        let (from, to) = marks(item);
        Some(Take {
            source: item.clone(),
            ends: (from.unwrap_or(first), to.unwrap_or(last)),
        })
    });
    own.collect()
}

/// The timecode a source begins with.
fn begins(stage: &Stage, source: &PrimPath) -> Time {
    let own = bae_edit::Timeline::read(stage, source).map(|t| t.sequence.start_timecode);
    own.unwrap_or_default()
}

/// The same moment in each of them, in the time of each. `None`: one of them says nothing of it.
/// (By their sound: [`by_sound`].)
fn moments(stage: &Stage, takes: &[Take], params: &Json) -> Option<Vec<Time>> {
    let own = takes.iter();
    match params["point"].as_str().unwrap_or("in") {
        "out" | "end" => Some(own.map(|t| t.ends.1).collect()),
        "timecode" => {
            let hour = 3600 * Time::FLICKS_PER_SECOND;
            let zeros = own.map(|t| match params["ignore_hours"] == json!(true) {
                true => Time(begins(stage, &t.source).0.rem_euclid(hour)),
                false => begins(stage, &t.source),
            });
            let zeros: Vec<Time> = zeros.collect();
            let last = zeros.iter().max().copied().unwrap_or_default();
            Some(zeros.into_iter().map(|zero| last - zero).collect())
        }
        "marker" => {
            // (Of its markers the first in what is meant of it.)
            let first = own.map(|t| {
                let all = query::markers(stage, &t.source).into_iter();
                let mut here = all.filter(|m| m.time >= t.ends.0 && m.time < t.ends.1);
                here.next().map(|m| m.time)
            });
            first.collect()
        }
        _ => Some(own.map(|t| t.ends.0).collect()),
    }
}

/// The files of the takes, to be listened to on another thread.
struct Listens {
    files: Vec<Option<AssetFile>>,
    project: Option<PathBuf>,
    cache: Option<Arc<ConformedAudio>>,
}

impl Listens {
    fn new(cx: &PanelContext<'_>, takes: &[Take]) -> Self {
        let file = |t: &Take| {
            let view = cx.stage.prim(&query::whole(cx.stage, &t.source))?;
            AssetFile::from_prim(&view)
        };
        Listens {
            files: takes.iter().map(file).collect(),
            project: cx.resources.get::<ProjectFile>().and_then(|p| p.get()),
            cache: cx.resources.get::<Arc<ConformedAudio>>().cloned(),
        }
    }

    /// The same moment in each of them. What is wrong is said by the file's name.
    fn moments(self) -> Result<Vec<Time>, String> {
        let assets = AssetFiles::open(self.project.as_deref());
        let named = |path: &Path| {
            let name = path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let mut first = None;
        let mut out = Vec::new();
        for file in self.files {
            let silent = || tr("There is a clip without a sound among them.").to_owned();
            let file = file.ok_or_else(silent)?;
            let path = assets.resolve_file(&file).ok().flatten();
            let path = path.unwrap_or_else(|| PathBuf::from(&file.original));
            let peaks = ConformedAudio::peaks(self.cache.as_deref(), &path);
            let peaks = peaks.map_err(|e| format!("{}: {e}", named(&path)))?;
            out.push(match &first {
                None => {
                    first = Some(peaks);
                    Time::ZERO
                }
                Some(first) => align::shift(first, &peaks).ok_or_else(|| {
                    let said = tr("“{file}” sounds like nothing in the first one.");
                    said.replace("{file}", &named(&path))
                })?,
            });
        }
        Ok(out)
    }
}

/// Finds the moments, and sends the commands `then` makes of them.
fn with_moments(
    cx: &mut PanelContext<'_>,
    takes: &[Take],
    params: &Json,
    then: impl FnOnce(Vec<Time>) -> Vec<Invocation> + Send + 'static,
) {
    if params["point"] != "audio" {
        return match moments(cx.stage, takes, params) {
            Some(all) => {
                for inv in then(all) {
                    cx.invoke_with(&inv.id, inv.params);
                }
            }
            None => cx.notice("There is a clip without a marker among them."),
        };
    }
    let Some(actions) = cx.resources.get::<Actions>().cloned() else {
        return;
    };
    let listens = Listens::new(cx, takes);
    let work = move || match listens.moments() {
        Ok(all) => then(all).into_iter().for_each(|inv| actions.send(inv)),
        Err(why) => actions.send(Invocation::with_params(NOTICE, json!({ "text": why }))),
    };
    cx.notice("Listening to the clips…");
    let thread = std::thread::Builder::new().name("synchronize".into());
    if let Err(why) = thread.spawn(work) {
        cx.notice(why.to_string());
    }
}

/// Whether there is enough selected for one of the windows.
pub(crate) fn can(session: &EditSession, stage: &Stage, id: &str) -> bool {
    match id {
        MULTICAM_WINDOW => takes(session, stage).len() > 1,
        _ => session.chosen().len() > 1,
    }
}

/// What the name of the sequence begins with: the first camera's.
pub(crate) fn name(session: &EditSession, stage: &Stage) -> Option<String> {
    let first = session.items.first()?;
    let name = crate::name_of(stage, first);
    let stem = Path::new(&name).file_stem()?;
    Some(stem.to_string_lossy().into_owned())
}

pub(crate) fn run(shared: &SharedEdit, cx: &mut PanelContext<'_>, id: &str, params: &Json) {
    let mut session = shared.lock();
    session.sync(cx.stage);
    match id {
        MULTICAM => create(&mut session, cx, params),
        _ => synchronize(&session, cx, params),
    }
}

fn create(session: &mut EditSession, cx: &mut PanelContext<'_>, params: &Json) {
    let all = takes(session, cx.stage);
    if all.len() < 2 {
        return cx.notice("Select the clip of each camera in the project panel first.");
    }
    let word = |key: &str| params[key].as_str().unwrap_or_default();
    let own = word("name").trim();
    let name = match (word("naming"), name(session, cx.stage)) {
        ("custom", _) | (_, None) => own.to_owned(),
        (_, Some(first)) => format!("{first} {own}").trim().to_owned(),
    };
    let name = match name.is_empty() {
        true => tr("Multicam").to_owned(),
        false => name,
    };
    let called = |i: usize, t: &Take| match word("cameras") {
        "clips" => crate::name_of(cx.stage, &t.source),
        _ => format!("{} {}", tr("Camera"), i + 1),
    };
    let called: Vec<String> = { all.iter().enumerate() }
        .map(|(i, t)| called(i, t))
        .collect();
    let sounds = match word("audio") {
        "all" => "all",
        "switch" => "switch",
        _ => "camera_1",
    };
    let parent = crate::project::folder_of(session, cx.stage);
    session.awaits(cx.stage);
    let takes = all.clone();
    with_moments(cx, &takes, params, move |moments| {
        let cameras = all.iter().zip(moments).zip(called);
        let cameras = cameras.map(|((t, sync), name)| {
            json!({
                "source": t.source, "from": t.ends.0, "to": t.ends.1, "sync": sync, "name": name,
            })
        });
        let cameras: Vec<Json> = cameras.collect();
        let params = json!({
            "name": name, "parent": parent, "cameras": cameras, "sounds": sounds,
        });
        vec![Invocation::with_params("multicam.create", params)]
    });
}

/// The selected clips, each moved so that the moment is where it is in the first one: the one on
/// the lowest video track. What is linked goes along.
fn synchronize(session: &EditSession, cx: &mut PanelContext<'_>, params: &Json) {
    let Some(t) = session.timeline() else { return };
    let mut links = Vec::new();
    let mut own = Vec::new();
    let chosen = session.chosen();
    let mut all: Vec<_> = chosen.iter().filter_map(|c| t.clip(c)).collect();
    // (Pictures first, and of what is linked one: its sound goes along.)
    all.sort_by_key(|(track, c)| {
        let info = &t.tracks[*track].info;
        (info.kind != TrackKind::Video, info.number, c.place.start())
    });
    for (_, clip) in all {
        let Some(source) = &clip.source else { continue };
        if clip.link.is_some() {
            if links.contains(&clip.link) {
                continue;
            }
            links.push(clip.link.clone());
        }
        let ends = [clip.place.start(), clip.place.end()].map(|t| clip.place.clip_time(t));
        let take = Take {
            source: source.clone(),
            ends: (ends[0].min(ends[1]), ends[0].max(ends[1])),
        };
        own.push((take, clip.path.clone(), clip.place));
    }
    if own.len() < 2 {
        return cx.notice("Select the clips that belong together first.");
    }
    let takes: Vec<Take> = own.iter().map(|(t, ..)| t.clone()).collect();
    with_moments(cx, &takes, params, move |moments| {
        let mut there = own.iter().zip(moments).map(|((_, clip, place), moment)| {
            let at = place.time_of(moment);
            (clip, at)
        });
        let Some((_, first)) = there.next() else {
            return Vec::new();
        };
        let group = UndoGroup::new();
        let moves = there.filter(|(_, at)| *at != first).map(|(clip, at)| {
            let params = json!({
                "clips": [clip], "by": first - at, "linked": true, "markers": false,
                (UNDO_GROUP): group,
            });
            Invocation::with_params("clip.move", params)
        });
        moves.collect()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A film whose timecode begins at an hour and ten seconds, and one at ten hours and four:
    /// by timecode with and without the hours, and by their ends.
    #[test]
    fn the_same_moment() {
        let mut stage = Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let commands = bae_model::CommandRegistry::with_builtins();
        let mut run = |id: &str, params: Json| {
            commands.execute(&mut stage, &author, id, params).unwrap();
        };
        let rate = json!({"type": "frame_rate", "value": {"num": 25, "den": 1}});
        for (path, first) in [("/a", 25 * 3610), ("/b", 25 * 36_004)] {
            run("prim.create", json!({"path": path, "prim_type": "Asset"}));
            let long = json!({"type": "time", "value": Time::from_seconds(60.0)});
            for (attr, value) in [
                ("frame_rate", rate.clone()),
                ("duration", long),
                (
                    "timecode:start_frame",
                    json!({"type": "int", "value": first}),
                ),
            ] {
                run(
                    "attr.set",
                    json!({"path": path, "attr": attr, "value": value}),
                );
            }
        }
        let s = Time::from_seconds;
        let take = |path: &str, from: f64, to: f64| Take {
            source: PrimPath::new(path).unwrap(),
            ends: (s(from), s(to)),
        };
        let takes = [take("/a", 1.0, 20.0), take("/b", 0.0, 30.0)];
        let at = |params: Json| moments(&stage, &takes, &params);
        assert_eq!(at(json!({"point": "in"})), Some(vec![s(1.0), s(0.0)]));
        assert_eq!(at(json!({"point": "out"})), Some(vec![s(20.0), s(30.0)]));
        let hours = at(json!({"point": "timecode"})).unwrap();
        assert_eq!(hours[0] - hours[1], s(9.0 * 3600.0 - 6.0));
        let without = json!({"point": "timecode", "ignore_hours": true});
        assert_eq!(at(without), Some(vec![s(0.0), s(6.0)]));
        assert_eq!(at(json!({"point": "marker"})), None);
    }
}
