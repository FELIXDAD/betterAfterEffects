//! The dialogs of Object ▸ Path ▸ Split Into Grid and Clean Up.
// Covers in part: `ai:menu/Rows and Columns....`: of paths, not of texts; not compared with Illustrator yet
// Covers in part: `ai:menu/cleanup menu item`: nothing is said where there is nothing to do; not compared with Illustrator yet

use bae_draw::{place, query};
use bae_model::{PrimPath, Stage};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::table::{Value as Shown, Values, Window};
use bae_vector::kurbo::{Affine, Rect};
use serde_json::{Map, Value as Json, json};

use crate::state;

const GRID: &str = "ai.split_grid";
const SPLIT: &str = "art.split_grid";
const CLEAN: &str = "art.clean_up";

/// Of rows and of columns: how many, how large one is, what is between two, and all of it.
const SIDES: [[&str; 4]; 2] = [
    ["rows", "row_height", "row_gutter", "row_total"],
    ["columns", "column_width", "column_gutter", "column_total"],
];

fn area(stage: &Stage, objects: &[PrimPath]) -> Option<Rect> {
    let one = |o: &PrimPath| {
        let within = o.parent().map(|p| place::in_drawing(stage, &p));
        place::bounds(stage, o, within.unwrap_or(Affine::IDENTITY))
    };
    objects.iter().filter_map(one).reduce(|a, b| a.union(b))
}

/// The grid begins with one cell, what is selected.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.id != GRID {
        return;
    }
    let selection = state::of(cx.resources).lock().selection(cx.stage);
    if let Some(area) = area(cx.stage, &selection) {
        for ([_, one, _, all], size) in SIDES.into_iter().zip([area.height(), area.width()]) {
            values.insert(one, Shown::Number(size));
            values.insert(all, Shown::Number(size));
        }
    }
}

/// The size of a cell and that of all of it go together; all of it stays when there are more.
pub fn changed(control: &str, values: &mut Values) {
    let Some([count, one, gutter, all]) = SIDES.into_iter().find(|s| s.contains(&control)) else {
        return;
    };
    let of = |id: &str| values.get(id).and_then(Shown::number);
    let numbers = (of(count), of(one), of(gutter), of(all));
    let (Some(n), Some(size), Some(between), Some(whole)) = numbers else {
        return;
    };
    let between = between * (n - 1.0);
    let (id, value) = match control == one {
        true => (all, size * n + between),
        false => (one, ((whole - between) / n.max(1.0)).max(0.0)),
    };
    values.insert(id, Shown::Number(value));
}

/// What OK runs; its objects are said by who asks. `None`: it is another command.
pub fn runs(cx: &PanelContext<'_>, command: &str, v: &Map<String, Json>) -> Option<Invocation> {
    let number = |id: &str| v.get(id).and_then(Json::as_f64).unwrap_or(0.0);
    let on = |id: &str| v.get(id) == Some(&Json::Bool(true));
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let params = match command {
        CLEAN => json!({
            "drawing": state.drawing(cx.stage)?,
            "points": on("points"),
            "unpainted": on("unpainted"),
            "texts": on("texts"),
        }),
        SPLIT => {
            let [
                [rows, _, row_gutter, high],
                [columns, _, column_gutter, wide],
            ] = SIDES;
            let mut params = json!({
                "rows": number(rows) as u32,
                "columns": number(columns) as u32,
                "gutters": [number(row_gutter), number(column_gutter)],
                "size": [number(wide), number(high)],
            });
            let board = state.board(cx.stage).filter(|_| on("guides"));
            let board = board.and_then(|b| query::artboard_info(cx.stage, &b));
            if let Some(board) = board {
                let ([x, y], [w, h]) = (board.origin, board.size);
                params["guides"] = json!([x, y, x + w, y + h]);
            }
            params
        }
        _ => return None,
    };
    Some(Invocation::with_params(command, params))
}

/// The new rectangles are selected.
pub fn ran(cx: &PanelContext<'_>, does: &Invocation) {
    if does.id == SPLIT {
        state::of(cx.resources).lock().select_new_after(cx.stage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_of_a_grid_go_together() {
        let mut values = Values::new();
        for (id, v) in [("rows", 1.0), ("row_height", 100.0), ("row_gutter", 12.0)] {
            values.insert(id, Shown::Number(v));
        }
        values.insert("row_total", Shown::Number(100.0));
        let mut set = |id: &'static str, v: f64| {
            values.insert(id, Shown::Number(v));
            changed(id, &mut values);
            ["row_height", "row_total"].map(|id| values[id].number().unwrap())
        };
        assert_eq!(set("rows", 4.0), [16.0, 100.0]);
        assert_eq!(set("row_gutter", 0.0), [25.0, 100.0]);
        assert_eq!(set("row_height", 30.0), [30.0, 120.0]);
        assert_eq!(set("row_total", 200.0), [50.0, 200.0]);
        // More gutter than there is room.
        assert_eq!(set("row_gutter", 90.0), [0.0, 200.0]);
    }
}
