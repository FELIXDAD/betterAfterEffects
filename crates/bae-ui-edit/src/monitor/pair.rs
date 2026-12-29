//! Two pictures beside each other: what is before and behind a cut while it is trimmed, or the
//! ends of what is slipped. Where things are was measured (PR-PROGRAM-MONITOR-601 to 611, and
//! PR-TOOLS-148 to 158 for what is shown while something is dragged).

use bae_edit::query::Clip;
use bae_edit::{Edge, Timeline};
use bae_model::{PrimPath, Time};
use bae_ui::theme::{self, color as colors};
use bae_ui::{Invocation, PanelContext, tr};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::json;

use super::screen::{Kit, Screen, Wanted};
use crate::pictures::Pictures;
use crate::session::{EditSession, Points};
use crate::timecode::timecode;

/// Between the pictures and the buttons under them, and how high those are.
const GAP: f32 = 4.0;
const BUTTON: f32 = 23.3;
/// How wide they are, and from the middle to theirs.
const BUTTONS: [(i64, f32, f32); 4] = [
    (-5, 53.3, -97.3),
    (-1, 40.0, -46.0),
    (1, 40.0, 44.0),
    (5, 53.3, 96.0),
];

/// A picture of a source, at a time of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shows {
    source: PrimPath,
    at: Time,
}

impl Shows {
    /// Its first picture, or the last.
    fn of(t: &Timeline, clip: &Clip, last: bool) -> Option<Self> {
        let frame = t.sequence.frame_rate.frame_duration();
        let at = match last {
            true => clip.place.end() - frame,
            false => clip.place.start(),
        };
        Some(Shows {
            source: clip.source.clone()?,
            at: clip.shows(at, frame),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Pair {
    large: [Option<Shows>; 2],
    /// Over them, small: what is next to that.
    small: [Option<Shows>; 2],
}

/// The clips of its track that touch a clip.
fn beside<'t>(t: &'t Timeline, clip: &PrimPath) -> Option<(&'t Clip, [Option<&'t Clip>; 2])> {
    let (track, own) = t.clip(clip)?;
    let all = t.tracks[track].clips();
    let before = all.iter().find(|c| c.place.end() == own.place.start());
    let after = all.iter().find(|c| c.place.start() == own.place.end());
    Some((own, [before, after]))
}

impl Pair {
    /// At an end of a clip.
    pub fn at(t: &Timeline, clip: &PrimPath, edge: Edge) -> Option<Self> {
        let (own, [before, after]) = beside(t, clip)?;
        let (before, after) = match edge {
            Edge::In => (before, Some(own)),
            Edge::Out => (Some(own), after),
        };
        let large = [
            before.and_then(|c| Shows::of(t, c, true)),
            after.and_then(|c| Shows::of(t, c, false)),
        ];
        let small = [None, None];
        Some(Pair { large, small })
    }

    /// Of a clip that shows other parts of its source; what is beside it is small.
    pub fn slipped(t: &Timeline, clip: &PrimPath) -> Option<Self> {
        let (own, _) = beside(t, clip)?;
        let Pair { large: small, .. } = Pair::slid(t, clip)?;
        let large = [Shows::of(t, own, false), Shows::of(t, own, true)];
        Some(Pair { large, small })
    }

    /// Of a clip that goes to and fro between two others.
    pub fn slid(t: &Timeline, clip: &PrimPath) -> Option<Self> {
        let (_, [before, after]) = beside(t, clip)?;
        let large = [
            before.and_then(|c| Shows::of(t, c, true)),
            after.and_then(|c| Shows::of(t, c, false)),
        ];
        let small = [None, None];
        Some(Pair { large, small })
    }

    /// Of the cut that is selected, of a picture where there is one.
    pub fn of(t: &Timeline, points: &Points) -> Option<Self> {
        let picture = |(clip, _): &&(PrimPath, Edge)| {
            t.clip(clip)
                .is_some_and(|(i, _)| t.tracks[i].info.kind == bae_edit::query::TrackKind::Video)
        };
        let own = points.ends.iter().find(picture).or(points.ends.first())?;
        Pair::at(t, &own.0, own.1)
    }
}

/// Where the cut is that is selected.
pub(crate) fn cut_of(t: &Timeline, points: &Points) -> Option<Time> {
    let (clip, edge) = points.ends.first()?;
    let place = t.clip(clip)?.1.place;
    Some(match edge {
        Edge::In => place.start(),
        Edge::Out => place.end(),
    })
}

/// The two pictures, made while there is something to show.
#[derive(Default)]
pub(super) struct Beside {
    screens: [Option<Screen>; 2],
    pictures: Pictures,
}

impl Beside {
    /// Draws them in `room`. What was pressed.
    pub fn ui(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        kit: &Kit,
        session: &EditSession,
        (t, room): (&Timeline, Rect),
    ) -> Option<Invocation> {
        let trims = session.trims.filter(|_| session.pair.is_none());
        let pair = match &session.pair {
            Some(pair) => pair.clone(),
            None => Pair::of(t, session.points.as_ref()?)?,
        };
        let s = &t.sequence;
        let wide = s.size[0] as f32 * s.pixel_aspect as f32 / s.size[1].max(1) as f32;
        let below = GAP + BUTTON + 14.0;
        let half = (room.width() / 2.0).min((room.height() - below) * wide);
        if half < 20.0 {
            return None;
        }
        let high = half / wide;
        let top = room.center().y - (high + below) / 2.0;
        let p = ui.painter_at(room);
        let ink = f32::round(half * 0.125);
        for (i, shows) in pair.large.iter().enumerate() {
            let left = room.center().x + half * (i as f32 - 1.0);
            let at = Rect::from_min_size(pos2(left, top), vec2(half, high));
            p.rect_filled(at, 0.0, Color32::BLACK);
            let Some(shows) = shows else { continue };
            let Some(own) = Timeline::read(cx.stage, &shows.source) else {
                continue;
            };
            let rate = own.sequence.frame_rate;
            let screen = &mut self.screens[i];
            if screen.is_none() {
                *screen = super::open(cx.resources, kit);
            }
            if let Some(screen) = screen {
                let project = cx.resources.get::<bae_ui::files::ProjectFile>();
                let wanted = Wanted {
                    stage: cx.stage,
                    copy: 0,
                    project: project.and_then(|p| p.get()),
                    path: &shows.source,
                    step: 1,
                    channel: 0,
                    held: Vec::new(),
                    at: shows.at,
                    frame: rate.frame_duration(),
                    speed: 0.0,
                    end: own.duration(),
                };
                screen.want(&wanted, ui.ctx());
                if let Some(picture) = screen.picture() {
                    let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    let size = own.sequence.size.map(|n| n as f32);
                    let size = vec2(size[0] * own.sequence.pixel_aspect as f32, size[1]);
                    let size = size * (at.width() / size.x).min(at.height() / size.y);
                    let at = Rect::from_center_size(at.center(), size);
                    p.image(picture, at, all, Color32::WHITE);
                }
            }
            // The time of it, large, in the middle above its lower edge.
            let text = timecode(rate, shows.at);
            let font = FontId::proportional(ink);
            let text = p.layout_no_wrap(text, font, Color32::WHITE);
            let size = text.size() + vec2(half * 0.03, 0.0);
            let place = pos2(at.center().x - size.x / 2.0, at.bottom() - 2.7 - size.y);
            let dark = Rect::from_min_size(place, size);
            p.rect_filled(dark, 0.0, Color32::from_black_alpha(102));
            p.galley(dark.min + vec2(half * 0.015, 0.0), text, Color32::WHITE);
        }
        for (i, shows) in pair.small.iter().enumerate() {
            let Some(shows) = shows else { continue };
            let of = (cx.stage, cx.resources);
            let picture = self.pictures.of(ui.ctx(), of, &shows.source, shows.at);
            let Some(picture) = picture else { continue };
            // (How large they are was not measured.)
            let size = vec2(half, high) / 4.0;
            let middle = room.center().x + (half / 2.0) * (2.0 * i as f32 - 1.0);
            let at = pos2(
                middle,
                (top - size.y / 2.0 - 4.0).max(room.top() + size.y / 2.0),
            );
            let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let at = Rect::from_center_size(at, size);
            p.image(picture.id(), at, all, Color32::WHITE);
        }
        let from = trims?;

        // It is trimmed here: lines over and under both, how far it went, and the buttons.
        let both = Rect::from_min_size(pos2(room.center().x - half, top), vec2(2.0 * half, high));
        let line = Stroke::new(3.0, Color32::from_rgb(0x2a, 0xc8, 0xd6));
        p.hline(both.x_range(), both.top(), line);
        p.hline(both.x_range(), both.bottom(), line);
        let rate = s.frame_rate;
        let cut = cut_of(t, session.points.as_ref()?)?;
        let went = rate.time_to_frame(cut) - rate.time_to_frame(from);
        let y = both.bottom() + GAP + BUTTON / 2.0;
        for side in [-1.0, 1.0] {
            let at = pos2(room.center().x + side * 150.0, y);
            let font = theme::font(12.0);
            let text = if went > 0 {
                format!("+{went}")
            } else {
                went.to_string()
            };
            p.text(at, Align2::CENTER_CENTER, text, font, colors::TEXT);
        }
        let mut pressed = None;
        let large = session.prefs.number("large_frames") as i64;
        for (by, wide, off) in BUTTONS {
            let frames = if by.abs() == 1 {
                by
            } else {
                by.signum() * large
            };
            let at = pos2(room.center().x + off, y);
            let at = Rect::from_center_size(at, vec2(wide, BUTTON));
            let r = ui.interact(
                at.intersect(room),
                ui.id().with(("trim", by)),
                Sense::click(),
            );
            let title = tr(match by {
                -5 => "Trim Backward Many",
                -1 => "Trim Backward",
                1 => "Trim Forward",
                _ => "Trim Forward Many",
            });
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
            let gray = if r.hovered() { 0x80 } else { 0x6a };
            p.rect_filled(at, BUTTON / 2.0, Color32::from_gray(gray));
            let (font, white) = (theme::font(12.0), Color32::WHITE);
            p.text(
                at.center(),
                Align2::CENTER_CENTER,
                format!("{frames:+}"),
                font,
                white,
            );
            if r.on_hover_text(title).clicked() {
                pressed = Some(Invocation::with_params(
                    "edit.trim_by",
                    json!({ "by": frames }),
                ));
            }
        }
        // The default transitions, between them.
        let at = Rect::from_center_size(pos2(room.center().x - 0.6, y), vec2(18.0, 18.0));
        let r = ui.interact(
            at.intersect(room),
            ui.id().with("trim fade"),
            Sense::click(),
        );
        let title = tr("Apply Default Transitions to Selection");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
        let square = at.shrink(3.0);
        let line = Stroke::new(
            1.0,
            if r.hovered() {
                colors::TEXT_STRONG
            } else {
                colors::ICON
            },
        );
        p.rect_stroke(square, 0.0, line, egui::StrokeKind::Inside);
        p.line_segment([square.left_bottom(), square.right_top()], line);
        if r.on_hover_text(title).clicked() {
            pressed = Some(Invocation::new("edit.transition"));
        }
        pressed
    }
}
