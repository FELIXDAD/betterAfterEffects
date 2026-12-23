//! Artwork copied in Illustrator (its clipboard PDF) as layers for the comp it is
//! pasted into: what `layer.paste` takes, so pasting it is one undo step like pasting
//! layers copied in BAE.
//!
//! Each selected object becomes a layer of its own, with its anchor point in its middle,
//! and the whole keeps its arrangement around the middle of the comp (1 pt = 1 px).
//! Illustrator puts no artboard into the PDF: where it was on it is not known.

use std::collections::HashMap;

use bae_model::{AttrSpec, PrimPath, PrimSpec, PrimTree, Stage};

use crate::doc::{AiDocument, AiItem, SourceFormat};
use crate::error::Error;
use crate::import::{ImportOptions, Planner, Write};

/// With more objects than this an Illustrator layer becomes one shape layer: a comp of
/// thousands of layers helps nobody.
const OWN_LAYERS: usize = 100;

/// What is pasted.
#[derive(Clone, Debug, Default)]
pub struct Artwork {
    /// Topmost first.
    pub layers: Vec<PrimTree>,
    /// What could not be read as it is.
    pub warnings: Vec<String>,
}

/// Reads the PDF Illustrator (or another vector program) copied. `text`: the plain text
/// copied with it, for what the PDF has no characters of (glyphs of a fallback font).
pub fn read_clipboard(pdf: &[u8], text: Option<&str>) -> Result<AiDocument, Error> {
    let mut doc = crate::pdf::read_pdf("", pdf)?;
    doc.source = SourceFormat::Clipboard;
    if let Some(text) = text {
        restore_text(&mut doc, text);
    }
    Ok(doc)
}

/// The layers `doc` is in a comp of `size`.
pub fn artwork_layers(doc: &AiDocument, size: [f64; 2]) -> Result<Artwork, Error> {
    let board = doc.artboards.first().ok_or(Error::NoArtboards)?;
    let options = ImportOptions {
        skip_hidden: true,
        ..ImportOptions::default()
    };
    let stage = Stage::default();
    let mut plan = Planner::new(&stage, &options);
    let objects: usize = board.layers.iter().map(|l| l.items.len()).sum();
    plan.own_layers = objects <= OWN_LAYERS;
    plan.recentre = true;
    let folder = PrimPath::new("/artwork").expect("valid path");
    plan.shift = [0, 1].map(|i| ((size[i] - board.size[i]) / 2.0).round());
    for layer in board.layers.iter().filter(|l| l.visible) {
        plan.ai_layer(&folder, layer, [0.0; 2])?;
    }
    let warnings = [&doc.warnings[..], &plan.report.warnings].concat();
    Ok(Artwork {
        layers: trees(plan.writes),
        warnings,
    })
}

/// The prims `writes` make, each with all that is made in it.
fn trees(writes: Vec<Write>) -> Vec<PrimTree> {
    let mut at = HashMap::new();
    let mut prims: Vec<(PrimTree, Option<usize>)> = Vec::new();
    for w in writes {
        match w {
            Write::Create(path, ty) => {
                let parent = path.parent().and_then(|p| at.get(&p).copied());
                at.insert(path.clone(), prims.len());
                let tree = PrimTree {
                    name: path.name().to_owned(),
                    spec: PrimSpec::def(ty),
                    children: Vec::new(),
                };
                prims.push((tree, parent));
            }
            Write::Set(path, attr, value) => {
                if let Some(&i) = at.get(&path) {
                    let attrs = &mut prims[i].0.spec.attrs;
                    attrs.insert(attr.to_owned(), AttrSpec::with_value(value));
                }
            }
        }
    }
    // Each is made after its parent, and in order.
    let mut roots = Vec::new();
    while let Some((mut tree, parent)) = prims.pop() {
        tree.children.reverse();
        match parent {
            Some(p) => prims[p].0.children.push(tree),
            None => roots.push(tree),
        }
    }
    roots.reverse();
    roots
}

/// Puts the characters of `plain` where the PDF's text has none. `plain` is every text
/// object's text one after the other, the lowest first, as Illustrator copies it; lines
/// that wrapped in a box have no break in it. Nothing changes unless all of it agrees.
fn restore_text(doc: &mut AiDocument, plain: &str) {
    let mut texts = Vec::new();
    for board in &mut doc.artboards {
        for layer in &mut board.layers {
            collect(&mut layer.items, &mut texts);
        }
    }
    if !texts.iter().any(|t| t.contains('\u{FFFD}')) {
        return;
    }
    let plain: Vec<char> = plain
        .replace("\r\n", "\r")
        .replace('\n', "\r")
        .chars()
        .collect();
    let mut rest = plain.as_slice();
    let mut read = Vec::with_capacity(texts.len());
    for text in texts.iter().rev() {
        let mut new = String::with_capacity(text.len());
        for c in text.chars() {
            let next = rest.first().copied();
            match c {
                // A break, or the space the line wrapped at.
                '\r' => {
                    new.push('\r');
                    if matches!(next, Some('\r' | ' ')) {
                        rest = &rest[1..];
                    }
                    continue;
                }
                '\u{FFFD}' if next.is_some_and(|n| n != '\r') => new.extend(next),
                c if next == Some(c) => new.push(c),
                ' ' => {
                    new.push(' ');
                    continue;
                }
                _ => return,
            }
            rest = &rest[1..];
        }
        // What wrapped off a line's end is no character of the PDF.
        while rest.first() == Some(&' ') {
            rest = &rest[1..];
        }
        if rest.first() == Some(&'\r') {
            rest = &rest[1..];
        }
        read.push(new);
    }
    if !rest.is_empty() {
        return;
    }
    for (text, new) in texts.into_iter().rev().zip(read) {
        *text = new;
    }
    doc.warnings
        .retain(|w| !w.starts_with("some text could not be decoded"));
}

/// The texts of `items`, topmost first.
fn collect<'d>(items: &'d mut [AiItem], out: &mut Vec<&'d mut String>) {
    for item in items {
        match item {
            AiItem::Text(t) => out.push(&mut t.text),
            AiItem::Group(g) => collect(&mut g.items, out),
            AiItem::Path(_) => {}
        }
    }
}
