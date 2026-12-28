//! Rulers, guides, grids and safe areas (View menu).

use super::*;

/// View ▸ Show Rulers; a guide dragged out of the top ruler (guides hidden:
/// they show again); Snap to Guides; a guide dragged back onto the ruler goes
/// away (each one undo step).
#[test]
fn rulers_guides_and_snapping_to_guides() {
    let mut h = H::new();
    let solid = h.solid([100.0, 100.0], [320.0, 180.0]);
    tool_action(&h, "motion.view.show_rulers", json!({}));
    assert!(h.session().lock().view_options.rulers);
    tool_action(&h, "motion.view.show_guides", json!({}));
    assert!(!h.session().lock().view_options.guides);
    h.frame(Vec::new(), Modifiers::NONE);
    // Out of the top ruler (16 points under the Composition Navigator) to
    // comp y ≈ 100.
    let ruler = crate::viewer::navigator::HEIGHT + 8.0;
    let to = h.screen(320.0, 100.0);
    let from = egui::pos2(to.x, ruler);
    h.move_to(from, Modifiers::NONE, Vec::new());
    h.pointer_button(from, true, Modifiers::NONE);
    for i in 1..=4 {
        h.move_to(
            from + (to - from) * (i as f32 / 4.0),
            Modifiers::NONE,
            Vec::new(),
        );
    }
    let r = h.pointer_button(to, false, Modifiers::NONE);
    h.apply(&r);
    let g = crate::viewer::guides::guides_of(&h.stage, &h.comp);
    assert_eq!(g.len(), 1);
    assert!(!g[0].vertical && (g[0].at - 100.0).abs() <= 1.0, "{g:?}");
    assert!(h.session().lock().view_options.guides, "shown again");
    // Snap to Guides: grabbed near its top edge (y 130 is the nearest feature),
    // dragged up 26 px to 104, the solid's top snaps to the guide.
    tool_action(&h, "motion.view.snap_to_guides", json!({}));
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    let r = h.drag((320.0, 140.0), (320.0, 114.0), Modifiers::NONE);
    h.apply(&r);
    let p = h.v3(&solid, "transform:position");
    assert!((p[1] - (g[0].at + 50.0)).abs() < 1e-6, "{p:?}");
    // Back onto the ruler: removed.
    h.session().lock().selected_layers.clear();
    h.frame(Vec::new(), Modifiers::NONE);
    let on = h.screen(100.0, g[0].at);
    h.move_to(on, Modifiers::NONE, Vec::new());
    h.pointer_button(on, true, Modifiers::NONE);
    for i in 1..=4 {
        h.move_to(
            on + (egui::pos2(on.x, ruler) - on) * (i as f32 / 4.0),
            Modifiers::NONE,
            Vec::new(),
        );
    }
    let r = h.pointer_button(egui::pos2(on.x, ruler), false, Modifiers::NONE);
    h.apply(&r);
    assert!(crate::viewer::guides::guides_of(&h.stage, &h.comp).is_empty());
}

/// The rulers' zero point: dragged out of the corner where the rulers meet
/// onto the comp, double-clicking the corner puts it back on the top-left.
#[test]
fn ruler_origin_is_dragged_out_of_the_corner() {
    let mut h = H::new();
    tool_action(&h, "motion.view.show_rulers", json!({}));
    h.frame(Vec::new(), Modifiers::NONE);
    let corner = egui::pos2(8.0, crate::viewer::navigator::HEIGHT + 8.0);
    let to = h.screen(200.0, 120.0);
    h.move_to(corner, Modifiers::NONE, Vec::new());
    h.pointer_button(corner, true, Modifiers::NONE);
    for i in 1..=4 {
        let p = corner + (to - corner) * (i as f32 / 4.0);
        h.move_to(p, Modifiers::NONE, Vec::new());
    }
    let r = h.pointer_button(to, false, Modifiers::NONE);
    assert!(r.invocations.is_empty(), "not project data");
    let origin = h.viewer.rulers.origin(Some(&h.comp));
    assert!(
        (origin - DVec2::new(200.0, 120.0)).length() <= 1.0,
        "{origin:?}"
    );
    // No guide was made on the way.
    assert!(crate::viewer::guides::guides_of(&h.stage, &h.comp).is_empty());
    h.move_to(corner, Modifiers::NONE, Vec::new());
    for _ in 0..2 {
        h.pointer_button(corner, true, Modifiers::NONE);
        h.pointer_button(corner, false, Modifiers::NONE);
    }
    assert_eq!(h.viewer.rulers.origin(Some(&h.comp)), DVec2::ZERO);
}

/// Shift+' is AE's other Show/Hide Grid key (TitleActionSafeToggle; every
/// AE dictionary names it Show/Hide Grid); ' toggles Title/Action Safe.
#[test]
fn apostrophe_keys_toggle_grid_safe_zones_and_proportional_grid() {
    let keys = crate::actions::bindings().bindings;
    let action = |chord: &str| {
        keys.iter()
            .find(|b| b.chord.to_string() == chord && b.when.as_deref() == Some("composition"))
            .map(|b| b.action.clone())
    };
    assert_eq!(
        action("Shift+Quote").as_deref(),
        Some("motion.view.show_grid")
    );
    assert_eq!(
        action("Quote").as_deref(),
        Some("motion.view.title_action_safe")
    );
    assert_eq!(
        action("Alt+Quote").as_deref(),
        Some("motion.view.proportional_grid")
    );
}

/// Snap to Grid snaps to the gridlines and their subdivisions (Preferences >
/// Grids & Guides: every 80 px, 4 subdivisions by default).
#[test]
fn snap_to_grid_reaches_subdivisions() {
    let h = H::new();
    let info = bae_motion::query::comp_info(&h.stage, &h.comp).unwrap();
    let grid = bae_ui::settings::GridGuides::from_prefs(&bae_prefs::Preferences::default());
    tool_action(&h, "motion.view.snap_to_grid", json!({}));
    let o = h.session().lock().view_options;
    let lines = crate::viewer::guides::snap_lines(&h.stage, &info, &o, &grid);
    let step = f64::from(grid.spacing) / f64::from(grid.subdivisions);
    assert_eq!(step, 20.0);
    assert!(lines.contains(&(true, 20.0)) && lines.contains(&(false, 340.0)));
    assert!(!lines.contains(&(true, 10.0)));
}

/// View ▸ Export / Import Guides use AE's guide file: orientationType 0
/// horizontal / 1 vertical, positionType 0 pixels / 1 percent.
#[test]
fn guide_files_round_trip_like_ae() {
    use crate::viewer::guides::{Guide, guides_json, parse_guides};
    let h = H::new();
    let comp = h.session().lock().active_comp.clone().unwrap();
    let info = bae_motion::query::comp_info(&h.stage, &comp).unwrap();
    let guides = vec![
        Guide {
            vertical: true,
            at: 100.0,
        },
        Guide {
            vertical: false,
            at: 50.5,
        },
    ];
    let text = guides_json(&guides).to_string();
    assert_eq!(parse_guides(&text, [info.width, info.height]), Some(guides));
    let percent = r#"{"guides":[{"orientationType":1,"positionType":1,"position":50}]}"#;
    let half = f64::from(info.width) / 2.0;
    assert_eq!(
        parse_guides(percent, [info.width, info.height]),
        Some(vec![Guide {
            vertical: true,
            at: half
        }])
    );
    assert_eq!(parse_guides("not json", [info.width, info.height]), None);
}

/// View ▸ Use Display Color Management (on by default) and View ▸ Simulate
/// Output: a managed project's viewers convert to the display; off, or an
/// unmanaged project, shows the numbers as they are.
#[test]
fn display_color_management_and_simulate_output() {
    use crate::display_color::{SimulateOutput, update};
    let _alone = crate::display_color::testing::changes();
    let mut h = H::new();
    let now = |h: &H| {
        let o = h.session().lock().view_options;
        update(&h.stage, o.display_color_management, o.simulate_output)
    };
    assert!(h.session().lock().view_options.display_color_management);
    // Unmanaged (no working space): nothing to convert.
    assert!(now(&h).1.is_none());
    h.run(
        "project.set_settings",
        json!({"working_space": "HDTV (Rec. 709)"}),
    );
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(now(&h).1.is_some(), "Rec. 709 converts to the sRGB display");
    tool_action(&h, "motion.view.use_display_color_management", json!({}));
    assert!(!h.session().lock().view_options.display_color_management);
    assert!(now(&h).1.is_none(), "off: the numbers as they are");
    tool_action(&h, "motion.view.use_display_color_management", json!({}));
    tool_action(
        &h,
        "motion.view.simulate_output",
        json!({"profile": "legacy_mac"}),
    );
    assert_eq!(
        h.session().lock().view_options.simulate_output,
        SimulateOutput::LegacyMac
    );
    assert!(crate::viewer::guides::simulate_checked(
        &h.resources,
        "legacy_mac"
    ));
    let mac = now(&h);
    assert!(mac.1.is_some());
    tool_action(
        &h,
        "motion.view.simulate_output",
        json!({"profile": "none"}),
    );
    assert_ne!(now(&h).0, mac.0, "another transform");
}

/// AE's View ▸ Export Guides… writes a `.guides` file.
#[test]
fn export_guides_writes_a_guides_file() {
    use bae_ui::files::{FilePicker, OpenRequest, SaveRequest, SharedFilePicker};
    use std::sync::{Arc, Mutex};
    struct Save(std::path::PathBuf, Arc<Mutex<Option<String>>>);
    impl FilePicker for Save {
        fn open(&self, _: &OpenRequest) -> Vec<std::path::PathBuf> {
            Vec::new()
        }
        fn save(&self, request: &SaveRequest) -> Option<std::path::PathBuf> {
            *self.1.lock().unwrap() = Some(request.file_name.clone());
            Some(self.0.clone())
        }
    }
    let mut h = H::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("out.guides");
    let asked = Arc::new(Mutex::new(None));
    h.resources
        .insert(SharedFilePicker::new(Save(file.clone(), asked.clone())));
    {
        let mut requests = bae_ui::PanelRequests::default();
        let pid = bae_ui::PanelId::new("composition");
        let mut cx = bae_ui::PanelContext::new(
            &pid,
            "Composition",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        assert!(crate::viewer::guides::handle(
            &bae_ui::Invocation::new("motion.view.export_guides"),
            &mut cx
        ));
    }
    let name = asked.lock().unwrap().clone().expect("a save panel");
    assert!(name.ends_with(".guides"), "{name}");
    let comp = h.session().lock().active_comp.clone().unwrap();
    let info = bae_motion::query::comp_info(&h.stage, &comp).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(crate::viewer::guides::parse_guides(&text, [info.width, info.height]).is_some());
}

/// AE: with Snap to Guides on, a dragged mask vertex snaps to a guide too.
#[test]
fn dragged_mask_vertices_snap_to_guides() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [320.0, 180.0]);
    h.run(
        "mask.create",
        json!({"layer": a, "kind": "rect", "position": [100.0, 50.0], "size": [100.0, 50.0]}),
    );
    let mask = h.children(&a.child("masks").unwrap())[0].clone();
    // The layer's top-left corner is at comp (220, 130).
    let v = h.bezier(&mask).vertices[2];
    let (x, y) = (v[0] + 220.0, v[1] + 130.0);
    let comp = h.comp.clone();
    h.run(
        "attr.set",
        json!({"path": comp, "attr": "guides", "value": {"type": "float_list", "value": [1.0, x + 30.0]}}),
    );
    tool_action(&h, "motion.view.snap_to_guides", json!({}));
    h.select(&[&a]);
    h.tools().lock().set(Tool::Selection);
    h.click(x, y, Modifiers::NONE);
    assert_eq!(h.viewer.select.vertices.indices, [2]);
    let r = h.drag((x, y), (x + 27.0, y + 5.0), Modifiers::NONE);
    h.apply(&r);
    let moved = h.bezier(&mask).vertices[2];
    assert!((moved[0] + 220.0 - (x + 30.0)).abs() < 1e-6, "{moved:?}");
    assert!((moved[1] + 130.0 - (y + 5.0)).abs() < 1e-6, "{moved:?}");
}
