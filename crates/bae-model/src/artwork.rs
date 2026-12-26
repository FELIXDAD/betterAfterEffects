//! What layers made of another program's artwork note about it, to follow the file it is
//! from (bae-interop-ai has what is in it).

/// What all of these begin with.
pub const PREFIX: &str = "artwork:";
/// On a layer: the prim that says which file it follows (of [`LINK_TYPE`], in [`LINKS`]).
pub const LINK: &str = "artwork:link";
/// On every prim made of artwork: fingerprints of what it was made with.
pub const FROM: &str = "artwork:from";
/// On a layer: which object of the file it is.
pub const OBJECT: &str = "artwork:object";
/// On the prim a layer follows, beside where the file is ([`crate::AssetFile`]): how the
/// artwork was put into its comp.
pub const HOW: &str = "artwork:how";
/// On that prim, once it is known what of the file is in the comp.
pub const BEGUN: &str = "artwork:begun";
pub const LINK_TYPE: &str = "ArtworkLink";
pub const LINKS: &str = "/artwork_links";
pub const LINKS_TYPE: &str = "ArtworkLinks";
