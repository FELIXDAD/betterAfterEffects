//! What the shell asks of the edit workspace ([`bae_ui::Craft`]): what is selected, which
//! sequences are open and where they stand, and that it plays.

use bae_edit::query::{self, TrackKind};
use bae_model::{PrimPath, PrimType, Stage, Time, Value as Attr};
use bae_ui::craft::{At, ClipEnd, Craft, Opened, Part, Playback, Selection};
use bae_ui::tr;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::WORKSPACE;
use crate::session::{EditSession, SharedEdit, WeakEdit};

/// Under this key of a project's view: the sequences that were open, in their order.
const KEY: &str = "edit";

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    open: Vec<Open>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<PrimPath>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Open {
    path: PrimPath,
    #[serde(default)]
    time: Time,
    /// How much larger the tracks of pictures and of sounds are, and those that are of a height of
    /// their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    zoom: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    high: Vec<(PrimPath, f32)>,
}

impl Open {
    fn of(session: &EditSession, path: PrimPath) -> Self {
        let (zoom, mut high) = match session.view_of(&path) {
            Some(view) => (view.zoom, view.high.clone().into_iter().collect()),
            None => ([1.0; 2], Vec::new()),
        };
        high.sort_by(|a, b| a.0.cmp(&b.0));
        Open {
            time: session.playhead_of(&path),
            path,
            zoom: Some(zoom).filter(|z| *z != [1.0; 2]),
            high,
        }
    }
}

/// Weak: the registry is not what keeps the session, which has the sound device.
pub(crate) struct EditCraft(WeakEdit);

impl EditCraft {
    pub fn new(program: &SharedEdit) -> Self {
        EditCraft(program.downgrade())
    }

    fn ask<R: Default>(&self, f: impl FnOnce(&mut EditSession) -> R) -> R {
        let session = self.0.upgrade();
        session.map(|s| f(&mut s.lock())).unwrap_or_default()
    }
}

impl Craft for EditCraft {
    fn workspace(&self) -> &str {
        WORKSPACE
    }

    fn selection(&self) -> Selection {
        self.ask(|s| {
            let clips = s.chosen().into_iter().map(Part::Clip);
            let ends = s.points.iter().flat_map(|p| &p.ends);
            let ends = ends.map(|(clip, edge)| Part::Edit {
                clip: clip.clone(),
                end: match edge {
                    bae_edit::Edge::In => ClipEnd::In,
                    bae_edit::Edge::Out => ClipEnd::Out,
                },
            });
            let fade = s.fade().cloned().into_iter().map(Part::Transition);
            let mut markers: Vec<_> = s.marked.iter().cloned().collect();
            markers.sort_unstable();
            let markers = markers.into_iter().map(Part::Marker);
            let items = s.items.iter().cloned().map(Part::Item);
            Selection {
                open: s.active.clone(),
                time: s.active.is_some().then(|| s.playhead()),
                parts: clips
                    .chain(ends)
                    .chain(fade)
                    .chain(markers)
                    .chain(items)
                    .collect(),
            }
        })
    }

    fn open(&self) -> Vec<PrimPath> {
        self.ask(|s| s.open.clone())
    }

    fn time_of(&self, stage: &Stage, prim: &PrimPath) -> Option<At> {
        let sequence = query::sequence_of(stage, prim)?;
        let time = self.ask(|s| s.playhead_of(&sequence));
        // (Of an effect, or what else is of a clip, the clip's.)
        let mut above = std::iter::once(prim.clone()).chain(prim.ancestors());
        let clip = above.find_map(|p| query::clip(stage, &p, 0));
        let own = clip.map_or(time, |c| c.place.clip_time(time));
        Some(At { time, own })
    }

    fn playback(&self) -> Playback {
        self.ask(|s| Playback {
            playing: s.plays().is_some(),
            ..Playback::default()
        })
    }

    fn show(&self, stage: &Stage, what: &PrimPath, time: Option<Time>) -> bool {
        let (Some(sequence), Some(session)) = (query::sequence_of(stage, what), self.0.upgrade())
        else {
            return false;
        };
        let mut s = session.lock();
        s.show(&sequence);
        s.sync(stage);
        if let Some(time) = time {
            s.go_to(time);
        }
        let is = |t: PrimType| stage.prim(what).is_some_and(|v| v.is_a(&t));
        if is(PrimType::CLIP) {
            s.select(what, false, false);
        } else if is(PrimType::MARKER) {
            s.marked = [what.clone()].into();
        }
        true
    }

    fn in_front(&self, front: bool) {
        if !front {
            self.ask(EditSession::rest);
        }
    }

    fn project_opened(&self, project: &Opened<'_>) {
        let saved = project.view.get(KEY).cloned().map(serde_json::from_value);
        let saved: Saved = saved.and_then(Result::ok).unwrap_or_default();
        self.ask(|s| {
            s.forget();
            for one in saved.open {
                if query::is_sequence(project.stage, &one.path) {
                    s.show(&one.path);
                    s.sync(project.stage);
                    s.go_to(one.time);
                    if let Some(view) = s.view() {
                        view.zoom = one.zoom.unwrap_or(view.zoom);
                        view.high.extend(one.high);
                    }
                }
            }
            if let Some(active) = saved.active.filter(|p| s.open.contains(p)) {
                s.show(&active);
            }
            // (One that says nothing of it shows its first sequence.)
            s.sync(project.stage);
        });
    }

    fn save_view(&self, view: &mut Map<String, Value>) {
        let own = self.ask(|s| {
            let open = s.open.clone().into_iter();
            let open = open.map(|path| Open::of(s, path));
            Saved {
                open: open.collect(),
                active: s.active.clone(),
            }
        });
        // (Nothing is open: what another program wrote stays as it is.)
        if !own.open.is_empty()
            && let Ok(own) = serde_json::to_value(own)
        {
            view.insert(KEY.to_owned(), own);
        }
    }

    fn name_of(&self, stage: &Stage, prim: &PrimPath, attr: &str) -> Option<(String, String)> {
        query::sequence_of(stage, prim)?;
        Some((owner_name(stage, prim), attr_name(attr)))
    }
}

/// What a prim of a sequence is called: a clip as its source if it has no name of its own.
fn owner_name(stage: &Stage, prim: &PrimPath) -> String {
    let text = |p: &PrimPath, attr: &str| {
        let view = stage.prim(p)?;
        let own = view.value(attr).and_then(Attr::as_str)?;
        (!own.is_empty()).then(|| own.to_owned())
    };
    let of = |t: PrimType| {
        let mut up = std::iter::once(prim.clone()).chain(prim.ancestors());
        up.find(|p| stage.prim(p).is_some_and(|v| v.is_a(&t)))
    };
    if let Some(clip) = of(PrimType::CLIP) {
        let source = stage.prim(&clip);
        let source = source.and_then(|v| v.value("source")?.as_prim_ref().cloned());
        let named = text(&clip, "name").or_else(|| text(&source?, "name"));
        return named.unwrap_or_else(|| tr("Clip").to_owned());
    }
    if let Some(track) = of(PrimType::TRACK) {
        let all = query::sequence_of(stage, &track).map(|s| query::tracks(stage, &s));
        let own = all.into_iter().flatten().find(|t| t.path == track);
        if let Some(own) = own {
            let letter = match own.kind {
                TrackKind::Audio => "A",
                TrackKind::Caption => "C",
                TrackKind::Submix => "S",
                _ => "V",
            };
            return format!("{letter}{}", own.number);
        }
    }
    text(prim, "name").unwrap_or_else(|| prim.name().to_owned())
}

/// What is said of an attribute; those of what a clip does in time are one thing to the user.
fn attr_name(attr: &str) -> String {
    let known = match attr {
        "anchor" | "head" | "tail" | "anchor_source" => "Position in the sequence",
        "speed" | "reverse" => "Speed/Duration",
        "enabled" => "Enable",
        "name" => "Name",
        "link" => "Link",
        "locked" => "Toggle Track Lock",
        "muted" => "Mute Track",
        "solo" => "Solo Track",
        "sync_lock" => "Toggle Sync Lock",
        "mark_in" => "Mark In",
        "mark_out" => "Mark Out",
        "transform:position" => "Position",
        "transform:scale" => "Scale",
        "transform:rotation" => "Rotation",
        "transform:anchor_point" => "Anchor Point",
        "transform:opacity" => "Opacity",
        "audio:volume" => "Volume",
        _ => return attr.to_owned(),
    };
    tr(known).to_owned()
}

#[cfg(test)]
mod tests {
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;

    use super::*;

    #[test]
    fn a_project_opens_where_it_was_left() {
        let mut commands = CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        let author = AuthorId::new("user:test").unwrap();
        let mut stage = Stage::new();
        let run = |stage: &mut Stage, id: &str, params: Value| {
            let done = commands.execute(stage, &author, id, params);
            done.unwrap_or_else(|e| panic!("{id}: {e}")).output
        };
        run(
            &mut stage,
            "prim.create",
            json!({"path": "/film", "prim_type": "Asset"}),
        );
        for (attr, value) in [
            (
                "duration",
                json!({"type": "time", "value": Time::from_seconds(20.0)}),
            ),
            ("has_video", json!({"type": "bool", "value": true})),
            ("name", json!({"type": "string", "value": "Beach"})),
        ] {
            let params = json!({"path": "/film", "attr": attr, "value": value});
            run(&mut stage, "attr.set", params);
        }
        let mut made = Vec::new();
        for name in ["One", "Two"] {
            let out = run(&mut stage, "sequence.create", json!({"name": name}));
            run(
                &mut stage,
                "clip.place",
                json!({"source": "/film", "at": Time::ZERO, "video": out["video_tracks"][0]}),
            );
            // (Another one, that begins four seconds into its source.)
            let s = Time::from_seconds;
            run(
                &mut stage,
                "clip.place",
                json!({"source": "/film", "at": s(30.0), "source_in": s(4.0), "video": out["video_tracks"][0]}),
            );
            made.push(PrimPath::new(out["sequence"].as_str().unwrap()).unwrap());
        }
        let (program, _source) = SharedEdit::both();
        let craft = EditCraft::new(&program);
        let opened = |craft: &EditCraft, view: &Map<String, Value>| {
            craft.project_opened(&Opened {
                resources: &bae_app::Resources::new(),
                stage: &stage,
                place: None,
                view,
                from: None,
            });
        };
        // One that says nothing shows its first sequence.
        opened(&craft, &Map::new());
        assert_eq!(craft.open(), [made[0].clone()]);
        assert!(craft.show(&stage, &made[1], Some(Time::from_seconds(2.0))));
        assert!(!craft.show(&stage, &PrimPath::new("/film").unwrap(), None));
        // (Its tracks are as high as they were, too.)
        let track = made[1].child("low").unwrap();
        {
            let mut s = program.lock();
            let view = s.view().unwrap();
            view.zoom = [1.25, 1.0];
            view.high.insert(track.clone(), 90.0);
        }
        let mut view = Map::from_iter([("comps".to_owned(), json!([]))]);
        craft.save_view(&mut view);
        assert!(view.contains_key("comps") && view.contains_key("edit"));

        let (again, _source) = SharedEdit::both();
        let craft = EditCraft::new(&again);
        opened(&craft, &view);
        assert_eq!(craft.open(), made);
        let now = craft.selection();
        assert_eq!(now.open.as_ref(), Some(&made[1]));
        assert_eq!(now.time, Some(Time::from_seconds(2.0)));
        {
            let mut s = again.lock();
            let view = s.view().unwrap();
            assert_eq!((view.zoom, view.high[&track]), ([1.25, 1.0], 90.0));
        }
        // A clip opens the sequence it is in and is selected.
        let clip = {
            let mut s = again.lock();
            s.show(&made[0]);
            s.sync(&stage);
            let t = s.timeline().unwrap().clone();
            t.clips().next().unwrap().1.path.clone()
        };
        assert!(craft.show(&stage, &clip, None));
        assert_eq!(craft.selection().parts, [Part::Clip(clip.clone())]);
        let name = craft.name_of(&stage, &clip, "transform:position").unwrap();
        assert_eq!(name.0, "Beach");
        assert!(
            craft
                .name_of(&stage, &PrimPath::new("/film").unwrap(), "name")
                .is_none()
        );
        // An effect of a clip has the clip's time, wherever the sequence is; a file has none.
        let late = {
            let mut s = again.lock();
            s.go_to(Time::from_seconds(32.0));
            let t = s.timeline().unwrap().clone();
            t.clips().last().unwrap().1.path.clone()
        };
        let effect = late.child("effects").unwrap().child("blur").unwrap();
        let at = craft.time_of(&stage, &effect).unwrap();
        assert_eq!(at.time, Time::from_seconds(32.0));
        assert_eq!(at.own, Time::from_seconds(6.0));
        let film = PrimPath::new("/film").unwrap();
        assert_eq!(craft.time_of(&stage, &film), None);
        // Nothing is kept that keeps the session.
        drop((again, _source));
        assert!(craft.open().is_empty());
    }
}
