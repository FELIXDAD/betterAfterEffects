//! Renderer errors.

use std::fmt;
use std::path::PathBuf;

use bae_model::PrimPath;

/// What [`RenderError::TooManyShapes`] says, also of a layer that an export went on without
/// ([`crate::FailedEffect`]).
pub const TOO_MANY_SHAPES: &str = "too many shapes to be drawn at a time";

/// Errors from evaluation, graph building, GPU execution and output.
///
/// `Debug` prints the message (see the impl below), not a field dump.
#[derive(thiserror::Error)]
pub enum RenderError {
    /// The prim is not a comp or does not exist.
    #[error("{0} is not a composition")]
    NotAComp(PrimPath),
    /// A comp has an invalid size.
    #[error("{path} has an invalid size {width}×{height}")]
    InvalidSize {
        /// The comp.
        path: PrimPath,
        /// Width.
        width: u32,
        /// Height.
        height: u32,
    },
    /// Nested comps reference each other in a cycle (or nest too deep).
    #[error("composition cycle or nesting deeper than {max} at {path}")]
    Cycle {
        /// Where the cycle was detected.
        path: PrimPath,
        /// Maximum nesting depth.
        max: usize,
    },
    /// No source provider is registered for custom content.
    #[error("no layer source provider `{0}`")]
    MissingProvider(String),
    /// Footage could not be opened or decoded.
    #[error("footage {path}: {message}")]
    Footage {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },
    /// A frame of an export needs footage that is there but cannot be read
    /// ([`crate::export::ExportSettings::stop_at_unreadable`]).
    #[error("footage “{file}” could not be read on frame {frame}: {message}")]
    UnreadableFootage {
        /// The file.
        file: String,
        /// The frame number, or its position in the export.
        frame: i64,
        /// What went wrong (the decoder's reason).
        message: String,
    },
    /// The texture would exceed the device limits.
    #[error("image of {width}×{height} exceeds the GPU texture limit {limit}")]
    TooLarge {
        /// Width.
        width: u32,
        /// Height.
        height: u32,
        /// `max_texture_dimension_2d`.
        limit: u32,
    },
    /// The texture would take more of the GPU's memory than one may.
    #[error("image of {width}×{height} would take {} MB of graphics memory", bytes >> 20)]
    TooMuch {
        /// Width.
        width: u32,
        /// Height.
        height: u32,
        /// What it would take.
        bytes: u64,
    },
    /// A layer has more shapes than can be drawn at a time: nothing of it is drawn.
    #[error("{TOO_MANY_SHAPES}")]
    TooManyShapes,
    /// The graphics card has no memory left for the frame, however little of it is drawn
    /// at a time. Nothing of it was kept.
    #[error("the graphics card has too little free memory for this frame{0}")]
    NoMemory(String),
    /// [`Self::NoMemory`] of a frame of an export, which stops there.
    #[error(
        "frame {frame}: the graphics card has too little free memory{who}. Close other programs \
         that use it, lower the resolution, or turn off Multi-Frame Rendering \
         (Preferences > Memory & CPU)"
    )]
    NoMemoryAt {
        /// The frame.
        frame: i64,
        /// Who has it, or empty.
        who: String,
    },
    /// A GPU-layer error (device lost, readback …).
    #[error(transparent)]
    Gpu(#[from] bae_gpu::GpuError),
    /// Model access failed.
    #[error(transparent)]
    Model(#[from] bae_model::ModelError),
    /// Writing output failed.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// Writing an output file (or creating its folder) failed. Keeps the I/O
    /// error so callers can tell a full disk or a missing permission from other
    /// failures (the Render Queue says so in the UI language).
    #[error("cannot write {}: {source}", path.display())]
    Write {
        /// The file or folder.
        path: PathBuf,
        /// What the system reported.
        source: std::io::Error,
    },
    /// The output is a file the composition reads: writing it would destroy
    /// the footage (AE refuses it too).
    #[error("{} cannot be overwritten because the composition uses it", path.display())]
    OutputIsSource {
        /// The output file.
        path: PathBuf,
    },
    /// The system's encoder does not answer any more. What it wrote stays.
    #[error("the system's encoder stopped answering; what was written is in {}", path.display())]
    Unanswered {
        /// The file, without its end.
        path: PathBuf,
    },
    /// The system's encoder failed on frames of a size it may not take.
    #[error(
        "{codec} could not be encoded at {}×{}; choose another codec or a smaller size",
        size[0],
        size[1]
    )]
    EncodeSize {
        /// The codec's name.
        codec: &'static str,
        /// Frame width and height.
        size: [u32; 2],
    },
    /// The graphics driver made no pipeline of an effect's shader: the layer is
    /// drawn without the effect ([`crate::effect::effect_failed`]).
    #[error("{0}")]
    Pipeline(String),
    /// Something else (effect or source specific).
    #[error("{0}")]
    Other(String),
    /// Something the app's warm-up is still preparing (a renderer, fonts, a
    /// pipeline). The frame is drawn without it, marked incomplete, and drawn
    /// again when it is ready.
    #[error("{0} is still warming up")]
    WarmingUp(String),
    /// An effect did a part of its work and goes on from there when the frame
    /// is rendered again. A preview draws the frame incomplete until then; on
    /// other threads the renderer goes on at once.
    #[error("{0}")]
    Unfinished(String),
    /// An export was cancelled.
    #[error("export canceled")]
    Canceled,
}

impl RenderError {
    /// Whether the frame is to be drawn again for this:
    /// [`RenderError::WarmingUp`] or [`RenderError::Unfinished`].
    pub fn is_warming_up(&self) -> bool {
        matches!(self, RenderError::WarmingUp(_) | RenderError::Unfinished(_))
    }
}

impl fmt::Debug for RenderError {
    // The message, not the derived field dump: a derived impl inlines the Debug
    // formatting of every nested wgpu / naga error type into this crate (about
    // 50 KB of release code, a second copy of what bae-gpu already has).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RenderError({self})")
    }
}
