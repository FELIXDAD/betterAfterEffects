//! What is selected in a document: the tools that select, the line that marches around it, and
//! the Move tool. It is not in the project; changing it is a step to undo all the same.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use bae_blocks::Blocks;
use bae_model::{CommandError, PrimPath};
use bae_photo::brush::Area;
use bae_photo::query::{self, PhotoInfo};
use bae_photo::select::{How, Part, Selection, Shape};
use bae_ui::own_steps::{OwnChange, OwnSteps};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::table::{self, Is, Side, Step, Value};
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::Point;
use egui::{Color32, Modifiers, PointerButton, Pos2, Rect, Shape as Drawn, Stroke, Ui, vec2};
use parking_lot::Mutex;
use serde_json::json;

use crate::state::SharedPhoto;

/// Actions of menus and keys.
pub mod ids {
    pub const ALL: &str = "photo.select_all";
    pub const NONE: &str = "photo.deselect";
    pub const AGAIN: &str = "photo.reselect";
    pub const INVERSE: &str = "photo.inverse";
    pub const CLEAR: &str = "photo.clear";
    /// `{"with": "foreground" | "background", "keep": true}`: at once, without a window.
    pub const FILL: &str = "photo.fill_with";
    /// `{"by": [x, y]}`: a layer with the Move tool, else what is selected.
    pub const NUDGE: &str = "photo.nudge";
}

/// What a document has selected. It is worked out on another thread, which takes longer than a
/// frame on a large canvas; the line around it is seen at once, and whoever needs the pixels waits.
pub struct Chosen {
    canvas: Area,
    blocks: Blocks,
    /// Seen until it is known: round what was drawn and what was selected before, each so far from
    /// where it was.
    first: Vec<(Ways, [i32; 2])>,
    made: OnceLock<Result<Made, String>>,
    /// Somebody has it selected now: only then its pixels are kept.
    is_used: AtomicBool,
}

struct Made {
    /// For the commands.
    parts: Vec<Part>,
    ways: Ways,
    is_empty: bool,
    pixels: Mutex<Option<Arc<Selection>>>,
}

/// Closed lines, in pixels of the document.
type Ways = Arc<Vec<Vec<[f64; 2]>>>;
/// What a selection is made of, and its pixels.
type Work = Result<(Vec<Part>, Arc<Selection>), CommandError>;

/// More parts than this become one of pixels.
const PARTS: usize = 12;

impl Chosen {
    fn begin(
        first: Vec<(Ways, [i32; 2])>,
        info: &PhotoInfo,
        blocks: &Blocks,
        work: impl FnOnce(Area, &Blocks) -> Work + Send + 'static,
    ) -> Arc<Self> {
        let chosen = Arc::new(Chosen {
            canvas: canvas(info),
            blocks: blocks.clone(),
            first,
            made: OnceLock::new(),
            is_used: AtomicBool::new(true),
        });
        let to = chosen.clone();
        rayon::spawn(move || {
            // (Somebody may be waiting for it, whatever happens.)
            let made = catch_unwind(AssertUnwindSafe(|| to.make(work)));
            let made = made.unwrap_or_else(|_| Err("the selection could not be made".to_owned()));
            _ = to.made.set(made);
            to.forget_unused();
        });
        chosen
    }

    fn of(
        parts: Vec<Part>,
        first: Vec<(Ways, [i32; 2])>,
        info: &PhotoInfo,
        blocks: &Blocks,
    ) -> Arc<Self> {
        Chosen::begin(first, info, blocks, |canvas, blocks| {
            let pixels = Selection::of(&parts, canvas, blocks)?;
            Ok((parts, pixels))
        })
    }

    fn make(&self, work: impl FnOnce(Area, &Blocks) -> Work) -> Result<Made, String> {
        let made = work(self.canvas, &self.blocks);
        let (mut parts, mut pixels) = made.map_err(|e| e.to_string())?;
        if parts.len() > PARTS || parts.is_empty() {
            parts = vec![pixels.kept(&self.blocks)];
            // (What the commands are told is what they find made.)
            pixels = Selection::of(&parts, self.canvas, &self.blocks).unwrap_or(pixels);
        }
        let own = match &parts[..] {
            [one] => drawn(one, self.canvas),
            _ => None,
        };
        let around = || {
            let corners = |way: Vec<[i32; 2]>| way.iter().map(|c| c.map(f64::from)).collect();
            Arc::new(pixels.outline().into_iter().map(corners).collect())
        };
        Ok(Made {
            ways: own.unwrap_or_else(around),
            parts,
            is_empty: pixels.is_empty(),
            pixels: Mutex::new(Some(pixels)),
        })
    }

    /// What came of it, when that is known.
    fn made(&self) -> Option<&Made> {
        self.made.wait().as_ref().ok()
    }

    /// For the commands.
    pub fn parts(&self) -> Vec<Part> {
        self.made().map_or_else(Vec::new, |made| made.parts.clone())
    }

    /// How much of each pixel is selected.
    pub fn pixels(&self) -> Arc<Selection> {
        let Some(made) = self.made() else {
            return Arc::default();
        };
        let mut pixels = made.pixels.lock();
        let again = || Selection::of(&made.parts, self.canvas, &self.blocks).unwrap_or_default();
        pixels.get_or_insert_with(again).clone()
    }

    /// It is selected (again): it will be asked for.
    pub fn used(self: &Arc<Self>) {
        self.is_used.store(true, Ordering::Relaxed);
        let made = self.made.get().and_then(|made| made.as_ref().ok());
        if made.is_some_and(|made| made.pixels.try_lock().is_some_and(|p| p.is_none())) {
            let again = self.clone();
            rayon::spawn(move || {
                again.pixels();
                again.forget_unused();
            });
        }
    }

    /// Something else is: only the steps to undo have it, for which the parts are enough.
    pub fn unused(&self) {
        self.is_used.store(false, Ordering::Relaxed);
        self.forget_unused();
    }

    fn forget_unused(&self) {
        if let Some(Ok(made)) = self.made.get()
            && !self.is_used.load(Ordering::Relaxed)
            && let Some(mut pixels) = made.pixels.try_lock()
        {
            *pixels = None;
        }
    }

    #[cfg(test)]
    pub fn is_kept(&self) -> bool {
        self.made().is_some_and(|made| made.pixels.lock().is_some())
    }

    /// Whether anything is selected after all, or why not. `None`: it is not known yet.
    pub fn is_something(&self) -> Option<Result<bool, &str>> {
        let made = self.made.get()?;
        Some(made.as_ref().map(|m| !m.is_empty).map_err(String::as_str))
    }

    /// The lines around it, as far as is known now.
    fn ways(&self) -> Vec<(Ways, [i32; 2])> {
        match self.made.get() {
            Some(Ok(made)) => vec![(made.ways.clone(), [0; 2])],
            _ => self.first.clone(),
        }
    }

    /// Whether a pixel is in it, as far as is known now.
    fn is_at(&self, pixel: [i32; 2]) -> bool {
        let made = self.made.get().and_then(|made| made.as_ref().ok());
        let pixels = made.and_then(|made| made.pixels.try_lock()?.clone());
        pixels.is_some_and(|pixels| pixels.at(pixel) >= 128)
    }
}

/// The line around one part by itself. `None`: only its pixels say where that is.
fn drawn(part: &Part, canvas: Area) -> Option<Ways> {
    if part.how != How::Add || part.feather != 0.0 {
        return None;
    }
    let way = on_canvas(&part.shape, way(&part.shape)?, canvas)?;
    Some(Arc::new(vec![way]))
}

/// `way` where it does not leave the canvas: nothing is selected outside. `None`: it goes along
/// what is left of it.
fn on_canvas(shape: &Shape, mut way: Vec<[f64; 2]>, canvas: Area) -> Option<Vec<[f64; 2]>> {
    let [from, to] = [canvas.from, canvas.to].map(|c| c.map(f64::from));
    if let Shape::Rectangle(_) = shape {
        // (One that is cut off is a rectangle again.)
        for corner in &mut way {
            *corner = [0, 1].map(|i| corner[i].clamp(from[i], to[i]));
        }
        return Some(way);
    }
    let inside = |c: &[f64; 2]| (0..2).all(|i| c[i] >= from[i] && c[i] <= to[i]);
    way.iter().all(inside).then_some(way)
}

/// The way around a shape. `None`: it is only known as pixels.
fn way(shape: &Shape) -> Option<Vec<[f64; 2]>> {
    let corners = |[left, top, right, bottom]: [f64; 4]| {
        vec![[left, top], [right, top], [right, bottom], [left, bottom]]
    };
    match shape {
        Shape::Rectangle(ends) => Some(corners(ends.map(f64::round))),
        Shape::Ellipse([left, top, right, bottom]) => {
            let middle = [(left + right) / 2.0, (top + bottom) / 2.0];
            let radius = [(right - left) / 2.0, (bottom - top) / 2.0];
            let count = ((radius[0].abs() + radius[1].abs()) as usize).clamp(48, 720);
            let all = (0..count).map(|n| {
                let (sin, cos) = (n as f64 / count as f64 * std::f64::consts::TAU).sin_cos();
                [middle[0] + radius[0] * cos, middle[1] + radius[1] * sin]
            });
            Some(all.collect())
        }
        Shape::Polygon(all) => Some(all.clone()),
        Shape::All | Shape::Pixels(_) => None,
    }
}

pub fn canvas(info: &PhotoInfo) -> Area {
    Area {
        from: info.origin,
        to: [0, 1].map(|i| info.origin[i].saturating_add(info.size[i] as i32)),
    }
}

// ---------------------------------------------------------------- steps to undo

struct Change {
    state: SharedPhoto,
    photo: PrimPath,
    was: Option<Arc<Chosen>>,
    is: Option<Arc<Chosen>>,
}

impl OwnChange for Change {
    fn swap(&self, back: bool) -> bool {
        let to = if back { &self.was } else { &self.is };
        let mut state = self.state.lock();
        if !state.known_tabs().contains(&self.photo) {
            return false;
        }
        state.choose(&self.photo, to.clone());
        true
    }
}

/// The selection of `photo` is `is` now. `label`: what the undo calls it.
fn choose(
    state: &SharedPhoto,
    cx: &mut PanelContext<'_>,
    photo: &PrimPath,
    is: Option<Arc<Chosen>>,
    label: &str,
) {
    let was = {
        let mut state = state.lock();
        let was = state.seen(photo);
        if was.is_none() && is.is_none() {
            return;
        }
        state.choose(photo, is.clone());
        was
    };
    let change = Change {
        state: state.clone(),
        photo: photo.clone(),
        was,
        is,
    };
    if let Some(steps) = cx.resources.get::<OwnSteps>() {
        let step = steps.step(label, Arc::new(change));
        cx.invoke_with(&step.id, step.params);
    }
}

/// An action of [`ids`]. `false`: it is about something else, or a command with all it needs.
pub fn act(
    state: &SharedPhoto,
    action: &Invocation,
    blocks: Option<&Blocks>,
    cx: &mut PanelContext<'_>,
) -> bool {
    let known = [
        ids::ALL,
        ids::NONE,
        ids::AGAIN,
        ids::INVERSE,
        ids::CLEAR,
        ids::FILL,
        ids::NUDGE,
    ];
    if !known.contains(&action.id.as_str()) || action.params.get("layers").is_some() {
        return false;
    }
    let photo = state.lock().photo(cx.stage);
    let info = photo.and_then(|p| query::photo_info(cx.stage, &p));
    let (Some(info), Some(blocks)) = (info, blocks) else {
        return true;
    };
    let photo = &info.path;
    let now = state.lock().chosen(photo);
    match action.id.as_str() {
        ids::ALL => {
            let all = Chosen::of(vec![plain(Shape::All)], Vec::new(), &info, blocks);
            choose(state, cx, photo, Some(all), "Select All");
        }
        ids::NONE => choose(state, cx, photo, None, "Deselect"),
        ids::AGAIN => {
            let before = state.lock().chosen_before.get(photo).cloned();
            if now.is_none() && before.is_some() {
                choose(state, cx, photo, before, "Reselect");
            }
        }
        ids::INVERSE => {
            if let Some(now) = now {
                let (mut parts, pixels) = (now.parts(), now.pixels());
                let rest = Chosen::begin(now.ways(), &info, blocks, move |canvas, blocks| {
                    // (One part is known by its shape: that is less to say than its pixels.)
                    if let [one] = &mut parts[..]
                        && one.how == How::Add
                    {
                        one.how = How::Subtract;
                        parts.insert(0, plain(Shape::All));
                        let rest = Selection::of(&parts, canvas, blocks)?;
                        return Ok((parts, rest));
                    }
                    Ok((Vec::new(), Arc::new(pixels.inverse(canvas))))
                });
                choose(state, cx, photo, Some(rest), "Select Inverse");
            }
        }
        ids::CLEAR => {
            let layers = state.lock().layers(cx.stage);
            let color = ink(state, &info, "background");
            let parts = now.map(|now| now.parts());
            let clear = json!({"layers": layers, "selection": parts, "color": color});
            cx.invoke_with("photo.clear", clear);
        }
        ids::FILL => {
            let with = action.params.get("with").and_then(|v| v.as_str());
            let Some(to) = state.lock().active(cx.stage) else {
                return true;
            };
            let fill = json!({
                "to": to,
                "color": ink(state, &info, with.unwrap_or_default()),
                "selection": now.map(|now| now.parts()),
                "keep_transparency": action.params.get("keep").is_some(),
            });
            cx.invoke_with("photo.fill", fill);
        }
        _ => {
            let by = action
                .params
                .get("by")
                .and_then(|by| serde_json::from_value(by.clone()).ok());
            nudge(state, cx, &info, now, by.unwrap_or_default(), blocks);
        }
    }
    true
}

/// The foreground or the background color as the document writes it.
fn ink(state: &SharedPhoto, info: &PhotoInfo, which: &str) -> Vec<f64> {
    let state = state.lock();
    let color = match which {
        "background" => state.background,
        _ => state.foreground,
    };
    bae_photo::paint::ink(info.mode, color)
}

fn nudge(
    state: &SharedPhoto,
    cx: &mut PanelContext<'_>,
    info: &PhotoInfo,
    now: Option<Arc<Chosen>>,
    by: [i32; 2],
    blocks: &Blocks,
) {
    if state.lock().tool == MOVE {
        let layers = state.lock().layers(cx.stage);
        return cx.invoke_with("photo.move", json!({"layers": layers, "by": by}));
    }
    if let Some(now) = now {
        let moved = elsewhere(&now, by, info, blocks);
        choose(state, cx, &info.path, Some(moved), "Move Selection");
    }
}

/// What is selected, moved.
fn elsewhere(now: &Chosen, by: [i32; 2], info: &PhotoInfo, blocks: &Blocks) -> Arc<Chosen> {
    let [x, y] = by.map(f64::from);
    let shift = |part: &Part| {
        let ends = |[l, t, r, b]: [f64; 4]| [l + x, t + y, r + x, b + y];
        let shape = match &part.shape {
            Shape::Rectangle(all) => Shape::Rectangle(ends(*all)),
            Shape::Ellipse(all) => Shape::Ellipse(ends(*all)),
            Shape::Polygon(all) => {
                Shape::Polygon(all.iter().map(|c| [c[0] + x, c[1] + y]).collect())
            }
            Shape::All | Shape::Pixels(_) => return None,
        };
        Some(Part {
            shape,
            ..part.clone()
        })
    };
    let mut first = now.ways();
    for (_, there) in &mut first {
        *there = [there[0] + by[0], there[1] + by[1]];
    }
    let parts: Option<Vec<Part>> = now.parts().iter().map(shift).collect();
    match parts {
        Some(parts) => Chosen::of(parts, first, info, blocks),
        None => {
            let pixels = now.pixels();
            Chosen::begin(first, info, blocks, move |canvas, _| {
                Ok((Vec::new(), Arc::new(pixels.moved(by, canvas))))
            })
        }
    }
}

// ---------------------------------------------------------------- options

/// How the tools that select are set.
#[derive(Clone, Debug, PartialEq)]
pub struct Marquee {
    /// `new`, `add`, `subtract` or `intersect`.
    pub how: String,
    pub feather: f64,
    pub antialias: bool,
    /// `normal`, `ratio` or `size`.
    pub style: String,
    pub size: [f64; 2],
    /// Of the Move tool: a click takes the layer that is there.
    pub auto_select: bool,
}

impl Default for Marquee {
    fn default() -> Self {
        Marquee {
            how: "new".to_owned(),
            feather: 0.0,
            antialias: true,
            style: "normal".to_owned(),
            size: [1.0; 2],
            auto_select: false,
        }
    }
}

pub const MOVE: &str = "move";
const RECTANGLE: &str = "marquee";
const ELLIPSE: &str = "marquee_ellipse";
const ROW: &str = "marquee_row";
const COLUMN: &str = "marquee_column";
const LASSO: &str = "lasso";
const POLYGON: &str = "lasso_polygon";

/// The tool that is meant, if it is one of these.
pub fn selects(tool: &str) -> Option<&'static str> {
    let all = [MOVE, RECTANGLE, ELLIPSE, ROW, COLUMN, LASSO, POLYGON];
    all.into_iter().find(|t| *t == tool)
}

/// The option bars of these tools.
pub struct Options(pub SharedPhoto);

impl Side for Options {
    fn is(&self, _: &PanelContext<'_>, control: &table::Part) -> Is {
        let state = self.0.lock();
        let set = &state.marquee;
        let round = matches!(state.tool, ELLIPSE | LASSO | POLYGON);
        Is::Now(match (state.tool, control.id) {
            (MOVE, "auto_select") => Value::On(set.auto_select),
            (MOVE, _) => return Is::NotDone,
            (_, "selection") => Value::Text(set.how.clone()),
            (_, "feather") => Value::Number(set.feather),
            (_, "antialias") if round => Value::On(set.antialias),
            // (Rectangles are whole pixels.)
            (_, "antialias") => return Is::Idle(Some(Value::On(set.antialias))),
            (_, "style") => Value::Text(set.style.clone()),
            (_, "width") => Value::Number(set.size[0]),
            (_, "height") => Value::Number(set.size[1]),
            (_, "swap") => Value::On(false),
            _ => return Is::NotDone,
        })
    }

    fn set(&mut self, _: &mut PanelContext<'_>, control: &table::Part, value: Value, _: Step) {
        let set = &mut self.0.lock().marquee;
        match (control.id, value) {
            ("auto_select", Value::On(v)) => set.auto_select = v,
            ("selection", Value::Text(v)) => set.how = v,
            ("feather", Value::Number(v)) => set.feather = v.clamp(0.0, 1000.0),
            ("antialias", Value::On(v)) => set.antialias = v,
            ("style", Value::Text(v)) => set.style = v,
            ("width", Value::Number(v)) => set.size[0] = v.clamp(0.001, 30_000.0),
            ("height", Value::Number(v)) => set.size[1] = v.clamp(0.001, 30_000.0),
            _ => {}
        }
    }

    fn press(&mut self, _: &mut PanelContext<'_>, control: &table::Part) {
        if control.id == "swap" {
            self.0.lock().marquee.size.reverse();
        }
    }
}

// ---------------------------------------------------------------- tools

enum Drag {
    /// A rectangle or what is round in it. `free`: Shift and Alt were let go since the pointer
    /// was pressed, or were not down: they are about its shape then.
    Box {
        from: [f64; 2],
        to: [f64; 2],
        free: [bool; 2],
        how: Option<How>,
    },
    Lasso(Vec<[f64; 2]>, Option<How>),
    /// What is selected goes with the pointer.
    Selection {
        from: [f64; 2],
        by: [i32; 2],
    },
    Layers {
        from: [f64; 2],
        by: [i32; 2],
        layers: Vec<PrimPath>,
        /// Where they are seen.
        shown: [i32; 2],
    },
}

/// Of a canvas.
#[derive(Default)]
pub struct Selecting {
    drag: Option<Drag>,
    /// The Polygonal Lasso: the corners so far, and what it does with what is selected.
    corners: Vec<[f64; 2]>,
    how: Option<How>,
}

/// What a tool has to do with.
pub struct Desk<'d> {
    pub state: &'d SharedPhoto,
    pub info: &'d PhotoInfo,
    pub blocks: &'d Blocks,
    pub screen: Screen,
    pub area: Rect,
}

fn plain(shape: Shape) -> Part {
    Part {
        shape,
        how: How::Add,
        feather: 0.0,
        hard: false,
    }
}

/// What Shift and Alt mean when the pointer is pressed: more, less, what both have. `None`: in
/// place of what is there.
fn how(held: Modifiers, set: &str) -> Option<How> {
    match (held.shift, held.alt) {
        (true, true) => Some(How::Intersect),
        (true, false) => Some(How::Add),
        (false, true) => Some(How::Subtract),
        _ => match set {
            "add" => Some(How::Add),
            "subtract" => Some(How::Subtract),
            "intersect" => Some(How::Intersect),
            _ => None,
        },
    }
}

/// The rectangle between where the pointer was pressed and where it is. `square`: as high as it
/// is wide; `middle`: it was pressed in the middle.
fn ends(set: &Marquee, from: [f64; 2], to: [f64; 2], square: bool, middle: bool) -> [f64; 4] {
    if set.style == "size" {
        let [wide, high] = set.size;
        return [to[0], to[1], to[0] + wide, to[1] + high];
    }
    let mut by = [to[0] - from[0], to[1] - from[1]];
    let ratio = match set.style.as_str() {
        "ratio" => Some(set.size[0] / set.size[1]),
        _ => square.then_some(1.0),
    };
    if let Some(ratio) = ratio {
        // (As large as the longer way says.)
        let wide = by[0].abs().max(by[1].abs() * ratio);
        by = [wide.copysign(by[0]), (wide / ratio).copysign(by[1])];
    }
    let start = if middle {
        [from[0] - by[0], from[1] - by[1]]
    } else {
        from
    };
    let end = [from[0] + by[0], from[1] + by[1]];
    [
        start[0].min(end[0]),
        start[1].min(end[1]),
        start[0].max(end[0]),
        start[1].max(end[1]),
    ]
}

impl Selecting {
    pub fn is_busy(&self) -> bool {
        self.drag.is_some()
    }

    /// Another tool is taken: what was begun is not done.
    pub fn leave(&mut self, cx: &mut PanelContext<'_>) {
        if let Some(Drag::Layers { .. }) = self.drag.take() {
            cx.invoke(bae_ui::action::ids::REVERT_PREVIEW);
        }
        self.corners.clear();
    }

    /// `over`: the pointer is over the canvas and nothing else has it.
    pub fn run(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        desk: &Desk<'_>,
        tool: &'static str,
        over: bool,
    ) {
        let (events, held, space) = ui.input(|i| {
            let space = i.key_down(egui::Key::Space);
            (i.events.clone(), i.modifiers, space)
        });
        let at = |pos: Pos2| {
            let p = desk.screen.point_at(pos);
            [p.x, p.y]
        };
        for event in &events {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers,
                } if over && desk.area.contains(*pos) => {
                    self.press(cx, desk, tool, at(*pos), *modifiers);
                }
                egui::Event::PointerMoved(pos) => self.go(desk, at(*pos), held, space),
                egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    ..
                } => {
                    self.go(desk, at(*pos), held, space);
                    self.release(cx, desk, tool, held);
                }
                egui::Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    ..
                } => self.leave(cx),
                egui::Event::Key {
                    key: egui::Key::Enter,
                    pressed: true,
                    ..
                } if tool == POLYGON => self.close(cx, desk),
                egui::Event::Key {
                    key: egui::Key::Backspace,
                    pressed: true,
                    ..
                } if tool == POLYGON => _ = self.corners.pop(),
                _ => {}
            }
        }
        if let Some(Drag::Box { free, .. }) = &mut self.drag {
            free[0] |= !held.shift;
            free[1] |= !held.alt;
        }
        if self.drag.is_some() && !ui.input(|i| i.pointer.primary_down()) {
            self.release(cx, desk, tool, held);
        }
        // (A mouse can move several times in a frame: the last is seen.)
        if let Some(Drag::Layers {
            by, layers, shown, ..
        }) = &mut self.drag
            && by != shown
        {
            *shown = *by;
            let mut move_ = json!({"layers": layers, "by": by});
            move_[bae_model::PREVIEW] = true.into();
            cx.invoke_with("photo.move", move_);
        }
        if over {
            let icon = match tool {
                MOVE => egui::CursorIcon::Move,
                _ if self.is_on_chosen(ui, desk, held) => egui::CursorIcon::Move,
                _ => egui::CursorIcon::Crosshair,
            };
            ui.ctx().set_cursor_icon(icon);
        }
    }

    /// Pressed there, what is selected would go with the pointer.
    fn is_on_chosen(&self, ui: &Ui, desk: &Desk<'_>, held: Modifiers) -> bool {
        let pos = ui.input(|i| i.pointer.hover_pos());
        let Some(pos) = pos.filter(|_| self.drag.is_none() && self.corners.is_empty()) else {
            return false;
        };
        let p = desk.screen.point_at(pos);
        takes(desk, [p.x, p.y], held)
    }

    fn press(
        &mut self,
        cx: &mut PanelContext<'_>,
        desk: &Desk<'_>,
        tool: &'static str,
        at: [f64; 2],
        held: Modifiers,
    ) {
        if tool == MOVE {
            return self.take_layers(cx, desk, at, held);
        }
        if self.corners.is_empty() && takes(desk, at, held) {
            self.drag = Some(Drag::Selection {
                from: at,
                by: [0; 2],
            });
            return;
        }
        let how = how(held, &desk.state.lock().marquee.how);
        match tool {
            LASSO => self.drag = Some(Drag::Lasso(vec![at], how)),
            POLYGON => {
                // (A click where it began closes it.)
                let near = |to: &[f64; 2]| {
                    let far = (to[0] - at[0]).hypot(to[1] - at[1]);
                    far * desk.screen.zoom < 6.0
                };
                let closes = self.corners.len() > 2 && self.corners.first().is_some_and(near);
                let twice = self.corners.len() > 2 && self.corners.last().is_some_and(near);
                if closes || twice {
                    return self.close(cx, desk);
                }
                if self.corners.is_empty() {
                    self.how = how;
                }
                self.corners.push(at);
            }
            _ => {
                self.drag = Some(Drag::Box {
                    from: at,
                    to: at,
                    free: [!held.shift, !held.alt],
                    how,
                });
            }
        }
    }

    fn take_layers(
        &mut self,
        cx: &PanelContext<'_>,
        desk: &Desk<'_>,
        at: [f64; 2],
        held: Modifiers,
    ) {
        let mut state = desk.state.lock();
        // (With Ctrl or Command it is the other way round.)
        if state.marquee.auto_select != held.command {
            let pixel = at.map(|v| v.floor() as i32);
            let hit = hit(cx.stage, &desk.info.path, pixel, desk.blocks);
            if let Some(hit) = hit {
                let mut layers = state.layers(cx.stage);
                match held.shift {
                    true if !layers.contains(&hit) => layers.push(hit),
                    _ if layers.contains(&hit) => {}
                    _ => layers = vec![hit],
                }
                state.select(layers);
            }
        }
        let layers = state.layers(cx.stage);
        drop(state);
        self.drag = Some(Drag::Layers {
            from: at,
            by: [0; 2],
            layers,
            shown: [0; 2],
        });
    }

    fn go(&mut self, desk: &Desk<'_>, at: [f64; 2], held: Modifiers, space: bool) {
        let whole = |from: [f64; 2]| {
            let by = [at[0] - from[0], at[1] - from[1]].map(|v| v.round() as i32);
            match held.shift {
                // Straight, or half way between.
                true => straight(by),
                false => by,
            }
        };
        match &mut self.drag {
            Some(Drag::Box { from, to, .. }) => {
                if space {
                    // (It goes with the pointer as it is.)
                    let by = [at[0] - to[0], at[1] - to[1]];
                    *from = [from[0] + by[0], from[1] + by[1]];
                }
                *to = at;
            }
            Some(Drag::Lasso(way, _)) => {
                let far = |to: &[f64; 2]| (to[0] - at[0]).hypot(to[1] - at[1]);
                if way
                    .last()
                    .is_none_or(|last| far(last) * desk.screen.zoom >= 1.0)
                {
                    way.push(at);
                }
            }
            Some(Drag::Selection { from, by } | Drag::Layers { from, by, .. }) => {
                *by = whole(*from);
            }
            None => {}
        }
    }

    fn release(&mut self, cx: &mut PanelContext<'_>, desk: &Desk<'_>, tool: &str, held: Modifiers) {
        let photo = &desk.info.path;
        match self.drag.take() {
            Some(Drag::Box {
                from,
                to,
                free,
                how,
            }) => {
                let far = (to[0] - from[0]).hypot(to[1] - from[1]) * desk.screen.zoom;
                let line = [ROW, COLUMN].contains(&tool);
                let fixed = desk.state.lock().marquee.style == "size";
                if far < 2.0 && !line && !fixed {
                    // A click takes the selection away.
                    if how.is_none() {
                        choose(desk.state, cx, photo, None, "Deselect");
                    }
                    return;
                }
                let shape = self.shape(desk, tool, from, to, free, held);
                self.add(cx, desk, shape, how, label(tool));
            }
            Some(Drag::Lasso(way, how)) => match way.len() {
                0..3 if how.is_none() => choose(desk.state, cx, photo, None, "Deselect"),
                0..3 => {}
                _ => self.add(cx, desk, Shape::Polygon(way), how, label(LASSO)),
            },
            Some(Drag::Selection { by: [0, 0], .. }) => {
                choose(desk.state, cx, photo, None, "Deselect");
            }
            Some(Drag::Selection { by, .. }) => {
                let now = desk.state.lock().chosen(photo);
                if let Some(now) = now {
                    let moved = elsewhere(&now, by, desk.info, desk.blocks);
                    choose(desk.state, cx, photo, Some(moved), "Move Selection");
                }
            }
            Some(Drag::Layers { by: [0, 0], .. }) => {
                cx.invoke(bae_ui::action::ids::REVERT_PREVIEW);
            }
            Some(Drag::Layers { by, layers, .. }) => {
                cx.invoke_with("photo.move", json!({"layers": layers, "by": by}));
            }
            None => {}
        }
    }

    fn shape(
        &self,
        desk: &Desk<'_>,
        tool: &str,
        from: [f64; 2],
        to: [f64; 2],
        free: [bool; 2],
        held: Modifiers,
    ) -> Shape {
        let state = desk.state.lock();
        let set = &state.marquee;
        let all = canvas(desk.info);
        let whole = [all.from[0], all.from[1], all.to[0], all.to[1]].map(f64::from);
        let ends = ends(set, from, to, held.shift && free[0], held.alt && free[1]);
        match tool {
            ELLIPSE => Shape::Ellipse(ends),
            ROW => Shape::Rectangle([whole[0], to[1].floor(), whole[2], to[1].floor() + 1.0]),
            COLUMN => Shape::Rectangle([to[0].floor(), whole[1], to[0].floor() + 1.0, whole[3]]),
            _ => Shape::Rectangle(ends),
        }
    }

    fn close(&mut self, cx: &mut PanelContext<'_>, desk: &Desk<'_>) {
        let corners = std::mem::take(&mut self.corners);
        if corners.len() > 2 {
            self.add(cx, desk, Shape::Polygon(corners), self.how, label(POLYGON));
        }
    }

    fn add(
        &self,
        cx: &mut PanelContext<'_>,
        desk: &Desk<'_>,
        shape: Shape,
        how: Option<How>,
        label: &str,
    ) {
        let (now, part) = {
            let mut state = desk.state.lock();
            let part = Part {
                shape,
                how: how.unwrap_or_default(),
                feather: state.marquee.feather,
                hard: !state.marquee.antialias,
            };
            (state.chosen(&desk.info.path), part)
        };
        let (mut parts, mut first) = match (&now, how) {
            (Some(now), Some(_)) => (now.parts(), now.ways()),
            // (Less of nothing is nothing; what both have as well.)
            (None, Some(How::Subtract | How::Intersect)) => return,
            _ => Default::default(),
        };
        first.extend(way(&part.shape).map(|way| (Arc::new(vec![way]), [0; 2])));
        parts.push(part);
        let chosen = Chosen::of(parts, first, desk.info, desk.blocks);
        choose(desk.state, cx, &desk.info.path, Some(chosen), label);
    }

    /// What is selected, and what is being drawn.
    pub fn paint(
        &self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        desk: &Desk<'_>,
        tool: Option<&'static str>,
    ) {
        let p = ui.painter().with_clip_rect(desk.area);
        let held = ui.input(|i| i.modifiers);
        let time = ui.input(|i| i.time);
        let mut shown = false;
        let mut line = |way: &[[f64; 2]], by: [i32; 2], closed: bool| {
            shown = true;
            let [x, y] = by.map(f64::from);
            let place = |c: &[f64; 2]| desk.screen.place_of(Point::new(c[0] + x, c[1] + y));
            let first = way.first().filter(|_| closed);
            march(&p, way.iter().chain(first).map(place), desk.area, time);
        };
        let chosen = {
            let mut state = desk.state.lock();
            if let Some(why) = state.settle(&desk.info.path) {
                cx.notice(why);
            }
            state.seen(&desk.info.path)
        };
        if chosen.as_ref().is_some_and(|c| c.is_something().is_none()) {
            ui.ctx().request_repaint();
        }
        let by = match &self.drag {
            Some(Drag::Selection { by, .. }) => *by,
            _ => [0; 2],
        };
        // (One that is drawn in its place is seen alone.)
        let replaced = matches!(
            &self.drag,
            Some(Drag::Box { how: None, .. } | Drag::Lasso(_, None))
        );
        let ways = chosen.filter(|_| !replaced).map(|c| c.ways());
        for (ways, there) in ways.into_iter().flatten() {
            let by = [there[0] + by[0], there[1] + by[1]];
            ways.iter().for_each(|way| line(way, by, true));
        }
        match (&self.drag, tool) {
            (Some(Drag::Box { from, to, free, .. }), Some(tool)) => {
                let shape = self.shape(desk, tool, *from, *to, *free, held);
                if let Some(way) = way(&shape) {
                    line(&way, [0; 2], true);
                }
            }
            (Some(Drag::Lasso(way, _)), _) => line(way, [0; 2], false),
            _ => {}
        }
        if !self.corners.is_empty() {
            let mut way = self.corners.clone();
            if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
                let p = desk.screen.point_at(pos);
                way.push([p.x, p.y]);
            }
            line(&way, [0; 2], false);
        }
        if shown {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

fn label(tool: &str) -> &'static str {
    match tool {
        ELLIPSE => "Elliptical Marquee",
        ROW => "Single Row Marquee",
        COLUMN => "Single Column Marquee",
        LASSO => "Lasso",
        POLYGON => "Polygonal Lasso",
        _ => "Rectangular Marquee",
    }
}

/// Whether what is selected would be taken there, not a new one begun.
fn takes(desk: &Desk<'_>, at: [f64; 2], held: Modifiers) -> bool {
    let state = desk.state.lock();
    let pixel = at.map(|v| v.floor() as i32);
    how(held, &state.marquee.how).is_none()
        && (state.seen(&desk.info.path)).is_some_and(|c| c.is_at(pixel))
}

/// One of eight ways.
fn straight([x, y]: [i32; 2]) -> [i32; 2] {
    match (x.abs(), y.abs()) {
        (a, b) if a > b * 2 => [x, 0],
        (a, b) if b > a * 2 => [0, y],
        (a, b) => {
            let far = a.max(b);
            [far * x.signum(), far * y.signum()]
        }
    }
}

/// The topmost layer that has something at a pixel of the document and is seen.
fn hit(
    stage: &bae_model::Stage,
    within: &PrimPath,
    at: [i32; 2],
    blocks: &Blocks,
) -> Option<PrimPath> {
    for layer in query::layers(stage, within) {
        if !layer.visible || layer.background {
            continue;
        }
        if layer.kind.is_group() {
            if let Some(hit) = hit(stage, &layer.path, at, blocks) {
                return Some(hit);
            }
            continue;
        }
        let mut read = |name| blocks.read(name).ok();
        if bae_photo::compose::is_at(stage, &layer.path, at, &mut read) {
            return Some(layer.path);
        }
    }
    None
}

/// A line of black and white that goes on with the time. Of a long one only what is in `area` is
/// drawn, and no more corners than are seen.
fn march(p: &egui::Painter, way: impl Iterator<Item = Pos2>, area: Rect, time: f64) {
    const DASH: f32 = 4.0;
    let area = area.expand(2.0);
    let start = (time * 10.0).rem_euclid(f64::from(DASH * 2.0)) as f32;
    let mut white = egui::Mesh::default();
    // How far the piece begins after a white dash does.
    let mut gone = start;
    let mut black: Vec<Pos2> = Vec::new();
    let done = |black: &mut Vec<Pos2>| {
        if black.len() > 1 {
            let line = std::mem::take(black);
            p.add(Drawn::line(line, Stroke::new(1.0, Color32::BLACK)));
        }
        black.clear();
    };
    let mut way = way.peekable();
    let Some(mut from) = way.next() else {
        return;
    };
    while let Some(to) = way.next() {
        let by = to - from;
        let length = by.length();
        // (What is shorter than a pixel goes with what comes next.)
        if (length < 0.7 && way.peek().is_some()) || length <= 0.0 {
            continue;
        }
        let along = by / length;
        let seen = within(from, along, length, area);
        if let Some([first, last]) = seen {
            if first > 0.0 {
                done(&mut black);
            }
            if black.is_empty() {
                black.push(from + along * first);
            }
            black.push(from + along * last);
            if last < length {
                done(&mut black);
            }
            let across = vec2(-along.y, along.x) * 0.5;
            let mut at = ((first + gone) / (DASH * 2.0)).floor() * DASH * 2.0 - gone;
            while at < last {
                let (a, b) = (at.max(first), (at + DASH).min(last));
                if b > a {
                    let n = white.vertices.len() as u32;
                    for corner in [
                        from + along * a - across,
                        from + along * b - across,
                        from + along * b + across,
                        from + along * a + across,
                    ] {
                        white.colored_vertex(corner, Color32::WHITE);
                    }
                    white.add_triangle(n, n + 1, n + 2);
                    white.add_triangle(n, n + 2, n + 3);
                }
                at += DASH * 2.0;
            }
        } else {
            done(&mut black);
        }
        gone = (gone + length).rem_euclid(DASH * 2.0);
        from = to;
    }
    done(&mut black);
    if !white.is_empty() {
        p.add(Drawn::mesh(white));
    }
}

/// From where to where of its length a piece of a line is in `area`.
fn within(from: Pos2, along: egui::Vec2, length: f32, area: Rect) -> Option<[f32; 2]> {
    let mut ends = [0.0, length];
    for (from, along, least, most) in [
        (from.x, along.x, area.left(), area.right()),
        (from.y, along.y, area.top(), area.bottom()),
    ] {
        if along.abs() < 1e-6 {
            if from < least || from > most {
                return None;
            }
            continue;
        }
        let (a, b) = ((least - from) / along, (most - from) / along);
        ends = [ends[0].max(a.min(b)), ends[1].min(a.max(b))];
    }
    (ends[0] < ends[1]).then_some(ends)
}

pub const ZH: &[(&str, &str)] = &[
    ("Select All", "全选"),
    ("Deselect", "取消选择"),
    ("Reselect", "重新选择"),
    ("Select Inverse", "选择反向"),
    ("Move Selection", "移动选区"),
    ("Rectangular Marquee", "矩形选框"),
    ("Elliptical Marquee", "椭圆选框"),
    ("Single Row Marquee", "单行选框"),
    ("Single Column Marquee", "单列选框"),
    ("Lasso", "套索"),
    ("Polygonal Lasso", "多边形套索"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_does_not_leave_the_canvas() {
        let canvas = Area {
            from: [0; 2],
            to: [100, 80],
        };
        let of = |shape: Shape| on_canvas(&shape, way(&shape).unwrap(), canvas);
        let cut = of(Shape::Rectangle([50.0, -20.0, 300.0, 40.0])).unwrap();
        assert_eq!(
            cut,
            [[50.0, 0.0], [100.0, 0.0], [100.0, 40.0], [50.0, 40.0]]
        );
        assert!(of(Shape::Ellipse([10.0, 10.0, 90.0, 70.0])).is_some());
        assert!(of(Shape::Ellipse([10.0, 10.0, 190.0, 70.0])).is_none());
    }

    #[test]
    fn only_what_is_seen_of_a_long_line_is_drawn() {
        let area = Rect::from_min_max(Pos2::ZERO, Pos2::new(100.0, 50.0));
        let of = |from: [f32; 2], to: [f32; 2]| {
            let (from, to) = (Pos2::from(from), Pos2::from(to));
            let length = (to - from).length();
            within(from, (to - from) / length, length, area)
        };
        assert_eq!(of([-900.0, 10.0], [900.0, 10.0]), Some([900.0, 1000.0]));
        assert_eq!(of([20.0, 40.0], [20.0, 10.0]), Some([0.0, 30.0]));
        assert_eq!(of([-10.0, 60.0], [200.0, 60.0]), None);
        assert_eq!(of([-10.0, 20.0], [-5.0, 0.0]), None);
    }

    #[test]
    fn keys_shape_a_marquee() {
        let set = Marquee::default();
        let (from, to) = ([100.0, 100.0], [160.0, 80.0]);
        assert_eq!(
            ends(&set, from, to, false, false),
            [100.0, 80.0, 160.0, 100.0]
        );
        assert_eq!(
            ends(&set, from, to, true, false),
            [100.0, 40.0, 160.0, 100.0]
        );
        assert_eq!(
            ends(&set, from, to, false, true),
            [40.0, 80.0, 160.0, 120.0]
        );
        let wide = Marquee {
            style: "ratio".to_owned(),
            size: [2.0, 1.0],
            ..Marquee::default()
        };
        assert_eq!(
            ends(&wide, from, to, false, false),
            [100.0, 70.0, 160.0, 100.0]
        );
        let fixed = Marquee {
            style: "size".to_owned(),
            size: [30.0, 40.0],
            ..Marquee::default()
        };
        assert_eq!(
            ends(&fixed, from, to, false, false),
            [160.0, 80.0, 190.0, 120.0]
        );
        assert_eq!(
            [straight([50, 3]), straight([-3, 40]), straight([-30, 25])],
            [[50, 0], [0, 40], [-30, 30]]
        );
    }
}
