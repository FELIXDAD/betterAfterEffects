//! The Layer panel's time ruler: dragging an end trims the layer.

use super::Harness;
use crate::layer_panel::LayerPanel;
use bae_model::Time;
use bae_motion::query;
use egui::{Event, PointerButton, pos2};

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
