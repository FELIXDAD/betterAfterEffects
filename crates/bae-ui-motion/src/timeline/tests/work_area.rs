//! The work area bar against After Effects 26.2.1 (what a mouse did there:
//! `docs/reference/ae/interaction/work-area.md`).

use super::*;

/// The comp measured in After Effects: 10 s at 30 fps; a layer from 2.5 to 6.5 s with a
/// marker at 4.6 s and keyframes at 3.2 and 5.4 s; a comp marker at 4 s; the time at 7.5 s.
struct Area {
    h: H,
    tl: TimelinePanel,
    second: f32,
}

const FRAME: i64 = SEC / 30;

impl Area {
    fn new(keyframes_open: bool) -> Self {
        let mut h = H::new();
        let (comp, layer) = (h.comp.clone(), h.layer.clone());
        let at = |frames: i64| frames * FRAME;
        let span = json!({"layers": [layer], "in_point": at(75), "out_point": at(195)});
        h.run("layer.trim", span);
        h.run("marker.add", json!({"owner": comp, "time": at(120)}));
        h.run("marker.add", json!({"owner": layer, "comp_time": at(138)}));
        h.keys(ROT, &[(3.2, float(10.0)), (5.4, float(90.0))]);
        let info = query::comp_info(&h.stage, &comp).unwrap();
        h.session().lock().set_time(&info, Time(at(225)));
        let mut tl = h.bars();
        if !keyframes_open {
            h.session().lock().reveal.clear();
            h.frame(&mut tl, Vec::new(), Modifiers::NONE);
            h.frame(&mut tl, Vec::new(), Modifiers::NONE);
        }
        let second = x_of(&tl, 1.0) - x_of(&tl, 0.0);
        Self { h, tl, second }
    }

    /// The work area, in frames.
    fn now(&self) -> (i64, i64) {
        let info = query::comp_info(&self.h.stage, &self.h.comp).unwrap();
        (info.work_area.start.0 / FRAME, info.work_area.end.0 / FRAME)
    }

    fn time(&self) -> i64 {
        self.h.session().lock().time(&self.h.comp).0 / FRAME
    }

    fn set(&mut self, start: i64, end: i64) {
        let area = json!({"comp": self.h.comp, "start": start * FRAME, "end": end * FRAME});
        self.h.run("comp.set_work_area", area);
        self.h.frame(&mut self.tl, Vec::new(), Modifiers::NONE);
    }

    fn at(&self, frame: f32) -> Pos2 {
        let y = self.tl.last_work_area.unwrap().center().y;
        pos2(x_of(&self.tl, 0.0) + frame / 30.0 * self.second, y)
    }

    /// Drags from one frame to `off` points beside another, with Shift or without.
    fn drag(&mut self, from: f32, to: f32, off: f32, shift: bool) -> (i64, i64) {
        let mods = match shift {
            true => Modifiers::SHIFT,
            false => Modifiers::NONE,
        };
        let (from, to) = (self.at(from), self.at(to) + vec2(off, 0.0));
        let r = self.h.drag(&mut self.tl, from, to, mods);
        self.h.apply(&r);
        self.h.frame(&mut self.tl, Vec::new(), Modifiers::NONE);
        self.now()
    }

    fn right_click(&mut self, at: Pos2) -> Vec<String> {
        let right = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let press = vec![Event::PointerMoved(at), right(true)];
        self.h.painted_text = Some(Vec::new());
        self.h.frame(&mut self.tl, press, Modifiers::NONE);
        self.h
            .frame(&mut self.tl, vec![right(false)], Modifiers::NONE);
        self.h.frame(&mut self.tl, Vec::new(), Modifiers::NONE);
        self.h.frame(&mut self.tl, Vec::new(), Modifiers::NONE);
        let text = self.h.painted_text.take().unwrap();
        text.into_iter().map(|(s, _)| s).collect()
    }
}

#[test]
fn shift_snaps_the_ends_of_the_work_area() {
    for open in [true, false] {
        let mut a = Area::new(open);
        for off in [-6.0, 6.0] {
            // The start: everything as it is.
            for to in [0, 75, 120, 138, 195, 225] {
                a.set(30, 240);
                let got = a.drag(30.0, to as f32, off, true);
                assert_eq!(got, (to, 240), "the start to {to} {off:+} pt, {open}");
            }
            // The end: the frame of a comp marker and of the time indicator is in.
            for (to, is) in [
                (75, 75),
                (120, 121),
                (138, 138),
                (195, 195),
                (225, 226),
                (300, 300),
            ] {
                if to == 300 && off > 0.0 {
                    continue;
                }
                a.set(30, 240);
                let got = a.drag(240.0, to as f32, off, true);
                assert_eq!(got, (30, is), "the end to {to} {off:+} pt, {open}");
            }
            // Keyframes count while their property is open.
            for key in [96, 162] {
                a.set(30, 240);
                let start = a.drag(30.0, key as f32, off, true).0;
                a.set(30, 240);
                let end = a.drag(240.0, key as f32, off, true).1;
                assert_eq!((start == key, end == key), (open, open), "{key} {off:+} pt");
            }
        }
        // Not without Shift, and not from further than 21 points.
        a.set(30, 240);
        let free = (-6.0 / a.second * 30.0).round() as i64;
        assert_eq!(a.drag(30.0, 75.0, -6.0, false), (75 + free, 240));
        for (off, snaps) in [(-21.0, true), (-23.0, false)] {
            a.set(30, 240);
            assert_eq!(a.drag(30.0, 75.0, off, true).0 == 75, snaps, "{off} pt");
        }
        // All of it goes by its start; its end finds nothing.
        a.set(60, 150);
        assert_eq!(a.drag(90.0, 105.0, 6.0, true), (75, 165));
        if !open {
            a.set(60, 150);
            let got = a.drag(90.0, 135.0, -6.0, true);
            assert_eq!(got, (105 + free, 195 + free));
        }
    }
}

#[test]
fn the_middle_of_a_whole_work_area_is_the_ruler() {
    let mut a = Area::new(false);
    a.set(0, 300);
    let at = a.at(90.0);
    a.h.click(&mut a.tl, at, Modifiers::NONE);
    assert_eq!((a.now(), a.time()), ((0, 300), 90));
    assert_eq!((a.drag(90.0, 105.0, 0.0, false), a.time()), ((0, 300), 105));
    // Beside a shorter one, too.
    a.set(30, 240);
    let at = a.at(276.0);
    a.h.click(&mut a.tl, at, Modifiers::NONE);
    assert_eq!((a.now(), a.time()), ((30, 240), 276));
    // On it a click leaves the time alone.
    let at = a.at(90.0);
    a.h.click(&mut a.tl, at, Modifiers::NONE);
    assert_eq!((a.now(), a.time()), ((30, 240), 276));
    // An end still drags from the whole comp.
    a.set(0, 300);
    assert_eq!(a.drag(0.0, 24.0, 0.0, false), (24, 300));
}

#[test]
fn the_info_panel_follows_a_dragged_work_area() {
    let mut a = Area::new(false);
    a.set(30, 240);
    let (from, to) = (a.at(30.0), a.at(55.0));
    a.h.frame(&mut a.tl, vec![Event::PointerMoved(from)], Modifiers::NONE);
    let down = button(from, true, Modifiers::NONE);
    a.h.frame(&mut a.tl, vec![down], Modifiers::NONE);
    a.h.frame(
        &mut a.tl,
        vec![Event::PointerMoved(from + vec2(8.0, 0.0))],
        Modifiers::NONE,
    );
    a.h.frame(&mut a.tl, vec![Event::PointerMoved(to)], Modifiers::NONE);
    a.h.frame(&mut a.tl, Vec::new(), Modifiers::NONE);
    let session = a.h.session();
    let lines = crate::ae_panels::info::message_lines(&a.h.stage, &session.lock());
    let ae = [
        "Start: 0:00:01:25, End: 0:00:07:29",
        "Work Area Duration: 0:00:06:05",
    ];
    assert_eq!(lines, ae);
    assert_eq!(a.now(), (30, 240), "nothing is set yet");
}

#[test]
fn the_work_area_bar_has_its_menu() {
    let mut a = Area::new(false);
    a.set(30, 240);
    let lines = [
        "Lift Work Area",
        "Extract Work Area",
        "Trim Comp to Work Area",
        "Create Protected Region from Work Area",
    ];
    let has = |text: &[String]| lines.map(|l| text.iter().any(|t| t == bae_ui::tr(l)));
    // Not on an end (AE).
    let end = a.at(30.0) - vec2(3.0, 0.0);
    assert_eq!(has(&a.right_click(end)), [false; 4]);
    let on = a.at(90.0);
    assert_eq!(has(&a.right_click(on)), [true; 4]);
    assert_eq!(a.now(), (30, 240));
}
