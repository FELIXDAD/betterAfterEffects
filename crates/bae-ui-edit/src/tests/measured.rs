//! What Premiere did with four pairs of clips, one behind the other
//! (`docs/reference/pr/interaction/timeline.md`), done here.

use super::*;

/// Four pairs of two seconds, nothing selected, everything unlocked, V1 and A1 targeted.
fn four() -> Bench {
    let mut b = Bench::new();
    for n in 0..4 {
        b.film(f64::from(n) * 2.0, f64::from(n + 1) * 2.0);
    }
    b.plain();
    b
}

impl Bench {
    /// `V1 2 A1 2`: the selected ones, by the second they begin at.
    fn picked(&self) -> String {
        let t = self.timeline();
        let session = self.session.lock();
        let own = t
            .clips()
            .filter(|(_, c)| session.selected.contains(&c.path));
        let named = own.map(|(i, c)| {
            let info = &t.tracks[i].info;
            let kind = if info.kind == TrackKind::Audio {
                'A'
            } else {
                'V'
            };
            let start = (c.place.start().as_seconds() * 100.0).round() / 100.0;
            format!("{kind}{} {start}", info.number)
        });
        named.collect::<Vec<_>>().join(" ")
    }

    fn now(&self) -> f64 {
        (self.session.lock().playhead().as_seconds() * 100.0).round() / 100.0
    }

    fn look_at(&self, seconds: f64) {
        self.session.lock().go_to(s(seconds));
    }

    fn with(&mut self, keys: Modifiers, does: impl FnOnce(&mut Self)) {
        self.keys = keys;
        does(self);
        self.keys = Modifiers::NONE;
    }

    fn set(&mut self, kind: TrackKind, attr: &str, on: bool) {
        let path = self.track(kind, 1);
        let value = bae_model::Value::Bool(on);
        self.run(
            "attr.set",
            json!({"path": path, "attr": attr, "value": value}),
        );
        self.frame(Vec::new());
    }

    fn undo(&mut self) {
        assert!(self.stage.undo(&self.author).is_some());
        self.frame(Vec::new());
    }
}

const V: TrackKind = TrackKind::Video;
const A: TrackKind = TrackKind::Audio;

/// PR-TIMELINE-085 to 100 and 106: to the next clip, to the ends of those that are selected.
#[test]
fn from_clip_to_clip() {
    let mut b = four();
    let next = |b: &mut Bench| b.action("edit.select_next", Value::Null);
    let previous = |b: &mut Bench| b.action("edit.select_next", json!({"to": "previous"}));
    let go = |b: &mut Bench, to: &str| b.action("edit.go", json!({"to": to}));
    b.look_at(2.4);
    next(&mut b);
    assert_eq!((b.now(), b.picked().as_str()), (4.0, "V1 4 A1 4"));
    next(&mut b);
    assert_eq!((b.now(), b.picked().as_str()), (6.0, "V1 6 A1 6"));
    previous(&mut b);
    assert_eq!((b.now(), b.picked().as_str()), (4.0, "V1 4 A1 4"));
    go(&mut b, "clip_start");
    assert_eq!(b.now(), 4.0);
    go(&mut b, "clip_end");
    assert_eq!(b.now(), 5.96);
    // From the first of several to the last of them, with one between.
    b.click(at("V1", 3.0));
    b.with(Modifiers::SHIFT, |b| b.click(at("V1", 7.0)));
    assert_eq!(b.picked(), "V1 2 V1 6 A1 2 A1 6");
    go(&mut b, "clip_end");
    assert_eq!(b.now(), 7.96);
    go(&mut b, "clip_start");
    assert_eq!(b.now(), 2.0);
    // At the end there is none.
    b.look_at(8.0);
    b.action("edit.select_at_playhead", Value::Null);
    assert_eq!(b.picked(), "");
    b.action("edit.mark", json!({"what": "clip"}));
    assert_eq!(b.session.lock().marks(), (None, None));
    b.look_at(2.0);
    b.action("edit.mark", json!({"what": "clip"}));
    b.frame(Vec::new());
    assert_eq!(b.session.lock().marks(), (Some(s(2.0)), Some(s(4.0))));
}

/// PR-TIMELINE-107, 108, 115, 116, 123 and 124: what is targeted says where to look, what is
/// linked comes along.
#[test]
fn from_clip_to_clip_on_one_track() {
    let mut b = four();
    let turn = |b: &Bench, kind: TrackKind| {
        let path = b.track(kind, 1);
        b.session.lock().view().unwrap().turn(&path);
    };
    turn(&b, A);
    b.look_at(2.4);
    b.action("edit.select_at_playhead", Value::Null);
    assert_eq!(b.picked(), "V1 2");
    b.action("edit.select_next", Value::Null);
    assert_eq!((b.now(), b.picked().as_str()), (4.0, "V1 4 A1 4"));
    turn(&b, A);
    turn(&b, V);
    b.look_at(2.4);
    b.action("edit.select_next", json!({"to": "previous"}));
    assert_eq!((b.now(), b.picked().as_str()), (0.0, "V1 0 A1 0"));
    // A picture that begins later than its sound.
    turn(&b, V);
    turn(&b, A);
    b.action("edit.deselect_all", Value::Null);
    b.look_at(5.0);
    b.action("edit.add_edit", Value::Null);
    let marked = |b: &mut Bench| {
        b.action("edit.mark", json!({"what": "clip"}));
        b.frame(Vec::new());
        b.session.lock().marks()
    };
    turn(&b, V);
    turn(&b, A);
    b.look_at(5.2);
    assert_eq!(marked(&mut b), (Some(s(4.0)), Some(s(6.0))));
    turn(&b, V);
    assert_eq!(marked(&mut b), (Some(s(5.0)), Some(s(6.0))));
}

/// PR-TIMELINE-130 to 136: what is locked is not selected, not taken hold of and not cut.
#[test]
fn what_is_locked_stays_out() {
    let mut b = four();
    b.click(at("V1", 3.0));
    assert_eq!(b.picked(), "V1 2 A1 2");
    b.set(A, "locked", true);
    assert_eq!(b.picked(), "V1 2");
    b.click(at("V2", 3.0));
    b.click(at("V1", 3.0));
    assert_eq!(b.picked(), "V1 2");
    b.click(at("A1", 3.5));
    assert_eq!(b.picked(), "");
    b.look_at(2.4);
    b.action("edit.select_at_playhead", Value::Null);
    assert_eq!(b.picked(), "V1 2");
    b.action("edit.select_all", Value::Null);
    assert_eq!(b.picked(), "V1 0 V1 2 V1 4 V1 6");
    b.action("edit.deselect_all", Value::Null);
    b.look_at(5.0);
    for all in [true, false] {
        b.action("edit.add_edit", json!({ "all": all }));
        assert_eq!(
            b.picture(),
            [
                "V1 0-2@4 2-4@4 4-5@4 5-6@5 6-8@4",
                "A1 0-2@4 2-4@4 4-6@4 6-8@4"
            ]
        );
        b.undo();
    }
    b.set(A, "locked", false);
    assert_eq!(b.picked(), "");
}

/// PR-TIMELINE-151 to 158: a group is selected together, with Alt only the one that is clicked.
#[test]
fn groups_are_selected_together() {
    let mut b = four();
    b.click(at("V1", 3.0));
    b.with(Modifiers::SHIFT, |b| b.click(at("V1", 7.0)));
    b.action("edit.group", Value::Null);
    b.click(at("V2", 1.0));
    b.click(at("V1", 3.0));
    assert_eq!(b.picked(), "V1 2 V1 6 A1 2 A1 6");
    b.click(at("V2", 1.0));
    b.with(Modifiers::ALT, |b| b.click(at("V1", 7.0)));
    assert_eq!(b.picked(), "V1 6");
    b.click(at("V2", 1.0));
    b.click(at("V1", 7.0));
    b.action("edit.group", json!({"on": false}));
    b.click(at("V2", 1.0));
    b.click(at("V1", 7.0));
    assert_eq!(b.picked(), "V1 6 A1 6");
}

/// PR-TIMELINE-160 to 162: a picture that is selected alone goes alone.
#[test]
fn a_picture_alone_is_cleared_alone() {
    let mut b = four();
    b.with(Modifiers::ALT, |b| b.click(at("V1", 3.0)));
    assert_eq!(b.picked(), "V1 2");
    b.action("edit.clear", Value::Null);
    let there = ["V1 0-2@4 4-6@4 6-8@4", "A1 0-2@4 2-4@4 4-6@4 6-8@4"];
    assert_eq!(b.picture(), there);
    b.frame(Vec::new());
    b.click(at("V1", 5.0));
    b.action("edit.clear", Value::Null);
    let there = ["V1 0-2@4 6-8@4", "A1 0-2@4 2-4@4 6-8@4"];
    assert_eq!(b.picture(), there);
}

/// PR-TIMELINE-179 to 185, from the third pair.
#[test]
fn nudging() {
    let nudged = |alone: bool, params: Value| {
        let mut b = four();
        let keys = if alone {
            Modifiers::ALT
        } else {
            Modifiers::NONE
        };
        b.with(keys, |b| b.click(at("V1", 5.0)));
        b.action("edit.nudge", params);
        let there = b.picture();
        // One step back is as it was.
        b.undo();
        assert_eq!(b.picture(), four().picture());
        there
    };
    let same = "A1 0-2@4 2-4@4 4-6@4 6-8@4";
    let up = nudged(false, json!({"up": 1}));
    assert_eq!(up, ["V1 0-2@4 2-4@4 6-8@4", "V2 4-6@4", same]);
    let down = nudged(false, json!({"up": -1}));
    let there = [&same.replace('A', "V"), "A1 0-2@4 2-4@4 6-8@4", "A2 4-6@4"];
    assert_eq!(down, there);
    let later = "V1 0-2@4 2-4@4 4.04-6.04@4 6.04-8@4.04";
    let right = nudged(false, json!({"frames": 1}));
    assert_eq!(right, [later, &later.replace('V', "A")]);
    let left = nudged(false, json!({"frames": -1}));
    assert_eq!(left[0], "V1 0-2@4 2-3.96@4 3.96-5.96@4 6-8@4");
    assert_eq!(nudged(true, json!({"frames": 1})), [later, same]);

    // The first one is at the beginning already.
    let mut b = four();
    b.click(at("V1", 1.0));
    b.action("edit.nudge", json!({"frames": -1}));
    assert_eq!(b.picture(), four().picture());
    assert_eq!(b.picked(), "V1 0 A1 0");
}

/// PR-TIMELINE-186 to 193, 200 to 210: from an empty track into the second and the third pair,
/// with the first and the third selected before.
#[test]
fn rectangles() {
    let framed = |before: bool, keys: Modifiers, set: &dyn Fn(&mut Bench), rows: [&str; 2]| {
        let mut b = four();
        if before {
            b.click(at("V1", 1.0));
            b.with(Modifiers::SHIFT, |b| b.click(at("V1", 5.0)));
        }
        set(&mut b);
        b.look_at(2.4);
        b.with(keys, |b| b.drag(at(rows[0], 3.0), at(rows[1], 5.0)));
        b
    };
    let plain = |_: &mut Bench| {};
    let none = Modifiers::NONE;
    let (alt, shift) = (Modifiers::ALT, Modifiers::SHIFT);
    let pairs = "V1 2 V1 4 A1 2 A1 4";
    for before in [false, true] {
        let b = framed(before, none, &plain, ["V2", "V1"]);
        assert_eq!((b.picked().as_str(), b.now()), (pairs, 2.4));
    }
    let b = framed(true, shift, &plain, ["V2", "V1"]);
    assert_eq!(b.picked(), "V1 0 V1 2 V1 4 A1 0 A1 2 A1 4");
    assert_eq!(
        framed(true, alt, &plain, ["V2", "V1"]).picked(),
        "V1 2 V1 4"
    );
    for from in ["V1", "A1"] {
        assert_eq!(framed(false, none, &plain, ["A2", from]).picked(), pairs);
    }
    // Without links as they are, with Alt with them.
    let apart = |b: &mut Bench| b.session.lock().linked = false;
    assert_eq!(
        framed(false, none, &apart, ["V2", "V1"]).picked(),
        "V1 2 V1 4"
    );
    assert_eq!(
        framed(false, none, &apart, ["A2", "A1"]).picked(),
        "A1 2 A1 4"
    );
    assert_eq!(framed(false, alt, &apart, ["V2", "V1"]).picked(), pairs);
    let locked = |b: &mut Bench| b.set(A, "locked", true);
    assert_eq!(
        framed(false, none, &locked, ["V2", "V1"]).picked(),
        "V1 2 V1 4"
    );
    assert_eq!(framed(false, none, &locked, ["A2", "A1"]).picked(), "");
    assert_eq!(
        framed(false, none, &locked, ["A2", "V1"]).picked(),
        "V1 2 V1 4"
    );

    // Cuts, and the playhead goes there.
    let b = framed(true, Modifiers::COMMAND, &plain, ["V2", "V1"]);
    assert_eq!((b.picked().as_str(), b.now()), ("", 4.0));
    let points = b.session.lock().points.clone().unwrap();
    assert_eq!((points.ends.len(), points.how), (4, bae_edit::Trim::Roll));

    // Pressed only once it is under way a key changes nothing.
    for keys in [alt, shift, Modifiers::COMMAND] {
        let mut b = framed(true, none, &plain, ["V2", "V2"]);
        let press = b.button(at("V2", 3.0), true);
        b.frame(vec![Event::PointerMoved(at("V2", 3.0))]);
        b.frame(vec![press]);
        b.with(keys, |b| b.frame(vec![Event::PointerMoved(at("V1", 3.5))]));
        b.frame(vec![Event::PointerMoved(at("V1", 5.0))]);
        let release = b.button(at("V1", 5.0), false);
        b.frame(vec![release]);
        b.frame(Vec::new());
        assert_eq!((b.picked().as_str(), b.now()), (pairs, 2.4));
    }
}

/// PR-TIMELINE-055 to 057: the ends of a transition are pulled, both go.
#[test]
fn transitions_are_pulled() {
    let mut b = four();
    let clip = b.timeline().tracks[0].clips()[1].path.clone();
    b.run(
        "transition.add",
        json!({
            "ends": [{"clip": clip, "edge": "in"}], "duration": s(1.0),
            "match_name": "AE_Impact_Dissolve",
        }),
    );
    b.frame(Vec::new());
    // Twelve frames before the cut, thirteen behind it; four points are a frame.
    let there = |b: &Bench| {
        let t = b.timeline();
        let fade = t.clip(&clip).unwrap().1.transition_in.clone().unwrap();
        [fade.before, fade.after].map(|t| (t.as_seconds() * 25.0).round() as i64)
    };
    let low = |seconds: f64| at("V1", seconds) + egui::vec2(0.0, 10.0);
    assert_eq!(there(&b), [12, 13]);
    b.drag(low(1.55), low(1.75));
    assert_eq!(there(&b), [7, 8]);
    b.undo();
    b.drag(low(2.49), low(2.69));
    assert_eq!(there(&b), [17, 18]);
    b.undo();
    // In its middle it is only picked.
    b.drag(low(2.0), low(2.3));
    assert_eq!(there(&b), [12, 13]);
    assert!(b.session.lock().fade().is_some());
}

impl Bench {
    fn take(&self, tool: Tool) {
        self.session.lock().tool = tool;
    }
}

/// PR-TOOLS-123 to 145 (`interaction/tools.md`): from the clip under the pointer on, on every
/// track; with Shift on one.
#[test]
fn whole_tracks_are_selected() {
    let picked = |linked: bool, tool: Tool, keys: Modifiers, row: &str, seconds: f64| {
        let mut b = four();
        b.session.lock().linked = linked;
        b.take(tool);
        b.with(keys, |b| b.click(at(row, seconds)));
        b.picked()
    };
    let (forward, backward) = (Tool::TrackForward, Tool::TrackBackward);
    let (none, shift) = (Modifiers::NONE, Modifiers::SHIFT);
    let from_second = "V1 2 V1 4 V1 6 A1 2 A1 4 A1 6";
    let from_third = "V1 4 V1 6 A1 4 A1 6";
    let to_third = "V1 0 V1 2 V1 4 A1 0 A1 2 A1 4";
    for (keys, row, seconds, is) in [
        (none, "V1", 3.0, from_second),
        (none, "A1", 5.0, from_third),
        (shift, "V1", 3.0, from_second),
        (none, "V2", 3.0, from_second),
    ] {
        assert_eq!(picked(true, forward, keys, row, seconds), is);
    }
    assert_eq!(picked(true, backward, none, "V1", 5.0), to_third);
    assert_eq!(picked(true, backward, shift, "A1", 5.0), to_third);
    // Without what is linked.
    for (tool, keys, row, seconds, is) in [
        (forward, shift, "V1", 3.0, "V1 2 V1 4 V1 6"),
        (forward, none, "A1", 5.0, from_third),
        (forward, shift, "V2", 3.0, ""),
        (forward, none, "V2", 5.0, from_third),
        (backward, shift, "A1", 5.0, "A1 0 A1 2 A1 4"),
        (backward, shift, "V2", 5.0, ""),
        (backward, none, "V2", 3.0, "V1 0 V1 2 A1 0 A1 2"),
    ] {
        assert_eq!(picked(false, tool, keys, row, seconds), is);
    }

    // Dragged they all go; while Shift is held they stay where they are in time.
    let mut b = four();
    b.take(forward);
    b.drag(at("V1", 3.0), at("V1", 4.0));
    assert_eq!(b.picture()[0], "V1 0-2@4 3-5@4 5-7@4 7-9@4");
    b.undo();
    b.with(shift, |b| b.drag(at("V1", 3.0), at("V1", 4.0)));
    assert_eq!(b.picture(), four().picture());
    b.take(backward);
    b.drag(at("V1", 5.0), at("V1", 4.0));
    assert_eq!(b.picture(), four().picture());
}

/// PR-TOOLS-180 to 182: what is clicked is in the middle then, a rectangle fills the panel.
#[test]
fn zooming_with_the_tool() {
    let mut b = four();
    let seen = |b: &Bench| {
        let mut session = b.session.lock();
        let view = session.view().unwrap();
        (view.from.as_seconds(), view.scale)
    };
    let near = |a: (f64, f64), b: (f64, f64)| {
        assert!(
            (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.5,
            "{a:?} {b:?}"
        );
    };
    b.take(Tool::Zoom);
    b.click(at("V1", 5.0));
    near(seen(&b), (2.5, 200.0));
    b.with(Modifiers::ALT, |b| b.click(at("V1", 5.0)));
    near(seen(&b), (0.0, 100.0));
    b.drag(at("V2", 2.0), at("V1", 4.5));
    near(seen(&b), (2.0, 400.0));
    assert!(b.said.is_empty());
}

/// PR-TOOLS-204 to 222: where the razor cuts, and how near to the playhead it cuts there.
#[test]
fn the_razor() {
    let cut = |keys: Modifiers, place: Pos2| {
        let mut b = four();
        b.take(Tool::Razor);
        b.with(keys, |b| b.click(place));
        assert_eq!(b.picked(), "");
        b.picture()
    };
    let whole = four().picture();
    let (v, a) = (
        "V1 0-2@4 2-4@4 4-5@4 5-6@5 6-8@4",
        "A1 0-2@4 2-4@4 4-5@4 5-6@5 6-8@4",
    );
    let (none, shift, alt) = (Modifiers::NONE, Modifiers::SHIFT, Modifiers::ALT);
    for keys in [none, shift, Modifiers::COMMAND] {
        assert_eq!(cut(keys, at("V1", 5.0)), [v, a]);
    }
    assert_eq!(cut(alt, at("V1", 5.0)), [v, &whole[1]]);
    assert_eq!(cut(alt, at("A1", 5.0)), [&whole[0], a]);
    assert_eq!(cut(none, at("V2", 5.0)), whole);
    assert_eq!(cut(shift, at("V2", 5.0)), [v, a]);
    assert_eq!(cut(none, at("V1", 4.0)), whole);
    for (off, to) in [
        (0.0, 3.0),
        (8.0, 3.0),
        (-7.0, 3.0),
        (-8.0, 2.92),
        (9.0, 3.08),
    ] {
        let mut b = four();
        b.take(Tool::Razor);
        b.session.lock().snap = true;
        b.look_at(3.0);
        b.click(at("V1", 3.0) + egui::vec2(off, 0.0));
        let ends = b.picture()[0].clone();
        assert!(
            ends.contains(&format!(" 2-{to}@4 {to}-4@")),
            "{off}: {ends}"
        );
    }
}

/// PR-TOOLS-152 and 170: as much of the source, faster.
#[test]
fn an_end_is_stretched() {
    let speed = |b: &Bench, i: usize| {
        let t = b.timeline();
        let all = t.tracks.iter().filter(|t| !t.clips().is_empty());
        all.map(|t| t.clips()[i].place.speed.round() as i64)
            .collect::<Vec<_>>()
    };
    let mut b = four();
    b.take(Tool::Stretch);
    b.drag(at("V1", 3.97), at("V1", 2.97));
    let there = "V1 0-2@4 2-3@4 4-6@4 6-8@4";
    assert_eq!(b.picture(), [there, &there.replace('V', "A")]);
    assert_eq!(speed(&b, 1), [200, 200]);
    b.undo();
    b.drag(at("V1", 6.03), at("V1", 7.03));
    assert_eq!(b.picture()[0], "V1 0-2@4 2-4@4 4-6@4 7-8@4");
    assert_eq!(speed(&b, 3), [200, 200]);
    b.undo();
    // Not over the next one.
    b.drag(at("V1", 3.97), at("V1", 4.97));
    assert_eq!(b.picture(), four().picture());
}

/// PR-TOOLS-188 to 203: the pen puts a keyframe on the line and nowhere else, dragged it takes
/// its time and its value along; the pointer moves a line that has none.
#[test]
fn lines_are_bent() {
    let mut b = four();
    for kind in [V, A] {
        let path = b.track(kind, 1);
        let mut session = b.session.lock();
        session.view().unwrap().high.insert(path, 64.0);
    }
    b.frame(Vec::new());
    // V1 ends at 214, A1 begins at 219: 100 % and 0 dB are so far below their upper edges.
    let (opaque, loud) = (150.0 + 15.3, 219.0 + 29.3);
    let on = |seconds: f32, y: f32| pos2(ZERO + seconds * SECOND, y);
    let line = |b: &Bench, track: usize, clip: usize, attr: &str| {
        let t = b.timeline();
        let all: Vec<_> = t.tracks.iter().filter(|t| !t.clips().is_empty()).collect();
        let view = b.stage.prim(&all[track].clips()[clip].path).unwrap();
        let spec = view.attr(attr).cloned().unwrap_or_default();
        let keys = spec.keyframes.iter();
        let keys = keys.map(|(t, k)| (t.as_seconds(), k.value.as_f64().unwrap()));
        (
            spec.value.and_then(|v| v.as_f64()),
            keys.collect::<Vec<_>>(),
        )
    };
    let near = |found: &[(f64, f64)], is: (f64, f64)| {
        let [(t, v)] = found else {
            panic!("{found:?}");
        };
        assert!(
            (t - is.0).abs() < 0.011 && (v - is.1).abs() < 0.3,
            "{found:?} {is:?}"
        );
    };
    b.take(Tool::Pen);
    b.click(on(7.0, loud + 20.0));
    assert_eq!((b.picked().as_str(), b.said.len()), ("", 0));
    b.click(on(7.0, loud));
    assert_eq!(b.picked(), "V1 6 A1 6");
    near(&line(&b, 1, 3, "audio:level").1, (5.0, 0.0));
    b.drag(on(7.0, loud), on(7.3, loud + 14.0));
    near(&line(&b, 1, 3, "audio:level").1, (5.3, -14.9));
    b.undo();
    near(&line(&b, 1, 3, "audio:level").1, (5.0, 0.0));
    b.with(Modifiers::SHIFT, |b| {
        b.drag(on(7.0, loud), on(7.3, loud + 14.0))
    });
    near(&line(&b, 1, 3, "audio:level").1, (5.3, 0.0));
    b.undo();
    b.with(Modifiers::ALT, |b| {
        b.drag(on(7.0, loud), on(7.3, loud + 14.0))
    });
    near(&line(&b, 1, 3, "audio:level").1, (5.0, -14.9));
    b.undo();
    // It is selected, and goes alone.
    b.action("edit.clear", Value::Null);
    assert_eq!(line(&b, 1, 3, "audio:level").1, []);
    assert_eq!(b.picture(), four().picture());

    b.take(Tool::Selection);
    b.drag(on(3.0, opaque), on(3.2, opaque + 14.0));
    let (value, keys) = line(&b, 0, 1, "transform:opacity");
    assert!(
        keys.is_empty() && (value.unwrap() - 65.0).abs() < 0.1,
        "{value:?}"
    );
    assert_eq!(b.picture(), four().picture());
    b.undo();
    // Farther below the clip is taken.
    b.drag(on(3.0, opaque + 25.0), on(3.0 + 6.0, opaque + 25.0));
    assert_eq!(b.picture()[0], "V1 0-2@4 4-6@4 6-8@4 8-10@4");
}

/// PR-PROGRAM-MONITOR-601, 606, 607 and 609 to 611: the nearest cut is trimmed by frames, the
/// playhead stays on it, each time is one step back, and a click in the timeline is the end of it.
#[test]
fn a_cut_is_trimmed_by_frames() {
    let mut b = four();
    b.look_at(3.88);
    b.action("edit.trim", Value::Null);
    b.frame(Vec::new());
    assert_eq!(b.now(), 4.0);
    let points = b.session.lock().points.clone().unwrap();
    assert_eq!((points.ends.len(), points.how), (4, bae_edit::Trim::Roll));
    for (by, there) in [(1, "2-4.04@4 4.04-6@4.04"), (-5, "2-3.84@4 3.84-6@3.84")] {
        b.action("edit.trim_by", json!({ "by": by }));
        b.frame(Vec::new());
        let is = format!("V1 0-2@4 {there} 6-8@4");
        assert_eq!(b.picture(), [is.clone(), is.replace('V', "A")]);
    }
    assert_eq!((b.now(), b.session.lock().trims), (3.84, Some(s(4.0))));
    b.click(at("V2", 1.0));
    assert_eq!(b.session.lock().trims, None);
    b.undo();
    b.undo();
    assert_eq!(b.picture(), four().picture());
    assert_eq!(b.now(), 3.84);
}

/// Not measured yet, but what everybody knows of it: Q and W take away what is before and behind
/// the playhead, E and its like bring a cut to it, `;` and `'` take away what is marked.
#[test]
fn to_the_playhead() {
    let done = |at: f64, id: &str, params: Value| {
        let mut b = four();
        b.look_at(at);
        b.action(id, params);
        b.frame(Vec::new());
        let there = b.picture();
        assert_eq!(there[1], there[0].replace('V', "A"));
        (there[0].clone(), b.now())
    };
    let trim = "edit.trim_to_playhead";
    let head = done(3.0, trim, json!({"side": "head", "close": true}));
    assert_eq!(head, ("V1 0-2@4 2-3@5 3-5@4 5-7@4".into(), 2.0));
    let tail = done(3.0, trim, json!({"side": "tail", "close": true}));
    assert_eq!(tail, ("V1 0-2@4 2-3@4 3-5@4 5-7@4".into(), 3.0));
    let gap = done(3.0, trim, json!({"side": "head"}));
    assert_eq!(gap, ("V1 0-2@4 3-4@5 4-6@4 6-8@4".into(), 3.0));
    let next = done(3.0, "edit.extend_edit", json!({"to": "next"}));
    assert_eq!(next, ("V1 0-2@4 2-3@4 3-6@3 6-8@4".into(), 3.0));
    let previous = done(3.0, "edit.extend_edit", json!({"to": "previous"}));
    assert_eq!(previous, ("V1 0-3@4 3-4@5 4-6@4 6-8@4".into(), 3.0));

    for (close, there) in [
        (false, "V1 0-1@4 3-4@5 4-6@4 6-8@4"),
        (true, "V1 0-1@4 1-2@5 2-4@4 4-6@4"),
    ] {
        let mut b = four();
        b.action("edit.lift", json!({ "close": close }));
        assert_eq!(b.picture(), four().picture());
        b.look_at(1.0);
        b.action("edit.mark", json!({"what": "in"}));
        b.look_at(2.96);
        b.action("edit.mark", json!({"what": "out"}));
        b.action("edit.lift", json!({ "close": close }));
        assert_eq!(b.picture(), [there.to_owned(), there.replace('V', "A")]);
        b.frame(Vec::new());
        assert_eq!(b.session.lock().marks(), (None, None));
        // One step back.
        b.undo();
        assert_eq!(b.picture(), four().picture());
    }
}

/// A click that is over within a frame, as on a slow computer, is one too.
#[test]
fn a_click_within_a_frame() {
    let mut b = four();
    let click = |b: &mut Bench, at: Pos2, button: PointerButton| {
        let of = |pressed| Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        b.frame(vec![Event::PointerMoved(at)]);
        b.frame(vec![of(true), of(false)]);
        b.frame(Vec::new());
    };
    click(&mut b, at("V1", 3.0), PointerButton::Primary);
    assert_eq!(b.picked(), "V1 2 A1 2");
    assert!(!b.panel.drafts() && b.said.is_empty());
    click(&mut b, pos2(ZERO + 500.0, 40.0), PointerButton::Primary);
    assert_eq!(b.now(), 5.0);
    assert!(!egui::Popup::is_any_open(&b.ctx));
    click(&mut b, at("V1", 5.0), PointerButton::Secondary);
    assert_eq!(b.picked(), "V1 4 A1 4");
    assert!(egui::Popup::is_any_open(&b.ctx));
}

/// PR-REMOVE-ATTRIBUTES-102 to 117: which boxes there are and what a click on them does, and what
/// is gone afterwards. What is pasted comes with its keyframes, at the same part of the clip.
#[test]
fn attributes_are_taken_and_given() {
    use crate::dialogs::attributes::{About, PASTE, REMOVE};
    use bae_ui_panels::table::Cell;

    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut b = four();
    bae_motion::effect::register_effect_commands(&mut b.commands, app.registry());
    let clip = |b: &Bench, i: usize| b.timeline().tracks[0].clips()[i].path.clone();
    let (third, fourth) = (clip(&b, 2), clip(&b, 3));
    for name in ["ADBE Echo", "ADBE Invert"] {
        b.run(
            "effect.apply",
            json!({"match_name": name, "layers": [third]}),
        );
    }
    let opacity = "transform:opacity";
    for (at, value) in [(4.5, 55.0), (5.5, 85.0)] {
        let value = bae_model::Value::Float(value);
        b.run(
            "attr.set_at",
            json!({"path": third, "attr": opacity, "time": s(at), "value": value, "auto_key": true}),
        );
    }
    b.frame(Vec::new());
    let effects = |b: &Bench, clip: &PrimPath| bae_motion::effect::effects_of(&b.stage, clip).len();
    let keys = |b: &Bench, clip: &PrimPath| -> Vec<f64> {
        let view = b.stage.prim(clip).unwrap();
        let spec = view.attr(opacity).cloned().unwrap_or_default();
        spec.keyframes.keys().map(|t| t.as_seconds()).collect()
    };
    let opened = |b: &Bench, window: &str| {
        let about = About::of(&b.stage, &b.session.lock(), window);
        let mut values = Values::new();
        about.opens(window, &mut values);
        (about, values)
    };
    let list = "video_list";
    let ticks = |about: &About, values: &Values| -> String {
        let all = (0..about.rows(list)).map(|i| match &about.row(list, i, values).cells[0] {
            Cell::On(true) => '1',
            Cell::On(false) => '0',
            _ => '-',
        });
        // Then the box over them.
        let over = match values.get("video_effects") {
            Some(Said::On(true)) => '1',
            Some(_) => '0',
            None => '-',
        };
        all.chain([' ', over]).collect()
    };
    let click = |about: &About, values: &mut Values, row: usize| {
        let (row, column, on) = (row.to_string(), "on", true);
        about.listed(list, &Listed::Switch { row, column, on }, values);
    };
    let over = |about: &About, values: &mut Values, on: bool| {
        values.insert("video_effects", Said::On(on));
        about.changed("video_effects", values);
    };
    let run = |b: &mut Bench, about: &About, window: &str, values: &Values| {
        let all = values.iter().map(|(id, v)| ((*id).to_owned(), v.json()));
        let done = about.runs(&b.stage, &b.session.lock(), window, &all.collect());
        let (id, params) = done.unwrap();
        b.run(id, params);
        b.frame(Vec::new());
    };

    // 102 to 105, and only the first one goes (106).
    b.click(at("V1", 5.0));
    let (about, mut values) = opened(&b, REMOVE);
    assert_eq!(ticks(&about, &values), "11 1");
    over(&about, &mut values, false);
    assert_eq!(ticks(&about, &values), "00 0");
    over(&about, &mut values, true);
    assert_eq!(ticks(&about, &values), "11 1");
    click(&about, &mut values, 1);
    assert_eq!(ticks(&about, &values), "10 -");
    assert!(!about.is_off(REMOVE, "motion") && about.is_off(REMOVE, "audio_effects"));
    let groups = [
        "motion",
        "opacity",
        "time",
        "volume",
        "channel_volume",
        "panner",
    ];
    for group in groups {
        assert_eq!(values.insert(group, Said::On(false)), Some(Said::On(true)));
    }
    run(&mut b, &about, REMOVE, &values);
    assert_eq!((effects(&b, &third), keys(&b, &third).len()), (1, 2));
    b.undo();
    assert_eq!(effects(&b, &third), 2);
    // Nothing is ticked: nothing happens (111). All of it (112).
    over(&about, &mut values, false);
    run(&mut b, &about, REMOVE, &values);
    assert_eq!((effects(&b, &third), keys(&b, &third).len()), (2, 2));
    let (about, values) = opened(&b, REMOVE);
    run(&mut b, &about, REMOVE, &values);
    assert_eq!((effects(&b, &third), keys(&b, &third).len()), (0, 0));
    b.undo();

    // Only its sound, only its picture (108, 109).
    b.click(at("V2", 1.0));
    b.with(Modifiers::ALT, |b| b.click(at("A1", 5.0)));
    let (about, values) = opened(&b, REMOVE);
    assert!(about.is_off(REMOVE, "motion") && about.is_off(REMOVE, "video_effects"));
    assert!(values["motion"] == Said::On(false) && values["volume"] == Said::On(true));
    assert_eq!(about.rows(list), 0);

    // One of two clips has them (110, 113 to 117).
    b.click(at("V1", 5.0));
    b.with(Modifiers::SHIFT, |b| b.click(at("V1", 7.0)));
    let (about, mut values) = opened(&b, REMOVE);
    assert_eq!(ticks(&about, &values), "-- 1");
    for is in ["0- -", "-- 1", "0- -"] {
        click(&about, &mut values, 0);
        assert_eq!(ticks(&about, &values), is);
    }
    over(&about, &mut values, true);
    assert_eq!(ticks(&about, &values), "11 1");
    over(&about, &mut values, false);
    assert_eq!(ticks(&about, &values), "00 0");

    // Copied from the third and pasted on the fourth, both from their fourth second on.
    b.click(at("V1", 5.0));
    b.action("edit.copy", Value::Null);
    b.click(at("V1", 7.0));
    let (about, mut values) = opened(&b, PASTE);
    assert_eq!(ticks(&about, &values), "11 1");
    values.insert("scale_times", Said::On(true));
    run(&mut b, &about, PASTE, &values);
    assert_eq!(
        (effects(&b, &fourth), keys(&b, &fourth)),
        (2, vec![4.5, 5.5])
    );
    b.undo();
    assert_eq!((effects(&b, &fourth), keys(&b, &fourth).len()), (0, 0));
}

/// A clip that was only cut is one again: of a picture and its sound at the same time, several
/// cuts too. Where something else goes on nothing is joined.
#[test]
fn cuts_that_go_through_are_joined() {
    let mut b = four();
    for at in [2.6, 3.2] {
        b.look_at(at);
        b.action("edit.add_edit", Value::Null);
    }
    b.frame(Vec::new());
    let there = "V1 0-2@4 2-2.6@4 2.6-3.2@4.6 3.2-4@5.2 4-6@4 6-8@4";
    assert_eq!(b.picture()[0], there);
    let join = |b: &mut Bench, at: f64| {
        b.look_at(at);
        b.action("edit.trim", Value::Null);
        b.action("edit.join", Value::Null);
        b.frame(Vec::new());
        b.picture()
    };
    let one = "V1 0-2@4 2-3.2@4 3.2-4@5.2 4-6@4 6-8@4";
    assert_eq!(join(&mut b, 2.6), [one, &one.replace('V', "A")]);
    assert_eq!(join(&mut b, 3.2), four().picture());
    let t = b.timeline();
    assert_eq!(t.linked(&t.tracks[0].clips()[1].path).len(), 2);
    // At two seconds another part of the film begins.
    b.look_at(2.0);
    b.action("edit.trim", Value::Null);
    let own = b.session.lock().points.clone().unwrap().ends;
    let t = b.timeline();
    assert!(bae_edit::Draft::new(&b.stage, &t).join(&own).is_err());
}

/// The kind of trimming is switched with a key; twice on a cut it is trimmed in the monitor.
#[test]
fn how_a_cut_is_trimmed() {
    use bae_edit::Trim;
    let mut b = four();
    b.click(at("V1", 3.98));
    let now = |b: &Bench| {
        let points = b.session.lock().points.clone().unwrap();
        (points.how, points.ends.len())
    };
    assert_eq!(now(&b), (Trim::Regular, 2));
    for is in [(Trim::Ripple, 2), (Trim::Roll, 4), (Trim::Regular, 2)] {
        b.action("edit.trim_type", Value::Null);
        assert_eq!(now(&b), is);
    }
    b.action("edit.trim_type", Value::Null);
    b.action("edit.trim_by", json!({"by": -5}));
    assert_eq!(b.picture()[0], "V1 0-2@4 2-3.8@4 3.8-5.8@4 5.8-7.8@4");
    assert_eq!(b.session.lock().trims, None);
    b.click(at("V1", 3.78));
    b.click(at("V1", 3.78));
    assert_eq!(b.session.lock().trims, Some(s(3.8)));
}

/// PR-TIMELINE-276 to 282: from the playhead on the picture stands still and its sound goes on, or
/// it does for two seconds in between. What stands still is linked with nothing, and what was
/// selected stays selected. The window says which frame it is (how it opens is
/// PR-FRAME-HOLD-101; what it does was not measured).
#[test]
fn a_frame_is_held() {
    let mut b = four();
    let held = |b: &Bench, kind| -> Vec<Option<f64>> {
        let t = b.timeline();
        let frame = t.sequence.frame_rate.frame_duration();
        let all = t.clips().filter(|(i, _)| t.tracks[*i].info.kind == kind);
        let shows = all.map(|(_, c)| Some((c.held(frame)?.as_seconds() * 100.0).round() / 100.0));
        shows.collect()
    };
    // How many each picture is linked with, itself too.
    let linked = |b: &Bench| -> Vec<usize> {
        let t = b.timeline();
        let all = t.tracks[0].clips().iter();
        all.map(|c| t.linked(&c.path).len().max(1)).collect()
    };
    // With its sound or the picture alone, in the clip or at its last frame.
    for (alone, at_) in [(false, 2.4), (true, 2.4), (false, 3.96)] {
        b.look_at(8.5);
        b.session.lock().selected.clear();
        let keys = if alone {
            Modifiers::ALT
        } else {
            Modifiers::NONE
        };
        b.with(keys, |b| b.click(at("V1", 3.0)));
        b.look_at(at_);
        b.action("edit.hold_frame", Value::Null);
        b.frame(Vec::new());
        let there = [
            format!("V1 0-2@4 2-{at_}@4 {at_}-4@{} 4-6@4 6-8@4", at_ + 2.0),
            "A1 0-2@4 2-4@4 4-6@4 6-8@4".to_owned(),
        ];
        assert_eq!(b.picture(), there);
        assert_eq!(held(&b, V), [None, None, Some(at_ + 2.0), None, None]);
        assert_eq!(linked(&b), [2, 2, 1, 2, 2]);
        assert_eq!(b.picked(), if alone { "V1 2" } else { "V1 2 A1 2" });
        assert_eq!(b.now(), at_);
        b.undo();
        assert_eq!(b.picture(), four().picture());
    }
    // Two seconds go in, on the track of the sound as nothing, also of a picture alone.
    for alone in [false, true] {
        b.session.lock().selected.clear();
        let keys = if alone {
            Modifiers::ALT
        } else {
            Modifiers::NONE
        };
        b.with(keys, |b| b.click(at("V1", 3.0)));
        b.look_at(2.4);
        b.action("edit.hold_frame", json!({"insert": true}));
        b.frame(Vec::new());
        let there = [
            "V1 0-2@4 2-2.4@4 2.4-4.4@4.4 4.4-6@4.4 6-8@4 8-10@4",
            "A1 0-2@4 2-2.4@4 4.4-6@4.4 6-8@4 8-10@4",
        ];
        assert_eq!(b.picture(), there);
        assert_eq!(held(&b, V)[2..4], [Some(4.4), None]);
        assert_eq!(linked(&b), [2, 2, 1, 2, 2, 2]);
        b.undo();
    }
    // At its first frame it goes in before the clip; beside what is selected nothing happens.
    b.look_at(2.0);
    b.action("edit.hold_frame", json!({"insert": true}));
    b.frame(Vec::new());
    let there = [
        "V1 0-2@4 2-4@4 4-6@4 6-8@4 8-10@4",
        "A1 0-2@4 4-6@4 6-8@4 8-10@4",
    ];
    assert_eq!(b.picture(), there);
    assert_eq!(held(&b, V)[1..3], [Some(4.0), None]);
    b.undo();
    b.look_at(4.5);
    b.action("edit.hold_frame", Value::Null);
    b.frame(Vec::new());
    assert_eq!(b.picture(), four().picture());
    b.session.lock().selected.clear();

    let text = |t: &str| Said::Text(t.into());
    assert_eq!(b.dialog("pr.frame_hold", &[]), None);
    b.click(at("V1", 2.5));
    b.look_at(2.6);
    for (says, is) in [
        (vec![], Some(4.6)),
        (vec![("where", text("in"))], Some(4.0)),
        (vec![("where", text("out"))], Some(5.96)),
        (vec![("where", text("playhead"))], Some(4.6)),
        // (The film says no rate: thirty a second.)
        (vec![("frame", text("00:00:05:06"))], Some(5.2)),
        (
            vec![("where", text("sequence")), ("frame", text("00:00:03:00"))],
            Some(5.0),
        ),
        (vec![("on", Said::On(false))], None),
    ] {
        b.dialog("pr.frame_hold", &says).unwrap();
        assert_eq!(held(&b, V), [None, is, None, None], "{says:?}");
    }
    assert_eq!(held(&b, A), [None; 4]);
}

/// As large as the frame, by itself or with its scale: all of the picture, or nothing left of
/// the frame. (Which of a clip's values Premiere changes was not measured.)
#[test]
fn a_picture_is_made_as_large_as_the_frame() {
    let mut b = four();
    for (side, n) in [("width", 960), ("height", 400)] {
        let value = json!({"type": "int", "value": n});
        b.run(
            "attr.set",
            json!({"path": "/film", "attr": side, "value": value}),
        );
    }
    b.click(at("V1", 2.5));
    let now = |b: &Bench| {
        let path = b.timeline().tracks[0].clips()[1].path.clone();
        let view = b.stage.prim(&path).unwrap();
        let fit = view.value("fit").and_then(|v| Some(v.as_str()?.to_owned()));
        let scale = view.value("transform:scale").cloned();
        (fit.unwrap_or_default(), scale)
    };
    let large = |n: f64| bae_model::Value::Vec2([n, n]);
    let how = |b: &mut Bench, how: &str| b.action("edit.fit_frame", json!({"how": how}));
    // 1920 × 1080.
    how(&mut b, "fit");
    assert_eq!(now(&b), (String::new(), Some(large(200.0))));
    how(&mut b, "scale");
    assert_eq!(now(&b).0, "scale_to_frame");
    how(&mut b, "scale");
    assert_eq!(now(&b).0, "none");
    how(&mut b, "scale");
    how(&mut b, "fill");
    assert_eq!(now(&b), ("none".to_owned(), Some(large(270.0))));
}

/// The clip that is selected shows what is in the source monitor or selected in the project, in
/// its place; and what is selected, or lies between the in and the out point, is copied into a
/// sequence of its own.
#[test]
fn clips_are_replaced_and_copied() {
    let mut b = four();
    b.run(
        "prim.create",
        json!({"path": "/other", "prim_type": "Asset"}),
    );
    let other: PrimPath = "/other".parse().unwrap();
    let source = SharedEdit::both().1;
    source.lock().show(&other);
    source.lock().sync(&b.stage);
    source.lock().mark((Some(s(1.0)), None));
    b.session.lock().source = Some(source.clone());
    b.click(at("V1", 2.5));
    let now = |b: &Bench| {
        let t = b.timeline();
        let clip = &t.tracks[0].clips()[1];
        assert_eq!(clip.source.as_ref(), Some(&other));
        b.picture()[0].clone()
    };
    b.action("edit.replace", json!({"from": "source"}));
    assert_eq!(now(&b), "V1 0-2@4 2-4@1 4-6@4 6-8@4");
    b.undo();
    source.lock().go_to(s(3.0));
    b.look_at(2.4);
    b.action("edit.replace", json!({"from": "source_frame"}));
    assert_eq!(now(&b), "V1 0-2@4 2-4@2.6 4-6@4 6-8@4");
    b.undo();
    b.session.lock().items = vec![other.clone()];
    b.action("edit.replace", json!({"from": "bin"}));
    assert_eq!(now(&b), "V1 0-2@4 2-4@1 4-6@4 6-8@4");
    b.undo();

    let made = |b: &Bench, name: &str| {
        let all = b.stage.prims_of(&bae_model::PrimType::SEQUENCE);
        let own = all.iter().filter_map(|p| Timeline::read(&b.stage, p));
        let own = own.into_iter().find(|t| t.sequence.name.ends_with(name));
        let own = own.unwrap_or_else(|| panic!("{name}"));
        let round = |t: Time| (t.as_seconds() * 100.0).round() / 100.0;
        let ends = |c: &query::Clip| (round(c.place.start()), round(c.place.end()));
        let ends: Vec<_> = own.clips().map(|(_, c)| ends(c)).collect();
        ends
    };
    b.action("edit.subsequence", Value::Null);
    assert_eq!(made(&b, "_Sub_01"), [(0.0, 2.0); 2]);
    b.session.lock().selected.clear();
    let path = b.timeline().sequence.path.clone();
    b.run(
        "sequence.mark",
        json!({"sequence": path, "from": s(3.0), "to": s(5.0)}),
    );
    b.frame(Vec::new());
    b.action("edit.subsequence", Value::Null);
    let half = [(0.0, 1.0), (1.0, 2.0)];
    assert_eq!(made(&b, "_Sub_02"), [half, half].concat());
    assert_eq!(b.picture(), four().picture());
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// Two seconds of nothing at 8000 a second.
fn quiet() -> Vec<u8> {
    let long: u32 = 2 * 8000 * 2;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + long).to_le_bytes());
    out.extend(b"WAVEfmt ");
    for n in [16_u32, 0x0001_0001, 8000, 16_000, 0x0010_0002] {
        out.extend(n.to_le_bytes());
    }
    out.extend(b"data");
    out.extend(long.to_le_bytes());
    out.resize(out.len() + long as usize, 0);
    out
}

/// A file from Finder let go over the tracks is in the project and in the sequence, there; one
/// step back takes both away. Where no sequence is open it makes one.
#[test]
fn files_from_outside() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    b.plain();
    let folder = std::env::temp_dir().join(format!("bae-dropped-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("quiet.wav");
    std::fs::write(&file, quiet()).unwrap();
    let (send, come) = std::sync::mpsc::channel();
    b.resources
        .insert(bae_ui::Actions::new(move |inv| _ = send.send(inv)));
    let drop = |b: &mut Bench, to: Pos2| {
        b.dropped = vec![std::sync::Arc::new(Dropped(file.clone()))];
        b.frame(vec![Event::PointerMoved(to)]);
        b.dropped.clear();
        let inv = come.recv_timeout(std::time::Duration::from_secs(20));
        let inv = inv.unwrap();
        assert_eq!(inv.id, "item.import", "{inv:?}");
        b.run(&inv.id, inv.params);
        b.frame(Vec::new());
        b.frame(Vec::new());
    };
    let footage = |b: &Bench| b.stage.prims_of(&bae_model::PrimType::ASSET).len();
    // (Over a picture track: its sound goes to the track with the same number.)
    drop(&mut b, at("V1", 1.0));
    let there = ["V1 0-4@4", "A1 0-1@4 1-3@0 3-4@7"];
    assert_eq!(
        (b.picture(), footage(&b)),
        (there.map(String::from).to_vec(), 2)
    );
    b.undo();
    let there = ["V1 0-4@4", "A1 0-4@4"];
    assert_eq!(
        (b.picture(), footage(&b)),
        (there.map(String::from).to_vec(), 1)
    );

    let sequence = b.timeline().sequence.path;
    b.run("prim.delete", json!({ "path": sequence }));
    b.frame(Vec::new());
    drop(&mut b, pos2(600.0, 200.0));
    assert_eq!(b.picture(), ["A1 0-2@0"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

impl Bench {
    /// The second pair is dragged by `to`, close to the playhead at 2.4 s; `keys`: those down when
    /// it is taken, on the way and when it is let go. What there is then and what is selected;
    /// and one step back brings all of it back.
    fn dragged(&mut self, to: egui::Vec2, keys: [Modifiers; 3]) -> (Vec<String>, String) {
        {
            let mut session = self.session.lock();
            session.selected.clear();
            session.snap = true;
        }
        let from = at("V1", 2.7);
        self.keys = keys[0];
        let press = self.button(from, true);
        self.frame(vec![Event::PointerMoved(from)]);
        self.frame(vec![press]);
        self.keys = keys[1];
        self.frame(vec![Event::PointerMoved(from + egui::vec2(10.0, 0.0))]);
        self.frame(vec![Event::PointerMoved(from + to)]);
        self.keys = keys[2];
        self.frame(vec![Event::PointerMoved(from + to)]);
        let release = self.button(from + to, false);
        self.frame(vec![release]);
        self.frame(Vec::new());
        self.keys = Modifiers::NONE;
        let is = (self.picture(), self.picked());
        if is.0 != four().picture() {
            self.undo();
            assert_eq!(self.picture(), four().picture());
        }
        is
    }
}

const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;
const CTRL: Modifiers = Modifiers::COMMAND;

fn lines(all: &[&str], picked: &str) -> (Vec<String>, String) {
    (
        all.iter().map(|l| (*l).to_owned()).collect(),
        picked.to_owned(),
    )
}

/// PR-TIMELINE-211 to 227 and 239: along its track. The keys that are down when it is let go
/// decide; with which it was taken, whether its sound comes too and what follows moves up.
#[test]
fn dragged_along_its_track() {
    let mut b = four();
    b.look_at(2.4);
    let mut go = |keys| b.dragged(egui::vec2(30.0, 0.0), keys);
    let there = [
        "V1 0-2@4 2.4-4.4@4 4.4-6@4.4 6-8@4",
        "A1 0-2@4 2.4-4.4@4 4.4-6@4.4 6-8@4",
    ];
    let both = lines(&there, "V1 2.4 A1 2.4");
    assert_eq!(go([NONE; 3]), both);
    // A key that is up again changed nothing.
    for key in [SHIFT, ALT, CTRL] {
        assert_eq!(go([NONE, key, NONE]), both, "{key:?}");
    }
    // With Shift it does not go to the side. Taken with Ctrl it is taken out first: into where it
    // was it comes back to where it was.
    let stays = (four().picture(), "V1 2 A1 2".to_owned());
    for keys in [[SHIFT; 3], [NONE, SHIFT, SHIFT], [CTRL; 3]] {
        assert_eq!(go(keys), stays, "{keys:?}");
    }
    // The same, and let go without the key: it covers what has moved up.
    let there = ["V1 0-2@4 2-4@4 4-6@4", "A1 0-2@4 2-4@4 4-6@4"];
    assert_eq!(go([CTRL, CTRL, NONE]), lines(&there, "V1 2 A1 2"));
    // Ctrl on the way: what follows makes room, and where it was there is nothing.
    let there = [
        "V1 0-2@4 2.4-4.4@4 6-8@4 8-10@4",
        "A1 0-2@4 2.4-4.4@4 6-8@4 8-10@4",
    ];
    assert_eq!(go([NONE, CTRL, CTRL]), lines(&there, "V1 2.4 A1 2.4"));
    // Taken with Alt the picture alone: a copy of it, or, once the key is up, itself.
    let sound = "A1 0-2@4 2-4@4 4-6@4 6-8@4";
    let copy = "V1 0-2@4 2-2.4@4 2.4-4.4@4 4.4-6@4.4 6-8@4";
    assert_eq!(go([ALT; 3]), lines(&[copy, sound], "V1 2"));
    let alone = "V1 0-2@4 2.4-4.4@4 4.4-6@4.4 6-8@4";
    assert_eq!(go([ALT, ALT, NONE]), lines(&[alone, sound], "V1 2.4"));
    // Alt on the way: a copy of both; what was selected stays it.
    let sounds = copy.replace('V', "A");
    assert_eq!(go([NONE, ALT, ALT]), lines(&[copy, &sounds], "V1 2 A1 2"));
}

/// PR-TIMELINE-228 to 238: the same up to V2, where only the picture goes.
#[test]
fn dragged_to_another_track() {
    let mut b = four();
    b.look_at(2.4);
    let up = at("V2", 3.0) - at("V1", 2.7);
    let mut go = |keys| b.dragged(up, keys);
    let there = [
        "V1 0-2@4 4-6@4 6-8@4",
        "V2 2.4-4.4@4",
        "A1 0-2@4 2.4-4.4@4 4.4-6@4.4 6-8@4",
    ];
    let both = lines(&there, "V2 2.4 A1 2.4");
    assert_eq!(go([NONE; 3]), both);
    for key in [SHIFT, ALT, CTRL] {
        assert_eq!(go([NONE, key, NONE]), both, "{key:?}");
    }
    let sound = "A1 0-2@4 2-4@4 4-6@4 6-8@4";
    let above = lines(&["V1 0-2@4 4-6@4 6-8@4", "V2 2-4@4", sound], "V2 2 A1 2");
    for keys in [[SHIFT; 3], [NONE, SHIFT, SHIFT], [CTRL; 3]] {
        assert_eq!(go(keys), above, "{keys:?}");
    }
    let there = [
        "V1 0-2@4 6-8@4 8-10@4",
        "V2 2.4-4.4@4",
        "A1 0-2@4 2.4-4.4@4 6-8@4 8-10@4",
    ];
    assert_eq!(go([NONE, CTRL, CTRL]), lines(&there, "V2 2.4 A1 2.4"));
    let pictures = "V1 0-2@4 2-4@4 4-6@4 6-8@4";
    let copy = "V2 2.4-4.4@4";
    assert_eq!(go([ALT; 3]), lines(&[pictures, copy, sound], "V1 2"));
    let sounds = "A1 0-2@4 2-2.4@4 2.4-4.4@4 4.4-6@4.4 6-8@4";
    let copies = lines(&[pictures, copy, sounds], "V1 2 A1 2");
    assert_eq!(go([NONE, ALT, ALT]), copies);
}

/// PR-TIMELINE-237: copies of a picture and its sound are linked with each other alone.
#[test]
fn a_copied_pair_is_a_pair() {
    let mut b = four();
    let clips = b.timeline().tracks[0].clips()[1].path.clone();
    let own = json!({"clips": [clips], "by": s(20.0), "copy": true});
    b.run("clip.move", own);
    let t = b.timeline();
    let copy = t.tracks[0].clips().last().unwrap();
    assert_eq!(t.linked(&copy.path).len(), 2);
    assert_eq!(t.linked(&clips).len(), 2);
}

/// PR-TIMELINE-239 to 241: from 11.33 points before the playhead to 12 behind it a clip sticks to
/// it, whichever way it comes; not where snapping is off.
#[test]
fn how_near_it_sticks() {
    let mut b = four();
    let from = at("V1", 2.7);
    // (Forty points to the right of where the second pair begins.)
    b.look_at(2.4);
    for (by, snap, is) in [
        (28.0, true, "2.28"),
        (29.0, true, "2.4"),
        (40.0, true, "2.4"),
        (51.0, true, "2.4"),
        (52.0, true, "2.4"),
        (53.0, true, "2.52"),
        (29.0, false, "2.28"),
        (51.0, false, "2.52"),
    ] {
        b.session.lock().snap = snap;
        b.drag(from, from + egui::vec2(by, 0.0));
        let there = format!("V1 0-2@4 {is}-");
        assert!(
            b.picture()[0].starts_with(&there),
            "{by}: {:?}",
            b.picture()
        );
        b.undo();
    }
}

/// What is selected already goes to another track with Shift as well; only a click takes it out.
/// (Measured with nothing selected before.)
#[test]
fn shift_on_what_is_selected() {
    let mut b = four();
    b.click(at("V1", 3.0));
    assert_eq!(b.picked(), "V1 2 A1 2");
    b.with(SHIFT, |b| b.drag(at("V1", 3.0), at("V2", 3.4)));
    let there = [
        "V1 0-2@4 4-6@4 6-8@4",
        "V2 2-4@4",
        "A1 0-2@4 2-4@4 4-6@4 6-8@4",
    ];
    assert_eq!((b.picture(), b.picked()), lines(&there, "V2 2 A1 2"));
    b.with(SHIFT, |b| b.click(at("V2", 3.0)));
    assert_eq!(b.picked(), "");
    // (Not where the last one was: two clicks there are a double click.)
    b.with(SHIFT, |b| b.click(at("V2", 2.5)));
    b.with(SHIFT, |b| b.click(at("V1", 1.0)));
    assert_eq!(b.picked(), "V1 0 V2 2 A1 0 A1 2");
}

/// PR-TIMELINE-302 to 306: the markers behind what is deleted go along, one in it stays. The
/// playhead goes to where that began; an undo leaves it there.
#[test]
fn markers_go_along_where_clips_go() {
    let mut b = four();
    let sequence = b.timeline().sequence.path;
    for time in [1.9, 5.32] {
        b.run("marker.add", json!({"owner": sequence, "time": s(time)}));
    }
    let marks = |b: &Bench| {
        let all = bae_edit::query::markers(&b.stage, &sequence);
        let time = |t: Time| (t.as_seconds() * 100.0).round() / 100.0;
        all.iter().map(|m| time(m.time)).collect::<Vec<_>>()
    };
    for (along, clip, after, now) in [
        (true, 3.0, [1.9, 3.32], 2.0),
        (true, 1.0, [1.9, 3.32], 0.0),
        (false, 3.0, [1.9, 5.32], 2.0),
        (false, 1.0, [1.9, 5.32], 0.0),
    ] {
        if b.session.lock().markers_along != along {
            b.action("edit.markers_along", Value::Null);
        }
        b.look_at(5.32);
        b.click(at("V1", clip));
        b.action("edit.ripple_delete", Value::Null);
        assert_eq!(b.timeline().duration(), s(6.0));
        assert_eq!((marks(&b), b.now()), (after.to_vec(), now));
        assert_eq!(b.picked(), "");
        assert!(b.stage.undo(&b.author).is_some());
        b.frame(Vec::new());
        assert_eq!((marks(&b), b.now()), (vec![1.9, 5.32], now));
        b.action("edit.deselect_all", Value::Null);
    }
}

/// PR-TIMELINE-283 to 301: a transition of sounds goes on the cut the playhead is near, by what is
/// seen and not by the time, on the tracks that are targeted; of clips that are selected on their
/// free ends.
#[test]
fn a_transition_needs_a_cut_nearby() {
    let mut b = four();
    let goes = |b: &mut Bench, params: Value| {
        b.action("edit.transition", params);
        let t = b.timeline();
        let mut all = Vec::new();
        for (track, c) in t.clips() {
            let kind = t.tracks[track].info.kind.as_str();
            let start = c.place.start().as_seconds().round();
            for (fade, edge) in [(&c.transition_in, "in"), (&c.transition_out, "out")] {
                if fade.is_some() {
                    all.push(format!("{kind} {start} {edge}"));
                }
            }
        }
        if !all.is_empty() {
            assert!(b.stage.undo(&b.author).is_some());
            b.frame(Vec::new());
        }
        all.join(", ")
    };
    let sound = json!({"of": "audio"});
    // (A second is a hundred points: fifteen are three frames and a little.)
    for (scale, now, wanted) in [
        (100.0, 2.0, "audio 2 in"),
        (100.0, 2.12, "audio 2 in"),
        (100.0, 1.88, "audio 2 in"),
        (100.0, 2.16, ""),
        (100.0, 1.84, ""),
        (50.0, 2.28, "audio 2 in"),
        (50.0, 2.32, ""),
        (100.0, 2.6, ""),
        (100.0, 0.0, "audio 0 in"),
        (100.0, 8.0, "audio 6 out"),
    ] {
        b.session.lock().view().unwrap().scale = scale;
        b.look_at(now);
        assert_eq!(goes(&mut b, sound.clone()), wanted, "{now} at {scale}");
        assert_eq!(b.now(), now);
    }
    b.session.lock().view().unwrap().scale = 100.0;
    b.look_at(2.6);
    b.click(at("A1", 3.0));
    assert_eq!(goes(&mut b, sound.clone()), "");
    assert_eq!(b.picked(), "V1 2 A1 2");
    b.click(at("A1", 1.0));
    assert_eq!(goes(&mut b, sound.clone()), "audio 0 in");
    // The end of a clip is selected: of the sounds, and of both.
    b.click(at("A1", 2.05));
    assert!(b.session.lock().points.is_some());
    assert_eq!(goes(&mut b, sound.clone()), "audio 2 in");
    b.click(at("A1", 2.05));
    assert_eq!(goes(&mut b, Value::Null), "video 2 in, audio 2 in");
    // The tracks.
    b.action("edit.deselect_all", Value::Null);
    b.look_at(2.0);
    let target = |b: &mut Bench, of: &str| b.action("edit.target", json!({"of": of}));
    target(&mut b, "audio");
    assert_eq!(goes(&mut b, sound.clone()), "");
    target(&mut b, "video");
    assert_eq!(goes(&mut b, sound.clone()), "");
    target(&mut b, "audio");
    assert_eq!(goes(&mut b, sound), "audio 2 in");
}

/// PR-TIMELINE-270 to 275: twice as large, half as large, the playhead in the middle as far as
/// there is something before it.
#[test]
fn the_keys_zoom_by_two() {
    let mut b = four();
    b.look_at(2.4);
    b.action("edit.zoom_fit", Value::Null);
    let seen = |b: &Bench| {
        let mut session = b.session.lock();
        let view = session.view().unwrap();
        let middle = view.from.as_seconds() + f64::from(view.wide) / 2.0 / view.scale;
        (view.scale, view.from, (middle * 100.0).round() / 100.0)
    };
    let (fits, from, _) = seen(&b);
    assert_eq!(from, Time::ZERO);
    for (key, times) in [
        ("in", 2.0),
        ("in", 4.0),
        ("out", 2.0),
        ("out", 1.0),
        ("out", 0.5),
    ] {
        b.action(&format!("edit.zoom_{key}"), Value::Null);
        let (scale, from, middle) = seen(&b);
        assert!((scale / fits - times).abs() < 1e-9, "{key}: {scale}");
        match times > 1.0 {
            true => assert_eq!(middle, 2.4),
            false => assert_eq!(from, Time::ZERO),
        }
        assert_eq!(b.now(), 2.4);
    }
    b.action("edit.zoom_fit", Value::Null);
    assert_eq!(seen(&b).0, fits);
}

/// PR-SOURCE-MONITOR-328 and 329: from the picture in the source monitor to where it is next in
/// the sequence; after the last such place to the first.
#[test]
fn reverse_match_goes_to_the_next_use() {
    let mut b = four();
    let source = SharedEdit::both().1;
    source.lock().show(&"/film".parse().unwrap());
    source.lock().sync(&b.stage);
    // (All four begin with the fourth second of the source.)
    source.lock().go_to(s(4.6));
    b.session.lock().source = Some(source);
    let back = json!({"to": "sequence"});
    b.look_at(3.0);
    for now in [4.6, 6.6, 0.6, 2.6] {
        b.action("edit.match_frame", back.clone());
        assert_eq!(b.now(), now);
    }
}

/// Replace With BAE Composition: the pictures become a comp that is shown in their place and
/// opened; the sounds stay. Edit Original opens it again, at what is under the playhead. (How
/// Premiere does it was not measured.)
#[test]
fn clips_become_a_comp() {
    let mut b = four();
    b.click(at("V1", 3.0));
    b.with(Modifiers::SHIFT, |b| b.click(at("V1", 5.0)));
    b.action("edit.to_comp", Value::Null);
    let t = b.timeline();
    let ends = |c: &query::Clip| (c.place.start(), c.place.end());
    let [pictures, sounds] =
        [0, 2].map(|i| t.tracks[i].clips().iter().map(ends).collect::<Vec<_>>());
    assert_eq!(
        pictures,
        [(s(0.0), s(2.0)), (s(2.0), s(6.0)), (s(6.0), s(8.0))]
    );
    assert_eq!(sounds.len(), 4);
    b.said.clear();
    b.frame(Vec::new());
    b.frame(Vec::new());
    assert_eq!(b.said, [bae_ui::action::ids::SHOW]);
    assert_eq!(b.picked(), "V1 2");
    b.said.clear();
    b.action("edit.open_original", Value::Null);
    assert_eq!(b.said, [bae_ui::action::ids::SHOW]);
    // A film has nowhere to be opened yet.
    b.click(at("V1", 1.0));
    b.said.clear();
    b.action("edit.open_original", Value::Null);
    let show = bae_ui::action::ids::SHOW;
    assert!(!b.said.iter().any(|s| s == show), "{:?}", b.said);
}

/// PR-PROJECT-181 to 184: what is selected in the project goes into a new bin; the clips still
/// show it. One step to undo, on purpose: Premiere has two.
#[test]
fn a_bin_of_what_is_selected() {
    let mut b = four();
    let film: PrimPath = "/film".parse().unwrap();
    b.session.lock().items = vec![film.clone()];
    b.action("edit.new_bin", json!({"with": "selection"}));
    let shown = b.timeline().tracks[0].clips()[0].source.clone().unwrap();
    assert_eq!(shown.name(), "film");
    let bin = shown.parent().unwrap();
    assert!(!bin.is_root() && !b.stage.has_prim(&film));
    b.undo();
    assert!(b.stage.has_prim(&film) && !b.stage.has_prim(&bin));
    let keys = b.session.lock().habits.keymap();
    let own = |chord: &str| {
        let chord = bae_ui::Chord::parse(chord).unwrap();
        let all = keys.bindings.iter().filter(|k| k.chord == chord);
        all.map(|k| (k.action.clone(), k.when.is_some()))
            .collect::<Vec<_>>()
    };
    assert_eq!(own("Shift+B"), [("edit.new_bin".to_owned(), true)]);
}

/// PR-TIMELINE-252 to 264: what is under the playhead is selected once it is somewhere else,
/// whichever of the two halves is targeted; by hand something else can be selected meanwhile.
#[test]
fn the_selection_follows_the_playhead() {
    let mut b = four();
    let go = |b: &mut Bench, to: f64| {
        b.look_at(to);
        b.frame(Vec::new());
        b.picked()
    };
    assert_eq!(go(&mut b, 2.4), "");
    b.action("edit.follow", Value::Null);
    assert_eq!(b.picked(), "V1 2 A1 2");
    assert_eq!(go(&mut b, 2.44), "V1 2 A1 2");
    b.action("edit.go", json!({"to": "next"}));
    b.frame(Vec::new());
    assert_eq!((b.now(), b.picked()), (4.0, "V1 4 A1 4".to_owned()));
    b.click(at("V2", 1.0));
    b.frame(Vec::new());
    assert_eq!((b.now(), b.picked()), (4.0, String::new()));
    assert_eq!(go(&mut b, 5.6), "V1 4 A1 4");
    // Behind the last one there is nothing.
    assert_eq!(go(&mut b, 8.0), "V1 4 A1 4");
    assert_eq!(go(&mut b, 6.64), "V1 6 A1 6");
    let target = |b: &mut Bench, of: &str| b.action("edit.target", json!({"of": of}));
    target(&mut b, "audio");
    assert_eq!(go(&mut b, 0.68), "V1 0 A1 0");
    target(&mut b, "audio");
    target(&mut b, "video");
    assert_eq!(go(&mut b, 3.0), "V1 2 A1 2");
    target(&mut b, "audio");
    assert_eq!(go(&mut b, 6.76), "V1 6 A1 6");
    // Off: what is selected stays, wherever it goes.
    assert_eq!(go(&mut b, 0.68), "V1 0 A1 0");
    b.action("edit.follow", Value::Null);
    assert_eq!(go(&mut b, 2.0), "V1 0 A1 0");
}

/// PR-TIMELINE-242 to 251: E brings the ends that are selected to the playhead, as they were
/// selected; not into another clip.
#[test]
fn a_selected_end_goes_to_the_playhead() {
    let mut b = four();
    let before = b.picture();
    let none = Modifiers::NONE;
    let rest = "4-6@4 6-8@4";
    for (now, click, keys, first) in [
        (2.4, None, none, "0-2@4 2-4@4"),
        (2.4, Some(3.0), none, "0-2@4 2-4@4"),
        (1.76, Some(1.95), none, "0-1.76@4 2-4@4"),
        (2.4, Some(2.05), none, "0-2@4 2.4-4@4.4"),
        (2.4, Some(2.0), Modifiers::COMMAND, "0-2.4@4 2.4-4@4.4"),
        (2.4, Some(1.95), none, "0-2@4 2-4@4"),
        (1.76, Some(2.05), none, "0-2@4 2-4@4"),
        (2.0, Some(2.0), Modifiers::COMMAND, "0-2@4 2-4@4"),
    ] {
        b.action("edit.deselect_all", Value::Null);
        b.look_at(now);
        // (Elsewhere first: two clicks near each other are a double click.)
        b.click(at("V2", 7.0));
        if let Some(x) = click {
            b.with(keys, |b| b.click(at("V1", x)));
        }
        b.action("edit.extend_edit", Value::Null);
        let wanted = [format!("V1 {first} {rest}"), format!("A1 {first} {rest}")];
        assert_eq!(b.picture(), wanted, "{now} {click:?}");
        assert_eq!(b.now(), now);
        if b.picture() != before {
            b.undo();
        }
        assert_eq!(b.picture(), before);
    }
    // The picture alone.
    b.click(at("V2", 7.0));
    b.look_at(2.4);
    b.with(Modifiers::ALT, |b| b.click(at("V1", 2.05)));
    b.action("edit.extend_edit", Value::Null);
    assert_eq!(b.picture()[0], format!("V1 0-2@4 2.4-4@4.4 {rest}"));
    assert_eq!(b.picture()[1], before[1]);
}

/// PR-TIMELINE-247 to 249 and 251: an end that cannot move says why, once; one that is there
/// already says nothing.
#[test]
fn a_blocked_trim_says_why() {
    let mut b = four();
    let notice = bae_ui::action::ids::NOTICE;
    let says = |b: &mut Bench, now: f64, x: f64, keys: Modifiers| {
        b.click(at("V2", 7.0));
        b.look_at(now);
        b.with(keys, |b| b.click(at("V1", x)));
        b.said.clear();
        let before = b.picture();
        b.action("edit.extend_edit", Value::Null);
        let moved = b.picture() != before;
        (moved, b.said.iter().filter(|s| *s == notice).count())
    };
    let (none, both) = (Modifiers::NONE, Modifiers::COMMAND);
    assert_eq!(says(&mut b, 2.4, 1.95, none), (false, 1));
    assert_eq!(says(&mut b, 1.76, 2.05, none), (false, 1));
    assert_eq!(says(&mut b, 2.0, 2.0, both), (false, 0));
    // The first of two ends with its source: both cannot go on.
    let mut b = Bench::new();
    let track = |b: &Bench, kind| b.track(kind, 1);
    let (video, audio) = (track(&b, TrackKind::Video), track(&b, TrackKind::Audio));
    b.run(
        "clip.place",
        json!({
            "source": "/film", "at": s(0.0), "source_in": s(18.0), "source_out": s(20.0),
            "video": video, "audio": audio,
        }),
    );
    b.film(2.0, 4.0);
    b.plain();
    assert_eq!(says(&mut b, 2.4, 2.0, both), (false, 1));
    assert_eq!(says(&mut b, 1.6, 2.0, both), (true, 0));
}
