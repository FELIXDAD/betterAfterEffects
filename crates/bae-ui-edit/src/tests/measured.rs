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

    fn look_at(&mut self, seconds: f64) {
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
