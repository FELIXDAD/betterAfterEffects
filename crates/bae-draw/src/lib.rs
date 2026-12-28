//! Drawings: Illustrator-style documents of a project, with artboards and artwork.
//! `docs/spec/draw-model.md` says how they are kept, `bae_model::schema::draw` which attributes
//! there are. No UI and no GPU.
//!
//! ```text
//! /drawings/<drawing>          Drawing
//!   artboards/<artboard>       Artboard
//!   layers/<layer>             ArtLayer, topmost first
//!     <object>                 ArtPath, ArtGroup, ArtText …
//! ```
//!
//! Users see "document"; in code that word is the open project.

pub mod arrow;
pub mod blend;
pub mod brush;
pub mod commands;
pub mod corners;
pub mod curve;
pub mod effects;
pub mod envelope;
pub mod find;
pub mod fit;
pub mod letters;
pub mod liquify;
pub mod live_paint;
pub mod look;
pub mod made;
pub mod pick;
pub mod place;
pub mod pull;
pub mod query;
pub mod repeat;
pub mod scene;
pub mod shape;
pub mod stretch;
pub mod swatches;
pub mod tiling;
pub mod tones;
pub mod trace;
pub mod units;
pub mod widths;

pub use commands::{
    ColorMode, DrawModule, DrawingOutput, NewArt, NewArtboard, NewEffect, NewKind, NewMask, build,
    register_commands,
};

/// Where new drawings go. (They can be in any folder.)
pub const DRAWINGS: &str = "/drawings";
/// The folders in a drawing.
pub const ARTBOARDS: &str = bae_model::document::BOARDS;
pub const LAYERS: &str = "layers";
pub const SYMBOLS: &str = "symbols";
/// Arrowheads: symbols that no panel shows. Strokes have them by their names.
pub const ARROWS: &str = "arrows";
pub const SWATCHES: &str = "swatches";
pub const PATTERNS: &str = "patterns";
pub const BRUSHES: &str = "brushes";
pub const STYLES: &str = "styles";
pub const TEXT_STYLES: &str = "text_styles";
/// The opacity mask in what it masks.
pub const MASK: &str = "mask";
