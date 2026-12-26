//! The waveforms on the clips with sound: what is kept of each file ([`PeakStore`]), drawn by
//! the clip's own place, speed and direction.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use bae_app::Resources;
use bae_edit::Timeline;
use bae_edit::query::{Clip, TrackKind};
use bae_media::ItemSound;
use bae_media::conform::ConformedAudio;
use bae_media::peaks::{Find, PeakStore, Peaks};
use bae_model::{AssetFile, PrimPath, Stage, Time};
use bae_render::AssetFiles;
use egui::{Color32, Painter, Rect, epaint::Mesh, pos2};

use super::scale::{Rows, Scale};

/// Narrower clips have none.
const LEAST: f32 = 8.0;
/// Below the name of a clip.
const TOP: f32 = 16.0;

/// Where a sound is: its file, as the project says it.
#[derive(Clone)]
struct Sound {
    file: AssetFile,
    of: ItemSound,
}

/// What is drawn, and where.
pub(super) struct Shown<'a> {
    pub timeline: &'a Timeline,
    pub rows: &'a Rows,
    pub scale: Scale,
}

/// The files of a project, opened on the reading thread when the first is looked for.
type Files = Arc<Mutex<Option<(Option<std::path::PathBuf>, AssetFiles)>>>;

#[derive(Default)]
pub(super) struct Waves {
    store: Option<PeakStore>,
    files: Files,
    /// The sounds of sources, as of a version of the project.
    known: HashMap<PrimPath, Option<Sound>>,
    revision: u64,
}

impl Waves {
    /// Draws those of the clips that are to be seen.
    pub fn draw(
        &mut self,
        p: &Painter,
        (stage, resources): (&Stage, &Resources),
        shown: &Shown<'_>,
        color: impl Fn(&Clip) -> Color32,
    ) {
        if self.revision != stage.revision() {
            self.revision = stage.revision();
            self.known.clear();
        }
        let scale = &shown.scale;
        let area = scale.area;
        let mut mesh = Mesh::default();
        for row in shown.rows.seen() {
            let rect = row.rect;
            let row_of = rect
                .with_min_y(rect.top() + TOP)
                .with_max_y(rect.bottom() - 4.0);
            let track = shown.timeline.tracks.get(row.track);
            let track = track.filter(|t| t.info.kind == TrackKind::Audio);
            let Some(track) = track.filter(|_| row_of.height() > 4.0) else {
                continue;
            };
            let clips = track.clips();
            let first = clips.partition_point(|c| c.place.start() <= scale.from);
            let seen = clips[first.saturating_sub(1)..].iter();
            for clip in seen.take_while(|c| c.place.start() < scale.until()) {
                let (a, b) = (scale.x(clip.place.start()), scale.x(clip.place.end()));
                if b - a < LEAST {
                    continue;
                }
                let Some(source) = &clip.source else { continue };
                let Some((peaks, of)) = self.peaks(p.ctx(), stage, resources, source) else {
                    continue;
                };
                let x = a.max(area.left()) + 1.0..b.min(area.right()) - 1.0;
                wave(
                    &mut mesh,
                    clip,
                    (&peaks, of),
                    scale,
                    (x, row_of),
                    color(clip),
                );
            }
        }
        if !mesh.is_empty() {
            p.add(egui::Shape::mesh(mesh));
        }
    }

    fn peaks(
        &mut self,
        ctx: &egui::Context,
        stage: &Stage,
        resources: &Resources,
        source: &PrimPath,
    ) -> Option<(Arc<Peaks>, ItemSound)> {
        let known = self.known.entry(source.clone());
        let sound = known.or_insert_with(|| sound(stage, source)).as_ref()?;
        let store = self.store.get_or_insert_with(|| {
            let cache = resources.get::<Arc<ConformedAudio>>().cloned();
            let ctx = ctx.clone();
            PeakStore::new(cache, move || ctx.request_repaint())
        });
        let find = || {
            let project = resources
                .get::<bae_ui::files::ProjectFile>()
                .and_then(|p| p.get());
            find(self.files.clone(), project, sound.file.clone())
        };
        let peaks = store.get(&sound.file.original, find)?;
        Some((peaks, sound.of))
    }
}

/// Where `file` of `project` is now.
fn find(files: Files, project: Option<std::path::PathBuf>, file: AssetFile) -> Find {
    Box::new(move || {
        let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
        let there = files.take_if(|(of, _)| *of == project);
        let (_, assets) = files.insert(there.unwrap_or_else(|| {
            let assets = AssetFiles::open(project.as_deref());
            (project, assets)
        }));
        let path = assets.resolve_file(&file).ok().flatten();
        path.or_else(|| Some(bae_model::asset::known(&file.original).as_ref().into()))
    })
}

/// What `source` sounds like, when it is a file.
fn sound(stage: &Stage, source: &PrimPath) -> Option<Sound> {
    let mut view = stage.prim(source)?;
    // A part of another item plays as that one does.
    if view.value("kind").and_then(|k| k.as_str()) == Some("subclip")
        && let Some(whole) = view.value("subclip:of").and_then(|v| v.as_prim_ref())
    {
        view = stage.prim(whole)?;
    }
    let heard = view.value("has_audio")?.as_bool()?;
    heard.then_some(())?;
    Some(Sound {
        file: AssetFile::from_prim(&view)?,
        of: ItemSound::of(&view),
    })
}

/// From the bottom up how loud the loudest channel is, a column for each point.
fn wave(
    mesh: &mut Mesh,
    clip: &Clip,
    (peaks, of): (&Peaks, ItemSound),
    scale: &Scale,
    (x, row): (std::ops::Range<f32>, Rect),
    color: Color32,
) {
    let place = &clip.place;
    let long = scale.long(1.0).0 as f64 * place.speed / 100.0;
    let level = peaks.level(Time(long as i64));
    let (mut at, end) = (x.start.ceil(), x.end);
    let mut before = place.clip_time(scale.time(at));
    while at < end {
        let next = place.clip_time(scale.time(at + 1.0));
        let (a, b) = (before.min(next), before.max(next));
        before = next;
        let parts = of.times(a, b).into_iter();
        let parts = parts.filter(|(a, b)| b > a && *b >= Time::ZERO);
        let loud = parts.map(|(a, b)| level.loudest(a, b)).fold(0.0, f32::max);
        if loud > 0.0 {
            let top = row.bottom() - row.height() * loud;
            let column = Rect::from_min_max(pos2(at, top), pos2(at + 1.0, row.bottom()));
            mesh.add_colored_rect(column, color);
        }
        at += 1.0;
    }
}

#[cfg(test)]
mod tests {
    use bae_edit::Place;

    use super::*;

    /// A second of nothing, then a second at a half: seen forwards, backwards and twice as fast.
    #[test]
    fn it_follows_the_clip() {
        let (rate, each) = (48_000, 256);
        let buckets = (rate / each * 2) as usize;
        let level = |i: usize| if i < buckets / 2 { 0.0 } else { 0.5 };
        let peaks = Peaks::of(&bae_media::Waveform {
            sample_rate: rate,
            frames_per_bucket: each,
            channels: 1,
            peaks: (0..buckets).map(|i| [-level(i), level(i)]).collect(),
        });
        let row = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 20.0));
        let scale = Scale {
            area: row,
            from: Time::ZERO,
            scale: 100.0,
        };
        let long = |s: f64| Time::from_seconds(s);
        let columns = |speed: f64, reverse: bool| {
            let mut place = Place::new(Time::ZERO, Time::ZERO, long(200.0 / speed));
            (place.speed, place.reverse) = (speed, reverse);
            if reverse {
                place.anchor_source = long(2.0);
            }
            let clip = Clip::new(
                PrimPath::new("/c").unwrap(),
                PrimPath::new("/a").unwrap(),
                place,
            );
            let mut mesh = Mesh::default();
            let x = 0.0..(20_000.0 / speed) as f32;
            wave(
                &mut mesh,
                &clip,
                (&peaks, ItemSound::default()),
                &scale,
                (x, row),
                Color32::RED,
            );
            let x = |v: &egui::epaint::Vertex| v.pos.x;
            let all = || mesh.vertices.iter().map(x);
            (all().fold(f32::MAX, f32::min), all().fold(0.0, f32::max))
        };
        let near = |got: (f32, f32), want: (f32, f32)| {
            let off = (got.0 - want.0).abs().max((got.1 - want.1).abs());
            assert!(off <= 1.5, "{got:?} is not {want:?}");
        };
        near(columns(100.0, false), (100.0, 200.0));
        near(columns(100.0, true), (0.0, 100.0));
        near(columns(200.0, false), (50.0, 100.0));
    }
}
