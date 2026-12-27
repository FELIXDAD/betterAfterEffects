//! All panels, dialogs and menus of Photoshop, as `windows/*.txt` has them: each is there and can
//! be looked at in the pictures, and what nobody has made yet is grey. (What only Adobe's servers can is left out:
//! tools/packs/left_out.txt.)

use std::collections::HashSet;
use std::sync::Arc;

use bae_app::AppBuilder;
use bae_model::CommandRegistry;
use bae_ui::dialog::DialogHost;
use bae_ui::i18n;
use bae_ui::{Invocation, Panel, PanelContext, PanelKind};
use bae_ui_panels::table::{
    DialogSide, Is, Menus, Part, Place, Side, Step, TableDialogs, TablePanel, Unit, Unmade, Value,
    Values, Window,
};
use egui::Ui;
use serde_json::{Map, Value as Json};

use crate::state::SharedPhoto;
use crate::{WORKSPACE, brushes, colors, dialogs, history, layers, properties, tools};

bae_ui_panels::tables!(tables);

pub fn menus() -> Menus {
    Menus {
        tables: tables(),
        id: "ps.menus",
        workspace: WORKSPACE,
        prefix: "photo.",
    }
}

pub fn tool_keys() -> Vec<bae_ui::Binding> {
    let window = tables().get(tools::TOOLS);
    window.map(tools::keys).unwrap_or_default()
}

/// The controls of a window that is still to be made.
pub struct NotYet;

impl Side for NotYet {
    fn is(&self, _: &PanelContext<'_>, _: &Part) -> Is {
        Is::NotDone
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Value, _: Step) {}

    fn unit(&self, _: &PanelContext<'_>, name: &str) -> Unit {
        unit(name)
    }
}

/// Lengths are pixels, as long as a document has no other unit.
pub fn unit(name: &str) -> Unit {
    match name {
        "length" => Unit::of("px"),
        other => Unit::of(other),
    }
}

struct Dialogs {
    commands: HashSet<String>,
}

impl DialogSide for Dialogs {
    fn knows(&self, command: &str) -> bool {
        dialogs::COMMANDS.contains(&command) || self.commands.contains(command)
    }

    fn has(&self, window: &Window, control: &Part) -> bool {
        !dialogs::is_missing(window.id, control.id)
    }

    fn has_choice(&self, window: &Window, control: &Part, choice: &str) -> bool {
        !dialogs::is_choice_missing(window.id, control.id, choice)
    }

    fn opens(&self, cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
        dialogs::opens(cx, window, values);
    }

    fn changed(&self, cx: &PanelContext<'_>, window: &Window, control: &Part, values: &mut Values) {
        dialogs::changed(cx, window, control, values);
    }

    fn own(
        &self,
        ui: &mut Ui,
        _: &mut PanelContext<'_>,
        control: &Part,
        values: &mut Values,
    ) -> bool {
        dialogs::own(ui, control, values)
    }

    fn runs(
        &self,
        cx: &PanelContext<'_>,
        window: &Window,
        command: &str,
        values: Map<String, Json>,
    ) -> Option<Invocation> {
        match dialogs::COMMANDS.contains(&command) {
            true => dialogs::runs(cx, window.id, &values),
            false => Some(Invocation::with_params(command, Json::Object(values))),
        }
    }

    fn ran(&self, cx: &mut PanelContext<'_>, does: &Invocation) {
        if does.id == "photo.create_layer" {
            let state = crate::state::of(cx.resources);
            state.lock().select_new_after(cx.stage);
        }
    }

    fn unit(&self, _: &PanelContext<'_>, name: &str) -> Unit {
        unit(name)
    }
}

/// The panels that do something. The others are grey in the menus, and so is what opens them.
const PANELS: [&str; 7] = [
    tools::TOOLS,
    layers::LAYERS,
    properties::PROPERTIES,
    history::HISTORY,
    colors::COLOR,
    brushes::SETTINGS,
    brushes::PICKER,
];

/// Whether `window` does anything; `knows`: the commands of dialogs.
fn is_made(window: &Window, knows: &dyn Fn(&str) -> bool) -> bool {
    match window.place {
        Place::Panel => PANELS.contains(&window.id) || is_part_of_another(window),
        Place::Dialog => {
            let picker = [colors::FOREGROUND, colors::BACKGROUND].contains(&window.id);
            picker || window.runs.is_some_and(knows)
        }
        _ => true,
    }
}

/// No panel of its own: what Properties shows for one kind of layer, and what opens from the
/// option bar.
fn is_part_of_another(window: &Window) -> bool {
    window.id.starts_with("ps.properties_") || window.id == brushes::PICKER
}

/// The dialogs that are made, which open with an action of their own name.
struct Opens {
    dialogs: Arc<TableDialogs>,
    state: SharedPhoto,
    made: Vec<&'static str>,
}

impl bae_ui::ActionHandler for Opens {
    fn actions(&self) -> Vec<String> {
        self.made.iter().map(|id| (*id).to_owned()).collect()
    }

    fn workspace(&self) -> Option<&str> {
        Some(WORKSPACE)
    }

    fn handle(&self, action: &Invocation, _: &mut PanelContext<'_>) -> bool {
        colors::open(&self.state, &action.id) || self.dialogs.open(&action.id)
    }
}

pub fn register(app: &mut AppBuilder) {
    let mut commands = CommandRegistry::new();
    let known = bae_photo::register_commands(&mut commands, &bae_blocks::OpenBlocks::default());
    debug_assert!(known.is_ok(), "their names are different");
    let commands: HashSet<String> = commands.infos().map(|i| i.id.clone()).collect();
    let knows = |command: &str| dialogs::COMMANDS.contains(&command) || commands.contains(command);
    let all = tables().all().iter();
    let (made, unmade): (Vec<&Window>, Vec<&Window>) = all.partition(|w| is_made(w, &knows));
    Unmade::add(app, unmade.iter().map(|w| w.id));
    let state = app.resource::<SharedPhoto>().cloned().unwrap_or_default();
    let made = made.iter().filter(|w| w.place == Place::Dialog);
    let made = made.map(|w| w.id).collect();
    let dialogs = Arc::new(TableDialogs::new(tables(), Dialogs { commands }));
    let picker = Arc::new(colors::Picker(state.clone()));
    let opens = Arc::new(Opens {
        dialogs: dialogs.clone(),
        state,
        made,
    });
    let registered = app
        .register_arc::<dyn DialogHost>(WORKSPACE, dialogs)
        .and_then(|()| app.register_arc::<dyn DialogHost>("photo.picker", picker))
        .and_then(|()| app.register_arc::<dyn bae_ui::ActionHandler>("photo.windows", opens));
    debug_assert!(registered.is_ok(), "{registered:?}");
    for window in tables().all() {
        if window.place != Place::Panel || is_part_of_another(window) {
            continue;
        }
        if !i18n::has_translation(window.title.en) {
            i18n::register(&[(window.title.en, window.title.zh)]);
        }
        let kind = PanelKind::new(window.title.en, move |spawn| match window.id {
            tools::TOOLS => {
                Box::new(TablePanel::new(window, tools::Tools::new(spawn))) as Box<dyn Panel>
            }
            layers::LAYERS => Box::new(TablePanel::new(window, layers::Layers::new(spawn))),
            properties::PROPERTIES => Box::new(properties::Properties::new(spawn)),
            history::HISTORY => Box::new(TablePanel::new(window, history::History::new(spawn))),
            colors::COLOR => Box::new(TablePanel::new(window, colors::ColorPanel::new(spawn))),
            brushes::SETTINGS => {
                let state = crate::state::of(spawn.resources);
                Box::new(TablePanel::new(window, brushes::Settings(state)))
            }
            _ => Box::new(TablePanel::new(window, NotYet)),
        });
        // (The menus say where it is in the Window menu.)
        let mut kind = kind.edits_project().hidden_from_window_menu();
        kind.is_placeholder = !PANELS.contains(&window.id);
        if let Err(error) = app.register(window.id, kind) {
            debug_assert!(false, "{}: {error}", window.id);
        }
    }
    menus().register(app, &|_, item| item);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_right() {
        assert_eq!(menus().check(), Vec::<String>::new());
        let all = tables().all();
        let mut opened: HashSet<&str> = HashSet::new();
        for window in all {
            window.each(&mut |p| {
                let opens = p.runs.opens;
                opened.extend(opens.map(|o| o.strip_prefix("panel:").unwrap_or(o)));
            });
        }
        // Every panel can be opened from somewhere, and whatever is to be opened is there.
        for window in all.iter().filter(|w| w.place == Place::Panel) {
            let shown = window.id == tools::TOOLS || is_part_of_another(window);
            assert!(shown || opened.contains(window.id), "{}", window.id);
        }
        let missing: Vec<&&str> = (opened.iter())
            .filter(|id| id.starts_with("ps.") && tables().get(id).is_none())
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    /// `BAE_PICTURES=<folder>` makes pictures of all windows in it, or of those that
    /// `BAE_PICTURES_OF=ps.layers,ps.levels` names.
    #[test]
    fn pictures() {
        use bae_ui_panels::table::pictures;
        let Some(folder) = pictures::wanted() else {
            return;
        };
        let of = std::env::var("BAE_PICTURES_OF").unwrap_or_default();
        let ids: Vec<&str> = of.split(',').filter(|id| !id.is_empty()).collect();
        let sides = || {
            let commands = HashSet::new();
            let dialogs = TableDialogs::new(tables(), Dialogs { commands });
            (dialogs, Box::new(NotYet) as Box<dyn Side>)
        };
        let made = pictures::sheets(tables(), &sides, &ids, &folder);
        assert!(!made.expect("pictures").is_empty());
    }

    /// In both languages, in wide and in narrow panels: none is empty, no control is there twice.
    #[test]
    fn every_window_can_be_drawn() {
        let wrong = bae_ui_panels::table::once::wrong(tables(), &mut NotYet);
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
