//! Artboards. (The layouts are those of November's `bae-storyboard`.)

use super::*;
use crate::place::{self, Placed};
use crate::{ARTBOARDS, query};
use bae_model::commands::move_everywhere;
use bae_vector::kurbo::{Affine, Rect, Vec2};
use serde::Deserialize;

/// Illustrator's default spacing between artboards.
const SPACING: f64 = 20.0;
/// Its largest canvas.
const LARGEST: f64 = 16_383.0;

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct NewArtboard {
    /// Shown name (default the next free "Artboard N").
    #[serde(default)]
    pub name: Option<String>,
    /// Width and height in points (default 1920 × 1080).
    #[serde(default)]
    pub size: Option<[f64; 2]>,
    /// Its top left corner in the drawing, y down (default: to the right of the others).
    #[serde(default)]
    pub origin: Option<[f64; 2]>,
}

fn check_size(size: [f64; 2]) -> Result<(), CommandError> {
    match size.iter().all(|v| (1.0..=LARGEST).contains(v)) {
        true => Ok(()),
        false => Err(fail("an artboard is from 1 to 16383 points wide and high")),
    }
}

fn boards(stage: &Stage, drawing: &PrimPath) -> Vec<query::ArtboardInfo> {
    let all = query::artboards(stage, drawing);
    all.iter()
        .filter_map(|a| query::artboard_info(stage, a))
        .collect()
}

fn area(board: &query::ArtboardInfo) -> Rect {
    let [x, y] = board.origin;
    Rect::new(x, y, x + board.size[0], y + board.size[1])
}

pub(super) fn add(
    tx: &mut Transaction<'_>,
    drawing: &PrimPath,
    new: NewArtboard,
    index: Option<usize>,
    prim: Option<String>,
) -> Result<PrimPath, CommandError> {
    let size = new.size.unwrap_or([1920.0, 1080.0]);
    check_size(size)?;
    let others = boards(tx.stage(), drawing);
    let origin = new.origin.unwrap_or_else(|| {
        let last = others
            .iter()
            .max_by(|a, b| area(a).x1.total_cmp(&area(b).x1));
        last.map_or([0.0; 2], |last| [area(last).x1 + SPACING, last.origin[1]])
    });
    finite("the place of an artboard", &origin)?;
    let name = new
        .name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| {
            let mut names = (1..).map(|n| format!("Artboard {n}"));
            let free = names.find(|n| others.iter().all(|o| o.name != *n));
            free.unwrap_or_default()
        });
    let folder = child(drawing, ARTBOARDS)?;
    ensure_folder(tx, &folder)?;
    let path = child(&folder, &prim.unwrap_or_else(|| new_name("artboard")))?;
    if tx.stage().has_prim(&path) {
        return Err(fail(format!("{path} is there already")));
    }
    create(tx, &path, PrimType::ARTBOARD, index)?;
    set(tx, &path, "name", Value::String(name))?;
    set(tx, &path, "size", Value::Vec2(size))?;
    set(tx, &path, "origin", Value::Vec2(origin))?;
    Ok(path)
}

fn require(stage: &Stage, artboard: &PrimPath) -> Result<query::ArtboardInfo, CommandError> {
    query::artboard_info(stage, artboard)
        .ok_or_else(|| fail(format!("{artboard} is not an artboard")))
}

fn goes_along(stage: &Stage, art: &PrimPath) -> bool {
    let is = |attr: &str, or: bool| {
        let view = stage.prim(art);
        view.map_or(or, |v| {
            v.value(attr).map_or(or, |v| *v == Value::Bool(true))
        })
    };
    is("visible", true) && !is("locked", false)
}

/// Artboards go to other places, each with the artwork on it.
fn move_boards(
    tx: &mut Transaction<'_>,
    drawing: &PrimPath,
    to: &[(PrimPath, [f64; 2])],
    with_artwork: bool,
) -> Result<(), CommandError> {
    // In the order of the panel: artwork on two of them goes with the first one, however little of
    // it is there. (Measured, Illustrator 30.4.)
    let moved: Vec<(Rect, Vec2)> = (boards(tx.stage(), drawing).iter())
        .filter_map(|board| {
            let (_, to) = to.iter().find(|(path, _)| *path == board.path)?;
            let by = place::point(*to) - place::point(board.origin);
            Some((area(board), by))
        })
        .collect();
    if with_artwork {
        let mut moves = Vec::new();
        let mut open = query::layers(tx.stage(), drawing);
        while let Some(layer) = open.pop() {
            // As Illustrator: what is locked or hidden stays.
            if !goes_along(tx.stage(), &layer) {
                continue;
            }
            let to_layer = place::in_drawing(tx.stage(), &layer);
            for art in query::artwork(tx.stage(), &layer) {
                let view = tx.stage().require_prim(&art)?;
                if view.is_a(&PrimType::ART_LAYER) {
                    open.push(art);
                    continue;
                }
                let Some(is) = place::bounds(tx.stage(), &art, to_layer) else {
                    continue;
                };
                let on = |(b, _): &&(Rect, Vec2)| {
                    is.x0 < b.x1 && is.x1 > b.x0 && is.y0 < b.y1 && is.y1 > b.y0
                };
                let by = moved.iter().find(on).map(|(_, by)| *by);
                let by = by.filter(|by| *by != Vec2::ZERO && goes_along(tx.stage(), &art));
                if let Some(by) = by {
                    moves.push((art, to_layer.inverse() * Affine::translate(by) * to_layer));
                }
            }
        }
        for (art, by) in moves {
            let was = Placed::of(&tx.stage().require_prim(&art)?);
            for (attr, value) in was.after(by).changes(&was) {
                set(tx, &art, attr, value)?;
            }
        }
    }
    for (path, origin) in to {
        set(tx, path, "origin", Value::Vec2(*origin))?;
    }
    Ok(())
}

// ----------------------------------------------------------------

pub struct CreateArtboard;

#[derive(Deserialize, JsonSchema)]
pub struct CreateArtboardParams {
    pub drawing: PrimPath,
    #[serde(flatten)]
    pub artboard: NewArtboard,
    /// Its place in the Artboards panel, 0 the first (default the last).
    #[serde(default)]
    pub index: Option<usize>,
    /// The last segment of its path (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ArtboardOutput {
    pub path: PrimPath,
}

impl Command for CreateArtboard {
    type Params = CreateArtboardParams;
    type Output = ArtboardOutput;
    const ID: &'static str = "artboard.create";
    const TITLE: &'static str = "New Artboard";
    const DESCRIPTION: &'static str = "Add an artboard to a drawing. Artwork is in the drawing's layers, not in an artboard: whatever lies there is on it.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<ArtboardOutput, CommandError> {
        if query::drawing_info(tx.stage(), &p.drawing).is_none() {
            return Err(fail(format!("{} is not a drawing", p.drawing)));
        }
        let path = add(tx, &p.drawing, p.artboard, p.index, p.prim)?;
        Ok(ArtboardOutput { path })
    }
}

pub struct UpdateArtboard;

#[derive(Deserialize, JsonSchema)]
pub struct UpdateArtboardParams {
    pub artboard: PrimPath,
    #[serde(default)]
    pub name: Option<String>,
    /// Width and height in points; the top left corner stays.
    #[serde(default)]
    pub size: Option<[f64; 2]>,
    /// Its top left corner in the drawing.
    #[serde(default)]
    pub origin: Option<[f64; 2]>,
    /// The artwork on it moves with it, but not what is locked or hidden (Move/Copy Artwork with Artboard; default
    /// true).
    #[serde(default = "yes")]
    pub with_artwork: bool,
    /// Its place in the Artboards panel, 0 the first.
    #[serde(default)]
    pub index: Option<usize>,
}

fn yes() -> bool {
    true
}

impl Command for UpdateArtboard {
    type Params = UpdateArtboardParams;
    type Output = ();
    const ID: &'static str = "artboard.update";
    const TITLE: &'static str = "Artboard Options";
    const DESCRIPTION: &'static str = "Rename, resize or move an artboard, with the artwork on it or alone, or give it another place among the others. What is left out stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require(tx.stage(), &p.artboard)?;
        if let Some(name) = p.name {
            if name.trim().is_empty() {
                return Err(fail("an artboard has a name"));
            }
            set(tx, &p.artboard, "name", Value::String(name))?;
        }
        if let Some(size) = p.size {
            check_size(size)?;
            set(tx, &p.artboard, "size", Value::Vec2(size))?;
        }
        if let Some(index) = p.index {
            let folder = p.artboard.parent().ok_or(ModelError::RootNotEditable)?;
            let is = tx.stage().children(&folder);
            let is = is.iter().position(|a| *a == p.artboard);
            if is != Some(index) {
                move_everywhere(tx, &p.artboard, &p.artboard, Some(index))?;
            }
        }
        if let Some(origin) = p.origin {
            finite("the place of an artboard", &origin)?;
            let drawing = query::drawing_of(tx.stage(), &p.artboard);
            let drawing = drawing.ok_or_else(|| fail("it is in no drawing"))?;
            move_boards(tx, &drawing, &[(p.artboard, origin)], p.with_artwork)?;
        }
        Ok(())
    }
}

pub struct DeleteArtboards;

#[derive(Deserialize, JsonSchema)]
pub struct DeleteArtboardsParams {
    pub artboards: Vec<PrimPath>,
}

impl Command for DeleteArtboards {
    type Params = DeleteArtboardsParams;
    type Output = ();
    const ID: &'static str = "artboard.delete";
    const TITLE: &'static str = "Delete Artboards";
    const DESCRIPTION: &'static str = "Delete artboards. The artwork on them stays in the drawing, as in Illustrator. A drawing keeps one artboard at least.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for artboard in &p.artboards {
            require(tx.stage(), artboard)?;
            let drawing = query::drawing_of(tx.stage(), artboard);
            let all = drawing
                .map(|d| query::artboards(tx.stage(), &d))
                .unwrap_or_default();
            if all.iter().all(|a| p.artboards.contains(a)) {
                return Err(fail("a drawing has one artboard at least"));
            }
        }
        p.artboards.iter().try_for_each(|a| art::delete(tx, a))
    }
}

/// Illustrator's Rearrange All Artboards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArtboardLayout {
    /// Rows of `columns` artboards, from left to right, then down.
    #[default]
    GridByRow,
    /// Columns of `columns` artboards, down, then to the right.
    GridByColumn,
    Row,
    Column,
}

pub struct RearrangeArtboards;

#[derive(Deserialize, JsonSchema)]
pub struct RearrangeArtboardsParams {
    pub drawing: PrimPath,
    #[serde(default)]
    pub layout: ArtboardLayout,
    /// How many are in a row (grid_by_row) or a column (grid_by_column); default about the square
    /// root of how many there are.
    #[serde(default)]
    pub columns: Option<u32>,
    /// Points between them (default 20).
    #[serde(default)]
    pub spacing: Option<f64>,
    #[serde(default)]
    pub right_to_left: bool,
    /// Each moves with the artwork on it, but not with what is locked or hidden (default true).
    #[serde(default = "yes")]
    pub with_artwork: bool,
}

impl Command for RearrangeArtboards {
    type Params = RearrangeArtboardsParams;
    type Output = ();
    const ID: &'static str = "artboard.rearrange";
    const TITLE: &'static str = "Rearrange All Artboards";
    const DESCRIPTION: &'static str = "Lay out all artboards of a drawing in a grid, row or column with even spaces, in the order of the Artboards panel, with the artwork on them (Illustrator: Object > Artboards > Rearrange All).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let spacing = p.spacing.unwrap_or(SPACING);
        if !(0.0..=LARGEST).contains(&spacing) {
            return Err(fail("the space between artboards is zero or more points"));
        }
        let boards = boards(tx.stage(), &p.drawing);
        let n = boards.len();
        if n == 0 {
            return Err(fail(format!("{} has no artboards", p.drawing)));
        }
        let down = matches!(
            p.layout,
            ArtboardLayout::GridByColumn | ArtboardLayout::Column
        );
        let in_line = match p.layout {
            ArtboardLayout::Row | ArtboardLayout::Column => n,
            ArtboardLayout::GridByRow | ArtboardLayout::GridByColumn => {
                let about = (n as f64).sqrt().ceil() as usize;
                p.columns.map_or(about, |c| c as usize).clamp(1, n)
            }
        };
        // One line after another, as far on as the largest of the one before; in a line one
        // directly after another, whatever is in the other lines. (Measured, Illustrator 30.4.)
        let mut places: Vec<[f64; 2]> = Vec::with_capacity(n);
        let mut across = 0.0;
        for line in boards.chunks(in_line) {
            let (mut along, mut largest) = (0.0, 0.0f64);
            for board in line {
                let [w, h] = board.size;
                let (long, thick) = if down { (h, w) } else { (w, h) };
                places.push(if down {
                    [across, along]
                } else {
                    [along, across]
                });
                along += long + spacing;
                largest = largest.max(thick);
            }
            across += largest + spacing;
        }
        let ends = places.iter().zip(&boards).map(|(at, b)| at[0] + b.size[0]);
        let wide = ends.fold(0.0, f64::max);
        let corner = |k: usize| boards.iter().map(|b| b.origin[k]).fold(f64::MAX, f64::min);
        let (left, top) = (corner(0), corner(1));
        let to = boards.iter().zip(places).map(|(board, [x, y])| {
            let x = if p.right_to_left {
                wide - x - board.size[0]
            } else {
                x
            };
            (board.path.clone(), [left + x, top + y])
        });
        let to: Vec<_> = to.collect();
        move_boards(tx, &p.drawing, &to, p.with_artwork)
    }
}
