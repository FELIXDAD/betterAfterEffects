//! AE-style common controls.
//!
//! These widgets only edit the values they are given. Callers turn the edits
//! into `bae-model` commands; `drag_started` / `drag_stopped` on the returned
//! response mark the boundaries of one undo step while scrubbing.

use std::ops::RangeInclusive;

use egui::text::LayoutJob;
use egui::{
    Color32, CursorIcon, FontId, Id, Key, Modifiers, Pos2, Rect, Response, Sense, Stroke, TextEdit,
    TextFormat, Ui, Vec2, Widget, pos2, vec2,
};

use crate::a11y::Accessible as _;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::{self, color};

/// Reads typed text as a value ([`HotNumber::text`]).
type ParseText<'a> = &'a dyn Fn(&str) -> Option<f64>;

/// What the keys do in a number that is typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NumberKeys {
    /// Esc leaves the value as it was; Shift and an arrow go ten further.
    #[default]
    AfterEffects,
    /// As measured in Illustrator 30.1 (docs/reference/ai/interaction, AI-STROKE-034 to 041,
    /// AI-TRANSFORM-026 to 038): Esc keeps what was typed, as Enter does; Shift and an arrow go to
    /// the next full ten; a mouse wheel over the number steps it, too.
    Illustrator,
}

impl NumberKeys {
    fn step(self, from: f64, by: f64) -> f64 {
        match self {
            NumberKeys::Illustrator if by >= 10.0 => ((from / 10.0).floor() + 1.0) * 10.0,
            NumberKeys::Illustrator if by <= -10.0 => ((from / 10.0).ceil() - 1.0) * 10.0,
            _ => from + by,
        }
    }

    /// How far a wheel over `at` goes: 1 for a notch, 10 with Shift. (Two fingers on a trackpad
    /// are no wheel: they would change numbers while a panel is scrolled.)
    fn wheel(self, ui: &Ui, at: egui::Rect) -> Option<f64> {
        if self != NumberKeys::Illustrator || !ui.is_enabled() || !ui.rect_contains_pointer(at) {
            return None;
        }
        ui.input_mut(|i| {
            let mut by = 0.0;
            for event in &i.events {
                if let egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta,
                    modifiers,
                    ..
                } = event
                {
                    // (macOS turns the wheel sideways with Shift.)
                    let along = if delta.y != 0.0 { delta.y } else { delta.x };
                    let far = if modifiers.shift { 10.0 } else { 1.0 };
                    if along != 0.0 {
                        by += f64::from(along.signum()) * far;
                    }
                }
            }
            if by == 0.0 {
                return None;
            }
            i.smooth_scroll_delta = Vec2::ZERO;
            Some(by)
        })
    }
}

/// Whether a number that is [live](HotNumber::live) is still being typed.
pub fn is_typed(ui: &Ui, number: &Response) -> bool {
    let typed = ui.data(|d| d.get_temp::<bool>(number.id.with("typed")));
    typed.unwrap_or(false)
}

/// Hot text: a blue number that changes when dragged and turns into a text
/// field when clicked, like AE's property values.
pub struct HotNumber<'a> {
    value: &'a mut f64,
    speed: f64,
    decimals: usize,
    suffix: &'a str,
    range: RangeInclusive<f64>,
    width: Option<f32>,
    boxed: Option<f32>,
    font: FontId,
    /// Accessibility name (the property, e.g. "Position X").
    label: &'a str,
    tint: Color32,
    mixed: bool,
    /// Custom text for a value (a timecode …) and the parser of typed text.
    display: Option<&'a dyn Fn(f64) -> String>,
    parse: Option<ParseText<'a>>,
    edit_now: bool,
    keys: NumberKeys,
    live: bool,
    round: Option<(Id, u8)>,
}

impl<'a> HotNumber<'a> {
    pub fn new(value: &'a mut f64) -> Self {
        Self {
            value,
            speed: 1.0,
            decimals: 0,
            suffix: "",
            range: f64::NEG_INFINITY..=f64::INFINITY,
            width: None,
            boxed: None,
            font: theme::body(),
            label: "",
            tint: color::ACCENT,
            mixed: false,
            display: None,
            parse: None,
            edit_now: false,
            keys: NumberKeys::default(),
            live: false,
            round: None,
        }
    }

    pub fn keys(mut self, keys: NumberKeys) -> Self {
        self.keys = keys;
        self
    }

    /// Tab stays among the numbers with this `id`, the lowest `turn` first, and goes from the last
    /// to the first again.
    pub fn round(mut self, id: Id, turn: u8) -> Self {
        self.round = Some((id, turn));
        self
    }

    /// Each character that is typed changes the value at once; [`is_typed`] says until when.
    pub fn live(mut self, live: bool) -> Self {
        self.live = live;
        self
    }

    /// Open the text field now with the value selected, so typing replaces it
    /// (a dialog's first value, as AE opens it).
    pub fn edit_now(mut self, edit: bool) -> Self {
        self.edit_now = edit;
        self
    }

    /// Leave the field blank until the user chooses a common value.
    pub fn mixed(mut self, mixed: bool) -> Self {
        self.mixed = mixed;
        self
    }

    /// Show values as `display` gives them (a timecode for a time) and read
    /// typed text with `parse` instead of as a number.
    pub fn text(
        mut self,
        display: &'a dyn Fn(f64) -> String,
        parse: &'a dyn Fn(&str) -> Option<f64>,
    ) -> Self {
        self.display = Some(display);
        self.parse = Some(parse);
        self
    }

    /// Color of the number (AE: blue; red when an expression drives it).
    pub fn tint(mut self, tint: Color32) -> Self {
        self.tint = tint;
        self
    }

    /// What the number is, for screen readers (the property name, translated).
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = label;
        self
    }

    /// Value change per point dragged (before modifiers).
    pub fn speed(mut self, speed: f64) -> Self {
        self.speed = speed;
        self
    }

    pub fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals;
        self
    }

    /// Unit drawn after the number in normal text color, e.g. `%` or `°`.
    pub fn suffix(mut self, suffix: &'a str) -> Self {
        self.suffix = suffix;
        self
    }

    pub fn range(mut self, range: RangeInclusive<f64>) -> Self {
        self.range = range;
        self
    }

    /// Fixed field width with the gray underline used in the Properties panel.
    pub fn field_width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// AE's number in a dialog: `width` pt for the number and its unit, and
    /// a field that big when it is edited.
    pub fn boxed(mut self, width: f32) -> Self {
        self.boxed = Some(width);
        self
    }

    pub fn font(mut self, font: FontId) -> Self {
        self.font = font;
        self
    }

    fn format(&self, v: f64) -> String {
        match self.display {
            Some(f) => f(v),
            None => format!("{:.*}", self.decimals, v),
        }
    }
}

/// Persistent per-widget scrub/edit state.
#[derive(Clone, Default)]
struct HotState {
    editing: Option<String>,
    /// The text field appears this frame and takes the focus then (focusing an
    /// id that is not drawn yet leaves accesskit with a focus outside its tree).
    focus: bool,
    /// Sub-step drag remainder so slow drags still add up.
    carry: f64,
    /// Just opened: the first typed character (or paste, Backspace, Delete)
    /// replaces the whole value, as when AE selects it all.
    fresh: bool,
}

/// Hot numbers in drawing order (this pass and the last complete one), with
/// the layer each is drawn on: Tab moves between those of one layer, so it
/// stays inside a dialog and never opens a number in a panel behind it.
#[derive(Clone, Default)]
struct HotOrder {
    pass: u64,
    now: Vec<HotPlace>,
    last: Vec<HotPlace>,
}

#[derive(Clone, Copy)]
struct HotPlace {
    id: Id,
    layer: egui::LayerId,
    /// [`HotNumber::round`].
    round: Option<(Id, u8)>,
}

const HOT_ORDER: &str = "bae.hot_order";
/// The hot number Tab moved to: it opens for editing when drawn.
const HOT_NEXT: &str = "bae.hot_next";

fn register_hot(ui: &Ui, id: Id, round: Option<(Id, u8)>) {
    // (Tab goes past one that cannot be changed.)
    if !ui.is_enabled() {
        return;
    }
    let pass = ui.ctx().cumulative_pass_nr();
    ui.data_mut(|d| {
        let o = d.get_temp_mut_or_default::<HotOrder>(Id::new(HOT_ORDER));
        if o.pass != pass {
            o.last = std::mem::take(&mut o.now);
            o.pass = pass;
        }
        let layer = ui.layer_id();
        o.now.push(HotPlace { id, layer, round });
    });
}

fn hot_neighbour(ui: &Ui, id: Id, back: bool) -> Option<Id> {
    ui.data(|d| {
        let o = d.get_temp::<HotOrder>(Id::new(HOT_ORDER))?;
        let layer = ui.layer_id();
        let list = if o.last.iter().any(|x| x.id == id) {
            &o.last
        } else {
            &o.now
        };
        let own = list.iter().find(|x| x.id == id)?.round;
        let among = |x: &&HotPlace| match (own, x.round) {
            (Some((own, _)), Some((other, _))) => own == other,
            (None, _) => true,
            _ => false,
        };
        let same = list.iter().filter(|x| x.layer == layer).filter(among);
        let mut same: Vec<&HotPlace> = same.collect();
        if own.is_some() {
            // (Those without a turn are the last.)
            same.sort_by_key(|x| x.round.map(|(_, turn)| turn.wrapping_sub(1)));
        }
        let i = same.iter().position(|x| x.id == id)?;
        let (last, round) = (same.len() - 1, own.is_some());
        let next = match (back, i) {
            (true, 0) if round => last,
            (true, i) => i.checked_sub(1)?,
            (false, i) if i == last && round => 0,
            (false, i) => i + 1,
        };
        Some(same.get(next)?.id)
    })
}

/// Drops the noise many small drag steps leave in a value (25 + 20 × 0.1
/// adds up to 27.000000000000018): twelve significant digits, more than a
/// typed value has, so a scrubbed 27 reads back as 27 in scripts. Through
/// decimal text, which Rust rounds correctly both ways on every platform
/// (multiplying by a power of ten is not exact, and `powi` differs between
/// platforms), so a drag stores the same value everywhere.
fn without_float_noise(v: f64) -> f64 {
    if !v.is_finite() {
        return v;
    }
    format!("{v:.11e}").parse().unwrap_or(v)
}

impl Widget for HotNumber<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        crate::read_only::lockable(ui, move |ui| {
            let id = ui.next_auto_id();
            let mut state: HotState = ui.data(|d| d.get_temp(id)).unwrap_or_default();
            let text = if self.mixed {
                String::new()
            } else {
                self.format(*self.value)
            };
            let height = ui.spacing().interact_size.y;
            register_hot(ui, id, self.round);
            if self.edit_now && state.editing.is_none() {
                state.editing = Some(text.clone());
                state.focus = true;
            }
            // Tabbed into from the previous (or next) value.
            if ui.data(|d| d.get_temp::<Id>(Id::new(HOT_NEXT))) == Some(id) {
                ui.data_mut(|d| d.remove::<Id>(Id::new(HOT_NEXT)));
                state.editing = Some(text.clone());
                state.focus = true;
            }

            if let Some(mut buf) = state.editing.take() {
                let edit_id = id.with("edit");
                let entering = std::mem::take(&mut state.focus);
                if entering {
                    state.fresh = true;
                }
                if state.fresh && ui.memory(|m| m.has_focus(edit_id)) {
                    let (replace, keep) = ui.input(|i| {
                        let mut replace = false;
                        let mut keep = i.pointer.any_pressed();
                        for e in &i.events {
                            match e {
                                // (Pasting what has no text leaves the value.)
                                egui::Event::Text(s) | egui::Event::Paste(s) => {
                                    replace |= !s.is_empty();
                                }
                                egui::Event::Key {
                                    key, pressed: true, ..
                                } => match key {
                                    Key::Backspace | Key::Delete => replace = true,
                                    Key::ArrowLeft | Key::ArrowRight | Key::Home | Key::End => {
                                        keep = true;
                                    }
                                    _ => {}
                                },
                                _ => {}
                            }
                        }
                        (replace, keep)
                    });
                    if replace && !keep {
                        buf.clear();
                        // The selection (all of the old text) goes with it.
                        if let Some(mut st) = TextEdit::load_state(ui.ctx(), edit_id) {
                            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                                egui::text::CCursor::new(0),
                            )));
                            st.store(ui.ctx(), edit_id);
                        }
                    }
                    if replace || keep {
                        state.fresh = false;
                    }
                }
                // Keys the field handles before the text edit sees them: Tab /
                // Shift+Tab move to the next / previous value, Up / Down step it (±1,
                // Shift ±10, Cmd/Ctrl ±0.1).
                let (tab, step) = if ui.memory(|m| m.has_focus(edit_id)) {
                    ui.input_mut(|i| {
                        let tab = if i.consume_key(Modifiers::SHIFT, Key::Tab) {
                            Some(true)
                        } else if i.consume_key(Modifiers::NONE, Key::Tab) {
                            Some(false)
                        } else {
                            None
                        };
                        let mut step = None;
                        for (key, sign) in [(Key::ArrowUp, 1.0), (Key::ArrowDown, -1.0)] {
                            for (m, f) in [
                                (Modifiers::SHIFT, 10.0),
                                (Modifiers::COMMAND, 0.1),
                                (Modifiers::NONE, 1.0),
                            ] {
                                if step.is_none() && i.consume_key(m, key) {
                                    step = Some(sign * f);
                                }
                            }
                        }
                        (tab, step)
                    })
                } else {
                    (None, None)
                };
                let mut stepped = None;
                let (display, decimals, parse) = (self.display, self.decimals, self.parse);
                let read = move |buf: &str| parse.map_or_else(|| eval(buf), |p| p(buf));
                // (What is shown can be shorter than the value: it is not what was typed.)
                let mixed = self.mixed;
                let as_shown = move |buf: &str, value: f64| {
                    let shown = match display {
                        Some(display) => display(value),
                        None => format!("{value:.decimals$}"),
                    };
                    !mixed && buf == shown
                };
                let wheel = || {
                    let field = ui.ctx().read_response(edit_id)?;
                    self.keys.wheel(ui, field.rect)
                };
                if let Some(d) = step.or_else(wheel) {
                    let from = match as_shown(&buf, *self.value) {
                        true => *self.value,
                        false => read(&buf).unwrap_or(*self.value),
                    };
                    let v = self.keys.step(from, d);
                    let v = v.clamp(*self.range.start(), *self.range.end());
                    buf = self.format(v);
                    stepped = Some(v);
                }
                let (width, margin) = match self.boxed {
                    Some(width) => (width, vec2(10.0, 5.0)),
                    None => (self.width.unwrap_or(48.0), vec2(1.0, 0.0)),
                };
                let edit = TextEdit::singleline(&mut buf)
                    .id(edit_id)
                    .font(self.font.clone())
                    .desired_width(width)
                    .margin(margin)
                    .text_color(color::TEXT_STRONG);
                // The open field keeps the number's name (screen readers, tests).
                let mut resp = ui.add(edit).labeled(egui::WidgetType::TextEdit, self.label);
                // (Its text changes with every key, the number once: when it is entered.)
                let typed = resp.changed();
                resp.flags.remove(egui::response::Flags::CHANGED);
                if self.live && typed {
                    ui.data_mut(|d| d.insert_temp(resp.id.with("typed"), true));
                    if let Some(v) = read(&buf) {
                        let v = v.clamp(*self.range.start(), *self.range.end());
                        if v != *self.value || self.mixed {
                            *self.value = v;
                            resp.mark_changed();
                        }
                    }
                }
                if entering {
                    resp.request_focus();
                    // Opened by a click or Tab: the whole value shows selected (AE).
                    if let Some(mut st) = TextEdit::load_state(ui.ctx(), edit_id) {
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(buf.chars().count()),
                        )));
                        st.store(ui.ctx(), edit_id);
                    }
                }
                if stepped.is_some() {
                    state.fresh = true;
                }
                if let Some(v) = stepped
                    && v != *self.value
                {
                    *self.value = v;
                    resp.mark_changed();
                }
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                let escape = ui.input(|i| i.key_pressed(Key::Escape));
                let leaves = escape && self.keys == NumberKeys::AfterEffects;
                let ends = escape || enter || tab.is_some() || resp.lost_focus();
                if ends && self.live {
                    ui.data_mut(|d| d.remove::<bool>(resp.id.with("typed")));
                }
                if leaves {
                    ui.data_mut(|d| d.insert_temp(id, HotState::default()));
                } else if ends {
                    if !as_shown(&buf, *self.value)
                        && let Some(v) = read(&buf)
                    {
                        let v = v.clamp(*self.range.start(), *self.range.end());
                        if v != *self.value || self.mixed {
                            *self.value = v;
                            resp.mark_changed();
                        }
                    }
                    ui.data_mut(|d| d.insert_temp(id, HotState::default()));
                    if let Some(back) = tab
                        && let Some(next) = hot_neighbour(ui, id, back)
                    {
                        ui.data_mut(|d| d.insert_temp(Id::new(HOT_NEXT), next));
                        ui.ctx().request_repaint();
                    }
                } else {
                    state.editing = Some(buf);
                    ui.data_mut(|d| d.insert_temp(id, state));
                }
                return resp;
            }

            let painter = ui.painter().clone();
            let layout = |tint: Color32| {
                let mut job = LayoutJob::default();
                job.append(&text, 0.0, TextFormat::simple(self.font.clone(), tint));
                if !self.suffix.is_empty() && !self.mixed {
                    let ink = if tint == NUMBER_DISABLED {
                        NUMBER_DISABLED
                    } else {
                        color::TEXT
                    };
                    job.append(self.suffix, 0.0, TextFormat::simple(self.font.clone(), ink));
                }
                painter.layout_job(job)
            };
            let galley = layout(self.tint);
            let width = self
                .boxed
                .or(self.width)
                .unwrap_or(0.0)
                .max(galley.size().x + 3.0)
                .max(if self.mixed { 32.0 } else { 8.0 });
            let (rect, mut resp) =
                ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
            let spoken = format!("{text}{}", self.suffix);
            resp = resp.labeled_value(egui::WidgetType::DragValue, self.label, &spoken);
            let resp_hover = resp.hovered() || resp.dragged_by(egui::PointerButton::Primary);
            if resp_hover {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if let Some(by) = self.keys.wheel(ui, rect)
                && !self.mixed
            {
                let v = self.keys.step(*self.value, by);
                let v = v.clamp(*self.range.start(), *self.range.end());
                if v != *self.value {
                    *self.value = v;
                    resp.mark_changed();
                }
            }

            if resp.dragged_by(egui::PointerButton::Primary) {
                // From where it was pressed, as AE: the few pixels egui
                // waits before calling it a drag count too.
                let dx = if resp.drag_started_by(egui::PointerButton::Primary) {
                    ui.input(|i| {
                        i.pointer
                            .press_origin()
                            .zip(i.pointer.interact_pos())
                            .map(|(from, to)| f64::from(to.x - from.x))
                    })
                    .unwrap_or(f64::from(resp.drag_delta().x))
                } else {
                    f64::from(resp.drag_delta().x)
                };
                let mods = ui.input(|i| i.modifiers);
                let factor = if mods.shift {
                    10.0
                } else if mods.command {
                    0.1
                } else {
                    1.0
                };
                let step = 10f64.powi(-(self.decimals as i32));
                let raw = state.carry + dx * self.speed * factor;
                let applied = (raw / step).trunc() * step;
                state.carry = raw - applied;
                if applied != 0.0 {
                    let v = without_float_noise(*self.value + applied)
                        .clamp(*self.range.start(), *self.range.end());
                    if v != *self.value || self.mixed {
                        *self.value = v;
                        resp.mark_changed();
                    }
                }
            }
            if resp.drag_stopped_by(egui::PointerButton::Primary) {
                state.carry = 0.0;
            }
            // A click or an accessibility focus opens it for typing.
            if resp.clicked() || crate::a11y::focus_requested(&resp) {
                state.editing = Some(text.clone());
                state.focus = true;
                ui.ctx().request_repaint();
            }
            ui.data_mut(|d| d.insert_temp(id, state));

            if ui.is_rect_visible(rect) {
                let enabled = ui.is_enabled();
                let galley = if !enabled {
                    layout(NUMBER_DISABLED)
                } else if resp_hover && self.tint == color::ACCENT {
                    layout(color::ACCENT_HOVER)
                } else {
                    galley
                };
                // AE greys a disabled value instead of fading its blue.
                let mut p = ui.painter().clone();
                if !enabled {
                    p.set_opacity(1.0);
                }
                let galley_pos = pos2(rect.left() + 1.5, rect.center().y - galley.size().y / 2.0);
                p.galley(galley_pos, galley, color::ACCENT);
                if self.width.is_some() {
                    let y = rect.bottom() - 0.5;
                    p.hline(rect.x_range(), y, Stroke::new(1.0, color::UNDERLINE));
                }
            }
            resp
        })
    }
}

/// Evaluate a typed value. Accepts a number or a left-to-right chain such as `950+10*2`.
pub fn eval(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Ok(v) = s.parse::<f64>() {
        // "nan", "inf" and numbers past the end of the range are no values.
        return v.is_finite().then_some(v);
    }
    let mut acc: Option<f64> = None;
    let mut op = '+';
    let mut num = String::new();
    let chars: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    let mut i = 0;
    while i <= chars.len() {
        let c = chars.get(i).copied();
        let is_op = matches!(c, Some('+' | '-' | '*' | '/')) && !num.is_empty();
        if c.is_none() || is_op {
            let n: f64 = num.parse().ok()?;
            acc = Some(match (acc, op) {
                (None, _) => n,
                (Some(a), '+') => a + n,
                (Some(a), '-') => a - n,
                (Some(a), '*') => a * n,
                (Some(a), '/') => a / n,
                _ => return None,
            });
            num.clear();
            if let Some(c) = c {
                op = c;
            }
        } else {
            num.push(c?);
        }
        i += 1;
    }
    acc.filter(|v| v.is_finite())
}

/// Stopwatch toggle that enables keyframing for the property `name`
/// ("Layer “Solid 1” · Position"), so screen readers tell the stopwatches
/// apart.
pub fn stopwatch_for(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    crate::read_only::lockable(ui, |ui| {
        let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
        if resp.clicked() {
            *on = !*on;
            resp.mark_changed();
        }
        let resp = resp.labeled_toggle(
            egui::WidgetType::Checkbox,
            &crate::a11y::context(&[name, tr("Time-Vary Stopwatch")]),
            *on,
        );
        let c = if *on {
            color::ACCENT
        } else if resp.hovered() {
            color::TEXT_STRONG
        } else {
            color::ICON
        };
        icons::paint(ui.painter(), rect, Icon::Stopwatch, c);
        resp
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyNav {
    Prev,
    Toggle,
    Next,
}

/// The ◀ ◆ ▶ keyframe navigator shown left of the animated property `name`
/// (screen-reader names include it).
pub fn keyframe_nav_for(
    ui: &mut Ui,
    has_prev: bool,
    on_key: bool,
    has_next: bool,
    name: &str,
) -> Option<KeyNav> {
    let mut out = None;
    // AE: the diamond is filled on a keyframe, hollow between keyframes.
    let diamond = if on_key {
        Icon::Keyframe
    } else {
        Icon::KeyframeOutline
    };
    // Going to a keyframe only reads; the diamond adds or removes one.
    let editable = !crate::read_only::locked(ui);
    let parts = [
        (Icon::TriangleLeft, KeyNav::Prev, has_prev),
        (diamond, KeyNav::Toggle, editable),
        (Icon::TriangleRight, KeyNav::Next, has_next),
    ];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (icon, nav, enabled) in parts {
            let (rect, resp) = ui.allocate_exact_size(vec2(13.0, 16.0), Sense::click());
            let what = match nav {
                KeyNav::Prev => "Go to Previous Keyframe",
                KeyNav::Toggle => "Add or Remove Keyframe at Current Time",
                KeyNav::Next => "Go to Next Keyframe",
            };
            let resp = resp.labeled(
                egui::WidgetType::Button,
                &crate::a11y::context(&[name, tr(what)]),
            );
            if enabled && resp.clicked() {
                out = Some(nav);
            } else if nav == KeyNav::Toggle && resp.clicked() {
                crate::read_only::refused(ui);
            }
            let c = match nav {
                KeyNav::Toggle if on_key && !enabled => color::ACCENT.gamma_multiply(0.45),
                KeyNav::Toggle if on_key => color::ACCENT,
                KeyNav::Toggle if !enabled => color::TEXT_DISABLED,
                KeyNav::Toggle => color::KEY_OFF,
                _ if !enabled => color::TEXT_DISABLED,
                _ if resp.hovered() => color::TEXT_STRONG,
                _ => color::ICON,
            };
            icons::paint(
                ui.painter(),
                Rect::from_center_size(rect.center(), Vec2::splat(15.0)),
                icon,
                c,
            );
        }
    });
    out
}

/// Twirl-down arrow for expanding layers and property groups.
pub fn disclosure(ui: &mut Ui, open: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::click());
    if resp.clicked() {
        *open = !*open;
        resp.mark_changed();
    }
    let resp = resp.labeled_toggle(
        egui::WidgetType::CollapsingHeader,
        tr(if *open { "Collapse" } else { "Expand" }),
        *open,
    );
    let icon = if *open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    let c = if resp.hovered() {
        color::TEXT_STRONG
    } else {
        color::ICON
    };
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(12.0)),
        icon,
        c,
    );
    resp
}

/// Arrow on submenu buttons: `›`, which the system UI fonts have. egui's own `⏵` is only
/// in egui's bundled fonts, which BAE does not ship.
pub const SUBMENU_ARROW: &str = "›";

/// [`Ui::menu_button`] with BAE's submenu arrow ([`SUBMENU_ARROW`]): a submenu button
/// inside a menu, a menu button elsewhere. Use it instead of `ui.menu_button`.
pub fn menu_button<'a, R>(
    ui: &mut Ui,
    title: impl egui::IntoAtoms<'a>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let (mut add_contents, mut inner) = (Some(add_contents), None);
    let response = open_menu_button(ui, title.into_atoms(), &mut |ui| {
        inner = add_contents.take().map(|add| add(ui));
    });
    egui::InnerResponse::new(inner, response)
}

/// [`menu_button`], compiled once and not for every menu there is.
fn open_menu_button(
    ui: &mut Ui,
    title: egui::Atoms<'_>,
    add_contents: &mut dyn FnMut(&mut Ui),
) -> Response {
    use egui::containers::menu;
    // In a small floating panel window it scrolls there (`native_menu`).
    let add_contents = |ui: &mut Ui| crate::native_menu::scroll_within_window(ui, add_contents);
    if menu::is_in_menu(ui) {
        menu::SubMenuButton::from_button(egui::Button::new(title).right_text(SUBMENU_ARROW))
            .ui(ui, add_contents)
            .0
    } else {
        menu::MenuButton::new(title).ui(ui, add_contents).0
    }
}

/// A check mark drawn in `rect` (the same shape as [`checkbox`]'s). Used instead of
/// `✓`, which egui's built-in fonts do not have (#135).
pub fn paint_check(p: &egui::Painter, rect: Rect, color: Color32) {
    let pts = vec![
        rect.lerp_inside(vec2(0.2, 0.52)),
        rect.lerp_inside(vec2(0.42, 0.74)),
        rect.lerp_inside(vec2(0.8, 0.28)),
    ];
    icons::path(p, pts, false, Stroke::new(1.6, color));
}

/// A cross drawn in `rect`, the failure counterpart of [`paint_check`] (instead of `✗`).
pub fn paint_cross(p: &egui::Painter, rect: Rect, color: Color32) {
    let r = rect.shrink(rect.width() * 0.25);
    let stroke = Stroke::new(1.6, color);
    p.line_segment([r.left_top(), r.right_bottom()], stroke);
    p.line_segment([r.right_top(), r.left_bottom()], stroke);
}

/// AE-style checkbox: outlined when off, filled with a dark check when on.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
    checkbox_spaced(ui, checked, label, Toggle::GAP)
}

/// The width of a [`checkbox`] with this label.
pub fn checkbox_width(ui: &Ui, label: &str) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::body(), color::TEXT);
    Toggle::BOX + Toggle::GAP + galley.size().x
}

/// [`checkbox`] with its label `gap` pt after the box (AE's Effect Controls
/// puts a checkbox parameter's name 4 pt after it).
pub fn checkbox_spaced(ui: &mut Ui, checked: &mut bool, label: &str, gap: f32) -> Response {
    checkbox_named(ui, checked, label, label, gap)
}

/// [`checkbox_spaced`] with `label` after the box and `name` for assistive
/// technology: a box with its name before it has nothing after it.
pub fn checkbox_named(
    ui: &mut Ui,
    checked: &mut bool,
    label: &str,
    name: &str,
    gap: f32,
) -> Response {
    crate::read_only::lockable(ui, |ui| {
        let (layout, mut resp) = Toggle::allocate(ui, label, gap);
        if resp.clicked() {
            *checked = !*checked;
            resp.mark_changed();
        }
        let resp = resp.labeled_toggle(egui::WidgetType::Checkbox, name, *checked);
        let on = *checked;
        layout.paint(ui, &resp, |p, b, ink| {
            if on {
                p.rect_filled(b, Toggle::RADIUS, ink);
                icons::paint(
                    p,
                    Rect::from_center_size(b.center(), Vec2::splat(14.0)),
                    Icon::Checkmark,
                    color::FIELD,
                );
            } else {
                p.rect(
                    b,
                    Toggle::RADIUS,
                    color::FIELD,
                    Stroke::new(2.0, ink),
                    egui::StrokeKind::Inside,
                );
            }
        });
        resp
    })
}

/// Radio button with a label, laid out like [`checkbox`]: a 12 pt circle with
/// a 2 pt ring, a thick ring around a dark center while selected (Spectrum).
pub fn radio(ui: &mut Ui, selected: bool, label: &str) -> Response {
    crate::read_only::lockable(ui, |ui| {
        let (layout, resp) = Toggle::allocate(ui, label, Toggle::GAP);
        let resp = resp.labeled_toggle(egui::WidgetType::RadioButton, label, selected);
        layout.paint(ui, &resp, |p, b, ink| {
            // Two discs rather than a stroked circle: egui strokes a circle
            // outside its radius, which would grow the control past 12 pt.
            let ring = if selected { 3.5 } else { 2.0 };
            let radius = b.width() / 2.0;
            p.circle_filled(b.center(), radius, ink);
            p.circle_filled(b.center(), radius - ring, color::FIELD);
        });
        resp
    })
}

/// [`radio`] that sets `current` to `value` when clicked.
pub fn radio_value<T: PartialEq>(ui: &mut Ui, current: &mut T, value: T, label: &str) -> Response {
    let mut resp = radio(ui, *current == value, label);
    if resp.clicked() && *current != value {
        *current = value;
        resp.mark_changed();
    }
    resp
}

/// The box and label of a checkbox or radio button (AE 26: a 12 pt control,
/// the label's ink 10 pt after it).
struct Toggle {
    rect: Rect,
    galley: std::sync::Arc<egui::Galley>,
    gap: f32,
}

impl Toggle {
    const BOX: f32 = 12.0;
    const GAP: f32 = 10.0;
    const RADIUS: f32 = 1.0;

    fn allocate(ui: &mut Ui, label: &str, gap: f32) -> (Self, Response) {
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), theme::body(), color::TEXT);
        let gap = if label.is_empty() { 0.0 } else { gap };
        let size = vec2(
            Self::BOX + gap + galley.size().x,
            ui.spacing().interact_size.y.max(Self::BOX),
        );
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        (Self { rect, galley, gap }, resp)
    }

    /// Paints the control with `paint(painter, box, ink)` and the label.
    fn paint(self, ui: &Ui, resp: &Response, paint: impl FnOnce(&egui::Painter, Rect, Color32)) {
        if !ui.is_rect_visible(self.rect) {
            return;
        }
        let enabled = ui.is_enabled();
        // AE keeps the dark well of a disabled control and dims only its ring
        // and label, so draw those colors as they are instead of faded.
        let mut p = ui.painter().clone();
        if !enabled {
            p.set_opacity(1.0);
        }
        let b = Rect::from_min_size(
            pos2(
                self.rect.left(),
                (self.rect.center().y - Self::BOX / 2.0).round(),
            ),
            Vec2::splat(Self::BOX),
        );
        let ink = if !enabled {
            TOGGLE_DISABLED
        } else if resp.hovered() {
            TOGGLE_HOVER
        } else {
            color::TEXT
        };
        paint(&p, b, ink);
        p.galley_with_override_text_color(
            pos2(
                b.right() + self.gap,
                self.rect.center().y - self.galley.size().y / 2.0,
            ),
            self.galley,
            if enabled {
                color::TEXT
            } else {
                TOGGLE_DISABLED
            },
        );
    }
}

/// AE 26's labels, values and glyphs of a disabled control.
pub const DISABLED_INK: Color32 = Color32::from_rgb(0x6a, 0x6a, 0x6a);
/// AE 26.2's disabled value (a row another parameter greys in Effect Controls).
const NUMBER_DISABLED: Color32 = DISABLED_INK;

/// The painter of `ui` without egui's fading of disabled controls: AE draws a
/// disabled control in its own colors instead of fading it.
pub fn unfaded(ui: &Ui) -> egui::Painter {
    let mut p = ui.painter().clone();
    if !ui.is_enabled() {
        // Only the fading of the disabled: a window may be fading in.
        let faded = p.opacity() / ui.visuals().disabled_alpha();
        p.set_opacity(faded.min(1.0));
    }
    p
}

/// AE 26's checkbox ring and label while disabled, and its ring while hovered.
const TOGGLE_DISABLED: Color32 = DISABLED_INK;
const TOGGLE_HOVER: Color32 = Color32::from_rgb(0xd0, 0xd0, 0xd0);

/// On/off switch with a label (AE 26's Preferences > Appearance >
/// Accessibility Color Contrast): a gray track with the knob on the left when
/// off, a blue track with the knob on the right when on.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    crate::read_only::lockable(ui, |ui| {
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), theme::body(), color::TEXT);
        let track = vec2(22.0, 12.0);
        let gap = 10.0;
        let size = vec2(
            track.x + gap + galley.size().x,
            ui.spacing().interact_size.y,
        );
        let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
        if resp.clicked() {
            *on = !*on;
            resp.mark_changed();
        }
        let resp = resp.labeled_toggle(egui::WidgetType::Checkbox, label, *on);
        if ui.is_rect_visible(rect) {
            let t = ui.ctx().animate_bool_responsive(resp.id, *on);
            let p = ui.painter();
            let track =
                Rect::from_min_size(pos2(rect.left(), rect.center().y - track.y / 2.0), track);
            let fill = theme::lerp(color::BUTTON_ON, color::TOOL_SELECTED, t);
            p.rect_filled(track, track.height() / 2.0, fill);
            let r = track.height() / 2.0 - 2.0;
            let x = egui::lerp(track.left() + r + 2.0..=track.right() - r - 2.0, t);
            let fg = if resp.hovered() {
                color::TEXT_STRONG
            } else {
                color::TEXT
            };
            p.circle_filled(pos2(x, track.center().y), r, fg);
            p.galley_with_override_text_color(
                pos2(track.right() + gap, rect.center().y - galley.size().y / 2.0),
                galley,
                fg,
            );
        }
        resp
    })
}

/// AE 26's dropdown well (Accessibility Color Contrast off): #0e0e0e with a
/// 1 pt #303030 border (#8d8d8d with the contrast on), its value and chevron in
/// body text color; all #303030 while disabled, its value #6a6a6a. Paints the well; returns the color for the value and the
/// chevron. Every dropdown-like field draws through this.
pub fn field_frame(p: &egui::Painter, rect: Rect, hovered: bool, enabled: bool) -> Color32 {
    let fill = if !enabled {
        color::FIELD_BORDER
    } else if hovered {
        color::FIELD_HOVER
    } else {
        color::FIELD
    };
    p.rect_filled(rect, 3.0, fill);
    p.rect_stroke(
        rect,
        3.0,
        Stroke::new(1.0, theme::field_border()),
        egui::StrokeKind::Inside,
    );
    match (enabled, hovered) {
        (false, _) => DISABLED_INK,
        (true, true) => color::TEXT_STRONG,
        (true, false) => color::TEXT,
    }
}

/// Dark rounded field with a chevron, opening a list of choices. An item "(-"
/// is a divider, counted like the others (AE's popups).
pub fn dropdown(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    selected: &mut usize,
    items: &[&str],
    width: f32,
) -> Response {
    dropdown_with_source(ui, id_salt, selected, items, width, |_| None)
}

/// The width of a [`dropdown`] that just fits its longest item and the
/// arrow.
pub fn dropdown_fit_width(ui: &Ui, items: &[&str]) -> f32 {
    let text = items
        .iter()
        .map(|item| {
            ui.painter()
                .layout_no_wrap((*item).to_owned(), theme::body(), color::TEXT)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    (7.0 + text + 6.0 + 20.0).ceil()
}

/// A dropdown whose selected value and popup rows can carry their data source.
pub(crate) fn dropdown_with_source(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    selected: &mut usize,
    items: &[&str],
    width: f32,
    source: impl Fn(usize) -> Option<&'static str>,
) -> Response {
    crate::read_only::lockable(ui, |ui| {
        let current = items.get(*selected).copied().unwrap_or("");
        let mut resp = dropdown_field(ui, width, current, current);
        if let Some(class) = source(*selected) {
            crate::a11y::value_source(&resp, class);
        }
        let id = ui.id().with(id_salt);
        let mut picked = None;
        let below = resp.rect.left_bottom();
        egui::Popup::menu(&resp)
            .id(id)
            .width(width.max(DROPDOWN_MENU_WIDTH))
            .show(|ui| {
                let lines = || {
                    let lines: Vec<Option<&str>> = items
                        .iter()
                        .map(|i| (!i.starts_with("(-")).then_some(*i))
                        .collect();
                    crate::native_menu::list(&lines, Some(*selected), |_| true)
                };
                match crate::native_menu::instead_of_popup(ui, id, below, lines) {
                    crate::native_menu::Outcome::Draw => {}
                    outcome => {
                        picked = list_choice(ui, outcome);
                        return;
                    }
                }
                for (i, item) in items.iter().enumerate() {
                    if item.starts_with("(-") {
                        ui.separator();
                        continue;
                    }
                    let response = ui.selectable_label(i == *selected, *item);
                    if let Some(class) = source(i) {
                        crate::a11y::value_source(&response, class);
                    }
                    if response.clicked() {
                        picked = Some(i);
                    }
                }
            });
        if let Some(i) = picked
            && i != *selected
        {
            *selected = i;
            resp.mark_changed();
        }
        resp
    })
}

/// Narrowest open dropdown menu.
const DROPDOWN_MENU_WIDTH: f32 = 160.0;

/// A list dropdown shown as a system menu ([`crate::native_menu`]): the index
/// chosen, the popup closed once the menu has.
pub fn list_choice(ui: &Ui, outcome: crate::native_menu::Outcome) -> Option<usize> {
    use crate::native_menu::Outcome;
    match outcome {
        Outcome::Chosen(c) => {
            ui.close();
            c.tag.and_then(|t| t.parse().ok())
        }
        Outcome::Dismissed => {
            ui.close();
            None
        }
        Outcome::Draw | Outcome::Waiting => None,
    }
}

/// AE's value slider (Effect Controls' twirled-open sliders, Edit Value…): a
/// thin line across `rect` broken around a ring knob at `value` within
/// `range`. Dragging or clicking moves the value along the line (within the
/// range); a value outside it shows the knob at that end. `label` names it for
/// screen readers.
pub fn ae_slider(
    ui: &mut Ui,
    rect: Rect,
    value: &mut f64,
    range: RangeInclusive<f64>,
    label: &str,
) -> Response {
    // Measured in AE 26 at 100 %.
    const RADIUS: f32 = 6.5;
    const GAP: f32 = 3.5;
    const LINE: Color32 = Color32::from_rgb(0x5f, 0x5f, 0x5f);
    const KNOB: Color32 = Color32::from_rgb(0xc8, 0xc8, 0xc8);
    let (min, max) = (*range.start(), *range.end());
    let left = rect.left() + RADIUS;
    let width = (rect.width() - 2.0 * RADIUS).max(1.0);
    let id = ui
        .id()
        .with(("ae_slider", rect.min.x.to_bits(), rect.min.y.to_bits()));
    // A project that may only be read: shown, not moved (`read_only`).
    let locked = crate::read_only::locked(ui);
    let sense = if locked {
        Sense::hover()
    } else {
        Sense::click_and_drag()
    };
    let mut resp = ui.interact(rect, id, sense);
    if locked && resp.contains_pointer() && ui.input(|i| i.pointer.primary_clicked()) {
        crate::read_only::refused(ui);
    }
    // The primary button only: a middle-button drag pans the panel (AE).
    if let Some(p) = resp.interact_pointer_pos()
        && resp.is_pointer_button_down_on()
        && ui.input(|i| i.pointer.primary_down())
        && max > min
    {
        let t = f64::from(((p.x - left) / width).clamp(0.0, 1.0));
        let v = min + t * (max - min);
        if v != *value {
            *value = v;
            resp.mark_changed();
        }
    }
    let t = if max > min {
        ((*value - min) / (max - min)).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let y = rect.center().y;
    let knob = pos2(left + t * width, y);
    let line = egui::Stroke::new(
        1.5,
        if ui.is_enabled() {
            LINE
        } else {
            LINE.gamma_multiply(0.6)
        },
    );
    let p = ui.painter();
    if knob.x - RADIUS - GAP > rect.left() {
        p.line_segment([pos2(rect.left(), y), pos2(knob.x - RADIUS - GAP, y)], line);
    }
    if knob.x + RADIUS + GAP < rect.right() {
        p.line_segment(
            [pos2(knob.x + RADIUS + GAP, y), pos2(rect.right(), y)],
            line,
        );
    }
    let ring = if ui.is_enabled() && !locked {
        KNOB
    } else {
        LINE
    };
    p.circle_stroke(knob, RADIUS - 1.0, egui::Stroke::new(2.0, ring));
    resp.labeled_value(egui::WidgetType::Slider, label, &format!("{value}"))
}

/// A dropdown showing `current`, which need not be one of `items` (a preset
/// menu showing "Custom"): `None` items are separators. Returns the picked
/// index.
pub fn menu_dropdown<S: AsRef<str>>(
    ui: &mut Ui,
    id: Id,
    current: &str,
    items: &[Option<S>],
    width: f32,
    label: &str,
) -> Option<usize> {
    list_dropdown(ui, id, current, None, items, width, label)
}

/// [`menu_dropdown`] with the item it shows, `selected`, marked in its menu.
pub fn list_dropdown<S: AsRef<str>>(
    ui: &mut Ui,
    id: Id,
    current: &str,
    selected: Option<usize>,
    items: &[Option<S>],
    width: f32,
    label: &str,
) -> Option<usize> {
    long_dropdown(ui, id, current, selected, items, |_| true, width, label)
}

/// More items than this scroll.
const LONG_MENU: usize = 24;

/// [`list_dropdown`] of any length (it scrolls), its items greyed where not `enabled`.
#[allow(clippy::too_many_arguments)]
pub fn long_dropdown<S: AsRef<str>>(
    ui: &mut Ui,
    id: Id,
    current: &str,
    selected: Option<usize>,
    items: &[Option<S>],
    enabled: impl Fn(usize) -> bool,
    width: f32,
    label: &str,
) -> Option<usize> {
    crate::read_only::lockable(ui, |ui| {
        let resp = dropdown_field(ui, width, current, label);
        let mut picked = None;
        let below = resp.rect.left_bottom();
        egui::Popup::menu(&resp)
            .id(id)
            .width(width.max(DROPDOWN_MENU_WIDTH))
            .show(|ui| picked = list_menu(ui, id, below, items, selected, enabled));
        picked
    })
}

/// What an open popup shows of a list, `popup` its name and `below` where it opens: a name on
/// each line, however long, scrolling where there are many (or as a system menu,
/// [`crate::native_menu::instead_of_popup`]). The one picked.
pub fn list_menu<S: AsRef<str>>(
    ui: &mut Ui,
    popup: Id,
    below: Pos2,
    items: &[Option<S>],
    selected: Option<usize>,
    enabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    let lines = || crate::native_menu::list(items, selected, &enabled);
    match crate::native_menu::instead_of_popup(ui, popup, below, lines) {
        crate::native_menu::Outcome::Draw => {}
        outcome => return list_choice(ui, outcome),
    }
    let mut picked = None;
    let mut lines = |ui: &mut Ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        for (i, item) in items.iter().enumerate() {
            let Some(text) = item else {
                ui.separator();
                continue;
            };
            let line = |ui: &mut Ui| match selected {
                Some(at) => ui.selectable_label(at == i, text.as_ref()),
                None => ui.button(text.as_ref()),
            };
            if ui.add_enabled_ui(enabled(i), line).inner.clicked() {
                picked = Some(i);
            }
        }
    };
    match items.len() > LONG_MENU {
        true => {
            let room = ui.ctx().content_rect().height() * 0.6;
            let area = egui::ScrollArea::vertical().max_height(room);
            area.show(ui, lines);
        }
        false => lines(ui),
    }
    picked
}

/// AE's closed dropdown: the field box with `text` and a chevron, 18 points
/// tall, or as tall as the other controls where `ui` makes them taller (a
/// form's rows).
pub fn dropdown_field(ui: &mut Ui, width: f32, text: &str, label: &str) -> Response {
    let height = ui.spacing().interact_size.y.clamp(18.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let resp = resp.labeled_value(egui::WidgetType::ComboBox, label, text);
    if ui.is_rect_visible(rect) {
        let p = &unfaded(ui);
        let ink = field_frame(p, rect, resp.hovered(), ui.is_enabled());
        // AE's insets; the compact field keeps the room for its text.
        let (text_x, arrow_x) = if height > 18.0 {
            (9.0, 14.0)
        } else {
            (7.0, 10.0)
        };
        clipped_text(
            p,
            pos2(rect.left() + text_x, rect.center().y),
            text,
            theme::body(),
            ink,
            rect.width() - text_x - arrow_x - 7.0,
        );
        let at = pos2(rect.right() - arrow_x, rect.center().y);
        if height > 18.0 {
            crate::dialog::chevron(p, at, ink);
        } else {
            let chev = Rect::from_center_size(at, Vec2::splat(12.0));
            icons::paint(p, chev, Icon::ChevronDown, ink);
        }
    }
    resp
}

/// Search field with the magnifier-and-chevron glyph on the left.
pub fn search_field(ui: &mut Ui, text: &mut String, width: f32) -> Response {
    let height = 20.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let p = ui.painter();
    // Accessibility Color Contrast: a black well with a bright border (AE 26).
    let fill = if theme::accessible_contrast() {
        Color32::BLACK
    } else {
        color::FIELD
    };
    p.rect_filled(rect, 4.0, fill);
    p.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, theme::field_border()),
        egui::StrokeKind::Inside,
    );
    let glass =
        Rect::from_center_size(pos2(rect.left() + 11.0, rect.center().y), Vec2::splat(13.0));
    icons::paint(p, glass, Icon::Search, color::ICON);
    let chev = Rect::from_center_size(
        pos2(rect.left() + 20.0, rect.center().y + 1.0),
        Vec2::splat(9.0),
    );
    icons::paint(p, chev, Icon::ChevronDown, color::ICON);
    let inner = Rect::from_min_max(pos2(rect.left() + 27.0, rect.top()), rect.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    let resp = child.add(
        TextEdit::singleline(text)
            .frame(egui::Frame::NONE)
            .desired_width(inner.width() - 6.0)
            .vertical_align(egui::Align::Center)
            .min_size(vec2(0.0, height))
            .text_color(color::TEXT_STRONG),
    );
    let value = text.clone();
    resp.labeled_value(egui::WidgetType::TextEdit, tr("Search"), &value)
}

/// Blue text button, like "Reset" in the Properties panel.
pub fn link(ui: &mut Ui, text: &str) -> Response {
    crate::read_only::lockable(ui, |ui| {
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), theme::body(), color::ACCENT);
        let (rect, resp) = ui.allocate_exact_size(galley.size(), Sense::click());
        let resp = resp.labeled(egui::WidgetType::Link, text);
        let c = if resp.hovered() {
            color::ACCENT_HOVER
        } else {
            color::ACCENT
        };
        ui.painter()
            .galley_with_override_text_color(rect.min, galley, c);
        resp
    })
}

/// Color swatch button (e.g. the Fill color in the toolbar).
pub fn color_swatch(ui: &mut Ui, fill: Color32, size: Vec2) -> Response {
    crate::read_only::lockable(ui, |ui| {
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let hex = format!("#{:02x}{:02x}{:02x}", fill.r(), fill.g(), fill.b());
        let resp = resp.labeled_value(egui::WidgetType::ColorButton, tr("Color"), &hex);
        let p = ui.painter();
        p.rect_filled(rect, 1.0, fill);
        if resp.hovered() {
            p.rect_stroke(
                rect,
                1.0,
                Stroke::new(1.0, color::TEXT_STRONG),
                egui::StrokeKind::Outside,
            );
        }
        resp
    })
}

/// A switch cell in the timeline: dark box that shows `icon` while on.
pub fn switch_cell(ui: &mut Ui, on: &mut bool, icon: Icon, size: Vec2) -> Response {
    crate::read_only::lockable(ui, |ui| {
        let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
        if resp.clicked() {
            *on = !*on;
            resp.mark_changed();
        }
        paint_switch(ui.painter(), rect, *on, icon, resp.hovered());
        resp
    })
}

pub fn paint_switch(p: &egui::Painter, rect: Rect, on: bool, icon: Icon, hovered: bool) {
    p.rect_filled(rect.shrink(0.5), 1.0, color::SWITCH_BG);
    if on {
        let c = if hovered {
            color::TEXT_STRONG
        } else {
            color::ICON
        };
        icons::paint(
            p,
            Rect::from_center_size(rect.center(), Vec2::splat(rect.height().min(14.0))),
            icon,
            c,
        );
    }
}

/// What happened in the workspace bar this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceEvent {
    Switch(usize),
    Reset,
    Save,
    Edit,
}

/// The workspace switcher at the right of the toolbar ("Default ☰  Review  …").
/// Names are translated with [`crate::i18n::tr`]. Items that do not fit go
/// into the » menu.
pub fn workspace_bar(
    ui: &mut Ui,
    rect: Rect,
    names: &[&str],
    active: usize,
) -> Option<WorkspaceEvent> {
    const LEFT: f32 = 23.5;
    const GAP: f32 = 13.0;
    const MENU_W: f32 = 8.0;
    const SPACING: f32 = 24.0;
    const BASELINE: f32 = 25.0;
    let mut event = None;
    let font = theme::body();
    let overflow_w = 30.0;
    let mut x = rect.left() + LEFT;
    let mut hidden = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let text = crate::i18n::tr(name);
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), font.clone(), color::TEXT);
        let w = galley.size().x + GAP + MENU_W;
        if x + w > rect.right() - overflow_w {
            hidden.push(i);
            continue;
        }
        let item = Rect::from_min_max(pos2(x - 6.0, rect.top()), pos2(x + w + 6.0, rect.bottom()));
        let is_active = i == active;
        let resp = ui
            .interact(item, ui.id().with(("bae-workspace", i)), Sense::click())
            // One workspace is active at a time: radio buttons.
            .labeled_toggle(egui::WidgetType::RadioButton, text, is_active);
        let tc = if is_active || resp.hovered() {
            color::TAB_ACTIVE
        } else {
            color::TAB_INACTIVE
        };
        let top = rect.top() + BASELINE - theme::baseline_offset(&galley);
        let text_w = galley.size().x;
        ui.painter()
            .galley_with_override_text_color(pos2(x, top), galley, tc);
        if is_active {
            let mr = Rect::from_center_size(
                pos2(x + text_w + GAP + MENU_W / 2.0, rect.top() + BASELINE - 4.0),
                Vec2::splat(16.0),
            );
            // AE's thin menu glyph: three 8 × 1 pt lines 3 pt apart.
            let lx = (mr.center().x - MENU_W / 2.0).round();
            let ly = (mr.center().y - 0.5).round();
            for dy in [-3.0, 0.0, 3.0] {
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(lx, ly + dy), Vec2::new(MENU_W, 1.0)),
                    0.0,
                    tc,
                );
            }
            let ul = Rect::from_min_max(
                pos2(x - 1.0, rect.top() + 30.5),
                pos2(x + text_w + GAP + MENU_W, rect.top() + 32.5),
            );
            ui.painter().rect_filled(ul, 1.0, color::TAB_ACTIVE);
            egui::Popup::menu(&resp).show(|ui| {
                ui.set_min_width(220.0);
                if ui
                    .button(crate::i18n::tr("Reset to Saved Layout"))
                    .clicked()
                {
                    event = Some(WorkspaceEvent::Reset);
                }
                if ui
                    .button(crate::i18n::tr("Save Changes to this Workspace"))
                    .clicked()
                {
                    event = Some(WorkspaceEvent::Save);
                }
                ui.separator();
                if ui.button(crate::i18n::tr("Edit Workspaces...")).clicked() {
                    event = Some(WorkspaceEvent::Edit);
                }
            });
        } else if resp.clicked() {
            event = Some(WorkspaceEvent::Switch(i));
        }
        x += w + SPACING;
    }
    let r = Rect::from_center_size(
        pos2(rect.right() - 27.0, rect.top() + BASELINE - 4.5),
        Vec2::splat(14.0),
    );
    let resp = ui
        .interact(r, ui.id().with("bae-workspace-more"), Sense::click())
        .labeled(egui::WidgetType::Button, tr("Workspace Menu"));
    let c = if resp.hovered() {
        color::TEXT_STRONG
    } else {
        color::TAB_INACTIVE
    };
    icons::paint(ui.painter(), r, Icon::ChevronDoubleRight, c);
    egui::Popup::menu(&resp).show(|ui| {
        for i in hidden {
            if ui.button(crate::i18n::tr(names[i])).clicked() {
                event = Some(WorkspaceEvent::Switch(i));
            }
        }
    });
    event
}

/// How AE shows a time (Project Settings ▸ Time Display Style).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimeDisplay {
    /// `0:00:10:00`, or `0;00;10;00` drop-frame at 29.97 / 59.94 fps.
    #[default]
    Timecode,
    /// Frame numbers counted from `start` (Frame Count: Start at 0 / 1), five
    /// digits: `00240`.
    Frames { start: i64 },
    /// Film feet and frames counted from `start`: `0015+00`. `per_foot` is 16
    /// for 35 mm, 40 for 16 mm.
    FeetFrames { per_foot: i64, start: i64 },
}

/// A time format: the display style at a frame rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeFormat {
    pub fps: f64,
    pub display: TimeDisplay,
    /// Drop-frame timecode (only at 29.97 and 59.94 fps).
    pub drop_frame: bool,
}

/// Frames per second of the timecode digits (30 for 29.97).
pub fn timecode_base(fps: f64) -> i64 {
    (fps.round() as i64).max(1)
}

/// Whether a rate can use drop-frame timecode (29.97, 59.94).
pub fn supports_drop_frame(fps: f64) -> bool {
    let base = fps.round();
    (base == 30.0 || base == 60.0)
        && (fps - base).abs() > 1e-3
        && (fps - base * 1000.0 / 1001.0).abs() < 1e-2
}

impl TimeFormat {
    /// Non-drop-frame timecode.
    pub fn timecode(fps: f64) -> Self {
        Self {
            fps,
            display: TimeDisplay::Timecode,
            drop_frame: false,
        }
    }

    /// Timecode, drop-frame when `drop_frame` and the rate allows it.
    pub fn timecode_drop(fps: f64, drop_frame: bool) -> Self {
        Self {
            drop_frame,
            ..Self::timecode(fps)
        }
    }

    fn drop(&self) -> Option<i64> {
        (self.drop_frame && supports_drop_frame(self.fps)).then(|| timecode_base(self.fps) / 15)
    }

    /// `frame` (from 0) as text.
    pub fn format(&self, frame: i64) -> String {
        match self.display {
            TimeDisplay::Timecode => self.format_timecode(frame),
            TimeDisplay::Frames { start } => format!("{:05}", frame + start),
            TimeDisplay::FeetFrames { per_foot, start } => {
                let n = frame + start;
                // C's "%04d+%02d" of a truncated division, like AE.
                let (feet, rest) = (n / per_foot, n % per_foot);
                let width = (per_foot - 1).to_string().len();
                format!("{feet:04}+{rest:0width$}")
            }
        }
    }

    fn format_timecode(&self, frame: i64) -> String {
        let base = timecode_base(self.fps);
        let mut f = frame.abs();
        if let Some(d) = self.drop() {
            // Skip the dropped frame numbers: `d` per minute, except every
            // tenth minute.
            let per_min = base * 60 - d;
            let per_10 = per_min * 10 + d;
            let rem = f % per_10;
            f += 9 * d * (f / per_10);
            if rem > d {
                f += d * ((rem - d) / per_min);
            }
        }
        let sep = if self.drop().is_some() { ';' } else { ':' };
        let s = f / base;
        format!(
            "{}{}{sep}{:02}{sep}{:02}{sep}{:02}",
            if frame < 0 { "-" } else { "" },
            s / 3600,
            (s / 60) % 60,
            s % 60,
            f % base
        )
    }

    /// A typed time as a frame (from 0). Timecode takes `0:00:10:00`,
    /// `10:00`, `10.00` or digits only (`1000` = 10 seconds: pairs of digits
    /// from the right, like AE); drop-frame skips the dropped frame numbers.
    /// Frames take a frame number, feet + frames `15+08` or a frame number.
    pub fn parse(&self, text: &str) -> Option<i64> {
        let t = text.trim();
        let (neg, t) = match t.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, t.strip_prefix('+').unwrap_or(t)),
        };
        if t.is_empty() {
            return None;
        }
        let frame = match self.display {
            TimeDisplay::Timecode => self.parse_timecode(t)?,
            TimeDisplay::Frames { start } => t.parse::<i64>().ok()? - start,
            TimeDisplay::FeetFrames { per_foot, start } => match t.split_once('+') {
                Some((feet, rest)) => {
                    feet.trim().parse::<i64>().ok()? * per_foot + rest.trim().parse::<i64>().ok()?
                        - start
                }
                None => t.parse::<i64>().ok()? - start,
            },
        };
        Some(if neg { -frame } else { frame })
    }

    fn parse_timecode(&self, t: &str) -> Option<i64> {
        let mut parts: Vec<i64> = Vec::new();
        if t.chars().all(|c| c.is_ascii_digit()) {
            // Pairs from the right: frames, seconds, minutes, hours.
            let mut end = t.len();
            while end > 0 {
                let start = end.saturating_sub(2);
                parts.push(t[start..end].parse().ok()?);
                end = start;
            }
        } else {
            for p in t.split([':', ';', '.']).rev() {
                parts.push(if p.is_empty() { 0 } else { p.parse().ok()? });
            }
        }
        if parts.len() > 4 {
            return None;
        }
        let get = |i: usize| parts.get(i).copied().unwrap_or(0);
        let minutes = get(3) * 60 + get(2);
        let mut frames = (minutes * 60 + get(1)) * timecode_base(self.fps) + get(0);
        if let Some(d) = self.drop() {
            frames -= d * (minutes - minutes / 10);
        }
        Some(frames)
    }
}

/// Non-drop-frame timecode of `frame` at `fps`: `0:00:10:00`.
pub fn timecode(frame: i64, fps: f64) -> String {
    TimeFormat::timecode(fps).format(frame)
}

/// A painter for the part `column` of a row: what is longer, or further in, ends at the column's
/// edge and is not over the next one.
pub fn in_column(p: &egui::Painter, column: Rect) -> egui::Painter {
    p.with_clip_rect(p.clip_rect().intersect(column))
}

/// Paint text whose width is clipped with an ellipsis, e.g. column headers.
pub fn clipped_text(
    p: &egui::Painter,
    pos: Pos2,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    job.wrap.max_width = max_w;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = p.layout_job(job);
    p.galley(pos - vec2(0.0, galley.size().y / 2.0), galley, color);
}

/// Paint a name beside its value in no more than `max_w`: what does not fit goes for an
/// ellipsis, before the number it ends in, if any (AE: "Rectangle Path 1", "Rect…1", "…1").
/// Where it is.
pub fn clipped_name(
    p: &egui::Painter,
    pos: Pos2,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> Rect {
    let layout = |text: &str| p.layout_no_wrap(text.to_owned(), font.clone(), color);
    let mut galley = layout(text);
    if galley.size().x > max_w {
        galley = layout(&shortened(text, |text| layout(text).size().x <= max_w));
    }
    let at = pos - vec2(0.0, galley.size().y / 2.0);
    let rect = Rect::from_min_size(at, galley.size());
    p.galley(at, galley, color);
    rect
}

/// `text`, which does not fit, as [`clipped_name`] has it.
fn shortened(text: &str, fits: impl Fn(&str) -> bool) -> String {
    let words = text.trim_end_matches(|c: char| c.is_ascii_digit());
    let (head, number) = match words.len() {
        0 => (text, ""),
        n => (words.trim_end(), &text[n..]),
    };
    let ends = head.char_indices().rev().map(|(end, _)| end);
    ends.map(|end| format!("{}…{number}", head[..end].trim_end()))
        .chain(["…".to_owned()])
        .find(|text| fits(text))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name gives way to its value from its middle: the number at its end stays longest.
    #[test]
    fn names_are_shortened_before_their_number() {
        let at_most = |n: usize| move |text: &str| text.chars().count() <= n;
        for (name, room, shown) in [
            ("Rectangle Path 1", 8, "Rectan…1"),
            ("Rectangle Path 12", 4, "R…12"),
            ("矩形路径 1", 2, "…1"),
            ("矩形路径 1", 1, "…"),
            ("Opacity", 4, "Opa…"),
            ("Gradient Fill", 10, "Gradient…"),
            ("2024", 2, "2…"),
            ("Size", 0, ""),
        ] {
            assert_eq!(shortened(name, at_most(room)), shown, "{name} in {room}");
        }
    }

    /// AE counts the dividers of its popups: the choice after one keeps its
    /// number, and the divider itself is no choice.
    #[test]
    fn a_dropdowns_divider_counts_but_is_no_choice() {
        use egui_kittest::kittest::Queryable as _;
        let mut h = egui_kittest::Harness::new_ui_state(
            |ui, selected: &mut usize| {
                let items = ["Normal", "(-", "Multiply"];
                dropdown(ui, "mode", selected, &items, 140.);
            },
            0,
        );
        h.run();
        h.get_by_value("Normal").click();
        h.run();
        assert!(h.query_by_label("(-").is_none());
        h.get_by_label("Multiply").click();
        h.run();
        assert_eq!(*h.state(), 2);
    }

    /// Typing and pasting replace an opened value; a paste of something without text (artwork)
    /// leaves it.
    #[test]
    fn a_paste_without_text_leaves_the_value() {
        for (pasted, value) in [("", 25.), ("40", 40.)] {
            let mut h = egui_kittest::Harness::new_ui_state(
                |ui, (value, edit): &mut (f64, bool)| {
                    let edit = std::mem::take(edit);
                    ui.add(HotNumber::new(value).edit_now(edit));
                },
                (25., true),
            );
            h.run();
            h.event(egui::Event::Paste(pasted.into()));
            h.run();
            h.key_press(Key::Enter);
            h.run();
            assert_eq!(h.state().0, value, "{pasted:?}");
        }
    }

    /// The keys of After Effects and those of Illustrator; a value that is shown shorter than it is
    /// stays as it is when nothing is typed.
    #[test]
    fn keys_in_a_number() {
        use NumberKeys::{AfterEffects, Illustrator};
        type H = egui_kittest::Harness<'static, (f64, bool)>;
        let run = |keys: NumberKeys, from: f64, press: &dyn Fn(&mut H)| {
            let mut h = egui_kittest::Harness::new_ui_state(
                move |ui, (value, edit): &mut (f64, bool)| {
                    let edit = std::mem::take(edit);
                    ui.add(HotNumber::new(value).keys(keys).edit_now(edit));
                },
                (from, true),
            );
            h.run();
            press(&mut h);
            h.run();
            h.state().0
        };
        let typed = |then: Key| {
            move |h: &mut H| {
                h.event(egui::Event::Text("7".into()));
                h.run();
                h.key_press(then);
            }
        };
        assert_eq!(run(AfterEffects, 2.0, &typed(Key::Escape)), 2.0);
        assert_eq!(run(Illustrator, 2.0, &typed(Key::Escape)), 7.0);
        for keys in [AfterEffects, Illustrator] {
            assert_eq!(run(keys, 2.0, &typed(Key::Enter)), 7.0);
            assert_eq!(run(keys, 63.5, &|h| h.key_press(Key::Enter)), 63.5);
            assert_eq!(run(keys, 63.5, &|h| h.key_press(Key::ArrowUp)), 64.5);
        }
        let far = |key: Key| move |h: &mut H| h.key_press_modifiers(Modifiers::SHIFT, key);
        assert_eq!(run(AfterEffects, 2.0, &far(Key::ArrowUp)), 12.0);
        for (from, key, to) in [
            (2.0, Key::ArrowUp, 10.0),
            (260.0, Key::ArrowUp, 270.0),
            (160.0, Key::ArrowDown, 150.0),
            (2.0, Key::ArrowDown, 0.0),
        ] {
            assert_eq!(run(Illustrator, from, &far(key)), to);
        }
    }

    /// AI-TRANSFORM-027, 039 to 043: Tab goes by turns, past what is grey, and round.
    #[test]
    fn tab_goes_round_by_turns() {
        // (X and W beside each other, Y and H under them.)
        let mut h = egui_kittest::Harness::new_ui_state(
            |ui, (all, edit): &mut ([f64; 5], bool)| {
                let turns = [1, 3, 2, 4, 5];
                for (i, (value, turn)) in all.iter_mut().zip(turns).enumerate() {
                    let edit = i == 0 && std::mem::take(edit);
                    let number = HotNumber::new(value).round(Id::new("panel"), turn);
                    ui.add_enabled(i != 4, number.edit_now(edit));
                }
            },
            ([0.0; 5], true),
        );
        h.run();
        for text in ["1", "2", "3", "4", "5"] {
            h.event(egui::Event::Text(text.into()));
            h.run();
            h.key_press(Key::Tab);
            h.run();
            h.run();
        }
        // (The fifth is the first again.)
        assert_eq!(h.state().0, [5.0, 3.0, 2.0, 4.0, 0.0]);
        h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
        h.run();
        h.run();
        h.event(egui::Event::Text("6".into()));
        h.run();
        h.key_press(Key::Enter);
        h.run();
        assert_eq!(h.state().0, [6.0, 3.0, 2.0, 4.0, 0.0]);
    }

    #[test]
    fn dragged_values_lose_float_noise_but_keep_typed_digits() {
        let mut v = 25.0;
        for _ in 0..20 {
            v += 0.1;
        }
        assert_ne!(v, 27.0);
        assert_eq!(without_float_noise(v), 27.0);
        assert_eq!(without_float_noise(25.0 + 0.2), 25.2);
        assert_eq!(without_float_noise(0.1 + 0.2), 0.3);
        assert_eq!(without_float_noise(-0.1 - 0.2), -0.3);
        // Very small, very large, negative and whole values with up to
        // twelve digits are kept exactly.
        for typed in [
            25.123456789,
            1.0e-7,
            3.25e-12,
            -3.25e-12,
            1.5e-300,
            123456.789012,
            1.0e300,
            -9.87654321e250,
            -42.5,
            0.0,
            -0.0,
            1.0,
            -7.0,
            32767.0,
            123456789012.0,
            -1.0e15,
        ] {
            assert_eq!(
                without_float_noise(typed).to_bits(),
                typed.to_bits(),
                "{typed:e}"
            );
        }
        // Noise at the far ends goes too.
        assert_eq!(without_float_noise(3.2499999999999997e-12), 3.25e-12);
        assert_eq!(without_float_noise(1.0000000000000006e300), 1.0e300);
        assert_eq!(without_float_noise(-2.0000000000000004), -2.0);
        // More than twelve digits: rounded to twelve.
        assert_eq!(without_float_noise(1.0 / 3.0), 0.333333333333);
        assert!(without_float_noise(f64::NAN).is_nan());
        assert_eq!(without_float_noise(f64::INFINITY), f64::INFINITY);
        assert_eq!(without_float_noise(f64::NEG_INFINITY), f64::NEG_INFINITY);
    }

    #[test]
    fn timecodes_format_and_parse() {
        let tc = |fps| TimeFormat::timecode(fps);
        assert_eq!(timecode(300, 30.0), "0:00:10:00");
        assert_eq!(timecode(30 * 3600 + 15, 30.0), "1:00:00:15");
        assert_eq!(timecode(-30, 30.0), "-0:00:01:00");
        assert_eq!(tc(30.0).parse("0:00:10:00"), Some(300));
        assert_eq!(tc(30.0).parse("10:00"), Some(300));
        // Digits only: pairs from the right, like AE.
        assert_eq!(tc(30.0).parse("1000"), Some(300));
        assert_eq!(tc(25.0).parse("5"), Some(5));
        assert_eq!(tc(24.0).parse("1.12"), Some(36));
        assert_eq!(tc(30.0).parse("-1:00"), Some(-30));
        // A drop-frame separator in a non-drop format counts every frame.
        assert_eq!(tc(30.0).parse("0;00;02;15"), Some(75));
        assert_eq!(tc(30.0).parse("abc"), None);
        assert_eq!(tc(30.0).parse(""), None);
        assert_eq!(tc(30.0).parse("1:2:3:4:5"), None);
    }

    #[test]
    fn drop_frame_timecode_skips_frame_numbers() {
        let fps = 30000.0 / 1001.0;
        assert!(supports_drop_frame(fps));
        assert!(supports_drop_frame(60000.0 / 1001.0));
        assert!(!supports_drop_frame(30.0));
        assert!(!supports_drop_frame(25.0));
        let df = TimeFormat::timecode_drop(fps, true);
        // Minute 1 starts at ;02 (frames 00 and 01 are dropped).
        assert_eq!(df.format(1800), "0;01;00;02");
        assert_eq!(df.format(1799), "0;00;59;29");
        // Every tenth minute keeps them.
        assert_eq!(df.format(17982), "0;10;00;00");
        for f in [0, 1799, 1800, 17982, 107892, 123456] {
            let text = df.format(f);
            assert_eq!(df.parse(&text), Some(f), "{text}");
        }
        // 59.94 drops four.
        let df60 = TimeFormat::timecode_drop(60000.0 / 1001.0, true);
        assert_eq!(df60.format(3600), "0;01;00;04");
        // Non-drop at 29.97 counts 30 per second; drop-frame needs the rate.
        assert_eq!(
            TimeFormat::timecode_drop(fps, false).format(1800),
            "0:01:00:00"
        );
        assert_eq!(
            TimeFormat::timecode_drop(30.0, true).format(1800),
            "0:01:00:00"
        );
    }

    #[test]
    fn frames_and_feet_frames_count_from_their_start() {
        let frames = |start| TimeFormat {
            fps: 24.0,
            display: TimeDisplay::Frames { start },
            drop_frame: false,
        };
        assert_eq!(frames(0).format(240), "00240");
        assert_eq!(frames(1).format(0), "00001");
        assert_eq!(frames(1).parse("00241"), Some(240));
        assert_eq!(frames(0).parse("x"), None);
        let feet = |per_foot, start| TimeFormat {
            fps: 24.0,
            display: TimeDisplay::FeetFrames { per_foot, start },
            drop_frame: false,
        };
        // 35 mm: 16 frames per foot.
        assert_eq!(feet(16, 0).format(248), "0015+08");
        assert_eq!(feet(16, 0).parse("15+08"), Some(248));
        assert_eq!(feet(16, 0).parse("248"), Some(248));
        assert_eq!(feet(16, 1).format(0), "0000+01");
        // 16 mm: 40 frames per foot.
        assert_eq!(feet(40, 0).format(81), "0002+01");
        // AE's truncated division below zero.
        assert_eq!(feet(16, 0).format(-30), "-001+-14");
    }

    #[test]
    fn eval_numbers_and_chains() {
        assert_eq!(eval("950"), Some(950.0));
        assert_eq!(eval(" -12.5 "), Some(-12.5));
        assert_eq!(eval("950+10"), Some(960.0));
        assert_eq!(eval("10*3-5"), Some(25.0));
        assert_eq!(eval("1/0"), None);
        for no in ["nan", "NaN", "inf", "-Infinity", "1e999"] {
            assert_eq!(eval(no), None, "{no}");
        }
        assert_eq!(eval("abc"), None);
    }

    #[test]
    fn timecode_format() {
        assert_eq!(timecode(30, 30.0), "0:00:01:00");
        assert_eq!(timecode(30 * 61 + 5, 30.0), "0:01:01:05");
        assert_eq!(timecode(-1, 24.0), "-0:00:00:01");
    }
}

#[cfg(test)]
mod hot_number_tests {
    use egui::{Event, Key, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};

    use super::HotNumber;

    struct H {
        ctx: egui::Context,
        values: [f64; 2],
        rects: Vec<Rect>,
    }

    impl H {
        fn frame(&mut self, events: Vec<Event>) {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 200.0))),
                events,
                ..Default::default()
            };
            let mut rects = Vec::new();
            let values = &mut self.values;
            let mut out = self.ctx.run_ui(raw, |ui| {
                for v in values.iter_mut() {
                    rects.push(ui.add(HotNumber::new(v).decimals(1)).rect);
                }
            });
            out.textures_delta.clear();
            self.rects = rects;
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]);
            self.frame(Vec::new());
        }
    }

    #[test]
    fn click_selects_all_tab_moves_arrows_step() {
        let mut h = H {
            ctx: egui::Context::default(),
            values: [3.0, 7.0],
            rects: Vec::new(),
        };
        h.frame(Vec::new());
        let p = h.rects[0].center();
        let button = |pressed| Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.frame(vec![Event::PointerMoved(p), button(true)]);
        h.frame(vec![button(false)]);
        h.frame(Vec::new());
        h.frame(Vec::new());
        // Everything is selected: typing replaces "3.0".
        h.frame(vec![Event::Text("5".into())]);
        h.key(Key::Tab, Modifiers::NONE);
        assert_eq!(h.values[0], 5.0);
        // The second value is open; Up adds 1, Shift+Up 10, Cmd+Down −0.1.
        h.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!(h.values[1], 8.0);
        h.key(Key::ArrowUp, Modifiers::SHIFT);
        assert_eq!(h.values[1], 18.0);
        h.key(Key::ArrowDown, Modifiers::COMMAND);
        assert!((h.values[1] - 17.9).abs() < 1e-9, "{}", h.values[1]);
        // Shift+Tab goes back to the first; Escape leaves it unchanged.
        h.key(Key::Tab, Modifiers::SHIFT);
        h.frame(vec![Event::Text("9".into())]);
        h.key(Key::Escape, Modifiers::NONE);
        assert_eq!(h.values[0], 5.0);
    }
    fn button(pos: egui::Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// A middle-button drag pans the panel a value is in (AE): it does not
    /// scrub a hot number or move a slider; the primary button does.
    #[test]
    fn only_the_primary_button_drags_values() {
        let mut h = H {
            ctx: egui::Context::default(),
            values: [3.0, 7.0],
            rects: Vec::new(),
        };
        h.frame(Vec::new());
        let a = h.rects[0].center();
        let drag = |h: &mut H, which| {
            h.frame(vec![Event::PointerMoved(a), button(a, which, true)]);
            for i in 1..=5 {
                h.frame(vec![Event::PointerMoved(a + vec2(10.0 * i as f32, 0.0))]);
            }
            h.frame(vec![button(a + vec2(50.0, 0.0), which, false)]);
            h.frame(Vec::new());
        };
        drag(&mut h, PointerButton::Middle);
        assert_eq!(h.values, [3.0, 7.0]);
        drag(&mut h, PointerButton::Primary);
        assert!(h.values[0] > 3.0, "{}", h.values[0]);

        let ctx = egui::Context::default();
        let track = Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, 20.0));
        let mut value = 0.0;
        let run = |events: Vec<Event>, value: &mut f64| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 200.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                super::ae_slider(ui, track, value, 0.0..=100.0, "Amount");
            });
            out.textures_delta.clear();
        };
        let mid = track.center();
        run(Vec::new(), &mut value);
        run(
            vec![
                Event::PointerMoved(mid),
                button(mid, PointerButton::Middle, true),
            ],
            &mut value,
        );
        run(vec![Event::PointerMoved(mid + vec2(30.0, 0.0))], &mut value);
        run(vec![button(mid, PointerButton::Middle, false)], &mut value);
        assert_eq!(value, 0.0);
        run(vec![button(mid, PointerButton::Primary, true)], &mut value);
        run(vec![button(mid, PointerButton::Primary, false)], &mut value);
        assert!((value - 50.0).abs() < 1.0, "{value}");
    }
}
