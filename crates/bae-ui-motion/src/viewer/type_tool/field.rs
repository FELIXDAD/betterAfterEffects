//! What the text field shows: the edited text laid out by bae-text, the
//! renderer's layout and fonts, so nothing moves when editing starts or
//! ends. An edited layer is drawn by the renderer itself with the typed text
//! (a live override of its Source Text); new text, which has no layer yet,
//! by the same glyphs rasterized off the UI thread. Caret, selection and the
//! input method's place are [`bae_ui_panels::typing`]'s.
use super::*;
use bae_model::{AttrSpec, Value};

/// The owner of the type tool's live override ([`crate::session::KeyPreview`]).
const OWNER: &str = "type";

impl Editing {
    /// The text as typed in `template`'s formatting (the layer's stored
    /// Source Text, or the Character panel's settings for new text).
    fn document(&self, template: Option<&TextDocument>) -> TextDocument {
        let new = || bae_motion::text::new_document("", self.typing.font_size);
        self.typing.document(template.cloned().unwrap_or_else(new))
    }

    /// Lays out the typed text when it, its formatting or the screen scale
    /// changed; an edited layer then renders it.
    pub(super) fn update_preview(
        &mut self,
        template: Option<&TextDocument>,
        painter: &Painter,
        session: &SharedSession,
        scale: f32,
    ) {
        // Compared by content, so a style set while editing shows at once;
        // no document clone every frame.
        if self.preview.is_some()
            && self.preview_key.as_ref().is_some_and(|(t, text, k)| {
                t.as_ref() == template && *text == self.typing.text && *k == scale
            })
        {
            return;
        }
        self.preview_key = Some((template.cloned(), self.typing.text.clone(), scale));
        let doc = self.document(template);
        let id = text_id().with("glyphs");
        if self.preview.is_none() {
            // A new edit: the last edited text must not stand in while this
            // one is laid out.
            painter
                .ctx()
                .data_mut(|d| d.remove::<std::sync::Arc<Preview>>(id));
        }
        self.preview = Preview::get(painter, id, &doc, scale, self.layer.is_none());
        if let Some(layer) = &self.layer {
            let mut s = session.lock();
            if Some(&doc) == template {
                if s.key_preview.as_ref().is_some_and(|k| k.owner == OWNER) {
                    s.key_preview = None;
                }
            } else {
                s.key_preview = Some(crate::session::KeyPreview {
                    owner: OWNER,
                    specs: vec![bae_anim::AttrOverride {
                        prim: layer.clone(),
                        attr: bae_motion::text::SOURCE.into(),
                        spec: AttrSpec::with_value(Value::TextDocument(Box::new(doc))),
                    }],
                    committed: None,
                });
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn preview_layout(&self) -> Option<&bae_text::TextLayout> {
        self.layout()
    }
}

/// Ends the edited layer's live override: kept until the commit's command
/// has run (`revision`: the stage's before it), dropped at once otherwise.
pub(super) fn end_preview(session: &SharedSession, committed: Option<u64>) {
    let mut s = session.lock();
    match (committed, s.key_preview.as_mut()) {
        (_, Some(k)) if k.owner != OWNER => {}
        (Some(revision), Some(k)) => k.committed = Some((revision, std::time::Instant::now())),
        _ => s.key_preview = None,
    }
}
