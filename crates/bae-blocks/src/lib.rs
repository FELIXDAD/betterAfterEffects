//! Blocks: the pixels of photo documents and other data too large for a project's documents
//! (`docs/spec/blocks.md`). A document only says which block is where
//! ([`bae_model::Tiles`]); the blocks are here, by their names.
//!
//! A block is where it was needed: in memory; on this computer, in the cache folder, as soon as
//! it is made; in the project's file, in `assets/blocks/`, once it is saved; and with others who
//! have the project open, in its team folder.
//!
//! Nothing is made for a project without blocks: no folder, no thread.

mod memory;
mod originals;
mod pack;
mod record;
mod scratch;
mod shelf;
mod store;

pub use originals::{NoOriginal, Originals, OriginalsToSave, originals_from_team, originals_in};
pub use record::Record;
pub use store::{
    Blocks, FOLDER, ForSave, NotThere, OpenBlocks, from_team, in_event, in_history, needed,
    places_of, team_files,
};

/// Where the files are that documents were opened from (`.psd`, `.ai`), whole, in a project's file.
pub const ORIGINALS: &str = "assets/originals/";

/// Whether the entry `name` of a project's file belongs to its documents: no footage, which can be
/// beside the project as well.
pub fn is_of_documents(name: &str) -> bool {
    name.starts_with(FOLDER) || name.starts_with(ORIGINALS)
}
