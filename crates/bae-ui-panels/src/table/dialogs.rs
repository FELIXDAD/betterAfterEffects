//! The dialogs of a craft's tables: they keep their values until OK, which runs one command.

use std::collections::HashMap;

use bae_app::Resources;
use bae_model::PREVIEW;
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui::dialog::{self, DialogHost, Outcome};
use bae_ui::i18n::tr;
use bae_ui::{Invocation, PanelContext, widgets};
use egui::{Id, Ui};
use parking_lot::Mutex;
use serde_json::{Map, Value as Json, json};

use super::{Is, Kind, Listed, Part, Row, Side, Step, Tables, Unit, Value, Window};

/// The values of a dialog's controls, by their ids.
pub type Values = HashMap<&'static str, Value>;

/// What a craft's dialogs have of it.
pub trait DialogSide: Send + Sync + 'static {
    /// Whether there is a command of this name. Where there is none all is grey.
    fn knows(&self, command: &str) -> bool;

    /// The dialog opens: `values` are those it had last, or the table's. What depends on what is
    /// selected goes in here.
    fn opens(&self, _: &PanelContext<'_>, _: &Window, _: &mut Values) {}

    /// Whether what it would do can be seen before OK (of a window with Preview). It cannot when
    /// it is nothing of the project.
    fn shows(&self, _: &Invocation) -> bool {
        true
    }

    /// Whether anybody does something with this control: a dialog can work while some of it is
    /// still to be made.
    fn has(&self, _: &Window, _: &Part) -> bool {
        true
    }

    /// As [`Side::has_choice`].
    fn has_choice(&self, _: &Window, _: &Part, _: &str) -> bool {
        true
    }

    /// Whether what is selected has several values of this one: it is empty then, and stays out of
    /// what OK runs until somebody gives it one. Only asked where `values` has none.
    fn is_mixed(&self, _: &Window, _: &Part) -> bool {
        false
    }

    /// Whether nothing can be done with this one now, though it is made: it is grey.
    fn is_off(&self, _: &Window, _: &Part) -> bool {
        false
    }

    /// `control` got another value: what goes with it (the other sides, while they are linked).
    fn changed(&self, _: &PanelContext<'_>, _: &Window, _: &Part, _: &mut Values) {}

    /// What OK runs: `command` with the values, by the controls' ids, and what it is about beside
    /// them (`objects`: what is selected), or another command with what the craft makes of these.
    /// `None`: there is nothing to do it to.
    fn runs(
        &self,
        _: &PanelContext<'_>,
        _: &Window,
        command: &str,
        values: Map<String, Json>,
    ) -> Option<Invocation> {
        Some(Invocation::with_params(command, Json::Object(values)))
    }

    /// OK runs this now ([`DialogSide::runs`] is asked all the time, for what is to be seen).
    fn ran(&self, _: &mut PanelContext<'_>, _: &Invocation) {}

    /// A button of the dialog that does not end it, if it [takes](DialogSide::takes) it.
    fn press(&self, _: &mut PanelContext<'_>, _: &Part, _: &mut Values) {}

    /// A dialog that has only Done was closed.
    fn closed(&self, _: &mut PanelContext<'_>, _: &Window, _: &Values) {}

    /// Whether [`DialogSide::press`] takes this button, or [`DialogSide::listed`] what is done
    /// with this list.
    fn takes(&self, _: &Part) -> bool {
        false
    }

    /// As [`Side::own`], for a dialog.
    fn own(&self, _: &mut Ui, _: &mut PanelContext<'_>, _: &Part, _: &mut Values) -> bool {
        false
    }

    /// As [`Side::rows`].
    fn rows(&self, _: &PanelContext<'_>, _: &Part, _: &Values) -> usize {
        0
    }

    /// As [`Side::row`].
    fn row(&self, _: &PanelContext<'_>, _: &Part, _: usize, _: &Values) -> Row {
        Row::default()
    }

    /// As [`Side::listed`].
    fn listed(&self, _: &mut PanelContext<'_>, _: &Part, _: Listed, _: &mut Values) {}

    /// As [`Side::choices`].
    fn choices(&self, _: &PanelContext<'_>, _: &Part) -> Option<Vec<(String, String)>> {
        None
    }

    /// As [`Side::unit`].
    fn unit(&self, _: &PanelContext<'_>, name: &str) -> Unit {
        Unit::of(name)
    }
}

/// Draws the dialogs of `tables`, one at a time.
pub struct TableDialogs {
    tables: &'static Tables,
    side: Box<dyn DialogSide>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    open: Option<Open>,
    /// What each was closed with (Illustrator starts with that the next time).
    last: HashMap<&'static str, Values>,
    preview: bool,
}

struct Open {
    window: &'static Window,
    /// `None`: it has not been drawn yet.
    values: Option<Values>,
    /// What is shown in the project now.
    shown: Option<Invocation>,
}

impl TableDialogs {
    pub fn new(tables: &'static Tables, side: impl DialogSide) -> Self {
        TableDialogs {
            tables,
            side: Box::new(side),
            state: Mutex::default(),
        }
    }

    /// Opens a dialog, if there is one with this id.
    pub fn open(&self, id: &str) -> bool {
        let Some(window) = self.tables.get(id) else {
            return false;
        };
        self.state.lock().open = Some(Open {
            window,
            values: None,
            shown: None,
        });
        true
    }
}

/// The button that makes everything as the table has it.
const RESET: &str = "reset";

/// The values of a dialog while it is open.
struct Draft<'d> {
    window: &'static Window,
    side: &'d dyn DialogSide,
    values: &'d mut Values,
    /// The command is there.
    works: bool,
    /// The button that ended it.
    ended: Option<&'static str>,
}

impl Side for Draft<'_> {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        match (self.values.get(control.id), control.kind) {
            _ if !self.works || !self.side.has(self.window, control) => Is::NotDone,
            (value, _) if self.side.is_off(self.window, control) => Is::Idle(value.cloned()),
            (None, Kind::List(_)) if self.side.takes(control) => Is::Now(Value::On(false)),
            (Some(value), _) => Is::Now(value.clone()),
            _ if self.side.is_mixed(self.window, control) => Is::Mixed,
            (_, Kind::Button)
                if control.ends || control.id == RESET || self.side.takes(control) =>
            {
                Is::Now(Value::On(false))
            }
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Value, _: Step) {
        self.values.insert(control.id, value);
        self.side.changed(cx, self.window, control, self.values);
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        match control.ends {
            true => self.ended = Some(control.id),
            false if control.id == RESET => {
                *self.values = first_values(self.window);
                self.side.opens(cx, self.window, self.values);
            }
            false => self.side.press(cx, control, self.values),
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        // (Its picture can be there before any of it works.)
        if !self.works {
            ui.disable();
        }
        self.side.own(ui, cx, part, self.values)
    }

    fn rows(&self, cx: &PanelContext<'_>, part: &Part) -> usize {
        self.side.rows(cx, part, self.values)
    }

    fn row(&self, cx: &PanelContext<'_>, part: &Part, i: usize) -> Row {
        self.side.row(cx, part, i, self.values)
    }

    fn listed(&mut self, cx: &mut PanelContext<'_>, part: &Part, did: Listed) {
        self.side.listed(cx, part, did, self.values);
    }

    fn choices(&self, cx: &PanelContext<'_>, part: &Part) -> Option<Vec<(String, String)>> {
        self.side.choices(cx, part)
    }

    fn has_choice(&self, part: &Part, choice: &str) -> bool {
        self.side.has_choice(self.window, part, choice)
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        self.side.unit(cx, name)
    }
}

/// As the table has them.
fn first_values(window: &'static Window) -> Values {
    let mut values = Values::new();
    window.each(&mut |part| {
        if let Some(value) = &part.is
            && part.kind != Kind::Option
        {
            values.insert(part.id, value.clone());
        }
    });
    values
}

impl DialogHost for TableDialogs {
    fn is_open(&self, _: &Resources) -> bool {
        self.state.lock().open.is_some()
    }

    fn ui(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) {
        let mut state = self.state.lock();
        let Some(mut open) = state.open.take() else {
            return;
        };
        let window = open.window;
        let side = &*self.side;
        let values = open.values.get_or_insert_with(|| {
            let last = state.last.get(window.id).cloned();
            let mut values = last.unwrap_or_else(|| first_values(window));
            side.opens(cx, window, &mut values);
            values
        });
        let works = window.runs.is_some_and(|c| side.knows(c));
        let command = |cx: &PanelContext<'_>, values: &Values, ended: Option<&str>| {
            let command = window.runs.filter(|_| works && !window.done)?;
            let mut all = Map::new();
            all.extend(values.iter().map(|(id, v)| ((*id).to_owned(), v.json())));
            all.extend(ended.map(|id| (id.to_owned(), json!(true))));
            side.runs(cx, window, command, all)
        };
        let does = command(cx, values, None);
        let can = does.is_some();
        let shows = |does: &Invocation| window.preview && side.shows(does);
        let can_show = does.as_ref().is_some_and(shows);
        let mut preview = state.preview;
        let mut ended = None;
        let id = Id::new(("bae-ui-panels.table", window.id));
        let outcome = dialog::window(ctx, id, window.title.get(), |ui| {
            let mut draft = Draft {
                window,
                side,
                values,
                works,
                ended: None,
            };
            super::show(ui, cx, window, &mut draft);
            ended = draft.ended.filter(|_| can);
            ui.add_space(12.0);
            if window.preview {
                ui.add_enabled_ui(can_show, |ui| {
                    widgets::checkbox(ui, &mut preview, tr("Preview"));
                });
                ui.add_space(8.0);
            }
            match window.done {
                true => dialog::done_button(ui),
                false => dialog::buttons(ui, can),
            }
        });
        let outcome = match outcome {
            Some(_) if ended.is_some() => Outcome::Ok,
            Some(Outcome::None) => dialog::keys(ctx, can),
            Some(outcome) => outcome,
            None => Outcome::Cancel,
        };
        state.preview = preview;
        if window.done {
            let mut first = None;
            window.each(&mut |p| first = first.or((p.kind == Kind::Button).then_some(p)));
            match outcome {
                Outcome::Cancel => {
                    side.closed(cx, window, values);
                    let values = open.values.unwrap_or_default();
                    state.last.insert(window.id, values);
                    return;
                }
                Outcome::Ok if works => {
                    if let Some(button) = first {
                        side.press(cx, button, values);
                    }
                }
                _ => {}
            }
            state.open = Some(open);
            return;
        }
        match (outcome, command(cx, values, ended)) {
            (Outcome::Ok, Some(does)) => {
                side.ran(cx, &does);
                cx.invoke_with(&does.id, does.params);
                state
                    .last
                    .insert(window.id, open.values.unwrap_or_default());
                return;
            }
            (Outcome::None, does) => {
                let wanted = does.filter(|does| preview && shows(does));
                if open.shown != wanted {
                    if open.shown.is_some() {
                        cx.invoke(REVERT_PREVIEW);
                    }
                    if let Some(does) = &wanted {
                        let mut params = does.params.clone();
                        params[PREVIEW] = json!(true);
                        cx.invoke_with(&does.id, params);
                    }
                    open.shown = wanted;
                }
            }
            _ => {
                if open.shown.is_some() {
                    cx.invoke(REVERT_PREVIEW);
                }
                return;
            }
        }
        state.open = Some(open);
    }
}
