//! What a layer's footage sounds like, for effects that draw it themselves (AE
//! plug-ins that ask for a layer's audio).

use std::path::PathBuf;

/// Footage with sound: its file, and what the item makes of that (it loops, the file
/// starts later).
#[derive(Clone, Debug, PartialEq)]
pub struct SourceSound {
    /// `None`: it is not known where the file is, or not yet.
    pub file: Option<PathBuf>,
    #[cfg(feature = "media")]
    pub(crate) item: bae_media::ItemSound,
}

impl SourceSound {
    /// The sound of the footage item `item`.
    pub(crate) fn of(item: &bae_model::PrimView<'_>) -> Self {
        #[cfg(not(feature = "media"))]
        let _ = item;
        SourceSound {
            file: None,
            #[cfg(feature = "media")]
            item: bae_media::ItemSound::of(item),
        }
    }

    /// Hashes what it sounds like.
    pub(crate) fn hash_into(&self, h: &mut impl std::hash::Hasher) {
        std::hash::Hash::hash(&format!("{self:?}"), h);
    }

    /// `count` pairs of samples (left, right) from the footage's second `from` on,
    /// `rate` a second; silence where it has no sound.
    #[cfg(feature = "media")]
    pub fn read(&self, from: f64, count: usize, rate: u32) -> Result<Vec<f32>, String> {
        use bae_media::visual_audio::AudioWindows;
        static OPEN: std::sync::Mutex<Option<AudioWindows>> = std::sync::Mutex::new(None);
        let Some(file) = &self.file else {
            return Ok(vec![0.0; count * 2]);
        };
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        (open.get_or_insert_default())
            .stereo(file, self.item, from, count, rate)
            .map_err(|e| format!("{}: {e}", file.display()))
    }

    /// Silence: this BAE reads no media.
    #[cfg(not(feature = "media"))]
    pub fn read(&self, _from: f64, count: usize, _rate: u32) -> Result<Vec<f32>, String> {
        Ok(vec![0.0; count * 2])
    }
}

/// What the comp a layer shows sounds like, mixed: its layers' own places, levels and
/// switches count.
pub struct CompSound {
    /// The state of the document it was read in, by whoever read it.
    pub(crate) revision: u64,
    /// Of what it sounds like: effect caches key on it.
    pub(crate) content: u64,
    #[cfg(feature = "media")]
    pub(crate) mix: std::sync::Mutex<bae_media::mix::AudioMix>,
}

impl std::fmt::Debug for CompSound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompSound")
            .field("content", &self.content)
            .finish_non_exhaustive()
    }
}

impl PartialEq for CompSound {
    fn eq(&self, other: &Self) -> bool {
        self.content == other.content
    }
}

impl CompSound {
    /// The sound of `comp`; `place`: where a footage item's file is.
    #[cfg(feature = "media")]
    pub(crate) fn of(
        stage: &bae_model::Stage,
        comp: &bae_model::PrimPath,
        place: &dyn Fn(&bae_model::PrimView<'_>) -> Option<PathBuf>,
    ) -> Self {
        use bae_media::mix::{AudioMix, Switches};
        let mix = AudioMix::with_switches(stage, comp, place, Switches::NESTED);
        CompSound {
            revision: stage.revision(),
            content: mix.content(),
            mix: mix.into(),
        }
    }

    /// `count` pairs of samples (left, right) from the comp's second `from` on, `rate` a
    /// second.
    #[cfg(feature = "media")]
    pub fn read(&self, from: f64, count: usize, rate: u32) -> Result<Vec<f32>, String> {
        let mut out = vec![[0.0; 2]; count];
        let start = (from * f64::from(rate)).round() as i64;
        let mut mix = self.mix.lock().unwrap_or_else(|e| e.into_inner());
        mix.render(start, rate, &mut out)
            .map_err(|e| e.to_string())?;
        Ok(out.into_flattened())
    }

    /// Silence: this BAE reads no media.
    #[cfg(not(feature = "media"))]
    pub fn read(&self, _from: f64, count: usize, _rate: u32) -> Result<Vec<f32>, String> {
        Ok(vec![0.0; count * 2])
    }
}
