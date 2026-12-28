//! Opacity masks: artwork that says how much of another shows, as much as it is light.

use super::art::delete;
use super::order::{GroupArt, GroupArtParams, home, in_order, relocate};
use super::*;
use crate::{MASK, query};
use serde::Deserialize;

pub struct MakeOpacityMask;

#[derive(Deserialize, JsonSchema)]
pub struct MakeOpacityMaskParams {
    /// The topmost one is the mask of the others, which are in a group then if they are several.
    /// One alone gets an empty mask.
    pub objects: Vec<PrimPath>,
    /// Nothing shows where the mask has nothing.
    #[serde(default = "yes")]
    pub clip: bool,
    #[serde(default)]
    pub inverted: bool,
    /// Last segment of the path of the group (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MaskOutput {
    /// What is masked.
    pub path: PrimPath,
    pub mask: PrimPath,
}

impl Command for MakeOpacityMask {
    type Params = MakeOpacityMaskParams;
    type Output = MaskOutput;
    const ID: &'static str = "art.make_opacity_mask";
    const TITLE: &'static str = "Make Opacity Mask";
    const DESCRIPTION: &'static str = "Make the topmost of some objects of a drawing the opacity mask of the others: these show as much as it is light. Returns what is masked and the mask.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<MaskOutput, CommandError> {
        let objects = outermost(&p.objects);
        for object in &objects {
            require_art(tx.stage(), object)?;
            let view = tx.stage().require_prim(object)?;
            if view.is_a(&PrimType::ART_LAYER) && objects.len() > 1 {
                return Err(fail(format!(
                    "{object} is a layer: only objects can be masked"
                )));
            }
        }
        let mut objects = in_order(tx.stage(), objects);
        let light = match objects.len() {
            0 => return Err(fail("there is nothing to mask")),
            1 => None,
            _ => Some(objects.remove(0)),
        };
        let one = match objects.as_slice() {
            [one] if query::mask(tx.stage(), one).is_none() => Some(one.clone()),
            _ => None,
        };
        let path = match one {
            Some(one) => one,
            None => {
                let group = GroupArtParams {
                    objects,
                    name: None,
                    clip: false,
                    prim: p.prim,
                };
                GroupArt.run(tx, group)?.path
            }
        };
        let mask = child(&path, MASK)?;
        create(tx, &mask, PrimType::ART_MASK, None)?;
        for (attr, value, usual) in [("clip", p.clip, true), ("inverted", p.inverted, false)] {
            if value != usual {
                set(tx, &mask, attr, Value::Bool(value))?;
            }
        }
        if let Some(light) = light {
            relocate(tx, &light, &mask, 0)?;
        }
        Ok(MaskOutput { path, mask })
    }
}

/// The masks of `objects` themselves.
fn masks(stage: &Stage, objects: &[PrimPath]) -> Result<Vec<(PrimPath, PrimPath)>, CommandError> {
    let mut out = Vec::new();
    for object in objects {
        require_art(stage, object)?;
        out.extend(query::mask(stage, object).map(|mask| (object.clone(), mask)));
    }
    match out.is_empty() {
        true => Err(fail("none of them has an opacity mask")),
        false => Ok(out),
    }
}

pub struct ReleaseOpacityMask;

#[derive(Deserialize, JsonSchema)]
pub struct ReleaseOpacityMaskParams {
    pub objects: Vec<PrimPath>,
}

impl Command for ReleaseOpacityMask {
    type Params = ReleaseOpacityMaskParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.release_opacity_mask";
    const TITLE: &'static str = "Release Opacity Mask";
    const DESCRIPTION: &'static str = "Take the opacity masks off objects of a drawing: the artwork of each lies right above what it masked. Returns that artwork, topmost first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut paths = Vec::new();
        for (object, mask) in masks(tx.stage(), &p.objects)? {
            let (within, own) = home(tx.stage(), &object);
            let all = tx.stage().children(&within);
            let at = all.iter().position(|c| *c == own).unwrap_or(0);
            for (i, art) in query::artwork(tx.stage(), &mask).into_iter().enumerate() {
                paths.push(relocate(tx, &art, &within, at + i)?);
            }
            delete(tx, &mask)?;
        }
        Ok(ArtOutput { paths })
    }
}

pub struct SetOpacityMask;

#[derive(Deserialize, JsonSchema)]
pub struct SetOpacityMaskParams {
    /// Objects that have one.
    pub objects: Vec<PrimPath>,
    #[serde(default)]
    pub clip: Option<bool>,
    #[serde(default)]
    pub inverted: Option<bool>,
    /// Off, all of the object shows, and the mask is kept.
    #[serde(default)]
    pub enabled: Option<bool>,
}

impl Command for SetOpacityMask {
    type Params = SetOpacityMaskParams;
    type Output = ();
    const ID: &'static str = "art.set_opacity_mask";
    const TITLE: &'static str = "Opacity Mask Options";
    const DESCRIPTION: &'static str = "Change opacity masks of a drawing: whether nothing shows outside of them, whether dark and light are changed over, whether they are on.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for (_, mask) in masks(tx.stage(), &p.objects)? {
            for (attr, value) in [
                ("clip", p.clip),
                ("inverted", p.inverted),
                ("enabled", p.enabled),
            ] {
                if let Some(value) = value {
                    set(tx, &mask, attr, Value::Bool(value))?;
                }
            }
        }
        Ok(())
    }
}
