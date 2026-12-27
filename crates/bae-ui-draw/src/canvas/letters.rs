//! The type tool: a click begins a text at a point or goes into one that is there, a drag draws a
//! box for it. While it is typed the project shows it (`live_preview`); what comes of it is one
//! step.
// Covers in part: `ai:tool/Adobe Type Tool`: no placeholder text, not along paths and in outlines, no styles for a part of it, not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Vertical Type Tool`: no placeholder text, not compared with Illustrator in a window yet

use std::sync::Arc;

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
use crate::state::{DrawState, Typed};
use crate::tools::Tool;

/// Points the pointer goes before it draws a box.
const FAR: f32 = 3.0;
/// Of new text (Illustrator's).
const SIZE: f64 = 12.0;
const COLOR: Color32 = Color32::from_rgb(79, 128, 255);

/// A text that is being typed.
struct Open {
    /// The object. `None`: it is made when there is something in it.
    art: Option<PrimPath>,
    /// The name of a new one, and the layer it goes to.
    name: String,
    layer: PrimPath,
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

#[derive(Default)]
pub struct Letters {
    open: Option<Open>,
    /// Where the button went down, and the text that is there.
    pressed: Option<(Point, Option<PrimPath>)>,
    /// A handle of the box, and the box as it was.
    sized: Option<(usize, TextBox)>,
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

/// Lays `doc` out. `None`: the fonts of the computer are still being read, or somebody has them.
fn layout(ctx: &egui::Context, doc: &TextDocument) -> Option<Arc<TextLayout>> {
    let soon = std::time::Duration::from_millis(20);
    let Some(mut fonts) = bae_ui_panels::fonts::soon(soon) else {
        ctx.request_repaint_after(soon);
        return None;
    };
    Some(Arc::new(bae_text::layout_text(&mut fonts, doc)))
}

/// Where a text is on the screen that is in the drawing by `to`.
fn placed<R>(to: Affine, screen: Screen, f: impl FnOnce(&Place<'_>) -> R) -> R {
    let back = to.inverse();
    let [a, b, ..] = to.as_coeffs();
    f(&Place {
        screen: &|p| screen.place_of(to * Point::new(p[0], p[1])),
        text: &|pos| {
            let p = back * screen.point_at(pos);
            [p.x, p.y]
        },
        scale: (Vec2::new(a, b).hypot() * screen.zoom) as f32,
    })
}

impl Open {
    fn text_of(stage: &Stage, art: &PrimPath) -> Option<TextDocument> {
        let view = stage.prim(art).filter(|v| v.is_a(&PrimType::ART_TEXT))?;
        match view.value("text:source")? {
            Value::TextDocument(doc) => Some((**doc).clone()),
            _ => None,
        }
    }

    fn there(stage: &Stage, art: &PrimPath) -> Option<Self> {
        let was = Self::text_of(stage, art)?;
        Some(Open {
            art: Some(art.clone()),
            name: String::new(),
            layer: art.clone(),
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
            to: Affine::translate(at.to_vec2()),
            was,
            typing,
            layout: None,
            shown: None,
            restyled: false,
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
            && let Some(new) = layout(ctx, &doc)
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
                    Some(art) => _ = self.go_into(cx.stage, state, &art, at),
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
            let to = placed(open.to, screen, |p| (p.text)(at));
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
        let rect = placed(open.to, screen, |p| {
            open.typing.rect(p, layout.as_deref(), area)
        });
        let still = self.sized.is_some();
        let typing = &mut open.typing;
        let field = placed(open.to, screen, |p| {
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
        placed(open.to, screen, |place| {
            let (typing, layout) = (&open.typing, open.letters());
            typing.paint_box(&p, place);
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
            let handle = placed(open.to, screen, |p| open.typing.handle_at(p, at));
            let inside = placed(open.to, screen, |p| {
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
        if pressed && self.open.is_none() {
            let from = screen.point_at(at);
            let hit = pick::leaf(units, cx.stage, from, REACH / screen.zoom);
            let is_text = |p: &PrimPath| Open::text_of(cx.stage, p).is_some();
            self.pressed = Some((from, hit.filter(is_text)));
        }
        ui.ctx().set_cursor_icon(icon);
    }
}
