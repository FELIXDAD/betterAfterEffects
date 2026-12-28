//! The Pattern Options panel: how the pieces of a pattern lie, how large one is, and how many are
//! seen around it while it is worked on.
// Covers in part: `ai:panel/Adobe Pattern Panel Toggle`, `ai:menu/Adobe Pattern Panel Toggle`: the piece does not follow the artwork's size, no overlapping, no swatch bounds, no colors for the edge, not compared with Illustrator in a window yet

use bae_draw::query;
use bae_draw::tiling::{Tile, Tiling};
use bae_model::{PrimPath, Stage, Value};
use bae_ui::{PanelContext, PanelSpawn};
use bae_ui_panels::table::{Is, Part, Side, Step, Unit, Value as Shown};
use serde_json::json;

use crate::state::{self, DrawState, SharedDraw};

pub const OPTIONS: &str = "ai.pattern_options";

/// What is seen of a pattern while it is worked on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternView {
    pub copies: [i64; 2],
    /// How much of the others is seen, 0 to 1.
    pub dim: f64,
    /// Whether `dim` holds.
    pub dims: bool,
    pub edge: bool,
    /// Width and height go together.
    link: bool,
}

impl Default for PatternView {
    /// (Illustrator's.)
    fn default() -> Self {
        PatternView {
            copies: [5; 2],
            dim: 0.7,
            dims: true,
            edge: true,
            link: false,
        }
    }
}

/// The pattern the panel is about: the one that is worked on, else that of the swatch that is
/// chosen or of something selected.
fn pattern(stage: &Stage, state: &mut DrawState) -> Option<PrimPath> {
    let alone = state.isolated(stage).map(|i| i.path);
    let is_pattern = |path: &PrimPath| {
        let view = stage.prim(path);
        view.is_some_and(|v| v.is_a(&bae_model::PrimType::PATTERN))
    };
    let selection = state.selection(stage);
    let chosen = || crate::objects::pattern(stage, &state.swatches, &selection);
    alone.filter(is_pattern).or_else(chosen)
}

pub struct PatternOptions(SharedDraw);

impl PatternOptions {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        PatternOptions(state::of(spawn.resources))
    }
}

fn token(tile: Tile) -> &'static str {
    match tile {
        Tile::Grid => "grid",
        Tile::BrickRow => "brick_row",
        Tile::BrickColumn => "brick_column",
        Tile::HexColumn => "hex_column",
        Tile::HexRow => "hex_row",
    }
}

/// `1/3` of the list, and back.
fn part(text: &str) -> Option<f64> {
    let (top, bottom) = text.split_once('/')?;
    Some(top.parse::<f64>().ok()? / bottom.parse::<f64>().ok()?)
}

const PARTS: [&str; 9] = [
    "1/4", "1/3", "1/2", "2/3", "3/4", "1/5", "2/5", "3/5", "4/5",
];

fn named(offset: f64) -> &'static str {
    let far = |text: &&&str| (part(text).unwrap_or(0.5) - offset).abs();
    let near = PARTS.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
    near.copied().unwrap_or("1/2")
}

impl Side for PatternOptions {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        let state = &mut *self.0.lock();
        let seen = state.pattern_view;
        let own = match control.id {
            "copies" => Some(Shown::Text(format!(
                "{}x{}",
                seen.copies[0], seen.copies[1]
            ))),
            "dim" => Some(Shown::On(seen.dims)),
            "dim_to" => Some(Shown::Number((seen.dim * 100.0).round())),
            "show_tile" => Some(Shown::On(seen.edge)),
            "link" => Some(Shown::On(seen.link)),
            _ => None,
        };
        if let Some(own) = own {
            return Is::Now(own);
        }
        let path = pattern(cx.stage, state);
        let is_alone = state.isolated(cx.stage).map(|i| i.path) == path && path.is_some();
        let view = path.as_ref().and_then(|p| cx.stage.prim(p));
        let tiling = view.as_ref().and_then(Tiling::of);
        let value = match (control.id, &tiling) {
            ("make", _) => return Is::Now(Shown::On(false)),
            ("edit", _) if path.is_some() => return Is::Now(Shown::On(false)),
            ("exit", _) if is_alone => return Is::Now(Shown::On(false)),
            ("edit" | "exit", _) => return Is::Idle(None),
            ("name", _) => view.as_ref().and_then(|v| {
                let name = v.value("name").and_then(Value::as_str)?;
                Some(Shown::Text(name.to_owned()))
            }),
            ("tile", Some(t)) => Some(Shown::Text(token(t.tile).to_owned())),
            ("brick_offset", Some(t)) => Some(Shown::Text(named(t.offset).to_owned())),
            ("width", Some(t)) => Some(Shown::Number(t.size[0])),
            ("height", Some(t)) => Some(Shown::Number(t.size[1])),
            ("name" | "tile" | "brick_offset" | "width" | "height", None) => None,
            _ => return Is::NotDone,
        };
        match value {
            Some(value) => Is::Now(value),
            None => Is::Idle(None),
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Shown, step: Step) {
        let state = &mut *self.0.lock();
        let seen = &mut state.pattern_view;
        match (control.id, &value) {
            ("copies", Shown::Text(text)) => {
                let two = text.split_once('x');
                let two = two.and_then(|(a, b)| Some([a.parse().ok()?, b.parse().ok()?]));
                seen.copies = two.unwrap_or(seen.copies);
                return;
            }
            ("dim", Shown::On(on)) => return seen.dims = *on,
            ("dim_to", Shown::Number(v)) => return seen.dim = (v / 100.0).clamp(0.0, 1.0),
            ("show_tile", Shown::On(on)) => return seen.edge = *on,
            ("link", Shown::On(on)) => return seen.link = *on,
            _ => {}
        }
        let linked = seen.link;
        if step != Step::Done {
            return;
        }
        let Some(path) = pattern(cx.stage, state) else {
            return;
        };
        let Some(tiling) = cx.stage.prim(&path).and_then(|v| Tiling::of(&v)) else {
            return;
        };
        let mut params = json!({"pattern": path});
        match (control.id, value) {
            ("name", Shown::Text(name)) => params["name"] = json!(name),
            ("tile", Shown::Text(tile)) => params["tile"] = json!(tile),
            ("brick_offset", Shown::Text(text)) => params["offset"] = json!(part(&text)),
            ("width" | "height", Shown::Number(v)) => {
                let i = usize::from(control.id == "height");
                let mut size = tiling.size;
                let times = v / size[i];
                size[i] = v;
                if linked {
                    size[1 - i] *= times;
                }
                params["size"] = json!(size);
            }
            _ => return,
        }
        cx.invoke_with("pattern.update", params);
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        match control.id {
            "make" => cx.invoke("draw.pattern_make"),
            "edit" => cx.invoke("draw.pattern_edit"),
            "exit" => self.0.lock().leave(cx.stage, true),
            _ => {}
        }
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        crate::windows::unit(cx, name)
    }
}

/// The edge of the piece that is worked on, in the coordinates of its artwork; `None`: it is no
/// pattern, or that is not to be seen.
pub fn edge(stage: &Stage, state: &DrawState, path: &PrimPath) -> Option<[f64; 2]> {
    let view = stage.prim(path)?;
    let is = view.is_a(&bae_model::PrimType::PATTERN) && state.pattern_view.edge;
    Some(Tiling::of(&view).filter(|_| is)?.size)
}

/// How the pieces around the one that is worked on are seen: how many, and how much of them.
pub fn around(stage: &Stage, state: &DrawState, path: &PrimPath) -> Option<([i64; 2], f64)> {
    let is = query::is_apart(stage, path) && !query::is_symbol(stage, path);
    let seen = state.pattern_view;
    let dim = if seen.dims { seen.dim } else { 1.0 };
    is.then_some((seen.copies, dim))
        .filter(|_| seen.copies != [1; 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_have_the_names_of_the_list() {
        for name in PARTS {
            assert_eq!(named(part(name).unwrap()), name);
        }
        assert_eq!(named(0.34), "1/3");
    }
}
