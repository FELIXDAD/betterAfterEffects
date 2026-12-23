//! Horizontal and Vertical Type tools in the Composition viewer.
//!
//! Click: new point text at the click (the first baseline starts there); drag: a
//! paragraph text box; click a text layer: edit its text. Typing goes into an
//! egui `TextEdit` laid over the viewer, so input methods work (the candidate
//! window follows the caret through the workbench, see 11's IME report).
//! Cmd/Ctrl+Return, the numpad Enter, switching tools, or clicking away
//! commits: one `text.create` for new text or one `text.set_text` for an edit
//! (one undo step); Esc cancels (AE). Empty new text creates nothing. Layer > New > Text (E) starts editing through
//! [`crate::tools::ToolState::edit_text_request`].

use crate::render::text_preview::Preview;
use bae_anim::EvaluatedComp;
use bae_anim::glam::{DMat4, DVec2, DVec3};
use bae_model::{LineOrientation, PrimPath, TextDocument};
mod field;
use bae_motion::query::{self, CompInfo};
use bae_motion::text::{DEFAULT_SIZE, TextReplacement};
use bae_ui::PanelContext;
use egui::{
    Color32, FontId, Id, Key, Painter, PointerButton, Pos2, Rect, Response, Stroke, Ui, vec2,
};
use serde_json::json;

use crate::render::View;
use crate::session::{Pending, SharedSession};
use crate::tools::Tool;

/// Text being typed or edited in the viewer.
pub(crate) struct Editing {
    comp: PrimPath,
    /// The text layer being edited; `None` for new text.
    pub(crate) layer: Option<PrimPath>,
    /// Layer space → comp space (new text: the origin is the click / box corner).
    to_comp: DMat4,
    /// Paragraph box in layer space (top-left, size).
    text_box: Option<([f64; 2], [f64; 2])>,
    pub(crate) buffer: String,
    original: String,
    edits: Vec<TextReplacement>,
    selection: Option<std::ops::Range<usize>>,
    /// Where the insertion point is, or where the selection starts.
    caret: usize,
    drag_end: Option<Pos2>,
    source_cursors: Option<(usize, usize)>,
    tool: Tool,
    orientation: LineOrientation,
    /// The typed text laid out (and, for new text, rasterized).
    preview: Option<std::sync::Arc<Preview>>,
    /// What the preview was last built from: the template document, the
    /// text, the screen scale (rebuilt only when one changes).
    preview_key: Option<(Option<TextDocument>, String, f32)>,
    font_size: f64,
    align: egui::Align,
    /// Focus was requested / the field had it (losing it commits).
    focused_once: bool,
    /// Where an existing text was clicked: the caret goes there (screen).
    caret_at: Option<Pos2>,
    /// The viewer was clicked outside the field: take the focus back.
    refocus: bool,
}

/// Type tool state of the viewer.
#[derive(Default)]
pub(crate) struct TypeState {
    pub(crate) editing: Option<Editing>,
    /// A press waiting for its release (screen position, the text layer under
    /// it): a click edits that layer or starts point text, a drag makes a
    /// paragraph box. Editing starts on release so the field keeps its focus.
    press: Option<(Pos2, Option<PrimPath>)>,
    hit_layout: Option<bae_text::TextLayout>,
    /// A drag moving the text being edited (AE: the Type tool away from the
    /// text, or with Cmd/Ctrl).
    moving: Option<Move>,
    /// A drag of a paragraph box handle: which one, the box when it started.
    box_drag: Option<(usize, TextBox)>,
}

/// A paragraph box in layer pixels: top-left corner, size.
type TextBox = ([f64; 2], [f64; 2]);

/// The box's handles: corners and edge middles clockwise from the top left.
fn box_handles((p, s): TextBox) -> [[f64; 2]; 8] {
    let (x0, y0, x1, y1) = (p[0], p[1], p[0] + s[0], p[1] + s[1]);
    let (xm, ym) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    [
        [x0, y0],
        [xm, y0],
        [x1, y0],
        [x1, ym],
        [x1, y1],
        [xm, y1],
        [x0, y1],
        [x0, ym],
    ]
}

/// `start` with handle `h` dragged to `q` (layer pixels), AE's way: the
/// opposite side stays (`center`: the middle stays, both sides move);
/// `proportional` keeps the width to height ratio.
fn resized(start: TextBox, h: usize, q: [f64; 2], proportional: bool, center: bool) -> TextBox {
    let ([x0, y0], [w0, h0]) = start;
    let c = [x0 + w0 / 2.0, y0 + h0 / 2.0];
    // Per axis: whether the handle moves its low or high side.
    let sides = [
        (matches!(h, 0 | 6 | 7), matches!(h, 2..=4)),
        (matches!(h, 0..=2), matches!(h, 4..=6)),
    ];
    let lo = [x0, y0];
    let size0 = [w0, h0];
    let mut size = size0;
    for axis in 0..2 {
        let (low, high) = sides[axis];
        let m = q[axis];
        size[axis] = if center && (low || high) {
            2.0 * (m - c[axis]).abs()
        } else if low {
            lo[axis] + size0[axis] - m
        } else if high {
            m - lo[axis]
        } else {
            size0[axis]
        }
        .max(1.0);
    }
    if proportional {
        let k = [size[0] / size0[0].max(1e-9), size[1] / size0[1].max(1e-9)];
        let k = match (sides[0].0 || sides[0].1, sides[1].0 || sides[1].1) {
            (true, true) => k[0].max(k[1]),
            (true, false) => k[0],
            _ => k[1],
        };
        size = [size0[0] * k, size0[1] * k];
    }
    let mut pos = lo;
    for axis in 0..2 {
        let (low, high) = sides[axis];
        pos[axis] = if center || !(low || high) {
            c[axis] - size[axis] / 2.0
        } else if low {
            lo[axis] + size0[axis] - size[axis]
        } else {
            lo[axis]
        };
    }
    (pos, size)
}

struct Move {
    origin: Pos2,
    /// The field's placement when it started.
    to_comp: DMat4,
    /// The edited layer's move (none for new text).
    layer: Option<super::transform::TransformDrag>,
}

impl TypeState {
    /// The layer whose text is being edited (the viewer hides its rendering).
    pub(crate) fn edited_layer(&self) -> Option<&PrimPath> {
        self.editing.as_ref().and_then(|e| e.layer.as_ref())
    }

    /// The edited layer being moved, for the picture.
    pub(crate) fn move_drag(&self) -> Option<&super::transform::TransformDrag> {
        self.moving.as_ref()?.layer.as_ref()
    }
}

fn text_id() -> Id {
    Id::new("bae.viewer.type_tool")
}

fn text_align(doc: &bae_model::TextDocument) -> egui::Align {
    match doc.paragraph.justification.as_str() {
        "center" | "justify_last_center" => egui::Align::Center,
        "right" | "justify_last_right" => egui::Align::Max,
        _ => egui::Align::Min,
    }
}

/// Start editing an existing text layer.
fn edit_layer(
    comp: &EvaluatedComp,
    info: &CompInfo,
    layer: &PrimPath,
    caret_at: Option<Pos2>,
    tool: Tool,
) -> Option<Editing> {
    let l = comp.layer(layer)?;
    let doc = l.text.as_ref()?;
    let text_box = doc
        .box_size
        .map(|s| (doc.box_position.unwrap_or([0.0, 0.0]), s));
    Some(Editing {
        comp: info.path.clone(),
        layer: Some(layer.clone()),
        to_comp: l.world_matrix,
        text_box,
        buffer: doc.text.clone(),
        original: doc.text.clone(),
        edits: vec![],
        selection: None,
        caret: 0,
        drag_end: None,
        source_cursors: None,
        tool,
        orientation: doc.line_orientation,
        preview: None,
        preview_key: None,
        font_size: doc.style.font_size,
        align: text_align(doc),
        focused_once: false,
        caret_at,
        refocus: false,
    })
}

fn new_text(
    info: &CompInfo,
    origin: DVec2,
    text_box: Option<[f64; 2]>,
    defaults: Option<&bae_model::TextDocument>,
    tool: Tool,
) -> Editing {
    // The Character panel's settings for new text (AE), else the defaults.
    let font_size = defaults.map_or(DEFAULT_SIZE, |d| d.style.font_size);
    Editing {
        comp: info.path.clone(),
        layer: None,
        to_comp: DMat4::from_translation(DVec3::new(origin.x, origin.y, 0.0)),
        text_box: text_box.map(|s| ([0.0, 0.0], s)),
        buffer: String::new(),
        original: String::new(),
        edits: vec![],
        selection: None,
        caret: 0,
        drag_end: None,
        source_cursors: None,
        tool,
        orientation: if tool == Tool::TypeVertical {
            LineOrientation::Vertical
        } else {
            LineOrientation::Horizontal
        },
        preview: None,
        preview_key: None,
        font_size,
        align: defaults.map_or(egui::Align::Min, text_align),
        focused_once: false,
        caret_at: None,
        refocus: false,
    }
}

impl Editing {
    /// Points per layer pixel on screen.
    fn scale(&self, view: &View) -> f32 {
        let x = self.to_comp.transform_vector3(DVec3::X);
        (x.length() as f32) * view.scale
    }

    fn screen(&self, view: &View, p: [f64; 2]) -> Pos2 {
        let w = self.to_comp.transform_point3(DVec3::new(p[0], p[1], 0.0));
        view.to_screen(DVec2::new(w.x, w.y))
    }

    /// The paragraph box handle under `pos`, if any.
    fn handle_at(&self, view: &View, pos: Pos2) -> Option<(usize, TextBox)> {
        let b = self.text_box?;
        box_handles(b)
            .iter()
            .position(|h| self.screen(view, *h).distance(pos) <= 6.0)
            .map(|i| (i, b))
    }

    /// A screen point in layer pixels.
    fn to_layer(&self, view: &View, pos: Pos2) -> [f64; 2] {
        let p = self
            .to_comp
            .inverse()
            .transform_point3(view.to_comp(pos).extend(0.0));
        [p.x, p.y]
    }

    /// The text on screen: its box, else its laid out characters (with a
    /// little room); the Type tool moves the layer away from it (AE).
    fn bounds(&self, view: &View) -> Option<Rect> {
        if let Some((pos, b)) = self.text_box {
            return Some(Rect::from_two_pos(
                self.screen(view, pos),
                self.screen(view, [pos[0] + b[0], pos[1] + b[1]]),
            ));
        }
        let layout = &self.preview.as_ref()?.layout;
        let points = layout.chars.iter().flat_map(|c| {
            let [a, b] = layout.caret_edge(c, false);
            let [d, e] = layout.caret_edge(c, true);
            [a, b, d, e]
        });
        let r = points
            .map(|p| self.screen(view, [p.x, p.y]))
            .fold(Rect::NOTHING, |r, p| r.union(Rect::from_pos(p)));
        r.is_positive().then(|| r.expand(4.0))
    }

    /// Where the text field goes on screen.
    fn rect(&self, view: &View, area: Rect) -> Rect {
        let s = self.scale(view);
        let size = (self.font_size as f32 * s).max(4.0);
        if self.orientation == LineOrientation::Vertical {
            return self.vertical_field(view);
        }
        match self.text_box {
            Some((pos, b)) => {
                let a = self.screen(view, pos);
                Rect::from_min_size(
                    a,
                    vec2((b[0] as f32 * s).max(8.0), (b[1] as f32 * s).max(size)),
                )
            }
            None => {
                // The first baseline starts at the layer origin.
                let o = self.screen(view, [0.0, 0.0]);
                let lines = self.buffer.lines().count().max(1) as f32 + 1.0;
                let top = o.y - size * 0.8;
                let (left, right) = match self.align {
                    egui::Align::Min => (o.x, area.right().max(o.x + 40.)),
                    egui::Align::Max => (area.left().min(o.x - 40.), o.x),
                    egui::Align::Center => {
                        let half = (o.x - area.left()).max(area.right() - o.x).max(40.);
                        (o.x - half, o.x + half)
                    }
                };
                Rect::from_min_max(
                    egui::pos2(left, top),
                    egui::pos2(right, top + size * 1.25 * lines),
                )
            }
        }
    }

    fn commit(self, cx: &mut PanelContext<'_>, session: &SharedSession) {
        let stage = cx.stage;
        match &self.layer {
            Some(layer) => {
                if (!self.edits.is_empty() || self.buffer != self.original) && stage.has_prim(layer)
                {
                    let time = session.lock().time(&self.comp);
                    cx.invoke_with(
                        "text.set_text",
                        json!({"layer": layer, "text": self.buffer, "edits":self.edits,
                               "time": query::to_key_time(stage, layer, time)}),
                    );
                    // The typed text stays on screen until the command ran.
                    field::end_preview(session, Some(stage.revision()));
                } else {
                    field::end_preview(session, None);
                }
            }
            None => {
                let corner = self.text_box.map_or([0.0; 2], |(p, _)| p);
                let origin = self
                    .to_comp
                    .transform_point3(DVec3::new(corner[0], corner[1], 0.0));
                let folder = query::layers_folder(&self.comp);
                // AE names a text layer after its text.
                let name = self
                    .buffer
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                let name = if name.is_empty() {
                    // AE keeps a new text layer even without text.
                    bae_motion::names::localized("<empty text layer>").to_owned()
                } else {
                    name
                };
                let index = {
                    let s = session.lock();
                    let layers = query::comp_layers(stage, &self.comp);
                    s.selected_layers
                        .iter()
                        .filter_map(|l| layers.iter().position(|x| x == l))
                        .min()
                        .unwrap_or(0)
                };
                let mut params = json!({
                    "comp": self.comp, "text": self.buffer, "name": name,
                    "position": [origin.x, origin.y], "index": index, "line_orientation": self.orientation,
                });
                if let Some((_, b)) = self.text_box {
                    params["box_size"] = json!(b);
                }
                if let Some(info) = query::comp_info(stage, &self.comp) {
                    crate::prefs::apply_layer_defaults(
                        cx.resources,
                        session,
                        &info,
                        bae_model::LayerKind::Text,
                        &mut params,
                    );
                }
                // The Character and Paragraph panels' settings for new text.
                if let Some(d) = session.lock().text_defaults.clone() {
                    params["style"] = json!(d.style);
                    params["paragraph"] = json!(d.paragraph);
                }
                cx.invoke_with("text.create", params);
                if let Ok(path) = folder.child(&query::unique_child_name(stage, &folder, &name)) {
                    let mut s = session.lock();
                    if let Some(range) = self.selection {
                        s.text_selection = Some((path.clone(), s.time(&self.comp), range));
                    }
                    s.expect(Pending::Layer(path.clone()));
                    s.reserve_name(path, name);
                }
            }
        }
    }
}

/// The text layer under `pos`: on one of its laid out lines (any of its
/// characters, wide CJK ones too, [`on_line`]), else, while the fonts are
/// busy, the topmost layer there if it is text.
fn hit_text(
    stage: &bae_model::Stage,
    comp: &EvaluatedComp,
    view: &View,
    pos: Pos2,
    hit_layout: &mut Option<bae_text::TextLayout>,
) -> Option<PrimPath> {
    let top = super::select_tool::hit_layer(stage, comp, view, pos);
    let comp_point = view.to_comp(pos).extend(0.);
    for l in comp.layers.iter() {
        if let Some(doc) = l.text.as_deref()
            && l.visible
            && !l.switches.guide
            && !query::is_locked(stage, &l.path)
            && let Some(layout) = crate::ae_panels::character::hit_layout(doc)
        {
            let p = l.world_matrix.inverse().transform_point3(comp_point);
            if layout
                .lines
                .iter()
                .any(|line| on_line(doc, &layout, line, [p.x, p.y]))
            {
                *hit_layout = Some(layout);
                return Some(l.path.clone());
            }
            // AE: off its lines (in its paragraph box too) the click starts
            // new text, unless the layer hides those below.
            if top.as_ref() == Some(&l.path) {
                return None;
            }
            continue;
        }
        if top.as_ref() == Some(&l.path) {
            return l.text.is_some().then(|| l.path.clone());
        }
    }
    None
}

/// Whether the Type tool's click at `p` (layer pixels) is on `line`, as AE
/// 26.2.1 hit-tests a row (72 px Arial, measured): from the fonts' ascent above
/// the baseline (0.83 em edits, 0.97 em starts new text) to 0.3 em below it
/// (0.28 em edits, 0.35 em does not), and up to 0.2 em past either end (0.11
/// em past the last character's advance edits, 0.26 em does not). A column of
/// vertical text: its laid out rectangle.
fn on_line(
    doc: &TextDocument,
    layout: &bae_text::TextLayout,
    line: &bae_text::TextLine,
    p: [f64; 2],
) -> bool {
    if layout.orientation == LineOrientation::Vertical {
        return layout.line_rect(line).contains((p[0], p[1]));
    }
    let em = layout
        .chars
        .get(line.chars.start)
        .map_or(doc.style.font_size, |c| {
            doc.style_at(c.source.start).font_size
        });
    let reach = 0.2 * em;
    (line.x - reach..=line.x + line.width + reach).contains(&p[0])
        && (line.baseline - line.ascent..=line.baseline + line.descent.max(0.3 * em))
            .contains(&p[1])
}

/// The editor reports exact replacements, including repeated identical letters.
struct EditBuffer<'a> {
    text: &'a mut String,
    edits: &'a mut Vec<TextReplacement>,
    deleted: bool,
}

impl egui::TextBuffer for EditBuffer<'_> {
    fn is_mutable(&self) -> bool {
        true
    }
    fn as_str(&self) -> &str {
        self.text
    }
    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<EditBuffer<'static>>()
    }
    fn insert_text(&mut self, text: &str, at: egui::text::CharIndex) -> usize {
        let n = self.text.insert_text(text, at);
        if self.deleted
            && let Some(edit) = self.edits.last_mut()
            && edit.range.start == at.0
        {
            edit.text.push_str(text);
        } else {
            self.edits.push(TextReplacement {
                range: at.0..at.0,
                text: text.into(),
            });
        }
        self.deleted = false;
        n
    }
    fn delete_char_range(&mut self, range: std::ops::Range<egui::text::CharIndex>) {
        if !range.is_empty() {
            self.edits.push(TextReplacement {
                range: range.start.0..range.end.0,
                text: String::new(),
            });
            self.text.delete_char_range(range);
            self.deleted = true;
        }
    }
    /// Undo and redo hand over the whole text: record only the part between
    /// the common prefix and suffix (like `TextDocument::set_text`), so the
    /// untouched characters keep their styles.
    fn replace_with(&mut self, text: &str) {
        let old: Vec<char> = self.text.chars().collect();
        let new: Vec<char> = text.chars().collect();
        let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let suffix = old[prefix..]
            .iter()
            .rev()
            .zip(new[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        if prefix == old.len() && prefix == new.len() {
            return;
        }
        self.edits.push(TextReplacement {
            range: prefix..old.len() - suffix,
            text: new[prefix..new.len() - suffix].iter().collect(),
        });
        text.clone_into(self.text);
        self.deleted = false;
    }
}

/// Type tool input and the text field for one viewer frame.
#[allow(clippy::too_many_arguments)]
pub(super) fn frame(
    state: &mut TypeState,
    ui: &mut Ui,
    resp: &Response,
    area: Rect,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    info: &CompInfo,
    comp: &EvaluatedComp,
    view: &View,
    tool: Tool,
    painter: &Painter,
) -> Option<egui::CursorIcon> {
    let tools = crate::tools::shared(cx.resources);
    // Layer > New > Text and the like: edit this layer now.
    let (request, select_all) = {
        let mut t = tools.lock();
        (
            t.edit_text_request.take(),
            std::mem::take(&mut t.edit_text_select_all),
        )
    };
    let request_started = request.is_some();
    if let Some(layer) = request {
        if let Some(e) = state.editing.take() {
            e.commit(cx, session);
        }
        let direction = comp
            .layer(&layer)
            .and_then(|l| l.text.as_ref())
            .map(|d| d.line_orientation);
        let requested_tool = if direction == Some(LineOrientation::Vertical) {
            Tool::TypeVertical
        } else {
            Tool::TypeHorizontal
        };
        if let Some(mut e) = edit_layer(comp, info, &layer, None, requested_tool) {
            if select_all {
                e.source_cursors = Some((0, e.buffer.chars().count()));
            }
            tools.lock().set(requested_tool);
            session.lock().selected_layers = vec![layer];
            state.editing = Some(e);
        }
    }
    let current = tools.lock().current();
    if !current.is_type() || request_started {
        session.lock().no_text_selection();
    }
    if state.editing.is_none() {
        session.lock().text_paste = None;
    }
    // Switching tools or comps commits.
    if state
        .editing
        .as_ref()
        .is_some_and(|e| current != e.tool || e.comp != info.path)
    {
        let e = state.editing.take().expect("checked above");
        if e.comp == info.path {
            e.commit(cx, session);
        }
    }
    if let Some(e) = &state.editing
        && let Some(layer) = &e.layer
        && !cx.stage.has_prim(layer)
    {
        state.editing = None;
        field::end_preview(session, None);
    }

    let field = state.editing.as_ref().map(|e| e.rect(view, area));
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    let press_pos = ui.input(|i| i.pointer.press_origin());
    // While editing, the (invisible) field lies over the viewer.
    if tool.is_type()
        && pressed
        && (resp.hovered() || state.editing.is_some() && resp.contains_pointer())
        && let Some(pos) = press_pos
    {
        let inside = field.is_some_and(|r| r.contains(pos));
        // While editing, a click elsewhere in the viewer keeps editing (AE 26:
        // Esc, switching tools or Cmd/Ctrl+Enter commit).
        let command = ui.input(|i| i.modifiers.command);
        let on_text = state
            .editing
            .as_ref()
            .and_then(|e| e.bounds(view))
            .map_or(inside, |r| r.contains(pos));
        let handle = state.editing.as_ref().and_then(|e| e.handle_at(view, pos));
        match state.editing.as_mut() {
            // AE: a paragraph box handle resizes the box.
            Some(e) if handle.is_some() => {
                e.refocus = true;
                state.box_drag = handle;
            }
            // AE: away from the text, or with Cmd/Ctrl, the Type tool moves
            // the layer and editing goes on.
            Some(e) if !on_text || command => {
                e.refocus = true;
                let start = view.to_comp(pos);
                state.moving = Some(Move {
                    origin: pos,
                    to_comp: e.to_comp,
                    layer: e.layer.as_ref().map(|l| {
                        super::transform::TransformDrag::new(
                            cx.stage,
                            comp,
                            std::slice::from_ref(l),
                            super::transform::Kind::Move { start },
                        )
                    }),
                });
            }
            Some(_) => {}
            None => {
                session.lock().no_text_selection();
                // AE: Shift-click makes new text, also over a text layer.
                let hit = if ui.input(|i| i.modifiers.shift) {
                    None
                } else {
                    hit_text(cx.stage, comp, view, pos, &mut state.hit_layout)
                };
                state.press = Some((pos, hit));
            }
        }
    }
    if let Some((origin, hit)) = state.press.clone() {
        let pointer = resp
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.latest_pos()));
        let down = ui.input(|i| i.pointer.primary_down());
        let dragged = hit.is_none() && pointer.is_some_and(|p| p.distance(origin) > 3.0);
        if let Some(p) = pointer
            && dragged
        {
            painter.rect_stroke(
                Rect::from_two_pos(origin, p),
                0.0,
                Stroke::new(1.0, Color32::from_gray(210)),
                egui::StrokeKind::Middle,
            );
        }
        if !down || resp.clicked_by(PointerButton::Primary) || resp.drag_stopped() {
            state.press = None;
            let hit_layout = state.hit_layout.take();
            let a = view.to_comp(origin);
            state.editing = match hit {
                Some(layer) => {
                    session.lock().selected_layers = vec![layer.clone()];
                    edit_layer(comp, info, &layer, Some(origin), tool).map(|mut e| {
                        e.drag_end = pointer.filter(|p| p.distance(origin) > 3.);
                        if let Some(layout) = hit_layout {
                            let inverse = e.to_comp.inverse();
                            let at = |pos| {
                                let p = inverse.transform_point3(view.to_comp(pos).extend(0.));
                                layout.cursor_at(p.x, p.y)
                            };
                            e.source_cursors = at(origin).zip(at(e.drag_end.unwrap_or(origin)));
                        }
                        e
                    })
                }
                None => {
                    let defaults = session.lock().text_defaults.clone();
                    Some(match pointer.filter(|_| dragged) {
                        Some(p) => {
                            let b = view.to_comp(p);
                            // AE: Alt/Option draws the box around the press.
                            let (lo, hi) = if ui.input(|i| i.modifiers.alt) {
                                let half = (b - a).abs();
                                (a - half, a + half)
                            } else {
                                (a.min(b), a.max(b))
                            };
                            new_text(
                                info,
                                lo,
                                Some([hi.x - lo.x, hi.y - lo.y]),
                                defaults.as_ref(),
                                tool,
                            )
                        }
                        None => new_text(info, a, None, defaults.as_ref(), tool),
                    })
                }
            };
        }
    }

    // The text field.
    let Some(e) = state.editing.as_mut() else {
        state.moving = None;
        state.box_drag = None;
        return None;
    };
    if let Some((h, start)) = state.box_drag {
        let (shift, command, down) = ui.input(|i| {
            (
                i.modifiers.shift,
                i.modifiers.command,
                i.pointer.primary_down(),
            )
        });
        if let Some(p) = resp
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.latest_pos()))
        {
            let b = resized(start, h, e.to_layer(view, p), shift, command);
            if e.text_box != Some(b) {
                e.text_box = Some(b);
                // The text reflows.
                e.preview_key = None;
            }
        }
        if !down {
            state.box_drag = None;
            if let (Some(layer), Some((position, size))) = (&e.layer, e.text_box)
                && e.text_box != Some(start)
            {
                cx.invoke_with(
                    "text.set_box",
                    json!({ "layer": layer, "position": position, "size": size }),
                );
            }
        }
    }
    if let Some(m) = state.moving.as_mut() {
        if let Some(p) = resp
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.latest_pos()))
        {
            let at = view.to_comp(p);
            let d = at - view.to_comp(m.origin);
            e.to_comp = DMat4::from_translation(d.extend(0.0)) * m.to_comp;
            if let Some(t) = m.layer.as_mut() {
                t.update(at, ui.input(|i| i.modifiers.shift), None);
            }
        }
        if !ui.input(|i| i.pointer.primary_down())
            && let Some(Move { layer: Some(t), .. }) = state.moving.take()
            && t.changed()
        {
            let time = session.lock().time(&info.path);
            let edits = t.commit(cx.stage, time);
            if !edits.is_empty() {
                cx.invoke_with("attr.set_many", json!({ "edits": edits }));
            }
        }
    }
    let rect = e.rect(view, area);
    if let Some((pos, b)) = e.text_box {
        let corners = [
            e.screen(view, pos),
            e.screen(view, [pos[0] + b[0], pos[1]]),
            e.screen(view, [pos[0] + b[0], pos[1] + b[1]]),
            e.screen(view, [pos[0], pos[1] + b[1]]),
        ];
        painter.add(egui::Shape::closed_line(
            corners.to_vec(),
            Stroke::new(1.0, Color32::from_gray(160)),
        ));
        for h in box_handles((pos, b)) {
            let r = Rect::from_center_size(e.screen(view, h), vec2(5.0, 5.0));
            painter.rect_filled(r, 0.0, Color32::from_gray(30));
            painter.rect_stroke(
                r,
                0.0,
                Stroke::new(1.0, Color32::from_gray(160)),
                egui::StrokeKind::Inside,
            );
        }
    }
    // Edit ▸ Paste Text and Match Formatting: the clipboard's plain text typed
    // at the insertion point takes the formatting there (AE 25+).
    let paste = session.lock().text_paste.take();
    if let Some(text) = paste
        && ui.memory(|m| m.has_focus(text_id()))
    {
        ui.input_mut(|i| i.events.push(egui::Event::Paste(text)));
    }
    // Read before the field sees the keys (it would type the Enter).
    // Cmd/Ctrl+Return or the numpad Enter commits (AE: TextCommit).
    let (escape, commit_key) = ui.input_mut(|i| {
        (
            i.key_pressed(Key::Escape),
            i.consume_key(egui::Modifiers::COMMAND, Key::Enter)
                || bae_ui::keymap::consume_pad_enter(i, egui::Modifiers::NONE),
        )
    });
    // AE: Shift+Return in paragraph text breaks the line without starting a
    // paragraph (a soft return, U+0003 as in AE's text).
    if e.text_box.is_some()
        && ui.memory(|m| m.has_focus(text_id()))
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, Key::Enter))
    {
        ui.input_mut(|i| i.events.push(egui::Event::Text("\u{3}".into())));
    }
    // Character panel menu ▸ Use Smart Quotes (on by default, as in AE):
    // typed straight quotes become curly ones.
    if !session.lock().straight_quotes && ui.memory(|m| m.has_focus(text_id())) {
        let caret = egui::text_edit::TextEditState::load(ui.ctx(), text_id())
            .and_then(|s| s.cursor.char_range())
            .map_or_else(
                || e.buffer.chars().count(),
                |r| usize::from(r.primary.index.min(r.secondary.index)),
            );
        let mut prior = caret.checked_sub(1).and_then(|i| e.buffer.chars().nth(i));
        ui.input_mut(|i| {
            for event in &mut i.events {
                if let egui::Event::Text(txt) = event {
                    if txt == "\"" || txt == "'" {
                        *txt = smart_quote(txt == "\"", prior).into();
                    }
                    prior = txt.chars().last().or(prior);
                }
            }
        });
    }
    let size = (e.font_size as f32 * e.scale(view)).max(4.0);
    // The layer's stored Source Text (what the viewer evaluates carries the
    // edit itself).
    let stored = e.layer.as_ref().and_then(|layer| {
        let time = query::to_key_time(cx.stage, layer, session.lock().time(&e.comp));
        match query::sample_attr(cx.stage, layer, bae_motion::text::SOURCE, time) {
            Some(bae_model::Value::TextDocument(doc)) => Some(*doc),
            _ => None,
        }
    });
    let template = stored.as_ref();
    // Copying or cutting characters copies their formatting too (Edit ▸ Paste
    // Text Formatting Only).
    if let (Some(range), Some(doc)) = (e.selection.clone(), template)
        && ui.input(|i| {
            i.events
                .iter()
                .any(|ev| matches!(ev, egui::Event::Copy | egui::Event::Cut))
        })
    {
        session.lock().text_format_clipboard = Some((
            doc.style_at(range.start).clone(),
            doc.paragraph_at(range.start).clone(),
        ));
    }
    // New text starts from the Character panel's settings (cloned only then).
    let defaults = if template.is_none() {
        session.lock().text_defaults.clone()
    } else {
        None
    };
    let screen_scale = e.scale(view) * ui.ctx().pixels_per_point();
    e.update_preview(
        template.or(defaults.as_ref()),
        painter,
        session,
        screen_scale,
    );
    e.navigation(ui);
    // The field only takes the keys and the input method: it draws nothing.
    let mut layouter = |ui: &Ui, buffer: &dyn egui::TextBuffer, _width: f32| {
        let job = egui::text::LayoutJob::simple(
            buffer.as_str().to_owned(),
            FontId::proportional(size),
            Color32::WHITE,
            f32::INFINITY,
        );
        ui.painter().layout_job(job)
    };
    let mut buffer = EditBuffer {
        text: &mut e.buffer,
        edits: &mut e.edits,
        deleted: false,
    };
    let before =
        egui::TextEdit::load_state(ui.ctx(), text_id()).and_then(|s| s.cursor.char_range());
    let edit = egui::TextEdit::multiline(&mut buffer)
        .id(text_id())
        .frame(egui::Frame::NONE)
        .layouter(&mut layouter)
        .desired_width(rect.width())
        .desired_rows(1)
        .margin(egui::Margin::ZERO)
        .min_size(rect.size());
    let shown = ui
        .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.set_opacity(0.);
            edit.show(ui)
        })
        .inner;
    let out = shown.response.response.clone();
    if !e.focused_once {
        out.request_focus();
        e.focused_once = true;
    }
    // AE puts the insertion point where the text was clicked (otherwise at
    // the end).
    let initial = e.initial_cursor(view);
    let initial = e
        .source_cursors
        .take()
        .map(|(a, b)| {
            egui::text::CCursorRange::two(egui::text::CCursor::new(a), egui::text::CCursor::new(b))
        })
        .or(initial);
    // A move or a box resize keeps the selection.
    let pointer_cursors = if state.moving.is_some() || state.box_drag.is_some() {
        before
    } else if e.focused_once {
        e.pointer_drag(ui, view, rect, before)
    } else {
        None
    };
    let initial = pointer_cursors.or(initial);
    let cursor = initial.or(shown.cursor_range);
    if initial.is_some() || (cursor.is_none() && out.has_focus()) {
        let mut state = shown.state;
        state.cursor.set_char_range(cursor.or_else(|| {
            Some(egui::text::CCursorRange::one(egui::text::CCursor::new(
                e.buffer.chars().count(),
            )))
        }));
        state.store(ui.ctx(), text_id());
    }
    if (out.has_focus() || initial.is_some())
        && let Some(cursor) = cursor
    {
        let [a, b] = cursor.sorted_cursors();
        e.selection = (a.index != b.index).then_some(a.index.0..b.index.0);
        e.caret = a.index.0;
        if let Some(layer) = &e.layer {
            let mut s = session.lock();
            let time = s.active_time();
            s.text_selection = (e.selection.clone()).map(|range| (layer.clone(), time, range));
            s.text_caret = (e.selection.is_none()).then(|| (layer.clone(), time, e.caret));
        }
    }
    if out.changed() {
        e.update_preview(
            template.or(defaults.as_ref()),
            painter,
            session,
            screen_scale,
        );
    }
    // New text becomes a text layer: AE's red label.
    let label = e.layer.as_ref().map_or(bae_ui::theme::label_color(1), |l| {
        super::layer_label_color(cx.stage, l)
    });
    e.paint_field(ui, painter, view, cursor, label);
    // A press in the viewer that keeps editing holds the keyboard until it is
    // released, also when the text never lost it (a Cmd-click, a click beside
    // the text). Held longer, the keyboard came back here from the next field
    // it went to (an accessibility press on the font size, #1180).
    let refocus = e.refocus;
    if !ui.input(|i| i.pointer.any_down()) {
        e.refocus = false;
    }
    if refocus && !escape && !commit_key && !out.has_focus() {
        // Clicked elsewhere in the viewer: keep typing.
        out.request_focus();
    } else if escape {
        session.lock().no_text_selection();
        // Esc cancels (AE): new text is not created, edits are dropped (#573).
        state.editing = None;
        field::end_preview(session, None);
    } else if commit_key || (out.lost_focus() && !out.has_focus()) {
        let mut e = state.editing.take().expect("editing");
        if commit_key && e.buffer.ends_with('\n') {
            // The Enter of Cmd/Ctrl+Enter is not part of the text.
            let n = e.buffer.chars().count();
            e.buffer.pop();
            e.edits.push(TextReplacement {
                range: n - 1..n,
                text: String::new(),
            });
        }
        if commit_key {
            session.lock().no_text_selection();
            e.selection = None;
        }
        e.commit(cx, session);
    }
    // Over a box handle: the resize pointer.
    let handle = state.box_drag.map(|(h, _)| h).or_else(|| {
        let e = state.editing.as_ref()?;
        e.handle_at(view, resp.hover_pos()?).map(|(h, _)| h)
    });
    if let Some(h) = handle {
        return Some(match h {
            0 | 4 => egui::CursorIcon::ResizeNwSe,
            2 | 6 => egui::CursorIcon::ResizeNeSw,
            1 | 5 => egui::CursorIcon::ResizeVertical,
            _ => egui::CursorIcon::ResizeHorizontal,
        });
    }
    // Away from the text (or with Cmd/Ctrl) the pointer moves the layer.
    let command = ui.input(|i| i.modifiers.command);
    let away = state.editing.as_ref().is_some_and(|e| {
        resp.hover_pos()
            .is_some_and(|p| command || !e.bounds(view).unwrap_or(e.rect(view, area)).contains(p))
    });
    (away || state.moving.is_some()).then_some(egui::CursorIcon::Move)
}

#[cfg(test)]
mod replace_tests {
    use super::*;
    use egui::TextBuffer as _;

    #[test]
    fn undo_replacements_keep_the_unchanged_characters() {
        let mut text = String::from("Hello brave world");
        let mut edits = Vec::new();
        let mut buffer = EditBuffer {
            text: &mut text,
            edits: &mut edits,
            deleted: false,
        };
        // What egui's undo hands over: the whole earlier text.
        buffer.replace_with("Hello world");
        assert_eq!(text, "Hello world");
        assert_eq!(edits.len(), 1);
        assert_eq!(
            (edits[0].range.clone(), edits[0].text.as_str()),
            (6..12, "")
        );
    }
}

/// The curly quote for a typed straight one: opening after a space, an
/// opening bracket or at the start, else closing.
fn smart_quote(double: bool, prior: Option<char>) -> &'static str {
    let opening = prior.is_none_or(|c| {
        c.is_whitespace() || matches!(c, '(' | '[' | '{' | '\u{2014}' | '\u{201c}' | '\u{2018}')
    });
    match (double, opening) {
        (true, true) => "\u{201c}",
        (true, false) => "\u{201d}",
        (false, true) => "\u{2018}",
        (false, false) => "\u{2019}",
    }
}

#[cfg(test)]
mod smart_quote_tests {
    #[test]
    fn quotes_open_after_spaces_and_brackets_and_close_after_text() {
        assert_eq!(super::smart_quote(true, None), "\u{201c}");
        assert_eq!(super::smart_quote(true, Some('a')), "\u{201d}");
        assert_eq!(super::smart_quote(false, Some('(')), "\u{2018}");
        assert_eq!(super::smart_quote(false, Some('t')), "\u{2019}");
    }
}

/// AE's text shortcuts while editing (`TextLayerUI`): the selected
/// characters' formatting, or for alignment, justification and the
/// composer every paragraph, of the text layer being edited, as one
/// `text.set_style`. Typing so far is committed first so the change lands on
/// the text as shown.
pub(crate) const TEXT_ACTIONS: &[&str] = &[
    "motion.tool.text_align_left",
    "motion.tool.text_align_center",
    "motion.tool.text_align_right",
    "motion.tool.text_justify_left",
    "motion.tool.text_justify_right",
    "motion.tool.text_justify_all",
    "motion.tool.text_all_caps",
    "motion.tool.text_small_caps",
    "motion.tool.text_auto_leading",
    "motion.tool.text_increase_font_size",
    "motion.tool.text_increase_font_size_a_lot",
    "motion.tool.text_decrease_font_size",
    "motion.tool.text_decrease_font_size_a_lot",
    "motion.tool.text_increase_leading",
    "motion.tool.text_increase_leading_a_lot",
    "motion.tool.text_decrease_leading",
    "motion.tool.text_decrease_leading_a_lot",
    "motion.tool.text_increase_baseline_shift",
    "motion.tool.text_increase_baseline_shift_a_lot",
    "motion.tool.text_decrease_baseline_shift",
    "motion.tool.text_decrease_baseline_shift_a_lot",
    "motion.tool.text_increase_kerning",
    "motion.tool.text_increase_kerning_a_lot",
    "motion.tool.text_decrease_kerning",
    "motion.tool.text_decrease_kerning_a_lot",
    "motion.tool.text_reset_tracking",
    "motion.tool.text_reset_horizontal_scale",
    "motion.tool.text_reset_vertical_scale",
    "motion.tool.text_super_script",
    "motion.tool.text_sub_script",
    "motion.tool.text_toggle_composer",
];

impl TypeState {
    /// Whether text is being typed or edited (the viewer's shortcut scope is
    /// then AE's text editing one).
    pub(crate) fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    /// Runs one of [`TEXT_ACTIONS`] on the text being edited.
    pub(crate) fn format(
        &mut self,
        action: &str,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
    ) -> bool {
        let Some(e) = self.editing.as_mut() else {
            return false;
        };
        // New text has no layer yet to format.
        let Some(layer) = e.layer.clone() else {
            return true;
        };
        let stage = cx.stage;
        let time = session.lock().time(&e.comp);
        let key_time = query::to_key_time(stage, &layer, time);
        if (!e.edits.is_empty() || e.buffer != e.original) && stage.has_prim(&layer) {
            cx.invoke_with(
                "text.set_text",
                json!({"layer": layer, "text": e.buffer, "edits": e.edits, "time": key_time}),
            );
            e.original = e.buffer.clone();
            e.edits.clear();
        }
        let Some(bae_model::Value::TextDocument(doc)) =
            query::sample_attr(stage, &layer, "text:source", key_time)
        else {
            return true;
        };
        let caret = e.selection.clone();
        let selection = caret.clone().filter(|r| r.start < r.end);
        let at = selection.as_ref().map_or(0, |r| r.start);
        let style = doc.style_at(at);
        let step = |small: f64, big: f64| {
            if action.ends_with("_a_lot") {
                big
            } else {
                small
            }
        };
        let name = action.trim_start_matches("motion.tool.text_");
        let base = name.trim_end_matches("_a_lot");
        // Paragraph changes apply to every paragraph; character changes to the
        // selected characters only.
        let (change, paragraph) = match base {
            "align_left" => (json!({"justification": "left"}), true),
            "align_center" => (json!({"justification": "center"}), true),
            "align_right" => (json!({"justification": "right"}), true),
            "justify_left" => (json!({"justification": "justify_last_left"}), true),
            "justify_right" => (json!({"justification": "justify_last_right"}), true),
            "justify_all" => (json!({"justification": "justify_all"}), true),
            "toggle_composer" => (
                json!({"every_line": !doc.paragraph_at(at).every_line}),
                true,
            ),
            "all_caps" => (json!({"all_caps": !style.all_caps}), false),
            "small_caps" => (json!({"small_caps": !style.small_caps}), false),
            "auto_leading" => (json!({"auto_leading": true}), false),
            "increase_font_size" | "decrease_font_size" => {
                let d = step(2.0, 10.0)
                    * if base.starts_with("increase") {
                        1.0
                    } else {
                        -1.0
                    };
                (json!({"font_size": (style.font_size + d).max(1.0)}), false)
            }
            // Alt+Down increases leading, Alt+Up decreases it (AE).
            "increase_leading" | "decrease_leading" => {
                let d = step(2.0, 10.0)
                    * if base.starts_with("increase") {
                        1.0
                    } else {
                        -1.0
                    };
                let leading = style.leading.unwrap_or(style.font_size * 1.2);
                (json!({"leading": (leading + d).max(0.0)}), false)
            }
            "increase_baseline_shift" | "decrease_baseline_shift" => {
                let d = step(2.0, 10.0)
                    * if base.starts_with("increase") {
                        1.0
                    } else {
                        -1.0
                    };
                (json!({"baseline_shift": style.baseline_shift + d}), false)
            }
            // Between two characters, Alt+Left / Right change their kerning, from
            // what it is by the font; with characters selected, their tracking.
            "increase_kerning" | "decrease_kerning" if selection.is_none() => {
                let d = step(20.0, 100.0)
                    * if base.starts_with("increase") {
                        1.0
                    } else {
                        -1.0
                    };
                let (now, _) = crate::ae_panels::kerning::between(&doc, e.caret);
                let (change, range) = crate::ae_panels::kerning::at_caret(now + d, e.caret);
                cx.invoke_with(
                    "text.set_style",
                    json!({"layers": [layer], "time": time, "style": change, "range": range}),
                );
                return true;
            }
            "increase_kerning" | "decrease_kerning" => {
                let d = step(20.0, 100.0)
                    * if base.starts_with("increase") {
                        1.0
                    } else {
                        -1.0
                    };
                (json!({"tracking": style.tracking + d}), false)
            }
            "reset_tracking" => (json!({"tracking": 0.0}), false),
            "reset_horizontal_scale" => (json!({"horizontal_scale": 100.0}), false),
            "reset_vertical_scale" => (json!({"vertical_scale": 100.0}), false),
            "super_script" | "sub_script" => {
                let want = if base == "super_script" {
                    bae_model::BaselineOption::Superscript
                } else {
                    bae_model::BaselineOption::Subscript
                };
                let option = if style.baseline_option == want {
                    bae_model::BaselineOption::Normal
                } else {
                    want
                };
                (json!({ "baseline_option": option }), false)
            }
            _ => return false,
        };
        // Paragraph changes: the paragraphs the selection or the insertion
        // point touches; character changes: the selected characters.
        let range = if paragraph {
            caret.map(|r| r.start.min(r.end)..r.start.max(r.end).max(r.start.min(r.end) + 1))
        } else {
            match selection {
                Some(r) => Some(r),
                None => return true,
            }
        };
        cx.invoke_with(
            "text.set_style",
            json!({"layers": [layer], "time": time, "style": change, "range": range}),
        );
        true
    }
}

#[cfg(test)]
mod box_tests {
    use super::resized;

    /// A 200 × 100 box at (0, 0): the bottom-right corner dragged to
    /// (300, 120) with Shift keeps 2:1 (the larger change wins); a top edge
    /// dragged up with Shift grows the width about the middle.
    #[test]
    fn shift_keeps_the_box_proportions() {
        let b = ([0.0, 0.0], [200.0, 100.0]);
        assert_eq!(
            resized(b, 4, [300.0, 120.0], true, false),
            ([0.0, 0.0], [300.0, 150.0])
        );
        assert_eq!(
            resized(b, 4, [300.0, 120.0], false, false),
            ([0.0, 0.0], [300.0, 120.0])
        );
        assert_eq!(
            resized(b, 1, [100.0, -50.0], true, false),
            ([-50.0, -50.0], [300.0, 150.0])
        );
        // Past the opposite side: a 1 px box, not a flipped one.
        assert_eq!(resized(b, 3, [-40.0, 50.0], false, false).1, [1.0, 100.0]);
    }
}
