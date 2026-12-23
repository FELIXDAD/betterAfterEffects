//! Artwork copied in Illustrator (its clipboard PDF) as layers for the comp it is
//! pasted into: what `layer.paste` takes, so pasting it is one undo step like pasting
//! layers copied in BAE.
//!
//! Each selected object becomes a layer of its own, with its anchor point in its middle. In
//! a comp of an artboard's shape it is where it was on its artboard, scaled as the comp is
//! (each object by its own artboard); else, and where another program copied, the whole keeps
//! its arrangement around the middle of the comp, 1 pt = 1 px.

use std::collections::HashMap;

use bae_model::{AttrSpec, PrimPath, PrimSpec, PrimTree, Stage};
use bae_vector::BlendMode;

use crate::doc::{AiDocument, AiGroup, AiItem, SourceFormat};
use crate::error::Error;
use crate::import::{ImportOptions, Place, Planner, Write};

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

/// What was copied.
#[derive(Clone, Debug, Default)]
pub struct Copied {
    /// One page around the selection.
    pub doc: AiDocument,
    /// Illustrator's artboards, where the page is among them.
    pub boards: Vec<kurbo::Rect>,
}

impl Copied {
    /// The size of the artboard most of the artwork is on.
    pub fn board_size(&self) -> Option<[f64; 2]> {
        let [w, h] = self.doc.artboards.first()?.size;
        let page = kurbo::Rect::new(0.0, 0.0, w, h);
        let on = |b: &&kurbo::Rect| {
            let common = b.intersect(page);
            common.width().max(0.0) * common.height().max(0.0)
        };
        let board = self.boards.iter().max_by(|a, b| on(a).total_cmp(&on(b)));
        board.map(|b| [b.width(), b.height()])
    }
}

/// Reads the artwork out of Illustrator's own data alone, which it gives many times faster
/// than the PDF. `Err`: what is in it that only the PDF has, for [`read_clipboard`].
pub fn read_native(native: &[u8]) -> Result<Copied, String> {
    let native = crate::native::read(native).ok_or("another format")?;
    let lacks = || native.lacks().unwrap_or("nothing to see").to_owned();
    let (mut doc, boards) = native.document().ok_or_else(lacks)?;
    doc.source = SourceFormat::Clipboard;
    Ok(Copied {
        doc,
        boards: boards.into_iter().map(|b| b.rect).collect(),
    })
}

/// Reads the PDF Illustrator (or another vector program) copied. `native`: Illustrator's own
/// data copied with it, for the groups, the names and the artboards. `text`: the plain text,
/// for what the PDF has no characters of (glyphs of a fallback font).
pub fn read_clipboard(
    pdf: &[u8],
    native: Option<&[u8]>,
    text: Option<&str>,
) -> Result<Copied, Error> {
    let mut doc = crate::pdf::read_pdf("", pdf)?;
    doc.source = SourceFormat::Clipboard;
    if let Some(text) = text {
        restore_text(&mut doc, text);
    }
    let boards = native
        .and_then(crate::native::read)
        .and_then(|n| crate::native::arrange(&n, &mut doc))
        .unwrap_or_default();
    Ok(Copied {
        doc,
        boards: boards.into_iter().map(|b| b.rect).collect(),
    })
}

/// How artwork goes into a comp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placing {
    pub fit: Fit,
    /// Groups are taken apart: every path is a layer.
    pub flat: bool,
    /// A layer's anchor point is in its middle, not at the artboard's corner.
    pub centered: bool,
}

/// What of the artboard there is in the comp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// All of it, where both have the same shape; else the artwork alone goes to the middle.
    SameShape,
    /// All of it, as large as goes into the comp.
    Whole,
    /// Its middle, 1 pt = 1 px.
    Middle,
}

impl Default for Placing {
    fn default() -> Self {
        Placing {
            fit: Fit::SameShape,
            flat: false,
            centered: true,
        }
    }
}

/// The layers `copied` is in a comp of `size`.
pub fn artwork_layers(
    copied: &Copied,
    size: [f64; 2],
    placing: &Placing,
) -> Result<Artwork, Error> {
    let doc = &copied.doc;
    let board = doc.artboards.first().ok_or(Error::NoArtboards)?;
    let options = ImportOptions {
        skip_hidden: true,
        ..ImportOptions::default()
    };
    let stage = Stage::default();
    let mut plan = Planner::new(&stage, &options);
    let objects: usize = board.layers.iter().map(|l| l.items.len()).sum();
    plan.own_layers = placing.flat || objects <= OWN_LAYERS;
    plan.recentre = placing.centered;
    let folder = PrimPath::new("/artwork").expect("valid path");
    let around = [0, 1].map(|i| ((size[i] - board.size[i]) / 2.0).round());
    let fits = |b: &kurbo::Rect| {
        let (x, y) = (size[0] / b.width(), size[1] / b.height());
        x.is_finite()
            && match placing.fit {
                Fit::SameShape => (x - y).abs() <= 0.005 * x.min(y),
                Fit::Whole | Fit::Middle => true,
            }
    };
    plan.place = Place {
        around,
        size,
        fit: placing.fit != Fit::Middle,
        boards: (copied.boards.iter())
            .filter(|b| fits(b))
            .copied()
            .collect(),
    };
    for layer in board.layers.iter().filter(|l| l.visible) {
        let mut layer = layer.clone();
        let items = layer.items.into_iter();
        layer.items = items.flat_map(|i| apart(i, placing.flat)).collect();
        plan.ai_layer(&folder, &layer, [0.0; 2])?;
    }
    let warnings = [&doc.warnings[..], &plan.report.warnings].concat();
    Ok(Artwork {
        layers: trees(plan.writes),
        warnings,
    })
}

/// The objects of a group that cannot be one shape layer, for a clip in it or a text: each is
/// a layer then, in the same order, and has the group's opacity, blending mode and clip.
///
/// `all`: and those of every other group.
fn apart(item: AiItem, all: bool) -> Vec<AiItem> {
    let special = |i: &AiItem| match i {
        AiItem::Group(g) => g.clip.is_some(),
        AiItem::Text(_) => true,
        AiItem::Path(_) => false,
    };
    let group = match item {
        AiItem::Group(g) if (all && !is_clipped_path(&g)) || contains(&g.items, &special) => g,
        item => return vec![item],
    };
    let clips: Vec<_> = group.clip.iter().chain(&group.clips).cloned().collect();
    let through = |mut item: AiItem| {
        let (opacity, blend) = match &mut item {
            AiItem::Group(g) => (&mut g.opacity, &mut g.blend),
            AiItem::Path(p) => (&mut p.opacity, &mut p.blend),
            AiItem::Text(t) => (&mut t.opacity, &mut t.blend),
        };
        *opacity *= group.opacity;
        if *blend == BlendMode::Normal {
            *blend = group.blend;
        }
        // (A text is not clipped: its layer would need the clip in its own space.)
        if clips.is_empty() || matches!(item, AiItem::Text(_)) {
            return item;
        }
        let mut g = match item {
            AiItem::Group(g) => g,
            item => {
                let mut g = AiGroup::new(None);
                g.items.push(item);
                g
            }
        };
        for clip in clips.iter().cloned() {
            match g.clip {
                None => g.clip = Some(clip),
                Some(_) => g.clips.push(clip),
            }
        }
        AiItem::Group(g)
    };
    let items = group.items.into_iter().map(through);
    items.flat_map(|i| apart(i, all)).collect()
}

/// A path with its clips, which are on a group around it: nothing to take apart.
fn is_clipped_path(group: &AiGroup) -> bool {
    group.clip.is_some() && matches!(group.items.as_slice(), [AiItem::Path(_)])
}

fn contains(items: &[AiItem], what: &dyn Fn(&AiItem) -> bool) -> bool {
    items
        .iter()
        .any(|i| what(i) || matches!(i, AiItem::Group(g) if contains(&g.items, what)))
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
