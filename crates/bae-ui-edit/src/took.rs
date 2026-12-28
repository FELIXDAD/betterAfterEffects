//! What is copied in Effect Controls and put on other clips: keyframes, which come to lie from
//! the playhead on, as far apart as they were, and effects with all they are set to. And the menu
//! of a keyframe.

use bae_edit::Timeline;
use bae_edit::query::{Clip, TrackKind};
use bae_model::effect::MASK_ATTR;
use bae_model::{Keyframe, PrimPath, PrimTree, PrimType, Stage, Time};
use bae_motion::effect::effects_of;
use bae_motion::{CopiedKey, KeyRef, PasteKeysItem, query};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::key_ways::{self, Way};
use egui::Ui;
use serde_json::json;

use crate::habits::Habits;
use crate::windows::{self, State};

/// Of the pictures, and of the sounds.
#[derive(Clone, Debug)]
pub(crate) enum Took {
    Keys([Vec<Row>; 2]),
    Effects([Vec<PrimTree>; 2]),
}

/// Keyframes of one property.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    of: Of,
    attr: String,
    /// How long after the first of all, on the timeline.
    keys: Vec<(Time, Keyframe)>,
}

/// What of a clip has them: itself, the how-many-th effect of a kind, or a mask.
#[derive(Clone, Debug, PartialEq)]
enum Of {
    Clip,
    Effect(String, usize),
    Mask(usize),
}

fn kind_of(stage: &Stage, effect: &PrimPath) -> Option<String> {
    let view = stage.prim(effect)?;
    Some(view.value("match_name")?.as_str()?.to_owned())
}

fn masks(stage: &Stage, clip: &PrimPath) -> Vec<PrimPath> {
    let all = clip.child("masks").map(|of| stage.children(&of).to_vec());
    all.unwrap_or_default()
}

/// The effects of `clip` that are of `kind`.
fn same(stage: &Stage, clip: &PrimPath, kind: &str) -> Vec<PrimPath> {
    let mut all = effects_of(stage, clip);
    all.retain(|e| kind_of(stage, e).as_deref() == Some(kind));
    all
}

impl Of {
    fn new(stage: &Stage, clip: &PrimPath, prim: &PrimPath) -> Option<Self> {
        if prim == clip {
            return Some(Of::Clip);
        }
        if let Some(i) = masks(stage, clip).iter().position(|m| m == prim) {
            return Some(Of::Mask(i));
        }
        let kind = kind_of(stage, prim)?;
        let i = same(stage, clip, &kind).iter().position(|e| e == prim)?;
        Some(Of::Effect(kind, i))
    }

    /// The same on another clip.
    fn on(&self, stage: &Stage, clip: &PrimPath) -> Option<PrimPath> {
        match self {
            Of::Clip => Some(clip.clone()),
            Of::Mask(i) => masks(stage, clip).get(*i).cloned(),
            Of::Effect(kind, i) => {
                let all = same(stage, clip, kind);
                all.get(*i).or(all.last()).cloned()
            }
        }
    }
}

/// The clip `prim` is, or is of, and whether it is a sound.
fn clip_of<'t>(t: &'t Timeline, prim: &PrimPath) -> Option<(usize, &'t Clip)> {
    let above = std::iter::successors(Some(prim.clone()), PrimPath::parent);
    let (track, clip) = above.take(4).find_map(|p| t.clip(&p))?;
    let sound = t.tracks[track].info.kind == TrackKind::Audio;
    Some((usize::from(sound), clip))
}

impl Took {
    pub fn keys(stage: &Stage, t: &Timeline, keys: &[KeyRef]) -> Option<Self> {
        let at = |k: &KeyRef| Some(clip_of(t, &k.path)?.1.place.time_of(k.time));
        let first = keys.iter().filter_map(at).min()?;
        let mut all: [Vec<Row>; 2] = Default::default();
        for key in keys {
            let spec = query::attr_spec(stage, &key.path, &key.attr);
            let own = spec.and_then(|s| s.keyframes.get(&key.time));
            let (Some(own), Some((sound, clip))) = (own, clip_of(t, &key.path)) else {
                continue;
            };
            let Some(of) = Of::new(stage, &clip.path, &key.path) else {
                continue;
            };
            let one = (clip.place.time_of(key.time) - first, own.clone());
            let rows = &mut all[sound];
            let known = rows.iter_mut().find(|r| r.of == of && r.attr == key.attr);
            match known {
                Some(row) => row.keys.push(one),
                None => rows.push(Row {
                    of,
                    attr: key.attr.clone(),
                    keys: vec![one],
                }),
            }
        }
        all.iter()
            .any(|rows| !rows.is_empty())
            .then_some(Took::Keys(all))
    }

    pub fn effects(stage: &Stage, t: &Timeline, effects: &[PrimPath]) -> Option<Self> {
        let mut all: [Vec<PrimTree>; 2] = Default::default();
        let mut clips: Vec<&PrimPath> = Vec::new();
        for effect in effects {
            let Some((sound, clip)) = clip_of(t, effect) else {
                continue;
            };
            if clips.contains(&&clip.path) {
                continue;
            }
            clips.push(&clip.path);
            // (In their order on the clip. What they were limited to by a mask is the mask of
            // another clip.)
            let own = effects_of(stage, &clip.path).into_iter();
            let own = own.filter(|e| effects.contains(e)).map(|e| {
                let mut tree = PrimTree::of(stage, &e);
                tree.spec.attrs.remove(MASK_ATTR);
                tree
            });
            all[sound].extend(own);
        }
        all.iter()
            .any(|of| !of.is_empty())
            .then_some(Took::Effects(all))
    }

    /// What puts it on `clips`; the playhead is at `now`, and those effects are selected. Nothing:
    /// they have nothing it could go to.
    pub fn on(
        &self,
        stage: &Stage,
        t: &Timeline,
        clips: &[PrimPath],
        now: Time,
        selected: &[PrimPath],
    ) -> Vec<Invocation> {
        let clips = clips.iter().filter_map(|c| clip_of(t, c));
        match self {
            Took::Keys(all) => {
                let mut items = Vec::new();
                for (sound, clip) in clips {
                    let start = clip.place.clip_time(now);
                    for row in &all[sound] {
                        let Some(path) = row.of.on(stage, &clip.path) else {
                            continue;
                        };
                        let keys = row.keys.iter().map(|(after, keyframe)| CopiedKey {
                            offset: clip.place.clip_time(now + *after) - start,
                            keyframe: keyframe.clone(),
                        });
                        items.push(PasteKeysItem {
                            path,
                            attr: row.attr.clone(),
                            time: start,
                            keys: keys.collect(),
                            expression: None,
                        });
                    }
                }
                let some = !items.is_empty();
                let one = || Invocation::with_params("key.paste_many", json!({ "items": items }));
                some.then(one).into_iter().collect()
            }
            Took::Effects(all) => {
                let mut on: [Vec<&PrimPath>; 2] = Default::default();
                clips.for_each(|(sound, clip)| on[sound].push(&clip.path));
                let group = bae_model::UndoGroup::new();
                let each = on.iter().zip(all);
                let each = each.filter(|(clips, all)| !clips.is_empty() && !all.is_empty());
                each.map(|(clips, all)| {
                    let params = json!({
                        "layers": clips, "effects": all, "selected": selected,
                        (bae_model::UNDO_GROUP): group,
                    });
                    Invocation::with_params("effect.paste", params)
                })
                .collect()
            }
        }
    }
}

/// The effects among `prims`: masks and what a clip always has are not.
pub(crate) fn only_effects(stage: &Stage, prims: &[PrimPath]) -> Vec<PrimPath> {
    let is = |p: &&PrimPath| stage.prim(p).is_some_and(|v| v.is_a(&PrimType::EFFECT));
    prims.iter().filter(is).cloned().collect()
}

/// What a line of the menu makes of keyframes in time.
fn in_time(line: &str) -> Option<Way> {
    Some(match line {
        "key_linear" => Way::Linear,
        "key_bezier" => Way::Bezier,
        "key_auto" => Way::Auto,
        "key_continuous" => Way::Continuous,
        "key_hold" => Way::Hold,
        _ => return None,
    })
}

/// And of the path through them.
fn along_path(line: &str) -> Option<Way> {
    Some(match line {
        "path_linear" => Way::Linear,
        "path_bezier" => Way::Bezier,
        "path_auto" => Way::Auto,
        "path_continuous" => Way::Continuous,
        _ => return None,
    })
}

/// The menu of `keys`; what was chosen in it. `pastes`: something was copied.
pub(crate) fn menu(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    habits: &'static Habits,
    keys: &[KeyRef],
    pastes: bool,
) -> Option<Invocation> {
    let stage = cx.stage;
    let all = key_ways::by_property(stage, keys);
    let path = all.iter().any(|of| key_ways::is_spatial(of.attr, of.spec));
    let time = key_ways::all_of(stage, keys, key_ways::in_time);
    let along = key_ways::all_of(stage, keys, |k| Some(key_ways::along_path(k)));
    let own = |line: &str| {
        let is = |on: bool| Some(State { off: false, on });
        match line {
            "edit_paste" => Some(State {
                off: !pastes,
                on: false,
            }),
            "key_ease_in" | "key_ease_out" => is(false),
            _ => {
                if let Some(way) = in_time(line) {
                    return is(time == Some(way));
                }
                is(along == Some(along_path(line)?))
            }
        }
    };
    let state = |_: &str, _: &serde_json::Value| State::default();
    let name = if path { "path_keys" } else { "keys" };
    let done = windows::menu_with(ui, cx, (habits, name), &state, &own)?;
    let (time, along) = (in_time(done.line), along_path(done.line));
    if time.is_some() || along.is_some() {
        let edits = key_ways::edits(stage, keys, time, along);
        return Some(Invocation::with_params(
            "key.edit",
            json!({ "edits": edits }),
        ));
    }
    let mode = match done.line {
        "key_ease_in" => "ease_in",
        "key_ease_out" => "ease_out",
        _ => return done.does,
    };
    let params = json!({"keys": keys, "mode": mode});
    Some(Invocation::with_params("key.ease", params))
}
