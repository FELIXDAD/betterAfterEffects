//! What is exported, seen before it is: the picture at the playhead as it lies in the film, the
//! part of the sequence that is taken, and how the picture gets into a film of another shape.

use std::path::Path;

use bae_model::{Time, TimeRange};
use bae_render::export::ExportResize;
use bae_ui::theme::{self, color as colors};
use bae_ui::{PanelContext, tr};
use bae_ui_panels::table::Values;
use egui::{Align2, Color32, CursorIcon, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use super::extras::Dressed;
use super::{Of, Wish, text};
use crate::monitor::{Kit, Screen, Wanted, open};
use crate::session::SharedEdit;
use crate::timecode::timecode;

/// How a picture gets into a film of another shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Fit {
    /// All of it is seen, with black beside it or above and below.
    #[default]
    Whole,
    /// The film is full, some of the picture is not there.
    Fill,
    /// Drawn out.
    Stretch,
}

impl Fit {
    pub fn of(values: &Values) -> Self {
        match text(values, "scale") {
            "fill" => Fit::Fill,
            "stretch" => Fit::Stretch,
            _ => Fit::Whole,
        }
    }

    /// How large the picture `own` gets in a film of `film`, and what of it is taken off above,
    /// at the left, below and at the right; less than nothing is added.
    pub fn lay(self, own: [u32; 2], film: [u32; 2]) -> ([u32; 2], [i32; 4]) {
        let by = [0, 1].map(|i| f64::from(film[i]) / f64::from(own[i].max(1)));
        let by = match self {
            Fit::Stretch => return (film, [0; 4]),
            Fit::Whole => by[0].min(by[1]),
            Fit::Fill => by[0].max(by[1]),
        };
        let size = own.map(|n| ((f64::from(n) * by).round() as u32).max(1));
        // (A pixel that is over is none anybody wants to see black.)
        let off = [0, 1].map(|i| size[i] as i32 - film[i] as i32);
        let off = off.map(|n| if n.abs() < 2 { 0 } else { n });
        let size = [0, 1].map(|i| if off[i] == 0 { film[i] } else { size[i] });
        let half = off.map(|n| n.div_euclid(2));
        (size, [half[1], half[0], off[1] - half[1], off[0] - half[0]])
    }

    /// The same for the exporter.
    pub fn settings(self, own: [u32; 2], film: [u32; 2]) -> (Option<ExportResize>, [i32; 4]) {
        let (size, crop) = self.lay(own, film);
        let resize = (size != own).then_some(ExportResize {
            size,
            high_quality: true,
        });
        (resize, crop)
    }
}

/// How high the times and the bar below the picture are.
const BELOW: f32 = 30.0;

/// The picture and the bar.
#[derive(Default)]
pub(super) struct Preview {
    screen: Option<Screen>,
    dressed: Dressed,
}

impl Preview {
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        (shared, kit): (&SharedEdit, &Kit),
        film: Option<(&Of, &Wish, &Path)>,
    ) {
        let all = ui.max_rect();
        ui.allocate_rect(all, Sense::hover());
        let room = all.with_max_y(all.bottom() - BELOW);
        let p = ui.painter_at(all);
        p.rect_filled(room, 0.0, colors::FIELD);
        let Some((of, wish, file)) = film else {
            let at = room.center();
            let font = theme::body();
            let ink = colors::TEXT_DISABLED;
            p.text(at, Align2::CENTER_CENTER, tr("No sequence"), font, ink);
            return;
        };
        let mut guard = shared.lock();
        let session = &mut *guard;
        session.tick(cx.stage, cx.resources, ui.ctx());
        let Some(t) = session.timeline().cloned() else {
            return;
        };
        // The film, as large as there is room, and the picture in it.
        let size = wish.size.map(|n| n as f32);
        let by = (room.width() / size[0]).min(room.height() / size[1]);
        let frame = Rect::from_center_size(room.center(), vec2(size[0], size[1]) * by);
        p.rect_filled(frame, 0.0, Color32::BLACK);
        let (own, [top, left, ..]) = wish.fit.lay(of.size, wish.size);
        let from = frame.min - vec2(left as f32, top as f32) * by;
        let place = Rect::from_min_size(from, vec2(own[0] as f32, own[1] as f32) * by);
        if self.screen.is_none() {
            self.screen = open(cx.resources, kit);
        }
        if let Some(screen) = &mut self.screen {
            let project = cx.resources.get::<bae_ui::files::ProjectFile>();
            // As many pixels as there are to be seen.
            let seen = place.width() * ui.ctx().pixels_per_point();
            let step = (of.size[0] as f32 / seen.max(1.0)).max(1.0) as u32;
            let step = 1 << step.ilog2().min(4);
            let last = t.duration() - t.sequence.frame_rate.frame_duration();
            let dressed = self.dressed.stage(cx.stage, (of, &wish.extras), file);
            let wanted = Wanted {
                stage: dressed.as_ref().map_or(cx.stage, |(stage, _)| stage),
                copy: dressed.as_ref().map_or(0, |(_, count)| *count),
                project: project.and_then(|p| p.get()),
                path: &of.path,
                step,
                channel: 0,
                held: Vec::new(),
                at: session.playhead().min(last).max(Time::ZERO),
                frame: t.sequence.frame_rate.frame_duration(),
                speed: session.plays().unwrap_or(0.0),
                end: t.duration(),
            };
            screen.want(&wanted, ui.ctx());
            if let Some(picture) = screen.picture() {
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                let p = p.with_clip_rect(frame.intersect(p.clip_rect()));
                p.image(picture, place, whole, Color32::WHITE);
            }
        }

        // When that is, how long the film gets, and the bar with the part that is taken.
        let zero = t.sequence.start_timecode;
        let low = all.with_min_y(room.bottom());
        let write = |x: f32, align: Align2, time: Time, ink: Color32| {
            let text = timecode(of.rate, time);
            p.text(pos2(x, low.top() + 8.0), align, text, theme::small(), ink);
        };
        write(
            low.left(),
            Align2::LEFT_CENTER,
            session.playhead() + zero,
            colors::ACCENT,
        );
        let long = (of.range.end - of.range.start).max(Time::ZERO);
        write(low.right(), Align2::RIGHT_CENTER, long, colors::TEXT_DIM);
        let bar = Rect::from_x_y_ranges(low.x_range(), low.bottom() - 12.0..=low.bottom() - 4.0);
        let whole = t.duration().as_seconds().max(1e-6);
        let x = |time: Time| {
            let part = (time.as_seconds() / whole).clamp(0.0, 1.0) as f32;
            egui::lerp(bar.x_range(), part)
        };
        p.rect_filled(bar, 2.0, colors::FIELD);
        let taken = Rect::from_x_y_ranges(x(of.range.start)..=x(of.range.end), bar.y_range());
        p.rect_filled(taken, 2.0, colors::ACCENT.gamma_multiply(0.45));
        let now = x(session.playhead());
        let head = [(-4.0, -4.0), (4.0, -4.0), (0.0, 2.0)];
        let head = head.map(|(dx, dy)| pos2(now + dx, bar.top() + dy)).to_vec();
        p.vline(now, bar.y_range(), Stroke::new(1.0, colors::PLAYHEAD));
        p.add(Shape::convex_polygon(head, colors::PLAYHEAD, Stroke::NONE));
        let r = ui.interact(
            bar.expand2(vec2(0.0, 4.0)),
            ui.id().with("export bar"),
            Sense::click_and_drag(),
        );
        if r.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if let Some(at) = r
            .interact_pointer_pos()
            .filter(|_| r.is_pointer_button_down_on())
        {
            let part = (at.x - bar.left()) / bar.width().max(1.0);
            let to = Time::from_seconds(f64::from(part.clamp(0.0, 1.0)) * whole);
            session.go_to(to);
        }
    }
}

/// The part of the sequence the user marked on this page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Marked {
    pub from: Option<Time>,
    pub to: Option<Time>,
}

impl Marked {
    /// An end of it is at the frame there. The other one goes away where it would be before it.
    pub fn set(&mut self, now: Time, frame: Time, first: bool) {
        if first {
            self.from = Some(now);
            self.to = self.to.filter(|to| *to > now);
        } else {
            self.to = Some(now + frame);
            self.from = self.from.filter(|from| *from <= now);
        }
    }

    pub fn range(&self, whole: Time) -> TimeRange {
        let to = self.to.unwrap_or(whole).min(whole);
        TimeRange::new(self.from.unwrap_or(Time::ZERO).min(to), to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_gets_into_another_shape() {
        let wide = [1920, 1080];
        for (fit, film, size, crop) in [
            // Upright: a third as large with black above and below, or cut off beside.
            (Fit::Whole, [1080, 1920], [1080, 608], [-656, 0, -656, 0]),
            (Fit::Fill, [1080, 1920], [3413, 1920], [0, 1166, 0, 1167]),
            (Fit::Stretch, [1080, 1920], [1080, 1920], [0; 4]),
            // The same shape, or nearly: nothing beside it.
            (Fit::Whole, [1280, 720], [1280, 720], [0; 4]),
            (Fit::Whole, [854, 480], [854, 480], [0; 4]),
            (Fit::Fill, [854, 480], [854, 480], [0; 4]),
        ] {
            assert_eq!(fit.lay(wide, film), (size, crop), "{fit:?} {film:?}");
            // What is written is as large as it was asked for.
            let (_, [top, left, bottom, right]) = fit.settings(wide, film);
            let left_over = [size[0] as i32 - left - right, size[1] as i32 - top - bottom];
            assert_eq!(left_over, film.map(|n| n as i32));
        }
        assert_eq!(Fit::Whole.settings(wide, wide), (None, [0; 4]));
    }

    #[test]
    fn a_part_is_marked() {
        let s = |n: i64| Time::from_seconds(n as f64);
        let frame = Time::from_seconds(0.04);
        let mut own = Marked::default();
        assert_eq!(own.range(s(10)), TimeRange::new(Time::ZERO, s(10)));
        own.set(s(2), frame, true);
        assert_eq!(own.range(s(10)), TimeRange::new(s(2), s(10)));
        own.set(s(6), frame, false);
        assert_eq!(own.range(s(10)), TimeRange::new(s(2), s(6) + frame));
        // Behind the end it begins anew, and the other way round.
        own.set(s(8), frame, true);
        assert_eq!(own.range(s(10)), TimeRange::new(s(8), s(10)));
        own.set(s(4), frame, false);
        assert_eq!(own.range(s(10)), TimeRange::new(Time::ZERO, s(4) + frame));
    }
}
