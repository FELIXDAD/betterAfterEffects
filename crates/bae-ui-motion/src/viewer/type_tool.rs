//! Horizontal and Vertical Type tools in the Composition viewer.
//!
//! Click: new point text at the click (the first baseline starts there); drag: a
//! paragraph text box; click a text layer: edit its text. Typing goes into an
//! egui `TextEdit` laid over the viewer, so input methods work (the candidate
//! window follows the caret through the workbench, see 11's IME report). The
//! field, its caret and selection are the workspaces' own in common:
//! [`bae_ui_panels::typing`].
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
use bae_motion::text::DEFAULT_SIZE;
use bae_ui::PanelContext;
use bae_ui_panels::typing::{End, Place, TextBox, Typing, handle_icon, resized};
use egui::{Color32, Id, Painter, PointerButton, Pos2, Rect, Response, Stroke, Ui};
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
    /// The text, its caret and selection; its box is in layer space.
    typing: Typing,
    tool: Tool,
    /// The typed text laid out (and, for new text, rasterized).
    preview: Option<std::sync::Arc<Preview>>,
    /// What the preview was last built from: the template document, the
    /// text, the screen scale (rebuilt only when one changes).
    preview_key: Option<(Option<TextDocument>, String, f32)>,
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
    let mut typing = Typing::of(doc);
    if let Some(at) = caret_at {
        typing.begin_at(at, None);
    }
    Some(Editing {
        comp: info.path.clone(),
        layer: Some(layer.clone()),
        to_comp: l.world_matrix,
        typing,
        tool,
        preview: None,
        preview_key: None,
    })
}

fn new_text(
    info: &CompInfo,
    origin: DVec2,
    text_box: Option<[f64; 2]>,
    defaults: Option<&bae_model::TextDocument>,
    tool: Tool,
) -> Editing {
    let orientation = if tool == Tool::TypeVertical {
        LineOrientation::Vertical
    } else {
        LineOrientation::Horizontal
    };
    // The Character panel's settings for new text (AE), else the defaults.
    let like = || bae_motion::text::new_document("", DEFAULT_SIZE);
    let mut typing = match defaults {
        Some(doc) => Typing::new(doc, orientation),
        None => Typing::new(&like(), orientation),
    };
    typing.text_box = text_box.map(|s| ([0.0, 0.0], s));
    Editing {
        comp: info.path.clone(),
        layer: None,
        to_comp: DMat4::from_translation(DVec3::new(origin.x, origin.y, 0.0)),
        typing,
        tool,
        preview: None,
        preview_key: None,
    }
}

/// Where an edited text is on screen: its layer in the comp, that in the
/// viewer.
struct Placed<'v> {
    to_comp: DMat4,
    to_layer: DMat4,
    view: &'v View,
}

impl Placed<'_> {
    fn with<R>(&self, f: impl FnOnce(&Place<'_>) -> R) -> R {
        let across = self.to_comp.transform_vector3(DVec3::X);
        f(&Place {
            screen: &|p| {
                let w = self.to_comp.transform_point3(DVec3::new(p[0], p[1], 0.0));
                self.view.to_screen(DVec2::new(w.x, w.y))
            },
            text: &|pos| self.text(pos),
            // Points per layer pixel.
            scale: (across.length() as f32) * self.view.scale,
        })
    }

    /// A screen point in layer pixels.
    fn text(&self, pos: Pos2) -> [f64; 2] {
        let p = (self.to_layer).transform_point3(self.view.to_comp(pos).extend(0.0));
        [p.x, p.y]
    }
}

impl Editing {
    fn placed<'v>(&self, view: &'v View) -> Placed<'v> {
        Placed {
            to_comp: self.to_comp,
            to_layer: self.to_comp.inverse(),
            view,
        }
    }

    fn layout(&self) -> Option<&bae_text::TextLayout> {
        self.preview.as_deref().map(|p| &p.layout)
    }

    /// The text on screen: its box, else its laid out characters (with a
    /// little room); the Type tool moves the layer away from it (AE).
    fn bounds(&self, view: &View) -> Option<Rect> {
        let placed = self.placed(view);
        placed.with(|p| self.typing.bounds(p, self.layout()))
    }

    /// Where the text field goes on screen.
    fn rect(&self, view: &View, area: Rect) -> Rect {
        let placed = self.placed(view);
        placed.with(|p| self.typing.rect(p, self.layout(), area))
    }

    /// The paragraph box handle under `pos`, if any.
    fn handle_at(&self, view: &View, pos: Pos2) -> Option<(usize, TextBox)> {
        self.placed(view).with(|p| self.typing.handle_at(p, pos))
    }

    fn commit(self, cx: &mut PanelContext<'_>, session: &SharedSession) {
        let stage = cx.stage;
        match &self.layer {
            Some(layer) => {
                if self.typing.is_changed() && stage.has_prim(layer) {
                    let time = session.lock().time(&self.comp);
                    cx.invoke_with(
                        "text.set_text",
                        json!({"layer": layer, "text": self.typing.text, "edits": self.typing.edits,
                               "time": query::to_key_time(stage, layer, time)}),
                    );
                    // The typed text stays on screen until the command ran.
                    field::end_preview(session, Some(stage.revision()));
                } else {
                    field::end_preview(session, None);
                }
            }
            None => {
                let corner = self.typing.text_box.map_or([0.0; 2], |(p, _)| p);
                let origin = self
                    .to_comp
                    .transform_point3(DVec3::new(corner[0], corner[1], 0.0));
                let folder = query::layers_folder(&self.comp);
                // AE names a text layer after its text.
                let name = self
                    .typing
                    .text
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
                    "comp": self.comp, "text": self.typing.text, "name": name,
                    "position": [origin.x, origin.y], "index": index, "line_orientation": self.typing.orientation,
                });
                if let Some((_, b)) = self.typing.text_box {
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
                    if let Some(range) = self.typing.selection {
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
                e.typing.select_all();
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
                e.typing.stay();
                state.box_drag = handle;
            }
            // AE: away from the text, or with Cmd/Ctrl, the Type tool moves
            // the layer and editing goes on.
            Some(e) if !on_text || command => {
                e.typing.stay();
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
                        let to = pointer.filter(|p| p.distance(origin) > 3.);
                        e.typing.begin_at(origin, to);
                        if let Some(layout) = hit_layout {
                            let placed = e.placed(view);
                            let at = |pos| {
                                let [x, y] = placed.text(pos);
                                layout.cursor_at(x, y)
                            };
                            if let Some((a, b)) = at(origin).zip(at(to.unwrap_or(origin))) {
                                e.typing.select(a, b);
                            }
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
            let b = resized(start, h, e.placed(view).text(p), shift, command);
            if e.typing.text_box != Some(b) {
                e.typing.text_box = Some(b);
                // The text reflows.
                e.preview_key = None;
            }
        }
        if !down {
            state.box_drag = None;
            if let (Some(layer), Some((position, size))) = (&e.layer, e.typing.text_box)
                && e.typing.text_box != Some(start)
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
    let placed = e.placed(view);
    placed.with(|p| e.typing.paint_box(painter, p));
    // Edit ▸ Paste Text and Match Formatting: the clipboard's plain text typed
    // at the insertion point takes the formatting there (AE 25+).
    let paste = session.lock().text_paste.take();
    if let Some(text) = paste
        && ui.memory(|m| m.has_focus(text_id()))
    {
        ui.input_mut(|i| i.events.push(egui::Event::Paste(text)));
    }
    // Read before the field sees the keys (it would type the Enter).
    // Cmd/Ctrl+Return or the numpad Enter commits (AE: TextCommit). Character
    // panel menu ▸ Use Smart Quotes is on by default, as in AE.
    let quotes = !session.lock().straight_quotes;
    let keys = e.typing.keys(ui, text_id(), quotes);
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
    if let (Some(range), Some(doc)) = (e.typing.selection.clone(), template)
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
    let screen_scale = placed.with(|p| p.scale) * ui.ctx().pixels_per_point();
    e.update_preview(
        template.or(defaults.as_ref()),
        painter,
        session,
        screen_scale,
    );
    // A move or a box resize keeps the selection.
    let still = state.moving.is_some() || state.box_drag.is_some();
    let layout = e.preview.as_deref().map(|p| &p.layout);
    let typing = &mut e.typing;
    let field = placed.with(|p| typing.field(ui, text_id(), rect, p, layout, still));
    if field.active
        && let Some(layer) = &e.layer
    {
        let mut s = session.lock();
        let time = s.active_time();
        let selection = e.typing.selection.clone();
        s.text_caret = (selection.is_none()).then(|| (layer.clone(), time, e.typing.caret));
        s.text_selection = selection.map(|range| (layer.clone(), time, range));
    }
    if field.changed {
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
    if let Some(preview) = &e.preview {
        placed.with(|p| painter.add(preview.shape(p.screen, 1.)));
    }
    let caret = Stroke::new(1.5, Color32::WHITE);
    placed.with(|p| {
        let layout = e.layout();
        (e.typing).paint(ui, painter, p, layout, field.cursor, label, caret);
    });
    match e.typing.ends(ui, &field, keys) {
        None => {}
        Some(End::Cancel) => {
            session.lock().no_text_selection();
            // Esc cancels (AE): new text is not created, edits are dropped (#573).
            state.editing = None;
            field::end_preview(session, None);
        }
        Some(end) => {
            if end == End::Commit {
                session.lock().no_text_selection();
            }
            let e = state.editing.take().expect("editing");
            e.commit(cx, session);
        }
    }
    // Over a box handle: the resize pointer.
    let handle = state.box_drag.map(|(h, _)| h).or_else(|| {
        let e = state.editing.as_ref()?;
        e.handle_at(view, resp.hover_pos()?).map(|(h, _)| h)
    });
    if let Some(h) = handle {
        return Some(handle_icon(h));
    }
    // Away from the text (or with Cmd/Ctrl) the pointer moves the layer.
    let command = ui.input(|i| i.modifiers.command);
    let away = state.editing.as_ref().is_some_and(|e| {
        resp.hover_pos()
            .is_some_and(|p| command || !e.bounds(view).unwrap_or(e.rect(view, area)).contains(p))
    });
    (away || state.moving.is_some()).then_some(egui::CursorIcon::Move)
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
        if e.typing.is_changed() && stage.has_prim(&layer) {
            cx.invoke_with(
                "text.set_text",
                json!({"layer": layer, "text": e.typing.text, "edits": e.typing.edits,
                       "time": key_time}),
            );
            e.typing.is_written();
        }
        let Some(bae_model::Value::TextDocument(doc)) =
            query::sample_attr(stage, &layer, "text:source", key_time)
        else {
            return true;
        };
        let caret = e.typing.selection.clone();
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
                let (now, _) = crate::ae_panels::kerning::between(&doc, e.typing.caret);
                let (change, range) = crate::ae_panels::kerning::at_caret(now + d, e.typing.caret);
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
