//! A small picture at the beginning of each clip on a track that is high enough, under its name
//! (Show Video Thumbnails, Video Head Thumbnails). From which height on was not measured.

use bae_app::Resources;
use bae_edit::query::{Clip, TrackKind};
use bae_model::Stage;
use egui::{Color32, Painter, Rect, pos2, vec2};

use super::waves::Shown;
use crate::pictures::Pictures;

/// Below the name of a clip, and over its lower edge.
const TOP: f32 = 20.0;
const BOTTOM: f32 = 3.0;
/// Lower ones have none, nor have narrower clips.
const LEAST: f32 = 24.0;
const NARROW: f32 = 26.0;

/// `over`: draws what lies over the pictures (the clip's transitions).
pub(super) fn draw(
    pictures: &mut Pictures,
    p: &Painter,
    (stage, resources): (&Stage, &Resources),
    shown: &Shown<'_>,
    over: impl Fn(&Clip, Rect),
) {
    let (scale, area) = (&shown.scale, shown.scale.area);
    let frame = shown.timeline.sequence.frame_rate.frame_duration();
    for row in shown.rows.seen() {
        let rect = row.rect;
        let high = rect.height() - TOP - BOTTOM;
        let track = shown.timeline.tracks.get(row.track);
        let track = track.filter(|t| t.info.kind == TrackKind::Video);
        let Some(track) = track.filter(|_| high >= LEAST) else {
            continue;
        };
        let clips = track.clips();
        let first = clips.partition_point(|c| c.place.start() <= scale.from);
        let seen = clips[first.saturating_sub(1)..].iter();
        for clip in seen.take_while(|c| c.place.start() < scale.until()) {
            let x = scale.x(clip.place.start())..scale.x(clip.place.end());
            // (Its beginning is out of sight: so is the picture.)
            if x.end - x.start < NARROW || x.start + 2.0 * high < area.left() {
                continue;
            }
            let Some(source) = &clip.source else { continue };
            let t = clip.shows(clip.place.start(), frame);
            let of = pictures.of(p.ctx(), (stage, resources), source, t);
            let Some(picture) = of else { continue };
            let size = picture.size_vec2();
            let size = size * (high / size.y.max(1.0));
            let at = Rect::from_min_size(pos2(x.start + 3.0, rect.top() + TOP), size);
            let inside = Rect::from_x_y_ranges(x.start + 1.0..=x.end - 1.0, rect.y_range());
            let p = p.with_clip_rect(inside.intersect(p.clip_rect()));
            let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(1.0, 1.0));
            let ink = match clip.enabled {
                true => Color32::WHITE,
                false => Color32::from_gray(0x80),
            };
            p.image(picture.id(), at, whole, ink);
            over(clip, Rect::from_x_y_ranges(x.start..=x.end, rect.y_range()));
        }
    }
}
