//! Editing timelines and BAE: a Premiere project (`.prproj`), a Final Cut Pro
//! XML or an OpenTimelineIO file is read into one representation of an edit
//! ([`timeline`]), and a sequence of it becomes a comp, as After Effects makes
//! one when it imports a Premiere project.
//!
//! ```text
//! .prproj ─┐
//! .xml ────┼─► Timeline ──► comps (an interchange document) ──ae import──► Stage
//! .otio ───┘
//! ```
//!
//! - [`timeline`]: sequences, tracks, clips, transitions, markers, keys.
//! - [`prproj`], [`xmeml`], [`otio`]: the readers, by content ([`read`]).
//! - [`from_sequence`], [`from_comp`]: an edit of BAE's as a timeline, for the writers of the same
//!   three and [`edl`].
//! - [`to_comps`]: the sequences as the comps, footage and folders of an AE
//!   project, in the document `bae-interop-ae` imports. So footage is found
//!   again, effects get BAE's parameters and what did not map is reported the
//!   way it is for an `.aep`.
//! - [`ImportTimeline`] (`timeline.import`): a file into the open project as
//!   one undo step.
//!
//! No GPU, window or platform dependencies.

pub mod ale;
mod command;
mod curve;
mod decibels;
pub mod edl;
pub mod files;
mod from_comp;
mod items;
mod linked;
pub mod otio;
pub mod prproj;
pub mod timeline;
mod to_comp;
mod to_sequence;
pub mod transitions;
pub mod xmeml;

pub use command::{
    ImportTimeline, ImportTimelineParams, Imported, open_into, plan, preview, read_once,
    register_commands,
};
pub use from_comp::{Abilities, Exported, Render, from_comp, from_sequence, sources};
pub use items::AS_PREMIERE;
pub use timeline::Timeline;
pub use to_comp::{Choice, Make, to_comps};
pub use to_sequence::to_sequences;

/// Why a timeline file could not be read.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read {path}: {source}")]
    Io {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    #[error("{0}")]
    Format(String),
    #[error("there is no sequence in it")]
    NoSequence,
}

impl From<Error> for bae_model::CommandError {
    fn from(e: Error) -> Self {
        bae_model::CommandError::Failed(e.to_string())
    }
}

/// Reads a timeline file, whichever it is.
pub fn read(path: &std::path::Path) -> Result<Timeline, Error> {
    let bytes = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let mut t = read_bytes(&bytes)?;
    if t.name.is_empty()
        && let Some(stem) = path.file_stem()
    {
        t.name = stem.to_string_lossy().into_owned();
    }
    Ok(t)
}

pub fn read_bytes(bytes: &[u8]) -> Result<Timeline, Error> {
    let t = if prproj::is_prproj(bytes) {
        prproj::read(bytes)?
    } else if xmeml::is_xmeml(bytes) {
        xmeml::read(bytes)?
    } else if otio::is_otio(bytes) {
        otio::read(bytes)?
    } else {
        return Err(Error::Format(
            "not a Premiere project, a Final Cut Pro XML or an OpenTimelineIO file".into(),
        ));
    };
    if t.sequences.is_empty() {
        return Err(Error::NoSequence);
    }
    Ok(t)
}

/// Whether File ▸ Import should hand `path` here. (`.xml` can be anything:
/// its start is looked at.)
pub fn is_timeline_file(path: &std::path::Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if ext.eq_ignore_ascii_case(PRPROJ) || ext.eq_ignore_ascii_case(OTIO) {
        return true;
    }
    if !ext.eq_ignore_ascii_case(XML) {
        return false;
    }
    let mut head = [0; 1024];
    let read = std::fs::File::open(path).and_then(|mut f| std::io::Read::read(&mut f, &mut head));
    read.is_ok_and(|n| xmeml::is_xmeml(&head[..n]))
}

/// What Final Cut Pro XML says about clips, for [`from_comp`].
pub const XML_CAN: Abilities = Abilities {
    motion: true,
    eases: false,
    volume: true,
    modes: xmeml::MODES,
    transitions: true,
    remap: true,
    hold: true,
};
/// The same of a Premiere project.
pub const PRPROJ_CAN: Abilities = Abilities {
    motion: true,
    eases: true,
    volume: true,
    modes: prproj::MODES,
    transitions: false,
    remap: false,
    hold: false,
};
/// The same of OpenTimelineIO: only where they are and how fast.
pub const OTIO_CAN: Abilities = Abilities {
    motion: false,
    eases: false,
    volume: false,
    modes: &[],
    transitions: true,
    remap: false,
    hold: true,
};

/// The same of an edit decision list.
pub const EDL_CAN: Abilities = Abilities {
    transitions: true,
    hold: true,
    ..OTIO_CAN
};

/// The extensions of what this reads.
pub const PRPROJ: &str = "prproj";
pub const XML: &str = "xml";
pub const OTIO: &str = "otio";
/// Only written.
pub const EDL: &str = "edl";
