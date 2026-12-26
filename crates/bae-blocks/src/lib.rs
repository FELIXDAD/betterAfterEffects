//! Blocks: the pixels of photo documents and other data too large for a project's documents
//! (`docs/spec/blocks.md`). A document only says which block is where
//! ([`bae_model::Tiles`]); the blocks are here, by their names.
//!
//! A block is where it was needed: in memory; on this computer, in the cache folder, as soon as
//! it is made; in the project's file, in `assets/blocks/`, once it is saved; and with others who
//! have the project open, in its team folder.
//!
//! Nothing is made for a project without blocks: no folder, no thread.

mod pack;
mod record;
mod shelf;
mod store;

pub use record::Record;
pub use store::{Blocks, FOLDER, ForSave, NotThere, needed, places_of};
