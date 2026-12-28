//! Patterns: artwork that is repeated in a fill or a stroke.

use std::collections::{BTreeMap, HashSet};

use bae_vector::kurbo::Affine;
use serde::Deserialize;

use super::art::copies;
use super::brush::take;
use super::order::{GroupArt, GroupArtParams};
use super::swatch::{self, NewSwatch};
use super::symbol::numbered;
use super::*;
use crate::tiling::{Tile, Tiling};
use crate::{PATTERNS, SWATCHES, query};

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PatternOutput {
    pub pattern: PrimPath,
    /// The swatch that paints with it.
    pub swatch: Option<PrimPath>,
    /// Where the first piece was in the drawing: the objects are seen there once more when the
    /// pattern begins there.
    pub at: [f64; 2],
}

fn names(stage: &Stage, drawing: &PrimPath) -> HashSet<String> {
    let folder = child(drawing, PATTERNS);
    let all = folder
        .map_or(Vec::new(), |f| stage.children(&f))
        .into_iter();
    all.filter_map(|p| Some(stage.prim(&p)?.value("name")?.as_str()?.to_owned()))
        .collect()
}

pub struct CreatePattern;

#[derive(Deserialize, JsonSchema)]
pub struct CreatePatternParams {
    pub drawing: PrimPath,
    /// Objects of the drawing, which stay as they are. What is lowest is the piece that is repeated
    /// if that is a rectangle without a fill and a stroke; else it is as large as they are.
    pub objects: Vec<PrimPath>,
    /// With a number if another pattern has it.
    #[serde(default)]
    pub name: Option<String>,
    /// No swatch for it.
    #[serde(default)]
    pub without_swatch: bool,
    /// The last segment of its path (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for CreatePattern {
    type Params = CreatePatternParams;
    type Output = PatternOutput;
    const ID: &'static str = "pattern.create";
    const TITLE: &'static str = "New Pattern";
    const DESCRIPTION: &'static str = "Make a pattern of objects of a drawing, and a swatch for it. A fill has it with fill:kind pattern and fill:pattern (art.set_look).";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<PatternOutput, CommandError> {
        if query::drawing_info(tx.stage(), &p.drawing).is_none() {
            return Err(fail(format!("{} is not a drawing", p.drawing)));
        }
        if p.objects.is_empty() {
            return Err(fail("a pattern is made of objects"));
        }
        let name = p.name.filter(|n| !n.trim().is_empty());
        let name = numbered(
            &names(tx.stage(), &p.drawing),
            name.as_deref().unwrap_or("New Pattern"),
        );
        let folder = child(&p.drawing, PATTERNS)?;
        ensure_folder(tx, &folder)?;
        let pattern = child(&folder, &p.prim.unwrap_or_else(|| new_name("pattern")))?;
        create(tx, &pattern, PrimType::PATTERN, None)?;
        set(tx, &pattern, "name", Value::String(name.clone()))?;
        let area = take(tx, &pattern, &p.objects, Affine::IDENTITY)?;
        let size = Value::Vec2([area.width(), area.height()]);
        set(tx, &pattern, "tile_size", size)?;
        let swatch = match p.without_swatch {
            true => None,
            false => {
                let kind = Value::Enum("pattern".into());
                let attrs = [
                    ("swatch_kind", kind),
                    ("pattern", Value::PrimRef(pattern.clone())),
                ];
                let attrs = attrs.map(|(attr, value)| (attr.to_owned(), value));
                let new = NewSwatch {
                    name: Some(name),
                    set: BTreeMap::from(attrs),
                };
                let within = child(&p.drawing, SWATCHES)?;
                ensure_folder(tx, &within)?;
                Some(swatch::add(tx, &within, new, None)?)
            }
        };
        Ok(PatternOutput {
            pattern,
            swatch,
            at: [area.x0, area.y0],
        })
    }
}

pub struct UpdatePattern;

#[derive(Deserialize, JsonSchema)]
pub struct UpdatePatternParams {
    pub pattern: PrimPath,
    /// No other pattern of the drawing has it.
    #[serde(default)]
    pub name: Option<String>,
    /// Of the piece that is repeated, from the left top corner of its artwork's coordinates on.
    #[serde(default)]
    pub size: Option<[f64; 2]>,
    /// How the pieces lie side by side.
    #[serde(default)]
    pub tile: Option<TileKind>,
    /// Of bricks: how much of a piece each row or column begins later, 0 to 1.
    #[serde(default)]
    pub offset: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TileKind {
    Grid,
    BrickRow,
    BrickColumn,
    /// Hexagons that stand in columns.
    HexColumn,
    /// Hexagons that lie in rows.
    HexRow,
}

impl Command for UpdatePattern {
    type Params = UpdatePatternParams;
    type Output = ();
    const ID: &'static str = "pattern.update";
    const TITLE: &'static str = "Pattern Options";
    const DESCRIPTION: &'static str = "Give a pattern of a drawing another name, or have a larger or smaller piece of it be repeated. Its artwork is edited as any other: what is painted with it changes.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let is = tx
            .stage()
            .prim(&p.pattern)
            .is_some_and(|v| v.is_a(&PrimType::PATTERN));
        let drawing = query::drawing_of(tx.stage(), &p.pattern).filter(|_| is);
        let drawing =
            drawing.ok_or_else(|| fail(format!("{} is not a pattern of a drawing", p.pattern)))?;
        if let Some(name) = p.name {
            let name = name.trim().to_owned();
            let view = tx.stage().require_prim(&p.pattern)?;
            let same = view.value("name").and_then(Value::as_str) == Some(name.as_str());
            if name.is_empty() {
                return Err(fail("a pattern has a name"));
            }
            if !same && names(tx.stage(), &drawing).contains(&name) {
                return Err(fail(format!("there is a pattern called {name}")));
            }
            set(tx, &p.pattern, "name", Value::String(name))?;
        }
        if let Some(size) = p.size {
            finite("its size", &size)?;
            if size.iter().any(|v| *v < 0.01) {
                return Err(fail("the piece of a pattern has a size"));
            }
            set(tx, &p.pattern, "tile_size", Value::Vec2(size))?;
        }
        if let Some(tile) = p.tile {
            set(tx, &p.pattern, "tile_type", super::repeat::token(tile))?;
        }
        if let Some(offset) = p.offset {
            if !(0.0..=1.0).contains(&offset) {
                return Err(fail("a row of bricks begins less than a brick later"));
            }
            set(tx, &p.pattern, "brick_offset", Value::Float(offset))?;
        }
        Ok(())
    }
}

/// Has `pattern` be a plain grid of larger pieces that look the same, for programs that know no
/// other; one that is a grid stays as it is.
pub fn plain_pattern(tx: &mut Transaction<'_>, pattern: &PrimPath) -> Result<(), CommandError> {
    let tiling = Tiling::of(&tx.stage().require_prim(pattern)?);
    let Some(tiling) = tiling.filter(|t| t.tile != Tile::Grid) else {
        return Ok(());
    };
    let objects = query::artwork(tx.stage(), pattern);
    let (size, places) = tiling.plain();
    if objects.is_empty() || places.is_empty() {
        return Ok(());
    }
    // One piece, cut to its size, and that as often as it is in the larger one.
    let [w, h] = tiling.size;
    let several = GroupArtParams {
        objects,
        name: None,
        clip: false,
        prim: None,
    };
    let piece = GroupArt.run(tx, several)?.path;
    let edge = NewArt {
        kind: NewKind::Shape {
            shape: "rectangle".into(),
            at: [w / 2.0, h / 2.0],
            size: tiling.size,
        },
        name: None,
        set: BTreeMap::from([("clips".to_owned(), Value::Bool(true))]),
        mask: None,
        effects: Vec::new(),
    };
    // (In the coordinates of the group, which are those of the pattern moved.)
    let edge = super::art::add(tx, &piece, 0, edge)?;
    let own = crate::place::Placed::of(&tx.stage().require_prim(&piece)?).matrix();
    shift(tx, &edge, own.inverse())?;
    for at in &places[1..] {
        let copy = copies(tx, std::slice::from_ref(&piece), Vec::new())?;
        shift(tx, &copy[0], Affine::translate(*at))?;
    }
    shift(tx, &piece, Affine::translate(places[0]))?;
    set(tx, pattern, "tile_size", Value::Vec2(size))?;
    set(tx, pattern, "tile_type", Value::Enum("grid".into()))?;
    Ok(())
}
