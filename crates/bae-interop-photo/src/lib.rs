//! `.psd` and `.psb` files as photo documents (`docs/spec/photo-model.md` §9): opened, worked on,
//! and written back.
//!
//! What both sides have is a [`Doc`]. [`file::read`] makes one of a file, [`stage::put`] a
//! document of the project out of it, [`stage::see`] the other way, and [`file::write`] a file. A
//! file that nobody changed is written as it was, to the last byte; of a layer that nobody changed
//! all is copied, also what BAE does not know.

pub mod command;
pub mod file;
pub mod original;
#[cfg(feature = "render")]
pub mod render;
pub mod stage;

pub use command::PhotoFilesModule;
pub use rust_motion_psd as format;

use std::collections::BTreeMap;

use bae_model::BlockName;
use bae_photo::query::{ColorMode, LayerKind};

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub size: [u32; 2],
    pub mode: ColorMode,
    /// Bits a channel.
    pub depth: u8,
    /// Pixels an inch.
    pub resolution: f64,
    /// The topmost first.
    pub layers: Vec<Layer>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// Its number in the file. New ones have none.
    pub id: Option<u32>,
    pub kind: LayerKind,
    pub name: String,
    pub looks: Looks,
    /// Of layers that are no pixels, what the program that wrote the file saw of them.
    pub pixels: Option<Pixels>,
    pub mask: Option<Mask>,
    /// Of an artboard: left, top, right, bottom.
    pub board: Option<[i32; 4]>,
    /// The topmost first.
    pub layers: Vec<Layer>,
}

/// What a layer has beside its pixels, counted as files do.
#[derive(Clone, Debug, PartialEq)]
pub struct Looks {
    pub visible: bool,
    pub background: bool,
    pub clipped: bool,
    /// 0–255.
    pub opacity: u8,
    pub fill: u8,
    /// As `bae_model::schema::photo::PHOTO_BLEND` has them.
    pub blend: String,
    /// Color in the panel, 0–7.
    pub label: u16,
    /// Bits: transparency, pixels, position, artboard; the highest: all.
    pub locks: u32,
    /// None, shallow, deep.
    pub knockout: u8,
    pub interior: bool,
    pub clipped_as_group: bool,
    pub shapes: bool,
    pub mask_hides: bool,
    pub vector_mask_hides: bool,
    /// The channels it leaves as they are, by their numbers.
    pub keeps: Vec<u32>,
    /// Blend If: of gray and of every channel eight values, if they are not all of it.
    pub blend_if: Option<Vec<u8>>,
    /// Those with the same number are linked; 0: none.
    pub link: u16,
}

impl Default for Looks {
    fn default() -> Self {
        Looks {
            visible: true,
            background: false,
            clipped: false,
            opacity: 255,
            fill: 255,
            blend: "normal".to_owned(),
            label: 0,
            locks: 0,
            knockout: 0,
            interior: false,
            clipped_as_group: true,
            shapes: true,
            mask_hides: false,
            vector_mask_hides: false,
            keeps: Vec::new(),
            blend_if: None,
            link: 0,
        }
    }
}

/// Pixels as the store has them, in tiles of 256 × 256.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pixels {
    /// Where the first tile begins on the canvas.
    pub at: [i32; 2],
    pub tiles: BTreeMap<[i32; 2], BlockName>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    pub pixels: Pixels,
    /// It shows what is where it has no pixels.
    pub outside: bool,
    pub enabled: bool,
    pub linked: bool,
    /// 0–255.
    pub density: u8,
    pub feather: f64,
}

/// Something of a document that is not as it was in the file, or will not be in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// The layer; nothing: the document.
    pub layer: Option<String>,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// It is seen as the file had it, can be moved, and is written back; what is in it cannot be
    /// changed yet. (The block's key.)
    AsItWas(String),
    /// It is written back and not seen.
    Hidden(String),
    /// A change that a file cannot be given yet: it is written as it was.
    NotWritten(&'static str),
}
