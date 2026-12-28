//! Object ▸ Repeat: made, set, taken apart, made of objects of its own.

use bae_vector::kurbo::{Affine, Point, Rect, Vec2};
use serde::Deserialize;

use super::art::{add, copies};
use super::blend::{end, shift_in};
use super::order::{GroupArt, GroupArtParams, relocate, ungroup};
use super::*;
use crate::letters::Installed;
use crate::made::Made;
use crate::query;
use crate::repeat::Repeat;
use crate::scene::Painter;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RepeatKind {
    /// Around a point.
    Radial,
    /// Side by side, in rows and columns.
    Grid,
    /// Once more, on the other side of a line.
    Mirror,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GridKind {
    Grid,
    /// Every second row begins half a piece later.
    BrickRow,
    /// Every second column does.
    BrickColumn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GridFlip {
    None,
    /// What is left is right.
    Horizontal,
    /// What is above is below.
    Vertical,
}

/// What is not said stays as it is, or is as large as the artwork needs it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, JsonSchema)]
pub struct RepeatOptions {
    /// Radial: 1 to 100, with the artwork itself.
    #[serde(default)]
    pub instances: Option<i64>,
    /// Radial: from the middle of the artwork to the point it goes around, in points.
    #[serde(default)]
    pub radius: Option<f64>,
    /// Radial: the first of them is on top.
    #[serde(default)]
    pub reverse_overlap: Option<bool>,
    /// Grid: between two pieces, in points; less than 0: they overlap.
    #[serde(default)]
    pub horizontal: Option<f64>,
    #[serde(default)]
    pub vertical: Option<f64>,
    #[serde(default, rename = "type")]
    pub grid: Option<GridKind>,
    /// Grid: every second row, every second column.
    #[serde(default)]
    pub flip_row: Option<GridFlip>,
    #[serde(default)]
    pub flip_column: Option<GridFlip>,
    /// Grid: how large all of it is; there are as many pieces as there is room for.
    #[serde(default)]
    pub size: Option<[f64; 2]>,
    /// Mirror: degrees; 90: it stands.
    #[serde(default)]
    pub axis: Option<f64>,
    /// In the drawing: the point it goes around, the left top corner of the grid, a point of the
    /// mirror.
    #[serde(default)]
    pub at: Option<[f64; 2]>,
}

/// Repeats of a drawing.
#[derive(Deserialize, JsonSchema)]
pub struct RepeatsParams {
    pub objects: Vec<PrimPath>,
}

/// Which of `objects` are repeats that are made here.
fn repeats(stage: &Stage, objects: &[PrimPath]) -> Result<Vec<PrimPath>, CommandError> {
    let mut all = outermost(objects);
    all.retain(|o| stage.prim(o).is_some_and(|v| Repeat::of(&v).is_some()));
    if all.is_empty() {
        return Err(fail("none of them is a repeat that can be changed"));
    }
    all.iter().try_for_each(|o| require_art(stage, o))?;
    Ok(all)
}

/// The box around what is in `art`, in its coordinates.
fn inside(stage: &Stage, art: &PrimPath) -> Result<Rect, CommandError> {
    let drawing = query::drawing_of(stage, art).unwrap_or_else(PrimPath::root);
    let all = Painter::new(stage, &drawing, &Installed).inside(art);
    all.ok_or_else(|| fail("nothing in it can be seen"))
}

pub(super) fn token(value: impl Serialize) -> Value {
    // (They are called as the attributes have them.)
    let name = serde_json::to_value(value).ok();
    let name = name.and_then(|v| v.as_str().map(str::to_owned));
    Value::Enum(name.unwrap_or_default())
}

/// Between pieces where nobody says it, and from the artwork to the mirror, in points.
const GAP: f64 = 10.0;
/// How many pieces a new grid has in a row and in a column.
const FIRST: f64 = 3.0;

fn write(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
    kind: RepeatKind,
    p: &RepeatOptions,
) -> Result<(), CommandError> {
    let was = tx.stage().require_prim(art)?;
    let was = Repeat::of(&was);
    let all = inside(tx.stage(), art)?;
    let given = [p.radius, p.horizontal, p.vertical, p.axis];
    finite(
        "a number of the repeat",
        &given.iter().flatten().copied().collect::<Vec<_>>(),
    )?;
    finite(
        "where the repeat is",
        &p.at.iter().flatten().copied().collect::<Vec<_>>(),
    )?;
    finite(
        "how large the repeat is",
        &p.size.iter().flatten().copied().collect::<Vec<_>>(),
    )?;
    set(tx, art, "repeat:kind", token(kind))?;
    let own = crate::place::in_drawing(tx.stage(), art).inverse();
    let at = p.at.map(|[x, y]| own * Point::new(x, y));
    let point = |at: Point| Value::Vec2([at.x, at.y]);
    match kind {
        RepeatKind::Radial => {
            let middle = match was {
                Some(Repeat::Radial { middle, .. }) => Some(middle),
                _ => None,
            };
            let mut middle = at.or(middle);
            if let Some(radius) = p.radius {
                let way = middle
                    .map(|m| m - all.center())
                    .filter(|w| w.hypot() > 1e-9);
                let way = way.map_or(Vec2::new(0.0, 1.0), Vec2::normalize);
                middle = Some(all.center() + way * radius.max(0.0));
            }
            // (So far that the pieces next to each other do not touch.)
            let usual = || all.center() + Vec2::new(0.0, 1.5 * all.width().max(all.height()));
            set(tx, art, "repeat:at", point(middle.unwrap_or_else(usual)))?;
            if let Some(count) = p.instances {
                if !(1..=100).contains(&count) {
                    return Err(fail("a radial repeat has 1 to 100 instances"));
                }
                set(tx, art, "repeat:instances", Value::Int(count))?;
            }
            if let Some(reverse) = p.reverse_overlap {
                set(tx, art, "repeat:reverse", Value::Bool(reverse))?;
            }
        }
        RepeatKind::Grid => {
            let (area, mut spacing) = match was {
                Some(Repeat::Grid { area, spacing, .. }) => (Some(area), spacing),
                _ => (None, [GAP; 2]),
            };
            for (own, new) in spacing.iter_mut().zip([p.horizontal, p.vertical]) {
                *own = new.unwrap_or(*own);
            }
            let size = [all.width(), all.height()];
            let usual = |i: usize| (FIRST * (size[i] + spacing[i]) - spacing[i]).max(size[i]);
            let size = match (p.size, area) {
                (Some(size), _) => size.map(|v| v.max(0.0)),
                (None, Some(area)) => [area.width(), area.height()],
                _ => [usual(0), usual(1)],
            };
            let corner = at.or(area.map(|a| a.origin())).unwrap_or(all.origin());
            set(tx, art, "repeat:at", point(corner))?;
            set(tx, art, "repeat:size", Value::Vec2(size))?;
            set(tx, art, "repeat:spacing", Value::Vec2(spacing))?;
            if let Some(grid) = p.grid {
                set(tx, art, "repeat:grid", token(grid))?;
            }
            for (attr, flip) in [
                ("repeat:flip_row", p.flip_row),
                ("repeat:flip_column", p.flip_column),
            ] {
                if let Some(flip) = flip {
                    set(tx, art, attr, token(flip))?;
                }
            }
        }
        RepeatKind::Mirror => {
            let through = match was {
                Some(Repeat::Mirror { through, .. }) => Some(through),
                _ => None,
            };
            let usual = || Point::new(all.x1 + GAP, all.center().y);
            let through = at.or(through).unwrap_or_else(usual);
            set(tx, art, "repeat:at", point(through))?;
            if let Some(axis) = p.axis {
                set(tx, art, "repeat:axis", Value::Float(axis))?;
            }
        }
    }
    Ok(())
}

// ----------------------------------------------------------------

pub struct MakeRepeat;

#[derive(Deserialize, JsonSchema)]
pub struct MakeRepeatParams {
    /// Objects of a drawing; not layers.
    pub objects: Vec<PrimPath>,
    pub kind: RepeatKind,
    #[serde(flatten)]
    pub options: RepeatOptions,
    /// Last segment of its path (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for MakeRepeat {
    type Params = MakeRepeatParams;
    type Output = order::GroupOutput;
    const ID: &'static str = "repeat.make";
    const TITLE: &'static str = "Make Repeat";
    const DESCRIPTION: &'static str = "Have objects of a drawing be seen over and over: around a point, in rows and columns, or once more in a mirror. They are in the repeat and are edited as before: all of it follows. It is where the topmost of them was; their paths change.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<order::GroupOutput, CommandError> {
        let made = GroupArt.run(
            tx,
            GroupArtParams {
                objects: p.objects,
                name: None,
                clip: false,
                prim: p.prim,
            },
        )?;
        set(tx, &made.path, "live:kind", Value::Enum("repeat".into()))?;
        write(tx, &made.path, p.kind, &p.options)?;
        Ok(made)
    }
}

pub struct SetRepeat;

#[derive(Deserialize, JsonSchema)]
pub struct SetRepeatParams {
    /// Repeats; other objects among them stay as they are.
    pub objects: Vec<PrimPath>,
    /// Default: each stays what it is.
    #[serde(default)]
    pub kind: Option<RepeatKind>,
    #[serde(flatten)]
    pub options: RepeatOptions,
}

impl Command for SetRepeat {
    type Params = SetRepeatParams;
    type Output = ();
    const ID: &'static str = "repeat.set";
    const TITLE: &'static str = "Repeat Options";
    const DESCRIPTION: &'static str = "Set how repeats of a drawing are laid out: how many are around a point and how far from it, the gaps, kind and size of a grid, where a mirror is. Of what a repeat of that kind does not have nothing is set.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for repeat in repeats(tx.stage(), &p.objects)? {
            let is = Repeat::of(&tx.stage().require_prim(&repeat)?);
            let is = match is {
                Some(Repeat::Grid { .. }) => RepeatKind::Grid,
                Some(Repeat::Mirror { .. }) => RepeatKind::Mirror,
                _ => RepeatKind::Radial,
            };
            write(tx, &repeat, p.kind.unwrap_or(is), &p.options)?;
        }
        Ok(())
    }
}

pub struct ReleaseRepeat;

impl Command for ReleaseRepeat {
    type Params = RepeatsParams;
    type Output = ArtOutput;
    const ID: &'static str = "repeat.release";
    const TITLE: &'static str = "Release Repeat";
    const DESCRIPTION: &'static str = "Take the objects out of repeats of a drawing: they are seen once again. Returns the objects, topmost first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut paths = Vec::new();
        for repeat in repeats(tx.stage(), &p.objects)? {
            end(tx, &repeat)?;
            ungroup(tx, &repeat, false, &mut paths)?;
        }
        Ok(ArtOutput { paths })
    }
}

pub struct ExpandRepeat;

impl Command for ExpandRepeat {
    type Params = RepeatsParams;
    type Output = ArtOutput;
    const ID: &'static str = "repeat.expand";
    const TITLE: &'static str = "Expand Repeat";
    const DESCRIPTION: &'static str = "Make objects of all that is seen of repeats of a drawing: each repeat is a group of them then. Returns the groups.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let paths = repeats(tx.stage(), &p.objects)?;
        for repeat in &paths {
            expand_repeat(tx, repeat)?;
        }
        Ok(ArtOutput { paths })
    }
}

/// Makes objects of all that is seen of the repeat `art`, which is a group with these then.
fn expand_repeat(tx: &mut Transaction<'_>, art: &PrimPath) -> Result<(), CommandError> {
    let view = tx.stage().require_prim(art)?;
    let repeat = Repeat::of(&view).ok_or_else(|| fail(format!("{art} is no repeat")))?;
    let all = inside(tx.stage(), art)?;
    let objects = query::artwork(tx.stage(), art);
    // Copies first: the objects themselves go into a group, and have other paths then.
    let places = repeat.places(all);
    let mut pieces = Vec::with_capacity(places.len());
    for to in &places {
        pieces.push(match *to == Affine::IDENTITY {
            true => objects.clone(),
            false => copies(tx, &objects, Vec::new())?,
        });
    }
    for (to, objects) in places.into_iter().zip(pieces) {
        let one = match <[PrimPath; 1]>::try_from(objects) {
            Ok([one]) => one,
            Err(objects) => {
                let several = GroupArtParams {
                    objects,
                    name: None,
                    clip: false,
                    prim: None,
                };
                GroupArt.run(tx, several)?.path
            }
        };
        // (The lowest first: each goes on top of those before it.)
        let one = relocate(tx, &one, art, 0)?;
        if to != Affine::IDENTITY {
            shift_in(tx, art, &one, to)?;
        }
    }
    if let Some(area) = repeat.clip(all) {
        let mut set = BTreeMap::new();
        set.insert("clips".to_owned(), Value::Bool(true));
        let clip = NewArt {
            kind: NewKind::Shape {
                shape: "rectangle".into(),
                at: [area.center().x, area.center().y],
                size: [area.width(), area.height()],
            },
            name: None,
            set,
            mask: None,
            effects: Vec::new(),
        };
        add(tx, art, 0, clip)?;
    }
    end(tx, art)
}

/// Makes objects of all that is drawn of a group that BAI makes of what is in it; of any other
/// nothing.
pub fn expand_made(tx: &mut Transaction<'_>, art: &PrimPath) -> Result<(), CommandError> {
    let made = Made::of(&tx.stage().require_prim(art)?);
    match made {
        Some(Made::Blend(_)) => super::blend::expand_blend(tx, art),
        Some(Made::Repeat(_)) => expand_repeat(tx, art),
        Some(Made::Envelope(_)) => super::envelope::expand_envelope(tx, art),
        Some(Made::LivePaint(_)) => super::live_paint::expand_live_paint(tx, art),
        None => Ok(()),
    }
}
