//! Text that is typed in the picture of the monitor, as on every other canvas
//! (`bae_ui_panels::typing`). While it is typed the project shows it; what comes of it is one
//! step.

use std::sync::Arc;
use std::time::Duration;

use bae_model::{LineOrientation, PREVIEW, PrimPath, TextDocument, Time};
use bae_motion::graphics::{SIZE, USUAL};
use bae_text::TextLayout;
use bae_ui::PanelContext;
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui_panels::typing::{self, End, Typing};
use egui::{Color32, Id, Pos2, Rect, Stroke, Ui};
use serde_json::{Value as Json, json};

use super::handles::{LINE, Lie, Place};
use crate::session::EditSession;

pub(super) struct Writing {
    /// The layer it is of, and the time of what it says. `None`: it is made when there is
    /// something in it.
    of: Option<(PrimPath, Time)>,
    /// Where a new one goes: `graphic.add_text` but for its text.
    new: Json,
    /// From its own space to the sequence's frame.
    to: Lie,
    was: TextDocument,
    typing: Typing,
    /// Its letters, and what they were laid out of.
    layout: Option<(TextDocument, Arc<TextLayout>)>,
    /// The command that is shown.
    shown: Option<Json>,
}

fn field() -> Id {
    Id::new("edit.monitor.type_tool")
}

/// Lays `doc` out. `None`: the fonts of the computer are still being read, or somebody has them.
fn layout(ctx: &egui::Context, doc: &TextDocument) -> Option<Arc<TextLayout>> {
    let soon = Duration::from_millis(20);
    let Some(mut fonts) = bae_ui_panels::fonts::soon(soon) else {
        ctx.request_repaint_after(soon);
        return None;
    };
    Some(Arc::new(bae_text::layout_text(&mut fonts, doc)))
}

/// Where a text is on the screen that is in the frame by `to`.
fn placed<R>(to: Lie, place: Place, f: impl FnOnce(&typing::Place<'_>) -> R) -> R {
    let back = to.back().unwrap_or(Lie::SAME);
    f(&typing::Place {
        screen: &|p| place.on_screen(to.at(p)),
        text: &|p| back.at(place.in_frame(p)),
        scale: to.0[0].hypot(to.0[1]) as f32 * place.zoom(),
    })
}

impl Writing {
    /// Goes on with the text of a layer, with the caret where it was clicked.
    pub fn there(layer: (&PrimPath, Time), to: Lie, was: &TextDocument, at: Pos2) -> Self {
        let mut typing = Typing::of(was);
        typing.begin_at(at, None);
        Writing {
            of: Some((layer.0.clone(), layer.1)),
            new: Json::Null,
            to,
            was: was.clone(),
            typing,
            layout: None,
            shown: None,
        }
    }

    /// Begins one at a point of the frame. `new`: where it goes, the parameters of
    /// `graphic.add_text`.
    pub fn new(new: Json, at: [f64; 2], vertical: bool) -> Self {
        let orientation = match vertical {
            true => LineOrientation::Vertical,
            false => LineOrientation::Horizontal,
        };
        let mut was = TextDocument::new("", bae_motion::text::DEFAULT_FONT, SIZE);
        was.line_orientation = orientation;
        Writing {
            of: None,
            new,
            to: Lie([1.0, 0.0, 0.0, 1.0, at[0], at[1]]),
            typing: Typing::new(&was, orientation),
            was,
            layout: None,
            shown: None,
        }
    }

    /// Whether it is of `layer`, which has no frame around it then.
    pub fn is_of(&self, layer: &PrimPath) -> bool {
        self.of.as_ref().is_some_and(|(own, _)| own == layer)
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
        let text = &self.typing.text;
        match &self.of {
            Some((layer, time)) => self.typing.is_changed().then(|| {
                let params = json!({
                    "layer": layer, "text": text, "edits": self.typing.edits, "time": time,
                });
                ("text.set_text", params)
            }),
            None => (!text.trim().is_empty()).then(|| {
                let mut params = self.new.clone();
                params["text"] = json!(text);
                ("graphic.add_text", params)
            }),
        }
    }

    /// Has the project show it as it is typed.
    fn show(&mut self, cx: &mut PanelContext<'_>, session: &mut EditSession) {
        let command = self.command();
        let params = command.as_ref().map(|(_, params)| params);
        if params == self.shown.as_ref() {
            return;
        }
        match self.shown.take() {
            Some(_) => cx.invoke(REVERT_PREVIEW),
            // (The clip that comes is the one that is selected.)
            None if self.of.is_none() && self.new["clip"].is_null() => {
                let now = session.playhead();
                session.pasted(now, now + USUAL);
            }
            None => {}
        }
        if let Some((id, params)) = command {
            let mut shown = params.clone();
            shown[PREVIEW] = true.into();
            cx.invoke_with(id, shown);
            self.shown = Some(params);
        }
    }

    /// What was typed is written.
    pub fn done(mut self, cx: &mut PanelContext<'_>) {
        if self.shown.take().is_some() {
            cx.invoke(REVERT_PREVIEW);
        }
        if let Some((id, params)) = self.command() {
            cx.invoke_with(id, params);
        }
    }

    /// One frame of it, in the `area` of the picture. How it ended, if it did.
    pub fn frame(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        (place, area): (Place, Rect),
    ) -> Option<End> {
        let keys = self.typing.keys(ui, field(), true);
        self.lay_out(ui.ctx());
        let layout = self.layout.as_ref().map(|(_, l)| l.clone());
        let layout = layout.as_deref();
        let (to, typing) = (self.to, &mut self.typing);
        let shown = placed(to, place, |p| {
            let rect = typing.rect(p, layout, area);
            typing.field(ui, field(), rect, p, layout, false)
        });
        if shown.changed {
            self.lay_out(ui.ctx());
        }
        self.show(cx, session);
        let p = ui.painter().with_clip_rect(area);
        let letters = self.layout.as_ref().map(|(_, l)| &**l);
        placed(to, place, |at| {
            let caret = Stroke::new(1.5, Color32::WHITE);
            self.typing
                .paint(ui, &p, at, letters, shown.cursor, LINE, caret);
        });
        self.typing.ends(ui, &shown, keys)
    }
}
