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

mod batch;
mod bridge;
mod clip;
mod command;
mod comp;
mod doc;
mod error;
mod flat;
pub mod follow;
pub mod footage;
mod import;
mod inks;
mod letters;
mod native;
mod paste;
mod pdf;
#[cfg(feature = "render")]
pub mod render;
mod svg;
mod unlike;

use std::path::Path;

pub use batch::{BatchStep, CommandBatch};
pub use bridge::{BRIDGE_FORMAT, BridgeOptions, read_bridge, read_bridge_with};
pub use command::{ImportAi, ImportAiParams, register_commands};
pub use comp::{
    Became, Draw, Exported, Note, Picture, Shot, copied_artwork, copied_contents, frame_artwork,
};
pub use doc::{
    AiDocument, AiEffect, AiGroup, AiImage, AiItem, AiLayer, AiLight, AiMask, AiPath, AiText,
    AiTextPath, AiTile, Artboard, SourceFormat,
};
pub use error::Error;
pub use import::{
    ARTBOARDS_FOLDER, ATTR_ARTBOARD, COMPS_FOLDER, ImportOptions, ImportPlan, ImportReport,
    TextMode, ae_gradient_colors, blend_token, plan_import, write_vector_contents,
};
pub use native::{Board, write_native};
pub use pdf::draw::{Lack, Page};
pub use pdf::{write_pdf, write_plain_pdf};

pub use paste::{
    Artwork, Copied, Fit, LAYERS_OF_ARTWORK, NestedComp, Pictures, Piece, Placing, artwork_layers,
    comp_layers, read_clipboard, read_native,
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
///
/// Hidden layers are in it, too.
pub fn read_own_data(path: &Path) -> Result<Copied, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let data = pdf::own_data(&bytes).ok_or("it has no data of Illustrator's")?;
    paste::read_native_with(&data, true)
}

/// Reads a file to make comps of it: what is on each of its artboards. By Illustrator's own data
/// if it has them, else by the PDF.
pub fn read_boards(path: &Path) -> Result<Vec<Copied>, Error> {
    let bytes = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let own = match sniff(&bytes) {
        FileKind::Pdf => pdf::own_data(&bytes),
        _ => None,
    };
    let title = path.file_name().unwrap_or_default().to_string_lossy();
    let native = own.as_ref().map(|data| paste::read_native_with(data, true));
    if let Some(Ok(copied)) = &native {
        let boards = (0..copied.boards.len()).map(|n| copied.on_board(n));
        return Ok(boards.collect());
    }
    let mut document = read_bytes("", &bytes)?;
    if let Some(Err(why)) = native {
        // (With the names and groups: that is of one page.)
        if document.artboards.len() == 1 {
            return Ok(vec![read_clipboard(&bytes, own.as_deref(), None)?]);
        }
        document.warnings.push(format!("read by its PDF: {why}"));
    }
    let one = |page: &Artboard| {
        let [w, h] = page.size;
        Copied {
            boards: vec![Board {
                name: page.name.clone(),
                rect: kurbo::Rect::new(0.0, 0.0, w, h),
                id: String::new(),
            }],
            title: title.clone().into_owned(),
            board: None,
            doc: AiDocument {
                artboards: vec![page.clone()],
                ..document.clone()
            },
        }
    };
    Ok(document.artboards.iter().map(one).collect())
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
        FileKind::LegacyAi => Err(Error::Unsupported(
            "Illustrator files saved without PDF compatibility (re-save with \"Create PDF Compatible File\")"
                .into(),
        )),
        FileKind::Unknown => Err(Error::UnknownFormat(name.to_owned())),
    }
}
