//! The menu bar drawn in the window, where the system's own is not used: on
//! Linux, on Android, and on Windows without its title bar.
//!
//! The shell hands over its menus ([`Menus`]) and a place, and gets back how
//! far the bar reaches and the id of the chosen line ([`Shown`]), which it runs
//! as it runs a system menu's. Only the open menu's lines are asked for. The
//! look is that of BAE's other menus.
//!
//! While a menu is open the rest of the window sees neither the pointer nor
//! the keyboard ([`MenuBar::rest`]), as with a system menu: a text field keeps
//! the focus and what is selected in it, so Copy and Paste chosen in the bar
//! still go there.

use std::ops::Range;
use std::sync::Arc;

use egui::containers::menu::menu_style;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Color32, Context, Frame, Galley, Layout, Popup, PopupCloseBehavior, PopupKind, Rect,
    RectAlign, Response, ScrollArea, Sense, Stroke, TextStyle, Ui, UiBuilder, Vec2, WidgetType,
    pos2, vec2,
};

use crate::a11y::Accessible as _;
use crate::theme::color;
use crate::widgets::{SUBMENU_ARROW, paint_check};

/// Left and right of a title.
const TITLE_PAD: f32 = 8.0;
/// Where the check marks are.
const CHECKS: f32 = 18.0;
/// Between a line's title and its shortcut.
const GAP: f32 = 28.0;
/// Right of a line, where a submenu's arrow is.
const ARROW: f32 = 14.0;
/// Height of a separator.
const SEPARATOR: f32 = 9.0;
/// Between an open menu and the window's edge.
const EDGE: f32 = 8.0;
/// The menu of the titles that do not fit, and what opens it.
pub(crate) const MORE: usize = usize::MAX;
const MORE_TEXT: &str = "»";

/// A title of the bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Title {
    /// As the native menus take it: `&` before the letter that opens the menu
    /// with Alt, `&&` for one `&`.
    pub text: String,
    pub enabled: bool,
}

/// One line of an open menu; texts as in [`Title::text`].
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Separator,
    Item {
        /// What [`Shown::chosen`] says.
        id: String,
        text: String,
        enabled: bool,
        /// A check mark (`Some(true)`), or a line that can have one.
        checked: Option<bool>,
        /// The shortcut, as it is shown.
        keys: Option<String>,
    },
    Submenu {
        text: String,
        enabled: bool,
        lines: Vec<Line>,
    },
}

/// Where the bar reads the menus from.
pub trait Menus {
    fn titles(&self) -> Vec<Title>;
    /// The lines of the menu under title `menu`; asked for while it is open.
    fn lines(&self, menu: usize) -> Vec<Line>;
}

/// What [`MenuBar::show`] drew.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The right edge of the last title: the rest of the row is free.
    pub right: f32,
    /// The [`Line::Item::id`] of the line that was chosen.
    pub chosen: Option<String>,
}

/// Which menu is open, and what is lit in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Place {
    /// The title's index ([`MORE`]: that of the titles that do not fit).
    pub title: usize,
    /// The lit line of each level: `[2, 5]` is line 5 of line 2's submenu.
    pub lit: Vec<usize>,
    /// How many submenus are open: a submenu's line can be lit while it is not.
    pub open: usize,
}

impl Place {
    fn at(title: usize) -> Self {
        Self {
            title,
            ..Self::default()
        }
    }

    fn is_lit(&self, level: usize, line: usize) -> bool {
        self.lit.get(level) == Some(&line)
    }

    /// The pointer is on `line` of `level`: what was open below closes.
    fn point(&mut self, level: usize, line: usize, enabled: bool, submenu: bool) {
        self.lit.truncate(level);
        if enabled {
            self.lit.push(line);
        }
        self.open = level + usize::from(enabled && submenu);
    }
}

/// The bar of one window; the shell keeps it between frames.
#[derive(Debug, Default)]
pub struct MenuBar {
    /// `None`: no menu is open.
    pub(crate) place: Option<Place>,
    /// The pointer says what is lit; keys do until it moves again.
    pub(crate) by_pointer: bool,
    /// The letters that choose a title or a line are underlined.
    pub(crate) letters: bool,
    /// The title the pointer went down on.
    pressed: Option<usize>,
    /// A menu is or was open in this frame.
    busy: bool,
    /// The window had the keyboard in the last frame.
    focused: bool,
    /// Where the open submenus were in the last frame, the outermost first.
    submenus: Vec<Rect>,
}

/// A text without its `&`s, and where the marked letter is.
pub(crate) struct Label {
    pub text: String,
    pub letter: Option<Range<usize>>,
}

impl Label {
    pub fn new(native: &str) -> Self {
        let mut text = String::with_capacity(native.len());
        let mut letter = None;
        let mut chars = native.chars();
        while let Some(c) = chars.next() {
            if c != '&' {
                text.push(c);
                continue;
            }
            match chars.next() {
                Some(c) => {
                    if c != '&' && letter.is_none() {
                        letter = Some(text.len()..text.len() + c.len_utf8());
                    }
                    text.push(c);
                }
                None => text.push('&'),
            }
        }
        Self { text, letter }
    }

    fn galley(&self, ui: &Ui, ink: Color32, underlined: bool) -> Arc<Galley> {
        let plain = TextFormat::simple(TextStyle::Button.resolve(ui.style()), ink);
        let mut job = LayoutJob::default();
        let letter = self.letter.clone().filter(|_| underlined);
        let Range { start, end } = letter.unwrap_or(0..0);
        let marked = TextFormat {
            underline: Stroke::new(1.0, ink),
            ..plain.clone()
        };
        job.append(&self.text[..start], 0.0, plain.clone());
        job.append(&self.text[start..end], 0.0, marked);
        job.append(&self.text[end..], 0.0, plain);
        ui.painter().layout_job(job)
    }
}

/// How many titles fit in `room`, with room for [`MORE_TEXT`] if not all do.
fn fitting(widths: &[f32], more: f32, room: f32) -> usize {
    if widths.iter().sum::<f32>() <= room {
        return widths.len();
    }
    let mut right = more;
    widths
        .iter()
        .take_while(|w| {
            right += **w;
            right <= room
        })
        .count()
}

impl MenuBar {
    /// Whether one of its menus is open.
    pub fn is_open(&self) -> bool {
        self.place.is_some()
    }

    /// Closes the open menu.
    pub fn close(&mut self) {
        self.place = None;
    }

    /// Draws the titles in `rect` from its left, and the open menu under its
    /// title. Titles that do not fit are in a last menu, [`MORE_TEXT`].
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, menus: &dyn Menus) -> Shown {
        let was_open = self.is_open();
        let titles = menus.titles();
        let place = UiBuilder::new().id_salt("bae.menu-bar").max_rect(rect);
        let ui = &mut ui.new_child(place);
        let labels: Vec<Label> = titles.iter().map(|t| Label::new(&t.text)).collect();
        let width =
            |ui: &Ui, l: &Label| l.galley(ui, color::TEXT, false).size().x.ceil() + 2.0 * TITLE_PAD;
        let widths: Vec<f32> = labels.iter().map(|l| width(ui, l)).collect();
        let more = Label::new(MORE_TEXT);
        let more_width = width(ui, &more);
        let count = fitting(&widths, more_width, rect.width());

        if !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
            self.pressed = None;
        }
        self.by_pointer |= ui.input(|i| i.pointer.delta() != Vec2::ZERO);
        // Another program's window came to the front.
        let focused = ui.input(|i| i.focused);
        if self.focused && !focused {
            self.place = None;
        }
        self.focused = focused;

        let mut right = rect.left();
        let mut shown = Vec::with_capacity(count + 1);
        for (i, label) in labels.iter().enumerate().take(count) {
            let place =
                Rect::from_min_size(pos2(right, rect.top()), vec2(widths[i], rect.height()));
            right = place.right();
            let title = self.title(ui, place, i, label, titles[i].enabled);
            shown.push((i, title));
        }
        if count < titles.len() {
            let place =
                Rect::from_min_size(pos2(right, rect.top()), vec2(more_width, rect.height()));
            right = place.right();
            shown.push((MORE, self.title(ui, place, MORE, &more, true)));
        }

        let mut chosen = None;
        let open = self.place.as_ref().map(|p| p.title);
        // (The window got wider or narrower: its title may be gone.)
        match shown.iter().find(|(i, _)| Some(*i) == open) {
            Some((i, title)) => {
                let lines = match *i {
                    MORE => (count..titles.len())
                        .map(|i| Line::Submenu {
                            text: titles[i].text.clone(),
                            enabled: titles[i].enabled,
                            lines: menus.lines(i),
                        })
                        .collect(),
                    i => menus.lines(i),
                };
                let on_titles = shown.iter().any(|(_, t)| t.contains_pointer());
                chosen = self.menu(title, &lines, on_titles);
            }
            None => self.place = None,
        }
        self.busy = was_open || self.is_open();
        Shown { right, chosen }
    }

    /// Runs `add`, which draws the rest of the window: while a menu is open it
    /// gets no pointer and no keys.
    pub fn rest<R>(&self, ctx: &Context, add: impl FnOnce() -> R) -> R {
        if !self.busy {
            return add();
        }
        let (pointer, events) = ctx.input_mut(|i| {
            let pointer = std::mem::take(&mut i.pointer);
            (pointer, std::mem::take(&mut i.events))
        });
        let result = add();
        ctx.input_mut(|i| {
            i.pointer = pointer;
            i.events = events;
        });
        result
    }

    /// Draws a title; a press opens or closes its menu, and with another one
    /// open the pointer alone does.
    fn title(&mut self, ui: &Ui, rect: Rect, i: usize, label: &Label, enabled: bool) -> Response {
        let sense = match enabled {
            true => Sense::click(),
            false => Sense::hover(),
        };
        let title = ui.interact(rect, ui.id().with(i), sense);
        let (press, moved) =
            ui.input(|p| (p.pointer.primary_pressed(), p.pointer.delta() != Vec2::ZERO));
        // On the press as native menus do, else on the click (a press and its
        // release in one frame, or a screen reader's).
        let pressed = press && title.is_pointer_button_down_on();
        let is_open = |bar: &Self| bar.place.as_ref().is_some_and(|p| p.title == i);
        if pressed || title.clicked() && self.pressed != Some(i) {
            self.place = (!is_open(self)).then(|| Place::at(i));
            self.by_pointer = true;
            Popup::close_all(ui.ctx());
        } else if enabled && self.is_open() && !is_open(self) && moved && title.contains_pointer() {
            self.place = Some(Place::at(i));
        }
        if pressed {
            self.pressed = Some(i);
        }
        let open = is_open(self);
        if open || enabled && title.hovered() {
            let fill = match open {
                true => color::BUTTON_ON,
                false => color::HOVER,
            };
            ui.painter().rect_filled(rect, 0.0, fill);
        }
        let ink = match (enabled, open || title.hovered()) {
            (false, _) => color::TEXT_DISABLED,
            (true, true) => color::TEXT_STRONG,
            (true, false) => color::TEXT,
        };
        let galley = label.galley(ui, ink, self.letters);
        let at = rect.center() - galley.size() / 2.0;
        ui.painter().galley(at, galley, ink);
        title.labeled(WidgetType::Button, &label.text)
    }

    /// The open menu under `title`; the id of the line that was chosen.
    fn menu(&mut self, title: &Response, lines: &[Line], on_titles: bool) -> Option<String> {
        let ctx = &title.ctx;
        let mut place = self.place.take()?;
        let mut drawn = Drawn {
            place: &mut place,
            by_pointer: self.by_pointer,
            pointer_on: false,
            // The pointer went down on a title and is let go on a line.
            dragged: self.pressed.is_some() && ctx.input(|i| i.pointer.primary_released()),
            letters: self.letters,
            before: std::mem::take(&mut self.submenus),
            submenus: Vec::new(),
            chosen: None,
        };
        let room = ctx.content_rect().bottom() - title.rect.bottom() - EDGE;
        let popup = Popup::menu(title)
            .open(true)
            .close_behavior(PopupCloseBehavior::IgnoreClicks)
            .show(|ui| drawn.level(ui, lines, 0, room));
        let mut close = drawn.chosen.is_some();
        if let Some(popup) = popup {
            drawn.pointer_on |= is_on(&popup.response);
            // (Escape.)
            close |= popup.response.should_close();
        }
        close |= ctx.input(|i| i.pointer.any_pressed()) && !drawn.pointer_on && !on_titles;
        let Drawn {
            pointer_on,
            submenus,
            chosen,
            ..
        } = drawn;
        self.submenus = submenus;
        if self.by_pointer && !pointer_on {
            place.lit.truncate(place.open);
        }
        match close {
            true => ctx.request_repaint(),
            false => self.place = Some(place),
        }
        chosen
    }
}

/// The open menus of this frame.
struct Drawn<'a> {
    place: &'a mut Place,
    by_pointer: bool,
    /// The pointer is on one of them.
    pointer_on: bool,
    dragged: bool,
    letters: bool,
    /// [`MenuBar::submenus`], and this frame's.
    before: Vec<Rect>,
    submenus: Vec<Rect>,
    chosen: Option<String>,
}

/// What a line shows besides its title.
enum End<'a> {
    Keys(Option<&'a str>),
    Arrow,
}

impl Drawn<'_> {
    /// The menu of `level`, scrolling when it is higher than `room`.
    fn level(&mut self, ui: &mut Ui, lines: &[Line], level: usize, room: f32) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let row = ui.spacing().interact_size.y + 2.0;
        let height = |line: &Line| match line {
            Line::Separator => SEPARATOR,
            _ => row,
        };
        let size = vec2(width_of(ui, lines), row);
        let room = (room - ui.spacing().menu_margin.sum().y).max(4.0 * row);
        if lines.iter().map(height).sum::<f32>() <= room {
            self.lines(ui, lines, level, size);
            return;
        }
        ScrollArea::vertical()
            .max_height(room)
            .show(ui, |ui| self.lines(ui, lines, level, size));
    }

    fn lines(&mut self, ui: &mut Ui, lines: &[Line], level: usize, size: Vec2) {
        for (i, line) in lines.iter().enumerate() {
            match line {
                Line::Separator => separator(ui, size.x),
                Line::Item {
                    id,
                    text,
                    enabled,
                    checked,
                    keys,
                } => {
                    let label = Label::new(text);
                    let end = End::Keys(keys.as_deref());
                    let checks = checked.unwrap_or(false);
                    let drawn = self.line(ui, size, (level, i), &label, *enabled, checks, end);
                    let drawn = match checked {
                        Some(on) => drawn.labeled_toggle(WidgetType::Checkbox, &label.text, *on),
                        None => drawn.labeled(WidgetType::Button, &label.text),
                    };
                    if drawn.clicked() || *enabled && self.dragged && drawn.contains_pointer() {
                        self.chosen = Some(id.clone());
                    }
                }
                Line::Submenu {
                    text,
                    enabled,
                    lines,
                } => {
                    let label = Label::new(text);
                    let drawn = self
                        .line(ui, size, (level, i), &label, *enabled, false, End::Arrow)
                        .labeled(WidgetType::Button, &label.text);
                    if drawn.clicked() {
                        self.place.point(level, i, true, true);
                    }
                    if self.place.is_lit(level, i) && self.place.open > level {
                        self.submenu(ui, &drawn, lines, level + 1);
                    }
                }
            }
        }
    }

    /// The submenu of `line`, beside it: on the left where there is no room on
    /// the right.
    fn submenu(&mut self, ui: &Ui, line: &Response, lines: &[Line], level: usize) {
        let frame = Frame::menu(ui.style());
        let margin = frame.total_margin().sum();
        // Its first line is as high as this one.
        let mut at = line.clone();
        at.interact_rect = at.interact_rect.expand2(vec2(0.0, margin.y / 2.0));
        let room = ui.ctx().content_rect().height() - 2.0 * EDGE;
        let popup = Popup::from_response(&at)
            .id(line.id.with("submenu"))
            .kind(PopupKind::Menu)
            .open(true)
            .align(RectAlign::RIGHT_START)
            .layout(Layout::top_down_justified(Align::Min))
            .gap(margin.x / 2.0 + 2.0)
            .style(menu_style)
            .frame(frame)
            .close_behavior(PopupCloseBehavior::IgnoreClicks)
            .show(|ui| {
                // A press on the line brings its own menu to the front.
                if line.is_pointer_button_down_on() || line.clicked() {
                    ui.ctx().move_to_top(ui.layer_id());
                }
                self.level(ui, lines, level, room);
            });
        if let Some(popup) = popup {
            self.pointer_on |= is_on(&popup.response);
            // (Deeper ones are in already.)
            self.submenus.insert(0, popup.response.rect);
        }
    }

    /// Draws a line: check mark, title, then its shortcut or the arrow.
    #[expect(clippy::too_many_arguments)]
    fn line(
        &mut self,
        ui: &mut Ui,
        size: Vec2,
        (level, i): (usize, usize),
        label: &Label,
        enabled: bool,
        checked: bool,
        end: End<'_>,
    ) -> Response {
        let sense = match enabled {
            true => Sense::click(),
            false => Sense::hover(),
        };
        let (rect, response) = ui.allocate_exact_size(size, sense);
        if self.by_pointer && response.contains_pointer() && !self.place.is_lit(level, i) {
            // On its way into the open submenu it may cross other lines.
            let on_its_way = self.place.open > level
                && self
                    .before
                    .get(level)
                    .is_some_and(|submenu| ui.input(|i| i.pointer.is_moving_towards_rect(submenu)));
            match on_its_way {
                true => ui.ctx().request_repaint(),
                false => {
                    let submenu = matches!(end, End::Arrow);
                    self.place.point(level, i, enabled, submenu);
                }
            }
        }
        let lit = enabled && self.place.is_lit(level, i);
        if lit && !self.by_pointer && !ui.clip_rect().contains_rect(rect) {
            ui.scroll_to_rect(rect, None);
        }
        if !ui.is_rect_visible(rect) {
            return response;
        }
        if lit {
            ui.painter().rect_filled(rect, 3.0, color::BUTTON_ON);
        }
        let ink = match (enabled, lit) {
            (false, _) => color::TEXT_DISABLED,
            (true, true) => color::TEXT_STRONG,
            (true, false) => color::TEXT,
        };
        if checked {
            let place = pos2(rect.left() + CHECKS / 2.0, rect.center().y);
            let place = Rect::from_center_size(place, vec2(12.0, 12.0));
            paint_check(ui.painter(), place, ink);
        }
        let y = |g: &Galley| rect.center().y - g.size().y / 2.0;
        let galley = label.galley(ui, ink, self.letters);
        let at = pos2(rect.left() + CHECKS, y(&galley));
        ui.painter().galley(at, galley, ink);
        let (text, ink, room) = match end {
            End::Arrow => (SUBMENU_ARROW, ink, 4.0),
            End::Keys(Some(keys)) if lit => (keys, ink, ARROW),
            End::Keys(Some(keys)) => (keys, color::TEXT_DIM, ARROW),
            End::Keys(None) => return response,
        };
        let font = TextStyle::Button.resolve(ui.style());
        let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
        let at = pos2(rect.right() - room - galley.size().x, y(&galley));
        ui.painter().galley(at, galley, ink);
        response
    }
}

/// Whether the pointer is on `popup`. Not `contains_pointer`: for a popup that is moved to stay in
/// the window, that one asks about the place it had before.
fn is_on(popup: &Response) -> bool {
    popup.ctx.rect_contains_pointer(popup.layer_id, popup.rect)
}

fn separator(ui: &mut Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, SEPARATOR), Sense::hover());
    let y = rect.center().y;
    ui.painter()
        .hline(rect.x_range(), y, Stroke::new(1.0, color::DIVIDER));
}

/// The width all of `lines` get.
fn width_of(ui: &Ui, lines: &[Line]) -> f32 {
    let font = TextStyle::Button.resolve(ui.style());
    let wide = |text: String| {
        let galley = ui.painter().layout_no_wrap(text, font.clone(), color::TEXT);
        galley.size().x
    };
    let (mut titles, mut ends) = (0.0_f32, 0.0_f32);
    for line in lines {
        let (text, keys) = match line {
            Line::Separator => continue,
            Line::Item { text, keys, .. } => (text, keys.clone()),
            Line::Submenu { text, .. } => (text, None),
        };
        titles = titles.max(wide(Label::new(text).text));
        ends = keys.map_or(ends, |k| ends.max(GAP + wide(k)));
    }
    (CHECKS + titles + ends + ARROW).ceil().max(120.0)
}

/// The strip at the top of `ui` for a bar with a row of its own (Linux and
/// Android), and what is left below it.
pub fn row(ui: &mut Ui) -> (Rect, Ui) {
    let height = ui.spacing().interact_size.y + 6.0;
    let (strip, below) = ui
        .max_rect()
        .split_top_bottom_at_y(ui.max_rect().top() + height);
    crate::theme::bar_fill(ui.painter(), strip, color::PANEL);
    let below = UiBuilder::new()
        .id_salt("bae.below-menu-bar")
        .max_rect(below)
        .layout(Layout::top_down(Align::Min));
    (strip, ui.new_child(below))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Id, Modifiers, PointerButton, Pos2, RawInput};

    struct Two;

    impl Menus for Two {
        fn titles(&self) -> Vec<Title> {
            ["&File", "&Edit", "Effects && &Presets", "&Window"]
                .map(|text| Title {
                    text: text.into(),
                    enabled: true,
                })
                .into()
        }
        fn lines(&self, menu: usize) -> Vec<Line> {
            let item = |id: &str, enabled, checked| Line::Item {
                id: format!("{menu}.{id}"),
                text: id.into(),
                enabled,
                checked,
                keys: Some("Ctrl+C".into()),
            };
            vec![
                item("copy", true, None),
                item("grey", false, None),
                Line::Separator,
                item("on", true, Some(true)),
                Line::Submenu {
                    text: "More".into(),
                    enabled: true,
                    lines: (0..400).map(|i| item(&i.to_string(), true, None)).collect(),
                },
            ]
        }
    }

    /// A window with the bar and a text field under it.
    struct Window {
        ctx: Context,
        bar: MenuBar,
        text: String,
        size: egui::Vec2,
        shown: Option<Shown>,
        time: f64,
        /// Labels and places of what was drawn, as a screen reader gets them.
        nodes: Vec<(String, Rect)>,
    }

    impl Window {
        fn new(width: f32) -> Self {
            let ctx = crate::testing::ctx_with_fonts();
            ctx.enable_accesskit();
            let mut window = Self {
                ctx,
                bar: MenuBar::default(),
                text: "some words".into(),
                size: vec2(width, 400.0),
                shown: None,
                time: 0.0,
                nodes: Vec::new(),
            };
            window.frame(Vec::new());
            window
        }

        fn frame(&mut self, events: Vec<Event>) -> Option<String> {
            self.time += 0.1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                focused: true,
                events,
                ..Default::default()
            };
            let (bar, text, shown) = (&mut self.bar, &mut self.text, &mut self.shown);
            let mut out = self.ctx.run_ui(input, |ui| {
                let (strip, mut below) = row(ui);
                *shown = Some(bar.show(ui, strip, &Two));
                bar.rest(&ui.ctx().clone(), || {
                    below.add_space(250.0);
                    below.add(egui::TextEdit::singleline(text).id(Id::new("words")))
                });
            });
            out.textures_delta.clear();
            let nodes = out.platform_output.accesskit_update.unwrap().nodes;
            self.nodes = nodes
                .iter()
                .filter_map(|(_, n)| {
                    let b = n.bounds()?;
                    let min = pos2(b.x0 as f32, b.y0 as f32);
                    let max = pos2(b.x1 as f32, b.y1 as f32);
                    Some((n.label()?.to_owned(), Rect::from_min_max(min, max)))
                })
                .collect();
            self.shown.as_ref().unwrap().chosen.clone()
        }

        fn place(&self, label: &str) -> Pos2 {
            let found = self.nodes.iter().find(|(l, _)| l == label);
            found
                .unwrap_or_else(|| panic!("no {label}: {:?}", self.nodes))
                .1
                .center()
        }

        fn has(&self, label: &str) -> bool {
            self.nodes.iter().any(|(l, _)| l == label)
        }

        fn button(at: Pos2, pressed: bool) -> Vec<Event> {
            vec![
                Event::PointerMoved(at),
                Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        }

        fn point(&mut self, at: Pos2) {
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(Vec::new());
        }

        fn click(&mut self, at: Pos2) -> Option<String> {
            self.point(at);
            let down = self.frame(Self::button(at, true));
            let up = self.frame(Self::button(at, false));
            self.frame(Vec::new());
            down.or(up)
        }
    }

    #[test]
    fn a_menu_opens_and_its_line_is_chosen() {
        let mut w = Window::new(600.0);
        assert!(!w.has("copy"));
        assert_eq!(w.click(w.place("Edit")), None);
        assert!(w.bar.is_open() && w.has("copy") && w.has("grey"));
        // A greyed line does nothing.
        assert_eq!(w.click(w.place("grey")), None);
        assert!(w.bar.is_open());
        assert_eq!(w.click(w.place("on")).as_deref(), Some("1.on"));
        assert!(!w.bar.is_open() && !w.has("copy"));
        // The same title opens and closes it.
        w.click(w.place("File"));
        assert!(w.bar.is_open());
        w.click(w.place("File"));
        assert!(!w.bar.is_open());
    }

    #[test]
    fn the_pointer_goes_from_menu_to_menu() {
        let mut w = Window::new(600.0);
        w.point(w.place("Edit"));
        assert!(!w.bar.is_open());
        w.click(w.place("File"));
        w.point(w.place("Edit"));
        assert_eq!(w.click(w.place("copy")).as_deref(), Some("1.copy"));
        // Down on the title, let go on a line.
        w.point(w.place("File"));
        w.frame(Window::button(w.place("File"), true));
        w.frame(Vec::new());
        let line = w.place("copy");
        w.frame(vec![Event::PointerMoved(line)]);
        let up = w.frame(Window::button(line, false));
        assert_eq!(up.as_deref(), Some("0.copy"));
    }

    #[test]
    fn a_press_elsewhere_and_escape_close_it() {
        let mut w = Window::new(600.0);
        w.click(w.place("File"));
        w.click(pos2(580.0, 380.0));
        assert!(!w.bar.is_open());
        w.click(w.place("File"));
        w.frame(vec![Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(!w.bar.is_open());
    }

    #[test]
    fn a_long_submenu_stays_in_the_window() {
        let mut w = Window::new(600.0);
        w.click(w.place("File"));
        w.point(w.place("More"));
        w.frame(Vec::new());
        let first = w.place("0");
        assert!(first.y > 0.0 && first.y < 400.0, "{first:?}");
        assert_eq!(w.click(first).as_deref(), Some("0.0"));
        assert!(!w.bar.is_open());
    }

    #[test]
    fn a_submenu_follows_the_pointer_and_the_place() {
        let mut w = Window::new(600.0);
        w.click(w.place("File"));
        w.point(w.place("More"));
        assert!(w.has("0"));
        w.point(w.place("copy"));
        assert!(!w.has("0"));
        // Keys: the submenu's line is lit and closed, then open at a line far down.
        w.bar.by_pointer = false;
        w.bar.place = Some(Place {
            title: 0,
            lit: vec![4],
            open: 0,
        });
        w.frame(Vec::new());
        assert!(!w.has("0"));
        w.bar.place = Some(Place {
            title: 0,
            lit: vec![4, 390],
            open: 1,
        });
        for _ in 0..30 {
            w.frame(Vec::new());
        }
        let lit = w.place("390");
        assert!(lit.y > 0.0 && lit.y < 400.0, "{lit:?}");
    }

    #[test]
    fn a_text_field_keeps_the_focus() {
        let mut w = Window::new(600.0);
        let words = Id::new("words");
        w.ctx.memory_mut(|m| m.request_focus(words));
        w.frame(Vec::new());
        w.click(w.place("Edit"));
        assert!(w.ctx.text_edit_focused());
        assert_eq!(w.click(w.place("copy")).as_deref(), Some("1.copy"));
        assert_eq!(w.ctx.memory(|m| m.focused()), Some(words));
        // A click elsewhere in the window takes it as before.
        w.click(pos2(580.0, 380.0));
        assert!(!w.ctx.text_edit_focused());
    }

    #[test]
    fn titles_that_do_not_fit_are_in_the_last_menu() {
        let mut w = Window::new(600.0);
        let all = w.shown.clone().unwrap().right;
        assert!(all < 600.0 && w.has("Effects & Presets") && !w.has(MORE_TEXT));
        w.size.x = all - 10.0;
        w.frame(Vec::new());
        assert!(w.has("File") && !w.has("Window") && w.shown.clone().unwrap().right <= w.size.x);
        w.click(w.place(MORE_TEXT));
        w.point(w.place("Window"));
        w.frame(Vec::new());
        assert_eq!(w.click(w.place("copy")).as_deref(), Some("3.copy"));
    }

    #[test]
    fn marks_are_not_shown_as_text() {
        let label = Label::new("Effects && &Presets");
        assert_eq!(label.text, "Effects & Presets");
        assert_eq!(&label.text[label.letter.unwrap()], "P");
        let label = Label::new("文件(&F)");
        assert_eq!(label.text, "文件(F)");
        assert_eq!(&label.text[label.letter.unwrap()], "F");
        assert!(Label::new("a && b").letter.is_none());
        assert_eq!(fitting(&[10.0, 10.0, 10.0], 5.0, 30.0), 3);
        assert_eq!(fitting(&[10.0, 10.0, 10.0], 5.0, 29.0), 2);
        assert_eq!(fitting(&[10.0, 10.0, 10.0], 5.0, 12.0), 0);
    }
}
