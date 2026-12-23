//! The media library the window's panels and dialogs read footage through.
//!
//! The window puts no library among its resources. The renderers on its GPU
//! share one ([`bae_render::footage::shared_media_library`]): it keeps the
//! decoders and frames they opened and remembers which files failed to open.
//! The app's own library is used when it has one (tests, the command line).

use std::sync::Arc;

use bae_app::Resources;
use bae_media::MediaLibrary;

/// Frames a library of its own keeps: it reads one frame at a time.
const OWN_CACHE_BYTES: u64 = 16 << 20;

/// The app's library, else the one the renderers on the app's GPU share
/// (`None` while no renderer is open).
pub(crate) fn shared(resources: &Resources) -> Option<Arc<MediaLibrary>> {
    resources.get::<Arc<MediaLibrary>>().cloned().or_else(|| {
        resources
            .get::<Arc<bae_gpu::GpuContext>>()
            .and_then(bae_render::footage::shared_media_library)
    })
}

/// A library to read a file with now (the alpha guesses): [`shared`], else
/// (no renderer is open yet, no GPU) one of its own. Without one the guesses
/// gave up: Interpret Unlabeled Alpha As: Guess made every file straight and
/// the dialogs' Guess button did nothing.
pub(crate) fn for_reading(resources: &Resources) -> Arc<MediaLibrary> {
    shared(resources).unwrap_or_else(own)
}

/// One of its own, for a few reads.
pub(crate) fn own() -> Arc<MediaLibrary> {
    Arc::new(MediaLibrary::new(
        bae_media::MediaFormats::builtin(),
        Arc::new(bae_media::FrameCache::new(OWN_CACHE_BYTES)),
    ))
}
