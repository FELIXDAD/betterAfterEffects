//! Video trimming hooks (ARCHITECTURE §16): packaging keeps only the part of a
//! movie the project uses. Image sequences are trimmed here (only the used frame
//! files are packed); movies are cut by a [`ClipTrimmer`] the application
//! provides — workstream 08's `bae_media` trimmers, which need the platform's
//! media frameworks this crate must not depend on.
//!
//! The application installs its trimmer once ([`install_clip_trimmer`]); the
//! packing commands use it, and a [`PackSource`](crate::PackSource) can name
//! another one ([`PackSource::with_trimmer`](crate::PackSource::with_trimmer)).

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use bae_model::Time;

use crate::pack::TrimOptions;

/// One movie to cut.
#[derive(Clone, Copy, Debug)]
pub struct ClipTrimRequest<'a> {
    /// The untrimmed file (never modified).
    pub source: &'a Path,
    /// Where to write the clip. The trimmer may change the extension when the
    /// codec it writes needs another container ([`TrimmedClip::output`]).
    pub output: &'a Path,
    /// Footage item time needed, `[start, end)`, handles included.
    pub start: Time,
    pub end: Time,
    /// Passthrough or re-encode, re-encode codec.
    pub options: &'a TrimOptions,
}

/// A written clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrimmedClip {
    /// The file written (the request's output, possibly with another extension).
    pub output: PathBuf,
    /// Footage item time of the clip's first frame: the asset's `trim_start`.
    pub start: Time,
    /// Footage item time where the clip ends.
    pub end: Time,
    /// Compressed samples were copied (whole GOPs) rather than re-encoded.
    pub passthrough: bool,
}

/// Cuts time ranges out of movie files.
pub trait ClipTrimmer: Send + Sync + std::fmt::Debug {
    /// Write the clip. `Ok(None)` when this file is not a movie the trimmer can
    /// cut (stills, audio-only files, unknown formats): it is packed whole.
    fn trim(&self, request: &ClipTrimRequest<'_>) -> Result<Option<TrimmedClip>, String>;
}

static INSTALLED: RwLock<Option<Arc<dyn ClipTrimmer>>> = RwLock::new(None);

/// Make `trimmer` the one packing uses when the source names none.
pub fn install_clip_trimmer(trimmer: Arc<dyn ClipTrimmer>) {
    *INSTALLED.write().unwrap_or_else(|e| e.into_inner()) = Some(trimmer);
}

/// The installed trimmer, if any.
pub fn installed_clip_trimmer() -> Option<Arc<dyn ClipTrimmer>> {
    INSTALLED.read().unwrap_or_else(|e| e.into_inner()).clone()
}
