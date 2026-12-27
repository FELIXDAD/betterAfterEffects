//! The type tool: a click begins a text at a point or goes into one that is there, a drag draws a
//! box for it. While it is typed the project shows it (`live_preview`); what comes of it is one
//! step.
// Covers in part: `ai:tool/Adobe Type Tool`: no placeholder text, not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Area Type Tool`: not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Path Type Tool`: where it begins and ends is not dragged yet, not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Vertical Type Tool`: no placeholder text, not compared with Illustrator in a window yet

use std::sync::Arc;

use bae_draw::commands::{along, line_for_text};
use bae_draw::letters::{laid_out, on_line};
use bae_draw::scene::Along;
use bae_draw::units::Units;
use bae_draw::{pick, place};
use bae_model::{LineOrientation, PREVIEW, PrimPath, PrimType, Stage, TextDocument, Value};
use bae_text::TextLayout;
use bae_ui::PanelContext;
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui_panels::typing::{End, Place, TextBox, Typing, align_of, handle_icon, resized};
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Affine, Point, Rect, Vec2};
use egui::{Color32, CursorIcon, Id, Pos2, Stroke, StrokeKind, Ui};
use serde_json::{Value as Json, json};

use super::select::REACH;
use crate::i18n::tr;
use crate::state::{DrawState, Typed};
use crate::tools::Tool;

/// Points the pointer goes before it draws a box.
const FAR: f32 = 3.0;
/// Of new text (Illustrator's).
const SIZE: f64 = 12.0;
const COLOR: Color32 = Color32::from_rgb(79, 128, 255);

/// The line a text runs along while it is typed: what is typed straight is bent to it.
struct Track {
    along: Along,
    /// In the text's own coordinates, from where the text's side of it begins.
    points: Vec<Point>,
    /// How far each of them is from the first one.
    far: Vec<f64>,
    /// How far from the first the text begins.
    from: f64,
    closed: bool,
}

impl Track {
    /// `None`: there is no line.
    fn new(along: Along) -> Option<Self> {
        use bae_vector::kurbo::{PathEl, flatten};
        let (mut points, mut closed) = (Vec::new(), false);
        flatten(&along.path, 0.05, |el| match el {
            PathEl::ClosePath => {
                closed = true;
                points.extend(points.first().copied());
            }
            el => points.extend(el.end_point()),
        });
        if along.flipped {
            points.reverse();
        }
        points.dedup_by(|a, b| a.distance(*b) < 1e-9);
        let mut far = vec![0.0];
        for pair in points.windows(2) {
            far.push(far[far.len() - 1] + pair[0].distance(pair[1]));
        }
        (points.len() > 1).then(|| Track {
            from: along.margins[0],
            along,
            points,
            far,
            closed,
        })
    }

    /// Where `[x, y]` of a straight line is on it.
    fn bent(&self, [x, y]: [f64; 2]) -> Point {
        let whole = self.far[self.far.len() - 1];
        let mut at = self.from + x;
        if self.closed {
            at = at.rem_euclid(whole);
        }
        let next = self.far.partition_point(|far| *far <= at);
        let i = next.clamp(1, self.points.len() - 1) - 1;
        let (a, b) = (self.points[i], self.points[i + 1]);
        let way = (b - a) / (self.far[i + 1] - self.far[i]);
        a + way * (at - self.far[i]) + Vec2::new(-way.y, way.x) * y
    }

    /// And back, from where that is nearest.
    fn straight(&self, at: Point) -> [f64; 2] {
        let (mut best, mut out) = (f64::INFINITY, [0.0; 2]);
        for (i, pair) in self.points.windows(2).enumerate() {
            let long = self.far[i + 1] - self.far[i];
            let way = (pair[1] - pair[0]) / long;
            let on = (at - pair[0]).dot(way).clamp(0.0, long);
            let near = pair[0] + way * on;
            if near.distance(at) < best {
                best = near.distance(at);
                out = [self.far[i] + on - self.from, way.cross(at - near)];
            }
        }
        if self.closed && out[0] < 0.0 {
            out[0] += self.far[self.far.len() - 1];
        }
        out
    }
}

/// A text that is being typed.
struct Open {
    /// The object. `None`: it is made when there is something in it.
    art: Option<PrimPath>,
    /// The name of a new one, and the layer it goes to.
    name: String,
    layer: PrimPath,
    /// A new one along this path, which it takes the place of, from here on, or in it.
    path: Option<(PrimPath, Point, bool)>,
    /// What it runs along.
    track: Option<Track>,
    /// The shape it is in, which is no box.
    shape: Option<Along>,
    /// From its own coordinates to the drawing.
    to: Affine,
    /// As it was before; of a new one its styles.
    was: TextDocument,
    typing: Typing,
    /// Its letters, and what they were laid out of.
    layout: Option<(TextDocument, Arc<TextLayout>)>,
    /// The command that is shown.
    shown: Option<Json>,
    /// Its styles are others than in the project.
    restyled: bool,
}

/// What the type tool finds where it is pressed.
#[derive(Clone, Debug)]
enum Hit {
    Text(PrimPath),
    /// A path for a new text to run along, or, closed, to be in.
    Path(PrimPath, bool),
}

#[derive(Default)]
pub struct Letters {
    open: Option<Open>,
    /// Where the button went down, and the text that is there.
    pressed: Option<(Point, Option<Hit>)>,
    /// A handle of the box, and the box as it was.
    sized: Option<(usize, TextBox)>,
}

fn is_box(path: &bae_vector::kurbo::BezPath) -> bool {
    use bae_vector::kurbo::Shape as _;
    let around = path.bounding_box();
    path.area().abs() >= around.area() * (1.0 - 1e-6)
}

fn field_id() -> Id {
    Id::new("bae.draw.type_tool")
}

/// How new text begins.
pub fn first_style() -> TextDocument {
    let mut doc = TextDocument::new("", "ArialMT", SIZE);
    doc.style.fill_color = [0.0, 0.0, 0.0, 1.0];
    doc.style.baseline_direction = bae_model::BaselineDirection::UprightRoman;
    doc
}

/// Lays `doc` out, along a line as far as there is room. `None`: the fonts of the computer are
/// still being read, or somebody has them.
fn layout(
    ctx: &egui::Context,
    doc: &TextDocument,
    along: Option<&Along>,
) -> Option<Arc<TextLayout>> {
    let soon = std::time::Duration::from_millis(20);
    let Some(mut fonts) = bae_ui_panels::fonts::soon(soon) else {
        ctx.request_repaint_after(soon);
        return None;
    };
    // (Along a line it stays straight here: [`Track`] bends it.)
    if let Some(on) = along.and_then(|along| on_line(&mut fonts, doc, along)) {
        return Some(Arc::new(on.layout));
    }
    let shape = along.filter(|a| a.is_area);
    Some(Arc::new(laid_out(&mut fonts, doc, shape)))
}

/// Where a text is on the screen that is in the drawing by `to`, along `track` where there is one.
fn placed<R>(
    to: Affine,
    track: Option<&Track>,
    high: f64,
    screen: Screen,
    f: impl FnOnce(&Place<'_>) -> R,
) -> R {
    let back = to.inverse();
    let [a, b, ..] = to.as_coeffs();
    let own = |[x, y]: [f64; 2]| match track {
        Some(track) => track.bent([x, y - high]),
        None => Point::new(x, y),
    };
    f(&Place {
        screen: &|p| screen.place_of(to * own(p)),
        text: &|pos| {
            let at = back * screen.point_at(pos);
            match track.map(|track| track.straight(at)) {
                Some([x, y]) => [x, y + high],
                None => [at.x, at.y],
            }
        },
        scale: (Vec2::new(a, b).hypot() * screen.zoom) as f32,
    })
}

impl Open {
    fn line(&self) -> Option<&Along> {
        let track = self.track.as_ref().map(|t| &t.along);
        track.or(self.shape.as_ref())
    }

    /// How far below the line it runs along its first line is laid out. (What is in a box has that
    /// below the top.)
    fn high(&self) -> f64 {
        let letters = self.track.as_ref().and(self.letters());
        let first = letters.and_then(|l| l.lines.first());
        first.map_or(0.0, |l| l.baseline)
    }

    /// Where it is on the screen.
    fn placed<R>(&self, screen: Screen, f: impl FnOnce(&Place<'_>) -> R) -> R {
        placed(self.to, self.track.as_ref(), self.high(), screen, f)
    }

    fn text_of(stage: &Stage, art: &PrimPath) -> Option<TextDocument> {
        let view = stage.prim(art).filter(|v| v.is_a(&PrimType::ART_TEXT))?;
        match view.value("text:source")? {
            Value::TextDocument(doc) => Some((**doc).clone()),
            _ => None,
        }
    }

    fn there(stage: &Stage, art: &PrimPath) -> Option<Self> {
        let was = Self::text_of(stage, art)?;
        let along = Along::of(stage, art);
        Some(Open {
            art: Some(art.clone()),
            name: String::new(),
            layer: art.clone(),
            path: None,
            track: along.clone().filter(|a| !a.is_area).and_then(Track::new),
            shape: along.filter(|a| a.is_area && !is_box(&a.path)),
            to: place::in_drawing(stage, art),
            typing: Typing::of(&was),
            was,
            layout: None,
            shown: None,
            restyled: false,
        })
    }

    fn new(
        stage: &Stage,
        state: &mut DrawState,
        at: Point,
        size: Option<[f64; 2]>,
    ) -> Option<Self> {
        let layer = state.layer(stage)?;
        let mut was = state.text_style.clone();
        was.text.clear();
        let orientation = match state.tool {
            Tool::VerticalType => LineOrientation::Vertical,
            _ => LineOrientation::Horizontal,
        };
        let mut typing = Typing::new(&was, orientation);
        typing.text_box = size.map(|size| ([0.0; 2], size));
        Some(Open {
            art: None,
            name: bae_draw::commands::new_name("text"),
            layer,
            path: None,
            track: None,
            shape: None,
            to: Affine::translate(at.to_vec2()),
            was,
            typing,
            layout: None,
            shown: None,
            restyled: false,
        })
    }

    /// Along `path`, from where that is nearest to `near`, or in it.
    fn along(
        stage: &Stage,
        state: &mut DrawState,
        path: PrimPath,
        near: Point,
        inside: bool,
    ) -> Option<Self> {
        let line = line_for_text(stage, &path, Some(near))?;
        let along = Along {
            path: place::bez_path(&line.outline),
            is_area: inside,
            margins: line.margins,
            flipped: false,
        };
        let mut new = Self::new(stage, state, near, None)?;
        if inside {
            use bae_vector::kurbo::Shape as _;
            let around = along.path.bounding_box();
            let size = [around.width(), around.height()];
            new.typing.text_box = Some(([around.x0, around.y0], size));
            new.shape = Some(along);
        } else {
            new.track = Some(Track::new(along)?);
        }
        Some(Open {
            path: Some((path, near, inside)),
            to: line.to,
            ..new
        })
    }

    /// Changes the styles of what is selected in it, or of the paragraph the caret is in.
    fn restyle(&mut self, change: Json, paragraph: bool) {
        let Ok(change) = serde_json::from_value::<bae_text::TextStyleChange>(change) else {
            return;
        };
        let typing = &mut self.typing;
        let caret = typing.caret;
        let range = match typing.selection.clone() {
            Some(range) => range,
            None if typing.text.is_empty() => 0..usize::MAX,
            // (A letter that is still to be typed has no style of its own yet.)
            None if !paragraph => return,
            None => caret..caret + 1,
        };
        let mut doc = typing.document(self.was.clone());
        change.apply(&mut doc, range);
        (typing.font_size, typing.align) = (doc.style.font_size, align_of(&doc));
        typing.is_written();
        self.was = doc;
        self.restyled = true;
    }

    fn letters(&self) -> Option<&TextLayout> {
        self.layout.as_ref().map(|(_, l)| &**l)
    }

    /// Lays it out again if it is another.
    fn lay_out(&mut self, ctx: &egui::Context) {
        let doc = self.typing.document(self.was.clone());
        if self.layout.as_ref().is_none_or(|(of, _)| *of != doc)
            && let Some(new) = layout(ctx, &doc, self.line())
        {
            self.layout = Some((doc, new));
        }
    }

    /// The command that makes the project have it. `None`: it is as it was.
    fn command(&self) -> Option<(&'static str, Json)> {
        let typed = &self.typing;
        match &self.art {
            Some(art) => {
                let was = (self.was.box_size)
                    .map(|size| (self.was.box_position.unwrap_or_default(), size));
                let params = match self.restyled {
                    true => json!({"art": art, "source": typed.document(self.was.clone())}),
                    false => json!({
                        "art": art,
                        "text": typed.text,
                        "edits": typed.edits,
                        "text_box": typed.text_box,
                    }),
                };
                let is_other = self.restyled || typed.is_changed() || typed.text_box != was;
                is_other.then_some(("art.set_text", params))
            }
            None if self.path.is_some() => {
                let (path, near, inside) = self.path.as_ref()?;
                let params = json!({
                    "path": path,
                    "near": [near.x, near.y],
                    "inside": inside,
                    "source": typed.document(self.was.clone()),
                    "prim": self.name,
                });
                (!typed.text.is_empty()).then_some(("art.type_on_path", params))
            }
            None => {
                let at = self.to.translation();
                let params = json!({
                    "within": self.layer,
                    "prims": [self.name],
                    "objects": [{
                        "kind": "text",
                        "at": [at.x, at.y],
                        "source": typed.document(self.was.clone()),
                    }],
                });
                (!typed.text.is_empty()).then_some(("art.create", params))
            }
        }
    }

    /// Has the project show it as it is typed.
    fn show(&mut self, cx: &mut PanelContext<'_>) {
        let command = self.command();
        let params = command.as_ref().map(|(_, params)| params);
        if params == self.shown.as_ref() {
            return;
        }
        if self.shown.take().is_some() {
            cx.invoke(REVERT_PREVIEW);
        }
        if let Some((id, params)) = command {
            let mut shown = params.clone();
            shown[PREVIEW] = true.into();
            cx.invoke_with(id, shown);
            self.shown = Some(params);
        }
    }

    fn done(mut self, cx: &mut PanelContext<'_>, state: &mut DrawState) {
        if self.shown.take().is_some() {
            cx.invoke(REVERT_PREVIEW);
        }
        match (&self.art, self.command()) {
            (Some(art), command) => {
                state.select(vec![art.clone()]);
                if let Some((id, params)) = command {
                    cx.invoke_with(id, params);
                }
            }
            (None, Some((id, params))) => {
                state.select_after(cx.stage, vec![self.name.clone()]);
                cx.invoke_with(id, params);
            }
            (None, None) => {}
        }
    }
}

impl Letters {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// What was typed is done.
    pub fn finish(&mut self, cx: &mut PanelContext<'_>, state: &mut DrawState) {
        (self.pressed, self.sized) = (None, None);
        state.typed = None;
        if let Some(open) = self.open.take() {
            open.done(cx, state);
        }
    }

    /// Types in `art`, with the caret where `at` is.
    pub fn go_into(
        &mut self,
        stage: &Stage,
        state: &mut DrawState,
        art: &PrimPath,
        at: Pos2,
    ) -> bool {
        let Some(mut open) = Open::there(stage, art) else {
            return false;
        };
        open.typing.begin_at(at, None);
        state.select(vec![art.clone()]);
        self.open = Some(open);
        true
    }

    /// One frame of the canvas.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        units: &Units,
        state: &mut DrawState,
        free: bool,
    ) {
        // (Another one deleted it.)
        let gone = |o: &Open| o.art.as_ref().is_some_and(|a| !cx.stage.has_prim(a));
        if self.open.as_ref().is_some_and(gone) {
            self.open = None;
            state.typed = None;
        }
        let area = response.rect;
        let (pressed, down, at) = ui.input(|i| {
            let p = &i.pointer;
            (p.primary_pressed(), p.primary_down(), p.latest_pos())
        });
        if let Some(at) = at.filter(|_| free && response.contains_pointer()) {
            self.point(ui, cx, screen, units, state, at, area, pressed);
        }
        if let (Some((from, hit)), Some(at)) = (self.pressed.clone(), at) {
            let far = hit.is_none() && (screen.place_of(from) - at).length() > FAR;
            if down && far {
                let frame = egui::Rect::from_two_pos(screen.place_of(from), at);
                let p = ui.painter().with_clip_rect(area);
                p.rect_stroke(frame, 0.0, Stroke::new(1.0, COLOR), StrokeKind::Middle);
            }
            if !down {
                self.pressed = None;
                match hit {
                    Some(Hit::Text(art)) => _ = self.go_into(cx.stage, state, &art, at),
                    Some(Hit::Path(path, inside)) => {
                        state.select(Vec::new());
                        self.open = Open::along(cx.stage, state, path, from, inside);
                    }
                    None if matches!(state.tool, Tool::PathType | Tool::AreaType) => {
                        cx.notice(tr("Click on a path"));
                    }
                    None => {
                        let drawn = Rect::from_points(from, screen.point_at(at));
                        let (at, size) = match far {
                            true => (drawn.origin(), Some([drawn.width(), drawn.height()])),
                            false => (from, None),
                        };
                        state.select(Vec::new());
                        self.open = Open::new(cx.stage, state, at, size);
                    }
                }
            }
        }
        let changes = std::mem::take(&mut state.restyle);
        let Some(open) = &mut self.open else { return };
        for (change, paragraph) in changes {
            open.restyle(change, paragraph);
        }
        if let (Some((handle, start)), Some(at)) = (self.sized, at) {
            let (even, middle) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
            let to = open.placed(screen, |p| (p.text)(at));
            open.typing.text_box = Some(resized(start, handle, to, even, middle));
            if !down {
                self.sized = None;
            }
        }
        if !state.inserted.is_empty() {
            // (As if it was typed: it takes the place of what is selected.)
            let letters = std::mem::take(&mut state.inserted).into_iter().collect();
            ui.memory_mut(|m| m.request_focus(field_id()));
            ui.input_mut(|i| i.events.push(egui::Event::Text(letters)));
        }
        let keys = open.typing.keys(ui, field_id(), true);
        open.lay_out(ui.ctx());
        let layout = open.layout.as_ref().map(|(_, l)| l.clone());
        let rect = open.placed(screen, |p| open.typing.rect(p, layout.as_deref(), area));
        let still = self.sized.is_some();
        let (high, to) = (open.high(), open.to);
        let (typing, track) = (&mut open.typing, open.track.as_ref());
        let field = placed(to, track, high, screen, |p| {
            typing.field(ui, field_id(), rect, p, layout.as_deref(), still)
        });
        if field.changed {
            open.lay_out(ui.ctx());
        }
        open.show(cx);
        state.typed = Some(Typed {
            doc: open.typing.document(open.was.clone()),
            range: open.typing.selection.clone(),
            caret: open.typing.caret,
        });
        let p = ui.painter().with_clip_rect(area);
        open.placed(screen, |place| {
            let (typing, layout) = (&open.typing, open.letters());
            match &open.shape {
                Some(shape) => {
                    let line = Stroke::new(1.0, Color32::from_gray(160));
                    super::select::draw_outline(&p, &(open.to * shape.path.clone()), screen, line);
                }
                None => typing.paint_box(&p, place),
            }
            let caret = Stroke::new(1.0, Color32::BLACK);
            typing.paint(ui, &p, place, layout, field.cursor, COLOR, caret);
        });
        if let Some(end) = open.typing.ends(ui, &field, keys) {
            self.finish(cx, state);
            // (Esc is done with it, not without it.)
            if end == End::Cancel {
                state.tool = Tool::Selection;
            }
        }
    }

    /// The pointer over the canvas.
    #[allow(clippy::too_many_arguments)]
    fn point(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        screen: Screen,
        units: &Units,
        state: &mut DrawState,
        at: Pos2,
        area: egui::Rect,
        pressed: bool,
    ) {
        let mut icon = CursorIcon::Text;
        if let Some(open) = &self.open {
            // (A shape is as large as its outline.)
            let handle = open.placed(screen, |p| open.typing.handle_at(p, at));
            let handle = handle.filter(|_| open.shape.is_none());
            let inside = open.placed(screen, |p| {
                let within = open.typing.bounds(p, open.letters());
                let within = within.unwrap_or_else(|| open.typing.rect(p, open.letters(), area));
                within.expand(2.0).contains(at)
            });
            if let Some((handle, _)) = self.sized.or(handle) {
                icon = handle_icon(handle);
            }
            if pressed && handle.is_some() {
                self.sized = handle;
                if let Some(open) = &mut self.open {
                    open.typing.stay();
                }
            } else if pressed && !inside {
                // Beside it another one begins.
                self.finish(cx, state);
            }
        }
        if self.open.is_none() {
            let from = screen.point_at(at);
            let hit = pick::leaf(units, cx.stage, from, REACH / screen.zoom);
            let alt = ui.input(|i| i.modifiers.alt);
            let hit = hit.and_then(|art| {
                if Open::text_of(cx.stage, &art).is_some() {
                    return Some(Hit::Text(art));
                }
                // Along an open path, in a closed one; with Alt or the tool for it along that.
                let line = line_for_text(cx.stage, &art, None)
                    .filter(|_| state.tool != Tool::VerticalType)?;
                let shown = line.to * place::bez_path(&line.outline);
                let near = along(&shown, from).1 <= REACH / screen.zoom;
                let closed = line.outline.contours[0].closed;
                let inside = closed && !alt && state.tool != Tool::PathType;
                let takes = near && (inside || state.tool != Tool::AreaType);
                if takes {
                    let p = ui.painter().with_clip_rect(area);
                    let line = Stroke::new(1.0, COLOR);
                    super::select::draw_outline(&p, &shown, screen, line);
                }
                takes.then_some(Hit::Path(art, inside))
            });
            if pressed {
                self.pressed = Some((from, hit));
            }
        }
        ui.ctx().set_cursor_icon(icon);
    }
}
