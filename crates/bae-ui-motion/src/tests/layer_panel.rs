//! The Layer panel's time ruler: dragging an end trims the layer.

use super::Harness;
use crate::layer_panel::LayerPanel;
use bae_model::{PrimPath, Time, Value};
use bae_motion::query;
use egui::{Event, PointerButton, pos2};

#[test]
fn touch_pinch_zooms_the_layer_picture() {
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    h.session().lock().open_comp(&comp);
    h.session().lock().layer_panel = Some(solid);
    let mut panel = LayerPanel::new(None);
    h.frame("layer", &mut panel, Vec::new());
    for events in super::touch_pinch(pos2(640.0, 300.0)) {
        let requests = h.frame("layer", &mut panel, events);
        assert!(requests.invocations.is_empty());
    }
    assert!((panel.zoom.unwrap() - 1.5).abs() < 1e-3);
}

/// AE: Space plays the Layer panel in front, also from the timeline.
#[test]
fn the_layer_panel_plays_where_no_viewer_does() {
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    h.session().lock().open_comp(&comp);
    h.session().lock().layer_panel = Some(solid);
    let mut panel = LayerPanel::new(None);
    h.frame("layer", &mut panel, Vec::new());
    let info = query::comp_info(&h.stage, &comp).unwrap();
    h.session().lock().play(&info);
    let mut now = std::time::Instant::now();
    for _ in 0..12 {
        now += std::time::Duration::from_millis(40);
        h.session().lock().tick(now);
        h.frame("layer", &mut panel, Vec::new());
        h.session().lock().frame_presented(now);
    }
    let shown = info
        .frame_rate
        .time_to_frame(h.session().lock().time(&comp));
    assert!((9..=11).contains(&shown), "{shown}");
}

#[test]
fn dragging_an_end_of_the_layer_ruler_trims_the_layer() {
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    let mut panel = LayerPanel::new(None);
    h.frame("layer", &mut panel, Vec::new());
    let info = query::comp_info(&h.stage, &comp).unwrap();
    // The ruler is the 22 points above the 48-point bar (window 1280 × 800);
    // its track starts 10 points in.
    let y = 800.0 - 48.0 - 11.0;
    let (left, width) = (10.0, 1260.0);
    let at = |t: f64| left + (t / info.duration.as_seconds()) as f32 * width;
    let from = pos2(at(0.0), y);
    let to = pos2(at(info.duration.as_seconds() / 4.0), y);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.frame("layer", &mut panel, vec![Event::PointerMoved(from)]);
    h.frame("layer", &mut panel, vec![button(from, true)]);
    for i in 1..=4 {
        let p = from + (to - from) * (i as f32 / 4.0);
        h.frame("layer", &mut panel, vec![Event::PointerMoved(p)]);
    }
    let r = h.frame("layer", &mut panel, vec![button(to, false)]);
    assert_eq!(r.invocations.len(), 1, "one undo step: {:?}", r.invocations);
    h.apply(r);
    let t = query::layer_timing(&h.stage, &solid);
    let quarter = Time::from_seconds(info.duration.as_seconds() / 4.0);
    let frame = info.frame_duration().as_seconds();
    assert!(
        (t.in_point.as_seconds() - quarter.as_seconds()).abs() <= frame,
        "{:?}",
        t.in_point
    );
}

/// AE: the points of the effect the View menu names are in the Layer panel too,
/// where they are on the layer, whatever the composition does with it.
#[test]
fn the_shown_effect_is_dragged_by_its_points() {
    let mut h = Harness::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    let registries = crate::effects::EffectRegistries {
        defs: app.registry::<bae_model::EffectDef>(),
        infos: app.registry::<bae_effects::EffectInfo>(),
    };
    bae_motion::effect::register_effect_commands(&mut h.reg, registries.defs.clone());
    h.resources.insert(registries);
    let (comp, solid, _shape) = h.comp_with_layers();
    let turned = [
        ("three_d", Value::Bool(true)),
        ("transform:rotation_y", Value::Float(50.0)),
    ];
    for (attr, value) in turned {
        h.run(
            "attr.set",
            serde_json::json!({"path": solid, "attr": attr, "value": value}),
        );
    }
    let out = h.run(
        "effect.apply",
        serde_json::json!({"layers": [solid], "match_name": "ADBE Ramp"}),
    );
    let fx = PrimPath::new(out["effects"][0].as_str().unwrap()).unwrap();
    let start = bae_model::effect::param_attr(1);
    h.run(
        "attr.set",
        serde_json::json!({"path": fx, "attr": start, "value": {"type": "vec2", "value": [100.0, 50.0]}}),
    );
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    crate::tools::shared(&h.resources)
        .lock()
        .set(crate::tools::Tool::Selection);
    let mut panel = LayerPanel::new(None);
    // The 640 × 360 layer at 100 % in the middle of what the ruler and the bar
    // leave of 1280 × 800.
    let at = |x: f32, y: f32| pos2(320.0 + x, 185.0 + y);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let drag = |h: &mut Harness, panel: &mut LayerPanel| {
        h.frame("layer", panel, vec![Event::PointerMoved(at(100.0, 50.0))]);
        h.frame("layer", panel, vec![button(at(100.0, 50.0), true)]);
        for x in [120.0, 160.0, 200.0] {
            h.frame("layer", panel, vec![Event::PointerMoved(at(x, 80.0))]);
        }
        let r = h.frame("layer", panel, vec![button(at(200.0, 80.0), false)]);
        let steps = r.invocations.len();
        h.apply(r);
        steps
    };
    assert_eq!(drag(&mut h, &mut panel), 0, "the View menu names none");
    panel.show = crate::layer_panel::Show::Effect(0);
    assert_eq!(drag(&mut h, &mut panel), 1, "one undo step");
    let value = h.stage.prim(&fx).unwrap().value(&start).cloned();
    let Some(Value::Vec2([x, y])) = value else {
        panic!("{value:?}");
    };
    assert!((x - 200.0).abs() < 0.5 && (y - 80.0).abs() < 0.5, "{x} {y}");
}

/// A picture that is made in the background, as every one of a comp with an AE
/// plug-in, is made again when the View menu names another effect, though nothing
/// in the project changed.
#[test]
fn another_view_is_another_picture_in_the_background_too() {
    use std::sync::Arc;
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = Harness::new();
    let registry = Arc::new(bae_gpu::ViewportTextureRegistry::new());
    h.resources.insert(gpu);
    h.resources.insert(registry.clone());
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let definitions = app.build().registry::<bae_model::EffectDef>();
    bae_motion::effect::register_effect_commands(&mut h.reg, definitions);
    let (comp, solid, _shape) = h.comp_with_layers();
    h.run(
        "effect.apply",
        serde_json::json!({"layers": [solid], "match_name": "ADBE Invert"}),
    );
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    let mut panel = LayerPanel::new(None);
    let draw = |panel: &mut LayerPanel| {
        for slot in registry.snapshot() {
            if slot.texture.is_some() && slot.display_handle.is_none() {
                registry.set_display_handle(slot.id, Some(slot.id.raw()));
            }
        }
        if let Some(gpu) = &mut panel.gpu {
            // (So long that it does not wait for it.)
            gpu.slower = std::time::Duration::from_millis(400);
        }
        h.frame("layer", panel, Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(4));
        panel.gpu.as_ref().unwrap().live_frames()
    };
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let deadline = crate::tests::hang_deadline();
    let in_time = || assert!(std::time::Instant::now() < deadline, "it never came");
    // One it makes itself tells how long they take: from then on they are made in
    // the background.
    let mut at = 0;
    while draw(&mut panel) == 0 {
        in_time();
        at = (at + 1) % 10;
        let time = info.frame_rate.frame_to_time(at);
        h.session().lock().set_time(&info, time);
    }
    // Until the last one it asked for is there.
    let (mut made, mut same) = (0, 0);
    while same < 50 {
        in_time();
        let now = draw(&mut panel);
        same = if now == made { same + 1 } else { 0 };
        made = now;
    }
    panel.show = crate::layer_panel::Show::Effect(0);
    while draw(&mut panel) == made {
        in_time();
    }
}

/// A mouse-wheel notch over the picture zooms in by AE's step (×9/8).
#[test]
fn the_wheel_zooms_the_layer_picture() {
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    let mut panel = LayerPanel::new(None);
    h.frame("layer", &mut panel, Vec::new());
    assert_eq!(panel.zoom, None, "Fit");
    let at = pos2(640.0, 300.0);
    h.frame("layer", &mut panel, vec![Event::PointerMoved(at)]);
    h.frame(
        "layer",
        &mut panel,
        vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
        }],
    );
    // The 640 × 360 solid fits at 100 % (the window is larger).
    let zoom = panel.zoom.expect("zoomed");
    assert!((zoom - 9.0 / 8.0).abs() < 1e-3, "{zoom}");
    // / (Zoom to 100%): back to 100 %.
    use bae_ui::Panel as _;
    let pid = bae_ui::PanelId::new("layer");
    let mut requests = bae_ui::PanelRequests::default();
    let mut cx = bae_ui::PanelContext::new(
        &pid,
        "Layer",
        &h.stage,
        &h.author,
        &h.resources,
        &mut requests,
    );
    let zoom_100 = bae_ui::Invocation::new(crate::viewer::ZOOM_100);
    assert!(panel.on_action(&zoom_100, &mut cx));
    assert_eq!(panel.zoom, Some(1.0));
}

/// Over a track point's regions and under a painting tool the wheel still
/// zooms, and a middle drag and Space with a drag still pan; a plain drag
/// moves the point.
#[test]
fn the_picture_zooms_and_pans_under_track_points_and_tools() {
    use crate::tools::Tool;
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    h.resources.insert(crate::tools::SharedTools::default());
    let track = h.run(
        "tracker.create",
        serde_json::json!({"layer": solid, "center": [320.0, 180.0]}),
    );
    let track = bae_model::PrimPath::new(track.as_str().unwrap()).unwrap();
    crate::tracker::show_for_test(&mut h.resources, track);
    let button = |pos, button, pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let key = |pressed| Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    for tool in [
        Tool::Selection,
        Tool::Brush,
        Tool::RotoBrush,
        Tool::PuppetPosition,
    ] {
        crate::tools::shared(&h.resources).lock().set(tool);
        let mut panel = LayerPanel::new(None);
        h.frame("layer", &mut panel, Vec::new());
        // The middle of the picture, where the point is, beside its cross.
        let area = pos2(640.0, (800.0 - 48.0 - 22.0) / 2.0);
        let at = area + egui::vec2(6.0, 0.0);
        h.frame("layer", &mut panel, vec![Event::PointerMoved(at)]);
        h.frame("layer", &mut panel, Vec::new());
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
        };
        h.frame("layer", &mut panel, vec![wheel]);
        let zoom = panel.zoom.expect("the wheel zoomed");
        assert!((zoom - 9.0 / 8.0).abs() < 1e-3, "{tool:?}: {zoom}");
        let drag = |h: &Harness, panel: &mut LayerPanel, which| {
            let to = at + egui::vec2(40.0, 24.0);
            let before = panel.pan;
            let mut sent = Vec::new();
            for events in [
                vec![Event::PointerMoved(at)],
                vec![button(at, which, true)],
                vec![Event::PointerMoved(at + egui::vec2(20.0, 12.0))],
                vec![Event::PointerMoved(to)],
                vec![button(to, which, false)],
                Vec::new(),
            ] {
                sent.extend(h.frame("layer", panel, events).invocations);
            }
            (panel.pan - before, sent)
        };
        let (pan, sent) = drag(&h, &mut panel, PointerButton::Middle);
        assert!(
            (pan - egui::vec2(40.0, 24.0)).length() < 0.5,
            "{tool:?}: {pan:?}"
        );
        assert!(sent.is_empty(), "{tool:?}: {sent:?}");
        h.frame("layer", &mut panel, vec![key(true)]);
        let (pan, sent) = drag(&h, &mut panel, PointerButton::Primary);
        assert!(
            (pan - egui::vec2(40.0, 24.0)).length() < 0.5,
            "{tool:?}: {pan:?}"
        );
        assert!(sent.is_empty(), "{tool:?}: {sent:?}");
        h.frame("layer", &mut panel, vec![key(false)]);
        if tool == Tool::Selection {
            panel.pan = egui::Vec2::ZERO;
            panel.zoom = Some(1.0);
            let (pan, sent) = drag(&h, &mut panel, PointerButton::Primary);
            assert_eq!(pan, egui::Vec2::ZERO);
            assert_eq!(sent.len(), 1, "one undo step: {sent:?}");
            let edits = sent[0].params["edits"].as_array().unwrap();
            assert_eq!(edits[0]["attr"], "feature_center");
            assert_eq!(
                edits[0]["value"]["value"],
                serde_json::json!([360.0, 204.0])
            );
        }
    }
}

/// Choose Grid and Guide Options in the Layer viewer: View ▸ Show Rulers acts
/// on the focused Layer viewer (the Composition viewer keeps its own), and a
/// guide dragged out of its top ruler belongs to the layer's source item.
#[test]
fn layer_viewer_rulers_and_guides_belong_to_the_source() {
    use bae_ui::{Invocation, PanelContext, PanelId, PanelRequests};
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    let mut panel = LayerPanel::new(None);
    h.frame("layer", &mut panel, Vec::new());
    let pid = PanelId::new("layer");
    let mut requests = PanelRequests::default();
    {
        let mut cx = PanelContext::new(
            &pid,
            "Layer",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        cx.focused_panel = Some(&pid);
        assert!(crate::viewer::guides::handle(
            &Invocation::new("motion.view.show_rulers"),
            &mut cx
        ));
    }
    {
        let s = h.session();
        let s = s.lock();
        assert!(s.source_views["layer"].options.rulers);
        assert!(!s.view_options.rulers, "the Composition viewer's own");
    }
    h.frame("layer", &mut panel, Vec::new());
    // Out of the top ruler (16 points high) into the picture.
    let from = pos2(640.0, 8.0);
    let to = pos2(640.0, 300.0);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.frame("layer", &mut panel, vec![Event::PointerMoved(from)]);
    h.frame("layer", &mut panel, vec![button(from, true)]);
    for i in 1..=4 {
        let p = from + (to - from) * (i as f32 / 4.0);
        h.frame("layer", &mut panel, vec![Event::PointerMoved(p)]);
    }
    let r = h.frame("layer", &mut panel, vec![button(to, false)]);
    assert_eq!(r.invocations.len(), 1, "one undo step: {:?}", r.invocations);
    h.apply(r);
    let source = h
        .stage
        .prim(&solid)
        .and_then(|v| v.value("source").and_then(|v| v.as_prim_ref()).cloned())
        .expect("a solid has a source item");
    let guides = crate::viewer::guides::guides_of(&h.stage, &source);
    assert_eq!(guides.len(), 1, "{guides:?}");
    assert!(!guides[0].vertical);
    assert!(crate::viewer::guides::guides_of(&h.stage, &comp).is_empty());
}

/// Object Matte (Roto Brush): Cmd/Ctrl-drag in the Layer panel sets the brush
/// size from where the drag started (AE) and draws no stroke; a plain drag
/// then draws a foreground stroke, one `roto.stroke`.
#[test]
fn command_drag_sizes_the_object_matte_brush() {
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    h.resources.insert(crate::tools::SharedTools::default());
    crate::tools::shared(&h.resources)
        .lock()
        .set(crate::tools::Tool::RotoBrush);
    let mut panel = LayerPanel::new(None);
    h.frame("layer", &mut panel, Vec::new());
    let drag = |h: &mut Harness, panel: &mut LayerPanel, modifiers: egui::Modifiers| {
        let (from, to) = (pos2(640.0, 300.0), pos2(690.0, 300.0));
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        h.frame("layer", panel, vec![Event::PointerMoved(from)]);
        let mut all = Vec::new();
        h.frame_mods("layer", panel, vec![button(from, true)], modifiers);
        for i in 1..=5 {
            let p = from + (to - from) * (i as f32 / 5.0);
            let r = h.frame_mods("layer", panel, vec![Event::PointerMoved(p)], modifiers);
            all.extend(r.invocations);
        }
        let r = h.frame_mods("layer", panel, vec![button(to, false)], modifiers);
        all.extend(r.invocations);
        all
    };
    let sized = drag(&mut h, &mut panel, egui::Modifiers::COMMAND);
    assert!(sized.is_empty(), "no stroke: {sized:?}");
    let d = crate::tools::shared(&h.resources)
        .lock()
        .options
        .paint
        .diameter;
    // 50 points at 100 %: a 100 px brush.
    assert!((d - 100.0).abs() < 2.0, "{d}");
    let stroke = drag(&mut h, &mut panel, egui::Modifiers::NONE);
    assert_eq!(
        stroke.iter().filter(|i| i.id == "roto.stroke").count(),
        1,
        "{stroke:?}"
    );
}

/// Object Matte's views in the Layer panel: Alt/Option+5 and 6 toggle Alpha
/// Boundary (the default) and Alpha Overlay, Alt/Option+4 the alpha, and
/// Alt/Option+X Refine Edge X-ray; each shortcut is bound in the Layer panel.
#[test]
fn layer_panel_shortcuts_toggle_the_object_matte_views() {
    use crate::layer_panel::roto::MatteMode;
    use bae_ui::Panel as _;
    let h = Harness::new();
    let mut panel = LayerPanel::new(None);
    let pid = bae_ui::PanelId::new("layer");
    let mut requests = bae_ui::PanelRequests::default();
    let mut cx = bae_ui::PanelContext::new(
        &pid,
        "Layer",
        &h.stage,
        &h.author,
        &h.resources,
        &mut requests,
    );
    let channel = |c: &str| {
        bae_ui::Invocation::with_params(
            crate::viewer::display::SHOW_CHANNEL,
            serde_json::json!({"channel": c, "colorize": false}),
        )
    };
    assert_eq!(panel.roto.view.mode, MatteMode::Boundary, "AE's default");
    assert!(panel.on_action(&channel("alpha_overlay"), &mut cx));
    assert_eq!(panel.roto.view.mode, MatteMode::Overlay);
    assert!(panel.on_action(&channel("alpha_overlay"), &mut cx));
    assert_eq!(panel.roto.view.mode, MatteMode::Matte, "toggled off");
    assert!(panel.on_action(&channel("alpha"), &mut cx));
    assert_eq!(panel.roto.view.mode, MatteMode::Alpha);
    assert!(
        !panel.on_action(&channel("red"), &mut cx),
        "the comp viewer's"
    );
    let xray = bae_ui::Invocation::new(crate::viewer::display::XRAY);
    assert!(panel.on_action(&xray, &mut cx));
    assert!(panel.roto.view.xray);
    let keymap = bae_ui::Keymap::new("ae", crate::tools::bindings());
    for (chord, want) in [("Alt+5", "alpha_boundary"), ("Alt+X", "")] {
        let chord = bae_ui::Chord::parse(chord).unwrap();
        let b = keymap
            .lookup(&chord, Some("layer"))
            .expect("bound in the Layer panel");
        assert_eq!(
            b.params
                .get("channel")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            want
        );
    }
}

/// J / K in the Layer panel also stop at the Object Matte span's start, end
/// and base frames (AE), here half a second and one second in.
#[test]
fn j_and_k_stop_at_the_object_matte_span_in_the_layer_panel() {
    use bae_ui::Panel as _;
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    let mut panel = LayerPanel::new(None);
    let half = Time::from_seconds(0.5);
    panel.roto.stops = vec![Time::from_seconds(1.0), half];
    let pid = bae_ui::PanelId::new("layer");
    let mut requests = bae_ui::PanelRequests::default();
    let mut cx = bae_ui::PanelContext::new(
        &pid,
        "Layer",
        &h.stage,
        &h.author,
        &h.resources,
        &mut requests,
    );
    let key = |id| bae_ui::Invocation::new(id);
    assert!(panel.on_action(&key(crate::actions::ids::NEXT_KEY), &mut cx));
    assert_eq!(h.session().lock().time(&comp), half);
    assert!(panel.on_action(&key(crate::actions::ids::NEXT_KEY), &mut cx));
    assert_eq!(h.session().lock().time(&comp), Time::from_seconds(1.0));
    assert!(panel.on_action(&key(crate::actions::ids::PREV_KEY), &mut cx));
    assert_eq!(h.session().lock().time(&comp), half);
    // Without the span, J / K are the global commands'.
    panel.roto.stops.clear();
    assert!(!panel.on_action(&key(crate::actions::ids::NEXT_KEY), &mut cx));
}

fn roto_layer() -> (
    Harness,
    bae_model::PrimPath,
    bae_model::PrimPath,
    query::CompInfo,
) {
    let mut h = Harness::new();
    let mut modules = bae_app::AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    bae_motion::effect::register_effect_commands(&mut h.reg, modules.build().registry());
    let (comp, layer, _) = h.comp_with_layers();
    h.resources.insert(crate::tools::SharedTools::default());
    crate::tools::shared(&h.resources)
        .lock()
        .set(crate::tools::Tool::RotoBrush);
    let info = query::comp_info(&h.stage, &comp).unwrap();
    h.session().lock().layer_panel = Some(layer.clone());
    let at = Time(info.frame_duration().0 * 4);
    h.session().lock().set_time(&info, at);
    let fx = h.run(
        "roto.stroke",
        serde_json::json!({
            "layer": layer, "time": at, "points": [[100.,100.]], "radius": 6., "background": false
        }),
    );
    (h, layer, serde_json::from_value(fx).unwrap(), info)
}

/// A press where nothing can be drawn says why, at once and in the panel: a
/// background stroke before any foreground, a locked layer, a time the layer
/// does not show at.
#[test]
fn a_press_that_draws_nothing_says_why() {
    let (mut h, layer, _, info) = roto_layer();
    let other = h.comp_with_layers().1;
    let comp = query::owning_comp(&h.stage, &other).unwrap();
    let mut panel = LayerPanel::new(None);
    let press = |h: &mut Harness, panel: &mut LayerPanel, modifiers: egui::Modifiers| {
        let button = |pressed| Event::PointerButton {
            pos: pos2(640.0, 300.0),
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        let moved = vec![Event::PointerMoved(pos2(640.0, 300.0))];
        h.frame_mods("layer", panel, moved, modifiers);
        let mut ids = Vec::new();
        for pressed in [true, false] {
            let r = h.frame_mods("layer", panel, vec![button(pressed)], modifiers);
            ids.extend(r.invocations.into_iter().map(|i| i.id));
        }
        ids
    };
    // Another comp's layer, without a matte yet: Alt first.
    h.session().lock().open_comp(&info.path);
    h.session().lock().layer_panel = Some(other.clone());
    let sent = press(&mut h, &mut panel, egui::Modifiers::ALT);
    assert!(sent.is_empty(), "{sent:?}");
    let why = panel.roto.refused().expect("no reason").to_owned();
    assert!(why.starts_with("Mark foreground first"), "{why}");
    // The panel shows that layer although its comp was not the active one, and
    // pressing in it makes it so.
    assert_eq!(h.session().lock().active_comp.as_ref(), Some(&comp));
    let sent = press(&mut h, &mut panel, egui::Modifiers::NONE);
    assert_eq!(sent, ["roto.stroke"]);
    assert_eq!(panel.roto.refused(), None, "a stroke clears it");

    h.session().lock().layer_panel = Some(layer.clone());
    h.run(
        "attr.set",
        serde_json::json!({"path": layer, "attr": "locked", "value": {"type": "bool", "value": true}}),
    );
    let sent = press(&mut h, &mut panel, egui::Modifiers::NONE);
    assert!(sent.is_empty(), "{sent:?}");
    let why = panel.roto.refused().expect("no reason").to_owned();
    assert!(why.contains("is locked"), "{why}");
    h.stage.undo(&h.author).unwrap();

    let out = Time(info.frame_duration().0 * 2);
    h.run(
        "layer.trim",
        serde_json::json!({"layers": [layer], "out_point": out}),
    );
    let sent = press(&mut h, &mut panel, egui::Modifiers::NONE);
    assert!(sent.is_empty(), "{sent:?}");
    let why = panel.roto.refused().expect("no reason").to_owned();
    assert!(why.contains("does not show at the current time"), "{why}");
}

/// A quick bent stroke whose press, way and release come together, as they do
/// while a frame takes long: it is drawn, with its bend.
#[test]
fn a_quick_stroke_in_a_slow_frame_is_drawn_with_its_bend() {
    let (h, ..) = roto_layer();
    bae_ui::clicks::split_passes(&h.ctx);
    let mut panel = LayerPanel::new(None);
    let way = [(600., 300.), (640., 270.), (680., 300.), (640., 340.)].map(|(x, y)| pos2(x, y));
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.frame("layer", &mut panel, vec![Event::PointerMoved(way[0])]);
    let mut events = vec![button(way[0], true)];
    events.extend(way[1..].iter().map(|p| Event::PointerMoved(*p)));
    events.push(button(way[3], false));
    let mut strokes = Vec::new();
    for _ in 0..5 {
        let r = h.frame("layer", &mut panel, std::mem::take(&mut events));
        strokes.extend(r.invocations.into_iter().filter(|i| i.id == "roto.stroke"));
    }
    assert_eq!(strokes.len(), 1, "{strokes:?}");
    let points = strokes[0].params["points"].as_array().unwrap();
    assert_eq!(points.len(), way.len(), "{points:?}");
}

fn write_matte(matte: &std::path::Path) {
    let file = std::fs::File::create(matte).unwrap();
    let mut encoder = png::Encoder::new(file, 16, 16);
    encoder.set_color(png::ColorType::Rgb);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255; 16 * 16 * 3])
        .unwrap();
}

#[test]
fn roto_spans_roundtrip_with_undo_and_frozen_strokes_stay_locked() {
    use bae_model::{Project, Stage, Value, effect::param_attr};
    use bae_vision::{FROZEN, SPAN, STROKE_MODES, STROKES, spans};
    use serde_json::json;
    let (mut h, layer, fx, info) = roto_layer();
    let t = |i: i64| Time(info.frame_duration().0 * i);
    let read = |stage: &Stage| {
        let effect = stage.prim(&fx).unwrap();
        spans(
            effect.value(&param_attr(SPAN)),
            effect.value(&param_attr(STROKES)),
        )
    };
    let stroke = |i| {
        json!({
            "layer": layer, "time": t(i), "points": [[80.,40.]], "radius": 4.,
            "background": false, "manual": true
        })
    };
    h.run("roto.stroke", stroke(6));
    h.run(
        "roto.span",
        json!({"effect":fx,"base":t(4),"range":[t(2),t(7)]}),
    );
    let a = read(&h.stage);
    assert_eq!((a[0].start, a[0].base, a[0].end), (t(2), t(4), t(7)));
    assert!(a[0].reaches(t(6), t(7)) && !a[0].reaches(t(6), t(5)));
    h.run("roto.stroke", stroke(10));
    let b = read(&h.stage);
    assert_eq!(b.len(), 2);
    assert_eq!(b[1].start, t(8));
    assert_eq!(b[1].base, t(10));
    assert!(!b[1].reaches(t(4), t(8)));
    h.run("roto.span", json!({"effect":fx,"base":t(4)}));
    assert_eq!(read(&h.stage), b[1..]);
    h.stage.undo(&h.author).unwrap();
    assert_eq!(read(&h.stage), b);
    let mut split = stroke(3);
    split["new_base"] = json!(true);
    h.run("roto.stroke", split);
    assert_eq!(read(&h.stage).len(), 3);
    h.stage.undo(&h.author).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let matte = dir.path().join("matte.png");
    write_matte(&matte);
    h.run(
        "roto.freeze",
        json!({"effect":fx,"file":{"path":matte},"duration":info.duration}),
    );
    let path = dir.path().join("roto.bae");
    Project::from_stage(h.stage).save_as(&path).unwrap();
    h.stage = Project::open(path).unwrap().stage;
    assert_eq!(read(&h.stage), b);
    let prim = h.stage.prim(&fx).unwrap();
    assert_eq!(
        prim.value(&param_attr(STROKE_MODES)),
        Some(&Value::FloatList(vec![0., 1., 1.]))
    );
    assert!(
        prim.value(&param_attr(FROZEN))
            .and_then(Value::as_prim_ref)
            .is_some()
    );
    for (cmd, params) in [
        ("roto.stroke", stroke(2)),
        ("roto.span", json!({"effect":fx,"base":t(4)})),
    ] {
        assert!(h.reg.execute(&mut h.stage, &h.author, cmd, params).is_err());
    }
    // The unfreeze toggle survives reopening with the Selection tool.
    crate::tools::shared(&h.resources)
        .lock()
        .set(crate::tools::Tool::Selection);
    let mut panel = LayerPanel::new(None);
    h.frame("layer", &mut panel, vec![]);
    let labels = h.labels("layer", &mut panel);
    assert!(labels.iter().any(|l| l == "Unfreeze"), "{labels:?}");
    h.run("roto.freeze", json!({"effect":fx}));
    assert_eq!(read(&h.stage), b);
    h.stage.undo(&h.author).unwrap();
    assert!(
        h.reg
            .execute(&mut h.stage, &h.author, "roto.stroke", stroke(2))
            .is_err()
    );
}

#[test]
fn roto_span_handles_and_play_stop_follow_comp_frames() {
    use bae_ui::Invocation;
    let (mut h, _, fx, info) = roto_layer();
    let mut panel = LayerPanel::new(None);
    let dt = info.frame_duration().0;
    let t = |i: i64| Time(dt * i);
    let now = || h.session().lock().time(&info.path);
    h.frame("layer", &mut panel, vec![]);
    h.action(&mut panel, Invocation::new(crate::actions::ids::PLAY));
    for _ in 0..3 {
        h.frame("layer", &mut panel, vec![]);
    }
    assert_eq!(now(), t(6));
    h.action(&mut panel, Invocation::new(crate::actions::ids::PLAY));
    h.frame("layer", &mut panel, vec![]);
    assert_eq!(now(), t(6));
    h.action(
        &mut panel,
        Invocation::with_params(
            crate::paint_panels::ids::STEP,
            serde_json::json!({"frames":-1}),
        ),
    );
    assert_eq!(now(), t(5));
    let at = |t: Time| pos2(10. + 1260. * t.0 as f32 / info.duration.0 as f32, 744.);
    let from = at(info.duration - Time(dt));
    let to = at(t(8));
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.frame(
        "layer",
        &mut panel,
        vec![Event::PointerMoved(from), button(from, true)],
    );
    h.frame("layer", &mut panel, vec![Event::PointerMoved(to)]);
    let result = h.frame("layer", &mut panel, vec![button(to, false)]);
    assert_eq!(result.invocations.len(), 1);
    h.apply(result);
    let prim = h.stage.prim(&fx).unwrap();
    assert_eq!(
        bae_vision::spans(prim.value("param:50001"), prim.value("param:0000"))[0].end,
        t(8)
    );
}

#[test]
fn roto_cancel_on_last_frame_drops_output_and_unlocks_canvas() {
    use bae_ui::{DialogHost, PanelContext, PanelId, PanelRequests};
    let (mut h, _, fx, _) = roto_layer();
    let jobs = crate::vision_bake::Jobs::default();
    h.resources.insert(jobs.clone());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_owned();
    let stop = jobs.queued_freeze(fx.clone(), &h.stage, dir);
    let mut panel = LayerPanel::new(None);
    let click = |p: &mut LayerPanel| {
        let pos = pos2(550., 300.);
        let button = |pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        h.frame("layer", p, vec![Event::PointerMoved(pos)]);
        h.frame("layer", p, vec![button(true)]);
        h.frame("layer", p, vec![button(false)]).invocations
    };
    assert!(jobs.freezing(&fx));
    assert!(click(&mut panel).is_empty());
    let mut requests = PanelRequests::default();
    let id = PanelId::new("dialog");
    let mut cx = PanelContext::new(&id, "", &h.stage, &h.author, &h.resources, &mut requests);
    let raw = egui::RawInput {
        events: vec![super::key(egui::Key::Escape)],
        ..Default::default()
    };
    let mut out = h.ctx.run_ui(raw, |ui| jobs.ui(ui.ctx(), &mut cx));
    out.textures_delta.clear();
    assert!(requests.invocations.is_empty());
    assert!(stop.load(std::sync::atomic::Ordering::Acquire));
    assert!(!path.exists() && !jobs.freezing(&fx));
    h.frame("layer", &mut panel, vec![]);
    let edits = click(&mut panel);
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].id, "roto.stroke");
}

#[test]
fn roto_freeze_accepts_unrelated_edits_but_rejects_changed_strokes() {
    use crate::vision_bake::{self, Jobs};
    use bae_model::{AuthorId, Value, effect::param_attr};
    use bae_ui::{DialogHost, PanelContext, PanelId, PanelRequests};
    use serde_json::json;
    let (mut h, layer, fx, info) = roto_layer();
    let other = query::comp_layers(&h.stage, &info.path)
        .into_iter()
        .find(|p| p != &layer)
        .unwrap();
    let peer = AuthorId::new("user:peer").unwrap();
    let jobs = Jobs::default();
    h.resources.insert(jobs.clone());
    let root = tempfile::tempdir().unwrap();
    let poll = |h: &Harness| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("dialog");
        let mut cx = PanelContext::new(&id, "", &h.stage, &h.author, &h.resources, &mut requests);
        let mut out = h
            .ctx
            .run_ui(Default::default(), |ui| jobs.ui(ui.ctx(), &mut cx));
        out.textures_delta.clear();
        requests
    };

    // Make peer edits between taking the snapshot and importing the last
    // frame. Neither the other layer nor a downstream effect feeds Roto.
    let dir = tempfile::tempdir_in(root.path()).unwrap();
    write_matte(&dir.path().join("frame.png"));
    jobs.queued_freeze(fx.clone(), &h.stage, dir);
    h.reg
        .execute(
            &mut h.stage,
            &peer,
            "attr.set",
            json!({
                "path":other, "attr":"transform:opacity", "value":Value::Float(25.)
            }),
        )
        .unwrap();
    let blur = h.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Gaussian Blur 2"}),
    )["effects"][0]
        .clone();
    let requests = poll(&h);
    assert_eq!(vision_bake::last_failure(&h.resources), None);
    assert_eq!(requests.invocations.len(), 1);
    assert_eq!(requests.invocations[0].id, "roto.freeze");
    h.apply(requests);
    let frozen = param_attr(bae_vision::FROZEN);
    assert!(
        h.stage
            .prim(&fx)
            .unwrap()
            .value(&frozen)
            .and_then(Value::as_prim_ref)
            .is_some()
    );
    h.run("roto.freeze", json!({"effect":fx}));

    // Each new snapshot includes the preceding edit. Moving the blur
    // above Roto makes changes to its parameters relevant from then on.
    let source = h
        .stage
        .prim(&layer)
        .unwrap()
        .value("source")
        .unwrap()
        .as_prim_ref()
        .unwrap()
        .clone();
    let t = |i| Time(i * info.frame_duration().0);
    let set = |path: &bae_model::PrimPath, attr: &str, value: Value| json!({"path": path, "attr": attr, "value": value});
    for (command, edit) in [
        (
            "roto.stroke",
            json!({
                "layer": layer, "time": t(4), "points": [[70., 100.]], "radius": 6., "background": true
            }),
        ),
        (
            "roto.span",
            json!({"effect":fx, "base":t(4), "range":[t(1),t(8)]}),
        ),
        ("attr.set", set(&fx, "param:0004", Value::Float(38.))),
        (
            "attr.set",
            set(&source, "solid_color", Value::Color([0., 0., 1., 1.])),
        ),
        ("attr.set", set(&layer, "stretch", Value::Float(75.))),
        ("effect.reorder", json!({"effects":[blur], "index":0})),
        (
            "attr.set",
            json!({"path":blur, "attr":"param:0001", "value":Value::Float(12.)}),
        ),
    ] {
        let dir = tempfile::tempdir_in(root.path()).unwrap();
        let path = dir.path().to_owned();
        jobs.queued_freeze(fx.clone(), &h.stage, dir);
        h.reg
            .execute(&mut h.stage, &peer, command, edit.clone())
            .unwrap();
        assert!(poll(&h).invocations.is_empty(), "{command} {edit}");
        assert!(
            matches!(jobs.status(&fx), Some(vision_bake::Status::Failed(message))
            if message == bae_ui::tr("Object Matte changed during freezing. Freeze again."))
        );
        assert!(!path.exists());
        assert_eq!(
            h.stage.prim(&fx).unwrap().value(&frozen),
            Some(&Value::Bool(false))
        );
    }
}

#[test]
fn roto_gpu_freeze_finishes_inclusive_range_and_keeps_the_seed() {
    use crate::vision_bake::{self, Jobs, Mode};
    use bae_ui::{DialogHost, PanelContext, PanelId, PanelRequests};
    use std::time::{Duration, Instant};
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let (mut h, layer, fx, info) = roto_layer();
    let mut builder = bae_app::AppBuilder::new();
    builder.add_module(bae_effects::EffectsModule);
    vision_bake::register(&mut builder);
    let mut app = builder.build();
    app.get_registry::<dyn bae_gpu::WarmUp>()
        .unwrap()
        .get("vision.sequence")
        .unwrap()
        .run(&gpu)
        .unwrap();
    let effects = app.registry::<dyn bae_render::Effect>();
    app.insert_resource(crate::gpu_preview::PreviewEffects(effects));
    let dir = tempfile::tempdir().unwrap();
    let project = bae_ui::files::ProjectFile::default();
    project.set(Some(dir.path().join("freeze.bae")));
    app.insert_resource(project);
    let jobs = app.resources().get::<Jobs>().unwrap();
    let dt = info.frame_duration().0;
    let range = [Time(3 * dt), Time(5 * dt)];
    h.run(
        "roto.span",
        serde_json::json!({"effect":fx,"base":Time(4*dt),"range":range}),
    );
    let mut requests = PanelRequests::default();
    let id = PanelId::new("dialog");
    let mut cx = PanelContext::new(&id, "", &h.stage, &h.author, app.resources(), &mut requests);
    vision_bake::start(&cx, &h.ctx, layer, Mode::Freeze(fx.clone()), range).unwrap();
    let deadline = crate::tests::hang_deadline();
    while jobs.freezing(&fx) {
        assert!(Instant::now() < deadline);
        let mut out = h
            .ctx
            .run_ui(Default::default(), |ui| jobs.ui(ui.ctx(), &mut cx));
        out.textures_delta.clear();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(vision_bake::last_failure(app.resources()), None);
    assert_eq!(requests.invocations.len(), 1);
    assert_eq!(requests.invocations[0].id, "roto.freeze");
    assert_eq!(requests.invocations[0].params["duration"], 3 * dt);
    h.apply(requests);
    assert!(
        h.stage
            .prim(&fx)
            .unwrap()
            .value("param:50002")
            .and_then(bae_model::Value::as_prim_ref)
            .is_some()
    );
    h.run("roto.freeze", serde_json::json!({"effect":fx}));
    let prim = h.stage.prim(&fx).unwrap();
    assert_eq!(bae_vision::segments(prim.value("param:0000")).len(), 1);
    assert_eq!(
        prim.value("param:50002"),
        Some(&bae_model::Value::Bool(false))
    );
}

/// AE: the masks are drawn and their points moved in the Layer panel, on the layer
/// it shows, selected or not, and where they are on the layer, however it is turned
/// in its composition.
#[test]
fn masks_are_made_and_changed_in_the_layer_panel() {
    use crate::tools::Tool;
    let mut h = Harness::new();
    h.resources.insert(crate::tools::SharedTools::default());
    let (comp, solid, shape) = h.comp_with_layers();
    h.run(
        "attr.set",
        serde_json::json!({"path": solid, "attr": "transform:rotation", "value": Value::Float(30.0)}),
    );
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
        s.selected_layers = vec![shape.clone()];
    }
    let mut panel = LayerPanel::new(None);
    h.frame("layer", &mut panel, Vec::new());
    assert_eq!(
        panel.show,
        crate::layer_panel::Show::Masks,
        "as AE opens it"
    );
    let tool = |h: &Harness, tool| crate::tools::shared(&h.resources).lock().set(tool);
    // The layer at 100 % (`the_shown_effect_is_dragged_by_its_points`).
    let at = |[x, y]: [f32; 2]| pos2(320.0 + x, 185.0 + y);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    // A drag and how many undo steps came of it.
    let drag = |h: &mut Harness, panel: &mut LayerPanel, from, to: [f32; 2]| {
        h.frame("layer", panel, vec![Event::PointerMoved(at(from))]);
        h.frame("layer", panel, vec![button(at(from), true)]);
        for part in [0.5, 1.0] {
            let to = [0, 1].map(|i| from[i] + (to[i] - from[i]) * part);
            h.frame("layer", panel, vec![Event::PointerMoved(at(to))]);
        }
        let r = h.frame("layer", panel, vec![button(at(to), false)]);
        let steps = r.invocations.len();
        h.apply(r);
        h.frame("layer", panel, Vec::new());
        steps
    };
    let masks = |h: &Harness| h.stage.children(&solid.child("masks").unwrap());
    let points = |h: &Harness, mask: &PrimPath| {
        let path = h.stage.prim(mask).unwrap();
        let Some(Value::Bezier(path)) = path.value("path").cloned() else {
            panic!("{mask} has no path")
        };
        path.vertices.clone()
    };
    let near = |points: &[[f64; 2]], [x, y]: [f64; 2]| {
        let mut all = points.iter();
        all.any(|p| (p[0] - x).abs() < 1.0 && (p[1] - y).abs() < 1.0)
    };

    tool(&h, Tool::Rectangle);
    assert_eq!(drag(&mut h, &mut panel, [100.0, 60.0], [300.0, 200.0]), 1);
    let [mask] = &masks(&h)[..] else {
        panic!("one mask on the layer shown: {:?}", masks(&h))
    };
    let drawn = points(&h, mask);
    for corner in [[100.0, 60.0], [300.0, 60.0], [300.0, 200.0], [100.0, 200.0]] {
        assert!(near(&drawn, corner), "{corner:?} in {drawn:?}");
    }

    // One of its points, with the Selection tool.
    tool(&h, Tool::Selection);
    h.session().lock().selected_groups.clear();
    h.frame("layer", &mut panel, Vec::new());
    assert_eq!(drag(&mut h, &mut panel, [300.0, 200.0], [340.0, 230.0]), 1);
    let moved = points(&h, mask);
    assert!(near(&moved, [340.0, 230.0]), "{moved:?}");
    assert!(near(&moved, [100.0, 60.0]), "{moved:?}");
    // And the arrow keys, one undo step when they come up.
    let nudge = bae_ui::Invocation::with_params(
        crate::tools::ids::NUDGE,
        serde_json::json!({"dx": 10.0, "dy": 0.0}),
    );
    let r = h.action(&mut panel, nudge);
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    let r = h.frame("layer", &mut panel, Vec::new());
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    h.apply(r);
    assert!(near(&points(&h, mask), [350.0, 230.0]));

    // The pen: three points and the first again.
    tool(&h, Tool::Pen);
    let corners = [[400.0, 60.0], [500.0, 80.0], [450.0, 160.0], [400.0, 60.0]];
    for p in corners {
        drag(&mut h, &mut panel, p, p);
    }
    let [_, second] = &masks(&h)[..] else {
        panic!("a second mask: {:?}", masks(&h))
    };
    assert_eq!(points(&h, second).len(), 3);
    // Nothing happened to the layer that was selected.
    assert!(h.stage.children(&shape.child("masks").unwrap()).is_empty());
}
