//! Object ▸ Path: Clean Up and Split Into Grid.

use bae_vector::kurbo::{Rect, Shape as _};
use serde::Deserialize;

use super::art::add_as;
use super::cut::replace;
use super::order::{home, in_order};
use super::pathfinder::{look_of, new_path};
use super::*;
use crate::{look, place, query, shape};

pub struct CleanUp;

#[derive(Deserialize, JsonSchema)]
pub struct CleanUpParams {
    pub drawing: PrimPath,
    /// Paths of a single anchor.
    #[serde(default = "yes")]
    pub points: bool,
    /// Paths without a fill or stroke, but no guides and nothing that clips.
    #[serde(default = "yes")]
    pub unpainted: bool,
    /// Texts that say nothing.
    #[serde(default = "yes")]
    pub texts: bool,
}

fn yes() -> bool {
    true
}

impl Command for CleanUp {
    type Params = CleanUpParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.clean_up";
    const TITLE: &'static str = "Clean Up";
    const DESCRIPTION: &'static str = "Delete what nobody sees of a drawing: single anchors, paths without a fill and a stroke, empty texts. What is locked or hidden stays. Returns what is gone.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        if query::drawing_info(tx.stage(), &p.drawing).is_none() {
            return Err(fail(format!("{} is not a drawing", p.drawing)));
        }
        let mut paths = Vec::new();
        for layer in query::layers(tx.stage(), &p.drawing) {
            empty(tx.stage(), &layer, &p, &mut paths);
        }
        paths.iter().try_for_each(|path| art::delete(tx, path))?;
        Ok(ArtOutput { paths })
    }
}

/// Puts what goes of `within` into `out`. `true`: nothing of it is left, and it is a group.
fn empty(stage: &Stage, within: &PrimPath, p: &CleanUpParams, out: &mut Vec<PrimPath>) -> bool {
    let Some(view) = stage.prim(within) else {
        return false;
    };
    let is = |attr: &str, value: bool| view.value(attr) == Some(&Value::Bool(value));
    let live = view.value("live:kind").and_then(Value::as_str);
    if is("locked", true) || is("visible", false) || live.is_some_and(|kind| kind != "none") {
        return false;
    }
    if view.is_a(&PrimType::ART_PATH) {
        let outline = shape::outline(&view);
        let point = outline.is_some_and(|o| o.contours.iter().all(|c| c.anchors.len() < 2));
        let painted = look::items(&view).into_iter().any(|item| {
            let kind = view
                .value(&look::attr(&item, "kind"))
                .and_then(Value::as_str);
            kind.is_some_and(|kind| kind != "none")
        });
        let plain = !is("guide", true) && !is("clips", true);
        return p.points && point || p.unpainted && !painted && plain;
    }
    if view.is_a(&PrimType::ART_TEXT) {
        let text = view.value("text:source");
        let says = matches!(text, Some(Value::TextDocument(text)) if !text.text.is_empty());
        return p.texts && !says;
    }
    let inside = query::artwork(stage, within);
    let mut gone = Vec::new();
    for art in &inside {
        if empty(stage, art, p, &mut gone) {
            gone.push(art.clone());
        }
    }
    let all = gone.iter().filter(|g| inside.contains(g)).count() == inside.len();
    if view.is_a(&PrimType::ART_GROUP) && all && !inside.is_empty() {
        // (The group goes with them.)
        return true;
    }
    out.append(&mut gone);
    false
}

pub struct SplitGrid;

#[derive(Deserialize, JsonSchema)]
pub struct SplitGridParams {
    /// Paths: the grid is as large as they are together, painted as the topmost.
    pub objects: Vec<PrimPath>,
    pub rows: u32,
    pub columns: u32,
    /// Points between two rows, and between two columns.
    #[serde(default)]
    pub gutters: [f64; 2],
    /// Another width and height of all of it.
    #[serde(default)]
    pub size: Option<[f64; 2]>,
    /// Guides along all edges, from side to side of this area: left, top, right, bottom.
    #[serde(default)]
    pub guides: Option<[f64; 4]>,
}

impl Command for SplitGrid {
    type Params = SplitGridParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.split_grid";
    const TITLE: &'static str = "Split Into Grid";
    const DESCRIPTION: &'static str = "Put a grid of rectangles in place of paths of a drawing, with a gutter between them. Returns the rectangles, row by row.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let objects = outermost(&p.objects);
        for object in &objects {
            require_art(tx.stage(), object)?;
            if !tx.stage().require_prim(object)?.is_a(&PrimType::ART_PATH) {
                return Err(fail(format!("{object} is not a path")));
            }
        }
        let objects = in_order(tx.stage(), objects);
        let areas = objects.iter().filter_map(|o| {
            let within = place::in_drawing(tx.stage(), &o.parent()?);
            place::bounds(tx.stage(), o, within)
        });
        let area = areas.reduce(|a, b| a.union(b));
        let (Some(area), Some(top)) = (area, objects.first()) else {
            return Err(fail("there is nothing to split"));
        };
        let size = p.size.unwrap_or([area.width(), area.height()]);
        let numbers = [size, p.gutters].concat();
        finite("the grid", &numbers)?;
        let counts = [p.columns, p.rows];
        if counts.contains(&0) || u64::from(p.rows) * u64::from(p.columns) > 100_000 {
            return Err(fail("a grid has from 1 to 100000 cells"));
        }
        let gutters = [p.gutters[1], p.gutters[0]];
        let sides = [0, 1].map(|i| {
            let count = f64::from(counts[i]);
            (size[i] - gutters[i] * (count - 1.0)) / count
        });
        if sides.iter().any(|side| *side <= 0.0) || gutters.iter().any(|g| *g < 0.0) {
            return Err(fail("nothing is left between the gutters"));
        }
        let at = |i: usize, k: u32| [area.x0, area.y0][i] + f64::from(k) * (sides[i] + gutters[i]);
        let look = look_of(tx.stage(), top)?;
        let (within, _) = home(tx.stage(), top);
        let around = place::in_drawing(tx.stage(), &within);
        let mut cells = Vec::with_capacity((p.rows * p.columns) as usize);
        for row in 0..p.rows {
            for column in 0..p.columns {
                let (x, y) = (at(0, column), at(1, row));
                let cell = Rect::new(x, y, x + sides[0], y + sides[1]).to_path(0.1);
                cells.push(new_path(&cell, around, Some(&look), false));
            }
        }
        let paths = replace(tx, top, cells)?;
        for object in objects.iter().skip(1) {
            art::delete(tx, object)?;
        }
        if let Some([x0, y0, x1, y1]) = p.guides {
            let line = |a: [f64; 2], b: [f64; 2]| {
                let mut line = bae_vector::kurbo::BezPath::new();
                line.move_to((a[0], a[1]));
                line.line_to((b[0], b[1]));
                let mut new = new_path(&line, around, None, false);
                new.set.insert("guide".to_owned(), Value::Bool(true));
                new
            };
            let mut lines = Vec::new();
            for (i, count) in counts.into_iter().enumerate() {
                let mut edges: Vec<f64> = (0..count)
                    .flat_map(|k| [at(i, k), at(i, k) + sides[i]])
                    .collect();
                // (Without a gutter two edges are one.)
                edges.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
                lines.extend(edges.into_iter().map(|v| match i {
                    0 => line([v, y0], [v, y1]),
                    _ => line([x0, v], [x1, v]),
                }));
            }
            // Under the rectangles.
            let all = tx.stage().children(&within);
            let last = paths
                .last()
                .and_then(|last| all.iter().position(|c| c == last));
            let index = last.map_or(0, |i| i + 1);
            for (i, new) in lines.into_iter().enumerate() {
                add_as(tx, &within, index + i, new, None)?;
            }
        }
        Ok(ArtOutput { paths })
    }
}
