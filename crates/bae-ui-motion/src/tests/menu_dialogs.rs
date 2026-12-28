//! Menu items that open a dialog: Edit ▸ Templates, View ▸ Simulate Output ▸ Custom… and
//! File ▸ Replace Footage ▸ With Layered Comp (#671).

use super::*;
use crate::dialogs::Dialog;
use crate::display_color::{self, CustomOutput, PROFILES, SimulateOutput};
use crate::render_queue::{Purpose, SharedRenderQueue, Store};
use bae_ui::ActionHandler;
use bae_ui::menu::{MenuContext, MenuItemSpec};
use std::sync::Arc;

fn item(id: &str) -> Arc<MenuItemSpec> {
    let tree = motion_menu_tree();
    let items = tree.items();
    let found = items.into_iter().find(|(i, _)| *i == id);
    found
        .unwrap_or_else(|| panic!("no menu item {id}"))
        .1
        .clone()
}

/// Picks the menu item `id`, as the menu bar does.
fn pick(h: &Harness, id: &str) -> PanelRequests {
    let item = item(id);
    assert!(
        item.is_enabled(&MenuContext::new(&h.stage, &h.resources, "motion")),
        "{id} is greyed"
    );
    let mut requests = PanelRequests::default();
    let panel = PanelId::new("history");
    let mut cx = PanelContext::new(
        &panel,
        "History",
        &h.stage,
        &h.author,
        &h.resources,
        &mut requests,
    );
    let inv = item.invocation();
    assert!(
        crate::menus::MotionActions.handle(&inv, &mut cx)
            || crate::tools::ToolActions.handle(&inv, &mut cx),
        "{id} does nothing"
    );
    requests
}

/// OK in Custom Output Simulation: the viewers show it, My Custom RGB has its name and
/// brings it back, also after another start.
#[test]
fn a_custom_output_is_kept_as_my_custom_rgb() {
    const CUSTOM: &str = "menu.view.simulate_output.custom";
    const MINE: &str = "menu.view.simulate_output.my_custom_rgb";
    let _alone = display_color::testing::changes();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("dialogs.json");
    let mut h = Harness::new();
    let dialogs = crate::SharedDialogs::with_file(file.clone());
    h.resources.insert(dialogs);
    h.comp_with_layers();
    h.run(
        "project.set_settings",
        json!({"working_space": "sRGB IEC61966-2.1"}),
    );
    let at = |name: &str| PROFILES.iter().position(|p| *p == name).unwrap();
    let chosen = CustomOutput {
        output: at("sRGB IEC61966-2.1"),
        preserve_rgb: true,
        simulation: at("Legacy Macintosh RGB (Gamma 1.8)"),
    };
    let now = |h: &Harness| h.session().lock().view_options.simulate_output;
    let label = |h: &Harness| item(MINE).label(&MenuContext::new(&h.stage, &h.resources, "motion"));
    let checked =
        |h: &Harness| item(MINE).is_checked(&MenuContext::new(&h.stage, &h.resources, "motion"));

    // Esc: nothing changed.
    pick(&h, CUSTOM);
    h.dialog_frame(Vec::new());
    h.dialog_frame(vec![key(egui::Key::Escape)]);
    assert!(!h.dialogs().is_open());
    assert_eq!((now(&h), label(&h)), (SimulateOutput::None, None));
    pick(&h, CUSTOM);
    match &mut h.dialogs().lock().open {
        Some(Dialog::SimulateOutput(d)) => {
            d.custom = chosen;
            d.name = " Old Mac ".into();
        }
        other => panic!("{other:?}"),
    }
    h.answer_dialog(egui::Key::Enter);
    assert_eq!(now(&h), SimulateOutput::Custom(chosen));
    assert_eq!(label(&h).as_deref(), Some("Old Mac"));
    assert!(checked(&h));
    // What the preset of the same profiles shows.
    let shown = |h: &Harness, s| {
        let t = display_color::update(&h.stage, true, s).1.expect("changes");
        t.apply([0.5, 0.25, 0.75])
    };
    let (ours, preset) = (shown(&h, now(&h)), shown(&h, SimulateOutput::LegacyMac));
    assert!(ours.iter().zip(preset).all(|(a, b)| (a - b).abs() < 1e-3));

    // Off, and on again with the next start.
    pick(&h, "menu.view.simulate_output.no_output_simulation");
    assert_eq!((now(&h), checked(&h)), (SimulateOutput::None, false));
    h.resources.insert(crate::SharedDialogs::with_file(file));
    pick(&h, MINE);
    assert_eq!(now(&h), SimulateOutput::Custom(chosen));
    assert_eq!(label(&h).as_deref(), Some("Old Mac"));
}

/// Both template dialogs open, are drawn and answer Esc and Enter; a default chosen there
/// is what the next render item begins with.
#[test]
fn templates_are_chosen_in_their_dialogs() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Harness::new();
    let store = Arc::new(Store::new(Some(dir.path().join("templates.json"))));
    let queue = SharedRenderQueue::default();
    queue.use_templates(&store);
    h.resources.insert(store.clone());
    h.resources.insert(queue.clone());
    let (comp, _, _) = h.comp_with_layers();
    let tiff = "TIFF Sequence with Alpha";
    for (id, output) in [
        ("menu.edit.templates.render_settings", false),
        ("menu.edit.templates.output_module", true),
    ] {
        pick(&h, id);
        h.dialog_frame(Vec::new());
        h.dialog_frame(vec![key(egui::Key::Escape)]);
        assert!(!h.dialogs().is_open(), "{id}");
        pick(&h, id);
        match &mut h.dialogs().lock().open {
            Some(Dialog::RenderTemplates(d)) => {
                let library = d.library();
                let (defaults, name) = match output {
                    true => (&mut library.output_defaults, tiff),
                    false => (&mut library.render_defaults, "Draft Settings"),
                };
                defaults.insert(Purpose::Frame, name.to_owned());
            }
            other => panic!("{other:?}"),
        }
        h.answer_dialog(egui::Key::Enter);
        assert!(!h.dialogs().is_open(), "{id}");
    }
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let mut queue = queue.lock();
    let still = queue.add_frame(&info, dir.path(), 3);
    let still = queue.item_mut(still).unwrap();
    assert_eq!(still.outputs[0].format, bae_render::ExportFormat::Tiff);
    assert_eq!((still.start, still.end), (3, 3));
}

/// Replace Footage ▸ With Layered Comp on a Photoshop file that is one picture: its layer
/// shows a composition of the file's layers; one layer of a file has nothing to become.
#[test]
fn a_photoshop_picture_becomes_its_layers() {
    const ITEM: &str = "menu.file.replace_footage.with_layered_comp";
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bae-interop-psd/tests/fixtures/art.psd");
    let mut h = Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    let merged = bae_import::photoshop::merged_footage(&file).unwrap();
    let out = h.run("item.import", json!({"files": [merged], "comp": comp}));
    let footage = PrimPath::new(out["items"][0].as_str().unwrap()).unwrap();
    let top = |h: &Harness| {
        let layer = query::comp_layers(&h.stage, &comp).remove(0);
        let source = h.stage.prim(&layer).unwrap().value("source").cloned();
        source.and_then(|v| v.as_prim_ref().cloned()).unwrap()
    };
    assert_eq!(top(&h), footage);
    h.session().lock().selected_items = vec![footage.clone()];
    pick(&h, ITEM);
    let deadline = hang_deadline();
    let requests = loop {
        let requests = h.dialog_frame(Vec::new());
        if !requests.invocations.is_empty() {
            break requests;
        }
        assert!(std::time::Instant::now() < deadline, "the file is not read");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    h.apply(requests);
    assert!(!h.dialogs().is_open() && !h.stage.has_prim(&footage));
    let layered = top(&h);
    let layers = query::comp_layers(&h.stage, &layered);
    assert_eq!(layers.len(), 2, "Title and Group");

    // One of the layers.
    let v = h.stage.prim(&layers[0]).unwrap().value("source").cloned();
    let one = v.and_then(|v| v.as_prim_ref().cloned()).unwrap();
    h.session().lock().selected_items = vec![one];
    let said = pick(&h, ITEM);
    h.dialog_frame(Vec::new());
    assert!(!h.dialogs().is_open() && said.invocations.is_empty());
}
