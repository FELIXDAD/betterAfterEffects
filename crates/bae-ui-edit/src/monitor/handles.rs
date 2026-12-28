//! What is in the picture can be taken there: a clip that was double-clicked and the layers of a
//! graphic are moved, scaled and turned by their frame, text is typed where it is, and shapes are
//! drawn. Which pointer does what is Premiere's; how its frames look was not measured.

use std::rc::Rc;
use std::time::Instant;

use bae_anim::glam::DVec2;
use bae_anim::{AttrOverride, EvaluatedComp, EvaluatedLayer, Evaluator, LayerSource};
use bae_edit::Timeline;
use bae_model::{LayerKind, PrimPath, Stage, TextDocument, Time, Value};
use bae_motion::graphics::{USUAL, is_graphic};
use bae_ui::PanelContext;
use bae_ui_panels::arrange::Bounds;
use bae_ui_panels::guides;
use bae_ui_panels::typing::End;
use bae_ui_panels::values::Scrub;
use egui::{
    Color32, CursorIcon, Key, PointerButton, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, vec2,
};
use serde_json::{Value as Json, json};

use super::masks::Masks;
use super::show;
use super::writing::Writing;
use crate::session::{EditSession, Tool};

const POSITION: &str = "transform:position";
const SCALE: &str = "transform:scale";
const ROTATION: &str = "transform:rotation";

/// The frame around what is selected, and its handles.
pub(super) const LINE: Color32 = Color32::from_rgb(0x4f, 0x9d, 0xff);
const HANDLE: f32 = 3.5;
/// How near a handle the pointer takes it, and how far from a corner it still turns.
const NEAR: f32 = 7.0;
const AROUND: f32 = 26.0;
/// How near a line something sticks to it, and that line then.
const STICKS: f32 = 6.0;
const STUCK: Color32 = Color32::from_rgb(0xff, 0x4d, 0x6a);

/// From one space to another, without a third dimension: x to a x + c y + e, y to b x + d y + f.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Lie(pub [f64; 6]);

impl Lie {
    pub const SAME: Lie = Lie([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn of(m: [f64; 16]) -> Self {
        Lie([m[0], m[1], m[4], m[5], m[12], m[13]])
    }

    pub fn at(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }

    /// First this, then `outer`.
    fn then(&self, outer: &Lie) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let turned = |x: f64, y: f64| {
            let [p, q, r, s, ..] = outer.0;
            [p * x + r * y, q * x + s * y]
        };
        let ([a, b], [c, d], [e, f]) = (turned(a, b), turned(c, d), outer.at([e, f]));
        Lie([a, b, c, d, e, f])
    }

    /// The other way round. `None`: all of it is on one line.
    pub fn back(&self) -> Option<Self> {
        let [a, b, c, d, e, f] = self.0;
        let area = a * d - b * c;
        if area.abs() < 1e-9 {
            return None;
        }
        let (a, b, c, d) = (d / area, -b / area, -c / area, a / area);
        Some(Lie([a, b, c, d, -(a * e + c * f), -(b * e + d * f)]))
    }
}

/// A clip, or a layer of a graphic, as it is in the picture.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Thing {
    clip: PrimPath,
    /// Of a graphic.
    layer: Option<PrimPath>,
    /// What it says.
    text: Option<TextDocument>,
    /// Its left and upper edge, its width and its height in its own space, and where that is in
    /// the sequence's frame.
    rect: [f64; 4],
    lie: Lie,
    /// Where the space is that its position is in.
    outer: Lie,
    position: [f64; 3],
    anchor: [f64; 2],
    scale: [f64; 3],
    rotation: f64,
    /// Both sides are scaled together.
    uniform: bool,
    /// The time its values are of.
    time: Time,
}

/// What of it the pointer has.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    All,
    /// From the upper left one on clockwise.
    Corner(usize),
    /// From the upper one on clockwise.
    Side(usize),
    /// Outside of a corner.
    Turn,
}

impl Thing {
    fn new(own: (&PrimPath, Option<&PrimPath>), layer: &EvaluatedLayer, rect: [f64; 4]) -> Self {
        let t = &layer.transform;
        let anchor = t.anchor_point.to_array();
        Thing {
            clip: own.0.clone(),
            layer: own.1.cloned(),
            text: layer.text.as_deref().cloned(),
            rect,
            lie: Lie::of(layer.world_matrix.to_cols_array()),
            outer: Lie::SAME,
            position: t.position.to_array(),
            anchor: [anchor[0], anchor[1]],
            scale: t.scale.to_array(),
            rotation: t.rotation.z,
            uniform: true,
            time: layer.layer_time,
        }
    }

    /// The prim whose values these are.
    fn prim(&self) -> &PrimPath {
        self.layer.as_ref().unwrap_or(&self.clip)
    }

    /// The clip, where its picture is in the frame, and the time its values are of. `None`: it is
    /// a layer of a graphic.
    pub(super) fn picture(&self) -> Option<(PrimPath, Lie, Time)> {
        let own = self.layer.is_none();
        own.then(|| (self.clip.clone(), self.lie, self.time))
    }

    pub fn is_selected(&self, session: &EditSession) -> bool {
        session.selected.contains(&self.clip)
    }

    /// How far it reaches in the frame.
    pub fn bounds(&self) -> Bounds {
        let corners = self.corners().map(DVec2::from_array);
        Bounds {
            min: corners.into_iter().fold(corners[0], DVec2::min),
            max: corners.into_iter().fold(corners[0], DVec2::max),
        }
    }

    /// What it takes to have it so much further on in the frame.
    pub fn moved(&self, by: DVec2) -> Option<Change> {
        let (attr, value) = self.dragged(Part::All, [0.0; 2], by.to_array(), false)?;
        Some((self.prim().clone(), attr, self.time, value))
    }

    /// Its corners in the frame.
    fn corners(&self) -> [[f64; 2]; 4] {
        let [x, y, w, h] = self.rect;
        [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map(|p| self.lie.at(p))
    }

    fn has(&self, at: [f64; 2]) -> bool {
        let Some(own) = self.lie.back().map(|b| b.at(at)) else {
            return false;
        };
        let [x, y, w, h] = self.rect;
        own[0] >= x && own[0] <= x + w && own[1] >= y && own[1] <= y + h
    }

    /// The attribute that is another one when `part` was taken at `from` and is at `to`, both in
    /// the frame. `free`: with Shift, straight, in steps, or each side by itself.
    fn dragged(
        &self,
        part: Part,
        from: [f64; 2],
        to: [f64; 2],
        free: bool,
    ) -> Option<(&'static str, Value)> {
        let vector = |[x, y, z]: [f64; 3]| match self.layer {
            Some(_) => Value::Vec3([x, y, z]),
            None => Value::Vec2([x, y]),
        };
        let pivot = self.lie.at(self.anchor);
        let off = |p: [f64; 2]| [p[0] - pivot[0], p[1] - pivot[1]];
        let (a, b) = (off(from), off(to));
        match part {
            Part::All => {
                let back = self.outer.back()?;
                let (from, to) = (back.at(from), back.at(to));
                let mut by = [to[0] - from[0], to[1] - from[1]];
                if free {
                    // (Along the way that is longer.)
                    let i = usize::from(by[0].abs() > by[1].abs());
                    by[i] = 0.0;
                }
                let [x, y, z] = self.position;
                Some((POSITION, vector([x + by[0], y + by[1], z])))
            }
            Part::Turn => {
                let angle = |p: [f64; 2]| p[1].atan2(p[0]).to_degrees();
                // (The shorter way round.)
                let by = (angle(b) - angle(a) + 540.0).rem_euclid(360.0) - 180.0;
                let mut to = self.rotation + by;
                if free {
                    to = (to / 45.0).round() * 45.0;
                }
                Some((ROTATION, Value::Float(to)))
            }
            Part::Corner(_) | Part::Side(_) => {
                let back = self.lie.back()?;
                let own = |p: [f64; 2]| {
                    let p = back.at(p);
                    [p[0] - self.anchor[0], p[1] - self.anchor[1]]
                };
                let (was, is) = (own(from), own(to));
                let along = |i: usize| match was[i].abs() < 1e-6 {
                    true => 1.0,
                    false => is[i] / was[i],
                };
                let apart = !self.uniform != free;
                let by = match part {
                    Part::Side(side) => {
                        let i = usize::from(side % 2 == 0);
                        let mut by = [1.0; 2];
                        by[i] = along(i);
                        if apart { by } else { [by[i]; 2] }
                    }
                    _ if apart => [along(0), along(1)],
                    _ => {
                        let long = a[0] * a[0] + a[1] * a[1];
                        if long < 1.0 {
                            return None;
                        }
                        [(a[0] * b[0] + a[1] * b[1]) / long; 2]
                    }
                };
                let [x, y, z] = self.scale;
                Some((SCALE, vector([x * by[0], y * by[1], z])))
            }
        }
    }
}

/// What something that is moved sticks to: guides, the edges and the middle of the frame, and
/// those of everything else in the picture. Each a height, or, with `true`, across.
fn lines(stage: &Stage, t: &Timeline, all: &[Thing], grip: Option<&Grip>) -> Vec<(bool, f64)> {
    let Some(grip) = grip.filter(|g| g.part == Part::All) else {
        return Vec::new();
    };
    let guides = guides::guides_of(stage, &t.sequence.path);
    let mut out: Vec<_> = guides.iter().map(|g| (g.vertical, g.at)).collect();
    let [wide, high] = t.sequence.size.map(f64::from);
    let frame = Bounds {
        min: DVec2::ZERO,
        max: DVec2::new(wide, high),
    };
    let moves = |t: &&Thing| grip.things.iter().any(|g| g.prim() == t.prim());
    let others = all.iter().filter(|t| !moves(t)).map(Thing::bounds);
    for b in std::iter::once(frame).chain(others) {
        let middle = (b.min + b.max) / 2.0;
        for p in [b.min, middle, b.max] {
            out.extend([(true, p.x), (false, p.y)]);
        }
    }
    out
}

/// How much further something that was moved goes to lie on the nearest of `lines`, each way for
/// itself, where one is as `near`; and on which it lies then.
fn stuck(b: Bounds, by: DVec2, lines: &[(bool, f64)], near: f64) -> (DVec2, Vec<(bool, f64)>) {
    let mut on = Vec::new();
    let mut one = |vertical: bool| {
        let own = |p: DVec2| if vertical { p.x } else { p.y };
        // (What does not move this way at all sticks to nothing.)
        if own(by) == 0.0 {
            return 0.0;
        }
        let ends = [b.min, (b.min + b.max) / 2.0, b.max].map(|p| own(p + by));
        let all = lines.iter().filter(|(v, _)| *v == vertical);
        let all = all.flat_map(|(_, at)| ends.map(|end| (*at - end, *at)));
        let all = all.filter(|(far, _)| far.abs() <= near);
        let best = all.min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
        best.map_or(0.0, |(far, at)| {
            on.push((vertical, at));
            far
        })
    };
    let more = DVec2::new(one(true), one(false));
    (more, on)
}

/// All that is in the picture at a time, the uppermost first.
fn things(stage: &Stage, comp: &EvaluatedComp, t: &Timeline, now: Time) -> Vec<Thing> {
    let mut out = Vec::new();
    for item in t.frame_at(now).video.iter().rev() {
        let clip = &item.clip.path;
        let own = comp.layers.iter().find(|l| l.path == *clip && l.visible);
        let (Some(layer), Some(source)) = (own, &item.clip.source) else {
            continue;
        };
        if is_graphic(stage, source) {
            let LayerSource::Comp {
                nested: Some(inner),
                ..
            } = &layer.source
            else {
                continue;
            };
            let outer = Lie::of(layer.world_matrix.to_cols_array());
            for own in inner.layers.iter().filter(|l| l.visible) {
                let rect = bae_anim::layer_source_rect(inner, own, false);
                if rect[2] <= 0.0 || rect[3] <= 0.0 {
                    continue;
                }
                let thing = Thing::new((clip, Some(&own.path)), own, rect);
                out.push(Thing {
                    lie: thing.lie.then(&outer),
                    outer,
                    ..thing
                });
            }
            continue;
        }
        if layer.kind == LayerKind::Adjustment {
            continue;
        }
        // (Of which nobody knows how large it is, that is as large as the frame.)
        let rect = match bae_anim::layer_source_rect(comp, layer, false) {
            [_, _, w, h] if w <= 0.0 || h <= 0.0 => {
                [0.0, 0.0, f64::from(comp.width), f64::from(comp.height)]
            }
            rect => rect,
        };
        let uniform = stage.prim(clip);
        let uniform = uniform.and_then(|v| v.value("transform:uniform_scale")?.as_bool());
        out.push(Thing {
            uniform: uniform != Some(false),
            ..Thing::new((clip, None), layer, rect)
        });
    }
    out
}

/// One value of something in the picture that is another one now.
pub(crate) type Change = (PrimPath, &'static str, Time, Value);

/// The command that writes them, all in one step.
pub(crate) fn written(changes: &[Change]) -> Option<(&'static str, Json)> {
    let edit = |(path, attr, time, value): &Change| json!({"path": path, "attr": attr, "time": time, "value": value});
    Some(match changes {
        [] => return None,
        [one] => ("attr.set_at", edit(one)),
        all => {
            let edits: Vec<_> = all.iter().map(edit).collect();
            ("attr.set_many", json!({ "edits": edits }))
        }
    })
}

/// What shows them before the project has them: the same value of several things. `revision`: the
/// project's when they were written, if they were.
pub(crate) fn shown(changes: Vec<Change>, revision: Option<u64>) -> Option<Scrub> {
    let mut changes = changes.into_iter();
    let (path, attr, time, value) = changes.next()?;
    let peers = changes.filter(|(_, own, ..)| *own == attr);
    Some(Scrub {
        auto_key: false,
        path,
        attr: attr.to_owned(),
        value,
        peers: peers.map(|(path, _, _, value)| (path, value)).collect(),
        time,
        committed: revision.map(|r| (r, Instant::now())),
    })
}

/// All that is in the picture of `session` now.
pub(crate) fn now(stage: &Stage, session: &EditSession, t: &Timeline) -> Vec<Thing> {
    let now = session.playhead();
    let comp = Evaluator::new().evaluate_comp(stage, &t.sequence.path, now);
    comp.map_or(Vec::new(), |comp| things(stage, &comp, t, now))
}

/// What the pointer has taken, and where.
struct Grip {
    /// The last one is the one that is scaled and turned.
    things: Vec<Thing>,
    part: Part,
    from: [f64; 2],
    moved: bool,
}

type Seen = (u64, PrimPath, Time, Vec<AttrOverride>);

#[derive(Default)]
pub(super) struct Handles {
    eval: Evaluator,
    known: Option<(Seen, Rc<[Thing]>)>,
    grip: Option<Grip>,
    writing: Option<Writing>,
    /// Where a shape is begun.
    drawing: Option<[f64; 2]>,
    masks: Masks,
}

/// The sequence's frame on the screen.
#[derive(Clone, Copy)]
pub(super) struct Place {
    frame: Rect,
    size: [f64; 2],
}

impl guides::Spot for Place {
    fn to_screen(&self, p: DVec2) -> Pos2 {
        self.on_screen(p.to_array())
    }

    fn to_comp(&self, p: Pos2) -> DVec2 {
        self.in_frame(p).into()
    }

    fn scale(&self) -> f32 {
        self.zoom()
    }
}

impl Place {
    pub fn new(frame: Rect, t: &Timeline) -> Self {
        let size = t.sequence.size.map(|n| f64::from(n.max(1)));
        Place { frame, size }
    }

    pub fn on_screen(&self, [x, y]: [f64; 2]) -> Pos2 {
        let part = vec2((x / self.size[0]) as f32, (y / self.size[1]) as f32);
        self.frame.min + part * self.frame.size()
    }

    pub fn in_frame(&self, p: Pos2) -> [f64; 2] {
        let (by, all) = (p - self.frame.min, self.frame.size());
        [
            f64::from(by.x) * self.size[0] / f64::from(all.x),
            f64::from(by.y) * self.size[1] / f64::from(all.y),
        ]
    }

    /// Points a pixel of the sequence has.
    pub fn zoom(&self) -> f32 {
        self.frame.height() / self.size[1] as f32
    }

    /// The handles of `thing`: its corners and the middles of its sides.
    fn handles(&self, thing: &Thing) -> ([Pos2; 4], [Pos2; 4]) {
        let corners = thing.corners().map(|p| self.on_screen(p));
        let next = |i: usize| corners[(i + 1) % 4];
        let sides = [0, 1, 2, 3].map(|i| corners[i] + (next(i) - corners[i]) / 2.0);
        (corners, sides)
    }

    /// What of `thing` is taken at `p`.
    fn part(&self, thing: &Thing, p: Pos2) -> Option<Part> {
        let (corners, sides) = self.handles(thing);
        let near = |all: [Pos2; 4], far: f32| all.iter().position(|c| c.distance(p) <= far);
        if let Some(i) = near(corners, NEAR) {
            return Some(Part::Corner(i));
        }
        if let Some(i) = near(sides, NEAR) {
            return Some(Part::Side(i));
        }
        if thing.has(self.in_frame(p)) {
            return Some(Part::All);
        }
        near(corners, AROUND).map(|_| Part::Turn)
    }
}

impl Handles {
    fn things(&mut self, stage: &Stage, session: &EditSession, t: &Timeline) -> Rc<[Thing]> {
        let now = session.playhead();
        let held = session.held_back(stage);
        let seen = (stage.revision(), t.sequence.path.clone(), now, held);
        if let Some((known, all)) = &self.known
            && *known == seen
        {
            return all.clone();
        }
        self.eval.set_overrides(seen.3.clone());
        let comp = self.eval.evaluate_comp(stage, &seen.1, now).ok();
        let all = comp.map(|comp| things(stage, &comp, t, now));
        let all: Rc<[Thing]> = all.unwrap_or_default().into();
        self.known = Some((seen, all.clone()));
        all
    }

    /// `back`: all of the picture's room, which is clicked; `room`: where it is drawn.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        t: &Timeline,
        (room, frame, back): (Rect, Rect, &Response),
    ) {
        let place = Place::new(frame, t);
        let tool = session.tool;
        let types = matches!(tool, Tool::Type | Tool::VerticalType);
        let shape = matches!(tool, Tool::Rectangle | Tool::Ellipse | Tool::Polygon);
        let masks = matches!(
            tool,
            Tool::EllipseMask | Tool::RectangleMask | Tool::PenMask
        );
        let works = types || shape || masks || tool == Tool::Selection;
        if session.plays().is_some() || !works {
            self.finish(cx);
            (self.grip, self.drawing) = (None, None);
            return;
        }
        let all = self.things(cx.stage, session, t);
        let r = ui.interact(room, ui.id().with("handles"), Sense::drag());
        let pointer = ui
            .input(|i| i.pointer.interact_pos())
            .filter(|p| room.contains(*p));
        // (Masks lie on the picture: what is of them is not of what is under it.)
        let own = (&r, back, pointer);
        let busy = !types
            && !shape
            && self
                .masks
                .ui(ui, cx, session, &mut self.eval, (&all, place), own);
        if busy {
            self.grip = None;
        } else if shape {
            self.shape(ui, cx, session, t, (place, &r, pointer));
        } else if types {
            if back.hovered() || r.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Text);
            }
            if let Some(p) = pointer.filter(|_| back.clicked()) {
                self.type_at(cx, session, t, (&all, place, p));
            }
        } else {
            let lines = match session.show.has(show::SNAP) {
                true => lines(cx.stage, t, &all, self.grip.as_ref()),
                false => Vec::new(),
            };
            self.take(ui, cx, session, (&all, place, &lines), (&r, back, pointer));
        }
        let end = self.writing.as_mut();
        let end = end.and_then(|w| w.frame(ui, cx, session, (place, room)));
        if let Some(end) = end {
            self.finish(cx);
            // (Esc is done with it, not without it.)
            if end == End::Cancel {
                session.tool = Tool::Selection;
            }
        }
    }

    /// What was typed is done.
    fn finish(&mut self, cx: &mut PanelContext<'_>) {
        if let Some(writing) = self.writing.take() {
            writing.done(cx);
        }
    }

    /// The Selection tool: what is under the pointer, and what is done to it.
    fn take(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        (all, place, lines): (&[Thing], Place, &[(bool, f64)]),
        (r, back, pointer): (&Response, &Response, Option<Pos2>),
    ) {
        let typed = |t: &Thing| {
            let writing = self.writing.as_ref();
            writing.is_some_and(|w| t.layer.as_ref().is_some_and(|l| w.is_of(l)))
        };
        let own = chosen(session, all).into_iter().filter(|t| !typed(t));
        let chosen: Vec<Thing> = own.cloned().collect();
        for thing in &chosen {
            draw(ui, r.rect, place, thing);
        }
        let Some(p) = pointer else { return };
        let at = place.in_frame(p);
        let under = all.iter().find(|t| t.has(at));
        let part = chosen.last().and_then(|t| place.part(t, p));
        let part = part.or_else(|| chosen.iter().any(|t| t.has(at)).then_some(Part::All));
        let icon = match self.grip.as_ref().map(|g| g.part).or(part) {
            Some(Part::Corner(0 | 2)) => Some(CursorIcon::ResizeNwSe),
            Some(Part::Corner(_)) => Some(CursorIcon::ResizeNeSw),
            Some(Part::Side(0 | 2)) => Some(CursorIcon::ResizeVertical),
            Some(Part::Side(_)) => Some(CursorIcon::ResizeHorizontal),
            Some(Part::Turn) => Some(CursorIcon::Alias),
            _ => None,
        };
        if let Some(icon) = icon.filter(|_| r.hovered() || r.dragged()) {
            ui.ctx().set_cursor_icon(icon);
        }
        if r.drag_started_by(PointerButton::Primary) {
            // What is selected goes before what is over it; a layer of a graphic need not be
            // selected first. All that is selected is moved together, one is scaled and turned.
            let own = part.map(|part| match part {
                Part::All => (chosen.clone(), part),
                _ => (chosen.last().cloned().into_iter().collect(), part),
            });
            let other = under.filter(|t| t.layer.is_some());
            let other = other.map(|t| (vec![t.clone()], Part::All));
            self.grip = own.or(other).map(|(things, part)| {
                if let [one] = &things[..]
                    && chosen.len() < 2
                {
                    pick(session, one, false);
                }
                Grip {
                    things,
                    part,
                    from: at,
                    moved: false,
                }
            });
        }
        let (gives_up, straight) = ui.input(|i| (i.key_pressed(Key::Escape), i.modifiers.shift));
        if gives_up && self.grip.take().is_some() {
            session.scrub = None;
        }
        if let Some(grip) = &mut self.grip {
            let far = place.on_screen(grip.from).distance(p) > 2.0;
            grip.moved |= far;
            let ends = r.drag_stopped();
            let (part, from) = (grip.part, grip.from);
            let mut at = at;
            if let (Part::All, true, Some(last)) = (part, grip.moved, grip.things.last()) {
                let by = DVec2::from_array(at) - DVec2::from_array(from);
                let near = f64::from(STICKS / place.zoom().max(1e-6));
                let (more, on) = stuck(last.bounds(), by, lines, near);
                at = [at[0] + more.x, at[1] + more.y];
                let p = ui.painter_at(r.rect);
                let line = Stroke::new(1.0, STUCK);
                for (vertical, on) in on {
                    let there = place.on_screen([on; 2]);
                    match vertical {
                        true => p.vline(there.x, place.frame.y_range(), line),
                        false => p.hline(place.frame.x_range(), there.y, line),
                    };
                }
            }
            let changes = grip.things.iter().rev().filter(|_| grip.moved).map(|t| {
                let (attr, value) = t.dragged(part, from, at, straight)?;
                Some((t.prim().clone(), attr, t.time, value))
            });
            let changes: Vec<Change> = changes.flatten().collect();
            if let Some((id, params)) = written(&changes).filter(|_| ends) {
                cx.invoke_with(id, params);
            }
            if !changes.is_empty() {
                session.scrub = shown(changes, ends.then(|| cx.stage.revision()));
            }
            if ends || !r.dragged() {
                self.grip = None;
            }
        }
        // A film is taken with a double click, what lies on it with one.
        if back.double_clicked() {
            match under {
                Some(t) if t.text.is_some() => {
                    self.finish(cx);
                    pick(session, t, false);
                    self.writing = goes_on(t, p);
                }
                Some(t) => {
                    pick(session, t, false);
                    session.handled = Some(t.clip.clone());
                }
                None => {}
            }
        } else if back.clicked() {
            match under {
                Some(t) if t.layer.is_some() => pick(session, t, straight),
                Some(t) if session.handled.as_ref() == Some(&t.clip) => {}
                _ => session.handled = None,
            }
        }
    }

    /// The Type tools: a text that is there goes on being typed, else there will be a new one.
    fn type_at(
        &mut self,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        t: &Timeline,
        (all, place, p): (&[Thing], Place, Pos2),
    ) {
        self.finish(cx);
        let at = place.in_frame(p);
        if let Some(thing) = all.iter().find(|t| t.text.is_some() && t.has(at)) {
            pick(session, thing, false);
            self.writing = goes_on(thing, p);
            return;
        }
        let clip = graphic_here(cx.stage, session, t);
        // (In the space of the graphic, wherever that is in the picture.)
        let outer = all
            .iter()
            .find(|t| t.layer.is_some() && Some(&t.clip) == clip.as_ref());
        let own = outer.and_then(|t| t.outer.back());
        let vertical = session.tool == Tool::VerticalType;
        let new = json!({
            "sequence": t.sequence.path, "at": session.playhead(), "clip": clip,
            "position": own.map_or(at, |o| o.at(at)), "vertical": vertical,
        });
        session.layers.clear();
        self.writing = Some(Writing::new(new, at, vertical));
    }

    /// The Rectangle, Ellipse and Polygon tools: from one corner to the other, with Shift as
    /// wide as high.
    fn shape(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        t: &Timeline,
        (place, r, pointer): (Place, &Response, Option<Pos2>),
    ) {
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.drawing = None;
        }
        let Some(at) = pointer.map(|p| place.in_frame(p)) else {
            return;
        };
        if r.drag_started_by(PointerButton::Primary) {
            self.drawing = Some(at);
        }
        let Some(from) = self.drawing else { return };
        let mut by = [at[0] - from[0], at[1] - from[1]];
        if ui.input(|i| i.modifiers.shift) || session.tool == Tool::Polygon {
            let side = by[0].abs().max(by[1].abs());
            by = by.map(|d| side.copysign(d));
        }
        let least = |i: usize| from[i].min(from[i] + by[i]);
        let rect = [least(0), least(1), by[0].abs(), by[1].abs()];
        let ends = [[rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]]];
        let [a, b] = ends.map(|p| place.on_screen(p));
        let outline = Rect::from_two_pos(a, b);
        let line = Stroke::new(1.0, LINE);
        let p = ui.painter_at(r.rect);
        match session.tool {
            Tool::Rectangle => _ = p.rect_stroke(outline, 0.0, line, StrokeKind::Middle),
            _ => {
                let half = outline.size() / 2.0;
                p.add(Shape::ellipse_stroke(outline.center(), half, line));
            }
        }
        if !r.drag_stopped() {
            return;
        }
        self.drawing = None;
        if outline.width() < 3.0 || outline.height() < 3.0 {
            return;
        }
        let clip = graphic_here(cx.stage, session, t);
        let now = session.playhead();
        if clip.is_none() {
            session.pasted(now, now + USUAL);
        }
        session.layers.clear();
        let params = json!({
            "sequence": t.sequence.path, "at": now, "clip": clip, "kind": session.tool.id(),
            "place": rect,
        });
        cx.invoke_with("graphic.add_shape", params);
    }
}

/// The text of a layer is typed on, from where it was clicked.
fn goes_on(thing: &Thing, at: Pos2) -> Option<Writing> {
    let layer = thing.layer.as_ref()?;
    let text = thing.text.as_ref()?;
    Some(Writing::there((layer, thing.time), thing.lie, text, at))
}

/// The graphic that is selected and in the picture: a new layer goes into that.
fn graphic_here(stage: &Stage, session: &EditSession, t: &Timeline) -> Option<PrimPath> {
    let now = session.playhead();
    let own = session.selected.iter().filter_map(|c| Some(t.clip(c)?.1));
    let mut own = own.filter(|c| c.place.contains(now));
    let found = own.find(|c| c.source.as_ref().is_some_and(|s| is_graphic(stage, s)));
    found.map(|c| c.path.clone())
}

/// Selects the clip of `thing`, and its layer; `more`: beside the others, or not any more.
fn pick(session: &mut EditSession, thing: &Thing, more: bool) {
    if !session.selected.contains(&thing.clip) {
        session.pick_fade(None);
        session.select(&thing.clip, false, false);
        session.layers.clear();
    }
    let Some(layer) = &thing.layer else {
        return session.layers.clear();
    };
    session.handled = None;
    let there = session.layers.iter().position(|l| l == layer);
    match there {
        Some(i) if more => _ = session.layers.remove(i),
        _ if more => session.layers.push(layer.clone()),
        _ => session.layers = vec![layer.clone()],
    }
}

/// What has a frame around it: the selected layers of a graphic that is selected, or a clip that
/// was taken in the picture. The last one is the one that is scaled and turned.
pub(crate) fn chosen<'t>(session: &EditSession, all: &'t [Thing]) -> Vec<&'t Thing> {
    let own = all.iter().filter(|t| session.selected.contains(&t.clip));
    let own: Vec<&Thing> = own.collect();
    let layer = |l: &PrimPath| own.iter().copied().find(|t| t.layer.as_ref() == Some(l));
    let layers: Vec<_> = session.layers.iter().filter_map(layer).collect();
    if !layers.is_empty() {
        return layers;
    }
    let mut each = own.iter().copied();
    let first = each.find(|t| t.layer.is_some());
    let film = |t: &&Thing| t.layer.is_none() && session.handled.as_ref() == Some(&t.clip);
    let one = first.or_else(|| own.iter().copied().find(film));
    one.into_iter().collect()
}

fn draw(ui: &Ui, room: Rect, place: Place, thing: &Thing) {
    let p = ui.painter_at(room);
    let line = Stroke::new(1.0, LINE);
    let (corners, sides) = place.handles(thing);
    p.add(Shape::closed_line(corners.to_vec(), line));
    for at in corners.into_iter().chain(sides) {
        let handle = Rect::from_center_size(at, vec2(2.0 * HANDLE, 2.0 * HANDLE));
        p.rect_filled(handle, 0.0, Color32::WHITE);
        p.rect_stroke(handle, 0.0, line, StrokeKind::Inside);
    }
    let middle = place.on_screen(thing.lie.at(thing.anchor));
    p.circle_stroke(middle, 4.0, line);
    for by in [vec2(7.0, 0.0), vec2(0.0, 7.0)] {
        p.line_segment([middle - by, middle + by], line);
    }
}

#[cfg(test)]
mod tests {
    use egui::pos2;

    use super::*;

    fn thing() -> Thing {
        // 100 × 50, in the middle of a frame of 400 × 300, twice as large, turned by 90°.
        let turned = Lie([0.0, 2.0, -2.0, 0.0, 0.0, 0.0]);
        let to_middle = Lie([1.0, 0.0, 0.0, 1.0, -50.0, -25.0]);
        let there = Lie([1.0, 0.0, 0.0, 1.0, 200.0, 150.0]);
        Thing {
            clip: PrimPath::new("/cut/v1/a").unwrap(),
            layer: None,
            text: None,
            rect: [0.0, 0.0, 100.0, 50.0],
            lie: to_middle.then(&turned).then(&there),
            outer: Lie::SAME,
            position: [200.0, 150.0, 0.0],
            anchor: [50.0, 25.0],
            scale: [200.0, 200.0, 100.0],
            rotation: 90.0,
            uniform: true,
            time: Time::ZERO,
        }
    }

    fn near(value: Option<(&'static str, Value)>, attr: &str, wanted: [f64; 2]) {
        let (own, value) = value.unwrap();
        assert_eq!(own, attr);
        let is = match value {
            Value::Vec2(v) => v,
            Value::Float(v) => [v, 0.0],
            v => panic!("{v:?}"),
        };
        let close = (is[0] - wanted[0]).abs() < 1e-6 && (is[1] - wanted[1]).abs() < 1e-6;
        assert!(close, "{is:?}, not {wanted:?}");
    }

    #[test]
    fn where_it_is() {
        let t = thing();
        // The upper left corner is on the right above.
        let wanted = [[250.0, 50.0], [250.0, 250.0], [150.0, 250.0], [150.0, 50.0]];
        for (is, wanted) in t.corners().iter().zip(wanted) {
            assert!((is[0] - wanted[0]).abs() < 1e-9 && (is[1] - wanted[1]).abs() < 1e-9);
        }
        assert!(t.has([160.0, 240.0]) && !t.has([140.0, 150.0]));
        let back = t.lie.back().unwrap().at([250.0, 50.0]);
        assert!(back[0].abs() < 1e-9 && back[1].abs() < 1e-9);
        assert_eq!(Lie([1.0, 1.0, 1.0, 1.0, 0.0, 0.0]).back(), None);
    }

    #[test]
    fn what_a_drag_does() {
        let t = thing();
        let from = [200.0, 150.0];
        let moved = t.dragged(Part::All, from, [230.0, 140.0], false);
        near(moved, POSITION, [230.0, 140.0]);
        let straight = t.dragged(Part::All, from, [230.0, 140.0], true);
        near(straight, POSITION, [230.0, 150.0]);
        // A corner twice as far from the middle: twice as large.
        let corner = [250.0, 50.0];
        let larger = t.dragged(Part::Corner(0), corner, [300.0, -50.0], false);
        near(larger, SCALE, [400.0, 400.0]);
        // With Shift each side by itself: here only its height, which is across.
        let apart = t.dragged(Part::Corner(0), corner, [300.0, 50.0], true);
        near(apart, SCALE, [200.0, 400.0]);
        let side = t.dragged(Part::Side(0), [250.0, 150.0], [275.0, 150.0], true);
        near(side, SCALE, [200.0, 300.0]);
        // From right of it to below it: a quarter more.
        let turned = t.dragged(Part::Turn, [300.0, 150.0], [200.0, 300.0], false);
        near(turned, ROTATION, [180.0, 0.0]);
        let steps = t.dragged(Part::Turn, [300.0, 150.0], [300.0, 180.0], true);
        near(steps, ROTATION, [90.0, 0.0]);
    }

    #[test]
    fn it_sticks_to_lines() {
        // (It reaches from 150 to 250 and from 50 to 250.)
        let b = thing().bounds();
        let near = |p: DVec2, x: f64, y: f64| (p - DVec2::new(x, y)).length() < 1e-9;
        assert!(
            near(b.min, 150.0, 50.0) && near(b.max, 250.0, 250.0),
            "{b:?}"
        );
        let lines = [(true, 0.0), (true, 200.0), (false, 300.0)];
        // Its left edge is 3 from 0; its lower one is 10 from 300, too far.
        let (more, on) = stuck(b, DVec2::new(-147.0, 40.0), &lines, 5.0);
        assert!(near(more, -3.0, 0.0), "{more:?}");
        assert_eq!(on, [(true, 0.0)]);
        // Its middle is on 200 already; straight down nothing pulls it aside.
        let (more, on) = stuck(b, DVec2::new(0.0, 48.0), &lines, 5.0);
        assert!(near(more, 0.0, 2.0), "{more:?}");
        assert_eq!(on, [(false, 300.0)]);
    }

    #[test]
    fn what_the_pointer_takes() {
        let place = Place {
            frame: Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 150.0)),
            size: [400.0, 300.0],
        };
        let t = thing();
        let at = |x: f32, y: f32| place.part(&t, pos2(10.0 + x / 2.0, 20.0 + y / 2.0));
        assert_eq!(at(250.0, 50.0), Some(Part::Corner(0)));
        assert_eq!(at(150.0, 250.0), Some(Part::Corner(2)));
        assert_eq!(at(250.0, 150.0), Some(Part::Side(0)));
        assert_eq!(at(200.0, 120.0), Some(Part::All));
        assert_eq!(at(275.0, 25.0), Some(Part::Turn));
        assert_eq!(at(350.0, 150.0), None);
        let there = place.in_frame(place.on_screen([123.0, 45.0]));
        assert!((there[0] - 123.0).abs() < 0.01 && (there[1] - 45.0).abs() < 0.01);
    }
}
