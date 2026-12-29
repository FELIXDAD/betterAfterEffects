//! All cameras of the multi-camera clip at the playhead beside each other: a click on one lets the
//! clip show that, and cuts it there while it plays. (That it is so is Premiere's; how it looks
//! was not measured.)

use bae_edit::query::TrackKind;
use bae_edit::{Timeline, multicam};
use bae_model::{PrimPath, Stage, Time};
use bae_ui::theme::color as colors;
use bae_ui::{Invocation, PanelContext, theme};
use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;

use super::screen::{Kit, Screen, Wanted};
use crate::session::EditSession;

/// So many have room.
const MOST: usize = 16;
const GAP: f32 = 4.0;
/// Around the one that is seen: while it stands, and while it plays.
const SEEN: Color32 = Color32::from_rgb(0xf2, 0xc0, 0x2c);
const PLAYS: Color32 = Color32::from_rgb(0xe0, 0x40, 0x38);

#[derive(Default)]
pub(super) struct Cameras {
    screens: Vec<Screen>,
    /// The sequence of the cameras, as of a version of the project.
    known: Option<(u64, PrimPath, Timeline)>,
}

/// The multi-camera clip that is seen at a time, the uppermost.
fn here(t: &Timeline, now: Time) -> Option<(&bae_edit::query::Clip, usize)> {
    let seen = t.frame_at(now).video;
    let mut seen = seen.iter().rev();
    seen.find_map(|i| Some((i.clip, i.clip.camera?)))
}

/// So many beside each other, and so many rows.
fn grid(count: usize) -> (usize, usize) {
    let across = (1..).find(|n| n * n >= count).unwrap_or(1);
    (across, count.div_ceil(across))
}

impl Cameras {
    fn source(&mut self, stage: &Stage, path: &PrimPath) -> Option<&Timeline> {
        let now = stage.revision();
        let same = |k: &(u64, PrimPath, Timeline)| k.0 == now && k.1 == *path;
        if !self.known.as_ref().is_some_and(same) {
            self.known = Some((now, path.clone(), Timeline::read(stage, path)?));
        }
        self.known.as_ref().map(|k| &k.2)
    }

    /// Draws them in `room`. What was pressed.
    pub fn ui(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        kit: &Kit,
        session: &EditSession,
        (t, room): (&Timeline, Rect),
    ) -> Option<Invocation> {
        let now = session.playhead();
        let frame = t.sequence.frame_rate.frame_duration();
        let own = here(t, now).and_then(|(c, camera)| Some((c, camera, c.source.as_ref()?)));
        let Some((clip, camera, source)) = own else {
            self.screens.clear();
            let text = bae_ui::tr("No multi-camera clip is here.");
            let (at, font) = (room.center(), theme::body());
            ui.painter()
                .text(at, Align2::CENTER_CENTER, text, font, colors::TEXT_DIM);
            return None;
        };
        let at = clip.shows(now, frame);
        let count = multicam::cameras(cx.stage, source).len().min(MOST);
        self.source(cx.stage, source)?;
        let Cameras { screens, known } = self;
        let inner = &known.as_ref()?.2;
        let (across, down) = grid(count);
        let cell = vec2(
            (room.width() - GAP * (across - 1) as f32) / across as f32,
            (room.height() - GAP * (down - 1) as f32) / down as f32,
        );
        let s = &inner.sequence;
        let shape = vec2(s.size[0] as f32 * s.pixel_aspect as f32, s.size[1] as f32);
        let zoom = (cell.x / shape.x).min(cell.y / shape.y).max(0.0);
        // (As fine as it is seen, and no finer.)
        let pixels = shape.y * zoom * ui.ctx().pixels_per_point();
        let step = [8, 4, 2]
            .into_iter()
            .find(|n| s.size[1] as f32 / *n as f32 >= pixels);
        let project = cx.resources.get::<bae_ui::files::ProjectFile>();
        let project = project.and_then(|p| p.get());
        let plays = session.plays().unwrap_or(0.0);
        screens.truncate(count);
        let tracks = inner.tracks.iter();
        let tracks = tracks.filter(|t| t.info.kind == TrackKind::Video);
        let mut pressed = None;
        for (i, track) in tracks.take(count).enumerate() {
            let place = vec2((i % across) as f32, (i / across) as f32) * (cell + vec2(GAP, GAP));
            let place = Rect::from_min_size(room.min + place, cell);
            let picture = Rect::from_center_size(place.center(), shape * zoom);
            let p = ui.painter_at(place);
            p.rect_filled(picture, 0.0, Color32::BLACK);
            while screens.len() <= i {
                screens.push(super::open(cx.resources, kit)?);
            }
            let clips = track.clips().iter().rev();
            let film = { clips }.find(|c| c.place.contains(at));
            if let Some((film, path)) = film.and_then(|c| Some((c, c.source.as_ref()?))) {
                let of = bae_edit::query::source(cx.stage, path);
                let rate = of.as_ref().and_then(|s| s.frame_rate);
                let wanted = Wanted {
                    stage: cx.stage,
                    copy: 0,
                    project: project.clone(),
                    path,
                    step: step.unwrap_or(1),
                    channel: 0,
                    held: Vec::new(),
                    at: film.source_at(at),
                    frame: rate.map_or(frame, |r| r.frame_duration()),
                    speed: plays * clip.place.speed / 100.0 * film.place.speed / 100.0,
                    end: of.and_then(|s| s.duration).unwrap_or(Time::MAX),
                };
                let screen = &mut screens[i];
                screen.want(&wanted, ui.ctx());
                if let Some(shown) = screen.picture() {
                    let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    p.image(shown, picture, all, Color32::WHITE);
                }
            }
            let name = match track.info.name.is_empty() {
                true => format!("{}", i + 1),
                false => track.info.name.clone(),
            };
            let at = picture.left_bottom() + vec2(6.0, -4.0);
            p.text(
                at,
                Align2::LEFT_BOTTOM,
                &name,
                theme::small(),
                Color32::WHITE,
            );
            if i + 1 == camera {
                let color = if plays == 0.0 { SEEN } else { PLAYS };
                let line = Stroke::new(2.0, color);
                p.rect_stroke(picture, 0.0, line, StrokeKind::Inside);
            }
            let r = ui.interact(picture, ui.id().with(("camera", i)), Sense::click());
            r.widget_info(|| {
                let kind = egui::WidgetType::RadioButton;
                egui::WidgetInfo::selected(kind, true, i + 1 == camera, &name)
            });
            if r.clicked() {
                let params = json!({"to": i + 1, "cut": plays != 0.0});
                pressed = Some(Invocation::with_params(crate::actions::CAMERA, params));
            }
        }
        pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_they_are_laid_out() {
        let all: Vec<_> = [1, 2, 3, 4, 5, 9, 10].map(grid).into();
        assert_eq!(
            all,
            [(1, 1), (2, 1), (2, 2), (2, 2), (3, 2), (3, 3), (4, 3)]
        );
    }
}
