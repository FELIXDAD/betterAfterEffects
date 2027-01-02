//! How a timeline looks: clips by their label colours, transitions, the ruler, the
//! playhead. Of thousands of clips only what is on the screen is drawn, and what comes to
//! less than a point is one block with its neighbours.

use std::collections::{HashMap, HashSet};

use bae_edit::query::{Clip, TrackKind, Transition};
use bae_edit::{Edge, Timeline, Track, Trim};
use bae_model::{FrameRate, PrimPath, Stage, Time, TimeRange};
use bae_ui::theme::{self, color as colors};
use bae_ui_panels::rail::step;
use egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use super::scale::{Rows, Scale};
use crate::habits::Colors;
use crate::markers;
use crate::session::{EditSession, Points, Shows};
use crate::timecode::timecode;

/// Selected it is a little lighter (what says so is its frame), turned off much darker: from
/// #004B67 to #005576 and to #00222F (PR-TIMELINE-130 and 148).
fn shade(color: Color32, enabled: bool, selected: bool) -> Color32 {
    let light = 0.8 * if selected { 1.14 } else { 1.0 } * if enabled { 1.0 } else { 0.4 };
    let [r, g, b, _] = color.to_array();
    let [r, g, b] = [r, g, b].map(|c| (f32::from(c) * light).round() as u8);
    Color32::from_rgb(r, g, b)
}

/// By how many frames a clip is out of sync (PR-TIMELINE-185): in its corner, so large.
const APART: Vec2 = vec2(21.0, 12.5);

/// Of a gap that is selected (PR-TIMELINE-171).
const GAP: Color32 = Color32::from_rgb(0xe2, 0xe2, 0xe2);

pub(super) struct Look<'a> {
    pub leo: bool,
    pub stage: &'a Stage,
    pub selected: &'a HashSet<PrimPath>,
    pub scale: Scale,
    pub colors: &'a Colors,
    pub shows: Shows,
    pub session: &'a EditSession,
    /// What is out of sync, by how many frames.
    pub apart: &'a HashMap<PrimPath, i64>,
}

impl Look<'_> {
    pub fn tracks(&self, p: &Painter, t: &Timeline, rows: &Rows) {
        let line = Stroke::new(1.0, colors::ROW);
        let across = self.scale.area.x_range();
        for row in rows.seen() {
            // (While something is held a track may be gone already.)
            let Some(track) = t.tracks.get(row.track) else {
                continue;
            };
            let p = p.with_clip_rect(rows.halves[row.half].intersect(p.clip_rect()));
            // (The line is on the side away from the middle.)
            let rect = match row.half {
                0 => row.rect.with_min_y(row.rect.top() + 1.0),
                _ => row.rect.with_max_y(row.rect.bottom() - 1.0),
            };
            let edge = [rect.top() - 0.5, rect.bottom() + 0.5][row.half];
            p.hline(across, edge, line);
            self.clips(&p, track, rect);
            if track.info.locked {
                hatch(&p, rect);
            }
        }
        let end = self.scale.x(t.duration());
        if across.contains(end) {
            p.vline(end, self.scale.area.y_range(), line);
        }
    }

    /// The gap that is selected.
    pub fn gap(&self, p: &Painter, rows: &Rows, track: usize, gap: TimeRange) {
        if let Some(row) = rows.of_track(track) {
            let p = p.with_clip_rect(rows.halves[row.half].intersect(p.clip_rect()));
            let x = self.scale.x(gap.start)..=self.scale.x(gap.end);
            p.rect_filled(Rect::from_x_y_ranges(x, row.rect.y_range()), 0.0, GAP);
        }
    }

    /// Brackets at the ends that are selected; in another colour where the rest moves along.
    pub fn points(&self, p: &Painter, t: &Timeline, rows: &Rows, points: &Points) {
        let color = match points.how {
            Trim::Ripple => self.colors.ripple,
            _ => self.colors.end,
        };
        for (clip, edge) in &points.ends {
            let Some((track, clip)) = t.clip(clip) else {
                continue;
            };
            let Some(row) = rows.of_track(track) else {
                continue;
            };
            let p = p.with_clip_rect(rows.halves[row.half].intersect(p.clip_rect()));
            let row = row.rect.shrink2(vec2(0.0, 1.5));
            // (Its arms point into the clip.)
            let (x, into) = match edge {
                Edge::In => (self.scale.x(clip.place.start()), 1.0),
                Edge::Out => (self.scale.x(clip.place.end()), -1.0),
            };
            let bar = |long: f32, y: std::ops::RangeInclusive<f32>| {
                let rect =
                    Rect::from_x_y_ranges(x.min(x + long * into)..=x.max(x + long * into), y);
                p.rect_filled(rect, 0.0, color);
            };
            bar(2.5, row.y_range().into());
            bar(6.0, row.top()..=row.top() + 2.5);
            bar(6.0, row.bottom() - 2.5..=row.bottom());
        }
    }

    /// The colour of a clip: its label's, else that of its kind of track.
    fn color(&self, clip: &Clip, kind: TrackKind, selected: bool) -> Color32 {
        if self.leo {
            let ink = if matches!(kind, TrackKind::Audio | TrackKind::Submix) {
                Color32::from_rgb(44, 162, 100)
            } else {
                Color32::from_rgb(68, 147, 216)
            };
            return shade(ink, clip.enabled, selected);
        }
        let label = match (bae_edit::query::label(self.stage, clip), kind) {
            (0, TrackKind::Audio) => self.colors.sound,
            (0, _) => self.colors.picture,
            (label, _) => label,
        };
        shade(self.colors.label(label), clip.enabled, selected)
    }

    /// The colour of a clip's waveform.
    pub fn sound(&self, clip: &Clip) -> Color32 {
        let on = self.selected.contains(&clip.path);
        let color = self.color(clip, TrackKind::Audio, on);
        theme::lerp(color, Color32::BLACK, 0.6)
    }

    fn clips(&self, p: &Painter, track: &Track, row: Rect) {
        let clips = track.clips();
        let until = self.scale.until();
        // (By where they begin; one that began before may still be there.)
        let first = clips.partition_point(|c| c.place.start() <= self.scale.from);
        let shown = clips[first.saturating_sub(1)..].iter();
        let kind = track.info.kind;
        // (Selected or not: a block is all of one. It has the colour of its first clip.)
        let mut thin: Option<(Rect, bool, &Clip)> = None;
        let block = |(rect, on, clip): (Rect, bool, &Clip)| {
            p.rect_filled(rect, 0.0, self.color(clip, kind, on));
        };
        let landing = bae_ui::suite::Source::Clip.wanted(p.ctx());
        for clip in shown.take_while(|c| c.place.start() < until) {
            let x = |t: Time| self.scale.x(t);
            let (a, b) = (x(clip.place.start()), x(clip.place.end()));
            let rect = Rect::from_x_y_ranges(a..=b.max(a + 1.0), row.y_range());
            if landing.as_ref() == Some(&clip.path) {
                bae_ui::suite::Source::Clip.locate(
                    p.ctx(),
                    &clip.path,
                    rect.intersect(p.clip_rect()),
                );
            }
            if b - a < 3.0 {
                let on = self.selected.contains(&clip.path);
                match &mut thin {
                    Some((r, same, _)) if a - r.right() < 1.0 && *same == on => {
                        r.set_right(rect.right().max(r.right()));
                    }
                    _ => {
                        thin.replace((rect, on, clip)).into_iter().for_each(block);
                    }
                }
                continue;
            }
            self.clip(p, clip, track, rect);
        }
        thin.into_iter().for_each(block);
        if self.shows.through {
            let near = clips[first.saturating_sub(1)..].windows(2);
            for pair in near.take_while(|pair| pair[1].place.start() < until) {
                if Timeline::goes_through(&pair[0], &pair[1]) {
                    self.through(p, self.scale.x(pair[1].place.start()), row);
                }
            }
        }
    }

    /// A cut through which the same goes on: a small triangle on each side, ten points wide and
    /// nine high together, in the middle of the row (PR-TIMELINE-267; which way they point was
    /// not written down).
    fn through(&self, p: &Painter, x: f32, row: Rect) {
        let ink = Color32::from_rgb(0xdb, 0xe7, 0xf3);
        for side in [-1.0, 1.0] {
            let y = row.center().y;
            let all = [(0.5, 0.0), (5.0, -4.7), (5.0, 4.7)];
            let all = all.map(|(dx, dy)| pos2(x + side * dx, y + dy)).to_vec();
            p.add(Shape::convex_polygon(all, ink, Stroke::NONE));
        }
    }

    fn clip(&self, p: &Painter, clip: &Clip, track: &Track, rect: Rect) {
        let kind = track.info.kind;
        let selected = self.selected.contains(&clip.path);
        let body = rect.shrink2(vec2(0.5, 1.0));
        let color = self.color(clip, kind, selected);
        if body.width() < 8.0 {
            // (No room for more than its colour.)
            p.rect_filled(body, 0.0, color);
            return;
        }
        p.rect_filled(body, 2.0, color);
        let line = match selected {
            true if self.leo => Stroke::new(2., bae_ui::suite::leonardo::RED),
            true => Stroke::new(1.5, colors::TEXT_STRONG),
            false => Stroke::new(1.0, colors::SEPARATOR),
        };
        p.rect_stroke(body, 2.0, line, StrokeKind::Inside);
        self.transitions(p, clip, rect);
        if self.shows.clip_markers && body.width() > 12.0 {
            let p = p.with_clip_rect(body.intersect(p.clip_rect()));
            for m in markers::on_clip(self.session, self.stage, clip) {
                let end =
                    m.at + clip.place.time_of(m.marker.duration) - clip.place.time_of(Time::ZERO);
                let x = (self.scale.x(m.at), self.scale.x(end));
                let on = self.session.marked.contains(&m.marker.path);
                let color = markers::color(self.session.habits, &m.marker);
                markers::draw(&p, x, body.top() + 14.0, color, on);
            }
        }
        let mut text_from = 5.0;
        if let Some(frames) = self
            .apart
            .get(&clip.path)
            .filter(|_| body.width() > APART.x)
        {
            let badge = Rect::from_min_size(rect.min + vec2(2.0, 2.0), APART);
            let red = Color32::from_rgb(0xe4, 0, 0);
            p.rect_filled(badge, 0.0, Color32::from_rgb(0xee, 0xe1, 0xe1));
            p.rect_stroke(badge, 0.0, Stroke::new(1.0, red), StrokeKind::Inside);
            let (at, font) = (badge.center(), FontId::proportional(10.0));
            p.text(at, Align2::CENTER_CENTER, format!("{frames:+}"), font, red);
            text_from += APART.x;
        }
        let named = match kind {
            TrackKind::Audio => self.shows.audio_names,
            _ => self.shows.video_names,
        };
        let seen = body.intersect(self.scale.area);
        if !named || seen.width() < 26.0 || body.height() < 14.0 {
            return;
        }
        let name = self.name(clip);
        let place = &clip.place;
        let name = match (place.speed != 100.0, place.reverse) {
            (_, true) => format!("{name} [-{}%]", round(place.speed)),
            (true, _) => format!("{name} [{}%]", round(place.speed)),
            _ => name,
        };
        let font = FontId::proportional(11.0);
        // Leave the original text budget intact on short clips and collapsed tracks.
        if kind == TrackKind::Video
            && body.height() >= 18.
            && seen.width() >= 66.
            && let Some(source) = clip.source.as_ref()
            && let Some(icon) = bae_ui::file_icon::source(self.stage, source)
            && p.layout_no_wrap(name.clone(), font.clone(), Color32::WHITE)
                .size()
                .x
                + text_from
                + 25.
                <= seen.width()
        {
            let at = Rect::from_min_size(
                pos2(seen.left() + text_from, body.top() + 1.),
                vec2(16., 16.),
            );
            icon.paint(p, at);
            text_from += 18.;
        }
        let at = pos2(seen.left() + text_from, body.top() + 3.0);
        let inside = p.with_clip_rect(seen.shrink2(vec2(3.0, 0.0)).intersect(p.clip_rect()));
        inside.text(
            at,
            Align2::LEFT_TOP,
            name,
            font,
            if self.leo {
                Color32::WHITE
            } else {
                Color32::from_black_alpha(230)
            },
        );
    }

    /// The clip's own name, else its source's.
    fn name(&self, clip: &Clip) -> String {
        if !clip.name.is_empty() {
            return clip.name.clone();
        }
        let Some(source) = &clip.source else {
            return String::new();
        };
        crate::name_of(self.stage, source)
    }

    /// Those of a clip, over its small picture too.
    pub fn transitions(&self, p: &Painter, clip: &Clip, row: Rect) {
        for (t, comes) in [(&clip.transition_in, true), (&clip.transition_out, false)] {
            if let Some(t) = t {
                self.transition(p, clip, t, comes, row);
            }
        }
    }

    fn transition(&self, p: &Painter, clip: &Clip, t: &Transition, comes: bool, row: Rect) {
        let rect = over(&self.scale, clip, t, comes, row);
        if rect.width() < 2.0 {
            return;
        }
        p.rect_filled(rect, 1.0, self.colors.transition);
        let line = Stroke::new(1.0, Color32::from_black_alpha(140));
        p.line_segment([rect.left_bottom(), rect.right_top()], line);
        let line = match self.session.fade() == Some(&t.path) {
            true => Stroke::new(2.0, colors::TEXT_STRONG),
            false => line,
        };
        p.rect_stroke(rect, 1.0, line, StrokeKind::Inside);
    }

    pub fn ruler(&self, p: &Painter, ruler: Rect, t: &Timeline) {
        let rate = t.sequence.frame_rate;
        let frame = rate.frame_duration().as_seconds() * self.scale.scale;
        let (big, parts) = step(frame, rate.as_f64().round() as i64, 90.0);
        let first = rate.time_to_frame(self.scale.from).div_euclid(big) * big;
        let last = rate.time_to_frame(self.scale.until()) + 1;
        let zero = rate.time_to_frame(t.sequence.start_timecode);
        let line = Stroke::new(1.0, colors::TEXT_DIM);
        for n in (first..=last).step_by(big.max(1) as usize) {
            let x = self.scale.x(rate.frame_to_time(n));
            p.vline(x, ruler.bottom() - 9.0..=ruler.bottom(), line);
            let at = pos2(x + 1.0, ruler.top() + 8.0);
            let text = timecode(rate, rate.frame_to_time(n + zero));
            // Keep the ticks on the exact frames. Omit a partial timecode
            // so a scrolled edge cannot show a misleading value.
            let galley = p.layout_no_wrap(text, FontId::proportional(11.0), colors::TEXT_DIM);
            let visible = ruler.intersect(p.clip_rect());
            if at.x >= visible.left() && at.x + galley.size().x <= visible.right() {
                let top = at - vec2(0., galley.size().y * 0.5);
                p.galley(top, galley, colors::TEXT_DIM);
            }
            for part in 1..parts {
                let x = self.scale.x(rate.frame_to_time(n + big * part / parts));
                p.vline(x, ruler.bottom() - 4.0..=ruler.bottom(), line);
            }
        }
        // From the in point to the out point.
        let s = &t.sequence;
        if s.mark_in.is_some() || s.mark_out.is_some() {
            let from = self.scale.x(s.mark_in.unwrap_or(Time::ZERO));
            let to = self.scale.x(s.mark_out.unwrap_or(t.duration()));
            let marked = Rect::from_x_y_ranges(from..=to.max(from), ruler.y_range());
            p.rect_filled(marked, 0.0, colors::ACCENT.gamma_multiply(0.25));
        }
    }

    pub fn playhead(&self, ui: &Ui, ruler: Rect, tracks: Rect, at: Time) {
        let x = self.scale.x(at);
        if !(ruler.left() - 6.0..=ruler.right() + 6.0).contains(&x) {
            return;
        }
        let p = ui.painter_at(ruler.union(tracks));
        let ink = if self.leo {
            bae_ui::suite::leonardo::RED
        } else {
            colors::PLAYHEAD
        };
        let line = Stroke::new(1.0, ink);
        p.vline(x, ruler.bottom()..=tracks.bottom(), line);
        let (top, low) = (ruler.bottom() - 11.0, ruler.bottom());
        let head = vec![
            pos2(x - 5.5, top),
            pos2(x + 5.5, top),
            pos2(x + 5.5, low - 5.0),
            pos2(x, low),
            pos2(x - 5.5, low - 5.0),
        ];
        p.add(Shape::convex_polygon(head, ink, Stroke::NONE));
    }

    /// Where something dragged sticks.
    pub fn edge(&self, p: &Painter, at: Time) {
        let line = Stroke::new(1.0, colors::TEXT_STRONG);
        p.vline(self.scale.x(at), self.scale.area.y_range(), line);
    }

    /// The rectangle that selects.
    pub fn frame(&self, p: &Painter, rect: Rect) {
        // (#2D4054 on an empty track: PR-TIMELINE-186.)
        let inside = Color32::from_rgba_unmultiplied(93, 169, 249, 64);
        p.rect_filled(rect, 0.0, inside);
        p.rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, colors::ACCENT),
            StrokeKind::Inside,
        );
    }
}

/// How far something was dragged, and how long it is then (PR-TOOLS-148 to 156).
pub(super) fn said(rate: FrameRate, (by, long): (Time, Option<Time>)) -> String {
    let sign = if by < Time::ZERO { "-" } else { "+" };
    let by = timecode(rate, Time(by.0.abs()));
    match long {
        Some(long) => {
            let name = bae_ui::tr("Duration");
            format!("{sign}{by}  {name}: {}", timecode(rate, long))
        }
        None => format!("{sign}{by}"),
    }
}

/// Text beside the pointer, never outside of the panel. (How it looks was not measured.)
pub(super) fn beside(p: &Painter, at: Pos2, text: String) {
    let text = p.layout_no_wrap(text, FontId::proportional(11.0), colors::TEXT);
    let size = text.size() + vec2(10.0, 6.0);
    let room = p.clip_rect().shrink(2.0);
    let left = (at.x + 14.0).min(room.right() - size.x).max(room.left());
    let top = (at.y + 18.0).min(room.bottom() - size.y).max(room.top());
    let rect = Rect::from_min_size(pos2(left, top), size);
    p.rect_filled(rect, 2.0, colors::PANEL);
    let line = Stroke::new(1.0, colors::SEPARATOR);
    p.rect_stroke(rect, 2.0, line, StrokeKind::Inside);
    p.galley(rect.min + vec2(5.0, 3.0), text, colors::TEXT);
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Where a transition of `clip` is drawn: over the lower part of its track, so that the cut can
/// still be taken hold of above it.
fn over(scale: &Scale, clip: &Clip, t: &Transition, comes: bool, row: Rect) -> Rect {
    let (from, to) = match comes {
        true => (clip.place.start() - t.before, clip.place.start() + t.after),
        false => (clip.place.end() - t.before, clip.place.end()),
    };
    let from = if t.both {
        from
    } else {
        from.max(clip.place.start())
    };
    let to = to.min(clip.place.end());
    let top = row.top() + (row.height() / 3.0).min(15.0);
    Rect::from_x_y_ranges(scale.x(from)..=scale.x(to), top..=row.bottom() - 2.0)
}

/// How far inside of a transition its left and its right end are taken hold of
/// (PR-TIMELINE-055).
const FADE_ENDS: [f32; 2] = [9.5, 10.5];

/// The transition that is drawn at `at`, and which end of it is there: the one before the cut
/// (`true`), the one behind it, or none that can be pulled.
pub(super) fn fade_at<'c>(
    scale: &Scale,
    clips: &'c [Clip],
    row: Rect,
    at: Pos2,
) -> Option<(&'c Transition, Option<bool>)> {
    let near = clips.partition_point(|c| c.place.start() <= scale.time(at.x));
    // (Its own clip may only begin there.)
    let around = clips[near.saturating_sub(2)..(near + 1).min(clips.len())].iter();
    let mut all = around.flat_map(|c| {
        let own = [(&c.transition_in, true), (&c.transition_out, false)];
        own.into_iter()
            .filter_map(move |(t, comes)| Some((c, t.as_ref()?, comes)))
    });
    let found = all.find_map(|(c, t, comes)| {
        let rect = over(scale, c, t, comes, row);
        rect.contains(at).then_some((rect, t))
    });
    let (rect, t) = found?;
    let near = |i: usize| FADE_ENDS[i].min(rect.width() / 3.0);
    let end = match () {
        () if at.x < rect.left() + near(0) => (t.before > Time::ZERO).then_some(true),
        () if at.x >= rect.right() - near(1) => (t.after > Time::ZERO).then_some(false),
        () => None,
    };
    Some((t, end))
}

/// A track that cannot be changed.
fn hatch(p: &Painter, row: Rect) {
    let p = p.with_clip_rect(row.intersect(p.clip_rect()));
    // (PR-TIMELINE-130, and that every eight points.)
    let line = Stroke::new(1.0, Color32::from_rgb(0x4a, 0x4a, 0x4a));
    let mut x = row.left() - row.height();
    while x < row.right() {
        p.line_segment(
            [pos2(x, row.bottom()), pos2(x + row.height(), row.top())],
            line,
        );
        x += 8.0;
    }
}
