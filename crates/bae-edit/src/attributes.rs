//! What clips are given beside their place, taken from them or given to others: attributes and
//! effects. Which of them belong together is said by who asks.

use bae_model::{
    AttrSpec, Command, CommandError, ModelError, Op, PrimPath, PrimTree, PrimType, Time,
    Transaction,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::commands::{child, free_name, sequence_with};
use crate::place::Place;
use crate::query::TrackInfo;
use crate::write::{clear, create, delete};

/// The folder of the effects of a clip.
const EFFECTS: &str = "effects";

pub(crate) fn unlocked(track: &TrackInfo) -> Result<(), CommandError> {
    match track.locked {
        true => Err(CommandError::Failed("the track is locked".into())),
        false => Ok(()),
    }
}

/// What is taken from one clip.
#[derive(Deserialize, JsonSchema)]
pub struct Cleared {
    pub clip: PrimPath,
    /// These say nothing any more, their keyframes go too.
    #[serde(default)]
    pub attrs: Vec<String>,
    /// These of its effects go.
    #[serde(default)]
    pub effects: Vec<PrimPath>,
}

pub struct ClearAttributes;

#[derive(Deserialize, JsonSchema)]
pub struct ClearAttributesParams {
    pub clips: Vec<Cleared>,
}

impl Command for ClearAttributes {
    type Params = ClearAttributesParams;
    type Output = ();
    const ID: &'static str = "clip.clear_attributes";
    const TITLE: &'static str = "Remove Attributes";
    const DESCRIPTION: &'static str = "Take attributes, with their keyframes, and effects from clips of a sequence: they are as if nobody had ever said anything there.";

    fn run(&self, tx: &mut Transaction<'_>, p: ClearAttributesParams) -> Result<(), CommandError> {
        let Some(first) = p.clips.first() else {
            return Ok(());
        };
        let t = sequence_with(tx.stage(), &first.clip)?;
        for one in &p.clips {
            let Some((track, _)) = t.clip(&one.clip) else {
                let why = format!("{} is not a clip of the sequence", one.clip);
                return Err(CommandError::Failed(why));
            };
            unlocked(&t.tracks[track].info)?;
            for attr in &one.attrs {
                clear(tx, &one.clip, attr)?;
            }
            let folder = child(&one.clip, EFFECTS)?;
            for effect in &one.effects {
                if effect.parent().as_ref() != Some(&folder) {
                    let why = format!("{effect} is not an effect of {}", one.clip);
                    return Err(CommandError::Failed(why));
                }
                delete(tx, effect)?;
            }
        }
        Ok(())
    }
}

pub struct PasteAttributes;

#[derive(Deserialize, JsonSchema)]
pub struct PasteAttributesParams {
    /// What a picture gives to pictures, and what a sound gives to sounds.
    pub all: Vec<Pasted>,
}

/// What clips are given of one that was copied.
#[derive(Deserialize, JsonSchema)]
pub struct Pasted {
    /// The clip they are of, with all below it, as it was copied.
    pub from: PrimTree,
    pub clips: Vec<PrimPath>,
    /// These are as they are there; what it does not say is not said on the clips either.
    #[serde(default)]
    pub attrs: Vec<String>,
    /// These of its effects come too, by their names in it, behind those that are there.
    #[serde(default)]
    pub effects: Vec<String>,
    /// Keyframes are at the same part of a clip, however long it is; otherwise as long after its
    /// beginning.
    #[serde(default)]
    pub scale_times: bool,
}

/// From the time of one clip to that of another.
#[derive(Clone, Copy)]
pub(crate) struct Times {
    from: Time,
    to: Time,
    scale: f64,
}

impl Times {
    fn between(from: &Place, to: &Place, scales: bool) -> Self {
        let own = |p: &Place| p.duration().0 as f64 * p.speed / 100.0;
        Times {
            from: from.clip_time(from.start()),
            to: to.clip_time(to.start()),
            scale: match scales && own(from) > 0.0 {
                true => own(to) / own(from),
                false => 1.0,
            },
        }
    }

    /// All of them so much later as `to` is than `from`.
    pub(crate) fn shift(from: Time, to: Time) -> Self {
        let scale = 1.0;
        Times { from, to, scale }
    }

    /// They stay as they are.
    pub(crate) fn is_none(self) -> bool {
        self.from == self.to && self.scale == 1.0
    }

    fn of(self, t: Time) -> Time {
        self.to + Time(((t - self.from).0 as f64 * self.scale).round() as i64)
    }

    pub(crate) fn spec(self, spec: &AttrSpec) -> AttrSpec {
        let keys = spec.keyframes.iter();
        let mut new = spec.clone();
        new.keyframes = keys.map(|(t, k)| (self.of(*t), k.clone())).collect();
        for key in new.keyframes.values_mut() {
            for ease in key.ease_in.iter_mut().chain(&mut key.ease_out) {
                ease.speed /= self.scale.max(1e-9);
            }
        }
        new
    }

    fn tree(self, tree: &mut PrimTree) {
        for spec in tree.spec.attrs.values_mut() {
            if !spec.keyframes.is_empty() {
                *spec = self.spec(spec);
            }
        }
        tree.children.iter_mut().for_each(|c| self.tree(c));
    }
}

impl Command for PasteAttributes {
    type Params = PasteAttributesParams;
    type Output = ();
    const ID: &'static str = "clip.paste_attributes";
    const TITLE: &'static str = "Paste Attributes";
    const DESCRIPTION: &'static str = "Give clips of a sequence attributes, with their keyframes, and effects of a clip that was copied.";

    fn run(&self, tx: &mut Transaction<'_>, p: PasteAttributesParams) -> Result<(), CommandError> {
        for one in &p.all {
            paste(tx, one)?;
        }
        Ok(())
    }
}

fn paste(tx: &mut Transaction<'_>, p: &Pasted) -> Result<(), CommandError> {
    let Some(first) = p.clips.first() else {
        return Ok(());
    };
    let t = sequence_with(tx.stage(), first)?;
    let there = crate::paste::place_in(&p.from);
    let folder = p.from.children.iter().find(|c| c.name == EFFECTS);
    for clip in &p.clips {
        let Some((track, own)) = t.clip(clip) else {
            let why = format!("{clip} is not a clip of the sequence");
            return Err(CommandError::Failed(why));
        };
        unlocked(&t.tracks[track].info)?;
        let times = Times::between(&there, &own.place, p.scale_times);
        for attr in &p.attrs {
            clear(tx, clip, attr)?;
            if let Some(spec) = p.from.spec.attrs.get(attr.as_str()) {
                tx.ensure_spec(clip)?;
                tx.apply(Op::SetAttr {
                    path: clip.clone(),
                    attr: attr.clone(),
                    spec: Some(times.spec(spec)),
                })?;
            }
        }
        let own = child(clip, EFFECTS)?;
        let all = folder.into_iter().flat_map(|f| &f.children);
        for effect in all.filter(|e| p.effects.contains(&e.name)) {
            if !tx.stage().has_prim(&own) {
                create(tx, &own, PrimType::FOLDER, None)?;
            }
            let mut tree = effect.clone();
            times.tree(&mut tree);
            tree.name = free_name(tx, &own, &tree.name);
            let path = own.child(&tree.name).map_err(ModelError::from)?;
            tx.ensure_spec(&own)?;
            tx.apply(Op::RestorePrim {
                path,
                tree,
                index: None,
            })?;
        }
    }
    Ok(())
}
