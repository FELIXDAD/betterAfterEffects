//! Artwork copied in Illustrator (its clipboard PDF) as layers for the comp it is
//! pasted into: what `layer.paste` takes, so pasting it is one undo step like pasting
//! layers copied in BAE.
//!
//! Each selected object becomes a layer of its own, with its anchor point in its middle. In
//! a comp of an artboard's shape it is where it was on its artboard, scaled as the comp is
//! (each object by its own artboard); else, and where another program copied, the whole keeps
//! its arrangement around the middle of the comp, 1 pt = 1 px.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bae_model::{AttrSpec, PrimPath, PrimSpec, PrimTree, PrimType, Stage, Value};
use bae_vector::BlendMode;

use crate::doc::{AiDocument, AiGroup, AiImage, AiItem, AiLayer, AiTile, Artboard, SourceFormat};
use crate::error::Error;
use crate::import::{ImportOptions, Place, Planner, grown, sanitize_name};
use crate::native::Board;
use crate::unlike::{Difference, Unlike, blended};

/// Where the layers of an [`Artwork`] are, for what is in them that points to another part of
/// them (a text to its path).
pub const LAYERS_OF_ARTWORK: &str = "/artwork";

/// With more objects than this an Illustrator layer becomes one shape layer: a comp of
/// thousands of layers helps nobody.
const OWN_LAYERS: usize = 100;

/// What is pasted.
#[derive(Clone, Debug, Default)]
pub struct Artwork {
    /// Topmost first.
    pub layers: Vec<PrimTree>,
    /// The images some of the layers show, by the layer's name in its tree; the layer's
    /// `source` is still to be set.
    pub images: Vec<(String, AiImage)>,
    /// The comps some of the layers show, likewise.
    pub comps: Vec<(String, NestedComp)>,
    /// What could not be read as it is.
    pub warnings: Vec<String>,
    /// What of that the user is told.
    pub unlike: Vec<Unlike>,
}

/// A group that is a comp: it has more than shapes in it.
#[derive(Clone, Debug)]
pub struct NestedComp {
    pub name: String,
    pub size: [u32; 2],
    pub artwork: Artwork,
}

/// What was copied.
#[derive(Clone, Debug, Default)]
pub struct Copied {
    /// One page around the selection.
    pub doc: AiDocument,
    /// Illustrator's artboards, where the page is among them.
    pub boards: Vec<Board>,
    /// What the document is called in Illustrator.
    pub title: String,
    /// Which of the artboards of an Illustrator file this is, where it is one of them alone.
    pub board: Option<String>,
}

/// What the artboard `n` of a file is known by, also when it was saved again.
pub(crate) fn board_key(boards: &[Board], n: usize) -> Option<String> {
    let board = boards.get(n)?;
    Some(match board.id.as_str() {
        "" => format!("#{n}"),
        id => id.to_owned(),
    })
}

impl Copied {
    /// The artboard most of the artwork is on.
    fn board(&self) -> Option<&Board> {
        let [w, h] = self.doc.artboards.first()?.size;
        let page = kurbo::Rect::new(0.0, 0.0, w, h);
        let on = |b: &&Board| {
            let common = b.rect.intersect(page);
            common.width().max(0.0) * common.height().max(0.0)
        };
        let boards = self.boards.iter();
        boards.max_by(|a, b| on(a).total_cmp(&on(b)))
    }

    /// Whether each object becomes a layer of its own.
    pub(crate) fn is_apart(&self, placing: &Placing) -> bool {
        let layers = self.doc.artboards.first().map_or(&[][..], |b| &b.layers);
        let objects: usize = layers.iter().map(|l| l.items.len()).sum();
        let few = objects <= OWN_LAYERS;
        placing.apart.unwrap_or(placing.flat || few)
    }

    /// How many objects there are, hidden ones too.
    pub fn objects(&self) -> usize {
        let layers = self.doc.artboards.iter().flat_map(|b| &b.layers);
        layers.map(|l| l.items.len()).sum()
    }

    /// What is on the artboard `n` alone.
    pub fn on_board(&self, n: usize) -> Copied {
        let Some(board) = self.boards.get(n) else {
            return Copied::default();
        };
        let mut out = Copied {
            board: board_key(&self.boards, n),
            doc: AiDocument {
                artboards: Vec::new(),
                ..self.doc.clone()
            },
            boards: vec![board.clone()],
            title: self.title.clone(),
        };
        let area = board.rect;
        let is_on = |item: &AiItem| {
            let place = crate::native::extent(item, true);
            let place = place.or_else(|| crate::native::extent(&shown(item.clone()), true));
            // (A straight line has no area.)
            place.is_some_and(|r| {
                r.x0 < area.x1 && r.x1 > area.x0 && r.y0 < area.y1 && r.y1 > area.y0
                    || r.area() == 0.0 && area.contains(r.center())
            })
        };
        for page in &self.doc.artboards {
            let layers = page.layers.iter().map(|l| AiLayer {
                items: l.items.iter().filter(|i| is_on(i)).cloned().collect(),
                ..l.clone()
            });
            out.doc.artboards.push(Artboard {
                layers: layers.filter(|l| !l.items.is_empty()).collect(),
                ..page.clone()
            });
        }
        out
    }

    /// The size of that artboard.
    pub fn board_size(&self) -> Option<[f64; 2]> {
        self.board().map(|b| [b.rect.width(), b.rect.height()])
    }
}

/// `item`, if it was hidden no more.
fn shown(mut item: AiItem) -> AiItem {
    let hidden = match &mut item {
        AiItem::Group(g) => &mut g.hidden,
        AiItem::Path(p) => &mut p.hidden,
        AiItem::Text(t) => &mut t.hidden,
        AiItem::Image(i) => &mut i.hidden,
    };
    *hidden = false;
    item
}

fn is_hidden(item: &AiItem) -> bool {
    match item {
        AiItem::Group(g) => g.hidden,
        AiItem::Path(p) => p.hidden,
        AiItem::Text(t) => t.hidden,
        AiItem::Image(i) => i.hidden,
    }
}

/// Reads the artwork out of Illustrator's own data alone, which it gives many times faster
/// than the PDF. `Err`: what is in it that only the PDF has, for [`read_clipboard`].
pub fn read_native(native: &[u8]) -> Result<Copied, String> {
    read_native_with(native, false)
}

/// [`read_native`]; `hidden`: with the hidden layers.
pub(crate) fn read_native_with(native: &[u8], hidden: bool) -> Result<Copied, String> {
    let native = crate::native::read(native).ok_or("another format")?;
    let lacks = || native.lacks().unwrap_or("nothing to see").to_owned();
    let (mut doc, boards) = native.document(hidden).ok_or_else(lacks)?;
    doc.source = SourceFormat::Clipboard;
    let title = native.title.clone();
    Ok(Copied {
        doc,
        boards,
        title,
        board: None,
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
    let native = native.and_then(crate::native::read);
    if let Some(native) = &native {
        doc.unlike = told(&doc.unlike, &native.unlike());
    }
    let title = native.as_ref().map(|n| n.title.clone()).unwrap_or_default();
    let boards = native
        .and_then(|n| crate::native::arrange(&n, &mut doc))
        .unwrap_or_default();
    Ok(Copied {
        doc,
        boards,
        title,
        board: None,
    })
}

/// What of the objects is not here as it is in Illustrator, after reading the PDF: `lost` says
/// what the PDF's reader could not do, `seen` which objects have what.
fn told(lost: &[Unlike], seen: &[Unlike]) -> Vec<Unlike> {
    use Difference::{Knockout, TextAxes, TextFeatures};
    let never = |u: &&Unlike| matches!(u.what, Knockout | TextAxes | TextFeatures);
    let mut out: Vec<Unlike> = seen.iter().filter(never).cloned().collect();
    for lost in lost {
        let before = out.len();
        out.extend(seen.iter().filter(|u| u.what == lost.what).cloned());
        if out.len() == before {
            out.push(lost.clone());
        }
    }
    out
}

/// How artwork goes into a comp.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Placing {
    pub fit: Fit,
    /// Groups are taken apart: every path is a layer.
    pub flat: bool,
    /// A layer's anchor point is in its middle, not at the artboard's corner.
    pub centered: bool,
    /// All of it is one layer, a comp as large as the artboard and named after it: of several
    /// artboards each is one.
    pub board: bool,
    /// Texts are to become shapes: by whoever puts the layers into a comp, who has the fonts.
    pub outlines: bool,
    /// Whether every object is a layer, or every layer of Illustrator's one; else it is by how
    /// many there are.
    #[serde(default)]
    pub apart: Option<bool>,
    /// Of a file that is opened: hidden layers and objects come, too, and are off, and every
    /// layer is called after its layer in Illustrator ([`comp_layers`]).
    #[serde(default)]
    pub import: bool,
    /// A layer's anchor point is in the middle of the comp.
    #[serde(default)]
    pub middle: bool,
}

/// What of the artboard there is in the comp.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// All of it, where both have the same shape; else the artwork alone goes to the middle.
    SameShape,
    /// All of it, as large as goes into the comp.
    Whole,
    /// As much as there is room for from its corner on, 1 pt = 1 px.
    Corner,
}

impl Default for Placing {
    fn default() -> Self {
        Placing {
            fit: Fit::SameShape,
            flat: false,
            centered: true,
            board: false,
            outlines: false,
            apart: None,
            import: false,
            middle: false,
        }
    }
}

/// What becomes a picture of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pictures {
    /// All of it together.
    One,
    /// Each object, a group whole.
    Objects,
    /// The artboard most of it is on, all of its area.
    Board,
}

impl Copied {
    /// The artwork in pieces, to be drawn as pictures: each with its place, `from`, on the page.
    pub fn pictures(&self, what: Pictures) -> Vec<Piece> {
        let Some(page) = self.doc.artboards.first() else {
            return Vec::new();
        };
        let whole = kurbo::Rect::new(0.0, 0.0, page.size[0], page.size[1]);
        let pieces: Vec<(Option<String>, kurbo::Rect, Vec<AiLayer>)> = match what {
            Pictures::One => {
                let items = page.layers.iter().flat_map(|l| &l.items);
                let all = items.filter_map(|i| crate::native::extent(i, true));
                let area = all.reduce(|a, b| a.union(b)).unwrap_or(whole);
                vec![(None, area, page.layers.clone())]
            }
            Pictures::Board => {
                let area = self.board().map_or(whole, |b| b.rect);
                vec![(None, area, page.layers.clone())]
            }
            Pictures::Objects => {
                let layers = page.layers.iter().filter(|l| l.visible);
                let objects = layers.flat_map(|l| l.items.iter().map(move |i| (l, i)));
                let one = |(layer, item): (&AiLayer, &AiItem)| {
                    let area = crate::native::extent(item, true)?;
                    let mut alone = AiLayer::new(layer.name.clone());
                    alone.items.push(item.clone());
                    Some((item.name().map(str::to_owned), area, vec![alone]))
                };
                objects.filter_map(one).collect()
            }
        };
        let piece = |(name, area, mut layers): (_, kurbo::Rect, Vec<AiLayer>)| {
            let by = -area.origin().to_vec2();
            let items = layers.iter_mut().flat_map(|l| &mut l.items);
            items.for_each(|i| crate::native::shifted(i, by));
            let mut board = Artboard::new("", [area.width(), area.height()]);
            board.layers = layers;
            Piece {
                name,
                area,
                copied: Copied {
                    doc: AiDocument {
                        artboards: vec![board],
                        ..self.doc.clone()
                    },
                    boards: vec![Board::unnamed(area + by)],
                    title: String::new(),
                    board: None,
                },
            }
        };
        pieces.into_iter().map(piece).collect()
    }

    /// The same page with only `images` on it, the topmost first.
    pub fn with_images(&self, images: Vec<AiImage>) -> Copied {
        let mut out = self.clone();
        if let Some(page) = out.doc.artboards.first_mut() {
            let mut layer = AiLayer::new("Pictures");
            layer.items = images.into_iter().map(AiItem::Image).collect();
            page.layers = vec![layer];
        }
        out
    }
}

/// Draws a page of this many pixels, 1 pt each: straight RGBA, 8 bits a channel.
pub type DrawTile<'d> = &'d mut dyn FnMut(&Copied, [u32; 2]) -> Option<Vec<u8>>;

impl Copied {
    /// Whether something in it is filled with a pattern that is still to be drawn.
    pub fn has_patterns(&self) -> bool {
        let mut layers = self.doc.artboards.iter().flat_map(|a| &a.layers);
        let one = |i: &AiItem| matches!(i, AiItem::Image(i) if i.tile.is_some());
        layers.any(|l| contains(&l.items, &one))
    }

    /// Has the images of its patterns made, each from the piece that `draw` draws; plain grey
    /// where it cannot.
    pub fn fill_patterns(&mut self, draw: DrawTile<'_>) {
        let source = self.doc.source;
        let mut draw = |items: &[AiItem], size: [u32; 2]| {
            let points = size.map(f64::from);
            let mut layer = AiLayer::new("Pattern");
            layer.items = items.to_vec();
            let mut board = Artboard::new("", points);
            board.layers.push(layer);
            let alone = Copied {
                title: String::new(),
                board: None,
                doc: AiDocument {
                    source,
                    artboards: vec![board],
                    ..AiDocument::default()
                },
                boards: vec![Board::unnamed(kurbo::Rect::new(
                    0.0, 0.0, points[0], points[1],
                ))],
            };
            let whole = size[0] as usize * size[1] as usize * 4;
            draw(&alone, size).filter(|d| d.len() == whole)
        };
        let mut known: Vec<(Arc<AiTile>, Option<Vec<u8>>)> = Vec::new();
        let mut fill = |image: &mut AiImage| {
            let Some(tile) = image.tile.take() else {
                return;
            };
            let same = |(t, _): &(Arc<AiTile>, _)| t.size == tile.size && t.items == tile.items;
            let at = known.iter().position(same).unwrap_or_else(|| {
                known.push((tile.clone(), draw(&tile.items, tile.size)));
                known.len() - 1
            });
            let mut pixels = match &known[at].1 {
                Some(drawn) => crate::native::pattern::repeated(&tile, drawn, image.size),
                None => {
                    let whole = image.size[0] as usize * image.size[1] as usize;
                    [128, 128, 128, 255].repeat(whole)
                }
            };
            if !tile.within.is_empty() {
                let shape = draw(&tile.within, image.size).unwrap_or_default();
                let shape = shape.iter().skip(3).step_by(4).chain(std::iter::repeat(&0));
                for (pixel, seen) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(shape) {
                    pixel[3] = (u16::from(pixel[3]) * u16::from(*seen) / 255) as u8;
                }
            }
            image.pixels = Some(Arc::new(pixels));
        };
        let layers = self.doc.artboards.iter_mut().flat_map(|a| &mut a.layers);
        each_image(layers.flat_map(|l| &mut l.items), &mut fill);
    }
}

impl Copied {
    /// Its images.
    pub fn images(&self) -> Vec<&AiImage> {
        fn add<'i>(items: &'i [AiItem], out: &mut Vec<&'i AiImage>) {
            for item in items {
                match item {
                    AiItem::Group(g) => add(&g.items, out),
                    AiItem::Image(i) => out.push(i),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        let layers = self.doc.artboards.iter().flat_map(|a| &a.layers);
        layers.for_each(|l| add(&l.items, &mut out));
        out
    }

    /// The fonts of its texts.
    pub fn fonts(&self) -> BTreeSet<String> {
        fn add(items: &[AiItem], out: &mut BTreeSet<String>) {
            for item in items {
                match item {
                    AiItem::Group(g) => add(&g.items, out),
                    AiItem::Text(t) => match &t.document {
                        Some(d) if !d.runs.is_empty() => {
                            out.extend(d.runs.iter().map(|r| r.style.font.to_string()));
                        }
                        _ => _ = out.insert(t.font.clone()),
                    },
                    _ => {}
                }
            }
        }
        let mut out = BTreeSet::new();
        let layers = self.doc.artboards.iter().flat_map(|a| &a.layers);
        layers.for_each(|l| add(&l.items, &mut out));
        out
    }

    /// Asks `name` for the font of each text that is variable and has a place on its axes, given
    /// in the font's order: the name that font has there. With `None` it is the font as it is.
    pub fn place_on_axes(&mut self, name: &mut dyn FnMut(&str, &[f32]) -> Option<String>) {
        let mut as_it_is = false;
        let mut names = BTreeMap::new();
        let mut of = |font: &mut String| {
            let Some((plain, axes)) = bae_interop_ae::font_on_axes(font) else {
                return;
            };
            let found = names
                .entry(font.clone())
                .or_insert_with(|| name(plain, &axes));
            as_it_is |= found.is_none();
            *font = found.clone().unwrap_or_else(|| plain.to_owned());
        };
        let layers = self.doc.artboards.iter_mut().flat_map(|a| &mut a.layers);
        layers.for_each(|l| each_font(&mut l.items, &mut of));
        if !as_it_is {
            let known = |u: &Unlike| u.what != Difference::TextAxes;
            self.doc.unlike.retain(known);
        }
    }
}

fn each_font(items: &mut [AiItem], run: &mut dyn FnMut(&mut String)) {
    for item in items {
        match item {
            AiItem::Group(g) => {
                each_font(&mut g.items, run);
                g.mask.iter_mut().for_each(|m| each_font(&mut m.items, run));
            }
            AiItem::Text(t) => {
                run(&mut t.font);
                if let Some(d) = &mut t.document {
                    run(&mut d.style.font);
                    d.runs.iter_mut().for_each(|r| run(&mut r.style.font));
                }
            }
            _ => {}
        }
    }
}

fn each_image<'i>(
    items: impl IntoIterator<Item = &'i mut AiItem>,
    run: &mut dyn FnMut(&mut AiImage),
) {
    for item in items {
        match item {
            AiItem::Group(g) => each_image(&mut g.items, run),
            AiItem::Image(i) => run(i),
            _ => {}
        }
    }
}

/// A piece of artwork that becomes a picture.
#[derive(Clone, Debug)]
pub struct Piece {
    pub name: Option<String>,
    /// What it covers on the page it is from.
    pub area: kurbo::Rect,
    /// The piece alone: its area is the page and the artboard.
    pub copied: Copied,
}

/// The layers `copied` is in a comp of `size`.
pub fn artwork_layers(
    copied: &Copied,
    size: [f64; 2],
    placing: &Placing,
) -> Result<Artwork, Error> {
    if placing.import {
        return Ok(comp_layers(copied, placing)?.artwork);
    }
    let how = How::first(copied, size, placing);
    match copied.board().filter(|_| placing.board) {
        Some(board) => board_layer(copied, board, size, placing, how.apart),
        None => layers_within(copied, size, placing, &how, 0),
    }
}

/// [`artwork_layers`] of the whole file something was copied from, as it was done then:
/// `apart`: every object is a layer; `around`: where the page's corner is in the comp.
pub(crate) fn layers_again(
    copied: &Copied,
    size: [f64; 2],
    placing: &Placing,
    apart: bool,
    around: [f64; 2],
) -> Result<Artwork, Error> {
    if placing.import {
        let apart = Some(apart);
        return Ok(comp_layers(copied, &Placing { apart, ..*placing })?.artwork);
    }
    let hidden = true;
    match copied.board().filter(|_| placing.board) {
        Some(board) => board_layer(copied, board, size, placing, apart),
        None => {
            let how = How {
                apart,
                around,
                hidden,
            };
            layers_within(copied, size, placing, &how, 0)
        }
    }
}

/// The comp an artboard is, for a file that is opened: `copied` is what is on it
/// ([`Copied::on_board`]).
pub fn comp_layers(copied: &Copied, placing: &Placing) -> Result<NestedComp, Error> {
    let board = copied.board().ok_or(Error::NoArtboards)?;
    // As large as the file is as footage.
    let size = [board.rect.width(), board.rect.height()].map(|v| v.ceil().clamp(1.0, 30_000.0));
    let placing = Placing {
        fit: Fit::Corner,
        board: false,
        import: true,
        ..*placing
    };
    let how = How {
        hidden: true,
        ..How::first(copied, size, &placing)
    };
    let mut artwork = layers_within(copied, size, &placing, &how, 0)?;
    if placing.middle {
        artwork.layers.iter_mut().for_each(|l| to_middle(l, size));
    }
    Ok(NestedComp {
        name: board.name.trim().to_owned(),
        size: size.map(|v| v as u32),
        artwork,
    })
}

/// Has the layer's anchor point in the middle of its comp of `size`; it stays where it is.
fn to_middle(layer: &mut PrimTree, size: [f64; 2]) {
    let attrs = &mut layer.spec.attrs;
    let two = |name: &str, or: f64| match attrs.get(name).and_then(|a| a.value.as_ref()) {
        Some(Value::Vec3([x, y, _]) | Value::Vec2([x, y])) => kurbo::Vec2::new(*x, *y),
        _ => kurbo::Vec2::new(or, or),
    };
    let turned = match attrs
        .get("transform:rotation")
        .and_then(|a| a.value.as_ref())
    {
        Some(Value::Float(v)) => *v,
        _ => 0.0,
    };
    let (at, scale) = (
        two("transform:position", 0.0),
        two("transform:scale", 100.0),
    );
    let anchor = two("transform:anchor_point", 0.0);
    let to_comp = kurbo::Affine::rotate(turned.to_radians())
        * kurbo::Affine::scale_non_uniform(scale.x / 100.0, scale.y / 100.0);
    if to_comp.determinant().abs() < 1e-12 {
        return;
    }
    let middle = kurbo::Vec2::new(size[0] / 2.0, size[1] / 2.0);
    let anchor = anchor + (to_comp.inverse() * (middle - at).to_point()).to_vec2();
    let (at, anchor) = ([middle.x, middle.y, 0.0], [anchor.x, anchor.y, 0.0]);
    for (name, v) in [
        ("transform:position", at),
        ("transform:anchor_point", anchor),
    ] {
        attrs.insert(name.into(), AttrSpec::with_value(Value::Vec3(v)));
    }
}

/// What follows from how much there is.
struct How {
    /// Every object is a layer of its own.
    apart: bool,
    /// Where the page's corner is in the comp, for what is on no artboard.
    around: [f64; 2],
    /// Hidden objects are layers that are off.
    hidden: bool,
}

impl How {
    fn first(copied: &Copied, size: [f64; 2], placing: &Placing) -> Self {
        let page = copied.doc.artboards.first().map_or(size, |b| b.size);
        How {
            apart: copied.is_apart(placing),
            around: [0, 1].map(|i| ((size[i] - page[i]) / 2.0).round()),
            hidden: false,
        }
    }
}

/// The layer that shows `board` in a comp of its own.
fn board_layer(
    copied: &Copied,
    board: &Board,
    size: [f64; 2],
    placing: &Placing,
    apart: bool,
) -> Result<Artwork, Error> {
    let own = [board.rect.width(), board.rect.height()].map(|v| v.round().clamp(4.0, 30_000.0));
    let inside = Placing {
        fit: Fit::Corner,
        board: false,
        ..*placing
    };
    let how = How {
        apart,
        ..How::first(copied, own, &inside)
    };
    let artwork = layers_within(copied, own, &inside, &how, 0)?;
    let (middle, scale) = match placing.fit {
        Fit::Corner => (own, 1.0),
        Fit::SameShape | Fit::Whole => (size, (size[0] / own[0]).min(size[1] / own[1])),
    };
    let name = match board.name.trim() {
        "" => "Artboard",
        name => name,
    };
    let half = |v: [f64; 2]| Value::Vec3([v[0] / 2.0, v[1] / 2.0, 0.0]);
    let attrs = [
        ("kind", Value::Enum("pre_comp".into())),
        ("name", Value::String(name.to_owned())),
        ("transform:anchor_point", half(own)),
        ("transform:position", half(middle)),
        (
            "transform:scale",
            Value::Vec3([scale * 100.0, scale * 100.0, 100.0]),
        ),
    ];
    let mut spec = PrimSpec::def(PrimType::LAYER);
    let attrs = attrs.map(|(k, v)| (k.to_owned(), AttrSpec::with_value(v)));
    spec.attrs.extend(attrs);
    let layer = PrimTree {
        name: sanitize_name(name),
        spec,
        children: Vec::new(),
    };
    let comp = NestedComp {
        name: name.to_owned(),
        size: own.map(|v| v as u32),
        artwork,
    };
    Ok(Artwork {
        comps: vec![(layer.name.clone(), comp)],
        layers: vec![layer],
        ..Artwork::default()
    })
}

/// Comps in comps deeper than this are taken apart.
const MAX_COMPS: usize = 8;

/// [`artwork_layers`] of what is `depth` comps deep.
fn layers_within(
    copied: &Copied,
    size: [f64; 2],
    placing: &Placing,
    how: &How,
    depth: usize,
) -> Result<Artwork, Error> {
    let doc = &copied.doc;
    let board = doc.artboards.first().ok_or(Error::NoArtboards)?;
    let options = ImportOptions {
        skip_hidden: !placing.import,
        ..ImportOptions::default()
    };
    let stage = Stage::default();
    let mut plan = Planner::new(&stage, &options);
    // In a group's comp shapes next to each other are one layer.
    plan.own_layers = how.apart && (placing.flat || depth == 0);
    plan.in_comp = depth > 0;
    plan.recentre = placing.centered;
    plan.follow = true;
    let nest = !placing.flat && depth < MAX_COMPS;
    plan.nest = nest;
    let folder = PrimPath::new(LAYERS_OF_ARTWORK).expect("valid path");
    let fits = |b: &kurbo::Rect| {
        let (x, y) = (size[0] / b.width(), size[1] / b.height());
        x.is_finite()
            && match placing.fit {
                Fit::SameShape => (x - y).abs() <= 0.005 * x.min(y),
                Fit::Whole | Fit::Corner => true,
            }
    };
    plan.place = Place {
        around: how.around,
        size,
        fit: placing.fit != Fit::Corner,
        boards: (copied.boards.iter())
            .map(|b| b.rect)
            .filter(|b| fits(b))
            .collect(),
    };
    let mut layers = Vec::new();
    for layer in board.layers.iter().filter(|l| l.visible || how.hidden) {
        let mut layer = layer.clone();
        if placing.import && depth == 0 {
            layer.locked = false;
            called_after(&mut layer);
        }
        let items = layer.items.into_iter();
        let own_comp = |i: &AiItem| nest && needs_comp(i);
        let taken = |i: AiItem| match own_comp(&i) {
            true => vec![i],
            false => apart(i, placing.flat),
        };
        layer.items = items.flat_map(taken).collect();
        // A hidden object is a layer that is off, if it is one.
        let own = plan.own_layers;
        let off = |i: &AiItem| how.hidden && is_hidden(i) && (own || special(i));
        let mut units = 0;
        let mut rest = layer.items.as_slice();
        while let Some(first) = rest.first() {
            let alone = off(first);
            let some = match alone {
                true => 1,
                false => rest.iter().take_while(|i| !off(i)).count(),
            };
            let (here, more) = rest.split_at(some);
            let part = AiLayer {
                visible: layer.visible && !alone,
                items: match alone {
                    true => vec![shown(here[0].clone())],
                    false => here.to_vec(),
                },
                ..layer.clone()
            };
            plan.ai_layer_from(&folder, &part, [0.0; 2], &mut units)?;
            rest = more;
        }
        layers.push(layer);
    }
    let warnings = [&doc.warnings[..], &plan.report.warnings].concat();
    let blended = blended(&layers, plan.own_layers);
    let unlike = [&doc.unlike[..], &plan.unlike, &blended].concat();
    let images = plan.images.into_iter();
    let nested = plan.nested.into_iter().map(|(layer, group)| {
        let by = -group.area.origin().to_vec2();
        let mut inside = AiLayer::new(&*group.name);
        inside.items = group.items;
        let items = inside.items.iter_mut();
        items.for_each(|i| crate::native::shifted(i, by));
        let mut board = Artboard::new("", [group.area.width(), group.area.height()]);
        board.layers = vec![inside];
        let alone = Copied {
            title: String::new(),
            board: None,
            boards: vec![Board::unnamed(group.area + by)],
            doc: AiDocument {
                artboards: vec![board],
                ..AiDocument::default()
            },
        };
        let placing = Placing {
            fit: Fit::Whole,
            ..*placing
        };
        let comp = NestedComp {
            artwork: {
                let size = group.size.map(f64::from);
                let how = How {
                    apart: placing.flat,
                    ..How::first(&alone, size, &placing)
                };
                layers_within(&alone, size, &placing, &how, depth + 1)?
            },
            name: group.name,
            size: group.size,
        };
        Ok::<_, Error>((layer.name().to_owned(), comp))
    });
    Ok(Artwork {
        comps: nested.collect::<Result<_, _>>()?,
        images: images.map(|(l, i)| (l.name().to_owned(), i)).collect(),
        layers: grown(plan.writes).0.into_iter().map(|(_, t)| t).collect(),
        warnings,
        unlike,
    })
}

/// Has the objects of a layer of Illustrator's called after it, so that it is known again: one
/// alone as the layer, others "layer/object". (What has no name is anyway.)
fn called_after(layer: &mut AiLayer) {
    let alone = layer.items.len() == 1;
    for item in &mut layer.items {
        let name = match item {
            AiItem::Group(g) => &mut g.name,
            AiItem::Path(p) => &mut p.name,
            AiItem::Image(i) => &mut i.name,
            AiItem::Text(t) => {
                let words = t.text.split(['\r', '\n']).next().unwrap_or_default();
                let words: String = words.trim().chars().take(64).collect();
                t.name = t.name.take().filter(|n| !n.trim().is_empty());
                t.name.get_or_insert(words);
                &mut t.name
            }
        };
        if alone {
            *name = Some(layer.name.clone());
        } else if let Some(name) = name {
            *name = format!("{}/{name}", layer.name);
        }
    }
}

/// Whether an item is a group that one layer cannot show: with texts, images or clips among
/// other things.
pub(crate) fn needs_comp(item: &AiItem) -> bool {
    /// How many layers it takes, up to two.
    fn layers(items: &[AiItem]) -> usize {
        let visible = items.iter().filter(|i| match i {
            AiItem::Group(g) => !g.hidden,
            AiItem::Path(p) => !p.hidden,
            AiItem::Text(t) => !t.hidden,
            AiItem::Image(i) => !i.hidden,
        });
        let mut count = 0;
        let mut shapes = false;
        for item in visible {
            match item {
                // A mask is a layer, too.
                AiItem::Group(g) if g.mask.is_some() => count += 2,
                AiItem::Group(g) if g.is_picture() => count += 1,
                AiItem::Group(g) if contains(&g.items, &special) || g.clip.is_some() => {
                    count += layers(&g.items);
                }
                AiItem::Text(_) | AiItem::Image(_) => count += 1,
                AiItem::Group(_) | AiItem::Path(_) => shapes = true,
            }
        }
        count + usize::from(shapes)
    }
    matches!(item, AiItem::Group(g) if contains(&g.items, &special) && layers(&g.items) > 1)
}

/// Whether something in `items` is a layer of its own.
pub(crate) fn has_layers(items: &[AiItem]) -> bool {
    contains(items, &special)
}

/// What a shape layer cannot have in it.
fn special(item: &AiItem) -> bool {
    match item {
        AiItem::Group(g) => g.clip.is_some() || g.is_picture(),
        AiItem::Text(_) | AiItem::Image(_) => true,
        AiItem::Path(_) => false,
    }
}

/// The objects of a group that cannot be one shape layer, for a clip in it or a text: each is
/// a layer then, in the same order, and has the group's opacity, blending mode and clip. What
/// has effects or a mask as a whole stays one.
///
/// `all`: and those of every other group.
pub(crate) fn apart(item: AiItem, all: bool) -> Vec<AiItem> {
    let group = match item {
        AiItem::Group(g) if g.is_picture() => return vec![AiItem::Group(g)],
        AiItem::Group(g) if (all && !is_clipped_path(&g)) || contains(&g.items, &special) => g,
        item => return vec![item],
    };
    let clips: Vec<_> = group.clip.iter().chain(&group.clips).cloned().collect();
    let through = |mut item: AiItem| {
        let (opacity, blend) = match &mut item {
            AiItem::Group(g) => (&mut g.opacity, &mut g.blend),
            AiItem::Path(p) => (&mut p.opacity, &mut p.blend),
            AiItem::Text(t) => (&mut t.opacity, &mut t.blend),
            AiItem::Image(i) => (&mut i.opacity, &mut i.blend),
        };
        *opacity *= group.opacity;
        if *blend == BlendMode::Normal {
            *blend = group.blend;
        }
        if clips.is_empty() {
            return item;
        }
        let mut g = match item {
            AiItem::Group(g) => g,
            AiItem::Text(mut t) => {
                t.clips.extend_from_slice(&clips);
                return AiItem::Text(t);
            }
            AiItem::Image(mut i) => {
                i.clips.extend_from_slice(&clips);
                return AiItem::Image(i);
            }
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
            AiItem::Image(_) => {}
            AiItem::Group(g) => collect(&mut g.items, out),
            AiItem::Path(_) => {}
        }
    }
}
