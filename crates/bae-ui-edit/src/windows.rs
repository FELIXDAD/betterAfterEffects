//! What is written down in tables (`windows/*.txt`, docs/spec/table-windows.md): the menu bar, the
//! menus a right click opens, the dialogs and the panels that have no code of their own. All of
//! them are there and can be looked at; what nobody has made yet is grey. What a line does is the
//! habits' ([`Habits::lines`]).

use std::collections::HashSet;
use std::sync::Arc;

use bae_app::AppBuilder;
use bae_ui::dialog::DialogHost;
use bae_ui::menu::MenuItemSpec;
use bae_ui::{Invocation, Panel, PanelContext, PanelKind, i18n};
use bae_ui_panels::table::{
    self, Is, Menus, Part, Place, Row, Side, Step, TableDialogs, TablePanel, Value,
};
use egui::Ui;
use serde_json::Value as Json;

use crate::WORKSPACE;
use crate::captions;
use crate::dialogs::Dialogs;
use crate::effects;
use crate::export::{self, Exports};
use crate::habits::{Habits, params};
use crate::media;
use crate::mixer;
use crate::session::SharedEdit;
use crate::still;

// Covers in part: `pr:panel/audio-clip-effect-editor`, `pr:panel/audio-track-effect-editor`, `pr:panel/search`: only to be seen
// Covers in part: `pr:panel/metadata`, `pr:panel/lumetri-scopes`: only to be seen
// Covers in part: `pr:panel/events`, `pr:panel/graphics-templates`: only to be seen
// Covers in part: `pr:panel/essential-sound`, `pr:panel/media-browser`: only to be seen
// Covers in part: `pr:panel/progress`: only to be seen
// Covers in part: `pr:panel/audio-track-mixer`, `pr:PR-AUD-007`: no inputs and outputs, no effects and sends, no automation
// Covers in part: `pr:panel/audio-clip-mixer`, `pr:PR-AUD-006`: no keyframes written while it plays
bae_ui_panels::tables!(tables);

/// The window of that name.
pub(crate) fn table(id: &str) -> &'static table::Window {
    tables().get(id).expect("there is one")
}

/// Before the names of the menus a right click opens.
const CONTEXT: &str = "context.";

pub(crate) fn menu_bar() -> Menus {
    Menus {
        tables: tables(),
        id: "pr.menus",
        workspace: WORKSPACE,
        prefix: "pr.",
    }
}

/// The menu bar's shortcuts: those of what the habits do are the habits'.
pub(crate) fn bindings(habits: &Habits) -> Vec<bae_ui::Binding> {
    let menus = menu_bar();
    let known = |id: &str| {
        let id = id.strip_prefix(menus.prefix).unwrap_or(id);
        habits.line(id).is_some()
    };
    let mut all = menus.bindings();
    all.retain(|b| !known(&b.action));
    all
}

/// How a line of a menu is now.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct State {
    pub off: bool,
    /// It is a switch, and stands so.
    pub on: bool,
}

/// The lines of a menu, and which one was chosen.
struct Lines<'a> {
    habits: &'static Habits,
    state: &'a dyn Fn(&str, &Json) -> State,
    own: &'a dyn Fn(&str) -> Option<State>,
    chosen: Option<Chosen>,
}

/// What was chosen in a menu: the line, and what the habits or a dialog do for it.
pub(crate) struct Chosen {
    pub line: &'static str,
    pub does: Option<Invocation>,
}

/// What a line does of itself, or the menu bar's line of the same name: a dialog it opens, an
/// action all programs have.
fn does(line: &Part) -> Option<Invocation> {
    // (The controls of a window are found with `Window::part`; it leaves out what is in menus.)
    let mut other = None;
    if let Some(menus) = tables().get(menu_bar().id) {
        menus.each(&mut |l| {
            if l.kind == table::Kind::Item && l.id == line.id {
                other = other.or(Some(l.runs));
            }
        });
    }
    [Some(line.runs), other]
        .into_iter()
        .flatten()
        .find_map(|runs| {
            let window = runs.opens.and_then(|id| tables().get(id));
            let dialog = window.filter(|w| w.place == Place::Dialog).map(|w| w.id);
            dialog.or(runs.action).map(Invocation::new)
        })
}

impl Side for Lines<'_> {
    fn is(&self, _: &PanelContext<'_>, line: &Part) -> Is {
        let now = match ((self.own)(line.id), self.habits.line(line.id)) {
            (Some(now), _) => now,
            (_, Some((id, json))) => (self.state)(id, &params(json)),
            _ if does(line).is_some() => State::default(),
            _ => return Is::NotDone,
        };
        match now.off {
            true => Is::Idle(None),
            false => Is::Now(Value::On(now.on)),
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, line: &Part, _: Value, _: Step) {
        let doing = self.habits.line(line.id);
        let doing = doing.map(|(id, json)| Invocation::with_params(id, params(json)));
        self.chosen = Some(Chosen {
            line: line.id,
            does: doing.or_else(|| does(line)),
        });
    }
}

/// Draws the menu `name`; what was chosen in it.
pub(crate) fn menu(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    (habits, name): (&'static Habits, &str),
    state: &dyn Fn(&str, &Json) -> State,
) -> Option<Invocation> {
    menu_with(ui, cx, (habits, name), state, &|_| None)?.does
}

/// As [`menu`], where `own` says how the lines are that the panel itself does.
pub(crate) fn menu_with(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    (habits, name): (&'static Habits, &str),
    state: &dyn Fn(&str, &Json) -> State,
    own: &dyn Fn(&str) -> Option<State>,
) -> Option<Chosen> {
    let window = tables().get(&format!("{CONTEXT}{name}"))?;
    let mut lines = Lines {
        habits,
        state,
        own,
        chosen: None,
    };
    let most = ui.ctx().content_rect().height() - 24.0;
    // (All of it, however little room there is below the pointer: the menu goes up as far as it
    // must. Only what is higher than the window scrolls.)
    egui::ScrollArea::vertical()
        .max_height(most)
        .min_scrolled_height(most)
        .show(ui, |ui| table::menu(ui, cx, window, &mut lines));
    lines.chosen
}

/// The controls of what is still to be made, and what it looks like.
struct NotYet(&'static Habits);

impl Side for NotYet {
    fn is(&self, _: &PanelContext<'_>, _: &Part) -> Is {
        Is::NotDone
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Value, _: Step) {}

    fn own(&mut self, ui: &mut Ui, _: &mut PanelContext<'_>, part: &Part) -> bool {
        still::own(ui, self.0, part)
    }

    fn rows(&self, _: &PanelContext<'_>, part: &Part) -> usize {
        still::rows(part).len()
    }

    fn row(&self, _: &PanelContext<'_>, part: &Part, i: usize) -> Row {
        still::rows(part).swap_remove(i)
    }
}

/// The dialogs, which open with an action of their own name.
struct Opens(Arc<TableDialogs>);

impl bae_ui::ActionHandler for Opens {
    fn actions(&self) -> Vec<String> {
        let all = tables().all().iter();
        all.filter(|w| w.place == Place::Dialog)
            .map(|w| w.id.to_owned())
            .collect()
    }

    fn workspace(&self) -> Option<&str> {
        Some(WORKSPACE)
    }

    fn handle(&self, action: &Invocation, _: &mut PanelContext<'_>) -> bool {
        self.0.open(&action.id)
    }
}

/// `own`: panels that have code.
pub(crate) fn register(
    app: &mut AppBuilder,
    habits: &'static Habits,
    own: &HashSet<&str>,
    program: &SharedEdit,
    exports: &Exports,
) {
    let side = Dialogs::new(program.clone());
    let dialogs = Arc::new(TableDialogs::new(tables(), side));
    let registered = app
        .register_arc::<dyn DialogHost>(WORKSPACE, dialogs.clone())
        .and_then(|()| {
            app.register_arc::<dyn bae_ui::ActionHandler>("edit.windows", Arc::new(Opens(dialogs)))
        });
    debug_assert!(registered.is_ok(), "{registered:?}");
    for window in tables().all() {
        let made = own.contains(window.id) || window.id.starts_with(CONTEXT);
        if window.place != Place::Panel || made {
            continue;
        }
        if !i18n::has_translation(window.title.en) {
            i18n::register(&[(window.title.en, window.title.zh)]);
        }
        let (session, exports) = (program.clone(), exports.clone());
        let kind = PanelKind::new(window.title.en, move |_| {
            let mixer = |kind| mixer::Mixer::new(session.clone(), kind);
            match window.id {
                "pr.track_mixer" => {
                    Box::new(TablePanel::new(window, mixer(mixer::Kind::Tracks))) as Box<dyn Panel>
                }
                "pr.clip_mixer" => Box::new(TablePanel::new(window, mixer(mixer::Kind::Clips))),
                media::FACTS => {
                    Box::new(TablePanel::new(window, media::Facts::new(session.clone())))
                }
                // Covers in part: `pr:panel/progress`, `pr:menu/window.progress`, `pr:PR-EXP-011`: films of the queue only, one at a time
                export::PROGRESS => {
                    Box::new(TablePanel::new(window, export::Progress::new(&exports)))
                }
                export::PAGE => Box::new(TablePanel::new(
                    window,
                    export::Page::new(exports.clone(), window),
                )),
                _ => Box::new(TablePanel::new(window, NotYet(habits))),
            }
        });
        // (The menu bar says where it is in the Window menu.)
        let kind = kind
            .hidden_from_window_menu()
            .beside(habits.near(window.id));
        if let Err(error) = app.register(window.id, kind) {
            debug_assert!(false, "{}: {error}", window.id);
        }
    }
    let prefix = menu_bar().prefix;
    menu_bar().register(app, &|id, mut item: MenuItemSpec| {
        let id = id.strip_prefix(prefix).unwrap_or(id);
        if let Some((action, json)) = habits.line(id) {
            let how = params(json);
            let of = (action == "edit.transition").then(|| how.get("of")?.as_str());
            (item.action, item.params) = (action.to_owned(), how.clone());
            if program.lock().is_on(action, &how).is_some() {
                let (session, how) = (program.clone(), how.clone());
                item = item.checked_when(move |cx| {
                    let program = session.lock();
                    // (Each monitor has its own of what begins so.)
                    let own = action.starts_with("monitor.") && cx.focused == Some("edit_source");
                    let source = program.source.as_ref().filter(|_| own);
                    let on = match source {
                        Some(source) => source.lock().is_on(action, &how),
                        None => program.is_on(action, &how),
                    };
                    on == Some(true)
                });
            } else if let Some(what @ ("show_all" | "hide_all" | "show_active")) =
                how.get("what").and_then(|w| w.as_str())
            {
                let (session, what) = (program.clone(), what.to_owned());
                item = item.checked_when(move |_| {
                    let session = session.lock();
                    let shown = session.timeline().and_then(|t| captions::shown(t));
                    shown == Some(what.as_str())
                });
            } else if let Some(of) = of.flatten() {
                let (session, sound) = (program.clone(), of == "audio");
                item = item
                    .and_when(move |_| !effects::meant(&session.lock(), sound, true).is_empty());
            }
        }
        item
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::habits::PREMIERE;

    #[test]
    fn the_tables_are_right() {
        assert_eq!(menu_bar().check(), Vec::<String>::new());
        // What the habits do is somewhere, and does something that is known.
        let mut lines = HashSet::new();
        for window in tables().all() {
            window.each(&mut |part| _ = lines.insert(part.id));
        }
        let known: HashSet<_> = PREMIERE.actions.iter().map(|(id, _)| *id).collect();
        for (line, (id, json)) in PREMIERE.lines {
            assert!(lines.contains(line), "{line}");
            assert!(
                known.contains(id)
                    || ["timeline.", "monitor."]
                        .iter()
                        .any(|of| id.starts_with(of)),
                "{id}"
            );
            params(json);
        }
    }

    /// Every key the menus show does what its line does.
    #[test]
    fn the_keys_of_the_menus_are_there() {
        let (menus, keys) = (menu_bar(), PREMIERE.keymap());
        let mut wrong = Vec::new();
        for shown in menus.bindings() {
            let id = shown.action.strip_prefix(menus.prefix);
            let id = id.unwrap_or(&shown.action);
            let Some((action, json)) = PREMIERE.line(id) else {
                continue;
            };
            let mut own = keys.bindings.iter().filter(|k| k.chord == shown.chord);
            let does = own.any(|k| k.action == action && k.params == params(json));
            if !does {
                wrong.push(format!("{id}: {:?}", shown.chord));
            }
        }
        assert_eq!(wrong, Vec::<String>::new());
    }

    /// Every menu a right click opens has its lines. (For a morning all of them were empty.)
    #[test]
    fn the_menus_have_their_lines() {
        let ctx = bae_ui::testing::ctx_with_fonts();
        let id = bae_ui::PanelId::from("edit_timeline");
        let stage = bae_model::Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let resources = bae_app::Resources::default();
        let all = tables().all().iter();
        let own = all.filter_map(|w| Some((w, w.id.strip_prefix(CONTEXT)?)));
        let (mut menus, mut known) = (0, 0);
        for (window, name) in own {
            menus += 1;
            let drawn = bae_ui::testing::drawn_menu_lines(&ctx, |ui| {
                let mut requests = bae_ui::panel::PanelRequests::default();
                let mut cx =
                    PanelContext::new(&id, "Timeline", &stage, &author, &resources, &mut requests);
                let of = (&PREMIERE, name);
                assert!(menu(ui, &mut cx, of, &|_, _| State::default()).is_none());
            });
            let drawn: Vec<_> = drawn.into_iter().map(|line| line.label).collect();
            let lines = window.parts.iter().flat_map(|p| &p.parts);
            let lines = lines.filter(|p| matches!(p.kind, table::Kind::Item | table::Kind::Menu));
            let lines: Vec<_> = lines.map(|p| p.name.get().to_owned()).collect();
            assert!(!lines.is_empty(), "{name}");
            // (What opens a window from the menu bar opens it from here.)
            window.each(&mut |line| {
                let opens = |l: &Part| {
                    let window = l.runs.opens.and_then(|id| tables().get(id));
                    window.is_some_and(|w| w.place == Place::Dialog)
                };
                let mut there = false;
                let menus = tables().get(menu_bar().id).unwrap();
                menus.each(&mut |l| there |= l.id == line.id && opens(l));
                assert!(!there || does(line).is_some(), "{name}: {}", line.id);
                known += usize::from(there);
            });
            // (A menu in it has an arrow behind its name.)
            let same = |(drawn, line): (&String, &String)| drawn.starts_with(line.as_str());
            assert_eq!(drawn.len(), lines.len(), "{name}: {drawn:?}");
            assert!(drawn.iter().zip(&lines).all(same), "{name}: {drawn:?}");
        }
        assert!(menus >= 20, "{menus}");
        assert!(known >= 10, "{known}");
    }

    /// Pictures of all of them, where somebody wants them (docs/spec/table-windows.md).
    #[test]
    fn pictures_of_the_windows() {
        let Some(folder) = table::pictures::wanted() else {
            return;
        };
        i18n::register(PREMIERE.zh);
        i18n::register(crate::zh::ZH);
        let sides = || {
            let (program, _) = SharedEdit::both();
            let dialogs = TableDialogs::new(tables(), Dialogs::new(program));
            (dialogs, Box::new(NotYet(&PREMIERE)) as Box<dyn Side>)
        };
        let made = table::pictures::sheets(tables(), &sides, &[], &folder);
        println!("{:#?}", made.unwrap());
    }

    #[test]
    fn every_window_can_be_drawn() {
        let wrong = table::once::wrong(tables(), &mut NotYet(&PREMIERE));
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
