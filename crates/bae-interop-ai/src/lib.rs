//! Adobe Illustrator interchange (workstream 16).
//!
//! ```text
//! .ai (PDF compatible) / .pdf ──┐
//! bridges/ai export JSON ───────┼─► AiDocument ──plan_import──► CommandBatch ──execute──► Stage
//! clipboard (PDF / SVG) ────────┘   (doc.rs)     (import.rs)     (batch.rs)    (one undo step)
//! ```
//!
//! - [`AiDocument`]: what every reader produces — artboards, layers, groups,
//!   (compound) paths with bae-vector paints, point text — in artboard space.
//! - [`plan_import`]: the AE-style conversion ("Import as Composition" +
//!   "Create Shapes from Vector Layer"): a comp per artboard, a shape layer per
//!   Illustrator layer. Read only; returns an [`ImportPlan`] whose
//!   [`CommandBatch`] uses only `prim.create` / `attr.set` and runs as one
//!   undo step.
//! - [`import_ai`]: read a file and plan its import.
//! - [`ImportAi`] (`ai.import`): the same as a command, for menus and agents.
//!
//! Readers: `.ai` (PDF compatible) and PDF files are read by the built-in PDF
//! reader (`pdf/`, no external PDF library). The bridge JSON written by
//! `bridges/ai/bae-ai-export.jsx` in Illustrator (layer, group and artboard
//! names, locks, symbols: what the PDF does not carry) is read by
//! [`read_bridge`] (`bridge.rs`). What Illustrator copied is read by
//! [`read_clipboard`] and pasted as layers ([`artwork_layers`]). Exports (PDF, SVG,
//! the Illustrator rebuild script) come later.
//!
//! No GPU, window or platform dependencies.

mod artwork;
mod batch;
mod bridge;
mod clip;
mod color_mode;
mod command;
mod comp;
mod doc;
mod doc_art;
#[cfg(feature = "render")]
pub mod drawn;
mod error;
pub mod export;
mod flat;
pub mod follow;
pub mod footage;
mod import;
mod inks;
mod letters;
mod native;
mod paste;
mod pdf;
pub mod place;
#[cfg(feature = "render")]
pub mod render;
#[cfg(feature = "render")]
mod soft;
mod svg;
#[cfg(feature = "render")]
pub mod trace;
mod unlike;

use std::path::Path;

pub use artwork::{PlaceArtwork, PlaceArtworkParams, PlacedArtworkOutput, copied_drawing, copy_of};
pub use batch::{BatchStep, CommandBatch};
pub use bridge::{BRIDGE_FORMAT, BridgeOptions, read_bridge, read_bridge_with};
pub use color_mode::{SetColorMode, SetColorModeParams};
pub use command::{
    ImportAi, ImportAiParams, KeepData, OpenDrawing, OpenDrawingParams, OpenedOutput, forget_ahead,
    read_ahead, register_commands,
};
pub use comp::{
    Became, Draw, Exported, Note, Picture, Shot, copied_artwork, copied_contents, frame_artwork,
};
pub use doc::{
    AiDocument, AiEffect, AiGroup, AiImage, AiItem, AiLayer, AiLight, AiMask, AiPath, AiText,
    AiTextPath, AiTile, Artboard, SourceFormat,
};
pub use doc_art::drawing_of;
pub use error::Error;
pub use import::{
    ARTBOARDS_FOLDER, ATTR_ARTBOARD, COMPS_FOLDER, ImportOptions, ImportPlan, ImportReport,
    TextMode, ae_gradient_colors, blend_token, plan_import, write_vector_contents,
};
pub use native::drawing::{Kept, KeptKind, OpenedDrawing, OpenedPattern, OpenedSymbol};
pub use native::palette::Swatches;
pub use native::save::{Lost, LostKind, SavedDrawing, count_lost};
pub use native::{Board, write_native};
pub use pdf::draw::{Lack, Page};
use pdf::write_pdf_with;
pub use pdf::{write_pdf, write_plain_pdf};

pub use paste::{
    Artwork, Copied, Fit, LAYERS_OF_ARTWORK, NestedComp, Pictures, Piece, Placing, Where,
    artwork_layers, read_clipboard, read_native,
};
pub use svg::{outlined_in_svg, write_svg};
pub use unlike::{Difference, Unlike};

/// What a file looks like, from its first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// PDF, including Illustrator files saved with PDF compatibility.
    Pdf,
    /// An Illustrator file saved without PDF compatibility (PostScript-based,
    /// Illustrator 8 and older, or "Create PDF Compatible File" off).
    LegacyAi,
    /// JSON from the Illustrator bridge script.
    Bridge,
    Svg,
    Unknown,
}

/// Format detection from the first bytes of a file.
pub fn sniff(bytes: &[u8]) -> FileKind {
    let head = &bytes[..bytes.len().min(1024)];
    let find = |needle: &[u8]| head.windows(needle.len()).any(|w| w == needle);
    if find(b"%PDF-") {
        return FileKind::Pdf;
    }
    if head.starts_with(b"%!PS-Adobe") {
        return FileKind::LegacyAi;
    }
    let text = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    let trimmed = text.trim_ascii_start();
    if trimmed.starts_with(b"{") && find(b"bae-ai") {
        return FileKind::Bridge;
    }
    // (Comments and entities can be long before the first element of an XML.)
    let first = &bytes[..bytes.len().min(64 * 1024)];
    if trimmed.starts_with(b"<") && first.windows(4).any(|w| w == b"<svg") {
        return FileKind::Svg;
    }
    FileKind::Unknown
}

/// Reads an Illustrator, PDF or bridge file.
pub fn read_document(path: &Path) -> Result<AiDocument, Error> {
    let bytes = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    read_bytes(&name, &bytes)
}

/// Reads an .ai file by Illustrator's own data in it: the same objects, in the same way, as if
/// all of them were copied there. `Err`: why not.
pub fn read_own_data(path: &Path) -> Result<Copied, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let data = pdf::own_data(&bytes).ok_or("it has no data of Illustrator's")?;
    read_native(&data)
}

/// How inks (cyan, magenta, yellow, black; 0 to 1) look on a screen where no profile says it.
pub fn ink_to_rgb(ink: [f64; 4]) -> [f64; 3] {
    inks::with_black(ink, inks::printed)
}

/// Inks that look like `rgb`, as near as inks can.
pub fn rgb_to_ink(rgb: [f64; 3]) -> [f64; 4] {
    inks::like(rgb)
}

/// [`open_drawing`] of a file, and Illustrator's own data in it: what [`save_drawing`] needs later;
/// nothing, where there are none (a PDF of another program, an SVG).
pub fn open_drawing_file(path: &Path) -> Result<(OpenedDrawing, Vec<u8>), Error> {
    let bytes = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    // (Without the rest of the file, which can be larger than that.)
    let own = match sniff(&bytes) {
        FileKind::Pdf => pdf::own_data(&bytes),
        FileKind::LegacyAi => return Ok((open_drawing(&bytes)?, bytes)),
        _ => None,
    };
    match own {
        Some(own) => Ok((open_drawing(&bytes)?, own)),
        None => Ok((as_seen(path, &bytes)?, Vec::new())),
    }
}

/// A file without Illustrator's data, by what other programs see of it.
fn as_seen(path: &Path, bytes: &[u8]) -> Result<OpenedDrawing, Error> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let doc = match sniff(bytes) {
        FileKind::Svg => svg::read(&name, bytes, path.parent())?,
        _ => read_bytes(&name, bytes)?,
    };
    if doc.artboards.is_empty() {
        return Err(Error::Unsupported("there is no page in it".into()));
    }
    Ok(drawing_of(&doc))
}

/// Reads an .ai file to be a drawing of BAI, by Illustrator's own data in it.
pub fn open_drawing(bytes: &[u8]) -> Result<OpenedDrawing, Error> {
    native::drawing::open(unpacked(bytes)?).map_err(|why| Error::Unsupported(why.into()))
}

/// Illustrator's own data of the .ai file `bytes`, as text.
fn unpacked(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let data = match sniff(bytes) {
        FileKind::Pdf => pdf::unpacked(bytes),
        FileKind::LegacyAi => native::unpack(bytes),
        _ => None,
    };
    data.ok_or_else(|| Error::Unsupported("files without Illustrator's data".into()))
}

/// Illustrator's own data of the .ai file `bytes`, packed as they are there: what of it is to be
/// kept for [`save_drawing`], which takes it as well.
pub fn own_data(bytes: &[u8]) -> Option<Vec<u8>> {
    match sniff(bytes) {
        FileKind::Pdf => pdf::own_data(bytes),
        FileKind::LegacyAi => Some(bytes.to_vec()),
        _ => None,
    }
}

/// A drawing that was opened from the .ai file `bytes` as Illustrator's own data again: what
/// nobody changed is as it was there. What cannot be written yet is told. `None`: it is from no
/// file, or that is gone.
pub fn save_drawing(
    stage: &bae_model::Stage,
    drawing: &bae_model::PrimPath,
    sources: &dyn bae_draw::scene::Sources,
    bytes: Option<&[u8]>,
) -> Result<SavedDrawing, Error> {
    let expanded = native::save::without_made(stage, drawing);
    let (copy, made) = expanded.unzip();
    let stage = copy.as_ref().unwrap_or(stage);
    let blank = || native::setup::blank(stage, drawing);
    let mut data = match bytes {
        Some(bytes) => unpacked(bytes)?,
        None => blank(),
    };
    // (A file has colors of one kind only: with those of the other it is another file.)
    let cmyk = bae_draw::query::drawing_info(stage, drawing).is_some_and(|info| info.cmyk);
    if native::setup::is_cmyk(&data) != cmyk {
        data = blank();
    }
    let saved = native::save::save(stage, drawing, sources, data);
    let mut saved = saved.map_err(|why| Error::Unsupported(why.into()))?;
    saved.lost.extend(made.into_iter().flatten());
    Ok(saved)
}

/// [`save_drawing`] as a whole .ai file: beside Illustrator's own data every artboard as other
/// programs show it. `sources`: letters and pictures for these.
pub fn save_drawing_file(
    stage: &bae_model::Stage,
    drawing: &bae_model::PrimPath,
    sources: &dyn bae_draw::scene::Sources,
    bytes: Option<&[u8]>,
) -> Result<SavedDrawing, Error> {
    let mut saved = save_drawing(stage, drawing, sources, bytes)?;
    let own = std::mem::take(&mut saved.data);
    saved.data = write_pdf_with(own, || {
        let boards = bae_draw::query::artboards(stage, drawing);
        export::document(stage, drawing, sources, &export::Pages::Artboards(boards))
    });
    Ok(saved)
}

/// Draws an Illustrator or PDF file as it looks: its first page (artboard), by the
/// PDF in it.
pub fn draw_page(path: &Path) -> Result<Page, Error> {
    let bytes = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    match sniff(&bytes) {
        FileKind::Pdf => pdf::draw::first_page(&bytes),
        _ => read_bytes("", &bytes).map(|_| Page::default()),
    }
}

/// Reads a document from memory; `name` becomes the document name.
pub fn read_bytes(name: &str, bytes: &[u8]) -> Result<AiDocument, Error> {
    match sniff(bytes) {
        FileKind::Pdf => pdf::read_pdf(name, bytes),
        FileKind::Bridge => read_bridge(name, bytes),
        FileKind::Svg => svg::read(name, bytes, None),
        FileKind::LegacyAi => Err(Error::Unsupported(
            "Illustrator files saved without PDF compatibility (re-save with \"Create PDF Compatible File\")"
                .into(),
        )),
        FileKind::Unknown => Err(Error::UnknownFormat(name.to_owned())),
    }
}
