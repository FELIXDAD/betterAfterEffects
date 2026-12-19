//! Marquees in the Timeline, as measured in AE 26.2.1 (Mac, 2026-12-19), with
//! one deliberate difference: a box started in the time graph with no keyframes
//! in it selects the layers whose bars it touches (AE selects nothing there).

use super::*;

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::NONE
    }
}

/// Press at `a` and move to `b` in steps, without releasing.
fn press_and_move(h: &mut H, tl: &mut TimelinePanel, a: Pos2, b: Pos2, mods: Modifiers) {
    h.frame(tl, vec![Event::PointerMoved(a)], mods);
    h.frame(tl, vec![button(a, true, mods)], mods);
    for i in 1..=6 {
        let p = a + (b - a) * (i as f32 / 6.0);
        let r = h.frame(tl, vec![Event::PointerMoved(p)], mods);
        assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    }
}

/// Release at `b`; the release frame must not paint the box (it would stay on
/// screen until the next repaint).
fn release(h: &mut H, tl: &mut TimelinePanel, b: Pos2, mods: Modifiers) {
    let r = h.frame(tl, vec![button(b, false, mods)], mods);
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    assert_eq!(tl.last_marquee, None, "box painted on the release frame");
    h.frame(tl, Vec::new(), Modifiers::NONE);
}

fn marquee(h: &mut H, tl: &mut TimelinePanel, a: Pos2, b: Pos2, mods: Modifiers) {
    press_and_move(h, tl, a, b, mods);
    release(h, tl, b, mods);
}

fn sorted<T: Ord + Clone>(v: &[T]) -> Vec<T> {
    let mut v = v.to_vec();
    v.sort();
    v
}

fn layers_sel(h: &H) -> Vec<PrimPath> {
    sorted(&h.session().lock().selected_layers)
}

fn keys_sel(h: &H) -> Vec<KeyRef> {
    h.session().lock().selected_keys.clone()
}

/// Four solids, nothing selected, nothing revealed; returns the timeline and
/// the layers top to bottom (the solid of [`H::new`] is the last).
fn four_layers(h: &mut H) -> (TimelinePanel, Vec<PrimPath>) {
    let comp = h.comp.clone();
    for _ in 0..3 {
        h.run("layer.create", json!({"comp": comp, "kind": "solid"}));
    }
    let mut tl = h.bars();
    h.session().lock().reveal.clear();
    clear_selection(h);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let mut rows: Vec<(f32, PrimPath)> = tl
        .last_bars
        .iter()
        .map(|(l, r)| (r.center().y, l.clone()))
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(rows.len(), 4);
    let layers = rows.into_iter().map(|(_, l)| l).collect();
    (tl, layers)
}

fn clear_selection(h: &H) {
    let s = h.session();
    let mut s = s.lock();
    s.selected_layers.clear();
    s.selected_keys.clear();
    s.selected_props.clear();
}

/// Empty time-graph space below every row, at `secs`.
fn below_rows(tl: &TimelinePanel, secs: f64) -> Pos2 {
    let bottom = tl
        .last_bars
        .iter()
        .map(|(_, r)| r.bottom())
        .fold(0.0_f32, f32::max);
    pos2(x_of(tl, secs), bottom + 60.0)
}

fn row_y(tl: &TimelinePanel, l: &PrimPath) -> f32 {
    bar_rect(tl, l).center().y
}

#[test]
fn a_marquee_over_layer_bars_selects_the_layers_whose_bars_it_touches() {
    let mut h = H::new();
    let (mut tl, l) = four_layers(&mut h);
    // The second layer starts at 6 s: the box covers its row but not its bar.
    h.run(
        "layer.trim",
        json!({"layers": [l[1]], "in_point": Time::from_seconds(6.0)}),
    );
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    // A selected layer the box misses is deselected (a plain marquee replaces).
    h.session().lock().selected_layers = vec![l[1].clone()];
    // The user's gesture: from the empty time graph below the layers, up over
    // the bars.
    let from = below_rows(&tl, 3.0);
    let to = pos2(x_of(&tl, 1.0), row_y(&tl, &l[0]));
    press_and_move(&mut h, &mut tl, from, to, Modifiers::NONE);
    // The box shows while dragging and the layers are selected live.
    assert!(tl.last_marquee.is_some(), "no box while dragging");
    let want = sorted(&[l[0].clone(), l[2].clone(), l[3].clone()]);
    assert_eq!(layers_sel(&h), want, "while dragging");
    release(&mut h, &mut tl, to, Modifiers::NONE);
    assert_eq!(layers_sel(&h), want);
    assert!(keys_sel(&h).is_empty());
    // A box over the two lower bars, started on the empty part of the second
    // layer's row (before its bar).
    let from = pos2(x_of(&tl, 2.0), row_y(&tl, &l[1]));
    let to = pos2(x_of(&tl, 4.0), row_y(&tl, &l[3]));
    marquee(&mut h, &mut tl, from, to, Modifiers::NONE);
    assert_eq!(layers_sel(&h), sorted(&[l[2].clone(), l[3].clone()]));
}

#[test]
fn shift_adds_and_cmd_toggles_the_layers_a_bar_marquee_touches() {
    let mut h = H::new();
    let (mut tl, l) = four_layers(&mut h);
    h.session().lock().selected_layers = vec![l[0].clone()];
    // Shift: the bottom two are added.
    let from = below_rows(&tl, 3.0);
    let to = pos2(x_of(&tl, 2.0), row_y(&tl, &l[2]));
    marquee(&mut h, &mut tl, from, to, shift());
    assert_eq!(
        layers_sel(&h),
        sorted(&[l[0].clone(), l[2].clone(), l[3].clone()])
    );
    // Cmd/Ctrl: the bottom three toggle; the top one stays.
    let to = pos2(x_of(&tl, 2.0), row_y(&tl, &l[1]));
    marquee(&mut h, &mut tl, from, to, cmd());
    assert_eq!(layers_sel(&h), sorted(&[l[0].clone(), l[1].clone()]));
}

#[test]
fn a_marquee_with_keyframes_selects_them_and_their_layers_not_the_bars() {
    let mut h = H::new();
    let (mut tl, l) = four_layers(&mut h);
    // Keys on the bottom layer (the solid of H::new), revealed below it.
    h.keys(POS, &[(1.0, vec3(0.0, 0.0)), (3.0, vec3(100.0, 0.0))]);
    let owner = h.layer.clone();
    assert_eq!(l[3], owner);
    h.session()
        .lock()
        .reveal
        .insert(owner.clone(), crate::session::Reveal::Animated);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.session().lock().selected_layers = vec![l[0].clone()];
    let (k1, k3) = (h.key(POS, 1.0), h.key(POS, 3.0));
    // From below every row up to the top layer, around 1 s: the box touches
    // all four bars and one keyframe. AE: the key, its property and its layer.
    let key = bar_key(&tl, &k1);
    let from = pos2(key.x + 20.0, key.y + 80.0);
    let to = pos2(key.x - 20.0, row_y(&tl, &l[0]));
    press_and_move(&mut h, &mut tl, from, to, Modifiers::NONE);
    assert_eq!(layers_sel(&h), vec![owner.clone()], "while dragging");
    release(&mut h, &mut tl, to, Modifiers::NONE);
    assert_eq!(keys_sel(&h), vec![k1.clone()]);
    assert_eq!(layers_sel(&h), vec![owner.clone()]);
    assert_eq!(
        h.session().lock().selected_props,
        vec![(owner.clone(), POS.to_owned())]
    );
    // Shift adds the other key; the layer stays selected.
    let key = bar_key(&tl, &k3);
    let from = pos2(key.x + 20.0, key.y + 5.0);
    let to = pos2(key.x - 20.0, key.y - 5.0);
    h.session().lock().selected_layers.push(l[1].clone());
    marquee(&mut h, &mut tl, from, to, shift());
    assert_eq!(keys_sel(&h), vec![k1.clone(), k3.clone()]);
    assert_eq!(layers_sel(&h), sorted(&[l[1].clone(), owner.clone()]));
}

#[test]
fn a_marquee_that_touches_nothing_clears_the_selection_unless_shift_or_cmd() {
    let mut h = H::new();
    let (mut tl, l) = four_layers(&mut h);
    h.keys(POS, &[(1.0, vec3(0.0, 0.0)), (3.0, vec3(100.0, 0.0))]);
    let k1 = h.key(POS, 1.0);
    let select = |h: &H| {
        let s = h.session();
        let mut s = s.lock();
        s.selected_layers = vec![l[0].clone()];
        s.selected_keys = vec![k1.clone()];
    };
    let from = below_rows(&tl, 3.0);
    let to = from + vec2(80.0, 20.0);
    for mods in [shift(), cmd()] {
        select(&h);
        marquee(&mut h, &mut tl, from, to, mods);
        assert_eq!(layers_sel(&h), vec![l[0].clone()], "{mods:?}");
        assert_eq!(keys_sel(&h), vec![k1.clone()], "{mods:?}");
    }
    select(&h);
    marquee(&mut h, &mut tl, from, to, Modifiers::NONE);
    assert!(layers_sel(&h).is_empty());
    assert!(keys_sel(&h).is_empty());
}

#[test]
fn locked_layers_and_their_keys_are_left_out_of_a_marquee() {
    let mut h = H::new();
    let (mut tl, l) = four_layers(&mut h);
    h.keys(POS, &[(1.0, vec3(0.0, 0.0)), (3.0, vec3(100.0, 0.0))]);
    let owner = h.layer.clone();
    h.session()
        .lock()
        .reveal
        .insert(owner.clone(), crate::session::Reveal::Animated);
    for layer in [&l[1], &owner] {
        h.run(
            "attr.set",
            json!({"path": layer, "attr": "locked", "value": {"type": "bool", "value": true}}),
        );
    }
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    // The box covers every bar and the locked layer's keyframe at 1 s: no
    // keyframe can be selected, so it selects the unlocked layers' bars.
    let key = bar_key(&tl, &h.key(POS, 1.0));
    let from = pos2(key.x + 20.0, key.y + 80.0);
    let to = pos2(key.x - 20.0, row_y(&tl, &l[0]));
    marquee(&mut h, &mut tl, from, to, Modifiers::NONE);
    assert!(keys_sel(&h).is_empty());
    assert_eq!(layers_sel(&h), sorted(&[l[0].clone(), l[2].clone()]));
}

#[test]
fn the_layer_list_marquee_selects_property_rows_and_reaches_over_the_graph() {
    let mut h = H::new();
    let (mut tl, l) = four_layers(&mut h);
    h.keys(POS, &[(1.0, vec3(0.0, 0.0)), (3.0, vec3(100.0, 0.0))]);
    let owner = h.layer.clone();
    h.session()
        .lock()
        .reveal
        .insert(owner.clone(), crate::session::Reveal::Animated);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    clear_selection(&h);
    let key_y = bar_key(&tl, &h.key(POS, 1.0)).y;
    let graph_left = tl.last_axis.unwrap().left;
    // From the empty layer list below the rows up to the Position row only
    // (not its layer's row), ending over the time graph: AE selects the
    // property with all its keyframes, and its layer.
    let from = pos2(60.0, key_y + 80.0);
    let to = pos2(graph_left + 200.0, key_y);
    press_and_move(&mut h, &mut tl, from, to, Modifiers::NONE);
    let r = tl.last_marquee.expect("no box while dragging");
    assert!(
        r.right() > graph_left + 100.0,
        "box clipped to the layer list: {r:?}"
    );
    release(&mut h, &mut tl, to, Modifiers::NONE);
    assert_eq!(layers_sel(&h), vec![owner.clone()]);
    assert_eq!(
        h.session().lock().selected_props,
        vec![(owner.clone(), POS.to_owned())]
    );
    assert_eq!(keys_sel(&h), vec![h.key(POS, 1.0), h.key(POS, 3.0)]);
    // Up to the top layer's row: every layer.
    let to = pos2(60.0, row_y(&tl, &l[0]));
    marquee(&mut h, &mut tl, from, to, Modifiers::NONE);
    assert_eq!(layers_sel(&h), sorted(&l));
}

#[test]
fn a_time_graph_marquee_is_drawn_over_the_layer_list_too() {
    let mut h = H::new();
    let (mut tl, l) = four_layers(&mut h);
    let from = below_rows(&tl, 3.0);
    let to = pos2(60.0, row_y(&tl, &l[3]) + 4.0);
    press_and_move(&mut h, &mut tl, from, to, Modifiers::NONE);
    let r = tl.last_marquee.expect("no box while dragging");
    assert!(r.left() < 100.0, "box clipped to the time graph: {r:?}");
    release(&mut h, &mut tl, to, Modifiers::NONE);
    // A time-graph marquee: the bar it touches, not the rows of the list.
    assert_eq!(layers_sel(&h), vec![l[3].clone()]);
}

/// Graph Editor (AE 26.2.1): Shift toggles, Cmd/Ctrl adds; no box after release.
#[test]
fn graph_editor_marquee_shift_toggles_and_cmd_adds() {
    let mut h = H::new();
    h.keys(
        ROT,
        &[(0.0, float(0.0)), (1.0, float(90.0)), (2.0, float(45.0))],
    );
    let mut tl = h.graph();
    let k: Vec<KeyRef> = [0.0, 1.0, 2.0].iter().map(|t| h.key(ROT, *t)).collect();
    let mid_y = k.iter().map(|k| key_pos(&mut tl, k, 0).y).sum::<f32>() / 3.0;
    let around = |h: &mut H, tl: &mut TimelinePanel, i: usize, mods: Modifiers| {
        let p = key_pos(tl, &k[i], 0);
        // From the right of the key (outside any transform box), towards the
        // middle of the graph, to just past the key.
        let dy = if p.y <= mid_y { 12.0 } else { -12.0 };
        let (a, b) = (p + vec2(25.0, dy), p - vec2(8.0, dy * 0.7));
        h.frame(tl, vec![Event::PointerMoved(a)], mods);
        h.frame(tl, vec![button(a, true, mods)], mods);
        for s in 1..=6 {
            let q = a + (b - a) * (s as f32 / 6.0);
            h.frame(tl, vec![Event::PointerMoved(q)], mods);
        }
        assert!(tl.graph_editor().last.marquee.is_some(), "no box");
        let r = h.frame(tl, vec![button(b, false, mods)], mods);
        assert!(r.invocations.is_empty(), "{:?}", r.invocations);
        assert_eq!(tl.graph_editor().last.marquee, None, "box after release");
        h.frame(tl, Vec::new(), Modifiers::NONE);
        keys_sel(h)
    };
    assert_eq!(
        around(&mut h, &mut tl, 0, Modifiers::NONE),
        vec![k[0].clone()]
    );
    // Shift over a selected key deselects it, over another adds it.
    assert!(around(&mut h, &mut tl, 0, shift()).is_empty());
    assert_eq!(around(&mut h, &mut tl, 1, shift()), vec![k[1].clone()]);
    // Cmd/Ctrl adds, and keeps a selected key selected.
    assert_eq!(
        around(&mut h, &mut tl, 2, cmd()),
        vec![k[1].clone(), k[2].clone()]
    );
    assert_eq!(
        around(&mut h, &mut tl, 2, cmd()),
        vec![k[1].clone(), k[2].clone()]
    );
}
