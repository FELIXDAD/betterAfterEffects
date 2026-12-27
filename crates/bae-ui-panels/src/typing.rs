//! Text that is typed where it is seen: on a canvas, in a viewer.
//!
//! [`Typing`] is the text while it is typed: its characters, caret and selection, and the box it
//! is in. It writes nothing: whoever has it lays the text out (`bae-text`, the renderer's layout
//! and fonts, so nothing moves when typing starts or ends), draws the letters, and decides when
//! the project gets it. What is typed can be taken back step by step meanwhile; what the project
//! gets is one step.
//!
//! The text is where its [`Place`] says: a function from its own coordinates to the screen and
//! one back. It can be turned, slanted, warped, or along a path.
//!
//! One frame, in this order:
//! 1. [`Typing::keys`]: what is not typed (Esc, Ctrl+Enter), before the field sees it.
//! 2. The text is laid out, if it is another than the last time ([`Typing::document`]).
//! 3. [`Typing::field`]: the keys, the input method and the pointer. A field of egui's takes the
//!    keys and draws nothing; where its caret is on the screen is worked out here.
//! 4. If that changed the text it is laid out again; then [`Typing::paint`].
//! 5. [`Typing::ends`]: whether it is over.

use std::ops::Range;

use bae_model::{LineOrientation, TextDocument, TextReplacement};
use bae_text::{CharKind, TextLayout};
use egui::text::{CCursor, CCursorRange};
use egui::{
    Align, Color32, CursorIcon, FontId, Id, Key, Modifiers, Painter, Pos2, Rect, Stroke, Ui, vec2,
};

/// A paragraph's box in the text's coordinates: top left corner, size.
pub type TextBox = ([f64; 2], [f64; 2]);

/// Where the text is on the screen.
#[derive(Clone, Copy)]
pub struct Place<'p> {
    /// A point of the text on the screen.
    pub screen: &'p dyn Fn([f64; 2]) -> Pos2,
    /// And back.
    pub text: &'p dyn Fn(Pos2) -> [f64; 2],
    /// About how many points of the screen there are to one of the text.
    pub scale: f32,
}

impl Place<'_> {
    /// Whether its lines go across the screen from left to right.
    fn is_upright(&self) -> bool {
        let across = (self.screen)([1.0, 0.0]) - (self.screen)([0.0, 0.0]);
        across.x > 0.0 && across.y.abs() <= 1e-3 * across.x
    }

    fn around(&self, points: impl IntoIterator<Item = [f64; 2]>) -> Rect {
        let mut all = Rect::NOTHING;
        for p in points {
            all.extend_with((self.screen)(p));
        }
        all
    }
}

fn corners((p, s): TextBox) -> [[f64; 2]; 4] {
    let (x0, y0, x1, y1) = (p[0], p[1], p[0] + s[0], p[1] + s[1]);
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

/// What was pressed that is not typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub escape: bool,
    /// Ctrl+Enter, Command+Return or the Enter of the number pad.
    pub commit: bool,
}

/// What the field did in this frame.
#[derive(Debug)]
pub struct Field {
    pub cursor: Option<CCursorRange>,
    /// Its characters are others now.
    pub changed: bool,
    /// It has the keyboard, or just gets it: selection and caret hold.
    pub active: bool,
    response: egui::Response,
}

/// Why it is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// With Esc: nothing of it is to stay.
    Cancel,
    /// With a key.
    Commit,
    /// Something else has the keyboard now.
    Left,
}

/// See the module's description.
#[derive(Debug)]
pub struct Typing {
    pub text: String,
    /// As it was when [`Typing::edits`] began.
    pub was: String,
    /// What was typed since, one after the other: whoever writes it keeps the styles of the
    /// characters that nobody touched.
    pub edits: Vec<TextReplacement>,
    pub selection: Option<Range<usize>>,
    /// Where the insertion point is, or where the selection starts.
    pub caret: usize,
    pub text_box: Option<TextBox>,
    pub orientation: LineOrientation,
    /// Of an empty text, for its caret.
    pub font_size: f64,
    pub align: Align,
    /// The field had the keyboard: losing it ends.
    focused: bool,
    /// Where on the screen a click started it, and to where it was dragged.
    from: Option<(Pos2, Option<Pos2>)>,
    /// What is selected from the start.
    select: Option<(usize, usize)>,
    /// A press beside the text keeps the keyboard here.
    stays: bool,
}

/// How the paragraphs of a document are aligned.
pub fn align_of(doc: &TextDocument) -> Align {
    match doc.paragraph.justification.as_str() {
        "center" | "justify_last_center" => Align::Center,
        "right" | "justify_last_right" => Align::Max,
        _ => Align::Min,
    }
}

impl Typing {
    /// Text that is there already.
    pub fn of(doc: &TextDocument) -> Self {
        let text_box = doc.box_size;
        Typing {
            text: doc.text.clone(),
            was: doc.text.clone(),
            text_box: text_box.map(|size| (doc.box_position.unwrap_or_default(), size)),
            ..Typing::new(doc, doc.line_orientation)
        }
    }

    /// New text, in the style of `like`.
    pub fn new(like: &TextDocument, orientation: LineOrientation) -> Self {
        Typing {
            text: String::new(),
            was: String::new(),
            edits: Vec::new(),
            selection: None,
            caret: 0,
            text_box: None,
            orientation,
            font_size: like.style.font_size,
            align: align_of(like),
            focused: false,
            from: None,
            select: None,
            stays: false,
        }
    }

    /// A click there started it, or a drag from there to `to`: that is where the caret goes, or
    /// what is selected.
    pub fn begin_at(&mut self, from: Pos2, to: Option<Pos2>) {
        self.from = Some((from, to));
    }

    pub fn select(&mut self, from: usize, to: usize) {
        self.select = Some((from, to));
    }

    pub fn select_all(&mut self) {
        self.select(0, self.text.chars().count());
    }

    /// The press that is down keeps the keyboard here, wherever it is.
    pub fn stay(&mut self) {
        self.stays = true;
    }

    pub fn is_changed(&self) -> bool {
        !self.edits.is_empty() || self.text != self.was
    }

    /// What was typed is in the project: what comes now is on top of that.
    pub fn is_written(&mut self) {
        self.was.clone_from(&self.text);
        self.edits.clear();
    }

    /// The text as typed, in the styles of `doc`: as it is in the project, or a new one's.
    pub fn document(&self, mut doc: TextDocument) -> TextDocument {
        if doc.text == self.was {
            for edit in &self.edits {
                doc.replace_range(edit.range.clone(), &edit.text);
            }
        }
        if doc.text != self.text {
            doc.set_text(&self.text);
        }
        doc.line_orientation = self.orientation;
        if let Some((pos, size)) = self.text_box {
            doc.box_position = Some(pos);
            doc.box_size = Some(size);
        }
        doc
    }

    // ---- where it is ------------------------------------------------------------------

    /// The text on the screen: its box, else its laid out characters (with a little room).
    pub fn bounds(&self, place: &Place<'_>, layout: Option<&TextLayout>) -> Option<Rect> {
        if let Some(b) = self.text_box {
            return Some(place.around(corners(b)));
        }
        let layout = layout?;
        let points = layout.chars.iter().flat_map(|c| {
            let [a, b] = layout.caret_edge(c, false);
            let [d, e] = layout.caret_edge(c, true);
            [a, b, d, e].map(|p| [p.x, p.y])
        });
        let all = place.around(points);
        all.is_positive().then(|| all.expand(4.0))
    }

    /// Where the field takes the pointer. `area`: all there is of the canvas.
    pub fn rect(&self, place: &Place<'_>, layout: Option<&TextLayout>, area: Rect) -> Rect {
        let size = (self.font_size as f32 * place.scale).max(4.0);
        if self.orientation == LineOrientation::Vertical {
            return self.columns(place, layout);
        }
        if let Some(b) = self.text_box {
            let all = place.around(corners(b));
            let least = vec2(8.0, size);
            return Rect::from_min_size(all.min, all.size().max(least));
        }
        // The first baseline starts at the origin.
        let o = (place.screen)([0.0, 0.0]);
        if !place.is_upright() {
            let em = self.font_size;
            let first = place.around([[0.0, -em], [em, -em], [0.0, em * 0.25], [em, em * 0.25]]);
            let all = self.bounds(place, layout);
            return all.map_or(first, |all| all.union(first)).expand(size);
        }
        let lines = self.text.lines().count().max(1) as f32 + 1.0;
        let top = o.y - size * 0.8;
        let (left, right) = match self.align {
            Align::Min => (o.x, area.right().max(o.x + 40.0)),
            Align::Max => (area.left().min(o.x - 40.0), o.x),
            Align::Center => {
                let half = (o.x - area.left()).max(area.right() - o.x).max(40.0);
                (o.x - half, o.x + half)
            }
        };
        Rect::from_min_max(
            egui::pos2(left, top),
            egui::pos2(right, top + size * 1.25 * lines),
        )
    }

    /// Of vertical text.
    fn columns(&self, place: &Place<'_>, layout: Option<&TextLayout>) -> Rect {
        let em = self.font_size;
        let mut all = match self.text_box {
            Some(b) => place.around(corners(b)),
            None => place.around(corners(([-em / 2.0, 0.0], [em, em]))),
        };
        if self.text_box.is_none()
            && let Some(layout) = layout
        {
            for line in &layout.lines {
                let b = layout.line_rect(line);
                let b = ([b.x0, b.y0], [b.width(), b.height()]);
                all = all.union(place.around(corners(b)));
            }
        }
        all.expand(2.0)
    }

    /// The caret before the character `index`, and its line.
    fn caret(&self, layout: Option<&TextLayout>, index: usize) -> ([[f64; 2]; 2], usize) {
        let vertical = self.orientation == LineOrientation::Vertical;
        if let Some(layout) = layout {
            let cluster = layout.chars.iter().find(|c| c.source.contains(&index));
            if let Some(c) = cluster.or_else(|| layout.chars.last()) {
                if cluster.is_none()
                    && c.kind == CharKind::LineBreak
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
            let first = |(p, s): TextBox| (p[0] + s[0] - em / 2.0, p[1]);
            let (x, y) = self.text_box.map_or((0.0, 0.0), first);
            return ([[x - em / 2.0, y], [x + em / 2.0, y]], 0);
        }
        let (x, y) = self.text_box.map_or((0.0, 0.0), |(p, s)| {
            let x = match self.align {
                Align::Min => p[0],
                Align::Center => p[0] + s[0] / 2.0,
                Align::Max => p[0] + s[0],
            };
            (x, p[1] + em * 0.8)
        });
        ([[x, y - em * 0.8], [x, y + em * 0.2]], 0)
    }

    // ---- the pointer ------------------------------------------------------------------

    fn cursor_at(place: &Place<'_>, layout: Option<&TextLayout>, pos: Pos2) -> Option<CCursor> {
        let [x, y] = (place.text)(pos);
        layout?.cursor_at(x, y).map(CCursor::new)
    }

    /// Where a click that started it puts the insertion point, once the text is laid out.
    fn first_cursor(
        &mut self,
        place: &Place<'_>,
        layout: Option<&TextLayout>,
    ) -> Option<CCursorRange> {
        let from = layout.and(self.from);
        if let Some((a, b)) = self.select.take() {
            self.from = None;
            return Some(CCursorRange::two(CCursor::new(a), CCursor::new(b)));
        }
        let (from, to) = from?;
        let range = CCursorRange::two(
            Self::cursor_at(place, layout, from)?,
            Self::cursor_at(place, layout, to.unwrap_or(from))?,
        );
        self.from = None;
        Some(range)
    }

    /// The first and the last insertion point of a laid out line.
    fn line_ends(layout: &TextLayout, line: usize) -> Option<(usize, usize)> {
        let chars = &layout.chars[layout.lines.get(line)?.chars.clone()];
        let start = chars.iter().map(|c| c.source.start).min()?;
        let last = chars.last()?;
        let end = if last.kind == CharKind::LineBreak {
            last.source.start
        } else {
            chars.iter().map(|c| c.source.end).max()?
        };
        Some((start, end))
    }

    /// The selection a press and drag inside the field makes: from the press, or with Shift from
    /// the selection's anchor (`now`); the release of 2, 3, 4 or 5 clicks in a row selects the
    /// word, line, paragraph or all of the text.
    fn dragged(
        &self,
        ui: &Ui,
        rect: Rect,
        place: &Place<'_>,
        layout: Option<&TextLayout>,
        now: Option<CCursorRange>,
    ) -> Option<CCursorRange> {
        if !ui.input(|i| i.pointer.primary_down() || i.pointer.primary_released()) {
            return None;
        }
        let (origin, end, shift) = ui.input(|i| {
            let p = &i.pointer;
            (p.press_origin(), p.latest_pos(), i.modifiers.shift)
        });
        // The release of a click (the press origin is gone by then).
        let run = bae_ui::clicks::click_run(ui.ctx(), egui::PointerButton::Primary).unwrap_or(1);
        if run >= 2 {
            let at = Self::cursor_at(place, layout, end.filter(|p| rect.contains(*p))?)?;
            let (a, b) = self.unit_at(layout, at.index.0, run);
            return Some(CCursorRange::two(CCursor::new(a), CCursor::new(b)));
        }
        let start = origin.filter(|p| rect.contains(*p))?;
        let at = Self::cursor_at(place, layout, start)?;
        let anchor = match now {
            Some(c) if shift => c.secondary,
            _ => at,
        };
        let end = Self::cursor_at(place, layout, end?)?;
        Some(CCursorRange::two(anchor, end))
    }

    /// The word (`clicks` 2), laid out line (3), paragraph (4) or whole text (5) at character
    /// `index`.
    fn unit_at(&self, layout: Option<&TextLayout>, index: usize, clicks: u32) -> (usize, usize) {
        let chars: Vec<char> = self.text.chars().collect();
        let n = chars.len();
        let is = |i: usize, f: &dyn Fn(char) -> bool| chars.get(i).is_some_and(|c| f(*c));
        // From the last before `pivot` that is not so to the first after it.
        let run = |pivot: usize, f: &dyn Fn(char) -> bool| {
            let a = (0..pivot).rev().find(|i| !is(*i, f)).map_or(0, |i| i + 1);
            let b = (pivot..n).find(|i| !is(*i, f)).unwrap_or(n);
            (a, b)
        };
        match clicks {
            2 => {
                let word = |c| egui::text_selection::text_cursor_state::is_word_char(c);
                let mut near = [index, index.wrapping_sub(1)].into_iter();
                match near.find(|i| is(*i, &word)) {
                    Some(pivot) => run(pivot, &word),
                    None => (index.min(n), (index + 1).min(n)),
                }
            }
            3 => layout
                .and_then(|l| Self::line_ends(l, self.caret(layout, index).1))
                .unwrap_or((0, n)),
            4 => run(index.min(n), &|c| !matches!(c, '\r' | '\n')),
            _ => (0, n),
        }
    }

    // ---- the keys ---------------------------------------------------------------------

    /// Takes the keys that are not typed, and has straight quotes become curly ones (`quotes`).
    /// Before the field: it would type the Enter.
    pub fn keys(&self, ui: &Ui, id: Id, quotes: bool) -> Keys {
        let keys = ui.input_mut(|i| Keys {
            escape: i.key_pressed(Key::Escape),
            commit: i.consume_key(Modifiers::COMMAND, Key::Enter)
                || bae_ui::keymap::consume_pad_enter(i, Modifiers::NONE),
        });
        if !ui.memory(|m| m.has_focus(id)) {
            return keys;
        }
        // Shift+Return in a paragraph's box breaks the line without starting a paragraph (a soft
        // return, U+0003 as in AE's text).
        if self.text_box.is_some() && ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Enter))
        {
            ui.input_mut(|i| i.events.push(egui::Event::Text("\u{3}".into())));
        }
        if quotes {
            let caret = egui::text_edit::TextEditState::load(ui.ctx(), id)
                .and_then(|s| s.cursor.char_range())
                .map_or_else(
                    || self.text.chars().count(),
                    |r| usize::from(r.primary.index.min(r.secondary.index)),
                );
            let mut prior = caret.checked_sub(1).and_then(|i| self.text.chars().nth(i));
            ui.input_mut(|i| {
                for event in &mut i.events {
                    if let egui::Event::Text(txt) = event {
                        if txt == "\"" || txt == "'" {
                            *txt = curly(txt == "\"", prior).into();
                        }
                        prior = txt.chars().last().or(prior);
                    }
                }
            });
        }
        keys
    }

    /// Moves the insertion point by the laid out lines (egui's field does not know where they
    /// break): Up / Down to the line above or below, Home / End to the line's ends; in vertical
    /// text the arrows follow the columns. Cmd+Left / Right on macOS moves by words, as Ctrl does
    /// on Windows (AE's TextCursorToWord, not the system's line ends).
    fn arrows(&self, ui: &Ui, id: Id, layout: Option<&TextLayout>) {
        if !ui.memory(|m| m.has_focus(id)) {
            return;
        }
        let Some(layout) = layout else { return };
        let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) else {
            return;
        };
        let Some(mut cursor) = state.cursor.char_range() else {
            return;
        };
        let vertical = self.orientation == LineOrientation::Vertical;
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
                let caret = || self.caret(Some(layout), cursor.primary.index.0);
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
                        let (edge, line) = caret();
                        let next = if *key == Key::ArrowLeft {
                            line.checked_add(1)
                        } else {
                            line.checked_sub(1)
                        };
                        let Some(l) = next.and_then(|n| layout.lines.get(n)) else {
                            return false;
                        };
                        layout.cursor_at(l.baseline, (edge[0][1] + edge[1][1]) / 2.0)
                    }
                    (false, Key::ArrowUp | Key::ArrowDown) if !modifiers.command => {
                        let (edge, line) = caret();
                        let x = (edge[0][0] + edge[1][0]) / 2.0;
                        let next = if *key == Key::ArrowUp {
                            line.checked_sub(1)
                        } else {
                            Some(line + 1)
                        };
                        match next.and_then(|n| layout.lines.get(n)) {
                            Some(l) => layout.cursor_at(x, l.baseline),
                            // Past the first or last line: the text's start or end.
                            None if *key == Key::ArrowUp => Some(0),
                            None => Some(self.text.chars().count()),
                        }
                    }
                    (false, Key::Home | Key::End) => Self::line_ends(layout, caret().1)
                        .map(|(a, b)| if *key == Key::Home { a } else { b }),
                    (false, Key::ArrowLeft | Key::ArrowRight) if modifiers.mac_cmd => {
                        use egui::text_selection::text_cursor_state as words;
                        let to = if *key == Key::ArrowLeft {
                            words::ccursor_previous_word(&self.text, cursor.primary)
                        } else {
                            words::ccursor_next_word(&self.text, cursor.primary)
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
        state.store(ui.ctx(), id);
    }

    /// The field over the text: keys, input method, pointer. `layout`: of the text as it was
    /// before this frame's keys. `still`: the pointer is busy with something else (it moves the
    /// text, or resizes its box), and what is selected stays.
    pub fn field(
        &mut self,
        ui: &mut Ui,
        id: Id,
        rect: Rect,
        place: &Place<'_>,
        layout: Option<&TextLayout>,
        still: bool,
    ) -> Field {
        self.arrows(ui, id, layout);
        let size = (self.font_size as f32 * place.scale).max(4.0);
        let mut layouter = |ui: &Ui, buffer: &dyn egui::TextBuffer, _width: f32| {
            let job = egui::text::LayoutJob::simple(
                buffer.as_str().to_owned(),
                FontId::proportional(size),
                Color32::WHITE,
                f32::INFINITY,
            );
            ui.painter().layout_job(job)
        };
        let mut buffer = Buffer {
            text: &mut self.text,
            edits: &mut self.edits,
            deleted: false,
        };
        let before = egui::TextEdit::load_state(ui.ctx(), id);
        let before = before.and_then(|s| s.cursor.char_range());
        let edit = egui::TextEdit::multiline(&mut buffer)
            .id(id)
            .frame(egui::Frame::NONE)
            .layouter(&mut layouter)
            .desired_width(rect.width())
            .desired_rows(1)
            .margin(egui::Margin::ZERO)
            .min_size(rect.size());
        let shown = ui
            .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.set_opacity(0.0);
                edit.show(ui)
            })
            .inner;
        let response = shown.response.response.clone();
        if !self.focused {
            response.request_focus();
            self.focused = true;
        }
        let first = self.first_cursor(place, layout);
        let pointer = match still {
            true => before,
            false => self.dragged(ui, rect, place, layout, before),
        };
        let own = pointer.or(first);
        let cursor = own.or(shown.cursor_range);
        if own.is_some() || (cursor.is_none() && response.has_focus()) {
            let mut state = shown.state;
            // (Else at the end.)
            let end = || CCursorRange::one(CCursor::new(self.text.chars().count()));
            state.cursor.set_char_range(cursor.or_else(|| Some(end())));
            state.store(ui.ctx(), id);
        }
        let active = (response.has_focus() || own.is_some()) && cursor.is_some();
        if active && let Some(cursor) = cursor {
            let [a, b] = cursor.sorted_cursors();
            self.selection = (a.index != b.index).then_some(a.index.0..b.index.0);
            self.caret = a.index.0;
        }
        Field {
            cursor,
            changed: response.changed(),
            active,
            response,
        }
    }

    /// Whether it is over. A press beside the text that keeps it holds the keyboard until it is
    /// released, also when the text never lost it. Held longer, the keyboard came back here from
    /// the next field it went to (an accessibility press on the font size, #1180).
    pub fn ends(&mut self, ui: &Ui, field: &Field, keys: Keys) -> Option<End> {
        let stays = self.stays;
        if !ui.input(|i| i.pointer.any_down()) {
            self.stays = false;
        }
        let out = &field.response;
        if stays && !keys.escape && !keys.commit && !out.has_focus() {
            out.request_focus();
            None
        } else if keys.escape {
            Some(End::Cancel)
        } else if keys.commit {
            if self.text.ends_with('\n') {
                // The Enter of Ctrl+Enter is not part of the text.
                let n = self.text.chars().count();
                self.text.pop();
                self.edits.push(TextReplacement {
                    range: n - 1..n,
                    text: String::new(),
                });
            }
            self.selection = None;
            Some(End::Commit)
        } else {
            (out.lost_focus() && !out.has_focus()).then_some(End::Left)
        }
    }

    // ---- what is seen -----------------------------------------------------------------

    /// What is selected, in `color`, and the caret, with the input method's window beside it.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &self,
        ui: &Ui,
        p: &Painter,
        place: &Place<'_>,
        layout: Option<&TextLayout>,
        cursor: Option<CCursorRange>,
        color: Color32,
        caret: Stroke,
    ) {
        if let (Some(layout), Some(range)) = (layout, &self.selection) {
            let fill = color.gamma_multiply(0.5);
            for c in &layout.chars {
                if c.source.start >= range.end || c.source.end <= range.start {
                    continue;
                }
                let [a, b] = layout.caret_edge(c, false);
                let [d, e] = layout.caret_edge(c, true);
                let corners = [a, b, e, d].map(|p| (place.screen)([p.x, p.y]));
                p.add(egui::Shape::convex_polygon(
                    corners.to_vec(),
                    fill,
                    Stroke::NONE,
                ));
            }
        }
        if let Some(c) = cursor {
            let edge = self.caret(layout, c.primary.index.0).0;
            let edge = edge.map(|p| (place.screen)(p));
            p.line_segment(edge, caret);
            ui.ctx().output_mut(|out| {
                if let Some(ime) = &mut out.ime {
                    ime.cursor_rect = Rect::from_two_pos(edge[0], edge[1]).expand(1.0);
                }
            });
        }
    }

    // ---- its box ----------------------------------------------------------------------

    /// The handle of the box at `pos`, and the box.
    pub fn handle_at(&self, place: &Place<'_>, pos: Pos2) -> Option<(usize, TextBox)> {
        let b = self.text_box?;
        let near = |h: &[f64; 2]| (place.screen)(*h).distance(pos) <= 6.0;
        let at = box_handles(b).iter().position(near)?;
        Some((at, b))
    }

    pub fn paint_box(&self, p: &Painter, place: &Place<'_>) {
        let Some(b) = self.text_box else { return };
        let line = Stroke::new(1.0, Color32::from_gray(160));
        let around = corners(b).map(|p| (place.screen)(p));
        p.add(egui::Shape::closed_line(around.to_vec(), line));
        for h in box_handles(b) {
            let r = Rect::from_center_size((place.screen)(h), vec2(5.0, 5.0));
            p.rect_filled(r, 0.0, Color32::from_gray(30));
            p.rect_stroke(r, 0.0, line, egui::StrokeKind::Inside);
        }
    }
}

/// The box's handles: corners and edge middles clockwise from the top left.
pub fn box_handles((p, s): TextBox) -> [[f64; 2]; 8] {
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

/// The pointer over a handle.
pub fn handle_icon(handle: usize) -> CursorIcon {
    match handle {
        0 | 4 => CursorIcon::ResizeNwSe,
        2 | 6 => CursorIcon::ResizeNeSw,
        1 | 5 => CursorIcon::ResizeVertical,
        _ => CursorIcon::ResizeHorizontal,
    }
}

/// `start` with handle `h` dragged to `q` (in the text's coordinates): the opposite side stays
/// (`center`: the middle stays, both sides move); `proportional` keeps the width to height ratio.
pub fn resized(start: TextBox, h: usize, q: [f64; 2], proportional: bool, center: bool) -> TextBox {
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

/// The curly quote for a typed straight one: opening after a space, an opening bracket or at the
/// start, else closing.
fn curly(double: bool, prior: Option<char>) -> &'static str {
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

/// The text of the field; every change is noted, including repeated identical letters.
struct Buffer<'t> {
    text: &'t mut String,
    edits: &'t mut Vec<TextReplacement>,
    deleted: bool,
}

impl egui::TextBuffer for Buffer<'_> {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        self.text
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Buffer<'static>>()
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

    fn delete_char_range(&mut self, range: Range<egui::text::CharIndex>) {
        if !range.is_empty() {
            self.edits.push(TextReplacement {
                range: range.start.0..range.end.0,
                text: String::new(),
            });
            self.text.delete_char_range(range);
            self.deleted = true;
        }
    }

    /// Undo and redo hand over the whole text: record only the part between the common prefix and
    /// suffix (like `TextDocument::set_text`), so the untouched characters keep their styles.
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

#[cfg(test)]
mod tests {
    use egui::TextBuffer as _;

    use super::*;

    #[test]
    fn undo_replacements_keep_the_unchanged_characters() {
        let mut text = String::from("Hello brave world");
        let mut edits = Vec::new();
        let mut buffer = Buffer {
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

    #[test]
    fn quotes_open_after_spaces_and_brackets_and_close_after_text() {
        assert_eq!(curly(true, None), "\u{201c}");
        assert_eq!(curly(true, Some('a')), "\u{201d}");
        assert_eq!(curly(false, Some('(')), "\u{2018}");
        assert_eq!(curly(false, Some('t')), "\u{2019}");
    }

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
