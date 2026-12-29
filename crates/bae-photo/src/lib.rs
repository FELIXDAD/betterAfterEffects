//! Photo documents: Photoshop-style documents of a project. `docs/spec/photo-model.md` says how
//! they are kept, `bae_model::schema::photo` which attributes there are. No UI and no GPU.
//!
//! ```text
//! /photos/<photo>              Photo
//!   layers/<layer>             PhotoLayer, topmost first; more of them in groups and artboards
//!     mask                     PhotoMask
//!     vector_mask              PhotoPath
//!     adjust                   Effect, of an adjustment layer
//!     filters/<filter>         Effect, of a smart object
//!   channels/<channel>         PhotoChannel
//!   paths/<path>               PhotoPath
//! ```
//!
//! Users see "document"; in code that word is the open project.

pub mod blend;
pub mod brush;
pub mod commands;
pub mod compose;
pub mod paint;
pub mod query;
pub mod select;
mod soft;
pub mod stack;
pub mod tiles;

pub use commands::{PhotoModule, register_commands};

/// Where new photo documents go. (They can be in any folder.)
pub const PHOTOS: &str = "/photos";
/// The folders in a photo document.
pub const LAYERS: &str = "layers";
pub const CHANNELS: &str = "channels";
pub const PATHS: &str = "paths";
pub const COMPS: &str = "comps";
pub const GUIDES: &str = "guides";
pub const SLICES: &str = "slices";
pub const NOTES: &str = "notes";
/// What is in a layer beside its own layers.
pub const MASK: &str = "mask";
pub const VECTOR_MASK: &str = "vector_mask";
pub const ADJUST: &str = "adjust";
pub const FILTERS: &str = "filters";
/// As in a layer of a comp.
pub const STYLES: &str = "layer_styles";
