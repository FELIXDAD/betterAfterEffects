//! A small timeline beside the rows of a panel: a ruler, the keys of each row, the playhead
//! through all of them, and a bar that zooms. The panel draws its rows and hands each one's
//! right part to [`KeyLanes::row`]; what the user did comes from [`KeyLanes::finish`], for the
//! craft to run (`key.move` moves keys of anything).

use std::collections::BTreeSet;

use bae_model::{FrameRate, Interpolation, Keyframe, PrimPath, Time, TimeRange};
use bae_ui::theme::color as colors;
use egui::{
    Align2, Color32, CursorIcon, FontId, Modifiers, Painter, Pos2, Rangef, Rect, Response, Sense,
    Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use serde::Serialize;

use crate::rail::{Seen, rail};

/// How near to the playhead a dragged key sticks to it, in points.
const STICKS: f32 = 6.0;

/// A key: as `key.move` and the other commands want it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct KeyAt {
    pub path: PrimPath,
    pub attr: String,
    /// In the time of what it belongs to.
    pub time: Time,
}

impl From<&KeyAt> for bae_motion::KeyRef {
    fn from(k: &KeyAt) -> Self {
        bae_motion::KeyRef::new(k.path.clone(), k.attr.clone(), k.time)
    }
}

/// A key in a row.
pub struct LaneKey<'a> {
    pub id: KeyAt,
    /// Where it is on the ruler.
    pub at: Time,
    pub key: &'a Keyframe,
}

/// What is shown this frame.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    /// All there is to be seen: the clip, the layer.
    pub whole: TimeRange,
    pub now: Time,
    pub rate: FrameRate,
    /// What the first frame is called.
    pub zero: Time,
    /// From the left edge to the right.
    pub x: Rangef,
}

/// What the user did, once it is done.
#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    /// The playhead goes there.
    Went(Time),
    /// These keys go so much later, on the ruler.
    Moved(Vec<KeyAt>, Time),
}

#[derive(Default)]
pub struct KeyLanes {
    seen: Option<Seen>,
    selected: BTreeSet<KeyAt>,
    grip: Option<Grip>,
    /// The keys of this frame and where they are.
    drawn: Vec<(KeyAt, Pos2)>,
    did: Option<Did>,
}

enum Grip {
    Keys {
        from: f32,
        /// The one that was pressed, on the ruler.
        at: Time,
        by: Time,
    },
    Frame {
        start: Pos2,
        before: BTreeSet<KeyAt>,
    },
}

impl Span {
    fn part(&self, seen: Seen) -> (f64, f64) {
        let long = (self.whole.end - self.whole.start).as_seconds().max(1e-6);
        let from = self.whole.start.as_seconds() + f64::from(seen.0) * long;
        (
            from,
            f64::from(self.x.span().max(1.0)) / (f64::from(seen.1 - seen.0) * long),
        )
    }

    fn at(&self, seen: Seen, t: Time) -> f32 {
        let (from, scale) = self.part(seen);
        self.x.min + ((t.as_seconds() - from) * scale) as f32
    }

    fn time(&self, seen: Seen, x: f32) -> Time {
        let (from, scale) = self.part(seen);
        self.on_frame(Time::from_seconds(from + f64::from(x - self.x.min) / scale))
    }

    fn on_frame(&self, t: Time) -> Time {
        let frame = self.rate.frame_duration();
        let frames = (t.0 as f64 / frame.0 as f64).round() as i64;
        self.rate.frame_to_time(frames)
    }
}

impl KeyLanes {
    pub fn selected(&self) -> &BTreeSet<KeyAt> {
        &self.selected
    }

    pub fn select(&mut self, keys: BTreeSet<KeyAt>) {
        self.selected = keys;
    }

    fn seen(&self) -> Seen {
        self.seen.unwrap_or((0.0, 1.0))
    }

    /// Before the rows of a frame: the ruler in `area`, along which the playhead follows the
    /// pointer.
    pub fn ruler(&mut self, ui: &Ui, area: Rect, span: &Span) {
        self.drawn.clear();
        let seen = self.seen();
        let p = ui.painter_at(area.expand2(vec2(1.0, 0.0)));
        let r = ui.interact(area, ui.id().with("key ruler"), Sense::click_and_drag());
        if let Some(at) = r
            .interact_pointer_pos()
            .filter(|_| r.is_pointer_button_down_on())
        {
            let to = span.time(seen, at.x);
            let last = span.whole.end - span.rate.frame_duration();
            self.did = Some(Did::Went(to.min(last).max(span.whole.start)));
        }
        let (_, scale) = span.part(seen);
        let frame = span.rate.frame_duration().as_seconds() * scale;
        let second = span.rate.as_f64().round() as i64;
        let (big, parts) = crate::rail::step(frame, second, 90.0);
        let first = span
            .rate
            .time_to_frame(span.time(seen, span.x.min))
            .div_euclid(big)
            * big;
        let last = span.rate.time_to_frame(span.time(seen, span.x.max)) + 1;
        let zero = span.rate.time_to_frame(span.zero);
        let line = Stroke::new(1.0, colors::TEXT_DISABLED);
        for n in (first..=last).step_by(big.max(1) as usize) {
            for part in 0..parts {
                let x = span.at(seen, span.rate.frame_to_time(n + big * part / parts));
                let high = if part == 0 { 8.0 } else { 4.0 };
                p.vline(x, area.bottom() - high..=area.bottom(), line);
            }
            let x = span.at(seen, span.rate.frame_to_time(n));
            let text = bae_ui::widgets::timecode(n + zero, span.rate.as_f64());
            let at = pos2(x + 3.0, area.top() + 6.0);
            let font = FontId::proportional(10.0);
            p.text(at, Align2::LEFT_CENTER, text, font, colors::TEXT_DIM);
        }
        let x = span.at(seen, span.now);
        let low = area.bottom();
        let head = [
            (-5.5, -11.0),
            (5.5, -11.0),
            (5.5, -5.0),
            (0.0, 0.0),
            (-5.5, -5.0),
        ];
        let head = head.map(|(dx, dy)| pos2(x + dx, low + dy)).to_vec();
        p.add(Shape::convex_polygon(head, colors::PLAYHEAD, Stroke::NONE));
    }

    /// The keys of one row, in the right part of it; what stands there of each, for the menu a
    /// right click opens. (That selects the key first, unless it is.)
    pub fn row<'k>(
        &mut self,
        ui: &Ui,
        rect: Rect,
        span: &Span,
        keys: impl Iterator<Item = LaneKey<'k>>,
    ) -> Vec<Response> {
        let seen = self.seen();
        let more = ui
            .input(|i| i.modifiers)
            .matches_logically(Modifiers::SHIFT);
        let start = ui.input(|i| i.pointer.press_origin());
        let back = ui.interact(
            rect,
            ui.id().with(("keys", rect.top() as i32)),
            Sense::drag(),
        );
        if back.drag_started()
            && let Some(start) = start
        {
            let before = match more {
                true => self.selected.clone(),
                false => BTreeSet::new(),
            };
            self.selected.clone_from(&before);
            self.grip = Some(Grip::Frame { start, before });
        }
        let p = ui.painter_at(rect);
        let by = match self.grip {
            Some(Grip::Keys { by, .. }) => by,
            _ => Time::ZERO,
        };
        let (mut before, mut after) = (false, false);
        let mut menus = Vec::new();
        for LaneKey { id, at, key } in keys {
            let on = self.selected.contains(&id);
            let shown = if on { at + by } else { at };
            let c = pos2(span.at(seen, shown), rect.center().y);
            before |= c.x < rect.left();
            after |= c.x > rect.right();
            if !rect.x_range().expand(7.0).contains(c.x) {
                continue;
            }
            glyph(&p, c, key, on);
            let place = Rect::from_center_size(c, vec2(12.0, 15.0)).intersect(rect);
            let r = ui.interact(
                place,
                ui.id().with((&id.path, &id.attr, id.time.0)),
                Sense::click_and_drag(),
            );
            if r.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if bae_ui::clicks::double_clicked(&r) {
                self.did = Some(Did::Went(at));
            } else if r.clicked() {
                self.press(&id, more);
            } else if r.secondary_clicked() && !on {
                self.press(&id, false);
            }
            if r.drag_started() {
                if !on {
                    self.press(&id, more);
                }
                let from = start.map_or(c.x, |at| at.x);
                self.grip = Some(Grip::Keys {
                    from,
                    at,
                    by: Time::ZERO,
                });
            }
            self.drawn.push((id, c));
            menus.push(r);
        }
        // Some are further on: an arrow says so.
        let arrow = |x: f32, way: f32| {
            let y = rect.center().y;
            let points = [(0.0, 0.0), (-5.0 * way, -3.5), (-5.0 * way, 3.5)];
            let points = points.map(|(dx, dy)| pos2(x + dx, y + dy)).to_vec();
            p.add(Shape::convex_polygon(
                points,
                colors::ICON_DIM,
                Stroke::NONE,
            ));
        };
        if before {
            arrow(rect.left() + 1.0, -1.0);
        }
        if after {
            arrow(rect.right() - 1.0, 1.0);
        }
        menus
    }

    fn press(&mut self, id: &KeyAt, more: bool) {
        if !more {
            self.selected = BTreeSet::from([id.clone()]);
        } else if !self.selected.remove(id) {
            self.selected.insert(id.clone());
        }
    }

    /// After the rows, which are in `rows`: the playhead over them, the bar in `bar`, and what
    /// the user did.
    pub fn finish(&mut self, ui: &Ui, rows: Rect, bar: Rect, span: &Span) -> Option<Did> {
        let seen = self.seen();
        let p = ui.painter_at(rows);
        let line = Stroke::new(1.0, colors::PLAYHEAD);
        p.vline(span.at(seen, span.now), rows.y_range(), line);

        let now = ui.input(|i| i.pointer.interact_pos());
        match (&mut self.grip, now) {
            (Some(Grip::Keys { from, at, by }), Some(now)) => {
                let (_, scale) = span.part(seen);
                let gone = Time::from_seconds(f64::from(now.x - *from) / scale);
                let to = *at + gone;
                let near = f64::from(STICKS) / scale;
                let sticks = (to - span.now).as_seconds().abs() < near;
                let to = if sticks { span.now } else { span.on_frame(to) };
                *by = to - *at;
            }
            (Some(Grip::Frame { start, before }), Some(now)) => {
                let frame = Rect::from_two_pos(*start, now);
                p.rect_filled(frame, 0.0, colors::ACCENT.gamma_multiply(0.15));
                let edge = Stroke::new(1.0, colors::ACCENT);
                p.rect_stroke(frame, 0.0, edge, StrokeKind::Inside);
                self.selected.clone_from(before);
                let inside = self.drawn.iter().filter(|(_, at)| frame.contains(*at));
                self.selected.extend(inside.map(|(id, _)| id.clone()));
            }
            _ => {}
        }
        if ui.input(|i| i.pointer.any_released())
            && let Some(Grip::Keys { by, .. }) = self.grip.take()
            && by != Time::ZERO
        {
            let keys: Vec<_> = self.selected.iter().cloned().collect();
            // (They are the selected ones where they are then.)
            self.selected.clear();
            self.did = Some(Did::Moved(keys, by));
        }
        if let Some(new) = rail(ui, ui.id().with("key bar"), bar, seen, 0.01) {
            self.seen = Some(new);
        }
        self.did.take()
    }
}

/// A key as it is drawn: each half shows how the values come to it and how they go on.
pub fn glyph(p: &Painter, c: Pos2, k: &Keyframe, selected: bool) {
    let fill = match selected {
        true => colors::ACCENT,
        false => colors::KEYFRAME,
    };
    let stroke = Stroke::new(1.0, Color32::from_gray(20));
    // One without a time of its own is a small dot.
    if k.flags.roving {
        p.circle(c, 2.5, fill, stroke);
        return;
    }
    let r = 6.5;
    let auto = k.flags.temporal_auto_bezier;
    for (s, interp) in [(-1.0, k.interp_in), (1.0, k.interp_out)] {
        let points: Vec<Pos2> = match interp {
            Interpolation::Hold => {
                let x = s * r * 0.8;
                let all = [(0.0, -r), (x, -r), (x, r), (0.0, r)];
                all.map(|(x, y)| c + vec2(x, y)).to_vec()
            }
            Interpolation::Bezier if auto => (0..=8)
                .map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 8.0) - std::f32::consts::FRAC_PI_2;
                    c + vec2(s * a.cos() * r, a.sin() * r)
                })
                .collect(),
            Interpolation::Bezier => {
                let x = s * r;
                let all = [
                    (0.0, -r),
                    (x * 0.75, -r),
                    (x * 0.2, 0.0),
                    (x * 0.75, r),
                    (0.0, r),
                ];
                all.map(|(x, y)| c + vec2(x, y)).to_vec()
            }
            Interpolation::Linear => {
                let all = [(0.0, -r), (s * r, 0.0), (0.0, r)];
                all.map(|(x, y)| c + vec2(x, y)).to_vec()
            }
        };
        p.add(Shape::convex_polygon(points.clone(), fill, Stroke::NONE));
        p.add(Shape::line(points, stroke));
    }
}

#[cfg(test)]
mod tests {
    use bae_model::Value;
    use egui::{Event, PointerButton};

    use super::*;

    fn s(seconds: f64) -> Time {
        Time::from_seconds(seconds)
    }

    struct Bench {
        ctx: egui::Context,
        lanes: KeyLanes,
        now: Time,
        did: Vec<Did>,
    }

    impl Bench {
        /// Ten seconds in a thousand points; a row at 30 with keys at 2, 4 and 8 seconds, one at
        /// 50 with a key at 4.
        fn frame(&mut self, events: Vec<Event>) {
            let screen = Rect::from_min_max(Pos2::ZERO, pos2(1000.0, 100.0));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let (lanes, did) = (&mut self.lanes, &mut self.did);
            let span = Span {
                whole: TimeRange::new(Time::ZERO, s(10.0)),
                now: self.now,
                rate: FrameRate::FPS_25,
                zero: Time::ZERO,
                x: Rangef::new(0.0, 1000.0),
            };
            let key = Keyframe::linear(Value::Float(1.0));
            let mut output = self.ctx.run_ui(input, |ui| {
                let row = |y: f32| Rect::from_x_y_ranges(0.0..=1000.0, y..=y + 20.0);
                lanes.ruler(ui, row(0.0), &span);
                for (y, attr, times) in [(20.0, "a", &[2.0, 4.0, 8.0][..]), (40.0, "b", &[4.0])] {
                    let keys = times.iter().map(|t| LaneKey {
                        id: KeyAt {
                            path: PrimPath::new("/clip").unwrap(),
                            attr: attr.into(),
                            time: s(*t),
                        },
                        at: s(*t),
                        key: &key,
                    });
                    lanes.row(ui, row(y), &span, keys);
                }
                let rows = Rect::from_x_y_ranges(0.0..=1000.0, 20.0..=60.0);
                did.extend(lanes.finish(ui, rows, row(80.0), &span));
            });
            output.textures_delta.clear();
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            let button = |pos: Pos2, pressed: bool| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(from)]);
            self.frame(vec![button(from, true)]);
            if from != to {
                self.frame(vec![Event::PointerMoved(from + (to - from) / 2.0)]);
                self.frame(vec![Event::PointerMoved(to)]);
            }
            self.frame(vec![button(to, false)]);
            self.frame(Vec::new());
        }
    }

    #[test]
    fn keys_are_selected_and_moved() {
        let mut b = Bench {
            ctx: bae_ui::testing::ctx_with_fonts(),
            lanes: KeyLanes::default(),
            now: s(9.0),
            did: Vec::new(),
        };
        b.frame(Vec::new());
        let chosen = |b: &Bench| -> Vec<(String, f64)> {
            let all = b.lanes.selected().iter();
            all.map(|k| (k.attr.clone(), k.time.as_seconds())).collect()
        };
        let at = |x: f32, y: f32| pos2(x, y);
        b.drag(at(200.0, 30.0), at(200.0, 30.0));
        assert_eq!(chosen(&b), [("a".to_owned(), 2.0)]);
        // A frame around those at four seconds, in both rows.
        b.drag(at(350.0, 22.0), at(450.0, 58.0));
        assert_eq!(chosen(&b), [("a".to_owned(), 4.0), ("b".to_owned(), 4.0)]);
        assert!(b.did.is_empty(), "{:?}", b.did);
        // Both go along when one is dragged, on frames.
        b.drag(at(400.0, 50.0), at(501.0, 50.0));
        let Some(Did::Moved(keys, by)) = b.did.pop() else {
            panic!("nothing was moved");
        };
        assert_eq!((keys.len(), by), (2, s(1.0)));
        // Near the playhead it sticks.
        b.drag(at(800.0, 30.0), at(896.0, 30.0));
        assert_eq!(
            b.did
                .pop()
                .map(|d| matches!(d, Did::Moved(_, by) if by == s(1.0))),
            Some(true)
        );
        b.drag(at(300.0, 10.0), at(300.0, 10.0));
        assert_eq!(b.did.last(), Some(&Did::Went(s(3.0))));
    }
}
