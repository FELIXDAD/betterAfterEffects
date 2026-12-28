//! How loud the selected sounds get, for Audio Gain: they are listened to on another thread.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use bae_edit::query::{self, TrackKind};
use bae_media::ItemSound;
use bae_media::conform::ConformedAudio;
use bae_model::{AssetFile, PrimPath, Stage, Time};
use bae_render::AssetFiles;
use bae_ui::PanelContext;
use bae_ui::files::ProjectFile;

use crate::session::EditSession;

/// How finely it is looked at.
const FINE: Time = Time(Time::FLICKS_PER_SECOND / 100);

struct Sound {
    clip: PrimPath,
    file: AssetFile,
    of: ItemSound,
    /// From where to where of the source it plays.
    ends: (Time, Time),
}

/// The loudest moment of each clip, in dB, once it is known.
#[derive(Clone, Default)]
pub(crate) struct Loudest(Arc<Mutex<Option<Vec<(PrimPath, f64)>>>>);

fn sounds(session: &EditSession, stage: &Stage) -> Vec<Sound> {
    let Some(t) = session.timeline() else {
        return Vec::new();
    };
    let chosen = session.chosen();
    let own = chosen.iter().filter_map(|c| {
        let (track, clip) = t.clip(c)?;
        let is = t.tracks[track].info.kind == TrackKind::Audio;
        let source = clip.source.as_ref().filter(|_| is)?;
        let view = stage.prim(&query::whole(stage, source))?;
        let ends = [clip.place.start(), clip.place.end()].map(|t| clip.place.clip_time(t));
        Some(Sound {
            clip: clip.path.clone(),
            file: AssetFile::from_prim(&view)?,
            of: ItemSound::of(&view),
            ends: (ends[0].min(ends[1]), ends[0].max(ends[1])),
        })
    });
    own.collect()
}

fn listen(sound: &Sound, assets: &AssetFiles, cache: Option<&ConformedAudio>) -> Option<f64> {
    let path = assets.resolve_file(&sound.file).ok().flatten();
    let path = path.unwrap_or_else(|| PathBuf::from(&sound.file.original));
    let peaks = ConformedAudio::peaks(cache, &path).ok()?;
    let level = peaks.level(FINE);
    let parts = sound.of.times(sound.ends.0, sound.ends.1).into_iter();
    let parts = parts.filter(|(a, b)| b > a && *b >= Time::ZERO);
    let loud = parts.map(|(a, b)| level.loudest(a, b)).fold(0.0, f32::max);
    Some(20.0 * f64::from(loud).log10())
}

impl Loudest {
    pub fn of(cx: &PanelContext<'_>, session: &EditSession) -> Self {
        let out = Loudest::default();
        let all = sounds(session, cx.stage);
        let project = cx.resources.get::<ProjectFile>().and_then(|p| p.get());
        let cache = cx.resources.get::<Arc<ConformedAudio>>().cloned();
        let into = out.0.clone();
        let work = move || {
            let assets = AssetFiles::open(project.as_deref());
            let own = all.iter().filter_map(|s| {
                let loud = listen(s, &assets, cache.as_deref())?;
                Some((s.clip.clone(), loud))
            });
            let own = own.collect();
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(own);
            bae_gpu::warm_up::request_redraw();
        };
        let thread = std::thread::Builder::new().name("peaks".into());
        if let Err(why) = thread.spawn(work) {
            tracing::warn!("nobody listens to the clips: {why}");
        }
        out
    }

    /// The loudest of all of them; `None`: they are still listened to, or silent.
    pub fn most(&self) -> Option<f64> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let all = known.as_ref()?.iter().map(|(_, db)| *db);
        all.filter(|db| db.is_finite()).reduce(f64::max)
    }

    pub fn of_clip(&self, clip: &PrimPath) -> Option<f64> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let own = known.as_ref()?.iter().find(|(c, _)| c == clip);
        own.map(|(_, db)| *db).filter(|db| db.is_finite())
    }
}
