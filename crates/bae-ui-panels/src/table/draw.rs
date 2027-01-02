//! Draws a window as its table says.

use bae_ui::a11y::Accessible as _;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::i18n::tr;
use bae_ui::theme::{self, color, metrics};
use bae_ui::widgets::{self, HotNumber, NumberKeys};
use bae_ui::{PanelContext, dialog, form, icons};
use egui::{Align2, Color32, Id, PointerButton, Response, Sense, Ui, Vec2, WidgetType, vec2};

use super::{Is, Kind, Number, Part, Picture, Place, Runs, Side, Step, Unit, Value, When, Window};

/// Space between a name and its control, and between controls side by side.
const GAP: f32 = 6.0;
/// The width of a number, if the table does not say it.
const NUMBER: f32 = 64.0;
/// The most a menu of choices and a text take.
const WIDEST: f32 = 220.0;
/// A step to the right.
const DEEP: f32 = 20.0;
/// The box of a check, and the space after it.
const CHECK: f32 = 20.0;
/// The shortest slider.
const SLIDER: f32 = 40.0;
/// Between the choices that are beside each other.
const BETWEEN: f32 = 14.0;
/// No name takes more of a narrow panel.
const NAMES: f32 = 0.45;

/// The window's controls, in a panel, a dialog or a bar.
pub fn show(ui: &mut Ui, cx: &mut PanelContext<'_>, window: &Window, side: &mut dyn Side) {
    let mut draw = Draw {
        window,
        cx,
        side,
        room: None,
        below: 0.0,
    };
    let row = match window.place {
        Place::Dialog => dialog::CONTROL_H,
        _ => form::ROW_H,
    };
    ui.push_id(window.id, |ui| {
        ui.spacing_mut().interact_size.y = row;
        ui.spacing_mut().item_spacing = vec2(GAP, if row > 20.0 { 8.0 } else { 4.0 });
        if window.id == "ai.properties" && bae_ui::suite::enabled(ui.ctx()) {
            ui.spacing_mut().interact_size.y = 21.;
            ui.spacing_mut().item_spacing.y = 7.;
        }
        if window.id == "ps.layers" && bae_ui::suite::enabled(ui.ctx()) {
            ui.spacing_mut().interact_size.y = 21.;
            ui.spacing_mut().item_spacing.y = 5.;
        }
        match window.place {
            // (That is the system's.)
            Place::Menus => {}
            Place::Bar => _ = ui.horizontal(|ui| draw.side_by_side(ui, &window.parts, false, true)),
            Place::Dialog => {
                if window.wide > 0.0 {
                    ui.set_width(window.wide);
                }
                draw.parts(ui, &window.parts, true);
            }
            Place::Panel => {
                let area = egui::ScrollArea::vertical().auto_shrink(false);
                area.show(ui, |ui| {
                    let pad = if bae_ui::suite::enabled(ui.ctx()) {
                        match window.id {
                            "ai.tools" => 3,
                            "ps.tools" => 1,
                            "ps.layers" => 4,
                            "edit_tools" => 7,
                            _ => metrics::PANEL_PADDING as i8,
                        }
                    } else {
                        metrics::PANEL_PADDING as i8
                    };
                    let frame = egui::Frame::new().inner_margin(pad);
                    frame.show(ui, |ui| {
                        if window.id == "ps.tools" && bae_ui::suite::enabled(ui.ctx()) {
                            ui.add_space(9.);
                        }
                        draw.parts(ui, &window.parts, true);
                        if window.id == "ai.tools" && bae_ui::suite::enabled(ui.ctx()) {
                            Draw::more_tools(ui);
                        }
                    });
                });
            }
        }
    });
}

/// The lines the window has for its panel's menu.
pub fn menu(ui: &mut Ui, cx: &mut PanelContext<'_>, window: &Window, side: &mut dyn Side) {
    let mut draw = Draw {
        window,
        cx,
        side,
        room: None,
        below: 0.0,
    };
    for part in window.parts.iter().filter(|p| is_panels_menu(p)) {
        draw.menu(ui, &part.parts);
    }
}

pub(super) struct Draw<'d, 'c> {
    pub(super) window: &'d Window,
    pub cx: &'d mut PanelContext<'c>,
    pub side: &'d mut dyn Side,
    /// How wide a control may be that has others beside it.
    room: Option<f32>,
    /// How much of a panel what follows needs, where a list goes down to its end.
    below: f32,
}

/// The menu of a panel itself; one with an id is a button among the others.
fn is_panels_menu(part: &Part) -> bool {
    part.kind == Kind::Menu && part.id.is_empty()
}

/// Whether its name is before it.
fn is_named(part: &Part) -> bool {
    !(part.name.is_empty() || part.bare)
        && matches!(
            part.kind,
            Kind::Row
                | Kind::Number(_)
                | Kind::Choice
                | Kind::Radio
                | Kind::Icons
                | Kind::Color
                | Kind::Text
        )
}

impl Draw<'_, '_> {
    /// Under each other, the names in a column of their own.
    fn parts(&mut self, ui: &mut Ui, parts: &[Part], can: bool) {
        let names = parts.iter().filter(|p| self.is_so(p.shown));
        let widest = names
            .filter_map(|p| self.named(p))
            .map(|p| text_width(ui, p.name.get()))
            .fold(0.0, f32::max);
        let names = widest.min(ui.available_width() * NAMES).ceil();
        let mut rest = parts;
        let below = self.below;
        while let Some((part, more)) = rest.split_first() {
            rest = more;
            let gap = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
            let follow = more.iter().filter(|p| self.is_so(p.shown));
            self.below = below + follow.map(|p| needs(p, gap)).sum::<f32>();
            match part.kind {
                // (Nor is there a space for what is not shown.)
                _ if is_panels_menu(part) || !self.is_so(part.shown) => {}
                Kind::Toggle
                    if self.window.id == "ps.tools"
                        && part.id == "quick_mask"
                        && bae_ui::suite::enabled(ui.ctx()) =>
                {
                    self.side.own(ui, self.cx, part);
                }
                Kind::Column | Kind::Slot => {
                    let n = more.iter().take_while(|p| p.kind == part.kind).count();
                    let these = &parts[parts.len() - more.len() - 1..][..n + 1];
                    rest = &more[n..];
                    match part.kind {
                        Kind::Column => self.columns(ui, these, can),
                        _ => self.slots(ui, these),
                    }
                }
                _ => _ = ui.push_id(place_of(part, more), |ui| self.part(ui, part, names, can)),
            }
        }
        self.below = below;
    }

    /// Whose name is before a line: its own, or that of the first in a row without one.
    fn named<'p>(&self, part: &'p Part) -> Option<&'p Part> {
        match part.kind {
            _ if is_named(part) => Some(part),
            Kind::Row if part.name.is_empty() && !part.parts.iter().any(is_high) => {
                let first = part.parts.iter().find(|p| self.is_so(p.shown));
                first.filter(|p| p.kind != Kind::Row && is_named(p))
            }
            _ => None,
        }
    }

    /// Beside each other; a group or tabs among them are a column of their own.
    fn columns(&mut self, ui: &mut Ui, columns: &[Part], can: bool) {
        let gap = 16.0;
        // (What is no column itself, as a button beside one, takes no more than it needs.)
        let wide = |c: &Part| match c.kind {
            _ if c.wide > 0.0 => c.wide,
            Kind::Toggle | Kind::Button | Kind::Icons | Kind::Note | Kind::Check => wants(ui, c)[0],
            _ => 0.0,
        };
        let wides: Vec<f32> = columns.iter().map(wide).collect();
        let left = wides.iter().filter(|w| **w == 0.0).count();
        let given: f32 = wides.iter().sum();
        let room = ui.available_width() - given - gap * (columns.len() - 1) as f32;
        let each = (room / left.max(1) as f32).max(80.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (i, (column, wide)) in columns.iter().zip(wides).enumerate() {
                let wide = if wide > 0.0 { wide } else { each };
                let layout = egui::Layout::top_down(egui::Align::Min);
                ui.allocate_ui_with_layout(vec2(wide, 0.0), layout, |ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    ui.set_width(wide);
                    let inside = match column.kind {
                        Kind::Column => &column.parts,
                        _ => std::slice::from_ref(column),
                    };
                    ui.push_id(i, |ui| self.parts(ui, inside, can));
                });
            }
        });
    }

    fn part(&mut self, ui: &mut Ui, part: &Part, names: f32, can: bool) {
        let can = can && self.is_so(part.when);
        match part.kind {
            Kind::Option | Kind::Item | Kind::Tool => {}
            Kind::Line => _ = ui.separator(),
            Kind::Space => ui.add_space(8.0),
            Kind::Note => {
                let text = egui::RichText::new(self.note(part)).color(color::TEXT_DIM);
                ui.add(egui::Label::new(text).wrap());
            }
            Kind::Group => {
                dialog::group(ui, part.name.get(), |ui| self.parts(ui, &part.parts, can));
            }
            Kind::Fold(open) => {
                let key = ui.id().with("open");
                let was: bool = ui.data(|d| d.get_temp(key)).unwrap_or(open);
                let mut open = was;
                let properties =
                    self.window.id == "ai.properties" && bae_ui::suite::enabled(ui.ctx());
                ui.horizontal(|ui| {
                    if !properties {
                        widgets::disclosure(ui, &mut open);
                    }
                    let title = form::heading(ui, part.name.get());
                    open ^= title.interact(Sense::click()).clicked();
                });
                if open != was {
                    ui.data_mut(|d| d.insert_temp(key, open));
                }
                if open {
                    self.parts(ui, &part.parts, can);
                    if properties {
                        let related = match part.name.en {
                            "Transform" => Some("ai.transform"),
                            "Appearance" => Some("ai.appearance"),
                            "Align" => Some("ai.align"),
                            _ => None,
                        };
                        if let Some(id) = related {
                            let (area, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 13.),
                                Sense::hover(),
                            );
                            let more = area.with_min_x(area.right() - 24.);
                            let arrow = ui.interact(more, ui.id().with(id), Sense::click());
                            ui.painter().text(
                                more.center(),
                                Align2::CENTER_CENTER,
                                "•••",
                                egui::FontId::proportional(10.),
                                if arrow.hovered() {
                                    Color32::WHITE
                                } else {
                                    color::TEXT
                                },
                            );
                            if arrow.on_hover_text(part.name.get()).clicked() {
                                self.cx.open_panel(id);
                            }
                        }
                    }
                }
            }
            // (With a width they are a list at the left: Preferences.)
            Kind::Tabs if part.wide > 0.0 => {
                let key = ui.id().with("tab");
                let mut at: usize = ui.data(|d| d.get_temp(key)).unwrap_or_default();
                ui.horizontal_top(|ui| {
                    let column = egui::Layout::top_down_justified(egui::Align::Min);
                    ui.allocate_ui_with_layout(vec2(part.wide, 0.0), column, |ui| {
                        ui.set_width(part.wide);
                        let checks = part.parts.iter().any(|t| t.is.is_some());
                        for (i, tab) in part.parts.iter().enumerate() {
                            if self.tab(ui, tab, i == at, checks, can) {
                                at = i;
                                ui.data_mut(|d| d.insert_temp(key, at));
                            }
                        }
                    });
                    ui.add_space(2.0 * GAP);
                    if let Some(tab) = part.parts.get(at) {
                        ui.vertical(|ui| ui.push_id(at, |ui| self.parts(ui, &tab.parts, can)));
                    }
                });
            }
            Kind::Tabs => {
                let key = ui.id().with("tab");
                let mut at: usize = ui.data(|d| d.get_temp(key)).unwrap_or_default();
                let tabs: Vec<&str> = part.parts.iter().map(|t| t.name.get()).collect();
                if dialog::tabs(ui, &mut at, &tabs) {
                    ui.data_mut(|d| d.insert_temp(key, at));
                }
                ui.add_space(GAP);
                if let Some(tab) = part.parts.get(at) {
                    ui.push_id(at, |ui| self.parts(ui, &tab.parts, can));
                }
            }
            Kind::List(high) => self.rows(ui, part, high, can),
            Kind::Own(high) => self.own(ui, part, high, can),
            _ => {
                let named = self.named(part);
                ui.horizontal(|ui| {
                    if part.deep > 0.0 {
                        ui.add_space(part.deep * DEEP);
                    }
                    if let Some(named) = named {
                        let text = ui.available_width().min(names);
                        form::label_to(ui, text, named.name.get());
                    } else if names > 0.0 && matches!(part.kind, Kind::Check | Kind::Button) {
                        // As the controls above it.
                        ui.add_space(names + GAP);
                    }
                    match part.kind {
                        Kind::Row => {
                            let said = named.is_some_and(|n| n.kind != Kind::Row);
                            self.side_by_side(ui, &part.parts, said, can);
                        }
                        Kind::Menu => self.menu_button(ui, part),
                        _ => self.control(ui, part, can),
                    }
                });
            }
        }
    }

    /// What a note says: what the side has to say, or what the table does.
    fn note(&self, part: &Part) -> String {
        match self.side.is(self.cx, part) {
            Is::Now(Value::Text(text)) => text,
            _ => part.name.get().to_owned(),
        }
    }

    /// A menu among the controls (what can be done with presets).
    fn menu_button(&mut self, ui: &mut Ui, part: &Part) {
        let name = part.name.get();
        let button = match part.icon {
            Some(_) => icon_button(ui, part, false),
            None => icons::button(ui, icons::Icon::Settings, 22.0, false)
                .labeled(WidgetType::Button, name)
                .on_hover_text(name),
        };
        egui::Popup::menu(&button).show(|ui| self.menu(ui, &part.parts));
    }

    /// `said`: the name of the first is there already.
    fn side_by_side(&mut self, ui: &mut Ui, parts: &[Part], said: bool, can: bool) {
        if parts.iter().any(is_high) {
            return self.columns(ui, parts, can);
        }
        let shown: Vec<&Part> = parts.iter().filter(|p| self.is_so(p.shown)).collect();
        let rooms = match self.window.place {
            // (As wide as it is: a bar is one line.)
            Place::Bar => vec![None; shown.len()],
            _ => {
                let room = self.room.take().unwrap_or_else(|| ui.available_width());
                let rooms = rooms(ui, &shown, said, room);
                rooms.into_iter().map(Some).collect()
            }
        };
        for (i, (part, room)) in shown.into_iter().zip(rooms).enumerate() {
            self.room = room;
            let named = is_named(part) && !(said && i == 0);
            ui.push_id((part.id, i), |ui| {
                let can = can && self.is_so(part.when);
                match part.kind {
                    Kind::Line => _ = ui.separator(),
                    Kind::Space => ui.add_space(8.0),
                    Kind::List(high) => self.rows(ui, part, high, can),
                    Kind::Own(high) => self.own(ui, part, high, can),
                    Kind::Row => {
                        if named {
                            ui.label(part.name.get());
                        }
                        self.side_by_side(ui, &part.parts, false, can);
                    }
                    Kind::Note => _ = ui.colored_label(color::TEXT_DIM, self.note(part)),
                    Kind::Menu => self.menu_button(ui, part),
                    _ => {
                        if named {
                            ui.label(part.name.get());
                        }
                        self.control(ui, part, can);
                    }
                }
            });
        }
        self.room = None;
    }

    /// One of the tabs at the left, with its check if it has one: whether it was chosen.
    fn tab(&mut self, ui: &mut Ui, tab: &Part, on: bool, checks: bool, can: bool) -> bool {
        let name = |ui: &mut Ui| ui.selectable_label(on, tab.name.get()).clicked();
        if !checks {
            return name(ui);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let left = ui.cursor().left();
            if tab.is.is_some() {
                ui.push_id(tab.id, |ui| self.control(ui, tab, can));
            }
            // (The names are under each other.)
            ui.add_space((left + CHECK - ui.cursor().left()).max(0.0));
            let rest = egui::Layout::top_down_justified(egui::Align::Min);
            ui.with_layout(rest, name).inner
        })
        .inner
    }

    /// Whether what a control needs is so.
    fn is_so(&self, when: Option<When>) -> bool {
        let Some(when) = when else { return true };
        let Some(other) = self.window.part(when.id) else {
            return true;
        };
        let value = match self.side.is(self.cx, other) {
            // (Where nothing works yet it is seen as it opens.)
            Is::NotDone => other.is.clone(),
            Is::Now(value) => Some(value),
            Is::Idle(value) => value,
            Is::Mixed => None,
        };
        let so = match value {
            Some(Value::On(on)) => on,
            Some(Value::Text(is)) => when.is.split('|').any(|one| one == is),
            _ => false,
        };
        so != when.not
    }

    /// The control alone. One that cannot be used is grey; one that nobody made says so.
    fn control(&mut self, ui: &mut Ui, part: &Part, can: bool) {
        let is = match part.kind {
            Kind::Button => match self.side.is(self.cx, part) {
                // (Nothing is to be shown in it. What only opens a window can be looked at before
                // any of it works.)
                Is::Now(_) | Is::Mixed => Is::Mixed,
                Is::NotDone if part.runs != Runs::default() => Is::Mixed,
                other => other,
            },
            _ => self.side.is(self.cx, part),
        };
        let not_done = is == Is::NotDone;
        let (can, mixed, value) = match is {
            Is::NotDone => (false, false, part.is.clone()),
            Is::Idle(value) => (false, value.is_none(), value.or(part.is.clone())),
            Is::Mixed => (can, true, part.is.clone()),
            Is::Now(value) => (can, false, Some(value)),
        };
        let drawn = ui.scope(|ui| {
            if !can {
                ui.disable();
            }
            self.draw(ui, part, value, mixed);
        });
        if not_done {
            let id = drawn.response.id.with("not done");
            let over = ui.interact(drawn.response.rect, id, Sense::hover());
            over.on_hover_text(tr("Not done yet"));
        }
    }

    fn draw(&mut self, ui: &mut Ui, part: &Part, value: Option<Value>, mixed: bool) {
        let name = part.name.get();
        let set = match (part.kind, value) {
            (Kind::Number(n), Some(Value::Number(v))) => self.number(ui, part, n, v, mixed),
            (Kind::Check, Some(Value::On(mut on))) => {
                let changed = widgets::checkbox(ui, &mut on, name).changed();
                changed.then_some((Value::On(on), Step::Done))
            }
            (Kind::Tab, Some(Value::On(mut on))) => {
                let check = widgets::checkbox(ui, &mut on, "");
                let changed = check.changed();
                check.labeled_toggle(WidgetType::Checkbox, name, on);
                changed.then_some((Value::On(on), Step::Done))
            }
            (Kind::Toggle, Some(Value::On(on))) => {
                let pressed = icon_button(ui, part, on).clicked();
                pressed.then_some((Value::On(!on), Step::Done))
            }
            (Kind::Choice, Some(Value::Text(now))) => self.choice(ui, part, &now, mixed),
            (Kind::Radio | Kind::Icons, Some(Value::Text(now))) => {
                let mut picked = None;
                let mut each = |ui: &mut Ui| {
                    for option in part.parts.iter().filter(|p| p.kind == Kind::Option) {
                        let on = !mixed && option.id == now;
                        let each = |ui: &mut Ui| match part.kind {
                            Kind::Icons => icon_button(ui, option, on).clicked(),
                            _ => widgets::radio(ui, on, option.name.get()).clicked(),
                        };
                        let pressed = match self.side.has_choice(part, option.id) {
                            true => each(ui),
                            false => ui.add_enabled_ui(false, each).inner,
                        };
                        if pressed && !on {
                            picked = Some((Value::Text(option.id.to_owned()), Step::Done));
                        }
                    }
                };
                let between = match part.kind {
                    Kind::Icons => 1.0,
                    _ => BETWEEN,
                };
                let room = self.room.unwrap_or(f32::INFINITY).min(ui.available_width());
                let fits = self.window.place == Place::Bar || wants(ui, part)[0] < room + 1.0;
                if part.down || !fits {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        each(ui);
                    });
                } else {
                    ui.spacing_mut().item_spacing.x = between;
                    each(ui);
                }
                picked
            }
            (Kind::Color, Some(Value::Color(mut rgba))) => {
                let was = rgba;
                let size = vec2(if part.wide > 0.0 { part.wide } else { 32.0 }, 18.0);
                match color_picker::color_button(ui, part.id, &mut rgba, size, name, name) {
                    ColorEdit::None => None,
                    ColorEdit::Live(c) => Some((Value::Color(c), Step::Going)),
                    ColorEdit::Commit(c) => Some((Value::Color(c), Step::Done)),
                    ColorEdit::Cancel => Some((Value::Color(was), Step::Back)),
                }
            }
            (Kind::Text, Some(Value::Text(now))) => text(ui, part, self.room, now, mixed),
            (Kind::Button, _) => {
                let pressed = match part.icon {
                    Some(_) => icon_button(ui, part, false).clicked(),
                    None => {
                        let wide = form::button_width(ui, name).max(part.wide);
                        form::button_enabled(ui, ui.is_enabled(), name, wide).clicked()
                    }
                };
                if pressed && part.runs != Runs::default() {
                    self.opens(part);
                } else if pressed {
                    self.side.press(self.cx, part);
                }
                None
            }
            _ => None,
        };
        if let Some((value, step)) = set {
            self.side.set(self.cx, part, value, step);
        }
    }

    fn number(
        &self,
        ui: &mut Ui,
        part: &Part,
        n: Number,
        was: f64,
        mixed: bool,
    ) -> Option<(Value, Step)> {
        let unit = self.side.unit(self.cx, n.unit);
        let key = ui.id().with("dragged");
        // (While it is dragged the project shows the new value; the drag goes on from its own.)
        let dragged: Option<f64> = ui.data(|d| d.get_temp(key));
        let mut shown = dragged.unwrap_or(was * unit.times);
        let before = shown;
        let [from, to] = [n.from, n.to].map(|v| v * unit.times);
        let written = |v: f64| written(v, n.decimals);
        let read = |text: &str| typed(text, n.unit, unit);
        let wide = if part.wide > 0.0 { part.wide } else { NUMBER };
        let wide = match self.room {
            Some(room) if !n.slider => room - presets_width(part),
            _ => wide,
        };
        let (mut going, mut ends) = (false, false);
        let slides = match self.room {
            // (Beside others only where there is room for it.)
            Some(room) => room - wide - 3.0 * GAP,
            None => (ui.available_width() - wide - 3.0 * GAP).max(SLIDER),
        };
        if n.slider && self.window.place != Place::Bar && slides >= SLIDER {
            let size = vec2(slides.min(WIDEST), ui.spacing().interact_size.y);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let slider = widgets::ae_slider(ui, rect, &mut shown, from..=to, part.name.get());
            going = slider.is_pointer_button_down_on();
            ends = slider.drag_stopped() || slider.clicked();
            if slider.changed() {
                let digits = 10f64.powi(n.decimals.into());
                shown = (shown * digits).round() / digits;
            }
        }
        let boxed = matches!(self.window.id, "ai.properties" | "ps.layers")
            && bae_ui::suite::enabled(ui.ctx());
        let hot = HotNumber::new(&mut shown)
            .speed(n.by * unit.times)
            .decimals(n.decimals.into())
            .suffix(unit.sign)
            .range(from..=to)
            .mixed(mixed)
            .text(&written, &read)
            .keys(self.window.keys)
            .live(n.live)
            .label(part.name.get());
        let hot = match self.window.keys {
            NumberKeys::Illustrator => hot.round(Id::new(self.window.id), n.turn),
            NumberKeys::AfterEffects => hot,
        };
        let field = if boxed {
            let painter = ui.painter().clone();
            let bg = painter.add(egui::Shape::Noop);
            let field = ui.add(hot.boxed(wide).tint(color::TEXT_STRONG));
            let ink = if field.hovered() { 36 } else { 26 };
            painter.set(
                bg,
                egui::Shape::rect_filled(field.rect.expand(1.), 2., Color32::from_gray(ink)),
            );
            field
        } else {
            ui.add(hot.field_width(wide))
        };
        going |= field.dragged_by(PointerButton::Primary);
        ends |= field.drag_stopped_by(PointerButton::Primary);
        if n.live {
            let typed = widgets::is_typed(ui, &field);
            going |= typed;
            ends |= dragged.is_some() && !going;
        }
        let value = |v: f64| Value::Number(v / unit.times);
        if ends {
            ui.data_mut(|d| d.remove::<f64>(key));
            return Some((value(shown), Step::Done));
        }
        if going {
            ui.data_mut(|d| d.insert_temp(key, shown));
            return (shown != before).then(|| (value(shown), Step::Going));
        }
        if let Some(chosen) = self.preset(ui, part, was) {
            return Some((Value::Number(chosen), Step::Done));
        }
        (shown != before).then(|| (value(shown), Step::Done))
    }

    /// A number that has some to choose from (the weight of a stroke) shows them in a menu.
    fn preset(&self, ui: &mut Ui, part: &Part, now: f64) -> Option<f64> {
        if part.parts.is_empty() {
            return None;
        }
        let of = |p: &Part| p.id.parse::<f64>().ok();
        let at = part.parts.iter().position(|p| of(p) == Some(now));
        let names = part.parts.iter().map(|p| match p.kind {
            Kind::Option if p.name.is_empty() => Some(p.id),
            Kind::Option => Some(p.name.get()),
            _ => None,
        });
        let names: Vec<Option<&str>> = names.collect();
        let id = ui.id().with("presets");
        let picked = widgets::list_dropdown(ui, id, "", at, &names, 22.0, part.name.get());
        picked.and_then(|i| of(&part.parts[i]))
    }

    fn choice(&self, ui: &mut Ui, part: &Part, now: &str, mixed: bool) -> Option<(Value, Step)> {
        let own = self.side.choices(self.cx, part);
        let of_table = || {
            let options = part.parts.iter().map(|p| match p.kind {
                Kind::Option => Some((p.id.to_owned(), p.name.get().to_owned())),
                _ => None,
            });
            options.collect()
        };
        let all: Vec<Option<(String, String)>> = match own {
            Some(own) => own.into_iter().map(Some).collect(),
            None => of_table(),
        };
        let names: Vec<Option<&str>> = all.iter().map(|o| o.as_ref().map(|o| &*o.1)).collect();
        let at = all
            .iter()
            .position(|o| o.as_ref().is_some_and(|o| o.0 == now));
        let shown = match at {
            _ if mixed => "",
            Some(at) => names[at].unwrap_or_default(),
            None => now,
        };
        let texts: Vec<&str> = names.iter().flatten().copied().collect();
        let fits = widgets::dropdown_fit_width(ui, &texts);
        let wide = match part.wide {
            _ if let Some(room) = self.room => room,
            0.0 if self.window.place == Place::Bar => fits,
            0.0 => fits.max(ui.available_width()).min(WIDEST.max(fits)),
            wide => wide,
        };
        let wide = wide.min(ui.available_width().max(48.0));
        let id = ui.id().with("choice");
        let has = |i: usize| {
            let one = all.get(i).and_then(Option::as_ref);
            one.is_none_or(|(choice, _)| self.side.has_choice(part, choice))
        };
        let name = part.name.get();
        let picked = widgets::long_dropdown(ui, id, shown, at, &names, has, wide, name);
        let (value, _) = all.into_iter().nth(picked?)??;
        (mixed || value != now).then_some((Value::Text(value), Step::Done))
    }

    /// How large what the craft fills is: `high`, or, 0, down to the end of the panel.
    fn size(&self, ui: &Ui, part: &Part, high: f32) -> Vec2 {
        let high = match (high, self.window.place) {
            (0.0, Place::Panel) => {
                let end = ui.clip_rect().bottom() - metrics::PANEL_PADDING;
                (end - ui.cursor().top() - self.below).max(60.0)
            }
            (0.0, _) => 160.0,
            _ => high,
        };
        let wide = match part.wide {
            _ if let Some(room) = self.room => room,
            0.0 => ui.available_width(),
            wide => wide,
        };
        vec2(wide, high)
    }

    fn rows(&mut self, ui: &mut Ui, part: &Part, high: f32, can: bool) {
        let size = self.size(ui, part, high);
        ui.add_enabled_ui(can, |ui| self.list(ui, part, size));
    }

    fn own(&mut self, ui: &mut Ui, part: &Part, high: f32, can: bool) {
        // (Where nobody draws it nothing may be left behind, as the space after it.)
        // (What is as high as there is room knows by its rectangle how much that is.)
        let place = egui::Rect::from_min_size(ui.cursor().min, self.size(ui, part, high));
        let build = egui::UiBuilder::new();
        let mut drawn = ui.new_child(match high {
            0.0 => build.max_rect(place),
            _ => build,
        });
        if !can {
            drawn.disable();
        }
        if self.side.own(&mut drawn, self.cx, part) {
            ui.advance_cursor_after_rect(drawn.min_rect());
            return;
        }
        let high = if high > 0.0 {
            high
        } else {
            ui.available_height().clamp(40.0, 160.0)
        };
        let wide = match part.wide {
            _ if let Some(room) = self.room => room,
            0.0 => ui.available_width(),
            wide => wide,
        };
        let (rect, response) = ui.allocate_exact_size(vec2(wide, high), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 3.0, color::ROW);
        if text_width(ui, part.name.get()) < rect.width() - 4.0 {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                part.name.get(),
                theme::body(),
                color::TEXT_DISABLED,
            );
        }
        response.on_hover_text(tr("Not done yet"));
    }

    fn menu(&mut self, ui: &mut Ui, parts: &[Part]) {
        for part in parts {
            if !self.is_so(part.shown) {
                continue;
            }
            match part.kind {
                Kind::Line => _ = ui.separator(),
                Kind::Menu => _ = ui.menu_button(part.name.get(), |ui| self.menu(ui, &part.parts)),
                Kind::Item => {
                    // (What only opens a window can be looked at before any of it works.)
                    let opens = part.runs.opens.is_some() || part.runs.action.is_some();
                    let is = match opens {
                        true => Is::Now(Value::On(false)),
                        false => self.side.is(self.cx, part),
                    };
                    let can = !matches!(is, Is::NotDone | Is::Idle(_)) && self.is_so(part.when);
                    let on = is == Is::Now(Value::On(true));
                    // (What is on has a check mark behind it, not the bar of what is pointed at.)
                    let line = egui::Button::selectable(false, part.name.get());
                    let line = if on { line.right_text("      ") } else { line };
                    let mut line = ui.add_enabled(can, line);
                    if on {
                        let at = line.rect.right_center() - vec2(10.0, 0.0);
                        let at = egui::Rect::from_center_size(at, vec2(12.0, 12.0));
                        widgets::paint_check(ui.painter(), at, color::TEXT_STRONG);
                        line = line.labeled_toggle(WidgetType::Checkbox, part.name.get(), on);
                    }
                    if is == Is::NotDone {
                        line = line.on_disabled_hover_text(tr("Not done yet"));
                    }
                    if line.clicked() {
                        match is {
                            _ if opens => self.opens(part),
                            Is::Now(Value::On(on)) => {
                                (self.side).set(self.cx, part, Value::On(!on), Step::Done);
                            }
                            _ => self.side.press(self.cx, part),
                        }
                        ui.close();
                    }
                }
                _ => {}
            }
        }
    }
}

/// Whether it is higher than a line.
fn is_high(part: &Part) -> bool {
    matches!(
        part.kind,
        Kind::Column | Kind::Group | Kind::Fold(_) | Kind::Tabs | Kind::List(_)
    )
}

/// About how much room a part needs that is under a list; `line`: one of a panel's lines.
fn needs(part: &Part, line: f32) -> f32 {
    match part.kind {
        Kind::Option | Kind::Item | Kind::Tool => 0.0,
        Kind::Menu if part.id.is_empty() => 0.0,
        Kind::Line => 10.0,
        Kind::Space => 12.0,
        Kind::Own(0.0) | Kind::List(0.0) => 60.0,
        Kind::Own(high) | Kind::List(high) => high + 4.0,
        Kind::Fold(false) => line,
        Kind::Group | Kind::Fold(_) => {
            line + part.parts.iter().map(|p| needs(p, line)).sum::<f32>()
        }
        _ => line,
    }
}

/// What tells it from the others beside it, wherever these come from.
fn place_of(part: &Part, more: &[Part]) -> (&'static str, usize) {
    (part.id, more.len())
}

/// Of the button beside a number that has some to choose from.
fn presets_width(part: &Part) -> f32 {
    if part.parts.is_empty() {
        0.0
    } else {
        22.0 + GAP
    }
}

/// How wide a control wants to be beside others, and is at least; without its name.
fn wants(ui: &Ui, part: &Part) -> [f32; 2] {
    let name = part.name.get();
    let or = |wide: f32| if part.wide > 0.0 { part.wide } else { wide };
    match part.kind {
        Kind::Number(n) if n.slider => {
            let field = or(NUMBER) + presets_width(part);
            [field + 3.0 * GAP + 100.0, field]
        }
        Kind::Number(_) => [or(NUMBER), or(NUMBER).min(34.0)].map(|w| w + presets_width(part)),
        Kind::Choice => {
            let names: Vec<&str> = part.parts.iter().map(|p| p.name.get()).collect();
            let fits = or(widgets::dropdown_fit_width(ui, &names).min(WIDEST));
            [fits, fits.min(48.0)]
        }
        Kind::Text => [or(120.0), or(120.0).min(40.0)],
        Kind::Own(_) | Kind::List(_) => [or(60.0), or(20.0)],
        Kind::Check => [24.0 + text_width(ui, name); 2],
        Kind::Radio => {
            let each = part
                .parts
                .iter()
                .map(|p| 24.0 + text_width(ui, p.name.get()));
            [match part.down {
                true => each.fold(0.0, f32::max),
                false => each.map(|w| w + BETWEEN).sum::<f32>() - BETWEEN,
            }; 2]
        }
        Kind::Icons if part.down => [22.0; 2],
        Kind::Icons => [23.0 * part.parts.len() as f32 - 1.0; 2],
        Kind::Button if part.icon.is_none() => [form::button_width(ui, name).max(part.wide); 2],
        Kind::Toggle | Kind::Button | Kind::Menu => [22.0; 2],
        Kind::Color => [or(32.0); 2],
        Kind::Note => [text_width(ui, name); 2],
        Kind::Row => {
            let all = part.parts.iter().map(|p| {
                let name = name_width(ui, p);
                wants(ui, p).map(|w| w + name + GAP)
            });
            all.fold([0.0; 2], |a, b| [a[0] + b[0], a[1] + b[1]])
        }
        Kind::Line | Kind::Space => [8.0; 2],
        _ => [0.0; 2],
    }
}

/// Of the name before a control, and the space after it.
fn name_width(ui: &Ui, part: &Part) -> f32 {
    match is_named(part) {
        true => text_width(ui, part.name.get()) + GAP,
        false => 0.0,
    }
}

/// How wide each of `parts` is beside the others where there are `room` points for all: what can
/// be narrower is where they do not fit, and lists of choices take what is left.
/// (`said`: without the name of the first.)
fn rooms(ui: &Ui, parts: &[&Part], said: bool, room: f32) -> Vec<f32> {
    let all: Vec<[f32; 2]> = parts.iter().map(|p| wants(ui, p)).collect();
    let sum = |at: usize| all.iter().map(|w| w[at]).sum::<f32>();
    let names = parts.iter().skip(said.into());
    let names: f32 = names.map(|p| name_width(ui, p)).sum();
    let room = room - names - GAP * parts.len().saturating_sub(1) as f32;
    let (want, least) = (sum(0), sum(1));
    if want > room {
        let part = ((room - least) / (want - least).max(1.0)).clamp(0.0, 1.0);
        return all.iter().map(|[w, l]| l + (w - l) * part).collect();
    }
    let slides = |p: &Part| matches!(p.kind, Kind::Number(n) if n.slider);
    let grows = |p: &Part| {
        slides(p) || p.wide == 0.0 && matches!(p.kind, Kind::Choice | Kind::Text | Kind::Own(_))
    };
    let count = parts.iter().filter(|p| grows(p)).count().max(1) as f32;
    let more = |p: &Part, w: f32| match p.kind {
        Kind::Own(_) if grows(p) => w + (room - want) / count,
        _ if slides(p) => (w + (room - want) / count).min(WIDEST + w - 100.0),
        _ if grows(p) => (w + (room - want) / count).min(WIDEST.max(w)),
        _ => w,
    };
    let each = parts.iter().zip(&all);
    each.map(|(p, w)| more(p, w[0])).collect()
}

fn text_width(ui: &Ui, text: &str) -> f32 {
    let galley = (ui.painter()).layout_no_wrap(text.to_owned(), theme::body(), color::TEXT);
    galley.size().x
}

/// A button with an icon; without one, with its name.
fn icon_button(ui: &mut Ui, part: &Part, on: bool) -> Response {
    let name = part.name.get();
    let button = match &part.icon {
        Some(Picture::Icon(icon)) => icons::button(ui, *icon, 22.0, on),
        Some(picture) => {
            let (rect, button) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
            let back = match (on, button.hovered()) {
                (true, _) => color::ROW_SELECTED,
                (false, true) => color::HOVER,
                _ => Color32::TRANSPARENT,
            };
            ui.painter().rect_filled(rect, 3.0, back);
            picture.paint(ui.painter(), rect.shrink(3.0), color::ICON);
            button
        }
        None => return ui.add(egui::Button::selectable(on, name)),
    };
    let button = button.labeled_toggle(WidgetType::Button, name, on);
    button.on_hover_text(name)
}

/// A field for text: what is typed is seen at once, and stays with Enter or a click elsewhere.
fn text(
    ui: &mut Ui,
    part: &Part,
    room: Option<f32>,
    now: String,
    mixed: bool,
) -> Option<(Value, Step)> {
    let key: Id = ui.id().with("typed");
    let typed: Option<String> = ui.data(|d| d.get_temp(key));
    let changes = typed.is_some();
    let mut text = typed.unwrap_or_else(|| if mixed { String::new() } else { now });
    let wide = match part.wide {
        _ if let Some(room) = room => room,
        0.0 => ui.available_width().min(WIDEST),
        wide => wide,
    };
    let field = ui.add(dialog::text_edit(&mut text, wide));
    let field = field.labeled(WidgetType::TextEdit, part.name.get());
    if field.lost_focus() && changes {
        ui.data_mut(|d| d.remove::<String>(key));
        let back = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let step = if back { Step::Back } else { Step::Done };
        return Some((Value::Text(text), step));
    }
    field.changed().then(|| {
        ui.data_mut(|d| d.insert_temp(key, text.clone()));
        (Value::Text(text), Step::Going)
    })
}

/// No more digits than there are.
fn written(v: f64, decimals: u8) -> String {
    let text = format!("{v:.*}", usize::from(decimals));
    let text = match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.'),
        false => &text,
    };
    if text == "-0" { "0" } else { text }.to_owned()
}

/// A number that was typed, a sum, or a length in another unit than the one that is shown.
fn typed(text: &str, unit: &str, shown: Unit) -> Option<f64> {
    let text = text.trim();
    let number = text.trim_end_matches(|c: char| c.is_alphabetic() || "\"'%°".contains(c));
    let value = widgets::eval(number)?;
    let sign = text[number.len()..].to_lowercase();
    let points = match sign.as_str() {
        "pt" | "px" => 1.0,
        "in" | "\"" => 72.0,
        "mm" => 72.0 / 25.4,
        "cm" => 720.0 / 25.4,
        "pc" | "p" => 12.0,
        "ft" | "'" => 864.0,
        "q" | "h" | "ha" => 18.0 / 25.4,
        _ => return Some(value),
    };
    match unit {
        "length" => Some(value * points * shown.times),
        _ => Some(value),
    }
}

#[cfg(test)]
pub(super) fn typed_for_tests(text: &str, times: f64) -> Option<f64> {
    typed(text, "length", Unit { times, sign: "" })
}
