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
    self, Is, Menus, Part, Place, Side, Step, TableDialogs, TablePanel, Value,
};
use egui::Ui;
use serde_json::Value as Json;

use crate::WORKSPACE;
use crate::dialogs::Dialogs;
use crate::habits::{Habits, params};
use crate::mixer;
use crate::session::SharedEdit;

// Covers in part: `pr:panel/audio-clip-effect-editor`, `pr:panel/audio-track-effect-editor`, `pr:panel/search`: only to be seen
// Covers in part: `pr:panel/properties`, `pr:panel/metadata`, `pr:panel/lumetri-scopes`: only to be seen
// Covers in part: `pr:panel/lumetri-color`, `pr:panel/events`, `pr:panel/graphics-templates`: only to be seen
// Covers in part: `pr:panel/essential-sound`, `pr:panel/media-browser`, `pr:panel/text`: only to be seen
// Covers in part: `pr:panel/progress`: only to be seen
// Covers in part: `pr:panel/audio-track-mixer`: no inputs and outputs, no effects and sends, no automation, no meters
// Covers in part: `pr:panel/audio-clip-mixer`: no keyframes written while it plays, no meters
bae_ui_panels::tables!(tables);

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
    chosen: Option<Invocation>,
}

/// The dialog a line opens: what the menu bar's line of the same name does.
fn opens(line: &str) -> Option<&'static str> {
    let menus = tables().get(menu_bar().id)?;
    let window = menus.part(line)?.runs.opens?;
    let is = |w: &table::Window| w.place == Place::Dialog;
    tables().get(window).filter(|w| is(w)).map(|w| w.id)
}

impl Side for Lines<'_> {
    fn is(&self, _: &PanelContext<'_>, line: &Part) -> Is {
        let Some((id, json)) = self.habits.line(line.id) else {
            return match opens(line.id) {
                Some(_) => Is::Now(Value::On(false)),
                None => Is::NotDone,
            };
        };
        let now = (self.state)(id, &params(json));
        match now.off {
            true => Is::Idle(None),
            false => Is::Now(Value::On(now.on)),
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, line: &Part, _: Value, _: Step) {
        let doing = self.habits.line(line.id);
        let doing = doing.map(|(id, json)| Invocation::with_params(id, params(json)));
        self.chosen = doing.or_else(|| opens(line.id).map(Invocation::new));
    }
}

/// Draws the menu `name`; what was chosen in it.
pub(crate) fn menu(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    (habits, name): (&'static Habits, &str),
    state: &dyn Fn(&str, &Json) -> State,
) -> Option<Invocation> {
    let window = tables().get(&format!("{CONTEXT}{name}"))?;
    let mut lines = Lines {
        habits,
        state,
        chosen: None,
    };
    let most = ui.ctx().content_rect().height() - 24.0;
    egui::ScrollArea::vertical()
        .max_height(most)
        .show(ui, |ui| table::menu(ui, cx, window, &mut lines));
    lines.chosen
}

/// The controls of what is still to be made.
struct NotYet;

impl Side for NotYet {
    fn is(&self, _: &PanelContext<'_>, _: &Part) -> Is {
        Is::NotDone
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Value, _: Step) {}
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
        let session = program.clone();
        let kind = PanelKind::new(window.title.en, move |_| {
            let mixer = |kind| mixer::Mixer::new(session.clone(), kind);
            match window.id {
                "pr.track_mixer" => {
                    Box::new(TablePanel::new(window, mixer(mixer::Kind::Tracks))) as Box<dyn Panel>
                }
                "pr.clip_mixer" => Box::new(TablePanel::new(window, mixer(mixer::Kind::Clips))),
                _ => Box::new(TablePanel::new(window, NotYet)),
            }
        });
        // (The menu bar says where it is in the Window menu.)
        if let Err(error) = app.register(window.id, kind.hidden_from_window_menu()) {
            debug_assert!(false, "{}: {error}", window.id);
        }
    }
    let prefix = menu_bar().prefix;
    menu_bar().register(app, &|id, mut item: MenuItemSpec| {
        let id = id.strip_prefix(prefix).unwrap_or(id);
        if let Some((action, json)) = habits.line(id) {
            (item.action, item.params) = (action.to_owned(), params(json));
        }
        item
    });
}

#[cfg(test)]
mod tests {
    use bae_ui::i18n::{Lang, set_lang};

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
            assert!(known.contains(id) || id.starts_with("timeline."), "{id}");
            params(json);
        }
    }

    /// In both languages, in a wide and in a narrow panel: nothing goes wrong, and nothing is
    /// empty.
    #[test]
    fn every_window_can_be_drawn() {
        let ctx = bae_ui::testing::ctx_with_fonts();
        let stage = bae_model::Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let resources = bae_app::Resources::new();
        let id = bae_ui::PanelId::new("test");
        let all = tables().all().iter();
        let all = all.filter(|w| w.place != Place::Menus && !w.id.starts_with(CONTEXT));
        for (lang, window) in [Lang::En, Lang::Zh]
            .into_iter()
            .flat_map(|l| all.clone().map(move |w| (l, w)))
        {
            set_lang(lang);
            for wide in [320.0, 160.0] {
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(wide, 900.0));
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let mut requests = bae_ui::PanelRequests::default();
                let mut size = egui::Vec2::ZERO;
                let mut out = ctx.run_ui(raw, |ui| {
                    let requests = &mut requests;
                    let mut cx =
                        PanelContext::new(&id, "Test", &stage, &author, &resources, requests);
                    table::show(ui, &mut cx, window, &mut NotYet);
                    size = ui.min_size();
                });
                out.textures_delta.clear();
                assert!(size.y > 10.0, "{lang:?} {}: {size:?}", window.id);
            }
        }
        set_lang(Lang::En);
    }
}
