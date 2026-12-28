//! Object ▸ Envelope Distort: made of a warp or of the topmost object, set, taken apart, made of
//! outlines of its own.

use serde::Deserialize;

use super::art::{add, delete};
use super::blend::end;
use super::drawn::art_of;
use super::order::{GroupArt, GroupArtParams, ungroup};
use super::repeat::token;
use super::*;
use crate::envelope::{Envelope, parts};
use crate::letters::Installed;
use crate::query;
use crate::scene::Painter;

/// The warps of the Effect menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WarpStyle {
    Arc,
    ArcLower,
    ArcUpper,
    Arch,
    Bulge,
    ShellLower,
    ShellUpper,
    Flag,
    Wave,
    Fish,
    Rise,
    Fisheye,
    Inflate,
    Squeeze,
    Twist,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WarpAxis {
    Horizontal,
    Vertical,
}

/// What is not said stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, JsonSchema)]
pub struct WarpOptions {
    #[serde(default)]
    pub style: Option<WarpStyle>,
    /// Percent, -100 to 100, as the two below.
    #[serde(default)]
    pub bend: Option<f64>,
    #[serde(default)]
    pub horizontal: Option<f64>,
    #[serde(default)]
    pub vertical: Option<f64>,
    #[serde(default)]
    pub axis: Option<WarpAxis>,
}

/// Envelopes of a drawing.
#[derive(Deserialize, JsonSchema)]
pub struct EnvelopesParams {
    pub objects: Vec<PrimPath>,
}

/// Which of `objects` are envelopes that are made here.
fn envelopes(stage: &Stage, objects: &[PrimPath]) -> Result<Vec<PrimPath>, CommandError> {
    let mut all = outermost(objects);
    all.retain(|o| stage.prim(o).is_some_and(|v| Envelope::of(&v).is_some()));
    if all.is_empty() {
        return Err(fail("none of them is an envelope that can be changed"));
    }
    all.iter().try_for_each(|o| require_art(stage, o))?;
    Ok(all)
}

fn write(tx: &mut Transaction<'_>, art: &PrimPath, p: &WarpOptions) -> Result<(), CommandError> {
    if let Some(style) = p.style {
        set(tx, art, "envelope:style", token(style))?;
    }
    if let Some(axis) = p.axis {
        set(tx, art, "envelope:axis", token(axis))?;
    }
    for (attr, value) in [
        ("envelope:bend", p.bend),
        ("envelope:horizontal", p.horizontal),
        ("envelope:vertical", p.vertical),
    ] {
        let Some(value) = value else { continue };
        if !(-100.0..=100.0).contains(&value) {
            return Err(fail("a warp goes from -100 to 100 percent"));
        }
        set(tx, art, attr, Value::Float(value))?;
    }
    Ok(())
}

// ----------------------------------------------------------------

pub struct MakeEnvelope;

#[derive(Deserialize, JsonSchema)]
pub struct MakeEnvelopeParams {
    /// Objects of a drawing; not layers.
    pub objects: Vec<PrimPath>,
    /// The others are bent into the outline of the topmost of them, which is a path; without it
    /// all of them by a warp.
    #[serde(default)]
    pub top: bool,
    #[serde(flatten)]
    pub warp: WarpOptions,
    /// Last segment of its path (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for MakeEnvelope {
    type Params = MakeEnvelopeParams;
    type Output = order::GroupOutput;
    const ID: &'static str = "envelope.make";
    const TITLE: &'static str = "Make Envelope";
    const DESCRIPTION: &'static str = "Bend objects of a drawing by one of fifteen warps, or into the outline of the topmost of them. They are in the envelope as they were and are edited as before: what is seen follows. It is where the topmost of them was; their paths change.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<order::GroupOutput, CommandError> {
        if p.top && outermost(&p.objects).len() < 2 {
            return Err(fail(
                "there is nothing below the shape it is to be bent into",
            ));
        }
        let made = GroupArt.run(
            tx,
            GroupArtParams {
                objects: p.objects,
                name: None,
                clip: false,
                prim: p.prim,
            },
        )?;
        set(tx, &made.path, "live:kind", Value::Enum("envelope".into()))?;
        let kind = if p.top { "shape" } else { "warp" };
        set(tx, &made.path, "envelope:kind", Value::Enum(kind.into()))?;
        match (p.top, made.objects.first()) {
            (true, Some(shape)) => {
                let view = tx.stage().require_prim(shape)?;
                if !view.is_a(&PrimType::ART_PATH) {
                    return Err(fail("the topmost object is no path"));
                }
                set(tx, shape, "envelope", Value::Bool(true))?;
            }
            _ => write(tx, &made.path, &p.warp)?,
        }
        Ok(made)
    }
}

pub struct SetEnvelope;

#[derive(Deserialize, JsonSchema)]
pub struct SetEnvelopeParams {
    /// Envelopes; one that was made of an object is one of a warp then.
    pub objects: Vec<PrimPath>,
    #[serde(flatten)]
    pub warp: WarpOptions,
}

impl Command for SetEnvelope {
    type Params = SetEnvelopeParams;
    type Output = ();
    const ID: &'static str = "envelope.set";
    const TITLE: &'static str = "Reset with Warp";
    const DESCRIPTION: &'static str =
        "Set by which warp, and how much, envelopes of a drawing bend what is in them.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for envelope in envelopes(tx.stage(), &p.objects)? {
            if let Some(shape) = parts(tx.stage(), &envelope).0 {
                delete(tx, &shape)?;
            }
            set(tx, &envelope, "envelope:kind", Value::Enum("warp".into()))?;
            write(tx, &envelope, &p.warp)?;
        }
        Ok(())
    }
}

pub struct ReleaseEnvelope;

impl Command for ReleaseEnvelope {
    type Params = EnvelopesParams;
    type Output = ArtOutput;
    const ID: &'static str = "envelope.release";
    const TITLE: &'static str = "Release Envelope";
    const DESCRIPTION: &'static str = "Take the objects out of envelopes of a drawing: they are seen as they were, also the one that was the shape. Returns the objects, topmost first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut paths = Vec::new();
        for envelope in envelopes(tx.stage(), &p.objects)? {
            if let Some(shape) = parts(tx.stage(), &envelope).0 {
                tx.clear_attr(&shape, "envelope")?;
            }
            end(tx, &envelope)?;
            ungroup(tx, &envelope, false, &mut paths)?;
        }
        Ok(ArtOutput { paths })
    }
}

pub struct ExpandEnvelope;

impl Command for ExpandEnvelope {
    type Params = EnvelopesParams;
    type Output = ArtOutput;
    const ID: &'static str = "envelope.expand";
    const TITLE: &'static str = "Expand Envelope";
    const DESCRIPTION: &'static str = "Make outlines of what is seen of envelopes of a drawing: each is a group of paths then; texts and strokes are outlines. Returns the groups.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let paths = envelopes(tx.stage(), &p.objects)?;
        for envelope in &paths {
            expand_envelope(tx, envelope)?;
        }
        Ok(ArtOutput { paths })
    }
}

/// Makes outlines of what is seen of the envelope `art`, which is a group with these then.
pub(super) fn expand_envelope(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
) -> Result<(), CommandError> {
    let drawing = query::drawing_of(tx.stage(), art).unwrap_or_else(PrimPath::root);
    let items = Painter::new(tx.stage(), &drawing, &Installed).envelope(art);
    let new = art_of(&items);
    if new.is_empty() {
        return Err(fail("nothing in it can be seen"));
    }
    for object in query::artwork(tx.stage(), art) {
        delete(tx, &object)?;
    }
    for (i, new) in new.into_iter().enumerate() {
        add(tx, art, i, new)?;
    }
    end(tx, art)
}
