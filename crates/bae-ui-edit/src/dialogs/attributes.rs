//! Paste Attributes and Remove Attributes: which of what clips have is meant. The second was
//! measured box by box (PR-REMOVE-ATTRIBUTES-101 to 117), of the first only how it opens.

use bae_edit::Copied;
use bae_edit::query::TrackKind;
use bae_model::{PrimPath, PrimTree, Stage};
use bae_ui_panels::effects::instance_name;
use bae_ui_panels::table::{Cell, Listed, Row, Value, Values};
use serde_json::{Value as Json, json};

use crate::controls::attrs_of;
use crate::session::EditSession;

pub(crate) const PASTE: &str = "pr.paste_attributes";
pub(crate) const REMOVE: &str = "pr.remove_attributes";

/// One of the two groups of the window.
struct Half {
    kind: TrackKind,
    /// The box over the list, the list, and where its boxes are remembered.
    all: &'static str,
    list: &'static str,
    boxes: &'static str,
    /// The other boxes: each is a group of the Effect Controls of the same name.
    groups: &'static [&'static str],
}

static HALVES: [Half; 2] = [
    Half {
        kind: TrackKind::Video,
        all: "video_effects",
        list: "video_list",
        boxes: "video_boxes",
        groups: &["motion", "opacity", "time"],
    },
    Half {
        kind: TrackKind::Audio,
        all: "audio_effects",
        list: "audio_list",
        boxes: "audio_boxes",
        groups: &["volume", "channel_volume", "panner"],
    },
];

/// An effect of the list.
struct Listing {
    name: String,
    /// Those of the clips that have it; or in what was copied its own name.
    of: Vec<PrimPath>,
    own: String,
    /// Only some of the clips have it.
    some: bool,
}

/// What a window is about.
#[derive(Default)]
pub(super) struct About {
    clips: [Vec<PrimPath>; 2],
    lists: [Vec<Listing>; 2],
    from: [Option<PrimTree>; 2],
}

/// A box of the list, as it is ticked.
#[derive(Clone, Copy, PartialEq)]
enum Tick {
    Off,
    On,
    Partly,
}

fn boxes(values: &Values, half: &Half) -> Vec<Tick> {
    let text = values.get(half.boxes).and_then(Value::text);
    let one = |c| match c {
        '1' => Tick::On,
        '-' => Tick::Partly,
        _ => Tick::Off,
    };
    text.unwrap_or_default().chars().map(one).collect()
}

fn remember(values: &mut Values, half: &Half, list: &[Listing], boxes: &[Tick]) {
    let one = |b: &Tick| match b {
        Tick::Off => '0',
        Tick::On => '1',
        Tick::Partly => '-',
    };
    values.insert(half.boxes, Value::Text(boxes.iter().map(one).collect()));
    // The box over them: on where each is as far on as it can be by itself, a dash where only
    // some are (105, 113 to 116).
    let full = |(b, l): (&Tick, &Listing)| *b == Tick::On || (*b == Tick::Partly && l.some);
    let all = boxes.iter().zip(list).all(full);
    match boxes.iter().all(|b| *b == Tick::Off) {
        true => _ = values.insert(half.all, Value::On(false)),
        false if all => _ = values.insert(half.all, Value::On(true)),
        false => _ = values.remove(half.all),
    }
}

fn effects_of(stage: &Stage, clip: &PrimPath) -> Vec<PrimPath> {
    bae_motion::effect::effects_of(stage, clip)
}

impl About {
    /// What is selected, and what was copied.
    pub fn of(stage: &Stage, session: &EditSession, window: &str) -> Self {
        let mut about = About::default();
        let Some(t) = session.timeline() else {
            return about;
        };
        for path in session.chosen() {
            let Some((track, _)) = t.clip(&path) else {
                continue;
            };
            let kind = t.tracks[track].info.kind;
            if let Some(half) = HALVES.iter().position(|h| h.kind == kind) {
                about.clips[half].push(path);
            }
        }
        for (i, half) in HALVES.iter().enumerate() {
            if window == PASTE {
                let of = |c: &&Copied| c.kind == half.kind.as_str();
                let from = session.copied.iter().find(of).map(|c| &c.clip);
                about.from[i] = from.cloned();
                let folder = from.and_then(|c| c.children.iter().find(|c| c.name == "effects"));
                let all = folder.into_iter().flat_map(|f| &f.children);
                let one = |e: &PrimTree| Listing {
                    name: name_in(e),
                    of: Vec::new(),
                    own: e.name.clone(),
                    some: false,
                };
                about.lists[i] = all.map(one).collect();
                continue;
            }
            // (The same effect of several clips is one line.)
            let list = &mut about.lists[i];
            let mut have: Vec<usize> = Vec::new();
            for clip in &about.clips[i] {
                let mut seen: Vec<usize> = Vec::new();
                for effect in effects_of(stage, clip) {
                    let name = instance_name(stage, &effect);
                    let known =
                        (0..list.len()).find(|n| list[*n].name == name && !seen.contains(n));
                    let at = known.unwrap_or_else(|| {
                        list.push(Listing {
                            name,
                            of: Vec::new(),
                            own: String::new(),
                            some: false,
                        });
                        have.push(0);
                        list.len() - 1
                    });
                    list[at].of.push(effect);
                    have[at] += 1;
                    seen.push(at);
                }
            }
            for (line, have) in list.iter_mut().zip(have) {
                line.some = have < about.clips[i].len();
            }
        }
        about
    }

    fn is_there(&self, window: &str, half: usize) -> bool {
        !self.clips[half].is_empty() && (window != PASTE || self.from[half].is_some())
    }

    /// Everything that can be is on; what is not selected has no part in it (108, 109).
    pub fn opens(&self, window: &str, values: &mut Values) {
        for (i, half) in HALVES.iter().enumerate() {
            let there = self.is_there(window, i);
            for group in half.groups {
                values.insert(*group, Value::On(there));
            }
            let one = |l: &Listing| if l.some { Tick::Partly } else { Tick::On };
            let all: Vec<Tick> = self.lists[i].iter().map(one).collect();
            let all = if there { all } else { Vec::new() };
            remember(values, half, &self.lists[i], &all);
        }
    }

    pub fn is_off(&self, window: &str, control: &str) -> bool {
        HALVES.iter().enumerate().any(|(i, half)| {
            let own = half.groups.contains(&control) || control == half.all || control == half.list;
            let empty = control == half.all && self.lists[i].is_empty();
            own && (!self.is_there(window, i) || empty)
        })
    }

    pub fn is_partly(&self, control: &str) -> bool {
        HALVES.iter().any(|h| h.all == control)
    }

    /// The box over a list was clicked: all of them are as it is (103, 104, 116 and 117).
    pub fn changed(&self, control: &str, values: &mut Values) {
        for (half, list) in HALVES.iter().zip(&self.lists) {
            if half.all == control {
                let to = match values.get(half.all) {
                    Some(Value::On(false)) => Tick::Off,
                    _ => Tick::On,
                };
                remember(values, half, list, &vec![to; list.len()]);
            }
        }
    }

    pub fn rows(&self, list: &str) -> usize {
        let half = HALVES.iter().position(|h| h.list == list);
        half.map_or(0, |i| self.lists[i].len())
    }

    pub fn row(&self, list: &str, i: usize, values: &Values) -> Row {
        let found = HALVES.iter().zip(&self.lists).find(|(h, _)| h.list == list);
        let Some((half, line)) = found.and_then(|(h, l)| Some((h, l.get(i)?))) else {
            return Row::default();
        };
        let now = boxes(values, half).get(i).copied().unwrap_or(Tick::Off);
        Row {
            id: i.to_string(),
            cells: vec![
                match now {
                    Tick::Off => Cell::On(false),
                    Tick::On => Cell::On(true),
                    Tick::Partly => Cell::Partly,
                },
                line.name.as_str().into(),
            ],
            ..Row::default()
        }
    }

    /// A box of the list, or its line: off and on again, where only some clips have it to the
    /// dash (105, 113 to 115).
    pub fn listed(&self, list: &str, did: &Listed, values: &mut Values) {
        let row = match did {
            Listed::Switch { row, .. } => row,
            Listed::Select(rows) if rows.len() == 1 => &rows[0],
            _ => return,
        };
        let found = HALVES.iter().zip(&self.lists).find(|(h, _)| h.list == list);
        let (Some((half, lines)), Ok(i)) = (found, row.parse::<usize>()) else {
            return;
        };
        let mut all = boxes(values, half);
        let (Some(now), Some(line)) = (all.get(i).copied(), lines.get(i)) else {
            return;
        };
        all[i] = match (now, line.some) {
            (Tick::Off, true) => Tick::Partly,
            (Tick::Off, false) => Tick::On,
            _ => Tick::Off,
        };
        remember(values, half, lines, &all);
    }

    /// The commands for it. (Where nothing is on nothing is done: 111.)
    pub fn runs(
        &self,
        stage: &Stage,
        session: &EditSession,
        window: &str,
        values: &serde_json::Map<String, Json>,
    ) -> Option<(&'static str, Json)> {
        let on = |id: &str| values.get(id).and_then(Json::as_bool) == Some(true);
        let mut of = Values::new();
        let mut parts = Vec::new();
        for (i, half) in HALVES.iter().enumerate() {
            let text = values.get(half.boxes).and_then(Json::as_str);
            of.insert(half.boxes, Value::Text(text.unwrap_or_default().to_owned()));
            let chosen = boxes(&of, half);
            let chosen = self.lists[i].iter().zip(chosen);
            let chosen: Vec<&Listing> = chosen
                .filter(|(_, b)| *b != Tick::Off)
                .map(|(l, _)| l)
                .collect();
            let groups = half.groups.iter().filter(|g| on(g)).copied();
            let attrs: Vec<String> = groups.flat_map(|g| attrs_of(session, g)).collect();
            parts.push((chosen, attrs));
        }
        if window == PASTE {
            // (A picture and its sound are two of them: one step all the same.)
            let one = |i: usize| {
                let (chosen, attrs) = &parts[i];
                let effects: Vec<_> = chosen.iter().map(|l| &l.own).collect();
                let from = self.from[i].as_ref()?;
                self.is_there(window, i).then(|| {
                    json!({
                        "from": from, "clips": self.clips[i], "attrs": attrs,
                        "effects": effects, "scale_times": on("scale_times"),
                    })
                })
            };
            let all: Vec<Json> = [0, 1].into_iter().filter_map(one).collect();
            return (!all.is_empty()).then(|| ("clip.paste_attributes", json!({ "all": all })));
        }
        let mut clips = Vec::new();
        for (i, (chosen, attrs)) in parts.iter().enumerate() {
            for clip in &self.clips[i] {
                let view = stage.prim(clip);
                let said = |a: &&String| view.as_ref().is_some_and(|v| v.attr(a).is_some());
                let own = chosen.iter().flat_map(|l| &l.of);
                let folder = clip.child("effects").ok();
                let own: Vec<_> = own.filter(|e| e.parent() == folder).collect();
                let attrs: Vec<_> = attrs.iter().filter(said).collect();
                clips.push(json!({"clip": clip, "attrs": attrs, "effects": own}));
            }
        }
        (!clips.is_empty()).then(|| ("clip.clear_attributes", json!({ "clips": clips })))
    }
}

/// What an effect that was copied is called.
fn name_in(effect: &PrimTree) -> String {
    let said = |attr: &str| {
        let value = effect.spec.attrs.get(attr)?.value.as_ref()?;
        Some(value.as_str()?.to_owned()).filter(|n| !n.is_empty())
    };
    let name = said("name").or_else(|| said("match_name"));
    name.unwrap_or_else(|| effect.name.clone())
}
