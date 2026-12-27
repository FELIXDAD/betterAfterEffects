//! Mouse wheel zoom and trackpad pan.

use super::*;

#[test]
fn touch_pinch_zooms_around_the_finger_midpoint_without_moving_a_layer() {
    let mut h = H::new();
    let solid = h.solid([420.0, 260.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    let before = h.viewer.last_view.unwrap().scale;
    let center = h.screen(250.0, 140.0);
    let mut edits = Vec::new();
    for events in crate::tests::touch_pinch(center) {
        let requests = h.frame(events, Modifiers::NONE);
        edits.extend(requests.invocations.into_iter().map(|inv| inv.id));
    }
    let after = h.viewer.last_view.unwrap().scale;
    assert!(
        (after / before - 1.5).abs() < 1e-3,
        "{before} → {after}, {edits:?}"
    );
    assert!(h.screen(250.0, 140.0).distance(center) < 0.5);
    assert!(edits.is_empty(), "{edits:?}");
}

#[test]
fn trackpad_pinch_keeps_the_pointer_fixed() {
    let mut h = H::new();
    let at = h.screen(200.0, 150.0);
    let before = h.viewer.last_view.unwrap().scale;
    h.move_to(at, Modifiers::NONE, vec![Event::Zoom(1.25)]);
    h.frame(Vec::new(), Modifiers::NONE);
    assert!((h.viewer.last_view.unwrap().scale / before - 1.25).abs() < 1e-3);
    assert!(h.screen(200.0, 150.0).distance(at) < 0.5);
}

#[test]
fn mouse_wheel_zooms_around_the_pointer_and_trackpads_pan() {
    let mut h = H::new();
    let at = h.screen(100.0, 100.0);
    let wheel = |unit, d: egui::Vec2, m: Modifiers| Event::MouseWheel {
        unit,
        delta: d,
        phase: egui::TouchPhase::Move,
        modifiers: m,
    };
    let before = h.viewer.last_view.unwrap().scale;
    h.move_to(
        at,
        Modifiers::NONE,
        vec![wheel(
            egui::MouseWheelUnit::Line,
            vec2(0.0, 1.0),
            Modifiers::NONE,
        )],
    );
    h.frame(Vec::new(), Modifiers::NONE);
    let v = h.viewer.last_view.unwrap();
    assert!(
        (v.scale / before - 1.125).abs() < 1e-3,
        "{} → {}",
        before,
        v.scale
    );
    // The comp point under the pointer stays there.
    let p = v.to_screen(DVec2::new(100.0, 100.0));
    assert!(p.distance(at) < 0.5, "{p:?} {at:?}");
    // Pixel-precise scrolling: a trackpad on macOS pans (AE 25.3+), a
    // high-resolution wheel elsewhere zooms (#571).
    let o = v.origin;
    h.move_to(
        at,
        Modifiers::NONE,
        vec![wheel(
            egui::MouseWheelUnit::Point,
            vec2(10.0, -20.0),
            Modifiers::NONE,
        )],
    );
    h.frame(Vec::new(), Modifiers::NONE);
    let v2 = h.viewer.last_view.unwrap();
    if cfg!(target_os = "macos") {
        assert!((v2.scale - v.scale).abs() < 1e-6);
        assert!(
            (v2.origin - o - vec2(10.0, -20.0)).length() < 0.5,
            "{:?}",
            v2.origin - o
        );
    } else {
        assert!(v2.scale < v.scale, "zoomed out: {} → {}", v.scale, v2.scale);
    }
}

/// Zoom In / Out (. and ,) step by powers of two like AE (no 33.3 %, #570),
/// and / sets 100 % (#569).
#[test]
fn zoom_keys_step_by_powers_of_two_and_slash_is_100() {
    let mut h = H::new();
    h.viewer.zoom = Some(1.0);
    h.frame(Vec::new(), Modifiers::NONE);
    let mag = |h: &H| h.viewer.last_view.unwrap().scale * h.ctx.pixels_per_point();
    let mut seen = Vec::new();
    for _ in 0..3 {
        assert!(h.action("viewer.zoom_out"));
        h.frame(Vec::new(), Modifiers::NONE);
        seen.push((mag(&h) * 1000.0).round() / 1000.0);
    }
    assert_eq!(seen, [0.5, 0.25, 0.125]);
    assert!(h.action(crate::viewer::ZOOM_100));
    h.frame(Vec::new(), Modifiers::NONE);
    assert!((mag(&h) - 1.0).abs() < 1e-4, "{}", mag(&h));
}

/// Fit (Shift+/) fills the panel past 100 %; Fit up to 100 % (Alt/Option+/,
/// the default) stops at 100 % (AE's two magnification popup entries).
#[test]
fn fit_fills_the_panel_and_fit_up_to_100_stops_at_100() {
    let mut h = H::new();
    h.frame(Vec::new(), Modifiers::NONE);
    let mag = |h: &H| h.viewer.last_view.unwrap().scale * h.ctx.pixels_per_point();
    assert!((mag(&h) - 1.0).abs() < 1e-4, "default: {}", mag(&h));
    assert!(h.action("viewer.fit"));
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(
        mag(&h) > 1.5,
        "a 640 × 360 comp fills the panel: {}",
        mag(&h)
    );
    assert!(h.action(crate::viewer::FIT_UP_TO_100));
    h.frame(Vec::new(), Modifiers::NONE);
    assert!((mag(&h) - 1.0).abs() < 1e-4, "{}", mag(&h));
}

#[test]
fn smart_zoom_keeps_pointer_fixed_then_restores_fit() {
    let mut h = H::new();
    h.viewer.zoom = None;
    h.frame(Vec::new(), Modifiers::NONE);
    let at = h.screen(100.0, 100.0);
    h.move_to(at, Modifiers::NONE, Vec::new());
    let fit = h.viewer.last_view.unwrap();
    bae_ui::gestures::request_smart_zoom(&h.ctx);
    h.frame(Vec::new(), Modifiers::NONE);
    let zoomed = h.viewer.last_view.unwrap();
    assert!(zoomed.scale > fit.scale);
    assert!(zoomed.to_screen(fit.to_comp(at)).distance(at) < 0.01);
    bae_ui::gestures::request_smart_zoom(&h.ctx);
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.viewer.last_view.unwrap().origin, fit.origin);
}

#[test]
fn magnification_preferences_change_wheel_zoom() {
    use crate::viewer::Magnification;
    let smooth = Magnification::default();
    let mut rest = 0.0;
    assert!((smooth.wheel_zoom(1.0, 1.0, 1.0, &mut rest) - 1.125).abs() < 1e-6);
    assert!(smooth.follows_pointer(false) && !smooth.follows_pointer(true));
    // Legacy steps through the zoom menu's levels, whole notches at a time.
    let legacy = Magnification {
        legacy: true,
        centered: true,
        trackpad_zooms: false,
    };
    assert_eq!(legacy.wheel_zoom(1.0, 1.0, 1.0, &mut rest), 2.0);
    assert_eq!(legacy.wheel_zoom(1.0, -2.0, 1.0, &mut rest), 0.25);
    assert_eq!(legacy.wheel_zoom(0.7, 1.0, 1.0, &mut rest), 1.0);
    assert_eq!(legacy.wheel_zoom(1.0, 0.6, 1.0, &mut rest), 1.0);
    assert_eq!(legacy.wheel_zoom(1.0, 0.6, 1.0, &mut rest), 2.0);
    assert!(!legacy.follows_pointer(false) && legacy.follows_pointer(true));
}

/// AE: a click on the magnification percentage lets you type any value.
#[test]
fn typing_a_magnification_sets_it() {
    let mut h = H::new();
    h.frame(Vec::new(), Modifiers::NONE);
    let at = h
        .labeled(bae_ui::tr("Magnification"))
        .expect("the percentage");
    h.pointer_button(at, true, Modifiers::NONE);
    h.pointer_button(at, false, Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    h.frame(vec![Event::Text("150".into())], Modifiers::NONE);
    h.frame(
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        Modifiers::NONE,
    );
    assert_eq!(h.viewer.zoom, Some(1.5));
}

/// AE 26.2: Shift makes the wheel zoom twice as fast, Cmd/Ctrl half as fast
/// (±25 % and ±6.25 % a notch); a Zoom tool drag zooms to the area dragged
/// around, centred.
#[test]
fn wheel_modifiers_set_the_zoom_speed_and_zoom_drags_zoom_to_an_area() {
    let mut h = H::new();
    let at = h.screen(100.0, 100.0);
    let wheel = |m: Modifiers| Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, 1.0),
        phase: egui::TouchPhase::Move,
        modifiers: m,
    };
    for (m, factor) in [(Modifiers::SHIFT, 1.25), (Modifiers::COMMAND, 1.0625)] {
        let before = h.viewer.last_view.unwrap().scale;
        h.move_to(at, m, vec![wheel(m)]);
        h.frame(Vec::new(), Modifiers::NONE);
        let after = h.viewer.last_view.unwrap().scale;
        assert!(
            (after / before - factor).abs() < 1e-3,
            "{m:?}: {before} → {after}"
        );
    }
    // Zoom tool: drag around comp (100, 100)–(200, 150).
    h.viewer.zoom = Some(1.0);
    h.viewer.pan = egui::Vec2::ZERO;
    h.tools().lock().set(Tool::Zoom);
    h.frame(Vec::new(), Modifiers::NONE);
    let before = h.viewer.last_view.unwrap();
    let r = egui::Rect::from_two_pos(h.screen(100.0, 100.0), h.screen(200.0, 150.0));
    h.drag((100.0, 100.0), (200.0, 150.0), Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    let v = h.viewer.last_view.unwrap();
    let area = h.viewer.last_area.unwrap();
    let want = ((area.width() - 8.0) / r.width()).min((area.height() - 8.0) / r.height());
    assert!(
        (v.scale / before.scale - want).abs() < 1e-3,
        "{} → {}",
        before.scale,
        v.scale
    );
    let centre = v.to_screen(DVec2::new(150.0, 125.0));
    assert!(
        centre.distance(area.center()) < 1.0,
        "{centre:?} {:?}",
        area.center()
    );
}

/// A middle-button drag over a selected layer pans the view (AE's hand) and
/// moves nothing; the primary button still moves the layer.
#[test]
fn a_middle_drag_over_a_selected_layer_only_pans() {
    let mut h = H::new();
    let solid = h.solid([200.0, 120.0], [320.0, 180.0]);
    h.select(&[&solid]);
    h.frame(Vec::new(), Modifiers::NONE);
    let position = h.value(&solid, "transform:position");
    let a = h.screen(320.0, 180.0);
    let b = a + vec2(60.0, 30.0);
    let middle = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Middle,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let mut asked = Vec::new();
    let mut step = |h: &mut H, events| {
        let r = h.frame(events, Modifiers::NONE);
        asked.extend(r.invocations.into_iter().map(|inv| inv.id));
    };
    step(&mut h, vec![Event::PointerMoved(a), middle(a, true)]);
    for i in 1..=6 {
        step(
            &mut h,
            vec![Event::PointerMoved(a + (b - a) * (i as f32 / 6.0))],
        );
    }
    step(&mut h, vec![middle(b, false)]);
    step(&mut h, Vec::new());
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(h.value(&solid, "transform:position"), position);
    assert!(
        h.screen(320.0, 180.0).distance(b) < 1.0,
        "the view did not pan: {:?}",
        h.screen(320.0, 180.0)
    );
    let r = h.drag((320.0, 180.0), (340.0, 180.0), Modifiers::NONE);
    assert!(!r.invocations.is_empty(), "the primary drag moved nothing");
}

/// Others' pointers ([`bae_ui::pointers`]) show where their comp pixels are
/// in this viewer, whatever its zoom; this user's pointer over the comp is
/// kept in comp pixels for them, and forgotten once it leaves the viewer.
#[test]
fn pointers_are_drawn_and_recorded_in_comp_pixels() {
    use bae_ui::pointers::{Pointer, PointerAt, PointerKind, Pointers};
    let mut h = H::new();
    let pointers = Pointers::default();
    h.resources.insert(pointers.clone());
    pointers.set(
        "collaborators",
        vec![Pointer {
            id: "c-1".into(),
            name: "Alex".into(),
            color: egui::Color32::from_rgb(0x40, 0x96, 0xf3),
            kind: PointerKind::Collaborator,
            at: PointerAt::Viewer {
                comp: h.comp.clone(),
                pos: [100.0, 50.0],
            },
            doing: None,
        }],
    );
    h.frame(Vec::new(), Modifiers::NONE);
    let drawn = |h: &H| h.viewer.last_pointers.clone();
    let at = h.screen(100.0, 50.0);
    assert_eq!(drawn(&h).len(), 1);
    assert!(
        drawn(&h)[0].1.distance(at) < 0.5,
        "{:?} vs {at:?}",
        drawn(&h)
    );
    // Zoomed: still over the same comp pixel.
    let center = h.screen(320.0, 180.0);
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, 3.0),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![Event::PointerMoved(center), wheel], Modifiers::NONE);
    for _ in 0..30 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    let at = h.screen(100.0, 50.0);
    assert!(
        drawn(&h)[0].1.distance(at) < 0.5,
        "{:?} vs {at:?}",
        drawn(&h)
    );
    // Another comp: not drawn.
    pointers.set(
        "collaborators",
        vec![Pointer {
            at: PointerAt::Viewer {
                comp: PrimPath::new("/other").unwrap(),
                pos: [100.0, 50.0],
            },
            ..pointers.all()[0].clone()
        }],
    );
    for _ in 0..30 {
        h.frame(Vec::new(), Modifiers::NONE);
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    assert!(drawn(&h).is_empty(), "{:?}", drawn(&h));

    // This user's pointer: comp pixels while over the viewer.
    let over = h.screen(200.0, 120.0);
    h.frame(vec![Event::PointerMoved(over)], Modifiers::NONE);
    let Some(PointerAt::Viewer { comp, pos: mine }) = h.session().lock().my_pointer() else {
        panic!("this user's pointer is not over the viewer");
    };
    assert_eq!(comp, h.comp);
    assert!(
        (mine[0] - 200.0).abs() < 0.5 && (mine[1] - 120.0).abs() < 0.5,
        "{mine:?}"
    );
    h.frame(vec![Event::PointerGone], Modifiers::NONE);
    assert_eq!(h.session().lock().my_pointer(), None);
}
