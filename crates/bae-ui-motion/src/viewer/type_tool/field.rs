//! What the text field shows: the edited text laid out by bae-text, the
//! renderer's layout and fonts, so nothing moves when editing starts or
//! ends. An edited layer is drawn by the renderer itself with the typed text
//! (a live override of its Source Text); new text, which has no layer yet,
//! by the same glyphs rasterized off the UI thread. The egui field under it
//! only takes the keys and the input method: its cursor, selection and IME
//! rectangle are projected onto the bae-text layout here.
use super::*;
use bae_model::{AttrSpec, Value};
use egui::text::{CCursor, CCursorRange};

/// The owner of the type tool's live override ([`crate::session::KeyPreview`]).
const OWNER: &str = "type";

impl Editing {
    /// The text as typed in `template`'s formatting (the layer's stored
    /// Source Text, or the Character panel's settings for new text).
    fn document(&self, template: Option<&TextDocument>) -> TextDocument {
        let mut doc = template.cloned().unwrap_or_else(|| {
            TextDocument::new("", bae_motion::text::DEFAULT_FONT, self.font_size)
        });
        if doc.text == self.original {
            for edit in &self.edits {
                doc.replace_range(edit.range.clone(), &edit.text);
            }
        }
        if doc.text != self.buffer {
            doc.set_text(&self.buffer);
        }
        doc.line_orientation = self.orientation;
        if let Some((pos, size)) = self.text_box {
            doc.box_position = Some(pos);
            doc.box_size = Some(size);
        }
        doc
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
                t.as_ref() == template && *text == self.buffer && *k == scale
            })
        {
            return;
        }
        self.preview_key = Some((template.cloned(), self.buffer.clone(), scale));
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
        self.preview.as_deref().map(|p| &p.layout)
    }

    fn screen_edge(&self, view: &View, points: [[f64; 2]; 2]) -> [Pos2; 2] {
        points.map(|p| self.screen(view, p))
    }

    pub(super) fn vertical_field(&self, view: &View) -> Rect {
        let mut r = Rect::NOTHING;
        let mut include = |x0, y0, x1, y1| {
            for p in [[x0, y0], [x1, y0], [x0, y1], [x1, y1]] {
                r.extend_with(self.screen(view, p));
            }
        };
        if let Some((p, s)) = self.text_box {
            include(p[0], p[1], p[0] + s[0], p[1] + s[1]);
        } else {
            let em = self.font_size;
            include(-em / 2., 0., em / 2., em);
            if let Some(p) = &self.preview {
                for l in &p.layout.lines {
                    let b = p.layout.line_rect(l);
                    include(b.x0, b.y0, b.x1, b.y1);
                }
            }
        }
        r.expand(2.)
    }

    /// The caret before source character `index` (layer pixels) and its line.
    fn caret(&self, index: usize) -> ([[f64; 2]; 2], usize) {
        let vertical = self.orientation == LineOrientation::Vertical;
        if let Some(preview) = &self.preview {
            let layout = &preview.layout;
            let cluster = layout.chars.iter().find(|c| c.source.contains(&index));
            if let Some(c) = cluster.or_else(|| layout.chars.last()) {
                if cluster.is_none()
                    && c.kind == bae_text::CharKind::LineBreak
                    && let Some(line) = layout.lines.get(c.line + 1)
                {
                    let edge = if vertical {
                        [
                            [line.baseline - line.descent, line.x],
                            [line.baseline + line.ascent, line.x],
                        ]
                    } else {
                        [
                            [line.x, line.baseline - line.ascent],
                            [line.x, line.baseline + line.descent],
                        ]
                    };
                    return (edge, c.line + 1);
                }
                let end = (index >= c.source.end) != c.right_to_left;
                return (layout.caret_edge(c, end).map(|p| [p.x, p.y]), c.line);
            }
        }
        // Nothing typed yet: at the start of the first line.
        let em = self.font_size;
        if vertical {
            let (x, y) = self
                .text_box
                .map_or((0., 0.), |(p, s)| (p[0] + s[0] - em / 2., p[1]));
            return ([[x - em / 2., y], [x + em / 2., y]], 0);
        }
        let (x, y) = self.text_box.map_or((0., 0.), |(p, s)| {
            let x = match self.align {
                egui::Align::Min => p[0],
                egui::Align::Center => p[0] + s[0] / 2.,
                egui::Align::Max => p[0] + s[0],
            };
            (x, p[1] + em * 0.8)
        });
        ([[x, y - em * 0.8], [x, y + em * 0.2]], 0)
    }

    /// The insertion point at `pos` on screen.
    fn cursor_at_screen(&self, view: &View, pos: Pos2) -> Option<CCursor> {
        let preview = self.preview.as_ref()?;
        let p = self
            .to_comp
            .inverse()
            .transform_point3(view.to_comp(pos).extend(0.));
        preview.layout.cursor_at(p.x, p.y).map(CCursor::new)
    }

    /// Where a click that started the edit puts the insertion point (AE),
    /// once the text is laid out.
    pub(super) fn initial_cursor(&mut self, view: &View) -> Option<CCursorRange> {
        self.preview.as_ref()?;
        let origin = self.caret_at?;
        let range = CCursorRange::two(
            self.cursor_at_screen(view, origin)?,
            self.cursor_at_screen(view, self.drag_end.unwrap_or(origin))?,
        );
        self.caret_at = None;
        self.drag_end = None;
        Some(range)
    }

    /// The first and the end insertion point of a laid out line.
    fn line_ends(layout: &bae_text::TextLayout, line: usize) -> Option<(usize, usize)> {
        let chars = &layout.chars[layout.lines.get(line)?.chars.clone()];
        let start = chars.iter().map(|c| c.source.start).min()?;
        let last = chars.last()?;
        let end = if last.kind == bae_text::CharKind::LineBreak {
            last.source.start
        } else {
            chars.iter().map(|c| c.source.end).max()?
        };
        Some((start, end))
    }

    /// Moves the insertion point by the laid out lines (the egui field
    /// does not know where they break): Up / Down to the line above or
    /// below, Home / End to the line's ends; in vertical text the arrows
    /// follow the columns. Cmd+Left / Right on macOS moves by words, as
    /// Ctrl does on Windows (AE's TextCursorToWord, not the system's line
    /// ends).
    pub(super) fn navigation(&self, ui: &Ui) {
        if !ui.memory(|m| m.has_focus(text_id())) {
            return;
        }
        let Some(preview) = &self.preview else { return };
        let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), text_id()) else {
            return;
        };
        let Some(mut cursor) = state.cursor.char_range() else {
            return;
        };
        let layout = &preview.layout;
        let vertical = self.orientation == LineOrientation::Vertical;
        let count = self.buffer.chars().count();
        ui.input_mut(|input| {
            input.events.retain_mut(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                let (edge, line) = self.caret(cursor.primary.index.0);
                let target = match (vertical, *key) {
                    (true, Key::ArrowUp) => {
                        *key = Key::ArrowLeft;
                        return true;
                    }
                    (true, Key::ArrowDown) => {
                        *key = Key::ArrowRight;
                        return true;
                    }
                    (true, Key::ArrowLeft | Key::ArrowRight) => {
                        let next = if *key == Key::ArrowLeft {
                            line.checked_add(1)
                        } else {
                            line.checked_sub(1)
                        };
                        let Some(l) = next.and_then(|n| layout.lines.get(n)) else {
                            return false;
                        };
                        layout.cursor_at(l.baseline, (edge[0][1] + edge[1][1]) / 2.)
                    }
                    (false, Key::ArrowUp | Key::ArrowDown) if !modifiers.command => {
                        let x = (edge[0][0] + edge[1][0]) / 2.;
                        let next = if *key == Key::ArrowUp {
                            line.checked_sub(1)
                        } else {
                            Some(line + 1)
                        };
                        match next.and_then(|n| layout.lines.get(n)) {
                            Some(l) => layout.cursor_at(x, l.baseline),
                            // Past the first or last line: the text's start or end.
                            None if *key == Key::ArrowUp => Some(0),
                            None => Some(count),
                        }
                    }
                    (false, Key::Home | Key::End) => Self::line_ends(layout, line)
                        .map(|(a, b)| if *key == Key::Home { a } else { b }),
                    (false, Key::ArrowLeft | Key::ArrowRight) if modifiers.mac_cmd => {
                        use egui::text_selection::text_cursor_state as words;
                        let to = if *key == Key::ArrowLeft {
                            words::ccursor_previous_word(&self.buffer, cursor.primary)
                        } else {
                            words::ccursor_next_word(&self.buffer, cursor.primary)
                        };
                        Some(to.index.0)
                    }
                    _ => return true,
                };
                if let Some(index) = target {
                    cursor.primary = CCursor::new(index);
                    if !modifiers.shift {
                        cursor.secondary = cursor.primary;
                    }
                }
                false
            })
        });
        state.cursor.set_char_range(Some(cursor));
        state.store(ui.ctx(), text_id());
    }

    /// The selection a press and drag inside the field makes: from the
    /// press, or with Shift from the selection's anchor (`current`); the
    /// release of 2, 3, 4 or 5 clicks in a row selects the word, line,
    /// paragraph or all of the text (AE).
    pub(super) fn pointer_drag(
        &self,
        ui: &Ui,
        view: &View,
        rect: Rect,
        current: Option<CCursorRange>,
    ) -> Option<CCursorRange> {
        if !ui.input(|i| i.pointer.primary_down() || i.pointer.primary_released()) {
            return None;
        }
        let (origin, end, shift) = ui.input(|i| {
            (
                i.pointer.press_origin(),
                i.pointer.latest_pos(),
                i.modifiers.shift,
            )
        });
        // The release of a click (the press origin is gone by then).
        let run = bae_ui::clicks::click_run(ui.ctx(), egui::PointerButton::Primary).unwrap_or(1);
        if run >= 2 {
            let at = self.cursor_at_screen(view, end.filter(|p| rect.contains(*p))?)?;
            let (a, b) = self.unit_at(at.index.0, run);
            return Some(CCursorRange::two(CCursor::new(a), CCursor::new(b)));
        }
        let start = origin.filter(|p| rect.contains(*p))?;
        let at = self.cursor_at_screen(view, start)?;
        let anchor = match current {
            Some(c) if shift => c.secondary,
            _ => at,
        };
        Some(CCursorRange::two(
            anchor,
            self.cursor_at_screen(view, end?)?,
        ))
    }

    /// The word (`clicks` 2), laid out line (3), paragraph (4) or whole text
    /// (5) at character `index`.
    fn unit_at(&self, index: usize, clicks: u32) -> (usize, usize) {
        let chars: Vec<char> = self.buffer.chars().collect();
        let n = chars.len();
        let is = |i: usize, f: &dyn Fn(char) -> bool| chars.get(i).is_some_and(|c| f(*c));
        match clicks {
            2 => {
                let word = |c| egui::text_selection::text_cursor_state::is_word_char(c);
                let Some(pivot) = [index, index.wrapping_sub(1)]
                    .into_iter()
                    .find(|i| is(*i, &word))
                else {
                    return (index.min(n), (index + 1).min(n));
                };
                let a = (0..pivot)
                    .rev()
                    .find(|i| !is(*i, &word))
                    .map_or(0, |i| i + 1);
                let b = (pivot..n).find(|i| !is(*i, &word)).unwrap_or(n);
                (a, b)
            }
            3 => self
                .preview
                .as_ref()
                .and_then(|p| Self::line_ends(&p.layout, self.caret(index).1))
                .unwrap_or((0, n)),
            4 => {
                let breaks = |c| matches!(c, '\r' | '\n');
                let a = (0..index.min(n))
                    .rev()
                    .find(|i| is(*i, &breaks))
                    .map_or(0, |i| i + 1);
                let b = (index.min(n)..n).find(|i| is(*i, &breaks)).unwrap_or(n);
                (a, b)
            }
            _ => (0, n),
        }
    }

    /// New text's glyphs, the selection over them in the layer's label
    /// color (AE) and the caret (with the input method's candidate window
    /// beside it).
    pub(super) fn paint_field(
        &self,
        ui: &Ui,
        painter: &Painter,
        view: &View,
        cursor: Option<CCursorRange>,
        label: Color32,
    ) {
        if let Some(p) = &self.preview {
            painter.add(p.shape(|p| self.screen(view, p), 1.));
            if let Some(range) = &self.selection {
                let fill = label.gamma_multiply(0.5);
                for c in &p.layout.chars {
                    if c.source.start >= range.end || c.source.end <= range.start {
                        continue;
                    }
                    let [a, b] = p.layout.caret_edge(c, false);
                    let [d, e] = p.layout.caret_edge(c, true);
                    let corners = [a, b, e, d].map(|p| self.screen(view, [p.x, p.y]));
                    painter.add(egui::Shape::convex_polygon(
                        corners.to_vec(),
                        fill,
                        Stroke::NONE,
                    ));
                }
            }
        }
        if let Some(c) = cursor {
            let edge = self.screen_edge(view, self.caret(c.primary.index.0).0);
            painter.line_segment(edge, Stroke::new(1.5, Color32::WHITE));
            ui.ctx().output_mut(|out| {
                if let Some(ime) = &mut out.ime {
                    ime.cursor_rect = Rect::from_two_pos(edge[0], edge[1]).expand(1.);
                }
            });
        }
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
