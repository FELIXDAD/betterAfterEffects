//! The Layer panel's time ruler: dragging an end trims the layer.

use super::Harness;
use crate::layer_panel::LayerPanel;
use bae_model::Time;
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
    // The ruler is the 22 points above the 28-point bar (window 1280 × 800);
    // its track starts 10 points in.
    let y = 800.0 - 28.0 - 11.0;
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
