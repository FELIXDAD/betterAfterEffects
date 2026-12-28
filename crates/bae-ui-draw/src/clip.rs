//! Edit ▸ Cut, Copy and the ways to paste: what is copied stays in the program, for all documents of
//! the project.
// Covers in part: `ai:menu/cut`, `ai:menu/copy`: not for other programs, whole paths where only some anchors are selected

use std::sync::Arc;

use bae_draw::commands::{Copied, copied, new_name};
use bae_model::PrimPath;
use bae_ui::PanelContext;
use bae_vector::kurbo::Rect;
use serde_json::json;

use crate::state::{self, DrawState};

pub const CUT: &str = "edit.cut";
pub const COPY: &str = "edit.copy";
pub const PASTE: &str = "edit.paste";
const FRONT: &str = "draw.paste_front";
const BACK: &str = "draw.paste_back";
const IN_PLACE: &str = "draw.paste_in_place";
// Covers in part: `ai:menu/pasteInAllArtboard`: not compared in a window yet
const ALL_BOARDS: &str = "draw.paste_all_artboards";
// Covers in part: `ai:menu/pasteWithoutFormatting`: objects are pasted as they are, not while a text is typed
const PLAIN: &str = "draw.paste_plain";

pub const ACTIONS: &[&str] = &[CUT, COPY, PASTE, FRONT, BACK, IN_PLACE, ALL_BOARDS, PLAIN];

/// What was copied, topmost first, and what it covered.
#[derive(Clone, Debug, Default)]
pub struct Clipboard {
    art: Arc<[Copied]>,
    area: Option<Rect>,
}

impl Clipboard {
    pub fn is_empty(&self) -> bool {
        self.art.is_empty()
    }
}

/// `false`: it is none of [`ACTIONS`].
pub fn act(id: &str, cx: &mut PanelContext<'_>) -> bool {
    if !ACTIONS.contains(&id) {
        return false;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let selection = state.selection(cx.stage);
    match id {
        CUT | COPY => {
            if selection.is_empty() {
                return true;
            }
            let (art, area) = copied(cx.stage, &selection);
            state.clipboard = Clipboard {
                art: art.into(),
                area,
            };
            if id == CUT {
                state.select(Vec::new());
                cx.invoke_with("art.delete", json!({"objects": selection}));
            }
        }
        _ => paste(id, cx, &mut state, &selection),
    }
    true
}

fn paste(id: &str, cx: &mut PanelContext<'_>, state: &mut DrawState, selection: &[PrimPath]) {
    let Some(drawing) = state.drawing(cx.stage) else {
        return;
    };
    let Clipboard { art, area } = state.clipboard.clone();
    let Some(layer) = state.layer(cx.stage).filter(|_| !art.is_empty()) else {
        return;
    };
    let mut params = json!({"within": layer, "art": *art});
    if id == ALL_BOARDS {
        return on_all(cx, state, &drawing, &params, art.len());
    }
    match id {
        // In the middle of what is seen.
        PASTE | PLAIN => {
            let look = state.looks.get(&drawing).map(|l| l.middle);
            if let (Some([x, y]), Some(area)) = (look, area) {
                let from = area.center();
                params["move"] = json!([x - from.x, y - from.y]);
            }
        }
        // Where it was, before or behind what is selected.
        FRONT | BACK => {
            let ordered = bae_draw::commands::in_order(cx.stage, selection.to_vec());
            let by = match id {
                FRONT => ordered.first(),
                _ => ordered.last(),
            };
            let within = by.and_then(PrimPath::parent);
            match (by, within) {
                (Some(by), Some(within)) => {
                    let all = bae_draw::query::artwork(cx.stage, &within);
                    let at = all.iter().position(|p| p == by).unwrap_or(0);
                    params["within"] = json!(within);
                    // (Behind it is before the next one.)
                    let at = if id == FRONT { at } else { at + 1 };
                    match all.get(at) {
                        Some(next) => params["above"] = json!(next),
                        None => params["back"] = true.into(),
                    }
                }
                _ => params["back"] = (id == BACK).into(),
            }
        }
        _ => {}
    }
    let names: Vec<String> = art.iter().map(|_| new_name("art")).collect();
    params["prims"] = json!(names);
    state.select_after(cx.stage, names);
    cx.invoke_with("art.paste", params);
}

/// Onto each artboard, where it was on the one in use.
fn on_all(
    cx: &mut PanelContext<'_>,
    state: &mut DrawState,
    drawing: &PrimPath,
    params: &serde_json::Value,
    count: usize,
) {
    let stage = cx.stage;
    let info = |board: &PrimPath| bae_draw::query::artboard_info(stage, board);
    let Some(from) = state.board(stage).as_ref().and_then(info) else {
        return;
    };
    let boards = bae_draw::query::artboards(stage, drawing).into_iter();
    let mut names = Vec::new();
    let mut all = Vec::new();
    for board in boards.filter_map(|board| info(&board)) {
        let own: Vec<String> = (0..count).map(|_| new_name("art")).collect();
        let mut params = params.clone();
        params["move"] = json!([0, 1].map(|i| board.origin[i] - from.origin[i]));
        params["prims"] = json!(own);
        names.extend(own);
        all.push(("art.paste", params));
    }
    state.select_after(stage, names);
    crate::edits::as_one(cx, all);
}

#[cfg(test)]
mod tests {
    use bae_draw::query;
    use bae_model::Value;

    use super::*;
    use crate::testing::{Desk, rectangle};

    fn names(desk: &Desk) -> String {
        let layer = query::layers(&desk.stage, &desk.drawing).remove(0);
        let all = query::artwork(&desk.stage, &layer);
        let name = |p: &PrimPath| desk.stage.prim(p).unwrap().display_name();
        all.iter().map(name).collect::<Vec<_>>().join(" ")
    }

    fn left(desk: &Desk, path: &PrimPath) -> [f64; 2] {
        let to = bae_draw::place::in_drawing(&desk.stage, &path.parent().unwrap());
        let is = bae_draw::place::bounds(&desk.stage, path, to).unwrap();
        [is.x0, is.y0]
    }

    #[test]
    fn what_is_copied_is_pasted() {
        let one = |name: &str, x: f64| bae_draw::NewArt {
            name: Some(name.into()),
            ..rectangle(
                [x, 100.0, 40.0, 40.0],
                &[("transform:opacity", Value::Float(50.0))],
            )
        };
        let mut desk = Desk::new(vec![one("A", 100.0), one("B", 200.0), one("C", 300.0)]);
        let act = |desk: &mut Desk, id: &str| {
            desk.go(|cx| assert!(super::act(id, cx)));
        };
        let now = |desk: &Desk| desk.state.lock().selection(&desk.stage);
        let a = desk.objects[0].clone();
        desk.state.lock().select(vec![a.clone()]);
        act(&mut desk, COPY);
        // Before and behind B.
        desk.state.lock().select(vec![desk.objects[1].clone()]);
        act(&mut desk, FRONT);
        assert_eq!(names(&desk), "A A B C");
        let new = now(&desk);
        assert_eq!((new.len(), left(&desk, &new[0])), (1, [100.0, 100.0]));
        assert_ne!(new[0], a);
        let opacity = desk
            .stage
            .prim(&new[0])
            .unwrap()
            .value("transform:opacity")
            .cloned();
        assert_eq!(opacity, Some(Value::Float(50.0)));
        desk.state.lock().select(vec![desk.objects[1].clone()]);
        act(&mut desk, BACK);
        assert_eq!(names(&desk), "A A B A C");
        desk.undo();
        desk.undo();
        assert_eq!(names(&desk), "A B C");
        // Into the middle of what is seen; what was cut is still there to be pasted, often.
        let look = bae_ui_panels::view::Look {
            zoom: 1.0,
            middle: [500.0, 500.0],
            turned: 0.0,
        };
        let drawing = desk.drawing.clone();
        desk.state.lock().looks.insert(drawing, look);
        desk.state.lock().select(desk.objects[..2].to_vec());
        act(&mut desk, CUT);
        assert_eq!((names(&desk).as_str(), now(&desk).len()), ("C", 0));
        act(&mut desk, PASTE);
        assert_eq!(names(&desk), "A B C");
        // (Both are 140 wide and 40 high.)
        let new = now(&desk);
        assert_eq!(left(&desk, &new[0]), [430.0, 480.0]);
        assert_eq!(left(&desk, &new[1]), [530.0, 480.0]);
        act(&mut desk, IN_PLACE);
        assert_eq!(names(&desk), "A B A B C");
        assert_eq!(left(&desk, &now(&desk)[0]), [100.0, 100.0]);
        // On each artboard it is where it is on the one in use.
        let drawing = desk.drawing.clone();
        let one = query::artboards(&desk.stage, &drawing).remove(0);
        let from = query::artboard_info(&desk.stage, &one).unwrap().origin;
        let new = json!({"drawing": drawing, "name": "Two", "size": [400, 300],
            "origin": [from[0] + 2000.0, from[1] + 30.0]});
        desk.go(|cx| cx.invoke_with("artboard.create", new));
        desk.state.lock().choose_board(one);
        act(&mut desk, ALL_BOARDS);
        let new = now(&desk);
        assert_eq!(new.len(), 4);
        let mut all: Vec<[f64; 2]> = new.iter().map(|p| left(&desk, p)).collect();
        all.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let wanted = [
            [100.0, 100.0],
            [200.0, 100.0],
            [2100.0, 130.0],
            [2200.0, 130.0],
        ];
        assert_eq!(all, wanted);
        desk.undo();
        assert_eq!(names(&desk), "A B A B C", "one step");
    }
}
