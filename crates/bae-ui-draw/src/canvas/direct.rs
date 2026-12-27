//! The direct selection tool: anchors, their handles and the pieces between them. As measured
//! (docs/reference/ai/interaction/direct-selection.md, its lines are AI-DIRECT-…).
// Covers in part: `ai:tool/Adobe Direct Select Tool`: no copy of a piece with Alt, no corner widgets, nothing snaps
// Covers: `ai:tool/Adobe Direct Object Select Tool`

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use bae_draw::units::Units;
use bae_draw::{pick, place, query, shape};
use bae_model::outline::{Anchor, Outline};
use bae_model::{PREVIEW, PrimPath, PrimType, Stage, UNDO_GROUP, UndoGroup};
use bae_ui::PanelContext;
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{
    Affine, CubicBez, ParamCurve as _, ParamCurveNearest as _, Point, Rect, Vec2,
};
use egui::{Color32, Modifiers, Pos2, Stroke, StrokeKind, Ui, vec2};
use serde_json::{Value as Json, json};

use super::select::along;
use crate::state::DrawState;

/// How near something is hit (3 and 4 pixels of a screen at 150 % are, 5 are not: AI-DIRECT-017).
const REACH: f64 = 3.0;
/// Points the pointer goes before it drags.
const FAR: f32 = 3.0;
/// The anchors of more paths than this are not drawn.
const MOST: usize = 2000;
const ANCHOR: f32 = 5.0;
const HANDLE: f32 = 2.5;

/// An anchor of a path: which contour, which of it. A piece is called by the anchor it begins at.
type At = (usize, usize);

/// What of a path is selected.
#[derive(Clone, Debug, PartialEq)]
struct Picked {
    path: PrimPath,
    anchors: BTreeSet<At>,
    pieces: BTreeSet<At>,
}

#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Handle {
        path: PrimPath,
        at: At,
        out: bool,
    },
    Anchor {
        path: PrimPath,
        at: At,
    },
    Piece {
        path: PrimPath,
        at: At,
        t: f64,
    },
    /// Its fill; or something without anchors.
    Whole(PrimPath),
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Doing {
    #[default]
    Nothing,
    Pressed {
        from: Point,
        hit: Hit,
        more: bool,
        /// With Alt: whole objects, and then the groups they are in.
        group: bool,
    },
    Moving {
        from: Point,
    },
    /// The piece itself is bent.
    Bending {
        from: Point,
        path: PrimPath,
        at: At,
        t: f64,
    },
    Turning {
        path: PrimPath,
        at: At,
        out: bool,
    },
    Framing {
        from: Point,
        more: bool,
    },
}

#[derive(Debug, Default)]
pub struct Direct {
    picked: Vec<Picked>,
    doing: Doing,
    /// The paths as they were before they were dragged: while something is shown the project has
    /// them where they go.
    before: Vec<(PrimPath, Lies)>,
    /// The commands that are shown.
    shown: Vec<Json>,
    /// The revision and the selection that `picked` is of.
    seen: Option<(u64, Vec<PrimPath>)>,
    /// The paths that were asked for at a revision.
    known: RefCell<Known>,
}

type Known = (u64, HashMap<PrimPath, Option<Arc<Lies>>>);

/// A path as it lies in the drawing.
#[derive(Clone, Debug)]
struct Lies {
    outline: Outline,
    to: Affine,
}

impl Lies {
    fn of(stage: &Stage, path: &PrimPath) -> Option<Self> {
        let view = stage.prim(path)?;
        let is = view.is_a(&PrimType::ART_PATH);
        Some(Lies {
            outline: is.then(|| shape::outline(&view)).flatten()?,
            to: place::in_drawing(stage, path),
        })
    }

    fn anchor(&self, (c, a): At) -> Option<&Anchor> {
        self.outline.contours.get(c)?.anchors.get(a)
    }

    fn all(&self) -> impl Iterator<Item = (At, &Anchor)> {
        let contours = self.outline.contours.iter().enumerate();
        contours.flat_map(|(c, contour)| {
            let anchors = contour.anchors.iter().enumerate();
            anchors.map(move |(a, anchor)| ((c, a), anchor))
        })
    }

    /// Where the piece that begins at `at` ends.
    fn end(&self, (c, a): At) -> Option<At> {
        let contour = self.outline.contours.get(c)?;
        match a + 1 < contour.anchors.len() {
            true => Some((c, a + 1)),
            false => contour.closed.then_some((c, 0)),
        }
    }

    /// The piece that begins there, in the drawing; and whether it is straight.
    fn piece(&self, at: At) -> Option<(CubicBez, bool)> {
        let (a, b) = (self.anchor(at)?, self.anchor(self.end(at)?)?);
        let point = |p: [f64; 2], by: [f64; 2]| self.to * Point::new(p[0] + by[0], p[1] + by[1]);
        let straight = a.out == [0.0; 2] && b.into == [0.0; 2];
        let (p0, p3) = (point(a.at, [0.0; 2]), point(b.at, [0.0; 2]));
        let ends = CubicBez::new(p0, point(a.at, a.out), point(b.at, b.into), p3);
        Some(match straight {
            // (Evenly along it.)
            true => (
                CubicBez::new(p0, p0.lerp(p3, 1.0 / 3.0), p0.lerp(p3, 2.0 / 3.0), p3),
                true,
            ),
            false => (ends, false),
        })
    }

    fn place(&self, anchor: &Anchor) -> Point {
        self.to * Point::new(anchor.at[0], anchor.at[1])
    }

    fn handle(&self, anchor: &Anchor, out: bool) -> Option<Point> {
        let by = if out { anchor.out } else { anchor.into };
        let there = by != [0.0; 2];
        there.then(|| self.to * Point::new(anchor.at[0] + by[0], anchor.at[1] + by[1]))
    }

    /// A way in the drawing as one of the path's own.
    fn own(&self, by: Vec2) -> [f64; 2] {
        let [a, b, c, d, ..] = self.to.inverse().as_coeffs();
        [a * by.x + c * by.y, b * by.x + d * by.y]
    }
}

impl Hit {
    fn path(&self) -> Option<&PrimPath> {
        match self {
            Hit::Handle { path, .. } | Hit::Anchor { path, .. } | Hit::Piece { path, .. } => {
                Some(path)
            }
            Hit::Whole(path) => Some(path),
            Hit::Nothing => None,
        }
    }
}

impl Picked {
    fn whole(stage: &Stage, path: &PrimPath) -> Self {
        let lies = Lies::of(stage, path);
        Picked {
            path: path.clone(),
            anchors: lies
                .iter()
                .flat_map(|l| l.all().map(|(at, _)| at))
                .collect(),
            pieces: BTreeSet::new(),
        }
    }

    /// The anchors that go with it: both ends of a piece.
    fn moves(&self, lies: &Lies) -> BTreeSet<At> {
        let ends = self.pieces.iter().filter_map(|at| lies.end(*at));
        let pieces = self.pieces.iter().copied().chain(ends);
        self.anchors.iter().copied().chain(pieces).collect()
    }

    fn is_empty(&self) -> bool {
        self.anchors.is_empty() && self.pieces.is_empty()
    }
}

impl Direct {
    pub fn is_busy(&self) -> bool {
        !matches!(self.doing, Doing::Nothing | Doing::Pressed { .. })
    }

    /// The path as it is now.
    fn now(&self, stage: &Stage, path: &PrimPath) -> Option<Arc<Lies>> {
        let mut known = self.known.borrow_mut();
        if known.0 != stage.revision() {
            *known = (stage.revision(), HashMap::new());
        }
        if let Some(lies) = known.1.get(path) {
            return lies.clone();
        }
        let lies = Lies::of(stage, path).map(Arc::new);
        known.1.insert(path.clone(), lies.clone());
        lies
    }

    /// What is selected elsewhere (in the Layers panel, by a command) is here, too.
    fn follow(&mut self, stage: &Stage, state: &mut DrawState) {
        let selection = state.selection(stage);
        let seen = Some((stage.revision(), selection));
        if self.seen == seen {
            return;
        }
        let selection = seen.as_ref().map_or(&[][..], |(_, s)| s);
        // (Of a group what is in it.)
        let paths: Vec<PrimPath> = selection.iter().flat_map(|s| leaves(stage, s)).collect();
        let mut old: HashMap<PrimPath, Picked> = std::mem::take(&mut self.picked)
            .into_iter()
            .map(|p| (p.path.clone(), p))
            .collect();
        for path in paths {
            let picked = match old.remove(&path) {
                Some(mut picked) => {
                    let lies = self.now(stage, &path);
                    let there = |at: &At| lies.as_ref().is_some_and(|l| l.anchor(*at).is_some());
                    picked.anchors.retain(there);
                    picked.pieces.retain(there);
                    picked
                }
                None => Picked::whole(stage, &path),
            };
            self.picked.push(picked);
        }
        self.seen = seen;
    }

    fn select(&mut self, state: &mut DrawState, picked: Vec<Picked>) {
        self.picked = picked;
        state.select(self.picked.iter().map(|p| p.path.clone()).collect());
    }

    fn hit(&self, stage: &Stage, units: &Units, at: Point, reach: f64) -> Hit {
        // Handles that are shown, then anchors and pieces of what is selected, then of all.
        for picked in &self.picked {
            let Some(lies) = self.now(stage, &picked.path) else {
                continue;
            };
            for (which, anchor) in lies.all().filter(|(which, _)| shows(picked, &lies, *which)) {
                for out in [true, false] {
                    let handle = lies.handle(anchor, out);
                    if handle.is_some_and(|h| h.distance(at) <= reach) {
                        let path = picked.path.clone();
                        return Hit::Handle {
                            path,
                            at: which,
                            out,
                        };
                    }
                }
            }
        }
        let leaf = pick::leaf(units, stage, at, reach);
        let selected = self.picked.iter().map(|p| p.path.clone());
        for path in selected.chain(leaf.clone()) {
            let Some(lies) = self.now(stage, &path) else {
                continue;
            };
            let far = |a: &Anchor| lies.place(a).distance(at);
            let near = lies.all().map(|(which, a)| (which, far(a)));
            let near = near.min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((at, _)) = near.filter(|(_, far)| *far <= reach) {
                return Hit::Anchor { path, at };
            }
            let pieces = lies.all().filter_map(|(which, _)| {
                let nearest = lies.piece(which)?.0.nearest(at, 0.01);
                Some((which, nearest.t, nearest.distance_sq))
            });
            let nearest = pieces.min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some((at, t, _)) = nearest.filter(|(.., sq)| *sq <= reach * reach) {
                return Hit::Piece { path, at, t };
            }
        }
        leaf.map_or(Hit::Nothing, Hit::Whole)
    }

    /// A click; with `more` (Shift) what is hit goes in, or out again.
    fn click(&mut self, stage: &Stage, state: &mut DrawState, hit: Hit, more: bool) {
        let one = |path: PrimPath, anchor: Option<At>, piece: Option<At>| Picked {
            path,
            anchors: anchor.into_iter().collect(),
            pieces: piece.into_iter().collect(),
        };
        let new = match hit {
            Hit::Handle { .. } => return,
            Hit::Anchor { path, at } => one(path, Some(at), None),
            Hit::Piece { path, at, .. } => one(path, None, Some(at)),
            Hit::Whole(path) => Picked::whole(stage, &path),
            Hit::Nothing if more => return,
            Hit::Nothing => return self.select(state, Vec::new()),
        };
        if !more {
            return self.select(state, vec![new]);
        }
        let mut all = std::mem::take(&mut self.picked);
        match all.iter_mut().find(|p| p.path == new.path) {
            None => all.push(new),
            Some(was) => {
                toggle(&mut was.anchors, &new.anchors);
                toggle(&mut was.pieces, &new.pieces);
            }
        }
        all.retain(|p| !p.is_empty() || Lies::of(stage, &p.path).is_none());
        self.select(state, all);
    }

    /// A click with Alt: the object, then the group it is in, and so on (AI-DIRECT-032 to 034).
    fn click_group(&mut self, stage: &Stage, state: &mut DrawState, hit: &PrimPath, more: bool) {
        self.picked.clear();
        self.seen = None;
        let mut now = state.selection(stage);
        let next = super::select::wider(stage, hit, &now);
        if !more {
            now.clear();
        }
        now.push(next);
        state.select(now);
    }

    /// Whether a click there changes nothing of what a drag from there moves.
    fn is_picked(&self, stage: &Stage, hit: &Hit) -> bool {
        let of = |path: &PrimPath| self.picked.iter().find(|p| p.path == *path);
        match hit {
            Hit::Anchor { path, at } => of(path).is_some_and(|p| p.anchors.contains(at)),
            Hit::Piece { path, at, .. } => of(path).is_some_and(|p| p.pieces.contains(at)),
            Hit::Whole(path) => of(path).is_some_and(|p| {
                let count = self.now(stage, path).map(|l| l.all().count());
                count.is_none_or(|n| p.anchors.len() == n)
            }),
            Hit::Handle { .. } => true,
            Hit::Nothing => false,
        }
    }

    fn lies(&self, stage: &Stage, path: &PrimPath) -> Option<Lies> {
        let before = self.before.iter().find(|(p, _)| p == path);
        before.map_or_else(|| Lies::of(stage, path), |(_, lies)| Some(lies.clone()))
    }

    /// The changes that move all that is selected by `by`.
    fn moved(&self, stage: &Stage, by: Vec2) -> Vec<Json> {
        let commands = self.picked.iter().filter_map(|picked| {
            let Some(lies) = self.lies(stage, &picked.path) else {
                // (A text, a picture.)
                let by = [by.x, by.y];
                return Some(json!({"objects": [picked.path], "move": by}));
            };
            let anchors = picked.moves(&lies);
            if anchors.len() == lies.all().count() {
                let by = [by.x, by.y];
                return Some(json!({"objects": [picked.path], "move": by}));
            }
            let by = lies.own(by);
            let changes = anchors.iter().filter_map(|at| {
                let was = lies.anchor(*at)?.at;
                let now = [was[0] + by[0], was[1] + by[1]];
                Some(json!({"do": "set", "contour": at.0, "anchor": at.1, "at": now}))
            });
            let changes: Vec<Json> = changes.collect();
            (!changes.is_empty()).then(|| json!({"path": picked.path, "changes": changes}))
        });
        commands.collect()
    }

    /// Shows `commands`, or runs them as one step.
    fn run(&mut self, cx: &mut PanelContext<'_>, commands: Vec<Json>, done: bool) {
        if !done && commands == self.shown {
            return;
        }
        if !self.shown.is_empty() {
            cx.invoke(REVERT_PREVIEW);
            self.shown.clear();
        }
        let group = (commands.len() > 1).then(UndoGroup::new);
        for command in &commands {
            let mut params = command.clone();
            match (done, group) {
                (false, _) => params[PREVIEW] = true.into(),
                (true, Some(group)) => params[UNDO_GROUP] = json!(group),
                (true, None) => {}
            }
            let id = match command.get("path").is_some() {
                true => "art.set_path",
                false => "art.transform",
            };
            cx.invoke_with(id, params);
        }
        if !done {
            self.shown = commands;
        }
    }

    /// One frame of the pointer over the canvas.
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        units: &Units,
        state: &mut DrawState,
    ) {
        if self.shown.is_empty() {
            self.follow(cx.stage, state);
        }
        let (pressed, down, at, keys) = ui.input(|i| {
            let p = &i.pointer;
            let at = p.interact_pos();
            (p.primary_pressed(), p.primary_down(), at, i.modifiers)
        });
        let Some(at) = at else { return };
        let to = screen.point_at(at);
        match self.doing.clone() {
            Doing::Nothing => {
                if pressed && response.contains_pointer() {
                    let hit = self.hit(cx.stage, units, to, REACH / screen.zoom);
                    self.doing = Doing::Pressed {
                        from: to,
                        hit,
                        more: keys.shift,
                        group: keys.alt,
                    };
                }
            }
            Doing::Pressed {
                from,
                hit,
                more,
                group,
            } => {
                if !down {
                    match hit.path().filter(|_| group) {
                        Some(path) => self.click_group(cx.stage, state, path, more),
                        None => self.click(cx.stage, state, hit, more),
                    }
                    self.doing = Doing::Nothing;
                } else if (screen.place_of(from) - at).length() > FAR {
                    self.begin(cx.stage, state, from, hit, more);
                }
            }
            Doing::Framing { from, more } if !down => {
                self.framed(cx.stage, units, state, Rect::from_points(from, to), more);
                self.doing = Doing::Nothing;
            }
            Doing::Framing { .. } => {}
            doing => {
                let commands = self.dragged(cx.stage, &doing, to, keys);
                self.run(cx, commands, !down);
                if !down {
                    self.doing = Doing::Nothing;
                    self.before.clear();
                }
            }
        }
    }

    /// The pointer goes away from where it was pressed.
    fn begin(&mut self, stage: &Stage, state: &mut DrawState, from: Point, hit: Hit, more: bool) {
        if hit == Hit::Nothing {
            self.doing = Doing::Framing { from, more };
            return;
        }
        if !self.is_picked(stage, &hit) {
            self.click(stage, state, hit.clone(), more);
        }
        let paths = self.picked.iter().map(|p| p.path.clone());
        let before = paths.filter_map(|p| Some((p.clone(), Lies::of(stage, &p)?)));
        self.before = before.collect();
        if let Hit::Handle { path, at, out } = hit {
            self.doing = Doing::Turning { path, at, out };
            return;
        }
        let curved = |path: &PrimPath, at: At| {
            let piece = Lies::of(stage, path).and_then(|l| l.piece(at));
            piece.is_some_and(|(_, straight)| !straight)
        };
        self.doing = match hit {
            Hit::Piece { path, at, t } if curved(&path, at) => Doing::Bending { from, path, at, t },
            _ => Doing::Moving { from },
        };
    }

    fn dragged(&self, stage: &Stage, doing: &Doing, to: Point, keys: Modifiers) -> Vec<Json> {
        let straight = |by: Vec2| if keys.shift { along(by, 45.0) } else { by };
        match doing {
            Doing::Moving { from } => self.moved(stage, straight(to - *from)),
            Doing::Bending { from, path, at, t } => {
                let bent = self
                    .lies(stage, path)
                    .and_then(|l| bent(&l, *at, *t, to - *from));
                let changes = bent.map(|changes| json!({"path": path, "changes": changes}));
                changes.into_iter().collect()
            }
            Doing::Turning { path, at, out } => {
                let turned = self.lies(stage, path).and_then(|l| {
                    let from = l.place(l.anchor(*at)?);
                    turned(&l, *at, *out, straight(to - from), keys.alt)
                });
                let changes = turned.map(|change| json!({"path": path, "changes": [change]}));
                changes.into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// All anchors in `frame`; with `more` those that were selected are not any more.
    fn framed(
        &mut self,
        stage: &Stage,
        units: &Units,
        state: &mut DrawState,
        frame: Rect,
        more: bool,
    ) {
        let mut new = Vec::new();
        for object in pick::within(units, stage, frame) {
            for path in leaves(stage, &object) {
                let Some(lies) = Lies::of(stage, &path) else {
                    new.push(Picked::whole(stage, &path));
                    continue;
                };
                let inside = lies.all().filter(|(_, a)| frame.contains(lies.place(a)));
                let anchors: BTreeSet<At> = inside.map(|(at, _)| at).collect();
                // (Where no anchor is in it the piece that goes through is.)
                let through = |at: &At| {
                    let piece = lies.piece(*at).map(|(piece, _)| piece);
                    piece.is_some_and(|p| crosses(&p, frame))
                };
                let pieces: BTreeSet<At> = match anchors.is_empty() {
                    true => lies.all().map(|(at, _)| at).filter(through).collect(),
                    false => BTreeSet::new(),
                };
                if !anchors.is_empty() || !pieces.is_empty() {
                    new.push(Picked {
                        path,
                        anchors,
                        pieces,
                    });
                }
            }
        }
        if !more {
            return self.select(state, new);
        }
        let mut all = std::mem::take(&mut self.picked);
        for one in new {
            match all.iter_mut().find(|p| p.path == one.path) {
                None => all.push(one),
                Some(was) => {
                    toggle(&mut was.anchors, &one.anchors);
                    toggle(&mut was.pieces, &one.pieces);
                }
            }
        }
        all.retain(|p| !p.is_empty() || Lies::of(stage, &p.path).is_none());
        self.select(state, all);
    }

    /// The anchors that are selected, where they are, from the left and the top; and how many
    /// pieces.
    #[cfg(test)]
    pub fn all(&self, stage: &Stage) -> (Vec<[f64; 2]>, usize) {
        let mut out = Vec::new();
        let mut pieces = 0;
        for picked in &self.picked {
            let lies = Lies::of(stage, &picked.path).unwrap();
            let at = |at: &At| lies.place(lies.anchor(*at).unwrap());
            out.extend(picked.anchors.iter().map(at).map(|p| [p.x, p.y]));
            pieces += picked.pieces.len();
        }
        out.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        (out, pieces)
    }

    /// The anchors that are selected, if they are not all of their paths: Delete is about these.
    pub fn some(&self, stage: &Stage) -> Vec<(PrimPath, usize, usize)> {
        let partly = |p: &Picked| {
            let count = self.now(stage, &p.path).map(|l| l.all().count());
            p.pieces.is_empty() && count.is_some_and(|n| p.anchors.len() < n)
        };
        if !self.picked.iter().all(partly) {
            return Vec::new();
        }
        let of = |p: &Picked| {
            p.anchors
                .iter()
                .map(|(c, a)| (p.path.clone(), *c, *a))
                .collect::<Vec<_>>()
        };
        self.picked.iter().flat_map(of).collect()
    }

    /// The arrow keys: what is selected goes by `by`.
    pub fn nudge(&mut self, cx: &mut PanelContext<'_>, by: [f64; 2]) {
        let commands = self.moved(cx.stage, Vec2::new(by[0], by[1]));
        self.run(cx, commands, true);
    }

    /// The Delete key: the anchors and pieces that are selected. `false`: whole objects are, that
    /// is what the menu does.
    pub fn delete(&mut self, cx: &mut PanelContext<'_>) -> bool {
        let mut commands = Vec::new();
        for picked in &self.picked {
            let Some(lies) = Lies::of(cx.stage, &picked.path) else {
                return false;
            };
            if picked.anchors.len() == lies.all().count() || !picked.pieces.is_empty() {
                return false;
            }
            let gone = picked.anchors.iter();
            let gone = gone.map(|at| json!({"do": "delete", "contour": at.0, "anchor": at.1}));
            let changes: Vec<Json> = gone.collect();
            commands.push(json!({"path": picked.path, "changes": changes}));
        }
        if commands.is_empty() {
            return false;
        }
        self.run(cx, commands, true);
        self.picked.iter_mut().for_each(|p| p.anchors.clear());
        true
    }

    /// Outlines, anchors and handles of what is selected, and the frame that is drawn.
    pub fn paint(&self, p: &egui::Painter, stage: &Stage, screen: Screen, pointer: Option<Pos2>) {
        let color = Color32::from_rgb(79, 128, 255);
        let line = Stroke::new(1.0, color);
        for picked in self.picked.iter().take(MOST) {
            let Some(lies) = self.now(stage, &picked.path) else {
                continue;
            };
            super::select::draw_outline(
                p,
                &(lies.to * place::bez_path(&lies.outline)),
                screen,
                line,
            );
            for (at, anchor) in lies.all() {
                let middle = screen.place_of(lies.place(anchor));
                if shows(picked, &lies, at) {
                    for handle in [true, false].map(|out| lies.handle(anchor, out)) {
                        let Some(handle) = handle.map(|h| screen.place_of(h)) else {
                            continue;
                        };
                        p.line_segment([middle, handle], line);
                        p.circle_filled(handle, HANDLE, color);
                    }
                }
                let square = egui::Rect::from_center_size(middle, vec2(ANCHOR, ANCHOR));
                let fill = match picked.anchors.contains(&at) {
                    true => color,
                    false => Color32::WHITE,
                };
                p.rect(square, 0.0, fill, line, StrokeKind::Middle);
            }
        }
        if let (Doing::Framing { from, .. }, Some(to)) = (&self.doing, pointer) {
            let frame = egui::Rect::from_two_pos(screen.place_of(*from), to);
            let dim = Stroke::new(1.0, Color32::from_gray(0x60));
            p.rect_stroke(frame, 0.0, dim, StrokeKind::Middle);
        }
    }
}

/// Handles are seen at selected anchors, at the ends of selected pieces, and at those beside them.
fn shows(picked: &Picked, lies: &Lies, at: At) -> bool {
    if picked.anchors.contains(&at) || picked.moves(lies).contains(&at) {
        return true;
    }
    let after = lies.end(at);
    let before = lies.all().find(|(b, _)| lies.end(*b) == Some(at));
    let beside = after.into_iter().chain(before.map(|(b, _)| b));
    beside.into_iter().any(|b| picked.anchors.contains(&b))
}

fn toggle(was: &mut BTreeSet<At>, new: &BTreeSet<At>) {
    for at in new {
        if !was.remove(at) {
            was.insert(*at);
        }
    }
}

/// The paths, texts and pictures in `art`, or it itself.
fn leaves(stage: &Stage, art: &PrimPath) -> Vec<PrimPath> {
    let group = stage.prim(art).is_some_and(|v| {
        let plain = v.value("live:kind").is_none();
        plain && (v.is_a(&PrimType::ART_GROUP) || v.is_a(&PrimType::ART_LAYER))
    });
    match group {
        true => {
            let inside = query::artwork(stage, art);
            inside.iter().flat_map(|a| leaves(stage, a)).collect()
        }
        false => vec![art.clone()],
    }
}

fn crosses(piece: &CubicBez, frame: Rect) -> bool {
    (0..=32).any(|i| frame.contains(piece.eval(f64::from(i) / 32.0)))
}

/// The piece at `at` pulled by `by` where `t` is: only its handles change.
fn bent(lies: &Lies, at: At, t: f64, by: Vec2) -> Option<Vec<Json>> {
    let end = lies.end(at)?;
    let (a, b) = (lies.anchor(at)?, lies.anchor(end)?);
    let t = t.clamp(0.1, 0.9);
    // Both handles as far, so that the piece goes through the pointer there.
    let by = lies.own(by * (1.0 / (3.0 * t * (1.0 - t))));
    let out = [a.out[0] + by[0], a.out[1] + by[1]];
    let into = [b.into[0] + by[0], b.into[1] + by[1]];
    Some(vec![
        json!({"do": "set", "contour": at.0, "anchor": at.1, "out": out, "smooth": false}),
        json!({"do": "set", "contour": end.0, "anchor": end.1, "in": into, "smooth": false}),
    ])
}

/// A handle that goes to `to` from its anchor. The other one of a smooth anchor stays in line, as
/// long as it was; with Alt it stays where it is.
fn turned(lies: &Lies, at: At, out: bool, to: Vec2, alone: bool) -> Option<Json> {
    let anchor = lies.anchor(at)?;
    let own = lies.own(to);
    let mut change = json!({"do": "set", "contour": at.0, "anchor": at.1});
    let (this, other) = if out { ("out", "in") } else { ("in", "out") };
    change[this] = json!(own);
    let was = if out { anchor.into } else { anchor.out };
    let (long, new) = (was[0].hypot(was[1]), own[0].hypot(own[1]));
    if alone {
        change["smooth"] = false.into();
    } else if anchor.smooth && long > 0.0 && new > 0.0 {
        change[other] = json!(own.map(|v| -v / new * long));
    }
    Some(change)
}
