//! The waveforms on the clips with sound. Each file is read through once, on a thread, and
//! kept as peaks; what is drawn of it goes by the clip's own place, speed and direction.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use bae_app::Resources;
use bae_edit::Timeline;
use bae_edit::query::{Clip, TrackKind};
use bae_media::conform::ConformedAudio;
use bae_media::{ItemSound, Waveform};
use bae_model::{AssetFile, PrimPath, Stage, Time};
use bae_render::AssetFiles;
use egui::{Color32, Painter, Rect, epaint::Mesh, pos2};

use super::scale::{ROW, Scale};

/// Samples in the finest peak: about 5 ms.
const FINEST: u32 = 256;
/// Narrower clips have none.
const LEAST: f32 = 8.0;
/// Below the name of a clip.
const TOP: f32 = 16.0;

/// From fine to coarse, each half as many as the one before.
type Levels = Arc<[Waveform]>;

/// Where a sound is: its file, as the project says it.
#[derive(Clone)]
struct Sound {
    file: AssetFile,
    of: ItemSound,
}

struct Ask {
    file: AssetFile,
    project: Option<PathBuf>,
}

/// By the file as the project says it. `None`: it is being read, or cannot be.
type Read = Arc<Mutex<HashMap<String, Option<Levels>>>>;

#[derive(Default)]
pub(super) struct Waves {
    read: Read,
    asks: Option<Sender<Ask>>,
    /// The sounds of sources, as of a version of the project.
    known: HashMap<PrimPath, Option<Sound>>,
    revision: u64,
}

impl Waves {
    /// Draws those of the clips on `rows` that are to be seen.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        p: &Painter,
        (stage, resources): (&Stage, &Resources),
        t: &Timeline,
        rows: &[(usize, f32)],
        (scale, down): (Scale, f32),
        color: impl Fn(&Clip) -> Color32,
    ) {
        if self.revision != stage.revision() {
            self.revision = stage.revision();
            self.known.clear();
        }
        let area = scale.area;
        let mut mesh = Mesh::default();
        for (i, y) in rows {
            let top = area.top() + y - down;
            let row = Rect::from_x_y_ranges(area.x_range(), top + TOP..=top + ROW - 4.0);
            let track = t.tracks.get(*i).filter(|_| row.intersects(area));
            let Some(track) = track.filter(|t| t.info.kind == TrackKind::Audio) else {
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
                let Some((levels, of)) = self.levels(p.ctx(), stage, resources, source) else {
                    continue;
                };
                let x = a.max(area.left()) + 1.0..b.min(area.right()) - 1.0;
                wave(
                    &mut mesh,
                    clip,
                    (&levels, of),
                    &scale,
                    (x, row),
                    color(clip),
                );
            }
        }
        if !mesh.is_empty() {
            p.add(egui::Shape::mesh(mesh));
        }
    }

    fn levels(
        &mut self,
        ctx: &egui::Context,
        stage: &Stage,
        resources: &Resources,
        source: &PrimPath,
    ) -> Option<(Levels, ItemSound)> {
        let known = self.known.entry(source.clone());
        let sound = known.or_insert_with(|| sound(stage, source)).as_ref()?;
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(there) = read.get(&sound.file.original) {
            return Some((there.clone()?, sound.of));
        }
        read.insert(sound.file.original.clone(), None);
        let project = resources
            .get::<bae_ui::files::ProjectFile>()
            .and_then(|p| p.get());
        let file = sound.file.clone();
        let asks = self.asks.get_or_insert_with(|| {
            let cache = resources.get::<Arc<ConformedAudio>>().cloned();
            reader(self.read.clone(), cache, ctx.clone())
        });
        let _ = asks.send(Ask { file, project });
        None
    }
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

/// Reads files one after the other.
fn reader(read: Read, cache: Option<Arc<ConformedAudio>>, ctx: egui::Context) -> Sender<Ask> {
    let (send, asks): (Sender<Ask>, Receiver<Ask>) = channel();
    let work = move || {
        bae_gpu::warm_up::lower_priority();
        let mut files: Option<(Option<PathBuf>, AssetFiles)> = None;
        for ask in asks {
            let there = files.take_if(|(project, _)| *project == ask.project);
            let (_, assets) = files.insert(there.unwrap_or_else(|| {
                let assets = AssetFiles::open(ask.project.as_deref());
                (ask.project.clone(), assets)
            }));
            let path = assets.resolve_file(&ask.file).ok().flatten();
            let original = || bae_model::asset::known(&ask.file.original).as_ref().into();
            let path = path.unwrap_or_else(original);
            let levels = ConformedAudio::open_source(cache.as_deref(), &path)
                .and_then(|mut file| Waveform::from_source(&mut file, FINEST))
                .map(coarser);
            match levels {
                Ok(levels) => {
                    let mut all = read.lock().unwrap_or_else(PoisonError::into_inner);
                    all.insert(ask.file.original, Some(levels));
                    drop(all);
                    ctx.request_repaint();
                }
                Err(error) => tracing::debug!("no waveform of {}: {error}", path.display()),
            }
        }
    };
    let thread = std::thread::Builder::new().name("bae-edit-waves".into());
    if let Err(error) = thread.spawn(work) {
        tracing::warn!("no waveforms: {error}");
    }
    send
}

fn coarser(finest: Waveform) -> Levels {
    let mut all = vec![finest];
    while let Some(next) = all.last().filter(|w| w.buckets() > 64) {
        let next = next.downsample(2);
        all.push(next);
    }
    all.into()
}

/// From the bottom up how loud the loudest channel is, a column for each point: as
/// Premiere draws them unless told otherwise.
fn wave(
    mesh: &mut Mesh,
    clip: &Clip,
    (levels, of): (&Levels, ItemSound),
    scale: &Scale,
    (x, row): (std::ops::Range<f32>, Rect),
    color: Color32,
) {
    let place = &clip.place;
    let Some(finest) = levels.first() else { return };
    let samples = scale.long(1.0).as_seconds() * place.speed / 100.0;
    let samples = samples * f64::from(finest.sample_rate);
    let fits = |w: &&Waveform| f64::from(w.frames_per_bucket) <= samples;
    let wave = levels.iter().rev().find(fits).unwrap_or(finest);
    let channels = usize::from(wave.channels.max(1));
    let (mut at, end) = (x.start.ceil(), x.end);
    let mut before = place.clip_time(scale.time(at));
    while at < end {
        let next = place.clip_time(scale.time(at + 1.0));
        let (a, b) = (before.min(next), before.max(next));
        before = next;
        let mut loud = 0.0_f32;
        for (a, b) in of.times(a, b) {
            if b <= a || b < Time::ZERO {
                continue;
            }
            let range = wave.bucket_range(a, b);
            let peaks = &wave.peaks[range.start * channels..range.end * channels];
            let most = |loud: f32, p: &[f32; 2]| loud.max(p[1]).max(-p[0]);
            loud = peaks.iter().fold(loud, most);
        }
        if loud > 0.0 {
            let top = row.bottom() - row.height() * loud.min(1.0);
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
        let rate = 48_000;
        let buckets = (rate / FINEST * 2) as usize;
        let level = |i: usize| if i < buckets / 2 { 0.0 } else { 0.5 };
        let wave_of = Waveform {
            sample_rate: rate,
            frames_per_bucket: FINEST,
            channels: 1,
            peaks: (0..buckets).map(|i| [-level(i), level(i)]).collect(),
        };
        let levels = coarser(wave_of);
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
                (&levels, ItemSound::default()),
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
