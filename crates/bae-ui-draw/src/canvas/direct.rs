//! The direct selection tool: anchors, their handles and the pieces between them. As measured
//! (docs/reference/ai/interaction/direct-selection.md, its lines are AI-DIRECT-…).
// Covers in part: `ai:tool/Adobe Direct Select Tool`: no copy of a piece with Alt, nothing snaps
// Covers: `ai:tool/Adobe Direct Object Select Tool`

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use bae_draw::commands::{DeletePoints, PointsOf, new_name};
use bae_draw::units::{Carried, Units};
use bae_draw::{pick, place, query, shape};
use bae_model::outline::{Anchor, Outline};
use bae_model::{PREVIEW, PrimPath, PrimType, Stage, UNDO_GROUP, UndoGroup};
use bae_ui::PanelContext;
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{
    Affine, BezPath, CubicBez, ParamCurve as _, ParamCurveNearest as _, Point, Rect, Shape as _,
    Vec2,
};
use egui::{Color32, Modifiers, Pos2, Stroke, StrokeKind, Ui, vec2};
use serde_json::{Value as Json, json};

use super::guides::{Guides, told};
use super::select::{along, carries, seen};
use crate::state::DrawState;

/// What the tool does to anchors: the pen's three beside it use what is selected as this one does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Select,
    // Covers in part: `ai:tool/Adobe Add Anchor Point Tool`: not compared with Illustrator in a window yet
    Add,
    // Covers in part: `ai:tool/Adobe Delete Anchor Point Tool`: not compared with Illustrator in a window yet
    Delete,
    /// A click makes a corner, a drag pulls handles out, a handle goes alone.
    // Covers in part: `ai:tool/Adobe Anchor Point Tool`: not compared with Illustrator in a window yet
    Convert,
    // Covers in part: `ai:tool/Adobe Scissors Tool`: not compared with Illustrator in a window yet, which of the two parts is above is not known
    Cut,
    /// What is drawn around is selected.
    Lasso,
}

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
    /// All anchors it has; none: it is a text or a picture.
    count: usize,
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
        /// Where all of it is before, and the anchor of it that was taken hold of.
        area: Option<Rect>,
        grabbed: Option<Point>,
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
    /// Both handles come out of an anchor.
    Pulling {
        path: PrimPath,
        at: At,
    },
    Framing {
        from: Point,
        more: bool,
    },
    /// Around what is to be selected.
    Circling(Vec<Point>),
}

/// What becomes of what is selected.
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    Only,
    /// What was is no longer, what was not is.
    Turned,
    Added,
    Taken,
}

#[derive(Debug, Default)]
pub struct Direct {
    picked: Vec<Picked>,
    pub mode: Mode,
    doing: Doing,
    guides: Guides,
    /// What is dragged, as it was before: while something is shown the project has it where it
    /// goes.
    goes: Goes,
    /// The one path that is bent, or whose handle is turned.
    before: Option<Lies>,
    /// The commands that are shown.
    shown: Vec<Json>,
    /// The revision and the selection that `picked` is of.
    seen: Option<(u64, Vec<PrimPath>)>,
    /// The paths that were asked for at a revision.
    known: RefCell<Known>,
}

type Known = (u64, HashMap<PrimPath, Option<Arc<Lies>>>);

/// What goes with the pointer.
#[derive(Debug, Default)]
struct Goes {
    /// All of these.
    whole: Vec<PrimPath>,
    /// Some anchors of these.
    parts: Vec<(PrimPath, Lies, BTreeSet<At>)>,
    /// `whole`, where only the canvas shows where it goes ([`Carried`]).
    carries: Option<Arc<HashSet<PrimPath>>>,
}

impl Goes {
    fn paths(&self) -> Vec<PrimPath> {
        let parts = self.parts.iter().map(|(path, ..)| path);
        self.whole.iter().chain(parts).cloned().collect()
    }

    /// The box around all that goes, and the anchor at `at`, of `hit`.
    fn lies(
        &self,
        stage: &Stage,
        state: &mut DrawState,
        hit: Option<PrimPath>,
        at: Point,
        near: f64,
    ) -> (Option<Rect>, Option<Point>) {
        let mut anchors: Vec<Point> = Vec::new();
        let mut areas: Vec<Rect> = Vec::new();
        // (Of very many the box is known: to begin is to take no longer than a frame.)
        if self.whole.len() > MOST
            && let Some(frame) = state.frame(stage)
        {
            areas.push(frame.to.transform_rect_bbox(frame.area));
        } else {
            for path in &self.whole {
                let to = place::in_drawing(stage, path);
                areas.extend(place::bounds_with(stage, path, to));
            }
        }
        let hit = hit.filter(|hit| self.whole.contains(hit));
        if let Some(lies) = hit.and_then(|hit| Lies::of(stage, &hit)) {
            anchors.extend(lies.all().map(|(_, a)| lies.place(a)));
        }
        for (_, lies, some) in &self.parts {
            let points = some
                .iter()
                .filter_map(|i| Some(lies.place(lies.anchor(*i)?)));
            for point in points {
                areas.push(Rect::from_points(point, point));
                anchors.push(point);
            }
        }
        let far = |p: &Point| (*p - at).hypot();
        let grabbed = anchors.into_iter().filter(|p| far(p) <= near);
        let grabbed = grabbed.min_by(|a, b| far(a).total_cmp(&far(b)));
        (areas.into_iter().reduce(|a, b| a.union(b)), grabbed)
    }

    /// The commands that move it by `by`; `down`: those the project shows.
    fn by(&self, by: Vec2, down: bool) -> Vec<Json> {
        let mut commands = Vec::new();
        if !self.whole.is_empty() && !(down && self.carries.is_some()) {
            commands.push(json!({"objects": self.whole, "move": [by.x, by.y]}));
        }
        commands.extend(self.parts.iter().filter_map(|(path, lies, anchors)| {
            let by = lies.own(by);
            let changes = anchors.iter().filter_map(|at| {
                let was = lies.anchor(*at)?.at;
                let now = [was[0] + by[0], was[1] + by[1]];
                Some(json!({"do": "set", "contour": at.0, "anchor": at.1, "at": now}))
            });
            let changes: Vec<Json> = changes.collect();
            (!changes.is_empty()).then(|| json!({"path": path, "changes": changes}))
        }));
        commands
    }
}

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

    /// Where the piece begins that ends at `at`.
    fn start(&self, (c, a): At) -> Option<At> {
        let contour = self.outline.contours.get(c)?;
        match a.checked_sub(1) {
            Some(before) => Some((c, before)),
            None => contour.closed.then_some((c, contour.anchors.len() - 1)),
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
        let all = lies.iter().flat_map(|l| l.all().map(|(at, _)| at));
        let anchors: BTreeSet<At> = all.collect();
        Picked {
            path: path.clone(),
            count: anchors.len(),
            anchors,
            pieces: BTreeSet::new(),
        }
    }

    /// Whether it is all of the object.
    fn is_whole(&self) -> bool {
        self.anchors.len() == self.count
    }

    /// The anchors whose handles are seen: selected ones, those at the ends of selected pieces, and
    /// those beside them.
    fn shows(&self, lies: &Lies) -> BTreeSet<At> {
        let mut out = self.moves(lies);
        let beside = |at: &At| lies.start(*at).into_iter().chain(lies.end(*at));
        out.extend(self.anchors.iter().flat_map(beside));
        out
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
                    picked.count = lies.as_ref().map_or(0, |l| l.all().count());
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
            for which in picked.shows(&lies) {
                let Some(anchor) = lies.anchor(which) else {
                    continue;
                };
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
            count: self.now(stage, &path).map_or(0, |l| l.all().count()),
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
    fn is_picked(&self, hit: &Hit) -> bool {
        let of = |path: &PrimPath| self.picked.iter().find(|p| p.path == *path);
        match hit {
            Hit::Anchor { path, at } => of(path).is_some_and(|p| p.anchors.contains(at)),
            Hit::Piece { path, at, .. } => of(path).is_some_and(|p| p.pieces.contains(at)),
            Hit::Whole(path) => of(path).is_some_and(Picked::is_whole),
            Hit::Handle { .. } => true,
            Hit::Nothing => false,
        }
    }

    /// What goes when what is selected is moved.
    fn goes(&self, stage: &Stage) -> Goes {
        let mut out = Goes::default();
        for picked in &self.picked {
            let lies = self.now(stage, &picked.path);
            let some = lies
                .map(|lies| (picked.moves(&lies), lies))
                .filter(|(anchors, _)| anchors.len() < picked.count);
            match some {
                Some((anchors, lies)) => {
                    let part = (picked.path.clone(), (*lies).clone(), anchors);
                    out.parts.push(part);
                }
                // (A text and a picture, too.)
                None => out.whole.push(picked.path.clone()),
            }
        }
        out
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
        let (pressed, down, at, keys, escape) = ui.input(|i| {
            let p = &i.pointer;
            let escape = i.key_pressed(egui::Key::Escape);
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                i.modifiers,
                escape,
            )
        });
        // (What is moved is not given up with it: AI-DIRECT-024.)
        if escape && matches!(self.doing, Doing::Pressed { .. } | Doing::Framing { .. }) {
            return self.stop(cx, state);
        }
        let Some(at) = at else { return };
        let to = screen.point_at(at);
        if self.mode == Mode::Lasso {
            return self.circle(ui, cx.stage, response, screen, units, state);
        }
        match self.doing.clone() {
            Doing::Circling(_) => self.doing = Doing::Nothing,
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
                if !down && self.mode != Mode::Select {
                    self.act(cx, state, &hit);
                    self.doing = Doing::Nothing;
                } else if !down {
                    match hit.path().filter(|_| group) {
                        Some(path) => self.click_group(cx.stage, state, path, more),
                        None => self.click(cx.stage, state, hit, more),
                    }
                    self.doing = Doing::Nothing;
                } else if (screen.place_of(from) - at).length() > FAR && self.can_drag(&hit) {
                    let area = (seen(response.rect, screen), REACH / screen.zoom);
                    self.begin(cx.stage, units, state, from, hit, more, area);
                }
            }
            Doing::Framing { from, more } if !down => {
                self.framed(cx.stage, units, state, Rect::from_points(from, to), more);
                self.doing = Doing::Nothing;
            }
            Doing::Framing { .. } => {}
            doing => {
                let by = match &doing {
                    Doing::Moving {
                        from,
                        area,
                        grabbed,
                    } => {
                        let mut by = moved(*from, to, keys);
                        let free = match keys.shift {
                            true => [by.y.abs() < 1e-9, by.x.abs() < 1e-9],
                            false => [true; 2],
                        };
                        if let Some(area) = area {
                            let grabbed = grabbed.map(|at| at + by);
                            by += self.guides.hold(*area + by, grabbed, screen, free, keys);
                        }
                        let units = state.units(cx.stage);
                        (self.guides).tell(told(&[("dX", by.x), ("dY", by.y)], &units));
                        by
                    }
                    _ => Vec2::ZERO,
                };
                let mut keys = keys;
                keys.alt |= self.mode == Mode::Convert;
                let commands = self.dragged(&doing, by, to, keys, down);
                self.run(cx, commands, !down);
                if let (Doing::Moving { .. }, Some(objects)) = (&doing, &self.goes.carries) {
                    let new = Some(Carried {
                        objects: objects.clone(),
                        by: Affine::translate(by),
                        copies: false,
                    });
                    if state.carried != new {
                        state.carried = new;
                        ui.ctx().request_repaint();
                    }
                }
                if !down {
                    self.ends(state);
                }
            }
        }
    }

    fn ends(&mut self, state: &mut DrawState) {
        self.doing = Doing::Nothing;
        self.before = None;
        self.guides.end();
        if std::mem::take(&mut self.goes).carries.is_some() {
            state.carried = None;
        }
    }

    /// Nothing comes of what is being done.
    pub fn stop(&mut self, cx: &mut PanelContext<'_>, state: &mut DrawState) {
        self.ends(state);
        if !self.shown.is_empty() {
            self.shown.clear();
            cx.invoke(REVERT_PREVIEW);
        }
    }

    /// The pointer goes away from where it was pressed. Then: what is seen, and how near an anchor
    /// is hit.
    #[allow(clippy::too_many_arguments)]
    fn begin(
        &mut self,
        stage: &Stage,
        units: &Units,
        state: &mut DrawState,
        from: Point,
        hit: Hit,
        more: bool,
        (area, near): (Rect, f64),
    ) {
        if hit == Hit::Nothing {
            self.doing = Doing::Framing { from, more };
            return;
        }
        if !self.is_picked(&hit) {
            self.click(stage, state, hit.clone(), more);
        }
        self.before = hit.path().and_then(|path| Lies::of(stage, path));
        let curved = |at: At| {
            let piece = self.before.as_ref().and_then(|l| l.piece(at));
            piece.is_some_and(|(_, straight)| !straight)
        };
        let held = hit.path().cloned();
        self.doing = match hit {
            Hit::Handle { path, at, out } => Doing::Turning { path, at, out },
            Hit::Anchor { path, at } if self.mode == Mode::Convert => Doing::Pulling { path, at },
            Hit::Piece { path, at, t } if curved(at) => Doing::Bending { from, path, at, t },
            _ => {
                self.goes = self.goes(stage);
                self.goes.carries = carries(units, &self.goes.whole);
                (self.guides).begin(stage, state, units, area, &self.goes.paths());
                let (area, grabbed) = self.goes.lies(stage, state, held, from, near);
                Doing::Moving {
                    from,
                    area,
                    grabbed,
                }
            }
        };
    }

    fn dragged(
        &self,
        doing: &Doing,
        by: Vec2,
        to: Point,
        keys: Modifiers,
        down: bool,
    ) -> Vec<Json> {
        let straight = |by: Vec2| if keys.shift { along(by, 45.0) } else { by };
        match doing {
            Doing::Moving { .. } => self.goes.by(by, down),
            Doing::Bending { from, path, at, t } => {
                let before = self.before.as_ref();
                let bent = before.and_then(|l| bent(l, *at, *t, to - *from));
                let changes = bent.map(|changes| json!({"path": path, "changes": changes}));
                changes.into_iter().collect()
            }
            Doing::Turning { path, at, out } => {
                let turned = self.before.as_ref().and_then(|l| {
                    let from = l.place(l.anchor(*at)?);
                    turned(l, *at, *out, straight(to - from), keys.alt)
                });
                let changes = turned.map(|change| json!({"path": path, "changes": [change]}));
                changes.into_iter().collect()
            }
            Doing::Pulling { path, at } => {
                let pulled = self.before.as_ref().and_then(|l| {
                    let own = l.own(straight(to - l.place(l.anchor(*at)?)));
                    let into = own.map(|v| 0.0 - v);
                    Some(json!({"do": "set", "contour": at.0, "anchor": at.1,
                        "in": into, "out": own, "smooth": true}))
                });
                let changes = pulled.map(|change| json!({"path": path, "changes": [change]}));
                changes.into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// Whether a drag from there does something: with the scissors, for example, nothing does.
    fn can_drag(&self, hit: &Hit) -> bool {
        match self.mode {
            Mode::Select => true,
            Mode::Convert => matches!(
                hit,
                Hit::Handle { .. } | Hit::Anchor { .. } | Hit::Piece { .. }
            ),
            _ => false,
        }
    }

    /// What a click does there but selecting.
    fn act(&self, cx: &mut PanelContext<'_>, state: &mut DrawState, hit: &Hit) {
        let Some(path) = hit.path().cloned() else {
            return;
        };
        let lies = self.now(cx.stage, &path);
        let contour = |at: At| lies.as_ref()?.outline.contours.get(at.0);
        let set = |path: &PrimPath, changes: Vec<Json>| {
            ("art.set_path", json!({"path": path, "changes": changes}))
        };
        let does = match (self.mode, hit) {
            (Mode::Add, Hit::Piece { at, t, .. }) => contour(*at).and_then(|was| {
                let now = bae_draw::commands::split(was, at.1, *t)?;
                let next = (at.1 + 2) % now.anchors.len();
                let (before, new, after) =
                    (now.anchors[at.1], now.anchors[at.1 + 1], now.anchors[next]);
                let end = (at.1 + 1) % was.anchors.len();
                Some(set(
                    &path,
                    vec![
                        json!({"do": "set", "contour": at.0, "anchor": at.1, "out": before.out}),
                        json!({"do": "set", "contour": at.0, "anchor": end, "in": after.into}),
                        json!({"do": "insert", "contour": at.0, "anchor": at.1 + 1, "at": new.at,
                            "in": new.into, "out": new.out, "smooth": new.smooth}),
                    ],
                ))
            }),
            (Mode::Delete, Hit::Anchor { at, .. }) => {
                let count = lies.as_ref().map_or(0, |l| l.outline.anchors().count());
                match count {
                    0 | 1 => Some(("art.delete", json!({"objects": [path]}))),
                    _ => Some(set(
                        &path,
                        vec![json!({"do": "delete", "contour": at.0, "anchor": at.1})],
                    )),
                }
            }
            (Mode::Convert, Hit::Anchor { at, .. }) => Some(set(
                &path,
                vec![json!({"do": "set", "contour": at.0, "anchor": at.1,
                    "in": [0.0, 0.0], "out": [0.0, 0.0], "smooth": false})],
            )),
            (Mode::Cut, Hit::Anchor { at, .. } | Hit::Piece { at, .. }) => {
                let t = match hit {
                    Hit::Piece { t, .. } => Some(*t),
                    _ => None,
                };
                // (An end cannot be cut.)
                let is_end = t.is_none()
                    && contour(*at)
                        .is_some_and(|c| !c.closed && (at.1 == 0 || at.1 + 1 == c.anchors.len()));
                (!is_end).then(|| {
                    let name = new_name("path");
                    let names = [path.name().to_owned(), name.clone()];
                    state.select_after(cx.stage, names.to_vec());
                    let params = json!({"path": path, "contour": at.0, "anchor": at.1, "t": t, "prim": name});
                    ("art.cut_path", params)
                })
            }
            _ => None,
        };
        if let Some((command, params)) = does {
            // (It is what is worked on from now on.)
            if self.mode != Mode::Cut && !state.selection(cx.stage).contains(&path) {
                state.select(vec![path]);
            }
            cx.invoke_with(command, params);
        }
    }

    /// What the pen does over what is selected: on a piece it adds an anchor, on one it deletes it.
    /// (Not the end of an open path: that goes on.)
    pub fn pen(
        &mut self,
        stage: &Stage,
        units: &Units,
        state: &mut DrawState,
        at: Point,
        zoom: f64,
    ) -> Option<Mode> {
        self.follow(stage, state);
        let hit = self.hit(stage, units, at, REACH / zoom);
        let path = hit.path()?;
        if !self.picked.iter().any(|p| p.path == *path) {
            return None;
        }
        match &hit {
            Hit::Piece { .. } => Some(Mode::Add),
            Hit::Anchor { at, .. } => {
                let lies = self.now(stage, path)?;
                let contour = lies.outline.contours.get(at.0)?;
                let is_end = !contour.closed && (at.1 == 0 || at.1 + 1 == contour.anchors.len());
                (!is_end).then_some(Mode::Delete)
            }
            _ => None,
        }
    }

    /// One frame of the lasso: what is around it is selected once it is let go of, by the keys that
    /// are down then.
    fn circle(
        &mut self,
        ui: &Ui,
        stage: &Stage,
        response: &egui::Response,
        screen: Screen,
        units: &Units,
        state: &mut DrawState,
    ) {
        let (pressed, down, at, keys, way) = ui.input(|i| {
            let p = &i.pointer;
            // (All places it was at since the last frame, not only the last one.)
            let way = i.events.iter().filter_map(|e| match e {
                egui::Event::PointerMoved(at) => Some(*at),
                _ => None,
            });
            let way: Vec<Pos2> = way.collect();
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                i.modifiers,
                way,
            )
        });
        let Doing::Circling(line) = &mut self.doing else {
            self.doing = Doing::Nothing;
            if pressed && response.contains_pointer() {
                self.doing =
                    Doing::Circling(at.map(|at| screen.point_at(at)).into_iter().collect());
            }
            return;
        };
        for at in way.into_iter().chain(at).map(|at| screen.point_at(at)) {
            if line
                .last()
                .is_none_or(|last| last.distance(at) * screen.zoom > 0.5)
            {
                line.push(at);
            }
        }
        if down {
            return;
        }
        let line = std::mem::take(line);
        self.doing = Doing::Nothing;
        let how = match (keys.shift, keys.alt) {
            (_, true) => How::Taken,
            (true, _) => How::Added,
            _ => How::Only,
        };
        let mut around = BezPath::new();
        for (i, at) in line.iter().enumerate() {
            match i {
                0 => around.move_to(*at),
                _ => around.line_to(*at),
            }
        }
        around.close_path();
        let area = around.bounding_box();
        if area.area() == 0.0 {
            // (A click takes back what is selected.)
            if how == How::Only {
                self.select(state, Vec::new());
            }
            return;
        }
        self.enclosed(stage, units, state, area, &|at| around.contains(at), how);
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
        let how = if more { How::Turned } else { How::Only };
        self.enclosed(stage, units, state, frame, &|at| frame.contains(at), how);
    }

    /// The anchors that are `inside`, all of which is in `frame`.
    fn enclosed(
        &mut self,
        stage: &Stage,
        units: &Units,
        state: &mut DrawState,
        frame: Rect,
        inside: &dyn Fn(Point) -> bool,
        how: How,
    ) {
        let mut new = Vec::new();
        for object in pick::within(units, stage, frame) {
            for path in leaves(stage, &object) {
                let Some(lies) = Lies::of(stage, &path) else {
                    // (Of a frame enough is known: it touches it. A line has to be around it.)
                    let unit = units.list().iter().find(|u| u.path.is_prefix_of(&path));
                    let middle = unit.map(|u| u.bounds.center());
                    if self.mode != Mode::Lasso || middle.is_some_and(inside) {
                        new.push(Picked::whole(stage, &path));
                    }
                    continue;
                };
                let within = lies.all().filter(|(_, a)| inside(lies.place(a)));
                let anchors: BTreeSet<At> = within.map(|(at, _)| at).collect();
                // (Where no anchor is in it the piece that goes through is.)
                let through = |at: &At| {
                    let piece = lies.piece(*at).map(|(piece, _)| piece);
                    piece.is_some_and(|p| crosses(&p, inside))
                };
                let pieces: BTreeSet<At> = match anchors.is_empty() {
                    true => lies.all().map(|(at, _)| at).filter(through).collect(),
                    false => BTreeSet::new(),
                };
                if !anchors.is_empty() || !pieces.is_empty() {
                    new.push(Picked {
                        path,
                        count: lies.all().count(),
                        anchors,
                        pieces,
                    });
                }
            }
        }
        if how == How::Only {
            return self.select(state, new);
        }
        let mut all = std::mem::take(&mut self.picked);
        for one in new {
            match all.iter_mut().find(|p| p.path == one.path) {
                None if how == How::Taken => {}
                None => all.push(one),
                Some(was) => match how {
                    How::Added => {
                        was.anchors.extend(one.anchors);
                        was.pieces.extend(one.pieces);
                    }
                    How::Taken => {
                        was.anchors.retain(|at| !one.anchors.contains(at));
                        was.pieces.retain(|at| !one.pieces.contains(at));
                    }
                    _ => {
                        toggle(&mut was.anchors, &one.anchors);
                        toggle(&mut was.pieces, &one.pieces);
                    }
                },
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

    /// Whether of something only anchors or pieces are selected: Delete is about these.
    pub fn is_partly(&self) -> bool {
        self.picked.iter().any(|p| !p.is_whole())
    }

    /// The anchors that are selected of objects of which that is not all.
    pub fn anchors(&self) -> Vec<(PrimPath, usize, usize)> {
        let some = self.picked.iter().filter(|p| !p.is_whole());
        let all = some.flat_map(|p| p.anchors.iter().map(|(c, a)| (p.path.clone(), *c, *a)));
        all.collect()
    }

    /// The paths of which something is selected, with their anchors that are.
    pub fn selected(&self) -> impl Iterator<Item = (&PrimPath, &BTreeSet<At>)> {
        let some = self.picked.iter().filter(|p| !p.anchors.is_empty());
        some.map(|p| (&p.path, &p.anchors))
    }

    /// `path` gets another outline with `count` anchors: of these `anchors` are selected.
    pub fn take(&mut self, path: &PrimPath, anchors: BTreeSet<At>, count: usize) {
        if let Some(picked) = self.picked.iter_mut().find(|p| p.path == *path) {
            (picked.anchors, picked.count) = (anchors, count);
            picked.pieces.clear();
        }
    }

    /// The arrow keys: what is selected goes by `by`.
    pub fn nudge(&mut self, cx: &mut PanelContext<'_>, by: [f64; 2]) {
        let commands = self.goes(cx.stage).by(Vec2::new(by[0], by[1]), false);
        self.run(cx, commands, true);
    }

    /// The Delete key: of each object what is selected of it. What is left is selected, all of it,
    /// as in Illustrator.
    pub fn delete(&mut self, cx: &mut PanelContext<'_>, state: &mut DrawState) {
        let (mut points, mut objects) = (Vec::new(), Vec::new());
        let (mut names, mut left) = (Vec::new(), Vec::new());
        for picked in &self.picked {
            let lies = self.now(cx.stage, &picked.path);
            let Some(lies) = lies.filter(|_| !picked.is_whole()) else {
                objects.push(picked.path.clone());
                continue;
            };
            let all = |of: &BTreeSet<At>| of.iter().map(|at| [at.0, at.1]).collect();
            let of = PointsOf {
                path: picked.path.clone(),
                anchors: all(&picked.anchors),
                pieces: all(&picked.pieces),
            };
            let new = (0..DeletePoints::cut_off(&lies.outline, &of)).map(|_| new_name("path"));
            names.extend(new);
            left.push(picked.path.name().to_owned());
            points.push(json!({"path": of.path, "anchors": of.anchors, "pieces": of.pieces}));
        }
        if points.is_empty() {
            return;
        }
        left.extend(names.iter().cloned());
        state.select_after(cx.stage, left);
        let params = json!({"points": points, "objects": objects, "prims": names});
        cx.invoke_with("art.delete_points", params);
        self.picked.clear();
        self.seen = None;
    }

    /// Outlines, anchors and handles of what is selected, and the frame that is drawn.
    pub fn paint(
        &self,
        p: &egui::Painter,
        stage: &Stage,
        screen: Screen,
        state: &DrawState,
        pointer: Option<Pos2>,
    ) {
        self.guides.paint(p, screen, pointer);
        let color = Color32::from_rgb(79, 128, 255);
        let line = Stroke::new(1.0, color);
        for picked in self.picked.iter().take(MOST) {
            let Some(mut lies) = self.now(stage, &picked.path) else {
                continue;
            };
            let carried = state.carried.as_ref();
            if let Some(carried) = carried.filter(|c| c.objects.contains(&picked.path)) {
                let to = carried.by * lies.to;
                lies = Arc::new(Lies {
                    outline: lies.outline.clone(),
                    to,
                });
            }
            super::select::draw_outline(
                p,
                &(lies.to * place::bez_path(&lies.outline)),
                screen,
                line,
            );
            let shows = picked.shows(&lies);
            for (at, anchor) in lies.all() {
                let middle = screen.place_of(lies.place(anchor));
                if shows.contains(&at) {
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
        if let Doing::Circling(line) = &self.doing {
            let line = line.iter().map(|at| screen.place_of(*at)).collect();
            let dim = Stroke::new(1.0, Color32::from_gray(0x60));
            p.line(line, dim);
        }
    }
}

/// The way from `from` to `to`; with Shift the nearest one in steps of 45 degrees.
fn moved(from: Point, to: Point, keys: Modifiers) -> Vec2 {
    let by = to - from;
    if keys.shift { along(by, 45.0) } else { by }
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
        !query::is_only_shown(&v) && (v.is_a(&PrimType::ART_GROUP) || v.is_a(&PrimType::ART_LAYER))
    });
    match group {
        true => {
            let inside = query::artwork(stage, art);
            inside.iter().flat_map(|a| leaves(stage, a)).collect()
        }
        false => vec![art.clone()],
    }
}

fn crosses(piece: &CubicBez, inside: &dyn Fn(Point) -> bool) -> bool {
    (0..=32).any(|i| inside(piece.eval(f64::from(i) / 32.0)))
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
