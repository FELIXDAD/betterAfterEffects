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
    DialogSide, Is, Listed, Menus, Part, Place, Row, Side, Step, TableDialogs, TablePanel, Unit,
    Value, Values, Window,
};
use serde_json::{Map, Value as Json, json};

use crate::canvas::wand;
use crate::selected::SelectedPanel;
use crate::{
    WORKSPACE, appearance, artboards, colors, documents, gradient, info, state, swatches, tools,
    type_panels,
};

bae_ui_panels::tables!(tables);

/// The panels with code of their own.
const OWN: &[&str] = &[DOCUMENT];
/// The panels about what is selected.
const SELECTED: &[&str] = &[
    crate::PROPERTIES,
    "ai.transform",
    "ai.align",
    "ai.pathfinder",
    "ai.stroke",
    "ai.transparency",
    "ai.attributes",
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

/// What nobody does anything with yet, of dialogs that are not worked on by a module of their own.
// Covers in part: `ai:menu/simplify menu item`: opens the dialog and not the bar on the canvas; which anchors stay is not as in Illustrator, only about how many
// Covers in part: `ai:menu/smooth menu item`: opens a dialog and not the bar on the canvas, not compared with Illustrator yet
// Covers in part: `ai:menu/Expand3`: gradients stay gradients
const LATER: &[(&str, &str)] = &[
    ("ai.simplify", "original"),
    ("ai.simplify", "keep"),
    ("ai.expand", "fill"),
    ("ai.expand", "gradient"),
    ("ai.expand", "steps"),
    ("ai.color_balance", "convert"),
    ("ai.recolor", "library"),
    ("ai.ask.arc", "origin"),
    ("ai.ask.rectangular_grid", "origin"),
    ("ai.ask.polar_grid", "origin"),
];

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
        let known = known.chain(swatches::COMMANDS);
        let known = known.chain(crate::texts::COMMANDS);
        let known = known.chain([&crate::prefs::SET, &crate::raster::ASKED]);
        let known = known.chain([&crate::package::RUN]);
        let known = known.chain([
            &crate::symbols::RUN,
            &crate::brushes::RUN,
            &crate::styles::RUN,
        ]);
        let known = known.chain([
            &crate::export::RUN,
            &crate::screens::RUN,
            &crate::tool_options::RUN,
        ]);
        known.into_iter().any(|c| *c == command) || self.commands.contains(command)
    }

    fn has(&self, window: &Window, control: &Part) -> bool {
        !documents::is_missing(window.id, control.id)
            && !swatches::is_missing(window.id, control.id)
            && !crate::symbols::is_missing(window.id, control.id)
            && !crate::brushes::is_missing(window.id, control.id)
            && !crate::effects::is_missing(window.id, control.id)
            && !crate::screens::is_missing(window.id, control.id)
            && !crate::find::is_missing(window.id, control.id)
            && !crate::texts::is_missing(window.id, control.id)
            && !crate::prefs::is_missing(window.id, control.id)
            && !crate::raster::is_missing(window.id, control.id)
            && !crate::package::is_missing(window.id, control.id)
            && !crate::live_paints::is_missing(window.id, control.id)
            && !crate::tool_options::is_missing(window, control.id)
            && !LATER.contains(&(window.id, control.id))
    }

    fn shows(&self, does: &Invocation) -> bool {
        let own = [
            crate::tool_options::RUN,
            crate::prefs::SET,
            crate::raster::RUN,
            crate::package::RUN,
        ];
        !own.contains(&does.id.as_str())
    }

    fn has_choice(&self, window: &Window, control: &Part, choice: &str) -> bool {
        crate::brushes::has_choice(window.id, control.id, choice)
            && crate::adjust::has_choice(window.id, control.id, choice)
            && crate::texts::has_choice(window.id, control.id, choice)
            && crate::raster::has_choice(window.id, control.id, choice)
            && crate::effects::has_choice(window.id, choice)
    }

    fn opens(&self, cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
        documents::opens(cx, window, values);
        swatches::opens(cx, window, values);
        crate::symbols::opens(cx, window, values);
        crate::brushes::opens(cx, window, values);
        crate::styles::opens(cx, window, values);
        crate::export::opens(cx, window, values);
        crate::tidy::opens(cx, window, values);
        crate::effects::opens(cx, window, values);
        crate::screens::opens(cx, window, values);
        crate::find::opens(cx, window, values);
        crate::texts::opens(cx, window, values);
        crate::prefs::opens(cx, window, values);
        crate::package::opens(cx, window, values);
        crate::blends::opens(cx, window, values);
        crate::repeats::opens(cx, window, values);
        crate::envelopes::opens(cx, window, values);
        crate::live_paints::opens(cx, window, values);
        crate::adjust::opens(cx, window, values);
        crate::recolor::opens(cx, window, values);
        crate::tool_options::opens(cx, window, values);
    }

    fn takes(&self, button: &Part) -> bool {
        crate::screens::takes(button.id)
            || crate::find::takes(button.id)
            || crate::recolor::takes(button.id)
            || crate::prefs::takes(button.id)
            || button.id == crate::effects::STRAIGHT
    }

    fn press(&self, cx: &mut PanelContext<'_>, button: &Part, values: &mut Values) {
        crate::screens::press(cx, button.id, values);
        crate::find::press(cx, button.id, values);
        crate::recolor::press(cx, button.id);
        crate::prefs::press(button.id, values);
        crate::effects::press(button.id, values);
    }

    fn closed(&self, cx: &mut PanelContext<'_>, window: &Window, values: &Values) {
        crate::find::closed(cx, window, values);
    }

    fn rows(&self, cx: &PanelContext<'_>, list: &Part, values: &Values) -> usize {
        crate::find::rows(cx, list, values)
    }

    fn row(&self, cx: &PanelContext<'_>, list: &Part, i: usize, values: &Values) -> Row {
        crate::find::row(cx, list, i, values)
    }

    fn listed(&self, _: &mut PanelContext<'_>, list: &Part, did: Listed, values: &mut Values) {
        crate::find::listed(list, did, values);
    }

    fn own(
        &self,
        ui: &mut egui::Ui,
        cx: &mut PanelContext<'_>,
        part: &Part,
        values: &mut Values,
    ) -> bool {
        swatches::own(ui, part, values)
            || crate::symbols::own(ui, part, values)
            || crate::brushes::own(ui, part, values)
            || crate::screens::own(ui, cx, part, values)
            || crate::tool_options::own(ui, part, values)
            || crate::recolor::own(ui, cx, part, values)
            || crate::effects::own(ui, part, values)
    }

    fn changed(&self, cx: &PanelContext<'_>, window: &Window, control: &Part, values: &mut Values) {
        crate::recolor::changed(cx, window, control, values);
        documents::changed(control, values);
        crate::tidy::changed(control.id, values);
        crate::effects::changed(window.id, control.id, values);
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
        if swatches::COMMANDS.contains(&command) {
            return swatches::runs(cx, window.id, &values);
        }
        if command == crate::symbols::RUN {
            return crate::symbols::runs(cx, &values);
        }
        if command == crate::styles::RUN {
            return crate::styles::runs(cx, &values);
        }
        if [crate::brushes::RUN, "brush.create"].contains(&command) {
            return crate::brushes::runs(cx, window.id, &values);
        }
        if crate::find::is_smart(command) {
            return crate::find::runs(cx, &values);
        }
        if command == crate::export::RUN {
            return crate::export::runs(window.id, &values);
        }
        if command == crate::tool_options::RUN {
            return crate::tool_options::runs(window.id, values);
        }
        if command == crate::prefs::SET {
            return crate::prefs::runs(values);
        }
        if command == crate::screens::RUN {
            return crate::screens::runs(cx, window.id, &values);
        }
        if command == "art.create" {
            let shape = crate::canvas::shapes::asked(cx, window.id, &values)?;
            return Some(Invocation::with_params(command, shape));
        }
        let shared = state::of(cx.resources);
        let mut state = shared.lock();
        // (While the outcome is shown they may be gone.)
        if !cx.stage.has_preview() {
            state.asked_about = state.selection(cx.stage);
        }
        let selection = state.asked_about.clone();
        drop(state);
        if command == crate::effects::COMMAND {
            return crate::effects::runs(cx, window.id, &values, &selection);
        }
        if ["ai.color_balance", "ai.saturate"].contains(&window.id) {
            return crate::adjust::runs(cx, window.id, &values, &selection);
        }
        if window.id == crate::recolor::RECOLOR {
            return crate::recolor::runs(cx, window.id, &values, &selection);
        }
        if command == crate::raster::ASKED {
            return crate::raster::runs(values, &selection);
        }
        if crate::texts::COMMANDS.contains(&command) {
            return crate::texts::runs(command, &values, &selection);
        }
        if window.id == crate::blends::OPTIONS {
            return crate::blends::runs(cx, window.id, &values, &selection);
        }
        if window.id == crate::repeats::OPTIONS {
            return crate::repeats::runs(cx, values, &selection);
        }
        if window.id == crate::live_paints::GAPS {
            return crate::live_paints::runs(cx, &values, &selection);
        }
        if window.id == crate::envelopes::WARP {
            return crate::envelopes::runs(cx, values, &selection);
        }
        if let Some(mut does) = crate::tidy::runs(cx, command, &values) {
            if does.params.get("drawing").is_none() {
                does.params["objects"] = json!(selection);
            }
            return (does.params.get("drawing").is_some() || !selection.is_empty()).then_some(does);
        }
        let state = shared.lock();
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
            // (Of what the direct selection tool selected, only that.)
            match command == "art.average" && state.partly {
                true => does.params["points"] = crate::objects::points(&state.anchors),
                false => does.params["objects"] = json!(selection),
            }
        }
        Some(does)
    }

    fn ran(&self, cx: &mut PanelContext<'_>, does: &Invocation) {
        if does.id == "art.transform" {
            state::of(cx.resources).lock().did(&does.params);
        }
        crate::tidy::ran(cx, does);
        crate::effects::ran(cx, does);
        crate::blends::ran(cx, does);
        crate::envelopes::ran(cx, does);
        crate::find::ran(cx, does);
        if does.id == "art.expand" {
            state::of(cx.resources).lock().select_new_after(cx.stage);
        }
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
        let line = action.params.get("line").and_then(Json::as_str);
        let shared = state::of(cx.resources);
        let mut state = shared.lock();
        state.about = about;
        state.asked_effect = line.and_then(crate::effects::asked_of);
        state.page.0 = line.and_then(crate::prefs::page_of).unwrap_or(0);
        drop(state);
        self.0.open(&action.id)
    }
}

/// Whether the colors of the document in front are inks.
fn is_cmyk(cx: &bae_ui::menu::MenuContext<'_>) -> Option<bool> {
    let drawing = state::of(cx.resources).lock().drawing(cx.stage)?;
    let info = bae_draw::query::drawing_info(cx.stage, &drawing)?;
    Some(info.cmyk)
}

pub fn register(app: &mut AppBuilder) {
    let mut commands = CommandRegistry::new();
    let known = bae_draw::register_commands(&mut commands);
    debug_assert!(known.is_ok(), "their names are different");
    let commands: HashSet<String> = commands.infos().map(|i| i.id.clone()).collect();
    let known = commands.clone();
    let dialogs = Arc::new(TableDialogs::new(tables(), Dialogs { commands }));
    let registered = app
        .register_arc::<dyn DialogHost>(WORKSPACE, dialogs.clone())
        .and_then(|()| {
            app.register_arc::<dyn bae_ui::ActionHandler>("draw.windows", Arc::new(Opens(dialogs)))
        });
    debug_assert!(registered.is_ok(), "{registered:?}");
    for window in tables().all() {
        let menu = window.id.starts_with(crate::context::PREFIX);
        if window.place != Place::Panel || OWN.contains(&window.id) || menu {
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
            type_panels::CHARACTER | type_panels::PARAGRAPH => {
                Box::new(type_panels::TypePanel::new(spawn, window))
            }
            crate::LAYERS => Box::new(crate::layers::Layers::new(spawn, window)),
            crate::glyph_panel::GLYPHS => {
                Box::new(crate::glyph_panel::GlyphPanel::new(spawn, window))
            }
            crate::links::LINKS => Box::new(crate::links::LinksPanel::new(spawn, window)),
            artboards::ARTBOARDS => Box::new(artboards::ArtboardsPanel::new(spawn, window)),
            info::INFO | info::DOCUMENT_INFO => Box::new(info::InfoPanel::new(spawn, window)),
            appearance::APPEARANCE => Box::new(appearance::AppearancePanel::new(spawn, window)),
            colors::COLOR => Box::new(colors::ColorPanel::new(spawn, window)),
            crate::guide::GUIDE => Box::new(crate::guide::GuidePanel::new(spawn, window)),
            swatches::SWATCHES => Box::new(swatches::SwatchPanel::new(spawn, window)),
            crate::brushes::BRUSHES => Box::new(crate::brushes::BrushPanel::new(spawn, window)),
            crate::styles::STYLES => Box::new(crate::styles::StylePanel::new(spawn, window)),
            crate::symbols::SYMBOLS => Box::new(crate::symbols::SymbolPanel::new(spawn, window)),
            gradient::GRADIENT => Box::new(gradient::GradientPanel::new(spawn, window)),
            wand::PANEL => Box::new(TablePanel::new(window, wand::WandPanel::new(spawn))),
            crate::pattern_options::OPTIONS => Box::new(TablePanel::new(
                window,
                crate::pattern_options::PatternOptions::new(spawn),
            )),
            crate::trace::TRACE => Box::new(TablePanel::new(
                window,
                crate::trace::TracePanel::new(spawn, window),
            )),
            _ => Box::new(TablePanel::new(window, NotYet)),
        });
        // (The menus say where it is in the Window menu.)
        let kind = kind.edits_project().hidden_from_window_menu();
        if let Err(error) = app.register(window.id, kind) {
            debug_assert!(false, "{}: {error}", window.id);
        }
    }
    // What the program itself does, as in BAE:
    // Covers in part: `ai:menu/undo`, `ai:menu/redo`, `ai:menu/KBSC Menu Item`: not compared with Illustrator in a window yet
    // Covers in part: `ai:menu/save`, `ai:menu/saveas`, `ai:menu/saveacopy`, `ai:menu/revert`: the project with all its documents; an .ai file has a line of its own
    // Covers in part: `ai:menu/close`: the document stays in the project, nothing is asked
    // Covers in part: `ai:menu/quit`, `ai:menu/Adobe History Panel Menu Item`: not compared with Illustrator in a window yet
    // Covers in part: `ai:menu/Adobe Version History File Menu Item`, `ai:panel/Adobe Version History File Menu Item`, `ai:panel/Adobe History Panel Menu Item`: BAE's panels
    menus().register(app, &|id, item| {
        use crate::canvas::ids;
        // (Those that are on or off.)
        let on: Option<fn(&state::DrawState) -> bool> = match id {
            ids::RULERS => Some(|s| s.rulers),
            ids::SMART_GUIDES => Some(|s| s.guides.lines),
            ids::SNAP_TO_POINT => Some(|s| s.guides.points),
            ids::GUIDES_LOCK => Some(|s| s.guide_lines.locked),
            ids::GUIDES_SHOW => Some(|s| s.guide_lines.hidden),
            ids::OUTLINE => Some(|s| s.viewing.outline),
            ids::EDGES => Some(|s| s.viewing.no_edges),
            ids::BOUNDING_BOX => Some(|s| s.viewing.no_box),
            ids::SHOW_ARTBOARDS => Some(|s| s.viewing.no_boards),
            ids::GRADIENT_ANNOTATOR => Some(|s| s.viewing.no_annotator),
            ids::CORNERS => Some(|s| s.viewing.no_corners),
            ids::TRIM => Some(|s| s.viewing.trim),
            ids::TRANSPARENCY_GRID => Some(|s| s.viewing.checks),
            ids::GRID_SHOW => Some(|s| s.viewing.grid),
            ids::PIXEL_PREVIEW => Some(|s| s.viewing.pixels),
            ids::PAINT_GAPS => Some(|s| s.viewing.paint_gaps),
            ids::GRID_SNAP => Some(|s| s.guides.grid),
            ids::PIXEL_SNAP => Some(|s| s.guides.pixels),
            crate::control::TOGGLE => Some(|s| s.prefs.control),
            _ => None,
        };
        let item = match (on, id) {
            (Some(on), _) => item.checked_when(move |cx| on(&state::of(cx.resources).lock())),
            (None, "draw.mode_cmyk") => item.checked_when(|cx| is_cmyk(cx) == Some(true)),
            (None, "draw.mode_rgb") => item.checked_when(|cx| is_cmyk(cx) == Some(false)),
            _ => item,
        };
        // (An effect nobody made: its dialog would be one to look at.)
        let of_menu = ["draw.fx_", "draw.warp_", "draw.ps_"];
        let effect = of_menu.iter().any(|of| id.starts_with(of));
        if effect && !(known.contains(crate::effects::COMMAND) && crate::effects::works(id)) {
            let mut item = item;
            item.action = format!("{id}.not_yet");
            return item;
        }
        if id == crate::canvas::REOPEN {
            return item.and_when(|cx| state::of(cx.resources).lock().can_reopen(cx.stage));
        }
        if crate::edits::character(id).is_some() {
            return item.and_when(|cx| state::of(cx.resources).lock().typed.is_some());
        }
        let item = match id == crate::edits::AGAIN {
            true => item.and_when(|cx| crate::edits::can_again(&state::of(cx.resources).lock())),
            false => item,
        };
        if id == crate::find::NEXT {
            return item.and_when(|cx| crate::find::can_go_on(&state::of(cx.resources).lock()));
        }
        if id == crate::export::EXPORT_SELECTION {
            return item.and_when(|cx| crate::objects::has_selection(cx.stage, cx.resources));
        }
        if crate::effects::LASTS.contains(&id) {
            return item.and_when(|cx| {
                let last = state::of(cx.resources).lock().last_effect.is_some();
                last && crate::objects::has_selection(cx.stage, cx.resources)
            });
        }
        if effect {
            // (All warps have one dialog, which begins with the line's, and so have the shapes.)
            let mut item = item;
            if crate::effects::asked_of(id).is_some() {
                item.params = json!({ "line": id });
            }
            return item.and_when(|cx| crate::objects::has_selection(cx.stage, cx.resources));
        }
        if crate::prefs::page_of(id).is_some() {
            let mut item = item;
            item.params = json!({ "line": id });
            return item;
        }
        let needs = crate::objects::all_items().any(|i| i.id == id && i.needs);
        let copies = [crate::clip::CUT, crate::clip::COPY].contains(&item.action.as_str());
        let pastes = crate::clip::ACTIONS.contains(&item.action.as_str());
        if pastes && !copies {
            let state = |cx: &bae_ui::menu::MenuContext<'_>| state::of(cx.resources);
            return item.and_when(move |cx| crate::clip::can_paste(&state(cx).lock()));
        }
        match needs || copies {
            true => item.and_when(|cx| crate::objects::has_selection(cx.stage, cx.resources)),
            false => item,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_ui::widgets::NumberKeys;
    use bae_ui_panels::table::Kind;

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
        let panels = panels.filter(|w| !w.id.starts_with(crate::context::PREFIX));
        for window in panels.filter(|w| w.id != DOCUMENT) {
            assert!(opened.contains(window.id), "{}", window.id);
        }
    }

    /// Where 99999 and -99999 end in Illustrator 30.1 (docs/reference/ai/interaction,
    /// dialog-index.md), and that Esc keeps what was typed.
    #[test]
    fn numbers_end_where_they_do_in_illustrator() {
        const ENDS: &[(&str, &str, f64, f64)] = &[
            ("ai.document_setup", "bleed_top", 0.0, 1728.0),
            ("ai.document_setup", "bleed_bottom", 0.0, 1728.0),
            ("ai.document_setup", "bleed_left", 0.0, 1728.0),
            ("ai.document_setup", "bleed_right", 0.0, 1728.0),
            ("ai.document_setup", "super_size", 0.0, 100.0),
            ("ai.document_setup", "super_position", 0.0, 100.0),
            ("ai.document_setup", "sub_size", 0.0, 100.0),
            ("ai.document_setup", "sub_position", 0.0, 100.0),
            ("ai.document_setup", "small_caps", 0.0, 100.0),
            ("ai.overprint_black", "percent", 0.0, 100.0),
            ("ai.color_balance", "one", -100.0, 100.0),
            ("ai.color_balance", "two", -100.0, 100.0),
            ("ai.color_balance", "three", -100.0, 100.0),
            ("ai.saturate", "intensity", -100.0, 100.0),
            ("ai.transform_each", "scale_x", -4000.0, 4000.0),
            ("ai.transform_each", "scale_y", -4000.0, 4000.0),
            ("ai.transform_each", "move_x", -4000.0, 4000.0),
            ("ai.transform_each", "move_y", -4000.0, 4000.0),
            ("ai.transform_each", "angle", -360.0, 360.0),
            ("ai.rasterize", "around", 0.0, 720.0),
            ("ai.gradient_mesh", "rows", 1.0, 50.0),
            ("ai.gradient_mesh", "columns", 1.0, 50.0),
            ("ai.gradient_mesh", "highlight", 0.0, 100.0),
            ("ai.flatten_transparency", "balance", 0.0, 100.0),
            ("ai.flatten_transparency", "line_ppi", 1.0, 9600.0),
            ("ai.flatten_transparency", "gradient_ppi", 1.0, 9600.0),
            ("ai.offset_path", "offset", -16000.0, 16000.0),
            ("ai.offset_path", "miter_limit", -16000.0, 16000.0),
            ("ai.split_grid", "rows", 1.0, 1000.0),
            ("ai.split_grid", "columns", 1.0, 1000.0),
            ("ai.repeat_options", "instances", 1.0, 100.0),
            ("ai.repeat_options", "horizontal", -16383.0, 16383.0),
            ("ai.repeat_options", "vertical", -16383.0, 16383.0),
            ("ai.repeat_options", "axis", 0.0, 360.0),
            ("ai.objects_on_path", "rotation", -360.0, 360.0),
            ("ai.warp", "bend", -100.0, 100.0),
            ("ai.warp", "horizontal", -100.0, 100.0),
            ("ai.warp", "vertical", -100.0, 100.0),
            ("ai.envelope_mesh", "rows", 1.0, 50.0),
            ("ai.envelope_mesh", "columns", 1.0, 50.0),
            ("ai.envelope_options", "fidelity", 0.0, 100.0),
            ("ai.text_wrap", "offset", -100.0, 100.0),
            ("ai.perspective_grid", "gridline", 5.0, 16383.0),
            ("ai.perspective_grid", "angle", 1.0, 89.0),
            ("ai.perspective_grid", "distance", 1.0, 16383.0),
            ("ai.perspective_grid", "horizon", -16383.0, 16383.0),
            ("ai.perspective_grid", "opacity", 0.0, 100.0),
            ("ai.trap", "thickness", 0.01, 5000.0),
            ("ai.trap", "ratio", 25.0, 400.0),
            ("ai.trap", "tint", 0.0, 100.0),
            ("ai.pathfinder_options", "precision", 0.001, 100.0),
        ];
        assert_eq!(ENDS.len(), 51);
        for &(window, id, from, to) in ENDS {
            let part = tables().get(window).and_then(|w| w.part(id));
            let Kind::Number(n) = part.unwrap_or_else(|| panic!("{window} {id}")).kind else {
                panic!("{window} {id} is no number");
            };
            assert_eq!((n.from, n.to), (from, to), "{window} {id}");
        }
        let all = tables().all().iter();
        assert!(all.map(|w| w.keys).all(|k| k == NumberKeys::Illustrator));
    }

    #[test]
    fn every_window_can_be_drawn() {
        let wrong = bae_ui_panels::table::once::wrong(tables(), &mut NotYet);
        assert_eq!(wrong, Vec::<String>::new());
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
