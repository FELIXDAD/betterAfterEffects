//! Timeline marquees through the whole workbench: pointer events go through
//! egui into the docked Timeline the way the window delivers them.
//!
//! The user's report (2026-12-19): five text layers, a box dragged from the
//! empty time graph below them up over their bars, nothing selected. AE 26.2.1
//! selects nothing there either; BAE selects the layers whose bars the box
//! touches when it holds no keyframes (Shift adds, Cmd/Ctrl toggles).

use bae_model::Time;
use egui::{Key, Modifiers, Pos2, pos2};
use egui_kittest::kittest::Queryable as _;

use super::*;

/// Five text layers (as in the user's screenshot), nothing selected.
fn five_text_layers(h: &mut Ui) -> Vec<PrimPath> {
    comp_with(h, &[]);
    let comp = h.state().active_comp().unwrap();
    for (i, text) in ["ab", "ab 2", "one", "two", "three"].iter().enumerate() {
        h.state_mut().dispatch(Invocation::with_params(
            "text.create",
            serde_json::json!({"comp": comp, "text": text, "position": [300 + 200 * i, 540]}),
        ));
    }
    settle(h);
    // Edit ▸ Deselect All.
    key(h, Modifiers::COMMAND | Modifiers::SHIFT, Key::A);
    assert!(h.state().selected_layers().is_empty());
    let layers = h.state().layers();
    assert_eq!(layers.len(), 5);
    layers
}

/// The Timeline's time graph (its empty background).
fn time_graph(h: &Ui) -> Rect {
    h.get_by_label("Time Graph").rect()
}

/// The layer duration bars, top to bottom (the layers' order).
fn bars(h: &Ui) -> Vec<Rect> {
    let mut bars: Vec<Rect> = h
        .query_all_by(|n| n.label().is_some_and(|l| l.ends_with("· Duration Bar")))
        .map(|n| n.rect())
        .collect();
    bars.sort_by(|a, b| a.top().total_cmp(&b.top()));
    bars
}

/// The marquee boxes painted in the last frame.
fn marquees(h: &Ui) -> Vec<Rect> {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<Rect>) {
        let fill = egui::Color32::from_rgba_unmultiplied(0x40, 0x96, 0xf3, 30);
        match shape {
            egui::Shape::Rect(r) if r.fill == fill => out.push(r.rect.intersect(clip)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &h.output().shapes {
        walk(&clipped.shape, clipped.clip_rect, &mut out);
    }
    out
}

/// Press at `from` and move to `to`, one event per frame, without releasing.
fn press_and_move(h: &mut Ui, from: Pos2, to: Pos2, modifiers: Modifiers) {
    send(h, Event::PointerMoved(from));
    send(h, Event::ModifiersChanged(modifiers));
    send(
        h,
        Event::PointerButton {
            pos: from,
            button: PointerButton::Primary,
            pressed: true,
            modifiers,
        },
    );
    for i in 1..=6 {
        send(
            h,
            Event::PointerMoved(from + (to - from) * (i as f32 / 6.0)),
        );
    }
}

/// Release at `to`: the release frame paints no box (nothing would repaint
/// the panel afterwards to take it away).
fn release(h: &mut Ui, to: Pos2, modifiers: Modifiers) {
    send(
        h,
        Event::PointerButton {
            pos: to,
            button: PointerButton::Primary,
            pressed: false,
            modifiers,
        },
    );
    let boxes = marquees(h);
    assert!(
        boxes.is_empty(),
        "box painted on the release frame: {boxes:?}"
    );
    send(h, Event::ModifiersChanged(Modifiers::NONE));
    settle(h);
}

fn marquee(h: &mut Ui, from: Pos2, to: Pos2, modifiers: Modifiers) {
    press_and_move(h, from, to, modifiers);
    release(h, to, modifiers);
}

fn selected(h: &Ui) -> Vec<PrimPath> {
    let mut s = h.state().selected_layers();
    s.sort();
    s
}

fn sorted(layers: &[PrimPath]) -> Vec<PrimPath> {
    let mut s = layers.to_vec();
    s.sort();
    s
}

/// Empty time graph below the rows, `frac` of the way across.
fn below_bars(h: &Ui, frac: f32) -> Pos2 {
    let graph = time_graph(h);
    let last = *bars(h).last().expect("bars");
    let at = pos2(graph.left() + graph.width() * frac, last.bottom() + 40.0);
    assert!(
        graph.contains(at),
        "no empty graph below the rows: {graph:?}"
    );
    at
}

#[test]
fn a_marquee_from_the_empty_time_graph_selects_the_layers_whose_bars_it_covers() {
    let mut h = gui();
    let layers = five_text_layers(&mut h);
    let bars = bars(&h);
    assert_eq!(bars.len(), 5, "duration bars");
    // From the empty graph below the layers, up and left onto the second bar.
    let graph = time_graph(&h);
    let from = below_bars(&h, 0.7);
    let to = pos2(graph.left() + graph.width() * 0.2, bars[1].center().y);
    press_and_move(&mut h, from, to, Modifiers::NONE);
    let boxes = marquees(&h);
    assert_eq!(boxes.len(), 1, "no box while dragging: {boxes:?}");
    assert!(
        boxes[0].contains(to + egui::vec2(1.0, 1.0))
            && boxes[0].contains(from - egui::vec2(1.0, 1.0)),
        "box {:?} is not the dragged one",
        boxes[0]
    );
    assert_eq!(selected(&h), sorted(&layers[1..]), "while dragging");
    release(&mut h, to, Modifiers::NONE);
    assert_eq!(selected(&h), sorted(&layers[1..]));
}

#[test]
fn shift_and_cmd_marquees_over_the_bars_add_and_toggle_layers() {
    let mut h = gui();
    let layers = five_text_layers(&mut h);
    let bars = bars(&h);
    h.state().session().lock().selected_layers = vec![layers[0].clone()];
    let graph = time_graph(&h);
    let from = below_bars(&h, 0.5);
    let x = graph.left() + graph.width() * 0.4;
    marquee(&mut h, from, pos2(x, bars[3].center().y), Modifiers::SHIFT);
    assert_eq!(
        selected(&h),
        sorted(&[layers[0].clone(), layers[3].clone(), layers[4].clone()])
    );
    marquee(
        &mut h,
        from,
        pos2(x, bars[2].center().y),
        Modifiers::COMMAND,
    );
    assert_eq!(
        selected(&h),
        sorted(&[layers[0].clone(), layers[2].clone()])
    );
    // A plain box below every bar touches nothing: the selection goes (AE).
    marquee(&mut h, from, from + egui::vec2(60.0, 15.0), Modifiers::NONE);
    assert!(selected(&h).is_empty());
}

#[test]
fn a_marquee_around_keyframes_selects_them_and_their_layer_not_the_bars() {
    let mut h = gui();
    let layers = five_text_layers(&mut h);
    let owner = layers[0].clone();
    let position = "transform:position";
    h.state_mut().dispatch(Invocation::with_params(
        "attr.set_animated",
        serde_json::json!({"path": owner, "attr": position, "animated": true, "time": Time::from_seconds(1.0)}),
    ));
    h.state_mut().dispatch(Invocation::with_params(
        "attr.set_at",
        serde_json::json!({"path": owner, "attr": position, "time": Time::from_seconds(3.0),
            "value": {"type": "vec3", "value": [1500.0, 540.0, 0.0]}}),
    ));
    // Select the layer and press U: its keyframed Position shows.
    h.state().session().lock().selected_layers = vec![owner.clone()];
    key(&mut h, Modifiers::NONE, Key::U);
    let key_at_1s = h
        .query_by(|n| {
            n.label()
                .is_some_and(|l| l.contains("· Keyframe ·") && l.ends_with("0:00:01:00"))
        })
        .map(|n| n.rect().center())
        .expect("Position keyframe at 1 s in the timeline");
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::A);
    // From the empty graph below every row up to the top bar, around the
    // keyframe at 1 s: the box crosses all five bars.
    let bars = bars(&h);
    let from = pos2(key_at_1s.x + 15.0, below_bars(&h, 0.5).y);
    let to = pos2(key_at_1s.x - 15.0, bars[0].center().y);
    marquee(&mut h, from, to, Modifiers::NONE);
    assert_eq!(selected(&h), vec![owner.clone()]);
    let keys = h.state().session().lock().selected_keys.clone();
    assert_eq!(keys.len(), 1, "{keys:?}");
    assert_eq!(keys[0].path, owner);
    assert_eq!(keys[0].time, Time::from_seconds(1.0));
}

#[test]
fn a_marquee_from_the_empty_layer_list_reaches_over_the_bars() {
    let mut h = gui();
    let layers = five_text_layers(&mut h);
    let bars = bars(&h);
    let list = h.get_by_label("Timeline Layer List").rect();
    let graph = time_graph(&h);
    let from = pos2(list.left() + 40.0, list.top() + 30.0);
    let to = pos2(graph.left() + 150.0, bars[2].center().y);
    press_and_move(&mut h, from, to, Modifiers::NONE);
    let boxes = marquees(&h);
    assert_eq!(boxes.len(), 1, "no box while dragging: {boxes:?}");
    assert!(
        boxes[0].right() > graph.left() + 100.0,
        "box cut off at the layer list: {:?}",
        boxes[0]
    );
    release(&mut h, to, Modifiers::NONE);
    assert_eq!(selected(&h), sorted(&layers[2..]));
}
