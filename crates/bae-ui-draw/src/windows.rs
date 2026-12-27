//! All panels, dialogs and menus of Illustrator, as `windows/*.txt` has them: each is there and
//! can be looked at, and what nobody has made yet is grey. (`GenAI…` and what else only Adobe's
//! servers can is left out: tools/packs/left_out.txt.)

use std::collections::HashSet;
use std::sync::Arc;

use bae_app::AppBuilder;
use bae_model::CommandRegistry;
use bae_ui::dialog::DialogHost;
use bae_ui::i18n;
use bae_ui::{Invocation, Panel, PanelContext, PanelKind};
use bae_ui_panels::table::{
    DialogSide, Is, Menus, Part, Place, Side, Step, TableDialogs, TablePanel, Unit, Value, Values,
    Window,
};
use serde_json::{Map, Value as Json, json};

use crate::selected::SelectedPanel;
use crate::{WORKSPACE, appearance, documents, state, tools};

bae_ui_panels::tables!(tables);

/// The panels with code of their own.
const OWN: &[&str] = &[crate::LAYERS, DOCUMENT];
/// The panels about what is selected.
const SELECTED: &[&str] = &[
    crate::PROPERTIES,
    "ai.transform",
    "ai.align",
    "ai.pathfinder",
    "ai.stroke",
    "ai.transparency",
];
/// What the Properties panel is while nothing is selected: no panel of its own.
const DOCUMENT: &str = "ai.properties.document";

pub fn menus() -> Menus {
    Menus {
        tables: tables(),
        id: "ai.menus",
        workspace: WORKSPACE,
        prefix: "draw.",
    }
}

pub fn tool_keys() -> Vec<bae_ui::Binding> {
    let window = tables().get(tools::TOOLS);
    window.map(tools::keys).unwrap_or_default()
}

/// The controls of a panel that is still to be made.
struct NotYet;

impl Side for NotYet {
    fn is(&self, _: &PanelContext<'_>, _: &Part) -> Is {
        Is::NotDone
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Value, _: Step) {}

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        unit(cx, name)
    }
}

/// Lengths are shown in what the drawing counts in.
pub fn unit(cx: &PanelContext<'_>, name: &str) -> Unit {
    if name != "length" {
        return Unit::of(name);
    }
    let drawing = state::of(cx.resources).lock().drawing(cx.stage);
    let units = drawing.map(|d| bae_draw::query::units(cx.stage, &d));
    let units = units.unwrap_or_default();
    let known = [" mm", " cm", " m", " in", " ft", " yd", " pc", " px"];
    let sign = known.into_iter().find(|s| s[1..] == units);
    Unit {
        times: 1.0 / bae_ui_panels::view::rulers::points_in(&units),
        sign: sign.unwrap_or(" pt"),
    }
}

struct Dialogs {
    commands: HashSet<String>,
}

/// The dialogs of the Transform menu, which are one command.
// Covers in part: `ai:menu/transformmove`, `ai:menu/transformrotate`, `ai:menu/transformreflect`: not compared with Illustrator in a window yet
// Covers in part: `ai:menu/transformscale`, `ai:menu/transformshear`, `ai:menu/Transform3`: corners are not scaled, no random, no reference point, not compared with Illustrator yet
fn transform(window: &str, v: &Map<String, Json>) -> Option<Json> {
    let number = |id: &str| v.get(id).and_then(Json::as_f64).unwrap_or(0.0);
    let on = |id: &str| v.get(id) == Some(&Json::Bool(true));
    let is = |id: &str| v.get(id).and_then(Json::as_str).unwrap_or_default();
    // (Angles go the other way round there.)
    let mut out = match window {
        "ai.move" => json!({"move": [number("x"), number("y")]}),
        "ai.rotate" => json!({"rotate": -number("angle")}),
        "ai.reflect" => {
            let angle = match is("axis") {
                "horizontal" => 0.0,
                "vertical" => 90.0,
                _ => number("angle"),
            };
            json!({"scale": [100.0, -100.0], "scale_axis": -angle})
        }
        "ai.scale" => {
            let scale = match is("how") {
                "uniform" => ["uniform"; 2],
                _ => ["horizontal", "vertical"],
            };
            json!({"scale": scale.map(number), "strokes": on("scale_strokes")})
        }
        "ai.shear" => {
            let axis = match is("axis") {
                "horizontal" => 0.0,
                "vertical" => 90.0,
                _ => number("axis_angle"),
            };
            json!({"shear": number("angle"), "shear_axis": -axis})
        }
        "ai.transform_each" => {
            let mirror = |id: &str| if on(id) { -1.0 } else { 1.0 };
            json!({
                "each": true,
                "scale": [number("scale_x") * mirror("reflect_x"), number("scale_y") * mirror("reflect_y")],
                "move": [number("move_x"), number("move_y")],
                "rotate": -number("angle"),
                "strokes": on("scale_strokes"),
            })
        }
        _ => return None,
    };
    out["patterns"] = on("patterns").into();
    out["copy"] = on("copy").into();
    Some(out)
}

const TRANSFORMS: &[&str] = &[
    "art.move",
    "art.rotate",
    "art.reflect",
    "art.scale",
    "art.shear",
    "art.transform_each",
];

impl DialogSide for Dialogs {
    fn knows(&self, command: &str) -> bool {
        let known = TRANSFORMS.iter().chain(documents::COMMANDS);
        known.into_iter().any(|c| *c == command) || self.commands.contains(command)
    }

    fn has(&self, window: &Window, control: &Part) -> bool {
        !documents::is_missing(window.id, control.id)
    }

    fn opens(&self, cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
        documents::opens(cx, window, values);
    }

    fn changed(&self, _: &PanelContext<'_>, _: &Window, control: &Part, values: &mut Values) {
        documents::changed(control, values);
    }

    fn runs(
        &self,
        cx: &PanelContext<'_>,
        window: &Window,
        command: &str,
        values: Map<String, Json>,
    ) -> Option<Invocation> {
        if documents::COMMANDS.contains(&command) {
            return documents::runs(cx, window.id, &values);
        }
        if command == "art.create" {
            let shape = crate::canvas::shapes::asked(cx, window.id, &values)?;
            return Some(Invocation::with_params(command, shape));
        }
        let state = state::of(cx.resources);
        let mut state = state.lock();
        let selection = state.selection(cx.stage);
        let mut does = match transform(window.id, &values) {
            Some(mut params) => {
                if let Some(about) = state.about {
                    params["about"] = json!(about);
                }
                Invocation::with_params("art.transform", params)
            }
            None => Invocation::with_params(command, Json::Object(values)),
        };
        if does.id.starts_with("art.") {
            if selection.is_empty() {
                return None;
            }
            does.params["objects"] = json!(selection);
        }
        Some(does)
    }

    fn ran(&self, cx: &mut PanelContext<'_>, does: &Invocation) {
        if does.id == "art.create" {
            let state = state::of(cx.resources);
            crate::canvas::shapes::select_new(cx, &mut state.lock(), &does.params);
        }
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        unit(cx, name)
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

    fn handle(&self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let about = action.params.get("about").cloned();
        let about = about.and_then(|a| serde_json::from_value(a).ok());
        state::of(cx.resources).lock().about = about;
        self.0.open(&action.id)
    }
}

pub fn register(app: &mut AppBuilder) {
    let mut commands = CommandRegistry::new();
    let known = bae_draw::register_commands(&mut commands);
    debug_assert!(known.is_ok(), "their names are different");
    let commands = commands.infos().map(|i| i.id.clone()).collect();
    let dialogs = Arc::new(TableDialogs::new(tables(), Dialogs { commands }));
    let registered = app
        .register_arc::<dyn DialogHost>(WORKSPACE, dialogs.clone())
        .and_then(|()| {
            app.register_arc::<dyn bae_ui::ActionHandler>("draw.windows", Arc::new(Opens(dialogs)))
        });
    debug_assert!(registered.is_ok(), "{registered:?}");
    for window in tables().all() {
        if window.place != Place::Panel || OWN.contains(&window.id) {
            continue;
        }
        if !i18n::has_translation(window.title.en) {
            i18n::register(&[(window.title.en, window.title.zh)]);
        }
        let kind = PanelKind::new(window.title.en, move |spawn| match window.id {
            tools::TOOLS => {
                Box::new(TablePanel::new(window, tools::Tools::new(spawn))) as Box<dyn Panel>
            }
            id if SELECTED.contains(&id) => {
                let without = (id == crate::PROPERTIES).then(|| tables().get(DOCUMENT));
                Box::new(SelectedPanel::new(spawn, window, without.flatten()))
            }
            appearance::APPEARANCE => Box::new(appearance::AppearancePanel::new(spawn, window)),
            _ => Box::new(TablePanel::new(window, NotYet)),
        });
        // (The menus say where it is in the Window menu.)
        let kind = kind.edits_project().hidden_from_window_menu();
        if let Err(error) = app.register(window.id, kind) {
            debug_assert!(false, "{}: {error}", window.id);
        }
    }
    menus().register(app, &|id, item| {
        let needs = crate::objects::ITEMS.iter().any(|i| i.id == id && i.needs);
        match needs {
            true => item.and_when(|cx| crate::objects::has_selection(cx.stage, cx.resources)),
            false => item,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_right() {
        let all = tables().all();
        assert_eq!(menus().check(), Vec::<String>::new());
        let opened: HashSet<&str> = {
            let mut out = HashSet::new();
            for window in all.iter().filter(|w| w.place == Place::Menus) {
                window.each(&mut |p| out.extend(p.runs.opens));
            }
            out
        };
        // Every panel can be opened from the menus.
        let panels = all.iter().filter(|w| w.place == Place::Panel);
        for window in panels.filter(|w| w.id != DOCUMENT) {
            assert!(opened.contains(window.id), "{}", window.id);
        }
    }

    /// In both languages, in a wide and in a narrow panel: nothing goes wrong, and nothing is
    /// empty.
    #[test]
    fn every_window_can_be_drawn() {
        use bae_ui::i18n::{Lang, set_lang};
        let ctx = bae_ui::testing::ctx_with_fonts();
        let stage = bae_model::Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let resources = bae_app::Resources::new();
        let id = bae_ui::PanelId::new("test");
        for lang in [Lang::En, Lang::Zh] {
            set_lang(lang);
            for window in tables().all().iter().filter(|w| w.place != Place::Menus) {
                for wide in [320.0, 160.0] {
                    let screen =
                        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(wide, 900.0));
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
                        bae_ui_panels::table::show(ui, &mut cx, window, &mut NotYet);
                        size = ui.min_size();
                    });
                    out.textures_delta.clear();
                    assert!(size.y > 15.0, "{lang:?} {}: {size:?}", window.id);
                }
            }
        }
        set_lang(Lang::En);
    }

    #[test]
    fn the_transform_dialogs_are_one_command() {
        let v = |v: Json| v.as_object().cloned().unwrap();
        let turned = transform("ai.rotate", &v(json!({"angle": 30, "patterns": true})));
        let is = json!({"rotate": -30.0, "patterns": true, "copy": false});
        assert_eq!(turned, Some(is));
        let how = json!({"how": "non_uniform", "horizontal": 50, "vertical": 200, "copy": true});
        let scaled = transform("ai.scale", &v(how)).unwrap();
        assert_eq!(scaled["scale"], json!([50.0, 200.0]));
        assert_eq!(scaled["copy"], json!(true));
        assert_eq!(transform("ai.average", &Map::new()), None);
    }
}
