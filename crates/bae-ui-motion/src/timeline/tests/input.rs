//! Mouse input over the timeline (0.2.0): Alt + wheel zooms time around the
//! pointer, a middle-button drag pans, marquees select layers and keyframes
//! with AE's Shift (add) and Cmd/Ctrl (toggle).

use super::*;

fn alt() -> Modifiers {
    Modifiers {
        alt: true,
        ..Modifiers::NONE
    }
}

fn wheel(lines: f32, modifiers: Modifiers) -> Event {
    Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, lines),
        phase: egui::TouchPhase::Move,
        modifiers,
    }
}

fn middle(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Middle,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn alt_wheel_zooms_time_around_the_pointer_and_a_middle_drag_pans() {
    let mut h = H::new();
    let mut tl = h.bars();
    let span = |tl: &TimelinePanel| tl.last_axis.unwrap().span;
    let full = span(&tl);
    let y = bar_rect(&tl, &h.layer.clone()).center().y;
    let at = pos2(x_of(&tl, 5.0), y);
    // A plain wheel turn does not zoom.
    h.frame(&mut tl, vec![Event::PointerMoved(at)], Modifiers::NONE);
    h.frame(&mut tl, vec![wheel(2.0, Modifiers::NONE)], Modifiers::NONE);
    assert_eq!(span(&tl), full);
    // Alt + wheel up zooms in, keeping 5 s under the pointer.
    h.frame(&mut tl, vec![wheel(3.0, alt())], alt());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert!(span(&tl) < full, "{:?} !< {full:?}", span(&tl));
    assert!((x_of(&tl, 5.0) - at.x).abs() < 1.5, "anchor moved");
    // Down zooms back out.
    h.frame(&mut tl, vec![wheel(-30.0, alt())], alt());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert_eq!(span(&tl), full);
    // Zoomed in, a middle drag to the right shows earlier time.
    h.frame(&mut tl, vec![wheel(6.0, alt())], alt());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let start = tl.last_axis.unwrap().start;
    let to = at + vec2(120.0, 0.0);
    h.frame(&mut tl, vec![middle(at, true)], Modifiers::NONE);
    h.frame(&mut tl, vec![Event::PointerMoved(to)], Modifiers::NONE);
    h.frame(&mut tl, vec![middle(to, false)], Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert!(
        tl.last_axis.unwrap().start < start,
        "{:?} !< {start:?}",
        tl.last_axis.unwrap().start
    );
    // And up and down through many layers.
    let comp = h.comp.clone();
    for _ in 0..60 {
        h.run("layer.create", json!({"comp": comp, "kind": "solid"}));
    }
    for _ in 0..30 {
        h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    }
    let before = tl.rows_offset;
    let from = pos2(at.x, 400.0);
    let up = from - vec2(0.0, 150.0);
    h.frame(&mut tl, vec![Event::PointerMoved(from)], Modifiers::NONE);
    h.frame(&mut tl, vec![middle(from, true)], Modifiers::NONE);
    h.frame(&mut tl, vec![Event::PointerMoved(up)], Modifiers::NONE);
    h.frame(&mut tl, vec![middle(up, false)], Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert!(
        (tl.rows_offset - before - 150.0).abs() < 2.0,
        "rows from {before} to {}",
        tl.rows_offset
    );
}

/// A middle-button drag from `a` to `b`: the commands every frame asked for.
fn middle_drag(h: &mut H, tl: &mut TimelinePanel, a: Pos2, b: Pos2) -> Vec<String> {
    let mut asked = Vec::new();
    let mut frame = |h: &mut H, tl: &mut TimelinePanel, e: Event| {
        let r = h.frame(tl, vec![e], Modifiers::NONE);
        asked.extend(r.invocations.iter().map(|i| i.id.clone()));
    };
    frame(h, tl, Event::PointerMoved(a));
    frame(h, tl, middle(a, true));
    for i in 1..=6 {
        frame(h, tl, Event::PointerMoved(a + (b - a) * (i as f32 / 6.0)));
    }
    frame(h, tl, middle(b, false));
    let r = h.frame(tl, Vec::new(), Modifiers::NONE);
    asked.extend(r.invocations.iter().map(|i| i.id.clone()));
    asked
}

/// A point 10 pt into the part of `r` the time graph shows.
fn visible_x(tl: &TimelinePanel, r: Rect) -> f32 {
    r.left().max(tl.last_axis.unwrap().left) + 10.0
}

/// A middle-button drag only pans (AE), wherever it starts: over a selected
/// layer's bar or its In edge, a keyframe, the work area or the ruler it
/// moves, trims and scrubs nothing. A primary drag on the bar still moves it.
#[test]
fn a_middle_drag_over_a_layer_bar_pans_and_moves_nothing() {
    let mut h = H::new();
    let layer = h.layer.clone();
    let comp = h.comp.clone();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    h.run(
        "layer.trim",
        json!({"layers": [layer], "in_point": 2 * SEC, "out_point": 6 * SEC}),
    );
    h.run(
        "comp.set_work_area",
        json!({"comp": comp, "start": Time(3 * SEC), "end": Time(7 * SEC)}),
    );
    h.keys(ROT, &[(3.0, float(10.0)), (5.0, float(90.0))]);
    h.session().lock().set_time(&info, Time::from_seconds(1.0));
    let mut tl = h.bars();
    assert_eq!(h.session().lock().selected_layers, vec![layer.clone()]);
    // Zoomed in, so a sideways pan shows.
    let over = pos2(x_of(&tl, 4.0), bar_rect(&tl, &layer).center().y);
    h.frame(&mut tl, vec![Event::PointerMoved(over)], Modifiers::NONE);
    h.frame(&mut tl, vec![wheel(6.0, alt())], alt());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let timing = |h: &H| {
        let t = query::layer_timing(&h.stage, &layer);
        (t.start_time, t.in_point, t.out_point)
    };
    let work_area = |h: &H| {
        let wa = query::comp_info(&h.stage, &comp).unwrap().work_area;
        (wa.start, wa.end)
    };
    let before = (timing(&h), h.times(ROT), work_area(&h));
    let now = |h: &H| h.session().lock().time(&comp);
    let time_before = now(&h);
    let key = h.key(ROT, 3.0);
    // Where each drag starts, taken after the pans before it.
    type At = fn(&TimelinePanel, &PrimPath, &KeyRef) -> Pos2;
    let starts: [(&str, At); 5] = [
        ("bar", |tl, l, _| bar_rect(tl, l).center()),
        ("in edge", |tl, l, _| {
            let bar = bar_rect(tl, l);
            pos2(bar.left() + 1.0, bar.center().y)
        }),
        ("keyframe", |tl, _, k| bar_key(tl, k)),
        ("work area", |tl, _, _| {
            let wa = tl.last_work_area.unwrap();
            pos2(visible_x(tl, wa), wa.center().y)
        }),
        ("ruler", |tl, _, _| {
            let wa = tl.last_work_area.unwrap();
            pos2(visible_x(tl, wa), wa.top() - 10.0)
        }),
    ];
    for (what, at) in starts {
        let from = at(&tl, &layer, &key);
        let start = tl.last_axis.unwrap().start;
        let asked = middle_drag(&mut h, &mut tl, from, from + vec2(80.0, 0.0));
        assert!(asked.is_empty(), "{what}: {asked:?}");
        assert_eq!(
            (timing(&h), h.times(ROT), work_area(&h)),
            before,
            "{what} changed"
        );
        assert_eq!(now(&h), time_before, "{what}: the time moved");
        assert!(
            tl.last_axis.unwrap().start < start,
            "{what}: no pan ({:?} !< {start:?})",
            tl.last_axis.unwrap().start
        );
        assert!(tl.drag.is_none(), "{what}: a drag is left: {:?}", tl.drag);
    }
    // The primary button still moves the bar.
    let bar = bar_rect(&tl, &layer);
    let r = h.drag(
        &mut tl,
        bar.center(),
        bar.center() + vec2(40.0, 0.0),
        Modifiers::NONE,
    );
    assert_eq!(r.invocations[0].id, "layer.shift_time");
}

#[test]
fn a_full_layer_stack_reaches_the_footer_and_wheel_zoom_does_not_scroll_it() {
    let mut h = H::new();
    h.width = 2560.0;
    for _ in 0..85 {
        h.run("layer.create", json!({"comp": h.comp, "kind": "solid"}));
    }
    let mut tl = h.bars();
    let bottom = 800.0 - crate::timeline::FOOT_H;
    let fills_body = |tl: &TimelinePanel| {
        let last = tl.last_bars.last().expect("visible layer").1;
        assert!(
            last.bottom() >= bottom - 2.0,
            "last bar {last:?}, footer {bottom}"
        );
    };
    fills_body(&tl);
    for x in [150.0, 1800.0] {
        let at = pos2(x, 220.0);
        let before = tl.rows_offset;
        h.frame(
            &mut tl,
            vec![Event::PointerMoved(at), wheel(-2.0, Modifiers::NONE)],
            Modifiers::NONE,
        );
        let scrolled = tl.rows_offset;
        assert!(scrolled > before, "ordinary wheel over {at:?}");
        fills_body(&tl);
        let span = tl.last_axis.unwrap().span;
        h.frame(&mut tl, vec![wheel(2.0, alt())], alt());
        for _ in 0..24 {
            h.frame(&mut tl, Vec::new(), Modifiers::NONE);
        }
        assert!(tl.last_axis.unwrap().span < span);
        assert_eq!(
            tl.rows_offset, scrolled,
            "zoom moved the rows after release"
        );
        h.frame(&mut tl, vec![wheel(2.0, alt())], alt());
        h.frame(&mut tl, vec![wheel(-1.0, Modifiers::NONE)], Modifiers::NONE);
        assert!(
            tl.rows_offset > scrolled,
            "the first ordinary notch after Alt"
        );
    }
    let before = tl.rows_offset;
    h.frame(
        &mut tl,
        vec![
            Event::PointerMoved(pos2(1800.0, 24.0)),
            wheel(-3.0, Modifiers::NONE),
        ],
        Modifiers::NONE,
    );
    assert!(
        tl.rows_offset > before,
        "wheel over the ruler should scroll the layer stack"
    );
    h.frame(
        &mut tl,
        vec![
            Event::PointerMoved(pos2(150.0, 220.0)),
            wheel(-100.0, Modifiers::NONE),
        ],
        Modifiers::NONE,
    );
    for _ in 0..36 {
        h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    }
    fills_body(&tl);
    assert_eq!(tl.last_bars.last().unwrap().0, h.layer);
}

#[test]
fn marquees_select_layers_from_the_empty_outline_and_keys_in_the_graph() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let first = h.layer.clone();
    let second = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let third = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let (t0, t1) = (1.0, 3.0);
    h.keys(POS, &[(t0, vec3(960.0, 540.0)), (t1, vec3(1500.0, 540.0))]);
    let mut tl = h.bars();
    h.session().lock().selected_layers.clear();
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let y = |tl: &TimelinePanel, l: &PrimPath| bar_rect(tl, l).center().y;
    let bottom = [&first, &second, &third]
        .iter()
        .map(|l| bar_rect(&tl, l).bottom())
        .fold(0.0_f32, f32::max);
    // From the empty outline below the layers up to the middle one: the
    // bottom two layers (the newest is on top).
    let below = pos2(60.0, bottom + 60.0);
    let sel = |h: &H| {
        let mut s = h.session().lock().selected_layers.clone();
        s.sort();
        s
    };
    let sorted = |mut v: Vec<PrimPath>| {
        v.sort();
        v
    };
    let lowest = |tl: &TimelinePanel| {
        let mut rows = [&first, &second, &third].map(|l| (y(tl, l), (*l).clone()));
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows
    };
    let rows = lowest(&tl);
    let r = h.drag(&mut tl, below, pos2(60.0, rows[1].0), Modifiers::NONE);
    h.apply(&r);
    assert_eq!(sel(&h), sorted(vec![rows[1].1.clone(), rows[2].1.clone()]));
    // Cmd/Ctrl toggles: the bottom one goes, the rest stays.
    let r = h.drag(&mut tl, below, pos2(60.0, rows[2].0), cmd());
    h.apply(&r);
    assert_eq!(sel(&h), vec![rows[1].1.clone()]);
    // Shift adds: all three.
    let r = h.drag(
        &mut tl,
        below,
        pos2(60.0, rows[0].0),
        Modifiers {
            shift: true,
            ..Modifiers::NONE
        },
    );
    h.apply(&r);
    assert_eq!(
        sel(&h),
        sorted(vec![first.clone(), second.clone(), third.clone()])
    );
    // Keys in the time graph: replace; Shift and Cmd/Ctrl toggle.
    h.session().lock().selected_layers = vec![first.clone()];
    h.session()
        .lock()
        .reveal
        .insert(first.clone(), crate::session::Reveal::Animated);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let keys = [h.key(POS, t0), h.key(POS, t1)];
    let around = |tl: &TimelinePanel, k: &KeyRef| {
        let p = bar_key(tl, k);
        (p - vec2(10.0, 6.0), p + vec2(10.0, 6.0))
    };
    let keys_sel = |h: &H| h.session().lock().selected_keys.clone();
    let (a, b) = around(&tl, &keys[0]);
    let r = h.drag(&mut tl, a, b, Modifiers::NONE);
    h.apply(&r);
    assert_eq!(keys_sel(&h), vec![keys[0].clone()]);
    let (a, b) = around(&tl, &keys[1]);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    let r = h.drag(&mut tl, a, b, shift);
    h.apply(&r);
    assert_eq!(keys_sel(&h), vec![keys[0].clone(), keys[1].clone()]);
    let (a, b) = around(&tl, &keys[0]);
    let r = h.drag(&mut tl, a, b, cmd());
    h.apply(&r);
    assert_eq!(keys_sel(&h), vec![keys[1].clone()]);
    // AE: a Shift-marquee over selected keys deselects them.
    let (a, b) = around(&tl, &keys[1]);
    let r = h.drag(&mut tl, a, b, shift);
    h.apply(&r);
    assert!(keys_sel(&h).is_empty());
}

/// Pointers on the rows ([`bae_ui::pointers`]): someone's in their Timeline
/// on a layer's row at a time, an agent's on the property it changes (at
/// the current time); this user's over a row goes out as that row and the
/// time under it.
#[test]
fn pointers_show_on_rows_at_their_time() {
    use bae_ui::pointers::{Pointer, PointerAt, PointerKind, Pointers};
    let mut h = H::new();
    h.keys(ROT, &[(1.0, float(0.0)), (6.0, float(90.0))]);
    let pointers = Pointers::default();
    h.resources.insert(pointers.clone());
    let layer = h.layer.clone();
    let comp = h.comp.clone();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    h.session().lock().set_time(&info, Time::from_seconds(2.0));
    let pointer = |id: &str, at: PointerAt| Pointer {
        id: id.into(),
        name: id.into(),
        color: egui::Color32::from_rgb(0x40, 0x96, 0xf3),
        kind: PointerKind::Collaborator,
        at,
        doing: None,
    };
    pointers.set(
        "test",
        vec![
            pointer(
                "alex",
                PointerAt::Timeline {
                    comp: comp.clone(),
                    layer: Some(layer.clone()),
                    prop: None,
                    time: Time::from_seconds(4.0),
                },
            ),
            pointer(
                "agent",
                PointerAt::Property {
                    path: layer.clone(),
                    attr: ROT.into(),
                },
            ),
        ],
    );
    let mut tl = h.bars();
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let drawn = |tl: &TimelinePanel, id: &str| {
        tl.last_pointers
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, p)| *p)
            .unwrap_or_else(|| panic!("{id} not drawn: {:?}", tl.last_pointers))
    };
    let bar = bar_rect(&tl, &layer);
    let alex = drawn(&tl, "alex");
    assert!((alex.x - x_of(&tl, 4.0)).abs() < 0.5, "{alex:?}");
    // On the row the bar is in (the bar sits inside it).
    assert!(
        bar.top() < alex.y && alex.y < bar.bottom(),
        "{alex:?} vs {bar:?}"
    );
    let rot_row = bar_key(&tl, &h.key(ROT, 1.0)).y;
    let agent = drawn(&tl, "agent");
    assert!((agent.x - x_of(&tl, 2.0)).abs() < 0.5, "{agent:?}");
    assert!(
        (agent.y - rot_row).abs() < 0.5,
        "{agent:?} vs row at {rot_row}"
    );

    // This user's pointer on the layer's row at 5 s.
    let over = pos2(x_of(&tl, 5.0), bar.center().y);
    h.frame(&mut tl, vec![Event::PointerMoved(over)], Modifiers::NONE);
    let Some(PointerAt::Timeline {
        comp: c,
        layer: Some(l),
        prop: None,
        time,
    }) = h.session().lock().my_pointer()
    else {
        panic!("{:?}", h.session().lock().my_pointer());
    };
    assert_eq!((c, l), (comp.clone(), layer.clone()));
    assert!((time.as_seconds() - 5.0).abs() < 0.05, "{time:?}");
    // On the rotation row: that property.
    let over = pos2(x_of(&tl, 5.0), rot_row);
    h.frame(&mut tl, vec![Event::PointerMoved(over)], Modifiers::NONE);
    assert!(matches!(
        h.session().lock().my_pointer(),
        Some(PointerAt::Timeline { prop: Some((p, a)), .. }) if p == layer && a == ROT
    ));
}

/// The indicator is drawn where the hand is in the same picture: a picture later it is
/// behind for as long as the hand moves.
#[test]
fn the_time_indicator_is_under_the_hand_that_drags_it() {
    use bae_ui::theme::color;
    let mut h = H::new();
    let mut tl = h.bars();
    let info = query::comp_info(&h.stage, &h.comp).unwrap();
    let y = tl.last_work_area.unwrap().top() - 10.0;
    let line_of = |tl: &TimelinePanel, frame: i64| {
        x_of(tl, info.frame_rate.frame_to_time(frame).as_seconds())
    };
    // The hand in the middle of a frame: at its edge it may be the one before.
    let at = |tl: &TimelinePanel, frame: i64| {
        pos2((line_of(tl, frame) + line_of(tl, frame + 1)) / 2.0, y)
    };
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let from = at(&tl, 30);
    h.frame(&mut tl, vec![Event::PointerMoved(from)], Modifiers::NONE);
    h.frame(&mut tl, vec![press(from, true)], Modifiers::NONE);
    h.painted_text = Some(Vec::new());
    for frame in [60, 90, 75] {
        let to = at(&tl, frame);
        h.frame(&mut tl, vec![Event::PointerMoved(to)], Modifiers::NONE);
        let lines = h.painted_lines.iter();
        let drawn: Vec<f32> = lines
            .filter(|(_, c)| *c == color::PLAYHEAD)
            .map(|(r, _)| r.left())
            .collect();
        assert!(
            drawn.len() >= 2,
            "in the ruler and through the rows: {drawn:?}"
        );
        assert!(
            drawn.iter().all(|x| (x - line_of(&tl, frame)).abs() < 0.5),
            "the hand is at {}, in frame {frame}, the indicator at {drawn:?}",
            to.x
        );
    }
    let end = at(&tl, 75);
    h.frame(&mut tl, vec![press(end, false)], Modifiers::NONE);
    assert!(tl.drag.is_none());
}
