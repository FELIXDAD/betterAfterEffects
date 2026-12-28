//! Clips of a sequence as the layers of a comp, which is shown in their place (Premiere: Replace
//! With After Effects Composition). Nothing is rendered in between: what the comp is made into
//! shows in the sequence at once.
//!
//! A clip says most things as a layer does. One that has more (a transition, a crop, a frame that
//! is held, Time Remapping …) stays a clip, in a sequence of its own that the layer shows: so
//! nothing of it is lost.

use std::collections::BTreeSet;

use bae_edit::Timeline;
use bae_edit::commands::{DeleteClips, PlaceClip};
use bae_edit::matte::{TRACK_MATTE, TrackMatte};
use bae_edit::query::{self as edit, Clip, SequenceInfo, TrackKind};
use bae_edit::{Subsequence, SubsequenceParams};
use bae_model::{
    AttrSpec, Command, CommandError, LayerKind, Op, Place, PrimPath, PrimSpec, PrimTree, PrimType,
    Stage, Time, Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::comp::CreateComp;
use crate::query;
use crate::util::{child, composed_tree, fail, insert, retarget_refs, set};

pub struct CompFromClips;

#[derive(Deserialize, JsonSchema)]
pub struct CompFromClipsParams {
    /// Clips of one sequence. Those of sounds stay where they are.
    pub clips: Vec<PrimPath>,
    /// Display name of the comp (default: the sequence's and what it is).
    #[serde(default)]
    pub name: Option<String>,
}

/// Output of `comp.from_clips`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct CompFromClipsOutput {
    pub comp: PrimPath,
    /// The clip that shows it.
    pub clip: PrimPath,
    /// From the top to the bottom.
    pub layers: Vec<PrimPath>,
}

/// What a layer says of itself with the same words.
const SHARED: [&str; 10] = [
    "name",
    "label",
    "enabled",
    "blend_mode",
    "source",
    "transform:position",
    "transform:anchor_point",
    "transform:scale",
    "transform:rotation",
    "transform:opacity",
];

impl Command for CompFromClips {
    type Params = CompFromClipsParams;
    type Output = CompFromClipsOutput;
    const ID: &'static str = "comp.from_clips";
    const TITLE: &'static str = "Replace With BAE Composition";
    const DESCRIPTION: &'static str = "Make a comp of clips of a sequence, a layer for each, and show it in their place. What a layer cannot say (transitions, crop, held frames, time remapping) stays in a sequence of its own that the layer shows.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<CompFromClipsOutput, CommandError> {
        let stage = tx.stage();
        let of = p.clips.first().and_then(|c| edit::sequence_of(stage, c));
        let t = of.and_then(|s| Timeline::read(stage, &s));
        let t = t.ok_or_else(|| fail("the clips are not in a sequence"))?;
        let s = &t.sequence;
        let chosen: BTreeSet<&PrimPath> = p.clips.iter().collect();
        let mut runs = Vec::new();
        let mut lowest = None;
        for track in &t.tracks {
            if track.info.kind != TrackKind::Video {
                continue;
            }
            let own = track.clips().iter().filter(|c| chosen.contains(&c.path));
            let own: Vec<Clip> = own.cloned().collect();
            if own.is_empty() {
                continue;
            }
            if track.info.locked {
                return Err(fail(format!("track V{} is locked", track.info.number)));
            }
            lowest = lowest.or(Some(track.info.path.clone()));
            runs.push(together(own));
        }
        let lowest = lowest.ok_or_else(|| fail("there is no picture among the clips"))?;
        // (From the top to the bottom, as the layers are.)
        let runs: Vec<Vec<Clip>> = runs.into_iter().rev().flatten().collect();
        let all = || runs.iter().flatten();
        let start = all().map(|c| c.place.start()).min().unwrap_or_default();
        let end = all().map(|c| c.place.end()).max().unwrap_or_default();
        let parent = s.path.parent().unwrap_or_else(PrimPath::root);
        let name = p.name.filter(|n| !n.trim().is_empty());
        let name = name.unwrap_or_else(|| {
            let comp = crate::names::localized("Comp");
            crate::names::next_numbered(tx, &parent, &format!("{} {comp}", s.name))
        });
        let comp = CreateComp
            .run(
                tx,
                params(json!({
                    "name": name, "parent": parent, "width": s.size[0], "height": s.size[1],
                    "fps": s.frame_rate.as_f64(), "duration": end - start,
                    "pixel_aspect": s.pixel_aspect,
                }))?,
            )?
            .path;
        set(tx, &comp, "frame_rate", Value::FrameRate(s.frame_rate))?;
        let folder = query::layers_folder(&comp);
        let mut layers = Vec::with_capacity(runs.len());
        // (Which track a clip is cut out by is said of a layer in another way, below.)
        let mattes: Vec<_> = runs
            .iter()
            .map(|run| TrackMatte::of(tx.stage(), &run[0].path).map(|(_, matte)| matte))
            .collect();
        for (i, run) in runs.iter().enumerate() {
            let first = &run[0];
            let source = first.source.as_ref();
            let kind = source.and_then(|source| kind(tx.stage(), source));
            let same = kind.filter(|_| run.len() == 1 && is_plain(tx.stage(), first));
            let shown = same.is_none().then(|| own_sequence(tx, run)).transpose()?;
            if let Some(nest) = &shown {
                without_mattes(tx, nest)?;
            }
            let called = match &shown {
                Some(nest) => query::display_name_of(tx.stage(), nest),
                None => called(tx.stage(), first),
            };
            let path = child(
                &folder,
                &query::unique_child_name(tx.stage(), &folder, &called),
            )?;
            let mut layer = match (&shown, same) {
                (Some(nest), _) => {
                    let mut layer = layer(&path);
                    put(&mut layer, "source", Value::PrimRef(nest.clone()));
                    put(&mut layer, "kind", word(LayerKind::PreComp));
                    let from = first.place.start() - start;
                    put(&mut layer, "start_time", Value::Time(from));
                    layer
                }
                (None, Some(kind)) => as_layer(tx.stage(), first, kind, start, &path),
                (None, None) => unreachable!("it has a sequence of its own then"),
            };
            put(&mut layer, "name", Value::String(called));
            let last = run.last().unwrap_or(first);
            for (attr, at) in [
                ("in_point", first.place.start()),
                ("out_point", last.place.end()),
            ] {
                put(&mut layer, attr, Value::Time(at - start));
            }
            let own = shown.as_ref().or(source);
            middles(tx.stage(), &mut layer, own, s);
            insert(tx, &path, layer, None, Place::At(i))?;
            layers.push(path);
        }
        for (i, matte) in mattes.iter().enumerate() {
            let Some(matte) = matte else { continue };
            // The one that is there meanwhile; of several a layer can name one alone.
            let (from, to) = (runs[i][0].place.start(), ends(&runs[i]));
            let mut there = runs.iter().enumerate().filter(|(_, run)| {
                let track = t.clip(&run[0].path).map(|(n, _)| t.tracks[n].info.number);
                track == Some(matte.track) && run[0].place.start() < to && from < ends(run)
            });
            let Some((at, _)) = there.next() else {
                continue;
            };
            let token = Value::Enum(matte.token().to_owned());
            set(tx, &layers[i], "track_matte", token)?;
            let layer = Value::PrimRef(layers[at].clone());
            set(tx, &layers[i], "track_matte_layer", layer)?;
            set(tx, &layers[at], "enabled", Value::Bool(false))?;
        }
        let gone: Vec<&PrimPath> = all().map(|c| &c.path).collect();
        let gone = json!({"clips": gone, "linked": false, "markers": false});
        DeleteClips.run(tx, params(gone)?)?;
        let there = json!({"source": comp, "at": start, "video": lowest, "markers": false});
        let made = PlaceClip.run(tx, params(there)?)?;
        let clip = made.clips.into_iter().next();
        let clip = clip.ok_or_else(|| fail("the comp has no picture"))?;
        Ok(CompFromClipsOutput { comp, clip, layers })
    }
}

fn params<T: serde::de::DeserializeOwned>(params: serde_json::Value) -> Result<T, CommandError> {
    serde_json::from_value(params).map_err(|e| fail(e.to_string()))
}

/// When the last of some clips ends.
fn ends(run: &[Clip]) -> Time {
    run.last().map_or(Time::ZERO, |c| c.place.end())
}

/// Takes the Track Matte Keys off the clips of a sequence: the track they mean is not in it.
fn without_mattes(tx: &mut Transaction<'_>, sequence: &PrimPath) -> Result<(), CommandError> {
    let t = Timeline::read(tx.stage(), sequence);
    let clips = t.iter().flat_map(|t| t.clips());
    let clips: Vec<PrimPath> = clips.map(|(_, c)| c.path.clone()).collect();
    for clip in clips {
        while let Some((effect, _)) = TrackMatte::of(tx.stage(), &clip) {
            tx.apply(Op::DeletePrim { path: effect })?;
        }
    }
    Ok(())
}

/// The clips of a track, those together that a transition joins.
fn together(clips: Vec<Clip>) -> Vec<Vec<Clip>> {
    let mut out: Vec<Vec<Clip>> = Vec::new();
    for clip in clips {
        match out.last_mut() {
            Some(run)
                if run.last().is_some_and(|before| {
                    before.place.end() == clip.place.start()
                        && (before.transition_out.is_some() || clip.transition_in.is_some())
                }) =>
            {
                run.push(clip);
            }
            _ => out.push(vec![clip]),
        }
    }
    out
}

/// Whether a layer can say all that is said of a clip.
fn is_plain(stage: &Stage, clip: &Clip) -> bool {
    let Some(view) = stage.prim(&clip.path) else {
        return false;
    };
    let usual = |attr: &str, usual: &str| {
        let own = view.value(attr).and_then(Value::as_str);
        own.is_none_or(|w| w == usual)
    };
    let has = |attr: &str| {
        let own = view.attr(attr);
        own.is_some_and(|a| a.value.is_some() || !a.keyframes.is_empty())
    };
    let holds = |name: &str| {
        let folder = clip.path.child(name);
        folder.is_ok_and(|f| !stage.children(&f).is_empty())
    };
    let cropped = ["left", "top", "right", "bottom"];
    clip.transition_in.is_none()
        && clip.transition_out.is_none()
        && clip.hold.is_none()
        && !clip.remapped
        && usual("fit", "none")
        && usual("frame_interp", "frame_sampling")
        && !cropped.iter().any(|side| has(&format!("crop:{side}")))
        && !has("multicam")
        // (Masks come after the effects there, before them in a layer.)
        && !(holds("masks") && holds("effects"))
}

/// What a layer that shows `source` is. `None`: only a clip can.
fn kind(stage: &Stage, source: &PrimPath) -> Option<LayerKind> {
    let view = stage.prim(source)?;
    if view.is_a(&PrimType::SEQUENCE) {
        return Some(LayerKind::PreComp);
    }
    let own = query::static_value(&view, "kind");
    match own.as_ref().and_then(Value::as_str) {
        Some("adjustment") if view.is_a(&PrimType::ASSET) => Some(LayerKind::Adjustment),
        _ => crate::replace_source::kind_for_item(stage, source),
    }
}

/// What the clip is called: by itself, or as its source is.
fn called(stage: &Stage, clip: &Clip) -> String {
    match (&clip.name, &clip.source) {
        (name, Some(source)) if name.is_empty() => query::display_name_of(stage, source),
        (name, _) => name.clone(),
    }
}

/// The clips in a sequence of their own.
fn own_sequence(tx: &mut Transaction<'_>, run: &[Clip]) -> Result<PrimPath, CommandError> {
    let name = called(tx.stage(), &run[0]);
    let clips = run.iter().map(|c| c.path.clone()).collect();
    let own = SubsequenceParams {
        clips,
        name,
        range: None,
    };
    Ok(Subsequence.run(tx, own)?.sequence)
}

fn word(kind: LayerKind) -> Value {
    Value::Enum(kind.as_str().to_owned())
}

fn layer(path: &PrimPath) -> PrimTree {
    PrimTree {
        name: path.name().to_owned(),
        spec: PrimSpec::def(PrimType::LAYER),
        children: Vec::new(),
    }
}

fn put(layer: &mut PrimTree, attr: &str, value: Value) {
    let spec = AttrSpec::with_value(value);
    layer.spec.attrs.insert(attr.into(), spec);
}

/// A clip as a layer of a comp that begins at `start` in the sequence. Its time is the clip's own,
/// that of its source: so its keyframes stay as they are.
fn as_layer(stage: &Stage, clip: &Clip, kind: LayerKind, start: Time, path: &PrimPath) -> PrimTree {
    let own = composed_tree(stage, &clip.path);
    let mut out = layer(path);
    for attr in SHARED {
        let Some(mut spec) = own.spec.attrs.get(attr).cloned() else {
            continue;
        };
        // (A layer has a third dimension.)
        let depth = if attr == "transform:scale" {
            100.0
        } else {
            0.0
        };
        let keys = spec.keyframes.values_mut().map(|k| &mut k.value);
        for value in spec.value.iter_mut().chain(keys) {
            if let Value::Vec2([x, y]) = *value {
                *value = Value::Vec3([x, y, depth]);
            }
        }
        out.spec.attrs.insert(attr.into(), spec);
    }
    out.children = own.children;
    for folder in out.children.iter_mut().filter(|c| c.name == "effects") {
        folder.children.retain(|e| {
            let of = e.spec.attrs.get("match_name");
            let of = of.and_then(|a| a.value.as_ref()).and_then(Value::as_str);
            of != Some(TRACK_MATTE)
        });
    }
    out.children.retain(|c| {
        let of = c.spec.prim_type.as_ref();
        of != Some(&PrimType::TRANSITION)
    });
    retarget_refs(&mut out, &clip.path, path);
    put(&mut out, "kind", word(kind));
    if kind == LayerKind::Adjustment {
        put(&mut out, "adjustment_layer", Value::Bool(true));
    }
    let place = &clip.place;
    put(
        &mut out,
        "start_time",
        Value::Time(place.time_of(Time::ZERO) - start),
    );
    let stretch = 10_000.0 / place.speed * if place.reverse { -1.0 } else { 1.0 };
    if stretch != 100.0 {
        put(&mut out, "stretch", Value::Float(stretch));
    }
    out
}

/// A clip that says nothing of it has the middle of its source in the middle of the frame.
fn middles(stage: &Stage, layer: &mut PrimTree, source: Option<&PrimPath>, s: &SequenceInfo) {
    let own = source.and_then(|p| match stage.prim(p)?.is_a(&PrimType::SEQUENCE) {
        true => edit::sequence(stage, p).map(|s| s.size),
        false => edit::size(stage, p).map(|(size, _)| size),
    });
    for (attr, size) in [
        ("transform:position", s.size),
        ("transform:anchor_point", own.unwrap_or(s.size)),
    ] {
        if !layer.spec.attrs.contains_key(attr) {
            let [x, y] = size.map(|n| f64::from(n) / 2.0);
            put(layer, attr, Value::Vec3([x, y, 0.0]));
        }
    }
}
