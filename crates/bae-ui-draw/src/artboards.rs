//! The Artboards panel: all of the document in front, in their order.
// Covers in part: `ai:panel/Adobe Artboard Palette`, `ai:menu/Adobe Artboard Palette`: new, delete, order, convert and options; no duplicating and dragging, names are written in the options, not compared with Illustrator in a window yet

use bae_draw::place;
use bae_draw::query::{self, ArtboardInfo};
use bae_model::{PrimPath, PrimType, Stage, UNDO_GROUP, UndoGroup};
use bae_ui::{Icon, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::table::{
    self, Cell, Is, Listed, Part, Row, Side, Step, Unit, Value as Shown, Window,
};
use bae_vector::kurbo::Rect;
use serde_json::{Value as Json, json};

use crate::state::{self, DrawState, SharedDraw};

pub const ARTBOARDS: &str = "ai.artboards";

pub struct Boards {
    state: SharedDraw,
    drawing: Option<PrimPath>,
    boards: Vec<ArtboardInfo>,
    /// Those that are chosen; the last of them is the active one.
    chosen: Vec<PrimPath>,
    at: Option<(u64, Option<PrimPath>)>,
    /// One that was asked for: the canvas goes there when it is there.
    new: Option<PrimPath>,
}

fn area(board: &ArtboardInfo) -> Rect {
    let ([x, y], [w, h]) = (board.origin, board.size);
    Rect::new(x, y, x + w, y + h)
}

/// Whether any artwork is on it.
fn is_empty(stage: &Stage, drawing: &PrimPath, board: &ArtboardInfo) -> bool {
    let on = area(board);
    let mut open = query::layers(stage, drawing);
    while let Some(within) = open.pop() {
        let to = place::in_drawing(stage, &within);
        for art in query::artwork(stage, &within) {
            let view = stage.prim(&art);
            if view.is_some_and(|v| v.is_a(&PrimType::ART_LAYER)) {
                open.push(art);
                continue;
            }
            let is = place::bounds(stage, &art, to);
            if is.is_some_and(|is| is.x0 < on.x1 && is.x1 > on.x0 && is.y0 < on.y1 && is.y1 > on.y0)
            {
                return false;
            }
        }
    }
    true
}

impl Boards {
    fn new(state: SharedDraw) -> Self {
        Boards {
            state,
            drawing: None,
            boards: Vec::new(),
            chosen: Vec::new(),
            at: None,
            new: None,
        }
    }

    fn look(&mut self, stage: &Stage) {
        let mut state = self.state.lock();
        self.drawing = state.drawing(stage);
        let at = Some((stage.revision(), self.drawing.clone()));
        if self.at != at {
            let all = self.drawing.iter();
            let all = all.flat_map(|d| query::artboards(stage, d));
            let all = all.filter_map(|b| query::artboard_info(stage, &b));
            self.boards = all.collect();
            self.at = at;
        }
        let new = self.new.as_ref();
        let new = new.and_then(|new| self.boards.iter().find(|b| b.path == *new));
        if let (Some(new), Some(drawing)) = (new, &self.drawing) {
            let middle = area(new).center();
            if let Some(look) = state.looks.get_mut(drawing) {
                look.middle = [middle.x, middle.y];
            }
            state.choose_board(new.path.clone());
            self.chosen = vec![new.path.clone()];
            self.new = None;
        }
        let there = |p: &PrimPath| self.boards.iter().any(|b| b.path == *p);
        self.chosen.retain(there);
        // (The artboard tool and the canvas choose, too.)
        if let Some(active) = state.board(stage)
            && !self.chosen.contains(&active)
        {
            self.chosen = vec![active];
        }
    }

    fn at_chosen(&self) -> Option<usize> {
        let last = self.chosen.last()?;
        self.boards.iter().position(|b| b.path == *last)
    }

    /// The chosen one a place up or down.
    fn shift(&self, cx: &mut PanelContext<'_>, down: bool) {
        let Some(at) = self.at_chosen() else { return };
        let to = if down { at + 1 } else { at.wrapping_sub(1) };
        if to < self.boards.len() {
            let params = json!({"artboard": self.boards[at].path, "index": to});
            cx.invoke_with("artboard.update", params);
        }
    }
}

/// What of the selection is a rectangle, and where.
fn rectangles(stage: &Stage, selection: Vec<PrimPath>) -> Vec<(PrimPath, Rect)> {
    let all = selection.into_iter().filter_map(|path| {
        let view = stage.prim(&path)?;
        let outline = bae_draw::shape::outline(&view)?;
        let [one] = outline.contours.as_slice() else {
            return None;
        };
        let straight = |v: [f64; 2]| v == [0.0; 2];
        let corners = one
            .anchors
            .iter()
            .all(|a| straight(a.into) && straight(a.out));
        let to = place::in_drawing(stage, &path);
        let is = to * place::bez_path(&outline);
        let area = place::bounds_with(stage, &path, to)?;
        // (All of its corners are those of its box.)
        let own = |p: bae_vector::kurbo::Point| {
            let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
            (near(p.x, area.x0) || near(p.x, area.x1)) && (near(p.y, area.y0) || near(p.y, area.y1))
        };
        let mut ends = is.elements().iter().filter_map(|el| el.end_point());
        let is = one.closed && one.anchors.len() == 4 && corners && ends.all(own);
        is.then_some((path, area))
    });
    all.collect()
}

/// Convert to Artboards: a rectangle that is selected is one then, and gone itself. The last one is
/// the active one.
pub fn convert(cx: &mut PanelContext<'_>, state: &mut DrawState) {
    let stage = cx.stage;
    let Some(drawing) = state.drawing(stage) else {
        return;
    };
    let all = rectangles(stage, state.selection(stage));
    if all.is_empty() {
        return;
    }
    let boards = query::artboards(stage, &drawing).into_iter();
    let boards = boards.filter_map(|b| query::artboard_info(stage, &b));
    let mut taken: Vec<String> = boards.map(|b| b.name).collect();
    let group = UndoGroup::new();
    let mut run = |id: &str, mut params: Json| {
        params[UNDO_GROUP] = json!(group);
        cx.invoke_with(id, params);
    };
    for (_, area) in &all {
        let name = crate::names::free("Artboard {n}", &taken);
        let prim = bae_draw::commands::new_name("artboard");
        let size = [area.width(), area.height()];
        let origin = [area.x0, area.y0];
        let params = json!({"drawing": drawing, "name": name, "size": size, "origin": origin,
            "prim": prim});
        run("artboard.create", params);
        taken.push(name);
        if let Ok(path) = drawing
            .child(bae_draw::ARTBOARDS)
            .and_then(|all| all.child(&prim))
        {
            state.choose_board(path);
        }
    }
    let gone: Vec<&PrimPath> = all.iter().map(|(path, _)| path).collect();
    run("art.delete", json!({"objects": gone}));
}

impl Side for Boards {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        let can = |can: bool| match can {
            true => Is::Now(Shown::On(false)),
            false => Is::Idle(None),
        };
        let any = self.drawing.is_some();
        let is_chosen = |b: Option<&ArtboardInfo>| b.is_some_and(|b| self.chosen.contains(&b.path));
        match control.id {
            "list" | "new" => can(any),
            // (One stays.)
            "delete" => can(any && self.chosen.len() < self.boards.len()),
            "delete_empty" | "rearrange" => can(self.boards.len() > 1),
            "options" | "rename" => can(!self.chosen.is_empty()),
            // (One alone: AI-ARTBOARDS-016, 018.)
            "up" => can(self.chosen.len() == 1 && !is_chosen(self.boards.first())),
            "down" => can(self.chosen.len() == 1 && !is_chosen(self.boards.last())),
            "convert" => {
                let selection = self.state.lock().selection(cx.stage);
                can(!rectangles(cx.stage, selection).is_empty())
            }
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        let Some(drawing) = self.drawing.clone() else {
            return;
        };
        match control.id {
            "new" => {
                let size = self.at_chosen().map(|i| self.boards[i].size);
                let taken: Vec<String> = self.boards.iter().map(|b| b.name.clone()).collect();
                let name = crate::names::free("Artboard {n}", &taken);
                // Under the active one in the list, to the right of all on the canvas, which goes
                // there (AI-ARTBOARDS-012, 031).
                let index = self.at_chosen().map(|at| at + 1);
                let prim = bae_draw::commands::new_name("artboard");
                let folder = drawing.child(bae_draw::ARTBOARDS);
                self.new = folder.and_then(|f| f.child(&prim)).ok();
                let mut params = json!({"drawing": drawing, "name": name, "size": size});
                params["index"] = json!(index);
                params["prim"] = json!(prim);
                cx.invoke_with("artboard.create", params);
            }
            "delete" => {
                cx.invoke_with("artboard.delete", json!({"artboards": self.chosen}));
            }
            "delete_empty" => {
                let empty = self.boards.iter();
                let empty = empty.filter(|b| is_empty(cx.stage, &drawing, b));
                let mut empty: Vec<&PrimPath> = empty.map(|b| &b.path).collect();
                if empty.len() == self.boards.len() {
                    empty.remove(0);
                }
                if !empty.is_empty() {
                    cx.invoke_with("artboard.delete", json!({"artboards": empty}));
                }
            }
            "options" | "rename" => cx.invoke("ai.artboard_options"),
            "rearrange" => cx.invoke("ai.rearrange_artboards"),
            "up" => self.shift(cx, false),
            "down" => self.shift(cx, true),
            "convert" => convert(cx, &mut self.state.lock()),
            _ => {}
        }
    }

    fn rows(&self, _: &PanelContext<'_>, _: &Part) -> usize {
        self.boards.len()
    }

    fn row(&self, _: &PanelContext<'_>, _: &Part, at: usize) -> Row {
        let Some(board) = self.boards.get(at) else {
            return Row::default();
        };
        Row {
            id: board.path.to_string(),
            cells: vec![
                Cell::Text((at + 1).to_string()),
                Cell::Text(board.name.clone()),
                Cell::Icon(Icon::Artboard),
            ],
            selected: self.chosen.contains(&board.path),
            ..Row::default()
        }
    }

    fn listed(&mut self, _: &mut PanelContext<'_>, _: &Part, did: Listed) {
        let path = |id: &String| PrimPath::new(id).ok();
        match did {
            Listed::Select(all) => {
                self.chosen = all.iter().filter_map(path).collect();
                if let Some(last) = self.chosen.last() {
                    self.state.lock().choose_board(last.clone());
                }
            }
            // (AI-ARTBOARDS-020, 038: it is seen whole.)
            Listed::Press(id) => {
                if let Some(board) = path(&id) {
                    let mut state = self.state.lock();
                    state.choose_board(board);
                    state.ask(crate::canvas::ids::FIT_ARTBOARD);
                }
            }
            _ => {}
        }
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        crate::windows::unit(cx, name)
    }
}

pub struct ArtboardsPanel {
    window: &'static Window,
    side: Boards,
}

impl ArtboardsPanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        ArtboardsPanel {
            window,
            side: Boards::new(state::of(spawn.resources)),
        }
    }
}

impl Panel for ArtboardsPanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx.stage);
        table::show(ui, cx, self.window, &mut self.side);
    }

    fn menu(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx.stage);
        table::menu(ui, cx, self.window, &mut self.side);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};

    fn names(side: &Boards) -> Vec<String> {
        side.boards.iter().map(|b| b.name.clone()).collect()
    }

    #[test]
    fn artboards_are_made_ordered_and_deleted() {
        let window = crate::windows::tables().get(ARTBOARDS).unwrap();
        // (The first artboard is 1920 × 1080: one is on it, one beside.)
        let mut desk = Desk::new(vec![
            rectangle([100.0, 100.0, 50.0, 50.0], &[]),
            rectangle([9000.0, 0.0, 300.0, 200.0], &[]),
        ]);
        let mut side = Boards::new(desk.state.clone());
        let press = |desk: &mut Desk, side: &mut Boards, id: &str| {
            // (Some are lines of the menu only.)
            let mut part = None;
            window.each(&mut |p| part = part.or((p.id == id).then_some(p)));
            let part = part.unwrap();
            desk.go(|cx| {
                side.look(cx.stage);
                assert_eq!(side.is(cx, part), Is::Now(Shown::On(false)), "{id}");
                side.press(cx, part);
            });
            side.look(&desk.stage);
        };
        // AI-ARTBOARDS-012 to 031: under the active one, to the right of all; the canvas goes there.
        let look = |desk: &Desk| desk.state.lock().looks[&desk.drawing].middle;
        let start = bae_ui_panels::view::Look {
            zoom: 1.0,
            middle: [960.0, 540.0],
            turned: 0.0,
        };
        let drawing = desk.drawing.clone();
        desk.state.lock().looks.insert(drawing, start);
        press(&mut desk, &mut side, "new");
        press(&mut desk, &mut side, "new");
        assert_eq!(side.boards.len(), 3);
        assert_eq!(side.boards[2].size, side.boards[0].size);
        let places = |side: &Boards| side.boards.iter().map(|b| b.origin).collect::<Vec<_>>();
        let line = [[0.0, 0.0], [1940.0, 0.0], [3880.0, 0.0]];
        assert_eq!(places(&side), line);
        assert_eq!(look(&desk), [4840.0, 540.0]);
        let list = window.part("list").unwrap();
        let ids: Vec<String> = side.boards.iter().map(|b| b.path.to_string()).collect();
        desk.go(|cx| side.listed(cx, list, Listed::Select(vec![ids[0].clone()])));
        assert_eq!(look(&desk), [4840.0, 540.0]);
        press(&mut desk, &mut side, "new");
        assert_eq!(places(&side), [line[0], [5820.0, 0.0], line[1], line[2]]);
        assert_eq!(side.chosen, [side.boards[1].path.clone()]);
        desk.undo();
        side.look(&desk.stage);
        assert_eq!(look(&desk), [6780.0, 540.0]);
        // Two of them cannot go up or down.
        let two = vec![ids[0].clone(), ids[2].clone()];
        desk.go(|cx| side.listed(cx, list, Listed::Select(two)));
        for id in ["up", "down"] {
            let part = window.part(id).unwrap();
            assert_eq!(desk.go(|cx| side.is(cx, part)), Is::Idle(None), "{id}");
        }
        let first = names(&side);
        // The last one to the front, step by step.
        let last = side.boards[2].path.to_string();
        desk.go(|cx| side.listed(cx, list, Listed::Select(vec![last.clone()])));
        assert_eq!(
            desk.state.lock().board(&desk.stage).unwrap().to_string(),
            last
        );
        press(&mut desk, &mut side, "up");
        press(&mut desk, &mut side, "up");
        let wanted = [2, 0, 1].map(|i| first[i].clone());
        assert_eq!(names(&side), wanted);
        assert!(desk.go(|cx| side.row(cx, list, 0)).selected);
        let up = window.part("up").unwrap();
        assert_eq!(desk.go(|cx| side.is(cx, up)), Is::Idle(None));
        // Those with nothing on them go.
        press(&mut desk, &mut side, "delete_empty");
        assert_eq!(names(&side), [first[0].clone()]);
        desk.undo();
        side.look(&desk.stage);
        assert_eq!(side.boards.len(), 3);
        // A rectangle becomes one.
        let one = desk.objects[1].clone();
        desk.state.lock().select(vec![one.clone()]);
        press(&mut desk, &mut side, "convert");
        let new = side.boards.last().unwrap();
        assert_eq!((new.origin, new.size), ([9000.0, 0.0], [300.0, 200.0]));
        assert!(!desk.stage.has_prim(&one));
        desk.undo();
        assert!(desk.stage.has_prim(&one));
    }
}
