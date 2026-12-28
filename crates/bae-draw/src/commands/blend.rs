//! Object ▸ Blend: made, set, taken apart, made of objects of its own; the line it lies on.

use bae_vector::kurbo::{Affine, Point, Vec2};
use serde::Deserialize;

use super::art::{add, delete};
use super::drawn::art_of;
use super::order::{GroupArt, GroupArtParams, home, relocate, ungroup};
use super::*;
use crate::blend::{Blend, Step, parts};
use crate::letters::Installed;
use crate::scene::Painter;
use crate::{place, query};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BlendSpacing {
    /// As many steps as there are colors between two objects.
    Smooth,
    Steps,
    Distance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BlendOrientation {
    /// All steps are upright.
    Page,
    /// Each is turned as the line is that they lie on.
    Path,
}

/// What is not said stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, JsonSchema)]
pub struct BlendOptions {
    #[serde(default)]
    pub spacing: Option<BlendSpacing>,
    /// Between two objects, 1 to 1000 (with spacing `steps`).
    #[serde(default)]
    pub steps: Option<i64>,
    /// Points, 0.1 to 1000 (with spacing `distance`).
    #[serde(default)]
    pub distance: Option<f64>,
    #[serde(default)]
    pub orientation: Option<BlendOrientation>,
}

/// Blends of a drawing.
#[derive(Deserialize, JsonSchema)]
pub struct BlendsParams {
    /// Blends; of other objects none is changed.
    pub objects: Vec<PrimPath>,
}

/// Which of `objects` are blends whose steps are made here.
fn blends(stage: &Stage, objects: &[PrimPath]) -> Result<Vec<PrimPath>, CommandError> {
    let mut all = outermost(objects);
    all.retain(|o| stage.prim(o).is_some_and(|v| Blend::of(&v).is_some()));
    if all.is_empty() {
        return Err(fail("none of them is a blend that can be changed"));
    }
    all.iter().try_for_each(|o| require_art(stage, o))?;
    Ok(all)
}

/// The steps of the blend `art`, in the coordinates of what is in it.
fn steps(stage: &Stage, art: &PrimPath) -> Vec<Step> {
    let drawing = query::drawing_of(stage, art).unwrap_or_else(PrimPath::root);
    Painter::new(stage, &drawing, &Installed).blend_steps(art, Affine::IDENTITY)
}

/// Has the object `path` in `art` be where it is after `by`, in the coordinates of what is in that.
pub(super) fn shift_in(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
    path: &PrimPath,
    by: Affine,
) -> Result<(), CommandError> {
    let parent = path.parent().unwrap_or_else(PrimPath::root);
    let to = place::up_to(tx.stage(), &parent, art);
    shift(tx, path, to.inverse() * by * to)
}

fn write(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
    options: &BlendOptions,
) -> Result<(), CommandError> {
    let token = |value: &str| Value::Enum(value.into());
    if let Some(spacing) = options.spacing {
        let spacing = match spacing {
            BlendSpacing::Smooth => "smooth",
            BlendSpacing::Steps => "steps",
            BlendSpacing::Distance => "distance",
        };
        set(tx, art, "blend:spacing", token(spacing))?;
    }
    if let Some(steps) = options.steps {
        if !(1..=crate::blend::MOST as i64).contains(&steps) {
            return Err(fail("a blend has 1 to 1000 steps between two objects"));
        }
        set(tx, art, "blend:steps", Value::Int(steps))?;
    }
    if let Some(distance) = options.distance {
        if !(0.1..=1000.0).contains(&distance) {
            return Err(fail("the steps of a blend are 0.1 to 1000 points apart"));
        }
        set(tx, art, "blend:distance", Value::Float(distance))?;
    }
    if let Some(orientation) = options.orientation {
        let orientation = match orientation {
            BlendOrientation::Page => "page",
            BlendOrientation::Path => "path",
        };
        set(tx, art, "blend:orientation", token(orientation))?;
    }
    Ok(())
}

// ----------------------------------------------------------------

pub struct MakeBlend;

#[derive(Deserialize, JsonSchema)]
pub struct MakeBlendParams {
    /// Two objects at least; not layers. What is lower comes first.
    pub objects: Vec<PrimPath>,
    /// Default: spacing `smooth`, orientation `page`.
    #[serde(flatten)]
    pub options: BlendOptions,
    /// Last segment of its path (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for MakeBlend {
    type Params = MakeBlendParams;
    type Output = order::GroupOutput;
    const ID: &'static str = "blend.make";
    const TITLE: &'static str = "Make Blend";
    const DESCRIPTION: &'static str = "Make a blend of objects of a drawing: between each two of them, from the lowest up, are steps that go from one to the other, in outline, color, width and opacity. The objects are in it and are edited as before: the steps follow. It is where the topmost of them was; their paths change.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<order::GroupOutput, CommandError> {
        if outermost(&p.objects).len() < 2 {
            return Err(fail("a blend is made of two objects at least"));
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
        set(tx, &made.path, "live:kind", Value::Enum("blend".into()))?;
        // (Where a step can be seen through, it is not the others that are seen.)
        set(tx, &made.path, "knockout", Value::Enum("on".into()))?;
        let mut options = p.options;
        options.spacing = options.spacing.or(Some(BlendSpacing::Smooth));
        write(tx, &made.path, &options)?;
        Ok(made)
    }
}

pub struct SetBlend;

#[derive(Deserialize, JsonSchema)]
pub struct SetBlendParams {
    /// Blends; other objects among them stay as they are.
    pub objects: Vec<PrimPath>,
    #[serde(flatten)]
    pub options: BlendOptions,
}

impl Command for SetBlend {
    type Params = SetBlendParams;
    type Output = ();
    const ID: &'static str = "blend.set";
    const TITLE: &'static str = "Blend Options";
    const DESCRIPTION: &'static str = "Set how many steps blends of a drawing have, or how far they are apart, and whether they turn with the line they lie on.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for blend in blends(tx.stage(), &p.objects)? {
            write(tx, &blend, &p.options)?;
        }
        Ok(())
    }
}

// ----------------------------------------------------------------

/// `art` is a group as any other then.
pub(super) fn end(tx: &mut Transaction<'_>, art: &PrimPath) -> Result<(), CommandError> {
    let is_own = |attr: &&str| {
        ["live:kind", "knockout"].contains(attr)
            || attr.starts_with("blend:")
            || attr.starts_with("repeat:")
            || attr.starts_with("envelope:")
            || attr.starts_with("live_paint:")
    };
    let view = tx.stage().require_prim(art)?;
    let own = view.attr_names().into_iter().filter(is_own);
    let own: Vec<String> = own.map(str::to_owned).collect();
    own.iter()
        .try_for_each(|attr| Ok(tx.clear_attr(art, attr)?))
}

pub struct ReleaseBlend;

impl Command for ReleaseBlend {
    type Params = BlendsParams;
    type Output = ArtOutput;
    const ID: &'static str = "blend.release";
    const TITLE: &'static str = "Release Blend";
    const DESCRIPTION: &'static str = "Take the objects out of blends of a drawing: the steps between them are gone. A line they were given is a path without a stroke then. Returns the objects, topmost first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut paths = Vec::new();
        for blend in blends(tx.stage(), &p.objects)? {
            if let Some(line) = parts(tx.stage(), &blend).0 {
                tx.clear_attr(&line, "spine")?;
            }
            end(tx, &blend)?;
            ungroup(tx, &blend, false, &mut paths)?;
        }
        Ok(ArtOutput { paths })
    }
}

pub struct ExpandBlend;

impl Command for ExpandBlend {
    type Params = BlendsParams;
    type Output = ArtOutput;
    const ID: &'static str = "blend.expand";
    const TITLE: &'static str = "Expand Blend";
    const DESCRIPTION: &'static str = "Make objects of all the steps of blends of a drawing: each blend is a group of them then, with its objects. Returns the groups.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let paths = blends(tx.stage(), &p.objects)?;
        for blend in &paths {
            expand_blend(tx, blend)?;
        }
        Ok(ArtOutput { paths })
    }
}

/// Makes objects of the steps of the blend `art`, which is a group with these then.
pub(super) fn expand_blend(tx: &mut Transaction<'_>, art: &PrimPath) -> Result<(), CommandError> {
    let steps = steps(tx.stage(), art);
    let (line, objects) = parts(tx.stage(), art);
    // Each two objects, and what is between them: directly below the upper one.
    let mut between = Vec::new();
    for step in steps {
        match step.of.and_then(|i| objects.get(i)) {
            Some(object) => {
                // (The topmost of them first.)
                between.reverse();
                let (_, own) = home(tx.stage(), object);
                let all = tx.stage().children(art);
                let at = all.iter().position(|c| *c == own).map_or(0, |at| at + 1);
                for (i, new) in between.drain(..).enumerate() {
                    add(tx, art, at + i, new)?;
                }
                if step.by != Affine::IDENTITY {
                    shift_in(tx, art, object, step.by)?;
                }
            }
            None => {
                let mut new = art_of(&step.items);
                match new.len() {
                    0 => {}
                    1 => between.extend(new.pop()),
                    _ => between.push(NewArt {
                        kind: NewKind::Group { objects: new },
                        name: None,
                        set: BTreeMap::new(),
                        mask: None,
                        effects: Vec::new(),
                    }),
                }
            }
        }
    }
    if let Some(line) = line {
        delete(tx, &line)?;
    }
    end(tx, art)
}

// ----------------------------------------------------------------

/// Puts each object of `art` where `to` says, by which it is from the lowest up.
fn put(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
    to: &dyn Fn(usize) -> Vec2,
) -> Result<(), CommandError> {
    for (i, object) in parts(tx.stage(), art).1.iter().enumerate() {
        shift_in(tx, art, object, Affine::translate(to(i)))?;
    }
    Ok(())
}

pub struct ReplaceSpine;

#[derive(Deserialize, JsonSchema)]
pub struct ReplaceSpineParams {
    /// One blend and one path.
    pub objects: Vec<PrimPath>,
}

impl Command for ReplaceSpine {
    type Params = ReplaceSpineParams;
    type Output = ArtOutput;
    const ID: &'static str = "blend.replace_spine";
    const TITLE: &'static str = "Replace Spine";
    const DESCRIPTION: &'static str = "Have a blend of a drawing lie along a path: its objects go there, the first where that begins and the last where it ends. The path is in the blend then, without its fill and stroke; it can be edited there. Returns the blend.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let is_path = |o: &PrimPath| {
            let view = tx.stage().prim(o);
            view.is_some_and(|v| v.is_a(&PrimType::ART_PATH))
        };
        let (paths, others): (Vec<PrimPath>, Vec<PrimPath>) =
            outermost(&p.objects).into_iter().partition(is_path);
        let blends = blends(tx.stage(), &others);
        let ([line], Ok([art])) = (paths.as_slice(), blends.as_deref()) else {
            return Err(fail("this takes one blend and one path"));
        };
        require_art(tx.stage(), line)?;
        if let Some(was) = parts(tx.stage(), art).0 {
            delete(tx, &was)?;
        }
        let count = tx.stage().children(art).len();
        let line = relocate(tx, line, art, count)?;
        look::clear(tx, &line)?;
        if tx.stage().require_prim(&line)?.value("clips").is_some() {
            tx.clear_attr(&line, "clips")?;
        }
        set(tx, &line, "spine", Value::Bool(true))?;
        let beside = beside(tx.stage(), art);
        put(tx, art, &|i| -beside.get(i).copied().unwrap_or_default())?;
        Ok(ArtOutput {
            paths: vec![art.clone()],
        })
    }
}

/// How far each of the objects of `art` is from its place on the line, from the lowest up.
fn beside(stage: &Stage, art: &PrimPath) -> Vec<Vec2> {
    let steps = steps(stage, art).into_iter();
    steps
        .filter(|step| step.of.is_some())
        .map(|step| step.beside)
        .collect()
}

pub struct ReverseBlend;

#[derive(Deserialize, JsonSchema)]
pub struct ReverseBlendParams {
    pub objects: Vec<PrimPath>,
    /// What is above is below then, and all stay where they are (Reverse Front to Back). Without
    /// it they change places on their line (Reverse Spine).
    #[serde(default)]
    pub order: bool,
}

impl Command for ReverseBlend {
    type Params = ReverseBlendParams;
    type Output = ();
    const ID: &'static str = "blend.reverse";
    const TITLE: &'static str = "Reverse Blend";
    const DESCRIPTION: &'static str = "Have the objects of blends of a drawing change places on the line they lie on: the first is where the last was. Or have the lowest be the topmost, where they are.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for art in blends(tx.stage(), &p.objects)? {
            let places = middles(tx.stage(), &art);
            let (line, objects) = parts(tx.stage(), &art);
            if let Some(line) = &line {
                let objects = vec![line.clone()];
                paths::ReversePaths.run(tx, paths::PathsParams { objects })?;
            }
            if p.order {
                for object in objects.iter().rev() {
                    relocate(tx, object, &art, 0)?;
                }
                continue;
            }
            let last = places.len().saturating_sub(1);
            put(
                tx,
                &art,
                &|i| match (places.get(i), places.get(last - i.min(last))) {
                    (Some(own), Some(other)) => *other - *own,
                    _ => Vec2::ZERO,
                },
            )?;
        }
        Ok(())
    }
}

/// Where the middle of each of the objects of `art` is, from the lowest up.
fn middles(stage: &Stage, art: &PrimPath) -> Vec<Point> {
    let steps = steps(stage, art).into_iter();
    let own = steps.filter(|step| step.of.is_some());
    own.map(|step| step.middle).collect()
}
