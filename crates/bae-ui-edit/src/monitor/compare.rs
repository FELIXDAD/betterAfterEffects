//! The comparison view: a picture of another time beside the one at the playhead, or both in one
//! frame that is cut in the middle; or that one without its effects and with them. Where things
//! are was measured (PR-PROGRAM-MONITOR-701 to 714); what "without its effects" is was not, there
//! was no picture yet when it was looked at.

use std::collections::BTreeSet;

use bae_anim::AttrOverride;
use bae_edit::Timeline;
use bae_edit::query::TrackKind;
use bae_model::{AttrSpec, PrimPath, Stage, Time, Value};
use bae_ui::theme::{self, color as colors};
use bae_ui::{Invocation, PanelContext, tr};
use egui::{Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;

use super::screen::{Kit, Screen, Wanted};
use crate::session::EditSession;
use crate::timecode::timecode;

pub(crate) const COMPARE: &str = "edit.compare";

/// The knob of the slider.
const KNOB: Color32 = Color32::from_rgb(0x40, 0x96, 0xf3);
/// Above the pictures, and below them.
const HEAD: f32 = 32.0;
const FOOT: f32 = 78.0;

/// How the two are put together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Split {
    #[default]
    Beside,
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Compare {
    /// The other time.
    pub at: Time,
    pub split: Split,
    /// The other one is on the right, or below.
    pub turned: bool,
    /// The same time without its effects, not another time.
    pub plain: bool,
}

impl Compare {
    /// What `edit.compare` is told to do.
    pub fn told(self, what: &str) -> Self {
        let mut to = self;
        match what {
            "beside" => to.split = Split::Beside,
            "vertical" => to.split = Split::Vertical,
            "horizontal" => to.split = Split::Horizontal,
            "turn" => to.turned = !self.turned,
            "plain" => to.plain = !self.plain,
            _ => {}
        }
        to
    }

    /// Where in `room` the current picture goes, with nothing but it, and where the other one:
    /// each of them has the shape of the frame. And how much of each is seen.
    pub fn places(&self, room: Rect, shape: egui::Vec2) -> [(Rect, Rect); 2] {
        let room = room.with_min_y(room.top() + HEAD);
        let room = room.with_max_y((room.bottom() - FOOT).max(room.top()));
        let fit = |wide: f32| {
            let scale = (wide / shape.x).min(room.height() / shape.y).max(0.0);
            shape * scale
        };
        let whole = Rect::from_center_size(room.center(), fit(room.width()));
        let first = |all: [(Rect, Rect); 2]| if self.turned { all } else { [all[1], all[0]] };
        let middle = whole.center();
        // (The first of both, from the left or from above, and the second.)
        first(match self.split {
            Split::Beside => {
                let size = fit(room.width() / 2.0);
                let at = |x: f32| {
                    let middle = pos2(room.center().x + x * size.x / 2.0, room.center().y);
                    let place = Rect::from_center_size(middle, size);
                    (place, place)
                };
                [at(-1.0), at(1.0)]
            }
            Split::Vertical => [
                (whole, whole.with_max_x(middle.x)),
                (whole, whole.with_min_x(middle.x)),
            ],
            Split::Horizontal => [
                (whole, whole.with_max_y(middle.y)),
                (whole, whole.with_min_y(middle.y)),
            ],
        })
    }
}

/// Where a cut is before `at`, or after it, on the tracks of pictures.
fn cut(t: &Timeline, at: Time, before: bool) -> Option<Time> {
    let tracks = t.tracks.iter().filter(|t| t.info.kind == TrackKind::Video);
    let clips = tracks.flat_map(|t| t.clips());
    let all = clips.flat_map(|c| [c.place.start(), c.place.end()]);
    let long = t.duration();
    match before {
        true => all.filter(|c| *c < at).max(),
        false => all.filter(|c| *c > at && *c < long).min(),
    }
}

/// What turns all effects of the clips at a time off.
fn plain(stage: &Stage, t: &Timeline, now: Time) -> Vec<AttrOverride> {
    let seen = t.frame_at(now).video;
    let clips: BTreeSet<&PrimPath> = seen.iter().map(|i| &i.clip.path).collect();
    let all = clips.into_iter();
    let all = all.flat_map(|c| bae_motion::effect::effects_of(stage, c));
    let off = all.map(|prim| AttrOverride {
        prim,
        attr: "enabled".to_owned(),
        spec: AttrSpec::with_value(Value::Bool(false)),
    });
    off.collect()
}

/// The other picture.
#[derive(Default)]
pub(super) struct Other {
    screen: Option<Screen>,
}

impl Other {
    /// Draws it and what is around both, and says what was pressed. `places`: of the current one
    /// and of this.
    pub fn ui(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        kit: &Kit,
        (session, compare): (&mut EditSession, Compare),
        (t, room): (&Timeline, Rect),
    ) -> Option<Invocation> {
        let s = &t.sequence;
        let shape = vec2(s.size[0] as f32 * s.pixel_aspect as f32, s.size[1] as f32);
        let [(now, _), (place, seen)] = compare.places(room, shape);
        let p = ui.painter_at(room);
        let clip = p.with_clip_rect(seen.intersect(room));
        clip.rect_filled(place, 0.0, Color32::BLACK);
        if self.screen.is_none() {
            self.screen = super::open(cx.resources, kit);
        }
        if let Some(screen) = &mut self.screen {
            let project = cx.resources.get::<bae_ui::files::ProjectFile>();
            let at = if compare.plain {
                session.playhead()
            } else {
                compare.at
            };
            let held = match compare.plain {
                true => plain(cx.stage, t, at),
                false => Vec::new(),
            };
            let moves = if compare.plain { session.plays() } else { None };
            let wanted = Wanted {
                stage: cx.stage,
                copy: 0,
                project: project.and_then(|p| p.get()),
                path: &s.path,
                step: session.show.step(moves.is_some()),
                channel: session.show.channel,
                held,
                at,
                frame: s.frame_rate.frame_duration(),
                speed: moves.unwrap_or(0.0),
                end: t.duration(),
            };
            screen.want(&wanted, ui.ctx());
            if let Some(picture) = screen.picture() {
                let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                clip.image(picture, place, all, Color32::WHITE);
            }
        }
        let names = match compare.plain {
            true => ["After", "Before"],
            false => ["Current", "Reference"],
        };
        for (i, rect) in [now, place].into_iter().enumerate() {
            // The one on the left at the left edge, the one on the right at the right one.
            let left = (i == 1) != compare.turned;
            let below = compare.split == Split::Horizontal && !left;
            let x = if left || below {
                rect.left()
            } else {
                rect.right()
            };
            let align = match (left || below, below) {
                (true, false) => Align2::LEFT_BOTTOM,
                (true, true) => Align2::LEFT_TOP,
                _ => Align2::RIGHT_BOTTOM,
            };
            let y = if below {
                rect.bottom() + 6.0
            } else {
                rect.top() - 15.0
            };
            let ink = colors::TEXT_DIM;
            p.text(pos2(x, y), align, tr(names[i]), theme::small(), ink);
        }
        if !compare.plain {
            self.time(ui, session, compare, t, seen);
        }
        self.buttons(ui, compare, room)
    }

    /// The slider under the other picture and its time, with the way to the cuts.
    fn time(&self, ui: &Ui, session: &mut EditSession, compare: Compare, t: &Timeline, seen: Rect) {
        let p = ui.painter();
        let (from, to) = (seen.left() + 8.0, seen.right() - 8.0);
        if to - from < 40.0 {
            return;
        }
        let rate = t.sequence.frame_rate;
        let frame = rate.frame_duration();
        let long = (t.duration() - frame).max(frame).as_seconds();
        let y = seen.bottom() + 11.7;
        let part = (compare.at.as_seconds() / long).clamp(0.0, 1.0) as f32;
        let line = Stroke::new(2.0, colors::DIVIDER);
        p.hline(from..=to, y, line);
        let track = Rect::from_x_y_ranges(from - 6.0..=to + 6.0, y - 8.0..=y + 8.0);
        let r = ui.interact(track, ui.id().with("compare time"), Sense::click_and_drag());
        r.widget_info(|| {
            let part = f64::from(part);
            egui::WidgetInfo::slider(ui.is_enabled(), part, tr("Reference"))
        });
        let mut go = None;
        if (r.dragged() || r.clicked())
            && let Some(at) = r.interact_pointer_pos()
        {
            let part = ((at.x - from) / (to - from)).clamp(0.0, 1.0);
            go = Some(Time::from_seconds(f64::from(part) * long));
        }
        p.circle_filled(pos2(from + (to - from) * part, y), 6.0, KNOB);
        let (middle, y) = (seen.center().x - 11.7, seen.bottom() + 33.3);
        let text = timecode(rate, compare.at + t.sequence.start_timecode);
        let font = egui::FontId::proportional(12.0);
        let at = pos2(middle, y);
        p.text(at, Align2::CENTER_CENTER, text, font, colors::ACCENT);
        for (off, before) in [(-55.6, true), (62.4, false)] {
            let cell = Rect::from_center_size(pos2(middle + off, y), vec2(20.0, 20.0));
            let r = ui.interact(cell, ui.id().with(("compare cut", before)), Sense::click());
            let title = tr(match before {
                true => "Go to Previous Edit Point",
                false => "Go to Next Edit Point",
            });
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
            let ink = if r.hovered() {
                colors::TEXT_STRONG
            } else {
                colors::ICON
            };
            let way = if before { -1.0 } else { 1.0 };
            let c = cell.center();
            let tip = [
                c + vec2(4.0 * way, 0.0),
                c + vec2(-3.0 * way, -5.0),
                c + vec2(-3.0 * way, 5.0),
            ];
            p.add(egui::Shape::convex_polygon(tip.to_vec(), ink, Stroke::NONE));
            let line = Stroke::new(1.5, ink);
            p.vline(c.x + 5.5 * way, c.y - 5.0..=c.y + 5.0, line);
            if r.on_hover_text(title).clicked() {
                go = cut(t, compare.at, before);
            }
        }
        if let Some(to) = go {
            let last = (t.duration() - frame).max(Time::ZERO);
            let to = bae_edit::nearest_frame(rate, to.clamp(Time::ZERO, last));
            session.compare = Some(Compare { at: to, ..compare });
        }
    }

    /// How they are put together.
    fn buttons(&self, ui: &Ui, compare: Compare, room: Rect) -> Option<Invocation> {
        let p = ui.painter();
        let y = room.bottom() - 14.0;
        let middle = room.center().x;
        let all = [
            (room.left() + 141.3, "plain", "Shot or Frame Comparison"),
            (middle - 44.0, "beside", "Side by Side"),
            (middle - 11.7, "vertical", "Vertical Split"),
            (middle + 20.3, "horizontal", "Horizontal Split"),
            (room.right() - 164.0, "turn", "Swap Sides"),
        ];
        let mut pressed = None;
        for (x, what, title) in all {
            let cell = Rect::from_center_size(pos2(x, y), vec2(24.0, 24.0));
            let r = ui.interact(cell, ui.id().with(("compare", what)), Sense::click());
            let on = match what {
                "plain" => compare.plain,
                "beside" => compare.split == Split::Beside,
                "vertical" => compare.split == Split::Vertical,
                "horizontal" => compare.split == Split::Horizontal,
                _ => false,
            };
            let kind = egui::WidgetType::Button;
            r.widget_info(|| egui::WidgetInfo::selected(kind, true, on, tr(title)));
            if on || r.hovered() {
                let back = if on { colors::BUTTON_ON } else { colors::HOVER };
                p.rect_filled(cell, CornerRadius::same(3), back);
            }
            let line = Stroke::new(1.3, colors::ICON);
            let icon = Rect::from_center_size(cell.center(), vec2(14.0, 11.0));
            let c = icon.center();
            match what {
                "beside" | "vertical" => {
                    p.rect_stroke(icon, 0.0, line, StrokeKind::Inside);
                    p.vline(c.x, icon.y_range(), line);
                    if what == "vertical" {
                        p.rect_filled(icon.with_max_x(c.x), 0.0, colors::ICON);
                    }
                }
                "horizontal" => {
                    p.rect_stroke(icon, 0.0, line, StrokeKind::Inside);
                    p.rect_filled(icon.with_max_y(c.y), 0.0, colors::ICON);
                }
                "plain" => {
                    p.rect_stroke(icon, 0.0, line, StrokeKind::Inside);
                    let ends = [icon.left_bottom(), icon.right_top()];
                    p.line_segment(ends, line);
                }
                _ => {
                    for (y, way) in [(-2.5, 1.0), (2.5, -1.0)] {
                        let (a, b) = (c + vec2(-6.0, y), c + vec2(6.0, y));
                        p.line_segment([a, b], line);
                        let tip = if way > 0.0 { b } else { a };
                        for up in [-3.0, 3.0] {
                            p.line_segment([tip, tip + vec2(-3.0 * way, up)], line);
                        }
                    }
                }
            }
            if r.on_hover_text(tr(title)).clicked() {
                pressed = Some(Invocation::with_params(COMPARE, json!({ "what": what })));
            }
        }
        pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_both_are() {
        let room = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 510.0));
        let shape = vec2(1920.0, 1080.0);
        let mut c = Compare::default();
        // Beside each other: 500 wide each, the other one on the left.
        let [(now, _), (other, _)] = c.places(room, shape);
        assert_eq!((now.left(), now.width()), (500.0, 500.0));
        assert_eq!((other.left(), other.height()), (0.0, 281.25));
        c = c.told("turn");
        assert_eq!(c.places(room, shape)[0].0.left(), 0.0);
        // In one frame each is as large as it, and half of it is seen.
        c = c.told("horizontal");
        let [(now, upper), (other, lower)] = c.places(room, shape);
        assert_eq!(now, other);
        assert!((now.height() - 400.0).abs() < 0.01, "{now:?}");
        assert_eq!((upper.top(), upper.bottom()), (now.top(), now.center().y));
        assert_eq!(
            (lower.top(), lower.bottom()),
            (now.center().y, now.bottom())
        );
        assert!(c.told("plain").plain && c.told("beside").split == Split::Beside);
    }
}
